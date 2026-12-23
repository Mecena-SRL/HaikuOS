//! Controller Bluetooth USB (classe E0/01/01) su xHCI: comandi HCI con richieste di controllo, eventi dalla
//! pipe interrupt IN, dati ACL sulle pipe bulk. L'avvio è `haiku_bt::Init`, tutto il resto (ricerca,
//! abbinamento, tastiere, mouse, gamepad, cuffie) `haiku_bt::host::Host`: qui si spostano byte. Lavora in secondo piano
//! (`tick`, dal ciclo principale) e non aspetta mai. I dispositivi abbinati restano in `Home` anche senza
//! controller.
//!
//! Le pipe (`Wire`) le fa avanzare anche il giro del motore audio (`kick`): una cuffia riceve i suoi pacchetti
//! anche mentre la scrivania disegna. Chi arriva secondo non aspetta: lascia il giro all'altro.
//!
//! Quasi tutti i controller prima vogliono il programma del produttore: come darglielo lo sa `haiku_bt::setup`, i
//! file li ha `btfw.rs`; se manca, il controller aspetta che la persona lo scarichi da Impostazioni.
//! Mai provato su un controller vero (QEMU non ne emula).

use alloc::{boxed::Box, collections::VecDeque, format, string::String, sync::Arc, vec::Vec};
use core::sync::atomic::{AtomicBool, Ordering::*};

use haiku_bt::host::{Bond, Host, Key, Near, Out, Sound, Step, What};
use haiku_bt::input::Input;
use haiku_bt::setup::{Send, Setup, Why};
use haiku_bt::{Flow, Init, CMD, USB_CLASS, USB_CMD};
use haiku_desk::bluetooth::{Cosa, Dispositivo, File, Id, Passo, Programma, Stato, Tasto};
use haudio::blue::{Air, Blue, Path};
use haudio::pipe::Pipe;
use haudio::sbc::Conf;

use crate::blkdev::Dma;
use crate::console::puts;
use crate::timer::now_us;
use crate::usbradio::Radio;
use crate::xhci::{Dev, Hc, Ring};

/// Ricezioni in volo per pipe. Ognuna è di un pacchetto USB: uno pieno non aspetta il successivo.
const N_IN: usize = 8;
const SLOT: usize = 512;
/// Il messaggio più lungo che si riunisce; quelli veri stanno sotto i 1100 byte.
const MSG: usize = 4096;
/// Invii in volo, e il posto di ognuno: più di uno, così la radio non resta mai ad aspettare noi.
const N_OUT: usize = 4;
const OUT_SLOT: usize = 2048;
/// TRB per anello, come `Ring`.
const RING: usize = 256;
/// Il controller risponde a ogni comando dell'avvio entro tanto.
const START_US: u64 = 3_000_000;

/// Il caricamento sono migliaia di scambi: se ne fanno di fila per tanto, poi tocca alla scrivania.
const LOAD_US: u64 = 7_000;
/// Chi vende controller Bluetooth che su USB si dicono «del produttore» (elenco: `btusb` di Linux).
const SHY: [u16; 9] = [0x0489, 0x04CA, 0x050D, 0x05AC, 0x0930, 0x0A5C, 0x0B05, 0x105B, 0x13D3];

/// Il programma del produttore in arrivo nel controller.
struct Loading {
    setup: Setup,
    since: u64,
    next: Option<Send>,
    /// Dati in partenza, e fin dove sono andati.
    bulk: Vec<u8>,
    at: usize,
}

/// Una pipe in ingresso: i pacchetti arrivano in ordine e si riuniscono in messaggi.
struct Inlet {
    ring: Ring,
    ep: u8,
    mps: usize,
    at: u64,
    trb: [u64; N_IN],
    next: usize,
    acc: Vec<u8>,
}

impl Inlet {
    fn new(usb: &mut Radio, ring: Ring, ep: u8, mps: usize, at: u64) -> Inlet {
        let mut i = Inlet { ring, ep, mps: mps.min(SLOT), at, trb: [0; N_IN], next: 0, acc: Vec::with_capacity(MSG + SLOT) };
        i.trb = core::array::from_fn(|k| usb.push(&mut i.ring, ep, at + (k * SLOT) as u64, i.mps));
        i
    }

    /// Il prossimo messaggio intero, in testa ad `acc`: intestazione di `head` byte che ne dice la lunghezza. Chi
    /// lo usa poi lo toglie. Non chiede memoria.
    fn take(&mut self, usb: &mut Radio, head: usize, len: fn(&[u8]) -> usize) -> Option<usize> {
        loop {
            if self.acc.len() >= head {
                let n = head + len(&self.acc);
                if n > MSG {
                    // Non è un messaggio: si riparte dal prossimo pacchetto.
                    self.acc.clear();
                } else if self.acc.len() >= n {
                    return Some(n);
                }
            }
            let n = usb.poll(self.trb[self.next], self.mps)?;
            let from = self.at + (self.next * SLOT) as u64;
            // SAFETY: il controller ha finito di scrivere `n` ≤ `mps` byte in questo posto, memoria nostra.
            self.acc.extend_from_slice(unsafe { core::slice::from_raw_parts(from as *const u8, n) });
            self.trb[self.next] = usb.push(&mut self.ring, self.ep, from, self.mps);
            self.next = (self.next + 1) % N_IN;
        }
    }
}

fn event_len(h: &[u8]) -> usize {
    h[1] as usize
}

fn data_len(h: &[u8]) -> usize {
    u16::from_le_bytes([h[2], h[3]]) as usize
}

/// Le pipe del controller e i posti che ha per i dati.
struct Wire {
    usb: Radio,
    events: Inlet,
    data: Inlet,
    out: Ring,
    out_ep: u8,
    out_at: u64,
    /// Invii in volo (TRB e byte), dal più vecchio.
    sent: [(u64, usize); N_OUT],
    first: usize,
    busy: usize,
    flow: Option<Flow>,
    /// Arriva il programma: le pipe servono a lui (`fill`).
    loading: bool,
    /// Per il ciclo principale: eventi e dati arrivati, un messaggio dietro l'altro.
    heard: Arc<Pipe>,
    got: Arc<Pipe>,
    /// Da mandare: prima i messaggi di `Host`, poi il suono di ogni cuffia. Con l'intestazione già letta.
    from: Vec<(Arc<Pipe>, Option<[u8; 4]>)>,
    _rings: Dma,
    _bufs: Dma,
}

impl Wire {
    /// Quello che è arrivato e quello che si può mandare. Dall'interrupt: niente memoria, niente attese.
    fn turn(&mut self) {
        if self.loading {
            return;
        }
        while self.heard.room() > MSG / 2 {
            let Some(n) = self.events.take(&mut self.usb, 2, event_len) else { break };
            let m = &self.events.acc[..n];
            if !self.flow.as_mut().is_some_and(|f| f.event(m)) {
                self.heard.write(m);
            }
            self.events.acc.drain(..n);
        }
        while self.got.room() > MSG {
            let Some(n) = self.data.take(&mut self.usb, 4, data_len) else { break };
            self.got.write(&self.data.acc[..n]);
            self.data.acc.drain(..n);
        }
        self.landed();
        let Some(flow) = &mut self.flow else { return };
        for (p, head) in &mut self.from {
            while self.busy < N_OUT {
                if head.is_none() && p.len() >= 4 {
                    let mut h = [0; 4];
                    p.read(&mut h);
                    *head = Some(h);
                }
                // Chi scrive può essere a metà: si aspetta il pacchetto intero.
                let Some(h) = head.filter(|h| p.len() >= data_len(h)) else { break };
                let go = flow.take(&h);
                if go == Some(false) {
                    break;
                }
                let (k, n) = ((self.first + self.busy) % N_OUT, data_len(&h).min(OUT_SLOT - 4));
                let at = self.out_at + (k * OUT_SLOT) as u64;
                // SAFETY: il posto `k` non è in volo, ed è lungo `OUT_SLOT`.
                let to = unsafe { core::slice::from_raw_parts_mut(at as *mut u8, n + 4) };
                to[..4].copy_from_slice(&h);
                p.read(&mut to[4..]);
                *head = None;
                // Per un collegamento che non c'è più: buttato.
                if go.is_some() {
                    self.sent[k] = (self.usb.push(&mut self.out, self.out_ep, at, n + 4), n + 4);
                    self.busy += 1;
                }
            }
        }
    }

    /// Gli invii arrivati lasciano il posto.
    fn landed(&mut self) {
        while self.busy > 0 {
            let (trb, n) = self.sent[self.first];
            if self.usb.poll(trb, n).is_none() {
                break;
            }
            (self.first, self.busy) = ((self.first + 1) % N_OUT, self.busy - 1);
        }
    }

    /// Un tratto del caricamento. `Some`: finito.
    fn fill(&mut self, l: &mut Loading) -> Option<Result<Option<String>, Why>> {
        let end = now_us() + LOAD_US;
        while now_us() < end && !self.usb.dead() {
            // Durante il caricamento anche la strada dei dati porta eventi.
            for i in [&mut self.events, &mut self.data] {
                while let Some(n) = i.take(&mut self.usb, 2, event_len) {
                    l.setup.event(&i.acc[..n]);
                    i.acc.drain(..n);
                }
            }
            if let Some(r) = l.setup.tick(now_us() / 1000) {
                return Some(r);
            }
            loop {
                self.landed();
                if l.at < l.bulk.len() {
                    if self.busy == N_OUT {
                        break;
                    }
                    let d = &l.bulk[l.at..];
                    let k = (self.first + self.busy) % N_OUT;
                    let (n, at) = (d.len().min(OUT_SLOT), self.out_at + (k * OUT_SLOT) as u64);
                    // SAFETY: il posto `k` non è in volo, ed è lungo `OUT_SLOT`.
                    unsafe { core::ptr::copy_nonoverlapping(d.as_ptr(), at as *mut u8, n) };
                    self.sent[k] = (self.usb.push(&mut self.out, self.out_ep, at, n), n);
                    (self.busy, l.at) = (self.busy + 1, l.at + n);
                    continue;
                }
                if l.next.is_none() {
                    l.next = l.setup.out();
                }
                match l.next.take() {
                    None => break,
                    Some(Send::Bulk(d)) => (l.bulk, l.at) = (d, 0),
                    // Il resto passa da un'altra strada: aspetta che i dati siano arrivati.
                    n if self.busy > 0 => {
                        l.next = n;
                        break;
                    }
                    // Un comando rifiutato non avrà risposta: se ne accorge chi l'aspetta.
                    Some(Send::Command(c)) => _ = self.command(&c),
                    Some(Send::Write(t, r, at, d)) => _ = self.usb.ask(t, r, at, &d, d.len() as u16),
                    Some(Send::Read(t, r, at, n)) => l.setup.read(self.usb.ask(t, r, at, &[], n)),
                }
            }
            core::hint::spin_loop();
        }
        self.usb.dead().then_some(Err("il controller non risponde più"))
    }

    /// Da qui le pipe sono del programma, o di nuovo di tutti: da vuote.
    fn load(&mut self, on: bool) {
        (self.loading, self.flow) = (on, None);
        self.events.acc.clear();
        self.data.acc.clear();
        self.from.truncate(1);
        self.from[0].1 = None;
        [&self.heard, &self.got, &self.from[0].0].into_iter().for_each(|p| while p.read(&mut [0; 256]) > 0 {});
    }

    fn command(&mut self, c: &[u8]) -> Option<()> {
        self.usb.control(USB_CMD.0, USB_CMD.1, 0, c)
    }
}

static mut WIRE: Option<Wire> = None;
static BUSY: AtomicBool = AtomicBool::new(false);
static MISSED: AtomicBool = AtomicBool::new(false);

/// Le pipe, dal ciclo principale: l'altro core, se le ha, le lascia in pochi microsecondi.
fn wire<R>(f: impl FnOnce(&mut Option<Wire>) -> R) -> R {
    while BUSY.swap(true, Acquire) {
        core::hint::spin_loop();
    }
    // SAFETY: `BUSY` acceso da noi: nessun altro le tocca.
    let w = unsafe { &mut *core::ptr::addr_of_mut!(WIRE) };
    let r = f(w);
    if MISSED.swap(false, Relaxed) {
        w.iter_mut().for_each(Wire::turn);
    }
    BUSY.store(false, Release);
    r
}

/// Un giro delle pipe da chi suona, anche dentro un interrupt.
fn kick() {
    if BUSY.swap(true, Acquire) {
        return MISSED.store(true, Relaxed);
    }
    // SAFETY: come in `wire`.
    unsafe { &mut *core::ptr::addr_of_mut!(WIRE) }.iter_mut().for_each(Wire::turn);
    BUSY.store(false, Release);
}

impl BtUsb {
    /// Il controller se ne va, e con lui tutti.
    fn end(&self) {
        self.voices.iter().for_each(Voice::leave);
        home().lift = self.host.is_some();
    }
}

/// Cuffie o casse pronte: la loro scheda nel motore.
struct Voice {
    who: Id,
    sound: Sound,
    air: Arc<Air>,
    /// Il volume che hanno (0-127, se si comanda da qui), quello del computer l'ultima volta, e com'era prima di loro.
    vol: Option<u8>,
    level: i32,
    before: i32,
}

/// Il volume del computer (0-1000) e il loro.
fn to_abs(v: i32) -> u8 {
    ((v * 127 + 500) / 1000).clamp(0, 127) as u8
}

fn from_abs(v: u8) -> i32 {
    (v as i32 * 1000 + 63) / 127
}

pub struct BtUsb {
    /// `Radio::id`, poi idVendor e idProduct.
    id: usize,
    what: (u16, u16),
    load: Option<Loading>,
    /// Aspetta un file che non c'è (`btfw::want`).
    stuck: bool,
    heard: Arc<Pipe>,
    got: Arc<Pipe>,
    out: Arc<Pipe>,
    /// Un pacchetto che nel tubo non ci stava.
    held: Option<Vec<u8>>,
    voices: Vec<Voice>,
    init: Init,
    host: Option<Host>,
    /// Avvio: entro quando la prossima risposta. Conta dal primo giro (0) e riparte a ogni risposta: i primi
    /// giri della scrivania possono durare secondi.
    end: u64,
}

/// Il prossimo messaggio di un tubo, dove ci sono solo messaggi interi.
fn next(p: &Pipe, head: usize, len: fn(&[u8]) -> usize) -> Option<Vec<u8>> {
    let mut m = alloc::vec![0; head];
    if p.read(&mut m) < head {
        return None;
    }
    m.resize(head + len(&m), 0);
    p.read(&mut m[head..]);
    Some(m)
}

/// Le tre pipe: indirizzo, tipo xHCI, pacchetto, intervallo.
type Pipes = [(u8, u32, u32, u8); 3];

/// Eventi, dati in arrivo e dati in partenza, se il dispositivo è un controller Bluetooth (classe sul
/// dispositivo o sull'interfaccia 0). Le pipe della voce, su un'altra interfaccia, non servono.
fn pipes(dev_class: (u8, u8, u8), cfg: &[u8]) -> Option<Pipes> {
    let (mut bt, mut first, mut p, mut i) = (dev_class == USB_CLASS, false, [None; 3], 0);
    while i + 2 <= cfg.len() {
        let len = cfg[i] as usize;
        let x = cfg.get(i..i + len).filter(|_| len >= 2)?;
        match x[1] {
            4 if len >= 9 => {
                first = x[2] == 0 && x[3] == 0;
                bt |= first && (x[5], x[6], x[7]) == USB_CLASS;
            }
            5 if len >= 7 && first => {
                let mps = (u16::from_le_bytes([x[4], x[5]]) & 0x7FF) as u32;
                let (k, kind) = match (x[3] & 3, x[2] & 0x80 != 0) {
                    (3, true) => (0, 7),
                    (2, true) => (1, 6),
                    (2, false) => (2, 2),
                    _ => (3, 0),
                };
                if let Some(slot @ None) = p.get_mut(k).filter(|_| mps > 0) {
                    *slot = Some((x[2], kind, mps, x[6]));
                }
            }
            _ => {}
        }
        i += len;
    }
    Some([p[0].filter(|_| bt)?, p[1]?, p[2]?])
}

/// È un controller Bluetooth?
pub fn is(id: (u16, u16), dev_class: (u8, u8, u8), cfg: &[u8]) -> bool {
    // La classe del produttore sta sul dispositivo o sull'interfaccia 0, subito dopo la configurazione.
    let shy = SHY.contains(&id.0) && (dev_class == (0xFF, 1, 1) || cfg.get(9..17).is_some_and(|i| i[1] == 4 && i[5..] == [0xFF, 1, 1]));
    pipes(if shy { USB_CLASS } else { dev_class }, cfg).is_some()
}

impl BtUsb {
    fn open(host: usize, d: Dev, what: (u16, u16), cfg: &[u8]) -> Result<BtUsb, &'static str> {
        // La classe l'ha già guardata chi l'ha trovato.
        let parts = pipes(USB_CLASS, cfg).and_then(|p| Some((p, Dma::new(2)?, Dma::new(2)?)));
        let Some((p, rings, bufs)) = parts else {
            crate::usbhid::hc(host, |hc| hc.disable(d));
            return Err("memoria");
        };
        let at = |k: usize| rings.phys + (k * RING * 16) as u64;
        let high = d.high();
        let eps: [_; 3] = core::array::from_fn(|k| (p[k].0, p[k].1, p[k].2, if k == 0 { crate::xhci::interval(high, p[k].3) } else { 0 }, at(k)));
        let mut usb = Radio::open(host, d, cfg[5], &eps)?;
        let inlet = |usb: &mut Radio, k: usize| Inlet::new(usb, Ring::new(at(k) as usize), p[k].0, p[k].2 as usize, bufs.phys + (k * N_IN * SLOT) as u64);
        let (events, data) = (inlet(&mut usb, 0), inlet(&mut usb, 1));
        let out_at = bufs.phys + (2 * N_IN * SLOT) as u64;
        let (id, heard, got, to) = (usb.id(), Pipe::new(2 * MSG), Pipe::new(4 * MSG), Pipe::new(2 * MSG));
        let mut from = Vec::with_capacity(8);
        from.push((to.clone(), None));
        let (heard2, got2) = (heard.clone(), got.clone());
        let w = Wire { usb, events, data, out: Ring::new(at(2) as usize), out_ep: p[2].0, out_at, sent: [(0, 0); N_OUT], first: 0, busy: 0, flow: None, loading: false, heard, got, from, _rings: rings, _bufs: bufs };
        wire(|x| *x = Some(w));
        Ok(BtUsb { id, what, load: None, stuck: false, heard: heard2, got: got2, out: to, held: None, voices: Vec::new(), init: Init::default(), host: None, end: 0 }.reload())
    }

    /// Da capo, dal programma del produttore.
    fn reload(mut self) -> BtUsb {
        crate::btfw::want().clear();
        self.end();
        self.voices.clear();
        wire(|w| w.iter_mut().for_each(|w| w.load(true)));
        self.load = Some(Loading { setup: Setup::new(self.what.0, self.what.1, crate::btfw::file), since: now_us(), next: None, bulk: Vec::new(), at: 0 });
        (self.stuck, self.held, self.host, self.init, self.end) = (false, None, None, Init::default(), 0);
        self
    }

    /// Il caricamento va avanti; finito, comincia l'avvio.
    fn loading(&mut self, mut l: Loading) -> Result<(), &'static str> {
        match wire(|w| w.as_mut().map_or(Some(Err("il controller non c'è più")), |w| w.fill(&mut l))) {
            None => {
                self.load = Some(l);
                return Ok(());
            }
            Some(Ok(Some(f))) => puts(&format!("[ok] bluetooth: programma {f} caricato in {} ms\n", (now_us() - l.since) / 1000)),
            Some(Ok(None)) => {}
            Some(Err(e)) => {
                puts(&format!("[bt] {e}\n"));
                if let Some(f) = crate::btfw::want().first() {
                    puts(&format!("[bt] serve {}, {} byte: si scarica da Impostazioni\n", f.name, f.len));
                    self.stuck = true;
                    return Ok(());
                }
            }
        }
        // Anche se è andata male: qualcuno funziona con quello che ha.
        let mut c = [0; CMD];
        let n = self.init.start(&mut c).unwrap_or(0);
        wire(|w| {
            let w = w.as_mut()?;
            w.load(false);
            w.command(&c[..n])
        })
        .ok_or("comando rifiutato via USB")
    }

    /// Quello che è arrivato e quello che c'è da mandare. `Err`: non risponde più.
    fn turn(&mut self) -> Result<(), &'static str> {
        const DEAD: &str = "non risponde più";
        if let Some(l) = self.load.take() {
            return self.loading(l);
        }
        if self.stuck {
            return Ok(());
        }
        let command = |c: &[u8]| wire(|w| w.as_mut()?.command(c));
        // Un giro, e se il controller c'è ancora.
        let pump = || wire(|w| w.as_mut().is_some_and(|w| (w.turn(), !w.usb.dead()).1));
        if self.end == 0 {
            self.end = now_us() + START_US;
        }
        let alive = pump();
        while let Some(e) = next(&self.heard, 2, event_len) {
            if let Some(h) = &mut self.host {
                h.event(&e);
                continue;
            }
            self.end = now_us() + START_US;
            let mut c = [0; CMD];
            match self.init.receive(&e, &mut c) {
                Ok(Some(n)) => command(&c[..n]).ok_or("comando rifiutato via USB")?,
                Ok(None) if self.init.done() => {
                    let (i, h) = (&self.init, home());
                    let a = i.addr;
                    puts(&format!(
                        "[ok] bluetooth: {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}, HCI {}, produttore {}{}\n",
                        a[5], a[4], a[3], a[2], a[1], a[0], i.version, i.manufacturer, if i.le { "" } else { ", senza LE" }
                    ));
                    wire(|w| w.iter_mut().for_each(|w| w.flow = Some(Flow::new(i))));
                    let mut x = Host::new(i, crate::rng::bytes32, h.bonds.clone());
                    x.power(!h.off);
                    self.host = Some(x);
                }
                Ok(None) => {}
                Err(_) => return Err("il controller ha rifiutato l'avvio"),
            }
        }
        let Some(h) = &mut self.host else {
            return if !alive || now_us() > self.end { Err("nessuna risposta all'avvio") } else { Ok(()) };
        };
        while let Some(m) = next(&self.got, 4, data_len) {
            h.acl(&m);
        }
        h.tick(now_us() / 1000);
        loop {
            if let Some(d) = self.held.take_if(|d| self.out.room() >= d.len()) {
                self.out.write(&d);
            }
            if self.held.is_some() || h.dead() {
                break;
            }
            match h.out() {
                Some(Out::Command(c)) => command(&c).ok_or(DEAD)?,
                Some(Out::Data(d)) => self.held = Some(d),
                None => break,
            }
        }
        for i in h.input.drain(..) {
            if cfg!(feature = "radio-test") {
                puts(&match &i {
                    Input::Keys(r) => format!("[bt] tastiera: rapporto {:02x?}\n", &r[..4]),
                    Input::Mouse(r) => format!("[bt] mouse: rapporto {:02x?}\n", &r[..4]),
                    Input::Media(u, on) => format!("[bt] tasto del suono {u:02x} {on}\n"),
                });
            }
            match i {
                Input::Keys(r) => crate::usbhid::feed(false, &r),
                Input::Mouse(r) => crate::usbhid::feed(true, &r),
                Input::Media(u, on) => crate::usbhid::feed_media(u, on),
            }
        }
        if h.changed() {
            let m = home();
            (m.bonds, m.dirty) = (h.bonds().to_vec(), true);
        }
        let level = crate::snd::level();
        for k in h.keys.drain(..) {
            press(match k {
                Key::Play => Tasto::Suona,
                Key::Stop => Tasto::Ferma,
                Key::Next => Tasto::Avanti,
                Key::Previous => Tasto::Indietro,
                Key::Louder => Tasto::Volume((level + 60).min(1000)),
                Key::Softer => Tasto::Volume((level - 60).max(0)),
                Key::Mute => Tasto::Muto,
            });
        }
        let dead = h.dead();
        self.voices();
        if !pump() || dead { Err(DEAD) } else { Ok(()) }
    }

    /// Ogni cuffia pronta è una scheda del motore; quando si suona si sveglia, e il volume è uno solo.
    fn voices(&mut self) {
        let Some(h) = &mut self.host else { return };
        let now: Vec<(Id, Sound)> = h.sounds().collect();
        self.voices.retain(|v| now.contains(&(v.who, v.sound)) || (v.leave(), false).1);
        for (who, s) in now {
            if self.voices.iter().any(|v| v.who == who) || self.voices.len() == 4 {
                continue;
            }
            let name = h.bonds().iter().find(|b| b.addr == who).map(|b| b.name.clone()).filter(|n| !n.is_empty()).unwrap_or("Cuffie Bluetooth".into());
            let (air, path) = (Air::new(), Path { handle: s.handle, cid: s.cid, mtu: s.mtu, acl: h.packet() });
            wire(|w| w.iter_mut().for_each(|w| w.from.push((air.pipe.clone(), None))));
            crate::snd::add(Box::new(Blue::new(name, Conf::a2dp(s.sbc), path, air.clone(), Box::new(now_us), kick)));
            self.voices.push(Voice { who, sound: s, air, vol: None, level: 0, before: 0 });
        }
        let level = crate::snd::level();
        for v in &mut self.voices {
            let (live, late) = h.play(&v.who, v.air.want.load(Acquire));
            v.air.live.store(live, Release);
            late.into_iter().for_each(|l| v.air.late.store(l.min(1_000_000), Relaxed));
            match h.volume(&v.who, None) {
                // Cambiato da loro, o appena saputo: il computer lo segue.
                Some(n) if v.vol != Some(n) => {
                    if v.vol.replace(n).is_none() {
                        v.before = level;
                        v.air.loud.store(true, Relaxed);
                        crate::snd::revolume();
                    }
                    press(Tasto::Volume(from_abs(n)));
                }
                Some(n) if v.level != level && to_abs(level) != n => v.vol = h.volume(&v.who, Some(to_abs(level))),
                _ => {}
            }
            v.level = level;
        }
    }
}

impl Voice {
    /// Se ne va: la scheda esce dal motore, e gli altoparlanti ritrovano il volume di prima.
    fn leave(&self) {
        self.air.gone.store(true, Release);
        wire(|w| w.iter_mut().for_each(|w| w.from.retain(|f| !Arc::ptr_eq(&f.0, &self.air.pipe))));
        if self.vol.is_some() {
            press(Tasto::Volume(self.before));
        }
    }
}

/// Un tasto delle cuffie, per la scrivania.
fn press(t: Tasto) {
    if cfg!(feature = "radio-test") {
        puts(&format!("[bt] tasto {t:?}\n"));
    }
    let k = &mut home().keys;
    if k.len() < 32 {
        k.push_back(t);
    }
}

/// Ciò che resta senza controller: abbinati, interruttore, se le chiavi sono da salvare.
struct Home {
    bonds: Vec<Bond>,
    off: bool,
    dirty: bool,
    /// Il controller se n'è andato: chi teneva giù un tasto non può più dire di averlo alzato.
    lift: bool,
    /// Tasti delle cuffie che la scrivania non ha ancora preso.
    keys: VecDeque<Tasto>,
}

static mut DEV: Option<BtUsb> = None;
static mut HOME: Home = Home { bonds: Vec::new(), off: false, dirty: false, lift: false, keys: VecDeque::new() };

fn dev() -> &'static mut Option<BtUsb> {
    // SAFETY: solo dal core 0 (avvio e ciclo principale), un chiamante alla volta.
    unsafe { &mut *core::ptr::addr_of_mut!(DEV) }
}

fn home() -> &'static mut Home {
    // SAFETY: come `dev`.
    unsafe { &mut *core::ptr::addr_of_mut!(HOME) }
}

fn host() -> Option<&'static mut Host> {
    dev().as_mut()?.host.as_mut()
}

/// Avvia il controller Bluetooth trovato da `usbhid.rs`. Ne serve uno: gli altri si spengono.
pub fn start(host: usize, d: Dev, id: (u16, u16), cfg: &[u8]) {
    if dev().is_some() {
        crate::usbhid::hc(host, |hc| hc.disable(d));
        return puts("[bt] un altro controller è già acceso\n");
    }
    match BtUsb::open(host, d, id, cfg) {
        Ok(b) => *dev() = Some(b),
        Err(e) => puts(&format!("[bt] controller USB: {}\n", e)),
    }
}

/// Le luci delle tastiere (bit 1: Bloc Maiusc).
pub fn leds(on: u8) {
    if let Some(h) = host() {
        h.leds(on);
    }
}

/// Un giro, dal ciclo principale.
pub fn tick() {
    if core::mem::take(&mut home().lift) {
        crate::usbhid::feed(false, &[0; 8]);
        crate::usbhid::feed(true, &[0; 4]);
        [0xE9, 0xEA].into_iter().for_each(|u| crate::usbhid::feed_media(u, false));
    }
    let Some(b) = dev() else { return };
    if let Err(e) = b.turn() {
        puts(&format!("[bt] controller USB: {}\n", e));
        b.end();
        wire(|w| w.take().map(|mut w| w.usb.shut()));
        *dev() = None;
    }
}

/// Il dispositivo `id` (`Radio::id`) non c'è più, o il sistema si sospende.
pub fn stop(hc: &mut Hc, id: usize) {
    if let Some(b) = dev().take_if(|b| b.id == id) {
        b.end();
        wire(|w| w.take().map(|mut w| w.usb.close(hc)));
    }
}

/// La radio per la scrivania (`haiku_desk::bluetooth`).
pub static HOOKS: haiku_desk::bluetooth::Radio = haiku_desk::bluetooth::Radio {
    stato,
    accendi: |on| {
        home().off = !on;
        if let Some(h) = host() {
            h.power(on);
        }
    },
    cerca: || {
        if let Some(h) = host() {
            h.search();
        }
    },
    abbina: |id| {
        if let Some(h) = host() {
            h.pair(id);
        }
    },
    rispondi: |yes| {
        if let Some(h) = host() {
            h.answer(yes);
        }
    },
    collega: |id, on| {
        if let Some(h) = host() {
            h.connect(id, on);
        }
    },
    carica: |name, b| {
        let ok = crate::btfw::give(name, b);
        if ok && crate::btfw::want().is_empty() {
            if let Some(b) = dev().take() {
                *dev() = Some(b.reload());
            }
        }
        ok
    },
    tasto: || home().keys.pop_front(),
    dimentica: |id| {
        let m = home();
        m.dirty |= m.bonds.iter().any(|b| b.addr == *id);
        m.bonds.retain(|b| b.addr != *id);
        if let Some(h) = host() {
            h.forget(id);
        }
    },
    chiavi: || home().bonds.iter().map(Bond::line).collect(),
    cambiate: || core::mem::take(&mut home().dirty),
    ricorda: |v| {
        let m = home();
        m.bonds = v.iter().filter_map(|l| Bond::parse(l)).collect();
        if !m.bonds.is_empty() {
            puts(&format!("[ok] bluetooth: {} dispositivi abbinati\n", m.bonds.len()));
        }
        // Il controller era già acceso: riparte da questi.
        if let Some(h) = host() {
            h.adopt(m.bonds.clone());
        }
    },
};

fn what(w: What) -> Cosa {
    match w {
        What::Keyboard => Cosa::Tastiera,
        What::Mouse => Cosa::Mouse,
        What::Input => Cosa::Ingresso,
        What::Sound => Cosa::Suono,
        What::Gamepad => Cosa::Gamepad,
        What::Unsure => Cosa::Ignoto,
        What::Other => Cosa::Altro,
    }
}

fn stato() -> Option<Stato> {
    let b = dev().as_ref()?;
    let want = crate::btfw::want();
    let di = |f: &str| match f.split('/').next() {
        Some("intel") => "Intel",
        Some("rtl_bt") => "Realtek",
        Some("mediatek") => "MediaTek",
        _ => "Qualcomm",
    };
    let programma = want.first().map(|f| Programma { di: di(f.name), manca: want.iter().map(|f| File { nome: f.name, byte: f.len }).collect(), ..Programma::default() });
    let Some(h) = &b.host else { return Some(Stato { avvio: true, programma, ..Stato::default() }) };
    let near = |n: &Near| Dispositivo { id: n.addr, nome: n.name.clone(), cosa: what(n.what), collegato: false, batteria: None, da_rifare: false };
    // Chi non sappiamo usare si mostra solo se ha un nome, e dopo gli altri. Molte cuffie si annunciano anche in LE.
    let (ours, rest): (Vec<_>, Vec<_>) = h.near.iter().partition(|n| n.what != What::Other);
    Some(Stato {
        avvio: false,
        programma,
        cerca: h.searching(),
        abbinati: h
            .bonds()
            .iter()
            .map(|b| {
                let (up, battery) = h.state(&b.addr);
                Dispositivo { id: b.addr, nome: b.name.clone(), cosa: what(b.what), collegato: up, batteria: battery, da_rifare: h.stale(&b.addr) }
            })
            .collect(),
        vicini: ours.iter().chain(rest.iter().filter(|n| !n.name.is_empty() && !ours.iter().any(|o| o.name == n.name))).map(|n| near(n)).collect(),
        abbina: h.pairing.as_ref().map(|p| {
            let step = match p.step {
                Step::Connecting => Passo::Mi,
                Step::Working => Passo::Lavoro,
                Step::Type(n) => Passo::Scrivi(n),
                Step::Compare(n) => Passo::Confronta(n),
                Step::Done => Passo::Fatto,
                Step::Failed(e) => Passo::Fallito(e),
            };
            (p.name.clone(), step)
        }),
    })
}

/// Prova in QEMU (`radio-test`, scripts/test-usb-radio.sh), insieme a quella del Wi-Fi: cerca, abbina una
/// tastiera col numero, un mouse del modo vecchio, una tastiera classica e delle cuffie, ci suona una nota mentre il ciclo principale è
/// fermo, spegne e riaccende. Se ci sono già abbinati (secondo avvio) aspetta che tornino.
pub fn test() {
    use haiku_desk::bluetooth as b;
    /// Passo, da quando, ultimo numero detto.
    static mut AT: (usize, u64, u32) = (0, 0, u32::MAX);
    const NAMES: [&str; 4] = ["Tastiera finta", "Mouse finto", "Tastiera classica", "Cuffie"];
    /// Quanti abbinati.
    static mut DONE: usize = 0;
    static mut NOTE: Option<(u32, Arc<Pipe>)> = None;
    // SAFETY: solo dal ciclo della scrivania.
    let (at, done, note) = unsafe { (&mut *core::ptr::addr_of_mut!(AT), &mut *core::ptr::addr_of_mut!(DONE), &mut *core::ptr::addr_of_mut!(NOTE)) };
    let Some(s) = b::stato() else { return };
    if s.avvio {
        // Vuole il suo programma (scripts/test-bt-programma.sh): la persona dice di sì, e se non arriva ci riprova.
        if let Some(p) = s.programma.filter(|p| p.arriva.is_none()) {
            puts(&format!("[bt] prova programma: {}\n", p.testo(true)));
            b::scarica();
        }
        return;
    }
    let all = s.abbinati.len() == NAMES.len() && s.abbinati.iter().all(|d| d.collegato);
    let pair = |name: &str| s.vicini.iter().find(|d| d.nome == name).map(|d| b::abbina(&d.id));
    let next = match at.0 {
        0 if !s.abbinati.is_empty() => 20,
        0 => {
            b::cerca();
            1
        }
        1 if !s.cerca => {
            let v: Vec<String> = s.vicini.iter().map(|d| format!("{} ({})", d.nome, d.cosa.nome())).collect();
            puts(&format!("[bt] prova trovati: {}\n", v.join(", ")));
            pair(NAMES[0]).map_or(99, |_| 2)
        }
        2 => match s.abbina {
            Some((_, Passo::Scrivi(n))) if n != at.2 => {
                puts(&format!("[bt] prova scrivi {n:06}\n"));
                at.2 = n;
                at.0
            }
            Some((n, Passo::Fatto)) => {
                puts(&format!("[bt] prova abbinato: {n}\n"));
                b::rispondi(false);
                *done += 1;
                NAMES.get(*done).map_or(5, |n| pair(n).map_or(99, |_| 2))
            }
            Some((n, Passo::Fallito(e))) => {
                puts(&format!("[ERRORE] bt {n}: {e}\n"));
                99
            }
            _ => at.0,
        },
        5 if all && now_us() - at.1 > 2_000_000 => {
            let v: Vec<String> = s.abbinati.iter().map(|d| format!("{} {} {:?}", d.nome, d.cosa.nome(), d.batteria)).collect();
            puts(&format!("[bt] prova collegati: {}\n", v.join(", ")));
            // Più di un secondo di nota a 1 kHz, tutta nel tubo.
            let p = Pipe::new(1 << 18);
            (0..62_400).for_each(|i: i32| _ = p.write(&[(((i % 48 - 24).abs() - 12) * 2000) as i16; 2].map(i16::to_le_bytes).concat()));
            let cfg = haudio::hal::Config::new(crate::snd::RATE, 2, haudio::fmt::Fmt::S16);
            *note = crate::snd::with(|e| e.attach(crate::snd::SYSTEM, haudio::engine::To::Out, cfg, haudio::engine::Source::Pipe(p.clone())).ok()).flatten().map(|id| (id, p));
            8
        }
        // La nota è partita: per un secondo nessuno passa di qui.
        8 if note.as_ref().is_some_and(|(id, _)| crate::snd::with(|e| e.taken(*id)).is_some_and(|n| n > 0)) => {
            let d = note.as_ref().and_then(|(id, _)| crate::snd::with(|e| e.status(*id))?).map_or(0, |s| s.delay_us / 1000);
            let end = now_us() + 1_000_000;
            while now_us() < end {
                core::hint::spin_loop();
            }
            puts(&format!("[bt] prova nota: ciclo fermo per un secondo, ritardo {d} ms\n"));
            press(Tasto::Volume(300));
            9
        }
        9 if note.as_ref().is_none_or(|(_, p)| p.is_empty()) && now_us() - at.1 > 1_000_000 => {
            note.take().map(|(id, _)| crate::snd::with(|e| e.detach(id)));
            10
        }
        // Le cuffie riposano.
        10 if now_us() - at.1 > 6_000_000 => {
            b::accendi(false);
            11
        }
        11 if now_us() - at.1 > 3_000_000 => {
            puts(&format!("[bt] prova da spento: {} collegati\n", s.abbinati.iter().filter(|d| d.collegato).count()));
            b::accendi(true);
            6
        }
        6 if all => {
            puts("[bt] prova riacceso: tornati tutti\n");
            7
        }
        7 if !all => {
            puts("[bt] prova: persi\n");
            21
        }
        20 | 21 if all => {
            puts(if at.0 == 20 { "[bt] prova dopo il riavvio: tornati tutti\n" } else { "[bt] prova dopo lo stacco: tornati tutti\n" });
            99
        }
        n => n,
    };
    if next != at.0 {
        (at.0, at.1) = (next, now_us());
    }
}
