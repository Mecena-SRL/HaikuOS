//! Ciò che Wi-Fi (`ar9271.rs`) e Bluetooth (`btusb.rs`) USB hanno in comune: un dispositivo sui controller di
//! `usbhid.rs`, che lo trova e lo stacca anche a macchina accesa. I trasferimenti hanno un anello di eventi
//! loro, come l'audio e la rete, e non toccano quelli di tastiere e mouse; le richieste di controllo passano
//! dal controller.
use alloc::vec::Vec;
use core::sync::atomic::{fence, AtomicBool, Ordering};
use core::task::Poll;

use crate::blkdev::Dma;
use crate::timer::now_us;
use crate::xhci::{Dev, Events, Hc, Ring, EVT_TRANSFER, IOC, ISP, TRB_NORMAL};

/// Al più tanti trasferimenti finiti tenuti da parte: i più vecchi sono di chi non li aspetta più.
const DONE: usize = 64;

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
    /// Un trasferimento è fallito o non è tornato: staccata o bloccata. Da qui ogni richiesta fallisce
    /// subito, senza far aspettare la scrivania.
    dead: bool,
}

/// DCI xHCI di un endpoint (2 × numero + direzione IN).
pub fn dci(addr: u8) -> u32 {
    2 * (addr & 0xF) as u32 + (addr >> 7) as u32
}

impl Radio {
    /// Configura il dispositivo `d` del controller `host`. Se non va lo spegne.
    pub fn open(host: usize, mut d: Dev, config: u8, eps: &[(u8, u32, u32, u32, u64)]) -> Result<Radio, &'static str> {
        crate::usbhid::hc(host, |hc| {
            let r = (|| {
                let ev = Dma::new(0).ok_or("memoria")?;
                if !hc.configure(&mut d, config, eps) {
                    return Err("configurazione USB rifiutata");
                }
                let (ir, events) = hc.lane(&ev).ok_or("il controller non ha altri anelli di eventi")?;
                Ok((ev, ir, events))
            })();
            match r {
                Ok((ev, ir, events)) => Ok(Radio { host, door: hc.doorbell(d.slot), d, ir, events, _ev: ev, done: Vec::with_capacity(DONE), dead: false }),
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

    /// Richiesta di controllo verso il dispositivo, con `data`.
    pub fn control(&mut self, rt: u8, req: u8, value: u16, data: &[u8]) -> Option<()> {
        self.ask(rt, req, (value as u32) << 16, data, data.len() as u16).map(|_| ())
    }

    /// Richiesta di controllo con valore e indice in `at`: manda `data` o, se `rt` legge, dà ciò che arriva (al
    /// più `len` byte).
    pub fn ask(&mut self, rt: u8, req: u8, at: u32, data: &[u8], len: u16) -> Option<Vec<u8>> {
        if self.dead {
            return None;
        }
        crate::usbhid::hc(self.host, |hc| {
            hc.ctrl_buf_mut(data.len()).copy_from_slice(data);
            let n = hc.control(&mut self.d, rt, req, (at >> 16) as u16, at as u16, len)?;
            Some(if rt & 0x80 != 0 { hc.ctrl_buf(n).to_vec() } else { Vec::new() })
        })?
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

    /// Il trasferimento `trb` (di `len` byte) è finito? Byte arrivati. Un errore ferma il dispositivo.
    pub fn poll(&mut self, trb: u64, len: usize) -> Option<usize> {
        while let Some(e) = self.events.next() {
            // 14, 15 coda svuotata e 26-28 endpoint fermato: di nessun trasferimento.
            if e.kind() != EVT_TRANSFER || matches!(e.code(), 14 | 15 | 26..=28) {
                continue;
            }
            self.dead |= !matches!(e.code(), 1 | 13);
            if self.done.len() == DONE {
                self.done.remove(0);
            }
            self.done.push((e.param, (e.status & 0xFF_FFFF) as usize));
        }
        if self.dead {
            return None;
        }
        let k = self.done.iter().position(|d| d.0 == trb)?;
        Some(len.saturating_sub(self.done.remove(k).1))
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
