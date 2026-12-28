//! CSS Grid 1: tracce (`fr`, `minmax()`, `fit-content()`, `repeat()`), linee e aree con nome,
//! collocazione automatica per righe o per colonne (`dense`), allineamenti. Manca `subgrid`.

use super::flex::{share, spread, Unit, TURNS};
use super::flow::{len, mar, Cx, Frag, Layout, Oof, Out, Space, FREE};
use crate::css::cascade::{Align, ComputedStyle, Justify, Position, Size};
use crate::css::grid::{Bound, GridLine, Track, TrackSpec};
use crate::dom::NodeId;
use alloc::collections::BTreeMap;
use alloc::rc::Rc;
use alloc::vec::Vec;

/// Limite di linee ed estensioni, lo stesso di Firefox: una pagina non può chiedere una griglia enorme.
const MOST: usize = 10_000;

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
    /// Il limite è appena nato, e può ancora crescere.
    loose: bool,
}

impl T {
    fn new(t: Track, avail: f32) -> T {
        let fix = |b: Bound| match b {
            Bound::Lp(l) if l.relative() && avail == FREE => Bound::Auto,
            b => b,
        };
        let (min, max) = (fix(t.min), fix(t.max));
        let base = if let Bound::Lp(l) = min { l.resolve(avail).max(0.0) } else { 0.0 };
        T { min, max, base, limit: if let Bound::Lp(l) = max { l.resolve(avail).max(base) } else { f32::INFINITY }, closed: false, loose: false }
    }

    /// Quali tracce crescono col contenuto in ogni fase di `extend`.
    fn grows(&self, phase: usize) -> bool {
        match phase {
            0 => !matches!(self.min, Bound::Lp(_)),
            1 => matches!(self.min, Bound::Min | Bound::Max),
            2 => matches!(self.min, Bound::Max),
            3 => !matches!(self.max, Bound::Lp(_)),
            _ => matches!(self.max, Bound::Auto | Bound::Max | Bound::Fit(_)),
        }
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
struct Axis<'s> {
    tracks: Vec<Track>,
    names: Vec<(usize, &'s str)>,
    fit: (usize, usize),
}

impl<'s> Axis<'s> {
    fn new(specs: &'s [TrackSpec], avail: f32, gap: f32) -> Axis<'s> {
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
                        TrackSpec::Names(v) => a.names.extend(v.iter().take((MOST * 2).saturating_sub(a.names.len())).map(|x| (a.tracks.len(), x.as_str()))),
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

    /// Linea (da 0, e sotto zero prima della griglia esplicita) di un lato di `grid-column` o `grid-row`; `area` dà gli
    /// estremi di un'area, `count` sono le tracce esplicite.
    fn line(&self, g: &GridLine, end: bool, count: usize, area: &dyn Fn(&str) -> Option<(usize, usize)>) -> Option<i32> {
        let find = |ok: &dyn Fn(&str) -> bool| self.names.iter().find(|n| ok(n.1)).map(|n| n.0);
        let l = match g {
            GridLine::Line(l) if *l > 0 => l - 1,
            GridLine::Line(l) => (count as i32 + 1).saturating_add(*l),
            GridLine::Name(nm) => {
                let side = if end { "-end" } else { "-start" };
                area(nm).map(|a| if end { a.1 } else { a.0 })
                    .or_else(|| find(&|x| x.strip_suffix(side) == Some(nm)))
                    .or_else(|| find(&|x| x == nm))
                    .or_else(|| area(nm.strip_suffix("-start")?).map(|a| a.0))
                    .or_else(|| area(nm.strip_suffix("-end")?).map(|a| a.1))
                    // Un nome che non esiste vale per la prima linea implicita.
                    .unwrap_or(count + 1) as i32
            }
            GridLine::Nth(nm, k) => {
                let v: Vec<usize> = self.names.iter().filter(|n| n.1 == *nm).map(|n| n.0).collect();
                let i = if *k > 0 { k - 1 } else { (v.len() as i32).saturating_add(*k) };
                // Quelle che mancano sono le prime linee implicite, dalla parte in cui si conta.
                let more = if i < 0 { i } else { (count as i32 + 1).saturating_add(i - v.len() as i32) };
                v.get(i as usize).map_or(more, |l| *l as i32)
            }
            _ => return None,
        };
        Some(l.clamp(-(MOST as i32), MOST as i32))
    }
}

/// Inizio (`None` = automatico) ed estensione su un asse.
fn range(a: Option<i32>, b: Option<i32>, ga: &GridLine, gb: &GridLine) -> (Option<i32>, usize) {
    let span = |g: &GridLine| if let GridLine::Span(k) = g { (*k as usize).clamp(1, MOST) } else { 1 };
    match (a, b) {
        (Some(a), Some(b)) => (Some(a.min(b)), (a.abs_diff(b) as usize).max(1)),
        (Some(a), None) => (Some(a), span(gb)),
        (None, Some(b)) => (Some(b - span(ga) as i32), span(ga)),
        (None, None) => (None, span(if matches!(ga, GridLine::Span(_)) { ga } else { gb })),
    }
}

/// Caselle occupate, un bit l'una, per riga (o per colonna se si riempie in verticale).
#[derive(Default)]
struct Map(Vec<Vec<u64>>);

impl Map {
    /// Parole che tengono i bit da `b` in poi, `n` in tutto, e quali bit di ognuna.
    fn words(b: usize, n: usize) -> impl Iterator<Item = (usize, u64)> {
        (b / 64..(b + n).div_ceil(64)).map(move |i| (i, !0 << (b.max(i * 64) % 64) & !0 >> (64 - (b + n - i * 64).min(64))))
    }

    fn free(&self, a: usize, b: usize, na: usize, nb: usize) -> bool {
        self.0.iter().skip(a).take(na).all(|r| Map::words(b, nb).all(|(i, m)| r.get(i).is_none_or(|w| w & m == 0)))
    }

    fn mark(&mut self, a: usize, b: usize, na: usize, nb: usize) {
        if self.0.len() < a + na {
            self.0.resize(a + na, Vec::new());
        }
        for r in &mut self.0[a..a + na] {
            if r.len() * 64 < b + nb {
                r.resize((b + nb).div_ceil(64), 0);
            }
            Map::words(b, nb).for_each(|(i, m)| r[i] |= m);
        }
    }
}

fn gaps(t: &[T], gap: f32) -> f32 {
    gap * t.iter().filter(|x| !x.closed).count().saturating_sub(1) as f32
}

fn total(t: &[T], gap: f32) -> f32 {
    t.iter().map(|x| x.base).sum::<f32>() + gaps(t, gap)
}

/// Quanto devono crescere le tracce perché un elemento di misura `need` ci stia (§11.5.1): prima fino ai loro limiti, poi
/// oltre; `fr`: in proporzione ai fattori flessibili. `phase`: 0-2 crescono le basi per il minimo, il contenuto stretto e
/// quello largo; 3 e 4 i limiti per gli ultimi due. In `plan` resta l'aumento più grande.
fn extend(t: &[T], plan: &mut [f32], need: f32, gap: f32, fr: bool, phase: usize) {
    let size = |x: &T| if phase > 2 && x.limit.is_finite() { x.limit } else { x.base };
    let mut extra = need - gaps(t, gap) - t.iter().map(size).sum::<f32>();
    if extra <= 0.0 {
        return;
    }
    let all: Vec<(usize, &T)> = t.iter().enumerate().filter(|x| !x.1.closed && (!fr || x.1.fr().is_some()) && x.1.grows(phase)).collect();
    if all.is_empty() {
        return;
    }
    let mut add = alloc::vec![0.0f32; all.len()];
    let sum: f32 = if fr { all.iter().filter_map(|x| x.1.fr()).sum() } else { 0.0 };
    if sum > 0.0 {
        add.iter_mut().zip(&all).for_each(|(a, x)| *a = extra * x.1.fr().unwrap_or(0.0) / sum);
    } else {
        let most = |x: &T| if phase > 2 && x.loose { f32::INFINITY } else { x.limit - size(x) };
        for _ in 0..TURNS {
            let n = all.iter().zip(&add).filter(|(x, a)| **a + 0.001 < most(x.1)).count();
            if n == 0 || extra <= 0.001 {
                break;
            }
            let part = extra / n as f32;
            for (x, a) in all.iter().zip(add.iter_mut()) {
                let d = part.min(most(x.1) - *a).max(0.0);
                *a += d;
                extra -= d;
            }
        }
        if extra > 0.001 {
            let soft = |x: &T| if phase == 2 { matches!(x.max, Bound::Max | Bound::Auto) } else { !matches!(x.max, Bound::Lp(_)) };
            let some = all.iter().filter(|x| soft(x.1)).count();
            let part = extra / if some == 0 { all.len() } else { some } as f32;
            add.iter_mut().zip(&all).filter(|(_, x)| some == 0 || soft(x.1)).for_each(|(a, _)| *a += part);
        }
    }
    all.iter().zip(add).for_each(|(x, a)| plan[x.0] = plan[x.0].max(a));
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

/// Quante tracce prima di ognuna crescono col contenuto: chi ne copre solo di fisse non cambia niente.
fn soft(t: &[T]) -> Vec<usize> {
    let mut n = 0;
    core::iter::once(0).chain(t.iter().map(|x| { n += (x.grows(0) || x.grows(3)) as usize; n })).collect()
}

/// Misura le tracce di un asse (§11.3-11.8). `stretch`: quelle `auto` si dividono lo spazio che resta.
fn size(t: &mut [T], needs: &[Need], room: Room, gap: f32, stretch: bool) {
    // Insieme chi copre lo stesso numero di tracce, poi tutti quelli che ne toccano una flessibile.
    let soft = soft(t);
    let mut order: Vec<(usize, &Need)> = needs.iter().filter(|i| soft[i.a] < soft[i.a + i.n]).map(|i| (if t[i.a..i.a + i.n].iter().any(|x| x.fr().is_some()) { usize::MAX } else { i.n }, i)).collect();
    order.sort_by_key(|i| i.0);
    let mut plan = alloc::vec![0.0f32; t.len()];
    for team in order.chunk_by(|a, b| a.0 == b.0) {
        let fr = team[0].0 == usize::MAX;
        for phase in 0..if fr { 3 } else { 5 } {
            for (_, i) in team {
                let need = match phase {
                    0 if fr && i.n > 1 => i.thin,
                    0 => i.min,
                    1 | 3 => i.lo,
                    _ => i.hi,
                };
                extend(&t[i.a..i.a + i.n], &mut plan[i.a..i.a + i.n], need, gap, fr, phase);
            }
            for k in team.iter().flat_map(|(_, i)| i.a..i.a + i.n) {
                let (p, x) = (core::mem::take(&mut plan[k]), &mut t[k]);
                if phase < 3 {
                    x.base += p;
                    x.limit = x.limit.max(x.base);
                } else if x.grows(phase) && !x.closed {
                    x.loose = phase == 3 && (x.loose || x.limit.is_infinite());
                    x.limit = if x.limit.is_finite() { x.limit } else { x.base } + p;
                }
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
        let want: Vec<[(Option<i32>, usize); 2]> = units.iter().map(|u| {
            let gi = &self.unit_style(u).grid_item;
            [0, 1].map(|k| {
                let find = |nm: &str| area(nm).map(|a| a[k]);
                let (a, b) = (&gi[2 * k], &gi[2 * k + 1]);
                range(ax[k].line(a, false, count[k], &find), ax[k].line(b, true, count[k], &find), a, b)
            })
        }).collect();
        // Chi sta prima della griglia esplicita sposta tutti: da qui le tracce si contano dalla prima usata.
        let before = [0, 1].map(|k| want.iter().filter_map(|p| p[k].0).fold(0, i32::min).unsigned_abs() as usize);
        let want: Vec<[(Option<usize>, usize); 2]> = want.into_iter().map(|p| [0, 1].map(|k| (p[k].0.map(|l| (l + before[k] as i32) as usize), p[k].1))).collect();
        let mut wide = want.iter().map(|p| p[m].0.unwrap_or(0) + p[m].1).fold((before[m] + count[m]).max(1), usize::max);
        let mut map = Map::default();
        let mut at: Vec<Option<(usize, usize)>> = want.iter().map(|p| Some((p[q].0?, p[m].0?))).collect();
        // guardare o segnare un posto costa le sue parole
        let cost = |p: &[(Option<usize>, usize); 2]| p[q].1 * (p[m].1 / 64 + 1) + 4;
        for (p, a) in want.iter().zip(&at) {
            if let Some((a, b)) = *a {
                self.take(&mut map, a, b, p[q].1, p[m].1);
            }
        }
        // Dove finisce, in ogni riga, l'ultimo messo qui: senza `dense` non si torna indietro.
        let mut ends = BTreeMap::new();
        for (p, a) in want.iter().zip(at.iter_mut()).filter(|(p, a)| a.is_none() && p[q].0.is_some()) {
            let r = p[q].0.unwrap();
            let mut c = if g.dense { 0 } else { ends.get(&r).copied().unwrap_or(0) };
            while !map.free(r, c, p[q].1, p[m].1) && !self.full(cost(p)) {
                c += 1;
            }
            self.take(&mut map, r, c, p[q].1, p[m].1);
            ends.insert(r, c + p[m].1);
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
                while !map.free(r, c, p[q].1, p[m].1) && !self.full(cost(p)) {
                    r += 1;
                }
            } else {
                loop {
                    if c + p[m].1 > wide {
                        (r, c) = (r + 1, 0);
                    }
                    if map.free(r, c, p[q].1, p[m].1) || self.full(cost(p)) {
                        break;
                    }
                    c += 1;
                }
            }
            self.take(&mut map, r, c, p[q].1, p[m].1);
            *a = Some((r, c));
        }
        let mut cells: Vec<Cell> = units.into_iter().zip(want.iter().zip(at)).map(|(u, (p, a))| {
            let (r, c) = a.unwrap_or((0, 0));
            Cell { u, at: if m == 0 { [c, r] } else { [r, c] }, n: [p[0].1, p[1].1] }
        }).collect();
        let tracks = [0, 1].map(|k| {
            let auto = if k == 0 { &g.auto_cols } else { &g.auto_rows };
            let n = cells.iter().map(|c| c.at[k] + c.n[k]).fold(before[k] + count[k], usize::max);
            let known = &ax[k].tracks;
            let mut t: Vec<T> = (0..n).map(|i| {
                // Quelle implicite ripetono l'elenco: dopo dal primo in avanti, prima dall'ultimo all'indietro.
                let turn = |i: usize, back: bool| if auto.is_empty() { Track::AUTO } else if back { auto[auto.len() - 1 - i % auto.len()] } else { auto[i % auto.len()] };
                let t = match i.checked_sub(before[k]) {
                    None => turn(before[k] - 1 - i, true),
                    Some(i) => known.get(i).copied().unwrap_or_else(|| turn(i - known.len(), false)),
                };
                T::new(t, [w, h][k])
            }).collect();
            // quanti elementi cominciano meno quanti finiscono in ogni traccia
            let mut used = alloc::vec![0i32; n + 1];
            for c in &cells {
                used[c.at[k]] += 1;
                used[c.at[k] + c.n[k]] -= 1;
            }
            let (from, to) = (before[k] + ax[k].fit.0, before[k] + ax[k].fit.1);
            let mut on = 0;
            for i in 0..to {
                on += used[i];
                if i >= from && on == 0 {
                    t[i] = T { min: Bound::Lp(crate::css::values::Lp::ZERO), max: Bound::Lp(crate::css::values::Lp::ZERO), base: 0.0, limit: 0.0, closed: true, loose: false };
                }
            }
            t
        });
        // chi copre tracce che crescono le guarda una per una, più volte
        let work = [0, 1].map(|k| {
            let soft = soft(&tracks[k]);
            cells.iter().filter(|c| soft[c.at[k]] < soft[c.at[k] + c.n[k]]).map(|c| c.n[k]).sum::<usize>()
        });
        if self.full((work[0] + work[1]).saturating_mul(100)) {
            cells.clear();
        }
        (cells, abs, tracks)
    }

    fn take(&mut self, map: &mut Map, a: usize, b: usize, na: usize, nb: usize) {
        if self.room(na * ((b + nb) / 8 + 32)) && !self.full(na * (nb / 64 + 4) + nb) {
            map.mark(a, b, na, nb);
        }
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
