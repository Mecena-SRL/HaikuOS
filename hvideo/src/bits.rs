//! Lettore aritmetico di VP8 e VP9 (RFC 6386, 7): finestra di 64 bit, si ricarica a 7 o 8 byte alla volta.

/// Si somma ai bit validi quando i dati sono finiti: da lì in poi si leggono zeri.
const END: i32 = 0x4000;

/// Si copia in una variabile locale nei cicli stretti: così i campi stanno nei registri.
#[derive(Clone, Copy)]
pub struct Bool<'a> {
    d: &'a [u8],
    /// Bit letti in anticipo, allineati in alto.
    v: u64,
    /// Bit validi in `v` oltre gli 8 che servono a una lettura.
    n: i32,
    r: u32,
}

impl<'a> Bool<'a> {
    pub fn new(d: &'a [u8]) -> Self {
        Bool { d, v: 0, n: -8, r: 255 }
    }

    /// Finiti i dati entrano zeri. Prende e rende il lettore per valore: così chi lo tiene in una variabile locale lo
    /// tiene nei registri.
    #[cold]
    #[inline(never)]
    fn fill(mut self) -> Self {
        let have = (self.n + 8) as u32;
        if let Some(h) = self.d.first_chunk::<8>() {
            // I bit oltre l'ultimo byte intero sono già quelli giusti: rimetterli non cambia niente.
            self.v |= u64::from_be_bytes(*h) >> have;
            let k = (64 - have) >> 3;
            self.d = &self.d[k as usize..];
            self.n += 8 * k as i32;
            return self;
        }
        for sh in (0..=56 - have).rev().step_by(8) {
            let Some((&x, r)) = self.d.split_first() else {
                self.n += END;
                return self;
            };
            self.v |= (x as u64) << sh;
            self.d = r;
            self.n += 8;
        }
        self
    }

    /// Un bit che vale 0 con probabilità `p`/256.
    #[inline(always)]
    pub fn read(&mut self, p: u8) -> bool {
        self.at(1 + (((self.r - 1) * p as u32) >> 8))
    }

    #[inline(always)]
    pub fn bit(&mut self) -> bool {
        self.at((self.r + 1) >> 1)
    }

    #[inline(always)]
    fn at(&mut self, split: u32) -> bool {
        if self.n < 0 {
            *self = self.fill();
        }
        let big = (split as u64) << 56;
        let bit = self.v >= big;
        let r = if bit { self.r - split } else { split };
        self.v -= if bit { big } else { 0 };
        let s = (r | 1).leading_zeros() - 24;
        self.r = r << s;
        self.v <<= s;
        self.n -= s as i32;
        bit
    }

    /// Letti più di mille bit oltre la fine: i dati sono guasti. Qualcuno in meno si perdona, come fa ffmpeg.
    pub fn over(&self) -> bool {
        self.n > 64 && self.n < END - 1024
    }

    pub fn lit(&mut self, n: u32) -> u32 {
        (0..n).fold(0, |v, _| v << 1 | self.bit() as u32)
    }

    /// Valore con segno a `n` bit, presente solo se il flag che lo precede è 1.
    pub fn opt(&mut self, n: u32) -> i32 {
        if !self.bit() {
            return 0;
        }
        let v = self.lit(n) as i32;
        if self.bit() {
            -v
        } else {
            v
        }
    }

    /// Lettura da albero: indici positivi sono nodi, foglie come -valore.
    #[inline(always)]
    pub fn tree(&mut self, t: &[i8], p: &[u8]) -> u8 {
        let mut i = 0usize;
        loop {
            let n = t[i + self.read(p[i >> 1]) as usize];
            if n <= 0 {
                return (-n) as u8;
            }
            i = n as usize;
        }
    }
}
