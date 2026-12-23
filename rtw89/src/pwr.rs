//! Potenze di trasmissione: quella voluta per ogni velocità e i limiti di legge per canale, dalle
//! tabelle del file del firmware. Si usano solo canali da 20 MHz, quindi solo quelle righe.
use crate::io::Io;
use haiku_nicdrv::Hw;

/// Canali a 2.4 e a 5 GHz di cui il file dà i limiti.
const CHANNELS: usize = 53;
/// Regole mondiali, le più strette: valgono dove il paese non dice niente.
const WORLD: u8 = 0;

/// Limiti di un canale con una o due antenne (secondo indice: senza e con fascio orientato).
#[derive(Clone, Copy, Default)]
struct Limit {
    /// CCK a 20 e a 40 MHz, OFDM, MCS a 20 MHz.
    kinds: [[i8; 2]; 4],
    /// Gruppi di 26, 52 e 106 toni (802.11ax).
    tones: [i8; 3],
}

pub struct Power {
    /// Per banda: 44 velocità nell'ordine dei registri.
    rates: [[i8; 44]; 2],
    offsets: [[i8; 5]; 2],
    /// Limiti del paese e, dove mancano, del mondo.
    limits: [[[Limit; 2]; CHANNELS]; 2],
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
    pub(crate) fn read<'f>(each: impl Fn(&mut dyn FnMut(u32, &'f [u8], &'f [u8])), rfe: u8, country: [u8; 2]) -> Self {
        let mut p = Power { rates: [[0; 44]; 2], offsets: [[0; 5]; 2], limits: [[[Limit::default(); 2]; CHANNELS]; 2] };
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
                    (0, 2) => 3,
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

    /// Potenze del canale `ch` nei registri del controllore.
    pub fn apply<H: Hw>(&self, io: &mut Io<H>, ch: u8) {
        let band = (ch > 14) as usize;
        let mut rates = self.rates[band];
        // Le velocità CCK esistono solo a 2.4 GHz.
        rates[..4].copy_from_slice(&self.rates[0][..4]);
        words(io, 0xd2c0, &rates.map(|v| v >> 1));
        let o = self.offsets[band].iter().rev().fold(0, |a, v| a << 4 | (v >> 1) as u32 & 0xf);
        io.mask32(0xd204, 0xf_ffff, o);
        for nt in 0..2 {
            let mut page = [0i8; 0x28];
            for k in 0..8 {
                page[k] = self.limit(ch, nt, |l| l.kinds[k / 2][k % 2]);
            }
            words(io, 0xd2ec + 0x28 * nt as u32, &page);
        }
        for nt in 0..2 {
            let mut page = [0i8; 0x18];
            for k in 0..3 {
                page[8 * k] = self.limit(ch, nt, |l| l.tones[k]);
            }
            words(io, 0xd33c + 0x18 * nt as u32, &page);
        }
    }
}

fn words<H: Hw>(io: &mut Io<H>, at: u32, v: &[i8]) {
    for (i, w) in v.chunks_exact(4).enumerate() {
        io.w32(at + 4 * i as u32, u32::from_le_bytes([w[0] as u8, w[1] as u8, w[2] as u8, w[3] as u8]));
    }
}
