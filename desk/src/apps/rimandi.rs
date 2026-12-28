//! Collegamenti, note a piè di pagina e sommario di Word e Writer. Come in `carattere`: nel testo
//! viaggiano come segni privati, messi e tolti qui nell'XML del pacchetto.
use super::elenchi::{attr, tags};
use super::figure::{parte, rifai};
use super::tabelle::metti;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use haiku_carta::piedi::SOMMARIO;
use haiku_carta::rich::{nota_piede, segno_piede};
use haiku_carta::Carta;

/// `U+E800 + k`: da qui il collegamento `k` (0 = fine).
pub const LINK: u32 = 0xE800;

pub fn link(c: char) -> Option<u32> {
    (LINK..LINK + 128).contains(&(c as u32)).then(|| c as u32 - LINK)
}

fn segno(k: u32) -> char {
    char::from_u32(LINK + k).unwrap_or(' ')
}

const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const W: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn chiaro(s: &[u8]) -> String {
    String::from_utf8_lossy(s).replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// Il link come va scritto fuori: uno senza schema è un sito.
pub fn indirizzo(u: &str) -> String {
    if u.contains(':') || u.starts_with('#') { u.into() } else { format!("https://{u}") }
}

/// Le voci del sommario, come il campo di Word o l'indice di Writer.
fn sommario(c: &Carta, odt: bool) -> String {
    let v = c.sommario();
    if odt {
        let voci: String = v.iter().map(|x| format!("<text:p>{}<text:tab/>{}</text:p>", esc(&x.1), x.2)).collect();
        return format!("<text:table-of-content text:name=\"Sommario\"><text:table-of-content-source text:outline-level=\"3\"/><text:index-body>{voci}</text:index-body></text:table-of-content>");
    }
    let campo = |t: &str| format!("<w:r><w:fldChar w:fldCharType=\"{t}\"/></w:r>");
    let inizio = format!("{}<w:r><w:instrText xml:space=\"preserve\"> TOC \\o \"1-3\" </w:instrText></w:r>{}", campo("begin"), campo("separate"));
    let n = v.len().max(1);
    (0..n)
        .map(|i| {
            let (livello, testo, pagina) = v.get(i).cloned().unwrap_or((1, String::new(), 1));
            format!(
                "<w:p><w:pPr><w:tabs><w:tab w:val=\"right\" w:leader=\"dot\" w:pos=\"9000\"/></w:tabs><w:ind w:left=\"{}\"/></w:pPr>{}<w:r><w:t xml:space=\"preserve\">{}</w:t></w:r><w:r><w:tab/></w:r><w:r><w:t>{pagina}</w:t></w:r>{}</w:p>",
                (livello as u32 - 1) * 440,
                if i == 0 { inizio.as_str() } else { "" },
                esc(&testo),
                if i + 1 == n { campo("end") } else { String::new() }
            )
        })
        .collect()
}

/// Cambia i segni nel testo dell'XML scritto da noi.
fn fuori(x: &[u8], c: &Carta, odt: bool) -> Vec<u8> {
    let s = String::from_utf8_lossy(x);
    let q = &c.t.side;
    let mut o = String::with_capacity(s.len());
    // Il testo dentro un `<…>` non si tocca: i segni stanno solo fuori.
    let (mut rpr, mut span, mut aperto) = (0..0, 0..0, false);
    let mut fatto = 0;
    for (a, b, n) in tags(x) {
        for ch in s[fatto..a].chars() {
            if let Some(k) = link(ch) {
                let url = q.link.get((k as usize).wrapping_sub(1)).map(|u| esc(&indirizzo(u)));
                if odt {
                    let s_ = &s[span.clone()];
                    if !s_.is_empty() {
                        o += "</text:span>";
                    }
                    if core::mem::take(&mut aperto) {
                        o += "</text:a>";
                    }
                    if let Some(u) = url {
                        aperto = true;
                        o += &format!("<text:a xlink:type=\"simple\" xlink:href=\"{u}\">");
                    }
                    o += s_;
                } else {
                    o += "</w:t></w:r>";
                    if core::mem::take(&mut aperto) {
                        o += "</w:hyperlink>";
                    }
                    if url.is_some() {
                        aperto = true;
                        o += &format!("<w:hyperlink xmlns:r=\"{REL}\" r:id=\"lk{k}\">");
                    }
                    o += &format!("<w:r>{}<w:t xml:space=\"preserve\">", &s[rpr.clone()]);
                }
            } else if let Some(n) = nota_piede(ch) {
                if odt {
                    let k = c.t.lines.iter().flat_map(|l| l.chars().filter_map(nota_piede)).position(|x| x == n).unwrap_or(n) + 1;
                    let t = q.piedini.get(n).map_or(String::new(), |t| esc(t));
                    o += &format!("<text:note text:note-class=\"footnote\"><text:note-citation>{k}</text:note-citation><text:note-body><text:p>{t}</text:p></text:note-body></text:note>");
                } else {
                    o += &format!("</w:t></w:r><w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:footnoteReference w:id=\"{}\"/></w:r><w:r>{}<w:t xml:space=\"preserve\">", n + 1, &s[rpr.clone()]);
                }
            } else {
                o.push(ch);
            }
        }
        fatto = b;
        match n {
            b"w:r" => rpr = 0..0,
            b"w:rPr" if !s[a..b].ends_with("/>") => rpr = a..a,
            b"/w:rPr" => rpr.end = b,
            b"text:span" if !s[a..b].ends_with("/>") => span = a..b,
            b"/text:span" => span = 0..0,
            _ => {}
        }
        o += &s[a..b];
    }
    o += &s[fatto..];
    // Il sommario prende il posto del suo paragrafo.
    let (apre, chiude) = if odt { ("<text:p", "</text:p>") } else { ("<w:p>", "</w:p>") };
    while let Some(i) = o.find(SOMMARIO) {
        let a = o[..i].rfind(apre).unwrap_or(i);
        let b = o[i..].find(chiude).map_or(o.len(), |j| i + j + chiude.len());
        o.replace_range(a..b, &sommario(c, odt));
    }
    if odt && !q.link.is_empty() && !o.contains("xmlns:xlink") {
        o = o.replacen("<office:document-content", "<office:document-content xmlns:xlink=\"http://www.w3.org/1999/xlink\"", 1);
    }
    o.into_bytes()
}

/// Rifà il pacchetto scritto da noi con collegamenti, note e sommario. Va per ultimo: il sommario
/// aggiunge paragrafi.
pub fn scrivi(data: Vec<u8>, odt: bool, c: &Carta) -> Option<Vec<u8>> {
    let q = &c.t.side;
    let note = c.t.lines.iter().any(|l| l.chars().any(|c| nota_piede(c).is_some()));
    if q.link.is_empty() && !note && !c.t.lines.iter().any(|l| l == SOMMARIO) {
        return Some(data);
    }
    let mut extra = Vec::new();
    if note && !odt {
        let voci: String = q.piedini.iter().enumerate().map(|(n, t)| format!("<w:footnote w:id=\"{}\"><w:p><w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:footnoteRef/></w:r><w:r><w:t xml:space=\"preserve\"> {}</w:t></w:r></w:p></w:footnote>", n + 1, esc(t))).collect();
        let filo = |id: i32, t: &str| format!("<w:footnote w:type=\"{t}\" w:id=\"{id}\"><w:p><w:r><w:{t}/></w:r></w:p></w:footnote>");
        let s = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><w:footnotes {W}>{}{}{voci}</w:footnotes>", filo(-1, "separator"), filo(0, "continuationSeparator"));
        extra.push((String::from("word/footnotes.xml"), s.into_bytes()));
    }
    rifai(&data, extra, |nome, b| match nome {
        "content.xml" | "word/document.xml" => *b = fuori(b, c, odt),
        "[Content_Types].xml" if note && !odt => metti(b, "</Types>", "<Override PartName=\"/word/footnotes.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml\"/>"),
        "word/_rels/document.xml.rels" => {
            let mut r: String = q.link.iter().enumerate().map(|(i, u)| format!("<Relationship Id=\"lk{}\" Type=\"{REL}/hyperlink\" Target=\"{}\" TargetMode=\"External\"/>", i + 1, esc(&indirizzo(u)))).collect();
            if note {
                r += &format!("<Relationship Id=\"note\" Type=\"{REL}/footnotes\" Target=\"footnotes.xml\"/>");
            }
            metti(b, "</Relationships>", &r);
        }
        _ => {}
    })
}

/// Le parole di un pezzo di XML: il testo fra i tag, senza quello dei richiami.
fn parole(x: &str) -> String {
    let (mut s, mut dentro) = (String::new(), false);
    for c in x.chars() {
        match c {
            '<' => dentro = true,
            '>' => dentro = false,
            c if !dentro => s.push(c),
            _ => {}
        }
    }
    chiaro(s.as_bytes()).trim().to_string()
}

/// Legge collegamenti, note e sommario: nel testo restano i segni, il resto finisce in `link` e `note`.
pub fn leggi(data: &[u8], x: Vec<u8>, odt: bool, link_: &mut Vec<String>, note: &mut Vec<String>) -> Vec<u8> {
    let s = String::from_utf8_lossy(&x);
    let mut collega = |u: String| {
        let i = link_.iter().position(|x| *x == u).or_else(|| (link_.len() < 127).then(|| (link_.push(u), link_.len() - 1).1));
        i.map_or(0, |i| i as u32 + 1)
    };
    // Le note di Word, per numero.
    let piedi = if odt { String::new() } else { String::from_utf8_lossy(&parte(data, "word/footnotes.xml").unwrap_or_default()).into_owned() };
    let rels = if odt { Vec::new() } else { parte(data, "word/_rels/document.xml.rels").unwrap_or_default() };
    let bersaglio = |id: &[u8]| tags(&rels).map(|t| &rels[t.0..t.1]).find(|t| attr(t, "Id") == Some(id)).and_then(|t| attr(t, "Target")).map(chiaro);
    let mut o = String::with_capacity(s.len());
    let mut fatto = 0;
    // Fin dove saltare; campi aperti; l'inizio del paragrafo in `o`; quanto è fondo il campo del sommario.
    let (mut salta, mut campi, mut paragrafo, mut indice) = (0, 0, 0, 0);
    let mut a_capo = false;
    for (a, b, n) in tags(&x) {
        if a < salta {
            continue;
        }
        let t = &x[a..b];
        if indice == 0 {
            o += &s[fatto.max(salta)..a];
        }
        fatto = b;
        let mut tieni = true;
        match n {
            b"w:p" => paragrafo = o.len(),
            b"w:fldChar" => match attr(t, "w:fldCharType") {
                Some(b"begin") => campi += 1,
                Some(b"end") => {
                    if indice == campi {
                        (indice, tieni, a_capo) = (0, false, true);
                    }
                    campi -= 1;
                }
                _ => {}
            },
            b"w:instrText" if indice == 0 && s[b..].trim_start().starts_with("TOC") => {
                indice = campi;
                o.truncate(paragrafo);
                o += &format!("<w:p><w:r><w:t>{SOMMARIO}</w:t></w:r></w:p>");
                tieni = false;
            }
            // La fine del paragrafo dove il sommario si chiude non serve.
            b"/w:p" if a_capo => (a_capo, tieni) = (false, false),
            b"text:table-of-content" => {
                salta = s[a..].find("</text:table-of-content>").map_or(s.len(), |j| a + j + 24);
                o += &format!("<text:p>{SOMMARIO}</text:p>");
                continue;
            }
            b"w:hyperlink" if indice == 0 && !t.ends_with(b"/>") => {
                let u = attr(t, "r:id").and_then(bersaglio).or_else(|| attr(t, "w:anchor").map(|a| format!("#{}", chiaro(a))));
                if let Some(k) = u.map(&mut collega) {
                    o += &s[a..b];
                    o += &format!("<w:r><w:t>{}</w:t></w:r>", segno(k));
                    continue;
                }
            }
            b"/w:hyperlink" if indice == 0 => o += &format!("<w:r><w:t>{}</w:t></w:r>", segno(0)),
            b"text:a" if !t.ends_with(b"/>") => {
                let k = attr(t, "xlink:href").map(chiaro).map_or(0, &mut collega);
                o += &s[a..b];
                o.push(segno(k));
                continue;
            }
            b"/text:a" => o.push(segno(0)),
            b"w:footnoteReference" if indice == 0 => {
                let apre = format!("w:id=\"{}\"", chiaro(attr(t, "w:id").unwrap_or(b"")));
                let corpo = piedi.find(&apre).and_then(|i| piedi[i..].find("</w:footnote>").map(|j| &piedi[i..i + j]));
                if let Some(c) = corpo.filter(|_| note.len() < 256) {
                    let testo = c.find('>').map_or("", |i| &c[i + 1..]);
                    o += &format!("<w:t>{}</w:t>", segno_piede(note.len()));
                    note.push(parole(testo));
                }
                tieni = false;
            }
            b"text:note" if !t.ends_with(b"/>") => {
                let fine = s[a..].find("</text:note>").map_or(s.len(), |j| a + j);
                let corpo = s[a..fine].find("<text:note-body>").map_or("", |i| &s[a + i..fine]);
                if note.len() < 256 {
                    o.push(segno_piede(note.len()));
                    note.push(parole(corpo));
                }
                salta = (fine + "</text:note>".len()).min(s.len());
                continue;
            }
            _ => {}
        }
        if tieni && indice == 0 {
            o += &s[a..b];
        }
    }
    o += &s[fatto.max(salta).min(s.len())..];
    o.into_bytes()
}

#[cfg(test)]
mod tests {
    use crate::apps::documents::{package, unpack};

    #[test]
    fn collegamenti_note_e_sommario_vanno_e_tornano() {
        // Titolo, sommario, un collegamento in mezzo a una riga, una nota.
        let hdoc = "@\u{F101}\nAPrimo capitolo\n@\u{EC01}example.org/a?b=1&c=2\u{E400}\u{ED00}La nota <una>\u{E400}vedi \u{EB01}il sito\u{EB00} e basta\u{F200}.";
        let c = haiku_carta::Carta::from_hdoc(&hdoc);
        assert_eq!(c.t.side.link.len(), 1);
        for odt in [false, true] {
            let b = package(&c, odt).unwrap();
            if let Ok(dir) = std::env::var("CARATTERI") {
                std::fs::write(std::format!("{dir}/r.{}", if odt { "odt" } else { "docx" }), &b).unwrap();
            }
            let d = unpack(&b, odt).unwrap();
            assert_eq!(d.t.lines, c.t.lines, "odt {odt}");
            assert_eq!(d.t.side.piedini, c.t.side.piedini, "odt {odt}");
            assert_eq!(d.t.side.link, ["https://example.org/a?b=1&c=2"], "odt {odt}");
            let k = |c: &haiku_carta::Carta| c.t.side.runs[2].iter().map(|k| k >> 25).collect::<std::vec::Vec<_>>();
            assert_eq!(k(&d), k(&c), "odt {odt}");
        }
    }
}
