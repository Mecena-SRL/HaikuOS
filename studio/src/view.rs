//! Schermo di gioco: mappa dall'alto o in finto 3D (Mode 7), personaggi, dialoghi, scelte,
//! menu, negozio, battaglia, finale e game over, dissolvenze e scosse. Legge `Play`, non lo cambia.

use crate::art::{self, Cam7};
use crate::battle::{Battle, Phase};
use crate::model::{Dir, MapKind, ThingKind, View};
use crate::play::{Mode, Page, Play, STEP};
use crate::style::{self, Theme};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_engine::raster::Surface;

/// Misure e tema dell'interfaccia: unità, corpo del testo, interlinea.
#[derive(Clone, Copy)]
struct Ui {
    t: &'static Theme,
    u: i32,
    size: i32,
    lh: i32,
    /// Margine dai bordi dello schermo.
    gap: i32,
}

/// Interfaccia per lo stile del gioco: nel vettoriale tutto scala con l'altezza, nei retro il
/// corpo è quello del tema (in pixel interni), così il testo resta leggibile anche a 160×144.
fn ui(g: &Play, h: i32) -> Ui {
    let t = style::theme(g.proj.game.style);
    if t.font > 0 {
        let size = t.font;
        let u = (size * 3 / 5).max(4);
        Ui { t, u, size, lh: size + size / 4 + 1, gap: u / 2 }
    } else {
        let u = (h / 30).max(8);
        let size = u * 3 / 2;
        Ui { t, u, size, lh: size * 3 / 2, gap: u }
    }
}

/// Lato della tile: circa 12 righe di mappa sullo schermo.
pub fn tile_size(h: i32) -> i32 {
    (h / 12).max(16)
}

/// Lato della tile nello stile del gioco (16 px interni nelle console, come le tile d'epoca).
fn tile_of(g: &Play, h: i32) -> i32 {
    match style::theme(g.proj.game.style).tile {
        0 => tile_size(h),
        t => t,
    }
}

/// Disegna il fotogramma corrente. Negli stili retro disegna nel buffer piccolo del gioco
/// (allocato una volta in `Play::screen`) e poi lo ingrandisce a pixel interi.
pub fn draw<S: Surface>(s: &mut S, g: &Play, w: i32, h: i32) {
    if let Some((lw, lh)) = style::res(g.proj.game.style, w, h) {
        if let Ok(mut scr) = g.screen.try_borrow_mut() {
            frame(&mut scr.begin(g.proj.game.style, lw, lh), g, lw, lh);
            scr.present(s, w, h);
            return;
        }
    }
    frame(s, g, w, h);
}

fn frame<S: Surface>(s: &mut S, g: &Play, w: i32, h: i32) {
    match &g.mode {
        Mode::Battle(b) => battle(s, g, b, w, h),
        Mode::Mon(m) if matches!(**m, crate::monster::Screen::Duel(_)) => {
            if let crate::monster::Screen::Duel(d) = &**m {
                crate::monview::duel(s, g, d, w, h);
            }
        }
        Mode::Race(r) => crate::racedraw::draw(s, g, r, w, h),
        Mode::Won => ending(s, g, w, h, true),
        Mode::Lost => ending(s, g, w, h, false),
        Mode::Sim(sim) => crate::simview::draw(s, &g.proj, sim, w, h, g.frame),
        _ => {
            if g.view() == View::Mode7 {
                world7(s, g, w, h);
            } else if g.view() == View::Iso {
                crate::iso::world(s, g, w, h);
            } else {
                world(s, g, w, h);
            }
            overlay(s, g, w, h);
            crate::monview::overlay(s, g, w, h);
        }
    }
    if g.fade > 0 {
        dark(s, w, h, g.fade);
    }
}

fn dark<S: Surface>(s: &mut S, w: i32, h: i32, a: u8) {
    for y in 0..h {
        for x in 0..w {
            s.blend(x, y, 0, a);
        }
    }
}

/// Scossa: piccolo spostamento che alterna i lati.
fn shake(g: &Play, ts: i32) -> (i32, i32) {
    if g.shake == 0 {
        return (0, 0);
    }
    let k = ts / 8;
    let f = (g.frame / 2 % 4) as i32;
    ((f % 2 * 2 - 1) * k, (f / 2 * 2 - 1) * k / 2)
}

/// Centro della camera in pixel di mappa: il giocatore o la cella fissata da `cam`.
fn focus(g: &Play, ts: i32) -> (i32, i32) {
    match g.cam {
        Some((x, y)) => (x as i32 * ts + ts / 2, y as i32 * ts + ts / 2),
        None => {
            let (x, y) = g.player_px(ts);
            (x + ts / 2, y + ts / 2)
        }
    }
}

/// Passo alternato per l'animazione della camminata.
fn walking(step: u8) -> bool {
    step > 0 && step <= STEP / 2
}

/// Aspetto del giocatore: il primo del gruppo.
fn hero_look(g: &Play) -> &str {
    g.party.first().map(|h| h.look.as_str()).unwrap_or("eroe")
}

fn world<S: Surface>(s: &mut S, g: &Play, w: i32, h: i32) {
    let ts = tile_of(g, h);
    let m = g.cur_map();
    let (mw, mh) = (m.w as i32 * ts, m.h as i32 * ts);
    let (fx, fy) = focus(g, ts);
    // Camera ritagliata ai bordi; mappa piccola = centrata.
    let cx = if mw <= w { (mw - w) / 2 } else { (fx - w / 2).clamp(0, mw - w) };
    let cy = if mh <= h { (mh - h) / 2 } else { (fy - h / 2).clamp(0, mh - h) };
    let (sx, sy) = shake(g, ts);
    let (ox, oy) = (-cx + sx, -cy + sy);
    s.fill_rect(0, 0, w, h, 0x0B0D14);
    art::map_tiles(s, &g.proj, m, ox, oy, ts, g.frame);
    // Personaggi e oggetti dall'alto in basso, così chi è davanti copre chi è dietro.
    let mut order: Vec<(i32, Option<usize>)> = Vec::with_capacity(m.things.len() + 1);
    for i in 0..m.things.len() {
        if g.visible(g.map, i) && !matches!(m.things[i].kind, ThingKind::Door { .. } | ThingKind::Trigger { .. }) {
            order.push((g.thing_px(i, ts).1, Some(i)));
        }
    }
    order.push((g.player_px(ts).1, None));
    order.sort_by_key(|o| o.0);
    for (_, who) in order {
        match who {
            None => {
                let (x, y) = g.player_px(ts);
                art::figure(s, &g.proj, hero_look(g), g.me.dir, walking(g.me.step), ox + x + ts / 2, oy + y + ts, ts);
            }
            Some(i) => {
                let (x, y) = g.thing_px(i, ts);
                let (x, y) = (ox + x, oy + y);
                if x + ts < 0 || y + ts < 0 || x > w || y > h + ts {
                    continue;
                }
                let e = &g.ents[g.map][i];
                match &m.things[i].kind {
                    ThingKind::Npc { look, .. } => art::figure(s, &g.proj, look, e.dir, walking(e.step), x + ts / 2, y + ts, ts),
                    ThingKind::Chest { .. } => art::chest(s, x, y, ts, g.opened(g.map, i)),
                    ThingKind::Sign { .. } => art::sign(s, x, y, ts),
                    _ => {}
                }
            }
        }
    }
    // Livello sopra: tetti, chiome e archi coprono i personaggi.
    art::map_over(s, &g.proj, m, ox, oy, ts, g.frame);
}

fn world7<S: Surface>(s: &mut S, g: &Play, w: i32, h: i32) {
    let m = g.cur_map();
    let ts = 64;
    let (fx, fy) = focus(g, ts);
    let cam = Cam7::follow(fx as f32 / ts as f32, fy as f32 / ts as f32);
    art::mode7(s, &g.proj, m, &cam, g.frame);
    art::mode7_billboards(s, &g.proj, m, &cam, g.frame);
    let mut figs: Vec<(i32, i32, f32, Option<usize>)> = Vec::new();
    let mut put = |px: i32, py: i32, who: Option<usize>| {
        let (wx, wy) = (px as f32 / ts as f32 + 0.5, py as f32 / ts as f32 + 0.9);
        if let Some((x, y, k)) = art::project(&cam, w, h, wx, wy) {
            figs.push((x, y, k, who));
        }
    };
    for i in 0..m.things.len() {
        if g.visible(g.map, i) && matches!(m.things[i].kind, ThingKind::Npc { .. }) {
            let (x, y) = g.thing_px(i, ts);
            put(x, y, Some(i));
        }
    }
    let (x, y) = g.player_px(ts);
    put(x, y, None);
    figs.sort_by_key(|f| f.1);
    for (x, y, k, who) in figs {
        let size = (k * 1.0) as i32;
        if size < 4 {
            continue;
        }
        match who {
            None => art::figure(s, &g.proj, hero_look(g), g.me.dir, walking(g.me.step), x, y, size),
            Some(i) => {
                if let ThingKind::Npc { look, .. } = &m.things[i].kind {
                    let e = &g.ents[g.map][i];
                    art::figure(s, &g.proj, look, e.dir, walking(e.step), x, y, size);
                }
            }
        }
    }
}

/// Spezza `txt` in righe larghe al massimo `max` px.
fn wrap(txt: &str, size: i32, max: i32) -> Vec<String> {
    let mut out = Vec::new();
    for para in txt.split('\n') {
        let mut line = String::new();
        for word in para.split(' ') {
            let try_ = if line.is_empty() { String::from(word) } else { format!("{line} {word}") };
            if art::text_w(size, &try_) > max && !line.is_empty() {
                out.push(core::mem::replace(&mut line, String::from(word)));
            } else {
                line = try_;
            }
        }
        out.push(line);
    }
    out
}

/// Aspetto di chi parla: personaggio della bibbia o PNG della mappa con quel nome.
fn speaker_look<'a>(g: &'a Play, who: &str) -> Option<&'a str> {
    if who.is_empty() {
        return None;
    }
    if let Some(a) = g.proj.actors.iter().find(|a| a.name == who && !a.look.is_empty()) {
        return Some(&a.look);
    }
    g.cur_map().things.iter().find_map(|t| match &t.kind {
        ThingKind::Npc { look, name, .. } if name == who && !look.is_empty() => Some(look.as_str()),
        _ => None,
    })
}

/// Riquadro di dialogo in basso, con ritratto e nome. Ritorna l'area del testo (x, y, larghezza).
fn dialog<S: Surface>(s: &mut S, g: &Play, k: Ui, w: i32, h: i32, who: &str, text: &str, lines_extra: i32) -> (i32, i32, i32) {
    let Ui { t, u, size, lh, gap } = k;
    let bw = (w - 2 * u).min(u * 44);
    let bx = (w - bw) / 2;
    // "Nome:felice": espressione del ritratto delle mascotte.
    let (who, mood) = crate::mascots::split_mood(who);
    // Ritratto solo se lascia almeno una ventina di lettere per riga.
    let look = speaker_look(g, who).filter(|_| bw > size * 14);
    let ps = (u * 5).min(lh * 3);
    let px = if look.is_some() { ps + u } else { 0 };
    let tw = bw - px - 2 * u;
    let lines = wrap(text, size, tw);
    let bh = (lines.len() as i32 + lines_extra) * lh + 2 * u + if who.is_empty() { 0 } else { lh };
    let bh = bh.max(ps + 2 * u);
    let by = h - bh - gap;
    style::window(s, t, bx, by, bw, bh);
    if let Some(l) = look {
        if !crate::mascots::portrait(s, &g.proj, l, mood, bx + u, by + u, ps) {
            art::portrait(s, &g.proj, l, bx + u, by + u, ps);
        }
    }
    let mut y = by + u;
    let x = bx + u + px;
    if !who.is_empty() {
        style::text(s, t, x, y, size, who, t.title);
        y += lh;
    }
    for l in &lines {
        style::text(s, t, x, y, size, l, t.ink);
        y += lh;
    }
    (x, y, tw)
}

fn overlay<S: Surface>(s: &mut S, g: &Play, w: i32, h: i32) {
    let k = ui(g, h);
    let Ui { t, u, size, lh, .. } = k;
    match &g.mode {
        Mode::Message { who, text } => {
            dialog(s, g, k, w, h, who, text, 0);
        }
        Mode::Choice { q, opts, sel } => {
            let (x, y, _) = dialog(s, g, k, w, h, "", q, opts.len() as i32);
            list(s, k, x, y, opts, Some(*sel));
        }
        Mode::Menu(m) => {
            let r = g.menu_rows();
            let title = match m.page {
                Page::Main => "Menu",
                Page::Items => "Oggetti",
                Page::Target => "Su chi?",
                Page::Equip => "Equipaggiamento",
                Page::Status => "Stato",
            };
            // Larga quanto serve; nel vettoriale almeno 16 unità come sempre.
            let need = r.iter().map(|x| art::text_w(size, x)).chain([art::text_w(size, title)]).max().unwrap_or(0) + size + 2 * u;
            let mw = need.max(if t.font > 0 { u * 8 } else { u * 16 }).min(w - 2 * u);
            let mh = (r.len() as i32 + 1) * lh + size / 2 + 2 * u;
            style::window(s, t, u, u, mw, mh);
            style::text(s, t, u * 2, u * 2, size, title, t.title);
            let sel = if m.page == Page::Status { None } else { Some(m.cur) };
            list(s, k, u * 2, u * 2 + lh + size / 2, &r, sel);
            let px = mw + u * 2;
            if w - px - u >= size * 5 {
                party(s, g, k, px, u, w - px - u);
            }
            let gold = format!("Oro: {}", g.gold);
            let gy = mh + u + u / 2;
            if gy + lh + u < h {
                style::window(s, t, u, gy, mw, lh + u);
                style::text(s, t, u * 2, gy + u / 2 + (lh - size) / 2, size, &gold, t.title);
            }
            if !m.note.is_empty() {
                dialog(s, g, k, w, h, "", &m.note, 0);
            }
        }
        Mode::Shop(sh) => {
            let bw = (w - 2 * u).min(u * 34);
            let rows = g.shop_rows();
            let long: Vec<String> = rows.iter().map(|(_, n, p, own)| format!("{n}  {p} oro  (hai {own})")).collect();
            // Schermo stretto: solo nome e prezzo.
            let fits = long.iter().all(|x| art::text_w(size, x) + size + 2 * u <= bw);
            let r: Vec<String> = if fits { long } else { rows.iter().map(|(_, n, p, _)| format!("{n} {p}")).collect() };
            let bh = (r.len() as i32 + 1) * lh + size / 2 + 2 * u;
            let bx = (w - bw) / 2;
            style::window(s, t, bx, u, bw, bh);
            let title = if sh.sell { "Vendi" } else { "Compra" };
            style::text(s, t, bx + u, u * 2, size, title, t.title);
            let gold = format!("Oro: {}", g.gold);
            style::text(s, t, bx + bw - u - art::text_w(size, &gold), u * 2, size, &gold, t.title);
            list(s, k, bx + u, u * 2 + lh + size / 2, &r, Some(sh.cur));
            let hint = if sh.note.is_empty() { "Sinistra/Destra: compra o vendi. Esc: esci." } else { sh.note.as_str() };
            // Il suggerimento solo se c'è posto sotto la lista; un messaggio del negozio sempre.
            if !sh.note.is_empty() || bh + u * 2 + lh * 3 + 2 * u <= h {
                dialog(s, g, k, w, h, "", hint, 0);
            }
        }
        Mode::Walk if g.vm.stack.is_empty() && g.frame < 120 => {
            // Nome della mappa per due secondi all'ingresso nel gioco.
            let n = &g.cur_map().name;
            let tw = art::text_w(size, n) + 2 * u;
            style::window(s, t, (w - tw) / 2, u, tw, lh + u);
            style::text(s, t, (w - tw) / 2 + u, u + u / 2 + (lh - size) / 2, size, n, t.ink);
        }
        _ => {}
    }
}

/// Lista con cursore.
fn list<S: Surface>(s: &mut S, k: Ui, x: i32, y: i32, items: &[String], sel: Option<usize>) {
    let Ui { t, size, lh, .. } = k;
    for (i, r) in items.iter().enumerate() {
        let on = sel == Some(i);
        let yy = y + i as i32 * lh;
        if on {
            style::cursor(s, t, x, yy + size / 8, size * 3 / 4);
        }
        style::text(s, t, x + size, yy, size, r, if on { t.sel } else { t.ink });
    }
}

/// Riquadro del gruppo: figura, nome, livello, PV e PM. Stretto: senza figura, a righe.
fn party<S: Surface>(s: &mut S, g: &Play, k: Ui, x: i32, y: i32, w: i32) {
    let Ui { t, u, size, lh, .. } = k;
    let wide = w >= size * 14;
    let rh = if wide { size * 4 } else { lh * 3 };
    let ph = g.party.len().max(1) as i32 * rh + if wide { size } else { u };
    style::window(s, t, x, y, w, ph);
    for (i, hero) in g.party.iter().enumerate() {
        if wide {
            let yy = y + size / 2 + i as i32 * rh;
            art::figure(s, &g.proj, &hero.look, Dir::Down, false, x + size * 2, yy + size * 3, size * 3);
            let tx = x + size * 4;
            style::text(s, t, tx, yy, size, &format!("{}  Lv {}", hero.name, hero.lv), t.ink);
            let bw = (w - size * 5).min(size * 12);
            bar_row(s, t, tx, yy + size * 3 / 2, bw, size, "PV", hero.hp, hero.max_hp, art::HP);
            bar_row(s, t, tx, yy + size * 5 / 2, bw, size, "PM", hero.mp, hero.max_mp, art::MP);
        } else {
            let (tx, yy) = (x + u, y + u / 2 + i as i32 * rh);
            style::text(s, t, tx, yy, size, &format!("{} {}", hero.name, hero.lv), t.title);
            style::text(s, t, tx, yy + lh, size, &format!("PV {}/{}", hero.hp, hero.max_hp), t.ink);
            style::text(s, t, tx, yy + lh * 2, size, &format!("PM {}/{}", hero.mp, hero.max_mp), t.dim);
        }
    }
}

fn bar_row<S: Surface>(s: &mut S, t: &Theme, x: i32, y: i32, w: i32, size: i32, label: &str, v: i32, max: i32, rgb: u32) {
    let sz = size * 3 / 4;
    style::text(s, t, x, y, sz, label, t.dim);
    let bx = x + sz * 2;
    style::bar(s, t, bx, y + sz / 4, w / 2, sz / 2, v, max, rgb);
    style::text(s, t, bx + w / 2 + sz / 2, y, sz, &format!("{v}/{max}"), t.ink);
}

fn battle<S: Surface>(s: &mut S, g: &Play, b: &Battle, w: i32, h: i32) {
    let k = ui(g, h);
    let Ui { t, u, size, lh, gap } = k;
    let kind = match g.cur_map().kind {
        MapKind::Dungeon => "grotta",
        MapKind::Regione => "foresta",
        MapKind::Edificio => "castello",
        MapKind::Mondo => "mare",
        _ => "prato",
    };
    art::backdrop(s, w, h, kind, g.frame);
    let (sx, sy) = shake(g, u * 2);
    // Fascia bassa: menu a sinistra, gruppo a destra. Sopra, i nemici in fila.
    let opts = b.options(&g.proj);
    // Schermi bassi (portatili): comandi a scorrimento su poche righe, così i nemici restano in vista.
    let vis = if opts.len() as i32 * lh * 5 > h * 2 { (b.heroes as i32).max(3) } else { opts.len() as i32 };
    let rows = (b.heroes as i32).max(vis).max(3);
    let ph = rows * lh + u * 2;
    let py = h - ph - gap;
    let foes: Vec<usize> = (b.heroes..b.units.len()).collect();
    let n = foes.len().max(1) as i32;
    let base = py - lh - u / 2 + sy;
    let fh = (base * 3 / 5).min(w * 3 / 4 / (n + 1)).min(h * 2 / 5);
    let target = b.target_unit();
    let foe_x = |k: i32| w * (k + 1) / (n + 1) + sx;
    let small = size * 4 / 5;
    for (k, &i) in foes.iter().enumerate() {
        let f = &b.units[i];
        if !f.alive() && !b.hits.iter().any(|x| x.unit == i) {
            continue;
        }
        let cx = foe_x(k as i32);
        art::monster(s, &g.proj, &f.look, cx, base, fh, g.frame);
        if target == Some(i) {
            style::cursor(s, t, cx - fh / 2 - size, base - fh / 2, size);
        }
        let nw = art::text_w(small, &f.name);
        let tx = (cx - nw / 2).clamp(1, (w - nw - 1).max(1));
        art::text_shadow(s, tx, base + u / 4, small, &f.name, if t.ink == 0 { 0xFFFFFF } else { t.ink });
    }
    // Comandi del personaggio di turno: larghi quanto la voce più lunga.
    let need = opts.iter().map(|o| art::text_w(size, o)).max().unwrap_or(0) + size + 2 * u;
    let mw = (w * 2 / 7).max(need).max(if t.font > 0 { 0 } else { u * 12 });
    if !opts.is_empty() && !matches!(b.phase, Phase::Wait) {
        style::window(s, t, gap, py, mw, ph);
        let sel = b.cursor(&g.proj);
        // Finestra di `vis` righe che segue il cursore, con una freccia se ce ne sono altre sotto.
        let top = (sel as i32 + 1 - vis).clamp(0, (opts.len() as i32 - vis).max(0)) as usize;
        let end = (top + vis as usize).min(opts.len());
        list(s, k, gap + u, py + u, &opts[top..end], Some(sel - top));
        if end < opts.len() {
            let (ax, ay) = (gap + mw - u - size / 2, py + ph - u);
            let mut p = haiku_engine::raster::Path::new();
            p.polygon(&[(ax as f32, ay as f32 - 3.0), (ax as f32 + 6.0, ay as f32 - 3.0), (ax as f32 + 3.0, ay as f32)], false);
            p.fill(s, t.dim, 255);
        }
    }
    // Gruppo: nome, PV, PM e (ATB) barra del tempo, a colonne fisse; stretto: nome, PV e barre.
    let px = mw + gap * 2;
    let pw = w - px - gap;
    style::window(s, t, px, py, pw, ph);
    let wide = pw >= size * 18;
    let col = |f: i32| px + u + (pw - 2 * u) * f / 100;
    let atb = b.kind == crate::model::BattleKind::Atb;
    for i in 0..b.heroes {
        let hero = &b.units[i];
        let y = py + u + i as i32 * lh;
        let on = b.chooser() == Some(i) || target == Some(i);
        if on {
            style::cursor(s, t, px + u / 4, y + size / 8, size * 3 / 4);
        }
        let ink = if on { t.sel } else if hero.alive() { t.ink } else { art::DANGER };
        if wide {
            style::text(s, t, col(0) + u / 2, y, size, &hero.name, ink);
            let sz = size * 4 / 5;
            style::text(s, t, col(28), y, sz, &format!("PV {}/{}", hero.hp, hero.max_hp), t.ink);
            style::bar(s, t, col(28), y + size, (pw - 2 * u) * 26 / 100, size / 4, hero.hp, hero.max_hp, art::HP);
            style::text(s, t, col(60), y, sz, &format!("PM {}", hero.mp), t.ink);
            style::bar(s, t, col(60), y + size, (pw - 2 * u) * 14 / 100, size / 4, hero.mp, hero.max_mp.max(1), art::MP);
            if atb {
                style::bar(s, t, col(80), y + size / 3, (pw - 2 * u) * 20 / 100, size / 3, hero.gauge as i32, crate::battle::GAUGE as i32, art::ATB);
            }
        } else {
            let hp = format!("{}", hero.hp);
            let hw = art::text_w(size, &hp);
            style::text(s, t, px + u + size / 2, y, size, &hero.name, ink);
            style::text(s, t, px + pw - u - hw, y, size, &hp, t.ink);
            let bw = pw - 2 * u - size / 2;
            let bh = (lh - size).clamp(2, 3);
            style::bar(s, t, px + u + size / 2, y + size + 1, bw, bh, hero.hp, hero.max_hp, if atb { art::ATB } else { art::HP });
            if atb {
                let f = (bw as i64 * hero.gauge as i64 / crate::battle::GAUGE as i64) as i32;
                s.fill_rect(px + u + size / 2, y + size + 1, f.clamp(0, bw), 1, art::ATB);
            }
        }
    }
    // Ultima riga del registro in alto.
    if let Some(l) = b.log.last() {
        // Riga lunga: prima un corpo più piccolo, poi a capo.
        let size = if art::text_w(size, l) > w - 4 * u && t.font > 0 { small } else { size };
        let lines = wrap(l, size, w - 4 * u);
        let tw = lines.iter().map(|x| art::text_w(size, x)).max().unwrap_or(0) + 2 * u;
        let bh = lines.len() as i32 * lh + u;
        style::window(s, t, (w - tw) / 2, u / 2, tw, bh);
        for (i, x) in lines.iter().enumerate() {
            style::text(s, t, (w - tw) / 2 + u, u + i as i32 * lh + (lh - size) / 2, size, x, t.ink);
        }
    }
    // Numeri dei danni che salgono.
    for hit in &b.hits {
        let (cx, y) = if hit.unit >= b.heroes {
            let k = foes.iter().position(|&f| f == hit.unit).unwrap_or(0) as i32;
            (foe_x(k), base - fh / 2)
        } else {
            (px + pw / 2, py + hit.unit as i32 * lh)
        };
        let rise = (crate::battle::HIT_TICKS as i32 - hit.ticks as i32) * u / 8;
        let txt = format!("{}", hit.amount);
        let big = size * 2;
        art::text_shadow(s, cx - art::text_w(big, &txt) / 2, y - rise, big, &txt, if hit.heal { art::HP } else { 0xFFFFFF });
    }
}

fn ending<S: Surface>(s: &mut S, g: &Play, w: i32, h: i32, won: bool) {
    let Ui { t, u, size, .. } = ui(g, h);
    art::backdrop(s, w, h, if won { "mare" } else { "notte" }, g.frame);
    let title: &str = if won { &g.proj.game.title } else { "Game over" };
    // Titolo grande ma dentro lo schermo.
    let mut big = size * 8 / 3;
    while big > size && art::text_w(big, title) > w - 2 * u {
        big -= 1;
    }
    let tc = if won { t.title } else { 0xE05555 };
    style::text(s, t, (w - art::text_w(big, title)) / 2, h / 3, big, title, tc);
    let sub = if won { "Fine. Grazie per aver giocato!" } else { "Premi Invio per riprovare" };
    for (i, l) in wrap(sub, size, w - 2 * u).iter().enumerate() {
        style::text(s, t, (w - art::text_w(size, l)) / 2, h / 3 + big * 2 + i as i32 * size * 3 / 2, size, l, t.ink);
    }
}
