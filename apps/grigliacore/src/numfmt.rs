//! Formati dei numeri e lettura di quel che si scrive («1.234,5», «12%», «€ 5», «3/12/2026», «14:30»).
//! Le date sono numeri come in Calc ed Excel: giorni dal 30/12/1899.

use alloc::{format, string::String};
use libm::{floor, fabs};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, PartialOrd, Ord)]
pub enum Kind {
    #[default]
    General,
    Number,
    Currency,
    Percent,
    Date,
    Time,
    Scientific,
    Text,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, PartialOrd, Ord)]
pub struct Fmt {
    pub kind: Kind,
    pub decimals: u8,
    pub thousands: bool,
}

impl Fmt {
    pub const fn new(kind: Kind, decimals: u8, thousands: bool) -> Self {
        Fmt { kind, decimals, thousands }
    }
}

fn pow10(n: i32) -> f64 {
    libm::pow(10.0, n as f64)
}

/// `v` con `d` decimali, punto e niente migliaia. Arrotonda la metà lontano dallo zero.
pub fn fixed(v: f64, d: u8) -> String {
    let d = d.min(12);
    let m = floor(fabs(v) * pow10(d as i32) * (1.0 + 4.0 * f64::EPSILON) + 0.5);
    if m >= 9e18 { return format!("{v}"); }
    let (m, p) = (m as u64, pow10(d as i32) as u64);
    let sign = if v < 0.0 && m > 0 { "-" } else { "" };
    if d == 0 { format!("{sign}{m}") } else { format!("{sign}{}.{:0w$}", m / p, m % p, w = d as usize) }
}

/// Il numero «Standard»: fino a 10 cifre dopo la virgola senza zeri in fondo, esponente se enorme o minuscolo.
pub fn general(v: f64) -> String {
    let a = fabs(v);
    if a != 0.0 && !(1e-9..1e15).contains(&a) { return scientific(v, 5, true); }
    let whole = if a < 1.0 { 1 } else { floor(libm::log10(a)) as i32 + 1 };
    let s = fixed(v, (15 - whole).clamp(0, 10) as u8);
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').into() } else { s }
}

fn scientific(v: f64, d: u8, trim: bool) -> String {
    let mut e = if v == 0.0 { 0 } else { floor(libm::log10(fabs(v))) as i32 };
    let mut m = fixed(v / pow10(e), d);
    if m.trim_start_matches('-').starts_with("10") {
        e += 1;
        m = fixed(v / pow10(e), d);
    }
    if trim && m.contains('.') { m = m.trim_end_matches('0').trim_end_matches('.').into(); }
    format!("{m}E{}{:02}", if e < 0 { '-' } else { '+' }, e.abs())
}

/// Migliaia e virgola secondo la lingua.
fn localize(s: &str, thousands: bool, it: bool) -> String {
    let (int, frac) = s.split_once('.').map_or((s, None), |(a, b)| (a, Some(b)));
    let (sign, int) = int.strip_prefix('-').map_or(("", int), |i| ("-", i));
    let mut o = String::from(sign);
    for (i, c) in int.chars().enumerate() {
        if thousands && i > 0 && (int.len() - i) % 3 == 0 && !s.contains('E') { o.push(if it { '.' } else { ',' }); }
        o.push(c);
    }
    if let Some(f) = frac {
        o.push(if it { ',' } else { '.' });
        o.push_str(f);
    }
    o
}

/// Giorni dal 1970 di una data del calendario (Howard Hinnant).
pub fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}

pub fn civil(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m, doy - (153 * mp + 2) / 5 + 1)
}

/// Il 30/12/1899 in giorni dal 1970, cambiato di segno.
pub const EPOCH: i64 = 25569;

pub fn serial(y: i64, m: i64, d: i64) -> f64 {
    let (y, m) = (y + (m - 1).div_euclid(12), (m - 1).rem_euclid(12) + 1);
    (days(y, m, 1) + d - 1 + EPOCH) as f64
}

pub fn date_of(v: f64) -> (i64, i64, i64) {
    civil(floor(v) as i64 - EPOCH)
}

pub fn format(v: f64, f: Fmt, it: bool) -> String {
    match f.kind {
        Kind::General | Kind::Text => localize(&general(v), false, it),
        Kind::Number => localize(&fixed(v, f.decimals), f.thousands, it),
        Kind::Currency => {
            let s = localize(&fixed(v, f.decimals), true, it);
            if it { format!("{s} €") } else { s.strip_prefix('-').map_or_else(|| format!("€{s}"), |s| format!("-€{s}")) }
        }
        Kind::Percent => format!("{}%", localize(&fixed(v * 100.0, f.decimals), f.thousands, it)),
        Kind::Scientific => localize(&scientific(v, f.decimals, false), false, it),
        Kind::Date if fabs(v) < 3e6 => {
            let (y, m, d) = date_of(v);
            if it { format!("{d:02}/{m:02}/{y}") } else { format!("{y}-{m:02}-{d:02}") }
        }
        Kind::Time => {
            let s = floor((v - floor(v)) * 86400.0 + 0.5) as u64 % 86400;
            if f.decimals > 0 { format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{:02}:{:02}", s / 3600, s / 60 % 60) }
        }
        Kind::Date => localize(&general(v), false, it),
    }
}

/// Un numero scritto nella lingua: virgola decimale e punti delle migliaia in italiano.
pub fn number(s: &str, it: bool) -> Option<(f64, u8, bool)> {
    let (dec, group) = if it { (',', '.') } else { ('.', ',') };
    let (int, frac) = s.split_once(dec).map_or((s, ""), |x| x);
    let body = int.strip_prefix(['-', '+']).unwrap_or(int);
    let grouped = body.contains(group);
    if grouped && !body.split(group).enumerate().all(|(i, p)| if i == 0 { (1..=3).contains(&p.len()) } else { p.len() == 3 }) {
        // In italiano «1.5» si legge anche come in Excel: è un decimale.
        return (it && frac.is_empty() && !s.contains(dec)).then(|| number(s, false)).flatten().filter(|n| !n.2);
    }
    if body.is_empty() && frac.is_empty() || !body.bytes().all(|b| b.is_ascii_digit() || b == group as u8) { return None; }
    let (frac, exp) = frac.split_once(['e', 'E']).map_or((frac, ""), |x| x);
    if !frac.bytes().all(|b| b.is_ascii_digit()) { return None; }
    let mut t: String = int.chars().filter(|&c| c != group).collect();
    if !frac.is_empty() { t = format!("{t}.{frac}"); }
    if !exp.is_empty() { t = format!("{t}e{exp}"); }
    let v: f64 = t.parse().ok().filter(|v: &f64| v.is_finite())?;
    Some((v, frac.len().min(10) as u8, grouped))
}

/// Quel che si è scritto in una cella, se è un numero, con il formato che suggerisce.
pub fn parse(s: &str, it: bool, year: i64) -> Option<(f64, Fmt)> {
    let s = s.trim();
    if let Some(n) = s.strip_suffix('%') {
        let (v, d, g) = number(n.trim_end(), it)?;
        return Some((v / 100.0, Fmt::new(Kind::Percent, d, g)));
    }
    if let Some(n) = s.strip_prefix('€').or_else(|| s.strip_suffix('€')) {
        let (v, d, _) = number(n.trim(), it)?;
        return Some((v, Fmt::new(Kind::Currency, if d == 0 { 0 } else { 2 }, true)));
    }
    if let Some((v, d, g)) = number(s, it) {
        return Some((v, if g { Fmt::new(Kind::Number, d, true) } else { Fmt::default() }));
    }
    let int = |p: &str| (!p.is_empty() && p.len() <= 4 && p.bytes().all(|b| b.is_ascii_digit())).then(|| p.parse::<i64>().ok()).flatten();
    if s.contains(':') {
        let mut p = s.split(':');
        let (h, m, sec) = (int(p.next()?)?, int(p.next()?)?, p.next().map(int));
        let secs = match sec { None => 0, Some(x) => x? };
        if p.next().is_some() || h > 9999 || m > 59 || secs > 59 { return None; }
        return Some(((h * 3600 + m * 60 + secs) as f64 / 86400.0, Fmt::new(Kind::Time, sec.is_some() as u8, false)));
    }
    let date = |y: i64, m: i64, d: i64| {
        let y = if y < 30 { y + 2000 } else if y < 100 { y + 1900 } else { y };
        let v = serial(y, m, d);
        ((1..=12).contains(&m) && d >= 1 && date_of(v) == (y, m, d)).then_some((v, Fmt::new(Kind::Date, 0, false)))
    };
    let mut p = s.split('-');
    if let (Some(a), Some(b), Some(c), None) = (p.next(), p.next(), p.next(), p.next()) {
        if a.len() == 4 { return date(int(a)?, int(b)?, int(c)?); }
    }
    let mut p = s.split('/');
    let (a, b, c) = (int(p.next()?)?, int(p.next()?)?, p.next());
    if p.next().is_some() { return None; }
    let y = match c { Some(c) => int(c)?, None => year };
    if it { date(y, b, a) } else { date(y, a, b) }
}
