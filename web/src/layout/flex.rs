//! Flexbox (CSS Flexible Box 1): righe, distribuzione dello spazio con i limiti di ogni elemento,
//! allineamenti sui due assi, margini `auto`, linee di base.

use super::flow::{is_abs, len, mar, Cx, Frag, Kind, Layout, Oof, Out, Pile, Space, FREE};
use crate::css::cascade::{Align, ComputedStyle, FlexDirection, Justify, Size};
use crate::dom::NodeId;
use alloc::rc::Rc;
use alloc::vec::Vec;

/// Giri per dividere lo spazio fra chi ha un limite.
pub(super) const TURNS: usize = 100;

/// Elemento di un contenitore flex o griglia: un nodo, o il testo diretto in una casella anonima.
#[derive(Clone)]
pub(super) enum Unit {
    Node(NodeId),
    Text(Vec<NodeId>),
}

struct It<'a> {
    u: Unit,
    s: &'a ComputedStyle,
    /// Misure sull'asse principale, bordi compresi: base, limiti, padding e bordi, misura finale.
    base: f32,
    min: f32,
    max: f32,
    edge: f32,
    size: f32,
    /// Margini `[inizio, fine]` sui due assi e quali sono `auto`.
    m: [f32; 2],
    c: [f32; 2],
    auto_m: [bool; 2],
    auto_c: [bool; 2],
    align: Align,
    frozen: bool,
    f: Option<Rc<Frag>>,
}

impl It<'_> {
    fn hyp(&self) -> f32 {
        self.base.min(self.max).max(self.min)
    }

    fn outer(&self) -> f32 {
        self.m[0] + self.m[1]
    }
}

/// Posizione iniziale e spazio in più fra `n` elementi con `free` px liberi.
pub(super) fn spread(j: Justify, free: f32, n: usize) -> (f32, f32) {
    let k = n as f32;
    match j {
        Justify::End => (free, 0.0),
        Justify::Center => (free / 2.0, 0.0),
        Justify::SpaceBetween if n > 1 && free > 0.0 => (0.0, free / (k - 1.0)),
        Justify::SpaceAround if free > 0.0 => (free / k / 2.0, free / k),
        Justify::SpaceEvenly if free > 0.0 => (free / (k + 1.0), free / (k + 1.0)),
        Justify::SpaceAround | Justify::SpaceEvenly => (free / 2.0, 0.0),
        _ => (0.0, 0.0),
    }
}

/// Frazione dello spazio libero prima di un elemento allineato così.
pub(super) fn share(a: Align) -> f32 {
    match a {
        Align::Center => 0.5,
        Align::End => 1.0,
        _ => 0.0,
    }
}

impl<'a> Layout<'a> {
    /// Elementi di un contenitore flex o griglia, in ordine di `order`, e i suoi box assoluti.
    pub fn units(&mut self, n: NodeId) -> (Vec<Unit>, Vec<NodeId>) {
        let (mut out, mut abs): (Vec<Unit>, Vec<NodeId>) = (Vec::new(), Vec::new());
        let mut text: Vec<NodeId> = Vec::new();
        let kids = self.kids(n);
        for &k in kids.iter() {
            if self.is_text(k) {
                text.push(k);
                continue;
            }
            self.anon(&mut text, &mut out);
            if is_abs(self.style(k)) { abs.push(k) } else { out.push(Unit::Node(k)) }
        }
        self.anon(&mut text, &mut out);
        if kids.iter().any(|&k| !self.is_text(k) && self.style(k).order != 0) {
            out.sort_by_key(|u| if let Unit::Node(k) = u { self.style(*k).order } else { 0 });
        }
        (out, abs)
    }

    fn anon(&self, text: &mut Vec<NodeId>, out: &mut Vec<Unit>) {
        if text.iter().any(|&t| !self.i.doc.text_content(t).trim().is_empty()) {
            out.push(Unit::Text(core::mem::take(text)));
        }
        text.clear();
    }

    /// Stile di un elemento (quello iniziale per il testo diretto).
    pub fn unit_style(&self, u: &Unit) -> &'a ComputedStyle {
        match u {
            Unit::Node(k) => self.style(*k),
            Unit::Text(_) => &self.i.styles.plain,
        }
    }

    /// Larghezze minima e massima del contenuto di un elemento, senza padding né bordi.
    pub fn unit_widths(&mut self, n: NodeId, u: &Unit) -> (f32, f32) {
        match u {
            Unit::Node(k) => self.intrinsic(*k),
            Unit::Text(v) => {
                let s = self.style(n);
                self.run_widths(n, s, v, false)
            }
        }
    }

    /// Contributo di un elemento alla larghezza del contenitore, bordi e margini compresi.
    pub fn unit_outer(&mut self, n: NodeId, u: &Unit) -> (f32, f32) {
        match u {
            Unit::Node(k) => self.outer_widths(*k),
            Unit::Text(_) => self.unit_widths(n, u),
        }
    }

    pub fn unit_frag(&mut self, n: NodeId, u: &Unit, c: Cx) -> Rc<Frag> {
        match u {
            Unit::Node(k) => self.layout(*k, c),
            Unit::Text(v) => {
                let s = self.style(n);
                let w = if c.w != FREE { c.w } else {
                    let (a, b) = self.run_widths(n, s, v, false);
                    b.min(c.cbw).max(a)
                };
                let (mut out, mut p) = (Out::default(), Pile::new(0.0, false));
                p.first = false;
                let sp = Space { x: 0.0, y: 0.0, w, h: FREE, min_h: 0.0, max_h: f32::MAX };
                self.alone(|l| l.inline(n, s, v, &sp, &mut p, &mut out));
                let h = p.y;
                Rc::new(Frag { node: n, kind: Kind::Anon, w, h: if c.h != FREE { c.h } else { h }, pad: [0.0; 4], kids: out.kids, base: out.base, over: out.over, clip: false, oof: out.oof, hdep: false })
            }
        }
    }

    pub fn flex_widths(&mut self, n: NodeId, s: &'a ComputedStyle) -> (f32, f32) {
        let (units, _) = self.units(n);
        let row = matches!(s.flex_direction, FlexDirection::Row | FlexDirection::RowReverse);
        let gaps = s.column_gap.px * units.len().saturating_sub(1) as f32;
        let (mut min, mut max) = (0.0f32, 0.0f32);
        for u in &units {
            let ks = self.unit_style(u);
            let (mut a, mut b) = self.unit_outer(n, u);
            if let (true, Size::Lp(l)) = (row, ks.flex_basis) {
                if !l.relative() {
                    let edge = [1, 3].iter().map(|&i| ks.border(i) + ks.padding[i].px).sum::<f32>();
                    let v = if ks.border_box { l.px.max(edge) } else { l.px + edge } + mar(ks.margin[1], 0.0) + mar(ks.margin[3], 0.0);
                    // Un elemento che non cresce non supera la sua base; uno che non cede non scende sotto.
                    if ks.flex_grow == 0.0 {
                        (a, b) = (a.min(v), b.min(v));
                    }
                    if ks.flex_shrink == 0.0 {
                        (a, b) = (a.max(v), b.max(v));
                    }
                }
            }
            if row && !s.flex_wrap {
                min += a;
                max += b;
            } else {
                min = min.max(a);
                max = if row { max + b } else { max.max(b) };
            }
        }
        if row {
            max += gaps;
            if !s.flex_wrap {
                min += gaps;
            }
        }
        (min, max)
    }

    pub fn flex(&mut self, n: NodeId, s: &'a ComputedStyle, sp: &Space, out: &mut Out) {
        out.hdep = true;
        let row = matches!(s.flex_direction, FlexDirection::Row | FlexDirection::RowReverse);
        let back = matches!(s.flex_direction, FlexDirection::RowReverse | FlexDirection::ColumnReverse);
        let (cg, rg) = (s.column_gap.resolve(sp.w), s.row_gap.resolve(sp.h.max(0.0)));
        let (gap, line_gap) = if row { (cg, rg) } else { (rg, cg) };
        let (main, cross) = if row { (sp.w, sp.h) } else { (sp.h, sp.w) };
        let (units, abs) = self.units(n);
        for k in abs {
            // Come se fosse l'unico elemento del contenitore.
            let ks = self.style(k);
            let j = match s.justify_content {
                Justify::Center | Justify::SpaceAround | Justify::SpaceEvenly => 0.5,
                Justify::End => 1.0,
                _ => 0.0,
            };
            let j = if back { 1.0 - j } else { j };
            let a = share(ks.align_self.unwrap_or(s.align_items));
            let (ax, ay) = if row { (j, a) } else { (a, j) };
            out.oof.push(Oof { node: k, x: sp.x + ax * sp.w, y: sp.y, ax, ay });
        }
        let own = out.oof.len();
        if !self.room(units.len() * size_of::<It>()) {
            return;
        }
        // Fila 1: basi e limiti.
        let mut items: Vec<It> = Vec::with_capacity(units.len());
        for u in units {
            let ks = self.unit_style(&u);
            let m = ks.margin.map(|v| mar(v, sp.w));
            let au = ks.margin.map(|v| v == Size::Auto);
            let pad = ks.padding.map(|v| v.resolve(sp.w));
            let e = [0, 1, 2, 3].map(|i| pad[i] + ks.border(i));
            let (ex, ey) = (e[1] + e[3], e[0] + e[2]);
            let align = ks.align_self.unwrap_or(s.align_items);
            let nat = match &u {
                Unit::Node(k) => self.natural(*k, ks),
                _ => None,
            };
            let border = |v: f32, edge: f32| if ks.border_box { v.max(edge) } else { v + edge };
            let mut it = It {
                u, s: ks, base: 0.0, min: 0.0, max: f32::MAX, edge: if row { ex } else { ey }, size: 0.0,
                m: if row { [m[3], m[1]] } else { [m[0], m[2]] }, c: if row { [m[0], m[2]] } else { [m[3], m[1]] },
                auto_m: if row { [au[3], au[1]] } else { [au[0], au[2]] }, auto_c: if row { [au[0], au[2]] } else { [au[3], au[1]] },
                align, frozen: false, f: None,
            };
            if row {
                let (cmin, cmax) = self.unit_widths(n, &it.u);
                let ratio = nat.and_then(|x| x.ratio).or(ks.aspect);
                // Altezza già decisa (anche perché si allunga): la larghezza segue le proporzioni.
                let fills = ks.height == Size::Auto && align == Align::Stretch && sp.h != FREE && !s.flex_wrap && it.auto_c == [false; 2];
                let tall = if fills { Some((sp.h - it.c[0] - it.c[1] - ey).max(0.0)) } else {
                    len(ks.height, sp.h).map(|h| if ks.border_box { (h - ey).max(0.0) } else { h })
                };
                let content = match (tall, ratio) {
                    (Some(h), Some(r)) => h * r,
                    _ => cmax,
                };
                let own = |l: &mut Self, v: Size| match v {
                    Size::Min => Some(cmin + ex),
                    Size::Max | Size::Fit => Some(content + ex),
                    Size::Fill => Some(sp.w - it.m[0] - it.m[1]),
                    v => {
                        let _ = &l;
                        len(v, sp.w).map(|v| border(v, ex))
                    }
                };
                let basis = own(self, ks.flex_basis);
                let width = own(self, ks.width);
                it.base = basis.or(if ks.flex_basis == Size::Auto { width } else { None }).unwrap_or(content + ex);
                let (lo, hi) = match &it.u {
                    Unit::Node(k) => self.width_limits(*k, ks, sp.w, ex),
                    _ => (0.0, f32::MAX),
                };
                it.max = if hi == f32::MAX { hi } else { hi + ex };
                let pct = |v: Size| matches!(v, Size::Lp(l) if l.relative());
                it.min = if ks.min_width != Size::Auto {
                    lo + ex
                } else if ks.clips() || (nat.is_some() && (pct(ks.width) || pct(ks.max_width))) {
                    ex
                } else {
                    // Minimo automatico: il contenuto, o la larghezza dichiarata se è più piccola.
                    let c = if nat.is_some() { content } else { cmin } + ex;
                    width.map_or(c, |w| w.min(c)).min(it.max)
                };
            } else {
                let c = self.column_cx(&it, sp, s);
                let f = self.unit_frag(n, &it.u, c);
                let hv = len(ks.height, sp.h).map(|v| border(v, ey));
                let basis = match ks.flex_basis {
                    Size::Auto => hv,
                    v => len(v, sp.h).map(|v| border(v, ey)),
                };
                // Altezza del contenuto, senza quella dichiarata.
                let natural = f.h;
                it.base = basis.unwrap_or(natural);
                let (lo, hi) = self.height_limits(ks, sp.h, ey);
                it.max = if hi == f32::MAX { hi } else { hi + ey };
                it.min = if ks.min_height != Size::Auto {
                    lo + ey
                } else if ks.clips() {
                    ey
                } else {
                    natural.min(it.max)
                };
                it.f = Some(f);
            }
            items.push(it);
        }
        // Righe.
        let mut lines: Vec<core::ops::Range<usize>> = Vec::new();
        let (mut from, mut used) = (0, 0.0);
        let limit = if main != FREE { main } else { sp.max_h };
        for i in 0..items.len() {
            let o = items[i].hyp() + items[i].outer();
            if s.flex_wrap && i > from && used + gap + o > limit + 0.01 {
                lines.push(from..i);
                (from, used) = (i, 0.0);
            }
            used += o + if i > from { gap } else { 0.0 };
        }
        if from < items.len() {
            lines.push(from..items.len());
        }
        // Misura dell'asse principale: data, o quella che serve entro i limiti del contenitore.
        let main = if main != FREE { main } else {
            let need = lines.iter().map(|r| items[r.clone()].iter().map(|i| i.hyp() + i.outer()).sum::<f32>() + gap * (r.len() - 1) as f32).fold(0.0, f32::max);
            need.min(sp.max_h).max(sp.min_h)
        };
        let mut sizes: Vec<f32> = Vec::with_capacity(lines.len());
        let mut bases: Vec<f32> = Vec::with_capacity(lines.len());
        for r in &lines {
            let line = &mut items[r.clone()];
            resolve(line, main - gap * (line.len() - 1) as f32);
            let (mut most, mut up, mut down) = (0.0f32, f32::MIN, f32::MIN);
            for it in line.iter_mut() {
                let c = if row {
                    Cx { cbw: sp.w, cbh: sp.h, w: it.size, h: FREE, shrink: true }
                } else {
                    Cx { h: it.size, ..self.column_cx(it, sp, s) }
                };
                let same = !row && it.f.as_ref().is_some_and(|f| (f.h - it.size).abs() < 0.005);
                if !same {
                    it.f = Some(self.unit_frag(n, &it.u, c));
                }
                let f = it.f.as_ref().unwrap();
                let len = if row { f.h } else { f.w };
                most = most.max(len + it.c[0] + it.c[1]);
                if row && it.align == Align::Baseline && !it.auto_c[0] && !it.auto_c[1] {
                    let b = f.base.map_or(f.h, |b| b.0);
                    (up, down) = (up.max(b + it.c[0]), down.max(f.h - b + it.c[1]));
                }
            }
            bases.push(up);
            sizes.push(most.max(up + down));
        }
        // Asse trasversale: una riga sola in `nowrap` occupa tutto il contenitore.
        let gaps = line_gap * lines.len().saturating_sub(1) as f32;
        let total = sizes.iter().sum::<f32>() + gaps;
        let room = if cross != FREE { cross } else { total.min(sp.max_h).max(sp.min_h) };
        let (mut at, mut between) = (0.0, 0.0);
        if !s.flex_wrap {
            if let Some(l) = sizes.first_mut() {
                *l = room;
            }
        } else {
            let free = room - total;
            if matches!(s.align_content, Justify::Stretch) {
                if free > 0.0 {
                    let k = sizes.len() as f32;
                    sizes.iter_mut().for_each(|l| *l += free / k);
                }
            } else {
                (at, between) = spread(s.align_content, free, sizes.len());
            }
        }
        for (li, r) in lines.iter().enumerate() {
            let h = sizes[li];
            let line = &mut items[r.clone()];
            let free = main - line.iter().map(|i| i.size + i.outer()).sum::<f32>() - gap * (line.len() - 1) as f32;
            let autos = line.iter().map(|i| i.auto_m[0] as u32 + i.auto_m[1] as u32).sum::<u32>();
            let (mut pos, space) = if autos > 0 && free > 0.0 { (0.0, 0.0) } else { spread(s.justify_content, free, line.len()) };
            let push = if autos > 0 { (free / autos as f32).max(0.0) } else { 0.0 };
            for it in line.iter_mut() {
                let auto_c = it.auto_c[0] || it.auto_c[1];
                let auto_size = if row { it.s.height == Size::Auto } else { it.s.width == Size::Auto };
                let mut f = it.f.take().unwrap();
                let want = (h - it.c[0] - it.c[1]).max(0.0);
                let now = if row { f.h } else { f.w };
                if it.align == Align::Stretch && auto_size && !auto_c && (now - want).abs() > 0.005 {
                    let edge = [0, 2].iter().map(|&i| it.s.padding[i].resolve(sp.w) + it.s.border(i)).sum::<f32>();
                    let c = if row {
                        let (lo, hi) = self.height_limits(it.s, sp.h, edge);
                        Cx { cbw: sp.w, cbh: sp.h, w: it.size, h: (want - edge).max(0.0).min(hi).max(lo) + edge, shrink: true }
                    } else {
                        let ex = it.s.padding[1].resolve(sp.w) + it.s.padding[3].resolve(sp.w) + it.s.border(1) + it.s.border(3);
                        let (lo, hi) = match &it.u {
                            Unit::Node(k) => self.width_limits(*k, it.s, sp.w, ex),
                            _ => (0.0, f32::MAX),
                        };
                        Cx { cbw: sp.w, cbh: sp.h, w: (want - ex).max(0.0).min(hi).max(lo) + ex, h: it.size, shrink: true }
                    };
                    f = self.unit_frag(n, &it.u, c);
                }
                let len = if row { f.h } else { f.w };
                let rest = h - len - it.c[0] - it.c[1];
                let off = it.c[0] + match (it.auto_c[0], it.auto_c[1]) {
                    (true, true) => (rest / 2.0).max(0.0),
                    (true, false) => rest.max(0.0),
                    (false, true) => 0.0,
                    _ if it.align == Align::Baseline && row => bases[li] - f.base.map_or(f.h, |b| b.0) - it.c[0],
                    _ if s.wrap_reverse && matches!(it.align, Align::Stretch | Align::Start) => rest,
                    _ => rest * share(it.align),
                };
                pos += it.m[0] + if it.auto_m[0] { push } else { 0.0 };
                let p = if back { main - pos - it.size } else { pos };
                let line_at = if s.wrap_reverse { room - at - h } else { at };
                let (x, y) = if row { (sp.x + p, sp.y + line_at + off) } else { (sp.x + line_at + off, sp.y + p) };
                let (dx, dy) = self.nudge(it.s, sp.w, sp.h);
                if out.base.is_none() || (row && li == 0 && it.align == Align::Baseline) {
                    let b = f.base.unwrap_or((f.h, f.h));
                    out.base = Some((y + b.0, y + b.1));
                }
                out.put(x + dx, y + dy, f);
                pos += it.size + it.m[1] + if it.auto_m[1] { push } else { 0.0 } + gap + space;
            }
            at += h + line_gap + between;
        }
        out.h = if row { if lines.is_empty() { 0.0 } else { room.max(0.0) } } else { main };
        let high = if sp.h != FREE { sp.h } else { out.h.min(sp.max_h).max(sp.min_h) };
        out.oof[..own].iter_mut().for_each(|o| o.y += o.ay * high);
    }

    /// Vincoli di un elemento di una colonna prima di sapere la sua altezza.
    fn column_cx(&mut self, it: &It<'a>, sp: &Space, s: &ComputedStyle) -> Cx {
        let mut c = Cx::fit(sp.w, sp.h);
        let nat = match &it.u {
            Unit::Node(k) => self.natural(*k, it.s).is_some(),
            _ => false,
        };
        if it.align == Align::Stretch && it.s.width == Size::Auto && !it.auto_c[0] && !it.auto_c[1] && !s.flex_wrap && !(nat && it.s.aspect.is_some() && it.s.height != Size::Auto) {
            let edge = it.s.padding[1].resolve(sp.w) + it.s.padding[3].resolve(sp.w) + it.s.border(1) + it.s.border(3);
            let (lo, hi) = match &it.u {
                Unit::Node(k) => self.width_limits(*k, it.s, sp.w, edge),
                _ => (0.0, f32::MAX),
            };
            c.w = (sp.w - it.c[0] - it.c[1] - edge).max(0.0).min(hi).max(lo) + edge;
        } else {
            // Lo spazio per adattarsi è quello che resta tolti i margini.
            c.cbw = sp.w;
        }
        c
    }
}

/// Lunghezze flessibili di una riga larga `avail` (CSS Flexbox 1 §9.7).
fn resolve(line: &mut [It], avail: f32) {
    let margins: f32 = line.iter().map(|i| i.outer()).sum();
    let grow = line.iter().map(|i| i.hyp()).sum::<f32>() + margins < avail;
    for i in line.iter_mut() {
        let k = if grow { i.s.flex_grow } else { i.s.flex_shrink };
        i.size = i.hyp();
        i.frozen = k == 0.0 || (grow && i.base > i.size) || (!grow && i.base < i.size);
    }
    let free = |line: &[It]| avail - margins - line.iter().map(|i| if i.frozen { i.size } else { i.base }).sum::<f32>();
    let first = free(line);
    // Ogni giro ne ferma almeno uno; bastano pochi giri, se non li si fa apposta.
    for _ in 0..=line.len().min(TURNS) {
        if line.iter().all(|i| i.frozen) {
            return;
        }
        let mut left = free(line);
        let factor = |i: &It| if grow { i.s.flex_grow } else { i.s.flex_shrink };
        let sum: f32 = line.iter().filter(|i| !i.frozen).map(factor).sum();
        if sum < 1.0 && (first * sum).abs() < left.abs() {
            left = first * sum;
        }
        let scaled: f32 = line.iter().filter(|i| !i.frozen).map(|i| i.s.flex_shrink * (i.base - i.edge).max(0.0)).sum();
        let mut off = 0.0;
        let mut over: Vec<f32> = Vec::with_capacity(line.len());
        for i in line.iter_mut() {
            if i.frozen {
                over.push(0.0);
                continue;
            }
            let want = i.base + if grow {
                if sum > 0.0 { left * i.s.flex_grow / sum } else { 0.0 }
            } else if scaled > 0.0 {
                left * i.s.flex_shrink * (i.base - i.edge).max(0.0) / scaled
            } else {
                0.0
            };
            i.size = want.min(i.max).max(i.min).max(i.edge);
            over.push(i.size - want);
            off += i.size - want;
        }
        for (i, v) in line.iter_mut().zip(over) {
            i.frozen |= off.abs() < 0.001 || (off > 0.0 && v > 0.0) || (off < 0.0 && v < 0.0);
        }
    }
}
