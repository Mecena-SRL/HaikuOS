//! Il suono FM del Mega Drive (YM2612): sei voci da quattro oscillatori, DAC e due cronometri.
//! Mancano LFO, detune e SSG-EG.
use crate::HZ;
use alloc::boxed::Box;

/// Campioni al secondo del chip vero (clock del 68000 / 144).
const NATIVE: u64 = 53_267;

#[derive(Clone, Copy, Default, PartialEq)]
enum Fase {
    Attack,
    Decay,
    Sustain,
    #[default]
    Release,
}

#[derive(Clone, Copy, Default)]
struct Op {
    mul: u8,
    tl: u8,
    ks: u8,
    ar: u8,
    dr: u8,
    sr: u8,
    sl: u8,
    rr: u8,
    fase: Fase,
    /// Attenuazione a 14 bit di frazione: 0 forte, 1023 muto.
    att: u32,
    phase: u32,
}

#[derive(Clone, Copy, Default)]
struct Voce {
    op: [Op; 4],
    fnum: u16,
    block: u8,
    algo: u8,
    feedback: u8,
    left_right: bool,
    old: [i32; 2],
}

struct Tabelle {
    sine: [i16; 1024],
    gain: [u16; 1024],
}

pub struct Ym {
    voci: [Voce; 6],
    at: [u8; 2],
    hi: u8,
    /// Frequenze proprie degli oscillatori della voce 3 (modo speciale).
    f3: [(u16, u8); 3],
    mode: u8,
    dac: i32,
    dac_on: bool,
    timer_a: u16,
    timer_b: u8,
    count: [u32; 2],
    status: u8,
    t: Box<Tabelle>,
}

/// Seno per serie di Taylor: non c'è una libreria matematica.
fn sin(x: f32) -> f32 {
    let x2 = x * x;
    x * (1.0 - x2 / 6.0 * (1.0 - x2 / 20.0 * (1.0 - x2 / 42.0 * (1.0 - x2 / 72.0))))
}

impl Default for Ym {
    fn default() -> Ym {
        let mut t = Box::new(Tabelle { sine: [0; 1024], gain: [0; 1024] });
        for i in 0..256 {
            let s = (sin((i as f32 + 0.5) * core::f32::consts::PI / 512.0) * 8191.0) as i16;
            (t.sine[i], t.sine[511 - i], t.sine[512 + i], t.sine[1023 - i]) = (s, s, -s, -s);
        }
        let mut g = 65535.0f32;
        for v in t.gain.iter_mut() {
            *v = g as u16;
            g *= 0.989_228; // 2^(-1/64): 0,094 dB
        }
        let mut voci = [Voce::default(); 6];
        for v in &mut voci {
            v.left_right = true;
            for o in &mut v.op {
                o.att = 1023 << 14;
            }
        }
        Ym { voci, at: [0; 2], hi: 0, f3: [(0, 0); 3], mode: 0, dac: 0, dac_on: false, timer_a: 0, timer_b: 0, count: [0; 2], status: 0, t }
    }
}

impl Ym {
    pub fn status(&self) -> u8 {
        self.status
    }

    /// Porte 0-3: indirizzo e dato delle due metà.
    pub fn write(&mut self, port: u16, v: u8) {
        let half = (port >> 1 & 1) as usize;
        if port & 1 == 0 {
            self.at[half] = v;
            return;
        }
        let r = self.at[half];
        if r < 0x30 {
            if half == 0 {
                self.global(r, v);
            }
            return;
        }
        let ch = (r & 3) as usize;
        if ch == 3 {
            return;
        }
        let n = ch + half * 3;
        if r < 0xa0 {
            // Nei registri gli oscillatori sono in ordine 1, 3, 2, 4.
            let o = &mut self.voci[n].op[[0, 2, 1, 3][(r >> 2 & 3) as usize]];
            match r >> 4 {
                3 => o.mul = v & 15,
                4 => o.tl = v & 127,
                5 => (o.ks, o.ar) = (v >> 6, v & 31),
                6 => o.dr = v & 31,
                7 => o.sr = v & 31,
                8 => (o.sl, o.rr) = (v >> 4, v & 15),
                _ => {}
            }
            return;
        }
        match r & 0xfc {
            0xa4 | 0xac => self.hi = v & 0x3f,
            0xa0 => {
                self.voci[n].fnum = (self.hi as u16 & 7) << 8 | v as u16;
                self.voci[n].block = self.hi >> 3;
            }
            0xa8 if half == 0 => self.f3[[2, 0, 1][ch]] = ((self.hi as u16 & 7) << 8 | v as u16, self.hi >> 3),
            0xb0 => (self.voci[n].algo, self.voci[n].feedback) = (v & 7, v >> 3 & 7),
            0xb4 => self.voci[n].left_right = v & 0xc0 != 0,
            _ => {}
        }
    }

    fn global(&mut self, r: u8, v: u8) {
        match r {
            0x24 => self.timer_a = self.timer_a & 3 | (v as u16) << 2,
            0x25 => self.timer_a = self.timer_a & !3 | v as u16 & 3,
            0x26 => self.timer_b = v,
            0x27 => {
                for i in 0..2 {
                    if v & (1 << i) != 0 && self.mode & (1 << i) == 0 {
                        self.count[i] = 0;
                    }
                }
                self.status &= !(v >> 4 & 3);
                self.mode = v;
            }
            0x28 => {
                if v & 3 == 3 {
                    return;
                }
                let n = (v & 3) as usize + if v & 4 != 0 { 3 } else { 0 };
                for (i, o) in self.voci[n].op.iter_mut().enumerate() {
                    let on = v & (0x10 << i) != 0;
                    if on && o.fase == Fase::Release {
                        o.fase = Fase::Attack;
                        o.phase = 0;
                    } else if !on {
                        o.fase = Fase::Release;
                    }
                }
            }
            0x2a => self.dac = (v as i32 - 128) << 6,
            0x2b => self.dac_on = v & 0x80 != 0,
            _ => {}
        }
    }

    /// Manda avanti i cronometri di `n` campioni del chip (a 8 bit di frazione).
    pub fn timers(&mut self, n: u32) {
        let period = [(1024 - self.timer_a as u32) << 8, (256 - self.timer_b as u32) << 12];
        for i in 0..2 {
            if self.mode & (1 << i) != 0 {
                self.count[i] += n;
                while self.count[i] >= period[i] {
                    self.count[i] -= period[i];
                    self.status |= (self.mode >> 2 & 1 << i) as u8;
                }
            }
        }
    }

    /// Un campione alla frequenza `HZ`.
    pub fn sample(&mut self) -> i32 {
        const PHASE: u64 = (NATIVE << 16) / HZ as u64;
        // L'inviluppo del chip avanza ogni tre campioni.
        const EG: u64 = PHASE / 3;
        let mut sum = 0;
        for n in 0..6 {
            let special = n == 2 && self.mode & 0xc0 != 0;
            let f3 = self.f3;
            let v = &mut self.voci[n];
            let mut out = [0i32; 4];
            let kc = |fnum: u16, block: u8| {
                let f = fnum >> 7;
                (block << 2) | match f {
                    0..=6 => 0,
                    7 => 1,
                    8..=10 => 2,
                    _ => 3,
                }
            };
            for (i, o) in v.op.iter_mut().enumerate() {
                let (fnum, block) = if special && i < 3 { f3[i] } else { (v.fnum, v.block) };
                let rate = match o.fase {
                    Fase::Attack => o.ar,
                    Fase::Decay => o.dr,
                    Fase::Sustain => o.sr,
                    Fase::Release => o.rr * 2 + 1,
                };
                if rate != 0 {
                    let r = (rate as u32 * 2 + (kc(fnum, block) >> (3 - o.ks)) as u32).min(63);
                    let inc = (((4 + (r & 3) as u64) << (r >> 2)) * EG >> 16) as u32;
                    if o.fase == Fase::Attack {
                        let step = ((o.att >> 18) + 1).saturating_mul(inc);
                        o.att = if r >= 62 { 0 } else { o.att.saturating_sub(step) };
                    } else {
                        o.att = (o.att + inc).min(1023 << 14);
                    }
                }
                let sl = if o.sl == 15 { 992 } else { o.sl as u32 * 32 };
                if o.fase == Fase::Attack && o.att == 0 {
                    o.fase = Fase::Decay;
                }
                if o.fase == Fase::Decay && o.att >> 14 >= sl {
                    o.fase = Fase::Sustain;
                }
                let base = ((fnum as u64) << block) >> 1;
                let base = if o.mul == 0 { base / 2 } else { base * o.mul as u64 };
                o.phase = o.phase.wrapping_add((base * PHASE >> 16) as u32);
            }
            let ops = &v.op;
            let t = &self.t;
            let run = |i: usize, m: i32| -> i32 {
                let o = &ops[i];
                let att = (o.att >> 14) + (o.tl as u32) * 8;
                if att >= 832 {
                    return 0;
                }
                let p = (o.phase >> 10).wrapping_add(m as u32) & 1023;
                t.sine[p as usize] as i32 * t.gain[att as usize] as i32 >> 16
            };
            let fb = if v.feedback == 0 { 0 } else { (v.old[0] + v.old[1]) >> (10 - v.feedback) };
            out[0] = run(0, fb);
            v.old = [out[0], v.old[0]];
            let a = out[0];
            let s = match v.algo {
                0 => run(3, run(2, run(1, a >> 1) >> 1) >> 1),
                1 => run(3, run(2, (a + run(1, 0)) >> 1) >> 1),
                2 => run(3, (a + run(2, run(1, 0) >> 1)) >> 1),
                3 => run(3, (run(1, a >> 1) + run(2, 0)) >> 1),
                4 => run(1, a >> 1) + run(3, run(2, 0) >> 1),
                5 => run(1, a >> 1) + run(2, a >> 1) + run(3, a >> 1),
                6 => run(1, a >> 1) + run(2, 0) + run(3, 0),
                _ => a + run(1, 0) + run(2, 0) + run(3, 0),
            };
            if v.left_right {
                sum += if n == 5 && self.dac_on { self.dac } else { s.clamp(-8192, 8191) };
            }
        }
        sum
    }
}
