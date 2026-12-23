//! «Vento di mare», il brano con cui Diapason si apre la prima volta: Sol maggiore, 100 al minuto, 36
//! battute. Suonano gli strumenti del sistema; melodia e archi sono scritti nota per nota, gli
//! altri seguono gli accordi.
use super::{plugin::Slot, sound::patch, Body, Chord, Groove, Kind, Marker, Note, Player, Region, Song, HATS, KICK, PERC, TOMS, TPQ};
use alloc::vec::Vec;

/// (altezza, sedicesimi); altezza 0 = pausa.
type Frase = &'static [(u8, u8)];

const STROFA: Frase = &[
    (0, 4), (71, 4), (74, 6), (72, 2), (76, 8), (74, 4), (72, 4), (71, 6), (69, 2), (67, 8), (69, 12), (0, 4),
    (0, 4), (71, 4), (74, 6), (76, 2), (79, 8), (76, 4), (74, 4), (76, 6), (74, 2), (71, 8), (74, 12), (0, 4),
];
const RITORNELLO: Frase = &[
    (79, 6), (78, 2), (79, 4), (74, 4), (76, 12), (74, 2), (76, 2), (79, 6), (78, 2), (76, 4), (71, 4), (74, 12), (0, 4),
    (79, 6), (81, 2), (83, 4), (79, 4), (81, 6), (79, 2), (76, 8), (79, 6), (78, 2), (76, 4), (74, 4), (78, 8), (74, 4), (69, 4),
];
const PONTE: Frase = &[(76, 12), (74, 4), (72, 12), (71, 4), (71, 8), (74, 8), (78, 8), (74, 4), (0, 4)];
const FINALE: Frase = &[(79, 12), (76, 4), (76, 16), (74, 16), (79, 16)];
/// Il controcanto dei violini nel ritornello, sopra gli accordi tenuti.
const VIOLINI: Frase = &[
    (74, 8), (71, 4), (74, 4), (76, 12), (72, 4), (71, 8), (76, 8), (74, 8), (69, 8),
    (74, 4), (76, 4), (79, 8), (79, 4), (76, 4), (74, 8), (76, 8), (71, 4), (74, 4), (78, 8), (74, 8),
];
/// Le tre voci sotto, una battuta per accordo: Sol, Do, Mi minore, Re.
const VOCI: [[u8; 3]; 4] = [[55, 62, 67], [55, 60, 64], [52, 59, 67], [54, 57, 62]];

fn canta(f: Frase, giu: u8, vel: u8) -> Vec<Note> {
    let mut at = 0;
    f.iter().filter_map(|&(k, n)| {
        let (da, len) = (at, n as u32 * TPQ / 4);
        at += len;
        // Il tempo forte pesa un poco di più, e così le note alte; fra una nota e l'altra un respiro.
        let forza = vel - 4 + if da % (4 * TPQ) == 0 { 8 } else { 0 } + k.saturating_sub(70);
        (k > 0).then(|| Note { at: da, len: len - TPQ / 24, key: k - giu, vel: forza })
    }).collect()
}

fn tieni(battute: u32, vel: u8) -> impl Iterator<Item = Note> {
    let b = 4 * TPQ;
    (0..battute).flat_map(move |i| VOCI[i as usize % 4].into_iter().map(move |key| Note { at: i * b, len: b - TPQ / 24, key, vel }))
}

fn ordina(mut v: Vec<Note>) -> Vec<Note> {
    v.sort_by_key(|n| (n.at, n.key));
    v
}

pub fn brano() -> Song {
    let mut s = Song { bpm: 100, key: 7, cycle: (12, 20), click: false, ..Song::default() };
    let bar = s.bar();
    let sezioni = [(0, 4, "Intro"), (4, 8, "Strofa"), (12, 8, "Ritornello"), (20, 4, "Ponte"), (24, 8, "Ritornello"), (32, 4, "Finale")];
    s.markers = sezioni.iter().map(|&(at, len, n)| Marker { at, len, name: n.into() }).collect();
    for b in 0..36 {
        let (root, q) = match b {
            20..24 => [(4, 1), (0, 0), (7, 0), (2, 0)][b as usize - 20],
            33 => (0, 0),
            32.. => (7, 0),
            _ => [(7, 0), (0, 0), (4, 1), (2, 0)][b as usize % 4],
        };
        s.chords.push(Chord { at: b * bar, root, q });
    }
    let batte = |who, x, y, parts, fill| Body::Drums(Groove { who, x, y, parts, fill, swing: 6 });
    let segue = |kind, style, x, y| Body::Session(Player { kind, style, x, y });
    let mut traccia = |nome: &str, kind, suono: &str, vol, pan, pezzi: Vec<(usize, Body)>| {
        let t = s.add_track(kind, Some(patch(suono)));
        let v = pezzi.into_iter().map(|(i, b)| Region::new(sezioni[i].0 * bar, sezioni[i].1 * bar, sezioni[i].2, b)).collect();
        let t = &mut s.tracks[t];
        (t.name, t.vol, t.pan, t.regions) = (nome.into(), vol, pan, v);
        // La mano: chi tiene il tempo sbaglia poco, chi canta di più.
        let mano = match nome {
            "Batteria" | "Percussioni" | "Chitarra" => 15,
            "Basso" => 25,
            _ => 40,
        };
        t.fxs.extend(Slot::from_text(&alloc::format!("humanize on time={mano} vel=40")));
    };
    let tutto = KICK | HATS | TOMS;
    traccia("Batteria", Kind::Drummer, "Batteria Studio", 63, 0, alloc::vec![
        (1, batte(1, 30, 45, KICK | HATS, 30)), (2, batte(0, 55, 70, tutto, 50)), (3, batte(1, 20, 40, KICK | HATS, 20)), (4, batte(0, 60, 78, tutto, 60)),
    ]);
    traccia("Percussioni", Kind::Drummer, "Batteria Studio", 47, 24, alloc::vec![(2, batte(10, 50, 55, PERC, 0)), (4, batte(10, 60, 60, PERC, 0))]);
    traccia("Basso", Kind::Inst, "Basso elettrico", 37, 0, alloc::vec![
        (1, segue(0, 0, 40, 50)), (2, segue(0, 1, 50, 62)), (3, segue(0, 0, 30, 45)), (4, segue(0, 1, 70, 66)), (5, segue(0, 0, 20, 45)),
    ]);
    traccia("Chitarra", Kind::Inst, "Chitarra acustica", 61, -18, alloc::vec![
        (0, segue(2, 9, 30, 50)), (1, segue(2, 9, 40, 50)), (2, segue(2, 8, 45, 58)), (4, segue(2, 8, 55, 62)), (5, segue(2, 9, 20, 40)),
    ]);
    traccia("Pianoforte", Kind::Inst, "Pianoforte intimo", 55, 16, alloc::vec![
        (1, segue(1, 5, 30, 40)), (2, segue(1, 4, 40, 50)), (3, segue(1, 5, 60, 45)), (4, segue(1, 4, 60, 55)), (5, segue(1, 5, 20, 35)),
    ]);
    let archi = || Body::Midi(ordina(canta(VIOLINI, 0, 72).into_iter().chain(tieni(8, 60)).collect()));
    traccia("Archi", Kind::Inst, "Archi", 57, 8, alloc::vec![(2, archi()), (4, archi())]);
    traccia("Flauto", Kind::Inst, "Flauto", 74, 0, alloc::vec![
        (1, Body::Midi(canta(STROFA, 24, 78))), (2, Body::Midi(canta(RITORNELLO, 24, 92))), (3, Body::Midi(canta(PONTE, 24, 74))), (4, Body::Midi(canta(RITORNELLO, 24, 96))), (5, Body::Midi(canta(FINALE, 24, 72))),
    ]);
    traccia("Cori", Kind::Inst, "Coro aah", 53, -12, alloc::vec![(2, Body::Midi(tieni(8, 62).collect())), (4, Body::Midi(tieni(8, 70).collect()))]);
    s.master.vol = 80;
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn il_brano_e_intero() {
        let s = brano();
        assert_eq!((s.tracks.len(), s.end() / s.bar(), s.chords.len()), (8, 36, 36));
        for (f, b) in [(STROFA, 8), (RITORNELLO, 8), (PONTE, 4), (FINALE, 4), (VIOLINI, 8)] {
            assert_eq!(f.iter().map(|n| n.1 as u32).sum::<u32>(), b * 16);
        }
        assert_eq!(Song::from_text(&s.to_text()).unwrap(), s);
        assert!(s.tracks.iter().flat_map(|t| &t.regions).all(|r| !super::super::gen::notes(&s, r).is_empty()));
    }
}
