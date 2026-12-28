//! L'aspetto dei controlli: quello di HaikuOS di giorno (docs/manuale-design.md), uguale per i nostri e per chi disegna
//! i suoi con `DrawFrameControl` e `DrawEdge`.
use crate::dc::Job;
use crate::draw::*;
use crate::*;

pub const LINE: u32 = 0xC9_CBCF;
pub const DARK: u32 = 0x9F_A4AB;
pub const FACE: u32 = 0xF3_F1EE;
pub const PAPER: u32 = 0xFF_FFFF;
pub const BLUE: u32 = 0x2B_59E8;
pub const INK: u32 = 0x0D_1B2E;
pub const GREY: u32 = 0x6E_7681;

/// Com'è un controllo adesso.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct How {
    pub off: bool,
    pub down: bool,
    pub hot: bool,
    pub focus: bool,
    /// 0 no, 1 sì, 2 a metà.
    pub on: u8,
    /// Il pulsante che risponde a Invio.
    pub main: bool,
}

fn rr(r: Rect, k: f32, g: f32) -> Vec<raster::Seg> {
    let [x0, y0, x1, y1] = [r.l as f32 + g, r.t as f32 + g, r.r as f32 - g, r.b as f32 - g];
    round(x0, y0, x1, y1, (k - g).max(0.0), (k - g).max(0.0))
}
/// Un rettangolo tondo con il suo bordo.
pub fn slab(p: &Pen, r: Rect, k: f32, fill: u32, edge: u32, w: f32) {
    p.path(&rr(r, k, 0.0), &Ink::Solid(edge));
    p.path(&rr(r, k, w), &Ink::Solid(fill));
}
/// Lo stesso, con dentro un colore del programma.
pub fn ring(p: &Pen, r: Rect, k: f32, fill: &Ink, edge: u32) {
    p.path(&rr(r, k, 0.0), &Ink::Solid(edge));
    p.path(&rr(r, k, 1.0), fill);
}
/// Solo il contorno, di un punto.
pub fn outline(p: &Pen, r: Rect, c: u32) {
    let (a, b, x, y) = (r.l, r.t, r.r - 1, r.b - 1);
    p.thick(&[(a + 2, b), (x - 2, b), (x, b + 2), (x, y - 2), (x - 2, y), (a + 2, y), (a, y - 2), (a, b + 2)], true, 1, &Ink::Solid(c));
}
fn plain<'a>(j: &'a Job) -> Pen<'a> {
    Pen { rop: 13, ..j.pen() }
}

/// Un pulsante; il testo lo scrive chi chiama, del colore che dà.
pub fn button(j: &Job, r: Rect, h: How) -> u32 {
    let p = plain(j);
    let fill = match h {
        How { off: true, .. } => FACE,
        How { main: true, down: true, .. } => 0x1F_45BD,
        How { main: true, .. } => BLUE,
        How { down: true, .. } => 0xDD_DEE0,
        _ => PAPER,
    };
    let edge = if h.off { LINE } else if h.main && !h.off { fill } else if h.focus { BLUE } else { DARK };
    slab(&p, r, 6.0, fill, edge, if h.focus && !h.main { 2.0 } else { 1.0 });
    if h.focus && h.main {
        slab(&p, r.grow(-2, -2), 4.0, fill, PAPER, 1.0);
    }
    if h.off { GREY } else if h.main { PAPER } else { INK }
}
/// La casella da spuntare o il tondo da scegliere, in un quadrato di 16.
pub fn check(j: &Job, r: Rect, round: bool, h: How) {
    let p = plain(j);
    let n = r.w().min(r.h()).min(16);
    let q = Rect::size(n, n).at(r.l + (r.w() - n) / 2, r.t + (r.h() - n) / 2);
    let k = if round { n as f32 / 2.0 } else { 4.0 };
    let full = h.on != 0 && !h.off;
    slab(&p, q, k, if full { BLUE } else if h.off { FACE } else { PAPER }, if full { BLUE } else if h.focus { BLUE } else { DARK }, if h.focus && !full { 2.0 } else { 1.0 });
    let c = Ink::Solid(if h.off { GREY } else { PAPER });
    match (h.on, round) {
        (0, _) => {}
        (_, true) => p.path(&rr(q, n as f32 / 2.0, n as f32 / 3.2), &c),
        (2, _) => p.fill(Rect::new(q.l + 4, q.t + n / 2 - 1, q.r - 4, q.t + n / 2 + 1), &c),
        _ => p.thick(&[(q.l + n / 4, q.t + n / 2), (q.l + n * 7 / 16, q.b - n * 5 / 16 - 1), (q.r - n / 4 - 1, q.t + n * 5 / 16)], false, 2, &c),
    }
}
/// Una freccia: 0 su, 1 giù, 2 a sinistra, 3 a destra.
pub fn arrow(j: &Job, r: Rect, way: u8, c: u32) {
    let (x, y, n) = ((r.l + r.r) / 2, (r.t + r.b) / 2, (r.w().min(r.h()) / 4).clamp(2, 4));
    let v = match way {
        0 => [(x - n, y + n / 2), (x, y - n / 2), (x + n, y + n / 2)],
        1 => [(x - n, y - n / 2), (x, y + n / 2), (x + n, y - n / 2)],
        2 => [(x + n / 2, y - n), (x - n / 2, y), (x + n / 2, y + n)],
        _ => [(x - n / 2, y - n), (x + n / 2, y), (x - n / 2, y + n)],
    };
    plain(j).thick(&v, false, 2, &Ink::Solid(c));
}
/// Il segno di una voce scelta.
pub fn tick(j: &Job, o: Rect, c: u32) {
    let n = o.w().min(o.h()) / 4;
    plain(j).thick(&[(o.l + n, o.t + o.h() / 2), (o.l + o.w() / 2 - 1, o.b - n - 1), (o.r - n, o.t + n)], false, 2, &Ink::Solid(c));
}
/// Il fondo di una casella di testo o di un elenco.
pub fn field(j: &Job, r: Rect, h: How) {
    slab(&plain(j), r, 4.0, if h.off { FACE } else { PAPER }, if h.focus { BLUE } else if h.off { LINE } else { DARK }, if h.focus { 2.0 } else { 1.0 });
}

w! {
    fn DrawEdge(h: usize, r: *mut Rect, edge: u32, f: u32) -> i32 {
        let mut q = *r;
        let ok = st(|s| s.draw(h, |j, d| {
            let all = d.r(q.l, q.t, q.r, q.b);
            // I due fili di Windows, chiaro e scuro, qui sono uno solo.
            let (outer, inner) = (edge & 3 != 0, edge & 12 != 0);
            let c = Ink::Solid(if edge & 2 != 0 { DARK } else { LINE });
            let n = outer as i32 + inner as i32;
            let line = all.at(j.org.0, j.org.1);
            let p = plain(j);
            if f & 0x800 != 0 { p.fill(line, &Ink::Solid(FACE)); }
            if n > 0 {
                for (bit, l) in [(1, Rect { r: line.l + 1, ..line }), (2, Rect { b: line.t + 1, ..line }), (4, Rect { l: line.r - 1, ..line }), (8, Rect { t: line.b - 1, ..line })] {
                    if f & bit != 0 { p.fill(l, &c); }
                }
            }
            if f & 1 != 0 { q.l += n; }
            if f & 2 != 0 { q.t += n; }
            if f & 4 != 0 { q.r -= n; }
            if f & 8 != 0 { q.b -= n; }
            all
        }));
        if f & 0x2000 != 0 { *r = q; }
        ok
    }
    fn DrawFrameControl(h: usize, r: *const Rect, kind: u32, st_: u32) -> i32 {
        let r = *r;
        let how = How { off: st_ & 0x100 != 0, down: st_ & 0x200 != 0, on: (st_ & 0x400 != 0) as u8, ..How::default() };
        st(|s| s.draw(h, |j, d| {
            let q = d.r(r.l, r.t, r.r, r.b);
            let o = q.at(j.org.0, j.org.1);
            let c = if how.off { GREY } else { INK };
            match (kind, st_ & 0x1F) {
                (4, 0..=3) => check(j, o, false, how),
                (4, 4..=7) => check(j, o, true, how),
                (4, 8..=15) => check(j, o, false, How { on: how.on * 2, ..how }),
                (3, k @ 0..=3) => { button(j, o, how); arrow(j, o, [0, 1, 2, 3][k as usize], c); }
                (3, 5) => { button(j, o, how); arrow(j, o, 1, c); }
                (2 | 5, 0) => arrow(j, o, 3, c),
                (2 | 5, 1) => { plain(j).fill(o, &Ink::Solid(PAPER)); tick(j, o, c); }
                (2 | 5, _) => plain(j).path(&rr(o, 99.0, o.w().min(o.h()) as f32 / 3.0), &Ink::Solid(c)),
                // I tasti del titolo: chiudi, riduci, tutto schermo, com'era.
                (1, k @ 0..=3) => {
                    if st_ & 0x4000 == 0 { button(j, o, how); }
                    let (x, y, n) = ((o.l + o.r) / 2, (o.t + o.b) / 2, (o.w().min(o.h()) / 4).clamp(2, 5));
                    let lines: &[&[(i32, i32)]] = &match k { 0 => [&[(x - n, y - n), (x + n, y + n)][..], &[(x - n, y + n), (x + n, y - n)]], 1 => [&[(x - n, y), (x + n, y)][..], &[]], _ => [&[(x - n, y - n), (x + n, y - n), (x + n, y + n), (x - n, y + n), (x - n, y - n)][..], &[]] };
                    lines.iter().filter(|l| !l.is_empty()).for_each(|l| plain(j).thick(l, false, 1, &Ink::Solid(c)));
                }
                _ => { button(j, o, how); }
            }
            q
        }))
    }
}
