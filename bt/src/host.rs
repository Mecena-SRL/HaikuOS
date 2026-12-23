//! Dispositivi Bluetooth sopra un controller acceso (`Init`): ricerca, abbinamento, uso e ritorno da soli degli
//! abbinati. LE qui (SMP, GATT, HID over GATT); classici in `classic` (tastiere, mouse, gamepad, cuffie e casse). Il driver passa eventi (`event`) e dati
//! (`acl`), chiama `tick` e manda ciò che dà `out`; la scrivania usa `search`, `pair`, `answer`, `forget`.
//!
//! La radio fa una cosa alla volta (`Air`): `steer` la porta da quella che fa a quella che serve. Ogni
//! collegamento ha una procedura `async` sua (`Link::run`) che si legge dall'alto in basso.
//!
//! Fuori: microfono delle cuffie, LE Audio, codec diversi da SBC, file, rete e porte seriali.
use alloc::{boxed::Box, collections::VecDeque, format, rc::Rc, string::String, vec, vec::Vec};
use core::cell::RefCell;
use core::convert::Infallible;
use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};

use crate::input::{Input, Inputs, Map};
use crate::smp::{self, rev, Pair};
use crate::*;

mod classic;
mod sdp;

const ATT: u16 = 4;
const SIGNAL: u16 = 5;
const SMP: u16 = 6;
/// Misura massima di un messaggio ATT che accettiamo.
const MTU: u16 = 247;
/// Un comando senza risposta per tanto: il controller è fermo.
const CMD_MS: u64 = 5_000;
/// Ricerca: prima LE, poi i classici (`INQUIRY` unità da 1,28 s).
const SEARCH_MS: u64 = 6_000;
const INQUIRY: u8 = 4;
const CONNECT_MS: u64 = 15_000;
/// Tempo per una risposta, e per una persona.
const REPLY_MS: u64 = 30_000;
const PERSON_MS: u64 = 60_000;
/// Dispositivi vicini e abbinati tenuti a mente.
const NEAR: usize = 32;
const BONDS: usize = 16;

/// Perché non è andata, da mostrare.
type Why = &'static str;
const LOST: Why = "si è scollegato";
const SILENT: Why = "non risponde";
const STRANGE: Why = "ha risposto in modo sbagliato";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum What {
    Keyboard,
    Mouse,
    /// Tastiera, mouse o altro HID: si sa collegandosi.
    Input,
    /// Niente che sappiamo usare.
    #[default]
    Other,
    Gamepad,
    /// Cuffie, casse, impianti d'auto.
    Audio,
}

/// `Bond::kind` di un classico: 0 e 1 sono i tipi d'indirizzo LE.
const CLASSIC: u8 = 2;

/// Un dispositivo vicino.
#[derive(Clone, Debug, PartialEq)]
pub struct Near {
    pub addr: [u8; 6],
    pub kind: u8,
    pub le: bool,
    pub name: String,
    pub what: What,
    pub rssi: i8,
}

/// Un dispositivo abbinato: il suo indirizzo vero e le chiavi (dal byte basso, come in aria).
#[derive(Clone, PartialEq)]
pub struct Bond {
    pub addr: [u8; 6],
    pub kind: u8,
    pub name: String,
    pub what: What,
    /// `rand` (8), `ediv` (2) e chiave (16): come li vuole il comando di cifratura. Un classico ha solo la chiave.
    key: [u8; 26],
    irk: Option<[u8; 16]>,
    /// Classico: il descrittore HID, che al ritorno non si chiede più.
    map: Vec<u8>,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex<const N: usize>(s: &str) -> Option<[u8; N]> {
    let mut o = [0; N];
    (s.len() == 2 * N && s.is_ascii()).then_some(())?;
    for (i, b) in o.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(o)
}

impl Bond {
    /// Una riga per il file: indirizzo, tipo, cosa è, chiavi, nome, descrittore.
    pub fn line(&self) -> String {
        let l = format!("{}\t{}\t{}\t{}\t{}\t{}", hex(&rev(self.addr)), self.kind, self.what as u8, hex(&self.key), self.irk.map_or(String::from("-"), |k| hex(&k)), self.name);
        if self.map.is_empty() { l } else { l + "\t" + &hex(&self.map) }
    }

    /// Si parla LE (se no è un classico).
    pub fn le(&self) -> bool {
        self.kind != CLASSIC
    }

    pub fn parse(l: &str) -> Option<Bond> {
        let mut f = l.split('\t');
        Some(Bond {
            addr: rev(unhex(f.next()?)?),
            kind: f.next()?.parse().ok().filter(|k| *k <= CLASSIC)?,
            what: match f.next()? {
                "0" => What::Keyboard,
                "1" => What::Mouse,
                "2" => What::Input,
                "4" => What::Gamepad,
                "5" => What::Audio,
                _ => return None,
            },
            key: unhex(f.next()?)?,
            irk: match f.next()? {
                "-" => None,
                k => Some(unhex(k)?),
            },
            name: clean(f.next()?.as_bytes()),
            map: match f.next() {
                Some(m) if m.is_ascii() && m.len() % 2 == 0 && m.len() <= 8192 => m.as_bytes().chunks(2).map(|x| u8::from_str_radix(core::str::from_utf8(x).ok()?, 16).ok()).collect::<Option<_>>()?,
                Some(_) => return None,
                None => Vec::new(),
            },
        })
    }

    /// Chi annuncia da `addr` è lui? Molti cambiano indirizzo ogni pochi minuti: lo dice la chiave `irk`.
    fn is(&self, kind: u8, addr: &[u8; 6]) -> bool {
        let same = (kind, addr) == (self.kind, &self.addr);
        same || kind == 1 && addr[5] >> 6 == 1 && self.irk.is_some_and(|k| smp::ah(&rev(k), [addr[5], addr[4], addr[3]]) == [addr[2], addr[1], addr[0]])
    }
}

/// Un nome che arriva dall'aria: corto e senza caratteri di controllo.
fn clean(b: &[u8]) -> String {
    let s = String::from_utf8_lossy(b);
    let s: String = s.chars().filter(|c| !c.is_control()).take(48).collect();
    s.trim().into()
}

/// A che punto è l'abbinamento.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Connecting,
    Working,
    /// Scrivere questo numero sulla tastiera, poi Invio.
    Type(u32),
    /// Sull'altro schermo c'è lo stesso numero? Si risponde con `answer`.
    Compare(u32),
    Done,
    Failed(Why),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pairing {
    pub addr: [u8; 6],
    pub name: String,
    pub step: Step,
}

/// Cosa manda il driver.
#[derive(Debug, PartialEq)]
pub enum Out {
    Command(Vec<u8>),
    Data(Vec<u8>),
}

/// Ciò che la procedura di un collegamento e `Host` si passano.
#[derive(Default)]
struct Shared {
    now: u64,
    /// Messaggi ATT e SMP ricevuti, e a parte le notifiche (chi, dati).
    inbox: VecDeque<(u16, Vec<u8>)>,
    notes: VecDeque<(u16, Vec<u8>)>,
    /// Messaggi L2CAP da mandare: canale e dati.
    out: VecDeque<(u16, Vec<u8>)>,
    /// Cifratura chiesta, e com'è andata.
    key: Option<[u8; 26]>,
    crypt: Option<u8>,
    step: Option<Step>,
    answer: Option<bool>,
    input: Vec<Input>,
    inputs: Inputs,
    /// Luci della tastiera volute.
    leds: u8,
    /// Comandi HCI da mandare.
    cmds: Vec<(u16, Vec<u8>)>,
    classic: classic::State,
    battery: Option<u8>,
    /// Pronto: tastiera o mouse in uso. Un abbinamento nuovo dà anche le chiavi.
    ready: Option<What>,
    bond: Option<Bond>,
}

struct Link {
    addr: [u8; 6],
    kind: u8,
    handle: u16,
    b: RefCell<Shared>,
}

type Task = Pin<Box<dyn Future<Output = Result<Infallible, Why>>>>;

struct Conn {
    handle: u16,
    link: Rc<Link>,
    task: Task,
    /// Indirizzo vero dell'abbinato; per un abbinamento in corso, quello della ricerca.
    who: [u8; 6],
    pairing: bool,
    /// Messaggio in arrivo a pezzi, pacchetti in uscita e dentro il controller.
    part: Vec<u8>,
    out: VecDeque<Vec<u8>>,
    flying: usize,
    /// Si chiude a quest'ora (il tempo di mandare l'ultimo messaggio).
    close: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Air {
    Idle,
    /// Ricerca LE: attiva, o in ascolto degli abbinati.
    Scan(bool),
    Inquiry,
    /// Collegamento a questo indirizzo, LE o no.
    Connect([u8; 6], bool),
    /// Si chiede il nome a un classico che non l'ha detto.
    Ask([u8; 6]),
}

struct Target {
    addr: [u8; 6],
    kind: u8,
    who: [u8; 6],
    pairing: bool,
    until: u64,
}

pub struct Host {
    me: [u8; 6],
    rnd: fn() -> [u8; 32],
    /// Posti per i dati nel controller, classici e LE: misura e quanti liberi. `shared`: tutti nel primo.
    acl: [(usize, usize); 2],
    shared: bool,
    now: u64,
    on: bool,
    dead: bool,
    cmds: VecDeque<Vec<u8>>,
    /// Comando in attesa di risposta, e da quando.
    busy: Option<(u16, u64)>,
    air: Air,
    /// Un `Connect` da annullare aspetta il suo evento.
    cancel: bool,
    /// Prima di quest'ora la radio non cambia lavoro (dopo un rifiuto).
    rest: u64,
    target: Option<Target>,
    conns: Vec<Conn>,
    /// Fine della ricerca LE, poi i classici: `Some(0)`.
    search: Option<u64>,
    pub near: Vec<Near>,
    pub pairing: Option<Pairing>,
    bonds: Vec<Bond>,
    /// Abbinati che hanno perso la chiave: non ci si riprova.
    stale: Vec<[u8; 6]>,
    /// Abbinati lasciati a mano: tornano solo se si chiede.
    away: Vec<[u8; 6]>,
    /// Classici da richiamare: quando, e quante volte ancora.
    recall: Vec<([u8; 6], u64, u8)>,
    /// Si risponde ai classici che chiamano.
    listening: bool,
    leds: u8,
    play: bool,
    sound: classic::Sound,
    dirty: bool,
    pub input: VecDeque<Input>,
}

impl Host {
    pub fn new(i: &Init, rnd: fn() -> [u8; 32], bonds: Vec<Bond>) -> Host {
        let fit = |(len, n): (u16, u16)| if len < 27 || n == 0 { (27, 1) } else { (len as usize, n as usize) };
        let mut h = Host {
            me: i.addr,
            rnd,
            acl: [fit(i.acl), fit(i.le_acl.unwrap_or((0, 0)))],
            shared: i.le_acl.is_none(),
            now: 0,
            on: true,
            dead: false,
            cmds: VecDeque::new(),
            busy: None,
            air: Air::Idle,
            cancel: false,
            rest: 0,
            target: None,
            conns: Vec::new(),
            search: None,
            near: Vec::new(),
            pairing: None,
            bonds,
            stale: Vec::new(),
            away: Vec::new(),
            recall: Vec::new(),
            listening: false,
            leds: 0,
            play: false,
            sound: Default::default(),
            dirty: false,
            input: VecDeque::new(),
        };
        h.call_all();
        h
    }

    /// I classici abbinati si chiamano una volta: molti, accesi prima di noi, aspettano e basta.
    fn call_all(&mut self) {
        self.recall = self.bonds.iter().filter(|b| !b.le() && !self.busy_with(&b.addr)).map(|b| (b.addr, 0, 1)).collect();
    }

    /// Collega subito un abbinato, o lo lascia finché non lo si richiede.
    pub fn connect(&mut self, who: &[u8; 6], on: bool) {
        self.away.retain(|a| a != who);
        self.recall.retain(|r| r.0 != *who);
        if on {
            if self.bonds.iter().any(|b| b.addr == *who && !b.le()) && !self.busy_with(who) {
                self.recall.push((*who, 0, 2));
            }
            return;
        }
        self.away.push(*who);
        self.leave(who);
    }

    fn leave(&mut self, who: &[u8; 6]) {
        let now = self.now;
        self.target.take_if(|t| !t.pairing && t.who == *who);
        self.conns.iter_mut().filter(|c| !c.pairing && c.who == *who).for_each(|c| c.close = Some(now));
    }

    /// Luci delle tastiere: bit 0 Bloc Num, 1 Maiusc, 2 Scorr.
    pub fn leds(&mut self, on: u8) {
        if core::mem::replace(&mut self.leds, on) != on {
            self.conns.iter().for_each(|c| c.link.b.borrow_mut().leds = on);
        }
    }

    /// Il controller non risponde più: va riavviato.
    pub fn dead(&self) -> bool {
        self.dead
    }

    /// La radio è ferma: niente ricerche né collegamenti.
    pub fn quiet(&self) -> bool {
        self.air == Air::Idle && !self.listening && self.conns.is_empty() && self.cmds.is_empty() && self.busy.is_none()
    }

    pub fn bonds(&self) -> &[Bond] {
        &self.bonds
    }

    /// Da qui gli abbinati sono questi: chi non c'è più si lascia.
    pub fn adopt(&mut self, bonds: Vec<Bond>) {
        self.bonds = bonds;
        self.stale.clear();
        self.away.clear();
        self.target.take_if(|t| !t.pairing);
        let (now, bonds) = (self.now, &self.bonds);
        self.conns.iter_mut().filter(|c| !c.pairing && !bonds.iter().any(|b| b.addr == c.who)).for_each(|c| c.close = Some(now));
        self.call_all();
    }

    /// Le chiavi sono cambiate dall'ultima domanda: vanno salvate.
    pub fn changed(&mut self) -> bool {
        core::mem::take(&mut self.dirty)
    }

    /// Un abbinato: collegato e pronto, batteria.
    pub fn state(&self, who: &[u8; 6]) -> (bool, Option<u8>) {
        let c = self.conns.iter().find(|c| c.who == *who && c.close.is_none() && !c.pairing);
        c.map_or((false, None), |c| {
            let b = c.link.b.borrow();
            (b.ready.is_some(), b.battery)
        })
    }

    pub fn stale(&self, who: &[u8; 6]) -> bool {
        self.stale.contains(who)
    }

    /// Cerca, o chiede il nome a chi non l'ha annunciato.
    pub fn searching(&self) -> bool {
        self.search.is_some() || self.on && self.target.is_none() && self.nameless().is_some()
    }

    fn nameless(&self) -> Option<[u8; 6]> {
        self.near.iter().find(|n| !n.le && n.name.is_empty()).map(|n| n.addr)
    }

    /// Accende o spegne: spenta lascia tutti e tace.
    pub fn power(&mut self, on: bool) {
        if on && !self.on {
            self.away.clear();
            self.call_all();
        }
        self.on = on;
        if !on {
            self.recall.clear();
            self.search = None;
            self.near.clear();
            if self.target.as_ref().is_some_and(|t| t.pairing) || self.conns.iter().any(|c| c.pairing) {
                self.fail("il Bluetooth è spento");
            }
            self.target = None;
            let now = self.now;
            self.conns.iter_mut().for_each(|c| c.close = Some(now));
        }
    }

    pub fn search(&mut self) {
        if self.on && self.search.is_none() {
            self.near.clear();
            self.search = Some(self.now + SEARCH_MS);
        }
    }

    pub fn stop_search(&mut self) {
        self.search = None;
    }

    /// Abbina un dispositivo trovato. L'esito è in `pairing`.
    pub fn pair(&mut self, addr: &[u8; 6]) {
        if !self.on || self.target.as_ref().is_some_and(|t| t.pairing) || self.conns.iter().any(|c| c.pairing) {
            return;
        }
        let Some(n) = self.near.iter().find(|n| n.addr == *addr) else { return };
        self.search = None;
        self.pairing = Some(Pairing { addr: *addr, name: n.name.clone(), step: Step::Connecting });
        self.target = Some(Target { addr: *addr, kind: if n.le { n.kind } else { CLASSIC }, who: *addr, pairing: true, until: self.now + CONNECT_MS });
    }

    /// Risposta a `Step::Compare`; `false` in ogni altro momento annulla.
    pub fn answer(&mut self, yes: bool) {
        let Some(p) = &self.pairing else { return };
        match (p.step, yes) {
            (Step::Done | Step::Failed(_), _) => self.pairing = None,
            (Step::Compare(_), _) => self.conns.iter().filter(|c| c.pairing).for_each(|c| c.link.confirm(yes)),
            (_, false) => {
                self.target.take_if(|t| t.pairing);
                let now = self.now;
                self.conns.iter_mut().filter(|c| c.pairing).for_each(|c| {
                    if c.link.kind != CLASSIC {
                        c.link.send(SMP, vec![5, 8]);
                    }
                    c.close = Some(now + 200);
                });
                self.pairing = None;
            }
            _ => {}
        }
    }

    /// Dimentica un abbinato e lo lascia.
    pub fn forget(&mut self, who: &[u8; 6]) {
        let n = self.bonds.len();
        self.bonds.retain(|b| b.addr != *who);
        self.stale.retain(|a| a != who);
        self.dirty |= n != self.bonds.len();
        self.away.retain(|a| a != who);
        self.recall.retain(|r| r.0 != *who);
        self.leave(who);
    }

    fn fail(&mut self, why: Why) {
        if let Some(p) = &mut self.pairing {
            p.step = Step::Failed(why);
        }
    }

    fn ask(&mut self, op: u16, params: &[u8]) {
        let mut c = vec![0; 3 + params.len()];
        command(&mut c, op, params);
        self.cmds.push_back(c);
    }

    /// Un evento HCI.
    pub fn event(&mut self, f: &[u8]) {
        let Some(e) = event(f) else { return };
        match e {
            Event::Complete { op: op::READ_KEY_SIZE, status, ret } => {
                self.busy.take_if(|b| b.0 == op::READ_KEY_SIZE);
                if let [a, b, n, ..] = *ret {
                    let h = u16::from_le_bytes([a, b]) & 0xFFF;
                    // Un controller vecchio non sa dirlo (1): non c'è di meglio.
                    let n = if status == 1 { 16 } else if status == 0 { n } else { 0 };
                    self.conns.iter().filter(|c| c.handle == h).for_each(|c| c.link.b.borrow_mut().classic.size = Some(n));
                } else {
                    self.conns.iter().filter(|c| c.link.kind == CLASSIC).for_each(|c| _ = c.link.b.borrow_mut().classic.size.get_or_insert(16));
                }
            }
            Event::Complete { op, status, .. } | Event::Status { op, status } => {
                if self.busy.is_none_or(|b| b.0 != op) {
                    return;
                }
                self.busy = None;
                if status == 0 {
                    return;
                }
                match op {
                    // Non ha cominciato: ci si riprova fra poco.
                    op::LE_SET_SCAN_ENABLE | op::LE_SET_SCAN_PARAMS if matches!(self.air, Air::Scan(_)) => (self.air, self.rest) = (Air::Idle, self.now + 1000),
                    // Un controller solo LE non ha i classici.
                    op::INQUIRY => (self.air, self.search) = (Air::Idle, None),
                    op::LE_CREATE_CONNECTION | op::CREATE_CONNECTION => self.unreached(),
                    op::NAME_REQUEST => self.air = Air::Idle,
                    op::LE_START_ENCRYPTION => self.conns.iter().for_each(|c| {
                        // Un collegamento solo può aver chiesto e non aver ancora saputo.
                        let mut b = c.link.b.borrow_mut();
                        if b.crypt == Some(WAIT) {
                            b.crypt = Some(status);
                        }
                    }),
                    _ => {}
                }
            }
            Event::InquiryComplete(_) if self.air == Air::Inquiry => (self.air, self.search) = (Air::Idle, None),
            Event::Extended(f) => self.seen(&f),
            Event::Name { status, addr, name } if self.air == Air::Ask(addr) => {
                self.air = Air::Idle;
                if let Some(n) = self.near.iter_mut().find(|n| !n.le && n.addr == addr) {
                    n.name = clean(if status == 0 { name } else { b"" });
                    // Non lo si chiede due volte.
                    if n.name.is_empty() {
                        n.name = plain(&addr);
                    }
                }
            }
            Event::LeAdvertising(r) => le_reports(r).for_each(|f| self.seen(&f)),
            Event::LeConnected { status: 0, handle, kind, addr } => self.linked(handle, kind & 1, addr),
            Event::LeConnected { .. } => self.unreached(),
            Event::Disconnected { handle, reason } => {
                let Some(k) = self.conns.iter().position(|c| c.handle == handle) else { return };
                let c = self.conns.remove(k);
                self.acl[self.pool(&c)].1 += c.flying;
                // Uscito dal raggio: lo si richiama qualche volta. Se ne va da sé: tornerà lui.
                if !c.link.b.borrow().ready.is_none() && c.link.kind == CLASSIC && reason == 8 && c.close.is_none() {
                    self.recall.push((c.who, self.now + 5_000, 5));
                }
                self.gone(&c, if reason == 0x3D { "la chiave non vale più: abbinalo di nuovo" } else { LOST });
            }
            Event::Encrypted { status, handle } => {
                if let Some(c) = self.conns.iter_mut().find(|c| c.handle == handle) {
                    let mut b = c.link.b.borrow_mut();
                    // Cifratura spenta a metà strada: da qui non ci si fida.
                    if b.crypt == Some(0) && status != 0 {
                        c.close = Some(self.now);
                    }
                    b.crypt = Some(status);
                }
            }
            Event::Sent(v) => {
                for x in v.chunks_exact(4) {
                    let (h, n) = (u16::from_le_bytes([x[0], x[1]]) & 0xFFF, u16::from_le_bytes([x[2], x[3]]) as usize);
                    if let Some(k) = self.conns.iter().position(|c| c.handle == h) {
                        let n = n.min(self.conns[k].flying);
                        self.conns[k].flying -= n;
                        let p = self.pool(&self.conns[k]);
                        self.acl[p].1 += n;
                    }
                }
            }
            e => self.classic(e),
        }
    }

    /// Quali posti nel controller usa questo collegamento.
    fn pool(&self, c: &Conn) -> usize {
        (!self.shared && c.link.kind != CLASSIC) as usize
    }

    /// Un collegamento non c'è più: i tasti rimasti giù si alzano.
    fn gone(&mut self, c: &Conn, why: Why) {
        let mut v = Vec::new();
        c.link.b.borrow_mut().inputs.lift(&mut v);
        self.input.extend(v);
        if c.pairing && self.pairing.as_ref().is_some_and(|p| !matches!(p.step, Step::Done | Step::Failed(_))) {
            self.fail(why);
        }
    }

    /// Il collegamento chiesto non è riuscito.
    fn unreached(&mut self) {
        // Chi si voleva può essere cambiato intanto: quello nuovo resta.
        let was = core::mem::replace(&mut self.air, Air::Idle);
        (self.cancel, self.rest) = (false, self.now + 500);
        if let Some(t) = self.target.take_if(|t| was == Air::Idle || matches!(was, Air::Connect(a, _) if a == t.addr)) {
            if t.pairing {
                self.fail("non si fa trovare: è acceso e pronto per l'abbinamento?");
            } else if let Some(r) = self.recall.iter_mut().find(|r| r.0 == t.who) {
                (r.1, r.2) = (self.now + 20_000, r.2.saturating_sub(1));
            }
        }
        self.recall.retain(|r| r.2 > 0);
    }

    fn linked(&mut self, handle: u16, kind: u8, addr: [u8; 6]) {
        // Un classico può arrivare da solo mentre la radio fa altro.
        let ours = matches!(self.air, Air::Connect(a, _) if a == addr) || kind != CLASSIC;
        if ours {
            (self.air, self.cancel) = (Air::Idle, false);
        }
        // Annullato mentre si collegava: si lascia subito.
        let t = self.target.take_if(|t| t.addr == addr);
        let link = Rc::new(Link { addr, kind, handle, b: RefCell::new(Shared { now: self.now, leds: self.leds, ..Default::default() }) });
        let knock = kind == CLASSIC && self.on && !self.busy_with(&addr) && self.bonds.iter().any(|b| !b.le() && b.addr == addr);
        let close = (t.is_none() && !knock).then_some(self.now);
        self.recall.retain(|r| r.0 != addr);
        let (who, pairing) = t.map_or((addr, false), |t| (t.who, t.pairing));
        let known = (!pairing).then(|| self.bonds.iter().find(|b| b.addr == who).cloned()).flatten();
        let name = self.pairing.as_ref().map_or(String::new(), |p| p.name.clone());
        let what = self.near.iter().find(|n| pairing && !n.le && n.addr == addr).map_or(What::Other, |n| n.what);
        link.b.borrow_mut().classic.start(what, self.play);
        let task: Task = if kind == CLASSIC { Box::pin(link.clone().classic(known, name, ours)) } else { Box::pin(link.clone().run(self.me, self.rnd, known, name)) };
        self.conns.push(Conn { handle, link, task, who, pairing, part: Vec::new(), out: VecDeque::new(), flying: 0, close });
    }

    /// Un annuncio, o un classico che risponde.
    fn seen(&mut self, f: &Found) {
        if f.le && self.air == Air::Scan(false) {
            // Un abbinato che chiama: ci si collega.
            let b = self.bonds.iter().find(|b| b.le() && matches!(f.adv, 0 | 1) && b.is(f.kind, &f.addr) && !self.busy_with(&b.addr));
            if let Some(b) = b.filter(|_| self.target.is_none()) {
                self.target = Some(Target { addr: f.addr, kind: f.kind & 1, who: b.addr, pairing: false, until: self.now + 5_000 });
            }
            return;
        }
        if self.search.is_none() {
            return;
        }
        let known = self.near.iter().position(|n| (n.addr, n.le) == (f.addr, f.le));
        // Solo chi accetta collegamenti; la risposta alla ricerca (4) completa chi si è già visto.
        if known.is_none() && f.le && f.adv != 0 || self.bonds.iter().any(|b| b.le() == f.le && !self.stale(&b.addr) && b.is(if f.le { f.kind } else { CLASSIC }, &f.addr)) {
            return;
        }
        let what = look(f);
        let k = known.or_else(|| {
            (self.near.len() < NEAR).then(|| {
                self.near.push(Near { addr: f.addr, kind: f.kind & 1, le: f.le, name: String::new(), what, rssi: f.rssi });
                self.near.len() - 1
            })
        });
        let Some(n) = k.map(|k| &mut self.near[k]) else { return };
        n.rssi = f.rssi;
        if n.what == What::Other {
            n.what = what;
        }
        if let Some(x) = name(f.data).map(clean).filter(|x| !x.is_empty()) {
            n.name = x;
        }
    }

    fn busy_with(&self, who: &[u8; 6]) -> bool {
        self.stale.contains(who) || self.away.contains(who) || self.conns.iter().any(|c| c.who == *who)
    }

    /// Dati ricevuti: un pezzo di messaggio L2CAP.
    pub fn acl(&mut self, f: &[u8]) {
        let [a, b, l0, l1, data @ ..] = f else { return };
        let (h, len) = (u16::from_le_bytes([*a, *b]), u16::from_le_bytes([*l0, *l1]) as usize);
        let Some(data) = data.get(..len) else { return };
        let Some(c) = self.conns.iter_mut().find(|c| c.handle == h & 0xFFF) else { return };
        if h >> 12 & 3 != 1 {
            c.part.clear();
        } else if c.part.is_empty() {
            return;
        }
        c.part.extend_from_slice(data);
        let whole = c.part.get(..2).map_or(4, |x| 4 + u16::from_le_bytes([x[0], x[1]]) as usize);
        if whole > 4 + classic::MTU as usize || c.part.len() > whole {
            return c.part.clear();
        }
        if c.part.len() < whole || whole < 5 {
            return;
        }
        let m = core::mem::take(&mut c.part);
        if let Some(p) = c.link.receive(u16::from_le_bytes([m[2], m[3]]), &m[4..]) {
            let mut v = c.handle.to_le_bytes().to_vec();
            v.extend_from_slice(&p);
            v.extend_from_slice(&[0; 4]);
            self.ask(op::LE_CONNECTION_UPDATE, &v);
        }
    }

    /// Manda avanti tutto: `now` in millisecondi.
    pub fn tick(&mut self, now: u64) {
        self.now = now;
        if self.busy.is_some_and(|b| now >= b.1 + CMD_MS) {
            self.dead = true;
        }
        for k in 0..self.conns.len() {
            self.advance(k);
        }
        if self.target.as_ref().is_some_and(|t| now >= t.until) && !matches!(self.air, Air::Connect(..)) {
            self.unreached();
        }
        if self.search.is_some_and(|t| t != 0 && now >= t) {
            self.search = Some(0);
        }
        if self.on && self.target.is_none() && self.search.is_none() {
            if let Some(&(who, ..)) = self.recall.iter().find(|r| now >= r.1) {
                self.target = Some(Target { addr: who, kind: CLASSIC, who, pairing: false, until: now + CONNECT_MS });
            }
        }
        if self.cmds.is_empty() && self.busy.is_none() && now >= self.rest {
            self.steer();
        }
    }

    /// Un giro della procedura del collegamento `k`.
    fn advance(&mut self, k: usize) {
        let (now, len) = (self.now, self.acl[self.pool(&self.conns[k])].0);
        let c = &mut self.conns[k];
        c.link.b.borrow_mut().now = now;
        if c.close.is_none() {
            if let Poll::Ready(Err(why)) = c.task.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
                c.close = Some(now + 200);
                let who = c.who;
                if c.pairing {
                    self.fail(why);
                } else if why == FORGOT {
                    self.stale.push(who);
                }
            }
        }
        let c = &mut self.conns[k];
        let mut b = c.link.b.borrow_mut();
        for (cid, m) in b.out.drain(..) {
            let mut p = Vec::with_capacity(4 + m.len());
            p.extend_from_slice(&(m.len() as u16).to_le_bytes());
            p.extend_from_slice(&cid.to_le_bytes());
            p.extend_from_slice(&m);
            for (i, x) in p.chunks(len).enumerate() {
                let mut a = Vec::with_capacity(4 + x.len());
                a.extend_from_slice(&(c.handle | ((i > 0) as u16) << 12).to_le_bytes());
                a.extend_from_slice(&(x.len() as u16).to_le_bytes());
                a.extend_from_slice(x);
                c.out.push_back(a);
            }
        }
        self.input.extend(b.input.drain(..));
        let cmds = core::mem::take(&mut b.cmds);
        let (key, step, bond, handle) = (b.key.take(), b.step.take(), b.bond.take(), c.handle);
        if key.is_some() {
            b.crypt = Some(WAIT);
        }
        drop(b);
        for (op, p) in cmds {
            self.ask(op, &p);
        }
        if let Some(key) = key {
            let mut v = handle.to_le_bytes().to_vec();
            v.extend_from_slice(&key);
            self.ask(op::LE_START_ENCRYPTION, &v);
        }
        if let (Some(s), Some(p)) = (step, &mut self.pairing) {
            if !matches!(p.step, Step::Failed(_)) {
                p.step = s;
            }
        }
        if let Some(x) = bond {
            let c = &mut self.conns[k];
            (c.pairing, c.who) = (false, x.addr);
            self.near.retain(|n| n.addr != c.link.addr);
            self.stale.retain(|a| *a != x.addr);
            self.bonds.retain(|b| b.addr != x.addr);
            if self.bonds.len() == BONDS {
                self.bonds.remove(0);
            }
            self.bonds.push(x);
            self.dirty = true;
        }
        let c = &mut self.conns[k];
        if c.close.is_some_and(|t| now >= t) {
            // Una volta sola: poi si aspetta che il controller dica che è chiuso.
            c.close = Some(u64::MAX);
            c.out.clear();
            self.ask(op::DISCONNECT, &[handle as u8, (handle >> 8) as u8, 0x13]);
        }
    }

    /// Porta la radio a fare ciò che serve.
    fn steer(&mut self) {
        let waiting = self.bonds.iter().any(|b| b.le() && !self.busy_with(&b.addr));
        // I classici abbinati chiamano loro quando si accendono.
        let listen = self.on && self.bonds.iter().any(|b| !b.le() && !self.busy_with(&b.addr));
        if core::mem::replace(&mut self.listening, listen) != listen {
            self.ask(op::WRITE_SCAN_ENABLE, &[2 * listen as u8]);
        }
        let nameless = self.search.is_none().then(|| self.nameless()).flatten();
        let want = match (self.on, &self.target, self.search) {
            (false, ..) => Air::Idle,
            (_, Some(t), _) if self.now < t.until => Air::Connect(t.addr, t.kind != CLASSIC),
            (_, Some(_), _) => Air::Idle,
            (_, _, Some(0)) => Air::Inquiry,
            (_, _, Some(_)) => Air::Scan(true),
            _ if nameless.is_some() => Air::Ask(nameless.unwrap_or_default()),
            _ if waiting => Air::Scan(false),
            _ => Air::Idle,
        };
        if self.air == want {
            return;
        }
        let mut c = [0; 16];
        match self.air {
            Air::Scan(_) => {
                let n = le_scan_enable(&mut c, false).unwrap_or(0);
                self.cmds.push_back(c[..n].to_vec());
            }
            Air::Inquiry => self.ask(op::INQUIRY_CANCEL, &[]),
            Air::Connect(a, le) => {
                // L'esito arriva come collegamento non riuscito.
                if !core::mem::replace(&mut self.cancel, true) {
                    if le { self.ask(op::LE_CREATE_CANCEL, &[]) } else { self.ask(op::CREATE_CANCEL, &a) }
                }
                return;
            }
            Air::Ask(a) => self.ask(op::NAME_CANCEL, &a),
            Air::Idle => {}
        }
        self.air = want;
        match want {
            Air::Scan(active) => {
                let n = if active { le_scan_params(&mut c) } else { le_listen_params(&mut c) }.unwrap_or(0);
                self.cmds.push_back(c[..n].to_vec());
                let n = le_scan_enable(&mut c, true).unwrap_or(0);
                self.cmds.push_back(c[..n].to_vec());
            }
            Air::Inquiry => {
                let n = inquiry(&mut c, INQUIRY).unwrap_or(0);
                self.cmds.push_back(c[..n].to_vec());
            }
            Air::Ask(a) => self.ask(op::NAME_REQUEST, &[&a[..], &[1, 0, 0, 0]].concat()),
            // Tutti i tipi di pacchetto; il ruolo si può scambiare.
            Air::Connect(a, false) => self.ask(op::CREATE_CONNECTION, &[&a[..], &[0x18, 0xCC, 1, 0, 0, 0, 1]].concat()),
            Air::Connect(..) => {
                let Some(t) = &self.target else { return };
                // Ascolto continuo; un incontro ogni 15-30 ms, 5 s di silenzio e si è persi.
                let mut v = vec![0x60, 0, 0x60, 0, 0, t.kind];
                v.extend_from_slice(&t.addr);
                v.extend_from_slice(&[0, 12, 0, 24, 0, 0, 0, 0xF4, 1, 0, 0, 0, 0]);
                self.ask(op::LE_CREATE_CONNECTION, &v);
            }
            Air::Idle => {}
        }
    }

    /// Prossima cosa da mandare al controller, se può prenderla.
    pub fn out(&mut self) -> Option<Out> {
        if self.busy.is_none() {
            if let Some(c) = self.cmds.pop_front() {
                self.busy = Some((u16::from_le_bytes([c[0], c[1]]), self.now));
                return Some(Out::Command(c));
            }
        }
        // Chi ha meno in volo passa prima: la musica non ferma il mouse.
        let k = (0..self.conns.len()).filter(|&k| !self.conns[k].out.is_empty() && self.acl[self.pool(&self.conns[k])].1 > 0).min_by_key(|&k| self.conns[k].flying)?;
        let p = self.pool(&self.conns[k]);
        self.acl[p].1 -= 1;
        self.conns[k].flying += 1;
        self.conns[k].out.pop_front().map(Out::Data)
    }
}

/// Nome di chi non lo dice.
fn plain(a: &[u8; 6]) -> String {
    let a = rev(*a);
    format!("{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}", a[0], a[1], a[2], a[3], a[4], a[5])
}

/// Cosa dice di essere: dal servizio HID (0x1812), dall'aspetto, o dalla classe per un classico.
fn look(f: &Found) -> What {
    if !f.le {
        return match (f.class >> 8 & 0x1F, f.class >> 6 & 3, f.class >> 2 & 0xF) {
            (5, _, 1 | 2) => What::Gamepad,
            (5, 1, _) => What::Keyboard,
            (5, 2, _) => What::Mouse,
            (5, 3, _) => What::Input,
            // Audio e video, meno videocamere e simili: ci si può suonare. Il servizio lo dice dopo.
            (4, ..) => What::Audio,
            _ => What::Other,
        };
    }
    let looks = field(f.data, 0x19).and_then(|a| Some(u16::from_le_bytes(a.get(..2)?.try_into().ok()?)));
    let hid = [2, 3].iter().filter_map(|&t| field(f.data, t)).any(|u| u.chunks_exact(2).any(|x| x == [0x12, 0x18]));
    match looks {
        Some(0x3C1) => What::Keyboard,
        Some(0x3C2) => What::Mouse,
        Some(0x3C3 | 0x3C4) => What::Gamepad,
        _ if hid => What::Input,
        _ => What::Other,
    }
}

/// `crypt` mentre si aspetta l'esito.
const WAIT: u8 = 0xFE;
const FORGOT: Why = "non ricorda più l'abbinamento";

impl Link {
    /// Un messaggio intero. Dà i tempi nuovi del collegamento, se l'altro li chiede.
    fn receive(&self, cid: u16, m: &[u8]) -> Option<[u8; 8]> {
        if self.kind == CLASSIC {
            self.hear(cid, m);
            return None;
        }
        let mut b = self.b.borrow_mut();
        match (cid, m[0]) {
            (ATT, 0x1B | 0x1D) if m.len() >= 3 => {
                if m[0] == 0x1D {
                    b.out.push_back((ATT, vec![0x1E]));
                }
                // Prima che la cifratura sia accesa non si ascolta nessuno.
                if b.crypt == Some(0) && b.notes.len() < 64 {
                    b.notes.push_back((u16::from_le_bytes([m[1], m[2]]), m[3..].to_vec()));
                }
            }
            // Domande a noi, che non abbiamo servizi: la misura dei messaggi si dice, il resto no.
            (ATT, 0x02) => b.out.push_back((ATT, [&[3][..], &MTU.to_le_bytes()].concat())),
            (ATT, op @ (0x04 | 0x06 | 0x08 | 0x0A | 0x0C | 0x0E | 0x10 | 0x12 | 0x16 | 0x18)) => b.out.push_back((ATT, vec![1, op, 0, 0, 6])),
            (ATT | SMP, _) if b.inbox.len() < 16 => b.inbox.push_back((cid, m.to_vec())),
            (SIGNAL, 0x12) if m.len() >= 12 => {
                let v = |i: usize| u16::from_le_bytes([m[4 + i], m[5 + i]]) as u32;
                let (min, max, latency, timeout) = (v(0), v(2), v(4), v(6));
                let ok = min >= 6 && min <= max && max <= 3200 && latency < 500 && (10..=3200).contains(&timeout) && timeout * 4 > (1 + latency) * max;
                b.out.push_back((SIGNAL, vec![0x13, m[1], 2, 0, !ok as u8, 0]));
                return if ok { m[4..12].try_into().ok() } else { None };
            }
            (SIGNAL, op) if m.len() >= 2 && matches!(op, 0x14 | 0x17) => b.out.push_back((SIGNAL, vec![1, m[1], 2, 0, 0, 0])),
            _ => {}
        }
        None
    }

    fn send(&self, cid: u16, m: Vec<u8>) {
        self.b.borrow_mut().out.push_back((cid, m));
    }

    async fn wait<T>(&self, ms: u64, mut f: impl FnMut(&mut Shared) -> Option<T>) -> Option<T> {
        let end = self.b.borrow().now + ms;
        core::future::poll_fn(|_| {
            let mut b = self.b.borrow_mut();
            match f(&mut b) {
                Some(v) => Poll::Ready(Some(v)),
                None if b.now >= end => Poll::Ready(None),
                None => Poll::Pending,
            }
        })
        .await
    }

    async fn run(self: Rc<Self>, me: [u8; 6], rnd: fn() -> [u8; 32], known: Option<Bond>, name: String) -> Result<Infallible, Why> {
        let mut new = None;
        match known {
            // La chiave può non esserci più dall'altra parte (0x06): è stato azzerato, o abbinato altrove.
            Some(k) => match self.encrypt(k.key).await? {
                0 => {}
                6 => return Err(FORGOT),
                _ => return Err(LOST),
            },
            None => {
                self.step(Step::Working);
                new = Some(self.pair(me, rnd, name).await?);
                self.step(Step::Working);
            }
        }
        let (what, sources, leds) = self.discover(&mut new).await?;
        {
            let mut b = self.b.borrow_mut();
            b.ready = Some(what);
            if let Some(mut n) = new {
                n.what = what;
                (b.bond, b.step) = (Some(n), Some(Step::Done));
            }
        }
        let mut lit = 0;
        loop {
            let got = self.wait(u64::MAX / 2, |b| match b.notes.pop_front() {
                Some(n) => Some(Ok(n)),
                None => (b.leds != lit && !leds.is_empty()).then_some(Err(b.leds)),
            });
            let (from, m) = match got.await {
                Some(Ok(n)) => n,
                Some(Err(on)) => {
                    lit = on;
                    for &(at, id, map) in &leds {
                        let r = self.b.borrow().inputs.maps[map].leds(on);
                        if let Some((_, r)) = r.filter(|r| r.0 == id) {
                            // Senza risposta: se si perde, la prossima volta.
                            self.send(ATT, [&[0x52][..], &at.to_le_bytes(), &r].concat());
                        }
                    }
                    continue;
                }
                None => continue,
            };
            let Some(&(_, id, map)) = sources.iter().find(|s| s.0 == from) else { continue };
            let b = &mut *self.b.borrow_mut();
            b.inputs.read(map, id, &m, &mut b.input);
        }
    }

    fn step(&self, s: Step) {
        self.b.borrow_mut().step = Some(s);
    }

    /// Accende la cifratura: 0, o il motivo del controller.
    async fn encrypt(&self, key: [u8; 26]) -> Result<u8, Why> {
        self.wait(0, |b| Some((b.key, b.crypt) = (Some(key), None))).await;
        self.wait(REPLY_MS, |b| b.crypt.filter(|c| *c != WAIT)).await.ok_or(SILENT)
    }

    /// Prossimo messaggio SMP: deve essere `op`, con `N` byte.
    async fn smp<const N: usize>(&self, op: u8, ms: u64) -> Result<[u8; N], Why> {
        let m = self
            .wait(ms, |b| {
                let k = b.inbox.iter().position(|m| m.0 == SMP)?;
                // Richiesta di sicurezza (la stiamo già facendo) e tasti premuti: non servono.
                b.inbox.remove(k).filter(|m| !matches!(m.1[0], 0x0B | 0x0E)).map(|m| m.1)
            })
            .await
            .ok_or(SILENT)?;
        if m[0] == 5 {
            return Err(match m.get(1) {
                Some(1 | 4 | 0x0B) => "il codice non è giusto",
                Some(3 | 6) => "non sa fare un abbinamento sicuro",
                Some(9) => "troppi tentativi: riprova fra un po'",
                _ => "ha rifiutato l'abbinamento",
            });
        }
        if m[0] != op {
            return self.refuse(8, STRANGE);
        }
        m.get(1..1 + N).and_then(|x| x.try_into().ok()).ok_or(STRANGE)
    }

    fn refuse<T>(&self, reason: u8, why: Why) -> Result<T, Why> {
        self.send(SMP, vec![5, reason]);
        Err(why)
    }

    fn say(&self, op: u8, m: &[u8]) {
        self.send(SMP, [&[op], m].concat());
    }

    /// Abbinamento (vol. 3 parte H): noi abbiamo schermo e sì/no; con una tastiera si scrive un numero, con un
    /// altro schermo si confronta, con un mouse non c'è modo di controllare chi risponde.
    async fn pair(&self, me: [u8; 6], rnd: fn() -> [u8; 32], name: String) -> Result<Bond, Why> {
        let nonce = || -> [u8; 16] { core::array::from_fn(|i| rnd()[i]) };
        // Schermo e sì/no; niente fuori banda; ricordare, controllo, Secure Connections; chiavi da 16 byte.
        // Da noi nessuna chiave (l'indirizzo non cambia), da lui la sua e chi è.
        let req = [1, 1, 0, 0x0D, 16, 0, 3];
        self.send(SMP, req.to_vec());
        let r: [u8; 6] = self.smp(2, REPLY_MS).await?;
        let (io, auth, size, gives) = (r[0], r[2], r[3], r[5] & 3);
        // Una chiave più corta si indovina.
        if size < 16 {
            return self.refuse(6, "non sa fare un abbinamento sicuro");
        }
        let modern = auth & 8 != 0;
        // Il numero: per scriverlo lì (sa solo scrivere, o nel modo vecchio) o per confrontarlo.
        let typed = io == 2 || io == 4 && !modern;
        let compare = modern && matches!(io, 1 | 4);
        let code = if typed { (u64::from_le_bytes(core::array::from_fn(|i| rnd()[i])) % 1_000_000) as u32 } else { 0 };
        let (ia, ra) = (full(0, me), full(self.kind, self.addr));
        let mut tk = [0; 16];
        tk[12..].copy_from_slice(&code.to_be_bytes());
        let patience = if typed { PERSON_MS } else { REPLY_MS };
        let key = if modern {
            let mine = loop {
                if let Some(p) = Pair::new(rnd()) {
                    break p;
                }
            };
            self.say(0x0C, &[rev(mine.x), rev(mine.y)].concat());
            let p: [u8; 64] = self.smp(0x0C, REPLY_MS).await?;
            let (x, y): ([u8; 32], [u8; 32]) = (core::array::from_fn(|i| p[31 - i]), core::array::from_fn(|i| p[63 - i]));
            let Some(secret) = mine.shared(&x, &y) else { return self.refuse(0x0B, STRANGE) };
            let (mut na, mut nb);
            if typed {
                self.step(Step::Type(code));
                (na, nb) = ([0; 16], [0; 16]);
                // Un bit del numero alla volta: chi sta in mezzo ne indovina uno su due.
                for i in 0..20 {
                    let bit = 0x80 | (code >> i & 1) as u8;
                    na = nonce();
                    self.say(3, &rev(smp::f4(&mine.x, &x, &na, bit)));
                    let c: [u8; 16] = self.smp(3, if i == 0 { patience } else { REPLY_MS }).await?;
                    self.say(4, &rev(na));
                    nb = rev(self.smp(4, REPLY_MS).await?);
                    if smp::f4(&x, &mine.x, &nb, bit) != rev(c) {
                        return self.refuse(4, "il codice non è giusto");
                    }
                }
                self.step(Step::Working);
            } else {
                na = nonce();
                let c: [u8; 16] = self.smp(3, REPLY_MS).await?;
                self.say(4, &rev(na));
                nb = rev(self.smp(4, REPLY_MS).await?);
                if smp::f4(&x, &mine.x, &nb, 0) != rev(c) {
                    return self.refuse(4, STRANGE);
                }
                if compare {
                    self.b.borrow_mut().answer = None;
                    self.step(Step::Compare(smp::g2(&mine.x, &x, &na, &nb)));
                    match self.wait(PERSON_MS, |b| b.answer.take().or_else(|| b.inbox.iter().any(|m| m.0 == SMP && m.1[0] == 5).then_some(true))).await {
                        Some(true) => self.step(Step::Working),
                        _ => return self.refuse(0x0C, "i numeri non sono uguali"),
                    }
                }
            }
            let (mac, ltk) = smp::f5(&secret, &na, &nb, &ia, &ra);
            self.say(0x0D, &rev(smp::f6(&mac, &na, &nb, &tk, &[req[3], req[2], req[1]], &ia, &ra)));
            let e: [u8; 16] = self.smp(0x0D, REPLY_MS).await?;
            if smp::f6(&mac, &nb, &na, &tk, &[r[2], r[1], r[0]], &ra, &ia) != rev(e) {
                return self.refuse(0x0B, "il codice non è giusto");
            }
            ltk
        } else {
            if typed {
                self.step(Step::Type(code));
            }
            let (preq, pres) = (rev(req), rev([2, r[0], r[1], r[2], r[3], r[4], r[5]]));
            let mine = nonce();
            self.say(3, &rev(smp::c1(&tk, &mine, &preq, &pres, &ia, &ra)));
            let c: [u8; 16] = self.smp(3, patience).await?;
            self.say(4, &rev(mine));
            let his = rev(self.smp(4, REPLY_MS).await?);
            if smp::c1(&tk, &his, &preq, &pres, &ia, &ra) != rev(c) {
                return self.refuse(4, "il codice non è giusto");
            }
            self.step(Step::Working);
            smp::s1(&tk, &his, &mine)
        };
        let mut k = [0; 26];
        k[10..].copy_from_slice(&rev(key));
        if self.encrypt(k).await? != 0 {
            return Err("la cifratura non si accende");
        }
        let mut bond = Bond { addr: self.addr, kind: self.kind, name, what: What::Input, key: k, irk: None, map: Vec::new() };
        // Modo vecchio: la chiave per le prossime volte la dà lui, adesso che nessuno ascolta.
        if !modern {
            if gives & 1 == 0 {
                return Err("non sa ricordare l'abbinamento");
            }
            let ltk: [u8; 16] = self.smp(6, REPLY_MS).await?;
            let id: [u8; 10] = self.smp(7, REPLY_MS).await?;
            bond.key[..8].copy_from_slice(&id[2..]);
            bond.key[8..10].copy_from_slice(&id[..2]);
            bond.key[10..].copy_from_slice(&ltk);
        }
        if gives & 2 != 0 {
            let irk: [u8; 16] = self.smp(8, REPLY_MS).await?;
            let a: [u8; 7] = self.smp(9, REPLY_MS).await?;
            bond.irk = (irk != [0; 16]).then_some(irk);
            bond.kind = a[0] & 1;
            bond.addr.copy_from_slice(&a[1..]);
        }
        Ok(bond)
    }

    /// Una domanda ATT e la risposta senza il codice; `Err` interno se risponde con un errore.
    async fn att(&self, m: Vec<u8>) -> Result<Result<Vec<u8>, u8>, Why> {
        let op = m[0];
        self.send(ATT, m);
        let r = self
            .wait(REPLY_MS, |b| {
                let k = b.inbox.iter().position(|m| m.0 == ATT)?;
                b.inbox.remove(k).map(|m| m.1).filter(|m| m[0] == op + 1 || m[0] == 1 && m.get(1) == Some(&op))
            })
            .await
            .ok_or(SILENT)?;
        Ok(if r[0] == 1 { Err(r.get(4).copied().unwrap_or(0)) } else { Ok(r[1..].to_vec()) })
    }

    /// Domanda su un intervallo di attributi: `op`, da, a, poi `more`.
    async fn range(&self, op: u8, from: u16, to: u16, more: &[u8]) -> Result<Vec<u8>, Why> {
        Ok(self.att([&[op], &from.to_le_bytes()[..], &to.to_le_bytes(), more].concat()).await?.unwrap_or_default())
    }

    /// Un valore intero, anche più lungo di un messaggio.
    async fn read(&self, h: u16, mtu: usize) -> Result<Vec<u8>, Why> {
        let [a, b] = h.to_le_bytes();
        let mut v = self.att(vec![0x0A, a, b]).await?.unwrap_or_default();
        while !v.is_empty() && v.len() % (mtu - 1) == 0 && v.len() < 2048 {
            let [x, y] = (v.len() as u16).to_le_bytes();
            match self.att(vec![0x0C, a, b, x, y]).await? {
                Ok(m) if !m.is_empty() => v.extend_from_slice(&m),
                _ => break,
            }
        }
        Ok(v)
    }

    /// Un valore dal suo tipo, ovunque sia (il primo).
    async fn read_type(&self, t: u16) -> Result<Option<Vec<u8>>, Why> {
        let r = self.range(8, 1, 0xFFFF, &t.to_le_bytes()).await?;
        Ok(r.first().and_then(|&n| r.get(3..1 + n as usize)).map(<[u8]>::to_vec))
    }

    /// Cerca i servizi HID, legge come sono fatti i rapporti e chiede di riceverli. Dà da quale attributo arriva
    /// quale rapporto, e dove si scrivono quelli in uscita (attributo, numero, descrittore).
    async fn discover(&self, new: &mut Option<Bond>) -> Result<(What, Vec<Report>, Vec<Report>), Why> {
        let mtu = self.att([&[2][..], &MTU.to_le_bytes()].concat()).await?;
        let mtu = mtu.ok().and_then(|m| Some(u16::from_le_bytes(m.get(..2)?.try_into().ok()?))).unwrap_or(23).clamp(23, MTU) as usize;
        let u16s = |b: &[u8], i: usize| b.get(i..i + 2).map_or(0, |x| u16::from_le_bytes([x[0], x[1]]));
        let (mut maps, mut sources, mut outs) = (Vec::new(), Vec::new(), Vec::new());
        let mut services = 0;
        let mut from = 1;
        while services < 4 {
            services += 1;
            let r = self.range(6, from, 0xFFFF, &[0, 0x28, 0x12, 0x18]).await?;
            let (first, last) = (u16s(&r, 0), u16s(&r, 2));
            if first < from || last < first {
                break;
            }
            // Caratteristiche: (dichiarazione, valore, tipo).
            let mut chars: Vec<(u16, u16, u16)> = Vec::new();
            let mut at = first;
            while at <= last && chars.len() < 64 {
                let r = self.range(8, at, last, &[3, 0x28]).await?;
                let Some((&n, list)) = r.split_first().filter(|x| *x.0 >= 7) else { break };
                let had = chars.len();
                for c in list.chunks_exact(n as usize).filter(|c| u16s(c, 0) >= at) {
                    chars.push((u16s(c, 0), u16s(c, 3), if n == 7 { u16s(c, 5) } else { 0 }));
                }
                match chars[had..].last() {
                    Some(c) if c.0 < last => at = c.0 + 1,
                    _ => break,
                }
            }
            let mut map = None;
            for (k, c) in chars.iter().enumerate() {
                if c.2 == 0x2A4B {
                    map = Map::new(&self.read(c.1, mtu).await?);
                }
                let end = chars.get(k + 1).map_or(last, |n| n.0 - 1);
                if c.2 != 0x2A4D || c.1 >= end {
                    continue;
                }
                // Un rapporto: chi è (0x2908) e il suo interruttore (0x2902).
                let (mut id, mut switch, mut at) = (None, None, c.1 + 1);
                while at <= end {
                    let r = self.range(4, at, end, &[]).await?;
                    let Some((1, list)) = r.split_first().map(|(f, l)| (*f, l)) else { break };
                    let mut top = at;
                    for d in list.chunks_exact(4) {
                        top = top.max(u16s(d, 0));
                        match u16s(d, 2) {
                            0x2908 => id = Some(u16s(d, 0)),
                            0x2902 => switch = Some(u16s(d, 0)),
                            _ => {}
                        }
                    }
                    if top == u16::MAX || list.len() < 4 {
                        break;
                    }
                    at = top + 1;
                }
                let Some(id) = id else { continue };
                match (&self.read(id, mtu).await?[..], switch) {
                    ([id, 1, ..], Some(s)) => {
                        let [a, b] = s.to_le_bytes();
                        if self.att(vec![0x12, a, b, 1, 0]).await?.is_ok() {
                            sources.push((c.1, *id, maps.len()));
                        }
                    }
                    ([id, 2, ..], _) => outs.push((c.1, *id, maps.len())),
                    _ => {}
                }
            }
            match map {
                Some(m) => maps.push(m),
                None => {
                    sources.retain(|s| s.2 < maps.len());
                    outs.retain(|s| s.2 < maps.len());
                }
            }
            if last == u16::MAX {
                break;
            }
            from = last + 1;
        }
        outs.retain(|o| maps[o.2].leds(0).is_some_and(|l| l.0 == o.1));
        let what = kind_of(&maps).filter(|_| !sources.is_empty()).ok_or("non è una tastiera, un mouse o un gamepad")?;
        self.b.borrow_mut().inputs.maps = maps;
        if let Some(n) = new.as_mut().filter(|n| n.name.is_empty()) {
            n.name = self.read_type(0x2A00).await?.map_or(String::new(), |v| clean(&v));
        }
        let battery = self.read_type(0x2A19).await?.and_then(|v| v.first().copied()).filter(|b| *b <= 100);
        self.b.borrow_mut().battery = battery;
        Ok((what, sources, outs))
    }
}

/// Un rapporto LE: attributo, numero, descrittore.
type Report = (u16, u8, usize);

/// Cosa sono questi descrittori messi insieme. Solo tasti multimediali: è comunque una tastiera.
fn kind_of(maps: &[Map]) -> Option<What> {
    let any = |f: fn(&Map) -> bool| maps.iter().any(f);
    Some(match (any(Map::keyboard), any(Map::mouse)) {
        _ if maps.is_empty() => return None,
        _ if any(Map::pad) => What::Gamepad,
        (true, true) => What::Input,
        (false, true) => What::Mouse,
        _ => What::Keyboard,
    })
}

/// Tipo e indirizzo dal byte alto, come nelle formule.
fn full(kind: u8, a: [u8; 6]) -> [u8; 7] {
    let mut o = [kind; 7];
    o[1..].copy_from_slice(&rev(a));
    o
}
