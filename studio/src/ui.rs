//! Disegno dell'editor di Haiku Studio: tema scuro, solo vettoriale, scala dall'altezza dello schermo.
//! La geometria sta in un posto solo: `layout` (pannelli), `panes` (zone di ogni scheda) e
//! `widgets` (elementi cliccabili). `draw` e `Editor::mouse` (via `hit`) usano le stesse funzioni.

use crate::art::{self, text, text_w};
use crate::theme::*;
use crate::editor::*;
use crate::model::*;
use crate::presets;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use haiku_engine::raster::{Path, Surface};
pub use haiku_gui::layout::Rect;

// ------------------------------------------------------------------ geometria

/// Pannelli principali; `u` = unità di base (dall'altezza), `fs` = corpo del testo, `rh` = riga.
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub w: i32,
    pub h: i32,
    pub u: i32,
    pub fs: i32,
    pub rh: i32,
    pub top: Rect,
    pub tabs: [Rect; 8],
    pub save: Rect,
    pub play: Rect,
    /// Pulsante Crea (procedure guidate e frasi in italiano).
    pub crea: Rect,
    /// Pulsante Suoni (pannello degli effetti e delle canzoni).
    pub sounds: Rect,
    /// Barra stretta: Suoni e Salva solo con l'icona, niente nome accanto al marchio.
    pub compact: bool,
    /// Schermo stretto (PSP, telefono): un pannello alla volta, quello che ha il fuoco (`pane`); la
    /// barra in alto ha «‹ scheda ›» e i quattro pulsanti a sola icona; sopra la barra di stato la
    /// riga `segs` sceglie il pannello. I tre rettangoli `side`, `main` e `insp` restano uguali (tutto
    /// il corpo), così zoom e telecamera non dipendono da quale si vede.
    pub narrow: bool,
    pub pane: Area,
    pub prev: Rect,
    pub name: Rect,
    pub next: Rect,
    pub segs: [Rect; 3],
    pub side: Rect,
    pub main: Rect,
    pub insp: Rect,
    pub status: Rect,
}

/// Testi dei pulsanti della barra in alto (vuoto = solo icona).
pub fn bar_labels(l: &Layout) -> [&'static str; 4] {
    labels(l.narrow, l.compact)
}

fn labels(narrow: bool, compact: bool) -> [&'static str; 4] {
    if narrow {
        ["", "", "", ""]
    } else if compact {
        ["", "Crea", "", "Gioca"]
    } else {
        ["Suoni", "Crea", "Salva", "Gioca"]
    }
}

pub fn layout(w: i32, h: i32, pane: Area) -> Layout {
    let u0 = (h / 56).min(w / 88).max(10);
    let narrow = w < u0 * 64;
    let u = if narrow { (h / 26).min(w / 30).max(10) } else { u0 };
    let (fs, rh) = (u, u * 2);
    let (th, sh) = (u * 3, u * 2);
    let sg = if narrow { u * 2 } else { 0 };
    let (sw, iw) = (u * 16, u * 20);
    let body = h - th - sh - sg;
    let mut tabs = [Rect::new(0, 0, 0, 0); 8];
    let logo = text_w(fs, "Haiku Studio") + u * 3;
    let tabs_w: i32 = TABS.iter().map(|(_, n)| text_w(fs, n) + u * 2).sum();
    let full: i32 = ["Suoni", "Crea", "Salva", "Gioca"].iter().map(|t| crate::theme::button_w(u, fs, t, true) + u / 2).sum();
    let compact = narrow || logo + tabs_w + full + u > w;
    let mut x = if compact { u * 2 } else { logo };
    if !narrow {
        for (i, (_, name)) in TABS.iter().enumerate() {
            let tw = text_w(fs, name) + u * 2;
            tabs[i] = r(x, 0, tw, th);
            x += tw;
        }
    }
    // Pulsanti da destra: Gioca, Salva, Crea, Suoni.
    let labels = labels(narrow, compact);
    let mut rects = [Rect::new(0, 0, 0, 0); 4];
    let mut bx = w - u / 2;
    for i in (0..4).rev() {
        let bw = if labels[i].is_empty() { th - u } else { crate::theme::button_w(u, fs, labels[i], true) };
        bx -= bw;
        rects[i] = r(bx, u / 2, bw, th - u);
        bx -= u / 2;
    }
    // Stretto: «‹ scheda ›» tra il marchio e i pulsanti; sotto, la riga dei pannelli.
    let (mut prev, mut name, mut next) = (r(0, 0, 0, 0), r(0, 0, 0, 0), r(0, 0, 0, 0));
    let mut segs = [Rect::new(0, 0, 0, 0); 3];
    if narrow {
        let sq = th - u;
        prev = r(x, u / 2, sq, sq);
        next = r(bx - sq + u / 2, u / 2, sq, sq);
        name = r(prev.x + sq, 0, (next.x - prev.x - sq).max(0), th);
        let (g, y) = (u / 2, h - sh - sg);
        let cw = (w - g * 4) / 3;
        for (i, c) in segs.iter_mut().enumerate() {
            *c = r(g + i as i32 * (cw + g), y + g / 2, cw, sg - g);
        }
    }
    let all = r(0, th, w, body);
    let (side, main, insp) = if narrow { (all, all, all) } else { (r(0, th, sw, body), r(sw, th, w - sw - iw, body), r(w - iw, th, iw, body)) };
    Layout {
        w,
        h,
        u,
        fs,
        rh,
        top: r(0, 0, w, th),
        tabs,
        save: rects[2],
        play: rects[3],
        crea: rects[1],
        sounds: rects[0],
        compact,
        narrow,
        pane,
        prev,
        name,
        next,
        segs,
        side,
        main,
        insp,
        status: r(0, h - sh, w, sh),
    }
}

/// Il pannello `a` si vede (sempre, tranne sugli schermi stretti dove se ne vede uno).
fn shown(l: &Layout, a: Area) -> bool {
    !l.narrow || l.pane == a
}

/// Zone interne della scheda corrente.
#[derive(Clone, Copy, Debug)]
pub struct Panes {
    pub head: Rect,
    pub extra: Rect,
    pub list: Rect,
    pub bar: Rect,
    pub ihead: Rect,
    pub iextra: Rect,
    pub form: Rect,
    pub mhead: Rect,
    pub work: Rect,
    pub chips: Rect,
    pub text: Rect,
}

pub fn panes(ed: &Editor, l: &Layout) -> Panes {
    let (u, rh) = (l.u, l.rh);
    let (s, i, m) = (l.side, l.insp, l.main);
    let gap = u / 3;
    let head = r(s.x, s.y, s.w, rh + u);
    let xh = match ed.tab {
        Tab::Database => (crate::dbx::chips(ed).len() as i32 + 1) / 2 * (rh + gap) + u / 2,
        Tab::Mappa => 4 * (rh + gap) + u / 2,
        _ => 0,
    };
    let extra = r(s.x + u / 2, head.y + head.h, s.w - u, xh);
    let bh = if ed.side_ops().is_empty() { 0 } else { rh + u };
    let bar = r(s.x + u / 2, s.y + s.h - bh + u / 2, s.w - u, rh);
    let list = r(s.x, extra.y + xh, s.w, s.h - head.h - xh - bh);
    let ihead = r(i.x, i.y, i.w, rh + u);
    let ixh = if ed.tab == Tab::Mappa && ed.tool == Tool::Oggetti { 2 * (rh + gap) + u / 2 } else { 0 };
    let iextra = r(i.x + u / 2, ihead.y + ihead.h, i.w - u, ixh);
    let form = r(i.x + u / 2, iextra.y + ixh, i.w - u, i.h - ihead.h - ixh - u / 2);
    let mh = if ed.tab == Tab::Mappa { 0 } else { rh + u };
    let mhead = r(m.x, m.y, m.w, mh);
    let body = r(m.x + u, m.y + mh, m.w - 2 * u, m.h - mh - u);
    let (mut work, mut chips, mut txt) = (body, r(0, 0, 0, 0), r(0, 0, 0, 0));
    match ed.tab {
        Tab::Mappa => work = m,
        Tab::Storia | Tab::Eventi => {
            let eh = if ed.err.is_some() && ed.tab == Tab::Eventi { rh + u / 2 } else { 0 };
            txt = r(m.x, m.y + mh, m.w, m.h - mh - eh);
            work = txt;
        }
        Tab::Mondo => {
            let ch = (u * 9).min(body.h / 2);
            chips = r(body.x, body.y + body.h - ch, body.w, ch);
            work = r(body.x, body.y, body.w, body.h - ch - u * 2);
        }
        Tab::Database => {
            let wh = (u * 15).min(body.h / 2);
            work = r(body.x, body.y, body.w, wh);
            chips = r(body.x, body.y + wh + u * 2, body.w, body.h - wh - u * 2);
        }
        Tab::Preset => chips = body,
        Tab::Gioca => {
            chips = r(body.x, body.y, body.w, u * 6);
            work = r(body.x, body.y + u * 7, body.w, body.h - u * 7);
        }
        Tab::Bibbia => {}
    }
    Panes { head, extra, list, bar, ihead, iextra, form, mhead, work, chips, text: txt }
}

/// Griglia di `n` celle in `area`, `cols` colonne alte `h`.
fn grid(area: Rect, n: usize, cols: i32, h: i32, gap: i32) -> Vec<Rect> {
    let cw = (area.w - gap * (cols - 1)) / cols;
    (0..n as i32).map(|i| r(area.x + (i % cols) * (cw + gap), area.y + (i / cols) * (h + gap), cw, h)).collect()
}

/// Rettangoli degli elementi dell'area centrale (modelli, preset, pulsanti grandi).
fn chip_rects(ed: &Editor, l: &Layout, a: Rect, items: &[(String, Op)]) -> Vec<Rect> {
    let (u, n) = (l.u, items.len() as i32);
    match ed.tab {
        Tab::Mondo => {
            let lab = l.rh;
            let cw = ((a.w - u * (n - 1)) / n.max(1)).min(u * 9);
            grid(r(a.x, a.y + lab, a.w, a.h - lab), items.len(), n.max(1), (a.h - lab).min(cw + u * 2), u).into_iter().map(|c| r(c.x, c.y, cw, c.h)).collect()
        }
        Tab::Preset => {
            let cols = (a.w / (u * 15)).max(1);
            let ch = u * 11;
            let vis = ((a.h + u) / (ch + u)).max(1);
            let row = ed.chip as i32 / cols;
            let top = (row - vis + 1).max(0);
            grid(r(a.x, a.y - top * (ch + u), a.w, a.h), items.len(), cols, ch, u)
                .into_iter()
                .map(|c| if c.y >= a.y && c.y + c.h <= a.y + a.h { c } else { r(0, 0, 0, 0) })
                .collect()
        }
        Tab::Gioca => {
            let bw = ((a.w - u) / 2).min(u * 20);
            grid(r(a.x, a.y, bw * 2 + u, a.h), 2, 2, u * 5, u)
        }
        _ => {
            // Etichette che vanno a capo.
            let (mut x, mut y, mut v) = (a.x, a.y + l.rh, Vec::new());
            for (s, _) in items {
                let w = text_w(l.fs, s) + u * 2;
                if x + w > a.x + a.w && x > a.x {
                    x = a.x;
                    y += l.rh + u / 2;
                }
                v.push(if y + l.rh <= a.y + a.h { r(x, y, w, l.rh) } else { r(0, 0, 0, 0) });
                x += w + u / 2;
            }
            v
        }
    }
}

/// Icone degli strumenti della mappa, nell'ordine di `TOOLS`.
const TOOL_ICONS: [&str; 6] = ["pencil", "rect", "bucket", "dropper", "objects", "blocks"];

/// Cosa succede cliccando un elemento.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    Nop,
    Tab(usize),
    Op(Op),
    Row(usize),
    Field(usize),
    Step(usize, i32),
    Canvas,
    Text,
    /// Schermo stretto: il pannello che si vede.
    Pane(Area),
}

/// Aspetto di un elemento.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Skin {
    Tab,
    /// Pulsante della barra in alto: icona (in `note`) e testo.
    Tool,
    Btn,
    Primary,
    Chip,
    Card,
    Big,
    Row,
    Head,
    Field,
    Step,
    Region,
}

/// Elemento dell'interfaccia: rettangolo, azione, aspetto, testo.
#[derive(Clone, Debug)]
pub struct W {
    pub r: Rect,
    pub hit: Hit,
    pub skin: Skin,
    pub label: String,
    pub note: String,
    pub on: bool,
    pub depth: u8,
    /// Tile del campione (righe della tavolozza) o indice (campi, schede).
    pub idx: usize,
}

fn wd(r: Rect, hit: Hit, skin: Skin, label: &str, on: bool) -> W {
    W { r, hit, skin, label: label.into(), note: String::new(), on, depth: 0, idx: 0 }
}

/// Tutti gli elementi cliccabili della schermata, nell'ordine di disegno.
pub fn widgets(ed: &Editor, l: &Layout) -> Vec<W> {
    let (u, rh) = (l.u, l.rh);
    let p = panes(ed, l);
    let mut v = Vec::with_capacity(96);
    for (i, (t, name)) in TABS.iter().enumerate() {
        v.push(W { idx: i, ..wd(l.tabs[i], Hit::Tab(i), Skin::Tab, name, ed.tab == *t && ed.snd.is_none()) });
    }
    let bl = bar_labels(l);
    v.push(W { note: "note".into(), ..wd(l.sounds, Hit::Op(Op::Suoni), Skin::Tool, bl[0], ed.snd.is_some()) });
    v.push(W { note: "+".into(), ..wd(l.crea, Hit::Op(Op::Crea), Skin::Tool, bl[1], ed.assist.open) });
    v.push(W { note: "save".into(), ..wd(l.save, Hit::Op(Op::Save), Skin::Tool, bl[2], false) });
    v.push(W { note: "play".into(), ..wd(l.play, Hit::Op(Op::PlayHere), Skin::Tool, bl[3], false) });
    if l.narrow {
        let i = TABS.iter().position(|(t, _)| *t == ed.tab).unwrap_or(0);
        v.push(wd(l.prev, Hit::Tab((i + 7) % 8), Skin::Step, "<", false));
        v.push(wd(l.next, Hit::Tab((i + 1) % 8), Skin::Step, ">", false));
        let names = ["Elenco".to_string(), "Pagina".to_string(), cap(&titles(ed).1)];
        for (k, a) in [Area::Side, Area::Main, Area::Insp].into_iter().enumerate() {
            v.push(wd(l.segs[k], Hit::Pane(a), Skin::Chip, &names[k], l.pane == a));
        }
    }
    let n0 = v.len();
    // Barra laterale: sezioni o strumenti, righe, pulsanti.
    match ed.tab {
        Tab::Database => {
            let ch = crate::dbx::chips(ed);
            for (c, (name, op, on)) in grid(p.extra, ch.len(), 2, rh, u / 3).into_iter().zip(ch) {
                v.push(wd(c, Hit::Op(op), Skin::Chip, name, on));
            }
        }
        Tab::Mappa => {
            let cells = grid(p.extra, TOOLS.len() + 2, 2, rh, u / 3);
            for (i, c) in cells.iter().take(TOOLS.len()).enumerate() {
                v.push(W { note: TOOLS[i].2.to_uppercase().collect(), ..wd(*c, Hit::Op(Op::Tool(i as u8)), Skin::Chip, TOOLS[i].1, ed.tool == TOOLS[i].0) });
            }
            // Interruttore del livello del pennello.
            for (i, (l, name)) in crate::layers::LAYERS.iter().enumerate() {
                v.push(wd(cells[TOOLS.len() + i], Hit::Op(Op::Layer(i as u8)), Skin::Chip, name, ed.tiles.layer == *l));
            }
        }
        _ => {}
    }
    let sel = ed.side_val();
    for (k, row) in ed.side_rows().into_iter().enumerate().skip(ed.side_top) {
        let y = p.list.y + (k - ed.side_top) as i32 * rh;
        if y + rh > p.list.y + p.list.h {
            break;
        }
        let (hit, skin) = match row.val {
            Some(x) => (Hit::Row(x), Skin::Row),
            None if ed.tab == Tab::Gioca => (Hit::Nop, Skin::Row),
            None => (Hit::Nop, Skin::Head),
        };
        let on = row.val == Some(sel) && ed.tab != Tab::Gioca;
        v.push(W { note: row.note, depth: row.depth, idx: row.swatch as usize, ..wd(r(p.list.x + u / 2, y, p.list.w - u, rh), hit, skin, &row.label, on) });
    }
    let ops = ed.side_ops();
    for (c, (label, op)) in grid(p.bar, ops.len(), ops.len().max(1) as i32, rh, u / 3).into_iter().zip(ops) {
        v.push(wd(c, Hit::Op(*op), Skin::Btn, label, false));
    }
    let n1 = v.len();
    // Area centrale.
    match ed.tab {
        Tab::Mappa => v.push(wd(p.work, Hit::Canvas, Skin::Region, "", false)),
        Tab::Storia | Tab::Eventi if !ed.text_of.0.is_empty() => v.push(wd(p.text, Hit::Text, Skin::Region, "", false)),
        _ => {}
    }
    let chips = ed.chips();
    let skin = match ed.tab {
        Tab::Mondo | Tab::Preset => Skin::Card,
        Tab::Gioca => Skin::Big,
        _ => Skin::Chip,
    };
    for (i, (c, (label, op))) in chip_rects(ed, l, p.chips, &chips).into_iter().zip(chips.iter()).enumerate() {
        if c.w > 0 {
            v.push(W { idx: i, ..wd(c, Hit::Op(*op), skin, label, ed.chip == i && ed.area == Area::Main) });
        }
    }
    let n2 = v.len();
    // Pannello di destra: tipi di oggetto, modulo.
    if p.iextra.h > 0 {
        for (i, c) in grid(p.iextra, OBJS.len(), 3, rh, u / 3).into_iter().enumerate() {
            v.push(wd(c, Hit::Op(Op::Obj(i as u8)), Skin::Chip, OBJS[i].0, ed.obj as usize == i));
        }
    }
    for (i, f) in ed.form().into_iter().enumerate().skip(ed.form_top) {
        let y = p.form.y + (i - ed.form_top) as i32 * rh;
        if y + rh > p.form.y + p.form.h {
            break;
        }
        let row = r(p.form.x, y, p.form.w, rh);
        let focus = ed.area == Area::Insp && ed.field == i;
        let base = W { idx: i, note: f.v.clone(), ..wd(row, Hit::Field(i), Skin::Field, &f.label, focus) };
        match f.t {
            K::Head | K::Info => v.push(W { hit: Hit::Nop, skin: if f.t == K::Head { Skin::Head } else { Skin::Field }, ..base }),
            K::Btn(_) => v.push(W { skin: Skin::Btn, r: r(row.x, row.y + 2, row.w, row.h - 4), ..base }),
            K::Text => v.push(base),
            K::Num(..) | K::Enum(_) | K::Ref(..) => {
                let sq = rh - 6;
                let (a, b) = if matches!(f.t, K::Num(..)) { ("-", "+") } else { ("<", ">") };
                v.push(base);
                v.push(wd(r(row.x + row.w - 2 * sq - 2, row.y + 3, sq, sq), Hit::Step(i, -1), Skin::Step, a, false));
                v.push(wd(r(row.x + row.w - sq, row.y + 3, sq, sq), Hit::Step(i, 1), Skin::Step, b, false));
            }
        }
    }
    if l.narrow {
        // Un pannello alla volta: via gli altri, dall'ultimo (gli indici non si spostano).
        if l.pane != Area::Insp {
            v.truncate(n2);
        }
        if l.pane != Area::Main {
            v.drain(n1..n2.min(v.len()));
        }
        if l.pane != Area::Side {
            v.drain(n0..n1);
        }
    }
    v.retain(|w| w.r.w > 0 && w.r.h > 0);
    v
}

/// Prima lettera maiuscola, il resto minuscolo («PROPRIETÀ» → «Proprietà»).
fn cap(t: &str) -> String {
    let mut c = t.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c.flat_map(|x| x.to_lowercase())).collect(),
        None => String::new(),
    }
}

/// Elemento sotto il punto (x, y): l'ultimo disegnato vince.
pub fn hit(ed: &Editor, l: &Layout, x: i32, y: i32) -> Hit {
    widgets(ed, l).iter().rev().find(|w| w.r.contains(x, y)).map(|w| w.hit).unwrap_or(Hit::Nop)
}

// ------------------------------------------------------------------ testo

/// Altezza di una riga di testo.
pub fn line_h(l: &Layout) -> i32 {
    l.fs * 3 / 2
}

fn cw(fs: i32, c: char) -> i32 {
    let mut b = [0u8; 4];
    text_w(fs, c.encode_utf8(&mut b))
}

/// Quanti caratteri di `s` stanno in `w` px.
/// A capo per parole: tratti (inizio, fine) in caratteri. Riga vuota = un tratto vuoto.
pub fn wrap(s: &str, w: i32, fs: i32) -> Vec<(usize, usize)> {
    let mut v = Vec::new();
    let (mut start, mut x, mut space) = (0usize, 0, None);
    for (i, c) in s.chars().enumerate() {
        let a = cw(fs, c);
        if x + a > w && i > start {
            let end = match space {
                Some(sp) if sp > start => sp + 1,
                _ => i,
            };
            v.push((start, end));
            x = s.chars().skip(end).take(i - end).map(|c| cw(fs, c)).sum();
            start = end;
            space = None;
        }
        if c == ' ' {
            space = Some(i);
        }
        x += a;
    }
    v.push((start, s.chars().count()));
    v
}

/// Margine sinistro del testo: numeri di riga nel codice, colonna centrata per la prosa.
fn text_x(ed: &Editor, l: &Layout, a: Rect) -> i32 {
    a.x + if ed.text.code { text_w(l.fs, "000") + l.u * 2 } else { ((a.w - l.u * 48) / 2).max(l.u * 2) }
}

/// Larghezza di uno spazio di rientro nel codice (più largo del font, per leggere i blocchi).
fn ind_w(fs: i32) -> i32 {
    fs * 3 / 5
}

/// Ascissa della colonna `col` di `s` (rientro largo nel codice).
fn col_x(fs: i32, s: &str, col: usize, code: bool) -> i32 {
    let ind = if code { s.chars().take_while(|c| *c == ' ').count() } else { 0 };
    let k = col.min(ind);
    k as i32 * ind_w(fs) + text_w(fs, &s.chars().skip(k).take(col - k).collect::<String>())
}

/// Colonna di `s` all'ascissa `x` (inverso di `col_x`).
fn x_col(fs: i32, s: &str, x: i32, code: bool) -> usize {
    let ind = if code { s.chars().take_while(|c| *c == ' ').count() } else { 0 };
    let iw = ind as i32 * ind_w(fs);
    if x < iw {
        return ((x + ind_w(fs) / 2) / ind_w(fs)).max(0) as usize;
    }
    ind + fit(fs, &s.chars().skip(ind).collect::<String>(), x - iw)
}

/// Righe visibili dell'editor di testo: (riga, inizio, fine, y).
pub fn text_lines(ed: &Editor, l: &Layout) -> Vec<(usize, usize, usize, i32)> {
    let a = panes(ed, l).text;
    let (lh, x0) = (line_h(l), text_x(ed, l, a));
    let ww = if ed.text.code { a.x + a.w - x0 - l.u } else { a.w - 2 * (x0 - a.x) };
    let mut y = a.y + if ed.text.code { l.u / 2 } else { l.u * 2 };
    let mut v = Vec::new();
    for (i, s) in ed.text.lines.iter().enumerate().skip(ed.text.top) {
        let segs = if ed.text.code { alloc::vec![(0, s.chars().count())] } else { wrap(s, ww, l.fs) };
        for (a0, b0) in segs {
            if y + lh > a.y + a.h {
                return v;
            }
            v.push((i, a0, b0, y));
            y += lh;
        }
        // Nella prosa ogni riga è un paragrafo: un po' di aria tra l'uno e l'altro.
        if !ed.text.code {
            y += lh / 3;
        }
    }
    v
}

/// Riga e colonna del testo sotto il punto.
pub fn text_pos(ed: &Editor, l: &Layout, x: i32, y: i32) -> Option<(usize, usize)> {
    let a = panes(ed, l).text;
    let x0 = text_x(ed, l, a);
    let lines = text_lines(ed, l);
    let lh = line_h(l);
    let hit = lines.iter().find(|v| y >= v.3 && y < v.3 + lh).or(lines.last())?;
    let s: String = ed.text.lines[hit.0].chars().skip(hit.1).take(hit.2 - hit.1).collect();
    Some((hit.0, hit.1 + x_col(l.fs, &s, x - x0, ed.text.code)))
}

fn hover(ed: &Editor, a: Rect) -> bool {
    a.contains(ed.mx, ed.my)
}

/// Colore piatto di una tile (anteprime).
fn tile_color(p: &Project, ch: u8) -> u32 {
    let (art, _, c) = p.tile_def(ch);
    if c != 0 {
        c
    } else {
        presets::tile_art(art).map(|t| t.color).unwrap_or(0)
    }
}

/// Anteprima piatta di una mappa centrata in `a`.
fn mini<S: Surface + ?Sized>(s: &mut S, p: &Project, m: &Map, a: Rect) {
    if m.w == 0 || m.h == 0 {
        return;
    }
    let c = (a.w / m.w as i32).min(a.h / m.h as i32).max(1);
    let (ox, oy) = (a.x + (a.w - c * m.w as i32) / 2, a.y + (a.h - c * m.h as i32) / 2);
    let mut s = Clip { s, c: a };
    for y in 0..(m.h as i32).min(a.h / c + 1) {
        for x in 0..(m.w as i32).min(a.w / c + 1) {
            let ch = m.tiles[(y * m.w as i32 + x) as usize];
            s.fill_rect(ox + x * c, oy + y * c, c, c, tile_color(p, ch));
        }
    }
}

/// Anteprima di una mappa: con le tile vere se le celle sono abbastanza grandi, a colori piatti se no.
fn preview<S: Surface + ?Sized>(s: &mut S, p: &Project, m: &Map, a: Rect) {
    if m.w == 0 || m.h == 0 {
        return;
    }
    let c = (a.w / m.w as i32).min(a.h / m.h as i32);
    if c < 8 {
        return mini(s, p, m, a);
    }
    let (ox, oy) = (a.x + (a.w - c * m.w as i32) / 2, a.y + (a.h - c * m.h as i32) / 2);
    let mut s = Clip { s, c: a };
    art::map_tiles(&mut s, p, m, ox, oy, c, 0);
}

// ------------------------------------------------------------------ disegno

/// Disegna tutto l'editor.
pub fn draw<S: Surface>(s: &mut S, ed: &Editor, w: i32, h: i32) {
    let l = layout(w, h, ed.area);
    let p = panes(ed, &l);
    let (u, fs) = (l.u, l.fs);
    let (sd, mn, ip) = (shown(&l, Area::Side), shown(&l, Area::Main), shown(&l, Area::Insp));
    fill(s, r(0, 0, w, h), BG);
    // Barre e pannelli.
    fill(s, l.top, BAR);
    fill(s, r(0, l.top.h - 1, w, 1), LINE);
    if sd {
        fill(s, l.side, PANEL);
    }
    if ip {
        fill(s, l.insp, PANEL);
    }
    if l.narrow {
        // La riga dei pannelli, sopra la barra di stato.
        fill(s, r(0, l.status.y - u * 2, w, u * 2), BAR);
        fill(s, r(0, l.status.y - u * 2, w, 1), LINE);
    } else {
        fill(s, r(l.side.x + l.side.w - 1, l.side.y, 1, l.side.h), LINE);
        fill(s, r(l.insp.x, l.insp.y, 1, l.insp.h), LINE);
    }
    fill(s, l.status, BAR);
    fill(s, r(0, l.status.y, w, 1), LINE);
    // Marchio.
    let mut logo = Path::new();
    let lc = u as f32;
    logo.circle(lc * 1.0, l.top.h as f32 / 2.0, lc * 0.42, false);
    logo.fill(s, ACCENT, 255);
    if l.narrow {
        let i = TABS.iter().position(|(t, _)| *t == ed.tab).unwrap_or(0);
        label_c(s, l.name, fs, TABS[i].1, TEXT);
    } else if !l.compact {
        label(s, r(u * 2, 0, l.tabs[0].x - u * 2, l.top.h), fs, "Haiku Studio", TEXT);
    }
    // Intestazioni dei pannelli.
    let (stitle, ititle) = titles(ed);
    if sd {
        label(s, shrink(p.head, u), fs * 9 / 10, &stitle, MUTED);
    }
    if ip {
        label(s, shrink(p.ihead, u), fs * 9 / 10, &ititle, MUTED);
    }
    if p.mhead.h > 0 && mn {
        fill(s, p.mhead, BG);
        label(s, r(p.mhead.x + u, p.mhead.y, p.mhead.w - 2 * u, p.mhead.h), fs * 6 / 5, &main_title(ed), TEXT);
    }
    // Contenuto dell'area centrale.
    match ed.tab {
        _ if !mn => {}
        Tab::Mappa => draw_canvas(s, ed, &l),
        Tab::Storia | Tab::Eventi => draw_text(s, ed, &l, &p),
        Tab::Mondo => draw_world(s, ed, &l, &p),
        Tab::Database => draw_card(s, ed, &l, p.work),
        Tab::Bibbia => draw_bible(s, ed, &l, r(l.main.x + u, p.mhead.y + p.mhead.h, l.main.w - 2 * u, l.main.h - p.mhead.h - u)),
        Tab::Gioca => draw_play(s, ed, &l, p.work),
        Tab::Preset => {}
    }
    if !mn {
    } else if ed.tab == Tab::Database && SECTIONS[ed.sec].1 != "game" {
        if !ed.chips().is_empty() {
            label(s, r(p.chips.x, p.chips.y, p.chips.w, l.rh), fs * 9 / 10, "Aggiungi da preset", MUTED);
        }
    } else if ed.tab == Tab::Database {
        // Anteprima dello stile grafico del gioco (si sceglie in Proprietà).
        label(s, r(p.chips.x, p.chips.y, p.chips.w, l.rh), fs * 9 / 10, "Anteprima dello stile grafico", MUTED);
        let (aw, ah) = (p.chips.w, p.chips.h - l.rh - u);
        let pw = aw.min(ah * 4 / 3);
        if let Ok(mut c) = ed.style_shot.try_borrow_mut() {
            crate::style::preview(s, &ed.proj, &mut c, p.chips.x, p.chips.y + l.rh, pw, pw * 3 / 4);
        }
    }
    if sd && ed.side_rows().is_empty() {
        let t = if ed.side_ops().is_empty() { "Vuoto" } else { "Vuoto: premi Nuovo" };
        label(s, shrink(r(p.list.x, p.list.y, p.list.w, l.rh * 2), u), fs * 9 / 10, t, DIM);
    }
    // Elementi.
    for wi in widgets(ed, &l) {
        draw_widget(s, ed, &l, &wi);
    }
    let rows = ed.side_rows().len();
    if sd {
        scrollbar(s, p.list, u, ed.side_top, (p.list.h / l.rh).max(1) as usize, rows);
    }
    if ed.snd.is_none() && ip {
        let n = ed.form().len();
        scrollbar(s, r(p.form.x, p.form.y, p.form.w + u / 2, p.form.h), u, ed.form_top, (p.form.h / l.rh).max(1) as usize, n);
    }
    if l.narrow {
        // Il pannello Suoni è pensato per schermi più alti: non deve uscire dal corpo.
        let (body, _, _) = crate::sounds::area(&l);
        crate::sounds::draw(&mut Clip { s: &mut *s, c: body }, ed, &l);
    } else {
        crate::sounds::draw(s, ed, &l);
    }
    // Barra di stato: messaggio (se c'è) e tasti utili; sopra un pulsante, a cosa serve.
    let st = l.status;
    let right = if ed.dirty { "Modificato" } else { "Salvato" };
    let rw = text_w(fs * 9 / 10, right) + u * 3;
    let mut x = u;
    let tip = tip(ed, &l);
    if tip.is_none() && !ed.status.is_empty() {
        let ic = r(x, st.y + (st.h - u * 3 / 2) / 2, u * 3 / 2, u * 3 / 2);
        icon(s, ic, if ed.status_err { "warn" } else { "check" }, if ed.status_err { RED } else { GREEN });
        x += ic.w + u / 3;
        x += label(s, r(x, st.y, w - rw - x - u, st.h), fs * 9 / 10, &ed.status, if ed.status_err { 0xFF8A80 } else { TEXT }) + u * 2;
    }
    let spec = tip.unwrap_or_else(|| hint(ed));
    // Sul telefono (niente tastiera) i suggerimenti dei tasti non servono; sulla PSP sì.
    if !l.narrow || w >= u * 40 {
        hints(s, r(x, st.y, w - rw - x - u, st.h), fs * 9 / 10, u, &spec);
    }
    let mut dot = Path::new();
    dot.circle((w - rw) as f32, (st.y + st.h / 2) as f32, u as f32 * 0.3, false);
    dot.fill(s, if ed.dirty { AMBER } else { GREEN }, 255);
    label(s, r(w - rw + u, st.y, rw, st.h), fs * 9 / 10, right, MUTED);
    crate::assist::draw(s, ed, &l);
}

fn titles(ed: &Editor) -> (String, String) {
    let side = match ed.tab {
        Tab::Mondo => "MONDO",
        Tab::Mappa => "STRUMENTI E TILE",
        Tab::Database => "DATABASE",
        Tab::Bibbia => "PERSONAGGI",
        Tab::Storia => "DOCUMENTI",
        Tab::Eventi => "EVENTI E CUTSCENE",
        Tab::Preset => "PRESET",
        Tab::Gioca => "PROGETTO",
    };
    let insp = match ed.tab {
        Tab::Mappa if ed.tool == Tool::Oggetti => "OGGETTI",
        Tab::Eventi => "COMANDI",
        Tab::Preset | Tab::Gioca => "DETTAGLI",
        _ => "PROPRIETÀ",
    };
    (side.into(), insp.into())
}

fn main_title(ed: &Editor) -> String {
    let p = &ed.proj;
    match ed.tab {
        Tab::Mondo => ed.cur_map().map(|m| m.name.clone()).unwrap_or_else(|| "Nessuna mappa".into()),
        Tab::Database => format!("{} · {}", SECTIONS[ed.sec].0, ids(p, SECTIONS[ed.sec].1).get(ed.dbsel[ed.sec]).map(|x| x.1.clone()).unwrap_or_default()),
        Tab::Bibbia => "Bibbia dei personaggi".into(),
        Tab::Storia => p.docs.get(ed.doc).map(|d| d.title.clone()).unwrap_or_else(|| "Nessun documento".into()),
        Tab::Eventi => match ed.text_of.0 {
            "" => "Nessun evento".into(),
            k => format!("{} {}{}", if k == "event" { "Evento" } else { "Cutscene" }, ed.text_of.1, if ed.text.changed { "  ·  non applicato" } else { "" }),
        },
        Tab::Preset => "Inserisci con un clic".into(),
        Tab::Gioca => p.game.title.clone(),
        Tab::Mappa => String::new(),
    }
}

/// Suggerimenti dei tasti per la zona con il fuoco (formato di `theme::hints`).
fn hint(ed: &Editor) -> String {
    let local = if ed.snd.is_some() {
        crate::sounds::hint(ed)
    } else if ed.edit.is_some() {
        "Invio|conferma · Esc|annulla · Tab|campo seguente"
    } else {
        match (ed.area, ed.tab) {
            (Area::Main, Tab::Mappa) if ed.pick.is_some() => "Invio|scegli qui l'arrivo · Esc|annulla",
            (Area::Main, Tab::Mappa) => "Frecce|cursore · Invio|disegna · M R S C O B|strumenti · L|livello · 1-6|oggetti · I|isometrica · G|griglia · + -|zoom",
            (Area::Main, Tab::Storia) => "Esc|esci e salva · Ctrl+Z|annulla",
            (Area::Main, Tab::Eventi) => "Ctrl+Invio|applica · Esc|esci · Ctrl+L|scrivi in italiano",
            (Area::Main, Tab::Gioca) => "Invio|gioca · F5|da qui · F9|dall'inizio",
            (Area::Main, _) => "Frecce|scegli · Invio|inserisci · Tab|pannello",
            (Area::Insp, _) => "↑↓|campo · ←→|cambia · Invio|modifica · Tab|pannello",
            (Area::Side, Tab::Database) => "↑↓|voce · ←→|sezione · Ctrl+N|nuova · Ctrl+D|duplica · Canc|elimina",
            (Area::Side, Tab::Mappa) => "↑↓|scegli · Invio|alla mappa · Tab|pannello",
            (Area::Side, Tab::Mondo) => "↑↓|scegli · Invio|apri la mappa · Ctrl+N|nuova · Canc|elimina",
            (Area::Side, _) => "↑↓|scegli · Invio|apri · Ctrl+N|nuovo · Canc|elimina · Tab|pannello",
        }
    };
    format!("{local} · F5|gioca · Ctrl+G|crea · F10|suoni · Ctrl+S|salva · Ctrl+1-8|schede")
}

/// A cosa serve l'elemento sotto il mouse, con il suo tasto (formato di `theme::hints`).
fn tip(ed: &Editor, l: &Layout) -> Option<String> {
    if ed.assist.open || !l.top.contains(ed.mx, ed.my) && !l.side.contains(ed.mx, ed.my) {
        return None;
    }
    const TABS_TIP: [&str; 8] = [
        "Mondo: l'albero delle mappe, aggiungi regioni, città e stanze",
        "Mappa: disegna le tile e posa personaggi, porte e forzieri",
        "Database: classi, oggetti, nemici, creature, kart, edifici…",
        "Bibbia: i personaggi della storia con le loro schede",
        "Storia: documenti, trama e appunti",
        "Eventi: dialoghi e azioni, un comando per riga",
        "Preset: mappe e database pronti da inserire",
        "Gioca: prova il gioco e controlla i problemi",
    ];
    let t: String = match hit(ed, l, ed.mx, ed.my) {
        Hit::Tab(i) => format!("Ctrl+{}|{}", i + 1, TABS_TIP[i % 8]),
        Hit::Op(Op::Suoni) => "F10|Suoni: effetti e musiche, ascolta e scrivi le note".into(),
        Hit::Op(Op::Crea) => "Ctrl+G|Crea: personaggi, nemici, mappe, porte… passo passo · Ctrl+L|scrivi in italiano".into(),
        Hit::Op(Op::Save) => "Ctrl+S|Salva il gioco".into(),
        Hit::Op(Op::PlayHere) => "F5|Gioca dal cursore sulla mappa · F9|dall'inizio".into(),
        Hit::Op(Op::Tool(i)) => {
            const T: [&str; 6] = ["disegna una tile alla volta", "riempie un rettangolo", "riempie la zona uguale", "prende la tile dalla mappa", "posa personaggi, porte, forzieri…", "posa blocchi di più tile"];
            let (_, name, k) = TOOLS[i as usize % TOOLS.len()];
            format!("{}|{name}: {}", k.to_ascii_uppercase(), T[i as usize % T.len()])
        }
        Hit::Op(Op::Layer(_)) => "L|Livello del pennello: Terreno sotto, Sopra per tetti e chiome".into(),
        Hit::Op(Op::AllSec) => "Mostra o nasconde le sezioni che il gioco non usa".into(),
        Hit::Op(Op::Sec(i)) => format!("←→|Sezione {}", SECTIONS[i as usize % SECTIONS.len()].0),
        Hit::Op(Op::New) => "Ctrl+N|Nuova voce".into(),
        Hit::Op(Op::NewCut) => "Nuova cutscene".into(),
        Hit::Op(Op::Dup) => "Ctrl+D|Duplica la voce scelta".into(),
        Hit::Op(Op::Del) => "Canc|Elimina la voce scelta (Ctrl+Z la riporta)".into(),
        _ => return None,
    };
    Some(t)
}

/// Luogo leggibile: «Casa di Lia» (3, 3).
pub fn place(p: &Project, l: &Loc) -> String {
    let m = p.map(&l.map).map(|m| m.name.as_str()).unwrap_or(l.map.as_str());
    format!("{m} ({}, {})", l.x, l.y)
}

fn draw_widget<S: Surface + ?Sized>(s: &mut S, ed: &Editor, l: &Layout, w: &W) {
    let (u, fs) = (l.u, l.fs);
    let hov = hover(ed, w.r) && w.hit != Hit::Nop;
    let a = w.r;
    match w.skin {
        Skin::Tab => {
            let c = if w.on { TEXT } else if hov { 0xC4C8D2 } else { MUTED };
            label_c(s, a, fs, &w.label, c);
            if w.on {
                rr(s, r(a.x + u / 2, a.y + a.h - u / 4 - 1, a.w - u, u / 4 + 1), u / 8, ACCENT);
            }
        }
        Skin::Tool => {
            let kind = match w.hit {
                Hit::Op(Op::PlayHere) => Kind::Primary,
                Hit::Op(Op::Crea) => Kind::Accent,
                _ => Kind::Normal,
            };
            button(s, a, u, fs, &w.label, &w.note, kind, hov, w.on);
        }
        Skin::Btn | Skin::Primary => {
            let prim = w.skin == Skin::Primary;
            let bg = if prim { if hov { 0x45C482 } else { GREEN } } else if w.on { SEL } else if hov { HOVER } else { FIELD };
            rr(s, a, u / 3, bg);
            if w.on {
                outline(s, a, u / 3, 1.5, ACCENT);
            }
            if prim {
                let tw = text_w(fs, &w.label) + u * 3 / 2;
                let x = a.x + (a.w - tw) / 2;
                icon(s, r(x - u / 4, a.y, u * 3 / 2, a.h), "play", 0xFFFFFF);
                label(s, r(x + u * 3 / 2, a.y, a.w, a.h), fs, &w.label, 0xFFFFFF);
            } else if let Hit::Field(_) = w.hit {
                // Pulsante del modulo o comando degli eventi.
                if w.note.is_empty() {
                    label_c(s, a, fs, &w.label, TEXT);
                } else {
                    let kw = label(s, r(a.x + u / 2, a.y, a.w, a.h), fs, &w.label, kw_color(&w.label));
                    label(s, r(a.x + u + kw.max(u * 4), a.y, a.w - kw.max(u * 4) - u * 3 / 2, a.h), fs * 9 / 10, &w.note, MUTED);
                }
            } else {
                label_c(s, a, fs, &w.label, TEXT);
            }
        }
        Skin::Chip => {
            let bg = if w.on { SEL } else if hov { HOVER } else { FIELD };
            rr(s, a, u / 3, bg);
            if w.on {
                outline(s, a, u / 3, 1.2, ACCENT);
            }
            let ic = match w.hit {
                Hit::Op(Op::Tool(t)) => TOOL_ICONS[t as usize % TOOL_ICONS.len()],
                Hit::Op(Op::Layer(_)) => "layer",
                Hit::Op(Op::AllSec) => if ed.all_sec { "-" } else { "+" },
                _ => "",
            };
            if !ic.is_empty() {
                let iw = a.h * 4 / 5;
                icon(s, r(a.x + u / 4, a.y + (a.h - iw) / 2, iw, iw), ic, if w.on { TEXT } else { MUTED });
                let a = r(a.x + iw, a.y, a.w - iw, a.h);
                label(s, r(a.x + u / 6, a.y, a.w - u / 3 - if w.note.is_empty() { 0 } else { u }, a.h), fs * 9 / 10, &w.label, if w.on { TEXT } else { SOFT });
                if !w.note.is_empty() && a.w > text_w(fs * 9 / 10, &w.label) + u * 2 {
                    label_r(s, r(a.x, a.y, a.w - u / 2, a.h), fs * 4 / 5, &w.note, DIM);
                }
            } else if w.note.is_empty() {
                label_c(s, shrink(a, u / 3), fs * 9 / 10, &w.label, if w.on { TEXT } else { 0xC4C8D2 });
            } else {
                label(s, r(a.x + u * 2 / 3, a.y, a.w - u * 2, a.h), fs * 9 / 10, &w.label, if w.on { TEXT } else { 0xC4C8D2 });
                label_r(s, r(a.x, a.y, a.w - u * 2 / 3, a.h), fs * 4 / 5, &w.note, DIM);
            }
        }
        Skin::Card => draw_tcard(s, ed, l, w, hov),
        Skin::Big => {
            let first = w.idx == 0;
            let bg = if first { if hov { 0x45C482 } else { GREEN } } else if hov { HOVER } else { FIELD };
            rr(s, a, u / 2, bg);
            if w.on {
                outline(s, a, u / 2, 2.0, ACCENT);
            }
            icon(s, r(a.x + u, a.y, u * 3, a.h), "play", if first { 0xFFFFFF } else { GREEN });
            label(s, r(a.x + u * 4, a.y, a.w - u * 5, a.h * 2 / 3), fs * 3 / 2, &w.label, 0xFFFFFF);
            let sub = if first { "dal punto di partenza  ·  F9" } else { "dal cursore sulla mappa  ·  F5" };
            label(s, r(a.x + u * 4, a.y + a.h / 2, a.w - u * 5, a.h / 2 - u / 2), fs * 9 / 10, sub, if first { 0xD8F5E5 } else { MUTED });
        }
        Skin::Row => {
            let focus = ed.area == Area::Side;
            if w.on {
                rr(s, a, u / 3, if focus { SEL } else { HOVER });
                if focus {
                    rr(s, r(a.x, a.y + u / 2, u / 5 + 1, a.h - u), u / 10, ACCENT);
                }
            } else if hov {
                rr(s, a, u / 3, 0x26282F);
            }
            let mut x = a.x + u * 2 / 3 + w.depth as i32 * u;
            if w.depth > 0 && ed.tab == Tab::Mondo {
                fill(s, r(x - u * 2 / 3, a.y + a.h / 2, u / 2, 1), DIM);
                fill(s, r(x - u * 2 / 3, a.y, 1, a.h / 2), DIM);
            }
            if w.idx != 0 {
                let sz = a.h - u * 2 / 3;
                let mut c = Clip { s: &mut *s, c: r(x, a.y + u / 3, sz, sz) };
                art::tile(&mut c, &ed.proj, w.idx as u8, x, a.y + u / 3, sz, 0);
                x += sz + u / 2;
            }
            let nw = if w.note.is_empty() { 0 } else { text_w(fs * 4 / 5, &w.note).min(a.w / 3) + u };
            label(s, r(x, a.y, a.x + a.w - x - nw - u / 2, a.h), fs, &w.label, if w.on { TEXT } else { 0xC9CCD4 });
            if nw > 0 {
                label_r(s, r(a.x, a.y, a.w - u * 2 / 3, a.h), fs * 4 / 5, &w.note, DIM);
            }
        }
        Skin::Head => {
            let y = a.y + a.h - fs * 6 / 5 - u / 4;
            text(s, a.x + u / 2, y, fs * 4 / 5, &w.label.to_uppercase(), DIM);
            if let Hit::Nop = w.hit {
                let x = a.x + u / 2 + text_w(fs * 4 / 5, &w.label.to_uppercase()) + u / 2;
                fill(s, r(x, y + fs * 3 / 5, a.x + a.w - x, 1), LINE);
            }
        }
        Skin::Field => draw_field(s, ed, l, w),
        Skin::Step => {
            let bg = if hov { 0x3A3D47 } else { HOVER };
            rr(s, a, u / 4, bg);
            icon(s, a, &w.label, TEXT);
        }
        Skin::Region => {
            let focus = ed.area == Area::Main;
            if focus && ed.tab != Tab::Mappa {
                fill(s, r(a.x, a.y, a.w, 2), ACCENT);
            }
        }
    }
}

/// Riga di un modulo: etichetta a sinistra, valore (o campo in modifica) a destra.
fn draw_field<S: Surface + ?Sized>(s: &mut S, ed: &Editor, l: &Layout, w: &W) {
    let (u, fs) = (l.u, l.fs);
    let a = w.r;
    let info = w.hit == Hit::Nop;
    let lw = if w.label.is_empty() { 0 } else { (a.w * 2 / 5).max(u * 5) };
    label(s, r(a.x + u / 2, a.y, lw - u, a.h), fs * 9 / 10, &w.label, MUTED);
    let f = ed.form();
    let t = f.get(w.idx).map(|f| f.t).unwrap_or(K::Info);
    let steps = matches!(t, K::Num(..) | K::Enum(_) | K::Ref(..));
    let sq = a.h - 6;
    let bx = r(a.x + lw, a.y + 3, a.w - lw - if steps { 2 * sq + 6 } else { 0 }, a.h - 6);
    if info {
        let shown = r(bx.x, a.y, bx.w, a.h);
        if w.label.is_empty() {
            // Descrizione lunga: va a capo dentro la riga e sotto.
            let mut y = a.y + u / 4;
            for (i, (s0, e0)) in wrap(&w.note, a.w - u, fs * 9 / 10).into_iter().enumerate() {
                let t: String = w.note.chars().skip(s0).take(e0 - s0).collect();
                text(s, a.x + u / 2, y, fs * 9 / 10, &t, 0xC9CCD4);
                y += fs * 3 / 2;
                if i > 4 {
                    break;
                }
            }
        } else {
            label(s, shown, fs * 9 / 10, &w.note, TEXT);
        }
        return;
    }
    let editing = w.on && ed.edit.is_some();
    rr(s, bx, u / 4, if editing { 0x101114 } else if hover(ed, bx) { HOVER } else { FIELD });
    if w.on {
        outline(s, bx, u / 4, 1.5, ACCENT);
    }
    let tx = r(bx.x + u / 2, bx.y, bx.w - u, bx.h);
    if let (true, Some(e)) = (editing, &ed.edit) {
        let line = &e.lines[0];
        let pre: String = line.chars().take(e.col).collect();
        let pw = text_w(fs, &pre);
        // Scorre a sinistra se il cursore esce dal campo.
        let off = (pw - tx.w + u).max(0);
        let mut c = Clip { s: &mut *s, c: tx };
        text(&mut c, tx.x - off, tx.y + (tx.h - fs * 6 / 5) / 2, fs, line, TEXT);
        fill(s, r(tx.x - off + pw, tx.y + u / 4, 2, tx.h - u / 2), ACCENT);
        return;
    }
    let shown = match t {
        K::Enum(o) => o.iter().find(|(k, _)| *k == w.note).map(|(_, n)| n.to_string()).unwrap_or_else(|| w.note.clone()),
        K::Ref(..) if w.note.is_empty() => "nessuno".into(),
        K::Ref(rk, _) => ref_name(&ed.proj, rk, &w.note),
        _ => w.note.clone(),
    };
    let col = if matches!(t, K::Ref(..)) && w.note.is_empty() { DIM } else { TEXT };
    if matches!(t, K::Ref(Rk::Look | Rk::Base, _)) && !w.note.is_empty() {
        // Anteprima dell'aspetto accanto al nome.
        let fh = bx.h - 2;
        art::figure(s, &ed.proj, &w.note, Dir::Down, false, tx.x + fh / 3, bx.y + bx.h - 2, fh);
        label(s, r(tx.x + fh, tx.y, tx.w - fh, tx.h), fs, &shown, col);
    } else {
        label(s, tx, fs, &shown, col);
    }
}

/// Nome leggibile della voce a cui punta un riferimento (l'id se non ha nome).
fn ref_name(p: &Project, rk: Rk, id: &str) -> String {
    let kind = match rk {
        Rk::Map => "map",
        Rk::Class => "class",
        Rk::Item => "item",
        Rk::Element => "element",
        Rk::Creature => "creature",
        _ => return id.into(),
    };
    ids(p, kind).into_iter().find(|(i, _)| i == id).map(|(_, n)| n).filter(|n| !n.is_empty()).unwrap_or_else(|| id.into())
}

/// Colore della parola chiave di un comando.
fn kw_color(kw: &str) -> u32 {
    match kw {
        "say" | "ask" => ACCENT,
        "if" | "else" | "end" => VIOLET,
        "set" | "var" | "give" | "take" | "gold" | "join" | "leave" => GREEN,
        "battle" | "warp" | "heal" | "shop" | "play" | "win" | "lose" => AMBER,
        _ => TEAL,
    }
}

// ------------------------------------------------------------------ tela della mappa

fn draw_canvas<S: Surface + ?Sized>(s: &mut S, ed: &Editor, l: &Layout) {
    let a = l.main;
    let p = &ed.proj;
    let Some(m) = p.maps.get(ed.shown_map()) else {
        label_c(s, a, l.fs, "Nessuna mappa: creane una nella scheda Mondo", MUTED);
        return;
    };
    if ed.iso {
        crate::iso::preview(s, p, m, a.x, a.y, a.w, a.h, ed.cur);
        return;
    }
    let mut s = Clip { s, c: a };
    let s = &mut s;
    fill(s, a, 0x101115);
    let (ox, oy, cs) = ed.origin(l);
    let (mw, mh) = (m.w as i32, m.h as i32);
    // Solo le celle visibili.
    let x0 = ((a.x - ox) / cs).max(0);
    let y0 = ((a.y - oy) / cs).max(0);
    let x1 = ((a.x + a.w - ox) / cs + 1).min(mw);
    let y1 = ((a.y + a.h - oy) / cs + 1).min(mh);
    crate::layers::draw(s, ed, m, ox, oy, cs, [x0, y0, x1, y1]);
    if ed.grid && cs >= 10 {
        for x in x0..=x1 {
            for yy in (oy + y0 * cs).max(a.y)..(oy + y1 * cs).min(a.y + a.h) {
                s.blend(ox + x * cs, yy, 0, 56);
            }
        }
        for y in y0..=y1 {
            for xx in (ox + x0 * cs).max(a.x)..(ox + x1 * cs).min(a.x + a.w) {
                s.blend(xx, oy + y * cs, 0, 56);
            }
        }
    }
    outline(s, r(ox - 2, oy - 2, mw * cs + 4, mh * cs + 4), 3, 1.5, LINE);
    // Oggetti.
    let objs = ed.tool == Tool::Oggetti && ed.pick.is_none();
    for (i, t) in m.things.iter().enumerate() {
        let (x, y) = (t.x as i32, t.y as i32);
        if x < x0 - 1 || x > x1 || y < y0 - 1 || y > y1 {
            continue;
        }
        let c = r(ox + x * cs, oy + y * cs, cs, cs);
        thing_icon(s, p, &t.kind, c, l);
        if objs && ed.thing == Some(i) && ed.shown_map() == ed.map {
            outline(s, shrink(c, -2), cs / 6, 2.0, ACCENT);
        }
    }
    // Partenza.
    if p.game.start.map == m.id {
        let c = r(ox + p.game.start.x as i32 * cs, oy + p.game.start.y as i32 * cs, cs, cs);
        let (fx, fy, k) = (c.x as f32 + cs as f32 * 0.3, c.y as f32 + cs as f32 * 0.15, cs as f32);
        let mut f = Path::new();
        f.segment(fx, fy, fx, fy + k * 0.72, (k * 0.07).max(1.2));
        f.fill(s, 0xFFFFFF, 255);
        let mut f = Path::new();
        f.polygon(&[(fx, fy), (fx + k * 0.5, fy + k * 0.16), (fx, fy + k * 0.34)], false);
        f.fill(s, GREEN, 255);
    }
    // Rettangolo in corso e cursore.
    if let Some((ax, ay)) = ed.anchor {
        let (bx, by) = ed.cur;
        let q = r(ox + ax.min(bx) * cs, oy + ay.min(by) * cs, ((ax - bx).abs() + 1) * cs, ((ay - by).abs() + 1) * cs);
        let mut pa = Path::new();
        pa.round_rect(q.x as f32, q.y as f32, q.w as f32, q.h as f32, 2.0, false);
        pa.fill(s, ACCENT, 70);
        outline(s, q, 2, 1.5, ACCENT);
    }
    let cur = r(ox + ed.cur.0 * cs, oy + ed.cur.1 * cs, cs, cs);
    outline(s, shrink(cur, -1), cs / 8, 2.0, if ed.area == Area::Main { 0xFFFFFF } else { 0x9AA0AE });
    // Barra in alto: mappa, strumento, coordinate.
    let u = l.u;
    let tool = TOOLS.iter().find(|t| t.0 == ed.tool).map(|t| t.1).unwrap_or("");
    let lay = crate::layers::label(ed);
    let tool = if lay.is_empty() { tool.to_string() } else { format!("{tool}: {lay}") };
    let info = if ed.pick.is_some() { format!("Scegli l'arrivo su «{}»", m.name) } else { format!("{}  ·  {}  ·  {}, {}  ·  zoom {}%", m.name, tool, ed.cur.0, ed.cur.1, ed.zoom * 25) };
    let iw = text_w(l.fs * 9 / 10, &info) + u * 2;
    let pill = r(a.x + u, a.y + u, iw, l.rh);
    let mut bg = Path::new();
    bg.round_rect(pill.x as f32, pill.y as f32, pill.w as f32, pill.h as f32, (l.rh / 2) as f32, false);
    bg.fill(s, if ed.pick.is_some() { 0x7A4A10 } else { 0x000000 }, 170);
    label(s, r(pill.x + u, pill.y, pill.w, pill.h), l.fs * 9 / 10, &info, TEXT);
}

/// Icona vettoriale di un oggetto posato.
fn thing_icon<S: Surface + ?Sized>(s: &mut S, p: &Project, k: &ThingKind, c: Rect, l: &Layout) {
    let (x, y, w) = (c.x as f32, c.y as f32, c.w as f32);
    let mut pa = Path::new();
    match k {
        ThingKind::Npc { look, .. } => {
            art::figure(s, p, if look.is_empty() { "vecchio" } else { look }, Dir::Down, false, c.x + c.w / 2, c.y + c.h - c.h / 12, c.h * 9 / 10);
            return;
        }
        ThingKind::Door { to } => {
            pa.round_rect(x + w * 0.2, y + w * 0.12, w * 0.6, w * 0.8, w * 0.28, false);
            pa.fill(s, 0x4A2C14, 255);
            let mut q = Path::new();
            q.round_rect(x + w * 0.27, y + w * 0.2, w * 0.46, w * 0.72, w * 0.22, false);
            q.fill(s, 0x8A5A2B, 255);
            let mut k2 = Path::new();
            k2.circle(x + w * 0.62, y + w * 0.58, w * 0.05, false);
            k2.fill(s, 0xF2C230, 255);
            if c.w >= l.u * 2 {
                let fs = (l.fs * 3 / 4).max(8);
                let t = format!("→ {}", to.map);
                let tw = text_w(fs, &t) + 6;
                let b = r(c.x + (c.w - tw) / 2, c.y - fs - 4, tw, fs + 4);
                let mut bg = Path::new();
                bg.round_rect(b.x as f32, b.y as f32, b.w as f32, b.h as f32, 3.0, false);
                bg.fill(s, 0x000000, 160);
                text(s, b.x + 3, b.y + 1, fs, &t, 0xFFE3B0);
            }
            return;
        }
        ThingKind::Chest { .. } => {
            pa.round_rect(x + w * 0.15, y + w * 0.35, w * 0.7, w * 0.5, w * 0.08, false);
            pa.fill(s, 0x9B6224, 255);
            let mut q = Path::new();
            q.round_rect(x + w * 0.15, y + w * 0.3, w * 0.7, w * 0.18, w * 0.08, false);
            q.fill(s, 0x6E4216, 255);
            let mut k2 = Path::new();
            k2.round_rect(x + w * 0.44, y + w * 0.4, w * 0.12, w * 0.16, w * 0.03, false);
            k2.fill(s, 0xF2C230, 255);
        }
        ThingKind::Sign { .. } => {
            pa.segment(x + w * 0.5, y + w * 0.45, x + w * 0.5, y + w * 0.9, w * 0.09);
            pa.fill(s, 0x5A3D22, 255);
            let mut q = Path::new();
            q.round_rect(x + w * 0.18, y + w * 0.18, w * 0.64, w * 0.36, w * 0.06, false);
            q.fill(s, 0xB07D48, 255);
            let mut z = Path::new();
            z.segment(x + w * 0.28, y + w * 0.3, x + w * 0.72, y + w * 0.3, w * 0.04);
            z.segment(x + w * 0.28, y + w * 0.42, x + w * 0.6, y + w * 0.42, w * 0.04);
            z.fill(s, 0x5A3D22, 255);
        }
        ThingKind::Trigger { .. } => {
            pa.round_rect(x + w * 0.1, y + w * 0.1, w * 0.8, w * 0.8, w * 0.15, false);
            pa.fill(s, AMBER, 60);
            outline(s, shrink(c, c.w / 10), c.w / 7, (w * 0.06).max(1.2), AMBER);
            label_c(s, c, (c.h / 2).max(6), "!", AMBER);
        }
    }
}

// ------------------------------------------------------------------ testo

fn draw_text<S: Surface + ?Sized>(s: &mut S, ed: &Editor, l: &Layout, p: &Panes) {
    let a = p.text;
    let (u, fs, lh) = (l.u, l.fs, line_h(l));
    if ed.text_of.0.is_empty() {
        label_c(s, a, fs, "Scegli o crea una voce a sinistra", MUTED);
        return;
    }
    let code = ed.text.code;
    fill(s, a, if code { 0x131418 } else { BG });
    let x0 = text_x(ed, l, a);
    if code {
        fill(s, r(a.x, a.y, x0 - u - a.x, a.h), 0x18191E);
    } else {
        // Colonna "foglio" per la prosa.
        let m = (x0 - a.x - u * 2).max(0);
        fill(s, r(a.x + m, a.y, a.w - 2 * m, a.h), 0x1A1B20);
    }
    let focus = ed.area == Area::Main;
    let mut c = Clip { s: &mut *s, c: a };
    let s = &mut c;
    let mut last = usize::MAX;
    for (row, a0, b0, y) in text_lines(ed, l) {
        let line = &ed.text.lines[row];
        let seg: String = line.chars().skip(a0).take(b0 - a0).collect();
        let err = ed.err.as_ref().map(|e| e.0) == Some(row);
        if err {
            fill(s, r(a.x, y, a.w, lh), 0x3A1D1F);
        } else if code && focus && row == ed.text.row {
            fill(s, r(x0 - u / 2, y, a.w, lh), 0x1C1E25);
        }
        let ty = y + (lh - fs * 6 / 5) / 2;
        if code && row != last {
            let n = (row + 1).to_string();
            text(s, x0 - u - text_w(fs * 9 / 10, &n), ty, fs * 9 / 10, &n, if err { RED } else { DIM });
        }
        last = row;
        if code {
            let ind = seg.chars().take_while(|c| *c == ' ').count() as i32;
            for k in (0..ind).step_by(2) {
                fill(s, r(x0 + k * ind_w(fs) + ind_w(fs) / 2, y, 1, lh), 0x262830);
            }
            code_line(s, x0 + ind * ind_w(fs), ty, fs, seg.trim_start());
        } else {
            text(s, x0, ty, fs, &seg, TEXT);
        }
        let (r0, c0) = (ed.text.row, ed.text.col);
        if focus && row == r0 && c0 >= a0 && c0 <= b0 && (c0 < b0 || b0 == line.chars().count() || b0 == a0) {
            let rest: String = line.chars().skip(a0).collect();
            fill(s, r(x0 + col_x(fs, &rest, c0 - a0, code), y + lh / 8, 2, lh - lh / 4), ACCENT);
        }
    }
    if let (Some((row, msg)), true) = (&ed.err, ed.tab == Tab::Eventi) {
        let b = r(l.main.x, a.y + a.h, l.main.w, l.rh + u / 2);
        fill(s.s, b, 0x3A1D1F);
        label(s.s, r(b.x + u, b.y, b.w - 2 * u, b.h), fs, &format!("Riga {}: {msg}", row + 1), 0xFF8A80);
    }
}

/// Riga di codice colorata: parola chiave, testo tra virgolette, resto.
fn code_line<S: Surface + ?Sized>(s: &mut S, x: i32, y: i32, fs: i32, body: &str) {
    let mut x = x;
    let (kw, rest) = body.split_once(' ').unwrap_or((body, ""));
    x += text(s, x, y, fs, kw, if kw.starts_with('#') { DIM } else { kw_color(kw) });
    if rest.is_empty() {
        return;
    }
    x += text_w(fs, " ");
    let mut q = false;
    for (i, part) in rest.split('"').enumerate() {
        if i > 0 {
            x += text(s, x, y, fs, "\"", 0xD9B26A);
            q = !q;
        }
        x += text(s, x, y, fs, part, if q { 0xD9B26A } else { 0xC9CCD4 });
    }
}

// ------------------------------------------------------------------ schede

fn draw_world<S: Surface + ?Sized>(s: &mut S, ed: &Editor, l: &Layout, p: &Panes) {
    let (u, fs) = (l.u, l.fs);
    let a = p.work;
    rr(s, a, u / 2, 0x101115);
    if let Some(m) = ed.cur_map() {
        let parent = ed.proj.map(&m.parent).map(|x| x.name.as_str()).unwrap_or("—");
        let kids = ed.proj.maps.iter().filter(|x| x.parent == m.id).count();
        let info = format!("{} × {}  ·  dentro a: {parent}  ·  {} sottomappe  ·  {} oggetti", m.w, m.h, kids, m.things.len());
        label(s, r(a.x + u, a.y, a.w - 2 * u, l.rh * 3 / 2), fs * 9 / 10, &info, MUTED);
        preview(s, &ed.proj, m, shrink(r(a.x, a.y + l.rh, a.w, a.h - l.rh), u));
    }
    let name = ed.cur_map().map(|m| m.name.as_str()).unwrap_or("");
    label(s, r(p.chips.x, p.chips.y, p.chips.w, l.rh), fs * 9 / 10, &format!("Aggiungi dentro a «{name}»"), MUTED);
}

/// Carta di un modello (Mondo) o di un preset: anteprima e nome.
fn draw_tcard<S: Surface + ?Sized>(s: &mut S, ed: &Editor, l: &Layout, w: &W, hov: bool) {
    let (u, fs) = (l.u, l.fs);
    let a = w.r;
    rr(s, a, u / 2, if hov { HOVER } else { FIELD });
    if w.on {
        outline(s, a, u / 2, 2.0, ACCENT);
    }
    let lh = l.rh;
    let pv = r(a.x + u / 2, a.y + u / 2, a.w - u, a.h - lh - u / 2);
    rr(s, pv, u / 3, 0x111216);
    let p = &ed.proj;
    let nm = presets::MAPS.len();
    let tpl = match (ed.tab, w.hit) {
        (_, Hit::Op(Op::Tpl(i))) => ed.tpl.get(i as usize),
        (_, Hit::Op(Op::Preset(i))) if i >= 1 && (i as usize) <= nm => ed.tpl.get(i as usize - 1),
        _ => None,
    };
    match (tpl, w.hit) {
        (Some(m), _) => mini(s, p, m, shrink(pv, u / 3)),
        (None, Hit::Op(Op::Preset(0))) => {
            for (k, look) in ["slime", "lupo", "drago"].iter().enumerate() {
                let fh = pv.h * 3 / 5;
                art::figure(s, p, look, Dir::Down, false, pv.x + pv.w * (k as i32 * 2 + 1) / 6, pv.y + pv.h - pv.h / 6, fh);
            }
        }
        (None, Hit::Op(Op::Preset(_))) => {
            art::figure(s, p, "eroe", Dir::Down, false, pv.x + pv.w / 2, pv.y + pv.h - pv.h / 6, pv.h * 2 / 3);
        }
        _ => {
            icon(s, pv, "+", DIM);
        }
    }
    label_c(s, r(a.x + u / 3, a.y + a.h - lh, a.w - u * 2 / 3, lh - u / 4), fs * 9 / 10, &w.label, TEXT);
}

/// Barra di una statistica: etichetta, valore e riempimento rispetto a `max`.
fn stat<S: Surface + ?Sized>(s: &mut S, a: Rect, fs: i32, name: &str, v: i32, max: i32, c: u32) {
    let lw = a.w * 2 / 7;
    label(s, r(a.x, a.y, lw, a.h), fs * 9 / 10, name, MUTED);
    let vw = text_w(fs, "0000");
    label_r(s, r(a.x, a.y, a.w, a.h), fs, &v.to_string(), TEXT);
    let b = r(a.x + lw, a.y + a.h / 2 - a.h / 8, a.w - lw - vw - fs / 2, (a.h / 4).max(3));
    rr(s, b, b.h / 2, LINE);
    let fw = (b.w as i64 * v.clamp(0, max) as i64 / max.max(1) as i64) as i32;
    rr(s, r(b.x, b.y, fw.max(b.h), b.h), b.h / 2, c);
}

/// Scheda della voce scelta nel database: aspetto, titolo, statistiche.
fn draw_card<S: Surface + ?Sized>(s: &mut S, ed: &Editor, l: &Layout, a: Rect) {
    let (u, fs) = (l.u, l.fs);
    let p = &ed.proj;
    let kind = SECTIONS[ed.sec].1;
    rr(s, a, u / 2, PANEL);
    let id = ids(p, kind).get(ed.dbsel[ed.sec]).map(|x| x.0.clone());
    let Some(id) = id else {
        let help = if ed.pre_list().is_empty() { "Premi Nuovo (Ctrl+N) qui a sinistra" } else { "Premi Nuovo (Ctrl+N) o scegli un preset qui sotto" };
        empty(s, a, fs, &format!("Nessuna voce in «{}»", SECTIONS[ed.sec].0), help);
        return;
    };
    let mut looks: Vec<String> = Vec::new();
    let mut stats: Vec<(&str, i32, i32)> = Vec::new();
    let mut pic = crate::dbx::Pic::None;
    let (title, sub) = if let Some((t, sb, st, pc)) = crate::dbx::card(p, kind, &id) {
        stats = st;
        match pc {
            crate::dbx::Pic::Looks(v) => looks = v,
            pc => pic = pc,
        }
        (t, sb)
    } else { match kind {
        "class" => {
            let c = p.class(&id).unwrap();
            stats = alloc::vec![("PV", c.hp, 60), ("PM", c.mp, 40), ("Attacco", c.atk, 15), ("Difesa", c.def, 15), ("Magia", c.mag, 15), ("Velocità", c.spd, 15)];
            (c.name.clone(), format!("Abilità: {}", c.skills.join(", ")))
        }
        "actor" => {
            let x = p.actor(&id).unwrap();
            looks.push(x.look.clone());
            if let Some(c) = p.class(&x.class) {
                stats = alloc::vec![("PV", c.hp, 60), ("PM", c.mp, 40), ("Attacco", c.atk, 15), ("Difesa", c.def, 15)];
            }
            (x.name.clone(), format!("{} · livello {}", p.class(&x.class).map(|c| c.name.as_str()).unwrap_or("senza classe"), x.level))
        }
        "item" => {
            let x = p.item(&id).unwrap();
            stats = alloc::vec![("Potenza", x.power, 100), ("Prezzo", x.price as i32, 200)];
            (x.name.clone(), x.desc.clone())
        }
        "skill" => {
            let x = p.skill(&id).unwrap();
            stats = alloc::vec![("Potenza", x.power, 40), ("Costo PM", x.mp, 20)];
            (x.name.clone(), format!("{}{}", ["Fisica", "Magia", "Cura"][x.kind as usize], if x.all { " · su tutti" } else { "" }))
        }
        "enemy" => {
            let x = p.enemy(&id).unwrap();
            looks.push(x.look.clone());
            stats = alloc::vec![("PV", x.hp, 250), ("Attacco", x.atk, 25), ("Difesa", x.def, 25), ("Velocità", x.spd, 12)];
            (x.name.clone(), format!("{} esperienza · {} oro", x.xp, x.gold))
        }
        "troop" => {
            let x = p.troop(&id).unwrap();
            looks = x.enemies.iter().map(|e| p.enemy(e).map(|e| e.look.clone()).unwrap_or_default()).collect();
            (id.clone(), format!("{} nemici · {}", x.enemies.len(), if x.flee { "si può fuggire" } else { "niente fuga" }))
        }
        "look" => {
            let x = get(&p.looks, &id).unwrap();
            looks = alloc::vec![x.base.clone(), x.id.clone()];
            (id.clone(), format!("Basato su «{}»", x.base))
        }
        _ => {
            looks = p.game.party.iter().map(|a| p.actor(a).map(|a| a.look.clone()).unwrap_or_default()).collect();
            (p.game.title.clone(), format!("Partenza {} · {} oro", place(p, &p.game.start), p.game.gold))
        }
    } };
    let big = !matches!(pic, crate::dbx::Pic::None);
    let n = if big { 1 } else { looks.len().min(4) as i32 };
    let fw = if n > 0 { (a.h * 3 / 5).min(u * 7) * if big { 3 } else { 2 } / 2 } else { 0 };
    let fw = if big { fw } else { fw * 2 / 3 };
    let pw = if n > 0 { fw * n + u * 2 } else { 0 };
    if n > 0 {
        let pr = r(a.x + u, a.y + u, pw - u, a.h - 2 * u);
        rr(s, pr, u / 2, STAGE);
        match &pic {
            crate::dbx::Pic::Creature(c) => crate::monview::creature(s, p, c, pr.x + pr.w / 2, pr.y + pr.h - u / 2, pr.h - u * 2, false, 0.0),
            crate::dbx::Pic::Map(m) => {
                if let Some(m) = p.map(m) {
                    preview(s, p, m, shrink(pr, u / 2));
                }
            }
            crate::dbx::Pic::Swatch(c) => {
                let d = pr.w.min(pr.h) / 2;
                let mut q = Path::new();
                q.circle((pr.x + pr.w / 2) as f32, (pr.y + pr.h / 2) as f32, d as f32 * 0.7, false);
                q.fill(s, if *c == 0 { MUTED } else { *c }, 255);
            }
            crate::dbx::Pic::None | crate::dbx::Pic::Looks(_) => {
                for (i, lk) in looks.iter().take(4).enumerate() {
                    art::figure(s, p, lk, Dir::Down, false, pr.x + u / 2 + fw * i as i32 + fw / 2, pr.y + pr.h - u, (pr.h - 2 * u).min(fw * 6 / 5));
                }
            }
        }
    }
    let x = a.x + pw + u * 3 / 2;
    let tw = a.x + a.w - x - u;
    label(s, r(x, a.y + u, tw, fs * 2), fs * 8 / 5, &title, TEXT);
    label(s, r(x, a.y + u + fs * 2, tw, fs * 3 / 2), fs * 9 / 10, &sub, MUTED);
    let cols = if tw > u * 30 { 2 } else { 1 };
    let colors = STAT_COLORS;
    for (i, c) in grid(r(x, a.y + u * 2 + fs * 3, tw, a.h), stats.len(), cols, fs * 3 / 2, u / 3).into_iter().enumerate() {
        if c.y + c.h <= a.y + a.h - u / 2 {
            let (nm, v, mx) = stats[i];
            stat(s, r(c.x, c.y, c.w - u, c.h), fs, nm, v, mx, colors[i % 6]);
        }
    }
}

/// Bibbia: ritratto grande, nome, classe, schede.
fn draw_bible<S: Surface + ?Sized>(s: &mut S, ed: &Editor, l: &Layout, a: Rect) {
    let (u, fs) = (l.u, l.fs);
    let p = &ed.proj;
    let Some(x) = p.actors.get(ed.actor) else {
        label_c(s, a, fs, "Nessun personaggio: premi Nuovo", MUTED);
        return;
    };
    rr(s, a, u / 2, PANEL);
    let pw = (a.w * 2 / 5).min(u * 16);
    let pr = r(a.x + u, a.y + u, pw, (a.h - 2 * u).min(pw * 3 / 2));
    rr(s, pr, u / 2, 0x252836);
    let mut glow = Path::new();
    glow.ellipse((pr.x + pr.w / 2) as f32, (pr.y + pr.h - pr.h / 8) as f32, pr.w as f32 * 0.3, pr.h as f32 * 0.04, false);
    glow.fill(s, 0x000000, 90);
    // Mascotte: ritratto grande in alto e figura intera sotto.
    if crate::mascots::find(p, &x.look).is_some() && pr.h > pr.w {
        crate::mascots::portrait(s, p, &x.look, crate::mascots::Umore::Normale, pr.x + u / 2, pr.y + u / 2, pr.w - u);
        let fh = (pr.h - pr.w - pr.h / 8 + u).clamp(u, pr.w * 2 / 3);
        art::figure(s, p, &x.look, Dir::Down, false, pr.x + pr.w / 2, pr.y + pr.h - pr.h / 8, fh);
    } else {
        art::figure(s, p, &x.look, Dir::Down, false, pr.x + pr.w / 2, pr.y + pr.h - pr.h / 8, pr.h * 2 / 3);
    }
    let tx = pr.x + pr.w + u * 2;
    let tw = a.x + a.w - tx - u;
    let mut y = a.y + u;
    text(s, tx, y, fs * 2, &x.name, TEXT);
    y += fs * 5 / 2;
    let cl = p.class(&x.class).map(|c| c.name.as_str()).unwrap_or("senza classe");
    let party = if p.game.party.contains(&x.id) { " · nel gruppo iniziale" } else { "" };
    label(s, r(tx, y, tw, fs * 3 / 2), fs, &format!("{cl} · livello {}{party}", x.level), MUTED);
    y += fs * 5 / 2;
    if x.notes.is_empty() {
        label(s, r(tx, y, tw, fs * 2), fs * 9 / 10, "Aggiungi schede (bio, ruolo, carattere...) dal pannello a destra.", DIM);
    }
    let lh = fs * 3 / 2;
    for (k, v) in &x.notes {
        if y + lh * 2 > a.y + a.h {
            break;
        }
        text(s, tx, y, fs * 4 / 5, &k.to_uppercase(), ACCENT);
        y += lh;
        for (s0, e0) in wrap(v, tw, fs) {
            if y + lh > a.y + a.h - u {
                break;
            }
            let t: String = v.chars().skip(s0).take(e0 - s0).collect();
            text(s, tx, y, fs, &t, 0xD5D8DF);
            y += lh;
        }
        y += lh / 2;
    }
}

fn draw_play<S: Surface + ?Sized>(s: &mut S, ed: &Editor, l: &Layout, a: Rect) {
    let (u, fs) = (l.u, l.fs);
    rr(s, a, u / 2, PANEL);
    let mut y = a.y + u;
    text(s, a.x + u, y, fs * 4 / 5, "CONTROLLO DEL GIOCO", DIM);
    y += fs * 2;
    if ed.issues.is_empty() {
        label(s, r(a.x + u, y, a.w - 2 * u, l.rh), fs, "Nessun problema segnalato.", GREEN);
        return;
    }
    for it in &ed.issues {
        if y + l.rh > a.y + a.h {
            break;
        }
        let mut d = Path::new();
        d.circle((a.x + u + u / 3) as f32, (y + l.rh / 2) as f32, u as f32 * 0.25, false);
        d.fill(s, AMBER, 255);
        label(s, r(a.x + u * 2, y, a.w - u * 3, l.rh), fs, it, TEXT);
        y += l.rh;
    }
}
