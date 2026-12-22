//! Chi suona il brano. Non prepara niente: riceve ogni modifica già fatta (`Change`) e la mette fra un blocco e
//! l'altro, abbassando per un attimo solo le tracce a cui cambia lo strumento o il giro degli effetti.
use super::{Song, TPQ};
use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};
use core::mem::swap;
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use prisma::audio::dsp::Effect;
use prisma::audio::math::fract;
use prisma::audio::mix::{Clip, Mixer, Source, Strip, Track};
use prisma::audio::synth::Part;

pub const BLOCK: usize = 256;

type Chain = Vec<Box<dyn Effect>>;

/// Coda di note dal vivo (tastiera musicale) verso una traccia: un produttore (l'app) e un
/// consumatore (la sorgente nel mixer), senza blocchi.
pub struct Keys {
    q: [AtomicU32; 64],
    w: AtomicUsize,
    r: AtomicUsize,
}

impl Default for Keys {
    fn default() -> Keys {
        Keys { q: core::array::from_fn(|_| AtomicU32::new(0)), w: AtomicUsize::new(0), r: AtomicUsize::new(0) }
    }
}

impl Keys {
    pub fn push(&self, ev: u32) {
        let w = self.w.load(Ordering::Relaxed);
        if w.wrapping_sub(self.r.load(Ordering::Acquire)) < 64 {
            self.q[w % 64].store(ev, Ordering::Relaxed);
            self.w.store(w.wrapping_add(1), Ordering::Release);
        }
    }
    fn pop(&self) -> Option<u32> {
        let r = self.r.load(Ordering::Relaxed);
        (r != self.w.load(Ordering::Acquire)).then(|| {
            let v = self.q[r % 64].load(Ordering::Relaxed);
            self.r.store(r.wrapping_add(1), Ordering::Release);
            v
        })
    }
}

/// Sorgente di una traccia: la sua parte, e sullo stesso strumento le note suonate dal vivo.
pub struct Lane {
    pub part: Part,
    pub keys: Arc<Keys>,
}

impl Source for Lane {
    fn render(&mut self, pos: u64, l: &mut [f32], r: &mut [f32]) {
        while let Some(e) = self.keys.pop() {
            let (key, vel) = ((e >> 8) as u8, e as u8);
            if vel > 0 { self.part.inst.note_on(key, vel) } else { self.part.inst.note_off(key) }
        }
        self.part.render(pos, l, r);
    }
    fn stop(&mut self) {
        self.part.stop();
    }
}

/// Volume, panorama, muto, solo e mandate (riverbero, eco) di una traccia.
pub struct Fader {
    pub gain: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    pub sends: [f32; 2],
}

#[derive(Clone, Copy)]
pub enum Place {
    Track(usize),
    Echo,
    Master,
}

/// Una modifica pronta. Chi disegna la prepara con calma, chi suona scambia i pezzi: alla fine qui dentro c'è ciò che
/// il motore ha lasciato, da buttare.
#[derive(Default)]
pub struct Change {
    /// Se le tracce cambiano numero o posto: da dove viene ognuna, e altrettante tracce vuote.
    pub moves: Option<(Vec<Option<usize>>, Vec<Track>)>,
    pub faders: Vec<Fader>,
    /// Automazione di ogni traccia: fotogramma, volume, panorama.
    pub auto: Vec<Vec<(u64, f32, f32)>>,
    /// Volume del master e la sua automazione.
    pub master: (f32, Vec<(u64, f32)>),
    pub chains: Vec<(Place, Chain)>,
    pub parts: Vec<(usize, Option<Box<dyn Source>>, Vec<Clip>)>,
    /// Ciclo in fotogrammi.
    pub cycle: Option<(u64, u64)>,
    pub click: bool,
}

impl Change {
    /// Dov'è adesso la traccia che sarà la `i`.
    fn now(&self, i: usize) -> Option<usize> {
        self.moves.as_ref().map_or(Some(i), |m| m.0[i])
    }
}

/// Basta girare i valori di `a` per farne `b`.
fn alike(a: &dyn Effect, b: &dyn Effect) -> bool {
    matches!((a.knobs(), b.knobs()), (Some(a), Some(b)) if (a.id, a.shape) == (b.id, b.shape))
}

/// Mette la catena nuova; gli effetti che c'erano già restano, con le loro code, e girano i valori.
fn graft(old: &mut Chain, new: &mut Chain) {
    let mut k = 0;
    for n in new.iter_mut() {
        if let Some(j) = (k..old.len()).find(|&j| alike(&*old[j], &**n)) {
            if let Some(to) = n.knobs() {
                old[j].turn(&to);
            }
            swap(&mut old[j], n);
            k = j + 1;
        }
    }
    swap(old, new);
}

pub struct Deck {
    mix: Mixer,
    /// Di quanti fotogrammi il suono arriva dopo la testina, per gli effetti che guardano avanti.
    pub late: u64,
    /// Un battito in fotogrammi, e quanti in una battuta.
    beat: u64,
    beats: u64,
    /// La modifica in arrivo: aspetta che le tracce che tocca siano scese a zero.
    next: Option<Change>,
    auto: Vec<Vec<(u64, f32, f32)>>,
    master: (f32, Vec<(u64, f32)>),
    cycle: Option<(u64, u64)>,
    click: bool,
    /// Fotogrammi di conteggio che restano prima di partire.
    count: u64,
    l: Vec<f32>,
    r: Vec<f32>,
    /// Ultimo battito suonato dal metronomo, tono e fase del clic.
    tick: (u64, u32, f32),
}

impl Deck {
    pub fn new(song: &Song, rate: u32, hall: Box<dyn Effect>) -> Deck {
        let mut mix = Mixer::new(rate, BLOCK);
        // bus 0: riverbero, bus 1: eco
        let _ = (mix.add_bus(), mix.add_bus());
        mix.buses[0].fx.push(hall);
        mix.buses[0].gain = 2.0;
        let beat = song.beat() as u64 * rate as u64 * 60 / (song.bpm.max(1) as u64 * TPQ as u64);
        Deck { mix, late: 0, beat: beat.max(1), beats: song.sig.0.max(1) as u64, next: None, auto: Vec::new(), master: (1.0, Vec::new()), cycle: None, click: false, count: 0, l: vec![0.0; BLOCK], r: vec![0.0; BLOCK], tick: (u64::MAX, 0, 0.0) }
    }

    pub fn pos(&self) -> u64 {
        self.mix.pos()
    }
    pub fn seek(&mut self, pos: u64) {
        self.mix.seek(pos);
    }
    pub fn count_in(&mut self) {
        self.count = self.beat * self.beats;
    }
    pub fn counting(&self) -> bool {
        self.count > 0
    }
    pub fn meters(&self) -> (Vec<[f32; 2]>, [f32; 2]) {
        (self.mix.tracks.iter().map(|t| t.strip.meter.peak_db()).collect(), self.mix.master.meter.peak_db())
    }

    fn strips(&mut self) -> impl Iterator<Item = &mut Strip> {
        let Mixer { tracks, buses, master, .. } = &mut self.mix;
        tracks.iter_mut().map(|t| &mut t.strip).chain(buses).chain([master])
    }

    fn strip(&mut self, p: Place) -> &mut Strip {
        match p {
            Place::Track(i) => &mut self.mix.tracks[i].strip,
            Place::Echo => &mut self.mix.buses[1],
            Place::Master => &mut self.mix.master,
        }
    }

    /// Prende una modifica: subito, se c'è solo da girare; se no appena ciò che cambia è sceso a zero.
    pub fn take(&mut self, c: Change) {
        if let Some(c) = self.next.take() {
            self.apply(c);
        }
        // Se cambia il ritardo di tutto il brano, le tracce si rimettono in pari insieme.
        let mut shift = false;
        if let Some((from, _)) = &c.moves {
            for (k, t) in self.mix.tracks.iter_mut().enumerate() {
                if !from.contains(&Some(k)) {
                    t.strip.hush = true;
                    shift |= t.strip.delay() > 0;
                }
            }
        }
        for k in c.parts.iter().filter_map(|p| c.now(p.0)) {
            self.mix.tracks[k].strip.hush = true;
        }
        for (p, new) in &c.chains {
            let late: usize = new.iter().map(|e| e.delay()).sum();
            let place = if let Place::Track(i) = p { c.now(*i).map(Place::Track) } else { Some(*p) };
            let Some(place) = place else {
                shift |= late > 0;
                continue;
            };
            let s = self.strip(place);
            s.hush |= s.fx.len() != new.len() || s.fx.iter().zip(new).any(|(a, b)| !alike(&**a, &**b));
            shift |= s.delay() != late;
        }
        if shift {
            self.strips().for_each(|s| s.hush = true);
        }
        self.next = Some(c);
        self.settle();
    }

    /// Se chi deve cambiare tace, cambia.
    fn settle(&mut self) {
        if self.next.is_some() && self.strips().all(|s| !s.hush || s.silent()) {
            if let Some(c) = self.next.take() {
                self.apply(c);
            }
        }
    }

    fn apply(&mut self, mut c: Change) {
        if let Some((from, new)) = &mut c.moves {
            for (t, k) in new.iter_mut().zip(from) {
                if let Some(k) = k {
                    swap(t, &mut self.mix.tracks[*k]);
                }
            }
            swap(new, &mut self.mix.tracks);
        }
        for (i, source, clips) in &mut c.parts {
            let t = &mut self.mix.tracks[*i];
            swap(&mut t.source, source);
            swap(&mut t.clips, clips);
        }
        for (p, new) in &mut c.chains {
            graft(&mut self.strip(*p).fx, new);
        }
        for (t, f) in self.mix.tracks.iter_mut().zip(&c.faders) {
            (t.strip.gain, t.pan, t.strip.mute, t.solo) = (f.gain, f.pan, f.mute, f.solo);
            t.sends[..2].copy_from_slice(&f.sends);
        }
        swap(&mut self.auto, &mut c.auto);
        swap(&mut self.master, &mut c.master);
        self.mix.master.gain = self.master.0;
        (self.cycle, self.click) = (c.cycle, c.click);
        self.late = self.mix.align() as u64;
        self.strips().for_each(|s| s.hush = false);
    }

    /// Riempie `out` (L,R interlacciati, i16) e avanza la testina.
    /// Fine ciclo e fine conteggio accorciano il blocco e si riparte da lì, senza buchi.
    pub fn render(&mut self, mut o: &mut [i16]) {
        while o.len() >= 2 {
            self.settle();
            let mut n = (o.len() / 2).min(BLOCK);
            let pos = self.mix.pos();
            if self.count > 0 {
                // conteggio: solo il metronomo, la testina sta ferma
                n = n.min(self.count as usize);
                self.l[..n].fill(0.0);
                self.r[..n].fill(0.0);
                self.clicks(self.beat * self.beats - self.count, n, true);
                self.count -= n as u64;
            } else {
                if let Some((a, b)) = self.cycle {
                    if pos >= b {
                        self.mix.seek(a);
                    }
                    let pos = self.mix.pos();
                    if pos < b {
                        n = n.min((b - pos) as usize);
                    }
                }
                self.automate(self.mix.pos().saturating_sub(self.late));
                let p = self.mix.pos();
                self.mix.render(&mut self.l[..n], &mut self.r[..n]);
                if self.click {
                    self.clicks(p, n, false);
                }
            }
            for i in 0..n {
                o[2 * i] = (self.l[i] * 32767.0).clamp(-32767.0, 32767.0) as i16;
                o[2 * i + 1] = (self.r[i] * 32767.0).clamp(-32767.0, 32767.0) as i16;
            }
            o = &mut o[2 * n..];
        }
    }

    /// Volume e pan delle tracce automatizzate all'inizio del blocco (il mixer fa le rampe).
    fn automate(&mut self, pos: u64) {
        let at = |pts: &[(u64, f32, f32)]| {
            let i = pts.partition_point(|p| p.0 <= pos);
            match (pts.get(i.wrapping_sub(1)), pts.get(i)) {
                (Some(a), Some(b)) => {
                    let t = (pos - a.0) as f32 / (b.0 - a.0).max(1) as f32;
                    (a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t)
                }
                (Some(p), None) | (None, Some(p)) => (p.1, p.2),
                _ => (1.0, 0.0),
            }
        };
        for (t, pts) in self.mix.tracks.iter_mut().zip(&self.auto).filter(|(_, p)| !p.is_empty()) {
            (t.strip.gain, t.pan) = at(pts);
        }
        let m = &self.master.1;
        let i = m.partition_point(|p| p.0 <= pos);
        self.mix.master.gain = match (m.get(i.wrapping_sub(1)), m.get(i)) {
            (Some(a), Some(b)) => a.1 + (b.1 - a.1) * (pos - a.0) as f32 / (b.0 - a.0).max(1) as f32,
            (Some(p), None) | (None, Some(p)) => p.1,
            _ => self.master.0,
        };
    }

    /// Metronomo: un "tic" breve sui battiti, più acuto sul primo della battuta.
    fn clicks(&mut self, pos: u64, n: usize, counting: bool) {
        let rate = self.mix.rate();
        let len = rate as u64 / 40;
        for i in 0..n {
            let Some(f) = (pos + i as u64).checked_sub(self.late) else { continue };
            let (b, k) = (f / self.beat, f % self.beat);
            if k >= len {
                continue;
            }
            if self.tick.0 != b {
                self.tick = (b, if b % self.beats == 0 { 1760 } else { 1320 }, 0.0);
            }
            let env = 1.0 - k as f32 / len as f32;
            self.tick.2 = fract(self.tick.2 + self.tick.1 as f32 / rate as f32);
            let s = if self.tick.2 < 0.5 { 0.25 } else { -0.25 } * env * env * if counting { 1.2 } else { 1.0 };
            self.l[i] += s;
            self.r[i] += s;
        }
    }
}
