//! Interprete JavaScript (ad albero, senza JIT, senza `unsafe`): il linguaggio di base dei siti.
//! Supporta funzioni, chiusure, `let/const`, destrutturazione, template, spread, `try/catch`,
//! prototipi e i tipi nativi comuni (Array, String, Object, Math, JSON). Non ancora: classi,
//! generatori, async/Promise, espressioni regolari, Date, Map/Set.
//! Ogni esecuzione ha un tetto di passi e di profondità: uno script ostile non blocca il browser.
pub mod builtins;
pub mod date;
pub mod dom;
pub mod extras;
pub mod fetch;
pub mod lex;
pub mod math;
pub mod parse;
pub mod promise;
pub mod props;
pub mod proxy;
pub mod regex;
pub mod sosta;
pub mod storage;
pub mod webauthn;

use alloc::boxed::Box;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cell::RefCell;
use parse::{ClassDef, Expr, Func, Key, MKind, Pat, Prop, Stmt};

pub type ObjRef = Rc<RefCell<Obj>>;
pub type Res = Result<Value, Value>;
pub type Native = fn(&mut Interp, &Value, &[Value]) -> Res;

#[derive(Clone)]
pub enum Value {
    Undef,
    Null,
    Bool(bool),
    Num(f64),
    Str(Rc<str>),
    Obj(ObjRef),
}

pub enum Kind {
    Plain,
    Array(Vec<Value>),
    Func(Rc<Func>, Rc<Env>),
    Native(Native),
    /// funzione, this, argomenti già fissati
    Bound(Value, Value, Vec<Value>),
    /// Nodo del documento (bit alto = oggetto `style` di quel nodo).
    Host(usize),
    /// Proprietà con lettura/scrittura a funzione (`get x(){}` / `set x(v){}`).
    Accessor(Option<Value>, Option<Value>),
    /// Descrizione di una classe, tenuta dal suo costruttore nella proprietà nascosta `%class`.
    ClassRef(Rc<ClassDef>, Rc<Env>),
    Promise(promise::PState),
    Regex(Rc<regex::Regex>),
    /// Map o Set (true): coppie chiave/valore in ordine di inserimento.
    Coll(Vec<(Value, Value)>, bool),
    /// `localStorage` (false) o `sessionStorage` (true): le chiavi sono proprietà.
    Storage(bool),
    /// `new Proxy(bersaglio, gestore)`.
    Proxy(Value, Value),
}

pub struct Obj {
    pub props: Vec<(Rc<str>, Value)>,
    /// Attributi non predefiniti (bit di `props::NW/NE/NC`); `%ne` = non estensibile.
    pub attrs: Vec<(Rc<str>, u8)>,
    pub proto: Option<ObjRef>,
    pub kind: Kind,
}

pub struct Env {
    vars: RefCell<Vec<(Rc<str>, Value, bool)>>,
    parent: Option<Rc<Env>>,
    func: bool,
    /// Dentro un `with` (questo o un ambiente sopra): i nomi si cercano anche nell'oggetto.
    with: bool,
}

impl Env {
    fn new(parent: Option<Rc<Env>>, func: bool) -> Rc<Env> {
        let with = parent.as_ref().is_some_and(|p| p.with);
        Rc::new(Env { vars: RefCell::new(Vec::new()), parent, func, with })
    }
    pub(crate) fn declare(&self, name: &str, v: Value, mutable: bool) {
        let mut vars = self.vars.borrow_mut();
        match vars.iter_mut().find(|x| &*x.0 == name) {
            Some(x) => {
                x.1 = v;
                x.2 = mutable;
            }
            None => vars.push((name.into(), v, mutable)),
        }
    }
    fn get(&self, name: &str) -> Option<Value> {
        let mut e = self;
        loop {
            if let Some(x) = e.vars.borrow().iter().rev().find(|x| &*x.0 == name) {
                return Some(x.1.clone());
            }
            e = e.parent.as_deref()?;
        }
    }
    fn get_own(&self, name: &str) -> Option<Value> {
        self.vars.borrow().iter().rev().find(|x| &*x.0 == name).map(|x| x.1.clone())
    }
    fn set_own(&self, name: &str, v: &Value) -> Option<bool> {
        let mut vars = self.vars.borrow_mut();
        let x = vars.iter_mut().rev().find(|x| &*x.0 == name)?;
        if !x.2 {
            return Some(false);
        }
        x.1 = v.clone();
        Some(true)
    }
    /// Some(true) = assegnato, Some(false) = costante, None = non dichiarata.
    fn set(&self, name: &str, v: &Value) -> Option<bool> {
        let mut e = self;
        loop {
            if let Some(x) = e.vars.borrow_mut().iter_mut().rev().find(|x| &*x.0 == name) {
                if !x.2 {
                    return Some(false);
                }
                x.1 = v.clone();
                return Some(true);
            }
            e = e.parent.as_deref()?;
        }
    }
    fn func_scope(self: &Rc<Env>) -> Rc<Env> {
        let mut e = self.clone();
        while !e.func {
            match e.parent.clone() {
                Some(p) => e = p,
                None => break,
            }
        }
        e
    }
}

pub struct Protos {
    pub object: ObjRef,
    pub function: ObjRef,
    pub array: ObjRef,
    pub string: ObjRef,
    pub number: ObjRef,
    pub boolean: ObjRef,
}

enum Flow {
    Normal,
    Break,
    Continue,
    BreakL(String),
    ContinueL(String),
    Return(Value),
}

/// Iteratore in corso (vedi `Interp::get_iter`).
enum IterRec {
    Snap(Vec<Value>, usize),
    Proto(Value, Value),
    Async(Value, Value),
}

/// Esito di un giro di ciclo.
enum Ctl {
    Go,
    Stop,
    Out(Flow),
}

pub struct Interp {
    pub global: Rc<Env>,
    pub protos: Protos,
    /// Uscita di `console.*`, una riga per chiamata.
    pub log: Vec<String>,
    /// Funzioni di `setTimeout` in attesa: (scadenza sull'orologio virtuale, id, funzione, argomenti).
    pub timers: Vec<(f64, u32, Value, Vec<Value>)>,
    /// Orologio virtuale dei timer in ms (avanza a ogni timer eseguito, e con lui `Date.now()`).
    pub vclock: f64,
    pub(crate) next_timer: u32,
    pub steps: u64,
    pub max_steps: u64,
    pub max_depth: u32,
    depth: u32,
    pub rng: u64,
    last: Value,
    /// Documento della pagina, modificato dagli script.
    pub doc: crate::dom::Document,
    pub listeners: Vec<dom::Listener>,
    pub(crate) wrappers: alloc::collections::BTreeMap<usize, ObjRef>,
    pub(crate) dom_proto: Option<ObjRef>,
    pub(crate) style_proto: Option<ObjRef>,
    pub(crate) nodelist_proto: Option<ObjRef>,
    /// `<script>` già partiti (dal parser o aggiunti dalla pagina): non ripartono.
    pub(crate) started: alloc::collections::BTreeSet<usize>,
    /// Lavori in coda delle promesse (microtask).
    pub micro: alloc::collections::VecDeque<promise::Job>,
    pub promise_proto: Option<ObjRef>,
    pub regexp_proto: Option<ObjRef>,
    /// Ora corrente in millisecondi Unix (la dà il sistema; serve a `Date`).
    pub now_ms: f64,
    /// Origine della pagina (`https://sito`), per `navigator.credentials` (vuota = nessuna).
    pub origin: String,
    /// Richieste di `fetch` in attesa: le esegue il browser con la sua rete (`fetch::respond`).
    pub requests: Vec<fetch::Fetch>,
    /// Memoria dell'origine della pagina (localStorage, Cache API, worker) e quella della scheda (sessionStorage).
    pub store: Option<crate::storage::Shared>,
    pub session: Option<crate::storage::Shared>,
    /// `navigator.onLine`.
    pub online: bool,
    /// Rete del browser per un `await` che aspetta un `fetch`: la mette `with_net` solo per la durata
    /// di una chiamata (il puntatore non esce da lì).
    pub net: Option<*mut (dyn FnMut(&mut Interp) + 'static)>,
    /// Generatori in esecuzione: i valori di `yield` raccolti. Un generatore gira tutto alla
    /// chiamata (al massimo `GEN_MAX` valori), poi si legge con `next()`: niente coroutine.
    gens: Vec<Vec<Value>>,
    syms: u32,
    /// Etichette in attesa del prossimo ciclo (`a: for …`).
    labels: Vec<String>,
    /// `new.target` in attesa di essere preso dalla funzione appena chiamata da `new`.
    nt: Option<Value>,
    /// Il codice in esecuzione è strict.
    strict: bool,
    /// L'oggetto globale (`window`/`globalThis`): le sue proprietà e i globali dichiarati sono la stessa cosa.
    pub(crate) gobj: Option<ObjRef>,
    /// Indirizzo della pagina (per `location`); vuoto = `about:blank`.
    pub url: String,
    /// Finestra della pagina in px (per `innerWidth` e `matchMedia`).
    pub viewport: (f32, f32),
    /// Dove fermarsi, per chi prova un programma.
    sosta: Option<Box<sosta::Sosta>>,
}

const GEN_MAX: usize = 10_000;
const GEN_STOP: &str = "\u{0}gen";
const OPT_STOP: &str = "\u{0}oc";

fn gen_next(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let i = match it.get(this, "__i")? {
        Value::Num(n) => n as usize,
        _ => 0,
    };
    let items = it.get(this, "__items")?;
    let v = match &items {
        Value::Obj(o) => match &o.borrow().kind {
            Kind::Array(x) => x.get(i).cloned(),
            _ => None,
        },
        _ => None,
    };
    let r = it.new_obj();
    let done = v.is_none();
    let mut v = v;
    if !done {
        it.put(this, "__i", Value::Num(i as f64 + 1.0))?;
    } else {
        // finita: la prima volta `value` è il valore di `return`
        v = Some(it.get(this, "__ret")?);
        it.put(this, "__ret", Value::Undef)?;
    }
    it.put(&r, "value", v.unwrap_or(Value::Undef))?;
    it.put(&r, "done", Value::Bool(done))?;
    Ok(r)
}

fn gen_return(it: &mut Interp, this: &Value, a: &[Value]) -> Res {
    it.put(this, "__i", Value::Num(f64::MAX))?;
    let r = it.new_obj();
    it.put(&r, "value", a.first().cloned().unwrap_or(Value::Undef))?;
    it.put(&r, "done", Value::Bool(true))?;
    Ok(r)
}

fn gen_self(_it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    Ok(this.clone())
}

fn sym_ctor(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let d = match a.first() {
        Some(v) => it.to_str(v)?,
        None => String::new(),
    };
    Ok(it.symbol(&d))
}

/// `Symbol` con `Symbol.iterator` e `Symbol.asyncIterator` (chiavi fisse).
fn eval_global(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    match a.first() {
        Some(Value::Str(s)) => {
            let g = it.global.clone();
            it.eval_in(s, &g)
        }
        Some(v) => Ok(v.clone()),
        None => Ok(Value::Undef),
    }
}

pub(crate) fn install_symbol(it: &mut Interp) {
    let ev = it.make_fn(eval_global);
    it.global.declare("eval", ev, true);
    let s = it.make_fn(sym_ctor);
    let _ = it.put(&s, "iterator", Interp::str("@@iterator"));
    let _ = it.put(&s, "asyncIterator", Interp::str("@@asyncIterator"));
    it.global.declare("Symbol", s, true);
}

/// Esegue `f` con la rete `net` a disposizione degli `await` (vedi `Interp::net`).
pub fn with_net<R>(it: &mut Interp, net: &mut dyn FnMut(&mut Interp), f: impl FnOnce(&mut Interp) -> R) -> R {
    let p: *mut (dyn FnMut(&mut Interp) + '_) = net;
    // SAFETY: il puntatore vive solo dentro questa chiamata e si toglie prima di uscire.
    it.net = Some(unsafe { core::mem::transmute::<*mut (dyn FnMut(&mut Interp) + '_), *mut (dyn FnMut(&mut Interp) + 'static)>(p) });
    let r = f(it);
    it.net = None;
    r
}

/// Descrizione di un simbolo (le chiavi-simbolo sono stringhe `@@n:descrizione` o `@@nome`).
pub fn sym_desc(s: &str) -> String {
    let r = &s[2..];
    match r.split_once(':') {
        Some((n, d)) if n.bytes().all(|c| c.is_ascii_digit()) => d.to_string(),
        _ => format!("Symbol.{r}"),
    }
}

pub fn num_str(n: f64) -> String {
    if n.is_nan() {
        "NaN".into()
    } else if n.is_infinite() {
        if n > 0.0 { "Infinity".into() } else { "-Infinity".into() }
    } else if n == 0.0 {
        "0".into()
    } else {
        // cifre più corte che tornano indietro (`{:e}`), poi la forma di Number::toString
        let e = format!("{:e}", n.abs());
        let (m, x) = e.split_once('e').unwrap_or((&e, "0"));
        let digits: String = m.chars().filter(|c| *c != '.').collect();
        let k = digits.len() as i32;
        let np = x.parse::<i32>().unwrap_or(0) + 1;
        let body = if k <= np && np <= 21 {
            format!("{digits}{}", "0".repeat((np - k) as usize))
        } else if 0 < np && np <= 21 {
            format!("{}.{}", &digits[..np as usize], &digits[np as usize..])
        } else if -6 < np && np <= 0 {
            format!("0.{}{digits}", "0".repeat((-np) as usize))
        } else {
            let sign = if np - 1 < 0 { '-' } else { '+' };
            if k == 1 { format!("{digits}e{sign}{}", (np - 1).abs()) } else { format!("{}.{}e{sign}{}", &digits[..1], &digits[1..], (np - 1).abs()) }
        };
        if n < 0.0 { format!("-{body}") } else { body }
    }
}

pub fn str_num(s: &str) -> f64 {
    let t = s.trim();
    if t.is_empty() {
        return 0.0;
    }
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return u64::from_str_radix(h, 16).map_or(f64::NAN, |v| v as f64);
    }
    match t {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    if t.chars().any(|c| c.is_alphabetic() && c != 'e' && c != 'E') {
        return f64::NAN;
    }
    t.parse::<f64>().unwrap_or(f64::NAN)
}

pub fn to_i32(n: f64) -> i32 {
    if !n.is_finite() {
        return 0;
    }
    (n as i64) as i32
}

impl Interp {
    pub fn new() -> Self {
        let obj = |proto: Option<ObjRef>| Rc::new(RefCell::new(Obj { props: Vec::new(), attrs: Vec::new(), proto, kind: Kind::Plain }));
        let object = obj(None);
        let mk = || obj(Some(object.clone()));
        let protos = Protos { function: mk(), array: mk(), string: mk(), number: mk(), boolean: mk(), object: object.clone() };
        let mut it = Interp {
            global: Env::new(None, true),
            protos,
            log: Vec::new(),
            timers: Vec::new(),
            vclock: 0.0,
            next_timer: 0,
            steps: 0,
            max_steps: 5_000_000,
            max_depth: 80,
            depth: 0,
            rng: 0x2545_F491_4F6C_DD1D,
            last: Value::Undef,
            doc: crate::dom::Document::new(),
            listeners: Vec::new(),
            wrappers: alloc::collections::BTreeMap::new(),
            dom_proto: None,
            style_proto: None,
            nodelist_proto: None,
            started: alloc::collections::BTreeSet::new(),
            micro: alloc::collections::VecDeque::new(),
            promise_proto: None,
            regexp_proto: None,
            now_ms: 0.0,
            origin: String::new(),
            requests: Vec::new(),
            store: None,
            session: None,
            online: true,
            net: None,
            gens: Vec::new(),
            syms: 0,
            labels: Vec::new(),
            nt: None,
            strict: false,
            gobj: None,
            url: String::new(),
            viewport: (1280.0, 800.0),
            sosta: None,
        };
        builtins::install(&mut it);
        promise::install(&mut it);
        extras::install(&mut it);
        proxy::install(&mut it);
        date::install(&mut it);
        math::install(&mut it);
        math::install_uri(&mut it);
        install_symbol(&mut it);
        props::install(&mut it);
        // oggetto globale: copia dei globali, `globalThis` e `this` di primo livello
        let g = it.new_obj();
        let _ = it.put(&g, "globalThis", g.clone());
        it.global.declare("globalThis", g.clone(), true);
        it.global.declare("this", g.clone(), true);
        if let Value::Obj(o) = &g {
            it.gobj = Some(o.clone());
        }
        it.sync_global_obj();
        it.run_prelude();
        it.sync_global_obj();
        it
    }

    /// Copia nell'oggetto globale i globali che ancora non vi compaiono.
    fn sync_global_obj(&mut self) {
        let Some(Value::Obj(g)) = self.global.get("globalThis") else { return };
        let vars: Vec<(Rc<str>, Value)> = self.global.vars.borrow().iter().filter(|x| &*x.0 != "this").map(|x| (x.0.clone(), x.1.clone())).collect();
        for (n, v) in vars {
            if !g.borrow().props.iter().any(|p| p.0 == n) {
                g.borrow_mut().props.push((n.clone(), v));
                g.borrow_mut().set_attr(&n, props::NE);
            }
        }
    }

    /// Funzioni di libreria scritte in JS (`prelude.js`): coda lunga di metodi e globali.
    fn run_prelude(&mut self) {
        if let Ok(p) = parse::parse_program(include_str!("prelude.js")) {
            let g = self.global.clone();
            self.max_steps = 5_000_000;
            for s in &p {
                let _ = self.exec(s, &g);
            }
            self.steps = 0;
            self.log.clear();
        }
    }

    /// Variabile globale non dichiarata: cerca tra le proprietà dell'oggetto globale.
    fn global_prop(&mut self, n: &str) -> Option<Value> {
        let Value::Obj(g) = self.global.get("globalThis")? else { return None };
        let v = g.borrow().props.iter().find(|p| &*p.0 == n).map(|p| p.1.clone());
        v
    }

    // ---- creazione di valori ----
    pub fn new_obj(&self) -> Value {
        Value::Obj(Rc::new(RefCell::new(Obj { props: Vec::new(), attrs: Vec::new(), proto: Some(self.protos.object.clone()), kind: Kind::Plain })))
    }
    pub fn new_array(&self, v: Vec<Value>) -> Value {
        Value::Obj(Rc::new(RefCell::new(Obj { props: Vec::new(), attrs: Vec::new(), proto: Some(self.protos.array.clone()), kind: Kind::Array(v) })))
    }
    pub fn make_fn(&self, f: Native) -> Value {
        Value::Obj(Rc::new(RefCell::new(Obj { props: Vec::new(), attrs: Vec::new(), proto: Some(self.protos.function.clone()), kind: Kind::Native(f) })))
    }
    pub fn str(s: &str) -> Value {
        Value::Str(s.into())
    }
    /// Valore d'errore pronto da lanciare (`Err(it.err("TypeError", "…"))`).
    pub fn err(&mut self, kind: &str, msg: &str) -> Value {
        let proto = match self.global.get(kind) {
            Some(c) => self.get(&c, "prototype").ok(),
            None => None,
        };
        let e = self.new_obj();
        if let (Value::Obj(o), Some(Value::Obj(p))) = (&e, proto) {
            o.borrow_mut().proto = Some(p);
        }
        if !matches!(&e, Value::Obj(o) if o.borrow().proto.as_ref().is_some_and(|p| p.borrow().props.iter().any(|x| &*x.0 == "name"))) {
            let _ = self.put(&e, "name", Interp::str(kind));
        }
        if let Value::Obj(o) = &e {
            let mut b = o.borrow_mut();
            if !msg.is_empty() {
                b.props.push(("message".into(), Interp::str(msg)));
                b.set_attr("message", props::NE);
            }
            b.props.push(("stack".into(), Interp::str(&format!("{kind}: {msg}\n    at <anonymous>"))));
            b.set_attr("stack", props::NE);
        }
        e
    }

    // ---- proprietà ----
    fn ensure_proto(&mut self, o: &ObjRef) {
        let need = {
            let b = o.borrow();
            matches!(&b.kind, Kind::Func(f, _) if !f.arrow) && !b.props.iter().any(|(k, _)| &**k == "prototype")
        };
        if need {
            let p = self.new_obj();
            let _ = self.put(&p, "constructor", Value::Obj(o.clone()));
            if let Value::Obj(po) = &p {
                po.borrow_mut().set_attr("constructor", props::NE);
            }
            let mut b = o.borrow_mut();
            b.props.push(("prototype".into(), p));
            b.set_attr("prototype", props::NE | props::NC);
        }
    }

    pub fn get(&mut self, v: &Value, key: &str) -> Res {
        match v {
            Value::Obj(o) => {
                if let Some((t, h)) = proxy::parts(o) {
                    return proxy::get(self, t, h, key, v);
                }
                if self.gobj.as_ref().is_some_and(|g| Rc::ptr_eq(g, o)) && key != "this" {
                    if let Some(x) = self.global.get_own(key) {
                        return Ok(x);
                    }
                }
                let st = if let Kind::Storage(s) = o.borrow().kind { Some(s) } else { None };
                if let Some(r) = st.and_then(|s| storage::prop_get(self, s, key)) {
                    return Ok(r);
                }
                let host = if let Kind::Host(n) = o.borrow().kind { Some(n) } else { None };
                if let Some(n) = host {
                    if let Some(r) = dom::host_get(self, n, key) {
                        return r;
                    }
                }
                if key == "prototype" {
                    self.ensure_proto(o);
                }
                let mut cur = o.clone();
                loop {
                    let (found, next) = {
                        let b = cur.borrow();
                        if let Kind::Array(a) = &b.kind {
                            if key == "length" {
                                return Ok(Value::Num(a.len() as f64));
                            }
                            if let Ok(i) = key.parse::<usize>() {
                                let x = a.get(i).cloned().unwrap_or(Value::Undef);
                                drop(b);
                                return self.resolve(x, v);
                            }
                        }
                        if let (Kind::Coll(c, _), "size") = (&b.kind, key) {
                            return Ok(Value::Num(c.len() as f64));
                        }
                        match b.props.iter().find(|(k, _)| &**k == key) {
                            Some((_, x)) => (Some(x.clone()), None),
                            None => {
                                if let Some(r) = props::virt(&b, key) {
                                    return Ok(r);
                                }
                                (None, b.proto.clone())
                            }
                        }
                    };
                    if let Some(x) = found {
                        return self.resolve(x, v);
                    }
                    match next {
                        Some(n) => cur = n,
                        None => return Ok(Value::Undef),
                    }
                }
            }
            Value::Str(s) => {
                if s.starts_with("@@") && key == "description" {
                    return Ok(Value::Str(sym_desc(s).into()));
                }
                if key == "length" {
                    return Ok(Value::Num(s.chars().count() as f64));
                }
                if let Ok(i) = key.parse::<usize>() {
                    return Ok(s.chars().nth(i).map_or(Value::Undef, |c| Value::Str(c.to_string().into())));
                }
                let p = Value::Obj(self.protos.string.clone());
                self.get(&p, key)
            }
            Value::Num(_) => {
                let p = Value::Obj(self.protos.number.clone());
                self.get(&p, key)
            }
            Value::Bool(_) => {
                let p = Value::Obj(self.protos.boolean.clone());
                self.get(&p, key)
            }
            Value::Undef | Value::Null => {
                let w = if matches!(v, Value::Null) { "null" } else { "undefined" };
                Err(self.err("TypeError", &format!("Cannot read properties of {w} (reading '{key}')")))
            }
        }
    }

    /// Se `x` è un accessor, lo esegue (`this` = chi è stato interrogato).
    fn resolve(&mut self, x: Value, this: &Value) -> Res {
        let g = match &x {
            Value::Obj(o) => match &o.borrow().kind {
                Kind::Accessor(g, _) => Some(g.clone()),
                _ => None,
            },
            _ => None,
        };
        match g {
            Some(Some(g)) => self.call(&g, this.clone(), Vec::new()),
            Some(None) => Ok(Value::Undef),
            None => Ok(x),
        }
    }

    /// Il setter di `key` lungo la catena dei prototipi (None se c'è una proprietà normale o niente).
    fn find_setter(&self, o: &ObjRef, key: &str) -> Option<Option<Value>> {
        let mut cur = o.clone();
        loop {
            let next = {
                let b = cur.borrow();
                if let Some((_, x)) = b.props.iter().find(|(k, _)| &**k == key) {
                    return match x {
                        Value::Obj(ao) => match &ao.borrow().kind {
                            Kind::Accessor(_, s) => Some(s.clone()),
                            _ => None,
                        },
                        _ => None,
                    };
                }
                b.proto.clone()
            };
            cur = next?;
        }
    }

    /// Definisce (o completa) un accessor su `target`.
    pub fn define_accessor(&mut self, target: &ObjRef, key: &str, get: Option<Value>, set: Option<Value>) {
        let mut b = target.borrow_mut();
        if let Some((_, Value::Obj(ao))) = b.props.iter().find(|(k, _)| &**k == key) {
            if let Kind::Accessor(g, s) = &mut ao.borrow_mut().kind {
                if get.is_some() {
                    *g = get;
                }
                if set.is_some() {
                    *s = set;
                }
                return;
            }
        }
        let ao = Value::Obj(Rc::new(RefCell::new(Obj { props: Vec::new(), attrs: Vec::new(), proto: None, kind: Kind::Accessor(get, set) })));
        b.props.retain(|(k, _)| &**k != key);
        b.props.push((key.into(), ao));
    }

    pub fn put(&mut self, t: &Value, key: &str, val: Value) -> Result<(), Value> {
        match t {
            Value::Obj(o) => {
                if let Some((pt, h)) = proxy::parts(o) {
                    return proxy::put(self, pt, h, key, val, t);
                }
                if self.gobj.as_ref().is_some_and(|g| Rc::ptr_eq(g, o)) && key != "this" {
                    match self.global.set_own(key, &val) {
                        Some(true) => {
                            if let Some(p) = o.borrow_mut().props.iter_mut().find(|p| &*p.0 == key) {
                                p.1 = val;
                            }
                            return Ok(());
                        }
                        Some(false) => return Ok(()),
                        None => {}
                    }
                }
                let st = if let Kind::Storage(s) = o.borrow().kind { Some(s) } else { None };
                if let Some(r) = st.and_then(|s| storage::prop_put(self, s, key, &val)) {
                    return r;
                }
                let host = if let Kind::Host(n) = o.borrow().kind { Some(n) } else { None };
                if let Some(n) = host {
                    if let Some(r) = dom::host_put(self, n, key, &val) {
                        return r;
                    }
                }
                if !matches!(o.borrow().kind, Kind::Array(_)) {
                    if let Some(setter) = self.find_setter(o, key) {
                        if let Some(f) = setter {
                            self.call(&f, t.clone(), alloc::vec![val])?;
                        } else if self.strict {
                            return Err(self.err("TypeError", &format!("Cannot set property {key} which has only a getter")));
                        }
                        return Ok(());
                    }
                }
                if !o.borrow().attrs.is_empty() && !o.borrow().can_put(key) {
                    return if self.strict { Err(self.err("TypeError", &format!("Cannot assign to read only property '{key}'"))) } else { Ok(()) };
                }
                let mut b = o.borrow_mut();
                if let Kind::Array(a) = &mut b.kind {
                    if key == "length" {
                        let n = match val {
                            Value::Num(n) if n >= 0.0 && n < 1e7 => n as usize,
                            _ => 0,
                        };
                        a.resize(n, Value::Undef);
                        return Ok(());
                    }
                    if let Ok(i) = key.parse::<usize>() {
                        if i > a.len() + 10_000_000 {
                            drop(b);
                            return Err(self.err("RangeError", "indice troppo grande"));
                        }
                        if i >= a.len() {
                            a.resize(i + 1, Value::Undef);
                        }
                        a[i] = val;
                        return Ok(());
                    }
                }
                match b.props.iter_mut().find(|(k, _)| &**k == key) {
                    Some(p) => p.1 = val,
                    None => b.props.push((key.into(), val)),
                }
                Ok(())
            }
            Value::Undef | Value::Null => Err(self.err("TypeError", &format!("Cannot set properties of undefined (setting '{key}')"))),
            _ => Ok(()),
        }
    }

    pub fn key_of(&mut self, k: &Value) -> Result<Rc<str>, Value> {
        match k {
            Value::Str(s) => Ok(s.clone()),
            other => Ok(self.to_str(other)?.into()),
        }
    }

    fn get_val(&mut self, o: &Value, k: &Value) -> Res {
        if let (Value::Obj(ob), Value::Num(n)) = (o, k) {
            if let Kind::Array(a) = &ob.borrow().kind {
                if *n >= 0.0 && *n == (*n as usize) as f64 {
                    return Ok(a.get(*n as usize).cloned().unwrap_or(Value::Undef));
                }
            }
        }
        let key = self.key_of(k)?;
        self.get(o, &key)
    }

    pub fn own_keys(&self, o: &ObjRef) -> Vec<Rc<str>> {
        if let Some((Value::Obj(t), _)) = proxy::parts(o) {
            return self.own_keys(&t);
        }
        let b = o.borrow();
        if let Kind::Host(n) = b.kind {
            if n & dom::DATASET != 0 && n != dom::WINDOW {
                return dom::dataset_keys(&self.doc, n & !dom::DATASET).into_iter().map(|k| Rc::from(k.as_str())).collect();
            }
        }
        let mut v: Vec<Rc<str>> = Vec::new();
        if let Kind::Array(a) = &b.kind {
            v.extend((0..a.len()).map(|i| Rc::from(i.to_string().as_str())));
        }
        v.extend(b.props.iter().filter(|(k, _)| &**k != "prototype" && &**k != "constructor" && !k.starts_with("__") && !k.starts_with('%') && !k.starts_with('#') && !k.starts_with("@@") && b.attr(k) & props::NE == 0).map(|(k, _)| k.clone()));
        props::order_keys(v)
    }

    // ---- conversioni ----
    pub fn is_callable(v: &Value) -> bool {
        matches!(v, Value::Obj(o) if match &o.borrow().kind { Kind::Func(..) | Kind::Native(_) | Kind::Bound(..) => true, Kind::Proxy(t, _) => Interp::is_callable(t), _ => false })
    }

    pub fn truthy(v: &Value) -> bool {
        match v {
            Value::Undef | Value::Null => false,
            Value::Bool(b) => *b,
            Value::Num(n) => *n != 0.0 && !n.is_nan(),
            Value::Str(s) => !s.is_empty(),
            Value::Obj(_) => true,
        }
    }

    pub fn to_num(&mut self, v: &Value) -> f64 {
        match v {
            Value::Undef => f64::NAN,
            Value::Null => 0.0,
            Value::Bool(b) => *b as u8 as f64,
            Value::Num(n) => *n,
            Value::Str(s) => str_num(s),
            Value::Obj(_) => self.to_numeric(v).unwrap_or(f64::NAN),
        }
    }

    /// `ToNumber` che propaga le eccezioni di `valueOf`/`toString`.
    pub fn to_numeric(&mut self, v: &Value) -> Result<f64, Value> {
        match v {
            Value::Obj(_) => {
                let p = self.to_primitive(v, "number")?;
                Ok(self.to_num(&p))
            }
            _ => Ok(self.to_num(v)),
        }
    }

    /// `ToPrimitive`: `[Symbol.toPrimitive]`, poi `valueOf`/`toString` nell'ordine dell'indizio.
    pub fn to_primitive(&mut self, v: &Value, hint: &str) -> Res {
        if !matches!(v, Value::Obj(_)) {
            return Ok(v.clone());
        }
        let ex = self.get(v, "@@toPrimitive")?;
        if !matches!(ex, Value::Undef | Value::Null) {
            if !Interp::is_callable(&ex) {
                return Err(self.err("TypeError", "@@toPrimitive non è una funzione"));
            }
            let r = self.call(&ex, v.clone(), alloc::vec![Interp::str(hint)])?;
            return if matches!(r, Value::Obj(_)) { Err(self.err("TypeError", "Cannot convert object to primitive value")) } else { Ok(r) };
        }
        let hint = if hint == "default" && matches!(v, Value::Obj(o) if o.borrow().props.iter().any(|p| &*p.0 == "__t")) { "string" } else { hint };
        let order = if hint == "string" { ["toString", "valueOf"] } else { ["valueOf", "toString"] };
        for m in order {
            let f = self.get(v, m)?;
            if Interp::is_callable(&f) {
                let r = self.call(&f, v.clone(), Vec::new())?;
                if !matches!(r, Value::Obj(_)) {
                    return Ok(r);
                }
            }
        }
        Err(self.err("TypeError", "Cannot convert object to primitive value"))
    }

    pub fn to_str(&mut self, v: &Value) -> Result<String, Value> {
        Ok(match v {
            Value::Undef => "undefined".into(),
            Value::Null => "null".into(),
            Value::Bool(b) => b.to_string(),
            Value::Num(n) => num_str(*n),
            Value::Str(s) => s.to_string(),
            Value::Obj(o) => {
                if let Kind::Array(a) = &o.borrow().kind {
                    let a = a.clone();
                    let mut out = String::new();
                    for (i, x) in a.iter().enumerate() {
                        if i > 0 {
                            out.push(',');
                        }
                        if !matches!(x, Value::Undef | Value::Null) {
                            out.push_str(&self.to_str(x)?);
                        }
                    }
                    return Ok(out);
                }
                let p = self.to_primitive(v, "string")?;
                self.to_str(&p)?
            }
        })
    }

    pub fn type_of(v: &Value) -> &'static str {
        match v {
            Value::Str(s) if s.starts_with("@@") => "symbol",
            Value::Undef => "undefined",
            Value::Null => "object",
            Value::Bool(_) => "boolean",
            Value::Num(_) => "number",
            Value::Str(_) => "string",
            Value::Obj(_) if Interp::is_callable(v) => "function",
            Value::Obj(_) => "object",
        }
    }

    pub fn strict_eq(a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Undef, Value::Undef) | (Value::Null, Value::Null) => true,
            (Value::Bool(x), Value::Bool(y)) => x == y,
            (Value::Num(x), Value::Num(y)) => x == y,
            (Value::Str(x), Value::Str(y)) => x == y,
            (Value::Obj(x), Value::Obj(y)) => Rc::ptr_eq(x, y),
            _ => false,
        }
    }

    fn loose_eq(&mut self, a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Undef | Value::Null, Value::Undef | Value::Null) => true,
            (Value::Undef | Value::Null, _) | (_, Value::Undef | Value::Null) => false,
            (Value::Obj(_), Value::Obj(_)) => Interp::strict_eq(a, b),
            (Value::Obj(_), _) => match self.to_primitive(a, "default") {
                Ok(p) => self.loose_eq(&p, b),
                Err(_) => false,
            },
            (_, Value::Obj(_)) => self.loose_eq(b, a),
            (Value::Str(x), Value::Str(y)) => x == y,
            _ => self.to_num(a) == self.to_num(b),
        }
    }

    fn binop(&mut self, op: &str, a: Value, b: Value) -> Res {
        if let (Value::Num(x), Value::Num(y)) = (&a, &b) {
            let (x, y) = (*x, *y);
            match op {
                "+" => return Ok(Value::Num(x + y)),
                "-" => return Ok(Value::Num(x - y)),
                "*" => return Ok(Value::Num(x * y)),
                "<" => return Ok(Value::Bool(x < y)),
                ">" => return Ok(Value::Bool(x > y)),
                "<=" => return Ok(Value::Bool(x <= y)),
                ">=" => return Ok(Value::Bool(x >= y)),
                "===" | "==" => return Ok(Value::Bool(x == y)),
                "!==" | "!=" => return Ok(Value::Bool(x != y)),
                _ => {}
            }
        }
        Ok(match op {
            "+" => {
                let (a, b) = (self.to_primitive(&a, "default")?, self.to_primitive(&b, "default")?);
                if matches!(a, Value::Str(_)) || matches!(b, Value::Str(_)) {
                    let mut s = self.to_str(&a)?;
                    s.push_str(&self.to_str(&b)?);
                    Value::Str(s.into())
                } else {
                    Value::Num(self.to_num(&a) + self.to_num(&b))
                }
            }
            "-" | "*" | "/" | "%" | "**" => {
                let (x, y) = (self.to_numeric(&a)?, self.to_numeric(&b)?);
                Value::Num(match op {
                    "-" => x - y,
                    "*" => x * y,
                    "/" => x / y,
                    "%" => x % y,
                    _ => builtins::pow(x, y),
                })
            }
            "==" => Value::Bool(self.loose_eq(&a, &b)),
            "!=" => Value::Bool(!self.loose_eq(&a, &b)),
            "===" => Value::Bool(Interp::strict_eq(&a, &b)),
            "!==" => Value::Bool(!Interp::strict_eq(&a, &b)),
            "<" | ">" | "<=" | ">=" => {
                if let (Value::Str(x), Value::Str(y)) = (&a, &b) {
                    return Ok(Value::Bool(match op {
                        "<" => x < y,
                        ">" => x > y,
                        "<=" => x <= y,
                        _ => x >= y,
                    }));
                }
                let (a, b) = (self.to_primitive(&a, "number")?, self.to_primitive(&b, "number")?);
                if let (Value::Str(x), Value::Str(y)) = (&a, &b) {
                    return Ok(Value::Bool(match op {
                        "<" => x < y,
                        ">" => x > y,
                        "<=" => x <= y,
                        _ => x >= y,
                    }));
                }
                let (x, y) = (self.to_num(&a), self.to_num(&b));
                Value::Bool(match op {
                    "<" => x < y,
                    ">" => x > y,
                    "<=" => x <= y,
                    _ => x >= y,
                })
            }
            "&" | "|" | "^" | "<<" | ">>" | ">>>" => {
                let (x, y) = (to_i32(self.to_numeric(&a)?), to_i32(self.to_numeric(&b)?));
                Value::Num(match op {
                    "&" => (x & y) as f64,
                    "|" => (x | y) as f64,
                    "^" => (x ^ y) as f64,
                    "<<" => x.wrapping_shl(y as u32 & 31) as f64,
                    ">>" => (x >> (y as u32 & 31)) as f64,
                    _ => ((x as u32) >> (y as u32 & 31)) as f64,
                })
            }
            "instanceof" => {
                if !matches!(b, Value::Obj(_)) {
                    return Err(self.err("TypeError", "Right-hand side of 'instanceof' is not callable"));
                }
                let hi = self.get(&b, "@@hasInstance")?;
                if Interp::is_callable(&hi) {
                    let r = self.call(&hi, b.clone(), alloc::vec![a])?;
                    return Ok(Value::Bool(Interp::truthy(&r)));
                }
                if !Interp::is_callable(&b) {
                    return Err(self.err("TypeError", "Right-hand side of 'instanceof' is not callable"));
                }
                let proto = self.get(&b, "prototype")?;
                let mut cur = match &a {
                    Value::Obj(o) => o.borrow().proto.clone(),
                    _ => None,
                };
                let mut found = false;
                while let Some(c) = cur {
                    if let Value::Obj(p) = &proto {
                        if Rc::ptr_eq(&c, p) {
                            found = true;
                            break;
                        }
                    }
                    cur = c.borrow().proto.clone();
                }
                Value::Bool(found)
            }
            "in" => {
                let key = self.key_of(&a)?;
                let mut cur = match &b {
                    Value::Obj(o) => Some(o.clone()),
                    _ => {
                        let t = Interp::type_of(&b);
                        return Err(self.err("TypeError", &format!("Cannot use 'in' operator to search for '{key}' in {t}")));
                    }
                };
                if let Value::Obj(o) = &b {
                    if let Some((t, h)) = proxy::parts(o) {
                        return proxy::has(self, t, h, &key).map(Value::Bool);
                    }
                    if self.gobj.as_ref().is_some_and(|g| Rc::ptr_eq(g, o)) && self.global.get_own(&key).is_some() {
                        return Ok(Value::Bool(true));
                    }
                    let host = if let Kind::Host(n) = o.borrow().kind { Some(n) } else { None };
                    if let Some(n) = host {
                        if dom::host_get(self, n, &key).is_some() {
                            return Ok(Value::Bool(true));
                        }
                    }
                }
                let mut found = false;
                while let Some(c) = cur {
                    if props::has_own_prop(&c, &key) {
                        found = true;
                        break;
                    }
                    cur = c.borrow().proto.clone();
                }
                Value::Bool(found)
            }
            _ => return Err(self.err("SyntaxError", &format!("operatore sconosciuto {op}"))),
        })
    }

    // ---- chiamate ----
    pub fn call(&mut self, f: &Value, this: Value, args: Vec<Value>) -> Res {
        let Value::Obj(fo) = f else {
            return Err(self.err("TypeError", "non è una funzione"));
        };
        enum C {
            N(Native),
            F(Rc<Func>, Rc<Env>),
            B(Value, Value, Vec<Value>),
        }
        let c = match &fo.borrow().kind {
            Kind::Native(n) => C::N(*n),
            Kind::Func(d, e) => C::F(d.clone(), e.clone()),
            Kind::Bound(f, t, a) => C::B(f.clone(), t.clone(), a.clone()),
            // Proxy di una funzione: si chiama il bersaglio (la trappola apply non c'è)
            Kind::Proxy(t, _) => C::B(t.clone(), this.clone(), Vec::new()),
            _ => return Err(Value::Undef),
        };
        match c {
            C::N(n) => n(self, &this, &args),
            C::B(f, t, mut a) => {
                a.extend(args);
                self.call(&f, t, a)
            }
            C::F(def, cenv) => {
                if self.depth >= self.max_depth {
                    return Err(self.err("RangeError", "Maximum call stack size exceeded"));
                }
                self.depth += 1;
                if def.is_gen {
                    self.gens.push(Vec::new());
                }
                let saved = core::mem::replace(&mut self.strict, def.strict);
                let this = if !def.strict && !def.arrow && matches!(this, Value::Undef | Value::Null) { self.global.get("globalThis").unwrap_or(Value::Undef) } else { this };
                let r = self.run_func(&def, &cenv, f, this, args);
                self.strict = saved;
                self.depth -= 1;
                if def.is_gen {
                    let items = self.gens.pop().unwrap_or_default();
                    let ret = match r {
                        Err(Value::Str(s)) if &*s == GEN_STOP => Value::Undef,
                        Err(e) => return Err(e),
                        Ok(v) => v,
                    };
                    let g = self.gen_iter(items);
                    let _ = self.put(&g, "__ret", ret);
                    return Ok(g);
                }
                if def.is_async {
                    let p = self.new_promise();
                    match r {
                        Ok(v) => self.resolve_with(&p, v),
                        Err(e) => self.settle(&p, true, e),
                    }
                    return Ok(Value::Obj(p));
                }
                r
            }
        }
    }

    fn run_func(&mut self, def: &Rc<Func>, cenv: &Rc<Env>, f: &Value, this: Value, args: Vec<Value>) -> Res {
        let env = Env::new(Some(cenv.clone()), true);
        if !def.arrow {
            env.declare("this", this, true);
            if let Some(nt) = self.nt.take() {
                env.declare("%nt", nt, true);
            }
            if def.uses_args {
                let a = self.new_array(args.clone());
                env.declare("arguments", a, true);
            }
            if def.bind_self {
                env.declare(&def.name, f.clone(), true);
            }
            self.class_start(f, &env)?;
        }
        for (i, (pat, default)) in def.params.iter().enumerate() {
            let mut v = args.get(i).cloned().unwrap_or(Value::Undef);
            if matches!(v, Value::Undef) {
                if let Some(d) = default {
                    v = self.eval(d, &env)?;
                    v = self.named_pat(pat, d, v);
                }
            }
            self.bind(pat, v, &env, None)?;
        }
        if let Some(r) = &def.rest {
            let rest = self.new_array(args.into_iter().skip(def.params.len()).collect());
            self.bind(r, rest, &env, None)?;
        }
        for n in &def.vars {
            if env.get_own(n).is_none() {
                env.declare(n, Value::Undef, true);
            }
        }
        self.hoist(&def.body, &env);
        for s in &def.body {
            match self.exec(s, &env)? {
                Flow::Return(v) => return Ok(v),
                Flow::Normal => {}
                _ => break,
            }
        }
        Ok(Value::Undef)
    }

    /// Costruttore di classe: inizializza i campi (per le classi senza genitore; le derivate lo fanno in `super()`).
    fn class_start(&mut self, f: &Value, env: &Rc<Env>) -> Result<(), Value> {
        let cls = match f {
            Value::Obj(fo) => fo.borrow().props.iter().find(|(k, _)| &**k == "%class").map(|(_, v)| v.clone()),
            _ => None,
        };
        if let Some(Value::Obj(co)) = cls {
            let derived = matches!(&co.borrow().kind, Kind::ClassRef(c, _) if c.parent.is_some());
            env.declare("%ctor", f.clone(), true);
            if !derived {
                let this = env.get("this").unwrap_or(Value::Undef);
                self.init_fields(f, &this)?;
            }
        }
        Ok(())
    }

    fn init_fields(&mut self, ctor: &Value, this: &Value) -> Result<(), Value> {
        let Value::Obj(fo) = ctor else { return Ok(()) };
        let cls = fo.borrow().props.iter().find(|(k, _)| &**k == "%class").map(|(_, v)| v.clone());
        let Some(Value::Obj(co)) = cls else { return Ok(()) };
        let info = match &co.borrow().kind {
            Kind::ClassRef(c, e) => Some((c.clone(), e.clone())),
            _ => None,
        };
        let Some((c, cenv)) = info else { return Ok(()) };
        let fenv = Env::new(Some(cenv), true);
        fenv.declare("this", this.clone(), true);
        for m in &c.members {
            if let (MKind::Field(init), false) = (&m.kind, m.is_static) {
                let key = self.member_key(&m.key, &fenv)?;
                let v = match init {
                    Some(e) => {
                        let v = self.eval(e, &fenv)?;
                        self.named(e, v, &key)
                    }
                    None => Value::Undef,
                };
                self.put(this, &key, v)?;
            }
        }
        Ok(())
    }

    /// Funzione o classe anonima assegnata a un nome: ne prende il nome (`var f = function(){}`).
    fn named(&mut self, e: &Expr, v: Value, name: &str) -> Value {
        let anon = match e {
            Expr::Func(d) => d.name.is_empty(),
            Expr::Class(c) => c.name.is_empty(),
            _ => false,
        };
        if anon {
            if let Value::Obj(o) = &v {
                let mut b = o.borrow_mut();
                if !b.props.iter().any(|p| &*p.0 == "name") {
                    b.props.push(("name".into(), Value::Str(name.into())));
                    b.set_attr("name", props::NW | props::NE);
                }
            }
        }
        v
    }

    fn named_pat(&mut self, p: &Pat, e: &Expr, v: Value) -> Value {
        match p {
            Pat::Id(n) => self.named(e, v, n),
            _ => v,
        }
    }

    fn member_key(&mut self, k: &Key, env: &Rc<Env>) -> Result<Rc<str>, Value> {
        match k {
            Key::Name(n) => Ok(n.as_str().into()),
            Key::Comp(e) => {
                let kv = self.eval(e, env)?;
                self.key_of(&kv)
            }
        }
    }

    fn eval_class(&mut self, c: &Rc<ClassDef>, env: &Rc<Env>) -> Res {
        let parent = match &c.parent {
            Some(e) => Some(self.eval(e, env)?),
            None => None,
        };
        if let Some(p) = &parent {
            if !Interp::is_callable(p) {
                return Err(self.err("TypeError", "la classe estende un valore che non è un costruttore"));
            }
        }
        let cenv = Env::new(Some(env.clone()), false);
        let proto = self.new_obj();
        if let (Some(p), Value::Obj(po)) = (&parent, &proto) {
            cenv.declare("%parent", p.clone(), false);
            if let Value::Obj(pp) = self.get(p, "prototype")? {
                po.borrow_mut().proto = Some(pp);
            }
        }
        let def = c.ctor.clone().unwrap_or_else(|| {
            let body = if parent.is_some() { alloc::vec![Stmt::Expr(Expr::Call(Box::new(Expr::Id("super".into())), alloc::vec![Expr::Spread(Box::new(Expr::Id("args".into())))], false))] } else { Vec::new() };
            Rc::new(Func { name: c.name.clone(), bind_self: false, is_async: false, is_gen: false, params: Vec::new(), rest: Some(Pat::Id("args".into())), body, arrow: false, uses_args: false, strict: true, vars: Vec::new() })
        });
        let fproto = match &parent {
            Some(Value::Obj(po)) => po.clone(),
            _ => self.protos.function.clone(),
        };
        let f = Value::Obj(Rc::new(RefCell::new(Obj { props: Vec::new(), attrs: Vec::new(), proto: Some(fproto), kind: Kind::Func(def, cenv.clone()) })));
        if let Value::Obj(fo) = &f {
            let info = Value::Obj(Rc::new(RefCell::new(Obj { props: Vec::new(), attrs: Vec::new(), proto: None, kind: Kind::ClassRef(c.clone(), cenv.clone()) })));
            let mut b = fo.borrow_mut();
            b.props.push(("prototype".into(), proto.clone()));
            b.props.push(("%class".into(), info));
        }
        self.put(&proto, "constructor", f.clone())?;
        if let Value::Obj(po) = &proto {
            po.borrow_mut().set_attr("constructor", props::NE);
        }
        if let Value::Obj(fo) = &f {
            fo.borrow_mut().set_attr("prototype", props::NE | props::NC | props::NW);
        }
        if !c.name.is_empty() {
            cenv.declare(&c.name, f.clone(), false);
        }
        for m in &c.members {
            let target = if m.is_static { f.clone() } else { proto.clone() };
            let Value::Obj(to) = &target else { continue };
            let key = self.member_key(&m.key, &cenv)?;
            match &m.kind {
                MKind::Method(d) => {
                    let mv = self.closure(d, &cenv);
                    self.put(&target, &key, mv)?;
                    to.borrow_mut().set_attr(&key, props::NE);
                }
                MKind::Get(d) => {
                    let g = self.closure(d, &cenv);
                    self.define_accessor(to, &key, Some(g), None);
                    to.borrow_mut().set_attr(&key, props::NE);
                }
                MKind::Set(d) => {
                    let sv = self.closure(d, &cenv);
                    self.define_accessor(to, &key, None, Some(sv));
                    to.borrow_mut().set_attr(&key, props::NE);
                }
                MKind::Field(init) if m.is_static => {
                    let fenv = Env::new(Some(cenv.clone()), true);
                    fenv.declare("this", f.clone(), true);
                    let v = match init {
                        Some(e) => self.eval(e, &fenv)?,
                        None => Value::Undef,
                    };
                    self.put(&f, &key, v)?;
                }
                MKind::Field(_) => {}
                MKind::Static(body) => {
                    let fenv = Env::new(Some(cenv.clone()), true);
                    fenv.declare("this", f.clone(), true);
                    self.block(body, &fenv)?;
                }
            }
        }
        Ok(f)
    }

    pub fn construct(&mut self, f: &Value, args: Vec<Value>) -> Res {
        if !Interp::is_callable(f) {
            return Err(self.err("TypeError", "non è un costruttore"));
        }
        let is_arrow = matches!(f, Value::Obj(fo) if matches!(&fo.borrow().kind, Kind::Func(d, _) if d.arrow));
        if is_arrow {
            return Err(self.err("TypeError", "le funzioni a freccia non sono costruttori"));
        }
        let proto = self.get(f, "prototype")?;
        let o = self.new_obj();
        if let (Value::Obj(ob), Value::Obj(p)) = (&o, &proto) {
            ob.borrow_mut().proto = Some(p.clone());
        }
        self.nt = Some(f.clone());
        let r = self.call(f, o.clone(), args);
        self.nt = None;
        let r = r?;
        Ok(if matches!(r, Value::Obj(_)) { r } else { o })
    }

    // ---- ambiente e modelli ----
    fn hoist(&mut self, stmts: &[Stmt], env: &Rc<Env>) {
        for s in stmts {
            if let Stmt::Decl(name, def) = s {
                let f = self.closure(def, env);
                env.declare(name, f, true);
            }
        }
    }

    /// `var` di un programma: dichiarati `undefined` nel suo ambiente (un valore già messo
    /// sull'oggetto globale passa nella variabile).
    fn hoist_vars(&mut self, prog: &[Stmt], env: &Rc<Env>) {
        let mut names = Vec::new();
        parse::var_names(prog, &mut names);
        let fs = env.func_scope();
        let global = Rc::ptr_eq(&fs, &self.global);
        for n in names {
            if fs.get_own(&n).is_some() {
                continue;
            }
            let mut v = Value::Undef;
            if global {
                if let Some(g) = &self.gobj {
                    let mut b = g.borrow_mut();
                    if let Some(i) = b.props.iter().position(|p| *p.0 == *n) {
                        if !matches!(&b.props[i].1, Value::Obj(o) if matches!(o.borrow().kind, Kind::Accessor(..))) {
                            v = b.props.remove(i).1;
                        }
                    }
                }
            }
            fs.declare(&n, v, true);
        }
    }

    fn closure(&self, def: &Rc<Func>, env: &Rc<Env>) -> Value {
        Value::Obj(Rc::new(RefCell::new(Obj { props: Vec::new(), attrs: Vec::new(), proto: Some(self.protos.function.clone()), kind: Kind::Func(def.clone(), env.clone()) })))
    }

    fn bind(&mut self, pat: &Pat, v: Value, env: &Rc<Env>, kind: Option<&str>) -> Result<(), Value> {
        match pat {
            Pat::Expr(e) => self.assign_to(e, v, env),
            Pat::Id(n) => {
                match kind {
                    Some("var") => env.func_scope().declare(n, v, true),
                    Some("const") => env.declare(n, v, false),
                    _ => env.declare(n, v, true),
                }
                Ok(())
            }
            Pat::Arr(items, rest) => {
                let mut rec = self.get_iter(&v)?;
                let mut done = false;
                let r = (|| -> Result<(), Value> {
                    for it in items {
                        let mut x = if done { None } else { self.iter_step(&mut rec).inspect_err(|_| done = true)? };
                        done |= x.is_none();
                        if let Some((p, d)) = it {
                            if let (None | Some(Value::Undef), Some(d)) = (&x, d) {
                                let dv = self.eval(d, env)?;
                                x = Some(self.named_pat(p, d, dv));
                            }
                            self.bind(p, x.unwrap_or(Value::Undef), env, kind)?;
                        }
                    }
                    if let Some(r) = rest {
                        let mut all = Vec::new();
                        while !done {
                            match self.iter_step(&mut rec).inspect_err(|_| done = true)? {
                                Some(x) => all.push(x),
                                None => done = true,
                            }
                        }
                        let a = self.new_array(all);
                        self.bind(r, a, env, kind)?;
                    }
                    Ok(())
                })();
                match r {
                    Ok(()) if !done => self.iter_close(&rec),
                    Ok(()) => Ok(()),
                    Err(e) => {
                        if !done {
                            let _ = self.iter_close(&rec);
                        }
                        Err(e)
                    }
                }
            }
            Pat::Obj(items, rest) => {
                if matches!(v, Value::Undef | Value::Null) {
                    return Err(self.err("TypeError", "impossibile destrutturare undefined o null"));
                }
                let mut used: Vec<Rc<str>> = Vec::new();
                for (k, p, d) in items {
                    let key: Rc<str> = match k {
                        Key::Name(n) => n.as_str().into(),
                        Key::Comp(e) => {
                            let kv = self.eval(e, env)?;
                            self.key_of(&kv)?
                        }
                    };
                    let mut x = self.get(&v, &key)?;
                    if let (Value::Undef, Some(d)) = (&x, d) {
                        x = self.eval(d, env)?;
                        x = self.named_pat(p, d, x);
                    }
                    used.push(key);
                    self.bind(p, x, env, kind)?;
                }
                if let Some(r) = rest {
                    let o = self.new_obj();
                    if let Value::Obj(src) = &v {
                        for k in self.own_keys(src) {
                            if !used.contains(&k) {
                                let x = self.get(&v, &k)?;
                                self.put(&o, &k, x)?;
                            }
                        }
                    }
                    self.bind(r, o, env, kind)?;
                }
                Ok(())
            }
        }
    }

    pub fn iterate(&mut self, v: &Value) -> Result<Vec<Value>, Value> {
        match v {
            Value::Str(s) => Ok(s.chars().map(|c| Value::Str(c.to_string().into())).collect()),
            Value::Obj(o) => match &o.borrow().kind {
                Kind::Array(a) => Ok(a.clone()),
                Kind::Coll(c, set) => {
                    let c = c.clone();
                    let set = *set;
                    Ok(c.into_iter().map(|(k, x)| if set { k } else { self.new_array(alloc::vec![k, x]) }).collect())
                }
                _ => {
                    drop(o.borrow());
                    self.iterate_protocol(v)
                }
            },
            _ => Err(self.err("TypeError", "il valore non è iterabile")),
        }
    }

    /// Iteratore pigro: gli array e le stringhe sono letti come istantanea, il resto con il protocollo.
    fn get_iter(&mut self, v: &Value) -> Result<IterRec, Value> {
        match v {
            Value::Str(_) => return Ok(IterRec::Snap(self.iterate(v)?, 0)),
            Value::Obj(o) if matches!(o.borrow().kind, Kind::Array(_) | Kind::Coll(..)) => {
                let f = self.get(v, "@@iterator")?;
                if !matches!(&f, Value::Obj(fo) if matches!(fo.borrow().kind, Kind::Func(..))) {
                    return Ok(IterRec::Snap(self.iterate(v)?, 0));
                }
            }
            Value::Obj(_) => {}
            _ => return Err(self.err("TypeError", "il valore non è iterabile")),
        }
        let f = self.get(v, "@@iterator")?;
        if !Interp::is_callable(&f) {
            return Err(self.err("TypeError", "il valore non è iterabile"));
        }
        let it = self.call(&f, v.clone(), Vec::new())?;
        if !matches!(it, Value::Obj(_)) {
            return Err(self.err("TypeError", "il risultato di @@iterator non è un oggetto"));
        }
        let next = self.get(&it, "next")?;
        Ok(IterRec::Proto(it, next))
    }

    /// Come `get_iter`; con `aw` preferisce `[Symbol.asyncIterator]` (i risultati di `next()` si attendono).
    fn get_iter_async(&mut self, v: &Value, aw: bool) -> Result<IterRec, Value> {
        if aw && matches!(v, Value::Obj(_)) {
            let f = self.get(v, "@@asyncIterator")?;
            if Interp::is_callable(&f) {
                let it = self.call(&f, v.clone(), Vec::new())?;
                let next = self.get(&it, "next")?;
                return Ok(IterRec::Async(it, next));
            }
        }
        self.get_iter(v)
    }

    fn iter_step(&mut self, rec: &mut IterRec) -> Result<Option<Value>, Value> {
        match rec {
            IterRec::Async(it, next) => {
                let r = self.call(next, it.clone(), Vec::new())?;
                let r = self.await_value(r)?;
                if !matches!(r, Value::Obj(_)) {
                    return Err(self.err("TypeError", "il risultato di next() non è un oggetto"));
                }
                if Interp::truthy(&self.get(&r, "done")?) {
                    return Ok(None);
                }
                Ok(Some(self.get(&r, "value")?))
            }
            IterRec::Snap(v, i) => {
                *i += 1;
                Ok(v.get(*i - 1).cloned())
            }
            IterRec::Proto(it, next) => {
                if !Interp::is_callable(next) {
                    return Err(self.err("TypeError", "next non è una funzione"));
                }
                let r = self.call(next, it.clone(), Vec::new())?;
                if !matches!(r, Value::Obj(_)) {
                    return Err(self.err("TypeError", "il risultato di next() non è un oggetto"));
                }
                let d = self.get(&r, "done")?;
                if Interp::truthy(&d) {
                    return Ok(None);
                }
                Ok(Some(self.get(&r, "value")?))
            }
        }
    }

    fn iter_close(&mut self, rec: &IterRec) -> Result<(), Value> {
        if let IterRec::Proto(it, _) | IterRec::Async(it, _) = rec {
            let f = self.get(it, "return")?;
            if Interp::is_callable(&f) {
                let r = self.call(&f, it.clone(), Vec::new())?;
                let r = if matches!(rec, IterRec::Async(..)) { self.await_value(r)? } else { r };
                if !matches!(r, Value::Obj(_)) {
                    return Err(self.err("TypeError", "il risultato di return() non è un oggetto"));
                }
            }
        }
        Ok(())
    }

    /// Chiavi enumerabili proprie ed ereditate (for-in), senza doppioni.
    fn enum_keys(&mut self, o: &ObjRef) -> Vec<Rc<str>> {
        let mut out: Vec<Rc<str>> = Vec::new();
        let mut seen: Vec<Rc<str>> = Vec::new();
        let mut cur = Some(o.clone());
        while let Some(c) = cur {
            for k in props::all_keys(&c) {
                if seen.contains(&k) || k.starts_with("@@") {
                    continue;
                }
                seen.push(k.clone());
                if c.borrow().attr(&k) & props::NE == 0 && !matches!(&c.borrow().kind, Kind::Array(_) if &*k == "length") && !(matches!(c.borrow().kind, Kind::Func(..) | Kind::Native(_)) && matches!(&*k, "name" | "length")) {
                    out.push(k);
                }
            }
            cur = c.borrow().proto.clone();
        }
        out
    }

    /// Oggetti con `[Symbol.iterator]()` o già iteratori (`next()`): al massimo 100 000 valori.
    fn iterate_protocol(&mut self, v: &Value) -> Result<Vec<Value>, Value> {
        let f = self.get(v, "@@iterator")?;
        let it = if Interp::is_callable(&f) { self.call(&f, v.clone(), Vec::new())? } else { v.clone() };
        if let Ok(Value::Obj(a)) = self.get(&it, "__items") {
            if let Kind::Array(x) = &a.borrow().kind {
                let i = match self.get(&it, "__i") {
                    Ok(Value::Num(n)) => n as usize,
                    _ => 0,
                };
                return Ok(x.get(i..).map(|s| s.to_vec()).unwrap_or_default());
            }
        }
        let next = self.get(&it, "next")?;
        if !Interp::is_callable(&next) {
            return Err(self.err("TypeError", "il valore non è iterabile"));
        }
        let mut out = Vec::new();
        for _ in 0..100_000 {
            let r = self.call(&next, it.clone(), Vec::new())?;
            if Interp::truthy(&self.get(&r, "done")?) {
                break;
            }
            out.push(self.get(&r, "value")?);
        }
        Ok(out)
    }

    /// Oggetto generatore sopra i valori raccolti: `next()`, `return()`, ed è iterabile.
    fn gen_iter(&mut self, items: Vec<Value>) -> Value {
        let g = self.new_obj();
        let a = self.new_array(items);
        let _ = self.put(&g, "__items", a);
        let _ = self.put(&g, "__i", Value::Num(0.0));
        for (k, f) in [("next", gen_next as Native), ("return", gen_return), ("@@iterator", gen_self)] {
            let fv = self.make_fn(f);
            let _ = self.put(&g, k, fv);
        }
        g
    }

    /// `Symbol(descrizione)`: una chiave unica (le chiavi-simbolo sono stringhe riservate `@@…`).
    fn symbol(&mut self, d: &str) -> Value {
        self.syms += 1;
        Interp::str(&format!("@@{}:{d}", self.syms))
    }

    // ---- istruzioni ----
    fn tick(&mut self) -> Result<(), Value> {
        self.steps += 1;
        if self.steps > self.max_steps {
            return Err(self.err("RangeError", "tempo di esecuzione esaurito"));
        }
        Ok(())
    }

    fn block(&mut self, stmts: &[Stmt], env: &Rc<Env>) -> Result<Flow, Value> {
        // senza dichiarazioni lessicali il blocco non ha bisogno di un ambiente suo
        let scoped = stmts.iter().any(|s| matches!(s, Stmt::Var("let" | "const", _) | Stmt::Decl(..) | Stmt::ClassDecl(..)));
        let e = if scoped { Env::new(Some(env.clone()), false) } else { env.clone() };
        if scoped {
            self.hoist(stmts, &e);
        }
        for s in stmts {
            match self.exec(s, &e)? {
                Flow::Normal => {}
                f => return Ok(f),
            }
        }
        Ok(Flow::Normal)
    }

    #[inline(never)]
    fn exec_loop(&mut self, s: &Stmt, env: &Rc<Env>) -> Result<Flow, Value> {
        match s {
            Stmt::While(c, b) => {
                let my = core::mem::take(&mut self.labels);
                loop {
                    self.tick()?;
                    let cv = self.eval(c, env)?;
                    if !Interp::truthy(&cv) {
                        break;
                    }
                    let f = self.exec(b, env)?;
                    match Self::ctl(f, &my) {
                        Ctl::Go => {}
                        Ctl::Stop => break,
                        Ctl::Out(f) => return Ok(f),
                    }
                }
            }
            Stmt::DoWhile(b, c) => {
                let my = core::mem::take(&mut self.labels);
                loop {
                    self.tick()?;
                    let f = self.exec(b, env)?;
                    match Self::ctl(f, &my) {
                        Ctl::Go => {}
                        Ctl::Stop => break,
                        Ctl::Out(f) => return Ok(f),
                    }
                    let cv = self.eval(c, env)?;
                    if !Interp::truthy(&cv) {
                        break;
                    }
                }
            }
            Stmt::For(init, test, upd, body) => {
                let my = core::mem::take(&mut self.labels);
                let mut cur = Env::new(Some(env.clone()), false);
                if let Some(i) = init {
                    self.exec(i, &cur)?;
                }
                loop {
                    self.tick()?;
                    if let Some(t) = test {
                        let tv = self.eval(t, &cur)?;
                        if !Interp::truthy(&tv) {
                            break;
                        }
                    }
                    let f = self.exec(body, &cur)?;
                    match Self::ctl(f, &my) {
                        Ctl::Go => {}
                        Ctl::Stop => break,
                        Ctl::Out(f) => return Ok(f),
                    }
                    // una copia nuova a ogni giro se una chiusura ha catturato l'ambiente: vede il valore di quel giro
                    if Rc::strong_count(&cur) > 1 {
                        let next = Env::new(Some(env.clone()), false);
                        *next.vars.borrow_mut() = cur.vars.borrow().clone();
                        cur = next;
                    }
                    if let Some(u) = upd {
                        self.eval(u, &cur)?;
                    }
                }
            }
            Stmt::ForEach(kind, pat, of, e, body) => {
                let my = core::mem::take(&mut self.labels);
                let coll = self.eval(e, env)?;
                let aw = kind.starts_with('a');
                let kind = if aw { &kind[1..] } else { *kind };
                let mut rec = if *of {
                    self.get_iter_async(&coll, aw)?
                } else {
                    let keys: Vec<Value> = match &coll {
                        Value::Obj(o) => self.enum_keys(o).into_iter().map(Value::Str).collect(),
                        Value::Str(s) => (0..s.chars().count()).map(|i| Value::Str(i.to_string().into())).collect(),
                        _ => Vec::new(),
                    };
                    IterRec::Snap(keys, 0)
                };
                while let Some(it) = self.iter_step(&mut rec)? {
                    self.tick()?;
                    let it = if aw && matches!(rec, IterRec::Snap(..)) { self.await_value(it)? } else { it };
                    let ie = Env::new(Some(env.clone()), false);
                    let f = match self.bind(pat, it, &ie, Some(kind)).and_then(|_| self.exec(body, &ie)) {
                        Ok(f) => f,
                        Err(e) => {
                            let _ = self.iter_close(&rec);
                            return Err(e);
                        }
                    };
                    match Self::ctl(f, &my) {
                        Ctl::Go => {}
                        Ctl::Stop => {
                            self.iter_close(&rec)?;
                            break;
                        }
                        Ctl::Out(f) => {
                            self.iter_close(&rec)?;
                            return Ok(f);
                        }
                    }
                }
            }
            _ => {}
        }
        Ok(Flow::Normal)
    }

    fn exec(&mut self, s: &Stmt, env: &Rc<Env>) -> Result<Flow, Value> {
        self.tick()?;
        match s {
            Stmt::Expr(e) => {
                self.last = self.eval(e, env)?;
            }
            Stmt::Var(kind, decls) => {
                for (p, init) in decls {
                    let v = match init {
                        Some(e) => self.eval(e, env)?,
                        None if *kind == "var" => {
                            if let Pat::Id(n) = p {
                                if env.func_scope().get(n).is_some() {
                                    continue;
                                }
                            }
                            Value::Undef
                        }
                        None => Value::Undef,
                    };
                    let v = match (p, init) {
                        (Pat::Id(n), Some(e)) => self.named(e, v, n),
                        _ => v,
                    };
                    self.bind(p, v, env, Some(kind))?;
                }
            }
            Stmt::Decl(..) | Stmt::Empty => {}
            Stmt::Riga(r) => self.riga(*r, env)?,
            Stmt::ClassDecl(n, c) => {
                let v = self.eval_class(c, env)?;
                env.declare(n, v, true);
            }
            Stmt::If(c, t, e) => {
                let cv = self.eval(c, env)?;
                if Interp::truthy(&cv) {
                    return self.exec(t, env);
                } else if let Some(e) = e {
                    return self.exec(e, env);
                }
            }
            Stmt::Block(b) => return self.block(b, env),
            Stmt::With(o, b) => {
                let o = self.eval(o, env)?;
                let e = Rc::new(Env { vars: RefCell::new(alloc::vec![("%with".into(), o, false)]), parent: Some(env.clone()), func: false, with: true });
                return self.exec(b, &e);
            }
            Stmt::Return(e) => {
                let v = match e {
                    Some(e) => self.eval(e, env)?,
                    None => Value::Undef,
                };
                return Ok(Flow::Return(v));
            }
            Stmt::Break(l) => return Ok(l.as_ref().map_or(Flow::Break, |l| Flow::BreakL(l.clone()))),
            Stmt::Continue(l) => return Ok(l.as_ref().map_or(Flow::Continue, |l| Flow::ContinueL(l.clone()))),
            Stmt::Labeled(l, b) => {
                if matches!(**b, Stmt::For(..) | Stmt::ForEach(..) | Stmt::While(..) | Stmt::DoWhile(..) | Stmt::Labeled(..)) {
                    self.labels.push(l.clone());
                }
                return Ok(match self.exec(b, env)? {
                    Flow::BreakL(x) if x == *l => Flow::Normal,
                    f => f,
                });
            }
            Stmt::Throw(e) => return Err(self.eval(e, env)?),
            Stmt::While(..) | Stmt::DoWhile(..) | Stmt::For(..) | Stmt::ForEach(..) => return self.exec_loop(s, env),
            Stmt::Switch(d, cases) => {
                let dv = self.eval(d, env)?;
                let se = Env::new(Some(env.clone()), false);
                let mut start = None;
                for (i, (t, _)) in cases.iter().enumerate() {
                    if let Some(t) = t {
                        let tv = self.eval(t, &se)?;
                        if Interp::strict_eq(&dv, &tv) {
                            start = Some(i);
                            break;
                        }
                    }
                }
                let start = start.or_else(|| cases.iter().position(|(t, _)| t.is_none()));
                if let Some(st) = start {
                    for (_, body) in &cases[st..] {
                        for s in body {
                            match self.exec(s, &se)? {
                                Flow::Normal => {}
                                Flow::Break => return Ok(Flow::Normal),
                                f => return Ok(f),
                            }
                        }
                    }
                }
            }
            Stmt::Try(b, c, f) => {
                let mut r = self.block(b, env);
                if let (Err(ex), Some((p, cb))) = (&r, c) {
                    let ce = Env::new(Some(env.clone()), false);
                    let ex = ex.clone();
                    r = match p {
                        Some(p) => self.bind(p, ex, &ce, Some("let")).map(|_| Flow::Normal),
                        None => Ok(Flow::Normal),
                    };
                    if r.is_ok() {
                        r = self.block(cb, &ce);
                    }
                }
                if let Some(f) = f {
                    match self.block(f, env)? {
                        Flow::Normal => {}
                        fl => return Ok(fl),
                    }
                }
                return r;
            }
        }
        Ok(Flow::Normal)
    }

    // ---- espressioni ----
    fn eval_args(&mut self, args: &[Expr], env: &Rc<Env>) -> Result<Vec<Value>, Value> {
        let mut v = Vec::with_capacity(args.len());
        for a in args {
            if let Expr::Spread(e) = a {
                let c = self.eval(e, env)?;
                v.extend(self.iterate(&c)?);
            } else {
                v.push(self.eval(a, env)?);
            }
        }
        Ok(v)
    }

    fn describe(e: &Expr) -> String {
        match e {
            Expr::Id(n) => n.clone(),
            Expr::Member(o, k, _) => match &**k {
                Expr::Str(s) => format!("{}.{s}", Interp::describe(o)),
                _ => format!("{}[…]", Interp::describe(o)),
            },
            Expr::This => "this".into(),
            Expr::NewTarget => "new.target".into(),
            _ => "espressione".into(),
        }
    }

    /// L'oggetto di un `with` che ha `n`, se nessuna variabile più vicina lo nasconde.
    fn with_obj(&mut self, env: &Rc<Env>, n: &str) -> Result<Option<Value>, Value> {
        let mut e = env.clone();
        loop {
            if e.vars.borrow().iter().any(|x| &*x.0 == n) {
                return Ok(None);
            }
            if let Some(Value::Obj(ob)) = e.get_own("%with") {
                let o = Value::Obj(ob.clone());
                let has = match proxy::parts(&ob) {
                    Some((t, h)) => proxy::has(self, t, h, n)?,
                    None => props::has_prop(&o, n),
                };
                if has {
                    return Ok(Some(o));
                }
            }
            match e.parent.clone() {
                Some(p) if p.with => e = p,
                _ => return Ok(None),
            }
        }
    }

    fn assign_to(&mut self, target: &Expr, v: Value, env: &Rc<Env>) -> Result<(), Value> {
        match target {
            Expr::Id(n) if env.with && self.with_obj(env, n)?.is_some() => {
                let o = self.with_obj(env, n)?.unwrap_or(Value::Undef);
                self.put(&o, n, v)
            }
            Expr::Id(n) => match env.set(n, &v) {
                Some(true) => Ok(()),
                Some(false) => Err(self.err("TypeError", "Assignment to constant variable.")),
                None if self.strict && self.global_prop(n).is_none() => Err(self.err("ReferenceError", &format!("{n} is not defined"))),
                None => {
                    if let Some(Value::Obj(g)) = self.global.get("globalThis") {
                        g.borrow_mut().props.retain(|p| &*p.0 != &**n);
                    }
                    self.global.declare(n, v, true);
                    Ok(())
                }
            },
            Expr::Member(o, k, _) => {
                let ov = self.eval(o, env)?;
                let kv = self.eval(k, env)?;
                self.set_val(&ov, &kv, v)
            }
            Expr::Assign("=", t, d) => {
                let v = if matches!(v, Value::Undef) { self.eval(d, env)? } else { v };
                self.assign_to(t, v, env)
            }
            Expr::Array(items) => self.assign_array(items, v, env),
            Expr::Object(props) => self.assign_object(props, v, env),
            _ => Err(self.err("SyntaxError", "destinazione di assegnamento non valida")),
        }
    }

    #[inline(never)]
    fn assign_array(&mut self, items: &[Expr], v: Value, env: &Rc<Env>) -> Result<(), Value> {
        let vals = self.iterate(&v)?;
        for (i, it) in items.iter().enumerate() {
            match it {
                Expr::Id(n) if n == "undefined" => {}
                Expr::Spread(t) => {
                    let a = self.new_array(vals.iter().skip(i).cloned().collect());
                    self.assign_to(t, a, env)?;
                }
                t => self.assign_to(t, vals.get(i).cloned().unwrap_or(Value::Undef), env)?,
            }
        }
        Ok(())
    }

    #[inline(never)]
    fn assign_object(&mut self, props: &[Prop], v: Value, env: &Rc<Env>) -> Result<(), Value> {
        if matches!(v, Value::Undef | Value::Null) {
            return Err(self.err("TypeError", "impossibile destrutturare undefined o null"));
        }
        let mut used: Vec<Rc<str>> = Vec::new();
        for p in props {
            match p {
                Prop::Kv(k, t) => {
                    let key = self.member_key(k, env)?;
                    let x = self.get(&v, &key)?;
                    used.push(key);
                    self.assign_to(t, x, env)?;
                }
                Prop::Spread(t) => {
                    let o = self.new_obj();
                    if let Value::Obj(src) = &v {
                        for k in self.own_keys(src) {
                            if !used.contains(&k) {
                                let x = self.get(&v, &k)?;
                                self.put(&o, &k, x)?;
                            }
                        }
                    }
                    self.assign_to(t, o, env)?;
                }
                _ => return Err(self.err("SyntaxError", "destinazione non valida")),
            }
        }
        Ok(())
    }

    #[inline(never)]
    fn eval_tagged(&mut self, callee: &Expr, strs: &(Vec<String>, Vec<String>), exprs: &[Expr], env: &Rc<Env>) -> Res {
        let (fv, this) = match callee {
            Expr::Member(o, k, _) => {
                let ov = self.eval(o, env)?;
                let kv = self.eval(k, env)?;
                (self.get_val(&ov, &kv)?, ov)
            }
            c => (self.eval(c, env)?, Value::Undef),
        };
        let cooked = self.new_array(strs.0.iter().map(|x| Interp::str(x)).collect());
        let raw = self.new_array(strs.1.iter().map(|x| Interp::str(x)).collect());
        self.put(&cooked, "raw", raw)?;
        let mut args = alloc::vec![cooked];
        for x in exprs {
            args.push(self.eval(x, env)?);
        }
        self.call(&fv, this, args)
    }

    fn ctl(f: Flow, my: &[String]) -> Ctl {
        match f {
            Flow::Normal | Flow::Continue => Ctl::Go,
            Flow::Break => Ctl::Stop,
            Flow::ContinueL(l) if my.contains(&l) => Ctl::Go,
            Flow::BreakL(l) if my.contains(&l) => Ctl::Stop,
            f => Ctl::Out(f),
        }
    }

    /// Bersaglio `oggetto[chiave]`: si valuta una volta sola e prima del valore da scrivere
    /// (`(b = {…}).x = b.y`, `a[i++] += 1`). `None` per nomi e modelli.
    fn place(&mut self, t: &Expr, env: &Rc<Env>) -> Result<Option<(Value, Value)>, Value> {
        let Expr::Member(o, k, _) = t else { return Ok(None) };
        let ov = if matches!(&**o, Expr::Id(n) if n == "super") { env.get("this").unwrap_or(Value::Undef) } else { self.eval(o, env)? };
        Ok(Some((ov, self.eval(k, env)?)))
    }

    fn read(&mut self, at: &Option<(Value, Value)>, t: &Expr, env: &Rc<Env>) -> Res {
        match at {
            Some((o, k)) => self.get_val(o, k),
            None => self.eval(t, env),
        }
    }

    fn write(&mut self, at: Option<(Value, Value)>, t: &Expr, v: Value, env: &Rc<Env>) -> Result<(), Value> {
        match at {
            Some((o, k)) => self.set_val(&o, &k, v),
            None => self.assign_to(t, v, env),
        }
    }

    #[inline(never)]
    fn eval_assign(&mut self, op: &str, t: &Expr, rhs: &Expr, env: &Rc<Env>) -> Res {
        let at = self.place(t, env)?;
        let v = if op == "=" {
            let v = self.eval(rhs, env)?;
            match t {
                Expr::Id(n) => self.named(rhs, v, n),
                _ => v,
            }
        } else {
            let cur = self.read(&at, t, env)?;
            match op {
                "&&=" if !Interp::truthy(&cur) => return Ok(cur),
                "||=" if Interp::truthy(&cur) => return Ok(cur),
                "??=" if !matches!(cur, Value::Undef | Value::Null) => return Ok(cur),
                "&&=" | "||=" | "??=" => self.eval(rhs, env)?,
                _ => {
                    let r = self.eval(rhs, env)?;
                    self.binop(&op[..op.len() - 1], cur, r)?
                }
            }
        };
        self.write(at, t, v.clone(), env)?;
        Ok(v)
    }

    fn set_val(&mut self, o: &Value, k: &Value, v: Value) -> Result<(), Value> {
        let key = self.key_of(k)?;
        self.put(o, &key, v)
    }

    pub fn eval(&mut self, e: &Expr, env: &Rc<Env>) -> Res {
        Ok(match e {
            Expr::Num(n) => Value::Num(*n),
            Expr::Str(s) => Value::Str(s.as_str().into()),
            Expr::Bool(b) => Value::Bool(*b),
            Expr::Null => Value::Null,
            Expr::This => env.get("this").unwrap_or(Value::Undef),
            Expr::NewTarget => env.get("%nt").unwrap_or(Value::Undef),
            Expr::Id(n) if env.with && self.with_obj(env, n)?.is_some() => {
                let o = self.with_obj(env, n)?.unwrap_or(Value::Undef);
                self.get(&o, n)?
            }
            Expr::Id(n) => match env.get(n) {
                Some(v) => v,
                None if n == "undefined" => Value::Undef,
                None if self.global_prop(n).is_some() => self.global_prop(n).unwrap_or(Value::Undef),
                None => return Err(self.err("ReferenceError", &format!("{n} is not defined"))),
            },
            Expr::Tagged(callee, strs, exprs) => self.eval_tagged(callee, strs, exprs, env)?,
            Expr::Tpl(parts, exprs) => {
                let mut s = parts[0].clone();
                for (i, x) in exprs.iter().enumerate() {
                    let v = self.eval(x, env)?;
                    s.push_str(&self.to_str(&v)?);
                    s.push_str(&parts[i + 1]);
                }
                Value::Str(s.into())
            }
            Expr::Array(items) => {
                let v = self.eval_args(items, env)?;
                self.new_array(v)
            }
            Expr::Object(props) => {
                let o = self.new_obj();
                for p in props {
                    match p {
                        Prop::Kv(k, x) => {
                            let key: Rc<str> = match k {
                                Key::Name(n) => n.as_str().into(),
                                Key::Comp(c) => {
                                    let kv = self.eval(c, env)?;
                                    self.key_of(&kv)?
                                }
                            };
                            let v = self.eval(x, env)?;
                            let v = self.named(x, v, &key);
                            self.put(&o, &key, v)?;
                        }
                        Prop::Get(k, d) | Prop::Set(k, d) => {
                            let key = self.member_key(k, env)?;
                            let fv = self.closure(d, env);
                            let is_get = matches!(p, Prop::Get(..));
                            if let Value::Obj(oo) = &o {
                                self.define_accessor(oo, &key, if is_get { Some(fv.clone()) } else { None }, if is_get { None } else { Some(fv) });
                            }
                        }
                        Prop::Proto(x) => {
                            let pv = self.eval(x, env)?;
                            if let Value::Obj(oo) = &o {
                                match pv {
                                    Value::Obj(p) => oo.borrow_mut().proto = Some(p),
                                    Value::Null => oo.borrow_mut().proto = None,
                                    _ => {}
                                }
                            }
                        }
                        Prop::Spread(x) => {
                            let src = self.eval(x, env)?;
                            if let Value::Obj(so) = &src {
                                for k in self.own_keys(so) {
                                    let v = self.get(&src, &k)?;
                                    self.put(&o, &k, v)?;
                                }
                            }
                        }
                    }
                }
                o
            }
            Expr::Func(def) => self.closure(def, env),
            Expr::Class(c) => self.eval_class(c, env)?,
            Expr::Regex(p, f) => extras::new_regexp(self, p, f)?,
            Expr::Yield(x, del) => {
                let v = match x {
                    Some(x) => self.eval(x, env)?,
                    None => Value::Undef,
                };
                let items = if *del { self.iterate(&v)? } else { alloc::vec![v] };
                for it in items {
                    let Some(top) = self.gens.last_mut() else { return Err(self.err("SyntaxError", "yield fuori da un generatore")) };
                    if top.len() >= GEN_MAX {
                        return Err(Value::Str(GEN_STOP.into()));
                    }
                    top.push(it);
                }
                Value::Undef
            }
            Expr::Await(x) => {
                let v = self.eval(x, env)?;
                self.await_value(v)?
            }
            Expr::Seq(v) => {
                let mut r = Value::Undef;
                for x in v {
                    r = self.eval(x, env)?;
                }
                r
            }
            Expr::Cond(c, a, b) => {
                let cv = self.eval(c, env)?;
                if Interp::truthy(&cv) { self.eval(a, env)? } else { self.eval(b, env)? }
            }
            Expr::Logic(op, a, b) => {
                let l = self.eval(a, env)?;
                let short = match *op {
                    "&&" => !Interp::truthy(&l),
                    "||" => Interp::truthy(&l),
                    _ => !matches!(l, Value::Undef | Value::Null),
                };
                if short { l } else { self.eval(b, env)? }
            }
            Expr::Bin(op, a, b) => {
                let l = self.eval(a, env)?;
                let r = self.eval(b, env)?;
                self.binop(op, l, r)?
            }
            Expr::Unary(op, x) => {
                if *op == "typeof" {
                    if let Expr::Id(n) = &**x {
                        if env.get(n).is_none() && self.global_prop(n).is_none() {
                            return Ok(Interp::str("undefined"));
                        }
                    }
                }
                if *op == "delete" {
                    if let Expr::Member(o, k, _) = &**x {
                        let ov = self.eval(o, env)?;
                        let kv = self.eval(k, env)?;
                        let key = self.key_of(&kv)?;
                        if let Value::Obj(ob) = &ov {
                            let ok = match proxy::parts(ob) {
                                Some((t, h)) => proxy::delete(self, t, h, &key)?,
                                None => props::delete(ob, &key),
                            };
                            if !ok && self.strict {
                                return Err(self.err("TypeError", &format!("Cannot delete property '{key}'")));
                            }
                            return Ok(Value::Bool(ok));
                        }
                    }
                    return Ok(Value::Bool(true));
                }
                let v = self.eval(x, env)?;
                match *op {
                    "!" => Value::Bool(!Interp::truthy(&v)),
                    "-" => Value::Num(-self.to_num(&v)),
                    "+" => Value::Num(self.to_num(&v)),
                    "~" => Value::Num(!to_i32(self.to_num(&v)) as f64),
                    "typeof" => Interp::str(Interp::type_of(&v)),
                    _ => Value::Undef,
                }
            }
            Expr::Update(op, prefix, t) => {
                let at = self.place(t, env)?;
                let old = self.read(&at, t, env)?;
                let n = self.to_num(&old);
                let new = if *op == "++" { n + 1.0 } else { n - 1.0 };
                self.write(at, t, Value::Num(new), env)?;
                Value::Num(if *prefix { new } else { n })
            }
            Expr::Assign(op, t, rhs) => self.eval_assign(op, t, rhs, env)?,
            Expr::Member(o, k, _) if matches!(&**o, Expr::Id(n) if n == "super") => {
                let parent = env.get("%parent").unwrap_or(Value::Undef);
                let proto = self.get(&parent, "prototype")?;
                let kv = self.eval(k, env)?;
                self.get_val(&proto, &kv)?
            }
            Expr::Member(o, k, opt) => {
                let ov = self.eval(o, env)?;
                if *opt && matches!(ov, Value::Undef | Value::Null) {
                    return Err(Value::Str(OPT_STOP.into()));
                }
                let kv = self.eval(k, env)?;
                self.get_val(&ov, &kv)?
            }
            Expr::Chain(x) => match self.eval(x, env) {
                Err(Value::Str(s)) if &*s == OPT_STOP => Value::Undef,
                r => r?,
            },
            Expr::Call(callee, args, _) if matches!(&**callee, Expr::Id(n) if n == "super") => {
                let Some(parent) = env.get("%parent") else {
                    return Err(self.err("SyntaxError", "'super' non è consentito qui"));
                };
                let this = env.get("this").unwrap_or(Value::Undef);
                let a = self.eval_args(args, env)?;
                let r = self.call(&parent, this.clone(), a)?;
                if let (Value::Obj(ro), Value::Obj(to)) = (&r, &this) {
                    if !Rc::ptr_eq(ro, to) {
                        // l'oggetto del costruttore nativo (Error, Array, Map…) passa a `this`: proprietà, attributi e tipo
                        let (src, at) = (ro.borrow().props.clone(), ro.borrow().attrs.clone());
                        let kind = core::mem::replace(&mut ro.borrow_mut().kind, Kind::Plain);
                        let mut tb = to.borrow_mut();
                        tb.props.extend(src);
                        tb.attrs.extend(at);
                        if !matches!(kind, Kind::Plain) {
                            tb.kind = kind;
                        }
                    }
                }
                if let Some(ctor) = env.get("%ctor") {
                    self.init_fields(&ctor, &this)?;
                }
                Value::Undef
            }
            Expr::Call(callee, args, opt) => {
                let (f, this) = match &**callee {
                    Expr::Member(o, k, _) if matches!(&**o, Expr::Id(n) if n == "super") => {
                        let parent = env.get("%parent").unwrap_or(Value::Undef);
                        let proto = self.get(&parent, "prototype")?;
                        let kv = self.eval(k, env)?;
                        (self.get_val(&proto, &kv)?, env.get("this").unwrap_or(Value::Undef))
                    }
                    Expr::Member(o, k, mopt) => {
                        let ov = self.eval(o, env)?;
                        if *mopt && matches!(ov, Value::Undef | Value::Null) {
                            return Err(Value::Str(OPT_STOP.into()));
                        }
                        let kv = self.eval(k, env)?;
                        (self.get_val(&ov, &kv)?, ov)
                    }
                    c => (self.eval(c, env)?, Value::Undef),
                };
                if *opt && matches!(f, Value::Undef | Value::Null) {
                    return Err(Value::Str(OPT_STOP.into()));
                }
                if !Interp::is_callable(&f) {
                    return Err(self.err("TypeError", &format!("{} is not a function", Interp::describe(callee))));
                }
                let a = self.eval_args(args, env)?;
                if matches!(&**callee, Expr::Id(n) if n == "eval") && matches!(&f, Value::Obj(o) if matches!(o.borrow().kind, Kind::Native(_))) {
                    return match a.first() {
                        Some(Value::Str(src)) => self.eval_in(src, env),
                        Some(v) => Ok(v.clone()),
                        None => Ok(Value::Undef),
                    };
                }
                self.call(&f, this, a)?
            }
            Expr::New(c, args) => {
                let f = self.eval(c, env)?;
                let a = self.eval_args(args, env)?;
                if !Interp::is_callable(&f) {
                    return Err(self.err("TypeError", &format!("{} is not a constructor", Interp::describe(c))));
                }
                self.construct(&f, a)?
            }
            Expr::Spread(_) => return Err(self.err("SyntaxError", "spread fuori posto")),
        })
    }

    /// `eval`: esegue il testo nell'ambiente dato e dà il valore dell'ultima espressione.
    fn eval_in(&mut self, src: &str, env: &Rc<Env>) -> Res {
        let prog = match parse::parse_program(src) {
            Ok(p) => p,
            Err(e) => return Err(self.err("SyntaxError", &e)),
        };
        let saved = core::mem::replace(&mut self.last, Value::Undef);
        let e = Env::new(Some(env.clone()), false);
        self.hoist(&prog, &e);
        let mut res = Ok(());
        for s in &prog {
            if let Err(x) = self.exec(s, &e) {
                res = Err(x);
                break;
            }
        }
        let last = core::mem::replace(&mut self.last, saved);
        res.map(|_| last)
    }

    /// Esegue un'istruzione di primo livello (per i preludi scritti in JS).
    pub(crate) fn exec_top(&mut self, s: &Stmt, env: &Rc<Env>) -> Result<(), Value> {
        self.exec(s, env).map(|_| ())
    }

    /// Esegue uno script classico nell'ambito globale durante un altro script (salva e rimette
    /// `strict` e l'ultimo valore); l'errore torna come testo.
    pub(crate) fn run_script(&mut self, src: &str) -> Result<(), String> {
        let prog = parse::parse_program(src).map_err(|e| format!("SyntaxError: {e}"))?;
        let env = self.global.clone();
        let (strict, last) = (self.strict, core::mem::replace(&mut self.last, Value::Undef));
        self.strict = matches!(prog.first(), Some(Stmt::Expr(Expr::Str(s))) if s == "use strict");
        self.hoist_vars(&prog, &env);
        self.hoist(&prog, &env);
        let mut r = Ok(());
        for s in &prog {
            if let Err(e) = self.exec(s, &env) {
                r = Err(self.to_str(&e).unwrap_or_else(|_| "errore".to_string()));
                break;
            }
        }
        self.strict = strict;
        self.last = last;
        r
    }

    // ---- uso dall'esterno ----
    /// Esegue un programma; restituisce il valore dell'ultima espressione.
    pub fn eval_source(&mut self, src: &str) -> Result<Value, String> {
        let prog = parse::parse_program(src).map_err(|e| format!("SyntaxError: {e}"))?;
        let env = self.global.clone();
        self.last = Value::Undef;
        self.strict = matches!(prog.first(), Some(Stmt::Expr(Expr::Str(s))) if s == "use strict");
        self.hoist_vars(&prog, &env);
        self.hoist(&prog, &env);
        for s in &prog {
            if let Err(e) = self.exec(s, &env) {
                return Err(self.to_str(&e).unwrap_or_else(|_| "errore".to_string()));
            }
        }
        let last = self.last.clone();
        self.run_micro().map_err(|e| self.to_str(&e).unwrap_or_else(|_| "errore".to_string()))?;
        Ok(last)
    }

    /// Esegue i timer in attesa, dal più vicino, finché non ce ne sono più (al massimo `max`).
    /// Un errore in un timer si scrive nella console e non ferma gli altri. Si fermano i timer
    /// che scadono oltre 10 s di tempo virtuale da ora (restano in attesa per il giro dopo).
    pub fn run_timers(&mut self, max: usize) -> Result<(), Value> {
        let limit = self.vclock + 10_000.0;
        for _ in 0..max {
            let Some((f, a)) = self.pop_timer(limit) else { break };
            if let Err(e) = self.call(&f, Value::Undef, a) {
                let m = self.to_str(&e).unwrap_or_default();
                self.log.push(format!("Uncaught {m}"));
            }
            self.run_micro()?;
        }
        Ok(())
    }

    /// Toglie il timer che scade per primo (a pari scadenza, il più vecchio) se scade entro
    /// `limit`, e porta avanti l'orologio virtuale fino alla sua scadenza.
    pub(crate) fn pop_timer(&mut self, limit: f64) -> Option<(Value, Vec<Value>)> {
        let i = (0..self.timers.len()).min_by(|&x, &y| {
            let (a, b) = (&self.timers[x], &self.timers[y]);
            a.0.partial_cmp(&b.0).unwrap_or(core::cmp::Ordering::Equal).then(a.1.cmp(&b.1))
        })?;
        if self.timers[i].0 > limit {
            return None;
        }
        let (due, _, f, a) = self.timers.remove(i);
        if due > self.vclock {
            self.now_ms += due - self.vclock;
            self.vclock = due;
        }
        Some((f, a))
    }

    /// Testo per `console.log` e per i risultati (stringhe senza virgolette al primo livello).
    pub fn show(&mut self, v: &Value) -> String {
        match v {
            Value::Str(s) => s.to_string(),
            _ => self.inspect(v, 0),
        }
    }

    pub fn inspect(&mut self, v: &Value, depth: u32) -> String {
        match v {
            Value::Str(s) if depth > 0 => format!("'{s}'"),
            Value::Obj(o) => {
                if Interp::is_callable(v) {
                    return "[Function]".into();
                }
                if depth > 3 {
                    return "[…]".into();
                }
                if let Kind::Array(a) = &o.borrow().kind {
                    let a = a.clone();
                    let parts: Vec<String> = a.iter().map(|x| self.inspect(x, depth + 1)).collect();
                    return if parts.is_empty() { "[]".into() } else { format!("[ {} ]", parts.join(", ")) };
                }
                if let (Ok(Value::Str(n)), Ok(Value::Str(m))) = (self.get(v, "name"), self.get(v, "message")) {
                    return format!("{n}: {m}");
                }
                let keys = self.own_keys(o);
                let mut parts = Vec::new();
                for k in keys {
                    let x = self.get(v, &k).unwrap_or(Value::Undef);
                    parts.push(format!("{k}: {}", self.inspect(&x, depth + 1)));
                }
                if parts.is_empty() { "{}".into() } else { format!("{{ {} }}", parts.join(", ")) }
            }
            other => self.to_str(other).unwrap_or_default(),
        }
    }
}

impl Default for Interp {
    fn default() -> Self {
        Self::new()
    }
}

#[allow(dead_code)]
fn _unused(_: Box<()>) {}
