//! Presentazioni: formato nativo di testo (diapositive separate da una riga `---`).
//! Lettura PPTX testuale; scrittura di presentazioni minime con tema, master e layout.
//! La via a sezioni conserva ordine e separatori letterali, non oggetti o formattazione.
//! Solo `core`, nessuna allocazione.

use crate::formats::{tag, text};
use crate::text::Error;
use crate::zip;

/// Numero di diapositive del testo nativo (una riga `---` separa due diapositive).
pub fn count(src: &[u8]) -> usize {
    1 + src.split(|&b| b == b'\n').filter(|l| *l == b"---").count()
}

/// Testo della diapositiva `idx`, senza le righe separatrici.
pub fn slide(src: &[u8], idx: usize) -> Option<&[u8]> {
    let mut start = 0;
    for n in 0..=idx {
        let mut p = start;
        loop {
            let e = src[p..].iter().position(|&b| b == b'\n').map_or(src.len(), |q| p + q);
            if &src[p..e] == b"---" {
                let end = if p > start { p - 1 } else { start };
                if n == idx {
                    return Some(&src[start..end]);
                }
                start = e + 1;
                break;
            }
            if e >= src.len() {
                return if n == idx { Some(&src[start..]) } else { None };
            }
            p = e + 1;
        }
    }
    None
}

/// Titolo e corpo di una diapositiva: titolo = prima riga, corpo = le righe successive.
pub fn title_body(slide: &[u8]) -> (&[u8], &[u8]) {
    match slide.iter().position(|&b| b == b'\n') {
        Some(i) => (&slide[..i], &slide[i + 1..]),
        None => (slide, &[]),
    }
}

/// Legge le diapositive di un pptx e le scrive nel formato nativo (`---` tra una e l'altra).
/// `scratch` riceve ogni file XML delle diapositive.
/// Errore `Corrupt` se il file non contiene diapositive leggibili.
pub fn read_pptx(pptx: &[u8], scratch: &mut [u8], out: &mut [u8]) -> Result<usize, Error> {
    read_pptx_opt(pptx, scratch, out).ok_or(Error::Corrupt)
}

fn read_pptx_opt(pptx: &[u8], scratch: &mut [u8], out: &mut [u8]) -> Option<usize> {
    let mut o = 0;
    let mut k = 1;
    let mut name = [0u8; 32];
    while let Some(n) = slide_name(k, &mut name) {
        let Ok(len) = zip::extract(pptx, &name[..n], scratch) else { break };
        if k > 1 {
            for &b in b"\n---\n" {
                crate::formats::push(out, &mut o, b)?;
            }
        }
        let xml = &scratch[..len];
        let mut i = 0;
        let mut para = 0;
        let mut in_t = false;
        while i < xml.len() {
            if xml[i] != b'<' {
                let next = i + xml[i..].iter().position(|&b| b == b'<').unwrap_or(xml.len() - i);
                if in_t {
                    text(&xml[i..next], out, &mut o)?;
                }
                i = next;
                continue;
            }
            let (name, close, selfclose, next) = tag(xml, i)?;
            match name {
                b"a:p" if !close && !selfclose => {
                    if para > 0 {
                        crate::formats::push(out, &mut o, b'\n')?;
                    }
                    para += 1;
                }
                b"a:t" if !selfclose => in_t = !close,
                _ => {}
            }
            i = next;
        }
        k += 1;
    }
    if k == 1 {
        return None;
    }
    Some(o)
}

/// "ppt/slides/slideK.xml" in `buf`. Ritorna la lunghezza.
fn slide_name(k: usize, buf: &mut [u8; 32]) -> Option<usize> {
    if k > 999 {
        return None;
    }
    let head = b"ppt/slides/slide";
    buf[..head.len()].copy_from_slice(head);
    let mut o = head.len();
    let mut digits = [0u8; 4];
    let mut d = 0;
    let mut v = k;
    loop {
        digits[d] = b'0' + (v % 10) as u8;
        d += 1;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    while d > 0 {
        d -= 1;
        buf[o] = digits[d];
        o += 1;
    }
    for &b in b".xml" {
        buf[o] = b;
        o += 1;
    }
    Some(o)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diapositive_nativo() {
        let src = b"Titolo\nriga\n---\nSecondo\n---\nTerzo";
        assert_eq!(count(src), 3);
        assert_eq!(slide(src, 0), Some(&b"Titolo\nriga"[..]));
        assert_eq!(slide(src, 1), Some(&b"Secondo"[..]));
        assert_eq!(slide(src, 2), Some(&b"Terzo"[..]));
        assert_eq!(slide(src, 3), None);
    }

    #[test]
    fn titolo_e_corpo() {
        assert_eq!(title_body(b"Titolo\nuno\ndue"), (&b"Titolo"[..], &b"uno\ndue"[..]));
        assert_eq!(title_body(b"Solo titolo"), (&b"Solo titolo"[..], &b""[..]));
    }

    #[test]
    fn scrivi_pptx_e_rileggi() {
        let mut xml = [0u8; 16384];
        let mut z = [0u8; 16384];
        let n = write_pptx(b"Titolo & <x>\nriga\n---\nSecondo", &mut xml, &mut z).unwrap();
        let mut scratch = [0u8; 8192];
        let mut out = [0u8; 256];
        let k = read_pptx(&z[..n], &mut scratch, &mut out).unwrap();
        assert_eq!(&out[..k], "Titolo & <x>\nriga\n---\nSecondo".as_bytes());
    }

    #[test]
    fn pptx_di_pandoc() {
        let mut scratch = [0u8; 8192];
        let mut out = [0u8; 1024];
        let n = read_pptx(include_bytes!("../tests/fixtures/sample.pptx"), &mut scratch, &mut out).unwrap();
        assert_eq!(&out[..n], "Titolo\nriga uno\nriga due\n---\nSecondo\nTesto & fine".as_bytes());
    }
}

const NS: &[u8] = b"xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"";
const HEAD: &[u8] = b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
const GRP: &[u8] = b"<p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>";
const REL_NS: &[u8] = b"<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">";
const REL_LAYOUT: &[u8] = b"<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/>";
const THEME: &[u8] = b"<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"Haiku\"><a:themeElements><a:clrScheme name=\"Haiku\"><a:dk1><a:srgbClr val=\"102139\"/></a:dk1><a:lt1><a:srgbClr val=\"F7EFE7\"/></a:lt1><a:dk2><a:srgbClr val=\"102139\"/></a:dk2><a:lt2><a:srgbClr val=\"EFCE8C\"/></a:lt2><a:accent1><a:srgbClr val=\"DE7B63\"/></a:accent1><a:accent2><a:srgbClr val=\"DC3912\"/></a:accent2><a:accent3><a:srgbClr val=\"FF9900\"/></a:accent3><a:accent4><a:srgbClr val=\"109618\"/></a:accent4><a:accent5><a:srgbClr val=\"990099\"/></a:accent5><a:accent6><a:srgbClr val=\"0099C6\"/></a:accent6><a:hlink><a:srgbClr val=\"0000FF\"/></a:hlink><a:folHlink><a:srgbClr val=\"800080\"/></a:folHlink></a:clrScheme><a:fontScheme name=\"Haiku\"><a:majorFont><a:latin typeface=\"Source Serif 4\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:majorFont><a:minorFont><a:latin typeface=\"Atkinson Hyperlegible\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:minorFont></a:fontScheme><a:fmtScheme name=\"Haiku\"><a:fillStyleLst><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln w=\"6350\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln><a:ln w=\"12700\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln><a:ln w=\"19050\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln></a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>";

const CLR_MAP: &[u8] = b"<p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/>";
/// I due posti di un foglio delle note: la diapositiva in piccolo e il testo.
const NOTE_PH: [&[u8]; 2] = [
    b"<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Diapositiva\"/><p:cNvSpPr><a:spLocks noGrp=\"1\" noRot=\"1\" noChangeAspect=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"sldImg\"/></p:nvPr></p:nvSpPr>",
    b"<p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"Note\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"body\" idx=\"1\"/></p:nvPr></p:nvSpPr>",
];

pub const MAX_SLIDES: usize = 40;
/// Parti del file, al massimo: nove di base, tre delle note, quattro per diapositiva.
const PARTS: usize = 12 + MAX_SLIDES * 4;

struct W<'a> {
    buf: &'a mut [u8],
    o: usize,
}

/// Il colore della presentazione se nessuno ne sceglie un altro.
pub const SIGILLO: u32 = 0xDE7B63;

impl W<'_> {
    /// Come `s`, col colore della presentazione al posto del sigillo.
    fn tinta(&mut self, b: &[u8], c: u32) -> Option<()> {
        let i = b.windows(6).position(|w| w == b"DE7B63")?;
        self.s(&b[..i])?;
        self.s(&core::array::from_fn::<u8, 6, _>(|i| b"0123456789ABCDEF"[(c >> (20 - 4 * i) & 15) as usize]))?;
        self.s(&b[i + 6..])
    }
    fn s(&mut self, b: &[u8]) -> Option<()> {
        self.buf.get_mut(self.o..self.o + b.len())?.copy_from_slice(b);
        self.o += b.len();
        Some(())
    }
    fn num(&mut self, n: usize) -> Option<()> {
        let (mut d, mut i, mut v) = ([0u8; 20], 20, n);
        loop {
            i -= 1;
            d[i] = b'0' + (v % 10) as u8;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        self.s(&d[i..])
    }
    fn esc(&mut self, t: &[u8]) -> Option<()> {
        for &b in t {
            match b {
                b'&' => self.s(b"&amp;")?,
                b'<' => self.s(b"&lt;")?,
                b'>' => self.s(b"&gt;")?,
                _ => self.s(&[b])?,
            }
        }
        Some(())
    }
}

/// Scrive un pptx minimo 16:9 (tema Carta e luce, master, layout e fino a 40 diapositive: la
/// prima è la copertina col titolo al centro, le altre titolo e punti).
/// `src` è il testo nativo; `xml` è il buffer di lavoro, `out` riceve lo ZIP.
pub fn write_pptx(src: &[u8], xml: &mut [u8], out: &mut [u8]) -> Result<usize, Error> {
    if count(src) > MAX_SLIDES {
        return Err(Error::Full);
    }
    write_pptx_opt(count(src), |i| slide(src, i), |_| b"", SIGILLO, xml, out).ok_or(Error::BufferTooSmall)
}

/// Variante senza delimitatori testuali, per preservare le righe `---` nelle singole slide.
pub fn write_pptx_slides(slides: &[&[u8]], xml: &mut [u8], out: &mut [u8]) -> Result<usize, Error> {
    write_pptx_color(slides, SIGILLO, xml, out)
}

/// Come sopra col colore scelto (`0xRRGGBB`) per fili e pallini, che è anche il primo del tema.
pub fn write_pptx_color(slides: &[&[u8]], color: u32, xml: &mut [u8], out: &mut [u8]) -> Result<usize, Error> {
    write_pptx_notes(slides, &[], color, xml, out)
}

/// Come sopra con le note di chi presenta, una per diapositiva (vuota o assente: nessuna nota).
pub fn write_pptx_notes(slides: &[&[u8]], notes: &[&[u8]], color: u32, xml: &mut [u8], out: &mut [u8]) -> Result<usize, Error> {
    if slides.is_empty() || slides.len() > MAX_SLIDES {
        return Err(Error::Full);
    }
    write_pptx_opt(slides.len(), |i| slides.get(i).copied(), |i| notes.get(i).copied().unwrap_or(b""), color, xml, out).ok_or(Error::BufferTooSmall)
}

fn write_pptx_opt<'a>(
    n: usize,
    slide_at: impl Fn(usize) -> Option<&'a [u8]>,
    note_at: impl Fn(usize) -> &'a [u8],
    color: u32,
    xml: &mut [u8],
    out: &mut [u8],
) -> Option<usize> {
    let mut w = W { buf: xml, o: 0 };
    // Ogni parte nel buffer: il nome, poi il contenuto.
    let mut parts = [(0usize, 0usize, 0usize); PARTS];
    let mut np = 0;
    macro_rules! part {
        ($name:expr, $k:expr, $ext:expr, $body:expr) => {{
            let st = w.o;
            w.s($name)?;
            if $k > 0 {
                w.num($k)?;
            }
            w.s($ext)?;
            let name = w.o;
            $body?;
            parts[np] = (st, name, w.o);
            np += 1;
        }};
        ($name:expr, $body:expr) => { part!($name, 0, b"", $body) };
    }
    let noted = (0..n).any(|i| !note_at(i).is_empty());
    part!(b"[Content_Types].xml", {
        w.s(HEAD)?;
        w.s(b"<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/>")?;
        w.s(b"<Override PartName=\"/ppt/presentation.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml\"/><Override PartName=\"/ppt/slideMasters/slideMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml\"/><Override PartName=\"/ppt/slideLayouts/slideLayout1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml\"/><Override PartName=\"/ppt/theme/theme1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/>")?;
        for k in 1..=n {
            w.s(b"<Override PartName=\"/ppt/slides/slide")?;
            w.num(k)?;
            w.s(b".xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.slide+xml\"/>")?;
            if !note_at(k - 1).is_empty() {
                w.s(b"<Override PartName=\"/ppt/notesSlides/notesSlide")?;
                w.num(k)?;
                w.s(b".xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.notesSlide+xml\"/>")?;
            }
        }
        if noted {
            w.s(b"<Override PartName=\"/ppt/notesMasters/notesMaster1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.presentationml.notesMaster+xml\"/><Override PartName=\"/ppt/theme/theme2.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.theme+xml\"/>")?;
        }
        w.s(b"</Types>")
    });
    part!(b"_rels/.rels", {
        w.s(HEAD)?;
        w.s(REL_NS)?;
        w.s(b"<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"ppt/presentation.xml\"/></Relationships>")
    });
    part!(b"ppt/presentation.xml", {
        w.s(HEAD)?;
        w.s(b"<p:presentation ")?;
        w.s(NS)?;
        w.s(b"><p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rId1\"/></p:sldMasterIdLst>")?;
        if noted {
            w.s(b"<p:notesMasterIdLst><p:notesMasterId r:id=\"rId2\"/></p:notesMasterIdLst>")?;
        }
        w.s(b"<p:sldIdLst>")?;
        for k in 1..=n {
            w.s(b"<p:sldId id=\"")?;
            w.num(255 + k)?;
            w.s(b"\" r:id=\"rId")?;
            w.num(10 + k)?;
            w.s(b"\"/>")?;
        }
        w.s(b"</p:sldIdLst><p:sldSz cx=\"12192000\" cy=\"6858000\"/><p:notesSz cx=\"6858000\" cy=\"9144000\"/></p:presentation>")
    });
    part!(b"ppt/_rels/presentation.xml.rels", {
        w.s(HEAD)?;
        w.s(REL_NS)?;
        w.s(b"<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster\" Target=\"slideMasters/slideMaster1.xml\"/>")?;
        if noted {
            w.s(b"<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesMaster\" Target=\"notesMasters/notesMaster1.xml\"/>")?;
        }
        for k in 1..=n {
            w.s(b"<Relationship Id=\"rId")?;
            w.num(10 + k)?;
            w.s(b"\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide\" Target=\"slides/slide")?;
            w.num(k)?;
            w.s(b".xml\"/>")?;
        }
        w.s(b"</Relationships>")
    });
    part!(b"ppt/slideMasters/slideMaster1.xml", {
        w.s(HEAD)?;
        w.s(b"<p:sldMaster ")?;
        w.s(NS)?;
        w.s(b"><p:cSld><p:bg><p:bgPr><a:solidFill><a:srgbClr val=\"F7EFE7\"/></a:solidFill><a:effectLst/></p:bgPr></p:bg><p:spTree>")?;
        w.s(GRP)?;
        w.s(b"</p:spTree></p:cSld>")?;
        w.s(CLR_MAP)?;
        w.s(b"<p:sldLayoutIdLst><p:sldLayoutId id=\"2147483649\" r:id=\"rId1\"/></p:sldLayoutIdLst></p:sldMaster>")
    });
    part!(b"ppt/slideMasters/_rels/slideMaster1.xml.rels", {
        w.s(HEAD)?;
        w.s(REL_NS)?;
        w.s(b"<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme\" Target=\"../theme/theme1.xml\"/></Relationships>")
    });
    part!(b"ppt/slideLayouts/slideLayout1.xml", {
        w.s(HEAD)?;
        w.s(b"<p:sldLayout ")?;
        w.s(NS)?;
        w.s(b" type=\"blank\" preserve=\"1\"><p:cSld name=\"Vuoto\"><p:spTree>")?;
        w.s(GRP)?;
        w.s(b"</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>")
    });
    part!(b"ppt/slideLayouts/_rels/slideLayout1.xml.rels", {
        w.s(HEAD)?;
        w.s(REL_NS)?;
        w.s(b"<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster\" Target=\"../slideMasters/slideMaster1.xml\"/></Relationships>")
    });
    part!(b"ppt/theme/theme1.xml", { w.tinta(THEME, color) });
    for k in 1..=n {
        part!(b"ppt/slides/slide", k, b".xml", {
            w.s(HEAD)?;
            w.s(b"<p:sld ")?;
            w.s(NS)?;
            w.s(b"><p:cSld><p:spTree>")?;
            w.s(GRP)?;
            let text = slide_at(k - 1)?;
            let (title, body) = text.iter().position(|&b| b == b'\n').map_or((text, &text[..0]), |i| (&text[..i], &text[i + 1..]));
            // Copertina (la prima): titolo e sottotitolo al centro; le altre titolo, filo e punti.
            let c = k == 1;
            let pick = |a: &'static [u8], b: &'static [u8]| if c { a } else { b };
            w.s(b"<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Titolo\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm>")?;
            w.s(pick(b"<a:off x=\"609600\" y=\"1851660\"/><a:ext cx=\"10972800\" cy=\"1851660\"/>", b"<a:off x=\"609600\" y=\"411480\"/><a:ext cx=\"10972800\" cy=\"1234440\"/>"))?;
            w.s(b"</a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr wrap=\"square\" bIns=\"114300\" anchor=\"b\"/><a:lstStyle/><a:p>")?;
            w.s(pick(b"<a:pPr algn=\"ctr\"/>", b""))?;
            if title.is_empty() {
                w.s(b"<a:endParaRPr lang=\"it-IT\"/>")?;
            } else {
                w.s(pick(b"<a:r><a:rPr lang=\"it-IT\" sz=\"4800\">", b"<a:r><a:rPr lang=\"it-IT\" sz=\"4000\">"))?;
                w.s(b"<a:latin typeface=\"+mj-lt\"/></a:rPr><a:t xml:space=\"preserve\">")?;
                w.esc(title)?;
                w.s(b"</a:t></a:r>")?;
            }
            w.s(b"</a:p></p:txBody></p:sp><p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"Filo\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm>")?;
            w.s(pick(b"<a:off x=\"5486400\" y=\"3771900\"/>", b"<a:off x=\"609600\" y=\"1783080\"/>"))?;
            w.tinta(b"<a:ext cx=\"1219200\" cy=\"38100\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val=\"DE7B63\"/></a:solidFill><a:ln><a:noFill/></a:ln></p:spPr></p:sp>", color)?;
            if !body.is_empty() {
                w.s(b"<p:sp><p:nvSpPr><p:cNvPr id=\"4\" name=\"Testo\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm>")?;
                w.s(pick(b"<a:off x=\"609600\" y=\"3977640\"/><a:ext cx=\"10972800\" cy=\"2057400\"/>", b"<a:off x=\"609600\" y=\"1988820\"/><a:ext cx=\"10972800\" cy=\"4457700\"/>"))?;
                w.s(b"</a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr wrap=\"square\"><a:normAutofit/></a:bodyPr><a:lstStyle/>")?;
                for line in body.split(|&b| b == b'\n') {
                    w.s(b"<a:p>")?;
                    if c {
                        w.s(b"<a:pPr algn=\"ctr\"/>")
                    } else if line.is_empty() {
                        w.s(b"<a:pPr><a:buNone/></a:pPr>")
                    } else {
                        w.tinta(b"<a:pPr marL=\"342900\" indent=\"-342900\"><a:buClr><a:srgbClr val=\"DE7B63\"/></a:buClr><a:buChar char=\"&#8226;\"/></a:pPr>", color)
                    }?;
                    if line.is_empty() {
                        w.s(b"<a:endParaRPr lang=\"it-IT\"/>")?;
                    } else {
                        w.s(pick(b"<a:r><a:rPr lang=\"it-IT\" sz=\"2600\"/>", b"<a:r><a:rPr lang=\"it-IT\" sz=\"2400\"/>"))?;
                        w.s(b"<a:t xml:space=\"preserve\">")?;
                        w.esc(line)?;
                        w.s(b"</a:t></a:r>")?;
                    }
                    w.s(b"</a:p>")?;
                }
                w.s(b"</p:txBody></p:sp>")?;
            }
            w.s(b"</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>")
        });
        let note = note_at(k - 1);
        part!(b"ppt/slides/_rels/slide", k, b".xml.rels", {
            w.s(HEAD)?;
            w.s(REL_NS)?;
            w.s(REL_LAYOUT)?;
            if !note.is_empty() {
                w.s(b"<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesSlide\" Target=\"../notesSlides/notesSlide")?;
                w.num(k)?;
                w.s(b".xml\"/>")?;
            }
            w.s(b"</Relationships>")
        });
        if note.is_empty() {
            continue;
        }
        part!(b"ppt/notesSlides/notesSlide", k, b".xml", {
            w.s(HEAD)?;
            w.s(b"<p:notes ")?;
            w.s(NS)?;
            w.s(b"><p:cSld><p:spTree>")?;
            w.s(GRP)?;
            w.s(NOTE_PH[0])?;
            w.s(b"<p:spPr/></p:sp>")?;
            w.s(NOTE_PH[1])?;
            w.s(b"<p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/>")?;
            for line in note.split(|&b| b == b'\n') {
                w.s(b"<a:p>")?;
                if line.is_empty() {
                    w.s(b"<a:endParaRPr lang=\"it-IT\"/>")?;
                } else {
                    w.s(b"<a:r><a:rPr lang=\"it-IT\"/><a:t xml:space=\"preserve\">")?;
                    w.esc(line)?;
                    w.s(b"</a:t></a:r>")?;
                }
                w.s(b"</a:p>")?;
            }
            w.s(b"</p:txBody></p:sp></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>")
        });
        part!(b"ppt/notesSlides/_rels/notesSlide", k, b".xml.rels", {
            w.s(HEAD)?;
            w.s(REL_NS)?;
            w.s(b"<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesMaster\" Target=\"../notesMasters/notesMaster1.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide\" Target=\"../slides/slide")?;
            w.num(k)?;
            w.s(b".xml\"/></Relationships>")
        });
    }
    // Il foglio delle note, uno per tutte, solo se una nota c'è: PowerPoint non lo apre senza il suo tema.
    if noted {
        part!(b"ppt/notesMasters/notesMaster1.xml", {
            w.s(HEAD)?;
            w.s(b"<p:notesMaster ")?;
            w.s(NS)?;
            w.s(b"><p:cSld><p:spTree>")?;
            w.s(GRP)?;
            w.s(NOTE_PH[0])?;
            w.s(b"<p:spPr><a:xfrm><a:off x=\"685800\" y=\"1143000\"/><a:ext cx=\"5486400\" cy=\"3086100\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:sp>")?;
            w.s(NOTE_PH[1])?;
            w.s(b"<p:spPr><a:xfrm><a:off x=\"685800\" y=\"4400550\"/><a:ext cx=\"5486400\" cy=\"3600450\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:endParaRPr lang=\"it-IT\"/></a:p></p:txBody></p:sp></p:spTree></p:cSld>")?;
            w.s(CLR_MAP)?;
            w.s(b"</p:notesMaster>")
        });
        part!(b"ppt/notesMasters/_rels/notesMaster1.xml.rels", {
            w.s(HEAD)?;
            w.s(REL_NS)?;
            w.s(b"<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme\" Target=\"../theme/theme2.xml\"/></Relationships>")
        });
        part!(b"ppt/theme/theme2.xml", w.tinta(THEME, color));
    }
    let buf = w.buf;
    let mut ents: [(&[u8], &[u8]); PARTS] = [(b"", b""); PARTS];
    for (e, &(a, b, c)) in ents.iter_mut().zip(&parts[..np]) {
        *e = (&buf[a..b], &buf[b..c]);
    }
    zip::write(&ents[..np], out).ok()
}

/// Il primo colore del tema (`0xRRGGBB`): quello della presentazione.
pub fn pptx_color(pptx: &[u8], scratch: &mut [u8]) -> Option<u32> {
    let n = zip::extract(pptx, b"ppt/theme/theme1.xml", scratch).ok()?;
    let t = &scratch[..n];
    let t = &t[t.windows(12).position(|w| w == b"<a:accent1><")?..];
    let v = &t[t.windows(5).take(40).position(|w| w == b"val=\"")? + 5..];
    u32::from_str_radix(core::str::from_utf8(v.get(..6)?).ok()?, 16).ok()
}

/// Sezioni testuali nell'ordine stabilito da presentation.xml e dalle sue relazioni.
/// `ends[i]` è il limite escluso della diapositiva `i` in `out`; nessuna separazione
/// artificiale. Sono supportati riferimenti interni standard `slides/slideK.xml`.
/// Se manca anche una sola slide, o supera i buffer, non si restituisce un risultato parziale.
pub fn read_pptx_slides(
    pptx: &[u8], scratch: &mut [u8], out: &mut [u8], ends: &mut [usize],
) -> Result<usize, Error> {
    let (ids, total) = order(pptx, scratch, ends.len())?;
    let mut pos = 0;
    for (i, &id) in ids[..total].iter().enumerate() {
        let mut path = [0; 32];
        let size = slide_name(id, &mut path).ok_or(Error::Corrupt)?;
        let len = zip::extract(pptx, &path[..size], scratch)?;
        pos += read_slide_text(&scratch[..len], &mut out[pos..])?;
        ends[i] = pos;
    }
    Ok(total)
}

/// I numeri `K` dei file `ppt/slides/slideK.xml`, nell'ordine in cui le diapositive si vedono; torna quante.
pub fn slide_files(pptx: &[u8], scratch: &mut [u8], ids: &mut [usize]) -> Result<usize, Error> {
    let (v, n) = order(pptx, scratch, ids.len())?;
    ids[..n].copy_from_slice(&v[..n]);
    Ok(n)
}

/// Le note di chi presenta, nello stesso ordine e con gli stessi limiti di `read_pptx_slides`. Una nota che
/// manca o non si legge è vuota: il testo delle diapositive resta buono.
pub fn read_pptx_notes(
    pptx: &[u8], scratch: &mut [u8], out: &mut [u8], ends: &mut [usize],
) -> Result<usize, Error> {
    let (ids, total) = order(pptx, scratch, ends.len())?;
    let mut pos = 0;
    for (i, &id) in ids[..total].iter().enumerate() {
        pos += note(pptx, id, scratch, &mut out[pos..]).unwrap_or(0);
        ends[i] = pos;
    }
    Ok(total)
}

fn note(pptx: &[u8], id: usize, scratch: &mut [u8], out: &mut [u8]) -> Option<usize> {
    let mut w = W { buf: &mut [0; 48], o: 0 };
    w.s(b"ppt/slides/_rels/slide")?;
    w.num(id)?;
    w.s(b".xml.rels")?;
    let n = zip::extract(pptx, &w.buf[..w.o], scratch).ok()?;
    let (mut path, mut len) = ([0u8; 64], 0);
    for_tags(&scratch[..n], |name, close, raw| {
        let is = name == b"Relationship" && !close && attr(raw, b"Type").is_some_and(|t| t.ends_with(b"/notesSlide"));
        if let Some(t) = attr(raw, b"Target").filter(|_| is && len == 0) {
            let t = t.strip_prefix(b"../").or(t.strip_prefix(b"/ppt/")).ok_or(Error::Corrupt)?;
            path.get_mut(4..4 + t.len()).ok_or(Error::Full)?.copy_from_slice(t);
            path[..4].copy_from_slice(b"ppt/");
            len = 4 + t.len();
        }
        Ok(())
    }).ok()?;
    let n = zip::extract(pptx, path.get(..len).filter(|p| !p.is_empty())?, scratch).ok()?;
    let xml = &scratch[..n];
    // Solo il posto del testo: gli altri sono la diapositiva in piccolo, la data e il numero.
    let mut at = xml.windows(6).enumerate().filter(|(_, w)| w == b"<p:sp>").map(|(i, _)| i);
    let sp = at.find_map(|i| {
        let e = i + xml[i..].windows(7).position(|w| w == b"</p:sp>")?;
        let mut body = false;
        for_tags(&xml[i..e], |name, _, raw| {
            body |= name == b"p:ph" && attr(raw, b"type") == Some(b"body");
            Ok(())
        }).ok()?;
        body.then_some(&xml[i..e])
    })?;
    read_text(sp, out).ok()
}

/// I numeri dei file delle diapositive, nell'ordine di presentation.xml.
fn order(pptx: &[u8], scratch: &mut [u8], max: usize) -> Result<([usize; MAX_SLIDES], usize), Error> {
    let m = zip::extract(pptx, b"ppt/presentation.xml", scratch)?;
    let (pres, remaining) = scratch.split_at_mut(m);
    let rel_len = zip::extract(pptx, b"ppt/_rels/presentation.xml.rels", remaining)?;
    let rels = &remaining[..rel_len];
    let mut ids = [0usize; MAX_SLIDES];
    let mut total = 0;
    for_tags(pres, |name, close, raw| {
        if name != b"p:sldId" || close {
            return Ok(());
        }
        let slot = ids.get_mut(total).filter(|_| total < max).ok_or(Error::Full)?;
        let rid = attr(raw, b"r:id").ok_or(Error::Corrupt)?;
        *slot = slide_number(rels, rid)?;
        total += 1;
        Ok(())
    })?;
    if total == 0 { Err(Error::Corrupt) } else { Ok((ids, total)) }
}

fn slide_number(rels: &[u8], id: &[u8]) -> Result<usize, Error> {
    let mut result = None;
    for_tags(rels, |name, close, raw| {
        if name != b"Relationship" || close || attr(raw, b"Id") != Some(id) {
            return Ok(());
        }
        if result.is_some() {
            return Err(Error::Corrupt);
        }
        if attr(raw, b"TargetMode") == Some(b"External") {
            return Err(Error::Corrupt);
        }
        let path = attr(raw, b"Target").ok_or(Error::Corrupt)?;
        let suffix = path.strip_prefix(b"slides/slide")
            .or_else(|| path.strip_prefix(b"/ppt/slides/slide"))
            .and_then(|p| p.strip_suffix(b".xml")).ok_or(Error::Corrupt)?;
        if suffix.is_empty() || suffix.len() > 3 || !suffix.iter().all(u8::is_ascii_digit) {
            return Err(Error::Corrupt);
        }
        let n = suffix.iter().fold(0, |acc, &b| acc * 10 + usize::from(b - b'0'));
        if n == 0 {
            return Err(Error::Corrupt);
        }
        result = Some(n);
        Ok(())
    })?;
    result.ok_or(Error::Corrupt)
}

fn for_tags(
    xml: &[u8], mut f: impl FnMut(&[u8], bool, &[u8]) -> Result<(), Error>,
) -> Result<(), Error> {
    let mut i = 0;
    while let Some(p) = xml[i..].iter().position(|&b| b == b'<') {
        i += p;
        let (name, close, _, next) = tag(xml, i).ok_or(Error::Corrupt)?;
        f(name, close, &xml[i + 1..next - 1])?;
        i = next;
    }
    Ok(())
}

fn attr<'a>(tag: &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
    let i = tag.iter().position(u8::is_ascii_whitespace)?;
    let mut src = &tag[i..];
    let trim = |s: &'a [u8]| &s[s.iter().take_while(|b| b.is_ascii_whitespace()).count()..];
    loop {
        src = trim(src);
        let n = src.iter().position(|b| b.is_ascii_whitespace() || *b == b'=')?;
        let key = &src[..n];
        if key.is_empty() { return None; }
        src = trim(trim(&src[n..]).strip_prefix(b"=")?);
        let q = *src.first()?;
        if q != b'"' && q != b'\'' { return None; }
        let end = src[1..].iter().position(|&b| b == q)? + 1;
        if key == name { return Some(&src[1..end]); }
        src = &src[end + 1..];
    }
}

fn read_slide_text(xml: &[u8], out: &mut [u8]) -> Result<usize, Error> {
    let (mut open, mut closed) = (false, false);
    for_tags(xml, |name, close, raw| {
        if name == b"p:sld" {
            open |= !close;
            closed |= close || raw.ends_with(b"/");
        }
        Ok(())
    })?;
    if open && closed { read_text(xml, out) } else { Err(Error::Corrupt) }
}

/// Il testo dei paragrafi, uno per riga.
fn read_text(xml: &[u8], out: &mut [u8]) -> Result<usize, Error> {
    let (mut o, mut i, mut para, mut in_t) = (0, 0, 0, false);
    while i < xml.len() {
        if xml[i] != b'<' {
            let next = i + xml[i..].iter().position(|&b| b == b'<').unwrap_or(xml.len() - i);
            if in_t {
                text(&xml[i..next], out, &mut o).ok_or(Error::BufferTooSmall)?;
            }
            i = next;
            continue;
        }
        let (name, close, selfclose, next) = tag(xml, i).ok_or(Error::Corrupt)?;
        match name {
            b"a:p" if !close => {
                if para > 0 {
                    crate::formats::push(out, &mut o, b'\n').ok_or(Error::BufferTooSmall)?;
                }
                para += 1;
            }
            b"a:br" if !close => {
                crate::formats::push(out, &mut o, b'\n').ok_or(Error::BufferTooSmall)?;
            }
            b"a:t" if !selfclose => in_t = !close,
            _ => {}
        }
        i = next;
    }
    if in_t { Err(Error::Corrupt) } else { Ok(o) }
}

#[cfg(test)]
mod section_tests {
    use super::*;

    #[test]
    fn follows_relationship_order_and_rejects_missing_slide() {
        let pres = br#"<p:presentation><p:sldIdLst><p:sldId id="7" r:id="second"/><p:sldId r:id='first' id="8"/></p:sldIdLst></p:presentation>"#;
        let rel = br#"<Relationships><Relationship Id="first" Target="slides/slide1.xml"/><Relationship Target="/ppt/slides/slide2.xml" Id="second"/></Relationships>"#;
        let a = b"<p:sld><a:p><a:t>one</a:t></a:p></p:sld>";
        let b = b"<p:sld><a:p><a:t>two</a:t></a:p></p:sld>";
        let entries: [(&[u8], &[u8]); 4] = [
            (b"ppt/presentation.xml", pres),
            (b"ppt/_rels/presentation.xml.rels", rel),
            (b"ppt/slides/slide2.xml", b),
            (b"ppt/slides/slide1.xml", a),
        ];
        let mut file = [0; 4096];
        let mut work = [0; 4096];
        let mut out = [0; 128];
        let mut ends = [0; 8];
        let n = zip::write(&entries, &mut file).unwrap();
        assert_eq!(read_pptx_slides(&file[..n], &mut work, &mut out, &mut ends), Ok(2));
        assert_eq!(&ends[..2], &[3, 6]);
        assert_eq!(&out[..6], b"twoone");
        let truncated = zip::write(&entries[..3], &mut file).unwrap();
        assert_eq!(read_pptx_slides(&file[..truncated], &mut work, &mut out, &mut ends), Err(Error::Corrupt));
    }

    #[test]
    fn quaranta_diapositive_con_copertina_e_punti() {
        let texts: Vec<String> = (1..=MAX_SLIDES).map(|k| format!("Titolo {k}\nPunto {k}\n\nAltro & <{k}>")).collect();
        let refs: Vec<&[u8]> = texts.iter().map(|t| t.as_bytes()).collect();
        let (mut xml, mut z) = (vec![0u8; 256 * 1024], vec![0u8; 256 * 1024]);
        let n = write_pptx_slides(&refs, &mut xml, &mut z).unwrap();
        let (mut scratch, mut out, mut ends) = (vec![0u8; 64 * 1024], vec![0u8; 64 * 1024], [0usize; MAX_SLIDES]);
        assert_eq!(read_pptx_slides(&z[..n], &mut scratch, &mut out, &mut ends), Ok(MAX_SLIDES));
        assert_eq!(&out[ends[8]..ends[9]], texts[9].as_bytes());
        assert_eq!(&out[ends[38]..ends[39]], texts[39].as_bytes());
        // Il colore scelto torna, quello di sempre se nessuno sceglie.
        assert_eq!(pptx_color(&z[..n], &mut scratch), Some(SIGILLO));
        let n = write_pptx_color(&refs, 0x208F5A, &mut xml, &mut z).unwrap();
        assert_eq!(pptx_color(&z[..n], &mut scratch), Some(0x208F5A));
        assert!(write_pptx_slides(&[&b"x"[..]; MAX_SLIDES + 1], &mut xml, &mut z).is_err());
        // La prima è la copertina al centro, le altre hanno i punti; senza testo niente riquadro.
        let has = |h: &[u8], n: &[u8]| h.windows(n.len()).any(|w| w == n);
        let m = zip::extract(&z[..n], b"ppt/slides/slide1.xml", &mut scratch).unwrap();
        assert!(has(&scratch[..m], b"algn=\"ctr\"") && !has(&scratch[..m], b"buChar"));
        let m = zip::extract(&z[..n], b"ppt/slides/slide12.xml", &mut scratch).unwrap();
        assert!(has(&scratch[..m], b"buChar") && has(&scratch[..m], b"<a:buNone/>"));
        let n = write_pptx_slides(&[&b"Solo"[..], b"\nSenza titolo"], &mut xml, &mut z).unwrap();
        assert_eq!(read_pptx_slides(&z[..n], &mut scratch, &mut out, &mut ends), Ok(2));
        assert_eq!(&out[..ends[1]], b"Solo\nSenza titolo");
        assert_eq!(ends[0], 4);
    }

    #[test]
    fn le_note_di_chi_presenta_vanno_e_tornano() {
        let (mut xml, mut z) = (vec![0u8; 256 * 1024], vec![0u8; 256 * 1024]);
        let (mut scratch, mut out, mut ends) = (vec![0u8; 64 * 1024], vec![0u8; 64 * 1024], [0usize; MAX_SLIDES]);
        let slides = [&b"Uno"[..], b"Due\nPunto", b"Tre"];
        let n = write_pptx_notes(&slides, &[b"", "Dire <tutto> & bene\n\npoi più piano".as_bytes()], SIGILLO, &mut xml, &mut z).unwrap();
        assert_eq!(read_pptx_notes(&z[..n], &mut scratch, &mut out, &mut ends), Ok(3));
        assert_eq!((ends[0], &out[..ends[1]], ends[2]), (0, "Dire <tutto> & bene\n\npoi più piano".as_bytes(), ends[1]));
        assert_eq!(read_pptx_slides(&z[..n], &mut scratch, &mut out, &mut ends), Ok(3));
        assert_eq!(&out[..ends[2]], b"UnoDue\nPuntoTre");
        // Senza note il file resta com'era: niente foglio delle note.
        let m = write_pptx_notes(&slides, &[b"", b""], SIGILLO, &mut xml, &mut z).unwrap();
        let a = z[..m].to_vec();
        let k = write_pptx_slides(&slides, &mut xml, &mut z).unwrap();
        assert_eq!(a, z[..k]);
        assert!(zip::extract(&a, b"ppt/notesMasters/notesMaster1.xml", &mut scratch).is_err());
        // Quaranta diapositive, tutte con la loro nota.
        let refs = [&b"Titolo\nTesto"[..]; MAX_SLIDES];
        let n = write_pptx_notes(&refs, &[&b"Nota"[..]; MAX_SLIDES], SIGILLO, &mut xml, &mut z).unwrap();
        assert_eq!(read_pptx_notes(&z[..n], &mut scratch, &mut out, &mut ends), Ok(MAX_SLIDES));
        assert_eq!(ends[39], 160);
        if let Ok(f) = std::env::var("PPTX_NOTE") {
            std::fs::write(f, &z[..n]).unwrap();
        }
    }

    #[test]
    fn reads_standard_pandoc_deck() {
        let mut scratch = [0u8; 16384];
        let mut out = [0u8; 1024];
        let mut ends = [0; MAX_SLIDES];
        let data = include_bytes!("../tests/fixtures/sample.pptx");
        assert_eq!(read_pptx_slides(data, &mut scratch, &mut out, &mut ends), Ok(2));
        assert_eq!(&out[..ends[0]], b"Titolo\nriga uno\nriga due");
        assert_eq!(&out[ends[0]..ends[1]], b"Secondo\nTesto & fine");
    }
}
