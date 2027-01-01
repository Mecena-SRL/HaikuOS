//! Il motore: tiene le porte aperte, i suoni attaccati e fa un giro ogni millisecondo (`tick`), o più spesso
//! se qualcuno suona dal vivo.
//!
//! Il giro legge dove è arrivata ogni scheda e la rifornisce fino a un anticipo che si regola da
//! solo: poco più del salto più lungo visto di recente. Se la macchina balbetta l'anticipo si
//! allarga, poi torna stretto. Chi chiama garantisce che `tick` e gli altri metodi non si sovrappongano.

use alloc::{boxed::Box, collections::VecDeque, string::String, sync::Arc, vec, vec::Vec};
use core::any::Any;

use crate::fmt::{Dither, Fmt};
use crate::hal::{Card, Config, Error, Kind, Port};
use crate::midi::{Heard, Msg};
use crate::pipe::Pipe;
use crate::rate::Rate;

/// Fotogrammi lavorati per volta e canali al massimo.
pub const BLOCK: usize = 64;
pub const CH: usize = 32;
/// Guadagno pieno (Q16).
pub const UNITY: i32 = 1 << 16;

/// Una porta di una scheda, o una sua presa MIDI (hanno numeri separati).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dev {
    pub card: u8,
    pub port: u8,
}

/// Chi suona dentro il giro stesso (sintetizzatori, effetti su chi canta): la latenza più bassa che c'è.
pub trait Play: Send + Any {
    /// Riempie `out` (campioni Q31 intrecciati), che con un ingresso (`monitor`) arriva già pieno di ciò
    /// che entra. Falso: ha finito, si può togliere.
    fn play(&mut self, out: &mut [i32], ch: usize) -> bool;

    /// Un messaggio MIDI per lui, prima del pezzo di suono che lo segue.
    fn midi(&mut self, _m: Msg) {}
}

/// Ciò che entra esce com'è.
pub struct Thru;

impl Play for Thru {
    fn play(&mut self, _: &mut [i32], _: usize) -> bool {
        true
    }
}

/// Chi riceve i messaggi MIDI: un'app, dal suo tubo (`Heard::take`), o uno strumento che suona già nel
/// motore, che risponde nello stesso giro.
pub enum Ear {
    Pipe(Arc<Pipe>),
    Live(u32),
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

/// I posti dei canali nell'ordine dei file WAV: sinistra, destra, centro, bassi (`w`), dietro (`b`, `d`), ai lati
/// (`s`, `t`), dietro al centro (`m`). Oltre gli otto sono solo numerati.
fn spots(n: u8) -> &'static [u8] {
    let all: [&[u8]; 9] = [b"", b"C", b"LR", b"LRC", b"LRbd", b"LRCst", b"LRCwst", b"LRCwmst", b"LRCwbdst"];
    all.get(n as usize).copied().unwrap_or(b"")
}

/// Collegamenti normali tra `a` canali e `b` canali. Chi non ha il suo posto va nei più vicini, i bassi si
/// perdono (gli altri canali li hanno già) e la somma non supera mai il massimo.
pub fn links(a: u8, b: u8) -> Vec<Link> {
    const HALF: i32 = 46341; // -3 dB
    let (from, to) = (spots(a), spots(b));
    if a == 1 && b > 1 {
        return vec![Link { from: 0, to: 0, gain: UNITY }, Link { from: 0, to: 1, gain: UNITY }];
    }
    if a == b || from.is_empty() || to.is_empty() {
        return (0..a.min(b)).map(|c| Link { from: c, to: c, gain: UNITY }).collect();
    }
    fn go(c: u8, gain: i32, to: &[u8], put: &mut impl FnMut(usize, i32)) {
        if let Some(i) = to.iter().position(|t| *t == c) {
            return put(i, gain);
        }
        let side = to.contains(&b's');
        let near: &[(u8, i32)] = match c {
            b'L' | b'R' => &[(b'C', UNITY)],
            b'C' => &[(b'L', HALF), (b'R', HALF)],
            b'm' => &[(b'b', HALF), (b'd', HALF)],
            b'b' if side => &[(b's', UNITY)],
            b'd' if side => &[(b't', UNITY)],
            b's' if to.contains(&b'b') => &[(b'b', UNITY)],
            b't' if to.contains(&b'b') => &[(b'd', UNITY)],
            b'b' | b's' => &[(b'L', HALF)],
            b'd' | b't' => &[(b'R', HALF)],
            _ => &[],
        };
        near.iter().for_each(|(c, g)| go(*c, (gain as i64 * *g as i64 >> 16) as i32, to, put));
    }
    let mut v = Vec::new();
    for (i, &c) in from.iter().enumerate() {
        // Dietro e lati insieme, dove c'è posto solo per due: metà della forza ciascuno.
        let gain = if a == 8 && b < 8 && i > 3 { HALF } else { UNITY };
        go(c, gain, to, &mut |t, gain| v.push(Link { from: i as u8, to: t as u8, gain }));
    }
    let most = (0..b).map(|t| v.iter().filter(|l: &&Link| l.to == t).map(|l| l.gain as i64).sum()).max().unwrap_or(0).max(UNITY as i64);
    v.iter_mut().for_each(|l| l.gain = (l.gain as i64 * UNITY as i64 / most) as i32);
    v
}

/// Il collegamento normale fra un suono di `n` canali e una porta aperta con `ch`.
fn wire(p: &Port, n: u8, ch: u8) -> Vec<Link> {
    match (p.input, p.loose) {
        // I canali che entrano non hanno un posto: i primi, in fila (o la media dei primi due).
        (true, _) => links(ch.min(n.max(2)), n),
        // Uscite numerate: tutte se il suono le conosce, se no le prime due sono le casse.
        (false, true) if n != ch => links(n, ch.min(2)),
        _ => links(n, ch),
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
    /// Il suono coi suoi canali: byte del tubo, campioni, campioni alla frequenza nuova; e la somma, per chi registra.
    raw: Box<[u8]>,
    tmp: Box<[i32]>,
    out: Box<[i32]>,
    sum: Box<[i64]>,
}

struct Stream {
    id: u32,
    app: u16,
    /// Per chi suona: vedi `whose`.
    who: u8,
    /// Dove vuole stare. Se la porta non c'è più va su quella normale, e quando torna ci torna.
    to: To,
    input: bool,
    seat: Seat,
    cfg: Config,
    src: Source,
    vol: Ramp,
    /// Il volume chiesto, e se è in pausa: allora `vol` scende a zero e il suono resta dov'è.
    gain: i32,
    held: bool,
    /// Nessuno lo suona dal vivo: vedi `calm`.
    calm: bool,
    tap: Option<Tap>,
    frames: u64,
    starved: u64,
    fed: bool,
    done: bool,
}

/// Ciò che entra da una porta e passa da un suono del giro (`monitor`), letto appena arriva. Se manca
/// qualcosa si torna indietro di quel poco, se avanza si salta avanti, sempre sfumando da un punto
/// all'altro: nessun vuoto, nessun filtro da aspettare, e va bene anche fra due orologi diversi.
struct Tap {
    /// Il suono dell'ingresso, che riempie il tubo.
    from: u32,
    pipe: Arc<Pipe>,
    /// Fotogrammi già sentiti rimasti nel tubo per poter tornare indietro, e quanti al massimo (10 ms).
    kept: usize,
    keep: usize,
    /// Scorta da non intaccare, e quella rimasta più bassa in questo quarto di secondo e in quello prima,
    /// contando gli spostamenti fatti da allora.
    spare: isize,
    low: isize,
    was: isize,
    /// La scorta cala di colpo così tanto, ogni tanto: un pacchetto che arriva un giro dopo (Q8, cala di metà
    /// in tre quarti di minuto).
    jolt: isize,
    /// Quanto avanza (o manca), da recuperare un fotogramma ogni millesimo.
    extra: isize,
    /// Fotogrammi di questo quarto di secondo, e quando si è recuperato l'ultima volta.
    seen: usize,
    moved: usize,
    /// L'ultimo fotogramma sentito.
    last: [i32; CH],
    /// Un microfono verso gli altoparlanti dello stesso computer: tace, o fischierebbe.
    howl: bool,
}

impl Tap {
    fn new(from: u32, pipe: Arc<Pipe>, rate: u32) -> Tap {
        Tap { from, pipe, kept: 0, keep: rate as usize / 100, spare: rate as isize / 6000, low: isize::MAX / 2, was: isize::MIN >> 16, jolt: 0, extra: 0, seen: 0, moved: 0, last: [0; CH], howl: false }
    }

    /// Di quanto spostarsi, avanti o indietro, se ne servono `n` e ce ne sono `have` nuovi.
    fn hop(&mut self, have: isize, n: isize) -> isize {
        let left = have - n - self.spare;
        let hop = if left < 0 {
            left
        } else if self.extra > self.keep as isize / 2 {
            self.extra.min(left)
        } else if self.seen >= self.moved + self.keep / 10 {
            self.moved = self.seen;
            self.extra.signum().min(left)
        } else {
            0
        };
        hop.max(-(self.kept as isize))
    }

    fn read(&mut self, raw: &mut [u8], out: &mut [i32], ch: usize) {
        let (n, f) = (out.len() / ch, 4 * ch);
        let have = (self.pipe.len() / f) as isize - self.kept as isize;
        let hop = self.hop(have, n as isize);
        let left = have - hop - n as isize;
        // Ciò che si sarebbe sentito senza spostarsi; dove non c'è, si tiene l'ultimo.
        let old = if left >= 0 { n.min(have.max(0) as usize) } else { 0 };
        self.pipe.peek(self.kept * f, &mut raw[..old * f]);
        Fmt::S32.read(&raw[..old * f], &mut out[..old * ch]);
        if old > 0 {
            self.last[..ch].copy_from_slice(&out[(old - 1) * ch..][..ch]);
        }
        out[old * ch..].chunks_exact_mut(ch).for_each(|o| o.copy_from_slice(&self.last[..ch]));
        let from = (self.kept as isize + hop) as usize;
        if hop != 0 || old < n {
            let new = &mut raw[..n * f];
            new.fill(0);
            if left >= 0 {
                self.pipe.peek(from * f, new);
            }
            for (i, (o, b)) in out.iter_mut().zip(new.chunks_exact(4)).enumerate() {
                let (v, t) = (i32::from_le_bytes([b[0], b[1], b[2], b[3]]), (i / ch + 1) as i64);
                *o = ((*o as i64 * (n as i64 - t) + v as i64 * t) / n as i64) as i32;
            }
        }
        self.last[..ch].copy_from_slice(&out[(n - 1) * ch..]);
        if left < 0 {
            return;
        }
        self.kept = (from + n).min(self.keep);
        self.pipe.skip((from + n - self.kept) * f);
        (self.extra, self.was, self.low) = (self.extra - hop.max(self.extra.min(0)), self.was - hop, (self.low - hop).min(left));
        self.seen += n;
        if self.seen >= 25 * self.keep {
            self.jolt = (self.was - self.low << 8).max(self.jolt - (self.jolt >> 8));
            self.extra = self.low - self.spare - (self.jolt >> 8);
            if self.extra.abs() <= self.spare {
                self.extra = 0;
            }
            (self.was, self.low, self.seen, self.moved) = (self.low, isize::MAX / 2, 0, 0);
        }
    }

    /// Fotogrammi che aspettano nel tubo.
    fn wait(&self, frame: usize) -> usize {
        (self.pipe.len() / frame).saturating_sub(self.kept)
    }
}

struct Line {
    cfg: Config,
    /// Fotogrammi nell'anello, scritti (o letti) finora, ultima posizione vista.
    size: u64,
    at: u64,
    pos: u64,
    /// Salto più lungo di recente tra due giri (Q16, cala piano).
    jump: u64,
    /// Ci sono solo suoni tranquilli.
    calm: bool,
    vol: Ramp,
    dither: Dither,
    xruns: u32,
    /// Orologio della scheda: istante e posizione d'inizio misura.
    since: Option<(u64, u64)>,
    idle_us: u64,
    /// Quanto manca alla fine della partenza.
    warm: u64,
    clean: Option<Clean>,
}

/// Per i microfoni nudi ([`Card::raw_mic`]): via la tensione fissa del sensore, i passi e il vento (sotto i 40 Hz), poi dieci volte
/// più forte. Sono i valori che Intel dà ai suoi.
struct Clean {
    /// Quanto il fondo insegue il segnale a ogni campione (Q16).
    pace: i64,
    /// Il fondo, due volte per canale (Q47).
    low: Vec<[i64; 2]>,
}

impl Clean {
    fn new(c: Config) -> Clean {
        // Due volte lo stesso filtro, a 25,7 Hz: insieme fanno 3 dB in meno a 40.
        Clean { pace: 10_600_000 / c.rate as i64, low: vec![[0; 2]; c.ch as usize] }
    }

    fn run(&mut self, s: &mut [i32]) {
        for f in s.chunks_exact_mut(self.low.len()) {
            for (x, low) in f.iter_mut().zip(&mut self.low) {
                let v = low.iter_mut().fold((*x as i64) << 16, |v, l| {
                    *l += (v - *l >> 16) * self.pace;
                    v - *l
                });
                *x = clip((v >> 16) * 10);
            }
        }
    }
}

struct Slot {
    card: Box<dyn Card>,
    lines: Vec<Option<Line>>,
    /// Messaggi MIDI da mandare, con la presa.
    said: VecDeque<(u8, Msg)>,
}

/// Il posto di una scheda staccata: se torna, i suoni la ritrovano dov'era.
struct Gone(String);

impl Card for Gone {
    fn name(&self) -> &str {
        &self.0
    }
    fn ports(&self) -> &[Port] {
        &[]
    }
    fn open(&mut self, _: usize, _: Config) -> Result<(), Error> {
        Err(Error::Lost)
    }
    fn close(&mut self, _: usize) {}
    fn ring(&mut self, _: usize) -> &mut [u8] {
        &mut []
    }
    fn pos(&mut self, _: usize) -> Result<u64, Error> {
        Err(Error::Lost)
    }
}

struct Listener {
    id: u32,
    app: u16,
    from: Option<Dev>,
    ear: Ear,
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
    ears: Vec<Listener>,
    /// Lo strumento di casa: suona le tastiere che nessuno ascolta.
    house: Option<u32>,
    /// Il volume del computer, su ogni uscita.
    loud: i32,
    /// La porta voluta dalla persona, per le uscite e per gli ingressi: scheda e numero.
    choice: [Option<(String, u8)>; 2],
    quotas: Vec<(u16, Quota)>,
    next: u32,
    /// Microsecondi di giri fatti: l'ora dei messaggi MIDI.
    clock: u64,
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
    /// Il microfono di una cuffia Bluetooth meno: finché è aperto la musica è una telefonata.
    const EAR_US: u64 = 300_000;
    /// Appena aperta una scheda può correre per riempirsi la pancia: per questo tempo l'anticipo è
    /// largo, poi si stringe da sé.
    const WARM_US: u64 = 100_000;
    /// Messaggi MIDI in attesa di partire, per scheda.
    const SAID: usize = 256;

    pub fn new() -> Engine {
        Engine { slots: Vec::new(), streams: Vec::new(), ears: Vec::new(), house: None, loud: UNITY, choice: [None, None], quotas: Vec::new(), next: 1, clock: 0, acc: Box::new([0; BLOCK * CH]), tmp: Box::new([0; BLOCK * CH]) }
    }

    /// Una scheda in più. Se era stata staccata riprende il suo posto, e i suoni che la volevano.
    pub fn add_card(&mut self, card: Box<dyn Card>) -> u8 {
        let used = |k: usize| self.streams.iter().any(|s| s.seat.dev.card as usize == k || matches!(s.to, To::Port(d) if d.card as usize == k));
        let free = |k: &usize| self.slots[*k].gone();
        let old = (0..self.slots.len()).filter(free).find(|&k| self.slots[k].card.name() == card.name());
        let k = old.or_else(|| (0..self.slots.len()).filter(free).find(|&k| !used(k)));
        let lines = card.ports().iter().map(|_| None).collect();
        let said = VecDeque::with_capacity(if card.keys().contains(&false) { Self::SAID } else { 0 });
        let slot = Slot { card, lines, said };
        let k = match k {
            Some(k) => {
                self.slots[k] = slot;
                k
            }
            None => {
                self.slots.push(slot);
                self.slots.len() - 1
            }
        };
        self.settle();
        k as u8
    }

    /// Le schede che ci sono.
    pub fn cards(&self) -> impl Iterator<Item = &str> {
        self.slots.iter().filter(|s| !s.gone()).map(|s| s.card.name())
    }

    /// Le prese MIDI: scheda, nome, vero se da lì arriva.
    pub fn keys(&self) -> impl Iterator<Item = (Dev, &str, bool)> {
        self.slots.iter().enumerate().flat_map(|(c, s)| s.card.keys().iter().enumerate().map(move |(p, i)| (Dev { card: c as u8, port: p as u8 }, s.card.name(), *i)))
    }

    /// Fa ascoltare a `ear` i messaggi MIDI di una presa, o di tutte. Si toglie con `detach`.
    pub fn listen(&mut self, app: u16, from: Option<Dev>, ear: Ear) -> Result<u32, Error> {
        let quota = self.quota(app);
        if self.used(app) >= quota.streams as usize || matches!(&ear, Ear::Pipe(p) if p.cap() > quota.bytes as usize) {
            return Err(Error::NoSpace);
        }
        if matches!(&ear, Ear::Live(id) if !self.streams.iter().any(|s| s.id == *id && s.app == app)) {
            return Err(Error::Unsupported);
        }
        self.next += 1;
        self.ears.push(Listener { id: self.next, app, from, ear });
        // I tasti giù passano a chi ascolta adesso: lo strumento di casa non li vedrebbe più alzarsi.
        if let Some(h) = self.house {
            (0..16).for_each(|ch| self.note(h, Msg::hush(ch)));
        }
        Ok(self.next)
    }

    /// Dà le tastiere che nessuno ascolta allo strumento `id` (un `Source::Live`).
    pub fn house(&mut self, id: Option<u32>) {
        self.house = id;
    }

    /// Uno strumento del motore, per chi l'ha attaccato.
    pub fn live<T: Play>(&mut self, id: u32) -> Option<&mut T> {
        match &mut self.stream(id)?.src {
            Source::Live(g) => (&mut **g as &mut dyn Any).downcast_mut(),
            _ => None,
        }
    }

    /// Manda un messaggio MIDI a una presa, al prossimo giro. Falso: non c'è, o la coda è piena.
    pub fn say(&mut self, to: Dev, m: Msg) -> bool {
        let Some(s) = self.slots.get_mut(to.card as usize).filter(|s| s.card.keys().get(to.port as usize) == Some(&false)) else { return false };
        let ok = s.said.len() < Self::SAID;
        if ok {
            s.said.push_back((to.port, m));
        }
        ok
    }

    /// Un messaggio MIDI direttamente a uno strumento del motore (tasti sullo schermo, brani).
    pub fn note(&mut self, id: u32, m: Msg) {
        if let Some(Source::Live(g)) = self.stream(id).map(|s| &mut s.src) {
            g.midi(m);
        }
    }

    fn quota(&self, app: u16) -> Quota {
        self.quotas.iter().find(|q| q.0 == app).map_or(Self::QUOTA, |q| q.1)
    }

    /// Quanti posti della sua quota usa un'app: suoni e ascolti.
    fn used(&self, app: u16) -> usize {
        self.streams.iter().filter(|s| s.app == app && !s.done).count() + self.ears.iter().filter(|e| e.app == app).count()
    }

    /// Tutte le porte: scheda, nome, porta.
    pub fn ports(&self) -> impl Iterator<Item = (Dev, &str, &Port)> {
        self.slots.iter().enumerate().flat_map(|(c, s)| s.card.ports().iter().enumerate().map(move |(p, port)| (Dev { card: c as u8, port: p as u8 }, s.card.name(), port)))
    }

    /// La porta voluta da qui in poi per ciò che esce o entra, o `None` per lasciar fare al motore. Se non è
    /// collegata si aspetta che torni, e intanto si fa come senza.
    pub fn choose(&mut self, input: bool, port: Option<(&str, u8)>) {
        self.choice[input as usize] = port.map(|(n, p)| (n.into(), p));
        self.settle();
    }

    /// La porta da usare: quella voluta, se c'è; se no la prima collegata, Bluetooth, USB e cuffie prima degli altoparlanti. Per
    /// ascoltare il Bluetooth viene dopo gli altri microfoni: finché ascolta, la musica nelle cuffie è una telefonata.
    pub fn default_port(&self, input: bool) -> Option<Dev> {
        use crate::hal::Kind::*;
        let rank = |p: &Port| match p.kind {
            Bluetooth if !input => 0,
            Usb => 1,
            Headphones => 2,
            Speaker | Mic => 3,
            Line => 4,
            Bluetooth => 5,
            Virtual => 6,
            Hdmi => 7,
            Digital => 8,
        };
        let wanted = |d: &Dev, name: &str| self.choice[input as usize].as_ref().is_some_and(|(n, p)| n == name && *p == d.port);
        self.ports().filter(|(_, _, p)| p.input == input).min_by_key(|(d, name, p)| (!p.plugged, !wanted(d, name), rank(p))).map(|(d, _, _)| d)
    }

    fn port(&self, d: Dev) -> Option<&Port> {
        self.slots.get(d.card as usize)?.card.ports().get(d.port as usize)
    }

    fn after(&self, d: Dev) -> u32 {
        self.slots.get(d.card as usize).map_or(0, |s| s.card.after(d.port as usize))
    }

    fn line(&mut self, d: Dev) -> Option<&mut Line> {
        self.slots.get_mut(d.card as usize)?.lines.get_mut(d.port as usize)?.as_mut()
    }

    /// Monolite: la quota di un'app.
    pub fn grant(&mut self, app: u16, q: Quota) {
        self.quotas.retain(|x| x.0 != app);
        self.quotas.push((app, q));
    }

    /// Attacca un suono (o, su un ingresso, una registrazione) di `app` alla porta `to`. Ritorna il
    /// numero del suono.
    pub fn attach(&mut self, app: u16, to: To, cfg: Config, src: Source) -> Result<u32, Error> {
        let dev = match to {
            To::Port(d) => d,
            _ => self.default_port(to == To::In).ok_or(Error::Unsupported)?,
        };
        let input = self.port(dev).ok_or(Error::Unsupported)?.input;
        let quota = self.quota(app);
        if self.used(app) >= quota.streams as usize || matches!(&src, Source::Pipe(p) if p.cap() > quota.bytes as usize) {
            return Err(Error::NoSpace);
        }
        if cfg.ch == 0 || cfg.ch as usize > CH || (input && matches!(src, Source::Live(_))) {
            return Err(Error::Unsupported);
        }
        let seat = self.seat(dev, cfg)?;
        self.next += 1;
        self.streams.push(Stream { id: self.next, app, who: app as u8, to, input, seat, cfg, src, vol: Ramp { now: UNITY, to: UNITY }, gain: UNITY, held: false, calm: false, tap: None, frames: 0, starved: 0, fed: false, done: false });
        Ok(self.next)
    }

    /// Apre la porta, se serve, e prepara il passaggio da `cfg` a come lavora la scheda.
    fn seat(&mut self, dev: Dev, cfg: Config) -> Result<Seat, Error> {
        let port = *self.port(dev).ok_or(Error::Unsupported)?;
        // Nessun altro suono: la scheda va alla frequenza di questo, e non serve ricampionare.
        let want = self.slots[dev.card as usize].card.fit(dev.port as usize, cfg).ok_or(Error::Unsupported)?;
        let alone = !self.streams.iter().any(|s| s.seat.dev == dev);
        if self.line(dev).is_none_or(|l| alone && (l.cfg.rate != want.rate || l.cfg.fmt.bits() < want.fmt.bits() || l.cfg.ch < want.ch)) {
            self.open(dev, want)?;
        }
        let line = self.line(dev).ok_or(Error::Lost)?.cfg;
        let (from, to) = if port.input { (line, cfg) } else { (cfg, line) };
        let rate = Rate::new(from.ch as usize, from.rate, to.rate).ok_or(Error::Unsupported)?;
        let (n, made) = rate.most(BLOCK);
        let (own, out, sum) = if port.input { (made, made, made) } else { (n, BLOCK, 0) };
        Ok(Seat {
            dev,
            links: wire(&port, cfg.ch, line.ch),
            raw: vec![0; own * cfg.frame()].into(),
            tmp: vec![0; own * cfg.ch as usize].into(),
            out: vec![0; if rate.copies() { 0 } else { out * from.ch as usize }].into(),
            sum: vec![0; sum * cfg.ch as usize].into(),
            rate,
        })
    }

    fn open(&mut self, d: Dev, cfg: Config) -> Result<(), Error> {
        let s = &mut self.slots[d.card as usize];
        let (p, l) = (d.port as usize, &mut s.lines[d.port as usize]);
        let new = if s.card.ports()[p].input || s.card.own_volume(p) { UNITY } else { self.loud };
        let vol = l.take().map_or(Ramp { now: new, to: new }, |l| {
            s.card.close(p);
            l.vol
        });
        s.card.open(p, cfg)?;
        let size = (s.card.ring(p).len() / cfg.frame()) as u64;
        // Prima stima: 3 ms; poi conta ciò che si vede.
        let jump = (cfg.rate as u64 * 3 / 1000) << 16;
        let clean = s.card.raw_mic(p).then(|| Clean::new(cfg));
        *l = Some(Line { cfg, size, at: 0, pos: 0, jump, calm: false, vol, dither: Dither::new(), xruns: 0, since: None, idle_us: 0, warm: Self::WARM_US, clean });
        Ok(())
    }

    fn stream(&mut self, id: u32) -> Option<&mut Stream> {
        self.streams.iter_mut().find(|s| s.id == id)
    }

    /// Stacca un suono: sfuma in un blocco, poi `rest` lo libera. O toglie un ascolto MIDI.
    pub fn detach(&mut self, id: u32) {
        self.ears.retain(|e| e.id != id);
        if let Some(s) = self.stream(id) {
            (s.vol.to, s.done) = (0, true);
            if let Some(from) = s.tap.as_ref().map(|t| t.from) {
                self.detach(from);
            }
        }
    }

    /// Il suono `id` è per `who`, un numero di chi tiene i conti del tempo (di suo, quello dell'app).
    pub fn own(&mut self, id: u32, who: u8) {
        if let Some(s) = self.stream(id) {
            s.who = who;
        }
    }

    /// Per chi lavora il giro adesso: chi suona, se è uno solo; se no 0, il sistema.
    pub fn whose(&self) -> u8 {
        let mut v = self.streams.iter().filter(|s| !s.still()).map(|s| s.who);
        v.next().filter(|&a| v.all(|b| b == a)).unwrap_or(0)
    }

    /// Volume di un suono, Q16 (`UNITY` = com'è).
    pub fn volume(&mut self, id: u32, gain: i32) {
        if let Some(s) = self.stream(id).filter(|s| !s.done) {
            s.gain = gain.clamp(0, 4 * UNITY);
            s.vol.to = if s.held { 0 } else { s.gain };
        }
    }

    /// Un brano o un filmato, che nessuno suona dal vivo: finché sulla porta ci sono solo suoni così la
    /// scheda ne ha pronti 25 ms, e un ritardo della macchina non si sente.
    pub fn calm(&mut self, id: u32) {
        if let Some(s) = self.stream(id) {
            s.calm = true;
        }
    }

    /// Ferma un suono dov'è (sfuma in un blocco), o lo fa ripartire. Una porta con soli suoni fermi riposa.
    pub fn hold(&mut self, id: u32, on: bool) {
        let Some(s) = self.stream(id).filter(|s| !s.done && s.held != on) else { return };
        (s.held, s.vol.to) = (on, if on { 0 } else { s.gain });
        if s.frames == 0 {
            s.vol.now = 0; // mai partito: niente da sfumare
        }
        let d = s.seat.dev;
        if !on && self.line(d).is_none() {
            self.settle();
        }
    }

    /// Il volume del computer: ogni uscita, anche quelle che si apriranno.
    pub fn loud(&mut self, gain: i32) {
        self.loud = gain.clamp(0, 4 * UNITY);
        for s in &mut self.slots {
            for (p, l) in s.lines.iter_mut().enumerate().filter(|x| !s.card.ports()[x.0].input) {
                l.iter_mut().for_each(|l| l.vol.to = if s.card.own_volume(p) { UNITY } else { self.loud });
            }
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

    /// Ascolto diretto: ciò che entra da `from` passa da `by` ed esce da `to` nello stesso giro, anche se sono
    /// schede diverse. Si toglie con `detach`. `cfg`: frequenza e canali di `by`.
    pub fn monitor(&mut self, app: u16, from: To, to: To, cfg: Config, by: Box<dyn Play>) -> Result<u32, Error> {
        let cfg = Config { fmt: Fmt::S32, ..cfg };
        let pipe = Pipe::new(cfg.rate as usize / 20 * cfg.frame());
        let from = self.attach(app, from, cfg, Source::Pipe(pipe.clone()))?;
        match self.attach(app, to, cfg, Source::Live(by)) {
            Ok(id) if !self.stream(id).is_some_and(|s| s.input) => {
                self.stream(id).unwrap().tap = Some(Tap::new(from, pipe, cfg.rate));
                self.guard();
                Ok(id)
            }
            r => {
                self.detach(from);
                r
            }
        }
    }

    /// Da richiamare quando un suono cambia porta.
    fn guard(&mut self) {
        let kind = |e: &Engine, id| e.streams.iter().find(|s| s.id == id).and_then(|s| e.port(s.seat.dev)).map(|p| p.kind);
        for i in 0..self.streams.len() {
            let s = &self.streams[i];
            let Some(from) = s.tap.as_ref().map(|t| t.from) else { continue };
            let howl = matches!((kind(self, from), kind(self, s.id)), (Some(Kind::Mic | Kind::Usb | Kind::Bluetooth), Some(Kind::Speaker)));
            self.streams[i].tap.as_mut().unwrap().howl = howl;
        }
    }

    /// Ascolto diretto messo a tacere: il microfono sentirebbe gli altoparlanti. Con le cuffie si riaccende da sé.
    pub fn howls(&self, id: u32) -> bool {
        self.streams.iter().any(|s| s.id == id && s.tap.as_ref().is_some_and(|t| t.howl))
    }

    /// Fotogrammi presi finora a un suono (`Status::frames`, anche a porta chiusa).
    pub fn taken(&self, id: u32) -> u64 {
        self.streams.iter().find(|s| s.id == id).map_or(0, |s| s.frames)
    }

    /// Qualcuno sta ascoltando un ingresso: il sistema accende il segno del microfono.
    pub fn recording(&self) -> bool {
        self.streams.iter().any(|s| s.input && !s.held && !s.done)
    }

    /// Con un ingresso (`monitor`) il ritardo è tutto, da ciò che entra a ciò che esce.
    pub fn status(&self, id: u32) -> Option<Status> {
        let s = self.streams.iter().find(|s| s.id == id)?;
        let l = self.slots.get(s.seat.dev.card as usize)?.lines.get(s.seat.dev.port as usize)?.as_ref()?;
        let filter = s.seat.rate.delay() as u64 * 1_000_000 / s.cfg.rate as u64;
        let wait = s.tap.as_ref().map_or(0, |t| (t.wait(s.cfg.frame()) as u64 * 1_000_000 / s.cfg.rate as u64) as u32 + self.status(t.from).map_or(0, |i| i.delay_us));
        Some(Status { frames: s.frames, delay_us: l.delay_us(self.port(s.seat.dev)?) + self.after(s.seat.dev) + filter as u32 + wait, starved: s.starved })
    }

    pub fn health(&self, d: Dev) -> Option<Health> {
        let l = self.slots.get(d.card as usize)?.lines.get(d.port as usize)?.as_ref()?;
        let real_hz = l.since.and_then(|(t, p)| (t >= 1_000_000).then(|| (p * 1_000_000 / t) as u32));
        let p = self.port(d)?;
        Some(Health { cfg: l.cfg, lead: l.lead(p) as u32, delay_us: l.delay_us(p) + self.after(d), xruns: l.xruns, real_hz })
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
        if let Some(Stream { src: Source::Pipe(p), held, vol, .. }) = self.stream(id) {
            p.clear();
            if *held {
                vol.now = 0; // ciò che sfumava non c'è più
            }
        }
    }

    /// Vero se il giro ha qualcosa da fare.
    pub fn busy(&self) -> bool {
        self.slots.iter().any(|s| s.lines.iter().any(Option::is_some) || !s.card.keys().is_empty())
    }

    /// Un giro. Dentro l'interrupt: niente memoria presa o resa. `dt_us` è il tempo dal giro prima.
    pub fn tick(&mut self, dt_us: u64) {
        self.clock += dt_us;
        let Engine { slots, streams, ears, house, clock, acc, tmp, .. } = self;
        let (acc, tmp) = (&mut acc[..], &mut tmp[..]);
        // Prima il MIDI: una nota appena arrivata suona già in questo giro.
        for (c, Slot { card, said, .. }) in slots.iter_mut().enumerate().filter(|s| !s.1.card.keys().is_empty()) {
            while said.front().is_some_and(|&(p, m)| card.say(p, m)) {
                said.pop_front();
            }
            while let Some((port, msg)) = card.hear() {
                tell(ears, *house, streams, Heard { at_us: *clock, from: Dev { card: c as u8, port }, msg });
            }
        }
        // Poi gli ingressi, e per ultime le uscite: ciò che è entrato esce in questo stesso giro.
        for input in [true, false] {
            for (c, Slot { card, lines, .. }) in slots.iter_mut().enumerate() {
                for (p, l) in lines.iter_mut().enumerate() {
                    let port = card.ports()[p];
                    let Some(l) = l.as_mut().filter(|_| port.input == input) else { continue };
                    let Ok(pos) = card.pos(p) else { continue };
                    l.clock(pos, dt_us);
                    let dev = Dev { card: c as u8, port: p as u8 };
                    let mut mine = streams.iter().filter(|s| s.seat.dev == dev && !s.still()).peekable();
                    l.idle_us = if mine.peek().is_some() { 0 } else { l.idle_us + dt_us };
                    l.calm = l.idle_us == 0 && mine.all(|s| s.calm);
                    if input {
                        l.capture(card.ring(p), streams, dev, tmp);
                    } else {
                        l.fill(card.ring(p), l.lead(&port), streams, dev, acc, tmp);
                    }
                    card.commit(p, l.at);
                }
            }
        }
    }

    /// Fuori dal giro, ogni tanto: libera i suoni finiti, chiude le porte che riposano, ascolta le
    /// prese. Vero se le porte sono cambiate.
    pub fn rest(&mut self) -> bool {
        // Chi stava su una scheda staccata non sfuma: nessuno lo suona più.
        let gone = |s: &Stream| self.slots[s.seat.dev.card as usize].gone();
        self.streams.retain(|s| !(s.done && (s.vol.now == 0 || gone(s))));
        self.ears.retain(|e| !matches!(e.ear, Ear::Live(id) if self.streams.iter().all(|s| s.id != id)));
        let mut changed = false;
        for (k, s) in self.slots.iter_mut().enumerate() {
            if !s.card.alive() {
                for p in (0..s.lines.len()).filter(|&p| s.lines[p].is_some()) {
                    s.card.close(p);
                }
                // I tasti rimasti giù non si alzeranno più.
                for (p, _) in s.card.keys().iter().enumerate().filter(|k| *k.1) {
                    for ch in 0..16 {
                        tell(&self.ears, self.house, &mut self.streams, Heard { at_us: self.clock, from: Dev { card: k as u8, port: p as u8 }, msg: Msg::hush(ch) });
                    }
                }
                let name = String::from(s.card.name());
                *s = Slot { card: Box::new(Gone(name)), lines: Vec::new(), said: VecDeque::new() };
                changed = true;
                continue;
            }
            for (p, l) in s.lines.iter_mut().enumerate() {
                let phone = s.card.ports().get(p).is_some_and(|p| p.input && p.kind == Kind::Bluetooth);
                // Chi l'ha appena ripresa può non aver ancora avuto il suo giro, che azzera il riposo.
                let used = self.streams.iter().any(|s| s.seat.dev == Dev { card: k as u8, port: p as u8 } && !s.still());
                if !used && l.as_ref().is_some_and(|l| l.idle_us > if phone { Self::EAR_US } else { Self::REST_US }) {
                    s.card.close(p);
                    *l = None;
                }
            }
            changed |= s.card.poll();
            // Una porta può nascere dopo: un chip che si presenta quando il suo bus si accende.
            s.lines.resize_with(s.card.ports().len().max(s.lines.len()), || None);
        }
        if changed {
            self.settle();
        }
        changed
    }

    /// Ogni suono va dove vuole stare; se quella porta non c'è, o non ne ha scelta una, dove si sente adesso.
    fn settle(&mut self) {
        // Casse collegate o tolte: la porta si riapre coi canali che servono.
        for (c, Slot { card, lines, .. }) in self.slots.iter_mut().enumerate() {
            for (p, line) in lines.iter_mut().enumerate() {
                let (Some(l), Some(port)) = (&*line, card.ports().get(p)) else { continue };
                let most = self.streams.iter().filter(|s| s.seat.dev == Dev { card: c as u8, port: p as u8 }).map(|s| s.cfg).max_by_key(|c| c.ch);
                let ch = most.and_then(|m| port.fit(m)).map_or(l.cfg.ch, |m| m.ch);
                if ch > l.cfg.ch || port.ch >> (l.cfg.ch - 1) & 1 == 0 {
                    card.close(p);
                    *line = None;
                }
            }
        }
        for i in 0..self.streams.len() {
            let s = &self.streams[i];
            let cfg = s.cfg;
            let own = if let To::Port(d) = s.to { Some(d).filter(|d| self.port(*d).is_some()) } else { None };
            let (input, done, now) = (s.input, s.done, s.seat.dev);
            let Some(d) = own.or_else(|| self.default_port(input)).filter(|d| !done && (*d != now || self.line(*d).is_none())) else { continue };
            if let Ok(seat) = self.seat(d, cfg) {
                self.streams[i].seat = seat;
            }
        }
        self.guard();
    }
}

impl Slot {
    /// Staccata: non ha più niente.
    fn gone(&self) -> bool {
        self.card.ports().is_empty() && self.card.keys().is_empty() && !self.card.late()
    }
}

/// Dà un messaggio MIDI a chi ascolta la sua presa; se non c'è nessuno, allo strumento di casa.
fn tell(ears: &[Listener], house: Option<u32>, streams: &mut [Stream], h: Heard) {
    let mut live = |id: u32| {
        if let Some(Source::Live(g)) = streams.iter_mut().find(|s| s.id == id).map(|s| &mut s.src) {
            g.midi(h.msg);
        }
    };
    let mut heard = false;
    for e in ears.iter().filter(|e| e.from.is_none_or(|d| d == h.from)) {
        heard = true;
        match &e.ear {
            Ear::Pipe(p) => h.put(p),
            Ear::Live(id) => live(*id),
        }
    }
    if let Some(id) = house.filter(|_| !heard) {
        live(id);
    }
}

impl Line {
    /// Anticipo da tenere: una volta e mezza il salto più lungo, più ciò che la scheda si porta avanti.
    fn lead(&self, p: &Port) -> u64 {
        let start = if self.warm > 0 || self.calm { self.cfg.rate as u64 / 40 } else { 0 };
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
            for s in streams.iter_mut().filter(|s| s.seat.dev == dev && !s.still()) {
                s.render(acc, n, ch);
            }
            let g = self.vol;
            self.vol.now = g.to;
            if g.now == UNITY && g.to == UNITY {
                acc.iter().zip(&mut *tmp).for_each(|(a, o)| *o = clip(*a));
            } else {
                for (f, (a, o)) in acc.chunks_exact(ch).zip(tmp.chunks_exact_mut(ch)).enumerate() {
                    let g = g.at(f, n) as i64;
                    a.iter().zip(o).for_each(|(a, o)| *o = clip((*a >> 2) * g >> 14));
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
            if let Some(c) = &mut self.clean {
                c.run(&mut tmp[..n * ch]);
            }
            for s in streams.iter_mut().filter(|s| s.seat.dev == dev && !s.done) {
                s.record(&tmp[..n * ch], ch);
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
    /// Finito o in pausa, e già sfumato.
    fn still(&self) -> bool {
        (self.done || self.held) && self.vol.now == 0
    }

    /// `n` fotogrammi del suono sommati in `acc`, che ha `ch` canali.
    fn render(&mut self, acc: &mut [i64], n: usize, ch: usize) {
        let sc = self.cfg.ch as usize;
        let Seat { rate, links, raw, tmp, out, .. } = &mut self.seat;
        let need = rate.need(n);
        let input = &mut tmp[..need * sc];
        match &mut self.src {
            Source::Pipe(p) => {
                let frame = self.cfg.frame();
                let got = (p.len() / frame).min(need);
                p.read(&mut raw[..got * frame]);
                self.cfg.fmt.read(&raw[..got * frame], input);
                input[got * sc..].fill(0);
                self.frames += got as u64;
                self.fed |= got > 0;
                self.starved += (self.fed as usize * (need - got)) as u64;
            }
            Source::Live(g) => {
                if let Some(t) = &mut self.tap {
                    t.read(raw, input, sc);
                    if t.howl {
                        input.fill(0);
                    }
                }
                if !g.play(input, sc) {
                    (self.vol.to, self.done) = (0, true);
                }
                self.frames += need as u64;
            }
        }
        let v = self.vol;
        self.vol.now = v.to;
        if rate.copies() {
            return mix(acc, ch, input, sc, links, v, 0);
        }
        let out = &mut out[..n * sc];
        rate.run(input, out);
        mix(acc, ch, out, sc, links, v, 1);
    }

    /// Fotogrammi appena registrati (coi canali della porta, `ch`) verso il tubo di chi ascolta.
    fn record(&mut self, input: &[i32], ch: usize) {
        let Stream { cfg, src: Source::Pipe(p), seat: Seat { rate, links, raw, tmp, out, sum, .. }, vol, frames, starved, .. } = self else { return };
        let (sc, frame, v) = (cfg.ch as usize, cfg.frame(), *vol);
        vol.now = v.to;
        let (got, up) = if rate.copies() {
            (input, 0)
        } else {
            let n = rate.feed(input, out);
            (&out[..n * ch], 1)
        };
        let n = got.len() / ch;
        let (sum, tmp) = (&mut sum[..n * sc], &mut tmp[..n * sc]);
        sum.fill(0);
        mix(sum, sc, got, ch, links, v, up);
        sum.iter().zip(&mut *tmp).for_each(|(s, t)| *t = clip(*s));
        // Un fotogramma entra tutto o niente: i canali non si scambiano mai.
        let fit = n.min(p.room() / frame);
        cfg.fmt.write(&tmp[..fit * sc], raw, &mut Dither::new());
        p.write(&raw[..fit * frame]);
        *frames += fit as u64;
        *starved += (n - fit) as u64;
    }
}

fn clip(v: i64) -> i32 {
    v.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

/// Somma `src` (di `sc` canali) in `acc` (di `ch`) seguendo i collegamenti. `up`: 1 se i campioni sono dimezzati.
fn mix(acc: &mut [i64], ch: usize, src: &[i32], sc: usize, links: &[Link], v: Ramp, up: u32) {
    fn add<'a>(pairs: impl Iterator<Item = (&'a i32, &'a mut i64)>, g: i64, up: u32) {
        if g == UNITY as i64 {
            pairs.for_each(|(s, d)| *d += (*s as i64) << up);
        } else {
            pairs.for_each(|(s, d)| *d += *s as i64 * g >> (16 - up));
        }
    }
    let gain = |v: i32, l: &Link| v as i64 * l.gain as i64 >> 16;
    let level = v.now == v.to;
    // Ogni canale nel suo, tutti uguali: una fila sola.
    if level && sc == ch && links.len() == ch && links.iter().enumerate().all(|(i, l)| (l.from as usize, l.to as usize, l.gain) == (i, i, links[0].gain)) {
        return add(src.iter().zip(acc), gain(v.to, &links[0]), up);
    }
    let n = src.len() / sc;
    for l in links.iter().filter(|l| (l.from as usize) < sc && (l.to as usize) < ch) {
        // Con pochi campioni il cambio di frequenza può non darne ancora nessuno: `src` vuoto.
        let pairs = src.get(l.from as usize..).unwrap_or(&[]).iter().step_by(sc).zip(acc[l.to as usize..].iter_mut().step_by(ch));
        if level {
            add(pairs, gain(v.to, l), up);
        } else {
            pairs.enumerate().for_each(|(i, (s, d))| *d += (*s as i64) * gain(v.at(i, n), l) >> (16 - up));
        }
    }
}

#[cfg(test)]
mod vuoto {
    use super::*;

    /// Il microfono stereo a 96 kHz per chi registra mono a 8 kHz: un blocco corto non dà nemmeno un campione.
    #[test]
    fn mescolare_niente_non_si_rompe() {
        let v = Ramp { now: UNITY, to: UNITY };
        mix(&mut [], 1, &[], 2, &[Link { from: 1, to: 0, gain: UNITY }], v, 1);
    }
}
