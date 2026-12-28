//! Le tabelle di Word e Writer: leggendo, ogni riga diventa un paragrafo di celle (U+F100) come lo
//! tiene Carta; esportando, i paragrafi di celle di seguito tornano una tabella.
use super::elenchi::{attr, tags};
use super::figure::rifai;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_carta::table::CELLA;

const MARCA: &[u8] = "\u{F100}".as_bytes();

/// Ogni riga di tabella diventa un paragrafo: le celle, coi loro capoversi uniti da uno spazio.
pub fn leggi(x: Vec<u8>, odt: bool) -> Vec<u8> {
    let (tbl, tr, tc): (&[u8], &[u8], &[u8]) = if odt { (b"table:table", b"table:table-row", b"table:table-cell") } else { (b"w:tbl", b"w:tr", b"w:tc") };
    if !tags(&x).any(|t| t.2 == tbl) {
        return x;
    }
    let mut o = Vec::with_capacity(x.len());
    // Tabelle aperte, capoversi già visti nella cella, e la proprietà che si sta saltando.
    let (mut fatto, mut dentro, mut capi, mut salta) = (0, 0u32, 0, None::<&[u8]>);
    for (a, b, n) in tags(&x) {
        let t = &x[a..b];
        if salta.is_none() {
            o.extend_from_slice(&x[fatto..a]);
        }
        fatto = b;
        let (chiude, nome) = n.strip_prefix(b"/").map_or((false, n), |n| (true, n));
        let vuoto = t.ends_with(b"/>");
        if let Some(s) = salta {
            if chiude && nome == s {
                salta = None;
            }
        } else if nome == tbl && !vuoto {
            dentro = if chiude { dentro.saturating_sub(1) } else { dentro + 1 };
        } else if dentro == 0 {
            // Il paragrafo vuoto che chiude un documento dopo l'ultima tabella non è una riga.
            if !(t == b"<w:p/>" && x[..a].ends_with(b"</w:tbl>") && (x[b..].starts_with(b"</w:body") || x[b..].starts_with(b"<w:sectPr"))) {
                o.extend_from_slice(t);
            }
        } else if nome == tr {
            if dentro == 1 && !vuoto {
                o.extend_from_slice(match (odt, chiude) {
                    (false, false) => b"<w:p>",
                    (false, true) => b"</w:p>",
                    (true, false) => b"<text:p>",
                    (true, true) => b"</text:p>",
                });
            }
        } else if nome == tc || nome == b"table:covered-table-cell" {
            if dentro == 1 && !chiude {
                capi = 0;
                let volte = attr(t, "table:number-columns-repeated").and_then(|v| core::str::from_utf8(v).ok()?.parse().ok()).unwrap_or(1usize).min(20);
                for _ in 0..volte {
                    if !odt {
                        o.extend_from_slice(b"<w:r><w:t>");
                    }
                    o.extend_from_slice(MARCA);
                    if !odt {
                        o.extend_from_slice(b"</w:t></w:r>");
                    }
                }
            }
        } else if matches!(nome, b"w:p" | b"text:p" | b"text:h") {
            if !chiude {
                if capi > 0 {
                    o.extend_from_slice(if odt { b" " } else { b"<w:r><w:t xml:space=\"preserve\"> </w:t></w:r>" });
                }
                capi += 1;
            }
        } else if matches!(nome, b"w:pPr" | b"w:tcPr" | b"w:trPr" | b"w:tblPr" | b"w:tblPrEx" | b"w:tblGrid") {
            if !vuoto {
                salta = Some(nome);
            }
        } else if !nome.starts_with(b"table:") {
            o.extend_from_slice(t);
        }
    }
    o.extend_from_slice(&x[fatto..]);
    o
}

/// Un paragrafo di celle come riga di tabella, e quante celle ha.
fn riga(p: &[u8], odt: bool) -> (Vec<u8>, usize) {
    let (apre, chiude): (&[u8], &[u8]) = if odt { (b"<table:table-cell table:style-name=\"HaikuCella\" office:value-type=\"string\">", b"</table:table-cell>") } else { (b"<w:tc>", b"</w:tc>") };
    let mut o: Vec<u8> = if odt { b"<table:table-row>".to_vec() } else { b"<w:tr>".to_vec() };
    o.extend_from_slice(apre);
    // I tag aperti, da richiudere e riaprire a ogni cella, con le proprietà di paragrafo e di pezzo.
    let mut aperti: Vec<(&[u8], &[u8])> = Vec::new();
    let (mut ppr, mut rpr, mut capo) = (&b""[..], &b""[..], 0);
    let (mut fatto, mut celle) = (0, 0);
    for (a, b, n) in tags(p).chain(core::iter::once((p.len(), p.len(), &b""[..]))) {
        let mut testo = &p[fatto..a];
        while let Some(k) = testo.windows(MARCA.len()).position(|w| w == MARCA) {
            o.extend_from_slice(&testo[..k]);
            testo = &testo[k + MARCA.len()..];
            celle += 1;
            if celle == 1 {
                continue;
            }
            for &(n, _) in aperti.iter().rev() {
                o.extend_from_slice(b"</");
                o.extend_from_slice(n);
                o.push(b'>');
            }
            o.extend_from_slice(chiude);
            o.extend_from_slice(apre);
            for &(n, t) in &aperti {
                o.extend_from_slice(t);
                o.extend_from_slice(match n {
                    b"w:p" => ppr,
                    b"w:r" => rpr,
                    _ => b"",
                });
            }
        }
        o.extend_from_slice(testo);
        let t = &p[a..b];
        o.extend_from_slice(t);
        fatto = b;
        match n.strip_prefix(b"/") {
            Some(n) => {
                if n == b"w:pPr" {
                    ppr = &p[capo..b];
                } else if n == b"w:rPr" && aperti.iter().rev().nth(1).is_some_and(|x| x.0 == b"w:r") {
                    rpr = &p[capo..b];
                }
                aperti.pop();
            }
            None if !n.is_empty() && !t.ends_with(b"/>") => {
                if matches!(n, b"w:pPr" | b"w:rPr") {
                    capo = a;
                }
                if n == b"w:r" {
                    rpr = b"";
                }
                aperti.push((n, t));
            }
            None => {}
        }
    }
    o.extend_from_slice(chiude);
    o.extend_from_slice(if odt { b"</table:table-row>" } else { b"</w:tr>" });
    (o, celle)
}

/// Il testo del pacchetto con le tabelle al posto dei paragrafi di celle.
fn tabelle(x: &[u8], odt: bool) -> Vec<u8> {
    let (mut o, mut fatto, mut quante) = (Vec::with_capacity(x.len() * 2), 0, 0);
    let (mut righe, mut colonne): (Vec<u8>, usize) = (Vec::new(), 0);
    let chiudi = |o: &mut Vec<u8>, righe: &mut Vec<u8>, colonne: &mut usize, quante: &mut u32, dopo: &[u8]| {
        if righe.is_empty() {
            return;
        }
        *quante += 1;
        let testa = if odt {
            format!("<table:table table:name=\"Tabella{quante}\"><table:table-column table:number-columns-repeated=\"{colonne}\"/>")
        } else {
            let lati: String = ["top", "left", "bottom", "right", "insideH", "insideV"].iter().map(|l| format!("<w:{l} w:val=\"single\" w:sz=\"4\" w:color=\"808080\"/>")).collect();
            let grid: String = (0..*colonne).map(|_| format!("<w:gridCol w:w=\"{}\"/>", 9000 / (*colonne).max(1))).collect();
            format!("<w:tbl><w:tblPr><w:tblW w:w=\"5000\" w:type=\"pct\"/><w:tblBorders>{lati}</w:tblBorders></w:tblPr><w:tblGrid>{grid}</w:tblGrid>")
        };
        o.extend(testa.bytes());
        o.append(righe);
        o.extend_from_slice(if odt { b"</table:table>" } else { b"</w:tbl>" });
        // Word vuole un paragrafo dopo l'ultima tabella.
        if !odt && (dopo.starts_with(b"</w:body") || dopo.starts_with(b"<w:sectPr")) {
            o.extend_from_slice(b"<w:p/>");
        }
        *colonne = 0;
    };
    let mut it = tags(x);
    while let Some((a, mut b, n)) = it.next() {
        if !matches!(n, b"w:p" | b"text:p" | b"text:h") {
            if !righe.is_empty() {
                o.extend_from_slice(&x[fatto..a]);
                fatto = a;
                chiudi(&mut o, &mut righe, &mut colonne, &mut quante, &x[a..]);
            }
            continue;
        }
        if !x[a..b].ends_with(b"/>") {
            // Fino alla sua chiusura (un commento di Writer ha paragrafi dentro).
            let mut dentro = 1;
            for (_, y, m) in it.by_ref() {
                if m == n && !x[..y].ends_with(b"/>") {
                    dentro += 1;
                } else if m.strip_prefix(b"/") == Some(n) {
                    dentro -= 1;
                }
                if dentro == 0 {
                    b = y;
                    break;
                }
            }
        }
        let marca = x[a..b].windows(MARCA.len()).any(|w| w == MARCA);
        if marca {
            if righe.is_empty() {
                o.extend_from_slice(&x[fatto..a]);
            }
            let (r, n) = riga(&x[a..b], odt);
            righe.extend(r);
            colonne = colonne.max(n);
        } else {
            chiudi(&mut o, &mut righe, &mut colonne, &mut quante, &x[a..]);
            o.extend_from_slice(&x[fatto..b]);
        }
        fatto = b;
    }
    chiudi(&mut o, &mut righe, &mut colonne, &mut quante, &x[fatto..]);
    o.extend_from_slice(&x[fatto..]);
    o
}

/// Rifà il pacchetto `zip` (scritto da noi) con le tabelle.
pub fn scrivi(data: Vec<u8>, odt: bool, righe: &[String]) -> Option<Vec<u8>> {
    if !righe.iter().any(|l| l.starts_with(CELLA)) {
        return Some(data);
    }
    let testo = if odt { "content.xml" } else { "word/document.xml" };
    rifai(&data, Vec::new(), |nome, b| {
        if nome != testo {
            return;
        }
        *b = tabelle(b, odt);
        if odt {
            metti(b, " office:version", " xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\"");
            metti(b, "</office:automatic-styles>", "<style:style style:name=\"HaikuCella\" style:family=\"table-cell\"><style:table-cell-properties fo:padding=\"0.1cm\" fo:border=\"0.5pt solid #808080\"/></style:style>");
        }
    })
}

/// `nuovo` prima di `prima`, se c'è.
pub(super) fn metti(b: &mut Vec<u8>, prima: &str, nuovo: &str) {
    if let Some(k) = b.windows(prima.len()).position(|w| w == prima.as_bytes()) {
        b.splice(k..k, nuovo.bytes());
    }
}

#[cfg(test)]
mod tests {
    use crate::apps::documents::{package, unpack};

    #[test]
    fn una_tabella_va_in_word_e_in_writer_e_torna() {
        let mut c = haiku_carta::Carta::from_hdoc("@Titolo\n@\u{F100}uno\u{F100}due\n@\u{F100}tre & <4>\u{F100}\n@dopo\n@\u{F100}a\u{F100}b\u{F100}c");
        for odt in [false, true] {
            let b = package(&c, odt).unwrap();
            if let Ok(dir) = std::env::var("TABELLE") {
                std::fs::write(std::format!("{dir}/t.{}", if odt { "odt" } else { "docx" }), &b).unwrap();
            }
            c.t.lines = unpack(&b, odt).unwrap().t.lines;
            assert_eq!(c.t.lines, ["Titolo", "\u{F100}uno\u{F100}due", "\u{F100}tre & <4>\u{F100}", "dopo", "\u{F100}a\u{F100}b\u{F100}c"], "odt {odt}");
        }
    }
}
