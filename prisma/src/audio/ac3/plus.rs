//! Ciò che E-AC-3 aggiunge (A/52, allegato E): l'intestazione, le scelte valide per tutto il pezzo, la parte alta
//! ricostruita da quella bassa e la trasformata ibrida.
use super::{p2, signed, tab, Head, Set, CODED, CPL, LEN, LFE};
use crate::audio::mp3::Bits;
use crate::audio::math as m;
use crate::{Error, Result};
use alloc::{boxed::Box, vec::Vec};

/// Intestazione; il lettore resta all'inizio delle scelte del pezzo.
pub fn head(b: &[u8], version: u8) -> Result<(Head, Bits<'_>)> {
    let mut r = Bits { b, pos: 16 };
    let (kind, id, bytes) = (r.get(2), r.get(3), 2 * (r.n(11) + 1));
    r.b = b.get(..bytes).filter(|b| b.len() > 8 && version <= 16 && kind < 3).ok_or(Error::Corrupt)?;
    let code = r.n(2);
    let (rate, ear, blocks) = match code {
        3 => {
            let slow = r.n(2);
            (*[24_000, 22_050, 16_000].get(slow).ok_or(Error::Corrupt)?, slow, 6)
        }
        c => ([48_000, 44_100, 32_000][c], c, [1, 2, 3, 6][r.n(2)]),
    };
    let (layout, lfe) = (r.n(3), r.on());
    let mut h = Head { rate, bytes, blocks, layout, lfe, ear, plus: true, kind, id, map: None };
    r.pos += 5;
    let twin = layout == 0;
    for _ in 0..1 + twin as usize {
        r.pos += 5;
        r.pos += r.on() as usize * 8;
    }
    if kind == 1 && r.on() {
        h.map = Some(r.get(16));
    }
    // Come mescolare: si salta tutto, ma quanto è lungo dipende da ciò che c'è.
    if r.on() {
        r.pos += [0, 0, 0, 8, 8, 14, 8, 14][layout];
        r.pos += (lfe && r.on()) as usize * 5;
        if kind == 0 {
            for _ in 0..2 + twin as usize {
                r.pos += r.on() as usize * 6;
            }
            r.pos += match r.get(2) {
                0 => 0,
                1 => 5,
                2 => 12,
                _ => 8 * (r.n(5) + 2),
            };
            for _ in 0..[2, 1, 0, 0, 0, 0, 0, 0][layout] {
                r.pos += r.on() as usize * 14;
            }
            if r.on() {
                for _ in 0..blocks {
                    r.pos += (blocks == 1 || r.on()) as usize * 5;
                }
            }
        }
    }
    if r.on() {
        r.pos += 5 + [0, 0, 4, 0, 0, 0, 2, 2][layout];
        for _ in 0..1 + twin as usize {
            r.pos += r.on() as usize * 8;
        }
        r.pos += (code < 3) as usize;
    }
    r.pos += (kind == 0 && blocks != 6) as usize;
    r.pos += (kind == 2 && (blocks == 6 || r.on())) as usize * 6;
    if r.on() {
        r.pos += (r.n(6) + 1) * 8;
    }
    Ok((h, r))
}

/// Le scelte che valgono per tutto il pezzo.
pub struct Plus {
    pub short: bool,
    pub noisy: bool,
    pub curve: bool,
    pub gains: bool,
    pub tuned: bool,
    pub skips: bool,
    /// I livelli, se sono gli stessi per tutti i blocchi; se no, uno per gruppo o uno per tutti.
    pub level: Option<(i32, i32)>,
    pub each: bool,
    /// Accoppiamento acceso o spento in questo blocco (niente: come prima).
    pub cpl: [Option<bool>; 6],
    /// Come arrivano gli esponenti: blocco e gruppo.
    pub plan: [[u8; 7]; 6],
    pub hybrid: [bool; 7],
    /// Quanto smorzare le giunture della parte ricostruita.
    pub notch: [Option<usize>; 5],
    pub fresh: [bool; 5],
    pub fresh_leak: bool,
    /// Bande dell'accoppiamento unite a quella prima.
    pub bands: [bool; 18],
    pub high: High,
}

impl Plus {
    pub fn read(r: &mut Bits, h: &Head) -> Result<Plus> {
        let nf = CODED[h.layout].len();
        let six = h.blocks == 6;
        let (each_plan, hybrid) = if six { (r.on(), r.on()) } else { (true, false) };
        let level = r.get(2);
        let ahead = r.on();
        let [short, noisy, curve, gains, tuned, skips, notch] = core::array::from_fn(|_| r.on());
        let mut p = Plus {
            short,
            noisy,
            curve,
            gains,
            tuned,
            skips,
            level: None,
            each: level == 2,
            cpl: [None; 6],
            plan: [[0; 7]; 6],
            hybrid: [false; 7],
            notch: [None; 5],
            fresh: [true; 5],
            fresh_leak: true,
            bands: core::array::from_fn(|i| matches!(i, 8 | 10 | 11 | 13..)),
            high: High::new(),
        };
        if level == 3 {
            return Err(Error::Corrupt);
        }
        let mut joined = [false; 6];
        if h.layout > 1 {
            for i in 0..h.blocks {
                if i == 0 || r.on() {
                    p.cpl[i] = Some(r.on());
                }
                joined[i] = p.cpl[i].unwrap_or(i > 0 && joined[i - 1]);
            }
        }
        if each_plan {
            for i in 0..h.blocks {
                if joined[i] {
                    p.plan[i][CPL] = r.get(2) as u8;
                }
                p.plan[i][..nf].fill_with(|| r.get(2) as u8);
            }
        } else {
            for s in joined.contains(&true).then_some(CPL).into_iter().chain(0..nf) {
                let plan = tab::PLANS[r.n(5)];
                (0..6).for_each(|i| p.plan[i][s] = plan[i]);
            }
        }
        if h.lfe {
            (0..h.blocks).for_each(|i| p.plan[i][LFE] = r.get(1) as u8);
        }
        if h.kind == 0 && (six || r.on()) {
            r.pos += 5 * nf;
        }
        if hybrid {
            // Si può usare solo dove gli esponenti arrivano una volta sola.
            for s in [CPL].into_iter().chain(0..nf).chain(h.lfe.then_some(LFE)) {
                let once = (0..6).filter(|&i| p.plan[i][s] != 0 || s == CPL && p.cpl[i].is_some()).count() == 1;
                p.hybrid[s] = once && (s != CPL || joined == [true; 6]) && r.on();
            }
        }
        if level == 0 {
            p.level = Some((r.get(6) as i32, r.get(4) as i32));
        }
        if ahead {
            for _ in 0..nf {
                r.pos += r.on() as usize * 18;
            }
        }
        if notch {
            p.notch[..nf].fill_with(|| r.on().then(|| r.n(5)));
        }
        if h.blocks > 1 && r.on() {
            let words = h.bytes / 2;
            r.pos += (h.blocks - 1) * (4 + (usize::BITS - (words - 1).leading_zeros()) as usize);
        }
        Ok(p)
    }
}

/// La parte alta che non viaggia: si copia da sotto, con un po' di rumore, e se ne dà solo la forza banda per banda.
pub struct High {
    pub on: bool,
    pub on_ch: [bool; 5],
    /// Da dove si copia, dove comincia e dove finisce, in fasce da 12 righe dalla venticinquesima.
    copy: usize,
    pub start: usize,
    end: usize,
    joined: [bool; 17],
    sizes: Vec<usize>,
    fresh: [bool; 5],
    /// Per banda: quanto suono copiato e quanto rumore.
    parts: [[(f32, f32); 17]; 5],
}

impl High {
    fn new() -> High {
        let joined = core::array::from_fn(|i| i >= 8 && i % 2 == 0);
        High { on: false, on_ch: [false; 5], copy: 0, start: 0, end: 0, joined, sizes: Vec::new(), fresh: [true; 5], parts: [[(0.0, 0.0); 17]; 5] }
    }

    /// La prima riga ricostruita.
    pub fn from(&self) -> usize {
        25 + 12 * self.start
    }

    pub fn read(&mut self, r: &mut Bits, blk: usize, nf: usize) -> Result<()> {
        if blk == 0 || r.on() {
            self.on = r.on();
            self.on_ch = [self.on; 5];
            if !self.on {
                self.fresh = [true; 5];
                return Ok(());
            }
            if nf > 1 {
                self.on_ch[..nf].fill_with(|| r.on());
            }
            self.copy = r.n(2);
            let (a, b) = (r.n(3), r.n(3));
            self.start = if a < 6 { a + 2 } else { 2 * a - 3 };
            self.end = if b < 3 { b + 5 } else { 2 * b + 3 };
            if self.start >= self.end || self.copy >= self.start {
                return Err(Error::Corrupt);
            }
            if r.on() {
                self.joined[self.start + 1..self.end].fill_with(|| r.on());
            }
            self.sizes.clear();
            for b in self.start..self.end {
                match self.sizes.last_mut().filter(|_| self.joined[b] && b > self.start) {
                    Some(s) => *s += 12,
                    None => self.sizes.push(12),
                }
            }
        }
        for c in (0..nf).filter(|_| self.on) {
            let fresh = core::mem::replace(&mut self.fresh[c], !self.on_ch[c]);
            if !self.on_ch[c] || !(fresh || r.on()) {
                continue;
            }
            let (blend, main) = (r.get(5) as f32 / 32.0, 3 * r.get(2) as i32);
            let (mut at, end) = (self.from() as f32, (25 + 12 * self.end) as f32);
            for (b, size) in self.sizes.iter().enumerate() {
                let (e, q) = (r.get(4) as i32, r.get(2) as f32);
                let v = if e == 15 { q / 4.0 } else { (q + 4.0) / 8.0 } * p2(5 - e - main);
                let noise = ((at + *size as f32 / 2.0) / end - blend).clamp(0.0, 1.0);
                self.parts[c][b] = (v * m::sqrt(1.0 - noise), v * m::sqrt(noise));
                at += *size as f32;
            }
        }
        Ok(())
    }

    /// Ricostruisce la parte alta di un canale. `noise` ha media zero e forza uno.
    pub fn rebuild(&self, c: usize, notch: Option<usize>, x: &mut [f32; LEN], mut noise: impl FnMut() -> f32) {
        let (low, top) = (25 + 12 * self.copy, self.from());
        let (mut from, mut to) = (low, top);
        let mut seams = Vec::from([top]);
        for size in &self.sizes {
            // Una banda non si spezza: se non ci sta, si ricomincia dal basso.
            if from + size > top {
                from = low;
                if to > top {
                    seams.push(to);
                }
            }
            for _ in 0..*size {
                if from == top {
                    from = low;
                }
                x[to] = x[from];
                (from, to) = (from + 1, to + 1);
            }
        }
        // La forza si misura prima di smorzare le giunture.
        let mut at = top;
        let power: Vec<f32> = self.sizes.iter().map(|n| (at += n, m::sqrt(x[at - n..at].iter().map(|v| v * v).sum::<f32>() / *n as f32)).1).collect();
        for s in notch.iter().flat_map(|_| &seams) {
            for (k, v) in x[s - 2..s + 3].iter_mut().enumerate() {
                *v *= m::exp2(-((notch.unwrap_or(0) + 1) as f32) * [1.0, 2.0, 3.0, 2.0, 1.0][k] / 15.0);
            }
        }
        let mut at = top;
        for ((size, power), (keep, hiss)) in self.sizes.iter().zip(power).zip(self.parts[c]) {
            x[at..at + size].iter_mut().for_each(|v| *v = *v * keep + noise() * power * hiss);
            at += size;
        }
    }
}

/// Libri della trasformata ibrida, uno per quantizzatore da 1 a 7: sei numeri a 16 bit per voce.
static BOOKS: &[u8] = include_bytes!("libri.bin");

/// Le righe di un gruppo per tutti e sei i blocchi insieme: ogni riga è a sua volta una somma di sei onde lente (A/52,
/// E3.4). I valori piccoli hanno meno bit, e un segno dice quando ne arriva uno grande.
pub fn hybrid(r: &mut Bits, s: &Set, mut noise: impl FnMut() -> f32) -> Box<[[f32; LEN]; 6]> {
    let mut out = Box::new([[0f32; LEN]; 6]);
    let mode = r.get(2);
    let small = |q: u8| mode > 0 && (8..if mode < 2 { 12 } else { 17 }).contains(&q);
    let count = s.bits[s.from..s.to].iter().filter(|q| small(**q)).count();
    // Quanto è più piccolo il passo di ogni riga: 0, 1 o 2 bit.
    let mut steps: Vec<u32> = Vec::with_capacity(count + 2);
    while steps.len() < count {
        match mode {
            3 => {
                let g = r.get(5);
                steps.extend([g / 9, g / 3 % 3, g % 3]);
            }
            k => steps.push(r.get(1) * k),
        }
    }
    let mut steps = steps.into_iter();
    for i in s.from..s.to {
        let q = s.bits[i];
        let x: [f32; 6] = match q {
            0 => core::array::from_fn(|_| noise()),
            1..=7 => {
                const BITS: [u32; 8] = [0, 2, 3, 4, 5, 7, 8, 9];
                let skip: usize = BITS[1..q as usize].iter().map(|b| 1 << b).sum();
                let at = 12 * (skip + r.n(BITS[q as usize]));
                core::array::from_fn(|k| i16::from_le_bytes([BOOKS[at + 2 * k], BOOKS[at + 2 * k + 1]]) as f32 / 32768.0)
            }
            _ => {
                let bits = [3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 14, 16][q as usize - 8];
                let step = if small(q) { steps.next().unwrap_or(0) } else { 0 };
                core::array::from_fn(|_| scalar(r, bits, step))
            }
        };
        let e = p2(-(s.exp[i] as i32));
        for (blk, row) in out.iter_mut().enumerate() {
            // √2 · Σ r x cos(j(2k+1)π/12), con r = 1/√2 per la prima.
            let turn = (2 * blk + 1) as f32 * core::f32::consts::PI / 12.0;
            let wave: f32 = (1..6).map(|j| x[j] * m::cos(j as f32 * turn)).sum();
            row[i] = (x[0] + core::f32::consts::SQRT_2 * wave) * e;
        }
    }
    out
}

/// Un valore di `bits` bit, con un passo `1 << step` volte più piccolo.
fn scalar(r: &mut Bits, bits: u32, step: u32) -> f32 {
    let all = (1 << bits) as f32;
    if step == 0 {
        return signed(r, bits) * all / (all - 1.0);
    }
    let v = signed(r, bits - step);
    if v != -1.0 {
        return v / (1 << step) as f32;
    }
    // Il più piccolo non esiste: dopo di lui arriva un valore grande, oltre la portata di quelli piccoli.
    let (v, part) = if step == 1 { (signed(r, bits - 1), all / 2.0) } else { (signed(r, bits), all) };
    let less = v * (1.0 - (all / 4.0 - 1.0) / (part - 1.0));
    less + match (v >= 0.0, step) {
        (true, _) => 1.0 / (1 << step) as f32,
        (_, 1) => -(all / 2.0 - 3.0) / (all - 2.0),
        _ => -(all - 7.0) / (4.0 * (all - 1.0)),
    }
}
