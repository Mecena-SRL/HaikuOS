//! Matrici compresse e il conto che riempie un modello: matrice per vettore.
//!
//! I pesi del file si riscrivono in due forme nostre, uguali per processore e schede. Ogni riga sta di
//! seguito, a parole di 32 bit, divisa in blocchi da 32 numeri:
//! - **otto bit**: le scale dei blocchi (mezzi float, due per parola), poi i numeri con segno;
//! - **quattro bit**: per ogni blocco scala e base (una parola), poi i numeri da 0 a 15; peso = scala × q + base.
//!   I primi sedici del blocco nelle metà basse dei byte, gli altri nelle alte.
//!
//! Anche il vettore si porta a otto bit, a blocchi: numeri, poi le scale, poi scala × somma del blocco.

use alloc::{vec, vec::Vec};

use crate::gguf::{Kind, Tensor};
use crate::math::{half, to_half};

/// Numeri di un blocco.
pub const B: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Q4,
    Q8,
}

/// I numeri di un blocco Q5_0: quattro bit in fila come in Q4_0, il quinto a parte.
fn five(b: &[u8]) -> [i8; 32] {
    let hi = u32::from_le_bytes([b[2], b[3], b[4], b[5]]);
    core::array::from_fn(|i| {
        let lo = if i < 16 { b[6 + i] & 15 } else { b[6 + i - 16] >> 4 };
        (lo | (hi >> i & 1) as u8 * 16) as i8 - 16
    })
}

impl Form {
    pub fn of(k: Kind) -> Form {
        match k {
            Kind::Q4_0 | Kind::Q4K => Form::Q4,
            _ => Form::Q8,
        }
    }
    /// Parole di intestazione di una riga di `n` blocchi.
    pub const fn head(self, n: usize) -> usize {
        match self {
            Form::Q4 => n,
            Form::Q8 => n.div_ceil(2),
        }
    }
    /// Parole di una riga.
    pub const fn stride(self, n: usize) -> usize {
        self.head(n)
            + match self {
                Form::Q4 => 4 * n,
                Form::Q8 => 8 * n,
            }
    }
}

/// Parole di un vettore di `n` blocchi.
pub const fn x_words(n: usize) -> usize {
    10 * n
}

fn f16_at(b: &[u8]) -> f32 {
    half(u16::from_le_bytes([b[0], b[1]]))
}

/// Scale e basi di un blocco grande a 4 o 5 bit: (scala, base) per ognuno degli otto gruppi da 32.
fn super4(b: &[u8]) -> [(f32, f32); 8] {
    let (d, m, s) = (f16_at(b), f16_at(&b[2..]), &b[4..16]);
    core::array::from_fn(|j| {
        let (sc, mn) = if j < 4 {
            (s[j] & 63, s[4 + j] & 63)
        } else {
            (s[4 + j] & 15 | s[j - 4] >> 6 << 4, s[4 + j] >> 4 | s[j] >> 6 << 4)
        };
        (d * sc as f32, -(m * mn as f32))
    })
}

/// I 32 mezzi byte del gruppo `j` di un blocco grande: due gruppi vicini si dividono gli stessi 32 byte,
/// il primo nelle metà basse.
fn nibbles(q: &[u8], j: usize) -> [u8; 32] {
    core::array::from_fn(|i| q[j / 2 * 32 + i] >> (j % 2 * 4) & 15)
}

/// Una riga del file, in numeri normali.
pub fn floats(kind: Kind, src: &[u8], out: &mut [f32]) {
    let (n, size) = kind.block();
    for (b, o) in src.chunks_exact(size).zip(out.chunks_exact_mut(n)) {
        match kind {
            Kind::F32 => o[0] = f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            Kind::F16 => o[0] = f16_at(b),
            Kind::Bf16 => o[0] = f32::from_bits((u16::from_le_bytes([b[0], b[1]]) as u32) << 16),
            Kind::Q8_0 => {
                let d = f16_at(b);
                o.iter_mut().zip(&b[2..]).for_each(|(o, &q)| *o = d * q as i8 as f32);
            }
            Kind::Q4_0 => {
                let d = f16_at(b);
                for i in 0..16 {
                    o[i] = d * ((b[2 + i] & 15) as f32 - 8.0);
                    o[16 + i] = d * ((b[2 + i] >> 4) as f32 - 8.0);
                }
            }
            Kind::Q5_0 => {
                let d = f16_at(b);
                five(b).into_iter().zip(o).for_each(|(q, o)| *o = d * q as f32);
            }
            Kind::Q4K => {
                for (j, (s, m)) in super4(b).into_iter().enumerate() {
                    let q = nibbles(&b[16..], j);
                    (0..32).for_each(|i| o[32 * j + i] = s * q[i] as f32 + m);
                }
            }
            Kind::Q5K => {
                // Prima i quinti bit: il gruppo `j` ha il bit `j` di 32 byte.
                let hi = &b[16..48];
                for (j, (s, m)) in super4(b).into_iter().enumerate() {
                    let q = nibbles(&b[48..], j);
                    (0..32).for_each(|i| o[32 * j + i] = s * (q[i] | (hi[i] >> j & 1) << 4) as f32 + m);
                }
            }
            Kind::Q6K => {
                let (lo, hi, sc, d) = (&b[..128], &b[128..192], &b[192..208], f16_at(&b[208..]));
                for i in 0..256 {
                    let l = lo[i / 128 * 64 + i % 64] >> (i / 64 % 2 * 4) & 15;
                    let h = hi[i / 128 * 32 + i % 32] >> (i / 32 % 4 * 2) & 3;
                    o[i] = d * sc[i / 16] as i8 as f32 * ((l | h << 4) as i32 - 32) as f32;
                }
            }
        }
    }
}

/// Una riga del file nella nostra forma. `tmp` ha i numeri di una riga, completata a blocchi interi.
pub fn pack(kind: Kind, src: &[u8], tmp: &mut [f32], out: &mut [u32]) {
    let n = tmp.len() / B;
    match Form::of(kind) {
        Form::Q4 => {
            let (head, body) = out.split_at_mut(n);
            let mut put = |b: usize, s: f32, m: f32, q: [u8; 16]| {
                head[b] = to_half(s) as u32 | (to_half(m) as u32) << 16;
                for w in 0..4 {
                    body[4 * b + w] = u32::from_le_bytes([q[4 * w], q[4 * w + 1], q[4 * w + 2], q[4 * w + 3]]);
                }
            };
            let sixteen = |b: &[u8]| -> [u8; 16] { core::array::from_fn(|i| b[i]) };
            if kind == Kind::Q4_0 {
                for (b, s) in src.chunks_exact(18).enumerate() {
                    let d = f16_at(s);
                    // Scala negativa: si può, i numeri restano giusti.
                    put(b, d, -8.0 * d, sixteen(&s[2..]));
                }
            } else {
                for (k, s) in src.chunks_exact(144).enumerate() {
                    for (j, (sc, m)) in super4(s).into_iter().enumerate() {
                        let q = nibbles(&s[16..], j);
                        put(8 * k + j, sc, m, core::array::from_fn(|i| q[i] | q[16 + i] << 4));
                    }
                }
            }
        }
        Form::Q8 => {
            let (head, body) = out.split_at_mut(n.div_ceil(2));
            head.fill(0);
            let mut scale = |b: usize, s: u16| head[b / 2] |= (s as u32) << (16 * (b % 2));
            if kind == Kind::Q5_0 {
                // Da -16 a 15: entrano negli 8 bit senza perdere niente.
                for (b, s) in src.chunks_exact(22).enumerate() {
                    scale(b, u16::from_le_bytes([s[0], s[1]]));
                    let q = five(s);
                    for w in 0..8 {
                        body[8 * b + w] = u32::from_le_bytes(core::array::from_fn(|i| q[4 * w + i] as u8));
                    }
                }
                return;
            }
            if kind == Kind::Q8_0 {
                for (b, s) in src.chunks_exact(34).enumerate() {
                    scale(b, u16::from_le_bytes([s[0], s[1]]));
                    for w in 0..8 {
                        // -128 non c'è mai nei file fatti bene, e i conti veloci non lo reggono.
                        body[8 * b + w] = u32::from_le_bytes(core::array::from_fn(|i| (s[2 + 4 * w + i] as i8).max(-127) as u8));
                    }
                }
                return;
            }
            tmp.fill(0.0);
            floats(kind, src, tmp);
            for (b, v) in tmp.chunks_exact(B).enumerate() {
                let top = v.iter().fold(0f32, |a, x| a.max(x.abs()));
                let s = to_half(top / 127.0);
                scale(b, s);
                let k = if s == 0 { 0.0 } else { 1.0 / half(s) };
                for w in 0..8 {
                    body[8 * b + w] = u32::from_le_bytes(core::array::from_fn(|i| libm::rintf(v[4 * w + i] * k).clamp(-127.0, 127.0) as i8 as u8));
                }
            }
        }
    }
}

/// Riporta una riga in numeri normali.
pub fn unpack(form: Form, row: &[u32], out: &mut [f32]) {
    let n = out.len() / B;
    let (head, body) = row.split_at(form.head(n));
    for (b, o) in out.chunks_exact_mut(B).enumerate() {
        match form {
            Form::Q4 => {
                let (s, m) = (half(head[b] as u16), half((head[b] >> 16) as u16));
                for (i, o) in o.iter_mut().enumerate() {
                    *o = s * (body[4 * b + i % 16 / 4] >> (i % 4 * 8 + i / 16 * 4) & 15) as f32 + m;
                }
            }
            Form::Q8 => {
                let s = half((head[b / 2] >> (16 * (b % 2))) as u16);
                for (i, o) in o.iter_mut().enumerate() {
                    *o = s * (body[8 * b + i / 4] >> (i % 4 * 8)) as u8 as i8 as f32;
                }
            }
        }
    }
}

/// Porta un vettore a otto bit. `out` ha `x_words` parole; ciò che manca a un blocco intero vale zero.
#[inline(always)]
pub fn pack_x(x: &[f32], out: &mut [u32]) {
    let n = x.len().div_ceil(B);
    let (q, rest) = out[..x_words(n)].split_at_mut(8 * n);
    let (scales, sums) = rest.split_at_mut(n);
    for (b, v) in x.chunks(B).enumerate() {
        let mut f = [0f32; B];
        f[..v.len()].copy_from_slice(v);
        let mut top = 0f32;
        for x in f {
            top = if x.abs() > top { x.abs() } else { top };
        }
        let (s, k) = if top > 0.0 { (top / 127.0, 127.0 / top) } else { (0.0, 0.0) };
        let mut i8s = [0i8; B];
        let mut sum = 0i32;
        for i in 0..B {
            // Al più vicino: sommando 1,5 × 2^23 i bit bassi sono già l'intero.
            let v = (f[i] * k + 12_582_912.0).to_bits() as i32 - 12_582_912f32.to_bits() as i32;
            i8s[i] = v as i8;
            sum += v;
        }
        for w in 0..8 {
            q[8 * b + w] = u32::from_le_bytes(core::array::from_fn(|i| i8s[4 * w + i] as u8));
        }
        scales[b] = s.to_bits();
        sums[b] = (s * sum as f32).to_bits();
    }
}

/// Una riga per un vettore di `n` blocchi, senza istruzioni speciali: è il riferimento.
pub fn dot(form: Form, n: usize, row: &[u32], x: &[u32]) -> f32 {
    let (head, body) = row[..form.stride(n)].split_at(form.head(n));
    let (q, rest) = x[..x_words(n)].split_at(8 * n);
    let (scales, sums) = rest.split_at(n);
    let mut all = 0f32;
    for b in 0..n {
        let x = q[8 * b..][..8].iter().flat_map(|w| w.to_le_bytes()).map(|v| v as i8 as i32);
        let s = f32::from_bits(scales[b]);
        all += match form {
            Form::Q4 => {
                let w = &body[4 * b..][..4];
                let sum: i32 = x.enumerate().map(|(i, x)| x * (w[i % 16 / 4] >> (i % 4 * 8 + i / 16 * 4) & 15) as i32).sum();
                half(head[b] as u16) * (s * sum as f32) + half((head[b] >> 16) as u16) * f32::from_bits(sums[b])
            }
            Form::Q8 => {
                let w = body[8 * b..][..8].iter().flat_map(|w| w.to_le_bytes()).map(|v| v as i8 as i32);
                half((head[b / 2] >> (16 * (b % 2))) as u16) * (s * w.zip(x).map(|(a, b)| a * b).sum::<i32>() as f32)
            }
        };
    }
    all
}

#[cfg(target_arch = "x86_64")]
mod fast {
    use super::*;
    use core::arch::x86_64::*;

    /// Somma i 32 prodotti di `u` (senza segno) e `s` (con segno), in otto parti.
    #[inline(always)]
    unsafe fn eight(u: __m256i, s: __m256i) -> __m256 {
        _mm256_cvtepi32_ps(_mm256_madd_epi16(_mm256_maddubs_epi16(u, s), _mm256_set1_epi16(1)))
    }

    /// Come `super::dot`. Le somme dei blocchi sono intere: cambia solo l'ordine in cui si sommano tra loro.
    #[target_feature(enable = "avx2")]
    pub unsafe fn dot(form: Form, n: usize, row: &[u32], x: &[u32]) -> f32 {
        let (head, body) = row[..form.stride(n)].split_at(form.head(n));
        let (q, rest) = x[..x_words(n)].split_at(8 * n);
        let (scales, sums) = rest.split_at(n);
        let (mut all, mut base) = (_mm256_setzero_ps(), 0f32);
        for b in 0..n {
            let xs = _mm256_loadu_si256(q.as_ptr().add(8 * b).cast());
            let s = f32::from_bits(scales[b]);
            let (k, v) = match form {
                Form::Q4 => {
                    let w = _mm_loadu_si128(body.as_ptr().add(4 * b).cast());
                    let w = _mm256_set_m128i(_mm_srli_epi16(w, 4), w);
                    base += half((head[b] >> 16) as u16) * f32::from_bits(sums[b]);
                    (half(head[b] as u16) * s, eight(_mm256_and_si256(w, _mm256_set1_epi8(15)), xs))
                }
                Form::Q8 => {
                    let w = _mm256_loadu_si256(body.as_ptr().add(8 * b).cast());
                    // Il primo dei due senza segno: il segno passa all'altro.
                    (half((head[b / 2] >> (16 * (b % 2))) as u16) * s, eight(_mm256_abs_epi8(w), _mm256_sign_epi8(xs, w)))
                }
            };
            all = _mm256_add_ps(all, _mm256_mul_ps(v, _mm256_set1_ps(k)));
        }
        let mut v = [0f32; 8];
        _mm256_storeu_ps(v.as_mut_ptr(), all);
        v.iter().sum::<f32>() + base
    }
}

/// Una riga per un vettore, nel modo più veloce che c'è.
#[inline(always)]
pub fn dot_on(avx2: bool, form: Form, n: usize, row: &[u32], x: &[u32]) -> f32 {
    #[cfg(target_arch = "x86_64")]
    if avx2 {
        // SAFETY: chi chiama ha controllato il processore; le lunghezze le controlla la funzione.
        return unsafe { fast::dot(form, n, row, x) };
    }
    let _ = avx2;
    dot(form, n, row, x)
}

/// Una matrice nella memoria del modello, a fasce di pagine intere: le fasce sono i tratti delle schede.
#[derive(Clone, Copy, Debug)]
pub struct Mat {
    pub form: Form,
    pub rows: usize,
    pub cols: usize,
    /// Primo byte della matrice nella memoria del modello.
    pub at: usize,
    /// Righe di una fascia, e pagine che occupa.
    pub band: usize,
    pub pages: usize,
}

/// Byte di una fascia, circa: abbastanza da non perdere tempo a lanciarla.
const BAND: usize = 1 << 20;

impl Mat {
    pub fn new(t: &Tensor, at: usize) -> Mat {
        let form = Form::of(t.kind);
        let stride = 4 * form.stride(t.cols.div_ceil(B));
        let band = (BAND / stride).clamp(1, t.rows);
        Mat { form, rows: t.rows, cols: t.cols, at, band, pages: (band * stride).div_ceil(crate::PAGE) }
    }
    pub fn blocks(&self) -> usize {
        self.cols.div_ceil(B)
    }
    pub fn bands(&self) -> usize {
        self.rows.div_ceil(self.band)
    }
    pub fn bytes(&self) -> usize {
        self.bands() * self.pages * crate::PAGE
    }
    /// Primo byte della riga `r`.
    pub fn row(&self, r: usize) -> usize {
        self.at + r / self.band * self.pages * crate::PAGE + r % self.band * 4 * self.form.stride(self.blocks())
    }
}

/// Numeri in fila per le prove di altri moduli.
#[doc(hidden)]
pub fn noise(seed: u32, n: usize) -> Vec<f32> {
    let mut x = seed | 1;
    let mut v = vec![0.0; n];
    v.iter_mut().for_each(|v| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        *v = (x as i32 as f32 / i32::MAX as f32) * if x % 7 == 0 { 3.0 } else { 1.0 };
    });
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(a: &[f32], b: &[f32]) -> f32 {
        a.iter().zip(b).map(|(a, b)| a * b).sum()
    }

    /// Ogni formato del file, riletto dalla nostra forma, è quello di partenza.
    #[test]
    fn forme_esatte() {
        for (kind, size) in [(Kind::Q4_0, 18), (Kind::Q5_0, 22), (Kind::Q8_0, 34)] {
            let n = 5;
            // Scala piccola, positiva o negativa; -128 non c'è mai.
            let src: Vec<u8> = (0..n * size).map(|i| if i % size == 1 { 0x2C | (i / size % 2 * 128) as u8 } else { (i * 97 >> 2 & 127) as u8 }).collect();
            let form = Form::of(kind);
            let (mut want, mut got, mut row) = (vec![0.0; n * B], vec![0.0; n * B], vec![0; form.stride(n)]);
            pack(kind, &src, &mut vec![0.0; n * B], &mut row);
            floats(kind, &src, &mut want);
            unpack(form, &row, &mut got);
            assert!(want.iter().zip(&got).all(|(a, b)| (a - b).abs() < 1e-4), "{kind:?}");
        }
    }

    #[test]
    fn otto_bit_e_vettore_corto() {
        // 40 numeri: il secondo blocco è pieno a metà.
        let (w, x) = (noise(3, 40), noise(9, 40));
        let src: Vec<u8> = w.iter().flat_map(|v| v.to_le_bytes()).collect();
        let (mut tmp, mut row, mut xs) = ([0.0; 64], vec![0; Form::Q8.stride(2)], vec![0; x_words(2)]);
        pack(Kind::F32, &src, &mut tmp, &mut row);
        pack_x(&x, &mut xs);
        let mut back = [0.0; 64];
        unpack(Form::Q8, &row, &mut back);
        assert!(back.iter().zip(&w).all(|(a, b)| (a - b).abs() < 0.013) && back[40..].iter().all(|&v| v == 0.0));
        let d = dot(Form::Q8, 2, &row, &xs);
        assert!((d - plain(&w, &x)).abs() < 0.15, "{d} {}", plain(&w, &x));
    }

    #[test]
    fn veloce_come_il_riferimento() {
        #[cfg(target_arch = "x86_64")]
        if std::is_x86_feature_detected!("avx2") {
            for n in [1, 2, 7, 32] {
                let mut xs = vec![0; x_words(n)];
                pack_x(&noise(5, n * B), &mut xs);
                for (form, kind, size) in [(Form::Q8, Kind::Q8_0, 34), (Form::Q4, Kind::Q4_0, 18)] {
                    let src: Vec<u8> = (0..n * size).map(|i| if i % size == 1 { 0x2C } else { (i * 97 >> 2) as u8 }).collect();
                    let (mut tmp, mut row) = (vec![0.0; n * B], vec![0; form.stride(n)]);
                    pack(kind, &src, &mut tmp, &mut row);
                    let (a, b) = (dot(form, n, &row, &xs), dot_on(true, form, n, &row, &xs));
                    assert!((a - b).abs() <= a.abs().max(1.0) * 1e-5, "{form:?} {n}: {a} {b}");
                }
            }
        }
    }
}
