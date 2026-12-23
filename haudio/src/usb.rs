//! Schede USB: Audio Class 1 e 2, da una cuffia a un'interfaccia da studio, uscite e ingressi, con
//! l'orologio della scheda; e USB MIDI, da sola (tastiere) o insieme all'audio. Qui ci sono i pacchetti; il controller USB sta dietro a `Host`, e finché
//! suona non serve altro: si accodano pacchetti e si leggono quelli finiti, dentro il giro del motore.
use alloc::{boxed::Box, collections::VecDeque, string::String, vec, vec::Vec};
use haiku_uac::{self as uac, Device, Stream, Version};
use haiku_usb::desc::Transfer;
use haiku_usb::setup::{self, Setup};

use crate::fmt::Fmt;
use crate::hal::{Card, Config, Error, Kind, Mem, Port, RATES};
use crate::midi::Msg;

/// Un endpoint da accendere, com'è nel descrittore.
#[derive(Clone, Copy, Debug)]
pub struct Pipe {
    pub ep: u8,
    pub kind: Transfer,
    /// `wMaxPacketSize`, con le transazioni in più nei bit 11 e 12.
    pub max: u16,
    pub interval: u8,
}

/// Un pacchetto finito. `ep` 0: la richiesta fatta con `ask`.
#[derive(Clone, Copy, Debug)]
pub struct Done {
    pub ep: u8,
    /// Il numero dato a `send`: anche tutti quelli prima, dello stesso endpoint, sono finiti.
    pub tag: u32,
    pub len: usize,
    pub ok: bool,
}

/// Ciò che il driver chiede al controller USB per una scheda.
pub trait Host: Send {
    /// Micro-frame da 125 µs (high speed e oltre) invece di frame da 1 ms.
    fn high(&self) -> bool;
    /// Richiesta che aspetta la risposta. Solo prima di dare la scheda al motore.
    fn control(&mut self, s: Setup, data: &mut [u8]) -> Option<usize>;
    /// Richiesta senza dati di ritorno, una alla volta: la fine arriva da `done`.
    fn ask(&mut self, s: Setup, data: &[u8]);
    /// Accende gli endpoint `add` e spegne quelli in `drop`.
    fn pipes(&mut self, add: &[Pipe], drop: &[u8]) -> bool;
    /// Accoda un pacchetto fatto di uno o più pezzi (indirizzo per la scheda, byte), nessuno a cavallo di
    /// 64 KB. `tell`: dire quando è finito. Dal giro del motore.
    fn send(&mut self, ep: u8, parts: &[(u64, u32)], tag: u32, tell: bool);
    /// Ci sono pacchetti nuovi in coda.
    fn kick(&mut self, ep: u8);
    fn done(&mut self) -> Option<Done>;
    fn dma(&mut self, bytes: usize) -> Option<Mem>;
    fn free(&mut self, m: Mem);
    /// La scheda è ancora attaccata.
    fn alive(&self) -> bool {
        true
    }
    /// Lavoro lento, dal ciclo principale.
    fn mend(&mut self) {}
}

/// Pacchetti d'uscita in viaggio al massimo; di ritorno, sempre.
const FLIGHT: u32 = 160;
const BACK: u32 = 4;

/// Una porta: le alternative della sua interfaccia, il clock che la governa (0 = suo).
struct Lane {
    alts: Vec<usize>,
    clock: u8,
}

struct Run {
    cfg: Config,
    /// Alternativa, endpoint dei campioni e quello di ritorno (0 = non c'è).
    alt: usize,
    ep: u8,
    fb: u8,
    mem: Mem,
    /// Posti dei pacchetti in arrivo (o dei ritorni): quanti e quanto grandi. Poi c'è l'anello.
    slots: u32,
    slot: usize,
    size: u64,
    /// Fotogrammi per pacchetto, in Q32: quelli giusti sulla carta e quelli che la scheda chiede adesso.
    want: u64,
    step: u64,
    acc: u64,
    most: u64,
    /// Pacchetti accodati e finiti; fine, in fotogrammi, di ognuno di quelli in viaggio.
    sent: u32,
    got: u32,
    back: u32,
    ends: Vec<u64>,
    queued: u64,
    pos: u64,
    on: bool,
    /// Aperta dal motore; se no serve solo a dare il passo a un'uscita.
    mine: bool,
    /// Uscita che va al passo di questo ingresso.
    guide: Option<usize>,
}

impl Run {
    fn ring(&self) -> usize {
        self.slots as usize * self.slot
    }
    /// I pezzi di `len` byte dal byte `off` dell'anello: si spezzano in fondo e ogni 64 KB.
    fn parts(&self, mut off: usize, mut len: usize) -> ([(u64, u32); 4], usize) {
        let (mut v, mut n, all) = ([(0, 0); 4], 0, self.size as usize * self.cfg.frame());
        while len > 0 && n < v.len() {
            off %= all;
            let at = self.mem.bus + (self.ring() + off) as u64;
            let k = len.min(all - off).min(0x1_0000 - (at & 0xFFFF) as usize);
            v[n] = (at, k as u32);
            (off, len, n) = (off + k, len - k, n + 1);
        }
        (v, n.max(1))
    }
    fn at(&self, tag: u32, len: usize) -> [(u64, u32); 1] {
        [(self.mem.bus + ((tag % self.slots) as usize * self.slot) as u64, len as u32)]
    }
}

/// Un endpoint MIDI, sempre acceso. Una presa per cavo.
struct Tap {
    m: uac::Midi,
    input: bool,
    /// Numero della sua prima presa.
    first: u8,
    mem: Mem,
    sent: u32,
    got: u32,
    /// Byte già messi nel posto che sta per partire.
    fill: usize,
    /// Un trasferimento è andato male: l'endpoint è fermo finché `poll` non lo rifà.
    stuck: bool,
}

impl Tap {
    const SLOTS: u32 = 4;
    fn slot(&self, tag: u32) -> usize {
        (tag % Self::SLOTS) as usize * self.m.max_packet as usize
    }
    fn pipe(&self) -> Pipe {
        Pipe { ep: self.m.endpoint, kind: if self.m.interrupt { Transfer::Interrupt } else { Transfer::Bulk }, max: self.m.max_packet, interval: self.m.interval }
    }
    /// Consegna un posto di `len` byte.
    fn send(&mut self, host: &mut dyn Host, len: usize) {
        host.send(self.m.endpoint, &[(self.mem.bus + self.slot(self.sent) as u64, len as u32)], self.sent, true);
        host.kick(self.m.endpoint);
        (self.sent, self.fill) = (self.sent.wrapping_add(1), 0);
    }
    /// Da capo: un ingresso mette in coda tutti i suoi posti.
    fn start(&mut self, host: &mut dyn Host) {
        (self.sent, self.got, self.fill, self.stuck) = (0, 0, 0, false);
        for _ in 0..if self.input { Self::SLOTS } else { 0 } {
            self.send(host, self.m.max_packet as usize);
        }
    }
}

struct Job {
    ask: (Setup, [u8; 4]),
    /// La porta che parte quando è fatto.
    go: Option<usize>,
}

pub struct Usb {
    host: Box<dyn Host>,
    name: String,
    dev: Device,
    ports: Vec<Port>,
    lanes: Vec<Lane>,
    runs: Vec<Option<Run>>,
    jobs: VecDeque<Job>,
    taps: Vec<Tap>,
    keys: Vec<bool>,
    heard: VecDeque<(u8, Msg)>,
}

/// Messaggi MIDI arrivati in un giro: di più non ne suona nessuno.
const HEARD: usize = 512;

fn fmt(s: &Stream) -> Option<Fmt> {
    Some(match s.subslot {
        1 => Fmt::S8,
        2 => Fmt::S16,
        3 => Fmt::S24,
        // Gli zeri stanno in basso: 24 bit in 4 byte sono 32 bit.
        4 => Fmt::S32,
        _ => return None,
    })
}

/// La porta che fa solo questa alternativa.
fn port(s: &Stream) -> Option<Port> {
    let rates = RATES.iter().enumerate().filter(|(_, r)| s.has(**r)).fold(0, |m, (i, _)| m | 1 << i);
    let ok = s.pcm && rates != 0 && (1..=32).contains(&s.channels);
    ok.then_some(Port { input: !s.playback, kind: Kind::Usb, ch: 1 << (s.channels - 1), loose: false, rates, fmts: fmt(s)?.bit(), plugged: true, fifo: 0 })
}

impl Usb {
    /// Scheda già configurata, col suo descrittore di configurazione. `None`: non ha niente da suonare.
    pub fn new(mut host: Box<dyn Host>, cfg: &[u8], name: String) -> Result<Usb, Box<dyn Host>> {
        let Ok(mut dev) = Device::parse(cfg) else { return Err(host) };
        if dev.version == Version::Uac3 {
            return Err(host);
        }
        let clocks = clocks(&mut *host, &mut dev);
        let (mut lanes, mut ports): (Vec<Lane>, Vec<Port>) = (vec![], vec![]);
        for (i, s) in dev.streams.iter().enumerate() {
            let Some(p) = port(s) else { continue };
            // Le alternative di un'interfaccia sono una porta sola.
            match lanes.iter().position(|l| dev.streams[l.alts[0]].iface == s.iface) {
                Some(k) => {
                    lanes[k].alts.push(i);
                    (ports[k].ch, ports[k].rates, ports[k].fmts) = (ports[k].ch | p.ch, ports[k].rates | p.rates, ports[k].fmts | p.fmts);
                }
                None => {
                    let (term, _) = dev.path(s);
                    let kind = if matches!(term, uac::TT_SPDIF | 0x0602 | 0x0606) { Kind::Digital } else { Kind::Usb };
                    lanes.push(Lane { alts: vec![i], clock: clocks[i] });
                    // Un pacchetto è già in viaggio quando la posizione lo conta.
                    let loose = s.channels > 2 && dev.node(s.terminal).is_none_or(|n| n.map == 0);
                    ports.push(Port { kind, loose, fifo: if s.playback { 48 } else { 0 }, ..p });
                }
            }
        }
        for l in &lanes {
            open_up(&mut *host, &dev, &dev.streams[l.alts[0]]);
        }
        let (mut taps, mut keys) = (vec![], vec![]);
        // Le alternative dopo la prima parlano MIDI 2.0.
        for m in dev.midi.iter().filter(|m| m.max_packet >= 4 && dev.midi.iter().all(|o| o.iface != m.iface || o.alt >= m.alt)) {
            let Some(mem) = host.dma(Tap::SLOTS as usize * m.max_packet as usize) else { break };
            let mut t = Tap { m: *m, input: m.endpoint & 0x80 != 0, first: keys.len() as u8, mem, sent: 0, got: 0, fill: 0, stuck: false };
            if (m.alt != 0 && host.control(setup::set_interface(m.iface, m.alt), &mut []).is_none()) || !host.pipes(&[t.pipe()], &[]) {
                host.free(t.mem);
                continue;
            }
            keys.extend((0..m.cables).map(|_| t.input));
            t.start(&mut *host);
            taps.push(t);
        }
        if lanes.is_empty() && taps.is_empty() {
            return Err(host);
        }
        let runs = lanes.iter().map(|_| None).collect();
        let heard = VecDeque::with_capacity(if taps.is_empty() { 0 } else { HEARD });
        Ok(Usb { host, name, dev, ports, lanes, runs, jobs: VecDeque::with_capacity(32), taps, keys, heard })
    }

    fn job(&mut self, ask: (Setup, [u8; 4]), go: Option<usize>) {
        self.jobs.push_back(Job { ask, go });
        if self.jobs.len() == 1 {
            self.ask();
        }
    }

    fn ask(&mut self) {
        if let Some(Job { ask: (s, data), .. }) = self.jobs.front() {
            self.host.ask(*s, &data[..s.length as usize]);
        }
    }

    fn begin(&mut self, port: usize, c: Config, mine: bool) -> Result<(), Error> {
        let fits = |s: &Stream| s.channels == c.ch && fmt(s) == Some(c.fmt) && s.has(c.rate);
        let alt = *self.lanes[port].alts.iter().find(|&&a| fits(&self.dev.streams[a])).ok_or(Error::Unsupported)?;
        let s = &self.dev.streams[alt];
        let base = if self.host.high() { 8000 } else { 1000 };
        let pps = (base >> s.interval.clamp(1, 5) - 1).max(1) as u64;
        let (max, frame) = ((s.max_packet as usize & 0x7FF) * (1 + (s.max_packet as usize >> 11 & 3)), c.frame());
        let (want, most) = (((c.rate as u64) << 32) / pps, (max / frame) as u64);
        if most << 32 < want {
            return Err(Error::Unsupported);
        }
        // Un decimo di secondo o più, senza esagerare con chi ha molti canali.
        let size = (c.rate as usize / 5).min((64 << 10) / frame).max(c.rate as usize / 20);
        let (slots, slot) = if s.playback { (BACK, 16) } else { ((pps as u32 / 60).clamp(8, 128), max.next_power_of_two()) };
        let fb = if s.playback { s.feedback } else { 0 };
        let mut add = vec![Pipe { ep: s.endpoint, kind: Transfer::Isochronous, max: s.max_packet, interval: s.interval }];
        if fb != 0 {
            add.push(Pipe { ep: fb, kind: Transfer::Isochronous, max: 4, interval: s.feedback_interval.max(1) });
        }
        let mem = self.host.dma(slots as usize * slot + size * frame).ok_or(Error::NoSpace)?;
        if !self.host.pipes(&add, &[]) {
            self.host.free(mem);
            return Err(Error::Unsupported);
        }
        // Prima la frequenza per il clock (UAC2) o dopo l'alternativa per l'endpoint (UAC1).
        let (ep, iface, set_rate) = (s.endpoint, s.iface, s.set_rate);
        let pick = (setup::set_interface(iface, s.alt), [0; 4]);
        let ctl = self.dev.control_iface;
        let clock = self.lanes[port].clock;
        self.runs[port] = Some(Run {
            cfg: c, alt, ep, fb, mem, slots, slot, size: size as u64, want, step: want, acc: 0, most,
            sent: 0, got: 0, back: 0, ends: vec![0; 256], queued: 0, pos: 0, on: false, mine, guide: None,
        });
        match self.dev.version {
            Version::Uac1 => {
                self.job(pick, (!set_rate).then_some(port));
                if set_rate {
                    self.job(uac::set_rate_uac1(ep, c.rate), Some(port));
                }
            }
            _ => {
                if self.dev.node(clock).is_some_and(|n| n.ctl.first() == Some(&uac::FREQ)) {
                    self.job(uac::set_rate_uac2(clock, ctl, c.rate), None);
                }
                self.job(pick, Some(port));
            }
        }
        Ok(())
    }

    fn end(&mut self, port: usize) {
        let Some((ep, fb, alt)) = self.runs[port].as_ref().map(|r| (r.ep, r.fb, r.alt)) else { return };
        for j in &mut self.jobs {
            if j.go == Some(port) {
                j.go = None;
            }
        }
        let off = [ep, fb];
        self.host.pipes(&[], &off[..1 + (fb != 0) as usize]);
        // Gli ultimi pacchetti finiti sono ancora i suoi.
        self.drain();
        if let Some(r) = self.runs[port].take() {
            self.host.free(r.mem);
        }
        self.job((setup::set_interface(self.dev.streams[alt].iface, 0), [0; 4]), None);
    }

    /// L'ingresso che dà il passo a un'uscita asincrona senza ritorno: stesso clock, stessa frequenza.
    fn guide(&mut self, port: usize, c: Config) -> Option<usize> {
        let s = &self.dev.streams[self.runs[port].as_ref()?.alt];
        if !s.playback || !s.asynchronous || s.feedback != 0 {
            return None;
        }
        let clock = self.lanes[port].clock;
        let i = self.lanes.iter().zip(&self.ports).position(|(l, p)| p.input && l.clock == clock)?;
        if self.runs[i].is_none() {
            let c = self.fit(i, c).filter(|g| g.rate == c.rate)?;
            self.begin(i, c, false).ok()?;
        }
        Some(i)
    }

    /// La porta è pronta: partono gli ingressi, e i ritorni delle uscite.
    fn start(&mut self, port: usize) {
        let Some(r) = self.runs[port].as_mut() else { return };
        r.on = true;
        if !self.ports[port].input {
            if r.fb != 0 {
                for _ in 0..BACK {
                    self.host.send(r.fb, &r.at(r.back, 4), r.back, true);
                    r.back += 1;
                }
                self.host.kick(r.fb);
            }
            return;
        }
        let max = r.most as usize * r.cfg.frame();
        for _ in 0..r.slots {
            self.host.send(r.ep, &r.at(r.sent, max), r.sent, true);
            r.sent += 1;
        }
        self.host.kick(r.ep);
    }

    fn drain(&mut self) {
        while let Some(d) = self.host.done() {
            if d.ep == 0 {
                // La frequenza rifiutata non ferma niente: molte schede ne hanno una sola e lo dicono così.
                if let Some(p) = self.jobs.pop_front().and_then(|j| j.go) {
                    self.start(p);
                }
                self.ask();
                continue;
            }
            if let Some(t) = self.taps.iter_mut().find(|t| t.m.endpoint == d.ep) {
                t.got = t.got.wrapping_add(1);
                t.stuck |= !d.ok;
                if t.input && d.ok {
                    let at = t.slot(d.tag);
                    for p in t.mem.bytes()[at..at + d.len].chunks_exact(4) {
                        if let Some((cable, m)) = Msg::from_usb([p[0], p[1], p[2], p[3]]).filter(|m| m.0 < t.m.cables && self.heard.len() < HEARD) {
                            self.heard.push_back((t.first + cable, m));
                        }
                    }
                    t.send(&mut *self.host, t.m.max_packet as usize);
                }
                continue;
            }
            let Some(i) = self.runs.iter().position(|r| r.as_ref().is_some_and(|r| r.ep == d.ep || r.fb == d.ep)) else { continue };
            let Some(r) = self.runs[i].as_mut() else { continue };
            let slot = (d.tag % r.slots) as usize * r.slot;
            if d.ep == r.fb {
                let b = &r.mem.bytes()[slot..];
                let v = u32::from_le_bytes([b[0], b[1], b[2], if d.len > 3 { b[3] } else { 0 }]);
                if d.ok && d.len >= 3 {
                    r.step = feedback(v, r.want).unwrap_or(r.step);
                }
                self.host.send(r.fb, &r.at(r.back, 4), r.back, true);
                r.back = r.back.wrapping_add(1);
                self.host.kick(r.fb);
            } else if !self.ports[i].input {
                if d.tag.wrapping_sub(r.got) < FLIGHT {
                    r.got = d.tag.wrapping_add(1);
                    r.pos = r.ends[d.tag as usize % 256];
                }
            } else {
                // Pacchetti persi senza avviso prima di questo: tornano in coda anche loro.
                let lost = d.tag.wrapping_sub(r.got);
                if lost >= r.slots {
                    continue;
                }
                r.got = d.tag.wrapping_add(1);
                let frame = r.cfg.frame();
                let n = if d.ok { d.len / frame } else { 0 };
                let (ring, all) = (r.ring(), r.size as usize * frame);
                let off = (r.pos % r.size) as usize * frame;
                let one = (n * frame).min(all - off);
                let b = r.mem.bytes();
                b.copy_within(slot..slot + one, ring + off);
                b.copy_within(slot + one..slot + n * frame, ring);
                r.pos += n as u64;
                let (ep, want) = (r.ep, r.want);
                for _ in 0..=lost {
                    self.host.send(ep, &r.at(r.sent, r.most as usize * frame), r.sent, true);
                    r.sent = r.sent.wrapping_add(1);
                }
                self.host.kick(ep);
                // Chi va al passo di questo ingresso manda quanti fotogrammi ne arrivano.
                for o in self.runs.iter_mut().flatten().filter(|o| o.guide == Some(i) && n > 0) {
                    let now = (n as u128 * ((o.want as u128) << 32) / want as u128) as i64;
                    o.step = (o.step as i64 + (now - o.step as i64) / 256) as u64;
                }
            }
        }
    }
}

/// Fotogrammi per pacchetto (Q32) da ciò che dice l'endpoint di ritorno. La specifica vuole 10.14 a full
/// speed e 16.16 per micro-frame a high speed, ma molte schede fanno a modo loro: la scala giusta è
/// quella che dà un numero vicino a quello atteso, e cambia solo per potenze di due.
fn feedback(v: u32, want: u64) -> Option<u64> {
    let mut f = (v as u64) << 16;
    if v == 0 {
        return None;
    }
    while f < want / 4 * 3 {
        f *= 2;
    }
    while f > want / 2 * 3 {
        f /= 2;
    }
    (f.abs_diff(want) < want / 8).then_some(f)
}

/// Clock di ogni flusso; in UAC2 gli chiede anche le frequenze.
fn clocks(host: &mut dyn Host, dev: &mut Device) -> Vec<u8> {
    if dev.version == Version::Uac1 {
        return vec![0; dev.streams.len()];
    }
    let ctl = dev.control_iface;
    let mut picks = vec![];
    for n in dev.nodes.iter().filter(|n| n.sub == 0x0B) {
        let mut b = [0];
        if host.control(uac::selector_setup(n.id, ctl), &mut b) == Some(1) {
            picks.push((n.id, b[0]));
        }
    }
    let ids: Vec<u8> = dev.streams.iter().map(|s| dev.clock(s, |id| picks.iter().find(|p| p.0 == id).map(|p| p.1)).map_or(0, |n| n.id)).collect();
    let mut known: Vec<(u8, Vec<(u32, u32)>)> = vec![];
    for (s, &id) in dev.streams.iter_mut().zip(&ids) {
        if known.iter().all(|k| k.0 != id) {
            // Prima quanti intervalli, poi tutti: certe schede si offendono se si chiede troppo.
            let mut b = [0; 2 + 12 * 32];
            let n = host.control(uac::range_setup(id, ctl, 2), &mut b[..2]).map_or(0, |_| b[0] as usize).min(32);
            let len = 2 + 12 * n;
            let mut r = host.control(uac::range_setup(id, ctl, len as u16), &mut b[..len]).filter(|_| n > 0).and_then(|got| uac::parse_range(&b[..got]).ok()).unwrap_or_default();
            if r.is_empty() {
                // Clock fisso che non sa rispondere: la frequenza di adesso.
                let s = Setup { request: setup::UAC2_CUR, ..uac::range_setup(id, ctl, 4) };
                let hz = host.control(s, &mut b[..4]).map_or(48_000, |_| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
                r.push((hz, hz));
            }
            known.push((id, r));
        }
        s.rates = known.iter().find(|k| k.0 == id).map(|k| k.1.clone()).unwrap_or_default();
    }
    ids
}

/// Toglie il muto lungo la strada di un flusso e porta le uscite a 0 dB (o al massimo, se è meno): il
/// volume lo fa il motore. Il guadagno dei microfoni resta quello della scheda.
fn open_up(host: &mut dyn Host, dev: &Device, s: &Stream) {
    for n in dev.path(s).1 {
        for (ch, ctl) in n.ctl.iter().enumerate().take(33) {
            let (ch, unit, ci) = (ch as u8, n.id, dev.control_iface);
            let mut set = |what, v| {
                let (s, mut d) = uac::set_feature(unit, ci, what, ch, v);
                host.control(s, &mut d[..s.length as usize])
            };
            if ctl & uac::MUTE != 0 {
                set(uac::MUTE, 0);
            }
            if ctl & uac::VOLUME != 0 && s.playback {
                let mut b = [0; 8];
                let ask = uac::volume_max(dev.version, unit, ci, ch);
                let at = if dev.version == Version::Uac2 { 4 } else { 0 };
                let max = host.control(ask, &mut b[..ask.length as usize]).filter(|n| *n >= at + 2).map_or(0, |_| i16::from_le_bytes([b[at], b[at + 1]]));
                let (s, mut d) = uac::set_feature(unit, ci, uac::VOLUME, ch, max.min(0));
                host.control(s, &mut d[..2]);
            }
        }
    }
}

impl Drop for Usb {
    fn drop(&mut self) {
        for t in self.taps.drain(..) {
            self.host.pipes(&[], &[t.m.endpoint]);
            self.host.free(t.mem);
        }
    }
}

impl Card for Usb {
    fn name(&self) -> &str {
        &self.name
    }

    fn ports(&self) -> &[Port] {
        &self.ports
    }

    /// Non tutte le combinazioni esistono, e due porte sullo stesso clock vanno alla stessa frequenza.
    fn fit(&self, i: usize, want: Config) -> Option<Config> {
        let clock = self.lanes.get(i)?.clock;
        let other = |k: usize| k != i && clock != 0 && self.lanes[k].clock == clock;
        let lock = self.runs.iter().enumerate().find_map(|(k, r)| r.as_ref().filter(|r| r.mine && other(k)).map(|r| r.cfg.rate));
        let one = |&a: &usize| {
            let p = port(&self.dev.streams[a])?;
            Port { rates: lock.map_or(p.rates, |hz| p.rates & crate::hal::rates(&[hz])), ..p }.fit(want)
        };
        let less = |c: &Config| (c.ch < want.ch, c.rate < want.rate, c.fmt.bits() < want.fmt.bits());
        self.lanes[i].alts.iter().filter_map(one).min_by_key(|c| (less(c), c.rate % want.rate != 0, c.rate, c.ch, c.fmt.bits()))
    }

    fn open(&mut self, port: usize, c: Config) -> Result<(), Error> {
        if !self.host.alive() {
            return Err(Error::Lost);
        }
        // Già accesa per dare il passo: se va bene com'è si riparte da zero, se no si riapre.
        match self.runs.get_mut(port).ok_or(Error::Unsupported)? {
            Some(r) if r.cfg == c => {
                (r.mine, r.pos) = (true, 0);
                return Ok(());
            }
            Some(_) => self.end(port),
            None => {}
        }
        self.begin(port, c, true)?;
        let g = self.guide(port, c);
        if let Some(r) = &mut self.runs[port] {
            r.guide = g;
        }
        Ok(())
    }

    fn close(&mut self, port: usize) {
        let needed = self.runs.iter().flatten().any(|r| r.guide == Some(port));
        let Some(r) = self.runs[port].as_mut() else { return };
        if needed {
            r.mine = false;
            return;
        }
        let g = r.guide;
        self.end(port);
        if let Some(g) = g.filter(|&g| self.runs[g].as_ref().is_some_and(|r| !r.mine) && self.runs.iter().flatten().all(|r| r.guide != Some(g))) {
            self.end(g);
        }
    }

    fn ring(&mut self, port: usize) -> &mut [u8] {
        self.runs[port].as_mut().map_or(&mut [], |r| {
            let (at, len) = (r.ring(), r.size as usize * r.cfg.frame());
            &mut r.mem.bytes()[at..at + len]
        })
    }

    fn pos(&mut self, port: usize) -> Result<u64, Error> {
        if !self.host.alive() {
            return Err(Error::Lost);
        }
        self.drain();
        self.runs[port].as_ref().map(|r| r.pos).ok_or(Error::Unsupported)
    }

    fn commit(&mut self, port: usize, upto: u64) {
        let Some(r) = self.runs[port].as_mut().filter(|r| r.on && !self.ports[port].input) else { return };
        let frame = r.cfg.frame();
        let mut held: Option<([(u64, u32); 4], usize)> = None;
        while r.sent.wrapping_sub(r.got) < FLIGHT {
            let acc = r.acc + r.step;
            let n = (acc >> 32).min(r.most);
            if r.queued + n > upto {
                break;
            }
            // Si sa quando è finito uno su quattro, e l'ultimo.
            if let Some((v, k)) = held.replace(r.parts((r.queued % r.size) as usize * frame, n as usize * frame)) {
                let tag = r.sent.wrapping_sub(1);
                self.host.send(r.ep, &v[..k], tag, tag % 4 == 3);
            }
            (r.acc, r.queued) = (acc - (n << 32), r.queued + n);
            r.ends[r.sent as usize % 256] = r.queued;
            r.sent = r.sent.wrapping_add(1);
        }
        if let Some((v, k)) = held {
            self.host.send(r.ep, &v[..k], r.sent.wrapping_sub(1), true);
            self.host.kick(r.ep);
        }
    }

    fn keys(&self) -> &[bool] {
        &self.keys
    }

    fn hear(&mut self) -> Option<(u8, Msg)> {
        if self.heard.is_empty() {
            for t in self.taps.iter_mut().filter(|t| t.fill > 0) {
                t.send(&mut *self.host, t.fill);
            }
            self.drain();
        }
        self.heard.pop_front()
    }

    fn say(&mut self, key: u8, m: Msg) -> bool {
        let Some(t) = self.taps.iter_mut().find(|t| !t.input && (t.first..t.first + t.m.cables).contains(&key)) else { return true };
        if t.stuck || t.sent.wrapping_sub(t.got) >= Tap::SLOTS {
            return false;
        }
        let at = t.slot(t.sent) + t.fill;
        t.mem.bytes()[at..at + 4].copy_from_slice(&m.to_usb(key - t.first));
        t.fill += 4;
        if t.fill + 4 > t.m.max_packet as usize {
            t.send(&mut *self.host, t.fill);
        }
        true
    }

    fn alive(&self) -> bool {
        self.host.alive()
    }

    fn poll(&mut self) -> bool {
        self.host.mend();
        for k in 0..self.taps.len() {
            if self.taps[k].stuck && self.host.alive() {
                let (ep, p) = (self.taps[k].m.endpoint, self.taps[k].pipe());
                self.host.pipes(&[], &[ep]);
                self.drain();
                self.job((setup::clear_halt(ep), [0; 4]), None);
                if self.host.pipes(&[p], &[]) {
                    self.taps[k].start(&mut *self.host);
                }
            }
        }
        false
    }
}
