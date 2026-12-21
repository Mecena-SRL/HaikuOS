//! CSS Grid: tipi e lettura di `grid-template-*`, `grid-auto-*`, `grid-column/row`, `grid-area`.
//! Righe con nome (`[a]`) ignorate; le aree con nome (`grid-template-areas`) funzionano.

use super::syntax::{Cv, Tok};
use super::values::{parse_lp, split_commas, Lp, UnitCtx};
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Bound {
    Auto,
    Lp(Lp),
    Fr(f32),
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
    /// `repeat(n, ...)` con `n` fisso, oppure `auto-fill`/`auto-fit` (`n` = None).
    Repeat { n: Option<u32>, fit: bool, tracks: Vec<Track> },
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum GridLine {
    #[default]
    Auto,
    /// Linea numerata (1 = prima; negativa dalla fine).
    Line(i32),
    Span(u32),
    Name(String),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct GridStyle {
    pub cols: Vec<TrackSpec>,
    pub rows: Vec<TrackSpec>,
    pub areas: Vec<Vec<String>>,
    pub auto_cols: Vec<Track>,
    pub auto_rows: Vec<Track>,
    pub flow_column: bool,
}

fn items(v: &[Cv]) -> Vec<&Cv> {
    v.iter().filter(|c| **c != Cv::Tok(Tok::Ws)).collect()
}

fn bound(c: &Cv, ctx: &UnitCtx) -> Option<Bound> {
    match c {
        Cv::Tok(Tok::Dimension(f, u)) if u.eq_ignore_ascii_case("fr") => Some(Bound::Fr(*f)),
        Cv::Tok(Tok::Ident(i)) if matches!(i.to_ascii_lowercase().as_str(), "auto" | "min-content" | "max-content") => Some(Bound::Auto),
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
            Some(Track { min: Bound::Auto, max: Bound::Lp(parse_lp(a.first()?, ctx)?) })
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
            Cv::Block('[', _) => {}
            Cv::Tok(Tok::Ident(i)) if i.eq_ignore_ascii_case("none") => return Some(out),
            Cv::Func(f, args) if f.eq_ignore_ascii_case("repeat") => {
                let parts = split_commas(args);
                let head = items(parts.first()?);
                let (n, fit) = match head.first()? {
                    Cv::Tok(Tok::Number(n, _)) if *n >= 1.0 => (Some(*n as u32), false),
                    Cv::Tok(Tok::Ident(i)) if i.eq_ignore_ascii_case("auto-fill") => (None, false),
                    Cv::Tok(Tok::Ident(i)) if i.eq_ignore_ascii_case("auto-fit") => (None, true),
                    _ => return None,
                };
                let mut tracks = Vec::new();
                for c in items(parts.get(1)?) {
                    if !matches!(c, Cv::Block('[', _)) {
                        tracks.push(track(c, ctx)?);
                    }
                }
                if tracks.is_empty() {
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

/// `grid-template-areas`: una stringa per riga, parole separate da spazi, `.` = vuota.
pub fn parse_areas(v: &[Cv]) -> Option<Vec<Vec<String>>> {
    let mut rows = Vec::new();
    for c in items(v) {
        match c {
            Cv::Tok(Tok::Str(s)) => rows.push(s.split_ascii_whitespace().map(String::from).collect::<Vec<_>>()),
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
        [Cv::Tok(Tok::Ident(i))] => Some(GridLine::Name(i.clone())),
        _ => None,
    }
}
