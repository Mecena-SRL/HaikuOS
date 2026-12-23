//! Gli indirizzi visti dagli script: `URL`, `location` e i collegamenti hanno gli stessi pezzi, da `href` ad `hash`.
use super::*;
use crate::url::Url;

/// Leggere un indirizzo di `n` byte ne occupa fino a sedici volte tanti, poi quel che resta è molto meno.
fn pay(it: &mut Interp, n: usize) -> Result<(), Value> {
    it.host.doc.toil(n / 4);
    it.room(n * 16, "Invalid URL")
}
/// L'indirizzo di un oggetto; `None` per un collegamento senza un `href` leggibile.
fn of(it: &mut Interp, t: &Value) -> Result<Option<Url>, Value> {
    let n = match it.ex(t) {
        Some(Ex::Url(u)) => u.size(),
        Some(Ex::Location) => it.host.url.len(),
        _ => 0,
    };
    pay(it, n)?;
    if let Some(n) = it.node_of(t) {
        return Ok(it.host.attr(n, "href").and_then(|h| it.host.resolve(h)));
    }
    match it.ex(t) {
        Some(Ex::Url(u)) => Ok(Some((**u).clone())),
        Some(Ex::Location) => Ok(Url::parse(&it.host.url).ok()),
        _ => it.fail("TypeError", "Illegal invocation"),
    }
}
fn get(it: &mut Interp, t: &Value, k: &str) -> Res {
    if let Some(u) = of(it, t)? {
        return Ok(u.part(k).into());
    }
    let raw = it.node_of(t).and_then(|n| it.host.attr(n, "href")).unwrap_or("");
    Ok(match k {
        "href" => raw,
        "protocol" => ":",
        _ => "",
    }.into())
}
fn set(it: &mut Interp, t: &Value, k: &str, v: &Value) -> Res {
    let v = it.to_str(v)?;
    pay(it, v.units() * 2)?;
    let old = of(it, t)?;
    let changed = old.map(|mut u| {
        u.set_part(k, v.as_str());
        u
    });
    if let Some(n) = it.node_of(t) {
        let new = if k == "href" { Some(v.as_str().to_string()) } else { changed.map(|u| u.as_string()) };
        if let Some(h) = new {
            it.set_attr(n, "href", Some(&h));
        }
        return it.done();
    }
    if let Some(Ex::Location) = it.ex(t) {
        let to = if k == "href" { v.as_str().to_string() } else { changed.map_or(String::new(), |u| u.as_string()) };
        it.navigate(&to, false)?;
        return Ok(Value::Undef);
    }
    let u = if k == "href" { read(it, v.as_str(), None)? } else { changed.unwrap_or(read(it, "about:blank", None)?) };
    let query: Value = u.query().unwrap_or("").into();
    if let Value::Obj(o) = t {
        it.heap[*o].kind = Kind::Host(Ex::Url(u.into()).into());
        if let Some(p) = it.slot(*o, "params") {
            it.js(window::JS_NET, "refill", &p, &[query])?;
        }
    }
    Ok(Value::Undef)
}
fn read(it: &mut Interp, s: &str, base: Option<&Url>) -> Result<Url, Value> {
    pay(it, s.len())?;
    match Url::parse_with_base(s, base) {
        Ok(u) => Ok(u),
        Err(_) => it.fail("TypeError", "Invalid URL"),
    }
}
/// Indirizzo e base dagli argomenti; `None` se non si leggono.
fn args(it: &mut Interp, a: &[Value]) -> Result<Option<Url>, Value> {
    let s = it.arg_str(a, 0)?;
    let base = match arg(a, 1) {
        Value::Undef => None,
        b => {
            let b = it.to_str(b)?;
            pay(it, b.as_str().len())?;
            match Url::parse(b.as_str()) {
                Ok(b) => Some(b),
                Err(_) => return Ok(None),
            }
        }
    };
    pay(it, s.as_str().len())?;
    Ok(Url::parse_with_base(s.as_str(), base.as_ref()).ok())
}
pub fn ctor(it: &mut Interp, _: &Value, a: &[Value]) -> Res {
    let Some(nt) = it.nt else { return it.fail("TypeError", "Failed to construct 'URL': Please use the 'new' operator, this DOM object constructor cannot be called as a function.") };
    let Some(u) = args(it, a)? else { return it.fail("TypeError", "Failed to construct 'URL': Invalid URL") };
    let o = it.new_ex("URL", Ex::Url(u.into()));
    let p = it.face("URL");
    it.heap[o].proto = Some(it.proto_or(nt, p)?);
    Ok(o.into())
}

macro_rules! parts {
    ($name:ident: $($more:expr),*) => { parts!(@ $name ["protocol" "username" "password" "host" "hostname" "port" "pathname" "search" "hash" "href"] $($more),*); };
    (@ $name:ident [$($k:literal)*] $($more:expr),*) => {
        pub static $name: &[Def] = &[
            $(Def(concat!("get ", $k), 0, |it, t, _| get(it, t, $k)), Def(concat!("set ", $k), 1, |it, t, a| set(it, t, $k, arg(a, 0))),)*
            Def("get origin", 0, |it, t, _| get(it, t, "origin")), Def("toString", 0, |it, t, _| get(it, t, "href")), $($more),*
        ];
    };
}
parts!(LINK: def!(get el "text" |it, n| it.host.text(n)), def!(set el "text" |it, n, v| { let s = it.to_str(v)?; it.set_text(n, s.as_str()) }));
parts!(URL: Def("toJSON", 0, |it, t, _| get(it, t, "href")), Def("get searchParams", 0, |it, t, _| {
    of(it, t)?;
    let Value::Obj(o) = t else { return Ok(Value::Undef) };
    if let Some(p) = it.slot(*o, "params") {
        return Ok(p);
    }
    let p = it.js(window::JS_NET, "params", t, &[])?;
    it.set_slot(*o, "params", p.clone());
    Ok(p)
}));
parts!(LOCATION: Def("assign", 1, |it, _, a| { let s = it.arg_str(a, 0)?; it.navigate(s.as_str(), false)?; Ok(Value::Undef) }),
    Def("replace", 1, |it, _, a| { let s = it.arg_str(a, 0)?; it.navigate(s.as_str(), true)?; Ok(Value::Undef) }),
    Def("reload", 0, |it, _, _| { it.host.go = Some(window::Go::Reload); Ok(Value::Undef) }), Def("get ancestorOrigins", 0, |it, _, _| Ok(it.new_array(Vec::new()))));

pub static STATIC: &[Def] = &[
    Def("canParse", 1, |it, _, a| Ok(args(it, a)?.is_some().into())),
    Def("parse", 1, |it, _, a| Ok(match args(it, a)? {
        Some(u) => it.new_ex("URL", Ex::Url(u.into())).into(),
        None => Value::Null,
    })),
    Def("createObjectURL", 1, |it, t, a| it.js(window::JS_NET, "blobUrl", t, a)),
    Def("revokeObjectURL", 1, |it, _, a| {
        let s = it.arg_str(a, 0)?;
        it.host.blobs.remove(s.as_str());
        Ok(Value::Undef)
    }),
];
