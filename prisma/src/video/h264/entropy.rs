//! Codifica entropica di H.264: motore aritmetico CABAC e tabelle VLC per CAVLC.
use super::tab::*;
use alloc::vec::Vec;

/// Le tabelle del motore per lo stato di un contesto, che è `pStateIdx * 2 + valMPS`.
struct Next {
    /// Ampiezza del simbolo meno probabile.
    lps: [[u8; 4]; 128],
    /// Stato dopo il simbolo più probabile e dopo l'altro.
    after: [[u8; 2]; 128],
}

static NEXT: Next = {
    let mut n = Next { lps: [[0; 4]; 128], after: [[0; 2]; 128] };
    let mut s = 0;
    while s < 128 {
        let (p, mps) = (s / 2, (s & 1) as u8);
        n.lps[s] = RANGE_LPS[p];
        n.after[s] = [STATE_TRANS[p][1] << 1 | mps, STATE_TRANS[p][0] << 1 | if p == 0 { 1 - mps } else { mps }];
        s += 1;
    }
    n
};

/// Il motore senza i contesti. `val` è l'offset con altri `have` bit già letti in coda: si ricarica 32 bit alla volta.
#[derive(Clone, Copy)]
pub struct Engine<'a> {
    d: &'a [u8],
    /// Prossimo byte da caricare.
    at: usize,
    val: u64,
    have: i32,
    range: u32,
}

pub type Contexts = [u8; 512];

pub struct Cabac<'a> {
    /// Chi legge molti simboli di fila ne tiene una copia locale (nei registri) e alla fine la rimette qui.
    pub e: Engine<'a>,
    pub st: Contexts,
}

impl<'a> Cabac<'a> {
    /// Avvia il motore a partire dal byte `byte` di `d` con i contesti inizializzati per `qp`.
    /// `model` è 0 per le fette I, `cabac_init_idc + 1` per le altre.
    pub fn new(d: &'a [u8], byte: usize, qp: i32, model: usize) -> Cabac<'a> {
        let mut st = [0u8; 512];
        let q = qp.clamp(0, 51);
        for (s, init) in st.iter_mut().zip(&CABAC_INIT) {
            let [m, n] = init[model];
            let pre = (((m as i32 * q) >> 4) + n as i32).clamp(1, 126);
            *s = if pre <= 63 { ((63 - pre) as u8) << 1 } else { (((pre - 64) as u8) << 1) | 1 };
        }
        Cabac { e: Engine::new(d, byte), st }
    }

    #[inline]
    pub fn decision(&mut self, ctx: usize) -> u32 {
        self.e.decision(&mut self.st, ctx)
    }
}

impl<'a> Engine<'a> {
    /// Avvia il motore dal byte `byte` di `d`.
    pub fn new(d: &'a [u8], byte: usize) -> Engine<'a> {
        let mut e = Engine { d, at: 0, val: 0, have: 0, range: 510 };
        e.restart(byte);
        e
    }

    /// Riavvia il motore (dopo i campioni PCM) dalla posizione in byte.
    pub fn restart(&mut self, byte: usize) {
        (self.at, self.val, self.have, self.range) = (byte, 0, -9, 510);
        self.fill();
    }

    #[inline]
    fn fill(&mut self) {
        // Oltre la fine arrivano zeri.
        let w = match self.d.get(self.at..self.at + 4) {
            Some(b) => u32::from_be_bytes([b[0], b[1], b[2], b[3]]),
            None => (0..4).fold(0, |v, i| v << 8 | self.d.get(self.at + i).map_or(0, |x| *x as u32)),
        };
        self.at += 4;
        self.val = self.val << 32 | w as u64;
        self.have += 32;
    }

    /// Bit letti finora.
    pub fn pos(&self) -> usize {
        (self.at * 8).saturating_sub(self.have.max(0) as usize)
    }

    /// I dati sono finiti molto oltre la fine (flusso troncato).
    pub fn overrun(&self) -> bool {
        self.pos() > self.d.len() * 8 + 64
    }

    #[inline]
    pub fn decision(&mut self, st: &mut Contexts, ctx: usize) -> u32 {
        let st = &mut st[ctx & 511];
        let s = (*st & 127) as usize;
        let lps = NEXT.lps[s][((self.range >> 6) & 3) as usize] as u32;
        self.range -= lps;
        let top = (self.range as u64) << self.have;
        let bin;
        if self.val >= top {
            bin = !s & 1;
            self.val -= top;
            self.range = lps;
            *st = NEXT.after[s][1];
        } else {
            bin = s & 1;
            *st = NEXT.after[s][0];
        }
        let sh = self.range.leading_zeros() - 23;
        self.range <<= sh;
        self.have -= sh as i32;
        if self.have < 0 {
            self.fill();
        }
        bin as u32
    }

    #[inline]
    pub fn bypass(&mut self) -> u32 {
        self.have -= 1;
        if self.have < 0 {
            self.fill();
        }
        let top = (self.range as u64) << self.have;
        if self.val >= top {
            self.val -= top;
            1
        } else {
            0
        }
    }

    pub fn terminate(&mut self) -> bool {
        self.range -= 2;
        if self.val >= (self.range as u64) << self.have {
            return true;
        }
        if self.range < 256 {
            self.range <<= 1;
            self.have -= 1;
            if self.have < 0 {
                self.fill();
            }
        }
        false
    }
}

/// Tabella VLC con ricerca diretta su `bits` bit: (lunghezza, valore).
pub struct Vlc {
    bits: u32,
    lut: Vec<(u8, u8)>,
}

impl Vlc {
    fn build(bits: u32, entries: impl Iterator<Item = (u8, u32, u8)>) -> Vlc {
        let mut lut = alloc::vec![(0u8, 0u8); 1 << bits];
        for (len, code, val) in entries {
            if len == 0 || len as u32 > bits {
                continue;
            }
            let sh = bits - len as u32;
            let base = (code << sh) as usize;
            for k in 0..(1usize << sh) {
                lut[base + k] = (len, val);
            }
        }
        Vlc { bits, lut }
    }

    /// Cerca il codice all'inizio di `peek` (`bits` bit allineati a sinistra): (lunghezza, valore).
    #[inline]
    pub fn get(&self, peek: u32) -> (u8, u8) {
        self.lut[(peek >> 0) as usize & ((1 << self.bits) - 1)]
    }
    pub fn bits(&self) -> u32 {
        self.bits
    }
}

pub struct Vlcs {
    /// coeff_token: 5 tabelle, valore = total_coeff*4 + trailing_ones.
    pub coeff_token: Vec<Vlc>,
    /// total_zeros per tzVlcIdx 1..=15 (indice 0 non usato).
    pub total_zeros: Vec<Vlc>,
    pub total_zeros_cdc: Vec<Vlc>,
    /// run_before per zerosLeft 1..=7.
    pub run_before: Vec<Vlc>,
}

impl Vlcs {
    pub fn new() -> Vlcs {
        let coeff_token = (0..5)
            .map(|t| {
                Vlc::build(
                    16,
                    (0..17).flat_map(move |tc| (0..4).map(move |t1| (tc, t1))).filter(|&(tc, t1)| t1 <= tc.min(3)).map(move |(tc, t1)| {
                        let [code, len] = COEFF_TOKEN[t][tc][t1];
                        (len, code as u32, (tc * 4 + t1) as u8)
                    }),
                )
            })
            .collect();
        let mut total_zeros = Vec::new();
        for i in 0..16 {
            total_zeros.push(Vlc::build(9, (0..16).map(|z| (TOTAL_ZEROS[i][z][1], TOTAL_ZEROS[i][z][0] as u32, z as u8))));
        }
        let mut total_zeros_cdc = Vec::new();
        for i in 0..4 {
            total_zeros_cdc.push(Vlc::build(3, (0..4).map(|z| (TOTAL_ZEROS_CDC[i][z][1], TOTAL_ZEROS_CDC[i][z][0] as u32, z as u8))));
        }
        let mut run_before = Vec::new();
        for i in 0..8 {
            run_before.push(Vlc::build(11, (0..15).map(|z| (RUN_BEFORE[i][z][1], RUN_BEFORE[i][z][0] as u32, z as u8))));
        }
        Vlcs { coeff_token, total_zeros, total_zeros_cdc, run_before }
    }
}
