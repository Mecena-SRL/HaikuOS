//! Sistema visivo unico dell'editor: colori, primitive e piccoli componenti (pulsanti, icone,
//! tasti, barre di scorrimento) condivisi da tutti i pannelli (`ui`, `sounds`, `assist`).
//! Tutto scala dall'unità `u` e dal corpo `fs` di `ui::Layout`: niente misure fisse in pixel.

use crate::art::{round_rect, text, text_w};
use alloc::string::String;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use haiku_engine::raster::{Path, Surface};
use haiku_gui::layout::Rect;

// ------------------------------------------------------------------ colori

pub const BG: u32 = 0x15161A;
pub const PANEL: u32 = 0x1D1E23;
/// Fondo dei pannelli sovrapposti (Crea).
pub const POP: u32 = 0x202128;
pub const BAR: u32 = 0x232429;
pub const LINE: u32 = 0x2E3037;
pub const FIELD: u32 = 0x2A2C33;
pub const HOVER: u32 = 0x2F323B;
pub const PRESS: u32 = 0x3A3D47;
/// Fondo delle tele e anteprime.
pub const SHEET: u32 = 0x101115;
/// Fondo dei ritratti.
pub const STAGE: u32 = 0x252836;
pub const TEXT: u32 = 0xE6E8EE;
/// Testo secondario chiaro (voci non scelte).
pub const SOFT: u32 = 0xC4C8D2;
pub const MUTED: u32 = 0x8A90A0;
pub const DIM: u32 = 0x5C6170;
pub const ACCENT: u32 = 0x5B8CFF;
pub const ACCENT_HI: u32 = 0x7AA2FF;
pub const SEL: u32 = 0x27375A;
pub const GREEN: u32 = 0x34B36F;
pub const GREEN_HI: u32 = 0x45C482;
pub const RED: u32 = 0xE5534B;
pub const AMBER: u32 = 0xE7A83E;
pub const VIOLET: u32 = 0xB08CFF;
pub const TEAL: u32 = 0x3FC1C9;

// In finestra la cornice dell'editor prende «Carta e luce» dal sistema: i grigi qui sopra diventano
// miscele di carta e inchiostro del giorno o della sera. Spenta (gioco in corso, schermo intero classico)
// non cambia niente.
static TINTA: AtomicU32 = AtomicU32::new(0);

/// `Some((scuro, accento))` accende la tinta di sistema, `None` la spegne.
pub fn imposta(t: Option<(bool, u32)>) {
    TINTA.store(t.map_or(0, |(scuro, a)| 1 << 31 | (scuro as u32) << 24 | a & 0xFF_FFFF), Relaxed);
}

/// Il colore com'è sotto la tinta di sistema.
pub fn tinta(c: u32) -> u32 {
    let t = TINTA.load(Relaxed);
    if t == 0 {
        return c;
    }
    let (carta, inchiostro) = if t & 1 << 24 != 0 { (0x12_16_1D, 0xEE_F2_F6) } else { (0xFF_FC_F7, 0x0D_1B_2E) };
    let mix = |a: u32, b: u32, k: u32| {
        let m = |s: u32| ((a >> s & 255) * (255 - k) + (b >> s & 255) * k) / 255 << s;
        m(16) | m(8) | m(0)
    };
    let su = |k| mix(carta, inchiostro, k);
    let accento = t & 0xFF_FFFF;
    match c {
        BG => su(14),
        PANEL | POP => carta,
        BAR => su(8),
        LINE => su(30),
        FIELD => su(16),
        HOVER => su(24),
        PRESS => su(44),
        SHEET => su(20),
        STAGE => su(28),
        TEXT => inchiostro,
        SOFT => su(200),
        MUTED => su(150),
        DIM => su(100),
        ACCENT => accento,
        ACCENT_HI => mix(accento, inchiostro, 40),
        SEL => mix(carta, accento, 60),
        // Codice, prosa e anteprime.
        0x13_1418 => carta,
        0x18_191E | 0x1A_1B20 | 0x10_1114 => su(8),
        0x11_1216 => su(12),
        0x1C_1E25 => su(18),
        0x26_2830 => su(24),
        0x3A_1D1F => mix(carta, RED, 45),
        0xFF_8A80 => RED,
        0xD9_B26A if t & 1 << 24 == 0 => 0x8A_5A10,
        0x26_282F => su(16),
        0x24_262C => su(10),
        0x45_4955 => su(50),
        0x4A_4F5C => su(60),
        _ => c,
    }
}

/// Colori delle statistiche e delle etichette, in ordine.
pub const STAT_COLORS: [u32; 6] = [GREEN, ACCENT, RED, AMBER, VIOLET, TEAL];

pub fn r(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect::new(x, y, w.max(0), h.max(0))
}

pub fn shrink(a: Rect, d: i32) -> Rect {
    r(a.x + d, a.y + d, a.w - 2 * d, a.h - 2 * d)
}

// ------------------------------------------------------------------ primitive

/// Superficie ritagliata a un rettangolo.
pub struct Clip<'a, S: Surface + ?Sized> {
    pub s: &'a mut S,
    pub c: Rect,
}

impl<S: Surface + ?Sized> Surface for Clip<'_, S> {
    fn width(&self) -> i32 {
        self.s.width()
    }
    fn height(&self) -> i32 {
        self.s.height()
    }
    fn blend(&mut self, x: i32, y: i32, rgb: u32, a: u8) {
        if self.c.contains(x, y) {
            self.s.blend(x, y, rgb, a);
        }
    }
    fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, rgb: u32) {
        let (x0, y0) = (x.max(self.c.x), y.max(self.c.y));
        let (x1, y1) = ((x + w).min(self.c.x + self.c.w), (y + h).min(self.c.y + self.c.h));
        if x1 > x0 && y1 > y0 {
            self.s.fill_rect(x0, y0, x1 - x0, y1 - y0, rgb);
        }
    }
}

pub fn fill<S: Surface + ?Sized>(s: &mut S, a: Rect, c: u32) {
    s.fill_rect(a.x, a.y, a.w, a.h, c);
}

pub fn rr<S: Surface + ?Sized>(s: &mut S, a: Rect, rad: i32, c: u32) {
    if a.w > 0 && a.h > 0 {
        round_rect(s, a.x, a.y, a.w, a.h, rad.min(a.h / 2).min(a.w / 2), c, 255);
    }
}

/// Bordo arrotondato spesso `t`.
pub fn outline<S: Surface + ?Sized>(s: &mut S, a: Rect, rad: i32, t: f32, c: u32) {
    if a.w <= 0 || a.h <= 0 {
        return;
    }
    let mut p = Path::new();
    let (x, y, w, h) = (a.x as f32, a.y as f32, a.w as f32, a.h as f32);
    let rad = (rad as f32).min(h / 2.0).min(w / 2.0);
    p.round_rect(x, y, w, h, rad, false);
    p.round_rect(x + t, y + t, w - 2.0 * t, h - 2.0 * t, (rad - t).max(0.0), true);
    p.fill(s, c, 255);
}

fn cw(fs: i32, c: char) -> i32 {
    let mut b = [0u8; 4];
    text_w(fs, c.encode_utf8(&mut b))
}

/// Quanti caratteri di `s` stanno in `w` px.
pub fn fit(fs: i32, s: &str, w: i32) -> usize {
    let mut x = 0;
    for (i, c) in s.chars().enumerate() {
        let a = cw(fs, c);
        if x + a / 2 > w {
            return i;
        }
        x += a;
    }
    s.chars().count()
}

/// Testo centrato in verticale in `a`, troncato con "…" se non sta. Ritorna la larghezza.
pub fn label<S: Surface + ?Sized>(s: &mut S, a: Rect, fs: i32, t: &str, c: u32) -> i32 {
    if a.w <= 0 {
        return 0;
    }
    let y = a.y + (a.h - fs * 6 / 5) / 2;
    if text_w(fs, t) <= a.w {
        return text(s, a.x, y, fs, t, c);
    }
    let n = fit(fs, t, a.w - text_w(fs, "…"));
    let cut: String = t.chars().take(n).chain(core::iter::once('…')).collect();
    text(s, a.x, y, fs, &cut, c)
}

pub fn label_c<S: Surface + ?Sized>(s: &mut S, a: Rect, fs: i32, t: &str, c: u32) {
    let w = text_w(fs, t).min(a.w);
    label(s, r(a.x + (a.w - w) / 2, a.y, w + 1, a.h), fs, t, c);
}

pub fn label_r<S: Surface + ?Sized>(s: &mut S, a: Rect, fs: i32, t: &str, c: u32) {
    let w = text_w(fs, t).min(a.w);
    label(s, r(a.x + a.w - w, a.y, w, a.h), fs, t, c);
}

// ------------------------------------------------------------------ icone

/// Icone vettoriali, centrate in `a`: `-` `+` `<` `>` `play` `save` `note` `crea` `pencil`
/// `rect` `bucket` `dropper` `objects` `blocks` `layer` `search` `grid` `iso` `check` `warn`.
pub fn icon<S: Surface + ?Sized>(s: &mut S, a: Rect, which: &str, c: u32) {
    let (cx, cy) = (a.x as f32 + a.w as f32 / 2.0, a.y as f32 + a.h as f32 / 2.0);
    let k = a.h.min(a.w) as f32 * 0.22;
    let t = (k * 0.42).max(1.4);
    let mut p = Path::new();
    match which {
        "-" => p.segment(cx - k, cy, cx + k, cy, t),
        "+" => {
            p.segment(cx - k, cy, cx + k, cy, t);
            p.segment(cx, cy - k, cx, cy + k, t);
        }
        "<" => p.polyline(&[(cx + k * 0.5, cy - k), (cx - k * 0.5, cy), (cx + k * 0.5, cy + k)], t),
        ">" => p.polyline(&[(cx - k * 0.5, cy - k), (cx + k * 0.5, cy), (cx - k * 0.5, cy + k)], t),
        "v" => p.polyline(&[(cx - k, cy - k * 0.5), (cx, cy + k * 0.5), (cx + k, cy - k * 0.5)], t),
        "save" => {
            // Dischetto: corpo, finestrella in alto, etichetta in basso.
            let h = k * 1.15;
            p.round_rect(cx - h, cy - h, 2.0 * h, 2.0 * h, h * 0.25, false);
            p.round_rect(cx - h * 0.55, cy - h + t * 0.9, h * 1.1, h * 0.7, h * 0.08, true);
            p.round_rect(cx - h * 0.6, cy + h * 0.15, h * 1.2, h * 0.65, h * 0.1, true);
        }
        "note" => {
            // Nota musicale: testa, gambo, bandierina.
            p.ellipse(cx - k * 0.45, cy + k * 0.7, k * 0.55, k * 0.42, false);
            p.segment(cx + k * 0.05, cy + k * 0.7, cx + k * 0.05, cy - k * 1.1, t * 0.8);
            p.polyline(&[(cx + k * 0.05, cy - k * 1.1), (cx + k * 0.85, cy - k * 0.6), (cx + k * 0.85, cy - k * 0.1)], t * 0.8);
        }
        "crea" => {
            // Scintilla a quattro punte.
            let (o, i) = (k * 1.25, k * 0.32);
            p.polygon(&[(cx, cy - o), (cx + i, cy - i), (cx + o, cy), (cx + i, cy + i), (cx, cy + o), (cx - i, cy + i), (cx - o, cy), (cx - i, cy - i)], false);
            p.circle(cx + o * 0.85, cy - o * 0.85, k * 0.22, false);
        }
        "pencil" => {
            p.polygon(&[(cx + k * 0.6, cy - k * 1.1), (cx + k * 1.1, cy - k * 0.6), (cx - k * 0.5, cy + k), (cx - k, cy + k * 0.5)], false);
            p.polygon(&[(cx - k * 0.5, cy + k), (cx - k * 1.15, cy + k * 1.15), (cx - k, cy + k * 0.5)], false);
        }
        "rect" => {
            p.round_rect(cx - k, cy - k * 0.8, 2.0 * k, 1.6 * k, k * 0.15, false);
            p.round_rect(cx - k + t, cy - k * 0.8 + t, 2.0 * k - 2.0 * t, 1.6 * k - 2.0 * t, 0.0, true);
        }
        "bucket" => {
            p.polygon(&[(cx - k * 0.9, cy - k * 0.5), (cx + k * 0.5, cy - k * 0.5), (cx + k * 0.3, cy + k), (cx - k * 0.7, cy + k)], false);
            p.polyline(&[(cx - k * 0.9, cy - k * 0.5), (cx - k * 0.2, cy - k * 1.2), (cx + k * 0.5, cy - k * 0.5)], t * 0.7);
            p.circle(cx + k * 0.95, cy + k * 0.55, k * 0.3, false);
        }
        "dropper" => {
            p.segment(cx - k * 0.9, cy + k * 0.9, cx + k * 0.3, cy - k * 0.3, t * 1.1);
            p.circle(cx + k * 0.6, cy - k * 0.6, k * 0.5, false);
        }
        "objects" => {
            // Segnaposto: testa e corpo di una persona.
            p.circle(cx, cy - k * 0.55, k * 0.5, false);
            p.round_rect(cx - k * 0.85, cy + k * 0.1, k * 1.7, k * 1.0, k * 0.45, false);
        }
        "blocks" => {
            let q = k * 0.85;
            for (dx, dy) in [(-1.0, -1.0), (0.1, -1.0), (-1.0, 0.1), (0.1, 0.1)] {
                p.round_rect(cx + dx * q, cy + dy * q, q * 0.9, q * 0.9, q * 0.15, false);
            }
        }
        "layer" => {
            p.polygon(&[(cx, cy - k), (cx + k * 1.1, cy - k * 0.35), (cx, cy + k * 0.3), (cx - k * 1.1, cy - k * 0.35)], false);
            p.polyline(&[(cx - k * 1.1, cy + k * 0.3), (cx, cy + k * 0.95), (cx + k * 1.1, cy + k * 0.3)], t * 0.8);
        }
        "search" => {
            p.circle(cx - k * 0.2, cy - k * 0.2, k * 0.75, false);
            p.circle(cx - k * 0.2, cy - k * 0.2, k * 0.75 - t, true);
            p.segment(cx + k * 0.35, cy + k * 0.35, cx + k * 1.0, cy + k * 1.0, t);
        }
        "check" => p.polyline(&[(cx - k, cy), (cx - k * 0.3, cy + k * 0.7), (cx + k, cy - k * 0.7)], t),
        "warn" => {
            p.polygon(&[(cx, cy - k * 1.1), (cx + k * 1.15, cy + k * 0.9), (cx - k * 1.15, cy + k * 0.9)], false);
            p.segment(cx, cy - k * 0.4, cx, cy + k * 0.25, t * 0.8);
            p.fill(s, c, 255);
            let mut q = Path::new();
            q.segment(cx, cy - k * 0.45, cx, cy + k * 0.2, t * 0.7);
            q.circle(cx, cy + k * 0.55, t * 0.45, false);
            q.fill(s, BG, 255);
            return;
        }
        _ => p.polygon(&[(cx - k * 0.8, cy - k * 1.1), (cx + k * 1.1, cy), (cx - k * 0.8, cy + k * 1.1)], false),
    }
    p.fill(s, c, 255);
}

// ------------------------------------------------------------------ componenti

/// Aspetto di un pulsante.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Grigio: azioni normali.
    Normal,
    /// Verde: Gioca.
    Primary,
    /// Blu: creare (Crea).
    Accent,
}

/// Pulsante con icona facoltativa e testo centrati. `on` = scelto (bordo blu).
pub fn button<S: Surface + ?Sized>(s: &mut S, a: Rect, u: i32, fs: i32, txt: &str, ic: &str, kind: Kind, hov: bool, on: bool) {
    let (bg, fg) = match kind {
        Kind::Primary => (if hov { GREEN_HI } else { GREEN }, 0xFFFFFF),
        Kind::Accent => (if hov { ACCENT_HI } else { ACCENT }, 0xFFFFFF),
        Kind::Normal => (if on { SEL } else if hov { HOVER } else { FIELD }, TEXT),
    };
    rr(s, a, u / 3, bg);
    if on {
        outline(s, a, u / 3, 1.5, if kind == Kind::Normal { ACCENT } else { 0xFFFFFF });
    }
    let iw = if ic.is_empty() { 0 } else { a.h.min(u * 2) };
    let tw = if txt.is_empty() { 0 } else { text_w(fs, txt) };
    let gap = if iw > 0 && tw > 0 { u / 3 } else { 0 };
    let total = (iw + gap + tw).min(a.w - u / 2);
    let x = a.x + (a.w - total) / 2;
    if iw > 0 {
        icon(s, r(x, a.y + (a.h - iw) / 2, iw, iw), ic, fg);
    }
    if tw > 0 {
        label(s, r(x + iw + gap, a.y, a.x + a.w - (x + iw + gap) - u / 4, a.h), fs, txt, fg);
    }
}

/// Larghezza di un pulsante con icona e testo.
pub fn button_w(u: i32, fs: i32, txt: &str, ic: bool) -> i32 {
    let iw = if ic { u * 2 } else { 0 };
    let tw = if txt.is_empty() { 0 } else { text_w(fs, txt) + if ic { u / 3 } else { 0 } };
    iw + tw + u * 2
}

/// Un tasto disegnato come un tasto vero; ritorna la larghezza.
pub fn keycap<S: Surface + ?Sized>(s: &mut S, x: i32, y: i32, h: i32, fs: i32, key: &str) -> i32 {
    let w = text_w(fs, key) + h / 2;
    let w = w.max(h);
    let a = r(x, y, w, h);
    rr(s, a, h / 4, HOVER);
    fill(s, r(a.x + h / 8, a.y + a.h - 1, a.w - h / 4, 1), 0x454955);
    label_c(s, a, fs, key, TEXT);
    w
}

/// Larghezza di una riga d'aiuto (`hints`).
pub fn hints_w(fs: i32, u: i32, spec: &str) -> i32 {
    let kf = fs * 17 / 20;
    let mut w = 0;
    for (i, item) in spec.split(" · ").enumerate() {
        let (keys, desc) = item.split_once('|').unwrap_or(("", item));
        if i > 0 {
            w += u;
        }
        for k in keys.split(' ').filter(|k| !k.is_empty()) {
            w += (text_w(kf, k) + fs * 3 / 4).max(fs * 3 / 2) + u / 5;
        }
        w += text_w(fs, desc) + u / 5;
    }
    w
}

/// Riga d'aiuto con i tasti in evidenza: `"Ctrl+S|salva · F5|gioca · Frecce|sposta"`.
/// Le voci che non stanno in `a.w` si saltano (le prime sono le più importanti).
pub fn hints<S: Surface + ?Sized>(s: &mut S, a: Rect, fs: i32, u: i32, spec: &str) {
    let kf = fs * 17 / 20;
    let kh = (fs * 3 / 2).min(a.h - 2);
    let ky = a.y + (a.h - kh) / 2;
    let mut x = a.x;
    for (i, item) in spec.split(" · ").enumerate() {
        let one = hints_w(fs, u, item) + if i > 0 { u } else { 0 };
        if x + one > a.x + a.w {
            if i > 0 {
                continue;
            }
            // La prima voce sta sempre: si tronca.
        }
        if i > 0 {
            x += u;
        }
        let (keys, desc) = item.split_once('|').unwrap_or(("", item));
        for k in keys.split(' ').filter(|k| !k.is_empty()) {
            let kw = (text_w(kf, k) + fs * 3 / 4).max(fs * 3 / 2);
            rr(s, r(x, ky, kw, kh), kh / 4, HOVER);
            fill(s, r(x + kh / 6, ky + kh - 1, kw - kh / 3, 1), 0x454955);
            label_c(s, r(x, ky, kw, kh), kf, k, TEXT);
            x += kw + u / 5;
        }
        x += label(s, r(x, a.y, a.x + a.w - x, a.h), fs, desc, MUTED) + u / 5;
    }
}

/// Barra di scorrimento sottile sul bordo destro di `a` (niente se tutto è visibile).
pub fn scrollbar<S: Surface + ?Sized>(s: &mut S, a: Rect, u: i32, top: usize, vis: usize, total: usize) {
    if total <= vis || vis == 0 || a.h <= 0 {
        return;
    }
    let w = (u / 4).max(3);
    let x = a.x + a.w - w - 1;
    rr(s, r(x, a.y, w, a.h), w / 2, 0x24262C);
    let h = (a.h as i64 * vis as i64 / total as i64).max(u as i64) as i32;
    let y = a.y + ((a.h - h) as i64 * top.min(total - vis) as i64 / (total - vis) as i64) as i32;
    rr(s, r(x, y, w, h), w / 2, 0x4A4F5C);
}

/// Titolo di sezione: maiuscoletto grigio con una riga sottile fino al bordo destro.
pub fn section<S: Surface + ?Sized>(s: &mut S, a: Rect, fs: i32, u: i32, t: &str, rule: bool) {
    let f = fs * 4 / 5;
    let y = a.y + a.h - fs * 6 / 5 - u / 4;
    let up: String = t.to_uppercase();
    let w = text(s, a.x + u / 2, y, f, &up, DIM);
    if rule {
        let x = a.x + u / 2 + w + u / 2;
        fill(s, r(x, y + f * 3 / 4, a.x + a.w - x, 1), LINE);
    }
}

/// Testo d'invito al centro di `a` (stato vuoto): una riga principale e una di aiuto.
pub fn empty<S: Surface + ?Sized>(s: &mut S, a: Rect, fs: i32, main: &str, help: &str) {
    let lh = fs * 3 / 2;
    let y = a.y + a.h / 2 - if help.is_empty() { lh / 2 } else { lh };
    label_c(s, r(a.x, y, a.w, lh), fs, main, MUTED);
    if !help.is_empty() {
        label_c(s, r(a.x, y + lh, a.w, lh), fs * 9 / 10, help, DIM);
    }
}
