//! Controlli comuni, secondo le scelte del configuratore: pulsante primario solo testo in
//! accento (q053), secondario grigio con bordo (q054), campo di ricerca con lente (q058),
//! switch a capsula (q062), slider a pollice tondo (q063), riga selezionata in accento (q068),
//! barra laterale tinta con icone (q074), scrollbar overlay sottile (q071).
use crate::geom::*;
use crate::icons::{draw_sym, Icons, Sym};
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::Weight;
use crate::theme::Theme;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub fn button(p: &mut Painter, r: Rect, label: &str, primary: bool, th: &Theme) {
    if primary {
        p.rrect(r, 6, th.accent);
        p.text_center(r, th.fs, label, rgb(0xFFFFFF), Weight::Medium);
    } else {
        p.rrect(r, 6, th.control);
        p.stroke(r, 6, 1, th.sep);
        p.text_center(r, th.fs, label, th.text, Weight::Regular);
    }
}

pub fn icon_button(p: &mut Painter, ic: &mut Icons, r: Rect, s: Sym, active: bool, th: &Theme) {
    if active {
        p.rrect(r, 6, th.sel_soft);
    }
    let k = r.h * 60 / 100;
    draw_sym(p, ic, s, r.centered(k, k), th.text);
}

/// Controllo segmentato a etichette.
pub fn segmented_text(p: &mut Painter, r: Rect, items: &[&str], sel: usize, th: &Theme) {
    p.rrect(r, 7, th.sel_soft);
    for (i, s) in items.iter().enumerate() {
        let sr = seg_rect(r, items.len(), i);
        if i == sel {
            p.shadow(sr.inset(2), 5, 3, 1, rgba(0, 40));
            p.rrect(sr.inset(2), 5, if th.dark { rgb(0x5A5A5E) } else { rgb(0xFFFFFF) });
        }
        p.text_center(sr, th.fs_small, s, th.text, if i == sel { Weight::Medium } else { Weight::Regular });
    }
}

/// Controllo segmentato a icone. Ritorna i rettangoli dei segmenti tramite `seg_rect`.
pub fn segmented(p: &mut Painter, ic: &mut Icons, r: Rect, items: &[Sym], sel: usize, th: &Theme) {
    p.rrect(r, 7, th.sel_soft);
    for (i, s) in items.iter().enumerate() {
        let sr = seg_rect(r, items.len(), i);
        if i == sel {
            p.shadow(sr.inset(2), 5, 3, 1, rgba(0, 40));
            p.rrect(sr.inset(2), 5, if th.dark { rgb(0x5A5A5E) } else { rgb(0xFFFFFF) });
        }
        let k = r.h * 50 / 100;
        draw_sym(p, ic, *s, sr.centered(k, k), th.text);
    }
}

pub fn seg_rect(r: Rect, n: usize, i: usize) -> Rect {
    let w = r.w / n.max(1) as i32;
    Rect::new(r.x + w * i as i32, r.y, w, r.h)
}

pub fn search_field(p: &mut Painter, ic: &mut Icons, r: Rect, text: &str, focus: bool, placeholder: &str, th: &Theme) {
    p.rrect(r, 7, th.sel_soft);
    if focus {
        p.stroke(r.inset(-2), 9, 2, fade(th.accent, 140));
    }
    let k = r.h * 50 / 100;
    draw_sym(p, ic, Sym::Search, Rect::new(r.x + 6, r.y + (r.h - k) / 2, k, k), th.text2);
    let tx = r.x + 10 + k;
    let ty = r.y + (r.h - th.fs * 5 / 4) / 2;
    if text.is_empty() {
        p.text_fit(tx, ty, th.fs, placeholder, th.text3, r.w - k - 16, Weight::Regular);
    } else {
        let w = p.text_fit(tx, ty, th.fs, text, th.text, r.w - k - 16, Weight::Regular);
        if focus {
            p.fill(Rect::new(tx + w + 1, r.y + 4, 1, r.h - 8), th.accent);
        }
    }
}

pub fn toggle(p: &mut Painter, r: Rect, on: bool, th: &Theme) {
    let r = Rect::new(r.x, r.y + (r.h - 20) / 2, 34, 20);
    p.rrect(r, 10, if on { th.accent } else if th.dark { rgb(0x48484C) } else { rgb(0xD8D8DC) });
    let kx = if on { r.r() - 18 } else { r.x + 2 };
    p.shadow(Rect::new(kx, r.y + 2, 16, 16), 8, 2, 1, rgba(0, 60));
    p.circle(kx + 8, r.y + 10, 8, rgb(0xFFFFFF));
}

/// Slider: `v` 0..=1000.
pub fn slider(p: &mut Painter, r: Rect, v: i32, th: &Theme) {
    let cy = r.cy();
    let tr = Rect::new(r.x, cy - 2, r.w, 4);
    p.rrect(tr, 2, if th.dark { rgb(0x48484C) } else { rgb(0xD8D8DC) });
    let x = r.x + r.w * v.clamp(0, 1000) / 1000;
    p.rrect(Rect::new(r.x, cy - 2, x - r.x, 4), 2, th.accent);
    thumb(p, x, cy, th);
}

/// Slider a due versi: `v` -500..=500, riempito dal centro, con tacca sullo zero.
pub fn slider_bipolar(p: &mut Painter, r: Rect, v: i32, th: &Theme) {
    let (cy, mid) = (r.cy(), r.x + r.w / 2);
    p.rrect(Rect::new(r.x, cy - 2, r.w, 4), 2, if th.dark { rgb(0x48484C) } else { rgb(0xD8D8DC) });
    p.fill(Rect::new(mid, cy - 6, 1, 12), th.text3);
    let x = mid + r.w * v.clamp(-500, 500) / 1000;
    p.rrect(Rect::new(x.min(mid), cy - 2, (x - mid).abs(), 4), 2, th.accent);
    thumb(p, x, cy, th);
}

/// Manopola bianca con bordo: si vede anche su un pannello bianco.
fn thumb(p: &mut Painter, x: i32, cy: i32, th: &Theme) {
    p.shadow(Rect::new(x - 8, cy - 7, 16, 16), 8, 4, 1, rgba(0, 90));
    p.circle(x, cy, 8, rgb(0xFFFFFF));
    p.ring(x, cy, 8, 1, if th.dark { rgba(0xFFFFFF, 40) } else { rgba(0, 45) });
}

pub fn slider_value(r: Rect, x: i32) -> i32 {
    ((x - r.x) * 1000 / r.w.max(1)).clamp(0, 1000)
}

pub fn sidebar_header(p: &mut Painter, x: i32, y: i32, label: &str, th: &Theme) {
    p.text_m(x, y, th.fs_small, label, th.text2);
}

pub fn sidebar_item(p: &mut Painter, ic: &mut Icons, r: Rect, s: Sym, label: &str, sel: bool, th: &Theme) {
    if sel {
        p.rrect(r, 6, th.sel_soft);
    }
    let k = th.fs + 2;
    draw_sym(p, ic, s, Rect::new(r.x + 8, r.y + (r.h - k) / 2, k, k), th.accent);
    p.text_fit(r.x + 14 + k, r.y + (r.h - th.fs * 5 / 4) / 2, th.fs, label, th.text, r.w - k - 20, Weight::Regular);
}

/// Scrollbar overlay: `total` e `view` in punti, `off` lo scorrimento.
pub fn scrollbar(p: &mut Painter, r: Rect, total: i32, view: i32, off: i32, th: &Theme) {
    if total <= view || view <= 0 {
        return;
    }
    let h = (r.h * view / total).max(24);
    let y = r.y + (r.h - h) * off / (total - view).max(1);
    p.rrect(Rect::new(r.r() - 7, y, 5, h), 3, if th.dark { rgba(0xFFFFFF, 90) } else { rgba(0x000000, 80) });
}

pub fn checkbox(p: &mut Painter, ic: &mut Icons, r: Rect, on: bool, th: &Theme) {
    let b = Rect::new(r.x, r.y + (r.h - 16) / 2, 16, 16);
    if on {
        p.rrect(b, 4, th.accent);
        draw_sym(p, ic, Sym::Check, b.inset(3), rgb(0xFFFFFF));
    } else {
        p.rrect(b, 4, th.control);
        p.stroke(b, 4, 1, th.sep);
    }
}

pub fn radio(p: &mut Painter, r: Rect, on: bool, th: &Theme) {
    let (cx, cy) = (r.x + 8, r.cy());
    if on {
        p.circle(cx, cy, 8, th.accent);
        p.circle(cx, cy, 3, rgb(0xFFFFFF));
    } else {
        p.circle(cx, cy, 8, th.control);
        p.ring(cx, cy, 8, 1, th.sep);
    }
}

/// Riquadro raggruppato (stile pannelli delle impostazioni).
pub fn group(p: &mut Painter, r: Rect, th: &Theme) {
    p.rrect(r, 10, if th.dark { rgb(0x2A2A2D) } else { rgb(0xF5F5F7) });
}

/// Campo di testo con cursore. Gestisce i tasti di modifica comuni.
#[derive(Clone, Default, Debug)]
pub struct TextField {
    pub text: String,
    /// Indice del cursore in caratteri.
    pub cur: usize,
}

impl TextField {
    pub fn new(s: &str) -> TextField {
        TextField { text: s.into(), cur: s.chars().count() }
    }
    pub fn set(&mut self, s: &str) {
        self.text = s.into();
        self.cur = s.chars().count();
    }
    fn byte(&self, i: usize) -> usize {
        self.text.char_indices().nth(i).map_or(self.text.len(), |(b, _)| b)
    }
    /// Ritorna true se il tasto ha modificato il testo o il cursore.
    pub fn key(&mut self, k: Key, m: Mods) -> bool {
        let n = self.text.chars().count();
        match k {
            Key::Char(c) if !m.cmd() => {
                let b = self.byte(self.cur);
                self.text.insert(b, c);
                self.cur += 1;
            }
            Key::Backspace if self.cur > 0 => {
                if m.cmd() || m.alt {
                    let b = self.byte(self.cur);
                    self.text.replace_range(..b, "");
                    self.cur = 0;
                } else {
                    let b = self.byte(self.cur - 1);
                    self.text.remove(b);
                    self.cur -= 1;
                }
            }
            Key::Delete if self.cur < n => {
                let b = self.byte(self.cur);
                self.text.remove(b);
            }
            Key::Left => self.cur = self.cur.saturating_sub(1),
            Key::Right => self.cur = (self.cur + 1).min(n),
            Key::Home => self.cur = 0,
            Key::End => self.cur = n,
            _ => return false,
        }
        true
    }

    pub fn draw(&self, p: &mut Painter, r: Rect, focus: bool, th: &Theme) {
        p.rrect(r, 5, th.field);
        p.stroke(r, 5, 1, if focus { th.accent } else { th.sep });
        let ty = r.y + (r.h - th.fs * 5 / 4) / 2;
        let old = p.clip_to(r.inset(2));
        p.text(r.x + 6, ty, th.fs, &self.text, th.text);
        if focus {
            let pre: String = self.text.chars().take(self.cur).collect();
            let w = p.text_w(th.fs, &pre);
            p.fill(Rect::new(r.x + 6 + w, r.y + 4, 1, r.h - 8), th.accent);
        }
        p.restore(old);
    }
}

/// Stato vuoto curato: simbolo grande, titolo e spiegazione su più righe, al centro di `r`.
pub fn empty_state(p: &mut Painter, ic: &mut Icons, r: Rect, s: Sym, title: &str, body: &str, th: &Theme) {
    let k = (th.fs * 4).min(r.h / 3).max(16);
    let w = (r.w - 32).min(th.fs * 28);
    let mut lines: alloc::vec::Vec<String> = alloc::vec::Vec::new();
    for word in body.split(' ') {
        match lines.last_mut() {
            Some(l) if p.text_w(th.fs_small, &alloc::format!("{l} {word}")) <= w => {
                l.push(' ');
                l.push_str(word);
            }
            _ => lines.push(word.into()),
        }
    }
    let lh = th.fs_small * 5 / 4 + 2;
    let h = k + 14 + th.fs_title * 5 / 4 + 8 + lines.len() as i32 * lh;
    let mut y = r.y + (r.h - h) / 2;
    draw_sym(p, ic, s, Rect::new(r.cx() - k / 2, y, k, k), th.text3);
    y += k + 14;
    p.text_center(Rect::new(r.x, y, r.w, th.fs_title * 5 / 4), th.fs_title, title, th.text, Weight::Bold);
    y += th.fs_title * 5 / 4 + 8;
    for l in lines {
        p.text_center(Rect::new(r.x, y, r.w, lh), th.fs_small, &l, th.text2, Weight::Regular);
        y += lh;
    }
}

/// Slider con la traccia a sfumatura (temperatura, tinta, tinte del colore): `v` 0..=1000,
/// `stops` colori equidistanti da sinistra a destra.
pub fn slider_gradient(p: &mut Painter, r: Rect, v: i32, stops: &[Color], th: &Theme) {
    let (cy, n) = (r.cy(), stops.len().max(2) as i32 - 1);
    let old = p.clip_to(Rect::new(r.x, cy - 2, r.w, 4));
    for x in 0..r.w {
        let t = x * n * 256 / r.w.max(1);
        let i = (t >> 8).min(n - 1) as usize;
        p.fill(Rect::new(r.x + x, cy - 2, 1, 4), mix(stops[i], stops[(i + 1).min(stops.len() - 1)], (t & 255) as u32));
    }
    p.restore(old);
    let x = r.x + r.w * v.clamp(0, 1000) / 1000;
    p.shadow(Rect::new(x - 8, cy - 8, 16, 16), 8, 3, 1, rgba(0, 70));
    p.circle(x, cy, 8, rgb(0xFFFFFF));
    p.ring(x, cy, 8, 1, th.sep);
}

/// Manopola alla GarageBand: `v` 0..=1000 su un arco di 270°, valore in `accent`.
pub fn knob(p: &mut Painter, r: Rect, v: i32, accent: Color, th: &Theme) {
    let d = r.w.min(r.h);
    let (cx, cy, rad) = (r.cx(), r.cy(), d / 2);
    // arco: da 135° (in basso a sinistra) per 270°, in giri da 1024
    let at = |t: i32, k: i32| (cx + cos1024(384 + t * 768 / 1000) * k / 1024, cy + sin1024(384 + t * 768 / 1000) * k / 1024);
    let track = if th.dark { rgba(0xFFFFFF, 40) } else { rgba(0x000000, 40) };
    let v = v.clamp(0, 1000);
    for i in 0..24 {
        let (a, b) = (i * 1000 / 24, (i + 1) * 1000 / 24);
        let ((x0, y0), (x1, y1)) = (at(a, rad - 1), at(b, rad - 1));
        p.line(x0, y0, x1, y1, 40, if b <= v || a < v { accent } else { track });
    }
    let body = Rect::new(cx - rad * 72 / 100, cy - rad * 72 / 100, rad * 144 / 100, rad * 144 / 100);
    p.shadow(body, body.w / 2, 4, 2, rgba(0, 90));
    p.rrect_grad(body, body.w / 2, rgb(0xF4F4F6), rgb(0xA9A9AE));
    p.rrect_grad(body.inset(2), body.w / 2, rgb(0xD9D9DD), rgb(0xEDEDF0));
    let (x0, y0) = at(v, rad * 22 / 100);
    let (x1, y1) = at(v, rad * 62 / 100);
    p.line(x0, y0, x1, y1, 40, rgb(0x3A3A3C));
}

/// Testo corsivo: i glifi del carattere dritto inclinati di circa 12° (i font della
/// scrivania non hanno il corsivo vero). Stessi argomenti e stesso ritorno di `text_ex`.
pub fn text_italic(p: &mut Painter, x: i32, y: i32, size: i32, s: &str, c: Color, face: crate::text::Face, wt: Weight) -> i32 {
    use crate::raster::Mask;
    let px = ((size * p.s) >> 8).max(4);
    let (x0, y0) = (p.dx(x), p.dy(y) + (px / 10).max(0));
    let Some(fonts) = p.fonts.take() else { return 0 };
    let asc = fonts.ascent(face, px);
    let mut pen = x0 * 64;
    let mut out: alloc::vec::Vec<(i32, Mask)> = alloc::vec::Vec::new();
    for ch in s.chars() {
        let Some(g) = fonts.glyph(face, ch, px, wt) else { continue };
        let m = &g.mask;
        if !m.a.is_empty() && pen / 64 < p.clip_dev().r() {
            // spostamento in 1/256 di pixel per riga: 0,21 px per pixel sopra la linea di base
            let sh = |row: i32| (asc - m.oy - row) * 54;
            let (lo, hi) = (sh(m.h - 1).min(0) >> 8, (sh(0).max(0) >> 8) + 1);
            let w = m.w + hi - lo;
            let mut a = alloc::vec![0u8; (w * m.h) as usize];
            for row in 0..m.h {
                let (si, f) = ((sh(row) >> 8) - lo, (sh(row) & 255) as u32);
                for col in 0..m.w {
                    let v = m.a[(row * m.w + col) as usize] as u32;
                    let o = (row * w + col + si) as usize;
                    a[o] = (a[o] as u32 + v * (256 - f) / 256).min(255) as u8;
                    a[o + 1] = (a[o + 1] as u32 + v * f / 256).min(255) as u8;
                }
            }
            out.push(((pen + 32) / 64, Mask { ox: m.ox + lo, oy: m.oy, w, h: m.h, a }));
        }
        pen += g.adv64;
    }
    p.fonts = Some(fonts);
    for (gx, m) in &out {
        p.mask_dev(m, *gx, y0, c);
    }
    p.logical((pen - x0 * 64 + 32) / 64)
}

/// Parole che stanno in `w` punti, a righe.
pub fn wrap(p: &mut Painter, s: &str, size: i32, w: i32) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in s.split(' ') {
        let t = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if p.text_w(size, &t) > w && !cur.is_empty() {
            out.push(core::mem::take(&mut cur));
            cur = word.into();
        } else {
            cur = t;
        }
    }
    out.push(cur);
    out
}
