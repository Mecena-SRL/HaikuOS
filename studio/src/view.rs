//! Schermo di gioco: mappa dall'alto o in finto 3D (Mode 7), personaggi, dialoghi, scelte,
//! menu, negozio, battaglia, finale e game over, dissolvenze e scosse. Legge `Play`, non lo cambia.

use crate::art::{self, Cam7};
use crate::battle::{Battle, Phase};
use crate::model::{Dir, MapKind, ThingKind, View};
use crate::play::{Mode, Page, Play, STEP};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_engine::raster::Surface;

const INK: u32 = 0xF2F4F8;
const DIM: u32 = 0x9AA6BC;
const GOLD: u32 = 0xF2C230;
const SEL: u32 = 0x7FC8FF;

/// Unità di misura dello schermo: tutto scala con l'altezza.
fn unit(h: i32) -> i32 {
    (h / 30).max(8)
}

/// Lato della tile: circa 12 righe di mappa sullo schermo.
pub fn tile_size(h: i32) -> i32 {
    (h / 12).max(16)
}

/// Disegna il fotogramma corrente.
pub fn draw<S: Surface>(s: &mut S, g: &Play, w: i32, h: i32) {
    match &g.mode {
        Mode::Battle(b) => battle(s, g, b, w, h),
        Mode::Mon(m) if matches!(**m, crate::monster::Screen::Duel(_)) => {
            if let crate::monster::Screen::Duel(d) = &**m {
                crate::monview::duel(s, g, d, w, h);
            }
        }
        Mode::Won => ending(s, g, w, h, true),
        Mode::Lost => ending(s, g, w, h, false),
        _ => {
            if g.view() == View::Mode7 {
                world7(s, g, w, h);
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
    let ts = tile_size(h);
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
fn dialog<S: Surface>(s: &mut S, g: &Play, w: i32, h: i32, who: &str, text: &str, lines_extra: i32) -> (i32, i32, i32) {
    let u = unit(h);
    let size = u * 3 / 2;
    let bw = (w - 2 * u).min(u * 44);
    let bx = (w - bw) / 2;
    let look = speaker_look(g, who);
    let px = if look.is_some() { u * 6 } else { 0 };
    let tw = bw - px - 2 * u;
    let lines = wrap(text, size, tw);
    let bh = (lines.len() as i32 + lines_extra) * size * 3 / 2 + 2 * u + if who.is_empty() { 0 } else { size };
    let bh = bh.max(u * 7);
    let by = h - bh - u;
    art::panel(s, bx, by, bw, bh);
    if let Some(l) = look {
        art::portrait(s, &g.proj, l, bx + u, by + u, u * 5);
    }
    let mut y = by + u;
    let x = bx + u + px;
    if !who.is_empty() {
        art::text(s, x, y, size, who, GOLD);
        y += size * 3 / 2;
    }
    for l in &lines {
        art::text(s, x, y, size, l, INK);
        y += size * 3 / 2;
    }
    (x, y, tw)
}

fn overlay<S: Surface>(s: &mut S, g: &Play, w: i32, h: i32) {
    let u = unit(h);
    let size = u * 3 / 2;
    match &g.mode {
        Mode::Message { who, text } => {
            dialog(s, g, w, h, who, text, 0);
        }
        Mode::Choice { q, opts, sel } => {
            let (x, y, _) = dialog(s, g, w, h, "", q, opts.len() as i32);
            list(s, x, y, size, opts, Some(*sel));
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
            let mw = u * 16;
            let mh = (r.len() as i32 + 2) * size * 3 / 2 + u;
            art::panel(s, u, u, mw, mh);
            art::text(s, u * 2, u * 2, size, title, GOLD);
            let sel = if m.page == Page::Status { None } else { Some(m.cur) };
            list(s, u * 2, u * 2 + size * 2, size, &r, sel);
            party(s, g, u * 18, u, w - u * 19, size);
            let gold = format!("Oro: {}", g.gold);
            art::panel(s, u, mh + 2 * u, mw, size * 2 + u);
            art::text(s, u * 2, mh + 2 * u + u / 2 + size / 4, size, &gold, GOLD);
            if !m.note.is_empty() {
                dialog(s, g, w, h, "", &m.note, 0);
            }
        }
        Mode::Shop(sh) => {
            let r: Vec<String> = g.shop_rows().iter().map(|(_, n, p, own)| format!("{n}  {p} oro  (hai {own})")).collect();
            let bw = (w - 2 * u).min(u * 34);
            let bh = (r.len() as i32 + 3) * size * 3 / 2 + u;
            let bx = (w - bw) / 2;
            art::panel(s, bx, u, bw, bh);
            let title = if sh.sell { "Vendi" } else { "Compra" };
            art::text(s, bx + u, u * 2, size, title, GOLD);
            let gold = format!("Oro: {}", g.gold);
            art::text(s, bx + bw - u - art::text_w(size, &gold), u * 2, size, &gold, GOLD);
            list(s, bx + u, u * 2 + size * 2, size, &r, Some(sh.cur));
            let hint = if sh.note.is_empty() { "Sinistra/Destra: compra o vendi. Esc: esci." } else { sh.note.as_str() };
            dialog(s, g, w, h, "", hint, 0);
        }
        Mode::Walk if g.vm.stack.is_empty() && g.frame < 120 => {
            // Nome della mappa per due secondi all'ingresso nel gioco.
            let n = &g.cur_map().name;
            let tw = art::text_w(size, n) + 2 * u;
            art::panel(s, (w - tw) / 2, u, tw, size + u);
            art::text(s, (w - tw) / 2 + u, u + u / 2, size, n, INK);
        }
        _ => {}
    }
}

/// Lista con cursore a forma di freccia.
fn list<S: Surface>(s: &mut S, x: i32, y: i32, size: i32, items: &[String], sel: Option<usize>) {
    let lh = size * 3 / 2;
    for (i, r) in items.iter().enumerate() {
        let on = sel == Some(i);
        let yy = y + i as i32 * lh;
        if on {
            art::cursor(s, x, yy + size / 2, size * 3 / 4);
        }
        art::text(s, x + size, yy, size, r, if on { SEL } else { INK });
    }
}

/// Riquadro del gruppo: figura, nome, livello, PV e PM.
fn party<S: Surface>(s: &mut S, g: &Play, x: i32, y: i32, w: i32, size: i32) {
    let rh = size * 4;
    let ph = g.party.len().max(1) as i32 * rh + size;
    art::panel(s, x, y, w, ph);
    for (i, hero) in g.party.iter().enumerate() {
        let yy = y + size / 2 + i as i32 * rh;
        art::figure(s, &g.proj, &hero.look, Dir::Down, false, x + size * 2, yy + size * 3, size * 3);
        let tx = x + size * 4;
        art::text(s, tx, yy, size, &format!("{}  Lv {}", hero.name, hero.lv), INK);
        let bw = (w - size * 5).min(size * 12);
        bar_row(s, tx, yy + size * 3 / 2, bw, size, "PV", hero.hp, hero.max_hp, 0x4CD964);
        bar_row(s, tx, yy + size * 5 / 2, bw, size, "PM", hero.mp, hero.max_mp, 0x5AA9FF);
    }
}

fn bar_row<S: Surface>(s: &mut S, x: i32, y: i32, w: i32, size: i32, label: &str, v: i32, max: i32, rgb: u32) {
    let sz = size * 3 / 4;
    art::text(s, x, y, sz, label, DIM);
    let bx = x + sz * 2;
    art::bar(s, bx, y + sz / 4, w / 2, sz / 2, v, max, rgb);
    art::text(s, bx + w / 2 + sz / 2, y, sz, &format!("{v}/{max}"), INK);
}

fn battle<S: Surface>(s: &mut S, g: &Play, b: &Battle, w: i32, h: i32) {
    let u = unit(h);
    let size = u * 3 / 2;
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
    let lh = size * 3 / 2;
    let rows = (b.heroes as i32).max(opts.len() as i32).max(3);
    let ph = rows * lh + u * 2;
    let py = h - ph - u;
    let foes: Vec<usize> = (b.heroes..b.units.len()).collect();
    let n = foes.len().max(1) as i32;
    let base = py - u * 3 + sy;
    let fh = (base * 3 / 5).min(w * 3 / 4 / (n + 1)).min(h * 2 / 5);
    let target = b.target_unit();
    let foe_x = |k: i32| w * (k + 1) / (n + 1) + sx;
    for (k, &i) in foes.iter().enumerate() {
        let f = &b.units[i];
        if !f.alive() && !b.hits.iter().any(|x| x.unit == i) {
            continue;
        }
        let cx = foe_x(k as i32);
        art::monster(s, &g.proj, &f.look, cx, base, fh, g.frame);
        if target == Some(i) {
            art::cursor(s, cx - fh / 2 - size, base - fh / 2, size);
        }
        let nw = art::text_w(size * 3 / 4, &f.name);
        art::text_shadow(s, cx - nw / 2, base + u / 2, size * 3 / 4, &f.name, INK);
    }
    // Comandi del personaggio di turno.
    let mw = (w * 2 / 7).max(u * 12);
    if !opts.is_empty() && !matches!(b.phase, Phase::Wait) {
        art::panel(s, u, py, mw, ph);
        list(s, u * 2, py + u, size, &opts, Some(b.cursor(&g.proj)));
    }
    // Gruppo: nome, PV, PM e (ATB) barra del tempo, a colonne fisse.
    let px = u * 2 + mw;
    let pw = w - px - u;
    art::panel(s, px, py, pw, ph);
    let col = |f: i32| px + u + (pw - 2 * u) * f / 100;
    for i in 0..b.heroes {
        let hero = &b.units[i];
        let y = py + u + i as i32 * lh;
        let on = b.chooser() == Some(i) || target == Some(i);
        if on {
            art::cursor(s, px + u / 4, y + size / 2, size * 3 / 4);
        }
        art::text(s, col(0) + u / 2, y, size, &hero.name, if on { SEL } else if hero.alive() { INK } else { art::DANGER });
        let sz = size * 4 / 5;
        art::text(s, col(28), y, sz, &format!("PV {}/{}", hero.hp, hero.max_hp), INK);
        art::bar(s, col(28), y + size, (pw - 2 * u) * 26 / 100, size / 4, hero.hp, hero.max_hp, art::HP);
        art::text(s, col(60), y, sz, &format!("PM {}", hero.mp), INK);
        art::bar(s, col(60), y + size, (pw - 2 * u) * 14 / 100, size / 4, hero.mp, hero.max_mp.max(1), art::MP);
        if b.kind == crate::model::BattleKind::Atb {
            art::bar(s, col(80), y + size / 3, (pw - 2 * u) * 20 / 100, size / 3, hero.gauge as i32, crate::battle::GAUGE as i32, art::ATB);
        }
    }
    // Ultima riga del registro in alto.
    if let Some(l) = b.log.last() {
        let tw = art::text_w(size, l) + 2 * u;
        art::panel(s, (w - tw) / 2, u, tw, size + u);
        art::text(s, (w - tw) / 2 + u, u + u / 2, size, l, INK);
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
        let t = format!("{}", hit.amount);
        let big = size * 2;
        art::text_shadow(s, cx - art::text_w(big, &t) / 2, y - rise, big, &t, if hit.heal { art::HP } else { 0xFFFFFF });
    }
}

fn ending<S: Surface>(s: &mut S, g: &Play, w: i32, h: i32, won: bool) {
    let u = unit(h);
    art::backdrop(s, w, h, if won { "mare" } else { "notte" }, g.frame);
    let title: &str = if won { &g.proj.game.title } else { "Game over" };
    let big = u * 4;
    art::text(s, (w - art::text_w(big, title)) / 2, h / 3, big, title, if won { GOLD } else { 0xE05555 });
    let sub = if won { "Fine. Grazie per aver giocato!" } else { "Premi Invio per riprovare" };
    let sz = u * 3 / 2;
    art::text(s, (w - art::text_w(sz, sub)) / 2, h / 3 + big * 2, sz, sub, INK);
}
