//! Percorsi (`BeginPath`): quello che si disegna fino a `EndPath` non si vede, diventa un contorno da riempire, tracciare o usare per
//! ritagliare. Le curve sono già spezzate in tratti, in punti del contesto.
use crate::dc::*;
use crate::draw::polygon;
use crate::raster::Seg;
use crate::*;

#[derive(Clone, Default)]
pub struct Path {
    on: bool,
    v: Vec<(Vec<(i32, i32)>, bool)>,
}

impl Dc {
    /// Vero se il contesto sta prendendo nota: allora `p`, in punti della superficie, non si disegna.
    pub fn record(&mut self, p: &[(i32, i32)], closed: bool) -> bool {
        let o = self.org;
        let Some(t) = self.path.as_mut().filter(|t| t.on) else { return false };
        let mut p = p.iter().map(|p| (p.0 - o.0, p.1 - o.1)).peekable();
        match t.v.last_mut() {
            Some((v, false)) if !closed && v.last() == p.peek() => v.extend(p.skip(1)),
            _ => t.v.push((p.collect(), closed)),
        }
        true
    }
    pub fn recording(&self) -> bool { self.path.as_ref().is_some_and(|t| t.on) }
}

/// Una figura con le curve, come punti.
pub fn flat(segs: &[Seg]) -> Vec<(i32, i32)> {
    let (mut v, mut at) = (Vec::new(), (0.0, 0.0));
    let mut put = |x: f32, y: f32| v.push((libm::roundf(x) as i32, libm::roundf(y) as i32));
    for s in segs {
        match *s {
            Seg::M(x, y) | Seg::L(x, y) => { put(x, y); at = (x, y); }
            Seg::C(a, b, c, d, x, y) => {
                for i in 1..=16 {
                    let (t, u) = (i as f32 / 16.0, 1.0 - i as f32 / 16.0);
                    let f = |p, a, b, q| u * u * u * p + 3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t * q;
                    put(f(at.0, a, c, x), f(at.1, b, d, y));
                }
                at = (x, y);
            }
            _ => {}
        }
    }
    v
}

fn done(h: usize) -> Option<Path> {
    let p = st(|s| s.dcs.get_mut(h).and_then(|d| d.path.take_if(|p| !p.on)));
    if p.is_none() { unsafe { SetLastError(1003) } }
    p
}
unsafe fn ink(h: usize, fill: bool, line: bool) -> i32 {
    let Some(p) = done(h) else { return 0 };
    st(|s| s.draw(h, |j, d| {
        let (mut segs, mut hit) = (Vec::new(), Rect::default());
        let all: Vec<_> = p.v.iter().map(|(v, c)| (v.iter().map(|p| (p.0 + d.org.0, p.1 + d.org.1)).collect::<Vec<_>>(), *c)).collect();
        for (v, _) in &all { segs.extend(polygon(v)); hit = hit.or(&hull(v, j.pen.1)); }
        if fill && hit.w() < 1 << 15 && hit.h() < 1 << 15 { j.pen().path(&segs, &j.brush); }
        if line { all.iter().for_each(|(v, c)| stroke(j, v, *c)); }
        hit.at(-j.org.0, -j.org.1)
    }))
}
unsafe fn region(h: usize) -> usize {
    let Some(p) = done(h) else { return 0 };
    let n: Vec<u32> = p.v.iter().map(|f| f.0.len() as u32).collect();
    let mode = st(|s| s.dcs.get(h).map_or(1, |d| d.a.fill));
    xp::inside(p.v.into_iter().flat_map(|f| f.0).collect::<Vec<_>>().as_ptr(), &n, mode == 2)
}

w! {
    fn BeginPath(h: usize) -> i32 { st(|s| s.dcs.get_mut(h).map(|d| d.path = Some(Path { on: true, v: Vec::new() })).is_some() as i32) }
    fn EndPath(h: usize) -> i32 { st(|s| s.dcs.get_mut(h).and_then(|d| d.path.as_mut()).map(|p| p.on = false).is_some() as i32) }
    fn AbortPath(h: usize) -> i32 { st(|s| s.dcs.get_mut(h).map(|d| d.path = None).is_some() as i32) }
    fn CloseFigure(h: usize) -> i32 { st(|s| s.dcs.get_mut(h).and_then(|d| d.path.as_mut()?.v.last_mut()).map(|f| f.1 = true).is_some() as i32) }
    fn FlattenPath(_h: usize) -> i32 { 1 }
    fn WidenPath(_h: usize) -> i32 { 1 }
    fn FillPath(h: usize) -> i32 { ink(h, true, false) }
    fn StrokePath(h: usize) -> i32 { ink(h, false, true) }
    fn StrokeAndFillPath(h: usize) -> i32 { ink(h, true, true) }
    fn PathToRegion(h: usize) -> usize { region(h) }
    fn SelectClipPath(h: usize, how: i32) -> i32 { let g = region(h); if g == 0 { return 0; } ExtSelectClipRgn(h, g, how); DeleteObject(g); 1 }
    fn GetPath(h: usize, p: *mut (i32, i32), k: *mut u8, room: i32) -> i32 {
        let v: Vec<_> = st(|s| s.dcs.get(h).and_then(|d| Some(d.path.as_ref()?.v.iter().flat_map(|(v, c)| v.iter().enumerate().map(move |(i, q)| (d.back(q.0, q.1), if i == 0 { 6 } else { 2 | (*c && i + 1 == v.len()) as u8 }))).collect()))).unwrap_or_default();
        if room == 0 { return v.len() as i32; }
        if (room as usize) < v.len() { return -1; }
        for (i, (q, t)) in v.iter().enumerate() { *p.add(i) = *q; *k.add(i) = *t; }
        v.len() as i32
    }
    fn PolyBezierTo(h: usize, p: *const (i32, i32), n: u32) -> i32 {
        let mut v = alloc::vec![(0, 0)];
        GetCurrentPositionEx(h, &mut v[0]);
        v.extend((0..n as usize).map(|i| *p.add(i)));
        let q = v[v.len() - 1];
        PolyBezier(h, v.as_ptr(), n + 1);
        MoveToEx(h, q.0, q.1, core::ptr::null_mut())
    }
}
