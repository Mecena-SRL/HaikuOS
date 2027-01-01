//! Porte seriali USB (`haiku_usb::serial`: CDC-ACM, FTDI, CP210x) per il comando `seriale` del Terminale.
//! Collegarne una non le dice niente: le richieste partono quando la persona la apre, e da lì si raccoglie
//! quello che arriva. Il cavo è un `usbflow`.
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

use haiku_desk::seriali::{Ganci, Porta};
use haiku_serial::Line;
use haiku_usb::serial::Port;

use crate::usbflow::{Flow, What};
use crate::xhci::{Dev, Event, Hc};

/// Quanto si tiene di ciò che nessuno legge (poi si perde il più vecchio) e di ciò che aspetta di partire.
const KEEP: usize = 256 << 10;

pub struct Ser {
    pub d: Dev,
    id: u32,
    name: String,
    port: Port,
    flow: Flow,
    open: Option<u32>,
    broken: bool,
    rx: VecDeque<u8>,
    tx: VecDeque<u8>,
}

/// Prepara la porta senza parlarle: solo la configurazione standard.
pub fn attach(hc: &mut Hc, mut d: Dev, config: u8, port: Port, name: &str) -> Result<Ser, Dev> {
    let Some(flow) = Flow::new(&hc.pool, port.input, port.out) else { return Err(d) };
    if !hc.configure(&mut d, config, &[]) {
        return Err(d);
    }
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let name: String = name.chars().filter(|c| !c.is_control()).take(48).collect();
    let s = Ser { d, id: NEXT.fetch_add(1, Relaxed), name, port, flow, open: None, broken: false, rx: VecDeque::new(), tx: VecDeque::new() };
    crate::kprintln!(&alloc::format!("[ok] seriale usb{} \"{}\" ({:?})", s.id, s.name, s.port.chip));
    Ok(s)
}

fn ask(hc: &mut Hc, d: &Dev, s: haiku_usb::setup::Setup, b: &[u8]) -> bool {
    hc.ctrl_buf_mut(b.len()).copy_from_slice(b);
    hc.control(d, s.request_type, s.request, s.value, s.index, s.length).is_some()
}

impl Ser {
    fn start(&mut self, hc: &mut Hc, baud: u32) -> Result<(), &'static str> {
        self.stop(hc);
        // Prima si ascolta, poi si apre: un Arduino parla appena vede DTR.
        if !self.flow.open(hc, &mut self.d) {
            return Err("la porta non si apre");
        }
        if !self.port.open(Line { baud, ..Line::DEFAULT }, |s, b| ask(hc, &self.d, s, b)) {
            self.flow.close(hc, &mut self.d);
            return Err("la porta non accetta questa velocità");
        }
        self.rx.clear();
        self.tx.clear();
        (self.open, self.broken) = (Some(baud), false);
        Ok(())
    }

    fn stop(&mut self, hc: &mut Hc) {
        if self.open.take().is_some() {
            self.port.close(|s, b| ask(hc, &self.d, s, b));
            self.flow.close(hc, &mut self.d);
        }
    }

    fn ready(&self) -> Result<(), &'static str> {
        match self.open {
            _ if self.broken => Err("la porta non risponde: chiudila e riaprila"),
            None => Err("la porta è chiusa: «seriale apri»"),
            Some(_) => Ok(()),
        }
    }

    fn push(&mut self, hc: &Hc) {
        if !self.flow.busy() && !self.tx.is_empty() && !self.broken {
            // Mai un numero intero di pacchetti: chi riceve aspetterebbe il seguito.
            let (room, packet) = self.flow.room();
            let n = self.tx.len().min(room);
            let n = if n % packet == 0 { n - 1 } else { n };
            let b: Vec<u8> = self.tx.drain(..n).collect();
            self.flow.send(hc, self.d.slot, &b);
        }
    }

    pub fn event(&mut self, hc: &Hc, e: &Event) {
        let mut b = Vec::new();
        match self.flow.event(hc, self.d.slot, e, &mut b) {
            // Ogni lettura è un pacchetto solo.
            What::Got => {
                self.rx.extend(self.port.payload(&b));
                let over = self.rx.len().saturating_sub(KEEP);
                self.rx.drain(..over);
            }
            What::Failed(_) => self.broken = self.open.is_some(),
            What::Sent(_) | What::Other => {}
        }
        self.push(hc);
    }
}

/// Le porte per la scrivania.
pub fn hooks() -> Ganci {
    fn with<R>(name: &str, f: impl FnOnce(&mut Hc, &mut Ser) -> Result<R, &'static str>) -> Result<R, &'static str> {
        let id = name.strip_prefix("usb").and_then(|n| n.parse::<u32>().ok());
        let (mut f, mut r) = (Some(f), Err("questa porta non c'è"));
        crate::usbhid::serials(|hc, s| {
            if Some(s.id) == id {
                if let Some(f) = f.take() {
                    r = f(hc, s);
                }
            }
        });
        r
    }
    Ganci {
        elenco: || {
            let mut v = Vec::new();
            crate::usbhid::serials(|_, s| v.push(Porta { nome: alloc::format!("usb{}", s.id), cosa: s.name.clone(), aperta: s.open }));
            v
        },
        apri: |n, baud| with(n, |hc, s| s.start(hc, baud)),
        leggi: |n| {
            with(n, |_, s| {
                let v: Vec<u8> = s.rx.drain(..).collect();
                // Ciò che era arrivato si dà anche se poi la porta si è rotta.
                if v.is_empty() { s.ready().map(|()| v) } else { Ok(v) }
            })
        },
        scrivi: |n, b| {
            with(n, |hc, s| {
                s.ready()?;
                if s.tx.len() + b.len() > KEEP {
                    return Err("la porta è ferma: ha ancora troppo da mandare");
                }
                s.tx.extend(b);
                s.push(hc);
                Ok(())
            })
        },
        chiudi: |n| {
            let _ = with(n, |hc, s| {
                s.stop(hc);
                Ok(())
            });
        },
    }
}
