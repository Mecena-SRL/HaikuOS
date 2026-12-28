//! Valori CSS: colori (CSS Color 4: nomi, esadecimali, rgb/hsl), lunghezze con `calc()` lineare.

use super::syntax::{Cv, Tok};
use alloc::format;
use core::fmt::Write;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const BLACK: Color = Color { r: 0, g: 0, b: 0, a: 255 };
    pub const WHITE: Color = Color { r: 255, g: 255, b: 255, a: 255 };
    pub const TRANSPARENT: Color = Color { r: 0, g: 0, b: 0, a: 0 };

    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 255 }
    }

    pub fn is_transparent(&self) -> bool {
        self.a == 0
    }
}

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
enum CalcVal {
    Num(f32),
    Len(Lp),
}

/// Funzioni matematiche di CSS Values 4.
fn math(f: &str, args: &[Cv], ctx: &UnitCtx) -> Option<CalcVal> {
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

// --- Colori --------------------------------------------------------------------------------------

/// Un colore come lo scrivono gli altri browser: l'opacità ha due cifre, o tre se due non bastano a ritrovarla.
pub fn color_text(c: Color) -> String {
    if c.a == 255 {
        return format!("rgb({}, {}, {})", c.r, c.g, c.b);
    }
    let a = c.a as f32 / 255.0;
    let near = |v: f32| crate::math::floor(v + 0.5);
    let two = near(a * 100.0) / 100.0;
    let a = if near(two * 255.0) as u8 == c.a { two } else { near(a * 1000.0) / 1000.0 };
    format!("rgba({}, {}, {}, {a})", c.r, c.g, c.b)
}

pub fn parse_color(v: &[Cv], current: Color) -> Option<Color> {
    match single(v)? {
        Cv::Tok(Tok::Ident(_)) => {
            let mut buf = [0; 40];
            match keyword(v, &mut buf) {
                "currentcolor" => Some(current),
                "transparent" => Some(Color::TRANSPARENT),
                n => named_color(n).or_else(|| system_color(n)),
            }
        }
        Cv::Tok(Tok::Hash(h, _)) => parse_hex(h),
        Cv::Func(f, args) => match f.as_str() {
            "light-dark" => parse_color(split_commas(args).first()?, current),
            "color-mix" => color_mix(args, current),
            f if matches!(args.iter().find(|c| **c != Cv::Tok(Tok::Ws)), Some(Cv::Tok(Tok::Ident(i))) if i == "from") => relative_color(f, args, current),
            "rgb" | "rgba" => parse_rgb(args),
            "hsl" | "hsla" => parse_hsl(args),
            "hwb" => parse_hwb(args),
            "oklch" | "oklab" => parse_oklab(args, f == "oklch"),
            "lab" | "lch" => parse_lab(args, f == "lch"),
            "color" => {
                // `color(display-p3 r g b / a)`: ogni spazio RGB letto come sRGB.
                let i = args.iter().position(|c| matches!(c, Cv::Tok(Tok::Ident(_))))?;
                let a = color_args(&args[i + 1..])?;
                let ch = |c: &Cv| match c {
                    Cv::Tok(Tok::Number(n, _)) => Some(clamp_u8(n * 255.0)),
                    Cv::Tok(Tok::Percentage(p)) => Some(clamp_u8(p * 2.55)),
                    _ => None,
                };
                Some(Color { r: ch(&a[0])?, g: ch(&a[1])?, b: ch(&a[2])?, a: alpha(a.get(3))? })
            }
            _ => None,
        },
        _ => None,
    }
}

/// Colori di sistema (CSS Color 4 §6.2), tema chiaro.
fn system_color(n: &str) -> Option<Color> {
    Some(match n {
        "canvas" | "field" | "highlighttext" | "accentcolortext" | "selecteditemtext" | "window" => Color::WHITE,
        "canvastext" | "fieldtext" | "buttontext" | "marktext" | "windowtext" => Color::BLACK,
        "buttonface" | "threedface" => Color::rgb(0xef, 0xef, 0xef),
        "buttonborder" => Color::rgb(0x76, 0x76, 0x76),
        "linktext" => Color::rgb(0, 0, 0xee),
        "visitedtext" => Color::rgb(0x55, 0x1a, 0x8b),
        "activetext" => Color::rgb(255, 0, 0),
        "graytext" => Color::rgb(0x80, 0x80, 0x80),
        "mark" => Color::rgb(255, 255, 0),
        "highlight" | "accentcolor" | "selecteditem" => Color::rgb(0x1b, 0x5c, 0xd6),
        _ => return None,
    })
}

/// Colore relativo (`rgb(from c r g b / 50%)`): canali presi dal colore, con i numeri dati al loro posto.
fn relative_color(f: &str, args: &[Cv], current: Color) -> Option<Color> {
    let v: Vec<&Cv> = args.iter().filter(|c| **c != Cv::Tok(Tok::Ws)).collect();
    let base = parse_color(core::slice::from_ref(*v.get(1)?), current)?;
    let slash = v.iter().position(|c| **c == Cv::Tok(Tok::Delim('/')));
    let mut c = base;
    if matches!(f, "rgb" | "rgba") {
        let src = [base.r, base.g, base.b];
        let mut out = src;
        for (i, x) in v[2..slash.unwrap_or(v.len())].iter().enumerate().take(3) {
            out[i] = match x {
                Cv::Tok(Tok::Number(n, _)) => clamp_u8(*n),
                Cv::Tok(Tok::Percentage(p)) => clamp_u8(p * 2.55),
                Cv::Tok(Tok::Ident(k)) => match k.as_str() { "r" => src[0], "g" => src[1], "b" => src[2], _ => return None },
                _ => src[i],
            };
        }
        (c.r, c.g, c.b) = (out[0], out[1], out[2]);
    }
    if let Some(a) = slash.and_then(|i| v.get(i + 1)) {
        c.a = match a {
            Cv::Tok(Tok::Ident(_)) => base.a,
            // `calc(alpha * .5)`: la parola vale l'alfa di partenza.
            Cv::Func(n, inner) if n == "calc" => {
                let inner: Vec<Cv> = inner.iter().map(|x| if matches!(x, Cv::Tok(Tok::Ident(k)) if k == "alpha") { Cv::Tok(Tok::Number(base.a as f32 / 255.0, false)) } else { x.clone() }).collect();
                alpha(Some(&num_arg(&Cv::Func("calc".into(), inner))?))?
            }
            a => alpha(Some(a))?,
        };
    }
    Some(c)
}

fn parse_hex(h: &str) -> Option<Color> {
    let d: Vec<u8> = h.chars().map(|c| c.to_digit(16).map(|x| x as u8)).collect::<Option<_>>()?;
    let dup = |x: u8| x * 17;
    Some(match d.len() {
        3 => Color { r: dup(d[0]), g: dup(d[1]), b: dup(d[2]), a: 255 },
        4 => Color { r: dup(d[0]), g: dup(d[1]), b: dup(d[2]), a: dup(d[3]) },
        6 => Color { r: d[0] * 16 + d[1], g: d[2] * 16 + d[3], b: d[4] * 16 + d[5], a: 255 },
        8 => Color { r: d[0] * 16 + d[1], g: d[2] * 16 + d[3], b: d[4] * 16 + d[5], a: d[6] * 16 + d[7] },
        _ => return None,
    })
}

/// `calc()` dentro un colore: numero o percentuale.
fn num_arg(c: &Cv) -> Option<Cv> {
    let Cv::Func(f, args) = c else { return Some(c.clone()) };
    let ctx = UnitCtx { font_size: 16.0, root_font_size: 16.0, vw: 0.0, vh: 0.0, room: (0.0, 0.0) };
    Some(Cv::Tok(match math(f, args, &ctx)? {
        CalcVal::Num(n) => Tok::Number(n, false),
        CalcVal::Len(l) if l.px == 0.0 => Tok::Percentage(l.pct),
        _ => return None,
    }))
}

/// Argomenti numerici di rgb()/hsl(), con o senza virgole e con `/ alfa`.
fn color_args(args: &[Cv]) -> Option<Vec<Cv>> {
    let mut out = Vec::new();
    for a in args {
        match a {
            Cv::Tok(Tok::Ws | Tok::Comma) | Cv::Tok(Tok::Delim('/')) => {}
            Cv::Tok(Tok::Number(..) | Tok::Percentage(_) | Tok::Dimension(..)) => out.push(a.clone()),
            Cv::Tok(Tok::Ident(i)) if i.eq_ignore_ascii_case("none") => out.push(Cv::Tok(Tok::Number(0.0, true))),
            Cv::Func(..) => out.push(num_arg(a)?),
            _ => return None,
        }
    }
    (out.len() == 3 || out.len() == 4).then_some(out)
}

fn clamp_u8(v: f32) -> u8 {
    let r = v + 0.5;
    if r <= 0.0 {
        0
    } else if r >= 255.0 {
        255
    } else {
        r as u8
    }
}

fn alpha(a: Option<&Cv>) -> Option<u8> {
    Some(match a {
        None => 255,
        Some(Cv::Tok(Tok::Number(n, _))) => clamp_u8(n * 255.0),
        Some(Cv::Tok(Tok::Percentage(p))) => clamp_u8(p * 2.55),
        _ => return None,
    })
}

fn parse_rgb(args: &[Cv]) -> Option<Color> {
    let a = color_args(args)?;
    let ch = |c: &Cv| -> Option<u8> {
        match c {
            Cv::Tok(Tok::Number(n, _)) => Some(clamp_u8(*n)),
            Cv::Tok(Tok::Percentage(p)) => Some(clamp_u8(p * 2.55)),
            _ => None,
        }
    };
    Some(Color { r: ch(&a[0])?, g: ch(&a[1])?, b: ch(&a[2])?, a: alpha(a.get(3))? })
}

/// `oklab(L a b)` / `oklch(L C H)` (CSS Color 4) → sRGB.
fn parse_oklab(args: &[Cv], polar: bool) -> Option<Color> {
    use crate::js::math::{cos, pow, sin};
    let a = color_args(args)?;
    let num = |c: &Cv, pct: f32| match c {
        Cv::Tok(Tok::Number(n, _)) => Some(*n),
        Cv::Tok(Tok::Percentage(p)) => Some(p / 100.0 * pct),
        Cv::Tok(Tok::Dimension(n, u)) if u.eq_ignore_ascii_case("deg") => Some(*n),
        _ => None,
    };
    let l = num(&a[0], 1.0)? as f64;
    let (x, y) = if polar {
        let (c, h) = (num(&a[1], 0.4)? as f64, num(&a[2], 1.0)? as f64 * core::f64::consts::PI / 180.0);
        (c * cos(h), c * sin(h))
    } else {
        (num(&a[1], 0.4)? as f64, num(&a[2], 0.4)? as f64)
    };
    let c3 = |v: f64| v * v * v;
    let lm = c3(l + 0.396_337_777_4 * x + 0.215_803_757_3 * y);
    let mm = c3(l - 0.105_561_345_8 * x - 0.063_854_172_8 * y);
    let sm = c3(l - 0.089_484_177_5 * x - 1.291_485_548 * y);
    let enc = |v: f64| {
        let v = v.clamp(0.0, 1.0);
        let e = if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * pow(v, 1.0 / 2.4) - 0.055 };
        clamp_u8(e as f32 * 255.0)
    };
    Some(Color {
        r: enc(4.076_741_662_1 * lm - 3.307_711_591_3 * mm + 0.230_969_929_2 * sm),
        g: enc(-1.268_438_004_6 * lm + 2.609_757_401_1 * mm - 0.341_319_396_5 * sm),
        b: enc(-0.004_196_086_3 * lm - 0.703_418_614_7 * mm + 1.707_614_701 * sm),
        a: alpha(a.get(3))?,
    })
}

/// `color-mix(in spazio, A [p%], B [q%])`: miscela in sRGB (lo spazio chiesto è ignorato).
fn color_mix(args: &[Cv], current: Color) -> Option<Color> {
    let parts: Vec<&[Cv]> = args.split(|c| matches!(c, Cv::Tok(Tok::Comma))).collect();
    let [_, a, b] = parts.as_slice() else { return None };
    let side = |p: &[Cv]| -> Option<(Color, Option<f32>)> {
        let pct = p.iter().find_map(|c| match c { Cv::Tok(Tok::Percentage(x)) => Some(x / 100.0), _ => None });
        let col: Vec<Cv> = p.iter().filter(|c| !matches!(c, Cv::Tok(Tok::Percentage(_)))).cloned().collect();
        Some((parse_color(&col, current)?, pct))
    };
    let ((ca, pa), (cb, pb)) = (side(a)?, side(b)?);
    let wa = match (pa, pb) {
        (Some(x), _) => x,
        (None, Some(y)) => 1.0 - y,
        _ => 0.5,
    };
    // Premoltiplicato per l'alfa, come vuole la specifica.
    let (aa, ab) = (ca.a as f32 * wa, cb.a as f32 * (1.0 - wa));
    let al = aa + ab;
    let ch = |x: u8, y: u8| if al > 0.0 { clamp_u8((x as f32 * aa + y as f32 * ab) / al) } else { 0 };
    Some(Color { r: ch(ca.r, cb.r), g: ch(ca.g, cb.g), b: ch(ca.b, cb.b), a: clamp_u8(al) })
}

/// `hwb(H W B)`.
fn parse_hwb(args: &[Cv]) -> Option<Color> {
    let a = color_args(args)?;
    let pct = |c: &Cv| match c {
        Cv::Tok(Tok::Percentage(p)) | Cv::Tok(Tok::Number(p, _)) => Some((p / 100.0).clamp(0.0, 1.0)),
        _ => None,
    };
    let (w, b) = (pct(&a[1])?, pct(&a[2])?);
    let one = |p: f32| Cv::Tok(Tok::Percentage(p));
    let h = parse_hsl(&[a[0].clone(), one(100.0), one(50.0)])?;
    let k = if w + b > 1.0 { 1.0 / (w + b) } else { 1.0 };
    let (w, b) = (w * k, b * k);
    let ch = |x: u8| clamp_u8(x as f32 * (1.0 - w - b) + w * 255.0);
    Some(Color { r: ch(h.r), g: ch(h.g), b: ch(h.b), a: alpha(a.get(3))? })
}

/// `lab(L a b)` / `lch(L C H)` (D50) → sRGB.
fn parse_lab(args: &[Cv], polar: bool) -> Option<Color> {
    use crate::js::math::{cos, pow, sin};
    let a = color_args(args)?;
    let num = |c: &Cv, full: f32| match c {
        Cv::Tok(Tok::Number(n, _)) | Cv::Tok(Tok::Dimension(n, _)) => Some(*n as f64),
        Cv::Tok(Tok::Percentage(p)) => Some((p / 100.0 * full) as f64),
        _ => None,
    };
    let l = num(&a[0], 100.0)?;
    let (x, y) = if polar {
        let (c, h) = (num(&a[1], 150.0)?, num(&a[2], 360.0)? * core::f64::consts::PI / 180.0);
        (c * cos(h), c * sin(h))
    } else {
        (num(&a[1], 125.0)?, num(&a[2], 125.0)?)
    };
    let fy = (l + 16.0) / 116.0;
    let inv = |t: f64| if t * t * t > 0.008856 { t * t * t } else { (116.0 * t - 16.0) / 903.3 };
    let (xx, yy, zz) = (inv(fy + x / 500.0) * 0.96422, if l > 8.0 { fy * fy * fy } else { l / 903.3 }, inv(fy - y / 200.0) * 0.82521);
    let enc = |v: f64| {
        let v = v.clamp(0.0, 1.0);
        clamp_u8(if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * pow(v, 1.0 / 2.4) - 0.055 } as f32 * 255.0)
    };
    Some(Color {
        r: enc(3.1338561 * xx - 1.6168667 * yy - 0.4906146 * zz),
        g: enc(-0.9787684 * xx + 1.9161415 * yy + 0.033454 * zz),
        b: enc(0.0719453 * xx - 0.2289914 * yy + 1.4052427 * zz),
        a: alpha(a.get(3))?,
    })
}

fn parse_hsl(args: &[Cv]) -> Option<Color> {
    let a = color_args(args)?;
    let h = match &a[0] {
        Cv::Tok(Tok::Number(n, _)) => *n,
        Cv::Tok(Tok::Dimension(n, u)) => match u.to_ascii_lowercase().as_str() {
            "deg" => *n,
            "turn" => n * 360.0,
            "rad" => n * 180.0 / core::f32::consts::PI,
            "grad" => n * 0.9,
            _ => return None,
        },
        _ => return None,
    };
    let pct = |c: &Cv| match c {
        Cv::Tok(Tok::Percentage(p)) | Cv::Tok(Tok::Number(p, _)) => Some((p / 100.0).clamp(0.0, 1.0)),
        _ => None,
    };
    let (s, l) = (pct(&a[1])?, pct(&a[2])?);
    let h = ((h % 360.0) + 360.0) % 360.0 / 360.0;
    let t2 = if l <= 0.5 { l * (s + 1.0) } else { l + s - l * s };
    let t1 = l * 2.0 - t2;
    let hue = |mut h: f32| {
        if h < 0.0 {
            h += 1.0;
        }
        if h > 1.0 {
            h -= 1.0;
        }
        if h * 6.0 < 1.0 {
            t1 + (t2 - t1) * h * 6.0
        } else if h * 2.0 < 1.0 {
            t2
        } else if h * 3.0 < 2.0 {
            t1 + (t2 - t1) * (2.0 / 3.0 - h) * 6.0
        } else {
            t1
        }
    };
    Some(Color {
        r: clamp_u8(hue(h + 1.0 / 3.0) * 255.0),
        g: clamp_u8(hue(h) * 255.0),
        b: clamp_u8(hue(h - 1.0 / 3.0) * 255.0),
        a: alpha(a.get(3))?,
    })
}

/// I 148 colori con nome di CSS Color 4.
pub fn named_color(n: &str) -> Option<Color> {
    const T: &[(&str, u32)] = &[
        ("aliceblue", 0xf0f8ff), ("antiquewhite", 0xfaebd7), ("aqua", 0x00ffff), ("aquamarine", 0x7fffd4),
        ("azure", 0xf0ffff), ("beige", 0xf5f5dc), ("bisque", 0xffe4c4), ("black", 0x000000),
        ("blanchedalmond", 0xffebcd), ("blue", 0x0000ff), ("blueviolet", 0x8a2be2), ("brown", 0xa52a2a),
        ("burlywood", 0xdeb887), ("cadetblue", 0x5f9ea0), ("chartreuse", 0x7fff00), ("chocolate", 0xd2691e),
        ("coral", 0xff7f50), ("cornflowerblue", 0x6495ed), ("cornsilk", 0xfff8dc), ("crimson", 0xdc143c),
        ("cyan", 0x00ffff), ("darkblue", 0x00008b), ("darkcyan", 0x008b8b), ("darkgoldenrod", 0xb8860b),
        ("darkgray", 0xa9a9a9), ("darkgreen", 0x006400), ("darkgrey", 0xa9a9a9), ("darkkhaki", 0xbdb76b),
        ("darkmagenta", 0x8b008b), ("darkolivegreen", 0x556b2f), ("darkorange", 0xff8c00), ("darkorchid", 0x9932cc),
        ("darkred", 0x8b0000), ("darksalmon", 0xe9967a), ("darkseagreen", 0x8fbc8f), ("darkslateblue", 0x483d8b),
        ("darkslategray", 0x2f4f4f), ("darkslategrey", 0x2f4f4f), ("darkturquoise", 0x00ced1),
        ("darkviolet", 0x9400d3), ("deeppink", 0xff1493), ("deepskyblue", 0x00bfff), ("dimgray", 0x696969),
        ("dimgrey", 0x696969), ("dodgerblue", 0x1e90ff), ("firebrick", 0xb22222), ("floralwhite", 0xfffaf0),
        ("forestgreen", 0x228b22), ("fuchsia", 0xff00ff), ("gainsboro", 0xdcdcdc), ("ghostwhite", 0xf8f8ff),
        ("gold", 0xffd700), ("goldenrod", 0xdaa520), ("gray", 0x808080), ("green", 0x008000),
        ("greenyellow", 0xadff2f), ("grey", 0x808080), ("honeydew", 0xf0fff0), ("hotpink", 0xff69b4),
        ("indianred", 0xcd5c5c), ("indigo", 0x4b0082), ("ivory", 0xfffff0), ("khaki", 0xf0e68c),
        ("lavender", 0xe6e6fa), ("lavenderblush", 0xfff0f5), ("lawngreen", 0x7cfc00), ("lemonchiffon", 0xfffacd),
        ("lightblue", 0xadd8e6), ("lightcoral", 0xf08080), ("lightcyan", 0xe0ffff),
        ("lightgoldenrodyellow", 0xfafad2), ("lightgray", 0xd3d3d3), ("lightgreen", 0x90ee90),
        ("lightgrey", 0xd3d3d3), ("lightpink", 0xffb6c1), ("lightsalmon", 0xffa07a), ("lightseagreen", 0x20b2aa),
        ("lightskyblue", 0x87cefa), ("lightslategray", 0x778899), ("lightslategrey", 0x778899),
        ("lightsteelblue", 0xb0c4de), ("lightyellow", 0xffffe0), ("lime", 0x00ff00), ("limegreen", 0x32cd32),
        ("linen", 0xfaf0e6), ("magenta", 0xff00ff), ("maroon", 0x800000), ("mediumaquamarine", 0x66cdaa),
        ("mediumblue", 0x0000cd), ("mediumorchid", 0xba55d3), ("mediumpurple", 0x9370db),
        ("mediumseagreen", 0x3cb371), ("mediumslateblue", 0x7b68ee), ("mediumspringgreen", 0x00fa9a),
        ("mediumturquoise", 0x48d1cc), ("mediumvioletred", 0xc71585), ("midnightblue", 0x191970),
        ("mintcream", 0xf5fffa), ("mistyrose", 0xffe4e1), ("moccasin", 0xffe4b5), ("navajowhite", 0xffdead),
        ("navy", 0x000080), ("oldlace", 0xfdf5e6), ("olive", 0x808000), ("olivedrab", 0x6b8e23),
        ("orange", 0xffa500), ("orangered", 0xff4500), ("orchid", 0xda70d6), ("palegoldenrod", 0xeee8aa),
        ("palegreen", 0x98fb98), ("paleturquoise", 0xafeeee), ("palevioletred", 0xdb7093), ("papayawhip", 0xffefd5),
        ("peachpuff", 0xffdab9), ("peru", 0xcd853f), ("pink", 0xffc0cb), ("plum", 0xdda0dd),
        ("powderblue", 0xb0e0e6), ("purple", 0x800080), ("rebeccapurple", 0x663399), ("red", 0xff0000),
        ("rosybrown", 0xbc8f8f), ("royalblue", 0x4169e1), ("saddlebrown", 0x8b4513), ("salmon", 0xfa8072),
        ("sandybrown", 0xf4a460), ("seagreen", 0x2e8b57), ("seashell", 0xfff5ee), ("sienna", 0xa0522d),
        ("silver", 0xc0c0c0), ("skyblue", 0x87ceeb), ("slateblue", 0x6a5acd), ("slategray", 0x708090),
        ("slategrey", 0x708090), ("snow", 0xfffafa), ("springgreen", 0x00ff7f), ("steelblue", 0x4682b4),
        ("tan", 0xd2b48c), ("teal", 0x008080), ("thistle", 0xd8bfd8), ("tomato", 0xff6347),
        ("turquoise", 0x40e0d0), ("violet", 0xee82ee), ("wheat", 0xf5deb3), ("white", 0xffffff),
        ("whitesmoke", 0xf5f5f5), ("yellow", 0xffff00), ("yellowgreen", 0x9acd32),
    ];
    let i = T.binary_search_by(|(k, _)| (*k).cmp(n)).ok()?;
    let v = T[i].1;
    Some(Color::rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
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
    fn colors() {
        let c = |s: &str| parse_color(&val(s), Color::rgb(1, 2, 3));
        assert_eq!(c("red"), Some(Color::rgb(255, 0, 0)));
        assert_eq!(c("RebeccaPurple"), Some(Color::rgb(0x66, 0x33, 0x99)));
        assert_eq!(c("#0f8"), Some(Color::rgb(0, 255, 0x88)));
        assert_eq!(c("#11223380"), Some(Color { r: 0x11, g: 0x22, b: 0x33, a: 0x80 }));
        assert_eq!(c("rgb(255, 0, 128)"), Some(Color::rgb(255, 0, 128)));
        assert_eq!(c("rgb(100% 0% 50% / 50%)"), Some(Color { r: 255, g: 0, b: 128, a: 128 }));
        assert_eq!(c("rgba(0,0,0,0.5)"), Some(Color { r: 0, g: 0, b: 0, a: 128 }));
        assert_eq!(c("hsl(120, 100%, 50%)"), Some(Color::rgb(0, 255, 0)));
        assert_eq!(c("hsl(0deg 100% 25%)"), Some(Color::rgb(128, 0, 0)));
        // Rosso di Tailwind 4 (#fb2c36) e bianco/nero in oklch.
        let r = c("oklch(63.7% .237 25.331)").unwrap();
        assert!((r.r as i32 - 0xfb).abs() <= 2 && (r.g as i32 - 0x2c).abs() <= 3 && (r.b as i32 - 0x36).abs() <= 3, "{r:?}");
        assert_eq!(c("oklch(1 0 0)"), Some(Color::rgb(255, 255, 255)));
        assert_eq!(c("oklab(0 0 0 / 50%)"), Some(Color { r: 0, g: 0, b: 0, a: 128 }));
        assert_eq!(c("color-mix(in srgb, #ff0000 25%, #0000ff)"), Some(Color::rgb(64, 0, 191)));
        assert_eq!(c("color-mix(in oklab, #000 50%, transparent)"), Some(Color { r: 0, g: 0, b: 0, a: 128 }));
        assert_eq!(c("currentColor"), Some(Color::rgb(1, 2, 3)));
        assert_eq!(c("transparent"), Some(Color::TRANSPARENT));
        assert_eq!(c("hwb(120 0% 0%)"), Some(Color::rgb(0, 255, 0)));
        assert_eq!(c("lab(100 0 0)"), Some(Color::rgb(255, 255, 255)));
        assert_eq!(c("rgb(from red r g b / 50%)"), Some(Color { r: 255, g: 0, b: 0, a: 128 }));
        assert_eq!(c("light-dark(#fff, #000)"), Some(Color::WHITE));
        assert_eq!(c("rgb(0 0 0 / calc(1 / 2))"), Some(Color { r: 0, g: 0, b: 0, a: 128 }));
        assert_eq!(c("CanvasText"), Some(Color::BLACK));
        assert_eq!(c("#12"), None);
        assert_eq!(c("notacolor"), None);
        // Tabella ordinata (ricerca binaria).
        assert_eq!(named_color("yellowgreen"), Some(Color::rgb(0x9a, 0xcd, 0x32)));
        assert_eq!(named_color("aliceblue"), Some(Color::rgb(0xf0, 0xf8, 0xff)));
    }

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
