//! La macchina a registri. Una chiamata fra funzioni JavaScript non usa la pila di Rust: i quadri stanno in
//! `Interp::frames`, così la ricorsione ha un limite sicuro e generatori e `async` si sospendono staccando il
//! loro quadro.
use super::compile::{self, Around, KON};
use super::parse::{Later, ARROW, ASYNC, CLASS, DERIVED, GEN, MAPPED, METHOD, MODULE, M_FN, M_GET, PLAIN, STRICT};
use super::regex::Regex;
use super::value::*;
use super::{strict_eq, Interp, Key, Native, Res};
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::{Cell, OnceCell, RefCell};
use core::mem::{swap, take};
use core::sync::atomic::Ordering::Relaxed;

/// Bit di `Code::fl` oltre a quelli del parser: servono tutti gli argomenti, non solo i parametri.
pub const REG_ARGS: u32 = 1 << 16;
/// Parametri con un valore di riserva, un modello o `...resto`: `arguments.callee` è vietato.
pub const ODD_ARGS: u32 = 1 << 17;

/// Un'istruzione: `d` è il registro del risultato, `k` un posto nelle tabelle di `Code`. Dopo un confronto `J…`
/// c'è sempre un `Jmp`, preso solo se il confronto dà `t`.
#[derive(Clone, Copy, Debug)]
pub enum Op {
    Int { d: u16, i: i32 },
    K { d: u16, k: u32 },
    Undef { d: u16 },
    Null { d: u16 },
    Bool { d: u16, v: bool },
    Hole { d: u16 },
    Mov { d: u16, a: u16 },
    Jmp { to: u32 },
    /// Comincia una riga di un programma che si prova (`sosta`).
    Step { k: u32 },
    JT { a: u16, to: u32 },
    JF { a: u16, to: u32 },
    JNil { a: u16, to: u32 },
    JNotNil { a: u16, to: u32 },
    /// Salta se c'è un valore (non `undefined`).
    JDef { a: u16, to: u32 },
    JLt { t: bool, a: u16, b: u16 },
    JLe { t: bool, a: u16, b: u16 },
    JGt { t: bool, a: u16, b: u16 },
    JGe { t: bool, a: u16, b: u16 },
    JSeq { t: bool, a: u16, b: u16 },
    /// Un giro di ciclo: conta i passi.
    Tick,
    // variabili
    PushEnv { n: u16, u: u16 },
    PopEnv { n: u16 },
    CopyEnv,
    SaveEnv { d: u16 },
    GetEnv { d: u16, up: u16, i: u16 },
    SetEnv { a: u16, up: u16, i: u16 },
    GetImp { d: u16, i: u16 },
    Tdz { a: u16, k: u32 },
    GetG { d: u16, k: u32 },
    /// Come `GetG`, ma un nome che non c'è dà `undefined`.
    GetGQ { d: u16, k: u32 },
    SetG { a: u16, k: u32 },
    InitG { a: u16, k: u32 },
    /// Crea le variabili globali di `Code::globals`.
    Globals,
    DeclFn { a: u16, k: u32 },
    DelG { d: u16, k: u32 },
    /// L'oggetto di un `with` ha questo nome? E come si legge e si scrive.
    HasW { d: u16, o: u16, k: u16 },
    GetW { d: u16, o: u16, k: u16 },
    SetW { o: u16, k: u16, v: u16 },
    ConstErr { k: u32 },
    BadTarget,
    BadDelete,
    // inizio e fine di una funzione
    Fn { d: u16, k: u32 },
    This { d: u16 },
    Callee { d: u16 },
    Home { d: u16 },
    NewTarget { d: u16 },
    Args { d: u16 },
    Rest { d: u16, n: u16 },
    Start,
    Ret { a: u16 },
    /// `return` di un costruttore derivato (`t` = `this`).
    RetD { a: u16, t: u16 },
    Await { d: u16, a: u16 },
    Yield { d: u16, a: u16 },
    /// Per `yield*`: alla ripresa in `d` c'è il tipo della richiesta e in `d + 1` il valore.
    YieldR { d: u16, a: u16 },
    Ask { d: u16, b: u16, q: u16 },
    // iteratori: tre registri da `b` (vedi `Steps`); se c'è un valore si salta l'istruzione dopo
    Iter { b: u16, a: u16 },
    IterA { b: u16, a: u16 },
    ForIn { b: u16, a: u16 },
    Plain { b: u16 },
    NextJ { d: u16, b: u16 },
    NextA { d: u16, b: u16 },
    /// Risposta di un `next`: `m` = 0 il valore serve se continua, 1 se è finito, 2 sempre.
    ResJ { m: u8, d: u16, a: u16 },
    NextD { d: u16, b: u16 },
    RestI { d: u16, b: u16 },
    IterClose { b: u16 },
    IterRet { d: u16, b: u16 },
    IterAbort { b: u16, r: u16 },
    EndFin { a: u16 },
    NeedObj { a: u16 },
    NeedVal { a: u16 },
    Throw { a: u16 },
    // conversioni
    ToObj { d: u16, a: u16 },
    ToKey { d: u16, a: u16 },
    /// Chiave di `o[i]` letta e poi scritta: si converte una volta sola, se `o` può avere proprietà.
    KeyOf { i: u16, o: u16 },
    ToStr { d: u16, a: u16 },
    Num { d: u16, a: u16 },
    Inc { d: u16, a: u16, i: i16 },
    // proprietà
    GetF { d: u16, o: u16, k: u16 },
    SetF { o: u16, k: u16, v: u16 },
    GetE { d: u16, o: u16, i: u16 },
    SetE { o: u16, i: u16, v: u16 },
    GetP { d: u16, o: u16, k: u16 },
    SetP { o: u16, k: u16, v: u16 },
    HasP { d: u16, o: u16, k: u16 },
    /// `super.x`: [dove si cerca, chiave, this] da `b`
    GetS { d: u16, b: u16 },
    SetS { b: u16, v: u16 },
    Len { d: u16, o: u16 },
    DelE { d: u16, o: u16, i: u16 },
    DefK { o: u16, k: u16, v: u16 },
    DefE { o: u16, k: u16, v: u16 },
    DefP { o: u16, k: u16, v: u16 },
    /// Metodo, lettura o scrittura; bit 0 di `fl` = visibile nei cicli.
    DefM { fl: u8, o: u16, k: u16, f: u16 },
    DefPM { fl: u8, o: u16, k: u16, f: u16 },
    Name { f: u16, k: u16 },
    SetHome { f: u16, o: u16 },
    // calcoli
    Add { d: u16, a: u16, b: u16 },
    Sub { d: u16, a: u16, b: u16 },
    Mul { d: u16, a: u16, b: u16 },
    Div { d: u16, a: u16, b: u16 },
    Mod { d: u16, a: u16, b: u16 },
    Pow { d: u16, a: u16, b: u16 },
    And { d: u16, a: u16, b: u16 },
    Or { d: u16, a: u16, b: u16 },
    Xor { d: u16, a: u16, b: u16 },
    Shl { d: u16, a: u16, b: u16 },
    Shr { d: u16, a: u16, b: u16 },
    Ushr { d: u16, a: u16, b: u16 },
    Lt { d: u16, a: u16, b: u16 },
    Le { d: u16, a: u16, b: u16 },
    Gt { d: u16, a: u16, b: u16 },
    Ge { d: u16, a: u16, b: u16 },
    Eq { d: u16, a: u16, b: u16 },
    Ne { d: u16, a: u16, b: u16 },
    Seq { d: u16, a: u16, b: u16 },
    Sne { d: u16, a: u16, b: u16 },
    InstOf { d: u16, a: u16, b: u16 },
    In { d: u16, a: u16, b: u16 },
    Typeof { d: u16, a: u16 },
    Not { d: u16, a: u16 },
    Neg { d: u16, a: u16 },
    Plus { d: u16, a: u16 },
    BitNot { d: u16, a: u16 },
    // oggetti e chiamate
    NewObj { d: u16 },
    NewArr { d: u16, b: u16, n: u16 },
    Push { a: u16, b: u16, n: u16 },
    PushHole { a: u16 },
    Spread { a: u16, v: u16 },
    CopyO { o: u16, a: u16 },
    Proto { o: u16, a: u16 },
    /// Resto di un oggetto: le proprietà di `a` senza le chiavi elencate in `x`.
    RestO { d: u16, a: u16, x: u16 },
    Regex { d: u16, k: u32 },
    Meta { d: u16 },
    /// `import(x, opzioni)` da `b`
    Import { d: u16, b: u16 },
    Cat { d: u16, b: u16, n: u16 },
    TplObj { d: u16, k: u32 },
    /// funzione in `b`, `this` in `b + 1`, poi gli argomenti
    Call { d: u16, b: u16, n: u16 },
    CallA { d: u16, b: u16 },
    /// Forse `eval`: l'istruzione dopo dice con quali ambiti. `n` = MAX: argomenti in un array.
    CallEval { d: u16, b: u16, n: u16 },
    New { d: u16, b: u16, n: u16 },
    NewA { d: u16, b: u16 },
    // classi
    NewPriv { d: u16, k: u32 },
    /// Costruttore in `b` (dove c'era il genitore, se `h`), prototipo in `b + 1`.
    Class { h: bool, b: u16, k: u16 },
    Fields { c: u16, f: u16 },
    /// Crea i campi di `t` con la funzione di `f` (`u16::MAX`: della funzione corrente, sul suo `this`).
    InitF { f: u16, t: u16 },
    SuperF { d: u16, a: u16 },
    ThisNew { a: u16 },
    ThisOk { a: u16 },
    /// Le dà solo `fast`, dopo una nativa: l'errore che sta in `thrown`, o quello che la nativa ha lasciato in `tail`.
    Raise,
    Follow { d: u16 },
}

/// Da dove viene il codice: testo, nome per gli errori, e i legami del modulo.
pub struct Source {
    pub text: Rc<str>,
    pub url: Rc<str>,
    pub eval: bool,
    /// Serve il valore dell'ultima espressione.
    pub value: bool,
    /// Codice del motore: non si mostra.
    pub hidden: bool,
    /// Il testo usa `f.arguments`: le funzioni semplici tengono da parte i loro argomenti.
    pub old: Cell<bool>,
    /// Variabili importate: ambiente e posto.
    pub imps: RefCell<Vec<(O, u16)>>,
    pub meta: Cell<Option<O>>,
}

#[derive(Clone, Copy)]
pub struct Handler {
    pub from: u32,
    pub to: u32,
    pub at: u32,
    /// Qui va l'errore (con `fin`, il tipo di uscita nel registro prima).
    pub reg: u16,
    pub env: u16,
    pub fin: bool,
}

/// Un punto da cui il codice che verrà vede le variabili intorno: un `eval` diretto, o una riga dove ci si può fermare.
pub struct Site {
    pub scope: Rc<Around>,
    /// I bit della funzione che lo contiene.
    pub fl: u16,
    /// Per `Op::Step`.
    pub line: u32,
}

/// Una funzione del testo. Il suo codice nasce alla prima chiamata: in una pagina quasi tutte non servono mai.
pub struct Fun {
    pub fl: u16,
    /// `length`
    pub len: u16,
    pub name: Option<Str>,
    pub src: Rc<Source>,
    pub start: u32,
    pub end: u32,
    pub code: OnceCell<Rc<Code>>,
    /// Come farlo: da dove rileggerla e gli ambiti intorno.
    pub later: Cell<Option<Box<(Later, Rc<Around>)>>>,
}
impl Fun {
    pub fn text(&self) -> &str {
        self.src.text.get(self.start as usize..self.end as usize).unwrap_or("")
    }
}

pub struct Code {
    pub ops: Vec<Op>,
    pub k: Vec<Value>,
    pub keys: Vec<Str>,
    pub fns: Vec<Rc<Fun>>,
    pub regex: Vec<Rc<Regex>>,
    pub strs: Vec<(Vec<Option<Str>>, Vec<Str>)>,
    pub evals: Vec<Site>,
    pub tries: Vec<Handler>,
    /// Variabili globali da creare all'inizio e il loro tipo (vedi `Interp::globals`).
    pub globals: Vec<(Str, u8)>,
    /// Con `MAPPED`: posto nell'ambiente di ogni parametro.
    pub mapped: Vec<u16>,
    /// (istruzione, inizio, fine nel testo)
    pub pos: Vec<(u32, u32, u32)>,
    /// In una funzione non strict: istruzioni che lo sono (le classi).
    pub strict: Vec<(u32, u32)>,
    pub nregs: u16,
    pub nparams: u16,
    pub fl: u32,
    pub name: Option<Str>,
    pub src: Rc<Source>,
    pub start: u32,
}

/// Dove va il risultato di un quadro.
#[derive(Clone, Copy, Debug)]
pub enum Ret {
    /// Fuori da `run`.
    Out,
    Reg(u16),
    /// Da nessuna parte (campi, `set`).
    Drop,
    /// `{ value, done }` nel registro, o fuori.
    Iter(u16),
    OutIter,
    /// Passo di `for…of`: il valore nel registro e si salta l'uscita.
    Step(u16),
}

pub struct Frame {
    pub code: Rc<Code>,
    /// I suoi registri cominciano qui, nella pila di `Interp`.
    pub base: u32,
    pub pc: u32,
    pub ret: Ret,
    pub env: Option<O>,
    pub func: Option<O>,
    pub this: Value,
    /// `new.target`
    pub nt: Option<O>,
    /// Tutti gli argomenti, se servono.
    /// Con `REG_ARGS`: quanti argomenti ci sono nella pila, subito prima dei registri.
    pub argc: u32,
    /// Generatore, o segnaposto di una funzione `async` sospesa.
    pub gen: Option<O>,
    /// Promessa di una funzione `async`.
    pub prom: Option<O>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Gs {
    Start,
    Yield,
    Run,
    Done,
}

pub struct Gen {
    /// Il quadro, quando è sospeso, e i suoi registri.
    pub f: Option<Frame>,
    pub regs: Vec<Value>,
    pub st: Gs,
    pub asy: bool,
    /// Registro che aspetta il valore; `raw`: tipo e valore, senza lanciare.
    d: u16,
    raw: bool,
    /// Richieste in coda di un generatore asincrono: tipo, valore, promessa.
    pub q: VecDeque<(u8, Value, O)>,
}

/// Cosa resta da fare dopo una funzione nativa.
#[derive(Default)]
pub enum Tail {
    #[default]
    No,
    Call(Value, Value, Vec<Value>),
    /// Riprende un generatore: tipo (0 avanti, 1 errore, 2 fine) e valore.
    Resume(O, u8, Value),
}

/// Esito dell'avvio di una chiamata.
pub enum Go {
    /// C'è un quadro nuovo da eseguire.
    Frame,
    Val(Value),
    /// `run` è finita.
    Exit(Res),
}

/// Un'iterazione: oggetto, funzione `next`, finita o no. Le vie rapide hanno in `next` un segno: `Hole` = array
/// (in `st` la posizione), `Null` = `for…in` (in `o` un array con l'oggetto e le chiavi).
#[derive(Clone, Default)]
pub struct Steps {
    pub o: Value,
    pub next: Value,
    pub st: Value,
}

/// Registri di tutti i quadri insieme: 8 MB.
const STACK: usize = 1 << 19;

enum Look {
    Val(Value),
    Get(O),
    No,
    Odd,
}

impl Interp {
    /// Cerca una proprietà senza eseguire codice.
    #[inline]
    fn look(&self, mut o: O, k: &Str) -> Look {
        loop {
            let ob = &self.heap[o];
            if let Some(p) = ob.props.get(k) {
                return match &p.v {
                    Value::Acc(Some(g), _) => Look::Get(*g),
                    Value::Acc(None, _) => Look::Val(Value::Undef),
                    Value::Hole => Look::Odd,
                    v => Look::Val(v.clone()),
                };
            }
            if ob.flags & EXOTIC != 0 || (ob.flags & LAZY != 0 && k.is(ACC)) {
                return Look::Odd;
            }
            match ob.proto {
                Some(p) => o = p,
                None => return Look::No,
            }
        }
    }

    /// Esegue finché non finisce il quadro con `Ret::Out`. Intanto la pila sta in `stack`: torna in `self.stack`
    /// quando deve girare altro codice, che la vuole intera (e la pulizia vede i registri).
    #[allow(unused_assignments)]
    pub(super) fn run(&mut self) -> Res {
        let temps = self.temps.len();
        let mut stack = take(&mut self.stack);
        'frame: loop {
            // quello che le operazioni hanno creato è ormai nei registri
            self.temps.truncate(temps);
            if self.host.doc.fuel.get() <= 0 || self.full() {
                swap(&mut self.stack, &mut stack);
                if let Err(e) = self.pause() {
                    if let Some(r) = self.unwind(e, false) {
                        return r;
                    }
                }
                swap(&mut self.stack, &mut stack);
            }
            let op = self.fast(&mut stack);
            let top = self.frames.len() - 1;
            let f = &self.frames[top];
            let (code, base) = (f.code.clone(), f.base as usize);
            let (ops, keys, konst) = (&code.ops[..], &code.keys[..], &code.k[..]);
            let (mut pc, env) = (f.pc as usize, f.env);
            let end = base + code.nregs as usize;
            let mut regs = &mut stack[base..end];

            macro_rules! r {
                ($i:expr) => {
                    regs[$i as usize]
                };
            }
            macro_rules! rk {
                ($b:expr) => {
                    if $b & KON != 0 { &konst[($b & !KON) as usize] } else { &regs[$b as usize] }
                };
            }
            macro_rules! strict {
                () => {
                    code.fl & STRICT as u32 != 0 || code.strict.iter().any(|x| x.0 < pc as u32 && pc as u32 <= x.1)
                };
            }
            macro_rules! mark {
                () => {{
                    self.frames[top].pc = pc as u32;
                }};
            }
            macro_rules! save {
                () => {{
                    mark!();
                    swap(&mut self.stack, &mut stack);
                }};
            }
            macro_rules! load {
                () => {{
                    swap(&mut self.stack, &mut stack);
                    regs = &mut stack[base..end];
                }};
            }
            // dopo `save!`: si va avanti dal quadro in cima
            macro_rules! again {
                () => {{
                    swap(&mut self.stack, &mut stack);
                    continue 'frame;
                }};
            }
            let thrown = 'ex: {
                macro_rules! slow {
                    ($e:expr) => {{
                        save!();
                        let r = $e;
                        load!();
                        match r {
                            Ok(v) => v,
                            Err(e) => break 'ex e,
                        }
                    }};
                }
                macro_rules! fail {
                    ($k:expr, $m:expr) => {{
                        save!();
                        let m = $m;
                        let e = self.err($k, m.as_ref());
                        load!();
                        break 'ex e;
                    }};
                }
                // chiamata avviata: o c'è un quadro nuovo, o il valore va in `d`
                macro_rules! go {
                    ($d:expr, $e:expr) => {{
                        save!();
                        match $e {
                            Ok(Go::Frame) => again!(),
                            Ok(Go::Val(v)) => {
                                load!();
                                if let Some(d) = $d {
                                    r!(d) = v;
                                }
                                if self.full() {
                                    self.temps.truncate(temps);
                                    slow!(self.pause());
                                }
                            }
                            Ok(Go::Exit(r)) => return r,
                            Err(e) => {
                                load!();
                                break 'ex e;
                            }
                        }
                    }};
                }
                // la funzione è finita e dà `$v`
                macro_rules! done {
                    ($v:expr) => {{
                        let v = $v;
                        match self.frames.pop() {
                            Some(Frame { ret: Ret::Reg(d), .. }) => stack[self.frames[top - 1].base as usize + d as usize] = v,
                            Some(Frame { ret: Ret::Drop, .. }) => {}
                            _ => {
                                swap(&mut self.stack, &mut stack);
                                return Ok(v);
                            }
                        }
                        continue 'frame;
                    }};
                }
                macro_rules! arith {
                    ($d:ident, $a:ident, $b:ident, $op:expr) => {{
                        let (x, y) = (r!($a).clone(), rk!($b).clone());
                        r!($d) = slow!(self.arith($op, x, y));
                    }};
                }
                macro_rules! less {
                    ($a:ident, $b:ident, $f:expr) => {{
                        let (x, y) = (r!($a).clone(), rk!($b).clone());
                        slow!($f(self, &x, &y))
                    }};
                }
                macro_rules! jump_if {
                    ($t:expr) => {
                        if $t {
                            if let Op::Jmp { to } = ops[pc] {
                                pc = to as usize;
                            }
                        } else {
                            pc += 1;
                        }
                    };
                }
                // il resto (e i casi comuni di queste) l'ha già fatto `fast`
                'op: {
                    match op {
                        Op::JLt { t, a, b } => jump_if!(less!(a, b, Interp::lt) == t),
                        Op::JSeq { t, a, b } => jump_if!(strict_eq(&r!(a), rk!(b)) == t),
                        Op::JLe { t, a, b } => jump_if!(less!(a, b, Interp::le) == t),
                        Op::JGt { t, a, b } => jump_if!(less!(a, b, Interp::gt) == t),
                        Op::JGe { t, a, b } => jump_if!(less!(a, b, Interp::ge) == t),
                        Op::Tick => slow!(self.pause()),
                        Op::Step { k } => slow!(self.riga(&code.evals[k as usize], env)),

                        Op::SaveEnv { d } => r!(d) = env.map_or(Value::Undef, Value::Obj),
                        Op::GetImp { d, i } => {
                            let at = code.src.imps.borrow().get(i as usize).copied();
                            r!(d) = at.map_or(Value::Hole, |(e, i)| self.heap[e].elems.get(i as usize).cloned().unwrap_or(Value::Hole));
                        }
                        Op::Tdz { k, .. } => fail!("ReferenceError", brief!("Cannot access '{}' before initialization", keys[k as usize])),
                        Op::GetG { d, k } | Op::GetGQ { d, k } => {
                            let key = &keys[k as usize];
                            if let Some(p) = self.lex.get(key) {
                                if let Value::Hole = p.v {
                                    fail!("ReferenceError", brief!("Cannot access '{key}' before initialization"));
                                }
                                r!(d) = p.v.clone();
                            } else {
                                match self.look(self.global, key) {
                                    Look::Val(v) => r!(d) = v,
                                    Look::Get(g) => {
                                        let this = Value::Obj(self.global);
                                        go!(Some(d), self.begin(g.into(), this, Vec::new(), None, Ret::Reg(d)))
                                    }
                                    Look::No if matches!(op, Op::GetGQ { .. }) => r!(d) = Value::Undef,
                                    Look::No => fail!("ReferenceError", brief!("{key} is not defined")),
                                    Look::Odd => {
                                        let (g, k) = (self.global, Key::S(key.clone()));
                                        let v = slow!(self.get_k(g, &k, &Value::Obj(g)));
                                        if v.is_undef() && matches!(op, Op::GetG { .. }) && !slow!(self.has_k(g, &k)) {
                                            fail!("ReferenceError", brief!("{key} is not defined"));
                                        }
                                        r!(d) = v;
                                    }
                                }
                            }
                        }
                        Op::SetG { a, k } => {
                            let key = &keys[k as usize];
                            if let Some(p) = self.lex.get_mut(key) {
                                if let Value::Hole = p.v {
                                    fail!("ReferenceError", brief!("Cannot access '{key}' before initialization"));
                                }
                                if p.f & W == 0 {
                                    fail!("TypeError", "Assignment to constant variable.");
                                }
                                p.v = r!(a).clone();
                            } else {
                                let (v, g) = (r!(a).clone(), self.global);
                                match self.heap[g].props.get_mut(key) {
                                    Some(p) if p.f & W != 0 && !matches!(p.v, Value::Acc(..)) => p.v = v,
                                    old => {
                                        let there = old.is_some();
                                        let k = Key::S(key.clone());
                                        let strict = strict!();
                                        if strict && !there && !slow!(self.has_k(g, &k)) {
                                            fail!("ReferenceError", brief!("{key} is not defined"));
                                        }
                                        slow!(self.set_v(&Value::Obj(g), &k, v, strict));
                                    }
                                }
                            }
                        }
                        Op::InitG { a, k } => {
                            if let Some(p) = self.lex.get_mut(&keys[k as usize]) {
                                p.v = r!(a).clone();
                            }
                        }
                        Op::Globals => slow!(self.globals(&code.globals, code.src.eval)),
                        Op::DeclFn { a, k } => {
                            let (v, key) = (r!(a).clone(), &keys[k as usize]);
                            let p = &mut self.heap[self.global].props;
                            match p.get_mut(key) {
                                Some(p) if p.f & C == 0 => p.v = v,
                                _ => p.set(key, v, if code.src.eval { WEC } else { W | E }),
                            }
                        }
                        Op::DelG { d, k } => {
                            let (g, k) = (self.global, keys[k as usize].clone());
                            r!(d) = Value::Bool(self.lex.get(&k).is_none() && slow!(self.del_k(g, &Key::S(k))));
                        }
                        Op::HasW { d, o, k } => {
                            let (o, k) = (r!(o).clone(), Key::S(keys[k as usize].clone()));
                            r!(d) = Value::Bool(slow!(self.in_with(&o, &k)));
                        }
                        Op::GetW { d, o, k } => {
                            let (o, k) = (r!(o).clone(), Key::S(keys[k as usize].clone()));
                            r!(d) = slow!(self.get_with(&o, &k, strict!()));
                        }
                        Op::SetW { o, k, v } => {
                            let (o, k, v) = (r!(o).clone(), Key::S(keys[k as usize].clone()), r!(v).clone());
                            slow!(self.set_with(&o, &k, v, strict!()));
                        }
                        Op::ConstErr { k } => {
                            let _ = k;
                            fail!("TypeError", "Assignment to constant variable.")
                        }
                        Op::BadTarget => fail!("ReferenceError", "Invalid left-hand side in assignment"),
                        Op::BadDelete => fail!("ReferenceError", "Unsupported reference to 'super'"),

                        Op::This { d } => {
                            let t = self.frames[top].this.clone();
                            r!(d) = match t {
                                t if strict!() => t,
                                Value::Undef | Value::Null => Value::Obj(self.global),
                                t => slow!(self.to_object(&t)).into(),
                            };
                        }
                        Op::Callee { d } => r!(d) = self.frames[top].func.map_or(Value::Undef, Value::Obj),
                        Op::Home { d } => {
                            let h = self.frames[top].func.and_then(|f| if let Kind::Func { home, .. } = &self.heap[f].kind { *home } else { None });
                            r!(d) = h.map_or(Value::Undef, Value::Obj);
                        }
                        Op::NewTarget { d } => r!(d) = self.frames[top].nt.map_or(Value::Undef, Value::Obj),
                        Op::Args { d } => {
                            save!();
                            let v = self.arguments(top);
                            load!();
                            r!(d) = v;
                        }
                        Op::Rest { d, n } => {
                            save!();
                            let v = self.given(top).iter().skip(n as usize).cloned().collect();
                            load!();
                            r!(d) = self.new_array(v);
                        }
                        Op::Start => {
                            save!();
                            let (ret, g) = self.suspend(0, false, Gs::Start);
                            if let Some(v) = self.deliver(ret, g.into(), false) {
                                return Ok(v);
                            }
                            again!();
                        }
                        Op::Ret { a } => {
                            let v = take(&mut r!(a));
                            if code.fl & (GEN | ASYNC) as u32 != 0 {
                                save!();
                                let Some(fr) = self.frames.pop() else { return Ok(v) };
                                match self.finish(fr, v) {
                                    Some(r) => return r,
                                    None => again!(),
                                }
                            }
                            let f = &mut self.frames[top];
                            done!(if f.nt.is_some() && v.obj().is_none() { take(&mut f.this) } else { v })
                        }
                        Op::RetD { a, t } => {
                            let v = match &r!(a) {
                                Value::Obj(o) => Value::Obj(*o),
                                Value::Undef => match &r!(t) {
                                    // la funzione è già finita: i suoi `catch` non lo vedono
                                    Value::Hole => {
                                        pc = ops.len();
                                        fail!("ReferenceError", "Must call super constructor in derived class before accessing 'this' or returning from derived constructor")
                                    }
                                    v => v.clone(),
                                },
                                _ => {
                                    pc = ops.len();
                                    fail!("TypeError", "Derived constructors may only return object or undefined")
                                }
                            };
                            done!(v)
                        }
                        Op::Await { d, a } => {
                            let v = r!(a).clone();
                            save!();
                            match self.await_in(d, v) {
                                Ok(Some(v)) => return Ok(v),
                                Ok(None) => again!(),
                                Err(e) => {
                                    load!();
                                    break 'ex e;
                                }
                            }
                        }
                        Op::Yield { d, a } | Op::YieldR { d, a } => {
                            let v = r!(a).clone();
                            let raw = matches!(op, Op::YieldR { .. });
                            save!();
                            let (ret, g) = self.suspend(d, raw, Gs::Yield);
                            if code.fl & ASYNC as u32 != 0 {
                                self.gen_settle(g, Ok((v, false)));
                                if let Some(v) = self.deliver(ret, Value::Undef, false) {
                                    return Ok(v);
                                }
                                again!();
                            }
                            let out = match ret {
                                // `yield*` passa la risposta interna com'è
                                Ret::Iter(d) if raw => self.deliver(Ret::Reg(d), v, false),
                                Ret::OutIter if raw => Some(v),
                                Ret::Step(_) if raw => match self.get(&v, "value") {
                                    Ok(v) => self.deliver(ret, v, false),
                                    Err(e) => match self.unwind(e, false) {
                                        None => None,
                                        Some(r) => return r,
                                    },
                                },
                                _ => self.deliver(ret, v, false),
                            };
                            match out {
                                Some(v) => return Ok(v),
                                None => again!(),
                            }
                        }
                        Op::Ask { d, b, q } => {
                            let (s, mode, v) = (Self::steps_at(&regs, b), r!(q).as_num().unwrap_or(0.0) as u8, r!(q + 1).clone());
                            r!(d) = slow!(self.ask(&s, mode, v, code.fl & ASYNC as u32 != 0));
                        }

                        Op::Iter { b, a } => {
                            let v = r!(a).clone();
                            let s = slow!(self.steps(&v));
                            Self::steps_to(&mut regs, b, s);
                        }
                        Op::IterA { b, a } => {
                            let v = r!(a).clone();
                            let s = slow!(self.steps_async(&v));
                            Self::steps_to(&mut regs, b, s);
                        }
                        Op::ForIn { b, a } => {
                            let v = r!(a).clone();
                            let s = slow!(self.for_in(&v));
                            Self::steps_to(&mut regs, b, s);
                        }
                        Op::Plain { b } => {
                            if let Value::Hole = r!(b + 1) {
                                let v = r!(b).clone();
                                let s = slow!(self.steps_plain(&v));
                                Self::steps_to(&mut regs, b, s);
                            }
                        }
                        Op::NextJ { d, b } => {
                            // un generatore va avanti senza passare da `next`
                            if let (Value::Obj(o), Value::Obj(n)) = (&r!(b), &r!(b + 1)) {
                                let o = *o;
                                if let (Kind::Gen(g), true) = (&self.heap[o].kind, Some(*n) == self.gen_next) {
                                    if matches!(g.st, Gs::Start | Gs::Yield) && !g.asy {
                                        save!();
                                        match self.resume(o, 0, Value::Undef, Ret::Step(d)) {
                                            None => again!(),
                                            Some(r) => return r,
                                        }
                                    }
                                }
                            }
                            let mut s = Self::steps_at(&regs, b);
                            let v = slow!(self.step(&mut s));
                            Self::steps_to(&mut regs, b, s);
                            if let Some(v) = v {
                                r!(d) = v;
                                pc += 1;
                            }
                        }
                        Op::NextA { d, b } => {
                            let (o, n) = (r!(b).clone(), r!(b + 1).clone());
                            go!(Some(d), self.begin(n, o, Vec::new(), None, Ret::Reg(d)))
                        }
                        Op::ResJ { m, d, a } => {
                            let v = r!(a).clone();
                            let Value::Obj(_) = v else { fail!("TypeError", brief!("Iterator result {} is not an object", self.show(&v))) };
                            let done = slow!(self.get(&v, "done"));
                            let done = super::truthy(&done);
                            if m == 2 || done == (m == 1) {
                                r!(d) = slow!(self.get(&v, "value"));
                            }
                            if !done {
                                pc += 1;
                            }
                        }
                        Op::NextD { d, b } => {
                            let mut s = Self::steps_at(&regs, b);
                            r!(d) = Value::Undef;
                            if !matches!(s.st, Value::Bool(true)) {
                                // finché `next` non torna, l'iteratore conta come finito
                                if let Value::Bool(_) = s.st {
                                    r!(b + 2) = Value::Bool(true);
                                }
                                let v = slow!(self.step(&mut s));
                                Self::steps_to(&mut regs, b, s);
                                if let Some(v) = v {
                                    r!(d) = v;
                                }
                            }
                        }
                        Op::RestI { d, b } => {
                            let mut s = Self::steps_at(&regs, b);
                            if let Value::Bool(_) = s.st {
                                r!(b + 2) = Value::Bool(true);
                            }
                            let v = slow!(self.collect(&mut s));
                            r!(d) = self.new_array(v);
                            r!(b + 2) = Value::Bool(true);
                        }
                        Op::IterClose { b } => {
                            let s = Self::steps_at(&regs, b);
                            slow!(self.close(&s));
                        }
                        Op::IterRet { d, b } => {
                            let o = r!(b).clone();
                            let f = slow!(self.method(&o, "return"));
                            r!(b + 2) = Value::Bool(f.is_some());
                            if let Some(f) = f {
                                go!(Some(d), self.begin(f, o, Vec::new(), None, Ret::Reg(d)))
                            }
                        }
                        Op::IterAbort { b, r } => {
                            let s = Self::steps_at(&regs, b);
                            let ret = matches!(r!(r), Value::Int(2));
                            let asy = matches!(s.st, Value::Undef);
                            save!();
                            let v = self.abort(&s, asy);
                            load!();
                            match v {
                                Ok(v) => r!(b + 1) = v,
                                Err(e) if ret => break 'ex e,
                                // l'errore di partenza vince
                                Err(_) => r!(b + 1) = self.new_obj().into(),
                            }
                        }
                        Op::EndFin { a } => {
                            if let Value::Int(1) = r!(a) {
                                break 'ex r!(a + 1).clone();
                            }
                        }
                        Op::NeedObj { a } => {
                            if r!(a).obj().is_none() {
                                let t = self.show(&r!(a));
                                fail!("TypeError", brief!("{t} is not an object"));
                            }
                        }
                        Op::NeedVal { a } => {
                            if r!(a).is_nil() {
                                let t = self.show(&r!(a).clone());
                                fail!("TypeError", brief!("Cannot destructure '{t}' as it is {t}."));
                            }
                        }
                        Op::Throw { a } => break 'ex r!(a).clone(),

                        Op::ToObj { d, a } => {
                            let v = r!(a).clone();
                            r!(d) = slow!(self.to_object(&v)).into();
                        }
                        Op::ToKey { d, a } => {
                            let v = r!(a).clone();
                            r!(d) = slow!(self.to_key(&v)).value();
                        }
                        Op::KeyOf { i, o } => {
                            if r!(o).is_nil() {
                                let (o, i) = (r!(o).clone(), r!(i).clone());
                                slow!(self.get_e(&o, &i));
                            }
                            if !matches!(r!(i), Value::Int(_) | Value::Str(_)) {
                                let v = r!(i).clone();
                                r!(i) = slow!(self.to_key(&v)).value();
                            }
                        }
                        Op::ToStr { d, a } => {
                            let v = r!(a).clone();
                            r!(d) = slow!(self.to_str(&v)).into();
                        }
                        Op::Num { d, a } => {
                            let v = r!(a).clone();
                            r!(d) = slow!(self.to_numeric(&v));
                        }
                        Op::Inc { d, a, i } => {
                            let v = r!(a).clone();
                            r!(d) = slow!(self.inc(&v, i as i32));
                        }

                        Op::GetF { d, o, k } => {
                            let key = &keys[k as usize];
                            let start = match &r!(o) {
                                Value::Obj(x) => *x,
                                v => match self.proto_for(v) {
                                    Some(p) => p,
                                    None => {
                                        let t = self.show(v);
                                        fail!("TypeError", brief!("Cannot read properties of {t} (reading '{key}')"))
                                    }
                                },
                            };
                            match self.look(start, key) {
                                Look::Val(v) => r!(d) = v,
                                Look::No => r!(d) = Value::Undef,
                                Look::Get(g) => {
                                    let this = r!(o).clone();
                                    go!(Some(d), self.begin(g.into(), this, Vec::new(), None, Ret::Reg(d)))
                                }
                                Look::Odd => {
                                    let (this, key) = (r!(o).clone(), Key::S(key.clone()));
                                    r!(d) = slow!(self.get_k(start, &key, &this));
                                }
                            }
                        }
                        Op::SetF { o, k, v } => {
                            let (o, k, v) = (r!(o).clone(), Key::S(keys[k as usize].clone()), r!(v).clone());
                            slow!(self.set_v(&o, &k, v, strict!()));
                        }
                        Op::GetE { d, o, i } => {
                            if let (Value::Obj(o), Value::Str(s)) = (&r!(o), &r!(i)) {
                                // il testo cercato diventa la chiave unica: la volta dopo è già pronta
                                let o = *o;
                                let key = if s.is(ATOM) { Some(s.clone()) } else { self.atoms.find(s) };
                                if let Some(key) = key.filter(|k| k.idx() == NO_IDX && !self.heap[o].is(EXOTIC) && k.as_str() != "length") {
                                    if let Look::Val(v) = self.look(o, &key) {
                                        r!(i) = Value::Str(key);
                                        r!(d) = v;
                                        break 'op;
                                    }
                                }
                            }
                            let (o, i) = (r!(o).clone(), r!(i).clone());
                            r!(d) = slow!(self.get_e(&o, &i));
                        }
                        Op::SetE { o, i, v } => {
                            if let (Value::Obj(x), Value::Int(i)) = (&r!(o), &r!(i)) {
                                let (x, i) = (*x, *i as usize);
                                let ob = &self.heap[x];
                                if i == ob.elems.len() && ob.flags & (EXOTIC | ELRO | NOEXT | SPARSE | LENRO) == 0 && !self.odd_idx {
                                    slow!(self.grow(x, 1));
                                    self.heap[x].elems.push(r!(v).clone());
                                    break 'op;
                                }
                            }
                            let (o, i, v) = (r!(o).clone(), r!(i).clone(), r!(v).clone());
                            slow!(self.set_e(&o, &i, v, strict!()));
                        }
                        Op::GetP { d, o, k } => {
                            let (o, k) = (r!(o).clone(), r!(k).clone());
                            match self.private(&o, &k) {
                                Some((_, Value::Acc(Some(g), _), _)) => go!(Some(d), self.begin(g.into(), o, Vec::new(), None, Ret::Reg(d))),
                                Some((n, Value::Acc(..), _)) => fail!("TypeError", brief!("'{n}' was defined without a getter")),
                                Some((_, v, _)) => r!(d) = v,
                                None => fail!("TypeError", brief!("Cannot read private member {} from an object whose class did not declare it", self.show(&k))),
                            }
                        }
                        Op::SetP { o, k, v } => {
                            let (o, k, v) = (r!(o).clone(), r!(k).clone(), r!(v).clone());
                            match self.private(&o, &k) {
                                Some((_, Value::Acc(_, Some(s)), _)) => go!(None::<u16>, self.begin(s.into(), o, alloc::vec![v], None, Ret::Drop)),
                                Some((n, Value::Acc(..), _)) => fail!("TypeError", brief!("'{n}' was defined without a setter")),
                                Some((n, _, f)) if f & W == 0 => fail!("TypeError", brief!("Private method '{n}' is not writable")),
                                Some((n, ..)) => {
                                    if let Some(p) = o.obj().and_then(|o| self.heap[o].props.get_mut(&n)) {
                                        p.v = v;
                                    }
                                }
                                None => fail!("TypeError", brief!("Cannot write private member {} to an object whose class did not declare it", self.show(&k))),
                            }
                        }
                        Op::HasP { d, o, k } => {
                            let (o, k) = (r!(o).clone(), r!(k).clone());
                            if o.obj().is_none() {
                                fail!("TypeError", "Cannot use 'in' operator to search for a private field in a non-object");
                            }
                            r!(d) = Value::Bool(self.private(&o, &k).is_some());
                        }
                        Op::GetS { d, b } => {
                            let (h, k, this) = (r!(b).clone(), r!(b + 1).clone(), r!(b + 2).clone());
                            r!(d) = slow!(self.get_super(&h, &k, &this));
                        }
                        Op::SetS { b, v } => {
                            let (h, k, this, v) = (r!(b).clone(), r!(b + 1).clone(), r!(b + 2).clone(), r!(v).clone());
                            slow!(self.set_super(&h, &k, &this, v, strict!()));
                        }
                        Op::Len { d, o } => {
                            let v = r!(o).clone();
                            r!(d) = slow!(self.get(&v, "length"));
                        }
                        Op::DelE { d, o, i } => {
                            let (o, i) = (r!(o).clone(), r!(i).clone());
                            r!(d) = Value::Bool(slow!(self.delete(&o, &i, strict!())));
                        }
                        Op::DefE { o, k, v } => {
                            let (o, k, v) = (r!(o).clone(), r!(k).clone(), r!(v).clone());
                            slow!(self.define_field(&o, &k, v));
                        }
                        Op::DefP { o, k, v } => {
                            let (o, k, v) = (r!(o).clone(), r!(k).clone(), r!(v).clone());
                            slow!(self.add_private(&o, &k, v, W));
                        }
                        Op::DefM { fl, o, k, f } => {
                            let (o, k, f) = (r!(o).clone(), r!(k).clone(), r!(f).clone());
                            slow!(self.define_method(fl, &o, &k, &f));
                        }
                        Op::DefPM { fl, o, k, f } => {
                            let (o, k, f) = (r!(o).clone(), r!(k).clone(), f);
                            let f = r!(f).clone();
                            let v = match fl {
                                M_FN => f,
                                M_GET => Value::Acc(f.obj(), None),
                                _ => Value::Acc(None, f.obj()),
                            };
                            slow!(self.add_private(&o, &k, v, 0));
                        }
                        Op::Name { f, k } => {
                            let (f, k) = (r!(f).clone(), r!(k).clone());
                            if let Some(f) = f.obj() {
                                self.name_fn(f, &k, "");
                            }
                        }
                        Op::SetHome { f, o } => {
                            let h = r!(o).obj();
                            if let Some(f) = r!(f).obj() {
                                if let Kind::Func { home, .. } = &mut self.heap[f].kind {
                                    *home = h;
                                }
                            }
                        }

                        Op::Add { d, a, b } => {
                            let (x, y) = (r!(a).clone(), rk!(b).clone());
                            r!(d) = slow!(self.add(x, y));
                        }
                        Op::Sub { d, a, b } => arith!(d, a, b, Bin::Sub),
                        Op::Mul { d, a, b } => arith!(d, a, b, Bin::Mul),
                        Op::Div { d, a, b } => arith!(d, a, b, Bin::Div),
                        Op::Mod { d, a, b } => arith!(d, a, b, Bin::Mod),
                        Op::Pow { d, a, b } => arith!(d, a, b, Bin::Pow),
                        Op::And { d, a, b } => arith!(d, a, b, Bin::And),
                        Op::Or { d, a, b } => arith!(d, a, b, Bin::Or),
                        Op::Xor { d, a, b } => arith!(d, a, b, Bin::Xor),
                        Op::Shl { d, a, b } => arith!(d, a, b, Bin::Shl),
                        Op::Shr { d, a, b } => arith!(d, a, b, Bin::Shr),
                        Op::Ushr { d, a, b } => arith!(d, a, b, Bin::Ushr),
                        Op::Lt { d, a, b } => r!(d) = Value::Bool(less!(a, b, Interp::lt)),
                        Op::Le { d, a, b } => r!(d) = Value::Bool(less!(a, b, Interp::le)),
                        Op::Gt { d, a, b } => r!(d) = Value::Bool(less!(a, b, Interp::gt)),
                        Op::Ge { d, a, b } => r!(d) = Value::Bool(less!(a, b, Interp::ge)),
                        Op::Seq { d, a, b } | Op::Sne { d, a, b } => r!(d) = Value::Bool(strict_eq(&r!(a), rk!(b)) == matches!(op, Op::Seq { .. })),
                        Op::Eq { d, a, b } | Op::Ne { d, a, b } => {
                            let (x, y) = (r!(a).clone(), rk!(b).clone());
                            r!(d) = Value::Bool(slow!(self.loose_eq(&x, &y)) == matches!(op, Op::Eq { .. }));
                        }
                        Op::InstOf { d, a, b } => {
                            let (x, y) = (r!(a).clone(), rk!(b).clone());
                            r!(d) = Value::Bool(slow!(self.instance_of(&x, &y)));
                        }
                        Op::In { d, a, b } => {
                            let near = match (&r!(a), rk!(b)) {
                                (Value::Int(i), Value::Obj(o)) => self.heap[*o].elems.get(*i as usize).is_some_and(|v| !matches!(v, Value::Hole)),
                                _ => false,
                            };
                            let (k, o) = (r!(a).clone(), rk!(b).clone());
                            r!(d) = Value::Bool(near || slow!(self.has_in(&k, &o)));
                        }
                        Op::Neg { d, a } => {
                            let v = r!(a).clone();
                            r!(d) = slow!(self.negate(&v));
                        }
                        Op::Plus { d, a } => {
                            let v = r!(a).clone();
                            r!(d) = Value::num(slow!(self.to_num(&v)));
                        }
                        Op::BitNot { d, a } => {
                            let v = r!(a).clone();
                            r!(d) = slow!(self.bit_not(&v));
                        }

                        Op::Push { a, b, n } => {
                            if let Value::Obj(o) = r!(a) {
                                slow!(self.grow(o, n as usize));
                                self.heap[o].elems.extend(regs[b as usize..(b + n) as usize].iter_mut().map(take));
                            }
                        }
                        Op::PushHole { a } => {
                            if let Value::Obj(o) = r!(a) {
                                self.heap[o].elems.push(Value::Hole);
                                let n = self.heap[o].elems.len() as u32;
                                self.heap[o].kind = Kind::Array(n);
                            }
                        }
                        Op::Spread { a, v } => {
                            let (a, v) = (r!(a).clone(), r!(v).clone());
                            slow!(self.spread(&a, &v));
                        }
                        Op::CopyO { o, a } => {
                            let (o, a) = (r!(o).clone(), r!(a).clone());
                            slow!(self.copy_props(&o, &a, &[]));
                        }
                        Op::Proto { o, a } => {
                            let p = match &r!(a) {
                                Value::Obj(p) => Some(*p),
                                Value::Null => None,
                                _ => break 'op,
                            };
                            if let Value::Obj(o) = r!(o) {
                                p.into_iter().for_each(|p| self.watch(p));
                                self.heap[o].proto = p;
                            }
                        }
                        Op::RestO { d, a, x } => {
                            let (a, x) = (r!(a).clone(), r!(x).clone());
                            r!(d) = slow!(self.object_rest(&a, &x));
                        }
                        Op::Regex { d, k } => r!(d) = Value::Obj(self.new_regex(code.regex[k as usize].clone(), None)),
                        Op::Meta { d } => {
                            save!();
                            let v = self.import_meta(&code.src);
                            load!();
                            r!(d) = v;
                        }
                        Op::Import { d, b } => {
                            let (v, opts) = (r!(b).clone(), r!(b + 1).clone());
                            save!();
                            let v = self.dynamic_import(&v, &opts, &code.src);
                            load!();
                            r!(d) = v;
                        }
                        Op::Cat { d, b, n } => {
                            let mut s: Option<Str> = None;
                            for i in b..b + n {
                                let Value::Str(x) = &r!(i) else { continue };
                                s = Some(match s {
                                    None => x.clone(),
                                    Some(s) if s.units() + x.units() < BIG => s.cat(x),
                                    Some(s) => {
                                        let x = x.clone();
                                        slow!(self.cat(&s, &x))
                                    }
                                });
                            }
                            r!(d) = s.map_or_else(|| Value::from(""), Value::Str);
                        }
                        Op::TplObj { d, k } => r!(d) = self.template(&code, k as usize),
                        Op::Call { d, b, n } => {
                            let at = b as usize;
                            if regs[at].obj().is_none() {
                                let v = regs[at].clone();
                                save!();
                                let e = self.not_a_function(top, &v, "function");
                                load!();
                                break 'ex e;
                            }
                            let mut v = self.pool.pop().unwrap_or_default();
                            v.extend(regs[at + 2..at + 2 + n as usize].iter_mut().map(take));
                            let (f, this) = (regs[at].clone(), take(&mut regs[at + 1]));
                            go!(Some(d), self.begin(f, this, v, None, Ret::Reg(d)))
                        }
                        Op::Raise => break 'ex take(&mut self.thrown),
                        Op::Follow { d } => {
                            let t = take(&mut self.tail);
                            go!(Some(d), self.follow(t, Ret::Reg(d)))
                        }
                        Op::CallA { d, b } => {
                            let (f, this) = (r!(b).clone(), r!(b + 1).clone());
                            let v = r!(b + 2).obj().map_or(Vec::new(), |o| take(&mut self.heap[o].elems));
                            if f.obj().is_none() {
                                save!();
                                let e = self.not_a_function(top, &f, "function");
                                load!();
                                break 'ex e;
                            }
                            go!(Some(d), self.begin(f, this, v, None, Ret::Reg(d)))
                        }
                        Op::CallEval { d, b, n } => {
                            let k = if let Op::Jmp { to } = ops[pc] { to } else { 0 };
                            pc += 1;
                            let v: Vec<Value> = match n {
                                u16::MAX => r!(b + 2).obj().map_or(Vec::new(), |o| take(&mut self.heap[o].elems)),
                                n => regs[b as usize + 2..(b + 2 + n) as usize].to_vec(),
                            };
                            let (f, this) = (r!(b).clone(), r!(b + 1).clone());
                            if f.obj() == Some(self.p.eval) {
                                let x = v.first().cloned().unwrap_or_default();
                                go!(Some(d), self.direct_eval(&x, &code, k as usize, env, Ret::Reg(d)))
                            } else if f.obj().is_none() {
                                save!();
                                let e = self.not_a_function(top, &f, "function");
                                load!();
                                break 'ex e;
                            } else {
                                go!(Some(d), self.begin(f, this, v, None, Ret::Reg(d)))
                            }
                        }
                        Op::New { d, b, n } => {
                            let (f, nt) = (r!(b).clone(), r!(b + 1).obj());
                            if !self.is_ctor(&f) {
                                save!();
                                let e = self.not_a_function(top, &f, "constructor");
                                load!();
                                break 'ex e;
                            }
                            let mut v = self.pool.pop().unwrap_or_default();
                            v.extend(regs[b as usize + 2..(b + 2 + n) as usize].iter_mut().map(take));
                            go!(Some(d), self.begin(f, Value::Undef, v, nt, Ret::Reg(d)))
                        }
                        Op::NewA { d, b } => {
                            let (f, nt) = (r!(b).clone(), r!(b + 1).obj());
                            let v = r!(b + 2).obj().map_or(Vec::new(), |o| take(&mut self.heap[o].elems));
                            if !self.is_ctor(&f) {
                                save!();
                                let e = self.not_a_function(top, &f, "constructor");
                                load!();
                                break 'ex e;
                            }
                            go!(Some(d), self.begin(f, Value::Undef, v, nt, Ret::Reg(d)))
                        }

                        Op::NewPriv { d, k } => r!(d) = Value::Sym(Str::symbol(Some(keys[k as usize].as_str()), PRIV | ATOM)),
                        Op::Class { h, b, k } => {
                            let p = if h { Some(r!(b).clone()) } else { None };
                            let (c, p) = slow!(self.new_class(p, code.fns[k as usize].clone(), env));
                            r!(b) = Value::Obj(c);
                            r!(b + 1) = Value::Obj(p);
                        }
                        Op::Fields { c, f } => {
                            let (c, f) = (r!(c).obj(), r!(f).obj());
                            if let (Some(c), Some(f)) = (c, f) {
                                let mut h = None;
                                if let Kind::Func { home, fields, .. } = &mut self.heap[c].kind {
                                    *fields = Some(f);
                                    h = *home;
                                }
                                if let Kind::Func { home, .. } = &mut self.heap[f].kind {
                                    *home = h;
                                }
                            }
                        }
                        Op::InitF { f, t } => {
                            let (f, t) = if f == u16::MAX { (self.frames[top].func, self.frames[top].this.clone()) } else { (r!(f).obj(), r!(t).clone()) };
                            if let Some(f) = f {
                                if let Kind::Func { fields: Some(x), .. } = &self.heap[f].kind {
                                    let x = Value::Obj(*x);
                                    go!(None::<u16>, self.begin(x, t, Vec::new(), None, Ret::Drop))
                                }
                            }
                        }
                        Op::SuperF { d, a } => {
                            let f = r!(a).obj();
                            r!(d) = f.and_then(|f| self.heap[f].proto).map_or(Value::Null, Value::Obj);
                        }
                        Op::ThisNew { a } => {
                            if !matches!(r!(a), Value::Hole) {
                                fail!("ReferenceError", "Super constructor may only be called once");
                            }
                        }
                        Op::ThisOk { a } => {
                            if let Value::Hole = r!(a) {
                                fail!("ReferenceError", "Must call super constructor in derived class before accessing 'this' or returning from derived constructor");
                            }
                        }
                        _ => {}
                    }
                }
                mark!();
                continue 'frame;
            };
            save!();
            if let Some(r) = self.unwind(thrown, false) {
                return r;
            }
            swap(&mut self.stack, &mut stack);
        }
    }

    fn steps_at(r: &[Value], b: u16) -> Steps {
        let b = b as usize;
        Steps { o: r[b].clone(), next: r[b + 1].clone(), st: r[b + 2].clone() }
    }
    fn steps_to(r: &mut [Value], b: u16, s: Steps) {
        let b = b as usize;
        (r[b], r[b + 1], r[b + 2]) = (s.o, s.next, s.st);
    }

    /// Un errore (o, con `ret`, il `return` chiesto a un generatore) risale i quadri fino a chi lo ferma.
    /// `None`: si continua dal quadro in cima; `Some`: `run` è finita.
    pub(super) fn unwind(&mut self, v: Value, mut ret: bool) -> Option<Res> {
        while let Some(f) = self.frames.last_mut() {
            let pc = f.pc.wrapping_sub(1);
            let h = if self.halt.is_some() { None } else { f.code.tries.iter().find(|h| h.from <= pc && pc < h.to && (h.fin || !ret)).copied() };
            if let Some(h) = h {
                f.pc = h.at;
                let regs = &mut self.stack[f.base as usize..];
                f.env = regs[h.env as usize].obj();
                regs[h.reg as usize] = v;
                if h.fin {
                    regs[h.reg as usize - 1] = Value::Int(1 + ret as i32);
                }
                return None;
            }
            let Some(fr) = self.frames.pop() else { break };
            let fl = fr.code.fl as u16;
            if let (Some(p), true) = (fr.prom, fl & ASYNC != 0) {
                self.settle(p, false, v);
                return self.deliver(fr.ret, p.into(), false).map(Ok);
            }
            if let (Some(g), true) = (fr.gen, fl & GEN != 0) {
                self.gen_state(g, Gs::Done);
                if fl & ASYNC != 0 {
                    self.gen_settle(g, if ret { Ok((v, true)) } else { Err(v) });
                    return self.deliver(fr.ret, Value::Undef, false).map(Ok);
                }
                if ret {
                    return self.deliver(fr.ret, v, true).map(Ok);
                }
            }
            if let Ret::Out | Ret::OutIter = fr.ret {
                return Some(Err(v));
            }
            ret = false;
        }
        Some(Err(v))
    }

    /// Consegna il valore di un quadro già tolto. `Some`: esce da `run`.
    fn deliver(&mut self, ret: Ret, v: Value, done: bool) -> Option<Value> {
        let v = if let Ret::Iter(_) | Ret::OutIter = ret { self.iter_result(v, done) } else { v };
        match ret {
            Ret::Out | Ret::OutIter => return Some(v),
            Ret::Reg(d) | Ret::Iter(d) => {
                if let Some(f) = self.frames.last() {
                    self.stack[f.base as usize + d as usize] = v;
                }
            }
            Ret::Step(d) if !done => {
                if let Some(f) = self.frames.last_mut() {
                    self.stack[f.base as usize + d as usize] = v;
                    f.pc += 1;
                }
            }
            _ => {}
        }
        None
    }

    /// Un generatore o una funzione `async` è arrivata in fondo.
    fn finish(&mut self, fr: Frame, v: Value) -> Option<Res> {
        let fl = fr.code.fl as u16;
        if fl & GEN == 0 {
            let Some(p) = fr.prom else { return Some(Ok(v)) };
            self.resolve_with(p, v);
            return self.deliver(fr.ret, p.into(), false).map(Ok);
        }
        let Some(g) = fr.gen else { return Some(Ok(v)) };
        self.gen_state(g, Gs::Done);
        if fl & ASYNC != 0 {
            self.gen_settle(g, Ok((v, true)));
            return self.deliver(fr.ret, Value::Undef, false).map(Ok);
        }
        self.deliver(fr.ret, v, true).map(Ok)
    }

    fn gen_state(&mut self, g: O, st: Gs) {
        if let Kind::Gen(x) = &mut self.heap[g].kind {
            x.st = st;
        }
    }

    /// Stacca il quadro in cima e lo mette da parte. Torna dove andava il suo risultato.
    fn suspend(&mut self, d: u16, raw: bool, st: Gs) -> (Ret, O) {
        let Some(mut fr) = self.frames.pop() else { return (Ret::Drop, self.global) };
        let ret = core::mem::replace(&mut fr.ret, Ret::Out);
        let fl = fr.code.fl as u16;
        let g = match fr.gen {
            Some(g) => g,
            None => {
                let mut proto = None;
                if fl & GEN != 0 {
                    // il prototipo di un generatore è la proprietà `prototype` della sua funzione
                    let k = self.atoms.get("prototype");
                    proto = fr.func.and_then(|f| {
                        self.touch(f);
                        self.heap[f].props.get(&k).and_then(|p| p.v.obj())
                    });
                    proto.into_iter().for_each(|p| self.watch(p));
                    proto = proto.or(Some(if fl & ASYNC != 0 { self.p.async_generator } else { self.p.generator }));
                }
                self.alloc(Obj::new(proto, Kind::Gen(Gen { f: None, regs: Vec::new(), st, asy: fl & ASYNC != 0, d: 0, raw: false, q: VecDeque::new() }.into()), 0))
            }
        };
        // `arguments` e i parametri `...x` sono già stati letti
        (fr.gen, fr.argc) = (Some(g), 0);
        if let Kind::Gen(x) = &mut self.heap[g].kind {
            let from = fr.base as usize;
            x.regs.clear();
            x.regs.extend(self.stack[from..from + fr.code.nregs as usize].iter_mut().map(take));
            (x.f, x.st, x.d, x.raw) = (Some(fr), st, d, raw);
        }
        (ret, g)
    }

    /// Rimette in cima il quadro di `g`. Come `unwind`: `None` = si continua da lì.
    pub(super) fn resume(&mut self, g: O, mode: u8, v: Value, ret: Ret) -> Option<Res> {
        let Kind::Gen(x) = &mut self.heap[g].kind else { return Some(Ok(Value::Undef)) };
        let (d, raw, start) = (x.d as usize, x.raw, x.st == Gs::Start);
        let Some(mut fr) = x.f.take() else { return Some(Ok(Value::Undef)) };
        x.st = Gs::Run;
        let mut regs = take(&mut x.regs);
        let full = self.window(0, fr.code.nregs);
        let base = self.end();
        (fr.ret, fr.base) = (ret, base as u32);
        self.stack[base..].iter_mut().zip(&mut regs).for_each(|(r, v)| *r = take(v));
        // lo spazio dei registri serve ancora alla prossima sospensione
        if let Kind::Gen(x) = &mut self.heap[g].kind {
            x.regs = regs;
        }
        self.frames.push(fr);
        if let Err(e) = full {
            return self.unwind(e, false);
        }
        if raw {
            self.stack[base + d] = Value::Int(mode as i32);
            self.stack[base + d + 1] = v;
            return None;
        }
        if mode == 0 && !start {
            self.stack[base + d] = v.clone();
        }
        if mode == 0 { None } else { self.unwind(v, mode == 2) }
    }

    /// `await`: il quadro aspetta la promessa.
    fn await_in(&mut self, d: u16, v: Value) -> Result<Option<Value>, Value> {
        let p = self.promise_resolve(&v)?;
        let prom = self.frames.last().and_then(|f| f.prom);
        let (ret, g) = self.suspend(d, false, Gs::Run);
        self.then_resume(p, g, false);
        // chi ha chiamato la funzione `async` riceve la promessa al primo `await`
        let v = match ret {
            Ret::Out if prom.is_none() => Value::Undef,
            _ => prom.map_or(Value::Undef, Value::Obj),
        };
        Ok(self.deliver(ret, v, false))
    }

    /// Conclude la richiesta in testa di un generatore asincrono.
    pub(super) fn gen_settle(&mut self, g: O, r: Result<(Value, bool), Value>) {
        let Kind::Gen(x) = &mut self.heap[g].kind else { return };
        let Some((_, _, p)) = x.q.pop_front() else { return };
        match r {
            Ok((v, done)) => {
                let v = self.iter_result(v, done);
                self.resolve_with(p, v);
            }
            Err(e) => self.settle(p, false, e),
        }
    }

    /// Una richiesta a un generatore asincrono; torna la promessa della risposta.
    pub(super) fn gen_ask(&mut self, g: O, mode: u8, v: Value) -> O {
        let p = self.new_promise();
        if let Kind::Gen(x) = &mut self.heap[g].kind {
            x.q.push_back((mode, v, p));
        }
        self.gen_drain(g);
        p
    }

    /// Serve le richieste in coda finché il generatore non è di nuovo in attesa.
    pub(super) fn gen_drain(&mut self, g: O) {
        loop {
            let Kind::Gen(x) = &mut self.heap[g].kind else { return };
            let Some((mode, v, _)) = x.q.front().cloned() else { return };
            match (x.st, mode) {
                (Gs::Run, _) => return,
                (Gs::Start, 1 | 2) => {
                    x.st = Gs::Done;
                    x.f = None;
                }
                (Gs::Start | Gs::Yield, m) if m != 2 => {
                    if self.resume(g, m, v, Ret::Out).is_none() {
                        let _ = self.run();
                    }
                }
                (Gs::Done, 0) => self.gen_settle(g, Ok((Value::Undef, true))),
                (Gs::Done, 1) => self.gen_settle(g, Err(v)),
                // `return(x)`: prima si aspetta `x`
                (st, _) => {
                    x.st = Gs::Run;
                    match self.promise_resolve(&v) {
                        Ok(p) => return self.then_resume(p, g, true),
                        Err(e) => {
                            self.gen_state(g, st);
                            if st == Gs::Done {
                                self.gen_settle(g, Err(e));
                            } else if self.resume(g, 1, e, Ret::Out).is_none() {
                                let _ = self.run();
                            }
                        }
                    }
                }
            }
        }
    }

    /// Arriva il valore aspettato da `g` (`ret`: era un `return`).
    pub(super) fn wake(&mut self, g: O, ok: bool, v: Value, ret: bool) {
        let live = matches!(&self.heap[g].kind, Kind::Gen(x) if x.f.is_some());
        if !live {
            // il generatore era già finito: resta solo la risposta
            self.gen_state(g, Gs::Done);
            self.gen_settle(g, if ok { Ok((v, true)) } else { Err(v) });
        } else {
            let mode = if !ok { 1 } else if ret { 2 } else { 0 };
            if self.resume(g, mode, v, Ret::Out).is_none() {
                let _ = self.run();
            }
        }
        self.gen_drain(g);
    }

    /// `next`, `throw`, `return` di un generatore.
    pub(super) fn gen_resume(&mut self, this: &Value, mode: u8, v: Value) -> Res {
        let g = match this {
            Value::Obj(g) if matches!(&self.heap[*g].kind, Kind::Gen(x) if !x.asy) => *g,
            v => {
                let t = self.show(v);
                return Err(self.err("TypeError", &brief!("{} method called on incompatible receiver {t}", ["next", "throw", "return"][mode as usize])));
            }
        };
        let Kind::Gen(x) = &mut self.heap[g].kind else { return Ok(Value::Undef) };
        if x.st == Gs::Start && mode != 0 {
            x.st = Gs::Done;
            x.f = None;
        }
        match (x.st, mode) {
            (Gs::Run, _) => Err(self.err("TypeError", "Generator is already running")),
            (Gs::Done, 0) => Ok(self.iter_result(Value::Undef, true)),
            (Gs::Done, 1) => Err(v),
            (Gs::Done, _) => Ok(self.iter_result(v, true)),
            _ => {
                self.tail = Tail::Resume(g, mode, v);
                Ok(Value::Undef)
            }
        }
    }

    // ── Chiamate ──────────────────────────────────────────────────────────────────────────

    /// Avvia una chiamata (con `nt`, una costruzione). Le native finiscono subito.
    pub(super) fn begin(&mut self, mut f: Value, mut this: Value, mut args: Vec<Value>, mut nt: Option<O>, ret: Ret) -> Result<Go, Value> {
        loop {
            let Value::Obj(o) = f else {
                let t = self.show(&f);
                return Err(self.err("TypeError", &brief!("{t} is not a function")));
            };
            let code = match &self.heap[o].kind {
                Kind::Func { code, env, .. } => {
                    let (code, env) = (code.clone(), *env);
                    let code = self.made(&code)?;
                    self.enter(o, code, env, this, args, nt, ret)?;
                    return Ok(Go::Frame);
                }
                Kind::Native(d) => d.2,
                Kind::Clos(c) => c.0,
                Kind::Bound(b) => {
                    let (g, t, first) = (b.0, b.1.clone(), b.2.clone());
                    args.splice(0..0, first);
                    if nt == Some(o) {
                        nt = Some(g);
                    }
                    (f, this) = (g.into(), t);
                    continue;
                }
                Kind::Proxy(_) if self.heap[o].is(CALL) => {
                    return match nt {
                        Some(nt) => self.proxy_construct(o, args, nt).map(Go::Val),
                        None => {
                            let (g, t, a) = self.proxy_apply(o, this, args)?;
                            (f, this, args) = (g, t, a);
                            continue;
                        }
                    }
                }
                _ if o == ALL => crate::host::lists::all_call,
                _ => {
                    let t = self.show(&f);
                    return Err(self.err("TypeError", &brief!("{t} is not a function")));
                }
            };
            // quello che la nativa riceve resta vivo finché non torna
            let temps = self.temps.len();
            self.temps.push(o);
            self.temps.extend(nt);
            self.hold(&this);
            args.iter().for_each(|v| self.hold(v));
            if self.full() {
                self.pause()?;
            }
            let r = self.native(o, code, &this, &args, nt);
            self.temps.truncate(temps);
            self.recycle(args);
            match (r?, take(&mut self.tail)) {
                (v, Tail::No) => return Ok(Go::Val(v)),
                (_, Tail::Call(g, t, a)) => (f, this, args, nt) = (g, t, a, None),
                (_, t) => return self.follow(t, ret),
            }
        }
    }
    /// Quello che una nativa ha lasciato da fare.
    fn follow(&mut self, t: Tail, ret: Ret) -> Result<Go, Value> {
        match t {
            Tail::No => Ok(Go::Val(Value::Undef)),
            Tail::Call(f, this, a) => self.begin(f, this, a, None, ret),
            Tail::Resume(g, m, v) => {
                let ret = match ret {
                    Ret::Reg(d) => Ret::Iter(d),
                    Ret::Out => Ret::OutIter,
                    r => r,
                };
                Ok(self.resume(g, m, v, ret).map_or(Go::Frame, Go::Exit))
            }
        }
    }
    /// Esegue una nativa; quello che riceve lo tiene vivo chi chiama.
    pub(super) fn native(&mut self, o: O, code: Native, this: &Value, args: &[Value], nt: Option<O>) -> Res {
        if self.deep() {
            return self.fail("RangeError", "Maximum call stack size exceeded");
        }
        // di solito una nativa non chiede più di qualche copia di quello che riceve
        if self.over(args.iter().fold(self.weight(this), |n, v| n + self.weight(v))) {
            return self.fail("RangeError", "memoria esaurita");
        }
        let (temps, old) = (self.temps.len(), (self.callee, self.nt));
        (self.callee, self.nt) = (Some(o), nt);
        self.nest += 1;
        let r = code(self, this, args);
        self.nest -= 1;
        (self.callee, self.nt) = old;
        self.temps.truncate(temps);
        // un testo lungo nuovo: se ne arrivano tanti, si guarda presto la memoria
        if let Ok(Value::Str(s)) = &r {
            self.heap.since += s.units() / 32;
        }
        if self.pulse.load(Relaxed) != self.beat {
            self.spend()?;
        }
        r
    }
    fn recycle(&mut self, mut v: Vec<Value>) {
        if self.pool.len() < 64 {
            v.clear();
            self.pool.push(v);
        }
    }

    /// Byte da tenere liberi quando una nativa riceve un valore grande.
    pub(crate) fn weight(&self, v: &Value) -> usize {
        match v {
            Value::Str(s) => s.bytes() * 2,
            Value::Obj(o) => self.heap[*o].elems.len() * 16,
            _ => 0,
        }
    }
    /// Un oggetto in mano a una nativa: la pulizia non lo tocca finché la nativa non torna.
    #[inline]
    pub fn hold(&mut self, v: &Value) {
        if let Value::Obj(o) = v {
            self.temps.push(*o);
        }
    }

    fn enter(&mut self, f: O, code: Rc<Code>, env: Option<O>, this: Value, mut args: Vec<Value>, nt: Option<O>, ret: Ret) -> Result<(), Value> {
        let fl = code.fl as u16;
        let this = match nt {
            None if fl & CLASS != 0 => {
                let n = code.name.clone().map_or(String::new(), |n| n.as_str().into());
                return Err(self.err("TypeError", &brief!("Class constructor {n} cannot be invoked without 'new'")));
            }
            None => this,
            Some(_) if fl & (DERIVED | CLASS) == DERIVED | CLASS => Value::Hole,
            Some(nt) => {
                let p = self.proto_from(nt, |p| p.object)?;
                self.heap.alloc(Obj::new(Some(p), Kind::Plain, 0)).into()
            }
        };
        let prom = if fl & (ASYNC | GEN) == ASYNC { Some(self.new_promise()) } else { None };
        let (from, argc) = (self.end(), if code.fl & REG_ARGS != 0 { args.len() } else { 0 });
        self.window(argc, code.nregs)?;
        self.stack[from..from + argc].clone_from_slice(&args[..argc]);
        let base = from + argc;
        self.stack[base..].iter_mut().zip(&mut args).take(code.nparams as usize).for_each(|(r, v)| *r = take(v));
        self.recycle(args);
        self.frames.push(Frame { code, base: base as u32, pc: 0, ret, env, func: Some(f), this, nt, argc: argc as u32, gen: None, prom });
        Ok(())
    }
    /// Gli argomenti di un quadro con `REG_ARGS`.
    fn given(&self, top: usize) -> &[Value] {
        let f = &self.frames[top];
        &self.stack[(f.base - f.argc) as usize..f.base as usize]
    }

    /// Dove finiscono i registri del quadro in cima.
    pub(super) fn end(&self) -> usize {
        self.frames.last().map_or(0, |f| f.base as usize + f.code.nregs as usize)
    }
    /// C'è posto per un altro quadro, e non è ora di una pausa.
    #[inline]
    pub(super) fn ready(&self, base: usize) -> bool {
        self.frames.len() < self.max_depth && base < STACK && self.host.doc.fuel.get() > 0 && !self.full()
    }
    /// Fa posto a un quadro sopra quello in cima: `argc` argomenti e `n` registri, vuoti. Se i quadri sono troppi il
    /// posto c'è lo stesso, per l'errore.
    pub(super) fn window(&mut self, argc: usize, n: u16) -> Result<(), Value> {
        let base = self.end();
        let to = base + argc + n as usize;
        let full = self.frames.len() >= self.max_depth || base + argc > STACK;
        if full && argc > 0 {
            return self.fail("RangeError", "Maximum call stack size exceeded");
        }
        if self.stack.len() < to {
            self.stack.resize(to + 256, Value::Undef);
        }
        self.stack[base..to].iter_mut().for_each(|r| *r = Value::Undef);
        if full { self.fail("RangeError", "Maximum call stack size exceeded") } else { Ok(()) }
    }

    /// Chiama una funzione da codice nativo.
    pub fn call(&mut self, f: &Value, this: &Value, args: &[Value]) -> Res {
        let mut v = self.pool.pop().unwrap_or_default();
        v.extend_from_slice(args);
        let r = match self.begin(f.clone(), this.clone(), v, None, Ret::Out)? {
            Go::Val(v) => Ok(v),
            Go::Frame => self.nested(),
            Go::Exit(r) => r,
        }?;
        self.hold(&r);
        Ok(r)
    }
    pub fn construct(&mut self, f: &Value, args: &[Value], nt: Option<O>) -> Res {
        if !self.is_ctor(f) {
            let t = self.show(f);
            return Err(self.err("TypeError", &brief!("{t} is not a constructor")));
        }
        let r = match self.begin(f.clone(), Value::Undef, args.to_vec(), nt.or(f.obj()), Ret::Out)? {
            Go::Val(v) => Ok(v),
            Go::Frame => self.nested(),
            Go::Exit(r) => r,
        }?;
        self.hold(&r);
        Ok(r)
    }
    /// `run` dentro una nativa: usa la pila di Rust, quindi ha un limite suo.
    pub(super) fn nested(&mut self) -> Res {
        if self.deep() {
            let e = self.err("RangeError", "Maximum call stack size exceeded");
            return self.unwind(e, false).unwrap_or(Ok(Value::Undef));
        }
        self.nest += 1;
        let r = self.run();
        self.nest -= 1;
        r
    }

    /// Il codice di una funzione: la prima volta si compila.
    fn made(&mut self, f: &Fun) -> Result<Rc<Code>, Value> {
        if let Some(c) = f.code.get() {
            return Ok(c.clone());
        }
        let lim = self.limit();
        let c = compile::later(f, &mut self.atoms, lim).map_err(|e| self.syntax_error(&e))?;
        Ok(f.code.get_or_init(|| c).clone())
    }
    /// Una funzione JavaScript nuova.
    pub(super) fn closure(&mut self, code: Rc<Fun>, env: Option<O>) -> O {
        let fl = code.fl;
        let proto = match (fl & ASYNC != 0, fl & GEN != 0) {
            (false, false) => self.p.function,
            (true, false) => self.p.async_function,
            (false, true) => self.p.generator_function,
            _ => self.p.async_generator_function,
        };
        let ctor = if fl & (ARROW | METHOD | ASYNC | GEN) == 0 && !code.src.hidden { CTOR } else { 0 };
        self.heap.alloc(Obj::new(Some(proto), Kind::Func { code, env, home: None, fields: None }, CALL | LAZY | ctor))
    }

    /// `f.arguments` e `f.caller` dei siti vecchi: la chiamata di `f` in corso, o `null`.
    pub(super) fn activation(&mut self, f: O, args: bool) -> Value {
        let Some(i) = self.frames.iter().rposition(|x| x.func == Some(f)) else { return Value::Null };
        if args {
            return self.arguments(i);
        }
        let by = self.frames[..i].iter().rev().find_map(|x| x.func.map(|f| (f, x.code.fl & PLAIN as u32 == 0)));
        by.filter(|x| x.1).map_or(Value::Null, |x| x.0.into())
    }
    pub(super) fn arguments(&mut self, top: usize) -> Value {
        let f = &self.frames[top];
        let (v, strict, func) = (self.given(top).to_vec(), f.code.fl & (STRICT as u32 | ODD_ARGS) != 0, f.func);
        let n = v.len();
        let mut ob = Obj::new(Some(self.p.object), Kind::Args(None), 0);
        match f.env {
            // gli elementi legati ai parametri stanno fra le proprietà: la via lenta sa dove guardare
            Some(env) if f.code.fl & MAPPED as u32 != 0 && n > 0 => {
                ob.kind = Kind::Args(Some((env, f.code.mapped.iter().take(n).copied().collect()).into()));
                ob.flags |= EXOTIC | SPARSE;
                for (i, v) in v.into_iter().enumerate() {
                    let k = self.idx_atom(i as u32);
                    ob.props.add(k, v, WEC);
                }
            }
            _ => ob.elems = v,
        }
        ob.props.add(self.atoms.get("length"), n.into(), WC);
        ob.props.add(self.n.iterator.clone(), self.p.array_values.into(), WC);
        let callee = self.atoms.get("callee");
        if strict {
            let t = Some(self.p.thrower);
            ob.props.add(callee, Value::Acc(t, t), 0);
        } else {
            ob.props.add(callee, func.map_or(Value::Undef, Value::Obj), WC);
        }
        self.heap.alloc(ob).into()
    }

    /// L'array di testi di un template con etichetta: sempre lo stesso per lo stesso punto del codice.
    fn template(&mut self, code: &Rc<Code>, k: usize) -> Value {
        let at = (Rc::as_ptr(code) as usize, k);
        if let Some(x) = self.tpls.get(&at) {
            return x.1.into();
        }
        let (cooked, raw) = &code.strs[k];
        let raw = self.new_array(raw.iter().map(|s| Value::Str(s.clone())).collect());
        let v = self.new_array(cooked.iter().map(|s| s.clone().map_or(Value::Undef, Value::Str)).collect());
        if let (Value::Obj(v), Value::Obj(r)) = (&v, &raw) {
            let k = self.atoms.get("raw");
            self.heap[*v].props.add(k, raw.clone(), 0);
            for o in [*v, *r] {
                self.heap[o].flags |= NOEXT | ELRO | ELNC | LENRO;
            }
            self.tpls.insert(at, (code.clone(), *v));
        }
        v
    }

    /// Dove si trova l'istruzione corrente del quadro `i`: posizione nel testo.
    pub(super) fn place(&self, i: usize) -> Option<(u32, u32, bool)> {
        let f = self.frames.get(i)?;
        let pc = f.pc.saturating_sub(1);
        let p = &f.code.pos;
        let j = p.partition_point(|x| x.0 <= pc).checked_sub(1)?;
        Some((p[j].1, p[j].2, p[j].0 == pc))
    }

    fn not_a_function(&mut self, top: usize, v: &Value, what: &str) -> Value {
        let name = match self.place(top) {
            Some((a, b, true)) if b > a && b - a < 200 => self.frames[top].code.src.text.get(a as usize..b as usize).map(String::from),
            _ => None,
        };
        let name = name.unwrap_or_else(|| self.show(v));
        self.err("TypeError", &brief!("{name} is not a {what}"))
    }

    // ── Pulizia ───────────────────────────────────────────────────────────────────────────

    pub(super) fn mark_frame(f: &Frame, st: &mut Marks) {
        mark(&f.this, st);
        st.extend(f.env.iter().chain(&f.func).chain(&f.nt).chain(&f.gen).chain(&f.prom));
    }
    pub(super) fn mark_gen(g: &Gen, st: &mut Marks) {
        if let Some(f) = &g.f {
            Self::mark_frame(f, st);
            g.regs.iter().for_each(|v| mark(v, st));
        }
        for (_, v, p) in &g.q {
            mark(v, st);
            st.push(*p);
        }
    }
    /// Un modulo importato resta vivo con chi lo usa.
    pub(super) fn mark_source(s: &Source, st: &mut Marks) {
        st.extend(s.imps.borrow().iter().map(|x| x.0));
        st.extend(s.meta.get());
    }
}

/// Mette in lista gli oggetti tenuti da un valore.
#[inline]
pub fn mark(v: &Value, st: &mut Marks) {
    match v {
        Value::Obj(o) => st.push(*o),
        Value::Acc(a, b) => st.extend(a.iter().chain(b)),
        _ => {}
    }
}

/// Operazioni fra numeri, per la via lenta.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bin { Sub, Mul, Div, Mod, Pow, And, Or, Xor, Shl, Shr, Ushr }

pub fn is_module(c: &Code) -> bool {
    c.fl & MODULE as u32 != 0
}
