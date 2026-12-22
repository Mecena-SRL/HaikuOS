//! `Function` e il suo prototipo.
use super::value::*;
use super::*;
use alloc::vec::Vec;

/// Codice fatto da testo: `new Function("a", "return a")` e i costruttori di generatori e `async`.
fn make<const FL: u16>(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (body, params) = a.split_last().map_or((None, &[][..]), |(b, p)| (Some(b), p));
    let mut ps = String::new();
    for (i, p) in params.iter().enumerate() {
        ps += if i > 0 { "," } else { "" };
        ps += it.to_str(p)?.as_str();
    }
    let body = body.map_or(Ok(Str::from("")), |b| it.to_str(b))?;
    let (f, text) = match parse::function(&ps, body.as_str(), FL, &mut it.atoms, it.floor) {
        Ok(x) => x,
        Err(e) => return Err(it.syntax_error(&e)),
    };
    let src = Rc::new(Source { value: true, ..Interp::source(&text, "anonymous") });
    let code = match compile::compile(f, &mut it.atoms, src, None, it.floor) {
        Ok(c) => c,
        Err(e) => return Err(it.syntax_error(&e)),
    };
    // il programma è solo la funzione fra parentesi: il suo valore è lei
    let (nt, f) = (it.nt, it.exec(code, it.global.into(), None)?);
    it.hold(&f);
    if let (Some(nt), Value::Obj(o)) = (nt, &f) {
        if let Value::Obj(p) = it.get(&nt.into(), "prototype")? {
            it.heap[*o].proto = Some(p);
        }
    }
    Ok(f)
}
fn call(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    it.tail = Tail::Call(t.clone(), arg(a, 0).clone(), a.get(1..).unwrap_or(&[]).to_vec());
    Ok(Value::Undef)
}
fn apply(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    if !it.is_callable(t) {
        return it.fail("TypeError", "Function.prototype.apply was called on a value that is not a function");
    }
    let v = if arg(a, 1).is_nil() { Vec::new() } else { it.array_like(arg(a, 1))? };
    it.tail = Tail::Call(t.clone(), arg(a, 0).clone(), v);
    Ok(Value::Undef)
}
fn bind(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let Some(f) = t.obj().filter(|_| it.is_callable(t)) else { return it.fail("TypeError", "Bind must be called on a function") };
    let v = a.get(1..).unwrap_or(&[]).to_vec();
    let (proto, fl, n) = (it.proto_of(f)?, it.heap[f].flags & CTOR | CALL, v.len());
    let o = it.alloc(Obj::new(proto, Kind::Bound((f, arg(a, 0).clone(), v).into()), fl));
    let k = it.key("length");
    let mut len = 0.0;
    if it.own(f, &k)?.is_some() {
        if let Some(l) = it.get(t, "length")?.as_num() {
            len = (math::trunc(l) - n as f64).max(0.0);
        }
    }
    it.set_raw(o, "length", Value::num(len), C);
    let name = match it.get(t, "name")? {
        Value::Str(s) => s,
        _ => "".into(),
    };
    let name = it.cat(&"bound ".into(), &name)?;
    it.set_raw(o, "name", name.into(), C);
    Ok(o.into())
}
pub fn to_string(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let Some(o) = t.obj().filter(|_| it.is_callable(t)) else { return it.fail("TypeError", "Function.prototype.toString requires that 'this' be a Function") };
    if let Kind::Func { code, .. } = &it.heap[o].kind {
        if !code.src.hidden {
            return Ok(code.src.text.get(code.start as usize..code.end as usize).unwrap_or("").into());
        }
    }
    // un nome che non si può scrivere (`$&`) si salta
    let good = |n: &str| n.starts_with("@@") || n.chars().enumerate().all(|(i, c)| if i == 0 { super::lex::id_start(c) } else { super::lex::id_part(c) });
    let name = match &it.heap[o].kind {
        Kind::Native(d) if !good(d.0.trim_start_matches("get ").trim_start_matches("set ")) => String::new(),
        Kind::Native(d) => d.0.replace("@@", "[Symbol.") + if d.0.contains("@@") { "]" } else { "" },
        Kind::Func { code, .. } => code.name.as_ref().map_or(String::new(), |n| n.as_str().into()),
        _ => String::new(),
    };
    Ok(format!("function {name}() {{ [native code] }}").into())
}
fn has_instance(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    match t {
        Value::Obj(c) => it.has_instance(arg(a, 0), *c).map(Value::Bool),
        _ => Ok(false.into()),
    }
}
fn empty(_it: &mut Interp, _t: &Value, _: &[Value]) -> Res {
    Ok(Value::Undef)
}
fn thrower(it: &mut Interp, _t: &Value, _: &[Value]) -> Res {
    it.fail("TypeError", "'caller', 'callee', and 'arguments' properties may not be accessed on strict mode functions or the arguments objects for calls to them")
}

/// `next`, `return`, `throw` dei generatori.
fn gen<const M: u8>(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    it.gen_resume(t, M, arg(a, 0).clone())
}
fn async_gen<const M: u8>(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    match t {
        Value::Obj(g) if matches!(&it.heap[*g].kind, Kind::Gen(x) if x.asy) => Ok(it.gen_ask(*g, M, arg(a, 0).clone()).into()),
        _ => {
            let e = it.err("TypeError", "AsyncGenerator method called on incompatible receiver");
            let p = it.new_promise();
            it.settle(p, false, e);
            Ok(p.into())
        }
    }
}

pub static CTORS: [Def; 4] = [
    Def("Function", 1, make::<0>), Def("GeneratorFunction", 1, make::<{ GEN }>), Def("AsyncFunction", 1, make::<{ ASYNC }>), Def("AsyncGeneratorFunction", 1, make::<{ ASYNC | GEN }>),
];
pub static PROTO: &[Def] = &[Def("apply", 2, apply), Def("bind", 1, bind), Def("call", 1, call), Def("toString", 0, to_string)];
pub static EMPTY: Def = Def("", 0, empty);
pub static THROWER: Def = Def("", 0, thrower);
pub static HAS_INSTANCE: Def = Def("@@hasInstance", 1, has_instance);
pub static GEN_PROTO: &[Def] = &[Def("next", 1, gen::<0>), Def("return", 1, gen::<2>), Def("throw", 1, gen::<1>)];
pub static ASYNC_GEN_PROTO: &[Def] = &[Def("next", 1, async_gen::<0>), Def("return", 1, async_gen::<2>), Def("throw", 1, async_gen::<1>)];
