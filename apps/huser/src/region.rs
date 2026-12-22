//! Rettangoli di Windows (`RECT`: i lati destro e basso sono fuori) e insiemi di rettangoli separati.
use alloc::vec::Vec;

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Rect {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

impl Rect {
    pub const fn new(l: i32, t: i32, r: i32, b: i32) -> Rect {
        Rect { l, t, r, b }
    }
    pub const fn size(w: i32, h: i32) -> Rect {
        Rect::new(0, 0, w, h)
    }
    pub fn w(&self) -> i32 {
        self.r - self.l
    }
    pub fn h(&self) -> i32 {
        self.b - self.t
    }
    pub fn empty(&self) -> bool {
        self.r <= self.l || self.b <= self.t
    }
    pub fn has(&self, x: i32, y: i32) -> bool {
        x >= self.l && x < self.r && y >= self.t && y < self.b
    }
    pub fn and(&self, o: &Rect) -> Rect {
        let r = Rect::new(self.l.max(o.l), self.t.max(o.t), self.r.min(o.r), self.b.min(o.b));
        if r.empty() { Rect::default() } else { r }
    }
    /// Il più piccolo che li contiene tutti e due.
    pub fn or(&self, o: &Rect) -> Rect {
        match (self.empty(), o.empty()) {
            (true, _) => *o,
            (_, true) => *self,
            _ => Rect::new(self.l.min(o.l), self.t.min(o.t), self.r.max(o.r), self.b.max(o.b)),
        }
    }
    pub fn at(&self, dx: i32, dy: i32) -> Rect {
        Rect::new(self.l.saturating_add(dx), self.t.saturating_add(dy), self.r.saturating_add(dx), self.b.saturating_add(dy))
    }
    pub fn grow(&self, dx: i32, dy: i32) -> Rect {
        Rect::new(self.l - dx, self.t - dy, self.r + dx, self.b + dy)
    }
    /// Con i lati in ordine.
    pub fn norm(&self) -> Rect {
        Rect::new(self.l.min(self.r), self.t.min(self.b), self.l.max(self.r), self.t.max(self.b))
    }
}

/// Oltre questi pezzi una zona da ridisegnare diventa il rettangolo che la contiene.
const MANY: usize = 128;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Region(pub Vec<Rect>);

impl Region {
    pub fn of(r: Rect) -> Region {
        Region(if r.empty() { Vec::new() } else { Vec::from([r]) })
    }
    pub fn empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn bounds(&self) -> Rect {
        self.0.iter().fold(Rect::default(), |a, r| a.or(r))
    }
    pub fn has(&self, x: i32, y: i32) -> bool {
        self.0.iter().any(|r| r.has(x, y))
    }
    pub fn shift(&mut self, dx: i32, dy: i32) {
        self.0.iter_mut().for_each(|r| *r = r.at(dx, dy));
    }
    pub fn clip(&mut self, c: &Rect) {
        self.0.iter_mut().for_each(|r| *r = r.and(c));
        self.0.retain(|r| !r.empty());
    }
    pub fn sub(&mut self, c: &Rect) {
        if c.empty() || !self.0.iter().any(|r| !r.and(c).empty()) {
            return;
        }
        for r in core::mem::take(&mut self.0) {
            let i = r.and(c);
            if i.empty() {
                self.0.push(r);
                continue;
            }
            let parts = [Rect::new(r.l, r.t, r.r, i.t), Rect::new(r.l, i.t, i.l, i.b), Rect::new(i.r, i.t, r.r, i.b), Rect::new(r.l, i.b, r.r, r.b)];
            self.0.extend(parts.into_iter().filter(|p| !p.empty()));
        }
    }
    pub fn add(&mut self, r: Rect) {
        if r.empty() || self.0.iter().any(|x| x.and(&r) == r) {
            return;
        }
        self.sub(&r);
        self.0.push(r);
        if self.0.len() > MANY {
            self.0 = Vec::from([self.bounds()]);
        }
    }
    pub fn and(&self, o: &Region) -> Region {
        Region(self.0.iter().flat_map(|a| o.0.iter().map(move |b| a.and(b))).filter(|r| !r.empty()).collect())
    }
    pub fn less(&mut self, o: &Region) {
        o.0.iter().for_each(|r| self.sub(r));
    }
    /// 1 vuota, 2 un rettangolo, 3 di più: come lo dicono le funzioni di Windows.
    pub fn kind(&self) -> i32 {
        self.0.len().min(2) as i32 + 1
    }
}
