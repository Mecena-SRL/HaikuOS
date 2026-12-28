//! Promesse e coda dei lavori brevi (`await`, `then`, `queueMicrotask`).
use super::value::*;
use super::*;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum St {
    Wait,
    Ok,
    Err,
}

/// Cosa fare quando la promessa si conclude.
#[derive(Clone)]
enum React {
    /// Funzioni (o `Undef`) per i due esiti e chi riceve il risultato.
    Then(Value, Value, Cap),
    /// Riprende un quadro sospeso; true = era un `return` di un generatore.
    Wake(O, bool),
}

/// Chi riceve un risultato: nessuno, una promessa nostra, una qualunque con le sue funzioni.
#[derive(Clone)]
pub enum Cap {
    No,
    Own(O),
    Any(O, Value, Value),
}

pub struct Prom {
    pub st: St,
    pub v: Value,
    then: Vec<React>,
    /// Qualcuno guarda l'esito: un rifiuto non è più «non gestito».
    pub seen: bool,
}

pub enum Job {
    React(React1, bool, Value),
    /// `resolve(x)` con `x` che ha un `then`: promessa, x, then.
    Adopt(O, Value, Value),
    Call(Value, Vec<Value>),
}
/// Una reazione pronta a partire.
pub struct React1(React);

fn mark_react(r: &React, st: &mut Marks) {
    match r {
        React::Then(a, b, c) => {
            vm::mark(a, st);
            vm::mark(b, st);
            match c {
                Cap::No => {}
                Cap::Own(p) => st.push(*p),
                Cap::Any(p, a, b) => {
                    st.push(*p);
                    vm::mark(a, st);
                    vm::mark(b, st);
                }
            }
        }
        React::Wake(g, _) => st.push(*g),
    }
}

impl Prom {
    pub fn mark(&self, st: &mut Marks) {
        vm::mark(&self.v, st);
        self.then.iter().for_each(|r| mark_react(r, st));
    }
}
impl Job {
    pub fn mark(&self, st: &mut Marks) {
        match self {
            Job::React(r, _, v) => {
                mark_react(&r.0, st);
                vm::mark(v, st);
            }
            Job::Adopt(p, a, b) => {
                st.push(*p);
                vm::mark(a, st);
                vm::mark(b, st);
            }
            Job::Call(f, a) => a.iter().chain([f]).for_each(|v| vm::mark(v, st)),
        }
    }
}

impl Interp {
    pub fn new_promise(&mut self) -> O {
        self.alloc(Obj::new(Some(self.p.promise), Kind::Promise(Prom { st: St::Wait, v: Value::Undef, then: Vec::new(), seen: false }.into()), 0))
    }
    /// Com'è finita una promessa; `None` = aspetta ancora (o non è una promessa).
    pub fn promise_state(&mut self, o: O) -> Option<Res> {
        let p = self.prom(o)?;
        p.seen = true;
        match p.st {
            St::Wait => None,
            St::Ok => Some(Ok(p.v.clone())),
            St::Err => {
                let v = p.v.clone();
                self.rejected.retain(|x| *x != o);
                Some(Err(v))
            }
        }
    }
    fn prom(&mut self, o: O) -> Option<&mut Prom> {
        if let Kind::Promise(p) = &mut self.heap[o].kind { Some(p) } else { None }
    }
    /// Conclude una promessa (se aspettava ancora) con un valore definitivo.
    pub fn settle(&mut self, o: O, ok: bool, v: Value) {
        let Some(p) = self.prom(o).filter(|p| p.st == St::Wait) else { return };
        (p.st, p.v) = (if ok { St::Ok } else { St::Err }, v.clone());
        let then = core::mem::take(&mut p.then);
        if !ok && !p.seen {
            self.rejected.push(o);
        }
        for r in then {
            self.jobs.push_back(Job::React(React1(r), ok, v.clone()));
        }
    }
    /// `resolve(v)`: se `v` ha un `then`, la promessa ne segue l'esito.
    pub fn resolve_with(&mut self, o: O, v: Value) {
        if v.obj() == Some(o) {
            let e = self.err("TypeError", "Chaining cycle detected for promise #<Promise>");
            return self.settle(o, false, e);
        }
        if v.obj().is_none() {
            return self.settle(o, true, v);
        }
        match self.get(&v, "then") {
            Err(e) => self.settle(o, false, e),
            Ok(f) if self.is_callable(&f) => self.jobs.push_back(Job::Adopt(o, v, f)),
            Ok(_) => self.settle(o, true, v),
        }
    }
    /// `PromiseResolve` con la classe di serie.
    pub fn promise_resolve(&mut self, v: &Value) -> Result<O, Value> {
        let c = Value::Obj(self.p.promise_ctor);
        Ok(self.resolve_to(&c, v)?.obj().unwrap_or(self.global))
    }
    fn resolve_to(&mut self, c: &Value, v: &Value) -> Res {
        if let Value::Obj(o) = v {
            if let Kind::Promise(_) = self.heap[*o].kind {
                let x = self.get(v, "constructor")?;
                if strict_eq(&x, c) {
                    return Ok(v.clone());
                }
            }
        }
        let cap = self.cap(c)?;
        self.cap_done(&cap, true, v.clone())?;
        Ok(cap.promise())
    }
    /// Un quadro sospeso riprende quando `p` si conclude.
    pub fn then_resume(&mut self, p: O, g: O, ret: bool) {
        self.when(p, React::Wake(g, ret));
    }
    fn when(&mut self, o: O, r: React) {
        let Some(p) = self.prom(o) else { return };
        let was = core::mem::replace(&mut p.seen, true);
        let (st, v) = (p.st, p.v.clone());
        if st == St::Wait {
            p.then.push(r);
            return;
        }
        if st == St::Err && !was {
            self.rejected.retain(|x| *x != o);
        }
        self.jobs.push_back(Job::React(React1(r), st == St::Ok, v));
    }
    /// `p.then(f, g)` da codice nativo, senza guardare il risultato.
    pub fn on_settle(&mut self, p: O, f: Value, g: Value) {
        self.when(p, React::Then(f, g, Cap::No));
    }

    /// `NewPromiseCapability`
    fn cap(&mut self, c: &Value) -> Result<Cap, Value> {
        if c.obj() == Some(self.p.promise_ctor) {
            return Ok(Cap::Own(self.new_promise()));
        }
        if !self.is_ctor(c) {
            let t = self.show(c);
            return self.fail("TypeError", &brief!("{t} is not a constructor"));
        }
        let ex = self.new_clos("", 2, executor, alloc::vec![Value::Undef, Value::Undef]);
        let p = self.construct(c, &[ex.into()], None)?;
        let (a, b) = match &self.heap[ex].kind {
            Kind::Clos(x) => (x.1[0].clone(), x.1[1].clone()),
            _ => (Value::Undef, Value::Undef),
        };
        if !self.is_callable(&a) || !self.is_callable(&b) {
            return self.fail("TypeError", "Promise resolve or reject function is not callable");
        }
        match p {
            Value::Obj(p) => Ok(Cap::Any(p, a, b)),
            _ => self.fail("TypeError", "Promise constructor did not return an object"),
        }
    }
    fn cap_done(&mut self, c: &Cap, ok: bool, v: Value) -> Result<(), Value> {
        match c {
            Cap::No => {}
            Cap::Own(p) if ok => self.resolve_with(*p, v),
            Cap::Own(p) => self.settle(*p, false, v),
            Cap::Any(_, a, b) => {
                self.call(if ok { a } else { b }, &Value::Undef, &[v])?;
            }
        }
        Ok(())
    }

    /// Le due funzioni che concludono una promessa: valgono una volta sola in due.
    fn resolvers(&mut self, p: O) -> (O, O) {
        let once = self.new_array(alloc::vec![]);
        let f = self.new_clos("", 1, settle_fn, alloc::vec![p.into(), Value::Bool(true), once.clone()]);
        let g = self.new_clos("", 1, settle_fn, alloc::vec![p.into(), Value::Bool(false), once]);
        (f, g)
    }

    /// Esegue i lavori in coda finché ce ne sono.
    pub fn run_jobs(&mut self) {
        while self.halt.is_none() {
            let Some(j) = self.jobs.pop_front() else { break };
            let base = self.temps.len();
            self.nest += 1;
            let mut st = Marks::default();
            j.mark(&mut st);
            self.temps.append(&mut st.st);
            match j {
                Job::React(React1(React::Wake(g, ret)), ok, v) => self.wake(g, ok, v, ret),
                Job::React(React1(React::Then(f, g, cap)), ok, v) => {
                    let h = if ok { f } else { g };
                    let r = if self.is_callable(&h) {
                        self.call(&h, &Value::Undef, &[v])
                    } else if ok {
                        Ok(v)
                    } else {
                        Err(v)
                    };
                    let (ok, v) = match r {
                        Ok(v) => (true, v),
                        Err(e) => (false, e),
                    };
                    if let Err(e) = self.cap_done(&cap, ok, v) {
                        self.report(&e);
                    }
                }
                Job::Adopt(p, x, then) => {
                    // una promessa nostra con il `then` di serie: si segue senza funzioni in mezzo
                    let (f, g) = self.resolvers(p);
                    if let Err(e) = self.call(&then, &x, &[f.into(), g.into()]) {
                        let _ = self.call(&g.into(), &Value::Undef, &[e]);
                    }
                }
                Job::Call(f, a) => {
                    if let Err(e) = self.call(&f, &Value::Undef, &a) {
                        self.report(&e);
                    }
                }
            }
            self.nest -= 1;
            self.temps.truncate(base);
        }
    }
}

impl Cap {
    fn promise(&self) -> Value {
        match self {
            Cap::No => Value::Undef,
            Cap::Own(p) | Cap::Any(p, ..) => (*p).into(),
        }
    }
}

/// Raccoglie `resolve` e `reject` di una promessa altrui.
fn executor(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    if !it.bound(0).is_undef() || !it.bound(1).is_undef() {
        return it.fail("TypeError", "Promise executor has already been invoked with non-undefined arguments");
    }
    if let Some(Kind::Clos(c)) = it.callee.map(|c| &mut it.heap[c].kind) {
        c.1 = alloc::vec![arg(a, 0).clone(), arg(a, 1).clone()];
    }
    Ok(Value::Undef)
}
fn settle_fn(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (Value::Obj(p), Value::Bool(ok), Value::Obj(once)) = (it.bound(0), it.bound(1), it.bound(2)) else { return Ok(Value::Undef) };
    if it.heap[once].elems.is_empty() {
        it.heap[once].elems.push(Value::Undef);
        if ok {
            it.resolve_with(p, arg(a, 0).clone());
        } else {
            it.settle(p, false, arg(a, 0).clone());
        }
    }
    Ok(Value::Undef)
}

fn new_prom(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let Some(nt) = it.nt else { return it.fail("TypeError", "Promise constructor cannot be invoked without 'new'") };
    if !it.is_callable(arg(a, 0)) {
        let t = it.show(arg(a, 0));
        return it.fail("TypeError", &brief!("Promise resolver {t} is not a function"));
    }
    let proto = it.proto_from(nt, |p| p.promise)?;
    let p = it.new_promise();
    it.heap[p].proto = Some(proto);
    let (f, g) = it.resolvers(p);
    if let Err(e) = it.call(arg(a, 0), &Value::Undef, &[f.into(), g.into()]) {
        it.call(&g.into(), &Value::Undef, &[e])?;
    }
    Ok(p.into())
}
fn then(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let Some(p) = t.obj().filter(|o| matches!(it.heap[*o].kind, Kind::Promise(_))) else {
        let s = it.show(t);
        return it.fail("TypeError", &brief!("Method Promise.prototype.then called on incompatible receiver {s}"));
    };
    let c = it.species(t, |p| p.promise_ctor)?;
    let cap = it.cap(&c)?;
    let v = cap.promise();
    it.when(p, React::Then(arg(a, 0).clone(), arg(a, 1).clone(), cap));
    Ok(v)
}
fn resolve(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    if t.obj().is_none() {
        return it.fail("TypeError", "PromiseResolve called on non-object");
    }
    it.resolve_to(t, arg(a, 0))
}
fn reject(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let c = it.cap(t)?;
    it.cap_done(&c, false, arg(a, 0).clone())?;
    Ok(c.promise())
}
fn with_resolvers(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let c = it.cap(t)?;
    let (f, g) = match &c {
        Cap::Any(_, f, g) => (f.clone(), g.clone()),
        Cap::Own(p) => {
            let (f, g) = it.resolvers(*p);
            (f.into(), g.into())
        }
        Cap::No => (Value::Undef, Value::Undef),
    };
    let o = it.new_obj();
    it.set_raw(o, "promise", c.promise(), WEC);
    it.set_raw(o, "resolve", f, WEC);
    it.set_raw(o, "reject", g, WEC);
    Ok(o.into())
}
fn microtask(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    if !it.is_callable(arg(a, 0)) {
        return it.fail("TypeError", "The \"callback\" argument must be of type function");
    }
    it.jobs.push_back(Job::Call(arg(a, 0).clone(), Vec::new()));
    Ok(Value::Undef)
}

pub static CTOR: Def = Def("Promise", 1, new_prom);
pub static PROTO: &[Def] = &[Def("then", 2, then)];
pub static STATIC: &[Def] = &[Def("reject", 1, reject), Def("resolve", 1, resolve), Def("withResolvers", 0, with_resolvers)];
pub static MICROTASK: Def = Def("queueMicrotask", 1, microtask);
