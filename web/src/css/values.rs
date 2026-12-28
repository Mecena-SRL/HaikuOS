//! Valori CSS: lunghezze con `calc()` lineare, parole, testo dei valori.

pub use super::color::{color_text, parse_color, Color};
use super::syntax::{Cv, Tok};
use alloc::format;
use core::fmt::Write;
use alloc::string::String;
use alloc::vec::Vec;

/// Lunghezza calcolata: `px + pct% · base`, tenuta fra `lo` e `hi` (in px).
/// Copre `calc()` lineare e i casi comuni di `min()`, `max()`, `clamp()` con una percentuale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lp {
    pub px: f32,
    pub pct: f32,
    pub lo: f32,
    pub hi: f32,
}

impl Default for Lp {
    fn default() -> Self {
        Lp::ZERO
    }
}

impl Lp {
    pub const ZERO: Lp = Lp::px(0.0);

    pub const fn px(v: f32) -> Lp {
        Lp::new(v, 0.0)
    }

    pub const fn pct(p: f32) -> Lp {
        Lp::new(0.0, p)
    }

    pub const fn new(px: f32, pct: f32) -> Lp {
        Lp { px, pct, lo: f32::NEG_INFINITY, hi: f32::INFINITY }
    }

    pub fn resolve(&self, base: f32) -> f32 {
        (self.px + self.pct * base / 100.0).min(self.hi).max(self.lo)
    }

    /// Dipende dalla base?
    pub fn relative(&self) -> bool {
        self.pct != 0.0
    }

    fn sum(self, o: Lp, k: f32) -> Lp {
        let mut r = Lp::new(self.px + k * o.px, self.pct + k * o.pct);
        // I limiti seguono solo uno spostamento fisso.
        if o.pct == 0.0 {
            (r.lo, r.hi) = (self.lo + k * o.px, self.hi + k * o.px);
        } else if self.pct == 0.0 {
            let (a, b) = (self.px + k * o.lo, self.px + k * o.hi);
            (r.lo, r.hi) = (a.min(b), a.max(b));
        }
        r
    }

    pub fn scale(self, k: f32) -> Lp {
        if k == 0.0 {
            return Lp::ZERO;
        }
        let (a, b) = (self.lo * k, self.hi * k);
        Lp { px: self.px * k, pct: self.pct * k, lo: a.min(b), hi: a.max(b) }
    }

    /// `min` (o `max`) fra due lunghezze, se almeno una è fissa; altrimenti vale la prima.
    fn pick(self, o: Lp, max: bool) -> Lp {
        let f = if max { f32::max } else { f32::min };
        match (self.pct == 0.0, o.pct == 0.0) {
            (true, true) => Lp::px(f(self.px, o.px)),
            (false, true) => Lp { lo: f(self.lo, o.px), hi: f(self.hi, o.px), ..self },
            (true, false) => o.pick(self, max),
            _ if self.pct == o.pct => Lp { px: f(self.px, o.px), ..self },
            _ => self,
        }
    }
}

/// Contesto per risolvere le unità relative.
#[derive(Debug, Clone, Copy)]
pub struct UnitCtx {
    pub font_size: f32,
    pub root_font_size: f32,
    pub vw: f32,
    pub vh: f32,
    /// Interno dei contenitori più vicini (`container-type`), per larghezza e per altezza; o la finestra.
    pub room: (f32, f32),
}

pub fn unit_to_px(v: f32, unit: &str, ctx: &UnitCtx) -> Option<f32> {
    let r = match unit {
        "px" => v,
        "em" | "qem" => v * ctx.font_size,
        "rem" => v * ctx.root_font_size,
        // ex e ch: approssimati come mezza em (font senza metriche dedicate).
        "ex" | "ch" => v * ctx.font_size * 0.5,
        "cap" => v * ctx.font_size * 0.7,
        "ic" => v * ctx.font_size,
        "lh" => v * ctx.font_size * 1.2,
        "rlh" => v * ctx.root_font_size * 1.2,
        "pt" => v * 96.0 / 72.0,
        "pc" => v * 16.0,
        "in" => v * 96.0,
        "cm" => v * 96.0 / 2.54,
        "mm" => v * 96.0 / 25.4,
        "q" | "Q" => v * 96.0 / 101.6,
        // Finestra senza barre che compaiono: piccola, grande e dinamica coincidono.
        "vw" | "svw" | "lvw" | "dvw" | "vi" => v * ctx.vw / 100.0,
        "vh" | "svh" | "lvh" | "dvh" | "vb" => v * ctx.vh / 100.0,
        "vmin" | "svmin" | "lvmin" | "dvmin" => v * ctx.vw.min(ctx.vh) / 100.0,
        "vmax" | "svmax" | "lvmax" | "dvmax" => v * ctx.vw.max(ctx.vh) / 100.0,
        "cqw" | "cqi" => v * ctx.room.0 / 100.0,
        "cqh" | "cqb" => v * ctx.room.1 / 100.0,
        "cqmin" => v * ctx.room.0.min(ctx.room.1) / 100.0,
        "cqmax" => v * ctx.room.0.max(ctx.room.1) / 100.0,
        u if u.bytes().any(|b| b.is_ascii_uppercase()) => return unit_to_px(v, &u.to_ascii_lowercase(), ctx),
        _ => return None,
    };
    Some(r.clamp(-1e7, 1e7))
}

/// Lunghezza o percentuale singola (`0` senza unità ammesso), anche `calc()`.
pub fn parse_lp(cv: &Cv, ctx: &UnitCtx) -> Option<Lp> {
    match cv {
        Cv::Tok(Tok::Dimension(v, u)) => unit_to_px(*v, u, ctx).map(Lp::px),
        Cv::Tok(Tok::Percentage(p)) => Some(Lp::pct(*p)),
        Cv::Tok(Tok::Number(v, _)) if *v == 0.0 => Some(Lp::ZERO),
        Cv::Func(f, args) => match math(f, args, ctx)? {
            CalcVal::Len(l) => Some(l),
            CalcVal::Num(n) if n == 0.0 => Some(Lp::ZERO),
            _ => None,
        },
        _ => None,
    }
}

/// Numero puro, anche da `calc()`.
pub fn parse_num(cv: &Cv, ctx: &UnitCtx) -> Option<f32> {
    match cv {
        Cv::Tok(Tok::Number(n, _)) => Some(*n),
        Cv::Func(f, args) => match math(f, args, ctx)? {
            CalcVal::Num(n) => Some(n),
            _ => None,
        },
        _ => None,
    }
}

/// Le voci di un elenco; ombre e sfondi si disegnano uno per uno: oltre mille non si guarda.
pub fn split_commas(v: &[Cv]) -> Vec<&[Cv]> {
    v.split(|c| *c == Cv::Tok(Tok::Comma)).take(1000).collect()
}

#[derive(Debug, Clone, Copy)]
pub(super) enum CalcVal {
    Num(f32),
    Len(Lp),
}

/// Funzioni matematiche di CSS Values 4.
pub(super) fn math(f: &str, args: &[Cv], ctx: &UnitCtx) -> Option<CalcVal> {
    use crate::js::math as m;
    use CalcVal::*;
    if matches!(f, "calc" | "-webkit-calc" | "-moz-calc") {
        return calc(args, ctx);
    }
    if !matches!(f, "min" | "max" | "clamp" | "abs" | "sign" | "round" | "mod" | "rem" | "sqrt" | "pow" | "sin" | "cos" | "tan") {
        return None;
    }
    let mut parts = split_commas(args);
    // `round(strategia, a, b)`.
    let mut how = String::from("nearest");
    if let Some(Cv::Tok(Tok::Ident(i))) = parts.first().and_then(|p| p.iter().find(|c| **c != Cv::Tok(Tok::Ws))).filter(|_| f == "round") {
        how = i.to_ascii_lowercase();
        parts.remove(0);
    }
    // `none` in `clamp()`: nessun limite.
    let none = |p: &[Cv]| matches!(p.iter().find(|c| **c != Cv::Tok(Tok::Ws)), Some(Cv::Tok(Tok::Ident(i))) if i == "none");
    let v: Vec<Option<CalcVal>> = parts.iter().map(|p| calc(p, ctx)).collect();
    if v.iter().zip(&parts).any(|(x, p)| x.is_none() && !(f == "clamp" && none(p))) {
        return None;
    }
    let pick = |a: CalcVal, b: CalcVal, max: bool| match (a, b) {
        (Num(a), Num(b)) => Some(Num(if max { a.max(b) } else { a.min(b) })),
        (Len(a), Len(b)) => Some(Len(a.pick(b, max))),
        (Len(a), Num(b)) | (Num(b), Len(a)) if b == 0.0 => Some(Len(a.pick(Lp::ZERO, max))),
        _ => None,
    };
    let flat = |x: CalcVal| match x { Num(n) => n, Len(l) => l.px };
    let like = |x: CalcVal, n: f32| match x { Num(_) => Num(n), Len(_) => Len(Lp::px(n)) };
    let a = v.first().copied().flatten();
    let b = v.get(1).copied().flatten();
    match f {
        "min" | "max" => {
            let mut acc = a?;
            for x in &v[1..] {
                acc = pick(acc, (*x)?, f == "max")?;
            }
            Some(acc)
        }
        "clamp" if v.len() == 3 => {
            let mut x = b?;
            if let Some(hi) = v[2] {
                x = pick(x, hi, false)?;
            }
            match a {
                Some(lo) => pick(x, lo, true),
                None => Some(x),
            }
        }
        "abs" => a.map(|x| like(x, flat(x).abs())),
        "sign" => a.map(|x| Num(if flat(x) > 0.0 { 1.0 } else if flat(x) < 0.0 { -1.0 } else { 0.0 })),
        "round" | "mod" | "rem" => {
            let (x, y) = (flat(a?), b.map_or(1.0, flat));
            if y == 0.0 {
                return None;
            }
            let q = (x / y) as f64;
            let r = match (f, how.as_str()) {
                ("rem", _) => return Some(like(a?, x % y)),
                ("mod", _) => return Some(like(a?, x - y * m::floor(q) as f32)),
                (_, "up") => -m::floor(-q),
                (_, "down") => m::floor(q),
                (_, "to-zero") => q as i64 as f64,
                _ => m::floor(q + 0.5),
            };
            Some(like(a?, r as f32 * y))
        }
        "sqrt" => Some(Num(m::sqrt(flat(a?) as f64) as f32)),
        "pow" => Some(Num(m::pow(flat(a?) as f64, flat(b?) as f64) as f32)),
        _ => {
            // Angoli in gradi già convertiti in radianti da `calc_atom`.
            let x = flat(a?) as f64;
            Some(Num(match f { "sin" => m::sin(x), "cos" => m::cos(x), _ => m::sin(x) / m::cos(x) } as f32))
        }
    }
}

/// `calc()` con + - * / e parentesi. Il risultato deve restare lineare nelle lunghezze.
fn calc(args: &[Cv], ctx: &UnitCtx) -> Option<CalcVal> {
    let items: Vec<&Cv> = args.iter().filter(|c| **c != Cv::Tok(Tok::Ws)).collect();
    let mut p = 0;
    let v = calc_sum(&items, &mut p, ctx)?;
    (p == items.len()).then_some(v)
}

fn calc_sum(it: &[&Cv], p: &mut usize, ctx: &UnitCtx) -> Option<CalcVal> {
    let mut acc = calc_product(it, p, ctx)?;
    loop {
        // `+` e `-` arrivano come Delim, oppure incorporati nel numero successivo (`- 2px` vs `-2px`).
        let sign = match it.get(*p) {
            Some(Cv::Tok(Tok::Delim('+'))) => 1.0,
            Some(Cv::Tok(Tok::Delim('-'))) => -1.0,
            _ => return Some(acc),
        };
        *p += 1;
        let rhs = calc_product(it, p, ctx)?;
        acc = match (acc, rhs) {
            (CalcVal::Num(a), CalcVal::Num(b)) => CalcVal::Num(a + sign * b),
            (CalcVal::Len(a), CalcVal::Len(b)) => CalcVal::Len(a.sum(b, sign)),
            (CalcVal::Len(a), CalcVal::Num(b)) if b == 0.0 => CalcVal::Len(a),
            (CalcVal::Num(b), CalcVal::Len(a)) if b == 0.0 => CalcVal::Len(a.scale(sign)),
            _ => return None,
        };
    }
}

fn calc_product(it: &[&Cv], p: &mut usize, ctx: &UnitCtx) -> Option<CalcVal> {
    let mut acc = calc_atom(it, p, ctx)?;
    loop {
        let op = match it.get(*p) {
            Some(Cv::Tok(Tok::Delim('*'))) => '*',
            Some(Cv::Tok(Tok::Delim('/'))) => '/',
            _ => return Some(acc),
        };
        *p += 1;
        let rhs = calc_atom(it, p, ctx)?;
        acc = match (op, acc, rhs) {
            ('*', CalcVal::Num(a), CalcVal::Num(b)) => CalcVal::Num(a * b),
            ('*', CalcVal::Len(l), CalcVal::Num(n)) | ('*', CalcVal::Num(n), CalcVal::Len(l)) => CalcVal::Len(l.scale(n)),
            ('/', CalcVal::Num(a), CalcVal::Num(b)) if b != 0.0 => CalcVal::Num(a / b),
            ('/', CalcVal::Len(l), CalcVal::Num(n)) if n != 0.0 => CalcVal::Len(l.scale(1.0 / n)),
            _ => return None,
        };
    }
}

fn calc_atom(it: &[&Cv], p: &mut usize, ctx: &UnitCtx) -> Option<CalcVal> {
    let cv = *it.get(*p)?;
    *p += 1;
    match cv {
        Cv::Tok(Tok::Number(n, _)) => Some(CalcVal::Num(*n)),
        Cv::Tok(Tok::Ident(i)) => Some(CalcVal::Num(match i.to_ascii_lowercase().as_str() {
            "infinity" => 1e7,
            "-infinity" => -1e7,
            "pi" => core::f32::consts::PI,
            "e" => core::f32::consts::E,
            _ => return None,
        })),
        Cv::Block('(', inner) => calc(inner, ctx),
        Cv::Func(f, inner) => math(f, inner, ctx),
        Cv::Tok(Tok::Dimension(n, u)) if matches!(u.as_str(), "deg" | "rad" | "turn" | "grad") => {
            Some(CalcVal::Num(n * match u.as_str() { "deg" => 0.017453293, "turn" => 6.2831855, "grad" => 0.015707964, _ => 1.0 }))
        }
        Cv::Tok(Tok::Dimension(n, u)) if matches!(u.as_str(), "s" | "ms") => Some(CalcVal::Num(if u == "s" { n * 1000.0 } else { *n })),
        other => parse_lp(other, ctx).map(CalcVal::Len),
    }
}

/// Il solo valore della lista, senza gli spazi.
pub fn single(v: &[Cv]) -> Option<&Cv> {
    let mut it = v.iter().filter(|c| **c != Cv::Tok(Tok::Ws));
    let x = it.next()?;
    it.next().is_none().then_some(x)
}

/// Parola chiave unica, in minuscolo (vuota se il valore non è una sola parola).
pub fn keyword<'a>(v: &[Cv], buf: &'a mut [u8; 40]) -> &'a str {
    let Some(Cv::Tok(Tok::Ident(i))) = single(v) else { return "" };
    if i.len() > buf.len() || !i.is_ascii() {
        return "";
    }
    let b = &mut buf[..i.len()];
    b.copy_from_slice(i.as_bytes());
    b.make_ascii_lowercase();
    core::str::from_utf8(b).unwrap_or("")
}

/// Un valore riscritto come testo nella forma degli altri browser: colori `rgb(…)`, zeri con `px`, virgole seguite
/// da uno spazio. `name` è la proprietà.
pub fn text(v: &[Cv], name: &str) -> String {
    let mut out = String::new();
    write(v, name, &mut out);
    out
}
/// Come `text`, in fondo a un testo.
pub fn write(v: &[Cv], name: &str, out: &mut String) {
    put(v, name, name.starts_with("--"), out);
}
fn number(n: f32, unit: &str, out: &mut String) {
    // gli interi, quasi tutti, senza passare dai decimali
    let i = n as i32;
    let _ = if i as f32 == n && i.unsigned_abs() < 1 << 24 && i != 0 { write!(out, "{i}{unit}") } else { write!(out, "{n}{unit}") };
}
/// Lo zero di questa proprietà, o di questa funzione, è una lunghezza?
fn long(name: &str) -> bool {
    ["translate", "width", "height", "top", "left", "right", "bottom", "margin", "padding", "radius", "gap", "inset", "spacing", "indent", "size", "offset"].iter().any(|k| name.contains(k)) && name != "line-height"
}
fn trim(mut v: &[Cv]) -> &[Cv] {
    while let [Cv::Tok(Tok::Ws), rest @ ..] | [rest @ .., Cv::Tok(Tok::Ws)] = v {
        v = rest;
    }
    v
}
fn put(v: &[Cv], name: &str, raw: bool, out: &mut String) {
    for (i, c) in v.iter().enumerate() {
        if let Cv::Tok(Tok::Hash(..)) | Cv::Func(..) = c {
            let plain = match c {
                Cv::Func(f, _) => matches!(f.as_str(), "rgb" | "rgba" | "hsl" | "hsla"),
                _ => true,
            };
            if let Some(k) = parse_color(core::slice::from_ref(c), Color::BLACK).filter(|_| plain && !raw) {
                *out += &color_text(k);
                continue;
            }
        }
        match c {
            Cv::Tok(t) => match t {
                Tok::Ident(s) => *out += s,
                Tok::Hash(s, _) => out.extend(["#", s]),
                Tok::AtKeyword(s) => out.extend(["@", s]),
                Tok::Function(s) => out.extend([s, "("]),
                Tok::Str(s) => out.extend(["\"", &s.replace('\\', "\\\\").replace('"', "\\\""), "\""]),
                Tok::Url(s) => out.extend(["url(\"", s, "\")"]),
                Tok::Number(n, _) => number(*n, if *n == 0.0 && !raw && long(name) { "px" } else { "" }, out),
                Tok::Percentage(n) => number(*n, "%", out),
                Tok::Dimension(n, u) => number(*n, &u.to_ascii_lowercase(), out),
                Tok::Comma => *out += if raw || matches!(v.get(i + 1), Some(Cv::Tok(Tok::Ws)) | None) { "," } else { ", " },
                Tok::Ws => out.push(' '),
                Tok::Colon => out.push(':'),
                Tok::Semicolon => out.push(';'),
                // `12px/2` → `12px / 2`
                Tok::Delim('/') if !raw => {
                    if !out.ends_with(' ') {
                        out.push(' ');
                    }
                    out.push('/');
                    if v.get(i + 1) != Some(&Cv::Tok(Tok::Ws)) {
                        out.push(' ');
                    }
                }
                Tok::Delim(c) => out.push(*c),
                Tok::Cdo => *out += "<!--",
                Tok::Cdc => *out += "-->",
                _ => {}
            },
            Cv::Func(f, a) => {
                // i nomi si leggono minuscoli: questi hanno una maiuscola in fondo
                match f.as_bytes() {
                    [head @ .., b'x' | b'y' | b'z'] if matches!(head, b"translate" | b"scale" | b"rotate" | b"skew") => {
                        *out += &f[..f.len() - 1];
                        out.push(f.as_bytes()[f.len() - 1].to_ascii_uppercase() as char);
                    }
                    _ => *out += f,
                }
                out.push('(');
                // `url( "a" )`: gli spazi intorno non contano
                let a = if f == "url" { trim(a) } else { a };
                put(a, f, raw, out);
                out.push(')');
            }
            Cv::Block(o, a) => {
                out.push(*o);
                put(a, "", raw, out);
                out.push(match o { '(' => ')', '[' => ']', _ => '}' });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::syntax::parse_declarations;

    fn val(s: &str) -> Vec<Cv> {
        parse_declarations(&alloc::format!("x: {s}")).remove(0).value
    }

    const CTX: UnitCtx = UnitCtx { font_size: 20.0, root_font_size: 16.0, vw: 800.0, vh: 600.0, room: (800.0, 600.0) };

    #[test]
    fn lengths_and_calc() {
        let l = |s: &str| parse_lp(&val(s)[0], &CTX);
        assert_eq!(l("10px"), Some(Lp::px(10.0)));
        assert_eq!(l("2em"), Some(Lp::px(40.0)));
        assert_eq!(l("1.5rem"), Some(Lp::px(24.0)));
        assert_eq!(l("12pt"), Some(Lp::px(16.0)));
        assert_eq!(l("50vw"), Some(Lp::px(400.0)));
        assert_eq!(l("25%"), Some(Lp::pct(25.0)));
        assert_eq!(l("0"), Some(Lp::ZERO));
        assert_eq!(l("5"), None);
        assert_eq!(l("calc(100% - 20px)"), Some(Lp::new(-20.0, 100.0)));
        assert_eq!(l("calc((100% - 2em) / 2)"), Some(Lp::new(-20.0, 50.0)));
        assert_eq!(l("calc(3 * 10px + 1em)"), Some(Lp::px(50.0)));
        assert_eq!(l("calc(10px * 10px)"), None);
        assert_eq!(l("min(10px, 2em)"), Some(Lp::px(10.0)));
        assert_eq!(l("clamp(10px, 50px, 30px)"), Some(Lp::px(30.0)));
        assert_eq!(Lp::new(-20.0, 100.0).resolve(500.0), 480.0);
        // `min`/`max`/`clamp` con una percentuale: limiti risolti sulla base.
        let r = |s: &str, base: f32| l(s).unwrap().resolve(base);
        assert_eq!((r("min(100%, 600px)", 500.0), r("min(100%, 600px)", 900.0)), (500.0, 600.0));
        assert_eq!((r("max(20px, 5%)", 100.0), r("max(20px, 5%)", 1000.0)), (20.0, 50.0));
        assert_eq!((r("clamp(10px, 50%, 30px)", 10.0), r("clamp(10px, 50%, 30px)", 40.0), r("clamp(10px, 50%, 30px)", 90.0)), (10.0, 20.0, 30.0));
        assert_eq!((r("calc(min(100%, 600px) - 2em)", 900.0), r("min(100% - 2em, 600px)", 500.0)), (560.0, 460.0));
        assert_eq!(l("calc(infinity * 1px)"), Some(Lp::px(1e7)));
        assert_eq!(l("round(up, 11px, 5px)"), Some(Lp::px(15.0)));
        assert_eq!(l("50dvh"), Some(Lp::px(300.0)));
    }
}
