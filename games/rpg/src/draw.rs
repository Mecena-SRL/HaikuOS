//! Disegno del gioco su `Canvas`, indipendente dal formato pixel. Tutto vettoriale
//! (rettangoli e ellissi), nessuna immagine. `no_std`.

use crate::art::{ART, HEROES, PEOPLE, SIZE};
use crate::portrait::{FULLBODY, FSIZE_H, FSIZE_W, PORTRAITS, PSIZE};
use crate::battle::{Creature, Msg, Phase, MOVES};
use crate::roster::SPECIES;
use crate::world::{self, NpcKind, NPCS};
use crate::{Game, Mode};
use haiku_editor::gui::{Canvas, Pixel};

const INK: u32 = 0xFF1A202C;
const WHITE: u32 = 0xFFFFFFFF;
const PANEL: u32 = 0xFFF7FAFC;
const GREY: u32 = 0xFF4A5568;
const CURSOR: u32 = 0xFFECC94B;
const SKIN: u32 = 0xFFFED7AA;
const SHADOW: u32 = 0xFF276749;

/// Interpola due colori ARGB, `t` da 0 a 255.
fn mix(a: u32, b: u32, t: u32) -> u32 {
    let ch = |s: u32| {
        let (x, y) = ((a >> s) & 255, (b >> s) & 255);
        (x * (255 - t) + y * t) / 255
    };
    0xFF000000 | (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

/// Sfondo a gradiente verticale, a bande.
fn gradient<P: Pixel>(c: &mut Canvas<P>, x: usize, y: usize, w: usize, h: usize, top: u32, bot: u32) {
    const BANDS: usize = 48;
    for i in 0..BANDS {
        let (y0, y1) = (y + h * i / BANDS, y + h * (i + 1) / BANDS);
        c.rect(x, y0, w, y1 - y0, mix(top, bot, (i * 255 / (BANDS - 1)) as u32));
    }
}

fn disc<P: Pixel>(c: &mut Canvas<P>, cx: usize, cy: usize, r: usize, col: u32) {
    ellipse(c, cx, cy, r, r, col);
}

/// Ellisse piena, `cx >= rx` e `cy >= ry` richiesti.
fn ellipse<P: Pixel>(c: &mut Canvas<P>, cx: usize, cy: usize, rx: usize, ry: usize, col: u32) {
    let (rxi, ryi) = (rx as isize, ry as isize);
    for dy in -ryi..=ryi {
        let mut hw = rxi;
        while hw > 0 && hw * hw * ryi * ryi + dy * dy * rxi * rxi > rxi * rxi * ryi * ryi {
            hw -= 1;
        }
        c.rect(cx - hw as usize, (cy as isize + dy) as usize, (2 * hw + 1) as usize, 1, col);
    }
}

/// Pseudo-casualità stabile per tile (decora erba e pietre sempre allo stesso modo).
fn hash(x: usize, y: usize) -> usize {
    (x * 7919 + y * 104729 + x * y * 31) % 97
}

fn grass(y: usize) -> u32 {
    mix(0xFFC6F6D5, 0xFF68D391, (y * 255 / 11) as u32)
}

fn tall(y: usize) -> u32 {
    mix(0xFF48BB78, 0xFF276749, (y * 255 / 11) as u32)
}

/// Disegna l'intero schermo. La scala del testo dipende dall'altezza.
pub fn draw<P: Pixel>(c: &mut Canvas<P>, g: &Game) {
    let h = c.h;
    let s = (h / 150).max(2);
    let bh = h / 4;
    if g.mode == Mode::Fight {
        battle_view(c, g, s, bh);
    } else {
        overworld(c, g, s, bh);
    }
    if g.fade > 0 {
        wipe(c, g.fade);
    }
}

fn overworld<P: Pixel>(c: &mut Canvas<P>, g: &Game, s: usize, bh: usize) {
    let (w, h) = (c.w, c.h);
    let mh = h - bh;
    let town = g.map == 0;
    let (top, bot) = if town { (0xFF2B4C7E, 0xFFF6AD55) } else { (0xFF4A90C2, 0xFFBEE3F8) };
    gradient(c, 0, 0, w, mh, top, bot);
    let ts = (w / 16).min(mh / 12);
    let (ox, oy) = ((w - 16 * ts) / 2, (mh - 12 * ts) / 2);
    margins(c, town, ox, ox + 16 * ts, mh, ts);
    map_view(c, g, ox, oy, ts);
    let mut status = Msg::new();
    let (body, more) = if g.mode == Mode::Talk {
        let pages = g.text.split('|').count();
        (g.text.split('|').nth(g.page).unwrap_or(""), g.page + 1 < pages)
    } else {
        status.push(if town { "VERDEPOLI" } else { "PERCORSO 1" });
        status.push("   PALLE ");
        status.num(g.balls as i32);
        (status.as_str(), false)
    };
    dialog_box(c, 0, mh, w, bh, s, body, more);
}

/// Sfondo ai lati della mappa: skyline di case in città, colline sul percorso.
fn margins<P: Pixel>(c: &mut Canvas<P>, town: bool, left_end: usize, right_start: usize, mh: usize, ts: usize) {
    let bw = ts.max(4);
    let w = c.w;
    let mut x = 0;
    let mut i = 0;
    while x < w {
        let inside = x >= left_end && x < right_start;
        if !inside {
            let hgt = mh / 6 + hash(i, 3) * mh / 400;
            if town {
                c.rect(x, mh - hgt, bw - 2, hgt, 0xFF1F2A44);
                if hash(i, 5) % 2 == 0 {
                    c.rect(x + bw / 4, mh - hgt + bw / 3, (bw / 4).max(1), (bw / 4).max(1), 0xFFF6E05E);
                }
            } else {
                let r = (bw * 3 / 4).max(2);
                disc(c, x + r, mh, r, 0xFF22543D);
            }
        }
        x += bw;
        i += 1;
    }
}

fn map_view<P: Pixel>(c: &mut Canvas<P>, g: &Game, ox: usize, oy: usize, ts: usize) {
    let rows = world::map(g.map);
    for y in 0..12 {
        let row = rows[y].as_bytes();
        for x in 0..16 {
            tile(c, row[x] as char, x, y, ox + x * ts, oy + y * ts, ts);
        }
    }
    for n in NPCS.iter().filter(|n| n.map == g.map) {
        let col = match n.kind {
            NpcKind::Nurse => WHITE,
            NpcKind::Trainer if g.flags & (1u8 << (n.map - 1)) != 0 => 0xFF4A4A5A,
            NpcKind::Trainer => 0xFF805AD5,
            NpcKind::Talk => CURSOR,
        };
        actor(c, ox + n.x as usize * ts, oy + n.y as usize * ts, ts, col);
    }
    actor(c, ox + g.x as usize * ts, oy + g.y as usize * ts, ts, 0xFFE53E3E);
}

fn tile<P: Pixel>(c: &mut Canvas<P>, ch: char, x: usize, y: usize, px: usize, py: usize, ts: usize) {
    let q = (ts / 4).max(1);
    match ch {
        ',' => {
            c.rect(px, py, ts, ts, tall(y));
            for k in 0..3 {
                let bx = px + ts * (2 * k + 1) / 7;
                let hgt = ts * (4 + hash(x, y + k) % 3) / 8;
                c.rect(bx, py + ts - hgt, (ts / 10).max(2), hgt, SHADOW);
                c.rect(bx, py + ts - hgt, (ts / 10).max(2), (ts / 12).max(1), 0xFF9AE6B4);
            }
        }
        '=' => {
            c.rect(px, py, ts, ts, 0xFFE2C78F);
            c.rect(px, py + ts - (ts / 10).max(1), ts, (ts / 10).max(1), 0xFFC9A96E);
            if hash(x, y) % 4 == 0 {
                c.rect(px + ts / 3, py + ts / 3, q, q, 0xFFC9A96E);
            }
        }
        'T' => {
            c.rect(px, py, ts, ts, grass(y));
            c.rect(px + ts * 2 / 5, py + ts * 3 / 5, ts / 5, ts * 2 / 5, 0xFF7B4F2B);
            let (cx, cy, r) = (px + ts / 2, py + ts * 2 / 5, ts * 2 / 5);
            disc(c, cx, cy, r, 0xFF22543D);
            disc(c, cx - ts / 8, cy - ts / 8, (ts / 6).max(1), 0xFF2F855A);
        }
        'H' => {
            c.rect(px, py, ts, ts, 0xFFE9D8A6);
            c.rect(px, py, ts, ts * 2 / 5, 0xFF9C4221);
            c.rect(px, py + ts * 2 / 5, ts, (ts / 12).max(1), 0xFF7B341E);
            c.rect(px + ts / 4, py + ts * 3 / 5, ts / 4, ts / 4, 0xFF63B3ED);
        }
        '#' => {
            c.rect(px, py, ts, ts, 0xFF2D3748);
            c.rect(px + q, py + q, ts - 2 * q, ts - 2 * q, GREY);
        }
        'w' => {
            c.rect(px, py, ts, ts, 0xFF3182CE);
            c.rect(px + q, py + ts / 2, ts - 2 * q, (ts / 12).max(1), 0xFF90CDF4);
        }
        '<' | '>' => {
            c.rect(px, py, ts, ts, 0xFFE2C78F);
            c.rect(px + ts / 3, py + ts / 3, ts / 3, ts / 3, 0xFF975A16);
        }
        _ => {
            c.rect(px, py, ts, ts, grass(y));
            if hash(x, y) % 5 == 0 {
                c.rect(px + ts / 3, py + ts / 2, (ts / 12).max(1), ts / 4, SHADOW);
                c.rect(px + ts / 2, py + ts * 2 / 5, (ts / 12).max(1), ts / 4, SHADOW);
            }
        }
    }
}

/// Personaggio su tile: ombra, corpo a ellisse, occhi.
fn actor<P: Pixel>(c: &mut Canvas<P>, px: usize, py: usize, ts: usize, col: u32) {
    let (cx, cy) = (px + ts / 2, py + ts / 2);
    ellipse(c, cx, py + ts * 9 / 10, ts * 3 / 10, (ts / 12).max(1), SHADOW);
    ellipse(c, cx, cy, ts * 3 / 10, ts * 3 / 10, col);
    c.rect(cx - ts / 5, cy - ts / 8, (ts / 8).max(1), (ts / 8).max(1), INK);
    c.rect(cx + ts / 8, cy - ts / 8, (ts / 8).max(1), (ts / 8).max(1), INK);
    c.rect(cx - ts / 6, cy + ts / 6, ts / 3, (ts / 12).max(1), SKIN);
}

fn battle_view<P: Pixel>(c: &mut Canvas<P>, g: &Game, s: usize, bh: usize) {
    let (w, h) = (c.w, c.h);
    let fh = h - bh;
    let horizon = fh * 6 / 10;
    gradient(c, 0, 0, w, horizon, 0xFF63B3ED, 0xFFBEE3F8);
    gradient(c, 0, horizon, w, fh - horizon, 0xFF9AE6B4, 0xFF276749);
    let r = fh / 7;
    let (fx, fy) = (w * 3 / 4, fh * 3 / 10);
    let (px, py) = (w / 4, fh * 7 / 10);
    ellipse(c, fx, fy + r + r / 3, r * 3 / 2, (r / 4).max(1), SHADOW);
    ellipse(c, px, py + r + r / 3, r * 3 / 2, (r / 4).max(1), SHADOW);
    mon(c, fx, fy, r, g.battle.foe.sp);
    mon(c, px, py, r, g.party[g.active].sp);
    panel(c, w / 20, fh / 10, w * 2 / 5, &g.battle.foe, s);
    panel(c, w * 11 / 20, fh * 6 / 10, w * 2 / 5, &g.party[g.active], s);

    let my = fh + 3 * s;
    dialog_box(c, 0, fh, w, bh, s, "", false);
    text(c, 3 * s, my, s, WHITE, g.battle.msg.as_str());
    let (mx, names): (usize, [&str; 3]) = (w * 2 / 3 + 3 * s, ["LOTTA", "CATTURA", "FUGGI"]);
    match g.battle.phase {
        Phase::Menu => menu(c, mx, my, s, &names, g.battle.cursor),
        Phase::Moves => {
            let mv = SPECIES[g.party[g.active].sp].moves();
            menu(c, mx, my, s, &[MOVES[mv[0]].name, MOVES[mv[1]].name, ""], g.battle.cursor)
        }
        Phase::Done => text(c, mx, my, s, CURSOR, "A: CONTINUA"),
    }
}

fn menu<P: Pixel>(c: &mut Canvas<P>, x: usize, y: usize, s: usize, items: &[&str], cur: usize) {
    for (i, name) in items.iter().enumerate().filter(|(_, n)| !n.is_empty()) {
        let yy = y + i * 8 * s;
        if i == cur {
            text(c, x, yy, s, CURSOR, ">");
        }
        text(c, x + 5 * s, yy, s, WHITE, name);
    }
}

/// Scatola di dialogo in basso: gradiente, bordo doppio, freccia se ci sono altre pagine.
fn dialog_box<P: Pixel>(c: &mut Canvas<P>, x: usize, y: usize, w: usize, h: usize, s: usize, t: &str, more: bool) {
    gradient(c, x, y, w, h, 0xFF2D3748, 0xFF1A202C);
    c.frame(x + 2, y + 2, w - 4, h - 4, WHITE);
    c.frame(x + 4, y + 4, w - 8, h - 8, GREY);
    text(c, x + 3 * s + 4, y + 3 * s + 4, s, WHITE, t);
    if more {
        let (ax, ay) = (x + w - 6 * s, y + h - 5 * s);
        for i in 0..4 {
            c.rect(ax + i * s, ay + i * s, s * (8 - 2 * i), s, CURSOR);
        }
    }
}

/// Riquadro di stato di una creatura: nome, barra HP.
fn panel<P: Pixel>(c: &mut Canvas<P>, x: usize, y: usize, pw: usize, cr: &Creature, s: usize) {
    let ph = 19 * s;
    let max = cr.max_hp();
    c.rect(x, y, pw, ph, PANEL);
    c.frame(x, y, pw, ph, INK);
    text(c, x + 2 * s, y + 2 * s, s, INK, cr.s().name);
    let bw = pw - 4 * s;
    c.rect(x + 2 * s, y + 8 * s, bw, 3 * s, GREY);
    let col = if cr.hp * 2 > max {
        0xFF48BB78
    } else if cr.hp * 5 > max {
        CURSOR
    } else {
        0xFFE53E3E
    };
    c.rect(x + 2 * s, y + 8 * s, (cr.hp.max(0) * bw as i32 / max) as usize, 3 * s, col);
    let mut t = Msg::new();
    t.push("PS ");
    t.num(cr.hp);
    t.push("/");
    t.num(max);
    text(c, x + 2 * s, y + 13 * s, s, INK, t.as_str());
}

/// Creatura disegnata dalla sua sagoma in `art`, scalata sul raggio `r`.
/// Colori: `o` corpo, `l` luce, `d` ombra, `e`/`#` inchiostro, `w` bianco.
fn mon<P: Pixel>(c: &mut Canvas<P>, cx: usize, cy: usize, r: usize, sp: usize) {
    let body = SPECIES[sp].body;
    let light = mix(body, WHITE, 110);
    let shade = mix(body, INK, 90);
    let cell = (r * 2 / SIZE).max(1);
    let (x0, y0) = (cx - cell * SIZE / 2, cy - cell * SIZE / 2);
    for (row, line) in ART[sp].iter().enumerate() {
        for (col, b) in line.bytes().enumerate() {
            let col_px = match b {
                b'#' | b'e' => INK,
                b'o' => body,
                b'l' => light,
                b'd' => shade,
                b'w' => WHITE,
                _ => continue,
            };
            c.rect(x0 + col * cell, y0 + row * cell, cell, cell, col_px);
        }
    }
}

/// Mappa complessiva: tutte le mappe in griglia 4 colonne, con i glifi colorati.
pub fn atlas<P: Pixel>(c: &mut Canvas<P>) {
    let (w, h) = (c.w, c.h);
    c.rect(0, 0, w, h, PANEL);
    let cell = ((w / 4) / world::W as usize).min((h / 5 - 30) / world::H as usize).max(1);
    let names = [
        "VERDEPOLI", "PERCORSO 1", "PERCORSO 2", "PERCORSO 3", "PERCORSO 4", "PERCORSO 5", "VALLENUOVA",
        "PERCORSO 6", "PORTO CIOTTOLO", "PERCORSO 7", "FERROFORTE", "PERCORSO 8", "CARTAVENTO",
        "PERCORSO 9", "FORBICIA", "PERCORSO 10", "NUVOLAGRIGIA", "LEGA ALTOFORTE",
    ];
    for m in 0..18u8 {
        let ox = (m as usize % 4) * (w / 4) + 8;
        let oy = (m as usize / 4) * (h / 5) + 26;
        text(c, ox, oy - 14, 1, INK, names[m as usize]);
        for y in 0..world::H {
            for x in 0..world::W {
                let col = match world::tile(m, x, y) {
                    '.' => 0xFF9AE6B4,
                    ',' => 0xFF2F855A,
                    '=' => 0xFFECC94B,
                    'T' => 0xFF276749,
                    'H' => 0xFFC53030,
                    'w' => 0xFF3182CE,
                    '<' | '>' => 0xFF805AD5,
                    _ => 0xFF4A5568,
                };
                c.rect(ox + x as usize * cell, oy + y as usize * cell, cell, cell, col);
            }
        }
        for n in world::NPCS.iter().filter(|n| n.map == m) {
            let col = match n.kind {
                NpcKind::Nurse => WHITE,
                NpcKind::Trainer => 0xFF805AD5,
                NpcKind::Talk => CURSOR,
            };
            c.rect(ox + n.x as usize * cell + cell / 4, oy + n.y as usize * cell + cell / 4, cell / 2, cell / 2, col);
        }
    }
}

/// Squadra: le tre creature con sprite, PS e tipo.
pub fn squad<P: Pixel>(c: &mut Canvas<P>, g: &Game) {
    let (w, h) = (c.w, c.h);
    c.rect(0, 0, w, h, PANEL);
    text(c, 16, 16, 3, INK, "SQUADRA");
    let cw = (w - 32) / 3;
    for (i, cr) in g.party.iter().enumerate() {
        let x = 16 + i * cw;
        let y = 80;
        c.rect(x, y, cw - 12, h - 110, 0xFFE2E8F0);
        c.frame(x, y, cw - 12, h - 110, INK);
        let cell = ((cw - 12) / 2 / SIZE).max(1);
        mon(c, x + (cw - 12) / 2, y + 20 + cell * SIZE / 2, cell * SIZE / 2 - 2, cr.sp);
        text(c, x + 10, y + h / 2 - 40, 2, INK, cr.s().name);
        let mut t = Msg::new();
        t.push("LV ");
        t.num(cr.lv as i32);
        text(c, x + 10, y + h / 2 - 16, 2, INK, t.as_str());
        let mut t = Msg::new();
        t.push("PS ");
        t.num(cr.hp);
        t.push("/");
        t.num(cr.max_hp());
        text(c, x + 10, y + h / 2 + 4, 2, INK, t.as_str());
        let bar = cw - 32;
        c.rect(x + 10, y + h / 2 + 26, bar, 6, GREY);
        let fill = bar * cr.hp.max(0) as usize / cr.max_hp().max(1) as usize;
        c.rect(x + 10, y + h / 2 + 26, fill, 6, 0xFF48BB78);
        let kind = match cr.s().kind {
            crate::battle::Kind::Sasso => "SASSO",
            crate::battle::Kind::Carta => "CARTA",
            crate::battle::Kind::Forbici => "FORBICI",
        };
        text(c, x + 10, y + h / 2 + 40, 2, INK, kind);
    }
}

/// Tavola di prova: tutti i mostri con nome, su griglia 10x5.
pub fn sheet<P: Pixel>(c: &mut Canvas<P>) {
    let (w, h) = (c.w, c.h);
    c.rect(0, 0, w, h, PANEL);
    let (cw, ch) = (w / 10, h / 5);
    for i in 0..50 {
        let (x, y) = ((i % 10) * cw, (i / 10) * ch);
        c.rect(x + 2, y + 2, cw - 4, ch - 4, 0xFFE2E8F0);
        mon(c, x + cw / 2, y + ch * 2 / 5, cw.min(ch) / 3, i);
        text(c, x + 4, y + ch - 12, 1, INK, SPECIES[i].name);
    }
}

/// Colori dei 25 personaggi: (pelle, capelli, abiti). Prima i 10 eroi, poi i 15 NPC.
const LOOK: [(u32, u32, u32); 25] = [
    (SKIN, 0xFF6B4226, 0xFF2F855A), (SKIN, 0xFF2D3748, 0xFFA0AEC0), (SKIN, 0xFFB7791F, 0xFF6B46C1),
    (0xFFE0A77A, 0xFFC05621, 0xFF975A16), (SKIN, 0xFFD69E2E, 0xFF276749), (0xFFB7791F, 0xFF1A202C, 0xFFDD6B20),
    (SKIN, 0xFF1A202C, 0xFF2D3748), (0xFFFFF5EB, 0xFFF6E05E, 0xFFEBF8FF), (SKIN, 0xFF718096, 0xFF4A5568),
    (SKIN, 0xFF553C9A, 0xFF3182CE), (SKIN, 0xFFC05621, 0xFFD53F8C), (SKIN, 0xFF9C4221, 0xFF1A202C),
    (SKIN, 0xFFA0AEC0, 0xFF744210), (SKIN, 0xFF2B6CB0, 0xFFC53030), (0xFFCBD5E0, 0xFFE2E8F0, 0xFF805AD5),
    (SKIN, 0xFF6B4226, 0xFFECC94B), (0xFFB7791F, 0xFF2D3748, 0xFF38A169), (SKIN, 0xFF744210, 0xFF805AD5),
    (SKIN, 0xFF1A202C, 0xFF319795), (SKIN, 0xFF4A5568, 0xFFD69E2E), (0xFFE0A77A, 0xFFF6E05E, 0xFF2B6CB0),
    (0xFFB7791F, 0xFF2D3748, 0xFF975A16), (SKIN, 0xFF805AD5, 0xFFED8936), (SKIN, 0xFF1A202C, 0xFF38A169),
    (SKIN, 0xFFA0AEC0, 0xFF553C9A),
];

/// Personaggio a tutta figura, dalla sagoma in `art` con i colori di `LOOK`.
fn figure<P: Pixel>(c: &mut Canvas<P>, x0: usize, y0: usize, cell: usize, sp: &[&str], look: (u32, u32, u32)) {
    let (skin, hair, cloth) = look;
    let shade = mix(cloth, INK, 90);
    let light = mix(cloth, WHITE, 110);
    for (row, line) in sp.iter().enumerate() {
        for (col, b) in line.bytes().enumerate() {
            let px = match b {
                b'#' | b'e' => INK,
                b'k' => skin,
                b'h' => hair,
                b'o' => cloth,
                b'd' => shade,
                b'l' => light,
                b'w' => 0xFFE2E8F0,
                b'y' => CURSOR,
                _ => continue,
            };
            c.rect(x0 + col * cell, y0 + row * cell, cell, cell, px);
        }
    }
}

/// Eroi a figura intera (battaglia), 5 per riga.
pub fn fullbody<P: Pixel>(c: &mut Canvas<P>) {
    let (w, h) = (c.w, c.h);
    c.rect(0, 0, w, h, PANEL);
    let (cw, ch) = (w / 5, h / 2);
    for i in 0..10 {
        let (x, y) = ((i % 5) * cw, (i / 5) * ch);
        c.rect(x + 4, y + 4, cw - 8, ch - 8, 0xFFE2E8F0);
        let cell = ((ch - 30) / FSIZE_H).max(1);
        figure(c, x + (cw - cell * FSIZE_W) / 2, y + 12, cell, &FULLBODY[i], LOOK[i]);
        text(c, x + 8, y + ch - 14, 1, INK, HERO_NAMES[i]);
    }
}

/// Ritratti grandi dei 10 eroi, 5 per riga.
pub fn portraits<P: Pixel>(c: &mut Canvas<P>) {
    let (w, h) = (c.w, c.h);
    c.rect(0, 0, w, h, PANEL);
    let (cw, ch) = (w / 5, h / 2);
    for i in 0..10 {
        let (x, y) = ((i % 5) * cw, (i / 5) * ch);
        c.rect(x + 4, y + 4, cw - 8, ch - 8, 0xFFE2E8F0);
        let cell = (cw - 24) / PSIZE;
        figure(c, x + (cw - cell * PSIZE) / 2, y + 12, cell, &PORTRAITS[i], LOOK[i]);
        text(c, x + 8, y + ch - 14, 1, INK, HERO_NAMES[i]);
    }
}

/// Tavola personaggi: 10 eroi sopra, 15 NPC sotto.
pub fn cast<P: Pixel>(c: &mut Canvas<P>) {
    let (w, h) = (c.w, c.h);
    c.rect(0, 0, w, h, PANEL);
    let (cw, ch) = (w / 10, h / 4);
    for i in 0..25 {
        let (col, row) = if i < 10 { (i, 0) } else { ((i - 10) % 10, 1 + (i - 10) / 10) };
        let (x, y) = (col * cw, row * ch);
        c.rect(x + 2, y + 2, cw - 4, ch - 4, 0xFFE2E8F0);
        let cell = (cw.min(ch) / 3 * 2 / SIZE).max(1);
        let sp: &[&str] = if i < 10 { &HEROES[i] } else { &PEOPLE[i - 10] };
        figure(c, x + cw / 2 - cell * SIZE / 2, y + 4, cell, sp, LOOK[i]);
        let name = if i < 10 { HERO_NAMES[i] } else { PEOPLE_NAMES[i - 10] };
        text(c, x + 4, y + ch - 12, 1, INK, name);
    }
}

const HERO_NAMES: [&str; 10] = ["ALBA", "KAEL", "MIRA", "BRUNN", "SELA", "ORON", "VESPER", "LIORA", "TARN", "NOX"];
const PEOPLE_NAMES: [&str; 15] = ["ANZIANO", "BAMBINA", "GUARDIA", "CONTADINO", "MERCANTE", "INFERMIERA", "RAGAZZO", "PESCATRICE", "SCOLARO", "FABBRO", "FRUTTIVENDOLA", "CUOCO", "PASTORE", "UFFICIALE", "NONNA"];

/// Testo con font 3x5 (solo maiuscole, cifre e punteggiatura). `\n` va a capo.
pub fn text<P: Pixel>(c: &mut Canvas<P>, x: usize, y: usize, s: usize, col: u32, t: &str) {
    let (mut cx, mut cy) = (x, y);
    for ch in t.chars() {
        if ch == '\n' {
            cx = x;
            cy += 6 * s;
            continue;
        }
        for (r, bits) in glyph(ch).iter().enumerate() {
            for k in 0..3 {
                if bits & (4u8 >> k) != 0 {
                    c.rect(cx + k * s, cy + r * s, s, s, col);
                }
            }
        }
        cx += 4 * s;
    }
}

/// Transizione: barre nere che si ritirano verso sinistra, `fade` da 16 a 1.
fn wipe<P: Pixel>(c: &mut Canvas<P>, fade: u32) {
    let (w, h) = (c.w, c.h);
    let bars = 12;
    let bh = h / bars;
    for i in 0..bars {
        let wd = (w * (fade as usize + i % 3) / 16).min(w);
        c.rect(0, i * bh, wd, bh + 1, 0xFF000000);
    }
}

fn glyph(ch: char) -> [u8; 5] {
    match ch {
        'A' => [0b010, 0b101, 0b111, 0b101, 0b101],
        'B' => [0b110, 0b101, 0b110, 0b101, 0b110],
        'C' => [0b011, 0b100, 0b100, 0b100, 0b011],
        'D' => [0b110, 0b101, 0b101, 0b101, 0b110],
        'E' => [0b111, 0b100, 0b110, 0b100, 0b111],
        'F' => [0b111, 0b100, 0b110, 0b100, 0b100],
        'G' => [0b011, 0b100, 0b101, 0b101, 0b011],
        'H' => [0b101, 0b101, 0b111, 0b101, 0b101],
        'I' => [0b111, 0b010, 0b010, 0b010, 0b111],
        'J' => [0b001, 0b001, 0b001, 0b101, 0b010],
        'K' => [0b101, 0b101, 0b110, 0b101, 0b101],
        'L' => [0b100, 0b100, 0b100, 0b100, 0b111],
        'M' => [0b101, 0b111, 0b111, 0b101, 0b101],
        'N' => [0b110, 0b101, 0b101, 0b101, 0b101],
        'O' => [0b010, 0b101, 0b101, 0b101, 0b010],
        'P' => [0b110, 0b101, 0b110, 0b100, 0b100],
        'Q' => [0b010, 0b101, 0b101, 0b110, 0b011],
        'R' => [0b110, 0b101, 0b110, 0b101, 0b101],
        'S' => [0b011, 0b100, 0b010, 0b001, 0b110],
        'T' => [0b111, 0b010, 0b010, 0b010, 0b010],
        'U' => [0b101, 0b101, 0b101, 0b101, 0b111],
        'V' => [0b101, 0b101, 0b101, 0b101, 0b010],
        'W' => [0b101, 0b101, 0b111, 0b111, 0b101],
        'X' => [0b101, 0b101, 0b010, 0b101, 0b101],
        'Y' => [0b101, 0b101, 0b010, 0b010, 0b010],
        'Z' => [0b111, 0b001, 0b010, 0b100, 0b111],
        '0' => [0b111, 0b101, 0b101, 0b101, 0b111],
        '1' => [0b010, 0b110, 0b010, 0b010, 0b111],
        '2' => [0b110, 0b001, 0b010, 0b100, 0b111],
        '3' => [0b110, 0b001, 0b010, 0b001, 0b110],
        '4' => [0b101, 0b101, 0b111, 0b001, 0b001],
        '5' => [0b111, 0b100, 0b110, 0b001, 0b110],
        '6' => [0b011, 0b100, 0b111, 0b101, 0b111],
        '7' => [0b111, 0b001, 0b010, 0b010, 0b010],
        '8' => [0b111, 0b101, 0b111, 0b101, 0b111],
        '9' => [0b111, 0b101, 0b111, 0b001, 0b110],
        '!' => [0b010, 0b010, 0b010, 0b000, 0b010],
        '.' => [0b000, 0b000, 0b000, 0b000, 0b010],
        ',' => [0b000, 0b000, 0b000, 0b010, 0b100],
        '-' => [0b000, 0b000, 0b111, 0b000, 0b000],
        ':' => [0b000, 0b010, 0b000, 0b010, 0b000],
        '/' => [0b001, 0b001, 0b010, 0b100, 0b100],
        '?' => [0b110, 0b001, 0b010, 0b000, 0b010],
        '>' => [0b100, 0b010, 0b001, 0b010, 0b100],
        '\'' => [0b010, 0b010, 0b000, 0b000, 0b000],
        _ => [0; 5],
    }
}

#[cfg(test)]
mod tests {
    use super::glyph;
    use crate::world::NPCS;

    #[test]
    fn npc_texts_have_glyphs() {
        for n in NPCS.iter() {
            for ch in n.text.chars().filter(|&c| c != '|' && c != ' ') {
                assert_ne!(glyph(ch), [0; 5], "missing glyph {ch:?} in {}", n.text);
            }
        }
    }

    #[test]
    fn npc_pages_fit_two_lines_of_26() {
        for n in NPCS.iter() {
            for page in n.text.split('|') {
                for line in page.split('\n') {
                    assert!(line.chars().count() <= 26, "too long: {line}");
                }
            }
        }
    }
}
