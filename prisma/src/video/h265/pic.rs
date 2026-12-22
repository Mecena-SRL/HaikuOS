//! Immagine decodificata e campo dei vettori di movimento.
use alloc::vec::Vec;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Mv {
    pub x: i16,
    pub y: i16,
}

/// Movimento di un blocco 4×4. `ri[l] < 0`: la lista l non è usata (entrambe < 0: intra).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MvField {
    pub mv: [Mv; 2],
    pub ri: [i8; 2],
    /// POC dell'immagine di riferimento e se è a lungo termine (per TMVP e deblocco).
    pub rpoc: [i32; 2],
    pub rlt: [bool; 2],
}

impl Default for MvField {
    fn default() -> MvField {
        MvField { mv: [Mv::default(); 2], ri: [-1, -1], rpoc: [0; 2], rlt: [false; 2] }
    }
}

impl MvField {
    pub fn is_inter(&self) -> bool {
        self.ri[0] >= 0 || self.ri[1] >= 0
    }
}

pub struct Pic {
    pub w: usize,
    pub h: usize,
    pub y: Vec<u8>,
    pub u: Vec<u8>,
    pub v: Vec<u8>,
    pub poc: i32,
    /// Il moto, per riga di CTB di lato 2^`sh`; vuoto se l'immagine è inventata.
    pub mo: Vec<Vec<MvField>>,
    pub sh: u32,
}

impl Pic {
    /// Grigia e senza moto.
    pub fn new(w: usize, h: usize, poc: i32) -> Pic {
        let c = (w / 2) * (h / 2);
        Pic { w, h, y: alloc::vec![128; w * h], u: alloc::vec![128; c], v: alloc::vec![128; c], poc, mo: Vec::new(), sh: 0 }
    }

    pub fn plane(&self, c: usize) -> (&[u8], usize, usize) {
        match c {
            0 => (&self.y, self.w, self.h),
            1 => (&self.u, self.w / 2, self.h / 2),
            _ => (&self.v, self.w / 2, self.h / 2),
        }
    }

    /// Il moto del blocco che contiene il pixel (x, y).
    pub fn motion(&self, x: usize, y: usize) -> Option<&MvField> {
        self.mo.get(y >> self.sh)?.get(((y & ((1 << self.sh) - 1)) >> 2) * (self.w / 4) + (x >> 2))
    }
}
