//! I file: csv (quello di sempre), xlsx (Excel) e ods (LibreOffice), in lettura e scrittura.
//! Ci vanno fogli, valori, formule, formati, stili e larghezze; il resto di un file si perde.

use crate::formula::{self, cell_name, col_name, Ref, Tok};
use crate::{font_id, numfmt, Align, Area, Book, Extra, Filtro, Regola, Fmt, Grafico, Kind, Sheet, Tipo, Style, Value, CELL_MAX, MAXC, MAXR};
use alloc::{collections::BTreeMap, format, string::String, vec, vec::Vec};
use haiku_office::{inflate::inflate, zip};

/// Il file non si legge: rotto, troppo grande o di un altro tipo.
#[derive(Debug, PartialEq)]
pub struct Bad;

/// Celle e byte di un file oltre i quali si rinuncia (memoria del kernel).
const CELLS_MAX: usize = 400_000;
const PART_MAX: usize = 24 << 20;

pub fn read(name: &str, data: &[u8]) -> Result<Book, Bad> {
    let low = name.to_ascii_lowercase();
    let mut fonts = Vec::new();
    let sheets = if low.ends_with(".xlsx") {
        read_xlsx(data, &mut fonts)?
    } else if low.ends_with(".ods") {
        read_ods(data, &mut fonts)?
    } else {
        vec![read_csv(data)?]
    };
    if sheets.is_empty() { return Result::Err(Bad); }
    let mut book = Book::with(sheets);
    book.fonts = fonts;
    Ok(book)
}

pub fn write(b: &Book, name: &str) -> Result<Vec<u8>, Bad> {
    let low = name.to_ascii_lowercase();
    if low.ends_with(".xlsx") {
        write_xlsx(b)
    } else if low.ends_with(".ods") {
        write_ods(b)
    } else {
        Ok(write_csv(b, 0).into_bytes())
    }
}

/// Il csv non tiene fogli né formati: basta solo se non ce ne sono.
pub fn fits_csv(b: &Book) -> bool {
    b.sheets.len() == 1 && b.sheets[0].widths.is_empty() && b.sheets[0].freeze == (0, 0) && b.sheets[0].grafici.is_empty() && b.sheets[0].extra == Default::default() && b.sheets[0].cells.values().all(|c| c.style == Style::default() && c.note.is_none())
}

/// Separatore «,», o «;» se nella prima riga ce ne sono di più (i csv di Excel in italiano).
fn read_csv(data: &[u8]) -> Result<Sheet, Bad> {
    let s = core::str::from_utf8(data.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(data)).map_err(|_| Bad)?;
    let first = s.lines().next().unwrap_or("");
    let sep = [',', ';', '\t'].into_iter().max_by_key(|&c| (first.matches(c).count(), c == ',')).unwrap_or(',');
    let mut sheet = Sheet { name: "Foglio1".into(), ..Sheet::default() };
    let (mut r, mut c, mut cell, mut quoted, mut n) = (0u32, 0u16, String::new(), false, 0);
    let mut it = s.chars().peekable();
    loop {
        let ch = it.next();
        match ch {
            Some('"') if quoted => {
                if it.peek() == Some(&'"') { it.next(); cell.push('"'); } else { quoted = false; }
            }
            Some(ch) if quoted => cell.push(ch),
            Some('"') if cell.is_empty() => quoted = true,
            Some('\r') => {}
            Some(x) if x != sep && x != '\n' => cell.push(x),
            _ => {
                if ch.is_none() && quoted || cell.len() > CELL_MAX || r >= MAXR && !cell.is_empty() || c >= MAXC || n > CELLS_MAX { return Result::Err(Bad); }
                if !cell.is_empty() {
                    Book::load(&mut sheet, r, c, &cell, Style::default());
                    cell.clear();
                    n += 1;
                }
                match ch {
                    None => break,
                    Some('\n') => (r, c) = (r.saturating_add(1), 0),
                    _ => c += 1,
                }
            }
        }
    }
    Ok(sheet)
}

/// I contenuti come sono scritti (le formule in inglese), come fa Calc quando salva le formule.
pub fn write_csv(b: &Book, s: usize) -> String {
    let (rows, cols) = b.sheets[s].used();
    let mut o = String::new();
    if b.sheets[s].cells.values().all(|c| c.input.is_empty()) { return o; }
    for r in 0..=rows {
        let last = b.sheets[s].cells.range((r, 0)..=(r, cols)).rev().find(|c| !c.1.input.is_empty()).map(|c| c.0 .1);
        for c in 0..=last.unwrap_or(0) {
            if c > 0 { o.push(','); }
            let t = b.input(s, r, c);
            if t.contains([',', '"', '\n', '\r', ';']) {
                o.push('"');
                o.push_str(&t.replace('"', "\"\""));
                o.push('"');
            } else {
                o.push_str(t);
            }
        }
        o.push('\n');
    }
    o
}

// ---- XML e zip -------------------------------------------------------------------------------

/// Un pezzo di XML: un tag (col nome senza prefisso) o il testo fra due.
#[derive(Debug)]
enum Node<'a> {
    Open(&'a str, &'a str, bool),
    Close(&'a str),
    Text(&'a str),
}

struct Xml<'a>(&'a str);

impl<'a> Iterator for Xml<'a> {
    type Item = Node<'a>;
    fn next(&mut self) -> Option<Node<'a>> {
        loop {
            let s = self.0;
            if s.is_empty() { return None; }
            if !s.starts_with('<') {
                let n = s.find('<').unwrap_or(s.len());
                self.0 = &s[n..];
                return Some(Node::Text(&s[..n]));
            }
            if s.starts_with("<!--") {
                self.0 = &s[s.find("-->")? + 3..];
                continue;
            }
            // Il «>» dentro un attributo fra virgolette non chiude il tag.
            let mut q = 0u8;
            let n = s.bytes().position(|b| {
                if q != 0 { if b == q { q = 0; } } else if b == b'"' || b == b'\'' { q = b; }
                q == 0 && b == b'>'
            })?;
            self.0 = &s[n + 1..];
            let t = &s[1..n];
            if t.starts_with(['?', '!']) { continue; }
            let local = |t: &'a str| {
                let name = &t[..t.find(|c: char| c.is_whitespace() || c == '/').unwrap_or(t.len())];
                (name, &t[name.len()..])
            };
            if let Some(t) = t.strip_prefix('/') { return Some(Node::Close(local(t).0)); }
            let (name, rest) = local(t);
            let empty = rest.ends_with('/');
            return Some(Node::Open(name, rest.strip_suffix('/').unwrap_or(rest), empty));
        }
    }
}

/// Il nome senza prefisso (`x:c` → `c`).
fn bare(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

fn attr(attrs: &str, key: &str) -> Option<String> {
    let mut at = 0;
    loop {
        let i = at + attrs[at..].find(key)?;
        at = i + key.len();
        let before = attrs[..i].chars().next_back();
        let Some(rest) = attrs[at..].strip_prefix('=') else { continue };
        if !before.is_none_or(char::is_whitespace) { continue; }
        let q = rest.chars().next()?;
        let v = &rest[1..];
        return Some(unescape(&v[..v.find(q)?]));
    }
}

fn unescape(s: &str) -> String {
    if !s.contains('&') { return s.into(); }
    let (mut o, mut rest) = (String::new(), s);
    while let Some(i) = rest.find('&') {
        o.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.bytes().take(12).position(|b| b == b';');
        let c = end.and_then(|e| match &rest[1..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            x => x.strip_prefix('#').and_then(|n| match n.strip_prefix('x') { Some(h) => u32::from_str_radix(h, 16).ok(), None => n.parse().ok() }).and_then(char::from_u32),
        });
        match c {
            Some(c) => {
                o.push(c);
                rest = &rest[end.unwrap_or(0) + 1..];
            }
            None => {
                o.push('&');
                rest = &rest[1..];
            }
        }
    }
    o.push_str(rest);
    o
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\n' | '\t' => o.push(c),
            c if (c as u32) < 32 => {}
            c => o.push(c),
        }
    }
    o
}

/// Un file dentro lo zip, come testo.
fn part(data: &[u8], name: &str) -> Option<String> {
    let mut out = None;
    zip::voci(data, |v| {
        if v.nome != name.as_bytes() { return false; }
        if v.size <= PART_MAX {
            out = if v.metodo == 0 {
                Some(v.dati.to_vec())
            } else {
                let mut o = vec![0; v.size];
                inflate(v.dati, &mut o).map(|n| {
                    o.truncate(n);
                    o
                })
            };
        }
        true
    })?;
    String::from_utf8(out?).ok()
}

fn pack(parts: &[(&str, String)]) -> Result<Vec<u8>, Bad> {
    let entries: Vec<(&[u8], &[u8])> = parts.iter().map(|(n, d)| (n.as_bytes(), d.as_bytes())).collect();
    let mut out = vec![0; parts.iter().map(|(n, d)| d.len() + 2 * n.len() + 96).sum::<usize>() + 64];
    let n = zip::write(&entries, &mut out).map_err(|_| Bad)?;
    out.truncate(n);
    Ok(out)
}

fn rgb_attr(s: &str) -> u32 {
    let h = s.trim_start_matches('#');
    let h = if h.len() == 8 { &h[2..] } else { h };
    u32::from_str_radix(h, 16).map_or(0, |v| 0x0100_0000 | (v & 0xFF_FFFF))
}

// ---- xlsx ------------------------------------------------------------------------------------

/// Il codice di formato di Excel di uno dei nostri.
fn code(f: Fmt) -> String {
    let dec = |d: u8| if d > 0 { format!(".{}", "0".repeat(d as usize)) } else { String::new() };
    let int = if f.thousands { "#,##0" } else { "0" };
    match f.kind {
        Kind::General => "General".into(),
        Kind::Text => "@".into(),
        Kind::Number => format!("{int}{}", dec(f.decimals)),
        Kind::Currency => format!("#,##0{} \"€\"", dec(f.decimals)),
        Kind::Percent => format!("{int}{}%", dec(f.decimals)),
        Kind::Scientific => format!("0{}E+00", dec(f.decimals)),
        Kind::Date => "dd/mm/yyyy".into(),
        Kind::Time => if f.decimals > 0 { "hh:mm:ss".into() } else { "hh:mm".into() },
    }
}

/// Il formato nostro più vicino a un numFmtId o a un codice di Excel.
pub(crate) fn fmt_of(id: u32, code: Option<&str>) -> Fmt {
    let Some(code) = code else {
        return match id {
            1 => Fmt::new(Kind::Number, 0, false),
            2 => Fmt::new(Kind::Number, 2, false),
            3 => Fmt::new(Kind::Number, 0, true),
            4 => Fmt::new(Kind::Number, 2, true),
            5..=8 | 42 | 44 => Fmt::new(Kind::Currency, if id > 6 { 2 } else { 0 }, true),
            9 => Fmt::new(Kind::Percent, 0, false),
            10 => Fmt::new(Kind::Percent, 2, false),
            11 => Fmt::new(Kind::Scientific, 2, false),
            14..=17 | 22 => Fmt::new(Kind::Date, 0, false),
            18..=21 | 45..=47 => Fmt::new(Kind::Time, matches!(id, 19 | 21) as u8, false),
            49 => Fmt::new(Kind::Text, 0, false),
            _ => Fmt::default(),
        };
    };
    // Solo la parte dei positivi, senza testi fra virgolette e [colori] (la valuta resta segnata).
    let first = code.split(';').next().unwrap_or("");
    let money = first.contains(['€', '$', '£']);
    let (mut bare, mut q, mut br) = (String::new(), false, false);
    for c in first.chars() {
        match c {
            '"' => q = !q,
            '[' if !q => br = true,
            ']' if !q => br = false,
            c if !q && !br => bare.push(c.to_ascii_lowercase()),
            _ => {}
        }
    }
    let decimals = bare.split_once('.').map_or(0, |x| x.1.chars().take_while(|&c| c == '0').count().min(10) as u8);
    let thousands = bare.contains(",##") || bare.contains(",0");
    let kind = if bare.contains('@') {
        Kind::Text
    } else if bare.contains('%') {
        Kind::Percent
    } else if bare.contains("e+") {
        Kind::Scientific
    } else if bare.contains(['y', 'd']) {
        Kind::Date
    } else if bare.contains(['h', 's']) {
        return Fmt::new(Kind::Time, bare.contains('s') as u8, false);
    } else if money {
        Kind::Currency
    } else if bare.contains(['0', '#']) {
        Kind::Number
    } else {
        Kind::General
    };
    Fmt::new(kind, if kind == Kind::Date { 0 } else { decimals }, thousands)
}

fn read_styles(xml: &str, names: &mut Vec<String>) -> Vec<Style> {
    let (mut codes, mut fonts, mut fills, mut borders, mut xfs) = (BTreeMap::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut section = "";
    for n in Xml(xml) {
        match n {
            Node::Open(name, a, empty) => match bare(name) {
                s @ ("fonts" | "fills" | "borders" | "cellXfs" | "cellStyleXfs" | "dxfs") if !empty => section = s,
                "numFmt" if section != "dxfs" => {
                    if let (Some(id), Some(c)) = (attr(a, "numFmtId").and_then(|v| v.parse::<u32>().ok()), attr(a, "formatCode")) { codes.insert(id, c); }
                }
                "font" if section == "fonts" => fonts.push(Style::default()),
                t @ ("b" | "i" | "u" | "color" | "name") if section == "fonts" => {
                    let Some(f) = fonts.last_mut() else { continue };
                    let on = attr(a, "val").is_none_or(|v| v != "0" && v != "false" && v != "none");
                    match t {
                        "b" => f.bold = on,
                        "i" => f.italic = on,
                        "u" => f.underline = on,
                        "name" => f.font = attr(a, "val").map_or(0, |v| font_id(names, &v)),
                        _ => f.color = attr(a, "rgb").map_or(0, |v| rgb_attr(&v)),
                    }
                }
                "fill" if section == "fills" => fills.push(0),
                "fgColor" if section == "fills" => {
                    if let (Some(f), Some(v)) = (fills.last_mut(), attr(a, "rgb")) { *f = rgb_attr(&v); }
                }
                "border" if section == "borders" => borders.push(false),
                "left" | "right" | "top" | "bottom" if section == "borders" => {
                    if let (Some(b), Some(_)) = (borders.last_mut(), attr(a, "style")) { *b = true; }
                }
                "xf" if section == "cellXfs" => {
                    let id = |k: &str| attr(a, k).and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
                    let font: Style = fonts.get(id("fontId")).copied().unwrap_or_default();
                    let num = id("numFmtId") as u32;
                    let fill = if id("fillId") > 1 { fills.get(id("fillId")).copied().unwrap_or(0) } else { 0 };
                    // Il nero del tema non è un colore scelto.
                    let color = if font.color & 0xFF_FFFF == 0 { 0 } else { font.color };
                    xfs.push(Style { fmt: fmt_of(num, codes.get(&num).map(String::as_str)), fill, color, border: borders.get(id("borderId")) == Some(&true), ..font });
                }
                "alignment" if section == "cellXfs" => {
                    if let Some(x) = xfs.last_mut() {
                        x.align = match attr(a, "horizontal").as_deref() { Some("left") => Align::Left, Some("center") => Align::Center, Some("right") => Align::Right, _ => Align::Auto };
                    }
                }
                _ => {}
            },
            Node::Close(name) if bare(name) == section => section = "",
            _ => {}
        }
    }
    xfs
}

/// Le stringhe condivise: il testo di ogni «si», senza la fonetica.
fn read_shared(xml: &str) -> Vec<String> {
    let (mut v, mut s, mut t, mut skip) = (Vec::new(), String::new(), false, false);
    for n in Xml(xml) {
        match n {
            Node::Open(name, _, empty) => match bare(name) {
                "si" if empty => v.push(String::new()),
                "rPh" => skip = !empty,
                "t" => t = !empty,
                _ => {}
            },
            Node::Close(name) => match bare(name) {
                "si" => v.push(core::mem::take(&mut s)),
                "rPh" => skip = false,
                "t" => t = false,
                _ => {}
            },
            Node::Text(x) if t && !skip => s.push_str(&unescape(x)),
            Node::Text(_) => {}
        }
    }
    v
}

/// Toglie i prefissi che Excel mette davanti alle funzioni nuove.
fn clean(f: &str) -> String {
    f.replace("_xlfn.", "").replace("_xlws.", "")
}

/// Excel vuole un prefisso davanti alle funzioni venute dopo il 2007.
fn newer(f: &str, prefix: &str) -> String {
    let mut o = String::from(f);
    for n in ["CONCAT", "IFS", "IFNA", "XLOOKUP", "TEXTJOIN", "MAXIFS", "MINIFS", "DAYS"] {
        let (mut fatto, mut resto) = (String::new(), &o[..]);
        while let Some(i) = resto.find(&format!("{n}(")) {
            fatto.push_str(&resto[..i]);
            // Solo il nome intero: in «SUMIFS(» non c'è «IFS(».
            if !fatto.ends_with(|c: char| c.is_alphanumeric() || c == '.' || c == '_') { fatto.push_str(prefix); }
            fatto.push_str(n);
            resto = &resto[i + n.len()..];
        }
        fatto.push_str(resto);
        o = fatto;
    }
    o
}

fn read_sheet(xml: &str, sheet: &mut Sheet, shared: &[String], styles: &[Style], n: &mut usize) -> Result<(), Bad> {
    // La cella che si sta leggendo: posto, tipo, stile, valore, formula.
    let (mut at, mut kind, mut style, mut value, mut form) = ((0u32, 0u16), String::new(), 0, String::new(), None::<String>);
    let mut inside = "";
    let mut masters: BTreeMap<String, (String, u32, u16)> = BTreeMap::new();
    let mut si = None;
    let mut row = 0u32;
    let mut col = 0u32;
    for node in Xml(xml) {
        match node {
            Node::Open(name, a, empty) => match bare(name) {
                "row" => {
                    row = attr(a, "r").and_then(|v| v.parse::<u32>().ok()).map_or(row + 1, |v| v).max(1);
                    col = 0;
                }
                "c" => {
                    at = match attr(a, "r").as_deref().and_then(formula::lex).as_deref() {
                        Some([(Tok::Ref(Ref { a, .. }), ..)]) => (a.row.ok_or(Bad)?, a.col.ok_or(Bad)?),
                        _ => (row.max(1) - 1, col.min(MAXC as u32 - 1) as u16),
                    };
                    col = at.1 as u32 + 1;
                    kind = attr(a, "t").unwrap_or_default();
                    style = attr(a, "s").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
                    value.clear();
                    (form, si) = (None, None);
                    if empty {
                        if let Some(&s) = styles.get(style).filter(|s| **s != Style::default()) {
                            *n += 1;
                            Book::load(sheet, at.0, at.1, "", s);
                        }
                    }
                }
                "v" if !empty => inside = "v",
                "t" if !empty => inside = "t",
                "f" => {
                    si = attr(a, "si").filter(|_| attr(a, "t").as_deref() == Some("shared"));
                    form = Some(String::new());
                    if !empty { inside = "f"; }
                }
                "col" => {
                    let num = |k: &str| attr(a, k).and_then(|v| v.parse::<f64>().ok());
                    if let (Some(a0), Some(a1), Some(w), true) = (num("min"), num("max"), num("width"), attr(a, "customWidth").is_some()) {
                        // Excel ripete la larghezza fino all'ultima colonna: ci si ferma prima.
                        for c in (a0 as u32).max(1)..=(a1 as u32).min(a0 as u32 + 255) {
                            sheet.widths.insert((c - 1).min(MAXC as u32 - 1) as u16, (w * 256.0) as u16);
                        }
                    }
                }
                "pane" if attr(a, "state").is_some_and(|s| s.starts_with("frozen")) => {
                    let num = |k: &str| attr(a, k).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
                    sheet.freeze = (num("ySplit") as u32, num("xSplit") as u16);
                }
                _ => {}
            },
            Node::Text(x) => match inside {
                "v" | "t" => value.push_str(&unescape(x)),
                "f" => if let Some(f) = &mut form { f.push_str(&unescape(x)) },
                _ => {}
            },
            Node::Close(name) => match bare(name) {
                "v" | "t" | "f" => inside = "",
                "c" => {
                    let input = match (form.take(), &si) {
                        (Some(f), Some(i)) if !f.is_empty() => {
                            masters.insert(i.clone(), (f.clone(), at.0, at.1));
                            format!("={}", clean(&f))
                        }
                        (Some(f), Some(i)) if f.is_empty() => match masters.get(i) {
                            Some((f, r, c)) => formula::shift(&format!("={}", clean(f)), at.0 as i64 - *r as i64, at.1 as i64 - *c as i64),
                            None => value.clone(),
                        },
                        (Some(f), _) if !f.is_empty() => format!("={}", clean(&f)),
                        _ => match kind.as_str() {
                            "s" => value.parse::<usize>().ok().and_then(|i| shared.get(i)).ok_or(Bad)?.clone(),
                            "b" => (if value == "1" { "TRUE" } else { "FALSE" }).into(),
                            _ => value.clone(),
                        },
                    };
                    *n += 1;
                    if *n > CELLS_MAX || input.len() > CELL_MAX { return Result::Err(Bad); }
                    let mut s = styles.get(style).copied().unwrap_or_default();
                    // Un testo che sembra un numero resta testo.
                    if matches!(kind.as_str(), "s" | "str" | "inlineStr") && !input.starts_with('=') && input.parse::<f64>().is_ok() { s.fmt = Fmt::new(Kind::Text, 0, false); }
                    Book::load(sheet, at.0, at.1, &input, s);
                }
                _ => {}
            },
        }
    }
    Ok(())
}

fn read_xlsx(data: &[u8], names: &mut Vec<String>) -> Result<Vec<Sheet>, Bad> {
    let book = part(data, "xl/workbook.xml").ok_or(Bad)?;
    let rels = part(data, "xl/_rels/workbook.xml.rels").ok_or(Bad)?;
    let mut targets = BTreeMap::new();
    for n in Xml(&rels) {
        if let Node::Open(name, a, _) = n {
            if let (true, Some(id), Some(t)) = (bare(name) == "Relationship", attr(a, "Id"), attr(a, "Target")) {
                targets.insert(id, t.strip_prefix('/').map_or_else(|| format!("xl/{t}"), Into::into));
            }
        }
    }
    let shared = part(data, "xl/sharedStrings.xml").map(|x| read_shared(&x)).unwrap_or_default();
    let styles = part(data, "xl/styles.xml").map(|x| read_styles(&x, names)).unwrap_or_default();
    let (mut sheets, mut n) = (Vec::new(), 0);
    for node in Xml(&book) {
        let Node::Open(name, a, _) = node else { continue };
        if bare(name) != "sheet" { continue; }
        let mut sheet = Sheet { name: attr(a, "name").ok_or(Bad)?, ..Sheet::default() };
        let id = attr(a, "r:id").ok_or(Bad)?;
        let xml = part(data, targets.get(&id).ok_or(Bad)?).ok_or(Bad)?;
        read_sheet(&xml, &mut sheet, &shared, &styles, &mut n)?;
        leggi_extra(&xml, &mut sheet);
        leggi_grafici(data, targets.get(&id).map_or("", |t| t.as_str()), &mut sheet);
        sheets.push(sheet);
    }
    Ok(sheets)
}

const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
const NS: &str = "http://schemas.openxmlformats.org";

fn write_xlsx(b: &Book) -> Result<Vec<u8>, Bad> {
    // Gli stili usati, ognuno con il suo posto in cellXfs (0: quello normale).
    let mut styles: BTreeMap<Style, usize> = BTreeMap::new();
    for c in b.sheets.iter().flat_map(|s| s.cells.values()) {
        if c.style != Style::default() {
            let n = styles.len() + 1;
            styles.entry(c.style).or_insert(n);
        }
    }
    let mut parts: Vec<(String, String)> = Vec::new();
    let (mut names, mut rels, mut types) = (String::new(), String::new(), String::new());
    let mut quanti = 0;
    for (i, s) in b.sheets.iter().enumerate() {
        let k = i + 1;
        names.push_str(&format!("<sheet name=\"{}\" sheetId=\"{k}\" r:id=\"rId{k}\"/>", esc(&s.name)));
        rels.push_str(&format!("<Relationship Id=\"rId{k}\" Type=\"{NS}/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{k}.xml\"/>"));
        types.push_str(&format!("<Override PartName=\"/xl/worksheets/sheet{k}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>"));
        let mut x = format!("{HEAD}<worksheet xmlns=\"{NS}/spreadsheetml/2006/main\">");
        let (fr, fc) = s.freeze;
        if (fr, fc) != (0, 0) {
            x.push_str(&format!("<sheetViews><sheetView workbookViewId=\"0\"><pane xSplit=\"{fc}\" ySplit=\"{fr}\" topLeftCell=\"{}\" state=\"frozen\"/></sheetView></sheetViews>", cell_name(fr, fc)));
        }
        if !s.widths.is_empty() {
            x.push_str("<cols>");
            for (c, w) in &s.widths {
                x.push_str(&format!("<col min=\"{0}\" max=\"{0}\" width=\"{1}\" customWidth=\"1\"/>", c + 1, numfmt::fixed(*w as f64 / 256.0, 2)));
            }
            x.push_str("</cols>");
        }
        x.push_str("<sheetData>");
        let mut row = None;
        for (&(r, c), cell) in &s.cells {
            if row != Some(r) {
                if row.is_some() { x.push_str("</row>"); }
                x.push_str(&format!("<row r=\"{}\"{}>", r + 1, if s.extra.hidden.contains(&r) { " hidden=\"1\"" } else { "" }));
                row = Some(r);
            }
            x.push_str(&format!("<c r=\"{}\"", cell_name(r, c)));
            if let Some(n) = styles.get(&cell.style) { x.push_str(&format!(" s=\"{n}\"")); }
            // Il valore calcolato va accanto alla formula: chi legge senza calcolare lo vede.
            let v = b.value(i, r, c);
            let f = cell.input.strip_prefix('=').filter(|_| cell.expr.is_some());
            match &v {
                Value::Empty => x.push_str("/>"),
                _ => {
                    let (t, body) = match &v {
                        Value::Num(n) => ("", format!("{n}")),
                        Value::Bool(t) => (" t=\"b\"", format!("{}", *t as u8)),
                        Value::Error(e) => (" t=\"e\"", e.code().into()),
                        Value::Text(t) if f.is_some() => (" t=\"str\"", esc(t)),
                        Value::Text(t) => (" t=\"inlineStr\"", esc(t)),
                        Value::Empty => ("", String::new()),
                    };
                    x.push_str(t);
                    x.push('>');
                    if let Some(f) = f { x.push_str(&format!("<f>{}</f>", esc(&newer(f, "_xlfn.")))); }
                    if t == " t=\"inlineStr\"" { x.push_str(&format!("<is><t xml:space=\"preserve\">{body}</t></is>")); } else { x.push_str(&format!("<v>{body}</v>")); }
                    x.push_str("</c>");
                }
            }
        }
        if row.is_some() { x.push_str("</row>"); }
        x.push_str("</sheetData>");
        scrivi_extra(&s.extra, &mut x);
        if !s.grafici.is_empty() {
            x.push_str(&format!("<drawing xmlns:r=\"{NS}/officeDocument/2006/relationships\" r:id=\"rIdG\"/>"));
            scrivi_grafici(s, k, &mut quanti, &mut parts, &mut types);
        }
        x.push_str("</worksheet>");
        parts.push((format!("xl/worksheets/sheet{k}.xml"), x));
    }
    let n = b.sheets.len();
    rels.push_str(&format!("<Relationship Id=\"rId{}\" Type=\"{NS}/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>", n + 1));
    // Stili: un carattere, un fondo e un formato per ogni stile usato.
    let mut list: Vec<(&Style, &usize)> = styles.iter().collect();
    list.sort_by_key(|x| *x.1);
    let (mut fmts, mut fonts, mut fills, mut xfs) = (String::new(), String::new(), String::new(), String::new());
    for (s, &k) in &list {
        let color = |tag: &str, c: u32| if c == 0 { String::new() } else { format!("<{tag} rgb=\"FF{:06X}\"/>", c & 0xFF_FFFF) };
        fmts.push_str(&format!("<numFmt numFmtId=\"{}\" formatCode=\"{}\"/>", 163 + k, esc(&code(s.fmt))));
        fonts.push_str(&format!("<font>{}{}{}<sz val=\"11\"/>{}<name val=\"{}\"/></font>", if s.bold { "<b/>" } else { "" }, if s.italic { "<i/>" } else { "" }, if s.underline { "<u/>" } else { "" }, color("color", s.color), esc(b.font_name(s.font).unwrap_or("Calibri"))));
        fills.push_str(&if s.fill == 0 { "<fill><patternFill patternType=\"none\"/></fill>".into() } else { format!("<fill><patternFill patternType=\"solid\">{}</patternFill></fill>", color("fgColor", s.fill)) });
        let align = match s.align { Align::Auto => String::new(), a => format!("<alignment horizontal=\"{}\"/>", match a { Align::Left => "left", Align::Center => "center", _ => "right" }) };
        let num = if s.fmt == Fmt::default() { 0 } else { 163 + k };
        xfs.push_str(&format!("<xf numFmtId=\"{num}\" fontId=\"{k}\" fillId=\"{}\" borderId=\"{}\" xfId=\"0\" applyNumberFormat=\"1\" applyAlignment=\"1\">{align}</xf>", k + 1, s.border as u8));
    }
    let c = list.len() + 1;
    let styles_xml = format!("{HEAD}<styleSheet xmlns=\"{NS}/spreadsheetml/2006/main\"><numFmts count=\"{}\">{fmts}</numFmts><fonts count=\"{c}\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font>{fonts}</fonts><fills count=\"{}\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill>{fills}</fills><borders count=\"2\"><border/><border><left style=\"thin\"/><right style=\"thin\"/><top style=\"thin\"/><bottom style=\"thin\"/></border></borders><cellStyleXfs count=\"1\"><xf/></cellStyleXfs><cellXfs count=\"{c}\"><xf xfId=\"0\"/>{xfs}</cellXfs>{DXFS}</styleSheet>", list.len(), c + 1);
    parts.push(("xl/styles.xml".into(), styles_xml));
    parts.push(("xl/workbook.xml".into(), format!("{HEAD}<workbook xmlns=\"{NS}/spreadsheetml/2006/main\" xmlns:r=\"{NS}/officeDocument/2006/relationships\"><sheets>{names}</sheets><calcPr calcId=\"0\" fullCalcOnLoad=\"1\"/></workbook>")));
    parts.push(("xl/_rels/workbook.xml.rels".into(), format!("{HEAD}<Relationships xmlns=\"{NS}/package/2006/relationships\">{rels}</Relationships>")));
    parts.push(("_rels/.rels".into(), format!("{HEAD}<Relationships xmlns=\"{NS}/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"{NS}/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>")));
    parts.push(("[Content_Types].xml".into(), format!("{HEAD}<Types xmlns=\"{NS}/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/><Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>{types}</Types>")));
    let parts: Vec<(&str, String)> = parts.iter().map(|(n, d)| (n.as_str(), d.clone())).collect();
    pack(&parts)
}

// ---- filtri, celle unite, colori secondo il valore ---------------------------------------------

/// I fondi delle regole: rosso, verde, giallo (dxfId 0, 1, 2).
const DXFS: &str = "<dxfs count=\"3\"><dxf><fill><patternFill><bgColor rgb=\"FFFFC7CE\"/></patternFill></fill></dxf><dxf><fill><patternFill><bgColor rgb=\"FFC6EFCE\"/></patternFill></fill></dxf><dxf><fill><patternFill><bgColor rgb=\"FFFFEB9C\"/></patternFill></fill></dxf></dxfs>";

fn riferimento(a: Area) -> String {
    format!("{}:{}", cell_name(a.0, a.1), cell_name(a.2, a.3))
}

fn area_di(s: &str) -> Option<Area> {
    let mut r = None;
    for (t, ..) in formula::lex(s)? {
        if let Tok::Ref(x) = t { r = Some(x.area()); }
    }
    r
}

fn scrivi_extra(e: &Extra, x: &mut String) {
    if let Some(f) = &e.filtro {
        x.push_str(&format!("<autoFilter ref=\"{}\">", riferimento(f.area)));
        for (&c, v) in &f.tieni {
            x.push_str(&format!("<filterColumn colId=\"{}\"><filters{}>", c.saturating_sub(f.area.1), if v.contains("") { " blank=\"1\"" } else { "" }));
            for t in v.iter().filter(|t| !t.is_empty()) {
                x.push_str(&format!("<filter val=\"{}\"/>", esc(t)));
            }
            x.push_str("</filters></filterColumn>");
        }
        x.push_str("</autoFilter>");
    }
    if !e.unite.is_empty() {
        x.push_str(&format!("<mergeCells count=\"{}\">", e.unite.len()));
        for &a in &e.unite {
            x.push_str(&format!("<mergeCell ref=\"{}\"/>", riferimento(a)));
        }
        x.push_str("</mergeCells>");
    }
    for (i, &(a, k)) in e.regole.iter().enumerate() {
        let regola = match k {
            Regola::Negativi => "type=\"cellIs\" dxfId=\"0\" operator=\"lessThan\"><formula>0</formula>",
            Regola::SopraMedia => "type=\"aboveAverage\" dxfId=\"1\">",
            Regola::SottoMedia => "type=\"aboveAverage\" dxfId=\"2\" aboveAverage=\"0\">",
            Regola::Doppioni => "type=\"duplicateValues\" dxfId=\"0\">",
            Regola::Scala => "type=\"colorScale\"><colorScale><cfvo type=\"min\"/><cfvo type=\"percentile\" val=\"50\"/><cfvo type=\"max\"/><color rgb=\"FFF8696B\"/><color rgb=\"FFFFEB84\"/><color rgb=\"FF63BE7B\"/></colorScale>",
            Regola::Barre => "type=\"dataBar\"><dataBar><cfvo type=\"min\"/><cfvo type=\"max\"/><color rgb=\"FF638EC6\"/></dataBar>",
        };
        x.push_str(&format!("<conditionalFormatting sqref=\"{}\"><cfRule priority=\"{}\" {regola}</cfRule></conditionalFormatting>", riferimento(a), i + 1));
    }
}

fn leggi_extra(xml: &str, s: &mut Sheet) {
    let (mut col, mut area) = (0u16, None::<Area>);
    for n in Xml(xml) {
        let Node::Open(tag, a, _) = n else { continue };
        let e = &mut s.extra;
        match bare(tag) {
            "row" if attr(a, "hidden").as_deref() == Some("1") => {
                if let Some(r) = attr(a, "r").and_then(|r| r.parse::<u32>().ok()).filter(|&r| r >= 1 && r <= MAXR) { e.hidden.insert(r - 1); }
            }
            "autoFilter" => e.filtro = attr(a, "ref").and_then(|r| area_di(&r)).map(|area| Filtro { area, tieni: BTreeMap::new() }),
            "filterColumn" => col = attr(a, "colId").and_then(|v| v.parse().ok()).unwrap_or(0),
            "filters" | "filter" => {
                if let Some(f) = &mut e.filtro {
                    let v = f.tieni.entry(f.area.1.saturating_add(col)).or_default();
                    if let Some(t) = attr(a, "val") { v.insert(t); }
                    if attr(a, "blank").as_deref() == Some("1") { v.insert(String::new()); }
                }
            }
            "mergeCell" => {
                if let Some(q) = attr(a, "ref").and_then(|r| area_di(&r)).filter(|_| e.unite.len() < 2000) { e.unite.push(q); }
            }
            "conditionalFormatting" => area = attr(a, "sqref").and_then(|r| area_di(r.split(' ').next().unwrap_or(""))),
            "cfRule" => {
                let k = match attr(a, "type").as_deref() {
                    Some("cellIs") if attr(a, "operator").as_deref() == Some("lessThan") => Some(Regola::Negativi),
                    Some("aboveAverage") => Some(if attr(a, "aboveAverage").as_deref() == Some("0") { Regola::SottoMedia } else { Regola::SopraMedia }),
                    Some("duplicateValues") => Some(Regola::Doppioni),
                    Some("colorScale") => Some(Regola::Scala),
                    Some("dataBar") => Some(Regola::Barre),
                    _ => None,
                };
                if let (Some(q), Some(k)) = (area, k) { if e.regole.len() < 64 { e.regole.push((q, k)); } }
            }
            _ => {}
        }
    }
}

// ---- grafici in xlsx ---------------------------------------------------------------------------

const DRAW: &str = "http://schemas.openxmlformats.org/drawingml/2006";

/// Il disegno del foglio `k` e un file per grafico: Excel e Calc li rifanno dalle celle.
fn scrivi_grafici(s: &Sheet, k: usize, quanti: &mut usize, parts: &mut Vec<(String, String)>, types: &mut String) {
    let rel = |id: &str, tipo: &str, t: String| format!("<Relationship Id=\"{id}\" Type=\"{NS}/officeDocument/2006/relationships/{tipo}\" Target=\"{t}\"/>");
    let rels = |v: &str| format!("{HEAD}<Relationships xmlns=\"{NS}/package/2006/relationships\">{v}</Relationships>");
    let foglio = format!("'{}'!", s.name.replace('\'', "''"));
    let (mut anchors, mut drels) = (String::new(), String::new());
    for (i, g) in s.grafici.iter().enumerate() {
        *quanti += 1;
        let n = *quanti;
        let punto = |tag: &str, r: u32, c: u16| format!("<xdr:{tag}><xdr:col>{c}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{r}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:{tag}>");
        let fine = (g.pos.0 + (g.misura.1 as u32 + 11) / 23, g.pos.1.saturating_add((g.misura.0 + 39) / 78));
        anchors.push_str(&format!("<xdr:twoCellAnchor>{}{}<xdr:graphicFrame macro=\"\"><xdr:nvGraphicFramePr><xdr:cNvPr id=\"{}\" name=\"Grafico {n}\"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/></xdr:xfrm><a:graphic><a:graphicData uri=\"{DRAW}/chart\"><c:chart xmlns:c=\"{DRAW}/chart\" r:id=\"rId{}\"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:twoCellAnchor>", punto("from", g.pos.0, g.pos.1), punto("to", fine.0, fine.1), i + 2, i + 1));
        drels.push_str(&rel(&format!("rId{}", i + 1), "chart", format!("../charts/chart{n}.xml")));
        // Le serie come le legge `Book::serie`: riga dei nomi, colonna delle categorie.
        let (r0, c0, r1, c1) = g.area;
        let parola = |r: u32, c: u16| s.cells.get(&(r, c)).is_some_and(|x| x.expr.is_none() && !x.input.is_empty() && x.input.parse::<f64>().is_err());
        let testa = r1 > r0 && (c0 + (c1 > c0) as u16..=c1).any(|c| parola(r0, c));
        let da = r0 + testa as u32;
        let nomi = c1 > c0 && (da..=r1).any(|r| parola(r, c0));
        let area = |c: u16, a: u32, b: u32| format!("{}${}${}:${}${}", esc(&foglio), col_name(c), a + 1, col_name(c), b + 1);
        let mut serie = String::new();
        for (j, c) in (c0 + nomi as u16..=c1).filter(|&c| s.cells.range((da, c)..=(r1, c)).any(|x| x.0 .1 == c && !x.1.input.is_empty() && !parola(x.0 .0, c))).take(12).enumerate() {
            serie.push_str(&format!("<c:ser><c:idx val=\"{j}\"/><c:order val=\"{j}\"/>"));
            if testa { serie.push_str(&format!("<c:tx><c:strRef><c:f>{}${}${}</c:f></c:strRef></c:tx>", esc(&foglio), col_name(c), r0 + 1)); }
            // Senza colore scritto, Calc non disegna le colonne.
            let tinta = ["2A5BD7", "E07A2F", "2E9E5B", "6A45D0", "C8414B", "B8860B"][j % 6];
            let pieno = format!("<a:solidFill><a:srgbClr val=\"{tinta}\"/></a:solidFill>");
            match g.tipo {
                Tipo::Torta => {}
                Tipo::Linee => serie.push_str(&format!("<c:spPr><a:ln w=\"28575\">{pieno}</a:ln></c:spPr>")),
                _ => serie.push_str(&format!("<c:spPr>{pieno}</c:spPr>")),
            }
            if nomi { serie.push_str(&format!("<c:cat><c:strRef><c:f>{}</c:f></c:strRef></c:cat>", area(c0, da, r1))); }
            serie.push_str(&format!("<c:val><c:numRef><c:f>{}</c:f></c:numRef></c:val></c:ser>", area(c, da, r1)));
        }
        let assi = "<c:axId val=\"1\"/><c:axId val=\"2\"/>";
        let corpo = match g.tipo {
            Tipo::Torta => format!("<c:pieChart><c:varyColors val=\"1\"/>{serie}</c:pieChart>"),
            Tipo::Linee => format!("<c:lineChart><c:grouping val=\"standard\"/>{serie}<c:marker val=\"1\"/>{assi}</c:lineChart>"),
            t => format!("<c:barChart><c:barDir val=\"{}\"/><c:grouping val=\"clustered\"/><c:varyColors val=\"0\"/>{serie}{assi}</c:barChart>", if t == Tipo::Barre { "bar" } else { "col" }),
        };
        let asse = |tag: &str, id: u8, altro: u8, dove: &str, griglia: &str| format!("<c:{tag}><c:axId val=\"{id}\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"{dove}\"/>{griglia}<c:crossAx val=\"{altro}\"/></c:{tag}>");
        let assi = if g.tipo == Tipo::Torta { String::new() } else { format!("{}{}", asse("catAx", 1, 2, "b", ""), asse("valAx", 2, 1, "l", "<c:majorGridlines/>")) };
        let titolo = if g.titolo.is_empty() { "<c:autoTitleDeleted val=\"1\"/>".into() } else { format!("<c:title><c:tx><c:rich><a:bodyPr/><a:p><a:r><a:t>{}</a:t></a:r></a:p></c:rich></c:tx><c:overlay val=\"0\"/></c:title><c:autoTitleDeleted val=\"0\"/>", esc(&g.titolo)) };
        parts.push((format!("xl/charts/chart{n}.xml"), format!("{HEAD}<c:chartSpace xmlns:c=\"{DRAW}/chart\" xmlns:a=\"{DRAW}/main\"><c:chart>{titolo}<c:plotArea><c:layout/>{corpo}{assi}</c:plotArea><c:legend><c:legendPos val=\"b\"/><c:overlay val=\"0\"/></c:legend><c:plotVisOnly val=\"1\"/></c:chart></c:chartSpace>")));
        types.push_str(&format!("<Override PartName=\"/xl/charts/chart{n}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.drawingml.chart+xml\"/>"));
    }
    parts.push((format!("xl/drawings/drawing{k}.xml"), format!("{HEAD}<xdr:wsDr xmlns:xdr=\"{DRAW}/spreadsheetDrawing\" xmlns:a=\"{DRAW}/main\" xmlns:r=\"{NS}/officeDocument/2006/relationships\">{anchors}</xdr:wsDr>")));
    parts.push((format!("xl/drawings/_rels/drawing{k}.xml.rels"), rels(&drels)));
    parts.push((format!("xl/worksheets/_rels/sheet{k}.xml.rels"), rels(&rel("rIdG", "drawing", format!("../drawings/drawing{k}.xml")))));
    types.push_str(&format!("<Override PartName=\"/xl/drawings/drawing{k}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.drawing+xml\"/>"));
}

/// I legami di una parte: identificatore → (che cosa, percorso nel pacco).
fn legami(data: &[u8], di: &str) -> BTreeMap<String, (String, String)> {
    let (dir, nome) = di.rsplit_once('/').unwrap_or(("", di));
    let mut o = BTreeMap::new();
    let Some(x) = part(data, &format!("{dir}/_rels/{nome}.rels")) else { return o };
    for n in Xml(&x) {
        let Node::Open(tag, a, _) = n else { continue };
        if bare(tag) != "Relationship" { continue; }
        let (Some(id), Some(tipo), Some(t)) = (attr(a, "Id"), attr(a, "Type"), attr(a, "Target")) else { continue };
        let pieno = match t.strip_prefix('/') {
            Some(t) => t.into(),
            None => {
                let mut v: Vec<&str> = dir.split('/').collect();
                for p in t.split('/') {
                    if p == ".." { v.pop(); } else { v.push(p); }
                }
                v.join("/")
            }
        };
        o.insert(id, (tipo, pieno));
    }
    o
}

fn leggi_grafici(data: &[u8], foglio: &str, s: &mut Sheet) {
    for (tipo, disegno) in legami(data, foglio).values() {
        let Some(x) = part(data, disegno).filter(|_| tipo.ends_with("/drawing")) else { continue };
        let grafici = legami(data, disegno);
        let (mut punti, mut testo, mut lato) = ([(0u32, 0u16); 2], "", 0);
        for n in Xml(&x) {
            match n {
                Node::Open(tag, a, _) => match bare(tag) {
                    "from" => lato = 0,
                    "to" => lato = 1,
                    "col" | "row" => testo = bare(tag),
                    "chart" => {
                        let Some(c) = attr(a, "r:id").and_then(|id| grafici.get(&id)).and_then(|g| part(data, &g.1)) else { continue };
                        let Some(mut g) = leggi_grafico(&c) else { continue };
                        g.pos = punti[0];
                        g.misura = ((punti[1].1.saturating_sub(punti[0].1) as u32 * 78).clamp(160, 2000) as u16, (punti[1].0.saturating_sub(punti[0].0) * 23).clamp(120, 1500) as u16);
                        if s.grafici.len() < 16 { s.grafici.push(g); }
                    }
                    _ => testo = "",
                },
                Node::Text(t) => {
                    let v: u32 = t.trim().parse().unwrap_or(0);
                    match testo {
                        "col" => punti[lato].1 = v.min(MAXC as u32 - 1) as u16,
                        "row" => punti[lato].0 = v.min(MAXR - 1),
                        _ => {}
                    }
                    testo = "";
                }
                _ => {}
            }
        }
    }
}

/// Tipo, titolo e l'area che copre tutti i riferimenti delle serie.
fn leggi_grafico(x: &str) -> Option<Grafico> {
    let (mut tipo, mut titolo, mut area, mut dentro, mut disegno) = (None, String::new(), None::<(u32, u16, u32, u16)>, "", false);
    for n in Xml(x) {
        match n {
            Node::Open(tag, a, _) => {
                dentro = bare(tag);
                match dentro {
                    "barChart" | "bar3DChart" => tipo = Some(Tipo::Colonne),
                    "lineChart" | "areaChart" | "scatterChart" => tipo = Some(Tipo::Linee),
                    "pieChart" | "pie3DChart" | "doughnutChart" => tipo = Some(Tipo::Torta),
                    "barDir" if attr(a, "val").as_deref() == Some("bar") => tipo = Some(Tipo::Barre),
                    "plotArea" => disegno = true,
                    _ => {}
                }
            }
            Node::Text(t) if dentro == "t" && !disegno => titolo.push_str(&unescape(t)),
            Node::Text(t) if dentro == "f" => {
                let f = unescape(t);
                let ultimo = f.rsplit('!').next().unwrap_or("").replace('$', "");
                for (tok, ..) in formula::lex(&ultimo).unwrap_or_default() {
                    if let Tok::Ref(r) = tok {
                        let q = r.area();
                        area = Some(area.map_or(q, |v| (v.0.min(q.0), v.1.min(q.1), v.2.max(q.2), v.3.max(q.3))));
                    }
                }
            }
            _ => {}
        }
    }
    Some(Grafico { tipo: tipo?, area: area?, titolo, pos: (0, 0), misura: (0, 0) })
}

// ---- ods -------------------------------------------------------------------------------------

/// «of:=SUM([.A1:.B2];[$Foglio2.C3])» → «=SUM(A1:B2,Foglio2!C3)».
fn from_odf(f: &str) -> String {
    let f = f.split_once(":=").map_or_else(|| f.strip_prefix('=').unwrap_or(f), |x| x.1);
    let (mut o, mut q) = (String::from("="), false);
    let mut it = f.chars();
    while let Some(c) = it.next() {
        match c {
            '"' => {
                q = !q;
                o.push(c);
            }
            '[' if !q => {
                let inner: String = it.by_ref().take_while(|&c| c != ']').collect();
                for (k, end) in inner.split(':').enumerate() {
                    if k > 0 { o.push(':'); }
                    let (sheet, cell) = end.rsplit_once('.').unwrap_or(("", end));
                    let sheet = sheet.trim_start_matches('$');
                    if !sheet.is_empty() && k == 0 {
                        o.push_str(sheet);
                        o.push('!');
                    }
                    o.push_str(cell);
                }
            }
            ';' if !q => o.push(','),
            c => o.push(c),
        }
    }
    clean(&o.replace("COM.MICROSOFT.", "").replace("ORG.OPENOFFICE.", ""))
}

fn to_odf(f: &str) -> String {
    let body = &f[1..];
    let body = &*newer(body, "COM.MICROSOFT.");
    let Some(toks) = formula::lex(body) else { return format!("of:{f}") };
    let (mut o, mut at) = (String::from("of:="), 0);
    for (t, a, z) in toks {
        let new = match t {
            Tok::Ref(r) => {
                let end = |e: formula::End, sheet: &str| format!("{sheet}.{}", Ref { sheet: None, a: e, b: None }.text());
                let sheet = r.sheet.as_ref().map(|s| if s.chars().all(char::is_alphanumeric) { format!("${s}") } else { format!("$'{}'", s.replace('\'', "''")) }).unwrap_or_default();
                Some(match r.b { Some(b) => format!("[{}:{}]", end(r.a, &sheet), end(b, "")), None => format!("[{}]", end(r.a, &sheet)) })
            }
            Tok::Sep => Some(";".into()),
            _ => None,
        };
        o.push_str(&body[at..a]);
        o.push_str(new.as_deref().unwrap_or(&body[a..z]));
        at = z;
    }
    o.push_str(&body[at..]);
    o
}

fn length_mm(s: &str) -> Option<f64> {
    let n = s.trim_end_matches(char::is_alphabetic);
    let k = match &s[n.len()..] { "cm" => 10.0, "mm" => 1.0, "in" => 25.4, "pt" => 25.4 / 72.0, _ => return None };
    Some(n.parse::<f64>().ok()? * k)
}

/// Gli stili automatici: celle (per nome) e larghezze delle colonne.
fn ods_styles(xml: &str, fonts: &mut Vec<String>) -> (BTreeMap<String, Style>, BTreeMap<String, u16>) {
    let (mut cells, mut cols) = (BTreeMap::new(), BTreeMap::new());
    let mut data: BTreeMap<String, Fmt> = BTreeMap::new();
    let (mut name, mut cur, mut fmt, mut kind) = (String::new(), Style::default(), String::new(), None);
    for n in Xml(xml) {
        match n {
            Node::Open(tag, a, empty) => match tag {
                "number:number-style" | "number:currency-style" | "number:percentage-style" | "number:date-style" | "number:time-style" | "number:text-style" => {
                    fmt = attr(a, "style:name").unwrap_or_default();
                    kind = Some(Fmt::new(match tag {
                        "number:currency-style" => Kind::Currency,
                        "number:percentage-style" => Kind::Percent,
                        "number:date-style" => Kind::Date,
                        "number:time-style" => Kind::Time,
                        "number:text-style" => Kind::Text,
                        _ => Kind::General,
                    }, 0, false));
                }
                "number:number" | "number:scientific-number" => {
                    if let Some(k) = &mut kind {
                        if let Some(d) = attr(a, "number:decimal-places").and_then(|v| v.parse().ok()) {
                            k.decimals = d;
                            if k.kind == Kind::General { k.kind = Kind::Number; }
                        }
                        k.thousands = attr(a, "number:grouping").as_deref() == Some("true");
                        if k.thousands && k.kind == Kind::General { k.kind = Kind::Number; }
                        if tag == "number:scientific-number" { k.kind = Kind::Scientific; }
                    }
                }
                "number:seconds" => if let Some(k) = &mut kind { if k.kind == Kind::Time { k.decimals = 1; } },
                "style:style" => {
                    name = attr(a, "style:name").unwrap_or_default();
                    cur = Style { fmt: attr(a, "style:data-style-name").and_then(|d| data.get(&d).copied()).unwrap_or_default(), ..Style::default() };
                    if empty { cells.insert(name.clone(), cur); }
                }
                "style:table-column-properties" => {
                    // Un carattere di Excel è circa 2 mm.
                    if let Some(mm) = attr(a, "style:column-width").and_then(|w| length_mm(&w)) { cols.insert(name.clone(), (mm / 2.0 * 256.0) as u16); }
                }
                "style:text-properties" => {
                    cur.bold = attr(a, "fo:font-weight").as_deref() == Some("bold");
                    cur.italic = attr(a, "fo:font-style").as_deref() == Some("italic");
                    cur.underline = attr(a, "style:text-underline-style").is_some_and(|v| v != "none");
                    cur.font = attr(a, "fo:font-family").or_else(|| attr(a, "style:font-name")).map_or(0, |v| font_id(fonts, &v));
                    cur.color = attr(a, "fo:color").map_or(0, |v| rgb_attr(&v));
                    if cur.color & 0xFF_FFFF == 0 { cur.color = 0; }
                }
                "style:table-cell-properties" => {
                    cur.fill = attr(a, "fo:background-color").filter(|v| v.starts_with('#')).map_or(0, |v| rgb_attr(&v));
                    cur.border = attr(a, "fo:border").or_else(|| attr(a, "fo:border-bottom")).is_some_and(|v| v != "none");
                }
                "style:paragraph-properties" => {
                    cur.align = match attr(a, "fo:text-align").as_deref() { Some("start") => Align::Left, Some("center") => Align::Center, Some("end") => Align::Right, _ => Align::Auto };
                }
                _ => {}
            },
            Node::Close(tag) => {
                if tag == "style:style" { cells.insert(name.clone(), cur); }
                if tag.starts_with("number:") && tag.ends_with("-style") {
                    if let Some(k) = kind.take() { data.insert(core::mem::take(&mut fmt), k); }
                }
            }
            Node::Text(_) => {}
        }
    }
    (cells, cols)
}

/// I minuti dal 1/1/2026 come li vogliono i file, e il contrario (0: non si sa).
fn stamp(q: u32) -> String {
    let (y, m, d) = numfmt::civil(20454 + (q / 1440) as i64);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:00", q / 60 % 24, q % 60)
}

fn minutes(s: &str) -> u32 {
    let n: Vec<i64> = s.split(|c: char| !c.is_ascii_digit()).filter_map(|x| x.parse().ok()).collect();
    match n[..] {
        [y, m, d, h, mi, ..] if (2026..3000).contains(&y) => ((numfmt::days(y, m, d) - 20454) * 1440 + h * 60 + mi) as u32,
        _ => 0,
    }
}

fn read_ods(data: &[u8], fonts: &mut Vec<String>) -> Result<Vec<Sheet>, Bad> {
    let xml = part(data, "content.xml").ok_or(Bad)?;
    let (styles, widths) = ods_styles(&xml, fonts);
    let (mut sheets, mut n) = (Vec::<Sheet>::new(), 0usize);
    let (mut r, mut c, mut col, mut rows) = (0u32, 0u32, 0u32, 1u32);
    let mut defaults: Vec<(u32, u32, String)> = Vec::new();
    // La cella in lettura: ripetizioni, stile, formula, valore, testo.
    let (mut rep, mut style, mut form, mut val, mut txt, mut ty) = (1u32, String::new(), None, None, String::new(), String::new());
    let (mut in_p, mut paragraphs, mut skip, mut row_cells) = (false, 0, 0u32, Vec::new());
    // Il commento della cella in lettura, e a chi va il prossimo testo (1 chi, 2 quando, 3 che cosa).
    let (mut voci, mut meta): (Vec<crate::Voce>, u8) = (Vec::new(), 0);
    let mut notes: Vec<(u32, u32, Vec<crate::Voce>)> = Vec::new();
    let count = |a: &str, k: &str| attr(a, k).and_then(|v| v.parse::<u32>().ok()).unwrap_or(1).max(1);
    for node in Xml(&xml) {
        match node {
            Node::Open(tag, a, empty) => match tag {
                "table:table" => {
                    sheets.push(Sheet { name: attr(a, "table:name").unwrap_or_default(), ..Sheet::default() });
                    (r, col) = (0, 0);
                    defaults.clear();
                }
                "table:table-column" => {
                    let k = count(a, "table:number-columns-repeated");
                    if let (Some(s), Some(&w)) = (sheets.last_mut(), attr(a, "table:style-name").and_then(|s| widths.get(&s))) {
                        // La larghezza normale di Calc (22,58 mm) non è una scelta.
                        if w.abs_diff(2890) > 40 && k < 256 {
                            for i in col..(col + k).min(MAXC as u32) { s.widths.insert(i as u16, w); }
                        }
                    }
                    if let Some(d) = attr(a, "table:default-cell-style-name").filter(|d| styles.get(d).is_some_and(|s| *s != Style::default())) { defaults.push((col, col + k, d)); }
                    col = col.saturating_add(k);
                }
                "table:table-row" => {
                    (c, rows) = (0, count(a, "table:number-rows-repeated"));
                    row_cells.clear();
                    if empty { r = r.saturating_add(rows); }
                }
                "table:table-cell" | "table:covered-table-cell" => {
                    rep = count(a, "table:number-columns-repeated");
                    style = attr(a, "table:style-name").unwrap_or_default();
                    form = attr(a, "table:formula");
                    ty = attr(a, "office:value-type").unwrap_or_default();
                    val = attr(a, "office:value").or_else(|| attr(a, "office:date-value")).or_else(|| attr(a, "office:time-value")).or_else(|| attr(a, "office:boolean-value"));
                    txt.clear();
                    paragraphs = 0;
                    if empty {
                        if form.is_some() || val.is_some() || !style.is_empty() { row_cells.push((c, rep, style.clone(), form.take(), val.take(), String::new(), ty.clone())); }
                        c = c.saturating_add(rep);
                    }
                }
                "text:p" if skip > 0 => {
                    if let Some(v) = voci.last_mut().filter(|v| !v.testo.is_empty()) { v.testo.push('\n'); }
                    in_p = !empty;
                }
                "text:p" => {
                    if paragraphs > 0 { txt.push('\n'); }
                    paragraphs += 1;
                    in_p = !empty;
                }
                "text:s" => txt.extend(core::iter::repeat_n(' ', count(a, "text:c").min(1024) as usize)),
                "text:tab" => txt.push('\t'),
                "office:annotation" if !empty => {
                    in_p = false;
                    skip += 1;
                    voci.push(crate::Voce::default());
                }
                "dc:creator" if !empty => meta = 1,
                "dc:date" if !empty => meta = 2,
                _ => {}
            },
            Node::Text(x) => {
                if skip == 0 {
                    if in_p { txt.push_str(&unescape(x)); }
                } else if let Some(v) = voci.last_mut() {
                    match meta {
                        1 => v.chi = unescape(x),
                        2 => v.quando = minutes(x),
                        _ if in_p => v.testo.push_str(&unescape(x)),
                        _ => {}
                    }
                }
            }
            Node::Close(tag) => match tag {
                "text:p" => in_p = false,
                "dc:creator" | "dc:date" => meta = 0,
                "office:annotation" => skip = skip.saturating_sub(1),
                "table:table-cell" | "table:covered-table-cell" => {
                    if !voci.is_empty() { notes.push((r, c, core::mem::take(&mut voci))); }
                    row_cells.push((c, rep, style.clone(), form.take(), val.take(), core::mem::take(&mut txt), ty.clone()));
                    c = c.saturating_add(rep);
                }
                "table:table-row" => {
                    let Some(sheet) = sheets.last_mut() else { continue };
                    for (c0, rep, style, form, val, txt, ty) in &row_cells {
                        let mut s = styles.get(style).copied().or_else(|| defaults.iter().find(|d| (d.0..d.1).contains(c0)).and_then(|d| styles.get(&d.2).copied())).unwrap_or_default();
                        let input = match (form, ty.as_str(), val) {
                            (Some(f), ..) => from_odf(f),
                            (None, "date", Some(v)) => {
                                if s.fmt.kind == Kind::General { s.fmt = Fmt::new(Kind::Date, 0, false); }
                                let day = v.split('T').next().unwrap_or(v);
                                numfmt::parse(day, false, 2000).map_or_else(|| v.clone(), |x| format!("{}", x.0))
                            }
                            (None, "time", Some(v)) => {
                                // «PT14H30M00S».
                                let mut secs = 0.0;
                                let mut num = String::new();
                                for ch in v.chars() {
                                    let k = match ch { 'H' => 3600.0, 'M' => 60.0, 'S' => 1.0, '0'..='9' | '.' => { num.push(ch); continue; } _ => continue };
                                    secs += num.parse::<f64>().unwrap_or(0.0) * k;
                                    num.clear();
                                }
                                if s.fmt.kind == Kind::General { s.fmt = Fmt::new(Kind::Time, 0, false); }
                                format!("{}", secs / 86400.0)
                            }
                            (None, "boolean", Some(v)) => (if v == "true" { "TRUE" } else { "FALSE" }).into(),
                            (None, "float" | "percentage" | "currency", Some(v)) => {
                                if s.fmt.kind == Kind::General && ty == "percentage" { s.fmt = Fmt::new(Kind::Percent, 0, false); }
                                if s.fmt.kind == Kind::General && ty == "currency" { s.fmt = Fmt::new(Kind::Currency, 2, true); }
                                v.clone()
                            }
                            _ => {
                                if !txt.is_empty() && txt.parse::<f64>().is_ok() { s.fmt = Fmt::new(Kind::Text, 0, false); }
                                txt.clone()
                            }
                        };
                        if input.is_empty() && s == Style::default() { continue; }
                        // Le ripetizioni enormi in fondo al foglio sono solo formato: si saltano.
                        if input.is_empty() && (*rep > 256 || rows > 256) { continue; }
                        if input.len() > CELL_MAX { return Result::Err(Bad); }
                        for dr in 0..rows.min(MAXR) {
                            for dc in 0..(*rep).min(MAXC as u32) {
                                n += 1;
                                if n > CELLS_MAX { return Result::Err(Bad); }
                                let (row, column) = (r.saturating_add(dr), c0.saturating_add(dc));
                                if row >= MAXR || column >= MAXC as u32 { continue; }
                                let input = if dr + dc > 0 { formula::shift(&input, dr as i64, dc as i64) } else { input.clone() };
                                Book::load(sheet, row, column as u16, &input, s);
                            }
                        }
                    }
                    r = r.saturating_add(rows);
                    for (row, column, v) in notes.drain(..) {
                        if row < MAXR && column < MAXC as u32 { sheet.cells.entry((row, column as u16)).or_default().note = Some(alloc::rc::Rc::new(v)); }
                    }
                }
                _ => {}
            },
        }
    }
    Ok(sheets)
}

fn write_ods(b: &Book) -> Result<Vec<u8>, Bad> {
    let mut styles: BTreeMap<Style, usize> = BTreeMap::new();
    let mut widths: BTreeMap<u16, usize> = BTreeMap::new();
    for s in &b.sheets {
        for c in s.cells.values().filter(|c| c.style != Style::default()) {
            let n = styles.len() + 1;
            styles.entry(c.style).or_insert(n);
        }
        for &w in s.widths.values() {
            let n = widths.len() + 1;
            widths.entry(w).or_insert(n);
        }
    }
    let mut auto = String::new();
    for (&w, &k) in &widths {
        auto.push_str(&format!("<style:style style:name=\"co{k}\" style:family=\"table-column\"><style:table-column-properties style:column-width=\"{}mm\"/></style:style>", numfmt::fixed(w as f64 / 128.0, 2)));
    }
    for (s, &k) in &styles {
        let f = s.fmt;
        let number = format!("<number:number number:decimal-places=\"{}\" number:min-integer-digits=\"1\"{}/>", f.decimals, if f.thousands { " number:grouping=\"true\"" } else { "" });
        let (tag, body) = match f.kind {
            Kind::General => ("", String::new()),
            Kind::Number => ("number", number),
            Kind::Currency => ("currency", format!("{number}<number:text> </number:text><number:currency-symbol>€</number:currency-symbol>")),
            Kind::Percent => ("percentage", format!("{number}<number:text>%</number:text>")),
            Kind::Scientific => ("number", format!("<number:scientific-number number:decimal-places=\"{}\" number:min-integer-digits=\"1\" number:min-exponent-digits=\"2\"/>", f.decimals)),
            Kind::Date => ("date", "<number:day number:style=\"long\"/><number:text>/</number:text><number:month number:style=\"long\"/><number:text>/</number:text><number:year number:style=\"long\"/>".into()),
            Kind::Time => ("time", format!("<number:hours number:style=\"long\"/><number:text>:</number:text><number:minutes number:style=\"long\"/>{}", if f.decimals > 0 { "<number:text>:</number:text><number:seconds number:style=\"long\"/>" } else { "" })),
            Kind::Text => ("text", "<number:text-content/>".into()),
        };
        let data = if tag.is_empty() {
            String::new()
        } else {
            auto.push_str(&format!("<number:{tag}-style style:name=\"N{k}\">{body}</number:{tag}-style>"));
            format!(" style:data-style-name=\"N{k}\"")
        };
        auto.push_str(&format!("<style:style style:name=\"ce{k}\" style:family=\"table-cell\"{data}><style:table-cell-properties{}{}/>", if s.fill != 0 { format!(" fo:background-color=\"#{:06x}\"", s.fill & 0xFF_FFFF) } else { String::new() }, if s.border { " fo:border=\"0.06pt solid #000000\"" } else { "" }));
        if s.align != Align::Auto {
            auto.push_str(&format!("<style:paragraph-properties fo:text-align=\"{}\"/>", match s.align { Align::Left => "start", Align::Center => "center", _ => "end" }));
        }
        auto.push_str("<style:text-properties");
        if s.bold { auto.push_str(" fo:font-weight=\"bold\""); }
        if s.italic { auto.push_str(" fo:font-style=\"italic\""); }
        if s.underline { auto.push_str(" style:text-underline-style=\"solid\""); }
        if s.color != 0 { auto.push_str(&format!(" fo:color=\"#{:06x}\"", s.color & 0xFF_FFFF)); }
        if let Some(n) = b.font_name(s.font) { auto.push_str(&format!(" fo:font-family=\"{}\"", esc(n))); }
        auto.push_str("/></style:style>");
    }
    let mut body = String::new();
    for (i, s) in b.sheets.iter().enumerate() {
        body.push_str(&format!("<table:table table:name=\"{}\">", esc(&s.name)));
        let (rows, cols) = s.cells.keys().fold((0, 0), |m, k| (m.0.max(k.0), m.1.max(k.1)));
        for c in 0..=cols.max(s.widths.keys().next_back().copied().unwrap_or(0)) {
            match s.widths.get(&c) {
                Some(w) => body.push_str(&format!("<table:table-column table:style-name=\"co{}\"/>", widths[w])),
                None => body.push_str("<table:table-column/>"),
            }
        }
        let mut next = 0;
        for r in 0..=rows {
            let line: Vec<(u16, &crate::Cell)> = s.cells.range((r, 0)..=(r, cols)).map(|(k, c)| (k.1, c)).collect();
            if line.is_empty() { continue; }
            if r > next { body.push_str(&format!("<table:table-row table:number-rows-repeated=\"{}\"><table:table-cell/></table:table-row>", r - next)); }
            next = r + 1;
            body.push_str("<table:table-row>");
            let mut at = 0;
            for (c, cell) in line {
                if c > at { body.push_str(&format!("<table:table-cell table:number-columns-repeated=\"{}\"/>", c - at)); }
                at = c + 1;
                body.push_str("<table:table-cell");
                if let Some(k) = styles.get(&cell.style) { body.push_str(&format!(" table:style-name=\"ce{k}\"")); }
                if cell.expr.is_some() { body.push_str(&format!(" table:formula=\"{}\"", esc(&to_odf(&cell.input)))); }
                let v = b.value(i, r, c);
                let mut note = String::new();
                for n in cell.note.iter().flat_map(|n| n.iter()) {
                    note.push_str(&format!("<office:annotation><dc:creator>{}</dc:creator>", esc(&n.chi)));
                    if n.quando > 0 { note.push_str(&format!("<dc:date>{}</dc:date>", stamp(n.quando))); }
                    for line in n.testo.split('\n') { note.push_str(&format!("<text:p>{}</text:p>", esc(line))); }
                    note.push_str("</office:annotation>");
                }
                let text = match &v {
                    Value::Empty => {
                        if note.is_empty() { body.push_str("/>"); } else { body.push_str(&format!(">{note}</table:table-cell>")); }
                        continue;
                    }
                    Value::Num(n) => {
                        match cell.style.fmt.kind {
                            Kind::Date => {
                                let (y, m, d) = numfmt::date_of(*n);
                                body.push_str(&format!(" office:value-type=\"date\" office:date-value=\"{y:04}-{m:02}-{d:02}\""));
                            }
                            Kind::Time => {
                                let secs = libm::round((n - libm::floor(*n)) * 86400.0) as u64;
                                body.push_str(&format!(" office:value-type=\"time\" office:time-value=\"PT{:02}H{:02}M{:02}S\"", secs / 3600, secs / 60 % 60, secs % 60));
                            }
                            Kind::Percent => body.push_str(&format!(" office:value-type=\"percentage\" office:value=\"{n}\"")),
                            Kind::Currency => body.push_str(&format!(" office:value-type=\"currency\" office:currency=\"EUR\" office:value=\"{n}\"")),
                            _ => body.push_str(&format!(" office:value-type=\"float\" office:value=\"{n}\"")),
                        }
                        numfmt::format(*n, cell.style.fmt, false)
                    }
                    Value::Bool(t) => {
                        body.push_str(&format!(" office:value-type=\"boolean\" office:boolean-value=\"{t}\""));
                        b.shown(i, r, c, false)
                    }
                    _ => {
                        body.push_str(" office:value-type=\"string\"");
                        b.shown(i, r, c, false)
                    }
                };
                body.push('>');
                body.push_str(&note);
                for line in text.split('\n') {
                    body.push_str(&format!("<text:p>{}</text:p>", esc(line)));
                }
                body.push_str("</table:table-cell>");
            }
            body.push_str("</table:table-row>");
        }
        body.push_str("</table:table>");
    }
    let ns = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" xmlns:number=\"urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0\" xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" xmlns:of=\"urn:oasis:names:tc:opendocument:xmlns:of:1.2\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\"";
    let content = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-content {ns} office:version=\"1.3\"><office:automatic-styles>{auto}</office:automatic-styles><office:body><office:spreadsheet><table:calculation-settings table:use-regular-expressions=\"false\" table:use-wildcards=\"true\"/>{body}</office:spreadsheet></office:body></office:document-content>");
    let mime = "application/vnd.oasis.opendocument.spreadsheet";
    pack(&[
        ("mimetype", mime.into()),
        ("content.xml", content),
        ("META-INF/manifest.xml", format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.3\"><manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"{mime}\"/><manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/></manifest:manifest>")),
    ])
}
