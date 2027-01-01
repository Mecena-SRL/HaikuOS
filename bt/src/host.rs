//! Dispositivi Bluetooth sopra un controller acceso (`Init`): ricerca, abbinamento, uso e ritorno da soli degli
//! abbinati. LE qui (SMP, GATT, HID over GATT); i classici (cuffie, casse, tastiere, mouse, gamepad) hanno la loro
//! procedura in `classic`. Il driver passa eventi (`event`) e dati
//! (`acl`), chiama `tick` e manda ciò che dà `out`; la scrivania usa `search`, `pair`, `answer`, `forget`.
//!
//! La radio fa una cosa alla volta (`Air`): `steer` la porta da quella che fa a quella che serve. Ogni
//! collegamento ha una procedura `async` sua (`Link::run`) che si legge dall'alto in basso.
//!
//! Fuori: LE Audio, file, rete e porte seriali.
use alloc::{boxed::Box, collections::VecDeque, format, rc::Rc, string::String, vec, vec::Vec};
use core::cell::RefCell;
use core::convert::Infallible;
use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};

use crate::classic::{self, Classic};
pub use crate::classic::{Codec, Key, Sound};
use crate::input::{Input, Inputs, Map};
pub use crate::voice::Voice;
use crate::smp::{self, rev, Pair};
use crate::*;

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
pub(crate) const REPLY_MS: u64 = 30_000;
pub(crate) const PERSON_MS: u64 = 60_000;
/// Dispositivi vicini e abbinati tenuti a mente.
const NEAR: usize = 32;
const BONDS: usize = 16;

/// Perché non è andata, da mostrare.
pub(crate) type Why = &'static str;
pub(crate) const LOST: Why = "si è scollegato";
pub(crate) const SILENT: Why = "non risponde";
const STRANGE: Why = "ha risposto in modo sbagliato";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum What {
    Keyboard,
    Mouse,
    /// Tastiera, mouse o altro HID: si sa collegandosi.
    Input,
    /// Cuffie o casse.
    Sound,
    Gamepad,
    /// Non dice che cos'è: si prova, e lo dicono i suoi servizi.
    Unsure,
    /// Niente che sappiamo usare.
    #[default]
    Other,
}

/// Un indirizzo classico, in `kind`: gli altri due sono di LE.
pub(crate) const CLASSIC: u8 = 2;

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
    /// `rand` (8), `ediv` (2) e chiave (16): come li vuole il comando di cifratura. Per un classico solo la chiave.
    key: [u8; 26],
    irk: Option<[u8; 16]>,
    /// Classico: il descrittore HID, che al ritorno non si chiede più.
    pub(crate) map: Vec<u8>,
    /// Gamepad classico: produttore e modello.
    pub(crate) id: Option<(u16, u16)>,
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
    /// Una riga per il file: indirizzo, tipo, cosa è, chiavi, nome, descrittore, e di un gamepad chi è.
    pub fn line(&self) -> String {
        let l = format!("{}\t{}\t{}\t{}\t{}\t{}", hex(&rev(self.addr)), self.kind, self.what as u8, hex(&self.key), self.irk.map_or(String::from("-"), |k| hex(&k)), self.name);
        let l = if self.map.is_empty() { l } else { l + "\t" + &hex(&self.map) };
        self.id.filter(|_| !self.map.is_empty()).map_or(l.clone(), |(v, p)| format!("{l}\t{v:04x}{p:04x}"))
    }

    pub fn parse(l: &str) -> Option<Bond> {
        let mut f = l.split('\t');
        Some(Bond {
            addr: rev(unhex(f.next()?)?),
            kind: f.next()?.parse().ok().filter(|k| *k <= CLASSIC)?,
            what: *[What::Keyboard, What::Mouse, What::Input, What::Sound, What::Gamepad].get(f.next()?.parse::<usize>().ok()?)?,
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
            id: f.next().and_then(unhex).map(|[a, b, c, d]| (u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d]))),
        })
    }

    pub(crate) fn classic(addr: [u8; 6], name: String, what: What, link_key: [u8; 16], map: Vec<u8>, id: Option<(u16, u16)>) -> Bond {
        let mut key = [0; 26];
        key[10..].copy_from_slice(&link_key);
        Bond { addr, kind: CLASSIC, name, what, key, irk: None, map, id }
    }

    fn link_key(&self) -> Option<[u8; 16]> {
        self.key[10..].try_into().ok().filter(|_| self.kind == CLASSIC)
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
pub(crate) struct Shared {
    pub(crate) now: u64,
    /// Messaggi ATT e SMP ricevuti, e a parte le notifiche (chi, dati).
    pub(crate) inbox: VecDeque<(u16, Vec<u8>)>,
    notes: VecDeque<(u16, Vec<u8>)>,
    /// Messaggi L2CAP da mandare: canale e dati.
    pub(crate) out: VecDeque<(u16, Vec<u8>)>,
    /// Cifratura chiesta, e com'è andata.
    key: Option<[u8; 26]>,
    pub(crate) crypt: Option<u8>,
    pub(crate) step: Option<Step>,
    pub(crate) answer: Option<bool>,
    pub(crate) input: Vec<Input>,
    pub(crate) inputs: Inputs,
    /// Un controller di gioco, che allora non fa da tastiera da sé, e quando gli si può mandare altro.
    pub(crate) game: Option<haiku_gamepad::Dev>,
    pub(crate) again: u64,
    /// Numero di giocatore, da 0.
    pub(crate) player: u8,
    /// Luci della tastiera volute.
    pub(crate) leds: u8,
    pub(crate) battery: Option<u8>,
    /// Pronto: tastiera o mouse in uso. Un abbinamento nuovo dà anche le chiavi.
    pub(crate) ready: Option<What>,
    pub(crate) bond: Option<Bond>,
    pub(crate) classic: Classic,
}

pub(crate) struct Link {
    pub(crate) addr: [u8; 6],
    kind: u8,
    pub(crate) b: RefCell<Shared>,
}

type Task = Pin<Box<dyn Future<Output = Result<Infallible, Why>>>>;

struct Conn {
    handle: u16,
    link: Rc<Link>,
    task: Task,
    /// Indirizzo vero dell'abbinato; per un abbinamento in corso, quello della ricerca.
    who: [u8; 6],
    pairing: bool,
    /// Messaggio in arrivo a pezzi, e pacchetti in uscita.
    part: Vec<u8>,
    out: VecDeque<Vec<u8>>,
    /// Si chiude a quest'ora (il tempo di mandare l'ultimo messaggio).
    close: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Air {
    Idle,
    /// Ricerca LE: attiva, o in ascolto degli abbinati.
    Scan(bool),
    Inquiry,
    /// Collegamento a questo indirizzo, LE o classico.
    Connect([u8; 6], bool),
    /// Chiede il nome a un classico che non l'ha detto.
    Name([u8; 6]),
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
    /// Il pacchetto più lungo che il controller prende, classico e LE.
    acl: [usize; 2],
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
    /// Classici senza nome a cui chiederlo.
    nameless: Vec<[u8; 6]>,
    /// Abbinati lasciati a mano: tornano solo se si chiede.
    away: Vec<[u8; 6]>,
    /// Classici da andare a cercare: quando, e quante volte ancora.
    recall: Vec<([u8; 6], u64, u8)>,
    leds: u8,
    /// Il controller ascolta i classici che chiamano.
    open: bool,
    pub near: Vec<Near>,
    pub pairing: Option<Pairing>,
    bonds: Vec<Bond>,
    /// Abbinati che hanno perso la chiave: non ci si riprova.
    stale: Vec<[u8; 6]>,
    dirty: bool,
    pub input: VecDeque<Input>,
    /// Controller di gioco che ci sono già per altre vie: i nostri si numerano dopo.
    pub players: u8,
    /// Tasti premuti sulle cuffie.
    pub keys: Vec<Key>,
}

impl Host {
    pub fn new(i: &Init, rnd: fn() -> [u8; 32], bonds: Vec<Bond>) -> Host {
        let len = |l: u16| (l as usize).clamp(27, 1024);
        let mut h = Host {
            me: i.addr,
            rnd,
            acl: [len(i.acl.0), len(i.le_acl.unwrap_or(i.acl).0)],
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
            nameless: Vec::new(),
            away: Vec::new(),
            recall: Vec::new(),
            leds: 0,
            open: false,
            near: Vec::new(),
            pairing: None,
            bonds,
            stale: Vec::new(),
            dirty: false,
            input: VecDeque::new(),
            players: 0,
            keys: Vec::new(),
        };
        h.call_all();
        h
    }

    /// I classici abbinati si chiamano una volta: molti, accesi prima di noi, aspettano e basta.
    fn call_all(&mut self) {
        self.recall = self.bonds.iter().filter(|b| b.kind == CLASSIC && !self.busy_with(&b.addr)).map(|b| (b.addr, 0, 1)).collect();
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
        self.air == Air::Idle && self.conns.is_empty() && self.cmds.is_empty() && self.busy.is_none()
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

    /// Le cuffie pronte: chi sono e dove mandare il suono.
    pub fn sounds(&self) -> impl Iterator<Item = ([u8; 6], Sound)> + '_ {
        self.conns.iter().filter(|c| c.close.is_none() && !c.pairing).filter_map(|c| {
            let b = c.link.b.borrow();
            b.classic.sound(c.handle).filter(|_| b.ready.is_some()).map(|s| (c.who, s))
        })
    }

    /// Il pacchetto più lungo per un classico.
    pub fn packet(&self) -> usize {
        self.acl[0]
    }

    /// Si vuole suonare (o non più) su queste cuffie. Dà se ascoltano, e il ritardo che dicono, in µs.
    pub fn play(&mut self, who: &[u8; 6], want: bool) -> (bool, Option<u32>) {
        self.conns.iter().find(|c| c.who == *who).map_or((false, None), |c| {
            let c = &mut c.link.b.borrow_mut().classic;
            c.want = want;
            (want && c.hears(), c.late.map(|l| l as u32 * 100))
        })
    }

    /// Qualcuno ascolta (o non più) dal microfono di queste cuffie. Se ne hanno uno, e il collegamento della voce
    /// quando c'è: intanto la musica tace, e chi suona suona lì.
    pub fn talk(&mut self, who: &[u8; 6], want: bool) -> (bool, Option<Voice>) {
        self.conns.iter().find(|c| c.who == *who).map_or((false, None), |c| {
            let p = &mut c.link.b.borrow_mut().classic.phone;
            p.want = want;
            (p.ready, p.link.filter(|_| want))
        })
    }

    /// Volume delle cuffie, 0-127, se si comanda da qui; `set` lo cambia.
    pub fn volume(&mut self, who: &[u8; 6], set: Option<u8>) -> Option<u8> {
        let b = &mut *self.conns.iter().find(|c| c.who == *who)?.link.b.borrow_mut();
        if let Some(v) = set {
            b.set_volume(v);
        }
        b.classic.volume
    }

    /// Collega subito un abbinato, o lo lascia finché non lo si richiede.
    pub fn connect(&mut self, who: &[u8; 6], on: bool) {
        self.away.retain(|a| a != who);
        self.recall.retain(|r| r.0 != *who);
        if on {
            if self.bonds.iter().any(|b| b.addr == *who && b.kind == CLASSIC) && !self.busy_with(who) {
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

    pub fn stale(&self, who: &[u8; 6]) -> bool {
        self.stale.contains(who)
    }

    /// Cerca, o chiede il nome a chi non l'ha annunciato.
    pub fn searching(&self) -> bool {
        self.search.is_some() || self.on && self.target.is_none() && !self.nameless.is_empty()
    }

    /// Accende o spegne: spenta lascia tutti e tace.
    pub fn power(&mut self, on: bool) {
        let was = core::mem::replace(&mut self.on, on);
        if !on {
            self.recall.clear();
            self.search = None;
            self.near.clear();
            self.nameless.clear();
            if self.target.as_ref().is_some_and(|t| t.pairing) || self.conns.iter().any(|c| c.pairing) {
                self.fail("il Bluetooth è spento");
            }
            self.target = None;
            let now = self.now;
            self.conns.iter_mut().for_each(|c| c.close = Some(now));
        } else if !was {
            self.away.clear();
            self.call_all();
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
        self.target = Some(Target { addr: *addr, kind: n.kind, who: *addr, pairing: true, until: self.now + CONNECT_MS });
    }

    /// Risposta a `Step::Compare`; `false` in ogni altro momento annulla.
    pub fn answer(&mut self, yes: bool) {
        let Some(p) = &self.pairing else { return };
        match (p.step, yes) {
            (Step::Done | Step::Failed(_), _) => self.pairing = None,
            (Step::Compare(_), _) => self.conns.iter().filter(|c| c.pairing).for_each(|c| c.link.b.borrow_mut().answer = Some(yes)),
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
        self.away.retain(|a| a != who);
        self.recall.retain(|r| r.0 != *who);
        self.dirty |= n != self.bonds.len();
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
            Event::Complete { op, status, ret } if op == op::READ_KEY_SIZE && ret.len() >= 2 => {
                self.busy.take_if(|b| b.0 == op);
                let h = u16::from_le_bytes([ret[0], ret[1]]) & 0xFFF;
                if let Some(c) = self.conns.iter().find(|c| c.handle == h) {
                    // Un controller vecchio che non lo sa dire (1) non ha torto: vale come buona.
                    c.link.b.borrow_mut().classic.size = Some(match status {
                        0 => ret.get(2).copied().unwrap_or(0),
                        1 => 16,
                        _ => 0,
                    });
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
                    op::REMOTE_NAME => {
                        if let Air::Name(a) = core::mem::replace(&mut self.air, Air::Idle) {
                            self.named(&a, b"");
                        }
                    }
                    op::AUTHENTICATE => self.conns.iter().for_each(|c| {
                        let a = &mut c.link.b.borrow_mut().classic.auth;
                        if *a == Some(WAIT) {
                            *a = Some(status);
                        }
                    }),
                    op::SETUP_SYNC => self.conns.iter().for_each(|c| {
                        let p = &mut c.link.b.borrow_mut().classic.phone;
                        if p.waits {
                            p.asked = Some(Err(status));
                        }
                    }),
                    op::READ_KEY_SIZE => self.conns.iter().for_each(|c| _ = c.link.b.borrow_mut().classic.size.get_or_insert(16)),
                    op::LE_START_ENCRYPTION | op::ENCRYPT => self.conns.iter().for_each(|c| {
                        // Un collegamento solo può aver chiesto e non aver ancora saputo.
                        let mut b = c.link.b.borrow_mut();
                        if b.crypt == Some(WAIT) {
                            b.crypt = Some(status);
                        }
                    }),
                    _ => {}
                }
            }
            Event::InquiryComplete(_) if self.air == Air::Inquiry => {
                (self.air, self.search) = (Air::Idle, None);
                self.nameless = self.near.iter().filter(|n| !n.le && n.name.is_empty()).map(|n| n.addr).collect();
            }
            Event::Name { addr, name } => {
                if self.air == Air::Name(addr) {
                    self.air = Air::Idle;
                }
                self.named(&addr, name);
            }
            Event::Results(r) => inquiry_results(r).for_each(|f| self.seen(&f)),
            Event::Call(addr) => {
                // Solo chi conosciamo, o chi stiamo chiamando anche noi; il ruolo resta com'è.
                let ok = self.on && (self.target.as_ref().is_some_and(|t| t.kind == CLASSIC && t.addr == addr) || !self.busy_with(&addr) && self.bonds.iter().any(|b| b.kind == CLASSIC && b.addr == addr));
                self.ask(if ok { op::ACCEPT_CONNECTION } else { op::REJECT_CONNECTION }, &[&addr[..], &[if ok { 1 } else { 0x0F }]].concat());
            }
            // La voce la apriamo noi, quando qualcuno ascolta.
            Event::VoiceCall(addr) => self.ask(op::REJECT_SYNC, &[&addr[..], &[0x0D]].concat()),
            Event::Voice { status, handle, addr } => {
                if let Some(c) = self.conns.iter().find(|c| c.link.kind == CLASSIC && c.link.addr == addr) {
                    c.link.b.borrow_mut().classic.phone.asked = Some(if status == 0 { Ok(handle) } else { Err(status) });
                }
            }
            Event::Connected { status: 0, handle, addr } => self.linked(handle, CLASSIC, addr),
            // Quello che non è riuscito a collegarsi da sé non ci riguarda.
            Event::Connected { addr, .. } if self.air == Air::Connect(addr, true) => self.unreached(),
            Event::Authenticated { status, handle } => {
                if let Some(c) = self.conns.iter().find(|c| c.handle == handle) {
                    c.link.b.borrow_mut().classic.auth = Some(status);
                }
            }
            Event::Secure { code, addr, data } => {
                let known = self.bonds.iter().find(|b| b.addr == addr).and_then(Bond::link_key);
                let c = self.conns.iter().find(|c| c.link.kind == CLASSIC && c.link.addr == addr && c.close.is_none());
                let mut b = c.map(|c| c.link.b.borrow_mut());
                let reply = classic::secure(code, &addr, data, known, c.is_some_and(|c| c.pairing), b.as_deref_mut(), self.rnd);
                drop(b);
                if let Some((op, p)) = reply {
                    self.ask(op, &p);
                }
            }
            Event::Extended(f) => self.seen(&f),
            Event::LeAdvertising(r) => le_reports(r).for_each(|f| self.seen(&f)),
            Event::LeConnected { status: 0, handle, kind, addr } => self.linked(handle, kind, addr),
            Event::LeConnected { .. } => self.unreached(),
            Event::Disconnected { handle, reason } => {
                let Some(k) = self.conns.iter().position(|c| c.handle == handle) else {
                    let now = self.now;
                    return self.conns.iter().for_each(|c| {
                        let p = &mut c.link.b.borrow_mut().classic.phone;
                        if p.sco == Some(handle) {
                            p.cut(now);
                        }
                    });
                };
                let c = self.conns.remove(k);
                // Uscito dal raggio: lo si richiama qualche volta. Se se ne va da sé, tornerà lui.
                if c.link.kind == CLASSIC && reason == 8 && c.close.is_none() && c.link.b.borrow().ready.is_some() {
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
            _ => {}
        }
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

    /// I controller di gioco collegati.
    pub fn pads(&mut self, mut f: impl FnMut([u8; 6], &mut haiku_gamepad::Dev)) {
        for c in &self.conns {
            if let Some(g) = &mut c.link.b.borrow_mut().game {
                f(c.who, g);
            }
        }
    }

    /// Il nome di un classico che non lo annuncia; se non lo dice, il suo indirizzo. Non lo si chiede due volte.
    fn named(&mut self, addr: &[u8; 6], name: &[u8]) {
        self.nameless.retain(|a| a != addr);
        if let Some(n) = self.near.iter_mut().find(|n| !n.le && n.addr == *addr) {
            n.name = clean(name);
            if n.name.is_empty() {
                n.name = rev(*addr).map(|b| format!("{b:02X}")).join(":");
            }
        }
    }

    /// Il collegamento chiesto non è riuscito.
    fn unreached(&mut self) {
        // Chi si voleva può essere cambiato intanto: quello nuovo resta.
        let was = core::mem::replace(&mut self.air, Air::Idle);
        (self.cancel, self.rest) = (false, self.now + 500);
        if let Some(t) = self.target.take_if(|t| was == Air::Idle || was == Air::Connect(t.addr, t.kind == CLASSIC)) {
            if t.pairing {
                self.fail("non si fa trovare: è acceso e pronto per l'abbinamento?");
            } else if let Some(r) = self.recall.iter_mut().find(|r| r.0 == t.who) {
                (r.1, r.2) = (self.now + 20_000, r.2.saturating_sub(1));
            }
        }
        self.recall.retain(|r| r.2 > 0);
    }

    fn linked(&mut self, handle: u16, kind: u8, addr: [u8; 6]) {
        let classic = kind == CLASSIC;
        // Un classico può essersi collegato da sé, mentre la radio fa altro.
        if !classic || self.air == Air::Connect(addr, true) {
            (self.air, self.cancel) = (Air::Idle, false);
        }
        self.recall.retain(|r| r.0 != addr);
        let t = self.target.take_if(|t| t.addr == addr);
        let player = self.players + self.conns.iter().filter(|c| c.link.b.borrow().game.is_some()).count() as u8;
        let link = Rc::new(Link { addr, kind: if classic { CLASSIC } else { kind & 1 }, b: RefCell::new(Shared { now: self.now, leds: self.leds, player, ..Default::default() }) });
        let called = t.is_none() && classic && self.on && !self.busy_with(&addr) && self.bonds.iter().any(|b| b.kind == CLASSIC && b.addr == addr);
        // Annullato mentre si collegava: si lascia subito.
        let close = (t.is_none() && !called).then_some(self.now);
        let (who, pairing) = t.map_or((addr, false), |t| (t.who, t.pairing));
        let known = (!pairing).then(|| self.bonds.iter().find(|b| b.addr == who).cloned()).flatten();
        let name = self.pairing.as_ref().map_or(String::new(), |p| p.name.clone());
        let task: Task = if classic {
            let l = link.clone();
            // Che cosa è: dalla ricerca, o da quando lo si è abbinato.
            l.b.borrow_mut().classic.what = known.as_ref().map(|b| b.what).or_else(|| self.near.iter().find(|n| !n.le && n.addr == addr).map(|n| n.what)).unwrap_or_default();
            Box::pin(async move { l.play(handle, known, name, !called).await })
        } else {
            Box::pin(link.clone().run(self.me, self.rnd, known, name))
        };
        self.conns.push(Conn { handle, link, task, who, pairing, part: Vec::new(), out: VecDeque::new(), close });
    }

    /// Un annuncio, o un classico che risponde.
    fn seen(&mut self, f: &Found) {
        if f.le && self.air == Air::Scan(false) {
            // Un abbinato che chiama: ci si collega.
            let b = self.bonds.iter().find(|b| b.kind != CLASSIC && matches!(f.adv, 0 | 1) && b.is(f.kind, &f.addr) && !self.busy_with(&b.addr));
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
        if known.is_none() && f.le && f.adv != 0 || self.bonds.iter().any(|b| f.le == (b.kind != CLASSIC) && !self.stale(&b.addr) && b.is(if f.le { f.kind } else { CLASSIC }, &f.addr)) {
            return;
        }
        let (what, kind) = (look(f), if f.le { f.kind & 1 } else { CLASSIC });
        let k = known.or_else(|| {
            (self.near.len() < NEAR).then(|| {
                self.near.push(Near { addr: f.addr, kind, le: f.le, name: String::new(), what, rssi: f.rssi });
                self.near.len() - 1
            })
        });
        let Some(n) = k.map(|k| &mut self.near[k]) else { return };
        n.rssi = f.rssi;
        if matches!(n.what, What::Other | What::Unsure) && what != What::Other {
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
        if whole > 1024 || c.part.len() > whole {
            return c.part.clear();
        }
        if c.part.len() < whole || whole < 5 {
            return;
        }
        let m = core::mem::take(&mut c.part);
        if c.link.kind == CLASSIC {
            return c.link.hear(u16::from_le_bytes([m[2], m[3]]), &m[4..]);
        }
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
        if self.cmds.is_empty() && self.busy.is_none() && now >= self.rest {
            self.steer();
        }
    }

    /// Un giro della procedura del collegamento `k`.
    fn advance(&mut self, k: usize) {
        let now = self.now;
        let c = &mut self.conns[k];
        let le = c.link.kind != CLASSIC;
        // Il primo pezzo di un messaggio: LE e i classici lo segnano in modo diverso.
        let (len, head) = (self.acl[le as usize], if le { 0 } else { 2 });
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
                a.extend_from_slice(&(c.handle | if i > 0 { 1 } else { head } << 12).to_le_bytes());
                a.extend_from_slice(&(x.len() as u16).to_le_bytes());
                a.extend_from_slice(x);
                c.out.push_back(a);
            }
        }
        self.input.extend(b.input.drain(..));
        let (key, step, bond, handle, asks) = (b.key.take(), b.step.take(), b.bond.take(), c.handle, core::mem::take(&mut b.classic.asks));
        self.keys.append(&mut b.classic.keys);
        if key.is_some() {
            b.crypt = Some(WAIT);
        }
        drop(b);
        asks.iter().for_each(|(op, p)| self.ask(*op, p));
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
            self.recall.retain(|r| r.0 != x.addr);
            self.away.retain(|a| *a != x.addr);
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
        // I classici abbinati chiamano loro: basta ascoltarli.
        let open = self.on && self.bonds.iter().any(|b| b.kind == CLASSIC);
        if self.open != open {
            self.open = open;
            return self.ask(op::WRITE_SCAN_ENABLE, &[if open { 2 } else { 0 }]);
        }
        if self.target.is_none() && self.search.is_none() && self.on && matches!(self.air, Air::Idle | Air::Scan(false)) {
            if let Some(a) = self.recall.iter().find(|r| self.now >= r.1).map(|r| r.0) {
                self.target = Some(Target { addr: a, kind: CLASSIC, who: a, pairing: false, until: self.now + 6_000 });
            }
        }
        let waiting = self.bonds.iter().any(|b| b.kind != CLASSIC && !self.busy_with(&b.addr));
        let want = match (self.on, &self.target, self.search) {
            (false, ..) => Air::Idle,
            (_, Some(t), _) if self.now < t.until => Air::Connect(t.addr, t.kind == CLASSIC),
            (_, Some(_), _) => Air::Idle,
            (_, _, Some(0)) => Air::Inquiry,
            (_, _, Some(_)) => Air::Scan(true),
            _ if !self.nameless.is_empty() => Air::Name(self.nameless[0]),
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
            Air::Connect(a, classic) => {
                // L'esito arriva come collegamento non riuscito.
                if !core::mem::replace(&mut self.cancel, true) {
                    if classic { self.ask(op::CREATE_CONNECTION_CANCEL, &a) } else { self.ask(op::LE_CREATE_CANCEL, &[]) }
                }
                return;
            }
            // Finisce da sé in pochi secondi, col suo evento.
            Air::Name(_) => return,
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
            // Pacchetti di ogni misura, veloci se si può; ascolta ogni 2,56 s al più; i ruoli si possono scambiare.
            Air::Connect(a, true) => self.ask(op::CREATE_CONNECTION, &[&a[..], &[0x18, 0xCC, 2, 0, 0, 0, 1]].concat()),
            Air::Name(a) => self.ask(op::REMOTE_NAME, &[&a[..], &[2, 0, 0, 0]].concat()),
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

    /// Prossima cosa da mandare al controller. Dei dati tiene il conto chi manda (`Flow`).
    pub fn out(&mut self) -> Option<Out> {
        if self.busy.is_none() {
            if let Some(c) = self.cmds.pop_front() {
                self.busy = Some((u16::from_le_bytes([c[0], c[1]]), self.now));
                return Some(Out::Command(c));
            }
        }
        self.conns.iter_mut().find_map(|c| c.out.pop_front()).map(Out::Data)
    }
}

/// Cosa dice di essere: LE dal servizio HID (0x1812) o dall'aspetto; un classico dal servizio «uscita audio» (0x110B)
/// dal tipo (auricolare, cassa, cuffie, da portare, da auto, impianto), o dalla famiglia
/// delle periferiche.
fn look(f: &Found) -> What {
    if !f.le {
        let sink = [2, 3].iter().filter_map(|&t| field(f.data, t)).any(|u| u.chunks_exact(2).any(|x| x == [0x0B, 0x11]));
        let kind = f.class >> 8 & 31 == 4 && matches!(f.class >> 2 & 63, 1 | 2 | 5 | 6 | 7 | 8 | 10);
        return match (f.class >> 8 & 31, f.class >> 6 & 3, f.class >> 2 & 15) {
            (5, _, 1 | 2) => What::Gamepad,
            (5, 1, _) => What::Keyboard,
            (5, 2, _) => What::Mouse,
            (5, 3, _) => What::Input,
            _ if sink || kind => What::Sound,
            // Senza famiglia, o di una che può suonare o avere tasti.
            (0 | 4 | 5 | 31, ..) => What::Unsure,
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
pub(crate) const WAIT: u8 = 0xFE;
pub(crate) const FORGOT: Why = "non ricorda più l'abbinamento";

impl Link {
    /// Un messaggio intero. Dà i tempi nuovi del collegamento, se l'altro li chiede.
    fn receive(&self, cid: u16, m: &[u8]) -> Option<[u8; 8]> {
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

    pub(crate) async fn wait<T>(&self, ms: u64, mut f: impl FnMut(&mut Shared) -> Option<T>) -> Option<T> {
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
        let (what, sources, outs) = self.discover(&mut new).await?;
        let leds: Vec<Report> = outs.iter().copied().filter(|o| self.b.borrow().inputs.maps[o.2].leds(0).is_some_and(|l| l.0 == o.1)).collect();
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
                None => {
                    let light = (b.leds != lit && !leds.is_empty()).then_some(Tell::Leds(b.leds));
                    light.or_else(|| b.game_out().map(Tell::Game)).map(Err)
                }
            });
            let (from, m) = match got.await {
                Some(Ok(n)) => n,
                // Il numero del rapporto non viaggia: lo dice l'attributo.
                Some(Err(Tell::Game(haiku_gamepad::Out::Send(v)))) => {
                    if let Some(&(at, ..)) = outs.iter().find(|o| Some(&o.1) == v.first()) {
                        self.send(ATT, [&[0x52][..], &at.to_le_bytes(), &v[1..]].concat());
                    }
                    continue;
                }
                Some(Err(Tell::Game(_))) => continue,
                Some(Err(Tell::Leds(on))) => {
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
            match &mut b.game {
                Some(g) if b.inputs.maps[map].pad() => _ = g.report(&[&[id][..(id != 0) as usize], &m].concat()),
                _ => b.inputs.read(map, id, &m, &mut b.input),
            }
        }
    }

    pub(crate) fn step(&self, s: Step) {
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
        let mut bond = Bond { addr: self.addr, kind: self.kind, name, what: What::Input, key: k, irk: None, map: Vec::new(), id: None };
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
        let what = kind_of(&maps).filter(|_| !sources.is_empty()).ok_or("non è una tastiera, un mouse o un gamepad")?;
        if let Some(k) = maps.iter().position(Map::pad) {
            // Chi è (0x2A50): se i numeri sono quelli di USB.
            let id = self.read_type(0x2A50).await?.filter(|v| v.len() >= 5 && v[0] == 2).map(|v| (u16s(&v, 1), u16s(&v, 3)));
            let b = &mut *self.b.borrow_mut();
            b.game = haiku_gamepad::Dev::radio(id.unwrap_or_default(), &maps[k].fields, b.player);
        }
        self.b.borrow_mut().inputs.maps = maps;
        if let Some(n) = new.as_mut().filter(|n| n.name.is_empty()) {
            n.name = self.read_type(0x2A00).await?.map_or(String::new(), |v| clean(&v));
        }
        let battery = self.read_type(0x2A19).await?.and_then(|v| v.first().copied()).filter(|b| *b <= 100);
        self.b.borrow_mut().battery = battery;
        Ok((what, sources, outs))
    }
}

/// Cosa c'è da dire a un ingresso.
pub(crate) enum Tell {
    Leds(u8),
    Game(haiku_gamepad::Out),
}

impl Shared {
    /// La prossima cosa per il controller di gioco: con calma, e mai se la radio è indietro.
    pub(crate) fn game_out(&mut self) -> Option<haiku_gamepad::Out> {
        let g = self.game.as_mut().filter(|_| self.now >= self.again && self.out.is_empty())?;
        let o = g.next(self.now * 1000)?;
        self.again = self.now + 8;
        Some(o)
    }
}

/// Un rapporto LE: attributo, numero, descrittore.
type Report = (u16, u8, usize);

/// Cosa sono questi descrittori messi insieme. Solo tasti multimediali: è comunque una tastiera.
pub(crate) fn kind_of(maps: &[Map]) -> Option<What> {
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
