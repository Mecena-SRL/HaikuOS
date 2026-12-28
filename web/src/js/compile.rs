//! Dall'albero al codice a registri. Una variabile usata solo dalla sua funzione è un registro; quelle prese
//! da funzioni annidate stanno in ambienti (`Kind::Env`), uno per ambito, così ogni giro di ciclo ha i suoi.
use super::parse::*;
use super::value::{Atoms, Props, Str, Value};
use super::vm::{Code, Fun, Handler, Op, Site, Source, ODD_ARGS, REG_ARGS};
use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::{Cell, OnceCell};
use core::iter::successors;

type R<X> = Result<X, String>;
/// Bit che distingue una costante da un registro nel secondo operando.
pub const KON: u16 = 0x8000;
const LARGE: &str = "function too large";

#[derive(Clone, Copy, PartialEq)]
enum Loc {
    Reg(u16),
    Env(u16),
    Imp(u16),
    Glob,
}

#[derive(Clone, Copy)]
struct Var {
    loc: Loc,
    kind: Dk,
    end: u32,
    /// Letta forse prima di esserlo.
    early: bool,
}

/// Un ambito aperto.
#[derive(Default)]
struct Sc {
    vars: Vec<Var>,
    map: Props,
    env: u16,
    /// Quanti posti dell'ambiente partono da `undefined` (gli altri da «non inizializzata»).
    undef: u16,
    jumpy: bool,
    with: bool,
    /// Le `var` si fermano qui: 1 = funzione, 2 = programma (globali).
    top: u8,
    /// Variabile con l'oggetto delle `var` nate da un `eval`; true = da quello dei parametri.
    vo: Option<(usize, bool)>,
    /// Com'è per chi si compila dopo.
    kept: Option<Rc<Around>>,
}

/// Un ambito, e quelli intorno, per il codice che si compila dopo (le funzioni alla prima chiamata, un `eval`):
/// solo le variabili che stanno in un ambiente o in un altro modulo.
#[derive(Default)]
pub struct Around {
    s: Sc,
    up: Option<Rc<Around>>,
    /// È l'ultimo di una funzione: dove lei comincia e se esiste da subito.
    fun: Option<(u32, bool)>,
    /// I bit della funzione vera più vicina.
    fl: u16,
    /// Qui `this` può non esserci ancora: c'è intorno il costruttore di una classe derivata.
    derived: bool,
}
impl Around {
    pub fn outward(&self) -> impl Iterator<Item = &Around> {
        successors(Some(self), |x| x.up.as_deref())
    }
    /// Ha un ambiente suo.
    pub fn env(&self) -> bool {
        self.s.env > 0
    }
    /// Le variabili e il loro posto nell'ambiente.
    pub fn names(&self) -> impl Iterator<Item = (&Str, u16)> {
        self.s.map.iter().filter_map(|(n, p)| match p.v {
            Value::Int(i) => if let Loc::Env(j) = self.s.vars[i as usize].loc { Some((n, j)) } else { None },
            _ => None,
        })
    }
}
fn derived(fl: u16) -> bool {
    fl & (DERIVED | CLASS) == DERIVED | CLASS
}

/// Dove vive una `var`.
enum At {
    Glob,
    Slot(Loc, u16),
    /// Nell'oggetto che sta in questa variabile.
    Obj(Loc, u16),
    /// Il nome è già di una `let` (o di un parametro ancora da leggere).
    Taken,
}

/// Dove può arrivare un salto, dal più esterno.
enum Tgt {
    Jump { labels: Vec<Str>, brk: Vec<usize>, cont: Option<Vec<usize>>, env: u16, plain: bool },
    /// `finally`: registri (tipo, valore), salti verso il blocco, uscite da smistare dopo.
    Fin { r: u16, into: Vec<usize>, outs: Vec<(usize, bool)>, ret: bool, env: u16 },
    /// Iteratore da chiudere uscendo.
    Iter { b: u16, aw: bool },
}

/// Funzione in compilazione.
struct Fc {
    c: Code,
    free: u16,
    /// I registri sotto questo sono variabili.
    base: u16,
    raw: Option<u16>,
    sc: Vec<Sc>,
    tg: Vec<Tgt>,
    /// Codice già fuori dal bersaglio (e da quelli dentro) da cui sta uscendo: bersaglio, da, a.
    gaps: Vec<(usize, u32, u32)>,
    /// Ambienti aperti qui.
    envs: u16,
    /// Salti di `?.` da chiudere.
    chains: Vec<Vec<usize>>,
    /// Registro del valore del programma (`eval`, script).
    cv: Option<u16>,
    labels: Vec<Str>,
    pos: u32,
    hoisted: bool,
    global: bool,
    /// `eval` non strict: le sue `var` sono di chi lo chiama.
    out: bool,
}

pub struct Compiler<'a> {
    fs: Vec<Fc>,
    atoms: &'a mut Atoms,
    src: Rc<Source>,
    /// Gli ambiti intorno a `fs[0]`.
    outer: Option<Rc<Around>>,
    /// Funzioni di un blocco che non diventano `var`: il nome è già preso.
    skip: Vec<Str>,
    lim: Limit,
}

enum Place {
    Var(Str, u32),
    /// Nome già cercato negli oggetti in mezzo: nel registro c'è quello che lo ha, o `undefined`.
    Ref(Str, u32, u16),
    F(u16, Str),
    E(u16, u16),
    P(u16, u16),
    /// [dove si cerca, chiave, this]
    S(u16),
}

/// Come si scrive un nome: inizializzazione di una dichiarazione o assegnamento.
#[derive(Clone, Copy, PartialEq)]
enum To {
    Init,
    Set,
}

fn lexical(k: Dk) -> bool {
    k as u8 >= Dk::Let as u8
}

/// `e` assegna la variabile `n`?
fn writes(e: &Expr, n: &Str) -> bool {
    let any = |v: &[Expr]| v.iter().any(|x| writes(x, n));
    let key = |k: &PKey| matches!(k, PKey::Comp(e) if writes(e, n));
    fn pat(p: &Pat, n: &Str) -> bool {
        match p {
            Pat::Id(m, _) => m.same(n),
            Pat::To(e) => writes(e, n),
            _ => true,
        }
    }
    match e {
        Expr::Num(_) | Expr::Str(_) | Expr::Big(_) | Expr::Bool(_) | Expr::Null | Expr::Undef | Expr::Re(_) | Expr::Id(..) | Expr::This(_) | Expr::NewTarget | Expr::Meta | Expr::Hole | Expr::Fn(_) => false,
        Expr::Tpl(_, v) | Expr::Arr(v) | Expr::Logic(_, v) | Expr::Seq(v) | Expr::SuperCall(v, _) => any(v),
        Expr::Tag(t) => writes(&t.0, n) || any(&t.3),
        Expr::Obj(v) => v.iter().any(|p| match p {
            Prop::Kv(k, e) => key(k) || writes(e, n),
            Prop::Cover(_, _, e) | Prop::Spread(e) | Prop::Proto(e) => writes(e, n),
            Prop::Fn(k, ..) => key(k),
        }),
        Expr::Class(_) => true,
        Expr::Un(_, e) | Expr::Dot(e, ..) | Expr::Priv(e, ..) | Expr::PrivIn(_, e) | Expr::Chain(e) | Expr::Spread(e) | Expr::Await(e) | Expr::Paren(e) => writes(e, n),
        Expr::Import(b) => writes(&b.0, n) || b.1.as_ref().is_some_and(|e| writes(e, n)),
        Expr::Upd(_, _, e) => matches!(&**e, Expr::Id(m, _) if m.same(n)) || writes(e, n),
        Expr::Bin(b) => writes(&b.0, n) || b.1.iter().any(|x| writes(&x.1, n)),
        Expr::Asg(b) => pat(&b.0, n) || writes(&b.1, n),
        Expr::AsgOp(_, b) | Expr::AsgLogic(_, b) => matches!(&b.0, Expr::Id(m, _) if m.same(n)) || writes(&b.0, n) || writes(&b.1, n),
        Expr::Cond(v, e) => v.iter().any(|(a, b)| writes(a, n) || writes(b, n)) || writes(e, n),
        Expr::Call(c) | Expr::New(c) => writes(&c.f, n) || any(&c.args),
        Expr::Idx(b, ..) => writes(&b.0, n) || writes(&b.1, n),
        Expr::Super(k) => key(k),
        Expr::Yield(e, _) => e.as_ref().is_some_and(|e| writes(e, n)),
    }
}

/// Dà un nome alla funzione o classe anonima (`x = function(){}`).
fn name_it(e: &mut Expr, n: &Str) {
    match e {
        Expr::Fn(f) if f.name.is_none() => f.name = Some(n.clone()),
        Expr::Class(c) if c.name.is_none() && c.label.is_none() => c.label = Some(n.clone()),
        _ => {}
    }
}

/// Il nome che un modello semplice dà a una funzione.
fn named(q: &Pat) -> Option<Str> {
    if let Pat::Id(n, _) | Pat::To(Expr::Id(n, _)) = q { Some(n.clone()) } else { None }
}

pub fn compile(f: Box<Func>, atoms: &mut Atoms, src: Rc<Source>, outer: Option<Rc<Around>>, lim: Limit) -> R<Rc<Code>> {
    if !src.hidden && src.text.contains(".arguments") {
        src.old.set(true);
    }
    Compiler { fs: Vec::new(), atoms, src, outer, skip: Vec::new(), lim }.function(f, None)
}
/// Il primo di questi nomi privati che chi chiama un `eval` non vede.
pub fn missing<'a>(v: &'a [Str], outer: &Option<Rc<Around>>) -> Option<&'a Str> {
    v.iter().find(|n| !outer.iter().flat_map(|o| o.outward()).any(|x| x.s.map.find(n).is_some()))
}
/// Compila una funzione rimasta da fare.
pub fn later(f: &Fun, atoms: &mut Atoms, lim: Limit) -> R<Rc<Code>> {
    let Some(l) = f.later.take() else { return Err(String::new()) };
    let r = again(&f.src.text, atoms, &l.0, f.fl, lim);
    let r = r.and_then(|t| Compiler { fs: Vec::new(), atoms, src: f.src.clone(), outer: Some(l.1.clone()), skip: Vec::new(), lim }.function(t, f.name.clone()));
    if r.is_err() {
        f.later.set(Some(l));
    }
    r
}

fn var_obj(m: &Props) -> Option<(usize, bool)> {
    m.iter().find_map(|(n, p)| match (n.as_str(), &p.v) {
        ("%vars", Value::Int(i)) => Some((*i as usize, false)),
        ("%pvars", Value::Int(i)) => Some((*i as usize, true)),
        _ => None,
    })
}

impl Compiler<'_> {
    fn fc(&self, pos: u32) -> Fc {
        let c = Code {
            ops: Vec::new(), k: Vec::new(), keys: Vec::new(), fns: Vec::new(), pos: Vec::new(), tries: Vec::new(), evals: Vec::new(), strs: Vec::new(), nregs: 0, nparams: 0, fl: 0,
            name: None, src: self.src.clone(), start: pos, regex: Vec::new(), globals: Vec::new(), mapped: Vec::new(), strict: Vec::new(),
        };
        Fc { c, free: 0, base: 0, raw: None, sc: Vec::new(), tg: Vec::new(), gaps: Vec::new(), envs: 0, chains: Vec::new(), cv: None, labels: Vec::new(), pos, hoisted: false, global: false, out: false }
    }
    fn deeper(&self) -> R<()> {
        self.lim.check()?;
        // un'espressione aggiunge poche voci a ogni elenco: quello quasi pieno chiede adesso il suo doppio
        fn more<T>(v: &Vec<T>) -> usize {
            if v.len() + 64 > v.capacity() { v.capacity() * size_of::<T>() * 2 } else { 0 }
        }
        let Some(Fc { c, .. }) = self.fs.last() else { return Ok(()) };
        self.lim.fit(more(&c.ops) + more(&c.pos) + more(&c.k) + more(&c.keys) + more(&c.fns) + more(&c.strs))
    }
    /// Un operando costante: fra le prime costanti, o in un registro se la funzione ne ha troppe.
    fn kon(&mut self, i: i32) -> u16 {
        let k = self.k(Value::Int(i));
        if k < KON as usize {
            return k as u16 | KON;
        }
        let t = self.tmp();
        self.op(Op::Int { d: t, i });
        t
    }
    fn f(&mut self) -> &mut Fc {
        let n = self.fs.len() - 1;
        &mut self.fs[n]
    }
    fn op(&mut self, o: Op) -> usize {
        self.f().c.ops.push(o);
        self.f().c.ops.len() - 1
    }
    fn here(&mut self) -> usize {
        self.f().c.ops.len()
    }
    fn tmp(&mut self) -> u16 {
        self.tmps(1)
    }
    fn tmps(&mut self, n: usize) -> u16 {
        let f = self.f();
        let r = f.free;
        f.free = f.free.saturating_add(n as u16);
        f.c.nregs = f.c.nregs.max(f.free);
        r
    }
    fn at(&mut self, a: u32, b: u32) {
        let pc = self.here() as u32;
        self.f().c.pos.push((pc, a, b));
    }
    fn k(&mut self, v: Value) -> usize {
        let k = &mut self.f().c.k;
        // le costanti ripetute vicine sono la norma: basta guardare le ultime
        let from = k.len().saturating_sub(24);
        let same = |x: &Value| match (x, &v) {
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::Num(a), Value::Num(b)) => a.to_bits() == b.to_bits(),
            (Value::Str(a), Value::Str(b)) => a.same(b),
            _ => false,
        };
        if let Some(i) = k[from..].iter().position(same) {
            return from + i;
        }
        k.push(v);
        k.len() - 1
    }
    /// Posto di un nome fra le chiavi della funzione.
    fn key(&mut self, n: &Str) -> usize {
        let n = self.atoms.of(n);
        let keys = &mut self.f().c.keys;
        let from = keys.len().saturating_sub(48);
        if let Some(i) = keys[from..].iter().position(|x| x.same(&n)) {
            return from + i;
        }
        keys.push(n);
        keys.len() - 1
    }
    fn load_k(&mut self, d: u16, v: Value) {
        match v {
            Value::Int(i) => self.op(Op::Int { d, i }),
            Value::Undef => self.op(Op::Undef { d }),
            v => {
                let k = self.k(v) as u32;
                self.op(Op::K { d, k })
            }
        };
    }
    fn patch(&mut self, j: usize) {
        let to = self.here() as u32;
        self.patch_to(j, to);
    }
    fn patch_to(&mut self, j: usize, t: u32) {
        match &mut self.f().c.ops[j] {
            Op::Jmp { to } | Op::JT { to, .. } | Op::JF { to, .. } | Op::JNil { to, .. } | Op::JNotNil { to, .. } | Op::JDef { to, .. } => *to = t,
            _ => {}
        }
    }
    fn patch_all(&mut self, v: Vec<usize>) {
        v.into_iter().for_each(|j| self.patch(j));
    }
    fn jmp(&mut self) -> usize {
        self.op(Op::Jmp { to: 0 })
    }

    // ── Nomi ──────────────────────────────────────────────────────────────────────────────

    /// Apre un ambito: registri e ambiente, poi le funzioni dichiarate dentro.
    fn enter(&mut self, s: Scope, params: usize) -> R<()> {
        let (first, program) = (self.f().sc.is_empty(), self.f().global);
        let top = match (first, s.top) {
            (true, _) if self.f().out => 0,
            (true, _) if program => 2,
            (_, t) => t as u8,
        };
        let vo = if s.eval { var_obj(&s.map) } else { None };
        self.lim.fit(s.vars.len() * size_of::<Var>())?;
        let mut sc = Sc { vars: Vec::with_capacity(s.vars.len()), map: s.map, env: 0, undef: 0, jumpy: s.jumpy, with: false, top, vo, kept: None };
        let global = |k: Dk| top == 2 && k != Dk::Hidden;
        let held = |d: &&Decl| d.cap && d.kind != Dk::Import && !global(d.kind);
        // chi si può leggere troppo presto parte vuoto
        let late = |d: &Decl| lexical(d.kind) || (d.kind == Dk::Param && d.early);
        let env = s.vars.iter().filter(held).count();
        if env.max(s.vars.iter().filter(|d| d.kind == Dk::Import).count()) > u16::MAX as usize {
            return Err(LARGE.into());
        }
        sc.undef = s.vars.iter().filter(held).filter(|d| !late(d)).count() as u16;
        let (mut iu, mut il, mut imp, mut par) = (0, sc.undef, 0, 0);
        for d in &s.vars {
            let loc = if d.kind == Dk::Import {
                imp += 1;
                Loc::Imp(imp - 1)
            } else if global(d.kind) {
                Loc::Glob
            } else if d.cap {
                let i = if late(d) { &mut il } else { &mut iu };
                *i += 1;
                Loc::Env(*i - 1)
            } else if d.kind == Dk::Param && par < params {
                Loc::Reg(0)
            } else {
                Loc::Reg(self.tmp())
            };
            par += (d.kind == Dk::Param) as usize;
            sc.vars.push(Var { loc, kind: d.kind, end: d.end, early: d.early });
        }
        sc.env = env as u16;
        self.reopen(sc);
        for d in &s.vars {
            if d.early && !d.cap && lexical(d.kind) {
                let i = self.last_idx(&d.name);
                if let Some(Loc::Reg(r)) = self.f().sc.last().map(|s| s.vars[i].loc) {
                    self.op(Op::Hole { d: r });
                }
            }
        }
        Ok(())
    }
    fn last_idx(&self, n: &Str) -> usize {
        match self.fs.last().and_then(|f| f.sc.last()).and_then(|s| s.map.get(n)).map(|p| &p.v) {
            Some(Value::Int(i)) => *i as usize,
            _ => 0,
        }
    }
    fn reopen(&mut self, s: Sc) {
        if s.env > 0 {
            self.op(Op::PushEnv { n: s.env, u: s.undef });
            self.f().envs += 1;
        }
        let f = self.f();
        f.sc.push(s);
        f.base = f.base.max(f.free);
    }
    /// Chiude l'ambito (i registri li ridà chi ha aperto).
    fn leave(&mut self) -> Option<Sc> {
        let s = self.f().sc.pop();
        if s.as_ref().is_some_and(|s| s.env > 0) {
            self.op(Op::PopEnv { n: 1 });
            self.f().envs -= 1;
        }
        s
    }
    /// Crea le funzioni dichiarate nell'ambito appena aperto.
    #[inline(never)]
    fn hoist(&mut self, fns: Vec<Box<Func>>) -> R<()> {
        for f in fns {
            self.deeper()?;
            let m = self.f().free;
            let n = f.name.clone();
            let d = self.tmp();
            self.closure(f, d)?;
            if let Some(n) = n {
                let first = self.f().sc.len() == 1;
                if first && self.f().out {
                    self.store_var(&n, d, true);
                } else if first && self.f().global {
                    let k = self.key(&n) as u32;
                    self.op(Op::DeclFn { a: d, k });
                } else {
                    self.store(&n, d, To::Init, 0)?;
                }
            }
            self.f().free = m;
        }
        Ok(())
    }

    /// Dove sta `n`, che tipo di variabile è, se va controllata l'inizializzazione, e gli oggetti in mezzo che
    /// potrebbero averlo: quelli dei `with` e (true) quelli delle `var` nate da un `eval`.
    #[allow(clippy::type_complexity)]
    fn find(&self, n: &Str, pos: u32) -> (Loc, u16, Dk, bool, Vec<(Loc, u16, bool)>) {
        // dentro una funzione annidata conta quando nasce la funzione
        let (mut up, mut withs, mut at, mut hoisted) = (0, Vec::new(), pos, false);
        for (s, fun) in self.scopes() {
            if let Some(Value::Int(i)) = s.map.get(n).map(|p| &p.v) {
                let v = &s.vars[*i as usize];
                let check = if v.kind == Dk::Param { at < v.end && !hoisted } else { lexical(v.kind) && (at < v.end || hoisted && v.end > 0 || s.jumpy) };
                return (v.loc, up, v.kind, check, withs);
            }
            if s.with {
                if let Some(v) = s.vars.first() {
                    withs.push((v.loc, up, false));
                }
            }
            if let Some((i, _)) = s.vo {
                withs.push((s.vars[i].loc, up, true));
            }
            up += (s.env > 0) as u16;
            (at, hoisted) = fun.unwrap_or((at, hoisted));
        }
        (Loc::Glob, 0, Dk::Var, false, withs)
    }
    /// Gli ambiti che si vedono da qui, dal più interno; l'ultimo di ogni funzione dice dove lei comincia e se esiste
    /// da subito.
    fn scopes(&self) -> impl Iterator<Item = (&Sc, Option<(u32, bool)>)> {
        let open = self.fs.iter().rev().flat_map(|f| f.sc.iter().enumerate().rev().map(move |(i, s)| (s, (i == 0).then_some((f.pos, f.hoisted)))));
        open.chain(self.outer.iter().flat_map(|o| o.outward()).map(|x| (&x.s, x.fun)))
    }
    /// Gli ambiti aperti qui, per chi si compila dopo.
    fn around(&mut self) -> Rc<Around> {
        let mut up = self.outer.clone();
        for (i, f) in self.fs.iter_mut().enumerate() {
            // il contesto è della funzione vera, non del codice di un `eval` in mezzo
            let (own, real) = (f.c.fl as u16, f.c.fl as u16 & ARROW == 0 && !(i == 0 && up.is_some() && f.c.fl as u16 & TOP != 0));
            for (j, s) in f.sc.iter_mut().enumerate() {
                let new = s.kept.is_none();
                let k = s.kept.take().unwrap_or_else(|| {
                    let mut k = Sc { env: s.env, jumpy: s.jumpy, with: s.with, top: s.top, ..Sc::default() };
                    for (n, p) in s.map.iter() {
                        let v = if let Value::Int(i) = p.v { s.vars[i as usize] } else { continue };
                        if matches!(v.loc, Loc::Env(_) | Loc::Imp(_)) {
                            k.map.add(n.clone(), Value::Int(k.vars.len() as i32), 0);
                            k.vars.push(v);
                        }
                    }
                    k.vo = var_obj(&k.map);
                    let (fl, der) = up.as_ref().map_or((TOP, false), |u| (u.fl, u.derived));
                    Rc::new(Around { s: k, up: up.clone(), fun: (j == 0).then_some((f.pos, f.hoisted)), fl: if real { own } else { fl }, derived: der || derived(own) })
                });
                // un blocco che non aggiunge niente si salta
                let k = match &k.up {
                    Some(u) if new && j > 0 && k.s.env == 0 && k.s.vars.is_empty() => u.clone(),
                    _ => k,
                };
                s.kept = Some(k.clone());
                up = Some(k);
            }
        }
        up.unwrap_or_default()
    }
    /// Il registro di `n`, che sta nascendo: il suo valore si può costruire lì, se nessuno la legge prima.
    fn born(&self, n: &Str) -> Option<u16> {
        let (loc, .., w) = self.find(n, u32::MAX);
        let v = self.fs.last()?.sc.iter().rev().find_map(|s| match s.map.get(n)?.v {
            Value::Int(i) => s.vars.get(i as usize),
            _ => None,
        })?;
        match loc {
            Loc::Reg(r) if w.is_empty() && !v.early => Some(r),
            _ => None,
        }
    }
    fn get_loc(&mut self, l: Loc, up: u16, d: u16) -> u16 {
        match l {
            Loc::Reg(r) => return r,
            Loc::Env(i) => self.op(Op::GetEnv { d, up, i }),
            _ => 0,
        };
        d
    }
    /// Dove vive la `var` (o la funzione) `n` dichiarata qui; `copy`: i nomi dei blocchi in mezzo non contano.
    fn var_at(&self, n: &Str, copy: bool) -> At {
        let mut up = 0;
        for (s, _) in self.scopes() {
            let own = match s.map.get(n).map(|p| &p.v) {
                Some(Value::Int(i)) if !s.with => Some(&s.vars[*i as usize]),
                _ => None,
            };
            match (s.top, own, s.vo) {
                (2, ..) => return At::Glob,
                (1, Some(v), vo) if lexical(v.kind) || (!copy && vo.is_some_and(|x| x.1)) => return At::Taken,
                (1, Some(v), _) => return At::Slot(v.loc, up),
                (1, None, Some((i, _))) => return At::Obj(s.vars[i].loc, up),
                (0, Some(v), _) if !copy && v.kind != Dk::Catch => return At::Taken,
                _ => {}
            }
            up += (s.env > 0) as u16;
        }
        At::Glob
    }
    /// Scrive una `var` o una funzione dove vive, senza guardare i `with` in mezzo.
    fn store_var(&mut self, n: &Str, v: u16, hoist: bool) {
        match self.var_at(n, true) {
            At::Glob => {
                let k = self.key(n) as u32;
                self.op(if hoist { Op::DeclFn { a: v, k } } else { Op::SetG { a: v, k } });
            }
            At::Slot(l, up) => self.set_loc(l, up, v),
            At::Obj(l, up) => {
                let m = self.f().free;
                let t = self.tmp();
                let o = self.get_loc(l, up, t);
                let k = self.key(n) as u16;
                self.op(Op::SetF { o, k, v });
                self.f().free = m;
            }
            At::Taken => {}
        }
    }
    /// Le `var` e le funzioni di un `eval` nascono nell'ambito di chi lo chiama.
    fn outward(&mut self, v: Vec<Decl>) -> R<()> {
        let mut made = None;
        for d in v {
            let n = d.name;
            match self.var_at(&n, false) {
                At::Taken if d.soft => self.skip.push(n),
                At::Taken => return Err(brief!("Identifier '{n}' has already been declared")),
                At::Glob => {
                    let kind = if d.soft { 4 } else if d.kind == Dk::Fn { 3 } else { 0 };
                    self.lim.add(&mut self.f().c.globals, (n, kind))?;
                }
                At::Slot(..) => {}
                At::Obj(l, up) => {
                    let o = match made {
                        Some(o) => o,
                        None => {
                            let o = self.tmp();
                            self.get_loc(l, up, o);
                            let j = self.op(Op::JDef { a: o, to: 0 });
                            self.op(Op::NewObj { d: o });
                            let m = self.f().free;
                            let t = self.tmp();
                            self.op(Op::Null { d: t });
                            self.op(Op::Proto { o, a: t });
                            self.f().free = m;
                            self.set_loc(l, up, o);
                            self.patch(j);
                            made = Some(o);
                            o
                        }
                    };
                    let (m, k) = (self.f().free, self.key(&n) as u16);
                    let t = self.tmp();
                    self.op(Op::HasW { d: t, o, k });
                    let j = self.op(Op::JT { a: t, to: 0 });
                    self.op(Op::Undef { d: t });
                    self.op(Op::SetF { o, k, v: t });
                    self.patch(j);
                    self.f().free = m;
                }
            }
        }
        if !self.f().c.globals.is_empty() {
            self.op(Op::Globals);
        }
        Ok(())
    }
    fn set_loc(&mut self, l: Loc, up: u16, v: u16) {
        match l {
            Loc::Reg(d) if d != v => {
                self.op(Op::Mov { d, a: v });
            }
            Loc::Env(i) => {
                self.op(Op::SetEnv { a: v, up, i });
            }
            _ => {}
        }
    }
    /// Cerca un nome negli oggetti in mezzo: in `r` quello che lo ha, o `undefined`. In `call` il `this` di `n()`.
    fn seek(&mut self, n: &Str, withs: Vec<(Loc, u16, bool)>, r: u16, call: Option<u16>) {
        let k = self.key(n) as u16;
        let mut ends = Vec::new();
        for (l, u, var) in withs {
            let m = self.f().free;
            let (t, w) = (self.tmp(), self.tmp());
            let w = self.get_loc(l, u, w);
            self.op(Op::HasW { d: t, o: w, k });
            let no = self.op(Op::JF { a: t, to: 0 });
            self.op(Op::Mov { d: r, a: w });
            if let Some(d) = call {
                self.op(if var { Op::Undef { d } } else { Op::Mov { d, a: w } });
            }
            ends.push(self.jmp());
            self.patch(no);
            self.f().free = m;
        }
        self.op(Op::Undef { d: r });
        if let Some(d) = call {
            self.op(Op::Undef { d });
        }
        self.patch_all(ends);
    }
    /// Legge un nome. `call`: registro dove va il `this` se il nome viene da un `with`.
    fn load(&mut self, n: &Str, pos: u32, to: Option<u16>, call: Option<u16>, quiet: bool) -> R<u16> {
        let withs = self.find(n, pos).4;
        if withs.is_empty() {
            return self.load_at(n, pos, to, quiet);
        }
        let d = to.unwrap_or_else(|| self.tmp());
        let m = self.f().free;
        let r = self.tmp();
        self.seek(n, withs, r, call);
        self.load_ref(n, pos, r, d, quiet)?;
        self.f().free = m;
        Ok(d)
    }
    /// Legge un nome già cercato (`r`: vedi `seek`).
    fn load_ref(&mut self, n: &Str, pos: u32, r: u16, d: u16, quiet: bool) -> R<()> {
        let k = self.key(n) as u16;
        let no = self.op(Op::JNil { a: r, to: 0 });
        self.op(Op::GetW { d, o: r, k });
        let over = self.jmp();
        self.patch(no);
        self.load_at(n, pos, Some(d), quiet)?;
        self.patch(over);
        Ok(())
    }
    /// Un parametro letto o scritto prima del suo turno è sempre un errore: il suo registro ha già l'argomento.
    fn tdz(&mut self, l: Loc, up: u16, kind: Dk, n: &Str) {
        let m = self.f().free;
        let mut t = self.tmp();
        match l {
            Loc::Reg(_) if kind == Dk::Param => {
                self.op(Op::Hole { d: t });
            }
            l => t = self.get_loc(l, up, t),
        }
        let k = self.key(n) as u32;
        self.op(Op::Tdz { a: t, k });
        self.f().free = m;
    }
    /// La chiave di `#n`; il codice di un `eval` può nominarne una che non c'è.
    fn private(&mut self, n: &Str, pos: u32) -> R<u16> {
        match self.find(n, pos).0 {
            Loc::Glob => Err(no_field(n)),
            _ => self.load(n, pos, None, None, false),
        }
    }
    fn load_at(&mut self, n: &Str, pos: u32, to: Option<u16>, quiet: bool) -> R<u16> {
        let (loc, up, kind, check, _) = self.find(n, pos);
        if let Loc::Reg(r) = loc {
            if check {
                self.tdz(loc, up, kind, n);
            }
            return Ok(match to {
                Some(d) if d != r => {
                    self.op(Op::Mov { d, a: r });
                    d
                }
                _ => r,
            });
        }
        let d = to.unwrap_or_else(|| self.tmp());
        match loc {
            Loc::Reg(_) => {}
            Loc::Env(i) => {
                self.op(Op::GetEnv { d, up, i });
                if check {
                    let k = self.key(n) as u32;
                    self.op(Op::Tdz { a: d, k });
                }
            }
            Loc::Imp(i) => {
                self.op(Op::GetImp { d, i });
                let k = self.key(n) as u32;
                self.op(Op::Tdz { a: d, k });
            }
            Loc::Glob => {
                self.at(pos, pos + n.as_str().len() as u32);
                let k = self.key(n) as u32;
                self.op(if quiet { Op::GetGQ { d, k } } else { Op::GetG { d, k } });
            }
        }
        Ok(d)
    }
    fn store(&mut self, n: &Str, v: u16, to: To, pos: u32) -> R<()> {
        if to == To::Set {
            let withs = self.find(n, pos).4;
            if !withs.is_empty() {
                let m = self.f().free;
                let r = self.tmp();
                self.seek(n, withs, r, None);
                self.store_ref(n, v, pos, r);
                self.f().free = m;
                return Ok(());
            }
        }
        self.store_at(n, v, to, pos);
        Ok(())
    }
    /// Scrive un nome già cercato (`r`: vedi `seek`).
    fn store_ref(&mut self, n: &Str, v: u16, pos: u32, r: u16) {
        let k = self.key(n) as u16;
        let no = self.op(Op::JNil { a: r, to: 0 });
        self.op(Op::SetW { o: r, k, v });
        let over = self.jmp();
        self.patch(no);
        self.store_at(n, v, To::Set, pos);
        self.patch(over);
    }
    fn store_at(&mut self, n: &Str, v: u16, to: To, pos: u32) {
        let (loc, up, kind, check, _) = self.find(n, pos);
        if to == To::Set {
            if check && loc != Loc::Glob {
                self.tdz(loc, up, kind, n);
            }
            if matches!(kind, Dk::Const | Dk::Import) || (kind == Dk::Own && self.f().c.fl & STRICT as u32 != 0) {
                let k = self.key(n) as u32;
                self.op(Op::ConstErr { k });
                return;
            }
            if kind == Dk::Own {
                return;
            }
        }
        if let Loc::Glob = loc {
            self.at(pos, pos + n.as_str().len() as u32);
            let k = self.key(n) as u32;
            self.op(if to == To::Init && kind != Dk::Var { Op::InitG { a: v, k } } else { Op::SetG { a: v, k } });
        } else {
            self.set_loc(loc, up, v);
        }
    }
    /// Un nome da assegnare si cerca prima di calcolare il valore.
    fn ahead(&self, q: Pat, to: To) -> Pat {
        match q {
            Pat::Id(n, p) if to == To::Set && !self.find(&n, p).4.is_empty() => Pat::To(Expr::Id(n, p)),
            q => q,
        }
    }
    /// Un'istruzione che non dà un valore suo azzera quello del programma.
    fn no_value(&mut self) {
        if let Some(d) = self.f().cv {
            self.op(Op::Undef { d });
        }
    }

    // ── Funzioni ──────────────────────────────────────────────────────────────────────────

    #[inline(never)]
    fn closure(&mut self, f: Box<Func>, d: u16) -> R<()> {
        let c = self.fun(f, None)?;
        let k = self.f().c.fns.len() as u32;
        self.f().c.fns.push(c.into());
        self.op(Op::Fn { d, k });
        Ok(())
    }
    /// `label`: nome da mostrare al posto di quello dichiarato.
    fn fun(&mut self, f: Box<Func>, label: Option<Str>) -> R<Fun> {
        let name = label.or(f.name.clone()).map(|n| if n.as_str() == "*default*" { "default".into() } else { n });
        let r = Fun { fl: f.fl, len: f.len, name, src: self.src.clone(), start: f.pos, end: f.end, code: OnceCell::new(), later: Cell::new(None) };
        if let Inside::Later(l) = &f.inside {
            r.later.set(Some(Box::new((l.clone(), self.around()))));
        } else {
            let c = self.function(f, r.name.clone())?;
            r.code.get_or_init(|| c);
        }
        Ok(r)
    }

    #[inline(never)]
    fn function(&mut self, f: Box<Func>, name: Option<Str>) -> R<Rc<Code>> {
        let Func { name: own, fl, pos, inside: Inside::Tree(t), .. } = *f else { return Err(String::new()) };
        let mut fc = self.fc(pos);
        fc.hoisted = fl & DECL != 0;
        fc.global = fl & (TOP | MODULE) == TOP && !self.src.eval;
        fc.out = fl & (TOP | STRICT) == TOP && self.src.eval;
        fc.c.fl = fl as u32 | if self.src.old.get() && fl & PLAIN == 0 { REG_ARGS } else { 0 } | if t.rest.is_none() && t.params.iter().all(|p| matches!(p, (Pat::Id(..), None))) { 0 } else { ODD_ARGS };
        fc.c.name = name;
        if t.params.len() >= KON as usize {
            return Err(LARGE.into());
        }
        let np = t.params.len() as u16;
        (fc.c.nparams, fc.c.nregs, fc.free) = (np, np, np);
        self.fs.push(fc);
        let top = fl & TOP != 0;
        let mut scope = t.scope;
        let fns = core::mem::take(&mut scope.fns);
        let mut out = Vec::new();
        if self.f().global {
            let kind = |d: &Decl| match d.kind {
                Dk::Var => if d.soft { 4 } else { 0 },
                Dk::Fn => 3,
                Dk::Const => 2,
                _ => 1,
            };
            let v: Vec<_> = scope.vars.iter().filter(|d| d.kind != Dk::Hidden).map(|d| (d.name.clone(), kind(d))).collect();
            if !v.is_empty() {
                self.f().c.globals = v;
                self.op(Op::Globals);
            }
        } else if self.f().out {
            scope.map = Props::default();
            for d in core::mem::take(&mut scope.vars) {
                if matches!(d.kind, Dk::Var | Dk::Fn) {
                    out.push(d);
                } else {
                    scope.map.set(&d.name, Value::Int(scope.vars.len() as i32), 0);
                    scope.vars.push(d);
                }
            }
        }
        // i parametri semplici sono già nei primi registri
        let mut direct: Vec<Option<Str>> = t.params.iter().map(|p| if let Pat::Id(n, _) = &p.0 { Some(n.clone()) } else { None }).collect();
        if fl & STRICT == 0 && direct.len() > 1 {
            // due parametri con lo stesso nome: vale l'ultimo
            let mut seen = Props::default();
            for n in direct.iter_mut().rev() {
                match n {
                    Some(k) if seen.find(k).is_none() => seen.add(k.clone(), Value::Undef, 0),
                    n => *n = None,
                }
            }
        }
        self.enter_fn(scope, &direct)?;
        if self.f().out {
            self.outward(out)?;
        }
        if fl & MAPPED != 0 {
            let slot = |me: &mut Self, n: &Option<Str>| {
                let i = me.last_idx(n.as_ref()?);
                if let Loc::Env(j) = me.f().sc.last()?.vars[i].loc { Some(j) } else { None }
            };
            self.f().c.mapped = direct.iter().map(|n| slot(self, n).unwrap_or(u16::MAX)).collect();
        }
        for (n, o) in [("this", Op::This { d: 0 }), ("%fn", Op::Callee { d: 0 }), ("%home", Op::Home { d: 0 }), ("new.target", Op::NewTarget { d: 0 }), ("arguments", Op::Args { d: 0 })] {
            let n = self.atoms.get(n);
            if let Some(Dk::Hidden) = self.own_kind(&n) {
                let m = self.f().free;
                let t = self.var_reg(&n);
                let t = t.unwrap_or_else(|| self.tmp());
                let op = match o {
                    Op::This { .. } if derived(fl) => Op::Hole { d: t },
                    Op::This { .. } => Op::This { d: t },
                    Op::Callee { .. } => Op::Callee { d: t },
                    Op::Home { .. } => Op::Home { d: t },
                    Op::NewTarget { .. } => Op::NewTarget { d: t },
                    _ => {
                        self.f().c.fl |= REG_ARGS;
                        Op::Args { d: t }
                    }
                };
                self.op(op);
                self.store(&n, t, To::Init, 0)?;
                self.f().free = m;
            }
        }
        if let Some(n) = &own {
            if self.own_kind(n) == Some(Dk::Own) {
                let m = self.f().free;
                let t = self.var_reg(n);
                let t = t.unwrap_or_else(|| self.tmp());
                self.op(Op::Callee { d: t });
                self.store(n, t, To::Init, 0)?;
                self.f().free = m;
            }
        }
        if fl & (CLASS | DERIVED) == CLASS {
            self.op(Op::InitF { f: u16::MAX, t: 0 });
        }
        for (i, (q, d)) in t.params.into_iter().enumerate() {
            let r = i as u16;
            if let Some(d) = d {
                let mut d = d;
                if let Pat::Id(n, _) = &q {
                    name_it(&mut d, n);
                }
                let j = self.op(Op::JDef { a: r, to: 0 });
                self.ex(d, Some(r))?;
                self.patch(j);
            }
            match q {
                Pat::Id(..) if direct[i].is_none() => {}
                Pat::Id(n, _) => {
                    if self.var_reg(&n) != Some(r) {
                        self.store(&n, r, To::Init, 0)?;
                    }
                }
                q => self.bind(q, r, To::Init)?,
            }
        }
        if let Some(q) = t.rest {
            self.f().c.fl |= REG_ARGS;
            let m = self.f().free;
            let t = self.tmp();
            self.op(Op::Rest { d: t, n: np });
            self.bind(q, t, To::Init)?;
            self.f().free = m;
        }
        if let Some(mut s) = t.inner {
            // le `var` con il nome di un parametro partono dal suo valore
            let mut same = Vec::new();
            for d in s.vars.iter().filter(|d| d.kind == Dk::Var) {
                if self.own_kind(&d.name).is_some_and(|k| k == Dk::Param || (k == Dk::Hidden && d.name.as_str() == "arguments")) {
                    let t = self.tmp();
                    self.load_at(&d.name, u32::MAX, Some(t), false)?;
                    same.push((d.name.clone(), t));
                }
            }
            let fns = core::mem::take(&mut s.fns);
            self.enter(s, 0)?;
            for (n, t) in same {
                self.store(&n, t, To::Init, 0)?;
            }
            self.hoist(fns)?;
        }
        self.hoist(fns)?;
        // un generatore si ferma qui fino al primo `next`, un modulo finché tutto è collegato
        if fl & (GEN | MODULE) != 0 {
            self.op(Op::Start);
        }
        if top && self.src.value {
            let r = self.tmp();
            self.f().cv = Some(r);
            self.f().base = r + 1;
            self.no_value();
        }
        for s in t.body {
            self.stmt(s)?;
        }
        match self.f().cv {
            Some(a) => {
                self.op(Op::Ret { a });
            }
            None => self.ret(None)?,
        }
        if fl & MODULE != 0 {
            // dove stanno le variabili, per chi le importa
            self.site(0);
        }
        let Some(Fc { mut c, .. }) = self.fs.pop() else { return Err(String::new()) };
        if c.nregs >= KON - 1 || c.keys.len() > u16::MAX as usize {
            return Err(LARGE.into());
        }
        c.ops.shrink_to_fit();
        c.k.shrink_to_fit();
        c.keys.shrink_to_fit();
        c.pos.shrink_to_fit();
        c.fns.shrink_to_fit();
        Ok(Rc::new(c))
    }
    fn enter_fn(&mut self, s: Scope, direct: &[Option<Str>]) -> R<()> {
        self.enter(s, 0)?;
        // un parametro non catturato vive nel registro in cui arriva
        for (i, n) in direct.iter().enumerate() {
            if let Some(n) = n {
                let j = self.last_idx(n);
                if let Some(v) = self.f().sc.last_mut().and_then(|s| s.vars.get_mut(j)) {
                    if matches!(v.loc, Loc::Reg(_)) {
                        v.loc = Loc::Reg(i as u16);
                    }
                }
            }
        }
        Ok(())
    }
    /// Tipo di una variabile dichiarata nell'ambito della funzione.
    fn own_kind(&mut self, n: &Str) -> Option<Dk> {
        let s = self.f().sc.last()?;
        match s.map.get(n)?.v {
            Value::Int(i) => Some(s.vars[i as usize].kind),
            _ => None,
        }
    }
    fn var_reg(&mut self, n: &Str) -> Option<u16> {
        let i = self.last_idx(n);
        match self.f().sc.last()?.vars.get(i)?.loc {
            Loc::Reg(r) => Some(r),
            _ => None,
        }
    }

    /// `return` (con quello che c'è da chiudere prima).
    fn ret(&mut self, v: Option<u16>) -> R<()> {
        let fl = self.f().c.fl as u16;
        let m = self.f().free;
        let mut a = match v {
            Some(v) => v,
            None => {
                let t = self.tmp();
                self.op(Op::Undef { d: t });
                t
            }
        };
        if v.is_some() && fl & (ASYNC | GEN) == ASYNC | GEN {
            let t = self.tmp();
            self.op(Op::Await { d: t, a });
            a = t;
        }
        self.unwind_ret(a, self.fs[self.fs.len() - 1].tg.len());
        self.f().free = m;
        Ok(())
    }
    /// Il codice da qui in poi è fuori dal bersaglio `i`: i suoi errori non tornano dentro.
    fn outside(&mut self, open: &mut Option<(usize, u32)>, i: Option<usize>) {
        let at = self.here() as u32;
        if let Some((d, from)) = *open {
            self.f().gaps.push((d, from, at));
        }
        *open = i.map(|i| (i, at));
    }
    /// Gli errori fra `h.from` e `h.to` vanno a `h`, tranne quelli delle uscite dai bersagli sotto `lim`.
    fn handler(&mut self, lim: usize, h: Handler) {
        let f = self.f();
        let mut from = h.from;
        for &(d, a, b) in &f.gaps {
            if d < lim && a >= from && b <= h.to {
                if a > from {
                    f.c.tries.push(Handler { from, to: a, ..h });
                }
                from = b;
            }
        }
        if from < h.to {
            f.c.tries.push(Handler { from, ..h });
        }
    }
    /// Esce dalla funzione con `a`, passando dai `finally` sotto `top`.
    fn unwind_ret(&mut self, a: u16, top: usize) {
        let mut gap = None;
        for i in (0..top).rev() {
            match &mut self.f().tg[i] {
                Tgt::Fin { r, ret, env, .. } => {
                    *ret = true;
                    let (r, env) = (*r, *env);
                    self.outside(&mut gap, None);
                    self.op(Op::Mov { d: r + 1, a });
                    self.op(Op::Int { d: r, i: 2 });
                    self.pop_envs(env);
                    let j = self.jmp();
                    if let Tgt::Fin { into, .. } = &mut self.f().tg[i] {
                        into.push(j);
                    }
                    return;
                }
                Tgt::Iter { b, aw } => {
                    let (b, aw) = (*b, *aw);
                    // il valore va tenuto: la chiusura può usare i registri temporanei
                    self.outside(&mut gap, Some(i));
                    self.close_iter(b, aw);
                }
                Tgt::Jump { .. } => {}
            }
        }
        self.outside(&mut gap, None);
        if derived(self.f().c.fl as u16) {
            let this = self.atoms.get("this");
            let m = self.f().free;
            let (loc, up, ..) = self.find(&this, 0);
            let t = self.tmp();
            let t = if let Loc::Glob = loc {
                self.op(Op::Hole { d: t });
                t
            } else {
                self.get_loc(loc, up, t)
            };
            self.op(Op::RetD { a, t });
            self.f().free = m;
        } else {
            self.op(Op::Ret { a });
        }
    }
    fn pop_envs(&mut self, to: u16) {
        let n = self.f().envs - to;
        if n > 0 {
            self.op(Op::PopEnv { n });
        }
    }
    fn close_iter(&mut self, b: u16, aw: bool) {
        if aw {
            let m = self.f().free;
            let t = self.tmp();
            self.op(Op::IterRet { d: t, b });
            let j = self.op(Op::JF { a: b + 2, to: 0 });
            self.op(Op::Await { d: t, a: t });
            self.op(Op::NeedObj { a: t });
            self.patch(j);
            self.f().free = m;
        } else {
            self.op(Op::IterClose { b });
        }
    }
    /// `break`/`continue` verso il bersaglio `t`, passando da `top` in giù.
    fn unwind_jump(&mut self, t: usize, cont: bool, top: usize) {
        let mut gap = None;
        for i in (t + 1..top).rev() {
            match &mut self.f().tg[i] {
                Tgt::Fin { r, outs, env, .. } => {
                    let n = outs.iter().position(|o| *o == (t, cont)).unwrap_or_else(|| {
                        outs.push((t, cont));
                        outs.len() - 1
                    });
                    let (r, env) = (*r, *env);
                    self.outside(&mut gap, None);
                    self.op(Op::Int { d: r, i: n as i32 + 3 });
                    self.pop_envs(env);
                    let j = self.jmp();
                    if let Tgt::Fin { into, .. } = &mut self.f().tg[i] {
                        into.push(j);
                    }
                    return;
                }
                // un `continue` resta nel suo ciclo: l'iteratore serve ancora
                Tgt::Iter { b, aw } if !cont || i > t + 1 => {
                    let (b, aw) = (*b, *aw);
                    self.outside(&mut gap, Some(i));
                    self.close_iter(b, aw);
                }
                _ => {}
            }
        }
        self.outside(&mut gap, None);
        let Tgt::Jump { env, .. } = &self.f().tg[t] else { return };
        let env = *env;
        self.pop_envs(env);
        let j = self.jmp();
        if let Tgt::Jump { brk, cont: c, .. } = &mut self.f().tg[t] {
            match c {
                Some(c) if cont => c.push(j),
                _ => brk.push(j),
            }
        }
    }
    fn push_loop(&mut self, looping: bool) {
        let f = self.f();
        let labels = core::mem::take(&mut f.labels);
        let env = f.envs;
        f.tg.push(Tgt::Jump { labels, brk: Vec::new(), cont: if looping { Some(Vec::new()) } else { None }, env, plain: false });
    }
    /// Qui arrivano i `continue`.
    fn conts(&mut self) {
        if let Some(Tgt::Jump { cont: Some(c), .. }) = self.f().tg.last_mut() {
            let c = core::mem::take(c);
            self.patch_all(c);
        }
    }
    /// Qui arrivano i `break`.
    fn breaks(&mut self) {
        if let Some(Tgt::Jump { brk, .. }) = self.f().tg.pop() {
            self.patch_all(brk);
        }
    }

    // ── Istruzioni ────────────────────────────────────────────────────────────────────────

    #[inline(never)]
    fn body(&mut self, b: Body) -> R<()> {
        let (mut s, v) = b;
        let m = (self.f().free, self.f().base);
        let fns = core::mem::take(&mut s.fns);
        self.enter(s, 0)?;
        self.hoist(fns)?;
        for x in v {
            self.stmt(x)?;
        }
        self.leave();
        (self.f().free, self.f().base) = m;
        Ok(())
    }

    fn stmt(&mut self, s: Stmt) -> R<()> {
        self.deeper()?;
        let m = (self.f().free, self.f().base);
        self.f().base = m.0;
        if !matches!(s, Stmt::Label(..) | Stmt::For(_) | Stmt::Each(_) | Stmt::While(..) | Stmt::Do(..)) && !self.f().labels.is_empty() {
            // etichetta su un blocco: ci si arriva solo con `break nome`
            self.push_loop(false);
            if let Some(Tgt::Jump { plain, .. }) = self.f().tg.last_mut() {
                *plain = true;
            }
            self.stmt1(s)?;
            self.breaks();
        } else {
            self.stmt1(s)?;
        }
        (self.f().free, self.f().base) = m;
        Ok(())
    }
    fn stmt1(&mut self, s: Stmt) -> R<()> {
        match s {
            Stmt::Empty => {}
            Stmt::Line(l, s) => {
                let k = self.site(l);
                self.op(Op::Step { k });
                return self.stmt(*s);
            }
            Stmt::Expr(e) => match self.f().cv {
                Some(r) => {
                    self.ex(e, Some(r))?;
                }
                None => self.effect(e)?,
            },
            Stmt::Var(kind, v) => self.vars(kind, v)?,
            Stmt::Class(c) => {
                let n = c.name.clone().unwrap_or_else(|| self.atoms.get("*default*"));
                let v = self.class(c, None)?;
                self.store(&n, v, To::Init, 0)?;
            }
            Stmt::Default(mut e) => {
                let d = self.atoms.get("default");
                name_it(&mut e, &d);
                let v = self.ex(e, None)?;
                let n = self.atoms.get("*default*");
                self.store(&n, v, To::Init, 0)?;
            }
            Stmt::FnCopy(n) => {
                // fra il blocco e la funzione un `let` con lo stesso nome la ferma, anche se viene dopo
                let shut = self.f().sc.iter().rev().skip(1).take_while(|s| s.top == 0).any(|s| matches!(s.map.get(&n).map(|p| &p.v), Some(Value::Int(i)) if lexical(s.vars[*i as usize].kind)));
                if !shut && !self.skip.iter().any(|x| x.same(&n)) {
                    let v = self.load_at(&n, u32::MAX, None, false)?;
                    self.store_var(&n, v, false);
                }
            }
            Stmt::Ret(e) => {
                let v = match e {
                    Some(e) => Some(self.ex(e, None)?),
                    None => None,
                };
                self.ret(v)?;
            }
            Stmt::If(v, other) => self.branches(v, other)?,
            Stmt::While(c, b) => {
                self.no_value();
                self.push_loop(true);
                // la condizione in fondo: un salto solo per giro
                let first = self.jmp();
                let top = self.here() as u32;
                self.stmt(*b)?;
                self.conts();
                self.patch(first);
                self.back(Some(c), top)?;
                self.breaks();
            }
            Stmt::Do(b, c) => {
                self.no_value();
                self.push_loop(true);
                let top = self.here() as u32;
                self.stmt(*b)?;
                self.conts();
                self.back(Some(c), top)?;
                self.breaks();
            }
            Stmt::For(f) => self.for_loop(*f)?,
            Stmt::Each(e) => self.each(*e)?,
            Stmt::Block(b) => self.body(*b)?,
            Stmt::Break(l) => {
                let t = self.f().tg.iter().rposition(|t| matches!(t, Tgt::Jump { labels, plain, .. } if match &l {
                    Some(l) => labels.iter().any(|x| x.same(l)),
                    None => !plain,
                }));
                let top = self.f().tg.len();
                if let Some(t) = t {
                    self.unwind_jump(t, false, top);
                }
            }
            Stmt::Cont(l) => {
                let t = self.f().tg.iter().rposition(|t| matches!(t, Tgt::Jump { labels, cont: Some(_), .. } if l.as_ref().is_none_or(|l| labels.iter().any(|x| x.same(l)))));
                let top = self.f().tg.len();
                if let Some(t) = t {
                    self.unwind_jump(t, true, top);
                }
            }
            Stmt::Throw(e, pos) => {
                let a = self.ex(e, None)?;
                self.at(pos, pos);
                self.op(Op::Throw { a });
            }
            Stmt::Try(t) => self.try_stmt(*t)?,
            Stmt::Switch(s) => self.switch(*s)?,
            Stmt::Label(n, b) => {
                self.f().labels.push(n);
                self.stmt(*b)?;
                self.f().labels.clear();
            }
            Stmt::With(w) => self.with(*w)?,
            Stmt::Field(k, e) => self.field(k, e)?,
            Stmt::PrivFn(n, h, kind) => {
                let this = self.this(0)?;
                let k = self.load(&n, u32::MAX, None, None, false)?;
                let f = self.load(&h, u32::MAX, None, None, false)?;
                self.op(Op::DefPM { fl: kind, o: this, k, f });
            }
        }
        Ok(())
    }
    #[inline(never)]
    fn vars(&mut self, kind: Dk, v: Vec<(Pat, Option<Expr>)>) -> R<()> {
        for (q, e) in v {
            let m = self.f().free;
            match (q, e) {
                (Pat::Id(n, p), Some(mut e)) => {
                    name_it(&mut e, &n);
                    if kind == Dk::Var && !self.find(&n, u32::MAX).4.is_empty() {
                        let q = self.place(Expr::Id(n, p))?;
                        let v = self.ex(e, None)?;
                        self.set_place(&q, v)?;
                        self.f().free = m;
                        continue;
                    }
                    let to = self.born(&n);
                    if lexical(kind) {
                        self.f().raw = to;
                    }
                    let v = self.ex(e, to)?;
                    self.f().raw = None;
                    self.store(&n, v, if kind == Dk::Var { To::Set } else { To::Init }, p)?;
                }
                (Pat::Id(n, _), None) => {
                    if kind != Dk::Var {
                        let t = self.tmp();
                        let (loc, ..) = self.find(&n, u32::MAX);
                        let t = if let Loc::Reg(r) = loc { r } else { t };
                        self.op(Op::Undef { d: t });
                        self.store(&n, t, To::Init, 0)?;
                    }
                }
                (q, Some(e)) => {
                    let v = self.ex(e, None)?;
                    self.bind(q, v, if kind == Dk::Var { To::Set } else { To::Init })?;
                }
                _ => {}
            }
            self.f().free = m;
        }
        Ok(())
    }
    #[inline(never)]
    fn branches(&mut self, v: Vec<(Expr, Stmt)>, other: Option<Box<Stmt>>) -> R<()> {
        self.no_value();
        let mut ends = Vec::new();
        let n = v.len();
        for (i, (c, b)) in v.into_iter().enumerate() {
            let mut no = Vec::new();
            self.test(c, false, &mut no)?;
            self.stmt(b)?;
            if i + 1 < n || other.is_some() {
                ends.push(self.jmp());
            }
            self.patch_all(no);
        }
        if let Some(o) = other {
            self.stmt(*o)?;
        }
        self.patch_all(ends);
        Ok(())
    }
    #[inline(never)]
    fn with(&mut self, w: (Expr, Scope, Stmt)) -> R<()> {
        let (e, s, b) = w;
        self.no_value();
        let v = self.ex(e, None)?;
        let m = self.f().free;
        let t = self.tmp();
        self.op(Op::ToObj { d: t, a: v });
        self.enter(s, 0)?;
        let n = self.atoms.get("%with");
        self.store(&n, t, To::Init, 0)?;
        if let Some(s) = self.f().sc.last_mut() {
            s.with = true;
        }
        self.stmt(b)?;
        self.leave();
        self.f().free = m;
        Ok(())
    }
    #[inline(never)]
    fn field(&mut self, k: PKey, e: Option<Expr>) -> R<()> {
        let this = self.this(0)?;
        match k {
            PKey::Priv(n) => {
                let k = self.load(&n, u32::MAX, None, None, false)?;
                let v = self.field_value(e, Some(&n))?;
                self.op(Op::DefP { o: this, k, v });
            }
            PKey::Name(n) => {
                let v = self.field_value(e, Some(&n))?;
                let k = self.tmp();
                self.load_k(k, Value::Str(n));
                self.op(Op::DefE { o: this, k, v });
            }
            PKey::Comp(c) => {
                let k = self.ex(c, None)?;
                let anon = matches!(&e, Some(Expr::Fn(f)) if f.name.is_none()) || matches!(&e, Some(Expr::Class(c)) if c.name.is_none());
                let v = self.field_value(e, None)?;
                if anon {
                    self.op(Op::Name { f: v, k });
                }
                self.op(Op::DefE { o: this, k, v });
            }
        }
        Ok(())
    }
    fn field_value(&mut self, e: Option<Expr>, n: Option<&Str>) -> R<u16> {
        match e {
            Some(mut e) => {
                if let Some(n) = n {
                    name_it(&mut e, n);
                }
                self.ex(e, None)
            }
            None => {
                let t = self.tmp();
                self.op(Op::Undef { d: t });
                Ok(t)
            }
        }
    }

    /// Fine di un ciclo: torna a `top` se la condizione è vera.
    fn back(&mut self, c: Option<Expr>, top: u32) -> R<()> {
        self.op(Op::Tick);
        match c {
            Some(c) => {
                let mut v = Vec::new();
                self.test(c, true, &mut v)?;
                v.into_iter().for_each(|j| self.patch_to(j, top));
            }
            None => {
                self.op(Op::Jmp { to: top });
            }
        }
        Ok(())
    }

    #[inline(never)]
    fn for_loop(&mut self, f: For) -> R<()> {
        self.no_value();
        let m = (self.f().free, self.f().base);
        let env = f.scope.vars.iter().any(|d| d.cap);
        self.enter(f.scope, 0)?;
        let labels = core::mem::take(&mut self.f().labels);
        match f.init {
            Stmt::Expr(e) => self.effect(e)?,
            s => self.stmt(s)?,
        }
        if env {
            // il giro dopo ha variabili sue, con gli stessi valori
            self.op(Op::CopyEnv);
        }
        self.f().labels = labels;
        self.push_loop(true);
        // prima prova in testa, le altre in fondo
        let j = f.test.is_some().then(|| self.jmp());
        let top = self.here() as u32;
        self.stmt(f.body)?;
        self.conts();
        if env {
            self.op(Op::CopyEnv);
        }
        if let Some(s) = f.step {
            let m = self.f().free;
            self.effect(s)?;
            self.f().free = m;
        }
        if let Some(j) = j {
            self.patch(j);
        }
        self.back(f.test, top)?;
        self.breaks();
        self.leave();
        (self.f().free, self.f().base) = m;
        Ok(())
    }

    #[inline(never)]
    fn each(&mut self, e: Each) -> R<()> {
        self.no_value();
        let m = (self.f().free, self.f().base);
        let labels = core::mem::take(&mut self.f().labels);
        self.enter(e.scope, 0)?;
        let b = self.tmps(3);
        let (r, er, d) = (self.tmps(2), self.tmp(), self.tmp());
        self.f().base = self.f().free;
        let v = self.ex(e.over, None)?;
        self.op(match e.of {
            Of::In => Op::ForIn { b, a: v },
            Of::Of => Op::Iter { b, a: v },
            Of::Await => Op::IterA { b, a: v },
        });
        self.f().free = self.f().base;
        let Some(sc) = self.leave() else { return Ok(()) };
        self.op(Op::SaveEnv { d: er });
        self.f().labels = labels;
        self.push_loop(true);
        let top = self.here() as u32;
        self.op(Op::Tick);
        if e.of == Of::Await {
            self.op(Op::NextA { d, b });
            self.op(Op::Await { d, a: d });
            self.op(Op::ResJ { m: 0, d, a: d });
        } else {
            self.op(Op::NextJ { d, b });
        }
        let end = self.jmp();
        let from = self.here() as u32;
        let close = e.of != Of::In;
        if close {
            self.f().tg.push(Tgt::Iter { b, aw: e.of == Of::Await });
        }
        self.reopen(sc);
        match e.decl {
            Some(Dk::Var) | None => self.bind(e.pat, d, To::Set)?,
            Some(_) => self.bind(e.pat, d, To::Init)?,
        }
        self.stmt(e.body)?;
        self.leave();
        if close {
            self.f().tg.pop();
        }
        let to = self.here() as u32;
        self.conts();
        self.op(Op::Jmp { to: top });
        if close {
            let at = self.here() as u32;
            let lim = self.f().tg.len() + 1;
            self.handler(lim, Handler { from, to, at, reg: r + 1, env: er, fin: true });
            self.abort_iter(b, r, er, e.of == Of::Await);
        }
        self.patch(end);
        self.breaks();
        (self.f().free, self.f().base) = m;
        Ok(())
    }
    /// Errore o `return` di un generatore dentro un ciclo: chiude l'iteratore e prosegue l'uscita.
    fn abort_iter(&mut self, b: u16, r: u16, er: u16, aw: bool) {
        self.op(Op::IterAbort { b, r });
        if aw {
            // la chiusura si aspetta; se si usciva per un errore, vince quello
            let from = self.here() as u32;
            self.op(Op::Await { d: b + 1, a: b + 1 });
            let to = self.here() as u32;
            self.op(Op::EndFin { a: r });
            self.op(Op::NeedObj { a: b + 1 });
            let over = self.jmp();
            let at = self.here() as u32;
            self.f().c.tries.push(Handler { from, to, at, reg: b + 1, env: er, fin: false });
            self.op(Op::EndFin { a: r });
            self.op(Op::Throw { a: b + 1 });
            self.patch(over);
        } else {
            self.op(Op::EndFin { a: r });
        }
        let n = self.f().tg.len();
        self.unwind_ret(r + 1, n);
    }

    #[inline(never)]
    fn switch(&mut self, s: Switch) -> R<()> {
        self.no_value();
        let m = (self.f().free, self.f().base);
        let v = self.tmp();
        self.ex(s.on, Some(v))?;
        self.f().base = self.f().free;
        let mut sc = s.scope;
        let fns = core::mem::take(&mut sc.fns);
        let labels = core::mem::take(&mut self.f().labels);
        self.enter(sc, 0)?;
        self.hoist(fns)?;
        self.f().labels = labels;
        self.push_loop(false);
        let mut jumps = Vec::new();
        let mut bodies = Vec::new();
        for (t, b) in s.cases {
            match t {
                Some(t) => {
                    let m = self.f().free;
                    let b = self.rk(t)?;
                    self.op(Op::JSeq { t: true, a: v, b });
                    jumps.push(Some(self.jmp()));
                    self.f().free = m;
                }
                None => jumps.push(None),
            }
            bodies.push(b);
        }
        let other = self.jmp();
        let mut found = false;
        for (j, b) in jumps.into_iter().zip(bodies) {
            match j {
                Some(j) => self.patch(j),
                None => {
                    self.patch(other);
                    found = true;
                }
            }
            for x in b {
                self.stmt(x)?;
            }
        }
        if !found {
            self.patch(other);
        }
        self.breaks();
        self.leave();
        (self.f().free, self.f().base) = m;
        Ok(())
    }

    #[inline(never)]
    fn try_stmt(&mut self, t: Try) -> R<()> {
        self.no_value();
        let er = self.tmp();
        self.op(Op::SaveEnv { d: er });
        let r = self.tmps(2);
        self.f().base = self.f().free;
        if t.fin.is_some() {
            let env = self.f().envs;
            self.f().tg.push(Tgt::Fin { r, into: Vec::new(), outs: Vec::new(), ret: false, env });
        }
        let from = self.here() as u32;
        self.body(t.body)?;
        let to = self.here() as u32;
        if let Some((s, q, b)) = t.catch {
            let over = self.jmp();
            let x = self.tmp();
            let at = self.here() as u32;
            let lim = self.f().tg.len();
            self.handler(lim, Handler { from, to, at, reg: x, env: er, fin: false });
            let m = (self.f().free, self.f().base);
            self.enter(s, 0)?;
            self.no_value();
            if let Some(q) = q {
                self.bind(q, x, To::Init)?;
            }
            self.body(b)?;
            self.leave();
            (self.f().free, self.f().base) = m;
            self.patch(over);
        }
        let Some(fin) = t.fin else { return Ok(()) };
        let to = self.here() as u32;
        self.op(Op::Int { d: r, i: 0 });
        let j = self.jmp();
        let at = self.here() as u32;
        self.f().c.tries.push(Handler { from, to, at, reg: r + 1, env: er, fin: true });
        self.patch(j);
        let Some(Tgt::Fin { into, outs, ret, .. }) = self.f().tg.pop() else { return Ok(()) };
        self.patch_all(into);
        // il valore del programma non cambia per un `finally` finito normalmente
        let cv = self.f().cv;
        let keep = cv.map(|c| {
            let k = self.tmp();
            self.op(Op::Mov { d: k, a: c });
            k
        });
        self.f().base = self.f().free;
        self.no_value();
        self.body(fin)?;
        if let (Some(c), Some(k)) = (cv, keep) {
            self.op(Op::Mov { d: c, a: k });
        }
        self.op(Op::EndFin { a: r });
        let n = self.f().tg.len();
        let gen = self.f().c.fl & GEN as u32 != 0;
        for i in 0..outs.len() + 1 {
            if i == 0 && !(ret || gen) {
                continue;
            }
            let m = self.f().free;
            let k = self.kon(i as i32 + 2);
            self.op(Op::JSeq { t: false, a: r, b: k });
            self.f().free = m;
            let skip = self.jmp();
            if i == 0 {
                self.unwind_ret(r + 1, n);
            } else {
                let (t, cont) = outs[i - 1];
                self.unwind_jump(t, cont, n);
            }
            self.patch(skip);
        }
        Ok(())
    }

    /// Lega un modello (o un nome) al valore in `v`.
    #[inline(never)]
    fn bind(&mut self, q: Pat, v: u16, to: To) -> R<()> {
        match q {
            Pat::Id(n, p) => self.store(&n, v, to, p),
            Pat::To(e) => {
                let m = self.f().free;
                let p = self.place(e)?;
                self.set_place(&p, v)?;
                self.f().free = m;
                Ok(())
            }
            Pat::Obj(props, rest) => {
                self.op(Op::NeedVal { a: v });
                let m = self.f().free;
                // chiavi già prese, per `...resto`
                let mut taken = Vec::new();
                for (k, q, d) in props {
                    let m = self.f().free;
                    let mut key = None;
                    let (name, kr) = match k {
                        PKey::Name(n) => {
                            if rest.is_some() {
                                let t = self.tmp();
                                self.load_k(t, Value::Str(n.clone()));
                                taken.push(t);
                                key = Some(t);
                            }
                            (Some(n), 0)
                        }
                        PKey::Comp(e) => {
                            let t = self.tmp();
                            self.ex(e, Some(t))?;
                            self.op(Op::ToKey { d: t, a: t });
                            if rest.is_some() {
                                taken.push(t);
                                key = Some(t);
                            }
                            (None, t)
                        }
                        PKey::Priv(_) => return Err(String::new()),
                    };
                    let q = self.ahead(q, to);
                    let label = named(&q);
                    let place = if let Pat::To(_) = &q { true } else { false };
                    let (mut q, mut p) = (q, None);
                    if place {
                        if let Pat::To(e) = q {
                            p = Some(self.place(e)?);
                        }
                        q = Pat::Obj(Vec::new(), None);
                    }
                    // direttamente nel registro della variabile, se è una dichiarazione
                    let own = match &q {
                        Pat::Id(n, _) if to == To::Init && !place => self.born(n).filter(|r| *r != v),
                        _ => None,
                    };
                    let t = own.unwrap_or_else(|| self.tmp());
                    match &name {
                        Some(n) => self.get_field(t, v, n),
                        None => {
                            self.op(Op::GetE { d: t, o: v, i: kr });
                        }
                    }
                    self.default_to(d, t, label)?;
                    match p {
                        Some(p) => self.set_place(&p, t)?,
                        None => self.bind(q, t, to)?,
                    }
                    // le chiavi prese restano fino a `...resto`
                    self.f().free = key.map_or(m, |k| k + 1);
                }
                if let Some(q) = rest {
                    let (arr, b) = (self.tmp(), self.tmps(taken.len()));
                    for (i, t) in taken.iter().enumerate() {
                        self.op(Op::Mov { d: b + i as u16, a: *t });
                    }
                    self.op(Op::NewArr { d: arr, b, n: taken.len() as u16 });
                    self.op(Op::RestO { d: arr, a: v, x: arr });
                    self.bind(*q, arr, to)?;
                }
                self.f().free = m;
                Ok(())
            }
            Pat::Arr(items, rest) => {
                let m = self.f().free;
                let b = self.tmps(3);
                let (r, er) = (self.tmps(2), self.tmp());
                self.op(Op::Iter { b, a: v });
                self.op(Op::SaveEnv { d: er });
                let from = self.here() as u32;
                self.f().tg.push(Tgt::Iter { b, aw: false });
                for it in items {
                    let m = self.f().free;
                    let Some((q, d)) = it else {
                        let t = self.tmp();
                        self.op(Op::NextD { d: t, b });
                        self.f().free = m;
                        continue;
                    };
                    match self.ahead(q, to) {
                        Pat::To(e) => {
                            let label = if let Expr::Id(n, _) = &e { Some(n.clone()) } else { None };
                            let p = self.place(e)?;
                            let t = self.tmp();
                            self.op(Op::NextD { d: t, b });
                            self.default_to(d, t, label)?;
                            self.set_place(&p, t)?;
                        }
                        q => {
                            let t = self.tmp();
                            self.op(Op::NextD { d: t, b });
                            self.default_to(d, t, named(&q))?;
                            self.bind(q, t, to)?;
                        }
                    }
                    self.f().free = m;
                }
                if let Some(q) = rest {
                    let (mut q, mut place) = (self.ahead(*q, to), None);
                    let p = if let Pat::To(_) = &q { true } else { false };
                    if p {
                        if let Pat::To(e) = q {
                            place = Some(self.place(e)?);
                        }
                        q = Pat::Obj(Vec::new(), None);
                    }
                    let t = self.tmp();
                    self.op(Op::RestI { d: t, b });
                    match place {
                        Some(p) => self.set_place(&p, t)?,
                        None => self.bind(q, t, to)?,
                    }
                }
                self.f().tg.pop();
                let to = self.here() as u32;
                self.op(Op::IterClose { b });
                let over = self.jmp();
                let at = self.here() as u32;
                self.f().c.tries.push(Handler { from, to, at, reg: r + 1, env: er, fin: true });
                self.abort_iter(b, r, er, false);
                self.patch(over);
                self.f().free = m;
                Ok(())
            }
        }
    }
    fn default_to(&mut self, d: Option<Expr>, t: u16, label: Option<Str>) -> R<()> {
        if let Some(mut e) = d {
            if let Some(n) = label {
                name_it(&mut e, &n);
            }
            let j = self.op(Op::JDef { a: t, to: 0 });
            let raw = self.f().raw.replace(t);
            self.ex(e, Some(t))?;
            self.f().raw = raw;
            self.patch(j);
        }
        Ok(())
    }

    // ── Espressioni ───────────────────────────────────────────────────────────────────────

    /// Registro del risultato per chi lo scrive prima di aver letto tutto: mai una variabile.
    fn safe(&mut self, to: Option<u16>) -> u16 {
        match to {
            Some(r) if r >= self.f().base || self.f().raw == Some(r) => r,
            _ => self.tmp(),
        }
    }
    fn done(&mut self, d: u16, to: Option<u16>) -> u16 {
        match to {
            Some(t) if t != d => {
                self.op(Op::Mov { d: t, a: d });
                t
            }
            _ => d,
        }
    }
    /// Valuta per gli effetti: il valore non serve.
    #[inline(never)]
    fn effect(&mut self, e: Expr) -> R<()> {
        let m = self.f().free;
        match e {
            Expr::Upd(_, d, e) => {
                self.update(*e, d, None, true)?;
            }
            Expr::Seq(v) => {
                for e in v {
                    self.effect(e)?;
                }
            }
            Expr::Logic(op @ (Lop::And | Lop::Or), mut v) => {
                let last = v.pop();
                let mut out = Vec::new();
                for e in v {
                    self.test(e, op == Lop::Or, &mut out)?;
                }
                if let Some(e) = last {
                    self.effect(e)?;
                }
                self.patch_all(out);
            }
            Expr::Cond(v, last) => {
                let mut ends = Vec::new();
                for (c, a) in v {
                    let mut no = Vec::new();
                    self.test(c, false, &mut no)?;
                    self.effect(a)?;
                    ends.push(self.jmp());
                    self.patch_all(no);
                }
                self.effect(*last)?;
                self.patch_all(ends);
            }
            e => {
                self.ex(e, None)?;
            }
        }
        self.f().free = m;
        Ok(())
    }

    /// Salta (indirizzi in `out`) se la verità di `e` è `yes`, altrimenti prosegue.
    #[inline(never)]
    fn test(&mut self, e: Expr, yes: bool, out: &mut Vec<usize>) -> R<()> {
        let m = self.f().free;
        match e {
            Expr::Un(Uop::Not, e) => self.test(*e, !yes, out)?,
            Expr::Logic(op @ (Lop::And | Lop::Or), mut v) => {
                if (op == Lop::Or) == yes {
                    for e in v {
                        self.test(e, yes, out)?;
                    }
                } else {
                    let last = v.pop();
                    let mut skip = Vec::new();
                    for e in v {
                        self.test(e, !yes, &mut skip)?;
                    }
                    if let Some(e) = last {
                        self.test(e, yes, out)?;
                    }
                    self.patch_all(skip);
                }
            }
            Expr::Bin(mut b) if matches!(b.1.last(), Some((Bop::Lt | Bop::Le | Bop::Gt | Bop::Ge | Bop::Seq | Bop::Sne, _))) => {
                let Some((op, r)) = b.1.pop() else { return Ok(()) };
                let l = if b.1.is_empty() { b.0 } else { Expr::Bin(b) };
                let a = self.operand(l, &r)?;
                let b = self.rk(r)?;
                self.op(match op {
                    Bop::Lt => Op::JLt { t: yes, a, b },
                    Bop::Le => Op::JLe { t: yes, a, b },
                    Bop::Gt => Op::JGt { t: yes, a, b },
                    Bop::Ge => Op::JGe { t: yes, a, b },
                    Bop::Seq => Op::JSeq { t: yes, a, b },
                    _ => Op::JSeq { t: !yes, a, b },
                });
                out.push(self.jmp());
            }
            Expr::Bool(b) => {
                if b == yes {
                    out.push(self.jmp());
                }
            }
            e => {
                let a = self.ex(e, None)?;
                out.push(self.op(if yes { Op::JT { a, to: 0 } } else { Op::JF { a, to: 0 } }));
            }
        }
        self.f().free = m;
        Ok(())
    }

    /// Operando sinistro: se è una variabile che il destro modifica, se ne prende una copia.
    fn operand(&mut self, l: Expr, r: &Expr) -> R<u16> {
        let copy = matches!(&l, Expr::Id(n, _) if writes(r, n));
        if copy {
            let t = self.tmp();
            return self.ex(l, Some(t));
        }
        self.ex(l, None)
    }
    /// Costante o registro.
    fn rk(&mut self, e: Expr) -> R<u16> {
        let v = match &e {
            Expr::Num(n) => Some(Value::num(*n)),
            Expr::Str(s) => Some(Value::Str(self.atom(s))),
            Expr::Bool(b) => Some(Value::Bool(*b)),
            Expr::Null => Some(Value::Null),
            Expr::Undef => Some(Value::Undef),
            Expr::Un(Uop::Neg, x) => match &**x {
                Expr::Num(n) => Some(Value::num(-n)),
                _ => None,
            },
            _ => None,
        };
        if let Some(v) = v {
            let k = match v {
                Value::Bool(_) | Value::Null | Value::Undef => {
                    self.f().c.k.push(v);
                    self.f().c.k.len() - 1
                }
                v => self.k(v),
            };
            if k < KON as usize {
                return Ok(k as u16 | KON);
            }
        }
        self.ex(e, None)
    }
    fn atom(&mut self, s: &Str) -> Str {
        if s.as_str().len() <= 64 { self.atoms.of(s) } else { s.clone() }
    }

    fn this(&mut self, pos: u32) -> R<u16> {
        let n = self.atoms.get("this");
        let r = self.load(&n, pos, None, None, true)?;
        if self.outer.as_ref().is_some_and(|o| o.derived) || self.fs.iter().any(|f| derived(f.c.fl as u16)) {
            self.op(Op::ThisOk { a: r });
        }
        Ok(r)
    }

    fn get_field(&mut self, d: u16, o: u16, n: &Str) {
        if n.as_str() == "length" {
            self.op(Op::Len { d, o });
            return;
        }
        let n = self.atoms.of(n);
        if n.idx() != super::value::NO_IDX {
            let i = self.tmp();
            self.load_k(i, Value::num(n.idx() as f64));
            self.op(Op::GetE { d, o, i });
            return;
        }
        let k = self.key(&n) as u16;
        self.op(Op::GetF { d, o, k });
    }

    #[inline(never)]
    fn place(&mut self, e: Expr) -> R<Place> {
        Ok(match e {
            Expr::Id(n, p) => {
                let withs = self.find(&n, p).4;
                if withs.is_empty() {
                    return Ok(Place::Var(n, p));
                }
                let r = self.tmp();
                self.seek(&n, withs, r, None);
                Place::Ref(n, p, r)
            }
            Expr::Dot(o, n, p, _) => {
                let o = self.pinned(*o)?;
                self.at(p, p);
                Place::F(o, n)
            }
            Expr::Idx(b, p, _) => {
                let o = self.pinned(b.0)?;
                let i = self.tmp();
                self.ex(b.1, Some(i))?;
                self.at(p, p);
                Place::E(o, i)
            }
            Expr::Priv(o, n, p, _) => {
                let o = self.pinned(*o)?;
                let k = self.private(&n, p)?;
                self.at(p, p);
                Place::P(o, k)
            }
            Expr::Super(k) => Place::S(self.super_ref(*k)?),
            Expr::Paren(e) => self.place(*e)?,
            // `f() = 1`: si chiama e poi è un errore
            e => {
                self.effect(e)?;
                self.op(Op::BadTarget);
                Place::Var(self.atoms.get("undefined"), 0)
            }
        })
    }
    /// Un oggetto da riusare dopo aver valutato altro: mai il registro di una variabile che può cambiare.
    fn pinned(&mut self, e: Expr) -> R<u16> {
        match e {
            Expr::This(_) => self.ex(e, None),
            Expr::Id(..) => {
                let t = self.tmp();
                self.ex(e, Some(t))
            }
            e => self.ex(e, None),
        }
    }
    /// [dove si cerca, chiave, this] per `super.x`
    fn super_ref(&mut self, k: PKey) -> R<u16> {
        let b = self.tmps(3);
        let this = self.this(u32::MAX)?;
        self.op(Op::Mov { d: b + 2, a: this });
        let h = self.atoms.get("%home");
        self.load(&h, u32::MAX, Some(b), None, false)?;
        match k {
            PKey::Name(n) => {
                let n = self.atoms.of(&n);
                self.load_k(b + 1, Value::Str(n));
            }
            PKey::Comp(e) => {
                self.ex(e, Some(b + 1))?;
            }
            PKey::Priv(_) => return Err(String::new()),
        }
        self.op(Op::SuperF { d: b, a: b });
        Ok(b)
    }
    fn get_place(&mut self, p: &Place, to: Option<u16>) -> R<u16> {
        if let Place::Var(n, at) = p {
            return self.load(n, *at, to, None, false);
        }
        let d = to.unwrap_or_else(|| self.tmp());
        match p {
            Place::Ref(n, at, r) => self.load_ref(n, *at, *r, d, false)?,
            Place::F(o, n) => self.get_field(d, *o, n),
            Place::E(o, i) => {
                self.op(Op::KeyOf { i: *i, o: *o });
                self.op(Op::GetE { d, o: *o, i: *i });
            }
            Place::P(o, k) => {
                self.op(Op::GetP { d, o: *o, k: *k });
            }
            Place::S(b) => {
                self.op(Op::ToKey { d: b + 1, a: b + 1 });
                self.op(Op::GetS { d, b: *b });
            }
            Place::Var(..) => {}
        }
        Ok(d)
    }
    fn set_place(&mut self, p: &Place, v: u16) -> R<()> {
        match p {
            Place::Var(n, at) => return self.store(n, v, To::Set, *at),
            Place::Ref(n, at, r) => self.store_ref(n, v, *at, *r),
            Place::F(o, n) => {
                let k = self.key(n) as u16;
                self.op(Op::SetF { o: *o, k, v });
            }
            Place::E(o, i) => {
                self.op(Op::SetE { o: *o, i: *i, v });
            }
            Place::P(o, k) => {
                self.op(Op::SetP { o: *o, k: *k, v });
            }
            Place::S(b) => {
                self.op(Op::SetS { b: *b, v });
            }
        }
        Ok(())
    }

    #[inline(never)]
    fn update(&mut self, e: Expr, by: i8, to: Option<u16>, prefix: bool) -> R<u16> {
        let p = self.place(e)?;
        // `i++` su un registro: un'operazione sola
        if let Place::Var(n, at) = &p {
            if let (Loc::Reg(r), _, k, false, w) = self.find(n, *at) {
                if w.is_empty() && !matches!(k, Dk::Const | Dk::Own) {
                    let d = match (prefix, to) {
                        (false, _) => {
                            let d = to.filter(|t| *t != r).unwrap_or_else(|| self.tmp());
                            self.op(Op::Num { d, a: r });
                            self.op(Op::Inc { d: r, a: d, i: by as i16 });
                            d
                        }
                        (true, to) => {
                            self.op(Op::Inc { d: r, a: r, i: by as i16 });
                            to.map_or(r, |t| self.done(r, Some(t)))
                        }
                    };
                    return Ok(if !prefix { self.done(d, to) } else { d });
                }
            }
        }
        let d = self.safe(to);
        let t = self.tmp();
        let v = self.get_place(&p, Some(t))?;
        if prefix {
            self.op(Op::Inc { d, a: v, i: by as i16 });
            self.set_place(&p, d)?;
        } else {
            self.op(Op::Num { d, a: v });
            self.op(Op::Inc { d: t, a: d, i: by as i16 });
            self.set_place(&p, t)?;
        }
        Ok(self.done(d, to))
    }

    fn arith(op: Bop, d: u16, a: u16, b: u16) -> Op {
        match op {
            Bop::Add => Op::Add { d, a, b },
            Bop::Sub => Op::Sub { d, a, b },
            Bop::Mul => Op::Mul { d, a, b },
            Bop::Div => Op::Div { d, a, b },
            Bop::Mod => Op::Mod { d, a, b },
            Bop::Pow => Op::Pow { d, a, b },
            Bop::And => Op::And { d, a, b },
            Bop::Or => Op::Or { d, a, b },
            Bop::Xor => Op::Xor { d, a, b },
            Bop::Shl => Op::Shl { d, a, b },
            Bop::Shr => Op::Shr { d, a, b },
            Bop::Ushr => Op::Ushr { d, a, b },
            Bop::Lt => Op::Lt { d, a, b },
            Bop::Le => Op::Le { d, a, b },
            Bop::Gt => Op::Gt { d, a, b },
            Bop::Ge => Op::Ge { d, a, b },
            Bop::Eq => Op::Eq { d, a, b },
            Bop::Ne => Op::Ne { d, a, b },
            Bop::Seq => Op::Seq { d, a, b },
            Bop::Sne => Op::Sne { d, a, b },
            Bop::InstOf => Op::InstOf { d, a, b },
            Bop::In => Op::In { d, a, b },
        }
    }

    /// Valuta un'espressione. Con `to` il risultato è lì; senza, dove capita (anche nel registro di una variabile).
    fn ex(&mut self, e: Expr, to: Option<u16>) -> R<u16> {
        self.deeper()?;
        let m = self.f().free;
        let r = self.ex1(e, to)?;
        // i temporanei oltre il risultato si riusano
        self.f().free = if to.is_none() && r >= m { r + 1 } else { m };
        Ok(r)
    }
    fn lit(&mut self, v: Value, to: Option<u16>) -> R<u16> {
        let d = to.unwrap_or_else(|| self.tmp());
        self.load_k(d, v);
        Ok(d)
    }
    #[inline(never)]
    fn text(&mut self, strs: Vec<Str>, exprs: Vec<Expr>, to: Option<u16>) -> R<u16> {
        let d = to.unwrap_or_else(|| self.tmp());
        let m = self.f().free;
        let mut n = 0;
        let mut ex = exprs.into_iter();
        for s in strs {
            if s.units() > 0 {
                let t = self.tmp();
                let s = self.atom(&s);
                self.load_k(t, Value::Str(s));
                n += 1;
            }
            if let Some(e) = ex.next() {
                let t = self.tmp();
                self.ex(e, Some(t))?;
                self.op(Op::ToStr { d: t, a: t });
                n += 1;
            }
        }
        self.op(Op::Cat { d, b: m, n });
        Ok(d)
    }
    #[inline(never)]
    fn tagged(&mut self, t: Box<(Expr, Vec<Option<Str>>, Vec<Str>, Vec<Expr>, u32)>, to: Option<u16>) -> R<u16> {
        let (f, cooked, raw, exprs, pos) = *t;
        let d = to.unwrap_or_else(|| self.tmp());
        let b = self.tmps(2);
        let end = self.callee(f, b, pos)?;
        let t = self.tmp();
        let k = self.f().c.strs.len() as u32;
        self.f().c.strs.push((cooked, raw));
        self.op(Op::TplObj { d: t, k });
        let n = exprs.len() + 1;
        for e in exprs {
            let t = self.tmp();
            self.ex(e, Some(t))?;
        }
        self.at(pos, end);
        self.op(Op::Call { d, b, n: n as u16 });
        Ok(d)
    }
    #[inline(never)]
    fn binary(&mut self, b: Box<(Expr, Vec<(Bop, Expr)>)>, to: Option<u16>) -> R<u16> {
        let (first, rest) = *b;
        let n = rest.len();
        let d = match to {
            Some(t) if n == 1 => t,
            to => self.safe(to),
        };
        let mut l = Err(first);
        for (op, r) in rest {
            let m = self.f().free;
            let a = match l {
                Err(e) => self.operand(e, &r)?,
                Ok(a) => a,
            };
            let b = self.rk(r)?;
            self.op(Self::arith(op, d, a, b));
            self.f().free = m;
            l = Ok(d);
        }
        Ok(self.done(d, to))
    }
    #[inline(never)]
    fn logic(&mut self, op: Lop, v: Vec<Expr>, to: Option<u16>) -> R<u16> {
        let d = self.safe(to);
        let n = v.len();
        let mut ends = Vec::new();
        for (i, e) in v.into_iter().enumerate() {
            self.ex(e, Some(d))?;
            if i + 1 < n {
                ends.push(self.op(match op {
                    Lop::And => Op::JF { a: d, to: 0 },
                    Lop::Or => Op::JT { a: d, to: 0 },
                    Lop::Nil => Op::JNotNil { a: d, to: 0 },
                }));
            }
        }
        self.patch_all(ends);
        Ok(self.done(d, to))
    }
    #[inline(never)]
    fn assign(&mut self, b: Box<(Pat, Expr)>, to: Option<u16>) -> R<u16> {
        let (q, mut e) = *b;
        if let Pat::Id(n, _) = &q {
            name_it(&mut e, n);
        }
        match self.ahead(q, To::Set) {
            Pat::Id(n, p) => {
                let (loc, _, k, check, w) = self.find(&n, p);
                let r = match loc {
                    Loc::Reg(r) if !check && w.is_empty() && !matches!(k, Dk::Const | Dk::Own) && !matches!(e, Expr::Yield(..) | Expr::Await(_)) => Some(r),
                    _ => to,
                };
                // la lettura di una variabile non ancora inizializzata va fatta prima
                let v = self.ex(e, r)?;
                self.store(&n, v, To::Set, p)?;
                Ok(self.done(v, to))
            }
            Pat::To(t) => {
                let p = self.place(t)?;
                let v = self.ex(e, to)?;
                self.set_place(&p, v)?;
                Ok(v)
            }
            q => {
                // si scompone una copia: il modello può cambiare la variabile di partenza
                let t = self.safe(to);
                self.ex(e, Some(t))?;
                self.bind(q, t, To::Set)?;
                Ok(self.done(t, to))
            }
        }
    }
    #[inline(never)]
    fn assign_op(&mut self, op: Bop, b: Box<(Expr, Expr)>, to: Option<u16>) -> R<u16> {
        let (t, e) = *b;
        if let Expr::Id(n, p) = &t {
            if let (Loc::Reg(r), _, k, false, w) = self.find(n, *p) {
                if w.is_empty() && !matches!(k, Dk::Const | Dk::Own) {
                    let a = self.operand(Expr::Id(n.clone(), *p), &e)?;
                    let b = self.rk(e)?;
                    self.op(Self::arith(op, r, a, b));
                    return Ok(self.done(r, to));
                }
            }
        }
        let p = self.place(t)?;
        let d = self.safe(to);
        let a = self.tmp();
        let a = self.get_place(&p, Some(a))?;
        let b = self.rk(e)?;
        self.op(Self::arith(op, d, a, b));
        self.set_place(&p, d)?;
        Ok(self.done(d, to))
    }
    #[inline(never)]
    fn assign_logic(&mut self, op: Lop, b: Box<(Expr, Expr)>, to: Option<u16>) -> R<u16> {
        let (t, mut e) = *b;
        if let Expr::Id(n, _) = &t {
            name_it(&mut e, n);
        }
        let p = self.place(t)?;
        let d = self.safe(to);
        self.get_place(&p, Some(d))?;
        let j = self.op(match op {
            Lop::And => Op::JF { a: d, to: 0 },
            Lop::Or => Op::JT { a: d, to: 0 },
            Lop::Nil => Op::JNotNil { a: d, to: 0 },
        });
        self.ex(e, Some(d))?;
        self.set_place(&p, d)?;
        self.patch(j);
        Ok(self.done(d, to))
    }
    #[inline(never)]
    fn new(&mut self, c: Box<Call>, to: Option<u16>) -> R<u16> {
        let c = *c;
        let d = to.unwrap_or_else(|| self.tmp());
        let b = self.tmps(2);
        self.ex(c.f, Some(b))?;
        self.op(Op::Mov { d: b + 1, a: b });
        match self.args(c.args)? {
            Some(n) => {
                self.at(c.at.0, c.at.1);
                self.op(Op::New { d, b, n });
            }
            None => {
                self.at(c.at.0, c.at.1);
                self.op(Op::NewA { d, b });
            }
        }
        Ok(d)
    }
    #[inline(never)]
    fn super_call(&mut self, args: Vec<Expr>, pos: u32, to: Option<u16>) -> R<u16> {
        let d = self.tmp();
        let b = self.tmps(2);
        let (f, nt, this) = (self.atoms.get("%fn"), self.atoms.get("new.target"), self.atoms.get("this"));
        let fr = self.tmp();
        self.load(&f, u32::MAX, Some(fr), None, true)?;
        self.op(Op::SuperF { d: b, a: fr });
        self.load(&nt, u32::MAX, Some(b + 1), None, true)?;
        self.f().free = b + 2;
        let n = self.args(args)?;
        self.at(pos, pos + 5);
        match n {
            Some(n) => self.op(Op::New { d, b, n }),
            None => self.op(Op::NewA { d, b }),
        };
        let (loc, up, ..) = self.find(&this, u32::MAX);
        let t = self.get_loc(loc, up, b);
        self.op(Op::ThisNew { a: t });
        self.store(&this, d, To::Init, 0)?;
        self.load(&f, u32::MAX, Some(b + 1), None, true)?;
        self.op(Op::InitF { f: b + 1, t: d });
        Ok(self.done(d, to))
    }
    #[inline(never)]
    fn yields(&mut self, e: Option<Box<Expr>>, star: bool, to: Option<u16>) -> R<u16> {
        let d = self.tmp();
        let a = match e {
            Some(e) => self.ex(*e, None)?,
            None => {
                self.op(Op::Undef { d });
                d
            }
        };
        if star {
            self.delegate(d, a);
        } else {
            let a = if self.f().c.fl as u16 & ASYNC != 0 {
                self.op(Op::Await { d, a });
                d
            } else {
                a
            };
            self.op(Op::Yield { d, a });
        }
        Ok(self.done(d, to))
    }
    #[inline(never)]
    fn choice(&mut self, v: Vec<(Expr, Expr)>, last: Box<Expr>, to: Option<u16>) -> R<u16> {
        let d = to.unwrap_or_else(|| self.tmp());
        let mut ends = Vec::new();
        for (c, a) in v {
            let mut no = Vec::new();
            self.test(c, false, &mut no)?;
            self.ex(a, Some(d))?;
            ends.push(self.jmp());
            self.patch_all(no);
        }
        self.ex(*last, Some(d))?;
        self.patch_all(ends);
        Ok(d)
    }
    fn ex1(&mut self, e: Expr, to: Option<u16>) -> R<u16> {
        match e {
            Expr::Num(n) => self.lit(Value::num(n), to),
            Expr::Str(s) => {
                let s = self.atom(&s);
                self.lit(Value::Str(s), to)
            }
            Expr::Big(s) => {
                let b = super::bigint::Big::parse(s.as_str()).ok_or("Invalid BigInt syntax")?;
                self.lit(Value::Big(Rc::new(b)), to)
            }
            Expr::Undef => self.lit(Value::Undef, to),
            Expr::Bool(v) => {
                let d = to.unwrap_or_else(|| self.tmp());
                self.op(Op::Bool { d, v });
                Ok(d)
            }
            Expr::Null | Expr::Hole => {
                let d = to.unwrap_or_else(|| self.tmp());
                self.op(Op::Null { d });
                Ok(d)
            }
            Expr::Re(r) => {
                let d = to.unwrap_or_else(|| self.tmp());
                let k = self.f().c.regex.len() as u32;
                self.f().c.regex.push(r);
                self.op(Op::Regex { d, k });
                Ok(d)
            }
            Expr::Id(n, p) => self.load(&n, p, to, None, false),
            Expr::This(p) => {
                let r = self.this(p)?;
                Ok(self.done(r, to))
            }
            Expr::NewTarget => {
                let n = self.atoms.get("new.target");
                self.load(&n, u32::MAX, to, None, true)
            }
            Expr::Meta => {
                let d = to.unwrap_or_else(|| self.tmp());
                self.op(Op::Meta { d });
                Ok(d)
            }
            Expr::Paren(e) => self.ex1(*e, to),
            Expr::Tpl(strs, exprs) => self.text(strs, exprs, to),
            Expr::Tag(t) => self.tagged(t, to),
            Expr::Arr(v) => {
                let d = self.safe(to);
                self.array(v, d)?;
                Ok(self.done(d, to))
            }
            Expr::Obj(v) => {
                let d = self.safe(to);
                self.op(Op::NewObj { d });
                for p in v {
                    let m = self.f().free;
                    self.prop(p, d)?;
                    self.f().free = m;
                }
                Ok(self.done(d, to))
            }
            Expr::Fn(f) => {
                let d = to.unwrap_or_else(|| self.tmp());
                self.closure(f, d)?;
                Ok(d)
            }
            Expr::Class(c) => {
                let r = self.class(c, None)?;
                Ok(self.done(r, to))
            }
            Expr::Un(op, e) => self.unary(op, *e, to),
            Expr::Upd(prefix, by, e) => self.update(*e, by, to, prefix),
            Expr::Bin(b) => self.binary(b, to),
            Expr::Logic(op, v) => self.logic(op, v, to),
            Expr::Cond(v, last) => self.choice(v, last, to),
            Expr::Seq(mut v) => {
                let last = v.pop().unwrap_or(Expr::Undef);
                for e in v {
                    self.effect(e)?;
                }
                self.ex(last, to)
            }
            Expr::Asg(b) => self.assign(b, to),
            Expr::AsgOp(op, b) => self.assign_op(op, b, to),
            Expr::AsgLogic(op, b) => self.assign_logic(op, b, to),
            Expr::Call(c) => self.call(*c, to),
            Expr::New(c) => self.new(c, to),
            Expr::SuperCall(args, pos) => self.super_call(args, pos, to),
            Expr::Dot(o, n, p, opt) => {
                let d = to.unwrap_or_else(|| self.tmp());
                let o = self.ex(*o, None)?;
                self.opt(o, opt);
                self.at(p, p);
                self.get_field(d, o, &n);
                Ok(d)
            }
            Expr::Idx(b, p, opt) => {
                let d = to.unwrap_or_else(|| self.tmp());
                let o = self.operand(b.0, &b.1)?;
                self.opt(o, opt);
                let i = self.ex(b.1, None)?;
                self.at(p, p);
                self.op(Op::GetE { d, o, i });
                Ok(d)
            }
            Expr::Priv(o, n, p, opt) => {
                let d = to.unwrap_or_else(|| self.tmp());
                let o = self.ex(*o, None)?;
                self.opt(o, opt);
                let k = self.private(&n, p)?;
                self.op(Op::GetP { d, o, k });
                Ok(d)
            }
            Expr::PrivIn(n, o) => {
                let d = to.unwrap_or_else(|| self.tmp());
                let o = self.ex(*o, None)?;
                let k = self.private(&n, u32::MAX)?;
                self.op(Op::HasP { d, o, k });
                Ok(d)
            }
            Expr::Super(k) => {
                let d = to.unwrap_or_else(|| self.tmp());
                let b = self.super_ref(*k)?;
                self.op(Op::GetS { d, b });
                Ok(d)
            }
            Expr::Chain(e) => {
                let d = self.safe(to);
                self.f().chains.push(Vec::new());
                self.ex(*e, Some(d))?;
                self.end_chain(d, false);
                Ok(self.done(d, to))
            }
            Expr::Spread(e) => self.ex(*e, to),
            Expr::Yield(e, star) => self.yields(e, star, to),
            Expr::Await(e) => {
                let d = self.tmp();
                let a = self.ex(*e, None)?;
                self.op(Op::Await { d, a });
                Ok(self.done(d, to))
            }
            Expr::Import(x) => {
                let d = to.unwrap_or_else(|| self.tmp());
                let b = self.tmps(2);
                self.ex(x.0, Some(b))?;
                self.ex(x.1.unwrap_or(Expr::Undef), Some(b + 1))?;
                self.op(Op::Import { d, b });
                Ok(d)
            }
        }
    }
    fn opt(&mut self, o: u16, opt: bool) {
        if opt {
            let j = self.op(Op::JNil { a: o, to: 0 });
            if let Some(c) = self.f().chains.last_mut() {
                c.push(j);
            }
        }
    }
    fn end_chain(&mut self, d: u16, del: bool) {
        let v = self.f().chains.pop().unwrap_or_default();
        if !v.is_empty() {
            let over = self.jmp();
            self.patch_all(v);
            self.op(if del { Op::Bool { d, v: true } } else { Op::Undef { d } });
            self.patch(over);
        }
    }

    /// `yield* a`: gira le richieste all'iteratore interno.
    fn delegate(&mut self, d: u16, a: u16) {
        let aw = self.f().c.fl as u16 & ASYNC != 0;
        let b = self.tmps(3);
        // richiesta: tipo (0 avanti, 1 errore, 2 fine) e valore
        let q = self.tmps(2);
        self.op(if aw { Op::IterA { b, a } } else { Op::Iter { b, a } });
        self.op(Op::Plain { b });
        self.op(Op::Int { d: q, i: 0 });
        self.op(Op::Undef { d: q + 1 });
        let top = self.here() as u32;
        self.op(Op::Ask { d, b, q });
        if aw {
            self.op(Op::Await { d, a: d });
        }
        self.op(Op::ResJ { m: 1 + aw as u8, d: b + 2, a: d });
        let end = self.jmp();
        self.op(Op::YieldR { d: q, a: if aw { b + 2 } else { d } });
        self.op(Op::Jmp { to: top });
        self.patch(end);
        self.op(Op::Mov { d, a: b + 2 });
        let m = self.f().free;
        let k = self.kon(2);
        self.op(Op::JSeq { t: false, a: q, b: k });
        self.f().free = m;
        let skip = self.jmp();
        let n = self.f().tg.len();
        self.unwind_ret(d, n);
        self.patch(skip);
    }

    #[inline(never)]
    fn unary(&mut self, op: Uop, e: Expr, to: Option<u16>) -> R<u16> {
        // `!0`, `!1`, `void 0`, `-1`: i minificatori li usano ovunque
        if let Expr::Num(n) = e {
            match op {
                Uop::Not => return self.ex(Expr::Bool(n == 0.0 || n.is_nan()), to),
                Uop::Neg => return self.lit(Value::num(-n), to),
                Uop::Void => return self.lit(Value::Undef, to),
                _ => {}
            }
        }
        let d = to.unwrap_or_else(|| self.tmp());
        match op {
            Uop::Void => {
                self.effect(e)?;
                self.op(Op::Undef { d });
            }
            Uop::Typeof => {
                let a = match e {
                    Expr::Id(n, p) => self.load(&n, p, None, None, true)?,
                    e => self.ex(e, None)?,
                };
                self.op(Op::Typeof { d, a });
            }
            Uop::Delete => self.delete(e, d)?,
            Uop::Not => {
                let a = self.ex(e, None)?;
                self.op(Op::Not { d, a });
            }
            Uop::Neg => {
                let a = self.ex(e, None)?;
                self.op(Op::Neg { d, a });
            }
            Uop::Plus => {
                let a = self.ex(e, None)?;
                self.op(Op::Plus { d, a });
            }
            Uop::BitNot => {
                let a = self.ex(e, None)?;
                self.op(Op::BitNot { d, a });
            }
        }
        Ok(d)
    }
    #[inline(never)]
    fn delete(&mut self, e: Expr, d: u16) -> R<()> {
        match e {
            Expr::Dot(o, n, _, opt) => {
                let o = self.ex(*o, None)?;
                self.opt(o, opt);
                let i = self.tmp();
                let n = self.atoms.of(&n);
                self.load_k(i, Value::Str(n));
                self.op(Op::DelE { d, o, i });
            }
            Expr::Idx(b, _, opt) => {
                let o = self.operand(b.0, &b.1)?;
                self.opt(o, opt);
                let i = self.ex(b.1, None)?;
                self.op(Op::DelE { d, o, i });
            }
            Expr::Chain(e) => {
                self.f().chains.push(Vec::new());
                self.delete(*e, d)?;
                self.end_chain(d, true);
            }
            Expr::Paren(e) => self.delete(*e, d)?,
            Expr::Id(n, p) => {
                let (loc, _, _, _, withs) = self.find(&n, p);
                let mut ends = Vec::new();
                for (l, u, _) in withs {
                    let m = self.f().free;
                    let (t, w, i) = (self.tmp(), self.tmp(), self.tmp());
                    let w = self.get_loc(l, u, w);
                    let k = self.key(&n) as u16;
                    self.op(Op::HasW { d: t, o: w, k });
                    let no = self.op(Op::JF { a: t, to: 0 });
                    self.load_k(i, Value::Str(n.clone()));
                    self.op(Op::DelE { d, o: w, i });
                    ends.push(self.jmp());
                    self.patch(no);
                    self.f().free = m;
                }
                if let Loc::Glob = loc {
                    let k = self.key(&n) as u32;
                    self.op(Op::DelG { d, k });
                } else {
                    self.op(Op::Bool { d, v: false });
                }
                self.patch_all(ends);
            }
            Expr::Super(k) => {
                self.super_ref(*k)?;
                self.op(Op::BadDelete);
            }
            e => {
                self.effect(e)?;
                self.op(Op::Bool { d, v: true });
            }
        }
        Ok(())
    }

    /// Funzione in `b` e `this` in `b + 1`.
    #[inline(never)]
    fn callee(&mut self, f: Expr, b: u16, pos: u32) -> R<u32> {
        let _ = pos;
        let mut end = 0;
        match f {
            Expr::Dot(o, n, p, opt) => {
                self.ex(*o, Some(b + 1))?;
                self.opt(b + 1, opt);
                self.at(p, p);
                self.get_field(b, b + 1, &n);
                end = p + n.as_str().len() as u32;
            }
            Expr::Idx(x, p, opt) => {
                self.ex(x.0, Some(b + 1))?;
                self.opt(b + 1, opt);
                let i = self.ex(x.1, None)?;
                self.at(p, p);
                self.op(Op::GetE { d: b, o: b + 1, i });
            }
            Expr::Priv(o, n, p, opt) => {
                self.ex(*o, Some(b + 1))?;
                self.opt(b + 1, opt);
                let k = self.private(&n, p)?;
                self.op(Op::GetP { d: b, o: b + 1, k });
            }
            Expr::Super(k) => {
                let r = self.super_ref(*k)?;
                self.op(Op::GetS { d: b, b: r });
                self.op(Op::Mov { d: b + 1, a: r + 2 });
            }
            Expr::Id(n, p) => {
                self.op(Op::Undef { d: b + 1 });
                self.load(&n, p, Some(b), Some(b + 1), false)?;
                end = p + n.as_str().len() as u32;
            }
            // `(a?.b)()` tiene il suo `this`
            Expr::Chain(e) => {
                self.f().chains.push(Vec::new());
                self.op(Op::Undef { d: b + 1 });
                self.callee(*e, b, pos)?;
                self.end_chain(b, false);
            }
            Expr::Paren(e) => return self.callee(*e, b, pos),
            f => {
                self.ex(f, Some(b))?;
                self.op(Op::Undef { d: b + 1 });
            }
        }
        self.f().free = b + 2;
        Ok(end)
    }
    /// Argomenti nei registri che seguono; con uno spread, un array solo (`None`).
    fn args(&mut self, args: Vec<Expr>) -> R<Option<u16>> {
        if args.iter().any(|a| matches!(a, Expr::Spread(_))) {
            let t = self.tmp();
            match args.first() {
                // il costruttore di serie passa i suoi argomenti così come sono
                Some(Expr::Spread(e)) if matches!(&**e, Expr::Id(n, _) if n.as_str() == "%a") => {
                    let n = self.atoms.get("%a");
                    self.load(&n, 0, Some(t), None, false)?;
                }
                _ => {
                    self.array(args, t)?;
                }
            }
            return Ok(None);
        }
        let n = args.len();
        for a in args {
            let t = self.tmp();
            self.ex(a, Some(t))?;
        }
        Ok(Some(n as u16))
    }
    #[inline(never)]
    fn call(&mut self, mut c: Call, to: Option<u16>) -> R<u16> {
        let d = to.unwrap_or_else(|| self.tmp());
        let b = self.tmps(2);
        let name = if let Expr::Id(n, _) = &c.f { n.as_str() } else { "" };
        let direct = name == "eval";
        match name {
            // nel codice del motore: `$call(f, this, …)` chiama con quel `this`, `$put(o, k, v)` crea una proprietà
            "$call" | "$put" if self.src.hidden && c.args.len() > 1 => {
                let put = name == "$put";
                let rest = c.args.split_off(2);
                for (i, e) in c.args.drain(..).enumerate() {
                    self.ex(e, Some(b + i as u16))?;
                }
                c.args = rest;
                if put {
                    let v = self.ex(c.args.pop().unwrap_or(Expr::Undef), None)?;
                    self.op(Op::DefE { o: b, k: b + 1, v });
                    return Ok(d);
                }
            }
            _ => {
                self.callee(c.f, b, c.at.0)?;
                self.opt(b, c.opt);
            }
        }
        let n = self.args(c.args)?;
        self.at(c.at.0, c.at.1);
        match n {
            Some(n) if direct => {
                let k = self.site(0);
                self.op(Op::CallEval { d, b, n });
                self.op(Op::Jmp { to: k });
            }
            Some(n) => {
                self.op(Op::Call { d, b, n });
            }
            None if direct => {
                let k = self.site(0);
                self.op(Op::CallEval { d, b, n: u16::MAX });
                self.op(Op::Jmp { to: k });
            }
            None => {
                self.op(Op::CallA { d, b });
            }
        }
        Ok(d)
    }
    /// Gli ambiti aperti, per il codice di un `eval` diretto (o per chi si ferma alla riga `line`).
    fn site(&mut self, line: u32) -> u32 {
        let scope = self.around();
        let c = &mut self.f().c;
        let fl = scope.fl & !STRICT | c.fl as u16 & STRICT;
        c.evals.push(Site { scope, fl, line });
        c.evals.len() as u32 - 1
    }

    #[inline(never)]
    fn array(&mut self, v: Vec<Expr>, d: u16) -> R<()> {
        const STEP: usize = 32;
        let m = self.f().free;
        let mut open = false;
        let mut n = 0usize;
        let flush = |me: &mut Self, open: &mut bool, n: &mut usize| {
            if !*open {
                me.op(Op::NewArr { d, b: m, n: *n as u16 });
            } else if *n > 0 {
                me.op(Op::Push { a: d, b: m, n: *n as u16 });
            }
            (*open, *n) = (true, 0);
            me.f().free = m;
        };
        for e in v {
            match e {
                Expr::Hole => {
                    flush(self, &mut open, &mut n);
                    self.op(Op::PushHole { a: d });
                }
                Expr::Spread(e) => {
                    flush(self, &mut open, &mut n);
                    let a = self.ex(*e, None)?;
                    self.op(Op::Spread { a: d, v: a });
                    self.f().free = m;
                }
                e => {
                    let t = self.tmp();
                    self.ex(e, Some(t))?;
                    n += 1;
                    if n == STEP {
                        flush(self, &mut open, &mut n);
                    }
                }
            }
        }
        if n > 0 || !open {
            flush(self, &mut open, &mut n);
        }
        self.f().free = m;
        Ok(())
    }

    fn key_reg(&mut self, k: PKey) -> R<u16> {
        match k {
            PKey::Name(n) => {
                let t = self.tmp();
                let n = self.atoms.of(&n);
                self.load_k(t, Value::Str(n));
                Ok(t)
            }
            PKey::Comp(e) => {
                let t = self.tmp();
                self.ex(e, Some(t))?;
                self.op(Op::ToKey { d: t, a: t });
                Ok(t)
            }
            PKey::Priv(n) => self.load(&n, u32::MAX, None, None, false),
        }
    }
    #[inline(never)]
    fn prop(&mut self, p: Prop, d: u16) -> R<()> {
        match p {
            Prop::Kv(PKey::Name(n), mut e) => {
                name_it(&mut e, &n);
                let v = self.ex(e, None)?;
                let n = self.atoms.of(&n);
                if n.idx() == super::value::NO_IDX {
                    let k = self.key(&n) as u16;
                    self.op(Op::DefK { o: d, k, v });
                } else {
                    let k = self.tmp();
                    self.load_k(k, Value::Str(n));
                    self.op(Op::DefE { o: d, k, v });
                }
            }
            Prop::Kv(k, e) => {
                let k = self.key_reg(k)?;
                let anon = matches!(&e, Expr::Fn(f) if f.name.is_none()) || matches!(&e, Expr::Class(c) if c.name.is_none());
                let v = self.ex(e, None)?;
                if anon {
                    self.op(Op::Name { f: v, k });
                }
                self.op(Op::DefE { o: d, k, v });
            }
            Prop::Spread(e) => {
                let a = self.ex(e, None)?;
                self.op(Op::CopyO { o: d, a });
            }
            Prop::Proto(e) => {
                let a = self.ex(e, None)?;
                self.op(Op::Proto { o: d, a });
            }
            Prop::Fn(k, kind, f) => {
                let k = self.key_reg(k)?;
                let r = self.tmp();
                self.closure(f, r)?;
                self.op(Op::DefM { fl: kind << 1 | 1, o: d, k, f: r });
            }
            Prop::Cover(..) => return Err(String::new()),
        }
        Ok(())
    }

    #[inline(never)]
    fn class(&mut self, c: Box<Class>, label: Option<Str>) -> R<u16> {
        let m = self.f().base;
        // [costruttore (o genitore), prototipo]
        let b = self.tmps(2);
        let label = label.or(c.label).or(c.name.clone());
        let from = self.here() as u32;
        let mut s = c.scope;
        s.fns.clear();
        let priv_names: Vec<Str> = s.vars.iter().filter(|d| d.name.as_str().starts_with('#')).map(|d| d.name.clone()).collect();
        self.enter(s, 0)?;
        for n in priv_names {
            let t = self.tmp();
            let k = self.key(&n) as u32;
            self.op(Op::NewPriv { d: t, k });
            self.store(&n, t, To::Init, 0)?;
        }
        let h = c.parent.is_some();
        if let Some(p) = c.parent {
            self.ex(p, Some(b))?;
        }
        let ctor = c.ctor.unwrap_or_else(|| self.default_ctor(h, c.pos));
        let f = self.fun(ctor, Some(label.unwrap_or_else(|| "".into())))?;
        let Ok(k) = u16::try_from(self.f().c.fns.len()) else { return Err(LARGE.into()) };
        self.f().c.fns.push(Fun { start: c.pos, end: c.end, ..f }.into());
        self.at(c.pos, c.pos);
        self.op(Op::Class { h, b, k });
        for x in c.members {
            self.deeper()?;
            let m = self.f().free;
            match x {
                Member::Fn { stat, key, kind, f } => {
                    let o = if stat { b } else { b + 1 };
                    let private = matches!(key, PKey::Priv(_));
                    let k = self.key_reg(key)?;
                    let r = self.tmp();
                    self.closure(f, r)?;
                    if private {
                        self.op(Op::SetHome { f: r, o });
                        self.op(Op::DefPM { fl: kind, o, k, f: r });
                    } else {
                        self.op(Op::DefM { fl: kind << 1, o, k, f: r });
                    }
                }
                Member::Hold(_, h, _, f) => {
                    let r = self.tmp();
                    self.closure(f, r)?;
                    self.op(Op::SetHome { f: r, o: b + 1 });
                    self.store(&h, r, To::Init, 0)?;
                }
                Member::Key(h, e) => {
                    let r = self.key_reg(PKey::Comp(e))?;
                    self.store(&h, r, To::Init, 0)?;
                }
            }
            self.f().free = m;
        }
        if let Some(n) = &c.name {
            self.store(n, b, To::Init, 0)?;
        }
        if let Some(f) = c.inst {
            let r = self.tmp();
            self.closure(f, r)?;
            self.op(Op::Fields { c: b, f: r });
        }
        if let Some(f) = c.stat {
            let r = self.tmps(2);
            self.closure(f, r)?;
            self.op(Op::SetHome { f: r, o: b });
            self.op(Op::Mov { d: r + 1, a: b });
            self.op(Op::Call { d: r, b: r, n: 0 });
        }
        self.leave();
        let to = self.here() as u32;
        let f = self.f();
        if f.c.fl & STRICT as u32 == 0 {
            f.c.strict.push((from, to));
        }
        (f.free, f.base) = (b + 1, m);
        Ok(b)
    }
    /// `constructor(...a) { super(...a) }`
    fn default_ctor(&mut self, derived: bool, pos: u32) -> Box<Func> {
        let mut scope = Scope::default();
        let (mut rest, mut body) = (None, Vec::new());
        if derived {
            for n in ["%a", "this", "%fn", "new.target"] {
                let n = self.atoms.get(n);
                scope.map.add(n.clone(), Value::Int(scope.vars.len() as i32), 0);
                scope.vars.push(Decl { kind: if n.as_str() == "%a" { Dk::Param } else { Dk::Hidden }, name: n, cap: false, end: 0, early: false, soft: false });
            }
            let a = self.atoms.get("%a");
            rest = Some(Pat::Id(a.clone(), 0));
            body.push(Stmt::Expr(Expr::SuperCall(alloc::vec![Expr::Spread(Box::new(Expr::Id(a, 0)))], pos)));
        }
        let inside = Inside::Tree(Box::new(Tree { rest, scope, body, ..Tree::default() }));
        Box::new(Func { name: None, fl: CLASS | STRICT | if derived { DERIVED } else { 0 }, np: 0, len: 0, pos, end: pos, inside })
    }
}
