//! `BigInt`: segno e cifre in base 2^32, dalla meno importante.
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::cmp::Ordering;

/// Cifre al massimo (un milione di bit): oltre è un errore, non un blocco.
const MAX: usize = 1 << 15;

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Big {
    neg: bool,
    m: Vec<u32>,
}

/// Confronto fra moduli senza zeri in testa.
fn cmp(a: &[u32], b: &[u32]) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| a.iter().rev().cmp(b.iter().rev()))
}
fn plus(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut c = 0u64;
    let mut v: Vec<u32> = (0..a.len().max(b.len()))
        .map(|i| {
            c += *a.get(i).unwrap_or(&0) as u64 + *b.get(i).unwrap_or(&0) as u64;
            let d = c as u32;
            c >>= 32;
            d
        })
        .collect();
    v.push(c as u32);
    v
}
/// `a - b` con `a >= b`.
fn minus(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut c = 0i64;
    a.iter()
        .enumerate()
        .map(|(i, x)| {
            c += *x as i64 - *b.get(i).unwrap_or(&0) as i64;
            let d = c as u32;
            c >>= 32;
            d
        })
        .collect()
}
/// Divide per una cifra sola; torna il resto. Moltiplicare per l'inverso costa molto meno che dividere.
fn div1(m: &mut [u32], d: u32) -> u32 {
    let (d, mut r) = (d as u64, 0u64);
    let inv = u64::MAX / d;
    for x in m.iter_mut().rev() {
        r = r << 32 | *x as u64;
        let mut q = (r as u128 * inv as u128 >> 64) as u64;
        r -= q * d;
        if r >= d {
            (q, r) = (q + 1, r - d);
        }
        *x = q as u32;
    }
    r as u32
}

impl Big {
    /// Segno e cifre in base 2^32.
    pub fn limbs(&self) -> (bool, &[u32]) {
        (self.neg, &self.m)
    }
    pub fn of(neg: bool, mut m: Vec<u32>) -> Big {
        while m.last() == Some(&0) {
            m.pop();
        }
        Big { neg: neg && !m.is_empty(), m }
    }
    pub fn from_i64(n: i64) -> Big {
        let u = n.unsigned_abs();
        Big::of(n < 0, vec![u as u32, (u >> 32) as u32])
    }
    pub fn from_u64(u: u64) -> Big {
        Big::of(false, vec![u as u32, (u >> 32) as u32])
    }
    /// Da un numero intero esatto (`None` se ha una parte decimale).
    pub fn from_f64(n: f64) -> Option<Big> {
        if !n.is_finite() {
            return None;
        }
        let (e, m) = ((n.to_bits() >> 52 & 0x7ff) as i32, n.to_bits() & 0xf_ffff_ffff_ffff);
        if n == 0.0 {
            return Some(Big::default());
        }
        let (m, s) = (m | 1 << 52, e - 1075);
        let b = if s >= 0 {
            Big::from_u64(m).shift(s as usize)
        } else if s > -53 && m & ((1 << -s) - 1) == 0 {
            Big::from_u64(m >> -s)
        } else {
            return None;
        };
        Some(Big { neg: n < 0.0, ..b })
    }
    pub fn bits(&self) -> usize {
        self.m.last().map_or(0, |t| self.m.len() * 32 - t.leading_zeros() as usize)
    }
    /// Il numero in virgola mobile più vicino.
    pub fn to_f64(&self) -> f64 {
        let n = self.bits();
        if n > 1024 {
            return if self.neg { f64::NEG_INFINITY } else { f64::INFINITY };
        }
        // i 64 bit più alti; se sotto c'è altro lo dice l'ultimo
        let sh = n.saturating_sub(64);
        let a = self.abs();
        let top = a.down(sh);
        let mut t = top.low64();
        if sh > 0 && top.shift(sh) != a {
            t |= 1;
        }
        let f = t as f64 * f64::from_bits((sh as u64 + 1023) << 52);
        if self.neg { -f } else { f }
    }
    /// I 64 bit più bassi, in complemento a due.
    pub fn low64(&self) -> u64 {
        let d = |i| *self.m.get(i).unwrap_or(&0) as u64;
        let v = d(0) | d(1) << 32;
        if self.neg { v.wrapping_neg() } else { v }
    }
    pub fn is_zero(&self) -> bool {
        self.m.is_empty()
    }
    pub fn is_neg(&self) -> bool {
        self.neg
    }
    pub fn abs(&self) -> Big {
        Big { neg: false, m: self.m.clone() }
    }
    pub fn neg(&self) -> Big {
        Big::of(!self.neg, self.m.clone())
    }

    /// Un numero del codice: `123`, `0xff`, `0o17`, `0b1`.
    pub fn parse(s: &str) -> Option<Big> {
        let (r, d) = match s.as_bytes() {
            [b'0', b'x' | b'X', ..] => (16, &s[2..]),
            [b'0', b'o' | b'O', ..] => (8, &s[2..]),
            [b'0', b'b' | b'B', ..] => (2, &s[2..]),
            _ => (10, s),
        };
        Big::digits(d, r)
    }
    /// Quante cifre in base 2^32.
    pub fn size(&self) -> usize {
        self.m.len()
    }
    /// Cifre in base `r`.
    pub fn digits(d: &str, r: u32) -> Option<Big> {
        let ok = !d.is_empty() && d.bytes().all(|c| (c as char).is_digit(r));
        let d = d.trim_start_matches('0');
        if !ok || d.len() * r.ilog2() as usize > MAX * 32 {
            return None;
        }
        // a gruppi di cifre che stanno in 32 bit
        let n = (1..32).take_while(|n| (r as u64).pow(*n) <= 1 << 32).last().unwrap_or(1) as usize - 1;
        let n = n.max(1);
        let mut m: Vec<u32> = Vec::new();
        let head = d.len() % n;
        let mut at = 0;
        while at < d.len() {
            let to = if at == 0 && head > 0 { head } else { at + n };
            let g = &d[at..to];
            let mut c = u32::from_str_radix(g, r).ok()? as u64;
            let by = (r as u64).pow(g.len() as u32);
            for x in &mut m {
                c += *x as u64 * by;
                *x = c as u32;
                c >>= 32;
            }
            if c > 0 {
                m.push(c as u32);
            }
            at = to;
        }
        Some(Big::of(false, m))
    }
    /// `StringToBigInt`: spazi intorno, segno solo in base 10, vuoto = 0.
    pub fn parse_str(s: &str) -> Option<Big> {
        let t = s.trim_matches(super::is_white);
        match t.as_bytes() {
            [] => Some(Big::default()),
            [b'-', ..] => Big::digits(&t[1..], 10).map(|b| b.neg()),
            [b'+', ..] => Big::digits(&t[1..], 10),
            _ => Big::parse(t),
        }
    }
    pub fn to_string(&self, r: u32) -> String {
        if self.m.is_empty() {
            return "0".into();
        }
        let (mut by, mut n) = (r, 1);
        while let Some(x) = by.checked_mul(r) {
            (by, n) = (x, n + 1);
        }
        let mut m = self.m.clone();
        let mut out = Vec::new();
        while !m.is_empty() {
            let mut g = div1(&mut m, by);
            while m.last() == Some(&0) {
                m.pop();
            }
            for _ in 0..n {
                if g == 0 && m.is_empty() {
                    break;
                }
                out.push(char::from_digit(g % r, r).unwrap_or('0'));
                g /= r;
            }
        }
        if self.neg {
            out.push('-');
        }
        out.iter().rev().collect()
    }

    pub fn add(&self, o: &Big) -> Big {
        if self.neg == o.neg {
            return Big::of(self.neg, plus(&self.m, &o.m));
        }
        if cmp(&self.m, &o.m) == Ordering::Less { Big::of(o.neg, minus(&o.m, &self.m)) } else { Big::of(self.neg, minus(&self.m, &o.m)) }
    }
    pub fn sub(&self, o: &Big) -> Big {
        self.add(&o.neg())
    }
    pub fn mul(&self, o: &Big) -> Option<Big> {
        if self.m.len() + o.m.len() > MAX {
            return None;
        }
        let mut v = vec![0u32; self.m.len() + o.m.len()];
        for (i, x) in self.m.iter().enumerate() {
            let mut c = 0u64;
            for (j, y) in o.m.iter().enumerate() {
                c += *x as u64 * *y as u64 + v[i + j] as u64;
                v[i + j] = c as u32;
                c >>= 32;
            }
            v[i + o.m.len()] = c as u32;
        }
        Some(Big::of(self.neg != o.neg, v))
    }
    /// Quoziente verso lo zero e resto con il segno del primo.
    pub fn div_rem(&self, o: &Big) -> (Big, Big) {
        if cmp(&self.m, &o.m) == Ordering::Less || o.m.is_empty() {
            return (Big::default(), self.clone());
        }
        let neg = self.neg != o.neg;
        if let [d] = o.m[..] {
            let mut q = self.m.clone();
            let r = div1(&mut q, d);
            return (Big::of(neg, q), Big::of(self.neg, vec![r]));
        }
        // divisione in colonna (Knuth, algoritmo D): si normalizza perché la prima cifra stimata sia quasi giusta
        let s = o.m[o.m.len() - 1].leading_zeros() as usize;
        let d = o.abs().shift(s).m;
        let mut a = self.abs().shift(s).m;
        a.resize(a.len().max(self.m.len()) + 1, 0);
        let n = d.len();
        let (hi, next) = (d[n - 1] as u64, d[n - 2] as u64);
        let mut q = vec![0u32; a.len() - n];
        for j in (0..a.len() - n).rev() {
            let top = (a[j + n] as u64) << 32 | a[j + n - 1] as u64;
            let (mut e, mut r) = (top / hi, top % hi);
            while e >> 32 != 0 || e * next > (r << 32 | a[j + n - 2] as u64) {
                e -= 1;
                r += hi;
                if r >> 32 != 0 {
                    break;
                }
            }
            let (mut c, mut b) = (0u64, 0i64);
            for i in 0..n {
                c += e * d[i] as u64;
                b += a[i + j] as i64 - (c as u32) as i64;
                a[i + j] = b as u32;
                c >>= 32;
                b >>= 32;
            }
            b += a[j + n] as i64 - c as i64;
            a[j + n] = b as u32;
            if b < 0 {
                // stima di uno troppo alta: si rimette
                e -= 1;
                let mut c = 0u64;
                for i in 0..n {
                    c += a[i + j] as u64 + d[i] as u64;
                    a[i + j] = c as u32;
                    c >>= 32;
                }
                a[j + n] = a[j + n].wrapping_add(c as u32);
            }
            q[j] = e as u32;
        }
        let r = Big::of(false, a).down(s);
        (Big::of(neg, q), Big::of(self.neg, r.m))
    }
    pub fn pow(&self, e: &Big) -> Option<Big> {
        if e.is_zero() || self.m == [1] {
            return Some(Big { neg: self.neg && e.low64() & 1 == 1, m: vec![1] });
        }
        if self.is_zero() {
            return Some(Big::default());
        }
        let mut n = Some(e.low64()).filter(|n| e.m.len() == 1 && *n < 1 << 21)?;
        let (mut b, mut r) = (self.clone(), Big::from_i64(1));
        loop {
            if n & 1 == 1 {
                r = r.mul(&b)?;
            }
            n >>= 1;
            if n == 0 {
                return Some(r);
            }
            b = b.mul(&b)?;
        }
    }

    fn shift(&self, n: usize) -> Big {
        let mut v = vec![0; n / 32];
        let s = n % 32;
        let mut c = 0u64;
        for x in &self.m {
            c |= (*x as u64) << s;
            v.push(c as u32);
            c >>= 32;
        }
        v.push(c as u32);
        Big::of(self.neg, v)
    }
    /// Modulo spostato a destra.
    fn down(&self, n: usize) -> Big {
        let (w, s) = (n / 32, n % 32);
        let d = |i: usize| *self.m.get(i).unwrap_or(&0) as u64;
        Big::of(self.neg, (w..self.m.len().max(w)).map(|i| ((d(i) | d(i + 1) << 32) >> s) as u32).collect())
    }
    pub fn shl(&self, by: &Big) -> Option<Big> {
        if by.neg {
            return self.shr(&by.neg());
        }
        let n = by.low64() as usize;
        if self.is_zero() {
            return Some(self.clone());
        }
        (by.m.len() < 2 && n + self.bits() < MAX * 32).then(|| self.shift(n))
    }
    pub fn shr(&self, by: &Big) -> Option<Big> {
        if by.neg {
            return self.shl(&by.neg());
        }
        let n = if by.m.len() < 2 { by.low64() as usize } else { usize::MAX };
        if n >= self.bits() {
            return Some(Big::from_i64(-(self.neg as i64)));
        }
        let q = self.down(n);
        // verso meno infinito: -5 >> 1 = -3
        Some(if self.neg && q.shift(n) != *self { q.sub(&Big::from_i64(1)) } else { q })
    }
    /// Operazione fra bit, in complemento a due.
    pub fn bit(&self, o: &Big, f: fn(u32, u32) -> u32) -> Big {
        let n = self.m.len().max(o.m.len()) + 1;
        Big::from_two(self.two(n).into_iter().zip(o.two(n)).map(|(a, b)| f(a, b)).collect())
    }
    fn two(&self, n: usize) -> Vec<u32> {
        let mut v = self.m.clone();
        v.resize(n, 0);
        if self.neg {
            negate(&mut v);
        }
        v
    }
    fn from_two(mut v: Vec<u32>) -> Big {
        let neg = v.last().is_some_and(|t| t >> 31 != 0);
        if neg {
            negate(&mut v);
        }
        Big::of(neg, v)
    }
    /// `asUintN` (o `asIntN`, con segno): gli ultimi `n` bit.
    pub fn wrap(&self, n: usize, signed: bool) -> Big {
        if n == 0 {
            return Big::default();
        }
        if n > self.bits() + 1 && !(self.neg && !signed) {
            return self.clone();
        }
        let w = n.div_ceil(32);
        let mut v = self.two(w + 1);
        v.truncate(w);
        if n % 32 != 0 {
            v[w - 1] &= (1 << (n % 32)) - 1;
        }
        let r = Big::of(false, v);
        if signed && r.bits() == n { r.sub(&Big::from_i64(1).shift(n)) } else { r }
    }

    /// Confronto con un numero qualunque; `None` con `NaN`.
    pub fn cmp_num(&self, n: f64) -> Option<Ordering> {
        if n.is_nan() {
            return None;
        }
        if n.is_infinite() {
            return Some(if n > 0.0 { Ordering::Less } else { Ordering::Greater });
        }
        let t = super::math::trunc(n);
        let c = Big::from_f64(t).map_or(Ordering::Equal, |b| self.cmp(&b));
        Some(c.then(if n > t { Ordering::Less } else if n < t { Ordering::Greater } else { Ordering::Equal }))
    }
    /// Un codice per le tabelle.
    pub fn hash(&self) -> u32 {
        self.m.iter().fold(self.neg as u32, |h, x| h.rotate_left(5) ^ x)
    }
}

fn negate(v: &mut [u32]) {
    let mut c = true;
    for x in v {
        let (y, o) = (!*x).overflowing_add(c as u32);
        *x = y;
        c = o;
    }
}

impl PartialOrd for Big {
    fn partial_cmp(&self, o: &Big) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Big {
    fn cmp(&self, o: &Big) -> Ordering {
        match (self.neg, o.neg) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (false, false) => cmp(&self.m, &o.m),
            _ => cmp(&o.m, &self.m),
        }
    }
}
