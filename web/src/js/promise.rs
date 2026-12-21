//! Promise, microtask e `await` (bloccante: l'attesa fa girare gli altri lavori finché la promessa
//! si risolve). Le funzioni `async` restituiscono una promessa; l'ordine di esecuzione è quindi
//! un po' più «a ruota» di un motore vero, ma i risultati dei programmi comuni sono gli stessi.
use super::{Interp, Kind, Native, Obj, ObjRef, Res, Value};
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::RefCell;

pub struct Reaction {
    pub on_ok: Option<Value>,
    pub on_err: Option<Value>,
    pub child: ObjRef,
}

pub struct PState {
    /// 0 in attesa, 1 mantenuta, 2 rifiutata.
    pub st: u8,
    pub val: Value,
    pub reactions: Vec<Reaction>,
}

pub enum Job {
    React { h: Option<Value>, arg: Value, rejected: bool, child: ObjRef },
    Thenable { then: Value, this: Value, p: ObjRef },
}

fn a(args: &[Value], i: usize) -> Value {
    args.get(i).cloned().unwrap_or(Value::Undef)
}

fn state_of(v: &Value) -> Option<(u8, Value)> {
    if let Value::Obj(o) = v {
        if let Kind::Promise(p) = &o.borrow().kind {
            return Some((p.st, p.val.clone()));
        }
    }
    None
}

impl Interp {
    pub fn new_promise(&mut self) -> ObjRef {
        Rc::new(RefCell::new(Obj { props: Vec::new(), attrs: Vec::new(), proto: self.promise_proto.clone(), kind: Kind::Promise(PState { st: 0, val: Value::Undef, reactions: Vec::new() }) }))
    }

    pub fn settle(&mut self, p: &ObjRef, rejected: bool, v: Value) {
        let rs = {
            let mut b = p.borrow_mut();
            let Kind::Promise(ps) = &mut b.kind else { return };
            if ps.st != 0 {
                return;
            }
            ps.st = if rejected { 2 } else { 1 };
            ps.val = v.clone();
            core::mem::take(&mut ps.reactions)
        };
        for r in rs {
            let h = if rejected { r.on_err } else { r.on_ok };
            self.micro.push_back(Job::React { h, arg: v.clone(), rejected, child: r.child });
        }
    }

    /// Risolve `p` con `v`: una promessa o un oggetto con `then` viene seguito.
    pub fn resolve_with(&mut self, p: &ObjRef, v: Value) {
        if let Value::Obj(vo) = &v {
            if Rc::ptr_eq(vo, p) {
                let e = self.err("TypeError", "una promessa non può risolversi con se stessa");
                return self.settle(p, true, e);
            }
            if state_of(&v).is_some() {
                self.subscribe(vo, None, None, p.clone());
                return;
            }
            if let Ok(then) = self.get(&v, "then") {
                if Interp::is_callable(&then) {
                    self.micro.push_back(Job::Thenable { then, this: v.clone(), p: p.clone() });
                    return;
                }
            }
        }
        self.settle(p, false, v);
    }

    fn subscribe(&mut self, src: &ObjRef, on_ok: Option<Value>, on_err: Option<Value>, child: ObjRef) {
        let done = {
            let mut b = src.borrow_mut();
            let Kind::Promise(ps) = &mut b.kind else { return };
            if ps.st == 0 {
                ps.reactions.push(Reaction { on_ok: on_ok.clone(), on_err: on_err.clone(), child: child.clone() });
                None
            } else {
                Some((ps.st == 2, ps.val.clone()))
            }
        };
        if let Some((rejected, arg)) = done {
            let h = if rejected { on_err } else { on_ok };
            self.micro.push_back(Job::React { h, arg, rejected, child });
        }
    }

    fn run_job(&mut self, j: Job) {
        match j {
            Job::React { h, arg, rejected, child } => match h {
                Some(f) => match self.call(&f, Value::Undef, alloc::vec![arg]) {
                    Ok(r) => self.resolve_with(&child, r),
                    Err(e) => self.settle(&child, true, e),
                },
                None if rejected => self.settle(&child, true, arg),
                None => self.resolve_with(&child, arg),
            },
            Job::Thenable { then, this, p } => {
                let (res, rej) = self.resolvers(&p);
                if let Err(e) = self.call(&then, this, alloc::vec![res, rej]) {
                    self.settle(&p, true, e);
                }
            }
        }
    }

    fn resolvers(&mut self, p: &ObjRef) -> (Value, Value) {
        let mk = |it: &mut Interp, f: Native| {
            let o = it.make_fn(f);
            if let Value::Obj(ob) = &o {
                ob.borrow_mut().kind = Kind::Bound(it.make_fn(f), Value::Obj(p.clone()), Vec::new());
            }
            o
        };
        (mk(self, n_resolve), mk(self, n_reject))
    }

    /// Esegue tutti i microtask in coda.
    pub fn run_micro(&mut self) -> Result<(), Value> {
        let mut n = 0;
        while let Some(j) = self.micro.pop_front() {
            self.run_job(j);
            n += 1;
            if n > 1_000_000 {
                return Err(self.err("RangeError", "troppi lavori in coda"));
            }
        }
        Ok(())
    }

    /// Un passo del ciclo degli eventi: un microtask, o il timer più vicino. `false` se non c'è nulla.
    fn step(&mut self) -> bool {
        if let Some(j) = self.micro.pop_front() {
            self.run_job(j);
            return true;
        }
        if self.timers.is_empty() {
            return false;
        }
        let i = (0..self.timers.len()).fold(0, |b, i| if self.timers[i].0 < self.timers[b].0 { i } else { b });
        let (_, f, args) = self.timers.remove(i);
        if let Err(e) = self.call(&f, Value::Undef, args) {
            let m = self.to_str(&e).unwrap_or_default();
            self.log.push(alloc::format!("Uncaught {m}"));
        }
        true
    }

    pub fn await_value(&mut self, v: Value) -> Res {
        if state_of(&v).is_none() {
            if let Value::Obj(_) = &v {
                if let Ok(then) = self.get(&v, "then") {
                    if Interp::is_callable(&then) {
                        let p = self.new_promise();
                        self.micro.push_back(Job::Thenable { then, this: v, p: p.clone() });
                        return self.await_value(Value::Obj(p));
                    }
                }
            }
            return Ok(v);
        }
        loop {
            match state_of(&v) {
                Some((1, val)) => return Ok(val),
                Some((2, val)) => return Err(val),
                _ => {}
            }
            self.tick_steps()?;
            if !self.step() {
                // Un `fetch` in attesa: la rete del browser, se c'è, lo serve adesso.
                if let (false, Some(n)) = (self.requests.is_empty(), self.net.take()) {
                    // SAFETY: vedi `with_net`.
                    unsafe { (*n)(self) };
                    self.net = Some(n);
                    continue;
                }
                return Err(self.err("Error", "await: la promessa non si risolve mai (nessun altro lavoro in coda)"));
            }
        }
    }

    fn tick_steps(&mut self) -> Result<(), Value> {
        self.steps += 1;
        if self.steps > self.max_steps {
            return Err(self.err("RangeError", "tempo di esecuzione esaurito"));
        }
        Ok(())
    }
}

// ---- natives ----
fn promise_of(it: &mut Interp, v: &Value) -> Result<ObjRef, Value> {
    if let Value::Obj(o) = v {
        if matches!(o.borrow().kind, Kind::Promise(_)) {
            return Ok(o.clone());
        }
    }
    Err(it.err("TypeError", "serve una Promise"))
}
fn n_resolve(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let p = promise_of(it, this)?;
    it.resolve_with(&p, a(args, 0));
    Ok(Value::Undef)
}
fn n_reject(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let p = promise_of(it, this)?;
    it.settle(&p, true, a(args, 0));
    Ok(Value::Undef)
}
fn ctor(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let f = a(args, 0);
    if !Interp::is_callable(&f) {
        return Err(it.err("TypeError", "Promise richiede una funzione"));
    }
    let Value::Obj(o) = this else { return Err(it.err("TypeError", "Promise va usata con new")) };
    o.borrow_mut().kind = Kind::Promise(PState { st: 0, val: Value::Undef, reactions: Vec::new() });
    let (res, rej) = it.resolvers(o);
    if let Err(e) = it.call(&f, Value::Undef, alloc::vec![res, rej.clone()]) {
        it.settle(o, true, e);
    }
    Ok(this.clone())
}
fn callable(v: Value) -> Option<Value> {
    Interp::is_callable(&v).then_some(v)
}
fn then_impl(it: &mut Interp, this: &Value, ok: Option<Value>, err: Option<Value>) -> Res {
    let p = promise_of(it, this)?;
    let child = it.new_promise();
    it.subscribe(&p, ok, err, child.clone());
    Ok(Value::Obj(child))
}
fn n_then(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    then_impl(it, this, callable(a(args, 0)), callable(a(args, 1)))
}
fn n_catch(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    then_impl(it, this, None, callable(a(args, 0)))
}
fn fin_ok(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    it.call(this, Value::Undef, Vec::new())?;
    Ok(a(args, 0))
}
fn fin_err(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    it.call(this, Value::Undef, Vec::new())?;
    Err(a(args, 0))
}
fn bound(it: &mut Interp, f: Native, this: Value, args: Vec<Value>) -> Value {
    let o = it.make_fn(f);
    if let Value::Obj(ob) = &o {
        ob.borrow_mut().kind = Kind::Bound(it.make_fn(f), this, args);
    }
    o
}
fn n_finally(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let f = a(args, 0);
    if !Interp::is_callable(&f) {
        return then_impl(it, this, None, None);
    }
    let (ok, err) = (bound(it, fin_ok, f.clone(), Vec::new()), bound(it, fin_err, f, Vec::new()));
    then_impl(it, this, Some(ok), Some(err))
}
fn s_resolve(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let v = a(args, 0);
    if state_of(&v).is_some() {
        return Ok(v);
    }
    let p = it.new_promise();
    it.resolve_with(&p, v);
    Ok(Value::Obj(p))
}
fn s_reject(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let p = it.new_promise();
    it.settle(&p, true, a(args, 0));
    Ok(Value::Obj(p))
}
// Promise.all / allSettled: lo stato è un oggetto con `vals`, `left`, `p`.
fn agg_set(it: &mut Interp, st: &Value, idx: usize, v: Value) -> Result<(), Value> {
    let vals = it.get(st, "vals")?;
    it.put(&vals, &idx.to_string_(), v)?;
    let left = it.get(st, "left")?;
    let left = it.to_num(&left) - 1.0;
    it.put(st, "left", Value::Num(left))?;
    if left <= 0.0 {
        if let Value::Obj(p) = it.get(st, "p")? {
            it.resolve_with(&p, vals);
        }
    }
    Ok(())
}
trait ToStr_ {
    fn to_string_(&self) -> alloc::string::String;
}
impl ToStr_ for usize {
    fn to_string_(&self) -> alloc::string::String {
        alloc::format!("{self}")
    }
}
fn all_ok(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let idx = it.to_num(&a(args, 0)) as usize;
    let st = it.get(this, "st")?;
    agg_set(it, &st, idx, a(args, 1))?;
    Ok(Value::Undef)
}
fn all_err(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    if let Value::Obj(p) = it.get(this, "p")? {
        it.settle(&p, true, a(args, 0));
    }
    Ok(Value::Undef)
}
fn settled_ok(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let o = it.new_obj();
    it.put(&o, "status", Interp::str("fulfilled"))?;
    it.put(&o, "value", a(args, 1))?;
    let idx = it.to_num(&a(args, 0)) as usize;
    let st = it.get(this, "st")?;
    agg_set(it, &st, idx, o)?;
    Ok(Value::Undef)
}
fn settled_err(it: &mut Interp, this: &Value, args: &[Value]) -> Res {
    let o = it.new_obj();
    it.put(&o, "status", Interp::str("rejected"))?;
    it.put(&o, "reason", a(args, 1))?;
    let idx = it.to_num(&a(args, 0)) as usize;
    let st = it.get(this, "st")?;
    agg_set(it, &st, idx, o)?;
    Ok(Value::Undef)
}
fn aggregate(it: &mut Interp, args: &[Value], ok: Native, err: Option<Native>) -> Res {
    let items = match it.iterate(&a(args, 0)) {
        Ok(v) => v,
        Err(e) => {
            let p = it.new_promise();
            it.settle(&p, true, e);
            return Ok(Value::Obj(p));
        }
    };
    let p = it.new_promise();
    let vals = it.new_array(alloc::vec![Value::Undef; items.len()]);
    let st = it.new_obj();
    it.put(&st, "vals", vals.clone())?;
    it.put(&st, "left", Value::Num(items.len() as f64))?;
    it.put(&st, "p", Value::Obj(p.clone()))?;
    if items.is_empty() {
        it.resolve_with(&p, vals);
    }
    for (i, x) in items.into_iter().enumerate() {
        let sp = s_resolve(it, &Value::Undef, &[x])?;
        let ctx = it.new_obj();
        it.put(&ctx, "st", st.clone())?;
        it.put(&ctx, "p", Value::Obj(p.clone()))?;
        let f_ok = bound(it, ok, ctx.clone(), alloc::vec![Value::Num(i as f64)]);
        let f_err = match err {
            Some(e) => bound(it, e, ctx, alloc::vec![Value::Num(i as f64)]),
            None => bound(it, all_err, ctx, Vec::new()),
        };
        then_impl(it, &sp, Some(f_ok), Some(f_err))?;
    }
    Ok(Value::Obj(p))
}
fn s_all(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    aggregate(it, args, all_ok, None)
}
fn s_all_settled(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    aggregate(it, args, settled_ok, Some(settled_err))
}
fn s_race(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let items = match it.iterate(&a(args, 0)) {
        Ok(v) => v,
        Err(e) => {
            let p = it.new_promise();
            it.settle(&p, true, e);
            return Ok(Value::Obj(p));
        }
    };
    let p = it.new_promise();
    let (res, rej) = it.resolvers(&p);
    for x in items {
        let sp = s_resolve(it, &Value::Undef, &[x])?;
        then_impl(it, &sp, Some(res.clone()), Some(rej.clone()))?;
    }
    Ok(Value::Obj(p))
}

pub fn install(it: &mut Interp) {
    let proto = it.new_obj();
    let Value::Obj(po) = &proto else { return };
    it.promise_proto = Some(po.clone());
    for (k, f) in [("then", n_then as Native), ("catch", n_catch), ("finally", n_finally)] {
        let fv = it.make_fn(f);
        let _ = it.put(&proto, k, fv);
    }
    let c = it.make_fn(ctor);
    let _ = it.put(&c, "prototype", proto.clone());
    let _ = it.put(&proto, "constructor", c.clone());
    for (k, f) in [("resolve", s_resolve as Native), ("reject", s_reject), ("all", s_all), ("allSettled", s_all_settled), ("race", s_race)] {
        let fv = it.make_fn(f);
        let _ = it.put(&c, k, fv);
    }
    it.global.declare("Promise", c, true);
    let q = it.make_fn(queue_microtask);
    it.global.declare("queueMicrotask", q, true);
}

fn queue_microtask(it: &mut Interp, _t: &Value, args: &[Value]) -> Res {
    let f = a(args, 0);
    let p = it.new_promise();
    it.settle(&p, false, Value::Undef);
    let child = it.new_promise();
    it.subscribe(&p, Some(f), None, child);
    Ok(Value::Undef)
}
