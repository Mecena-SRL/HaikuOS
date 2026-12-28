//! Parser di JavaScript: produce l'albero e, chiudendo ogni ambito, segna quali variabili servono alle
//! funzioni annidate (`Decl::cap`): il compilatore tiene le altre nei registri.
use super::lex::{p, word, Kw, Lex, Tok, T};
use super::regex::Regex;
use super::value::{Atoms, Props, Str, Value, NO_IDX};
use crate::mem::here;
use alloc::boxed::Box;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

type R<X> = Result<X, String>;
type B<X> = Box<X>;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Debug)]
pub enum Dk {
    Var,
    Param,
    /// Funzione dichiarata a livello di funzione (come `var`).
    Fn,
    /// Nomi interni: `this`, `arguments`, `new.target`, `%home`, `%fn`, chiavi calcolate…
    Hidden,
    /// Nome di un'espressione funzione, dentro il suo corpo.
    Own,
    Catch,
    Let,
    /// Funzione dichiarata in un blocco.
    BlockFn,
    Const,
    Class,
    Import,
}

pub struct Decl {
    pub name: Str,
    pub kind: Dk,
    /// Usata da una funzione annidata: sta in un ambiente, non in un registro.
    pub cap: bool,
    /// Da questo punto del testo in poi è inizializzata (0 = subito).
    pub end: u32,
    /// Letta forse prima di esserlo: il suo registro parte vuoto.
    pub early: bool,
    /// Una funzione in un blocco che vale anche fuori: se il nome è già preso, niente.
    pub soft: bool,
}

#[derive(Default)]
pub struct Scope {
    pub vars: Vec<Decl>,
    /// nome → posizione in `vars`
    pub map: Props,
    pub fns: Vec<B<Func>>,
    /// I casi di uno `switch`: una variabile può essere saltata.
    pub jumpy: bool,
    pub eval: bool,
    /// Qui si fermano le `var`.
    pub top: bool,
}

pub enum PKey {
    Name(Str),
    Comp(Expr),
    Priv(Str),
}

pub enum Pat {
    Id(Str, u32),
    /// Bersaglio di assegnamento che non è un nome (`a.b`, `a[0]`).
    To(Expr),
    Arr(Vec<Option<(Pat, Option<Expr>)>>, Option<B<Pat>>),
    Obj(Vec<(PKey, Pat, Option<Expr>)>, Option<B<Pat>>),
}

pub enum Prop {
    Kv(PKey, Expr),
    /// `{a = 1}`: valido solo se poi diventa un modello di destrutturazione
    Cover(Str, u32, Expr),
    Spread(Expr),
    Fn(PKey, u8, B<Func>),
    /// `__proto__: x`
    Proto(Expr),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bop { Add, Sub, Mul, Div, Mod, Pow, And, Or, Xor, Shl, Shr, Ushr, Lt, Le, Gt, Ge, Eq, Ne, Seq, Sne, InstOf, In }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lop { And, Or, Nil }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Uop { Neg, Plus, Not, BitNot, Typeof, Void, Delete }

pub enum Expr {
    Num(f64),
    Str(Str),
    Big(Str),
    Bool(bool),
    Null,
    Undef,
    Re(Rc<Regex>),
    Tpl(Vec<Str>, Vec<Expr>),
    Tag(B<(Expr, Vec<Option<Str>>, Vec<Str>, Vec<Expr>, u32)>),
    Id(Str, u32),
    This(u32),
    NewTarget,
    Meta,
    Arr(Vec<Expr>),
    /// Posto vuoto di un array
    Hole,
    Obj(Vec<Prop>),
    Fn(B<Func>),
    Class(B<Class>),
    Un(Uop, B<Expr>),
    /// prefisso, segno, bersaglio
    Upd(bool, i8, B<Expr>),
    /// `a op b op c…` da sinistra: una catena lunga non diventa un albero profondo
    Bin(B<(Expr, Vec<(Bop, Expr)>)>),
    Logic(Lop, Vec<Expr>),
    Asg(B<(Pat, Expr)>),
    AsgOp(Bop, B<(Expr, Expr)>),
    AsgLogic(Lop, B<(Expr, Expr)>),
    /// `a ? b : c ? d : e`
    Cond(Vec<(Expr, Expr)>, B<Expr>),
    Call(B<Call>),
    New(B<Call>),
    /// oggetto, nome, posizione, `?.`
    Dot(B<Expr>, Str, u32, bool),
    Idx(B<(Expr, Expr)>, u32, bool),
    Priv(B<Expr>, Str, u32, bool),
    PrivIn(Str, B<Expr>),
    Super(PKey2),
    SuperCall(Vec<Expr>, u32),
    /// Catena con `?.`: un cortocircuito la interrompe tutta.
    Chain(B<Expr>),
    Seq(Vec<Expr>),
    Spread(B<Expr>),
    Yield(Option<B<Expr>>, bool),
    Await(B<Expr>),
    Import(B<(Expr, Option<Expr>)>),
    /// `(…)` intorno a un oggetto o a un array: non è più un modello
    Paren(B<Expr>),
}

pub type PKey2 = B<PKey>;

pub struct Call {
    pub f: Expr,
    pub args: Vec<Expr>,
    /// Testo della funzione chiamata (per gli errori).
    pub at: (u32, u32),
    pub opt: bool,
}

pub type Body = (Scope, Vec<Stmt>);

pub enum Stmt {
    Empty,
    /// Qui comincia una riga (`Goal::Steps`).
    Line(u32, B<Stmt>),
    Expr(Expr),
    Var(Dk, Vec<(Pat, Option<Expr>)>),
    Class(B<Class>),
    /// Qui una funzione di blocco vale anche fuori (modalità non strict).
    FnCopy(Str),
    Ret(Option<Expr>),
    If(Vec<(Expr, Stmt)>, Option<B<Stmt>>),
    For(B<For>),
    Each(B<Each>),
    While(Expr, B<Stmt>),
    Do(B<Stmt>, Expr),
    Block(B<Body>),
    Break(Option<Str>),
    Cont(Option<Str>),
    Throw(Expr, u32),
    Try(B<Try>),
    Switch(B<Switch>),
    Label(Str, B<Stmt>),
    With(B<(Expr, Scope, Stmt)>),
    /// Campo di classe da definire su `this`.
    Field(PKey, Option<Expr>),
    /// Metodo privato da mettere su `this`: nome privato, variabile che lo tiene, tipo.
    PrivFn(Str, Str, u8),
    /// `export default espressione`
    Default(Expr),
}

pub struct For {
    pub scope: Scope,
    pub init: Stmt,
    pub test: Option<Expr>,
    pub step: Option<Expr>,
    pub body: Stmt,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Of { In, Of, Await }
pub struct Each {
    pub scope: Scope,
    /// Dichiarazione (con che tipo) o assegnamento.
    pub decl: Option<Dk>,
    pub pat: Pat,
    pub over: Expr,
    pub of: Of,
    pub body: Stmt,
}
pub struct Try {
    pub body: Body,
    pub catch: Option<(Scope, Option<Pat>, Body)>,
    pub fin: Option<Body>,
}
pub struct Switch {
    pub on: Expr,
    pub scope: Scope,
    pub cases: Vec<(Option<Expr>, Vec<Stmt>)>,
}

/// Bit di `Func::fl`.
pub const ARROW: u16 = 1;
pub const ASYNC: u16 = 2;
pub const GEN: u16 = 4;
/// Metodo, getter o setter: ha `super.x` e non si costruisce.
pub const METHOD: u16 = 8;
pub const CLASS: u16 = 16;
pub const DERIVED: u16 = 32;
pub const STRICT: u16 = 64;
/// Corpo di una freccia fatto di una sola espressione.
pub const EXPR: u16 = 128;
/// Inizializzatore dei campi o dei membri statici.
pub const FIELDS: u16 = 256;
/// Codice di primo livello: script, modulo o `eval`.
pub const TOP: u16 = 512;
pub const MODULE: u16 = 1024;
/// Dichiarazione: esiste dall'inizio dell'ambito.
pub const DECL: u16 = 2048;
pub const GETSET: u16 = 4096;
/// `arguments` e i parametri sono la stessa cosa: scrivere uno cambia l'altro.
pub const MAPPED: u16 = 8192;

pub struct Func {
    pub name: Option<Str>,
    pub fl: u16,
    /// Quanti parametri, e quanti prima del primo che ha un valore predefinito (`length`).
    pub np: u16,
    pub len: u16,
    pub pos: u32,
    pub end: u32,
    pub inside: Inside,
}
/// Il dentro di una funzione: l'albero, o come rileggerla quando qualcuno la chiamerà. In una pagina quasi tutte
/// le funzioni non servono mai, e un albero è venti volte il suo testo.
pub enum Inside {
    Tree(B<Tree>),
    Later(Later),
}
#[derive(Default)]
pub struct Tree {
    pub params: Vec<(Pat, Option<Expr>)>,
    pub rest: Option<Pat>,
    pub scope: Scope,
    /// Ambito a parte del corpo, quando i valori predefiniti dei parametri possono vedere la differenza.
    pub inner: Option<Scope>,
    pub body: Vec<Stmt>,
}
/// Dove cominciano i parametri, cosa è permesso lì, il nome che la funzione vede da dentro.
#[derive(Clone)]
pub struct Later {
    pub at: u32,
    cx: u16,
    own: Option<Str>,
}
pub use crate::mem::Limit;
impl Limit {
    /// C'è posto per altri `n` byte?
    pub fn fit(&self, n: usize) -> R<()> {
        if self.free.room(n) { Ok(()) } else { Err("Out of memory: the script is too large".into()) }
    }
    /// Aggiunge a una lista, se la memoria basta anche quando la lista raddoppia.
    pub fn add<X>(self, v: &mut Vec<X>, x: X) -> R<()> {
        if v.len() == v.capacity() {
            self.fit(v.len() * size_of::<X>() * 2)?;
        }
        v.push(x);
        Ok(())
    }
    /// Lo stesso per una tabella di nomi.
    pub fn name(self, p: &mut Props, k: Str, v: Value, f: u8) -> R<()> {
        self.fit(p.need())?;
        p.add(k, v, f);
        Ok(())
    }
    pub fn check(&self) -> R<()> {
        if here() < self.floor { Err("Maximum call stack size exceeded".into()) } else { self.fit(0) }
    }
}

/// Tipo di membro: metodo, lettura, scrittura.
pub const M_FN: u8 = 0;
pub const M_GET: u8 = 1;
pub const M_SET: u8 = 2;

pub struct Class {
    pub name: Option<Str>,
    /// Nome preso dalla variabile o dalla proprietà in cui finisce.
    pub label: Option<Str>,
    pub parent: Option<Expr>,
    pub ctor: Option<B<Func>>,
    /// statico, chiave, tipo, funzione; con `Hold` il valore va in una variabile interna
    pub members: Vec<Member>,
    pub scope: Scope,
    pub inst: Option<B<Func>>,
    pub stat: Option<B<Func>>,
    pub pos: u32,
    pub end: u32,
}
pub enum Member {
    Fn { stat: bool, key: PKey, kind: u8, f: B<Func> },
    /// Metodo privato di istanza: resta in una variabile finché non nasce l'oggetto.
    Hold(Str, Str, u8, B<Func>),
    /// Chiave calcolata di un campo.
    Key(Str, Expr),
}

pub enum Export {
    /// nome esportato, nome locale
    Local(Str, Str),
    /// nome esportato, richiesta, nome là (`None` = tutto il modulo)
    From(Str, usize, Option<Str>),
}

/// Quanti moduli può chiedere una pagina.
pub const MODULES: usize = 10_000;

#[derive(Default)]
pub struct ModInfo {
    /// Moduli chiesti; true = con `type: "json"`.
    pub reqs: Vec<(Str, bool)>,
    /// richiesta, nome là (`None` = tutto il modulo), nome qui
    pub imports: Vec<(usize, Option<Str>, Str)>,
    pub exports: Vec<Export>,
    /// Il posto in `exports` di ogni nome, e le richieste di `export *`.
    pub by: Props,
    pub stars: Vec<usize>,
    /// Il posto in `reqs` di ogni modulo chiesto.
    at: Props,
    pub tla: bool,
    /// I nomi privati che il codice di un `eval` usa senza dichiararli.
    pub privs: Vec<Str>,
}

/// Contesto: cosa è permesso qui.
const A_AWAIT: u16 = 1;
const A_YIELD: u16 = 2;
const A_RET: u16 = 4;
const A_SUPERCALL: u16 = 8;
const A_SUPER: u16 = 16;
const A_NT: u16 = 32;
/// Niente `arguments` (campi di classe), niente `await` nemmeno come nome (blocco statico).
const A_NOARGS: u16 = 64;
const A_NOAWAIT: u16 = 128;
const A_PARAMS: u16 = 256;
/// Non sono le funzioni semplici dei siti vecchi, che hanno anche `f.arguments` e `f.caller`.
pub const PLAIN: u16 = STRICT | ARROW | METHOD | CLASS | FIELDS | ASYNC | GEN | TOP;
/// `eval` diretto: `this` e compagni sono quelli di chi lo chiama.
const A_DIRECT: u16 = 512;
/// Solo in `Later`: qui `in` non è un operatore, il testo è un modulo, `undefined` è una variabile di chi sta intorno.
const A_NOIN: u16 = 1024;
const A_MODULE: u16 = 2048;
const A_UNDEF: u16 = 4096;
/// `refs`: usato da una funzione annidata, scritto.
const R_IN: u8 = 1;
const R_SET: u8 = 2;
/// Funzioni di serie che un oggetto `arguments` lo leggono soltanto.
const READERS: [&str; 10] = ["slice", "concat", "map", "forEach", "filter", "join", "indexOf", "some", "every", "reduce"];

struct Ps {
    s: Scope,
    /// Nomi usati e non ancora trovati, con i bit `R_…`.
    refs: Props,
    /// Limite di funzione (qualunque) e se è una freccia.
    func: bool,
    arrow: bool,
    /// Qui si fermano le `var`.
    vars: bool,
    /// Nomi di `var` passati da qui verso la funzione.
    thru: Props,
    catch: bool,
    /// Corpo di una funzione, separato dai parametri.
    body: bool,
    /// Quante volte `arguments` esce di qui: altri potrebbero scriverci.
    leaks: i32,
    /// Un `eval` diretto dichiara qui le sue `var`.
    ev: bool,
}

pub struct Parser<'a> {
    lx: Lex<'a>,
    sc: Vec<Ps>,
    strict: bool,
    cx: u16,
    no_in: bool,
    lim: Limit,
    /// Una tabella di nomi non è potuta crescere: la lettura si ferma al prossimo simbolo.
    full: bool,
    /// Una funzione che comincia qui si chiama subito: `(function(){…})()`, `!function(){…}()`.
    hot: u32,
    /// Byte di testo lasciati da rileggere.
    left: u32,
    /// Etichette aperte (nome, è un ciclo), cicli e `switch` aperti.
    labels: Vec<(Str, bool)>,
    loops: u32,
    switches: u32,
    /// `(` già guardate: è l'inizio dei parametri di una freccia?
    arrows: Vec<(u32, bool)>,
    scanned: u32,
    /// Fine dell'ultima espressione fra parentesi.
    paren: u32,
    keys: u32,
    /// Qui un'etichetta può stare su una funzione.
    label_fn: bool,
    pub mi: ModInfo,
    /// I nomi privati non trovati nel testo di un `eval`: li deve avere chi lo chiama.
    priv_ok: bool,
    /// La funzione più esterna non conosce il suo nome.
    anon: bool,
    this: Str,
    args: Str,
    /// Servono le righe delle istruzioni: fin dove si è contato (posizione e riga).
    lines: Option<(u32, u32)>,
}

/// Come si legge un sorgente.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Goal {
    Script,
    /// Come `Script`, per eseguirlo una riga alla volta: tutte le variabili stanno negli ambienti.
    Steps,
    Module,
    /// Testo fatto da `Function(…)`
    Function,
    /// `eval` diretto o indiretto: contesto permesso, strict di chi chiama
    Eval(u16, bool),
}

const fn lexical(k: Dk) -> bool {
    k as u8 >= Dk::Let as u8
}

pub fn no_field(n: &Str) -> String {
    format!("Private field '{n}' must be declared in an enclosing class")
}

pub fn parse(src: &str, atoms: &mut Atoms, goal: Goal, lim: Limit) -> R<(B<Func>, ModInfo)> {
    let (cx, strict) = match goal {
        Goal::Script | Goal::Steps | Goal::Function => (0, false),
        Goal::Module => (A_AWAIT, true),
        Goal::Eval(c, s) => (c, s),
    };
    let mut p = Parser::new(src, atoms, goal == Goal::Module, lim);
    (p.cx, p.strict, p.priv_ok, p.anon) = (cx, strict, matches!(goal, Goal::Eval(..)), goal == Goal::Function);
    p.lines = (goal == Goal::Steps).then_some((0, 1));
    let r = p.program(goal);
    // il codice di quello che è rimasto in mano
    let r = r.and_then(|f| lim.fit((src.len() - p.left as usize) * 8).map(|_| f));
    r.map(|f| (f, core::mem::take(&mut p.mi))).map_err(|e| {
        let line = src[..(p.lx.k.pos as usize).min(src.len())].matches('\n').count() + 1;
        format!("{e} (line {line})")
    })
}
/// Rilegge una funzione lasciata da parte.
pub fn again(src: &str, atoms: &mut Atoms, l: &Later, fl: u16, lim: Limit) -> R<B<Func>> {
    let mut p = Parser::new(src, atoms, l.cx & A_MODULE != 0, lim);
    (p.cx, p.strict, p.no_in, p.priv_ok, p.hot) = (l.cx, fl & STRICT != 0, l.cx & A_NOIN != 0, true, l.at);
    // al posto di chi sta intorno
    p.open_fn(false);
    if l.cx & A_UNDEF != 0 {
        let n = p.lx.atoms.get("undefined");
        p.declare(&n, Dk::Var, 0)?;
    }
    p.lx.k.i = l.at as usize;
    p.next()?;
    let f = p.func(l.own.clone(), fl, true, l.at)?;
    lim.fit((f.end - l.at - p.left) as usize * 8)?;
    Ok(f)
}

/// `eval` diretto: cosa può usare il codice, dal contesto della funzione che lo chiama.
pub fn eval_cx(fl: u16) -> u16 {
    let fields = if fl & FIELDS != 0 { A_NOARGS } else { 0 };
    A_DIRECT | fields | if fl & (METHOD | CLASS | FIELDS) != 0 { A_NT | A_SUPER | if fl & DERIVED != 0 { A_SUPERCALL } else { 0 } } else if fl & TOP != 0 { 0 } else { A_NT }
}

/// I nomi dichiarati da un modello.
fn bound(q: &Pat, out: &mut Vec<Str>) {
    let rest = match q {
        Pat::Id(n, _) => return out.push(n.clone()),
        Pat::To(_) => return,
        Pat::Arr(v, r) => {
            v.iter().flatten().for_each(|x| bound(&x.0, out));
            r
        }
        Pat::Obj(v, r) => {
            v.iter().for_each(|x| bound(&x.1, out));
            r
        }
    };
    if let Some(q) = rest {
        bound(q, out);
    }
}

/// `Function(a, b, corpo)`: controlla che parametri e corpo stiano in piedi da soli.
pub fn function(params: &str, body: &str, fl: u16, atoms: &mut Atoms, lim: Limit) -> R<(B<Func>, String)> {
    lim.fit((params.len() + body.len()) * 4)?;
    let kind = format!("({}function{}", if fl & ASYNC != 0 { "async " } else { "" }, if fl & GEN != 0 { "*" } else { "" });
    // il nome serve solo a mostrarla: dentro non si vede
    let src = format!("{kind} anonymous({params}\n) {{\n{body}\n}})");
    for t in [format!("{kind} anonymous(\n) {{\n{body}\n}})"), format!("{kind} anonymous({params}\n) {{}})")] {
        parse(&t, atoms, Goal::Script, lim)?;
    }
    parse(&src, atoms, Goal::Function, lim).map(|(f, _)| (f, src))
}

impl<'a> Parser<'a> {
    fn new(src: &'a str, atoms: &'a mut Atoms, module: bool, lim: Limit) -> Parser<'a> {
        let (this, args) = (atoms.get("this"), atoms.get("arguments"));
        Parser {
            lx: Lex::new(src, atoms, module), sc: Vec::new(), strict: false, cx: 0, no_in: false, lim, full: false, hot: u32::MAX, left: 0, labels: Vec::new(), loops: 0, switches: 0, arrows: Vec::new(), scanned: 0,
            paren: 0, keys: 0, label_fn: false, mi: ModInfo::default(), priv_ok: false, anon: false, this, args, lines: None,
        }
    }
    fn err<X>(&self, m: impl Into<String>) -> R<X> {
        Err(m.into())
    }
    fn bad<X>(&self) -> R<X> {
        Err(match &self.lx.k.t {
            T::Eof => "Unexpected end of input".into(),
            T::Num(_) | T::Big(_) => "Unexpected number".into(),
            T::Str(_) => "Unexpected string".into(),
            T::Tpl(..) => "Unexpected template string".into(),
            T::Id(s) if self.lx.kw() == Kw::No => format!("Unexpected identifier '{s}'"),
            _ => format!("Unexpected token '{}'", &self.lx.s[self.lx.k.pos as usize..self.tok_end()]),
        })
    }
    fn tok_end(&self) -> usize {
        let s = &self.lx.s[self.lx.k.pos as usize..];
        let n = match self.lx.k.t {
            T::P(x) => 4 - x.leading_zeros() as usize / 8,
            _ => s.find(|c: char| !c.is_alphanumeric() && !"_$#".contains(c)).unwrap_or(s.len()),
        };
        self.lx.k.pos as usize + n
    }
    fn next(&mut self) -> R<()> {
        // i nomi nuovi e i pezzi piccoli si contano qui
        self.lim.fit(if self.full { usize::MAX } else { 0 })?;
        self.lx.next()
    }
    #[inline]
    fn is(&self, s: &str) -> bool {
        matches!(self.lx.k.t, T::P(x) if x == p(s))
    }
    fn eat(&mut self, s: &str) -> R<bool> {
        let y = self.is(s);
        if y {
            self.next()?;
        }
        Ok(y)
    }
    fn want(&mut self, s: &str) -> R<()> {
        if self.eat(s)? { Ok(()) } else { self.bad() }
    }
    fn is_kw(&self, k: Kw) -> bool {
        self.lx.kw() == k
    }
    fn eat_kw(&mut self, k: Kw) -> R<bool> {
        let y = self.is_kw(k);
        if y {
            self.next()?;
        }
        Ok(y)
    }
    fn semi(&mut self) -> R<()> {
        if self.eat(";")? || self.is("}") || self.lx.k.nl || self.lx.k.t == T::Eof { Ok(()) } else { self.bad() }
    }
    /// Guarda il simbolo dopo senza spostarsi.
    fn peek<X>(&mut self, f: impl FnOnce(&mut Self) -> X) -> R<X> {
        let k: Tok = self.lx.k.clone();
        let r = self.next().map(|_| f(self));
        self.lx.k = k;
        r
    }
    fn deeper(&self) -> R<()> {
        self.lim.check()
    }
    fn add<X>(&self, v: &mut Vec<X>, x: X) -> R<()> {
        self.lim.add(v, x)
    }

    // ── Ambiti ────────────────────────────────────────────────────────────────────────────

    fn open(&mut self) {
        self.sc.push(Ps { s: Scope::default(), refs: Props::default(), func: false, arrow: false, vars: false, thru: Props::default(), catch: false, body: false, leaks: 0, ev: false });
    }
    fn open_fn(&mut self, arrow: bool) {
        self.open();
        if let Some(s) = self.sc.last_mut() {
            (s.func, s.arrow, s.vars) = (true, arrow, true);
        }
    }
    fn refer(&mut self, n: &Str) {
        // il nome è già stato letto: conta dove finisce
        let at = self.lx.k.end as i32;
        if let Some(s) = self.sc.last_mut() {
            if s.refs.find(n).is_none() {
                self.full |= self.lim.name(&mut s.refs, n.clone(), Value::Int(at), 0).is_err();
            }
        }
    }
    /// Il nome appena letto è scritto.
    fn wrote(&mut self, n: &Str) {
        if let Some(r) = self.sc.last_mut().and_then(|s| s.refs.get_mut(n)) {
            r.f |= R_SET;
        }
    }
    /// Come `wrote`, per il bersaglio di un assegnamento: `arguments[i] = x` scrive in `arguments`.
    fn wrote_to(&mut self, e: &Expr) {
        match e {
            Expr::Id(n, _) => self.wrote(&n.clone()),
            Expr::Dot(o, ..) => self.leak(o, 1),
            Expr::Idx(b, ..) => self.leak(&b.0, 1),
            _ => {}
        }
    }
    fn leak(&mut self, e: &Expr, by: i32) {
        if let (Expr::Id(n, _), Some(s)) = (e, self.sc.last_mut()) {
            if n.same(&self.args) {
                s.leaks += by;
            }
        }
    }
    #[inline(never)]
    fn close(&mut self) -> R<Scope> {
        let Some(mut s) = self.sc.pop() else { return Ok(Scope::default()) };
        s.s.top = s.vars;
        if let (Some(up), true) = (self.sc.last_mut(), !s.func || s.arrow) {
            up.leaks += s.leaks;
        }
        if s.s.eval || self.lines.is_some() {
            s.s.vars.iter_mut().for_each(|d| d.cap = true);
        }
        for r in &s.refs.v {
            let Some(n) = &r.k else { continue };
            if let Some(d) = s.s.map.get(n) {
                if let Value::Int(i) = d.v {
                    let d = &mut s.s.vars[i as usize];
                    d.cap |= r.f & R_IN != 0;
                    d.early = (lexical(d.kind) && s.s.jumpy) || matches!(r.v, Value::Int(at) if at as u32 <= d.end);
                }
            } else if let Some(up) = self.sc.last_mut() {
                let f = r.f | if s.func { R_IN } else { 0 };
                match up.refs.get_mut(n) {
                    Some(x) => x.f |= f,
                    None => self.lim.name(&mut up.refs, n.clone(), r.v.clone(), f)?,
                }
            } else if n.as_str().starts_with('#') {
                self.lim.add(&mut self.mi.privs, n.clone())?;
                if !self.priv_ok {
                    return Err(no_field(n));
                }
            }
        }
        Ok(s.s)
    }
    fn put(lim: Limit, s: &mut Scope, name: &Str, kind: Dk, end: u32) -> R<()> {
        lim.fit(s.map.need())?;
        s.map.set(name, Value::Int(s.vars.len() as i32), 0);
        lim.add(&mut s.vars, Decl { name: name.clone(), kind, cap: s.eval, end, early: false, soft: false })
    }
    /// Variabile interna dell'ambito corrente, se manca.
    fn hidden(lim: Limit, s: &mut Ps, name: &Str, kind: Dk) -> R<()> {
        if s.s.map.find(name).is_none() { Self::put(lim, &mut s.s, name, kind, 0) } else { Ok(()) }
    }
    fn declare(&mut self, name: &Str, kind: Dk, end: u32) -> R<()> {
        let again = || Err(brief!("Identifier '{name}' has already been declared"));
        let n = self.sc.len() - 1;
        let s = &mut self.sc[n].s;
        if let (true, Some(Value::Int(i))) = (lexical(kind), s.map.get(name).map(|p| p.v.clone())) {
            // la `var` di una funzione in un blocco lascia il posto a un `let` che viene dopo
            let d = &mut s.vars[i as usize];
            if d.soft {
                *d = Decl { name: self.lx.atoms.get("%old"), kind: Dk::Hidden, soft: false, ..*d };
                s.map.remove(name);
            }
        }
        let old = |s: &Ps| s.s.map.get(name).and_then(|p| if let Value::Int(i) = p.v { Some(s.s.vars[i as usize].kind) } else { None });
        if matches!(kind, Dk::Var | Dk::Fn) {
            let mut i = n;
            loop {
                let last = self.sc[i].vars;
                match old(&self.sc[i]) {
                    Some(k) if lexical(k) || (k == Dk::Catch && !self.sc[i].catch) => return again(),
                    Some(Dk::Var | Dk::Param | Dk::Fn) if last => {
                        // una funzione vince su una `var` con lo stesso nome
                        return Ok(());
                    }
                    _ => {}
                }
                if last {
                    break;
                }
                self.lim.fit(self.sc[i].thru.need())?;
                self.sc[i].thru.set(name, Value::Undef, 0);
                i -= 1;
            }
            return Self::put(self.lim, &mut self.sc[i].s, name, kind, 0);
        }
        if let Some(k) = old(&self.sc[n]) {
            if !(kind == Dk::BlockFn && k == Dk::BlockFn && !self.strict) && kind != Dk::Param && k != Dk::Own {
                return again();
            }
            if kind == Dk::Param || k == Dk::BlockFn {
                return Ok(());
            }
        }
        if lexical(kind) && self.sc[n].body && old(&self.sc[n - 1]) == Some(Dk::Param) {
            return again();
        }
        if lexical(kind) && (self.sc[n].thru.find(name).is_some() || (n > 0 && self.sc[n - 1].s.vars.first().is_some_and(|d| d.kind == Dk::Catch) && old(&self.sc[n - 1]).is_some())) {
            return again();
        }
        Self::put(self.lim, &mut self.sc[n].s, name, kind, end)
    }
    /// Le variabili dichiarate da `mark` in poi ora sono inizializzate.
    fn ready(&mut self, mark: usize) {
        let end = self.lx.k.end;
        if let Some(s) = self.sc.last_mut() {
            s.s.vars[mark..].iter_mut().filter(|d| d.end == u32::MAX).for_each(|d| d.end = end);
        }
    }
    fn nvars(&self) -> usize {
        self.sc.last().map_or(0, |s| s.s.vars.len())
    }

    // ── Programma e funzioni ──────────────────────────────────────────────────────────────

    fn program(&mut self, goal: Goal) -> R<B<Func>> {
        self.open_fn(false);
        self.next()?;
        let module = goal == Goal::Module;
        let mut fl = TOP | if module { MODULE } else { 0 };
        let mut body = Vec::new();
        self.directives()?;
        while self.lx.k.t != T::Eof {
            let s = if module { self.item()? } else { self.stmt(true)? };
            self.add(&mut body, s)?;
        }
        if self.strict {
            fl |= STRICT;
        }
        if self.mi.tla {
            fl |= ASYNC;
        }
        if !matches!(goal, Goal::Eval(cx, _) if cx & A_DIRECT != 0) {
            self.pseudo(fl, None)?;
        }
        if let (Some(s), true) = (self.sc.last_mut(), module) {
            // di ogni variabile, quanti nomi importati ci sono fin lì
            let mut n = 0;
            let imps: Vec<usize> = s.s.vars.iter().map(|d| { n += (d.kind == Dk::Import) as usize; n }).collect();
            for e in &mut self.mi.exports {
                let Export::Local(n, l) = e else { continue };
                let Some(Value::Int(i)) = s.s.map.get(l).map(|p| &p.v) else { return Err(brief!("Export '{l}' is not defined in module")) };
                let d = &mut s.s.vars[*i as usize];
                d.cap = true;
                // un nome importato e riesportato è quello del modulo da cui viene
                if d.kind == Dk::Import {
                    let (r, there, _) = &self.mi.imports[imps[*i as usize] - 1];
                    *e = Export::From(n.clone(), *r, there.clone());
                }
            }
        }
        let scope = self.close()?;
        Ok(Box::new(Func { name: None, fl, np: 0, len: 0, pos: 0, end: self.lx.s.len() as u32, inside: Inside::Tree(Box::new(Tree { scope, body, ..Tree::default() })) }))
    }

    /// `"use strict"` in testa al codice.
    fn directives(&mut self) -> R<bool> {
        let k = self.lx.k.clone();
        let mut found = false;
        while let T::Str(s) = &self.lx.k.t {
            let y = s.as_str() == "use strict" && !self.lx.k.esc;
            self.next()?;
            if !(self.is(";") || self.is("}") || self.lx.k.nl || self.lx.k.t == T::Eof) {
                break;
            }
            if self.is(";") {
                self.next()?;
            }
            if y {
                found = true;
                break;
            }
        }
        self.lx.k = k;
        self.strict |= found;
        Ok(found)
    }

    /// Chiusa una funzione, i nomi interni che servono diventano variabili sue.
    fn pseudo(&mut self, fl: u16, own: Option<&Str>) -> R<()> {
        let Some(s) = self.sc.last_mut() else { return Ok(()) };
        if s.arrow {
            return Ok(());
        }
        for n in ["this", "arguments", "new.target", "%home", "%fn"] {
            let n = if n == "this" { self.this.clone() } else if n == "arguments" { self.args.clone() } else { self.lx.atoms.get(n) };
            let top_args = n.same(&self.args) && fl & (TOP | FIELDS) != 0;
            if (s.refs.find(&n).is_some() || (s.s.eval && fl & TOP == 0)) && !top_args {
                Self::hidden(self.lim, s, &n, Dk::Hidden)?;
                // `var arguments` non copre l'oggetto
                if let (true, Some(Value::Int(i))) = (n.same(&self.args), s.s.map.get(&n).map(|p| &p.v)) {
                    let d = &mut s.s.vars[*i as usize];
                    if d.kind == Dk::Var {
                        d.kind = Dk::Hidden;
                    }
                }
            }
        }
        if let Some(n) = own {
            if s.refs.find(n).is_some() || s.s.eval {
                Self::hidden(self.lim, s, n, Dk::Own)?;
            }
        }
        Ok(())
    }

    /// Parametri e corpo; il simbolo corrente è la `(` (o il nome, per una freccia senza parentesi).
    #[inline(never)]
    fn func(&mut self, name: Option<Str>, fl: u16, own: bool, pos: u32) -> R<B<Func>> {
        self.deeper()?;
        let own = name.clone().filter(|_| own && (!self.anon || self.sc.len() > 1));
        let (at, left, later) = (self.lx.k.pos, self.left, pos != self.hot && self.lines.is_none());
        let old = (self.strict, self.cx, self.no_in, core::mem::take(&mut self.labels), self.loops, self.switches);
        (self.loops, self.switches) = (0, 0);
        let arrow = fl & ARROW != 0;
        self.open_fn(arrow);
        let base = if arrow { self.cx & (A_SUPERCALL | A_SUPER | A_NT | A_NOARGS) } else { A_NT | if fl & (METHOD | CLASS | FIELDS) != 0 { A_SUPER } else { 0 } | if fl & DERIVED != 0 && fl & CLASS != 0 { A_SUPERCALL } else { 0 } };
        self.cx = base | A_RET | if fl & ASYNC != 0 { A_AWAIT } else { 0 } | if fl & GEN != 0 { A_YIELD } else { 0 };
        self.no_in = false;
        let (mut params, mut rest, mut simple) = (Vec::new(), None, true);
        let cx = self.cx;
        // nei parametri di una freccia `yield` e `await` sono quelli di chi sta intorno: vietati
        self.cx |= A_PARAMS | if arrow { old.1 & (A_AWAIT | A_YIELD | A_NOAWAIT) } else { 0 };
        let mut names = Vec::new();
        if arrow && !self.is("(") {
            let n = self.bind_name(Dk::Param, 0)?;
            self.lim.add(&mut names, n.0.clone())?;
            params.push((Pat::Id(n.0, n.1), None));
            self.ready(0);
        } else {
            self.want("(")?;
            while !self.is(")") {
                let mark = self.nvars();
                if self.eat("...")? {
                    rest = Some(self.bind_pat(Dk::Param, &mut names)?);
                    simple = false;
                    self.ready(mark);
                    break;
                }
                let q = self.bind_pat(Dk::Param, &mut names)?;
                let d = if self.eat("=")? { Some(self.assign()?) } else { None };
                simple &= d.is_none() && matches!(q, Pat::Id(..));
                self.lim.add(&mut params, (q, d))?;
                self.ready(mark);
                if !self.is(")") {
                    self.want(",")?;
                }
            }
            self.want(")")?;
        }
        self.cx = cx;
        if fl & GETSET != 0 && fl & METHOD != 0 && (rest.is_some() || params.len() > 1) {
            return self.err("Setter must have exactly one formal parameter.");
        }
        let mut fl = fl;
        let mut body = Vec::new();
        if arrow {
            if self.lx.k.nl || !self.is("=>") {
                return self.bad();
            }
            self.next()?;
        }
        let peval = self.sc.last().is_some_and(|s| s.ev);
        let split = !simple && (peval || self.sc.last().is_some_and(|s| s.refs.find(&self.args).is_some() || s.refs.v.iter().any(|r| r.f & R_IN != 0)));
        if arrow && !self.is("{") {
            self.no_in = old.2;
            fl |= EXPR;
            body.push(Stmt::Ret(Some(self.assign()?)));
        } else {
            if !self.is("{") {
                return self.bad();
            }
            self.next()?;
            if split {
                self.open();
                if let Some(s) = self.sc.last_mut() {
                    (s.vars, s.body) = (true, true);
                }
            }
            if self.directives()? && !simple {
                return self.err("Illegal 'use strict' directive in function with non-simple parameter list");
            }
            while !self.is("}") {
                let s = self.stmt(true)?;
                self.add(&mut body, s)?;
            }
        }
        let end = if fl & EXPR != 0 { self.lx.k.end } else { self.lx.k.pos + 1 };
        // i nomi si controllano adesso: il corpo può essere strict
        if self.strict || !simple || fl & (ARROW | METHOD) != 0 {
            let mut v: Vec<_> = names.iter().map(Str::ptr).collect();
            v.sort_unstable();
            if v.windows(2).any(|w| w[0] == w[1]) {
                return self.err("Duplicate parameter name not allowed in this context");
            }
        }
        if self.strict {
            fl |= STRICT;
            for n in names.iter().chain(name.iter().filter(|_| fl & (METHOD | FIELDS) == 0)) {
                if matches!(word(n), Kw::Eval | Kw::Arguments) || (word(n) >= Kw::Implements && word(n) <= Kw::Yield) {
                    return self.err("Unexpected eval or arguments in strict mode");
                }
            }
        }
        // dove finiscono le `var` di un `eval` diretto
        let (vo, po) = (self.lx.atoms.get("%vars"), self.lx.atoms.get("%pvars"));
        let mut inner = None;
        if split && fl & EXPR == 0 {
            if let Some(s) = self.sc.last_mut().filter(|s| s.ev && !self.strict) {
                Self::hidden(self.lim, s, &vo, Dk::Hidden)?;
            }
            inner = Some(self.close()?);
        }
        if let Some(s) = self.sc.last_mut().filter(|s| s.ev && !self.strict) {
            Self::hidden(self.lim, s, if peval { &po } else { &vo }, Dk::Hidden)?;
        }
        self.pseudo(fl, own.as_ref())?;
        if !self.strict && simple && !arrow && !params.is_empty() {
            if let Some(s) = self.sc.last_mut() {
                let hit = s.s.map.get(&self.args).is_some_and(|p| matches!(p.v, Value::Int(i) if s.s.vars[i as usize].kind == Dk::Hidden));
                if hit && (s.leaks > 0 || s.s.eval || names.iter().any(|n| s.refs.get(n).is_some_and(|r| r.f & R_SET != 0))) {
                    fl |= MAPPED;
                    s.s.vars.iter_mut().filter(|d| d.kind == Dk::Param).for_each(|d| d.cap = true);
                }
            }
        }
        let scope = self.close()?;
        (self.strict, self.cx, self.no_in, self.labels, self.loops, self.switches) = old;
        if fl & EXPR == 0 {
            self.next()?;
        }
        let (np, len) = (params.len() as u16, params.iter().take_while(|p| p.1.is_none()).count() as u16);
        let inside = if later {
            self.left = left + end - at;
            let undef = self.lx.atoms.get("undefined");
            let bits = [(self.no_in, A_NOIN), (self.lx.module, A_MODULE), (self.sc.iter().any(|s| s.s.map.find(&undef).is_some()), A_UNDEF)];
            Inside::Later(Later { at, cx: bits.iter().fold(self.cx, |c, b| if b.0 { c | b.1 } else { c }), own })
        } else {
            Inside::Tree(Box::new(Tree { params, rest, scope, inner, body }))
        };
        Ok(Box::new(Func { name, fl, np, len, pos, end, inside }))
    }

    /// Un nome che si può dichiarare qui.
    fn name(&mut self) -> R<(Str, u32)> {
        let T::Id(s) = &self.lx.k.t else { return self.bad() };
        let (s, pos, k) = (s.clone(), self.lx.k.pos, word(s));
        let no = match k {
            Kw::No => false,
            Kw::Yield => self.strict || self.cx & A_YIELD != 0,
            Kw::Await => self.lx.module || self.cx & (A_AWAIT | A_NOAWAIT) != 0,
            k if k <= Kw::With => true,
            k if k <= Kw::Yield => self.strict,
            _ => false,
        };
        if no {
            return self.bad();
        }
        self.next()?;
        Ok((s, pos))
    }
    fn bind_name(&mut self, kind: Dk, end: u32) -> R<(Str, u32)> {
        let n = self.name()?;
        if self.strict && matches!(word(&n.0), Kw::Eval | Kw::Arguments) {
            return self.err("Unexpected eval or arguments in strict mode");
        }
        if lexical(kind) && word(&n.0) == Kw::Let {
            return self.err("let is disallowed as a lexically bound name");
        }
        self.declare(&n.0, kind, end)?;
        Ok(n)
    }
    #[inline(never)]
    fn bind_pat(&mut self, kind: Dk, names: &mut Vec<Str>) -> R<Pat> {
        self.deeper()?;
        let end = if lexical(kind) || kind == Dk::Param { u32::MAX } else { 0 };
        if self.eat("[")? {
            let (mut v, mut rest) = (Vec::new(), None);
            while !self.is("]") {
                if self.eat(",")? {
                    self.lim.add(&mut v, None)?;
                    continue;
                }
                if self.eat("...")? {
                    rest = Some(Box::new(self.bind_pat(kind, names)?));
                    break;
                }
                let mark = self.nvars();
                let q = self.bind_pat(kind, names)?;
                self.lim.add(&mut v, Some((q, self.default()?)))?;
                self.ready(mark);
                if !self.is("]") {
                    self.want(",")?;
                }
            }
            self.want("]")?;
            return Ok(Pat::Arr(v, rest));
        }
        if self.eat("{")? {
            let (mut v, mut rest) = (Vec::new(), None);
            while !self.is("}") {
                if self.eat("...")? {
                    let n = self.bind_name(kind, end)?;
                    self.lim.add(names, n.0.clone())?;
                    rest = Some(Box::new(Pat::Id(n.0, n.1)));
                    break;
                }
                let short = matches!(self.lx.k.t, T::Id(_)) && self.peek(|s| s.is(",") || s.is("}") || s.is("="))?;
                let mark = self.nvars();
                if short {
                    let n = self.bind_name(kind, end)?;
                    self.lim.add(names, n.0.clone())?;
                    self.lim.add(&mut v, (PKey::Name(n.0.clone()), Pat::Id(n.0, n.1), self.default()?))?;
                } else {
                    if let T::Priv(_) = self.lx.k.t {
                        return self.bad();
                    }
                    let k = self.key()?;
                    self.want(":")?;
                    let q = self.bind_pat(kind, names)?;
                    self.lim.add(&mut v, (k, q, self.default()?))?;
                }
                self.ready(mark);
                if !self.is("}") {
                    self.want(",")?;
                }
            }
            self.want("}")?;
            return Ok(Pat::Obj(v, rest));
        }
        let n = self.bind_name(kind, end)?;
        self.lim.add(names, n.0.clone())?;
        Ok(Pat::Id(n.0, n.1))
    }
    fn default(&mut self) -> R<Option<Expr>> {
        if !self.eat("=")? {
            return Ok(None);
        }
        let n = core::mem::replace(&mut self.no_in, false);
        let e = self.assign()?;
        self.no_in = n;
        Ok(Some(e))
    }
    /// Nome di proprietà in un oggetto, in una classe o in un modello.
    fn key(&mut self) -> R<PKey> {
        let k = match &self.lx.k.t {
            T::Id(s) => PKey::Name(s.clone()),
            T::Str(s) => PKey::Name(s.clone()),
            T::Num(n) => PKey::Name(super::num_str(*n).as_str().into()),
            T::Big(s) => PKey::Name(super::bigint::Big::parse(s.as_str()).map_or("NaN".into(), |b| b.to_string(10)).as_str().into()),
            T::P(x) if *x == p("[") => {
                self.next()?;
                let n = core::mem::replace(&mut self.no_in, false);
                let e = self.assign()?;
                self.no_in = n;
                self.want("]")?;
                return Ok(PKey::Comp(e));
            }
            T::Priv(s) => PKey::Priv(s.clone()),
            _ => return self.bad(),
        };
        if self.lx.k.octal && self.strict {
            return self.err("Octal literals are not allowed in strict mode.");
        }
        self.next()?;
        Ok(match k {
            PKey::Name(s) => PKey::Name(self.lx.atoms.of(&s)),
            k => k,
        })
    }

    // ── Istruzioni ────────────────────────────────────────────────────────────────────────

    #[inline(never)]
    fn block(&mut self) -> R<Body> {
        self.want("{")?;
        self.open();
        let mut v = Vec::new();
        while !self.is("}") {
            let s = self.stmt(true)?;
            self.add(&mut v, s)?;
        }
        let s = self.close()?;
        self.next()?;
        Ok((s, v))
    }

    fn is_let(&mut self) -> R<bool> {
        Ok(self.is_kw(Kw::Let) && self.peek(|s| s.is("[") || s.is("{") || (matches!(s.lx.k.t, T::Id(_)) && !matches!(s.lx.kw(), Kw::In | Kw::Instanceof | Kw::Of)) || (s.is_kw(Kw::Of) && s.peek(|s| s.is("=") || s.is(";") || s.is(",") || s.is_kw(Kw::Of) || s.is_kw(Kw::In)).unwrap_or(false)))?)
    }

    /// `decl`: qui si può dichiarare (non è il corpo nudo di un `if` o di un ciclo).
    fn stmt(&mut self, decl: bool) -> R<Stmt> {
        self.deeper()?;
        let line = self.line(decl);
        let s = self.stmt1(decl)?;
        Ok(if let Some(l) = line { Stmt::Line(l, Box::new(s)) } else { s })
    }
    /// La riga dell'istruzione che comincia qui, se serve. Una funzione dichiarata è già lì: non è una riga.
    fn line(&mut self, decl: bool) -> Option<u32> {
        let (at, line) = self.lines.filter(|_| decl && !self.is_kw(Kw::Function) && !self.is_kw(Kw::Async))?;
        let pos = self.lx.k.pos;
        let line = line + self.lx.s.get(at as usize..pos as usize)?.matches('\n').count() as u32;
        self.lines = Some((pos, line));
        Some(line)
    }
    fn stmt1(&mut self, decl: bool) -> R<Stmt> {
        let pos = self.lx.k.pos;
        let decl_fn = core::mem::replace(&mut self.label_fn, false) || decl;
        if let T::P(x) = self.lx.k.t {
            if x == p("{") {
                return Ok(Stmt::Block(Box::new(self.block()?)));
            }
            if x == p(";") {
                self.next()?;
                return Ok(Stmt::Empty);
            }
        }
        match self.lx.kw() {
            Kw::Var => self.var_stmt(Dk::Var),
            Kw::Const => {
                if !decl {
                    return self.err("Lexical declaration cannot appear in a single-statement context");
                }
                self.var_stmt(Dk::Const)
            }
            Kw::Let if self.is_let()? => {
                if !decl && !self.peek(|s| s.lx.k.nl && !s.is("["))? {
                    return self.err("Lexical declaration cannot appear in a single-statement context");
                }
                if !decl {
                    return self.expr_stmt(false);
                }
                self.var_stmt(Dk::Let)
            }
            Kw::Function => {
                if !decl {
                    return self.err("In strict mode code, functions can only be declared at top level or inside a block.");
                }
                self.next()?;
                self.fn_decl(0, pos)
            }
            Kw::Async if self.peek(|s| s.is_kw(Kw::Function) && !s.lx.k.nl)? => {
                if !decl {
                    return self.err("Async functions can only be declared at the top level or inside a block.");
                }
                self.next()?;
                self.next()?;
                self.fn_decl(ASYNC, pos)
            }
            Kw::Class if decl => self.class_stmt(),
            Kw::Class => self.bad(),
            Kw::If => self.if_stmt(),
            Kw::For => self.for_stmt(),
            Kw::While => {
                self.next()?;
                let c = self.cond_in_parens()?;
                Ok(Stmt::While(c, Box::new(self.body()?)))
            }
            Kw::Do => self.do_stmt(),
            k @ (Kw::Break | Kw::Continue) => self.jump_stmt(k),
            Kw::Return => {
                if self.cx & A_RET == 0 {
                    return self.err("Illegal return statement");
                }
                self.next()?;
                let e = if self.is(";") || self.is("}") || self.lx.k.nl || self.lx.k.t == T::Eof { None } else { Some(self.expr()?) };
                self.semi()?;
                Ok(Stmt::Ret(e))
            }
            Kw::Throw => {
                self.next()?;
                if self.lx.k.nl {
                    return self.err("Illegal newline after throw");
                }
                let e = self.expr()?;
                self.semi()?;
                Ok(Stmt::Throw(e, pos))
            }
            Kw::Try => self.try_stmt(),
            Kw::Switch => self.switch_stmt(),
            Kw::With => self.with_stmt(),
            Kw::Debugger => {
                self.next()?;
                self.semi()?;
                Ok(Stmt::Empty)
            }
            Kw::Import if !self.peek(|s| s.is("(") || s.is("."))? => self.err("Cannot use import statement outside a module"),
            _ => self.expr_stmt(decl_fn),
        }
    }

    #[inline(never)]
    fn var_stmt(&mut self, kind: Dk) -> R<Stmt> {
        self.next()?;
        let v = self.vars(kind, false)?;
        self.semi()?;
        Ok(v)
    }
    #[inline(never)]
    fn class_stmt(&mut self) -> R<Stmt> {
        let mark = self.nvars();
        let c = self.class(true)?;
        self.ready(mark);
        Ok(Stmt::Class(c))
    }
    #[inline(never)]
    fn if_stmt(&mut self) -> R<Stmt> {
        let (mut v, mut other) = (Vec::new(), None);
        loop {
            self.next()?;
            let c = self.cond_in_parens()?;
            self.lim.add(&mut v, (c, self.branch()?))?;
            if !self.eat_kw(Kw::Else)? {
                break;
            }
            if !self.is_kw(Kw::If) {
                other = Some(Box::new(self.branch()?));
                break;
            }
        }
        Ok(Stmt::If(v, other))
    }
    #[inline(never)]
    fn do_stmt(&mut self) -> R<Stmt> {
        self.next()?;
        let b = self.body()?;
        if !self.eat_kw(Kw::While)? {
            return self.bad();
        }
        let c = self.cond_in_parens()?;
        self.eat(";")?;
        Ok(Stmt::Do(Box::new(b), c))
    }
    #[inline(never)]
    fn jump_stmt(&mut self, k: Kw) -> R<Stmt> {
        self.next()?;
        let mut l = None;
        if let (T::Id(_), false) = (&self.lx.k.t, self.lx.k.nl) {
            let n = self.name()?.0;
            match self.labels.iter().rev().find(|x| x.0.same(&n)) {
                Some((_, lp)) if *lp || k == Kw::Break => {}
                _ => return self.err(brief!("Undefined label '{n}'")),
            }
            l = Some(n);
        } else if self.loops == 0 && (k == Kw::Continue || self.switches == 0) {
            return self.err(if k == Kw::Break { "Illegal break statement" } else { "Illegal continue statement: no surrounding iteration statement" });
        }
        self.semi()?;
        Ok(if k == Kw::Break { Stmt::Break(l) } else { Stmt::Cont(l) })
    }
    #[inline(never)]
    fn try_stmt(&mut self) -> R<Stmt> {
        self.next()?;
        let body = self.block()?;
        let (mut catch, mut fin) = (None, None);
        if self.eat_kw(Kw::Catch)? {
            self.open();
            let mut q = None;
            if self.eat("(")? {
                let mut names = Vec::new();
                let pt = self.bind_pat(Dk::Catch, &mut names)?;
                if let Some(s) = self.sc.last_mut() {
                    s.catch = matches!(pt, Pat::Id(..));
                }
                q = Some(pt);
                self.want(")")?;
            }
            let b = self.block()?;
            catch = Some((self.close()?, q, b));
        }
        if self.eat_kw(Kw::Finally)? {
            fin = Some(self.block()?);
        }
        if catch.is_none() && fin.is_none() {
            return self.err("Missing catch or finally after try");
        }
        Ok(Stmt::Try(Box::new(Try { body, catch, fin })))
    }
    #[inline(never)]
    fn switch_stmt(&mut self) -> R<Stmt> {
        self.next()?;
        let on = self.cond_in_parens()?;
        self.want("{")?;
        self.open();
        if let Some(s) = self.sc.last_mut() {
            s.s.jumpy = true;
        }
        self.switches += 1;
        let mut cases: Vec<(Option<Expr>, Vec<Stmt>)> = Vec::new();
        while !self.is("}") {
            let t = if self.eat_kw(Kw::Case)? {
                Some(self.expr()?)
            } else if self.eat_kw(Kw::Default)? {
                if cases.iter().any(|c| c.0.is_none()) {
                    return self.err("More than one default clause in switch statement");
                }
                None
            } else {
                return self.bad();
            };
            self.want(":")?;
            let mut v = Vec::new();
            while !self.is("}") && !matches!(self.lx.kw(), Kw::Case | Kw::Default) {
                self.lim.add(&mut v, self.stmt(true)?)?;
            }
            self.lim.add(&mut cases, (t, v))?;
        }
        self.switches -= 1;
        let scope = self.close()?;
        self.next()?;
        Ok(Stmt::Switch(Box::new(Switch { on, scope, cases })))
    }
    #[inline(never)]
    fn with_stmt(&mut self) -> R<Stmt> {
        if self.strict {
            return self.err("Strict mode code may not include a with statement");
        }
        self.next()?;
        let e = self.cond_in_parens()?;
        self.open();
        let w = self.lx.atoms.get("%with");
        self.declare(&w, Dk::Hidden, 0)?;
        let b = self.stmt(false)?;
        if let Some(s) = self.sc.last_mut() {
            s.s.vars[0].cap = s.refs.v.iter().any(|r| r.f & R_IN != 0);
        }
        let s = self.close()?;
        Ok(Stmt::With(Box::new((e, s, b))))
    }

    /// `nome:` in testa a un'istruzione?
    fn is_label(&mut self) -> R<bool> {
        let T::Id(_) = self.lx.k.t else { return Ok(false) };
        // il segno dopo il nome, quasi sempre, basta a dire di no
        let t = self.lx.s[self.lx.k.i..].trim_start();
        Ok((t.starts_with(':') || t.starts_with('/')) && self.peek(|s| s.is(":"))?)
    }
    #[inline(never)]
    fn expr_stmt(&mut self, decl: bool) -> R<Stmt> {
        if self.is_label()? {
            let n = &self.name()?.0;
            self.next()?;
            if self.labels.iter().any(|l| l.0.same(n)) {
                return self.err(brief!("Label '{n}' has already been declared"));
            }
            // l'etichetta è di un ciclo se dopo le altre etichette ce n'è uno
            let k = self.lx.k.clone();
            // (più di mille etichette in fila non stanno nella pila)
            for _ in 0..1000 {
                let (T::Id(_), Kw::No | Kw::Await | Kw::Async | Kw::Of | Kw::Get | Kw::Set | Kw::Let | Kw::Yield) = (&self.lx.k.t, self.lx.kw()) else { break };
                self.next()?;
                if !self.eat(":")? {
                    break;
                }
            }
            let lp = matches!(self.lx.kw(), Kw::For | Kw::While | Kw::Do);
            self.lx.k = k;
            self.labels.push((n.clone(), lp));
            let pos = self.lx.k.pos;
            self.label_fn = decl;
            let b = if self.is_kw(Kw::Function) && !self.strict && decl {
                self.label_fn = false;
                self.next()?;
                if self.is("*") {
                    return self.err("Generators can only be declared at the top level or inside a block.");
                }
                self.fn_decl(0, pos)?
            } else {
                self.stmt(false)?
            };
            self.labels.pop();
            return Ok(Stmt::Label(n.clone(), Box::new(b)));
        }
        let e = self.expr()?;
        self.semi()?;
        Ok(Stmt::Expr(e))
    }

    fn cond_in_parens(&mut self) -> R<Expr> {
        self.want("(")?;
        let e = self.expr()?;
        self.want(")")?;
        Ok(e)
    }
    fn body(&mut self) -> R<Stmt> {
        self.loops += 1;
        let b = self.stmt(false)?;
        self.loops -= 1;
        Ok(b)
    }
    /// Ramo di un `if`: in modalità non strict può essere una funzione (vale come in un blocco).
    #[inline(never)]
    fn branch(&mut self) -> R<Stmt> {
        if !self.is_kw(Kw::Function) || self.strict {
            return self.stmt(false);
        }
        let pos = self.lx.k.pos;
        self.next()?;
        if self.is("*") {
            return self.bad();
        }
        self.open();
        let s = self.fn_decl(0, pos)?;
        let c = self.close()?;
        Ok(Stmt::Block(Box::new((c, alloc::vec![s]))))
    }

    #[inline(never)]
    fn fn_decl(&mut self, fl: u16, pos: u32) -> R<Stmt> {
        let gen = self.eat("*")?;
        let (name, _) = self.name()?;
        let n = self.sc.len() - 1;
        let top = self.sc[n].vars;
        let plain = fl == 0 && !gen;
        self.declare(&name, if top { if self.lx.module && n == 0 { Dk::Let } else { Dk::Fn } } else if plain { Dk::BlockFn } else { Dk::Let }, 0)?;
        if top {
            self.refer(&name);
            self.wrote(&name);
            // dichiarata prima come `var`: ora è una funzione
            if let Some(Value::Int(i)) = self.sc[n].s.map.get(&name).map(|p| p.v.clone()) {
                let d = &mut self.sc[n].s.vars[i as usize];
                if d.kind == Dk::Var {
                    d.kind = Dk::Fn;
                }
            }
        }
        let f = self.func(Some(name.clone()), fl | DECL | if gen { GEN } else { 0 }, false, pos)?;
        self.lim.add(&mut self.sc[n].s.fns, f)?;
        if top || self.strict || !plain {
            return Ok(Stmt::Empty);
        }
        // fuori dal blocco vale come `var`, se nessun ambito in mezzo usa già il nome
        let mut i = n;
        while i > 0 {
            i -= 1;
            let kind = |s: &Ps| s.s.map.get(&name).and_then(|p| if let Value::Int(j) = p.v { Some(s.s.vars[j as usize].kind) } else { None });
            let k = kind(&self.sc[i]);
            if self.sc[i].body && kind(&self.sc[i - 1]) == Some(Dk::Param) {
                return Ok(Stmt::Empty);
            }
            if k.is_some_and(|k| lexical(k) || (k == Dk::Catch && !self.sc[i].catch) || (k == Dk::Param && self.sc[i].vars)) {
                return Ok(Stmt::Empty);
            }
            if self.sc[i].vars {
                if k.is_none() {
                    Self::put(self.lim, &mut self.sc[i].s, &name, Dk::Var, 0)?;
                    if let Some(d) = self.sc[i].s.vars.last_mut() {
                        d.soft = true;
                    }
                }
                break;
            }
        }
        Ok(Stmt::FnCopy(name))
    }

    #[inline(never)]
    fn vars(&mut self, kind: Dk, in_for: bool) -> R<Stmt> {
        let mut v = Vec::new();
        loop {
            let mark = self.nvars();
            let mut names = Vec::new();
            let q = self.bind_pat(kind, &mut names)?;
            let e = if self.eat("=")? { Some(self.assign()?) } else { None };
            if lexical(kind) {
                self.ready(mark);
            } else if !self.strict && (e.is_some() || in_for) {
                for n in &names {
                    self.refer(n);
                    self.wrote(n);
                }
            }
            if e.is_none() && !(in_for && v.is_empty() && (self.is_kw(Kw::Of) || self.is_kw(Kw::In))) && (kind == Dk::Const || !matches!(q, Pat::Id(..))) {
                return self.err(if kind == Dk::Const { "Missing initializer in const declaration" } else { "Missing initializer in destructuring declaration" });
            }
            self.lim.add(&mut v, (q, e))?;
            if !self.eat(",")? {
                return Ok(Stmt::Var(kind, v));
            }
        }
    }

    #[inline(never)]
    fn for_stmt(&mut self) -> R<Stmt> {
        self.next()?;
        let aw = self.is_kw(Kw::Await);
        if aw {
            if self.cx & A_AWAIT == 0 {
                return self.bad();
            }
            self.mark_await();
            self.next()?;
        }
        self.want("(")?;
        self.open();
        let old = core::mem::replace(&mut self.no_in, true);
        let async_of = self.is_kw(Kw::Async) && self.peek(|s| s.is_kw(Kw::Of))? && !self.peek(|s| s.peek(|s| s.is("=>")).unwrap_or(false))?;
        let let_of = self.is_kw(Kw::Let) && self.peek(|s| s.is_kw(Kw::Of))?;
        let mut init = match self.lx.kw() {
            Kw::Var => {
                self.next()?;
                self.vars(Dk::Var, true)?
            }
            Kw::Const => {
                self.next()?;
                self.vars(Dk::Const, true)?
            }
            Kw::Let if self.is_let()? => {
                self.next()?;
                self.vars(Dk::Let, true)?
            }
            _ if self.is(";") => Stmt::Empty,
            _ => {
                let e = self.expr_or_target()?;
                Stmt::Expr(e)
            }
        };
        self.no_in = false;
        let of = if self.is_kw(Kw::Of) { Some(if aw { Of::Await } else { Of::Of }) } else if self.is_kw(Kw::In) && !aw { Some(Of::In) } else { None };
        if let Some(of) = of {
            self.next()?;
            let mut first = None;
            let (decl, pat) = match init {
                Stmt::Var(k, mut v) => {
                    let Some((q, e)) = v.pop().filter(|_| v.is_empty()) else { return self.err("Invalid left-hand side in for-loop: Must have a single binding.") };
                    if let Some(e) = e {
                        if self.strict || k != Dk::Var || of != Of::In || !matches!(q, Pat::Id(..)) {
                            return self.err("for-loop variable declaration may not have an initializer.");
                        }
                        // `for (var a = 1 in b)`: resta dai tempi andati
                        if let Pat::Id(n, p) = &q {
                            first = Some(Stmt::Var(k, alloc::vec![(Pat::Id(n.clone(), *p), Some(e))]));
                        }
                    }
                    (Some(k), q)
                }
                Stmt::Expr(e) => {
                    if (async_of && of == Of::Of && matches!(e, Expr::Id(..))) || (let_of && of != Of::In) || (matches!(&e, Expr::Id(n, _) if word(n) == Kw::Let) && of != Of::In) {
                        return self.err("Invalid left-hand side in for-loop");
                    }
                    (None, self.to_pat(e, false)?)
                }
                _ => return self.bad(),
            };
            let over = if of == Of::In { self.expr()? } else { self.assign()? };
            self.want(")")?;
            self.no_in = old;
            if let Some(s) = self.sc.last_mut() {
                let at = self.lx.k.end;
                s.s.vars.iter_mut().for_each(|d| d.end = at);
            }
            let body = self.body()?;
            let scope = self.close()?;
            let e = Stmt::Each(Box::new(Each { scope, decl, pat, over, of, body }));
            return Ok(match first {
                Some(f) => Stmt::Block(Box::new((Scope::default(), alloc::vec![f, e]))),
                None => e,
            });
        }
        if aw {
            return self.bad();
        }
        if let Stmt::Expr(e) = &init {
            if Self::cover(e) {
                return self.err("Invalid shorthand property initializer");
            }
        } else if let Stmt::Var(k, v) = &mut init {
            if v.iter().any(|(q, e)| e.is_none() && (*k == Dk::Const || !matches!(q, Pat::Id(..)))) {
                return self.err("Missing initializer in declaration");
            }
        }
        self.want(";")?;
        let test = if self.is(";") { None } else { Some(self.expr()?) };
        self.want(";")?;
        let step = if self.is(")") { None } else { Some(self.expr()?) };
        self.want(")")?;
        self.no_in = old;
        let body = self.body()?;
        Ok(Stmt::For(Box::new(For { scope: self.close()?, init, test, step, body })))
    }

    // ── Classi ────────────────────────────────────────────────────────────────────────────

    #[inline(never)]
    fn class(&mut self, decl: bool) -> R<B<Class>> {
        let pos = self.lx.k.pos;
        let strict = core::mem::replace(&mut self.strict, true);
        self.next()?;
        let mut name = None;
        if matches!(self.lx.k.t, T::Id(_)) && !self.is_kw(Kw::Extends) {
            name = Some(if decl { self.bind_name(Dk::Class, u32::MAX)?.0 } else { self.name()?.0 });
        } else if decl && !self.mi.exports.iter().any(|e| matches!(e, Export::Local(n, _) if n.as_str() == "default")) {
            return self.bad();
        }
        self.open();
        if let Some(n) = &name {
            self.declare(n, Dk::Const, u32::MAX)?;
        }
        let parent = if self.eat_kw(Kw::Extends)? { Some(self.lhs()?) } else { None };
        // i nomi privati usati qui sono delle classi intorno, non di questa
        let around: Vec<Str> = self.sc.last().map_or(Vec::new(), |s| s.refs.iter().filter(|r| r.0.as_str().starts_with('#')).map(|r| r.0.clone()).collect());
        self.want("{")?;
        let (mut ctor, mut members) = (None, Vec::new());
        // campi: due funzioni sole, una per l'istanza e una per la classe; i loro ambiti si riaprono a ogni campo
        let mut fld: [(Option<Ps>, Vec<Stmt>); 2] = [(None, Vec::new()), (None, Vec::new())];
        // nome privato: di che tipo è (più 4 se statico), o -1 quando ha già sia lettura sia scrittura
        let (mut seen, mut hold) = (Props::default(), Vec::new());
        while !self.is("}") {
            if self.eat(";")? {
                continue;
            }
            let mut start = self.lx.k.pos;
            let mut stat = false;
            let mut fl = METHOD;
            let mut kind = M_FN;
            let end_of_name = |s: &Self| s.is("(") || s.is("=") || s.is(";") || s.is("}") || s.lx.k.t == T::Eof;
            if self.is_kw(Kw::Static) && !self.peek(|s| end_of_name(s))? {
                self.next()?;
                (stat, start) = (true, self.lx.k.pos);
                if self.is("{") {
                    self.static_block(&mut fld[1])?;
                    continue;
                }
            }
            if self.is_kw(Kw::Async) && !self.peek(|s| end_of_name(s) || s.lx.k.nl)? {
                self.next()?;
                fl |= ASYNC;
            }
            if self.eat("*")? {
                fl |= GEN;
            }
            if fl == METHOD {
                let k = self.lx.kw();
                if matches!(k, Kw::Get | Kw::Set) && !self.peek(|s| end_of_name(s) || s.is("*") || (s.lx.k.nl && false))? {
                    self.next()?;
                    kind = if k == Kw::Get { M_GET } else { M_SET };
                }
            }
            let key = self.key()?;
            if let PKey::Priv(n) = &key {
                if n.as_str() == "#constructor" {
                    return self.err("Classes may not have a private field named '#constructor'");
                }
                let kd = (if self.is("(") { kind } else { 3 }) as i32 | (stat as i32) << 2;
                match seen.get(n).and_then(|p| p.v.as_num()) {
                    None => {
                        self.declare(n, Dk::Hidden, 0)?;
                        self.lim.name(&mut seen, n.clone(), Value::Int(kd), 0)?;
                    }
                    Some(k) if matches!(kind, M_GET | M_SET) && k == (kd ^ 3) as f64 => seen.set(n, Value::Int(-1), 0),
                    _ => return self.err(brief!("Identifier '{n}' has already been declared")),
                }
            }
            let is = |k: &PKey, s: &str| matches!(k, PKey::Name(n) if n.as_str() == s);
            if self.is("(") {
                if !stat && is(&key, "constructor") {
                    if ctor.is_some() {
                        return self.err("A class may only have one constructor");
                    }
                    if fl != METHOD || kind != M_FN {
                        return self.err("Class constructor may not be a private method, generator, async or accessor");
                    }
                    ctor = Some(self.func(name.clone(), CLASS | if parent.is_some() { DERIVED } else { 0 }, false, start)?);
                    continue;
                }
                if stat && is(&key, "prototype") {
                    return self.err("Classes may not have a static property named 'prototype'");
                }
                let f = self.method(&key, fl, kind, start)?;
                match key {
                    PKey::Priv(n) if !stat => {
                        let h = self.fresh("%m")?;
                        self.lim.add(&mut hold, Stmt::PrivFn(n.clone(), h.clone(), kind))?;
                        self.fields_ref(&mut fld[0], &[&n, &h]);
                        self.lim.add(&mut members, Member::Hold(n, h, kind, f))?;
                    }
                    key => self.lim.add(&mut members, Member::Fn { stat, key, kind, f })?,
                }
                continue;
            }
            if fl != METHOD || kind != M_FN || is(&key, "constructor") || (stat && is(&key, "prototype")) {
                return self.err("Classes may not have a field named 'constructor'");
            }
            let key = match key {
                PKey::Comp(e) => {
                    let h = self.fresh("%k")?;
                    self.lim.add(&mut members, Member::Key(h.clone(), e))?;
                    self.fields_ref(&mut fld[stat as usize], &[&h]);
                    PKey::Comp(Expr::Id(h, 0))
                }
                k => k,
            };
            let slot = &mut fld[stat as usize];
            self.fields_open(slot);
            if let PKey::Priv(n) = &key {
                self.refer(&n.clone());
            }
            let init = if self.eat("=")? { Some(self.in_field(A_SUPER | A_NT | A_NOARGS, Self::assign)?) } else { None };
            slot.0 = self.sc.pop();
            self.lim.add(&mut slot.1, Stmt::Field(key, init))?;
            self.semi()?;
        }
        let end = self.lx.k.pos + 1;
        // i metodi privati ci sono prima di ogni campo
        self.lim.fit((hold.len() + fld[0].1.len()) * size_of::<Stmt>() * 2)?;
        hold.append(&mut fld[0].1);
        fld[0].1 = hold;
        let mut done = Vec::new();
        for (ps, body) in fld {
            done.push(match ps {
                Some(ps) => {
                    self.sc.push(ps);
                    let t = self.this.clone();
                    self.refer(&t);
                    self.pseudo(FIELDS, None)?;
                    let inside = Inside::Tree(Box::new(Tree { scope: self.close()?, body, ..Tree::default() }));
                    Some(Box::new(Func { name: None, fl: FIELDS | METHOD | STRICT, np: 0, len: 0, pos, end, inside }))
                }
                None => None,
            });
        }
        if let Some(s) = self.sc.last_mut() {
            s.s.vars.iter_mut().filter(|d| d.kind == Dk::Const).for_each(|d| d.end = end);
        }
        let scope = self.close()?;
        around.iter().for_each(|n| self.refer(n));
        self.strict = strict;
        self.next()?;
        let stat = done.pop().flatten();
        Ok(Box::new(Class { name, label: None, parent, ctor, members, scope, inst: done.pop().flatten(), stat, pos, end }))
    }
    #[inline(never)]
    fn method(&mut self, key: &PKey, fl: u16, kind: u8, start: u32) -> R<B<Func>> {
        let name = match key {
            PKey::Name(n) | PKey::Priv(n) if kind == M_FN => Some(n.clone()),
            PKey::Name(n) | PKey::Priv(n) => Some(self.lx.atoms.get(&format!("{} {n}", if kind == M_GET { "get" } else { "set" }))),
            PKey::Comp(_) => None,
        };
        let f = self.func(name, fl | METHOD | if kind == M_FN { 0 } else { GETSET }, false, start)?;
        if (kind == M_GET && f.np != 0) || (kind == M_SET && f.np != 1) {
            return self.err("Getter must not have any formal parameters.");
        }
        Ok(f)
    }
    fn fresh(&mut self, pre: &str) -> R<Str> {
        self.keys += 1;
        let h = self.lx.atoms.get(&format!("{pre}{}", self.keys));
        self.declare(&h, Dk::Hidden, 0)?;
        Ok(h)
    }
    fn fields_open(&mut self, slot: &mut (Option<Ps>, Vec<Stmt>)) {
        match slot.0.take() {
            Some(p) => self.sc.push(p),
            None => self.open_fn(false),
        }
    }
    fn fields_ref(&mut self, slot: &mut (Option<Ps>, Vec<Stmt>), n: &[&Str]) {
        self.fields_open(slot);
        n.iter().for_each(|n| self.refer(n));
        slot.0 = self.sc.pop();
    }
    fn in_field<X>(&mut self, cx: u16, f: impl FnOnce(&mut Self) -> R<X>) -> R<X> {
        let old = (self.cx, self.no_in, core::mem::take(&mut self.labels), self.loops, self.switches);
        (self.cx, self.no_in, self.loops, self.switches) = (cx, false, 0, 0);
        let r = f(self);
        (self.cx, self.no_in, self.labels, self.loops, self.switches) = old;
        r
    }
    #[inline(never)]
    fn static_block(&mut self, slot: &mut (Option<Ps>, Vec<Stmt>)) -> R<()> {
        self.fields_open(slot);
        self.next()?;
        self.open();
        if let Some(s) = self.sc.last_mut() {
            s.vars = true;
        }
        let v = self.in_field(A_SUPER | A_NT | A_NOARGS | A_NOAWAIT, |s| {
            let mut v = Vec::new();
            while !s.is("}") {
                s.lim.add(&mut v, s.stmt(true)?)?;
            }
            Ok(v)
        })?;
        let c = self.close()?;
        slot.0 = self.sc.pop();
        self.lim.add(&mut slot.1, Stmt::Block(Box::new((c, v))))?;
        self.next()
    }

    // ── Moduli ────────────────────────────────────────────────────────────────────────────

    fn mark_await(&mut self) {
        // `await` fuori da ogni funzione: il modulo intero è asincrono
        if !self.sc.iter().skip(1).any(|s| s.func) {
            self.mi.tla = true;
        }
    }
    fn request(&mut self) -> R<usize> {
        let T::Str(s) = &self.lx.k.t else { return self.bad() };
        let s = s.clone();
        self.next()?;
        let mut json = false;
        if self.is_kw(Kw::With) && self.peek(|s| s.is("{"))? {
            self.next()?;
            self.next()?;
            while !self.eat("}")? {
                let (T::Id(k) | T::Str(k)) = &self.lx.k.t else { return self.bad() };
                let k = k.clone();
                self.next()?;
                self.want(":")?;
                let T::Str(v) = &self.lx.k.t else { return self.bad() };
                if k.as_str() != "type" || json {
                    return self.err(brief!("Unsupported or duplicate import attribute '{k}'"));
                }
                if v.as_str() != "json" {
                    return self.err(brief!("Module type '{v}' is not supported"));
                }
                json = true;
                self.next()?;
                if !self.is("}") {
                    self.want(",")?;
                }
            }
        }
        let key = if json { self.lx.atoms.get(&format!("json {s}")) } else { self.lx.atoms.of(&s) };
        if let Some(Value::Int(i)) = self.mi.at.get(&key).map(|p| &p.v) {
            return Ok(*i as usize);
        }
        let n = self.mi.reqs.len();
        if n == MODULES {
            return self.err("Too many modules");
        }
        self.mi.at.add(key, Value::Int(n as i32), 0);
        self.mi.reqs.push((s, json));
        Ok(n)
    }
    fn mod_name(&mut self) -> R<Str> {
        match &self.lx.k.t {
            T::Str(s) if !s.whole() => self.err("Invalid module export name: contains unpaired surrogate character"),
            T::Id(s) | T::Str(s) => {
                let s = self.lx.atoms.of(&s.clone());
                self.next()?;
                Ok(s)
            }
            _ => self.bad(),
        }
    }
    fn from(&mut self) -> R<usize> {
        if !self.eat_kw(Kw::From)? {
            return self.bad();
        }
        self.request()
    }
    fn export(&mut self, name: Str, local: Str) -> R<()> {
        self.export_as(name.clone(), Export::Local(name, local))
    }
    fn export_as(&mut self, name: Str, e: Export) -> R<()> {
        if self.mi.by.find(&name).is_some() {
            return self.err(brief!("Duplicate export of '{name}'"));
        }
        self.lim.name(&mut self.mi.by, name, Value::Int(self.mi.exports.len() as i32), 0)?;
        self.lim.add(&mut self.mi.exports, e)
    }
    fn item(&mut self) -> R<Stmt> {
        if self.is_kw(Kw::Import) && !self.peek(|s| s.is("(") || s.is("."))? {
            self.next()?;
            if matches!(self.lx.k.t, T::Str(_)) {
                self.request()?;
                self.semi()?;
                return Ok(Stmt::Empty);
            }
            let mut names: Vec<(Option<Str>, Str)> = Vec::new();
            if matches!(self.lx.k.t, T::Id(_)) {
                let n = self.bind_name(Dk::Import, 0)?.0;
                names.push((Some(self.lx.atoms.get("default")), n));
                if !self.eat(",")? && !self.is_kw(Kw::From) {
                    return self.bad();
                }
            }
            if self.eat("*")? {
                if !self.eat_kw(Kw::As)? {
                    return self.bad();
                }
                let n = self.bind_name(Dk::Import, 0)?.0;
                self.lim.add(&mut names, (None, n))?;
            } else if self.eat("{")? {
                while !self.eat("}")? {
                    let k = self.lx.k.clone();
                    let n = self.mod_name()?;
                    let l = if self.eat_kw(Kw::As)? { self.bind_name(Dk::Import, 0)?.0 } else {
                        self.lx.k = k;
                        self.bind_name(Dk::Import, 0)?.0
                    };
                    self.lim.add(&mut names, (Some(n), l))?;
                    if !self.is("}") {
                        self.want(",")?;
                    }
                }
            }
            let r = self.from()?;
            self.semi()?;
            for (a, b) in names {
                self.lim.add(&mut self.mi.imports, (r, a, b))?;
            }
            return Ok(Stmt::Empty);
        }
        if !self.is_kw(Kw::Export) {
            return self.stmt(true);
        }
        self.next()?;
        if self.eat("*")? {
            if self.eat_kw(Kw::As)? {
                let n = self.mod_name()?;
                let r = self.from()?;
                self.export_as(n.clone(), Export::From(n, r, None))?;
            } else {
                let r = self.from()?;
                self.lim.add(&mut self.mi.stars, r)?;
            }
            self.semi()?;
            return Ok(Stmt::Empty);
        }
        if self.eat("{")? {
            let mut v = Vec::new();
            while !self.eat("}")? {
                let quoted = matches!(self.lx.k.t, T::Str(_));
                let l = self.mod_name()?;
                let n = if self.eat_kw(Kw::As)? { self.mod_name()? } else { l.clone() };
                self.lim.add(&mut v, (n, l, quoted))?;
                if !self.is("}") {
                    self.want(",")?;
                }
            }
            if self.is_kw(Kw::From) {
                let r = self.from()?;
                for (n, l, _) in v {
                    self.export_as(n.clone(), Export::From(n, r, Some(l)))?;
                }
            } else {
                for (n, l, q) in v {
                    if q || (word(&l) != Kw::No && word(&l) <= Kw::With) {
                        return self.bad();
                    }
                    self.export(n, l)?;
                }
            }
            self.semi()?;
            return Ok(Stmt::Empty);
        }
        let def = self.lx.atoms.get("default");
        if self.eat_kw(Kw::Default)? {
            let pos = self.lx.k.pos;
            let asy = self.is_kw(Kw::Async) && self.peek(|s| s.is_kw(Kw::Function) && !s.lx.k.nl)?;
            if asy || self.is_kw(Kw::Function) || self.is_kw(Kw::Class) {
                let named = if self.is_kw(Kw::Class) { self.peek(|s| matches!(s.lx.k.t, T::Id(_)) && !s.is_kw(Kw::Extends))? } else {
                    let k = self.lx.k.clone();
                    if asy {
                        self.next()?;
                    }
                    self.next()?;
                    self.eat("*")?;
                    let y = matches!(self.lx.k.t, T::Id(_));
                    self.lx.k = k;
                    y
                };
                if named {
                    let before = self.nvars();
                    let s = self.stmt(true)?;
                    let n = self.sc[0].s.vars[before].name.clone();
                    self.export(def, n)?;
                    return Ok(s);
                }
                let l = self.lx.atoms.get("*default*");
                self.export(def.clone(), l.clone())?;
                self.declare(&l, Dk::Let, u32::MAX)?;
                if self.is_kw(Kw::Class) {
                    let c = self.class(true)?;
                    return Ok(Stmt::Default(Expr::Class(c)));
                }
                if asy {
                    self.next()?;
                }
                self.next()?;
                let gen = self.eat("*")?;
                let mut f = self.func(Some(def), DECL | if asy { ASYNC } else { 0 } | if gen { GEN } else { 0 }, false, pos)?;
                // si dichiara come le altre: esiste da subito, sotto il nome interno
                f.fl |= DECL;
                self.sc[0].s.vars.iter_mut().filter(|d| d.name.same(&l)).for_each(|d| d.end = 0);
                f.name = Some(l);
                self.sc[0].s.fns.push(f);
                return Ok(Stmt::Empty);
            }
            let l = self.lx.atoms.get("*default*");
            self.export(def, l.clone())?;
            self.declare(&l, Dk::Let, u32::MAX)?;
            let e = self.assign()?;
            self.semi()?;
            return Ok(Stmt::Default(e));
        }
        let mark = self.nvars();
        let s = self.stmt(true)?;
        let mut names = Vec::new();
        match &s {
            Stmt::Var(_, v) => v.iter().for_each(|d| bound(&d.0, &mut names)),
            Stmt::Class(_) | Stmt::Empty if self.nvars() > mark => names.extend(self.sc[0].s.vars[mark..].iter().map(|d| d.name.clone())),
            _ => return self.bad(),
        }
        for n in names {
            self.export(n.clone(), n)?;
        }
        Ok(s)
    }

    // ── Espressioni ───────────────────────────────────────────────────────────────────────

    pub fn expr(&mut self) -> R<Expr> {
        let e = self.expr_or_target()?;
        if Self::cover(&e) { self.err("Invalid shorthand property initializer") } else { Ok(e) }
    }
    fn expr_or_target(&mut self) -> R<Expr> {
        let e = self.assign1()?;
        if !self.is(",") {
            return Ok(e);
        }
        let mut v = alloc::vec![e];
        while self.eat(",")? {
            let e = self.assign()?;
            self.add(&mut v, e)?;
        }
        Ok(Expr::Seq(v))
    }
    /// `{a = 1}` rimasto un oggetto: errore.
    fn cover(e: &Expr) -> bool {
        match e {
            Expr::Obj(v) => v.iter().any(|q| match q {
                Prop::Cover(..) => true,
                Prop::Kv(_, e) => Self::cover(e),
                _ => false,
            }),
            Expr::Arr(v) | Expr::Seq(v) => v.iter().any(Self::cover),
            Expr::Paren(e) | Expr::Spread(e) => Self::cover(e),
            _ => false,
        }
    }
    fn assign(&mut self) -> R<Expr> {
        let e = self.assign1()?;
        if matches!(e, Expr::Obj(_) | Expr::Arr(_)) && Self::cover(&e) { self.err("Invalid shorthand property initializer") } else { Ok(e) }
    }
    /// Un oggetto o un array possono ancora diventare un modello (`cover`).
    fn assign1(&mut self) -> R<Expr> {
        self.deeper()?;
        self.assign2()
    }
    fn assign2(&mut self) -> R<Expr> {
        let pos = self.lx.k.pos;
        match self.lx.kw() {
            Kw::Yield if self.cx & A_YIELD != 0 => return self.yield_expr(),
            Kw::Async => {
                let (arrow, nl) = self.peek(|s| (s.is("(") && s.is_arrow().unwrap_or(false) || (matches!(s.lx.k.t, T::Id(_)) && s.lx.kw() != Kw::Function && !matches!(s.lx.kw(), Kw::In | Kw::Of | Kw::Instanceof)) || (s.is_kw(Kw::Of) && s.peek(|s| s.is("=>")).unwrap_or(false)), s.lx.k.nl))?;
                if arrow && !nl {
                    self.next()?;
                    return self.arrow(ASYNC, pos);
                }
            }
            _ => {}
        }
        if self.is("(") && self.is_arrow()? {
            return self.arrow(0, pos);
        }
        let k = self.lx.k.clone();
        let e = self.cond()?;
        let T::P(x) = self.lx.k.t else { return Ok(e) };
        let e = if x == p("=") { self.undef(e) } else { e };
        if x == p("=>") {
            if let (Expr::Id(..), false) = (&e, self.lx.k.nl || self.paren == self.lx.k.end) {
                self.lx.k = k;
                return self.arrow(0, pos);
            }
            return self.bad();
        }
        self.assign_to(e, x)
    }
    #[inline(never)]
    fn arrow(&mut self, fl: u16, pos: u32) -> R<Expr> {
        Ok(Expr::Fn(self.func(None, ARROW | fl, false, pos)?))
    }
    /// `e = …`, `e += …`; se il segno `x` non assegna niente, `e` e basta.
    #[inline(never)]
    fn assign_to(&mut self, e: Expr, x: u32) -> R<Expr> {
        if x == p("=") {
            if matches!(e, Expr::Obj(_) | Expr::Arr(_)) && self.paren == self.lx.k.end {
                return self.err("Invalid destructuring assignment target");
            }
            // `(a) = function(){}` non dà il nome alla funzione
            let q = if matches!(e, Expr::Id(..)) && self.paren == self.lx.k.end { Pat::To(self.in_parens(e)?) } else { self.to_pat(e, false)? };
            self.next()?;
            let v = self.assign()?;
            return Ok(Expr::Asg(Box::new((q, v))));
        }
        let lop = if x == p("&&=") { Some(Lop::And) } else if x == p("||=") { Some(Lop::Or) } else if x == p("??=") { Some(Lop::Nil) } else { None };
        let op = [("+=", Bop::Add), ("-=", Bop::Sub), ("*=", Bop::Mul), ("/=", Bop::Div), ("%=", Bop::Mod), ("**=", Bop::Pow), ("<<=", Bop::Shl), (">>=", Bop::Shr), (">>>=", Bop::Ushr), ("&=", Bop::And), ("|=", Bop::Or), ("^=", Bop::Xor)]
            .iter().find(|(s, _)| x == p(s)).map(|x| x.1);
        if lop.is_none() && op.is_none() {
            return Ok(e);
        }
        let e = self.undef(e);
        let e = if matches!(e, Expr::Id(..)) && self.paren == self.lx.k.end { self.in_parens(e)? } else { e };
        self.simple_target(&e)?;
        if lop.is_some() && matches!(e, Expr::Call(_)) {
            return self.err("Invalid left-hand side in assignment");
        }
        self.wrote_to(&e);
        self.next()?;
        let v = self.assign()?;
        Ok(match (lop, op) {
            (Some(l), _) => Expr::AsgLogic(l, Box::new((e, v))),
            (_, Some(o)) => Expr::AsgOp(o, Box::new((e, v))),
            _ => e,
        })
    }
    /// `undefined` è una costante, ma da scrivere o da cancellare è un nome come gli altri.
    fn undef(&mut self, e: Expr) -> Expr {
        if let Expr::Undef = e { Expr::Id(self.lx.atoms.get("undefined"), self.lx.k.pos) } else { e }
    }
    fn in_parens(&mut self, e: Expr) -> R<Expr> {
        self.simple_target(&e)?;
        self.wrote_to(&e);
        Ok(Expr::Paren(Box::new(e)))
    }
    fn simple_target(&self, e: &Expr) -> R<()> {
        match e {
            Expr::Paren(e) if matches!(**e, Expr::Id(..)) => Ok(()),
            Expr::Id(n, _) if self.strict && matches!(word(n), Kw::Eval | Kw::Arguments) => self.err("Unexpected eval or arguments in strict mode"),
            Expr::Id(..) | Expr::Dot(..) | Expr::Idx(..) | Expr::Priv(..) | Expr::Super(_) => Ok(()),
            // `f() = 1`: errore quando si esegue, non qui (i siti vecchi lo hanno)
            Expr::Call(_) if !self.strict => Ok(()),
            _ => self.err("Invalid left-hand side in assignment"),
        }
    }
    /// Oggetto o array già letti come espressione: diventano un modello.
    /// Un'espressione come destinazione di un'assegnazione; `inner` = parte di una più grande.
    #[inline(never)]
    fn to_pat(&mut self, e: Expr, inner: bool) -> R<Pat> {
        // `f() = 1` si perdona, `[f()] = 1` no
        fn call(q: &Pat) -> bool {
            matches!(q, Pat::To(Expr::Call(_))) || matches!(q, Pat::To(Expr::Paren(e)) if matches!(**e, Expr::Call(_)))
        }
        let with_default = |me: &mut Self, e: Expr| -> R<(Pat, Option<Expr>)> {
            match e {
                Expr::Asg(b) if call(&b.0) => me.err("Invalid destructuring assignment target"),
                Expr::Asg(b) if !matches!(&b.0, Pat::To(Expr::Paren(e)) if !matches!(**e, Expr::Id(..))) => {
                    let (q, d) = *b;
                    Ok((q, Some(d)))
                }
                e => Ok((me.to_pat(e, true)?, None)),
            }
        };
        match self.undef(e) {
            Expr::Id(n, at) => {
                self.simple_target(&Expr::Id(n.clone(), at))?;
                self.wrote(&n);
                Ok(Pat::Id(n, at))
            }
            Expr::Arr(v) => {
                let (mut out, mut rest) = (Vec::new(), None);
                let n = v.len();
                for (i, x) in v.into_iter().enumerate() {
                    match x {
                        Expr::Hole => out.push(None),
                        Expr::Spread(e) if i + 1 == n => {
                            if matches!(*e, Expr::Asg(_)) {
                                return self.err("Invalid destructuring assignment target");
                            }
                            rest = Some(Box::new(self.to_pat(*e, true)?));
                        }
                        Expr::Spread(_) => return self.err("Rest element must be last element"),
                        x => out.push(Some(with_default(self, x)?)),
                    }
                }
                Ok(Pat::Arr(out, rest))
            }
            Expr::Obj(v) => {
                let (mut out, mut rest) = (Vec::new(), None);
                let n = v.len();
                for (i, x) in v.into_iter().enumerate() {
                    match x {
                        Prop::Cover(s, at, d) => {
                            self.simple_target(&Expr::Id(s.clone(), at))?;
                            self.wrote(&s);
                            out.push((PKey::Name(s.clone()), Pat::Id(s, at), Some(d)));
                        }
                        Prop::Kv(k, e) => {
                            let (q, d) = with_default(self, e)?;
                            out.push((k, q, d));
                        }
                        Prop::Proto(e) => {
                            let (q, d) = with_default(self, e)?;
                            out.push((PKey::Name("__proto__".into()), q, d));
                        }
                        Prop::Spread(e) if i + 1 == n && !matches!(e, Expr::Obj(_) | Expr::Arr(_) | Expr::Asg(_)) => rest = Some(Box::new(self.to_pat(e, true)?)),
                        _ => return self.err("Invalid destructuring assignment target"),
                    }
                }
                Ok(Pat::Obj(out, rest))
            }
            e => {
                self.simple_target(&e)?;
                self.wrote_to(&e);
                let q = Pat::To(e);
                if inner && call(&q) { self.err("Invalid destructuring assignment target") } else { Ok(q) }
            }
        }
    }

    #[inline(never)]
    fn yield_expr(&mut self) -> R<Expr> {
        if self.cx & A_PARAMS != 0 {
            return self.err("Yield expression not allowed in formal parameter");
        }
        self.next()?;
        let end = self.lx.k.nl || matches!(self.lx.k.t, T::Eof) || [")", "]", "}", ",", ";", ":"].iter().any(|s| self.is(s)) || self.is_kw(Kw::In) || self.is_kw(Kw::Of);
        if !self.lx.k.nl && self.eat("*")? {
            return Ok(Expr::Yield(Some(Box::new(self.assign()?)), true));
        }
        Ok(Expr::Yield(if end { None } else { Some(Box::new(self.assign()?)) }, false))
    }

    /// La `(` corrente apre i parametri di una freccia? Guarda fino alla `)` che la chiude (una volta sola per testo).
    fn is_arrow(&mut self) -> R<bool> {
        let at = self.lx.k.pos;
        if at < self.scanned {
            return Ok(self.arrows.binary_search_by_key(&at, |x| x.0).is_ok_and(|i| self.arrows[i].1));
        }
        let k = self.lx.k.clone();
        // parentesi aperte: posizione, o MAX per un'espressione dentro un template
        let mut st: Vec<(u8, u32)> = Vec::new();
        let mut before = T::P(p("("));
        self.arrows.clear();
        loop {
            match &self.lx.k.t {
                T::Eof => break,
                T::P(x) => {
                    let x = *x;
                    if x == p("(") || x == p("[") || x == p("{") {
                        self.add(&mut st, (x as u8, self.lx.k.pos))?;
                    } else if x == p("}") && st.last().is_some_and(|s| s.0 == b'`') {
                        if self.lx.tpl_next().is_err() {
                            break;
                        }
                        if matches!(self.lx.k.t, T::Tpl(_, _, true)) {
                            st.pop();
                        }
                    } else if x == p(")") || x == p("]") || x == p("}") {
                        let Some((o, pos)) = st.pop() else { break };
                        before = T::P(x);
                        if self.next().is_err() {
                            break;
                        }
                        if o == b'(' {
                            let (mut v, x) = (core::mem::take(&mut self.arrows), (pos, self.is("=>")));
                            self.add(&mut v, x)?;
                            self.arrows = v;
                        }
                        if st.is_empty() {
                            break;
                        }
                        continue;
                    } else if (x == p("/") || x == p("/=")) && Self::regex_ok(&before) && self.lx.regex().is_err() {
                        break;
                    }
                }
                T::Tpl(_, _, false) => self.add(&mut st, (b'`', 0))?,
                _ => {}
            }
            before = self.lx.k.t.clone();
            if self.next().is_err() {
                break;
            }
        }
        self.scanned = self.lx.k.pos.max(at + 1);
        self.lx.k = k;
        self.arrows.sort_unstable();
        Ok(self.arrows.first().is_some_and(|a| a.0 == at && a.1))
    }
    /// Dopo questo simbolo una `/` apre un'espressione regolare (approssimato: serve solo a cercare la `)`).
    fn regex_ok(t: &T) -> bool {
        match t {
            T::P(x) => *x != p(")") && *x != p("]") && *x != p("}") && *x != p("++") && *x != p("--"),
            T::Tpl(_, _, end) => !end,
            T::Id(s) => matches!(word(s), Kw::Return | Kw::Typeof | Kw::Instanceof | Kw::In | Kw::Of | Kw::New | Kw::Delete | Kw::Void | Kw::Throw | Kw::Case | Kw::Do | Kw::Else | Kw::Yield | Kw::Await),
            _ => false,
        }
    }

    fn cond(&mut self) -> R<Expr> {
        let c = self.bin(0)?;
        if !self.is("?") {
            return Ok(c);
        }
        let (mut v, mut c) = (Vec::new(), c);
        loop {
            self.next()?;
            let n = core::mem::replace(&mut self.no_in, false);
            let a = self.assign()?;
            self.no_in = n;
            self.want(":")?;
            self.add(&mut v, (c, a))?;
            // l'ultimo ramo è un'espressione intera; se è un altro `?` si continua in piano
            if (self.is("(") && self.is_arrow()?) || matches!(self.lx.kw(), Kw::Async | Kw::Yield) {
                return Ok(Expr::Cond(v, Box::new(self.assign()?)));
            }
            let k = self.lx.k.clone();
            c = self.bin(0)?;
            if !self.is("?") {
                if ["=", "=>", "+=", "-=", "*=", "/=", "%=", "**=", "<<=", ">>=", ">>>=", "&=", "|=", "^=", "&&=", "||=", "??="].iter().any(|s| self.is(s)) {
                    self.lx.k = k;
                    c = self.assign()?;
                }
                return Ok(Expr::Cond(v, Box::new(c)));
            }
        }
    }

    fn binop(&self) -> Option<(Result<Bop, Lop>, u8)> {
        const T1: &[(u32, Bop, u8)] = &[
            (p("+"), Bop::Add, 10), (p("-"), Bop::Sub, 10), (p("*"), Bop::Mul, 11), (p("/"), Bop::Div, 11), (p("%"), Bop::Mod, 11), (p("**"), Bop::Pow, 12), (p("&"), Bop::And, 6), (p("|"), Bop::Or, 4),
            (p("^"), Bop::Xor, 5), (p("<<"), Bop::Shl, 9), (p(">>"), Bop::Shr, 9), (p(">>>"), Bop::Ushr, 9), (p("<"), Bop::Lt, 8), (p("<="), Bop::Le, 8), (p(">"), Bop::Gt, 8), (p(">="), Bop::Ge, 8),
            (p("=="), Bop::Eq, 7), (p("!="), Bop::Ne, 7), (p("==="), Bop::Seq, 7), (p("!=="), Bop::Sne, 7),
        ];
        match &self.lx.k.t {
            T::P(x) => match *x {
                x if x == p("&&") => Some((Err(Lop::And), 3)),
                x if x == p("||") => Some((Err(Lop::Or), 2)),
                x if x == p("??") => Some((Err(Lop::Nil), 1)),
                x if x == p(")") || x == p(",") || x == p(";") || x == p("}") => None,
                x => T1.iter().find(|t| t.0 == x).map(|t| (Ok(t.1), t.2)),
            },
            T::Id(_) => match self.lx.kw() {
                Kw::Instanceof => Some((Ok(Bop::InstOf), 8)),
                Kw::In if !self.no_in => Some((Ok(Bop::In), 8)),
                _ => None,
            },
            _ => None,
        }
    }
    #[inline(never)]
    fn bin(&mut self, min: u8) -> R<Expr> {
        let start = self.lx.k.pos;
        let mut l = if let T::Priv(n) = &self.lx.k.t {
            let n = n.clone();
            self.next()?;
            if !self.is_kw(Kw::In) || self.no_in || min >= 8 {
                return self.bad();
            }
            self.next()?;
            self.refer(&n);
            Expr::PrivIn(n, Box::new(self.bin(8)?))
        } else {
            self.unary()?
        };
        while let Some((op, pr)) = self.binop().filter(|o| o.1 > min) {
            let was = self.paren == self.lx.k.end;
            if op == Ok(Bop::Pow) && matches!(l, Expr::Un(..) | Expr::Await(_)) && !was && !matches!(self.lx.s.as_bytes()[start as usize], b'(') {
                return self.err("Unary operator used immediately before exponentiation expression. Parenthesis must be used to disambiguate operator precedence");
            }
            self.next()?;
            self.deeper()?;
            let r = self.bin(if op == Ok(Bop::Pow) { pr - 1 } else { pr })?;
            l = match op {
                Ok(op) => match l {
                    Expr::Bin(mut b) if !was => {
                        self.add(&mut b.1, (op, r))?;
                        Expr::Bin(b)
                    }
                    l => Expr::Bin(Box::new((l, alloc::vec![(op, r)]))),
                },
                Err(op) => {
                    let mixed = |e: &Expr, par: bool| !par && matches!(e, Expr::Logic(o, _) if (*o == Lop::Nil) != (op == Lop::Nil));
                    if mixed(&l, was) || mixed(&r, self.paren == self.lx.k.end) {
                        return self.bad();
                    }
                    match l {
                        Expr::Logic(o, mut v) if o == op => {
                            self.add(&mut v, r)?;
                            Expr::Logic(o, v)
                        }
                        l => Expr::Logic(op, alloc::vec![l, r]),
                    }
                }
            };
        }
        Ok(l)
    }

    #[inline(never)]
    fn unary(&mut self) -> R<Expr> {
        let op = match &self.lx.k.t {
            T::P(x) => match *x {
                x if x == p("!") => Some(Uop::Not),
                x if x == p("-") => Some(Uop::Neg),
                x if x == p("+") => Some(Uop::Plus),
                x if x == p("~") => Some(Uop::BitNot),
                x if x == p("++") || x == p("--") => {
                    self.next()?;
                    let e = self.nested(Self::unary)?;
                    let e = self.undef(e);
                    self.simple_target(&e).map_err(|_| "Invalid left-hand side expression in prefix operation".to_string())?;
                    self.wrote_to(&e);
                    return Ok(Expr::Upd(true, if x == p("++") { 1 } else { -1 }, Box::new(e)));
                }
                _ => None,
            },
            T::Id(_) => match self.lx.kw() {
                Kw::Typeof => Some(Uop::Typeof),
                Kw::Void => Some(Uop::Void),
                Kw::Delete => Some(Uop::Delete),
                Kw::Await if self.cx & A_AWAIT != 0 => {
                    if self.cx & A_PARAMS != 0 {
                        return self.err("Illegal await-expression in formal parameters of async function");
                    }
                    self.mark_await();
                    self.next()?;
                    return Ok(Expr::Await(Box::new(self.nested(Self::unary)?)));
                }
                _ => None,
            },
            _ => None,
        };
        let Some(op) = op else {
            let e = self.lhs()?;
            if (self.is("++") || self.is("--")) && !self.lx.k.nl {
                let e = self.undef(e);
                self.simple_target(&e).map_err(|_| "Invalid left-hand side expression in postfix operation".to_string())?;
                self.wrote_to(&e);
                let d = if self.is("++") { 1 } else { -1 };
                self.next()?;
                return Ok(Expr::Upd(false, d, Box::new(e)));
            }
            return Ok(e);
        };
        self.next()?;
        self.hot = self.lx.k.pos;
        let mut e = self.nested(Self::unary)?;
        if op == Uop::Delete {
            e = self.undef(e);
            let mut x = &e;
            while let Expr::Chain(c) | Expr::Paren(c) = x {
                x = c;
            }
            if matches!(x, Expr::Priv(..)) || (self.strict && matches!(x, Expr::Id(..))) {
                return self.err("Delete of an unqualified identifier in strict mode.");
            }
            self.wrote_to(&e);
        }
        Ok(match (op, e) {
            (Uop::Neg, Expr::Num(n)) => Expr::Un(Uop::Neg, Box::new(Expr::Num(n))),
            (_, e) => Expr::Un(op, Box::new(e)),
        })
    }
    fn nested(&mut self, f: impl FnOnce(&mut Self) -> R<Expr>) -> R<Expr> {
        self.deeper()?;
        f(self)
    }

    /// Argomenti dopo la `(` corrente.
    #[inline(never)]
    fn args(&mut self) -> R<Vec<Expr>> {
        self.next()?;
        let n = core::mem::replace(&mut self.no_in, false);
        let mut v = Vec::new();
        while !self.is(")") {
            let e = if self.eat("...")? { Expr::Spread(Box::new(self.assign()?)) } else { self.assign()? };
            self.add(&mut v, e)?;
            if !self.is(")") && !self.eat(",")? {
                return self.err("missing ) after argument list");
            }
        }
        self.next()?;
        self.no_in = n;
        Ok(v)
    }

    fn lhs(&mut self) -> R<Expr> {
        let start = self.lx.k.pos;
        let e = match self.lx.kw() {
            Kw::New => self.new_expr()?,
            Kw::Super => self.super_expr(start)?,
            Kw::Import => self.import_expr()?,
            _ => self.primary()?,
        };
        self.tail(e, start, true)
    }

    #[inline(never)]
    fn super_expr(&mut self, start: u32) -> R<Expr> {
        self.next()?;
        let home = self.lx.atoms.get("%home");
        let this = self.this.clone();
        Ok(if self.is("(") {
            if self.cx & A_SUPERCALL == 0 {
                return self.err("'super' keyword unexpected here");
            }
            let (f, nt) = (self.lx.atoms.get("%fn"), self.lx.atoms.get("new.target"));
            [&f, &nt, &this].iter().for_each(|n| self.refer(n));
            Expr::SuperCall(self.args()?, start)
        } else {
            if self.cx & A_SUPER == 0 {
                return self.err("'super' keyword unexpected here");
            }
            self.refer(&home);
            self.refer(&this);
            if self.eat(".")? {
                let T::Id(n) = &self.lx.k.t else { return self.bad() };
                let n = n.clone();
                self.next()?;
                Expr::Super(Box::new(PKey::Name(n)))
            } else if self.eat("[")? {
                let i = self.expr()?;
                self.want("]")?;
                Expr::Super(Box::new(PKey::Comp(i)))
            } else {
                return self.bad();
            }
        })
    }
    #[inline(never)]
    fn import_expr(&mut self) -> R<Expr> {
        self.next()?;
        Ok(if self.eat(".")? {
            if !matches!(&self.lx.k.t, T::Id(n) if n.as_str() == "meta") || !self.lx.module || self.lx.k.esc {
                return self.err("Cannot use 'import.meta' outside a module");
            }
            self.next()?;
            Expr::Meta
        } else if self.is("(") {
            let mut a = self.args()?;
            if a.is_empty() || a.len() > 2 || a.iter().any(|x| matches!(x, Expr::Spread(_))) {
                return self.bad();
            }
            {
                let opts = if a.len() > 1 { a.pop() } else { None };
                Expr::Import(Box::new((a.swap_remove(0), opts)))
            }
        } else {
            return self.bad();
        })
    }

    #[inline(never)]
    fn new_expr(&mut self) -> R<Expr> {
        let start = self.lx.k.pos;
        self.next()?;
        if self.eat(".")? {
            if !matches!(&self.lx.k.t, T::Id(n) if n.as_str() == "target") || self.cx & A_NT == 0 || self.lx.k.esc {
                return self.bad();
            }
            self.next()?;
            let n = self.lx.atoms.get("new.target");
            self.refer(&n);
            return Ok(Expr::NewTarget);
        }
        let at = self.lx.k.pos;
        if self.is_kw(Kw::Import) && !self.peek(|s| s.is("."))? {
            return self.err("Cannot use new with import");
        }
        let f = if self.is_kw(Kw::New) { self.nested(Self::new_expr)? } else if matches!(self.lx.kw(), Kw::Super | Kw::Import) { self.nested(|s| {
            // `new super.x()`, `new import.meta.x()`
            let k = s.lx.kw();
            s.next()?;
            if k == Kw::Import {
                s.want(".")?;
                s.next()?;
                return Ok(Expr::Meta);
            }
            if s.cx & A_SUPER == 0 {
                return s.bad();
            }
            let (h, t) = (s.lx.atoms.get("%home"), s.this.clone());
            s.refer(&h);
            s.refer(&t);
            s.want(".")?;
            let PKey::Name(n) = s.key()? else { return s.bad() };
            Ok(Expr::Super(Box::new(PKey::Name(n))))
        })? } else { self.primary()? };
        let f = self.tail(f, at, false)?;
        let end = self.lx.k.end;
        let args = if self.is("(") { self.args()? } else { Vec::new() };
        let _ = start;
        Ok(Expr::New(Box::new(Call { f, args, at: (at, end), opt: false })))
    }

    #[inline(never)]
    fn tail(&mut self, e: Expr, start: u32, calls: bool) -> R<Expr> {
        let (mut e, mut chain, mut links) = (e, false, 0);
        loop {
            // la catena è un albero profondo quanto è lunga
            links += 1;
            if links > 2000 {
                return self.err("Maximum call stack size exceeded");
            }
            let end = self.lx.k.end;
            match &self.lx.k.t {
                T::P(x) if *x == p(".") || (*x == p("?.") && calls) => {
                    let opt = *x == p("?.");
                    chain |= opt;
                    self.next()?;
                    if opt && self.is("(") {
                        let args = self.args()?;
                        e = Expr::Call(Box::new(Call { f: e, args, at: (start, end), opt }));
                        continue;
                    }
                    if opt && self.eat("[")? {
                        let i = self.in_brackets()?;
                        e = Expr::Idx(Box::new((e, i)), end, opt);
                        continue;
                    }
                    let at = self.lx.k.pos;
                    match &self.lx.k.t {
                        T::Id(n) => e = Expr::Dot(Box::new(e), n.clone(), at, opt),
                        T::Priv(n) => {
                            let n = n.clone();
                            self.refer(&n);
                            e = Expr::Priv(Box::new(e), n, at, opt);
                        }
                        T::Tpl(..) if opt => return self.err("Invalid tagged template on optional chain"),
                        _ => return self.bad(),
                    }
                    self.next()?;
                }
                T::P(x) if *x == p("?.") => return self.err("Invalid optional chain from new expression"),
                T::P(x) if *x == p("[") => {
                    self.next()?;
                    let i = self.in_brackets()?;
                    e = match i {
                        // `a["b"]` è `a.b`
                        Expr::Str(s) if super::value::Text::idx(&self.lx.atoms.of(&s)) == NO_IDX => Expr::Dot(Box::new(e), self.lx.atoms.of(&s), end, false),
                        i => Expr::Idx(Box::new((e, i)), end, false),
                    };
                }
                T::P(x) if *x == p("(") && calls => {
                    if let Expr::Id(n, _) = &e {
                        if word(n) == Kw::Eval {
                            // può leggere qualunque variabile: vanno tutte negli ambienti
                            self.sc.iter_mut().for_each(|s| s.s.eval = true);
                            if let Some(s) = self.sc.iter_mut().rfind(|s| s.vars) {
                                s.ev = true;
                            }
                            let this = self.this.clone();
                            self.refer(&this);
                        }
                    }
                    let args = self.args()?;
                    // `f.apply(x, arguments)`, `[].slice.call(arguments)`: lo leggono e basta
                    if let Expr::Dot(o, n, ..) = &e {
                        let first = n.as_str() == "call" && matches!(&**o, Expr::Dot(_, m, ..) if READERS.contains(&m.as_str()));
                        let at = if n.as_str() == "apply" { 1 } else if first || n.as_str() == "from" { 0 } else { usize::MAX };
                        if let Some(a) = args.get(at) {
                            self.leak(a, -1);
                        }
                    }
                    e = Expr::Call(Box::new(Call { f: e, args, at: (start, end), opt: false }));
                }
                T::Tpl(..) => {
                    if chain {
                        return self.err("Invalid tagged template on optional chain");
                    }
                    let (c, r, v) = self.template(true)?;
                    e = Expr::Tag(Box::new((e, c, r, v, start)));
                }
                _ => break,
            }
        }
        Ok(if chain { Expr::Chain(Box::new(e)) } else { e })
    }
    fn in_brackets(&mut self) -> R<Expr> {
        let n = core::mem::replace(&mut self.no_in, false);
        let i = self.expr()?;
        self.no_in = n;
        self.want("]")?;
        Ok(i)
    }

    #[allow(clippy::type_complexity)]
    #[inline(never)]
    fn template(&mut self, tag: bool) -> R<(Vec<Option<Str>>, Vec<Str>, Vec<Expr>)> {
        let (mut c, mut r, mut v) = (Vec::new(), Vec::new(), Vec::new());
        let n = core::mem::replace(&mut self.no_in, false);
        loop {
            let T::Tpl(cooked, raw, end) = &self.lx.k.t else { return self.bad() };
            if cooked.is_none() && !tag {
                return self.err("Invalid escape sequence in template");
            }
            let end = *end;
            self.lim.add(&mut c, cooked.clone())?;
            self.lim.add(&mut r, raw.clone())?;
            self.next()?;
            if end {
                self.no_in = n;
                return Ok((c, r, v));
            }
            self.lim.add(&mut v, self.expr()?)?;
            if !self.is("}") {
                return self.bad();
            }
            self.lx.tpl_next()?;
        }
    }

    #[inline(never)]
    fn text(&mut self) -> R<Expr> {
        let (c, _, v) = self.template(false)?;
        Ok(Expr::Tpl(c.into_iter().flatten().collect(), v))
    }
    #[inline(never)]
    fn regex(&mut self) -> R<Expr> {
        self.lx.regex()?;
        let T::Re(s, f) = &self.lx.k.t else { return self.bad() };
        let r = Regex::new(s.as_str(), f.as_str(), self.lim)?;
        self.next()?;
        Ok(Expr::Re(Rc::new(r)))
    }

    fn primary(&mut self) -> R<Expr> {
        let pos = self.lx.k.pos;
        let e = match &self.lx.k.t {
            T::Num(n) => Expr::Num(*n),
            T::Str(s) => Expr::Str(s.clone()),
            T::Big(s) => Expr::Big(s.clone()),
            T::Tpl(..) => return self.text(),
            T::Id(_) => return self.word_expr(pos),
            T::P(x) => {
                let x = *x;
                if x == p("(") {
                    self.next()?;
                    self.hot = self.lx.k.pos;
                    let n = core::mem::replace(&mut self.no_in, false);
                    let e = self.expr()?;
                    self.no_in = n;
                    self.want(")")?;
                    self.paren = self.lx.k.end;
                    return Ok(match e {
                        Expr::Obj(_) | Expr::Arr(_) | Expr::Asg(_) => Expr::Paren(Box::new(e)),
                        e => e,
                    });
                }
                if x == p("[") {
                    return self.array();
                }
                if x == p("{") {
                    return self.object();
                }
                if x == p("/") || x == p("/=") {
                    return self.regex();
                }
                return self.bad();
            }
            _ => return self.bad(),
        };
        if self.lx.k.octal && self.strict {
            return self.err("Octal literals and octal escape sequences are not allowed in strict mode.");
        }
        self.next()?;
        Ok(e)
    }

    #[inline(never)]
    fn word_expr(&mut self, pos: u32) -> R<Expr> {
        let e = match self.lx.kw() {
            Kw::This => {
                let t = self.this.clone();
                self.refer(&t);
                Expr::This(pos)
            }
            Kw::Null => Expr::Null,
            Kw::True => Expr::Bool(true),
            Kw::False => Expr::Bool(false),
            Kw::Function => {
                self.next()?;
                return self.fn_expr(0, pos);
            }
            Kw::Async if self.peek(|s| s.is_kw(Kw::Function) && !s.lx.k.nl)? => {
                self.next()?;
                self.next()?;
                return self.fn_expr(ASYNC, pos);
            }
            Kw::Class => return Ok(Expr::Class(self.class(false)?)),
            _ => {
                let (n, at) = self.name()?;
                if word(&n) == Kw::Arguments && self.cx & A_NOARGS != 0 {
                    return self.err("'arguments' is not allowed in class field initializer or static initialization block");
                }
                self.refer(&n);
                if word(&n) == Kw::Arguments && !(self.is("[") || self.is(".")) {
                    self.leak(&Expr::Id(n.clone(), at), 1);
                }
                return Ok(if n.as_str() == "undefined" && !self.sc.iter().any(|s| s.s.map.find(&n).is_some()) { Expr::Undef } else { Expr::Id(n, at) });
            }
        };
        self.next()?;
        Ok(e)
    }
    #[inline(never)]
    fn fn_expr(&mut self, fl: u16, pos: u32) -> R<Expr> {
        let fl = fl | if self.eat("*")? { GEN } else { 0 };
        let mut name = None;
        if matches!(self.lx.k.t, T::Id(_)) {
            // il nome è dentro la funzione: valgono le sue regole per `yield` e `await`
            let old = self.cx;
            self.cx = if fl & ASYNC != 0 { A_AWAIT } else { 0 } | if fl & GEN != 0 { A_YIELD } else { 0 };
            name = Some(self.name()?.0);
            self.cx = old;
        }
        Ok(Expr::Fn(self.func(name, fl, true, pos)?))
    }

    #[inline(never)]
    fn array(&mut self) -> R<Expr> {
        self.next()?;
        let n = core::mem::replace(&mut self.no_in, false);
        let mut v = Vec::new();
        while !self.is("]") {
            if self.eat(",")? {
                self.add(&mut v, Expr::Hole)?;
                continue;
            }
            let e = if self.eat("...")? { Expr::Spread(Box::new(self.assign1()?)) } else { self.assign1()? };
            self.add(&mut v, e)?;
            if !self.is("]") {
                self.want(",")?;
                if let (true, Some(Expr::Spread(e))) = (self.is("]"), v.last_mut()) {
                    // `[...a,] = b` non è un modello valido: una sequenza non si può assegnare
                    **e = Expr::Seq(alloc::vec![core::mem::replace(&mut **e, Expr::Hole)]);
                }
            }
        }
        self.next()?;
        self.no_in = n;
        Ok(Expr::Arr(v))
    }

    #[inline(never)]
    fn object(&mut self) -> R<Expr> {
        self.next()?;
        let no_in = core::mem::replace(&mut self.no_in, false);
        let (mut v, mut proto) = (Vec::new(), 0);
        while !self.is("}") {
            if self.eat("...")? {
                let e = self.assign1()?;
                self.lim.add(&mut v, Prop::Spread(if self.is(",") { Expr::Seq(alloc::vec![e]) } else { e }))?;
            } else {
                let start = self.lx.k.pos;
                let (mut fl, mut kind) = (METHOD, M_FN);
                let end_of_name = |s: &Self| s.is("(") || s.is(":") || s.is(",") || s.is("}") || s.is("=");
                if self.is_kw(Kw::Async) && !self.peek(|s| end_of_name(s) || s.lx.k.nl)? {
                    self.next()?;
                    fl |= ASYNC;
                }
                if self.eat("*")? {
                    fl |= GEN;
                }
                let k = self.lx.kw();
                if fl == METHOD && matches!(k, Kw::Get | Kw::Set) && !self.peek(|s| end_of_name(s))? {
                    self.next()?;
                    kind = if k == Kw::Get { M_GET } else { M_SET };
                }
                let tok = self.lx.k.clone();
                let key = self.key()?;
                if let PKey::Priv(_) = key {
                    return self.bad();
                }
                if self.is("(") {
                    let f = self.method(&key, fl, kind, start)?;
                    self.lim.add(&mut v, Prop::Fn(key, kind, f))?;
                } else if fl != METHOD || kind != M_FN {
                    return self.bad();
                } else if self.eat(":")? {
                    let e = self.assign1()?;
                    match &key {
                        PKey::Name(n) if n.as_str() == "__proto__" => {
                            proto += 1;
                            self.lim.add(&mut v, Prop::Proto(e))?;
                        }
                        _ => self.add(&mut v, Prop::Kv(key, e))?,
                    }
                } else {
                    // `{a}` o `{a = 1}`: il nome è anche un'espressione
                    let after = core::mem::replace(&mut self.lx.k, tok);
                    let (n, at) = self.name()?;
                    self.lx.k = after;
                    if word(&n) == Kw::Arguments && self.cx & A_NOARGS != 0 {
                        return self.bad();
                    }
                    self.refer(&n);
                    if self.eat("=")? {
                        self.lim.add(&mut v, Prop::Cover(n, at, self.assign()?))?;
                    } else {
                        self.lim.add(&mut v, Prop::Kv(key, Expr::Id(n, at)))?;
                    }
                }
            }
            if !self.is("}") {
                self.want(",")?;
            }
        }
        self.next()?;
        if proto > 1 && !self.is("=") {
            return self.err("Duplicate __proto__ fields are not allowed in object literals");
        }
        self.no_in = no_in;
        Ok(Expr::Obj(v))
    }
}
