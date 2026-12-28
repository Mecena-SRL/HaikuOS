//! Potenze di trasmissione: quella voluta per ogni velocità e i limiti di legge per canale, dalle
//! tabelle del file del firmware.
use crate::bb::Chan;
use crate::io::Io;
use haiku_nicdrv::Hw;

/// Canali a 2.4 e a 5 GHz di cui il file dà i limiti.
const CHANNELS: usize = 14 + 53;
/// Regole mondiali, le più strette: valgono dove il paese non dice niente.
const WORLD: u8 = 0;

/// Limiti di un canale con una o due antenne (secondo indice: senza e con fascio orientato).
#[derive(Clone, Copy, Default)]
struct Limit {
    /// CCK a 20 e a 40 MHz, OFDM, MCS a 20, 40 e 80 MHz.
    kinds: [[i8; 2]; 6],
    /// Gruppi di 26, 52 e 106 toni (802.11ax).
    tones: [i8; 3],
}

pub struct Power {
    /// Per banda: 44 velocità nell'ordine dei registri.
    rates: [[i8; 44]; 2],
    offsets: [[i8; 5]; 2],
    /// Limiti del paese e, dove mancano, del mondo.
    limits: [[[Limit; 2]; CHANNELS]; 2],
    /// Antenne con cui la scheda può trasmettere.
    paths: usize,
}

/// Posto del canale nelle tabelle.
fn index(ch: u8) -> usize {
    (match ch {
        ..=14 => ch.max(1) - 1,
        ..=64 => 14 + (ch - 36) / 2,
        ..=144 => 14 + 15 + (ch - 100) / 2,
        _ => 14 + 38 + (ch - 149) / 2,
    } as usize).min(LAST)
}
const LAST: usize = CHANNELS - 1;

impl Power {
    pub(crate) fn read<'f>(each: impl Fn(&mut dyn FnMut(u32, &'f [u8], &'f [u8])), rfe: u8, country: [u8; 2], paths: usize) -> Self {
        let mut p = Power { rates: [[0; 44]; 2], offsets: [[0; 5]; 2], limits: [[[Limit::default(); 2]; CHANNELS]; 2], paths };
        // Regole del paese a 2.4 e a 5 GHz.
        let mut rules = [WORLD; 2];
        each(&mut |id, info, body| {
            if id == 20 {
                for e in body.chunks_exact((info[3] as usize).max(9)).filter(|e| e[..2] == country) {
                    rules = [e[2], e[3]];
                }
            }
        });
        // Un elemento per il modello di radio vale più di quello comune (0).
        for wanted in [0, rfe] {
            each(&mut |id, info, body| {
                let size = info[3] as usize;
                if info[2] == wanted && size > 0 {
                    for e in body.chunks_exact(size) {
                        p.entry(id, e, rules);
                    }
                }
            });
        }
        p
    }

    fn entry(&mut self, id: u32, e: &[u8], rules: [u8; 2]) {
        let mut limit = |band: u8, nt: u8, regd: u8, ch: u8, f: &mut dyn FnMut(&mut Limit)| {
            let ch = ch as usize + if band == 0 { 0 } else { 14 };
            for (i, r) in [rules[band as usize], WORLD].into_iter().enumerate() {
                if regd == r {
                    if let Some(l) = self.limits[i].get_mut(ch).and_then(|c| c.get_mut(nt as usize)) {
                        f(l);
                    }
                }
            }
        };
        match (id, e) {
            (9, &[band, nss, rs, shift, len, ref data @ ..]) if band < 2 && len <= 4 => {
                let base = match (rs, nss) {
                    (0, 0) => 0,
                    (1, 0) => 4,
                    (2, 0) => 12,
                    (3, 0) => 24,
                    (2, 1) => 28,
                    (3, 1) => 40,
                    (4, 0) => 0,
                    _ => return,
                };
                let row = if rs == 4 { &mut self.offsets[band as usize][..] } else { &mut self.rates[band as usize][..] };
                for (i, v) in data.iter().take(len as usize).enumerate() {
                    if let Some(x) = row.get_mut(base + shift as usize + i) {
                        *x = *v as i8;
                    }
                }
            }
            (10 | 11, &[bw, nt, rs, bf @ ..=1, regd, ch, v]) => {
                let kind = match (bw, rs) {
                    (0, 0) => 0,
                    (1, 0) => 1,
                    (0, 1) => 2,
                    (0..=2, 2) => 3 + bw as usize,
                    _ => return,
                };
                limit(id as u8 - 10, nt, regd, ch, &mut |l| l.kinds[kind][bf as usize] = v as i8);
            }
            (13 | 14, &[ru @ ..=2, nt, regd, ch, v]) => {
                limit(id as u8 - 13, nt, regd, ch, &mut |l| l.tones[ru as usize] = v as i8);
            }
            _ => {}
        }
    }

    /// Limite del paese, o quello del mondo se il paese non ne dà.
    fn limit(&self, ch: u8, nt: usize, f: impl Fn(&Limit) -> i8) -> i8 {
        let at = |i: usize| f(&self.limits[i][index(ch)][nt]);
        // Il file conta in quarti di dBm, i registri in mezzi.
        (if at(0) != 0 { at(0) } else { at(1) }) >> 1
    }

    /// Il file dà un limite per il canale largo `at`? Senza, lì non si trasmette così largo.
    pub fn allows(&self, at: Chan) -> bool {
        (0..self.paths).all(|nt| self.limit(at.center, nt, |l| l.kinds[3 + at.bw() as usize][0]) != 0)
    }

    /// Potenze del canale nei registri del controllore.
    pub fn apply<H: Hw>(&self, io: &mut Io<H>, at: Chan) {
        let (ch, bw) = (at.center, at.bw());
        let band = at.five() as usize;
        let mut rates = self.rates[band];
        // Le velocità CCK esistono solo a 2.4 GHz.
        rates[..4].copy_from_slice(&self.rates[0][..4]);
        if self.paths < 2 {
            // Velocità a due flussi: non ci sono.
            rates[28..].fill(0);
        }
        words(io, 0xd2c0, &rates.map(|v| v >> 1));
        let o = self.offsets[band].iter().rev().fold(0, |a, v| a << 4 | (v >> 1) as u32 & 0xf);
        io.mask32(0xd204, 0xf_ffff, o);
        for nt in 0..self.paths {
            let mut page = [0i8; 0x28];
            for bf in 0..2 {
                let mut put = |i: usize, ch: u8, kind: usize| page[2 * i + bf] = self.limit(ch, nt, |l| l.kinds[kind][bf]);
                // CCK (solo fino a 40 MHz) e OFDM.
                if bw < 2 {
                    put(0, ch - 2 * bw as u8, 0);
                    put(1, ch, 1);
                }
                put(2, at.ch, 2);
                // MCS: i pezzi da 20, poi quelli da 40, poi quello da 80.
                for i in 0..1u8 << bw {
                    put(3 + i as usize, piece(at, i), 3);
                }
                match bw {
                    1 => put(11, ch, 4),
                    2 => {
                        put(11, ch - 4, 4);
                        put(12, ch + 4, 4);
                        put(15, ch, 5);
                    }
                    _ => {}
                }
                // Un pezzo da 40 a cavallo del centro: il più stretto dei due limiti.
                if bw == 2 {
                    page[2 * 18 + bf] = page[2 * 11 + bf].min(page[2 * 12 + bf]);
                }
            }
            words(io, 0xd2ec + 0x28 * nt as u32, &page);
        }
        for nt in 0..self.paths {
            let mut page = [0i8; 0x18];
            for k in 0..3 {
                for i in 0..1u8 << bw {
                    page[8 * k + i as usize] = self.limit(piece(at, i), nt, |l| l.tones[k]);
                }
            }
            words(io, 0xd33c + 0x18 * nt as u32, &page);
        }
    }
}

/// Pezzo da 20 MHz numero `i` del canale largo, dal basso.
fn piece(at: Chan, i: u8) -> u8 {
    at.center + 4 * i - [0, 2, 6][at.bw() as usize]
}

fn words<H: Hw>(io: &mut Io<H>, at: u32, v: &[i8]) {
    for (i, w) in v.chunks_exact(4).enumerate() {
        io.w32(at + 4 * i as u32, u32::from_le_bytes([w[0] as u8, w[1] as u8, w[2] as u8, w[3] as u8]));
    }
}
