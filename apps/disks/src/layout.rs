//! Disposizione a schermo, da 480×272 in su. Una sola fonte per disegno e clic: `regions`
//! elenca le zone attive con la loro azione; `draw` usa gli stessi rettangoli.
use crate::prelude::*;

use crate::app::{Action, App, Dialog, Field, Mode, Tool};
use haiku_gui::layout::Rect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    pub w: i32,
    pub h: i32,
}

pub const PSP: Screen = Screen { w: 480, h: 272 };
pub const LAPTOP: Screen = Screen { w: 1280, h: 800 };
pub const HD: Screen = Screen { w: 1920, h: 1080 };

/// Misure che dipendono dallo schermo.
#[derive(Clone, Copy, Debug)]
pub struct Metrics {
    pub compact: bool,
    pub big: i32,
    pub font: i32,
    pub small: i32,
    pub tool_h: i32,
    pub side_w: i32,
    pub strip_h: i32,
    pub head_h: i32,
    pub map_h: i32,
    pub cols_h: i32,
    pub row_h: i32,
    pub detail_h: i32,
    pub status_h: i32,
    pub pad: i32,
}

pub fn metrics(s: Screen) -> Metrics {
    if s.w < 800 || s.h < 500 {
        Metrics { compact: true, big: 15, font: 13, small: 11, tool_h: 30, side_w: 0, strip_h: 26, head_h: 0, map_h: 30, cols_h: 18, row_h: 22, detail_h: 0, status_h: 20, pad: 6 }
    } else {
        let k = (s.h as f32 / 1080.0).max(0.74);
        let z = |v: f32| (v * k) as i32;
        Metrics {
            compact: false,
            big: z(30.0),
            font: z(21.0),
            small: z(17.0),
            tool_h: z(64.0),
            side_w: (s.w / 5).clamp(220, 380),
            strip_h: 0,
            head_h: z(92.0),
            map_h: z(84.0),
            cols_h: z(36.0),
            row_h: z(42.0),
            detail_h: z(250.0),
            status_h: z(34.0),
            pad: z(16.0),
        }
    }
}

pub fn toolbar(s: Screen) -> Rect {
    Rect::new(0, 0, s.w, metrics(s).tool_h)
}

/// Pulsanti della barra: azioni a sinistra, Annulla e Applica a destra.
pub fn tools(s: Screen) -> Vec<(Rect, Tool)> {
    let m = metrics(s);
    let h = m.tool_h - 2 * (m.pad / 2).max(3);
    let y = (m.tool_h - h) / 2;
    let gap = (m.pad / 2).max(3);
    let (left, right): (Vec<Tool>, Vec<Tool>) = Tool::ALL.iter().partition(|t| !matches!(t, Tool::Undo | Tool::Apply));
    let width = |t: &Tool| {
        let chars = t.label(m.compact).chars().count() as i32 + if *t == Tool::Apply { 4 } else { 0 };
        chars * m.font * 11 / 20 + 2 * m.pad
    };
    let mut out = Vec::new();
    let mut x = if m.compact { gap } else { m.side_w + m.pad };
    for t in left {
        let w = width(&t);
        out.push((Rect::new(x, y, w, h), t));
        x += w + gap;
    }
    let mut x = s.w - gap;
    for t in right.into_iter().rev() {
        let w = width(&t);
        x -= w;
        out.push((Rect::new(x, y, w, h), t));
        x -= gap;
    }
    out
}

pub fn sidebar(s: Screen) -> Rect {
    let m = metrics(s);
    Rect::new(0, m.tool_h, m.side_w, s.h - m.tool_h - m.status_h)
}

/// Righe dei dischi nella barra laterale (schermo largo) o frecce del selettore (compatto).
pub fn disk_rows(s: Screen, n: usize) -> Vec<Rect> {
    let m = metrics(s);
    if m.compact {
        return Vec::new();
    }
    let rh = m.row_h * 3 / 2;
    let top = m.tool_h + m.pad + m.small + m.pad / 2;
    (0..n).map(|i| Rect::new(m.pad / 2, top + i as i32 * (rh + 4), m.side_w - m.pad, rh)).collect()
}

/// Selettore dei dischi nello schermo compatto: (freccia sinistra, nome, freccia destra).
pub fn strip(s: Screen) -> (Rect, Rect, Rect) {
    let m = metrics(s);
    let y = m.tool_h;
    let a = m.strip_h + 8;
    (Rect::new(0, y, a, m.strip_h), Rect::new(a, y, s.w - 2 * a, m.strip_h), Rect::new(s.w - a, y, a, m.strip_h))
}

pub fn main_area(s: Screen) -> Rect {
    let m = metrics(s);
    let top = m.tool_h + m.strip_h;
    Rect::new(m.side_w, top, s.w - m.side_w, s.h - top - m.status_h)
}

pub fn header(s: Screen) -> Rect {
    let a = main_area(s);
    let m = metrics(s);
    Rect::new(a.x + m.pad, a.y, a.w - 2 * m.pad, m.head_h)
}

pub fn map(s: Screen) -> Rect {
    let h = header(s);
    let m = metrics(s);
    let gap = if m.compact { 4 } else { 0 };
    Rect::new(h.x, h.y + h.h + gap, h.w, m.map_h)
}

pub fn table(s: Screen) -> Rect {
    let mp = map(s);
    let m = metrics(s);
    let top = mp.y + mp.h + m.pad / 2;
    let bottom = s.h - m.status_h - m.detail_h;
    Rect::new(mp.x, top, mp.w, bottom - top)
}

/// Righe della lista visibili: (rettangolo, indice di riga).
pub fn table_rows(s: Screen, n: usize) -> Vec<Rect> {
    let t = table(s);
    let m = metrics(s);
    let first = t.y + m.cols_h;
    let fit = ((t.h - m.cols_h) / m.row_h).max(0) as usize;
    (0..n.min(fit)).map(|i| Rect::new(t.x, first + i as i32 * m.row_h, t.w, m.row_h)).collect()
}

/// Colonne: (titolo, x relativa, larghezza).
pub fn columns(s: Screen) -> Vec<(&'static str, i32, i32)> {
    let t = table(s);
    let m = metrics(s);
    // Il nome parte dopo il quadratino del colore (largo metà riga).
    let nx = (m.row_h / 2).max(8) + 14;
    if m.compact {
        let w = t.w;
        vec![("Nome", nx, w * 45 / 100), ("File system", w * 50 / 100, w * 25 / 100), ("Dimensione", w * 76 / 100, w * 24 / 100)]
    } else {
        let w = t.w;
        vec![("Nome", nx, w * 28 / 100), ("File system", w * 31 / 100, w * 16 / 100), ("Dimensione", w * 48 / 100, w * 13 / 100), ("Usato", w * 62 / 100, w * 13 / 100), ("Tipo", w * 76 / 100, w * 24 / 100)]
    }
}

pub fn details(s: Screen) -> Rect {
    let m = metrics(s);
    let a = main_area(s);
    Rect::new(a.x, s.h - m.status_h - m.detail_h, a.w, m.detail_h)
}

pub fn status(s: Screen) -> Rect {
    let m = metrics(s);
    Rect::new(0, s.h - m.status_h, s.w, m.status_h)
}

/// Righe di contenuto di una finestra di dialogo (moduli: righe del modulo; rapporti: righe
/// di testo convertite in righe del modulo).
pub fn dialog_rows(app: &App, s: Screen) -> i32 {
    let m = metrics(s);
    let line = m.font + m.pad + m.pad / 2;
    let text_rows = |n: usize| ((n as i32 * (m.small + 6) + line - 1) / line).max(1);
    match &app.dialog {
        Dialog::New { .. } | Dialog::Format { .. } => 5,
        Dialog::Resize { .. } => 2,
        Dialog::Vol { .. } => 5,
        Dialog::Unlock { .. } => 2,
        Dialog::AddDisk { .. } | Dialog::RemoveDev(_) | Dialog::Protect { .. } | Dialog::Limits { .. } | Dialog::Names { .. } | Dialog::Copies { .. } | Dialog::Secret(_) => 3,
        Dialog::Cover { .. } => 5,
        Dialog::ConfirmInit => 2,
        Dialog::ConfirmApply => text_rows(app.cur().map(|d| d.ops.len()).unwrap_or(0) + 2),
        Dialog::Report(l) | Dialog::Repair(l, _) => text_rows(l.len()),
        Dialog::None => 0,
    }
}

/// Finestra di dialogo centrata, alta quanto il contenuto.
pub fn dialog(s: Screen, rows: i32) -> Rect {
    let m = metrics(s);
    let w = (s.w - 2 * m.pad).min(if m.compact { 460 } else { 760 * s.h / 1080 + 200 });
    let line = m.font + m.pad;
    let want = m.pad + m.big + m.pad + rows * (line + m.pad / 2) + m.pad + line + m.pad;
    let h = (s.h - 2 * m.pad).min(want);
    Rect::new((s.w - w) / 2, (s.h - h) / 2, w, h)
}

/// Elementi della finestra di dialogo.
pub struct DialogLayout {
    pub title: Rect,
    pub size_bar: Rect,
    pub minus: Rect,
    pub plus: Rect,
    pub kind: Rect,
    pub format: Rect,
    pub name: Rect,
    pub pass: Rect,
    pub ok: Rect,
    pub cancel: Rect,
    pub body: Rect,
}

pub fn dialog_layout(s: Screen, rows: i32) -> DialogLayout {
    let d = dialog(s, rows);
    let m = metrics(s);
    let p = m.pad;
    let line = m.font + p;
    let x = d.x + p;
    let w = d.w - 2 * p;
    let btn = m.font * 2;
    let lab = w * 30 / 100;
    let row = |i: i32| d.y + p + m.big + p + i * (line + p / 2);
    let bh = line;
    DialogLayout {
        title: Rect::new(x, d.y + p, w, m.big),
        minus: Rect::new(x + lab, row(0), btn, bh),
        size_bar: Rect::new(x + lab + btn + p / 2, row(0), w - lab - 2 * btn - p, bh),
        plus: Rect::new(x + w - btn, row(0), btn, bh),
        kind: Rect::new(x + lab, row(1), w - lab, bh),
        format: Rect::new(x + lab, row(2), w - lab, bh),
        name: Rect::new(x + lab, row(3), w - lab, bh),
        pass: Rect::new(x + lab, row(4), w - lab, bh),
        ok: Rect::new(d.x + d.w - p - w * 28 / 100, d.y + d.h - p - bh, w * 28 / 100, bh),
        cancel: Rect::new(d.x + d.w - 2 * p - w * 56 / 100, d.y + d.h - p - bh, w * 28 / 100, bh),
        body: Rect::new(x, row(0), w, d.y + d.h - p - bh - row(0) - p),
    }
}

fn inside(r: Rect, x: i32, y: i32) -> bool {
    x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h
}

/// Zone attive nello stato attuale, in ordine di disegno: vince l'ultima che contiene il punto.
pub fn regions(app: &App, s: Screen) -> Vec<(Rect, Action)> {
    let mut v: Vec<(Rect, Action)> = Vec::new();
    if app.dialog == Dialog::None && app.mode == Mode::Pool {
        for (r, t) in pool_tools(s) {
            v.push((r, Action::Tool(t)));
        }
        for (i, r) in pool_rows(s, app.pool.vols.len()).into_iter().enumerate() {
            v.push((r, Action::SelectVol(i)));
        }
        return v;
    }
    if app.dialog == Dialog::None {
        for (r, t) in tools(s) {
            v.push((r, Action::Tool(t)));
        }
        if metrics(s).compact {
            let (l, _, r) = strip(s);
            let n = app.disks.len().max(1);
            v.push((l, Action::SelectDisk((app.disk + n - 1) % n)));
            v.push((r, Action::SelectDisk((app.disk + 1) % n)));
        } else {
            for (i, r) in disk_rows(s, app.disks.len()).into_iter().enumerate() {
                v.push((r, Action::SelectDisk(i)));
            }
        }
        let rows = app.rows();
        for (i, r) in table_rows(s, rows.len()).into_iter().enumerate() {
            v.push((r, Action::SelectRow(i)));
        }
        // La mappa: clic su un segmento = selezione della riga.
        for (i, r) in map_segments(app, s).into_iter().enumerate() {
            v.push((r, Action::SelectRow(i)));
        }
        return v;
    }
    let dl = dialog_layout(s, dialog_rows(app, s));
    match &app.dialog {
        Dialog::New { fmt, .. } | Dialog::Format { fmt, .. } => {
            if matches!(app.dialog, Dialog::New { .. }) {
                v.push((dl.minus, Action::Size(-1)));
                v.push((dl.plus, Action::Size(1)));
                v.push((dl.size_bar, Action::SizeAt(0)));
                v.push((dl.kind, Action::NextKind));
            }
            v.push((dl.format, Action::NextFormat));
            v.push((dl.name, Action::Focus(Field::Name)));
            if *fmt == 1 {
                v.push((dl.pass, Action::Focus(Field::Pass)));
            }
        }
        Dialog::Vol { .. } => {
            v.push((dl.kind, Action::NextProtection));
            v.push((Rect::new(dl.kind.x, dl.size_bar.y, dl.kind.w, dl.kind.h), Action::Focus(Field::Name)));
            v.push((dl.format, Action::Focus(Field::Pass)));
        }
        Dialog::Resize { .. } => {
            v.push((dl.minus, Action::Size(-1)));
            v.push((dl.plus, Action::Size(1)));
            v.push((dl.size_bar, Action::SizeAt(0)));
        }
        Dialog::AddDisk { .. } => v.push((dl.kind, Action::NextFormat)),
        Dialog::Protect { .. } => v.push((dl.kind, Action::NextProtection)),
        Dialog::Cover { act, .. } => {
            v.push((dl.kind, Action::NextProtection));
            v.push((dl.format, Action::Focus(Field::Name)));
            if act.renews() {
                v.push((dl.name, Action::Focus(Field::Pass)));
                v.push((dl.pass, Action::Focus(Field::Again)));
            }
        }
        Dialog::Copies { every, .. } => {
            v.push((dl.kind, Action::NextProtection));
            if *every != crate::pool::Every::Never {
                v.push((dl.format, Action::NextFormat));
            }
        }
        Dialog::Limits { name, .. } => {
            v.push((dl.kind, Action::NextProtection));
            if name != crate::pool::SYSTEM {
                v.push((dl.format, Action::NextFormat));
            }
        }
        _ => {}
    }
    if !matches!(app.dialog, Dialog::Report(_) | Dialog::Secret(_)) {
        v.push((dl.cancel, Action::Cancel));
    }
    v.push((dl.ok, Action::Ok));
    v
}

/// Pulsanti della barra nella vista Pool: torna ai dischi, nuovo volume.
pub fn pool_tools(s: Screen) -> Vec<(Rect, Tool)> {
    let m = metrics(s);
    let h = m.tool_h - 2 * (m.pad / 2).max(3);
    let y = (m.tool_h - h) / 2;
    let gap = (m.pad / 2).max(3);
    let mut x = if m.compact { gap } else { m.side_w + m.pad };
    let mut out = Vec::new();
    for (t, label) in [(Tool::Pool, "Dischi"), (Tool::New, if m.compact { "+" } else { "+ Volume" })] {
        let w = label.chars().count() as i32 * m.font * 11 / 20 + 2 * m.pad;
        out.push((Rect::new(x, y, w, h), t));
        x += w + gap;
    }
    out
}

/// Intestazione del pool: nome, salute, capacità.
pub fn pool_head(s: Screen) -> Rect {
    let a = main_area(s);
    let m = metrics(s);
    Rect::new(a.x + m.pad, a.y, a.w - 2 * m.pad, if m.compact { m.font * 2 + m.pad } else { m.head_h })
}

/// Zona dei volumi (titoli delle colonne e righe).
pub fn pool_table(s: Screen) -> Rect {
    let a = main_area(s);
    let h = pool_head(s);
    let m = metrics(s);
    let top = h.y + h.h + m.pad / 2;
    let bottom = if m.compact { a.y + a.h } else { a.y + a.h - m.detail_h };
    Rect::new(a.x + m.pad, top, a.w - 2 * m.pad, (bottom - top).max(0))
}

pub fn pool_rows(s: Screen, n: usize) -> Vec<Rect> {
    let t = pool_table(s);
    let m = metrics(s);
    let max = ((t.h - m.cols_h) / m.row_h).max(0) as usize;
    (0..n.min(max)).map(|i| Rect::new(t.x, t.y + m.cols_h + i as i32 * m.row_h, t.w, m.row_h)).collect()
}

/// Colonne dei volumi: (titolo, x, larghezza) relative alla tabella.
pub fn pool_columns(s: Screen) -> Vec<(&'static str, i32, i32)> {
    let t = pool_table(s);
    let w = t.w;
    vec![("Volume", 0, w * 34 / 100), ("Protezione", w * 34 / 100, w * 26 / 100), ("Utile", w * 60 / 100, w * 20 / 100), ("Usato", w * 80 / 100, w * 20 / 100)]
}

/// Dettagli del volume scelto.
pub fn pool_details(s: Screen) -> Rect {
    let a = main_area(s);
    let m = metrics(s);
    Rect::new(a.x, a.y + a.h - m.detail_h, a.w, m.detail_h)
}

/// Azione per un clic in (x, y).
pub fn hit(app: &App, s: Screen, x: i32, y: i32) -> Option<Action> {
    let found = regions(app, s).into_iter().rev().find(|(r, _)| inside(*r, x, y))?;
    match found.1 {
        Action::SizeAt(_) => {
            let r = found.0;
            Some(Action::SizeAt(((x - r.x).max(0) as i64 * 1000 / r.w.max(1) as i64) as u32))
        }
        a => Some(a),
    }
}

/// Segmenti della mappa (uno per riga), larghi in proporzione con un minimo visibile.
pub fn map_segments(app: &App, s: Screen) -> Vec<Rect> {
    let Some(d) = app.cur() else { return Vec::new() };
    let pv = d.preview();
    let rows = crate::app::rows(&pv);
    let mp = map(s);
    if rows.is_empty() {
        return Vec::new();
    }
    let total: u64 = rows.iter().map(|r| span(&pv, r)).sum::<u64>().max(1);
    // Minimo leggibile per ogni partizione (le piccole come EFI restano cliccabili e col nome),
    // ma in tutto non oltre il 60% della mappa; lo spazio libero ha un minimo più basso.
    let n = rows.len() as i32;
    let part_min = (mp.w / 10).min(mp.w * 6 / 10 / n).max(6);
    let free_min = (mp.w / 40).max(6);
    let mins: Vec<i32> = rows.iter().map(|r| if matches!(r, crate::app::Row::Part(_)) { part_min } else { free_min }).collect();
    let avail = mp.w - 2 - mins.iter().sum::<i32>();
    let mut x = mp.x + 1;
    let mut out = Vec::new();
    for (i, r) in rows.iter().enumerate() {
        let mut w = mins[i] + (avail.max(0) as u64 * span(&pv, r) / total) as i32;
        if i == rows.len() - 1 {
            w = mp.x + mp.w - 1 - x;
        }
        out.push(Rect::new(x, mp.y + 1, w.max(1), mp.h - 2));
        x += w;
    }
    out
}

pub fn span(v: &crate::ops::View, r: &crate::app::Row) -> u64 {
    match r {
        crate::app::Row::Part(g) => v.part(*g).map(|p| p.sectors()).unwrap_or(0),
        crate::app::Row::Free(a, b) => b + 1 - a,
    }
}
