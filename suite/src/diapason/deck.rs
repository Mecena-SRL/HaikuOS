//! Chi suona il brano. Non prepara niente: riceve ogni modifica già fatta (`Change`) e la mette fra un blocco e
//! l'altro, abbassando per un attimo solo le tracce a cui cambia lo strumento o il giro degli effetti.
use super::{Song, TPQ};
use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};
use core::cell::UnsafeCell;
use core::mem::swap;
use core::sync::atomic::{AtomicUsize, Ordering};
use prisma::audio::dsp::{Effect, Probe};
use prisma::audio::math::fract;
use prisma::audio::mix::{Clip, Mixer, Source, Strip, Track};
use prisma::audio::synth::Part;

pub const BLOCK: usize = 256;

type Chain = Vec<Box<dyn Effect>>;

/// Coda a senso unico fra due processori, senza attese: uno solo mette, uno solo prende.
pub struct Queue<T> {
    q: Box<[UnsafeCell<Option<T>>]>,
    w: AtomicUsize,
    r: AtomicUsize,
}

// SAFETY: una casella è di chi mette finché non alza `w`, poi di chi prende finché non alza `r`.
unsafe impl<T: Send> Sync for Queue<T> {}

impl<T> Queue<T> {
    pub fn new(n: usize) -> Queue<T> {
        Queue { q: (0..n).map(|_| UnsafeCell::new(None)).collect(), w: AtomicUsize::new(0), r: AtomicUsize::new(0) }
    }

    pub fn room(&self) -> usize {
        self.q.len() - self.w.load(Ordering::Acquire).wrapping_sub(self.r.load(Ordering::Acquire))
    }

    /// Se non c'è posto, `v` torna indietro.
    pub fn push(&self, v: T) -> Option<T> {
        if self.room() == 0 {
            return Some(v);
        }
        let w = self.w.load(Ordering::Relaxed);
        // SAFETY: c'è posto, quindi chi prende ha già lasciato questa casella.
        unsafe { *self.q[w % self.q.len()].get() = Some(v) };
        self.w.store(w.wrapping_add(1), Ordering::Release);
        None
    }

    pub fn pop(&self) -> Option<T> {
        let r = self.r.load(Ordering::Relaxed);
        if r == self.w.load(Ordering::Acquire) {
            return None;
        }
        // SAFETY: `w` è già oltre: chi mette ha finito con questa casella.
        let v = unsafe { (*self.q[r % self.q.len()].get()).take() };
        self.r.store(r.wrapping_add(1), Ordering::Release);
        v
    }
}

/// Note dal vivo (tastiera musicale) verso una traccia: tasto << 8 | intensità, 0 per lasciarlo.
pub type Keys = Queue<u32>;
/// Il pedale al posto del tasto: con intensità è giù.
pub const PEDAL: u32 = 1 << 16;

/// Sorgente di una traccia: la sua parte, e sullo stesso strumento le note suonate dal vivo.
pub struct Lane {
    pub part: Part,
    pub keys: Arc<Keys>,
}

impl Source for Lane {
    fn render(&mut self, pos: u64, l: &mut [f32], r: &mut [f32]) {
        while let Some(e) = self.keys.pop() {
            let (key, vel) = ((e >> 8) as u8, e as u8);
            if e & PEDAL != 0 { self.part.inst.pedal(vel > 0) } else if vel > 0 { self.part.inst.note_on(key, vel) } else { self.part.inst.note_off(key) }
        }
        self.part.render(pos, l, r);
    }
    fn stop(&mut self) {
        self.part.stop();
    }
}

/// Ciò che entra adesso dal microfono, un fotogramma per volta.
pub type Mic = Queue<[f32; 2]>;

/// Il microfono e la tastiera di chi suona dal vivo.
pub type Hands = (Arc<Mic>, Arc<Keys>);

pub struct Ears(pub Arc<Mic>);

impl Source for Ears {
    fn render(&mut self, _: u64, l: &mut [f32], r: &mut [f32]) {
        for (l, r) in l.iter_mut().zip(r) {
            let [a, b] = self.0.pop().unwrap_or_default();
            (*l, *r) = (*l + a, *r + b);
        }
    }
    fn stop(&mut self) {}
}

/// Volume, panorama, muto, solo e mandate (riverbero, eco) di una traccia.
pub struct Fader {
    pub gain: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    pub sends: [f32; 2],
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    Track(usize),
    Bus(usize),
    Master,
}

/// L'effetto guardato: dove sta, quanti lo seguono nella catena, che cosa far sentire.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Watch {
    pub place: Place,
    pub after: usize,
    pub hear: u8,
    pub even: bool,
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
    /// Volume e muto di sala ed eco.
    pub buses: [(f32, bool); 2],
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
    pub(super) mix: Mixer,
    bpm: u32,
    /// Di quanti fotogrammi il suono arriva dopo la testina, per gli effetti che guardano avanti.
    pub late: u64,
    /// Un battito in fotogrammi, e quanti in una battuta.
    beat: u64,
    beats: u64,
    /// La modifica in arrivo: aspetta che le tracce che tocca siano scese a zero.
    next: Option<Box<Change>>,
    /// Quelle già messe, con ciò che il motore ha lasciato: le butta chi non ha fretta.
    pub spent: Vec<Box<Change>>,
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
    pub fn new(song: &Song, rate: u32) -> Deck {
        let mut mix = Mixer::new(rate, BLOCK);
        // bus 0: riverbero, bus 1: eco
        let _ = (mix.add_bus(), mix.add_bus());
        let beat = song.beat() as u64 * rate as u64 * 60 / (song.bpm.max(1) as u64 * TPQ as u64);
        Deck { mix, bpm: song.bpm.max(1), late: 0, beat: beat.max(1), beats: song.sig.0.max(1) as u64, next: None, spent: Vec::with_capacity(8), auto: Vec::new(), master: (1.0, Vec::new()), cycle: None, click: false, count: 0, l: vec![0.0; BLOCK], r: vec![0.0; BLOCK], tick: (u64::MAX, 0, 0.0) }
    }

    /// La testina, in tick.
    pub fn tick(&self) -> u32 {
        (self.mix.pos() * self.bpm as u64 * TPQ as u64 / (self.mix.rate() as u64 * 60)) as u32
    }
    pub fn seek(&mut self, tick: u32) {
        self.count = 0;
        self.mix.seek(super::sound::frames(self.bpm, self.mix.rate(), tick));
    }
    pub fn count_in(&mut self) {
        self.count = self.beat * self.beats;
    }
    pub fn counting(&self) -> bool {
        self.count > 0
    }
    /// I picchi di ogni traccia e dell'uscita, in decibel.
    /// L'effetto guardato, se c'è ancora.
    pub(super) fn watched(&mut self, w: Watch) -> Option<&mut Box<dyn Effect>> {
        if let Place::Track(i) = w.place {
            self.mix.tracks.get(i)?;
        }
        self.strip(w.place).fx.iter_mut().rev().nth(w.after)
    }

    pub fn meters(&self) -> (impl Iterator<Item = [f32; 2]> + '_, [f32; 2]) {
        (self.mix.tracks.iter().map(|t| t.strip.meter.peak_db()), self.mix.master.meter.peak_db())
    }

    pub fn bus_meters(&self) -> [[f32; 2]; 2] {
        core::array::from_fn(|b| self.mix.buses[b].meter.peak_db())
    }

    fn strips(&mut self) -> impl Iterator<Item = &mut Strip> {
        let Mixer { tracks, buses, master, .. } = &mut self.mix;
        tracks.iter_mut().map(|t| &mut t.strip).chain(buses).chain([master])
    }

    fn strip(&mut self, p: Place) -> &mut Strip {
        match p {
            Place::Track(i) => &mut self.mix.tracks[i].strip,
            Place::Bus(b) => &mut self.mix.buses[b],
            Place::Master => &mut self.mix.master,
        }
    }

    /// Prende una modifica: subito, se c'è solo da girare; se no appena ciò che cambia è sceso a zero.
    pub fn take(&mut self, c: Box<Change>) {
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

    fn apply(&mut self, mut c: Box<Change>) {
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
        for (s, b) in self.mix.buses.iter_mut().zip(c.buses) {
            (s.gain, s.mute) = b;
        }
        swap(&mut self.auto, &mut c.auto);
        swap(&mut self.master, &mut c.master);
        self.mix.master.gain = self.master.0;
        (self.cycle, self.click) = (c.cycle, c.click);
        self.late = self.mix.align() as u64;
        self.strips().for_each(|s| s.hush = false);
        self.spent.push(c);
    }

    /// Il prossimo blocco in `l` e `r`, al massimo `n` fotogrammi: dice quanti. Fine ciclo e fine conteggio lo
    /// accorciano, e si riparte da lì senza buchi.
    fn block(&mut self, n: usize) -> usize {
        self.settle();
        let mut n = n.min(BLOCK);
        if self.count > 0 {
            // conteggio: solo il metronomo, la testina sta ferma
            n = n.min(self.count as usize);
            self.l[..n].fill(0.0);
            self.r[..n].fill(0.0);
            self.clicks(self.beat * self.beats - self.count, n, true);
            self.count -= n as u64;
            return n;
        }
        if let Some((a, b)) = self.cycle {
            if self.mix.pos() >= b {
                self.mix.seek(a);
            }
            let pos = self.mix.pos();
            if pos < b {
                n = n.min((b - pos) as usize);
            }
        }
        let p = self.mix.pos();
        self.automate(p.saturating_sub(self.late));
        self.mix.render(&mut self.l[..n], &mut self.r[..n]);
        if self.click {
            self.clicks(p, n, false);
        }
        n
    }

    /// Riempie `out` (L e R alternati) e avanza la testina; `to` porta un campione da ±1 a ciò che vuole chi ascolta.
    pub fn render<T>(&mut self, mut out: &mut [T], to: impl Fn(f32) -> T) {
        while out.len() >= 2 {
            let n = self.block(out.len() / 2);
            for (o, (l, r)) in out.chunks_exact_mut(2).zip(self.l[..n].iter().zip(&self.r[..n])) {
                (o[0], o[1]) = (to(*l), to(*r));
            }
            out = &mut out[2 * n..];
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

// ---------------------------------------------------------------- su un altro processore

/// Che cosa c'è in un pezzo di suono già calcolato.
#[derive(Default)]
pub struct Mark {
    /// Il suo primo fotogramma, contando da quando si è partiti.
    pub at: u64,
    pub tick: u32,
    pub tracks: Vec<[f32; 2]>,
    pub master: [f32; 2],
    /// I picchi di sala ed eco.
    pub bus: [[f32; 2]; 2],
    pub probe: Option<Probe>,
}

/// Che cosa viaggia fra chi disegna e chi suona. Chi suona non chiede né libera memoria: rimanda tutto indietro.
pub enum Order {
    Change(Box<Change>),
    /// Un motore nuovo, che continua dal tick a cui è arrivato il vecchio.
    Deck(Box<Deck>),
    Seek(u32),
    /// Prima di partire, una battuta di conteggio.
    Count,
    Watch(Option<Watch>),
    /// Verso chi suona è un foglio in bianco.
    Mark(Box<Mark>),
}

pub struct Wire {
    pub to: Queue<Order>,
    pub back: Queue<Order>,
}

/// Quanti pezzi di suono si possono calcolare in anticipo sapendo ancora che cosa c'è dentro.
pub const MARKS: usize = 64;

impl Wire {
    pub fn new() -> Arc<Wire> {
        Arc::new(Wire { to: Queue::new(MARKS + 32), back: Queue::new(MARKS + 32) })
    }
}

/// Il motore dalla parte di chi suona, su un processore suo: `fill` si chiama quando la scheda ha fame.
pub struct Stage {
    pub deck: Box<Deck>,
    pub wire: Arc<Wire>,
    pub at: u64,
    pub blank: Vec<Box<Mark>>,
    pub watch: Option<Watch>,
}

impl Stage {
    /// Il prossimo pezzo di suono: L e R alternati, a 32 bit.
    pub fn fill(&mut self, q31: &mut [i32]) {
        while let Some(o) = self.wire.to.pop() {
            match o {
                Order::Change(c) => self.deck.take(c),
                Order::Deck(mut d) => {
                    d.seek(self.deck.tick());
                    swap(&mut d, &mut self.deck);
                    self.wire.back.push(Order::Deck(d));
                }
                Order::Seek(t) => {
                    self.deck.seek(t);
                    self.at = 0;
                }
                Order::Count => self.deck.count_in(),
                Order::Mark(m) => self.blank.push(m),
                Order::Watch(w) => {
                    // Chi non si guarda più torna a far sentire il suo risultato.
                    if let Some(e) = self.watch.take().and_then(|w| self.deck.watched(w)) {
                        e.listen(0, false);
                    }
                    self.watch = w;
                }
            }
        }
        let tick = self.deck.tick();
        if let Some(e) = self.watch.and_then(|w| self.deck.watched(w).map(|e| (w, e))) {
            e.1.listen(e.0.hear, e.0.even);
        }
        self.deck.render(q31, |x| (x.clamp(-1.0, 1.0) * 2147483520.0) as i32);
        if let Some(mut m) = self.blank.pop() {
            let (tracks, master) = self.deck.meters();
            let room = m.tracks.capacity();
            m.tracks.clear();
            m.tracks.extend(tracks.take(room));
            (m.at, m.tick, m.master) = (self.at, tick, master);
            m.bus = self.deck.bus_meters();
            m.probe = self.watch.and_then(|w| self.deck.watched(w)).and_then(|e| e.probe());
            self.wire.back.push(Order::Mark(m));
        }
        self.at += q31.len() as u64 / 2;
        for c in self.deck.spent.drain(..) {
            self.wire.back.push(Order::Change(c));
        }
    }
}

/// Una traccia che si suona o si canta adesso (`Engine::direct`): lavora dentro il giro della scheda, pochi fotogrammi
/// per volta.
pub struct Direct {
    pub stage: Stage,
    pub hands: Hands,
}

impl Direct {
    /// `q31` (L e R alternati) arriva pieno di ciò che entra, e ne esce ciò che si sente.
    pub fn fill(&mut self, q31: &mut [i32]) {
        for q in q31.chunks_mut(2 * BLOCK) {
            for f in q.chunks_exact(2) {
                self.hands.0.push([f[0], f[1]].map(|x| x as f32 / 2147483648.0));
            }
            self.stage.fill(q);
            // Una traccia con uno strumento non ascolta.
            while self.hands.0.pop().is_some() {}
        }
    }

    /// Un messaggio MIDI: note, pedale, tutto zitto.
    pub fn midi(&mut self, [s, a, b]: [u8; 3]) {
        let e = match (s >> 4, a) {
            (9, _) => (a as u32) << 8 | b as u32,
            (8, _) => (a as u32) << 8,
            (11, 64) => PEDAL | (b >= 64) as u32,
            (11, 120 | 123) => {
                self.hands.1.push(PEDAL);
                (0..128).for_each(|k| _ = self.hands.1.push(k << 8));
                return;
            }
            _ => return,
        };
        self.hands.1.push(e);
    }
}
