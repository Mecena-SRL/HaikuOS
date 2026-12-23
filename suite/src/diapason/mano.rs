//! La mano: come una persona suona ciò che è scritto. Il tempo lo tiene un batterista vero e gli altri
//! lo seguono, ognuno col suo modo di arrivare e il suo tocco. Tutto deterministico: stesso seme, stessa
//! esecuzione.
use super::gen::hash;
use super::{Note, BATTUTA, TPQ};
use alloc::{vec, vec::Vec};

/// Un sedicesimo.
pub const S: u32 = TPQ / 4;
/// La presa comincia un soffio dopo la griglia, così anche chi anticipa sta dentro il suo pezzo.
const DOPO: i32 = 30;
/// 64 battute di un batterista vero (suite/suoni/presa.py; Groove MIDI Dataset di Google, CC BY 4.0).
static PRESA: &[u8] = include_bytes!("presa.bin");
/// Le battute della presa, a frasi di otto: strofa col charleston (0-39), ride (40-47), charleston.
const BATTUTE: u32 = 64;
/// Da dove si comincia a leggerla in cima al brano.
pub const PRIMA: u32 = 16;

fn colpi() -> impl Iterator<Item = Note> {
    PRESA.chunks_exact(4).map(|c| {
        let x = u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
        Note { at: x >> 14, len: S / 2, key: (x >> 7 & 127) as u8, vel: (x & 127) as u8 }
    })
}

/// I colpi delle battute `da..da + n` della presa, dall'inizio della prima.
pub fn presa(da: u32, n: u32) -> impl Iterator<Item = Note> {
    let da = da % BATTUTE * BATTUTA;
    colpi().filter_map(move |c| {
        let at = c.at as i32 - da as i32;
        let passo = (at + S as i32 / 2).div_euclid(S as i32);
        (0..(n * 16) as i32).contains(&passo).then(|| Note { at: (at + DOPO).max(0) as u32, ..c })
    })
}

/// Da -1 a 1.
fn caso(x: u32) -> f32 {
    (hash(x) % 2001) as f32 / 1000.0 - 1.0
}

/// Dove cade davvero ogni sedicesimo della presa: è quello che gli altri seguono.
pub struct Aria(Vec<i32>);

impl Default for Aria {
    fn default() -> Aria {
        let mut v = vec![(0, 0); (BATTUTE * 16) as usize];
        // Un sedicesimo su quattro, un battito: quanto ci arriva di solito.
        let mut solito = [(0, 0); 4];
        for c in colpi() {
            let p = (c.at + S / 2) / S;
            let d = c.at as i32 - (p * S) as i32;
            for e in [&mut v[(p % (BATTUTE * 16)) as usize], &mut solito[p as usize % 4]] {
                *e = (e.0 + d, e.1 + 1);
            }
        }
        Aria(v.iter().enumerate().map(|(i, e)| if e.1 > 0 { e.0 / e.1 } else { solito[i % 4].0 / solito[i % 4].1 }.clamp(-45, 45)).collect())
    }
}

/// Una persona: chi è (il seme), quanto sta dietro al batterista, quanto ondeggia piano da un battito
/// all'altro e quanto sbaglia ogni nota (tick: uno e mezzo per millesimo a 94 al minuto).
#[derive(Clone, Copy)]
pub struct Mano(pub u32, pub i32, pub f32, pub f32);

impl Mano {
    /// Quando suona davvero la nota scritta al tick `at`; `i` distingue le note di uno stesso momento.
    pub fn quando(&self, aria: &Aria, at: u32, presa: u32, i: u32) -> u32 {
        let (p, b) = (at + presa * BATTUTA + S / 2, at / TPQ);
        let (a, z) = (caso(self.0 * 7919 + b), caso(self.0 * 7919 + b + 1));
        let piano = (a + (z - a) * (at % TPQ) as f32 / TPQ as f32) * self.2;
        let svelto = (caso(self.0 * 31 + at * 3 + i) + caso(self.0 * 57 + at + i * 5)) * 0.5 * self.3;
        (at as i32 + DOPO + aria.0[(p / S % (BATTUTE * 16)) as usize] + self.1 + (piano + svelto) as i32).max(0) as u32
    }
    /// La forza: `v` più un po' di caso, fino a `quanto`.
    pub fn forza(&self, v: f32, at: u32, i: u32, quanto: f32) -> u8 {
        (v + caso(self.0 * 131 + at + i * 977) * quanto).clamp(8.0, 127.0) as u8
    }
}

/// Una mano sulle corde: posizione per posizione, quali corde e quando. `0` = la corda non suona.
pub type Corde = [u8; 6];

/// Un colpo sulla chitarra: tick scritto, corda, nota, forza, ritardo dentro la pennata.
struct Colpo(u32, usize, u8, f32, u32);

/// La chitarra: `giri` sono le battute da `da`, ognuna con la posizione e il disegno di sedici passi.
/// - `D` pennata piena in giù, `d` in giù leggera sulle corde alte, `u` in su;
/// - `P` pollice e canto insieme, `p` pollice sul basso alternato, `1`-`4` le dita dalla prima corda in giù.
///
/// Una corda suona finché non la si ripizzica o la mano non cambia posizione.
pub fn chitarra(aria: &Aria, m: Mano, da: u32, presa: u32, giri: &[(Corde, &[u8; 16])], forza: f32) -> Vec<Note> {
    let mut v = Vec::new();
    for (b, (corde, disegno)) in giri.iter().enumerate() {
        let basso = corde.iter().position(|&k| k > 0).unwrap_or(0);
        for (s, &c) in disegno.iter().enumerate() {
            let at = (da + b as u32) * BATTUTA + s as u32 * S;
            let accento = if s % 8 == 4 && c == b'D' { 9.0 } else if s % 8 == 0 { 4.0 } else { 0.0 };
            // Le corde una dopo l'altra, più strette se la pennata è forte.
            let apre = 11 + hash(at + m.0) % 7;
            let mut colpo = |q: usize, f: f32, dopo: u32| {
                if corde[q] > 0 {
                    v.push(Colpo(at, q, corde[q], forza + accento + f, dopo));
                }
            };
            match c {
                b'D' => (basso..6).enumerate().for_each(|(i, q)| colpo(q, -1.5 * i as f32, i as u32 * apre)),
                b'd' => (2..6).enumerate().for_each(|(i, q)| colpo(q, -12.0 - 1.5 * i as f32, i as u32 * apre)),
                b'u' => (0..4 - hash(at) as usize % 2).for_each(|i| colpo(5 - i, -15.0 - 3.0 * i as f32, i as u32 * apre * 3 / 4)),
                b'P' => [(basso, 6.0, 0), (5, 2.0, 5)].into_iter().for_each(|(q, f, t)| colpo(q, f, t)),
                b'p' => colpo(if basso < 2 { basso + 2 } else { basso + 1 }, 1.0, 0),
                b'1'..=b'4' => colpo(6 - (c - b'0') as usize, -5.0, 0),
                _ => {}
            }
        }
    }
    let fine = (da + giri.len() as u32) * BATTUTA;
    (0..v.len()).map(|i| {
        let Colpo(at, q, key, f, _) = v[i];
        let quando = |c: &Colpo| m.quando(aria, c.0, presa, 0) + c.4;
        let ancora = v[i + 1..].iter().find(|c| c.1 == q && c.0 > at).map_or(fine + BATTUTA, quando);
        // Cambiata la posizione, la corda che ora fa un'altra nota si ferma.
        let cambio = (at / BATTUTA - da + 1..giri.len() as u32).find(|&b| giri[b as usize].0[q] != key).map_or(fine + BATTUTA / 2, |b| m.quando(aria, (da + b) * BATTUTA, presa, 1));
        let da = quando(&v[i]);
        Note { at: da, len: ancora.min(cambio).saturating_sub(da + 8).max(S / 4), key, vel: m.forza(f, at, q as u32, 5.0) }
    }).collect()
}
