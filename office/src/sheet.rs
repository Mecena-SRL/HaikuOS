//! Fogli: griglia fissa di celle di testo. Formato nativo CSV (RFC 4180), e xlsx minimo.
//! Formule aritmetiche e funzioni di base, calcolate localmente. Solo `core`, nessuna allocazione.

use crate::formats::{push, tag, text};
use crate::text::Error;
use crate::zip;

pub const CELL_MAX: usize = 24;

#[derive(Clone, Copy)]
pub struct Cell {
    n: u8,
    t: [u8; CELL_MAX],
}

impl Cell {
    const EMPTY: Cell = Cell { n: 0, t: [0; CELL_MAX] };

    pub fn text(&self) -> &[u8] {
        &self.t[..self.n as usize]
    }

    fn push(&mut self, b: u8) -> Result<(), Error> {
        if self.n as usize == CELL_MAX {
            return Err(Error::TooLong);
        }
        self.t[self.n as usize] = b;
        self.n += 1;
        Ok(())
    }

    fn set(&mut self, s: &[u8]) -> Result<(), Error> {
        if s.len() > CELL_MAX {
            return Err(Error::TooLong);
        }
        self.n = 0;
        for &b in s {
            self.push(b)?;
        }
        Ok(())
    }
}

pub struct Sheet<const R: usize, const C: usize> {
    cells: [[Cell; C]; R],
}

impl<const R: usize, const C: usize> Sheet<R, C> {
    pub const fn new() -> Self {
        Sheet { cells: [[Cell::EMPTY; C]; R] }
    }

    pub fn get(&self, r: usize, c: usize) -> &[u8] {
        self.cells.get(r).and_then(|row| row.get(c)).map(|x| x.text()).unwrap_or(b"")
    }

    pub fn set(&mut self, r: usize, c: usize, s: &[u8]) -> Result<(), Error> {
        self.cells.get_mut(r).and_then(|row| row.get_mut(c)).ok_or(Error::OutOfGrid)?.set(s)
    }

    fn cell_mut(&mut self, r: usize, c: usize) -> Result<&mut Cell, Error> {
        self.cells.get_mut(r).and_then(|row| row.get_mut(c)).ok_or(Error::OutOfGrid)
    }

    /// Ultima riga e colonna non vuote, +1 (0 se il foglio è vuoto).
    fn used(&self) -> (usize, usize) {
        let (mut rows, mut cols) = (0, 0);
        for (r, row) in self.cells.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                if cell.n > 0 {
                    rows = rows.max(r + 1);
                    cols = cols.max(c + 1);
                }
            }
        }
        (rows, cols)
    }

    /// Carica un CSV. Ogni riga è LF o CRLF. In caso di errore il foglio non cambia.
    pub fn load_csv(&mut self, src: &[u8]) -> Result<(), Error> {
        let mut tmp = Sheet::new();
        tmp.parse_csv(src)?;
        *self = tmp;
        Ok(())
    }

    fn parse_csv(&mut self, src: &[u8]) -> Result<(), Error> {
        let (mut r, mut c, mut i) = (0usize, 0usize, 0usize);
        let mut quoted = false;
        let mut field_started = false;
        while i < src.len() {
            let b = src[i];
            i += 1;
            if quoted {
                if b == b'"' {
                    if src.get(i) == Some(&b'"') {
                        i += 1;
                        self.cell_mut(r, c)?.push(b'"')?;
                    } else {
                        quoted = false;
                    }
                } else {
                    self.cell_mut(r, c)?.push(b)?;
                }
                continue;
            }
            match b {
                b'"' if !field_started => {
                    quoted = true;
                    field_started = true;
                }
                b',' => {
                    c += 1;
                    field_started = false;
                    if c >= C {
                        return Err(Error::OutOfGrid);
                    }
                }
                b'\n' => {
                    r += 1;
                    c = 0;
                    field_started = false;
                    if r >= R && i < src.len() {
                        return Err(Error::OutOfGrid);
                    }
                }
                b'\r' => {}
                _ => {
                    field_started = true;
                    self.cell_mut(r, c)?.push(b)?;
                }
            }
        }
        if quoted {
            return Err(Error::Corrupt);
        }
        Ok(())
    }

    /// Scrive il CSV. Ritorna i byte scritti.
    pub fn write_csv(&self, out: &mut [u8]) -> Result<usize, Error> {
        self.write_csv_opt(out).ok_or(Error::BufferTooSmall)
    }

    fn write_csv_opt(&self, out: &mut [u8]) -> Option<usize> {
        let (rows, cols) = self.used();
        let mut o = 0;
        for r in 0..rows {
            for c in 0..cols {
                if c > 0 {
                    push(out, &mut o, b',')?;
                }
                let s = self.get(r, c);
                let quote = s.iter().any(|&b| matches!(b, b',' | b'"' | b'\n' | b'\r'));
                if quote {
                    push(out, &mut o, b'"')?;
                }
                for &b in s {
                    if b == b'"' {
                        push(out, &mut o, b'"')?;
                    }
                    push(out, &mut o, b)?;
                }
                if quote {
                    push(out, &mut o, b'"')?;
                }
            }
            push(out, &mut o, b'\n')?;
        }
        Some(o)
    }

    /// Scrive un xlsx minimo (una scheda, testo inline, numeri e formule semplici).
    /// `xml` è un buffer di lavoro.
    /// Errore `OutOfGrid` se una colonna supera la Z (xlsx minimo), `BufferTooSmall` se i buffer non bastano.
    pub fn write_xlsx(&self, xml: &mut [u8], out: &mut [u8]) -> Result<usize, Error> {
        if self.used().1 > 26 {
            return Err(Error::OutOfGrid);
        }
        self.write_xlsx_opt(xml, out).ok_or(Error::BufferTooSmall)
    }

    fn write_xlsx_opt(&self, xml: &mut [u8], out: &mut [u8]) -> Option<usize> {
        let (rows, cols) = self.used();
        let mut o = 0;
        for &b in b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheetData>" {
            push(xml, &mut o, b)?;
        }
        for r in 0..rows {
            let mut rowtag = [0u8; 16];
            let rn = fmt_num(r + 1, &mut rowtag);
            for &b in b"<row r=\"" { push(xml, &mut o, b)?; }
            for &b in rn { push(xml, &mut o, b)?; }
            push(xml, &mut o, b'"')?;
            push(xml, &mut o, b'>')?;
            for c in 0..cols {
                let s = self.get(r, c);
                if s.is_empty() {
                    continue;
                }
                for &b in b"<c r=\"" { push(xml, &mut o, b)?; }
                if c >= 26 {
                    return None;
                }
                push(xml, &mut o, b'A' + c as u8)?;
                for &b in rn { push(xml, &mut o, b)?; }
                let (open, content, close): (&[u8], &[u8], &[u8]) =
                    if let Some(f) = xlsx_formula(s) {
                        (b"\"><f>", f, b"</f></c>")
                    } else if core::str::from_utf8(s).ok().and_then(|n| n.parse::<f64>().ok()).is_some_and(f64::is_finite)
                        && s.first() != Some(&b'+')
                        && !(s.len() > 1 && s[0] == b'0' && s[1].is_ascii_digit())
                        && !(s.len() > 2 && s.starts_with(b"-0") && s[2].is_ascii_digit())
                    {
                        (b"\"><v>", s, b"</v></c>")
                    } else {
                        (b"\" t=\"inlineStr\"><is><t xml:space=\"preserve\">", s, b"</t></is></c>")
                    };
                for &b in open { push(xml, &mut o, b)?; }
                for &b in content {
                    let esc: &[u8] = match b {
                        b'&' => b"&amp;",
                        b'<' => b"&lt;",
                        b'>' => b"&gt;",
                        b'\r' => b"&#13;",
                        b'\t' | b'\n' | 32..=255 => &[b],
                        _ => return None,
                    };
                    for &e in esc { push(xml, &mut o, e)?; }
                }
                for &b in close { push(xml, &mut o, b)?; }
            }
            for &b in b"</row>" { push(xml, &mut o, b)?; }
        }
        for &b in b"</sheetData></worksheet>" { push(xml, &mut o, b)?; }
        zip::write(
            &[
                (b"[Content_Types].xml", CT_XLSX),
                (b"_rels/.rels", RELS_XLSX),
                (b"xl/workbook.xml", WORKBOOK),
                (b"xl/_rels/workbook.xml.rels", WB_RELS),
                (b"xl/worksheets/sheet1.xml", &xml[..o]),
            ],
            out,
        ).ok()
    }

    /// Legge la prima scheda di un xlsx (testo inline/condiviso, numeri e formule).
    /// Le formule condivise/array non sono supportate; non si perde in silenzio la formula.
    /// `xml` e `sst` sono buffer di lavoro.
    /// In caso di errore il foglio non cambia.
    pub fn read_xlsx(&mut self, xlsx: &[u8], xml: &mut [u8], sst: &mut [u8]) -> Result<(), Error> {
        let mut fresh = Sheet::new();
        let n = zip::extract(xlsx, b"xl/worksheets/sheet1.xml", xml)?;
        let sn = zip::extract(xlsx, b"xl/sharedStrings.xml", sst).unwrap_or(0);
        let x = &xml[..n];
        let mut i = 0;
        while let Some(p) = x[i..].iter().position(|&b| b == b'<') {
            let s = i + p;
            let (name, close, selfclose, next) = tag(x, s).ok_or(Error::Corrupt)?;
            i = next;
            if name != b"c" || close || selfclose {
                continue;
            }
            let inner = &x[s + 1..next - 1];
            let r = attr(inner, b"r").ok_or(Error::Corrupt)?;
            let (row, col) = addr(r)?;
            let kind = attr(inner, b"t");
            let end = i + find(&x[i..], b"</c>").ok_or(Error::Corrupt)?;
            let body = &x[i..end];
            i = end + 4;
            let formula = if let Some(at) = find(body, b"<f") {
                let (name, close, empty, from) = tag(body, at).ok_or(Error::Corrupt)?;
                if name != b"f" || close || empty
                    || attr(&body[at + 1..from - 1], b"t").is_some_and(|t| t != b"normal")
                {
                    return Err(Error::UnsupportedLayout);
                }
                let stop = find(&body[from..], b"</f>").ok_or(Error::Corrupt)?;
                Some(&body[from..from + stop])
            } else { None };
            let value: &[u8] = if let Some(f) = formula {
                f
            } else if kind == Some(&b"s"[..]) {
                let k = num(body_between(body, b"<v>", b"</v>").ok_or(Error::Corrupt)?).ok_or(Error::Corrupt)?;
                shared(&sst[..sn], k).ok_or(Error::Corrupt)?
            } else if kind == Some(&b"inlineStr"[..]) {
                body_between(body, b"<t", b"</t>").map(after_gt).unwrap_or(b"")
            } else {
                body_between(body, b"<v>", b"</v>").unwrap_or(b"")
            };
            let mut tmp = [0u8; CELL_MAX * 2];
            let mut o = 0;
            if formula.is_some() {
                tmp[0] = b'=';
                o = 1;
            }
            text(value, &mut tmp, &mut o).ok_or(Error::TooLong)?;
            fresh.cell_mut(row, col)?.set(&tmp[..o])?;
        }
        *self = fresh;
        Ok(())
    }
}

const CT_XLSX: &[u8] = b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/><Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/></Types>";
const RELS_XLSX: &[u8] = b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>";
const WORKBOOK: &[u8] = b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets><sheet name=\"Foglio1\" sheetId=\"1\" r:id=\"rId1\"/></sheets><calcPr calcId=\"0\" fullCalcOnLoad=\"1\"/></workbook>";
const WB_RELS: &[u8] = b"<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet1.xml\"/></Relationships>";

fn fmt_num(mut v: usize, buf: &mut [u8; 16]) -> &[u8] {
    let mut k = buf.len();
    loop {
        k -= 1;
        buf[k] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    &buf[k..]
}

fn num(s: &[u8]) -> Option<usize> {
    if s.is_empty() { return None; }
    s.iter().try_fold(0usize, |a, &b| {
        if b.is_ascii_digit() { a.checked_mul(10)?.checked_add((b - b'0') as usize) } else { None }
    })
}

/// Testo dopo il primo `>` (per gli elementi `<t ...>testo`).
fn after_gt(s: &[u8]) -> &[u8] {
    match s.iter().position(|&b| b == b'>') {
        Some(p) => &s[p + 1..],
        None => b"",
    }
}

fn find(h: &[u8], pat: &[u8]) -> Option<usize> {
    h.windows(pat.len()).position(|w| w == pat)
}

/// Valore di un attributo `name="..."` dentro un tag (senza `<` e `>`).
fn attr<'a>(inner: &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
    let mut pat = [0u8; 8];
    pat[..name.len()].copy_from_slice(name);
    pat[name.len()..name.len() + 2].copy_from_slice(b"=\"");
    let p = find(inner, &pat[..name.len() + 2])? + name.len() + 2;
    let e = inner[p..].iter().position(|&b| b == b'"')?;
    Some(&inner[p..p + e])
}

/// "B3" -> (riga 2, colonna 1), indici da zero.
fn addr(r: &[u8]) -> Result<(usize, usize), Error> {
    // `$` (riferimento assoluto, come in Calc) non cambia la cella.
    let r = r.strip_prefix(b"$").unwrap_or(r);
    let split = r.iter().position(|b| b.is_ascii_digit()).ok_or(Error::Corrupt)?;
    let mut col = 0usize;
    for &b in r[..split].strip_suffix(b"$").unwrap_or(&r[..split]) {
        if !b.is_ascii_uppercase() {
            return Err(Error::Corrupt);
        }
        col = col.checked_mul(26).and_then(|n| n.checked_add((b - b'A' + 1) as usize)).ok_or(Error::OutOfGrid)?;
    }
    let row = num(&r[split..]).ok_or(Error::OutOfGrid)?;
    if col == 0 || row == 0 {
        return Err(Error::Corrupt);
    }
    Ok((row - 1, col - 1))
}

/// Esporta come formula attiva solo la grammatica locale. Funzioni o riferimenti
/// esterni non diventano formule attive quando si apre una copia in un altro programma.
fn xlsx_formula(s: &[u8]) -> Option<&[u8]> {
    let f = s.strip_prefix(b"=").filter(|f| !f.is_empty())?;
    let mut i = 0;
    while i < f.len() {
        match f[i] {
            b'A'..=b'Z' | b'$' => {
                let start = i;
                while f.get(i).is_some_and(|&b| b.is_ascii_alphanumeric() || b == b'$') { i += 1; }
                let word = &f[start..i];
                let next = f[i..].iter().copied().find(|&b| b != b' ');
                if next == Some(b'(') {
                    if !matches!(word, b"SUM" | b"AVERAGE" | b"MIN" | b"MAX" | b"COUNT" | b"IF") { return None; }
                } else if addr(word).is_err() { return None; }
            }
            b'0'..=b'9' | b' ' | b'.' | b'+' | b'-' | b'*' | b'/' | b'(' | b')'
            | b':' | b',' | b'=' | b'<' | b'>' => i += 1,
            _ => return None,
        }
    }
    Some(f)
}

fn body_between<'a>(h: &'a [u8], open: &[u8], close: &[u8]) -> Option<&'a [u8]> {
    let s = find(h, open)? + open.len();
    let e = s + find(&h[s..], close)?;
    Some(&h[s..e])
}

/// k-esima stringa condivisa (<si>), testo del primo <t>.
fn shared(sst: &[u8], k: usize) -> Option<&[u8]> {
    let mut from = 0;
    for _ in 0..=k {
        from += find(&sst[from..], b"<si>")? + 4;
    }
    let body = &sst[from..];
    let end = find(body, b"</si>").unwrap_or(body.len());
    body_between(&body[..end], b"<t", b"</t>").map(after_gt)
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_con_virgolette() {
        let mut s: Sheet<8, 4> = Sheet::new();
        s.load_csv(b"a,\"b,c\"\r\n\"dici \"\"ciao\"\"\",3\n").unwrap();
        assert_eq!(s.get(0, 1), b"b,c");
        assert_eq!(s.get(1, 0), b"dici \"ciao\"");
        let mut out = [0u8; 128];
        let n = s.write_csv(&mut out).unwrap();
        assert_eq!(&out[..n], b"a,\"b,c\"\n\"dici \"\"ciao\"\"\",3\n");
    }

    #[test]
    fn csv_errato_lascia_il_foglio() {
        let mut s: Sheet<2, 2> = Sheet::new();
        s.load_csv(b"ok,1\n").unwrap();
        assert_eq!(s.load_csv(b"1,2,3\n"), Err(Error::OutOfGrid));
        assert_eq!(s.load_csv(b"\"aperta\n"), Err(Error::Corrupt));
        assert_eq!(s.get(0, 0), b"ok");
        assert_eq!(s.get(0, 1), b"1");
    }

    #[test]
    fn fuori_griglia_e_troppo_lungo() {
        let mut s: Sheet<2, 2> = Sheet::new();
        assert_eq!(s.load_csv(b"1,2,3\n"), Err(Error::OutOfGrid));
        assert_eq!(s.set(0, 0, &[b'x'; CELL_MAX + 1]), Err(Error::TooLong));
    }

    #[test]
    fn xlsx_errato_lascia_il_foglio() {
        let mut s: Sheet<4, 3> = Sheet::new();
        s.set(0, 0, b"ok").unwrap();
        let mut z = [0u8; 256];
        let n = zip::write(&[(b"xl/worksheets/sheet1.xml", b"<worksheet><sheetData><row><c r=\"A1\">")], &mut z).unwrap();
        let (mut xml, mut sst) = ([0u8; 256], [0u8; 16]);
        assert_eq!(s.read_xlsx(&z[..n], &mut xml, &mut sst), Err(Error::Corrupt));
        assert_eq!(s.get(0, 0), b"ok");
    }

    #[test]
    fn xlsx_andata_e_ritorno() {
        let mut s: Sheet<4, 3> = Sheet::new();
        s.set(0, 0, b"Titolo & <x>").unwrap();
        s.set(2, 1, b"42").unwrap();
        let mut xml = [0u8; 2048];
        let mut z = [0u8; 4096];
        let n = s.write_xlsx(&mut xml, &mut z).unwrap();
        let mut t: Sheet<4, 3> = Sheet::new();
        let (mut x2, mut sst) = ([0u8; 2048], [0u8; 64]);
        t.read_xlsx(&z[..n], &mut x2, &mut sst).unwrap();
        assert_eq!(t.get(0, 0), b"Titolo & <x>");
        assert_eq!(t.get(2, 1), b"42");
        assert_eq!(t.get(1, 1), b"");
    }

    #[test]
    fn xlsx_di_libreoffice() {
        let mut s: Sheet<8, 4> = Sheet::new();
        let (mut x, mut sst) = ([0u8; 4096], [0u8; 4096]);
        s.read_xlsx(include_bytes!("../tests/fixtures/sample.xlsx"), &mut x, &mut sst).unwrap();
        assert_eq!(s.get(0, 0), b"nome");
        assert_eq!(s.get(1, 0), b"Mela, rossa");
        assert_eq!(s.get(1, 1), b"3");
        assert_eq!(s.get(2, 0), b"Pera");
    }
}

/// Parser delle formule: `+ - * /`, parentesi, numeri, riferimenti (`A1`), `SUM(A1:B3)`.
struct Parser<'a, const R: usize, const C: usize> {
    s: &'a [u8],
    i: usize,
    sh: &'a Sheet<R, C>,
    depth: usize,
    budget: &'a mut usize,
    why: Option<FormulaError>,
}

/// Motivo per cui una formula non ha valore. Il messaggio è mostrato nella barra formula.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FormulaError {
    Syntax,
    DivZero,
    Cycle,
    Limit,
    Func,
    Empty,
    NotNumber,
}

impl FormulaError {
    /// Codice corto mostrato nella cella; il messaggio completo resta nella barra formula.
    pub fn code(self) -> &'static str {
        match self {
            FormulaError::Syntax => "#ERR!",
            FormulaError::DivZero => "#DIV/0!",
            FormulaError::Cycle => "#REF!",
            FormulaError::Limit => "#CALC!",
            FormulaError::Func => "#NAME?",
            FormulaError::Empty | FormulaError::NotNumber => "#VALUE!",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            FormulaError::Syntax => "Formula non valida: controlla parentesi e operatori",
            FormulaError::DivZero => "Divisione per zero",
            FormulaError::Cycle => "Riferimento circolare o catena troppo lunga",
            FormulaError::Limit => "La formula supera il limite di calcolo",
            FormulaError::Func => "Funzione sconosciuta: si usano SOMMA, MEDIA, MIN, MAX, CONTA.NUMERI, SE",
            FormulaError::Empty => "Il riferimento punta a una cella vuota",
            FormulaError::NotNumber => "Il riferimento non contiene un numero",
        }
    }
}

impl<const R: usize, const C: usize> Parser<'_, R, C> {
    fn ws(&mut self) {
        while self.s.get(self.i) == Some(&b' ') {
            self.i += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.ws();
        self.s.get(self.i).copied()
    }

    fn expr(&mut self) -> Option<f64> {
        let mut v = self.term()?;
        while let Some(op @ (b'+' | b'-')) = self.peek() {
            self.i += 1;
            let r = self.term()?;
            v = if op == b'+' { v + r } else { v - r };
        }
        Some(v)
    }

    fn term(&mut self) -> Option<f64> {
        let mut v = self.factor()?;
        while let Some(op @ (b'*' | b'/')) = self.peek() {
            self.i += 1;
            let r = self.factor()?;
            if op == b'*' {
                v *= r;
            } else {
                if r == 0.0 {
                    self.why = Some(FormulaError::DivZero);
                    return None;
                }
                v /= r;
            }
        }
        Some(v)
    }

    fn factor(&mut self) -> Option<f64> {
        match self.peek()? {
            b'-' => {
                self.i += 1;
                Some(-self.factor()?)
            }
            b'(' => {
                self.i += 1;
                let v = self.expr()?;
                (self.peek()? == b')').then_some(())?;
                self.i += 1;
                Some(v)
            }
            b'0'..=b'9' => self.number(),
            b'A'..=b'Z' | b'$' => self.name(),
            _ => None,
        }
    }

    fn number(&mut self) -> Option<f64> {
        let mut v = 0.0;
        while let Some(&d @ b'0'..=b'9') = self.s.get(self.i) {
            v = v * 10.0 + (d - b'0') as f64;
            self.i += 1;
        }
        if self.s.get(self.i) == Some(&b'.') {
            self.i += 1;
            let mut f = 0.1;
            while let Some(&d @ b'0'..=b'9') = self.s.get(self.i) {
                v += (d - b'0') as f64 * f;
                f /= 10.0;
                self.i += 1;
            }
        }
        Some(v)
    }

    /// Riferimento di cella o funzione SUM(intervallo).
    fn name(&mut self) -> Option<f64> {
        let s = self.i;
        while self.s.get(self.i).is_some_and(|&b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'$') {
            self.i += 1;
        }
        let word = &self.s[s..self.i];
        if self.s.get(self.i) == Some(&b'(') {
            self.i += 1;
            if word == b"IF" {
                return self.if_fn();
            }
            if !matches!(word, b"SUM" | b"AVERAGE" | b"MIN" | b"MAX" | b"COUNT") {
                self.why = Some(FormulaError::Func);
                return None;
            }
            let a = self.cell_ref()?;
            (self.s.get(self.i) == Some(&b':')).then_some(())?;
            self.i += 1;
            let b = self.cell_ref()?;
            if a.0 >= R || b.0 >= R || a.1 >= C || b.1 >= C {
                self.why = Some(FormulaError::Limit);
                return None;
            }
            (self.s.get(self.i) == Some(&b')')).then_some(())?;
            self.i += 1;
            let (mut sum, mut n, mut lo, mut hi) = (0.0, 0usize, f64::MAX, f64::MIN);
            for r in a.0.min(b.0)..=a.0.max(b.0) {
                for c in a.1.min(b.1)..=a.1.max(b.1) {
                    match self.sh.eval_at(r, c, self.depth + 1, self.budget) {
                        Ok(v) => { sum += v; n += 1; lo = lo.min(v); hi = hi.max(v); }
                        Err(e @ (FormulaError::Limit | FormulaError::Cycle)) => {
                            self.why = Some(e);
                            return None;
                        }
                        Err(_) => {}
                    }
                }
            }
            return match word {
                b"SUM" => Some(sum),
                b"COUNT" => Some(n as f64),
                b"AVERAGE" if n == 0 => {
                    self.why = Some(FormulaError::DivZero);
                    None
                }
                b"AVERAGE" => Some(sum / n as f64),
                b"MIN" => Some(if n == 0 { 0.0 } else { lo }),
                _ => Some(if n == 0 { 0.0 } else { hi }),
            };
        }
        self.i = s;
        let (r, c) = self.cell_ref()?;
        match self.sh.eval_at(r, c, self.depth + 1, self.budget) {
            Ok(v) => Some(v),
            Err(e) => {
                self.why.get_or_insert(e);
                None
            }
        }
    }

    /// `IF(a [op] b, vero, falso)` con op `<`, `>` o `=`. Il `(` è già consumato.
    fn if_fn(&mut self) -> Option<f64> {
        let left = self.expr()?;
        let op = self.peek();
        let cond = match op {
            Some(b'<' | b'>' | b'=') => {
                self.i += 1;
                let right = self.expr()?;
                match op {
                    Some(b'<') => left < right,
                    Some(b'>') => left > right,
                    _ => left == right,
                }
            }
            _ => left != 0.0,
        };
        (self.peek()? == b',').then_some(())?;
        self.i += 1;
        let yes = self.expr()?;
        (self.peek()? == b',').then_some(())?;
        self.i += 1;
        let no = self.expr()?;
        (self.peek()? == b')').then_some(())?;
        self.i += 1;
        Some(if cond { yes } else { no })
    }

    fn cell_ref(&mut self) -> Option<(usize, usize)> {
        self.ws();
        let s = self.i;
        while self.s.get(self.i).is_some_and(|&b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'$') {
            self.i += 1;
        }
        addr(&self.s[s..self.i]).ok()
    }
}

impl<const R: usize, const C: usize> Sheet<R, C> {
    /// Valore numerico di una cella: numero, oppure formula che inizia con `=`.
    pub fn value(&self, r: usize, c: usize) -> Option<f64> {
        self.eval_at(r, c, 0, &mut 2048).ok()
    }

    /// Errore di una formula. `None` se la cella non è una formula o la formula vale.
    pub fn error(&self, r: usize, c: usize) -> Option<FormulaError> {
        if self.get(r, c).first() != Some(&b'=') {
            return None;
        }
        self.eval_at(r, c, 0, &mut 2048).err()
    }

    /// Testo breve della cella in caso di errore (es. `#DIV/0!`), `None` se la cella mostra il valore.
    pub fn short(&self, r: usize, c: usize) -> Option<&'static str> {
        self.error(r, c).map(FormulaError::code)
    }

    /// Testo della barra formula: indirizzo, contenuto e, se la formula non vale, il messaggio.
    pub fn bar(&self, r: usize, c: usize, out: &mut [u8]) -> Result<usize, Error> {
        let mut a = [0u8; 32];
        let an = address(r, c, &mut a);
        let mut o = 0;
        put(out, &mut o, &a[..an])?;
        put(out, &mut o, b"  ")?;
        put(out, &mut o, self.get(r, c))?;
        if let Some(e) = self.error(r, c) {
            put(out, &mut o, b"  |  ")?;
            put(out, &mut o, e.message().as_bytes())?;
        }
        Ok(o)
    }

    fn eval_at(&self, r: usize, c: usize, depth: usize, budget: &mut usize) -> Result<f64, FormulaError> {
        if *budget == 0 { return Err(FormulaError::Limit); }
        *budget -= 1;
        if depth > 16 {
            return Err(FormulaError::Cycle); // riferimenti circolari
        }
        let t = self.get(r, c);
        if t.first() == Some(&b'=') {
            let mut p = Parser { s: &t[1..], i: 0, sh: self, depth, budget, why: None };
            let v = p.expr().ok_or(p.why.unwrap_or(FormulaError::Syntax))?;
            p.ws();
            return if p.i == p.s.len() { Ok(v) } else { Err(FormulaError::Syntax) };
        }
        if t.is_empty() {
            return Err(FormulaError::Empty);
        }
        core::str::from_utf8(t).ok()
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .ok_or(FormulaError::NotNumber)
    }
}

/// "B3" per (riga 2, colonna 1), indici da zero. Colonne A, ..., Z, AA, ...
fn address(r: usize, c: usize, buf: &mut [u8; 32]) -> usize {
    let mut col = [0u8; 16];
    let mut n = 0;
    let mut v = c + 1;
    while v > 0 {
        v -= 1;
        col[n] = b'A' + (v % 26) as u8;
        v /= 26;
        n += 1;
    }
    let mut o = 0;
    for i in (0..n).rev() {
        buf[o] = col[i];
        o += 1;
    }
    let mut digits = [0u8; 16];
    for &d in fmt_num(r + 1, &mut digits) {
        buf[o] = d;
        o += 1;
    }
    o
}

fn put(out: &mut [u8], o: &mut usize, s: &[u8]) -> Result<(), Error> {
    let end = *o + s.len();
    out.get_mut(*o..end).ok_or(Error::BufferTooSmall)?.copy_from_slice(s);
    *o = end;
    Ok(())
}

#[cfg(test)]
mod formule {
    use super::*;

    #[test]
    fn formula_range_is_bounded_and_numeric_cells_can_be_negative() {
        let mut sheet: Sheet<16, 2> = Sheet::new();
        sheet.set(0, 0, b"-4").unwrap();
        sheet.set(0, 1, b"=A1/2").unwrap();
        assert_eq!(sheet.value(0, 1), Some(-2.0));
        sheet.set(0, 1, b"=SUM(A1:A9000000)").unwrap();
        assert_eq!(sheet.error(0, 1), Some(FormulaError::Limit));
        for (r, formula) in [
            &b"=A1+A1"[..], b"=A2+A2", b"=A3+A3", b"=A4+A4",
            b"=A5+A5", b"=A6+A6", b"=A7+A7", b"=A8+A8",
            b"=A9+A9", b"=A10+A10", b"=A11+A11", b"=A12+A12",
        ].into_iter().enumerate() {
            sheet.set(r + 1, 0, formula).unwrap();
        }
        assert_eq!(sheet.error(12, 0), Some(FormulaError::Limit));
    }

    #[test]
    fn xlsx_formula_exports_only_the_local_grammar_as_active() {
        assert_eq!(xlsx_formula(b"=IF(A1<1,SUM(A1:B2),0)"), Some(&b"IF(A1<1,SUM(A1:B2),0)"[..]));
        assert_eq!(xlsx_formula(b"=HYPERLINK(A1)"), None);
        assert_eq!(xlsx_formula(b"=[Altro]A1"), None);
        assert_eq!(xlsx_formula(b"=A1+'dati'!A1"), None);
    }

    #[test]
    fn formule_base() {
        let mut s: Sheet<6, 4> = Sheet::new();
        s.set(0, 0, b"2").unwrap();
        s.set(1, 0, b"3").unwrap();
        s.set(2, 0, b"=A1+A2*2").unwrap();
        s.set(3, 0, b"=SUM(A1:A3)").unwrap();
        s.set(4, 0, b"=(A1-1)/0").unwrap();
        s.set(5, 0, b"=A6").unwrap();
        assert_eq!(s.value(2, 0), Some(8.0));
        assert_eq!(s.value(3, 0), Some(13.0));
        assert_eq!(s.value(4, 0), None);
        assert_eq!(s.value(5, 0), None);
    }

    #[test]
    fn funzioni_su_intervallo_e_if() {
        let mut s: Sheet<8, 4> = Sheet::new();
        s.set(0, 0, b"2").unwrap();
        s.set(1, 0, b"8").unwrap();
        s.set(2, 0, b"5").unwrap();
        s.set(3, 0, b"=AVERAGE(A1:A3)").unwrap();
        s.set(4, 0, b"=MIN(A1:A3)").unwrap();
        s.set(5, 0, b"=MAX(A1:A3)").unwrap();
        s.set(6, 0, b"=COUNT(A1:A3)").unwrap();
        s.set(7, 0, b"=IF(A2>A1,A1*10,0)").unwrap();
        s.set(0, 1, b"=IF(A1=3,1,2)").unwrap();
        assert_eq!(s.value(3, 0), Some(5.0));
        assert_eq!(s.value(4, 0), Some(2.0));
        assert_eq!(s.value(5, 0), Some(8.0));
        assert_eq!(s.value(6, 0), Some(3.0));
        assert_eq!(s.value(7, 0), Some(20.0));
        assert_eq!(s.value(0, 1), Some(2.0));
    }

    #[test]
    fn errore_per_ogni_formula() {
        let mut s: Sheet<7, 4> = Sheet::new();
        s.set(0, 0, b"2").unwrap();
        s.set(1, 0, b"=A1/0").unwrap();
        s.set(2, 0, b"=A1+").unwrap();
        s.set(3, 0, b"=FOO(A1)").unwrap();
        s.set(4, 0, b"=A6").unwrap(); // A6 vuota
        s.set(6, 0, b"=A7").unwrap(); // riferimento a sé stessa
        s.set(0, 1, b"ciao").unwrap();
        s.set(1, 1, b"=B1").unwrap();
        s.set(2, 1, b"=A1").unwrap();
        assert_eq!(s.error(1, 0), Some(FormulaError::DivZero));
        assert_eq!(s.error(2, 0), Some(FormulaError::Syntax));
        assert_eq!(s.error(3, 0), Some(FormulaError::Func));
        assert_eq!(s.error(4, 0), Some(FormulaError::Empty));
        assert_eq!(s.error(6, 0), Some(FormulaError::Cycle));
        assert_eq!(s.error(1, 1), Some(FormulaError::NotNumber));
        assert_eq!(s.error(2, 1), None);
        assert_eq!(s.error(0, 0), None);
        assert_eq!(s.value(1, 0), None);
    }

    #[test]
    fn barra_formula_con_messaggio() {
        let mut s: Sheet<6, 4> = Sheet::new();
        s.set(0, 0, b"2").unwrap();
        s.set(1, 0, b"=A1/0").unwrap();
        let mut out = [0u8; 64];
        let n = s.bar(1, 0, &mut out).unwrap();
        assert_eq!(&out[..n], "A2  =A1/0  |  Divisione per zero".as_bytes());
        let n = s.bar(0, 0, &mut out).unwrap();
        assert_eq!(&out[..n], b"A1  2");
        let n = s.bar(4, 1, &mut out).unwrap();
        assert_eq!(&out[..n], b"B5  ");
        assert_eq!(s.bar(1, 0, &mut [0u8; 4]), Err(Error::BufferTooSmall));
    }

    #[test]
    fn cella_errore_breve_barra_completa() {
        // B3 = B2/0: la cella mostra #DIV/0!, la barra formula il messaggio completo.
        let mut s: Sheet<4, 3> = Sheet::new();
        s.set(1, 1, b"450").unwrap();
        s.set(2, 1, b"=B2/0").unwrap();
        assert_eq!(s.short(2, 1), Some("#DIV/0!"));
        assert_eq!(s.short(1, 1), None);
        let mut out = [0u8; 64];
        let n = s.bar(2, 1, &mut out).unwrap();
        assert_eq!(&out[..n], "B3  =B2/0  |  Divisione per zero".as_bytes());
    }

    #[test]
    fn riferimenti_assoluti() {
        let mut s: Sheet<4, 3> = Sheet::new();
        s.set(0, 0, b"2").unwrap();
        s.set(0, 1, b"3").unwrap();
        s.set(1, 0, b"=$A$1*B$1+SUM($A1:$B1)").unwrap();
        assert_eq!(s.value(1, 0), Some(11.0));
        assert_eq!(xlsx_formula(b"=$A$1*B$1"), Some(&b"$A$1*B$1"[..]));
        assert!(addr(b"$1").is_err());
    }

    #[test]
    fn indirizzo_colonne_doppie() {
        let mut b = [0u8; 32];
        let n = address(0, 25, &mut b);
        assert_eq!(&b[..n], b"Z1");
        let n = address(9, 26, &mut b);
        assert_eq!(&b[..n], b"AA10");
    }
}
