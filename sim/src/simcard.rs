//! SIM (UICC) nel simulatore: APDU ISO 7816-4 in forma corta, lettura di file trasparenti,
//! PIN (VERIFY), decodifica di ICCID e IMSI. Il lettore reale sta dietro il trait `Transport`.
//! Nessun heap, solo `core`. Regole: docs/telefono-radio-sim.md.

use crate::resource::{Arch, Kind, Manifest, Microkernel, Status};

pub const SIM_MANIFEST: Manifest = Manifest {
    name: "sim-uicc-generic",
    kind: Kind::Sim,
    archs: &[Arch::Arm64],
    required: false,
    bytes: 4096,
    queue_depth: 4,
    deps: &[],
};

/// Massimo APDU in forma corta: 4 di intestazione, 1 di Lc, 255 di dati, 1 di Le.
pub const APDU_MAX: usize = 4 + 1 + 255 + 1;
/// Massimo risposta: 256 di dati più SW1 SW2.
pub const RESP_MAX: usize = 256 + 2;
/// Offset massimo di READ BINARY (15 bit).
pub const OFFSET_MAX: usize = 0x7FFF;

pub const CLA: u8 = 0x00;
pub const INS_VERIFY: u8 = 0x20;
pub const INS_UNBLOCK: u8 = 0x2C;
pub const INS_SELECT: u8 = 0xA4;
pub const INS_READ_BINARY: u8 = 0xB0;
pub const INS_GET_RESPONSE: u8 = 0xC0;

pub const FID_MF: u16 = 0x3F00;
pub const FID_DF_GSM: u16 = 0x7F20;
pub const EF_ICCID: u16 = 0x2FE2;
pub const EF_IMSI: u16 = 0x6F07;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApduError {
    /// Dati oltre 255 byte.
    Lc,
    /// Le fuori da 1..=256.
    Le,
    /// Buffer di uscita troppo piccolo.
    Buffer,
    /// Risposta più corta di SW1 SW2.
    Short,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SimError {
    Apdu(ApduError),
    /// Stato inatteso dalla carta (SW1 SW2).
    Status(u16),
    /// Il lettore non risponde.
    Transport,
    /// PIN errato: tentativi rimasti.
    PinWrong(u8),
    PinBlocked,
    /// PUK errato: tentativi rimasti.
    PukWrong(u8),
    PukBlocked,
    /// PIN fuori da 4..=8 cifre.
    BadPin,
    /// ICCID o IMSI malformati, o parametri fuori limite.
    BadData,
}

impl From<ApduError> for SimError {
    fn from(e: ApduError) -> Self {
        SimError::Apdu(e)
    }
}

/// Comando in forma corta. `le` è `None` se non ci si aspettano byte, altrimenti 1..=256.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command<'a> {
    pub cla: u8,
    pub ins: u8,
    pub p1: u8,
    pub p2: u8,
    pub data: &'a [u8],
    pub le: Option<usize>,
}

/// Scrive il comando in `out` e ritorna la lunghezza. 256 si codifica come 0x00.
pub fn encode(c: &Command, out: &mut [u8]) -> Result<usize, ApduError> {
    if c.data.len() > 255 {
        return Err(ApduError::Lc);
    }
    if let Some(le) = c.le {
        if le == 0 || le > 256 {
            return Err(ApduError::Le);
        }
    }
    let n = 4 + if c.data.is_empty() { 0 } else { 1 + c.data.len() } + usize::from(c.le.is_some());
    if out.len() < n {
        return Err(ApduError::Buffer);
    }
    out[..4].copy_from_slice(&[c.cla, c.ins, c.p1, c.p2]);
    let mut i = 4;
    if !c.data.is_empty() {
        out[i] = c.data.len() as u8;
        out[i + 1..i + 1 + c.data.len()].copy_from_slice(c.data);
        i += 1 + c.data.len();
    }
    if let Some(le) = c.le {
        out[i] = if le == 256 { 0 } else { le as u8 };
        i += 1;
    }
    Ok(i)
}

/// Risposta: dati più SW1 SW2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Response<'a> {
    pub data: &'a [u8],
    pub sw: u16,
}

pub fn parse(r: &[u8]) -> Result<Response<'_>, ApduError> {
    if r.len() < 2 {
        return Err(ApduError::Short);
    }
    let n = r.len() - 2;
    Ok(Response { data: &r[..n], sw: (u16::from(r[n]) << 8) | u16::from(r[n + 1]) })
}

/// Il lettore: invia un APDU codificato, scrive la risposta (dati + SW) in `resp`, ritorna i byte.
pub trait Transport {
    fn transmit(&mut self, apdu: &[u8], resp: &mut [u8]) -> Result<usize, SimError>;
}

/// Sequenza di cifre (valori 0..=9), a capacità fissa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Digits<const N: usize> {
    pub d: [u8; N],
    pub len: usize,
}

impl<const N: usize> Digits<N> {
    pub const fn new() -> Self {
        Digits { d: [0; N], len: 0 }
    }
    fn push(&mut self, v: u8) -> Result<(), SimError> {
        if v > 9 || self.len == N {
            return Err(SimError::BadData);
        }
        self.d[self.len] = v;
        self.len += 1;
        Ok(())
    }
    pub fn digits(&self) -> &[u8] {
        &self.d[..self.len]
    }
}

/// ICCID (EF 2FE2): 10 byte BCD con nibble invertiti. Filler `F` solo nell'ultimo nibble.
pub fn decode_iccid(rec: &[u8]) -> Result<Digits<20>, SimError> {
    if rec.len() != 10 {
        return Err(SimError::BadData);
    }
    let mut out = Digits::new();
    for (i, &b) in rec.iter().enumerate() {
        out.push(b & 0x0F)?;
        let hi = b >> 4;
        if hi == 0x0F {
            if i != rec.len() - 1 {
                return Err(SimError::BadData);
            }
        } else {
            out.push(hi)?;
        }
    }
    if out.len < 19 {
        return Err(SimError::BadData);
    }
    Ok(out)
}

/// IMSI (EF 6F07), TS 31.102: byte 0 = lunghezza; byte 1 = tipo (001 = IMSI) nei bit bassi,
/// bit 0x08 = numero di cifre dispari, cifra 1 nel nibble alto. Poi due cifre per byte
/// (prima il nibble basso). Filler `F` solo nell'ultimo nibble alto se le cifre sono pari.
pub fn decode_imsi(rec: &[u8]) -> Result<Digits<15>, SimError> {
    let l = *rec.first().ok_or(SimError::BadData)? as usize;
    if l == 0 || l > 8 || rec.len() < 1 + l {
        return Err(SimError::BadData);
    }
    let b = &rec[1..=l];
    if b[0] & 0x07 != 0x01 {
        return Err(SimError::BadData);
    }
    let odd = b[0] & 0x08 != 0;
    let mut out = Digits::new();
    out.push(b[0] >> 4)?;
    for (i, &x) in b[1..].iter().enumerate() {
        out.push(x & 0x0F)?;
        let hi = x >> 4;
        if hi == 0x0F {
            if i != b.len() - 2 || odd {
                return Err(SimError::BadData);
            }
        } else {
            out.push(hi)?;
        }
    }
    if out.len < 6 || (out.len % 2 == 1) != odd {
        return Err(SimError::BadData);
    }
    Ok(out)
}

/// Carta UICC su un trasporto. Ogni scambio passa da qui: un solo punto di ingresso.
pub struct Uicc<T: Transport> {
    t: T,
}

impl<T: Transport> Uicc<T> {
    pub fn new(t: T) -> Self {
        Uicc { t }
    }

    /// Restituisce il lettore (utile per ispezionare gli APDU nei test).
    pub fn into_transport(self) -> T {
        self.t
    }

    /// Invia un comando e ritorna (byte di dati nel buffer, SW).
    fn exchange(&mut self, c: &Command, buf: &mut [u8]) -> Result<(usize, u16), SimError> {
        let mut apdu = [0u8; APDU_MAX];
        let n = encode(c, &mut apdu)?;
        let got = self.t.transmit(&apdu[..n], buf)?;
        let r = parse(&buf[..got])?;
        Ok((r.data.len(), r.sw))
    }

    fn select(&mut self, fid: u16) -> Result<(), SimError> {
        let mut buf = [0u8; RESP_MAX];
        let c = Command { cla: CLA, ins: INS_SELECT, p1: 0x00, p2: 0x04, data: &fid.to_be_bytes(), le: None };
        let (_, sw) = self.exchange(&c, &mut buf)?;
        match sw {
            0x9000 => Ok(()),
            s if s & 0xFF00 == 0x6100 => {
                // La carta ignora P2=04 e ha dati pronti: li scarta con GET RESPONSE.
                let g = Command { cla: CLA, ins: INS_GET_RESPONSE, p1: 0, p2: 0, data: &[], le: Some(le_of(s)) };
                match self.exchange(&g, &mut buf)?.1 {
                    0x9000 => Ok(()),
                    s => Err(SimError::Status(s)),
                }
            }
            s => Err(SimError::Status(s)),
        }
    }

    /// Seleziona il percorso (DF poi EF) e legge il file trasparente in `out`. Ritorna i byte letti.
    /// Si ferma a fine file (6282 o 6B00). Un file più corto di `out` non è un errore.
    pub fn read_file(&mut self, path: &[u16], out: &mut [u8]) -> Result<usize, SimError> {
        if out.len() > OFFSET_MAX {
            return Err(SimError::BadData);
        }
        let (last, dirs) = path.split_last().ok_or(SimError::BadData)?;
        for d in dirs {
            self.select(*d)?;
        }
        self.select(*last)?;
        let mut buf = [0u8; RESP_MAX];
        let mut off = 0usize;
        while off < out.len() {
            let mut want = core::cmp::min(256, out.len() - off);
            loop {
                let c = Command {
                    cla: CLA,
                    ins: INS_READ_BINARY,
                    p1: (off >> 8) as u8,
                    p2: off as u8,
                    data: &[],
                    le: Some(want),
                };
                let (n, sw) = self.exchange(&c, &mut buf)?;
                match sw {
                    0x9000 | 0x6282 => {
                        let k = core::cmp::min(n, out.len() - off);
                        out[off..off + k].copy_from_slice(&buf[..k]);
                        off += k;
                        if sw == 0x6282 || k == 0 {
                            return Ok(off);
                        }
                        break;
                    }
                    0x6B00 => return Ok(off),
                    s if s & 0xFF00 == 0x6C00 => want = le_of(s),
                    s => return Err(SimError::Status(s)),
                }
            }
        }
        Ok(off)
    }

    /// VERIFY CHV1 (PIN): cifre in nibble BCD, riempimento `F`, 8 byte.
    pub fn verify_pin(&mut self, pin: &[u8]) -> Result<(), SimError> {
        if !(4..=8).contains(&pin.len()) || pin.iter().any(|&d| d > 9) {
            return Err(SimError::BadPin);
        }
        let mut data = [0u8; 8];
        pack(pin, &mut data);
        let mut buf = [0u8; RESP_MAX];
        let c = Command { cla: CLA, ins: INS_VERIFY, p1: 0, p2: 1, data: &data, le: None };
        match self.exchange(&c, &mut buf)?.1 {
            0x9000 => Ok(()),
            0x6983 => Err(SimError::PinBlocked),
            s if s & 0xFFF0 == 0x63C0 => Err(SimError::PinWrong((s & 0x0F) as u8)),
            s => Err(SimError::Status(s)),
        }
    }

    /// UNBLOCK CHV1 (PUK): PUK di 8 cifre seguito dal nuovo PIN. Riapre il PIN bloccato.
    pub fn unblock_pin(&mut self, puk: &[u8], new_pin: &[u8]) -> Result<(), SimError> {
        if puk.len() != 8 || puk.iter().any(|&d| d > 9) {
            return Err(SimError::BadPin);
        }
        if !(4..=8).contains(&new_pin.len()) || new_pin.iter().any(|&d| d > 9) {
            return Err(SimError::BadPin);
        }
        let mut data = [0u8; 16];
        pack(puk, &mut data[..8]);
        pack(new_pin, &mut data[8..]);
        let mut buf = [0u8; RESP_MAX];
        let c = Command { cla: CLA, ins: INS_UNBLOCK, p1: 0, p2: 1, data: &data, le: None };
        match self.exchange(&c, &mut buf)?.1 {
            0x9000 => Ok(()),
            0x6983 => Err(SimError::PukBlocked),
            s if s & 0xFFF0 == 0x63C0 => Err(SimError::PukWrong((s & 0x0F) as u8)),
            s => Err(SimError::Status(s)),
        }
    }
}

/// Cifre decimali in nibble BCD, riempimento `F`, nel buffer `out` (la metà di cifre è `out.len()*2`).
fn pack(digits: &[u8], out: &mut [u8]) {
    out.fill(0xFF);
    for (i, &d) in digits.iter().enumerate() {
        if i % 2 == 0 {
            out[i / 2] = (out[i / 2] & 0x0F) | (d << 4);
        } else {
            out[i / 2] = (out[i / 2] & 0xF0) | d;
        }
    }
}

/// Lunghezza da SW1 SW2 = 6Cxx o 61xx: 0 vale 256.
fn le_of(sw: u16) -> usize {
    match (sw & 0xFF) as usize {
        0 => 256,
        n => n,
    }
}

impl<T: Transport> Microkernel for Uicc<T> {
    fn manifest(&self) -> Manifest {
        SIM_MANIFEST
    }
    fn status(&self) -> Status {
        Status::Ready
    }
}
