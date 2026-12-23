//! CSS Grid: tipi e lettura di `grid-template-*`, `grid-auto-*`, `grid-column/row`, `grid-area`.
//! Linee con nome (`[a]`) e aree con nome (`grid-template-areas`).

use super::syntax::{Cv, Tok};
use super::values::{parse_lp, parse_num, split_commas, Lp, UnitCtx};
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Bound {
    Auto,
    Min,
    Max,
    Lp(Lp),
    Fr(f32),
    /// `fit-content(x)` (solo come massimo).
    Fit(Lp),
}

/// Traccia: dimensione minima e massima (`minmax`). `auto` = (Auto, Auto); `1fr` = (Auto, Fr).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Track {
    pub min: Bound,
    pub max: Bound,
}

impl Track {
    pub const AUTO: Track = Track { min: Bound::Auto, max: Bound::Auto };
}

#[derive(Debug, Clone, PartialEq)]
pub enum TrackSpec {
    One(Track),
    /// Nomi della linea prima della traccia che segue.
    Names(Vec<String>),
    /// `repeat(n, ...)` con `n` fisso, oppure `auto-fill`/`auto-fit` (`n` = None).
    Repeat { n: Option<u32>, fit: bool, tracks: Vec<TrackSpec> },
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum GridLine {
    #[default]
    Auto,
    /// Linea numerata (1 = prima; negativa dalla fine).
    Line(i32),
    Span(u32),
    Name(String),
    /// `foo 2`: la seconda linea con quel nome.
    Nth(String, i32),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct GridStyle {
    pub cols: Vec<TrackSpec>,
    pub rows: Vec<TrackSpec>,
    pub areas: Vec<Vec<String>>,
    pub auto_cols: Vec<Track>,
    pub auto_rows: Vec<Track>,
    pub flow_column: bool,
    pub dense: bool,
}

fn items(v: &[Cv]) -> Vec<&Cv> {
    v.iter().filter(|c| **c != Cv::Tok(Tok::Ws)).collect()
}

fn bound(c: &Cv, ctx: &UnitCtx) -> Option<Bound> {
    match c {
        Cv::Tok(Tok::Dimension(f, u)) if u.eq_ignore_ascii_case("fr") => Some(Bound::Fr(*f)),
        Cv::Tok(Tok::Ident(i)) => match i.to_ascii_lowercase().as_str() {
            "auto" => Some(Bound::Auto),
            "min-content" => Some(Bound::Min),
            "max-content" => Some(Bound::Max),
            _ => None,
        },
        c => parse_lp(c, ctx).map(Bound::Lp),
    }
}

fn track(c: &Cv, ctx: &UnitCtx) -> Option<Track> {
    match c {
        Cv::Func(f, args) if f.eq_ignore_ascii_case("minmax") => {
            let parts = split_commas(args);
            let (a, b) = (items(parts.first()?), items(parts.get(1)?));
            let min = match bound(a.first()?, ctx)? {
                Bound::Fr(_) => Bound::Auto,
                m => m,
            };
            Some(Track { min, max: bound(b.first()?, ctx)? })
        }
        Cv::Func(f, args) if f.eq_ignore_ascii_case("fit-content") => {
            let a = items(args);
            Some(Track { min: Bound::Auto, max: Bound::Fit(parse_lp(a.first()?, ctx)?) })
        }
        c => match bound(c, ctx)? {
            Bound::Fr(f) => Some(Track { min: Bound::Auto, max: Bound::Fr(f) }),
            Bound::Auto => Some(Track::AUTO),
            b => Some(Track { min: b, max: b }),
        },
    }
}

/// Lista di tracce (`grid-template-columns`). `None` = non valida; `none` = vuota.
pub fn parse_tracks(v: &[Cv], ctx: &UnitCtx) -> Option<Vec<TrackSpec>> {
    let mut out = Vec::new();
    for c in items(v) {
        match c {
            Cv::Block('[', n) => out.push(TrackSpec::Names(n.iter().filter_map(|c| match c { Cv::Tok(Tok::Ident(i)) => Some(i.clone()), _ => None }).collect())),
            Cv::Tok(Tok::Ident(i)) if i.eq_ignore_ascii_case("none") || i.eq_ignore_ascii_case("subgrid") => return Some(out),
            Cv::Func(f, args) if f.eq_ignore_ascii_case("repeat") => {
                let comma = args.iter().position(|c| *c == Cv::Tok(Tok::Comma))?;
                let (n, fit) = match items(&args[..comma]).first()? {
                    Cv::Tok(Tok::Ident(i)) if i.eq_ignore_ascii_case("auto-fill") => (None, false),
                    Cv::Tok(Tok::Ident(i)) if i.eq_ignore_ascii_case("auto-fit") => (None, true),
                    c => (Some(parse_num(c, ctx).filter(|n| (1.0..=1000.0).contains(n))? as u32), false),
                };
                let tracks = parse_tracks(&args[comma + 1..], ctx)?;
                if !tracks.iter().any(|t| matches!(t, TrackSpec::One(_))) {
                    return None;
                }
                out.push(TrackSpec::Repeat { n, fit, tracks });
            }
            c => out.push(TrackSpec::One(track(c, ctx)?)),
        }
    }
    Some(out)
}

pub fn parse_auto_tracks(v: &[Cv], ctx: &UnitCtx) -> Option<Vec<Track>> {
    let t: Option<Vec<Track>> = items(v).into_iter().map(|c| track(c, ctx)).collect();
    t.filter(|t| !t.is_empty())
}

/// Le caselle di una riga di `grid-template-areas`; il punto che le separa può stare attaccato a un nome.
fn cells(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    for mut w in s.split_ascii_whitespace() {
        while !w.is_empty() {
            let dots = w.starts_with('.');
            let (cell, rest) = w.split_at(w.find(|c| (c == '.') != dots).unwrap_or(w.len()));
            out.push(String::from(if dots { "." } else { cell }));
            w = rest;
        }
    }
    out
}

/// `grid-template-areas`: una stringa per riga, parole separate da spazi, `.` = vuota.
pub fn parse_areas(v: &[Cv]) -> Option<Vec<Vec<String>>> {
    let mut rows = Vec::new();
    for c in items(v) {
        match c {
            Cv::Tok(Tok::Str(s)) => rows.push(cells(s)),
            Cv::Tok(Tok::Ident(i)) if i.eq_ignore_ascii_case("none") => return Some(Vec::new()),
            _ => return None,
        }
    }
    let w = rows.first().map_or(0, |r: &Vec<String>| r.len());
    if rows.iter().any(|r| r.len() != w) {
        return None;
    }
    Some(rows)
}

/// Un lato di `grid-column`/`grid-row`: `auto`, `3`, `-1`, `span 2`, nome.
pub fn parse_line(v: &[Cv]) -> Option<GridLine> {
    let it = items(v);
    match it.as_slice() {
        [Cv::Tok(Tok::Ident(i))] if i.eq_ignore_ascii_case("auto") => Some(GridLine::Auto),
        [Cv::Tok(Tok::Ident(i)), Cv::Tok(Tok::Number(n, _))] if i.eq_ignore_ascii_case("span") && *n >= 1.0 => Some(GridLine::Span(*n as u32)),
        [Cv::Tok(Tok::Number(n, _)), Cv::Tok(Tok::Ident(i))] if i.eq_ignore_ascii_case("span") && *n >= 1.0 => Some(GridLine::Span(*n as u32)),
        [Cv::Tok(Tok::Number(n, _))] if *n != 0.0 => Some(GridLine::Line(*n as i32)),
        // `calc(var(--n) + 1)`, già sostituito.
        [c @ Cv::Func(..)] => parse_num(c, &UnitCtx { font_size: 16.0, root_font_size: 16.0, vw: 0.0, vh: 0.0, room: (0.0, 0.0) }).filter(|n| *n != 0.0).map(|n| GridLine::Line(n as i32)),
        [Cv::Tok(Tok::Ident(i))] => Some(GridLine::Name(i.clone())),
        [Cv::Tok(Tok::Ident(i)), Cv::Tok(Tok::Number(n, _))] | [Cv::Tok(Tok::Number(n, _)), Cv::Tok(Tok::Ident(i))] if *n != 0.0 => Some(GridLine::Nth(i.clone(), *n as i32)),
        _ => None,
    }
}
