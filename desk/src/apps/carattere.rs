//! Barrato, carattere, grandezza, interlinea, intestazione e piè di Word e Writer. Il lettore e lo
//! scrittore di `haiku_office` non li conoscono: nel testo viaggiano come segni `U+E600 + parte alta
//! del segno di Carta`, messi e tolti qui nell'XML del pacchetto.
use super::elenchi::{attr, tags};
use super::figure::{parte, rifai};
use super::rimandi;
use super::tabelle::metti;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use haiku_carta::rich::{Segno, ALTO, CORPI, RUN_F, RUN_G, RUN_L, RUN_S, RUN_T, RUN_X};
use haiku_carta::Carta;

fn segno(k: Segno) -> char {
    char::from_u32(ALTO + (k >> 16 & 0x1FF) as u32).unwrap_or(' ')
}

fn alto(c: char) -> Option<Segno> {
    (ALTO..ALTO + 512).contains(&(c as u32)).then(|| ((c as u32 - ALTO) as Segno) << 16)
}

/// Il carattere installato (o di un altro programma) viaggia col suo numero in `U+EE00 + n`.
fn segno_tipo(k: Segno) -> char {
    char::from_u32(0xEE00 + ((k & RUN_T) >> 32) as u32).unwrap_or(' ')
}

fn tipo(c: char) -> Option<Segno> {
    (0xEE00..0xEE40).contains(&(c as u32)).then(|| ((c as u32 - 0xEE00) as Segno) << 32)
}

/// I caratteri dietro le tre classi, e i nostri: non sono una scelta da ricordare.
const SOLITI: [&str; 7] = ["Arial", "Times New Roman", "Courier New", "Inter", "Source Serif 4", "Atkinson Hyperlegible", "JetBrains Mono"];

/// La classe del carattere `nome` e, se non è uno dei soliti, il nome stesso (in `nomi`).
fn scelto(nome: &str, nomi: &mut Vec<String>) -> Segno {
    let n = nome.replace("&apos;", "").replace("&quot;", "").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
    let n = n.trim_matches([' ', '\'', '"']);
    let classe = carattere(n);
    if n.is_empty() || n.starts_with('+') || SOLITI.contains(&n) {
        return classe;
    }
    let i = nomi.iter().position(|x| x == n).unwrap_or(nomi.len());
    if i >= 63 {
        return classe;
    }
    if i == nomi.len() {
        nomi.push(n.into());
    }
    classe | (i as Segno + 1) << 32
}

fn testo(v: Option<&[u8]>) -> &str {
    v.and_then(|v| core::str::from_utf8(v).ok()).unwrap_or("")
}

fn grandezza(punti: f32) -> Segno {
    let i = (0..CORPI.len()).min_by_key(|&i| ((CORPI[i] as f32 - punti) * 10.0).abs() as u32).unwrap_or(0);
    (i as Segno + 1) << 19
}

/// Il carattere dal nome: fisso, con le grazie, o quello di sempre.
fn carattere(nome: &str) -> Segno {
    let n = nome.to_ascii_lowercase();
    let ha = |v: &[&str]| v.iter().any(|x| n.contains(x));
    if ha(&["mono", "courier", "consolas"]) {
        3 << 17
    } else if !n.contains("sans") && ha(&["serif", "times", "georgia", "cambria", "garamond", "book"]) {
        2 << 17
    } else {
        0
    }
}

/// Interlinea da un multiplo di riga (1 = singola).
fn interlinea(m: f32) -> Segno {
    [1.08, 1.3, 1.75].iter().take_while(|&&s| m >= s).count().min(3).try_into().map_or(0, |n: Segno| n << 23)
}

/// Il segno prima di ogni testo il cui carattere cambia.
pub fn leggi(x: Vec<u8>, odt: bool, nomi: &mut Vec<String>) -> Vec<u8> {
    if odt { leggi_odt(x, nomi) } else { leggi_docx(x, nomi) }
}

fn leggi_docx(x: Vec<u8>, nomi: &mut Vec<String>) -> Vec<u8> {
    let (mut o, mut fatto) = (Vec::with_capacity(x.len()), 0);
    let (mut ora, mut run, mut riga, mut ppr) = (0, 0, 0, false);
    for (a, b, n) in tags(&x) {
        let t = &x[a..b];
        let val = || testo(attr(t, "w:val"));
        match n {
            b"w:p" => riga = 0,
            b"w:pPr" => ppr = !t.ends_with(b"/>"),
            b"/w:pPr" => ppr = false,
            b"w:r" => run = 0,
            b"w:spacing" if ppr && attr(t, "w:lineRule").is_none_or(|r| r == b"auto") => riga = testo(attr(t, "w:line")).parse().map_or(0, |l: f32| interlinea(l / 240.0)),
            b"w:strike" | b"w:dstrike" if !ppr && !matches!(val(), "0" | "false" | "none") => run |= RUN_S,
            b"w:sz" if !ppr => run = run & !RUN_G | val().parse().map_or(0, |h: f32| grandezza(h / 2.0)),
            b"w:rFonts" if !ppr => run = run & !(RUN_F | RUN_T) | scelto(testo(attr(t, "w:ascii")), nomi),
            b"w:t" if !t.ends_with(b"/>") && ora != run | riga => {
                ora = run | riga;
                o.extend_from_slice(&x[fatto..a]);
                o.extend(format!("<w:t>{}{}</w:t>", segno(ora), segno_tipo(ora)).bytes());
                fatto = a;
            }
            _ => {}
        }
    }
    o.extend_from_slice(&x[fatto..]);
    o
}

/// Gli stili automatici di un odt che dicono carattere o interlinea: nome e segno.
fn stili<'a>(x: &'a [u8], nomi: &mut Vec<String>) -> Vec<(&'a [u8], Segno)> {
    let mut v: Vec<(&[u8], Segno)> = Vec::new();
    let (mut nome, mut nostro) = (None, false);
    for (a, b, n) in tags(x) {
        let t = &x[a..b];
        match n {
            b"style:style" => {
                nome = attr(t, "style:name");
                // I titoli esportati da noi hanno già la loro grandezza.
                nostro = nome.is_some_and(|s| s.starts_with(b"Haiku") && !s.starts_with(b"HaikuE"));
            }
            b"style:text-properties" | b"style:paragraph-properties" => {
                let mut k = 0;
                if attr(t, "style:text-line-through-style").is_some_and(|s| s != b"none") {
                    k |= RUN_S;
                }
                let corpo = testo(attr(t, "fo:font-size")).strip_suffix("pt").and_then(|s| s.parse().ok());
                if let Some(c) = corpo.filter(|_| !nostro) {
                    k |= grandezza(c);
                }
                k |= scelto(testo(attr(t, "style:font-name").or_else(|| attr(t, "fo:font-family"))), nomi);
                k |= testo(attr(t, "fo:line-height")).strip_suffix('%').and_then(|s| s.parse().ok()).map_or(0, |p: f32| interlinea(p / 100.0));
                if let Some(s) = nome.filter(|_| k != 0) {
                    match v.iter_mut().find(|x| x.0 == s) {
                        Some(x) => x.1 |= k,
                        None => v.push((s, k)),
                    }
                }
            }
            _ => {}
        }
    }
    v
}

fn leggi_odt(x: Vec<u8>, nomi: &mut Vec<String>) -> Vec<u8> {
    let stili = stili(&x, nomi);
    if stili.is_empty() {
        return x;
    }
    let (mut o, mut fatto, mut ora) = (Vec::with_capacity(x.len()), 0, 0);
    // I segni di paragrafo e span aperti.
    let mut aperti: Vec<Segno> = Vec::new();
    for (a, b, n) in tags(&x) {
        let k = aperti.iter().fold(0, |k, &s| [RUN_S, RUN_F | RUN_T, RUN_G, RUN_L].iter().fold(k, |k, m| if s & m != 0 { k & !m | s & m } else { k }));
        if a > fatto && !aperti.is_empty() && ora != k {
            ora = k;
            o.extend([segno(k), segno_tipo(k)].into_iter().collect::<String>().bytes());
        }
        let t = &x[a..b];
        match n {
            b"text:p" | b"text:h" | b"text:span" if !t.ends_with(b"/>") => aperti.push(attr(t, "text:style-name").and_then(|s| stili.iter().find(|x| x.0 == s)).map_or(0, |x| x.1)),
            b"/text:p" | b"/text:h" | b"/text:span" => _ = aperti.pop(),
            _ => {}
        }
        o.extend_from_slice(&x[fatto..b]);
        fatto = b;
    }
    o.extend_from_slice(&x[fatto..]);
    o
}

/// Toglie i segni dalle righe lette e li mette sulle lettere.
pub fn applica(lines: &mut [String], runs: &mut [Vec<Segno>]) {
    let (mut ora, mut link) = (0, 0);
    for (l, r) in lines.iter_mut().zip(runs) {
        if ora == 0 && !l.chars().any(|c| alto(c).is_some() || tipo(c).is_some() || rimandi::link(c).is_some()) {
            continue;
        }
        let (mut nl, mut nr) = (String::new(), Vec::new());
        for (j, c) in l.chars().enumerate() {
            match alto(c) {
                Some(k) => ora = ora & RUN_T | k,
                None if tipo(c).is_some() => ora = ora & !RUN_T | tipo(c).unwrap_or(0),
                None if rimandi::link(c).is_some() => link = (rimandi::link(c).unwrap_or(0) as Segno) << 25,
                None => {
                    nl.push(c);
                    // Il segno di cella non ha carattere.
                    nr.push(r.get(j).copied().unwrap_or(0) | if c == haiku_carta::table::CELLA { 0 } else { ora | link });
                }
            }
        }
        (*l, *r) = (nl, nr);
    }
}

/// Le righe da esportare, coi segni dove carattere, grandezza o barrato cambiano (l'interlinea va al
/// paragrafo, non nel testo).
pub fn segnate(lines: &[String], runs: &[Vec<Segno>]) -> (Vec<String>, Vec<Vec<Segno>>) {
    let (mut ora, mut link) = (0, 0);
    lines.iter().zip(runs).map(|(l, r)| {
        let (mut nl, mut nr) = (String::new(), Vec::new());
        for (j, c) in l.chars().enumerate() {
            let k = r.get(j).copied().unwrap_or(0);
            let l = ((k & haiku_carta::rich::RUN_K) >> 25) as u32;
            if l != link {
                link = l;
                nl.push(char::from_u32(rimandi::LINK + l).unwrap_or(' '));
                nr.push(k);
            }
            let v = k & (RUN_X | RUN_T) & !RUN_L;
            if v != ora {
                ora = v;
                nl.extend([segno(ora), segno_tipo(ora)]);
                nr.extend([k, k]);
            }
            nl.push(c);
            nr.push(k);
        }
        if core::mem::take(&mut link) != 0 {
            nl.push(char::from_u32(rimandi::LINK).unwrap_or(' '));
            nr.push(0);
        }
        (nl, nr)
    }).unzip()
}

/// Le proprietà di un pezzo: quelle scritte (`base`, tag vuoti) più quelle del segno, nell'ordine di Word.
fn rpr(base: &[u8], k: Segno, nomi: &[String]) -> String {
    const ORDINE: [&[u8]; 8] = [b"w:rFonts", b"w:b", b"w:i", b"w:strike", b"w:color", b"w:sz", b"w:szCs", b"w:u"];
    let mut piu = String::new();
    if let Some(f) = famiglia(k, nomi) {
        piu += &format!("<w:rFonts w:ascii=\"{f}\" w:hAnsi=\"{f}\" w:cs=\"{f}\"/>");
    }
    if k & RUN_S != 0 {
        piu += "<w:strike/>";
    }
    let g = ((k & RUN_G) >> 19) as usize;
    if g > 0 {
        piu += &format!("<w:sz w:val=\"{0}\"/><w:szCs w:val=\"{0}\"/>", CORPI[g - 1] * 2);
    }
    let tutto = [base, piu.as_bytes()].concat();
    let mut v: Vec<(usize, &[u8])> = tags(&tutto).map(|(a, b, n)| (ORDINE.iter().position(|&o| o == n).unwrap_or(ORDINE.len()), &tutto[a..b])).collect();
    v.sort_by_key(|x| x.0);
    let dentro: Vec<u8> = v.into_iter().flat_map(|x| x.1.iter().copied()).collect();
    format!("<w:rPr>{}</w:rPr>", testo(Some(&dentro)))
}

/// Il nome da scrivere nel file per il carattere di `k`, già pronto per l'XML.
fn famiglia(k: Segno, nomi: &[String]) -> Option<String> {
    let suo = (((k & RUN_T) >> 32) as usize).checked_sub(1).and_then(|i| nomi.get(i));
    let classe = ["", "Arial", "Times New Roman", "Courier New"].get(((k & RUN_F) >> 17) as usize).filter(|f| !f.is_empty());
    suo.map(|n| esc(n).replace('"', "&quot;")).or_else(|| classe.map(|c| c.to_string()))
}

fn docx(x: &[u8], righe: &[Segno], nomi: &[String]) -> Vec<u8> {
    let (mut o, mut fatto, mut ora, mut p) = (Vec::with_capacity(x.len() * 2), 0, 0, 0);
    let (mut base, mut in_t, mut ppr) = ((0, 0), false, false);
    for (a, b, n) in tags(x) {
        // Il testo di un `w:t`: a ogni segno si cambia pezzo.
        if in_t {
            let t = testo(Some(&x[fatto..a]));
            for c in t.chars() {
                // Ogni segno di Carta è seguito da quello del carattere: il pezzo nuovo comincia dopo i due.
                match alto(c) {
                    Some(k) => ora = k,
                    None if tipo(c).is_some() => {
                        ora |= tipo(c).unwrap_or(0);
                        o.extend(format!("</w:t></w:r><w:r>{}<w:t xml:space=\"preserve\">", rpr(&x[base.0..base.1], ora, nomi)).bytes());
                    }
                    None => o.extend(c.encode_utf8(&mut [0; 4]).bytes()),
                }
            }
            fatto = a;
        }
        match n {
            b"w:p" => base = (0, 0),
            b"w:pPr" => ppr = !x[a..b].ends_with(b"/>"),
            b"/w:pPr" => ppr = false,
            b"w:r" => base = (0, 0),
            b"w:rPr" if !ppr => base = (b, b),
            b"/w:rPr" if !ppr => base.1 = a,
            b"w:t" => {
                in_t = !x[a..b].ends_with(b"/>");
                if ora != 0 {
                    o.extend_from_slice(&x[fatto..a]);
                    o.extend(format!("</w:r><w:r>{}", rpr(&x[base.0..base.1], ora, nomi)).bytes());
                    fatto = a;
                }
            }
            b"/w:t" => in_t = false,
            _ => {}
        }
        o.extend_from_slice(&x[fatto..b]);
        fatto = b;
        // L'interlinea sta nelle proprietà del paragrafo, subito dopo lo stile.
        if n == b"w:p" {
            let l = righe.get(p).map_or(0, |&k| (k & RUN_L) >> 23);
            p += 1;
            if l > 0 {
                let spazio = format!("<w:spacing w:line=\"{}\" w:lineRule=\"auto\"/>", [240, 276, 360, 480][l as usize]);
                let resto = &x[b..];
                if resto.starts_with(b"<w:pPr>") {
                    let fine = resto.windows(12).position(|w| w == b"<w:pStyle w:").and_then(|i| (i == 7).then(|| i + resto[i..].iter().position(|&c| c == b'>').unwrap_or(0) + 1)).unwrap_or(7);
                    o.extend_from_slice(&resto[..fine]);
                    o.extend(spazio.bytes());
                    fatto = b + fine;
                    ppr = true;
                } else {
                    o.extend(format!("<w:pPr>{spazio}</w:pPr>").bytes());
                }
            }
        }
    }
    o.extend_from_slice(&x[fatto..]);
    o
}

fn odt(x: &[u8], righe: &[Segno], nomi: &[String]) -> Vec<u8> {
    let (mut o, mut fatto, mut ora, mut p) = (Vec::with_capacity(x.len() * 2), 0, 0, 0);
    let (mut dentro, mut usati, mut nuovi) = (0u32, Vec::new(), Vec::new());
    for (a, b, n) in tags(x) {
        if dentro > 0 && a > fatto {
            let mut aperto = false;
            for c in testo(Some(&x[fatto..a])).chars() {
                if let Some(t) = tipo(c) {
                    ora |= t;
                    continue;
                }
                if let Some(k) = alto(c) {
                    ora = k;
                    if core::mem::take(&mut aperto) {
                        o.extend_from_slice(b"</text:span>");
                    }
                    continue;
                }
                if ora != 0 && !aperto {
                    aperto = true;
                    usati.push(ora);
                    o.extend(format!("<text:span text:style-name=\"HaikuE{}\">", ora >> 16).bytes());
                }
                o.extend(c.encode_utf8(&mut [0; 4]).bytes());
            }
            if aperto {
                o.extend_from_slice(b"</text:span>");
            }
            fatto = a;
        }
        o.extend_from_slice(&x[fatto..a]);
        fatto = b;
        let t = &x[a..b];
        let paragrafo = matches!(n, b"text:p" | b"text:h") && !t.ends_with(b"/>");
        match n {
            b"/text:p" | b"/text:h" => dentro = dentro.saturating_sub(1),
            _ if paragrafo => dentro += 1,
            _ => {}
        }
        // Un paragrafo (non quelli dei commenti) con la sua interlinea ha uno stile suo.
        let l = if paragrafo && dentro == 1 {
            p += 1;
            righe.get(p - 1).map_or(0, |&k| (k & RUN_L) >> 23)
        } else {
            0
        };
        if l == 0 {
            o.extend_from_slice(t);
            continue;
        }
        let era = testo(attr(t, "text:style-name"));
        let nome = format!("{era}L{l}");
        if !nuovi.iter().any(|x: &(String, String, u32)| x.0 == nome) {
            nuovi.push((nome.clone(), era.into(), l as u32));
        }
        let t = testo(Some(t));
        let t = if era.is_empty() { t.replacen(' ', &format!(" text:style-name=\"{nome}\" "), 1).replace(&format!("<text:p text:style-name=\"{nome}\" >"), "") } else { t.replace(&format!("\"{era}\""), &format!("\"{nome}\"")) };
        o.extend(if t.is_empty() || (era.is_empty() && !t.contains(&nome)) { format!("<text:p text:style-name=\"{nome}\">") } else { t }.bytes());
    }
    o.extend_from_slice(&x[fatto..]);
    // Gli stili nuovi: quelli dei pezzi, e i paragrafi copiati dal loro con l'interlinea.
    for (nome, era, l) in nuovi {
        let alta = format!("fo:line-height=\"{}%\"", [100, 115, 150, 200][l as usize]);
        let definito = (!era.is_empty()).then(|| {
            let apre = format!("<style:style style:name=\"{era}\"");
            let k = o.windows(apre.len()).position(|w| w == apre.as_bytes())?;
            let n = o[k..].windows(14).position(|w| w == b"</style:style>")? + 14;
            String::from_utf8(o[k..k + n].to_vec()).ok()
        }).flatten();
        let stile = definito.map_or_else(
            || format!("<style:style style:name=\"{nome}\" style:family=\"paragraph\"><style:paragraph-properties {alta}/></style:style>"),
            |s| s.replace(&format!("style:name=\"{era}\""), &format!("style:name=\"{nome}\"")).replacen("<style:paragraph-properties", &format!("<style:paragraph-properties {alta}"), 1),
        );
        metti(&mut o, "</office:automatic-styles>", &stile);
    }
    usati.sort_unstable();
    usati.dedup();
    for k in usati {
        let mut pr = String::new();
        if k & RUN_S != 0 {
            pr += " style:text-line-through-style=\"solid\"";
        }
        if let Some(f) = famiglia(k, nomi) {
            pr += &format!(" fo:font-family=\"'{f}'\"");
        }
        let g = ((k & RUN_G) >> 19) as usize;
        if g > 0 {
            pr += &format!(" fo:font-size=\"{}pt\"", CORPI[g - 1]);
        }
        metti(&mut o, "</office:automatic-styles>", &format!("<style:style style:name=\"HaikuE{}\" style:family=\"text\"><style:text-properties{pr}/></style:style>", k >> 16));
    }
    o
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Rifà il pacchetto `zip` (scritto da noi) coi caratteri, l'interlinea, l'intestazione e il piè.
pub fn scrivi(data: Vec<u8>, odt_: bool, c: &Carta) -> Option<Vec<u8>> {
    let q = &c.t.side;
    let righe: Vec<Segno> = q.runs.iter().map(|r| r.first().copied().unwrap_or(0)).collect();
    let bordi = !q.testa.is_empty() || !q.piede.is_empty() || q.numeri;
    let f = q.foglio;
    // Margini in twip (2, 1, 3 cm) e in cm per Writer.
    let (tw, cm) = [(1134, 2.0), (567, 1.0), (1701, 3.0)][(f & 3) as usize % 3];
    let (pw, ph, lw, lh) = if f & 4 != 0 { (16838, 11906, "29.7cm", "21cm") } else { (11906, 16838, "21cm", "29.7cm") };
    if !bordi && f == 0 && !q.runs.iter().flatten().any(|&k| k & (RUN_X | RUN_T) != 0) {
        return Some(data);
    }
    let (testa, piede) = (esc(&q.testa), esc(&q.piede));
    let numero = if q.numeri { if odt_ { "<text:page-number text:select-page=\"current\">1</text:page-number>" } else { "<w:fldSimple w:instr=\" PAGE \"><w:r><w:t>1</w:t></w:r></w:fldSimple>" } } else { "" };
    let punto = if q.numeri && !piede.is_empty() { " · " } else { "" };
    let mut extra = Vec::new();
    if (bordi || f != 0) && odt_ {
        let s = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-styles xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" office:version=\"1.2\"><office:automatic-styles><style:page-layout style:name=\"Pagina\"><style:page-layout-properties fo:page-width=\"{lw}\" fo:page-height=\"{lh}\" fo:margin=\"{cm}cm\"/><style:header-style><style:header-footer-properties fo:min-height=\"0.6cm\"/></style:header-style><style:footer-style><style:header-footer-properties fo:min-height=\"0.6cm\"/></style:footer-style></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name=\"Standard\" style:page-layout-name=\"Pagina\"><style:header><text:p>{testa}</text:p></style:header><style:footer><text:p>{piede}{punto}{numero}</text:p></style:footer></style:master-page></office:master-styles></office:document-styles>");
        extra.push((String::from("styles.xml"), s.into_bytes()));
    } else if bordi {
        const W: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";
        let r = |t: &str| format!("<w:r><w:t xml:space=\"preserve\">{t}</w:t></w:r>");
        extra.push(("word/header1.xml".into(), format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><w:hdr {W}><w:p>{}</w:p></w:hdr>", r(&testa)).into_bytes()));
        extra.push(("word/footer1.xml".into(), format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><w:ftr {W}><w:p>{}{numero}</w:p></w:ftr>", r(&format!("{piede}{punto}"))).into_bytes()));
    }
    const TIPO: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.";
    const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    rifai(&data, extra, |nome, b| match nome {
        "content.xml" => *b = odt(b, &righe, &q.caratteri),
        "word/document.xml" => {
            *b = docx(b, &righe, &q.caratteri);
            if bordi {
                let rif = format!("<w:headerReference xmlns:r=\"{REL}\" w:type=\"default\" r:id=\"testa\"/><w:footerReference xmlns:r=\"{REL}\" w:type=\"default\" r:id=\"piede\"/>");
                let mut s = String::from_utf8_lossy(b).replace("<w:sectPr>", &format!("<w:sectPr>{rif}"));
                if !s.contains("</w:sectPr></w:body>") {
                    s = s.replace("</w:body>", &format!("<w:sectPr>{rif}</w:sectPr></w:body>"));
                }
                *b = s.into_bytes();
            }
            if f != 0 {
                let verso = if f & 4 != 0 { " w:orient=\"landscape\"" } else { "" };
                let pagina = format!("<w:pgSz w:w=\"{pw}\" w:h=\"{ph}\"{verso}/><w:pgMar w:top=\"{tw}\" w:right=\"{tw}\" w:bottom=\"{tw}\" w:left=\"{tw}\" w:header=\"567\" w:footer=\"567\" w:gutter=\"0\"/>");
                let mut s = String::from_utf8_lossy(b).into_owned();
                if !s.contains("</w:sectPr></w:body>") {
                    s = s.replace("</w:body>", "<w:sectPr></w:sectPr></w:body>");
                }
                *b = s.replace("</w:sectPr>", &format!("{pagina}</w:sectPr>")).into_bytes();
            }
        }
        "[Content_Types].xml" if bordi && !odt_ => metti(b, "</Types>", &format!("<Override PartName=\"/word/header1.xml\" ContentType=\"{TIPO}header+xml\"/><Override PartName=\"/word/footer1.xml\" ContentType=\"{TIPO}footer+xml\"/>")),
        "word/_rels/document.xml.rels" if bordi => metti(b, "</Relationships>", &format!("<Relationship Id=\"testa\" Type=\"{REL}/header\" Target=\"header1.xml\"/><Relationship Id=\"piede\" Type=\"{REL}/footer\" Target=\"footer1.xml\"/>")),
        "META-INF/manifest.xml" if bordi || f != 0 => metti(b, "</manifest:manifest>", "<manifest:file-entry manifest:full-path=\"styles.xml\" manifest:media-type=\"text/xml\"/>"),
        _ => {}
    })
}

/// Il testo di un pezzo di XML (senza i numeri di pagina), e se li ha.
fn parole(x: &[u8]) -> (String, bool) {
    let (mut s, mut fatto, mut dentro, mut numero) = (String::new(), 0, false, false);
    let mut campo = 0;
    for (a, b, n) in tags(x) {
        if dentro && campo == 0 {
            s += testo(Some(&x[fatto..a]));
        }
        fatto = b;
        let t = &x[a..b];
        numero |= n == b"text:page-number" || testo(Some(t)).contains("PAGE") || n == b"w:instrText";
        match n {
            b"w:t" | b"text:p" | b"text:span" => dentro = !t.ends_with(b"/>"),
            b"/w:t" | b"/text:p" => dentro = false,
            b"w:fldSimple" | b"text:page-number" if !t.ends_with(b"/>") => campo += 1,
            b"/w:fldSimple" | b"/text:page-number" => campo -= 1,
            b"w:fldChar" => campo = (attr(t, "w:fldCharType") != Some(b"end")) as i32,
            _ => {}
        }
    }
    let s = s.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
    (s.trim().trim_end_matches('·').trim().into(), numero)
}

/// Margini e verso del foglio di un pacchetto (come `Rich::foglio`).
pub fn foglio(data: &[u8], odt: bool) -> u8 {
    let x = parte(data, if odt { "styles.xml" } else { "word/document.xml" }).unwrap_or_default();
    let (mut margine, mut orizzontale) = (None, false);
    for (a, b, n) in tags(&x) {
        let t = &x[a..b];
        let v = |k| testo(attr(t, k));
        match n {
            b"w:pgMar" => margine = margine.or(v("w:left").parse::<f32>().ok().map(|t| t / 567.0)),
            b"w:pgSz" => orizzontale |= v("w:orient") == "landscape",
            b"style:page-layout-properties" => {
                let cm = |k| v(k).strip_suffix("cm").and_then(|s| s.parse::<f32>().ok()).or_else(|| v(k).strip_suffix("in").and_then(|s| s.parse::<f32>().ok()).map(|i| i * 2.54));
                margine = margine.or(cm("fo:margin-left").or_else(|| cm("fo:margin")));
                orizzontale |= cm("fo:page-width").zip(cm("fo:page-height")).is_some_and(|(w, h)| w > h);
            }
            _ => {}
        }
    }
    margine.map_or(0, |m| if m < 1.5 { 1 } else if m > 2.8 { 2 } else { 0 }) | (orizzontale as u8) << 2
}

/// Intestazione, piè e numeri di pagina del pacchetto: (testa, piede, numeri).
pub fn bordi(data: &[u8], odt: bool) -> (String, String, bool) {
    let leggi = |nome: String| parte(data, &nome).unwrap_or_default();
    let (mut testa, mut piede, mut numeri) = (String::new(), String::new(), false);
    if odt {
        let s = leggi("styles.xml".into());
        for (apre, chiude, piè) in [("<style:header>", "</style:header>", false), ("<style:footer>", "</style:footer>", true)] {
            let trova = |c: &str| s.windows(c.len()).position(|w| w == c.as_bytes());
            let Some((a, b)) = trova(apre).zip(trova(chiude)).filter(|(a, b)| a < b) else { continue };
            let (t, n) = parole(&s[a..b]);
            numeri |= n;
            *if piè { &mut piede } else { &mut testa } = t;
        }
    } else {
        for k in 1..4 {
            for (nome, piè) in [("header", false), ("footer", true)] {
                let (t, n) = parole(&leggi(format!("word/{nome}{k}.xml")));
                numeri |= n;
                let dove = if piè { &mut piede } else { &mut testa };
                if dove.is_empty() {
                    *dove = t;
                }
            }
        }
    }
    (testa, piede, numeri)
}

#[cfg(test)]
mod tests {
    use crate::apps::documents::{package, unpack};
    use alloc::string::ToString;

    #[test]
    fn caratteri_interlinea_e_margini_vanno_e_tornano() {
        // un carattere installato (o di un altro programma) resta col suo nome.
        let mut suo = haiku_carta::Carta::from_hdoc("@\u{ef01}Ditta & <Sans>\u{e400}\u{ee01}ciao \u{ee00}mondo");
        for odt in [false, true] {
            let d = unpack(&package(&suo, odt).unwrap(), odt).unwrap();
            assert_eq!((d.t.side.tipo_di(d.t.side.runs[0][0]), d.t.side.tipo_di(d.t.side.runs[0][5])), (Some("Ditta & <Sans>"), None), "odt {odt}");
        }
        suo.t.side.caratteri.clear();
        // barrato, con le grazie a 24 pt, interlinea 1,5; poi normale; poi fisso in una tabella.
        let grosso = char::from_u32(0xE600 + 1 + (2 << 1) + (10 << 3) + (2 << 7)).unwrap();
        let fisso = char::from_u32(0xE600 + (3 << 1)).unwrap();
        let hdoc = "@\u{EA00}Ditta & c.\u{E400}\u{EA01}Riservato\u{E400}\u{EA02}\u{EA16}Ggrande\n@Nnormale Me grande\n@\u{F100}FcodiceN\u{F100}testo".replace('G', &grosso.to_string()).replace('M', &char::from_u32(grosso as u32 - 256).unwrap().to_string()).replace('F', &fisso.to_string()).replace('N', "\u{E600}");
        let c = haiku_carta::Carta::from_hdoc(&hdoc);
        for odt in [false, true] {
            let b = package(&c, odt).unwrap();
            if let Ok(dir) = std::env::var("CARATTERI") {
                std::fs::write(std::format!("{dir}/c.{}", if odt { "odt" } else { "docx" }), &b).unwrap();
            }
            let d = unpack(&b, odt).unwrap();
            assert_eq!(d.t.lines, c.t.lines, "odt {odt}");
            // Il titolo di paragrafo non è nel gioco: segni alti uguali lettera per lettera.
            let alti = |c: &haiku_carta::Carta| c.t.side.runs.iter().map(|r| r.iter().map(|k| k >> 16).collect::<std::vec::Vec<_>>()).collect::<std::vec::Vec<_>>();
            assert_eq!(alti(&d), alti(&c), "odt {odt}");
            assert_eq!((d.t.side.testa.as_str(), d.t.side.piede.as_str(), d.t.side.numeri), ("Ditta & c.", "Riservato", true), "odt {odt}");
            assert_eq!(d.t.side.foglio, 6, "odt {odt}");
        }
    }
}
