//! Tastiera e trackpad interni dei Mac col chip T2. Non stanno sull'xHCI: li espone la funzione 1
//! del T2 (BCE, 106b:1801) come controller USB virtuale (VHCI) fatto di mailbox e code DMA.
//! Sottoinsieme minimo in polling dal core 0: avvio del BCE, VHCI, porte, endpoint 0 e un endpoint
//! interrupt IN per interfaccia HID; i rapporti vanno a `usbhid::feed`, quelli del trackpad dopo i gesti (`haiku_touch::apple`). Niente MSI e niente
//! interrupt: le code si registrano col vettore 4 come nel driver originale, ma nessuno lo ascolta
//! (se il firmware non va avanti senza MSI attivo, il log si ferma al passo che aspetta: **da verificare**).
//! Il suono (funzione 3, 106b:1803) usa altre due code dello stesso BCE: qui c'è solo il trasporto, il
//! driver è `haudio::t2`.
//! Protocollo dal driver FreeBSD apple_bce (BSD-2-Clause, Abdelkader Boudih, 2026); codice nostro.
//! Hardware: **da verificare** (nessuna emulazione del T2).
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use haiku_touch::apple::{Switch, Trackpad, BUF_T2, VENDOR};
use haudio::bce::{qe, Bell, Cq, Mail, Sq};
use haudio::hal::{Card, Mem};

use crate::blkdev::{window, Dma, Mmio};
use crate::console::puts;
use crate::{pci, timer, usbhid};

// BAR4: mailbox e orologio del firmware. BAR2: doorbell delle code (uno ogni 4 byte per qid).
const MBOX_OUT: usize = 0x820;
const MBOX_REPLY: usize = 0x810;
const MBOX_CTR: usize = 0x108;
const TIMESTAMP: usize = 0xC000;
const DOORBELL: usize = 0x44000;

/// Nel buffer dell'endpoint 0, dove stanno i dati da mandare (all'inizio c'è la richiesta).
const OUT_AT: u64 = 64;

const SHORT: u64 = 2_000_000;
const LONG: u64 = 30_000_000;
/// Indici delle code messaggi (ordine di registrazione).
const COMMANDS: usize = 0;
const SYSTEM: usize = 1;
const ASYNC: usize = 4;
const MSG_NAMES: [&str; 5] =
    ["VHC1HostCommands", "VHC1HostSystemEvents", "VHC1HostIsochronousEvents", "VHC1HostInterruptEvents", "VHC1HostAsynchronousEvents"];
const EV_NAMES: [&str; 5] = [
    "VHC1FirmwareCommands",
    "VHC1FirmwareSystemEvents",
    "VHC1FirmwareIsochronousEvents",
    "VHC1FirmwareInterruptEvents",
    "VHC1FirmwareAsynchronousEvents",
];

/// Errore già pronto per il log: passo e stato.
type R<T> = Result<T, String>;

fn rd64(a: u64) -> u64 {
    unsafe { core::ptr::read_volatile(a as *const u64) }
}
fn wr64(a: u64, v: u64) {
    unsafe { core::ptr::write_volatile(a as *mut u64, v) }
}

/// Memoria DMA permanente: il firmware ci scrive finché resta acceso, quindi non si libera mai.
fn dma(bytes: usize) -> R<u64> {
    let order = bytes.div_ceil(4096).next_power_of_two().trailing_zeros() as usize;
    let d = Dma::new(order).ok_or_else(|| String::from("memoria DMA esaurita"))?;
    let p = d.phys;
    core::mem::forget(d);
    Ok(p)
}

/// Messaggio VHCI (16 byte). Le risposte hanno `cmd | 0x8000`, le cancellazioni `| 0x4000`.
#[derive(Clone, Copy)]
struct Msg {
    cmd: u16,
    status: u16,
    p1: u32,
    p2: u64,
}

impl Msg {
    fn new(cmd: u16, p1: u32, p2: u64) -> Msg {
        Msg { cmd, status: 0, p1, p2 }
    }
    fn read(at: u64) -> Msg {
        let a = rd64(at);
        Msg { cmd: a as u16, status: (a >> 16) as u16, p1: (a >> 32) as u32, p2: rd64(at + 8) }
    }
    fn write(self, at: u64) {
        wr64(at, self.cmd as u64 | (self.status as u64) << 16 | (self.p1 as u64) << 32);
        wr64(at + 8, self.p2);
    }
}

/// Trasporto BCE: mailbox, orologio e coda comandi (CQ 0, SQ 1 da 64 byte).
struct Bce {
    b2: Bell,
    b4: Mmio,
    cq: Cq,
    sq: Sq,
    next_qid: u16,
    ts: u64,
}

/// Un messaggio sulla mailbox (tipo nei 6 bit alti) e la sua risposta, entro 1 s.
fn mailbox(b4: Mmio, ty: u64, val: u64) -> R<u64> {
    let m = ty << 58 | val & ((1 << 58) - 1);
    b4.w32(MBOX_OUT, m as u32);
    b4.w32(MBOX_OUT + 4, (m >> 32) as u32);
    b4.w32(MBOX_OUT + 8, 0);
    b4.w32(MBOX_OUT + 12, 0);
    let end = timer::now_us() + 1_000_000;
    loop {
        let n = b4.r32(MBOX_CTR) >> 20 & 0xF;
        if n > 0 {
            let mut r = 0;
            for _ in 0..n {
                r = b4.r32(MBOX_REPLY) as u64 | (b4.r32(MBOX_REPLY + 4) as u64) << 32;
                b4.r32(MBOX_REPLY + 8);
                b4.r32(MBOX_REPLY + 12);
            }
            return Ok(r);
        }
        if timer::now_us() > end {
            return Err(format!("mailbox tipo {:#x}: nessuna risposta", ty));
        }
    }
}

/// Registra una coda della coda comandi via mailbox: la descrizione (24 byte) sta in memoria DMA.
fn mailbox_queue(b4: Mmio, ty: u64, qid: u16, n: u16, link: u16, addr: u64, len: u64) -> R<()> {
    let cfg = dma(24)?;
    wr64(cfg, qid as u64 | (n as u64) << 16 | (link as u64) << 32);
    wr64(cfg + 8, addr);
    wr64(cfg + 16, len);
    let r = mailbox(b4, ty, cfg)?;
    if r >> 58 != 0x0B {
        return Err(format!("registrazione coda comandi {}: risposta {:#x}", qid, r));
    }
    Ok(())
}

impl Bce {
    /// Orologio, handshake col firmware (protocollo 0x20001) e coda comandi.
    fn start(b2: Bell, b4: Mmio) -> R<Bce> {
        b4.r32(TIMESTAMP);
        b4.w32(TIMESTAMP + 8, 0xFFFF_FFFC);
        b4.w32(TIMESTAMP, 0xFFFF_FFFF);
        let r = mailbox(b4, 0x0C, 0x20001)?;
        if r >> 58 != 0x0C || r & ((1 << 58) - 1) != 0x20001 {
            return Err(format!("handshake firmware: risposta {:#x}", r));
        }
        let (cq, sq) = (Cq::new(0, dma(32 * Cq::EL)?, 32), Sq::new(1, dma(32 * 64)?, 32, 64));
        mailbox_queue(b4, 0x08, 0, 32, 0, cq.base, 32 * 24)?;
        mailbox_queue(b4, 0x07, 1, 32, 0, sq.base, 32 * 64)?;
        Ok(Bce { b2, b4, cq, sq, next_qid: 2, ts: timer::now_us() + 150_000 })
    }

    /// Il firmware vuole l'ora di avvio (ns) ogni 150 ms.
    fn keepalive(&mut self) {
        let now = timer::now_us();
        if now >= self.ts {
            self.ts = now + 150_000;
            let ns = now * 1000;
            self.b4.r32(TIMESTAMP + 8);
            self.b4.w32(TIMESTAMP + 8, ns as u32);
            self.b4.w32(TIMESTAMP, (ns >> 32) as u32);
        }
    }

    fn qid(&mut self) -> u16 {
        self.next_qid += 1;
        self.next_qid - 1
    }

    /// Un comando sulla coda comandi; aspetta il completamento (5 s), stato 0 = riuscito.
    fn cmd(&mut self, c: &[u8; 64], what: &str) -> R<()> {
        self.sq.push(self.b2, c);
        let end = timer::now_us() + 5_000_000;
        loop {
            self.keepalive();
            while let Some(e) = self.cq.next(self.b2) {
                if e.qid == 1 {
                    return if e.status == 0 { Ok(()) } else { Err(format!("{}: stato {}", what, e.status)) };
                }
            }
            if timer::now_us() > end {
                return Err(format!("{}: nessuna risposta", what));
            }
        }
    }

    /// REGISTER_QUEUE: `link` = vettore (CQ) o CQ collegata (SQ); `out` = verso il dispositivo.
    fn register(&mut self, qid: u16, n: u16, link: u16, addr: u64, len: u64, name: Option<&str>, out: bool) -> R<()> {
        let mut c = [0u8; 64];
        c[0] = 0x20;
        c[2] = (name.is_some() as u8) << 1 | out as u8;
        c[4..6].copy_from_slice(&qid.to_le_bytes());
        c[8..10].copy_from_slice(&n.to_le_bytes());
        c[10..12].copy_from_slice(&link.to_le_bytes());
        let nm = name.unwrap_or("").as_bytes();
        let k = nm.len().min(32);
        c[14] = k as u8;
        c[16..16 + k].copy_from_slice(&nm[..k]);
        c[48..56].copy_from_slice(&addr.to_le_bytes());
        c[56..64].copy_from_slice(&len.to_le_bytes());
        self.cmd(&c, &format!("registrazione coda {} {}", qid, name.unwrap_or("CQ")))
    }

    fn new_cq(&mut self, n: u16) -> R<Cq> {
        let cq = Cq::new(self.qid(), dma(n as usize * Cq::EL)?, n);
        self.register(cq.qid, n, 4, cq.base, n as u64 * 24, None, false)?;
        Ok(cq)
    }

    fn new_sq(&mut self, n: u16, cq: u16, name: &str, out: bool) -> R<Sq> {
        let sq = Sq::new(self.qid(), dma(n as usize * 32)?, n, 32);
        self.register(sq.qid, n, cq, sq.base, n as u64 * 32, Some(name), out)?;
        Ok(sq)
    }

    fn flush(&mut self, qid: u16) -> R<()> {
        let mut c = [0u8; 64];
        c[0] = 0x40;
        c[4..6].copy_from_slice(&qid.to_le_bytes());
        self.cmd(&c, "FLUSH_QUEUE")
    }
}

/// Coda messaggi verso il firmware: CQ, SQ e un messaggio da 16 byte per posto.
struct MsgQ {
    cq: Cq,
    sq: Sq,
    data: u64,
}

fn send(b2: Bell, q: &mut MsgQ, m: Msg) {
    let at = q.data + q.sq.tail as u64 * 16;
    m.write(at);
    q.sq.push(b2, &qe(16, at));
}

/// Coda eventi dal firmware: SQ di buffer vuoti da 16 byte che il firmware riempie.
struct EvQ {
    sq: Sq,
    data: u64,
}

impl EvQ {
    fn post(&mut self, b2: Bell) {
        let at = self.data + self.sq.tail as u64 * 16;
        self.sq.push(b2, &qe(16, at));
    }
}

/// Endpoint: CQ propria, SQ IN (e OUT per l'endpoint 0), un buffer da 4 KB.
struct Ep {
    addr: u8,
    mps: u16,
    mouse: bool,
    cq: Cq,
    inq: Sq,
    out: Option<Sq>,
    buf: u64,
    in_done: Option<(u16, usize)>,
    out_done: Option<u16>,
    armed: bool,
    paused: bool,
    /// Trackpad coi dati grezzi delle dita, e la sua interfaccia.
    pad: Option<Box<Trackpad>>,
    intf: u8,
}

impl Ep {
    /// Byte chiesti a ogni rapporto: quelli delle dita sono più lunghi di un pacchetto.
    fn len(&self) -> usize {
        if self.pad.is_some() { BUF_T2 } else { self.mps as usize }
    }
}

struct Dev {
    id: u8,
    ep0: Ep,
    eps: Vec<Ep>,
    /// Il firmware ha chiesto il pacchetto di setup (TRANSFER_REQUEST su ep0).
    setup_req: bool,
    /// Trasferimento di controllo in corso: le richieste del firmware sono per la fase dati.
    busy: bool,
    /// Byte che il firmware chiede nella fase dati verso il dispositivo.
    data_req: Option<usize>,
    status: Option<u16>,
}

struct T2 {
    bce: Bce,
    msg: Vec<MsgQ>,
    ev_cq: Cq,
    ev: Vec<EvQ>,
    devs: Vec<Dev>,
    reply: Option<Msg>,
}

static mut T2_STATE: Option<T2> = None;

impl T2 {
    /// Code del VHCI con i nomi che il firmware si aspetta, nell'ordine del driver originale.
    fn start(mut bce: Bce) -> R<T2> {
        let mut msg = Vec::new();
        for name in MSG_NAMES {
            let cq = bce.new_cq(32)?;
            let sq = bce.new_sq(32, cq.qid, name, true)?;
            msg.push(MsgQ { cq, sq, data: dma(32 * 16)? });
        }
        let ev_cq = bce.new_cq(256)?;
        let mut ev = Vec::new();
        for name in EV_NAMES {
            let sq = bce.new_sq(256, ev_cq.qid, name, false)?;
            let mut e = EvQ { sq, data: dma(256 * 16)? };
            for _ in 0..32 {
                e.post(bce.b2);
            }
            ev.push(e);
        }
        Ok(T2 { bce, msg, ev_cq, ev, devs: Vec::new(), reply: None })
    }

    /// Accende il controller e le porte: quelle con un dispositivo.
    fn connected(&mut self) -> R<Vec<u32>> {
        let mask = self.exec("CONTROLLER_ENABLE", 0x01, 0x7101, 0, LONG)?.p2 as u16;
        self.exec("CONTROLLER_START", 0x03, 0, 0, LONG)?;
        let ports = (0..16u32).filter(|p| mask >> p & 1 != 0);
        for p in ports.clone() {
            if let Err(e) = self.exec("PORT_POWER_ON", 0x10, p, 0, SHORT) {
                log(&format!("[bce] porta {}: {}", p, e));
            }
        }
        // Un attimo perché i dispositivi interni risultino collegati (**da verificare** il tempo).
        let _ = self.wait("", 300_000, |_| None::<()>);
        let conn: Vec<u32> = ports.filter(|&p| self.exec("PORT_STATUS", 0x16, p, 0, SHORT).is_ok_and(|r| r.p2 & 4 != 0)).collect();
        log(&format!("[bce] VHCI: porte {:#x}, collegate {:?}", mask, conn));
        Ok(conn)
    }

    /// Legge tutti i completamenti: libera le code messaggi, raccoglie eventi e trasferimenti.
    fn pump(&mut self) {
        self.bce.keepalive();
        let b2 = self.bce.b2;
        for q in &mut self.msg {
            while q.cq.next(b2).is_some() {}
        }
        let mut evs = Vec::new();
        while let Some(c) = self.ev_cq.next(b2) {
            let Some(k) = self.ev.iter().position(|e| e.sq.qid == c.qid) else { continue };
            let e = &mut self.ev[k];
            let m = Msg::read(e.data + c.index as u64 * 16);
            e.post(b2);
            if c.status != 2 {
                evs.push((k == 0, m)); // 2 = annullato
            }
        }
        for d in &mut self.devs {
            for ep in core::iter::once(&mut d.ep0).chain(d.eps.iter_mut()) {
                while let Some(c) = ep.cq.next(b2) {
                    if c.qid == ep.inq.qid {
                        ep.in_done = Some((c.status, c.size as usize));
                    } else {
                        ep.out_done = Some(c.status);
                    }
                }
            }
        }
        for (cmds, m) in evs {
            self.event(cmds, m);
        }
    }

    fn ep(&mut self, dev: u8, a: u8) -> Option<&mut Ep> {
        let d = self.devs.iter_mut().find(|d| d.id == dev)?;
        if a & 0xF == 0 {
            Some(&mut d.ep0)
        } else {
            d.eps.iter_mut().find(|e| e.addr == a & 0x8F)
        }
    }

    fn event(&mut self, cmds: bool, m: Msg) {
        if m.cmd & 0x8000 != 0 {
            self.reply = Some(m);
            return;
        }
        let (dev, ep) = (m.p1 as u8, (m.p1 >> 8) as u8);
        // Gli eventi sulla coda comandi del firmware vogliono sempre una risposta su SystemEvents.
        if cmds {
            let st = if m.cmd & 0x4000 != 0 {
                4
            } else if matches!(m.cmd, 0x42 | 0x43) {
                self.fw_event(m)
            } else {
                5
            };
            let r = Msg { cmd: m.cmd | 0x8000, status: st, p1: m.p1, p2: 0 };
            send(self.bce.b2, &mut self.msg[SYSTEM], r);
            return;
        }
        if matches!(m.cmd, 0x42 | 0x43) {
            self.fw_event(m);
            return;
        }
        let Some(d) = self.devs.iter_mut().find(|d| d.id == dev) else { return };
        match m.cmd & !0x4000 {
            0x1000 if ep & 0xF == 0 && !d.busy => d.setup_req = true,
            0x1000 if ep & 0x8F == 0 => d.data_req = Some(m.p2 as usize),
            0x1005 => {
                d.status = Some(m.status);
                d.busy = false;
            }
            _ => {}
        }
    }

    /// ENDPOINT_REQ_STATE (0x43: 0 attivo, 1 in pausa) e ENDPOINT_SET_STATE (0x42: 2 stallo).
    fn fw_event(&mut self, m: Msg) -> u16 {
        let Some(ep) = self.ep(m.p1 as u8, (m.p1 >> 8) as u8) else { return 5 };
        match (m.cmd, m.p2) {
            (0x43, 0) => ep.paused = false,
            (0x43, 1) => {
                // In pausa il firmware scarta i buffer: si svuotano le code e si riarma dopo.
                ep.paused = true;
                ep.armed = false;
                let qs = [Some(ep.inq.qid), ep.out.as_ref().map(|q| q.qid)];
                for q in qs.into_iter().flatten() {
                    let _ = self.bce.flush(q);
                }
            }
            (0x42, 2) => {} // lo stallo arriva anche con CTRL_TRANSFER_STATUS
            _ => return 5,
        }
        1
    }

    fn wait<T>(&mut self, what: &str, us: u64, mut f: impl FnMut(&mut T2) -> Option<T>) -> R<T> {
        let end = timer::now_us() + us;
        loop {
            self.pump();
            if let Some(v) = f(self) {
                return Ok(v);
            }
            if timer::now_us() > end {
                return Err(format!("{}: nessuna risposta", what));
            }
        }
    }

    /// Comando VHCI sincrono: risposta con stato 1 = riuscito.
    fn exec(&mut self, what: &str, cmd: u16, p1: u32, p2: u64, us: u64) -> R<Msg> {
        self.reply = None;
        send(self.bce.b2, &mut self.msg[COMMANDS], Msg::new(cmd, p1, p2));
        let r = self.wait(what, us, |t| t.reply.take().filter(|r| r.cmd & 0x3FFF == cmd))?;
        if r.status != 1 {
            return Err(format!("{}: stato {}", what, r.status));
        }
        Ok(r)
    }

    /// Code dell'endpoint `a` del dispositivo `dev`, coi nomi "VHC1-<dev>-<ep>".
    fn ep_queues(&mut self, dev: u8, a: u8, mps: u16, mouse: bool) -> R<Ep> {
        let cq = self.bce.new_cq(32)?;
        let out = match a & 0xF {
            0 => Some(self.bce.new_sq(32, cq.qid, &format!("VHC1-{}-{:02x}", dev, a & 0xF), true)?),
            _ => None,
        };
        let inq = self.bce.new_sq(32, cq.qid, &format!("VHC1-{}-{:02x}", dev, a | 0x80), false)?;
        let buf = dma(4096)?;
        Ok(Ep { addr: a, mps, mouse, cq, inq, out, buf, in_done: None, out_done: None, armed: false, paused: false, pad: None, intf: 0 })
    }

    /// Trasferimento di controllo su ep0. I dati stanno nel buffer: quelli ricevuti, e torna quanti; o quelli
    /// da mandare, da `OUT_AT` in poi.
    fn control(&mut self, d: usize, s: [u8; 8]) -> R<usize> {
        let len = u16::from_le_bytes([s[6], s[7]]) as usize;
        let what = format!("richiesta {:02x}/{:02x}", s[0], s[1]);
        self.wait(&what, SHORT, |t| t.devs[d].setup_req.then_some(()))?;
        let b2 = self.bce.b2;
        let dv = &mut self.devs[d];
        (dv.setup_req, dv.busy, dv.status, dv.data_req) = (false, true, None, None);
        (dv.ep0.in_done, dv.ep0.out_done) = (None, None);
        let buf = dv.ep0.buf;
        wr64(buf, u64::from_le_bytes(s));
        if let Some(q) = dv.ep0.out.as_mut() {
            q.push(b2, &qe(8, buf));
        }
        let st = self.wait(&what, SHORT, |t| t.devs[d].ep0.out_done)?;
        if st != 0 {
            return Err(format!("{}: setup, stato {}", what, st));
        }
        if len > 0 && s[0] & 0x80 == 0 {
            // Verso il dispositivo si manda quando il firmware lo chiede, e quanto ne chiede.
            let n = self.wait(&what, SHORT, |t| t.devs[d].data_req.take())?.min(len);
            let ep = &mut self.devs[d].ep0;
            ep.out_done = None;
            if let Some(q) = ep.out.as_mut() {
                q.push(b2, &qe(n as u64, buf + OUT_AT));
            }
        } else if len > 0 {
            let dv = &mut self.devs[d];
            dv.ep0.inq.push(b2, &qe(len as u64, buf));
            send(b2, &mut self.msg[ASYNC], Msg::new(0x1000, dv.id as u32, len as u64));
        }
        let st = self.wait(&what, SHORT, |t| {
            let dv = &t.devs[d];
            dv.status.filter(|&st| st != 1 || len == 0 || s[0] & 0x80 == 0 || dv.ep0.in_done.is_some())
        })?;
        if st != 1 {
            return Err(format!("{}: stato {}", what, st));
        }
        Ok(self.devs[d].ep0.in_done.map_or(0, |x| x.1.min(len)))
    }

    /// Chiede al trackpad i dati grezzi delle dita.
    fn raw_mode(&mut self, d: usize, intf: u8) -> R<()> {
        let [a, b] = usbhid::NEW_MODE;
        wr64(self.devs[d].ep0.buf + OUT_AT, u16::from_le_bytes([a, b]) as u64);
        self.control(d, [0x21, 9, 2, 3, intf, 0, 2, 0]).map(|_| ())
    }

    /// Reset della porta, dispositivo, ep0, configurazione e interfacce HID boot.
    /// Torna (id del firmware, tastiere, mouse).
    fn attach(&mut self, port: u32) -> R<(u8, usize, usize)> {
        self.exec("PORT_RESET", 0x14, port, 1000, LONG)?;
        let id = self.exec("DEVICE_CREATE", 0x30, port, 0, SHORT)?.p2;
        if id >= 32 {
            return Err(format!("DEVICE_CREATE: id {} fuori campo", id));
        }
        let id = id as u8;
        // Il dispositivo va in lista prima di ENDPOINT_CREATE: i suoi eventi arrivano durante l'attesa.
        let ep0 = self.ep_queues(id, 0, 64, false)?;
        self.devs.push(Dev { id, ep0, eps: Vec::new(), setup_req: false, busy: false, data_req: None, status: None });
        let d = self.devs.len() - 1;
        self.exec("ENDPOINT_CREATE ep0", 0x40, id as u32, 0, SHORT)?;
        let buf = self.devs[d].ep0.buf;
        // Di che trackpad si tratta: se non lo si sa leggere, o non risponde, resta un mouse.
        let n = self.control(d, [0x80, 6, 0, 1, 0, 0, 18, 0])?;
        let (vendor, product) = if n >= 12 { (rd64(buf + 8) as u16, (rd64(buf + 8) >> 16) as u16) } else { (0, 0) };
        let n = self.control(d, [0x80, 6, 0, 2, 0, 0, 9, 0])?;
        let total = if n >= 4 { rd64(buf) as u32 >> 16 & 0xFFFF } else { 0 };
        if n < 9 || total < 9 {
            return Err(format!("descrittore di configurazione: {} byte", n));
        }
        let total = total.min(4096) as u16;
        let n = self.control(d, [0x80, 6, 0, 2, 0, 0, total as u8, (total >> 8) as u8])?;
        // SAFETY: buffer DMA dell'endpoint 0, 4 KB.
        let c = unsafe { core::slice::from_raw_parts(buf as *const u8, n) }.to_vec();
        let ifs = usbhid::boot_ifs(&c);
        if ifs.is_empty() {
            return Ok((id, 0, 0));
        }
        self.control(d, [0, 9, c[5], 0, 0, 0, 0, 0])?;
        let (mut kbd, mut mouse) = (0, 0);
        for (intf, is_mouse, a, mps, int) in ifs {
            let mut pad = Trackpad::new(product).filter(|p| is_mouse && vendor == VENDOR && p.switch == Switch::New);
            if pad.is_some() {
                match self.raw_mode(d, intf) {
                    Ok(()) => log(&format!("[bce] trackpad {:04x}: dati delle dita, gesti", product)),
                    Err(e) => {
                        log(&format!("[bce] trackpad {:04x}: niente dati delle dita, {}", product, e));
                        pad = None;
                    }
                }
            }
            if pad.is_none() {
                // Protocollo boot e rapporti solo quando cambiano: errori ignorati, come su xHCI.
                let _ = self.control(d, [0x21, 0x0B, 0, 0, intf, 0, 0, 0]);
                let _ = self.control(d, [0x21, 0x0A, 0, 0, intf, 0, 0, 0]);
            }
            let mut ep = self.ep_queues(id, a, mps as u16, is_mouse)?;
            (ep.pad, ep.intf) = (pad.map(Box::new), intf);
            self.devs[d].eps.push(ep);
            // Tipo interrupt (3), intervallo - 1, pacchetto massimo e burst (un pacchetto).
            let p2 = 3 | (int.saturating_sub(1) as u64) << 8 | (mps as u64) << 16 | (mps as u64) << 32;
            if let Err(e) = self.exec("ENDPOINT_CREATE", 0x40, id as u32 | ((a & 0x8F) as u32) << 8, p2, SHORT) {
                self.devs[d].eps.pop();
                return Err(e);
            }
            if is_mouse {
                mouse += 1;
            } else {
                kbd += 1;
            }
        }
        Ok((id, kbd, mouse))
    }
}

fn log(s: &str) {
    puts(s);
    puts("\n");
}

/// BAR a 32 o 64 bit all'offset `off` della configurazione PCI.
fn bar(d: pci::Dev, off: u8) -> u64 {
    let lo = pci::read(d.bus, d.dev, d.func, off);
    let hi = if lo & 6 == 4 { pci::read(d.bus, d.dev, d.func, off + 4) } else { 0 };
    (hi as u64) << 32 | (lo & !0xF) as u64
}

/// Cerca il BCE del T2 e avvia tastiera e trackpad interni. Senza T2 (QEMU, PC) esce subito.
pub fn init() {
    let mut found = None;
    pci::scan(|d| {
        if d.vendor == 0x106B && d.func == 1 && pci::read(d.bus, d.dev, 1, 0) >> 16 == 0x1801 {
            found = Some(d);
        }
    });
    let Some(d) = found else { return };
    // Memoria, bus master, INTx spenti; il T2 vuole il bus master anche sulla funzione 0 (NVMe).
    let cmd = pci::read(d.bus, d.dev, 1, 0x04);
    pci::write(d.bus, d.dev, 1, 0x04, cmd & 0xFFFF | 0b110 | 1 << 10);
    let cmd0 = pci::read(d.bus, d.dev, 0, 0x04);
    pci::write(d.bus, d.dev, 0, 0x04, cmd0 & 0xFFFF | 0b110);
    let (b2, b4) = (bar(d, 0x18), bar(d, 0x20));
    let (Some(r2), Some(r4)) = (window(b2, 0x45000), window(b4, 0xD000)) else {
        log(&format!("[bce] BAR2 {:#x} / BAR4 {:#x}: non mappabili", b2, b4));
        return;
    };
    let mut t = match Bce::start(Bell(r2 + DOORBELL), Mmio(r4)).and_then(T2::start) {
        Ok(t) => t,
        Err(e) => return log(&format!("[bce] {}", e)),
    };
    let conn = t.connected().unwrap_or_else(|e| {
        log(&format!("[bce] {}", e));
        Vec::new()
    });
    let (mut kbd, mut mouse) = (0, 0);
    for p in conn {
        match t.attach(p) {
            Ok((id, k, m)) => {
                log(&format!("[bce] porta {}: dispositivo {}, HID boot: {} tastiere, {} mouse", p, id, k, m));
                (kbd, mouse) = (kbd + k, mouse + m);
            }
            Err(e) => log(&format!("[bce] porta {}: {}", p, e)),
        }
    }
    match (kbd, mouse) {
        (0, 0) => log("[bce] nessuna tastiera o trackpad HID boot dietro il T2"),
        (_, 0) => log("[ok] Apple T2: tastiera interna"),
        (0, _) => log("[ok] Apple T2: trackpad interno (senza tastiera)"),
        _ => log("[ok] Apple T2: tastiera e trackpad interni"),
    }
    // SAFETY: solo il core 0, all'avvio; poi lo legge solo `poll` dal core 0.
    unsafe { T2_STATE = Some(t) };
}

/// Raccoglie i rapporti delle tastiere e dei mouse del T2 e riarma gli endpoint. Dal core 0.
pub fn poll() {
    // SAFETY: solo il core 0 legge l'ingresso.
    let Some(t) = (unsafe { (*core::ptr::addr_of_mut!(T2_STATE)).as_mut() }) else { return };
    t.pump();
    let b2 = t.bce.b2;
    let (now, mut lost) = (timer::now_us(), None);
    let mouse = &mut |m: [u8; 4]| usbhid::gesture(m);
    for (k, d) in t.devs.iter_mut().enumerate() {
        for ep in &mut d.eps {
            if let Some((st, n)) = ep.in_done.take() {
                ep.armed = false;
                if st == 0 {
                    // SAFETY: buffer DMA dell'endpoint, 4 KB; il firmware non lo tocca finché non si riarma.
                    let r = unsafe { core::slice::from_raw_parts(ep.buf as *const u8, n.min(ep.len())) };
                    if let Some(p) = &mut ep.pad {
                        p.typing(usbhid::TYPED.load(core::sync::atomic::Ordering::Relaxed));
                        p.feed(r, now, mouse);
                    } else {
                        usbhid::feed(ep.mouse, r);
                    }
                }
            }
            if ep.pad.as_mut().is_some_and(|p| p.tick(now, mouse)) {
                lost = Some((k, ep.intf));
            }
            if !ep.armed && !ep.paused {
                let n = ep.len() as u64;
                ep.inq.push(b2, &qe(n, ep.buf));
                let m = Msg::new(0x1000, (ep.addr as u32) << 8 | d.id as u32, n);
                send(b2, &mut t.msg[ASYNC], m);
                ep.armed = true;
            }
        }
    }
    // Il trackpad è tornato un mouse: si richiedono i dati grezzi. Se non risponde, non ci si riprova.
    if let Some((k, intf)) = lost {
        if let Err(e) = t.raw_mode(k, intf) {
            log(&format!("[bce] trackpad: {}", e));
            t.devs[k].eps.iter_mut().filter_map(|e| e.pad.as_mut()).for_each(|p| p.switch = Switch::None);
        }
    }
}

/// Le scelte delle Impostazioni › Trackpad. Vero se il trackpad manda i dati delle dita.
pub fn scelte(c: haiku_touch::pad::Scelte) -> bool {
    // SAFETY: come in `poll`.
    let Some(t) = (unsafe { (*core::ptr::addr_of_mut!(T2_STATE)).as_mut() }) else { return false };
    t.devs.iter_mut().flat_map(|d| d.eps.iter_mut()).filter_map(|e| e.pad.as_mut()).map(|p| p.scelte(c)).count() > 0
}

/// La posta del suono e i registri della sua funzione. La tocca solo il motore audio, anche dal suo interrupt.
struct Sound(Mail, Mmio);

impl Sound {
    fn new(bce: &mut Bce, regs: Mmio) -> R<Sound> {
        let cq = bce.new_cq(Mail::DONE)?;
        let out = bce.new_sq(Mail::SLOTS, cq.qid, "com.apple.BridgeAudio.IntelToARM", true)?;
        let inn = bce.new_sq(Mail::SLOTS, cq.qid, "com.apple.BridgeAudio.ARMToIntel", false)?;
        Ok(Sound(Mail::new(bce.b2, cq, out, inn, dma(Mail::BYTES)?, dma(Mail::BYTES)?), regs))
    }
}

impl haudio::t2::Link for Sound {
    fn reg(&self, n: usize) -> u32 {
        self.1.r32(TIMESTAMP + n * 4)
    }
    fn send(&mut self, m: &[u8]) -> bool {
        self.0.send(m)
    }
    fn recv(&mut self, m: &mut [u8]) -> Option<usize> {
        self.0.recv(m)
    }
    fn dma(&mut self, bytes: usize) -> Option<Mem> {
        crate::sndhw::dma(bytes)
    }
    /// La stessa ora di `keepalive`.
    fn now(&self) -> u64 {
        timer::now_us() * 1000
    }
}

/// Il suono del T2, trovato da `snd::init` (106b:1803). Il BCE dev'essere già acceso.
pub fn sound(d: pci::Dev) -> Option<Box<dyn Card>> {
    // SAFETY: core 0, all'avvio.
    let t = unsafe { (*core::ptr::addr_of_mut!(T2_STATE)).as_mut() }?;
    let ((bus, len), (regs, _)) = (pci::bar(d, 0), pci::bar(d, 4));
    let shared = Mem { at: window(bus, len)?, bus, len: len as usize };
    let regs = Mmio(window(regs, 0xD000)?);
    let card = Sound::new(&mut t.bce, regs).and_then(|s| haudio::t2::T2::new(Box::new(s), shared).map_err(String::from));
    card.map_err(|e| log(&format!("[audio] Apple T2: {}", e))).ok().map(|c| Box::new(c) as _)
}
