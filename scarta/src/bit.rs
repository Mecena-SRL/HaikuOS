//! Bit dal più alto al più basso e codici di Huffman canonici: li usano LZX, bzip2 e RAR.
use alloc::vec::Vec;

pub struct Bit<'a> {
    b: &'a [u8],
    pub at: usize,
    v: u64,
    n: u32,
    /// LZX prende due byte alla volta, il secondo davanti.
    coppie: bool,
}

impl<'a> Bit<'a> {
    pub fn new(b: &'a [u8], coppie: bool) -> Self {
        Bit { b, at: 0, v: 0, n: 0, coppie }
    }
    /// I prossimi `k` bit (al più 24) senza prenderli; oltre la fine zeri.
    pub fn vedi(&mut self, k: u32) -> usize {
        while self.n < k {
            let x = |i: usize| self.b.get(i).copied().unwrap_or(0) as u64;
            if self.coppie {
                self.v = self.v << 16 | x(self.at + 1) << 8 | x(self.at);
                (self.at, self.n) = (self.at + 2, self.n + 16);
            } else {
                self.v = self.v << 8 | x(self.at);
                (self.at, self.n) = (self.at + 1, self.n + 8);
            }
        }
        (self.v >> (self.n - k)) as usize & ((1 << k) - 1)
    }
    pub fn salta(&mut self, k: u32) {
        self.n -= k;
    }
    /// `None` quando i dati sono finiti da un pezzo.
    pub fn prendi(&mut self, k: u32) -> Option<usize> {
        let v = self.vedi(k);
        self.n -= k;
        (self.at <= self.b.len() + 8).then_some(v)
    }
    /// Quanti bit sono già usciti.
    pub fn dove(&self) -> usize {
        self.at * 8 - self.n as usize
    }
    /// Fino al prossimo confine di 16 bit.
    pub fn allinea(&mut self) {
        self.n -= self.n % 16;
    }
    /// Butta i bit già presi in anticipo: da qui si leggono byte (`at`).
    pub fn byte(&mut self) {
        self.at -= self.n as usize / 8;
        self.n = 0;
    }
}

/// Codici canonici fino a 20 bit. I corti si trovano al volo.
pub struct Codici {
    svelti: Vec<(u16, u8)>,
    /// Per lunghezza: il primo codice che non c'è più, e da togliere per avere il posto in `simboli`.
    fine: [(u32, u32); 21],
    simboli: Vec<u16>,
}
const SVELTI: u32 = 10;

impl Codici {
    pub fn new(lung: &[u8]) -> Option<Self> {
        let mut quanti = [0u32; 21];
        lung.iter().filter(|&&l| l > 0).try_for_each(|&l| quanti.get_mut(l as usize).map(|q| *q += 1))?;
        let (mut fine, mut codice, mut posto, mut da) = ([(0, 0); 21], 0u32, 0u32, [0usize; 21]);
        for l in 1..21 {
            codice <<= 1;
            da[l] = posto as usize;
            fine[l] = (codice + quanti[l], codice.wrapping_sub(posto));
            codice += quanti[l];
            posto += quanti[l];
            if codice > 1 << l {
                return None;
            }
        }
        let mut c = Codici { svelti: alloc::vec![(0, 0); 1 << SVELTI], fine, simboli: alloc::vec![0; posto as usize] };
        for (s, &l) in lung.iter().enumerate().filter(|x| *x.1 > 0) {
            let i = &mut da[l as usize];
            c.simboli[*i] = s as u16;
            if l as u32 <= SVELTI {
                let k = SVELTI - l as u32;
                let v = (*i as u32).wrapping_add(fine[l as usize].1) << k;
                c.svelti[v as usize..(v + (1 << k)) as usize].fill((s as u16, l));
            }
            *i += 1;
        }
        Some(c)
    }
    pub fn leggi(&self, b: &mut Bit) -> Option<usize> {
        let v = b.vedi(20) as u32;
        let (s, l) = self.svelti[(v >> (20 - SVELTI)) as usize];
        if l > 0 {
            b.salta(l as u32);
            return (b.at <= b.b.len() + 8).then_some(s as usize);
        }
        let l = (SVELTI + 1..21).find(|&l| v >> (20 - l) < self.fine[l as usize].0)?;
        b.prendi(l)?;
        self.simboli.get((v >> (20 - l)).wrapping_sub(self.fine[l as usize].1) as usize).map(|&s| s as usize)
    }
}
