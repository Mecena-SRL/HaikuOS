//! Codificatore SBC (A2DP, appendice B): ciò che ogni cuffia e cassa Bluetooth sa ascoltare. 44,1 kHz, stereo
//! unito, 16 blocchi, 8 bande, bit dati a orecchio. Solo numeri interi, come il resto del suono.
use alloc::vec::Vec;

const Q: u32 = 24;
const fn q(x: f64) -> i64 {
    (x * (1 << Q) as f64 + if x < 0.0 { -0.5 } else { 0.5 }) as i64
}

/// La finestra dello standard (tabella 12.24): 80 valori. La seconda metà è lo specchio della prima, con
/// il segno girato a 48 e 64.
const HALF: [f64; 41] = [
    0.0, 1.56575398E-04, 3.43256425E-04, 5.54620202E-04, 8.23919506E-04, 1.13992507E-03, 1.47640169E-03, 1.78371725E-03, 2.01182542E-03, 2.10371989E-03, 1.99454554E-03,
    1.61656283E-03, 9.02154502E-04, -1.78805361E-04, -1.64973098E-03, -3.49717454E-03, 5.65949473E-03, 8.02941163E-03, 1.04584443E-02, 1.27472335E-02, 1.46525263E-02,
    1.59045603E-02, 1.62208471E-02, 1.53184106E-02, 1.29371806E-02, 8.85757540E-03, 2.92408442E-03, -4.91578024E-03, -1.46404076E-02, -2.61098752E-02, -3.90751381E-02,
    -5.31873032E-02, 6.79989431E-02, 8.29847578E-02, 9.75753918E-02, 1.11196689E-01, 1.23264548E-01, 1.33264415E-01, 1.40753505E-01, 1.45389847E-01, 1.46955068E-01,
];
const WINDOW: [i64; 80] = {
    let (mut w, mut i) = ([0; 80], 0);
    while i < 80 {
        w[i] = if i <= 40 { q(HALF[i]) } else { q(HALF[80 - i]) };
        i += 1;
    }
    w[48] = -w[48];
    w[64] = -w[64];
    w
};
/// cos(n·π/16).
const COS: [i64; 9] = [q(1.0), q(0.980_785_280_403_230_4), q(0.923_879_532_511_286_7), q(0.831_469_612_302_545_2), q(core::f64::consts::FRAC_1_SQRT_2), q(0.555_570_233_019_602_2), q(0.382_683_432_365_089_8), q(0.195_090_322_016_128_27), 0];

const fn cos(n: usize) -> i64 {
    match n % 32 {
        k @ 0..=8 => COS[k],
        k @ 9..=16 => -COS[16 - k],
        k @ 17..=24 => -COS[k - 16],
        k => COS[32 - k],
    }
}

/// Quanto conta ogni banda per l'orecchio, a 44,1 kHz.
const OFFSET: [i32; 8] = [-4, 0, 0, 0, 0, 0, 1, 2];
/// Bit dopo la virgola di un valore di banda.
const F: u32 = 8;

pub struct Encoder {
    bitpool: i32,
    /// Ultimi 80 campioni per canale, dal più nuovo.
    x: [[i32; 80]; 2],
}

struct Bits<'a> {
    out: &'a mut Vec<u8>,
    acc: u32,
    n: u32,
}

impl Bits<'_> {
    fn put(&mut self, v: u32, n: u32) {
        for k in (0..n).rev() {
            self.acc = self.acc << 1 | v >> k & 1;
            self.n += 1;
            if self.n == 8 {
                self.out.push(self.acc as u8);
                (self.acc, self.n) = (0, 0);
            }
        }
    }
}

impl Encoder {
    pub fn new(bitpool: u8) -> Encoder {
        Encoder { bitpool: bitpool.clamp(2, 128) as i32, x: [[0; 80]; 2] }
    }

    /// Byte di un pezzo (128 campioni per canale).
    pub fn size(&self) -> usize {
        4 + 8 + (8 + 16 * self.bitpool as usize).div_ceil(8)
    }

    fn bands(x: &mut [i32; 80], pcm: impl Iterator<Item = i16>) -> [i64; 8] {
        x.copy_within(..72, 8);
        for (i, s) in pcm.enumerate() {
            x[7 - i] = s as i32;
        }
        let y: [i64; 16] = core::array::from_fn(|i| (0..5).map(|k| WINDOW[i + 16 * k] * x[i + 16 * k] as i64).sum::<i64>() >> 8);
        core::array::from_fn(|i| (0..16).map(|k| cos((2 * i + 1) * (k + 28)) * y[k]).sum::<i64>() >> (2 * Q - 8 - F))
    }

    /// Un pezzo da 128 campioni per canale (`pcm`: 256, sinistra e destra) in coda a `out`.
    pub fn frame(&mut self, pcm: &[i16], out: &mut Vec<u8>) {
        let mut s = [[[0i64; 8]; 2]; 16];
        for (b, p) in s.iter_mut().zip(pcm.chunks_exact(16)) {
            for ch in 0..2 {
                b[ch] = Self::bands(&mut self.x[ch], p.iter().skip(ch).step_by(2).copied());
            }
        }
        let scale = |v: &mut dyn Iterator<Item = i64>| {
            let m = v.map(i64::abs).max().unwrap_or(0);
            (0..15).find(|&k| m < 2 << (k + F)).unwrap_or(15)
        };
        let mut scf: [[u32; 8]; 2] = core::array::from_fn(|c| core::array::from_fn(|k| scale(&mut s.iter().map(|b| b[c][k]))));
        // Somma e differenza dove costano meno; mai nell'ultima banda.
        let mut join = 0u32;
        for k in 0..7 {
            let (m, d) = (scale(&mut s.iter().map(|b| (b[0][k] + b[1][k]) >> 1)), scale(&mut s.iter().map(|b| (b[0][k] - b[1][k]) >> 1)));
            if m + d < scf[0][k] + scf[1][k] {
                join |= 0x80 >> k;
                (scf[0][k], scf[1][k]) = (m, d);
                for b in &mut s {
                    (b[0][k], b[1][k]) = ((b[0][k] + b[1][k]) >> 1, (b[0][k] - b[1][k]) >> 1);
                }
            }
        }
        let bits = self.share(&scf);
        let at = out.len();
        out.extend_from_slice(&[0x9C, 0xBD, self.bitpool as u8, 0]);
        let mut w = Bits { out, acc: 0, n: 0 };
        w.put(join, 8);
        scf.iter().flatten().for_each(|&f| w.put(f, 4));
        for b in &s {
            for ch in 0..2 {
                for k in (0..8).filter(|&k| bits[ch][k] > 0) {
                    let (n, f) = (bits[ch][k], scf[ch][k] + F);
                    let top = (1i64 << n) - 1;
                    w.put(((b[ch][k] + (2 << f)) * top >> (f + 2)).clamp(0, top - 1) as u32, n);
                }
            }
        }
        if w.n > 0 {
            w.put(0, 8 - w.n);
        }
        out[at + 3] = crc([out[at + 1], out[at + 2]].iter().chain(&out[at + 4..at + 13]).copied());
    }

    /// Quanti bit a ogni banda (12.6.3): `bitpool` in tutto, prima a chi si sente di più.
    fn share(&self, scf: &[[u32; 8]; 2]) -> [[u32; 8]; 2] {
        let need: [[i32; 8]; 2] = core::array::from_fn(|c| {
            core::array::from_fn(|k| match scf[c][k] as i32 {
                0 => -5,
                f if f > OFFSET[k] => (f - OFFSET[k]) / 2,
                f => f - OFFSET[k],
            })
        });
        let (mut count, mut slice) = (0, need.iter().flatten().max().unwrap_or(&0) + 1);
        let mut extra = 0;
        loop {
            slice -= 1;
            count += extra;
            extra = need.iter().flatten().map(|&n| if n == slice + 1 { 2 } else { (n > slice + 1 && n < slice + 16) as i32 }).sum();
            if count + extra >= self.bitpool {
                break;
            }
        }
        if count + extra == self.bitpool {
            count += extra;
            slice -= 1;
        }
        let mut bits = need.map(|c| c.map(|n| if n < slice + 2 { 0 } else { (n - slice).min(16) }));
        let order = || (0..8).flat_map(|k| [(0, k), (1, k)]);
        for (c, k) in order() {
            if count >= self.bitpool {
                break;
            }
            if (2..16).contains(&bits[c][k]) {
                bits[c][k] += 1;
                count += 1;
            } else if need[c][k] == slice + 1 && self.bitpool > count + 1 {
                bits[c][k] = 2;
                count += 2;
            }
        }
        for (c, k) in order() {
            if count >= self.bitpool {
                break;
            }
            if bits[c][k] < 16 {
                bits[c][k] += 1;
                count += 1;
            }
        }
        bits.map(|c| c.map(|b| b as u32))
    }
}

fn crc(b: impl Iterator<Item = u8>) -> u8 {
    b.fold(0x0F, |mut c, x| {
        for k in (0..8).rev() {
            let top = c >> 7 ^ x >> k & 1;
            c = c << 1 ^ top * 0x1D;
        }
        c
    })
}
