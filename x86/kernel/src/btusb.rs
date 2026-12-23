//! Controller Bluetooth USB (classe E0/01/01) su xHCI: comandi HCI con richieste di controllo, eventi dalla
//! pipe interrupt IN, dati ACL sulle pipe bulk. L'avvio è `haiku_bt::Init`, tutto il resto (ricerca,
//! abbinamento, tastiere, mouse, gamepad, cuffie) `haiku_bt::host::Host`: qui si spostano byte; le cuffie
//! diventano una scheda audio (`btsnd.rs`). Lavora in secondo piano
//! (`tick`, dal ciclo principale) e non aspetta mai. I dispositivi abbinati restano in `Home` anche senza
//! controller.
//! Mai provato su un controller vero (QEMU non ne emula). Chi vuole una patch del produttore (Intel,
//! Realtek) parte senza: risponde ai comandi base.

use alloc::{collections::VecDeque, format, string::String, sync::Arc, vec::Vec};
use core::sync::atomic::Ordering::Relaxed;
use core::ptr::copy_nonoverlapping;

use haiku_bt::host::{Bond, Host, Near, Out, Step, What};
use haiku_bt::input::Input;
use haiku_bt::{Init, USB_CLASS, USB_CMD};
use haiku_desk::bluetooth::{Cosa, Dispositivo, Passo, Stato};

use crate::blkdev::Dma;
use crate::console::puts;
use crate::timer::now_us;
use crate::usbradio::Radio;
use crate::xhci::{Dev, Hc, Ring};

/// Ricezioni in volo per pipe. Ognuna è di un pacchetto USB: uno pieno non aspetta il successivo.
const N_IN: usize = 8;
const SLOT: usize = 512;
/// Invii in volo, e quanto è lungo ognuno al massimo: col suono ne partono decine al secondo.
const N_OUT: usize = 4;
const OUT: usize = 2048;
/// TRB per anello, come `Ring`.
const RING: usize = 256;
/// Il controller risponde a ogni comando dell'avvio entro tanto.
const START_US: u64 = 3_000_000;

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
        let mut i = Inlet { ring, ep, mps: mps.min(SLOT), at, trb: [0; N_IN], next: 0, acc: Vec::new() };
        i.trb = core::array::from_fn(|k| usb.push(&mut i.ring, ep, at + (k * SLOT) as u64, i.mps));
        i
    }

    /// Il prossimo messaggio intero: intestazione di `head` byte che ne dice la lunghezza (`len`).
    fn take(&mut self, usb: &mut Radio, head: usize, len: fn(&[u8]) -> usize) -> Option<Vec<u8>> {
        loop {
            if self.acc.len() >= head {
                let n = head + len(&self.acc);
                if self.acc.len() >= n {
                    let rest = self.acc.split_off(n);
                    return Some(core::mem::replace(&mut self.acc, rest));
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

pub struct BtUsb {
    usb: Radio,
    events: Inlet,
    data: Inlet,
    out: Ring,
    out_ep: u8,
    /// Invii in volo, in ordine; il prossimo posto libero.
    flying: VecDeque<(u64, usize)>,
    out_at: u64,
    out_next: usize,
    /// Le cuffie collegate, come scheda audio.
    sound: Option<([u8; 6], Arc<crate::btsnd::Wire>)>,
    _rings: Dma,
    _bufs: Dma,
    init: Init,
    host: Option<Host>,
    /// Avvio: entro quando la prossima risposta. Conta dal primo giro (0) e riparte a ogni risposta: i primi
    /// giri della scrivania possono durare secondi.
    end: u64,
}

/// Le tre pipe: indirizzo, tipo xHCI, pacchetto, intervallo.
type Pipes = [(u8, u32, u32, u8); 3];

/// Eventi, dati in arrivo e dati in partenza, se il dispositivo è un controller Bluetooth (classe sul
/// dispositivo o sull'interfaccia 0). Le pipe della voce, su un'altra interfaccia, non servono.
fn pipes(dev_class: (u8, u8, u8), cfg: &[u8]) -> Option<Pipes> {
    let (mut bt, mut first, mut p, mut i) = (dev_class == USB_CLASS, false, [None; 3], 0);
    while i + 2 <= cfg.len() {
        let len = cfg[i] as usize;
        let x = cfg.get(i..i + len).filter(|_| len >= 2)?;
        match x[1] {
            4 if len >= 9 => {
                first = x[2] == 0 && x[3] == 0;
                bt |= first && (x[5], x[6], x[7]) == USB_CLASS;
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
pub fn is(dev_class: (u8, u8, u8), cfg: &[u8]) -> bool {
    pipes(dev_class, cfg).is_some()
}

impl BtUsb {
    fn open(host: usize, d: Dev, cfg: &[u8]) -> Result<BtUsb, &'static str> {
        // La classe l'ha già guardata chi l'ha trovato.
        let parts = pipes(USB_CLASS, cfg).and_then(|p| Some((p, Dma::new(2)?, Dma::new(2)?)));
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
        let mut b = BtUsb { usb, events, data, out: Ring::new(at(2) as usize), out_ep: p[2].0, flying: VecDeque::new(), out_at, out_next: 0, sound: None, _rings: rings, _bufs: bufs, init: Init::default(), host: None, end: 0 };
        let mut c = [0; 256];
        let n = b.init.start(&mut c).unwrap_or(0);
        if b.command(&c[..n]).is_none() {
            b.usb.shut();
            return Err("comando rifiutato via USB");
        }
        Ok(b)
    }

    fn command(&mut self, c: &[u8]) -> Option<()> {
        self.usb.control(USB_CMD.0, USB_CMD.1, 0, c)
    }

    /// Quello che è arrivato e quello che c'è da mandare. `Err`: non risponde più.
    fn turn(&mut self) -> Result<(), &'static str> {
        const DEAD: &str = "non risponde più";
        if self.end == 0 {
            self.end = now_us() + START_US;
        }
        while let Some(e) = self.events.take(&mut self.usb, 2, |h| h[1] as usize) {
            if let Some(h) = &mut self.host {
                h.event(&e);
                continue;
            }
            self.end = now_us() + START_US;
            let mut c = [0; 256];
            match self.init.receive(&e, &mut c) {
                Ok(Some(n)) => self.command(&c[..n]).ok_or("comando rifiutato via USB")?,
                Ok(None) if self.init.done() => {
                    let (i, h) = (&self.init, home());
                    let a = i.addr;
                    puts(&format!(
                        "[ok] bluetooth: {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}, HCI {}, produttore {}{}\n",
                        a[5], a[4], a[3], a[2], a[1], a[0], i.version, i.manufacturer, if i.le { "" } else { ", senza LE" }
                    ));
                    let mut i = core::mem::take(&mut self.init);
                    i.acl.0 = i.acl.0.min(OUT as u16 - 4);
                    i.le_acl = i.le_acl.map(|a| (a.0.min(OUT as u16 - 4), a.1));
                    let mut x = Host::new(&i, crate::rng::bytes32, h.bonds.clone());
                    x.power(!h.off);
                    self.host = Some(x);
                }
                Ok(None) => {}
                Err(_) => return Err("il controller ha rifiutato l'avvio"),
            }
        }
        let Some(h) = &mut self.host else {
            return if self.usb.dead() || now_us() > self.end { Err("nessuna risposta all'avvio") } else { Ok(()) };
        };
        while let Some(m) = self.data.take(&mut self.usb, 4, |h| u16::from_le_bytes([h[2], h[3]]) as usize) {
            h.acl(&m);
        }
        h.tick(now_us() / 1000);
        // Le cuffie appena pronte diventano una scheda; quelle che se ne vanno la staccano.
        let now = h.speaker().map(|b| (b.addr, b.name.clone()));
        if self.sound.as_ref().map(|s| s.0) != now.as_ref().map(|n| n.0) {
            if let Some((_, w)) = self.sound.take() {
                w.here.store(false, Relaxed);
            }
            self.sound = now.map(|(a, n)| (a, crate::btsnd::plug(if n.is_empty() { "Bluetooth" } else { &n })));
        }
        if let Some((_, w)) = &self.sound {
            h.play(w.open.load(Relaxed));
            let mut b = [0; 2048];
            while !w.pipe.is_empty() {
                let n = w.pipe.read(&mut b);
                let pcm: Vec<i16> = b[..n].chunks_exact(2).map(|x| i16::from_le_bytes([x[0], x[1]])).collect();
                h.sound(&pcm);
            }
        } else {
            h.play(false);
        }
        loop {
            while self.flying.front().is_some_and(|&(t, n)| self.usb.poll(t, n).is_some()) {
                self.flying.pop_front();
            }
            if self.flying.len() == N_OUT || self.usb.dead() || h.dead() {
                break;
            }
            match h.out() {
                Some(Out::Command(c)) => self.usb.control(USB_CMD.0, USB_CMD.1, 0, &c).ok_or(DEAD)?,
                Some(Out::Data(d)) => {
                    let (n, at) = (d.len().min(OUT), self.out_at + (self.out_next * OUT) as u64);
                    // SAFETY: meno di `N_OUT` invii in volo, in ordine: questo posto (gli ultimi 8 KB) è libero.
                    unsafe { copy_nonoverlapping(d.as_ptr(), at as *mut u8, n) };
                    self.flying.push_back((self.usb.push(&mut self.out, self.out_ep, at, n), n));
                    self.out_next = (self.out_next + 1) % N_OUT;
                }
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
        if h.changed() {
            let m = home();
            (m.bonds, m.dirty) = (h.bonds().to_vec(), true);
        }
        if self.usb.dead() || h.dead() { Err(DEAD) } else { Ok(()) }
    }
}

/// Ciò che resta senza controller: abbinati, interruttore, se le chiavi sono da salvare.
struct Home {
    bonds: Vec<Bond>,
    off: bool,
    dirty: bool,
    /// Il controller se n'è andato: chi teneva giù un tasto non può più dire di averlo alzato.
    lift: bool,
}

static mut DEV: Option<BtUsb> = None;
static mut HOME: Home = Home { bonds: Vec::new(), off: false, dirty: false, lift: false };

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

/// Avvia il controller Bluetooth trovato da `usbhid.rs`. Ne serve uno: gli altri si spengono.
pub fn start(host: usize, d: Dev, cfg: &[u8]) {
    if dev().is_some() {
        crate::usbhid::hc(host, |hc| hc.disable(d));
        return puts("[bt] un altro controller è già acceso\n");
    }
    match BtUsb::open(host, d, cfg) {
        Ok(b) => *dev() = Some(b),
        Err(e) => puts(&format!("[bt] controller USB: {}\n", e)),
    }
}

impl Drop for BtUsb {
    /// La scheda audio non resta senza radio.
    fn drop(&mut self) {
        if let Some((_, w)) = &self.sound {
            w.here.store(false, Relaxed);
        }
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
    let Some(b) = dev() else { return };
    if let Err(e) = b.turn() {
        puts(&format!("[bt] controller USB: {}\n", e));
        home().lift = b.host.is_some();
        b.usb.shut();
        *dev() = None;
    }
}

/// Il dispositivo `id` (`Radio::id`) non c'è più, o il sistema si sospende.
pub fn stop(hc: &mut Hc, id: usize) {
    if let Some(mut b) = dev().take_if(|b| b.usb.id() == id) {
        b.usb.close(hc);
        home().lift = b.host.is_some();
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
        What::Gamepad => Cosa::Gamepad,
        What::Audio => Cosa::Audio,
        What::Other => Cosa::Altro,
    }
}

fn stato() -> Option<Stato> {
    let h = host()?;
    let near = |n: &Near| Dispositivo { id: n.addr, nome: n.name.clone(), cosa: what(n.what), collegato: false, batteria: None, da_rifare: false };
    // Chi non sappiamo usare si mostra solo se ha un nome, e dopo gli altri.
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
        vicini: ours.into_iter().chain(rest.into_iter().filter(|n| !n.name.is_empty())).map(near).collect(),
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
/// tastiera col numero, un mouse del modo vecchio, una tastiera e delle cuffie classiche, ci suona un la, spegne
/// e riaccende. Se ci sono già abbinati (secondo
/// avvio) aspetta che tornino.
pub fn test() {
    use haiku_desk::bluetooth as b;
    /// Passo, da quando, ultimo numero detto.
    static mut AT: (usize, u64, u32) = (0, 0, u32::MAX);
    const NAMES: [&str; 4] = ["Tastiera finta", "Mouse finto", "Tastiera classica", "Cuffie"];
    /// Quanti abbinati, e il suono con a che campione è.
    static mut DONE: usize = 0;
    static mut TONE: Option<(crate::snd::Out, usize)> = None;
    // SAFETY: solo dal ciclo della scrivania.
    let (at, done, tone) = unsafe { (&mut *core::ptr::addr_of_mut!(AT), &mut *core::ptr::addr_of_mut!(DONE), &mut *core::ptr::addr_of_mut!(TONE)) };
    let Some(s) = b::stato() else { return };
    let all = s.abbinati.len() == 4 && s.abbinati.iter().all(|d| d.collegato);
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
                *done += 1;
                NAMES.get(*done).map_or(3, |n| pair(n).map_or(99, |_| 2))
            }
            Some((n, Passo::Fallito(e))) => {
                puts(&format!("[ERRORE] bt {n}: {e}\n"));
                99
            }
            _ => at.0,
        },
        // Prima la scrivania salva cache e chiavi, e per un decimo di secondo non dà suono a nessuno.
        3 if all && now_us() - at.1 > 2_000_000 => {
            // Un la dalle cuffie, che nel frattempo premono i loro tasti.
            let (out, n) = tone.get_or_insert_with(|| (crate::snd::Out::new().expect("scheda delle cuffie"), 0));
            let hz = crate::snd::RATE as usize;
            out.stock();
            out.pump(false, |b| {
                for s in b.chunks_exact_mut(2) {
                    let x = (*n * 440 * 4 % (hz * 4)) as i32 - 2 * hz as i32;
                    // Triangolo: basta per riconoscerlo.
                    s.fill(((x.abs() - hz as i32) * 8000 / hz as i32) as i16);
                    *n += 1;
                }
            });
            if now_us() - at.1 > 5_000_000 {
                *tone = None;
                4
            } else {
                3
            }
        }
        // Il motore tiene la porta aperta qualche secondo, poi il suono si ferma.
        4 if all && now_us() - at.1 > 5_000_000 => {
            let v: Vec<String> = s.abbinati.iter().map(|d| format!("{} {} {:?}", d.nome, d.cosa.nome(), d.batteria)).collect();
            puts(&format!("[bt] prova collegati: {}\n", v.join(", ")));
            b::accendi(false);
            5
        }
        5 if now_us() - at.1 > 3_000_000 => {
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
            99
        }
        n => n,
    };
    if next != at.0 {
        (at.0, at.1) = (next, now_us());
    }
}
