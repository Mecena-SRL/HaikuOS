//! I service worker: rispondono alle richieste delle pagine, anche senza rete. Un worker è un interprete senza pagina, con
//! gli archivi della sua origine; si accende al primo evento e si spegne quando non ha più niente da fare. Va avanti un
//! passo per giro, come le pagine ([`Workers::turn`]): quello che chiede lo manda in rete il Browser, e intanto si disegna.
use crate::adblock::Kind as Sort;
use crate::browser::{Browser, Lane, Trip, Who};
use crate::host::net::{Answer, Fetch};
use crate::host::turn::BUDGET;
use crate::js::typed::U8;
use crate::js::{Interp, Value, LATE};
use crate::storage::{Shared, ACTIVE, NEW, WAITING};
use crate::url::Url;
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::mem::take;

/// Quello che un worker deve fare.
enum Work {
    Install,
    Activate,
    /// La lettera di una pagina, col suo numero.
    Letter(u32, Vec<u8>),
    /// La richiesta di una pagina.
    Fetch(Box<Trip>),
}

/// Un worker acceso, o che si sta accendendo.
struct Awake {
    /// Diverso ogni volta che si accende: lo portano le sue richieste.
    key: u32,
    store: Shared,
    id: u32,
    /// Lavora per le schede che passano di qui: quello che chiede fa la stessa strada.
    lane: Lane,
    url: Url,
    it: Option<Box<Interp>>,
    /// Lo script ha finito di girare: riceve gli eventi.
    up: bool,
    /// Gli script importati che si aspettano (numero e indirizzo), quelli che non si trovano, e quante volte si è ricominciato.
    wants: Vec<(u32, String)>,
    lost: Vec<String>,
    tries: usize,
    /// Gli eventi in attesa e quelli cominciati (numero, cosa, quando), e il numero dell'ultimo.
    queue: VecDeque<Work>,
    on: Vec<(u32, Work, f64)>,
    count: u32,
    /// L'ultima volta che aspettava qualcosa che può succedere, e che aveva un evento.
    moved: f64,
    used: f64,
}

/// Worker di un sito accesi insieme, e quanto resta acceso chi non ha eventi (in millisecondi).
const MOST: usize = 4;
const IDLE: f64 = 30_000.0;
/// Un evento è perso dopo tanto tempo, o quando il worker non aspetta più niente che possa farlo finire.
const LONG: f64 = 300_000.0;
const STUCK: f64 = 10_000.0;
/// Giri per trovare tutti gli script importati.
const TRIES: usize = 60;

/// Una lettera per le pagine di un'origine: chi scrive, a chi (0 = tutte), e i byte: `s` = ha cambiato stato, `c` = prende
/// le pagine aperte, se no quello che riceve chi ascolta (`js/clone.rs`).
pub struct Letter {
    pub store: Shared,
    pub from: u32,
    pub to: u32,
    pub bytes: Vec<u8>,
}

#[derive(Default)]
pub struct Workers {
    awake: Vec<Awake>,
    last: u32,
    /// Quello che il Browser prende dopo ogni giro: richieste da mandare, richieste finite (`None` = ci pensi la rete),
    /// lettere per le pagine, console.
    pub out: Vec<Trip>,
    pub done: Vec<(Trip, Option<Result<Answer, String>>)>,
    pub post: Vec<Letter>,
    pub log: Vec<String>,
}

impl Awake {
    fn is(&self, store: &Shared, id: u32) -> bool {
        self.id == id && Rc::ptr_eq(&self.store, store)
    }
    fn busy(&self) -> bool {
        !self.queue.is_empty() || !self.on.is_empty()
    }
    /// È spento, e non aspetta i suoi script.
    fn off(&self) -> bool {
        self.it.is_none() && self.wants.is_empty()
    }
}

impl Workers {
    /// C'è un evento da finire?
    pub fn busy(&self) -> bool {
        self.awake.iter().any(Awake::busy)
    }
    /// Un worker aspetta ancora la risposta a questa richiesta?
    pub fn waits(&self, key: u32, id: u32) -> bool {
        self.awake.iter().any(|a| a.key == key && (a.wants.iter().any(|w| w.0 == id) || a.it.as_ref().is_some_and(|it| it.host.load.waits(id))))
    }
    /// La sessione privata è finita.
    pub fn forget_private(&mut self) {
        self.awake.retain(|a| !a.lane.private);
    }
    /// Mette un evento in fila: se il worker è spento si accende al prossimo giro.
    fn give(&mut self, store: &Shared, id: u32, lane: Lane, w: Work, now: f64) {
        if let Some(a) = self.awake.iter_mut().find(|a| a.is(store, id) && a.lane == lane) {
            return a.queue.push_back(w);
        }
        let url = store.borrow().workers.iter().find(|w| w.id == id).and_then(|w| Url::parse(&w.url).ok());
        let Some(url) = url else { return };
        self.last += 1;
        self.awake.push(Awake { key: self.last, store: store.clone(), id, lane, url, it: None, up: false, wants: Vec::new(), lost: Vec::new(), tries: 0, queue: [w].into(), on: Vec::new(), count: 0, moved: now, used: now });
    }
    /// Una lettera di una pagina.
    pub fn letter(&mut self, store: &Shared, lane: Lane, id: u32, from: u32, b: Vec<u8>, now: f64) {
        self.give(store, id, lane, Work::Letter(from, b), now);
    }
    /// Una richiesta va al worker che copre l'indirizzo di chi la fa (per aprire una pagina, il suo); torna indietro se non
    /// ce n'è uno.
    pub fn fetch(&mut self, store: &Shared, t: Trip, now: f64) -> Option<Trip> {
        let id = store.borrow().worker_for(&t.from.path()).map(|w| w.id);
        let Some(id) = id else { return Some(t) };
        self.give(store, id, t.lane, Work::Fetch(Box::new(t)), now);
        None
    }
    /// I worker nuovi di un sito si installano; quello che aspettava prende il posto del vecchio quando nessuna pagina lo
    /// usa più (`used`) o se non vuole aspettare, e il vecchio ha finito quello che stava facendo.
    pub fn grow(&mut self, store: &Shared, lane: Lane, used: bool, now: f64) {
        let list = |s: u8| -> Vec<(u32, String)> { store.borrow().workers.iter().filter(|w| w.state == s).map(|w| (w.id, w.scope.clone())).collect() };
        for (id, _) in list(NEW) {
            if !self.awake.iter().any(|a| a.is(store, id)) {
                self.give(store, id, lane, Work::Install, now);
            }
        }
        for (id, scope) in list(WAITING) {
            let old: Vec<u32> = store.borrow().workers.iter().filter(|w| w.scope == scope && w.state == ACTIVE).map(|w| w.id).collect();
            let gone = |a: &Awake| old.iter().any(|o| a.is(store, *o));
            let skip = self.awake.iter().any(|a| a.is(store, id) && a.it.as_ref().is_some_and(|it| it.host.skip));
            if used && !old.is_empty() && !skip || self.awake.iter().any(|a| gone(a) && a.busy()) {
                continue;
            }
            self.awake.retain(|a| !gone(a));
            let v = &mut store.borrow_mut().workers;
            v.retain(|w| !old.contains(&w.id));
            v.iter_mut().filter(|w| w.id == id).for_each(|w| w.state = ACTIVE);
            self.post.push(Letter { store: store.clone(), from: id, to: 0, bytes: b"s".to_vec() });
            self.give(store, id, lane, Work::Activate, now);
        }
    }

    /// Un giro: ogni worker acceso fa un passo.
    pub fn turn(&mut self, b: &Browser) {
        for (store, lane) in b.sites() {
            self.grow(&store, lane, b.used(&store), b.now);
        }
        let (mut all, mut i) = (take(&mut self.awake), 0);
        while i < all.len() {
            if all[i].off() {
                // tanti insieme no: lascia il posto chi non ha niente da fare, se no si aspetta
                let peers: Vec<usize> = (0..all.len()).filter(|&k| Rc::ptr_eq(&all[k].store, &all[i].store) && !all[k].off()).collect();
                if peers.len() >= MOST {
                    let Some(k) = peers.into_iter().filter(|&k| !all[k].busy()).min_by(|p, q| all[*p].used.total_cmp(&all[*q].used)) else {
                        i += 1;
                        continue;
                    };
                    all.remove(k);
                    i -= (k < i) as usize;
                }
            }
            if self.step(b, &mut all[i]) {
                i += 1;
            } else {
                let mut a = all.remove(i);
                self.lose(&mut a);
            }
        }
        self.awake = all;
    }
    /// Un worker si accende, riceve gli eventi e lavora finché c'è tempo. Falso = si spegne.
    fn step(&mut self, b: &Browser, a: &mut Awake) -> bool {
        let now = b.now;
        if a.off() && !self.light(b, a) {
            return false;
        }
        let Some(it) = &mut a.it else { return now - a.moved < LONG };
        let base = it.temps.len();
        it.set_clock(now);
        it.fresh();
        it.host.pages = b.pages(&a.store);
        let end = it.clock() + BUDGET;
        while a.up && it.clock() < end {
            // chi chiede aspetta che il worker abbia preso servizio
            let new = a.on.iter().any(|w| matches!(w.1, Work::Activate));
            let next = a.queue.iter().position(|w| !new || !matches!(w, Work::Fetch(_)));
            let Some(mut w) = next.and_then(|i| a.queue.remove(i)) else { break };
            let (name, args) = match &mut w {
                Work::Install => ("swInstall", Vec::new()),
                Work::Activate => ("swActivate", Vec::new()),
                Work::Letter(from, b) => ("swLetter", alloc::vec![Value::Int(*from as i32), it.new_view(U8, take(b))]),
                Work::Fetch(t) => ("swFetch", it.worker_request(t.page(), &t.f)),
            };
            a.count += 1;
            it.worker_event(a.count, name, &args);
            it.temps.truncate(base);
            a.on.push((a.count, w, now));
            a.moved = now;
        }
        while it.halt.is_none_or(|h| h == LATE) && it.clock() < end {
            it.fresh();
            if !it.fire(it.vclock, false) {
                break;
            }
            a.moved = now;
        }
        loop {
            it.ask_modules();
            let Some(f) = it.next_fetch() else { break };
            if f.sort == Sort::Script {
                // gli script restano salvati: mentre si installa quelli che mancano si chiedono, dopo si conta su quelli
                let (new, text) = match a.store.borrow().workers.iter().find(|w| w.id == a.id) {
                    Some(w) => (w.state == NEW, w.imports.iter().find(|i| i.0 == f.url).map(|i| i.1.clone())),
                    None => (false, None),
                };
                if text.is_some() || !new {
                    it.arrived(f.id, text.map(|t| Answer { status: 200, url: f.url, body: t.into_bytes(), ..Answer::default() }).ok_or("Not found".into()));
                    continue;
                }
                a.wants.push((f.id, f.url.clone()));
            }
            self.out.push(Trip::new(Who::Worker(a.key, f.id), f, a.url.clone(), a.lane));
        }
        while let Some((n, v)) = it.ended() {
            if n == 0 {
                a.up = v.is_some();
                if !a.up {
                    break;
                }
                continue;
            }
            let Some(k) = a.on.iter().position(|w| w.0 == n) else { continue };
            let w = a.on.remove(k).1;
            let r = match v {
                None => Err(()),
                Some(Value::Null) => Ok(None),
                Some(v) if matches!(w, Work::Fetch(_)) => it.worker_answer(&v).map(Some).ok_or(()),
                Some(_) => Ok(None),
            };
            self.end(&a.store, a.id, w, r);
        }
        it.temps.truncate(base);
        self.log.append(&mut it.log);
        self.post.extend(take(&mut it.host.mail).into_iter().map(|(to, bytes)| Letter { store: a.store.clone(), from: a.id, to, bytes }));
        it.fresh();
        if it.host.load.busy() > 0 || it.next_due().is_some() || it.host.seat.as_ref().is_some_and(|s| s.busy()) {
            a.moved = now;
        }
        let stuck = now - a.moved > STUCK;
        let dead = it.halt.is_some() || !a.up && (stuck || it.host.events_on.is_empty());
        for (_, w, _) in a.on.extract_if(.., |w| stuck || now - w.2 > LONG) {
            self.end(&a.store, a.id, w, Err(()));
        }
        if a.busy() {
            a.used = now;
        }
        let known = a.store.borrow().workers.iter().any(|w| w.id == a.id);
        !dead && (a.busy() || known && now - a.used < IDLE)
    }
    /// Accende un worker: il suo script gira una volta. Se ne importa altri che non ci sono ancora si chiedono, e quando ci
    /// sono si ricomincia da capo.
    fn light(&mut self, b: &Browser, a: &mut Awake) -> bool {
        let w = a.store.borrow().workers.iter().find(|w| w.id == a.id).cloned();
        let Some(w) = w else { return false };
        let mut it = b.blank();
        let h = &mut it.host;
        (h.store, h.worker, h.online, h.pages) = (Some(a.store.clone()), a.id, b.online, b.pages(&a.store));
        let ok = it.open_worker(&w.url).is_ok() && it.start_worker(&w.script, w.module);
        let mut miss = take(&mut it.host.missing);
        miss.sort();
        miss.dedup();
        miss.retain(|u| !a.lost.contains(u));
        a.tries += 1;
        if !miss.is_empty() && w.state == NEW && a.tries < TRIES {
            for (n, u) in (1..).zip(miss) {
                let f = Fetch { creds: false, ..Fetch::get(&u, Sort::Script) };
                self.out.push(Trip::new(Who::Worker(a.key, n), f, a.url.clone(), a.lane));
                a.wants.push((n, u));
            }
            return true;
        }
        self.log.append(&mut it.log);
        (a.it, a.up) = (Some(it), !w.module);
        ok
    }
    /// È arrivata la risposta a una richiesta di un worker.
    pub fn arrived(&mut self, key: u32, id: u32, r: Result<Answer, String>) {
        let Some(a) = self.awake.iter_mut().find(|a| a.key == key) else { return };
        if let Some(k) = a.wants.iter().position(|w| w.0 == id) {
            let u = a.wants.remove(k).1;
            match r.as_ref().ok().filter(|r| r.ok()).map(Answer::text) {
                Some(t) => a.store.borrow_mut().workers.iter_mut().filter(|w| w.id == a.id).for_each(|w| w.imports.push((u.clone(), t.clone()))),
                None => a.lost.push(u),
            }
        }
        if let Some(it) = &mut a.it {
            it.arrived(id, r);
        }
    }
    /// Il worker si spegne: chi aspettava lo viene a sapere. Le richieste che non ha mai visto le fa la rete.
    fn lose(&mut self, a: &mut Awake) {
        for w in take(&mut a.on) {
            self.end(&a.store, a.id, w.1, Err(()));
        }
        for w in take(&mut a.queue) {
            let r = if matches!(w, Work::Fetch(_)) { Ok(None) } else { Err(()) };
            self.end(&a.store, a.id, w, r);
        }
    }
    /// Un evento è finito, bene o male; una richiesta con la risposta, o `None` se deve farla la rete.
    fn end(&mut self, store: &Shared, id: u32, w: Work, r: Result<Option<Answer>, ()>) {
        match w {
            Work::Install => {
                let v = &mut store.borrow_mut().workers;
                match r {
                    Ok(_) => v.iter_mut().filter(|w| w.id == id).for_each(|w| w.state = WAITING),
                    Err(_) => v.retain(|w| w.id != id),
                }
                self.post.push(Letter { store: store.clone(), from: id, to: 0, bytes: b"s".to_vec() });
            }
            Work::Fetch(t) => {
                let r = match r {
                    Ok(None) => None,
                    Ok(Some(a)) => Some(Ok(Answer { url: if a.url.is_empty() { t.f.url.clone() } else { a.url }, ..a })),
                    Err(_) => Some(Err("Failed to fetch".into())),
                };
                self.done.push((*t, r));
            }
            _ => {}
        }
    }
}
