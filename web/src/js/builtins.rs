//! Gli oggetti di serie: qui si montano le tabelle delle funzioni native, poi `prelude.js` aggiunge quelle
//! scritte in JavaScript. In fondo: console, timer ed esecuzione dei programmi per chi ospita il motore.
use super::value::*;
use super::*;
use super::{array, coll, date, function, json, math, number, object, promise, proxy, regexp, string, typed};
use alloc::vec::Vec;

/// Una funzione nativa: le sue proprietà nascono quando qualcuno le guarda.
pub fn native(it: &mut Interp, d: &'static Def, fl: u16) -> O {
    it.heap.alloc(Obj::new(Some(it.p.function), Kind::Native(d), CALL | LAZY | fl))
}
/// Mette una nativa in un oggetto; `get x` e `set x` formano una proprietà a funzione.
fn add(it: &mut Interp, o: O, d: &'static Def, f: u8) -> O {
    let x = native(it, d, 0);
    let (name, set) = match (d.0.strip_prefix("get "), d.0.strip_prefix("set ")) {
        (Some(n), _) => (n, false),
        (_, Some(n)) => (n, true),
        _ => {
            it.set_raw(o, d.0, x.into(), f);
            return x;
        }
    };
    let k = it.atom(name);
    let (g, s) = match it.heap[o].props.get(&k) {
        Some(Prop { v: Value::Acc(g, s), .. }) => (*g, *s),
        _ => (None, None),
    };
    it.set_raw(o, name, if set { Value::Acc(g, Some(x)) } else { Value::Acc(Some(x), s) }, f & !W);
    x
}
pub fn table(it: &mut Interp, o: O, t: &'static [Def]) {
    for d in t {
        add(it, o, d, WC);
    }
}
/// Come `table`, per gli oggetti della pagina: i cicli `for…in` li vedono.
pub fn open_table(it: &mut Interp, o: O, t: &'static [Def]) {
    for d in t {
        add(it, o, d, WEC);
    }
}
/// Un costruttore con il suo prototipo, visibile da tutti.
pub fn class(it: &mut Interp, d: &'static Def, proto: O, t: &'static [Def], st: &'static [Def]) -> O {
    let c = native(it, d, CTOR);
    it.set_raw(c, "prototype", proto.into(), 0);
    it.set_raw(proto, "constructor", c.into(), WC);
    table(it, proto, t);
    table(it, c, st);
    it.set_raw(it.global, d.0, c.into(), WC);
    c
}
/// Un oggetto globale che raccoglie funzioni (`Math`, `JSON`…).
fn space(it: &mut Interp, name: &str, t: &'static [Def]) -> O {
    let o = it.new_obj();
    table(it, o, t);
    it.set_raw(it.global, name, o.into(), WC);
    o
}

fn this_value(_: &mut Interp, t: &Value, _: &[Value]) -> Res {
    Ok(t.clone())
}
fn eval(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    it.indirect_eval(arg(a, 0))
}
static SPECIES: Def = Def("get @@species", 0, this_value);
static EVAL: Def = Def("eval", 1, eval);
static SELF_ITER: Def = Def("@@iterator", 0, this_value);
static SELF_ASYNC_ITER: Def = Def("@@asyncIterator", 0, this_value);
const PRELUDE: &str = include_str!("prelude.js");

pub fn install(it: &mut Interp) {
    let p = it.p;
    let g = it.global;
    // chi eredita da chi
    p.all(&mut |o| it.heap[o].proto = Some(p.object));
    it.heap[p.object].proto = None;
    for (parent, v) in [
        (p.error, &[p.type_error, p.range_error, p.syntax_error, p.reference_error, p.eval_error, p.uri_error, p.aggregate_error][..]),
        (p.iterator, &[p.array_iterator, p.string_iterator, p.map_iterator, p.set_iterator, p.regexp_iterator, p.generator]),
        (p.async_iterator, &[p.async_generator]),
        (p.function, &[p.generator_function, p.async_function, p.async_generator_function]),
    ] {
        v.iter().for_each(|o| it.heap[*o].proto = Some(parent));
    }
    it.heap[p.function].kind = Kind::Native(&function::EMPTY);
    it.heap[p.function].flags = CALL | LAZY;
    it.heap[p.array].kind = Kind::Array(0);
    it.heap[p.string].kind = Kind::Prim("".into());
    it.heap[p.string].flags = EXOTIC;
    it.heap[p.number].kind = Kind::Prim(Value::Int(0));
    it.heap[p.boolean].kind = Kind::Prim(Value::Bool(false));

    for (k, v) in [("undefined", Value::Undef), ("NaN", Value::Num(f64::NAN)), ("Infinity", Value::Num(f64::INFINITY))] {
        it.set_raw(g, k, v, 0);
    }
    it.set_raw(g, "globalThis", g.into(), WC);

    // Object e Function
    class(it, &object::CTOR, p.object, object::PROTO, object::STATIC);
    let func = class(it, &function::CTORS[0], p.function, function::PROTO, &[]);
    it.p.has_instance = add(it, p.function, &function::HAS_INSTANCE, 0);
    let t = native(it, &function::THROWER, 0);
    it.touch(t);
    it.heap[t].props.v.iter_mut().for_each(|p| p.f = 0);
    it.heap[t].flags |= NOEXT;
    it.p.thrower = t;
    for k in ["caller", "arguments"] {
        it.set_raw(p.function, k, Value::Acc(Some(t), Some(t)), C);
    }
    let kinds = [(p.generator_function, Some((p.generator, function::GEN_PROTO, "Generator")), "GeneratorFunction"), (p.async_function, None, "AsyncFunction"), (p.async_generator_function, Some((p.async_generator, function::ASYNC_GEN_PROTO, "AsyncGenerator")), "AsyncGeneratorFunction")];
    for (d, (fp, inner, tag)) in function::CTORS[1..].iter().zip(kinds) {
        // questi costruttori non sono globali
        let c = native(it, d, CTOR);
        it.heap[c].proto = Some(func);
        it.set_raw(c, "prototype", fp.into(), 0);
        it.set_raw(fp, "constructor", c.into(), C);
        if let Some((gp, t, tag)) = inner {
            it.set_raw(fp, "prototype", gp.into(), C);
            it.set_raw(gp, "constructor", fp.into(), C);
            table(it, gp, t);
            it.set_raw(gp, "@@toStringTag", tag.into(), C);
        }
        it.set_raw(fp, "@@toStringTag", tag.into(), C);
    }
    let next = it.atom("next");
    it.gen_next = it.heap[p.generator].props.get(&next).and_then(|p| p.v.obj());
    it.p.eval = add(it, g, &EVAL, WC);

    // Errori
    let protos = [p.error, p.type_error, p.range_error, p.syntax_error, p.reference_error, p.eval_error, p.uri_error, p.aggregate_error];
    let mut base = None;
    for (d, proto) in object::ERRORS.iter().zip(protos) {
        let c = class(it, d, proto, &[], &[]);
        it.set_raw(proto, "name", d.0.into(), WC);
        it.set_raw(proto, "message", "".into(), WC);
        match base {
            None => base = Some(c),
            b => it.heap[c].proto = b,
        }
    }
    table(it, p.error, object::ERR_PROTO);
    if let Some(e) = base {
        table(it, e, object::ERR_STATIC);
    }

    // Valori semplici
    class(it, &object::BOOLEAN, p.boolean, object::BOOL_PROTO, &[]);
    let sym = class(it, &object::SYMBOL, p.symbol, object::SYM_PROTO, object::SYM_STATIC);
    add(it, p.symbol, &object::SYM_PRIM, C);
    for n in Symbols::NAMES {
        if let Some(s) = it.n.find(n).cloned() {
            it.set_raw(sym, n, Value::Sym(s), 0);
        }
    }
    let num = class(it, &number::CTOR, p.number, number::PROTO, number::STATIC);
    for d in number::PARSE {
        let f = add(it, g, d, WC);
        it.set_raw(num, d.0, f.into(), WC);
    }
    for (k, v) in [
        ("MAX_SAFE_INTEGER", 9007199254740991.0), ("MIN_SAFE_INTEGER", -9007199254740991.0), ("MAX_VALUE", f64::MAX), ("MIN_VALUE", 5e-324), ("EPSILON", f64::EPSILON), ("POSITIVE_INFINITY", f64::INFINITY),
        ("NEGATIVE_INFINITY", f64::NEG_INFINITY), ("NaN", f64::NAN),
    ] {
        it.set_raw(num, k, Value::num(v), 0);
    }
    class(it, &number::BIG, p.bigint, number::BIG_PROTO, number::BIG_STATIC);
    table(it, g, number::GLOBAL);
    table(it, g, base64::GLOBAL);
    class(it, &string::CTOR, p.string, string::PROTO, string::STATIC);
    table(it, p.string, string::HTML);
    same(it, p.string, "trimStart", "trimLeft");
    same(it, p.string, "trimEnd", "trimRight");
    let m = space(it, "Math", math::MATH);
    for (k, v) in math::CONSTS {
        it.set_raw(m, k, Value::num(*v), 0);
    }
    let j = space(it, "JSON", json::JSON);
    let r = space(it, "Reflect", proxy::REFLECT);

    // Raccolte
    it.p.array_ctor = class(it, &array::CTOR, p.array, array::PROTO, array::STATIC);
    it.p.array_values = add(it, p.array, &array::VALUES, WC);
    it.set_raw(p.array, "@@iterator", it.p.array_values.into(), WC);
    let to_string = add(it, p.array, &array::TO_STRING, WC);
    let un = it.alloc(Obj::new(None, Kind::Plain, 0));
    for k in ["at", "copyWithin", "entries", "fill", "find", "findIndex", "findLast", "findLastIndex", "flat", "flatMap", "includes", "keys", "toReversed", "toSorted", "toSpliced", "values"] {
        it.set_raw(un, k, true.into(), WEC);
    }
    it.set_raw(p.array, "@@unscopables", un.into(), C);
    let tables = [(p.map, coll::MAP), (p.set, coll::SET), (p.weakmap, coll::WEAKMAP), (p.weakset, coll::WEAKSET), (p.weakref, coll::WEAKREF), (p.finreg, coll::FINREG)];
    let mut species = alloc::vec![it.p.array_ctor];
    for (d, (proto, t)) in coll::CTORS.iter().zip(tables) {
        let c = class(it, d, proto, t, &[]);
        it.set_raw(proto, "@@toStringTag", d.0.into(), C);
        if species.len() < 3 {
            species.push(c);
        }
    }
    same(it, p.map, "entries", "@@iterator");
    same(it, p.set, "values", "keys");
    same(it, p.set, "values", "@@iterator");
    for (proto, i, tag) in [(p.array_iterator, 0, "Array"), (p.string_iterator, 1, "String"), (p.map_iterator, 2, "Map"), (p.set_iterator, 2, "Set"), (p.regexp_iterator, 3, "RegExp String")] {
        let f = add(it, proto, &coll::NEXTS[i], WC);
        it.nexts.push(f);
        it.set_raw(proto, "@@toStringTag", format!("{tag} Iterator").into(), C);
    }
    it.array_next = Some((next, it.nexts[0]));
    add(it, p.iterator, &SELF_ITER, WC);
    add(it, p.async_iterator, &SELF_ASYNC_ITER, WC);

    // Dati binari
    it.p.buffer_ctor = class(it, &typed::BUFFER_CTOR, p.buffer, typed::BUFFER, typed::BUFFER_STATIC);
    class(it, &typed::DATA_CTOR, p.dataview, typed::DATA, &[]);
    let ta = native(it, &typed::ABSTRACT, CTOR);
    it.p.typed_ctor = ta;
    it.set_raw(ta, "prototype", p.typed_array.into(), 0);
    it.set_raw(p.typed_array, "constructor", ta.into(), WC);
    table(it, p.typed_array, typed::TYPED);
    same(it, p.typed_array, "values", "@@iterator");
    it.set_raw(p.typed_array, "toString", to_string.into(), WC);
    for (d, t) in typed::CTORS.iter().zip(&typed::TYPES) {
        let proto = it.heap.alloc(Obj::new(Some(p.typed_array), Kind::Plain, 0));
        let (m, s) = if d.0 == "Uint8Array" { (base64::PROTO, base64::STATIC) } else { Default::default() };
        let c = class(it, d, proto, m, s);
        it.heap[c].proto = Some(ta);
        for o in [c, proto] {
            it.set_raw(o, "BYTES_PER_ELEMENT", t.1.into(), 0);
        }
        it.typed_protos.push(proto);
        it.typed_ctors.push(c);
    }

    let at = space(it, "Atomics", typed::ATOMICS);
    it.set_raw(at, "@@toStringTag", "Atomics".into(), C);

    // Date, espressioni regolari, promesse, Proxy
    class(it, &date::CTOR, p.date, date::PROTO, date::STATIC);
    add(it, p.date, &date::PRIM, C);
    same(it, p.date, "toUTCString", "toGMTString");
    it.p.regexp_ctor = class(it, &regexp::CTOR, p.regexp, regexp::PROTO, regexp::STATIC);
    let exec = it.atom("exec");
    it.p.regexp_exec = it.heap[p.regexp].props.get(&exec).and_then(|p| p.v.obj()).unwrap_or(p.regexp_exec);
    it.p.promise_ctor = class(it, &promise::CTOR, p.promise, &[], promise::STATIC);
    it.p.promise_then = add(it, p.promise, &promise::PROTO[0], WC);
    add(it, g, &promise::MICROTASK, WEC);
    let px = native(it, &proxy::CTOR, CTOR);
    table(it, px, proxy::STATIC);
    it.set_raw(g, "Proxy", px.into(), WC);
    species.extend([it.p.regexp_ctor, it.p.promise_ctor, it.p.buffer_ctor, ta]);
    for c in species {
        add(it, c, &SPECIES, C);
    }
    for (o, tag) in [(p.symbol, "Symbol"), (p.bigint, "BigInt"), (p.promise, "Promise"), (p.buffer, "ArrayBuffer"), (p.dataview, "DataView"), (m, "Math"), (j, "JSON"), (r, "Reflect")] {
        it.set_raw(o, "@@toStringTag", tag.into(), C);
    }

    let c = space(it, "console", CONSOLE);
    it.set_raw(c, "@@toStringTag", "console".into(), C);
    for d in TIMERS {
        add(it, g, d, WEC);
    }
    // le funzioni scritte in JavaScript ricevono un oggetto con le native che servono solo a loro
    let h = it.new_obj();
    table(it, h, HELP);
    for (k, v) in [("TA", ta), ("ArrayIteratorPrototype", p.array_iterator), ("Iterator", p.iterator), ("AsyncIterator", p.async_iterator)] {
        it.set_raw(h, k, v.into(), WC);
    }
    match it.hidden(PRELUDE).and_then(|f| it.call(&f, &Value::Undef, &[h.into()])) {
        Ok(v) => it.add_helpers(&v),
        Err(e) => it.uncaught(&e),
    }
}
/// Un altro nome per la stessa funzione.
fn same(it: &mut Interp, o: O, from: &str, to: &str) {
    let k = it.atom(from);
    if let Some(v) = it.heap[o].props.get(&k).map(|p| p.v.clone()) {
        it.set_raw(o, to, v, WC);
    }
}

// ── Per il preludio ───────────────────────────────────────────────────────────────────────────

/// Copia i metodi di un oggetto in un altro come se fossero nati lì: nascosti ai cicli.
fn def(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (Value::Obj(to), Value::Obj(from)) = (arg(a, 0), arg(a, 1)) else { return Ok(Value::Undef) };
    for k in it.own_keys(*from)? {
        if let Some((v, _)) = it.own(*from, &k)? {
            let f = if let Value::Acc(..) = v { C } else { WC };
            it.put_own(*to, &k, v, f);
        }
    }
    Ok(a[0].clone())
}
/// Rende costruibile con `new` una funzione del motore (`a[1]` = il suo prototipo, se c'è già).
fn ctor(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    if let Value::Obj(f) = arg(a, 0) {
        it.heap[*f].flags |= CTOR;
        it.touch(*f);
        let p = match arg(a, 1) {
            Value::Obj(p) => *p,
            _ => {
                let p = it.new_obj();
                it.set_raw(p, "constructor", (*f).into(), WC);
                p
            }
        };
        it.set_raw(*f, "prototype", p.into(), 0);
    }
    Ok(arg(a, 0).clone())
}
fn is_ctor(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    Ok(it.is_ctor(arg(a, 0)).into())
}
fn to_obj(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    it.to_object(arg(a, 0)).map(Value::Obj)
}
/// Costruttore da usare al posto di quello di serie `a[1]` (`Symbol.species`).
fn species_of(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    it.species_or(arg(a, 0), arg(a, 1).clone())
}
/// Un array di `a[0]` posti vuoti.
fn blank(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let n = it.to_len(arg(a, 0))?;
    it.room(n * 16, "Invalid array length")?;
    Ok(it.new_array(alloc::vec![Value::Undef; n]))
}
/// Che cos'è un oggetto, senza chiederlo a lui.
fn kind(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let Value::Obj(o) = arg(a, 0) else { return Ok("".into()) };
    Ok(match &it.heap[*o].kind {
        Kind::Array(_) => "Array",
        Kind::Error => "Error",
        Kind::Prim(_) => "Prim",
        Kind::Date(_) => "Date",
        Kind::Regex(_) => "RegExp",
        Kind::Map(_) => "Map",
        Kind::Set(_) => "Set",
        Kind::Promise(_) => "Promise",
        Kind::Buf(_) => "ArrayBuffer",
        Kind::View(_) => "TypedArray",
        Kind::Data(_) => "DataView",
        Kind::Plain => "Object",
        _ if it.heap[*o].is(CALL) => "Function",
        _ => "",
    }
    .into())
}
fn show(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    Ok(it.show(arg(a, 0)).into())
}
fn key(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let k = it.to_key(arg(a, 0))?;
    Ok(it.key_val(&k))
}
fn own(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let (o, k) = (it.to_object(arg(a, 0))?, it.to_key(arg(a, 1))?);
    Ok(it.own(o, &k)?.is_some().into())
}
fn instance(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let c = it.to_object(arg(a, 1))?;
    it.has_instance(arg(a, 0), c).map(Value::Bool)
}
/// Il valore dentro `Object(1)`.
fn prim(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    Ok(match arg(a, 0).obj().map(|o| &it.heap[o].kind) {
        Some(Kind::Prim(v)) => v.clone(),
        _ => Value::Undef,
    })
}
/// `a[1]` o `a[2]` quando la promessa `a[0]` finisce, senza creare altre promesse.
fn settled(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    if let Value::Obj(p) = arg(a, 0) {
        it.on_settle(*p, arg(a, 1).clone(), arg(a, 2).clone());
    }
    Ok(Value::Undef)
}
fn report(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    it.report(arg(a, 0));
    Ok(Value::Undef)
}
/// Date e numeri nelle varie lingue (`intl.js`).
fn load(it: &mut Interp, _t: &Value, _: &[Value]) -> Res {
    let f = it.hidden(include_str!("intl.js"))?;
    let h = it.new_obj();
    table(it, h, HELP);
    it.call(&f, &Value::Undef, &[h.into()])
}
fn origin(it: &mut Interp, _t: &Value, _: &[Value]) -> Res {
    Ok(Value::num(it.origin))
}
fn now(it: &mut Interp, _t: &Value, _: &[Value]) -> Res {
    Ok(Value::Num(it.clock()))
}
fn times(it: &mut Interp, _t: &Value, _: &[Value]) -> Res {
    let v = it.host.times.map(Value::Num).to_vec();
    Ok(it.new_array(v))
}
fn tz(it: &mut Interp, _t: &Value, _: &[Value]) -> Res {
    Ok(it.tz.into())
}
pub static HELP: &[Def] = &[
    Def("def", 2, def), Def("ctor", 1, ctor), Def("isCtor", 1, is_ctor), Def("obj", 1, to_obj), Def("speciesOf", 2, species_of), Def("blank", 1, blank), Def("kind", 1, kind), Def("now", 0, now), Def("tz", 0, tz),
    Def("len", 1, array::len), Def("species", 2, array::species), Def("gather", 2, array::gather), Def("sortText", 1, array::sort_text), Def("scatter", 4, array::scatter), Def("list", 1, array::list),
    Def("valid", 1, typed::valid), Def("typedSpecies", 1, typed::species_new), Def("typedCreate", 2, typed::create), Def("sortNum", 1, typed::sort_num), Def("clone", 1, typed::clone), Def("show", 1, show),
    Def("key", 1, key), Def("own", 2, own), Def("instance", 2, instance), Def("prim", 1, prim), Def("settled", 3, settled), Def("report", 1, report), Def("load", 0, load), Def("origin", 0, origin), Def("times", 0, times),
    Def("apply", 3, proxy::r_apply), Def("names", 1, names),
];
/// Quanti elementi di un array si leggono per posizione, poi le altre chiavi visibili.
fn names(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let Value::Obj(o) = arg(a, 0) else { return Ok(Value::Undef) };
    let ob = &it.heap[*o];
    let n = if it.dense(*o) { ob.elems.len() } else { 0 };
    let mut v = alloc::vec![n.into()];
    if n > 0 {
        v.extend(ob.props.iter().filter(|(k, p)| !k.is(SYM) && p.f & E != 0).map(|x| Value::from(x.0.clone())));
    } else if let Value::Obj(all) = object::list::<0>(it, t, a)? {
        v.append(&mut it.heap[all].elems);
    }
    Ok(it.new_array(v))
}

impl Interp {
    /// Codice del motore, scritto in JavaScript: torna il valore dell'ultima espressione.
    pub fn hidden(&mut self, text: &str) -> Res {
        let src = Source { hidden: true, value: true, ..Self::source(text, "haiku") };
        let (c, _) = self.compile(src, Goal::Script, None)?;
        self.exec(c, Value::Undef, None)
    }
    /// Le funzioni di un oggetto diventano chiamabili con `help`.
    pub fn add_helpers(&mut self, v: &Value) {
        let Value::Obj(o) = v else { return };
        for k in self.own_keys(*o).unwrap_or_default() {
            if let (Key::S(k), Ok(Value::Obj(f))) = (&k, self.get_v(v, &k)) {
                self.helpers.retain(|h| !h.0.same(k));
                self.helpers.push((k.clone(), f));
            }
        }
    }

    // ── Programmi ─────────────────────────────────────────────────────────────────────────

    /// Esegue un programma e i lavori che lascia in coda; torna il valore dell'ultima espressione.
    pub fn eval_source(&mut self, text: &str) -> Result<Value, String> {
        let r = self.run_source(text, "script", true);
        if let Ok(Value::Obj(o)) = r {
            self.keep.push(o);
        }
        self.run_jobs();
        if let Some(why) = self.halt {
            return Err(brief!("Error: {why}"));
        }
        r.map_err(|e| self.describe(&e))
    }
    /// Uno script della pagina: un errore finisce nella console.
    pub fn run_script(&mut self, text: &str, url: &str) -> bool {
        let r = self.run_source(text, url, false);
        let ok = r.is_ok();
        if let Err(e) = r {
            self.uncaught(&e);
        }
        ok
    }
    /// Un errore come testo (`TypeError: …`).
    pub fn describe(&mut self, e: &Value) -> String {
        match e {
            Value::Obj(_) => self.inspect(e, 0),
            Value::Sym(_) => self.show(e),
            e => self.to_str(e).map_or(String::new(), |s| brief!("{s}")),
        }
    }
    /// Una riga di console. Chi ne scrive tante perde le prime.
    fn say(&mut self, s: String) {
        if self.log.is_empty() || self.logged > 4 << 20 {
            self.log.clear();
            self.logged = 0;
        }
        self.logged += s.len();
        self.log.push(outside(s));
    }
    /// Un errore che nessuno ha preso.
    pub fn uncaught(&mut self, e: &Value) {
        let at = self.peek(e, "stack").and_then(|s| s.str().and_then(|s| s.as_str().lines().nth(1).map(|l| l.trim().trim_start_matches("at ").to_string())));
        let m = self.describe(e);
        self.say(match at {
            Some(at) => format!("Uncaught {m} ({at})"),
            None => format!("Uncaught {m}"),
        });
    }
    /// Un errore delle interfacce web (`DOMException`).
    pub fn dom_error<X>(&mut self, name: &str, msg: &str) -> Result<X, Value> {
        let e = self.help("domError", &[name.into(), msg.into()])?;
        Err(e)
    }

    // ── Console ───────────────────────────────────────────────────────────────────────────

    /// Una proprietà di dati, propria o ereditata, senza eseguire codice.
    pub fn peek(&mut self, v: &Value, k: &str) -> Option<Value> {
        let k = self.atom(k);
        let mut o = v.obj()?;
        loop {
            match self.heap[o].props.get(&k) {
                Some(Prop { v: Value::Acc(..), .. }) => return None,
                Some(p) => return Some(p.v.clone()),
                None => o = self.heap[o].proto?,
            }
        }
    }
    /// Un valore come lo mostra la console.
    pub fn inspect(&mut self, v: &Value, depth: u32) -> String {
        let o = match v {
            Value::Str(s) if depth > 0 => return brief!("'{s}'"),
            Value::Str(s) => return head(s.as_str(), LINE).into(),
            Value::Big(b) => return self.square(b).to_string(10) + "n",
            Value::Obj(o) => *o,
            Value::Num(n) if *n == 0.0 && n.is_sign_negative() => return "-0".into(),
            v => return self.show(v),
        };
        if self.heap[o].is(CALL) {
            return "[Function]".into();
        }
        if depth > 3 {
            return "[…]".into();
        }
        let list = |v: Vec<String>, a: &str, b: &str| if v.is_empty() { format!("{a}{b}") } else { format!("{a} {} {b}", v.join(", ")) };
        let some = |it: &mut Interp, v: &[Value], all: usize| -> Vec<String> {
            let (mut out, mut n) = (Vec::new(), 0);
            for x in v {
                if n > LINE / 4 {
                    break;
                }
                out.push(if let Value::Hole = x { "".into() } else { it.inspect(x, depth + 1) });
                n += out[out.len() - 1].len();
            }
            if out.len() < all {
                out.push(format!("… altri {}", all - out.len()));
            }
            out
        };
        match &self.heap[o].kind {
            Kind::Array(_) => {
                let e = &self.heap[o].elems;
                let (v, n) = (e[..e.len().min(100)].to_vec(), e.len());
                return list(some(self, &v, n), "[", "]");
            }
            Kind::Date(t) => return if t.is_nan() { "Invalid Date".into() } else { date::iso(*t) },
            Kind::Regex(r) => return brief!("/{}/{}", r.source, r.flags),
            k @ (Kind::Map(c) | Kind::Set(c)) => {
                let (map, n) = (matches!(k, Kind::Map(_)), c.len());
                let v: Vec<(Value, Value)> = c.pairs().take(100).map(|(k, v)| (k.clone(), v.clone())).collect();
                let v = v.iter().map(|(k, v)| if map { brief!("{} => {}", self.inspect(k, depth + 1), self.inspect(v, depth + 1)) } else { self.inspect(k, depth + 1) }).collect();
                return format!("{}({n}) {}", if map { "Map" } else { "Set" }, list(v, "{", "}"));
            }
            Kind::Prim(x) => {
                let x = x.clone();
                return brief!("[{}: {}]", self.class_name(o), self.inspect(&x, 1));
            }
            Kind::View(w) => {
                let w = *w;
                let v: Vec<Value> = (0..w.len.min(100)).filter_map(|i| self.view_get(&w, i)).collect();
                return format!("{}({}) {}", self.class_name(o), w.len, list(some(self, &v, w.len), "[", "]"));
            }
            _ => {}
        }
        if let (Some(Value::Str(n)), Some(Value::Str(m))) = (self.peek(v, "name"), self.peek(v, "message")) {
            return if m.units() > 0 { brief!("{n}: {m}") } else { brief!("{n}") };
        }
        let c = self.class_name(o);
        if c == "DOMException" {
            return self.to_str(v).map_or(c, |s| brief!("{s}"));
        }
        let (mut parts, mut n) = (Vec::new(), 0);
        for i in 0..self.heap[o].props.v.len() {
            let Prop { k: Some(k), v, f } = &self.heap[o].props.v[i] else { continue };
            if f & E == 0 || k.is(PRIV) {
                continue;
            }
            if n > LINE / 4 {
                parts.push("…".into());
                break;
            }
            let (k, v) = (if k.is(SYM) { brief!("[Symbol({k})]") } else { brief!("{k}") }, v.clone());
            let v = if let Value::Acc(..) = v { "[Getter]".into() } else { self.inspect(&v, depth + 1) };
            parts.push(format!("{k}: {v}"));
            n += parts[parts.len() - 1].len();
        }
        let body = list(parts, "{", "}");
        if c == "Object" { body } else { format!("{c} {body}") }
    }

    // ── Timer e ora ───────────────────────────────────────────────────────────────────────

    /// Ora in millisecondi. Se nessuno dà quella vera, durante uno script avanza con i passi fatti: così un'attesa a
    /// vuoto finisce.
    pub fn clock(&mut self) -> f64 {
        match self.time {
            Some(t) => t().max(self.now_ms),
            None => self.now_ms + (self.steps - self.turn) as f64 / 16384.0,
        }
    }
    /// Chi ospita il motore dà l'ora vera, all'inizio di ogni turno.
    pub fn set_clock(&mut self, now: f64) {
        self.vclock += (now - self.real).max(0.0);
        (self.real, self.now_ms, self.turn) = (now, now, self.steps);
    }
    /// Comincia un compito nuovo della pagina: il suo tempo riparte da zero. Uno script troppo lungo si ferma e gli
    /// altri vanno avanti, ma dopo qualche volta si fermano tutti.
    pub fn fresh(&mut self) {
        self.count();
        self.now_ms = self.clock();
        self.host.limit = self.limit();
        self.host.doc.free = self.host.limit.free;
        self.host.doc.dry.set(false);
        self.since = self.time.map_or(0.0, |t| t());
        (self.steps, self.turn) = (0, 0);
        if self.halt == Some(LATE) && self.late < 3 {
            (self.halt, self.late) = (None, self.late + 1);
        }
        // chi chiama da fuori può aver lasciato roba in giro senza passare dai programmi
        if self.full() {
            let _ = self.pause();
        }
    }
    /// Esegue i timer in attesa, dal più vicino, finché non ce ne sono più (al massimo `max`), portando avanti
    /// l'orologio; quelli oltre 10 secondi restano per il giro dopo.
    pub fn run_timers(&mut self, max: usize) {
        let limit = self.vclock + 10_000.0;
        for _ in 0..max {
            if self.halt.is_some() || !self.fire(limit, true) {
                break;
            }
        }
    }
    /// Fra quanti millisecondi scade il primo timer.
    pub fn next_due(&self) -> Option<f64> {
        self.timers.iter().map(|t| t.at - self.vclock).reduce(f64::min).map(|t| t.max(0.0))
    }
    /// Esegue il timer che scade per primo, se scade entro `limit`; con `skip` l'orologio salta alla scadenza.
    pub fn fire(&mut self, limit: f64, skip: bool) -> bool {
        let Some(i) = (0..self.timers.len()).min_by(|a, b| {
            let (a, b) = (&self.timers[*a], &self.timers[*b]);
            a.at.total_cmp(&b.at).then(a.seq.cmp(&b.seq))
        }) else {
            return false;
        };
        let t = &mut self.timers[i];
        if t.at > limit {
            return false;
        }
        let (f, mut args, at) = (t.f.clone(), t.args.clone(), t.at);
        match t.every {
            Some(d) => {
                self.next_timer += 1;
                (t.at, t.seq) = (if skip { at + d } else { (at + d).max(self.vclock) }, self.next_timer);
            }
            None => drop(self.timers.swap_remove(i)),
        }
        // con tanti timer anche cercare il primo costa
        self.host.doc.toil(self.timers.len() / 8);
        if skip && at > self.vclock {
            let d = at - self.vclock;
            (self.vclock, self.real, self.now_ms, self.turn) = (at, self.real + d, self.now_ms + d, self.steps);
        }
        if let Some(Value::Hole) = args.first() {
            // `requestAnimationFrame`: l'argomento è l'ora del fotogramma
            args[0] = Value::Num(self.host.moves.now);
        }
        let r = if let Value::Str(_) = f { self.indirect_eval(&f) } else { self.call(&f, &self.global.into(), &args) };
        if let Err(e) = r {
            self.report(&e);
        }
        self.checkpoint();
        true
    }
}

/// Byte di un testo che vanno in una riga di console.
const LINE: usize = 100_000;

/// Testo di una riga di console: `%s`, `%d`, `%o`… nel primo argomento prendono quelli dopo.
fn line(it: &mut Interp, a: &[Value]) -> String {
    let (mut out, mut n) = (String::new(), 0);
    if let Some(Value::Str(s)) = a.first() {
        n = 1;
        let mut cs = head(s.as_str(), LINE).chars().peekable();
        while let Some(c) = cs.next() {
            let k = if c == '%' { cs.peek().copied() } else { None };
            match k {
                Some('%') => {
                    cs.next();
                    out.push('%');
                }
                Some(k @ ('s' | 'd' | 'i' | 'f' | 'o' | 'O' | 'j' | 'c')) if n < a.len() => {
                    cs.next();
                    let v = &a[n];
                    n += 1;
                    match k {
                        'c' => {}
                        'd' | 'i' | 'f' => {
                            let x = if v.obj().is_some() { f64::NAN } else { it.to_num(v).unwrap_or(f64::NAN) };
                            out += &num_str(if k == 'i' { math::trunc(x) } else { x });
                        }
                        's' => out += &it.inspect(v, 0),
                        _ => out += &it.inspect(v, 1),
                    }
                }
                _ => out.push(c),
            }
        }
    }
    for (i, v) in a.iter().enumerate().skip(n).take(100) {
        if i > 0 {
            out.push(' ');
        }
        out += &it.inspect(v, 0);
    }
    out
}
fn log(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let s = line(it, a);
    it.say(s);
    Ok(Value::Undef)
}
fn assert(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    if truthy(arg(a, 0)) {
        return Ok(Value::Undef);
    }
    let mut v = alloc::vec![Value::from("Assertion failed")];
    v.extend(a.iter().skip(1).cloned());
    log(it, t, &v)
}
fn quiet(_: &mut Interp, _t: &Value, _: &[Value]) -> Res {
    Ok(Value::Undef)
}
static CONSOLE: &[Def] = &[
    Def("log", 0, log), Def("info", 0, log), Def("warn", 0, log), Def("error", 0, log), Def("debug", 0, log), Def("trace", 0, log), Def("dir", 0, log), Def("table", 0, log), Def("group", 0, log),
    Def("groupCollapsed", 0, log), Def("assert", 0, assert), Def("groupEnd", 0, quiet), Def("clear", 0, quiet), Def("count", 0, quiet), Def("countReset", 0, quiet), Def("time", 0, quiet), Def("timeEnd", 0, quiet),
    Def("timeLog", 0, quiet), Def("dirxml", 0, log),
];

/// `setTimeout`, e `setInterval` con `EVERY`.
fn timer<const EVERY: bool>(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let mut f = arg(a, 0).clone();
    if !it.is_callable(&f) {
        f = it.to_str(&f)?.into();
    }
    let d = it.to_num(arg(a, 1))?;
    let d = if d > 0.0 && d < 2147483648.0 { math::trunc(d) } else { 0.0 };
    // un periodo nullo non deve occupare tutto
    Ok(it.set_timer(d, f, a.iter().skip(2).cloned().collect(), EVERY.then_some(d.max(4.0))).into())
}
fn clear(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let n = it.to_num(arg(a, 0))?;
    if let Some(i) = it.timers.iter().position(|t| t.id as f64 == n) {
        it.timers.swap_remove(i);
    }
    Ok(Value::Undef)
}
/// `requestAnimationFrame`: al prossimo fotogramma, tutte alla stessa ora.
fn frame(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    if !it.is_callable(arg(a, 0)) {
        return it.fail("TypeError", "Failed to execute 'requestAnimationFrame': parameter 1 is not of type 'Function'.");
    }
    let at = (math::floor(it.vclock / 16.0) + 1.0) * 16.0;
    Ok(it.set_timer(at - it.vclock, arg(a, 0).clone(), alloc::vec![Value::Hole], None).into())
}
impl Interp {
    pub fn set_timer(&mut self, after: f64, f: Value, args: Vec<Value>, every: Option<f64>) -> u32 {
        self.next_timer += 1;
        let id = self.next_timer;
        self.timers.push(Timer { at: self.vclock + after, id, seq: id, f, args, every });
        id
    }
}
static TIMERS: &[Def] = &[
    Def("setTimeout", 1, timer::<false>), Def("setInterval", 1, timer::<true>), Def("clearTimeout", 0, clear), Def("clearInterval", 0, clear), Def("requestAnimationFrame", 1, frame),
    Def("cancelAnimationFrame", 1, clear),
];
