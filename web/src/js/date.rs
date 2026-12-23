//! `Date`: istanti in millisecondi Unix. L'ora locale è quella universale più `Interp::tz` minuti.
use super::math::{floor, trunc};
use super::value::*;
use super::*;
use alloc::vec::Vec;

const DAY: f64 = 86_400_000.0;
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m, d)
}

/// Istante da anno, mese (da 0), giorno, ore, minuti, secondi, millesimi; un campo non finito dà `NaN`.
fn make(f: [f64; 7]) -> f64 {
    if f.iter().any(|x| !x.is_finite()) {
        return f64::NAN;
    }
    let [y, mo, d, h, mi, s, ms] = f.map(trunc);
    let ym = y + floor(mo / 12.0);
    if ym.abs() > 400_000.0 {
        return f64::NAN;
    }
    let mn = mo - floor(mo / 12.0) * 12.0;
    let days = days_from_civil(ym as i64, mn as i64 + 1, 1) as f64 + d - 1.0;
    days * DAY + (h * 3_600_000.0 + mi * 60_000.0 + s * 1000.0 + ms)
}
fn clip(t: f64) -> f64 {
    if !t.is_finite() || t.abs() > 8.64e15 { f64::NAN } else { trunc(t) + 0.0 }
}
/// Anno, mese (da 0), giorno, ore, minuti, secondi, millesimi, giorno della settimana.
fn fields(t: f64) -> [i64; 8] {
    let ms = t as i64;
    let (days, rem) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    let (y, m, d) = civil_from_days(days);
    [y, m - 1, d, rem / 3_600_000, rem / 60_000 % 60, rem / 1000 % 60, rem % 1000, (days + 4).rem_euclid(7)]
}

pub fn iso(t: f64) -> String {
    let f = fields(t);
    let y = if f[0] < 0 { format!("-{:06}", -f[0]) } else if f[0] > 9999 { format!("+{:06}", f[0]) } else { format!("{:04}", f[0]) };
    format!("{y}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z", f[1] + 1, f[2], f[3], f[4], f[5], f[6])
}
fn year(y: i64) -> String {
    format!("{}{:04}", if y < 0 { "-" } else { "" }, y.abs())
}
fn date_part(f: &[i64; 8]) -> String {
    format!("{} {} {:02} {}", DAYS[f[7] as usize], MONTHS[f[1] as usize], f[2], year(f[0]))
}
fn time_part(f: &[i64; 8], tz: i32) -> String {
    let (s, z) = (if tz < 0 { '-' } else { '+' }, tz.abs());
    let name = if tz == 0 { "Coordinated Universal Time".into() } else { format!("UTC{s}{:02}:{:02}", z / 60, z % 60) };
    format!("{:02}:{:02}:{:02} GMT{s}{:02}{:02} ({name})", f[3], f[4], f[5], z / 60, z % 60)
}

// ── Lettura del testo ─────────────────────────────────────────────────────────────────────────

fn num(s: &str) -> Option<i64> {
    if !s.is_empty() && s.len() < 16 && s.bytes().all(|c| c.is_ascii_digit()) { s.parse().ok() } else { None }
}
/// `2024-02-29T10:00:00.000Z` e le forme più corte; torna anche se l'ora è locale.
pub fn parse_iso(s: &str) -> Option<(f64, bool)> {
    let b = s.as_bytes();
    let sign = matches!(b.first(), Some(b'+' | b'-'));
    let mut i = sign as usize;
    let nd = if sign { 6 } else { 4 };
    let mut y = num(s.get(i..i + nd)?)?;
    if b[0] == b'-' {
        if y == 0 {
            return None;
        }
        y = -y;
    }
    i += nd;
    // con lo spazio al posto della `T` bastano parti di una cifra, come `1997-3-8 1:05`
    let loose = !s.contains(['T', 't']);
    let mut odd = false;
    let mut two = |i: &mut usize, c: u8| -> Option<Option<i64>> {
        if b.get(*i) != Some(&c) {
            return Some(None);
        }
        let n = b[*i + 1..].iter().take(2).take_while(|c| c.is_ascii_digit()).count();
        odd |= n < 2;
        let v = num(s.get(*i + 1..*i + 1 + n)?).filter(|_| n == 2 || loose)?;
        *i += n + 1;
        Some(Some(v))
    };
    let mo = two(&mut i, b'-')?;
    let d = if mo.is_some() { two(&mut i, b'-')? } else { None };
    let (mut h, mut mi, mut sec, mut ms, mut off, mut local) = (0, 0, 0, 0, 0i64, false);
    if i < b.len() {
        if !matches!(b[i], b'T' | b't' | b' ') {
            return None;
        }
        let sep = b[i];
        h = two(&mut i, sep)??;
        mi = two(&mut i, b':')??;
        sec = two(&mut i, b':')?.unwrap_or(0);
        if matches!(b.get(i), Some(b'.' | b',')) {
            let from = i + 1;
            i = from + b[from..].iter().take_while(|c| c.is_ascii_digit()).count();
            let frac = s.get(from..i.min(from + 3)).filter(|f| !f.is_empty())?;
            ms = num(frac)? * 10i64.pow(3 - frac.len() as u32);
        }
        match b.get(i) {
            Some(b'Z' | b'z') => i += 1,
            Some(c @ (b'+' | b'-')) => {
                let oh = num(s.get(i + 1..i + 3)?)?;
                let colon = (b.get(i + 3) == Some(&b':')) as usize;
                let short = loose && i + 3 == b.len();
                off = (oh * 60 + if short { 0 } else { num(s.get(i + 3 + colon..i + 5 + colon)?)? }) * if *c == b'-' { -1 } else { 1 };
                i += if short { 3 } else { 5 + colon };
            }
            _ => local = true,
        }
    } else {
        local = odd;
    }
    let (mo, d) = (mo.unwrap_or(1), d.unwrap_or(1));
    if i != b.len() || !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 24 || mi > 59 || sec > 59 || (h == 24 && (mi > 0 || sec > 0 || ms > 0)) {
        return None;
    }
    let t = make([y, mo - 1, d, h, mi, sec, ms].map(|x| x as f64)) - off as f64 * 60_000.0;
    Some((t, local))
}
/// Forme libere: `Feb 29, 2024 10:00:00`, `Thu, 01 Jan 1970 00:00:00 GMT+0100`, `2/29/2024 5:00 PM`…
fn parse_text(s: &str) -> Option<(f64, bool)> {
    let (mut y, mut mo, mut d) = (None, None, None);
    let (mut h, mut mi, mut sec, mut ms, mut pm, mut off) = (0i64, 0i64, 0i64, 0i64, None, None);
    let mut depth = 0;
    let flat: String = s
        .chars()
        .filter_map(|c| {
            depth += (c == '(') as i32 - (c == ')') as i32;
            if depth > 0 || c == ')' { None } else { Some(if c == ',' { ' ' } else { c.to_ascii_lowercase() }) }
        })
        .collect();
    let zone = |r: &str| -> Option<i64> {
        let n = num(&r[1..].replace(':', ""))?;
        let n = if r.len() <= 3 { n * 100 } else { n };
        Some((n / 100 * 60 + n % 100) * if r.starts_with('-') { -1 } else { 1 })
    };
    let year2 = |n: i64, l: usize| if l > 2 { n } else if n < 50 { 2000 + n } else { 1900 + n };
    for tok in flat.split_whitespace() {
        if tok.contains(':') {
            let cut = tok.find(['+', '-', 'a', 'p', 'z']).unwrap_or(tok.len());
            let mut p = tok[..cut].split(':');
            h = num(p.next()?)?;
            mi = num(p.next()?)?;
            if let Some(x) = p.next() {
                let mut q = x.split('.');
                sec = num(q.next()?)?;
                ms = q.next().and_then(|f| num(&format!("{f:0<3}")[..3])).unwrap_or(0);
            }
            match &tok[cut..] {
                "" => {}
                "am" => pm = Some(false),
                "pm" => pm = Some(true),
                "z" => off = Some(0),
                z => off = Some(zone(z)?),
            }
        } else if tok.contains('/') {
            let p: Vec<&str> = tok.split('/').collect();
            let [a, b, c] = p[..] else { return None };
            // anno davanti (2024/2/29, 99/2/29) o in fondo (2/29/2024)
            let (yy, m, g) = if num(a)? > 31 { (a, b, c) } else { (c, a, b) };
            (mo, d, y) = (Some(num(m)? - 1), Some(num(g)?), Some(year2(num(yy)?, yy.len())));
        } else if tok == "am" || tok == "pm" {
            pm = Some(tok == "pm");
        } else if matches!(tok, "gmt" | "utc" | "ut" | "z") {
            off = Some(off.unwrap_or(0));
        } else if let Some(r) = tok.strip_prefix("gmt").or_else(|| tok.strip_prefix("utc")).or(Some(tok)).filter(|r| r.starts_with(['+', '-']) && r.len() >= 3 && (y.is_some() || r.len() > 3)) {
            off = Some(zone(r)?);
        } else if let Some(n) = num(tok) {
            if d.is_none() && n <= 31 && tok.len() <= 2 {
                d = Some(n);
            } else if y.is_none() {
                y = Some(year2(n, tok.len()));
            } else {
                return None;
            }
        } else if let Some(m) = tok.get(..3).and_then(|t| MONTHS.iter().position(|m| m.eq_ignore_ascii_case(t))) {
            mo = Some(m as i64);
            // 01-Jan-2024
            if let Some(yy) = tok.split('-').nth(1).and_then(num) {
                y = Some(yy);
            }
        } else if tok.contains('-') {
            let p: Vec<&str> = tok.split('-').collect();
            let [a, b, c] = p[..] else { return None };
            if let Some(m) = b.get(..3).and_then(|t| MONTHS.iter().position(|m| m.eq_ignore_ascii_case(t))) {
                (d, mo, y) = (Some(num(a)?), Some(m as i64), Some(year2(num(c)?, c.len())));
            } else if a.len() == 4 {
                (y, mo, d) = (Some(num(a)?), Some(num(b)? - 1), Some(num(c)?));
            } else {
                (mo, d, y) = (Some(num(a)? - 1), Some(num(b)?), Some(year2(num(c)?, c.len())));
            }
        } else if !tok.get(..3).is_some_and(|t| DAYS.iter().any(|m| m.eq_ignore_ascii_case(t))) {
            return None;
        }
    }
    if let Some(p) = pm {
        if h > 12 {
            return None;
        }
        h = h % 12 + if p { 12 } else { 0 };
    }
    let (y, mo, d) = (y?, mo?, d.unwrap_or(1));
    if !(0..12).contains(&mo) || !(1..=31).contains(&d) || h > 24 || mi > 59 || sec > 59 {
        return None;
    }
    Some((make([y, mo, d, h, mi, sec, ms].map(|x| x as f64)) - off.unwrap_or(0) as f64 * 60_000.0, off.is_none()))
}

impl Interp {
    fn local(&self, t: f64) -> f64 {
        t + self.tz as f64 * 60_000.0
    }
    fn utc(&self, t: f64) -> f64 {
        t - self.tz as f64 * 60_000.0
    }
    pub fn parse_date(&self, s: &str) -> f64 {
        let s = s.trim();
        clip(match parse_iso(s).or_else(|| parse_text(s)) {
            Some((t, true)) => self.utc(t),
            Some((t, false)) => t,
            None => f64::NAN,
        })
    }
    pub fn date_text(&self, t: f64) -> String {
        if t.is_nan() {
            return "Invalid Date".into();
        }
        let f = fields(self.local(t));
        format!("{} {}", date_part(&f), time_part(&f, self.tz))
    }
}

fn this(it: &mut Interp, t: &Value) -> Result<(O, f64), Value> {
    if let Value::Obj(o) = t {
        if let Kind::Date(n) = it.heap[*o].kind {
            return Ok((*o, n));
        }
    }
    it.fail("TypeError", "this is not a Date object.")
}
/// I campi dati in ordine; un anno fra 0 e 99 vale 19xx.
fn from_args(it: &mut Interp, a: &[Value]) -> Result<f64, Value> {
    let mut f = [f64::NAN, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
    for (x, v) in f.iter_mut().zip(a) {
        *x = it.to_num(v)?;
    }
    if (0.0..=99.0).contains(&trunc(f[0])) {
        f[0] = 1900.0 + trunc(f[0]);
    }
    Ok(make(f))
}
fn date(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let Some(nt) = it.nt else {
        let t = trunc(it.clock());
        return Ok(it.date_text(t).into());
    };
    let t = match a {
        [] => trunc(it.clock()),
        [v] => match v.obj().map(|o| &it.heap[o].kind) {
            Some(Kind::Date(t)) => *t,
            _ => match it.to_prim(v, Hint::Any)? {
                Value::Str(s) => it.parse_date(s.as_str()),
                v => clip(it.to_num(&v)?),
            },
        },
        _ => {
            let t = from_args(it, a)?;
            clip(it.utc(t))
        }
    };
    let p = it.proto_from(nt, |p| p.date)?;
    Ok(it.alloc(Obj::new(Some(p), Kind::Date(t), 0)).into())
}
fn now(it: &mut Interp, _t: &Value, _: &[Value]) -> Res {
    Ok(Value::num(trunc(it.clock())))
}
fn parse(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let s = it.to_str(arg(a, 0))?;
    Ok(Value::num(it.parse_date(s.as_str())))
}
fn utc(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    from_args(it, a).map(|t| Value::num(clip(t)))
}
fn get_time(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    this(it, t).map(|x| Value::num(x.1))
}
fn set_time(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let (o, _) = this(it, t)?;
    let n = clip(it.to_num(arg(a, 0))?);
    it.heap[o].kind = Kind::Date(n);
    Ok(Value::num(n))
}
fn to_iso(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let (_, n) = this(it, t)?;
    if n.is_nan() { it.fail("RangeError", "Invalid time value") } else { Ok(iso(n).into()) }
}
fn to_json(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let o = Value::Obj(it.to_object(t)?);
    let p = it.to_prim(&o, Hint::Num)?;
    if p.as_num().is_some_and(|n| !n.is_finite()) {
        return Ok(Value::Null);
    }
    it.invoke(&o, "toISOString", &[])
}
/// Un testo dai campi (locali), o `Invalid Date`.
fn text(it: &mut Interp, t: &Value, local: bool, f: impl Fn(&[i64; 8], i32) -> String) -> Res {
    let (_, n) = this(it, t)?;
    if n.is_nan() {
        return Ok("Invalid Date".into());
    }
    Ok(f(&fields(if local { it.local(n) } else { n }), it.tz).into())
}
fn to_string(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    text(it, t, true, |f, z| format!("{} {}", date_part(f), time_part(f, z)))
}
fn date_string(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    text(it, t, true, |f, _| date_part(f))
}
fn time_string(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    text(it, t, true, time_part)
}
fn utc_string(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    text(it, t, false, |f, _| format!("{}, {:02} {} {} {:02}:{:02}:{:02} GMT", DAYS[f[7] as usize], f[2], MONTHS[f[1] as usize], year(f[0]), f[3], f[4], f[5]))
}
fn offset(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let (_, n) = this(it, t)?;
    Ok(if n.is_nan() { Value::Num(n) } else { Value::Int(-it.tz) })
}
fn to_prim(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    if t.obj().is_none() {
        return it.fail("TypeError", "Date.prototype[Symbol.toPrimitive] called on non-object");
    }
    let order = match arg(a, 0) {
        Value::Str(s) if matches!(s.as_str(), "string" | "default") => ["toString", "valueOf"],
        Value::Str(s) if s.as_str() == "number" => ["valueOf", "toString"],
        v => {
            let s = it.show(v);
            return it.fail("TypeError", &format!("Invalid hint: {s}"));
        }
    };
    for k in order {
        let f = it.get(t, k)?;
        if it.is_callable(&f) {
            let r = it.call(&f, t, &[])?;
            if r.obj().is_none() {
                return Ok(r);
            }
        }
    }
    it.fail("TypeError", "Cannot convert object to primitive value")
}
fn get<const F: usize, const L: bool>(it: &mut Interp, t: &Value, _: &[Value]) -> Res {
    let (_, n) = this(it, t)?;
    Ok(if n.is_nan() { Value::Num(n) } else { Value::num(fields(if L { it.local(n) } else { n })[F] as f64) })
}
/// Cambia fino a `MAX` campi, da `F` in poi (0 anno … 6 millesimi).
fn set<const F: usize, const MAX: usize, const L: bool>(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let (o, n) = this(it, t)?;
    let mut v = Vec::new();
    for x in a.iter().take(MAX) {
        v.push(it.to_num(x)?);
    }
    if v.is_empty() {
        v.push(f64::NAN);
    }
    if n.is_nan() && F != 0 {
        return Ok(Value::Num(n));
    }
    let base = if n.is_nan() { 0.0 } else if L { it.local(n) } else { n };
    let mut f = [0.0; 7];
    f.iter_mut().zip(fields(base)).for_each(|(x, y)| *x = y as f64);
    f[F..F + v.len()].copy_from_slice(&v);
    let n = make(f);
    let n = clip(if L { it.utc(n) } else { n });
    it.heap[o].kind = Kind::Date(n);
    Ok(Value::num(n))
}
fn get_year(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    let y = get::<0, true>(it, t, a)?;
    Ok(Value::num(y.as_num().unwrap_or(f64::NAN) - 1900.0))
}
fn set_year(it: &mut Interp, t: &Value, a: &[Value]) -> Res {
    // la data si legge prima di convertire l'anno, che può cambiarla
    let (o, n) = this(it, t)?;
    let y = it.to_num(arg(a, 0))?;
    let mut f = fields(if n.is_nan() { 0.0 } else { it.local(n) }).map(|x| x as f64);
    f[0] = if (0.0..=99.0).contains(&trunc(y)) { 1900.0 + trunc(y) } else { y };
    let n = clip(it.utc(make([f[0], f[1], f[2], f[3], f[4], f[5], f[6]])));
    it.heap[o].kind = Kind::Date(n);
    Ok(Value::num(n))
}

pub static CTOR: Def = Def("Date", 7, date);
pub static STATIC: &[Def] = &[Def("now", 0, now), Def("parse", 1, parse), Def("UTC", 7, utc)];
pub static PRIM: Def = Def("@@toPrimitive", 1, to_prim);
pub static PROTO: &[Def] = &[
    Def("toString", 0, to_string), Def("toDateString", 0, date_string), Def("toTimeString", 0, time_string), Def("toISOString", 0, to_iso), Def("toUTCString", 0, utc_string), Def("getDate", 0, get::<2, true>),
    Def("setDate", 1, set::<2, 1, true>), Def("getDay", 0, get::<7, true>), Def("getFullYear", 0, get::<0, true>), Def("setFullYear", 3, set::<0, 3, true>), Def("getHours", 0, get::<3, true>),
    Def("setHours", 4, set::<3, 4, true>), Def("getMilliseconds", 0, get::<6, true>), Def("setMilliseconds", 1, set::<6, 1, true>), Def("getMinutes", 0, get::<4, true>), Def("setMinutes", 3, set::<4, 3, true>),
    Def("getMonth", 0, get::<1, true>), Def("setMonth", 2, set::<1, 2, true>), Def("getSeconds", 0, get::<5, true>), Def("setSeconds", 2, set::<5, 2, true>), Def("getTime", 0, get_time), Def("setTime", 1, set_time),
    Def("getTimezoneOffset", 0, offset), Def("getYear", 0, get_year), Def("setYear", 1, set_year), Def("getUTCDate", 0, get::<2, false>), Def("setUTCDate", 1, set::<2, 1, false>),
    Def("getUTCDay", 0, get::<7, false>), Def("getUTCFullYear", 0, get::<0, false>), Def("setUTCFullYear", 3, set::<0, 3, false>), Def("getUTCHours", 0, get::<3, false>),
    Def("setUTCHours", 4, set::<3, 4, false>), Def("getUTCMilliseconds", 0, get::<6, false>), Def("setUTCMilliseconds", 1, set::<6, 1, false>), Def("getUTCMinutes", 0, get::<4, false>),
    Def("setUTCMinutes", 3, set::<4, 3, false>), Def("getUTCMonth", 0, get::<1, false>), Def("setUTCMonth", 2, set::<1, 2, false>), Def("getUTCSeconds", 0, get::<5, false>),
    Def("setUTCSeconds", 2, set::<5, 2, false>), Def("valueOf", 0, get_time), Def("toJSON", 1, to_json),
];
