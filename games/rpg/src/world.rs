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
    "<..=........=..>",
    "T..=........=..T",
    "T..==========..T",
    "T..............T",
    "T..............T",
    "TTTTTTTTTTTTTTTT",
];

/// Mappe 7-12: nuove città e percorsi (Porto, Ferroforte, Cartavento).
pub static ROUTE6: [&str; 12] = [
    "TTTTTTTTTTTTTTTT",
    "T..,,,,..,,,,..T",
    "T.,,,,..,,,,,..T",
    "T.........,,,..T",
    "T..==========..T",
    "T..=.,,,,,,=...T",
    "<..=..,,,,.=...>",
    "T..=...,,,,=...T",
    "T..==========..T",
    "T....,,,,,,....T",
    "T..............T",
    "TTTTTTTTTTTTTTTT",
];

pub static PORTO: [&str; 12] = [
    "TTTTTTTTTTTTTTTT",
    "T.HH.....wwww..T",
    "T.HH.....wwww..T",
    "T.........wwww.T",
    "T..==........wT.",
    "T..=..........T.",
    "<..=........w.>.",
    "T..=...........T",
    "T..==.........T.",
    "T.....wwwwww...T",
    "T..............T",
    "TTTTTTTTTTTTTTTT",
];

pub static ROUTE7: [&str; 12] = [
    "TTTTTTTTTTTTTTTT",
    "T..TTT....,,,,.T",
    "T..T.....,,,,,.T",
    "T.........,,,..T",
    "T.,,,,......T..T",
    "T.,,,,......TTTT",
    "<.,,,,........>.",
    "T.,,,,,,,,,....T",
    "T..==.........T.",
    "T..=.,,,,,,=...T",
    "T..=..........T.",
    "TTTTTTTTTTTTTTTT",
];

pub static FERRO: [&str; 12] = [
    "TTTTTTTTTTTTTTTT",
    "T##..HH....##..T",
    "T##..HH....##..T",
    "T..............T",
    "T..##..##......T",
    "T..##....=====T.",
    "<.......=...H..>",
    "T.......=......T",
    "T..==========..T",
    "T..............T",
    "T..............T",
    "TTTTTTTTTTTTTTTT",
];

pub static ROUTE8: [&str; 12] = [
    "TTTTTTTTTTTTTTTT",
    "T..,,,,.........",
    "T..,,,,,,,......",
    "T.........,,,,..",
    "T.........,,,,..",
    "T..==..........T",
    "<..=......,,,,,>",
    "T..=......,,,,T.",
    "T..==........TT.",
    "T.............T.",
    "T..............T",
    "TTTTTTTTTTTTTTTT",
];

pub static CARTA: [&str; 12] = [
    "TTTTTTTTTTTTTTTT",
    "T.HHH.....HH..T.",
    "T.HHH.....HH..T.",
    "T..............T",
    "T..==========..T",
    "T..=........=..T",
    "<..=........=..>",
    "T..=........=..T",
    "T..==========..T",
    "T..............T",
    "T..............T",
    "TTTTTTTTTTTTTTTT",
];

/// Mappe 13-17: percorsi 9-10, città Forbicia e Nuvolagrigia, Lega Altoforte.
pub static ROUTE9: [&str; 12] = [
    "TTTTTTTTTTTTTTTT",
    "T..,,,,,.....,,.",
    "T.,,,,,,,......T",
    "T.........,,,,..",
    "T..==========..T",
    "T..=..,,,,,,=..T",
    "<..=....,,,,=..>",
    "T..=..,,,,,,=..T",
    "T..==========..T",
    "T..,,,.........T",
    "T..............T",
    "TTTTTTTTTTTTTTTT",
];

pub static FORBICIA: [&str; 12] = [
    "TTTTTTTTTTTTTTTT",
    "T.HH.HH.....HH.T",
    "T.HH.HH.....HH.T",
    "T..............T",
    "T..==========..T",
    "T..=........=..T",
    "<..=..##.....=..",
    "T..=..##.....=..",
    "T..==========..T",
    "T..............T",
    "T..............T",
    "TTTTTTTTTTTTTTTT",
];

pub static ROUTE10: [&str; 12] = [
    "TTTTTTTTTTTTTTTT",
    "T..,,,,.........",
    "T..,,,,,,,......",
    "T.........,,,,..",
    "T.........,,,,..",
    "T..==..........T",
    "<..=......,,,,,>",
    "T..=......,,,,T.",
    "T..==........TT.",
    "T.............T.",
    "T..............T",
    "TTTTTTTTTTTTTTTT",
];

pub static NUVOLA: [&str; 12] = [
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

pub static LEGA: [&str; 12] = [
    "TTTTTTTTTTTTTTTT",
    "T##############T",
    "T#............#T",
    "T#............#T",
    "T#............#T",
    "T#....=====...#T",
    "T#....=...=...#T",
    "<#....=...=...#T",
    "T#....=...=...#T",
    "T#....=====...#T",
    "T##############T",
    "TTTTTTTTTTTTTTTT",
];

/// Passaggi tra le mappe: (mappa, x, y) -> (mappa, x, y).
pub const WARPS: [(u8, i32, i32, u8, i32, i32); 34] = [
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
    (6, 15, 6, 7, 1, 6),
    (7, 0, 6, 6, 14, 6),
    (7, 15, 6, 8, 1, 6),
    (8, 0, 6, 7, 14, 6),
    (8, 15, 6, 9, 1, 6),
    (9, 0, 6, 8, 14, 6),
    (9, 15, 6, 10, 1, 6),
    (10, 0, 6, 9, 14, 6),
    (10, 15, 6, 11, 1, 6),
    (11, 0, 6, 10, 14, 6),
    (11, 15, 6, 12, 1, 6),
    (12, 0, 6, 11, 14, 6),
    (12, 15, 6, 13, 1, 6),
    (13, 0, 6, 12, 14, 6),
    (13, 15, 6, 14, 1, 6),
    (14, 0, 6, 13, 14, 6),
    (14, 15, 6, 15, 1, 6),
    (15, 0, 6, 14, 14, 6),
    (15, 15, 6, 16, 1, 6),
    (16, 0, 6, 15, 14, 6),
    (16, 15, 6, 17, 1, 6),
    (17, 0, 6, 16, 14, 6),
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

pub static NPCS: [Npc; 23] = [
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
    Npc { map: 7, x: 6, y: 5, kind: NpcKind::Talk, text: "QUESTO PRATO E PIENO|DI CREATURE." },
    Npc { map: 8, x: 4, y: 3, kind: NpcKind::Talk, text: "BENVENUTO A PORTO|CIOTTOLO!|IL MOLO E A EST." },
    Npc { map: 9, x: 3, y: 4, kind: NpcKind::Talk, text: "LA MINIERA E SOTTO|LA MONTAGNA." },
    Npc { map: 10, x: 9, y: 5, kind: NpcKind::Talk, text: "FERROFORTE:|LA CITTA DEL FERRO." },
    Npc { map: 11, x: 4, y: 4, kind: NpcKind::Talk, text: "IL PONTE E PERICOLOSO|CON LA NEBBIA." },
    Npc { map: 12, x: 6, y: 2, kind: NpcKind::Talk, text: "CARTAVENTO:|CARTE E LIBRI ANTICHI." },
    Npc { map: 14, x: 5, y: 3, kind: NpcKind::Talk, text: "FORBICIA:|LA CITTA DELLE LAME." },
    Npc { map: 16, x: 5, y: 2, kind: NpcKind::Talk, text: "NUVOLAGRIGIA|SOPRA LE NUBI." },
    Npc { map: 17, x: 8, y: 3, kind: NpcKind::Talk, text: "LA LEGA ALTOFORTE:|SOLO I MIGLIORI." },
    Npc { map: 13, x: 5, y: 5, kind: NpcKind::Talk, text: "IL PERCORSO 9|PORTA AL NORD." },
    Npc { map: 15, x: 4, y: 4, kind: NpcKind::Talk, text: "IL PERCORSO 10|E PIENO DI ERBA ALTA." },
];

pub fn map(m: u8) -> &'static [&'static str; 12] {
    match m {
        0 => &TOWN,
        1 => &ROUTE,
        2 => &ROUTE2,
        3 => &FOREST,
        4 => &RIVER,
        5 => &LAKE,
        6 => &CITY,
        7 => &ROUTE6,
        8 => &PORTO,
        9 => &ROUTE7,
        10 => &FERRO,
        11 => &ROUTE8,
        12 => &CARTA,
        13 => &ROUTE9,
        14 => &FORBICIA,
        15 => &ROUTE10,
        16 => &NUVOLA,
        _ => &LEGA,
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
