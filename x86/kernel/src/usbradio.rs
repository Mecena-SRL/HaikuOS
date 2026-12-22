//! Ciò che Wi-Fi (`ar9271.rs`) e Bluetooth (`btusb.rs`) USB hanno in comune: un dispositivo sui controller di
//! `usbhid.rs`, che lo trova e lo stacca anche a macchina accesa. I trasferimenti hanno un anello di eventi
//! loro, come l'audio e la rete, e non toccano quelli di tastiere e mouse; le richieste di controllo passano
//! dal controller.
use core::sync::atomic::{fence, Ordering};

use crate::blkdev::Dma;
use crate::timer::now_us;
use crate::xhci::{Dev, Events, Hc, Ring, EVT_TRANSFER, IOC, ISP, TRB_NORMAL};

pub struct Radio {
    host: usize,
    d: Dev,
    door: usize,
    ir: u32,
    events: Events,
    _ev: Dma,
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
                Ok((ev, ir, events)) => Ok(Radio { host, door: hc.doorbell(d.slot), d, ir, events, _ev: ev, dead: false }),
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
        if self.dead {
            return None;
        }
        crate::usbhid::hc(self.host, |hc| {
            hc.ctrl_buf_mut(data.len()).copy_from_slice(data);
            hc.control(&mut self.d, rt, req, value, 0, data.len() as u16).map(|_| ())
        })?
    }

    /// Accoda un trasferimento di `len` byte a `at` sull'endpoint `ep`; ritorna il suo TRB.
    pub fn push(&mut self, ring: &mut Ring, ep: u8, at: u64, len: usize) -> u64 {
        let trb = ring.push(at, len as u32 | self.ir << 22, TRB_NORMAL << 10 | IOC | ISP);
        if !self.dead {
            fence(Ordering::SeqCst);
            // SAFETY: registro del campanello dello slot di questo dispositivo, ancora suo.
            unsafe { (self.door as *mut u32).write_volatile(dci(ep)) };
        }
        trb
    }

    /// Aspetta il trasferimento `trb` (di `len` byte) entro l'istante `end`: byte arrivati. A tempo scaduto
    /// resta in volo; un errore ferma il dispositivo.
    pub fn wait(&mut self, trb: u64, len: usize, end: u64) -> Option<usize> {
        while !self.dead {
            match self.events.next() {
                Some(e) if e.kind() == EVT_TRANSFER && e.param == trb => {
                    self.dead = !matches!(e.code(), 1 | 13);
                    return (!self.dead).then(|| len.saturating_sub((e.status & 0xFF_FFFF) as usize));
                }
                Some(_) => {}
                None if now_us() > end => return None,
                None => core::hint::spin_loop(),
            }
        }
        None
    }

    /// Trasferimento intero, al più `us`: se non torna, il dispositivo è fermo.
    pub fn xfer(&mut self, ring: &mut Ring, ep: u8, at: u64, len: usize, us: u64) -> Option<usize> {
        let trb = self.push(ring, ep, at, len);
        let n = self.wait(trb, len, now_us() + us);
        self.dead |= n.is_none();
        n
    }
}
