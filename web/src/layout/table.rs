//! Tabelle (CSS 2.1 §17, CSS Tables 3): colonne misurate sul contenuto o fisse, celle che coprono
//! più righe e colonne, pezzi sciolti in righe anonime, bordi uniti, didascalie.

use super::flow::{is_abs, mar, Cx, Frag, Kind, Layout, Oof, Out, Space, FREE};
use super::Rect;
use crate::css::cascade::{ComputedStyle, Display, Position, Size, VAlign};
use crate::dom::NodeId;
use alloc::rc::Rc;
use alloc::vec::Vec;

/// Colonne di una tabella: ogni cella può coprirne mille, e quelle vuote non si vedono.
const MOST: usize = 10_000;

enum What {
    Node(NodeId),
    /// Contenuto che non è una cella: sta in una cella anonima.
    Loose(Vec<NodeId>),
}

struct Cell {
    what: What,
    r: usize,
    c: usize,
    rs: usize,
    cs: usize,
}

struct Row {
    node: Option<NodeId>,
    group: Option<NodeId>,
    /// Prima e ultima riga del suo gruppo; il gruppo è un corpo (non intestazione né piede).
    first: bool,
    last: bool,
    body: bool,
}

#[derive(Default)]
struct Model {
    cells: Vec<Cell>,
    rows: Vec<Row>,
    /// Larghezze di `<col>`.
    cols: Vec<Size>,
    n: usize,
    abs: Vec<NodeId>,
}

/// Spazio prima di ogni colonna e riga (e dopo l'ultima). Con i bordi uniti è negativo: due bordi
/// vicini si sovrappongono. `ins`: posto dei bordi propri di righe e gruppi (sopra e sotto).
struct Seams {
    h: Vec<f32>,
    v: Vec<f32>,
    ins: Vec<[f32; 4]>,
}

/// Colonna: larghezza minima e massima, quota in percentuale (0..1), misura data dall'autore.
#[derive(Clone, Copy, Default)]
struct Col {
    min: f32,
    max: f32,
    pct: f32,
    fixed: bool,
}

/// Righe di un gruppo: nodo (`None` = anonima) e contenuto.
type Rows = Vec<(Option<NodeId>, Vec<NodeId>)>;

/// Quota di ogni colonna nello spazio in più: prima le libere, poi le fisse, poi le percentuali.
fn weights(c: &[Col]) -> Vec<f32> {
    let of = |f: &dyn Fn(&Col) -> f32| {
        let v: Vec<f32> = c.iter().map(f).collect();
        let sum: f32 = v.iter().sum();
        (sum > 0.0).then(|| v.iter().map(|x| x / sum).collect::<Vec<f32>>())
    };
    of(&|x| if x.fixed || x.pct > 0.0 { 0.0 } else { x.max })
        .or_else(|| of(&|x| if x.pct > 0.0 { 0.0 } else { x.max }))
        .or_else(|| of(&|x| x.pct))
        .unwrap_or_else(|| alloc::vec![1.0 / c.len().max(1) as f32; c.len()])
}

/// Larghezze delle colonne per una tabella larga `w`: fra il minimo e il contenuto si sale per
/// gradi (percentuali, misure date, il resto), poi avanza spazio per tutti.
fn assign(c: &[Col], w: f32) -> Vec<f32> {
    let guess = |step: u8| -> Vec<f32> {
        c.iter().map(|x| match x {
            _ if step == 0 => x.min,
            x if x.pct > 0.0 => (x.pct * w).max(x.min),
            x if step == 3 || (step == 2 && x.fixed) => x.max,
            x => x.min,
        }).collect()
    };
    let mut a = guess(0);
    let mut sa: f32 = a.iter().sum();
    for step in 1..4 {
        if w <= sa {
            break;
        }
        let b = guess(step);
        let sb: f32 = b.iter().sum();
        if w < sb {
            let k = (w - sa) / (sb - sa).max(0.001);
            return a.iter().zip(&b).map(|(x, y)| x + (y - x) * k).collect();
        }
        (a, sa) = (b, sb);
    }
    let extra = (w - sa).max(0.0);
    a.iter().zip(weights(c)).map(|(x, k)| x + extra * k).collect()
}

impl<'a> Layout<'a> {
    fn empty(&self, k: NodeId) -> bool {
        self.is_text(k) && self.i.doc.text_content(k).trim().is_empty()
    }

    fn row_of(&mut self, k: NodeId, rows: &mut Rows) {
        if !self.is_text(k) && self.style(k).display == Display::TableRow {
            let kids = self.kids(k).to_vec();
            rows.push((Some(k), kids));
        } else if !self.empty(k) {
            match rows.last_mut() {
                Some((None, v)) => v.push(k),
                _ => rows.push((None, alloc::vec![k])),
            }
        }
    }

    fn model(&mut self, kids: &[NodeId]) -> Model {
        let mut m = Model::default();
        let doc = self.i.doc;
        let num = |k: NodeId, a: &str| doc.element(k).and_then(|e| e.attr(a)).and_then(|v| v.trim().parse::<usize>().ok());
        // Gruppi: intestazioni in cima, piedi in fondo; righe e celle sciolte in un gruppo anonimo.
        let mut groups: Vec<(u8, Option<NodeId>, Rows)> = Vec::new();
        for &k in kids {
            let d = if self.is_text(k) { Display::Inline } else { self.style(k).display };
            match d {
                Display::Caption => {}
                Display::TableCol => {
                    let inner = self.kids(k);
                    let inner: Vec<NodeId> = inner.iter().copied().filter(|&c| !self.is_text(c)).collect();
                    for c in if inner.is_empty() { alloc::vec![k] } else { inner } {
                        let w = self.style(c).width;
                        m.cols.extend(core::iter::repeat(w).take(num(c, "span").unwrap_or(1).clamp(1, 1000).min(MOST - m.cols.len())));
                    }
                }
                Display::TableGroup | Display::TableHead | Display::TableFoot => {
                    let mut rows = Rows::new();
                    for &r in self.kids(k).iter() {
                        self.row_of(r, &mut rows);
                    }
                    groups.push((match d { Display::TableHead => 0, Display::TableFoot => 2, _ => 1 }, Some(k), rows));
                }
                _ if self.empty(k) => {}
                _ if !self.is_text(k) && is_abs(self.style(k)) => m.abs.push(k),
                _ => {
                    if !matches!(groups.last(), Some((1, None, _))) {
                        groups.push((1, None, Rows::new()));
                    }
                    self.row_of(k, &mut groups.last_mut().unwrap().2);
                }
            }
        }
        groups.sort_by_key(|g| g.0);
        for (rank, group, rows) in groups {
            let end = m.rows.len() + rows.len();
            // Riga fino a cui ogni colonna è occupata da celle più alte di una riga.
            let mut until: Vec<usize> = Vec::new();
            let first = m.rows.len();
            for (node, kids) in rows {
                let r = m.rows.len();
                m.rows.push(Row { node, group, first: r == first, last: r + 1 == end, body: rank == 1 });
                let mut list: Vec<What> = Vec::new();
                for k in kids {
                    let text = self.is_text(k);
                    if !text && is_abs(self.style(k)) {
                        m.abs.push(k);
                    } else if !text && self.style(k).display == Display::TableCell {
                        list.push(What::Node(k));
                    } else if !self.empty(k) {
                        match list.last_mut() {
                            Some(What::Loose(v)) => v.push(k),
                            _ => list.push(What::Loose(alloc::vec![k])),
                        }
                    }
                }
                let mut c = 0;
                for what in list {
                    while until.get(c).is_some_and(|&u| u > r) {
                        c += 1;
                    }
                    if c >= MOST || self.full(c) {
                        break;
                    }
                    let (cs, rs) = match what {
                        What::Node(k) => (num(k, "colspan").unwrap_or(1).clamp(1, 1000).min(MOST - c), match num(k, "rowspan") { Some(0) => end - r, v => v.unwrap_or(1).clamp(1, end - r) }),
                        _ => (1, 1),
                    };
                    if until.len() < c + cs {
                        until.resize(c + cs, 0);
                    }
                    until[c..c + cs].fill(r + rs);
                    m.cells.push(Cell { what, r, c, rs, cs });
                    c += cs;
                    m.n = m.n.max(c);
                }
            }
        }
        if m.n > 0 {
            m.n = m.n.max(m.cols.len());
        }
        self.full(m.n * 100 + m.cells.iter().map(|c| c.cs * 10).sum::<usize>());
        m
    }

    fn seams(&self, s: &ComputedStyle, m: &Model) -> Seams {
        let (n, rn) = (m.n, m.rows.len());
        let mut e = Seams { h: alloc::vec![s.table_spacing.0; n + 1], v: alloc::vec![s.table_spacing.1; rn + 1], ins: alloc::vec![[0.0; 4]; rn] };
        if !s.border_collapse {
            return e;
        }
        let (mut l, mut r, mut t, mut b) = (alloc::vec![0.0f32; n], alloc::vec![0.0f32; n], alloc::vec![0.0f32; rn], alloc::vec![0.0f32; rn]);
        for c in &m.cells {
            let What::Node(k) = c.what else { continue };
            let ks = self.style(k);
            for (v, i) in [(&mut t[c.r], 0), (&mut r[c.c + c.cs - 1], 1), (&mut b[c.r + c.rs - 1], 2), (&mut l[c.c], 3)] {
                *v = v.max(ks.border(i));
            }
        }
        let own = |k: Option<NodeId>, i: usize| k.map_or(0.0, |k| self.style(k).border(i));
        for (i, row) in m.rows.iter().enumerate() {
            let (rt, rb) = (own(row.node, 0), own(row.node, 2));
            let (gt, gb) = (own(row.group.filter(|_| row.first), 0), own(row.group.filter(|_| row.last), 2));
            e.ins[i] = [(rt - t[i]).max(0.0), (rb - b[i]).max(0.0), (gt - rt.max(t[i])).max(0.0), (gb - rb.max(b[i])).max(0.0)];
            (t[i], b[i]) = (t[i].max(rt).max(gt), b[i].max(rb).max(gb));
        }
        let table = matches!(s.display, Display::Table | Display::InlineTable);
        let edge = |i: usize| if table { s.border(i) } else { 0.0 };
        for i in 0..=n {
            e.h[i] = -(if i == 0 { edge(3) } else { r[i - 1] }).min(if i == n { edge(1) } else { l[i] });
        }
        for i in 0..=rn {
            e.v[i] = -(if i == 0 { edge(0) } else { b[i - 1] }).min(if i == rn { edge(2) } else { t[i] });
        }
        e
    }

    /// Larghezze chieste dalle colonne.
    fn col_specs(&mut self, n: NodeId, s: &'a ComputedStyle, m: &Model, e: &Seams) -> Vec<Col> {
        let mut cols = alloc::vec![Col::default(); m.n];
        for (c, w) in cols.iter_mut().zip(&m.cols) {
            match w {
                Size::Lp(l) if l.relative() => c.pct = l.resolve(1.0).max(0.0),
                Size::Lp(l) => (c.max, c.fixed) = (l.px, true),
                _ => {}
            }
        }
        let mut order: Vec<&Cell> = m.cells.iter().collect();
        order.sort_by_key(|c| c.cs);
        for c in order {
            let mut w: (f32, f32);
            let (mut pct, mut fixed) = (0.0, false);
            match &c.what {
                What::Loose(v) => w = self.flow_widths(n, s, v),
                What::Node(k) => {
                    let ks = self.style(*k);
                    let edge = [1, 3].iter().map(|&i| ks.border(i) + ks.padding[i].px).sum::<f32>();
                    let (a, b) = self.intrinsic(*k);
                    let (lo, hi) = self.width_limits(*k, ks, FREE, edge);
                    w = (a.min(hi).max(lo) + edge, b.min(hi).max(lo) + edge);
                    match ks.width {
                        // Una percentuale vale da sola, non sommata ai pixel di `calc()`.
                        Size::Lp(l) if l.relative() => pct = l.resolve(1.0).max(0.0),
                        Size::Lp(l) => {
                            w.1 = (l.px.min(hi).max(lo) + if ks.border_box { 0.0 } else { edge }).max(w.0);
                            fixed = true;
                        }
                        _ => {}
                    }
                }
            }
            let part = &mut cols[c.c..c.c + c.cs];
            if let [one] = part {
                (one.min, one.max) = (one.min.max(w.0), if one.fixed && !fixed { one.max.max(w.0) } else { one.max.max(w.1) });
                (one.pct, one.fixed) = (one.pct.max(pct), one.fixed || fixed);
                continue;
            }
            let gap: f32 = e.h[c.c + 1..c.c + c.cs].iter().sum();
            let k = weights(part);
            let (a, b) = (w.0 - gap - part.iter().map(|x| x.min).sum::<f32>(), w.1 - gap - part.iter().map(|x| x.max).sum::<f32>());
            for (x, k) in part.iter_mut().zip(k) {
                x.min += a.max(0.0) * k;
                x.max = (x.max + b.max(0.0) * k).max(x.min);
            }
            // La percentuale che manca va alle colonne che non ne hanno una.
            let free = part.iter().filter(|x| x.pct == 0.0).count();
            let left = pct - part.iter().map(|x| x.pct).sum::<f32>();
            if left > 0.0 && free > 0 {
                part.iter_mut().filter(|x| x.pct == 0.0).for_each(|x| x.pct = left / free as f32);
            }
        }
        let mut left = 1.0f32;
        for c in &mut cols {
            c.pct = c.pct.min(left);
            left -= c.pct;
            c.max = c.max.max(c.min);
        }
        cols
    }

    pub fn table_widths(&mut self, n: NodeId, s: &'a ComputedStyle, kids: &[NodeId]) -> (f32, f32) {
        let m = self.model(kids);
        let mut min = 0.0f32;
        for &k in kids {
            if !self.is_text(k) && self.style(k).display == Display::Caption {
                min = min.max(self.outer_widths(k).0);
            }
        }
        if m.n == 0 {
            return (min, min);
        }
        let e = self.seams(s, &m);
        let cols = self.col_specs(n, s, &m, &e);
        let gaps: f32 = e.h.iter().sum();
        let mut max: f32 = cols.iter().map(|c| c.max).sum();
        // Una colonna al 20% larga 100 px chiede una tabella di 500.
        let (mut rest, mut left) = (0.0, 1.0);
        for c in &cols {
            if c.pct > 0.0 {
                max = max.max(c.max / c.pct);
                left -= c.pct;
            } else {
                rest += c.max;
            }
        }
        if left < 1.0 && rest > 0.0 {
            max = max.max(if left > 0.001 { rest / left } else { 1e5 });
        }
        let min = min.max(cols.iter().map(|c| c.min).sum::<f32>() + gaps).max(0.0);
        (min, (max.min(1e5) + gaps).max(min))
    }

    /// `table-layout: fixed`: contano `<col>` e la prima riga, il resto si divide in parti uguali.
    fn fixed_cols(&self, m: &Model, w: f32) -> Vec<f32> {
        let mut out: Vec<Option<f32>> = alloc::vec![None; m.n];
        let own = |v: Size, extra: f32| match v {
            Size::Lp(l) if l.relative() => Some(l.resolve(w)),
            Size::Lp(l) => Some(l.px + extra),
            _ => None,
        };
        for (o, c) in out.iter_mut().zip(&m.cols) {
            *o = own(*c, 0.0);
        }
        for c in m.cells.iter().filter(|c| c.r == 0) {
            let What::Node(k) = c.what else { continue };
            let ks = self.style(k);
            let edge = [1, 3].iter().map(|&i| ks.border(i) + ks.padding[i].resolve(w)).sum::<f32>();
            if let Some(v) = own(ks.width, if ks.border_box { 0.0 } else { edge }) {
                out[c.c..c.c + c.cs].iter_mut().for_each(|o| *o = o.or(Some(v / c.cs as f32)));
            }
        }
        let used: f32 = out.iter().flatten().sum();
        let free = out.iter().filter(|o| o.is_none()).count();
        if free > 0 {
            return out.iter().map(|o| o.unwrap_or(((w - used) / free as f32).max(0.0))).collect();
        }
        let k = if used > 0.0 && used < w { w / used } else { 1.0 };
        out.iter().map(|o| o.unwrap_or(0.0) * k).collect()
    }

    fn cell(&mut self, n: NodeId, s: &'a ComputedStyle, c: &Cell, cbw: f32, w: f32, h: f32) -> Rc<Frag> {
        match &c.what {
            What::Node(k) => self.layout(*k, Cx { cbw, cbh: FREE, w, h, shrink: true }),
            What::Loose(v) => {
                let mut o = Out::default();
                let sp = Space { x: 0.0, y: 0.0, w, h: FREE, min_h: 0.0, max_h: f32::MAX };
                self.alone(|l| l.flow(n, s, v, &sp, true, &mut o));
                Rc::new(Frag { node: n, kind: Kind::Anon, w, h: o.h.max(h), pad: [0.0; 4], kids: o.kids, base: o.base, over: o.over, clip: false, oof: o.oof, hdep: false })
            }
        }
    }

    /// Riga o gruppo come riquadro a sé, per lo sfondo e per gli script.
    fn part(&mut self, k: Option<NodeId>, n: NodeId, w: f32, h: f32, mut p: Out) -> Rc<Frag> {
        if let Some(s) = k.map(|k| self.style(k)).filter(|s| s.position != Position::Static) {
            let oof = core::mem::take(&mut p.oof);
            self.absolutes(oof, Rect::new(0.0, 0.0, w, h), s.position == Position::Fixed, &mut p);
        }
        Rc::new(Frag { node: k.unwrap_or(n), kind: if k.is_some() { Kind::Box } else { Kind::Anon }, w, h, pad: [0.0; 4], kids: p.kids, base: p.base, over: p.over, clip: false, oof: p.oof, hdep: true })
    }

    /// Impagina righe e colonne di `kids` in `sp`; `n` è la tabella, o il blocco che contiene pezzi
    /// di tabella sciolti.
    pub fn table(&mut self, n: NodeId, s: &'a ComputedStyle, kids: &[NodeId], sp: &Space, out: &mut Out) {
        out.hdep = true;
        let m = self.model(kids);
        out.oof.extend(m.abs.iter().map(|&node| Oof { node, x: sp.x, y: sp.y, ax: 0.0, ay: 0.0 }));
        if m.n == 0 {
            return;
        }
        let e = self.seams(s, &m);
        let room = (sp.w - e.h.iter().sum::<f32>()).max(0.0);
        let w = if s.table_fixed && s.width != Size::Auto && matches!(s.display, Display::Table | Display::InlineTable) {
            self.fixed_cols(&m, room)
        } else {
            let cols = self.col_specs(n, s, &m, &e);
            assign(&cols, room)
        };
        let mut x = sp.x;
        let xs: Vec<(f32, f32)> = w.iter().zip(&e.h).map(|(w, g)| {
            let a = x + g;
            x = a + w;
            (a, x)
        }).collect();
        let (x0, x1) = (xs[0].0, xs[m.n - 1].1);
        let wide = |c: &Cell| (xs[c.c + c.cs - 1].1 - xs[c.c].0).max(0.0);
        // Altezze: le celle di una riga, poi ciò che manca a quelle che ne coprono più di una.
        let rn = m.rows.len();
        let mut hs = alloc::vec![0.0f32; rn];
        let mut up = alloc::vec![0.0f32; rn];
        let mut first: Vec<(f32, Option<f32>)> = Vec::with_capacity(m.cells.len());
        for c in &m.cells {
            let f = self.cell(n, s, c, sp.w, wide(c), FREE);
            let line = matches!(c.what, What::Node(k) if self.style(k).vertical_align == VAlign::Baseline);
            let b = f.base.map(|b| b.0).filter(|_| line);
            up[c.r] = up[c.r].max(b.unwrap_or(0.0));
            first.push((f.h, b));
        }
        for (c, (h, b)) in m.cells.iter().zip(&first).filter(|(c, _)| c.rs == 1) {
            hs[c.r] = hs[c.r].max(h + b.map_or(0.0, |b| up[c.r] - b));
        }
        for (h, r) in hs.iter_mut().zip(&m.rows) {
            match r.node.map(|k| self.style(k).height) {
                Some(Size::Lp(l)) if !l.relative() => *h = h.max(l.px),
                Some(Size::Lp(l)) if sp.h != FREE => *h = h.max(l.resolve(sp.h)),
                _ => {}
            }
        }
        // Dal fondo delle celle di una riga alla cima di quelle della riga dopo (stesso gruppo).
        let between = |i: usize| e.ins[i][1] + e.v[i + 1] + e.ins[i + 1][0];
        let mut tall: Vec<(&Cell, f32)> = m.cells.iter().zip(&first).filter(|(c, _)| c.rs > 1).map(|(c, f)| (c, f.0)).collect();
        tall.sort_by_key(|c| c.0.rs);
        for (c, h) in tall {
            if self.full(c.rs) {
                break;
            }
            let end = c.r + c.rs - 1;
            let have = hs[c.r..=end].iter().sum::<f32>() + (c.r..end).map(between).sum::<f32>();
            hs[end] += (h - have).max(0.0);
        }
        // Tabella più alta delle sue righe: crescono quelle libere, prima nei corpi.
        let edges = e.v.iter().sum::<f32>() + e.ins.iter().flatten().sum::<f32>();
        let extra = sp.h.max(sp.min_h) - edges - hs.iter().sum::<f32>();
        if extra > 0.0 {
            let auto = |i: &usize| m.rows[*i].node.map_or(true, |k| self.style(k).height == Size::Auto);
            let mut pick: Vec<usize> = (0..rn).filter(|i| m.rows[*i].body && auto(i)).collect();
            if pick.is_empty() {
                pick = (0..rn).filter(auto).collect();
            }
            if pick.is_empty() {
                pick = (0..rn).collect();
            }
            let sum: f32 = pick.iter().map(|&i| hs[i]).sum();
            let k = pick.len() as f32;
            pick.iter().for_each(|&i| hs[i] += if sum > 0.0 { extra * hs[i] / sum } else { extra / k });
        }
        let mut y = sp.y;
        let ys: Vec<f32> = (0..rn).map(|i| {
            let [rt, rb, gt, gb] = e.ins[i];
            let at = y + e.v[i] + gt;
            y = at + rt + hs[i] + rb + gb;
            at
        }).collect();
        out.h = (y + e.v[rn] - sp.y).max(0.0);
        let mut parts: Vec<Out> = (0..rn).map(|_| Out::default()).collect();
        for (c, (_, b)) in m.cells.iter().zip(&first) {
            let end = c.r + c.rs - 1;
            let h = ys[end] + e.ins[end][0] + hs[end] - ys[c.r] - e.ins[c.r][0];
            let mut f = self.cell(n, s, c, sp.w, wide(c), h);
            let dy = b.map_or(0.0, |b| up[c.r] - b);
            if dy > 0.0 {
                let g = Rc::make_mut(&mut f);
                g.kids.iter_mut().for_each(|k| k.y += dy);
                g.oof.iter_mut().for_each(|o| o.y += dy);
                g.base = g.base.map(|b| (b.0 + dy, b.1 + dy));
                g.over.1 += dy;
            }
            let p = &mut parts[c.r];
            if p.base.is_none() {
                p.base = f.base.map(|b| (b.0 + e.ins[c.r][0], b.1 + e.ins[c.r][0]));
            }
            p.put(xs[c.c].0 - x0, e.ins[c.r][0], f);
        }
        let (mut g, mut top) = (Out::default(), 0.0);
        for (i, (r, p)) in m.rows.iter().zip(parts).enumerate() {
            if r.first {
                top = ys[i] - e.ins[i][2];
            }
            let f = self.part(r.node, n, x1 - x0, e.ins[i][0] + hs[i] + e.ins[i][1], p);
            g.line(f.base, ys[i] - top);
            g.put(0.0, ys[i] - top, f);
            if r.last {
                let h = g.kids.last().map_or(0.0, |k| k.y + k.f.h) + e.ins[i][3];
                let f = self.part(r.group, n, x1 - x0, h, core::mem::take(&mut g));
                out.line(f.base, top);
                out.put(x0, top, f);
            }
        }
    }

    /// Didascalie sopra e sotto la tabella, fuori dal suo bordo.
    pub fn captions(&mut self, n: NodeId, f: Frag) -> Frag {
        let kids = self.kids(n);
        let caps: Vec<NodeId> = kids.iter().copied().filter(|&k| !self.is_text(k) && self.style(k).display == Display::Caption).collect();
        if caps.is_empty() {
            return f;
        }
        let w = f.w;
        let (mut out, mut y) = (Out::default(), 0.0);
        let mut f = Some(f);
        for below in [false, true] {
            for &k in caps.iter().filter(|&&k| self.i.styles.get(k).is_some_and(|s| s.caption_bottom) == below) {
                let ks = self.style(k);
                let c = self.layout(k, Cx::fill(w, FREE));
                y += mar(ks.margin[0], w);
                let h = c.h;
                out.put(mar(ks.margin[3], w), y, c);
                y += h + mar(ks.margin[2], w);
            }
            if let Some(f) = f.take() {
                out.line(f.base, y);
                let h = f.h;
                out.put(0.0, y, Rc::new(f));
                y += h;
            }
        }
        Frag { node: n, kind: Kind::Anon, w, h: y, pad: [0.0; 4], kids: out.kids, base: out.base, over: out.over, clip: false, oof: out.oof, hdep: true }
    }
}
