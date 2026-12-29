//! Una cuffia finta: rimette insieme i messaggi, controlla RTP e legge SBC.
use haudio::sbc::*;

/// Lettore SBC in virgola mobile, come lo descrive lo standard.
pub struct Reader {
    v: [[f64; 160]; 2],
}

impl Reader {
    pub fn new() -> Reader {
        Reader { v: [[0.0; 160]; 2] }
    }

    /// Un blocco: com'è fatto, i campioni alternati (±1) e quanti byte ha preso. `None` se è rovinato.
    pub fn frame(&mut self, b: &[u8]) -> Option<(Conf, Vec<f64>, usize)> {
        if b.len() < 12 || (b[0] != 0x9C || b[1] & 3 != 1) && b[..3] != [0xAD, 0, 0] {
            return None;
        }
        let rate = [16_000, 32_000, 44_100, 48_000][b[1] as usize >> 6];
        let mode = [Mode::Mono, Mode::Dual, Mode::Stereo, Mode::Joint][b[1] as usize >> 2 & 3];
        let c = if b[0] == 0xAD { Conf::VOICE } else { Conf { rate, mode, blocks: (b[1] >> 4 & 3) * 4 + 4, bitpool: b[2] } };
        let b = b.get(..c.bytes())?;
        let mut at = 32;
        let mut get = |n: usize| (0..n).fold(0u32, |v, _| (at += 1, v << 1 | (b[(at - 1) / 8] >> (7 - (at - 1) % 8) & 1) as u32).1);
        let join = if mode == Mode::Joint { get(8) } else { 0 };
        let mut sf = [[0u8; SUB]; 2];
        sf[..c.ch()].iter_mut().flatten().for_each(|f| *f = get(4) as u8);
        let bits = share(&c, &sf);
        let mut s = vec![[[0f64; SUB]; 2]; c.blocks as usize];
        for s in &mut s {
            for k in 0..c.ch() {
                for b in 0..SUB {
                    let n = bits[k][b] as usize;
                    if n > 0 {
                        s[k][b] = 2f64.powi(sf[k][b] as i32 + 1) * ((get(n) as f64 * 2.0 + 1.0) / ((1u64 << n) - 1) as f64 - 1.0);
                    }
                }
            }
            for b in (0..SUB).filter(|b| join >> (7 - b) & 1 != 0) {
                (s[0][b], s[1][b]) = (s[0][b] + s[1][b], s[0][b] - s[1][b]);
            }
        }
        let head = b[1..3].iter().chain(&b[4..4 + (join_len(mode) + 4 * SUB * c.ch()) / 8]);
        let crc = head.flat_map(|b| (0..8).rev().map(move |i| b >> i & 1)).fold(0x0Fu8, |c, b| c << 1 ^ if c >> 7 ^ b != 0 { 0x1D } else { 0 });
        if crc != b[3] {
            return None;
        }
        let mut out = vec![0.0; c.frames() * c.ch()];
        for (t, s) in s.iter().enumerate() {
            for k in 0..c.ch() {
                let v = &mut self.v[k];
                v.copy_within(0..144, 16);
                for i in 0..16 {
                    v[i] = (0..SUB).map(|b| ((b as f64 + 0.5) * (i as f64 + 4.0) * std::f64::consts::PI / 8.0).cos() * s[k][b]).sum();
                }
                for j in 0..SUB {
                    let u = |i: usize| if i % 2 == 0 { v[i * 16 + j] } else { v[i * 16 + 8 + j] };
                    let x: f64 = (0..10).map(|i| u(i) * C[i * 8 + j] as f64).sum();
                    out[(t * SUB + j) * c.ch() + k] = x * -8.0 / 2f64.powi(31 + 15);
                }
            }
        }
        Some((c, out, c.bytes()))
    }
}

fn join_len(m: Mode) -> usize {
    if m == Mode::Joint { 8 } else { 0 }
}

/// Quanto il suono letto somiglia a quello dato, in dB, con `late` fotogrammi di ritardo; si guarda dopo `skip`.
pub fn snr(want: &[f64], got: &[f64], ch: usize, late: usize, skip: usize) -> f64 {
    let (w, g) = (&want[skip * ch..], &got[(skip + late) * ch..]);
    let (s, e) = w.iter().zip(g).fold((0.0, 0.0), |(s, e), (w, g)| (s + w * w, e + (w - g) * (w - g)));
    10.0 * (s / e.max(1e-30)).log10()
}

/// Un messaggio AAC in LATM (ISO 14496-3, §1.7.3), letto campo per campo: come è fatto il suono, e il blocco.
pub fn latm(m: &[u8]) -> Option<([u8; 2], Vec<u8>)> {
    let mut at = 0;
    let mut bits = |n: usize| {
        let v = (at..at + n).try_fold(0u32, |v, i| Some(v << 1 | (*m.get(i / 8)? >> (7 - i % 8) & 1) as u32));
        at += n;
        v
    };
    // Dice com'è fatto; versione 0, tutto insieme, un blocco, un programma, uno strato.
    if bits(1 + 1)? != 0 || bits(1)? != 1 || bits(6 + 4 + 3)? != 0 {
        return None;
    }
    let asc = (bits(16)? as u16).to_be_bytes();
    // Lunghezza detta ogni volta, bit variabili, nient'altro dietro.
    if bits(3)? != 0 || bits(8)? != 0xFF || bits(2)? != 0 {
        return None;
    }
    let mut n = 0;
    loop {
        let b = bits(8)?;
        n += b as usize;
        if b < 255 {
            break;
        }
    }
    let data = (0..n).map(|_| Some(bits(8)? as u8)).collect::<Option<Vec<u8>>>()?;
    (at.div_ceil(8) == m.len()).then_some((asc, data))
}
