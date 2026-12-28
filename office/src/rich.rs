//! Testo con stili di riga: titolo 1-3, allineamento, grassetto, corsivo. Solo `core`.
//! Ogni riga (separata da LF) ha un `Fmt` di un byte; ogni byte del testo può avere un segno
//! di carattere (`RUN_B`, `RUN_I`, `RUN_U`: grassetto, corsivo, sottolineato sulle parole).
//! ODT: si leggono `text:h` (titoli), gli stili `Haiku<n>` di questo modulo e gli stili di testo
//! automatici (anche quelli di Writer). Titoli e stili di paragrafo di Writer (in styles.xml) non
//! ancora letti: da fare. Il testo semplice resta in `text.rs`.

use crate::formats::{check, push, tag, text};
use crate::text::Error;
use crate::zip;

pub const LEFT: u8 = 0;
pub const CENTER: u8 = 1;
pub const RIGHT: u8 = 2;
pub const JUSTIFY: u8 = 3;

/// Segni di carattere, uno per byte del testo.
pub const RUN_B: u8 = 1;
pub const RUN_I: u8 = 2;
pub const RUN_U: u8 = 4;
/// I cinque bit alti di un segno: il colore, contato da 1 nell'elenco del documento (0 = quello del testo).
pub const RUN_C: u8 = 0xF8;

const HEAD: u8 = 0b11;
const MASK: u8 = 0x3F;
const BOLD: u8 = 1 << 4;
const ITALIC: u8 = 1 << 5;
const DOCX_ALIGN: [&[u8]; 4] = [b"left", b"center", b"right", b"both"];
const ODT_ALIGN: [&[u8]; 4] = [b"start", b"center", b"end", b"justify"];
const ODT_SIZE: [&[u8]; 4] = [b"", b"18pt", b"14pt", b"12pt"];

/// Interruzione strutturale prima del paragrafo. I sei bit bassi dello
/// stile restano compatibili con i documenti esistenti.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum BreakBefore {
    #[default]
    None = 0,
    Page = 0x40,
    SectionNext = 0x80,
    SectionContinuous = 0xC0,
}

impl BreakBefore {
    pub fn section(self) -> bool {
        matches!(self, Self::SectionNext | Self::SectionContinuous)
    }

    pub fn new_page(self) -> bool {
        matches!(self, Self::Page | Self::SectionNext)
    }
}

/// Stile di una riga in un byte: bit 0-1 titolo (0 testo, 1-3 titolo), bit 2-3 allineamento,
/// bit 4 grassetto, bit 5 corsivo.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Fmt(pub u8);

impl Fmt {
    pub fn new(heading: u8, align: u8, bold: bool, italic: bool) -> Fmt {
        let mut b = heading.min(3) | ((align & 3) << 2);
        if bold {
            b |= BOLD;
        }
        if italic {
            b |= ITALIC;
        }
        Fmt(b)
    }
    pub fn break_before(self) -> BreakBefore {
        match self.0 >> 6 {
            1 => BreakBefore::Page,
            2 => BreakBefore::SectionNext,
            3 => BreakBefore::SectionContinuous,
            _ => BreakBefore::None,
        }
    }

    pub fn with_break(self, kind: BreakBefore) -> Fmt {
        Fmt((self.0 & MASK) | kind as u8)
    }

    pub fn heading(self) -> u8 {
        self.0 & HEAD
    }
    pub fn align(self) -> u8 {
        (self.0 >> 2) & 3
    }
    pub fn bold(self) -> bool {
        self.0 & BOLD != 0
    }
    pub fn italic(self) -> bool {
        self.0 & ITALIC != 0
    }
}

fn fmt_at(fmts: &[u8], line: usize) -> u8 {
    fmts.get(line).copied().unwrap_or(0)
}

fn put(out: &mut [u8], o: &mut usize, s: &[u8]) -> Option<()> {
    s.iter().try_for_each(|&b| push(out, o, b))
}

/// Testo escapato per XML (il testo UTF-8 passa invariato).
fn esc(out: &mut [u8], o: &mut usize, line: &[u8]) -> Option<()> {
    for &b in line {
        match b {
            b'&' => put(out, o, b"&amp;")?,
            b'<' => put(out, o, b"&lt;")?,
            b'>' => put(out, o, b"&gt;")?,
            _ => push(out, o, b)?,
        }
    }
    Some(())
}

/// Numero decimale (fino a 3 cifre) in `out`.
fn num(out: &mut [u8], o: &mut usize, n: u8) -> Option<()> {
    if n >= 100 {
        push(out, o, b'0' + n / 100)?;
    }
    if n >= 10 {
        push(out, o, b'0' + n / 10 % 10)?;
    }
    push(out, o, b'0' + n % 10)
}

fn attr<'a>(t: &'a [u8], key: &[u8]) -> Option<&'a [u8]> {
    let p = t.windows(key.len()).position(|w| w == key)? + key.len();
    let end = t[p..].iter().position(|&b| b == b'"')?;
    Some(&t[p..p + end])
}

fn parse_num(s: &[u8]) -> Option<u8> {
    if s.is_empty() || s.len() > 3 {
        return None;
    }
    s.iter().try_fold(0u16, |n, &b| if b.is_ascii_digit() { Some(n * 10 + (b - b'0') as u16) } else { None }).and_then(|n| u8::try_from(n).ok())
}

// ---------- DOCX ----------

const DOCX_HEAD: &[u8] = b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>";
const DOCX_CT: &[u8] = b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/><Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/></Types>";
const DOCX_RELS: &[u8] = b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>";
const DOCX_DOC_RELS: &[u8] = b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/></Relationships>";
const DOCX_STYLES: &[u8] = b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/><w:pPr><w:outlineLvl w:val=\"0\"/></w:pPr><w:rPr><w:b/><w:sz w:val=\"36\"/></w:rPr></w:style><w:style w:type=\"paragraph\" w:styleId=\"Heading2\"><w:name w:val=\"heading 2\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/><w:pPr><w:outlineLvl w:val=\"1\"/></w:pPr><w:rPr><w:b/><w:sz w:val=\"28\"/></w:rPr></w:style><w:style w:type=\"paragraph\" w:styleId=\"Heading3\"><w:name w:val=\"heading 3\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:qFormat/><w:pPr><w:outlineLvl w:val=\"2\"/></w:pPr><w:rPr><w:b/><w:sz w:val=\"24\"/></w:rPr></w:style></w:styles>";

/// Scrive `text` (righe LF) con `fmts` (uno per riga) e `runs` (uno per byte, anche vuoto) come docx.
/// `xml` è un buffer di lavoro, `out` riceve lo ZIP.
pub fn write_docx_fmt(text: &[u8], fmts: &[u8], runs: &[u8], xml: &mut [u8], out: &mut [u8]) -> Result<usize, Error> {
    write_docx_colors(text, fmts, runs, &[], xml, out)
}

/// Come `write_docx_fmt`, coi colori (`0xRRGGBB`) che i segni dicono (`RUN_C`).
pub fn write_docx_colors(text: &[u8], fmts: &[u8], runs: &[u8], colors: &[u32], xml: &mut [u8], out: &mut [u8]) -> Result<usize, Error> {
    write_docx_notes(text, fmts, runs, colors, &Comments::default(), xml, out)
}

/// I commenti di un documento Word.
#[derive(Default)]
pub struct Comments<'a> {
    /// Per ogni byte del testo quale commento, da 1 (0 = nessuno); anche sugli a capo dentro le parole commentate.
    pub at: &'a [u8],
    /// Le frasi di ogni commento: il primo numero in `xml` e quante. Sulle stesse parole sono una conversazione.
    pub ids: &'a [(u16, u16)],
    /// `word/comments.xml`, da `write_comment`.
    pub xml: &'a [u8],
}

/// Come `write_docx_colors`, coi commenti.
pub fn write_docx_notes(text: &[u8], fmts: &[u8], runs: &[u8], colors: &[u32], c: &Comments, xml: &mut [u8], out: &mut [u8]) -> Result<usize, Error> {
    check(text)?;
    write_docx_opt(text, fmts, runs, colors, c, xml, out).ok_or(Error::BufferTooSmall)
}

const COMMENTS_HEAD: &[u8] = b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:comments xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">";
const COMMENTS_CT: &[u8] = b"<Override PartName=\"/word/comments.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml\"/></Types>";
const COMMENTS_REL: &[u8] = b"<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments\" Target=\"comments.xml\"/></Relationships>";

/// Aggiunge a `comments.xml` la frase numero `id` (da 0, di fila): chi, quando («2026-12-22T10:30:00»), che cosa.
/// Vuota (`text` = `None`) chiude il file. Rende dove finisce.
pub fn write_comment(xml: &mut [u8], mut o: usize, id: u16, who: &str, when: &str, text: Option<&str>) -> Option<usize> {
    if o == 0 {
        put(xml, &mut o, COMMENTS_HEAD)?;
    }
    let Some(text) = text else {
        put(xml, &mut o, b"</w:comments>")?;
        return Some(o);
    };
    put(xml, &mut o, b"<w:comment w:id=\"")?;
    num16(xml, &mut o, id)?;
    put(xml, &mut o, b"\" w:author=\"")?;
    who.split('"').try_for_each(|p| esc(xml, &mut o, p.as_bytes()))?;
    put(xml, &mut o, b"\" w:date=\"")?;
    put(xml, &mut o, when.as_bytes())?;
    put(xml, &mut o, b"\">")?;
    for p in text.split('\n') {
        put(xml, &mut o, b"<w:p><w:r><w:t xml:space=\"preserve\">")?;
        esc(xml, &mut o, p.as_bytes())?;
        put(xml, &mut o, b"</w:t></w:r></w:p>")?;
    }
    put(xml, &mut o, b"</w:comment>")?;
    Some(o)
}

/// Le frasi di `word/comments.xml`: numero, chi, quando, che cosa (in `buf`, a capo fra i paragrafi).
pub fn read_comments(xml: &[u8], buf: &mut [u8], mut f: impl FnMut(u16, &str, &str, &str)) -> Option<()> {
    let (mut i, mut o, mut in_t, mut paras) = (0, 0, false, 0);
    let mut di: (&[u8], &[u8], &[u8]) = (b"", b"", b"");
    fn str(b: &[u8]) -> &str {
        core::str::from_utf8(b).unwrap_or("")
    }
    while i < xml.len() {
        if xml[i] != b'<' {
            let next = i + xml[i..].iter().position(|&b| b == b'<').unwrap_or(xml.len() - i);
            if in_t {
                text(&xml[i..next], buf, &mut o)?;
            }
            i = next;
            continue;
        }
        let (name, close, selfclose, next) = tag(xml, i)?;
        let t = &xml[i..next];
        match name {
            b"w:comment" if !close => {
                di = (attr(t, b"w:id=\"").unwrap_or(b""), attr(t, b"w:author=\"").unwrap_or(b""), attr(t, b"w:date=\"").unwrap_or(b""));
                (o, paras) = (0, 0);
            }
            b"w:comment" => {
                let fine = o;
                text(di.1, buf, &mut o)?;
                if let Ok(n) = str(di.0).parse() {
                    f(n, str(&buf[fine..o]), str(di.2), str(&buf[..fine]));
                }
            }
            b"w:p" if !close => {
                if paras > 0 {
                    push(buf, &mut o, b'\n')?;
                }
                paras += 1;
            }
            b"w:t" if !selfclose => in_t = !close,
            _ => {}
        }
        i = next;
    }
    Some(())
}

fn num16(out: &mut [u8], o: &mut usize, n: u16) -> Option<()> {
    if n >= 10 {
        num16(out, o, n / 10)?;
    }
    push(out, o, b'0' + (n % 10) as u8)
}

/// Apre o chiude nel testo le frasi `ids` (numero della prima, quante).
fn comment_range(xml: &mut [u8], o: &mut usize, ids: (u16, u16), open: bool) -> Option<()> {
    for id in ids.0..ids.0 + ids.1 {
        put(xml, o, if open { b"<w:commentRangeStart w:id=\"" } else { b"<w:commentRangeEnd w:id=\"" })?;
        num16(xml, o, id)?;
        put(xml, o, b"\"/>")?;
        if !open {
            put(xml, o, b"<w:r><w:commentReference w:id=\"")?;
            num16(xml, o, id)?;
            put(xml, o, b"\"/></w:r>")?;
        }
    }
    Some(())
}

/// Il colore di un segno, in sei cifre.
fn color_of(k: u8, colors: &[u32]) -> Option<[u8; 6]> {
    let c = *colors.get((k >> 3).checked_sub(1)? as usize)?;
    Some(core::array::from_fn(|i| b"0123456789ABCDEF"[(c >> (20 - 4 * i) & 15) as usize]))
}

/// Il segno di un colore letto («RRGGBB»): lo mette nell'elenco (`1 << 24` = posto preso) se c'è posto.
/// Il nero e «auto» sono il colore del testo.
fn color_run(s: Option<&[u8]>, colors: &mut [u32]) -> u8 {
    let c = s.filter(|s| s.len() == 6).and_then(|s| u32::from_str_radix(core::str::from_utf8(s).ok()?, 16).ok()).unwrap_or(0) | 1 << 24;
    if c == 1 << 24 {
        return 0;
    }
    match colors.iter().take(31).position(|&x| x == c || x == 0) {
        Some(i) => {
            colors[i] = c;
            (i as u8 + 1) << 3
        }
        None => 0,
    }
}

/// Pezzi della riga che inizia al byte `at` del testo con lo stesso segno: (pezzo, segno).
fn pieces<'a>(line: &'a [u8], at: usize, runs: &'a [u8], para: u8) -> impl Iterator<Item = (&'a [u8], u8)> + 'a {
    let r = move |i: usize| runs.get(at + i).copied().unwrap_or(0) | para;
    let mut i = 0;
    core::iter::from_fn(move || {
        if i >= line.len() && !(i == 0 && line.is_empty()) {
            return None;
        }
        let (a, k) = (i, r(i));
        i += 1;
        while i < line.len() && r(i) == k {
            i += 1;
        }
        Some((&line[a..i.min(line.len())], k))
    })
}

fn write_section(xml: &mut [u8], o: &mut usize, kind: BreakBefore) -> Option<()> {
    // ISO 29500: these properties describe the section ending here.
    let ty = if kind == BreakBefore::SectionContinuous { b"continuous".as_slice() } else { b"nextPage" };
    put(xml, o, b"<w:sectPr><w:type w:val=\"")?;
    put(xml, o, ty)?;
    put(xml, o, b"\"/></w:sectPr>")
}

fn write_docx_opt(text: &[u8], fmts: &[u8], runs: &[u8], colors: &[u32], c: &Comments, xml: &mut [u8], out: &mut [u8]) -> Option<usize> {
    let (mut o, mut at) = (0, 0);
    // Il commento aperto, e quelli già detti: un commento ha un tratto solo.
    let (mut aperto, mut detti) = (0u8, [false; 256]);
    let di = |i: usize| c.at.get(i).copied().unwrap_or(0);
    let ids = |n: u8| c.ids.get(n as usize - 1).copied().unwrap_or((0, 0));
    put(xml, &mut o, DOCX_HEAD)?;
    let mut section_start = BreakBefore::None;
    for (i, line) in text.split(|&b| b == b'\n').enumerate() {
        let f = Fmt(fmt_at(fmts, i));
        if f.break_before().section() {
            section_start = f.break_before();
        }
        let ends_section = Fmt(fmt_at(fmts, i + 1)).break_before().section();
        let starts_page = f.break_before() == BreakBefore::Page;
        put(xml, &mut o, b"<w:p>")?;
        if f.0 & MASK != 0 || ends_section || starts_page {
            put(xml, &mut o, b"<w:pPr>")?;
            if f.heading() > 0 {
                put(xml, &mut o, b"<w:pStyle w:val=\"Heading")?;
                push(xml, &mut o, b'0' + f.heading())?;
                put(xml, &mut o, b"\"/>")?;
            }
            if starts_page {
                put(xml, &mut o, b"<w:pageBreakBefore/>")?;
            }
            if f.align() > 0 {
                put(xml, &mut o, b"<w:jc w:val=\"")?;
                put(xml, &mut o, DOCX_ALIGN[f.align() as usize])?;
                put(xml, &mut o, b"\"/>")?;
            }
            if ends_section {
                write_section(xml, &mut o, section_start)?;
            }
            put(xml, &mut o, b"</w:pPr>")?;
        }
        let para = (f.0 >> 4) & 3; // grassetto e corsivo della riga: RUN_B, RUN_I
        let mut da = at;
        let interi = pieces(line, at, runs, para);
        // Ogni pezzo si taglia anche dove comincia o finisce un commento.
        for (piece, k) in interi.flat_map(|(p, k)| {
            let i = p.as_ptr() as usize - line.as_ptr() as usize + at;
            pieces(p, i, c.at, 0).map(move |(q, _)| (q, k))
        }) {
            let n = if piece.is_empty() { aperto } else { di(da) };
            if n != aperto {
                if aperto > 0 {
                    comment_range(xml, &mut o, ids(aperto), false)?;
                }
                aperto = if n > 0 && !core::mem::replace(&mut detti[n as usize], true) { n } else { 0 };
                if aperto > 0 {
                    comment_range(xml, &mut o, ids(aperto), true)?;
                }
            }
            da += piece.len();
            put(xml, &mut o, b"<w:r>")?;
            if k != 0 {
                put(xml, &mut o, b"<w:rPr>")?;
                for (bit, tag) in [(RUN_B, b"<w:b/>".as_slice()), (RUN_I, b"<w:i/>"), (RUN_U, b"<w:u w:val=\"single\"/>")] {
                    if k & bit != 0 {
                        put(xml, &mut o, tag)?;
                    }
                }
                if let Some(c) = color_of(k, colors) {
                    put(xml, &mut o, b"<w:color w:val=\"")?;
                    put(xml, &mut o, &c)?;
                    put(xml, &mut o, b"\"/>")?;
                }
                put(xml, &mut o, b"</w:rPr>")?;
            }
            put(xml, &mut o, b"<w:t xml:space=\"preserve\">")?;
            esc(xml, &mut o, piece)?;
            put(xml, &mut o, b"</w:t></w:r>")?;
        }
        if aperto > 0 && di(at + line.len()) != aperto {
            comment_range(xml, &mut o, ids(aperto), false)?;
            aperto = 0;
        }
        put(xml, &mut o, b"</w:p>")?;
        at += line.len() + 1;
    }
    write_section(xml, &mut o, section_start)?;
    put(xml, &mut o, b"</w:body></w:document>")?;
    let (doc, resto) = xml.split_at_mut(o);
    let (mut ct, mut rel) = (DOCX_CT, DOCX_DOC_RELS);
    if !c.xml.is_empty() {
        let mut o = 0;
        put(resto, &mut o, DOCX_CT.strip_suffix(b"</Types>")?)?;
        put(resto, &mut o, COMMENTS_CT)?;
        let k = o;
        put(resto, &mut o, DOCX_DOC_RELS.strip_suffix(b"</Relationships>")?)?;
        put(resto, &mut o, COMMENTS_REL)?;
        (ct, rel) = (&resto[..k], &resto[k..o]);
    }
    let parti: [(&[u8], &[u8]); 6] = [(b"[Content_Types].xml", ct), (b"_rels/.rels", DOCX_RELS), (b"word/_rels/document.xml.rels", rel), (b"word/styles.xml", DOCX_STYLES), (b"word/document.xml", doc), (b"word/comments.xml", c.xml)];
    zip::write(&parti[..5 + !c.xml.is_empty() as usize], out).ok()
}

/// Legge `word/document.xml`. Ritorna (byte di testo, numero di righe); `fmts` riceve uno stile per
/// riga, `runs` (se basta) un segno per byte del testo.
pub fn read_docx_fmt(xml: &[u8], out: &mut [u8], fmts: &mut [u8], runs: &mut [u8]) -> Result<(usize, usize), Error> {
    read_docx_colors(xml, out, fmts, runs, &mut [])
}

/// Come `read_docx_fmt`; i colori delle parole vanno in `colors` (a zero prima), nel byte alto `1` se presi.
pub fn read_docx_colors(xml: &[u8], out: &mut [u8], fmts: &mut [u8], runs: &mut [u8], colors: &mut [u32]) -> Result<(usize, usize), Error> {
    read_docx_notes(xml, out, fmts, runs, colors, &mut [], &mut [0; 256])
}

/// Come `read_docx_colors`; `at` riceve per ogni byte il commento (il numero della prima frase + 1) e `of`, per ogni
/// frase, quello di cui fa parte: chi comincia sulle stesse parole risponde.
pub fn read_docx_notes(xml: &[u8], out: &mut [u8], fmts: &mut [u8], runs: &mut [u8], colors: &mut [u32], at: &mut [u8], of: &mut [u8; 256]) -> Result<(usize, usize), Error> {
    read_docx_opt(xml, out, fmts, runs, colors, at, of).ok_or(Error::Corrupt)
}

/// Segna `k` sui byte `a..b` del testo letto.
fn mark(runs: &mut [u8], a: usize, b: usize, k: u8) {
    let n = runs.len();
    runs[a.min(n)..b.min(n)].fill(k);
}

fn read_docx_opt(xml: &[u8], out: &mut [u8], fmts: &mut [u8], runs: &mut [u8], colors: &mut [u32], at: &mut [u8], of: &mut [u8; 256]) -> Option<(usize, usize)> {
    // Il commento aperto e da quale byte.
    let (mut comment, mut from) = (0u8, 0);
    let (mut o, mut i, mut line, mut paras, mut run) = (0usize, 0usize, 0usize, 0usize, 0u8);
    let (mut in_t, mut in_run, mut in_paragraph, mut in_properties) = (false, false, false, false);
    let mut section_start = 0usize;
    let mut pending_section = false;
    let mut in_section = false;
    let mut section_kind = BreakBefore::SectionNext;
    *fmts.first_mut()? = 0;
    while i < xml.len() {
        if xml[i] != b'<' {
            let next = i + xml[i..].iter().position(|&b| b == b'<').unwrap_or(xml.len() - i);
            if in_t {
                let a = o;
                text(&xml[i..next], out, &mut o)?;
                mark(runs, a, o, run);
                mark(at, a, o, comment);
            }
            i = next;
            continue;
        }
        let (name, close, selfclose, next) = tag(xml, i)?;
        let t = &xml[i..next];
        match name {
            b"w:commentRangeStart" | b"w:commentRangeEnd" => {
                let id = attr(t, b"w:id=\"").and_then(|s| core::str::from_utf8(s).ok()?.parse::<u8>().ok());
                let Some(n) = id.and_then(|n| n.checked_add(1)) else { i = next; continue };
                if name == b"w:commentRangeEnd" {
                    if n == comment { comment = 0; }
                } else if comment > 0 && from == o {
                    of[n as usize] = comment;
                } else {
                    (comment, from, of[n as usize]) = (n, o, n);
                }
            }
            // `<w:p/>` (anche con attributi, come Word) è un paragrafo vuoto.
            b"w:p" if !close => {
                if paras > 0 {
                    new_line(out, &mut o, fmts, &mut line, false)?;
                }
                paras += 1;
                in_paragraph = !selfclose;
                if pending_section {
                    section_start = line;
                    pending_section = false;
                    *fmts.get_mut(line)? |= BreakBefore::SectionNext as u8;
                }
            }
            b"w:p" if close => in_paragraph = false,
            b"w:pPr" => in_properties = !close && !selfclose,
            b"w:pageBreakBefore" if in_properties && !close && !pending_section => {
                if !matches!(attr(t, b"w:val=\""), Some(b"0") | Some(b"false") | Some(b"off")) {
                    let f = fmts.get_mut(line)?;
                    if !Fmt(*f).break_before().section() { *f |= BreakBefore::Page as u8; }
                }
            }
            b"w:sectPr" if !close && (in_properties || !in_paragraph) => {
                in_section = !selfclose;
                section_kind = BreakBefore::SectionNext;
                if selfclose && in_properties { pending_section = true; }
            }
            b"w:type" if in_section && !close => {
                section_kind = match attr(t, b"w:val=\"") {
                    Some(b"continuous") => BreakBefore::SectionContinuous,
                    Some(b"nextPage") | None => BreakBefore::SectionNext,
                    // Non interpretare odd/even/nextColumn come un altro tipo.
                    _ => return None,
                }
            }
            b"w:sectPr" if close && in_section => {
                if section_start > 0 {
                    let f = fmts.get_mut(section_start)?;
                    *f = Fmt(*f).with_break(section_kind).0;
                }
                in_section = false;
                pending_section = in_properties;
            }
            b"w:r" => {
                in_run = !close;
                run = 0;
            }
            b"w:t" if !selfclose => in_t = !close,
            b"w:tab" => push(out, &mut o, b'\t')?,
            b"w:br" if !close => {
                new_line(out, &mut o, fmts, &mut line, true)?;
                if attr(t, b"w:type=\"") == Some(b"page") { *fmts.get_mut(line)? |= BreakBefore::Page as u8; }
            }
            b"w:pStyle" => {
                let v = attr(t, b"w:val=\"").unwrap_or(b"");
                let h = match v {
                    b"Heading1" | b"Title" => 1,
                    b"Heading2" => 2,
                    b"Heading3" => 3,
                    _ => 0,
                };
                if h > 0 {
                    let f = fmts.get_mut(line)?;
                    *f = (*f & !HEAD) | h;
                }
            }
            b"w:jc" => {
                let v = attr(t, b"w:val=\"").unwrap_or(b"");
                let a = match v {
                    b"center" => CENTER,
                    b"right" | b"end" => RIGHT,
                    b"both" | b"distribute" => JUSTIFY,
                    _ => LEFT,
                };
                let f = fmts.get_mut(line)?;
                *f = (*f & !(3 << 2)) | (a << 2);
            }
            b"w:color" if in_run && !close => run = run & !RUN_C | color_run(attr(t, b"w:val=\""), colors),
            b"w:b" | b"w:i" | b"w:u" if in_run && !close => {
                if !matches!(attr(t, b"w:val=\""), Some(b"0") | Some(b"false") | Some(b"none")) {
                    run |= match name {
                        b"w:b" => RUN_B,
                        b"w:i" => RUN_I,
                        _ => RUN_U,
                    };
                }
            }
            _ => {}
        }
        i = next;
    }
    Some((o, line + 1))
}

/// Va a capo nel testo di output. `keep` copia lo stile della riga precedente (per `w:br` e `text:line-break`).
fn new_line(out: &mut [u8], o: &mut usize, fmts: &mut [u8], line: &mut usize, keep: bool) -> Option<()> {
    push(out, o, b'\n')?;
    let prev = fmt_at(fmts, *line);
    *line += 1;
    *fmts.get_mut(*line)? = if keep { prev & MASK } else { 0 };
    Some(())
}

// ---------- ODT ----------

const ODT_HEAD: &[u8] = b"<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-content xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" office:version=\"1.2\"><office:automatic-styles>";
const ODT_TAIL: &[u8] = b"</office:text></office:body></office:document-content>";
const ODT_MANIFEST: &[u8] = b"<?xml version=\"1.0\" encoding=\"UTF-8\"?><manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.2\"><manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"application/vnd.oasis.opendocument.text\"/><manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/></manifest:manifest>";

/// Scrive `text` con `fmts` e `runs` come odt. Ogni combinazione di stile diventa uno stile automatico
/// `Haiku<n>`, ogni segno di carattere uno stile di testo `HaikuT<n>`.
pub fn write_odt_fmt(text: &[u8], fmts: &[u8], runs: &[u8], xml: &mut [u8], out: &mut [u8]) -> Result<usize, Error> {
    write_odt_colors(text, fmts, runs, &[], xml, out)
}

/// Come `write_odt_fmt`, coi colori dei segni.
pub fn write_odt_colors(text: &[u8], fmts: &[u8], runs: &[u8], colors: &[u32], xml: &mut [u8], out: &mut [u8]) -> Result<usize, Error> {
    write_odt_notes(text, fmts, runs, colors, &[], &[], xml, out)
}

/// Come `write_odt_colors`, coi commenti: `at` dice per ogni byte del testo quale, da 1 (0 = nessuno); `notes` per
/// ognuno l'XML che lo apre (`office:annotation`) e quello che lo chiude (`office:annotation-end`).
#[allow(clippy::too_many_arguments)]
pub fn write_odt_notes(text: &[u8], fmts: &[u8], runs: &[u8], colors: &[u32], at: &[u8], notes: &[(&[u8], &[u8])], xml: &mut [u8], out: &mut [u8]) -> Result<usize, Error> {
    check(text)?;
    let count = text.iter().filter(|&&b| b == b'\n').count() + 1;
    if fmts.iter().take(count).any(|&f| Fmt(f).break_before().section()) {
        return Err(Error::UnsupportedLayout);
    }
    write_odt_opt(text, fmts, runs, colors, (at, notes), xml, out).ok_or(Error::BufferTooSmall)
}

/// Proprietà ODT di un segno di carattere.
fn odt_run(xml: &mut [u8], o: &mut usize, k: u8, colors: &[u32]) -> Option<()> {
    for (bit, p) in [(RUN_B, b" fo:font-weight=\"bold\"".as_slice()), (RUN_I, b" fo:font-style=\"italic\""), (RUN_U, b" style:text-underline-style=\"solid\" style:text-underline-width=\"auto\" style:text-underline-color=\"font-color\"")] {
        if k & bit != 0 {
            put(xml, o, p)?;
        }
    }
    if let Some(c) = color_of(k, colors) {
        put(xml, o, b" fo:color=\"#")?;
        put(xml, o, &c)?;
        put(xml, o, b"\"")?;
    }
    Some(())
}

fn write_odt_opt(text: &[u8], fmts: &[u8], runs: &[u8], colors: &[u32], notes: Notes, xml: &mut [u8], out: &mut [u8]) -> Option<usize> {
    let count = text.iter().filter(|&&b| b == b'\n').count() + 1;
    let mut used = [false; 128];
    for i in 0..count {
        used[fmt_at(fmts, i) as usize] = true;
    }
    let mut o = 0;
    put(xml, &mut o, ODT_HEAD)?;
    for c in 1..128u8 {
        if !used[c as usize] {
            continue;
        }
        let (h, a, b, it) = (c & HEAD, (c >> 2) & 3, c & BOLD != 0, c & ITALIC != 0);
        put(xml, &mut o, b"<style:style style:name=\"Haiku")?;
        num(xml, &mut o, c)?;
        put(xml, &mut o, b"\" style:family=\"paragraph\"><style:paragraph-properties")?;
        if a > 0 {
            put(xml, &mut o, b" fo:text-align=\"")?;
            put(xml, &mut o, ODT_ALIGN[a as usize])?;
            put(xml, &mut o, b"\"")?;
        }
        if Fmt(c).break_before() == BreakBefore::Page {
            put(xml, &mut o, b" fo:break-before=\"page\"")?;
        }
        put(xml, &mut o, b"/><style:text-properties")?;
        if h > 0 {
            put(xml, &mut o, b" fo:font-size=\"")?;
            put(xml, &mut o, ODT_SIZE[h as usize])?;
            put(xml, &mut o, b"\" fo:font-weight=\"bold\"")?;
        }
        if b && h == 0 {
            put(xml, &mut o, b" fo:font-weight=\"bold\"")?;
        }
        if it {
            put(xml, &mut o, b" fo:font-style=\"italic\"")?;
        }
        put(xml, &mut o, b"/></style:style>")?;
    }
    let mut segni = [false; 256];
    runs.iter().take(text.len()).for_each(|&r| segni[r as usize] = true);
    for k in 1..=255u8 {
        if segni[k as usize] {
            put(xml, &mut o, b"<style:style style:name=\"HaikuT")?;
            num(xml, &mut o, k)?;
            put(xml, &mut o, b"\" style:family=\"text\"><style:text-properties")?;
            odt_run(xml, &mut o, k, colors)?;
            put(xml, &mut o, b"/></style:style>")?;
        }
    }
    put(xml, &mut o, b"</office:automatic-styles><office:body><office:text>")?;
    let (mut at, mut open) = (0, 0);
    for (i, line) in text.split(|&b| b == b'\n').enumerate() {
        let f = fmt_at(fmts, i);
        let c = f;
        if f & HEAD > 0 {
            put(xml, &mut o, b"<text:h text:style-name=\"Haiku")?;
            num(xml, &mut o, c)?;
            put(xml, &mut o, b"\" text:outline-level=\"")?;
            push(xml, &mut o, b'0' + (f & HEAD))?;
            put(xml, &mut o, b"\">")?;
            spans(xml, &mut o, line, at, runs, notes, &mut open)?;
            put(xml, &mut o, b"</text:h>")?;
        } else if c == 0 {
            put(xml, &mut o, b"<text:p>")?;
            spans(xml, &mut o, line, at, runs, notes, &mut open)?;
            put(xml, &mut o, b"</text:p>")?;
        } else {
            put(xml, &mut o, b"<text:p text:style-name=\"Haiku")?;
            num(xml, &mut o, c)?;
            put(xml, &mut o, b"\">")?;
            spans(xml, &mut o, line, at, runs, notes, &mut open)?;
            put(xml, &mut o, b"</text:p>")?;
        }
        at += line.len() + 1;
    }
    put(xml, &mut o, ODT_TAIL)?;
    zip::write(&[(b"mimetype", b"application/vnd.oasis.opendocument.text"), (b"META-INF/manifest.xml", ODT_MANIFEST), (b"content.xml", &xml[..o])], out).ok()
}

/// I commenti di `write_odt_notes`.
type Notes<'a> = (&'a [u8], &'a [(&'a [u8], &'a [u8])]);

/// Testo di una riga con i pezzi segnati dentro `text:span`, tagliati anche dove comincia o finisce un commento; `open`
/// è quello aperto, che può passare alla riga dopo.
fn spans(xml: &mut [u8], o: &mut usize, line: &[u8], at: usize, runs: &[u8], (whose, notes): Notes, open: &mut u8) -> Option<()> {
    let note = |i: usize| whose.get(i).copied().unwrap_or(0);
    let tag_of = |n: u8| notes.get((n as usize).wrapping_sub(1)).copied().unwrap_or_default();
    let mut i = at;
    for (piece, k) in pieces(line, at, runs, 0) {
        let mut rest = piece;
        while !rest.is_empty() {
            let n = note(i);
            if n != *open {
                put(xml, o, tag_of(*open).1)?;
                put(xml, o, tag_of(n).0)?;
                *open = n;
            }
            let l = (1..rest.len()).find(|&l| note(i + l) != n).unwrap_or(rest.len());
            if k == 0 {
                esc(xml, o, &rest[..l])?;
            } else {
                put(xml, o, b"<text:span text:style-name=\"HaikuT")?;
                num(xml, o, k)?;
                put(xml, o, b"\">")?;
                esc(xml, o, &rest[..l])?;
                put(xml, o, b"</text:span>")?;
            }
            (rest, i) = (&rest[l..], i + l);
        }
    }
    // Finisce con la riga se l'a capo non è suo.
    if *open > 0 && note(i) != *open {
        put(xml, o, tag_of(*open).1)?;
        *open = 0;
    }
    Some(())
}

/// Legge `content.xml`. Ritorna (byte di testo, numero di righe); `fmts` riceve uno stile per riga,
/// `runs` (se basta) un segno per byte del testo.
pub fn read_odt_fmt(xml: &[u8], out: &mut [u8], fmts: &mut [u8], runs: &mut [u8]) -> Result<(usize, usize), Error> {
    read_odt_colors(xml, out, fmts, runs, &mut [])
}

/// Come `read_odt_fmt`, coi colori come in `read_docx_colors`.
pub fn read_odt_colors(xml: &[u8], out: &mut [u8], fmts: &mut [u8], runs: &mut [u8], colors: &mut [u32]) -> Result<(usize, usize), Error> {
    read_odt_notes(xml, out, fmts, runs, colors, |_, _, _| {})
}

/// Come `read_odt_colors`; `f` riceve ogni commento, dove comincia nel testo, col suo nome e chi, quando, che cosa, e
/// poi di nuovo il nome (senza il resto) dove finisce, se è su un tratto.
pub fn read_odt_notes(xml: &[u8], out: &mut [u8], fmts: &mut [u8], runs: &mut [u8], colors: &mut [u32], f: impl FnMut(&[u8], usize, Option<[&str; 3]>)) -> Result<(usize, usize), Error> {
    read_odt_opt(xml, out, fmts, runs, colors, f).ok_or(Error::Corrupt)
}

/// Una frase di commento, da `office:annotation` fino alla sua fine: (chi, quando, che cosa) in `buf`, e dove finisce.
fn annotation<'a>(xml: &[u8], mut i: usize, buf: &'a mut [u8]) -> Option<([&'a str; 3], usize)> {
    // Dove va il testo che si incontra: 1 chi, 2 quando, 3 che cosa (che può venire solo dopo).
    let (mut o, mut to, mut ends, mut paras) = (0, 0, [0; 2], 0);
    loop {
        if xml.get(i)? != &b'<' {
            let next = i + xml[i..].iter().position(|&b| b == b'<')?;
            if to > 0 {
                text(&xml[i..next], buf, &mut o)?;
            }
            i = next;
            continue;
        }
        let (name, close, selfclose, next) = tag(xml, i)?;
        i = next;
        match name {
            b"office:annotation" if close => break,
            b"dc:creator" | b"dc:date" => {
                to = if close || selfclose { 0 } else { 1 };
                // Quel che non c'è resta vuoto.
                if close && name == b"dc:creator" {
                    ends = [o, o];
                } else if close {
                    ends[1] = o;
                }
            }
            b"text:p" => {
                if !close {
                    if paras > 0 {
                        push(buf, &mut o, b'\n')?;
                    }
                    paras += 1;
                }
                to = (!close && !selfclose) as u8;
            }
            b"text:s" if to > 0 => push(buf, &mut o, b' ')?,
            b"text:line-break" if to > 0 => push(buf, &mut o, b'\n')?,
            _ => {}
        }
    }
    let s = core::str::from_utf8(&buf[..o]).ok()?;
    Some(([&s[..ends[0]], &s[ends[0]..ends[1]], &s[ends[1]..]], i))
}

/// Stili di testo automatici (nome, segno), di Writer o di questo modulo; al massimo 64.
fn text_styles<'a>(xml: &'a [u8], colors: &mut [u32]) -> [(&'a [u8], u8); 64] {
    let mut v: [(&[u8], u8); 64] = [(b"", 0); 64];
    let (mut n, mut i, mut cur) = (0, 0, None);
    while let Some(p) = xml[i..].iter().position(|&b| b == b'<') {
        let Some((name, close, _, next)) = tag(xml, i + p) else { break };
        let t = &xml[i + p..next];
        match name {
            b"style:style" if !close => cur = (attr(t, b"style:family=\"") == Some(b"text")).then(|| attr(t, b"style:name=\"")).flatten(),
            b"style:text-properties" if n < 64 => {
                if let Some(s) = cur.take() {
                    let on = |k: &[u8], no: &[u8]| attr(t, k).is_some_and(|x| x != no);
                    let k = on(b"fo:font-weight=\"", b"normal") as u8 * RUN_B
                        | on(b"fo:font-style=\"", b"normal") as u8 * RUN_I
                        | on(b"style:text-underline-style=\"", b"none") as u8 * RUN_U
                        | color_run(attr(t, b"fo:color=\"").and_then(|c| c.strip_prefix(b"#")), colors);
                    v[n] = (s, k);
                    n += 1;
                }
            }
            b"office:body" => break,
            _ => {}
        }
        i = next;
    }
    v
}

fn read_odt_opt(xml: &[u8], out: &mut [u8], fmts: &mut [u8], runs: &mut [u8], colors: &mut [u32], mut f: impl FnMut(&[u8], usize, Option<[&str; 3]>)) -> Option<(usize, usize)> {
    let (mut o, mut i, mut line, mut paras, mut depth) = (0usize, 0usize, 0usize, 0usize, 0usize);
    let styles = text_styles(xml, colors);
    // Segni degli span aperti (al massimo 8 annidati).
    let (mut stack, mut sp) = ([0u8; 8], 0usize);
    while i < xml.len() {
        if xml[i] != b'<' {
            let next = i + xml[i..].iter().position(|&b| b == b'<').unwrap_or(xml.len() - i);
            if depth > 0 {
                let a = o;
                text(&xml[i..next], out, &mut o)?;
                mark(runs, a, o, if sp > 0 { stack[sp - 1] } else { 0 });
            }
            i = next;
            continue;
        }
        let (name, close, selfclose, next) = tag(xml, i)?;
        let t = &xml[i..next];
        match name {
            b"text:span" if !close && !selfclose && sp < 8 => {
                let s = attr(t, b"text:style-name=\"").unwrap_or(b"");
                let up = if sp > 0 { stack[sp - 1] } else { 0 };
                let k = styles.iter().find(|(n, _)| !n.is_empty() && *n == s).map_or(0, |x| x.1);
                stack[sp] = if k & RUN_C > 0 { up & !RUN_C } else { up } | k;
                sp += 1;
            }
            b"text:span" if close => sp = sp.saturating_sub(1),
            b"text:p" | b"text:h" if !close => {
                if paras > 0 {
                    new_line(out, &mut o, fmts, &mut line, false)?;
                }
                paras += 1;
                let mut f = attr(t, b"text:style-name=\"").and_then(|s| s.strip_prefix(b"Haiku")).and_then(parse_num).unwrap_or(0) & 0x7F;
                if name == b"text:h" {
                    let lvl = attr(t, b"text:outline-level=\"").and_then(parse_num).unwrap_or(1).clamp(1, 3);
                    f = (f & !HEAD) | lvl;
                }
                *fmts.get_mut(line)? = f;
                if !selfclose {
                    depth += 1;
                }
            }
            b"text:p" | b"text:h" if close => depth = depth.saturating_sub(1),
            b"text:s" if depth > 0 => {
                let n = attr(t, b"text:c=\"").and_then(parse_num).unwrap_or(1);
                for _ in 0..n {
                    push(out, &mut o, b' ')?;
                }
            }
            // Il testo del commento non è del documento: passa per il fondo di `out`.
            b"office:annotation" if !close && !selfclose => {
                let (d, fine) = annotation(xml, next, out.get_mut(o..)?)?;
                f(attr(t, b"office:name=\"").unwrap_or(b""), o, Some(d));
                i = fine;
                continue;
            }
            b"office:annotation-end" => f(attr(t, b"office:name=\"").unwrap_or(b""), o, None),
            b"text:tab" if depth > 0 => push(out, &mut o, b'\t')?,
            b"text:line-break" if depth > 0 => new_line(out, &mut o, fmts, &mut line, true)?,
            _ => {}
        }
        i = next;
    }
    Some((o, line + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: &[u8] = b"Titolo\nCentro grassetto\ncorsivo\nRiga";

    fn fmts() -> [u8; 5] {
        [Fmt::new(1, LEFT, false, false).0, Fmt::new(0, CENTER, true, false).0, Fmt::new(0, LEFT, false, true).0, 0, 0]
    }

    #[test]
    fn docx_preserva_pagine_e_inizi_delle_sezioni() {
        let kinds = [BreakBefore::None, BreakBefore::Page, BreakBefore::SectionContinuous, BreakBefore::SectionNext];
        let f = kinds.map(|kind| Fmt(0).with_break(kind).0);
        let mut xml = [0; 16384];
        let mut zip_bytes = [0; 32768];
        let n = write_docx_fmt(T, &f, &[], &mut xml, &mut zip_bytes).unwrap();
        let d = zip::extract(&zip_bytes[..n], b"word/document.xml", &mut xml).unwrap();
        let x = core::str::from_utf8(&xml[..d]).unwrap();
        assert_eq!(x.matches("<w:sectPr>").count(), 3);
        assert!(x.contains("<w:pageBreakBefore/>"));
        assert!(x.contains("<w:type w:val=\"continuous\"/></w:sectPr></w:pPr><w:r><w:t xml:space=\"preserve\">corsivo"));
        let mut text = [0; 128];
        let mut parsed = [0; 8];
        let (n, lines) = read_docx_fmt(&xml[..d], &mut text, &mut parsed, &mut []).unwrap();
        assert_eq!(&text[..n], T);
        assert_eq!(lines, 4);
        assert_eq!(&parsed[..lines], &f);
    }

    #[test]
    fn odt_pagina_preservata_e_sezioni_rifiutate() {
        let mut xml = [0; 16384];
        let mut z = [0; 32768];
        let mut f = fmts();
        f[1] |= BreakBefore::SectionNext as u8;
        assert_eq!(write_odt_fmt(T, &f, &[], &mut xml, &mut z), Err(Error::UnsupportedLayout));
        f[1] = Fmt(f[1]).with_break(BreakBefore::Page).0;
        let n = write_odt_fmt(T, &f, &[], &mut xml, &mut z).unwrap();
        let d = zip::extract(&z[..n], b"content.xml", &mut xml).unwrap();
        assert!(core::str::from_utf8(&xml[..d]).unwrap().contains("fo:break-before=\"page\""));
        let mut text = [0; 128];
        let mut parsed = [0; 8];
        let (n, lines) = read_odt_fmt(&xml[..d], &mut text, &mut parsed, &mut []).unwrap();
        assert_eq!(&text[..n], T);
        assert_eq!(&parsed[..lines], &f[..4]);
    }

    #[test]
    fn docx_andata_e_ritorno() {
        let f = fmts();
        let mut xml = [0u8; 4096];
        let mut z = [0u8; 8192];
        let n = write_docx_fmt(T, &f, &[], &mut xml, &mut z).unwrap();
        let mut doc = [0u8; 4096];
        let d = zip::extract(&z[..n], b"word/document.xml", &mut doc).unwrap();
        let mut out = [0u8; 128];
        let mut fm = [0u8; 8];
        let mut runs = [0u8; 128];
        let (k, lines) = read_docx_fmt(&doc[..d], &mut out, &mut fm, &mut runs).unwrap();
        assert_eq!(&out[..k], T);
        assert_eq!(lines, 4);
        // Grassetto e corsivo della riga tornano come segni sulle parole.
        assert_eq!(fm[..3], [f[0], f[1] & !BOLD, f[2] & !ITALIC]);
        assert_eq!((runs[7], runs[24], runs[0]), (RUN_B, RUN_I, 0));
    }

    #[test]
    fn odt_andata_e_ritorno() {
        let f = fmts();
        let mut xml = [0u8; 4096];
        let mut z = [0u8; 8192];
        let n = write_odt_fmt(T, &f, &[], &mut xml, &mut z).unwrap();
        let mut doc = [0u8; 4096];
        let d = zip::extract(&z[..n], b"content.xml", &mut doc).unwrap();
        let mut out = [0u8; 128];
        let mut fm = [0u8; 8];
        let (k, lines) = read_odt_fmt(&doc[..d], &mut out, &mut fm, &mut []).unwrap();
        assert_eq!(&out[..k], T);
        assert_eq!(lines, 4);
        assert_eq!(&fm[..3], &f[..3]);
    }

    #[test]
    fn escape_e_righe_vuote() {
        let mut xml = [0u8; 4096];
        let mut z = [0u8; 8192];
        let s = "a & <b>\n\nè".as_bytes();
        let n = write_docx_fmt(s, &[], &[], &mut xml, &mut z).unwrap();
        let mut doc = [0u8; 4096];
        let d = zip::extract(&z[..n], b"word/document.xml", &mut doc).unwrap();
        let mut out = [0u8; 64];
        let mut fm = [0u8; 8];
        let (k, lines) = read_docx_fmt(&doc[..d], &mut out, &mut fm, &mut []).unwrap();
        assert_eq!(&out[..k], s);
        assert_eq!(lines, 3);
    }

    #[test]
    fn colori_andata_e_ritorno() {
        let t = b"uno due tre";
        let mut r = [0u8; 11];
        r[..3].fill(1 << 3);
        r[4..7].fill(2 << 3 | RUN_B);
        for odt in [false, true] {
            let (mut xml, mut z, mut doc) = ([0u8; 8192], [0u8; 16384], [0u8; 8192]);
            let c = [0xC03A20, 0x2B6FD8];
            let n = if odt { write_odt_colors(t, &[], &r, &c, &mut xml, &mut z) } else { write_docx_colors(t, &[], &r, &c, &mut xml, &mut z) }.unwrap();
            let d = zip::extract(&z[..n], if odt { b"content.xml".as_slice() } else { b"word/document.xml" }, &mut doc).unwrap();
            let (mut out, mut fm, mut back, mut col) = ([0u8; 64], [0u8; 4], [0u8; 64], [0u32; 31]);
            let (k, _) = if odt { read_odt_colors(&doc[..d], &mut out, &mut fm, &mut back, &mut col) } else { read_docx_colors(&doc[..d], &mut out, &mut fm, &mut back, &mut col) }.unwrap();
            assert_eq!((&back[..k], &col[..3]), (&r[..], &[0x1C03A20, 0x12B6FD8, 0][..]), "odt {odt}");
        }
    }

    #[test]
    fn parole_in_grassetto_corsivo_e_sottolineate_andata_e_ritorno() {
        let t = b"uno due tre\nquattro";
        let mut r = [0u8; 19];
        r[4..7].fill(RUN_B);
        r[8..11].fill(RUN_I | RUN_U);
        r[12..15].fill(RUN_U);
        for odt in [false, true] {
            let (mut xml, mut z, mut doc) = ([0u8; 8192], [0u8; 16384], [0u8; 8192]);
            let n = if odt { write_odt_fmt(t, &[], &r, &mut xml, &mut z) } else { write_docx_fmt(t, &[], &r, &mut xml, &mut z) }.unwrap();
            let d = zip::extract(&z[..n], if odt { b"content.xml".as_slice() } else { b"word/document.xml" }, &mut doc).unwrap();
            let (mut out, mut fm, mut back) = ([0u8; 64], [0u8; 4], [0u8; 64]);
            let (k, lines) = if odt { read_odt_fmt(&doc[..d], &mut out, &mut fm, &mut back) } else { read_docx_fmt(&doc[..d], &mut out, &mut fm, &mut back) }.unwrap();
            assert_eq!((&out[..k], lines), (t.as_slice(), 2));
            assert_eq!(&back[..k], &r[..k], "odt {odt}");
        }
    }

    #[test]
    fn fmt_campi() {
        let f = Fmt::new(9, RIGHT, true, false);
        assert_eq!((f.heading(), f.align(), f.bold(), f.italic()), (3, RIGHT, true, false));
    }
}

#[cfg(test)]
mod tests_libreoffice {
    use super::*;

    /// Fixture creata da LibreOffice da HTML (`<h1>`, `<p align=center><b>`, `<i>`).
    #[test]
    fn docx_di_libreoffice_titoli_e_stili() {
        let mut doc = [0u8; 8192];
        let d = zip::extract(include_bytes!("../tests/fixtures/rich.docx"), b"word/document.xml", &mut doc).unwrap();
        let mut out = [0u8; 256];
        let mut fm = [0u8; 16];
        let mut runs = [0u8; 256];
        let (k, _) = read_docx_fmt(&doc[..d], &mut out, &mut fm, &mut runs).unwrap();
        assert!(out[..k].starts_with(b"Titolo\nCentro grassetto\ncorsivo"));
        assert_eq!(Fmt(fm[0]).heading(), 1);
        assert_eq!(Fmt(fm[1]).align(), CENTER);
        // Grassetto e corsivo ora sono sulle parole (runs), non sulla riga.
        assert_eq!(runs[7] & RUN_B, RUN_B);
        assert_eq!(runs[24] & RUN_I, RUN_I);
        assert_eq!(runs[0], 0);
    }

    #[test]
    /// Writer salva i titoli come `text:p` con stile `P1` (outline in styles.xml): non ancora letti, da fare.
    fn odt_di_libreoffice_testo() {
        let mut doc = [0u8; 8192];
        let d = zip::extract(include_bytes!("../tests/fixtures/rich.odt"), b"content.xml", &mut doc).unwrap();
        let mut out = [0u8; 256];
        let mut fm = [0u8; 16];
        let mut runs = [0u8; 256];
        let (k, _) = read_odt_fmt(&doc[..d], &mut out, &mut fm, &mut runs).unwrap();
        assert!(out[..k].starts_with(b"Titolo\nCentro grassetto\ncorsivo"));
        // Gli stili di testo automatici di Writer (T1, T2...) diventano segni sulle parole.
        assert_eq!(runs[7] & RUN_B, RUN_B);
        assert_eq!(runs[24] & RUN_I, RUN_I);
    }

    #[test]
    fn i_commenti_vanno_in_writer_e_tornano() {
        let t = "Il preventivo è pronto.\nSi parte lunedì.".as_bytes();
        let (mut at, mut runs) = ([0u8; 64], [0u8; 64]);
        // Il primo prende «preventivo», mezzo in grassetto; il secondo passa da una riga all'altra.
        at[3..13].fill(1);
        runs[8..13].fill(RUN_B);
        at[17..27].fill(2);
        let una = "<office:annotation office:name=\"a\"><dc:creator>Anna &amp; C.</dc:creator><dc:date>2026-12-28T01:48:00</dc:date><text:p>Quanto?</text:p><text:p>Sette</text:p></office:annotation>";
        let due = "<office:annotation office:name=\"b\"><dc:creator>Ivan</dc:creator><text:p>Ok</text:p></office:annotation>";
        let note = [(una.as_bytes(), b"<office:annotation-end office:name=\"a\"/>".as_slice()), (due.as_bytes(), b"<office:annotation-end office:name=\"b\"/>")];
        let (mut xml, mut z) = ([0u8; 8192], [0u8; 8192]);
        let n = write_odt_notes(t, &[], &runs, &[], &at, &note, &mut xml, &mut z).unwrap();
        let d = zip::extract(&z[..n], b"content.xml", &mut xml).unwrap();
        let (mut out, mut f, mut r, mut k) = ([0u8; 256], [0u8; 8], [0u8; 64], 0);
        let attesi = [("a", 3, Some(["Anna & C.", "2026-12-28T01:48:00", "Quanto?\nSette"])), ("a", 13, None), ("b", 17, Some(["Ivan", "", "Ok"])), ("b", 27, None)];
        let (n, righe) = read_odt_notes(&xml[..d], &mut out, &mut f, &mut r, &mut [], |nome, dove, d| {
            assert_eq!((core::str::from_utf8(nome).unwrap(), dove, d), attesi[k]);
            k += 1;
        }).unwrap();
        assert_eq!((k, righe, &out[..n], &r[..n]), (4, 2, t, &runs[..n]));
    }

    #[test]
    fn i_commenti_vanno_in_word_e_tornano() {
        let t = "La sala & il\nlaboratorio, poi basta".as_bytes();
        // Il primo commento passa da un paragrafo all'altro e ha una risposta; il secondo è di una parola.
        let mut at = [0u8; 64];
        at[3..24].fill(1);
        at[31..].fill(2);
        let (mut c, mut o) = ([0u8; 4096], 0);
        for (i, (chi, s)) in [("Anna \"B\"", "Più <grande>\nper due?"), ("Ivan", "Sì"), ("Ivan", "Fine")].into_iter().enumerate() {
            o = write_comment(&mut c, o, i as u16, chi, "2026-12-22T10:30:00", Some(s)).unwrap();
        }
        o = write_comment(&mut c, o, 0, "", "", None).unwrap();
        let com = Comments { at: &at[..t.len()], ids: &[(0, 2), (2, 1)], xml: &c[..o] };
        let (mut xml, mut z) = ([0u8; 32768], [0u8; 32768]);
        let n = write_docx_notes(t, &[], &[], &[], &com, &mut xml, &mut z).unwrap();
        let (mut doc, mut out, mut fm, mut di, mut of) = ([0u8; 32768], [0u8; 256], [0u8; 8], [0u8; 256], [0u8; 256]);
        let d = zip::extract(&z[..n], b"word/document.xml", &mut doc).unwrap();
        let (k, _) = read_docx_notes(&doc[..d], &mut out, &mut fm, &mut [], &mut [], &mut di, &mut of).unwrap();
        assert_eq!(&out[..k], t);
        // L'a capo in mezzo non ha lettere: non si guarda.
        for i in (0..k).filter(|&i| t[i] != b'\n') {
            assert_eq!(di[i], [0, 1, 3][at[i] as usize], "{i}");
        }
        assert_eq!(&of[1..4], &[1, 1, 3], "la risposta sta col primo");
        let d = zip::extract(&z[..n], b"word/comments.xml", &mut doc).unwrap();
        let mut v = 0;
        read_comments(&doc[..d], &mut out, |n, chi, quando, s| {
            assert_eq!((n, quando), (v, "2026-12-22T10:30:00"));
            assert_eq!((chi, s), [("Anna B", "Più <grande>\nper due?"), ("Ivan", "Sì"), ("Ivan", "Fine")][v as usize]);
            v += 1;
        }).unwrap();
        assert_eq!(v, 3);
        let ct = zip::extract(&z[..n], b"[Content_Types].xml", &mut doc).unwrap();
        assert!(core::str::from_utf8(&doc[..ct]).unwrap().contains("/word/comments.xml"));
    }
}
