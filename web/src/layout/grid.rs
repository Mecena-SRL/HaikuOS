//! CSS Grid: tracce fisse, `fr`, `auto`, `minmax()`, `repeat()` (anche `auto-fill`/`auto-fit`),
//! posizionamento per linee, span e aree con nome, collocazione automatica (per righe), `gap`.
//! Non gestiti: `grid-auto-flow: column`, `dense`, righe con nome, `subgrid`, allineamento fine.

use super::*;
use crate::css::grid::{Bound, GridLine, Track, TrackSpec};

#[derive(Clone, Copy)]
struct T {
    tr: Track,
    base: f32,
    limit: f32,
    size: f32,
    /// Traccia `auto-fit` vuota: larghezza zero e niente gap.
    collapsed: bool,
}

struct GItem {
    node: NodeId,
    c: usize,
    cspan: usize,
    r: usize,
    rspan: usize,
    ml: f32,
    mr: f32,
    mt: f32,
    mb: f32,
    hpad: f32,
}

fn expand(specs: &[TrackSpec], avail: Option<f32>, gap: f32) -> (Vec<Track>, Vec<bool>) {
    let mut out = Vec::new();
    let mut fit = Vec::new();
    for sp in specs {
        match sp {
            TrackSpec::One(t) => {
                out.push(*t);
                fit.push(false);
            }
            TrackSpec::Repeat { n, fit: f, tracks } => {
                let count = match (n, avail) {
                    (Some(n), _) => *n as usize,
                    (None, Some(a)) => {
                        let size = |t: &Track| match (t.min, t.max) {
                            (Bound::Lp(l), _) => l.resolve(a),
                            (_, Bound::Lp(l)) => l.resolve(a),
                            _ => 0.0,
                        };
                        let unit: f32 = tracks.iter().map(size).sum::<f32>() + gap * tracks.len() as f32;
                        if unit <= 0.0 { 1 } else { (((a + gap) / unit) as usize).max(1) }
                    }
                    (None, None) => 1,
                };
                for _ in 0..count.min(1000) {
                    for t in tracks {
                        out.push(*t);
                        fit.push(*f && n.is_none());
                    }
                }
            }
        }
    }
    (out, fit)
}

/// Linea numerata → indice 0-based di partenza (le negative contano dalla fine esplicita).
fn line_idx(l: i32, explicit: usize) -> usize {
    if l > 0 { (l - 1) as usize } else { (explicit as i32 + 1 + l).max(0) as usize }
}

/// (inizio, estensione) su un asse; `None` = da collocare automaticamente.
fn axis(a: &GridLine, b: &GridLine, explicit: usize) -> (Option<usize>, usize) {
    match (a, b) {
        (GridLine::Line(x), GridLine::Line(y)) => {
            let (i, j) = (line_idx(*x, explicit), line_idx(*y, explicit));
            (Some(i.min(j)), i.abs_diff(j).max(1))
        }
        (GridLine::Line(x), GridLine::Span(k)) => (Some(line_idx(*x, explicit)), *k as usize),
        (GridLine::Line(x), _) => (Some(line_idx(*x, explicit)), 1),
        (GridLine::Span(k), GridLine::Line(y)) => (Some(line_idx(*y, explicit).saturating_sub(*k as usize)), *k as usize),
        (_, GridLine::Line(y)) => (Some(line_idx(*y, explicit).saturating_sub(1)), 1),
        (GridLine::Span(k), _) | (_, GridLine::Span(k)) => (None, *k as usize),
        _ => (None, 1),
    }
}

impl<'a> Layout<'a> {
    pub(super) fn grid(&mut self, n: NodeId, s: &ComputedStyle, x: f32, y: f32, w: f32, fixed_h: Option<f32>) -> f32 {
        let g = &s.grid;
        let (cgap, rgap) = (s.column_gap, s.row_gap);
        let mut kids: Vec<NodeId> = self.item_children(n, x, y).into_iter().filter(|&k| self.doc.element(k).is_some() && self.style(k).is_some()).collect();
        kids.sort_by_key(|&k| self.style(k).map_or(0, |ks| ks.order));

        // Aree con nome → righe di inizio/fine (1-based).
        let area = |name: &str| -> Option<(usize, usize, usize, usize)> {
            let (mut r0, mut r1, mut c0, mut c1) = (usize::MAX, 0, usize::MAX, 0);
            for (r, row) in g.areas.iter().enumerate() {
                for (c, nm) in row.iter().enumerate() {
                    if nm == name {
                        (r0, r1, c0, c1) = (r0.min(r), r1.max(r + 1), c0.min(c), c1.max(c + 1));
                    }
                }
            }
            (r1 > 0).then_some((r0 + 1, r1 + 1, c0 + 1, c1 + 1))
        };

        let (mut cols_spec, col_fit) = expand(&g.cols, Some(w), cgap);
        let (mut rows_spec, _) = expand(&g.rows, fixed_h, rgap);
        if cols_spec.is_empty() && g.areas.first().map_or(false, |r| !r.is_empty()) {
            cols_spec = alloc::vec![Track::AUTO; g.areas[0].len()];
        }
        if rows_spec.is_empty() && !g.areas.is_empty() {
            rows_spec = alloc::vec![Track::AUTO; g.areas.len()];
        }
        let (ecols, erows) = (cols_spec.len(), rows_spec.len());

        // Posizione richiesta di ogni elemento.
        struct Want {
            node: NodeId,
            c: Option<usize>,
            cspan: usize,
            r: Option<usize>,
            rspan: usize,
        }
        let mut wants = Vec::new();
        for &k in &kids {
            let ks = self.style(k).unwrap();
            let mut gi = ks.grid_item.clone();
            for (i, l) in gi.iter_mut().enumerate() {
                if let GridLine::Name(nm) = l {
                    *l = match area(nm) {
                        Some((r0, r1, c0, c1)) => GridLine::Line([c0, c1, r0, r1][i] as i32),
                        None => GridLine::Auto,
                    };
                }
            }
            let (c, cspan) = axis(&gi[0], &gi[1], ecols);
            let (r, rspan) = axis(&gi[2], &gi[3], erows);
            wants.push(Want { node: k, c, cspan, r, rspan });
        }
        let mut ncols = ecols.max(1);
        for wt in &wants {
            ncols = ncols.max(wt.c.unwrap_or(0) + wt.cspan);
        }
        // Occupazione e collocazione.
        let mut occ: Vec<Vec<bool>> = Vec::new();
        let free = |occ: &mut Vec<Vec<bool>>, r: usize, c: usize, rs: usize, cs: usize| -> bool {
            while occ.len() < r + rs {
                occ.push(alloc::vec![false; ncols.max(c + cs)]);
            }
            (r..r + rs).all(|rr| (c..c + cs).all(|cc| !occ[rr].get(cc).copied().unwrap_or(false)))
        };
        let mark = |occ: &mut Vec<Vec<bool>>, r: usize, c: usize, rs: usize, cs: usize| {
            for rr in r..r + rs {
                if occ[rr].len() < c + cs {
                    occ[rr].resize(c + cs, false);
                }
                for cc in c..c + cs {
                    occ[rr][cc] = true;
                }
            }
        };
        let mut placed: Vec<Option<(usize, usize)>> = alloc::vec![None; wants.len()];
        for (i, wt) in wants.iter().enumerate() {
            if let (Some(c), Some(r)) = (wt.c, wt.r) {
                free(&mut occ, r, c, wt.rspan, wt.cspan);
                mark(&mut occ, r, c, wt.rspan, wt.cspan);
                placed[i] = Some((r, c));
            }
        }
        let (mut cr, mut cc) = (0usize, 0usize);
        for (i, wt) in wants.iter().enumerate() {
            if placed[i].is_some() {
                continue;
            }
            let pos = if let Some(c) = wt.c {
                let mut r = 0;
                while !free(&mut occ, r, c, wt.rspan, wt.cspan) {
                    r += 1;
                }
                (r, c)
            } else if let Some(r) = wt.r {
                let mut c = 0;
                while c + wt.cspan <= ncols && !free(&mut occ, r, c, wt.rspan, wt.cspan) {
                    c += 1;
                }
                (r, c.min(ncols.saturating_sub(wt.cspan)))
            } else {
                loop {
                    if cc + wt.cspan > ncols {
                        cc = 0;
                        cr += 1;
                    }
                    if free(&mut occ, cr, cc, wt.rspan, wt.cspan) {
                        break;
                    }
                    cc += 1;
                }
                let p = (cr, cc);
                cc += wt.cspan;
                p
            };
            mark(&mut occ, pos.0, pos.1, wt.rspan, wt.cspan);
            placed[i] = Some(pos);
        }
        let mut items: Vec<GItem> = Vec::new();
        for (wt, p) in wants.iter().zip(&placed) {
            let (r, c) = p.unwrap();
            let ks = self.style(wt.node).unwrap();
            let (hl, hr) = self.hbox(ks, w);
            items.push(GItem {
                node: wt.node,
                c,
                cspan: wt.cspan,
                r,
                rspan: wt.rspan,
                ml: self.margin(ks, 3, w),
                mr: self.margin(ks, 1, w),
                mt: self.margin(ks, 0, w),
                mb: self.margin(ks, 2, w),
                hpad: hl + hr,
            });
        }
        let ncols = items.iter().map(|i| i.c + i.cspan).fold(ecols.max(1), usize::max);
        let nrows = items.iter().map(|i| i.r + i.rspan).fold(erows, usize::max);
        let auto = |list: &[Track], i: usize, explicit: &[Track]| -> Track {
            if i < explicit.len() { explicit[i] } else if list.is_empty() { Track::AUTO } else { list[(i - explicit.len()) % list.len()] }
        };
        let mut cols: Vec<T> = (0..ncols)
            .map(|i| T { tr: auto(&g.auto_cols, i, &cols_spec), base: 0.0, limit: 0.0, size: 0.0, collapsed: false })
            .collect();

        // --- colonne ---
        let mut cont: Vec<(f32, f32)> = Vec::new(); // (min, max) larghezza del bordo di ogni elemento
        for it in &items {
            let ks = self.style(it.node).unwrap();
            let rep = self.replaced_size(it.node, ks, w).map(|r| r.0);
            let (cmin, cmax) = match (ks.width, rep) {
                (Size::Lp(l), _) => {
                    let v = l.resolve(w) + if ks.border_box { 0.0 } else { it.hpad };
                    (v, v)
                }
                (_, Some(r)) => (r + it.hpad, r + it.hpad),
                _ => {
                    let (a, b) = self.content_widths(it.node);
                    (a + it.hpad, b + it.hpad)
                }
            };
            cont.push((cmin + it.ml + it.mr, cmax + it.ml + it.mr));
        }
        let mut mins = alloc::vec![0.0f32; ncols];
        let mut maxs = alloc::vec![0.0f32; ncols];
        for (it, &(a, b)) in items.iter().zip(&cont) {
            if it.cspan == 1 {
                mins[it.c] = mins[it.c].max(a);
                maxs[it.c] = maxs[it.c].max(b);
            }
        }
        for (i, c) in cols.iter_mut().enumerate() {
            c.base = match c.tr.min {
                Bound::Lp(l) => l.resolve(w),
                _ => mins[i],
            };
            c.limit = match c.tr.max {
                Bound::Lp(l) => l.resolve(w).max(c.base),
                Bound::Fr(_) => c.base,
                Bound::Auto => maxs[i].max(c.base),
            };
            if matches!(c.tr.max, Bound::Auto) && matches!(c.tr.min, Bound::Lp(_)) {
                c.limit = c.limit.max(c.base);
            }
        }
        // Elementi che coprono più colonne: l'eccesso si divide tra le colonne automatiche.
        for (it, &(a, b)) in items.iter().zip(&cont) {
            if it.cspan > 1 {
                let span = it.c..it.c + it.cspan;
                let have: f32 = cols[span.clone()].iter().map(|c| c.base).sum::<f32>() + cgap * (it.cspan - 1) as f32;
                let autos: Vec<usize> = span.clone().filter(|&i| matches!(cols[i].tr.min, Bound::Auto)).collect();
                if a > have && !autos.is_empty() {
                    let add = (a - have) / autos.len() as f32;
                    for &i in &autos {
                        cols[i].base += add;
                        cols[i].limit = cols[i].limit.max(cols[i].base);
                    }
                }
                let haveb: f32 = cols[span.clone()].iter().map(|c| c.limit).sum::<f32>() + cgap * (it.cspan - 1) as f32;
                let autos: Vec<usize> = span.filter(|&i| matches!(cols[i].tr.max, Bound::Auto)).collect();
                if b > haveb && !autos.is_empty() {
                    let add = (b - haveb) / autos.len() as f32;
                    for &i in &autos {
                        cols[i].limit += add;
                    }
                }
            }
        }
        // auto-fit: le tracce ripetute senza elementi si chiudono.
        for (i, c) in cols.iter_mut().enumerate() {
            if col_fit.get(i).copied().unwrap_or(false) && !items.iter().any(|it| it.c <= i && i < it.c + it.cspan) {
                c.collapsed = true;
                c.base = 0.0;
                c.limit = 0.0;
                c.tr.max = Bound::Auto;
            }
        }
        let ngap = |cols: &[T]| -> f32 {
            let live = cols.iter().filter(|c| !c.collapsed).count();
            cgap * live.saturating_sub(1) as f32
        };
        for c in cols.iter_mut() {
            c.size = c.base;
        }
        // Massimizza le tracce non flessibili.
        for _ in 0..8 {
            let free = w - ngap(&cols) - cols.iter().map(|c| c.size).sum::<f32>();
            let grow: Vec<usize> = (0..ncols).filter(|&i| !matches!(cols[i].tr.max, Bound::Fr(_)) && cols[i].size < cols[i].limit - 0.01).collect();
            if free <= 0.01 || grow.is_empty() {
                break;
            }
            let share = free / grow.len() as f32;
            for i in grow {
                cols[i].size += share.min(cols[i].limit - cols[i].size);
            }
        }
        // Tracce flessibili.
        let frs: Vec<usize> = (0..ncols).filter(|&i| matches!(cols[i].tr.max, Bound::Fr(_))).collect();
        if !frs.is_empty() {
            let fixed_sum: f32 = (0..ncols).filter(|i| !frs.contains(i)).map(|i| cols[i].size).sum();
            let mut left = (w - ngap(&cols) - fixed_sum).max(0.0);
            let mut open = frs.clone();
            let f_of = |t: &T| if let Bound::Fr(f) = t.tr.max { f } else { 0.0 };
            let mut unit;
            loop {
                let sum_f: f32 = open.iter().map(|&i| f_of(&cols[i])).sum();
                unit = left / sum_f.max(1.0);
                let Some(pos) = open.iter().position(|&i| f_of(&cols[i]) * unit < cols[i].base) else { break };
                let i = open.remove(pos);
                cols[i].size = cols[i].base;
                left -= cols[i].base;
                if open.is_empty() {
                    break;
                }
            }
            for &i in &open {
                cols[i].size = f_of(&cols[i]) * unit;
            }
        } else {
            // Stira le tracce `auto` per riempire il contenitore.
            let free = w - ngap(&cols) - cols.iter().map(|c| c.size).sum::<f32>();
            let autos: Vec<usize> = (0..ncols).filter(|&i| matches!(cols[i].tr.max, Bound::Auto) && !cols[i].collapsed).collect();
            if free > 0.01 && !autos.is_empty() {
                for &i in &autos {
                    cols[i].size += free / autos.len() as f32;
                }
            }
        }
        let mut col_x = Vec::with_capacity(ncols);
        let mut cx = 0.0;
        let mut first = true;
        for c in &cols {
            if !c.collapsed && !first {
                cx += cgap;
            }
            col_x.push(cx);
            cx += c.size;
            if !c.collapsed {
                first = false;
            }
        }
        let span_w = |it: &GItem| -> f32 {
            let last = it.c + it.cspan - 1;
            col_x[last] + cols[last].size - col_x[it.c]
        };

        // --- righe ---
        let mut rows: Vec<T> = (0..nrows)
            .map(|i| T { tr: auto(&g.auto_rows, i, &rows_spec), base: 0.0, limit: 0.0, size: 0.0, collapsed: false })
            .collect();
        let mut hts: Vec<f32> = Vec::new(); // altezza con i margini
        for it in &items {
            let ks = self.style(it.node).unwrap();
            let cell = span_w(it) - it.ml - it.mr;
            let iw = match ks.width {
                Size::Lp(l) => l.resolve(w) + if ks.border_box { 0.0 } else { it.hpad },
                _ => cell,
            };
            let (_, _, h) = self.buffered(|t| t.block_box(it.node, 0.0, iw, 0.0, Opts { width: Some(iw), ..Opts::default() }, false));
            hts.push(h + it.mt + it.mb);
        }
        let mut rmax = alloc::vec![0.0f32; nrows];
        for (it, &h) in items.iter().zip(&hts) {
            if it.rspan == 1 {
                rmax[it.r] = rmax[it.r].max(h);
            }
        }
        for (i, r) in rows.iter_mut().enumerate() {
            r.size = match (r.tr.min, r.tr.max) {
                (Bound::Lp(l), Bound::Lp(m)) => l.resolve(fixed_h.unwrap_or(0.0)).max(rmax[i].min(m.resolve(fixed_h.unwrap_or(0.0)))),
                (Bound::Lp(l), _) => l.resolve(fixed_h.unwrap_or(0.0)).max(rmax[i]),
                (_, Bound::Lp(m)) => rmax[i].min(m.resolve(fixed_h.unwrap_or(f32::MAX))),
                _ => rmax[i],
            };
        }
        for (it, &h) in items.iter().zip(&hts) {
            if it.rspan > 1 {
                let span = it.r..it.r + it.rspan;
                let have: f32 = rows[span.clone()].iter().map(|r| r.size).sum::<f32>() + rgap * (it.rspan - 1) as f32;
                if h > have {
                    let autos: Vec<usize> = span.filter(|&i| !matches!(rows[i].tr.min, Bound::Lp(_))).collect();
                    if !autos.is_empty() {
                        for &i in &autos {
                            rows[i].size += (h - have) / autos.len() as f32;
                        }
                    }
                }
            }
        }
        // Righe `fr` con altezza nota; altezza nota maggiore del contenuto: si stirano le `auto`.
        if let Some(fh) = fixed_h {
            let gaps = rgap * nrows.saturating_sub(1) as f32;
            let frs: Vec<usize> = (0..nrows).filter(|&i| matches!(rows[i].tr.max, Bound::Fr(_))).collect();
            let used: f32 = rows.iter().map(|r| r.size).sum::<f32>() + gaps;
            if !frs.is_empty() {
                let nonfr: f32 = (0..nrows).filter(|i| !frs.contains(i)).map(|i| rows[i].size).sum();
                let left = (fh - gaps - nonfr).max(0.0);
                let sum_f: f32 = frs.iter().map(|&i| if let Bound::Fr(f) = rows[i].tr.max { f } else { 0.0 }).sum();
                for &i in &frs {
                    if let Bound::Fr(f) = rows[i].tr.max {
                        rows[i].size = rows[i].size.max(left * f / sum_f.max(1.0));
                    }
                }
            } else if fh > used {
                let autos: Vec<usize> = (0..nrows).filter(|&i| matches!(rows[i].tr.max, Bound::Auto)).collect();
                for &i in &autos {
                    rows[i].size += (fh - used) / autos.len() as f32;
                }
            }
        }
        let mut row_y = Vec::with_capacity(nrows);
        let mut ry = 0.0;
        for (i, r) in rows.iter().enumerate() {
            if i > 0 {
                ry += rgap;
            }
            row_y.push(ry);
            ry += r.size;
        }
        // --- collocazione ---
        for it in &items {
            let ks = self.style(it.node).unwrap();
            let cell_w = span_w(it);
            let last = it.r + it.rspan - 1;
            let cell_h = row_y[last] + rows[last].size - row_y[it.r];
            let iw = match ks.width {
                Size::Lp(l) => (l.resolve(w) + if ks.border_box { 0.0 } else { it.hpad }).min(cell_w - it.ml - it.mr),
                _ => cell_w - it.ml - it.mr,
            };
            let align = ks.align_self.unwrap_or(s.align_items);
            let auto_h = ks.height == Size::Auto;
            let top = y + row_y[it.r] + it.mt;
            let left = x + col_x[it.c] + it.ml;
            match align {
                Align::Stretch if auto_h => {
                    self.block_box(it.node, left, iw, top, Opts { width: Some(iw), height: Some((cell_h - it.mt - it.mb).max(0.0)), shrink: false }, false);
                }
                a => {
                    let (_, _, h) = self.buffered(|t| t.block_box(it.node, 0.0, iw, 0.0, Opts { width: Some(iw), ..Opts::default() }, false));
                    let dy = match a {
                        Align::End => cell_h - it.mt - it.mb - h,
                        Align::Center => (cell_h - it.mt - it.mb - h) / 2.0,
                        _ => 0.0,
                    };
                    self.block_box(it.node, left, iw, top + dy.max(0.0), Opts { width: Some(iw), ..Opts::default() }, false);
                }
            }
        }
        fixed_h.unwrap_or(ry)
    }
}
