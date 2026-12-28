//! Dolby Digital (AC-3) e Dolby Digital Plus (E-AC-3), dallo standard pubblico ATSC A/52: da mono a 7.1, da 16 a
//! 48 kHz. Di un film Atmos suona la base a 5.1 o 7.1, senza gli oggetti. Mancano l'accoppiamento migliorato (non
//! lo scrive nessuno, e si sente silenzio) e il ritocco prima degli attacchi (si salta).
//!
//! Il decoder segue `filmcraft-ac3` 0.9 (MIT o Apache-2.0); la trasformata ibrida coi suoi libri e i canali in più
//! del 7.1 seguono `oxideav-ac3` 0.0.13 (MIT, © 2026 Karpelès Lab Inc., licenza in `LICENSE-oxideav`).
mod plus;
mod tab;

use super::mp3::Bits;
use super::vorbis::Mdct;
use crate::{Error, Result};
use alloc::{boxed::Box, vec, vec::Vec};
use plus::Plus;

/// Righe di un blocco, e campioni che ne escono.
const LEN: usize = 256;
/// Posti dei bassi e del canale comune (l'accoppiamento) fra i gruppi di esponenti; i primi cinque sono i canali.
const LFE: usize = 5;
const CPL: usize = 6;

/// I canali nell'ordine del flusso, per disposizione: sinistra, centro, destra, dietro (`s`, `t`). `m`: uno solo dietro.
const CODED: [&[u8]; 8] = [b"LR", b"C", b"LR", b"LCR", b"LRm", b"LCRm", b"LRst", b"LCRst"];
/// Le disposizioni che escono, nell'ordine di WAV: bassi `w`, dietro `b` e `d` (nel 7.1 `s` e `t` sono ai lati).
const OUT: [&[u8]; 7] = [b"C", b"LR", b"LRC", b"LRst", b"LRCst", b"LRCwst", b"LRCwbdst"];

/// Ciò che dice l'inizio di un pezzo del flusso.
#[derive(Clone, Copy)]
struct Head {
    rate: u32,
    bytes: usize,
    /// Blocchi da 256 campioni.
    blocks: usize,
    layout: usize,
    lfe: bool,
    /// Tabella dell'udito da usare.
    ear: usize,
    /// E-AC-3, e il suo tipo: 0 programma, 1 canali in più del programma prima, 2 convertito da AC-3.
    plus: bool,
    kind: u32,
    id: u32,
    /// I posti dei canali in più.
    map: Option<u32>,
}

impl Head {
    /// Legge l'intestazione e lascia il lettore dopo: ai blocchi (AC-3) o a ciò che li precede (E-AC-3).
    fn read(b: &[u8]) -> Result<(Head, Bits<'_>)> {
        if b.len() < 8 || b[..2] != [0x0B, 0x77] {
            return Err(Error::Format);
        }
        let version = b[5] >> 3;
        if version > 10 {
            return plus::head(b, version);
        }
        const KBPS: [u32; 19] = [32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 448, 512, 576, 640];
        let (ear, size) = ((b[4] >> 6) as usize, (b[4] & 63) as usize);
        let kbps = *KBPS.get(size / 2).filter(|_| ear < 3).ok_or(Error::Corrupt)?;
        let words = [kbps * 2, kbps * 320 / 147 + (size & 1) as u32, kbps * 3][ear];
        let mut r = Bits { b: b.get(..2 * words as usize).ok_or(Error::Corrupt)?, pos: 48 };
        let layout = r.get(3) as usize;
        // Quanto abbassare centro e dietro verso due canali: lo decide chi suona.
        r.pos += [0, 0, 2, 2, 2, 4, 2, 4][layout];
        let lfe = r.on();
        for _ in 0..1 + (layout == 0) as usize {
            r.pos += 5; // livello del parlato
            for n in [8, 8, 7] {
                r.pos += r.on() as usize * n;
            }
        }
        r.pos += 2;
        for _ in 0..2 {
            r.pos += r.on() as usize * 14;
        }
        if r.on() {
            r.pos += (r.get(6) as usize + 1) * 8;
        }
        // Le versioni 9 e 10 vanno a metà e a un quarto della frequenza.
        let rate = [48_000, 44_100, 32_000][ear] >> version.saturating_sub(8);
        Ok((Head { rate, bytes: 2 * words as usize, blocks: 6, layout, lfe, ear, plus: false, kind: 0, id: 0, map: None }, r))
    }

    /// Fa parte del primo programma: gli altri (una seconda lingua, il commento) non si sentono.
    fn first(&self) -> bool {
        self.id == 0 || self.kind == 1
    }

    /// Il posto di ogni canale, nell'ordine del flusso. Vuoto: posti che non abbiamo (altezze, laterali larghi).
    fn spots(&self) -> Vec<u8> {
        let own = || CODED[self.layout].iter().copied().chain(self.lfe.then_some(b'w')).collect();
        let Some(map) = self.map else { return own() };
        const PLACES: [&[u8]; 16] = [b"L", b"C", b"R", b"s", b"t", b"??", b"bd", b"m", b"?", b"??", b"??", b"??", b"?", b"??", b"?", b"w"];
        let v: Vec<u8> = (0..16).filter(|i| map << i & 0x8000 != 0).flat_map(|i| PLACES[i]).copied().collect();
        if v.contains(&b'?') || v.len() != CODED[self.layout].len() + self.lfe as usize { Vec::new() } else { v }
    }
}

impl Bits<'_> {
    fn on(&mut self) -> bool {
        self.get(1) != 0
    }
    fn n(&mut self, bits: u32) -> usize {
        self.get(bits) as usize
    }
}

/// I pezzi interi di un pacchetto, uno dopo l'altro.
fn parts(mut b: &[u8]) -> impl Iterator<Item = (Head, Bits<'_>)> {
    core::iter::from_fn(move || {
        let (h, r) = Head::read(b).ok()?;
        b = &b[h.bytes..];
        Some((h, r))
    })
}

/// Lungo quanti byte è ciò che va suonato insieme all'inizio di `b` (un programma coi suoi canali in più), quanti
/// campioni dà, a che frequenza e con quanti canali. Serve a chi divide un file `.ac3` in pacchetti.
pub(crate) fn unit(b: &[u8]) -> Option<(usize, usize, u32, u16)> {
    let mut it = parts(b);
    let (h, _) = it.next()?;
    let mut n = h.bytes;
    n += it.take_while(|(h, _)| h.kind == 1 || h.id != 0).map(|(h, _)| h.bytes).sum::<usize>();
    Some((n, h.blocks * LEN, h.rate, layout(&b[..n])?.len() as u16))
}

/// La disposizione d'uscita più piccola che tiene tutti i canali di un pacchetto.
fn layout(b: &[u8]) -> Option<&'static [u8]> {
    let mut all: Vec<u8> = parts(b).filter(|(h, _)| h.first()).flat_map(|(h, _)| h.spots()).collect();
    if all.contains(&b'm') {
        // Uno solo dietro: va nelle due casse dietro.
        all.retain(|c| *c != b'm');
        all.extend(if all.contains(&b's') { *b"bd" } else { *b"st" });
    }
    OUT.into_iter().find(|o| !all.is_empty() && all.iter().all(|c| o.contains(c)))
}

/// Un gruppo di esponenti con le sue righe: un canale, i bassi o la parte comune.
#[derive(Clone)]
struct Set {
    from: usize,
    to: usize,
    exp: [u8; LEN],
    bits: [u8; LEN],
    /// Quanto sale (in 1/16 di gradino) e quanto pesa chi sta vicino.
    fine: i32,
    gain: usize,
    /// Ritocchi alla soglia: (bande da saltare, quante, di quanto). Si usano se `tuned`.
    delta: Vec<(u8, u8, u8)>,
    tuned: bool,
    /// Esponenti nuovi in questo blocco: ogni quante righe (0: quelli di prima).
    step: usize,
    /// Trasformata ibrida: le righe di tutti e sei i blocchi, dal primo in cui arrivano.
    hybrid: bool,
    six: Option<Box<[[f32; LEN]; 6]>>,
}

/// Ciò che passa da un blocco al dopo.
struct Frame {
    sets: [Set; 7],
    short: [bool; 5],
    noisy: [bool; 5],
    volume: [f32; 2],
    /// Accoppiamento: sopra una certa riga i canali dividono le stesse righe, ognuno con la sua forza.
    cpl: bool,
    joined: [bool; 5],
    phase: bool,
    first: usize,
    last: usize,
    band: [usize; 18],
    bands: usize,
    force: [[f32; 18]; 5],
    flip: [bool; 18],
    mix: [bool; 4],
    curve: Curve,
    coarse: i32,
    leak: (i32, i32),
}

/// Come si calcola la soglia sotto cui non si sente.
#[derive(Clone, Copy)]
struct Curve {
    ear: usize,
    slow: i32,
    fast: i32,
    soft: i32,
    knee: i32,
    floor: i32,
}

impl Curve {
    fn new(ear: usize, [slow, fast, soft, knee, floor]: [usize; 5]) -> Curve {
        Curve {
            ear,
            slow: 0x0F + 2 * slow as i32,
            fast: 0x3F + 0x14 * fast as i32,
            soft: [0x540, 0x4D8, 0x478, 0x410][soft],
            knee: [0, 0x700, 0x900, 0xB00][knee],
            floor: [0x2F0, 0x2B0, 0x270, 0x230, 0x1F0, 0x170, 0x0F0, -0x800][floor],
        }
    }
}

impl Frame {
    fn new(ear: usize) -> Frame {
        let set = Set { from: 0, to: 0, exp: [0; LEN], bits: [0; LEN], fine: 0, gain: 0, delta: Vec::new(), tuned: false, step: 0, hybrid: false, six: None };
        Frame {
            sets: core::array::from_fn(|_| set.clone()),
            short: [false; 5],
            noisy: [false; 5],
            volume: [1.0; 2],
            cpl: false,
            joined: [false; 5],
            phase: false,
            first: 0,
            last: 0,
            band: [0; 18],
            bands: 0,
            force: [[0.0; 18]; 5],
            flip: [false; 18],
            mix: [false; 4],
            curve: Curve::new(ear, [0; 5]),
            coarse: 0,
            leak: (0, 0),
        }
    }

    /// Le bande dell'accoppiamento che hanno il valore `b`.
    fn spread<T: Copy>(band: &[usize; 18], n: usize, to: &mut [T; 18], b: usize, v: T) {
        (0..n).filter(|s| band[*s] == b).for_each(|s| to[s] = v);
    }
}

/// 2^e.
fn p2(e: i32) -> f32 {
    f32::from_bits(((e + 127).clamp(1, 254) as u32) << 23)
}

/// Gruppi di esponenti: ognuno è la differenza da quello prima, tre in sette bit, e vale per `step` righe.
fn exponents(r: &mut Bits, mut at: usize, to: usize, mut last: i32, step: usize, exp: &mut [u8; LEN]) -> Result<()> {
    while at < to {
        let g = r.get(7) as i32;
        for d in [g / 25, g / 5 % 5, g % 5] {
            last += d - 2;
            if g > 124 || !(0..=24).contains(&last) {
                return Err(Error::Corrupt);
            }
            let end = (at + step).min(LEN);
            exp[at.min(end)..end].fill(last as u8);
            at += step;
        }
    }
    Ok(())
}

/// Quanti bit ha ogni riga: li decide la soglia dell'udito, calcolata uguale da chi scrive e da chi legge (A/52, 7.2).
fn allocate(s: &mut Set, c: &Curve, coarse: i32, leak: Option<(i32, i32)>, table: &[u8; 64]) {
    use tab::{BANDS, HEARING, LOG_ADD};
    let (from, to) = (s.from, s.to);
    if from >= to {
        return;
    }
    let level = |bin: usize| 3072 - ((s.exp[bin] as i32) << 7);
    let band_of = |bin: usize| BANDS.partition_point(|b| *b as usize <= bin) - 1;
    let (b0, b1) = (band_of(from), band_of(to - 1) + 1);
    let mut power = [0i32; 51];
    for b in b0..b1 {
        let bins = (BANDS[b] as usize).max(from)..(BANDS[b + 1] as usize).min(to);
        power[b] = bins.map(level).reduce(|a, b| a.max(b) + *LOG_ADD.get(((a - b).abs() >> 1) as usize).unwrap_or(&0) as i32).unwrap_or(0);
    }
    let near = 0x80 * (s.gain as i32 + 1);
    let (mut fast, mut slow) = leak.unwrap_or((0, 0));
    let mut low = 0;
    // Finché i livelli scendono, dal basso, chi sta sotto non copre chi sta sopra.
    let mut falling = b0 == 0;
    for b in b0..b1 {
        let p = power[b];
        if b0 == 0 && b < 22 {
            // L'ultima banda dei bassi non ha niente sopra.
            if b1 != 7 || b != 6 {
                let next = power[b + 1];
                low = match b {
                    20.. => (low - 128).max(0),
                    _ if p + 256 == next => if b < 7 { 384 } else { 320 },
                    _ if p > next => (low - 64).max(0),
                    _ => low,
                };
            }
        } else {
            low = 0;
        }
        let excited = if falling {
            (fast, slow) = (p - near, p - c.soft);
            falling = b < 2 || b < 6 && p > power[b + 1];
            fast - low
        } else {
            (fast, slow) = ((fast - c.fast).max(p - near), (slow - c.slow).max(p - c.soft));
            (fast - low).max(slow)
        };
        let mut mask = (excited + ((c.knee - p).max(0) >> 2)).max(HEARING[c.ear][b] as i32);
        let mut at = 0;
        for &(skip, n, d) in s.delta.iter().filter(|_| s.tuned) {
            at += skip as usize;
            if (at..at + n as usize).contains(&b) {
                mask += (d as i32 - if d >= 4 { 3 } else { 4 }) << 7;
            }
            at += n as usize;
        }
        let offset = (((coarse - 15) << 4) + s.fine) << 2;
        let floor = ((mask - offset - c.floor).max(0) & 0x1FE0) + c.floor;
        for bin in (BANDS[b] as usize).max(from)..(BANDS[b + 1] as usize).min(to) {
            s.bits[bin] = table[((3072 - ((s.exp[bin] as i32) << 7) - floor) >> 5).clamp(0, 63) as usize];
        }
    }
}

/// Valori che viaggiano a due o tre per codice, e quanti ne restano: vale per tutti i canali di un blocco.
#[derive(Default)]
struct Shared([([f32; 3], usize); 3]);

impl Shared {
    /// La riga successiva, con il quantizzatore `q` (da 1).
    fn next(&mut self, r: &mut Bits, q: u8) -> f32 {
        let even = |levels: i32, code: i32| (2 * code + 1 - levels) as f32 / levels as f32;
        let (k, bits, levels, n) = match q {
            1 => (0, 5, 3, 3),
            2 => (1, 7, 5, 3),
            4 => (2, 7, 11, 2),
            3 => return even(7, r.get(3) as i32),
            5 => return even(15, r.get(4) as i32),
            _ => return signed(r, [5, 6, 7, 8, 9, 10, 11, 12, 14, 16][q.clamp(6, 15) as usize - 6]),
        };
        let (v, left) = &mut self.0[k];
        if *left == 0 {
            let g = r.get(bits) as i32;
            *v = [g % levels, g / levels % levels, g / levels / levels].map(|c| even(levels, c));
            *left = n;
        }
        *left -= 1;
        v[*left]
    }
}

/// Un numero col segno di `n` bit, tra -1 e 1; 0 se un file rovinato ne dichiara nessuno.
fn signed(r: &mut Bits, n: u32) -> f32 {
    (r.get(n).checked_shl(32 - n).unwrap_or(0) as i32) as f32 / 2_147_483_648.0
}

/// La coda e lo stato di un flusso di canali.
struct Voice {
    /// Il pezzo prima, coi suoi canali: uno corto di E-AC-3 può riusarne gli esponenti.
    last: Option<(usize, bool, usize, Box<Frame>)>,
    tail: [[f32; LEN]; 6],
}

pub struct Ac3Decoder {
    pub rate: u32,
    out: &'static [u8],
    noise: u32,
    /// Il programma, poi i suoi canali in più.
    voices: Vec<Voice>,
    mdct: [Mdct; 2],
    win: Vec<f32>,
}

impl Ac3Decoder {
    /// `first` è il primo pacchetto: dice frequenza e canali.
    pub fn new(first: &[u8]) -> Result<Ac3Decoder> {
        let (h, _) = Head::read(first)?;
        let out = layout(first).ok_or(Error::Unsupported)?;
        Ok(Ac3Decoder { rate: h.rate, out, noise: 1, voices: Vec::new(), mdct: [Mdct::new(2 * LEN), Mdct::new(LEN)], win: super::aac::kbd(LEN, 5.0) })
    }

    /// Fra -0,7 e 0,7: riempie le righe che non hanno bit, se no il suono avrebbe dei buchi.
    fn noise(&mut self) -> f32 {
        self.noise = self.noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.noise as i32 as f32 * (0.707 / 2_147_483_648.0)
    }

    fn part(&mut self, h: &Head, r: &mut Bits, k: usize) -> Result<Vec<Vec<f32>>> {
        // Lo stesso pezzo dà sempre lo stesso suono, anche dopo un salto.
        self.noise = r.b[r.b.len() - 4..].iter().fold(0x1234_5678, |n: u32, b| n.wrapping_mul(0x9E37_79B1) ^ *b as u32);
        while self.voices.len() <= k {
            self.voices.push(Voice { last: None, tail: [[0.0; LEN]; 6] });
        }
        let nf = CODED[h.layout].len();
        let mut plus = if h.plus { Some(Plus::read(r, h)?) } else { None };
        let mut f = match self.voices[k].last.take() {
            Some((a, l, e, f)) if h.plus && (a, l, e) == (h.layout, h.lfe, h.ear) => f,
            _ => Box::new(Frame::new(h.ear)),
        };
        for (i, s) in f.sets.iter_mut().enumerate() {
            (s.tuned, s.six, s.hybrid) = (false, None, plus.as_ref().is_some_and(|p| p.hybrid[i]));
        }
        let mut pcm = vec![Vec::with_capacity(LEN * h.blocks); nf + h.lfe as usize];
        for blk in 0..h.blocks {
            let mut x = [[0f32; LEN]; 6];
            self.block(r, h, &mut f, blk, &mut plus, &mut x)?;
            if r.pos > r.b.len() * 8 {
                return Err(Error::Corrupt);
            }
            for (c, out) in pcm.iter_mut().enumerate() {
                let c = if c < nf { c } else { LFE };
                self.sound(k, c, &x[c], c < nf && f.short[c], out);
            }
        }
        self.voices[k].last = Some((h.layout, h.lfe, h.ear, f));
        Ok(pcm)
    }

    /// Dalle righe ai campioni.
    fn sound(&mut self, k: usize, c: usize, x: &[f32; LEN], short: bool, out: &mut Vec<f32>) {
        let mut y = [0f32; 2 * LEN];
        if short {
            // Due trasformate corte con le righe alternate; le loro onde cominciano un quarto prima e un quarto dopo.
            const Q: usize = LEN / 4;
            for (h, y) in y.chunks_exact_mut(LEN).enumerate() {
                let half: [f32; LEN / 2] = core::array::from_fn(|i| x[2 * i + h]);
                let mut z = [0f32; LEN];
                self.mdct[1].inverse(&half, &mut z);
                for (i, y) in y.iter_mut().enumerate() {
                    *y = match h {
                        0 if i < Q => -z[3 * Q - 1 - i],
                        0 => z[i - Q],
                        _ if i < 3 * Q => z[i + Q],
                        _ => -z[i - 3 * Q],
                    };
                }
            }
        } else {
            self.mdct[0].inverse(x, &mut y);
        }
        let tail = &mut self.voices[k].tail[c];
        let (w, n) = (&self.win, LEN);
        out.extend((0..n).map(|i| tail[i] - 2.0 * y[i] * w[i]));
        (0..n).for_each(|i| tail[i] = -2.0 * y[n + i] * w[n - 1 - i]);
    }

    /// Un blocco: 256 righe per canale, i bassi all'ultimo posto.
    fn block(&mut self, r: &mut Bits, h: &Head, f: &mut Frame, blk: usize, plus: &mut Option<Plus>, x: &mut [[f32; LEN]; 6]) -> Result<()> {
        let nf = CODED[h.layout].len();
        let stereo = h.layout == 2;
        f.short = [false; 5];
        if plus.as_ref().is_none_or(|p| p.short) {
            f.short[..nf].fill_with(|| r.on());
        }
        f.noisy = [true; 5];
        if plus.as_ref().is_none_or(|p| p.noisy) {
            f.noisy[..nf].fill_with(|| r.on());
        }
        for v in &mut f.volume[..1 + (h.layout == 0) as usize] {
            if r.on() {
                let g = r.get(8);
                *v = p2((g << 24) as i32 >> 29) * (32 + (g & 31)) as f32 / 32.0;
            } else if blk == 0 {
                *v = 1.0;
            }
        }
        if let Some(p) = plus {
            p.high.read(r, blk, nf)?;
        }
        self.coupling(r, h, f, blk, plus)?;
        // Somma e differenza al posto di sinistra e destra.
        if stereo && (plus.is_some() && blk == 0 || r.on()) {
            let n = match (f.cpl, f.first, plus.as_ref().filter(|p| p.high.on)) {
                (true, 0, _) => 2,
                (true, 1 | 2, _) => 3,
                (false, _, Some(p)) if p.high.start < 4 => 3,
                _ => 4,
            };
            f.mix = [false; 4];
            f.mix[..n].fill_with(|| r.on());
        }
        self.exponents(r, h, f, blk, plus)?;
        self.levels(r, h, f, blk, plus)?;
        // Righe, poi la parte comune divisa fra i canali.
        let mut shared = Shared::default();
        let mut common: Option<[f32; LEN]> = None;
        for c in 0..nf {
            self.lines(r, &mut f.sets[c], blk, &mut shared, f.noisy[c], &mut x[c])?;
            if f.cpl && f.joined[c] && common.is_none() {
                // Dove non ci sono bit ogni canale avrà un rumore suo.
                let mut y = [f32::NAN; LEN];
                self.lines(r, &mut f.sets[CPL], blk, &mut shared, false, &mut y)?;
                common = Some(y);
            }
        }
        if h.lfe {
            self.lines(r, &mut f.sets[LFE], blk, &mut shared, false, &mut x[LFE])?;
        }
        if let Some(y) = common {
            for c in (0..nf).filter(|c| f.joined[*c]) {
                let s = &f.sets[CPL];
                for i in s.from..s.to {
                    let b = (i - 37) / 12 - f.first;
                    let sign = if stereo && c == 1 && f.phase && f.flip[b] { -8.0 } else { 8.0 };
                    let v = match (y[i].is_nan(), f.noisy[c]) {
                        (false, _) => y[i],
                        (_, true) => self.noise() * p2(-(s.exp[i] as i32)),
                        _ => 0.0,
                    };
                    x[c][i] = v * f.force[c][b] * sign;
                }
            }
        }
        if stereo {
            let end = if f.cpl { f.sets[CPL].from } else { f.sets[0].to.min(f.sets[1].to) };
            let [l, r, ..] = x;
            for (b, _) in [13, 25, 37, 61, 253].windows(2).zip(f.mix).filter(|b| b.1) {
                for i in b[0]..b[1].min(end) {
                    (l[i], r[i]) = (l[i] + r[i], l[i] - r[i]);
                }
            }
        }
        if let Some(p) = plus.as_ref().filter(|p| p.high.on) {
            for c in (0..nf).filter(|c| p.high.on_ch[*c]) {
                p.high.rebuild(c, p.notch[c], &mut x[c], || self.noise() * (1.732 / 0.707));
            }
        }
        for (c, x) in x.iter_mut().enumerate() {
            let g = f.volume[(h.layout == 0 && c == 1) as usize];
            if g != 1.0 {
                x.iter_mut().for_each(|v| *v *= g);
            }
        }
        Ok(())
    }

    /// Quali canali dividono la parte alta, e quanto forte la suona ognuno.
    fn coupling(&mut self, r: &mut Bits, h: &Head, f: &mut Frame, blk: usize, plus: &mut Option<Plus>) -> Result<()> {
        let nf = CODED[h.layout].len();
        let stereo = h.layout == 2;
        let change = match plus {
            Some(p) => p.cpl[blk],
            None => r.on().then(|| r.on()),
        };
        match change {
            Some(true) => {
                f.cpl = true;
                if plus.is_some() && r.on() {
                    return Err(Error::Unsupported);
                }
                f.joined = [stereo && plus.is_some(); 5];
                if !f.joined[0] {
                    f.joined[..nf].fill_with(|| r.on());
                }
                f.phase = stereo && r.on();
                f.first = r.n(4);
                f.last = match plus.as_ref().filter(|p| p.high.on) {
                    // Finisce dove comincia la parte ricostruita.
                    Some(p) => p.high.start - 1,
                    None => r.n(4) + 3,
                };
                if f.last <= f.first {
                    return Err(Error::Corrupt);
                }
                let mut one = [false; 18];
                match plus {
                    Some(p) => {
                        if r.on() {
                            p.bands[f.first + 1..f.last].fill_with(|| r.on());
                        }
                        one = p.bands;
                    }
                    None => one[f.first + 1..f.last].fill_with(|| r.on()),
                }
                let mut b = 0;
                for s in 0..f.last - f.first {
                    b += (s > 0 && !one[f.first + s]) as usize;
                    f.band[s] = b;
                }
                f.bands = b + 1;
                (f.sets[CPL].from, f.sets[CPL].to) = (37 + 12 * f.first, 37 + 12 * f.last);
            }
            Some(false) => {
                (f.cpl, f.joined, f.phase) = (false, [false; 5], false);
                if let Some(p) = plus {
                    (p.fresh, p.fresh_leak) = ([true; 5], true);
                }
            }
            None if blk == 0 && plus.is_none() => return Err(Error::Corrupt),
            None => {}
        }
        if !f.cpl {
            return Ok(());
        }
        let n = f.last - f.first;
        let mut any = false;
        for c in 0..nf {
            // In E-AC-3 la prima volta le forze arrivano senza chiedere.
            let fresh = plus.as_mut().is_some_and(|p| core::mem::replace(&mut p.fresh[c], !f.joined[c]));
            if f.joined[c] && (fresh || r.on()) {
                any = true;
                let main = 3 * r.get(2) as i32;
                for b in 0..f.bands {
                    let (e, m) = (r.get(4) as i32, r.get(4) as f32);
                    let v = if e == 15 { m / 16.0 } else { (m + 16.0) / 32.0 };
                    Frame::spread(&f.band, n, &mut f.force[c], b, v * p2(-e - main));
                }
            }
        }
        if f.phase && any {
            for b in 0..f.bands {
                Frame::spread(&f.band, n, &mut f.flip, b, r.on());
            }
        }
        Ok(())
    }

    fn exponents(&mut self, r: &mut Bits, h: &Head, f: &mut Frame, blk: usize, plus: &Option<Plus>) -> Result<()> {
        let nf = CODED[h.layout].len();
        // Un codice da 0 a 3: quelli di prima, o nuovi per ogni riga, ogni due, ogni quattro.
        let sets = f.cpl.then_some(CPL).into_iter().chain(0..nf).chain(h.lfe.then_some(LFE));
        for s in sets.clone() {
            let code = match plus {
                Some(p) => p.plan[blk][s] as u32,
                None => r.get(if s == LFE { 1 } else { 2 }),
            };
            f.sets[s].step = (1 << code) / 2;
        }
        let high = plus.as_ref().map(|p| &p.high);
        for c in (0..nf).filter(|c| f.sets[*c].step != 0).collect::<Vec<_>>() {
            f.sets[c].to = if f.cpl && f.joined[c] {
                f.sets[CPL].from
            } else if let Some(p) = high.filter(|p| p.on_ch[c]) {
                p.from()
            } else {
                let w = r.n(6);
                if w > 60 {
                    return Err(Error::Corrupt);
                }
                (w + 12) * 3 + 37
            };
        }
        f.sets[LFE].to = 7;
        for k in sets {
            let s = &mut f.sets[k];
            if s.step == 0 {
                continue;
            }
            let first = r.get(4) as i32;
            if k == CPL {
                exponents(r, s.from, s.to, 2 * first, s.step, &mut s.exp)?;
                continue;
            }
            s.exp[0] = first as u8;
            exponents(r, 1, s.to, first, s.step, &mut s.exp)?;
            r.pos += if k == LFE { 0 } else { 2 };
        }
        Ok(())
    }

    /// Quanti bit ha ogni riga.
    fn levels(&mut self, r: &mut Bits, h: &Head, f: &mut Frame, blk: usize, plus: &mut Option<Plus>) -> Result<()> {
        let nf = CODED[h.layout].len();
        let all: Vec<usize> = f.cpl.then_some(CPL).into_iter().chain(0..nf).chain(h.lfe.then_some(LFE)).collect();
        if plus.as_ref().is_some_and(|p| !p.curve) {
            f.curve = Curve::new(h.ear, [2, 1, 1, 2, 7]);
        } else if r.on() {
            f.curve = Curve::new(h.ear, [2, 2, 2, 2, 3].map(|n| r.n(n)));
        } else if blk == 0 && plus.is_none() {
            return Err(Error::Corrupt);
        }
        match plus {
            None => {
                if r.on() {
                    f.coarse = r.get(6) as i32;
                    for &s in &all {
                        (f.sets[s].fine, f.sets[s].gain) = (r.get(4) as i32, r.n(3));
                    }
                } else if blk == 0 {
                    return Err(Error::Corrupt);
                }
            }
            Some(p) => {
                if let Some((coarse, fine)) = p.level {
                    f.coarse = coarse;
                    all.iter().for_each(|s| f.sets[*s].fine = fine);
                } else if blk == 0 || r.on() {
                    f.coarse = r.get(6) as i32;
                    let mut fine = 0;
                    for (i, &s) in all.iter().enumerate() {
                        if i == 0 || p.each {
                            fine = r.get(4) as i32;
                        }
                        f.sets[s].fine = fine;
                    }
                }
                let own = p.gains && r.on();
                for &s in &all {
                    f.sets[s].gain = if own { r.n(3) } else { 4 };
                }
                if h.kind == 0 && r.on() {
                    r.pos += 10;
                }
            }
        }
        if f.cpl && (plus.as_mut().is_some_and(|p| core::mem::take(&mut p.fresh_leak)) || r.on()) {
            f.leak = ((r.get(3) as i32) << 8, (r.get(3) as i32) << 8);
        }
        if plus.as_ref().is_none_or(|p| p.tuned) && r.on() {
            let sets: Vec<(usize, u32)> = all.iter().filter(|s| **s != LFE).map(|s| (*s, r.get(2))).collect();
            for (s, code) in sets {
                match code {
                    0 => {}
                    1 => {
                        let n = r.get(3) + 1;
                        f.sets[s].delta = (0..n).map(|_| (r.get(5) as u8, r.get(4) as u8, r.get(3) as u8)).collect();
                        f.sets[s].tuned = true;
                    }
                    2 => f.sets[s].tuned = false,
                    _ => return Err(Error::Corrupt),
                }
            }
        }
        if plus.as_ref().is_none_or(|p| p.skips) && r.on() {
            r.pos += 8 * r.n(9);
        }
        let silent = f.coarse == 0 && all.iter().all(|s| f.sets[*s].fine == 0);
        for s in all {
            let leak = (s == CPL).then_some((f.leak.0 + 768, f.leak.1 + 768));
            let set = &mut f.sets[s];
            set.bits = [0; LEN];
            if !silent && set.six.is_none() {
                allocate(set, &f.curve, f.coarse, leak, if set.hybrid { &tab::BITS_HYBRID } else { &tab::BITS });
            }
        }
        Ok(())
    }

    /// Le righe di un gruppo. Chi non ha bit resta com'è, o prende un po' di rumore.
    fn lines(&mut self, r: &mut Bits, s: &mut Set, blk: usize, shared: &mut Shared, noisy: bool, x: &mut [f32; LEN]) -> Result<()> {
        if s.hybrid {
            if s.six.is_none() {
                s.six = Some(plus::hybrid(r, s, || self.noise()));
            }
            let six = s.six.as_ref().ok_or(Error::Corrupt)?;
            x[s.from..s.to].copy_from_slice(&six[blk][s.from..s.to]);
            return Ok(());
        }
        for i in s.from..s.to {
            let v = match s.bits[i] {
                0 if noisy => self.noise(),
                0 => continue,
                q => shared.next(r, q),
            };
            x[i] = v * p2(-(s.exp[i] as i32));
        }
        Ok(())
    }
}

impl crate::codec::AudioDecoder for Ac3Decoder {
    fn rate(&self) -> u32 {
        self.rate
    }
    fn channels(&self) -> u16 {
        self.out.len() as u16
    }
    fn samples(&self, p: &[u8]) -> usize {
        parts(p).filter(|(h, _)| h.first() && h.kind != 1).map(|(h, _)| h.blocks * LEN).sum()
    }
    /// Un pacchetto, per la sovrapposizione.
    fn warm(&self) -> (usize, usize) {
        (6 * LEN, 0)
    }
    fn reset(&mut self) {
        self.voices.clear();
    }

    fn decode(&mut self, p: &[u8], out: &mut Vec<i32>) -> Result<()> {
        let mut now: Vec<(u8, Vec<f32>)> = Vec::new();
        let (mut any, mut extra) = (false, 0);
        for (h, mut r) in parts(p).filter(|(h, _)| h.first()) {
            let more = h.kind == 1;
            if more && now.is_empty() {
                continue;
            }
            if !more {
                self.write(&now, out);
                (now, extra) = (Vec::new(), 0);
            }
            extra += more as usize;
            let spots = h.spots();
            // Un pezzo rotto tace, ma il tempo passa; dei canali in più che non sappiamo dove mettere si fa a meno.
            let got = if h.rate == self.rate { self.part(&h, &mut r, extra) } else { Err(Error::Unsupported) };
            match got {
                Ok(pcm) => {
                    any = true;
                    for (c, v) in spots.into_iter().zip(pcm) {
                        // Un canale in più prende il posto di quello del programma, che lo conteneva già mescolato.
                        now.retain(|(n, _)| *n != c);
                        now.push((c, v));
                    }
                }
                Err(_) if more => {}
                Err(_) => {
                    self.voices.clear();
                    now.push((b'L', vec![0.0; h.blocks * LEN]));
                }
            }
        }
        self.write(&now, out);
        if any { Ok(()) } else { Err(Error::Corrupt) }
    }
}

impl Ac3Decoder {
    /// Intreccia i canali nell'ordine d'uscita. Chi non ha posto (il flusso è cambiato a metà) va in quelli vicini.
    fn write(&self, pcm: &[(u8, Vec<f32>)], out: &mut Vec<i32>) {
        let Some(n) = pcm.first().map(|p| p.1.len()) else { return };
        let ch = self.out.len();
        let mut y = vec![0f32; n * ch];
        for (c, v) in pcm {
            let own = |c: u8| self.out.contains(&c);
            let to: &[u8] = match c {
                _ if own(*c) => &[*c],
                b'w' => &[],
                b'm' if own(b'b') => b"bd",
                b'm' if own(b's') => b"st",
                b'b' if own(b's') => b"s",
                b'd' if own(b't') => b"t",
                b'b' | b's' if own(b'L') => b"L",
                b'd' | b't' if own(b'R') => b"R",
                b'C' | b'm' if own(b'L') => b"LR",
                _ => b"C",
            };
            let gain = if own(*c) { 1.0 } else { core::f32::consts::FRAC_1_SQRT_2 };
            for k in to.iter().filter_map(|t| self.out.iter().position(|o| o == t)) {
                y[k..].iter_mut().step_by(ch).zip(v).for_each(|(y, v)| *y += v * gain);
            }
        }
        out.extend(y.iter().map(|v| (v * 2_147_483_648.0) as i32)); // la conversione satura
    }
}

#[cfg(test)]
mod prove;
