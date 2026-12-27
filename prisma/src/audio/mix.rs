//! Mixer in tempo reale: N tracce (clip audio posizionate al campione e/o una
//! sorgente come uno strumento), ciascuna con effetti in serie, volume,
//! panorama, mute, solo e mandate verso fino a 8 bus ausiliari; bus e master
//! con i propri effetti. Interno in f32 stereo, uscita f32 o i16 con dither
//! TPDF. Volumi, pan e mandate cambiano con rampe lineari di 128 campioni,
//! uguali qualunque sia la lunghezza dei blocchi.
//! Le tracce si aggiungono prima di suonare; `render` non alloca.
use super::dsp::Effect;
use super::fx::Late;
use super::math::{cos, Rng};
use crate::{Error, Pcm, Result};
use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};
use core::f32::consts::FRAC_PI_2;

/// Mandate per traccia.
pub const BUSES: usize = 8;

/// Qualcosa che suona da sé (strumento con la sua parte, generatore...).
pub trait Source: Send {
    /// Somma in `l`/`r` l'audio dei fotogrammi `pos .. pos + l.len()`.
    fn render(&mut self, pos: u64, l: &mut [f32], r: &mut [f32]);
    /// Stop o salto di posizione: tacciono le note.
    fn stop(&mut self) {}
}

/// Una regione audio sulla linea del tempo.
#[derive(Clone)]
pub struct Clip {
    pub pcm: Arc<Pcm>,
    /// Fotogramma di inizio sulla linea del tempo.
    pub start: u64,
    /// Primo fotogramma usato dentro `pcm` e quanti.
    pub offset: u64,
    pub len: u64,
    pub gain: f32,
    /// Dissolvenze in fotogrammi.
    pub fade_in: u64,
    pub fade_out: u64,
}

impl Clip {
    /// Tutto il `pcm` a partire da `start`.
    pub fn new(pcm: Arc<Pcm>, start: u64) -> Clip {
        let len = (pcm.data.len() / pcm.channels.max(1) as usize) as u64;
        Clip { pcm, start, offset: 0, len, gain: 1.0, fade_in: 0, fade_out: 0 }
    }

    /// Somma nel blocco `pos .. pos + l.len()` la parte che vi cade.
    fn mix(&self, pos: u64, l: &mut [f32], r: &mut [f32]) {
        let ch = self.pcm.channels.max(1) as usize;
        let frames = (self.pcm.data.len() / ch) as u64;
        let len = self.len.min(frames.saturating_sub(self.offset));
        let (a, b) = (self.start.max(pos), (self.start + len).min(pos + l.len() as u64));
        let s = 1.0 / 32768.0;
        for f in a..b.max(a) {
            let k = f - self.start;
            let mut g = self.gain * s;
            if k < self.fade_in {
                g *= k as f32 / self.fade_in as f32;
            }
            if len - k <= self.fade_out {
                g *= (len - k) as f32 / self.fade_out as f32;
            }
            let src = &self.pcm.data[(self.offset + k) as usize * ch..][..ch];
            let i = (f - pos) as usize;
            l[i] += src[0] as f32 * g;
            r[i] += src[(ch > 1) as usize] as f32 * g;
        }
    }
}

/// Strumento di livello: picco con caduta (~20 dB/s) e RMS su ~300 ms.
#[derive(Clone, Copy, Debug, Default)]
pub struct Meter {
    pub peak: [f32; 2],
    ms: [f32; 2],
    /// Qualcosa ha superato 0 dBFS (si azzera a mano).
    pub clip: bool,
    fall: f32,
    avg: f32,
}

impl Meter {
    fn new(rate: f32) -> Self {
        Meter { fall: super::math::db(-20.0 / rate), avg: 1.0 - super::math::exp(-1.0 / (0.3 * rate)), ..Default::default() }
    }

    fn update(&mut self, l: &[f32], r: &[f32]) {
        for (c, x) in [l, r].into_iter().enumerate() {
            let (mut p, mut m) = (self.peak[c], self.ms[c]);
            for &v in x {
                p = (p * self.fall).max(v.abs());
                m += (v * v - m) * self.avg;
            }
            self.clip |= p > 1.0;
            (self.peak[c], self.ms[c]) = (p, if m < 1e-20 { 0.0 } else { m });
        }
    }

    pub fn peak_db(&self) -> [f32; 2] {
        self.peak.map(super::math::to_db)
    }

    pub fn rms_db(&self) -> [f32; 2] {
        self.ms.map(|m| 0.5 * super::math::to_db(m))
    }
}

/// Canale stereo con effetti, volume e strumento (comune a tracce, bus e master).
pub struct Strip {
    pub gain: f32,
    pub mute: bool,
    /// Scende a zero in `RAMP` campioni e ci resta: così si cambiano effetti e strumento senza scrocchi.
    pub hush: bool,
    pub fx: Vec<Box<dyn Effect>>,
    pub meter: Meter,
    late: Late,
    /// Da quanti campioni non entra né esce niente: gli effetti di chi tace si saltano.
    quiet: u32,
    /// Traccia esclusa e già scesa a zero: non si calcola.
    idle: bool,
    l: Vec<f32>,
    r: Vec<f32>,
    g: [Ramp; 2],
    /// Il volume che passa prima dell'ultimo effetto.
    ride: Ramp,
}

impl Strip {
    fn new(rate: f32, block: usize) -> Self {
        Strip { gain: 1.0, mute: false, hush: false, fx: Vec::new(), meter: Meter::new(rate), late: Late::default(), quiet: u32::MAX, idle: false, l: vec![0.0; block], r: vec![0.0; block], g: [Ramp::new(f32::NAN); 2], ride: Ramp::new(f32::NAN) }
    }

    /// Non esce niente: è a zero, o non ha ancora suonato.
    pub fn silent(&self) -> bool {
        self.g.iter().all(Ramp::zero)
    }

    /// `ride`: un volume da dare prima dell'ultimo effetto.
    fn effects(&mut self, pos: u64, n: usize, ride: Option<f32>) {
        let (l, r) = (&mut self.l[..n], &mut self.r[..n]);
        let none = |l: &[f32], r: &[f32], x: f32| l.iter().chain(r).all(|v| v.abs() <= x);
        if self.quiet > QUIET && none(l, r, 0.0) {
            return;
        }
        let mut still = none(l, r, 0.0);
        let last = self.fx.len().wrapping_sub(1);
        for (i, e) in self.fx.iter_mut().enumerate() {
            if let Some(g) = ride.filter(|_| i == last) {
                self.ride.set(g);
                l.iter_mut().zip(r.iter_mut()).for_each(|(l, r)| {
                    let g = self.ride.next();
                    (*l, *r) = (*l * g, *r * g);
                });
            }
            e.at(pos);
            e.process(l, r);
        }
        self.late.run(l, r);
        still &= none(l, r, 1e-7);
        self.quiet = if still { self.quiet.saturating_add(n as u32) } else { 0 };
    }

    pub fn delay(&self) -> usize {
        self.fx.iter().map(|e| e.delay()).sum()
    }

    /// Porta il guadagno verso `to` e misura.
    fn fader(&mut self, to: [f32; 2], n: usize) {
        for (g, (x, to)) in self.g.iter_mut().zip([&mut self.l[..n], &mut self.r[..n]].into_iter().zip(to)) {
            g.set(to);
            if g.left == 0 && g.g == 1.0 {
                continue;
            }
            x.iter_mut().for_each(|v| *v *= g.next());
        }
        self.meter.update(&self.l[..n], &self.r[..n]);
    }
}

const RAMP: u32 = 128;
/// Più lungo dell'eco più lenta (32 sedicesimi a 60 battiti, 96 kHz): dopo, una coda non può tornare.
const QUIET: u32 = 800_000;

/// Guadagno che raggiunge il nuovo valore in `RAMP` campioni.
#[derive(Clone, Copy, Debug)]
struct Ramp {
    g: f32,
    to: f32,
    d: f32,
    left: u32,
}

impl Ramp {
    fn new(g: f32) -> Self {
        Ramp { g, to: g, d: 0.0, left: 0 }
    }

    fn zero(&self) -> bool {
        self.left == 0 && (self.g == 0.0 || self.g.is_nan())
    }

    /// La prima volta parte già al suo posto.
    fn set(&mut self, to: f32) {
        if self.g.is_nan() {
            *self = Ramp::new(to);
        } else if to != self.to {
            (self.to, self.d, self.left) = (to, (to - self.g) / RAMP as f32, RAMP);
        }
    }

    #[inline]
    fn next(&mut self) -> f32 {
        if self.left > 0 {
            self.left -= 1;
            self.g = if self.left == 0 { self.to } else { self.g + self.d };
        }
        self.g
    }

    /// `dst += src · g` su due canali.
    fn add(&mut self, to: f32, dst: [&mut [f32]; 2], src: [&[f32]; 2]) {
        self.set(to);
        if self.left == 0 && self.g == 0.0 {
            return;
        }
        let [dl, dr] = dst;
        for (i, (a, b)) in dl.iter_mut().zip(dr.iter_mut()).enumerate() {
            let g = self.next();
            *a += src[0][i] * g;
            *b += src[1][i] * g;
        }
    }
}

/// Pan di bilanciamento: al centro entrambi a 1, agli estremi il lato opposto tace
/// (curva a potenza costante sul lato che cala).
fn pan(p: f32) -> [f32; 2] {
    let p = p.clamp(-1.0, 1.0);
    [cos(p.max(0.0) * FRAC_PI_2), cos((-p).max(0.0) * FRAC_PI_2)]
}

pub struct Track {
    pub strip: Strip,
    /// -1 sinistra .. 1 destra.
    pub pan: f32,
    pub solo: bool,
    pub clips: Vec<Clip>,
    pub source: Option<Box<dyn Source>>,
    /// Livello delle mandate ai bus e se prendono il segnale prima del volume.
    pub sends: [f32; BUSES],
    pub pre: [bool; BUSES],
    sg: [Ramp; BUSES],
}

impl Track {
    /// `block`: quello del mixer in cui andrà.
    pub fn new(rate: f32, block: usize) -> Track {
        Track { strip: Strip::new(rate, block), pan: 0.0, solo: false, clips: Vec::new(), source: None, sends: [0.0; BUSES], pre: [false; BUSES], sg: [Ramp::new(f32::NAN); BUSES] }
    }
}

pub struct Mixer {
    rate: u32,
    block: usize,
    pos: u64,
    pub tracks: Vec<Track>,
    pub buses: Vec<Strip>,
    pub master: Strip,
    rng: Rng,
}

impl Mixer {
    /// `block`: fotogrammi massimi per passo interno (le richieste più lunghe si spezzano).
    pub fn new(rate: u32, block: usize) -> Self {
        let block = block.max(1);
        Mixer { rate, block, pos: 0, tracks: Vec::new(), buses: Vec::new(), master: Strip::new(rate as f32, block), rng: Rng::default() }
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn add_track(&mut self) -> usize {
        self.tracks.push(Track::new(self.rate as f32, self.block));
        self.tracks.len() - 1
    }

    pub fn add_bus(&mut self) -> Result<usize> {
        if self.buses.len() == BUSES {
            return Err(Error::Unsupported);
        }
        self.buses.push(Strip::new(self.rate as f32, self.block));
        Ok(self.buses.len() - 1)
    }

    /// Aggiunge una clip: deve avere la frequenza del mixer (vedi `resample`).
    pub fn add_clip(&mut self, track: usize, c: Clip) -> Result<()> {
        if c.pcm.rate != self.rate || c.pcm.channels == 0 {
            return Err(Error::Unsupported);
        }
        self.tracks.get_mut(track).ok_or(Error::Corrupt)?.clips.push(c);
        Ok(())
    }

    pub fn pos(&self) -> u64 {
        self.pos
    }

    /// Sposta la testina: le sorgenti tacciono, gli effetti tengono le code.
    pub fn seek(&mut self, pos: u64) {
        self.pos = pos;
        for t in self.tracks.iter_mut() {
            if let Some(s) = t.source.as_mut() {
                s.stop();
            }
        }
    }

    /// Mette in pari le tracce quando i loro effetti arrivano tardi, e dice di quanti campioni arriva tardi
    /// tutto il mix. Da richiamare quando cambiano gli effetti; quelli dei bus si suppongono senza ritardo.
    pub fn align(&mut self) -> usize {
        let top = self.tracks.iter().map(|t| t.strip.delay()).max().unwrap_or(0);
        for s in self.tracks.iter_mut().map(|t| &mut t.strip) {
            let n = top - s.delay();
            if s.late.len() != n {
                s.late = Late::new(n);
            }
        }
        top + self.master.delay()
    }

    /// Un passo di `n ≤ block` fotogrammi nel buffer del master.
    fn step(&mut self, n: usize) {
        let Mixer { tracks, buses, master, pos, .. } = self;
        let solo = tracks.iter().any(|t| t.solo);
        for s in buses.iter_mut().chain(core::iter::once(&mut *master)) {
            s.l[..n].fill(0.0);
            s.r[..n].fill(0.0);
        }
        for t in tracks.iter_mut() {
            let s = &mut t.strip;
            let on = !s.mute && (!solo || t.solo);
            let out = !on && s.silent() && t.sg.iter().all(Ramp::zero);
            let (l, r) = (&mut s.l[..n], &mut s.r[..n]);
            l.fill(0.0);
            r.fill(0.0);
            if out {
                if !s.idle {
                    // Al ritorno non deve uscire la coda di allora.
                    s.fx.iter_mut().for_each(|e| e.reset());
                    s.late.reset();
                    t.source.iter_mut().for_each(|s| s.stop());
                    s.idle = true;
                }
                s.meter.update(l, r);
                continue;
            }
            s.idle = false;
            for c in &t.clips {
                c.mix(*pos, l, r);
            }
            if let Some(src) = t.source.as_mut() {
                src.render(*pos, l, r);
            }
            s.effects(*pos, n, None);
            let on = on && !s.hush;
            let to = if on { t.sends } else { [0.0; BUSES] };
            let fader = if on { pan(t.pan).map(|p| p * s.gain) } else { [0.0; 2] };
            for post in [false, true] {
                if post {
                    s.fader(fader, n);
                }
                for (b, bus) in buses.iter_mut().enumerate() {
                    if t.pre[b] != post {
                        t.sg[b].add(to[b], [&mut bus.l[..n], &mut bus.r[..n]], [&s.l[..n], &s.r[..n]]);
                    }
                }
            }
            add(&mut master.l[..n], &s.l[..n]);
            add(&mut master.r[..n], &s.r[..n]);
        }
        for b in buses.iter_mut() {
            b.effects(*pos, n, None);
            let g = if b.mute || b.hush { 0.0 } else { b.gain };
            b.fader([g; 2], n);
            add(&mut master.l[..n], &b.l[..n]);
            add(&mut master.r[..n], &b.r[..n]);
        }
        // Un tetto in fondo è l'ultima cosa: il volume dell'uscita passa prima, se no lo supererebbe.
        let roof = master.fx.last().and_then(|e| e.knobs()).is_some_and(|k| k.id == "limitatore");
        master.effects(*pos, n, roof.then_some(master.gain));
        let g = if master.mute || master.hush { 0.0 } else if roof { 1.0 } else { master.gain };
        master.fader([g; 2], n);
        *pos += n as u64;
    }

    /// Riempie `l` e `r` (stessa lunghezza) e avanza la testina.
    pub fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        for (a, b) in l.chunks_mut(self.block).zip(r.chunks_mut(self.block)) {
            self.step(a.len());
            a.copy_from_slice(&self.master.l[..a.len()]);
            b.copy_from_slice(&self.master.r[..a.len()]);
        }
    }

    /// Stereo interleaved f32.
    pub fn render_f32(&mut self, out: &mut [f32]) {
        for o in out.chunks_mut(self.block * 2) {
            let n = o.len() / 2;
            self.step(n);
            for (i, f) in o.chunks_exact_mut(2).enumerate() {
                f.copy_from_slice(&[self.master.l[i], self.master.r[i]]);
            }
        }
    }

    /// Stereo interleaved i16 con dither TPDF (±1 LSB) e saturazione.
    pub fn render_i16(&mut self, out: &mut [i16]) {
        for o in out.chunks_mut(self.block * 2) {
            let n = o.len() / 2;
            self.step(n);
            for (i, f) in o.chunks_exact_mut(2).enumerate() {
                for (c, s) in f.iter_mut().enumerate() {
                    let x = [self.master.l[i], self.master.r[i]][c] * 32767.0 + 0.5 * (self.rng.f() + self.rng.f());
                    *s = super::math::floor(x + 0.5).clamp(-32768.0, 32767.0) as i16;
                }
            }
        }
    }
}

fn add(dst: &mut [f32], src: &[f32]) {
    dst.iter_mut().zip(src).for_each(|(a, b)| *a += b);
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;
    use super::*;
    use crate::audio::fx::ready;
    use crate::audio::math::sin;
    use core::cell::Cell;
    use std::alloc::{GlobalAlloc, Layout, System};

    /// Conta le allocazioni del thread corrente (i test girano in parallelo).
    struct Count;
    std::thread_local!(static N: Cell<usize> = const { Cell::new(0) });
    unsafe impl GlobalAlloc for Count {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            let _ = N.try_with(|n| n.set(n.get() + 1));
            unsafe { System.alloc(l) }
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            unsafe { System.dealloc(p, l) }
        }
    }
    #[global_allocator]
    static A: Count = Count;

    pub(crate) fn allocs<R>(f: impl FnOnce() -> R) -> (R, usize) {
        let a = N.with(|n| n.get());
        let r = f();
        (r, N.with(|n| n.get()) - a)
    }

    fn pcm(ch: u16, data: Vec<i16>) -> Arc<Pcm> {
        Arc::new(Pcm { rate: 48000, channels: ch, data })
    }

    fn impulse(at: usize, n: usize) -> Arc<Pcm> {
        let mut d = vec![0i16; n];
        d[at] = 16384;
        pcm(1, d)
    }

    fn render(m: &mut Mixer, n: usize, mut g: u32) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        let mut i = 0;
        while i < n {
            g = g.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let k = ((g >> 16) as usize % 700 + 1).min(n - i);
            m.render(&mut l[i..i + k], &mut r[i..i + k]);
            i += k;
        }
        (l, r)
    }

    #[test]
    fn late_effects_stay_in_time() {
        let mut m = Mixer::new(48000, 256);
        for late in [false, true] {
            let t = m.add_track();
            m.add_clip(t, Clip::new(impulse(0, 10), 1000)).unwrap();
            if late {
                m.tracks[t].strip.fx.push(Box::new(ready("limitatore", 48000.0, 120.0, 1.0, &[])));
            }
        }
        let late = m.align();
        let (l, _) = render(&mut m, 4000, 1);
        let hits: Vec<(usize, f32)> = l.iter().copied().enumerate().filter(|(_, v)| v.abs() > 1e-3).collect();
        assert!(late > 0 && hits.len() == 1 && hits[0].0 == 1000 + late && (hits[0].1 - 1.0).abs() < 1e-3, "{late}: {hits:?}");
    }

    #[test]
    fn sample_accurate_clips() {
        let mut m = Mixer::new(48000, 256);
        let t = m.add_track();
        for start in [1000u64, 1001, 4095, 4096, 9999] {
            m.add_clip(t, Clip::new(impulse(3, 10), start)).unwrap();
        }
        for seed in [1, 2, 3] {
            m.seek(0);
            let (l, r) = render(&mut m, 12000, seed);
            let hits: Vec<usize> = l.iter().enumerate().filter(|(_, v)| **v != 0.0).map(|(i, _)| i).collect();
            assert_eq!(hits, [1003, 1004, 4098, 4099, 10002]);
            assert!(hits.iter().all(|&i| l[i] == 0.5 && r[i] == 0.5));
        }
        // Offset, lunghezza e dissolvenze.
        let mut m = Mixer::new(48000, 64);
        let t = m.add_track();
        let mut c = Clip::new(pcm(2, vec![16384; 200]), 10);
        (c.offset, c.len, c.fade_in, c.fade_out) = (20, 50, 10, 10);
        m.add_clip(t, c).unwrap();
        let (l, _) = render(&mut m, 100, 4);
        assert_eq!((l[9], l[10], l[15], l[30], l[55], l[59], l[60]), (0.0, 0.0, 0.25, 0.5, 0.25, 0.05, 0.0));
        assert!(m.add_clip(t, Clip::new(Arc::new(Pcm { rate: 44100, channels: 1, data: vec![0] }), 0)).is_err());
    }

    #[test]
    fn gain_pan_mute_solo() {
        let mut m = Mixer::new(48000, 128);
        let (a, b) = (m.add_track(), m.add_track());
        m.add_clip(a, Clip::new(pcm(1, vec![8192; 48000]), 0)).unwrap();
        m.add_clip(b, Clip::new(pcm(1, vec![-4096; 48000]), 0)).unwrap();
        let last = |m: &mut Mixer| {
            let (l, r) = render(m, 1000, 9);
            (l[999], r[999])
        };
        assert_eq!(last(&mut m), (0.125, 0.125));
        m.tracks[a].pan = -1.0;
        let (l, r) = last(&mut m);
        assert!((l - 0.125).abs() < 1e-6 && (r + 0.125).abs() < 1e-6);
        m.tracks[a].pan = 0.5;
        let (l, _) = last(&mut m);
        assert!((l - (0.25 * (core::f32::consts::FRAC_PI_4).cos() - 0.125)).abs() < 1e-5);
        m.tracks[a].pan = 0.0;
        m.tracks[b].strip.mute = true;
        assert_eq!(last(&mut m), (0.25, 0.25));
        m.tracks[b].strip.mute = false;
        m.tracks[b].solo = true;
        assert_eq!(last(&mut m), (-0.125, -0.125));
        m.tracks[a].solo = true;
        m.tracks[a].strip.gain = 0.5;
        m.master.gain = 2.0;
        assert_eq!(last(&mut m), (0.0, 0.0));
        // Rampa: dopo un cambio di volume il blocco scende per gradi.
        let mut m2 = Mixer::new(48000, 128);
        let t = m2.add_track();
        m2.add_clip(t, Clip::new(pcm(1, vec![16384; 1000]), 0)).unwrap();
        let mut l = vec![0.0; 128];
        let mut r = vec![0.0; 128];
        m2.render(&mut l, &mut r);
        m2.tracks[t].strip.gain = 0.0;
        m2.render(&mut l, &mut r);
        assert!((l[0] - 0.5 * 127.0 / 128.0).abs() < 1e-6 && l[127] == 0.0);
    }

    struct Wait(Late);
    impl Effect for Wait {
        fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
            self.0.run(l, r);
        }
    }

    #[test]
    fn sends_and_buses() {
        let mut m = Mixer::new(48000, 64);
        let t = m.add_track();
        let bus = m.add_bus().unwrap();
        m.add_clip(t, Clip::new(impulse(0, 4), 0)).unwrap();
        m.buses[bus].fx.push(Box::new(Wait(Late::new(480))));
        m.tracks[t].sends[bus] = 0.5;
        m.tracks[t].sg[bus] = Ramp::new(0.5); // nessuna rampa iniziale
        let (l, _) = render(&mut m, 1000, 2);
        assert_eq!(l[0], 0.5);
        assert!((l[480] - 0.25).abs() < 1e-6, "{}", l[480]);
        // Mandata pre-fader: col volume a zero l'eco resta.
        m.seek(0);
        m.buses[bus].fx.clear();
        m.tracks[t].strip.gain = 0.0;
        m.tracks[t].strip.g = [Ramp::new(0.0); 2];
        m.tracks[t].pre[bus] = true;
        let (l, _) = render(&mut m, 100, 3);
        assert_eq!(l[0], 0.25);
        m.tracks[t].strip.mute = true;
        m.seek(0);
        let (l, _) = render(&mut m, 200, 3);
        assert!(l[0].abs() < 0.25 && l[100..].iter().all(|v| *v == 0.0));
        while m.add_bus().is_ok() {}
        assert_eq!(m.buses.len(), BUSES);
    }

    #[test]
    fn meters() {
        let mut m = Mixer::new(48000, 512);
        let t = m.add_track();
        let s: Vec<i16> = (0..48000).map(|i| (32767.0 * sin(core::f32::consts::TAU * 1000.0 * i as f32 / 48000.0)) as i16).collect();
        m.add_clip(t, Clip::new(pcm(1, [&s[..], &s[..]].concat()), 0)).unwrap();
        render(&mut m, 96000, 5);
        let (p, r) = (m.master.meter.peak_db(), m.master.meter.rms_db());
        assert!(p[0].abs() < 0.01 && (r[1] + 3.01).abs() < 0.05, "{p:?} {r:?}");
        assert!(!m.master.meter.clip);
        render(&mut m, 48000, 5); // silenzio: il picco cade di ~20 dB al secondo
        let p = m.master.meter.peak_db()[0];
        assert!((p + 20.0).abs() < 0.5, "{p}");
        m.master.gain = 2.0;
        m.seek(0);
        render(&mut m, 4800, 5);
        assert!(m.master.meter.clip);
    }

    /// Con un limitatore in fondo all'uscita, il suo tetto resta il più alto che esce, anche alzando il volume.
    #[test]
    fn il_tetto_e_l_ultima_cosa() {
        let mut m = Mixer::new(48_000, 256);
        let i = super::super::fx::find("limitatore").unwrap();
        m.master.fx.push(Box::new(super::super::fx::Fx::new(i, 48_000.0)));
        m.master.gain = 4.0;
        let t = m.add_track();
        m.add_clip(t, Clip::new(pcm(2, (0..96_000).map(|i| if i / 2 / 60 % 2 == 0 { 9000 } else { -9000 }).collect()), 0)).unwrap();
        let (mut l, mut r) = (vec![0.0; 40_000], vec![0.0; 40_000]);
        m.render(&mut l, &mut r);
        let top = l.iter().chain(&r).fold(0.0f32, |t, v| t.max(v.abs()));
        assert!((0.6..=0.892).contains(&top), "{top}");
    }

    #[test]
    fn dither() {
        let mut m = Mixer::new(48000, 256);
        let mut out = vec![0i16; 9600];
        m.render_i16(&mut out);
        assert!(out.iter().all(|v| (-1..=1).contains(v)) && out.iter().any(|v| *v != 0));
        let t = m.add_track();
        m.add_clip(t, Clip::new(pcm(1, vec![100; 48000]), 0)).unwrap();
        m.master.gain = 32768.0 / 32767.0;
        m.seek(0);
        m.render_i16(&mut out);
        let mean = out[200..].iter().map(|&v| v as f64).sum::<f64>() / (out.len() - 200) as f64;
        assert!((mean - 100.0).abs() < 0.05, "{mean}");
        m.master.gain = 1000.0;
        m.render_i16(&mut out);
        assert!(out[300..].iter().all(|&v| v == 32767));
        let mut f = vec![0.0f32; 512];
        m.render_f32(&mut f);
        assert!(f.iter().all(|v| *v > 1.0));
    }

    struct Saw(f32);
    impl Source for Saw {
        fn render(&mut self, pos: u64, l: &mut [f32], r: &mut [f32]) {
            for (i, (a, b)) in l.iter_mut().zip(r.iter_mut()).enumerate() {
                let v = ((pos + i as u64) % 100) as f32 / 100.0 * self.0;
                *a += v;
                *b += v;
            }
        }
    }

    #[test]
    fn no_alloc_and_deterministic() {
        let build = || {
            let mut m = Mixer::new(48000, 256);
            for k in 0..8 {
                let t = m.add_track();
                m.add_clip(t, Clip::new(pcm(2, vec![1000 * k as i16; 96000]), k * 1000)).unwrap();
                m.tracks[t].source = Some(Box::new(Saw(0.1)));
                m.tracks[t].strip.fx.push(Box::new(ready("eco", 48000.0, 120.0, 0.3, &[])));
                m.tracks[t].sends[0] = 0.2;
                m.tracks[t].pan = k as f32 / 4.0 - 1.0;
            }
            let b = m.add_bus().unwrap();
            m.buses[b].fx.push(Box::new(ready("riverbero", 48000.0, 120.0, 0.3, &[])));
            m
        };
        let mut m = build();
        let mut out = vec![0i16; 2 * 4800];
        let (_, n) = allocs(|| {
            for _ in 0..10 {
                m.render_i16(&mut out);
            }
        });
        assert_eq!(n, 0);
        let (a, b) = (render(&mut build(), 20000, 1), render(&mut build(), 20000, 77));
        assert!(a == b && a.0.iter().all(|v| v.is_finite()));
    }
}
