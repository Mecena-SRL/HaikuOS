//! Audio dei Mac col chip T2 (funzione PCI 106b:1803): altoparlanti, microfoni e presa delle cuffie. Il
//! suono non passa da registri ma da messaggi, su due code del BCE (`Link`), e da una memoria condivisa:
//! le uscite sono anelli nella memoria del T2, gli ingressi anelli nella nostra. A ogni giro dell'anello il
//! T2 manda l'ora esatta in cui è ripartito: da lì si ricava la posizione, senza chiedere niente.
//!
//! Protocollo studiato dai fatti pubblici del driver Linux apple-bce (GPL: nessuna riga copiata), in
//! `docs/audio-t2.md`. Provato solo contro un T2 finto (`tests/t2.rs`).

use alloc::{boxed::Box, vec, vec::Vec};

use crate::fmt::{Dither, Fmt};
use crate::hal::{rates, Card, Config, Error, Kind, Mem, Port};
use crate::speaker::Speaker;

/// Ciò che il driver chiede al resto del T2.
pub trait Link: Send {
    /// Registro generale `n` (BAR4, da 0xC000).
    fn reg(&self, n: usize) -> u32;
    /// Accoda un messaggio. Falso: la coda è piena.
    fn send(&mut self, m: &[u8]) -> bool;
    /// Copia in `m` il prossimo messaggio arrivato e ne dice la lunghezza. Se non c'è posto per rispondere,
    /// niente.
    fn recv(&mut self, m: &mut [u8]) -> Option<usize>;
    /// Memoria che non si rende più: il T2 ci scrive finché è acceso.
    fn dma(&mut self, bytes: usize) -> Option<Mem>;
    /// L'orologio che il T2 riceve da noi, in nanosecondi.
    fn now(&self) -> u64;
}

const SIGN: u32 = 0x1987_0423;
/// Tipi di messaggio e numeri dei comandi; la risposta ha quasi sempre il numero dopo.
const COMMAND: u8 = 1;
const REPLY: u8 = 2;
const NOTICE: u8 = 3;
const START: u32 = 0;
const STOP: u32 = 2;
const STAMP: u32 = 4;
const STAMPED: u32 = 34;
const GET: u32 = 7;
const LISTEN: u32 = 11;
const CHANGED: u32 = 13;
const RANGES: u32 = 18;
const INPUTS: u32 = 24;
const OUTPUTS: u32 = 26;
const REMOTE: u32 = 32;
const ALIVE: u32 = 100;
const DEVICES: u32 = 101;
const BOOT: u32 = 104;
/// Intestazione: etichetta, tipo, dispositivo, numero, stato. Poi i dati, senza spazi in mezzo.
const HEAD: usize = 21;
const LONG: usize = 512;

const fn tag(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}
const GLOB: u32 = tag(b"glob");
const INPT: u32 = tag(b"inpt");
const OUTP: u32 = tag(b"outp");

/// Memoria condivisa: 20 dispositivi da 48 620 byte, ognuno col nome, il numero di flussi e 5 flussi per verso.
const FIRST: usize = 16;
const DEVICE: usize = 48_620;
const FLOWS: usize = 128;
const FLOW: usize = 4836;
const ROOM: usize = 20;
/// Fotogrammi dell'anello di un ingresso, come nel driver Linux.
const TAPE: usize = 16_640;

struct Text([u8; 128], usize);

impl Text {
    const EMPTY: Text = Text([0; 128], 0);
    fn new(tag: [u8; 4], kind: u8, dev: u64, msg: u32) -> Text {
        Text::EMPTY.put(&tag).put(&[kind]).put(&dev.to_le_bytes()).put(&msg.to_le_bytes()).put(&[0; 4])
    }
    fn put(mut self, b: &[u8]) -> Text {
        self.0[self.1..self.1 + b.len()].copy_from_slice(b);
        self.1 += b.len();
        self
    }
    fn bytes(&self) -> &[u8] {
        &self.0[..self.1]
    }
}

fn u32at(b: &[u8], i: usize) -> u32 {
    b.get(i..i + 4).map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()))
}
fn u64at(b: &[u8], i: usize) -> u64 {
    u32at(b, i) as u64 | (u32at(b, i + 4) as u64) << 32
}

/// La posizione, dalle ore d'inizio di ogni giro dell'anello. In mezzo si va alla frequenza sulla carta: in
/// un giro l'errore è di pochi fotogrammi.
struct Clock {
    size: i64,
    /// Nanosecondi per giro.
    turn: i64,
    /// Inizio dell'ultimo giro: ora, e fotogrammi fino a lì.
    last: Option<(i64, i64)>,
    since: i64,
    pos: i64,
}

impl Clock {
    fn new(size: usize, rate: u32, now: u64) -> Clock {
        Clock { size: size as i64, turn: size as i64 * 1_000_000_000 / rate as i64, last: None, since: now as i64, pos: 0 }
    }

    fn stamp(&mut self, at: i64) {
        let Some((t, n)) = self.last else { return self.last = Some((at, 0)) };
        // Un messaggio perso vale un giro in più. Un'ora ripetuta o che torna indietro non conta.
        let turns = (at - t + self.turn / 2) / self.turn;
        if turns > 0 {
            self.last = Some((at, n + turns * self.size));
        }
    }

    fn pos(&mut self, now: u64) -> Result<u64, Error> {
        let now = now as i64;
        if now - self.last.map_or(self.since, |l| l.0) > (self.turn * 4).max(2_000_000_000) {
            return Err(Error::Lost);
        }
        if let Some((t, n)) = self.last {
            self.pos = self.pos.max(n + (now - t) * self.size / self.turn);
        }
        Ok(self.pos as u64)
    }
}

/// Dove sta l'anello di un dispositivo.
enum Ring {
    /// Nella memoria del T2: da dove.
    Theirs(usize),
    Ours(Mem),
}

struct Unit {
    id: u64,
    input: bool,
    rate: u32,
    ch: usize,
    fmt: Fmt,
    ring: Ring,
    /// Fotogrammi dell'anello.
    size: usize,
    /// Ha una presa, e il suo stato va richiesto.
    jack: bool,
    ask: bool,
    run: Option<Run>,
}

/// Una porta aperta.
struct Run {
    clock: Clock,
    /// Uscite: ciò che scrive il motore, a 32 bit, e fin dove è già passato al T2.
    soft: Vec<u8>,
    sent: u64,
    voice: Option<Speaker>,
    dither: Dither,
}

pub struct T2 {
    link: Box<dyn Link>,
    shared: Mem,
    units: Vec<Unit>,
    ports: Vec<Port>,
    turn: u16,
    /// Etichetta della risposta che si aspetta, e quanti byte ne sono arrivati in `reply`.
    want: Option<[u8; 4]>,
    got: usize,
    reply: [u8; LONG],
    greeted: bool,
    here: bool,
}

impl T2 {
    /// Saluta il T2, chiede che cosa c'è e prepara gli anelli. `shared` è la BAR0. L'errore dice il passo.
    pub fn new(link: Box<dyn Link>, shared: Mem) -> Result<T2, &'static str> {
        let base = link.reg(2) as usize;
        if link.reg(1) != SIGN || link.reg(0) < 3 {
            return Err("firma o versione dei registri");
        }
        if !base.is_multiple_of(4) || base + FIRST + ROOM * DEVICE > shared.len || shared.get(base + 4) != SIGN {
            return Err("firma della memoria condivisa");
        }
        let mut t = T2 { link, shared, units: Vec::new(), ports: Vec::new(), turn: 0, want: None, got: 0, reply: [0; LONG], greeted: false, here: true };
        t.hello();
        let end = t.link.now() + 1_000_000_000;
        while !t.greeted {
            t.pump();
            if t.link.now() > end {
                return Err("nessuna risposta al saluto");
            }
        }
        t.call(0, DEVICES, &[]).ok_or("elenco dei dispositivi")?;
        let ids: Vec<u64> = (0..(u64at(&t.reply, HEAD) as usize).min(ROOM)).map(|i| u64at(&t.reply, HEAD + 8 + 8 * i)).collect();
        for id in ids {
            t.meet(id, base);
        }
        if t.units.is_empty() {
            return Err("nessun dispositivo che sappiamo usare");
        }
        t.call(0, REMOTE, &2u64.to_le_bytes()).ok_or("permesso di suonare")?;
        Ok(t)
    }

    fn hello(&mut self) {
        let m = Text::new(self.label(), NOTICE, 0, ALIVE).put(&1u32.to_le_bytes()).put(&3u32.to_le_bytes());
        self.link.send(m.bytes());
    }

    fn label(&mut self) -> [u8; 4] {
        self.turn = (self.turn + 1) % 1000;
        let d = |n: u16| b'0' + (self.turn / n % 10) as u8;
        [b'S', d(100), d(10), d(1)]
    }

    /// Un comando e la sua risposta, in `reply`. Mai dal giro del motore.
    fn call(&mut self, dev: u64, msg: u32, data: &[u8]) -> Option<()> {
        let tag = self.label();
        let m = Text::new(tag, COMMAND, dev, msg).put(data);
        (self.want, self.got) = (Some(tag), 0);
        let end = self.link.now() + 500_000_000;
        let mut sent = false;
        while self.got == 0 && self.link.now() < end {
            sent = sent || self.link.send(m.bytes());
            self.pump();
            core::hint::spin_loop();
        }
        self.want = None;
        (self.got > 0 && u32at(&self.reply, 13) == msg + 1 && u32at(&self.reply, 17) == 0).then_some(())
    }

    /// Chiede (`GET`) una proprietà o di sapere quando cambia (`LISTEN`).
    fn about(&mut self, msg: u32, dev: u64, of: u64, scope: u32, what: u32) -> Option<()> {
        let ask = Text::EMPTY.put(&of.to_le_bytes()).put(&[0; 4]).put(&scope.to_le_bytes()).put(&what.to_le_bytes());
        let ask = if msg == GET { ask.put(&[0; 8]) } else { ask };
        self.call(dev, msg, ask.bytes())
    }

    fn get(&mut self, dev: u64, of: u64, scope: u32, what: u32) -> Option<&[u8]> {
        self.about(GET, dev, of, scope, what)?;
        let n = u64at(&self.reply, HEAD + 20) as usize;
        self.reply[..self.got].get(HEAD + 28..)?.get(..n)
    }

    fn plugged(&mut self, id: u64, scope: u32) -> bool {
        self.get(id, id, scope, tag(b"jack")).is_some_and(|b| u32at(b, 0) != 0)
    }

    /// Un dispositivo: nome, formato, anello. Chi non si capisce si lascia stare.
    fn meet(&mut self, id: u64, base: usize) -> Option<()> {
        let uid = self.get(id, id, GLOB, tag(b"uid "))?;
        let uid = &uid[..uid.iter().position(|c| *c == 0).unwrap_or(uid.len())];
        let (input, kind, jack) = match uid {
            b"Speaker" => (false, Kind::Speaker, false),
            b"Digital Mic" => (true, Kind::Mic, false),
            b"Codec Output" => (false, Kind::Headphones, true),
            b"Codec Input" => (true, Kind::Mic, true),
            _ => return None,
        };
        let name = Text::EMPTY.put(uid);
        let scope = if input { INPT } else { OUTP };
        self.call(id, if input { INPUTS } else { OUTPUTS }, &[])?;
        if u64at(&self.reply, HEAD) == 0 {
            return None;
        }
        let flow = u64at(&self.reply, HEAD + 8);
        // Il formato, come lo descrive CoreAudio: frequenza in virgola mobile, poi otto numeri.
        let f: [u8; 40] = self.get(id, flow, GLOB, tag(b"pft "))?.try_into().ok()?;
        let rate = f64::from_bits(u64at(&f, 0)) as u32;
        let (flags, ch, bits) = (u32at(&f, 12), u32at(&f, 28) as usize, u32at(&f, 32));
        if u32at(&f, 8) != tag(b"lpcm") || flags & 0b10_0010 != 0 || !(1..=8).contains(&ch) || rates(&[rate]) == 0 {
            return None;
        }
        let fmt = match (flags & 1 != 0, bits, u32at(&f, 24) as usize / ch) {
            (true, 32, 4) => Fmt::F32,
            (true, 64, 8) => Fmt::F64,
            (false, 16, 2) => Fmt::S16,
            (false, 24, 3) => Fmt::S24,
            (false, 24, 4) if flags & 16 == 0 => Fmt::S24Lo,
            (false, 20..=32, 4) => Fmt::S32,
            _ => return None,
        };
        // Quanto il T2 si porta avanti rispetto all'ora che dà: lo dice lui, o si sta larghi.
        let ms = rate / 1000;
        let ahead = match self.get(id, id, scope, tag(b"saft")) {
            Some(b) if b.len() == 4 => (u32at(b, 0).min(rate) + ms).clamp(3 * ms, 20 * ms),
            _ => 10 * ms,
        };
        let frame = ch * fmt.bytes();
        let seat = self.seat(base, &name.0)?;
        let (ring, size) = if input {
            let m = self.link.dma(TAPE * frame)?;
            for (i, v) in [1, m.bus as u32, (m.bus >> 32) as u32, (TAPE * frame) as u32, 0].into_iter().enumerate() {
                self.shared.put(seat + FLOWS + 4 + 4 * i, v);
            }
            self.shared.put(seat + FLOWS, self.shared.get(seat + FLOWS) & 0xFF00 | 1);
            self.call(id, RANGES, &[])?;
            (Ring::Ours(m), TAPE)
        } else {
            let flow = seat + FLOWS + 4 + 5 * FLOW;
            let (from, len) = (self.shared.get(flow + 4) as usize, self.shared.get(flow + 12) as usize);
            let fits = from.is_multiple_of(4) && len.is_multiple_of(frame) && from + len <= self.shared.len && len / frame >= rate as usize / 50;
            if self.shared.get(flow) as u8 == 0 || !fits {
                return None;
            }
            (Ring::Theirs(from), len / frame)
        };
        let plugged = !jack || self.plugged(id, scope);
        if jack {
            self.about(LISTEN, id, id, scope, tag(b"jack"));
        }
        // Chi ha più di due altoparlanti riceve stereo: li divide il filtro, o suona solo la prima coppia.
        let ports = if input { ch } else { ch.min(2) };
        self.ports.push(Port { input, kind, ch: 1 << (ports - 1), loose: false, rates: rates(&[rate]), fmts: if input { fmt } else { Fmt::S32 }.bit(), plugged, fifo: ahead as u16 });
        self.units.push(Unit { id, input, rate, ch, fmt, ring, size, jack, ask: false, run: None });
        self.hush(self.units.len() - 1);
        Some(())
    }

    /// Il posto di un dispositivo nella memoria condivisa, cercato per nome; se manca se ne aggiunge uno.
    fn seat(&mut self, base: usize, name: &[u8; 128]) -> Option<usize> {
        let n = self.shared.get(base + 12) as usize & 0xFF;
        let at = |k: usize| base + FIRST + k * DEVICE;
        let word = |i: usize| u32at(name, i * 4);
        // Dopo lo zero del nome può esserci qualunque cosa.
        let same = |k: &usize| name.iter().enumerate().take_while(|(i, _)| *i == 0 || name[i - 1] != 0).all(|(i, c)| (self.shared.get(at(*k) + i / 4 * 4) >> (i % 4 * 8)) as u8 == *c);
        if let Some(k) = (0..n.min(ROOM)).find(same) {
            return Some(at(k));
        }
        if n >= ROOM {
            return None;
        }
        (0..32).for_each(|i| self.shared.put(at(n) + 4 * i, word(i)));
        self.shared.put(at(n) + FLOWS, 0);
        self.shared.put(base + 12, n as u32 + 1);
        Some(at(n))
    }

    /// Silenzio in tutto l'anello di un'uscita.
    fn hush(&mut self, port: usize) {
        let u = &self.units[port];
        if let Ring::Theirs(from) = u.ring {
            (from..from + u.size * u.ch * u.fmt.bytes()).step_by(4).for_each(|i| self.shared.put(i, 0));
        }
    }

    /// Legge i messaggi arrivati. Anche dal giro del motore: niente attese, niente memoria.
    fn pump(&mut self) {
        let mut m = [0; LONG];
        while let Some(n) = self.link.recv(&mut m) {
            let (n, now) = (n.min(LONG), self.link.now());
            if n < HEAD {
                continue;
            }
            let tag: [u8; 4] = [m[0], m[1], m[2], m[3]];
            let unit = self.units.iter_mut().find(|u| u.id == u64at(&m, 5));
            match (m[4], u32at(&m, 13)) {
                (REPLY, _) if self.want == Some(tag) => (self.reply, self.got) = (m, n),
                (COMMAND, STAMP) => {
                    if let Some(Unit { input, run: Some(r), .. }) = unit {
                        // Per gli ingressi vale quando arriva il messaggio, come fa Linux; così anche se
                        // l'ora del T2 è lontana dalla nostra.
                        let at = u64at(&m, HEAD) as i64;
                        let far = (at - now as i64).abs() > r.clock.turn;
                        r.clock.stamp(if *input || far { now as i64 } else { at });
                    }
                    self.link.send(Text::new(tag, REPLY, 0, STAMPED).bytes());
                }
                (NOTICE, ALIVE) => self.greeted = true,
                (NOTICE, BOOT) => self.hello(),
                (_, CHANGED) => {
                    if let Some(u) = unit {
                        u.ask = u.jack;
                    }
                }
                _ => {}
            }
        }
    }
}

impl Card for T2 {
    fn name(&self) -> &str {
        "Apple T2"
    }

    fn ports(&self) -> &[Port] {
        &self.ports
    }

    fn open(&mut self, port: usize, c: Config) -> Result<(), Error> {
        self.close(port);
        if !self.here {
            return Err(Error::Lost);
        }
        let now = self.link.now();
        let u = &mut self.units[port];
        let (id, six) = (u.id, self.ports[port].kind == Kind::Speaker && u.ch == Speaker::CH);
        u.run = Some(Run {
            clock: Clock::new(u.size, u.rate, now),
            soft: vec![0; if u.input { 0 } else { u.size * c.frame() }],
            sent: 0,
            voice: six.then(|| Speaker::new(u.rate)),
            dither: Dither::new(),
        });
        if self.call(id, START, &[]).is_none() {
            self.units[port].run = None;
            return Err(Error::Lost);
        }
        // Partendo il T2 può sporcare l'inizio dell'anello.
        self.hush(port);
        Ok(())
    }

    fn close(&mut self, port: usize) {
        if self.units[port].run.take().is_some() && self.here {
            self.call(self.units[port].id, STOP, &[]);
            self.hush(port);
        }
    }

    fn ring(&mut self, port: usize) -> &mut [u8] {
        match &mut self.units[port] {
            Unit { ring: Ring::Ours(m), run: Some(_), size, ch, fmt, .. } => &mut m.bytes()[..*size * *ch * fmt.bytes()],
            Unit { run: Some(r), .. } => &mut r.soft,
            _ => &mut [],
        }
    }

    fn pos(&mut self, port: usize) -> Result<u64, Error> {
        self.pump();
        let now = self.link.now();
        let u = &mut self.units[port];
        let pos = u.run.as_mut().ok_or(Error::Unsupported)?.clock.pos(now)?;
        // Di un ingresso si legge solo ciò che è arrivato di sicuro.
        Ok(if u.input { pos.saturating_sub(self.ports[port].fifo as u64) } else { pos })
    }

    /// Passa al T2 ciò che il motore ha scritto: filtro, formato, memoria condivisa.
    fn commit(&mut self, port: usize, upto: u64) {
        const N: usize = 64;
        let Unit { ch, fmt, ring: Ring::Theirs(from), size, run: Some(r), .. } = &mut self.units[port] else { return };
        let (ch, frame, two) = (*ch, *ch * fmt.bytes(), (*ch).min(2));
        r.sent = r.sent.max(upto.saturating_sub(*size as u64));
        while r.sent < upto {
            let i = (r.sent % *size as u64) as usize;
            let n = N.min((upto - r.sent) as usize).min(*size - i);
            let (mut a, mut b, mut raw) = ([0; N * 2], [0; N * 8], [0; N * 64]);
            Fmt::S32.read(&r.soft[i * two * 4..][..n * two * 4], &mut a);
            match &mut r.voice {
                Some(v) => v.run(&a[..n * 2], &mut b[..n * ch]),
                None => b.chunks_exact_mut(ch).zip(a.chunks_exact(two)).for_each(|(b, a)| b[..two].copy_from_slice(a)),
            }
            let raw = &mut raw[..n * frame];
            fmt.write(&b[..n * ch], raw, &mut r.dither);
            let at = *from + i * frame;
            if frame % 4 == 0 {
                raw.chunks_exact(4).enumerate().for_each(|(k, w)| self.shared.put(at + k * 4, u32at(w, 0)));
            } else {
                self.shared.bytes()[at..at + raw.len()].copy_from_slice(raw);
            }
            r.sent += n as u64;
        }
    }

    fn alive(&self) -> bool {
        self.here
    }

    /// Dormendo il T2 ha dimenticato le code e noi non le rifacciamo ancora: la scheda si toglie.
    fn wake(&mut self) {
        self.here = false;
    }

    fn poll(&mut self) -> bool {
        self.pump();
        let mut changed = false;
        for i in 0..self.units.len() {
            if core::mem::take(&mut self.units[i].ask) {
                let on = self.plugged(self.units[i].id, if self.units[i].input { INPT } else { OUTP });
                changed |= core::mem::replace(&mut self.ports[i].plugged, on) != on;
            }
        }
        changed
    }
}
