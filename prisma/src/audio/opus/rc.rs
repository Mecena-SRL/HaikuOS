//! Range decoder di Opus (RFC 6716 §4.1). Scritto dalla specifica.

pub struct Rc<'a> {
    buf: &'a [u8],
    /// Posizione di lettura dall'inizio.
    pos: usize,
    /// Byte già letti dalla fine (bit grezzi).
    end_pos: usize,
    end_window: u32,
    end_used: u32,
    rng: u32,
    val: u32,
    ext: u32,
    rem: u32,
    /// Bit totali consumati (come in tell).
    nbits: i32,
    pub error: bool,
}

#[inline]
pub fn ilog(x: u32) -> i32 {
    32 - x.leading_zeros() as i32
}

impl<'a> Rc<'a> {
    pub fn new(buf: &'a [u8]) -> Rc<'a> {
        let mut r = Rc { buf, pos: 0, end_pos: 0, end_window: 0, end_used: 0, rng: 128, val: 0, ext: 0, rem: 0, nbits: 9, error: false };
        r.rem = r.byte();
        r.val = 127 - (r.rem >> 1);
        r.normalize();
        r
    }

    fn byte(&mut self) -> u32 {
        if self.pos < self.buf.len() {
            self.pos += 1;
            self.buf[self.pos - 1] as u32
        } else {
            0
        }
    }

    fn normalize(&mut self) {
        while self.rng <= (1 << 23) {
            self.nbits += 8;
            self.rng <<= 8;
            let sym = self.rem;
            self.rem = self.byte();
            let s = ((sym << 8) | self.rem) >> 1;
            self.val = ((self.val << 8).wrapping_add(255 & !s)) & 0x7FFF_FFFF;
        }
    }

    /// Valore finale dell'intervallo (seme del rumore del pacchetto seguente).
    pub fn final_range(&self) -> u32 {
        self.rng
    }

    /// Accorcia il pacchetto (i bit grezzi si leggono dalla nuova fine).
    pub fn shrink(&mut self, len: usize) {
        self.buf = &self.buf[..len.min(self.buf.len())];
    }

    pub fn len_bits(&self) -> i32 {
        (self.buf.len() * 8) as i32
    }

    /// Bit consumati (arrotondati per eccesso).
    pub fn tell(&self) -> i32 {
        self.nbits - ilog(self.rng)
    }

    /// Ottavi di bit consumati.
    pub fn tell_frac(&self) -> i32 {
        const C: [u32; 8] = [35733, 38967, 42495, 46340, 50535, 55109, 60097, 65535];
        let nb = self.nbits << 3;
        let l = ilog(self.rng);
        let r = self.rng >> (l - 16);
        let mut b = ((r >> 12) - 8) as usize;
        if r > C[b] {
            b += 1;
        }
        nb - ((l << 3) + b as i32)
    }

    fn decode(&mut self, ft: u32) -> u32 {
        self.ext = self.rng / ft;
        let s = self.val / self.ext;
        ft - (s + 1).min(ft)
    }

    fn decode_bin(&mut self, bits: u32) -> u32 {
        self.ext = self.rng >> bits;
        let s = self.val / self.ext;
        (1 << bits) - (s + 1).min(1 << bits)
    }

    fn update(&mut self, fl: u32, fh: u32, ft: u32) {
        let s = self.ext * (ft - fh);
        self.val = self.val.wrapping_sub(s);
        self.rng = if fl > 0 { self.ext * (fh - fl) } else { self.rng - s };
        self.normalize();
    }

    /// Un bit con probabilità 2^-logp di essere 1.
    pub fn bit_log(&mut self, logp: u32) -> bool {
        let r = self.rng;
        let d = self.val;
        let s = r >> logp;
        let one = d < s;
        if !one {
            self.val = d - s;
        }
        self.rng = if one { s } else { r - s };
        self.normalize();
        one
    }

    /// Simbolo da una tabella cumulativa col totale in testa (formato `[tot, c1, c2, .., tot]`).
    pub fn cdf(&mut self, cdf: &[u16]) -> usize {
        let ft = cdf[0] as u32;
        let ftb = ft.trailing_zeros();
        let mut s = self.rng;
        let d = self.val;
        let r = s >> ftb;
        let mut t;
        let mut ret = 0usize;
        loop {
            t = s;
            s = r * (ft - cdf[ret + 1] as u32);
            if d >= s {
                break;
            }
            ret += 1;
        }
        self.val = d - s;
        self.rng = t - s;
        self.normalize();
        ret
    }

    /// Bit grezzi dalla fine del pacchetto.
    pub fn raw(&mut self, bits: u32) -> u32 {
        if bits == 0 {
            return 0;
        }
        let mut window = self.end_window;
        let mut used = self.end_used;
        while used < bits {
            let b = if self.end_pos < self.buf.len() {
                self.end_pos += 1;
                self.buf[self.buf.len() - self.end_pos] as u32
            } else {
                0
            };
            window |= b << used;
            used += 8;
        }
        let ret = window & ((1u32 << bits) - 1);
        self.end_window = window >> bits;
        self.end_used = used - bits;
        self.nbits += bits as i32;
        ret
    }

    /// Intero uniforme in `0..ft`.
    pub fn uint(&mut self, ft: u32) -> u32 {
        let ft = ft - 1;
        let mut ftb = ilog(ft);
        if ftb > 8 {
            ftb -= 8;
            let t = (ft >> ftb) + 1;
            let s = self.decode(t);
            self.update(s, s + 1, t);
            let v = (s << ftb) | self.raw(ftb as u32);
            if v <= ft {
                return v;
            }
            self.error = true;
            ft
        } else {
            let ft = ft + 1;
            let s = self.decode(ft);
            self.update(s, s + 1, ft);
            s
        }
    }

    /// Intero "a gradino" (angolo stereo): peso 3 fino a `k0`, poi 1.
    pub fn uint_step(&mut self, k0: u32) -> u32 {
        let total = (k0 + 1) * 3 + k0;
        let symbol = self.decode(total);
        let k = if symbol < (k0 + 1) * 3 { symbol / 3 } else { symbol - (k0 + 1) * 2 };
        let (lo, hi) = if k <= k0 { (3 * k, 3 * (k + 1)) } else { (k - 1 - k0 + 3 * (k0 + 1), k - k0 + 3 * (k0 + 1)) };
        self.update(lo, hi, total);
        k
    }

    /// Intero triangolare in `0..=qn`.
    pub fn uint_tri(&mut self, qn: u32) -> u32 {
        let total = ((qn >> 1) + 1) * ((qn >> 1) + 1);
        let center = self.decode(total);
        let (k, low, symbol);
        if center < total >> 1 {
            k = (isqrt(8 * center + 1) - 1) >> 1;
            low = k * (k + 1) >> 1;
            symbol = k + 1;
        } else {
            k = (2 * (qn + 1) - isqrt(8 * (total - center - 1) + 1)) >> 1;
            low = total - ((qn + 1 - k) * (qn + 2 - k) >> 1);
            symbol = qn + 1 - k;
        }
        self.update(low, low + symbol, total);
        k
    }

    /// Valore laplaciano (energia grossolana di CELT).
    pub fn laplace(&mut self, fs0: u32, decay: u32) -> i32 {
        const MINP: u32 = 1;
        const NMIN: u32 = 16;
        let mut fs = fs0;
        let mut val: i32 = 0;
        let mut fl = 0u32;
        let fm = self.decode_bin(15);
        if fm >= fs {
            val += 1;
            fl = fs;
            fs = (((32768 - MINP * 2 * NMIN - fs) * (16384 - decay)) >> 15) + MINP;
            while fs > MINP && fm >= fl + 2 * fs {
                fs *= 2;
                fl += fs;
                fs = (((fs - 2 * MINP) * decay) >> 15) + MINP;
                val += 1;
            }
            if fs <= MINP {
                let di = (fm - fl) >> 1;
                val += di as i32;
                fl += 2 * di * MINP;
            }
            if fm < fl + fs {
                val = -val;
            } else {
                fl += fs;
            }
        }
        self.update(fl, (fl + fs).min(32768), 32768);
        val
    }
}

fn isqrt(x: u32) -> u32 {
    let mut r = 0u32;
    let mut bit = 1u32 << 30;
    let mut n = x;
    while bit > n {
        bit >>= 2;
    }
    while bit != 0 {
        if n >= r + bit {
            n -= r + bit;
            r = (r >> 1) + bit;
        } else {
            r >>= 1;
        }
        bit >>= 2;
    }
    r
}
