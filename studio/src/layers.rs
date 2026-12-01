//! Livelli e blocchi nell'editor della mappa: pennello sul terreno o sul livello sopra,
//! tavolozza dei blocchi (preset + progetto) con anteprima fantasma, "crea blocco dalla
//! selezione". Qui la logica; `editor.rs` e `ui.rs` hanno solo gli agganci.

use crate::art;
use crate::editor::{Editor, Field, Op, Row, Tool, K};
use crate::model::{Map, Piece, Project};
use crate::presets;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use haiku_engine::raster::Surface;

/// Livello su cui dipinge il pennello.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Layer {
    #[default]
    Terreno,
    /// Sopra i personaggi: tetti, chiome, archi. Non cambia la passabilità.
    Sopra,
}

/// Nomi dei livelli (interruttore nella barra degli strumenti).
pub const LAYERS: [(Layer, &str); 2] = [(Layer::Terreno, "Terreno"), (Layer::Sopra, "Sopra")];

/// Stato del pennello: livello, blocco scelto, selezione per un blocco nuovo.
#[derive(Clone, Debug, Default)]
pub struct Brush {
    pub layer: Layer,
    /// Indice in `pieces(proj)`.
    pub piece: usize,
    /// Il prossimo rettangolo sulla mappa diventa un blocco.
    pub grab: bool,
}

/// Simbolo nella cella (x, y) del livello; sopra, `' '` = vuoto. `None` fuori mappa.
pub fn get(m: &Map, l: Layer, x: i32, y: i32) -> Option<u8> {
    let t = m.tile(x, y)?;
    Some(match l {
        Layer::Terreno => t,
        Layer::Sopra => m.over_at(x, y).unwrap_or(b' '),
    })
}

pub fn set(m: &mut Map, l: Layer, x: i32, y: i32, ch: u8) -> bool {
    match l {
        Layer::Terreno => m.set(x, y, ch),
        Layer::Sopra => {
            let r = m.set_over(x, y, ch);
            // Livello sopra tutto vuoto = nessun livello (il file resta come prima).
            if m.over.iter().all(|&c| c == b' ') {
                m.over.clear();
            }
            r
        }
    }
}

/// Secchiello (4 vicini) sul livello. `false` se non cambia nulla.
pub fn flood(m: &mut Map, l: Layer, x: i32, y: i32, ch: u8) -> bool {
    let Some(from) = get(m, l, x, y) else { return false };
    if from == ch {
        return false;
    }
    let mut st = vec![(x, y)];
    while let Some((x, y)) = st.pop() {
        if get(m, l, x, y) == Some(from) {
            set(m, l, x, y, ch);
            st.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
        }
    }
    true
}

/// Blocchi disponibili: quelli preset (o la versione del progetto con lo stesso id), poi
/// quelli solo del progetto.
pub fn pieces(p: &Project) -> Vec<Piece> {
    let mut v: Vec<Piece> = presets::PIECES.iter().filter_map(|x| p.piece(x.0)).collect();
    v.extend(p.pieces.iter().filter(|x| presets::piece(&x.id).is_none()).cloned());
    v
}

/// Righe della tavolozza dei blocchi: nome, dimensioni, campione.
pub fn rows(ed: &Editor) -> Vec<Row> {
    pieces(&ed.proj)
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let sw = b.over.iter().chain(b.tiles.iter()).copied().find(|&c| c != b' ').unwrap_or(0);
            Row { label: b.name.clone(), note: format!("{}×{}", b.w, b.h), depth: 0, val: Some(i), swatch: sw }
        })
        .collect()
}

/// Tasto sulla tela: `l` cambia livello. `true` se usato.
pub fn key(ed: &mut Editor, c: char) -> bool {
    if c != 'l' {
        return false;
    }
    run(ed, Op::Layer(if ed.tiles.layer == Layer::Terreno { 1 } else { 0 }));
    true
}

/// Azioni dei livelli e dei blocchi.
pub fn run(ed: &mut Editor, op: Op) {
    match op {
        Op::Layer(i) => {
            ed.tiles.layer = LAYERS[i as usize % 2].0;
            if ed.tiles.layer == Layer::Terreno && ed.brush == b' ' {
                ed.brush = b'.';
            }
            ed.status = format!("Livello: {}", LAYERS[i as usize % 2].1);
            ed.status_err = false;
        }
        Op::Grab => {
            ed.tool = Tool::Blocco;
            ed.tiles.grab = true;
            ed.anchor = None;
            ed.status = "Trascina un rettangolo sulla mappa: diventa un blocco".into();
            ed.status_err = false;
        }
        _ => {}
    }
}

/// Posa il blocco scelto con l'angolo in alto a sinistra in (x, y).
pub fn stamp(ed: &mut Editor, x: i32, y: i32) {
    let Some(b) = pieces(&ed.proj).into_iter().nth(ed.tiles.piece) else { return };
    if ed.cur_map().is_none() {
        return;
    }
    ed.snap();
    ed.proj.maps[ed.map].stamp(&b, x, y);
    ed.status = format!("Posato: {}", b.name);
    ed.status_err = false;
}

/// Crea un blocco dal rettangolo (a, b) della mappa corrente (terreno e livello sopra).
pub fn grab(ed: &mut Editor, a: (i32, i32), b: (i32, i32)) {
    ed.tiles.grab = false;
    let Some(m) = ed.cur_map() else { return };
    let (x0, y0) = (a.0.min(b.0).max(0), a.1.min(b.1).max(0));
    let (x1, y1) = (a.0.max(b.0).min(m.w as i32 - 1), a.1.max(b.1).min(m.h as i32 - 1));
    if x1 < x0 || y1 < y0 {
        return;
    }
    let (w, h) = ((x1 - x0 + 1) as u16, (y1 - y0 + 1) as u16);
    let mut pc = Piece { w, h, ..Default::default() };
    for y in y0..=y1 {
        for x in x0..=x1 {
            pc.tiles.push(m.tile(x, y).unwrap_or(b' '));
            pc.over.push(m.over_at(x, y).unwrap_or(b' '));
        }
    }
    if pc.over.iter().all(|&c| c == b' ') {
        pc.over.clear();
    }
    let n = (1..).find(|n| ed.proj.piece(&format!("blocco{n}")).is_none()).unwrap_or(1);
    pc.id = format!("blocco{n}");
    pc.name = format!("Blocco {n}");
    ed.snap();
    ed.proj.pieces.push(pc);
    ed.tiles.piece = pieces(&ed.proj).len() - 1;
    ed.status = format!("Creato «Blocco {n}» ({w}×{h}): ora è nella tavolozza");
    ed.status_err = false;
}

/// Righe del pannello di destra per la scheda Mappa (livello e blocco).
pub fn form(ed: &Editor, v: &mut Vec<Field>) {
    let info = |l: &str, s: &str| Field { label: l.into(), t: K::Info, v: s.into(), line: 0, key: "" };
    v.push(Field { label: "Livello".into(), t: K::Head, v: String::new(), line: 0, key: "" });
    let on = if ed.tiles.layer == Layer::Terreno { "Terreno (L cambia)" } else { "Sopra (L cambia)" };
    v.push(info("Pennello su", on));
    if ed.tool == Tool::Blocco {
        v.push(Field { label: "Blocco".into(), t: K::Head, v: String::new(), line: 0, key: "" });
        if let Some(b) = pieces(&ed.proj).get(ed.tiles.piece) {
            v.push(info("Nome", &b.name));
            v.push(info("Id", &b.id));
            v.push(info("Dimensioni", &format!("{} × {}", b.w, b.h)));
            v.push(info("Livello sopra", if b.over.iter().any(|&c| c != b' ') { "Sì" } else { "No" }));
        }
        v.push(Field { label: "Crea blocco dalla selezione".into(), t: K::Btn(Op::Grab), v: String::new(), line: 0, key: "" });
    }
}

/// Tela della mappa: terreno, livello sopra (velato se si dipinge il terreno), blocco
/// fantasma sotto il cursore. `cells` = celle visibili [x0, y0, x1, y1).
pub fn draw<S: Surface + ?Sized>(s: &mut S, ed: &Editor, m: &Map, ox: i32, oy: i32, cs: i32, cells: [i32; 4]) {
    let p = &ed.proj;
    art::map_layer(s, p, m, ox, oy, cs, 0, cells, false, 255);
    let a = if ed.tiles.layer == Layer::Sopra { 255 } else { 110 };
    art::map_layer(s, p, m, ox, oy, cs, 0, cells, true, a);
    if ed.tool == Tool::Blocco && !ed.tiles.grab && ed.shown_map() == ed.map {
        if let Some(b) = pieces(p).get(ed.tiles.piece) {
            art::piece_ghost(s, p, b, ox + ed.cur.0 * cs, oy + ed.cur.1 * cs, cs, 150);
        }
    }
}

/// Nome mostrato per il livello corrente (barra in alto della tela).
pub fn label(ed: &Editor) -> String {
    match (ed.tool, ed.tiles.layer) {
        (Tool::Blocco, _) => pieces(&ed.proj).get(ed.tiles.piece).map(|b| b.name.clone()).unwrap_or_default(),
        (_, Layer::Sopra) => "livello sopra".to_string(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::EdKey;
    use crate::format;

    fn ed() -> Editor {
        let mut e = Editor::new(format::parse(&presets::starter("Prova")).unwrap());
        e.resize(1280, 800);
        e.open_map(0);
        e
    }

    #[test]
    fn paint_over_layer() {
        let mut e = ed();
        e.key(EdKey::Char('l'));
        assert_eq!(e.tiles.layer, Layer::Sopra);
        assert_eq!(e.palette()[0], b' ');
        e.brush = b'T';
        e.cur = (1, 1);
        e.key(EdKey::Enter);
        let m = e.cur_map().unwrap();
        assert_eq!((m.over_at(1, 1), m.tile(1, 1)), (Some(b'T'), Some(b'.')));
        // Gomma sul livello sopra: tutto vuoto = nessun livello.
        e.brush = b' ';
        e.key(EdKey::Enter);
        assert!(e.cur_map().unwrap().over.is_empty());
        e.key(EdKey::Ctrl('z'));
        assert_eq!(e.cur_map().unwrap().over_at(1, 1), Some(b'T'));
        e.key(EdKey::Char('l'));
        assert_eq!(e.tiles.layer, Layer::Terreno);
    }

    #[test]
    fn stamp_and_grab() {
        let mut e = ed();
        e.key(EdKey::Char('b'));
        assert_eq!(e.tool, Tool::Blocco);
        assert_eq!(e.side_rows().len(), presets::PIECES.len());
        e.set_side(0);
        e.cur = (1, 1);
        e.key(EdKey::Enter);
        let m = e.cur_map().unwrap();
        assert_eq!((m.over_at(1, 1), m.tile(1, 2), m.tile(2, 4)), (Some(b'r'), Some(b'r'), Some(b'+')));
        // Crea blocco dalla selezione: due angoli.
        e.run(Op::Grab);
        e.cur = (1, 1);
        e.key(EdKey::Enter);
        e.cur = (4, 4);
        e.key(EdKey::Enter);
        let b = e.proj.piece("blocco1").expect("blocco creato");
        assert_eq!((b.w, b.h, b.tiles[4], b.over[0]), (4, 4, b'r', b'r'));
        assert_eq!(e.tiles.piece, pieces(&e.proj).len() - 1);
        // Il blocco nuovo resta nel file.
        let back = format::parse(&format::write(&e.proj)).unwrap();
        assert_eq!(back.pieces, e.proj.pieces);
        // Posato altrove è uguale.
        e.cur = (10, 6);
        e.key(EdKey::Enter);
        assert_eq!(e.cur_map().unwrap().tile(10, 8), Some(b'h'));
    }

    #[test]
    fn canvas_draws_ghost() {
        let mut e = ed();
        e.key(EdKey::Char('b'));
        let mut px = vec![0u32; 1280 * 800];
        crate::ui::draw(&mut art::Px { px: &mut px, w: 1280, h: 800 }, &e, 1280, 800);
        let before = px.clone();
        e.cur = (3, 3);
        crate::ui::draw(&mut art::Px { px: &mut px, w: 1280, h: 800 }, &e, 1280, 800);
        assert_ne!(px, before, "il fantasma segue il cursore");
    }
}
