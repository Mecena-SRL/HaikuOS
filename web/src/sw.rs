//! I service worker: rispondono alle richieste delle pagine, anche senza rete. Un worker è un interprete senza pagina, con
//! gli archivi della sua origine; si accende al primo evento e resta acceso finché serve. Un evento va fino in fondo prima
//! di tornare a chi l'ha mandato: la rete risponde subito, le attese saltano. Quello che un worker fa dopo aver risposto
//! (salvare in cache la versione nuova) va avanti un passo alla volta con [`Workers::turn`].
use crate::adblock::Kind as Sort;
use crate::host::net::{Answer, Fetch};
use crate::host::Seen;
use crate::js::typed::U8;
use crate::js::value::O;
use crate::js::{Interp, Value};
use crate::storage::{Shared, ACTIVE, NEW, WAITING};
use crate::url::Url;
use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::mem::take;

/// Quello che serve a un worker: interpreti nuovi e la rete.
pub trait Port {
    fn blank(&mut self) -> Box<Interp>;
    fn send(&mut self, from: &Url, f: Fetch) -> Result<Answer, String>;
    /// L'ora, in millisecondi dal 1970.
    fn now(&self) -> f64;
    /// Le pagine aperte di un'origine.
    fn pages(&self, store: &Shared) -> Vec<Seen>;
}

/// Un worker acceso.
struct Awake {
    store: Shared,
    id: u32,
    url: Url,
    it: Box<Interp>,
    /// Ultimo evento, in millisecondi.
    last: f64,
}

/// Worker accesi insieme, quanto resta acceso chi non fa niente, richieste e attesa più lunga di un evento (in
/// millisecondi finti), e giri per trovare tutti gli script importati.
const MOST: usize = 4;
const IDLE: f64 = 30_000.0;
const CALLS: usize = 200;
const WAIT: f64 = 30_000.0;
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
    post: Vec<Letter>,
    /// La console dei worker.
    pub log: Vec<String>,
}

impl Awake {
    fn is(&self, store: &Shared, id: u32) -> bool {
        self.id == id && Rc::ptr_eq(&self.store, store)
    }
    /// La risposta a una richiesta del worker. I suoi script restano salvati: mentre si installa quelli che mancano si
    /// chiedono alla rete, dopo si può contare solo su quelli.
    fn answer(&self, port: &mut impl Port, f: Fetch) -> Result<Answer, String> {
        if f.sort != Sort::Script {
            return port.send(&self.url, f);
        }
        let url = f.url.clone();
        let (new, had) = match self.store.borrow().workers.iter().find(|w| w.id == self.id) {
            Some(w) => (w.state == NEW, w.imports.iter().find(|i| i.0 == url).map(|i| i.1.clone())),
            None => (false, None),
        };
        if let Some(t) = had {
            return Ok(Answer { status: 200, url, body: t.into_bytes(), ..Answer::default() });
        }
        if !new {
            return Err("Not found".into());
        }
        let a = port.send(&self.url, f)?;
        if a.ok() {
            let text = a.text();
            self.store.borrow_mut().workers.iter_mut().filter(|w| w.id == self.id).for_each(|w| w.imports.push((url.clone(), text.clone())));
        }
        Ok(a)
    }
    /// Lavora finché la promessa si chiude; `None` = non si chiuderà più, o è rifiutata.
    fn drive(&mut self, port: &mut impl Port, p: O) -> Option<Value> {
        let end = self.it.vclock + WAIT;
        self.it.hold(&p.into());
        for _ in 0..CALLS {
            loop {
                if let Some(r) = self.it.promise_state(p) {
                    return r.map_err(|e| self.it.report(&e)).ok();
                }
                self.it.ask_modules();
                if let Some(f) = self.it.next_fetch() {
                    let id = f.id;
                    let r = self.answer(port, f);
                    self.it.arrived(id, r);
                    break;
                }
                self.it.fresh();
                if self.it.halt.is_some() || !self.it.fire(end, true) {
                    return None;
                }
            }
        }
        None
    }
}

impl Workers {
    /// Accende un worker: il suo script gira una volta. Se importa script che non ci sono ancora si chiedono, e si
    /// ricomincia da capo.
    fn light(&mut self, port: &mut impl Port, store: &Shared, id: u32) -> Option<Awake> {
        if let Some(i) = self.awake.iter().position(|a| a.is(store, id)) {
            return Some(self.awake.remove(i));
        }
        let w = store.borrow().workers.iter().find(|w| w.id == id)?.clone();
        for _ in 0..TRIES {
            let mut a = Awake { store: store.clone(), id, url: Url::parse(&w.url).ok()?, it: port.blank(), last: 0.0 };
            let h = &mut a.it.host;
            (h.store, h.worker, h.online) = (Some(store.clone()), id, store.borrow().online);
            a.it.open_worker(&w.url).ok()?;
            let ok = match a.it.start_worker(&w.script, w.module) {
                Some(p) => a.drive(port, p).is_some(),
                None => a.it.halt.is_none(),
            };
            match a.it.host.missing.take() {
                Some(u) => {
                    let n = store.borrow().workers.iter().find(|w| w.id == id)?.imports.len();
                    a.answer(port, Fetch { creds: false, ..Fetch::get(&u, Sort::Script) }).ok()?;
                    if store.borrow().workers.iter().find(|w| w.id == id)?.imports.len() == n {
                        return None;
                    }
                }
                None => {
                    self.log.append(&mut a.it.log);
                    return ok.then_some(a);
                }
            }
        }
        None
    }
    /// Manda un evento a un worker e lo porta in fondo; `None` = è andato male.
    fn event<T>(&mut self, port: &mut impl Port, store: &Shared, id: u32, name: &str, args: impl FnOnce(&mut Interp) -> Vec<Value>, out: impl FnOnce(&mut Interp, Value) -> T) -> Option<T> {
        let mut a = self.light(port, store, id)?;
        let base = a.it.temps.len();
        a.it.set_clock(port.now());
        a.it.fresh();
        a.it.host.pages = port.pages(store);
        let v = args(&mut a.it);
        let r = a.it.worker_event(name, &v).and_then(|p| a.drive(port, p)).map(|v| out(&mut a.it, v));
        a.it.temps.truncate(base);
        a.last = a.it.now_ms;
        self.gather(&mut a);
        if a.it.halt.is_none() {
            if self.awake.len() >= MOST {
                self.awake.remove(0);
            }
            self.awake.push(a);
        }
        r
    }
    /// Posta e console di un worker.
    fn gather(&mut self, a: &mut Awake) {
        self.log.append(&mut a.it.log);
        self.post.extend(take(&mut a.it.host.mail).into_iter().map(|(to, bytes)| Letter { store: a.store.clone(), from: a.id, to, bytes }));
    }
    /// Un giro dei worker di un'origine: i nuovi si installano, quello che aspettava prende il posto del vecchio quando
    /// nessuna pagina lo usa più (`used`) o se non vuole aspettare, e chi ha del lavoro rimasto fa un passo.
    pub fn turn(&mut self, port: &mut impl Port, store: &Shared, used: bool) {
        let list = |s: u8| -> Vec<(u32, String)> { store.borrow().workers.iter().filter(|w| w.state == s).map(|w| (w.id, w.scope.clone())).collect() };
        for (id, _) in list(NEW) {
            if self.event(port, store, id, "swInstall", |_| Vec::new(), |_, _| ()).is_some() {
                store.borrow_mut().workers.iter_mut().filter(|w| w.id == id).for_each(|w| w.state = WAITING);
            } else {
                store.borrow_mut().workers.retain(|w| w.id != id);
                self.awake.retain(|a| !a.is(store, id));
            }
            self.post.push(Letter { store: store.clone(), from: id, to: 0, bytes: b"s".to_vec() });
        }
        for (id, scope) in list(WAITING) {
            let old: Vec<u32> = store.borrow().workers.iter().filter(|w| w.scope == scope && w.state == ACTIVE).map(|w| w.id).collect();
            if old.is_empty() || !used || self.awake.iter().any(|a| a.is(store, id) && a.it.host.skip) {
                self.awake.retain(|a| !old.iter().any(|o| a.is(store, *o)));
                let v = &mut store.borrow_mut().workers;
                v.retain(|w| !old.contains(&w.id));
                v.iter_mut().filter(|w| w.id == id).for_each(|w| w.state = ACTIVE);
                self.post.push(Letter { store: store.clone(), from: id, to: 0, bytes: b"s".to_vec() });
            } else {
                continue;
            }
            self.event(port, store, id, "swActivate", |_| Vec::new(), |_, _| ());
        }
        let mut all = take(&mut self.awake);
        all.retain_mut(|a| {
            if !Rc::ptr_eq(&a.store, store) {
                return true;
            }
            let base = a.it.temps.len();
            a.it.set_clock(port.now());
            a.it.fresh();
            a.it.host.pages = port.pages(store);
            let next = a.it.next_fetch();
            let busy = next.is_some();
            if let Some(f) = next {
                let id = f.id;
                let r = a.answer(port, f);
                a.it.arrived(id, r);
            }
            // `vclock` va avanti solo con gli eventi: qui passa anche il tempo di tutti
            let more = a.it.fire(a.it.vclock + 16.0, true);
            a.it.temps.truncate(base);
            self.gather(a);
            a.last += 16.0;
            a.it.halt.is_none() && (busy || more || a.last - a.it.now_ms < IDLE)
        });
        self.awake = all;
    }
    /// Chiede al worker di una pagina (o, per aprirne una, a quello che copre l'indirizzo) di rispondere; `None` = non
    /// c'è, o lascia fare alla rete. `from` = il numero della pagina.
    pub fn fetch(&mut self, port: &mut impl Port, store: &Shared, page: &Url, from: u32, f: &Fetch) -> Option<Result<Answer, String>> {
        let id = store.borrow().worker_for(&page.path())?.id;
        let mut asked = false;
        let r = self.event(port, store, id, "swFetch", |it| {
            asked = true;
            it.worker_request(from, f)
        }, |it, v| if let Value::Null = v { None } else { Some(it.worker_answer(&v)) });
        match r {
            Some(None) => None,
            Some(Some(Some(mut a))) => {
                if a.url.is_empty() {
                    a.url = f.url.clone();
                }
                Some(Ok(a))
            }
            // non si è acceso: come se non ci fosse
            None if !asked => None,
            _ => Some(Err("Failed to fetch".to_string())),
        }
    }
    /// Una lettera di una pagina.
    pub fn letter(&mut self, port: &mut impl Port, store: &Shared, id: u32, from: u32, b: Vec<u8>) {
        self.event(port, store, id, "swLetter", |it| alloc::vec![Value::Int(from as i32), it.new_view(U8, b)], |_, _| ());
    }
    /// Le lettere per le pagine.
    pub fn taken(&mut self) -> Vec<Letter> {
        take(&mut self.post)
    }
}
