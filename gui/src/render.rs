//! Disegno della scrivania sopra un `Canvas`. Il canvas ritaglia da solo.
use crate::layout::*;
use crate::palette::Tok::{self, T0, T1, T2, T3};
use crate::apps::{num_str, FILES, LINE_H, TEXT_ROWS};
use crate::files::{self as fmui, Mode as FmMode};
use sysapps::vfs::{Id, ROOT};
use crate::chess::{self, Outcome};

const PIECE_LETTERS: [&str; 7] = ["", "P", "N", "B", "R", "Q", "K"];
use sysapps::browser::{parse_line, Line};
use crate::shell::{Shell, MENU_MAX};
use crate::icons::{cuts, BLOCK};

pub trait Canvas {
    fn fill(&mut self, r: Rect, t: Tok);
    fn text(&mut self, x: i32, y: i32, s: &str, t: Tok);
    /// Angoli arrotondati delle finestre: solo x86 (bibbia, sezione 6). GBA: retti.
    fn rounded(&self) -> bool {
        false
    }
    /// Grafica x86 (bibbia §3.1, §8): accenti per app, icone vere, pulsanti colorati.
    fn rich(&self) -> bool {
        false
    }
    /// Icona vera nella cella `cell` (16×16 logici = 32×32 fisici; 8×8 nei titoli). False se non disponibile.
    fn icon(&mut self, _cell: Rect, _label: &str, _app: u8) {}
    /// Rettangolo con angoli di raggio `radius`. Di base è pieno: i backend con angoli lo ridefiniscono.
    fn rect_rounded(&mut self, r: Rect, _radius: i32, t: Tok) {
        self.fill(r, t);
    }
    /// Icona vettoriale: rettangoli `(x, y, w, h)` su una griglia 16×16, scalati nella cella `cell`.
    fn icon_vec(&mut self, cell: Rect, rects: &[(i32, i32, i32, i32)], t: Tok) {
        for &(x, y, w, h) in rects {
            let px = cell.x + x * cell.w / 16;
            let py = cell.y + y * cell.h / 16;
            self.fill(Rect::new(px, py, (w * cell.w / 16).max(1), (h * cell.h / 16).max(1)), t);
        }
    }
    /// Menu a righe nel rettangolo `r`: la riga `sel` è evidenziata. Ogni riga è alta `MENU_ROW`.
    fn menu(&mut self, r: Rect, rows: &[&str], sel: usize) {
        self.fill(r, T0);
        for (i, label) in rows.iter().enumerate() {
            let y = r.y + i as i32 * MENU_ROW;
            if y + MENU_ROW > r.y + r.h {
                break;
            }
            let (bg, fg) = if i == sel { (T2, T0) } else { (T0, T2) };
            self.fill(Rect::new(r.x, y, r.w, MENU_ROW), bg);
            self.text(r.x + 2, y + (MENU_ROW - FONT_H) / 2, label, fg);
        }
    }
    /// Pixel con copertura `a` (0..=255) del token `t`, per l'antialiasing. Di base: soglia a metà (pixel pieno).
    /// Il backend a 32 bit può ridefinirlo per mescolare col fondo.
    fn blend(&mut self, x: i32, y: i32, a: u8, t: Tok) {
        if a >= 128 {
            self.fill(Rect::new(x, y, 1, 1), t);
        }
    }
    /// Backend con primitive antialiasate (angoli, cerchi, linee, poligoni): le cornici non usano pixel d'angolo a mano.
    fn smooth(&self) -> bool {
        false
    }
    /// Poligono pieno a regola pari, vertici in ordine (px logici). Di base: righe piene, senza antialiasing.
    fn poly(&mut self, pts: &[(i32, i32)], t: Tok) {
        let Some(y0) = pts.iter().map(|p| p.1).min() else { return };
        let y1 = pts.iter().map(|p| p.1).max().unwrap_or(y0);
        for y in y0..y1 {
            let mut xs = [0i32; 16];
            let mut n = 0;
            for i in 0..pts.len() {
                let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
                if (a.1 > y) != (b.1 > y) && n < xs.len() {
                    xs[n] = a.0 + (y - a.1) * (b.0 - a.0) / (b.1 - a.1);
                    n += 1;
                }
            }
            xs[..n].sort_unstable();
            for k in (0..n / 2 * 2).step_by(2) {
                if xs[k + 1] > xs[k] {
                    self.fill(Rect::new(xs[k], y, xs[k + 1] - xs[k], 1), t);
                }
            }
        }
    }
    /// Testo vettoriale con antialiasing (`vfont`): `size` px per em. Ritorna la larghezza in px.
    fn vtext(&mut self, x: i32, y: i32, size: i32, s: &str, t: Tok) -> i32
    where
        Self: Sized,
    {
        crate::vfont::draw_text(self, x, y, size, s, t)
    }
    /// Segmento di spessore `w` (px, minimo 1), da `(x1, y1)` a `(x2, y2)`. Di base: quadrati pieni lungo Bresenham.
    fn line(&mut self, x1: i32, y1: i32, x2: i32, y2: i32, w: i32, t: Tok) {
        let w = w.max(1);
        let (dx, dy) = ((x2 - x1).abs(), -(y2 - y1).abs());
        let (sx, sy) = (if x1 < x2 { 1 } else { -1 }, if y1 < y2 { 1 } else { -1 });
        let (mut x, mut y, mut err) = (x1, y1, dx + dy);
        loop {
            self.fill(Rect::new(x - w / 2, y - w / 2, w, w), t);
            if x == x2 && y == y2 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
    }
}

/// Raggio degli angoli delle finestre e dei pulsanti circolari (px logici).
const CORNER: i32 = 4;

/// Smussa i quattro angoli della finestra `f` con il fondo T0 (raggio 4 px logici).
fn round_corners<C: Canvas>(c: &mut C, f: Rect) {
    const CUT: [i32; 4] = [3, 2, 1, 0];
    for (dy, &w) in CUT.iter().enumerate() {
        let dy = dy as i32;
        if w == 0 {
            continue;
        }
        c.fill(Rect::new(f.x, f.y + dy, w, 1), T0);
        c.fill(Rect::new(f.x + f.w - w, f.y + dy, w, 1), T0);
        c.fill(Rect::new(f.x, f.y + f.h - 1 - dy, w, 1), T0);
        c.fill(Rect::new(f.x + f.w - w, f.y + f.h - 1 - dy, w, 1), T0);
    }
}

/// Tasti della calcolatrice, 4 colonne × 5 righe; `""` è cella vuota. Solo etichette: la logica è in `Calc`.
const CALC_KEYS: [&str; 20] = [
    "7", "8", "9", "/", //
    "4", "5", "6", "*", //
    "1", "2", "3", "-", //
    "0", ".", "=", "+", //
    "C", "", "", "",
];

/// Direzione di una lancetta in gradi (0 = ore 12, senso orario), come `(sin, -cos)` ×1000.
/// Seno di Bhaskara I (errore < 0,2%): solo interi, nessuna tabella.
fn hand(deg: i32) -> (i32, i32) {
    fn sin(d: i32) -> i32 {
        let d = d.rem_euclid(360);
        if d >= 180 {
            return -sin(d - 180);
        }
        let p = d * (180 - d);
        16 * p * 1000 / (40500 - p)
    }
    (sin(deg), -sin(deg + 90))
}

/// Prefisso di `s` che entra in `cols` colonne di testo (4 px per carattere).
fn clip(s: &str, cols: i32) -> &str {
    let n = (cols.max(0) as usize).min(s.len());
    s.get(..n).unwrap_or("")
}

/// Larghezza in px di `s`: vettoriale sui backend ricchi, bitmap (3×5 o 5×7) altrove.
fn text_w(rich: bool, s: &str) -> i32 {
    if rich {
        crate::vfont::advance(LINE_H - 1, s)
    } else {
        s.len() as i32 * (FONT_W + 1)
    }
}

/// Riga di testo in `x` entro `w` px: `vtext` sui backend ricchi, bitmap altrove (GBA invariato).
fn label<C: Canvas>(c: &mut C, x: i32, y: i32, w: i32, s: &str, t: Tok, cols: i32) {
    if c.rich() {
        if text_w(true, s) <= w {
            c.vtext(x, y, LINE_H - 1, s, t);
            return;
        }
        // Non entra: prefisso più ".." (puntini di sospensione in ASCII).
        let dots = text_w(true, "..");
        let mut n = s.len();
        while n > 0 && (!s.is_char_boundary(n) || text_w(true, &s[..n]) + dots > w) {
            n -= 1;
        }
        let used = c.vtext(x, y, LINE_H - 1, &s[..n], t);
        if n > 0 && used + dots <= w {
            c.vtext(x + used, y, LINE_H - 1, "..", t);
        }
    } else {
        c.text(x, y, clip(s, cols), t);
    }
}

/// Barra di scorrimento sottile senza frecce (bibbia §13): binario T3, cursore T2.
/// `total` righe, `shown` visibili, `first` prima visibile. Niente se tutto entra.
pub fn scrollbar<C: Canvas>(c: &mut C, track: Rect, total: usize, shown: usize, first: usize) {
    if total <= shown || track.h <= 2 {
        return;
    }
    c.rect_rounded(track, 1, T3);
    let h = (track.h as usize * shown / total).max(3) as i32;
    let y = track.y + ((track.h - h) as usize * first / (total - shown).max(1)) as i32;
    c.rect_rounded(Rect::new(track.x, y.min(track.y + track.h - h), track.w, h), 1, T2);
}

/// Terminale: scrollback e riga di comando in fondo, cursore a barra T2, barra di scorrimento.
fn draw_console<C: Canvas>(c: &mut C, s: &Shell, cc: Rect) {
    let con = &s.con;
    let rich = c.rich();
    let rows = (cc.h / LINE_H).max(1) as usize;
    let tw = cc.w - 3;
    let cols = tw / (FONT_W + 1);
    // Righe visive dal fondo: la riga di comando (se non si scorre), poi le righe memorizzate
    // andate a capo alla larghezza della finestra.
    let end = con.len() - con.scroll.min(con.len());
    let prompt_row = con.scroll == 0;
    let mut vis = [(0usize, 0usize, 0usize); 64];
    let mut nv = 0;
    let room = rows.min(vis.len()) - prompt_row as usize;
    let mut idx = end;
    while idx > 0 && nv < room {
        idx -= 1;
        let line = con.line(idx);
        let mut pieces = [(0usize, 0usize); 16];
        let mut np = 0;
        let mut at = 0;
        loop {
            let n = wrap_cut(rich, &line[at..], tw);
            if np < pieces.len() {
                pieces[np] = (at, at + n);
                np += 1;
            }
            at += n;
            if at >= line.len() {
                break;
            }
        }
        for &(p0, p1) in pieces[..np].iter().rev() {
            if nv < room {
                vis[nv] = (idx, p0, p1);
                nv += 1;
            }
        }
    }
    for (k, &(li, p0, p1)) in vis[..nv].iter().rev().enumerate() {
        let y = cc.y + k as i32 * LINE_H;
        label(c, cc.x, y, tw, con.line(li).get(p0..p1).unwrap_or(""), T0, cols);
    }
    if prompt_row {
        let y = cc.y + nv as i32 * LINE_H;
        let mut pb = [0u8; 24];
        let p = con.prompt(&s.fs, &mut pb);
        label(c, cc.x, y, tw, p, T2, cols);
        let px = cc.x + text_w(rich, p);
        // Riga lunga: scorre in orizzontale per tenere visibile il cursore.
        let input = con.input();
        let avail = cc.x + tw - px - 2;
        let mut from = 0;
        while from < con.cur && text_w(rich, input.get(from..con.cur).unwrap_or("")) > avail {
            from += 1;
        }
        let shown = input.get(from..).unwrap_or("");
        label(c, px, y, cc.x + tw - px, shown, T0, cols - p.len() as i32);
        let cx = px + text_w(rich, input.get(from..con.cur).unwrap_or(""));
        if cx < cc.x + tw {
            c.fill(Rect::new(cx, y, 1, LINE_H - 1), T2);
        }
    }
    let total = con.len() + 1;
    scrollbar(c, Rect::new(cc.x + cc.w - 2, cc.y, 2, cc.h), total, rows, total.saturating_sub(rows + con.scroll.min(con.len())));
}

/// Byte di `s` che entrano in `w` px (almeno un carattere): a capo sull'ultimo spazio se c'è.
pub fn wrap_cut(rich: bool, s: &str, w: i32) -> usize {
    if s.is_empty() || text_w(rich, s) <= w {
        return s.len().max(1).min(s.len());
    }
    let (mut lo, mut hi) = (1usize, s.len());
    // Il prefisso più lungo che entra (ricerca binaria sui confini di carattere ASCII).
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        if text_w(rich, s.get(..mid).unwrap_or(s)) <= w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    match s[..lo].rfind(' ') {
        Some(sp) if sp > 0 => sp + 1,
        _ => lo,
    }
}

/// Icone vettoriali di file e cartella (griglia 16×16 di `icon_vec`).
const DOC_ICON: &[(i32, i32, i32, i32)] = &[(3, 1, 10, 14)];
const DOC_LINES: &[(i32, i32, i32, i32)] = &[(5, 5, 6, 1), (5, 8, 6, 1), (5, 11, 4, 1)];
const DIR_TAB: &[(i32, i32, i32, i32)] = &[(1, 2, 6, 3)];
const DIR_BODY: &[(i32, i32, i32, i32)] = &[(1, 4, 14, 10)];
const GRID_GLYPH: &[(i32, i32, i32, i32)] = &[(2, 2, 5, 5), (9, 2, 5, 5), (2, 9, 5, 5), (9, 9, 5, 5)];
const LIST_GLYPH: &[(i32, i32, i32, i32)] = &[(2, 3, 12, 2), (2, 7, 12, 2), (2, 11, 12, 2)];
const UP_GLYPH: &[(i32, i32, i32, i32)] = &[(7, 3, 2, 10), (5, 5, 6, 2), (3, 7, 2, 2), (11, 7, 2, 2)];

/// Icona di un elemento del file system nella cella `r` (quadrata).
fn fs_icon<C: Canvas>(c: &mut C, r: Rect, dir: bool) {
    if dir {
        let col = if c.rich() { Tok::A(1) } else { T2 };
        c.icon_vec(r, DIR_TAB, col);
        c.icon_vec(r, DIR_BODY, col);
    } else {
        c.icon_vec(r, DOC_ICON, T3);
        c.icon_vec(r, DOC_LINES, T0);
    }
}

/// "12 byte" o "3 elementi" per l'elemento `id`.
fn size_label<'b>(s: &Shell, id: Id, buf: &'b mut [u8; 32]) -> &'b str {
    let (n, unit) = if s.fs.is_dir(id) { (s.fs.count(id), " elem.") } else { (s.fs.body(id).len(), " byte") };
    let mut nb = [0u8; 21];
    let d = num_str(n as i64, &mut nb);
    let k = d.len();
    buf[..k].copy_from_slice(d.as_bytes());
    buf[k..k + unit.len()].copy_from_slice(unit.as_bytes());
    core::str::from_utf8(&buf[..k + unit.len()]).unwrap_or("")
}

/// Campo di testo (bibbia §13): riquadro sottile T2, fondo T1, cursore a barra.
fn text_field<C: Canvas>(c: &mut C, r: Rect, text: &str, cur: usize) {
    c.rect_rounded(r, 2, T2);
    c.rect_rounded(r.inset(1), 1, T1);
    let rich = c.rich();
    label(c, r.x + 2, r.y + 1, r.w - 4, text, T0, (r.w - 4) / (FONT_W + 1));
    let cx = r.x + 2 + text_w(rich, text.get(..cur).unwrap_or(text));
    if cx < r.x + r.w - 1 {
        c.fill(Rect::new(cx, r.y + 1, 1, r.h - 2), T2);
    }
}

/// Pulsante con etichetta centrata; `focus` lo contorna in T0.
fn button<C: Canvas>(c: &mut C, r: Rect, text: &str, fill: Tok, focus: bool) {
    if focus {
        c.rect_rounded(r.inset(-1), 3, T0);
    }
    c.rect_rounded(r, 2, fill);
    let rich = c.rich();
    let w = text_w(rich, text);
    label(c, r.x + (r.w - w).max(0) / 2, r.y + (r.h - LINE_H) / 2 + 1, r.w, text, T0, r.w / (FONT_W + 1));
}

/// File manager: barra con percorso, lista o griglia, anteprima, stato, finestre di conferma.
fn draw_files<C: Canvas>(c: &mut C, s: &Shell, cc: Rect) {
    let fm = &s.fm;
    let fs = &s.fs;
    let lay = fmui::layout(cc);
    let rich = c.rich();
    // Barra: pulsante su, percorso a pezzi (l'ultimo in T2), lista/griglia.
    c.rect_rounded(lay.up, 2, if fm.dir == ROOT { T1 } else { T3 });
    c.icon_vec(lay.up.inset(1), UP_GLYPH, T0);
    if let FmMode::View { id, .. } = fm.mode {
        label(c, lay.up.x + lay.up.w + 3, lay.bar.y + 2, lay.bar.w - lay.up.w - 3, fs.name(id), T0, 30);
    } else {
        fmui::crumbs(fs, fm.dir, lay.bar, |r, id, name| {
            c.rect_rounded(r, 2, if id == fm.dir { T2 } else { T3 });
            label(c, r.x + 2, r.y + 1, r.w - 2, name, T0, r.w / (FONT_W + 1));
        });
        c.rect_rounded(lay.view, 2, T3);
        c.icon_vec(lay.view.inset(1), if fm.grid { LIST_GLYPH } else { GRID_GLYPH }, T0);
    }
    c.fill(Rect::new(cc.x, lay.bar.y + lay.bar.h, cc.w, 1), T3);

    if let FmMode::View { id, scroll } = fm.mode {
        let body = Rect::new(cc.x, lay.list.y, cc.w - 3, cc.y + cc.h - lay.list.y);
        let rows = (body.h / LINE_H).max(1) as usize;
        let text = fs.body(id);
        for (k, line) in text.lines().skip(scroll).take(rows).enumerate() {
            label(c, body.x, body.y + k as i32 * LINE_H, body.w, line, T0, body.w / (FONT_W + 1));
        }
        scrollbar(c, Rect::new(cc.x + cc.w - 2, body.y, 2, body.h), text.lines().count(), rows, scroll);
        return;
    }

    let mut ids = [ROOT; fmui::N];
    let n = fm.entries(fs, &mut ids);
    if n == 0 {
        label(c, lay.list.x + 4, lay.list.y + 4, lay.list.w - 8, "cartella vuota", T3, 20);
    }
    for (i, &id) in ids[..n].iter().enumerate() {
        let Some(r) = fmui::item_rect(lay.list, fm.grid, fm.scroll, i) else { continue };
        let marked = fm.is_marked(id);
        let cut = fm.cut && fm.clip & (1u64 << (id % 64)) != 0;
        if i == fm.sel {
            c.rect_rounded(r, 2, T2);
        } else if marked {
            c.rect_rounded(r, 2, T3);
        }
        let renaming = matches!(fm.mode, FmMode::Rename { id: rid, .. } if rid == id);
        if fm.grid {
            let ic = Rect::new(r.x + (r.w - 16) / 2, r.y + 2, 16, 16);
            fs_icon(c, ic, fs.is_dir(id));
            if cut {
                c.fill(Rect::new(ic.x, ic.y + 15, 16, 1), T0);
            }
            let name = fs.name(id);
            let w = text_w(rich, name).min(r.w - 2);
            label(c, r.x + (r.w - w) / 2, r.y + 19, r.w - 2, name, T0, (r.w - 2) / (FONT_W + 1));
        } else {
            let ic = Rect::new(r.x + 2, r.y + 1, ROW_ICON, ROW_ICON);
            fs_icon(c, ic, fs.is_dir(id));
            if marked {
                c.fill(Rect::new(r.x, r.y + 2, 1, r.h - 4), T0);
            }
            let tx = ic.x + ic.w + 3;
            let mut sb = [0u8; 32];
            let size = size_label(s, id, &mut sb);
            let sw = text_w(rich, size);
            let show_size = r.w > 110;
            let name_w = r.x + r.w - tx - if show_size { sw + 6 } else { 2 };
            if !renaming {
                label(c, tx, r.y + 1, name_w, fs.name(id), if cut { T3 } else { T0 }, name_w / (FONT_W + 1));
            }
            if show_size {
                label(c, r.x + r.w - sw - 3, r.y + 1, sw + 2, size, if i == fm.sel { T0 } else { T3 }, 12);
            }
        }
        if let FmMode::Rename { buf, len, cur, .. } = fm.mode {
            if renaming {
                let f = if fm.grid { Rect::new(r.x - 4, r.y + r.h - LINE_H - 2, r.w + 8, LINE_H + 2) } else { Rect::new(r.x + ROW_ICON + 4, r.y, r.w - ROW_ICON - 4, r.h) };
                text_field(c, f, core::str::from_utf8(&buf[..len]).unwrap_or(""), cur);
            }
        }
    }
    let total = if fm.grid { n.div_ceil(fmui::grid_cols(lay.list)) } else { n };
    scrollbar(c, Rect::new(lay.list.x + lay.list.w - 2, lay.list.y, 2, lay.list.h), total, fmui::visible_rows(lay.list, fm.grid), fm.scroll);

    // Anteprima: icona grande, nome, tipo e misura, prime righe del testo.
    if let Some(p) = lay.preview {
        c.fill(Rect::new(p.x - 2, p.y, 1, p.h), T3);
        if let Some(id) = fm.current(fs) {
            let ic = Rect::new(p.x + 2, p.y + 2, 24, 24);
            fs_icon(c, ic, fs.is_dir(id));
            label(c, ic.x + 27, p.y + 4, p.w - 31, fs.name(id), T0, 20);
            let mut sb = [0u8; 32];
            let what = if fs.is_dir(id) { "cartella" } else { "testo" };
            label(c, ic.x + 27, p.y + 4 + LINE_H, p.w - 31, what, T3, 20);
            label(c, ic.x + 27, p.y + 4 + 2 * LINE_H, p.w - 31, size_label(s, id, &mut sb), T3, 20);
            let ty = p.y + 30 + LINE_H;
            c.fill(Rect::new(p.x + 2, ty - 3, p.w - 4, 1), T3);
            let rows = ((p.y + p.h - ty) / LINE_H).max(0) as usize;
            if fs.is_dir(id) {
                let mut kids = [ROOT; fmui::N];
                let k = fs.list(id, &mut kids);
                for (j, &kid) in kids[..k].iter().take(rows).enumerate() {
                    let y = ty + j as i32 * LINE_H;
                    fs_icon(c, Rect::new(p.x + 2, y, LINE_H - 1, LINE_H - 1), fs.is_dir(kid));
                    label(c, p.x + 3 + LINE_H, y, p.w - LINE_H - 5, fs.name(kid), T0, 20);
                }
            } else {
                for (j, line) in fs.body(id).lines().take(rows).enumerate() {
                    label(c, p.x + 2, ty + j as i32 * LINE_H, p.w - 4, line, T0, p.w / (FONT_W + 1));
                }
            }
        }
    }

    // Stato: messaggio, oppure numero di elementi e segnati; appunti a destra.
    c.fill(Rect::new(cc.x, lay.status.y - 1, cc.w, 1), T3);
    let mut sb = [0u8; 48];
    let msg = fm.message();
    let left = if !msg.is_empty() {
        msg
    } else {
        let mut nb = [0u8; 21];
        let mut k = 0;
        for part in [num_str(n as i64, &mut nb), " elementi"] {
            sb[k..k + part.len()].copy_from_slice(part.as_bytes());
            k += part.len();
        }
        if fm.marked_count() > 0 {
            let mut mb = [0u8; 21];
            for part in [", ", num_str(fm.marked_count() as i64, &mut mb), " segnati"] {
                sb[k..k + part.len()].copy_from_slice(part.as_bytes());
                k += part.len();
            }
        }
        core::str::from_utf8(&sb[..k]).unwrap_or("")
    };
    label(c, lay.status.x, lay.status.y, lay.status.w * 2 / 3, left, T0, 40);
    if fm.clip != 0 {
        let t = if fm.cut { "da spostare" } else { "negli appunti" };
        let w = text_w(rich, t);
        label(c, lay.status.x + lay.status.w - w - 1, lay.status.y, w + 1, t, T2, 14);
    }

    // Conferma di eliminazione, sopra a tutto.
    if let FmMode::Confirm { targets, yes } = fm.mode {
        let (b, no, ok) = fmui::confirm_rects(cc);
        c.rect_rounded(b.inset(-1), CORNER, T0);
        c.rect_rounded(b, CORNER, T1);
        let mut nb = [0u8; 21];
        let mut q = [0u8; 40];
        let mut k = 0;
        for part in ["Eliminare ", num_str(targets.count_ones() as i64, &mut nb), if targets.count_ones() == 1 { " elemento?" } else { " elementi?" }] {
            q[k..k + part.len()].copy_from_slice(part.as_bytes());
            k += part.len();
        }
        label(c, b.x + 4, b.y + 4, b.w - 8, core::str::from_utf8(&q[..k]).unwrap_or(""), T0, 30);
        label(c, b.x + 4, b.y + 4 + LINE_H, b.w - 8, "Non si puo' annullare.", T3, 30);
        button(c, no, "Annulla", T3, !yes);
        button(c, ok, "Elimina", if rich { Tok::A(11) } else { T2 }, yes);
    }
}

/// Impostazioni: colonna dei pannelli, righe del pannello, stato e pulsante Salva.
fn draw_settings<C: Canvas>(c: &mut C, s: &Shell, cc: Rect) {
    use crate::settings::{self as st, RowKind};
    let set = &s.set;
    let l = s.prefs.lang;
    let lay = st::layout(cc);
    let rich = c.rich();
    // Colonna: pannello scelto in T2 (T3 se il fuoco è sulle righe).
    for (i, (it, en)) in st::PANELS.iter().enumerate() {
        let r = st::side_row(&lay, i);
        if i == set.panel {
            c.rect_rounded(r, 2, if set.inside { T3 } else { T2 });
        }
        label(c, r.x + 3, r.y + 2, r.w - 4, st::tr(l, it, en), T0, r.w / (FONT_W + 1));
    }
    c.fill(Rect::new(lay.side.x + lay.side.w + 1, lay.side.y, 1, lay.side.h), T3);
    let (it, en) = st::PANELS[set.panel];
    if rich {
        c.vtext(lay.title.x, lay.title.y + 1, LINE_H, st::tr(l, it, en), T0);
    } else {
        c.text(lay.title.x, lay.title.y + 2, st::tr(l, it, en), T0);
    }
    c.fill(Rect::new(lay.title.x, lay.title.y + lay.title.h, lay.title.w, 1), T3);
    let n = st::rows(set.panel);
    for i in 0..n {
        let Some(r) = st::list_row(&lay, set.scroll, i) else { continue };
        let mut buf = [0u8; 40];
        let row = st::row(&s.prefs, s.theme, &s.sys, set.panel, i, &mut buf);
        if set.inside && i == set.row {
            c.rect_rounded(r, 2, T2);
        }
        let mut x = r.x + 3;
        if let RowKind::Choice(on) = row.kind {
            // Pallino di scelta: anello T0, pieno se attivo.
            let d = Rect::new(r.x + 2, r.y + (r.h - 7) / 2, 7, 7);
            c.rect_rounded(d, 3, T0);
            c.rect_rounded(d.inset(1), 2, if on { T0 } else { T1 });
            if on {
                c.rect_rounded(d.inset(2), 1, T2);
            }
            x = d.x + d.w + 3;
        }
        let ink = if row.kind == RowKind::Info { T3 } else { T0 };
        let vw = text_w(rich, row.value);
        label(c, x, r.y + 2, r.x + r.w - x - vw - 6, row.label, if set.inside && i == set.row { T0 } else { ink }, 24);
        match (row.kind, set.edit) {
            (RowKind::Field, Some((b, len, cur))) => {
                let f = Rect::new(r.x + r.w / 2, r.y + 1, r.w / 2 - 2, r.h - 2);
                text_field(c, f, core::str::from_utf8(&b[..len]).unwrap_or(""), cur);
            }
            (RowKind::Field, None) => {
                let f = Rect::new(r.x + r.w / 2, r.y + 1, r.w / 2 - 2, r.h - 2);
                c.rect_rounded(f, 2, T3);
                c.rect_rounded(f.inset(1), 1, T1);
                label(c, f.x + 2, f.y + 1, f.w - 4, row.value, T0, f.w / (FONT_W + 1));
            }
            (RowKind::Value, _) if s.set.panel == st::P_SCREEN && i == 0 => {
                // Interruttore: pista arrotondata, pomello a destra se attivo.
                let sw = Rect::new(r.x + r.w - 20, r.y + 2, 16, r.h - 4);
                let on = s.prefs.anim;
                c.rect_rounded(sw, sw.h / 2, if on { T2 } else { T3 });
                let k = sw.h - 2;
                c.rect_rounded(Rect::new(if on { sw.x + sw.w - k - 1 } else { sw.x + 1 }, sw.y + 1, k, k), k / 2, T1);
            }
            _ => label(c, r.x + r.w - vw - 3, r.y + 2, vw + 2, row.value, ink, 20),
        }
    }
    let vis = (lay.list.h / st::ROW_H).max(1) as usize;
    scrollbar(c, Rect::new(lay.list.x + lay.list.w - 2, lay.list.y, 2, lay.list.h), n, vis, set.scroll);
    if set.panel == st::P_THEME {
        // Anteprima dei quattro token del tema attivo.
        let y = lay.list.y + n as i32 * st::ROW_H + 4;
        for (k, t) in [T0, T1, T2, T3].into_iter().enumerate() {
            let r = Rect::new(lay.list.x + 3 + k as i32 * 14, y, 12, 12);
            c.rect_rounded(r.inset(-1), 3, T0);
            c.rect_rounded(r, 2, t);
        }
    }
    label(c, lay.status.x, lay.status.y + 2, lay.status.w, set.status(l), if set.note >= 2 { T2 } else { T3 }, 30);
    button(c, lay.save, st::tr(l, "Salva", "Save"), if set.dirty { T2 } else { T3 }, false);
}

/// Lato dell'icona nelle righe della lista dei file.
const ROW_ICON: i32 = fmui::ROW_H - 2;

/// Contenuto di una finestra: stato vero per FILE, TERM, CALC; testo statico per le altre.
fn draw_app<C: Canvas>(c: &mut C, s: &Shell, app: u8, cc: Rect) {
    let cols = cc.w / (FONT_W + 1);
    let rows = (cc.h / LINE_H).max(0) as usize;
    let row_y = |k: usize| cc.y + k as i32 * LINE_H;
    match app {
        1 => draw_files(c, s, cc),
        2 => draw_console(c, s, cc),
        3 => {
            // Display T2 con cifre T0; tasti 4×5 arrotondati (T1), etichetta vettoriale.
            let mut buf = [0u8; 21];
            let shown = s.calc.show(&mut buf);
            let disp = Rect::new(cc.x, cc.y, cc.w, 10);
            c.rect_rounded(disp, 2, T0);
            c.vtext(disp.x + 2, disp.y + 1, 8, shown, T1);
            let gy = disp.y + disp.h + 2;
            let (gap, kw) = (1, (cc.w - 3) / 4);
            let kh = ((cc.y + cc.h - gy - 4) / 5).max(4);
            for (i, key) in CALC_KEYS.iter().enumerate() {
                if key.is_empty() {
                    continue;
                }
                let (col, row) = ((i % 4) as i32, (i / 4) as i32);
                let k = Rect::new(cc.x + col * (kw + gap), gy + row * (kh + gap), kw, kh - gap);
                c.rect_rounded(k, 2, T2);
                c.vtext(k.x + kw / 2 - 2, k.y + (k.h - kh / 2) / 2, (kh - 2).clamp(3, 8), key, T1);
            }
        }
        4 => {
            // Pagina dalla riga di scorrimento; i collegamenti con la selezione in T2.
            if let Some(body) = s.browser.current() {
                let (mut link, mut row) = (0usize, 0usize);
                for (i, line) in body.lines().enumerate() {
                    let is_link = matches!(parse_line(line), Line::Link { .. });
                    if i < s.bscroll {
                        link += is_link as usize;
                        continue;
                    }
                    if row >= TEXT_ROWS.min(rows) {
                        break;
                    }
                    let y = row_y(row);
                    row += 1;
                    match parse_line(line) {
                        Line::Heading(t) | Line::Text(t) => c.text(cc.x, y, clip(t, cols), T0),
                        Line::Link { label, .. } => {
                            if link == s.bsel {
                                c.fill(Rect::new(cc.x, y, cc.w, LINE_H), T2);
                            }
                            c.text(cc.x + 1, y + 1, clip(label, cols - 1), T0);
                            link += 1;
                        }
                    }
                }
            }
        }
        5 | 9 => {
            // Buffer dell'editor (5) o dell'IDE (9), cursore T2, e in fondo il pannello dell'uscita di F5.
            let ed = if app == 9 { &s.ide } else { &s.editor };
            // IDE: prima riga il nome del file (L lo cambia), il testo sotto.
            let off = if app == 9 { 1 } else { 0 };
            if app == 9 {
                c.text(cc.x, row_y(0), clip(FILES[s.ide_sel].0, cols), T0);
            }
            let code = ed.lines().min(7 - off);
            for i in 0..code {
                label(c, cc.x, row_y(i + off), cc.w, ed.line(i), T0, cols);
            }
            let (r, col) = ed.cursor();
            if r < code {
                let line = ed.line(r);
                let cx = cc.x + text_w(c.rich(), line.get(..col).unwrap_or(line));
                if cx + FONT_W <= cc.x + cc.w {
                    c.rect_rounded(Rect::new(cx, row_y(r + off), FONT_W, FONT_H), 1, T2);
                }
            }
            if rows >= TEXT_ROWS {
                c.fill(Rect::new(cc.x, row_y(7), cc.w, 1), T3);
                let o = &s.eout;
                for k in 0..o.hn.min(2) {
                    let idx = o.hn - o.hn.min(2) + k;
                    let line = core::str::from_utf8(&o.hist[idx][..o.hl[idx]]).unwrap_or("");
                    c.text(cc.x, row_y(8 + k), clip(line, cols), T0);
                }
            }
        }
        6 => draw_settings(c, s, cc),
        7 => {
            // Quadrante analogico (ore e minuti) a sinistra, orario digitale a destra.
            let b = &s.clock;
            let (h, m) = ((b[0] - b'0') as i32 * 10 + (b[1] - b'0') as i32, (b[3] - b'0') as i32 * 10 + (b[4] - b'0') as i32);
            let d = cc.h.min(cc.w * 2 / 3);
            let face = Rect::new(cc.x, cc.y, d, d);
            c.rect_rounded(face, d / 3, T0);
            let (cx, cy, r) = (face.x + d / 2, face.y + d / 2, d / 2 - 2);
            for k in 0..12 {
                let (dx, dy) = hand(k * 30);
                c.line(cx + dx * r / 1000, cy + dy * r / 1000, cx + dx * (r - 2) / 1000, cy + dy * (r - 2) / 1000, 1, T2);
            }
            let (dx, dy) = hand((h % 12 * 60 + m) / 2);
            c.line(cx, cy, cx + dx * r / 2000, cy + dy * r / 2000, 2, T2);
            let (dx, dy) = hand(m * 6);
            c.line(cx, cy, cx + dx * r * 9 / 10000, cy + dy * r * 9 / 10000, 1, T2);
            let tx = face.x + d + 3;
            c.vtext(tx, cc.y + cc.h / 2 - 6, 7, core::str::from_utf8(b).unwrap_or(""), T2);
            c.vtext(tx, cc.y + cc.h / 2 + 6, 5, "EUROPA ROMA", T2);
        }
        8 => {
            // Lettore: nome del file scelto (←/→), poi il testo con scorrimento (↑/↓).
            let (name, body) = s.files_list[s.files.sel];
            label(c, cc.x, row_y(0), cc.w, name, T0, cols);
            c.fill(Rect::new(cc.x, row_y(1), cc.w, 1), T3);
            for (k, line) in body.lines().skip(s.rscroll).take(rows.min(TEXT_ROWS) - 2).enumerate() {
                label(c, cc.x, row_y(k + 2), cc.w, line, T0, cols);
            }
        }
        10 => {
            // Documento: nome e posizione (←/→), poi il testo con scorrimento (↑/↓).
            const NAMES: [&str; 4] = ["DOCX", "PDF", "PPTX", "XLSX"];
            c.text(cc.x, row_y(0), clip(NAMES[s.doc_sel], cols), T0);
            c.fill(Rect::new(cc.x, row_y(1), cc.w, 1), T3);
            let text = s.docs[s.doc_sel];
            for (k, line) in text.split(|&b| b == b'\n').skip(s.rscroll).take(rows.min(TEXT_ROWS) - 2).enumerate() {
                c.text(cc.x, row_y(k + 2), clip(core::str::from_utf8(line).unwrap_or(""), cols), T0);
            }
        }
        11 => {
            // Scacchi: scacchiera 8×8 (cursore in T2, case scure in T3), poi lo stato.
            const CW: i32 = 10;
            const CH: i32 = 8;
            let (ox, oy) = (cc.x + 4, cc.y + 2);
            for r in 0..8u8 {
                for f in 0..8u8 {
                    let sq = (7 - r) * 8 + f;
                    let (x, y) = (ox + f as i32 * CW, oy + r as i32 * CH);
                    if ((7 - r) + f) % 2 == 0 {
                        c.fill(Rect::new(x, y, CW, CH), T3);
                    }
                    if sq == s.chess.cur {
                        c.fill(Rect::new(x, y, CW, CH), T2);
                    }
                    let p = s.board.sq[sq as usize];
                    if p != 0 {
                        let ink = if p >> 3 == chess::WHITE { T0 } else { T2 };
                        c.text(x + 3, y + 1, PIECE_LETTERS[(p & 7) as usize], ink);
                    }
                }
            }
            let msg = match s.board.outcome() {
                Outcome::Checkmate(w) if w == chess::WHITE => "BIANCO HA VINTO",
                Outcome::Checkmate(_) => "NERO HA VINTO",
                Outcome::Stalemate => "PATTA",
                Outcome::Check => "SCACCO",
                Outcome::Ongoing if s.board.turn == chess::WHITE => "TOCCA AL BIANCO",
                Outcome::Ongoing => "TOCCA AL NERO",
            };
            c.text(cc.x + 4, oy + 8 * CH + 3, clip(msg, cols), T0);
        }
        _ => {}
    }
}

/// Sfondo a colline (scelta di Ivan): onde triangolari in T2 dal 70% in giù.
fn hills<C: Canvas>(c: &mut C, w: i32, h: i32) {
    let (base, amp, period) = (h * 7 / 10, h / 8, (w / 2).max(2));
    if c.rich() {
        // Vettoriale: un poligono con picchi e valli ogni `period / 2`, chiuso in basso.
        let q = period / 2;
        let pts = [(0, base), (q, base - amp), (2 * q, base), (3 * q, base - amp), (w, base), (w, h), (0, h)];
        c.poly(&pts, T2);
        return;
    }
    for x in 0..w {
        let t = x % period;
        let tri = if t * 2 < period { t * 2 } else { (period - t) * 2 };
        let top = base - amp * tri / period;
        c.fill(Rect::new(x, top, 1, h - top), T2);
    }
}

/// Puntatore a freccia: riempimento T1 con bordo T3 (chiaro, visibile sullo sfondo T0).
pub fn pointer<C: Canvas>(c: &mut C, x: i32, y: i32) {
    for k in 0..12 {
        c.fill(Rect::new(x, y + k, 2 + k * 2 / 3, 1), T3);
    }
    for k in 0..10 {
        let w = k * 2 / 3;
        if w > 0 {
            c.fill(Rect::new(x + 1, y + k + 1, w, 1), T1);
        }
    }
}

/// Banner di notifica sotto la barra, centrato, T2 con testo T0 (bibbia §13).
fn notice<C: Canvas>(c: &mut C, s: &Shell) {
    let msg = s.notice();
    if msg.is_empty() {
        return;
    }
    let w = msg.len() as i32 * (FONT_W + 1) + 12;
    let x = (s.w - w) / 2;
    c.fill(Rect::new(x, BAR_H + 2, w, FONT_H + 4), T2);
    c.text(x + 6, BAR_H + 4, msg, T0);
}

/// Simbolo del pulsante 8×8: `-` (riduci), `+` (massimizza), `x` (chiudi). Bibbia §13.
fn glyph<C: Canvas>(c: &mut C, r: Rect, sym: char, col: Tok) {
    if c.smooth() {
        // `-` e `+` sono barre piene da 2 px centrate (come nel ramo pixel): nitide e senza sbavature.
        // `x` è un tratto antialiasato con estremi simmetrici sul centro del pulsante.
        let (x0, x1) = (r.x + 1, r.x + r.w - 2);
        let (y0, y1) = (r.y + 1, r.y + r.h - 2);
        match sym {
            '-' => c.fill(Rect::new(r.x + 1, r.y + 3, 6, 2), col),
            '+' => {
                c.fill(Rect::new(r.x + 1, r.y + 3, 6, 2), col);
                c.fill(Rect::new(r.x + 3, r.y + 1, 2, 6), col);
            }
            _ => {
                c.line(x0, y0, x1, y1, 1, col);
                c.line(x1, y0, x0, y1, 1, col);
            }
        }
        return;
    }
    match sym {
        '-' => c.fill(Rect::new(r.x + 1, r.y + 3, 6, 2), col),
        '+' => {
            c.fill(Rect::new(r.x + 1, r.y + 3, 6, 2), col);
            c.fill(Rect::new(r.x + 3, r.y + 1, 2, 6), col);
        }
        _ => {
            for i in 1..7 {
                c.fill(Rect::new(r.x + i, r.y + i, 1, 1), col);
                c.fill(Rect::new(r.x + 7 - i, r.y + i, 1, 1), col);
            }
        }
    }
}

/// Ombra morbida sotto la finestra (solo x86, bibbia §13): un bordo T0 di 2 px fuori dal bordo.
fn shadow<C: Canvas>(c: &mut C, f: Rect) {
    if c.rounded() {
        c.rect_rounded(Rect::new(f.x + 2, f.y + 2, f.w, f.h), CORNER, T0);
    }
}

/// Smussa gli angoli di un pulsante 8×8 con un pixel T0 (solo x86, bibbia §13).
fn corners<C: Canvas>(c: &mut C, r: Rect) {
    if c.rounded() && !c.smooth() {
        for (x, y) in [(r.x, r.y), (r.x + r.w - 1, r.y), (r.x, r.y + r.h - 1), (r.x + r.w - 1, r.y + r.h - 1)] {
            c.fill(Rect::new(x, y, 1, 1), T0);
        }
    }
}

/// Movimento di un frame: `win_dy[i]` sposta in basso la finestra `i` (px logici);
/// `sel` è il selettore in volo fra due icone (scorrimento reattivo).
#[derive(Clone, Copy)]
pub struct Motion<'a> {
    pub win_dy: &'a [i32],
    pub sel: Option<Rect>,
}

/// Nessun movimento: la scrivania ferma (GBA e test).
pub const STILL: Motion<'static> = Motion { win_dy: &[], sel: None };

pub fn draw<C: Canvas>(c: &mut C, s: &Shell) {
    draw_motion(c, s, &STILL);
}

/// Come `draw`, con le animazioni della scrivania nell'istante di `Shell::tick` (apertura delle finestre).
pub fn draw_live<C: Canvas>(c: &mut C, s: &Shell) {
    let mut dy = [0; crate::wm::MAX_WIN];
    s.motion(&mut dy);
    draw_motion(c, s, &Motion { win_dy: &dy, sel: None });
}

/// Come `draw`, con finestre e selettore spostati da `m` (apertura, chiusura, scorrimento).
/// È la somma di `draw_desktop`, `draw_window` per ogni finestra con l'ombra, `draw_overlays`:
/// le stesse parti che il compositore (`compose.rs`) mette in superfici separate.
pub fn draw_motion<C: Canvas>(c: &mut C, s: &Shell, m: &Motion<'_>) {
    draw_desktop(c, s, m);
    // Finestre dal fondo alla cima; la attiva ha il titolo T2. Le ridotte a icona non si disegnano.
    for i in 0..s.wm.len() {
        let Some(w) = s.wm.get(i) else { continue };
        if w.min {
            continue;
        }
        let dy = m.win_dy.get(i).copied().unwrap_or(0);
        let f = Rect::new(w.frame.x, w.frame.y + dy, w.frame.w, w.frame.h);
        shadow(c, f);
        draw_window(c, s, i, f);
    }
    draw_overlays(c, s, m);
}

/// Sfondo, barra superiore e icone: tutto ciò che sta sotto le finestre.
pub fn draw_desktop<C: Canvas>(c: &mut C, s: &Shell, m: &Motion<'_>) {
    c.fill(Rect::new(0, 0, s.w, s.h), T0);
    hills(c, s.w, s.h);
    // Sfondo: marchio "HAIKUOS" in basso a destra, in T3 sopra le colline.
    c.text(s.w - 7 * (FONT_W + 1) - 2, s.h - FONT_H - 2, "HAIKUOS", T3);
    let active = s.wm.active();
    let ty = (BAR_H - FONT_H) / 2;

    // Pannello: menu HAIKUOS, pulsanti finestra, orologio. Sempre sopra le finestre.
    c.fill(Rect::new(0, 0, s.w, BAR_H), T3);
    let mb = menu_button();
    c.fill(mb, if s.menu { T2 } else { T3 });
    c.text(mb.x + 2, ty, "HAIKUOS", T0);
    for i in 0..s.wm.len() {
        if task_button(i).x + TASK_W > clock_x(s.w) - 2 {
            break;
        }
        let Some(w) = s.wm.get(i) else { continue };
        let tb = task_button(i);
        c.fill(tb, if Some(i) == active { if c.rich() { Tok::A(w.app) } else { T2 } } else if w.min { T3 } else { T1 });
        c.text(tb.x + 2, tb.y + (tb.h - FONT_H) / 2, clip(w.title, (TASK_W - 4) / (FONT_W + 1)), T0);
        if w.min {
            c.fill(Rect::new(tb.x, tb.y + tb.h - 1, tb.w, 1), T0);
        }
    }
    c.text(clock_x(s.w), ty, core::str::from_utf8(&s.clock).unwrap_or(""), T0);
    // Selettore in volo: sotto le icone, così il contorno resta leggibile durante lo scorrimento.
    if let (Some(r), true) = (m.sel, c.rich()) {
        c.fill(r.inset(-1), T1);
    }

    // Icone: quadrato T2, selezionata T1, aperta con sottolineatura T2.
    let (start, count) = s.visible();
    for k in 0..count {
        let i = start + k;
        let ic = &s.icons[i];
        let cell = icon_cell_in(k, s.w);
        if c.rich() {
            if i == s.sel && m.sel.is_none() {
                c.fill(cell.inset(-1), T1);
            }
            c.icon(cell, ic.label, ic.app);
        } else {
            if i == s.sel {
                c.fill(cell, T1);
            } else {
                let (bx, by, bw, bh) = BLOCK;
                c.fill(Rect::new(cell.x + bx, cell.y + by, bw, bh), T2);
            }
            for &(x, y, w, h) in cuts(ic.label) {
                c.fill(Rect::new(cell.x + x, cell.y + y, w, h), T0);
            }
        }
        if s.wm.find_app(ic.app).is_some() {
            c.fill(Rect::new(cell.x, cell.y + UNDERLINE_DY, ICON, 1), T2);
        }
        c.text(cell.x, cell.y + LABEL_DY, ic.label, T1);
    }
}

/// Finestra `i` nel rettangolo `f` (senza ombra): titolo, pulsanti, corpo e contenuto dell'app.
pub fn draw_window<C: Canvas>(c: &mut C, s: &Shell, i: usize, f: Rect) {
    let Some(w) = s.wm.get(i) else { return };
    let active = s.wm.active();
    c.rect_rounded(f, CORNER, T3);
    let tb = title_bar(f);
    let rich = c.rich();
    // x86: titolo dell'app nel suo colore (attiva) con icona 8×8 a sinistra; GBA: T2/T1 come da bibbia.
    let tx = if rich {
        // Striscia del titolo prolungata di un raggio: gli angoli bassi finiscono sotto il corpo.
        let te = Rect::new(tb.x, tb.y, tb.w, tb.h + CORNER);
        c.rect_rounded(te, CORNER, if Some(i) == active { Tok::A(w.app) } else { T1 });
        let label = s.icons.iter().find(|ic| ic.app == w.app).map_or("", |ic| ic.label);
        c.icon(Rect::new(tb.x + 1, tb.y + 1, TITLE_H - 2, TITLE_H - 2), label, w.app);
        tb.x + TITLE_H
    } else {
        c.fill(tb, if Some(i) == active { T2 } else { T1 });
        tb.x + 2
    };
    let cols = (min_button(f).x - tx - 4) / (FONT_W + 1);
    let mut tbuf = [0u8; 48];
    c.text(tx, tb.y + (TITLE_H - FONT_H) / 2, clip(s.title(i, &mut tbuf), cols), T0);
    let (cl, mx, mn) = if rich { (Tok::A(11), Tok::A(10), Tok::A(9)) } else { (T0, T0, T0) };
    c.rect_rounded(close_button(f), CLOSE / 2, cl);
    c.rect_rounded(max_button(f), CLOSE / 2, mx);
    c.rect_rounded(min_button(f), CLOSE / 2, mn);
    let sc = if rich { T0 } else { T1 };
    glyph(c, close_button(f), 'x', sc);
    glyph(c, max_button(f), '+', sc);
    glyph(c, min_button(f), '-', sc);
    for r in [close_button(f), max_button(f), min_button(f)] {
        corners(c, r);
    }
    c.rect_rounded(body(f), CORNER, T1);
    draw_app(c, s, w.app, content(f));
    if !w.max && Some(i) == active {
        // Maniglia di ridimensionamento: tre tacche diagonali T3 nell'angolo.
        let g = resize_grip(f);
        for k in 0..3 {
            c.fill(Rect::new(g.x + g.w - 2 - 2 * k, g.y + g.h - 2, 1, 1), T3);
            c.fill(Rect::new(g.x + g.w - 2, g.y + g.h - 2 - 2 * k, 1, 1), T3);
        }
    }
    if c.rounded() && !c.smooth() {
        round_corners(c, f);
    }
}

/// Livelli sopra le finestre: menu dell'app, banner, menu applicazioni.
pub fn draw_overlays<C: Canvas>(c: &mut C, s: &Shell, m: &Motion<'_>) {
    let active = s.wm.active();
    // Menu dell'app attiva: voci a sinistra, scorciatoie a destra in T3, voce scelta in T2.
    if let (Some(sel), Some(i)) = (s.amenu, active) {
        if let Some(w) = s.wm.get(i) {
            let dy = m.win_dy.get(i).copied().unwrap_or(0);
            let f = Rect::new(w.frame.x, w.frame.y + dy, w.frame.w, w.frame.h);
            let items = crate::appmenu::items(w.app);
            let r = app_menu_rect(f, items.len());
            let rich = c.rich();
            c.rect_rounded(r.inset(-1), 3, T0);
            c.rect_rounded(r, 2, T1);
            for (k, (name, keys, _)) in items.iter().enumerate() {
                let row = Rect::new(r.x + 1, r.y + 1 + k as i32 * MENU_ROW, r.w - 2, MENU_ROW);
                if k == sel {
                    c.rect_rounded(row, 2, T2);
                }
                let ty = row.y + (MENU_ROW - LINE_H) / 2 + 1;
                let kw = text_w(rich, keys);
                label(c, row.x + 3, ty, row.w - kw - 8, name, T0, 16);
                if !keys.is_empty() {
                    label(c, row.x + row.w - kw - 3, ty, kw + 2, keys, if k == sel { T0 } else { T3 }, 8);
                }
            }
        }
    }
    notice(c, s);
    // Menu applicazioni: riga di ricerca, poi le voci che corrispondono; in cima a tutto.
    if s.menu {
        let rows = s.match_count().min(MENU_MAX);
        let r = menu_rect(rows);
        c.fill(r, T3);
        c.fill(r.inset(1), T1);
        let ry = |k: i32| BAR_H + k * MENU_ROW + (MENU_ROW - FONT_H) / 2;
        let q = if s.qlen == 0 { crate::settings::tr(s.prefs.lang, "CERCA", "SEARCH") } else { s.query() };
        c.text(r.x + 3, ry(0), q, T0);
        for k in 0..rows {
            let Some(i) = s.nth_match(k) else { break };
            let row = Rect::new(r.x + 1, BAR_H + MENU_ROW * (k as i32 + 1), r.w - 2, MENU_ROW);
            if k == s.msel {
                c.fill(row, T2);
            }
            c.text(row.x + 2, ry(k as i32 + 1), clip(s.icons[i].title, (MENU_LIST_W - 6) / (FONT_W + 1)), T0);
        }
    }
}
