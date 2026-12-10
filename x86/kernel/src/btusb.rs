//! Controller Bluetooth USB (classe E0/01/01) su xHCI: comandi HCI con richieste di controllo,
//! eventi dalla pipe interrupt IN, avvio con `haiku_bt::Init` (reset, versione, indirizzo).
//! Ricerca dei dispositivi e dati ACL vengono dopo. Mai provato su un controller vero (QEMU non
//! ne emula). Chi vuole una patch del produttore (Intel, Realtek) parte senza: risponde lo stesso
//! ai comandi base.

use alloc::format;
use core::ptr::copy_nonoverlapping;

use haiku_bt::{Init, USB_CLASS, USB_CMD};

use crate::blkdev::Dma;
use crate::console::puts;
use crate::xhci::{Dev, Hc, Ring, EVT_TRANSFER, IOC, ISP, TRB_NORMAL};

pub struct BtUsb {
    hc: Hc,
    dev: Dev,
    events: Ring,
    ep: u8,
    /// Anello eventi a 0, pacchetti a 4 KB.
    mem: Dma,
    pub init: Init,
}

/// Pipe interrupt IN degli eventi: (indirizzo, pacchetto, intervallo), se il dispositivo è un
/// controller Bluetooth (classe sul dispositivo o sull'interfaccia 0).
fn event_pipe(dev_class: (u8, u8, u8), cfg: &[u8]) -> Option<(u8, u32, u32)> {
    let (mut bt, mut pipe, mut i) = (dev_class == USB_CLASS, None, 0);
    while i + 2 <= cfg.len() {
        let len = cfg[i] as usize;
        let x = cfg.get(i..i + len).filter(|_| len >= 2)?;
        match x[1] {
            4 if len >= 9 && x[2] == 0 => bt |= (x[5], x[6], x[7]) == USB_CLASS,
            5 if len >= 7 && x[2] & 0x80 != 0 && x[3] & 3 == 3 && pipe.is_none() => {
                pipe = Some((x[2], (u16::from_le_bytes([x[4], x[5]]) & 0x7FF) as u32, x[6]));
            }
            _ => {}
        }
        i += len;
    }
    let (addr, mps, b) = pipe.filter(|_| bt)?;
    Some((addr, mps, crate::xhci::interval(false, b)))
}

impl BtUsb {
    fn attach(mut hc: Hc, p: usize) -> Result<BtUsb, Hc> {
        let Some(mut d) = hc.address(p) else { return Err(hc) };
        let pipe = (|| {
            let b = hc.control(&mut d, 0x80, 6, 0x0100, 0, 18).filter(|&n| n >= 18).map(|_| hc.ctrl_buf(18))?;
            let class = (b[4], b[5], b[6]);
            let n = hc.config_desc(&mut d, 0)?;
            event_pipe(class, hc.ctrl_buf(n))
        })();
        let Some(((addr, mps, interval), mem)) = pipe.and_then(|p| Some((p, Dma::new(1)?))) else {
            hc.disable(d);
            return Err(hc);
        };
        let events = Ring::new(mem.phys as usize);
        if !hc.configure(&mut d, 1, &[(addr, 7, mps, interval, mem.phys)]) {
            hc.disable(d);
            return Err(hc);
        }
        Ok(BtUsb { hc, dev: d, events, ep: addr, mem, init: Init::default() })
    }

    fn command(&mut self, c: &[u8]) -> Option<()> {
        self.hc.ctrl_buf_mut(c.len()).copy_from_slice(c);
        self.hc.control(&mut self.dev, USB_CMD.0, USB_CMD.1, 0, 0, c.len() as u16).map(|_| ())
    }

    /// Un evento intero (2 byte d'intestazione + lunghezza), anche se arriva in più pacchetti.
    fn event(&mut self, out: &mut [u8; 260], us: u64) -> Option<usize> {
        let buf = self.mem.phys + 4096;
        let dci = 2 * (self.ep & 0xF) as u32 + 1;
        let mut got = 0;
        while got < 2 || got < 2 + out[1] as usize {
            let trb = self.events.push(buf, 64, TRB_NORMAL << 10 | IOC | ISP);
            let slot = self.dev.slot;
            self.hc.ring_db(slot, dci);
            let e = self.hc.wait(us, |e| e.kind() == EVT_TRANSFER && e.slot() == slot && e.ep() == dci && e.param == trb)?;
            if !matches!(e.code(), 1 | 13) {
                return None;
            }
            let n = (64 - (e.status & 0xFF_FFFF) as usize).min(out.len() - got);
            // SAFETY: il controller ha scritto `n` ≤ 64 byte a `buf`, memoria nostra.
            unsafe { copy_nonoverlapping(buf as *const u8, out[got..].as_mut_ptr(), n) };
            got += n;
        }
        Some(got)
    }

    /// Avvio: un comando, poi eventi finché `Init` ne chiede un altro o ha finito.
    fn start(&mut self) -> Result<(), &'static str> {
        let (mut cmd, mut ev) = ([0u8; 16], [0u8; 260]);
        let mut n = self.init.start(&mut cmd).ok_or("comando")?;
        loop {
            self.command(&cmd[..n]).ok_or("comando rifiutato via USB")?;
            loop {
                let m = self.event(&mut ev, 1_000_000).ok_or("nessun evento")?;
                match self.init.receive(&ev[..m], &mut cmd) {
                    Ok(Some(k)) => {
                        n = k;
                        break;
                    }
                    Ok(None) if self.init.done() => return Ok(()),
                    Ok(None) => {}
                    Err(_) => return Err("il controller ha rifiutato l'avvio"),
                }
            }
        }
    }
}

static mut DEV: Option<BtUsb> = None;

/// Cerca un controller Bluetooth USB su ogni controller xHCI libero e lo avvia.
pub fn init() {
    let Some(mut b) = Hc::find(BtUsb::attach) else { return };
    match b.start() {
        Ok(()) => {
            let a = b.init.addr;
            puts(&format!(
                "[ok] bluetooth: {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}, HCI {}, produttore {}\n",
                a[5], a[4], a[3], a[2], a[1], a[0], b.init.version, b.init.manufacturer
            ));
            // SAFETY: chiamata una volta all'avvio, dal core 0, prima di chiunque la legga.
            unsafe { *core::ptr::addr_of_mut!(DEV) = Some(b) };
        }
        Err(e) => puts(&format!("[bt] controller USB: {}\n", e)),
    }
}
