//! Mappe a tile (ASCII 16x12), NPC e passaggi tra le mappe. `no_std`.
//! Legenda: `.` erba, `=` sentiero, `,` erba alta (incontri), `#` muro,
//! `T` albero, `H` casa, `w` acqua (non attraversabile), `>` `<` passaggio tra le mappe.

pub const W: i32 = 16;
pub const H: i32 = 12;
pub const START: (i32, i32) = (7, 8);

/// Mappa 0: Verdepoli (città).
pub static TOWN: [&str; 12] = [
    "TTTTTTTTTTTTTTTT",
    "T..HHHH.....TT.T",
    "T..HHHH........T",
    "T...=..........T",
    "T...=..........T",
    "T...=..........T",
    "T...===========>",
    "T...=..........T",
    "T...=....TTT...T",
    "T...=..........T",
    "T..............T",
    "TTTTTTTTTTTTTTTT",
];

/// Mappa 1: Percorso 1 (erba alta e un allenatore).
pub static ROUTE: [&str; 12] = [
    "TTTTTTTTTTTTTTTT",
    "T.,,,,,........T",
    "T.,,,,,,,,,,,,,T",
    "T........,,,,,,T",
    "T........,,,,,,T",
    "T.........,,,,,T",
    "<.........,,,,,>",
    "T.........,,,,,T",
    "T..,,,.........T",
    "T..,,,,,,,,,...T",
    "T..............T",
    "TTTTTTTTTTTTTTTT",
];

/// Mappa 2: Percorso 2 (più erba, secondo allenatore, bivio a nord-est).
pub static ROUTE2: [&str; 12] = [
    "TTTTTTTTTTTTTTTT",
    "T.,,,,,,,,,,,,.T",
    "T.,,,,,.....,,,T",
    "T........,,,,,,>",
    "T.........,,,,,T",
    "T.........,,,,,T",
    "<..........,,,,T",
    "T.........,,,,,T",
    "T..,,,.........T",
    "T..,,,,,,,,,...T",
    "T..............T",
    "TTTTTTTTTTTTTTTT",
];

/// Mappa 3: Percorso 3 (bosco fitto, terzo allenatore).
pub static FOREST: [&str; 12] = [
    "TTTTTTTTTTTTTTTT",
    "T.TT..,,,,..TT.T",
    "T.T...,,,,,...TT",
    "T...,,,,,,,,...T",
    "TT.....T..,,,,,T",
    "T.....,,,......T",
    "<..,,,,,,,,....>",
    "T...,,,,,,,,...T",
    "T.TT....,,,,...T",
    "T..T.T.........T",
    "T..............T",
    "TTTTTTTTTTTTTTTT",
];

/// Mappa 4: Percorso 4 (ruscello con ponti di legno, quarto allenatore).
pub static RIVER: [&str; 12] = [
    "TTTTTTTTTTTTTTTT",
    "T..,,..wwwww...T",
    "T.,,,..wwwwww..T",
    "T...=====www...T",
    "T...=...wwwww..T",
    "T.,,,=.wwww,,,.T",
    "<....=,,,,,,,,.>",
    "T.....=,,,,,,..T",
    "T..,,.=.....,,.T",
    "T..,,,=........T",
    "T..............T",
    "TTTTTTTTTTTTTTTT",
];

/// Mappa 5: Percorso 5 (lago, vicolo cieco dal bivio, quinto allenatore).
pub static LAKE: [&str; 12] = [
    "TTTTTTTTTTTTTTTT",
    "T.....wwwwww...T",
    "T...wwwwwwwwww.T",
    "<..wwwwwwwwwww.T",
    "T.wwwwwwwwwwww.T",
    "T..wwwwwwwwwww.T",
    "T...wwwwwwwww..T",
    "T....,,,,,,,,,.T",
    "T..,,,,,,,,,,,.T",
    "T.............,T",
    "T...,,,,,,.....T",
    "TTTTTTTTTTTTTTTT",
];

/// Mappa 6: Vallenuova (città con case, piazza e sentiero).
pub static CITY: [&str; 12] = [
    "TTTTTTTTTTTTTTTT",
    "T.HHH.....HHH..T",
    "T.HHH.....HHH..T",
    "T..............T",
    "T..==========..T",
    "T..=........=..T",
    "<..=........=..T",
    "T..=........=..T",
    "T..==========..T",
    "T..............T",
    "T..............T",
    "TTTTTTTTTTTTTTTT",
];

/// Passaggi tra le mappe: (mappa, x, y) -> (mappa, x, y).
pub const WARPS: [(u8, i32, i32, u8, i32, i32); 12] = [
    (0, 15, 6, 1, 1, 6),
    (1, 0, 6, 0, 14, 6),
    (1, 15, 6, 2, 1, 6),
    (2, 0, 6, 1, 14, 6),
    (2, 15, 6, 3, 1, 6),
    (3, 0, 6, 2, 14, 6),
    (2, 15, 3, 5, 1, 3),
    (5, 0, 3, 2, 14, 3),
    (3, 15, 6, 4, 1, 6),
    (4, 0, 6, 3, 14, 6),
    (4, 15, 6, 6, 1, 6),
    (6, 0, 6, 4, 14, 6),
];

pub fn warp(m: u8, x: i32, y: i32) -> Option<(u8, i32, i32)> {
    WARPS.iter().find(|w| w.0 == m && w.1 == x && w.2 == y).map(|w| (w.3, w.4, w.5))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NpcKind {
    Talk,
    Trainer,
    Nurse,
}

#[derive(Clone, Copy)]
pub struct Npc {
    pub map: u8,
    pub x: i32,
    pub y: i32,
    pub kind: NpcKind,
    /// Pagine separate da `|`.
    pub text: &'static str,
}

pub static NPCS: [Npc; 12] = [
    Npc { map: 0, x: 2, y: 2, kind: NpcKind::Nurse, text: "LE TUE CREATURE|SONO GUARITE!" },
    Npc { map: 0, x: 11, y: 4, kind: NpcKind::Talk, text: "BENVENUTO A VERDEPOLI!|NELLE ERBE ALTE|VIVONO CREATURE." },
    Npc { map: 0, x: 12, y: 9, kind: NpcKind::Talk, text: "AD EST UN ALLENATORE|TI ASPETTA!" },
    Npc { map: 1, x: 9, y: 5, kind: NpcKind::Trainer, text: "EHI! SEI UN ALLENATORE?|TI SFIDO A UNA LOTTA!" },
    Npc { map: 2, x: 9, y: 5, kind: NpcKind::Trainer, text: "NON PASSI SENZA LOTTA!|SFIDAMI!" },
    Npc { map: 3, x: 9, y: 5, kind: NpcKind::Trainer, text: "IL BOSCO E MIO!|BATTITI SE CI RIESCI!" },
    Npc { map: 4, x: 6, y: 8, kind: NpcKind::Trainer, text: "IL PONTE NON SI PASSA|SENZA UNA LOTTA!" },
    Npc { map: 5, x: 3, y: 9, kind: NpcKind::Trainer, text: "QUESTO LAGO E IL MIO|REGNO!" },
    Npc { map: 6, x: 5, y: 2, kind: NpcKind::Talk, text: "BENVENUTO A VALLENUOVA!|QUI SI STUDIA|E SI COMBATTE." },
    Npc { map: 6, x: 11, y: 5, kind: NpcKind::Talk, text: "LA PALESTRA E A NORD.|SERVONO TRE VITTORIE." },
    Npc { map: 6, x: 9, y: 9, kind: NpcKind::Talk, text: "IL LAGO A OVEST|E PIENO DI CREATURE." },
    Npc { map: 0, x: 4, y: 9, kind: NpcKind::Talk, text: "LA STRADA VA AD EST.|SEGUI IL SENTIERO." },
];

pub fn map(m: u8) -> &'static [&'static str; 12] {
    match m {
        0 => &TOWN,
        1 => &ROUTE,
        2 => &ROUTE2,
        3 => &FOREST,
        4 => &RIVER,
        5 => &LAKE,
        _ => &CITY,
    }
}

pub fn tile(m: u8, x: i32, y: i32) -> char {
    if x < 0 || y < 0 || x >= W || y >= H {
        return '#';
    }
    map(m)[y as usize].as_bytes()[x as usize] as char
}

pub fn walkable(m: u8, x: i32, y: i32) -> bool {
    matches!(tile(m, x, y), '.' | '=' | ',' | '<' | '>')
}

pub fn npc_at(m: u8, x: i32, y: i32) -> Option<usize> {
    NPCS.iter().position(|n| n.map == m && n.x == x && n.y == y)
}
