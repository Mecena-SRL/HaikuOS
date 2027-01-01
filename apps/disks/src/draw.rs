//! Disegno vettoriale dell'app con il trait `Canvas` di `haiku-gui` e i soli token di colore:
//! segue il tema di sistema. Stesse zone di `layout`.
use crate::prelude::*;

use crate::app::{App, Dialog, Field, Mode, Row, Tool, FORMATS};
use crate::pool::{Fit, Health, Protection};
use crate::gpt::{Kind, SECTOR_BYTES};
use crate::layout::{self, Screen};
use crate::ops::{human, View};
use crate::probe::Fs;
use haiku_gui::layout::Rect;
use haiku_gui::palette::Tok;
use haiku_gui::render::Canvas;
use haiku_gui::vfont;

// Ruoli dei colori secondo i temi di sistema: T0 inchiostro scuro, T1 carta chiara,
// T2 accento caldo, T3 accento freddo.
/// Fondo dell'area di lavoro e delle finestre.
const BG: Tok = Tok::T1;
/// Testo sull'area di lavoro.
const INK: Tok = Tok::T0;
/// Barre (strumenti, dispositivi, stato).
const BAR: Tok = Tok::T0;
/// Testo sulle barre.
const BAR_INK: Tok = Tok::T1;
/// Testo secondario, linee, selezione.
const MUTED: Tok = Tok::T3;
const SEL: Tok = Tok::T3;
const SEL_INK: Tok = Tok::T1;

/// Colore di un file system nella mappa e nella lista (come GParted).
pub fn fs_color(fs: &Fs) -> Tok {
    match fs {
        Fs::Kintsugi => Tok::A(9),
        Fs::Fat32 | Fs::Fat => Tok::A(10),
        Fs::ExFat => Tok::A(2),
        Fs::Ntfs => Tok::A(4),
        Fs::Ext => Tok::A(5),
        Fs::Apfs | Fs::HfsPlus => Tok::A(6),
        Fs::Btrfs | Fs::Xfs => Tok::A(5),
        Fs::Swap => Tok::A(3),
        Fs::Unknown => Tok::A(7),
        Fs::Empty => Tok::A(6),
    }
}

/// Testo tagliato alla larghezza `w` (con puntini).
fn fit(s: &str, size: i32, w: i32) -> String {
    if vfont::advance(size, s) <= w {
        return s.to_string();
    }
    let mut t: String = s.to_string();
    while !t.is_empty() && vfont::advance(size, &format!("{t}…")) > w {
        t.pop();
    }
    format!("{t}…")
}

fn text<C: Canvas>(c: &mut C, x: i32, y: i32, size: i32, s: &str, w: i32, t: Tok) -> i32 {
    c.vtext(x, y, size, &fit(s, size, w), t)
}

/// Testo centrato verticalmente in `r`, a partire da `x`.
pub(crate) fn text_in<C: Canvas>(c: &mut C, r: Rect, x: i32, size: i32, s: &str, t: Tok) {
    let y = r.y + (r.h - size) / 2 - size / 10;
    text(c, x, y, size, s, r.x + r.w - x - 2, t);
}

pub(crate) fn centered<C: Canvas>(c: &mut C, r: Rect, size: i32, s: &str, t: Tok) {
    let s = fit(s, size, r.w - 4);
    let w = vfont::advance(size, &s);
    c.vtext(r.x + (r.w - w) / 2, r.y + (r.h - size) / 2 - size / 10, size, &s, t);
}

fn frame<C: Canvas>(c: &mut C, r: Rect, t: Tok, k: i32) {
    c.fill(Rect::new(r.x, r.y, r.w, k), t);
    c.fill(Rect::new(r.x, r.y + r.h - k, r.w, k), t);
    c.fill(Rect::new(r.x, r.y, k, r.h), t);
    c.fill(Rect::new(r.x + r.w - k, r.y, k, r.h), t);
}

pub(crate) fn button<C: Canvas>(c: &mut C, r: Rect, label: &str, size: i32, fill: Tok, fg: Tok) {
    c.rect_rounded(r, (r.h / 4).max(2), fill);
    centered(c, r, size, label, fg);
}

/// Icona del disco su griglia 16×16: SSD (chip), HDD (piatto), USB e SD (spina).
pub(crate) fn disk_icon<C: Canvas>(c: &mut C, cell: Rect, rotational: bool, external: bool) {
    let rects: &[(i32, i32, i32, i32)] = if external {
        &[(5, 1, 6, 4), (6, 2, 1, 2), (9, 2, 1, 2), (3, 5, 10, 10)]
    } else if rotational {
        &[(2, 2, 12, 12), (7, 7, 2, 2), (11, 11, 2, 2)]
    } else {
        &[(2, 4, 12, 8), (3, 2, 1, 2), (6, 2, 1, 2), (9, 2, 1, 2), (12, 2, 1, 2), (3, 12, 1, 2), (6, 12, 1, 2), (9, 12, 1, 2), (12, 12, 1, 2)]
    };
    c.icon_vec(cell, rects, BAR_INK);
    if rotational && !external {
        c.icon_vec(cell, &[(4, 4, 8, 8)], BAR);
        c.icon_vec(cell, &[(7, 7, 2, 2)], BAR_INK);
    }
}

fn row_info(v: &View, r: &Row) -> (String, Option<Fs>, u64, Option<u64>, String) {
    match r {
        Row::Free(a, b) => ("Spazio libero".into(), None, (b + 1 - a) * SECTOR_BYTES, None, String::new()),
        Row::Part(g) => {
            let p = v.part(*g).unwrap();
            let vol = v.vols.get(g);
            let fs = vol.map(|x| x.fs.clone()).unwrap_or(Fs::Unknown);
            let name = if !p.name.is_empty() { p.name.clone() } else if let Some(x) = vol.filter(|x| !x.label.is_empty()) { x.label.clone() } else { "Senza nome".into() };
            (name, Some(fs), p.bytes(), vol.and_then(|x| x.used), p.kind.name().to_string())
        }
    }
}

fn health_color(h: Health) -> Tok {
    match h {
        Health::Online => Tok::A(10),
        Health::Degraded => Tok::A(3),
        Health::Faulted => Tok::A(11),
    }
}

fn health_name(h: Health) -> &'static str {
    match h {
        Health::Online => "In linea",
        Health::Degraded => "Degradato: sostituisci il disco rotto",
        Health::Faulted => "Dati a rischio",
    }
}

/// Vista Pool: dischi del pool a sinistra, volumi con la loro protezione al centro.
fn draw_pool<C: Canvas>(c: &mut C, app: &App, s: Screen) {
    let m = layout::metrics(s);
    let p = &app.pool;
    c.fill(Rect::new(0, 0, s.w, s.h), BG);
    let tb = layout::toolbar(s);
    c.fill(tb, BAR);
    if !m.compact {
        text_in(c, Rect::new(0, tb.y, m.side_w, tb.h), m.pad, m.big, "Pool", Tok::T2);
    }
    for (r, t) in layout::pool_tools(s) {
        let label = if t == Tool::Pool { "Dischi" } else if m.compact { "+" } else { "+ Volume" };
        button(c, r, label, m.font, if t == Tool::New { Tok::A(10) } else { BG }, INK);
    }
    // Dischi del pool.
    if !m.compact {
        let sb = layout::sidebar(s);
        c.fill(sb, BAR);
        text(c, m.pad, sb.y + m.pad / 2, m.small, "DISCHI DEL POOL", sb.w, MUTED);
        for (r, d) in layout::disk_rows(s, p.devs.len()).iter().zip(&p.devs) {
            let ic = Rect::new(r.x + m.pad / 2, r.y + (r.h - m.big) / 2, m.big, m.big);
            disk_icon(c, ic, false, false);
            let tx = ic.x + ic.w + m.pad / 2;
            text(c, tx, r.y + r.h / 2 - m.font - 1, m.font, &d.name, r.x + r.w - tx - 4, if d.failed { Tok::A(11) } else { BAR_INK });
            let sub = format!("{} · {}", human(d.bytes), if d.leaving { "sta uscendo" } else if d.failed { "guasto" } else if d.fast { "memoria veloce" } else if d.spare { "di scorta" } else if d.rebuilding { "si ricostruisce" } else { "sano" });
            text(c, tx, r.y + r.h / 2 + 2, m.small, &sub, r.x + r.w - tx - 4, if d.failed { Tok::A(11) } else { BAR_INK });
        }
    }
    // Intestazione.
    let h = layout::pool_head(s);
    let hl = p.health();
    if p.devs.is_empty() {
        centered(c, layout::main_area(s), m.big, "Nessun pool Kintsugi", INK);
    } else {
        let y = h.y + m.pad / 2;
        text(c, h.x, y, m.big, "Pool Kintsugi", h.w / 2, INK);
        let dot = Rect::new(h.x, y + m.big + m.pad / 2, m.font, m.font);
        c.rect_rounded(dot, m.font / 2, health_color(hl));
        let line = format!("{} · {} {} su {} · {} grezzi", health_name(hl), p.working(), if p.working() == 1 { "disco" } else { "dischi" }, p.members().count(), human(p.raw()));
        text(c, dot.x + dot.w + m.pad / 2, y + m.big + m.pad / 2, m.font, &line, h.w - m.font - m.pad, INK);
    }
    // Volumi.
    let t = layout::pool_table(s);
    for (title, x, w) in layout::pool_columns(s) {
        text(c, t.x + x, t.y + (m.cols_h - m.small) / 2, m.small, title, w, MUTED);
    }
    let cols = layout::pool_columns(s);
    for (i, (rr, v)) in layout::pool_rows(s, p.vols.len()).into_iter().zip(&p.vols).enumerate() {
        if i == app.vol {
            c.rect_rounded(rr, 4, SEL);
        } else if i % 2 == 1 {
            c.fill(Rect::new(rr.x, rr.y + rr.h - 1, rr.w, 1), MUTED);
        }
        let fg = if i == app.vol { SEL_INK } else { INK };
        let warn = v.protection.tolerates() == 0;
        let vals = [v.name.clone(), v.protection.name(), human(p.usable(v.protection)), if v.locked { "Bloccato".into() } else { v.used.map(human).unwrap_or_else(|| "—".into()) }];
        for (k, (_, x, w)) in cols.iter().enumerate() {
            let col = if k == 1 && warn && i != app.vol { Tok::A(11) } else { fg };
            text_in(c, Rect::new(rr.x + x, rr.y, *w - 6, rr.h), rr.x + x, m.font, &vals[k], col);
        }
    }
    if p.vols.is_empty() && !p.devs.is_empty() {
        centered(c, Rect::new(t.x, t.y + m.cols_h, t.w, m.row_h * 2), m.font, "Nessun volume: creane uno con + Volume", MUTED);
    }
    // Dettagli.
    if !m.compact {
        let dt = layout::pool_details(s);
        c.fill(Rect::new(dt.x, dt.y, dt.w, 2), MUTED);
        let x = dt.x + m.pad;
        let mut y = dt.y + m.pad / 2;
        if let Some(v) = p.vols.get(app.vol) {
            text(c, x, y, m.big, &v.name, dt.w - 2 * m.pad, INK);
            y += m.big + m.pad / 2;
            for l in [v.protection.explain(p.working()), format!("Spazio utile circa {} · usato {}", human(p.usable(v.protection)), v.used.map(human).unwrap_or_else(|| "non noto".into()))].into_iter().chain(v.seal.text()) {
                text(c, x, y, m.font, &l, dt.w - 2 * m.pad, INK);
                y += m.font + m.pad / 2;
            }
        }
        let risk = p.at_risk();
        if !risk.is_empty() {
            let l = format!("Senza protezione: {}. Un disco rotto li fa perdere.", risk.join(", "));
            text(c, x, dt.y + dt.h - m.font - m.pad, m.font, &l, dt.w - 2 * m.pad, Tok::A(11));
        }
    }
    // Stato.
    let st = layout::status(s);
    c.fill(st, BAR);
    let (msg, err) = app.status.clone().unwrap_or_else(|| ("Scegli un volume o creane uno nuovo".to_string(), false));
    text_in(c, st, st.x + m.pad, m.small, &msg, if err { Tok::A(11) } else { BAR_INK });
    if app.dialog != Dialog::None {
        dialog(c, app, s);
    }
}

pub fn draw<C: Canvas>(c: &mut C, app: &App, s: Screen) {
    if app.mode == Mode::Pool {
        return draw_pool(c, app, s);
    }
    let m = layout::metrics(s);
    c.fill(Rect::new(0, 0, s.w, s.h), BG);
    // Barra degli strumenti.
    let tb = layout::toolbar(s);
    c.fill(tb, BAR);
    if !m.compact {
        text_in(c, Rect::new(0, tb.y, m.side_w, tb.h), m.pad, m.big, "Dischi", Tok::T2);
    }
    let pending = app.cur().map(|d| d.ops.len()).unwrap_or(0);
    for (r, t) in layout::tools(s) {
        let label = if t == Tool::Apply && pending > 0 { format!("{} ({})", t.label(m.compact), pending) } else { t.label(m.compact).to_string() };
        let (fill, fg) = match t {
            Tool::Apply if pending > 0 => (Tok::A(10), INK),
            Tool::Init => (BG, Tok::A(11)),
            _ => (BG, INK),
        };
        button(c, r, &label, m.font, fill, fg);
    }
    // Dispositivi.
    if m.compact {
        let (l, mid, r) = layout::strip(s);
        c.fill(Rect::new(0, l.y, s.w, l.h), BAR);
        c.fill(Rect::new(0, l.y, s.w, 1), MUTED);
        centered(c, l, m.font, "<", BAR_INK);
        centered(c, r, m.font, ">", BAR_INK);
        if let Some(d) = app.cur() {
            let t = format!("{} · {} · {}", d.info.model, human(d.bytes()), d.info.bus.name());
            centered(c, mid, m.font, &t, BAR_INK);
        }
    } else {
        let sb = layout::sidebar(s);
        c.fill(sb, BAR);
        let rows = layout::disk_rows(s, app.disks.len());
        text(c, m.pad, sb.y + m.pad / 2, m.small, "DISPOSITIVI", sb.w, MUTED);
        for (i, (r, d)) in rows.iter().zip(&app.disks).enumerate() {
            if i == app.disk {
                c.rect_rounded(*r, 6, MUTED);
            }
            let ic = Rect::new(r.x + m.pad / 2, r.y + (r.h - m.big) / 2, m.big, m.big);
            disk_icon(c, ic, d.rotational(), d.info.bus.external());
            let tx = ic.x + ic.w + m.pad / 2;
            text(c, tx, r.y + r.h / 2 - m.font - 1, m.font, &d.info.model, r.x + r.w - tx - 4, BAR_INK);
            let sub = format!("{} · {}{}", human(d.bytes()), d.info.bus.name(), if d.ops.is_empty() { String::new() } else { format!(" · {} in coda", d.ops.len()) });
            text(c, tx, r.y + r.h / 2 + 2, m.small, &sub, r.x + r.w - tx - 4, BAR_INK);
        }
    }
    let Some(d) = app.cur() else {
        centered(c, layout::main_area(s), m.big, "Nessun disco", INK);
        return;
    };
    let pv = d.preview();
    // Intestazione del disco.
    if !m.compact {
        let h = layout::header(s);
        text(c, h.x, h.y + m.pad / 2, m.big, &d.info.model, h.w, INK);
        let table = match (&d.view.table, d.health) {
            _ if d.dead => "non risponde più".to_string(),
            _ if d.boot => "disco di avvio del sistema: in sola lettura".to_string(),
            (None, _) if d.view.busy => "in uso per intero dal pool di sistema".to_string(),
            (None, _) => "nessuna tabella delle partizioni".to_string(),
            (Some(_), Some(hh)) if hh.ok() => "GPT integra".to_string(),
            (Some(_), _) => "GPT danneggiata: usa Primo soccorso".to_string(),
        };
        let kind = if d.info.bus.external() { "esterno" } else if d.rotational() { "disco rotante (HDD)" } else { "SSD" };
        let line = format!("{} · {} · {} · {}", human(d.bytes()), d.info.bus.name(), kind, table);
        let sick = d.smart.as_ref().map(crate::smart::verdict).filter(|v| v.0 > crate::smart::Level::Good);
        let line = sick.map_or(line.clone(), |v| format!("{line} · {}", v.1));
        let bad = d.dead || sick.is_some() || d.health.map(|h| !h.ok()).unwrap_or(d.view.table.is_none() && !d.view.busy);
        text(c, h.x, h.y + m.pad / 2 + m.big + m.pad / 2, m.font, &line, h.w, if bad { Tok::A(11) } else { INK });
    }
    // Mappa delle partizioni.
    let mp = layout::map(s);
    c.fill(mp, BG);
    let rows = crate::app::rows(&pv);
    if rows.is_empty() {
        let t = if d.dead { "Non risponde più" } else if d.boot { "Disco di avvio di HaikuOS" } else if pv.busy { "Pool di sistema Kintsugi (disco intero)" } else if pv.table.is_none() { "Disco non inizializzato" } else { "Vuoto" };
        if pv.busy {
            c.fill(mp, Tok::A(9));
        }
        centered(c, mp, m.font, t, INK);
    }
    for (i, (seg, r)) in layout::map_segments(app, s).into_iter().zip(&rows).enumerate() {
        let (name, fs, bytes, used, _) = row_info(&pv, r);
        let col = fs.as_ref().map(fs_color).unwrap_or(BG);
        c.fill(seg, col);
        // Parte occupata più scura in basso, come GParted.
        if let Some(u) = used.filter(|u| *u > 0) {
            let w = (seg.w as u64 * u.min(bytes) / bytes.max(1)) as i32;
            c.fill(Rect::new(seg.x, seg.y + seg.h * 3 / 4, w.max(1), seg.h / 4), INK);
        }
        c.fill(Rect::new(seg.x + seg.w - 1, seg.y, 1, seg.h), INK);
        if i == app.row {
            frame(c, seg, Tok::T2, if m.compact { 2 } else { 4 });
        }
        if seg.w > m.font * 4 {
            let fg = INK;
            let size = if m.compact { m.small } else { m.font };
            text(c, seg.x + 6, seg.y + 4, size, &name, seg.w - 10, fg);
            if !m.compact {
                text(c, seg.x + 6, seg.y + 8 + size, m.small, &human(bytes), seg.w - 10, fg);
            }
        }
    }
    // Lista.
    let t = layout::table(s);
    let cols = layout::columns(s);
    for (title, x, w) in &cols {
        text(c, t.x + x, t.y + (m.cols_h - m.small) / 2, m.small, title, *w, MUTED);
    }
    let changed = |r: &Row| match r {
        Row::Part(g) => d.view.part(*g) != pv.part(*g) || d.view.vols.get(g) != pv.vols.get(g),
        Row::Free(..) => false,
    };
    for (i, rr) in layout::table_rows(s, rows.len()).into_iter().enumerate() {
        let r = &rows[i];
        if i == app.row {
            c.rect_rounded(rr, 4, SEL);
        } else if i % 2 == 1 {
            c.fill(Rect::new(rr.x, rr.y + rr.h - 1, rr.w, 1), MUTED);
        }
        let (name, fs, bytes, used, kind) = row_info(&pv, r);
        let sw = (m.row_h / 2).max(8);
        c.rect_rounded(Rect::new(rr.x + 6, rr.y + (rr.h - sw) / 2, sw, sw), 3, fs.as_ref().map(fs_color).unwrap_or(BG));
        let star = if changed(r) { " *" } else { "" };
        let vals = [
            format!("{name}{star}"),
            fs.as_ref().map(|f| f.name().to_string()).unwrap_or_else(|| "—".into()),
            human(bytes),
            used.map(human).unwrap_or_else(|| "—".into()),
            kind,
        ];
        for (k, (_, x, w)) in cols.iter().enumerate() {
            text_in(c, Rect::new(rr.x + x, rr.y, *w - 6, rr.h), rr.x + x, m.font, &vals[k], if i == app.row { SEL_INK } else { INK });
        }
    }
    // Dettagli e coda.
    if !m.compact {
        let dt = layout::details(s);
        c.fill(Rect::new(dt.x, dt.y, dt.w, 2), MUTED);
        let half = dt.w * 55 / 100;
        let x = dt.x + m.pad;
        let mut y = dt.y + m.pad / 2;
        if let Some(r) = app.selected() {
            let (name, fs, bytes, used, kind) = row_info(&pv, &r);
            text(c, x, y, m.big, &name, half - m.pad, INK);
            y += m.big + m.pad / 2;
            let mut lines = vec![match &fs {
                Some(f) => format!("{} · {} · {}", f.name(), human(bytes), kind),
                None => format!("Spazio non allocato · {}", human(bytes)),
            }];
            if let Row::Part(g) = r {
                let p = pv.part(g).unwrap();
                lines.push(format!("Settori {}–{} · GUID {}", p.first, p.last, p.guid.text()));
                if pv.protected.contains(&g) {
                    lines.push("Partizione di sistema: protetta".into());
                }
                if let Some(pool) = pv.vols.get(&g).and_then(|v| v.pool.clone()) {
                    lines.push(format!(
                        "Pool Kintsugi: {} dataset ({}), {} cifrati, {} {}, {}",
                        pool.datasets.len(),
                        pool.datasets.join(", "),
                        pool.encrypted,
                        pool.devices,
                        if pool.devices == 1 { "disco" } else { "dischi" },
                        if pool.healthy { "integro" } else { "da verificare" }
                    ));
                }
            }
            if let Some(u) = used {
                let bar = Rect::new(x, y, half - 2 * m.pad, m.small);
                c.rect_rounded(bar, 4, MUTED);
                let w = (bar.w as u64 * u.min(bytes) / bytes.max(1)) as i32;
                c.rect_rounded(Rect::new(bar.x, bar.y, w.max(4), bar.h), 4, fs.as_ref().map(fs_color).unwrap_or(INK));
                y += m.small + m.pad / 2;
                lines.insert(0, format!("Occupato {} su {} ({}%)", human(u), human(bytes), u * 100 / bytes.max(1)));
            }
            for l in lines {
                text(c, x, y, m.small, &l, half - 2 * m.pad, INK);
                y += m.small + 6;
            }
        }
        let qx = dt.x + half;
        c.fill(Rect::new(qx - m.pad / 2, dt.y + m.pad / 2, 2, dt.h - m.pad), MUTED);
        text(c, qx + m.pad / 2, dt.y + m.pad / 2, m.font, &format!("Operazioni in coda ({})", d.ops.len()), dt.w - half - m.pad, INK);
        let mut v = d.view.clone();
        let mut y = dt.y + m.pad + m.font + 4;
        if d.ops.is_empty() {
            text(c, qx + m.pad / 2, y, m.small, "Nessuna. Le modifiche si vedono in anteprima e partono con Applica.", dt.w - half - 2 * m.pad, MUTED);
        }
        for (i, op) in d.ops.iter().enumerate() {
            if y + m.small > dt.y + dt.h - 4 {
                break;
            }
            text(c, qx + m.pad / 2, y, m.small, &format!("{}. {}", i + 1, op.describe(&v)), dt.w - half - 2 * m.pad, INK);
            v = crate::ops::step(&v, op).unwrap_or(v);
            y += m.small + 6;
        }
    }
    // Stato.
    let st = layout::status(s);
    c.fill(st, BAR);
    let (msg, err) = app.status.clone().unwrap_or_else(|| {
        let r = app.selected().map(|r| row_info(&pv, &r));
        let t = match r {
            Some((n, f, b, _, _)) if m.compact => format!("{n} · {} · {}", f.map(|f| f.name()).unwrap_or("libero"), human(b)),
            _ => "Seleziona un disco e una partizione".to_string(),
        };
        (t, false)
    });
    text_in(c, st, st.x + m.pad, m.small, &msg, if err { Tok::A(11) } else { BAR_INK });
    if app.dialog != Dialog::None {
        dialog(c, app, s);
    }
}

fn field<C: Canvas>(c: &mut C, r: Rect, size: i32, label: &str, value: &str, focus: bool, secret: bool) {
    let shown: String = if secret { "•".repeat(value.chars().count()) } else { value.to_string() };
    c.rect_rounded(r, 4, BG);
    frame(c, r, MUTED, 1);
    if focus {
        frame(c, r, INK, 2);
    }
    let _ = label;
    text_in(c, r, r.x + 8, size, &format!("{shown}{}", if focus { "|" } else { "" }), INK);
}

fn dialog<C: Canvas>(c: &mut C, app: &App, s: Screen) {
    let m = layout::metrics(s);
    // Velo semitrasparente sullo sfondo.
    for y in 0..s.h {
        for x in 0..s.w {
            c.blend(x, y, 150, Tok::T0);
        }
    }
    let rows = layout::dialog_rows(app, s);
    let d = layout::dialog(s, rows);
    c.rect_rounded(d, 10, BG);
    frame(c, d, MUTED, 1);
    let dl = layout::dialog_layout(s, rows);
    let lab_x = d.x + m.pad;
    let lab_w = dl.minus.x - lab_x - 4;
    let label = |c: &mut C, r: Rect, t: &str| text_in(c, Rect::new(lab_x, r.y, lab_w, r.h), lab_x, m.font, t, MUTED);
    let pv = app.cur().map(|d| d.preview());
    let size_row = |c: &mut C, sectors: u64, min: u64, max: u64| {
        label(c, dl.size_bar, "Dimensione");
        button(c, dl.minus, "−", m.font, INK, BG);
        button(c, dl.plus, "+", m.font, INK, BG);
        let b = dl.size_bar;
        c.rect_rounded(b, 4, BG);
        frame(c, b, MUTED, 1);
        let w = (b.w as u64 * sectors / max.max(1)) as i32;
        c.rect_rounded(Rect::new(b.x, b.y, w.max(6), b.h), 4, Tok::A(9));
        if min > 0 && min < max {
            let mx = b.x + (b.w as u64 * min / max) as i32;
            c.fill(Rect::new(mx, b.y - 3, 2, b.h + 6), Tok::A(11));
        }
        centered(c, b, m.font, &format!("{} di {}", human(sectors * SECTOR_BYTES), human(max * SECTOR_BYTES)), INK);
    };
    let (title, ok) = match &app.dialog {
        Dialog::New { sectors, max, kind, fmt, name, pass, focus, .. } => {
            size_row(c, *sectors, 0, *max);
            label(c, dl.kind, "Tipo");
            button(c, dl.kind, Kind::CHOICES[*kind].name(), m.font, INK, BG);
            label(c, dl.format, "Formato");
            button(c, dl.format, FORMATS[*fmt], m.font, INK, BG);
            label(c, dl.name, "Nome");
            field(c, dl.name, m.font, "Nome", name, *focus == Field::Name, false);
            if *fmt == 1 {
                label(c, dl.pass, "Passphrase");
                field(c, dl.pass, m.font, "Passphrase", pass, *focus == Field::Pass, true);
            }
            ("Nuova partizione", "Aggiungi")
        }
        Dialog::Resize { guid, sectors, min, max } => {
            size_row(c, *sectors, *min, *max);
            let n = pv.as_ref().and_then(|v| v.part(*guid)).map(|p| p.name.clone()).unwrap_or_default();
            let note = format!("Minimo {} (spazio occupato più margine). Kintsugi si ridimensiona a caldo.", human(min * SECTOR_BYTES));
            text(c, dl.kind.x - lab_w, dl.kind.y, m.small, &note, d.w - 2 * m.pad, MUTED);
            let _ = n;
            ("Ridimensiona partizione", "Ridimensiona")
        }
        Dialog::Format { fmt, name, pass, focus, .. } => {
            label(c, dl.format, "Formato");
            button(c, dl.format, FORMATS[*fmt], m.font, INK, BG);
            label(c, dl.name, "Nome");
            field(c, dl.name, m.font, "Nome", name, *focus == Field::Name, false);
            if *fmt == 1 {
                label(c, dl.pass, "Passphrase");
                field(c, dl.pass, m.font, "Passphrase", pass, *focus == Field::Pass, true);
            }
            text(c, dl.body.x, dl.minus.y, m.small, "Tutti i dati della partizione andranno persi.", dl.body.w, Tok::A(11));
            ("Formatta partizione", "Formatta")
        }
        Dialog::Vol { name, prot, pass, focus } => {
            let nm = Rect::new(dl.kind.x, dl.size_bar.y, dl.kind.w, dl.kind.h);
            label(c, nm, "Nome");
            field(c, nm, m.font, "Nome", name, *focus == Field::Name, false);
            label(c, dl.kind, "Protezione");
            label(c, dl.format, "Cifratura");
            field(c, dl.format, m.font, "Passphrase (vuota: nessuna)", pass, *focus == Field::Pass, true);
            let pr = Protection::ALL[*prot];
            button(c, dl.kind, &pr.name(), m.font, INK, BG);
            let n = app.pool.working();
            let bad = pr.fit(n) == Fit::Impossible;
            text(c, dl.body.x, dl.name.y, m.small, &pr.explain(n), dl.body.w, if bad { Tok::A(11) } else { INK });
            let note = format!("Spazio utile circa {} su {} grezzi", human(app.pool.usable(pr)), human(app.pool.raw()));
            text(c, dl.body.x, dl.pass.y, m.small, &note, dl.body.w, MUTED);
            ("Nuovo volume", "Crea")
        }
        Dialog::Unlock { name, pass } => {
            label(c, dl.kind, "Passphrase");
            field(c, dl.kind, m.font, "Passphrase", pass, true, true);
            text(c, dl.body.x, dl.format.y, m.small, &format!("«{name}» è cifrato: serve la passphrase."), dl.body.w, MUTED);
            ("Sblocca volume", "Sblocca")
        }
        Dialog::ConfirmApply => {
            let mut y = dl.body.y;
            if let Some(d) = app.cur() {
                let mut v = d.view.clone();
                for (i, op) in d.ops.iter().enumerate() {
                    if y + m.small > dl.ok.y - m.pad {
                        break;
                    }
                    text(c, dl.body.x, y, m.small, &format!("{}. {}", i + 1, op.describe(&v)), dl.body.w, INK);
                    v = crate::ops::step(&v, op).unwrap_or(v);
                    y += m.small + 6;
                }
            }
            text(c, dl.body.x, dl.ok.y - m.small - m.pad / 2, m.small, "Le operazioni partono nell'ordine mostrato.", dl.body.w, MUTED);
            ("Applicare le operazioni?", "Applica")
        }
        Dialog::AddDisk { choices, pick, replace, .. } => {
            label(c, dl.kind, "Partizione");
            button(c, dl.kind, choices.get(*pick).map(|x| x.2.as_str()).unwrap_or("—"), m.font, INK, BG);
            text(c, dl.body.x, dl.format.y, m.small, "Entra nel pool di sistema a caldo: lo spazio cresce subito.", dl.body.w, INK);
            text(c, dl.body.x, dl.name.y, m.small, "La partizione diventa di tipo Kintsugi e resta protetta finché è nel pool.", dl.body.w, MUTED);
            if replace.is_some() { ("Sostituire il disco che manca?", "Sostituisci") } else { ("Aggiungere al pool?", "Aggiungi") }
        }
        Dialog::Protect { name, prot } => {
            let pr = Protection::ALL[*prot];
            label(c, dl.kind, "Protezione");
            button(c, dl.kind, &pr.name(), m.font, INK, BG);
            text(c, dl.body.x, dl.format.y, m.small, &pr.explain(app.pool.working()), dl.body.w, INK);
            text(c, dl.body.x, dl.name.y, m.small, &format!("Vale per tutto «{name}», file già scritti compresi."), dl.body.w, MUTED);
            ("Cambiare la protezione?", "Cambia")
        }
        Dialog::Limits { name, quota, reserve } => {
            let v = |b: u64| if b == 0 { String::from("Nessuno") } else { human(b) };
            label(c, dl.kind, "Garantito");
            button(c, dl.kind, &v(*reserve), m.font, INK, BG);
            if name != crate::pool::SYSTEM {
                label(c, dl.format, "Limite");
                button(c, dl.format, &v(*quota), m.font, INK, BG);
            }
            ("Spazio del volume", "Cambia")
        }
        Dialog::Names { name, on } => {
            text(c, dl.body.x, dl.body.y, m.font, &format!("Volume «{name}»"), dl.body.w, INK);
            text(c, dl.body.x, dl.body.y + m.font + m.pad, m.small, if *on { "«Foto» e «foto» diventano lo stesso nome, come su Windows e Mac." } else { "«Foto» e «foto» tornano a essere due nomi diversi." }, dl.body.w, INK);
            text(c, dl.body.x, dl.body.y + m.font + m.pad + m.small * 3 / 2, m.small, "Vale anche per i file già scritti, che restano scritti come sono.", dl.body.w, MUTED);
            if *on { ("Ignorare le maiuscole?", "Ignora") } else { ("Distinguere le maiuscole?", "Distingui") }
        }
        Dialog::Copies { name, every, hold } => {
            label(c, dl.kind, "Copie");
            button(c, dl.kind, every.name(), m.font, INK, BG);
            if *every != crate::pool::Every::Never {
                label(c, dl.format, "Bloccate");
                button(c, dl.format, &if *hold == 0 { String::from("No") } else { format!("{hold} giorni") }, m.font, INK, BG);
            }
            text(c, dl.body.x, dl.name.y, m.small, &format!("Volume «{name}». {}", every.explain()), dl.body.w, MUTED);
            ("Copie automatiche", "Cambia")
        }
        Dialog::Cover { act, now, new, again, focus } => {
            label(c, dl.kind, "Cosa");
            button(c, dl.kind, act.name(), m.font, INK, BG);
            if *act != crate::pool::Cover::Encrypt {
                label(c, dl.format, "Adesso");
                field(c, dl.format, m.font, "Password di adesso", now, *focus == Field::Name, true);
            }
            if act.renews() {
                label(c, dl.name, "Nuova");
                field(c, dl.name, m.font, "Password nuova", new, *focus == Field::Pass, true);
                label(c, dl.pass, "Ripeti");
                field(c, dl.pass, m.font, "Ripeti la password", again, *focus == Field::Again, true);
            }
            ("Cifratura dei dischi", "Vai")
        }
        Dialog::Secret(k) => {
            text(c, dl.body.x, dl.body.y, m.font, k, dl.body.w, INK);
            text(c, dl.body.x, dl.body.y + m.font + m.pad, m.small, "Scrivila su carta: apre i dischi se dimentichi la password.", dl.body.w, MUTED);
            ("Chiave di recupero", "Fine")
        }
        Dialog::RemoveDev(n) => {
            let name = app.pool.devs.get(*n).map(|d| d.name.clone()).unwrap_or_default();
            text(c, dl.body.x, dl.body.y, m.font, &format!("Togliere «{name}» dal pool?"), dl.body.w, INK);
            text(c, dl.body.x, dl.body.y + m.font + m.pad, m.small, if app.pool.devs.get(*n).is_some_and(|d| d.failed) { "I suoi dati si ricostruiscono prima sugli altri; può volerci un po'." } else { "I suoi dati passano prima sugli altri dischi; può volerci un po'." }, dl.body.w, MUTED);
            ("Togli dal pool", "Togli")
        }
        Dialog::ConfirmInit => {
            text(c, dl.body.x, dl.body.y, m.font, "Il disco riceverà una tabella GPT vuota.", dl.body.w, INK);
            text(c, dl.body.x, dl.body.y + m.font + m.pad, m.font, "Tutte le partizioni andranno perse.", dl.body.w, Tok::A(11));
            ("Inizializzare il disco?", "Inizializza")
        }
        Dialog::Report(lines) | Dialog::Repair(lines, _) => {
            let mut y = dl.body.y;
            for l in lines.iter().skip(1) {
                if y + m.small > dl.ok.y - 4 {
                    break;
                }
                text(c, dl.body.x, y, m.small, l, dl.body.w, INK);
                y += m.small + 6;
            }
            ("Primo soccorso", if matches!(app.dialog, Dialog::Repair(..)) { "Ripara" } else { "Fine" })
        }
        Dialog::None => return,
    };
    text(c, dl.title.x, dl.title.y, m.big, title, dl.title.w, INK);
    if !matches!(app.dialog, Dialog::Report(_) | Dialog::Secret(_)) {
        button(c, dl.cancel, "Annulla", m.font, INK, BG);
    }
    let danger = matches!(app.dialog, Dialog::ConfirmInit | Dialog::Format { .. });
    button(c, dl.ok, ok, m.font, if danger { Tok::A(11) } else { Tok::A(10) }, INK);
}
