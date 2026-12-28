//! Presentazioni: formato nativo di testo (diapositive separate da una riga `---`).
//! Lettura PPTX testuale; scrittura di presentazioni minime con tema, master e layout.
//! La via a sezioni conserva ordine e separatori letterali, non oggetti o formattazione.
//! Solo `core`, nessuna allocazione.

use crate::rich::{RUN_B, RUN_I, RUN_U};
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
/// Immagini in tutta la presentazione.
pub const MAX_IMAGES: usize = 40;
/// Parti del file, al massimo: nove di base, tre delle note, quattro per diapositiva, le immagini.
const PARTS: usize = 12 + MAX_SLIDES * 4 + MAX_IMAGES;

/// Le forme degli oggetti sulla diapositiva.
pub const TESTO: u8 = 0;
pub const RETT: u8 = 1;
pub const TONDO: u8 = 2;
pub const ELLISSE: u8 = 3;
pub const LINEA: u8 = 4;
pub const FRECCIA: u8 = 5;
pub const IMMAGINE: u8 = 6;
/// Un grafico vero (colonne, barre, linee, torta: in `colore`); il testo è il titolo, poi «etichetta numero».
pub const GRAFICO: u8 = 7;

/// Una tabella: nel testo le righe, e in ogni riga le celle separate da tabulazioni; `colore` è la prima riga.
pub const TABELLA: u8 = 8;

/// Lo stile di un campo: un segno per byte del testo (`rich::RUN_B`, `RUN_I`, `RUN_U`; vuoto = nessuno),
/// di quanti passi è più grande (`SCALA`) e l'allineamento (0 = il suo, 1 sinistra, 2 centro, 3 destra).
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Stile<'a> {
    pub segni: &'a [u8],
    pub grande: i8,
    pub allinea: u8,
    /// La famiglia scelta per il campo (vuoto: quella del tema), com'è scritta nell'XML.
    pub carattere: &'a str,
}

/// Le grandezze del testo, in centesimi di quella del campo: `grande` va da -3 a 5.
pub const SCALA: [i32; 9] = [70, 80, 90, 100, 115, 130, 150, 175, 200];
const ALGN: [&[u8]; 4] = [b"", b" algn=\"l\"", b" algn=\"ctr\"", b" algn=\"r\""];

/// Una riga dei dati di un grafico: etichetta e numero (con virgola o punto), com'è scritto.
pub fn voce(riga: &str) -> Option<(&str, &str, f64)> {
    let riga = riga.trim();
    let da = riga.rfind(char::is_whitespace).map_or(0, |i| i + 1);
    let n = &riga[da..];
    let mut b = [0u8; 24];
    let b = b.get_mut(..n.len()).filter(|b| !b.is_empty())?;
    b.copy_from_slice(n.as_bytes());
    b.iter_mut().filter(|c| **c == b',').for_each(|c| *c = b'.');
    let v: f64 = core::str::from_utf8(b).ok()?.parse().ok().filter(|v: &f64| v.is_finite())?;
    Some((riga[..da].trim_end(), n, v))
}
const PRST: [&[u8]; 6] = [b"rect", b"rect", b"roundRect", b"ellipse", b"line", b"line"];
/// Come si arriva sulla diapositiva: niente, dissolvenza, spinta, tendina.
pub const PASSAGGI: [&[u8]; 4] = [b"", b"<p:fade/>", b"<p:push dir=\"l\"/>", b"<p:wipe dir=\"r\"/>"];
/// Un punto della diapositiva di 960×540 in EMU.
const EMU: i64 = 12700;

/// Un oggetto in più sulla diapositiva, nelle misure 960×540. Una linea va da (x, y) a (x + w, y + h).
#[derive(Clone, Copy)]
pub struct Oggetto<'a> {
    pub forma: u8,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// `0xRRGGBB` del riempimento o della linea.
    pub colore: u32,
    pub testo: &'a [u8],
    /// I byte dell'immagine (JPEG o PNG).
    pub media: &'a [u8],
    pub stile: Stile<'a>,
}

fn png(b: &[u8]) -> bool {
    b.starts_with(&[0x89, b'P', b'N', b'G'])
}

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
    fn emu(&mut self, v: i32) -> Option<()> {
        if v < 0 {
            self.s(b"-")?;
        }
        self.num((v.unsigned_abs() as i64 * EMU) as usize)
    }
    fn hex(&mut self, c: u32) -> Option<()> {
        self.s(&core::array::from_fn::<u8, 6, _>(|i| b"0123456789ABCDEF"[(c >> (20 - 4 * i) & 15) as usize]))
    }
    /// L'oggetto `k` della diapositiva; `rid` è la relazione della sua immagine.
    fn oggetto(&mut self, o: &Oggetto, k: usize, rid: usize) -> Option<()> {
        if o.forma == GRAFICO {
            self.s(b"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"")?;
            self.num(10 + k)?;
            self.s(b"\" name=\"Oggetto ")?;
            self.num(1 + k)?;
            self.s(b"\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"")?;
            self.emu(o.x)?;
            self.s(b"\" y=\"")?;
            self.emu(o.y)?;
            self.s(b"\"/><a:ext cx=\"")?;
            self.emu(o.w.abs())?;
            self.s(b"\" cy=\"")?;
            self.emu(o.h.abs())?;
            self.s(b"\"/></p:xfrm><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><c:chart xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" r:id=\"rId")?;
            self.num(rid)?;
            return self.s(b"\"/></a:graphicData></a:graphic></p:graphicFrame>");
        }
        if o.forma == TABELLA {
            return self.tabella(o, k);
        }
        let pic = o.forma == IMMAGINE;
        self.s(if pic { b"<p:pic><p:nvPicPr><p:cNvPr id=\"" } else { b"<p:sp><p:nvSpPr><p:cNvPr id=\"" })?;
        self.num(10 + k)?;
        self.s(b"\" name=\"Oggetto ")?;
        self.num(1 + k)?;
        self.s(if pic { b"\"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed=\"rId" } else { b"\"/><p:cNvSpPr" })?;
        if pic {
            self.num(rid)?;
            self.s(b"\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill>")?;
        } else {
            self.s(if o.forma == TESTO { b" txBox=\"1\"/><p:nvPr/></p:nvSpPr>" } else { b"/><p:nvPr/></p:nvSpPr>" })?;
        }
        self.s(b"<p:spPr><a:xfrm")?;
        if o.w < 0 {
            self.s(b" flipH=\"1\"")?;
        }
        if o.h < 0 {
            self.s(b" flipV=\"1\"")?;
        }
        self.s(b"><a:off x=\"")?;
        self.emu(o.x.min(o.x + o.w))?;
        self.s(b"\" y=\"")?;
        self.emu(o.y.min(o.y + o.h))?;
        self.s(b"\"/><a:ext cx=\"")?;
        self.emu(o.w.abs())?;
        self.s(b"\" cy=\"")?;
        self.emu(o.h.abs())?;
        self.s(b"\"/></a:xfrm><a:prstGeom prst=\"")?;
        self.s(PRST.get(o.forma as usize).copied().unwrap_or(b"rect"))?;
        self.s(b"\"><a:avLst/></a:prstGeom>")?;
        match o.forma {
            RETT | TONDO | ELLISSE => {
                self.s(b"<a:solidFill><a:srgbClr val=\"")?;
                self.hex(o.colore)?;
                self.s(b"\"/></a:solidFill>")?;
            }
            LINEA | FRECCIA => {
                self.s(b"<a:ln w=\"50800\"><a:solidFill><a:srgbClr val=\"")?;
                self.hex(o.colore)?;
                self.s(b"\"/></a:solidFill>")?;
                if o.forma == FRECCIA {
                    self.s(b"<a:tailEnd type=\"triangle\"/>")?;
                }
                self.s(b"</a:ln>")?;
            }
            _ => {}
        }
        if pic {
            return self.s(b"</p:spPr></p:pic>");
        }
        self.s(b"</p:spPr>")?;
        if !o.testo.is_empty() {
            let pieno = o.forma != TESTO;
            self.s(if pieno { b"<p:txBody><a:bodyPr wrap=\"square\" anchor=\"ctr\"/><a:lstStyle/>" } else { b"<p:txBody><a:bodyPr wrap=\"square\"/><a:lstStyle/>" })?;
            // Sul fondo scuro le parole chiare.
            let c = o.colore;
            let scuro = pieno && (c >> 16 & 255) * 3 + (c >> 8 & 255) * 6 + (c & 255) < 1400;
            let mut da = 0;
            for line in o.testo.split(|&b| b == b'\n') {
                self.s(b"<a:p><a:pPr")?;
                self.s(if o.stile.allinea == 0 { if pieno { b" algn=\"ctr\"" } else { b"" } } else { ALGN[o.stile.allinea.min(3) as usize] })?;
                self.s(b"/>")?;
                if line.is_empty() {
                    self.s(b"<a:endParaRPr lang=\"it-IT\"/>")?;
                } else {
                    let inchiostro: &[u8] = if scuro { b"<a:solidFill><a:srgbClr val=\"F7EFE7\"/></a:solidFill>" } else { b"<a:solidFill><a:srgbClr val=\"102139\"/></a:solidFill>" };
                    self.parole(line, da, o.stile, 2400, inchiostro)?;
                }
                self.s(b"</a:p>")?;
                da += line.len() + 1;
            }
            self.s(b"</p:txBody>")?;
        }
        self.s(b"</p:sp>")
    }
    /// Le parole di un paragrafo, che comincia al byte `da` del suo campo: un pezzo per ogni segno diverso.
    fn parole(&mut self, riga: &[u8], da: usize, st: Stile, base: i32, dentro: &[u8]) -> Option<()> {
        let segno = |i: usize| st.segni.get(da + i).copied().unwrap_or(0) & (RUN_B | RUN_I | RUN_U);
        let sz = base * SCALA[(st.grande.clamp(-3, 5) + 3) as usize] / 100;
        let mut a = 0;
        while a < riga.len() {
            let m = segno(a);
            let b = (a + 1..riga.len()).find(|&i| segno(i) != m && riga[i] & 0xC0 != 0x80).unwrap_or(riga.len());
            self.s(b"<a:r><a:rPr lang=\"it-IT\" sz=\"")?;
            self.num(sz as usize)?;
            self.s(b"\"")?;
            self.s(if m & RUN_B != 0 { b" b=\"1\"" } else { b"" })?;
            self.s(if m & RUN_I != 0 { b" i=\"1\"" } else { b"" })?;
            self.s(if m & RUN_U != 0 { b" u=\"sng\"" } else { b"" })?;
            self.s(b">")?;
            if st.carattere.is_empty() {
                self.s(dentro)?;
            } else {
                self.s(b"<a:latin typeface=\"")?;
                self.esc(st.carattere.as_bytes())?;
                self.s(b"\"/>")?;
            }
            self.s(b"</a:rPr><a:t xml:space=\"preserve\">")?;
            self.esc(&riga[a..b])?;
            self.s(b"</a:t></a:r>")?;
            a = b;
        }
        Some(())
    }

    /// Una tabella vera: colonne e righe uguali, la prima col colore.
    fn tabella(&mut self, o: &Oggetto, k: usize) -> Option<()> {
        let righe = || o.testo.split(|&b| b == b'\n');
        let colonne = righe().map(|r| r.split(|&b| b == b'\t').count()).max().unwrap_or(1);
        self.s(b"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"")?;
        self.num(10 + k)?;
        self.s(b"\" name=\"Oggetto ")?;
        self.num(1 + k)?;
        self.s(b"\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"")?;
        self.emu(o.x)?;
        self.s(b"\" y=\"")?;
        self.emu(o.y)?;
        self.s(b"\"/><a:ext cx=\"")?;
        self.emu(o.w.abs())?;
        self.s(b"\" cy=\"")?;
        self.emu(o.h.abs())?;
        self.s(b"\"/></p:xfrm><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblPr firstRow=\"1\"/><a:tblGrid>")?;
        for _ in 0..colonne {
            self.s(b"<a:gridCol w=\"")?;
            self.emu(o.w.abs() / colonne as i32)?;
            self.s(b"\"/>")?;
        }
        self.s(b"</a:tblGrid>")?;
        let c = o.colore;
        let scuro = (c >> 16 & 255) * 3 + (c >> 8 & 255) * 6 + (c & 255) < 1400;
        let alta = o.h.abs() / righe().count() as i32;
        let mut da = 0;
        for (i, riga) in righe().enumerate() {
            self.s(b"<a:tr h=\"")?;
            self.emu(alta)?;
            self.s(b"\">")?;
            let mut celle = riga.split(|&b| b == b'\t');
            for _ in 0..colonne {
                let cella = celle.next();
                self.s(b"<a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:pPr")?;
                self.s(ALGN[o.stile.allinea.min(3) as usize])?;
                self.s(b"/>")?;
                match cella.filter(|c| !c.is_empty()) {
                    Some(t) => {
                        let inchiostro: &[u8] = if i == 0 && scuro { b"<a:solidFill><a:srgbClr val=\"F7EFE7\"/></a:solidFill>" } else { b"<a:solidFill><a:srgbClr val=\"102139\"/></a:solidFill>" };
                        self.parole(t, da, o.stile, 2000, inchiostro)?;
                    }
                    None => self.s(b"<a:endParaRPr lang=\"it-IT\"/>")?,
                }
                self.s(b"</a:p></a:txBody><a:tcPr>")?;
                for l in [&b"lnL"[..], b"lnR", b"lnT", b"lnB"] {
                    self.s(b"<a:")?;
                    self.s(l)?;
                    self.s(b" w=\"12700\"><a:solidFill><a:srgbClr val=\"C9C3BC\"/></a:solidFill></a:")?;
                    self.s(l)?;
                    self.s(b">")?;
                }
                self.s(b"<a:solidFill><a:srgbClr val=\"")?;
                if i == 0 {
                    self.hex(o.colore)?;
                } else {
                    self.s(b"FFFFFF")?;
                }
                self.s(b"\"/></a:solidFill></a:tcPr></a:tc>")?;
                da += cella.map_or(0, |c| c.len() + 1);
            }
            self.s(b"</a:tr>")?;
        }
        self.s(b"</a:tbl></a:graphicData></a:graphic></p:graphicFrame>")
    }

    /// La parte `chart`: i numeri stanno scritti dentro, senza un foglio di calcolo a parte.
    fn grafico(&mut self, o: &Oggetto) -> Option<()> {
        let testo = core::str::from_utf8(o.testo).unwrap_or("");
        let righe = || testo.lines().filter_map(voce);
        let n = righe().count();
        self.s(HEAD)?;
        self.s(b"<c:chartSpace xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><c:chart>")?;
        match testo.lines().next().filter(|l| voce(l).is_none() && !l.is_empty()) {
            Some(t) => {
                self.s(b"<c:title><c:tx><c:rich><a:bodyPr/><a:p><a:r><a:t>")?;
                self.esc(t.as_bytes())?;
                self.s(b"</a:t></a:r></a:p></c:rich></c:tx><c:overlay val=\"0\"/></c:title>")?;
            }
            None => self.s(b"<c:autoTitleDeleted val=\"1\"/>")?,
        }
        let tipo = o.colore.min(3);
        self.s(b"<c:plotArea><c:layout/>")?;
        self.s(match tipo {
            0 => b"<c:barChart><c:barDir val=\"col\"/><c:grouping val=\"clustered\"/>",
            1 => b"<c:barChart><c:barDir val=\"bar\"/><c:grouping val=\"clustered\"/>",
            2 => b"<c:lineChart><c:grouping val=\"standard\"/>",
            _ => b"<c:pieChart><c:varyColors val=\"1\"/>",
        })?;
        self.s(b"<c:ser><c:idx val=\"0\"/><c:order val=\"0\"/>")?;
        // Lo stesso blu che si vede in Scena (la torta prende i colori del tema di chi apre).
        self.s(match tipo {
            0 | 1 => b"<c:spPr><a:solidFill><a:srgbClr val=\"2A5BD7\"/></a:solidFill></c:spPr>",
            2 => b"<c:spPr><a:ln w=\"28575\"><a:solidFill><a:srgbClr val=\"2A5BD7\"/></a:solidFill></a:ln></c:spPr>",
            _ => b"",
        })?;
        for (apre, chiude, numeri) in [(&b"<c:cat><c:strLit>"[..], &b"</c:strLit></c:cat>"[..], false), (b"<c:val><c:numLit>", b"</c:numLit></c:val>", true)] {
            self.s(apre)?;
            self.s(b"<c:ptCount val=\"")?;
            self.num(n)?;
            self.s(b"\"/>")?;
            for (i, (nome, numero, _)) in righe().enumerate() {
                self.s(b"<c:pt idx=\"")?;
                self.num(i)?;
                self.s(b"\"><c:v>")?;
                if numeri {
                    for &c in numero.as_bytes() {
                        self.s(&[if c == b',' { b'.' } else { c }])?;
                    }
                } else {
                    self.esc(nome.as_bytes())?;
                }
                self.s(b"</c:v></c:pt>")?;
            }
            self.s(chiude)?;
        }
        self.s(b"</c:ser>")?;
        if tipo == 3 {
            self.s(b"</c:pieChart>")?;
        } else {
            self.s(if tipo == 2 { b"<c:marker val=\"1\"/>" } else { b"" })?;
            self.s(b"<c:axId val=\"1\"/><c:axId val=\"2\"/>")?;
            self.s(if tipo == 2 { b"</c:lineChart>" } else { b"</c:barChart>" })?;
            self.s(b"<c:catAx><c:axId val=\"1\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"b\"/><c:crossAx val=\"2\"/></c:catAx><c:valAx><c:axId val=\"2\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"l\"/><c:majorGridlines/><c:crossAx val=\"1\"/></c:valAx>")?;
        }
        self.s(b"</c:plotArea><c:plotVisOnly val=\"1\"/></c:chart></c:chartSpace>")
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
    write_pptx_opt(count(src), |i| slide(src, i), |_| b"", &[], &[], &[], SIGILLO, xml, out).ok_or(Error::BufferTooSmall)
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
    write_pptx_objects(slides, notes, &[], &[], &[], color, xml, out)
}

/// Come sopra con gli oggetti di ogni diapositiva (immagini, forme, caselle). `xml` non deve contenere le
/// immagini: vanno dritte in `out`. `trans` è il passaggio di ognuna (`PASSAGGI`).
pub fn write_pptx_objects(slides: &[&[u8]], notes: &[&[u8]], objs: &[&[Oggetto]], stili: &[[Stile; 2]], trans: &[u8], color: u32, xml: &mut [u8], out: &mut [u8]) -> Result<usize, Error> {
    let images = objs.iter().flat_map(|o| o.iter()).filter(|o| matches!(o.forma, IMMAGINE | GRAFICO)).count();
    if slides.is_empty() || slides.len() > MAX_SLIDES || images > MAX_IMAGES {
        return Err(Error::Full);
    }
    write_pptx_opt(slides.len(), |i| slides.get(i).copied(), |i| notes.get(i).copied().unwrap_or(b""), objs, stili, trans, color, xml, out).ok_or(Error::BufferTooSmall)
}

fn write_pptx_opt<'a>(
    n: usize,
    slide_at: impl Fn(usize) -> Option<&'a [u8]>,
    note_at: impl Fn(usize) -> &'a [u8],
    objs: &[&[Oggetto]],
    stili: &[[Stile; 2]],
    trans: &[u8],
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
    let objs_at = |i: usize| objs.get(i).copied().unwrap_or(&[]);
    // Le immagini: il nome nel buffer, i byte dove stanno già.
    let mut media: [(usize, usize, &[u8]); MAX_IMAGES] = [(0, 0, b""); MAX_IMAGES];
    let mut nm = 0;
    part!(b"[Content_Types].xml", {
        w.s(HEAD)?;
        w.s(b"<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/><Default Extension=\"png\" ContentType=\"image/png\"/>")?;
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
        for k in 1..=n {
            for (j, _) in objs_at(k - 1).iter().enumerate().filter(|(_, o)| o.forma == GRAFICO) {
                w.s(b"<Override PartName=\"/ppt/charts/chart")?;
                w.num(k)?;
                w.s(b"_")?;
                w.num(j)?;
                w.s(b".xml\" ContentType=\"application/vnd.openxmlformats-officedocument.drawingml.chart+xml\"/>")?;
            }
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
            w.s(b"</a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr wrap=\"square\" bIns=\"114300\" anchor=\"b\"/><a:lstStyle/><a:p><a:pPr")?;
            let [st_t, st_c] = stili.get(k - 1).copied().unwrap_or_default();
            w.s(if st_t.allinea == 0 { pick(b" algn=\"ctr\"", b"") } else { ALGN[st_t.allinea.min(3) as usize] })?;
            w.s(b"/>")?;
            if title.is_empty() {
                w.s(b"<a:endParaRPr lang=\"it-IT\"/>")?;
            } else {
                w.parole(title, 0, st_t, if c { 4800 } else { 4000 }, b"<a:latin typeface=\"+mj-lt\"/>")?;
            }
            w.s(b"</a:p></p:txBody></p:sp><p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"Filo\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm>")?;
            w.s(pick(b"<a:off x=\"5486400\" y=\"3771900\"/>", b"<a:off x=\"609600\" y=\"1783080\"/>"))?;
            w.tinta(b"<a:ext cx=\"1219200\" cy=\"38100\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val=\"DE7B63\"/></a:solidFill><a:ln><a:noFill/></a:ln></p:spPr></p:sp>", color)?;
            if !body.is_empty() {
                w.s(b"<p:sp><p:nvSpPr><p:cNvPr id=\"4\" name=\"Testo\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm>")?;
                w.s(pick(b"<a:off x=\"609600\" y=\"3977640\"/><a:ext cx=\"10972800\" cy=\"2057400\"/>", b"<a:off x=\"609600\" y=\"1988820\"/><a:ext cx=\"10972800\" cy=\"4457700\"/>"))?;
                w.s(b"</a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr wrap=\"square\"><a:normAutofit/></a:bodyPr><a:lstStyle/>")?;
                let mut da = 0;
                for line in body.split(|&b| b == b'\n') {
                    w.s(b"<a:p><a:pPr")?;
                    w.s(if st_c.allinea == 0 { pick(b" algn=\"ctr\"", b"") } else { ALGN[st_c.allinea.min(3) as usize] })?;
                    if c {
                        w.s(b"/>")
                    } else if line.is_empty() {
                        w.s(b"><a:buNone/></a:pPr>")
                    } else {
                        w.tinta(b" marL=\"342900\" indent=\"-342900\"><a:buClr><a:srgbClr val=\"DE7B63\"/></a:buClr><a:buChar char=\"&#8226;\"/></a:pPr>", color)
                    }?;
                    if line.is_empty() {
                        w.s(b"<a:endParaRPr lang=\"it-IT\"/>")?;
                    } else {
                        w.parole(line, da, st_c, if c { 2600 } else { 2400 }, b"")?;
                    }
                    w.s(b"</a:p>")?;
                    da += line.len() + 1;
                }
                w.s(b"</p:txBody></p:sp>")?;
            }
            for (j, o) in objs_at(k - 1).iter().enumerate() {
                w.oggetto(o, j, 10 + j)?;
            }
            w.s(b"</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>")?;
            if let Some(t) = trans.get(k - 1).and_then(|&t| PASSAGGI.get(t as usize)).filter(|t| !t.is_empty()) {
                w.s(b"<p:transition spd=\"med\">")?;
                w.s(t)?;
                w.s(b"</p:transition>")?;
            }
            w.s(b"</p:sld>")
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
            for (j, o) in objs_at(k - 1).iter().enumerate().filter(|(_, o)| o.forma == IMMAGINE) {
                w.s(b"<Relationship Id=\"rId")?;
                w.num(10 + j)?;
                w.s(b"\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"../media/image")?;
                w.num(k)?;
                w.s(b"_")?;
                w.num(j)?;
                w.s(if png(o.media) { b".png\"/>" } else { b".jpeg\"/>" })?;
            }
            for (j, _) in objs_at(k - 1).iter().enumerate().filter(|(_, o)| o.forma == GRAFICO) {
                w.s(b"<Relationship Id=\"rId")?;
                w.num(10 + j)?;
                w.s(b"\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart\" Target=\"../charts/chart")?;
                w.num(k)?;
                w.s(b"_")?;
                w.num(j)?;
                w.s(b".xml\"/>")?;
            }
            w.s(b"</Relationships>")
        });
        for (j, o) in objs_at(k - 1).iter().enumerate().filter(|(_, o)| o.forma == GRAFICO) {
            let st = w.o;
            w.s(b"ppt/charts/chart")?;
            w.num(k)?;
            w.s(b"_")?;
            w.num(j)?;
            w.s(b".xml")?;
            let name = w.o;
            w.grafico(o)?;
            parts[np] = (st, name, w.o);
            np += 1;
        }
        for (j, o) in objs_at(k - 1).iter().enumerate().filter(|(_, o)| o.forma == IMMAGINE) {
            let st = w.o;
            w.s(b"ppt/media/image")?;
            w.num(k)?;
            w.s(b"_")?;
            w.num(j)?;
            w.s(if png(o.media) { b".png" } else { b".jpeg" })?;
            media[nm] = (st, w.o, o.media);
            nm += 1;
        }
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
    for (e, &(a, b, m)) in ents[np..].iter_mut().zip(&media[..nm]) {
        *e = (&buf[a..b], m);
    }
    zip::write(&ents[..np + nm], out).ok()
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

pub(crate) fn for_tags<'x>(
    xml: &'x [u8], mut f: impl FnMut(&'x [u8], bool, &'x [u8]) -> Result<(), Error>,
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

pub(crate) fn attr<'a>(tag: &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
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
    if !(open && closed) {
        return Err(Error::Corrupt);
    }
    // Le parole di ciò che diventa un oggetto stanno nell'oggetto: qui si legge quel che c'è attorno.
    let (mut o, mut da, mut at) = (0, 0, 0);
    while da < xml.len() {
        let prossimo = element(&xml[at..]).map(|(a, b)| (at + a, at + b));
        let fino = prossimo.map_or(xml.len(), |p| p.0);
        if let Some((a, b)) = prossimo {
            at = b;
            if forma(&dati(&xml[a..b], &[0; 6])?, read_text(&xml[a..b], &mut [0; 4096]) != Ok(0)).is_none() {
                continue;
            }
        }
        let sep = usize::from(o > 0 && o < out.len());
        let n = read_text(&xml[da..fino], &mut out[o + sep..])?;
        if n > 0 {
            if sep > 0 {
                out[o] = b'\n';
            }
            o += sep + n;
        }
        da = if prossimo.is_some() { at } else { xml.len() };
    }
    Ok(o)
}

/// Quel che di un elemento serve a farne un oggetto.
struct Dati<'a> {
    name: &'a [u8],
    prst: &'a [u8],
    embed: &'a [u8],
    colore: Option<u32>,
    off: (i64, i64),
    ext: (i64, i64),
    flip: (bool, bool),
    pic: bool,
    grafico: bool,
    tabella: bool,
    freccia: bool,
    ph: bool,
    vuoto: bool,
}

/// `tema`: i sei accenti, per i colori che un file dà per nome.
fn dati<'a>(e: &'a [u8], tema: &[u32; 6]) -> Result<Dati<'a>, Error> {
    let mut d = Dati { name: b"", prst: b"", embed: b"", colore: None, off: (0, 0), ext: (0, 0), flip: (false, false), pic: e.starts_with(b"<p:pic>"), grafico: false, tabella: false, freccia: false, ph: false, vuoto: false };
    let (mut in_pr, mut in_ln, mut in_ref, mut stile) = (false, false, 0, [None; 2]);
    for_tags(e, |t, close, raw| {
        match t {
            b"p:spPr" | b"p:xfrm" => in_pr = !close,
            b"a:tbl" => d.tabella = true,
            b"c:chart" => (d.grafico, d.embed) = (true, attr(raw, b"r:id").unwrap_or(b"")),
            b"a:ln" => in_ln = !close && !raw.ends_with(b"/"),
            // Lo stile della forma: il riempimento (1) e il filo (2) che valgono se non ne ha di suoi.
            b"a:fillRef" => in_ref = u8::from(!close),
            b"a:lnRef" => in_ref = 2 * u8::from(!close),
            _ if close => {}
            b"p:cNvPr" => d.name = attr(raw, b"name").unwrap_or(b""),
            b"p:ph" => d.ph = true,
            b"a:blip" => d.embed = attr(raw, b"r:embed").unwrap_or(b""),
            b"a:xfrm" => d.flip = (attr(raw, b"flipH") == Some(b"1"), attr(raw, b"flipV") == Some(b"1")),
            b"a:off" => d.off = (value(raw, b"x").unwrap_or(0), value(raw, b"y").unwrap_or(0)),
            b"a:ext" if in_pr => d.ext = (value(raw, b"cx").unwrap_or(0), value(raw, b"cy").unwrap_or(0)),
            b"a:prstGeom" => d.prst = attr(raw, b"prst").unwrap_or(b""),
            b"a:noFill" if in_pr && !in_ln => d.vuoto = true,
            b"a:srgbClr" | b"a:schemeClr" if in_pr || in_ref > 0 => {
                let v = attr(raw, b"val").unwrap_or(b"");
                let c = match v {
                    _ if t == b"a:srgbClr" => core::str::from_utf8(v).ok().and_then(|v| u32::from_str_radix(v, 16).ok()),
                    [b'a', b'c', b'c', b'e', b'n', b't', n @ b'1'..=b'6'] => Some(tema[(n - b'1') as usize]),
                    b"lt1" | b"bg1" => Some(0xFFFFFF),
                    b"dk1" | b"tx1" => Some(0),
                    _ => None,
                };
                if in_pr {
                    d.colore = d.colore.or(c);
                } else {
                    stile[in_ref as usize - 1] = c;
                }
            }
            b"a:tailEnd" | b"a:headEnd" => d.freccia |= attr(raw, b"type").is_some_and(|t| t != b"none"),
            _ => {}
        }
        Ok(())
    })?;
    d.colore = d.colore.or(if matches!(d.prst, b"line" | b"straightConnector1") { stile[1] } else if d.vuoto { None } else { stile[0] });
    Ok(d)
}

/// Che oggetto è; `None`: non lo è, le sue parole restano nel testo.
fn forma(d: &Dati, parole: bool) -> Option<u8> {
    let nostro = d.name.starts_with(b"Oggetto ");
    if d.tabella {
        return (d.ext != (0, 0)).then_some(TABELLA);
    }
    if d.grafico {
        return (d.ext != (0, 0)).then_some(GRAFICO);
    }
    if d.pic {
        return (d.ext != (0, 0)).then_some(IMMAGINE);
    }
    if d.ph || matches!(d.name, b"Titolo" | b"Testo" | b"Filo") || d.ext == (0, 0) {
        return None;
    }
    let pieno = d.colore.is_some() && !d.vuoto;
    let f = match d.prst {
        b"roundRect" => TONDO,
        b"ellipse" => ELLISSE,
        b"line" | b"straightConnector1" => return (nostro || d.colore.is_some()).then_some(if d.freccia { FRECCIA } else { LINEA }),
        b"rect" => RETT,
        _ => return None,
    };
    match () {
        // Le caselle di testo: le nostre non hanno colore, le altrui neanche un riempimento.
        _ if f == RETT && (nostro && d.colore.is_none() || !nostro && parole && !pieno) => Some(TESTO),
        // Le forme altrui senza un colore non si saprebbero disegnare.
        _ => (nostro || pieno).then_some(f),
    }
}

/// I colori d'accento del tema (quelli di Office se non si leggono).
fn accenti(pptx: &[u8], scratch: &mut [u8]) -> [u32; 6] {
    let mut c = [0x4472C4, 0xED7D31, 0xA5A5A5, 0xFFC000, 0x5B9BD5, 0x70AD47];
    let Ok(n) = zip::extract(pptx, b"ppt/theme/theme1.xml", scratch) else { return c };
    let mut k = None;
    let _ = for_tags(&scratch[..n], |t, close, raw| {
        match t {
            [b'a', b':', b'a', b'c', b'c', b'e', b'n', b't', n @ b'1'..=b'6'] => k = (!close).then_some((n - b'1') as usize),
            b"a:srgbClr" if !close => {
                if let (Some(k), Some(v)) = (k, attr(raw, b"val").and_then(|v| u32::from_str_radix(core::str::from_utf8(v).ok()?, 16).ok())) {
                    c[k] = v;
                }
            }
            _ => {}
        }
        Ok(())
    });
    c
}

/// Gli oggetti della diapositiva `i`, nell'ordine di come stanno uno sull'altro: le forme di Scena, e dai file
/// altrui le immagini, le forme colorate e le caselle di testo al loro posto. `text` accoglie le parole di un
/// oggetto alla volta.
pub fn read_pptx_objects(
    pptx: &[u8], i: usize, scratch: &mut [u8], text: &mut [u8], mut f: impl FnMut(Oggetto),
) -> Result<(), Error> {
    // La pagina di chi l'ha scritta, per riportare le misure a 960×540.
    let n = zip::extract(pptx, b"ppt/presentation.xml", scratch)?;
    let mut size = (960 * EMU, 540 * EMU);
    for_tags(&scratch[..n], |name, close, raw| {
        if name == b"p:sldSz" && !close {
            size = (value(raw, b"cx").unwrap_or(size.0).max(1), value(raw, b"cy").unwrap_or(size.1).max(1));
        }
        Ok(())
    })?;
    let tema = accenti(pptx, scratch);
    let (ids, total) = order(pptx, scratch, MAX_SLIDES)?;
    let id = *ids[..total].get(i).ok_or(Error::Corrupt)?;
    // Le immagini collegate: (numero della relazione, nome della parte).
    let mut w = W { buf: &mut [0; 48], o: 0 };
    w.s(b"ppt/slides/_rels/slide").ok_or(Error::Full)?;
    w.num(id).ok_or(Error::Full)?;
    w.s(b".xml.rels").ok_or(Error::Full)?;
    let mut rels = [0u8; 4096];
    let rn = zip::extract(pptx, &w.buf[..w.o], &mut rels).unwrap_or(0);
    let mut path = [0; 32];
    let pn = slide_name(id, &mut path).ok_or(Error::Corrupt)?;
    let n = zip::extract(pptx, &path[..pn], scratch)?;
    let (xml, rest) = scratch.split_at_mut(n);
    let mut at = 0;
    while at < xml.len() {
        let Some((start, end)) = element(&xml[at..]).map(|(a, b)| (at + a, at + b)) else { break };
        at = end;
        let e = &xml[start..end];
        let d = dati(e, &tema)?;
        let mut segni = [0u8; 4096];
        let mut len = leggi_testo(e, text, &mut segni).unwrap_or(0);
        let Some(forma) = forma(&d, len > 0) else { continue };
        let Dati { embed, mut colore, off, ext, flip, pic, .. } = d;
        let to = |v: i64, of: i64, side: i64| (v.clamp(-4 * of, 4 * of) * side / of) as i32;
        let (mut x, mut y, mut w, mut h) = (to(off.0, size.0, 960), to(off.1, size.1, 540), to(ext.0, size.0, 960), to(ext.1, size.1, 540));
        if flip.0 && forma >= LINEA && !pic {
            (x, w) = (x + w, -w);
        }
        if flip.1 && forma >= LINEA && !pic {
            (y, h) = (y + h, -h);
        }
        let (mut grande, mut allinea) = stile_di(e, if forma == TABELLA { 2000 } else { 2400 });
        if forma == TABELLA {
            let Some((c, n)) = leggi_tabella(e, text, &mut segni) else { continue };
            (colore, len) = (Some(c.unwrap_or(SIGILLO)), n);
        }
        if forma == GRAFICO {
            (grande, allinea) = (0, 0);
        }
        let mut media: &[u8] = b"";
        if pic || forma == GRAFICO {
            let mut target: &[u8] = b"";
            for_tags(&rels[..rn], |t, _, raw| {
                if t == b"Relationship" && attr(raw, b"Id") == Some(embed) {
                    target = attr(raw, b"Target").and_then(|t| t.strip_prefix(b"../").or(t.strip_prefix(b"/ppt/"))).unwrap_or(b"");
                }
                Ok(())
            })?;
            let mut full = [0u8; 96];
            let Some(dst) = full.get_mut(4..4 + target.len()).filter(|_| !target.is_empty()) else { continue };
            dst.copy_from_slice(target);
            full[..4].copy_from_slice(b"ppt/");
            let Ok(m) = zip::extract(pptx, &full[..4 + target.len()], rest) else { continue };
            if pic {
                media = &rest[..m];
            } else {
                let Some((tipo, n)) = leggi_grafico(&rest[..m], text) else { continue };
                (colore, len) = (Some(tipo), n);
            }
        }
        let segni = &segni[..len.min(segni.len())];
        let segni = if segni.iter().all(|&m| m == 0) { &segni[..0] } else { segni };
        f(Oggetto { forma, x, y, w, h, colore: colore.unwrap_or(0), testo: &text[..len], media, stile: Stile { segni, grande, allinea, carattere: carattere_di(e) } });
    }
    Ok(())
}

/// Tipo e dati (titolo, poi «etichetta numero») della prima serie di un grafico.
fn leggi_grafico(xml: &[u8], out: &mut [u8]) -> Option<(u32, usize)> {
    let has = |x: &[u8]| xml.windows(x.len()).any(|w| w == x);
    let tipo = match () {
        _ if has(b"<c:pieChart") || has(b"<c:pie3DChart") || has(b"<c:doughnutChart") => 3,
        _ if has(b"<c:lineChart") => 2,
        _ if has(b"<c:barDir val=\"bar\"") => 1,
        _ if has(b"<c:barChart") || has(b"<c:bar3DChart") => 0,
        _ => return None,
    };
    let fra = |a: &[u8], b: &[u8]| {
        let i = xml.windows(a.len()).position(|w| w == a)?;
        let j = xml[i..].windows(b.len()).position(|w| w == b)?;
        Some(&xml[i..i + j])
    };
    let mut o = fra(b"<c:title>", b"</c:title>").map_or(0, |t| read_text(t, out).unwrap_or(0));
    let (cat, val) = (fra(b"<c:cat>", b"</c:cat>").unwrap_or(b""), fra(b"<c:val>", b"</c:val>")?);
    // I punti di un elenco: (indice, testo).
    fn punto<'a>(x: &'a [u8], idx: usize) -> Option<&'a [u8]> {
        let mut da = 0;
        while let Some(i) = x[da..].windows(11).position(|w| w == b"<c:pt idx=\"") {
            da += i + 11;
            let n = x[da..].iter().take_while(|c| c.is_ascii_digit()).fold(0usize, |n, &c| n.saturating_mul(10) + (c - b'0') as usize);
            if n == idx {
                let v = da + x[da..].windows(5).position(|w| w == b"<c:v>")? + 5;
                return Some(&x[v..v + x[v..].iter().position(|&b| b == b'<')?]);
            }
        }
        None
    }
    for i in 0..24 {
        let Some(v) = punto(val, i) else { break };
        let nome = punto(cat, i).unwrap_or(b"");
        if o + nome.len() + v.len() + 2 > out.len() {
            break;
        }
        if o > 0 {
            crate::formats::push(out, &mut o, b'\n')?;
        }
        text(nome, out, &mut o)?;
        if !nome.is_empty() {
            crate::formats::push(out, &mut o, b' ')?;
        }
        text(v, out, &mut o)?;
    }
    Some((tipo, o))
}

/// Grandezza (in passi da `base`) e allineamento del primo paragrafo che li dice.
fn carattere_di(xml: &[u8]) -> &str {
    let mut nome = "";
    let _ = for_tags(xml, |tag, close, raw| {
        if !close && tag == b"a:latin" && nome.is_empty() {
            // Quelli del tema («+mj-lt») non sono una scelta.
            let n = attr(raw, b"typeface").filter(|n| !n.starts_with(b"+"));
            let n = n.and_then(|n| xml.windows(n.len()).position(|w| w == n).and_then(|i| xml.get(i..i + n.len())));
            nome = n.and_then(|n| core::str::from_utf8(n).ok()).unwrap_or("");
        }
        Ok(())
    });
    nome
}

fn stile_di(xml: &[u8], base: i64) -> (i8, u8) {
    let (mut sz, mut algn) = (None, 0);
    let _ = for_tags(xml, |name, close, raw| {
        if !close && name == b"a:rPr" {
            sz = sz.or_else(|| value(raw, b"sz"));
        } else if !close && name == b"a:pPr" && algn == 0 {
            algn = match attr(raw, b"algn") { Some(b"l") => 1, Some(b"ctr") => 2, Some(b"r") => 3, _ => 0 };
        }
        Ok(())
    });
    let grande = sz.map_or(0, |sz| (0..SCALA.len()).min_by_key(|&k| (base * SCALA[k] as i64 / 100 - sz).abs()).unwrap_or(3) as i8 - 3);
    (grande, algn)
}

/// Le celle di una tabella (righe su righe, celle divise da tabulazioni) e il colore della prima riga.
fn leggi_tabella(xml: &[u8], out: &mut [u8], segni: &mut [u8]) -> Option<(Option<u32>, usize)> {
    let fine = |x: &[u8], p: &[u8]| x.windows(p.len()).position(|w| w == p);
    let (mut o, mut i, mut righe, mut celle, mut colore) = (0, 0, 0, 0, None);
    while let Some(p) = xml[i..].iter().position(|&b| b == b'<') {
        i += p;
        if xml[i..].starts_with(b"<a:tr ") || xml[i..].starts_with(b"<a:tr>") {
            if righe > 0 {
                crate::formats::push(out, &mut o, b'\n')?;
            }
            (righe, celle) = (righe + 1, 0);
        } else if xml[i..].starts_with(b"<a:tc>") || xml[i..].starts_with(b"<a:tc ") {
            let c = &xml[i..i + fine(&xml[i..], b"</a:tc>")?];
            if celle > 0 {
                crate::formats::push(out, &mut o, b'\t')?;
            }
            celle += 1;
            let n = leggi_testo(c, &mut out[o..], segni.get_mut(o..).unwrap_or(&mut [])).ok()?;
            out[o..o + n].iter_mut().filter(|b| **b == b'\n' || **b == b'\t').for_each(|b| *b = b' ');
            o += n;
            if righe == 1 && colore.is_none() {
                // Il riempimento della cella viene dopo i suoi fili.
                let pr = c.get(fine(c, b"<a:tcPr")?..).unwrap_or(b"");
                let pr = pr.get(fine(pr, b"</a:lnB>").unwrap_or(0)..).unwrap_or(b"");
                colore = fine(pr, b"<a:srgbClr val=\"").and_then(|a| u32::from_str_radix(core::str::from_utf8(pr.get(a + 16..a + 22)?).ok()?, 16).ok());
            }
            i += c.len();
        }
        i += 1;
    }
    (righe > 0).then_some((colore, o))
}

/// Lo stile di titolo e testo della diapositiva `i`; in `segni` i segni, allineati al testo di `read_pptx_slides`.
/// Ritorna (grandezza, allineamento) dei due.
pub fn read_pptx_stili(pptx: &[u8], i: usize, scratch: &mut [u8], segni: &mut [u8], carattere: &mut dyn FnMut(usize, &str)) -> Result<[(i8, u8); 2], Error> {
    let (ids, total) = order(pptx, scratch, MAX_SLIDES)?;
    let id = *ids[..total].get(i).ok_or(Error::Corrupt)?;
    let mut path = [0; 32];
    let pn = slide_name(id, &mut path).ok_or(Error::Corrupt)?;
    let n = zip::extract(pptx, &path[..pn], scratch)?;
    let (xml, resto) = scratch[..].split_at_mut(n);
    let cover = i == 0;
    let (mut o, mut at, mut campo) = (0, 0, 0);
    let mut stili = [(0, 0); 2];
    segni.fill(0);
    while let Some((a, b)) = element(&xml[at..]).map(|(a, b)| (at + a, at + b)) {
        at = b;
        let e = &xml[a..b];
        if forma(&dati(e, &[0; 6])?, read_text(e, resto) != Ok(0)).is_some() || e.windows(5).all(|w| w != b"<a:p>" && w != b"<a:p ") {
            continue;
        }
        // Gli stessi passi di `read_slide_text`: un a capo fra un pezzo e l'altro.
        let n = leggi_testo(e, resto, segni.get_mut(o..).unwrap_or(&mut []))?;
        o += n + 1;
        if campo < 2 {
            let base = [if cover { 4800 } else { 4000 }, if cover { 2600 } else { 2400 }][campo];
            stili[campo] = stile_di(e, base);
            carattere(campo, carattere_di(e));
        }
        campo += 1;
    }
    Ok(stili)
}

/// Il passaggio di ogni diapositiva (`PASSAGGI`); uno che qui non c'è diventa la dissolvenza.
pub fn read_pptx_transitions(pptx: &[u8], scratch: &mut [u8], out: &mut [u8]) -> Result<(), Error> {
    let (ids, total) = order(pptx, scratch, MAX_SLIDES)?;
    for (&id, t) in ids[..total].iter().zip(out) {
        let mut path = [0; 32];
        let size = slide_name(id, &mut path).ok_or(Error::Corrupt)?;
        let n = zip::extract(pptx, &path[..size], scratch)?;
        let xml = &scratch[..n];
        let has = |a: &[u8], x: &[u8]| a.windows(x.len()).any(|w| w == x);
        *t = xml.windows(13).position(|w| w == b"<p:transition").map_or(0, |i| {
            let a = &xml[i..xml.len().min(i + 200)];
            if has(a, b"<p:push") { 2 } else if has(a, b"<p:wipe") { 3 } else { 1 }
        });
    }
    Ok(())
}

/// Il prossimo `<p:sp>`, `<p:pic>` o `<p:cxnSp>` intero.
fn element(xml: &[u8]) -> Option<(usize, usize)> {
    const TAGS: [(&[u8], &[u8]); 4] = [(b"<p:sp>", b"</p:sp>"), (b"<p:pic>", b"</p:pic>"), (b"<p:cxnSp>", b"</p:cxnSp>"), (b"<p:graphicFrame>", b"</p:graphicFrame>")];
    let (start, close) = (0..xml.len()).find_map(|i| TAGS.iter().find(|t| xml[i..].starts_with(t.0)).map(|t| (i, t.1)))?;
    let end = xml[start..].windows(close.len()).position(|w| w == close)?;
    Some((start, start + end + close.len()))
}

fn value(tag: &[u8], name: &[u8]) -> Option<i64> {
    core::str::from_utf8(attr(tag, name)?).ok()?.parse().ok()
}

/// Il testo dei paragrafi, uno per riga.
fn read_text(xml: &[u8], out: &mut [u8]) -> Result<usize, Error> {
    leggi_testo(xml, out, &mut [])
}

/// Come `read_text`, e in `segni` (se c'è posto) il grassetto, corsivo e sottolineato di ogni byte.
fn leggi_testo(xml: &[u8], out: &mut [u8], segni: &mut [u8]) -> Result<usize, Error> {
    let (mut o, mut i, mut para, mut in_t, mut segno) = (0, 0, 0, false, 0);
    while i < xml.len() {
        if xml[i] != b'<' {
            let next = i + xml[i..].iter().position(|&b| b == b'<').unwrap_or(xml.len() - i);
            if in_t {
                let da = o;
                text(&xml[i..next], out, &mut o).ok_or(Error::BufferTooSmall)?;
                if let Some(s) = segni.get_mut(da..o) {
                    s.fill(segno);
                }
            }
            i = next;
            continue;
        }
        let (name, close, selfclose, next) = tag(xml, i).ok_or(Error::Corrupt)?;
        if let Some(s) = segni.get_mut(o) {
            *s = 0;
        }
        match name {
            b"a:r" => segno = 0,
            b"a:rPr" if !close => {
                let raw = &xml[i + 1..next - 1];
                let si = |n: &[u8]| attr(raw, n).is_some_and(|v| v == b"1" || v == b"true");
                segno = if si(b"b") { RUN_B } else { 0 } | if si(b"i") { RUN_I } else { 0 } | if attr(raw, b"u").is_some_and(|v| v != b"none") { RUN_U } else { 0 };
            }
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
    fn caselle_e_forme_altrui_diventano_oggetti() {
        let e = |prst: &str, fill: &str, t: &str| alloc_free(prst, fill, t);
        fn alloc_free(prst: &str, fill: &str, t: &str) -> std::string::String {
            std::format!("<p:sp><p:spPr><a:xfrm><a:off x=\"1\" y=\"1\"/><a:ext cx=\"9\" cy=\"9\"/></a:xfrm><a:prstGeom prst=\"{prst}\"/>{fill}</p:spPr><a:p><a:t>{t}</a:t></a:p></p:sp>")
        }
        let xml = std::format!("<p:sld><p:sp><p:nvSpPr><p:ph/></p:nvSpPr><a:p><a:t>Titolo</a:t></a:p></p:sp>{}{}</p:sld>", e("rect", "<a:noFill/>", "casella"), e("ellipse", "<a:schemeClr val=\"accent2\"/>", "dentro"));
        let mut out = [0; 64];
        let n = read_slide_text(xml.as_bytes(), &mut out).unwrap();
        assert_eq!(&out[..n], b"Titolo");
        let due = e("ellipse", "<a:schemeClr val=\"accent2\"/>", "");
        let d = dati(due.as_bytes(), &[1, 2, 3, 4, 5, 6]).unwrap();
        assert_eq!((d.colore, forma(&d, false)), (Some(2), Some(ELLISSE)));
        assert_eq!(forma(&dati(e("rect", "<a:noFill/>", "x").as_bytes(), &[0; 6]).unwrap(), true), Some(TESTO));
    }

    #[test]
    fn stili_e_tabella_vanno_e_tornano() {
        let segni = [RUN_B, RUN_B, 0, 0, 0, 0, RUN_I | RUN_U];
        let st = Stile { segni: &segni, grande: 2, allinea: 3, carattere: "Comic Neue" };
        let o = Oggetto { forma: TABELLA, x: 100, y: 100, w: 400, h: 100, colore: 0x208F5A, testo: b"ab\tcd\nef\t", media: b"", stile: st };
        let (mut xml, mut out, mut work, mut text) = (std::vec![0; 1 << 17], std::vec![0; 1 << 17], std::vec![0; 1 << 17], [0; 256]);
        let n = write_pptx_objects(&[b"Uno\nDue"], &[b""], &[&[o]], &[[st, Stile::default()]], &[0], SIGILLO, &mut xml, &mut out).unwrap();
        let mut visto = 0;
        read_pptx_objects(&out[..n], 0, &mut work, &mut text, |g| {
            assert_eq!((g.forma, g.colore, g.testo, g.stile.grande, g.stile.allinea), (TABELLA, 0x208F5A, &b"ab\tcd\nef\t"[..], 2, 3));
            assert_eq!(g.stile.segni, &[RUN_B, RUN_B, 0, 0, 0, 0, RUN_I | RUN_U, 0, 0]);
            visto += 1;
        })
        .unwrap();
        let mut segni = [9; 16];
        let stili = read_pptx_stili(&out[..n], 0, &mut work, &mut segni, &mut |k, c| assert_eq!(c, if k == 0 { "Comic Neue" } else { "" })).unwrap();
        assert_eq!((visto, stili[0], &segni[..7]), (1, (2, 3), &[RUN_B, RUN_B, 0, 0, 0, 0, 0][..]));
    }

    #[test]
    fn un_grafico_va_e_torna() {
        let o = Oggetto { forma: GRAFICO, x: 100, y: 100, w: 400, h: 300, colore: 1, testo: "Vendite\nNord & Sud 12,5\nEst 7".as_bytes(), media: b"", stile: Stile::default() };
        let (mut xml, mut out, mut work, mut text) = (std::vec![0; 1 << 17], std::vec![0; 1 << 17], std::vec![0; 1 << 17], [0; 256]);
        let n = write_pptx_objects(&[b"Uno"], &[b""], &[&[o]], &[], &[0], SIGILLO, &mut xml, &mut out).unwrap();
        let mut visto = 0;
        read_pptx_objects(&out[..n], 0, &mut work, &mut text, |g| {
            assert_eq!((g.forma, g.colore, g.x, g.w, core::str::from_utf8(g.testo).unwrap()), (GRAFICO, 1, 100, 400, "Vendite\nNord & Sud 12.5\nEst 7"));
            visto += 1;
        })
        .unwrap();
        assert_eq!(visto, 1);
        assert_eq!(voce("  solo parole "), None);
    }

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
    fn oggetti_vanno_e_tornano() {
        let (mut xml, mut z) = (vec![0u8; 64 * 1024], vec![0u8; 64 * 1024]);
        let (mut scratch, mut out, mut ends) = (vec![0u8; 64 * 1024], vec![0u8; 4096], [0usize; MAX_SLIDES]);
        let jpg = [0xFF, 0xD8, 1, 2, 3, 0xFF, 0xD9];
        let o = |forma, w, h, testo: &'static [u8], media| Oggetto { forma, x: 100, y: 200, w, h, colore: if forma == IMMAGINE || forma == TESTO { 0 } else { 0x208F5A }, testo, media, stile: Stile::default() };
        let objs = [o(TESTO, 300, 60, b"Ciao <tu>\ndue", b""), o(TONDO, 200, 100, b"dentro", b""), o(FRECCIA, -90, -40, b"", b""), o(IMMAGINE, 320, 180, b"", &jpg), o(LINEA, 50, 0, b"", b"")];
        let n = write_pptx_objects(&[b"Uno", b"Due\nPunto"], &[], &[&[], &objs], &[], &[2, 0], SIGILLO, &mut xml, &mut z).unwrap();
        let mut t = [9u8; 2];
        read_pptx_transitions(&z[..n], &mut scratch, &mut t).unwrap();
        assert_eq!(t, [2, 0]);
        assert_eq!(read_pptx_slides(&z[..n], &mut scratch, &mut out, &mut ends), Ok(2));
        assert_eq!(&out[..ends[1]], b"UnoDue\nPunto");
        let mut k = 0;
        read_pptx_objects(&z[..n], 1, &mut scratch, &mut out, |r| {
            let a = &objs[k];
            assert_eq!((r.forma, r.x, r.y, r.w, r.h, r.colore, r.testo, r.media), (a.forma, a.x, a.y, a.w, a.h, a.colore, a.testo, a.media), "oggetto {k}");
            k += 1;
        }).unwrap();
        assert_eq!(k, objs.len());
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
