//! Motore JavaScript di HaikuOS (ECMAScript, senza `unsafe` e senza JIT): il testo diventa un albero
//! (`parse`), l'albero codice a registri (`compile`), il codice gira nella macchina (`vm`). Gli oggetti stanno
//! in un'arena pulita a segni (`value`, `gc`). Ogni esecuzione ha un tetto di passi: uno script ostile non
//! blocca il browser.
/// Come `format!`, per i messaggi: di ogni pezzo resta solo l'inizio, perché un testo della pagina può essere lungo
/// milioni di lettere.
macro_rules! brief {
    ($($t:tt)*) => {{
        let mut b = $crate::js::value::Brief::default();
        let _ = core::fmt::write(&mut b, format_args!($($t)*));
        b.0
    }};
}
pub(crate) use brief;

pub mod array;
pub mod base64;
pub mod bigint;
pub mod builtins;
pub mod clone;
pub mod coll;
pub mod compile;
pub mod date;
pub mod fast;
pub mod function;
pub mod json;
pub mod lex;
pub mod math;
pub mod module;
pub mod number;
pub mod object;
pub mod parse;
pub mod promise;
pub mod proxy;
pub mod regex;
pub mod regexp;
pub mod sosta;
pub mod string;
pub mod typed;
pub mod uni;
pub mod value;
pub mod vm;

use alloc::boxed::Box;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::format;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use bigint::Big;
pub use crate::host::{Ex, Host};
use compile::Around;
use core::cmp::Ordering;
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use parse::{Goal, ASYNC, CLASS, GEN, METHOD, PLAIN, STRICT, TOP};
pub use value::{Value, O};
use value::*;
use vm::{Bin, Code, Frame, Fun, Go, Ret, Site, Source, Steps, Tail};

pub type Res = Result<Value, Value>;
pub type Native = fn(&mut Interp, &Value, &[Value]) -> Res;

/// Byte di una chiave di un oggetto diventata un testo in un elenco.
/// Passi fra un controllo e l'altro.
const CHUNK: i64 = 4096;
/// Millisecondi veri dopo cui uno script è troppo lungo, anche se di passi ne ha fatti pochi.
const LONG: f64 = 10_000.0;
/// Perché uno script troppo lungo si ferma.
pub const LATE: &str = "tempo di esecuzione esaurito";
/// E questo quando non c'è più memoria.
pub const FULL: &str = "memoria esaurita";
use crate::dom::TIRED;
use crate::mem::{here, RESERVE};

/// Chiave di una proprietà: indice intero, oppure testo unico o simbolo.
#[derive(Clone, Debug)]
pub enum Key {
    I(u32),
    S(Str),
}

impl Key {
    pub fn value(&self) -> Value {
        match self {
            Key::I(i) => (*i).into(),
            Key::S(s) if s.is(SYM) => Value::Sym(s.clone()),
            Key::S(s) => Value::Str(s.clone()),
        }
    }
    pub fn same(&self, o: &Key) -> bool {
        match (self, o) {
            (Key::I(a), Key::I(b)) => a == b,
            (Key::S(a), Key::S(b)) => a.same(b),
            _ => false,
        }
    }
    pub fn is_sym(&self) -> bool {
        matches!(self, Key::S(s) if s.is(SYM))
    }
    /// Uguale solo per le chiavi uguali, finché ci sono.
    pub fn id(&self) -> (bool, usize) {
        match self {
            Key::I(i) => (false, *i as usize),
            Key::S(s) => (true, s.ptr() as usize),
        }
    }
}

/// Descrizione (anche parziale) di una proprietà.
#[derive(Clone, Default)]
pub struct Desc {
    pub v: Option<Value>,
    pub get: Option<Option<O>>,
    pub set: Option<Option<O>>,
    pub w: Option<bool>,
    pub e: Option<bool>,
    pub c: Option<bool>,
}

impl Desc {
    pub fn data(v: Value, f: u8) -> Desc {
        Desc { v: Some(v), w: Some(f & W != 0), e: Some(f & E != 0), c: Some(f & C != 0), ..Desc::default() }
    }
    pub fn of(v: Value, f: u8) -> Desc {
        match v {
            Value::Acc(g, s) => Desc { get: Some(g), set: Some(s), e: Some(f & E != 0), c: Some(f & C != 0), ..Desc::default() },
            v => Desc::data(v, f),
        }
    }
    pub fn is_acc(&self) -> bool {
        self.get.is_some() || self.set.is_some()
    }
    pub fn is_data(&self) -> bool {
        self.v.is_some() || self.w.is_some()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Hint {
    Any,
    Num,
    Str,
}

macro_rules! objects {
    ($($n:ident),* $(,)?) => {
        /// Gli oggetti di serie: prototipi e funzioni che il motore usa da sé.
        #[derive(Clone, Copy)]
        pub struct Protos { $(pub $n: O),* }
        impl Protos {
            fn new(h: &mut Heap) -> Protos {
                Protos { $($n: h.alloc(Obj::new(None, Kind::Plain, 0))),* }
            }
            fn all(&self, f: &mut dyn FnMut(O)) {
                $(f(self.$n);)*
            }
        }
    };
}
objects!(
    all_nodes, object, function, array, string, number, boolean, symbol, bigint, error, type_error, range_error, syntax_error, reference_error, eval_error, uri_error, aggregate_error, iterator,
    async_iterator, array_iterator, string_iterator, map_iterator, set_iterator, regexp_iterator, generator, async_generator, generator_function, async_function, async_generator_function,
    promise, regexp, date, map, set, weakmap, weakset, weakref, finreg, buffer, typed_array, dataview, array_values, thrower, eval, has_instance, promise_ctor, promise_then,
    regexp_exec, regexp_ctor, array_ctor, buffer_ctor, typed_ctor
);

impl Protos {
    /// Il prototipo di un tipo di errore.
    fn error_of(&self, kind: &str) -> O {
        match kind {
            "TypeError" => self.type_error,
            "RangeError" => self.range_error,
            "SyntaxError" => self.syntax_error,
            "ReferenceError" => self.reference_error,
            "EvalError" => self.eval_error,
            "URIError" => self.uri_error,
            "AggregateError" => self.aggregate_error,
            _ => self.error,
        }
    }
}

macro_rules! symbols {
    ($($n:ident = $s:literal),* $(,)?) => {
        /// I simboli noti (`Symbol.iterator`…): nelle tabelle delle native si scrivono `@@iterator`.
        pub struct Symbols { $(pub $n: Str),* }
        impl Symbols {
            fn new() -> Symbols {
                Symbols { $($n: Str::symbol(Some(concat!("Symbol.", $s)), ATOM)),* }
            }
            pub fn find(&self, n: &str) -> Option<&Str> {
                match n { $($s => Some(&self.$n),)* _ => None }
            }
            pub const NAMES: &'static [&'static str] = &[$($s),*];
        }
    };
}
symbols!(
    iterator = "iterator", async_iterator = "asyncIterator", has_instance = "hasInstance", to_primitive = "toPrimitive", to_string_tag = "toStringTag", species = "species",
    is_concat_spreadable = "isConcatSpreadable", unscopables = "unscopables", match_ = "match", match_all = "matchAll", replace = "replace", search = "search", split = "split"
);

pub struct Interp {
    pub heap: Heap,
    pub atoms: Atoms,
    pub frames: Vec<Frame>,
    /// I registri di tutti i quadri, uno dopo l'altro.
    pub stack: Vec<Value>,
    /// Elenchi di argomenti da riusare.
    pub pool: Vec<Vec<Value>>,
    /// Oggetti in mano alle funzioni native in corso.
    pub temps: Vec<O>,
    /// `let`, `const` e `class` globali.
    pub lex: Props,
    pub global: O,
    pub p: Protos,
    pub n: Symbols,
    chars: Vec<Str>,
    pub callee: Option<O>,
    /// `new.target` della nativa chiamata.
    pub nt: Option<O>,
    pub tail: Tail,
    /// Errore che la via rapida consegna a `run`.
    thrown: Value,
    pub nest: u32,
    /// Indirizzo sotto cui la pila di Rust non deve scendere.
    floor: usize,
    pub max_depth: usize,
    /// Perché la pagina è ferma (passi o memoria finiti): nessun `catch` prende questo errore.
    pub halt: Option<&'static str>,
    /// Script già fermati perché troppo lunghi.
    late: u8,
    /// La chiave `prototype`.
    prototype: Str,
    /// Dove fermarsi, per chi prova un programma.
    sosta: Option<Box<sosta::Sosta>>,
    /// Passi fatti dal compito di adesso; quelli dall'ultimo controllo li conta il documento (`Document::fuel`).
    pub steps: u64,
    pub max_steps: u64,
    /// L'ora vera in millisecondi, la stessa di `turn`, da chi può darla; e quando è cominciato il compito.
    pub time: Option<fn() -> f64>,
    since: f64,
    /// Un contatore che cresce da sé ogni millisecondo, da chi ce l'ha: quando è cambiato (`beat`), dopo una funzione di serie si guarda l'ora.
    pub pulse: &'static AtomicUsize,
    beat: usize,
    /// Con tanta roba nuova così si pulisce (0 = sempre), e con `look` si guarda almeno la memoria (vedi `Heap::since`).
    pub gc_at: usize,
    look: usize,
    /// Byte liberi nel sistema: li conta chi ospita il motore.
    pub free: &'static AtomicUsize,
    /// Con meno byte liberi di così si pulisce prima del solito.
    alarm: usize,
    /// Un oggetto non ha potuto crescere: al prossimo punto sicuro la pagina si ferma.
    dry: bool,
    /// Qualcuno ha definito un indice in modo speciale o ha per prototipo un oggetto speciale.
    odd_idx: bool,
    /// Un `Proxy` è il prototipo di qualcuno.
    odd_proto: bool,
    /// Le funzioni `next` di serie: dei generatori, degli iteratori nativi, e quella che gli array devono avere.
    gen_next: Option<O>,
    nexts: Vec<O>,
    array_next: Option<(Str, O)>,
    /// Prototipi degli undici array tipizzati.
    typed_protos: Vec<O>,
    typed_ctors: Vec<O>,
    /// Array che `join` sta scrivendo (uno dentro se stesso è vuoto).
    joining: Vec<O>,
    /// Ultima ricerca riuscita di un'espressione regolare (`RegExp.$1`).
    last_match: Option<(Rc<regex::Regex>, Str, usize)>,
    /// Oggetti dei template con etichetta, per punto del codice.
    tpls: BTreeMap<(usize, usize), (Rc<Code>, O)>,
    /// Funzioni interne scritte in JavaScript (`prelude.js`).
    pub helpers: Vec<(Str, O)>,
    pub jobs: VecDeque<promise::Job>,
    pub modules: Vec<module::Mod>,
    pub loader: module::Loader,
    /// Simboli di `Symbol.for`.
    pub registry: BTreeMap<String, Str>,
    /// Altri oggetti da tenere vivi (li usa chi ospita il motore).
    pub keep: Vec<O>,
    /// Promesse rifiutate che nessuno ha ancora guardato.
    pub rejected: Vec<O>,
    /// Uscita di `console.*`, una riga per chiamata.
    pub log: Vec<String>,
    /// Byte delle righe scritte da quando `log` era vuoto.
    logged: usize,
    /// Funzioni di `setTimeout` in attesa: scadenza, numero, funzione, argomenti, periodo.
    pub timers: Vec<Timer>,
    pub vclock: f64,
    next_timer: u32,
    /// Ora in cui è nata la pagina (`performance.timeOrigin`).
    pub origin: f64,
    /// Passi fatti prima di questo turno.
    turn: u64,
    pub rng: u64,
    /// Ora corrente in millisecondi Unix (la dà il sistema; serve a `Date`).
    pub now_ms: f64,
    /// L'ora dell'ultimo turno, senza quello che i passi le hanno aggiunto.
    pub real: f64,
    /// Fino a quando la pagina non si rifà: costa troppo.
    pub calm: f64,
    /// Fuso orario: minuti da aggiungere all'ora universale.
    pub tz: i32,
    /// La pagina.
    pub host: Host,
}

pub struct Timer {
    pub at: f64,
    pub id: u32,
    /// A pari scadenza parte prima il più vecchio.
    pub seq: u32,
    pub f: Value,
    pub args: Vec<Value>,
    pub every: Option<f64>,
}

impl Default for Interp {
    fn default() -> Self {
        Self::new()
    }
}

/// Roba nuova prima di una pulizia (32 MB) e prima di guardare la memoria (8 MB).
const YOUNG: usize = 1 << 20;
const LOOK: usize = 1 << 18;
/// Pila di Rust per una pagina, dal punto in cui nasce il suo motore: basta anche a chi ne ha solo 1 MB.
const STACK_ROOM: usize = 600 << 10;

// ── Conversioni senza codice ──────────────────────────────────────────────────────────────────

pub fn arg(a: &[Value], i: usize) -> &Value {
    a.get(i).unwrap_or(&Value::Undef)
}

#[inline]
pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Undef | Value::Null | Value::Hole => false,
        Value::Int(i) => *i != 0,
        Value::Num(n) => *n != 0.0 && !n.is_nan(),
        Value::Str(s) => s.units() > 0,
        Value::Big(b) => !b.is_zero(),
        Value::Obj(o) => *o != ALL,
        Value::Sym(_) | Value::Acc(..) => true,
    }
}

/// `===`
#[inline]
pub fn strict_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Str(x), Value::Str(y)) => x == y,
        (Value::Obj(x), Value::Obj(y)) => x == y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Undef, Value::Undef) | (Value::Null, Value::Null) => true,
        (Value::Sym(x), Value::Sym(y)) => x.same(y),
        (Value::Big(x), Value::Big(y)) => x == y,
        _ => matches!((a.as_num(), b.as_num()), (Some(x), Some(y)) if x == y),
    }
}

/// `==` quando basta guardare: `None` se bisogna convertire.
fn same_kind_eq(a: &Value, b: &Value) -> Option<bool> {
    Some(match (a, b) {
        (Value::Undef | Value::Null, Value::Undef | Value::Null | Value::Obj(ALL)) | (Value::Obj(ALL), Value::Undef | Value::Null) => true,
        (Value::Undef | Value::Null, _) | (_, Value::Undef | Value::Null) => false,
        (Value::Int(_) | Value::Num(_), Value::Int(_) | Value::Num(_)) | (Value::Str(_), Value::Str(_)) | (Value::Obj(_), Value::Obj(_)) | (Value::Bool(_), Value::Bool(_)) | (Value::Sym(_), Value::Sym(_)) | (Value::Big(_), Value::Big(_)) => strict_eq(a, b),
        _ => return None,
    })
}

/// `Object.is`; con `zero`, +0 e -0 sono uguali (`Map`, `includes`).
pub fn same_value(a: &Value, b: &Value, zero: bool) -> bool {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => x == y,
        _ => match (a.as_num(), b.as_num()) {
            (Some(x), Some(y)) => (x.is_nan() && y.is_nan()) || (x == y && (zero || x != 0.0 || x.is_sign_negative() == y.is_sign_negative())),
            _ => strict_eq(a, b),
        },
    }
}

pub fn to_i32(n: f64) -> i32 {
    let i = n as i32;
    if i as f64 == n {
        return i;
    }
    if !n.is_finite() {
        return 0;
    }
    if n.abs() < 9e18 {
        return n as i64 as i32;
    }
    // resto modulo 2^32 di un numero più grande di un i64
    let b = n.to_bits();
    let (e, m) = (((b >> 52) & 0x7ff) as i32 - 1075, b & 0xf_ffff_ffff_ffff | 1 << 52);
    let r = if e >= 32 { 0 } else { (m as u32).wrapping_shl(e as u32) };
    if n < 0.0 { (r as i32).wrapping_neg() } else { r as i32 }
}

/// Resto con il segno del primo (`%`).
pub fn fmod(x: f64, y: f64) -> f64 {
    if !x.is_finite() || y.is_nan() || y == 0.0 {
        return f64::NAN;
    }
    let (a, b) = (x.abs(), y.abs());
    if b.is_infinite() || a < b {
        return x;
    }
    let r = if a < 9007199254740992.0 && a as u64 as f64 == a && b as u64 as f64 == b {
        (a as u64 % b as u64) as f64
    } else {
        let split = |n: f64| {
            let v = n.to_bits();
            let (e, m) = ((v >> 52) as i32, v & 0xf_ffff_ffff_ffff);
            if e == 0 { (1, m) } else { (e, m | 1 << 52) }
        };
        let ((ea, mut ma), (eb, mb)) = (split(a), split(b));
        ma %= mb;
        for _ in eb..ea {
            ma = (ma << 1) % mb;
        }
        // il resto ha l'esponente di `b`
        if ma == 0 {
            0.0
        } else {
            let sh = (ma.leading_zeros() as i32 - 11).min(eb - 1).max(0);
            let (m, e) = (ma << sh, eb - sh);
            f64::from_bits(if m >> 52 != 0 { m & 0xf_ffff_ffff_ffff | (e as u64) << 52 } else { m })
        }
    };
    if x < 0.0 { -r } else { r }
}

/// `Number::toString` in base 10.
pub fn num_str(n: f64) -> String {
    let i = n as i64;
    if i as f64 == n && i.unsigned_abs() < 1 << 53 {
        return i.to_string();
    }
    if n.is_nan() {
        return "NaN".into();
    }
    if n.is_infinite() {
        return if n > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    // cifre più corte che tornano indietro (`{:e}`), poi la forma di JavaScript
    let mut e = format!("{:e}", n.abs());
    let (m, _) = e.split_once('e').unwrap_or((&e, "0"));
    // fra due forme ugualmente vicine al numero vale quella pari
    if m.as_bytes().last().is_some_and(|c| c & 1 == 1) {
        let even = format!("{:.*e}", m.len().saturating_sub(2), n.abs());
        if even.parse() == Ok(n.abs()) {
            e = even;
        }
    }
    let (m, x) = e.split_once('e').unwrap_or((&e, "0"));
    let digits: String = m.chars().filter(|c| *c != '.').collect();
    let k = digits.len() as i32;
    let np = x.parse::<i32>().unwrap_or(0) + 1;
    let zeros = |n: i32| "0".repeat(n.max(0) as usize);
    let body = if k <= np && np <= 21 {
        format!("{digits}{}", zeros(np - k))
    } else if 0 < np && np <= 21 {
        format!("{}.{}", &digits[..np as usize], &digits[np as usize..])
    } else if -6 < np && np <= 0 {
        format!("0.{}{digits}", zeros(-np))
    } else {
        let sign = if np - 1 < 0 { '-' } else { '+' };
        let dot = if k == 1 { String::new() } else { format!(".{}", &digits[1..]) };
        format!("{}{dot}e{sign}{}", &digits[..1], (np - 1).abs())
    };
    if n < 0.0 { format!("-{body}") } else { body }
}

/// Spazi secondo JavaScript (come `trim`).
pub fn is_white(c: char) -> bool {
    lex::is_space(c) || lex::is_nl(c)
}

/// `StringToNumber`.
pub fn str_num(s: &str) -> f64 {
    let t = s.trim_matches(is_white);
    let b = t.as_bytes();
    if b.is_empty() {
        return 0.0;
    }
    if b[0] == b'0' && b.len() > 2 {
        let r = match b[1] | 32 {
            b'x' => 16,
            b'o' => 8,
            b'b' => 2,
            _ => 0,
        };
        if r > 0 {
            let mut n = 0.0;
            for c in t[2..].chars() {
                match c.to_digit(r) {
                    Some(d) => n = n * r as f64 + d as f64,
                    None => return f64::NAN,
                }
            }
            return n;
        }
    }
    match t {
        "Infinity" | "+Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        _ if b.iter().all(|c| c.is_ascii_digit() || matches!(c, b'.' | b'e' | b'E' | b'+' | b'-')) => t.parse().unwrap_or(f64::NAN),
        _ => f64::NAN,
    }
}

impl Interp {
    pub fn new() -> Self {
        let mut heap = Heap::new();
        let p = Protos::new(&mut heap);
        heap[ALL].flags |= CALL;
        let global = heap.alloc(Obj::new(Some(p.object), Kind::Plain, 0));
        let mut atoms = Atoms::new();
        lex::mark_words(&mut atoms);
        let chars = (0..256u32).map(|c| atoms.get(char::from_u32(c).unwrap_or(' ').encode_utf8(&mut [0; 4]))).collect();
        for k in ["length", "name", "prototype", "stack"] {
            let k = atoms.get(k);
            k.kind.set(k.kind.get() | ACC);
        }
        let prototype = atoms.get("prototype");
        let mut it = Interp {
            heap, atoms, frames: Vec::new(), stack: Vec::new(), pool: Vec::new(), temps: Vec::new(), lex: Props::default(), global, p, n: Symbols::new(), chars, callee: None, nt: None, tail: Tail::No, thrown: Value::Undef, nest: 0,
            floor: here() - STACK_ROOM, max_depth: 8000, halt: None, late: 0, prototype, sosta: None, steps: 0, max_steps: 400_000_000, time: None, since: 0.0, pulse: &crate::mem::PLENTY, beat: 0, gc_at: YOUNG, look: 0, free: &crate::mem::PLENTY, alarm: usize::MAX, dry: false, odd_idx: false, odd_proto: false, gen_next: None, nexts: Vec::new(),
            array_next: None, typed_protos: Vec::new(), typed_ctors: Vec::new(), joining: Vec::new(), last_match: None, tpls: BTreeMap::new(), helpers: Vec::new(),
            jobs: VecDeque::new(), modules: Vec::new(), loader: module::Loader::default(), registry: BTreeMap::new(), keep: Vec::new(), rejected: Vec::new(), log: Vec::new(), logged: 0, timers: Vec::new(), vclock: 0.0, next_timer: 0, origin: 0.0, turn: 0,
            rng: 0x2545_F491_4F6C_DD1D, now_ms: 0.0, real: 0.0, calm: 0.0, tz: 0, host: Host::default(),
        };
        builtins::install(&mut it);
        it
    }

    // ── Creare ────────────────────────────────────────────────────────────────────────────

    /// Un oggetto creato da una nativa: resta vivo finché la nativa non torna.
    pub fn alloc(&mut self, ob: Obj) -> O {
        let o = self.heap.alloc(ob);
        if self.nest > 0 {
            self.temps.push(o);
        }
        o
    }
    pub fn new_obj(&mut self) -> O {
        self.alloc(Obj::new(Some(self.p.object), Kind::Plain, 0))
    }
    pub fn new_array(&mut self, v: Vec<Value>) -> Value {
        self.heap.since += v.len() / 2;
        let mut ob = Obj::new(Some(self.p.array), Kind::Array(0), 0);
        ob.elems = v;
        self.alloc(ob).into()
    }
    /// Funzione nativa con valori suoi (li legge con `bound`).
    pub fn new_clos(&mut self, name: &str, len: u8, f: Native, v: Vec<Value>) -> O {
        let o = self.alloc(Obj::new(Some(self.p.function), Kind::Clos((f, v).into()), CALL));
        self.set_raw(o, "length", Value::Int(len as i32), C);
        self.set_raw(o, "name", name.into(), C);
        o
    }
    /// I valori della funzione nativa in corso.
    pub fn bound(&self, i: usize) -> Value {
        match self.callee.map(|c| &self.heap[c].kind) {
            Some(Kind::Clos(c)) => c.1.get(i).cloned().unwrap_or_default(),
            _ => Value::Undef,
        }
    }
    /// Il testo di un'unità; dalla tabella, se è fra le prime 256.
    pub fn char(&mut self, c: u16) -> Value {
        Value::Str(match self.chars.get(c as usize) {
            Some(s) => s.clone(),
            None => Str::from_units(&[c]),
        })
    }
    pub fn iter_result(&mut self, v: Value, done: bool) -> Value {
        let (a, b) = (self.atoms.get("value"), self.atoms.get("done"));
        let mut ob = Obj::new(Some(self.p.object), Kind::Plain, 0);
        ob.props.add(a, v, WEC);
        ob.props.add(b, Value::Bool(done), WEC);
        self.alloc(ob).into()
    }

    /// Un errore nuovo, con la pila delle chiamate.
    pub fn err(&mut self, kind: &str, msg: &str) -> Value {
        let o = self.alloc(Obj::new(Some(self.p.error_of(kind)), Kind::Error, 0));
        self.set_raw(o, "message", msg.into(), WC);
        let s = self.stack(&brief!("{kind}: {msg}"));
        self.set_raw(o, "stack", s.into(), WC);
        o.into()
    }
    pub fn fail<X>(&mut self, kind: &str, msg: &str) -> Result<X, Value> {
        Err(self.err(kind, msg))
    }
    pub fn stack(&self, head: &str) -> String {
        let mut s = brief!("{head}");
        for i in (0..self.frames.len()).rev().take(10) {
            let c = &self.frames[i].code;
            if c.src.hidden {
                continue;
            }
            let at = self.place(i).map_or(c.start, |p| p.0);
            let (l, col) = line_col(&c.src.text, at);
            match c.name.as_ref().filter(|n| n.units() > 0 && c.fl & TOP as u32 == 0) {
                Some(n) => s += &brief!("\n    at {n} ({}:{l}:{col})", c.src.url),
                None => s += &brief!("\n    at {}:{l}:{col}", c.src.url),
            }
        }
        s
    }

    // ── Chiavi ────────────────────────────────────────────────────────────────────────────

    /// Chiave da un nome nel codice Rust (`@@iterator` = il simbolo).
    pub fn atom(&mut self, s: &str) -> Str {
        match s.strip_prefix("@@").and_then(|n| self.n.find(n)) {
            Some(x) => x.clone(),
            None => self.atoms.get(s),
        }
    }
    pub fn key(&mut self, s: &str) -> Key {
        Self::key_of(self.atom(s))
    }
    fn key_of(a: Str) -> Key {
        if a.idx() == NO_IDX { Key::S(a) } else { Key::I(a.idx()) }
    }
    pub fn key_str(&mut self, s: &Str) -> Key {
        Self::key_of(self.atoms.of(s))
    }
    pub fn to_key(&mut self, v: &Value) -> Result<Key, Value> {
        Ok(match v {
            Value::Int(i) if *i >= 0 => Key::I(*i as u32),
            Value::Str(s) => self.key_str(s),
            Value::Sym(s) => Key::S(s.clone()),
            Value::Num(n) if *n >= 0.0 && *n < NO_IDX as f64 && *n as u32 as f64 == *n => Key::I(*n as u32),
            Value::Obj(_) => {
                let p = self.to_prim(v, Hint::Str)?;
                return self.to_key(&p);
            }
            v => {
                let s = self.to_str(v)?;
                self.key_str(&s)
            }
        })
    }
    /// La chiave come testo o simbolo (per chi la deve mostrare).
    pub fn key_val(&mut self, k: &Key) -> Value {
        match k {
            Key::I(i) => Value::Str(self.atoms.get(&i.to_string())),
            k => k.value(),
        }
    }
    fn idx_atom(&mut self, i: u32) -> Str {
        self.atoms.get(&i.to_string())
    }

    // ── Proprietà: accesso diretto ────────────────────────────────────────────────────────

    /// Scrive una proprietà senza controlli.
    pub fn set_raw(&mut self, o: O, k: &str, v: Value, f: u8) {
        let k = self.key(k);
        self.put_own(o, &k, v, f);
    }
    /// `name`, `length` e `prototype` di una funzione nascono quando qualcuno li guarda.
    pub fn touch(&mut self, f: O) {
        if !self.heap[f].is(LAZY) {
            return;
        }
        self.heap[f].flags &= !LAZY;
        let (mut len, mut name, mut proto) = (0, Str::from(""), None);
        match &self.heap[f].kind {
            Kind::Func { code, .. } => {
                len = code.len as i32;
                name = code.name.clone().unwrap_or(name);
                let fl = code.fl;
                if fl & GEN != 0 {
                    proto = Some((if fl & ASYNC != 0 { self.p.async_generator } else { self.p.generator }, false));
                } else if self.heap[f].is(CTOR) && fl & CLASS == 0 {
                    proto = Some((self.p.object, true));
                }
            }
            Kind::Native(d) => {
                len = d.1 as i32;
                name = match d.0.strip_prefix("@@") {
                    Some(s) => format!("[Symbol.{s}]").into(),
                    None => match d.0.strip_prefix("get @@") {
                        Some(s) => format!("get [Symbol.{s}]").into(),
                        None => d.0.into(),
                    },
                };
            }
            _ => {}
        }
        let old = core::mem::take(&mut self.heap[f].props);
        let (kl, kn, kp) = (self.atoms.get("length"), self.atoms.get("name"), self.atoms.get("prototype"));
        let mut ps = Props::default();
        ps.add(kl, len.into(), C);
        ps.add(kn, name.into(), C);
        if matches!(&self.heap[f].kind, Kind::Func { code, .. } if code.fl & PLAIN == 0) {
            // il valore si calcola quando serve (`activation`)
            ps.add(self.atoms.get("arguments"), Value::Hole, 0);
            ps.add(self.atoms.get("caller"), Value::Hole, 0);
        }
        if let Some((parent, ctor)) = proto {
            let mut ob = Obj::new(Some(parent), Kind::Plain, 0);
            if ctor {
                ob.props.add(self.atoms.get("constructor"), f.into(), WC);
            }
            ps.add(kp, self.alloc(ob).into(), W);
        }
        for p in old.v {
            if let Some(k) = p.k {
                ps.set(&k, p.v, p.f);
            }
        }
        self.heap[f].props = ps;
    }
    /// Nome di una funzione che non ne ha uno, dalla chiave in cui finisce.
    pub fn name_fn(&mut self, f: O, k: &Value, pre: &str) {
        self.touch(f);
        let n = self.atoms.get("name");
        let s = match k {
            Value::Sym(s) if s.is(NODESC) => String::new(),
            Value::Sym(s) if s.is(PRIV) => s.as_str().into(),
            Value::Sym(s) => format!("[{s}]"),
            v => self.to_str(v).map_or(String::new(), |s| s.as_str().into()),
        };
        match self.heap[f].props.get_mut(&n) {
            Some(p) if matches!(&p.v, Value::Str(s) if s.units() == 0) || !pre.is_empty() => p.v = format!("{pre}{s}").into(),
            _ => {}
        }
    }

    /// Lunghezza di un array.
    pub fn len_of(&self, o: O) -> u32 {
        let n = self.heap[o].elems.len() as u32;
        if let Kind::Array(m) = self.heap[o].kind { n.max(m) } else { n }
    }
    /// Cambia la lunghezza di un array; false se un elemento fisso lo impedisce.
    pub fn set_len(&mut self, o: O, n: u32) -> bool {
        let old = self.len_of(o);
        if n < old {
            let mut stop = n;
            if self.heap[o].is(SPARSE) {
                let far: Vec<(Str, u8)> = self.heap[o].props.iter().filter(|(k, _)| k.idx() != NO_IDX && k.idx() >= n).map(|(k, p)| (k.clone(), p.f)).collect();
                stop = far.iter().filter(|x| x.1 & C == 0).map(|x| x.0.idx() + 1).max().unwrap_or(n);
                far.iter().filter(|x| x.0.idx() >= stop).for_each(|x| self.heap[o].props.remove(&x.0));
            }
            let ob = &mut self.heap[o];
            if ob.is(ELNC) {
                stop = stop.max(ob.elems.iter().rposition(|v| !matches!(v, Value::Hole)).map_or(0, |i| i as u32 + 1));
            }
            ob.elems.truncate(stop as usize);
            ob.kind = Kind::Array(stop);
            return stop == n;
        }
        self.heap[o].kind = Kind::Array(n);
        true
    }

    /// Mette una proprietà con i suoi attributi, senza chiedere niente a nessuno.
    pub fn put_own(&mut self, o: O, k: &Key, v: Value, f: u8) {
        let special = f & W == 0 || matches!(v, Value::Acc(..));
        match k {
            Key::S(k) => {
                if special && !k.is(ACC) {
                    k.kind.set(k.kind.get() | ACC);
                }
                let p = &self.heap[o].props;
                if self.over(p.need()) {
                    self.dry = true;
                    self.host.doc.fuel.set(0);
                    return;
                }
                self.heap[o].props.set(k, v, f);
                self.heap.since += 1;
            }
            Key::I(i) => {
                let n = *i as usize;
                let ob = &self.heap[o];
                let len = ob.elems.len();
                let own = E | if ob.is(ELRO) { 0 } else { W } | if ob.is(ELNC) { 0 } else { C };
                // un buco piccolo si riempie; oltre, gli indici vanno fra le proprietà
                let dense = f == own && !special && !matches!(ob.kind, Kind::Args(Some(_))) && (n < len || n - len <= 1024.max(len / 2)) && n < 1 << 26;
                let more = if dense { n * 32 * (n >= ob.elems.capacity()) as usize } else { ob.props.need() };
                if self.over(more) {
                    self.dry = true;
                    self.host.doc.fuel.set(0);
                    return;
                }
                let ob = &mut self.heap[o];
                if dense {
                    if n >= len {
                        ob.elems.resize(n, Value::Hole);
                        ob.elems.push(v);
                        self.heap.since += (n - len) / 2;
                    } else {
                        ob.elems[n] = v;
                    }
                    if self.heap[o].is(SPARSE) {
                        let k = self.idx_atom(*i);
                        self.heap[o].props.remove(&k);
                    }
                    return;
                }
                if n < len {
                    ob.elems[n] = Value::Hole;
                }
                let k = self.idx_atom(*i);
                let ob = &mut self.heap[o];
                ob.flags |= SPARSE;
                if let Kind::Array(m) = &mut ob.kind {
                    *m = (*m).max(*i + 1);
                }
                self.odd_idx |= special;
                self.heap[o].props.set(&k, v, f);
            }
        }
    }

    fn unput(&mut self, o: O, k: &Key) {
        self.bind_param(o, k, u16::MAX);
        match k {
            Key::S(k) => self.heap[o].props.remove(k),
            Key::I(i) => {
                let ob = &mut self.heap[o];
                let n = *i as usize;
                if n < ob.elems.len() {
                    if let Kind::Array(m) = &mut ob.kind {
                        *m = (*m).max(ob.elems.len() as u32);
                    }
                    if n + 1 == ob.elems.len() {
                        ob.elems.pop();
                    } else {
                        ob.elems[n] = Value::Hole;
                    }
                }
                if self.heap[o].is(SPARSE) {
                    let k = self.idx_atom(*i);
                    self.heap[o].props.remove(&k);
                }
            }
        }
    }

    /// La variabile legata a un elemento di `arguments`: ambiente e posto.
    fn param(&self, o: O, k: &Key) -> Option<(O, u16)> {
        match (&self.heap[o].kind, k) {
            (Kind::Args(Some(m)), Key::I(i)) => m.1.get(*i as usize).filter(|s| **s != u16::MAX).map(|s| (m.0, *s)),
            _ => None,
        }
    }
    fn bind_param(&mut self, o: O, k: &Key, slot: u16) {
        if let (Kind::Args(Some(m)), Key::I(i)) = (&mut self.heap[o].kind, k) {
            m.1.get_mut(*i as usize).into_iter().for_each(|s| *s = slot);
        }
    }

    // ── Proprietà: le operazioni interne degli oggetti ────────────────────────────────────

    /// La proprietà propria: valore (o `Acc`) e attributi.
    pub fn own(&mut self, o: O, k: &Key) -> Result<Option<(Value, u8)>, Value> {
        let ob = &self.heap[o];
        match k {
            Key::I(i) => {
                if let Some(v) = ob.elems.get(*i as usize) {
                    if !matches!(v, Value::Hole) {
                        return Ok(Some((v.clone(), E | if ob.is(ELRO) { 0 } else { W } | if ob.is(ELNC) { 0 } else { C })));
                    }
                }
                if ob.flags & (SPARSE | EXOTIC) == 0 {
                    return Ok(None);
                }
                if ob.is(EXOTIC) {
                    match &ob.kind {
                        Kind::Prim(Value::Str(s)) => {
                            if let Some(c) = s.at(*i as usize) {
                                return Ok(Some((self.char(c), E)));
                            }
                        }
                        Kind::View(w) => return Ok(self.view_get(w, *i as usize).map(|v| (v, WEC))),
                        Kind::Proxy(_) => return self.proxy_own(o, k),
                        Kind::Ns(_) => {
                            let s = self.idx_atom(*i);
                            return self.own(o, &Key::S(s));
                        }
                        Kind::Node(_) | Kind::Host(_) => {
                            if let Some(v) = self.host_own(o, k)? {
                                return Ok(Some(v));
                            }
                        }
                        _ => {}
                    }
                }
                let at = self.param(o, k);
                let k = self.idx_atom(*i);
                Ok(self.heap[o].props.get(&k).map(|p| (at.map_or(&p.v, |(e, s)| &self.heap[e].elems[s as usize]).clone(), p.f)))
            }
            Key::S(s) => {
                if ob.is(LAZY) && s.is(ACC) {
                    self.touch(o);
                }
                let ob = &self.heap[o];
                if ob.is(EXOTIC) && !s.is(PRIV) {
                    match &ob.kind {
                        Kind::Proxy(_) => return self.proxy_own(o, k),
                        Kind::Ns(x) if !s.is(SYM) => {
                            let Some((_, e, i)) = x.iter().find(|x| x.0.same(s)).cloned() else { return Ok(None) };
                            let v = self.heap[e].elems.get(i as usize).cloned().unwrap_or(Value::Hole);
                            if let Value::Hole = v {
                                return self.fail("ReferenceError", &brief!("Cannot access '{s}' before initialization"));
                            }
                            return Ok(Some((v, W | E)));
                        }
                        Kind::View(_) if !s.is(SYM) && typed::numeric(s.as_str()) => return Ok(None),
                        Kind::Prim(Value::Str(x)) if s.as_str() == "length" => return Ok(Some((x.units().into(), 0))),
                        Kind::Node(_) | Kind::Host(_) if !s.is(SYM) && ob.props.find(s).is_none_or(|_| matches!(ob.kind, Kind::Node(_))) => {
                            if let Some(v) = self.host_own(o, k)? {
                                return Ok(Some(v));
                            }
                        }
                        _ => {}
                    }
                }
                let ob = &self.heap[o];
                if let Some(p) = ob.props.get(s) {
                    if let Value::Hole = p.v {
                        return Ok(Some((self.activation(o, s.as_str() == "arguments"), 0)));
                    }
                    return Ok(Some((p.v.clone(), p.f)));
                }
                if let (Kind::Array(_), true) = (&ob.kind, s.as_str() == "length" && !s.is(SYM)) {
                    return Ok(Some((self.len_of(o).into(), if ob.is(LENRO) { 0 } else { W })));
                }
                Ok(None)
            }
        }
    }

    /// `[[DefineOwnProperty]]`: false se non si può.
    pub fn define(&mut self, o: O, k: &Key, d: Desc) -> Result<bool, Value> {
        if self.heap[o].is(EXOTIC) {
            match &self.heap[o].kind {
                Kind::Proxy(_) => return self.proxy_define(o, k, d),
                Kind::View(_) => {
                    if matches!(k, Key::I(_)) || matches!(k, Key::S(s) if !s.is(SYM) && typed::numeric(s.as_str())) {
                        let there = self.own(o, k)?.is_some();
                        if !there || d.c == Some(false) || d.e == Some(false) || d.is_acc() || d.w == Some(false) {
                            return Ok(false);
                        }
                        if let (Some(v), Key::I(i)) = (d.v, k) {
                            self.view_set(o, *i as usize, &v)?;
                        }
                        return Ok(true);
                    }
                }
                Kind::Ns(_) => {
                    let Some((v, _)) = self.own(o, k)? else { return Ok(false) };
                    if k.is_sym() {
                        return Ok(d.c != Some(true) && d.e != Some(true) && !d.is_acc() && d.w != Some(true) && d.v.is_none_or(|x| same_value(&x, &v, false)));
                    }
                    return Ok(d.c != Some(true) && d.e != Some(false) && !d.is_acc() && d.w != Some(false) && d.v.is_none_or(|x| same_value(&x, &v, false)));
                }
                Kind::Node(_) | Kind::Host(_) => {
                    if let Some(ok) = d.v.as_ref().map_or(Ok(None), |v| self.host_set(o, k, v))? {
                        return Ok(ok);
                    }
                }
                Kind::Args(_) => {
                    if let Some((e, s)) = self.param(o, k) {
                        // slegato, col valore di adesso, è una proprietà qualunque; poi torna legato se può
                        let (old, d2) = (self.own(o, k)?.unwrap_or_default(), d.clone());
                        self.bind_param(o, k, u16::MAX);
                        self.put_own(o, k, old.0, old.1);
                        let ok = self.define(o, k, d)?;
                        if !ok || !(d2.is_acc() || d2.w == Some(false)) {
                            self.bind_param(o, k, s);
                        }
                        if let (true, Some(v)) = (ok, d2.v) {
                            self.heap[e].elems[s as usize] = v;
                        }
                        return Ok(ok);
                    }
                }
                _ => {}
            }
        }
        if let (Kind::Array(_), Key::S(s)) = (&self.heap[o].kind, k) {
            if s.as_str() == "length" && !s.is(SYM) {
                return self.define_len(o, d);
            }
        }
        let Some((cv, cf)) = self.own(o, k)? else {
            let ob = &self.heap[o];
            if ob.is(NOEXT) || matches!(k, Key::I(i) if ob.is(LENRO) && *i >= self.len_of(o)) {
                return Ok(false);
            }
            let f = if d.w == Some(true) { W } else { 0 } | if d.e == Some(true) { E } else { 0 } | if d.c == Some(true) { C } else { 0 };
            let v = if d.is_acc() { Value::Acc(d.get.flatten(), d.set.flatten()) } else { d.v.unwrap_or_default() };
            self.put_own(o, k, v, f);
            return Ok(true);
        };
        let acc = matches!(cv, Value::Acc(..));
        if cf & C == 0 {
            if d.c == Some(true) || d.e.is_some_and(|e| e != (cf & E != 0)) || (d.is_acc() && !acc) || (d.is_data() && acc) {
                return Ok(false);
            }
            match &cv {
                Value::Acc(g, s) => {
                    if d.get.is_some_and(|x| x != *g) || d.set.is_some_and(|x| x != *s) {
                        return Ok(false);
                    }
                }
                v if cf & W == 0 => {
                    if d.w == Some(true) || d.v.as_ref().is_some_and(|x| !same_value(x, v, false)) {
                        return Ok(false);
                    }
                }
                _ => {}
            }
        }
        let bit = |x: Option<bool>, b: u8, keep: bool| match x {
            Some(true) => b,
            None if keep => cf & b,
            _ => 0,
        };
        let f = bit(d.e, E, true) | bit(d.c, C, true);
        let (v, f) = if d.is_acc() {
            let (g, s) = if let Value::Acc(g, s) = cv { (g, s) } else { (None, None) };
            (Value::Acc(d.get.unwrap_or(g), d.set.unwrap_or(s)), f)
        } else if d.is_data() {
            (d.v.unwrap_or(if acc { Value::Undef } else { cv }), f | bit(d.w, W, !acc))
        } else {
            (cv, f | cf & W)
        };
        self.put_own(o, k, v, f);
        Ok(true)
    }
    fn define_len(&mut self, o: O, d: Desc) -> Result<bool, Value> {
        let mut ok = true;
        let mut n = None;
        if let Some(v) = &d.v {
            let a = self.to_num(v)?;
            let b = self.to_num(v)?;
            if a as u32 as f64 != b {
                return self.fail("RangeError", "Invalid array length");
            }
            n = Some(b as u32);
        }
        let ro = self.heap[o].is(LENRO);
        if d.c == Some(true) || d.e == Some(true) || d.is_acc() || (ro && (d.w == Some(true) || n.is_some_and(|n| n != self.len_of(o)))) {
            return Ok(false);
        }
        if let Some(n) = n {
            ok = self.set_len(o, n);
        }
        if d.w == Some(false) {
            self.heap[o].flags |= LENRO;
        }
        Ok(ok)
    }
    /// Come `define`, ma se non si può è un errore.
    pub fn define_or_throw(&mut self, o: O, k: &Key, d: Desc) -> Result<(), Value> {
        if self.define(o, k, d)? {
            return Ok(());
        }
        let k = self.key_val(k);
        let k = self.show_key(&k);
        self.fail("TypeError", &brief!("Cannot redefine property: {k}"))
    }
    /// `CreateDataPropertyOrThrow`.
    pub fn create(&mut self, o: O, k: &Key, v: Value) -> Result<(), Value> {
        let ob = &self.heap[o];
        if ob.flags & (EXOTIC | NOEXT | LAZY | LENRO | SPARSE) == 0 {
            match k {
                Key::I(i) if *i as usize == ob.elems.len() => {
                    self.grow(o, 1)?;
                    self.heap[o].elems.push(v);
                    return Ok(());
                }
                Key::S(s) if ob.props.find(s).is_none() && !s.is(ACC) => {
                    self.heap[o].props.add(s.clone(), v, WEC);
                    return Ok(());
                }
                _ => {}
            }
        }
        self.define_or_throw(o, k, Desc::data(v, WEC))
    }

    pub fn get_k(&mut self, mut o: O, k: &Key, this: &Value) -> Res {
        loop {
            let ob = &self.heap[o];
            if ob.is(EXOTIC) {
                match &ob.kind {
                    Kind::Proxy(_) => return self.proxy_get(o, k, this),
                    Kind::View(w) => match k {
                        Key::I(i) => return Ok(self.view_get(w, *i as usize).unwrap_or_default()),
                        Key::S(s) if !s.is(SYM) && typed::numeric(s.as_str()) => return Ok(Value::Undef),
                        _ => {}
                    },
                    _ => {}
                }
            }
            if let Some((v, _)) = self.own(o, k)? {
                return match v {
                    Value::Acc(Some(g), _) => self.call(&g.into(), this, &[]),
                    Value::Acc(None, _) => Ok(Value::Undef),
                    v => {
                        if self.nest > 0 {
                            self.hold(&v);
                        }
                        Ok(v)
                    }
                };
            }
            match self.heap[o].proto {
                Some(p) => o = p,
                None => return Ok(Value::Undef),
            }
        }
    }

    /// `[[Set]]`: false se non si può scrivere.
    pub fn set_k(&mut self, o: O, k: &Key, v: Value, this: &Value) -> Result<bool, Value> {
        let mut at = o;
        let mut old = None;
        loop {
            if self.heap[at].is(EXOTIC) {
                match &self.heap[at].kind {
                    Kind::Proxy(_) => return self.proxy_set(at, k, v, this),
                    Kind::View(_) if matches!(k, Key::I(_)) || matches!(k, Key::S(s) if !s.is(SYM) && typed::numeric(s.as_str())) => {
                        let mine = this.obj() == Some(at);
                        if mine {
                            if let Key::I(i) = k {
                                self.view_set(at, *i as usize, &v)?;
                            } else {
                                self.view_set(at, usize::MAX, &v)?;
                            }
                            return Ok(true);
                        }
                        if self.own(at, k)?.is_none() {
                            return Ok(true);
                        }
                    }
                    Kind::Ns(_) => return Ok(false),
                    Kind::Node(_) | Kind::Host(_) if this.obj() == Some(at) => {
                        if let Some(ok) = self.host_set(at, k, &v)? {
                            return Ok(ok);
                        }
                    }
                    _ => {}
                }
            }
            match self.own(at, k)? {
                Some((Value::Acc(_, s), _)) => {
                    let Some(s) = s else { return Ok(false) };
                    self.call(&s.into(), this, &[v])?;
                    return Ok(true);
                }
                Some((_, f)) => {
                    if f & W == 0 {
                        return Ok(false);
                    }
                    if this.obj() == Some(at) {
                        old = Some(f);
                    }
                    break;
                }
                None => match self.heap[at].proto {
                    Some(p) => at = p,
                    None => break,
                },
            }
        }
        let Value::Obj(r) = this else { return Ok(false) };
        let r = *r;
        let f = match old {
            Some(f) => Some(f),
            None => match self.own(r, k)? {
                Some((Value::Acc(..), _)) => return Ok(false),
                Some((_, f)) if f & W == 0 => return Ok(false),
                Some((_, f)) => Some(f),
                None => None,
            },
        };
        let special = self.heap[r].is(EXOTIC);
        match f {
            Some(f) if !special => {
                if let (Key::S(s), Kind::Array(_)) = (k, &self.heap[r].kind) {
                    if s.as_str() == "length" && !s.is(SYM) {
                        return self.define_len(r, Desc { v: Some(v), ..Desc::default() });
                    }
                }
                self.put_own(r, k, v, f);
                Ok(true)
            }
            Some(_) => self.define(r, k, Desc { v: Some(v), ..Desc::default() }),
            None => self.define(r, k, Desc::data(v, WEC)),
        }
    }

    fn named(s: &Str, k: &Key) -> bool {
        match k {
            Key::I(i) => s.idx() == *i,
            Key::S(k) => s.same(k),
        }
    }
    pub fn has_k(&mut self, mut o: O, k: &Key) -> Result<bool, Value> {
        loop {
            match &self.heap[o].kind {
                Kind::Proxy(_) => return self.proxy_has(o, k),
                Kind::View(w) => match k {
                    Key::I(i) => return Ok(self.view_get(w, *i as usize).is_some()),
                    Key::S(s) if !s.is(SYM) && typed::numeric(s.as_str()) => return Ok(false),
                    _ => {}
                },
                Kind::Ns(x) => {
                    if x.iter().any(|x| Self::named(&x.0, k)) {
                        return Ok(true);
                    }
                }
                _ => {}
            }
            if self.own(o, k)?.is_some() {
                return Ok(true);
            }
            match self.heap[o].proto {
                Some(p) => o = p,
                None => return Ok(false),
            }
        }
    }

    pub fn del_k(&mut self, o: O, k: &Key) -> Result<bool, Value> {
        match &self.heap[o].kind {
            Kind::Proxy(_) => return self.proxy_delete(o, k),
            Kind::Ns(x) if !k.is_sym() => return Ok(!x.iter().any(|x| Self::named(&x.0, k))),
            Kind::View(_) if matches!(k, Key::I(_)) => return Ok(self.own(o, k)?.is_none()),
            Kind::Host(_) => {
                if let Some(ok) = self.host_del(o, k)? {
                    return Ok(ok);
                }
            }
            _ => {}
        }
        match self.own(o, k)? {
            None => Ok(true),
            Some((_, f)) if f & C == 0 => Ok(false),
            _ => {
                self.unput(o, k);
                Ok(true)
            }
        }
    }

    /// Chiavi proprie in ordine: indici, testi, simboli.
    pub fn own_keys(&mut self, o: O) -> Result<Vec<Key>, Value> {
        self.touch(o);
        let mut v = if self.heap[o].is(EXOTIC) { self.host_keys(o) } else { Vec::new() };
        let ob = &self.heap[o];
        let n = ob.elems.len() + match &ob.kind {
            Kind::Prim(Value::Str(s)) => s.units(),
            Kind::View(w) => self.view_len(w).unwrap_or(0),
            _ => 0,
        };
        let m = ob.props.v.len();
        // una chiave qui, il testo di un indice da chi le vuole tutte, e l'elenco che ne esce
        self.room(n * 180 + m * 48, "Invalid array length")?;
        v.reserve(n + m + 1);
        let ob = &self.heap[o];
        match &ob.kind {
            Kind::Proxy(_) => return self.proxy_keys(o),
            Kind::Prim(Value::Str(s)) => v.extend((0..s.units() as u32).map(Key::I)),
            Kind::View(w) => v.extend((0..self.view_len(w).unwrap_or(0) as u32).map(Key::I)),
            Kind::Ns(x) => v.extend(x.iter().map(|x| Key::S(x.0.clone()))),
            _ => {}
        }
        v.extend(ob.elems.iter().enumerate().filter(|x| !matches!(x.1, Value::Hole)).map(|x| Key::I(x.0 as u32)));
        if ob.is(SPARSE) {
            v.extend(ob.props.iter().filter(|x| x.0.idx() != NO_IDX).map(|x| Key::I(x.0.idx())));
            v.sort_by_key(|k| if let Key::I(i) = k { *i } else { NO_IDX });
        }
        if let Kind::Array(_) = ob.kind {
            v.push(Key::S(self.atoms.get("length")));
        } else if let Kind::Prim(Value::Str(_)) = ob.kind {
            v.push(Key::S(self.atoms.get("length")));
        }
        let ob = &self.heap[o];
        let odd = ob.is(SPARSE);
        v.extend(ob.props.iter().filter(|(k, _)| !k.is(SYM) && !(odd && k.idx() != NO_IDX)).map(|x| Key::S(x.0.clone())));
        v.extend(ob.props.iter().filter(|(k, _)| k.is(SYM) && !k.is(PRIV)).map(|x| Key::S(x.0.clone())));
        Ok(v)
    }
    pub fn proto_of(&mut self, o: O) -> Result<Option<O>, Value> {
        if let Kind::Proxy(_) = self.heap[o].kind { self.proxy_proto(o) } else { Ok(self.heap[o].proto) }
    }
    pub fn set_proto(&mut self, o: O, p: Option<O>) -> Result<bool, Value> {
        if let Kind::Proxy(_) = self.heap[o].kind {
            return self.proxy_set_proto(o, p);
        }
        if self.heap[o].proto == p {
            return Ok(true);
        }
        if self.heap[o].is(NOEXT) || matches!(self.heap[o].kind, Kind::Ns(_)) || o == self.p.object {
            return Ok(false);
        }
        let mut q = p;
        while let Some(x) = q {
            if x == o {
                return Ok(false);
            }
            self.watch(x);
            if let Kind::Proxy(_) = self.heap[x].kind {
                break;
            }
            q = self.heap[x].proto;
        }
        self.heap[o].proto = p;
        Ok(true)
    }
    pub fn extensible(&mut self, o: O) -> Result<bool, Value> {
        if let Kind::Proxy(_) = self.heap[o].kind { self.proxy_ext(o, false) } else { Ok(!self.heap[o].is(NOEXT)) }
    }
    pub fn prevent_ext(&mut self, o: O) -> Result<bool, Value> {
        if let Kind::Proxy(_) = self.heap[o].kind {
            return self.proxy_ext(o, true);
        }
        self.heap[o].flags |= NOEXT;
        Ok(true)
    }

    // ── Proprietà: come le usa il codice ──────────────────────────────────────────────────

    /// Dove cercare le proprietà di un valore che non è un oggetto (`None` per `undefined` e `null`).
    pub fn proto_for(&self, v: &Value) -> Option<O> {
        Some(match v {
            Value::Obj(o) => *o,
            Value::Str(_) => self.p.string,
            Value::Int(_) | Value::Num(_) => self.p.number,
            Value::Bool(_) => self.p.boolean,
            Value::Sym(_) => self.p.symbol,
            Value::Big(_) => self.p.bigint,
            _ => return None,
        })
    }
    pub fn get_v(&mut self, v: &Value, k: &Key) -> Res {
        if let Value::Str(s) = v {
            match k {
                Key::I(i) => {
                    if let Some(c) = s.at(*i as usize) {
                        return Ok(self.char(c));
                    }
                }
                Key::S(n) if n.as_str() == "length" && !n.is(SYM) => return Ok(s.units().into()),
                _ => {}
            }
        }
        match self.proto_for(v) {
            Some(p) => self.get_k(p, k, v),
            None => {
                let (t, k) = (self.show(v), self.key_val(k));
                let k = self.show_key(&k);
                self.fail("TypeError", &brief!("Cannot read properties of {t} (reading '{k}')"))
            }
        }
    }
    pub fn get(&mut self, v: &Value, k: &str) -> Res {
        let k = self.key(k);
        self.get_v(v, &k)
    }
    /// Scrive; con `strict` un rifiuto è un errore.
    pub fn set_v(&mut self, t: &Value, k: &Key, v: Value, strict: bool) -> Result<(), Value> {
        let ok = match self.proto_for(t) {
            Some(o) => {
                if let (Value::Str(s), Key::I(i)) = (t, k) {
                    (*i as usize) >= s.units() && self.set_k(o, k, v, t)?
                } else {
                    self.set_k(o, k, v, t)?
                }
            }
            None => {
                let (t, k) = (self.show(t), self.key_val(k));
                let k = self.show_key(&k);
                return self.fail("TypeError", &brief!("Cannot set properties of {t} (setting '{k}')"));
            }
        };
        if ok || !strict {
            return Ok(());
        }
        let k2 = self.key_val(k);
        let name = self.show_key(&k2);
        let t2 = self.show_obj(t);
        // di chi è la proprietà: sua, o del prototipo
        let (mut at, mut own) = (t.obj(), None);
        while let (Some(o), None) = (at, &own) {
            (own, at) = (self.own(o, k)?, self.heap[o].proto);
        }
        let own = match t {
            Value::Obj(_) => own,
            _ => return self.fail("TypeError", &brief!("Cannot create property '{name}' on {} '{}'", self.type_of(t), self.show(t).trim_matches('"').to_string())),
        };
        match own {
            None if t.obj().is_some_and(|o| self.heap[o].is(NOEXT)) => self.fail("TypeError", &brief!("Cannot add property {name}, object is not extensible")),
            Some((Value::Acc(..), _)) => self.fail("TypeError", &brief!("Cannot set property {name} of {t2} which has only a getter")),
            _ => self.fail("TypeError", &brief!("Cannot assign to read only property '{name}' of object '{t2}'")),
        }
    }
    pub fn put(&mut self, t: &Value, k: &str, v: Value) -> Result<(), Value> {
        let k = self.key(k);
        self.set_v(t, &k, v, true)
    }
    fn get_e(&mut self, o: &Value, i: &Value) -> Res {
        if o.is_nil() {
            let (t, k) = (self.show(o), self.show(i));
            return self.fail("TypeError", &brief!("Cannot read properties of {t} (reading '{}')", k.trim_matches('"')));
        }
        let k = self.to_key(i)?;
        self.get_v(o, &k)
    }
    fn set_e(&mut self, o: &Value, i: &Value, v: Value, strict: bool) -> Result<(), Value> {
        if o.is_nil() {
            let (t, k) = (self.show(o), self.show(i));
            return self.fail("TypeError", &brief!("Cannot set properties of {t} (setting '{}')", k.trim_matches('"')));
        }
        let k = self.to_key(i)?;
        self.set_v(o, &k, v, strict)
    }
    fn delete(&mut self, o: &Value, i: &Value, strict: bool) -> Result<bool, Value> {
        if o.is_nil() {
            return self.fail("TypeError", "Cannot convert undefined or null to object");
        }
        let k = self.to_key(i)?;
        let ob = self.to_object(o)?;
        let ok = self.del_k(ob, &k)?;
        if !ok && strict {
            let k = self.key_val(&k);
            let (k, t) = (self.show_key(&k), self.show_obj(o));
            return self.fail("TypeError", &brief!("Cannot delete property '{k}' of {t}"));
        }
        Ok(ok)
    }
    /// `x in o`
    fn has_in(&mut self, k: &Value, o: &Value) -> Result<bool, Value> {
        let Value::Obj(ob) = o else {
            let (k, o) = (self.show(k), self.show(o));
            return self.fail("TypeError", &brief!("Cannot use 'in' operator to search for '{}' in {}", k.trim_matches('"'), o.trim_matches('"')));
        };
        let k = self.to_key(k)?;
        self.has_k(*ob, &k)
    }
    /// Un nome dentro un `with`.
    fn in_with(&mut self, o: &Value, k: &Key) -> Result<bool, Value> {
        let Value::Obj(ob) = o else { return Ok(false) };
        if !self.has_k(*ob, k)? {
            return Ok(false);
        }
        let u = Key::S(self.n.unscopables.clone());
        let u = self.get_v(o, &u)?;
        Ok(match u {
            Value::Obj(_) => !truthy(&self.get_v(&u, k)?),
            _ => true,
        })
    }
    /// Legge un nome trovato in un `with`: la ricerca stessa può averlo fatto sparire.
    fn get_with(&mut self, o: &Value, k: &Key, strict: bool) -> Res {
        let there = self.still(o, k, strict)?;
        if there { self.get_v(o, k) } else { Ok(Value::Undef) }
    }
    fn set_with(&mut self, o: &Value, k: &Key, v: Value, strict: bool) -> Result<(), Value> {
        self.still(o, k, strict)?;
        self.set_v(o, k, v, strict)
    }
    fn still(&mut self, o: &Value, k: &Key, strict: bool) -> Result<bool, Value> {
        let Value::Obj(ob) = o else { return Ok(false) };
        if self.has_k(*ob, k)? {
            return Ok(true);
        }
        if !strict {
            return Ok(false);
        }
        let k = self.key_val(k);
        let k = self.show_key(&k);
        self.fail("ReferenceError", &brief!("{k} is not defined"))
    }
    /// `super.k`: `o` è il prototipo in cui cercare.
    fn get_super(&mut self, o: &Value, k: &Value, this: &Value) -> Res {
        let Value::Obj(p) = o else { return self.get_e(&Value::Null, k) };
        let k = self.to_key(k)?;
        self.get_k(*p, &k, this)
    }
    fn set_super(&mut self, o: &Value, k: &Value, this: &Value, v: Value, strict: bool) -> Result<(), Value> {
        let Value::Obj(p) = o else { return self.set_e(&Value::Null, k, v, strict) };
        let k = self.to_key(k)?;
        if self.set_k(*p, &k, v, this)? || !strict { Ok(()) } else { self.fail("TypeError", "Cannot assign to read only property of super") }
    }
    /// Il metodo con quel nome, se c'è.
    pub fn method(&mut self, v: &Value, k: &str) -> Result<Option<Value>, Value> {
        let f = self.get(v, k)?;
        if f.is_nil() {
            return Ok(None);
        }
        if !self.is_callable(&f) {
            let t = self.show(&f);
            return self.fail("TypeError", &brief!("{t} is not a function"));
        }
        Ok(Some(f))
    }
    /// Chiama un metodo che deve esserci.
    pub fn invoke(&mut self, v: &Value, k: &str, args: &[Value]) -> Res {
        let f = self.get(v, k)?;
        if !self.is_callable(&f) {
            let t = self.show_obj(v);
            return self.fail("TypeError", &brief!("{t}.{k} is not a function"));
        }
        self.call(&f, v, args)
    }

    fn define_field(&mut self, o: &Value, k: &Value, v: Value) -> Result<(), Value> {
        let k = self.to_key(k)?;
        match o {
            Value::Obj(o) => self.create(*o, &k, v),
            _ => Ok(()),
        }
    }
    /// Metodo, lettura o scrittura di un oggetto o di una classe.
    fn define_method(&mut self, fl: u8, o: &Value, k: &Value, f: &Value) -> Result<(), Value> {
        let (Value::Obj(o), Value::Obj(f)) = (o, f) else { return Ok(()) };
        let (o, f) = (*o, *f);
        let kind = fl >> 1;
        let anon = match &mut self.heap[f].kind {
            Kind::Func { home, code, .. } => {
                *home = Some(o);
                code.name.is_none()
            }
            _ => false,
        };
        if anon {
            self.name_fn(f, k, ["", "get ", "set "][kind as usize]);
        }
        let k = self.to_key(k)?;
        let e = Some(fl & 1 != 0);
        let d = match kind {
            parse::M_FN => Desc { v: Some(f.into()), w: Some(true), e, c: Some(true), ..Desc::default() },
            parse::M_GET => Desc { get: Some(Some(f)), e, c: Some(true), ..Desc::default() },
            _ => Desc { set: Some(Some(f)), e, c: Some(true), ..Desc::default() },
        };
        self.define_or_throw(o, &k, d)
    }
    /// Un membro privato: chiave, valore, attributi.
    fn private(&self, o: &Value, k: &Value) -> Option<(Str, Value, u8)> {
        let (Value::Obj(o), Value::Sym(k)) = (o, k) else { return None };
        self.heap[*o].props.get(k).map(|p| (k.clone(), p.v.clone(), p.f))
    }
    fn add_private(&mut self, o: &Value, k: &Value, v: Value, f: u8) -> Result<(), Value> {
        let (Value::Obj(o), Value::Sym(k)) = (o, k) else { return Ok(()) };
        match (self.heap[*o].props.get_mut(k), v) {
            (None, v) => self.heap[*o].props.add(k.clone(), v, f),
            // le due metà di una proprietà a funzione
            (Some(Prop { v: Value::Acc(_, b @ None), .. }), Value::Acc(None, s)) => *b = s,
            (Some(Prop { v: Value::Acc(a @ None, _), .. }), Value::Acc(g, None)) => *a = g,
            _ => return self.fail("TypeError", &brief!("Cannot initialize {k} twice on the same object")),
        }
        Ok(())
    }

    /// `Object.assign` e `{...x}`: copia le proprietà visibili, tranne quelle elencate.
    pub fn copy_props(&mut self, to: &Value, from: &Value, but: &[Key]) -> Result<(), Value> {
        let (Value::Obj(t), false) = (to, from.is_nil()) else { return Ok(()) };
        let from = self.to_object(from)?;
        let plain = !self.heap[from].is(EXOTIC);
        for k in self.own_keys(from)? {
            if but.iter().any(|b| b.same(&k)) {
                continue;
            }
            let v = match self.own(from, &k)? {
                Some((_, f)) if f & E == 0 => continue,
                Some((v, _)) if plain && !matches!(v, Value::Acc(..)) => v,
                Some(_) => self.get_k(from, &k, &Value::Obj(from))?,
                None => continue,
            };
            self.create(*t, &k, v)?;
        }
        Ok(())
    }
    fn object_rest(&mut self, v: &Value, but: &Value) -> Res {
        let mut keys = Vec::new();
        if let Value::Obj(b) = but {
            for k in self.heap[*b].elems.clone() {
                keys.push(self.to_key(&k)?);
            }
        }
        let o = Value::Obj(self.new_obj());
        self.copy_props(&o, v, &keys)?;
        Ok(o)
    }

    // ── Tipi e conversioni ────────────────────────────────────────────────────────────────

    pub fn is_callable(&self, v: &Value) -> bool {
        matches!(v, Value::Obj(o) if self.heap[*o].is(CALL))
    }
    pub fn is_ctor(&self, v: &Value) -> bool {
        matches!(v, Value::Obj(o) if self.heap[*o].is(CTOR))
    }
    pub fn is_array(&mut self, v: &Value) -> Result<bool, Value> {
        let Value::Obj(mut o) = *v else { return Ok(false) };
        loop {
            match &self.heap[o].kind {
                Kind::Array(_) => return Ok(true),
                Kind::Proxy(Some((t, _))) => o = *t,
                Kind::Proxy(None) => return self.fail("TypeError", "Cannot perform 'IsArray' on a proxy that has been revoked"),
                _ => return Ok(false),
            }
        }
    }
    pub fn type_of(&self, v: &Value) -> &'static str {
        match v {
            Value::Undef | Value::Hole | Value::Obj(ALL) => "undefined",
            Value::Null => "object",
            Value::Bool(_) => "boolean",
            Value::Int(_) | Value::Num(_) => "number",
            Value::Str(_) => "string",
            Value::Sym(_) => "symbol",
            Value::Big(_) => "bigint",
            _ => if self.is_callable(v) { "function" } else { "object" },
        }
    }
    pub fn to_prim(&mut self, v: &Value, h: Hint) -> Res {
        let Value::Obj(_) = v else { return Ok(v.clone()) };
        if let Some(f) = self.method(v, "@@toPrimitive")? {
            let r = self.call(&f, v, &[["default", "number", "string"][h as usize].into()])?;
            if r.obj().is_none() {
                return Ok(r);
            }
            return self.fail("TypeError", "Cannot convert object to primitive value");
        }
        for k in if h == Hint::Str { ["toString", "valueOf"] } else { ["valueOf", "toString"] } {
            let f = self.get(v, k)?;
            if self.is_callable(&f) {
                let r = self.call(&f, v, &[])?;
                if r.obj().is_none() {
                    return Ok(r);
                }
            }
        }
        self.fail("TypeError", "Cannot convert object to primitive value")
    }
    pub fn to_str(&mut self, v: &Value) -> Result<Str, Value> {
        Ok(match v {
            Value::Str(s) => s.clone(),
            Value::Int(i @ 0..=9) => self.chars[*i as usize + 48].clone(),
            Value::Int(i) => i.to_string().into(),
            Value::Num(n) => num_str(*n).into(),
            Value::Bool(b) => self.atoms.get(if *b { "true" } else { "false" }),
            Value::Undef | Value::Hole => self.atoms.get("undefined"),
            Value::Null => self.atoms.get("null"),
            Value::Big(b) => self.square(b).to_string(10).into(),
            Value::Sym(_) => return self.fail("TypeError", "Cannot convert a Symbol value to a string"),
            _ => {
                let p = self.to_prim(v, Hint::Str)?;
                return self.to_str(&p);
            }
        })
    }
    pub fn to_num(&mut self, v: &Value) -> Result<f64, Value> {
        Ok(match v {
            Value::Int(i) => *i as f64,
            Value::Num(n) => *n,
            Value::Undef | Value::Hole => f64::NAN,
            Value::Null => 0.0,
            Value::Bool(b) => *b as u8 as f64,
            Value::Str(s) => str_num(s.as_str()),
            Value::Sym(_) => return self.fail("TypeError", "Cannot convert a Symbol value to a number"),
            Value::Big(_) => return self.fail("TypeError", "Cannot convert a BigInt value to a number"),
            _ => {
                let p = self.to_prim(v, Hint::Num)?;
                return self.to_num(&p);
            }
        })
    }
    /// Numero o `BigInt`.
    pub fn to_numeric(&mut self, v: &Value) -> Res {
        match self.to_prim(v, Hint::Num)? {
            Value::Big(b) => Ok(Value::Big(b)),
            v => Ok(Value::num(self.to_num(&v)?)),
        }
    }
    /// `ToIntegerOrInfinity`.
    pub fn to_int(&mut self, v: &Value) -> Result<f64, Value> {
        if let Value::Int(i) = v {
            return Ok(*i as f64);
        }
        let n = self.to_num(v)?;
        Ok(if n.is_nan() { 0.0 } else { math::trunc(n) + 0.0 })
    }
    /// Un indice relativo (`slice`, `at`…): negativo = dalla fine, sempre fra 0 e `len`.
    pub fn to_rel(&mut self, v: &Value, len: usize, def: usize) -> Result<usize, Value> {
        if v.is_undef() {
            return Ok(def);
        }
        let n = self.to_int(v)?;
        Ok(if n < 0.0 { (len as f64 + n).max(0.0) as usize } else { n.min(len as f64) as usize })
    }
    pub fn to_len(&mut self, v: &Value) -> Result<usize, Value> {
        Ok(self.to_int(v)?.clamp(0.0, 9007199254740991.0) as usize)
    }
    /// `length` di un oggetto simile a un array.
    pub fn length(&mut self, o: O) -> Result<usize, Value> {
        if let Kind::Array(_) = self.heap[o].kind {
            return Ok(self.len_of(o) as usize);
        }
        let n = self.get(&o.into(), "length")?;
        self.to_len(&n)
    }
    pub fn to_object(&mut self, v: &Value) -> Result<O, Value> {
        match v {
            Value::Obj(o) => Ok(*o),
            Value::Undef | Value::Null | Value::Hole => self.fail("TypeError", "Cannot convert undefined or null to object"),
            v => {
                let p = self.proto_for(v);
                let fl = if let Value::Str(_) = v { EXOTIC } else { 0 };
                Ok(self.alloc(Obj::new(p, Kind::Prim(v.clone()), fl)))
            }
        }
    }
    /// Il prototipo per un oggetto costruito con `nt` (`def`: quello di serie).
    pub fn proto_from(&mut self, nt: O, def: fn(&Protos) -> O) -> Result<O, Value> {
        self.proto_or(nt, def(&self.p))
    }
    pub fn proto_or(&mut self, mut nt: O, def: O) -> Result<O, Value> {
        if let Value::Obj(p) = self.get(&nt.into(), "prototype")? {
            self.watch(p);
            return Ok(p);
        }
        while let Kind::Proxy(p) = &self.heap[nt].kind {
            let Some((t, _)) = p else { return self.fail("TypeError", "Cannot perform 'construct' on a proxy that has been revoked") };
            nt = *t;
        }
        Ok(def)
    }
    /// Un prototipo che decide da sé come si scrive spegne le vie brevi.
    fn watch(&mut self, p: O) {
        self.odd_idx |= self.heap[p].is(EXOTIC);
        self.odd_proto |= matches!(self.heap[p].kind, Kind::Proxy(_));
    }

    fn lt(&mut self, a: &Value, b: &Value) -> Result<bool, Value> {
        Ok(self.compare(a, b)? == Some(Ordering::Less))
    }
    fn gt(&mut self, a: &Value, b: &Value) -> Result<bool, Value> {
        Ok(self.compare(a, b)? == Some(Ordering::Greater))
    }
    fn le(&mut self, a: &Value, b: &Value) -> Result<bool, Value> {
        Ok(matches!(self.compare(a, b)?, Some(Ordering::Less | Ordering::Equal)))
    }
    fn ge(&mut self, a: &Value, b: &Value) -> Result<bool, Value> {
        Ok(matches!(self.compare(a, b)?, Some(Ordering::Greater | Ordering::Equal)))
    }
    fn compare(&mut self, a: &Value, b: &Value) -> Result<Option<Ordering>, Value> {
        let (a, b) = (self.to_prim(a, Hint::Num)?, self.to_prim(b, Hint::Num)?);
        Ok(match (&a, &b) {
            (Value::Str(x), Value::Str(y)) => {
                self.host.doc.toil(x.bytes().min(y.bytes()) / 256);
                Some(str_cmp(x, y))
            }
            (Value::Big(x), Value::Str(y)) => self.read_big(y).map(|y| (**x).cmp(&y)),
            (Value::Str(x), Value::Big(y)) => self.read_big(x).map(|x| x.cmp(y)),
            _ => match (self.to_numeric(&a)?, self.to_numeric(&b)?) {
                (Value::Big(x), Value::Big(y)) => Some((*x).cmp(&y)),
                (Value::Big(x), y) => x.cmp_num(y.as_num().unwrap_or(f64::NAN)),
                (x, Value::Big(y)) => y.cmp_num(x.as_num().unwrap_or(f64::NAN)).map(Ordering::reverse),
                (x, y) => x.as_num().unwrap_or(f64::NAN).partial_cmp(&y.as_num().unwrap_or(f64::NAN)),
            },
        })
    }
    pub fn loose_eq(&mut self, a: &Value, b: &Value) -> Result<bool, Value> {
        if let Some(r) = same_kind_eq(a, b) {
            return Ok(r);
        }
        Ok(match (a, b) {
            (Value::Obj(_), _) => {
                let a = self.to_prim(a, Hint::Any)?;
                self.loose_eq(&a, b)?
            }
            (_, Value::Obj(_)) => {
                let b = self.to_prim(b, Hint::Any)?;
                self.loose_eq(a, &b)?
            }
            (Value::Bool(x), _) => self.loose_eq(&Value::Int(*x as i32), b)?,
            (_, Value::Bool(y)) => self.loose_eq(a, &Value::Int(*y as i32))?,
            (Value::Sym(_), _) | (_, Value::Sym(_)) => false,
            (Value::Big(x), Value::Str(s)) | (Value::Str(s), Value::Big(x)) => self.read_big(s).is_some_and(|y| **x == y),
            (Value::Big(x), n) | (n, Value::Big(x)) => x.cmp_num(n.as_num().unwrap_or(f64::NAN)) == Some(Ordering::Equal),
            _ => self.to_num(a)? == self.to_num(b)?,
        })
    }
    fn add(&mut self, a: Value, b: Value) -> Res {
        let (a, b) = (self.to_prim(&a, Hint::Any)?, self.to_prim(&b, Hint::Any)?);
        if a.str().is_some() || b.str().is_some() {
            let (x, y) = (self.to_str(&a)?, self.to_str(&b)?);
            return Ok(self.cat(&x, &y)?.into());
        }
        match (self.to_numeric(&a)?, self.to_numeric(&b)?) {
            (Value::Big(x), Value::Big(y)) => self.big(Some(x.add(&y))),
            (Value::Big(_), _) | (_, Value::Big(_)) => self.mixed(),
            (x, y) => Ok(Value::num(x.as_num().unwrap_or(f64::NAN) + y.as_num().unwrap_or(f64::NAN))),
        }
    }
    fn mixed(&mut self) -> Res {
        self.fail("TypeError", "Cannot mix BigInt and other types, use explicit conversions")
    }
    /// Leggere e scrivere un `BigInt` costa il quadrato delle sue cifre.
    pub fn square<'a>(&self, b: &'a Big) -> &'a Big {
        self.host.doc.toil(b.size() * b.size() / 64);
        b
    }
    pub fn read_big(&self, s: &Str) -> Option<Big> {
        Big::parse_str(s.as_str()).inspect(|b| _ = self.square(b))
    }
    /// Un `BigInt` calcolato (`None` = troppo grande).
    pub fn big(&mut self, b: Option<Big>) -> Res {
        match b {
            Some(b) => Ok(Value::Big(Rc::new(b))),
            None => self.fail("RangeError", "Maximum BigInt size exceeded"),
        }
    }
    pub fn arith(&mut self, op: Bin, a: Value, b: Value) -> Res {
        let (a, b) = (self.to_numeric(&a)?, self.to_numeric(&b)?);
        let (x, y) = match (&a, &b) {
            (Value::Big(x), Value::Big(y)) => {
                let (m, n) = (x.size(), y.size());
                self.host.doc.toil(match op {
                    Bin::Mul => m * n / 32,
                    Bin::Div | Bin::Mod => m.saturating_sub(n) * n / 32,
                    _ => (m + n) / 32,
                });
                let r = match op {
                    Bin::Sub => Some(x.sub(y)),
                    Bin::Mul => x.mul(y),
                    Bin::Div | Bin::Mod => {
                        if y.is_zero() {
                            return self.fail("RangeError", "Division by zero");
                        }
                        let (q, r) = x.div_rem(y);
                        Some(if op == Bin::Div { q } else { r })
                    }
                    Bin::Pow => {
                        if y.is_neg() {
                            return self.fail("RangeError", "Exponent must be non-negative");
                        }
                        x.pow(y).inspect(|r| _ = self.square(r))
                    }
                    Bin::And => Some(x.bit(y, |a, b| a & b)),
                    Bin::Or => Some(x.bit(y, |a, b| a | b)),
                    Bin::Xor => Some(x.bit(y, |a, b| a ^ b)),
                    Bin::Shl => x.shl(y),
                    Bin::Shr => x.shr(y),
                    Bin::Ushr => return self.fail("TypeError", "BigInts have no unsigned right shift, use >> instead"),
                };
                return self.big(r);
            }
            (Value::Big(_), _) | (_, Value::Big(_)) => return self.mixed(),
            _ => (a.as_num().unwrap_or(f64::NAN), b.as_num().unwrap_or(f64::NAN)),
        };
        let (i, j) = (to_i32(x), to_i32(y));
        Ok(match op {
            Bin::Sub => Value::num(x - y),
            Bin::Mul => Value::num(x * y),
            Bin::Div => Value::num(x / y),
            Bin::Mod => Value::num(fmod(x, y)),
            Bin::Pow => Value::num(math::pow(x, y)),
            Bin::And => Value::Int(i & j),
            Bin::Or => Value::Int(i | j),
            Bin::Xor => Value::Int(i ^ j),
            Bin::Shl => Value::Int(i.wrapping_shl(j as u32)),
            Bin::Shr => Value::Int(i.wrapping_shr(j as u32)),
            Bin::Ushr => (i as u32).wrapping_shr(j as u32).into(),
        })
    }
    fn inc(&mut self, v: &Value, by: i32) -> Res {
        match self.to_numeric(v)? {
            Value::Big(b) => self.big(Some(b.add(&Big::from_i64(by as i64)))),
            v => Ok(Value::num(v.as_num().unwrap_or(f64::NAN) + by as f64)),
        }
    }
    fn negate(&mut self, v: &Value) -> Res {
        match self.to_numeric(v)? {
            Value::Big(b) => self.big(Some(b.neg())),
            v => Ok(Value::num(-v.as_num().unwrap_or(f64::NAN))),
        }
    }
    fn bit_not(&mut self, v: &Value) -> Res {
        match self.to_numeric(v)? {
            Value::Big(b) => self.big(Some(b.neg().sub(&Big::from_i64(1)))),
            v => Ok(Value::Int(!to_i32(v.as_num().unwrap_or(f64::NAN)))),
        }
    }
    pub fn instance_of(&mut self, x: &Value, f: &Value) -> Result<bool, Value> {
        let mut f = f.clone();
        loop {
            let Value::Obj(c) = f else { return self.fail("TypeError", "Right-hand side of 'instanceof' is not an object") };
            match self.method(&f, "@@hasInstance")? {
                Some(h) if h.obj() != Some(self.p.has_instance) => return Ok(truthy(&self.call(&h, &f, &[x.clone()])?)),
                _ if !self.heap[c].is(CALL) => return self.fail("TypeError", "Right-hand side of 'instanceof' is not callable"),
                _ => match &self.heap[c].kind {
                    Kind::Bound(b) => f = b.0.into(),
                    _ => return self.has_instance(x, c),
                },
            }
        }
    }
    pub fn has_instance(&mut self, x: &Value, c: O) -> Result<bool, Value> {
        if !self.heap[c].is(CALL) {
            return Ok(false);
        }
        if let Kind::Bound(b) = &self.heap[c].kind {
            let t = b.0.into();
            return self.instance_of(x, &t);
        }
        let Value::Obj(mut o) = *x else { return Ok(false) };
        let p = self.get(&c.into(), "prototype")?;
        let Value::Obj(p) = p else {
            let t = self.show(&p);
            return self.fail("TypeError", &brief!("Function has non-object prototype '{t}' in instanceof check"));
        };
        while let Some(q) = self.proto_of(o)? {
            if q == p {
                return Ok(true);
            }
            o = q;
        }
        Ok(false)
    }

    // ── Iterazione ────────────────────────────────────────────────────────────────────────

    /// Un array normale, che si scorre senza passare dal suo iteratore.
    pub fn plain_array(&self, o: O) -> bool {
        let ob = &self.heap[o];
        let same = |o: O, k: &Str, f: O| matches!(self.heap[o].props.get(k), Some(Prop { v: Value::Obj(x), .. }) if *x == f);
        matches!(ob.kind, Kind::Array(_))
            && ob.proto == Some(self.p.array)
            && (ob.props.v.is_empty() || ob.props.find(&self.n.iterator).is_none())
            && same(self.p.array, &self.n.iterator, self.p.array_values)
            && self.array_next.as_ref().is_none_or(|(k, f)| same(self.p.array_iterator, k, *f))
    }
    pub fn steps(&mut self, v: &Value) -> Result<Steps, Value> {
        match v {
            Value::Obj(o) if self.plain_array(*o) => Ok(Steps { o: v.clone(), next: Value::Hole, st: Value::Int(0) }),
            v => self.steps_plain(v),
        }
    }
    fn steps_plain(&mut self, v: &Value) -> Result<Steps, Value> {
        let f = if v.is_nil() { Value::Undef } else { self.get(v, "@@iterator")? };
        if !self.is_callable(&f) {
            let t = self.show_obj(v);
            return self.fail("TypeError", &brief!("{t} is not iterable"));
        }
        self.steps_from(v, &f)
    }
    pub fn steps_from(&mut self, v: &Value, f: &Value) -> Result<Steps, Value> {
        let o = self.call(f, v, &[])?;
        if o.obj().is_none() {
            return self.fail("TypeError", "Result of the Symbol.iterator method is not an object");
        }
        let next = self.get(&o, "next")?;
        Ok(Steps { o, next, st: Value::Bool(false) })
    }
    fn steps_async(&mut self, v: &Value) -> Result<Steps, Value> {
        let f = if v.is_nil() { Value::Undef } else { self.get(v, "@@asyncIterator")? };
        let mut s = if f.is_nil() {
            // da sincrono ad asincrono: la conversione è scritta in JavaScript
            let s = self.steps_plain(v)?;
            let o = self.help("asyncFromSync", &[s.o, s.next])?;
            let next = self.get(&o, "next")?;
            Steps { o, next, st: Value::Undef }
        } else if !self.is_callable(&f) {
            let t = self.show_obj(v);
            return self.fail("TypeError", &brief!("{t} is not async iterable"));
        } else {
            self.steps_from(v, &f)?
        };
        s.st = Value::Undef;
        Ok(s)
    }
    /// Chiama una funzione del preludio.
    pub fn help(&mut self, name: &str, args: &[Value]) -> Res {
        let k = self.atoms.get(name);
        let f = self.helpers.iter().find(|x| x.0.same(&k)).map_or(Value::Undef, |x| x.1.into());
        self.call(&f, &Value::Undef, args)
    }
    /// Il prossimo valore (`None` = finito).
    pub fn step(&mut self, s: &mut Steps) -> Result<Option<Value>, Value> {
        let Value::Obj(o) = s.o else { return Ok(None) };
        match (&s.next, &s.st) {
            (Value::Hole, Value::Int(i)) => {
                let i = *i as u32;
                if i >= self.len_of(o) {
                    // finito per sempre, anche se l'array poi cresce
                    s.st = Value::Bool(true);
                    return Ok(None);
                }
                s.st = Value::Int(i as i32 + 1);
                self.get_k(o, &Key::I(i), &s.o).map(Some)
            }
            (Value::Null, Value::Int(i)) => {
                let mut i = *i as usize;
                let Some(Value::Obj(t)) = self.heap[o].elems.first().cloned() else { return Ok(None) };
                while let Some(k) = self.heap[o].elems.get(i).cloned() {
                    i += 1;
                    s.st = Value::Int(i as i32);
                    // una chiave tolta durante il giro si salta
                    let key = self.to_key(&k)?;
                    if self.has_k(t, &key)? {
                        return Ok(Some(k));
                    }
                }
                Ok(None)
            }
            (_, Value::Bool(true)) => Ok(None),
            (Value::Obj(n), _) if matches!(self.heap[o].kind, Kind::Iter(_)) && self.nexts.contains(n) => {
                let v = self.iter_next(o)?;
                s.st = Value::Bool(v.is_none());
                Ok(v)
            }
            _ => {
                s.st = Value::Bool(true);
                let r = self.call(&s.next.clone(), &s.o.clone(), &[])?;
                if r.obj().is_none() {
                    let t = self.show(&r);
                    return self.fail("TypeError", &brief!("Iterator result {t} is not an object"));
                }
                if truthy(&self.get(&r, "done")?) {
                    return Ok(None);
                }
                let v = self.get(&r, "value")?;
                s.st = Value::Bool(false);
                Ok(Some(v))
            }
        }
    }
    pub fn collect(&mut self, s: &mut Steps) -> Result<Vec<Value>, Value> {
        let mut v = Vec::new();
        while let Some(x) = self.step(s)? {
            self.more(&v)?;
            v.push(x);
        }
        Ok(v)
    }
    /// Chiude un iteratore lasciato a metà.
    pub fn close(&mut self, s: &Steps) -> Result<(), Value> {
        if !matches!(s.st, Value::Bool(false)) {
            return Ok(());
        }
        if let Some(f) = self.method(&s.o, "return")? {
            let r = self.call(&f, &s.o, &[])?;
            if r.obj().is_none() {
                let t = self.show(&r);
                return self.fail("TypeError", &brief!("{t} is not an object"));
            }
        }
        Ok(())
    }
    /// Chiude dopo un errore; con `asy` torna la risposta da aspettare.
    fn abort(&mut self, s: &Steps, asy: bool) -> Res {
        if !asy {
            return self.close(s).map(|_| Value::Undef);
        }
        match self.method(&s.o, "return")? {
            Some(f) => self.call(&f, &s.o, &[]),
            None => Ok(self.new_obj().into()),
        }
    }
    /// Scorre un valore; `f` torna false per fermarsi.
    pub fn iterate(&mut self, v: &Value, f: &mut dyn FnMut(&mut Interp, Value) -> Result<bool, Value>) -> Result<(), Value> {
        let mut s = self.steps(v)?;
        self.hold(&s.o);
        while let Some(x) = self.step(&mut s)? {
            match f(self, x) {
                Ok(true) => {}
                Ok(false) => return self.close(&s),
                Err(e) => {
                    self.hold(&e);
                    let _ = self.close(&s);
                    return Err(e);
                }
            }
        }
        Ok(())
    }
    pub fn list(&mut self, v: &Value) -> Result<Vec<Value>, Value> {
        let mut s = self.steps(v)?;
        self.collect(&mut s)
    }
    fn spread(&mut self, a: &Value, v: &Value) -> Result<(), Value> {
        let Value::Obj(a) = *a else { return Ok(()) };
        if let Value::Obj(o) = v {
            let ob = &self.heap[*o];
            if self.plain_array(*o) && !ob.is(SPARSE) && self.len_of(*o) as usize == ob.elems.len() {
                let n = ob.elems.len();
                self.room(n * 16, "memoria esaurita")?;
                self.grow(a, n)?;
                let mut x = self.heap[*o].elems.clone();
                x.iter_mut().for_each(|v| *v = core::mem::take(v).or_undef());
                self.heap[a].elems.append(&mut x);
                return Ok(());
            }
        }
        self.iterate(v, &mut |it, x| {
            it.grow(a, 1)?;
            it.heap[a].elems.push(x);
            Ok(true)
        })
    }
    /// Richiesta di `yield*` all'iteratore interno: tipo 0 avanti, 1 errore, 2 fine.
    fn ask(&mut self, s: &Steps, mode: u8, v: Value, asy: bool) -> Res {
        match mode {
            0 => self.call(&s.next, &s.o, &[v]),
            1 => match self.method(&s.o, "throw")? {
                Some(f) => self.call(&f, &s.o, &[v]),
                None => {
                    self.abort(&Steps { st: Value::Bool(false), ..s.clone() }, asy)?;
                    self.fail("TypeError", "The iterator does not provide a 'throw' method")
                }
            },
            _ => match self.method(&s.o, "return")? {
                Some(f) => self.call(&f, &s.o, &[v]),
                None if asy => self.help("awaitDone", &[v]),
                None => Ok(self.iter_result(v, true)),
            },
        }
    }
    /// Le chiavi di `for…in`: proprie e ereditate, senza doppioni.
    fn for_in(&mut self, v: &Value) -> Result<Steps, Value> {
        let mut out = Vec::new();
        if !v.is_nil() {
            let o = self.to_object(v)?;
            out.push(o.into());
            let mut seen: Vec<Key> = Vec::new();
            let mut at = Some(o);
            while let Some(x) = at {
                let next = self.proto_of(x)?;
                let ob = &self.heap[x];
                // i prototipi di serie non hanno niente di visibile
                let empty = x != o && ob.elems.is_empty() && !ob.is(EXOTIC | SPARSE) && ob.props.iter().all(|(k, p)| p.f & E == 0 || k.is(SYM));
                if !empty {
                    for k in self.own_keys(x)? {
                        if k.is_sym() || (x != o && seen.iter().any(|s| s.same(&k))) {
                            continue;
                        }
                        let vis = self.own(x, &k)?.is_some_and(|p| p.1 & E != 0);
                        if vis {
                            out.push(self.key_val(&k));
                        }
                        if next.is_some() {
                            seen.push(k);
                        }
                    }
                }
                at = next;
            }
        }
        let o = self.new_array(out);
        Ok(Steps { o, next: Value::Null, st: Value::Int(1) })
    }

    // ── Programmi ─────────────────────────────────────────────────────────────────────────

    /// Le variabili globali di un programma: prima si controllano tutte, poi si creano. Tipi: 0 `var`, 1 `let` e
    /// `class`, 2 `const`, 3 funzione, 4 funzione in un blocco (se non si può creare, pazienza).
    fn globals(&mut self, v: &[(Str, u8)], eval: bool) -> Result<(), Value> {
        let g = self.global;
        let ext = !self.heap[g].is(NOEXT);
        let mut new = Vec::new();
        for (k, kind) in v {
            let (own, taken) = (self.own(g, &Key::S(k.clone()))?, self.lex.find(k).is_some());
            let ok = match (kind, &own) {
                (1 | 2, _) => true,
                (_, None) => ext,
                (3, Some((v, f))) => f & C != 0 || (f & (W | E) == W | E && !matches!(v, Value::Acc(..))),
                _ => true,
            };
            let fixed = matches!((kind, &own), (1 | 2, Some((_, f))) if f & C == 0);
            if *kind != 4 && (taken || fixed || !ok) {
                return self.fail(if ok { "SyntaxError" } else { "TypeError" }, &brief!("Identifier '{k}' has already been declared"));
            }
            if ok && !taken && (own.is_none() || matches!(kind, 1 | 2)) {
                new.push((k, *kind));
            }
        }
        // prima le funzioni, poi le `var`: è anche l'ordine delle chiavi
        new.sort_by_key(|x| x.1 != 3);
        for (k, kind) in new {
            match kind {
                1 | 2 => {
                    k.kind.set(k.kind.get() | LEX);
                    self.lex.add(k.clone(), Value::Hole, if kind == 1 { W } else { 0 })
                }
                _ => self.put_own(g, &Key::S(k.clone()), Value::Undef, if eval { WEC } else { W | E }),
            }
        }
        Ok(())
    }
    pub fn source(text: &str, url: &str) -> Source {
        Source { text: text.into(), url: url.into(), eval: false, value: false, hidden: false, old: Default::default(), imps: Default::default(), meta: Default::default() }
    }
    /// Analizza e compila; un errore di sintassi diventa un'eccezione.
    pub fn compile(&mut self, src: Source, goal: Goal, outer: Option<Rc<Around>>) -> Result<(Rc<Code>, parse::ModInfo), Value> {
        self.heap.since += src.text.len() / 4;
        let (src, lim) = (Rc::new(src), self.limit());
        let r = parse::parse(&src.text, &mut self.atoms, goal, lim).and_then(|(f, i)| match compile::missing(&i.privs, &outer) {
            Some(n) => Err(parse::no_field(n)),
            None => compile::compile(f, &mut self.atoms, src.clone(), outer, lim).map(|c| (c, i)),
        });
        r.map_err(|e| self.syntax_error(&e))
    }
    pub fn limit(&self) -> parse::Limit {
        parse::Limit::new(self.floor, crate::mem::Free(self.free))
    }
    pub fn syntax_error(&mut self, e: &str) -> Value {
        // questi due non sono colpa del testo, e la riga non dice niente
        let short = ["Maximum call stack size exceeded", "Out of memory: the script is too large"].into_iter().find(|m| e.starts_with(m));
        self.err(if short.is_some() { "RangeError" } else { "SyntaxError" }, short.unwrap_or(e))
    }
    /// Quadro di un codice che non è una funzione.
    fn frame(&mut self, code: Rc<Code>, this: Value, env: Option<O>, ret: Ret) -> Result<(), Value> {
        self.window(0, code.nregs)?;
        let base = self.end() as u32;
        self.frames.push(Frame { code, base, pc: 0, ret, env, func: None, this, nt: None, argc: 0, gen: None, prom: None });
        Ok(())
    }
    /// Esegue codice di primo livello.
    pub fn exec(&mut self, code: Rc<Code>, this: Value, env: Option<O>) -> Res {
        self.frame(code, this, env, Ret::Out)?;
        self.nested()
    }
    /// Uno script intero con il suo indirizzo; con `value` serve il valore dell'ultima espressione.
    pub fn run_source(&mut self, text: &str, url: &str, value: bool) -> Res {
        self.room(text.len() * 4, "memoria esaurita")?;
        let (c, _) = self.compile(Source { value, ..Self::source(&inside(text), url) }, Goal::Script, None)?;
        self.exec(c, self.global.into(), None)
    }
    /// `eval` chiamato per nome: vede le variabili di chi lo chiama.
    fn direct_eval(&mut self, x: &Value, code: &Rc<Code>, k: usize, env: Option<O>, ret: Ret) -> Result<Go, Value> {
        let Value::Str(s) = x else { return Ok(Go::Val(x.clone())) };
        let Site { scope, fl, .. } = &code.evals[k];
        let (scope, fl) = (scope.clone(), *fl);
        let src = Source { eval: true, value: true, imps: code.src.imps.clone(), ..Self::source(s.as_str(), &code.src.url) };
        let (c, _) = self.compile(src, Goal::Eval(parse::eval_cx(fl), fl & STRICT != 0), Some(scope))?;
        let this = self.frames.last().map_or(Value::Undef, |f| f.this.clone());
        self.frame(c, this, env, ret)?;
        Ok(Go::Frame)
    }
    pub fn indirect_eval(&mut self, x: &Value) -> Res {
        let Value::Str(s) = x else { return Ok(x.clone()) };
        let src = Source { eval: true, value: true, ..Self::source(s.as_str(), "eval") };
        let (c, _) = self.compile(src, Goal::Eval(0, false), None)?;
        self.exec(c, self.global.into(), None)
    }

    /// Classe nuova: costruttore e prototipo.
    fn new_class(&mut self, parent: Option<Value>, code: Rc<Fun>, env: Option<O>) -> Result<(O, O), Value> {
        let (mut pp, mut cp) = (Some(self.p.object), self.p.function);
        if let Some(v) = parent {
            if let Value::Null = v {
                pp = None;
            } else {
                if !self.is_ctor(&v) {
                    let t = self.show(&v);
                    return self.fail("TypeError", &brief!("Class extends value {t} is not a constructor or null"));
                }
                pp = match self.get(&v, "prototype")? {
                    Value::Obj(p) => Some(p),
                    Value::Null => None,
                    p => {
                        let t = self.show(&p);
                        return self.fail("TypeError", &brief!("Class extends value does not have valid prototype property {t}"));
                    }
                };
                cp = v.obj().unwrap_or(cp);
            }
        }
        pp.into_iter().chain([cp]).for_each(|p| self.watch(p));
        let p = self.alloc(Obj::new(pp, Kind::Plain, 0));
        let c = self.closure(code, env);
        self.hold(&c.into());
        self.heap[c].proto = Some(cp);
        self.heap[c].flags |= CTOR;
        if let Kind::Func { home, .. } = &mut self.heap[c].kind {
            *home = Some(p);
        }
        self.touch(c);
        self.set_raw(c, "prototype", p.into(), 0);
        self.set_raw(p, "constructor", c.into(), WC);
        Ok((c, p))
    }

    // ── Passi e pulizia ───────────────────────────────────────────────────────────────────

    /// È ora di fermarsi un momento: c'è tanta roba nuova, o poca memoria.
    #[inline(always)]
    pub(super) fn full(&self) -> bool {
        self.heap.since > self.look || self.free.load(Relaxed) < self.alarm
    }
    /// Punto sicuro: si contano i passi e, se serve, si puliscono gli oggetti.
    #[cold]
    pub(super) fn pause(&mut self) -> Result<(), Value> {
        if self.log.len() > 10_000 {
            self.log.drain(..5_000);
        }
        if self.heap.since > self.gc_at || self.free.load(Relaxed) < self.alarm || self.dry {
            self.gc();
            self.steps += self.heap.live as u64;
            let half = self.left() / 2;
            self.alarm = half + self.kept();
            if half < RESERVE / 8 || self.dry {
                return self.stop(FULL);
            }
        }
        self.look = self.gc_at.min(self.heap.since + LOOK);
        if self.host.doc.fuel.get() > 0 { Ok(()) } else { self.spend() }
    }
    /// Un giro di un ciclo lungo dentro una nativa: qui non si pulisce, ha valori in mano.
    #[inline]
    pub fn tick(&mut self) -> Result<(), Value> {
        let left = self.host.doc.fuel.get_mut();
        *left -= 1;
        if *left > 0 { Ok(()) } else { self.spend() }
    }
    /// Mette in conto i passi dall'ultimo controllo; torna quanti ne restavano (meno di zero: li ha spesi una nativa).
    fn count(&mut self) -> i64 {
        let left = self.host.doc.fuel.replace(CHUNK);
        self.steps += CHUNK.saturating_sub(left) as u64;
        left
    }
    #[cold]
    fn spend(&mut self) -> Result<(), Value> {
        let left = self.count();
        self.beat = self.pulse.load(Relaxed);
        if self.dry || self.host.doc.dry.get() || self.over(self.atoms.need().max(BIG)) {
            return self.stop(FULL);
        }
        // chi ha già esagerato ha ogni volta metà tempo
        let k = 1 << self.late;
        if left <= -TIRED || self.steps > self.max_steps / k || self.time.is_some_and(|t| t() - self.since > LONG / k as f64) {
            return self.stop(LATE);
        }
        Ok(())
    }
    /// Ferma la pagina: nessun `catch` prende questo errore.
    pub fn stop(&mut self, why: &'static str) -> Result<(), Value> {
        self.halt = Some(why);
        self.fail("Error", why)
    }
    /// La pila di Rust sta finendo? Lo chiede ogni funzione che può richiamare sé stessa.
    #[inline]
    pub fn deep(&self) -> bool {
        here() < self.floor
    }
    /// Chi ospita il motore può dargli più pila (o meno), contata da qui.
    pub fn set_stack(&mut self, n: usize) {
        self.floor = here().saturating_sub(n);
    }
    /// Memoria che non si dà via: i testi da unire, la riserva e quello che serve a pulire gli oggetti.
    fn kept(&self) -> usize {
        value::debt() + RESERVE + self.heap.live * 5
    }
    /// Memoria che resta alla pagina.
    fn left(&self) -> usize {
        self.free.load(Relaxed).saturating_sub(self.kept())
    }
    fn over(&self, n: usize) -> bool {
        n >= BIG && n > self.left()
    }
    /// C'è posto per altri `n` byte? Lo chiede prima chi ne vuole tanti in una volta.
    pub fn room(&mut self, n: usize, msg: &str) -> Result<(), Value> {
        self.heap.since += n / 32;
        if self.over(n) { self.fail("RangeError", msg) } else { Ok(()) }
    }
    /// Come `room`, per un testo che cresce fino a `n` byte.
    pub fn fits(&mut self, n: usize) -> Result<(), Value> {
        if n > MAX_STR || self.over(n * 2) { self.fail("RangeError", "Invalid string length") } else { Ok(()) }
    }
    /// Un testo vuoto con il posto per `n` byte.
    pub fn text(&mut self, n: usize) -> Result<String, Value> {
        if n > MAX_STR || self.over(n) { self.fail("RangeError", "Invalid string length") } else { Ok(String::with_capacity(n)) }
    }
    /// Come `room`, per altri `n` elementi in un array.
    #[inline]
    fn grow(&mut self, o: O, n: usize) -> Result<(), Value> {
        self.tick()?;
        let v = &self.heap[o].elems;
        let len = v.len() + n;
        if len <= v.capacity() { Ok(()) } else { self.room(len * 32, "Invalid array length") }
    }
    /// Come `grow`, per un elenco che una nativa sta riempiendo.
    #[inline]
    pub fn more<T>(&mut self, v: &Vec<T>) -> Result<(), Value> {
        self.tick()?;
        if v.len() < v.capacity() { Ok(()) } else { self.room(v.len() * 2 * size_of::<T>(), "Invalid array length") }
    }
    /// Concatena, se c'è posto anche per unire i pezzi.
    pub fn cat(&mut self, x: &Str, y: &Str) -> Result<Str, Value> {
        let n = x.bytes() + y.bytes();
        if n >= BIG {
            if n > MAX_STR {
                return self.fail("RangeError", "Invalid string length");
            }
            // tante corde in sospeso si uniscono subito: così le loro parti si liberano
            if self.left() < n * 4 && n + RESERVE / 2 < self.free.load(Relaxed) {
                (x.as_str(), y.as_str());
            }
            self.room(n * 2, "Invalid string length")?;
        }
        Ok(x.cat(y))
    }

    /// Segna gli oggetti raggiungibili e libera gli altri.
    pub fn gc(&mut self) {
        let mut st = Marks::new(&self.heap);
        self.p.all(&mut |o| st.push(o));
        st.push(self.global);
        st.extend(&self.temps);
        st.extend(&self.keep);
        st.extend(&self.rejected);
        st.extend(self.callee.iter().chain(&self.nt).chain(&self.gen_next).chain(&self.nexts).chain(&self.typed_protos).chain(&self.typed_ctors));
        st.extend(self.tpls.values().map(|x| x.1));
        st.extend(self.helpers.iter().map(|x| x.1));
        self.lex.v.iter().for_each(|p| vm::mark(&p.v, &mut st));
        // sopra il quadro in cima c'è solo quello che resta dei quadri finiti
        self.stack.truncate(self.end());
        self.stack.iter().for_each(|v| vm::mark(v, &mut st));
        self.frames.iter().for_each(|f| {
            Self::mark_frame(f, &mut st);
            Self::mark_source(&f.code.src, &mut st);
        });
        self.jobs.iter().for_each(|j| j.mark(&mut st));
        for t in &self.timers {
            t.args.iter().chain([&t.f]).for_each(|v| vm::mark(v, &mut st));
        }
        self.loader.mark(&mut st);
        self.modules.iter().for_each(|m| m.mark(&mut st));
        self.host.roots(&mut st);
        let mut weak = Vec::new();
        let mut refs = Vec::new();
        loop {
            while let Some(o) = st.pop() {
                let ob = &self.heap[o];
                st.extend(ob.proto);
                ob.props.v.iter().for_each(|p| vm::mark(&p.v, &mut st));
                ob.elems.iter().for_each(|v| vm::mark(v, &mut st));
                match &ob.kind {
                    Kind::Func { code, env, home, fields } => {
                        st.extend(env.iter().chain(home).chain(fields));
                        Self::mark_source(&code.src, &mut st);
                    }
                    Kind::Clos(c) => c.1.iter().for_each(|v| vm::mark(v, &mut st)),
                    Kind::Bound(b) => {
                        st.push(b.0);
                        b.2.iter().chain([&b.1]).for_each(|v| vm::mark(v, &mut st));
                    }
                    Kind::Args(Some(m)) => st.push(m.0),
                    Kind::Map(c) | Kind::Set(c) => c.mark(&mut st),
                    Kind::WeakMap(_) | Kind::WeakSet(_) => weak.push(o),
                    Kind::WeakRef(_) => refs.push(o),
                    Kind::Iter(i) => i.mark(&mut st),
                    Kind::Gen(g) => Self::mark_gen(g, &mut st),
                    Kind::Promise(p) => p.mark(&mut st),
                    Kind::Proxy(Some((a, b))) => st.extend([*a, *b]),
                    Kind::View(w) | Kind::Data(w) => st.push(w.buf),
                    Kind::Ns(x) => st.extend(x.iter().map(|x| x.1)),
                    Kind::Node(n) => self.host.mark_tree(*n as usize, &mut st),
                    Kind::Host(x) => self.host.mark(x, &mut st),
                    _ => {}
                }
            }
            // un valore di `WeakMap` vive solo se la sua chiave vive
            for w in &weak {
                if let Kind::WeakMap(c) = &self.heap[*w].kind {
                    for (k, v) in c.pairs() {
                        if matches!(k, Value::Obj(k) if st.has(*k)) || matches!(k, Value::Sym(_)) {
                            vm::mark(v, &mut st);
                        }
                    }
                }
            }
            if st.is_empty() {
                break;
            }
        }
        for w in weak {
            let mut kind = core::mem::replace(&mut self.heap[w].kind, Kind::Plain);
            if let Kind::WeakMap(c) | Kind::WeakSet(c) = &mut kind {
                c.retain(|k| !matches!(k, Value::Obj(k) if !st.has(*k)));
            }
            self.heap[w].kind = kind;
        }
        for r in refs {
            let dead = matches!(&self.heap[r].kind, Kind::WeakRef(Some(Value::Obj(x))) if !st.has(*x));
            if dead {
                self.heap[r].kind = Kind::WeakRef(None);
            }
        }
        self.host.sweep(&st);
        self.heap.sweep(&st);
        if self.gc_at > 0 {
            self.gc_at = (self.heap.live * 4).max(YOUNG);
        }
        self.atoms.purge();
    }

    // ── Mostrare ──────────────────────────────────────────────────────────────────────────

    pub fn show_key(&self, k: &Value) -> String {
        match k {
            Value::Sym(s) if s.is(PRIV) => s.as_str().into(),
            Value::Sym(s) => format!("Symbol({s})"),
            Value::Str(s) => s.as_str().into(),
            v => v.as_num().map_or(String::new(), num_str),
        }
    }
    /// Un valore dentro un messaggio d'errore.
    pub fn show(&self, v: &Value) -> String {
        match v {
            Value::Str(s) => brief!("\"{s}\""),
            Value::Int(_) | Value::Num(_) | Value::Sym(_) => self.show_key(v),
            Value::Bool(b) => b.to_string(),
            Value::Null => "null".into(),
            Value::Big(b) => b.to_string(10),
            Value::Obj(o) => match &self.heap[*o].kind {
                Kind::Func { code, .. } if !code.src.hidden => brief!("{}", code.text()),
                Kind::Array(_) => {
                    let s: Vec<String> = self.heap[*o].elems.iter().take(20).map(|v| if v.is_nil() || v.obj().is_some() { String::new() } else { self.show(v).trim_matches('"').into() }).collect();
                    s.join(",")
                }
                _ if self.heap[*o].is(CALL) => "function".into(),
                _ => self.show_obj(v),
            },
            _ => "undefined".into(),
        }
    }
    /// `#<Classe>` per un oggetto, altrimenti il valore.
    pub fn show_obj(&self, v: &Value) -> String {
        let Value::Obj(o) = v else { return self.show(v) };
        if let Kind::Array(_) = self.heap[*o].kind {
            return "[object Array]".into();
        }
        if self.heap[*o].is(CALL) {
            return self.show(v);
        }
        brief!("#<{}>", self.class_name(*o))
    }
    /// Nome del costruttore di un oggetto, senza eseguire codice.
    pub fn class_name(&self, o: O) -> String {
        let find = |mut o: O, k: &str| loop {
            if let Some((_, p)) = self.heap[o].props.iter().find(|(x, _)| x.as_str() == k && !x.is(SYM)) {
                return Some(p.v.clone());
            }
            o = self.heap[o].proto?;
        };
        let Some(Value::Obj(c)) = find(o, "constructor") else { return "Object".into() };
        match &self.heap[c].kind {
            Kind::Func { code, .. } => code.name.as_ref().map(|n| n.as_str().into()),
            Kind::Native(d) => Some(d.0.into()),
            _ => None,
        }
        .filter(|n: &String| !n.is_empty())
        .unwrap_or("Object".into())
    }
}

/// Ordine fra testi, per unità UTF-16.
pub fn str_cmp(x: &Str, y: &Str) -> Ordering {
    if x.ascii() && y.ascii() { x.as_str().cmp(y.as_str()) } else { x.wide().cmp(y.wide()) }
}

/// Riga e colonna (da 1) di una posizione nel testo.
pub fn line_col(s: &str, at: u32) -> (usize, usize) {
    let b = &s.as_bytes()[..(at as usize).min(s.len())];
    let start = b.iter().rposition(|c| *c == b'\n').map_or(0, |i| i + 1);
    (b.iter().filter(|c| **c == b'\n').count() + 1, b.len() - start + 1)
}

/// Le funzioni che non si costruiscono.
pub fn is_method(c: &Code) -> bool {
    c.fl & METHOD as u32 != 0
}
