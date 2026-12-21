//! `Date`: istanti in millisecondi Unix; il fuso orario locale è UTC (il sistema non ne ha uno).
use super::builtins::floor;
use super::*;

const DAY: f64 = 86_400_000.0;
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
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

/// Istante da campi (mese da 0), con la matematica di ES (campi non finiti → NaN).
fn make(f: [f64; 7]) -> f64 {
    if f.iter().any(|x| !x.is_finite()) {
        return f64::NAN;
    }
    let t = |x: f64| if x < 0.0 { -floor(-x) } else { floor(x) };
    let (y, mo, d, h, mi, s, ms) = (t(f[0]), t(f[1]), t(f[2]), t(f[3]), t(f[4]), t(f[5]), t(f[6]));
    let ym = y + floor(mo / 12.0);
    if ym.abs() > 400_000.0 {
        return f64::NAN;
    }
    let mn = mo - floor(mo / 12.0) * 12.0;
    let days = days_from_civil(ym as i64, mn as i64 + 1, 1) as f64 + d - 1.0;
    days * DAY + h * 3_600_000.0 + mi * 60_000.0 + s * 1000.0 + ms
}

fn clip(t: f64) -> f64 {
    if !t.is_finite() || t.abs() > 8.64e15 {
        f64::NAN
    } else {
        (if t < 0.0 { -floor(-t) } else { floor(t) }) + 0.0
    }
}

/// [anno, mese(0..), giorno, ore, minuti, secondi, ms, giorno della settimana]
fn fields(t: f64) -> [i64; 8] {
    let ms = t as i64;
    let (days, rem) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    let (y, m, d) = civil_from_days(days);
    [y, m - 1, d, rem / 3_600_000, rem / 60_000 % 60, rem / 1000 % 60, rem % 1000, (days + 4).rem_euclid(7)]
}

fn year_str(y: i64) -> String {
    if y < 0 { format!("-{:06}", -y) } else if y > 9999 { format!("+{y:06}") } else { format!("{y:04}") }
}

fn iso(t: f64) -> String {
    let f = fields(t);
    format!("{}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z", year_str(f[0]), f[1] + 1, f[2], f[3], f[4], f[5], f[6])
}

fn ys(y: i64) -> String {
    if y < 0 { format!("-{:06}", -y) } else { format!("{y:04}") }
}
fn date_part(f: &[i64; 8]) -> String {
    format!("{} {} {:02} {}", DAYS[f[7] as usize], MONTHS[f[1] as usize], f[2], ys(f[0]))
}
fn time_part(f: &[i64; 8]) -> String {
    format!("{:02}:{:02}:{:02} GMT+0000 (Coordinated Universal Time)", f[3], f[4], f[5])
}

// ---- lettura del testo ----
fn num(s: &str) -> Option<i64> {
    if !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()) { s.parse().ok() } else { None }
}

fn parse_iso(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    let mut i = 0;
    let sign = match b.first() {
        Some(b'+') => { i = 1; 1 }
        Some(b'-') => { i = 1; -1 }
        _ => 0,
    };
    let nd = if sign != 0 { 6 } else { 4 };
    let y = num(s.get(i..i + nd)?)?;
    if sign == -1 && y == 0 {
        return None;
    }
    let y = if sign == -1 { -y } else { y };
    i += nd;
    let (mut mo, mut d) = (1, 1);
    if b.get(i) == Some(&b'-') {
        mo = num(s.get(i + 1..i + 3)?)?;
        i += 3;
        if b.get(i) == Some(&b'-') {
            d = num(s.get(i + 1..i + 3)?)?;
            i += 3;
        }
    }
    let (mut h, mut mi, mut sec, mut ms, mut off, mut has_time) = (0, 0, 0, 0, 0i64, false);
    if i < b.len() {
        if b[i] != b'T' && b[i] != b't' && b[i] != b' ' {
            return None;
        }
        has_time = true;
        h = num(s.get(i + 1..i + 3)?)?;
        if b.get(i + 3) != Some(&b':') {
            return None;
        }
        mi = num(s.get(i + 4..i + 6)?)?;
        i += 6;
        if b.get(i) == Some(&b':') {
            sec = num(s.get(i + 1..i + 3)?)?;
            i += 3;
            if b.get(i) == Some(&b'.') {
                let st = i + 1;
                i = st;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
                if i == st {
                    return None;
                }
                let frac = &s[st..i.min(st + 3)];
                ms = num(frac)? * 10i64.pow(3 - frac.len() as u32);
            }
        }
        match b.get(i) {
            Some(b'Z') | Some(b'z') => i += 1,
            Some(c @ (b'+' | b'-')) => {
                let oh = num(s.get(i + 1..i + 3)?)?;
                let (om, n) = if b.get(i + 3) == Some(&b':') { (num(s.get(i + 4..i + 6)?)?, 6) } else { (num(s.get(i + 3..i + 5)?)?, 5) };
                off = (oh * 60 + om) * if *c == b'-' { -1 } else { 1 };
                i += n;
            }
            _ => {}
        }
    }
    let _ = has_time;
    if i != b.len() || !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 24 || mi > 59 || sec > 59 || (h == 24 && (mi > 0 || sec > 0 || ms > 0)) {
        return None;
    }
    let t = make([y as f64, (mo - 1) as f64, d as f64, h as f64, mi as f64, sec as f64, ms as f64]) - off as f64 * 60_000.0;
    Some(t)
}

/// Formati testuali: "Feb 29, 2024 10:00:00", "Thu, 01 Jan 1970 00:00:00 GMT", "2/29/2024", …
fn parse_text(s: &str) -> Option<f64> {
    let (mut y, mut mo, mut d) = (None, None, None);
    let (mut h, mut mi, mut sec, mut pm, mut off) = (0i64, 0i64, 0i64, None, 0i64);
    let low = s.to_ascii_lowercase();
    let flat: String = low.chars().map(|c| if c == ',' { ' ' } else { c }).collect();
    for tok in flat.split_whitespace() {
        if tok.contains(':') {
            let mut p = tok.split(':');
            h = num(p.next()?)?;
            mi = num(p.next()?)?;
            if let Some(x) = p.next() {
                sec = num(x.split('.').next()?)?;
            }
        } else if tok.contains('/') {
            let p: Vec<&str> = tok.split('/').collect();
            if p.len() != 3 {
                return None;
            }
            mo = Some(num(p[0])? - 1);
            d = Some(num(p[1])?);
            y = Some(num(p[2])?);
        } else if tok == "am" || tok == "pm" {
            pm = Some(tok == "pm");
        } else if tok == "gmt" || tok == "utc" || tok == "z" {
        } else if let Some(r) = tok.strip_prefix("gmt").or_else(|| tok.strip_prefix("utc")).or(Some(tok)).filter(|r| (r.starts_with('+') || r.starts_with('-')) && r.len() >= 5) {
            let n = num(&r[1..].replace(':', ""))?;
            off = (n / 100 * 60 + n % 100) * if r.starts_with('-') { -1 } else { 1 };
        } else if tok.starts_with('(') || tok.ends_with(')') {
        } else if let Some(n) = num(tok) {
            if d.is_none() && n <= 31 && tok.len() <= 2 { d = Some(n) } else if y.is_none() { y = Some(if tok.len() <= 2 { if n < 50 { 2000 + n } else { 1900 + n } } else { n }) } else { return None }
        } else if tok.len() >= 3 {
            if let Some(i) = MONTHS.iter().position(|m| m.eq_ignore_ascii_case(&tok[..3])) {
                mo = Some(i as i64);
            } else if !DAYS.iter().any(|m| m.eq_ignore_ascii_case(&tok[..3])) {
                return None;
            }
        } else {
            return None;
        }
    }
    if let Some(p) = pm {
        h = h % 12 + if p { 12 } else { 0 };
    }
    let (y, mo) = (y?, mo?);
    Some(make([y as f64, mo as f64, d.unwrap_or(1) as f64, h as f64, mi as f64, sec as f64, 0.0]) - off as f64 * 60_000.0)
}

fn parse(s: &str) -> f64 {
    let s = s.trim();
    clip(parse_iso(s).or_else(|| parse_text(s)).unwrap_or(f64::NAN))
}

// ---- oggetto ----
fn tv(it: &mut Interp, this: &Value) -> Result<f64, Value> {
    if let Value::Obj(o) = this {
        if o.borrow().props.iter().any(|p| &*p.0 == "__t") {
            let t = it.get(this, "__t")?;
            return Ok(it.to_num(&t));
        }
    }
    Err(it.err("TypeError", "this is not a Date object."))
}

fn arg_num(it: &mut Interp, a: &[Value], i: usize) -> Result<f64, Value> {
    match a.get(i) {
        Some(v) => Ok(it.to_num(v)),
        None => Ok(f64::NAN),
    }
}

fn ctor(it: &mut Interp, this: &Value, a: &[Value]) -> Res {
    let is_new = matches!(this, Value::Obj(o) if matches!(o.borrow().kind, Kind::Plain) && o.borrow().props.is_empty() && o.borrow().proto.as_ref().is_some_and(|p| p.borrow().props.iter().any(|x| &*x.0 == "getTime")));
    if !is_new {
        return Ok(Value::Str(to_string(it.now_ms).into()));
    }
    let t = match a.len() {
        0 => it.now_ms,
        1 => {
            let v = &a[0];
            let prim = match v {
                Value::Obj(o) if o.borrow().props.iter().any(|p| &*p.0 == "__t") => Value::Num(tv(it, v)?),
                Value::Obj(_) => Value::Str(it.to_str(v)?.into()),
                v => v.clone(),
            };
            match prim {
                Value::Str(s) => parse(&s),
                v => clip(it.to_num(&v)),
            }
        }
        _ => {
            let mut f = [0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
            for (i, x) in f.iter_mut().enumerate().take(a.len().min(7)) {
                *x = it.to_num(&a[i]);
            }
            if f[0].is_finite() && (0.0..=99.0).contains(&(if f[0] < 0.0 { -floor(-f[0]) } else { floor(f[0]) })) {
                f[0] = 1900.0 + floor(f[0]);
            }
            clip(make(f))
        }
    };
    it.put(this, "__t", Value::Num(t))?;
    Ok(this.clone())
}

fn to_string(t: f64) -> String {
    if t.is_nan() {
        return "Invalid Date".into();
    }
    let f = fields(t);
    format!("{} {}", date_part(&f), time_part(&f))
}

fn s_val(s: String) -> Res {
    Ok(Value::Str(s.into()))
}

fn d_now(it: &mut Interp, _t: &Value, _a: &[Value]) -> Res {
    Ok(Value::Num(floor(it.now_ms)))
}
fn d_parse(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let s = match a.first() {
        Some(v) => it.to_str(v)?,
        None => "undefined".into(),
    };
    Ok(Value::Num(parse(&s)))
}
fn d_utc(it: &mut Interp, _t: &Value, a: &[Value]) -> Res {
    let mut f = [f64::NAN, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
    for (i, x) in f.iter_mut().enumerate().take(a.len().min(7)) {
        *x = it.to_num(&a[i]);
    }
    if f[0].is_finite() && (0.0..=99.0).contains(&(if f[0] < 0.0 { -floor(-f[0]) } else { floor(f[0]) })) {
        f[0] = 1900.0 + floor(f[0]);
    }
    Ok(Value::Num(clip(make(f))))
}
fn d_time(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    Ok(Value::Num(tv(it, this)?))
}
fn d_set_time(it: &mut Interp, this: &Value, a: &[Value]) -> Res {
    tv(it, this)?;
    let t = clip(arg_num(it, a, 0)?);
    it.put(this, "__t", Value::Num(t))?;
    Ok(Value::Num(t))
}
fn d_iso(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let t = tv(it, this)?;
    if t.is_nan() {
        return Err(it.err("RangeError", "Invalid time value"));
    }
    s_val(iso(t))
}
fn d_json(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let t = tv(it, this)?;
    if t.is_nan() { Ok(Value::Null) } else { s_val(iso(t)) }
}
fn d_to_string(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let t = tv(it, this)?;
    s_val(to_string(t))
}
fn d_date_string(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let t = tv(it, this)?;
    s_val(if t.is_nan() { "Invalid Date".into() } else { date_part(&fields(t)) })
}
fn d_time_string(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let t = tv(it, this)?;
    s_val(if t.is_nan() { "Invalid Date".into() } else { time_part(&fields(t)) })
}
fn d_utc_string(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let t = tv(it, this)?;
    if t.is_nan() {
        return s_val("Invalid Date".into());
    }
    let f = fields(t);
    s_val(format!("{}, {:02} {} {} {:02}:{:02}:{:02} GMT", DAYS[f[7] as usize], f[2], MONTHS[f[1] as usize], ys(f[0]), f[3], f[4], f[5]))
}
fn loc_date(f: &[i64; 8]) -> String {
    format!("{}/{}/{}", f[1] + 1, f[2], f[0])
}
fn loc_time(f: &[i64; 8]) -> String {
    format!("{}:{:02}:{:02} {}", if f[3] % 12 == 0 { 12 } else { f[3] % 12 }, f[4], f[5], if f[3] >= 12 { "PM" } else { "AM" })
}
fn d_loc_date(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let t = tv(it, this)?;
    s_val(if t.is_nan() { "Invalid Date".into() } else { loc_date(&fields(t)) })
}
fn d_loc_time(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let t = tv(it, this)?;
    s_val(if t.is_nan() { "Invalid Date".into() } else { loc_time(&fields(t)) })
}
fn d_loc(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let t = tv(it, this)?;
    s_val(if t.is_nan() { "Invalid Date".into() } else { let f = fields(t); format!("{}, {}", loc_date(&f), loc_time(&f)) })
}
fn d_offset(it: &mut Interp, this: &Value, _a: &[Value]) -> Res {
    let t = tv(it, this)?;
    Ok(Value::Num(if t.is_nan() { t } else { 0.0 }))
}

fn get_field(it: &mut Interp, this: &Value, i: usize) -> Res {
    let t = tv(it, this)?;
    Ok(Value::Num(if t.is_nan() { t } else { fields(t)[i] as f64 }))
}
/// Modifica `n` campi a partire dal campo `first` (0 anno … 6 ms).
fn set_field(it: &mut Interp, this: &Value, a: &[Value], first: usize, max: usize) -> Res {
    let t = tv(it, this)?;
    let mut vals = Vec::new();
    for i in 0..max.min(a.len().max(1)) {
        vals.push(arg_num(it, a, i)?);
    }
    let base = if t.is_nan() {
        if first != 0 {
            return Ok(Value::Num(f64::NAN));
        }
        0.0
    } else {
        t
    };
    let fl = fields(base);
    let mut f: [f64; 7] = [fl[0] as f64, fl[1] as f64, fl[2] as f64, fl[3] as f64, fl[4] as f64, fl[5] as f64, fl[6] as f64];
    for (i, v) in vals.into_iter().enumerate() {
        f[first + i] = v;
    }
    let nt = clip(make(f));
    it.put(this, "__t", Value::Num(nt))?;
    Ok(Value::Num(nt))
}

macro_rules! getters {
    ($($n:ident => $i:expr),*) => {$(fn $n(it: &mut Interp, this: &Value, _a: &[Value]) -> Res { get_field(it, this, $i) })*};
}
getters!(g_year => 0, g_month => 1, g_date => 2, g_hours => 3, g_minutes => 4, g_seconds => 5, g_millis => 6, g_day => 7);
macro_rules! setters {
    ($($n:ident => ($f:expr, $m:expr)),*) => {$(fn $n(it: &mut Interp, this: &Value, a: &[Value]) -> Res { set_field(it, this, a, $f, $m) })*};
}
setters!(s_year => (0, 3), s_month => (1, 2), s_date => (2, 1), s_hours => (3, 4), s_minutes => (4, 3), s_seconds => (5, 2), s_millis => (6, 1));

pub fn install(it: &mut Interp) {
    let dp = it.new_obj();
    let c = it.make_fn(ctor);
    let _ = it.put(&c, "prototype", dp.clone());
    let _ = it.put(&dp, "constructor", c.clone());
    it.global.declare("Date", c.clone(), true);
    for (k, f) in [("now", d_now as Native), ("parse", d_parse), ("UTC", d_utc)] {
        let fv = it.make_fn(f);
        let _ = it.put(&c, k, fv);
    }
    for (k, f) in [
        ("getTime", d_time as Native), ("valueOf", d_time), ("setTime", d_set_time), ("toISOString", d_iso), ("toJSON", d_json), ("toString", d_to_string), ("toDateString", d_date_string),
        ("toTimeString", d_time_string), ("toUTCString", d_utc_string), ("toGMTString", d_utc_string), ("toLocaleDateString", d_loc_date), ("toLocaleTimeString", d_loc_time), ("toLocaleString", d_loc),
        ("getTimezoneOffset", d_offset),
        ("getFullYear", g_year), ("getMonth", g_month), ("getDate", g_date), ("getHours", g_hours), ("getMinutes", g_minutes), ("getSeconds", g_seconds), ("getMilliseconds", g_millis), ("getDay", g_day),
        ("getUTCFullYear", g_year), ("getUTCMonth", g_month), ("getUTCDate", g_date), ("getUTCHours", g_hours), ("getUTCMinutes", g_minutes), ("getUTCSeconds", g_seconds), ("getUTCMilliseconds", g_millis), ("getUTCDay", g_day),
        ("setFullYear", s_year), ("setMonth", s_month), ("setDate", s_date), ("setHours", s_hours), ("setMinutes", s_minutes), ("setSeconds", s_seconds), ("setMilliseconds", s_millis),
        ("setUTCFullYear", s_year), ("setUTCMonth", s_month), ("setUTCDate", s_date), ("setUTCHours", s_hours), ("setUTCMinutes", s_minutes), ("setUTCSeconds", s_seconds), ("setUTCMilliseconds", s_millis),
    ] {
        let fv = it.make_fn(f);
        let _ = it.put(&dp, k, fv);
    }
}
