//! Intonazione: porta ogni nota al suo posto. Taglia la voce onda per onda e la ricuce più fitta o più
//! larga (PSOLA), così cambia la nota e non chi canta; dove non c'è una nota passa tutto com'è.
use super::super::{dsp::*, math::*};
use super::{follow, gear, num, pick, pitch::Pitch, Core, Family, Info, Time};
use alloc::{boxed::Box, vec, vec::Vec};

pub static INFO: Info = Info {
    id: "intonazione",
    name: "Intonazione",
    family: Family::Voice,
    params: &[
        pick("modo", "Modo", &["Naturale", "Preciso", "Robot"]),
        pick("tonica", "Tonalità", &["Do", "Do♯", "Re", "Re♯", "Mi", "Fa", "Fa♯", "Sol", "Sol♯", "La", "La♯", "Si"]),
        pick("scala", "Scala", &["Tutte le note", "Maggiore", "Minore", "Minore armonica", "Pentatonica maggiore", "Pentatonica minore", "Blues"]),
        num("la", "Il la è a", "Hz", 415.0, 466.0, 440.0),
        num("fretta", "Quanto in fretta", "ms", 0.0, 400.0, 60.0),
        num("quanto", "Quanto corregge", "%", 0.0, 100.0, 100.0),
        num("lascia", "Lascia stare entro", "centesimi", 0.0, 50.0, 0.0),
        num("vibrato", "Vibrato", "%", 0.0, 200.0, 100.0),
        gear("timbro", "Timbro", &["Lo lascia stare", "Segue la nota"]),
        pick("voce", "Voce", &["Media", "Acuta", "Grave", "Strumento"]),
        num("sposta", "Sposta di", "semitoni", -12.0, 12.0, 0.0),
    ],
    each: &[],
    n: 0,
    mix: 1.0,
    adds: false,
    make: |rate| Box::new(Tune::new(rate)),
};

/// Le note di ogni scala, un bit per semitono dalla tonica.
const SCALES: [u16; 7] = [0xFFF, 0b1010_1011_0101, 0b0101_1010_1101, 0b1001_1010_1101, 0b0010_1001_0101, 0b0100_1010_1001, 0b0100_1110_1001];
/// La nota più grave e la più acuta di ogni voce, in Hz.
const VOICES: [[f32; 2]; 4] = [[95.0, 900.0], [160.0, 1400.0], [60.0, 500.0], [40.0, 1800.0]];
/// Ogni quanti campioni si guarda che nota è.
const HOP: usize = 128;

struct Tune {
    rate: f32,
    v: [f32; 11],
    /// Per cercare la nota basta un campione ogni quattro.
    cut: [Biquad; 2],
    slow: Vec<f32>,
    si: usize,
    find: Pitch,
    inp: Vec<[f32; 2]>,
    out: Vec<[f32; 3]>,
    /// Campioni entrati finora.
    t: i64,
    late: i64,
    most: f32,
    /// I tagli: uno per onda, in ordine.
    marks: Vec<i64>,
    next: f64,
    /// Periodo dell'onda, se c'è una nota.
    wave: Option<f32>,
    lost: usize,
    center: f32,
    goal: i32,
    fix: f32,
    ratio: f32,
    sung: f32,
}

impl Tune {
    fn new(rate: f32) -> Tune {
        let c = |q| Biquad::new(Coefs::new(Filter::LowPass, rate, 2600.0, q, 0.0));
        let size = (rate * 0.1) as usize;
        Tune {
            rate,
            v: [0.0; 11],
            cut: [c(0.5412), c(1.3066)],
            slow: vec![0.0; 2048],
            si: 0,
            find: Pitch::new(512),
            inp: vec![[0.0; 2]; (2 * size).next_power_of_two()],
            out: vec![[0.0; 3]; (2 * size).next_power_of_two()],
            t: 0,
            late: 1,
            most: 1.0,
            marks: Vec::with_capacity(1024),
            next: 0.0,
            wave: None,
            lost: 0,
            center: 0.0,
            goal: -1,
            fix: 0.0,
            ratio: 1.0,
            sung: 0.0,
        }
    }

    fn mono(&self, t: i64) -> f32 {
        let x = self.inp[t as usize & (self.inp.len() - 1)];
        x[0] + x[1]
    }

    /// La nota adesso, e quanto spostarla.
    fn listen(&mut self) {
        let v = self.v;
        let [low, high] = VOICES[v[9] as usize];
        let (n, len, at, rate) = (self.find.len(), self.slow.len(), self.si, self.rate / 4.0);
        let slow = &self.slow;
        let got = self.find.find(|i| slow[(at + len - n + i) % len], rate / high, rate / low).filter(|g| g.1 > if self.wave.is_some() { 0.6 } else { 0.8 });
        let Some((t, _)) = got else {
            // Una consonante corta non ferma la nota: si lascia andare dopo due sguardi a vuoto.
            self.lost += 1;
            if self.lost > 2 {
                (self.wave, self.ratio) = (None, 1.0);
            }
            return;
        };
        self.lost = 0;
        let t = self.sharpen(t * 4.0);
        let fresh = self.wave.is_none();
        self.wave = Some(t);
        let sung = 69.0 + 12.0 * log2(self.rate / t / v[3]);
        self.sung = sung;
        // Il centro della nota segue piano, il vibrato gli gira attorno; un salto è una nota nuova.
        if fresh || (sung - self.center).abs() > 0.8 {
            self.center = sung;
            if fresh {
                self.fix = 0.0;
            }
        } else {
            self.center = sung + (self.center - sung) * follow(self.rate / HOP as f32, 110.0);
        }
        let scale = SCALES[v[2] as usize];
        let ok = |k: i32| scale >> (k - v[1] as i32).rem_euclid(12) & 1 == 1;
        let near = round(self.center) as i32;
        let best = (near - 3..=near + 3).filter(|k| ok(*k)).min_by(|a, b| (*a as f32 - self.center).abs().total_cmp(&(*b as f32 - self.center).abs())).unwrap_or(near);
        // Per cambiare nota bisogna passare la metà di un pezzetto: se no balla fra due.
        if !ok(self.goal) || (self.goal as f32 - self.center).abs() > (best as f32 - self.center).abs() + 0.15 {
            self.goal = best;
        }
        let (haste, keep) = match v[0] as usize {
            0 => (v[4], v[7] / 100.0),
            1 => (v[4] * 0.25, v[7] / 100.0 * 0.5),
            _ => (0.0, 0.0),
        };
        let off = self.goal as f32 - self.center;
        let spare = v[6] / 100.0;
        let off = if off.abs() <= spare { 0.0 } else { off } * v[5] / 100.0;
        self.fix = off + (self.fix - off) * follow(self.rate / HOP as f32, haste);
        let shift = self.fix - (sung - self.center) * (1.0 - keep) + v[10];
        self.ratio = exp2(shift.clamp(-24.0, 24.0) / 12.0);
    }

    /// Il periodo preciso, cercato attorno a quello trovato coi campioni radi.
    fn sharpen(&self, t: f32) -> f32 {
        // A metà della finestra in cui la si è trovata.
        let (mid, end) = (round(t) as i64, self.t - 2 * self.find.len() as i64 + (1.5 * t) as i64);
        let n = (2.0 * t) as i64;
        let like = |lag: i64| {
            let (mut ab, mut aa, mut bb) = (0.0, 0.0, 1e-9);
            for i in end - n..end {
                let (a, b) = (self.mono(i), self.mono(i - lag));
                (ab, aa, bb) = (ab + a * b, aa + a * a, bb + b * b);
            }
            2.0 * ab / (aa + bb)
        };
        let r: [f32; 9] = core::array::from_fn(|i| like(mid - 4 + i as i64));
        let k = (1..8).max_by(|a, b| r[*a].total_cmp(&r[*b])).unwrap_or(4);
        let bend = 2.0 * r[k] - r[k - 1] - r[k + 1];
        let off = if bend > 1e-9 { ((r[k + 1] - r[k - 1]) / (2.0 * bend)).clamp(-0.5, 0.5) } else { 0.0 };
        (mid - 4 + k as i64) as f32 + off
    }

    /// Mette i tagli fin dove il suono è già arrivato.
    fn cut_waves(&mut self) {
        loop {
            let last = *self.marks.last().expect("un taglio c'è sempre");
            let step = self.wave.unwrap_or(self.most.min(0.005 * self.rate));
            let slack = if self.wave.is_some() { (step * 0.2) as i64 } else { 0 };
            let want = last + round(step) as i64;
            if want + slack >= self.t {
                return;
            }
            // Il punto in cui l'onda somiglia di più a quella di prima.
            let half = (step * 0.5) as i64;
            let mark = (want - slack..=want + slack)
                .map(|m| (m, (-half..0).map(|i| self.mono(m + i) * self.mono(last + i)).sum::<f32>() * (1.0 - 0.3 * ((m - want) as f32 / (slack + 1) as f32).abs())))
                .fold((want, f32::MIN), |b, m| if m.1 > b.1 { m } else { b })
                .0;
            if self.marks.len() == self.marks.capacity() {
                self.marks.drain(..512);
            }
            self.marks.push(mark);
        }
    }

    /// Ricuce le onde fino a `end`.
    fn sew(&mut self, end: i64) {
        let speed = |ratio: f32| if self.v[8] > 0.5 { ratio } else { 1.0 };
        let (imask, omask) = (self.inp.len() - 1, self.out.len() - 1);
        let edge = 1.25 * self.most;
        while (self.next as i64) - (edge as i64) < end {
            let from = self.next as i64 - self.late;
            let k = self.marks.partition_point(|m| *m < from).clamp(1, self.marks.len() - 1);
            let k = if k > 1 && from - self.marks[k - 1] < self.marks[k] - from { k - 1 } else { k };
            if k + 1 >= self.marks.len() {
                return;
            }
            let (a, m, b) = (self.marks[k - 1], self.marks[k], self.marks[k + 1]);
            let (left, right) = ((m - a) as f32, (b - m) as f32);
            let speed = speed(self.ratio);
            let (left, right) = (left.min(edge * speed), right.min(edge * speed));
            // Verso l'acuto i pezzi si stringono: due colpi di voce nello stesso pezzo si cancellerebbero a vicenda.
            let step = right;
            let (left, right) = if self.v[8] > 0.5 { (left, right) } else { (left / self.ratio.max(1.0), right / self.ratio.max(1.0)) };
            let (lo, hi) = (-(left / speed) as i64 - 1, (right / speed) as i64 + 1);
            let base = floor64(self.next);
            let part = (self.next - base as f64) as f32;
            // Ciò che è già uscito non si tocca: tornerebbe fuori al giro dopo.
            let lo = lo.max(self.t - 1 - base);
            for i in lo..=hi {
                // Quanto dista dal taglio, in campioni d'ingresso.
                let u = (i as f32 - part) * speed;
                let w = if u < 0.0 { 1.0 + u / left } else { 1.0 - u / right };
                if w <= 0.0 {
                    continue;
                }
                let w = w * w * (3.0 - 2.0 * w);
                let j = floor(u);
                let f = u - j;
                let p: [[f32; 2]; 4] = core::array::from_fn(|q| self.inp[(m + j as i64 + q as i64 - 1) as usize & imask]);
                let o = &mut self.out[(base + i) as usize & omask];
                for c in 0..2 {
                    o[c] += w * hermite(p[0][c], p[1][c], p[2][c], p[3][c], f);
                }
                o[2] += w;
            }
            if self.wave.is_some() || self.ratio != 1.0 {
                self.next += (step / self.ratio) as f64;
            } else {
                // Senza nota si torna in riga: ogni taglio al suo posto, e il suono è quello di prima.
                self.next = (b + self.late) as f64;
            }
        }
    }
}

fn floor64(x: f64) -> i64 {
    let i = x as i64;
    if i as f64 > x { i - 1 } else { i }
}

/// Fra due campioni, tenendo conto dei vicini.
#[inline]
fn hermite(a: f32, b: f32, c: f32, d: f32, f: f32) -> f32 {
    let (k1, k2) = ((c - a) * 0.5, (d - b) * 0.5);
    let (p, q) = (2.0 * (b - c) + k1 + k2, 3.0 * (c - b) - 2.0 * k1 - k2);
    ((p * f + q) * f + k1) * f + b
}

impl Core for Tune {
    fn set(&mut self, v: &[f32]) {
        self.v.copy_from_slice(v);
        let kind = v[9] as usize;
        self.most = self.rate / VOICES[kind][0];
        // Un'onda prima e due dopo il taglio, col posto per cercarlo: intanto si capisce anche che nota è.
        let late = (3.5 * self.most) as i64 + 2 * HOP as i64;
        let n = [512, 256, 1024, 1024][kind] * (self.rate as usize / 44_000).max(1).next_power_of_two();
        if n != self.find.len() {
            self.find = Pitch::new(n);
            self.slow = vec![0.0; 2 * n];
            self.si = 0;
        }
        if late != self.late {
            self.late = late;
            self.reset();
        }
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], key: [&[f32]; 2], _: &Time) {
        for (i, (l, r)) in l.iter_mut().zip(r).enumerate() {
            let (imask, omask) = (self.inp.len() - 1, self.out.len() - 1);
            self.inp[self.t as usize & imask] = [*l, *r];
            let x = self.cut.iter_mut().fold(key[0][i] + key[1][i], |x, f| f.tick(0, x));
            self.t += 1;
            if self.t & 3 == 0 {
                self.slow[self.si] = x;
                self.si = (self.si + 1) % self.slow.len();
            }
            if self.t % HOP as i64 == 0 {
                self.listen();
                self.cut_waves();
                self.sew(self.t + HOP as i64);
            }
            let o = core::mem::take(&mut self.out[(self.t - 1) as usize & omask]);
            let g = 1.0 / o[2].max(0.25);
            (*l, *r) = (o[0] * g, o[1] * g);
        }
    }

    fn delay(&self) -> usize {
        self.late as usize
    }

    /// La nota cantata (0) e quella che esce (1), come numero di nota coi decimali; zero se non c'è.
    fn gain(&self, k: usize) -> f32 {
        if self.wave.is_none() { 0.0 } else { self.sung + if k == 0 { 0.0 } else { 12.0 * log2(self.ratio) } }
    }

    fn reset(&mut self) {
        self.inp.fill([0.0; 2]);
        self.out.fill([0.0; 3]);
        self.slow.fill(0.0);
        // Si parte già avanti, così nessun conto finisce sotto lo zero.
        self.t = 1 << 20;
        self.marks.clear();
        self.marks.push(self.t - 2 * self.late);
        self.next = (self.t - self.late) as f64;
        (self.wave, self.lost, self.ratio, self.fix) = (None, 0, 1.0, 0.0);
    }
}
