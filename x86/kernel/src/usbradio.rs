//! Ciò che Wi-Fi (`ar9271.rs`) e Bluetooth (`btusb.rs`) USB hanno in comune: un dispositivo sui controller di
//! `usbhid.rs`, che lo trova e lo stacca anche a macchina accesa. I trasferimenti hanno un anello di eventi
//! loro, come l'audio e la rete, e non toccano quelli di tastiere e mouse; le richieste di controllo passano
//! dal controller.
use alloc::{collections::VecDeque, vec::Vec};
use core::sync::atomic::{fence, AtomicBool, Ordering};
use core::task::Poll;

use crate::blkdev::Dma;
use crate::timer::now_us;
use crate::xhci::{Dev, Events, Hc, Ring, EVT_TRANSFER, IOC, ISP, SIA, TRB_ISOCH, TRB_NORMAL};

/// Al più tanti trasferimenti finiti tenuti da parte: i più vecchi sono di chi non li aspetta più.
const DONE: usize = 64;
/// E tanti esiti isocroni: più di quanti ne stanno in volo.
const SLICES: usize = 128;

/// Chi aspetta non ha fretta: chi lo fa avanzare può pensare ad altro fino al prossimo giro.
pub static CALM: AtomicBool = AtomicBool::new(false);

/// Aspetta che `f` dia un valore, guardando a ogni giro.
pub async fn until<T>(calm: bool, mut f: impl FnMut() -> Option<T>) -> T {
    core::future::poll_fn(|_| match f() {
        Some(v) => Poll::Ready(v),
        None => {
            CALM.store(calm, Ordering::Relaxed);
            Poll::Pending
        }
    })
    .await
}

/// Una pausa di `us` microsecondi.
pub async fn pause(us: u64) {
    let end = now_us() + us;
    until(us > 500, || (now_us() >= end).then_some(())).await
}

pub struct Radio {
    host: usize,
    d: Dev,
    door: usize,
    ir: u32,
    events: Events,
    _ev: Dma,
    /// Trasferimenti finiti e non ancora chiesti: TRB e byte mancanti.
    done: Vec<(u64, usize)>,
    /// Gli endpoint isocroni (un bit per DCI) e i loro esiti, in ordine: DCI, TRB, byte mancanti (`None`: perso). Lì
    /// un errore è un pezzo in meno, non un dispositivo fermo.
    iso: u32,
    slices: VecDeque<(u32, u64, Option<usize>)>,
    /// Un trasferimento è fallito o non è tornato: staccata o bloccata. Da qui ogni richiesta fallisce
    /// subito, senza far aspettare la scrivania.
    dead: bool,
}

/// DCI xHCI di un endpoint (2 × numero + direzione IN).
pub fn dci(addr: u8) -> u32 {
    2 * (addr & 0xF) as u32 + (addr >> 7) as u32
}

impl Radio {
    /// Memoria DMA del suo controller.
    pub fn alloc(&self, order: usize) -> Option<Dma> {
        crate::usbhid::pool(self.host)?.alloc(order)
    }

    /// Configura il dispositivo `d` del controller `host`. Se non va lo spegne.
    pub fn open(host: usize, mut d: Dev, config: u8, eps: &[(u8, u32, u32, u32, u64)]) -> Result<Radio, &'static str> {
        crate::usbhid::hc(host, |hc| {
            let r = (|| {
                let ev = hc.pool.alloc(0).ok_or("memoria")?;
                if !hc.configure(&mut d, config, eps) {
                    return Err("configurazione USB rifiutata");
                }
                let (ir, events) = hc.lane(&ev).ok_or("il controller non ha altri anelli di eventi")?;
                Ok((ev, ir, events))
            })();
            match r {
                Ok((ev, ir, events)) => Ok(Radio { host, door: hc.doorbell(d.slot), d, ir, events, _ev: ev, done: Vec::with_capacity(DONE), iso: 0, slices: VecDeque::with_capacity(SLICES), dead: false }),
                Err(e) => {
                    hc.disable(d);
                    Err(e)
                }
            }
        })
        .unwrap_or(Err("controller assente"))
    }

    /// Il controller smette di usare la memoria del dispositivo: va fatto prima di liberarla.
    pub fn close(&mut self, hc: &mut Hc) {
        hc.free_slot(self.d.slot);
        hc.end_lane(self.ir);
        self.dead = true;
    }

    /// Come `close`, da chi non ha il controller in mano.
    pub fn shut(&mut self) {
        crate::usbhid::hc(self.host, |hc| self.close(hc));
    }

    /// Nome del dispositivo tra tutti i controller.
    pub fn id(&self) -> usize {
        self.door
    }

    pub fn dead(&self) -> bool {
        self.dead
    }

    /// Richiesta di controllo (tipo, richiesta, valore, indice): manda `data`, o legge al più `n` byte.
    pub fn request(&mut self, (rt, req, value, index): (u8, u8, u16, u16), data: &[u8], n: usize) -> Option<Vec<u8>> {
        if self.dead {
            return None;
        }
        crate::usbhid::hc(self.host, |hc| {
            hc.ctrl_buf_mut(data.len()).copy_from_slice(data);
            let got = hc.control(&mut self.d, rt, req, value, index, data.len().max(n) as u16)?;
            Some(hc.ctrl_buf(got.min(n)).to_vec())
        })?
    }

    /// Richiesta di controllo verso il dispositivo, con `data`.
    pub fn control(&mut self, rt: u8, req: u8, value: u16, data: &[u8]) -> Option<()> {
        self.request((rt, req, value, 0), data, 0).map(|_| ())
    }

    /// Accoda un trasferimento di `len` byte a `at` sull'endpoint `ep`; ritorna il suo TRB.
    pub fn push(&mut self, ring: &mut Ring, ep: u8, at: u64, len: usize) -> u64 {
        let trb = ring.push(at, len as u32 | self.ir << 22, TRB_NORMAL << 10 | IOC | ISP);
        // Il TRB torna in uso: un esito di prima non è il suo.
        self.done.retain(|d| d.0 != trb);
        if !self.dead {
            fence(Ordering::SeqCst);
            // SAFETY: registro del campanello dello slot di questo dispositivo, ancora suo.
            unsafe { (self.door as *mut u32).write_volatile(dci(ep)) };
        }
        trb
    }

    /// Mette l'interfaccia `iface` sull'alternativa `alt`: accende i suoi endpoint (isocroni, come in `open`) e
    /// spegne quelli di prima.
    pub fn switch(&mut self, iface: u8, alt: u8, add: &[(u8, u32, u32, u32, u64)], drop: &[u8]) -> bool {
        if self.dead {
            return false;
        }
        // Le alternative si cambiano con gli endpoint vecchi già fermi e i nuovi già pronti.
        let ok = crate::usbhid::hc(self.host, |hc| hc.endpoints(&mut self.d, add, drop)).unwrap_or(false);
        self.iso = add.iter().fold(0, |m, e| m | 1 << dci(e.0));
        self.slices.clear();
        self.request((0x01, 11, alt as u16, iface as u16), &[], 0).is_some() && ok
    }

    pub fn high(&self) -> bool {
        self.d.high()
    }

    /// Accoda un pezzo isocrono, che parte appena può; ritorna il suo TRB. `tell`: se ne vuole l'esito. Il campanello
    /// lo suona `go`.
    pub fn slice(&mut self, ring: &mut Ring, at: u64, len: usize, tell: bool) -> u64 {
        ring.push(at, len as u32 | self.ir << 22, TRB_ISOCH << 10 | SIA | ISP | if tell { IOC } else { 0 })
    }

    pub fn go(&mut self, ep: u8) {
        if !self.dead {
            fence(Ordering::SeqCst);
            // SAFETY: come in `push`.
            unsafe { (self.door as *mut u32).write_volatile(dci(ep)) };
        }
    }

    /// Il prossimo esito isocrono di `ep`: TRB, e byte mancanti (`None`: perso).
    pub fn sliced(&mut self, ep: u8) -> Option<(u64, Option<usize>)> {
        self.listen();
        let k = self.slices.iter().position(|s| s.0 == dci(ep))?;
        self.slices.remove(k).map(|s| (s.1, s.2))
    }

    /// Il trasferimento `trb` (di `len` byte) è finito? Byte arrivati. Un errore ferma il dispositivo.
    pub fn poll(&mut self, trb: u64, len: usize) -> Option<usize> {
        self.listen();
        if self.dead {
            return None;
        }
        let k = self.done.iter().position(|d| d.0 == trb)?;
        Some(len.saturating_sub(self.done.remove(k).1))
    }

    /// Gli eventi arrivati, ognuno al suo posto.
    fn listen(&mut self) {
        while let Some(e) = self.events.next() {
            // 14, 15 coda svuotata e 26-28 endpoint fermato: di nessun trasferimento.
            if e.kind() != EVT_TRANSFER || matches!(e.code(), 14 | 15 | 26..=28) {
                continue;
            }
            let (left, ok) = ((e.status & 0xFF_FFFF) as usize, matches!(e.code(), 1 | 13));
            if self.iso >> e.ep() & 1 != 0 {
                if self.slices.len() == SLICES {
                    self.slices.pop_front();
                }
                self.slices.push_back((e.ep(), e.param, ok.then_some(left)));
                continue;
            }
            self.dead |= !ok;
            if self.done.len() == DONE {
                self.done.remove(0);
            }
            self.done.push((e.param, left));
        }
    }

    /// Aspetta il trasferimento `trb` entro l'istante `end`; a tempo scaduto resta in volo. `calm`: può volerci
    /// molto (vedi `pause`).
    pub async fn wait(&mut self, trb: u64, len: usize, end: u64, calm: bool) -> Option<usize> {
        until(calm, || {
            let n = self.poll(trb, len);
            (n.is_some() || self.dead || now_us() >= end).then_some(n)
        })
        .await
    }

    /// Non risponde più: da qui è fermo.
    pub fn fail(&mut self) {
        self.dead = true;
    }

    /// Trasferimento intero, al più `us`: se non torna, il dispositivo è fermo.
    pub async fn xfer(&mut self, ring: &mut Ring, ep: u8, at: u64, len: usize, us: u64) -> Option<usize> {
        let trb = self.push(ring, ep, at, len);
        let n = self.wait(trb, len, now_us() + us, false).await;
        self.dead |= n.is_none();
        n
    }
}
