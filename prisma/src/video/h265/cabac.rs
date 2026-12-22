//! CABAC di H.265: il motore è quello di H.264, i contesti sono suoi.
use super::tab::{INIT, NCTX};
use crate::video::h264::entropy::{Contexts, Engine};

pub struct Cabac<'a> {
    pub d: &'a [u8],
    /// Chi legge molti simboli di fila ne tiene una copia locale e alla fine la rimette qui.
    pub e: Engine<'a>,
    pub st: Contexts,
}

impl<'a> Cabac<'a> {
    pub fn new(d: &'a [u8], byte: usize) -> Cabac<'a> {
        Cabac { d, e: Engine::new(d, byte), st: [0; 512] }
    }

    /// Inizializza i contesti per il tipo di fetta (0 = I, 1, 2) e il QP.
    pub fn init_contexts(&mut self, init_type: usize, qp: i32) {
        let q = qp.clamp(0, 51);
        for i in 0..NCTX {
            let v = INIT[init_type][i] as i32;
            let (m, n) = ((v >> 4) * 5 - 45, ((v & 15) << 3) - 16);
            let pre = (((m * q) >> 4) + n).clamp(1, 126);
            self.st[i] = if pre <= 63 { ((63 - pre) as u8) << 1 } else { (((pre - 64) as u8) << 1) | 1 };
        }
    }

    /// Byte successivo dopo un bit di terminazione.
    pub fn next_byte(&self) -> usize {
        (self.e.pos() + 7) >> 3
    }

    #[inline]
    pub fn decision(&mut self, ctx: usize) -> u32 {
        self.e.decision(&mut self.st, ctx)
    }

    #[inline]
    pub fn bypass(&mut self) -> u32 {
        self.e.bypass()
    }

    pub fn bypass_bits(&mut self, n: u32) -> u32 {
        bypass_bits(&mut self.e, n)
    }
}

#[inline]
pub fn bypass_bits(e: &mut Engine, n: u32) -> u32 {
    (0..n).fold(0, |v, _| v << 1 | e.bypass())
}
