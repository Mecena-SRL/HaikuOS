//! Descrittori USB: device, configuration, interface, endpoint, string, BOS, più quelli di classe
//! che servono al compositore (HID, funzionali CDC, IAD, compagno SuperSpeed).
//! Tutto little-endian esplicito; nessuna allocazione; ogni lunghezza è verificata (fail closed).

pub const DEVICE: u8 = 0x01;
pub const CONFIGURATION: u8 = 0x02;
pub const STRING: u8 = 0x03;
pub const INTERFACE: u8 = 0x04;
pub const ENDPOINT: u8 = 0x05;
pub const IAD: u8 = 0x0B;
pub const BOS: u8 = 0x0F;
pub const DEVICE_CAPABILITY: u8 = 0x10;
pub const HID: u8 = 0x21;
pub const HID_REPORT: u8 = 0x22;
pub const CS_INTERFACE: u8 = 0x24;
pub const CS_ENDPOINT: u8 = 0x25;
pub const HUB: u8 = 0x29;
pub const SS_HUB: u8 = 0x2A;
pub const SS_EP_COMPANION: u8 = 0x30;

/// Interfacce e endpoint al massimo in una configurazione (spazio fisso).
pub const MAX_IFACES: usize = 16;
pub const MAX_EPS: usize = 8;
pub const MAX_IADS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Meno byte di quanti il descrittore ne dichiara.
    Truncated,
    /// `bLength` impossibile (sotto 2, o sotto il minimo del tipo).
    BadLength,
    /// Tipo inatteso al suo posto (es. endpoint prima di un'interfaccia).
    BadType,
    /// Più interfacce o endpoint dello spazio previsto.
    TooMany,
}

fn le16(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}

/// Un descrittore grezzo: tipo e byte (compresi `bLength` e `bDescriptorType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Desc<'a> {
    pub kind: u8,
    pub bytes: &'a [u8],
}

/// Iteratore sui descrittori concatenati (configurazione, BOS). Si ferma al primo errore,
/// che restituisce una volta.
pub struct Iter<'a> {
    b: &'a [u8],
    i: usize,
    done: bool,
}

/// Descrittori in `b`, uno dopo l'altro. È l'interfaccia comune per i crate di classe:
/// prendono i byte della configurazione e cercano i loro tipi.
pub fn iter(b: &[u8]) -> Iter<'_> {
    Iter { b, i: 0, done: false }
}

impl<'a> Iterator for Iter<'a> {
    type Item = Result<Desc<'a>, Error>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.done || self.i >= self.b.len() {
            return None;
        }
        let rest = &self.b[self.i..];
        if rest.len() < 2 {
            self.done = true;
            return Some(Err(Error::Truncated));
        }
        let len = rest[0] as usize;
        if len < 2 {
            self.done = true;
            return Some(Err(Error::BadLength));
        }
        if len > rest.len() {
            self.done = true;
            return Some(Err(Error::Truncated));
        }
        self.i += len;
        Some(Ok(Desc { kind: rest[1], bytes: &rest[..len] }))
    }
}

/// Descrittore di dispositivo (18 byte).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Device {
    pub usb: u16,
    pub class: u8,
    pub sub: u8,
    pub proto: u8,
    pub mps0: u8,
    pub vendor: u16,
    pub product: u16,
    pub release: u16,
    pub i_manufacturer: u8,
    pub i_product: u8,
    pub i_serial: u8,
    pub configs: u8,
}

/// Device descriptor. Bastano 8 byte per `mps0` (primo passo dell'enumerazione): con meno di 18
/// il resto resta a zero e `complete` lo dice.
pub fn parse_device(b: &[u8]) -> Result<(Device, bool), Error> {
    if b.len() < 8 {
        return Err(Error::Truncated);
    }
    if b[1] != DEVICE {
        return Err(Error::BadType);
    }
    if b[0] < 18 {
        return Err(Error::BadLength);
    }
    let mut d = Device { usb: le16(b, 2), class: b[4], sub: b[5], proto: b[6], mps0: b[7], ..Device::default() };
    let complete = b.len() >= 18;
    if complete {
        d.vendor = le16(b, 8);
        d.product = le16(b, 10);
        d.release = le16(b, 12);
        d.i_manufacturer = b[14];
        d.i_product = b[15];
        d.i_serial = b[16];
        d.configs = b[17];
    }
    Ok((d, complete))
}

/// Tipo di trasferimento di un endpoint (bit 0-1 di `bmAttributes`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transfer {
    Control,
    Isochronous,
    Bulk,
    Interrupt,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Endpoint {
    pub addr: u8,
    pub attrs: u8,
    /// `wMaxPacketSize` così com'è (bit 11-12: transazioni in più per micro-frame).
    pub max_packet: u16,
    pub interval: u8,
    /// Dal compagno SuperSpeed: burst (0..=15) e attributi.
    pub ss_burst: u8,
    pub ss_attrs: u8,
    /// UAS: a cosa serve il tubo (1 comandi, 2 stato, 3 dati in entrata, 4 in uscita); 0 se non è UAS.
    pub uas_pipe: u8,
}

impl Endpoint {
    pub fn number(&self) -> u8 {
        self.addr & 0x0F
    }
    pub fn is_in(&self) -> bool {
        self.addr & 0x80 != 0
    }
    pub fn transfer(&self) -> Transfer {
        match self.attrs & 3 {
            0 => Transfer::Control,
            1 => Transfer::Isochronous,
            2 => Transfer::Bulk,
            _ => Transfer::Interrupt,
        }
    }
    /// Byte per pacchetto.
    pub fn packet(&self) -> u16 {
        self.max_packet & 0x7FF
    }
}

/// Interfaccia (una impostazione alternativa) con i suoi endpoint e i descrittori di classe letti.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Interface {
    pub number: u8,
    pub alt: u8,
    pub class: u8,
    pub sub: u8,
    pub proto: u8,
    pub i_name: u8,
    pub eps: [Endpoint; MAX_EPS],
    pub n_eps: u8,
    /// Endpoint dichiarati da `bNumEndpoints`: se diverso da `n_eps` il descrittore mente.
    pub declared_eps: u8,
    /// HID: lunghezza del report descriptor (dal descrittore 0x21).
    pub hid_report_len: Option<u16>,
    /// CDC: interfaccia di controllo e prima subordinata (functional "union").
    pub cdc_union: Option<(u8, u8)>,
    /// CDC-ACM: capacità (functional descriptor ACM).
    pub acm_caps: Option<u8>,
}

impl Interface {
    pub fn endpoints(&self) -> &[Endpoint] {
        &self.eps[..self.n_eps as usize]
    }
    /// Primo endpoint del tipo e direzione richiesti.
    pub fn find(&self, t: Transfer, input: bool) -> Option<Endpoint> {
        self.endpoints().iter().copied().find(|e| e.transfer() == t && e.is_in() == input)
    }
}

/// Associazione di interfacce (IAD): prima interfaccia, quante, classe della funzione.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Assoc {
    pub first: u8,
    pub count: u8,
    pub class: u8,
    pub sub: u8,
    pub proto: u8,
}

/// Configurazione intera, con tutte le impostazioni alternative.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Config {
    pub value: u8,
    pub attrs: u8,
    /// Unità di 2 mA (USB 2) o 8 mA (SuperSpeed), come nel descrittore.
    pub max_power: u8,
    pub declared_ifaces: u8,
    pub i_name: u8,
    pub ifaces: [Interface; MAX_IFACES],
    pub n: u8,
    pub assocs: [Assoc; MAX_IADS],
    pub n_assocs: u8,
}

impl Config {
    /// Tutte le interfacce, alternative comprese.
    pub fn all(&self) -> &[Interface] {
        &self.ifaces[..self.n as usize]
    }
    /// Solo le impostazioni alternative 0 (quelle attive dopo SET_CONFIGURATION).
    pub fn primary(&self) -> impl Iterator<Item = &Interface> {
        self.all().iter().filter(|i| i.alt == 0)
    }
    pub fn get(&self, number: u8, alt: u8) -> Option<&Interface> {
        self.all().iter().find(|i| i.number == number && i.alt == alt)
    }
    /// Quante impostazioni alternative ha l'interfaccia `number`.
    pub fn alts(&self, number: u8) -> usize {
        self.all().iter().filter(|i| i.number == number).count()
    }
    pub fn assocs(&self) -> &[Assoc] {
        &self.assocs[..self.n_assocs as usize]
    }
    pub fn self_powered(&self) -> bool {
        self.attrs & 0x40 != 0
    }
    pub fn remote_wakeup(&self) -> bool {
        self.attrs & 0x20 != 0
    }
}

/// Configuration descriptor con tutto ciò che segue (`wTotalLength` byte).
pub fn parse_config(b: &[u8]) -> Result<Config, Error> {
    if b.len() < 9 {
        return Err(Error::Truncated);
    }
    if b[1] != CONFIGURATION {
        return Err(Error::BadType);
    }
    if b[0] < 9 {
        return Err(Error::BadLength);
    }
    let total = le16(b, 2) as usize;
    if total < 9 {
        return Err(Error::BadLength);
    }
    if total > b.len() {
        return Err(Error::Truncated);
    }
    let mut c = Config { declared_ifaces: b[4], value: b[5], i_name: b[6], attrs: b[7], max_power: b[8], ..Config::default() };
    let mut cur: Option<usize> = None;
    let mut last_ep = false;
    for d in iter(&b[..total]).skip(1) {
        let d = d?;
        let x = d.bytes;
        match d.kind {
            INTERFACE => {
                if x.len() < 9 {
                    return Err(Error::BadLength);
                }
                if c.n as usize == MAX_IFACES {
                    return Err(Error::TooMany);
                }
                let i = Interface {
                    number: x[2],
                    alt: x[3],
                    declared_eps: x[4],
                    class: x[5],
                    sub: x[6],
                    proto: x[7],
                    i_name: x[8],
                    ..Interface::default()
                };
                c.ifaces[c.n as usize] = i;
                cur = Some(c.n as usize);
                c.n += 1;
                last_ep = false;
            }
            ENDPOINT => {
                if x.len() < 7 {
                    return Err(Error::BadLength);
                }
                let i = cur.ok_or(Error::BadType)?;
                let f = &mut c.ifaces[i];
                if f.n_eps as usize == MAX_EPS {
                    return Err(Error::TooMany);
                }
                if x[2] & 0x0F == 0 {
                    return Err(Error::BadType); // EP0 non si dichiara
                }
                f.eps[f.n_eps as usize] = Endpoint { addr: x[2], attrs: x[3], max_packet: le16(x, 4), interval: x[6], ss_burst: 0, ss_attrs: 0, uas_pipe: 0 };
                f.n_eps += 1;
                last_ep = true;
            }
            SS_EP_COMPANION => {
                if x.len() < 6 {
                    return Err(Error::BadLength);
                }
                let i = cur.ok_or(Error::BadType)?;
                if !last_ep {
                    return Err(Error::BadType);
                }
                let f = &mut c.ifaces[i];
                let e = &mut f.eps[f.n_eps as usize - 1];
                e.ss_burst = x[2].min(15);
                e.ss_attrs = x[3];
            }
            // Pipe Usage: sta dopo l'endpoint (e il suo compagno SuperSpeed) di un'interfaccia UAS.
            0x24 if last_ep && x.len() >= 4 && cur.is_some_and(|i| c.ifaces[i].class == 0x08 && c.ifaces[i].proto == 0x62) => {
                let f = &mut c.ifaces[cur.ok_or(Error::BadType)?];
                f.eps[f.n_eps as usize - 1].uas_pipe = x[2];
            }
            IAD => {
                if x.len() < 8 {
                    return Err(Error::BadLength);
                }
                if c.n_assocs as usize == MAX_IADS {
                    return Err(Error::TooMany);
                }
                c.assocs[c.n_assocs as usize] = Assoc { first: x[2], count: x[3], class: x[4], sub: x[5], proto: x[6] };
                c.n_assocs += 1;
            }
            HID => {
                let i = cur.ok_or(Error::BadType)?;
                if x.len() < 9 {
                    return Err(Error::BadLength);
                }
                // bNumDescriptors, poi coppie (tipo, lunghezza): si cerca il report descriptor.
                let n = x[5] as usize;
                if x.len() < 6 + 3 * n {
                    return Err(Error::Truncated);
                }
                let f = &mut c.ifaces[i];
                f.hid_report_len = (0..n).map(|k| 6 + 3 * k).find(|&o| x[o] == HID_REPORT).map(|o| le16(x, o + 1));
            }
            CS_INTERFACE => {
                if let (Some(i), true) = (cur, x.len() >= 3) {
                    let f = &mut c.ifaces[i];
                    match x[2] {
                        0x02 if x.len() >= 4 => f.acm_caps = Some(x[3]),
                        0x06 if x.len() >= 5 => f.cdc_union = Some((x[3], x[4])),
                        _ => {}
                    }
                }
            }
            _ => {} // altri descrittori di classe o vendor: restano nei byte, senza significato
        }
    }
    Ok(c)
}

/// Stringa USB (UTF-16LE) in UTF-8 dentro `out`. Caratteri fuori dal piano base → '?'.
/// Ritorna i byte scritti; tronca se `out` è piccolo (mai a metà carattere).
pub fn parse_string(b: &[u8], out: &mut [u8]) -> Result<usize, Error> {
    if b.len() < 2 {
        return Err(Error::Truncated);
    }
    if b[1] != STRING {
        return Err(Error::BadType);
    }
    let len = (b[0] as usize).min(b.len());
    if len < 2 || len % 2 != 0 {
        return Err(Error::BadLength);
    }
    let mut n = 0;
    for k in (2..len).step_by(2) {
        let u = le16(b, k);
        let c = match u {
            0xD800..=0xDFFF => '?',
            _ => char::from_u32(u as u32).unwrap_or('?'),
        };
        let w = c.len_utf8();
        if n + w > out.len() {
            break;
        }
        c.encode_utf8(&mut out[n..]);
        n += w;
    }
    Ok(n)
}

/// Prima lingua dichiarata dalla stringa 0 (es. 0x0409 inglese USA).
pub fn first_lang(b: &[u8]) -> Option<u16> {
    (b.len() >= 4 && b[1] == STRING && b[0] >= 4).then(|| le16(b, 2))
}

/// Capacità lette dal BOS (Binary device Object Store, USB 2.01+).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bos {
    /// Tipi di capacità trovati, in ordine.
    pub kinds: [u8; 8],
    pub n: u8,
    /// USB 2.0 extension: Link Power Management.
    pub lpm: bool,
    /// SuperSpeed: velocità supportate (bitmap) se presente.
    pub ss_speeds: Option<u16>,
    /// SuperSpeedPlus presente.
    pub ssp: bool,
    pub container_id: Option<[u8; 16]>,
}

impl Bos {
    pub fn kinds(&self) -> &[u8] {
        &self.kinds[..self.n as usize]
    }
}

/// Lunghezza totale del BOS dai primi 5 byte (per la seconda lettura).
pub fn bos_total(b: &[u8]) -> Result<u16, Error> {
    if b.len() < 5 {
        return Err(Error::Truncated);
    }
    if b[1] != BOS {
        return Err(Error::BadType);
    }
    Ok(le16(b, 2))
}

pub fn parse_bos(b: &[u8]) -> Result<Bos, Error> {
    let total = bos_total(b)? as usize;
    if b[0] < 5 || total < 5 {
        return Err(Error::BadLength);
    }
    if total > b.len() {
        return Err(Error::Truncated);
    }
    let mut r = Bos::default();
    for d in iter(&b[..total]).skip(1) {
        let d = d?;
        let x = d.bytes;
        if d.kind != DEVICE_CAPABILITY || x.len() < 3 {
            continue;
        }
        if (r.n as usize) < r.kinds.len() {
            r.kinds[r.n as usize] = x[2];
            r.n += 1;
        }
        match x[2] {
            0x02 if x.len() >= 7 => r.lpm = u32::from_le_bytes([x[3], x[4], x[5], x[6]]) & 2 != 0,
            0x03 if x.len() >= 10 => r.ss_speeds = Some(le16(x, 4)),
            0x04 if x.len() >= 20 => {
                let mut id = [0u8; 16];
                id.copy_from_slice(&x[4..20]);
                r.container_id = Some(id);
            }
            0x0A => r.ssp = true,
            _ => {}
        }
    }
    Ok(r)
}
