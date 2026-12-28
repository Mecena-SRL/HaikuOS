//! La via rapida della macchina: le operazioni comuni sui tipi comuni. È una funzione piccola apposta, così il
//! compilatore tiene i suoi valori nei registri della CPU. Appena serve altro lascia l'operazione a `run`.
use super::compile::KON;
use super::parse::{ASYNC, CLASS, DERIVED, GEN, STRICT};
use super::value::*;
use super::vm::{Frame, Op, Ret, Tail, REG_ARGS};
use super::{fmod, math, same_kind_eq, strict_eq, to_i32, truthy, Interp, Native, BIG};
use alloc::vec::Vec;
use core::mem::{forget, replace, swap, take};

/// I valori con un conto dei riferimenti stanno fuori dalla funzione grande.
#[inline(never)]
fn share(to: &mut Value, v: &Value) {
    *to = v.clone();
}
#[inline(never)]
fn free(r: &mut Value) {
    *r = Value::Undef;
}
/// Scrive al posto di quello che c'era, senza passare da una copia in memoria.
#[inline(always)]
fn put(r: &mut Value, v: Value) {
    if let Value::Str(_) | Value::Sym(_) | Value::Big(_) = r {
        free(r);
    }
    forget(replace(r, v));
}
#[inline(always)]
fn copy(to: &mut Value, v: &Value) {
    match v {
        Value::Int(i) => put(to, Value::Int(*i)),
        Value::Obj(o) => put(to, Value::Obj(*o)),
        Value::Num(n) => put(to, Value::Num(*n)),
        v => share(to, v),
    }
}
/// Confrontarli vuol dire unire una corda: può servire tanta memoria, e la guarda `run`.
#[inline(always)]
fn rope(a: &Value, b: &Value) -> bool {
    matches!((a, b), (Value::Str(x), Value::Str(y)) if !x.joined() || !y.joined())
}
#[inline(always)]
fn yes(v: &Value) -> bool {
    if let Value::Bool(b) = v { *b } else { truthy(v) }
}

impl Interp {
    /// Esegue finché può e torna con l'operazione che non sa fare: il quadro in cima è già all'istruzione dopo.
    #[inline(never)]
    pub(super) fn fast(&mut self, stack: &mut Vec<Value>) -> Op {
        'frame: loop {
            let top = self.frames.len() - 1;
            let f = &self.frames[top];
            let (code, base) = (f.code.clone(), f.base as usize);
            let (mut ip, mut env) = (code.ops[f.pc as usize..].iter(), f.env);
            let end = base + code.nregs as usize;
            // chi ha chiamato può avere più registri di quelli rimasti dopo una pulizia
            if stack.len() < end {
                stack.resize(end, Value::Undef);
            }
            let mut regs = &mut stack[base..end];
            macro_rules! r {
                ($i:expr) => {
                    regs[$i as usize]
                };
            }
            macro_rules! rk {
                ($b:expr) => {
                    if $b & KON != 0 { &code.k[($b & !KON) as usize] } else { &regs[$b as usize] }
                };
            }
            macro_rules! set {
                ($d:expr, $v:expr) => {{
                    let v = $v;
                    put(&mut regs[$d as usize], v)
                }};
            }
            // un numero, intero se si può (come `Value::num`)
            macro_rules! num {
                ($d:expr, $n:expr) => {{
                    let n: f64 = $n;
                    let i = n as i32;
                    if i as f64 == n && (i != 0 || n.to_bits() == 0) { set!($d, Value::Int(i)) } else { set!($d, Value::Num(n)) }
                }};
            }
            macro_rules! mov {
                ($d:expr, $a:expr) => {
                    match &regs[$a as usize] {
                        Value::Int(i) => set!($d, Value::Int(*i)),
                        Value::Obj(o) => set!($d, Value::Obj(*o)),
                        Value::Num(n) => set!($d, Value::Num(*n)),
                        v => {
                            let v = v.clone();
                            regs[$d as usize] = v;
                        }
                    }
                };
            }
            let op = 'ops: loop {
                let Some(&op) = ip.next() else { break Op::BadTarget };
                macro_rules! jump {
                    ($to:expr, $t:expr) => {
                        if $t {
                            ip = code.ops[$to as usize..].iter();
                        }
                    };
                }
                // il salto è l'istruzione dopo
                macro_rules! branch {
                    ($t:expr) => {
                        if $t {
                            if let Some(Op::Jmp { to }) = ip.next() {
                                ip = code.ops[*to as usize..].iter();
                            }
                        } else {
                            ip.next();
                        }
                    };
                }
                macro_rules! nums {
                    ($a:expr, $b:expr, |$x:ident, $y:ident| $int:expr, |$p:ident, $q:ident| $num:expr) => {
                        match (&r!($a), rk!($b)) {
                            (Value::Int(x), Value::Int(y)) => {
                                let ($x, $y) = (*x, *y);
                                $int
                            }
                            (x, y) => {
                                let (Some($p), Some($q)) = (x.as_num(), y.as_num()) else { break op };
                                $num
                            }
                        }
                    };
                }
                macro_rules! less {
                    ($a:expr, $b:expr, $op:tt) => {
                        nums!($a, $b, |x, y| x $op y, |x, y| x $op y)
                    };
                }
                macro_rules! bits {
                    ($d:expr, $a:expr, $b:expr, |$x:ident, $y:ident| $v:expr) => {{
                        let ($x, $y) = nums!($a, $b, |x, y| (x, y), |x, y| (to_i32(x), to_i32(y)));
                        set!($d, $v)
                    }};
                }
                // gli argomenti sono già al loro posto, da `$at`: i registri nuovi cominciano lì
                macro_rules! open {
                    ($code:expr, $env:expr, $f:expr, $this:expr, $nt:expr, $d:expr, $at:expr, $n:expr) => {{
                        let (c, up, this, from) = ($code, $env, $this, base + $at);
                        let argc = if c.fl & REG_ARGS != 0 { $n as usize } else { 0 };
                        let (start, given) = (from + argc, $n.min(c.nparams) as usize);
                        let to = start + c.nregs as usize;
                        if stack.len() < to {
                            stack.resize(to + 256, Value::Undef);
                        }
                        if argc > 0 {
                            for i in 0..given {
                                stack[start + i] = stack[from + i].clone();
                            }
                        }
                        for r in &mut stack[start + given..to] {
                            put(r, Value::Undef);
                        }
                        *self.host.doc.fuel.get_mut() -= 1;
                        let f = &mut self.frames[top];
                        f.pc = (code.ops.len() - ip.len()) as u32;
                        f.env = env;
                        self.frames.push(Frame { code: c, base: start as u32, pc: 0, ret: Ret::Reg($d), env: up, func: Some($f), this, nt: $nt, argc: argc as u32, gen: None, prom: None });
                        continue 'frame;
                    }};
                }
                match op {
                    Op::Int { d, i } => set!(d, Value::Int(i)),
                    Op::K { d, k } => copy(&mut r!(d), &code.k[k as usize]),
                    Op::Undef { d } => set!(d, Value::Undef),
                    Op::Null { d } => set!(d, Value::Null),
                    Op::Bool { d, v } => set!(d, Value::Bool(v)),
                    Op::Hole { d } => set!(d, Value::Hole),
                    Op::Mov { d, a } => mov!(d, a),
                    Op::Jmp { to } => ip = code.ops[to as usize..].iter(),
                    Op::JT { a, to } => jump!(to, yes(&r!(a))),
                    Op::JF { a, to } => jump!(to, !yes(&r!(a))),
                    Op::JNil { a, to } => jump!(to, r!(a).is_nil()),
                    Op::JNotNil { a, to } => jump!(to, !r!(a).is_nil()),
                    Op::JDef { a, to } => jump!(to, !r!(a).is_undef()),
                    Op::JLt { t, a, b } => branch!(less!(a, b, <) == t),
                    Op::JLe { t, a, b } => branch!(less!(a, b, <=) == t),
                    Op::JGt { t, a, b } => branch!(less!(a, b, >) == t),
                    Op::JGe { t, a, b } => branch!(less!(a, b, >=) == t),
                    Op::JSeq { t, a, b } => {
                        if rope(&r!(a), rk!(b)) {
                            break op;
                        }
                        branch!(strict_eq(&r!(a), rk!(b)) == t)
                    }
                    Op::Tick => {
                        let left = self.host.doc.fuel.get_mut();
                        *left -= 1;
                        if *left <= 0 || self.heap.since > self.look {
                            break op;
                        }
                    }

                    Op::PushEnv { n, u } => {
                        let mut v = Vec::with_capacity(n as usize);
                        v.resize(u as usize, Value::Undef);
                        v.resize(n as usize, Value::Hole);
                        env = Some(self.scope(env, v));
                    }
                    Op::PopEnv { n } => {
                        for _ in 0..n {
                            env = env.and_then(|e| self.heap[e].proto);
                        }
                    }
                    Op::CopyEnv => {
                        if let Some(e) = env {
                            let (up, v) = (self.heap[e].proto, self.heap[e].elems.clone());
                            env = Some(self.scope(up, v));
                        }
                    }
                    Op::GetEnv { d, up, i } => {
                        let mut e = env;
                        for _ in 0..up {
                            e = e.and_then(|e| self.heap[e].proto);
                        }
                        if let Some(e) = e {
                            copy(&mut r!(d), &self.heap[e].elems[i as usize]);
                        }
                    }
                    Op::SetEnv { a, up, i } => {
                        let mut e = env;
                        for _ in 0..up {
                            e = e.and_then(|e| self.heap[e].proto);
                        }
                        if let Some(e) = e {
                            copy(&mut self.heap[e].elems[i as usize], &r!(a));
                        }
                    }
                    Op::Tdz { a, .. } => {
                        if let Value::Hole = r!(a) {
                            break op;
                        }
                    }
                    Op::GetG { d, k } | Op::GetGQ { d, k } => {
                        let key = &code.keys[k as usize];
                        let ps = if key.is(LEX) { &self.lex } else { &self.heap[self.global].props };
                        match ps.get(key) {
                            None | Some(Prop { v: Value::Hole | Value::Acc(..), .. }) => break op,
                            Some(p) => copy(&mut r!(d), &p.v),
                        }
                    }
                    Op::SetG { a, k } => {
                        let key = &code.keys[k as usize];
                        let ps = if key.is(LEX) { &mut self.lex } else { &mut self.heap[self.global].props };
                        match ps.get_mut(key) {
                            Some(p) if p.f & W != 0 && !matches!(p.v, Value::Hole | Value::Acc(..)) => copy(&mut p.v, &r!(a)),
                            _ => break op,
                        }
                    }

                    Op::Fn { d, k } => {
                        let f = self.closure(code.fns[k as usize].clone(), env);
                        set!(d, Value::Obj(f));
                    }
                    Op::This { d } => {
                        let t = &self.frames[top].this;
                        if code.fl & STRICT as u32 == 0 && t.obj().is_none() {
                            break op;
                        }
                        copy(&mut r!(d), t);
                    }
                    Op::NextJ { d, b } => {
                        let b = b as usize;
                        let (Value::Obj(o), Value::Hole, Value::Int(i)) = (&regs[b], &regs[b + 1], &regs[b + 2]) else { break op };
                        let i = *i;
                        match self.heap[*o].elems.get(i as usize) {
                            None | Some(Value::Hole | Value::Acc(..)) => break op,
                            Some(v) => copy(&mut r!(d), v),
                        }
                        regs[b + 2] = Value::Int(i + 1);
                        ip.next();
                    }

                    Op::ToKey { d, a } | Op::ToStr { d, a } => {
                        match &r!(a) {
                            Value::Str(_) => {}
                            Value::Int(_) if matches!(op, Op::ToKey { .. }) => {}
                            _ => break op,
                        }
                        if d != a {
                            mov!(d, a);
                        }
                    }
                    Op::Num { d, a } | Op::Plus { d, a } => match &r!(a) {
                        Value::Int(i) => set!(d, Value::Int(*i)),
                        Value::Num(n) => set!(d, Value::Num(*n)),
                        _ => break op,
                    },
                    Op::Inc { d, a, i } => match &r!(a) {
                        Value::Int(x) => match x.checked_add(i as i32) {
                            Some(x) => set!(d, Value::Int(x)),
                            None => set!(d, Value::Num(*x as f64 + i as f64)),
                        },
                        Value::Num(x) => set!(d, Value::Num(x + i as f64)),
                        _ => break op,
                    },

                    Op::GetF { d, o, k } => {
                        let key = &code.keys[k as usize];
                        let mut x = match &r!(o) {
                            Value::Obj(x) => *x,
                            Value::Str(_) => self.p.string,
                            _ => break op,
                        };
                        loop {
                            let ob = &self.heap[x];
                            if let Some(p) = ob.props.get(key) {
                                if let Value::Acc(..) | Value::Hole = p.v {
                                    break 'ops op;
                                }
                                copy(&mut r!(d), &p.v);
                                break;
                            }
                            if ob.flags & EXOTIC != 0 || (ob.flags & LAZY != 0 && key.is(ACC)) {
                                break 'ops op;
                            }
                            let Some(p) = ob.proto else {
                                set!(d, Value::Undef);
                                break;
                            };
                            x = p;
                        }
                    }
                    Op::SetF { o, k, v } => {
                        let key = &code.keys[k as usize];
                        let Value::Obj(x) = r!(o) else { break op };
                        let ob = &mut self.heap[x];
                        match ob.props.get_mut(key) {
                            Some(p) if p.f & W != 0 && !matches!(p.v, Value::Acc(..)) => copy(&mut p.v, &r!(v)),
                            // nessuno ha mai definito questo nome in modo speciale: si aggiunge e basta
                            None if ob.flags & (EXOTIC | NOEXT) == 0 && !key.is(ACC) && !self.odd_proto => {
                                ob.props.add(key.clone(), r!(v).clone(), WEC);
                                self.heap.since += 1;
                            }
                            _ => break op,
                        }
                    }
                    Op::DefK { o, k, v } => {
                        if let Value::Obj(o) = r!(o) {
                            self.heap[o].props.set(&code.keys[k as usize], r!(v).clone(), WEC);
                            self.heap.since += 1;
                        }
                    }
                    Op::GetE { d, o, i } => match (&r!(o), &r!(i)) {
                        (Value::Obj(o), Value::Int(i)) => {
                            let ob = &self.heap[*o];
                            match (ob.elems.get(*i as usize), &ob.kind) {
                                (Some(Value::Hole | Value::Acc(..)), _) => break op,
                                (Some(v), _) => copy(&mut r!(d), v),
                                (None, Kind::View(w)) => match self.view_get(w, *i as usize) {
                                    Some(v) => set!(d, v),
                                    None => break op,
                                },
                                _ => break op,
                            }
                        }
                        (Value::Str(s), Value::Int(i)) if s.flat() => match s.at(*i as usize) {
                            Some(c) => set!(d, self.char(c)),
                            None => break op,
                        },
                        _ => break op,
                    },
                    Op::SetE { o, i, v } => {
                        let (Value::Obj(x), Value::Int(i)) = (&r!(o), &r!(i)) else { break op };
                        let (ob, i) = (&mut self.heap[*x], *i as usize);
                        if ob.flags & (EXOTIC | ELRO | NOEXT) != 0 {
                            break op;
                        }
                        let (n, room) = (ob.elems.len(), ob.elems.capacity());
                        match ob.elems.get_mut(i) {
                            Some(Value::Hole | Value::Acc(..)) => break op,
                            Some(e) => copy(e, &r!(v)),
                            // l'elemento dopo l'ultimo, se c'è già posto
                            None if i == n && n < room && ob.flags & (SPARSE | LENRO) == 0 && !self.odd_idx => ob.elems.push(r!(v).clone()),
                            None => break op,
                        }
                    }
                    Op::Len { d, o } => {
                        let n = match &r!(o) {
                            Value::Str(s) => s.units(),
                            Value::Obj(x) if matches!(self.heap[*x].kind, Kind::Array(_)) => self.len_of(*x) as usize,
                            _ => break op,
                        };
                        num!(d, n as f64);
                    }

                    Op::Add { d, a, b } => match (&r!(a), rk!(b)) {
                        (Value::Int(x), Value::Int(y)) => match x.checked_add(*y) {
                            Some(z) => set!(d, Value::Int(z)),
                            None => set!(d, Value::Num(*x as f64 + *y as f64)),
                        },
                        (Value::Str(x), Value::Str(y)) if x.units() + y.units() < BIG => {
                            let s = x.cat(y);
                            self.heap.since += 4;
                            set!(d, Value::Str(s))
                        }
                        (x, y) => {
                            let (Some(x), Some(y)) = (x.as_num(), y.as_num()) else { break op };
                            set!(d, Value::Num(x + y))
                        }
                    },
                    Op::Sub { d, a, b } => nums!(
                        a,
                        b,
                        |x, y| match x.checked_sub(y) {
                            Some(z) => set!(d, Value::Int(z)),
                            None => set!(d, Value::Num(x as f64 - y as f64)),
                        },
                        |x, y| set!(d, Value::Num(x - y))
                    ),
                    Op::Mul { d, a, b } => nums!(
                        a,
                        b,
                        |x, y| match x.checked_mul(y) {
                            Some(z) if z != 0 || (x >= 0 && y >= 0) => set!(d, Value::Int(z)),
                            _ => set!(d, Value::Num(x as f64 * y as f64)),
                        },
                        |x, y| set!(d, Value::Num(x * y))
                    ),
                    Op::Div { d, a, b } => nums!(a, b, |x, y| if y > 0 && x > 0 && x % y == 0 { set!(d, Value::Int(x / y)) } else { num!(d, x as f64 / y as f64) }, |x, y| num!(d, x / y)),
                    Op::Mod { d, a, b } => nums!(a, b, |x, y| if y > 0 && x >= 0 { set!(d, Value::Int(x % y)) } else { num!(d, fmod(x as f64, y as f64)) }, |x, y| num!(d, fmod(x, y))),
                    Op::Pow { d, a, b } => nums!(a, b, |x, y| num!(d, math::pow(x as f64, y as f64)), |x, y| num!(d, math::pow(x, y))),
                    Op::And { d, a, b } => bits!(d, a, b, |x, y| Value::Int(x & y)),
                    Op::Or { d, a, b } => bits!(d, a, b, |x, y| Value::Int(x | y)),
                    Op::Xor { d, a, b } => bits!(d, a, b, |x, y| Value::Int(x ^ y)),
                    Op::Shl { d, a, b } => bits!(d, a, b, |x, y| Value::Int(x.wrapping_shl(y as u32))),
                    Op::Shr { d, a, b } => bits!(d, a, b, |x, y| Value::Int(x.wrapping_shr(y as u32))),
                    Op::Ushr { d, a, b } => {
                        let (x, y) = nums!(a, b, |x, y| (x, y), |x, y| (to_i32(x), to_i32(y)));
                        num!(d, (x as u32).wrapping_shr(y as u32) as f64)
                    }
                    Op::Lt { d, a, b } => set!(d, Value::Bool(less!(a, b, <))),
                    Op::Le { d, a, b } => set!(d, Value::Bool(less!(a, b, <=))),
                    Op::Gt { d, a, b } => set!(d, Value::Bool(less!(a, b, >))),
                    Op::Ge { d, a, b } => set!(d, Value::Bool(less!(a, b, >=))),
                    Op::Eq { a, b, .. } | Op::Ne { a, b, .. } | Op::Seq { a, b, .. } | Op::Sne { a, b, .. } if rope(&r!(a), rk!(b)) => break op,
                    Op::Eq { d, a, b } | Op::Ne { d, a, b } => match same_kind_eq(&r!(a), rk!(b)) {
                        Some(v) => set!(d, Value::Bool(v == matches!(op, Op::Eq { .. }))),
                        None => break op,
                    },
                    Op::Seq { d, a, b } | Op::Sne { d, a, b } => set!(d, Value::Bool(strict_eq(&r!(a), rk!(b)) == matches!(op, Op::Seq { .. }))),
                    Op::Not { d, a } => set!(d, Value::Bool(!yes(&r!(a)))),
                    Op::Neg { d, a } => match &r!(a) {
                        Value::Int(i) if *i != 0 && *i != i32::MIN => set!(d, Value::Int(-i)),
                        v => match v.as_num() {
                            Some(n) => set!(d, Value::Num(-n)),
                            None => break op,
                        },
                    },
                    Op::BitNot { d, a } => match &r!(a) {
                        Value::Int(i) => set!(d, Value::Int(!i)),
                        _ => break op,
                    },
                    Op::Typeof { d, a } => {
                        let t = self.type_of(&r!(a));
                        set!(d, Value::Str(self.atoms.get(t)));
                    }

                    Op::NewObj { d } => set!(d, Value::Obj(self.heap.alloc(Obj::new(Some(self.p.object), Kind::Plain, 0)))),
                    Op::NewArr { d, b, n } => {
                        let v = regs[b as usize..(b + n) as usize].iter_mut().map(take).collect();
                        set!(d, self.new_array(v));
                    }
                    Op::Call { d, b, n } => {
                        let at = b as usize;
                        let Value::Obj(f) = regs[at] else { break op };
                        let x = match &self.heap[f].kind {
                            Kind::Func { code: c, env: e, .. } if c.fl & (GEN | ASYNC | CLASS) == 0 && self.ready(base + at) => {
                                let Some(c) = c.code.get() else { break op };
                                open!(c.clone(), *e, f, take(&mut regs[at + 1]), None, d, at + 2, n)
                            }
                            Kind::Native(x) => x.2,
                            Kind::Clos(x) => x.0,
                            _ => break op,
                        };
                        let fr = &mut self.frames[top];
                        fr.pc = (code.ops.len() - ip.len()) as u32;
                        fr.env = env;
                        if let Some(op) = self.reach(stack, f, x, base + at, n as usize, base + d as usize) {
                            // il registro dell'operazione è quello di questa chiamata
                            return if let Op::Follow { .. } = op { Op::Follow { d } } else { op };
                        }
                        regs = &mut stack[base..end];
                    }
                    Op::New { d, b, n } => {
                        let at = b as usize;
                        let (Value::Obj(f), Value::Obj(nt)) = (&regs[at], &regs[at + 1]) else { break op };
                        let (f, nt) = (*f, *nt);
                        let Kind::Func { code: c, env: e, .. } = &self.heap[f].kind else { break op };
                        if !self.heap[f].is(CTOR) || !self.ready(base + at) {
                            break op;
                        }
                        let Some(c) = c.code.get() else { break op };
                        let (c, e) = (c.clone(), *e);
                        let this = if c.fl as u16 & (DERIVED | CLASS) == DERIVED | CLASS {
                            Value::Hole
                        } else {
                            match self.heap[nt].props.get(&self.prototype) {
                                Some(Prop { v: Value::Obj(p), .. }) if !self.heap[*p].is(EXOTIC) => {
                                    let p = *p;
                                    Value::Obj(self.heap.alloc(Obj::new(Some(p), Kind::Plain, 0)))
                                }
                                _ => break op,
                            }
                        };
                        open!(c, e, f, this, Some(nt), d, at + 2, n)
                    }
                    Op::Ret { a } => {
                        let f = &mut self.frames[top];
                        let Ret::Reg(d) = f.ret else { break op };
                        if code.fl & (GEN | ASYNC) as u32 != 0 {
                            break op;
                        }
                        let mut v = take(&mut r!(a));
                        if f.nt.is_some() && v.obj().is_none() {
                            v = take(&mut f.this);
                        }
                        // il quadro finito si smonta qui: è quasi sempre vuoto
                        if let Some(Frame { code, mut this, .. }) = self.frames.pop() {
                            put(&mut this, Value::Undef);
                            forget(this);
                            drop(code);
                        }
                        let at = self.frames[top - 1].base as usize + d as usize;
                        put(&mut stack[at], v);
                        continue 'frame;
                    }
                    _ => break op,
                }
            };
            let f = &mut self.frames[top];
            f.pc = (code.ops.len() - ip.len()) as u32;
            f.env = env;
            return op;
        }
    }

    /// Una nativa chiamata dalla via rapida: il risultato va in `d`. Torna quello che resta da fare a `run`.
    #[inline(never)]
    fn reach(&mut self, stack: &mut Vec<Value>, f: O, x: Native, at: usize, n: usize, d: usize) -> Option<Op> {
        // gli originali restano nei registri, dove la pulizia li vede
        let (this, a) = (stack[at + 1].clone(), &stack[at + 2..at + 2 + n]);
        let mut few = [const { Value::Undef }; 4];
        let many;
        let a = if n <= few.len() {
            few.iter_mut().zip(a).for_each(|(x, v)| *x = v.clone());
            &few[..n]
        } else {
            many = a.to_vec();
            &many
        };
        swap(&mut self.stack, stack);
        let r = self.native(f, x, &this, a, None);
        swap(&mut self.stack, stack);
        match r {
            Ok(v) => stack[d] = v,
            Err(e) => {
                self.thrown = e;
                return Some(Op::Raise);
            }
        }
        match self.tail {
            Tail::No if self.full() => Some(Op::Tick),
            Tail::No => None,
            _ => Some(Op::Follow { d: 0 }),
        }
    }
    fn scope(&mut self, up: Option<O>, v: Vec<Value>) -> O {
        self.heap.since += v.len() / 2;
        let mut ob = Obj::new(up, Kind::Env, 0);
        ob.elems = v;
        self.heap.alloc(ob)
    }
}
