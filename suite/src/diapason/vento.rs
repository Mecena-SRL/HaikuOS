//! «Vento di mare», il brano con cui Diapason si apre la prima volta: Sol maggiore, 94 al minuto, 42
//! battute, solo strumenti registrati. La batteria è la presa di un batterista vero; le altre parti sono
//! scritte nota per nota e suonate seguendolo (`mano`).
use super::mano::{chitarra, presa, Aria, Corde, Mano, S};
use super::{plugin::Slot, sound::patch, Body, Chord, Groove, Kind, Marker, Note, Region, Song, BATTUTA, HATS, KICK, TOMS};
use alloc::{vec, vec::Vec};

/// Un accordo come lo tiene ognuno: la chitarra di accompagnamento, quella col capotasto, il basso, la mano
/// sinistra e le voci di mezzo del pianoforte, gli archi (violoncelli, viole, violini).
struct Accordo {
    root: u8,
    q: u8,
    corde: Corde,
    capo: Corde,
    basso: u8,
    sinistra: [u8; 3],
    mezzo: [u8; 2],
    archi: [u8; 3],
}
const fn acc(root: u8, q: u8, corde: Corde, capo: Corde, basso: u8, sinistra: [u8; 3], mezzo: [u8; 2], archi: [u8; 3]) -> Accordo {
    Accordo { root, q, corde, capo, basso, sinistra, mezzo, archi }
}
static ACCORDI: [Accordo; 6] = [
    acc(7, 0, [43, 47, 50, 55, 62, 67], [0, 0, 55, 62, 67, 71], 31, [43, 50, 59], [62, 67], [43, 59, 67]),
    acc(0, 0, [0, 48, 52, 55, 62, 67], [48, 52, 55, 60, 67, 72], 36, [48, 55, 62], [60, 64], [48, 60, 67]),
    acc(4, 1, [40, 47, 52, 55, 62, 67], [0, 52, 59, 64, 67, 71], 28, [40, 52, 59], [62, 67], [40, 59, 67]),
    acc(2, 0, [0, 0, 50, 57, 62, 66], [0, 50, 57, 62, 66, 69], 38, [38, 50, 57], [62, 66], [50, 57, 66]),
    acc(7, 0, [0, 47, 50, 55, 62, 67], [0, 0, 59, 62, 67, 71], 35, [47, 55, 62], [62, 67], [47, 62, 67]),
    acc(9, 1, [0, 45, 52, 55, 60, 64], [45, 52, 57, 60, 64, 69], 33, [45, 52, 60], [60, 64], [45, 60, 69]),
];
const SOL: u8 = 0;
const DO: u8 = 1;
const MI: u8 = 2;
const RE: u8 = 3;
const SI: u8 = 4;
const LA: u8 = 5;
/// Un accordo per battuta: attacco, strofa, ritornello, strofa, ritornello, finale.
const GIRO: [u8; 42] = [
    MI, DO, SOL, RE, SOL, DO, MI, RE, SI, DO, LA, RE, DO, SOL, RE, MI, DO, SI, LA, RE, //
    SOL, DO, MI, RE, SI, DO, LA, RE, DO, SOL, RE, MI, DO, SI, LA, RE, DO, SI, LA, SOL, SOL, SOL,
];

/// Una battuta di melodia: (sedicesimo, altezza, sedicesimi).
type Battuta = &'static [(u8, u8, u8)];
const ATTACCO: [Battuta; 4] = [&[], &[(10, 79, 6)], &[(2, 78, 2), (4, 74, 10)], &[(6, 78, 3), (9, 76, 1), (10, 74, 6)]];
const STROFA: [Battuta; 8] = [
    &[(2, 71, 2), (4, 74, 3), (7, 72, 1), (8, 71, 3), (11, 69, 1), (12, 67, 4)],
    &[(2, 64, 2), (4, 67, 6), (14, 67, 1), (15, 69, 1)],
    &[(0, 71, 3), (4, 74, 3), (7, 76, 1), (8, 74, 3), (11, 71, 5)],
    &[(2, 69, 2), (4, 66, 10)],
    &[(2, 71, 2), (4, 74, 3), (7, 76, 1), (8, 79, 5), (14, 78, 2)],
    &[(0, 76, 3), (3, 74, 1), (4, 72, 2), (6, 74, 8)],
    &[(2, 72, 2), (4, 76, 3), (7, 74, 1), (8, 72, 3), (11, 71, 1), (12, 69, 4)],
    &[(0, 67, 4), (4, 66, 8), (14, 74, 1), (15, 76, 1)],
];
/// La seconda volta la stessa frase si prende più libertà.
const STROFA2: [Battuta; 8] = [
    &[(1, 69, 1), (2, 71, 2), (4, 74, 3), (7, 72, 1), (8, 71, 3), (11, 69, 1), (12, 67, 4)],
    &[(2, 64, 1), (3, 67, 5), (10, 76, 2), (12, 74, 3), (15, 69, 1)],
    &[(0, 71, 3), (4, 74, 2), (6, 76, 2), (8, 79, 3), (11, 74, 5)],
    &[(2, 71, 1), (3, 69, 3), (6, 66, 6), (13, 69, 1), (14, 71, 2)],
    &[(0, 74, 3), (4, 74, 3), (7, 76, 1), (8, 79, 3), (11, 81, 1), (12, 79, 2), (14, 78, 2)],
    &[(0, 76, 3), (3, 74, 1), (4, 72, 2), (6, 74, 6), (13, 71, 1), (14, 72, 2)],
    &[(2, 72, 1), (3, 74, 1), (4, 76, 4), (8, 72, 3), (11, 71, 1), (12, 69, 4)],
    &[(0, 67, 4), (4, 66, 6), (10, 69, 2), (12, 72, 2), (14, 74, 1), (15, 76, 1)],
];
const RITORNELLO: [Battuta; 8] = [
    &[(0, 79, 3), (3, 78, 1), (4, 79, 2), (6, 76, 7), (14, 74, 1), (15, 76, 1)],
    &[(0, 79, 3), (3, 81, 1), (4, 83, 2), (6, 79, 7), (14, 79, 1), (15, 81, 1)],
    &[(0, 81, 3), (3, 79, 1), (4, 78, 2), (6, 74, 7), (14, 74, 1), (15, 78, 1)],
    &[(0, 79, 3), (3, 78, 1), (4, 76, 2), (6, 71, 7), (14, 74, 1), (15, 76, 1)],
    &[(0, 79, 3), (3, 78, 1), (4, 79, 2), (6, 84, 7), (14, 83, 1), (15, 81, 1)],
    &[(0, 83, 3), (3, 81, 1), (4, 79, 2), (6, 74, 5), (12, 76, 2), (14, 79, 2)],
    &[(0, 81, 3), (3, 79, 1), (4, 76, 2), (6, 72, 4), (10, 74, 2), (12, 76, 4)],
    &[(0, 74, 6), (6, 78, 2), (8, 81, 7)],
];
const FINALE: [Battuta; 6] = [
    &[(0, 79, 3), (3, 78, 1), (4, 79, 2), (6, 76, 8)],
    &[(0, 74, 6), (6, 71, 8)],
    &[(2, 72, 2), (4, 76, 4), (8, 74, 3), (11, 72, 1), (12, 69, 4)],
    &[(0, 74, 8), (8, 79, 8)],
    &[(4, 83, 12)],
    &[],
];

/// La chitarra: il pizzico della strofa in due versi, e le pennate del ritornello.
const PIZZICO: [&[u8; 16]; 2] = [b"P..32.1.p.3.2.31", b"P.3.21..p..3.12."];
const PENNATE: [&[u8; 16]; 2] = [b"D.duD..u..duD.du", b"D..uD.du.uduD..u"];
const PENNATE2: [&[u8; 16]; 2] = [b"D..uD..u.uduD.d.", b"D.duD..u..d.D.du"];

/// Il basso, due battute alla volta come la cassa: (sedicesimo, grado, sedicesimi). Grado: 0 fondamentale,
/// 1 quinta, 2 ottava, 3 la nota che porta all'accordo dopo, 4 un colpo muto.
type Giro = [&'static [(u8, u8, u8)]; 2];
const BASSO_PIANO: Giro = [&[(0, 0, 7), (8, 0, 2), (10, 0, 6)], &[(0, 0, 7), (8, 0, 4), (12, 1, 2), (14, 3, 2)]];
const BASSO_STROFA: Giro = [&[(0, 0, 6), (7, 4, 1), (8, 0, 2), (10, 0, 4), (14, 1, 2)], &[(0, 0, 2), (2, 0, 5), (8, 0, 3), (11, 4, 1), (12, 2, 2), (14, 3, 2)]];
const BASSO_FORTE: Giro = [&[(0, 0, 3), (3, 4, 1), (4, 0, 2), (6, 1, 2), (8, 0, 2), (10, 2, 2), (12, 1, 2), (14, 3, 2)], &[(0, 0, 2), (2, 0, 4), (6, 2, 2), (8, 0, 3), (11, 4, 1), (12, 0, 2), (14, 3, 1), (15, 3, 1)]];

/// Il finale rallenta.
fn rallenta(v: &mut [Note]) {
    let da = 37 * BATTUTA;
    for n in v {
        let piu = |t: u32| t + (t.saturating_sub(da) as u64 * t.saturating_sub(da) as u64 / BATTUTA as u64 / 11) as u32;
        (n.at, n.len) = (piu(n.at), piu(n.end()) - piu(n.at));
    }
}

/// Dentro una frase di otto battute la forza cresce fino alla sesta e poi si posa.
fn arco(at: u32, da: u32) -> f32 {
    let x = ((at - da) % (8 * BATTUTA)) as f32 / (8 * BATTUTA) as f32;
    if x < 0.7 { x / 0.7 } else { (1.0 - x) / 0.3 }
}

struct Gente {
    aria: Aria,
    giro: Vec<&'static Accordo>,
}
/// La battuta della presa che suona sulla battuta 0 del brano: la strofa comincia dalla quarta.
const PRESA: u32 = 12;

impl Gente {
    /// Il pianoforte dalla battuta `da`: la melodia sopra, che arriva un attimo prima, e sotto le due mani col
    /// pedale, che si cambia a ogni accordo.
    fn pianoforte(&self, da: u32, frasi: &[Battuta], forza: f32, pieno: bool) -> Vec<Note> {
        let (io, inizio) = (Mano(5, -2, 9.0, 7.0), da * BATTUTA);
        let mut v = Vec::new();
        for (b, frase) in frasi.iter().enumerate() {
            let (b, a) = (da + b as u32, self.giro[(da as usize) + b]);
            // Il pedale si alza appena dopo che il nuovo accordo è suonato.
            let pedale = io.quando(&self.aria, (b + 1) * BATTUTA, PRESA, 0) + 70;
            let mut nota = |s: u32, key: u8, len: u32, f: f32, tardi: u32, i: u32| {
                let at = b * BATTUTA + s * S;
                let da = io.quando(&self.aria, at, PRESA, i) + tardi;
                v.push(Note { at: da, len: (len * S).min(pedale.saturating_sub(da)).max(S / 2), key, vel: io.forza(f, at, i, 3.5) });
            };
            for &(s, key, len) in *frase {
                let (s, len, at) = (s as u32, len as u32, b * BATTUTA + s as u32 * S);
                let f = forza + arco(at, inizio) * 9.0 + (key as f32 - 74.0) * 0.7 + if len >= 4 { 5.0 } else if len == 1 { -9.0 } else { 0.0 } + if s == 0 { 3.0 } else { 0.0 };
                nota(s, key, len + 3, f, 0, 0);
                if pieno {
                    // L'ottava sotto, più piano; sulle note lunghe la mano prende anche l'accordo.
                    nota(s, key - 12, len + 2, f - 20.0, 7, 1);
                    if len >= 5 && key > a.mezzo[1] + 2 {
                        (0..2).for_each(|k| nota(s, a.mezzo[k], 12, f - 27.0, 14 + 9 * k as u32, 2 + k as u32));
                    }
                }
            }
            let sotto = forza - 24.0 + arco(b * BATTUTA, inizio) * 6.0;
            let sinistra: &[(u32, usize, f32)] = match (pieno, b % 2) {
                _ if b >= 39 => &[(0, 0, 2.0), (0, 1, -4.0), (0, 2, 0.0)],
                (true, 0) => &[(0, 0, 9.0), (3, 1, -3.0), (6, 2, 0.0), (10, 1, -4.0), (12, 2, -2.0)],
                (true, _) => &[(0, 0, 9.0), (4, 1, -4.0), (6, 2, 1.0), (8, 0, 2.0), (11, 1, -5.0), (14, 2, -3.0)],
                (_, 0) => &[(0, 0, 4.0), (6, 1, -4.0), (8, 2, 0.0)],
                _ => &[(0, 0, 4.0), (4, 1, -4.0), (10, 2, -1.0)],
            };
            if b < 40 && (b >= 4 || b == 1) {
                for (i, &(s, k, f)) in sinistra.iter().enumerate() {
                    nota(s, a.sinistra[k], 32, sotto + f, 10 + if b >= 39 { 45 * i as u32 } else { 0 }, 8 + i as u32);
                }
                if pieno {
                    nota(0, a.sinistra[0] - 12, 32, sotto + 7.0, 6, 14);
                }
            }
        }
        v
    }

    fn basso(&self, da: u32, n: u32, giro: &Giro, forza: f32) -> Vec<Note> {
        let io = Mano(3, 5, 4.0, 5.0);
        let mut v: Vec<Note> = Vec::new();
        for b in da..da + n {
            let (r, dopo) = (self.giro[b as usize].basso, self.giro[b as usize + 1].basso);
            for &(s, grado, len) in giro[(b % 2) as usize] {
                let at = b * BATTUTA + s as u32 * S;
                let key = match grado {
                    1 => if r > 33 { r - 5 } else { r + 7 },
                    2 => r + 12,
                    // Un passo prima dell'accordo dopo, da sopra o da sotto, dentro la scala di Sol.
                    3 if s == 15 => dopo + if r > dopo { 1 + (dopo % 12 != 11 && dopo % 12 != 6) as u8 } else { 0 } - if r > dopo { 0 } else { 1 },
                    3 if r > dopo => dopo + if matches!(dopo % 12, 6 | 11) { 1 } else { 2 },
                    3 => dopo - if matches!(dopo % 12, 0 | 7) { 1 } else { 2 },
                    _ => r,
                };
                let muto = grado == 4;
                let da = io.quando(&self.aria, at, PRESA, 0);
                let f = forza + if s == 0 { 5.0 } else if muto { -38.0 } else if s % 4 != 0 { -5.0 } else { 0.0 };
                // Le note lunghe legano; quella prima del rullante si toglie per fargli posto.
                v.push(Note { at: da, len: if muto { S / 5 } else { len as u32 * S - S / 6 }, key: key.max(28), vel: io.forza(f, at, 0, 5.0) });
            }
        }
        v
    }

    /// Gli archi: ogni leggio passa da una nota all'altra senza staccare l'arco, e non tutti insieme.
    fn archi(&self, da: u32, n: u32, voci: core::ops::Range<usize>, sopra: &[(u8, u8)], forza: f32) -> Vec<Note> {
        let mut v = Vec::new();
        for voce in voci {
            let (io, mut b) = (Mano(40 + voce as u32, -35, 14.0, 12.0), da);
            while b < da + n {
                let key = self.giro[b as usize].archi[voce];
                // La stessa nota su due accordi non si ripete.
                let dura = (b..da + n).take_while(|&x| self.giro[x as usize].archi[voce] == key).count() as u32;
                let at = io.quando(&self.aria, b * BATTUTA, PRESA, 0);
                v.push(Note { at, len: dura * BATTUTA + S / 2, key, vel: io.forza(forza, b * BATTUTA, 0, 4.0) });
                b += dura;
            }
        }
        // Il canto dei violini, in minime.
        let (io, mut at) = (Mano(44, -30, 14.0, 12.0), da * BATTUTA);
        for &(key, mezzi) in sopra {
            let len = mezzi as u32 * 8 * S;
            v.push(Note { at: io.quando(&self.aria, at, PRESA, 0), len: len + S / 2, key, vel: io.forza(forza + 6.0, at, 0, 4.0) });
            at += len;
        }
        v
    }

    /// Lo shaker: il braccio va e viene, forte sul battito.
    fn percussioni(&self, da: u32, cembalo: bool) -> Vec<Note> {
        let io = Mano(9, 3, 5.0, 6.0);
        (da * 16..(da + 8) * 16).flat_map(|p| {
            let (at, s) = (p * S, p % 16);
            let nota = |key, f, q| Note { at: io.quando(&self.aria, at, PRESA, key as u32), len: S, key, vel: io.forza(f, at, key as u32, q) };
            [Some(nota(70, [66.0, 24.0, 44.0, 30.0][s as usize % 4], 7.0)), (cembalo && s % 8 == 4).then(|| nota(54, 70.0, 6.0))].into_iter().flatten()
        }).collect()
    }
}

pub fn brano() -> Song {
    let mut s = Song { bpm: 94, key: 7, cycle: (12, 20), click: false, ..Song::default() };
    let sezioni = [(0, 4, "Intro"), (4, 8, "Strofa"), (12, 8, "Ritornello"), (20, 8, "Strofa"), (28, 8, "Ritornello"), (36, 6, "Finale")];
    s.markers = sezioni.iter().map(|&(at, len, n)| Marker { at, len, name: n.into() }).collect();
    let g = Gente { aria: Aria::default(), giro: GIRO.iter().map(|&i| &ACCORDI[i as usize]).collect() };
    s.chords = g.giro.iter().enumerate().map(|(b, a)| Chord { at: b as u32 * BATTUTA, root: a.root, q: a.q }).collect();

    let batte = |x, y, parts| Body::Drums(Groove { who: 5, x, y, parts, fill: 50, swing: 0 });
    let mut traccia = |nome: &str, kind, suono: &str, (vol, pan, sala, eq): (u8, i8, u8, [i8; 4]), pezzi: Vec<(usize, Body)>| {
        let t = s.add_track(kind, Some(patch(suono)));
        let t = &mut s.tracks[t];
        (t.name, t.vol, t.pan, t.fx.reverb, t.fx.eq_on, t.fx.eq) = (nome.into(), vol, pan, sala, true, eq);
        t.regions = pezzi.into_iter().map(|(i, mut b)| {
            let (da, len) = (sezioni[i].0 * BATTUTA, sezioni[i].1 * BATTUTA);
            if let Body::Midi(v) = &mut b {
                if i == 5 {
                    rallenta(v);
                }
                v.iter_mut().for_each(|n| n.at = n.at.saturating_sub(da));
                v.sort_by_key(|n| (n.at, n.key));
            }
            Region::new(da, len, sezioni[i].2, b)
        }).collect();
        s.tracks.len() - 1
    };
    // La strofa la tiene leggera, il ritornello lo apre; sull'ultimo colpo un piatto e basta.
    let ultimo = presa(PRESA + 36, 1).filter(|n| n.at < S && n.key == 36).chain([Note { at: 20, len: BATTUTA, key: 49, vel: 62 }]).map(|n| Note { at: n.at + 36 * BATTUTA, ..n });
    traccia("Batteria", Kind::Drummer, "Batteria Studio", (73, 0, 14, [0, -2, 1, 4]), vec![
        (1, batte(40, 14, KICK | HATS)), (2, batte(70, 74, KICK | HATS | TOMS)), (3, batte(60, 40, KICK | HATS | TOMS)), (4, batte(80, 84, KICK | HATS | TOMS)), (5, Body::Midi(ultimo.collect())),
    ]);
    traccia("Percussioni", Kind::Drummer, "Batteria Studio", (62, 22, 18, [-6, -3, 0, 3]), vec![(2, Body::Midi(g.percussioni(12, false))), (4, Body::Midi(g.percussioni(28, true)))]);
    let mut fine = g.basso(36, 3, &BASSO_PIANO, 66.0);
    fine.push(Note { at: 39 * BATTUTA + 30, len: 2 * BATTUTA, key: 31, vel: 64 });
    traccia("Basso", Kind::Inst, "Basso elettrico", (55, 0, 2, [0, 1, 2, 0]), vec![
        (1, Body::Midi(g.basso(4, 8, &BASSO_PIANO, 54.0))), (2, Body::Midi(g.basso(12, 8, &BASSO_FORTE, 78.0))), (3, Body::Midi(g.basso(20, 8, &BASSO_STROFA, 60.0))), (4, Body::Midi(g.basso(28, 8, &BASSO_FORTE, 82.0))), (5, Body::Midi(fine)),
    ]);
    let giri = |da: usize, n: usize, d: &[&'static [u8; 16]; 2], capo: bool| (da..da + n).map(|b| (if capo { g.giro[b].capo } else { g.giro[b].corde }, d[b % 2])).collect::<Vec<_>>();
    let ch = |m, da: u32, n, d, capo, f| Body::Midi(chitarra(&g.aria, m, da, PRESA, &giri(da as usize, n, d, capo), f));
    let (uno, due) = (Mano(1, -4, 7.0, 6.0), Mano(2, 6, 9.0, 8.0));
    traccia("Chitarra", Kind::Inst, "Chitarra acustica", (69, -28, 14, [-7, -3, 3, 5]), vec![
        (0, ch(uno, 0, 4, &PIZZICO, false, 58.0)), (1, ch(uno, 4, 8, &PIZZICO, false, 52.0)), (2, ch(uno, 12, 8, &PENNATE, false, 68.0)), (3, ch(uno, 20, 8, &PIZZICO, false, 58.0)), (4, ch(uno, 28, 8, &PENNATE, false, 76.0)),
        (5, ch(uno, 36, 3, &PIZZICO, false, 50.0)),
    ]);
    traccia("Chitarra 2", Kind::Inst, "Chitarra acustica", (67, 32, 16, [-8, -3, 3, 5]), vec![(2, ch(due, 12, 8, &PENNATE2, true, 64.0)), (4, ch(due, 28, 8, &PENNATE2, true, 72.0))]);
    let p = |da, f: &[Battuta], forza, pieno| Body::Midi(g.pianoforte(da, f, forza, pieno));
    traccia("Pianoforte", Kind::Inst, "Pianoforte intimo", (73, 6, 22, [-2, -2, 1, 1]), vec![
        (0, p(0, &ATTACCO, 62.0, false)), (1, p(4, &STROFA, 61.0, false)), (2, p(12, &RITORNELLO, 84.0, true)), (3, p(20, &STROFA2, 66.0, false)), (4, p(28, &RITORNELLO, 92.0, true)), (5, p(36, &FINALE, 66.0, false)),
    ]);
    // I violini tengono lo scheletro del ritornello, un'ottava di distanza dal pianoforte.
    let canto: &[(u8, u8)] = &[(76, 2), (79, 1), (74, 1), (78, 2), (76, 1), (71, 1), (72, 1), (76, 1), (74, 1), (79, 1), (76, 1), (72, 1), (74, 1), (78, 1)];
    let archi = traccia("Archi", Kind::Inst, "Archi", (66, -4, 32, [-4, -1, 1, 3]), vec![
        (2, Body::Midi(g.archi(12, 8, 0..3, &[], 58.0))), (3, Body::Midi(g.archi(24, 4, 0..2, &[], 52.0))), (4, Body::Midi(g.archi(28, 8, 0..3, canto, 62.0))), (5, Body::Midi(g.archi(36, 5, 0..3, &[], 50.0))),
    ]);
    // Gli archi crescono e si posano: è l'arco, non il tasto, a fare la forza.
    s.tracks[archi].auto_vol = [(12, 48), (13, 64), (16, 66), (19, 71), (20, 50), (24, 46), (26, 60), (28, 69), (30, 71), (32, 69), (35, 77), (36, 66), (38, 60), (40, 46), (41, 8)].iter().map(|&(b, v)| (b * BATTUTA, v)).collect();
    // Tutti nella stessa sala, e il nastro a tenerli insieme.
    s.master.fxs.extend(["compressore on carattere=4 soglia=-15 rapporto=2 attacco=30 ritorno=200 recupera=1", "saturazione on tipo=0 spinta=4 tono=5"].iter().filter_map(|t| Slot::from_text(t)));
    s.master.vol = 80;
    // Chi missa alza un filo il ritornello.
    s.master.auto_vol = [(0, 82), (4, 80), (11, 80), (12, 84), (19, 84), (20, 80), (27, 81), (28, 86), (35, 86), (36, 81)].iter().map(|&(b, v)| (b * BATTUTA, v)).collect();
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn il_brano_e_intero() {
        let s = brano();
        assert_eq!((s.tracks.len(), s.end() / s.bar(), s.chords.len(), s.master.fxs.len()), (7, 42, 42, 2));
        assert_eq!(Song::from_text(&s.to_text()).unwrap(), s);
        for r in s.tracks.iter().flat_map(|t| &t.regions) {
            let v = super::super::gen::notes(&s, r);
            assert!(!v.is_empty() && v.iter().all(|n| n.at < r.len), "{}", r.name);
            // Suonato, non scritto: fuori dalla griglia ma vicino, e con tante forze diverse.
            let fuori = v.iter().filter(|n| n.at % S > 4 && n.at % S < S - 4).count();
            assert!(fuori * 2 > v.len() || r.at == 36 * BATTUTA, "{}: {fuori} su {}", r.name, v.len());
        }
    }
}
