//! CSS Grid 1: tracce (`fr`, `minmax()`, `fit-content()`, `repeat()`), linee e aree con nome,
//! collocazione automatica per righe o per colonne (`dense`), allineamenti. Manca `subgrid`.

use super::flex::{share, spread, Unit, TURNS};
use super::flow::{len, mar, Cx, Frag, Layout, Oof, Out, Space, FREE};
use crate::css::cascade::{Align, ComputedStyle, Justify, Position, Size};
use crate::css::grid::{Bound, GridLine, Track, TrackSpec};
use crate::dom::NodeId;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

/// Limite di linee ed estensioni: una pagina non può chiedere una griglia enorme.
const MOST: usize = 1000;

/// Elemento collocato: prima traccia ed estensione, per colonne e per righe.
struct Cell {
    u: Unit,
    at: [usize; 2],
    n: [usize; 2],
}

/// Traccia da misurare: `base` è la misura, `limit` fin dove può crescere.
#[derive(Clone, Copy)]
struct T {
    min: Bound,
    max: Bound,
    base: f32,
    limit: f32,
    /// Traccia di `auto-fit` rimasta vuota: né misura né spazio attorno.
    closed: bool,
}

impl T {
    fn new(t: Track, avail: f32) -> T {
        let fix = |b: Bound| match b {
            Bound::Lp(l) if l.relative() && avail == FREE => Bound::Auto,
            b => b,
        };
        let (min, max) = (fix(t.min), fix(t.max));
        let base = if let Bound::Lp(l) = min { l.resolve(avail).max(0.0) } else { 0.0 };
        T { min, max, base, limit: if let Bound::Lp(l) = max { l.resolve(avail).max(base) } else { f32::INFINITY }, closed: false }
    }

    fn fr(&self) -> Option<f32> {
        if let Bound::Fr(f) = self.max { Some(f) } else { None }
    }
}

/// Quanto chiede un elemento alle tracce che copre: minimo, contenuto stretto, contenuto largo.
struct Need {
    a: usize,
    n: usize,
    min: f32,
    lo: f32,
    hi: f32,
    /// Minimo quando copre più tracce di cui una flessibile.
    thin: f32,
}

/// Spazio in cui si misurano le tracce.
#[derive(Clone, Copy)]
enum Room {
    Px(f32),
    Min,
    Max,
}

/// Tracce esplicite di un asse, con i nomi delle linee.
#[derive(Default)]
struct Axis {
    tracks: Vec<Track>,
    names: Vec<(usize, String)>,
    fit: (usize, usize),
}

impl Axis {
    fn new(specs: &[TrackSpec], avail: f32, gap: f32) -> Axis {
        let size = |t: &TrackSpec| match t {
            TrackSpec::One(Track { max: Bound::Lp(l), .. } | Track { min: Bound::Lp(l), .. }) => l.resolve(avail) + gap,
            _ => 0.0,
        };
        // Spazio preso dalle tracce fuori da `repeat(auto-fill, …)`.
        let rest: f32 = specs.iter().map(|s| match s {
            TrackSpec::Repeat { n: Some(n), tracks, .. } => *n as f32 * tracks.iter().map(size).sum::<f32>(),
            TrackSpec::Repeat { .. } => 0.0,
            s => size(s),
        }).sum();
        let mut a = Axis::default();
        for s in specs {
            let one = core::slice::from_ref(s);
            let (count, tracks) = match s {
                TrackSpec::Repeat { n: Some(n), tracks, .. } => (*n as usize, &tracks[..]),
                TrackSpec::Repeat { tracks, .. } => {
                    let unit: f32 = tracks.iter().map(size).sum();
                    (if avail == FREE || unit <= 0.0 { 1 } else { (((avail + gap - rest) / unit + 0.001) as usize).max(1) }, &tracks[..])
                }
                _ => (1, one),
            };
            let from = a.tracks.len();
            for _ in 0..count {
                if a.tracks.len() >= MOST {
                    break;
                }
                for t in tracks {
                    match t {
                        TrackSpec::One(t) => a.tracks.push(*t),
                        TrackSpec::Names(v) => a.names.extend(v.iter().take((MOST * 10).saturating_sub(a.names.len())).map(|x| (a.tracks.len(), x.clone()))),
                        TrackSpec::Repeat { .. } => {}
                    }
                }
            }
            if matches!(s, TrackSpec::Repeat { n: None, fit: true, .. }) {
                a.fit = (from, a.tracks.len());
            }
        }
        a
    }

    /// Linea (da 0) di un lato di `grid-column` o `grid-row`; `area` dà gli estremi di un'area,
    /// `count` sono le tracce esplicite.
    fn line(&self, g: &GridLine, end: bool, count: usize, area: &dyn Fn(&str) -> Option<(usize, usize)>) -> Option<usize> {
        let find = |ok: &dyn Fn(&str) -> bool| self.names.iter().find(|n| ok(&n.1)).map(|n| n.0);
        let l = match g {
            GridLine::Line(l) if *l > 0 => *l as usize - 1,
            GridLine::Line(l) => (count as i32 + 1).saturating_add(*l).max(0) as usize,
            GridLine::Name(nm) => {
                let side = if end { "-end" } else { "-start" };
                area(nm).map(|a| if end { a.1 } else { a.0 })
                    .or_else(|| find(&|x| x.strip_suffix(side) == Some(nm)))
                    .or_else(|| find(&|x| x == nm))
                    .or_else(|| area(nm.strip_suffix("-start")?).map(|a| a.0))
                    .or_else(|| area(nm.strip_suffix("-end")?).map(|a| a.1))
                    // Un nome che non esiste vale per la prima linea implicita.
                    .unwrap_or(count + 1)
            }
            GridLine::Nth(nm, k) => {
                let v: Vec<usize> = self.names.iter().filter(|n| n.1 == *nm).map(|n| n.0).collect();
                let i = if *k > 0 { Some(*k as usize - 1) } else { v.len().checked_sub(k.unsigned_abs() as usize) };
                i.and_then(|i| v.get(i)).copied().unwrap_or(count + 1)
            }
            _ => return None,
        };
        Some(l.min(MOST))
    }
}

/// Inizio (`None` = automatico) ed estensione su un asse.
fn range(a: Option<usize>, b: Option<usize>, ga: &GridLine, gb: &GridLine) -> (Option<usize>, usize) {
    let span = |g: &GridLine| if let GridLine::Span(k) = g { (*k as usize).clamp(1, MOST) } else { 1 };
    match (a, b) {
        (Some(a), Some(b)) => (Some(a.min(b)), a.abs_diff(b).max(1)),
        (Some(a), None) => (Some(a), span(gb)),
        (None, Some(b)) => (Some(b.saturating_sub(span(ga))), span(ga).min(b.max(1))),
        (None, None) => (None, span(ga).max(span(gb))),
    }
}

/// Caselle occupate, per riga (o per colonna se si riempie in verticale).
#[derive(Default)]
struct Map(Vec<Vec<bool>>);

impl Map {
    fn free(&self, a: usize, b: usize, na: usize, nb: usize) -> bool {
        (a..a + na).all(|i| self.0.get(i).map_or(true, |r| (b..b + nb).all(|j| !r.get(j).copied().unwrap_or(false))))
    }

    fn mark(&mut self, a: usize, b: usize, na: usize, nb: usize) {
        if self.0.len() < a + na {
            self.0.resize(a + na, Vec::new());
        }
        for r in &mut self.0[a..a + na] {
            if r.len() < b + nb {
                r.resize(b + nb, false);
            }
            r[b..b + nb].fill(true);
        }
    }
}

fn gaps(t: &[T], gap: f32) -> f32 {
    gap * t.iter().filter(|x| !x.closed).count().saturating_sub(1) as f32
}

fn total(t: &[T], gap: f32) -> f32 {
    t.iter().map(|x| x.base).sum::<f32>() + gaps(t, gap)
}

/// Allarga le basi delle tracce scelte finché un elemento di misura `need` ci sta (§11.5.1): prima
/// fino ai loro limiti, poi oltre; `fr`: in proporzione ai fattori flessibili.
fn extend(t: &mut [T], need: f32, gap: f32, fr: bool, pick: impl Fn(&T) -> bool) {
    let mut extra = need - total(t, gap);
    let idx: Vec<usize> = (0..t.len()).filter(|&i| pick(&t[i])).collect();
    if extra <= 0.0 || idx.is_empty() {
        return;
    }
    let sum: f32 = if fr { idx.iter().filter_map(|&i| t[i].fr()).sum() } else { 0.0 };
    if sum > 0.0 {
        for i in idx {
            t[i].base += extra * t[i].fr().unwrap_or(0.0) / sum;
        }
    } else {
        for _ in 0..TURNS {
            let open: Vec<usize> = idx.iter().copied().filter(|&i| t[i].base + 0.001 < t[i].limit).collect();
            if open.is_empty() || extra <= 0.001 {
                break;
            }
            let part = extra / open.len() as f32;
            for i in open {
                let d = part.min(t[i].limit - t[i].base);
                t[i].base += d;
                extra -= d;
            }
        }
        if extra > 0.001 {
            let soft: Vec<usize> = idx.iter().copied().filter(|&i| !matches!(t[i].max, Bound::Lp(_))).collect();
            let all = if soft.is_empty() { idx } else { soft };
            all.iter().for_each(|&i| t[i].base += extra / all.len() as f32);
        }
    }
    t.iter_mut().for_each(|x| x.limit = x.limit.max(x.base));
}

/// Come `extend`, per i limiti di crescita.
fn widen(t: &mut [T], need: f32, gap: f32, pick: impl Fn(&T) -> bool) {
    let n = t.iter().filter(|x| pick(x)).count();
    if n == 0 {
        return;
    }
    let now = |x: &T| if x.limit.is_finite() { x.limit } else { x.base };
    let part = (need - gaps(t, gap) - t.iter().map(now).sum::<f32>()).max(0.0) / n as f32;
    for x in t.iter_mut().filter(|x| pick(x)) {
        x.limit = now(x) + part;
    }
}

/// Misura di `1fr` con cui le tracce riempiono `space` (§11.7.1).
fn unit(t: &[T], space: f32) -> f32 {
    let mut rigid = alloc::vec![false; t.len()];
    for turn in 1.. {
        let (mut left, mut sum) = (space, 0.0);
        for (x, r) in t.iter().zip(&rigid) {
            match x.fr() {
                Some(f) if !r => sum += f,
                _ => left -= x.base,
            }
        }
        let u = (left / f32::max(sum, 1.0)).max(0.0);
        let mut again = false;
        for (x, r) in t.iter().zip(rigid.iter_mut()) {
            if !*r && x.fr().is_some_and(|f| f * u < x.base - 0.001) {
                (*r, again) = (true, true);
            }
        }
        if !again || turn == TURNS {
            return u;
        }
    }
    0.0
}

/// Misura le tracce di un asse (§11.3-11.8). `stretch`: quelle `auto` si dividono lo spazio che resta.
fn size(t: &mut [T], needs: &[Need], room: Room, gap: f32, stretch: bool) {
    let mut order: Vec<&Need> = needs.iter().collect();
    order.sort_by_key(|i| i.n);
    for fr in [false, true] {
        for i in &order {
            let part = &mut t[i.a..i.a + i.n];
            if part.iter().any(|x| x.fr().is_some()) != fr {
                continue;
            }
            let on = |x: &T| (!fr || x.fr().is_some()) && !x.closed;
            extend(part, if fr && i.n > 1 { i.thin } else { i.min }, gap, fr, |x| on(x) && !matches!(x.min, Bound::Lp(_)));
            extend(part, i.lo, gap, fr, |x| on(x) && matches!(x.min, Bound::Min | Bound::Max));
            extend(part, i.hi, gap, fr, |x| on(x) && matches!(x.min, Bound::Max));
            if !fr {
                widen(part, i.lo, gap, |x| !matches!(x.max, Bound::Lp(_)) && !x.closed);
                widen(part, i.hi, gap, |x| matches!(x.max, Bound::Auto | Bound::Max | Bound::Fit(_)) && !x.closed);
            }
        }
    }
    for x in t.iter_mut() {
        if x.limit.is_infinite() {
            x.limit = x.base;
        }
        if let (Bound::Fit(l), Room::Px(w)) = (x.max, room) {
            x.limit = x.limit.min(l.resolve(w)).max(x.base);
        }
    }
    match room {
        Room::Max => t.iter_mut().for_each(|x| x.base = x.limit),
        Room::Px(w) => for _ in 0..TURNS {
            let free = w - total(t, gap);
            let n = t.iter().filter(|x| x.base + 0.001 < x.limit).count();
            if free <= 0.001 || n == 0 {
                break;
            }
            for x in t.iter_mut() {
                x.base += (free / n as f32).min(x.limit - x.base);
            }
        },
        Room::Min => {}
    }
    if t.iter().any(|x| x.fr().is_some()) {
        let u = match room {
            Room::Min => 0.0,
            Room::Px(w) => unit(t, w - gaps(t, gap)),
            Room::Max => {
                let own = t.iter().filter_map(|x| Some(x.base / x.fr()?.max(1.0))).fold(0.0, f32::max);
                needs.iter().map(|i| &t[i.a..i.a + i.n]).zip(needs).filter(|(p, _)| p.iter().any(|x| x.fr().is_some())).map(|(p, i)| unit(p, i.hi - gaps(p, gap))).fold(own, f32::max)
            }
        };
        t.iter_mut().for_each(|x| x.base = x.base.max(x.fr().unwrap_or(0.0) * u));
    }
    if let (Room::Px(w), true) = (room, stretch) {
        let free = w - total(t, gap);
        let auto = |x: &T| matches!(x.max, Bound::Auto) && !x.closed;
        let n = t.iter().filter(|x| auto(x)).count();
        if free > 0.0 && n > 0 {
            t.iter_mut().filter(|x| auto(x)).for_each(|x| x.base += free / n as f32);
        }
    }
}

/// Inizio e fine di ogni traccia, con lo spazio che avanza distribuito secondo `j`.
fn lay(t: &[T], gap: f32, from: f32, avail: f32, j: Justify) -> Vec<(f32, f32)> {
    let live = t.iter().filter(|x| !x.closed).count();
    let (at, more) = spread(j, avail - total(t, gap), live);
    let mut x = from + at;
    let mut out = Vec::with_capacity(t.len());
    let mut any = false;
    for k in t {
        if any && !k.closed {
            x += gap + more;
        }
        any |= !k.closed;
        out.push((x, x + k.base));
        x += k.base;
    }
    out
}

impl<'a> Layout<'a> {
    /// Colloca gli elementi (§8) e prepara le tracce per lo spazio `w` × `h`.
    fn place(&mut self, n: NodeId, s: &ComputedStyle, w: f32, h: f32) -> (Vec<Cell>, Vec<NodeId>, [Vec<T>; 2]) {
        let g = &s.grid;
        let ax = [Axis::new(&g.cols, w, s.column_gap.resolve(w.max(0.0))), Axis::new(&g.rows, h, s.row_gap.resolve(h.max(0.0)))];
        let count = [ax[0].tracks.len().max(g.areas.first().map_or(0, |r| r.len())), ax[1].tracks.len().max(g.areas.len())];
        let area = |nm: &str| {
            let mut a: Option<[(usize, usize); 2]> = None;
            for (r, row) in g.areas.iter().enumerate() {
                for c in (0..row.len()).filter(|&c| row[c] == nm) {
                    let b = a.get_or_insert([(c, c + 1), (r, r + 1)]);
                    *b = [(b[0].0.min(c), b[0].1.max(c + 1)), (b[1].0, r + 1)];
                }
            }
            a
        };
        let (mut units, abs) = self.units(n);
        let names = ax[0].names.len() + ax[1].names.len() + g.areas.iter().map(Vec::len).sum::<usize>();
        if self.full((names * 8).saturating_mul(units.len())) || !self.room(units.len() * 512) {
            units.clear();
        }
        // `m`: asse lungo cui si riempie; `q`: quello che cresce.
        let (m, q) = if g.flow_column { (1, 0) } else { (0, 1) };
        let mut wide = count[m].max(1);
        let want: Vec<[(Option<usize>, usize); 2]> = units.iter().map(|u| {
            let gi = &self.unit_style(u).grid_item;
            let p = [0, 1].map(|k| {
                let find = |nm: &str| area(nm).map(|a| a[k]);
                let (a, b) = (&gi[2 * k], &gi[2 * k + 1]);
                range(ax[k].line(a, false, count[k], &find), ax[k].line(b, true, count[k], &find), a, b)
            });
            wide = wide.max(p[m].0.unwrap_or(0) + p[m].1);
            p
        }).collect();
        let mut map = Map::default();
        let mut at: Vec<Option<(usize, usize)>> = want.iter().map(|p| Some((p[q].0?, p[m].0?))).collect();
        for (p, a) in want.iter().zip(&at) {
            if let Some((a, b)) = *a {
                map.mark(a, b, p[q].1, p[m].1);
            }
        }
        for (p, a) in want.iter().zip(at.iter_mut()).filter(|(p, a)| a.is_none() && p[q].0.is_some()) {
            let (r, mut c) = (p[q].0.unwrap(), 0);
            while !map.free(r, c, p[q].1, p[m].1) && !self.full(4) {
                c += 1;
            }
            map.mark(r, c, p[q].1, p[m].1);
            wide = wide.max(c + p[m].1);
            *a = Some((r, c));
        }
        let (mut r, mut c) = (0, 0);
        for (p, a) in want.iter().zip(at.iter_mut()).filter(|(_, a)| a.is_none()) {
            if g.dense {
                (r, c) = (0, 0);
            }
            if let Some(fixed) = p[m].0 {
                r += (fixed < c) as usize;
                c = fixed;
                while !map.free(r, c, p[q].1, p[m].1) && !self.full(4) {
                    r += 1;
                }
            } else {
                loop {
                    if c + p[m].1 > wide {
                        (r, c) = (r + 1, 0);
                    }
                    if map.free(r, c, p[q].1, p[m].1) || self.full(4) {
                        break;
                    }
                    c += 1;
                }
            }
            map.mark(r, c, p[q].1, p[m].1);
            *a = Some((r, c));
        }
        let cells: Vec<Cell> = units.into_iter().zip(want.iter().zip(at)).map(|(u, (p, a))| {
            let (r, c) = a.unwrap_or((0, 0));
            Cell { u, at: if m == 0 { [c, r] } else { [r, c] }, n: [p[0].1, p[1].1] }
        }).collect();
        let tracks = [0, 1].map(|k| {
            let auto = if k == 0 { &g.auto_cols } else { &g.auto_rows };
            let n = cells.iter().map(|c| c.at[k] + c.n[k]).fold(count[k], usize::max);
            let mut t: Vec<T> = (0..n).map(|i| {
                let t = ax[k].tracks.get(i).copied().unwrap_or_else(|| if auto.is_empty() { Track::AUTO } else { auto[(i - ax[k].tracks.len()) % auto.len()] });
                T::new(t, [w, h][k])
            }).collect();
            for i in ax[k].fit.0..ax[k].fit.1 {
                if !cells.iter().any(|c| c.at[k] <= i && i < c.at[k] + c.n[k]) {
                    t[i] = T { min: Bound::Lp(crate::css::values::Lp::ZERO), max: Bound::Lp(crate::css::values::Lp::ZERO), base: 0.0, limit: 0.0, closed: true };
                }
            }
            t
        });
        (cells, abs, tracks)
    }

    /// Larghezze chieste dagli elementi.
    fn col_needs(&mut self, n: NodeId, cells: &[Cell]) -> Vec<Need> {
        cells.iter().map(|c| {
            let ks = self.unit_style(&c.u);
            let (lo, hi) = self.unit_outer(n, &c.u);
            let edge = [1, 3].iter().map(|&i| ks.border(i) + ks.padding[i].px + mar(ks.margin[i], 0.0)).sum::<f32>();
            let fixed = matches!(ks.width, Size::Lp(l) if !l.relative());
            let min = match (&c.u, ks.min_width) {
                _ if fixed => lo,
                (_, Size::Auto) => if ks.clips() { edge.min(lo) } else { lo },
                (Unit::Node(k), _) => (self.width_limits(*k, ks, FREE, edge).0 + edge).min(lo),
                _ => lo,
            };
            Need { a: c.at[0], n: c.n[0], min, lo, hi, thin: if fixed || ks.min_width != Size::Auto { min } else { edge.min(lo) } }
        }).collect()
    }

    pub fn grid_widths(&mut self, n: NodeId, s: &'a ComputedStyle) -> (f32, f32) {
        let (cells, _, t) = self.place(n, s, FREE, FREE);
        let needs = self.col_needs(n, &cells);
        let gap = s.column_gap.px;
        let one = |room: Room| {
            let mut t = t[0].clone();
            size(&mut t, &needs, room, gap, false);
            total(&t, gap)
        };
        (one(Room::Min), one(Room::Max))
    }

    /// Vincoli di un elemento nella sua area.
    fn cell_cx(&mut self, u: &Unit, ks: &'a ComputedStyle, s: &ComputedStyle, w: f32, h: f32) -> Cx {
        let mut c = Cx::fit(w, h);
        let nat = matches!(u, Unit::Node(k) if self.natural(*k, ks).is_some());
        let own = ks.justify_self.unwrap_or(s.justify_items) == Align::Stretch;
        if own && ks.width == Size::Auto && ks.margin[1] != Size::Auto && ks.margin[3] != Size::Auto && (!nat || ks.justify_self.is_some()) && !(ks.aspect.is_some() && ks.height != Size::Auto) {
            let edge = [1, 3].iter().map(|&i| ks.border(i) + ks.padding[i].resolve(w)).sum::<f32>();
            let (lo, hi) = match u {
                Unit::Node(k) => self.width_limits(*k, ks, w, edge),
                _ => (0.0, f32::MAX),
            };
            c.w = (w - mar(ks.margin[1], w) - mar(ks.margin[3], w) - edge).max(0.0).min(hi).max(lo) + edge;
        }
        c
    }

    pub fn grid(&mut self, n: NodeId, s: &'a ComputedStyle, sp: &Space, out: &mut Out) {
        out.hdep = true;
        let (cells, abs, [mut cols, rows]) = self.place(n, s, sp.w, sp.h);
        let (cg, rg) = (s.column_gap.resolve(sp.w), s.row_gap.resolve(sp.h.max(0.0)));
        let needs = self.col_needs(n, &cells);
        size(&mut cols, &needs, Room::Px(sp.w), cg, s.justify_content == Justify::Stretch);
        let xs = lay(&cols, cg, sp.x, sp.w, s.justify_content);
        let span = |v: &[(f32, f32)], c: &Cell, k: usize| (v[c.at[k]].0, v[c.at[k] + c.n[k] - 1].1);
        // Righe: ogni elemento alla larghezza della sua area.
        let mut frags: Vec<Rc<Frag>> = Vec::with_capacity(cells.len());
        let mut up = alloc::vec![0.0f32; rows.len()];
        for c in &cells {
            let ks = self.unit_style(&c.u);
            let (x0, x1) = span(&xs, c, 0);
            let part = &rows[c.at[1]..c.at[1] + c.n[1]];
            let known = part.iter().all(|t| matches!((t.min, t.max), (Bound::Lp(_), Bound::Lp(_))));
            let cx = self.cell_cx(&c.u, ks, s, x1 - x0, if known { total(part, rg) } else { FREE });
            let f = self.unit_frag(n, &c.u, cx);
            if ks.align_self.unwrap_or(s.align_items) == Align::Baseline {
                up[c.at[1]] = up[c.at[1]].max(mar(ks.margin[0], x1 - x0) + f.base.map_or(f.h, |b| b.0));
            }
            frags.push(f);
        }
        // Quanto scende un elemento allineato sulla linea di base della sua riga.
        let shim = |ks: &ComputedStyle, c: &Cell, f: &Frag, w: f32| {
            if ks.align_self.unwrap_or(s.align_items) == Align::Baseline { up[c.at[1]] - mar(ks.margin[0], w) - f.base.map_or(f.h, |b| b.0) } else { 0.0 }
        };
        let needs: Vec<Need> = cells.iter().zip(&frags).map(|(c, f)| {
            let ks = self.unit_style(&c.u);
            let (x0, x1) = span(&xs, c, 0);
            let w = x1 - x0;
            let m = mar(ks.margin[0], w) + mar(ks.margin[2], w);
            let edge = ks.padding[0].resolve(w) + ks.padding[2].resolve(w) + ks.border(0) + ks.border(2);
            let h = f.h + m + shim(ks, c, f, w);
            let auto = len(ks.height, FREE).is_none();
            let min = match ks.min_height {
                _ if !auto => h,
                Size::Auto => if ks.clips() { edge + m } else { h },
                _ => (self.height_limits(ks, FREE, edge).0 + edge + m).min(h),
            };
            Need { a: c.at[1], n: c.n[1], min, lo: h, hi: h, thin: if auto && ks.min_height == Size::Auto { edge + m } else { min } }
        }).collect();
        let stretch = s.align_content == Justify::Stretch;
        let mut t = rows.clone();
        size(&mut t, &needs, if sp.h != FREE { Room::Px(sp.h) } else { Room::Max }, rg, stretch);
        let mut high = total(&t, rg);
        if sp.h == FREE && (high < sp.min_h || high > sp.max_h) {
            // Limiti di altezza del contenitore: diventano lo spazio da dividere.
            let h = high.min(sp.max_h).max(sp.min_h);
            t = rows;
            size(&mut t, &needs, Room::Px(h), rg, stretch);
            high = total(&t, rg);
        }
        let room = if sp.h != FREE { sp.h } else { high.min(sp.max_h).max(sp.min_h) };
        let ys = lay(&t, rg, sp.y, room, s.align_content);
        let mut first = (usize::MAX, usize::MAX);
        for (c, f0) in cells.iter().zip(frags) {
            let ks = self.unit_style(&c.u);
            let ((x0, x1), (y0, y1)) = (span(&xs, c, 0), span(&ys, c, 1));
            let (w, h) = (x1 - x0, y1 - y0);
            let m = ks.margin.map(|v| mar(v, w));
            let auto = ks.margin.map(|v| v == Size::Auto);
            let align = ks.align_self.unwrap_or(s.align_items);
            let nat = matches!(&c.u, Unit::Node(k) if self.natural(*k, ks).is_some());
            let mut cx = self.cell_cx(&c.u, ks, s, w, h);
            if align == Align::Stretch && ks.height == Size::Auto && !auto[0] && !auto[2] && ks.aspect.is_none() && (!nat || ks.align_self.is_some()) {
                let edge = ks.padding[0].resolve(w) + ks.padding[2].resolve(w) + ks.border(0) + ks.border(2);
                let (lo, hi) = self.height_limits(ks, h, edge);
                cx.h = (h - m[0] - m[2] - edge).max(0.0).min(hi).max(lo) + edge;
            }
            let f = self.unit_frag(n, &c.u, cx);
            let off = |free: f32, a: bool, b: bool, k: f32| match (a, b) {
                (true, true) => (free / 2.0).max(0.0),
                (true, false) => free.max(0.0),
                (false, true) => 0.0,
                _ => free * k,
            };
            let x = x0 + m[3] + off(w - f.w - m[1] - m[3], auto[3], auto[1], share(ks.justify_self.unwrap_or(s.justify_items)));
            let y = y0 + m[0] + shim(ks, c, &f0, w) + off(h - f.h - m[0] - m[2], auto[0], auto[2], share(align));
            let (dx, dy) = self.nudge(ks, w, h);
            if (c.at[1], c.at[0]) < first {
                first = (c.at[1], c.at[0]);
                let b = f.base.unwrap_or((f.h, f.h));
                out.base = Some((y + b.0, y + b.1));
            }
            out.put(x + dx, y + dy, f);
        }
        // Il posto di un assoluto è il contenuto della griglia, o tutto il suo interno se è lei che lo contiene.
        let p = [0, 1, 2, 3].map(|i| if s.position == Position::Static { 0.0 } else { s.padding[i].resolve(sp.w) });
        for k in abs {
            let ks = self.style(k);
            let (ax, ay) = (share(ks.justify_self.unwrap_or(s.justify_items)), share(ks.align_self.unwrap_or(s.align_items)));
            out.oof.push(Oof { node: k, x: sp.x - p[3] + ax * (p[3] + sp.w + p[1]), y: sp.y - p[0] + ay * (p[0] + room + p[2]), ax, ay });
        }
        out.h = high;
        self.tracks.insert(n, [&xs, &ys].map(|v| v.iter().map(|t| t.1 - t.0).collect()));
    }
}
