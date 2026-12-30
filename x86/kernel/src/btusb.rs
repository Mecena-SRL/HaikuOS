//! Controller Bluetooth USB (classe E0/01/01) su xHCI: comandi HCI con richieste di controllo, eventi dalla
//! pipe interrupt IN, dati ACL sulle pipe bulk. Il firmware del produttore, a chi lo vuole, lo dà
//! `haiku_bt::vendor` (dalla sandbox, `fwbox`); poi l'avvio è `haiku_bt::Init`, e tutto il resto (ricerca,
//! abbinamento, tastiere, mouse, gamepad, cuffie) `haiku_bt::host::Host`: qui si spostano byte. Lavora in secondo piano
//! (`tick`, dal ciclo principale) e non aspetta mai. I dispositivi abbinati restano in `Home` anche senza
//! controller.
//!
//! Le pipe (`Wire`) le fa avanzare anche il giro del motore audio (`kick`): una cuffia riceve i suoi pacchetti
//! anche mentre la scrivania disegna. Chi arriva secondo non aspetta: lascia il giro all'altro. La voce delle cuffie
//! (`Call`) ha due pipe isocrone sue, su un'altra interfaccia, accese solo finché qualcuno ascolta.
//! Mai provato su un controller vero (QEMU non ne emula).

use alloc::{boxed::Box, collections::VecDeque, format, string::String, sync::Arc, vec::Vec};
use core::sync::atomic::{AtomicBool, Ordering::*};

use haiku_bt::host::{self, Bond, Codec, Host, Key, Near, Out, Sound, Step, What};
use haiku_bt::input::Input;
use haiku_bt::vendor::{Ask, Done, Loader, INTEL};
use haiku_bt::{Flow, Init, CMD, USB_CLASS, USB_CMD};
use haiku_desk::bluetooth::{Cosa, Dispositivo, Id, Passo, Stato, Tasto};
use haudio::blue::{Air, Blue, Music, Path};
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
/// Mentre si carica il firmware la scrivania aspetta al più tanto per giro, e meno se il controller tace.
const LOAD_US: u64 = 4_000;
const QUIET_US: u64 = 700;
const DEAD: &str = "non risponde più";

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

/// La pipe in uscita: `N_OUT` posti, e quelli in volo (TRB e byte) dal più vecchio.
struct Outlet {
    ring: Ring,
    ep: u8,
    at: u64,
    sent: [(u64, usize); N_OUT],
    first: usize,
    busy: usize,
}

impl Outlet {
    /// Libera i posti di chi è arrivato.
    fn reap(&mut self, usb: &mut Radio) {
        while self.busy > 0 {
            let (trb, n) = self.sent[self.first];
            if usb.poll(trb, n).is_none() {
                break;
            }
            (self.first, self.busy) = ((self.first + 1) % N_OUT, self.busy - 1);
        }
    }

    /// Il prossimo posto: ce n'è uno se `busy < N_OUT`.
    fn slot(&mut self) -> &mut [u8] {
        let at = self.at + ((self.first + self.busy) % N_OUT * OUT_SLOT) as u64;
        // SAFETY: memoria nostra, lunga `OUT_SLOT` e non in volo.
        unsafe { core::slice::from_raw_parts_mut(at as *mut u8, OUT_SLOT) }
    }

    /// Manda i primi `n` byte di quel posto.
    fn push(&mut self, usb: &mut Radio, n: usize) {
        let k = (self.first + self.busy) % N_OUT;
        self.sent[k] = (usb.push(&mut self.ring, self.ep, self.at + (k * OUT_SLOT) as u64, n), n);
        self.busy += 1;
    }
}

/// Le pipe del controller e i posti che ha per i dati.
struct Wire {
    usb: Radio,
    events: Inlet,
    data: Inlet,
    /// Un Intel senza firmware: anche dalla pipe dei dati arrivano eventi.
    raw: bool,
    out: Outlet,
    flow: Option<Flow>,
    /// Per il ciclo principale: eventi e dati arrivati, un messaggio dietro l'altro.
    heard: Arc<Pipe>,
    got: Arc<Pipe>,
    /// Da mandare: prima i messaggi di `Host`, poi il suono di ogni cuffia. Con l'intestazione già letta.
    from: Vec<(Arc<Pipe>, Option<[u8; 4]>)>,
    call: Option<Call>,
    _rings: Dma,
    _bufs: Dma,
}

/// Un'alternativa dell'interfaccia della voce: numero, e per ogni verso (ingresso, uscita) endpoint, byte per
/// pacchetto e intervallo.
#[derive(Clone, Copy)]
struct Alt {
    iface: u8,
    alt: u8,
    eps: [(u8, u16, u8); 2],
}

/// Le alternative che portano la voce. Ogni pacchetto USB sta in `CELL` byte.
fn alts(cfg: &[u8]) -> Vec<Alt> {
    let (mut v, mut i, mut now) = (Vec::new(), 0, None);
    while let Some(x) = cfg.get(i..i + 2).and_then(|h| cfg.get(i..i + h[0] as usize)).filter(|x| x.len() >= 2) {
        match x[1] {
            4 if x.len() >= 9 => now = ((x[5], x[6], x[7]) == USB_CLASS).then_some(Alt { iface: x[2], alt: x[3], eps: [(0, 0, 0); 2] }),
            5 if x.len() >= 7 && x[3] & 3 == 1 => {
                if let Some(a) = &mut now {
                    a.eps[(x[2] & 0x80 == 0) as usize] = (x[2], u16::from_le_bytes([x[4], x[5]]) & 0x7FF, x[6]);
                    if a.eps.iter().all(|e| (1..=CELL as u16).contains(&e.1)) {
                        v.push(*a);
                    }
                }
            }
            _ => {}
        }
        i += x.len();
    }
    v
}

/// Posti in volo della voce per verso, e quanto è grande ognuno: in arrivo un pacchetto USB, in partenza un pezzo.
const CELLS: usize = 32;
const CELL: usize = 64;

/// La voce di una cuffia sulle pipe isocrone, un pacchetto USB al millesimo. I pezzi (tre byte di intestazione e i
/// dati) ne prendono uno o più, e quelli che restano fino al pezzo dopo partono vuoti: così la coda dice quanto tempo
/// manca, e il controller riceve al passo dell'aria.
struct Call {
    who: host::Voice,
    air: Arc<Air>,
    alt: Alt,
    /// Dati per pezzo, e quanto dura (decimi di ms).
    size: usize,
    time: usize,
    rings: [Ring; 2],
    /// Di chi è ogni TRB, per verso.
    tags: [[u8; RING]; 2],
    cells: [u64; 2],
    /// Il prossimo posto che arriva; il più vecchio in partenza, e quanti sono in volo.
    next: usize,
    first: usize,
    busy: usize,
    /// Decimi di ms avanzati dai pezzi da 7,5.
    rest: usize,
    acc: [u8; 3 + 255 + CELL],
    n: usize,
    _mem: [Dma; 2],
}

impl Call {
    /// L'alternativa giusta: per la voce a 16 kHz un pezzo intero per pacchetto, se c'è; se no 8 (o 16) byte al
    /// millesimo più l'intestazione, un pezzo ogni tre.
    fn pick(alts: &[Alt], wide: bool) -> Option<(Alt, usize, usize)> {
        let least = |n: u16| alts.iter().filter(|a| a.eps.iter().all(|e| e.1 >= n)).min_by_key(|a| a.eps[1].1).copied();
        let whole = least(63).filter(|_| wide).map(|a| (a, 60, 75));
        whole.or_else(|| if wide { least(9).map(|a| (a, 24, 30)) } else { least(17).map(|a| (a, 48, 30)) })
    }

    fn open(usb: &mut Radio, alts: &[Alt], who: host::Voice, air: Arc<Air>) -> Option<Call> {
        let ((alt, size, time), mem) = (Call::pick(alts, who.wide)?, [usb.alloc(1)?, usb.alloc(0)?]);
        let ring = |k: usize| mem[0].phys + (k * RING * 16) as u64;
        let every = |v: u8| v.clamp(1, 16) as u32 - 1 + if usb.high() { 0 } else { 3 };
        let eps: [_; 2] = core::array::from_fn(|k| (alt.eps[k].0, 5 - 4 * k as u32, alt.eps[k].1 as u32, every(alt.eps[k].2), ring(k)));
        let cells = [mem[1].phys, mem[1].phys + (CELLS * CELL) as u64];
        let rings = [0, 1].map(|k| Ring::new(ring(k) as usize));
        let mut c = Call { who, air, alt, size, time, rings, tags: [[0; RING]; 2], cells, next: 0, first: 0, busy: 0, rest: 0, acc: [0; 3 + 255 + CELL], n: 0, _mem: mem };
        if !usb.switch(alt.iface, alt.alt, &eps, &[]) {
            c.close(usb);
            return None;
        }
        c.air.said.clear();
        (0..CELLS).for_each(|k| c.want(usb, k));
        usb.go(alt.eps[0].0);
        Some(c)
    }

    fn close(&mut self, usb: &mut Radio) {
        usb.switch(self.alt.iface, 0, &[], &self.alt.eps.map(|e| e.0));
    }

    /// Il posto `k` aspetta un pacchetto.
    fn want(&mut self, usb: &mut Radio, k: usize) {
        let trb = usb.slice(&mut self.rings[0], self.cells[0] + (k * CELL) as u64, self.alt.eps[0].1 as usize, true);
        self.rings[0].index(trb).into_iter().for_each(|i| self.tags[0][i] = k as u8);
    }

    /// Un pacchetto arrivato: i pezzi interi vanno a chi ascolta. Dopo un buco si riparte dalla prossima intestazione.
    fn hear(&mut self, k: usize, len: usize) {
        // SAFETY: il controller ha finito di scrivere `len` ≤ `CELL` byte in questo posto, memoria nostra.
        let b = unsafe { core::slice::from_raw_parts((self.cells[0] + (k * CELL) as u64) as *const u8, len.min(CELL)) };
        let ours = |h: &[u8]| h.len() >= 3 && u16::from_le_bytes([h[0], h[1]]) & 0xFFF == self.who.handle;
        if self.n == 0 && !ours(b) {
            return;
        }
        self.acc[self.n..self.n + b.len()].copy_from_slice(b);
        self.n += b.len();
        while self.n >= 3 {
            let end = 3 + self.acc[2] as usize;
            if !ours(&self.acc[..3]) {
                self.n = 0;
            }
            if self.n < end {
                return;
            }
            if self.air.heard.room() >= end - 3 {
                self.air.heard.write(&self.acc[3..end]);
            }
            self.acc.copy_within(end..self.n, 0);
            self.n -= end;
        }
    }

    /// Un giro, anche dall'interrupt.
    fn turn(&mut self, usb: &mut Radio) {
        let [(ein, most, _), (eout, mps, _)] = self.alt.eps;
        let mut some = false;
        while let Some((trb, left)) = usb.sliced(ein) {
            let Some(k) = self.rings[0].index(trb).map(|i| self.tags[0][i] as usize) else { continue };
            // Quelli prima di lui senza esito sono persi.
            while self.next != k {
                self.want(usb, self.next);
                self.next = (self.next + 1) % CELLS;
            }
            if let Some(left) = left {
                self.hear(k, (most as usize).saturating_sub(left));
            }
            self.want(usb, k);
            (self.next, some) = ((k + 1) % CELLS, true);
        }
        if some {
            usb.go(ein);
        }
        while let Some((trb, _)) = usb.sliced(eout) {
            let Some(k) = self.rings[1].index(trb).map(|i| self.tags[1][i] as usize) else { continue };
            let n = (k + CELLS - self.first) % CELLS + 1;
            if n <= self.busy {
                (self.first, self.busy) = ((k + 1) % CELLS, self.busy - n);
            }
        }
        let mut go = false;
        // Al più otto pezzi: con quelli vuoti sono 64 TRB.
        while self.busy < 8 && self.air.said.len() >= self.size {
            let k = (self.first + self.busy) % CELLS;
            let at = self.cells[1] + (k * CELL) as u64;
            // SAFETY: memoria nostra, lunga `CELL` ≥ 3 + `size`, e non in volo.
            let b = unsafe { core::slice::from_raw_parts_mut(at as *mut u8, CELL) };
            b[..2].copy_from_slice(&self.who.handle.to_le_bytes());
            b[2] = self.size as u8;
            self.air.said.read(&mut b[3..3 + self.size]);
            let (mut from, all) = (0, 3 + self.size);
            self.rest += self.time;
            while self.rest >= 10 {
                self.rest -= 10;
                let n = (all - from).min(mps as usize);
                let trb = usb.slice(&mut self.rings[1], at + from as u64, n, self.rest < 10);
                self.rings[1].index(trb).into_iter().for_each(|i| self.tags[1][i] = k as u8);
                from += n;
            }
            (self.busy, go) = (self.busy + 1, true);
        }
        if go {
            usb.go(eout);
        }
        // Restano meno di 8 ms: chi parla ne dia ancora.
        if self.busy * self.time < 80 {
            self.air.dry.store(true, Relaxed);
        }
    }
}

impl Wire {
    /// Quello che è arrivato e quello che si può mandare. Dall'interrupt: niente memoria, niente attese.
    fn turn(&mut self) {
        while self.heard.room() > MSG / 2 {
            let Some(n) = self.events.take(&mut self.usb, 2, event_len) else { break };
            let m = &self.events.acc[..n];
            if !self.flow.as_mut().is_some_and(|f| f.event(m)) {
                self.heard.write(m);
            }
            self.events.acc.drain(..n);
        }
        while self.raw && self.heard.room() > MSG / 2 {
            let Some(n) = self.data.take(&mut self.usb, 2, event_len) else { break };
            self.heard.write(&self.data.acc[..n]);
            self.data.acc.drain(..n);
        }
        while !self.raw && self.got.room() > MSG {
            let Some(n) = self.data.take(&mut self.usb, 4, data_len) else { break };
            self.got.write(&self.data.acc[..n]);
            self.data.acc.drain(..n);
        }
        if let Some(c) = &mut self.call {
            c.turn(&mut self.usb);
        }
        self.out.reap(&mut self.usb);
        let Some(flow) = &mut self.flow else { return };
        for (p, head) in &mut self.from {
            while self.out.busy < N_OUT {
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
                let n = data_len(&h).min(OUT_SLOT - 4) + 4;
                let to = &mut self.out.slot()[..n];
                to[..4].copy_from_slice(&h);
                p.read(&mut to[4..]);
                *head = None;
                // Per un collegamento che non c'è più: buttato.
                if go.is_some() {
                    self.out.push(&mut self.usb, n);
                }
            }
        }
    }

    /// Accende le pipe della voce, o le spegne.
    fn talk(&mut self, alts: &[Alt], to: Option<(host::Voice, Arc<Air>)>) -> bool {
        if let Some(mut c) = self.call.take() {
            c.close(&mut self.usb);
        }
        self.call = to.and_then(|(v, air)| Call::open(&mut self.usb, alts, v, air));
        self.call.is_some()
    }

    fn command(&mut self, c: &[u8]) -> Option<()> {
        self.usb.control(USB_CMD.0, USB_CMD.1, 0, c)
    }

    /// Un tratto di strada col firmware del produttore. `Some` quando ha finito, `Err` se il controller non c'è più.
    fn load(&mut self, l: &mut Loader) -> Result<Option<Done>, &'static str> {
        let from = now_us();
        let mut last = from;
        loop {
            self.turn();
            if self.usb.dead() {
                return Err(DEAD);
            }
            let (now, mut quiet) = (now_us(), true);
            while let Some(e) = next(&self.heard, 2, event_len) {
                l.event(&e);
                quiet = false;
            }
            if let Some(r) = l.turn(now) {
                return Ok(Some(r));
            }
            while let Some(a) = l.ask(|a| self.out.busy < if matches!(a, Ask::Bulk(_)) { N_OUT } else { 1 }) {
                quiet = false;
                match a {
                    // Un comando perso lo dice la risposta che non arriva.
                    Ask::Command(c) => _ = self.command(&c),
                    Ask::Bulk(b) => {
                        self.out.slot()[..b.len()].copy_from_slice(&b);
                        self.out.push(&mut self.usb, b.len());
                    }
                    Ask::Write(s, d) => l.answer(self.usb.request(s, &d, 0)),
                    Ask::Read(s, n) => l.answer(self.usb.request(s, &[], n)),
                }
            }
            if !quiet {
                last = now;
            }
            if now - last > QUIET_US || now - from > LOAD_US {
                return Ok(None);
            }
            core::hint::spin_loop();
        }
    }
}

/// I file di un archivio del firmware, per `Loader`.
fn files(archive: &str) -> Vec<(String, Vec<u8>)> {
    if !crate::mem::big_heap() {
        return Vec::new();
    }
    match crate::fwbox::open(crate::fwbox::BLUETOOTH, archive) {
        Ok(t) => haiku_disks::install::untar(&t).into_iter().map(|(n, b)| (n.into(), b.into())).collect(),
        Err(e) => {
            puts(&format!("[bt] firmware {e}\n"));
            Vec::new()
        }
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
    fn end(&mut self) {
        self.games.iter_mut().for_each(|g| g.nav.release(&mut |n| home().up.push(n)));
        self.voices.iter().for_each(Voice::leave);
        home().lift = self.host.is_some();
    }
}

/// Un controller di gioco: il suo numero in `usbpad.rs`, e i tasti che tiene giù.
struct Game {
    who: Id,
    id: u32,
    nav: haiku_gamepad::nav::State,
    here: bool,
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
    /// La voce, finché qualcuno ascolta dal loro microfono.
    talk: Option<host::Voice>,
}

/// Il volume del computer (0-1000) e il loro.
fn to_abs(v: i32) -> u8 {
    ((v * 127 + 500) / 1000).clamp(0, 127) as u8
}

fn from_abs(v: u8) -> i32 {
    (v as i32 * 1000 + 63) / 127
}

pub struct BtUsb {
    /// `Radio::id`.
    id: usize,
    heard: Arc<Pipe>,
    got: Arc<Pipe>,
    out: Arc<Pipe>,
    /// Un pacchetto che nel tubo non ci stava.
    held: Option<Vec<u8>>,
    alts: Vec<Alt>,
    voices: Vec<Voice>,
    games: Vec<Game>,
    /// Il firmware del produttore, finché non c'è, e da quando.
    loader: Option<Loader>,
    from: u64,
    init: Init,
    host: Option<Host>,
    /// Avvio: entro quando la prossima risposta. Riparte a ogni risposta: i primi giri della scrivania possono
    /// durare secondi.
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

/// Chi monta moduli Broadcom, a partire da Apple (i Mac dal 2011 al 2017): il controller si dichiara «del produttore»,
/// ma le pipe sono quelle di tutti.
const BROADCOM: [u16; 11] = [0x05AC, 0x0A5C, 0x0489, 0x04CA, 0x050D, 0x0930, 0x0B05, 0x0BB4, 0x105B, 0x13D3, 0x413C];

/// Eventi, dati in arrivo e dati in partenza, se il dispositivo è un controller Bluetooth (classe sul
/// dispositivo o sull'interfaccia 0). Quelle della voce, su un'altra interfaccia, le trova `alts`.
fn pipes(vid: u16, dev_class: (u8, u8, u8), cfg: &[u8]) -> Option<Pipes> {
    let ours = |c| c == USB_CLASS || c == (0xFF, 1, 1) && BROADCOM.contains(&vid);
    let (mut bt, mut first, mut p, mut i) = (ours(dev_class), false, [None; 3], 0);
    while i + 2 <= cfg.len() {
        let len = cfg[i] as usize;
        let x = cfg.get(i..i + len).filter(|_| len >= 2)?;
        match x[1] {
            4 if len >= 9 => {
                first = x[2] == 0 && x[3] == 0;
                bt |= first && ours((x[5], x[6], x[7]));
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
pub fn is(vid: u16, dev_class: (u8, u8, u8), cfg: &[u8]) -> bool {
    pipes(vid, dev_class, cfg).is_some()
}

impl BtUsb {
    fn open(host: usize, d: Dev, cfg: &[u8], (vid, pid): (u16, u16)) -> Result<BtUsb, &'static str> {
        // La classe l'ha già guardata chi l'ha trovato.
        let pool = crate::usbhid::pool(host).unwrap_or(crate::blkdev::Mem::System);
        let parts = pipes(vid, USB_CLASS, cfg).and_then(|p| Some((p, pool.alloc(2)?, pool.alloc(2)?)));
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
        let out = Outlet { ring: Ring::new(at(2) as usize), ep: p[2].0, at: out_at, sent: [(0, 0); N_OUT], first: 0, busy: 0 };
        let w = Wire { usb, events, data, raw: vid == INTEL, out, flow: None, heard, got, from, call: None, _rings: rings, _bufs: bufs };
        wire(|x| *x = Some(w));
        let loader = Some(Loader::new(vid, pid, files));
        Ok(BtUsb { id, heard: heard2, got: got2, out: to, held: None, alts: alts(cfg), voices: Vec::new(), games: Vec::new(), loader, from: now_us(), init: Init::default(), host: None, end: 0 })
    }

    /// Il firmware del produttore, poi l'avvio. Anche se non è andata bene: qualcuno ne ha uno suo che basta.
    fn load(&mut self) -> Result<(), &'static str> {
        let Some(l) = &mut self.loader else { return Ok(()) };
        let Some(r) = wire(|w| w.as_mut().map_or(Err(DEAD), |w| w.load(l)))? else { return Ok(()) };
        self.loader = None;
        match r {
            Ok(None) => {}
            Ok(Some(name)) => puts(&format!("[ok] bluetooth: firmware {name}, {} ms\n", (now_us() - self.from) / 1000)),
            Err(e) => puts(&format!("[bt] firmware: {e}\n")),
        }
        let mut c = [0; CMD];
        let n = self.init.start(&mut c).unwrap_or(0);
        self.end = now_us() + START_US;
        let start = |w: &mut Wire| {
            w.raw = false;
            w.data.acc.clear();
            w.command(&c[..n])
        };
        wire(|w| w.as_mut().and_then(start)).ok_or("comando rifiutato via USB")
    }

    /// Quello che è arrivato e quello che c'è da mandare. `Err`: non risponde più.
    fn turn(&mut self) -> Result<(), &'static str> {
        self.load()?;
        if self.loader.is_some() {
            return Ok(());
        }
        let command = |c: &[u8]| wire(|w| w.as_mut()?.command(c));
        // Un giro, e se il controller c'è ancora.
        let pump = || wire(|w| w.as_mut().is_some_and(|w| (w.turn(), !w.usb.dead()).1));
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
        let mut usb = 0;
        crate::usbhid::pads(|p| usb += p.count() as u8);
        h.players = usb;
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
        self.games.iter_mut().for_each(|g| g.here = false);
        h.pads(|who, g| {
            let k = self.games.iter().position(|x| x.who == who).unwrap_or_else(|| {
                puts(&format!("[ok] controller di gioco Bluetooth: {}{}\n", g.kind.name(), if g.rumbles() { ", con vibrazione" } else { "" }));
                self.games.push(Game { who, id: crate::usbpad::number(), nav: Default::default(), here: true });
                self.games.len() - 1
            });
            self.games[k].here = true;
            crate::usbpad::drive(&mut self.games[k].nav, &g.pad, now_us(), &mut crate::usbhid::feed_nav);
        });
        // Chi se n'è andato non tiene giù niente.
        self.games.retain_mut(|g| g.here || (g.nav.release(&mut crate::usbhid::feed_nav), false).1);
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
            let music = match s.codec {
                Codec::Sbc(b) => Some(Music::sbc(Conf::a2dp(b))),
                Codec::Aac(b) => Music::aac(b, s.mtu),
            };
            let Some(music) = music else { continue };
            puts(if matches!(music, Music::Aac(..)) { "[ok] bluetooth: musica in AAC\n" } else { "[ok] bluetooth: musica in SBC\n" });
            wire(|w| w.iter_mut().for_each(|w| w.from.push((air.pipe.clone(), None))));
            crate::snd::add(Box::new(Blue::new(name, music, path, air.clone(), Box::new(now_us), kick)));
            self.voices.push(Voice { who, sound: s, air, vol: None, level: 0, before: 0, talk: None });
        }
        let level = crate::snd::level();
        for v in &mut self.voices {
            let (live, late) = h.play(&v.who, v.air.want.load(Acquire));
            v.air.live.store(live, Release);
            let (mic, talk) = h.talk(&v.who, v.air.ear.load(Acquire));
            // Un microfono c'è se la voce ha dove passare.
            v.air.mic.store(mic && !self.alts.is_empty(), Release);
            if v.talk != talk {
                v.talk = talk;
                v.air.voice.store(0, Release);
                let ok = wire(|w| w.as_mut().is_some_and(|w| w.talk(&self.alts, talk.map(|t| (t, v.air.clone())))));
                if let Some(t) = talk {
                    v.air.voice.store(if ok { 1 + t.wide as u8 } else { 0 }, Release);
                    puts(if !ok { "[bt] il controller non porta la voce\n" } else if t.wide { "[ok] bluetooth: microfono a 16 kHz\n" } else { "[ok] bluetooth: microfono a 8 kHz\n" });
                }
            }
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
        wire(|w| {
            w.iter_mut().for_each(|w| {
                w.from.retain(|f| !Arc::ptr_eq(&f.0, &self.air.pipe));
                if self.talk.is_some() {
                    w.talk(&[], None);
                }
            })
        });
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
    /// Come `lift`, per i controller di gioco.
    up: Vec<haiku_gamepad::nav::Nav>,
    /// Tasti delle cuffie che la scrivania non ha ancora preso.
    keys: VecDeque<Tasto>,
}

static mut DEV: Option<BtUsb> = None;
static mut HOME: Home = Home { bonds: Vec::new(), off: false, dirty: false, lift: false, up: Vec::new(), keys: VecDeque::new() };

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

/// I controller di gioco collegati, col loro numero.
pub fn pads(mut f: impl FnMut(u32, &mut haiku_gamepad::Dev)) {
    let Some(b) = dev() else { return };
    let Some(h) = &mut b.host else { return };
    h.pads(|who, g| {
        if let Some(x) = b.games.iter().find(|x| x.who == who) {
            f(x.id, g);
        }
    });
}

pub fn players() -> u8 {
    dev().as_ref().map_or(0, |b| b.games.len() as u8)
}

/// Avvia il controller Bluetooth trovato da `usbhid.rs`. Ne serve uno: gli altri si spengono.
pub fn start(host: usize, d: Dev, cfg: &[u8], id: (u16, u16)) {
    if dev().is_some() {
        crate::usbhid::hc(host, |hc| hc.disable(d));
        return puts("[bt] un altro controller è già acceso\n");
    }
    match BtUsb::open(host, d, cfg, id) {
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
    home().up.drain(..).for_each(crate::usbhid::feed_nav);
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
    if let Some(mut b) = dev().take_if(|b| b.id == id) {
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
    let h = host()?;
    let near = |n: &Near| Dispositivo { id: n.addr, nome: n.name.clone(), cosa: what(n.what), collegato: false, batteria: None, da_rifare: false };
    // Chi non sappiamo usare si mostra solo se ha un nome, e dopo gli altri. Molte cuffie si annunciano anche in LE.
    let (ours, rest): (Vec<_>, Vec<_>) = h.near.iter().partition(|n| n.what != What::Other);
    Some(Stato {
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
/// tastiera col numero, un mouse del modo vecchio e delle cuffie, ci suona una nota mentre il ciclo principale è
/// fermo, spegne e riaccende. Se ci sono già abbinati (secondo avvio) aspetta che tornino.
pub fn test() {
    use haiku_desk::bluetooth as b;
    use crate::snd::{with, RATE, SYSTEM};
    use haudio::{engine::{Source, To}, fmt::Fmt, hal::Config};
    type Stream = Option<(u32, Arc<Pipe>)>;
    /// Passo, da quando, ultimo numero detto; e dove si torna dopo il microfono.
    static mut AT: (usize, u64, u32, usize) = (0, 0, u32::MAX, 0);
    static mut SOUND: [Stream; 2] = [None, None];
    // SAFETY: solo dal ciclo della scrivania.
    let (at, [note, mic]) = unsafe { (&mut *core::ptr::addr_of_mut!(AT), &mut *core::ptr::addr_of_mut!(SOUND)) };
    let open = |to, ch, p: Arc<Pipe>| with(|e| e.attach(SYSTEM, to, Config::new(RATE, ch, Fmt::S16), Source::Pipe(p.clone())).ok()).flatten().map(|id| (id, p));
    // Una nota a 1 kHz, tutta nel tubo.
    let play = |ms: i32| {
        let p = Pipe::new(ms as usize * 48 * 2);
        (0..ms * 48).for_each(|i| _ = p.write(&(((i % 48 - 24).abs() - 12) as i16 * 2000).to_le_bytes()));
        open(To::Out, 1, p)
    };
    let stop = |s: &mut Stream| s.take().map(|(id, p)| (with(|e| e.detach(id)), p).1);
    let freeze = |ms: u64| {
        let end = now_us() + ms * 1000;
        while now_us() < end {
            core::hint::spin_loop();
        }
    };
    let Some(s) = b::stato() else { return };
    const NAMES: [&str; 4] = ["Tastiera finta", "Mouse finto", "Tastiera classica", "Cuffie"];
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
                NAMES.get(s.abbinati.len()).map_or(5, |n| pair(n).map_or(99, |_| 2))
            }
            Some((n, Passo::Fallito(e))) => {
                puts(&format!("[ERRORE] bt {n}: {e}\n"));
                99
            }
            _ => at.0,
        },
        // Per ultime si sanno le batterie: quella delle cuffie viene dal microfono, che si collega dopo la musica.
        5 if all && s.abbinati.iter().all(|d| d.batteria.is_some() || d.nome == NAMES[2]) => {
            let v: Vec<String> = s.abbinati.iter().map(|d| format!("{} {} {:?}", d.nome, d.cosa.nome(), d.batteria)).collect();
            puts(&format!("[bt] prova collegati: {}\n", v.join(", ")));
            *note = play(1300);
            8
        }
        // La nota si sente: più di quanto sta pronto prima che si sveglino. Per un secondo nessuno passa di qui.
        8 if note.as_ref().is_some_and(|(id, _)| with(|e| e.taken(*id)).is_some_and(|n| n > RATE as u64 * 3 / 10)) => {
            let d = note.as_ref().and_then(|(id, _)| with(|e| e.status(*id))?).map_or(0, |s| s.delay_us / 1000);
            freeze(1000);
            puts(&format!("[bt] prova nota: ciclo fermo per un secondo, ritardo {d} ms\n"));
            press(Tasto::Volume(300));
            9
        }
        9 if note.as_ref().is_none_or(|(_, p)| p.is_empty()) && now_us() - at.1 > 1_000_000 => {
            stop(note);
            at.3 = 10;
            12
        }
        // Il microfono, mentre il computer suona: tre secondi, con la scrivania ferma in mezzo. Poi torna la musica.
        12 => {
            *mic = open(To::In, 1, Pipe::new(1 << 19));
            // Insieme riempiono la quota del sistema.
            *note = play(5400);
            13
        }
        13 if mic.as_ref().is_none_or(|m| m.1.len() > 96_000) => {
            freeze(500);
            14
        }
        14 if mic.as_ref().is_none_or(|m| m.1.len() > 288_000) => {
            let mut b = alloc::vec![0; 288_000];
            stop(mic).map(|p| p.read(&mut b));
            let pcm: Vec<i32> = b.chunks_exact(2).map(|x| i16::from_le_bytes([x[0], x[1]]) as i32).collect();
            let from = pcm.iter().position(|v| v.abs() > 3000).unwrap_or(pcm.len());
            // Dieci giri a 800 Hz: ogni campione somiglia a quello di allora.
            let bad = (from + 800..pcm.len()).filter(|&i| (pcm[i] - pcm[i - 600]).abs() > 600).count();
            puts(&format!("[bt] prova microfono: voce dopo {} ms, più forte {}, campioni storti {bad}\n", from / 48, pcm.iter().max().unwrap_or(&0)));
            15
        }
        15 if note.as_ref().is_none_or(|(_, p)| p.is_empty()) && now_us() - at.1 > 1_000_000 => {
            stop(note);
            at.3
        }
        16 if with(|e| e.ports().any(|p| p.2.input && p.2.plugged)).is_some_and(|x| x) => 12,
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
            at.3 = 99;
            // La scheda delle cuffie arriva fra un attimo.
            16
        }
        n => n,
    };
    if next != at.0 {
        (at.0, at.1) = (next, now_us());
    }
}
