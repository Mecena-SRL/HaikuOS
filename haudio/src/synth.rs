//! Il sintetizzatore di sistema: 16 canali General MIDI, 64 voci a campioni, riverbero.
//!
//! Suona dentro il giro del motore (`engine::Play`): una nota arrivata da una tastiera si sente nello
//! stesso giro. Solo interi, e nel giro non prende memoria. I suoni sono `Zone`: li prepara
//! `gm`. Se uno non è ancora pronto suona il più vicino che c'è.

use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};

use crate::engine::Play;
use crate::midi::Msg;

/// Frequenza a cui lavora: chi lo attacca al motore dichiara questa, due canali.
pub const RATE: u32 = 48_000;
pub const VOICES: usize = 64;
/// Le batterie: `DRUMS | variante`. Gli altri suoni: `banco << 7 | programma`.
pub const DRUMS: u16 = 0x8000;
/// Fotogrammi tra due passi di inviluppo, vibrato e volumi: in mezzo si va a rampa.
const STEP: usize = 16;
const ONE: i32 = 1 << 30;

/// Attacco, decadimento e rilascio in microsecondi, sostegno in Q16.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Env {
    pub a: u32,
    pub d: u32,
    pub s: u32,
    pub r: u32,
}

/// Un campione (mono, 16 bit) e i tasti che lo usano.
#[derive(Clone, Debug)]
pub struct Zone {
    pub pcm: Vec<i16>,
    pub rate: u32,
    /// Il tasto a cui il campione è intonato, e quanto è calante (centesimi).
    pub root: u8,
    pub cents: i16,
    pub keys: (u8, u8),
    pub vels: (u8, u8),
    /// Variazioni a giro: questa è la `.0` (da 0) di `.1`.
    pub turn: (u8, u8),
    /// Q16, al massimo 1.
    pub gain: u32,
    /// -64 tutto a sinistra, 64 tutto a destra.
    pub pan: i8,
    pub looped: Option<(u32, u32)>,
    pub env: Env,
    /// Chi ha lo stesso gruppo (non 0) si zittisce: il charleston chiuso spegne quello aperto.
    pub choke: u8,
    /// Suona fino in fondo anche se il tasto si alza (percussioni).
    pub whole: bool,
}

impl Zone {
    pub fn new(pcm: Vec<i16>, rate: u32, root: u8) -> Zone {
        let env = Env { a: 1000, d: 100_000, s: 1 << 16, r: 200_000 };
        Zone { pcm, rate, root, cents: 0, keys: (0, 127), vels: (0, 127), turn: (0, 1), gain: 1 << 16, pan: 0, looped: None, env, choke: 0, whole: false }
    }

    fn fits(&self, key: u8, vel: u8, turn: u32) -> bool {
        (self.keys.0..=self.keys.1).contains(&key) && (self.vels.0..=self.vels.1).contains(&vel) && turn % self.turn.1.max(1) as u32 == self.turn.0 as u32
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Free,
    Attack,
    Hold,
    Release,
}

struct Voice {
    stage: Stage,
    ch: u8,
    key: u8,
    /// Tasto abbassato. La nota continua anche col pedale.
    down: bool,
    age: u32,
    /// Resta della nota prima fino alla nota dopo: l'ultimo riferimento non si libera mai nel giro.
    zone: Option<Arc<Zone>>,
    /// Posizione nel campione e passo, Q32.
    at: u64,
    step: u64,
    /// Altezza senza il pitch bend, in 1/256 di centesimo dalla radice.
    pitch: i32,
    /// Inviluppo (Q30): livello, salita per passo, fattori di decadimento e rilascio, sostegno.
    lev: i32,
    env: [i32; 4],
    /// Intensità per guadagno della zona (Q16), e quanto è aperto il tono (Q15).
    amp: i32,
    tone: i32,
    low: i32,
    /// Guadagni sinistro e destro (Q24): adesso, e quanto cambiano a ogni fotogramma.
    gain: [i32; 2],
    slope: [i32; 2],
    send: i32,
}

struct Channel {
    prog: u8,
    bank: u8,
    drums: bool,
    /// Qualcuno lo usa: il suo suono serve.
    used: bool,
    vol: u8,
    expr: u8,
    pan: u8,
    wheel: u8,
    press: u8,
    pedal: bool,
    rev: u8,
    /// Pitch bend (-8192..8191), ampiezza in centesimi, parametro scelto con RPN.
    bend: i32,
    range: i32,
    rpn: (u8, u8),
}

impl Channel {
    fn new(i: usize) -> Channel {
        Channel { prog: 0, bank: 0, drums: i == 9, used: false, vol: 100, expr: 127, pan: 64, wheel: 0, press: 0, pedal: false, rev: 40, bend: 0, range: 200, rpn: (127, 127) }
    }

    fn key(&self) -> u16 {
        if self.drums { DRUMS | self.prog as u16 } else { (self.bank as u16) << 7 | self.prog as u16 }
    }
}

pub struct Synth {
    /// I suoni pronti, ognuno con le sue zone.
    bank: Vec<(u16, Vec<Arc<Zone>>)>,
    ch: [Channel; 16],
    voices: Vec<Voice>,
    room: Room,
    count: u32,
    /// Fotogrammi al prossimo passo di controllo; fase del vibrato (Q32).
    left: usize,
    lfo: u32,
    /// Volume del limitatore (Q16) e fotogrammi da quando tutto tace.
    limit: i32,
    quiet: u32,
}

impl Default for Synth {
    fn default() -> Self {
        Synth::new()
    }
}

impl Synth {
    pub fn new() -> Synth {
        let voice = || Voice { stage: Stage::Free, ch: 0, key: 0, down: false, age: 0, zone: None, at: 0, step: 0, pitch: 0, lev: 0, env: [0; 4], amp: 0, tone: 0, low: 0, gain: [0; 2], slope: [0; 2], send: 0 };
        Synth { bank: Vec::new(), ch: core::array::from_fn(Channel::new), voices: core::iter::repeat_with(voice).take(VOICES).collect(), room: Room::new(), count: 0, left: 0, lfo: 0, limit: 1 << 16, quiet: u32::MAX }
    }

    /// Aggiunge zone a un suono. Fuori dal giro: prende memoria.
    pub fn add(&mut self, key: u16, zones: impl IntoIterator<Item = Arc<Zone>>) {
        let i = self.bank.iter().position(|b| b.0 == key).unwrap_or_else(|| {
            self.bank.push((key, Vec::new()));
            self.bank.len() - 1
        });
        self.bank[i].1.extend(zones.into_iter().filter(|z| !z.pcm.is_empty()));
    }

    /// Un suono che qualcuno ha scelto e che non c'è ancora (mai un banco che non sia quello normale).
    pub fn want(&self) -> Option<u16> {
        self.ch.iter().filter(|c| c.used && !self.has(c.key())).map(|c| c.key() & (DRUMS | 127)).find(|&k| !self.has(k))
    }

    pub fn has(&self, key: u16) -> bool {
        self.bank.iter().any(|b| b.0 == key)
    }

    /// Voci che suonano adesso.
    pub fn playing(&self) -> usize {
        self.voices.iter().filter(|v| v.stage != Stage::Free).count()
    }

    /// Il suono chiesto, o quello pronto che gli somiglia di più: stesso programma, stessa famiglia,
    /// pianoforte, uno qualunque. Le batterie non suonano come strumenti, né il contrario.
    fn find(&self, key: u16) -> Option<&[Arc<Zone>]> {
        let far = |k: u16| match (k == key, k & 127 == key & 127, k >> 3 & 15 == key >> 3 & 15, k & 127) {
            (true, ..) => 0,
            (_, true, ..) => 1,
            (_, _, true, _) => 2,
            (.., 0) => 3,
            _ => 4,
        };
        self.bank.iter().filter(|b| b.0 & DRUMS == key & DRUMS && !b.1.is_empty()).min_by_key(|b| far(b.0)).map(|b| &b.1[..])
    }

    fn on(&mut self, ch: u8, key: u8, vel: u8) {
        self.off(ch, key);
        self.count = self.count.wrapping_add(1);
        let c = &mut self.ch[ch as usize];
        c.used = true;
        let prog = c.key();
        let Some(zones) = self.find(prog) else { return };
        // Fino a quattro zone insieme (stereo, strati). Se nessuna copre il tasto, la più vicina.
        let mut hit: [Option<Arc<Zone>>; 4] = [const { None }; 4];
        let mut n = 0;
        for z in zones.iter().filter(|z| z.fits(key, vel, self.count)).take(4) {
            hit[n] = Some(z.clone());
            n += 1;
        }
        if n == 0 && prog & DRUMS == 0 {
            hit[0] = zones.iter().min_by_key(|z| z.root.abs_diff(key)).cloned();
        }
        for z in hit.into_iter().flatten() {
            if z.choke != 0 {
                let same = |v: &&mut Voice| v.ch == ch && v.age != self.count && v.zone.as_ref().is_some_and(|o| o.choke == z.choke);
                self.voices.iter_mut().filter(same).for_each(Voice::cut);
            }
            // Una libera, poi la più debole tra quelle rilasciate, poi la più vecchia.
            let rank = |v: &Voice| match v.stage {
                Stage::Free => (0, 0),
                Stage::Release => (1, v.lev as u32),
                _ => (2, u32::MAX - self.count.wrapping_sub(v.age)),
            };
            if let Some(v) = self.voices.iter_mut().min_by_key(|v| rank(v)) {
                v.start(z, ch, key, vel, self.count);
            }
        }
    }

    fn off(&mut self, ch: u8, key: u8) {
        let pedal = self.ch[ch as usize].pedal;
        for v in self.voices.iter_mut().filter(|v| v.ch == ch && v.key == key && v.down) {
            v.down = false;
            if !pedal {
                v.release();
            }
        }
    }

    fn control(&mut self, ch: u8, cc: u8, x: u8) {
        let c = &mut self.ch[ch as usize];
        let mine = |v: &&mut Voice| v.ch == ch;
        match cc {
            0 => (c.bank, c.drums) = if ch == 9 || x == 120 { (0, true) } else { (x, false) },
            1 => c.wheel = x,
            6 if c.rpn == (0, 0) => c.range = x as i32 * 100 + c.range % 100,
            38 if c.rpn == (0, 0) => c.range = c.range / 100 * 100 + x.min(99) as i32,
            7 => c.vol = x,
            10 => c.pan = x,
            11 => c.expr = x,
            64 => {
                c.pedal = x >= 64;
                if !c.pedal {
                    self.voices.iter_mut().filter(mine).filter(|v| !v.down).for_each(Voice::release);
                }
            }
            91 => c.rev = x,
            98 | 99 => c.rpn = (127, 127),
            100 => c.rpn.1 = x,
            101 => c.rpn.0 = x,
            120 => self.voices.iter_mut().filter(mine).for_each(Voice::cut),
            121 => {
                let pedal = core::mem::take(&mut c.pedal);
                (c.wheel, c.press, c.expr, c.bend, c.rpn) = (0, 0, 127, 0, (127, 127));
                if pedal {
                    self.voices.iter_mut().filter(mine).filter(|v| !v.down).for_each(Voice::release);
                }
            }
            123..=127 => {
                c.pedal = false;
                self.voices.iter_mut().filter(mine).for_each(|v| {
                    v.down = false;
                    v.release();
                });
            }
            _ => {}
        }
    }

    /// Inviluppi, altezze e volumi dei prossimi `STEP` fotogrammi.
    fn step(&mut self) {
        // Vibrato della rotella: 5,5 Hz, fino a mezzo semitono, onda triangolare arrotondata.
        self.lfo = self.lfo.wrapping_add((((11u64 << 32) * STEP as u64) / (2 * RATE as u64)) as u32);
        let t = (self.lfo as i32 >> 15).abs() - (1 << 15);
        let wave = (t * 2 + (1 << 15)).clamp(-(1 << 15), 1 << 15);
        let wave = (wave * 3 - (((wave as i64 * wave as i64 >> 15) * wave as i64) >> 15) as i32) / 2;
        for v in self.voices.iter_mut().filter(|v| v.stage != Stage::Free) {
            let c = &self.ch[v.ch as usize];
            let depth = c.wheel.max(c.press) as i32;
            let vib = ((wave as i64 * depth as i64 * 50 * 256 / 127) >> 15) as i32;
            v.control(c, c.bend * c.range / 32 + vib);
        }
    }
}

impl Play for Synth {
    fn play(&mut self, out: &mut [i32], ch: usize) -> bool {
        // Tutto tace da tre secondi (il riverbero è finito): non costa niente.
        if self.quiet > 3 * RATE {
            out.fill(0);
            return true;
        }
        let mut rest = out;
        while rest.len() >= ch && ch > 0 {
            if self.left == 0 {
                self.step();
                self.left = STEP;
            }
            let n = self.left.min(rest.len() / ch);
            let (now, next) = rest.split_at_mut(n * ch);
            rest = next;
            self.left -= n;
            let mut mix = [[0i32; STEP]; 3];
            let mut any = false;
            for v in self.voices.iter_mut().filter(|v| v.stage != Stage::Free) {
                v.run(&mut mix, n);
                any = true;
            }
            self.quiet = if any { 0 } else { self.quiet + n as u32 };
            self.room.run(&mut mix, n);
            // Il limitatore: cala subito quando serve, risale in due decimi di secondo.
            let peak = mix[..2].iter().flat_map(|m| &m[..n]).fold(1, |p, x| x.unsigned_abs().max(p));
            let fit = ((TOP << 16) / peak as i64).min(1 << 16) as i32;
            let to = if fit < self.limit { fit } else { (self.limit + ((1 << 16) - self.limit >> 9) + 1).min(fit) };
            let from = core::mem::replace(&mut self.limit, to).min(fit);
            for (i, f) in now.chunks_exact_mut(ch).enumerate() {
                let g = (from + (to - from) * (i as i32 + 1) / n as i32) as i64;
                for (c, o) in f.iter_mut().enumerate() {
                    *o = (mix[c & 1][i] as i64 * g * LOUD >> 16).clamp(i32::MIN as i64, i32::MAX as i64) as i32;
                }
            }
        }
        true
    }

    fn midi(&mut self, m: Msg) {
        let [s, a, b] = m.b;
        let (ch, a, b) = (s & 15, a & 127, b & 127);
        let c = &mut self.ch[ch as usize];
        if s < 0xF0 {
            self.quiet = self.quiet.min(3 * RATE);
        }
        match (s >> 4, b) {
            (8, _) | (9, 0) => self.off(ch, a),
            (9, _) => self.on(ch, a, b),
            (11, _) => self.control(ch, a, b),
            (12, _) => (c.prog, c.used) = (a, true),
            (13, _) => c.press = a,
            (14, _) => c.bend = ((b as i32) << 7 | a as i32) - 8192,
            (15, _) if s == 0xFF => {
                self.voices.iter_mut().for_each(Voice::cut);
                self.ch = core::array::from_fn(Channel::new);
            }
            _ => {}
        }
    }
}

/// Da Q24 a Q31 sarebbero 128: una voce sola a piena intensità esce a tre quarti del fondo scala. Agli
/// accordi pensa il limitatore, che tiene -1 dB.
const LOUD: i64 = 96;
const TOP: i64 = (1i64 << 31) * 89 / 100 / LOUD;

impl Voice {
    fn start(&mut self, z: Arc<Zone>, ch: u8, key: u8, vel: u8, age: u32) {
        let (v, e) = (vel as i32, z.env);
        // Un tocco leggero è più piano e più scuro.
        self.amp = ((v * v * 4 + 1) as i64 * z.gain.min(1 << 16) as i64 / (127 * 127 * 4 + 1)) as i32;
        self.tone = (1 << 15) - (127 - v) * 200;
        self.pitch = ((key as i32 - z.root as i32) * 100 + z.cents as i32) * 256;
        let rise = STEP as u64 * 1_000_000 * ONE as u64 / RATE as u64 / e.a.max(1) as u64;
        self.env = [rise.min(ONE as u64) as i32, fall(e.d), fall(e.r), (e.s.min(1 << 16) << 14).min(ONE as u32) as i32];
        (self.stage, self.ch, self.key, self.down, self.age) = (Stage::Attack, ch, key, !z.whole, age);
        (self.at, self.lev, self.low, self.gain, self.slope) = (0, 0, 0, [0; 2], [0; 2]);
        self.zone = Some(z);
    }

    fn release(&mut self) {
        if matches!(self.stage, Stage::Attack | Stage::Hold) && !self.zone.as_ref().is_some_and(|z| z.whole) {
            self.stage = Stage::Release;
        }
    }

    /// Via in pochi millisecondi.
    fn cut(&mut self) {
        if self.stage != Stage::Free {
            (self.stage, self.env[2], self.down) = (Stage::Release, fall(8000), false);
        }
    }

    fn control(&mut self, c: &Channel, bend: i32) {
        let Some(z) = &self.zone else { return };
        let mul = |a: i32, b: i32| (a as i64 * b as i64 >> 30) as i32;
        let [rise, decay, fade, keep] = self.env;
        match self.stage {
            Stage::Attack => {
                self.lev = self.lev.saturating_add(rise);
                if self.lev >= ONE {
                    (self.lev, self.stage) = (ONE, Stage::Hold);
                }
            }
            Stage::Hold => self.lev = keep + mul(self.lev - keep, decay),
            _ => self.lev = mul(self.lev, fade),
        }
        // Sotto -84 dB non si sente più: l'ultimo passo scende a zero, poi la voce è libera.
        if self.stage != Stage::Attack && self.lev < ONE >> 14 {
            if self.gain == [0; 2] {
                self.stage = Stage::Free;
                return;
            }
            self.lev = 0;
        }
        self.step = (ratio(self.pitch + bend) as u128 * z.rate as u128 / RATE as u128) as u64;
        let sq = |x: u8| x as i64 * x as i64;
        // Volume ed espressione al quadrato, come vuole General MIDI.
        let vol = self.amp as i64 * sq(c.vol) / sq(127) * sq(c.expr) / sq(127);
        let g = (self.lev as i64 >> 6) * vol >> 16;
        // 0 tutto a sinistra, 64 al centro, 127 tutto a destra.
        let pan = c.pan as i32 - 64;
        let pan = (if pan > 0 { pan * 128 / 63 } else { pan * 2 } + z.pan as i32 * 2).clamp(-128, 128);
        // Al centro pieni tutti e due i lati; spostandosi uno cala con la radice.
        let side = |p: i32| ((p.min(128) as u64) << 23).isqrt() as i64;
        for (k, s) in [side(128 - pan), side(128 + pan)].into_iter().enumerate() {
            let to = (g * s >> 15) as i32;
            self.slope[k] = (to - self.gain[k]) / STEP as i32;
            // Il resto della divisione: a fine passo si arriva giusti.
            self.gain[k] = to - self.slope[k] * STEP as i32;
        }
        self.send = c.rev as i32;
    }

    fn run(&mut self, mix: &mut [[i32; STEP]; 3], n: usize) {
        let Some(z) = &self.zone else { return };
        let pcm = &z.pcm[..];
        let (end, back) = match z.looped {
            Some((a, b)) if a < b && b as usize <= pcm.len() => (b as usize, (b - a) as usize),
            _ => (pcm.len(), 0),
        };
        for i in 0..n {
            let p = (self.at >> 32) as usize;
            let c = &CUBIC[(self.at as u32 >> 24) as usize];
            let y = if p > 0 && p + 2 < end {
                let s = &pcm[p - 1..p + 3];
                (0..4).map(|k| s[k] as i32 * c[k] as i32).sum::<i32>()
            } else {
                // Ai bordi: prima dell'inizio silenzio, dopo la fine il giro ricomincia.
                let at = |q: usize| if q == 0 { 0 } else { pcm.get(if q > end { q - back.max(1) } else { q } - 1).map_or(0, |s| if q > end && back == 0 { 0 } else { *s as i32 }) };
                (0..4).map(|k| at(p + k) * c[k] as i32).sum::<i32>()
            };
            // Q29 in Q19, poi il tono.
            self.low += (((y >> 10) - self.low) as i64 * self.tone as i64 >> 15) as i32;
            let mut both = 0;
            for (k, m) in mix[..2].iter_mut().enumerate() {
                self.gain[k] += self.slope[k];
                let o = (self.low as i64 * self.gain[k] as i64 >> 19) as i32;
                m[i] += o;
                both += o >> 1;
            }
            mix[2][i] += (both >> 7) * self.send;
            self.at += self.step;
            if (self.at >> 32) as usize >= end {
                if back == 0 {
                    self.stage = Stage::Free;
                    return;
                }
                self.at -= (back as u64) << 32;
            }
        }
    }
}

/// Fattore (Q30) che in un passo fa scendere di 60 dB in `us` microsecondi: e^-x, con la serie sotto.
fn fall(us: u32) -> i32 {
    // 6,9078 · STEP / RATE in microsecondi, Q30.
    let x = ((2_302_600_000_000u64 * STEP as u64 / 16 / 1_000_000 << 30) / 1000 / us.max(300) as u64).min(8 << 30);
    let x2 = x * (x >> 15) >> 16;
    let x3 = (x2 >> 15) * (x >> 15);
    ((1u128 << 60) / ((1u128 << 30) + x as u128 + x2 as u128 + x3 as u128 / 6)) as i32
}

/// 2^(c / 1200) in Q32, `c` in 1/256 di centesimo.
fn ratio(c: i32) -> u64 {
    // I dodici semitoni in Q31.
    const SEMI: [u64; 12] = [2147483648, 2275179671, 2410468894, 2553802834, 2705659852, 2866546760, 3037000500, 3217589947, 3408917802, 3611622603, 3826380858, 4053909305];
    let c = c.clamp(-1200 * 256 * 10, 1200 * 256 * 6);
    let (oct, c) = (c.div_euclid(1200 * 256), c.rem_euclid(1200 * 256));
    let x = (c % 25_600) as u64 * 2_480_870 >> 8; // ln 2 / 1200, Q32
    let fine = (1 << 32) + x + (x * x >> 33);
    let r = (SEMI[(c / 25_600) as usize] as u128 * fine as u128 >> 31) as u64;
    if oct >= 0 { r << oct } else { r >> -oct }
}

/// Curva di quarto punto (Catmull-Rom) tra un campione e l'altro: 256 posizioni, Q14.
static CUBIC: [[i16; 4]; 256] = {
    let mut o = [[0i16; 4]; 256];
    let mut i = 0;
    while i < 256 {
        let t = i as i32;
        let (t1, t2, t3) = (t << 16, t * t << 8, t * t * t);
        let c = [2 * t2 - t3 - t1, 3 * t3 - 5 * t2 + (2 << 24), 4 * t2 - 3 * t3 + t1, t3 - t2];
        let mut k = 0;
        while k < 4 {
            o[i][k] = ((c[k] + (1 << 10)) >> 11) as i16;
            k += 1;
        }
        i += 1;
    }
    o
};

/// Una stanza: due diffusori, poi quattro ritardi che si rimescolano tra loro (matrice di Householder)
/// e perdono gli acuti a ogni giro. 1,7 secondi di coda.
struct Room {
    line: [Box<[i32]>; 6],
    at: [usize; 6],
    low: [i32; 4],
}

impl Room {
    const LEN: [usize; 6] = [241, 557, 1433, 1601, 1867, 2053];
    /// Quanto resta a ogni giro (Q16), perché la coda duri uguale in ogni ritardo.
    const KEEP: [i64; 4] = [58049, 57229, 55955, 55081];

    fn new() -> Room {
        Room { line: Self::LEN.map(|n| vec![0; n].into()), at: [0; 6], low: [0; 4] }
    }

    /// Aggiunge a `mix[0]` e `mix[1]` l'ambiente di `mix[2]`.
    #[allow(clippy::needless_range_loop)]
    fn run(&mut self, mix: &mut [[i32; STEP]; 3], n: usize) {
        for i in 0..n {
            let mut x = mix[2][i];
            for k in 0..2 {
                let d = &mut self.line[k][self.at[k]];
                let y = *d - (x >> 1) - (x >> 3);
                *d = x + (y >> 1) + (y >> 3);
                x = y;
            }
            let d: [i32; 4] = core::array::from_fn(|k| self.line[k + 2][self.at[k + 2]]);
            let half = d.iter().sum::<i32>() >> 1;
            for k in 0..4 {
                let l = &mut self.low[k];
                *l += (d[k] - half - *l) * 5 >> 3;
                self.line[k + 2][self.at[k + 2]] = (x >> 1) + (*l as i64 * Self::KEEP[k] >> 16) as i32;
            }
            mix[0][i] += d[0] - d[2];
            mix[1][i] += d[1] - d[3];
            for (a, n) in self.at.iter_mut().zip(Self::LEN) {
                *a = if *a + 1 == n { 0 } else { *a + 1 };
            }
        }
    }
}
