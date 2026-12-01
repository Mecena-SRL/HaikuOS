//! Schermo di strategia e città: mappa isometrica con edifici e unità, barra delle risorse in
//! alto, minimappa e pannello comandi a destra, obiettivi e messaggi. Anche il mouse: clic per
//! selezionare e ordinare, riquadro per selezionare, clic destro per ordinare, bordi per scorrere.

use crate::art;
use crate::iso::{self, Iso, FX};
use crate::model::Project;
use crate::sim::{Act, Bld, Focus, Sim, Task};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_engine::raster::Surface;

const INK: u32 = 0xF2EAD8;
const DIM: u32 = 0xA89F8A;
const GOLD: u32 = 0xF2C94C;
const OK: u32 = 0x7CD67C;
const BAD: u32 = 0xE5484D;
/// Legno scuro dei pannelli (stile CRPG).
const WOOD: u32 = 0x3A2A1C;
const WOOD_LT: u32 = 0x6B4E32;

/// Disposizione dello schermo.
pub struct Lay {
    pub u: i32,
    pub fs: i32,
    pub bar: i32,
    pub map: [i32; 4],
    pub panel: [i32; 4],
    pub mini: [i32; 4],
    /// Prima riga dei pulsanti e altezza di riga.
    pub rows: i32,
    pub rh: i32,
}

pub fn layout(w: i32, h: i32) -> Lay {
    let u = (h / 40).max(8);
    let fs = (u * 13 / 10).max(10);
    let bar = fs * 2;
    let pw = (w / 4).clamp(u * 14, u * 24);
    let panel = [w - pw, bar, pw, h - bar];
    let ms = pw - 2 * u;
    let mini = [panel[0] + u, bar + u, ms, ms * 3 / 4];
    let info = fs * 4;
    Lay { u, fs, bar, map: [0, bar, w - pw, h - bar], panel, mini, rows: mini[1] + mini[3] + u + info, rh: fs * 17 / 10 }
}

/// Proiezione della mappa con la camera della simulazione.
pub fn proj(s: &Sim, l: &Lay) -> Iso {
    let tw = ((l.map[3] / 9).max(32)) & !3;
    Iso::centered(tw, l.map[0] + l.map[2] / 2, l.map[1] + l.map[3] / 2, s.cam.0, s.cam.1)
}

fn inside(r: [i32; 4], x: i32, y: i32) -> bool {
    x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3]
}

// ---------------------------------------------------------------- disegno

pub fn draw<S: Surface + ?Sized>(s: &mut S, p: &Project, sim: &Sim, w: i32, h: i32, frame: u32) {
    let l = layout(w, h);
    let iso = proj(sim, &l);
    {
        let mut c = iso::Clip { s: &mut *s, r: [l.map[0], l.map[1], l.map[0] + l.map[2], l.map[1] + l.map[3]] };
        world(&mut c, p, sim, &iso, frame);
    }
    top_bar(s, sim, &l, w);
    panel(s, p, sim, &l);
    goals(s, sim, &l);
    if sim.msg_t > 0 && !sim.msg.is_empty() {
        let tw = art::text_w(l.fs, &sim.msg) + 2 * l.u;
        let x = l.map[0] + (l.map[2] - tw) / 2;
        let y = h - l.fs * 3;
        box_(s, x, y, tw, l.fs * 2);
        art::text(s, x + l.u, y + l.fs / 2, l.fs, &sim.msg, INK);
    }
    if let Some(won) = sim.over {
        for y in l.map[1]..h {
            for x in 0..l.map[2] {
                s.blend(x, y, 0, 120);
            }
        }
        let big = l.u * 4;
        let t = if won { "Vittoria!" } else { "Sconfitta" };
        let cx = l.map[2] / 2;
        art::text_shadow(s, cx - art::text_w(big, t) / 2, h / 3, big, t, if won { GOLD } else { BAD });
        let sub = "Premi Invio per continuare";
        art::text_shadow(s, cx - art::text_w(l.fs, sub) / 2, h / 3 + big * 2, l.fs, sub, INK);
    }
}

/// Riquadro in legno con bordo chiaro.
fn box_<S: Surface + ?Sized>(s: &mut S, x: i32, y: i32, w: i32, h: i32) {
    s.fill_rect(x, y, w, h, WOOD_LT);
    s.fill_rect(x + 2, y + 2, w - 4, h - 4, WOOD);
    s.fill_rect(x + 2, y + 2, w - 4, 1, 0x8A6A48);
}

/// Icona vettoriale di una risorsa, centrata in (x, y).
pub fn icon<S: Surface + ?Sized>(s: &mut S, r: usize, x: i32, y: i32, k: i32) {
    let k = k.max(4);
    match r {
        0 => {
            iso::ellipse(s, x, y + k / 8, k / 2, k * 2 / 5, 0xD23B2E, 255);
            iso::ellipse(s, x - k / 6, y - k / 10, k / 6, k / 8, 0xFF8A7A, 255);
            iso::ellipse(s, x + k / 6, y - k / 2, k / 5, k / 9, 0x4CAF50, 255);
        }
        1 => {
            iso::poly(s, &[(x - k / 2, y - k / 5), (x + k / 3, y - k / 3), (x + k / 2, y + k / 6), (x - k / 3, y + k / 3)], 0x8A5A2B, 255);
            iso::ellipse(s, x + k * 2 / 5, y - k / 12, k / 6, k / 4, 0xD9B07A, 255);
        }
        2 => iso::poly(s, &[(x - k / 2, y + k / 3), (x - k / 3, y - k / 4), (x, y - k / 2), (x + k / 2, y - k / 6), (x + k / 2, y + k / 3)], 0x9A9AA6, 255),
        _ => {
            iso::ellipse(s, x, y, k / 2, k / 2, 0xB8860B, 255);
            iso::ellipse(s, x, y, k * 2 / 5, k * 2 / 5, 0xF2C94C, 255);
        }
    }
}

fn top_bar<S: Surface + ?Sized>(s: &mut S, sim: &Sim, l: &Lay, w: i32) {
    box_(s, 0, 0, w, l.bar);
    let fs = l.fs;
    let mut x = l.u;
    let y = l.bar / 2 - fs / 2;
    for r in 0..4 {
        icon(s, r, x + fs / 2, l.bar / 2, fs);
        x += fs + l.u / 2;
        x += art::text(s, x, y, fs, &format!("{}", sim.res[r]), INK) + l.u * 2;
    }
    let pop = format!("Popolazione {}/{}", sim.pop(), sim.cap());
    x += art::text(s, x, y, fs, &pop, if sim.pop() >= sim.cap() { GOLD } else { INK }) + l.u * 2;
    // Felicità: faccina che sorride o no.
    let c = if sim.happy >= 60 { OK } else if sim.happy >= 35 { GOLD } else { BAD };
    iso::ellipse(s, x + fs / 2, l.bar / 2, fs / 2, fs / 2, c, 255);
    s.fill_rect(x + fs / 3, l.bar / 2 - fs / 6, 2, 2, 0);
    s.fill_rect(x + fs * 2 / 3 - 1, l.bar / 2 - fs / 6, 2, 2, 0);
    let mouth = if sim.happy >= 60 { 2 } else if sim.happy >= 35 { 0 } else { -2 };
    iso::line(s, (x + fs / 4, l.bar / 2 + fs / 6), (x + fs / 2, l.bar / 2 + fs / 6 + mouth), 0, 2);
    iso::line(s, (x + fs / 2, l.bar / 2 + fs / 6 + mouth), (x + fs * 3 / 4, l.bar / 2 + fs / 6), 0, 2);
    x += fs + l.u / 2;
    x += art::text(s, x, y, fs, &format!("{}%", sim.happy), INK) + l.u * 2;
    x += art::text(s, x, y, fs, &format!("Tasse {}", sim.tax), INK) + l.u * 2;
    if sim.hungry {
        x += art::text(s, x, y, fs, "Fame!", BAD) + l.u * 2;
    }
    let sec = sim.secs();
    let t = format!("{:02}:{:02}  {}", sec / 60, sec % 60, ["||", ">", ">>", "", ">>>>"][sim.speed.min(4) as usize]);
    let tw = art::text_w(fs, &t);
    if x < w - tw - l.u {
        art::text(s, w - tw - l.u, y, fs, &t, GOLD);
    }
}

fn goals<S: Surface + ?Sized>(s: &mut S, sim: &Sim, l: &Lay) {
    let fs = l.fs * 4 / 5;
    let lines: Vec<(String, bool)> = sim.goals.iter().map(|g| (sim.goal_text(g), sim.goal_met(g))).collect();
    let tw = lines.iter().map(|(t, _)| art::text_w(fs, t)).max().unwrap_or(0).max(art::text_w(fs, &sim.name)) + fs * 2 + l.u * 2;
    let (x, y) = (l.u, l.bar + l.u);
    let h = (lines.len() as i32 + 1) * fs * 3 / 2 + l.u;
    for yy in y..y + h {
        for xx in x..x + tw {
            s.blend(xx, yy, 0x140E08, 150);
        }
    }
    art::text(s, x + l.u, y + l.u / 2, fs, &sim.name, GOLD);
    for (i, (t, ok)) in lines.iter().enumerate() {
        let yy = y + l.u / 2 + (i as i32 + 1) * fs * 3 / 2;
        let mark = if *ok { "+" } else { "-" };
        art::text(s, x + l.u, yy, fs, mark, if *ok { OK } else { DIM });
        art::text(s, x + l.u + fs, yy, fs, t, if *ok { OK } else { INK });
    }
}

fn panel<S: Surface + ?Sized>(s: &mut S, p: &Project, sim: &Sim, l: &Lay) {
    let [px, py, pw, ph] = l.panel;
    box_(s, px, py, pw, ph);
    minimap(s, p, sim, l);
    // Selezione.
    let fs = l.fs;
    let mut y = l.mini[1] + l.mini[3] + l.u / 2;
    let x = px + l.u;
    if let Some(b) = sim.sel_b.and_then(|id| sim.bi(id)) {
        let b = &sim.blds[b];
        let d = &sim.bdefs[b.def];
        art::text(s, x, y, fs, &d.name, GOLD);
        y += fs * 3 / 2;
        let st = if b.done { format!("Integrità {}/{}", b.hp.max(0), d.hp) } else { format!("Cantiere {}%", b.prog * 100 / (d.build as u32 * crate::sim::TPS).max(1)) };
        art::text(s, x, y, fs * 4 / 5, &st, INK);
        y += fs * 6 / 5;
        if let Some(&u) = b.queue.first() {
            let pct = b.qt * 100 / (sim.udefs[u].time as u32 * crate::sim::TPS).max(1);
            art::text(s, x, y, fs * 4 / 5, &format!("{} {}% (+{})", sim.udefs[u].name, pct, b.queue.len() - 1), INK);
        } else if d.zone != crate::model::Zone::No && !b.linked {
            art::text(s, x, y, fs * 4 / 5, "Serve una strada!", BAD);
        }
    } else if !sim.sel.is_empty() {
        let n = sim.sel.len();
        let first = sim.ui(sim.sel[0]).map(|k| &sim.units[k]);
        let name = first.map(|u| sim.udefs[u.def].name.as_str()).unwrap_or("");
        art::text(s, x, y, fs, &if n == 1 { String::from(name) } else { format!("{n} unità") }, GOLD);
        y += fs * 3 / 2;
        if let Some(u) = first {
            let d = &sim.udefs[u.def];
            let what = match u.task {
                Task::Idle => "In attesa",
                Task::Move(..) => "In marcia",
                Task::Gather(..) | Task::Return => "Raccoglie",
                Task::Build(_) => "Costruisce",
                Task::Attack(..) => "Combatte",
            };
            art::text(s, x, y, fs * 4 / 5, &format!("PV {}/{}  {}", u.hp, d.hp, what), INK);
        }
    } else {
        let hint = match sim.focus {
            Focus::Place(_) => "Invio: costruisci qui",
            Focus::Panel => "Su/Giù e Invio",
            Focus::Map => "Esc/M: comandi",
        };
        art::text(s, x, y, fs * 4 / 5, hint, DIM);
    }
    // Pulsanti.
    let btns = sim.buttons();
    let vis = ((py + ph - l.rows - l.u) / l.rh).max(1) as usize;
    let top = if sim.btn >= vis { sim.btn + 1 - vis } else { 0 };
    for (i, b) in btns.iter().enumerate().skip(top).take(vis) {
        let yy = l.rows + (i - top) as i32 * l.rh;
        let focus = sim.focus == Focus::Panel && sim.btn == i;
        let placing = matches!((sim.focus, b.act), (Focus::Place(a), Act::Build(c)) if a == c);
        s.fill_rect(px + l.u / 2, yy, pw - l.u, l.rh - 3, if focus || placing { 0x7A5A30 } else { 0x4A3624 });
        if focus {
            s.fill_rect(px + l.u / 2, yy, 3, l.rh - 3, GOLD);
        }
        let c = if b.on { INK } else { DIM };
        let sz = fs * 4 / 5;
        // Spazio per il costo: il nome si accorcia se non ci sta.
        let cw: i32 = (0..4).filter(|&r| b.cost[r] > 0).map(|r| art::text_w(sz * 4 / 5, &format!("{}", b.cost[r])) + sz * 4 / 5 + l.u / 3).sum();
        let room = pw - 2 * l.u - cw - l.u / 2;
        let mut label = b.label.clone();
        while art::text_w(sz, &label) > room && label.chars().count() > 3 {
            label.pop();
            label.pop();
            label.push('.');
        }
        art::text(s, px + l.u, yy + (l.rh - sz) / 2 - 1, sz, &label, c);
        // Costo con icone, a destra.
        let mut cx = px + pw - l.u;
        for r in (0..4).rev() {
            if b.cost[r] == 0 {
                continue;
            }
            let t = format!("{}", b.cost[r]);
            let tw = art::text_w(sz * 4 / 5, &t);
            cx -= tw;
            art::text(s, cx, yy + (l.rh - sz) / 2, sz * 4 / 5, &t, if sim.res[r] >= b.cost[r] { c } else { BAD });
            cx -= sz * 4 / 5;
            icon(s, r, cx + sz / 3, yy + l.rh / 2 - 1, sz * 3 / 4);
            cx -= l.u / 3;
        }
    }
}

fn minimap<S: Surface + ?Sized>(s: &mut S, p: &Project, sim: &Sim, l: &Lay) {
    let [mx, my, mw, mh] = l.mini;
    s.fill_rect(mx - 2, my - 2, mw + 4, mh + 4, 0x1A120A);
    let (w, h) = (sim.w(), sim.h());
    let k = (mw * 256 / w).min(mh * 256 / h).max(1);
    let ox = mx + (mw - w * k / 256) / 2;
    let oy = my + (mh - h * k / 256) / 2;
    let cell = |x: i32, y: i32| (ox + x * k / 256, oy + y * k / 256);
    for y in 0..h {
        for x in 0..w {
            let (x0, y0) = cell(x, y);
            let (x1, y1) = cell(x + 1, y + 1);
            let i = (y * w + x) as usize;
            let c = if sim.occ[i] != 0 { 0xE8D8B0 } else { iso::mini_color(p, sim.map.tiles[i]) };
            s.fill_rect(x0, y0, (x1 - x0).max(1), (y1 - y0).max(1), c);
        }
    }
    for u in &sim.units {
        let (x, y) = cell(u.x / FX, u.y / FX);
        s.fill_rect(x - 1, y - 1, 3, 3, if u.foe { BAD } else { 0x4FA3F7 });
    }
    // Area vista: la camera.
    let (cx, cy) = cell(sim.cam.0 / FX, sim.cam.1 / FX);
    let r = 6 * k / 256 + 2;
    iso::line(s, (cx - r, cy), (cx, cy - r / 2), INK, 1);
    iso::line(s, (cx, cy - r / 2), (cx + r, cy), INK, 1);
    iso::line(s, (cx + r, cy), (cx, cy + r / 2), INK, 1);
    iso::line(s, (cx, cy + r / 2), (cx - r, cy), INK, 1);
}

/// Cella della minimappa sotto il punto (se c'è).
fn mini_cell(sim: &Sim, l: &Lay, x: i32, y: i32) -> Option<(i32, i32)> {
    let [mx, my, mw, mh] = l.mini;
    let (w, h) = (sim.w(), sim.h());
    let k = (mw * 256 / w).min(mh * 256 / h).max(1);
    let ox = mx + (mw - w * k / 256) / 2;
    let oy = my + (mh - h * k / 256) / 2;
    let (cx, cy) = ((x - ox) * 256 / k, (y - oy) * 256 / k);
    (cx >= 0 && cy >= 0 && cx < w && cy < h).then_some((cx, cy))
}

/// Mappa, edifici, unità, cursore e anteprima di piazzamento.
fn world<S: Surface + ?Sized>(s: &mut S, p: &Project, sim: &Sim, iso: &Iso, frame: u32) {
    let (w, h) = (s.width(), s.height());
    s.fill_rect(0, 0, w, h, 0x0B0D14);
    let mut objs: Vec<iso::Obj> = Vec::with_capacity(sim.units.len() + sim.blds.len());
    for (i, b) in sim.blds.iter().enumerate() {
        let d = &sim.bdefs[b.def];
        objs.push(((b.x as i32 + d.w as i32 - 1 + b.y as i32 + d.h as i32 - 1) * FX + FX, 0x4000_0000 | i as u32));
    }
    for (i, u) in sim.units.iter().enumerate() {
        objs.push((u.x + u.y, i as u32));
    }
    let fig = iso.tw * 9 / 16;
    // Piazzamento: impronta sotto tutto.
    let ghost = if let Focus::Place(d) = sim.focus { Some(d) } else { None };
    iso::scene(s, p, &sim.map, iso, frame, objs, |s, tag| {
        if tag & 0x4000_0000 != 0 {
            let b = &sim.blds[(tag & 0xFFFF) as usize];
            building(s, iso, sim, b, 255, frame);
            return;
        }
        let u = &sim.units[tag as usize];
        let (sx, sy) = iso.pt(u.x, u.y);
        let selected = sim.sel.contains(&u.id);
        let ring = if u.foe { BAD } else if selected { OK } else { 0 };
        iso::ellipse(s, sx, sy, fig / 3, fig / 7, ring, if ring == 0 { 70 } else { 150 });
        let d = &sim.udefs[u.def];
        let step = u.walking && (frame / 8 + u.id) % 2 == 0;
        art::figure(s, p, if d.look.is_empty() { "contadino" } else { &d.look }, u.dir, step, sx, sy, fig);
        if u.carry.1 > 0 {
            icon(s, u.carry.0 as usize, sx + fig / 3, sy - fig * 3 / 4, fig / 3);
        }
        if u.hp < d.hp as i32 || selected {
            hp_bar(s, sx - fig / 3, sy - fig - 4, fig * 2 / 3, u.hp, d.hp as i32);
        }
    });
    if let Some(d) = ghost {
        let bd = &sim.bdefs[d];
        let (x, y) = sim.cur;
        let ok = sim.can_place(d, x, y);
        iso::diamond(s, iso, x, y, bd.w as i32, bd.h as i32, 0, if ok { OK } else { BAD }, 110);
        if ok && !bd.road {
            let b = Bld { id: 0, def: d, x: x as u16, y: y as u16, hp: 1, prog: 0, done: true, queue: Vec::new(), qt: 0, timers: Vec::new(), linked: true, cool: 0 };
            building(s, iso, sim, &b, 140, frame);
        }
    }
    let (x, y) = sim.cur;
    let c = if ghost.is_some() { GOLD } else { 0xFFFFFF };
    iso::outline(s, iso, x, y, 1, 1, c, 2);
    // Selezione a riquadro in corso.
    if let Some((ax, ay)) = sim.drag {
        let (bx, by) = sim.mouse;
        if (ax - bx).abs() + (ay - by).abs() > 8 {
            let (x0, x1, y0, y1) = (ax.min(bx), ax.max(bx), ay.min(by), ay.max(by));
            for (a, b) in [((x0, y0), (x1, y0)), ((x1, y0), (x1, y1)), ((x1, y1), (x0, y1)), ((x0, y1), (x0, y0))] {
                iso::line(s, a, b, OK, 1);
            }
        }
    }
}

fn hp_bar<S: Surface + ?Sized>(s: &mut S, x: i32, y: i32, w: i32, v: i32, max: i32) {
    let w = w.max(8);
    s.fill_rect(x - 1, y - 1, w + 2, 5, 0x000000);
    let f = (v.max(0) * w / max.max(1)).min(w);
    s.fill_rect(x, y, f, 3, if v * 3 < max { BAD } else { OK });
}

/// Aspetto di un edificio: muri, tetto, altezza (in mezzi rombi), tipo di copertura.
fn look(l: &str) -> (u32, u32, i32, u8) {
    match l {
        "municipio" => (0xC9B896, 0x3A5BA0, 6, 0),
        "deposito" => (0x9B6B3D, 0x6B4423, 3, 0),
        "segheria" => (0xA0703C, 0x7A5A3A, 3, 0),
        "cava" => (0x8A8478, 0x6C6A66, 2, 2),
        "mercato" => (0xD8C08A, 0xC0392B, 2, 3),
        "tempio" => (0xEDE6D6, 0xD4A017, 4, 1),
        "torre" => (0x9A948A, 0x5A4632, 8, 4),
        "caserma" => (0x8A7F70, 0x8C1F1F, 4, 0),
        "mura" => (0x8A8478, 0x8A8478, 3, 5),
        "bottega" => (0xE0C890, 0x2E7D32, 3, 0),
        "meraviglia" => (0xE8DCC0, 0xF2C94C, 3, 6),
        "campo" => (0x8A6A3A, 0xD9B44A, 0, 7),
        "pozzo" => (0x6C7A89, 0x6C7A89, 1, 8),
        "tenda" => (0xC9A66B, 0xB0472E, 1, 1),
        _ => (0xD9C4A0, 0xB5452F, 3, 0),
    }
}

pub fn building<S: Surface + ?Sized>(s: &mut S, iso: &Iso, sim: &Sim, b: &Bld, a: u8, frame: u32) {
    let d = &sim.bdefs[b.def];
    let (wall, mut roof_c, hh, kind) = look(&d.look);
    if d.color != 0 {
        roof_c = d.color;
    }
    let th = iso.th();
    let (x, y, w, h) = (b.x as i32 * FX, b.y as i32 * FX, d.w as i32 * FX, d.h as i32 * FX);
    let m = FX / 10;
    let (ix, iy, iw, ih) = (x + m, y + m, w - 2 * m, h - 2 * m);
    let hgt = hh * th / 2;
    if !b.done {
        // Cantiere: terra battuta, impalcatura e muri che salgono.
        let k = b.prog as i32 * 100 / (d.build as i32 * crate::sim::TPS as i32).max(1);
        iso::diamond(s, iso, b.x as i32, b.y as i32, d.w as i32, d.h as i32, 0, 0x8A6A44, a);
        let up = (hgt.max(th / 2)) * k / 100;
        if up > 0 {
            iso::prism(s, iso, ix, iy, iw, ih, up, wall, art::lt(wall, 10), a);
        }
        for (cx, cy) in [(ix, iy + ih), (ix + iw, iy + ih), (ix + iw, iy), (ix, iy)] {
            let (sx, sy) = iso.pt(cx, cy);
            s.fill_rect(sx - 1, sy - hgt.max(th / 2), 2, hgt.max(th / 2), 0x6B4423);
        }
        return;
    }
    match kind {
        7 => {
            // Campo: solchi e spighe.
            iso::diamond(s, iso, b.x as i32, b.y as i32, d.w as i32, d.h as i32, 0, wall, a);
            for i in 1..(d.w as i32 * 3) {
                let (p0, p1) = (iso.pt(x + i * FX / 3, y + m), iso.pt(x + i * FX / 3, y + h - m));
                iso::line(s, (p0.0, p0.1 - 2), (p1.0, p1.1 - 2), roof_c, 2);
                let sway = ((frame / 12 + i as u32) % 3) as i32 - 1;
                iso::line(s, (p0.0 + sway, p0.1 - 5), (p1.0 + sway, p1.1 - 5), art::lt(roof_c, 20), 1);
            }
        }
        8 => {
            let (cx, cy) = iso.pt(x + w / 2, y + h / 2);
            iso::ellipse(s, cx, cy, th * 2 / 3, th / 3, art::dk(wall, 30), a);
            iso::ellipse(s, cx, cy - th / 4, th * 2 / 3, th / 3, wall, a);
            iso::ellipse(s, cx, cy - th / 4, th / 2, th / 4, 0x1E3A6A, a);
        }
        6 => {
            // Meraviglia: ziggurat a tre gradoni con cima d'oro e fuoco.
            let mut up = 0;
            for i in 0..3 {
                let inset = (w.min(h) / 7) * i;
                let lvl = Iso { oy: iso.oy - up, ..*iso };
                iso::prism(s, &lvl, x + inset, y + inset, w - 2 * inset, h - 2 * inset, hgt, wall, art::lt(wall, 15), a);
                up += hgt;
                if i == 2 {
                    let top = Iso { oy: iso.oy - up, ..*iso };
                    iso::pyramid(s, &top, x + inset, y + inset, w - 2 * inset, h - 2 * inset, 0, th * 2, roof_c, a);
                    let (cx, cy) = top.pt(x + w / 2, y + h / 2);
                    let fl = (frame / 6 % 3) as i32;
                    iso::ellipse(s, cx, cy - th * 2 - fl, th / 4, th / 3 + fl, 0xFF9A3C, a);
                    iso::ellipse(s, cx, cy - th * 2 - fl, th / 8, th / 5, 0xFFE07A, a);
                }
            }
        }
        _ => {
            let (bx, by, bw, bh) = if kind == 4 { (x + w / 5, y + h / 5, w * 3 / 5, h * 3 / 5) } else { (ix, iy, iw, ih) };
            iso::prism(s, iso, bx, by, bw, bh, hgt, wall, art::lt(wall, 12), a);
            // Porta e finestre sulla faccia sinistra (quella verso chi guarda).
            if kind != 5 {
                let (p0, p1) = (iso.pt(bx, by + bh), iso.pt(bx + bw, by + bh));
                let mid = ((p0.0 + p1.0) / 2, (p0.1 + p1.1) / 2);
                let dh = (hgt * 2 / 3).min(th * 3 / 4);
                iso::poly(s, &[(mid.0 - th / 5, mid.1 - th / 10), (mid.0 + th / 5, mid.1 + th / 10), (mid.0 + th / 5, mid.1 + th / 10 - dh), (mid.0 - th / 5, mid.1 - th / 10 - dh)], 0x3A2414, a);
                if hgt > th {
                    let q = ((p0.0 * 3 + p1.0) / 4, (p0.1 * 3 + p1.1) / 4 - hgt * 2 / 3);
                    iso::poly(s, &[(q.0 - th / 8, q.1 - th / 16), (q.0 + th / 8, q.1 + th / 16), (q.0 + th / 8, q.1 + th / 16 + th / 4), (q.0 - th / 8, q.1 - th / 16 + th / 4)], 0x2A2840, a);
                }
            }
            match kind {
                0 => iso::roof(s, iso, bx, by, bw, bh, hgt, th * 3 / 4, roof_c, wall, a),
                1 => iso::pyramid(s, iso, bx, by, bw, bh, hgt, th, roof_c, a),
                2 => {
                    let (cx, cy) = iso.pt(x + w / 2, y + h / 2);
                    iso::ellipse(s, cx + th / 2, cy - hgt, th / 2, th / 4, 0x6C6A66, a);
                    iso::ellipse(s, cx - th / 3, cy - hgt - th / 6, th / 3, th / 5, 0xA8A49C, a);
                }
                3 => {
                    // Tende a strisce del mercato.
                    for i in 0..2 {
                        let off = i * w / 2;
                        iso::pyramid(s, iso, bx + off, by, bw / 2, bh, hgt, th * 2 / 3, if i == 0 { roof_c } else { 0xF2EAD8 }, a);
                    }
                }
                4 => {
                    // Torre: merli e bandiera.
                    let top = iso::Iso { oy: iso.oy - hgt, ..*iso };
                    for (cx, cy) in [(bx, by), (bx + bw, by), (bx + bw, by + bh), (bx, by + bh)] {
                        let (sx, sy) = top.pt(cx, cy);
                        s.fill_rect(sx - th / 8, sy - th / 4, th / 4, th / 4, art::dk(wall, 20));
                    }
                    flag(s, top.pt(bx + bw / 2, by + bh / 2), th, roof_c, frame);
                }
                5 => {}
                _ => {}
            }
            if d.hall {
                let top = iso::Iso { oy: iso.oy - hgt - th * 3 / 4, ..*iso };
                flag(s, top.pt(x + w / 2, y + h / 2), th, 0xC0392B, frame);
            }
        }
    }
    let selected = sim.sel_b == Some(b.id);
    if b.id != 0 && (selected || b.hp < d.hp as i32) {
        let (cx, cy) = iso.pt(x + w / 2, y + h / 2);
        hp_bar(s, cx - th, cy - hgt - th * 2, th * 2, b.hp, d.hp as i32);
    }
    if selected {
        iso::outline(s, iso, b.x as i32, b.y as i32, d.w as i32, d.h as i32, OK, 2);
    }
}

fn flag<S: Surface + ?Sized>(s: &mut S, base: (i32, i32), th: i32, c: u32, frame: u32) {
    let (x, y) = base;
    s.fill_rect(x, y - th, 2, th, 0x3A2414);
    let wave = ((frame / 10) % 2) as i32 * 2 - 1;
    iso::poly(s, &[(x + 2, y - th), (x + 2 + th / 2, y - th + th / 6 + wave), (x + 2, y - th + th / 3)], c, 255);
}

// ---------------------------------------------------------------- mouse

/// Mouse sullo schermo di gioco (`w`×`h`): `down` = tasto premuto ora, `right` = tasto destro.
pub fn mouse(sim: &mut Sim, x: i32, y: i32, w: i32, h: i32, down: bool, right: bool) {
    let l = layout(w, h);
    let iso = proj(sim, &l);
    sim.screen = (w, h);
    sim.mouse = (x, y);
    let in_map = inside(l.map, x, y);
    let m = l.u / 2;
    sim.edge = if in_map && sim.over.is_none() {
        let ex = if x < l.map[0] + m { -1 } else if x >= l.map[0] + l.map[2] - m { 1 } else { 0 };
        let ey = if y < l.map[1] + m { -1 } else if y >= l.map[1] + l.map[3] - m { 1 } else { 0 };
        (ex, ey)
    } else {
        (0, 0)
    };
    let cell = iso.cell_at(x, y);
    let on_map = cell.0 >= 0 && cell.1 >= 0 && cell.0 < sim.w() && cell.1 < sim.h();
    if in_map && on_map && sim.focus != Focus::Panel {
        sim.cur = cell;
    }
    if sim.over.is_some() {
        return;
    }
    if right {
        if down && in_map {
            if matches!(sim.focus, Focus::Place(_)) {
                sim.focus = Focus::Map;
            } else if on_map && !sim.sel.is_empty() {
                sim.order_sel(cell.0, cell.1);
            }
        }
        return;
    }
    let press = down && sim.drag.is_none();
    if press {
        if in_map {
            if sim.focus == Focus::Panel {
                sim.focus = Focus::Map;
            }
            sim.drag = Some((x, y));
            return;
        }
        if let Some((cx, cy)) = mini_cell(sim, &l, x, y) {
            sim.cam = (cx * FX + FX / 2, cy * FX + FX / 2);
            sim.cur = (cx, cy);
            return;
        }
        if inside(l.panel, x, y) && y >= l.rows {
            let btns = sim.buttons();
            let vis = ((l.panel[1] + l.panel[3] - l.rows - l.u) / l.rh).max(1) as usize;
            let top = if sim.btn >= vis { sim.btn + 1 - vis } else { 0 };
            let i = top + ((y - l.rows) / l.rh) as usize;
            if let Some(b) = btns.get(i) {
                sim.btn = i;
                let a = b.act;
                sim.press(a);
            }
        }
        // Un tasto tenuto fuori dalla mappa non deve diventare un clic sulla mappa.
        sim.drag = Some((-1, -1));
        return;
    }
    if !down {
        if let Some((ax, ay)) = sim.drag.take() {
            if ax < 0 || !in_map {
                return;
            }
            if (ax - x).abs() + (ay - y).abs() <= 8 {
                if on_map {
                    sim.click(cell.0, cell.1);
                }
            } else {
                let (x0, x1, y0, y1) = (ax.min(x), ax.max(x), ay.min(y), ay.max(y));
                sim.sel = sim
                    .units
                    .iter()
                    .filter(|u| {
                        let (sx, sy) = iso.pt(u.x, u.y);
                        !u.foe && sx >= x0 && sx <= x1 && sy >= y0 && sy <= y1
                    })
                    .map(|u| u.id)
                    .collect();
                sim.sel_b = None;
                let n = sim.sel.len();
                sim.say(&format!("Selezionati: {n}."));
            }
        }
    }
}

