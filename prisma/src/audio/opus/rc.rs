//! Decodificatore a intervalli di Opus (RFC 6716 §4.1), con i bit grezzi letti dalla fine.

pub struct Rc<'a> {
    b: &'a [u8],
    end: usize,
    win: u32,
    nend: i32,
    pub tot: i32,
    off: usize,
    rng: u32,
    val: u32,
    ext: u32,
    rem: u32,
    pub err: bool,
}

pub fn ilog(v: u32) -> i32 {
    32 - v.leading_zeros() as i32
}

impl<'a> Rc<'a> {
    pub fn new(b: &'a [u8]) -> Rc<'a> {
        let mut r = Rc { b, end: 0, win: 0, nend: 0, tot: 9, off: 0, rng: 128, val: 0, ext: 0, rem: 0, err: false };
        r.rem = r.byte();
        r.val = r.rng - 1 - (r.rem >> 1);
        r.norm();
        r
    }
    fn byte(&mut self) -> u32 {
        let v = self.b.get(self.off).map_or(0, |&x| x as u32);
        self.off += (self.off < self.b.len()) as usize;
        v
    }
    fn norm(&mut self) {
        while self.rng <= 1 << 23 {
            self.tot += 8;
            self.rng <<= 8;
            let s = self.rem;
            self.rem = self.byte();
            let s = (s << 8 | self.rem) >> 1;
            self.val = ((self.val << 8) + (255 & !s)) & 0x7FFF_FFFF;
        }
    }
    pub fn decode(&mut self, ft: u32) -> u32 {
        self.ext = self.rng / ft;
        ft - (self.val / self.ext + 1).min(ft)
    }
    pub fn decode_bin(&mut self, bits: u32) -> u32 {
        self.ext = self.rng >> bits;
        (1 << bits) - (self.val / self.ext + 1).min(1 << bits)
    }
    pub fn update(&mut self, fl: u32, fh: u32, ft: u32) {
        let s = self.ext * (ft - fh);
        self.val -= s;
        self.rng = if fl > 0 { self.ext * (fh - fl) } else { self.rng - s };
        self.norm();
    }
    pub fn bit_logp(&mut self, logp: u32) -> bool {
        let s = self.rng >> logp;
        let r = self.val < s;
        if r { self.rng = s } else { self.val -= s; self.rng -= s }
        self.norm();
        r
    }
    pub fn icdf(&mut self, t: &[u8], ftb: u32) -> usize {
        let r = self.rng >> ftb;
        let (mut s, mut k) = (self.rng, 0);
        loop {
            let u = s;
            s = r * t[k] as u32;
            if self.val >= s {
                self.val -= s;
                self.rng = u - s;
                break;
            }
            k += 1;
        }
        self.norm();
        k
    }
    pub fn uint(&mut self, ft: u32) -> u32 {
        if ft <= 1 {
            return 0;
        }
        let f = ft - 1;
        let ftb = ilog(f);
        if ftb > 8 {
            let sh = (ftb - 8) as u32;
            let n = (f >> sh) + 1;
            let s = self.decode(n);
            self.update(s, s + 1, n);
            let t = s << sh | self.bits(sh);
            if t <= f { return t }
            self.err = true;
            f
        } else {
            let s = self.decode(ft);
            self.update(s, s + 1, ft);
            s
        }
    }
    pub fn bits(&mut self, n: u32) -> u32 {
        let (mut w, mut a) = (self.win, self.nend);
        if (a as u32) < n {
            while a <= 24 {
                let v = if self.end < self.b.len() { self.end += 1; self.b[self.b.len() - self.end] as u32 } else { 0 };
                w |= v << a;
                a += 8;
            }
        }
        let r = if n == 32 { w } else { w & ((1u32 << n) - 1) };
        self.win = if n == 32 { 0 } else { w >> n };
        self.nend = a - n as i32;
        self.tot += n as i32;
        r
    }
    pub fn rng(&self) -> u32 {
        self.rng
    }
    pub fn tell(&self) -> i32 {
        self.tot - ilog(self.rng)
    }
    /// Bit usati in ottavi.
    pub fn tell_frac(&self) -> i32 {
        const C: [u32; 8] = [35733, 38967, 42495, 46340, 50535, 55109, 60097, 65535];
        let l = ilog(self.rng);
        let r = self.rng >> (l - 16);
        let mut b = (r >> 12) - 8;
        b += (r > C[b as usize]) as u32;
        (self.tot << 3) - ((l << 3) + b as i32)
    }
    /// Byte totali del pacchetto (per i bit disponibili).
    pub fn len(&self) -> usize {
        self.b.len()
    }
    /// Toglie `n` byte dalla fine (ridondanza CELT in coda al SILK).
    pub fn shrink(&mut self, n: usize) {
        self.b = &self.b[..self.b.len() - n];
    }
    /// Laplace dell'energia CELT.
    pub fn laplace(&mut self, mut fs: u32, decay: u32) -> i32 {
        let fm = self.decode_bin(15);
        let (mut val, mut fl) = (0i32, 0u32);
        if fm >= fs {
            val = 1;
            fl = fs;
            fs = (((32768 - 32 - fs) * (16384 - decay)) >> 15) + 1;
            while fs > 1 && fm >= fl + 2 * fs {
                fs *= 2;
                fl += fs;
                fs = (((fs - 2) * decay) >> 15) + 1;
                val += 1;
            }
            if fs <= 1 {
                let di = (fm - fl) >> 1;
                val += di as i32;
                fl += 2 * di;
            }
            if fm < fl + fs { val = -val } else { fl += fs }
        }
        self.update(fl, (fl + fs).min(32768), 32768);
        val
    }
}
