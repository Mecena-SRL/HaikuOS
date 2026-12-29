//! Stampanti USB senza driver (IPP-over-USB, classe 7/1/4) sul kernel x86-64. I formati sono nel crate
//! `haiku-print`, le pagine le disegna la scrivania (`haiku_desk::stampa`); qui c'è la stampante accesa.
//! Niente attese: un trasferimento in uscita per volta e la lettura sempre armata, gli eventi arrivano
//! da `usbhid::poll`. Una stampante senza carta smette di prendere dati e la scrivania va avanti.
//! Senza 7/1/4 la stampante si nomina soltanto: il suo linguaggio vorrebbe un driver.
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

use haiku_desk::stampa::{Ganci, Punto, Richiesta, Stampante};
use haiku_print::ipp::{self, Caps, Plan, Response};
use haiku_print::{http, usb, Out as Pezzo};

use crate::timer::now_us;
use crate::usbflow::{Flow, What};
use crate::xhci::{Dev, Event, Hc};

/// Risposta più lunga che si accetta.
const MAX_REPLY: usize = 64 << 10;
/// Quanto aspettare la risposta su che cosa sa fare, e quante volte ricominciare da capo.
const ASK_US: u64 = 15_000_000;
const TRIES: u8 = 3;
/// Una che non rispondeva si richiama, se qualcuno vuole stampare, dopo tanto.
const AGAIN_US: u64 = 10_000_000;
const URI: &str = "ipp://localhost/ipp/print";
const PATH: &str = "/ipp/print";
/// Il nome che la stampante mostra per chi stampa: mai quello della persona.
const USER: &str = "haikuos";

const ASKING: &str = "Sto chiedendo che cosa sa fare";
const DRIVER: &str = "Non prende pagine senza un driver";
const SILENT: &str = "La stampante non risponde";
const REFUSED: &str = "La stampante ha rifiutato il lavoro";

struct Out;

impl Write for Out {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        crate::console::puts(s);
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    /// Ha avuto la richiesta delle capacità; quando.
    Asking(u64),
    Ready,
    /// Un lavoro aperto; vero: il documento è finito, manca la risposta.
    Job(bool),
    Broken(&'static str),
}

struct Channel {
    face: usb::PrinterIface,
    flow: Flow,
    /// Byte da mandare: quelli in viaggio ci restano finché non sono arrivati.
    tx: Vec<u8>,
    rx: Vec<u8>,
    tries: u8,
}

/// Una stampante attaccata.
pub struct Printer {
    pub d: Dev,
    /// Numero progressivo: una stampante ricollegata è un'altra.
    pub id: u32,
    name: String,
    caps: Caps,
    state: State,
    /// La stampante ha accettato il lavoro in corso, e quando si è cominciato a parlarle.
    taken: bool,
    since: u64,
    /// Com'è finito l'ultimo lavoro, finché chi stampa non lo legge.
    end: Option<Result<(), &'static str>>,
    /// `None`: non parla IPP.
    ch: Option<Channel>,
}

/// Nome che viene dalla stampante: niente caratteri di controllo.
fn clean(b: &[u8]) -> String {
    let t: String = String::from_utf8_lossy(b).chars().map(|c| if c.is_control() { ' ' } else { c }).take(64).collect();
    t.trim().into()
}

impl Channel {
    /// Manda il prossimo pezzo, se niente è in viaggio.
    fn push(&mut self, hc: &Hc, slot: u8) {
        if !self.tx.is_empty() {
            self.flow.send(hc, slot, &self.tx);
        }
    }

    /// Un pezzo HTTP del corpo.
    fn chunk(&mut self, b: &[u8]) {
        let mut h = [0u8; 16];
        let mut o = Pezzo::new(&mut h);
        if !b.is_empty() && http::chunk_head(&mut o, b.len()).is_ok() {
            let n = o.len();
            self.tx.extend_from_slice(&h[..n]);
            self.tx.extend_from_slice(b);
            self.tx.extend_from_slice(http::CHUNK_END);
        }
    }
}

/// Accende la stampante che sta nella configurazione `c`. Se non è una stampante ridà il dispositivo.
pub fn open(hc: &mut Hc, mut d: Dev, c: &[u8], product: &str) -> Result<Printer, Dev> {
    let mut faces = [usb::PrinterIface::default(); 16];
    let Ok(n) = usb::printer_ifaces(c, &mut faces) else { return Err(d) };
    let Some(first) = faces[..n].first().copied() else { return Err(d) };
    if !hc.configure(&mut d, c[5], &[]) {
        let _ = writeln!(Out, "[stampa] la configurazione non parte");
        return Err(d);
    }
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let mut p = Printer { d, id: NEXT.fetch_add(1, Relaxed), name: clean(product.as_bytes()), caps: Caps::default(), state: State::Broken(DRIVER), taken: false, since: 0, end: None, ch: None };
    let ipp = usb::ipp_usb(&faces[..n]).next().copied();
    match ipp.map(|f| (f, Flow::new(&hc.pool, (f.bulk_in, f.in_packet), (f.bulk_out, f.out_packet)))) {
        Some((face, Some(flow))) => {
            p.ch = Some(Channel { face, flow, tx: Vec::new(), rx: Vec::new(), tries: 0 });
            p.start(hc, false);
        }
        Some(_) => p.state = State::Broken("Memoria insufficiente"),
        None => {
            // Il nome che dà di sé (IEEE 1284), con la sola richiesta di lettura della classe.
            let s = usb::get_device_id(0, first.number, first.alt, 1024);
            if let Some(n) = hc.control(&mut p.d, s.request_type, s.request, s.value, s.index, s.length) {
                if let Ok(t) = usb::device_id_text(hc.ctrl_buf(n)) {
                    let id = usb::DeviceId::parse(t);
                    if !id.model.is_empty() {
                        p.name = clean(id.model);
                    }
                }
            }
        }
    }
    if p.name.is_empty() {
        p.name = "Stampante USB".into();
    }
    let _ = writeln!(Out, "[stampa] \"{}\": {}", p.name, if p.ch.is_some() { "IPP su USB" } else { "senza IPP, solo riconosciuta" });
    Ok(p)
}

impl Printer {
    /// Apre il canale (`again`: butta via quello di prima) e chiede che cosa sa fare la stampante.
    fn start(&mut self, hc: &mut Hc, again: bool) {
        let Printer { d, ch: Some(c), .. } = self else { return };
        let f = c.face;
        if again {
            c.flow.close(hc, d);
        }
        c.tx.clear();
        c.rx.clear();
        c.tries += 1;
        self.since = now_us();
        // Chi ha solo l'impostazione 0 può rifiutare la richiesta, e lì non serve.
        let set = (f.alt != 0 || again) && hc.control(d, 0x01, 11, f.alt as u16, f.number as u16, 0).is_some() || f.alt == 0;
        let mut b = alloc::vec![0u8; 2048];
        let ask = ipp::get_printer_attributes(&mut b, 1, URI, &ipp::CAPS_ATTRS).ok().and_then(|n| {
            let mut h = [0u8; 256];
            let mut o = Pezzo::new(&mut h);
            http::post_header(&mut o, "localhost", PATH, n as u32).ok()?;
            let k = o.len();
            c.tx.extend_from_slice(&h[..k]);
            c.tx.extend_from_slice(&b[..n]);
            Some(())
        });
        if !set || ask.is_none() || !c.flow.open(hc, d) {
            let _ = writeln!(Out, "[stampa] il canale non si apre");
            self.state = State::Broken(SILENT);
            return;
        }
        c.push(hc, d.slot);
        self.state = State::Asking(self.since);
    }

    /// Un trasferimento finito.
    pub fn event(&mut self, hc: &mut Hc, e: &Event) {
        let slot = self.d.slot;
        let Some(c) = &mut self.ch else { return };
        match c.flow.event(hc, slot, e, &mut c.rx) {
            What::Other => return,
            What::Failed(code) => {
                let _ = writeln!(Out, "[stampa] trasferimento fallito, codice {code}");
                return self.fail(hc, SILENT);
            }
            What::Sent(n) => {
                c.tx.drain(..n.min(c.tx.len()));
                c.push(hc, slot);
                return self.settle();
            }
            What::Got => {}
        }
        if c.rx.len() > MAX_REPLY {
            return self.fail(hc, SILENT);
        }
        self.reply(hc);
    }

    /// Guarda se è arrivata una risposta intera.
    fn reply(&mut self, hc: &mut Hc) {
        let Some(c) = &mut self.ch else { return };
        let r = match http::take_reply(&mut c.rx) {
            Ok(None) => return,
            Ok(Some(r)) => r,
            Err(_) => return self.fail(hc, SILENT),
        };
        let body: Vec<u8> = c.rx[r.body.0..r.body.1].to_vec();
        c.rx.drain(..r.used);
        let ans = Response::parse(&body).ok().filter(|a| r.status == 200 && a.ok());
        let status = Response::parse(&body).map_or(0, |a| a.status);
        match self.state {
            State::Asking(_) => {
                let Some((a, caps)) = ans.and_then(|a| Caps::from_response(&a).ok().map(|c| (a, c))) else {
                    let _ = writeln!(Out, "[stampa] capacità non lette: HTTP {}, IPP {:#06x}", r.status, status);
                    return self.fail(hc, SILENT);
                };
                if let Some(m) = a.attrs().flatten().find(|x| x.name == b"printer-make-and-model").map(|x| clean(x.value)).filter(|m| !m.is_empty()) {
                    self.name = m;
                }
                self.caps = caps;
                c.tries = 0;
                let plan = caps.plan(caps.color, 300);
                self.state = if matches!(plan, Plan::Raster { .. }) { State::Ready } else { State::Broken(DRIVER) };
                let _ = writeln!(Out, "[stampa] \"{}\": {:?}, colore {}", self.name, plan, caps.color);
            }
            State::Job(_) => {
                let _ = writeln!(Out, "[stampa] risposta al lavoro: HTTP {}, IPP {:#06x}", r.status, status);
                if ans.is_some() {
                    self.taken = true;
                    self.settle();
                } else {
                    self.start(hc, true);
                    self.end = Some(Err(REFUSED));
                }
            }
            _ => {}
        }
    }

    /// Il lavoro è finito quando la stampante l'ha accettato e il documento è partito tutto: qualcuna
    /// accetta appena letta la richiesta.
    fn settle(&mut self) {
        if self.state == State::Job(true) && self.taken && self.ch.as_ref().is_some_and(|c| c.tx.is_empty()) {
            (self.state, self.end) = (State::Ready, Some(Ok(())));
        }
    }

    /// Qualcosa è andato storto: si ricomincia da capo, poche volte. Un lavoro in corso è perso.
    fn fail(&mut self, hc: &mut Hc, why: &'static str) {
        let job = matches!(self.state, State::Job(_));
        if self.ch.as_ref().is_some_and(|c| c.tries < TRIES) {
            self.start(hc, true);
        } else {
            self.state = State::Broken(why);
        }
        if job {
            self.end = Some(Err(why));
        }
    }

    /// Ogni giro della scrivania.
    pub fn tick(&mut self, hc: &mut Hc, now: u64) {
        if matches!(self.state, State::Asking(t) if now > t + ASK_US) {
            let _ = writeln!(Out, "[stampa] nessuna risposta");
            self.fail(hc, SILENT);
        }
    }

    fn seen(&mut self, hc: &mut Hc) -> Stampante {
        if self.state == State::Broken(SILENT) && now_us() > self.since + AGAIN_US {
            self.start(hc, true);
        }
        let motivo = match self.state {
            State::Asking(_) => Some(ASKING),
            State::Broken(m) => Some(m),
            _ => None,
        };
        Stampante { id: self.id, nome: self.name.clone(), caps: self.caps, motivo }
    }

    fn begin(&mut self, hc: &mut Hc, r: &Richiesta) -> bool {
        (self.taken, self.end) = (false, None);
        let Printer { d, ch: Some(c), state, .. } = self else { return false };
        if *state != State::Ready {
            return false;
        }
        let (mut h, mut b) = ([0u8; 256], alloc::vec![0u8; 2048]);
        let mut o = Pezzo::new(&mut h);
        // Il nome del lavoro sta in 255 byte (RFC 8011 §5.1.3), tagliato fra due lettere.
        let name = &r.nome[..r.nome.floor_char_boundary(200)];
        let (Ok(()), Ok(n)) = (http::post_chunked(&mut o, "localhost", PATH), ipp::print_job_with(&mut b, 2, URI, USER, name, r.formato, &r.opzioni)) else { return false };
        let k = o.len();
        c.tx.extend_from_slice(&h[..k]);
        c.chunk(&b[..n]);
        c.push(hc, d.slot);
        *state = State::Job(false);
        let _ = writeln!(Out, "[stampa] lavoro aperto");
        true
    }

    fn point(&mut self) -> Punto {
        if let Some(r) = self.end.take() {
            return r.map_or_else(Punto::Guasta, |_| Punto::Fatto);
        }
        match self.state {
            State::Job(false) if self.ch.as_ref().is_some_and(|c| c.tx.len() <= c.flow.room().0) => Punto::Pronta,
            State::Job(_) => Punto::Piena,
            _ => Punto::Guasta(SILENT),
        }
    }

    fn write(&mut self, hc: &mut Hc, b: Option<&[u8]>) {
        let Printer { d, ch: Some(c), state, .. } = self else { return };
        if *state != State::Job(false) {
            return;
        }
        match b {
            Some(b) => c.chunk(b),
            None => {
                c.tx.extend_from_slice(http::LAST_CHUNK);
                *state = State::Job(true);
                let _ = writeln!(Out, "[stampa] documento finito");
            }
        }
        c.push(hc, d.slot);
    }

    /// Butta il lavoro a metà: la stampante è ferma e non prende altro.
    fn drop_job(&mut self, hc: &mut Hc) {
        if matches!(self.state, State::Job(_)) {
            let _ = writeln!(Out, "[stampa] lavoro lasciato a metà");
            self.start(hc, true);
        }
    }
}

/// Le stampanti per la scrivania.
pub fn hooks() -> Ganci {
    Ganci {
        elenco: || {
            let mut v = Vec::new();
            crate::usbhid::prints(|hc, p| v.push(p.seen(hc)));
            v
        },
        apri: |id, r| crate::usbhid::with_print(id, |hc, p| p.begin(hc, r)).unwrap_or(false),
        punto: |id| crate::usbhid::with_print(id, |_, p| p.point()).unwrap_or(Punto::Guasta("La stampante non c'è più")),
        scrivi: |id, b| {
            let _ = crate::usbhid::with_print(id, |hc, p| p.write(hc, b));
        },
        lascia: |id| {
            let _ = crate::usbhid::with_print(id, |hc, p| p.drop_job(hc));
        },
    }
}
