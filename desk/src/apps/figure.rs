//! Le immagini di Word e Writer: leggendo, ogni disegno diventa il segno di Carta; esportando, il
//! segno torna un disegno con il suo file nel pacchetto.
use super::tabelle::metti as metti_in;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_carta::figure::{figura, metti, segno, Immagine};
use haiku_office::zip;
use prisma::image::{decode, encode, Format};

/// Il file di un'immagine come lo tiene Carta: JPEG su bianco, lato al più 1200 (in un documento ce ne stanno una ventina).
pub fn immagine(file: &[u8], largo: u16) -> Option<Immagine> {
    pronta(decode(file).ok()?, largo)
}

pub fn pronta(mut i: prisma::Image, largo: u16) -> Option<Immagine> {
    let passo = i.w.max(i.h).div_ceil(1200).max(1);
    let (w, h) = ((i.w / passo).max(1), (i.h / passo).max(1));
    let su_bianco = |p: u32| {
        let a = p >> 24;
        let c = |s: u32| ((p >> s & 255) * a + 255 * (255 - a)) / 255 << s;
        0xFF00_0000 | c(16) | c(8) | c(0)
    };
    i.px = (0..w * h).map(|k| su_bianco(i.px[(k / w * passo * i.w + k % w * passo) as usize])).collect();
    (i.w, i.h) = (w, h);
    Some(Immagine { jpg: encode(&i, Format::Jpeg, 80).ok()?, w: w.min(65535) as u16, h: h.min(65535) as u16, largo, grafico: None })
}

fn trova(x: &[u8], cosa: &str) -> Option<usize> {
    x.windows(cosa.len()).position(|w| w == cosa.as_bytes())
}

fn attr<'a>(t: &'a [u8], key: &str) -> Option<&'a str> {
    let p = trova(t, &format!("{key}=\""))? + key.len() + 2;
    core::str::from_utf8(&t[p..p + t[p..].iter().position(|&b| b == b'"')?]).ok()
}

/// Il contenuto di una parte del pacchetto (al più 4 MB); vuota se manca.
pub fn parte(data: &[u8], nome: &str) -> Option<Vec<u8>> {
    let mut size = None;
    zip::voci(data, |v| {
        size = (v.nome == nome.as_bytes()).then_some(v.size);
        size.is_some()
    })?;
    let Some(size) = size else { return Some(Vec::new()) };
    let mut b = alloc::vec![0u8; (size <= 4 << 20).then_some(size)?];
    let n = zip::extract(data, nome.as_bytes(), &mut b).ok()?;
    b.truncate(n);
    Some(b)
}

/// Lunghezza di un odt («5.08cm», «2in») in punti a 96 per pollice.
fn punti(s: &str) -> Option<u16> {
    let k = s.find(|c: char| c.is_ascii_alphabetic())?;
    let (v, u) = s.split_at(k);
    let v: f32 = v.parse().ok()?;
    let per = match u {
        "in" => 96.0,
        "cm" => 37.8,
        "mm" => 3.78,
        "pt" => 1.333,
        _ => return None,
    };
    Some((v * per) as u16)
}

/// Ogni `<w:drawing>` (docx) o `<draw:frame>` (odt) con un'immagine diventa il suo segno.
pub fn leggi(data: &[u8], xml: Vec<u8>, odt: bool, v: &mut Vec<Immagine>) -> Vec<u8> {
    let (apre, chiude) = if odt { ("<draw:frame", "</draw:frame>") } else { ("<w:drawing>", "</w:drawing>") };
    if trova(&xml, apre).is_none() {
        return xml;
    }
    let rels = if odt { None } else { parte(data, "word/_rels/document.xml.rels") };
    let (mut o, mut resto) = (Vec::with_capacity(xml.len()), &xml[..]);
    while let Some(a) = trova(resto, apre) {
        let Some(b) = trova(&resto[a..], chiude).map(|b| a + b + chiude.len()) else { break };
        let t = &resto[a..b];
        let nome = if odt {
            attr(t, "xlink:href").map(|h| h.trim_start_matches("./").into())
        } else {
            attr(t, "r:embed").and_then(|id| {
                let r = rels.as_deref()?;
                let k = trova(r, &format!("Id=\"{id}\""))?;
                let a = r[..k].iter().rposition(|&c| c == b'<')?;
                let target = attr(&r[a..a + r[a..].iter().position(|&c| c == b'>')?], "Target")?;
                Some(target.strip_prefix('/').map_or_else(|| format!("word/{target}"), String::from))
            })
        };
        let largo = if odt { attr(t, "svg:width").and_then(punti) } else { attr(t, "cx").and_then(|c| Some((c.parse::<u64>().ok()? / 9525).min(640) as u16)) };
        let n = nome.and_then(|n: String| parte(data, &n)).and_then(|f| immagine(&f, largo.unwrap_or(0).min(640))).and_then(|i| metti(v, &i));
        o.extend_from_slice(&resto[..a]);
        match n {
            Some(n) => {
                let c = segno(n);
                o.extend(if odt { format!("{c}") } else { format!("<w:t>{c}</w:t>") }.bytes());
            }
            // Un disegno che non si legge (forme, grafici) resta com'è: il lettore lo salta.
            None => o.extend_from_slice(t),
        }
        resto = &resto[b..];
    }
    o.extend_from_slice(resto);
    o
}

/// Rifà il pacchetto `zip` (scritto da noi) con le immagini al posto dei segni.
pub fn scrivi(data: Vec<u8>, odt: bool, v: &[Immagine]) -> Option<Vec<u8>> {
    let testo = if odt { "content.xml" } else { "word/document.xml" };
    let x = parte(&data, testo)?;
    let x = core::str::from_utf8(&x).ok()?;
    if !x.chars().any(|c| figura(c).is_some()) {
        return Some(data);
    }
    let cartella = if odt { "Pictures/" } else { "word/media/" };
    let (mut doc, mut usate) = (String::with_capacity(x.len()), Vec::new());
    for (k, c) in x.chars().enumerate() {
        let Some((n, i)) = figura(c).and_then(|n| Some((n, v.get(n)?))) else {
            doc.push(c);
            continue;
        };
        // Larga come a video, mai oltre le righe della pagina.
        let w = (if i.largo > 0 { i.largo } else { i.w } as u64).min(642);
        let h = (w * i.h as u64 / i.w.max(1) as u64).max(1);
        if odt {
            doc.push_str(&format!("<draw:frame draw:name=\"Immagine{k}\" text:anchor-type=\"as-char\" svg:width=\"{}pt\" svg:height=\"{}pt\"><draw:image xlink:href=\"Pictures/i{n}.jpg\" xlink:type=\"simple\"/></draw:frame>", w * 3 / 4, h * 3 / 4));
        } else {
            let (cx, cy) = (w * 9525, h * 9525);
            doc.push_str(&format!("</w:t></w:r><w:r><w:drawing><wp:inline xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{k}\" name=\"Immagine{k}\"/><a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:nvPicPr><pic:cNvPr id=\"{k}\" name=\"i{n}.jpg\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" r:embed=\"img{n}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r><w:r><w:t xml:space=\"preserve\">"));
        }
        if !usate.contains(&n) {
            usate.push(n);
        }
    }
    let extra = usate.iter().map(|&n| (format!("{cartella}i{n}.jpg"), v[n].jpg.clone())).collect();
    rifai(&data, extra, |nome, b| {
        // Cosa c'è nel pacchetto, detto anche nei suoi indici.
        match nome {
            "[Content_Types].xml" => metti_in(b, "</Types>", "<Default Extension=\"jpg\" ContentType=\"image/jpeg\"/>"),
            "word/_rels/document.xml.rels" => metti_in(b, "</Relationships>", &usate.iter().map(|n| format!("<Relationship Id=\"img{n}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"media/i{n}.jpg\"/>")).collect::<String>()),
            "META-INF/manifest.xml" => metti_in(b, "</manifest:manifest>", &usate.iter().map(|n| format!("<manifest:file-entry manifest:full-path=\"Pictures/i{n}.jpg\" manifest:media-type=\"image/jpeg\"/>")).collect::<String>()),
            _ => {}
        }
        if nome == testo {
            *b = core::mem::take(&mut doc).into_bytes();
            if odt {
                metti_in(b, " office:version", " xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\" xmlns:xlink=\"http://www.w3.org/1999/xlink\"");
            }
        }
    })
}

/// Riscrive il pacchetto zip: `cambia` ogni parte che c'è, `extra` quelle nuove.
pub fn rifai(data: &[u8], extra: Vec<(String, Vec<u8>)>, mut cambia: impl FnMut(&str, &mut Vec<u8>)) -> Option<Vec<u8>> {
    let mut nomi: Vec<String> = Vec::new();
    zip::voci(data, |e| {
        nomi.push(String::from_utf8_lossy(e.nome).into_owned());
        false
    })?;
    let mut voci: Vec<(String, Vec<u8>)> = Vec::new();
    for nome in nomi {
        let mut b = parte(data, &nome)?;
        cambia(&nome, &mut b);
        voci.push((nome, b));
    }
    voci.extend(extra);
    let parti: Vec<(&[u8], &[u8])> = voci.iter().map(|(n, b)| (n.as_bytes(), &b[..])).collect();
    let mut o = alloc::vec![0u8; voci.iter().map(|(n, b)| b.len() + 2 * n.len() + 128).sum::<usize>() + 128];
    let n = zip::write(&parti, &mut o).ok()?;
    o.truncate(n);
    Some(o)
}

#[cfg(test)]
mod tests {
    use crate::apps::documents::{package, unpack};

    #[test]
    fn un_immagine_va_in_word_e_in_writer_e_torna() {
        let img = prisma::Image { w: 40, h: 20, px: alloc::vec![0xFF20_80C0; 800] };
        let jpg = super::encode(&img, super::Format::Jpeg, 90).unwrap();
        let mut c = haiku_carta::Carta::from_hdoc("@testo");
        assert!(c.inserisci_figura(super::immagine(&jpg, 200).unwrap()));
        for odt in [false, true] {
            let b = unpack(&package(&c, odt).unwrap(), odt).unwrap();
            assert_eq!(b.t.lines, c.t.lines, "odt {odt}");
            let i = &b.t.side.figure[0];
            assert!(i.w == 40 && i.h == 20 && (199..=200).contains(&i.largo), "{} {} {}", i.w, i.h, i.largo);
        }
    }
}
