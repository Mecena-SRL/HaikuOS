//! IPP/2.0: codifica delle richieste, lettura delle risposte e delle capacità dichiarate.
//! Formato binario: RFC 8010 §3. Operazioni e attributi: RFC 8011, PWG 5100.14 (IPP Everywhere).

use crate::{Error, Out};

// Operazioni (RFC 8011 §5.2-5.4).
pub const OP_PRINT_JOB: u16 = 0x0002;
pub const OP_VALIDATE_JOB: u16 = 0x0004;
pub const OP_GET_JOB_ATTRIBUTES: u16 = 0x0009;
pub const OP_GET_JOBS: u16 = 0x000A;
pub const OP_GET_PRINTER_ATTRIBUTES: u16 = 0x000B;

// Delimitatori di gruppo (RFC 8010 §3.5.1).
pub const GROUP_OPERATION: u8 = 0x01;
pub const GROUP_JOB: u8 = 0x02;
pub const GROUP_END: u8 = 0x03;
pub const GROUP_PRINTER: u8 = 0x04;
pub const GROUP_UNSUPPORTED: u8 = 0x05;

// Tag di valore (RFC 8010 §3.5.2).
pub const TAG_UNSUPPORTED: u8 = 0x10;
pub const TAG_UNKNOWN: u8 = 0x12;
pub const TAG_NO_VALUE: u8 = 0x13;
pub const TAG_INTEGER: u8 = 0x21;
pub const TAG_BOOLEAN: u8 = 0x22;
pub const TAG_ENUM: u8 = 0x23;
pub const TAG_OCTET_STRING: u8 = 0x30;
pub const TAG_DATETIME: u8 = 0x31;
pub const TAG_RESOLUTION: u8 = 0x32;
pub const TAG_RANGE: u8 = 0x33;
pub const TAG_BEG_COLLECTION: u8 = 0x34;
pub const TAG_END_COLLECTION: u8 = 0x37;
pub const TAG_TEXT: u8 = 0x41;
pub const TAG_NAME: u8 = 0x42;
pub const TAG_KEYWORD: u8 = 0x44;
pub const TAG_URI: u8 = 0x45;
pub const TAG_CHARSET: u8 = 0x47;
pub const TAG_LANGUAGE: u8 = 0x48;
pub const TAG_MIME: u8 = 0x49;
pub const TAG_MEMBER_NAME: u8 = 0x4A;

/// Codificatore di una richiesta IPP. Gli attributi vanno scritti in ordine di gruppo.
pub struct Request<'a> {
    out: Out<'a>,
}

impl<'a> Request<'a> {
    /// Intestazione: versione 2.0, operazione, id della richiesta.
    pub fn new(buf: &'a mut [u8], op: u16, request_id: u32) -> Result<Self, Error> {
        let mut out = Out::new(buf);
        out.bytes(&[2, 0])?;
        out.u16be(op)?;
        out.u32be(request_id)?;
        Ok(Self { out })
    }

    pub fn group(&mut self, tag: u8) -> Result<(), Error> {
        self.out.u8(tag)
    }

    /// Attributo con un valore. `name` vuoto aggiunge un valore all'attributo precedente.
    pub fn attr(&mut self, tag: u8, name: &str, value: &[u8]) -> Result<(), Error> {
        if name.len() > 0x7FFF || value.len() > 0x7FFF {
            return Err(Error::Range);
        }
        self.out.u8(tag)?;
        self.out.u16be(name.len() as u16)?;
        self.out.bytes(name.as_bytes())?;
        self.out.u16be(value.len() as u16)?;
        self.out.bytes(value)
    }

    pub fn text(&mut self, tag: u8, name: &str, value: &str) -> Result<(), Error> {
        self.attr(tag, name, value.as_bytes())
    }

    pub fn integer(&mut self, tag: u8, name: &str, v: i32) -> Result<(), Error> {
        self.attr(tag, name, &v.to_be_bytes())
    }

    /// Le tre voci obbligatorie in ogni richiesta (RFC 8011 §4.1.4): charset, lingua, URI.
    pub fn operation_preamble(&mut self, printer_uri: &str) -> Result<(), Error> {
        self.group(GROUP_OPERATION)?;
        self.text(TAG_CHARSET, "attributes-charset", "utf-8")?;
        self.text(TAG_LANGUAGE, "attributes-natural-language", "en")?;
        self.text(TAG_URI, "printer-uri", printer_uri)
    }

    /// Chiude gli attributi. Ritorna la lunghezza totale scritta.
    pub fn finish(mut self) -> Result<usize, Error> {
        self.out.u8(GROUP_END)?;
        Ok(self.out.len())
    }
}

/// Get-Printer-Attributes: sola lettura, è la richiesta di scoperta delle capacità.
/// `requested` vuoto = tutti gli attributi.
pub fn get_printer_attributes(
    buf: &mut [u8],
    request_id: u32,
    printer_uri: &str,
    requested: &[&str],
) -> Result<usize, Error> {
    let mut r = Request::new(buf, OP_GET_PRINTER_ATTRIBUTES, request_id)?;
    r.operation_preamble(printer_uri)?;
    for (i, a) in requested.iter().enumerate() {
        let name = if i == 0 { "requested-attributes" } else { "" };
        r.text(TAG_KEYWORD, name, a)?;
    }
    r.finish()
}

/// Gli attributi che servono a [`Caps`].
pub const CAPS_ATTRS: [&str; 9] = [
    "document-format-supported",
    "pwg-raster-document-resolution-supported",
    "pwg-raster-document-type-supported",
    "urf-supported",
    "color-supported",
    "sides-supported",
    "printer-state",
    "printer-make-and-model",
    "media-default",
];

/// Intestazione di Print-Job. Il documento segue subito dopo i byte ritornati.
pub fn print_job(
    buf: &mut [u8],
    request_id: u32,
    printer_uri: &str,
    user: &str,
    job_name: &str,
    format: Format,
) -> Result<usize, Error> {
    let mut r = Request::new(buf, OP_PRINT_JOB, request_id)?;
    r.operation_preamble(printer_uri)?;
    r.text(TAG_NAME, "requesting-user-name", user)?;
    r.text(TAG_NAME, "job-name", job_name)?;
    r.text(TAG_MIME, "document-format", format.mime())?;
    r.finish()
}

/// Come stampare: vanno nel gruppo «job» di Print-Job. Una stampante che non conosce un attributo
/// lo ignora, perché non si chiede fedeltà assoluta (RFC 8011 §4.1.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JobOptions<'a> {
    pub copies: u32,
    /// Nome PWG del foglio («iso_a4_210x297mm»).
    pub media: &'a str,
    pub color: bool,
    pub duplex: bool,
}

/// Il foglio A4.
pub const MEDIA_A4: &str = "iso_a4_210x297mm";

/// Come [`print_job`], con le opzioni.
pub fn print_job_with(buf: &mut [u8], request_id: u32, uri: &str, user: &str, name: &str, format: Format, o: &JobOptions) -> Result<usize, Error> {
    let mut r = Request::new(buf, OP_PRINT_JOB, request_id)?;
    r.operation_preamble(uri)?;
    r.text(TAG_NAME, "requesting-user-name", user)?;
    r.text(TAG_NAME, "job-name", name)?;
    r.text(TAG_MIME, "document-format", format.mime())?;
    r.group(GROUP_JOB)?;
    r.integer(TAG_INTEGER, "copies", o.copies.clamp(1, 999) as i32)?;
    r.text(TAG_KEYWORD, "sides", if o.duplex { "two-sided-long-edge" } else { "one-sided" })?;
    r.text(TAG_KEYWORD, "media", o.media)?;
    r.text(TAG_KEYWORD, "print-color-mode", if o.color { "color" } else { "monochrome" })?;
    r.finish()
}

/// Un attributo letto da una risposta. Per i valori aggiuntivi `name` è quello del precedente.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attr<'a> {
    pub group: u8,
    pub tag: u8,
    pub name: &'a [u8],
    pub value: &'a [u8],
    /// Profondità nelle collezioni (0 = attributo di primo livello).
    pub depth: u8,
}

impl Attr<'_> {
    pub fn int(&self) -> Option<i32> {
        (self.value.len() == 4).then(|| i32::from_be_bytes([self.value[0], self.value[1], self.value[2], self.value[3]]))
    }
    pub fn boolean(&self) -> Option<bool> {
        (self.tag == TAG_BOOLEAN && self.value.len() == 1).then(|| self.value[0] != 0)
    }
    /// Risoluzione in punti per pollice. RFC 8010 §3.9: x, y (int32), unità (3 = dpi, 4 = dpcm).
    pub fn resolution(&self) -> Option<Resolution> {
        let v = self.value;
        if self.tag != TAG_RESOLUTION || v.len() != 9 {
            return None;
        }
        let x = i32::from_be_bytes([v[0], v[1], v[2], v[3]]);
        let y = i32::from_be_bytes([v[4], v[5], v[6], v[7]]);
        let (x, y) = match v[8] {
            3 => (x, y),
            4 => ((x * 254 + 50) / 100, (y * 254 + 50) / 100),
            _ => return None,
        };
        Some(Resolution { x: x as u32, y: y as u32 })
    }
}

/// Risposta IPP: intestazione e attributi da scorrere.
pub struct Response<'a> {
    pub version: (u8, u8),
    pub status: u16,
    pub request_id: u32,
    body: &'a [u8],
}

impl<'a> Response<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self, Error> {
        if data.len() < 9 {
            return Err(Error::Malformed);
        }
        Ok(Self {
            version: (data[0], data[1]),
            status: u16::from_be_bytes([data[2], data[3]]),
            request_id: u32::from_be_bytes([data[4], data[5], data[6], data[7]]),
            body: &data[8..],
        })
    }

    /// Stati 0x0000-0x00FF sono "successful" (RFC 8011 §B.1.2).
    pub fn ok(&self) -> bool {
        self.status <= 0x00FF
    }

    pub fn attrs(&self) -> Attrs<'a> {
        Attrs { data: self.body, pos: 0, group: 0, last: &[], depth: 0, done: false }
    }

    /// Dati dopo il tag di fine attributi (per esempio il documento di una risposta Get-Document).
    pub fn trailing(&self) -> Result<&'a [u8], Error> {
        let mut a = self.attrs();
        for r in a.by_ref() {
            r?;
        }
        if !a.done {
            return Err(Error::Malformed);
        }
        Ok(&a.data[a.pos..])
    }
}

pub struct Attrs<'a> {
    data: &'a [u8],
    pos: usize,
    group: u8,
    last: &'a [u8],
    depth: u8,
    done: bool,
}

impl<'a> Attrs<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let end = self.pos.checked_add(n).filter(|&e| e <= self.data.len()).ok_or(Error::Malformed)?;
        let s = &self.data[self.pos..end];
        self.pos = end;
        Ok(s)
    }
    fn u16(&mut self) -> Result<usize, Error> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]) as usize)
    }
}

impl<'a> Iterator for Attrs<'a> {
    type Item = Result<Attr<'a>, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if self.done {
                return None;
            }
            let tag = match self.take(1) {
                Ok(t) => t[0],
                Err(e) => {
                    self.done = true;
                    return Some(Err(e));
                }
            };
            if tag < 0x10 {
                if tag == GROUP_END {
                    self.done = true;
                    return None;
                }
                self.group = tag;
                continue;
            }
            let r = (|| {
                let n = self.u16()?;
                let name = self.take(n)?;
                let v = self.u16()?;
                let value = self.take(v)?;
                Ok((name, value))
            })();
            let (name, value) = match r {
                Ok(x) => x,
                Err(e) => {
                    self.done = true;
                    return Some(Err(e));
                }
            };
            let name = if name.is_empty() { self.last } else { name };
            let depth = self.depth;
            match tag {
                TAG_BEG_COLLECTION => self.depth = self.depth.saturating_add(1),
                TAG_END_COLLECTION => {
                    self.depth = self.depth.saturating_sub(1);
                    continue;
                }
                TAG_MEMBER_NAME => continue,
                _ => {}
            }
            if depth == 0 {
                self.last = name;
            }
            return Some(Ok(Attr { group: self.group, tag, name, value, depth }));
        }
    }
}

/// Formati di documento che il sistema sa riconoscere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    PwgRaster,
    Urf,
    Pdf,
    Jpeg,
    PostScript,
    Pcl,
    PclXl,
}

impl Format {
    pub const ALL: [Format; 7] =
        [Format::PwgRaster, Format::Urf, Format::Pdf, Format::Jpeg, Format::PostScript, Format::Pcl, Format::PclXl];

    pub fn mime(self) -> &'static str {
        match self {
            Format::PwgRaster => "image/pwg-raster",
            Format::Urf => "image/urf",
            Format::Pdf => "application/pdf",
            Format::Jpeg => "image/jpeg",
            Format::PostScript => "application/postscript",
            Format::Pcl => "application/vnd.hp-pcl",
            Format::PclXl => "application/vnd.hp-pclxl",
        }
    }

    /// Confronto senza maiuscole (le stampanti scrivono "application/vnd.hp-PCL").
    pub fn from_mime(m: &[u8]) -> Option<Format> {
        Format::ALL.into_iter().find(|f| m.eq_ignore_ascii_case(f.mime().as_bytes()))
    }

    const fn bit(self) -> u8 {
        1 << self as u8
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Resolution {
    pub x: u32,
    pub y: u32,
}

/// Spazi colore del raster. Nomi di PWG 5102.4 / PWG 5100.14 (`pwg-raster-document-type-supported`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RasterType {
    Black1,
    Sgray8,
    Srgb8,
}

impl RasterType {
    pub fn keyword(self) -> &'static str {
        match self {
            RasterType::Black1 => "black_1",
            RasterType::Sgray8 => "sgray_8",
            RasterType::Srgb8 => "srgb_8",
        }
    }
    const fn bit(self) -> u8 {
        1 << self as u8
    }
}

pub const MAX_RES: usize = 8;

/// Ciò che la stampante dichiara di saper fare.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Caps {
    formats: u8,
    pwg_types: u8,
    urf_types: u8,
    pub color: bool,
    pub duplex: bool,
    /// `printer-state`: 3 idle, 4 processing, 5 stopped. 0 se non dichiarato.
    pub state: i32,
    pwg_res: [Resolution; MAX_RES],
    n_pwg_res: usize,
    urf_res: [Resolution; MAX_RES],
    n_urf_res: usize,
}

impl Caps {
    /// Legge gli attributi di una risposta Get-Printer-Attributes.
    pub fn from_response(r: &Response) -> Result<Caps, Error> {
        let mut c = Caps::default();
        for a in r.attrs() {
            let a = a?;
            if a.depth != 0 {
                continue;
            }
            match a.name {
                b"document-format-supported" => {
                    if let Some(f) = Format::from_mime(a.value) {
                        c.formats |= f.bit();
                    }
                }
                b"pwg-raster-document-type-supported" => {
                    for t in [RasterType::Black1, RasterType::Sgray8, RasterType::Srgb8] {
                        if a.value == t.keyword().as_bytes() {
                            c.pwg_types |= t.bit();
                        }
                    }
                }
                b"pwg-raster-document-resolution-supported" => {
                    if let Some(res) = a.resolution() {
                        if c.n_pwg_res < MAX_RES {
                            c.pwg_res[c.n_pwg_res] = res;
                            c.n_pwg_res += 1;
                        }
                    }
                }
                b"urf-supported" => c.urf_keyword(a.value),
                b"color-supported" => c.color = a.boolean().unwrap_or(false),
                b"sides-supported" => c.duplex |= a.value.starts_with(b"two-sided"),
                b"printer-state" => c.state = a.int().unwrap_or(0),
                _ => {}
            }
        }
        Ok(c)
    }

    /// Parole chiave URF (Apple, pubblicate in PWG 5100.14 Appendice e nel codice di CUPS):
    /// W8 = grigio 8 bit, SRGB24 = sRGB 8 bit per canale, RS300-600 = risoluzioni. **Da verificare** su stampanti reali.
    fn urf_keyword(&mut self, k: &[u8]) {
        match k {
            b"W8" => self.urf_types |= RasterType::Sgray8.bit(),
            b"SRGB24" => self.urf_types |= RasterType::Srgb8.bit(),
            _ if k.starts_with(b"RS") => {
                for part in k[2..].split(|&b| b == b'-') {
                    if let Some(d) = parse_u32(part) {
                        if self.n_urf_res < MAX_RES {
                            self.urf_res[self.n_urf_res] = Resolution { x: d, y: d };
                            self.n_urf_res += 1;
                        }
                    }
                }
            }
            _ if k.starts_with(b"DM") => self.duplex = true,
            _ => {}
        }
    }

    pub fn supports(&self, f: Format) -> bool {
        self.formats & f.bit() != 0
    }
    pub fn pwg_resolutions(&self) -> &[Resolution] {
        &self.pwg_res[..self.n_pwg_res]
    }
    pub fn urf_resolutions(&self) -> &[Resolution] {
        &self.urf_res[..self.n_urf_res]
    }
    pub fn pwg_type(&self, t: RasterType) -> bool {
        self.pwg_types & t.bit() != 0
    }
    pub fn urf_type(&self, t: RasterType) -> bool {
        self.urf_types & t.bit() != 0
    }

    /// Sceglie come stampare: PWG Raster, poi URF. PDF, PostScript e PCL sono solo riconosciuti.
    /// `want_color`: l'utente vuole il colore. `max_dpi`: limite di memoria del chiamante.
    pub fn plan(&self, want_color: bool, max_dpi: u32) -> Plan {
        let pick = |res: &[Resolution]| {
            res.iter().filter(|r| r.x == r.y && r.x <= max_dpi).map(|r| r.x).max()
        };
        let color = |has: &dyn Fn(RasterType) -> bool| {
            if want_color && has(RasterType::Srgb8) {
                Some(RasterType::Srgb8)
            } else if has(RasterType::Sgray8) {
                Some(RasterType::Sgray8)
            } else if has(RasterType::Srgb8) {
                Some(RasterType::Srgb8)
            } else if has(RasterType::Black1) {
                Some(RasterType::Black1)
            } else {
                None
            }
        };
        if self.supports(Format::PwgRaster) {
            if let (Some(dpi), Some(t)) = (pick(self.pwg_resolutions()), color(&|t| self.pwg_type(t))) {
                return Plan::Raster { format: Format::PwgRaster, dpi, kind: t };
            }
        }
        if self.supports(Format::Urf) {
            // URF non ha black_1: solo W8 e SRGB24.
            if let (Some(dpi), Some(t)) = (pick(self.urf_resolutions()), color(&|t| t != RasterType::Black1 && self.urf_type(t))) {
                return Plan::Raster { format: Format::Urf, dpi, kind: t };
            }
        }
        for f in [Format::Pdf, Format::PostScript, Format::PclXl, Format::Pcl] {
            if self.supports(f) {
                return Plan::RecognizedOnly(f);
            }
        }
        Plan::Unsupported
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    /// Il sistema genera il raster da solo.
    Raster { format: Format, dpi: u32, kind: RasterType },
    /// Formato riconosciuto, ma il sistema non sa ancora generarlo.
    RecognizedOnly(Format),
    Unsupported,
}

pub(crate) fn parse_u32(s: &[u8]) -> Option<u32> {
    if s.is_empty() || s.len() > 9 {
        return None;
    }
    s.iter().try_fold(0u32, |a, &b| b.is_ascii_digit().then(|| a * 10 + (b - b'0') as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn richiesta_get_printer_attributes() {
        let mut buf = [0u8; 256];
        let n = get_printer_attributes(&mut buf, 7, "ipp://localhost/ipp/print", &["color-supported", "printer-state"]).unwrap();
        let b = &buf[..n];
        assert_eq!(&b[..8], &[2, 0, 0x00, 0x0B, 0, 0, 0, 7]);
        assert_eq!(b[8], GROUP_OPERATION);
        // Primo attributo: charset.
        assert_eq!(b[9], TAG_CHARSET);
        assert_eq!(&b[10..12], &[0, 18]);
        assert_eq!(&b[12..30], b"attributes-charset");
        assert_eq!(&b[30..32], &[0, 5]);
        assert_eq!(&b[32..37], b"utf-8");
        assert_eq!(*b.last().unwrap(), GROUP_END);
        // Il secondo valore di requested-attributes ha nome vuoto (RFC 8010 §3.1.5).
        let tail = b"\x44\x00\x00\x00\x0dprinter-state\x03";
        assert!(b.ends_with(tail));
    }

    #[test]
    fn richiesta_rilegge_se_stessa() {
        // Una richiesta è anche una risposta valida per il parser (stessa sintassi).
        let mut buf = [0u8; 256];
        let n = print_job(&mut buf, 1, "ipp://p/ipp/print", "utente", "prova", Format::PwgRaster).unwrap();
        let r = Response::parse(&buf[..n]).unwrap();
        let names: Vec<_> = r.attrs().map(|a| a.unwrap().name).collect();
        assert_eq!(
            names,
            [&b"attributes-charset"[..], b"attributes-natural-language", b"printer-uri", b"requesting-user-name", b"job-name", b"document-format"]
        );
        assert_eq!(r.trailing().unwrap(), &[] as &[u8]);
    }

    #[test]
    fn lavoro_con_opzioni() {
        let mut buf = [0u8; 512];
        let o = JobOptions { copies: 2, media: MEDIA_A4, color: false, duplex: false };
        let n = print_job_with(&mut buf, 3, "ipp://p/ipp/print", "utente", "prova", Format::Urf, &o).unwrap();
        let r = Response::parse(&buf[..n]).unwrap();
        let job: Vec<_> = r.attrs().map(|a| a.unwrap()).filter(|a| a.group == GROUP_JOB).collect();
        assert_eq!(job.iter().map(|a| a.name).collect::<Vec<_>>(), [&b"copies"[..], b"sides", b"media", b"print-color-mode"]);
        assert_eq!((job[0].int(), job[2].value, job[3].value), (Some(2), MEDIA_A4.as_bytes(), &b"monochrome"[..]));
    }

    #[test]
    fn buffer_piccolo() {
        let mut buf = [0u8; 20];
        assert_eq!(get_printer_attributes(&mut buf, 1, "ipp://x", &[]), Err(Error::Full));
    }

    /// Risposta costruita a mano come la manda una stampante IPP Everywhere.
    fn risposta_esempio(buf: &mut [u8]) -> usize {
        let mut r = Request::new(buf, 0x0000, 7).unwrap(); // status successful-ok
        r.operation_preamble("ipp://x").unwrap();
        r.group(GROUP_PRINTER).unwrap();
        for (i, m) in ["application/pdf", "image/pwg-raster", "image/urf", "application/vnd.hp-PCL"].iter().enumerate() {
            r.text(TAG_MIME, if i == 0 { "document-format-supported" } else { "" }, m).unwrap();
        }
        let res = |x: i32, unit: u8| {
            let mut v = [0u8; 9];
            v[..4].copy_from_slice(&x.to_be_bytes());
            v[4..8].copy_from_slice(&x.to_be_bytes());
            v[8] = unit;
            v
        };
        r.attr(TAG_RESOLUTION, "pwg-raster-document-resolution-supported", &res(300, 3)).unwrap();
        r.attr(TAG_RESOLUTION, "", &res(600, 3)).unwrap();
        r.attr(TAG_RESOLUTION, "", &res(472, 4)).unwrap(); // 472 dpcm ≈ 1199 dpi
        r.text(TAG_KEYWORD, "pwg-raster-document-type-supported", "sgray_8").unwrap();
        r.text(TAG_KEYWORD, "", "srgb_8").unwrap();
        for (i, k) in ["V1.4", "W8", "SRGB24", "RS300-600", "DM1"].iter().enumerate() {
            r.text(TAG_KEYWORD, if i == 0 { "urf-supported" } else { "" }, k).unwrap();
        }
        r.attr(TAG_BOOLEAN, "color-supported", &[1]).unwrap();
        // Una collezione: i membri non devono finire tra gli attributi di primo livello.
        r.attr(TAG_BEG_COLLECTION, "media-col-default", &[]).unwrap();
        r.attr(TAG_MEMBER_NAME, "", b"color-supported").unwrap();
        r.attr(TAG_BOOLEAN, "", &[0]).unwrap();
        r.attr(TAG_END_COLLECTION, "", &[]).unwrap();
        r.integer(TAG_ENUM, "printer-state", 3).unwrap();
        r.finish().unwrap()
    }

    #[test]
    fn capacita_dichiarate() {
        let mut buf = [0u8; 1024];
        let n = risposta_esempio(&mut buf);
        let r = Response::parse(&buf[..n]).unwrap();
        assert!(r.ok() && r.request_id == 7);
        let c = Caps::from_response(&r).unwrap();
        assert!(c.supports(Format::PwgRaster) && c.supports(Format::Urf) && c.supports(Format::Pcl));
        assert!(!c.supports(Format::PostScript));
        assert_eq!(c.pwg_resolutions(), &[Resolution { x: 300, y: 300 }, Resolution { x: 600, y: 600 }, Resolution { x: 1199, y: 1199 }]);
        assert!(c.pwg_type(RasterType::Srgb8) && !c.pwg_type(RasterType::Black1));
        assert!(c.urf_type(RasterType::Sgray8) && c.urf_type(RasterType::Srgb8));
        assert_eq!(c.urf_resolutions().len(), 2);
        assert!(c.color && c.duplex);
        assert_eq!(c.state, 3);
        assert_eq!(c.plan(true, 600), Plan::Raster { format: Format::PwgRaster, dpi: 600, kind: RasterType::Srgb8 });
        assert_eq!(c.plan(false, 300), Plan::Raster { format: Format::PwgRaster, dpi: 300, kind: RasterType::Sgray8 });
    }

    #[test]
    fn piano_di_ripiego() {
        let mut c = Caps::default();
        c.formats = Format::Urf.bit() | Format::Pcl.bit();
        c.urf_keyword(b"W8");
        c.urf_keyword(b"RS600");
        assert_eq!(c.plan(true, 1200), Plan::Raster { format: Format::Urf, dpi: 600, kind: RasterType::Sgray8 });
        c.formats = Format::Pcl.bit() | Format::PostScript.bit();
        assert_eq!(c.plan(true, 600), Plan::RecognizedOnly(Format::PostScript));
        assert_eq!(Caps::default().plan(true, 600), Plan::Unsupported);
    }

    #[test]
    fn risposta_troncata() {
        let mut buf = [0u8; 1024];
        let n = risposta_esempio(&mut buf);
        let r = Response::parse(&buf[..n - 5]).unwrap();
        assert!(r.attrs().any(|a| a.is_err()));
        assert_eq!(Response::parse(&[2, 0]).err(), Some(Error::Malformed));
    }
}
