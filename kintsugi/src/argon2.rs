//! Argon2id (RFC 9106, versione 0x13) e BLAKE2b (RFC 7693). Derivazione della chiave dalla
//! passphrase resistente agli attacchi con GPU e ASIC: ogni tentativo costa `m` KiB di memoria.

use alloc::vec;
use alloc::vec::Vec;

const IV: [u64; 8] = [
    0x6a09e667f3bcc908, 0xbb67ae8584caa73b, 0x3c6ef372fe94f82b, 0xa54ff53a5f1d36f1, 0x510e527fade682d1, 0x9b05688c2b3e6c1f, 0x1f83d9abfb41bd6b, 0x5be0cd19137e2179,
];
const SIGMA: [[usize; 16]; 10] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
    [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
    [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
    [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
    [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
    [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
    [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
    [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
    [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
];

/// BLAKE2b senza chiave con uscita da 1 a 64 byte.
pub struct Blake2b {
    h: [u64; 8],
    t: u128,
    buf: [u8; 128],
    n: usize,
    out: usize,
}

impl Blake2b {
    pub fn new(out: usize) -> Self {
        assert!((1..=64).contains(&out));
        let mut h = IV;
        h[0] ^= 0x0101_0000 ^ out as u64;
        Blake2b { h, t: 0, buf: [0; 128], n: 0, out }
    }
    fn compress(&mut self, last: bool) {
        let mut m = [0u64; 16];
        for i in 0..16 {
            m[i] = u64::from_le_bytes(self.buf[8 * i..8 * i + 8].try_into().unwrap());
        }
        let mut v = [0u64; 16];
        v[..8].copy_from_slice(&self.h);
        v[8..].copy_from_slice(&IV);
        v[12] ^= self.t as u64;
        v[13] ^= (self.t >> 64) as u64;
        if last {
            v[14] = !v[14];
        }
        for r in 0..12 {
            let s = &SIGMA[r % 10];
            let g = |v: &mut [u64; 16], a: usize, b: usize, c: usize, d: usize, x: u64, y: u64| {
                v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
                v[d] = (v[d] ^ v[a]).rotate_right(32);
                v[c] = v[c].wrapping_add(v[d]);
                v[b] = (v[b] ^ v[c]).rotate_right(24);
                v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
                v[d] = (v[d] ^ v[a]).rotate_right(16);
                v[c] = v[c].wrapping_add(v[d]);
                v[b] = (v[b] ^ v[c]).rotate_right(63);
            };
            g(&mut v, 0, 4, 8, 12, m[s[0]], m[s[1]]);
            g(&mut v, 1, 5, 9, 13, m[s[2]], m[s[3]]);
            g(&mut v, 2, 6, 10, 14, m[s[4]], m[s[5]]);
            g(&mut v, 3, 7, 11, 15, m[s[6]], m[s[7]]);
            g(&mut v, 0, 5, 10, 15, m[s[8]], m[s[9]]);
            g(&mut v, 1, 6, 11, 12, m[s[10]], m[s[11]]);
            g(&mut v, 2, 7, 8, 13, m[s[12]], m[s[13]]);
            g(&mut v, 3, 4, 9, 14, m[s[14]], m[s[15]]);
        }
        for i in 0..8 {
            self.h[i] ^= v[i] ^ v[i + 8];
        }
    }
    pub fn update(&mut self, mut d: &[u8]) -> &mut Self {
        while !d.is_empty() {
            if self.n == 128 {
                self.t += 128;
                self.compress(false);
                self.n = 0;
            }
            let k = (128 - self.n).min(d.len());
            self.buf[self.n..self.n + k].copy_from_slice(&d[..k]);
            self.n += k;
            d = &d[k..];
        }
        self
    }
    pub fn finalize(&mut self, out: &mut [u8]) {
        self.t += self.n as u128;
        self.buf[self.n..].fill(0);
        self.compress(true);
        let mut full = [0u8; 64];
        for i in 0..8 {
            full[8 * i..8 * i + 8].copy_from_slice(&self.h[i].to_le_bytes());
        }
        out[..self.out].copy_from_slice(&full[..self.out]);
    }
}

/// H' di Argon2: BLAKE2b a lunghezza variabile.
fn hprime(out: &mut [u8], input: &[&[u8]]) {
    let t = out.len();
    let t32 = (t as u32).to_le_bytes();
    if t <= 64 {
        let mut h = Blake2b::new(t);
        h.update(&t32);
        for i in input {
            h.update(i);
        }
        h.finalize(out);
        return;
    }
    let r = (t + 31) / 32 - 2;
    let mut v = [0u8; 64];
    let mut h = Blake2b::new(64);
    h.update(&t32);
    for i in input {
        h.update(i);
    }
    h.finalize(&mut v);
    out[..32].copy_from_slice(&v[..32]);
    for i in 1..r {
        let mut n = [0u8; 64];
        Blake2b::new(64).update(&v).finalize(&mut n);
        v = n;
        out[32 * i..32 * i + 32].copy_from_slice(&v[..32]);
    }
    let last = t - 32 * r;
    let mut n = [0u8; 64];
    Blake2b::new(last).update(&v).finalize(&mut n);
    out[32 * r..].copy_from_slice(&n[..last]);
}

type Block = [u64; 128];

#[inline(always)]
fn fbla(a: u64, b: u64) -> u64 {
    a.wrapping_add(b).wrapping_add(2u64.wrapping_mul((a as u32 as u64).wrapping_mul(b as u32 as u64)))
}

#[inline(always)]
fn gb(v: &mut Block, a: usize, b: usize, c: usize, d: usize) {
    v[a] = fbla(v[a], v[b]);
    v[d] = (v[d] ^ v[a]).rotate_right(32);
    v[c] = fbla(v[c], v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(24);
    v[a] = fbla(v[a], v[b]);
    v[d] = (v[d] ^ v[a]).rotate_right(16);
    v[c] = fbla(v[c], v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(63);
}

/// Permutazione P sui 16 word indicati.
fn perm(v: &mut Block, i: &[usize; 16]) {
    gb(v, i[0], i[4], i[8], i[12]);
    gb(v, i[1], i[5], i[9], i[13]);
    gb(v, i[2], i[6], i[10], i[14]);
    gb(v, i[3], i[7], i[11], i[15]);
    gb(v, i[0], i[5], i[10], i[15]);
    gb(v, i[1], i[6], i[11], i[12]);
    gb(v, i[2], i[7], i[8], i[13]);
    gb(v, i[3], i[4], i[9], i[14]);
}

/// Funzione di compressione G: `next = P(prev ^ refb) ^ prev ^ refb` (con `xor`: anche ^ next).
fn fill(prev: &Block, refb: &Block, next: &mut Block, xor: bool) {
    let mut r = [0u64; 128];
    for i in 0..128 {
        r[i] = prev[i] ^ refb[i];
    }
    let mut z = r;
    for row in 0..8 {
        let b = 16 * row;
        let idx: [usize; 16] = core::array::from_fn(|k| b + k);
        perm(&mut z, &idx);
    }
    for col in 0..8 {
        let idx: [usize; 16] = core::array::from_fn(|k| 2 * col + (k / 2) * 16 + (k % 2));
        perm(&mut z, &idx);
    }
    for i in 0..128 {
        let v = z[i] ^ r[i];
        next[i] = if xor { next[i] ^ v } else { v };
    }
}

fn to_block(b: &[u8]) -> Block {
    core::array::from_fn(|i| u64::from_le_bytes(b[8 * i..8 * i + 8].try_into().unwrap()))
}

/// Parametri di costo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Params {
    /// Passate sulla memoria.
    pub t: u32,
    /// Memoria in KiB.
    pub m: u32,
    /// Corsie (parallelismo).
    pub p: u32,
}

impl Params {
    /// Raccomandazione OWASP 2023+ per Argon2id: 19 MiB, 2 passate, 1 corsia.
    pub const DEFAULT: Params = Params { t: 2, m: 19 * 1024, p: 1 };

    /// Costi che si possono pagare. Arrivano anche dal disco, prima di sapere se la password è giusta: valori
    /// falsi non devono fermare il sistema, né per il tempo né per la memoria.
    pub fn check(self) -> Result<Params, crate::Error> {
        let Params { t, m, p } = self;
        if t == 0 || t > 64 || p == 0 || p > 64 || m < 8 * p || m > 1 << 18 {
            return Err(crate::Error::Invalid);
        }
        // Se la memoria non c'è lo si scopre qui, dove è solo un errore.
        Vec::<u8>::new().try_reserve_exact(m as usize * 1024).map_err(|_| crate::Error::TooBig)?;
        Ok(self)
    }
}

/// Argon2id completo: password, sale, segreto opzionale `k`, dati associati `x`.
pub fn argon2id(out: &mut [u8], pwd: &[u8], salt: &[u8], k: &[u8], x: &[u8], par: Params) {
    argon2(2, out, pwd, salt, k, x, par)
}

/// Come sopra col tipo scelto: 0 = Argon2d (lo usano i file di KeePass), 2 = Argon2id.
#[allow(clippy::too_many_arguments)]
pub fn argon2(y: u32, out: &mut [u8], pwd: &[u8], salt: &[u8], k: &[u8], x: &[u8], par: Params) {
    let Params { t, m, p } = par;
    assert!(t >= 1 && p >= 1 && m >= 8 * p && out.len() >= 4);
    let le = |v: u32| v.to_le_bytes();
    let mut h0 = [0u8; 72];
    {
        let mut h = Blake2b::new(64);
        h.update(&le(p)).update(&le(out.len() as u32)).update(&le(m)).update(&le(t)).update(&le(0x13)).update(&le(y));
        h.update(&le(pwd.len() as u32)).update(pwd).update(&le(salt.len() as u32)).update(salt);
        h.update(&le(k.len() as u32)).update(k).update(&le(x.len() as u32)).update(x);
        h.finalize(&mut h0[..64]);
    }
    let lanes = p as usize;
    let mprime = 4 * lanes * (m as usize / (4 * lanes));
    let q = mprime / lanes;
    let sl = q / 4;
    let mut mem: Vec<Block> = vec![[0u64; 128]; mprime];
    for l in 0..lanes {
        for j in 0..2u32 {
            h0[64..68].copy_from_slice(&le(j));
            h0[68..72].copy_from_slice(&le(l as u32));
            let mut b = [0u8; 1024];
            hprime(&mut b, &[&h0]);
            mem[l * q + j as usize] = to_block(&b);
        }
    }
    let zero: Block = [0; 128];
    for pass in 0..t as usize {
        for s in 0..4usize {
            for l in 0..lanes {
                let indep = y == 2 && pass == 0 && s < 2;
                let mut input: Block = [0; 128];
                let mut addr: Block = [0; 128];
                if indep {
                    input[0] = pass as u64;
                    input[1] = l as u64;
                    input[2] = s as u64;
                    input[3] = mprime as u64;
                    input[4] = t as u64;
                    input[5] = y as u64;
                }
                let next_addr = |input: &mut Block, addr: &mut Block| {
                    input[6] += 1;
                    let mut tmp = [0u64; 128];
                    fill(&zero, input, &mut tmp, false);
                    fill(&zero, &tmp.clone(), addr, false);
                };
                let start = if pass == 0 && s == 0 { 2 } else { 0 };
                if indep && start == 2 {
                    next_addr(&mut input, &mut addr);
                }
                for i in start..sl {
                    let cur = l * q + s * sl + i;
                    let prev = if s * sl + i == 0 { l * q + q - 1 } else { cur - 1 };
                    let rnd = if indep {
                        if i % 128 == 0 {
                            next_addr(&mut input, &mut addr);
                        }
                        addr[i % 128]
                    } else {
                        mem[prev][0]
                    };
                    let mut rl = ((rnd >> 32) as usize) % lanes;
                    if pass == 0 && s == 0 {
                        rl = l;
                    }
                    let same = rl == l;
                    let area = if pass == 0 {
                        if s == 0 {
                            i - 1
                        } else if same {
                            s * sl + i - 1
                        } else {
                            s * sl - (i == 0) as usize
                        }
                    } else if same {
                        q - sl + i - 1
                    } else {
                        q - sl - (i == 0) as usize
                    } as u64;
                    let j1 = rnd & 0xffff_ffff;
                    let x = (j1 * j1) >> 32;
                    let rel = area - 1 - ((area * x) >> 32);
                    let st = if pass == 0 || s == 3 { 0 } else { (s + 1) * sl } as u64;
                    let refi = rl * q + ((st + rel) % q as u64) as usize;
                    let (pb, rb) = (mem[prev], mem[refi]);
                    fill(&pb, &rb, &mut mem[cur], pass > 0);
                }
            }
        }
    }
    let mut c = mem[q - 1];
    for l in 1..lanes {
        for i in 0..128 {
            c[i] ^= mem[l * q + q - 1][i];
        }
    }
    let mut cb = [0u8; 1024];
    for i in 0..128 {
        cb[8 * i..8 * i + 8].copy_from_slice(&c[i].to_le_bytes());
    }
    hprime(out, &[&cb]);
}
