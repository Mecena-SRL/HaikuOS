//! Il motore: tiene le porte aperte, i suoni attaccati e fa un giro ogni millisecondo (`tick`).
//!
//! Il giro legge dove è arrivata ogni scheda e la rifornisce fino a un anticipo che si regola da
//! solo: poco più del salto più lungo visto di recente. Se la macchina balbetta l'anticipo si
//! allarga, poi torna stretto. Chi chiama garantisce che `tick` e gli altri metodi non si sovrappongano.

use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};

use crate::fmt::{Dither, Fmt};
use crate::hal::{Card, Config, Error, Port};
use crate::pipe::Pipe;
use crate::rate::Rate;

/// Fotogrammi lavorati per volta e canali al massimo.
pub const BLOCK: usize = 64;
pub const CH: usize = 32;
/// Guadagno pieno (Q16).
pub const UNITY: i32 = 1 << 16;

/// Una porta di una scheda.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dev {
    pub card: u8,
    pub port: u8,
}

/// Chi suona dentro il giro stesso (sintetizzatori): la latenza più bassa che c'è.
pub trait Play: Send {
    /// Riempie `out` (campioni Q31 intrecciati). Falso: ha finito, si può togliere.
    fn play(&mut self, out: &mut [i32], ch: usize) -> bool;
}

/// Dove va un suono: una porta scelta, o l'uscita (l'ingresso) normale del momento.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    Port(Dev),
    Out,
    In,
}

pub enum Source {
    Pipe(Arc<Pipe>),
    Live(Box<dyn Play>),
}

/// Canale `from` nel canale `to`, con guadagno Q16.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    pub from: u8,
    pub to: u8,
    pub gain: i32,
}

/// Collegamenti normali tra `a` canali e `b` canali (ordine: SX, DX, centro, bassi, dietro, lati).
pub fn links(a: u8, b: u8) -> Vec<Link> {
    const HALF: i32 = 46341; // -3 dB
    let l = |from: u8, to: u8, gain| Link { from, to, gain };
    match (a, b) {
        (1, 2..) => vec![l(0, 0, UNITY), l(0, 1, UNITY)],
        (2, 1) => vec![l(0, 0, UNITY / 2), l(1, 0, UNITY / 2)],
        // Da tanti a due: il centro e i canali dietro vanno su tutti e due i lati, i bassi no.
        (3.., 1..=2) => (0..a.min(8))
            .filter(|&c| c != 3)
            .flat_map(|c| {
                let g = if c < 2 { UNITY / 2 } else { HALF / 2 };
                let one = |to: u8| l(c, to.min(b - 1), if b == 1 { g / 2 } else { g });
                if c == 2 { vec![one(0), one(1)] } else { vec![one(c & 1)] }
            })
            .collect(),
        _ => (0..a.min(b)).map(|c| l(c, c, UNITY)).collect(),
    }
}

/// Volume che si muove a rampa in un blocco: niente scrocchi.
#[derive(Clone, Copy)]
struct Ramp {
    now: i32,
    to: i32,
}

/// Ciò che di un suono dipende dalla porta: si rifà quando il suono cambia porta.
struct Seat {
    dev: Dev,
    rate: Rate,
    links: Vec<Link>,
    raw: Box<[u8]>,
    tmp: Box<[i32]>,
    out: Box<[i32]>,
}

struct Stream {
    id: u32,
    app: u16,
    /// Va sempre sulla porta normale, anche quando cambia (cuffie messe o tolte).
    auto: bool,
    input: bool,
    seat: Seat,
    cfg: Config,
    src: Source,
    vol: Ramp,
    /// Tubo riempito da un altro orologio (una registrazione, la rete): media del livello (Q8),
    /// livello voluto in fotogrammi, correzione accumulata.
    servo: Option<(i64, i64, i64)>,
    frames: u64,
    starved: u64,
    fed: bool,
    done: bool,
}

struct Line {
    cfg: Config,
    /// Fotogrammi nell'anello, scritti (o letti) finora, ultima posizione vista.
    size: u64,
    at: u64,
    pos: u64,
    /// Salto più lungo di recente tra due giri (Q16, cala piano).
    jump: u64,
    vol: Ramp,
    dither: Dither,
    xruns: u32,
    /// Orologio della scheda: istante e posizione d'inizio misura.
    since: Option<(u64, u64)>,
    idle_us: u64,
    /// Quanto manca alla fine della partenza.
    warm: u64,
}

struct Slot {
    card: Box<dyn Card>,
    lines: Vec<Option<Line>>,
}

/// Quanto può prendere un'app: lo decide il monolite.
#[derive(Clone, Copy, Debug)]
pub struct Quota {
    pub streams: u8,
    /// Byte di tubo per suono.
    pub bytes: u32,
}

/// Stato di un suono, per chi deve andare a tempo (video, sintetizzatori).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// Fotogrammi presi (o dati) all'app.
    pub frames: u64,
    /// Quanto manca perché l'ultimo preso si senta.
    pub delay_us: u32,
    /// Fotogrammi mancati: l'app non ha fatto in tempo.
    pub starved: u64,
}

/// Stato di una porta aperta.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Health {
    pub cfg: Config,
    /// Anticipo sulla scheda, in fotogrammi, e in microsecondi col resto della catena.
    pub lead: u32,
    pub delay_us: u32,
    pub xruns: u32,
    /// Frequenza vera misurata (Hz), dopo il primo secondo.
    pub real_hz: Option<u32>,
}

pub struct Engine {
    slots: Vec<Slot>,
    streams: Vec<Stream>,
    quotas: Vec<(u16, Quota)>,
    next: u32,
    acc: Box<[i64; BLOCK * CH]>,
    tmp: Box<[i32; BLOCK * CH]>,
}

impl Default for Engine {
    fn default() -> Self {
        Engine::new()
    }
}

impl Engine {
    /// Quota di chi non ne ha una sua.
    pub const QUOTA: Quota = Quota { streams: 8, bytes: 1 << 20 };
    /// Una porta senza suoni resta aperta per questo tempo: riaprirla costa qualche millisecondo.
    pub const REST_US: u64 = 3_000_000;
    /// Appena aperta una scheda può correre per riempirsi la pancia: per questo tempo l'anticipo è
    /// largo, poi si stringe da sé.
    const WARM_US: u64 = 100_000;

    pub fn new() -> Engine {
        Engine { slots: Vec::new(), streams: Vec::new(), quotas: Vec::new(), next: 1, acc: Box::new([0; BLOCK * CH]), tmp: Box::new([0; BLOCK * CH]) }
    }

    pub fn add_card(&mut self, card: Box<dyn Card>) -> u8 {
        let lines = card.ports().iter().map(|_| None).collect();
        self.slots.push(Slot { card, lines });
        (self.slots.len() - 1) as u8
    }

    /// Tutte le porte: scheda, nome, porta.
    pub fn ports(&self) -> impl Iterator<Item = (Dev, &str, &Port)> {
        self.slots.iter().enumerate().flat_map(|(c, s)| s.card.ports().iter().enumerate().map(move |(p, port)| (Dev { card: c as u8, port: p as u8 }, s.card.name(), port)))
    }

    /// La porta da usare se nessuno sceglie: collegata, cuffie e USB prima degli altoparlanti.
    pub fn default_port(&self, input: bool) -> Option<Dev> {
        use crate::hal::Kind::*;
        let rank = |p: &Port| match p.kind {
            Usb => 0,
            Headphones => 1,
            Speaker | Mic => 2,
            Line => 3,
            Virtual => 4,
            Hdmi => 5,
            Digital => 6,
        };
        self.ports().filter(|(_, _, p)| p.input == input).min_by_key(|(_, _, p)| (!p.plugged, rank(p))).map(|(d, _, _)| d)
    }

    fn port(&self, d: Dev) -> Option<&Port> {
        self.slots.get(d.card as usize)?.card.ports().get(d.port as usize)
    }

    fn line(&mut self, d: Dev) -> Option<&mut Line> {
        self.slots.get_mut(d.card as usize)?.lines.get_mut(d.port as usize)?.as_mut()
    }

    /// Monolite: la quota di un'app.
    pub fn grant(&mut self, app: u16, q: Quota) {
        self.quotas.retain(|x| x.0 != app);
        self.quotas.push((app, q));
    }

    /// Attacca un suono (o, su un ingresso, una registrazione) di `app` alla porta `to`. `live`: il
    /// tubo lo riempie un altro orologio, e il motore gli va dietro. Ritorna il numero del suono.
    pub fn attach(&mut self, app: u16, to: To, cfg: Config, src: Source, live: bool) -> Result<u32, Error> {
        let (dev, auto) = match to {
            To::Port(d) => (d, false),
            To::Out => (self.default_port(false).ok_or(Error::Unsupported)?, true),
            To::In => (self.default_port(true).ok_or(Error::Unsupported)?, true),
        };
        let input = self.port(dev).ok_or(Error::Unsupported)?.input;
        let quota = self.quotas.iter().find(|q| q.0 == app).map_or(Self::QUOTA, |q| q.1);
        let full = self.streams.iter().filter(|s| s.app == app && !s.done).count() >= quota.streams as usize;
        if full || matches!(&src, Source::Pipe(p) if p.cap() > quota.bytes as usize) {
            return Err(Error::NoSpace);
        }
        if cfg.ch == 0 || cfg.ch as usize > CH || (input && matches!(src, Source::Live(_))) {
            return Err(Error::Unsupported);
        }
        let seat = self.seat(dev, cfg, live)?;
        self.next += 1;
        let servo = live.then_some((0, 0, 0));
        self.streams.push(Stream { id: self.next, app, auto, input, seat, cfg, src, vol: Ramp { now: UNITY, to: UNITY }, servo, frames: 0, starved: 0, fed: false, done: false });
        Ok(self.next)
    }

    /// Apre la porta, se serve, e prepara il passaggio da `cfg` a come lavora la scheda.
    fn seat(&mut self, dev: Dev, cfg: Config, live: bool) -> Result<Seat, Error> {
        let port = *self.port(dev).ok_or(Error::Unsupported)?;
        // Nessun altro suono: la scheda va alla frequenza di questo, e non serve ricampionare.
        let want = self.slots[dev.card as usize].card.fit(dev.port as usize, cfg).ok_or(Error::Unsupported)?;
        let alone = !self.streams.iter().any(|s| s.seat.dev == dev);
        if self.line(dev).is_none_or(|l| alone && (l.cfg.rate != want.rate || l.cfg.fmt.bits() < want.fmt.bits() || l.cfg.ch < want.ch)) {
            self.open(dev, want)?;
        }
        let line = self.line(dev).ok_or(Error::Lost)?.cfg;
        let (from, to) = if port.input { (line, cfg) } else { (cfg, line) };
        let rate = Rate::new(from.ch as usize, from.rate, to.rate, live).ok_or(Error::Unsupported)?;
        // Un blocco d'uscita ne chiede al massimo questi in ingresso (con le correzioni dell'orologio).
        let most = if port.input { 1 } else { rate.need(BLOCK) + 2 };
        Ok(Seat {
            dev,
            rate,
            links: links(from.ch, to.ch),
            raw: vec![0; most * cfg.frame()].into(),
            tmp: vec![0; most * from.ch as usize].into(),
            out: vec![0; BLOCK * from.ch as usize].into(),
        })
    }

    fn open(&mut self, d: Dev, cfg: Config) -> Result<(), Error> {
        let s = &mut self.slots[d.card as usize];
        let (p, l) = (d.port as usize, &mut s.lines[d.port as usize]);
        let vol = l.take().map_or(Ramp { now: UNITY, to: UNITY }, |l| {
            s.card.close(p);
            l.vol
        });
        s.card.open(p, cfg)?;
        let size = (s.card.ring(p).len() / cfg.frame()) as u64;
        // Prima stima: 3 ms; poi conta ciò che si vede.
        let jump = (cfg.rate as u64 * 3 / 1000) << 16;
        *l = Some(Line { cfg, size, at: 0, pos: 0, jump, vol, dither: Dither::new(), xruns: 0, since: None, idle_us: 0, warm: Self::WARM_US });
        Ok(())
    }

    fn stream(&mut self, id: u32) -> Option<&mut Stream> {
        self.streams.iter_mut().find(|s| s.id == id)
    }

    /// Stacca un suono: sfuma in un blocco, poi `rest` lo libera.
    pub fn detach(&mut self, id: u32) {
        if let Some(s) = self.stream(id) {
            (s.vol.to, s.done) = (0, true);
        }
    }

    /// Volume di un suono, Q16 (`UNITY` = com'è).
    pub fn volume(&mut self, id: u32, gain: i32) {
        if let Some(s) = self.stream(id).filter(|s| !s.done) {
            s.vol.to = gain.clamp(0, 4 * UNITY);
        }
    }

    /// Volume di tutta la porta.
    pub fn master(&mut self, d: Dev, gain: i32) {
        if let Some(l) = self.line(d) {
            l.vol.to = gain.clamp(0, 4 * UNITY);
        }
    }

    /// Instradamento a mano: quali canali vanno dove.
    pub fn route(&mut self, id: u32, l: &[Link]) {
        if let Some(s) = self.stream(id) {
            s.seat.links = l.iter().filter(|l| (l.from as usize) < CH && (l.to as usize) < CH).copied().collect();
        }
    }

    /// Ascolto diretto: ciò che entra da `from` esce da `to`, anche se sono schede diverse.
    pub fn monitor(&mut self, app: u16, from: Dev, to: Dev) -> Result<[u32; 2], Error> {
        self.port(from).ok_or(Error::Unsupported)?;
        let fit = |s: &Slot| s.card.fit(from.port as usize, Config::new(48_000, 2, Fmt::S32));
        let c = self.line(from).map(|l| l.cfg).or_else(|| fit(&self.slots[from.card as usize])).ok_or(Error::Unsupported)?;
        let c = Config { fmt: Fmt::S32, ..c };
        let pipe = Pipe::new(c.rate as usize / 20 * c.frame());
        let out = self.attach(app, To::Port(to), c, Source::Pipe(pipe.clone()), true)?;
        match self.attach(app, To::Port(from), c, Source::Pipe(pipe), false) {
            Ok(i) => Ok([i, out]),
            Err(e) => {
                self.detach(out);
                Err(e)
            }
        }
    }

    pub fn status(&self, id: u32) -> Option<Status> {
        let s = self.streams.iter().find(|s| s.id == id)?;
        let l = self.slots[s.seat.dev.card as usize].lines[s.seat.dev.port as usize].as_ref()?;
        let filter = s.seat.rate.delay() as u64 * 1_000_000 / s.cfg.rate as u64;
        Some(Status { frames: s.frames, delay_us: l.delay_us(self.port(s.seat.dev)?) + filter as u32, starved: s.starved })
    }

    pub fn health(&self, d: Dev) -> Option<Health> {
        let l = self.slots.get(d.card as usize)?.lines.get(d.port as usize)?.as_ref()?;
        let real_hz = l.since.and_then(|(t, p)| (t >= 1_000_000).then(|| (p * 1_000_000 / t) as u32));
        let p = self.port(d)?;
        Some(Health { cfg: l.cfg, lead: l.lead(p) as u32, delay_us: l.delay_us(p), xruns: l.xruns, real_hz })
    }

    /// Prima di sospendere la macchina: nessuna scheda tocca più la RAM. Poi non più `tick` fino a `wake`.
    pub fn sleep(&mut self) {
        for s in &mut self.slots {
            for p in 0..s.lines.len() {
                s.card.close(p);
            }
        }
    }

    /// Dopo il risveglio della macchina: schede riaccese e porte riaperte dove erano.
    pub fn wake(&mut self) {
        for c in 0..self.slots.len() {
            self.slots[c].card.wake();
            for p in 0..self.slots[c].lines.len() {
                if let Some(cfg) = self.slots[c].lines[p].as_ref().map(|l| l.cfg) {
                    let _ = self.open(Dev { card: c as u8, port: p as u8 }, cfg);
                }
            }
        }
    }

    /// Butta ciò che un'app ha già messo nel tubo: il suono nuovo parte subito.
    pub fn flush(&mut self, id: u32) {
        if let Some(Source::Pipe(p)) = self.stream(id).map(|s| &s.src) {
            p.clear();
        }
    }

    /// Vero se il giro ha qualcosa da fare.
    pub fn busy(&self) -> bool {
        self.slots.iter().any(|s| s.lines.iter().any(Option::is_some))
    }

    /// Un giro. Dentro l'interrupt: niente memoria presa o resa. `dt_us` è il tempo dal giro prima.
    pub fn tick(&mut self, dt_us: u64) {
        let Engine { slots, streams, acc, tmp, .. } = self;
        let (acc, tmp) = (&mut acc[..], &mut tmp[..]);
        for (c, Slot { card, lines }) in slots.iter_mut().enumerate() {
            for (p, l) in lines.iter_mut().enumerate() {
                let Some(l) = l else { continue };
                let port = card.ports()[p];
                let Ok(pos) = card.pos(p) else { continue };
                l.clock(pos, dt_us);
                let dev = Dev { card: c as u8, port: p as u8 };
                let mut mine = false;
                for s in streams.iter_mut().filter(|s| s.seat.dev == dev) {
                    mine = true;
                    s.follow(dt_us);
                }
                l.idle_us = if mine { 0 } else { l.idle_us + dt_us };
                if port.input {
                    l.capture(card.ring(p), streams, dev, tmp);
                } else {
                    l.fill(card.ring(p), l.lead(&port), streams, dev, acc, tmp);
                }
                card.commit(p, l.at);
            }
        }
    }

    /// Fuori dal giro, ogni tanto: libera i suoni finiti, chiude le porte che riposano, ascolta le
    /// prese. Vero se le porte sono cambiate.
    pub fn rest(&mut self) -> bool {
        self.streams.retain(|s| !(s.done && s.vol.now == 0));
        let mut changed = false;
        for s in &mut self.slots {
            for (p, l) in s.lines.iter_mut().enumerate() {
                if l.as_ref().is_some_and(|l| l.idle_us > Self::REST_US) {
                    s.card.close(p);
                    *l = None;
                }
            }
            changed |= s.card.poll();
        }
        if changed {
            self.settle();
        }
        changed
    }

    /// I suoni senza porta scelta vanno dove si sente adesso.
    fn settle(&mut self) {
        for i in 0..self.streams.len() {
            let s = &self.streams[i];
            let (cfg, live) = (s.cfg, s.servo.is_some());
            let Some(d) = self.default_port(s.input).filter(|d| s.auto && !s.done && *d != s.seat.dev) else { continue };
            if let Ok(seat) = self.seat(d, cfg, live) {
                self.streams[i].seat = seat;
            }
        }
    }
}

impl Line {
    /// Anticipo da tenere: una volta e mezza il salto più lungo, più ciò che la scheda si porta avanti.
    fn lead(&self, p: &Port) -> u64 {
        let start = if self.warm > 0 { self.cfg.rate as u64 / 40 } else { 0 };
        ((self.jump * 3 / 2 >> 16) + p.fifo as u64 + 8).max(start).min(self.size * 3 / 4)
    }

    fn delay_us(&self, p: &Port) -> u32 {
        let n = if p.input { self.pos.saturating_sub(self.at) } else { self.at.saturating_sub(self.pos) };
        ((n + p.fifo as u64) * 1_000_000 / self.cfg.rate as u64) as u32
    }

    fn clock(&mut self, pos: u64, dt_us: u64) {
        let step = pos.saturating_sub(self.pos);
        self.pos = self.pos.max(pos);
        self.warm = self.warm.saturating_sub(dt_us);
        // Il massimo cala di metà in sei secondi; la corsa della partenza non conta.
        if self.warm < Engine::WARM_US / 2 {
            self.jump = (step << 16).max(self.jump - (self.jump >> 13));
        }
        self.since = match self.since {
            Some((t, p)) => Some((t + dt_us, p + step)),
            // Si misura da quando la scheda si muove.
            None if step > 0 => Some((0, 0)),
            None => None,
        };
    }

    /// Uscita: mescola i suoni fino all'anticipo voluto.
    fn fill(&mut self, ring: &mut [u8], lead: u64, streams: &mut [Stream], dev: Dev, acc: &mut [i64], tmp: &mut [i32]) {
        if self.pos > self.at {
            // La scheda è passata avanti: ciò che manca è perso, l'anticipo si allarga.
            self.xruns += (self.at > 0) as u32;
            self.jump = (self.jump * 2).min(self.size << 15);
            self.at = self.pos;
        }
        let (ch, frame) = (self.cfg.ch as usize, self.cfg.frame());
        let end = self.pos + lead;
        while self.at < end {
            let i = (self.at % self.size) as usize;
            let n = BLOCK.min((end - self.at) as usize).min(self.size as usize - i);
            let acc = &mut acc[..n * ch];
            acc.fill(0);
            for s in streams.iter_mut().filter(|s| s.seat.dev == dev && !(s.done && s.vol.now == 0)) {
                s.render(acc, n, ch);
            }
            let g = self.vol;
            self.vol.now = g.to;
            for (f, a) in acc.chunks_exact(ch).enumerate() {
                let g = g.at(f, n);
                for (a, o) in a.iter().zip(&mut tmp[f * ch..]) {
                    *o = (if g == UNITY { *a } else { (*a >> 2) * g as i64 >> 14 }).clamp(i32::MIN as i64, i32::MAX as i64) as i32;
                }
            }
            self.cfg.fmt.write(&tmp[..n * ch], &mut ring[i * frame..(i + n) * frame], &mut self.dither);
            self.at += n as u64;
        }
    }

    /// Ingresso: ciò che è arrivato va a chi registra.
    fn capture(&mut self, ring: &[u8], streams: &mut [Stream], dev: Dev, tmp: &mut [i32]) {
        if self.pos - self.at > self.size {
            self.xruns += 1;
            self.jump = (self.jump * 2).min(self.size << 15);
            self.at = self.pos;
        }
        let (ch, frame) = (self.cfg.ch as usize, self.cfg.frame());
        while self.at < self.pos {
            let i = (self.at % self.size) as usize;
            let n = BLOCK.min((self.pos - self.at) as usize).min(self.size as usize - i);
            self.cfg.fmt.read(&ring[i * frame..(i + n) * frame], &mut tmp[..n * ch]);
            for s in streams.iter_mut().filter(|s| s.seat.dev == dev && !s.done) {
                s.record(&tmp[..n * ch]);
            }
            self.at += n as u64;
        }
        for s in streams.iter_mut().filter(|s| s.seat.dev == dev && s.done) {
            s.vol.now = 0;
        }
    }
}

impl Ramp {
    fn at(&self, i: usize, n: usize) -> i32 {
        if self.now == self.to { self.to } else { self.now + ((self.to - self.now) as i64 * (i as i64 + 1) / n as i64) as i32 }
    }
}

impl Stream {
    /// `n` fotogrammi del suono sommati in `acc`, che ha `ch` canali.
    fn render(&mut self, acc: &mut [i64], n: usize, ch: usize) {
        let sc = self.cfg.ch as usize;
        let need = self.seat.rate.need(n);
        let input = &mut self.seat.tmp[..need * sc];
        match &mut self.src {
            Source::Pipe(p) => {
                let frame = self.cfg.frame();
                // Chi segue un altro orologio aspetta di avere una scorta prima di partire.
                let ready = p.len() / frame;
                let ready = if self.servo.is_some_and(|s| !self.fed && (ready as i64) < s.1) { 0 } else { ready };
                let got = ready.min(need);
                p.read(&mut self.seat.raw[..got * frame]);
                self.cfg.fmt.read(&self.seat.raw[..got * frame], input);
                input[got * sc..].fill(0);
                self.frames += got as u64;
                self.fed |= got > 0;
                self.starved += (self.fed as usize * (need - got)) as u64;
                // Rimasto a secco: chi segue rifà la scorta.
                self.fed &= !(self.servo.is_some() && got < need);
            }
            Source::Live(g) => {
                if !g.play(input, sc) {
                    (self.vol.to, self.done) = (0, true);
                }
                self.frames += need as u64;
            }
        }
        let out = &mut self.seat.out[..n * sc];
        self.seat.rate.run(input, out);
        let v = self.vol;
        self.vol.now = v.to;
        for l in self.seat.links.iter().filter(|l| (l.from as usize) < sc && (l.to as usize) < ch) {
            let (src, dst) = (out[l.from as usize..].iter().step_by(sc), acc[l.to as usize..].iter_mut().step_by(ch));
            if v.now == UNITY && v.to == UNITY && l.gain == UNITY {
                src.zip(dst).for_each(|(s, d)| *d += *s as i64);
            } else {
                src.zip(dst).enumerate().for_each(|(i, (s, d))| *d += (*s as i64 * v.at(i, n) as i64 >> 16) * l.gain as i64 >> 16);
            }
        }
    }

    /// Fotogrammi appena registrati (coi canali della porta) verso il tubo di chi ascolta.
    fn record(&mut self, input: &[i32]) {
        let Stream { cfg, src: Source::Pipe(p), seat: Seat { rate, links, raw, .. }, vol, frames, starved, .. } = self else { return };
        let (n, frame) = (cfg.ch as usize, cfg.frame());
        let mut none = Dither::new();
        vol.now = vol.to;
        rate.feed(input, |f| {
            let mut o = [0i64; CH];
            for l in links.iter().filter(|l| (l.from as usize) < f.len()) {
                o[l.to as usize] += (f[l.from as usize] as i64 * vol.now as i64 >> 16) * l.gain as i64 >> 16;
            }
            let o = o.map(|v| v.clamp(i32::MIN as i64, i32::MAX as i64) as i32);
            // Un fotogramma entra tutto o niente: i canali non si scambiano mai.
            if p.room() >= frame {
                cfg.fmt.write(&o[..n], raw, &mut none);
                p.write(&raw[..frame]);
                *frames += 1;
            } else {
                *starved += 1;
            }
        });
    }

    /// Insegue l'orologio di chi riempie il tubo: tiene costante la scorta.
    fn follow(&mut self, dt_us: u64) {
        let (Some((avg, want, sum)), Source::Pipe(p), true) = (&mut self.servo, &self.src, dt_us > 0) else { return };
        let level = (p.len() / self.cfg.frame()) as i64;
        // Scorta: 4 ms, contro i salti di tutte e due le schede.
        *want = self.cfg.rate as i64 / 250;
        if !self.fed {
            (*avg, *sum) = (*want << 8, 0);
            return;
        }
        let dt = dt_us as i64;
        *avg += ((level << 8) - *avg) * dt / 200_000;
        let err = *avg - (*want << 8);
        *sum = (*sum + err * dt / 1000).clamp(-(2000 << 14), 2000 << 14);
        // 8 ppm ogni fotogramma di troppo subito, il resto col tempo.
        self.seat.rate.trim(((err >> 5) + (*sum >> 14)).clamp(-3000, 3000) as i32);
    }
}
