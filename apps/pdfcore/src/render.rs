//! L'interprete dei flussi di contenuto: disegna sulla tela e tiene nota delle lettere.
use crate::canvas::{bounds, stroke, Blend, Canvas, Ink};
use crate::color::{rgb, sqrt, Func, Space};
use crate::font::Font;
use crate::glyphs::apply;
use crate::image;
use crate::obj::{get, Dict, File, Lex, Obj};
use crate::{Char, Doc};
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use hdraw::raster::Seg;

pub type Matrix = [f32; 6];
pub const ID: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `m` poi `n`.
pub fn then(m: &Matrix, n: &Matrix) -> Matrix {
    let (a, b) = (apply(&[n[0], n[1], n[2], n[3], 0.0, 0.0], m[0], m[1]), apply(&[n[0], n[1], n[2], n[3], 0.0, 0.0], m[2], m[3]));
    let t = apply(n, m[4], m[5]);
    [a.0, a.1, b.0, b.1, t.0, t.1]
}

fn invert(m: &Matrix) -> Option<Matrix> {
    let det = m[0] * m[3] - m[1] * m[2];
    if det.abs() < 1e-12 {
        return None;
    }
    let (a, b, c, d) = (m[3] / det, -m[1] / det, -m[2] / det, m[0] / det);
    Some([a, b, c, d, -(a * m[4] + c * m[5]), -(b * m[4] + d * m[5])])
}

#[derive(Clone)]
struct Paint {
    space: Rc<Space>,
    color: u32,
    pattern: Option<Obj>,
}

#[derive(Clone)]
struct State {
    ctm: Matrix,
    fill: Paint,
    line: Paint,
    ink: Ink,
    line_alpha: f32,
    width: f32,
    cap: i64,
    dash: Rc<Vec<f32>>,
    phase: f32,
    font: Option<Rc<Font>>,
    size: f32,
    spacing: f32,
    word: f32,
    stretch: f32,
    leading: f32,
    rise: f32,
    mode: i64,
}

pub struct Render<'a> {
    pub doc: &'a Doc,
    pub canvas: Canvas,
    /// Le lettere trovate, in pixel della tela.
    pub chars: Vec<Char>,
    pub text: String,
    /// Operazioni fatte: un file cattivo non blocca l'app.
    ops: u32,
    /// Matrice della pagina: per i motivi, che non seguono `cm`.
    base: Matrix,
    /// Servono solo le lettere: le immagini non si decodificano.
    pub solo_testo: bool,
}

const MAX_OPS: u32 = 3_000_000;

impl<'a> Render<'a> {
    pub fn new(doc: &'a Doc, canvas: Canvas) -> Self {
        Render { doc, canvas, chars: Vec::new(), text: String::new(), ops: 0, base: ID, solo_testo: false }
    }

    fn state(&self, ctm: Matrix) -> State {
        let black = Paint { space: Rc::new(Space::Gray), color: 0, pattern: None };
        State {
            ctm,
            fill: black.clone(),
            line: black,
            ink: Ink { alpha: 1.0, blend: Blend::Normal, clip: None, soft: None },
            line_alpha: 1.0,
            width: 1.0,
            cap: 0,
            dash: Rc::new(Vec::new()),
            phase: 0.0,
            font: None,
            size: 1.0,
            spacing: 0.0,
            word: 0.0,
            stretch: 1.0,
            leading: 0.0,
            rise: 0.0,
            mode: 0,
        }
    }

    /// Disegna un contenuto di pagina con la sua matrice.
    pub fn page(&mut self, content: &[u8], res: &Dict, ctm: Matrix) {
        self.base = ctm;
        let gs = self.state(ctm);
        self.run(content, res, gs, 0);
    }

    /// L'aspetto di un'annotazione, già posato.
    pub fn form_at(&mut self, form: &Obj, ctm: Matrix) {
        let gs = self.state(ctm);
        self.form(form, &Dict::new(), gs, 0);
    }

    fn file(&self) -> &'a File {
        &self.doc.file
    }

    /// La risorsa `name` della categoria `cat` (e il riferimento, per tenerla da parte).
    fn resource(&self, res: &Dict, cat: &str, name: &[u8]) -> Obj {
        let c = self.file().key(res, cat);
        c.dict().and_then(|d| d.iter().find(|e| e.0 == name).map(|e| e.1.clone())).unwrap_or_default()
    }

    fn scale_of(m: &Matrix) -> f32 {
        sqrt((m[0] * m[3] - m[1] * m[2]).abs())
    }

    fn fill_path(&mut self, gs: &State, path: &[Seg], even_odd: bool, res: &Dict, depth: u8) {
        if let Some(p) = gs.fill.pattern.clone() {
            let clip = self.canvas.clip(&gs.ink.clip, path, even_odd);
            let mut g = gs.clone();
            g.ink.clip = Some(clip);
            self.pattern(&g, &p, res, depth);
            return;
        }
        if let Some(mut m) = self.canvas.cover(path, even_odd) {
            // I rettangoli sottilissimi (filetti, tabelle) restano visibili.
            if path.len() == 5 && m.a.iter().all(|&a| a < 80) {
                m.a.iter_mut().for_each(|a| *a = a.saturating_mul(3));
            }
            let c = gs.fill.color;
            self.canvas.mask(&m, &gs.ink, &mut |_, _| Some(c));
        }
    }

    fn stroke_path(&mut self, gs: &State, path: &[Seg]) {
        let k = Self::scale_of(&gs.ctm);
        let dash: Vec<f32> = gs.dash.iter().map(|d| d * k).collect();
        let outline = stroke(path, gs.width * k, gs.cap, &dash, gs.phase * k);
        if let Some(m) = self.canvas.cover(&outline, false) {
            let mut ink = gs.ink.clone();
            ink.alpha = gs.line_alpha;
            let c = gs.line.color;
            self.canvas.mask(&m, &ink, &mut |_, _| Some(c));
        }
    }

    /// Sfumature a funzione, assiali e radiali (tipi 1-3); le maglie (4-7) come tinta di mezzo.
    fn shading(&mut self, gs: &State, sh: &Obj, m: &Matrix, res: &Dict) {
        let f = self.file();
        let o = f.resolve(sh);
        let Some(d) = o.dict() else { return };
        let Some(inv) = invert(m) else { return };
        let space = Space::load(f, &f.key(d, "ColorSpace"), res, 0);
        let kind = f.key(d, "ShadingType").int();
        let nums = |k: &str| -> Vec<f32> { f.key(d, k).arr().iter().map(|o| f.resolve(o).num() as f32).collect() };
        let c = nums("Coords");
        let func = Func::load(f, get(d, "Function"), 0);
        let dom = nums("Domain");
        let (t0, t1) = (dom.first().copied().unwrap_or(0.0), dom.get(1).copied().unwrap_or(1.0));
        let lut: Vec<u32> = (0..256).map(|i| func.as_ref().map_or(0x80_8080, |f| space.color(&f.eval(&[t0 + (t1 - t0) * i as f32 / 255.0])))).collect();
        let ext = f.key(d, "Extend");
        let ext = [ext.arr().first().is_some_and(|o| o.num() != 0.0), ext.arr().get(1).is_some_and(|o| o.num() != 0.0)];
        let mut whole = alloc::vec![Seg::M(0.0, 0.0)];
        let (w, h) = (self.canvas.w as f32, self.canvas.h as f32);
        whole.extend([Seg::L(w, 0.0), Seg::L(w, h), Seg::L(0.0, h), Seg::Z]);
        let Some(mask) = self.canvas.cover(&whole, false) else { return };
        if kind == 1 {
            // Colore calcolato punto per punto (le righe e i coni di Skia).
            let sm = f.key(d, "Matrix");
            let sm: Matrix = if sm.arr().len() == 6 { core::array::from_fn(|i| sm.arr()[i].num() as f32) } else { ID };
            let Some(inv) = invert(&then(&sm, m)) else { return };
            let dom = if dom.len() == 4 { dom } else { alloc::vec![0.0, 1.0, 0.0, 1.0] };
            let mut left = 400_000u32;
            let mut last = 0;
            return self.canvas.mask(&mask, &gs.ink, &mut |x, y| {
                let (x, y) = apply(&inv, x as f32 + 0.5, y as f32 + 0.5);
                if x < dom[0] || x > dom[1] || y < dom[2] || y > dom[3] {
                    return None;
                }
                // Oltre il tetto si ripete l'ultimo colore: un file cattivo non ferma l'app.
                if left > 0 {
                    left -= 1;
                    last = func.as_ref().map_or(0x80_8080, |f| space.color(&f.eval(&[x, y])));
                }
                Some(last)
            });
        }
        self.canvas.mask(&mask, &gs.ink, &mut |x, y| {
            let (x, y) = apply(&inv, x as f32 + 0.5, y as f32 + 0.5);
            let t = if kind == 2 && c.len() >= 4 {
                let (dx, dy) = (c[2] - c[0], c[3] - c[1]);
                ((x - c[0]) * dx + (y - c[1]) * dy) / (dx * dx + dy * dy).max(1e-9)
            } else if kind == 3 && c.len() >= 6 {
                // Il cerchio più grande che passa per il punto.
                let (dx, dy, dr) = (c[3] - c[0], c[4] - c[1], c[5] - c[2]);
                let (px, py) = (x - c[0], y - c[1]);
                let a = dx * dx + dy * dy - dr * dr;
                let b = px * dx + py * dy + c[2] * dr;
                let cc = px * px + py * py - c[2] * c[2];
                let ok = |t: f32| c[2] + t * dr >= 0.0 && (t >= 0.0 || ext[0]) && (t <= 1.0 || ext[1]);
                if a.abs() < 1e-6 {
                    Some(cc / (2.0 * b)).filter(|&t| ok(t))?
                } else {
                    let disc = b * b - a * cc;
                    if disc < 0.0 {
                        return None;
                    }
                    let (p, q) = ((b + sqrt(disc)) / a, (b - sqrt(disc)) / a);
                    let (hi, lo) = if p > q { (p, q) } else { (q, p) };
                    [hi, lo].into_iter().find(|&t| ok(t))?
                }
            } else {
                0.5
            };
            if (t < 0.0 && !ext[0]) || (t > 1.0 && !ext[1]) {
                return None;
            }
            Some(lut[(t.clamp(0.0, 1.0) * 255.0) as usize])
        });
    }

    /// Riempie il ritaglio con un motivo: sfumatura (tipo 2) o piastrelle (tipo 1).
    fn pattern(&mut self, gs: &State, p: &Obj, res: &Dict, depth: u8) {
        let f = self.file();
        let o = f.resolve(p);
        let Some(d) = o.dict() else { return };
        let mm = f.key(d, "Matrix");
        let m: Matrix = if mm.arr().len() == 6 { core::array::from_fn(|i| mm.arr()[i].num() as f32) } else { ID };
        let m = then(&m, &self.base);
        if f.key(d, "PatternType").int() == 2 {
            let sh = f.key(d, "Shading");
            return self.shading(gs, &sh, &m, res);
        }
        let Some(data) = f.stream_data(&o) else { return };
        let bb = f.key(d, "BBox");
        let bb: [f32; 4] = core::array::from_fn(|i| bb.arr().get(i).map_or(0.0, |o| o.num() as f32));
        let (xs, ys) = (f.key(d, "XStep").num().abs() as f32, f.key(d, "YStep").num().abs() as f32);
        let Some(inv) = invert(&m) else { return };
        if xs < 0.01 || ys < 0.01 || depth > 4 {
            return;
        }
        // Le piastrelle che toccano la tela.
        let (w, h) = (self.canvas.w as f32, self.canvas.h as f32);
        let pts = [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)].map(|p| apply(&inv, p.0, p.1));
        let (x0, x1) = pts.iter().fold((f32::MAX, f32::MIN), |a, p| (a.0.min(p.0), a.1.max(p.0)));
        let (y0, y1) = pts.iter().fold((f32::MAX, f32::MIN), |a, p| (a.0.min(p.1), a.1.max(p.1)));
        let lo = |v: f32, s: f32, b: f32| crate::color::floor((v - b) / s) as i32;
        let (i0, i1) = (lo(x0, xs, bb[2]), lo(x1, xs, bb[0]) + 1);
        let (j0, j1) = (lo(y0, ys, bb[3]), lo(y1, ys, bb[1]) + 1);
        if (i1 - i0) as i64 * (j1 - j0) as i64 > 3000 {
            return;
        }
        let pres = f.key(d, "Resources").dict().map(|d| (**d).clone()).unwrap_or_default();
        let colored = f.key(d, "PaintType").int() == 1;
        for j in j0..=j1 {
            for i in i0..=i1 {
                let ctm = then(&[1.0, 0.0, 0.0, 1.0, i as f32 * xs, j as f32 * ys], &m);
                let mut g = self.state(ctm);
                g.ink = gs.ink.clone();
                if !colored {
                    g.fill.color = gs.fill.color;
                    g.line.color = gs.fill.color;
                }
                self.run(&data, &pres, g, depth + 1);
            }
        }
    }

    /// Il quadrato unitario di un'immagine non tocca il riquadro che si disegna.
    fn outside(&self, m: &Matrix) -> bool {
        let q = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|p| apply(m, p.0, p.1));
        q.iter().all(|p| p.0 <= 0.0) || q.iter().all(|p| p.1 <= 0.0) || q.iter().all(|p| p.0 >= self.canvas.w as f32) || q.iter().all(|p| p.1 >= self.canvas.h as f32)
    }

    fn image(&mut self, gs: &State, img: &image::Image) {
        // Il quadrato unitario; la prima riga dell'immagine sta in alto (v = 1).
        let m = &gs.ctm;
        let Some(inv) = invert(m) else { return };
        let quad = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|p| apply(m, p.0, p.1));
        let path = [Seg::M(quad[0].0, quad[0].1), Seg::L(quad[1].0, quad[1].1), Seg::L(quad[2].0, quad[2].1), Seg::L(quad[3].0, quad[3].1), Seg::Z];
        let Some(mask) = self.canvas.cover(&path, false) else { return };
        // Rimpicciolendo si fa la media di più campioni, se no le scansioni si spezzano.
        let step_x = img.w as f32 * sqrt(inv[0] * inv[0] + inv[2] * inv[2]);
        let step_y = img.h as f32 * sqrt(inv[1] * inv[1] + inv[3] * inv[3]);
        let n = (step_x.max(step_y) as i32).clamp(1, 4);
        let (iw, ih) = (img.w as f32, img.h as f32);
        let fill = gs.fill.color;
        for y in mask.oy..mask.oy + mask.h {
            for x in mask.ox..mask.ox + mask.w {
                if x < 0 || y < 0 || x >= self.canvas.w || y >= self.canvas.h {
                    continue;
                }
                let cov = mask.a[((y - mask.oy) * mask.w + x - mask.ox) as usize] as u32;
                if cov == 0 {
                    continue;
                }
                let (mut a, mut r, mut g, mut b) = (0, 0, 0, 0);
                for sy in 0..n {
                    for sx in 0..n {
                        let (u, v) = apply(&inv, x as f32 + (sx as f32 + 0.5) / n as f32, y as f32 + (sy as f32 + 0.5) / n as f32);
                        let px = img.px[((1.0 - v) * ih).clamp(0.0, ih - 1.0) as usize * img.w + (u * iw).clamp(0.0, iw - 1.0) as usize];
                        let pa = px >> 24;
                        a += pa;
                        r += ((px >> 16) & 255) * pa;
                        g += ((px >> 8) & 255) * pa;
                        b += (px & 255) * pa;
                    }
                }
                if a == 0 {
                    continue;
                }
                let color = if img.stencil { fill } else { (r / a) << 16 | (g / a) << 8 | b / a };
                let i = (y * self.canvas.w + x) as usize;
                self.canvas.put(i, color, crate::canvas::mul(cov, a / (n * n) as u32), &gs.ink);
            }
        }
    }

    /// Un XObject «Form», con la sua matrice e il suo riquadro.
    fn form(&mut self, o: &Obj, res: &Dict, mut gs: State, depth: u8) {
        let f = self.file();
        let o = f.resolve(o);
        let (Some(d), Some(data)) = (o.dict(), f.stream_data(&o)) else { return };
        let m = f.key(d, "Matrix");
        if m.arr().len() == 6 {
            let m: Matrix = core::array::from_fn(|i| m.arr()[i].num() as f32);
            gs.ctm = then(&m, &gs.ctm);
        }
        let bb = f.key(d, "BBox");
        if bb.arr().len() == 4 {
            let b: [f32; 4] = core::array::from_fn(|i| bb.arr()[i].num() as f32);
            let q = [(b[0], b[1]), (b[2], b[1]), (b[2], b[3]), (b[0], b[3])].map(|p| apply(&gs.ctm, p.0, p.1));
            let path = [Seg::M(q[0].0, q[0].1), Seg::L(q[1].0, q[1].1), Seg::L(q[2].0, q[2].1), Seg::L(q[3].0, q[3].1), Seg::Z];
            // Il riquadro che contiene tutta la tela non ritaglia niente.
            let all = bounds(&path).is_some_and(|b| b.0 <= 0.0 && b.1 <= 0.0 && b.2 >= self.canvas.w as f32 && b.3 >= self.canvas.h as f32);
            if !all || q[0].0 != q[3].0 && q[0].1 != q[1].1 {
                gs.ink.clip = Some(self.canvas.clip(&gs.ink.clip, &path, false));
            }
        }
        let own = f.key(d, "Resources").dict().map(|d| (**d).clone());
        let res = own.as_ref().unwrap_or(res);
        // I motivi dentro la forma si misurano dal suo spazio.
        let base = core::mem::replace(&mut self.base, gs.ctm);
        let group = f.key(d, "Group").dict().is_some_and(|g| get(g, "S").name() == b"Transparency");
        if group && (gs.ink.alpha < 1.0 || gs.ink.blend != Blend::Normal || gs.ink.soft.is_some()) && depth < 8 {
            // Il gruppo si disegna a parte e si posa tutto insieme.
            let outer = gs.ink.clone();
            gs.ink = Ink { alpha: 1.0, blend: Blend::Normal, clip: outer.clip.clone(), soft: None };
            gs.line_alpha = 1.0;
            let blank = Canvas::new(self.canvas.w, self.canvas.h, 0);
            let page = core::mem::replace(&mut self.canvas, blank);
            self.run(&data, res, gs, depth + 1);
            let top = core::mem::replace(&mut self.canvas, page);
            self.canvas.over(&top, &outer);
        } else {
            self.run(&data, res, gs, depth + 1);
        }
        self.base = base;
    }

    /// Maschera morbida di un `ExtGState`.
    fn soft_mask(&mut self, gs: &State, sm: &Dict, res: &Dict, depth: u8) -> Option<Rc<Vec<u8>>> {
        let f = self.file();
        if depth > 4 {
            return None;
        }
        let lum = f.key(sm, "S").name() == b"Luminosity";
        let mut g = self.state(gs.ctm);
        g.ink.clip = gs.ink.clip.clone();
        let blank = Canvas::new(self.canvas.w, self.canvas.h, if lum { 0xFF00_0000 } else { 0 });
        let page = core::mem::replace(&mut self.canvas, blank);
        let text = self.chars.len();
        self.form(get(sm, "G"), res, g, depth + 1);
        self.chars.truncate(text);
        let m = core::mem::replace(&mut self.canvas, page);
        Some(Rc::new(m.px.iter().map(|&p| if lum { ((((p >> 16) & 255) * 77 + ((p >> 8) & 255) * 150 + (p & 255) * 29) >> 8) as u8 } else { (p >> 24) as u8 }).collect()))
    }

    fn show(&mut self, gs: &State, tm: &mut Matrix, s: &[u8], res: &Dict, depth: u8, clip_text: &mut Vec<Seg>) {
        let Some(font) = gs.font.clone() else { return };
        for g in font.glyphs(s) {
            self.ops += 1;
            let trm = then(&[gs.size * gs.stretch, 0.0, 0.0, gs.size, 0.0, gs.rise], &then(tm, &gs.ctm));
            // La lettera: dove sta, per cercare e copiare.
            let (a, b) = (apply(&trm, 0.0, -0.2), apply(&trm, g.w.max(0.1), 0.8));
            if !g.text.is_empty() {
                let r = [a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)];
                if r[2] > -50.0 && r[3] > -50.0 && r[0] < self.canvas.w as f32 + 50.0 && r[1] < self.canvas.h as f32 + 50.0 {
                    self.chars.push(Char { at: self.text.len() as u32, len: g.text.len() as u8, r });
                    self.text.push_str(&g.text);
                }
            }
            let visible = gs.mode != 3 && gs.mode != 7;
            if let Some((_, fm, fres)) = &font.type3 {
                if let (true, Some(proc_)) = (visible && depth < 6, font.type3_proc(g.code)) {
                    let mut st = gs.clone();
                    st.ctm = then(fm, &trm);
                    st.font = None;
                    let fres = if fres.is_empty() { res } else { fres };
                    if let Some(data) = self.file().stream_data(&proc_) {
                        self.run(&data, fres, st, depth + 1);
                    }
                }
            } else if visible {
                let mut path = (*font.outline(g.code, g.w)).clone();
                for s in &mut path {
                    let t = |x: &mut f32, y: &mut f32| (*x, *y) = apply(&trm, *x, *y);
                    match s {
                        Seg::M(x, y) | Seg::L(x, y) => t(x, y),
                        Seg::Q(a, b, x, y) => (t(a, b), t(x, y)).1,
                        Seg::C(a, b, c, d, x, y) => (t(a, b), t(c, d), t(x, y)).2,
                        Seg::Z => {}
                    }
                }
                if matches!(gs.mode, 0 | 2 | 4 | 6) {
                    self.fill_path(gs, &path, false, res, depth);
                }
                if matches!(gs.mode, 1 | 2 | 5 | 6) {
                    self.stroke_path(gs, &path);
                }
                if gs.mode >= 4 {
                    clip_text.extend_from_slice(&path);
                }
            }
            let adv = (g.w * gs.size + gs.spacing + if g.code == 32 && !font.wide { gs.word } else { 0.0 }) * gs.stretch;
            *tm = then(&[1.0, 0.0, 0.0, 1.0, adv, 0.0], tm);
        }
    }

    fn run(&mut self, data: &[u8], res: &Dict, mut gs: State, depth: u8) {
        if depth > 10 {
            return;
        }
        let f = self.file();
        let mut l = Lex::new(data);
        let mut st: Vec<Obj> = Vec::new();
        let mut saved: Vec<State> = Vec::new();
        let mut path: Vec<Seg> = Vec::new();
        // Punto corrente in unità utente, per `v`, `y`, `h`.
        let (mut cur, mut start) = ((0.0f32, 0.0f32), (0.0f32, 0.0f32));
        let mut clip: Option<bool> = None;
        let (mut tm, mut tlm) = (ID, ID);
        let mut clip_text: Vec<Seg> = Vec::new();
        while let Some(o) = l.obj() {
            let op = match o {
                Obj::Op(w) => w,
                o => {
                    if st.len() < 64 {
                        st.push(o);
                    }
                    continue;
                }
            };
            self.ops += 1;
            if self.ops > MAX_OPS {
                return;
            }
            let n = st.len();
            // Gli ultimi `k` operandi come numeri.
            let num = |i: usize, k: usize| st.get((n + i).wrapping_sub(k)).map_or(0.0, |o| o.num() as f32);
            let six = || -> Matrix { core::array::from_fn(|i| num(i, 6)) };
            let point = |gs: &State, x: f32, y: f32| apply(&gs.ctm, x, y);
            let mut paint: Option<(bool, bool, bool)> = None;
            match op.as_slice() {
                b"q" => {
                    if saved.len() < 64 {
                        saved.push(gs.clone());
                    }
                }
                b"Q" => {
                    if let Some(s) = saved.pop() {
                        gs = s;
                    }
                }
                b"cm" => gs.ctm = then(&six(), &gs.ctm),
                b"w" => gs.width = num(0, 1),
                b"J" => gs.cap = num(0, 1) as i64,
                b"d" => {
                    gs.dash = Rc::new(st.first().map_or(Vec::new(), |a| a.arr().iter().map(|o| o.num() as f32).collect()));
                    gs.phase = num(0, 1);
                }
                b"m" => {
                    cur = (num(0, 2), num(1, 2));
                    start = cur;
                    let p = point(&gs, cur.0, cur.1);
                    path.push(Seg::M(p.0, p.1));
                }
                b"l" => {
                    cur = (num(0, 2), num(1, 2));
                    let p = point(&gs, cur.0, cur.1);
                    path.push(Seg::L(p.0, p.1));
                }
                b"c" | b"v" | b"y" => {
                    let (a, b, c) = match op.as_slice() {
                        b"c" => ((num(0, 6), num(1, 6)), (num(2, 6), num(3, 6)), (num(4, 6), num(5, 6))),
                        b"v" => (cur, (num(0, 4), num(1, 4)), (num(2, 4), num(3, 4))),
                        _ => ((num(0, 4), num(1, 4)), (num(2, 4), num(3, 4)), (num(2, 4), num(3, 4))),
                    };
                    let (a, b, p) = (point(&gs, a.0, a.1), point(&gs, b.0, b.1), point(&gs, c.0, c.1));
                    path.push(Seg::C(a.0, a.1, b.0, b.1, p.0, p.1));
                    cur = c;
                }
                b"h" => {
                    path.push(Seg::Z);
                    cur = start;
                }
                b"re" => {
                    let (x, y, w, h) = (num(0, 4), num(1, 4), num(2, 4), num(3, 4));
                    let q = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)].map(|p| point(&gs, p.0, p.1));
                    path.extend([Seg::M(q[0].0, q[0].1), Seg::L(q[1].0, q[1].1), Seg::L(q[2].0, q[2].1), Seg::L(q[3].0, q[3].1), Seg::Z]);
                    (cur, start) = ((x, y), (x, y));
                }
                // (riempi, traccia, pari-dispari)
                b"S" => paint = Some((false, true, false)),
                b"s" => (path.push(Seg::Z), paint = Some((false, true, false))).1,
                b"f" | b"F" => paint = Some((true, false, false)),
                b"f*" => paint = Some((true, false, true)),
                b"B" => paint = Some((true, true, false)),
                b"B*" => paint = Some((true, true, true)),
                b"b" => (path.push(Seg::Z), paint = Some((true, true, false))).1,
                b"b*" => (path.push(Seg::Z), paint = Some((true, true, true))).1,
                b"n" => paint = Some((false, false, false)),
                b"W" => clip = Some(false),
                b"W*" => clip = Some(true),
                b"g" | b"G" | b"rg" | b"RG" | b"k" | b"K" => {
                    let (space, k) = match op[0].to_ascii_lowercase() {
                        b'g' => (Space::Gray, 1),
                        b'r' => (Space::Rgb, 3),
                        _ => (Space::Cmyk, 4),
                    };
                    let c: Vec<f32> = (0..k).map(|i| num(i, k)).collect();
                    let p = Paint { color: space.color(&c), space: Rc::new(space), pattern: None };
                    if op[0].is_ascii_lowercase() {
                        gs.fill = p;
                    } else {
                        gs.line = p;
                    }
                }
                b"cs" | b"CS" => {
                    let space = Space::load(f, st.last().unwrap_or(&Obj::Null), res, 0);
                    // Il colore di partenza è il nero dello spazio.
                    let start: Vec<f32> = match &space {
                        Space::Cmyk => alloc::vec![0.0, 0.0, 0.0, 1.0],
                        Space::Tint(n, ..) => alloc::vec![1.0; *n],
                        s => alloc::vec![0.0; s.n()],
                    };
                    let p = Paint { color: space.color(&start), space: Rc::new(space), pattern: None };
                    if op[0] == b'c' {
                        gs.fill = p;
                    } else {
                        gs.line = p;
                    }
                }
                b"sc" | b"scn" | b"SC" | b"SCN" => {
                    let fill = op[0] == b's';
                    let p = if fill { &mut gs.fill } else { &mut gs.line };
                    let c: Vec<f32> = st.iter().filter(|o| matches!(o, Obj::Num(_))).map(|o| o.num() as f32).collect();
                    p.pattern = None;
                    if let Some(Obj::Name(name)) = st.last() {
                        let o = self.resource(res, "Pattern", name);
                        if !c.is_empty() {
                            p.color = p.space.color(&c);
                        }
                        p.pattern = Some(o);
                    } else {
                        p.color = p.space.color(&c);
                    }
                }
                b"gs" => {
                    let o = f.resolve(&self.resource(res, "ExtGState", st.last().map_or(b"", |o| o.name())));
                    if let Some(d) = o.dict() {
                        for (k, v) in d.iter() {
                            let v = f.resolve(v);
                            match k.as_slice() {
                                b"ca" => gs.ink.alpha = v.num() as f32,
                                b"CA" => gs.line_alpha = v.num() as f32,
                                b"LW" => gs.width = v.num() as f32,
                                b"BM" => {
                                    let name = match &v {
                                        Obj::Arr(a) => a.first().map_or(b"".as_slice(), |o| o.name()),
                                        o => o.name(),
                                    };
                                    gs.ink.blend = match name {
                                        b"Multiply" => Blend::Multiply,
                                        b"Screen" => Blend::Screen,
                                        b"Darken" => Blend::Darken,
                                        b"Lighten" => Blend::Lighten,
                                        b"Overlay" => Blend::Overlay,
                                        _ => Blend::Normal,
                                    };
                                }
                                b"SMask" => gs.ink.soft = v.dict().and_then(|d| self.soft_mask(&gs, d, res, depth)),
                                _ => {}
                            }
                        }
                    }
                }
                b"sh" => {
                    let o = self.resource(res, "Shading", st.last().map_or(b"", |o| o.name()));
                    self.shading(&gs, &o, &gs.ctm.clone(), res);
                }
                b"Do" => {
                    let o = self.resource(res, "XObject", st.last().map_or(b"", |o| o.name()));
                    let o = f.resolve(&o);
                    if let Some(d) = o.dict() {
                        if self.doc.hidden(d) {
                        } else if f.key(d, "Subtype").name() == b"Image" {
                            if self.solo_testo {
                                continue;
                            }
                            if self.outside(&gs.ctm) {
                                continue;
                            }
                            let img = f.stream_data(&o).and_then(|data| image::decode(f, d, &data, res, 0));
                            match img {
                                Some(img) => self.image(&gs, &img),
                                // Formato non letto: un riquadro grigio dice che lì c'è un'immagine.
                                None => self.image(&gs, &image::Image { w: 1, h: 1, px: alloc::vec![0xFFCC_CCCC], stencil: false }),
                            }
                        } else {
                            self.form(&o, res, gs.clone(), depth);
                        }
                    }
                }
                b"BI" => {
                    // Immagine dentro il flusso: dizionario, «ID», byte, «EI».
                    let mut d = Dict::new();
                    let mut key: Option<Vec<u8>> = None;
                    while let Some(o) = l.obj() {
                        match (key.take(), o) {
                            (_, Obj::Op(w)) if w.as_slice() == b"ID" => break,
                            (None, Obj::Name(k)) => key = Some(k.to_vec()),
                            (Some(k), v) => d.push((k, v)),
                            _ => {}
                        }
                    }
                    let s = (l.i + 1).min(data.len());
                    let mut e = s;
                    while e + 2 <= data.len() && !(data[e..].starts_with(b"EI") && crate::obj::white(data[e.saturating_sub(1)]) && data.get(e + 2).is_none_or(|&c| crate::obj::delim(c))) {
                        e += 1;
                    }
                    let mut v = data[s..e.min(data.len()).max(s)].to_vec();
                    if v.last().is_some_and(|&c| crate::obj::white(c)) {
                        v.pop();
                    }
                    l.i = e + 2;
                    let filters = if matches!(get(&d, "F"), Obj::Null) { get(&d, "Filter").clone() } else { get(&d, "F").clone() };
                    let filters = match filters {
                        Obj::Arr(a) => (*a).clone(),
                        Obj::Null => Vec::new(),
                        o => alloc::vec![o],
                    };
                    let parm = if matches!(get(&d, "DP"), Obj::Null) { get(&d, "DecodeParms").clone() } else { get(&d, "DP").clone() };
                    let data = filters.iter().try_fold(v, |v, n| crate::filter::apply(f, n.name(), parm.dict().map(|d| &**d), v));
                    if let Some(img) = data.filter(|_| !self.solo_testo).and_then(|v| image::decode(f, &d, &v, res, 0)) {
                        self.image(&gs, &img);
                    }
                }
                b"BT" => {
                    (tm, tlm) = (ID, ID);
                    clip_text.clear();
                }
                b"ET" => {
                    if gs.mode >= 4 && !clip_text.is_empty() {
                        gs.ink.clip = Some(self.canvas.clip(&gs.ink.clip, &clip_text, false));
                    }
                }
                b"Tf" => {
                    let name = st.get(n.wrapping_sub(2)).map_or(b"".as_slice(), |o| o.name());
                    gs.font = Some(self.doc.font(&self.resource(res, "Font", name)));
                    gs.size = num(0, 1);
                }
                b"Tc" => gs.spacing = num(0, 1),
                b"Tw" => gs.word = num(0, 1),
                b"Tz" => gs.stretch = num(0, 1) / 100.0,
                b"TL" => gs.leading = num(0, 1),
                b"Ts" => gs.rise = num(0, 1),
                b"Tr" => gs.mode = num(0, 1) as i64,
                b"Td" | b"TD" => {
                    if op.as_slice() == b"TD" {
                        gs.leading = -num(1, 2);
                    }
                    tlm = then(&[1.0, 0.0, 0.0, 1.0, num(0, 2), num(1, 2)], &tlm);
                    tm = tlm;
                }
                b"Tm" => {
                    tlm = six();
                    tm = tlm;
                }
                b"T*" => {
                    tlm = then(&[1.0, 0.0, 0.0, 1.0, 0.0, -gs.leading], &tlm);
                    tm = tlm;
                }
                b"Tj" | b"'" | b"\"" => {
                    if op.as_slice() != b"Tj" {
                        if op.as_slice() == b"\"" {
                            (gs.word, gs.spacing) = (num(0, 3), num(1, 3));
                        }
                        tlm = then(&[1.0, 0.0, 0.0, 1.0, 0.0, -gs.leading], &tlm);
                        tm = tlm;
                    }
                    let s = st.last().cloned().unwrap_or_default();
                    self.show(&gs, &mut tm, s.str(), res, depth, &mut clip_text);
                }
                b"TJ" => {
                    let a = st.last().cloned().unwrap_or_default();
                    for o in a.arr() {
                        match o {
                            Obj::Num(k) => tm = then(&[1.0, 0.0, 0.0, 1.0, -*k as f32 / 1000.0 * gs.size * gs.stretch, 0.0], &tm),
                            o => self.show(&gs, &mut tm, o.str(), res, depth, &mut clip_text),
                        }
                    }
                }
                _ => {}
            }
            if let Some((fill, line, even_odd)) = paint {
                if fill {
                    self.fill_path(&gs, &path, even_odd, res, depth);
                }
                if line {
                    self.stroke_path(&gs, &path);
                }
                if let Some(eo) = clip.take() {
                    gs.ink.clip = Some(self.canvas.clip(&gs.ink.clip, &path, eo));
                }
                path.clear();
            }
            st.clear();
        }
    }
}

/// Segni di evidenziazione senza aspetto proprio: disegnati dai punti delle righe.
pub fn markup(r: &mut Render, kind: &[u8], quads: &[f32], color: &[f32], ctm: &Matrix) {
    let c = match color {
        [a, b, c] => rgb(*a, *b, *c),
        _ => 0xFF_E066,
    };
    let ink = Ink { alpha: 1.0, blend: Blend::Multiply, clip: None, soft: None };
    for q in quads.chunks_exact(8) {
        // Alto-sinistra, alto-destra, basso-sinistra, basso-destra.
        let p = [0, 2, 4, 6].map(|i| apply(ctm, q[i], q[i + 1]));
        let line = |t: f32, th: f32| {
            let at = |a: (f32, f32), b: (f32, f32), t: f32| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
            let v = [at(p[0], p[2], t), at(p[1], p[3], t), at(p[1], p[3], t + th), at(p[0], p[2], t + th)];
            [Seg::M(v[0].0, v[0].1), Seg::L(v[1].0, v[1].1), Seg::L(v[2].0, v[2].1), Seg::L(v[3].0, v[3].1), Seg::Z]
        };
        let path = match kind {
            b"Highlight" => line(0.0, 1.0),
            b"StrikeOut" => line(0.48, 0.08),
            _ => line(0.9, 0.08),
        };
        if let Some(m) = r.canvas.cover(&path, false) {
            r.canvas.mask(&m, &ink, &mut |_, _| Some(c));
        }
    }
}
