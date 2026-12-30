//! Le radio Wi-Fi viste da Impostazioni › Rete e dal Terminale (`haiku_desk::wifi`): la chiavetta AR9271
//! (`ar9271.rs`) o una scheda PCI (Intel `iwlwifi.rs`, MediaTek `mt7921.rs`, Realtek `rtw89.rs`). Una alla volta: a chi è attaccata
//! all'avvio una chiavetta, la scheda interna resta spenta. Collegata, la radio è una scheda della rete unica
//! (`nic.rs`); se la rete cade ci si ricollega da soli.
//!
//! Accensione, scansione e collegamento sono lavori in fila (`Job`), uno alla volta: funzioni `async` che
//! `tick`, dal ciclo principale (core 0), fa avanzare per al più `TURN` alla volta, così la scrivania non
//! aspetta. I driver PCI aspettano girando a vuoto: per loro il lavoro sta su una pila sua (`fibra.rs`). I dati
//! passano da qualunque core col lock della rete; durante un lavoro la rete vede la scheda assente (`BUSY`).
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Debug;
use core::future::Future;
use core::pin::Pin;
use core::sync::atomic::{AtomicBool, Ordering};
use core::task::{Context, Poll, Waker};

use haiku_desk::wifi::{Esito, Lavoro, Rete, Stato};
use haiku_nicdrv::Nic;
use haiku_wifi::ht::Plan;
use haiku_wifi::mac::{Bss, Scan, Security};

use crate::ar9271::Ar9271;
use crate::console::puts;
use crate::nic::{self, Port};
use crate::nicpci::quiet;
use crate::timer::now_us;
use crate::usbradio::CALM;
use crate::xhci::{Dev, Hc};
use crate::{fibra, iwlwifi, mt7921, pci, rtw89};

/// Una scheda Wi-Fi PCI avviata: porta i dati (`Nic`), cerca reti e si collega. Aspetta girando a vuoto.
pub trait Radio: Nic {
    fn about(&self) -> String;
    fn reti(&mut self) -> Result<Scan<32>, String>;
    /// In errore: il testo per chi usa il computer e quello per il registro.
    fn collega(&mut self, ssid: &[u8], password: &[u8], rnd: [u8; 96]) -> Result<Bss, (&'static str, String)>;
    fn lascia(&mut self);
    /// Come si parla con l'AP, a collegamento fatto.
    fn modo(&self) -> Plan {
        Plan::default()
    }
}

/// Errore di un driver per il registro.
pub fn why(text: &str, e: impl Debug) -> String {
    format!("{} ({:?})", text, e)
}

/// Il resto dell'avvio di una scheda, coi suoi registri già in vista: dura secondi.
pub type Boot = Box<dyn FnOnce() -> Result<Box<dyn Radio>, String>>;
type Open = fn(pci::Dev, u16) -> Result<Boot, String>;

/// Il driver della scheda, se c'è.
fn driver((vendor, device): (u16, u16)) -> Option<Open> {
    if iwlwifi::known(vendor, device) {
        Some(iwlwifi::open)
    } else if rtw89::known(vendor, device) {
        Some(rtw89::open)
    } else if mt7921::known(vendor, device) {
        Some(mt7921::open)
    } else {
        None
    }
}

/// Le schede PCI che questi driver riconoscono.
pub fn present(key: (u16, u16)) -> bool {
    driver(key).is_some()
}

struct Pci {
    at: pci::Dev,
    boot: Option<Boot>,
    card: Option<Box<dyn Radio>>,
    /// Collegata: porta i dati.
    on: bool,
}

enum Card {
    Usb(Box<Ar9271>),
    Pci(Pci),
}

impl Card {
    /// Nome per il registro.
    fn who(&self) -> &'static str {
        match self {
            Card::Usb(_) => "AR9271",
            Card::Pci(_) => "scheda",
        }
    }

    fn mac(&self) -> Option<[u8; 6]> {
        match self {
            Card::Usb(a) => a.info.map(|i| i.mac),
            Card::Pci(p) => p.card.as_ref().map(|c| c.mac()),
        }
    }

    fn joined(&self) -> bool {
        match self {
            Card::Usb(a) => a.traffic.is_some(),
            Card::Pci(p) => p.on,
        }
    }

    /// Fuori servizio.
    fn shut(&mut self) {
        match self {
            Card::Usb(a) => a.usb.shut(),
            Card::Pci(p) => quiet(p.at),
        }
    }
}

fn who() -> &'static str {
    dev().as_ref().map_or("radio", |c| c.who())
}

static mut DEV: Option<Card> = None;

/// La tiene il ciclo principale: per la rete è come se non ci fosse.
static BUSY: AtomicBool = AtomicBool::new(false);
/// Collegamento caduto, visto da chi porta i dati.
pub static LOST: AtomicBool = AtomicBool::new(false);

pub const PASSWORD: &str = "password sbagliata";

fn dev() -> &'static mut Option<Card> {
    // SAFETY: arriva, se ne va e si comanda solo dal core 0; la rete la usa col suo lock, e solo se `BUSY` è
    // falso (vedi `WifiPort::dev`).
    unsafe { &mut *core::ptr::addr_of_mut!(DEV) }
}

/// Un lavoro della radio.
#[derive(Clone)]
enum Job {
    /// Appena attaccata: firmware e radio.
    Up,
    Scan,
    Join { ssid: Vec<u8>, password: Vec<u8> },
    Leave,
    /// Spenta: lascia la rete ma se la ricorda.
    Off,
    /// Di nuovo sulla rete scelta.
    Back,
}

/// Come è finito.
enum Out {
    Up(Result<(), String>),
    Nets(Vec<Rete>),
    Join(Result<Bss, &'static str>),
    Left,
}

/// Lavori in fila, quello in corso e gli esiti non ancora chiesti. Solo dal core 0.
struct Jobs {
    last: u32,
    line: VecDeque<(u32, Job)>,
    /// Numero, lavoro e a che punto è.
    now: Option<(u32, Job, Pin<Box<dyn Future<Output = Out>>>)>,
    done: VecDeque<(u32, Esito)>,
    /// Il giro più lungo tolto alla scrivania (µs), per le prove.
    worst: u64,
}

static mut JOBS: Jobs = Jobs { last: 0, line: VecDeque::new(), now: None, done: VecDeque::new(), worst: 0 };

fn jobs() -> &'static mut Jobs {
    // SAFETY: solo dal core 0, dal ciclo principale; un lavoro non chiama mai chi lo fa avanzare.
    unsafe { &mut *core::ptr::addr_of_mut!(JOBS) }
}

/// Al più tanto alla volta: poi tocca alla scrivania.
const TURN: u64 = 2_000;
/// Esiti tenuti per chi li chiede.
const KEPT: usize = 8;
const GONE: &str = "non c'è una radio Wi-Fi";

async fn work(c: &'static mut Card, job: Job) -> Out {
    match c {
        Card::Usb(a) => usb(a, job).await,
        Card::Pci(p) => {
            let empty = || match &job {
                Job::Up => Out::Up(Err("manca la memoria".into())),
                Job::Scan => Out::Nets(Vec::new()),
                Job::Leave | Job::Off => Out::Left,
                Job::Join { .. } | Job::Back => Out::Join(Err("manca la memoria")),
            };
            let out = empty();
            fibra::run(move || on_pci(p, job)).await.unwrap_or(out)
        }
    }
}

async fn usb(a: &'static mut Ar9271, job: Job) -> Out {
    const ALL: core::ops::RangeInclusive<u8> = haiku_wifi::ar9271::chan::CHANNELS;
    match job {
        Job::Up => Out::Up(a.up().await),
        Job::Scan => match a.info {
            Some(i) => Out::Nets(list(&a.scan(&i, ALL).await)),
            None => Out::Nets(Vec::new()),
        },
        Job::Join { ssid, password } => Out::Join(a.connect(&ssid, &password, ALL, 5_000_000).await),
        Job::Leave | Job::Off => {
            a.leave().await;
            Out::Left
        }
        Job::Back => {
            let h = home();
            // Sul canale di prima (circa 0,2 s), ogni quattro tentativi su tutti.
            let on = if h.channel == 0 || h.tries % 4 == 3 { ALL } else { h.channel..=h.channel };
            let (ssid, password) = (h.ssid.clone(), h.password.clone());
            Out::Join(a.connect(&ssid, &password, on, 1_500_000).await)
        }
    }
}

/// Un lavoro della scheda PCI, sulla sua fibra.
fn on_pci(p: &mut Pci, job: Job) -> Out {
    if let Some(boot) = p.boot.take() {
        return Out::Up(boot().map(|c| {
            let m = c.mac();
            puts(&format!(
                "[ok] wifi {}, MAC {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}\n",
                c.about(), m[0], m[1], m[2], m[3], m[4], m[5]
            ));
            p.card = Some(c);
        }));
    }
    let Some(c) = p.card.as_mut() else { return Out::Up(Err("scheda ferma".into())) };
    match job {
        Job::Up => Out::Up(Ok(())),
        Job::Scan => Out::Nets(c.reti().map(|n| list(&n)).unwrap_or_else(|e| {
            puts(&format!("[wifi] scansione: {}\n", e));
            Vec::new()
        })),
        Job::Leave | Job::Off => {
            (p.on, _) = (false, LOST.store(false, Ordering::Relaxed));
            c.lascia();
            Out::Left
        }
        Job::Join { .. } | Job::Back => {
            let (ssid, password) = match job {
                Job::Join { ssid, password } => (ssid, password),
                _ => (home().ssid.clone(), home().password.clone()),
            };
            p.on = false;
            LOST.store(false, Ordering::Relaxed);
            let mut rnd = [0u8; 96];
            rnd.chunks_mut(32).for_each(|x| x.copy_from_slice(&crate::rng::bytes32()));
            let r = c.collega(&ssid, &password, rnd);
            p.on = r.is_ok();
            if p.on {
                let m = c.modo();
                puts(&format!("[wifi] {:?}, {} MHz, {} flussi: fino a {} Mbit/s\n", m.mode, m.width.max(20), m.streams(), m.top()));
            }
            Out::Join(r.map_err(|(text, log)| {
                // Chi ritenta da solo non riempie il registro.
                if home().tries == 0 {
                    puts(&format!("[wifi] collegamento: {}\n", log));
                }
                text
            }))
        }
    }
}

impl Jobs {
    fn ask(&mut self, job: Job) -> u32 {
        self.last += 1;
        self.line.push_back((self.last, job));
        self.last
    }

    /// Comincia `job`: chi porta i dati ha finito (il lock) e non ricomincia finché la radio è occupata.
    fn begin(&mut self, id: u32, job: Job) {
        if home().off && matches!(job, Job::Scan | Job::Join { .. }) {
            return self.end(id, Err("il Wi-Fi è spento"));
        }
        let Some(a) = dev().as_mut() else { return self.end(id, Err(GONE)) };
        nic::locked(|| BUSY.store(true, Ordering::SeqCst));
        self.now = Some((id, job.clone(), Box::pin(work(a, job))));
    }

    /// Un giro al lavoro in corso. Vero se è finito.
    fn turn(&mut self) -> bool {
        let Some((_, _, f)) = &mut self.now else { return true };
        let (t, mut cx) = (now_us(), Context::from_waker(Waker::noop()));
        let out = loop {
            CALM.store(false, Ordering::Relaxed);
            match f.as_mut().poll(&mut cx) {
                Poll::Ready(o) => break Some(o),
                Poll::Pending if CALM.load(Ordering::Relaxed) || now_us() - t > TURN => break None,
                Poll::Pending => core::hint::spin_loop(),
            }
        };
        self.worst = self.worst.max(now_us() - t);
        let Some(o) = out else { return false };
        if let Some((id, job, f)) = self.now.take() {
            drop(f);
            BUSY.store(false, Ordering::SeqCst);
            self.finish(id, job, o);
        }
        true
    }

    /// Il lavoro in corso si ferma dov'è: la radio se ne va.
    fn cut(&mut self) {
        if let Some((id, _, f)) = self.now.take() {
            drop(f);
            BUSY.store(false, Ordering::SeqCst);
            self.end(id, Err(GONE));
        }
        self.line.retain(|j| !matches!(j.1, Job::Up));
    }

    fn end(&mut self, id: u32, r: Esito) {
        if id == 0 {
            return;
        }
        if self.done.len() == KEPT {
            self.done.pop_front();
        }
        self.done.push_back((id, r));
    }

    fn finish(&mut self, id: u32, job: Job, out: Out) {
        let h = home();
        let r = match (job, out) {
            (_, Out::Up(Ok(()))) => {
                h.retry(0);
                Ok(Vec::new())
            }
            (_, Out::Up(Err(e))) => {
                puts(&format!("[wifi] {} ferma: {}\n", who(), e));
                if let Some(mut a) = nic::locked(|| dev().take()) {
                    a.shut();
                }
                Err("la radio non parte")
            }
            (_, Out::Nets(n)) => Ok(n),
            (Job::Off, _) => {
                h.out();
                puts(&format!("[ok] wifi {}: spenta\n", who()));
                Ok(Vec::new())
            }
            (_, Out::Left) => {
                (h.ssid, h.password) = (Vec::new(), Vec::new());
                h.out();
                puts(&format!("[wifi] {}: scollegata\n", who()));
                Ok(Vec::new())
            }
            (Job::Join { ssid, password }, Out::Join(Ok(b))) => {
                let same = h.ssid == ssid;
                (h.ssid, h.password) = (ssid, password);
                h.enter(&b, same);
                puts(&format!("[ok] wifi {}: collegata a {} sul canale {}\n", who(), name(b.ssid()), b.channel));
                Ok(Vec::new())
            }
            (_, Out::Join(Ok(b))) => {
                h.enter(&b, true);
                h.back += 1;
                puts(&format!("[ok] wifi {}: di nuovo collegata a {}\n", who(), name(b.ssid())));
                Ok(Vec::new())
            }
            (Job::Join { .. }, Out::Join(Err(e))) => {
                // Quella di prima si è lasciata: ci si torna.
                h.out();
                h.retry(1_000_000);
                Err(e)
            }
            (_, Out::Join(Err(e))) => {
                h.out();
                (h.tries, h.wrong) = (h.tries + 1, h.wrong + (e == PASSWORD) as u32);
                h.at = now_us() + (1u64 << h.tries.min(6)).min(60) * 1_000_000;
                if h.wrong == WRONG {
                    puts(&format!("[wifi] {}: la password della rete non va più: non riprovo\n", who()));
                } else if h.tries == 4 {
                    puts(&format!("[wifi] {}: la rete non torna ({e}), continuo a cercarla\n", who()));
                }
                Err(e)
            }
        };
        self.end(id, r);
    }
}

fn name(ssid: &[u8]) -> &str {
    core::str::from_utf8(ssid).unwrap_or("?")
}

/// La radio nel registro della rete.
struct WifiPort(&'static str, [u8; 6]);

impl WifiPort {
    fn dev(&self) -> Option<&'static mut Card> {
        if BUSY.load(Ordering::SeqCst) {
            return None;
        }
        dev().as_mut().filter(|c| c.joined())
    }
}

impl Port for WifiPort {
    fn name(&self) -> &'static str {
        self.0
    }
    fn mac(&self) -> [u8; 6] {
        self.1
    }
    fn tx(&mut self, frame: &[u8]) -> bool {
        match self.dev() {
            Some(Card::Usb(a)) => a.send_eth(frame),
            Some(Card::Pci(p)) => p.card.as_mut().is_some_and(|c| c.send(frame)),
            None => false,
        }
    }
    fn rx(&mut self, out: &mut [u8; haiku_net::MTU], _: u64) -> Option<usize> {
        match self.dev()? {
            Card::Usb(a) => a.recv_eth(out),
            Card::Pci(p) => {
                let c = p.card.as_mut()?;
                let n = c.recv(out);
                if n.is_none() && !c.link() {
                    p.on = false;
                    LOST.store(true, Ordering::Relaxed);
                }
                n
            }
        }
    }
}

/// La rete scelta, da ritrovare se cade o se la radio torna. Solo dal core 0.
struct Home {
    ssid: Vec<u8>,
    password: Vec<u8>,
    /// Canale dell'ultima volta, 0 se non si sa.
    channel: u8,
    linked: bool,
    /// Spenta dalla persona, o in aereo.
    off: bool,
    /// Posto nel registro della rete (dal primo collegamento), e se ora lì c'è una scheda.
    iface: Option<usize>,
    up: bool,
    /// Tentativi di ricollegarsi, quanti con la password rifiutata, e quando il prossimo.
    tries: u32,
    wrong: u32,
    at: u64,
    /// Ritorni riusciti.
    back: u32,
}

static mut HOME: Home = Home { ssid: Vec::new(), password: Vec::new(), channel: 0, linked: false, off: false, iface: None, up: false, tries: 0, wrong: 0, at: 0, back: 0 };

fn home() -> &'static mut Home {
    // SAFETY: solo dal core 0, dal ciclo principale.
    unsafe { &mut *core::ptr::addr_of_mut!(HOME) }
}

/// Password rifiutata tante volte di fila: è cambiata, e la rete si sceglie di nuovo a mano.
const WRONG: u32 = 3;

impl Home {
    /// Collegati a `b`: la scheda entra nel registro. `same`: è la rete di prima, appena caduta: indirizzo e
    /// connessioni restano.
    fn enter(&mut self, b: &Bss, same: bool) {
        (self.channel, self.linked, self.tries, self.wrong) = (b.channel, true, 0, 0);
        let Some((mac, usb)) = dev().as_ref().and_then(|c| Some((c.mac()?, matches!(c, Card::Usb(_))))) else { return };
        let port = || Box::new(WifiPort(if usb { "ar9271" } else { "wifi" }, mac));
        match self.iface {
            Some(_) if self.up && same => {}
            Some(i) => nic::replace(i, port()),
            None => self.iface = Some(nic::add(port())),
        }
        self.up = true;
    }

    /// Niente rete: la scheda resta nel registro senza indirizzo.
    fn out(&mut self) {
        self.linked = false;
        if let Some(i) = self.iface.filter(|_| core::mem::take(&mut self.up)) {
            nic::gone(i);
        }
    }

    fn retry(&mut self, us: u64) {
        (self.tries, self.wrong, self.at) = (0, 0, now_us() + us);
    }
}

/// Dal ciclo principale: un giro al lavoro in corso, o il prossimo in fila. Senza richieste si ritrova la rete
/// scelta, se il collegamento è caduto o la radio è tornata.
pub fn tick() {
    let (j, h) = (jobs(), home());
    if LOST.swap(false, Ordering::Relaxed) {
        puts(&format!("[wifi] {}: collegamento caduto\n", who()));
        h.linked = false;
        h.retry(0);
    }
    if j.now.is_some() {
        j.turn();
    } else if let Some((id, job)) = j.line.pop_front() {
        j.begin(id, job);
    } else if !h.off && !h.linked && !h.ssid.is_empty() && h.wrong < WRONG && now_us() >= h.at && dev().is_some() {
        j.begin(0, Job::Back);
    }
}

/// Chi sta per aspettare la rete dalla scheda `n` fermando il ciclo principale: se la radio è a metà di un
/// lavoro prima lo finisce, o aspetterebbe per niente.
pub fn settle(n: usize) {
    if home().iface == Some(n) {
        while !jobs().turn() {}
    }
}

/// Accende la chiavetta trovata da `usbhid.rs`, in secondo piano. Se ne usa una: le altre si spengono.
pub fn start(host: usize, d: Dev, cfg: &[u8]) {
    if let Some(c) = dev() {
        crate::usbhid::hc(host, |hc| hc.disable(d));
        return puts(&format!("[wifi] un'altra radio è già accesa ({})\n", c.who()));
    }
    puts(&format!("[wifi] AR9271 alla porta {}\n", d.path));
    match Ar9271::open(host, d, cfg) {
        Ok(a) => up(Card::Usb(Box::new(a))),
        Err(e) => puts(&format!("[wifi] AR9271 ferma: {}\n", e)),
    }
}

fn up(c: Card) {
    nic::locked(|| *dev() = Some(c));
    jobs().line.push_front((0, Job::Up));
}

/// Cerca la prima scheda PCI e l'accende in secondo piano, se non c'è già una chiavetta. All'avvio, prima che
/// partano gli altri core.
pub fn init() {
    let mut found = None;
    pci::scan(|d| {
        let id = (pci::read(d.bus, d.dev, d.func, 0) >> 16) as u16;
        if found.is_none() {
            found = driver((d.vendor, id)).map(|open| (d, id, open));
        }
    });
    let Some((d, id, open)) = found else { return };
    if dev().is_some() {
        return puts(&format!("[wifi] {:04x}:{:04x} spenta: si usa la chiavetta\n", d.vendor, id));
    }
    puts(&format!("[wifi] {:04x}:{:04x}: scheda mai provata su hardware vero\n", d.vendor, id));
    // Niente interrupt: si interroga.
    let cmd = pci::read(d.bus, d.dev, d.func, 4);
    pci::write(d.bus, d.dev, d.func, 4, cmd & 0xffff | 1 << 10);
    match open(d, id) {
        Ok(boot) => up(Card::Pci(Pci { at: d, boot: Some(boot), card: None, on: false })),
        Err(e) => puts(&format!("[wifi] scheda ferma: {}\n", e)),
    }
}

/// Via la radio in uso, col lavoro a metà.
fn take() -> Option<Card> {
    jobs().cut();
    let c = nic::locked(|| dev().take());
    LOST.store(false, Ordering::Relaxed);
    home().out();
    c
}

/// Il dispositivo USB `id` (`usbradio::Radio::id`) non c'è più; `asleep`: c'è ancora, ma il sistema si sospende.
pub fn stop(hc: &mut Hc, id: usize, asleep: bool) {
    if !matches!(dev(), Some(Card::Usb(a)) if a.usb.id() == id) {
        return;
    }
    if let Some(Card::Usb(mut a)) = take() {
        if asleep {
            haiku_wifi::attendi(a.reboot());
        }
        a.usb.close(hc);
    }
}

/// La scheda PCI spenta per S3, coi suoi indirizzi (le sei BAR).
static mut ASLEEP: Option<(pci::Dev, [u32; 6])> = None;

/// Prima di S3 la scheda PCI si ferma: al risveglio non ricorderebbe niente.
pub fn sleep() {
    if !matches!(dev(), Some(Card::Pci(_))) {
        return;
    }
    if let Some(Card::Pci(p)) = take() {
        let d = p.at;
        quiet(d);
        let bars = core::array::from_fn(|n| pci::read(d.bus, d.dev, d.func, 0x10 + 4 * n as u8));
        // SAFETY: solo dal core 0.
        unsafe { *core::ptr::addr_of_mut!(ASLEEP) = Some((d, bars)) };
    }
}

/// Dopo S3 la scheda riparte da capo, e la rete scelta torna da sola.
pub fn wake() {
    // SAFETY: come sopra.
    let Some((d, bars)) = (unsafe { (*core::ptr::addr_of_mut!(ASLEEP)).take() }) else { return };
    for (n, b) in bars.into_iter().enumerate() {
        pci::write(d.bus, d.dev, d.func, 0x10 + 4 * n as u8, b);
    }
    init();
}

/// Prima di riavviare il computer: la chiavetta resta alimentata, la scheda smette di scrivere in memoria.
pub fn halt() {
    // Senza il lock della rete: si riavvia anche da un guasto, con chissà chi che lo tiene.
    BUSY.store(true, Ordering::SeqCst);
    match dev() {
        Some(Card::Usb(a)) => haiku_wifi::attendi(a.reboot()),
        Some(Card::Pci(p)) => quiet(p.at),
        None => {}
    }
}

/// La radio per la scrivania (`haiku_desk::wifi`).
pub static HOOKS: haiku_desk::wifi::Radio = haiku_desk::wifi::Radio { chiedi, esito, ricorda, stato };

fn chiedi(l: Lavoro) -> u32 {
    jobs().ask(match l {
        Lavoro::Cerca => Job::Scan,
        Lavoro::Collega { nome, password } => Job::Join { ssid: nome.into_bytes(), password: password.into_bytes() },
        Lavoro::Scollega => {
            // Vale anche senza radio: al ritorno non ci si ricollega.
            let h = home();
            (h.ssid, h.password) = (Vec::new(), Vec::new());
            Job::Leave
        }
        Lavoro::Accendi(on) => {
            let h = home();
            h.off = !on;
            h.retry(0);
            if on {
                return 0;
            }
            Job::Off
        }
    })
}

/// L'esito del lavoro `id`, una volta sola; `None` se è in fila o in corso.
fn esito(id: u32) -> Option<Esito> {
    let j = jobs();
    if j.line.iter().any(|x| x.0 == id) || j.now.as_ref().is_some_and(|x| x.0 == id) {
        return None;
    }
    let k = j.done.iter().position(|x| x.0 == id);
    Some(k.and_then(|k| j.done.remove(k)).map_or(Err("interrotto"), |x| x.1))
}

/// La rete scelta prima di spegnere: ci si collega appena la radio è pronta. Una già scelta resta.
fn ricorda(nome: &str, password: &str) {
    let h = home();
    if h.ssid.is_empty() {
        (h.ssid, h.password, h.channel) = (nome.as_bytes().to_vec(), password.as_bytes().to_vec(), 0);
        h.retry(0);
        puts("[ok] wifi: cerco la rete dell'ultima volta\n");
    }
}

fn stato() -> Option<Stato> {
    let h = home();
    (dev().is_some() && !h.ssid.is_empty()).then(|| Stato { rete: name(&h.ssid).into(), collegata: h.linked, smesso: h.wrong >= WRONG })
}

/// Reti viste, dalla più forte.
fn list<const N: usize>(nets: &Scan<N>) -> Vec<Rete> {
    let mut v: Vec<_> = nets
        .iter()
        .filter(|b| !b.ssid().is_empty())
        .map(|b| Rete {
            nome: name(b.ssid()).into(),
            canale: b.channel,
            segnale: b.rssi,
            protetta: !matches!(b.security, Security::Open),
            ok: !matches!(b.security, Security::Other),
        })
        .collect();
    v.sort_by(|x, y| y.segnale.cmp(&x.segnale));
    v
}

/// Per `prova-s3`, che gira prima del ciclo principale: finisce l'accensione; `scan`: poi lascia una scansione
/// a metà, e ci si addormenta così.
#[cfg(all(feature = "radio-test", feature = "prova-s3"))]
pub fn test_s3(scan: bool) {
    while !jobs().line.is_empty() || jobs().now.is_some() {
        tick();
    }
    if scan && dev().is_some() {
        jobs().ask(Job::Scan);
        let t = now_us();
        while now_us() - t < 300_000 {
            tick();
        }
        puts(if jobs().now.is_some() { "[ok] wifi: si dorme durante una scansione\n" } else { "[ERRORE] wifi: scansione non in corso\n" });
    }
}

/// Prova in QEMU (`radio-test`, scripts/test-usb-radio.sh): tre reti (aperta, WPA2, WPA3), da ognuna 2 MB; poi
/// una caduta decisa dall'AP, lo stacco durante una scansione, il ritorno e la rete ricordata al riavvio. Gira
/// dal ciclo della scrivania, che intanto va avanti: si misura il giro più lungo.
pub fn test() {
    const NETS: [(&str, &str); 3] = [("Casa", ""), ("Officina", "segreta99"), ("Studio", "segreta99")];
    /// Passo, lavoro chiesto, da quando, ritorni già visti.
    static mut AT: (usize, u32, u64, u32) = (0, 0, 0, 0);
    // SAFETY: solo dal ciclo della scrivania.
    let at = unsafe { &mut *core::ptr::addr_of_mut!(AT) };
    let h = home();
    let fetch = |what: &str| {
        settle(home().iface.unwrap_or(usize::MAX));
        let t = now_us();
        let n = crate::netio::fetch_test(home().iface.unwrap_or(usize::MAX), [10, 0, 2, 2], 8098);
        puts(&format!("[ok] prova wifi {what}: {n} byte giusti in {} ms\n", (now_us() - t) / 1000));
    };
    let leased = h.linked && h.iface.is_some_and(|i| nic::with(i, |x| x.link.lease.is_some()).unwrap_or(false));
    // L'esito del lavoro chiesto, quando c'è.
    let mut r = None;
    if at.1 != 0 {
        r = haiku_desk::wifi::esito(at.1);
        if r.is_none() {
            return;
        }
        at.1 = 0;
    }
    let net = |k: usize| Rete { nome: NETS[k].0.into(), canale: 0, segnale: 0, protetta: k > 0, ok: true };
    let join = |k: usize, pw: &str| haiku_desk::wifi::collega(&net(k), pw, 0).unwrap_or(0);
    // Passi 3..=11, tre per rete: collegarsi, 2 MB, scansione da collegati e altri 2 MB.
    match (at.0, r) {
        (0, _) if haiku_desk::wifi::scelta().is_some() => at.0 = 20,
        (0, _) if dev().is_some() => {
            puts(&match fibra::selftest() {
                Some(n) => format!("[ok] prova wifi: fibra, {n} pause\n"),
                None => "[ERRORE] prova wifi: fibra\n".into(),
            });
            *at = (1, haiku_desk::wifi::cerca(), now_us(), 0)
        }
        (1, Some(Ok(v))) => {
            for r in v {
                puts(&format!("[ok] prova wifi: {} canale {}\n", r.nome, r.canale));
            }
            *at = (2, join(1, "sbagliata"), now_us(), 0);
        }
        (2, Some(r)) if r.is_err() => {
            puts(&format!("[ok] prova wifi: password sbagliata {:?}\n", r.err()));
            *at = (3, join(0, ""), now_us(), 0);
        }
        (3..=11, Some(r)) if at.0 % 3 == 0 => {
            let k = at.0 / 3 - 1;
            puts(&format!("[ok] prova wifi: {} {:?} in {} ms\n", NETS[k].0, r.map(|_| ()), (now_us() - at.2) / 1000));
            at.0 += 1;
        }
        (4..=11, None) if at.0 % 3 == 1 && leased => {
            fetch(NETS[at.0 / 3 - 1].0);
            (at.0, at.1) = (at.0 + 1, haiku_desk::wifi::cerca());
        }
        (5..=11, Some(r)) => {
            let k = at.0 / 3 - 1;
            let here = r.is_ok_and(|v| v.iter().any(|r| r.nome == NETS[k].0)) && stato().is_some_and(|s| s.collegata && s.rete == NETS[k].0);
            fetch(if here { "dopo una scansione" } else { "SBAGLIATO" });
            *at = if k < 2 { (at.0 + 1, join(k + 1, NETS[k + 1].1), now_us(), 0) } else { (12, 0, 0, h.back) };
        }
        (12, _) if leased && h.back > at.3 => {
            fetch("dopo una caduta");
            for v in nic::fusion().iter().filter(|v| v.name == "ar9271") {
                puts(&format!("[ok] prova wifi: nella rete unica {:?} sana {}\n", v.medium, v.healthy));
            }
            *at = (13, haiku_desk::wifi::cerca(), 0, 0);
        }
        // Una scansione dopo l'altra finché non la si stacca.
        (13, Some(Ok(_))) => at.1 = haiku_desk::wifi::cerca(),
        (13, Some(Err(e))) => {
            puts(&format!("[ok] prova wifi: staccata durante una scansione: {e}\n"));
            *at = (14, 0, 0, h.back);
        }
        (14, _) if leased && h.back > at.3 => {
            fetch("dopo lo stacco");
            haiku_desk::wifi::accendi(false);
            // Con un ricollegamento in fila la radio ci avrebbe già riprovato.
            *at = (15, haiku_desk::wifi::cerca(), now_us(), h.back);
        }
        (15, r) if r.is_some() || now_us() - at.2 > 5_000_000 => {
            if let Some(r) = r {
                puts(&format!("[ok] prova wifi: da spento {:?}, collegata {}, indirizzo {}\n", r.err(), h.linked, leased));
                return;
            }
            puts(&format!("[ok] prova wifi: spento per 5 s, ritorni {}\n", h.back - at.3));
            haiku_desk::wifi::accendi(true);
            *at = (16, 0, 0, h.back);
        }
        (16, _) if leased && h.back > at.3 => {
            fetch("riacceso");
            puts(&format!("[ok] prova wifi: scrivania ferma al più {} ms alla volta\n", jobs().worst.div_ceil(1000)));
            *at = (17, 0, 0, 0);
        }
        (20, _) if leased => {
            fetch("dopo il riavvio");
            at.0 = 21;
        }
        _ => {}
    }
}
