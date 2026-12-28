//! Elenchi e titoli dei file di Word e Writer: prima di leggerli si scrivono nel testo («• », «1. »,
//! il rientro dei livelli), come li tiene Carta. Il lettore di `haiku_office` resta quello di sempre.
use super::figure::{parte, rifai};
use super::tabelle::metti;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Ogni tag di `x`: dove comincia, dove finisce e il suo nome (con «/» davanti se chiude).
pub(super) fn tags(x: &[u8]) -> impl Iterator<Item = (usize, usize, &[u8])> {
    let mut i = 0;
    core::iter::from_fn(move || {
        let a = i + x.get(i..)?.iter().position(|&b| b == b'<')?;
        let b = a + x[a..].iter().position(|&b| b == b'>')? + 1;
        i = b;
        let t = &x[a + 1..b - 1];
        let n = t.iter().enumerate().position(|(k, &c)| k > 0 && (c == b' ' || c == b'/' || c == b'\n')).unwrap_or(t.len());
        Some((a, b, &t[..n]))
    })
}

pub(super) fn attr<'a>(t: &'a [u8], key: &str) -> Option<&'a [u8]> {
    // Il nome intero: `w:line` non è `w:lineRule`.
    let p = t.windows(key.len() + 2).position(|w| w.starts_with(key.as_bytes()) && &w[key.len()..] == b"=\"")? + key.len() + 2;
    let v = &t[p..];
    Some(&v[..v.iter().position(|&b| b == b'"')?])
}

/// I segni d'elenco fin qui: un contatore per (elenco, livello).
#[derive(Default)]
struct Conta<'a>(Vec<(&'a [u8], usize, u32)>);

impl<'a> Conta<'a> {
    fn segno(&mut self, elenco: &'a [u8], livello: usize, numeri: bool) -> Vec<u8> {
        self.0.retain(|c| c.0 != elenco || c.1 <= livello);
        let n = match self.0.iter_mut().find(|c| c.0 == elenco && c.1 == livello) {
            Some(c) => {
                c.2 += 1;
                c.2
            }
            None => {
                self.0.push((elenco, livello, 1));
                1
            }
        };
        let rientro = "    ".repeat(livello.min(4));
        if numeri { format!("{rientro}{n}. ") } else { format!("{rientro}• ") }.into_bytes()
    }
}

/// `word/document.xml` con i segni d'elenco scritti. `numbering` e `styles` possono mancare (vuoti).
pub fn docx(doc: &[u8], numbering: &[u8], styles: &[u8]) -> Vec<u8> {
    // Elenco astratto → è numerato (conta il primo livello); poi numId → numerato.
    let (mut astratti, mut numeri): (Vec<(&[u8], bool)>, Vec<(&[u8], bool)>) = (Vec::new(), Vec::new());
    let (mut a, mut num, mut primo) = (None, None, false);
    for (x, y, n) in tags(numbering) {
        let t = &numbering[x..y];
        match n {
            b"w:abstractNum" => a = attr(t, "w:abstractNumId"),
            b"w:lvl" => primo = attr(t, "w:ilvl") == Some(b"0"),
            b"w:numFmt" if primo => astratti.extend(a.map(|a| (a, !matches!(attr(t, "w:val"), Some(b"bullet") | Some(b"none"))))),
            b"w:num" => num = attr(t, "w:numId"),
            b"w:abstractNumId" => {
                let si = attr(t, "w:val").and_then(|v| astratti.iter().find(|x| x.0 == v)).is_some_and(|x| x.1);
                numeri.extend(num.map(|id| (id, si)));
            }
            _ => {}
        }
    }
    // Stili di paragrafo che sono un elenco da soli («List Bullet»).
    let (mut di_stile, mut s): (Vec<(&[u8], &[u8])>, Option<&[u8]>) = (Vec::new(), None);
    for (x, y, n) in tags(styles) {
        match n {
            b"w:style" => s = attr(&styles[x..y], "w:styleId"),
            b"w:numId" => di_stile.extend(s.zip(attr(&styles[x..y], "w:val"))),
            _ => {}
        }
    }
    let (mut o, mut fatto, mut conta) = (Vec::with_capacity(doc.len()), 0, Conta::default());
    let (mut id, mut stile, mut livello) = (None, None, 0);
    for (x, y, n) in tags(doc) {
        let t = &doc[x..y];
        match n {
            b"w:p" => (id, stile, livello) = (None, None, 0),
            b"w:pStyle" => stile = attr(t, "w:val"),
            b"w:numId" => id = attr(t, "w:val"),
            b"w:ilvl" => livello = attr(t, "w:val").and_then(|v| core::str::from_utf8(v).ok()?.parse().ok()).unwrap_or(0),
            b"/w:pPr" => {
                let id = id.or_else(|| di_stile.iter().find(|x| Some(x.0) == stile).map(|x| x.1));
                let Some(id) = id.filter(|&i| i != b"0") else { continue };
                let segno = conta.segno(id, livello, numeri.iter().any(|x| x.0 == id && x.1));
                o.extend_from_slice(&doc[fatto..y]);
                o.extend_from_slice(b"<w:r><w:t>");
                o.extend(segno);
                o.extend_from_slice(b"</w:t></w:r>");
                fatto = y;
            }
            _ => {}
        }
    }
    o.extend_from_slice(&doc[fatto..]);
    o
}

/// `content.xml` di un odt: segni d'elenco scritti, e il paragrafo «Title» diventa un titolo.
pub fn odt(doc: &[u8], styles: &[u8]) -> Vec<u8> {
    // Elenchi numerati, e stili automatici figli di «Title».
    let (mut numerati, mut titoli): (Vec<&[u8]>, Vec<&[u8]>) = (Vec::new(), alloc::vec![b"Title".as_slice()]);
    for x in [styles, doc] {
        let mut nome = None;
        for (a, b, n) in tags(x) {
            let t = &x[a..b];
            match n {
                b"text:list-style" => nome = attr(t, "style:name"),
                b"text:list-level-style-number" if attr(t, "text:level") == Some(b"1") => numerati.extend(nome),
                b"style:style" if attr(t, "style:parent-style-name") == Some(b"Title") => titoli.extend(attr(t, "style:name")),
                _ => {}
            }
        }
    }
    let (mut o, mut fatto, mut conta) = (Vec::with_capacity(doc.len()), 0, Conta::default());
    // Profondità dell'elenco, il suo stile, se la voce aspetta il segno, se si è in un titolo.
    let (mut livello, mut elenco, mut voce, mut titolo) = (0usize, &b""[..], false, false);
    for (x, y, n) in tags(doc) {
        let t = &doc[x..y];
        let vuoto = t.ends_with(b"/>");
        match n {
            b"text:list" if !vuoto => {
                if livello == 0 {
                    elenco = attr(t, "text:style-name").unwrap_or(b"");
                }
                livello += 1;
            }
            b"/text:list" => livello = livello.saturating_sub(1),
            b"text:list-item" => voce = !vuoto,
            b"text:p" => {
                titolo = !vuoto && attr(t, "text:style-name").is_some_and(|s| titoli.contains(&s));
                if titolo {
                    o.extend_from_slice(&doc[fatto..x]);
                    o.extend_from_slice(b"<text:h text:outline-level=\"1\">");
                    fatto = y;
                }
                if core::mem::take(&mut voce) && !vuoto && livello > 0 {
                    o.extend_from_slice(&doc[fatto..y]);
                    o.extend(conta.segno(elenco, livello - 1, numerati.contains(&elenco)));
                    fatto = y;
                }
            }
            b"/text:p" if core::mem::take(&mut titolo) => {
                o.extend_from_slice(&doc[fatto..x]);
                o.extend_from_slice(b"</text:h>");
                fatto = y;
            }
            _ => {}
        }
    }
    o.extend_from_slice(&doc[fatto..]);
    o
}

/// Le righe d'elenco: livello, numerato, quanti caratteri di segno.
fn voci(lines: &[String]) -> Vec<Option<(usize, bool, usize)>> {
    lines.iter().map(|l| {
        let (p, n) = haiku_carta::prefix(l);
        let spazi = l.len() - l.trim_start_matches(' ').len();
        (p > 0).then_some(((spazi / 4).min(4), n.is_some(), p))
    }).collect()
}

/// Toglie i primi `resto` caratteri di testo dal pezzo `t`.
fn senza<'a>(t: &'a [u8], resto: &mut usize) -> &'a [u8] {
    let s = core::str::from_utf8(t).unwrap_or("");
    let mut it = s.char_indices();
    while *resto > 0 && it.next().is_some() {
        *resto -= 1;
    }
    &t[it.as_str().as_ptr() as usize - s.as_ptr() as usize..]
}

/// `document.xml` scritto da noi: le voci diventano elenchi di Word (`numId` 1 puntato, da 2 i numerati,
/// uno per elenco così ognuno riparte). Rende anche quanti numerati ci sono.
fn in_word(x: &[u8], v: &[Option<(usize, bool, usize)>]) -> (Vec<u8>, usize) {
    let (mut o, mut fatto, mut p, mut numerati, mut aperto) = (Vec::with_capacity(x.len() * 2), 0, 0usize, 0, false);
    let (mut voce, mut togli, mut in_t, mut messa) = (None, 0, false, true);
    for (a, b, n) in tags(x) {
        o.extend_from_slice(if in_t { senza(&x[fatto..a], &mut togli) } else { &x[fatto..a] });
        fatto = b;
        let numpr = |o: &mut Vec<u8>, l: usize, id: usize| o.extend(format!("<w:numPr><w:ilvl w:val=\"{l}\"/><w:numId w:val=\"{id}\"/></w:numPr>").bytes());
        match n {
            b"w:p" => {
                voce = v.get(p).copied().flatten();
                p += 1;
                match voce {
                    Some((_, num, segni)) => {
                        if num && !aperto {
                            numerati += 1;
                            aperto = true;
                        }
                        (togli, messa) = (segni, false);
                    }
                    None => (aperto, messa) = (false, true),
                }
                o.extend_from_slice(&x[a..b]);
                if let Some((l, num, _)) = voce.filter(|_| !x[b..].starts_with(b"<w:pPr>")) {
                    o.extend_from_slice(b"<w:pPr>");
                    numpr(&mut o, l, if num { 1 + numerati } else { 1 });
                    o.extend_from_slice(b"</w:pPr>");
                    messa = true;
                }
                continue;
            }
            b"w:spacing" | b"w:jc" | b"w:sectPr" | b"/w:pPr" if !messa => {
                if let Some((l, num, _)) = voce {
                    numpr(&mut o, l, if num { 1 + numerati } else { 1 });
                    messa = true;
                }
            }
            b"w:t" => in_t = !x[a..b].ends_with(b"/>"),
            b"/w:t" => in_t = false,
            _ => {}
        }
        o.extend_from_slice(&x[a..b]);
    }
    o.extend_from_slice(&x[fatto..]);
    (o, numerati)
}

/// `content.xml` scritto da noi: le voci di seguito diventano `text:list`, annidate per livello.
fn in_writer(x: &[u8], v: &[Option<(usize, bool, usize)>]) -> Vec<u8> {
    let (mut o, mut fatto, mut p, mut togli, mut dentro) = (Vec::with_capacity(x.len() * 2), 0, 0usize, 0, 0u32);
    // Quanti `text:list` sono aperti; il loro stile si dice al primo.
    let (mut aperti, mut voce) = (0usize, None);
    let chiudi = |o: &mut Vec<u8>, aperti: &mut usize, fino: usize| {
        while *aperti > fino {
            o.extend_from_slice(b"</text:list-item></text:list>");
            *aperti -= 1;
        }
    };
    for (a, b, n) in tags(x) {
        o.extend_from_slice(if dentro > 0 { senza(&x[fatto..a], &mut togli) } else { &x[fatto..a] });
        fatto = b;
        let t = &x[a..b];
        let paragrafo = matches!(n, b"text:p" | b"text:h");
        if paragrafo && dentro == 0 {
            voce = v.get(p).copied().flatten();
            p += 1;
            match voce {
                Some((l, num, segni)) => {
                    togli = segni;
                    let stile = if num { "HaikuNum" } else { "HaikuPunti" };
                    chiudi(&mut o, &mut aperti, l + 1);
                    if aperti == l + 1 {
                        o.extend_from_slice(b"</text:list-item><text:list-item>");
                    }
                    while aperti < l + 1 {
                        o.extend(if aperti == 0 { format!("<text:list text:style-name=\"{stile}\"><text:list-item>") } else { String::from("<text:list><text:list-item>") }.bytes());
                        aperti += 1;
                    }
                }
                None => chiudi(&mut o, &mut aperti, 0),
            }
        } else if aperti > 0 && dentro == 0 {
            chiudi(&mut o, &mut aperti, 0);
        }
        if paragrafo && !t.ends_with(b"/>") {
            dentro += 1;
        } else if matches!(n, b"/text:p" | b"/text:h") {
            dentro = dentro.saturating_sub(1);
        }
        o.extend_from_slice(t);
    }
    let _ = voce;
    o.extend_from_slice(&x[fatto..]);
    o
}

/// Rifà il pacchetto `zip` (scritto da noi) con elenchi veri al posto dei segni nel testo.
pub fn scrivi(data: Vec<u8>, odt_: bool, lines: &[String]) -> Option<Vec<u8>> {
    let v = voci(lines);
    if v.iter().all(Option::is_none) {
        return Some(data);
    }
    const TIPO: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml";
    const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering";
    let mut numerati = 0;
    let mut extra = Vec::new();
    if !odt_ {
        numerati = in_word(&parte(&data, "word/document.xml")?, &v).1;
        let livelli = |num: bool| (0..5).map(|l| {
            let (fmt, segno) = if num { ("decimal", format!("%{}.", l + 1)) } else { ("bullet", String::from("•")) };
            format!("<w:lvl w:ilvl=\"{l}\"><w:start w:val=\"1\"/><w:numFmt w:val=\"{fmt}\"/><w:lvlText w:val=\"{segno}\"/><w:pPr><w:ind w:left=\"{}\" w:hanging=\"360\"/></w:pPr></w:lvl>", 720 * (l + 1))
        }).collect::<String>();
        let elenchi: String = (2..2 + numerati).map(|id| format!("<w:num w:numId=\"{id}\"><w:abstractNumId w:val=\"1\"/><w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"1\"/></w:lvlOverride></w:num>")).collect();
        extra.push((String::from("word/numbering.xml"), format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:abstractNum w:abstractNumId=\"0\">{}</w:abstractNum><w:abstractNum w:abstractNumId=\"1\">{}</w:abstractNum><w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>{elenchi}</w:numbering>", livelli(false), livelli(true)).into_bytes()));
    }
    let _ = numerati;
    rifai(&data, extra, |nome, b| match nome {
        "word/document.xml" => *b = in_word(b, &v).0,
        "[Content_Types].xml" if !odt_ => metti(b, "</Types>", &format!("<Override PartName=\"/word/numbering.xml\" ContentType=\"{TIPO}\"/>")),
        "word/_rels/document.xml.rels" => metti(b, "</Relationships>", &format!("<Relationship Id=\"elenchi\" Type=\"{REL}\" Target=\"numbering.xml\"/>")),
        "content.xml" => {
            *b = in_writer(b, &v);
            let livelli = |num: bool| (1..=5).map(|l| {
                let (tag, cosa) = if num { ("number", "style:num-format=\"1\" style:num-suffix=\".\"") } else { ("bullet", "text:bullet-char=\"•\"") };
                format!("<text:list-level-style-{tag} text:level=\"{l}\" {cosa}><style:list-level-properties text:space-before=\"{}cm\" text:min-label-width=\"0.6cm\"/></text:list-level-style-{tag}>", (l - 1) as f32 * 0.7)
            }).collect::<String>();
            metti(b, "</office:automatic-styles>", &format!("<text:list-style style:name=\"HaikuPunti\">{}</text:list-style><text:list-style style:name=\"HaikuNum\">{}</text:list-style>", livelli(false), livelli(true)));
        }
        _ => {}
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn gli_elenchi_vanno_veri_e_tornano() {
        let lines = ["Titolo", "• uno", "    • dentro", "• due", "fine", "1. primo", "2. secondo", "    1. sotto"];
        let c = haiku_carta::Carta::from_hdoc(&lines.map(|l| alloc::format!("@{l}")).join("\n"));
        for odt in [false, true] {
            let b = crate::apps::documents::package(&c, odt).unwrap();
            if let Ok(dir) = std::env::var("ELENCHI") {
                std::fs::write(alloc::format!("{dir}/e.{}", if odt { "odt" } else { "docx" }), &b).unwrap();
            }
            assert_eq!(crate::apps::documents::unpack(&b, odt).unwrap().t.lines, c.t.lines, "odt {odt}");
        }
    }

    #[test]
    fn i_segni_di_word_e_writer() {
        let p = |id| alloc::format!("<w:p><w:pPr><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"{id}\"/></w:numPr></w:pPr><w:r><w:t>a</w:t></w:r></w:p>");
        let num = b"<w:abstractNum w:abstractNumId=\"0\"><w:lvl w:ilvl=\"0\"><w:numFmt w:val=\"decimal\"/></w:lvl></w:abstractNum><w:num w:numId=\"2\"><w:abstractNumId w:val=\"0\"/></w:num>";
        let d = super::docx((p(2) + &p(2) + &p(1) + &p(0)).as_bytes(), num, b"");
        let d = core::str::from_utf8(&d).unwrap();
        assert!(d.contains("<w:t>1. </w:t>") && d.contains("<w:t>2. </w:t>") && d.matches("<w:t>• </w:t>").count() == 1);
        let o = super::odt("<text:list text:style-name=\"L\"><text:list-item><text:p>a</text:p></text:list-item></text:list><text:p text:style-name=\"Title\">T</text:p>".as_bytes(), b"");
        let o = core::str::from_utf8(&o).unwrap();
        assert!(o.contains("<text:p>• a</text:p>") && o.contains("<text:h text:outline-level=\"1\">T</text:h>"));
    }
}
