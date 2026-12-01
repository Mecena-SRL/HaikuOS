//! Autotile, livello sopra e blocchi fantasma.
//!
//! Una cella autotile guarda i 4 lati e i 4 angoli. Dove il vicino è diverso e "più in basso"
//! (rango minore: neve < sabbia < sentiero < palude < acqua < lava < montagna < muro < tetto) la
//! cella mostra il terreno del vicino con un bordo curvo: riva con schiuma, ciglio del sentiero,
//! crosta della lava. Gli angoli esterni si arrotondano, quelli interni prendono un raccordo,
//! così le macchie d'acqua o i sentieri sembrano disegnati a mano. Muri e tetti prendono invece
//! cornici e gronde sui lati aperti, le montagne si saldano in catene.
//! Il livello sopra (`Map.over`) si disegna dopo i personaggi: chiome, tetti, archi.

use super::*;
use crate::model::Piece;

/// Stile dei bordi di una tile autotile.
#[derive(Clone, Copy, PartialEq, Eq)]
enum St {
    Water,
    Lava,
    Path,
    Sand,
    Swamp,
    Snow,
    Soft,
    Wall,
    Roof,
    Mount,
}

fn style(art: &str) -> St {
    match art {
        "acqua" => St::Water,
        "lava" => St::Lava,
        "sentiero" => St::Path,
        "sabbia" => St::Sand,
        "palude" => St::Swamp,
        "neve" => St::Snow,
        "muro" | "casa" | "scaffale" => St::Wall,
        "tetto" => St::Roof,
        "montagna" => St::Mount,
        _ => St::Soft,
    }
}

/// Terreni che arrotondano i bordi (gli altri stili sono strutture).
fn terrain(st: St) -> bool {
    !matches!(st, St::Wall | St::Roof | St::Mount)
}

/// Chi copre chi: il bordo lo disegna la cella di rango maggiore. 0 = tile normale.
fn rank(art: &str, auto: bool) -> u8 {
    if !auto {
        return 0;
    }
    match art {
        "neve" => 1,
        "sabbia" => 2,
        "sentiero" => 3,
        "palude" => 4,
        "acqua" => 5,
        "lava" => 6,
        "montagna" => 7,
        "muro" | "casa" | "scaffale" => 8,
        "tetto" => 9,
        _ => 3,
    }
}

/// Colore del suolo di una tile vista da fuori (sotto un albero c'è erba).
fn ground(art: &str, col: u32) -> u32 {
    match art {
        "albero" | "montagna" | "pozzo" | "fiori" => GRASS,
        "cristallo" => STONE,
        "tavolo" | "letto" => FLOOR,
        "porta" => FACADE,
        "ponte" => WATER,
        _ => base_color(art, col),
    }
}

/// Vicinato di una cella autotile. Bit 0..3 = lati N E S O, angoli 0..3 = NE SE SO NO.
/// `open`: lato verso un vicino diverso e più basso; `same`: lato verso una cella uguale;
/// `inner`: angolo interno (due lati uguali, diagonale diversa e più bassa);
/// `col`: colore del terreno vicino (lati 0..3, diagonali 4..7).
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Nb {
    pub open: u8,
    pub same: u8,
    pub inner: u8,
    pub col: [u32; 8],
}

const D8: [(i32, i32); 8] = [(0, -1), (1, 0), (0, 1), (-1, 0), (1, -1), (1, 1), (-1, 1), (-1, -1)];
/// Lati di ogni angolo (NE, SE, SO, NO).
const CS: [(usize, usize); 4] = [(0, 1), (2, 1), (2, 3), (0, 3)];

/// Vicinato della cella (x, y) con simbolo `ch`; `at` = simbolo vicino (`None` fuori mappa,
/// che conta come uguale). `diag` = guarda anche gli angoli.
fn nb(p: &Project, ch: u8, art: &str, at: impl Fn(i32, i32) -> Option<u8>, x: i32, y: i32, diag: bool) -> Nb {
    let rk = rank(art, true);
    let mut n = Nb::default();
    let mut lower = 0u8;
    for (k, &(dx, dy)) in D8.iter().enumerate().take(if diag { 8 } else { 4 }) {
        let c = match at(x + dx, y + dy) {
            Some(c) if c != ch => c,
            _ => {
                n.same |= 1 << k;
                continue;
            }
        };
        let (a, _, col) = p.tile_def(c);
        // Porte e ponti fanno da raccordo: il muro, l'acqua o il sentiero continuano.
        if a == art || a == "porta" || a == "ponte" {
            n.same |= 1 << k;
            continue;
        }
        if rank(a, p.tile_flags(c).0) < rk {
            lower |= 1 << k;
            n.col[k] = ground(a, col);
        }
    }
    n.open = lower & 15;
    for (j, &(a, b)) in CS.iter().enumerate() {
        if n.same & (1 << a) != 0 && n.same & (1 << b) != 0 && lower & (1 << (4 + j)) != 0 {
            n.inner |= 1 << j;
        }
    }
    n
}

/// Vicinato a 4 lati della cella (x, y) del terreno, se è un'autotile a bordi morbidi (Mode 7).
pub(super) fn ground_nb(p: &Project, map: &Map, x: i32, y: i32) -> Option<Nb> {
    let ch = map.tile(x, y)?;
    let art = p.tile_def(ch).0;
    if !p.tile_flags(ch).0 || !terrain(style(art)) {
        return None;
    }
    Some(nb(p, ch, art, |x, y| map.tile(x, y), x, y, false))
}

/// Pezzo di bordo: contorno (verso l'interno della cella) e colore del vicino da mostrare.
struct Edge {
    pts: [(f32, f32); 8],
    n: usize,
    col: u32,
}

/// Bordi morbidi di una cella di terreno (16 unità): riempie il terreno dei vicini fuori dal
/// contorno curvo e ci passa sopra il bordo dello stile.
pub(super) fn soft_edges<S: Surface + ?Sized>(g: &mut G<S>, art: &str, c: u32, n: &Nb, h: u32, f: u32) {
    if n.open == 0 && n.inner == 0 {
        return;
    }
    let st = style(art);
    let (d, rr) = if matches!(st, St::Water | St::Lava) { (2.6, 7.0) } else { (2.2, 6.0) };
    let convex = |j: usize| n.open & (1 << CS[j].0) != 0 && n.open & (1 << CS[j].1) != 0;
    // Angolo j: dal sistema dell'angolo NO a quello vero.
    let corner = |j: usize, (x, y): (f32, f32)| match j {
        0 => (16.0 - x, y),
        1 => (16.0 - x, 16.0 - y),
        2 => (x, 16.0 - y),
        _ => (x, y),
    };
    // Lato k: (t lungo il lato, rientro) nella cella.
    let side = |k: usize, t: f32, i: f32| match k {
        0 => (t, i),
        1 => (16.0 - i, t),
        2 => (t, 16.0 - i),
        _ => (i, t),
    };
    let mut ed: [Edge; 8] = core::array::from_fn(|_| Edge { pts: [(0.0, 0.0); 8], n: 0, col: 0 });
    let mut ne = 0;
    // Angoli ai due capi di ogni lato (t = 0, t = 16).
    const ENDS: [(usize, usize); 4] = [(3, 0), (0, 1), (2, 1), (3, 2)];
    for k in 0..4 {
        if n.open & (1 << k) == 0 {
            continue;
        }
        let a = if convex(ENDS[k].0) { rr } else { 0.0 };
        let b = if convex(ENDS[k].1) { 16.0 - rr } else { 16.0 };
        let e = &mut ed[ne];
        for i in 0..5 {
            let t = a + (b - a) * i as f32 / 4.0;
            let wob = if i == 0 || i == 4 { 0.0 } else { (rnd(h, 50 + k as u32 * 5 + i) - 0.5) * 1.4 };
            e.pts[i as usize] = side(k, t, d + wob);
        }
        e.pts[5] = side(k, b, 0.0);
        e.pts[6] = side(k, a, 0.0);
        (e.n, e.col) = (7, n.col[k]);
        ne += 1;
    }
    for j in 0..4 {
        let e = &mut ed[ne];
        if convex(j) {
            // Fuori dall'arco di centro (rr, rr) e raggio rr - d.
            for i in 0..5 {
                let t = -PI / 2.0 - i as f32 * PI / 8.0;
                e.pts[i] = corner(j, (rr + (rr - d) * cos(t), rr + (rr - d) * sin(t)));
            }
            e.pts[5] = corner(j, (0.0, rr));
            e.pts[6] = corner(j, (0.0, 0.0));
            e.pts[7] = corner(j, (rr, 0.0));
            (e.n, e.col) = (8, n.col[CS[j].0]);
        } else if n.inner & (1 << j) != 0 {
            // Raccordo interno: quarto di cerchio di raggio d nell'angolo.
            for i in 0..4 {
                let t = i as f32 * PI / 6.0;
                e.pts[i] = corner(j, (d * cos(t), d * sin(t)));
            }
            e.pts[4] = corner(j, (0.0, d));
            e.pts[5] = corner(j, (0.0, 0.0));
            (e.n, e.col) = (6, n.col[4 + j]);
        } else {
            continue;
        }
        ne += 1;
    }
    // Contorni: per i lati i primi 5 punti, per gli angoli quelli dell'arco.
    let line = |e: &Edge| match e.n {
        7 => 5,
        8 => 5,
        _ => 4,
    };
    for e in &ed[..ne] {
        g.pg(&e.pts[..e.n]);
        g.go(e.col, 255);
    }
    let pass = |g: &mut G<S>, w: f32, rgb: u32, a: u8| {
        for e in &ed[..ne] {
            g.rb(&e.pts[..line(e)], w);
        }
        g.go(rgb, a);
    };
    let wave = if f == 0 { 0.0 } else { sin(f as f32 * 0.09 + h as f32) };
    match st {
        St::Water => {
            pass(g, 3.4, lt(c, 45), 110);
            pass(g, 1.1, WHITE, (185.0 + 50.0 * wave) as u8);
        }
        St::Lava => {
            pass(g, 2.2, 0x4A1E14, 255);
            pass(g, 0.8, 0xFFC93A, (170.0 + 70.0 * wave) as u8);
        }
        St::Path => pass(g, 1.0, dk(c, 35), 120),
        St::Sand => pass(g, 0.8, dk(c, 25), 90),
        St::Swamp => pass(g, 1.2, dk(c, 45), 160),
        St::Snow => pass(g, 1.0, 0xC9D6E6, 220),
        _ => pass(g, 0.9, dk(c, 40), 130),
    }
}

/// Cornici delle strutture: cimasa e base dei muri, colmo, gronda e testate dei tetti, catene
/// di montagne.
fn struct_edges<S: Surface + ?Sized>(g: &mut G<S>, art: &str, c: u32, n: &Nb) {
    let open = |k: usize| n.open & (1 << k) != 0 || n.same & (1 << k) == 0;
    match style(art) {
        St::Wall => {
            if open(0) {
                g.r(0.0, 0.0, 16.0, 2.0, 0.0);
                g.go(lt(c, 45), 255);
                g.r(0.0, 2.0, 16.0, 0.6, 0.0);
                g.go(dk(c, 70), 200);
            }
            if open(2) {
                g.r(0.0, 14.7, 16.0, 1.3, 0.0);
                g.go(dk(c, 95), 220);
            }
            for (k, x) in [(3, 0.0), (1, 15.0)] {
                if open(k) {
                    g.r(x, 0.0, 1.0, 16.0, 0.0);
                    g.go(dk(c, 85), 200);
                }
            }
        }
        St::Roof => {
            if open(0) {
                g.r(0.0, 0.0, 16.0, 1.6, 0.0);
                g.go(dk(c, 70), 255);
                g.r(0.0, 1.6, 16.0, 0.5, 0.0);
                g.go(lt(c, 60), 170);
            }
            if open(2) {
                g.r(0.0, 13.6, 16.0, 2.4, 0.0);
                g.go(dk(c, 75), 255);
                g.r(0.0, 13.6, 16.0, 0.5, 0.0);
                g.go(lt(c, 30), 200);
            }
            for (k, x) in [(3, 0.0), (1, 14.6)] {
                if open(k) {
                    g.r(x, 0.0, 1.4, 16.0, 0.0);
                    g.go(dk(c, 60), 230);
                }
            }
        }
        St::Mount => {
            // Selle di roccia verso le montagne accanto: la catena è continua.
            if n.same & 8 != 0 {
                g.pg(&[(0.0, 15.5), (0.0, 9.0), (2.6, 10.2), (4.6, 15.5)]);
            }
            if n.same & 2 != 0 {
                g.pg(&[(16.0, 15.5), (16.0, 9.0), (13.2, 10.6), (11.4, 15.5)]);
            }
            g.go(dk(c, 42), 255);
            if n.same & 4 != 0 {
                g.r(0.0, 14.6, 16.0, 1.4, 0.0);
                g.go(dk(c, 42), 255);
            }
        }
        _ => {}
    }
}

/// Chioma del livello sopra: si salda alle chiome vicine (`same`).
fn canopy<S: Surface + ?Sized>(g: &mut G<S>, c: u32, same: u8, h: u32) {
    // Ciuffi tondi; verso le chiome vicine un ciuffo centrato sul bordo, uguale nelle due celle.
    let body = |g: &mut G<S>, k: f32| {
        for &(x, y, r) in &[(5.2, 6.2, 4.6), (10.8, 6.0, 4.6), (8.0, 10.6, 5.0), (8.0, 4.2, 4.2), (4.6, 10.4, 3.6), (11.4, 10.4, 3.6)] {
            g.e(x, y, r - k, r - k);
        }
        for (b, x, y, rx, ry) in [(1, 8.0, 0.0, 6.6, 4.6), (4, 8.0, 16.0, 6.6, 4.6), (8, 0.0, 8.0, 4.6, 6.6), (2, 16.0, 8.0, 4.6, 6.6)] {
            if same & b != 0 {
                g.e(x, y, rx - k, ry - k);
            }
        }
        // Angolo pieno (due lati e la diagonale uguali): un ciuffo sull'angolo chiude il buco.
        for (b, x, y) in [(9 | 128, 0.0, 0.0), (3 | 16, 16.0, 0.0), (6 | 32, 16.0, 16.0), (12 | 64, 0.0, 16.0)] {
            if same & b == b {
                g.e(x, y, 5.0 - k, 5.0 - k);
            }
        }
    };
    body(g, 0.0);
    g.go(dk(c, 70), 255);
    body(g, 1.0);
    g.go(c, 255);
    for i in 0..4 {
        let (x, y) = pt(h, 60 + i, 3.0, 12.0);
        g.e(x, y, 2.2, 1.8);
    }
    g.go(lt(c, 45), 190);
    for i in 0..3 {
        let (x, y) = pt(h, 70 + i, 3.0, 13.0);
        g.e(x, y + 1.0, 1.8, 1.0);
    }
    g.go(dk(c, 35), 150);
}

/// Disegno di una tile del livello sopra: senza il suolo sotto dove ha senso.
fn draw_over<S: Surface + ?Sized>(g: &mut G<S>, art: &str, c: u32, hv: u32, f: u32, same: u8) {
    match art {
        "albero" => canopy(g, c, same, hv),
        "fiori" => flowers(g, hv, f),
        "pozzo" => well(g, c, 8.0, 13.5, 1.0),
        "cristallo" => crystals(g, c, f, 0.0, 15.0, 1.0),
        "montagna" => mountain(g, c, hv),
        "ponte" => bridge_deck(g, c, same & 5 != 0),
        _ => draw_art(g, art, c, hv, f, Ctx::default()),
    }
}

/// Disegna un livello della mappa (terreno o sopra) con l'angolo in (ox, oy) e celle di lato
/// `ts`; solo le celle in `cells` = [x0, y0, x1, y1) e sullo schermo. `alpha` < 255 = velato.
/// Le celle `' '` restano vuote.
pub fn map_layer<S: Surface + ?Sized>(s: &mut S, p: &Project, map: &Map, ox: i32, oy: i32, ts: i32, frame: u32, cells: [i32; 4], over: bool, alpha: u8) {
    if ts <= 0 || (over && map.over.len() != map.tiles.len()) {
        return;
    }
    let (w, h) = (s.width(), s.height());
    let tx0 = (-ox).div_euclid(ts).max(0).max(cells[0]);
    let ty0 = (-oy).div_euclid(ts).max(0).max(cells[1]);
    let tx1 = (w - ox + ts - 1).div_euclid(ts).min(map.w as i32).min(cells[2]);
    let ty1 = (h - oy + ts - 1).div_euclid(ts).min(map.h as i32).min(cells[3]);
    let grid = if over { &map.over } else { &map.tiles };
    let at = |x: i32, y: i32| map.tile(x, y).map(|_| grid[y as usize * map.w as usize + x as usize]);
    let def = |x: i32, y: i32| at(x, y).map(|ch| p.tile_def(ch));
    let mut g = G::new(s);
    g.alpha = alpha as u32;
    for ty in ty0..ty1 {
        for tx in tx0..tx1 {
            let ch = grid[ty as usize * map.w as usize + tx as usize];
            if ch == b' ' {
                continue;
            }
            let (art, _, col) = p.tile_def(ch);
            let (auto, anim) = p.tile_flags(ch);
            let fr = if anim { frame } else { 0 };
            let c = base_color(art, col);
            let hv = hash(tx, ty, ch as u32);
            g.cell(ox + tx * ts, oy + ty * ts, ts);
            let st = style(art);
            // Un tetto sopra che continua un tetto a terra (o viceversa) è la stessa forma.
            let other = if over { &map.tiles } else { &map.over };
            let join = |x: i32, y: i32| at(x, y).map(|c| if auto && c != ch && other.get(y as usize * map.w as usize + x as usize) == Some(&ch) { ch } else { c });
            let n = if auto || over { nb(p, ch, art, join, tx, ty, over || (auto && terrain(st))) } else { Nb::default() };
            if over {
                draw_over(&mut g, art, c, hv, fr, n.same);
                if auto && !terrain(st) {
                    struct_edges(&mut g, art, c, &n);
                }
                continue;
            }
            let mut cx = Ctx::default();
            if art == "porta" {
                cx.under = [def(tx - 1, ty), def(tx + 1, ty)].into_iter().flatten().find(|d| d.0 != "porta").map(|d| (d.0, base_color(d.0, d.2)));
            }
            let wet = |d: Option<(&str, bool, u32)>| d.map_or(false, |d| d.0 == "acqua");
            if art == "ponte" {
                cx.vert = wet(def(tx - 1, ty)) && wet(def(tx + 1, ty));
            }
            draw_art(&mut g, art, c, hv, fr, cx);
            if auto {
                if terrain(st) {
                    soft_edges(&mut g, art, c, &n, hv, fr);
                } else {
                    struct_edges(&mut g, art, c, &n);
                }
            } else if art == "acqua" {
                shore(&mut g, c, tx, ty, fr, |x, y| def(x, y).map_or(false, |d| d.0 != "acqua" && d.0 != "ponte"));
            }
            if !TALL.contains(&art) && def(tx, ty - 1).map_or(false, |d| TALL.contains(&d.0)) {
                g.r(0.0, 0.0, 16.0, 4.0, 0.0);
                g.go(0x000000, 45);
                g.r(0.0, 0.0, 16.0, 1.8, 0.0);
                g.go(0x000000, 45);
            }
        }
    }
}

/// Riva dritta dell'acqua senza autotile: acqua chiara e schiuma sui lati verso terra.
fn shore<S: Surface + ?Sized>(g: &mut G<S>, c: u32, tx: i32, ty: i32, frame: u32, land: impl Fn(i32, i32) -> bool) {
    let ph = sin(frame as f32 * 0.09 + (tx + ty) as f32) * 0.5;
    for (k, (dx, dy)) in [(0, -1), (0, 1), (-1, 0), (1, 0)].into_iter().enumerate() {
        if !land(tx + dx, ty + dy) {
            continue;
        }
        let (a, b, ww, hh) = [(0.0, 0.0, 16.0, 3.6), (0.0, 12.4, 16.0, 3.6), (0.0, 0.0, 3.6, 16.0), (12.4, 0.0, 3.6, 16.0)][k];
        g.r(a, b, ww, hh, 0.0);
        g.go(lt(c, 60), 120);
        let d = 1.0 + ph;
        let pts = match k {
            0 => [(0.0, d), (4.0, d + 0.6), (8.0, d), (12.0, d + 0.6), (16.0, d)],
            1 => [(0.0, 16.0 - d), (4.0, 15.4 - d), (8.0, 16.0 - d), (12.0, 15.4 - d), (16.0, 16.0 - d)],
            2 => [(d, 0.0), (d + 0.6, 4.0), (d, 8.0), (d + 0.6, 12.0), (d, 16.0)],
            _ => [(16.0 - d, 0.0), (15.4 - d, 4.0), (16.0 - d, 8.0), (15.4 - d, 12.0), (16.0 - d, 16.0)],
        };
        g.rb(&pts, 1.0);
        g.go(WHITE, 190);
    }
}

/// Livello sopra della mappa (dopo i personaggi).
pub fn map_over<S: Surface + ?Sized>(s: &mut S, p: &Project, map: &Map, ox: i32, oy: i32, ts: i32, frame: u32) {
    map_layer(s, p, map, ox, oy, ts, frame, [0, 0, i32::MAX, i32::MAX], true, 255);
}

/// Blocco fantasma con l'angolo in alto a sinistra in (ox, oy): anteprima sotto il cursore.
pub fn piece_ghost<S: Surface + ?Sized>(s: &mut S, p: &Project, pc: &Piece, ox: i32, oy: i32, ts: i32, alpha: u8) {
    let m = Map { w: pc.w, h: pc.h, tiles: pc.tiles.clone(), over: pc.over.clone(), ..Default::default() };
    if m.tiles.len() != pc.w as usize * pc.h as usize {
        return;
    }
    let all = [0, 0, i32::MAX, i32::MAX];
    map_layer(s, p, &m, ox, oy, ts, 0, all, false, alpha);
    map_layer(s, p, &m, ox, oy, ts, 0, all, true, alpha);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::parse;
    use alloc::format;

    const SRC: &str = "map m \"M\"\n  |.....\n  |.~~~.\n  |.~~~.\n  |.~~~.\n  |.....\n  :     |\n  :  r  |\nend\n";

    fn draw(src: &str, frame: u32, over: bool) -> Vec<u32> {
        let p = parse(src).unwrap();
        let mut buf = vec![0u32; 80 * 80];
        let mut s = Px { px: &mut buf, w: 80, h: 80 };
        if over {
            map_over(&mut s, &p, &p.maps[0], 0, 0, 16, frame);
        } else {
            map_tiles(&mut s, &p, &p.maps[0], 0, 0, 16, frame);
        }
        buf
    }

    #[test]
    fn autotile_rounds_corners() {
        let auto = draw(SRC, 0, false);
        let flat = draw(&format!("tile ~ acqua solid noauto\n{SRC}"), 0, false);
        // Angolo esterno della macchia d'acqua: con l'autotile si vede l'erba.
        let at = |b: &Vec<u32>, x: usize, y: usize| b[y * 80 + x];
        assert_ne!(at(&auto, 17, 17), at(&flat, 17, 17));
        assert_eq!(at(&auto, 17, 17), GRASS);
        // Il centro resta acqua uguale.
        assert_eq!(at(&auto, 40, 40), at(&flat, 40, 40));
    }

    #[test]
    fn anim_only_when_flagged() {
        assert_ne!(draw(SRC, 0, false), draw(SRC, 37, false));
        let still = format!("tile ~ acqua solid noanim\n{SRC}");
        assert_eq!(draw(&still, 0, false), draw(&still, 37, false));
    }

    #[test]
    fn over_layer_only_its_cells() {
        let b = draw(SRC, 0, true);
        for y in 0..80 {
            for x in 0..80 {
                let inside = (32..48).contains(&x) && (16..32).contains(&y);
                assert_eq!(b[y * 80 + x] != 0, inside, "{x},{y}");
            }
        }
    }

    #[test]
    fn ghost_of_every_piece() {
        let p = parse("").unwrap();
        let mut buf = vec![0u32; 160 * 160];
        let mut s = Px { px: &mut buf, w: 160, h: 160 };
        for b in crate::presets::PIECES {
            piece_ghost(&mut s, &p, &crate::presets::piece(b.0).unwrap(), 4, 4, 16, 150);
        }
        assert!(buf.iter().any(|&c| c != 0));
    }
}
