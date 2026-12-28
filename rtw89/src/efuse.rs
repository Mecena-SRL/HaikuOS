//! Memoria di fabbrica della scheda (eFuse): indirizzo MAC, paese, modello di radio e tarature.
use crate::cal::Tssi;
use crate::io::{Io, Model};
use haiku_nicdrv::{mac_ok, Hw};

/// Byte fisici con i dati a blocchi; i primi e gli ultimi quattro sono riservati.
const PHYSICAL: usize = 1216;
const LOGICAL: usize = 2048;
/// Zona delle tarature della radio, fuori dai blocchi.
const CAP: usize = 0x580;
const CAP_LEN: usize = 128;

#[derive(Clone, Copy, Default)]
pub struct Efuse {
    pub mac: [u8; 6],
    pub country: [u8; 2],
    /// Modello di radio: sceglie le righe delle tabelle del firmware.
    pub rfe: u8,
    pub xtal: u8,
    pub tssi: [Tssi; 2],
    /// Scarti di guadagno per percorso: 2.4 CCK, 2.4 OFDM, 5 GHz bassa, media, alta.
    pub gain: Option<[[i8; 5]; 2]>,
    /// Compensazioni per percorso: 2.4, 5 bassa, (vuoto), 5 media, 5 alta.
    pub comp: Option<[[i8; 5]; 2]>,
    pub thermal_trim: Option<[u8; 2]>,
    pub bias_trim: Option<[u8; 2]>,
    /// Taratura del convertitore di ricezione (RTL8851BE).
    pub adc: u8,
    /// La scheda ha caricato la memoria da sola, e la taratura dell'alimentazione è scritta.
    pub loaded: bool,
    pub power_k: bool,
    /// Chiave d'avvio bruciata: la scheda vuole firme che il file del firmware non porta.
    pub locked: bool,
}

fn high(b: u8) -> i8 {
    b as i8 >> 4
}
fn low(b: u8) -> i8 {
    (b << 4) as i8 >> 4
}

impl Efuse {
    pub fn read<H: Hw>(io: &mut Io<H>) -> Option<Self> {
        let loaded = io.r16(0xa) & 0x20 != 0;
        let mut phy = [0xff; PHYSICAL];
        let (mut cap, mut key) = ([0xff; CAP_LEN], [0xff; 2]);
        io.otp_power(true);
        let ok = io.otp(0, &mut phy) && io.otp(CAP, &mut cap) && io.otp(0x5ec, &mut key);
        io.otp_power(false);
        if !ok {
            return None;
        }
        let map = expand(&phy)?;
        let mut e = Self::parse(&map, &cap, io.model)?;
        // La metà bassa del primo byte dice il tipo di chiave; altri valori non bloccano la scheda.
        e.locked = key != [0xff; 2] && matches!(key[0] & 0xf, 6 | 9 | 0xa | 0xc | 0xf);
        e.loaded = loaded;
        Some(e)
    }

    fn parse(m: &[u8; LOGICAL], cap: &[u8; CAP_LEN], model: Model) -> Option<Self> {
        let c = |a: usize| cap[a - CAP];
        let mut e = Efuse {
            mac: m[0x400..0x406].try_into().ok()?,
            country: [m[0x2cb], m[0x2cc]],
            rfe: m[0x2ca],
            xtal: m[0x2b9] & 0x7f,
            power_k: c(0x5e9) == 0xaa,
            adc: c(0x5af) & 0x1f,
            ..Default::default()
        };
        if !mac_ok(&e.mac) {
            return None;
        }
        let mut trim = [[0u8; 8]; 2];
        for (path, first) in [0x5d6, 0x5ab].into_iter().enumerate() {
            for (j, t) in trim[path].iter_mut().enumerate() {
                *t = c(first - j);
            }
        }
        // La scheda a un percorso solo non ha i dati dell'altro: lì c'è altro.
        let paths = model.paths();
        if trim[..paths].iter().flatten().all(|&t| t == 0xff) {
            trim = [[0; 8]; 2];
        }
        for (path, t) in e.tssi.iter_mut().enumerate() {
            let at = 0x210 + path * 0x2a;
            // Sette byte vuoti fra i gruppi a 2.4 e quelli a 5 GHz.
            t.cck = core::array::from_fn(|i| m[at + i] as i8);
            t.ofdm = core::array::from_fn(|i| m[at + 6 + i + if i < 5 { 0 } else { 7 }] as i8);
            t.trim = trim[path].map(|v| v as i8);
            t.thermal = m[0x2d0 + path];
        }
        let gain = [0x2d6, 0x2d4, 0x2d8, 0x2da, 0x2dc].map(|a| m[a]);
        if gain != [0xff; 5] {
            e.gain = Some([gain.map(high), gain.map(low)]);
        }
        let comp = [[0x5bb, 0x5ba, 0, 0x5b9, 0x5b8], [0x590, 0x58f, 0, 0x58e, 0x58d]]
            .map(|p| p.map(|a: usize| if a == 0 { 0 } else { c(a) }));
        if comp[..paths].iter().any(|p| [0, 1, 3, 4].iter().any(|&i| p[i] != 0xff)) {
            e.comp = Some(comp.map(|p| p.map(low)));
        }
        let pair = |a: usize, b: usize| Some([c(a), c(b)]).filter(|p| p[..paths].iter().any(|&v| v != 0xff));
        (e.thermal_trim, e.bias_trim) = (pair(0x5df, 0x5dc), pair(0x5de, 0x5db));
        Some(e)
    }
}

/// Da fisica a logica: blocchi da otto byte, ognuno con due byte d'intestazione (numero, parole
/// presenti) e le parole scritte. Un blocco riscritto vale più del precedente.
fn expand(phy: &[u8; PHYSICAL]) -> Option<[u8; LOGICAL]> {
    let mut map = [0xff; LOGICAL];
    let end = PHYSICAL - 4;
    let mut at = 4;
    while at + 1 < end {
        let (a, b) = (phy[at], phy[at + 1]);
        if a == 0xff || b == 0xff {
            break;
        }
        let block = (a as usize & 0xf) << 4 | b as usize >> 4;
        at += 2;
        for i in (0..4).filter(|i| b >> i & 1 == 0) {
            if at + 1 >= end {
                return None;
            }
            map[block * 8 + 2 * i..][..2].copy_from_slice(&phy[at..at + 2]);
            at += 2;
        }
    }
    Some(map)
}

impl<H: Hw> Io<H> {
    /// Versione del silicio dalla memoria di fabbrica, se c'è.
    pub fn otp_cut(&mut self) -> Option<u8> {
        let mut b = [0xff];
        self.otp_power(true);
        let ok = self.otp(0x5ea, &mut b);
        self.otp_power(false);
        Some(b[0] >> 4).filter(|&v| ok && v != 0xf)
    }

    fn otp_power(&mut self, on: bool) {
        let step = |io: &mut Self, clr: u16, set: u16| {
            let v = io.r16(0);
            io.w16(0, v & !clr | set);
        };
        if on {
            self.set8(0xcc, 4);
            step(self, 0, 0x4000);
            self.us(1000);
            step(self, 0, 0x8000);
            step(self, 0x100, 0);
        } else {
            step(self, 0, 0x100);
            step(self, 0x8000, 0);
            self.us(1000);
            step(self, 0x4000, 0);
            self.clr8(0xcc, 4);
        }
    }

    fn otp(&mut self, from: usize, out: &mut [u8]) -> bool {
        for (i, b) in out.iter_mut().enumerate() {
            self.w32(0x30, ((from + i) as u32) << 16);
            if !self.poll(0x30, 1 << 29, 1 << 29, 100_000) {
                return false;
            }
            *b = self.r32(0x30) as u8;
        }
        true
    }
}
