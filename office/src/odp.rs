//! Lettura delle presentazioni `.odp` (LibreOffice): titolo, testo, note, immagini, forme, linee e caselle
//! al loro posto. Solo lettura: Scena ne fa una copia in `.pptx`.
use crate::formats::read_odt;
use crate::slides::{attr, for_tags, Oggetto, ELLISSE, FRECCIA, IMMAGINE, LINEA, MAX_SLIDES, RETT, SIGILLO, TABELLA, TESTO, TONDO};
use crate::text::Error;
use crate::zip;

pub enum Pezzo<'a> {
    /// Titolo e testo, col carattere scelto (vuoto: quello del tema).
    Titolo(&'a [u8], &'a str),
    Testo(&'a [u8], &'a str),
    Nota(&'a [u8]),
    Oggetto(Oggetto<'a>),
}

fn find(h: &[u8], pat: &[u8]) -> Option<usize> {
    h.windows(pat.len()).position(|w| w == pat)
}

/// Una lunghezza ODF («2.5cm», «1in», «72pt», «25mm») in millesimi di millimetro.
fn misura(v: &[u8]) -> i64 {
    let s = core::str::from_utf8(v).unwrap_or("");
    let taglio = s.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(s.len());
    let (mut n, mut scala) = (0i64, 0i64);
    for c in s[..taglio].bytes() {
        match c {
            b'0'..=b'9' if scala < 1000 => (n, scala) = (n.saturating_mul(10) + (c - b'0') as i64, scala * 10),
            b'.' => scala = 1,
            _ => {}
        }
    }
    let k = match &s[taglio..] { "cm" => 10_000, "mm" => 1_000, "in" => 25_400, "pt" => 353, _ => 0 };
    let v = n.saturating_mul(k) / scala.max(1);
    if s.starts_with('-') { -v } else { v }
}

/// Il riempimento dello stile `nome`: `None` se non ne ha.
fn riempimento(xml: &[u8], nome: &[u8]) -> Option<u32> {
    let mut da = 0;
    while let Some(i) = find(&xml[da..], b"style:name=\"") {
        da += i + 12;
        if !xml[da..].strip_prefix(nome).is_some_and(|r| r.first() == Some(&b'"')) {
            continue;
        }
        let s = &xml[da..];
        let s = &s[..find(s, b"</style:style>").unwrap_or(0)];
        if find(s, b"draw:fill=\"none\"").is_some() {
            return None;
        }
        let v = &s[find(s, b"draw:fill-color=\"#")? + 18..];
        return u32::from_str_radix(core::str::from_utf8(v.get(..6)?).ok()?, 16).ok();
    }
    None
}

/// Il primo carattere detto dagli stili dei pezzi di `e`, com'è scritto nell'XML.
fn carattere<'a>(xml: &'a [u8], mut e: &[u8]) -> &'a str {
    while let Some(i) = find(e, b"text:style-name=\"") {
        e = &e[i + 17..];
        let nome = &e[..e.iter().position(|&b| b == b'"').unwrap_or(0)];
        let mut da = 0;
        while let Some(i) = find(&xml[da..], b"style:name=\"") {
            da += i + 12;
            if !xml[da..].strip_prefix(nome).is_some_and(|r| r.first() == Some(&b'"')) {
                continue;
            }
            let s = &xml[da..];
            let s = &s[..find(s, b"</style:style>").unwrap_or(0)];
            let v = [&b"style:font-name=\""[..], b"fo:font-family=\""].iter().find_map(|a| Some(&s[find(s, a)? + a.len()..]));
            if let Some(v) = v.and_then(|v| v.split(|&b| b == b'"').next()) {
                return core::str::from_utf8(v).unwrap_or("");
            }
        }
    }
    ""
}

/// L'elemento che comincia in `i` (dove c'è `<nome`), fino alla sua chiusura.
fn intero<'a>(xml: &'a [u8], i: usize, nome: &[u8]) -> &'a [u8] {
    let fine_tag = i + xml[i..].iter().position(|&b| b == b'>').map_or(xml.len() - i, |p| p + 1);
    if xml[..fine_tag].ends_with(b"/>") {
        return &xml[i..fine_tag];
    }
    let mut j = fine_tag;
    while let Some(p) = find(&xml[j..], b"</") {
        j += p + 2;
        if xml[j..].strip_prefix(nome).is_some_and(|r| r.first() == Some(&b'>')) {
            return &xml[i..j + nome.len() + 1];
        }
    }
    &xml[i..]
}

/// Chiama `f(pagina, pezzo)` per ogni cosa delle diapositive; torna quante sono. `scratch` tiene l'XML e,
/// dietro, un'immagine alla volta; `text` le parole di un pezzo.
pub fn read_odp(odp: &[u8], scratch: &mut [u8], text: &mut [u8], mut f: impl FnMut(usize, Pezzo)) -> Result<usize, Error> {
    // La pagina delle diapositive è quella larga (le altre sono i fogli di note e stampati).
    let (mut lato, n) = ((280_000i64, 210_000i64), zip::extract(odp, b"styles.xml", scratch)?);
    for_tags(&scratch[..n], |name, close, raw| {
        if name == b"style:page-layout-properties" && !close {
            let (w, h) = (attr(raw, b"fo:page-width").map_or(0, misura), attr(raw, b"fo:page-height").map_or(0, misura));
            if w > h && h > 0 {
                lato = (w, h);
            }
        }
        Ok(())
    })?;
    let n = zip::extract(odp, b"content.xml", scratch)?;
    let (xml, resto) = scratch.split_at_mut(n);
    let (mut pagine, mut i) = (0usize, 0);
    while let Some(p) = xml[i..].iter().position(|&b| b == b'<') {
        i += p;
        let rest = &xml[i + 1..];
        let nome: &[u8] = &rest[..rest.iter().position(|&b| matches!(b, b' ' | b'>' | b'/')).unwrap_or(0)];
        if nome == b"draw:page" {
            if pagine == MAX_SLIDES {
                return Err(Error::Full);
            }
            pagine += 1;
        }
        let forma = matches!(nome, b"draw:frame" | b"draw:custom-shape" | b"draw:rect" | b"draw:ellipse" | b"draw:line" | b"draw:connector");
        if pagine == 0 || !(forma || nome == b"presentation:notes") {
            i += 1;
            continue;
        }
        let k = pagine - 1;
        let e = intero(xml, i, nome);
        i += e.len().max(1);
        if nome == b"presentation:notes" {
            if let Some(a) = find(e, b"presentation:class=\"notes\"") {
                let a = e[..a].windows(11).rposition(|w| w == b"<draw:frame").unwrap_or(0);
                let len = read_odt(intero(e, a, b"draw:frame"), text)?;
                if len > 0 {
                    f(k, Pezzo::Nota(&text[..len]));
                }
            }
            continue;
        }
        let apre = &e[1..e.iter().position(|&b| b == b'>').unwrap_or(1)];
        let apre = apre.strip_suffix(b"/").unwrap_or(apre);
        let len = read_odt(e, text).unwrap_or(0);
        match attr(apre, b"presentation:class") {
            Some(b"title") => f(k, Pezzo::Titolo(&text[..len], carattere(xml, e))),
            Some(b"outline" | b"subtitle") => f(k, Pezzo::Testo(&text[..len], carattere(xml, e))),
            _ if find(e, b"<table:table").is_some() => {
                let (mut o, mut j, mut righe, mut celle) = (0, 0, 0, 0);
                while let Some(p) = e[j..].iter().position(|&b| b == b'<') {
                    j += p;
                    let riga = e[j..].starts_with(b"<table:table-row>") || e[j..].starts_with(b"<table:table-row ");
                    if riga {
                        if righe > 0 {
                            crate::formats::push(text, &mut o, b'\n').ok_or(Error::BufferTooSmall)?;
                        }
                        (righe, celle) = (righe + 1, 0);
                    } else if e[j..].starts_with(b"<table:table-cell") {
                        let c = intero(e, j, b"table:table-cell");
                        if celle > 0 {
                            crate::formats::push(text, &mut o, b'\t').ok_or(Error::BufferTooSmall)?;
                        }
                        celle += 1;
                        let n = read_odt(c, &mut text[o..])?;
                        text[o..o + n].iter_mut().filter(|b| **b == b'\n' || **b == b'\t').for_each(|b| *b = b' ');
                        o += n;
                        j += c.len().saturating_sub(1);
                    }
                    j += 1;
                }
                let val = |n: &[u8]| attr(apre, n).map_or(0, misura);
                let su = |v: i64, di: i64, a: i64| (v.clamp(-4 * di, 4 * di) * a / di) as i32;
                let (w, h) = (su(val(b"svg:width"), lato.0, 960), su(val(b"svg:height"), lato.1, 540));
                if righe > 0 && w > 0 && h > 0 {
                    f(k, Pezzo::Oggetto(Oggetto { forma: TABELLA, x: su(val(b"svg:x"), lato.0, 960), y: su(val(b"svg:y"), lato.1, 540), w, h, colore: SIGILLO, testo: &text[..o], media: b"", stile: Default::default() }));
                }
            }
            // Numero, data e piè di pagina vengono dallo schema: non sono della diapositiva.
            Some(b"page-number" | b"date-time" | b"footer" | b"header") => {}
            _ => {
                let val = |n: &[u8]| attr(apre, n).map_or(0, misura);
                let linea = matches!(nome, b"draw:line" | b"draw:connector");
                let (x, y, w, h) = if linea {
                    let (x, y) = (val(b"svg:x1"), val(b"svg:y1"));
                    (x, y, val(b"svg:x2") - x, val(b"svg:y2") - y)
                } else {
                    (val(b"svg:x"), val(b"svg:y"), val(b"svg:width"), val(b"svg:height"))
                };
                let stile = attr(apre, b"draw:style-name").unwrap_or(b"");
                let colore = riempimento(xml, stile);
                let su = |v: i64, di: i64, a: i64| (v.clamp(-4 * di, 4 * di) * a / di) as i32;
                let suo = crate::slides::Stile { carattere: carattere(xml, e), ..Default::default() };
                let mut o = Oggetto { forma: RETT, x: su(x, lato.0, 960), y: su(y, lato.1, 540), w: su(w, lato.0, 960), h: su(h, lato.1, 540), colore: colore.unwrap_or(0), testo: &text[..len], media: b"", stile: suo };
                if linea {
                    let freccia = find(xml, b"draw:marker-end=").is_some() && find(e, b"draw:marker").is_some();
                    o.forma = if freccia { FRECCIA } else { LINEA };
                    o.colore = 0x404040;
                } else if let Some(a) = find(e, b"<draw:image") {
                    let Some(href) = attr(&e[a + 1..a + e[a..].iter().position(|&b| b == b'>').unwrap_or(1)], b"xlink:href") else { continue };
                    let Ok(m) = zip::extract(odp, href, resto) else { continue };
                    (o.forma, o.media) = (IMMAGINE, &resto[..m]);
                } else {
                    let tipo = find(e, b"draw:type=\"").and_then(|a| e[a + 11..].split(|&b| b == b'"').next());
                    o.forma = match (nome, tipo) {
                        (b"draw:ellipse", _) | (_, Some(b"ellipse")) => ELLISSE,
                        (_, Some(b"round-rectangle")) => TONDO,
                        _ => RETT,
                    };
                    if colore.is_none() {
                        if len == 0 {
                            continue;
                        }
                        o.forma = TESTO;
                    }
                }
                if (o.w, o.h) != (0, 0) {
                    f(k, Pezzo::Oggetto(o));
                }
            }
        }
    }
    Ok(pagine)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titolo_testo_note_e_forme() {
        let content = br##"<x><style:style style:name="P1"><style:text-properties fo:font-family="Lato"/></style:style><style:style style:name="gr1"><style:graphic-properties draw:fill="solid" draw:fill-color="#208f5a"/></style:style><draw:page><draw:frame presentation:class="title" svg:x="1cm"><draw:text-box><text:p text:style-name="P1">Uno</text:p></draw:text-box></draw:frame><draw:custom-shape draw:style-name="gr1" svg:x="14cm" svg:y="0cm" svg:width="7cm" svg:height="5.25cm"><text:p>a</text:p><draw:enhanced-geometry draw:type="ellipse"/></draw:custom-shape><draw:line svg:x1="0cm" svg:y1="1cm" svg:x2="28cm" svg:y2="1cm"/><presentation:notes><draw:frame presentation:class="notes"><text:p>nota</text:p></draw:frame></presentation:notes></draw:page><draw:page/></x>"##;
        let entries: [(&[u8], &[u8]); 2] = [(b"styles.xml", b"<x/>"), (b"content.xml", content)];
        let (mut file, mut work, mut text) = ([0; 4096], [0; 4096], [0; 64]);
        let n = zip::write(&entries, &mut file).unwrap();
        let mut visto = std::string::String::new();
        let pagine = read_odp(&file[..n], &mut work, &mut text, |k, p| {
            visto += &match p {
                Pezzo::Titolo(t, c) => std::format!("{k}T{}{c};", core::str::from_utf8(t).unwrap()),
                Pezzo::Testo(..) => "?".into(),
                Pezzo::Nota(t) => std::format!("{k}N{};", core::str::from_utf8(t).unwrap()),
                Pezzo::Oggetto(o) => std::format!("{k}O{} {} {}x{} {:x};", o.forma, o.x, o.w, o.h, o.colore),
            };
        });
        assert_eq!(pagine, Ok(2));
        assert_eq!(visto, "0TUnoLato;0O3 480 240x135 208f5a;0O4 0 960x0 404040;0Nnota;");
    }
}
