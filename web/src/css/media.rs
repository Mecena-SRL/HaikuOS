//! Condizioni di `@media`, `@supports` e `@container` (Media Queries 4, Conditional Rules 3).

use super::props::Probe;
use super::syntax::{Cv, Declaration, Tok};
use super::values::{parse_lp, parse_num, split_commas, UnitCtx};
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    pub width: f32,
    pub height: f32,
}

/// Espressione con `not`, `and`, `or` e parentesi; `leaf` dà la verità delle foglie (`None` = non è
/// una foglia: si guarda dentro la parentesi).
fn condition(v: &[&Cv], leaf: &dyn Fn(&Cv) -> Option<bool>) -> Option<bool> {
    let term = |c: &Cv| -> Option<bool> {
        leaf(c).or_else(|| match c {
            Cv::Block('(', inner) => condition(&strip(inner), leaf),
            _ => None,
        })
    };
    let word = |c: &Cv, w: &str| matches!(c, Cv::Tok(Tok::Ident(i)) if i.eq_ignore_ascii_case(w));
    if v.first().is_some_and(|c| word(c, "not")) {
        return condition(&v[1..], leaf).map(|b| !b);
    }
    let mut acc = term(v.first()?)?;
    let mut i = 1;
    while i + 1 < v.len() {
        // `and not (…)`: ammesso anche se la specifica vuole le parentesi.
        let neg = word(v[i + 1], "not");
        let t = term(v.get(i + 1 + neg as usize)?)? != neg;
        acc = if word(v[i], "and") { acc && t } else if word(v[i], "or") { acc || t } else { return None };
        i += 2 + neg as usize;
    }
    (i == v.len()).then_some(acc)
}

fn strip(v: &[Cv]) -> Vec<&Cv> {
    v.iter().filter(|c| **c != Cv::Tok(Tok::Ws)).collect()
}

/// Valuta una lista di media query. Sconosciuto = falso.
pub fn media_matches(prelude: &[Cv], vp: Viewport) -> bool {
    strip(prelude).is_empty() || split_commas(prelude).iter().any(|q| media_query(&strip(q), vp))
}

fn media_query(mut v: &[&Cv], vp: Viewport) -> bool {
    let ident = |c: Option<&&Cv>| match c {
        Some(Cv::Tok(Tok::Ident(i))) => i.to_ascii_lowercase(),
        _ => String::new(),
    };
    let leaf = |c: &Cv| feature(c, vp);
    let first = ident(v.first());
    let negate = first == "not" && !ident(v.get(1)).is_empty();
    if negate || first == "only" {
        v = &v[1..];
    }
    let kind = ident(v.first());
    let ok = if kind.is_empty() || kind == "not" {
        condition(v, &leaf).unwrap_or(false)
    } else {
        // Tipo, poi `and` e le condizioni.
        matches!(kind.as_str(), "all" | "screen") && (v.len() == 1 || (ident(v.get(1)) == "and" && condition(&v[2..], &leaf).unwrap_or(false)))
    };
    ok != negate
}

/// `(min-width: 600px)`, `(400px <= width < 700px)`, `(hover)`: `None` se la parentesi contiene altro.
fn feature(c: &Cv, vp: Viewport) -> Option<bool> {
    let Cv::Block('(', inner) = c else { return Some(false) };
    let v = strip(inner);
    if matches!(v.first()?, Cv::Block('(', _)) || matches!(v.first(), Some(Cv::Tok(Tok::Ident(i))) if i.eq_ignore_ascii_case("not") && v.len() > 1) {
        return None;
    }
    let ctx = UnitCtx { font_size: 16.0, root_font_size: 16.0, vw: vp.width, vh: vp.height, room: (vp.width, vp.height) };
    let ratio = vp.width / vp.height.max(1.0);
    // Valore come numero: lunghezza, rapporto `16/9`, risoluzione.
    let num = |v: &[&Cv]| -> Option<f32> {
        match v {
            [a, Cv::Tok(Tok::Delim('/')), b] => Some(parse_num(a, &ctx)? / parse_num(b, &ctx)?),
            [Cv::Tok(Tok::Dimension(n, u))] if matches!(u.as_str(), "dppx" | "x") => Some(*n),
            [Cv::Tok(Tok::Dimension(n, u))] if u == "dpi" => Some(n / 96.0),
            [a] => parse_num(a, &ctx).or_else(|| parse_lp(a, &ctx).map(|l| l.px)),
            _ => None,
        }
    };
    // Grandezza attuale di una caratteristica a intervallo.
    let actual = |n: &str| -> Option<f32> {
        Some(match n {
            "width" | "device-width" | "inline-size" => vp.width,
            "height" | "device-height" | "block-size" => vp.height,
            "aspect-ratio" | "device-aspect-ratio" => ratio,
            "resolution" | "device-pixel-ratio" => 1.0,
            "color" => 8.0,
            "color-index" | "monochrome" | "grid" => 0.0,
            _ => return None,
        })
    };
    let name = |c: &Cv| match c {
        Cv::Tok(Tok::Ident(i)) => {
            let l = i.to_ascii_lowercase();
            Some(l.strip_prefix("-webkit-").map(String::from).unwrap_or(l))
        }
        _ => None,
    };
    if let (Some(n), Some(Cv::Tok(Tok::Colon))) = (name(v[0]), v.get(1)) {
        let val = &v[2..];
        for (pre, sign) in [("min-", 1.0), ("max-", -1.0)] {
            if let Some(a) = n.strip_prefix(pre).and_then(actual) {
                return Some(num(val).is_some_and(|x| (a - x) * sign >= -0.001));
            }
        }
        if let Some(a) = actual(&n) {
            return Some(num(val).is_some_and(|x| (a - x).abs() < 0.001));
        }
        let w = val.first().and_then(|c| name(c)).unwrap_or_default();
        return Some(match n.as_str() {
            "orientation" => (w == "landscape") == (vp.width >= vp.height),
            "prefers-color-scheme" => w == "light",
            "prefers-reduced-motion" | "prefers-contrast" | "prefers-reduced-transparency" | "prefers-reduced-data" => w == "no-preference",
            "hover" | "any-hover" => w == "hover",
            "pointer" | "any-pointer" => w == "fine",
            "display-mode" => w == "browser",
            "scripting" => w == "enabled",
            "update" => w == "fast",
            "color-gamut" => w == "srgb",
            "forced-colors" | "inverted-colors" => w == "none",
            "overflow-block" | "overflow-inline" => w == "scroll",
            "dynamic-range" | "video-dynamic-range" => w == "standard",
            _ => false,
        });
    }
    if let ([_], Some(n)) = (v.as_slice(), name(v[0])) {
        return Some(actual(&n).map_or(matches!(n.as_str(), "hover" | "any-hover" | "pointer" | "any-pointer" | "scripting" | "update"), |a| a != 0.0));
    }
    // Intervalli: lati separati da `<`, `<=`, `>`, `>=`, `=`.
    let mut sides: Vec<Vec<&Cv>> = alloc::vec![Vec::new()];
    let mut ops: Vec<(char, bool)> = Vec::new();
    for c in v {
        match c {
            Cv::Tok(Tok::Delim(o @ ('<' | '>'))) => {
                ops.push((*o, false));
                sides.push(Vec::new());
            }
            Cv::Tok(Tok::Delim('=')) => match ops.last_mut().filter(|_| sides.last().is_some_and(Vec::is_empty)) {
                Some(o) => o.1 = true,
                None => {
                    ops.push(('=', true));
                    sides.push(Vec::new());
                }
            },
            c => sides.last_mut()?.push(c),
        }
    }
    let vals: Option<Vec<f32>> = sides.iter().map(|s| match s.as_slice() { [c] if name(c).is_some() => actual(&name(c)?), s => num(s) }).collect();
    Some(vals.is_some_and(|x| !ops.is_empty() && ops.iter().enumerate().all(|(i, (o, eq))| match o {
        '<' => x[i] < x[i + 1] || (*eq && x[i] == x[i + 1]),
        '>' => x[i] > x[i + 1] || (*eq && x[i] == x[i + 1]),
        _ => x[i] == x[i + 1],
    })))
}

/// `@container [nome] (condizioni)`: nome cercato e valore sulle misure date.
pub fn container_name(prelude: &[Cv]) -> Option<&str> {
    match prelude.iter().find(|c| **c != Cv::Tok(Tok::Ws)) {
        Some(Cv::Tok(Tok::Ident(n))) if !n.eq_ignore_ascii_case("not") => Some(n),
        _ => None,
    }
}

pub fn container_matches(prelude: &[Cv], size: Viewport) -> bool {
    let v = strip(prelude);
    let v = if container_name(prelude).is_some() { &v[1..] } else { &v[..] };
    condition(v, &|c| feature(c, size)).unwrap_or(false)
}

/// `@supports`: una dichiarazione vale se la sappiamo leggere davvero.
pub fn supports(prelude: &[Cv]) -> bool {
    condition(&strip(prelude), &|c| match c {
        Cv::Block('(', inner) => {
            let v = strip(inner);
            match v.as_slice() {
                [Cv::Tok(Tok::Ident(n)), Cv::Tok(Tok::Colon), ..] => {
                    let i = inner.iter().position(|c| *c == Cv::Tok(Tok::Colon))?;
                    let value: Vec<Cv> = inner[i + 1..].iter().skip_while(|c| **c == Cv::Tok(Tok::Ws)).cloned().collect();
                    Some(!value.is_empty() && Probe::default().supported(&Declaration { name: if n.starts_with("--") { n.clone() } else { n.to_ascii_lowercase() }, value, important: false }))
                }
                _ => None,
            }
        }
        Cv::Func(f, a) if f == "selector" => Some(super::selector::parse_selector_list(a).is_some()),
        Cv::Func(..) => Some(false),
        _ => None,
    })
    .unwrap_or(false)
}
