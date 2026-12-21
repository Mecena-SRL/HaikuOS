//! Valori CSS: colori (CSS Color 4: nomi, esadecimali, rgb/hsl), lunghezze con `calc()` lineare.

use super::syntax::{Cv, Tok};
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

/// Lunghezza calcolata come combinazione lineare: `px + pct% · base`.
/// Copre i casi tipici di `calc()` (`calc(100% - 2em)`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Lp {
    pub px: f32,
    pub pct: f32,
}

impl Lp {
    pub const ZERO: Lp = Lp { px: 0.0, pct: 0.0 };

    pub const fn px(v: f32) -> Lp {
        Lp { px: v, pct: 0.0 }
    }

    pub fn resolve(&self, base: f32) -> f32 {
        self.px + self.pct * base / 100.0
    }
}

/// Contesto per risolvere le unità relative.
#[derive(Debug, Clone, Copy)]
pub struct UnitCtx {
    pub font_size: f32,
    pub root_font_size: f32,
    pub vw: f32,
    pub vh: f32,
}

pub fn unit_to_px(v: f32, unit: &str, ctx: &UnitCtx) -> Option<f32> {
    Some(match unit.to_ascii_lowercase().as_str() {
        "px" => v,
        "em" => v * ctx.font_size,
        "rem" => v * ctx.root_font_size,
        // ex e ch: approssimati come mezza em (font senza metriche dedicate).
        "ex" | "ch" => v * ctx.font_size * 0.5,
        "pt" => v * 96.0 / 72.0,
        "pc" => v * 16.0,
        "in" => v * 96.0,
        "cm" => v * 96.0 / 2.54,
        "mm" => v * 96.0 / 25.4,
        "q" => v * 96.0 / 101.6,
        "vw" => v * ctx.vw / 100.0,
        "vh" => v * ctx.vh / 100.0,
        "vmin" => v * ctx.vw.min(ctx.vh) / 100.0,
        "vmax" => v * ctx.vw.max(ctx.vh) / 100.0,
        _ => return None,
    })
}

/// Lunghezza o percentuale singola (`0` senza unità ammesso), anche `calc()`.
pub fn parse_lp(cv: &Cv, ctx: &UnitCtx) -> Option<Lp> {
    match cv {
        Cv::Tok(Tok::Dimension(v, u)) => unit_to_px(*v, u, ctx).map(Lp::px),
        Cv::Tok(Tok::Percentage(p)) => Some(Lp { px: 0.0, pct: *p }),
        Cv::Tok(Tok::Number(v, _)) if *v == 0.0 => Some(Lp::ZERO),
        Cv::Func(f, args) if matches!(f.as_str(), "calc" | "-webkit-calc") => match calc(args, ctx)? {
            CalcVal::Len(l) => Some(l),
            CalcVal::Num(n) if n == 0.0 => Some(Lp::ZERO),
            _ => None,
        },
        Cv::Func(f, args) if matches!(f.as_str(), "min" | "max" | "clamp") => {
            // Senza base percentuale nota si confrontano solo valori in px.
            let vals: Vec<Lp> = split_commas(args).iter().filter_map(|a| parse_lp_list(a, ctx)).collect();
            if vals.iter().any(|v| v.pct != 0.0) || vals.is_empty() {
                return vals.first().copied();
            }
            let px: Vec<f32> = vals.iter().map(|v| v.px).collect();
            let r = match f.as_str() {
                "min" => px.iter().cloned().fold(f32::INFINITY, f32::min),
                "max" => px.iter().cloned().fold(f32::NEG_INFINITY, f32::max),
                _ if px.len() == 3 => px[1].max(px[0]).min(px[2]),
                _ => return None,
            };
            Some(Lp::px(r))
        }
        _ => None,
    }
}

fn parse_lp_list(v: &[Cv], ctx: &UnitCtx) -> Option<Lp> {
    let items: Vec<&Cv> = v.iter().filter(|c| **c != Cv::Tok(Tok::Ws)).collect();
    if items.len() == 1 {
        parse_lp(items[0], ctx)
    } else {
        match calc(v, ctx)? {
            CalcVal::Len(l) => Some(l),
            _ => None,
        }
    }
}

pub fn split_commas(v: &[Cv]) -> Vec<&[Cv]> {
    v.split(|c| *c == Cv::Tok(Tok::Comma)).collect()
}

#[derive(Debug, Clone, Copy)]
enum CalcVal {
    Num(f32),
    Len(Lp),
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
            (CalcVal::Len(a), CalcVal::Len(b)) => CalcVal::Len(Lp { px: a.px + sign * b.px, pct: a.pct + sign * b.pct }),
            (CalcVal::Len(a), CalcVal::Num(b)) | (CalcVal::Num(b), CalcVal::Len(a)) if b == 0.0 => CalcVal::Len(a),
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
            ('*', CalcVal::Len(l), CalcVal::Num(n)) | ('*', CalcVal::Num(n), CalcVal::Len(l)) => {
                CalcVal::Len(Lp { px: l.px * n, pct: l.pct * n })
            }
            ('/', CalcVal::Num(a), CalcVal::Num(b)) if b != 0.0 => CalcVal::Num(a / b),
            ('/', CalcVal::Len(l), CalcVal::Num(n)) if n != 0.0 => CalcVal::Len(Lp { px: l.px / n, pct: l.pct / n }),
            _ => return None,
        };
    }
}

fn calc_atom(it: &[&Cv], p: &mut usize, ctx: &UnitCtx) -> Option<CalcVal> {
    let cv = *it.get(*p)?;
    *p += 1;
    match cv {
        Cv::Tok(Tok::Number(n, _)) => Some(CalcVal::Num(*n)),
        Cv::Block('(', inner) | Cv::Func(_, inner) => calc(inner, ctx),
        other => parse_lp(other, ctx).map(CalcVal::Len),
    }
}

// --- Colori --------------------------------------------------------------------------------------

pub fn parse_color(v: &[Cv], current: Color) -> Option<Color> {
    let items: Vec<&Cv> = v.iter().filter(|c| **c != Cv::Tok(Tok::Ws)).collect();
    if items.len() != 1 {
        return None;
    }
    match items[0] {
        Cv::Tok(Tok::Ident(n)) => {
            let n = n.to_ascii_lowercase();
            if n == "currentcolor" {
                return Some(current);
            }
            if n == "transparent" {
                return Some(Color::TRANSPARENT);
            }
            named_color(&n)
        }
        Cv::Tok(Tok::Hash(h, _)) => parse_hex(h),
        Cv::Func(f, args) => match f.as_str() {
            "rgb" | "rgba" => parse_rgb(args),
            "hsl" | "hsla" => parse_hsl(args),
            "oklch" | "oklab" => parse_oklab(args, f == "oklch"),
            "color-mix" => color_mix(args, current),
            _ => None,
        },
        _ => None,
    }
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

/// Argomenti numerici di rgb()/hsl(), con o senza virgole e con `/ alfa`.
fn color_args(args: &[Cv]) -> Option<Vec<Cv>> {
    let mut out = Vec::new();
    for a in args {
        match a {
            Cv::Tok(Tok::Ws | Tok::Comma) | Cv::Tok(Tok::Delim('/')) => {}
            Cv::Tok(Tok::Number(..) | Tok::Percentage(_) | Tok::Dimension(..)) => out.push(a.clone()),
            Cv::Tok(Tok::Ident(i)) if i.eq_ignore_ascii_case("none") => out.push(Cv::Tok(Tok::Number(0.0, true))),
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

    const CTX: UnitCtx = UnitCtx { font_size: 20.0, root_font_size: 16.0, vw: 800.0, vh: 600.0 };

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
        assert_eq!(l("25%"), Some(Lp { px: 0.0, pct: 25.0 }));
        assert_eq!(l("0"), Some(Lp::ZERO));
        assert_eq!(l("5"), None);
        assert_eq!(l("calc(100% - 20px)"), Some(Lp { px: -20.0, pct: 100.0 }));
        assert_eq!(l("calc((100% - 2em) / 2)"), Some(Lp { px: -20.0, pct: 50.0 }));
        assert_eq!(l("calc(3 * 10px + 1em)"), Some(Lp::px(50.0)));
        assert_eq!(l("calc(10px * 10px)"), None);
        assert_eq!(l("min(10px, 2em)"), Some(Lp::px(10.0)));
        assert_eq!(l("clamp(10px, 50px, 30px)"), Some(Lp::px(30.0)));
        assert_eq!(Lp { px: -20.0, pct: 100.0 }.resolve(500.0), 480.0);
    }
}
