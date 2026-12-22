//! Parser di JavaScript (ES2015+ senza classi, generatori e async): produce l'albero da interpretare.
use super::lex::{lex, Tok, T};
use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

#[derive(Debug)]
pub enum Pat {
    Id(String),
    Arr(Vec<Option<(Pat, Option<Expr>)>>, Option<Box<Pat>>),
    Obj(Vec<(Key, Pat, Option<Expr>)>, Option<Box<Pat>>),
    /// bersaglio di assegnamento (`for (a.b of …)`)
    Expr(Expr),
}

#[derive(Debug)]
pub enum Key {
    Name(String),
    Comp(Expr),
}

#[derive(Debug)]
pub enum Prop {
    Kv(Key, Expr),
    Spread(Expr),
    /// `__proto__: x`
    Proto(Expr),
    Get(Key, Rc<Func>),
    Set(Key, Rc<Func>),
}

#[derive(Debug)]
pub enum MKind {
    Method(Rc<Func>),
    Get(Rc<Func>),
    Set(Rc<Func>),
    Field(Option<Expr>),
    /// `static { … }`
    Static(Vec<Stmt>),
}

#[derive(Debug)]
pub struct Member {
    pub key: Key,
    pub kind: MKind,
    pub is_static: bool,
}

#[derive(Debug)]
pub struct ClassDef {
    pub name: String,
    pub parent: Option<Expr>,
    pub ctor: Option<Rc<Func>>,
    pub members: Vec<Member>,
}

#[derive(Debug)]
pub struct Func {
    pub name: String,
    /// Funzione con nome (espressione): il nome vale dentro il suo corpo.
    pub bind_self: bool,
    pub is_async: bool,
    /// `function*`: generatore (eseguito tutto alla chiamata, vedi `Interp::gens`).
    pub is_gen: bool,
    pub params: Vec<(Pat, Option<Expr>)>,
    pub rest: Option<Pat>,
    pub body: Vec<Stmt>,
    pub arrow: bool,
    /// Il corpo nomina `arguments` (o `eval`): solo allora serve costruirlo.
    pub uses_args: bool,
    pub strict: bool,
    /// Nomi dichiarati con `var` nel corpo (fuori dalle funzioni annidate), da sollevare alla chiamata.
    pub vars: Vec<String>,
}

fn pat_names(p: &Pat, out: &mut Vec<String>) {
    match p {
        Pat::Id(n) => {
            if !out.contains(n) {
                out.push(n.clone())
            }
        }
        Pat::Arr(items, rest) => {
            for (q, _) in items.iter().flatten() {
                pat_names(q, out);
            }
            if let Some(r) = rest {
                pat_names(r, out);
            }
        }
        Pat::Obj(items, rest) => {
            for (_, q, _) in items {
                pat_names(q, out);
            }
            if let Some(r) = rest {
                pat_names(r, out);
            }
        }
        Pat::Expr(_) => {}
    }
}

/// Nomi dichiarati con `var` in `stmts` (anche nei blocchi, non nelle funzioni annidate).
pub fn var_names(stmts: &[Stmt], out: &mut Vec<String>) {
    for s in stmts {
        var_names1(s, out);
    }
}

fn var_names1(s: &Stmt, out: &mut Vec<String>) {
    match s {
        Stmt::Var("var", d) => {
            for (p, _) in d {
                pat_names(p, out);
            }
        }
        Stmt::Labeled(_, b) | Stmt::While(_, b) | Stmt::With(_, b) | Stmt::DoWhile(b, _) => var_names1(b, out),
        Stmt::If(_, a, b) => {
            var_names1(a, out);
            if let Some(b) = b {
                var_names1(b, out);
            }
        }
        Stmt::For(i, _, _, b) => {
            if let Some(i) = i {
                var_names1(i, out);
            }
            var_names1(b, out);
        }
        Stmt::ForEach(k, p, _, _, b) => {
            if *k == "var" {
                pat_names(p, out);
            }
            var_names1(b, out);
        }
        Stmt::Block(v) => var_names(v, out),
        Stmt::Try(a, c, f) => {
            var_names(a, out);
            if let Some((_, c)) = c {
                var_names(c, out);
            }
            if let Some(f) = f {
                var_names(f, out);
            }
        }
        Stmt::Switch(_, cases) => {
            for (_, b) in cases {
                var_names(b, out);
            }
        }
        _ => {}
    }
}

#[derive(Debug)]
pub enum Expr {
    Num(f64),
    Str(String),
    Regex(String, String),
    Bool(bool),
    Null,
    Tpl(Vec<String>, Vec<Expr>),
    /// modello etichettato: funzione, parti (cotte, grezze), espressioni
    Tagged(Box<Expr>, Rc<(Vec<String>, Vec<String>)>, Vec<Expr>),
    Id(String),
    This,
    NewTarget,
    /// catena con `?.`: un cortocircuito la interrompe tutta
    Chain(Box<Expr>),
    Array(Vec<Expr>),
    Object(Vec<Prop>),
    Func(Rc<Func>),
    Class(Rc<ClassDef>),
    Await(Box<Expr>),
    /// `yield x` / `yield* iterabile`.
    Yield(Option<Box<Expr>>, bool),
    Unary(&'static str, Box<Expr>),
    Update(&'static str, bool, Box<Expr>),
    Bin(&'static str, Box<Expr>, Box<Expr>),
    Logic(&'static str, Box<Expr>, Box<Expr>),
    Assign(&'static str, Box<Expr>, Box<Expr>),
    Cond(Box<Expr>, Box<Expr>, Box<Expr>),
    Call(Box<Expr>, Vec<Expr>, bool),
    New(Box<Expr>, Vec<Expr>),
    /// oggetto, proprietà (calcolata), `?.`
    Member(Box<Expr>, Box<Expr>, bool),
    Seq(Vec<Expr>),
    Spread(Box<Expr>),
}

#[derive(Debug)]
pub enum Stmt {
    Var(&'static str, Vec<(Pat, Option<Expr>)>),
    Expr(Expr),
    Labeled(String, Box<Stmt>),
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    For(Option<Box<Stmt>>, Option<Expr>, Option<Expr>, Box<Stmt>),
    /// `of` (true) o `in` (false)
    ForEach(&'static str, Pat, bool, Expr, Box<Stmt>),
    While(Expr, Box<Stmt>),
    /// `with (oggetto) corpo` (i modelli compilati di Vue lo usano).
    With(Expr, Box<Stmt>),
    DoWhile(Box<Stmt>, Expr),
    Return(Option<Expr>),
    Break(Option<String>),
    Continue(Option<String>),
    Block(Vec<Stmt>),
    Throw(Expr),
    Try(Vec<Stmt>, Option<(Option<Pat>, Vec<Stmt>)>, Option<Vec<Stmt>>),
    Switch(Expr, Vec<(Option<Expr>, Vec<Stmt>)>),
    Decl(String, Rc<Func>),
    ClassDecl(String, Rc<ClassDef>),
    Empty,
    /// Da qui comincia la riga (`sosta`): solo nei programmi letti con `parse_righe`.
    Riga(u32),
}

pub struct Parser {
    toks: Vec<Tok>,
    p: usize,
    /// Visto `async`: la prossima funzione è asincrona.
    pending_async: bool,
    pending_gen: bool,
    /// Codice in modalità strict (direttiva o classe).
    strict: bool,
    /// La riga di ogni parola, se servono (`parse_righe`).
    righe: Vec<u32>,
    /// Le righe dove ci si può fermare.
    ferme: Vec<u32>,
}

type R<X> = Result<X, String>;

const RESERVED: &[&str] = &["if", "else", "for", "while", "do", "return", "break", "continue", "function", "var", "let", "const", "new", "delete", "typeof", "void", "in", "instanceof", "this", "null", "true", "false", "throw", "try", "catch", "finally", "switch", "case", "default", "class"];

fn static_op(s: &str) -> Option<&'static str> {
    const OPS: &[&str] = &["??", "||", "&&", "|", "^", "&", "==", "!=", "===", "!==", "<", ">", "<=", ">=", "instanceof", "in", "<<", ">>", ">>>", "+", "-", "*", "/", "%", "**"];
    OPS.iter().find(|o| **o == s).copied()
}

fn prec(op: &str) -> u8 {
    match op {
        "??" => 1,
        "||" => 2,
        "&&" => 3,
        "|" => 4,
        "^" => 5,
        "&" => 6,
        "==" | "!=" | "===" | "!==" => 7,
        "<" | ">" | "<=" | ">=" | "instanceof" | "in" => 8,
        "<<" | ">>" | ">>>" => 9,
        "+" | "-" => 10,
        "*" | "/" | "%" => 11,
        _ => 12,
    }
}

pub fn parse_program(src: &str) -> R<Vec<Stmt>> {
    Parser { toks: lex(src)?, p: 0, pending_async: false, pending_gen: false, strict: false, righe: Vec::new(), ferme: Vec::new() }.program()
}

/// Come `parse_program`, con la riga prima di ogni istruzione, se è strict e tutte quelle righe. Un errore dice a che
/// riga (da 1).
pub fn parse_righe(src: &str) -> Result<(Vec<Stmt>, bool, Vec<u32>), (u32, String)> {
    let mut righe = Vec::new();
    let (mut lettere, mut i, mut r) = (src.chars(), 0, 1);
    let toks = super::lex::lex_da(src, &mut |da| {
        while i < da {
            r += (lettere.next() == Some('\n')) as u32;
            i += 1;
        }
        righe.push(r);
    });
    let toks = toks.map_err(|e| (righe.last().copied().unwrap_or(1), e))?;
    let mut p = Parser { toks, p: 0, pending_async: false, pending_gen: false, strict: false, righe, ferme: Vec::new() };
    let v = p.program().map_err(|e| (p.righe[p.p.saturating_sub(1)], e))?;
    Ok((v, p.strict, p.ferme))
}

impl Parser {
    fn program(&mut self) -> R<Vec<Stmt>> {
        self.strict = matches!(self.peek(), T::Str(s) if s == "use strict");
        let mut v = Vec::new();
        while self.peek() != &T::Eof {
            self.stmt_in(&mut v)?;
        }
        Ok(v)
    }
    /// L'istruzione che comincia qui, in fila con le altre. Una funzione dichiarata è già lì: non è una riga.
    fn stmt_in(&mut self, v: &mut Vec<Stmt>) -> R<()> {
        if let Some(&r) = self.righe.get(self.p).filter(|_| !self.is_id("function") && !self.is_id("async")) {
            v.push(Stmt::Riga(r));
            self.ferme.push(r);
        }
        let s = self.stmt()?;
        v.push(s);
        Ok(())
    }
    fn peek(&self) -> &T {
        &self.toks[self.p].t
    }
    fn peek_at(&self, n: usize) -> &T {
        &self.toks[(self.p + n).min(self.toks.len() - 1)].t
    }
    fn next(&mut self) -> T {
        let t = self.toks[self.p].t.clone();
        if self.p + 1 < self.toks.len() {
            self.p += 1;
        }
        t
    }
    fn is(&self, s: &str) -> bool {
        matches!(self.peek(), T::P(p) if *p == s)
    }
    fn is_id(&self, s: &str) -> bool {
        matches!(self.peek(), T::Id(i) if i == s)
    }
    fn eat(&mut self, s: &str) -> bool {
        let r = self.is(s);
        if r {
            self.p += 1;
        }
        r
    }
    fn eat_id(&mut self, s: &str) -> bool {
        let r = self.is_id(s);
        if r {
            self.p += 1;
        }
        r
    }
    fn expect(&mut self, s: &str) -> R<()> {
        if self.eat(s) {
            Ok(())
        } else {
            Err(alloc::format!("atteso `{s}`, trovato {:?}", self.peek()))
        }
    }
    fn ident(&mut self) -> R<String> {
        match self.next() {
            T::Id(i) if !RESERVED.contains(&i.as_str()) => Ok(i),
            t => Err(alloc::format!("atteso un nome, trovato {t:?}")),
        }
    }
    fn semi(&mut self) -> R<()> {
        if self.eat(";") || self.is("}") || self.peek() == &T::Eof || self.toks[self.p].nl {
            Ok(())
        } else {
            Err(alloc::format!("atteso `;`, trovato {:?}", self.peek()))
        }
    }

    // ---- istruzioni ----
    /// Il blocco che comincia qui apre con `"use strict"`?
    fn directive(&self) -> bool {
        matches!(self.toks.get(self.p + 1).map(|t| &t.t), Some(T::Str(s)) if s == "use strict")
    }

    fn block(&mut self) -> R<Vec<Stmt>> {
        self.expect("{")?;
        let mut v = Vec::new();
        while !self.is("}") {
            if self.peek() == &T::Eof {
                return Err("blocco non chiuso".to_string());
            }
            self.stmt_in(&mut v)?;
        }
        self.p += 1;
        Ok(v)
    }

    fn var_kind(&self) -> Option<&'static str> {
        match self.peek() {
            T::Id(i) if i == "var" => Some("var"),
            T::Id(i) if i == "const" => Some("const"),
            T::Id(i) if i == "let" && matches!(self.peek_at(1), T::Id(_) | T::P("[") | T::P("{")) => Some("let"),
            _ => None,
        }
    }

    fn var_decl(&mut self, no_in: bool) -> R<Stmt> {
        let kind = self.var_kind().ok_or("dichiarazione attesa")?;
        self.p += 1;
        let mut v = Vec::new();
        loop {
            let pat = self.pattern()?;
            let init = if self.eat("=") { Some(if no_in { self.assign_no_in()? } else { self.assign()? }) } else { None };
            v.push((pat, init));
            if !self.eat(",") {
                break;
            }
        }
        Ok(Stmt::Var(kind, v))
    }

    fn assign_no_in(&mut self) -> R<Expr> {
        self.assign()
    }

    pub fn stmt(&mut self) -> R<Stmt> {
        if self.is("{") {
            return Ok(Stmt::Block(self.block()?));
        }
        if self.eat(";") {
            return Ok(Stmt::Empty);
        }
        if self.var_kind().is_some() {
            let s = self.var_decl(false)?;
            self.semi()?;
            return Ok(s);
        }
        let kw = match self.peek() {
            T::Id(i) => i.clone(),
            _ => String::new(),
        };
        match kw.as_str() {
            "async" if matches!(self.peek_at(1), T::Id(n) if n == "function") => {
                self.p += 1;
                self.pending_async = true;
                self.stmt()
            }
            "function" if matches!(self.peek_at(1), T::P("*")) && matches!(self.peek_at(2), T::Id(_)) => {
                self.p += 2;
                self.pending_gen = true;
                let name = self.ident()?;
                let f = self.func_rest(name.clone(), false)?;
                Ok(Stmt::Decl(name, f))
            }
            "function" if matches!(self.peek_at(1), T::Id(_)) => {
                self.p += 1;
                let name = self.ident()?;
                let f = self.func_rest(name.clone(), false)?;
                Ok(Stmt::Decl(name, f))
            }
            "if" => {
                self.p += 1;
                self.expect("(")?;
                let c = self.expr()?;
                self.expect(")")?;
                let t = Box::new(self.stmt()?);
                let e = if self.eat_id("else") { Some(Box::new(self.stmt()?)) } else { None };
                Ok(Stmt::If(c, t, e))
            }
            "while" | "with" => {
                self.p += 1;
                self.expect("(")?;
                let c = self.expr()?;
                self.expect(")")?;
                let b = Box::new(self.stmt()?);
                Ok(if kw == "with" { Stmt::With(c, b) } else { Stmt::While(c, b) })
            }
            "do" => {
                self.p += 1;
                let b = Box::new(self.stmt()?);
                if !self.eat_id("while") {
                    return Err("atteso `while`".to_string());
                }
                self.expect("(")?;
                let c = self.expr()?;
                self.expect(")")?;
                self.eat(";");
                Ok(Stmt::DoWhile(b, c))
            }
            "for" => self.for_stmt(),
            "return" => {
                self.p += 1;
                let v = if self.is(";") || self.is("}") || self.peek() == &T::Eof || self.toks[self.p].nl { None } else { Some(self.expr()?) };
                self.semi()?;
                Ok(Stmt::Return(v))
            }
            "break" | "continue" => {
                self.p += 1;
                let label = match self.peek().clone() {
                    T::Id(l) if !self.toks[self.p].nl && !RESERVED.contains(&l.as_str()) => {
                        self.p += 1;
                        Some(l)
                    }
                    _ => None,
                };
                self.semi()?;
                Ok(if kw == "break" { Stmt::Break(label) } else { Stmt::Continue(label) })
            }
            "throw" => {
                self.p += 1;
                let e = self.expr()?;
                self.semi()?;
                Ok(Stmt::Throw(e))
            }
            "try" => {
                self.p += 1;
                let b = self.block()?;
                let c = if self.eat_id("catch") {
                    let p = if self.eat("(") {
                        let p = self.pattern()?;
                        self.expect(")")?;
                        Some(p)
                    } else {
                        None
                    };
                    Some((p, self.block()?))
                } else {
                    None
                };
                let f = if self.eat_id("finally") { Some(self.block()?) } else { None };
                if c.is_none() && f.is_none() {
                    return Err("try senza catch né finally".to_string());
                }
                Ok(Stmt::Try(b, c, f))
            }
            "switch" => {
                self.p += 1;
                self.expect("(")?;
                let d = self.expr()?;
                self.expect(")")?;
                self.expect("{")?;
                let mut cases = Vec::new();
                while !self.eat("}") {
                    let test = if self.eat_id("default") {
                        None
                    } else if self.eat_id("case") {
                        Some(self.expr()?)
                    } else {
                        return Err("atteso `case` o `default`".to_string());
                    };
                    self.expect(":")?;
                    let mut body = Vec::new();
                    while !self.is_id("case") && !self.is_id("default") && !self.is("}") {
                        self.stmt_in(&mut body)?;
                    }
                    cases.push((test, body));
                }
                Ok(Stmt::Switch(d, cases))
            }
            "class" if matches!(self.peek_at(1), T::Id(_)) => {
                self.p += 1;
                let name = self.ident()?;
                Ok(Stmt::ClassDecl(name.clone(), self.class_rest(name)?))
            }
            l if !l.is_empty() && matches!(self.peek_at(1), T::P(":")) && !RESERVED.contains(&l) => {
                self.p += 2;
                Ok(Stmt::Labeled(kw.clone(), Box::new(self.stmt()?)))
            }
            _ => {
                let e = self.expr()?;
                self.semi()?;
                Ok(Stmt::Expr(e))
            }
        }
    }

    fn for_stmt(&mut self) -> R<Stmt> {
        self.p += 1;
        let aw = self.eat_id("await");
        self.expect("(")?;
        let s = self.for_head()?;
        // `for await`: il tipo di dichiarazione prende il prefisso `a`
        Ok(match s {
            Stmt::ForEach(k, p, o, e, b) if aw => Stmt::ForEach(match k { "var" => "avar", "let" => "alet", "const" => "aconst", _ => "a" }, p, o, e, b),
            s => s,
        })
    }

    fn for_head(&mut self) -> R<Stmt> {
        let init = if self.is(";") {
            None
        } else if let Some(kind) = self.var_kind() {
            // for (let x of/in …)
            let save = self.p;
            self.p += 1;
            let pat = self.pattern()?;
            if self.is_id("of") || self.is_id("in") {
                let of = self.is_id("of");
                self.p += 1;
                let e = if of { self.assign()? } else { self.expr()? };
                self.expect(")")?;
                return Ok(Stmt::ForEach(kind, pat, of, e, Box::new(self.stmt()?)));
            }
            self.p = save;
            Some(Box::new(self.var_decl(true)?))
        } else {
            let save = self.p;
            if let Ok(lhs) = self.call() {
                if self.is_id("of") || self.is_id("in") {
                    let of = self.is_id("of");
                    self.p += 1;
                    let e = if of { self.assign()? } else { self.expr()? };
                    self.expect(")")?;
                    return Ok(Stmt::ForEach("", Pat::Expr(lhs), of, e, Box::new(self.stmt()?)));
                }
            }
            self.p = save;
            Some(Box::new(Stmt::Expr(self.expr()?)))
        };
        self.expect(";")?;
        let test = if self.is(";") { None } else { Some(self.expr()?) };
        self.expect(";")?;
        let upd = if self.is(")") { None } else { Some(self.expr()?) };
        self.expect(")")?;
        Ok(Stmt::For(init, test, upd, Box::new(self.stmt()?)))
    }

    // ---- modelli (destrutturazione) ----
    fn pattern(&mut self) -> R<Pat> {
        if self.eat("[") {
            let mut v = Vec::new();
            let mut rest = None;
            while !self.eat("]") {
                if self.eat(",") {
                    v.push(None);
                    continue;
                }
                if self.eat("...") {
                    rest = Some(Box::new(self.pattern()?));
                    self.eat(",");
                    continue;
                }
                let p = self.pattern()?;
                let d = if self.eat("=") { Some(self.assign()?) } else { None };
                v.push(Some((p, d)));
                if !self.is("]") {
                    self.expect(",")?;
                }
            }
            Ok(Pat::Arr(v, rest))
        } else if self.eat("{") {
            let mut v = Vec::new();
            let mut rest = None;
            while !self.eat("}") {
                if self.eat("...") {
                    rest = Some(Box::new(self.pattern()?));
                    self.eat(",");
                    continue;
                }
                let key = self.prop_key()?;
                let pat = if self.eat(":") {
                    self.pattern()?
                } else if let Key::Name(n) = &key {
                    Pat::Id(n.clone())
                } else {
                    return Err("modello non valido".to_string());
                };
                let d = if self.eat("=") { Some(self.assign()?) } else { None };
                v.push((key, pat, d));
                if !self.is("}") {
                    self.expect(",")?;
                }
            }
            Ok(Pat::Obj(v, rest))
        } else {
            Ok(Pat::Id(self.ident()?))
        }
    }

    fn prop_key(&mut self) -> R<Key> {
        match self.next() {
            T::Id(i) => Ok(Key::Name(i)),
            T::Str(s) => Ok(Key::Name(s)),
            T::Num(n) => Ok(Key::Name(super::num_str(n))),
            T::P("[") => {
                let e = self.assign()?;
                self.expect("]")?;
                Ok(Key::Comp(e))
            }
            t => Err(alloc::format!("chiave non valida: {t:?}")),
        }
    }

    // ---- funzioni ----
    fn params(&mut self) -> R<(Vec<(Pat, Option<Expr>)>, Option<Pat>)> {
        self.expect("(")?;
        let mut v = Vec::new();
        let mut rest = None;
        while !self.eat(")") {
            if self.eat("...") {
                rest = Some(self.pattern()?);
            } else {
                let p = self.pattern()?;
                let d = if self.eat("=") { Some(self.assign()?) } else { None };
                v.push((p, d));
            }
            if !self.is(")") {
                self.expect(",")?;
            }
        }
        Ok((v, rest))
    }

    fn func_rest(&mut self, name: String, _expr: bool) -> R<Rc<Func>> {
        let is_async = core::mem::take(&mut self.pending_async);
        let is_gen = core::mem::take(&mut self.pending_gen);
        let start = self.p;
        let (params, rest) = self.params()?;
        let saved = self.strict;
        self.strict |= self.directive();
        let (body, strict) = (self.block(), self.strict);
        self.strict = saved;
        let body = body?;
        let bind_self = _expr && !name.is_empty();
        let uses_args = self.toks[start..self.p].iter().any(|t| matches!(&t.t, T::Id(n) if n == "arguments" || n == "eval"));
        let mut vars = Vec::new();
        var_names(&body, &mut vars);
        Ok(Rc::new(Func { name, bind_self, is_async, is_gen, params, rest, body, arrow: false, uses_args, strict, vars }))
    }

    fn class_rest(&mut self, name: String) -> R<Rc<ClassDef>> {
        let saved = self.strict;
        self.strict = true;
        let r = self.class_body(name);
        self.strict = saved;
        r
    }

    fn class_body(&mut self, name: String) -> R<Rc<ClassDef>> {
        let parent = if self.eat_id("extends") { Some(self.call()?) } else { None };
        self.expect("{")?;
        let (mut ctor, mut members) = (None, Vec::new());
        while !self.eat("}") {
            if self.eat(";") {
                continue;
            }
            // modificatori: `static`, `get`, `set` (se non sono essi stessi il nome del membro)
            let modifier = |p: &Parser, w: &str| p.is_id(w) && !matches!(p.peek_at(1), T::P("(") | T::P("=") | T::P(";") | T::P("}"));
            let is_static = modifier(self, "static") && {
                self.p += 1;
                true
            };
            if is_static && self.is("{") {
                let body = self.block()?;
                members.push(Member { key: Key::Name(String::new()), kind: MKind::Static(body), is_static });
                continue;
            }
            if modifier(self, "async") {
                self.p += 1;
                self.pending_async = true;
            }
            let (mut get, mut set) = (false, false);
            if self.eat("*") {
                self.pending_gen = true;
            } else if modifier(self, "get") {
                self.p += 1;
                get = true;
            } else if modifier(self, "set") {
                self.p += 1;
                set = true;
            }
            let key = self.prop_key()?;
            let kname = if let Key::Name(n) = &key { n.clone() } else { String::new() };
            if self.is("(") {
                let f = self.func_rest(if kname == "constructor" && !is_static { name.clone() } else { kname.clone() }, false)?;
                if kname == "constructor" && !is_static && !get && !set {
                    ctor = Some(f);
                } else {
                    let kind = if get { MKind::Get(f) } else if set { MKind::Set(f) } else { MKind::Method(f) };
                    members.push(Member { key, kind, is_static });
                }
            } else {
                let init = if self.eat("=") { Some(self.assign()?) } else { None };
                self.semi()?;
                members.push(Member { key, kind: MKind::Field(init), is_static });
            }
        }
        Ok(Rc::new(ClassDef { name, parent, ctor, members }))
    }

    fn arrow_body(&mut self, params: Vec<(Pat, Option<Expr>)>, rest: Option<Pat>, is_async: bool) -> R<Expr> {
        let saved = self.strict;
        self.strict |= self.is("{") && self.directive();
        let body = if self.is("{") { self.block() } else { self.assign().map(|e| alloc::vec![Stmt::Return(Some(e))]) };
        let strict = self.strict;
        self.strict = saved;
        let body = body?;
        let mut vars = Vec::new();
        var_names(&body, &mut vars);
        Ok(Expr::Func(Rc::new(Func { name: String::new(), bind_self: false, is_async, is_gen: false, params, rest, body, arrow: true, uses_args: false, strict, vars })))
    }

    fn paren_is_arrow(&self) -> bool {
        let mut depth = 0;
        let mut i = self.p;
        while i < self.toks.len() {
            match &self.toks[i].t {
                T::P("(") | T::P("[") | T::P("{") => depth += 1,
                T::P(")") | T::P("]") | T::P("}") => {
                    depth -= 1;
                    if depth == 0 {
                        return matches!(self.toks.get(i + 1).map(|t| &t.t), Some(T::P("=>")));
                    }
                }
                T::Eof => return false,
                _ => {}
            }
            i += 1;
        }
        false
    }

    // ---- espressioni ----
    pub fn expr(&mut self) -> R<Expr> {
        let e = self.assign()?;
        if self.is(",") {
            let mut v = alloc::vec![e];
            while self.eat(",") {
                v.push(self.assign()?);
            }
            return Ok(Expr::Seq(v));
        }
        Ok(e)
    }

    fn assign(&mut self) -> R<Expr> {
        if self.is_id("yield") {
            self.p += 1;
            let del = self.is("*");
            if del {
                self.p += 1;
            }
            let end = matches!(self.peek(), T::P(")" | "]" | "}" | "," | ";" | ":")) || matches!(self.peek(), T::Eof);
            let arg = if end { None } else { Some(Box::new(self.assign()?)) };
            return Ok(Expr::Yield(arg, del));
        }
        let mut is_async = false;
        if self.is_id("async") && !self.toks[self.p + 1].nl {
            let arrow = match self.peek_at(1) {
                T::Id(n) if n != "function" => matches!(self.peek_at(2), T::P("=>")),
                T::P("(") => {
                    self.p += 1;
                    let r = self.paren_is_arrow();
                    self.p -= 1;
                    r
                }
                _ => false,
            };
            if arrow {
                self.p += 1;
                is_async = true;
            }
        }
        // funzioni a freccia
        if let (T::Id(n), T::P("=>")) = (self.peek().clone(), self.peek_at(1).clone()) {
            if !RESERVED.contains(&n.as_str()) {
                self.p += 2;
                return self.arrow_body(alloc::vec![(Pat::Id(n), None)], None, is_async);
            }
        }
        if self.is("(") && self.paren_is_arrow() {
            let (params, rest) = self.params()?;
            self.expect("=>")?;
            return self.arrow_body(params, rest, is_async);
        }
        let lhs = self.cond()?;
        if let T::P(op) = self.peek() {
            let op = *op;
            if matches!(op, "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "**=" | "<<=" | ">>=" | ">>>=" | "&=" | "|=" | "^=" | "&&=" | "||=" | "??=") {
                if !matches!(lhs, Expr::Id(_) | Expr::Member(..)) && !(op == "=" && matches!(lhs, Expr::Array(_) | Expr::Object(_))) {
                    return Err("destinazione di assegnamento non valida".to_string());
                }
                self.p += 1;
                let rhs = self.assign()?;
                return Ok(Expr::Assign(op, Box::new(lhs), Box::new(rhs)));
            }
        }
        Ok(lhs)
    }

    fn cond(&mut self) -> R<Expr> {
        let c = self.binary(0)?;
        if self.eat("?") {
            let a = self.assign()?;
            self.expect(":")?;
            let b = self.assign()?;
            return Ok(Expr::Cond(Box::new(c), Box::new(a), Box::new(b)));
        }
        Ok(c)
    }

    fn binary(&mut self, min: u8) -> R<Expr> {
        let mut l = self.unary()?;
        loop {
            let op = match self.peek() {
                T::P(p) => static_op(p),
                T::Id(i) if i == "instanceof" || i == "in" => static_op(i),
                _ => None,
            };
            let Some(op) = op else { break };
            let pr = prec(op);
            if pr < min {
                break;
            }
            self.p += 1;
            let r = if op == "**" { self.binary(pr)? } else { self.binary(pr + 1)? };
            l = if matches!(op, "&&" | "||" | "??") { Expr::Logic(op, Box::new(l), Box::new(r)) } else { Expr::Bin(op, Box::new(l), Box::new(r)) };
        }
        Ok(l)
    }

    fn unary(&mut self) -> R<Expr> {
        let op = match self.peek() {
            T::P(p) if matches!(*p, "!" | "-" | "+" | "~") => Some(*p),
            T::Id(i) if i == "typeof" => Some("typeof"),
            T::Id(i) if i == "void" => Some("void"),
            T::Id(i) if i == "delete" => Some("delete"),
            _ => None,
        };
        if let Some(op) = op {
            self.p += 1;
            return Ok(Expr::Unary(op, Box::new(self.unary()?)));
        }
        if self.is_id("await") && matches!(self.peek_at(1), T::Id(_) | T::Num(_) | T::Str(_) | T::Re(..) | T::Tpl(..) | T::P("(") | T::P("[") | T::P("!") | T::P("-")) && !matches!(self.peek_at(1), T::Id(n) if matches!(n.as_str(), "in" | "of" | "instanceof")) {
            self.p += 1;
            return Ok(Expr::Await(Box::new(self.unary()?)));
        }
        if self.is("++") || self.is("--") {
            let op = if self.is("++") { "++" } else { "--" };
            self.p += 1;
            return Ok(Expr::Update(op, true, Box::new(self.unary()?)));
        }
        let e = self.call()?;
        if (self.is("++") || self.is("--")) && !self.toks[self.p].nl {
            let op = if self.is("++") { "++" } else { "--" };
            self.p += 1;
            return Ok(Expr::Update(op, false, Box::new(e)));
        }
        Ok(e)
    }

    fn args(&mut self) -> R<Vec<Expr>> {
        let mut v = Vec::new();
        while !self.eat(")") {
            if self.eat("...") {
                v.push(Expr::Spread(Box::new(self.assign()?)));
            } else {
                v.push(self.assign()?);
            }
            if !self.is(")") {
                self.expect(",")?;
            }
        }
        Ok(v)
    }

    fn call(&mut self) -> R<Expr> {
        let mut e = if self.is_id("new") && matches!(self.peek_at(1), T::P(".")) {
            self.p += 3;
            Expr::NewTarget
        } else if self.eat_id("new") {
            let mut c = self.primary()?;
            loop {
                if self.eat(".") {
                    let n = self.prop_name()?;
                    c = Expr::Member(Box::new(c), Box::new(Expr::Str(n)), false);
                } else if self.eat("[") {
                    let k = self.expr()?;
                    self.expect("]")?;
                    c = Expr::Member(Box::new(c), Box::new(k), false);
                } else {
                    break;
                }
            }
            let a = if self.eat("(") { self.args()? } else { Vec::new() };
            Expr::New(Box::new(c), a)
        } else {
            self.primary()?
        };
        let mut had_opt = false;
        loop {
            if self.eat(".") {
                let n = self.prop_name()?;
                e = Expr::Member(Box::new(e), Box::new(Expr::Str(n)), false);
            } else if self.eat("?.") {
                had_opt = true;
                if self.eat("(") {
                    e = Expr::Call(Box::new(e), self.args()?, true);
                } else if self.eat("[") {
                    let k = self.expr()?;
                    self.expect("]")?;
                    e = Expr::Member(Box::new(e), Box::new(k), true);
                } else {
                    let n = self.prop_name()?;
                    e = Expr::Member(Box::new(e), Box::new(Expr::Str(n)), true);
                }
            } else if self.eat("[") {
                let k = self.expr()?;
                self.expect("]")?;
                e = Expr::Member(Box::new(e), Box::new(k), false);
            } else if self.eat("(") {
                e = Expr::Call(Box::new(e), self.args()?, false);
            } else if let T::Tpl(parts, srcs, raws) = self.peek().clone() {
                self.p += 1;
                e = Expr::Tagged(Box::new(e), Rc::new((parts, raws)), Self::tpl_exprs(srcs, self.strict)?);
            } else {
                break;
            }
        }
        Ok(if had_opt { Expr::Chain(Box::new(e)) } else { e })
    }

    fn tpl_exprs(srcs: Vec<String>, strict: bool) -> R<Vec<Expr>> {
        let mut es = Vec::new();
        for s in srcs {
            let mut p = Parser { toks: lex(&s)?, p: 0, pending_async: false, pending_gen: false, strict, righe: Vec::new(), ferme: Vec::new() };
            es.push(p.expr()?);
        }
        Ok(es)
    }

    fn prop_name(&mut self) -> R<String> {
        match self.next() {
            T::Id(i) => Ok(i),
            t => Err(alloc::format!("nome di proprietà atteso, trovato {t:?}")),
        }
    }

    fn primary(&mut self) -> R<Expr> {
        match self.next() {
            T::Num(n) => Ok(Expr::Num(n)),
            T::Str(s) => Ok(Expr::Str(s)),
            T::Re(p, f) => Ok(Expr::Regex(p, f)),
            T::Tpl(parts, srcs, _) => {
                let es = Self::tpl_exprs(srcs, self.strict)?;
                Ok(Expr::Tpl(parts, es))
            }
            T::Id(i) => match i.as_str() {
                "true" => Ok(Expr::Bool(true)),
                "false" => Ok(Expr::Bool(false)),
                "null" => Ok(Expr::Null),
                "this" => Ok(Expr::This),
                "async" if self.is_id("function") => {
                    self.pending_async = true;
                    self.primary()
                }
                "function" => {
                    if self.is("*") {
                        self.p += 1;
                        self.pending_gen = true;
                    }
                    let name = if let T::Id(n) = self.peek().clone() {
                        if n != "(" {
                            self.p += 1;
                            n
                        } else {
                            String::new()
                        }
                    } else {
                        String::new()
                    };
                    Ok(Expr::Func(self.func_rest(name, true)?))
                }
                "class" => {
                    let name = if let T::Id(n) = self.peek().clone() {
                        if n != "extends" {
                            self.p += 1;
                            n
                        } else {
                            String::new()
                        }
                    } else {
                        String::new()
                    };
                    Ok(Expr::Class(self.class_rest(name)?))
                }
                _ if RESERVED.contains(&i.as_str()) => Err(alloc::format!("parola riservata `{i}` fuori posto")),
                _ => Ok(Expr::Id(i)),
            },
            T::P("(") => {
                let e = self.expr()?;
                self.expect(")")?;
                Ok(e)
            }
            T::P("[") => {
                let mut v = Vec::new();
                while !self.eat("]") {
                    if self.is(",") {
                        self.p += 1;
                        v.push(Expr::Id("undefined".to_string()));
                        continue;
                    }
                    if self.eat("...") {
                        v.push(Expr::Spread(Box::new(self.assign()?)));
                    } else {
                        v.push(self.assign()?);
                    }
                    if !self.is("]") {
                        self.expect(",")?;
                    }
                }
                Ok(Expr::Array(v))
            }
            T::P("{") => {
                let mut v = Vec::new();
                while !self.eat("}") {
                    if self.eat("...") {
                        v.push(Prop::Spread(self.assign()?));
                    } else if (self.is_id("get") || self.is_id("set")) && !matches!(self.peek_at(1), T::P(",") | T::P(":") | T::P("(") | T::P("}")) {
                        let is_get = self.is_id("get");
                        self.p += 1;
                        let key = self.prop_key()?;
                        let f = self.func_rest(String::new(), false)?;
                        v.push(if is_get { Prop::Get(key, f) } else { Prop::Set(key, f) });
                    } else {
                        if self.is_id("async") && !matches!(self.peek_at(1), T::P(",") | T::P(":") | T::P("(") | T::P("}") | T::P("=")) && !self.toks[self.p + 1].nl {
                            self.p += 1;
                            self.pending_async = true;
                        }
                        if self.eat("*") {
                            self.pending_gen = true;
                        }
                        let key = self.prop_key()?;
                        if self.eat(":") {
                            let val = self.assign()?;
                            v.push(match &key {
                                Key::Name(n) if n == "__proto__" => Prop::Proto(val),
                                _ => Prop::Kv(key, val),
                            });
                        } else if self.is("(") {
                            let name = if let Key::Name(n) = &key { n.clone() } else { String::new() };
                            v.push(Prop::Kv(key, Expr::Func(self.func_rest(name, false)?)));
                        } else if let Key::Name(n) = &key {
                            let id = Expr::Id(n.clone());
                            // `{a = 1}`: valore predefinito (solo in destrutturazione)
                            let val = if self.eat("=") { Expr::Assign("=", Box::new(id), Box::new(self.assign()?)) } else { id };
                            v.push(Prop::Kv(Key::Name(n.clone()), val));
                        } else {
                            return Err("proprietà non valida".to_string());
                        }
                    }
                    if !self.is("}") {
                        self.expect(",")?;
                    }
                }
                Ok(Expr::Object(v))
            }
            t => Err(alloc::format!("espressione inattesa: {t:?}")),
        }
    }
}
