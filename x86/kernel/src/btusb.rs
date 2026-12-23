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
use crate::usbradio::Radio;
use crate::xhci::{Dev, Hc, Ring};

pub struct BtUsb {
    usb: Radio,
    events: Ring,
    ep: u8,
    /// Anello eventi a 0, pacchetti a 4 KB.
    mem: Dma,
    pub init: Init,
}

/// Pipe interrupt IN degli eventi: (indirizzo, pacchetto, intervallo), se il dispositivo è un
/// controller Bluetooth (classe sul dispositivo o sull'interfaccia 0).
fn event_pipe(dev_class: (u8, u8, u8), cfg: &[u8]) -> Option<(u8, u32, u8)> {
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
    Some((addr, mps, b))
}

/// È un controller Bluetooth?
pub fn is(dev_class: (u8, u8, u8), cfg: &[u8]) -> bool {
    event_pipe(dev_class, cfg).is_some()
}

impl BtUsb {
    fn open(host: usize, d: Dev, cfg: &[u8]) -> Result<BtUsb, &'static str> {
        // La classe l'ha già guardata chi l'ha trovato.
        let pipe = event_pipe(USB_CLASS, cfg).zip(Dma::new(1));
        let Some(((ep, mps, every), mem)) = pipe else {
            crate::usbhid::hc(host, |hc| hc.disable(d));
            return Err("memoria");
        };
        let interval = crate::xhci::interval(d.high(), every);
        let usb = Radio::open(host, d, cfg[5], &[(ep, 7, mps, interval, mem.phys)])?;
        Ok(BtUsb { usb, events: Ring::new(mem.phys as usize), ep, mem, init: Init::default() })
    }

    fn command(&mut self, c: &[u8]) -> Option<()> {
        self.usb.control(USB_CMD.0, USB_CMD.1, 0, c)
    }

    /// Un evento intero (2 byte d'intestazione + lunghezza), anche se arriva in più pacchetti.
    fn event(&mut self, out: &mut [u8; 260], us: u64) -> Option<usize> {
        let buf = self.mem.phys + 4096;
        let mut got = 0;
        while got < 2 || got < 2 + out[1] as usize {
            let n = haiku_wifi::attendi(self.usb.xfer(&mut self.events, self.ep, buf, 64, us))?.min(out.len() - got);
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

fn dev() -> &'static mut Option<BtUsb> {
    // SAFETY: solo dal core 0 (avvio e ciclo principale), un chiamante alla volta.
    unsafe { &mut *core::ptr::addr_of_mut!(DEV) }
}

/// Avvia il controller Bluetooth trovato da `usbhid.rs`. Ne serve uno: gli altri si spengono.
pub fn start(host: usize, d: Dev, cfg: &[u8]) {
    if dev().is_some() {
        crate::usbhid::hc(host, |hc| hc.disable(d));
        return puts("[bt] un altro controller è già acceso\n");
    }
    let r = BtUsb::open(host, d, cfg).and_then(|mut b| match b.start() {
        Ok(()) => Ok(b),
        Err(e) => {
            b.usb.shut();
            Err(e)
        }
    });
    match r {
        Ok(b) => {
            let a = b.init.addr;
            puts(&format!(
                "[ok] bluetooth: {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}, HCI {}, produttore {}\n",
                a[5], a[4], a[3], a[2], a[1], a[0], b.init.version, b.init.manufacturer
            ));
            *dev() = Some(b);
        }
        Err(e) => puts(&format!("[bt] controller USB: {}\n", e)),
    }
}

/// Il dispositivo `id` (`Radio::id`) non c'è più, o il sistema si sospende.
pub fn stop(hc: &mut Hc, id: usize) {
    if let Some(mut b) = dev().take_if(|b| b.usb.id() == id) {
        b.usb.close(hc);
    }
}
