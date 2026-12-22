//! Pulizia: toglie fruscio, ronzio, stanza, colpetti e vento da una voce. Per ogni altezza stima quanto è
//! sporco e quanto è voce (T. Gerkmann e R. Hendriks, 2012, per lo sporco; Y. Ephraim e D. Malah, 1985, per
//! quanto togliere) e si ferma prima di rovinarla.
use super::super::{dsp::*, math::*};
use super::{follow, num, pick, stft::Stft, Core, Family, Info, Time};
use alloc::{boxed::Box, vec, vec::Vec};
use core::f32::consts::TAU;

pub static INFO: Info = Info {
    id: "pulizia",
    name: "Pulizia",
    family: Family::Voice,
    params: &[
        num("fruscio", "Fruscio", "%", 0.0, 100.0, 50.0),
        num("ronzio", "Ronzio", "%", 0.0, 100.0, 0.0),
        pick("rete", "Corrente a", &["Da solo", "50 Hz", "60 Hz"]),
        num("stanza", "Stanza", "%", 0.0, 100.0, 0.0),
        num("colpetti", "Colpetti", "%", 0.0, 100.0, 0.0),
        num("vento", "Vento", "%", 0.0, 100.0, 0.0),
        num("ferma", "Si ferma prima di rovinarla", "%", 0.0, 100.0, 50.0),
        pick("impara", "Impara lo sporco", &["No", "Adesso"]),
        pick("pari", "Voce sempre uguale", &["No", "Sì"]),
        num("lufs", "A volume", "LUFS", -36.0, -9.0, -18.0),
    ],
    each: &[],
    n: 0,
    mix: 1.0,
    adds: false,
    make: |rate| Box::new(Clean::new(rate)),
};

struct Clean {
    rate: f32,
    v: [f32; 10],
    clicks: Clicks,
    hum: Hum,
    s: Stft,
    /// Di ogni riga: lo sporco stimato, quanto è probabile la voce, il guadagno di prima, la voce di prima.
    dirt: Vec<f32>,
    sure: Vec<f32>,
    gain: Vec<f32>,
    clean: Vec<f32>,
    /// La coda della stanza: la forza passata, che scende col tempo.
    tail: Vec<f32>,
    /// Lo sporco imparato, e quante finestre ha sentito.
    known: Vec<f32>,
    heard: f32,
    age: usize,
    wind: f32,
    cut: f32,
    loud: [Biquad; 2],
    level: Level,
}

/// Il volume di una voce, misurato solo mentre parla.
struct Level {
    /// Forza dell'ultimo decimo di secondo, e della voce.
    now: f32,
    e: f32,
    g: f32,
}

impl Clean {
    fn new(rate: f32) -> Clean {
        let s = Stft::new(rate);
        let m = s.len() / 2 + 1;
        Clean {
            rate,
            v: [0.0; 10],
            clicks: Clicks::new(rate),
            hum: Hum::new(rate),
            dirt: vec![0.0; m],
            sure: vec![0.5; m],
            gain: vec![1.0; m],
            clean: vec![0.0; m],
            tail: vec![0.0; m],
            known: vec![0.0; m],
            s,
            heard: 0.0,
            age: 0,
            wind: 0.0,
            cut: 0.0,
            loud: kweight(rate),
            level: Level { now: 0.0, e: 0.0, g: 0.0 },
        }
    }

    fn spectral(&self) -> bool {
        self.v[0] > 0.0 || self.v[3] > 0.0 || self.v[5] > 0.0
    }

    /// Uno sguardo a una finestra: quanto lasciare di ogni riga.
    fn look(&mut self, z: &mut [(f32, f32)]) {
        let (n, m, v) = (z.len(), self.dirt.len(), self.v);
        let bin = self.rate / n as f32;
        let power = |z: &[(f32, f32)], k: usize| [z[k], z[(n - k) % n]].iter().map(|z| z.0 * z.0 + z.1 * z.1).sum::<f32>() + 1e-12;
        self.age += 1;
        if v[7] > 0.5 {
            // Mentre impara, tutto quello che passa è sporco.
            self.heard += 1.0;
            for k in 0..m {
                self.known[k] += (power(z, k) - self.known[k]) / self.heard;
            }
        }
        // Più si vuole togliere più si scende, ma mai oltre il punto in cui la voce si rovina.
        let safe = 1.0 - 0.6 * v[6] / 100.0;
        let hiss = db(-v[0] * 0.4 * safe);
        let room = v[3] / 100.0;
        // La coda di una stanza da mezzo secondo, guardata fra una finestra e l'altra.
        let decay = exp(-13.8 * (n as f32 / 4.0) / (0.5 * self.rate));
        // Il vento è forza sotto i 120 Hz che la voce non spiega.
        if v[5] > 0.0 {
            let sum = |a: f32, b: f32| ((a / bin) as usize + 1..=(b / bin) as usize).map(|k| power(z, k)).sum::<f32>();
            let (low, mid) = (sum(10.0, 110.0), sum(200.0, 3000.0));
            let blow = ((3.0103 * log2(low / mid.max(1e-9)) - 2.0) / 12.0).clamp(0.0, 1.0);
            self.wind = if blow > self.wind { blow } else { blow + (self.wind - blow) * 0.93 };
        } else {
            self.wind = 0.0;
        }
        self.cut = 0.0;
        for k in 0..m {
            let y = power(z, k);
            let d = if self.heard > 0.0 && v[7] < 0.5 {
                self.known[k]
            } else if self.age < 12 {
                // I primi istanti sono quasi sempre silenzio: da lì si parte.
                self.dirt[k] += (y - self.dirt[k]) / self.age as f32;
                self.dirt[k]
            } else {
                // Quanto è probabile che qui ci sia voce, se la voce fosse 15 dB sopra lo sporco.
                const XI: f32 = 31.6;
                let p = 1.0 / (1.0 + (1.0 + XI) * exp(-(y / self.dirt[k]).min(80.0) * XI / (1.0 + XI)));
                self.sure[k] = 0.9 * self.sure[k] + 0.1 * p;
                let p = if self.sure[k] > 0.99 { p.min(0.997) } else { p };
                self.dirt[k] = 0.8 * self.dirt[k] + 0.2 * ((1.0 - p) * y + p * self.dirt[k]);
                self.dirt[k]
            };
            let bad = if v[0] > 0.0 { d } else { 0.0 } + self.tail[k] * room;
            self.tail[k] = (self.tail[k] + (y - self.tail[k]).max(0.0) * 0.5) * decay;
            let mut g = 1.0;
            if bad > 0.0 {
                let after = (y / bad).min(1000.0);
                let before = 0.98 * self.clean[k] / bad + 0.02 * (after - 1.0).max(0.0);
                let before = before.max(0.003);
                let w = before / (1.0 + before);
                // Il guadagno che rispetta come l'orecchio sente la forza: niente gorgoglii.
                let t = (w * after).max(1e-4);
                g = (w * exp(0.5 * tail_of(t))).min(1.0);
                self.clean[k] = g * g * y;
                let floor = hiss.min(if room > 0.0 { db(-18.0 * room * safe) } else { 1.0 });
                g = g.max(floor);
            }
            let hz = k as f32 * bin;
            if self.wind > 0.0 && hz < 400.0 {
                let deep = self.wind * v[5] / 100.0 * 36.0 * (1.0 - hz / 400.0);
                g *= db(-deep);
            }
            self.gain[k] = g;
            self.cut += g;
        }
        self.cut = to_db(self.cut / m as f32);
        for k in 0..m {
            // Le righe vicine si tengono per mano: una sola che salta si sente come un fischio.
            let g = 0.25 * self.gain[k.saturating_sub(1)] + 0.5 * self.gain[k] + 0.25 * self.gain[(k + 1).min(m - 1)];
            z[k] = (z[k].0 * g, z[k].1 * g);
            if k > 0 && k < n / 2 {
                let z = &mut z[n - k];
                *z = (z.0 * g, z.1 * g);
            }
        }
    }
}

/// Integrale esponenziale E1 (Abramowitz e Stegun, 5.1.53 e 5.1.56).
fn tail_of(x: f32) -> f32 {
    if x <= 1.0 {
        let p = [-0.577_215_66, 0.999_991_93, -0.249_910_55, 0.055_199_68, -0.009_760_04, 0.001_078_57];
        return p.iter().rev().fold(0.0, |s, c| s * x + c) - ln(x);
    }
    let n = (x * x + 2.334_733 * x + 0.250_621) / (x * x + 3.330_657 * x + 1.681_534);
    n * exp(-x) / x
}

impl Core for Clean {
    fn set(&mut self, v: &[f32]) {
        if v[7] > 0.5 && self.v[7] < 0.5 {
            self.heard = 0.0;
        }
        self.v.copy_from_slice(v);
        self.hum.set(v[1] / 100.0, v[2] as usize);
        self.clicks.set(v[4] / 100.0);
    }

    fn sound(&mut self, l: &[f32], r: &[f32]) {
        // Un pezzo di solo sporco, scelto da chi lavora: si impara in un colpo.
        self.v[7] = 1.0;
        self.heard = 0.0;
        let (mut l, mut r) = (l.to_vec(), r.to_vec());
        let mut s = Stft::new(self.rate);
        let skip = 4;
        let mut i = 0;
        s.run(&mut l, &mut r, |z| {
            i += 1;
            if i > skip {
                self.look(z);
            }
        });
        self.v[7] = 0.0;
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], _: [&[f32]; 2], _: &Time) {
        self.clicks.run(l, r);
        self.hum.run(l, r);
        // Lo spettro si prende e si rimette, così il ritardo non cambia girando una manopola.
        let mut s = core::mem::replace(&mut self.s, Stft::empty());
        let work = self.spectral() || self.v[7] > 0.5;
        s.run(l, r, |z| if work { self.look(z) });
        self.s = s;
        let even = self.v[8] > 0.5;
        if even || self.level.g.abs() > 0.01 {
            let k = 1.0 / (0.8 * self.rate);
            let calm = follow(self.rate, if even { 700.0 } else { 50.0 });
            for (l, r) in l.iter_mut().zip(r) {
                let mut e = 0.0;
                for (c, x) in [*l, *r].into_iter().enumerate() {
                    let y = self.loud.iter_mut().fold(x, |x, f| f.tick(c, x));
                    e += y * y;
                }
                // Le pause non contano: se no nel silenzio si alzerebbe il fruscio.
                self.level.now += (e - self.level.now) * 8.0 * k;
                if self.level.now > 0.1 * self.level.e.max(1e-6) {
                    self.level.e += (self.level.now - self.level.e) * k;
                }
                let now = 3.0103 * log2(self.level.e + 1e-9) - 0.691;
                let want = if even && now > -60.0 { (self.v[9] - now).clamp(-18.0, 18.0) } else { 0.0 };
                self.level.g = want + (self.level.g - want) * calm;
                let g = db(self.level.g);
                (*l, *r) = (*l * g, *r * g);
            }
        }
    }

    fn delay(&self) -> usize {
        self.s.len() + self.clicks.late()
    }

    /// Quanto toglie in tutto (0), il ronzio trovato in Hz (1), il volume dato alla voce (2).
    fn gain(&self, k: usize) -> f32 {
        [self.cut, self.hum.base(), self.level.g][k.min(2)]
    }

    fn reset(&mut self) {
        self.s.reset();
        self.clicks.reset();
        self.hum.reset();
        self.clean.fill(0.0);
        self.tail.fill(0.0);
        (self.age, self.wind) = (0, 0.0);
        self.level = Level { now: 0.0, e: 0.0, g: 0.0 };
    }
}

/// Quante armoniche della corrente si seguono.
const TONES: usize = 16;

/// Il ronzio della corrente: di ogni armonica impara forza e fase, soprattutto nelle pause, e la sottrae.
/// Una buca nello spettro mangerebbe anche la voce che ci passa sopra; una sottrazione no.
struct Hum {
    rate: f32,
    amount: f32,
    net: usize,
    /// Quanto suona ognuna delle prime tre armoniche di 50 e di 60 Hz.
    feel: [[(f32, f32); 3]; 2],
    turn: [[f32; 3]; 2],
    /// Voti per 50 e per 60.
    vote: f32,
    pick: usize,
    /// Frequenza vera e a che punto del giro è.
    hz: f32,
    phase: f32,
    /// Forza e fase imparate, per lato e armonica.
    w: [[(f32, f32); TONES]; 2],
    /// Forza di ciò che resta, adesso e nelle pause.
    now: f32,
    calm: f32,
    k: f32,
}

impl Hum {
    fn new(rate: f32) -> Hum {
        Hum { rate, amount: 0.0, net: 0, feel: [[(0.0, 0.0); 3]; 2], turn: [[0.0; 3]; 2], vote: 0.0, pick: 0, hz: 50.0, phase: 0.0, w: [[(0.0, 0.0); TONES]; 2], now: 0.0, calm: 1.0, k: 1.0 / (0.7 * rate) }
    }

    fn base(&self) -> f32 {
        if self.amount > 0.0 { self.hz } else { 0.0 }
    }

    fn start(&mut self, pick: usize) {
        (self.pick, self.hz) = (pick, [50.0, 60.0][pick]);
        self.w = [[(0.0, 0.0); TONES]; 2];
        self.calm = 1.0;
    }

    fn set(&mut self, amount: f32, net: usize) {
        if net != self.net || self.amount == 0.0 {
            self.net = net;
            self.start((net == 2) as usize);
        }
        self.amount = amount;
    }

    fn run(&mut self, l: &mut [f32], r: &mut [f32]) {
        if self.amount <= 0.0 || l.is_empty() {
            return;
        }
        if self.net == 0 {
            for (l, r) in l.iter().zip(r.iter()) {
                let x = l + r;
                for (n, base) in [50.0, 60.0].into_iter().enumerate() {
                    for h in 0..3 {
                        let t = &mut self.turn[n][h];
                        *t = fract(*t + base * (h + 1) as f32 / self.rate);
                        let (s, c) = sincos(TAU * *t);
                        let f = &mut self.feel[n][h];
                        *f = (f.0 + (x * c - f.0) * self.k, f.1 + (x * s - f.1) * self.k);
                    }
                }
            }
            let force = |n: usize| self.feel[n].iter().map(|f| f.0 * f.0 + f.1 * f.1).sum::<f32>();
            let (a, b) = (force(0), force(1));
            self.vote = (self.vote + if b > a * 2.0 { 1.0 } else if a > b * 2.0 { -1.0 } else { 0.0 } * l.len() as f32 / self.rate).clamp(-0.5, 0.5);
            let pick = if self.vote > 0.4 { 1 } else if self.vote < -0.4 { 0 } else { self.pick };
            if pick != self.pick {
                self.start(pick);
            }
        }
        let secs = l.len() as f32 / self.rate;
        // Nelle pause impara in un quarto di secondo, mentre si parla quasi niente.
        let known = self.w.iter().flatten().map(|w| w.0 * w.0 + w.1 * w.1).sum::<f32>() / 4.0;
        let trust = (2.0 * (self.calm + 0.1 * known) / self.now.max(1e-12)).min(1.0);
        let step = 2.0 * trust / (0.25 * self.rate);
        let was = self.w;
        let mut rest = 0.0;
        for (l, r) in l.iter_mut().zip(r) {
            self.phase = fract(self.phase + self.hz / self.rate);
            let one = sincos(TAU * self.phase);
            let mut turn = [(0.0, 0.0); TONES];
            let mut z = (0.0f32, 1.0f32);
            for t in &mut turn {
                z = (z.0 * one.1 + z.1 * one.0, z.1 * one.1 - z.0 * one.0);
                *t = z;
            }
            for (x, w) in [l, r].into_iter().zip(&mut self.w) {
                let y: f32 = w.iter().zip(&turn).map(|(w, t)| w.0 * t.0 + w.1 * t.1).sum();
                let e = *x - y;
                w.iter_mut().zip(&turn).for_each(|(w, t)| *w = (w.0 + step * e * t.0, w.1 + step * e * t.1));
                rest += e * e;
                *x -= y * self.amount;
            }
        }
        let e = rest / (2.0 * secs * self.rate);
        self.now += (e - self.now) * (secs / 0.02).min(1.0);
        self.calm = self.now.min(self.calm * (1.0 + 0.5 * secs)).max(1e-12);
        // Se la fase imparata continua a girare, la corrente non è a 50 giusti: si segue.
        let (mut spin, mut weight) = (0.0, 1e-12);
        for (h, (a, b)) in was.iter().zip(&self.w).flat_map(|(a, b)| a.iter().zip(b).enumerate()) {
            let h = (h + 1) as f32;
            spin += h * (a.0 * b.1 - a.1 * b.0);
            weight += h * h * (a.0 * a.0 + a.1 * a.1);
        }
        let mid = [50.0, 60.0][self.pick];
        self.hz = (self.hz + 0.01 * trust * trust * spin / weight / (TAU * secs)).clamp(mid - 0.5, mid + 0.5);
    }

    fn reset(&mut self) {
        self.w = [[(0.0, 0.0); TONES]; 2];
        self.feel = [[(0.0, 0.0); 3]; 2];
        (self.now, self.calm) = (0.0, 1.0);
    }
}

/// Quanti campioni di prima servono a indovinare il prossimo, e il colpetto più lungo che si sa riparare.
const ORDER: usize = 24;
const GAP: usize = 64;

/// Colpetti di bocca, scatti, graffi: dove il suono fa un salto che quello attorno non spiega, il pezzo si
/// rifà da ciò che gli sta accanto (A. Janssen e altri, 1986).
struct Clicks {
    amount: f32,
    half: usize,
    ring: [Vec<f32>; 2],
    i: usize,
    n: usize,
    work: Vec<f32>,
}

impl Clicks {
    fn new(rate: f32) -> Clicks {
        // Si guarda un ventesimo di secondo per volta, a pezzi di metà.
        let half = (rate / 100.0) as usize;
        Clicks { amount: 0.0, half, ring: [vec![0.0; 4 * half], vec![0.0; 4 * half]], i: 0, n: 0, work: vec![0.0; 4 * half] }
    }

    fn set(&mut self, amount: f32) {
        self.amount = amount;
    }

    fn late(&self) -> usize {
        if self.amount > 0.0 { 2 * self.half } else { 0 }
    }

    fn run(&mut self, l: &mut [f32], r: &mut [f32]) {
        if self.amount <= 0.0 {
            return;
        }
        let (len, half) = (4 * self.half, self.half);
        for (l, r) in l.iter_mut().zip(r) {
            for (x, ring) in [l, r].into_iter().zip(&mut self.ring) {
                let y = ring[(self.i + len - 2 * half) % len];
                ring[self.i] = *x;
                *x = y;
            }
            self.i = (self.i + 1) % len;
            self.n += 1;
            if self.n == half {
                self.n = 0;
                for c in 0..2 {
                    self.mend(c);
                }
            }
        }
    }

    /// Guarda gli ultimi quattro pezzi e ripara i colpetti nel terzo, che ha ancora vicini da tutte e due le parti.
    fn mend(&mut self, c: usize) {
        let (len, half, i) = (4 * self.half, self.half, self.i);
        let ring = &mut self.ring[c];
        for (k, w) in self.work.iter_mut().enumerate() {
            *w = ring[(i + k) % len];
        }
        let x = &mut self.work[..];
        let Some(a) = foresee(x) else { return };
        // L'errore di chi indovina il prossimo dai precedenti: piccolo ovunque tranne dove comincia un colpetto.
        // Quello di chi indovina il precedente dai prossimi dice dove finisce.
        let ahead = |x: &[f32], t: usize| (0..=ORDER).map(|k| a[k] * x[t - k]).sum::<f32>().abs();
        let behind = |x: &[f32], t: usize| (0..=ORDER).map(|k| a[k] * x[t + k]).sum::<f32>().abs();
        // Il solito errore e la solita forza, qui e subito dopo: una parola che comincia cresce in fretta e non è un colpetto.
        let most = |f: &dyn Fn(usize) -> f32| [2, 3].map(|p| (p * half..(p + 1) * half).map(f).sum::<f32>() / half as f32).into_iter().fold(0f32, f32::max);
        let usual = most(&|t| ahead(x, t).min(1.0));
        let force = sqrt(most(&|t| x[t] * x[t]));
        let limit = usual * (16.0 - 11.0 * self.amount) + force * (0.35 - 0.25 * self.amount) + 1e-5;
        let mut t = 2 * half;
        while t < 3 * half {
            if ahead(x, t) < limit {
                t += 1;
                continue;
            }
            let start = t - 1;
            let mut end = t + 1;
            while t < end + 10 && t < len - ORDER && end - start < GAP {
                if behind(x, t) >= 4.0 * usual {
                    end = t + 2;
                }
                t += 1;
            }
            // Se non finisce non è un colpetto: è un attacco, e si lascia.
            if end - start < GAP {
                // Il pezzo più corto dopo il quale tutto torna normale: così non si porta via il colpo di voce che viene dopo.
                let mut was = [0f32; GAP];
                was[..end - start].copy_from_slice(&x[start..end]);
                for to in start + 2..=end {
                    x[start..end].copy_from_slice(&was[..end - start]);
                    fill(x, &a, start, to);
                    if (to..to + 2).all(|t| ahead(x, t) < 2.0 * usual) {
                        break;
                    }
                }
                for k in start..end {
                    ring[(i + k) % len] = x[k];
                }
            }
            t = end.max(t);
        }
    }

    fn reset(&mut self) {
        self.ring.iter_mut().for_each(|r| r.fill(0.0));
        self.n = 0;
    }
}

/// I pesi con cui ogni campione si indovina dai precedenti (Levinson-Durbin), col segno di un errore.
fn foresee(x: &[f32]) -> Option<[f32; ORDER + 1]> {
    let n = x.len();
    let r: [f64; ORDER + 1] = core::array::from_fn(|k| x[k..].iter().zip(&x[..n - k]).map(|(a, b)| *a as f64 * *b as f64).sum());
    if r[0] < 1e-7 {
        return None;
    }
    let mut a = [0f64; ORDER + 1];
    a[0] = 1.0;
    let mut e = r[0] * 1.000_01;
    for m in 1..=ORDER {
        let k = -(0..m).map(|i| a[i] * r[m - i]).sum::<f64>() / e;
        let old = a;
        for i in 1..=m {
            a[i] = old[i] + k * old[m - i];
        }
        e *= 1.0 - k * k;
    }
    Some(a.map(|a| a as f32))
}

/// Rifà `x[from..to]` in modo che chi indovina sbagli il meno possibile, prima, dentro e dopo.
fn fill(x: &mut [f32], a: &[f32; ORDER + 1], from: usize, to: usize) {
    let n = to - from;
    // Autocorrelazione dei pesi: la matrice del sistema è a strisce uguali.
    let b: [f32; ORDER + 1] = core::array::from_fn(|k| a[k..].iter().zip(&a[..ORDER + 1 - k]).map(|(a, b)| a * b).sum());
    let mut m = [[0f32; GAP + 1]; GAP];
    for i in 0..n {
        for j in 0..n {
            m[i][j] = b.get(i.abs_diff(j)).copied().unwrap_or(0.0);
        }
        let t = from + i;
        m[i][GAP] = -(1..=ORDER).map(|k| b[k] * (if t - k < from { x[t - k] } else { 0.0 } + if t + k >= to { x[t + k] } else { 0.0 })).sum::<f32>();
    }
    for i in 0..n {
        let d = m[i][i].max(1e-9);
        for j in i + 1..n {
            let f = m[j][i] / d;
            if f != 0.0 {
                let (up, down) = m.split_at_mut(j);
                for k in i..n {
                    down[0][k] -= f * up[i][k];
                }
                down[0][GAP] -= f * up[i][GAP];
            }
        }
    }
    for i in (0..n).rev() {
        let s: f32 = (i + 1..n).map(|k| m[i][k] * x[from + k]).sum();
        x[from + i] = (m[i][GAP] - s) / m[i][i].max(1e-9);
    }
}
