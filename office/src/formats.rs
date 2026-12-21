//! Lettura e scrittura del testo di docx (Word) e odt (OpenDocument). Solo `core`.
//! Lettura: solo il testo dei paragrafi, a capo LF. Stili, tabelle e immagini si perdono.
//! Scrittura: un documento minimo con paragrafi di solo testo.

use crate::text::Error;
use crate::zip;

/// Testo v1: UTF-8 valido, senza byte di controllo XML (sono ammessi solo TAB e LF).
/// CR è rifiutato: XML lo normalizza a LF e il testo non farebbe il giro intero.
pub(crate) fn check(text: &[u8]) -> Result<(), Error> {
    core::str::from_utf8(text).map_err(|_| Error::InvalidChar)?;
    if text.iter().any(|&b| b < 0x20 && b != b'\t' && b != b'\n') {
        return Err(Error::InvalidChar);
    }
    Ok(())
}

pub(crate) fn tag(x: &[u8], i: usize) -> Option<(&[u8], bool, bool, usize)> {
    let j = i + x.get(i..)?.iter().position(|&b| b == b'>')?;
    let inner = &x[i + 1..j];
    let close = inner.first() == Some(&b'/');
    let selfclose = inner.last() == Some(&b'/');
    let body = if close { &inner[1..] } else { inner };
    let end = body.iter().position(|&b| b == b' ' || b == b'/' || b == b'\n' || b == b'\t').unwrap_or(body.len());
    Some((&body[..end], close, selfclose, j + 1))
}

pub(crate) fn push(out: &mut [u8], o: &mut usize, b: u8) -> Option<()> {
    *out.get_mut(*o)? = b;
    *o += 1;
    Some(())
}

/// Finestra in cui cercare il ';' di un'entità (un'entità numerica UTF-8 sta in 10 byte).
const ENT_MAX: usize = 16;

/// Copia il testo di un nodo, decodificando le entità XML e `&#NNN;` / `&#xHH;` in UTF-8.
/// Un '&' senza entità valida resta testo; un'entità sconosciuta si copia com'è.
pub(crate) fn text(src: &[u8], out: &mut [u8], o: &mut usize) -> Option<()> {
    let mut i = 0;
    while i < src.len() {
        if src[i] == b'&' {
            if let Some((c, len)) = entity(&src[i..]) {
                let mut buf = [0u8; 4];
                for &b in c.encode_utf8(&mut buf).as_bytes() {
                    push(out, o, b)?;
                }
                i += len;
                continue;
            }
        }
        push(out, o, src[i])?;
        i += 1;
    }
    Some(())
}

/// Entità all'inizio di `s` (che comincia con '&'): carattere e lunghezza in byte, ';' compreso.
fn entity(s: &[u8]) -> Option<(char, usize)> {
    let window = &s[1..s.len().min(ENT_MAX)];
    let semi = window.iter().position(|&b| b == b';')?;
    let c = match &window[..semi] {
        b"amp" => '&',
        b"lt" => '<',
        b"gt" => '>',
        b"quot" => '"',
        b"apos" => '\'',
        [b'#', b'x', hex @ ..] => char::from_u32(num(hex, 16)?)?,
        [b'#', dec @ ..] => char::from_u32(num(dec, 10)?)?,
        _ => return None,
    };
    Some((c, semi + 2))
}

fn num(d: &[u8], radix: u32) -> Option<u32> {
    if d.is_empty() {
        return None;
    }
    let mut v: u32 = 0;
    for &b in d {
        v = v.checked_mul(radix)?.checked_add((b as char).to_digit(radix)?)?;
    }
    Some(v).filter(|&v| v != 0)
}

/// Testo di `word/document.xml` (docx). Ritorna i byte scritti in `out`. Errore `Corrupt` se il file non è leggibile.
pub fn read_docx(xml: &[u8], out: &mut [u8]) -> Result<usize, Error> {
    read_docx_opt(xml, out).ok_or(Error::Corrupt)
}

fn read_docx_opt(xml: &[u8], out: &mut [u8]) -> Option<usize> {
    let (mut o, mut i, mut paras, mut in_t) = (0, 0, 0, false);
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
            // `<w:p/>` (anche con attributi, come Word) è un paragrafo vuoto.
            b"w:p" if !close => {
                if paras > 0 {
                    push(out, &mut o, b'\n')?;
                }
                paras += 1;
            }
            b"w:t" if !selfclose => in_t = !close,
            b"w:tab" => push(out, &mut o, b'\t')?,
            b"w:br" => push(out, &mut o, b'\n')?,
            _ => {}
        }
        i = next;
    }
    Some(o)
}

/// Spazi di un `<text:s/>`: valore di `text:c`, 1 se assente.
fn spaces(tag: &[u8]) -> usize {
    const KEY: &[u8] = b"text:c=\"";
    let Some(p) = tag.windows(KEY.len()).position(|w| w == KEY) else { return 1 };
    let digits: &[u8] = &tag[p + KEY.len()..];
    let digits = &digits[..digits.iter().take_while(|b| b.is_ascii_digit()).count()];
    if digits.is_empty() {
        return 1;
    }
    digits.iter().fold(0usize, |n, &b| n.saturating_mul(10).saturating_add((b - b'0') as usize))
}

/// Testo di `content.xml` (odt). Ritorna i byte scritti in `out`. Errore `Corrupt` se il file non è leggibile.
pub fn read_odt(xml: &[u8], out: &mut [u8]) -> Result<usize, Error> {
    read_odt_opt(xml, out).ok_or(Error::Corrupt)
}

fn read_odt_opt(xml: &[u8], out: &mut [u8]) -> Option<usize> {
    let (mut o, mut i, mut paras, mut depth) = (0, 0, 0, 0usize);
    while i < xml.len() {
        if xml[i] != b'<' {
            let next = i + xml[i..].iter().position(|&b| b == b'<').unwrap_or(xml.len() - i);
            if depth > 0 {
                text(&xml[i..next], out, &mut o)?;
            }
            i = next;
            continue;
        }
        let (name, close, selfclose, next) = tag(xml, i)?;
        match name {
            // `<text:p/>` è un paragrafo vuoto: a capo, senza contenuto.
            b"text:p" | b"text:h" if !close => {
                if paras > 0 {
                    push(out, &mut o, b'\n')?;
                }
                paras += 1;
                if !selfclose {
                    depth += 1;
                }
            }
            b"text:p" | b"text:h" if close => depth = depth.saturating_sub(1),
            b"text:s" if depth > 0 => {
                for _ in 0..spaces(&xml[i..next]) {
                    push(out, &mut o, b' ')?;
                }
            }
            b"text:tab" if depth > 0 => push(out, &mut o, b'\t')?,
            b"text:line-break" if depth > 0 => push(out, &mut o, b'\n')?,
            _ => {}
        }
        i = next;
    }
    Some(o)
}

const CT: &[u8] = b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/></Types>";
const RELS: &[u8] = b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/></Relationships>";
const MANIFEST: &[u8] = b"<?xml version=\"1.0\" encoding=\"UTF-8\"?><manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.2\"><manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"application/vnd.oasis.opendocument.text\"/><manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/></manifest:manifest>";

/// Scrive testo (LF) come paragrafi XML. Il markup è fisso, il testo viene escapato.
fn paragraphs(text: &[u8], open: &[u8], close: &[u8], xml: &mut [u8]) -> Option<usize> {
    let mut o = 0;
    for line in text.split(|&b| b == b'\n') {
        for &b in open {
            push(xml, &mut o, b)?;
        }
        for &b in line {
            let esc: &[u8] = match b {
                b'&' => b"&amp;",
                b'<' => b"&lt;",
                b'>' => b"&gt;",
                _ => &[b],
            };
            for &c in esc {
                push(xml, &mut o, c)?;
            }
        }
        for &b in close {
            push(xml, &mut o, b)?;
        }
    }
    Some(o)
}

/// Scrive un docx minimo. `xml` è un buffer di lavoro, `out` riceve lo ZIP.
pub fn write_docx(text: &[u8], xml: &mut [u8], out: &mut [u8]) -> Result<usize, Error> {
    check(text)?;
    write_docx_opt(text, xml, out).ok_or(Error::BufferTooSmall)
}

fn write_docx_opt(text: &[u8], xml: &mut [u8], out: &mut [u8]) -> Option<usize> {
    let mut o = 0;
    for &b in b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>" {
        push(xml, &mut o, b)?;
    }
    let n = paragraphs(text, b"<w:p><w:r><w:t xml:space=\"preserve\">", b"</w:t></w:r></w:p>", &mut xml[o..])?;
    o += n;
    for &b in b"<w:sectPr/></w:body></w:document>" {
        push(xml, &mut o, b)?;
    }
    zip::write(&[(b"[Content_Types].xml", CT), (b"_rels/.rels", RELS), (b"word/document.xml", &xml[..o])], out).ok()
}

/// Scrive un odt minimo. `xml` è un buffer di lavoro, `out` riceve lo ZIP.
pub fn write_odt(text: &[u8], xml: &mut [u8], out: &mut [u8]) -> Result<usize, Error> {
    check(text)?;
    write_odt_opt(text, xml, out).ok_or(Error::BufferTooSmall)
}

fn write_odt_opt(text: &[u8], xml: &mut [u8], out: &mut [u8]) -> Option<usize> {
    let head = b"<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-content xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" office:version=\"1.2\"><office:body><office:text>";
    let tail = b"</office:text></office:body></office:document-content>";
    let mut o = 0;
    for &b in head {
        push(xml, &mut o, b)?;
    }
    o += paragraphs(text, b"<text:p>", b"</text:p>", &mut xml[o..])?;
    for &b in tail {
        push(xml, &mut o, b)?;
    }
    zip::write(&[(b"mimetype", b"application/vnd.oasis.opendocument.text"), (b"META-INF/manifest.xml", MANIFEST), (b"content.xml", &xml[..o])], out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odt_di_libreoffice() {
        let mut z = [0u8; 8192];
        let n = zip::extract(include_bytes!("../tests/fixtures/sample.odt"), b"content.xml", &mut z).unwrap();
        let mut t = [0u8; 256];
        let k = read_odt(&z[..n], &mut t).unwrap();
        assert_eq!(&t[..k], b"Haiku office prova\nseconda riga");
    }

    #[test]
    fn scrivi_docx_e_rileggi() {
        let mut xml = [0u8; 2048];
        let mut zbuf = [0u8; 4096];
        let n = write_docx(b"A & <B>\nriga due", &mut xml, &mut zbuf).unwrap();
        let mut doc = [0u8; 2048];
        let d = zip::extract(&zbuf[..n], b"word/document.xml", &mut doc).unwrap();
        let mut t = [0u8; 256];
        let k = read_docx(&doc[..d], &mut t).unwrap();
        assert_eq!(&t[..k], b"A & <B>\nriga due");
    }

    #[test]
    fn entita_numeriche_e_ampersand_nudo() {
        let docx = b"<w:p><w:r><w:t>caff&#233; &#8217;s &#xE8; &#x1F600; Tom &amp; Jerry; Tom & Jerry &nbsp;</w:t></w:r></w:p>";
        let mut t = [0u8; 256];
        let k = read_docx(docx, &mut t).unwrap();
        assert_eq!(&t[..k], "caffé ’s è 😀 Tom & Jerry; Tom & Jerry &nbsp;".as_bytes());
        let odt = b"<text:p>&#233;t&#xE9; Tom & Jerry &#0; &#xD800;</text:p>";
        let k = read_odt(odt, &mut t).unwrap();
        assert_eq!(&t[..k], "été Tom & Jerry &#0; &#xD800;".as_bytes());
    }

    #[test]
    fn scrivi_odt_e_rileggi() {
        let mut xml = [0u8; 2048];
        let mut zbuf = [0u8; 4096];
        let n = write_odt(b"ciao\nmondo", &mut xml, &mut zbuf).unwrap();
        let mut doc = [0u8; 2048];
        let d = zip::extract(&zbuf[..n], b"content.xml", &mut doc).unwrap();
        let mut t = [0u8; 256];
        let k = read_odt(&doc[..d], &mut t).unwrap();
        assert_eq!(&t[..k], b"ciao\nmondo");
    }
}

#[cfg(test)]
mod tests_utf8 {
    use super::*;

    #[test]
    fn accenti_utf8_andata_e_ritorno() {
        let s = "perché è à\nciò".as_bytes();
        let mut xml = [0u8; 2048];
        let mut zbuf = [0u8; 4096];
        let n = write_docx(s, &mut xml, &mut zbuf).unwrap();
        let mut doc = [0u8; 2048];
        let d = zip::extract(&zbuf[..n], b"word/document.xml", &mut doc).unwrap();
        let mut t = [0u8; 256];
        let k = read_docx(&doc[..d], &mut t).unwrap();
        assert_eq!(&t[..k], s);

        let n = write_odt(s, &mut xml, &mut zbuf).unwrap();
        let d = zip::extract(&zbuf[..n], b"content.xml", &mut doc).unwrap();
        let k = read_odt(&doc[..d], &mut t).unwrap();
        assert_eq!(&t[..k], s);
    }

    #[test]
    fn rifiuta_latin1_e_controlli() {
        let mut xml = [0u8; 2048];
        let mut zbuf = [0u8; 4096];
        assert_eq!(write_docx(b"caff\xE8", &mut xml, &mut zbuf), Err(Error::InvalidChar));
        assert_eq!(write_odt(b"caff\xE8", &mut xml, &mut zbuf), Err(Error::InvalidChar));
        assert_eq!(write_docx(b"a\x01b", &mut xml, &mut zbuf), Err(Error::InvalidChar));
        assert_eq!(write_odt(b"a\x0Bb", &mut xml, &mut zbuf), Err(Error::InvalidChar));
        assert_eq!(write_docx(b"a\rb", &mut xml, &mut zbuf), Err(Error::InvalidChar));
        assert!(write_odt(b"a\tb\nc", &mut xml, &mut zbuf).is_ok());
    }
}

#[cfg(test)]
mod tests_lo {
    use super::*;

    #[test]
    fn docx_di_libreoffice() {
        let mut z = [0u8; 8192];
        let n = zip::extract(include_bytes!("../tests/fixtures/sample.docx"), b"word/document.xml", &mut z).unwrap();
        let mut t = [0u8; 256];
        let k = read_docx(&z[..n], &mut t).unwrap();
        assert_eq!(&t[..k], b"Haiku office prova\nseconda riga");
    }

    #[test]
    fn righe_vuote_e_spazi_di_libreoffice() {
        let mut z = [0u8; 8192];
        let mut t = [0u8; 256];
        let n = zip::extract(include_bytes!("../tests/fixtures/blank_lines.docx"), b"word/document.xml", &mut z).unwrap();
        let k = read_docx(&z[..n], &mut t).unwrap();
        assert_eq!(&t[..k], b"Prima riga\n\nA   B\n\n\nFine");
        let n = zip::extract(include_bytes!("../tests/fixtures/blank_lines.odt"), b"content.xml", &mut z).unwrap();
        let k = read_odt(&z[..n], &mut t).unwrap();
        assert_eq!(&t[..k], b"Prima riga\n\nA   B\n\n\nFine");
    }

    #[test]
    fn paragrafi_vuoti_con_attributi_e_spazi_c() {
        let mut t = [0u8; 256];
        // Word: <w:p/> con attributi di revisione.
        let docx = b"<w:p><w:r><w:t>a</w:t></w:r></w:p><w:p w:rsidR=\"00A1\"/><w:p><w:r><w:t>b</w:t></w:r></w:p>";
        let k = read_docx(docx, &mut t).unwrap();
        assert_eq!(&t[..k], b"a\n\nb");
        // LibreOffice: <text:p/> e <text:s text:c="N"/>; senza text:c vale 1.
        let odt = b"<text:p>x<text:s text:c=\"4\"/>y<text:s/>z</text:p><text:p text:style-name=\"S\"/><text:h>t</text:h>";
        let k = read_odt(odt, &mut t).unwrap();
        assert_eq!(&t[..k], b"x    y z\n\nt");
    }
}
