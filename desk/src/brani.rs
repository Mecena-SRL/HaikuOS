//! I brani d'esempio di Musica: li compone il sistema, come le foto d'esempio di `art`, e li suona il
//! suo sintetizzatore. Nessuna registrazione. Ogni melodia è un haiku: tre versi di cinque, sette e
//! cinque note, e un respiro. Stessi numeri, stesso brano.
use alloc::vec::Vec;
use haudio::midi::Msg;
use haudio::smf::Song;

const HZ: u64 = 48_000;

/// Chi suona: strumenti General MIDI, passo e modo.
struct Gruppo {
    nome: &'static str,
    /// Battiti al minuto, dal più lento, e quanto può salire.
    bpm: (u32, u32),
    minore: bool,
    /// Accompagnamento, melodia, tappeto: strumento e volume.
    suoni: [(u8, u8); 3],
    basso: Option<u8>,
    batteria: Option<u8>,
    /// L'accompagnamento di una battuta: ottavo, durata, quali note dell'accordo (bit).
    giro: &'static [(u32, u32, u8)],
    /// La batteria di una battuta: tasto, ottavi (bit), forza.
    colpi: &'static [(u8, u8, u8)],
}

const GRUPPI: [Gruppo; 4] = [
    Gruppo { nome: "Lumen Trio", bpm: (84, 20), minore: false, suoni: [(0, 102), (0, 122), (0, 0)], basso: Some(32), batteria: Some(40), giro: &[(0, 3, 0b1111), (3, 3, 0b1110), (6, 2, 0b0110)], colpi: &[(51, 0b0101_0101, 62), (51, 0b1000_1000, 40), (44, 0b0100_0100, 56), (36, 0b0001_0001, 48), (38, 0b0100_0000, 40)] },
    Gruppo { nome: "Mare Calmo", bpm: (72, 16), minore: false, suoni: [(24, 122), (73, 106), (48, 66)], basso: Some(32), batteria: None, giro: &[(0, 4, 1), (1, 3, 4), (2, 3, 2), (3, 3, 8), (4, 4, 1), (5, 3, 4), (6, 2, 2), (7, 2, 8)], colpi: &[] },
    Gruppo { nome: "Orsa Minore", bpm: (58, 12), minore: true, suoni: [(4, 106), (11, 112), (89, 60)], basso: None, batteria: None, giro: &[(0, 5, 0b1111), (5, 1, 0b0100), (6, 2, 0b1010)], colpi: &[] },
    Gruppo { nome: "Città Aperta", bpm: (108, 18), minore: true, suoni: [(27, 90), (4, 116), (16, 50)], basso: Some(33), batteria: Some(0), giro: &[(0, 1, 0b0111), (3, 1, 0b1110), (4, 1, 0b0111), (6, 1, 0b1110)], colpi: &[(36, 0b0010_1001, 100), (38, 0b0100_0100, 96), (42, 0b1111_1111, 60)] },
];

/// Gradi degli accordi, una battuta l'uno: strofa e ponte.
const MAGGIORI: [[i32; 4]; 4] = [[0, 5, 3, 4], [0, 2, 3, 4], [3, 4, 2, 5], [5, 3, 0, 4]];
const MINORI: [[i32; 4]; 4] = [[0, 5, 2, 6], [0, 3, 5, 4], [5, 6, 0, 0], [3, 0, 5, 4]];
/// Ritmi dei versi: ottavo e durata di ogni nota.
const CINQUE: [[(u32, u32); 5]; 3] = [[(0, 2), (2, 1), (3, 1), (4, 2), (6, 2)], [(0, 1), (1, 1), (2, 2), (4, 3), (7, 1)], [(0, 3), (3, 1), (4, 2), (6, 1), (7, 1)]];
const SETTE: [[(u32, u32); 7]; 3] = [[(0, 1), (1, 1), (2, 1), (3, 1), (4, 1), (5, 1), (6, 2)], [(0, 2), (2, 1), (3, 1), (4, 1), (5, 1), (6, 1), (7, 1)], [(0, 1), (1, 1), (2, 1), (3, 2), (5, 1), (6, 1), (7, 1)]];

struct Caso(u32);

impl Caso {
    fn fino(&mut self, n: u32) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 16) % n.max(1)
    }
}

/// Lo spartito che si scrive: quanto dura un ottavo e le note.
struct Carta {
    ottavo: u64,
    ev: Vec<(u64, Msg)>,
    caso: Caso,
}

impl Carta {
    /// Una nota dall'ottavo `t`, lunga `d`: mai a tempo perfetto né mai con la stessa forza, come una mano.
    fn nota(&mut self, canale: u8, tasto: i32, t: u32, d: u32, forza: u32) {
        let tasto = tasto.clamp(0, 127) as u8;
        let da = t as u64 * self.ottavo + self.caso.fino(400) as u64;
        let v = (forza + self.caso.fino(10)).clamp(1, 127) as u8;
        self.ev.push((da, Msg::new(&[0x90 | canale, tasto, v])));
        self.ev.push((da + d as u64 * self.ottavo - self.ottavo / 8, Msg::new(&[0x80 | canale, tasto, 0])));
    }
}

/// Il brano di `artista` numero `seme`, lungo `secs` secondi.
pub fn componi(artista: &str, seme: u32, secs: u32) -> Song {
    let g = GRUPPI.iter().find(|g| g.nome == artista).unwrap_or(&GRUPPI[seme as usize % 4]);
    let mut caso = Caso(seme.wrapping_mul(7919) ^ secs.wrapping_mul(104_729));
    // Versi di quattro battute; il passo si aggiusta perché il brano duri quanto deve, coda compresa.
    let bpm = g.bpm.0 + caso.fino(g.bpm.1);
    let corpo = secs.saturating_sub(4).max(8) as u64;
    let versi = ((corpo * bpm as u64 + 480) / 960).max(1) as u32;
    let ottavo = corpo * HZ / (versi as u64 * 32);
    let tonica = 55 + caso.fino(8) as i32;
    let scala = if g.minore { [0, 2, 3, 5, 7, 8, 10] } else { [0, 2, 4, 5, 7, 9, 11] };
    let nota = |grado: i32| tonica + scala[grado.rem_euclid(7) as usize] + 12 * grado.div_euclid(7);
    let giri = if g.minore { MINORI } else { MAGGIORI };
    let k = caso.fino(4) as usize;
    let (strofa, ponte) = (giri[k], giri[(k + 1 + caso.fino(3) as usize) % 4]);
    // La melodia: il ritmo dei tre versi e i passi da una nota all'altra, per la strofa e per il ponte.
    let mut melodia = || {
        let r = (caso.fino(3) as usize, caso.fino(3) as usize, caso.fino(3) as usize);
        let ritmo: Vec<(u32, u32)> = CINQUE[r.0].into_iter().chain(SETTE[r.1].map(|(t, d)| (t + 8, d))).chain(CINQUE[r.2].map(|(t, d)| (t + 16, d))).collect();
        ritmo.into_iter().map(|(t, d)| (t, d, [-2, -1, -1, 1, 1, 2, 3, -3][caso.fino(8) as usize])).collect::<Vec<(u32, u32, i32)>>()
    };
    let temi = [melodia(), melodia()];
    let mut c = Carta { ottavo, ev: Vec::new(), caso };
    for (ch, &(suono, vol)) in g.suoni.iter().enumerate().filter(|x| x.1 .1 > 0) {
        for m in [[0xC0, suono, 0], [0xB0, 7, vol], [0xB0, 10, [52, 70, 64][ch]], [0xB0, 91, [48, 64, 80][ch]]] {
            c.ev.push((0, Msg::new(&[m[0] | ch as u8, m[1], m[2]][..if m[0] == 0xC0 { 2 } else { 3 }])));
        }
    }
    c.ev.extend(g.basso.map(|x| (0, Msg::new(&[0xC3, x]))));
    c.ev.extend(g.batteria.map(|x| (0, Msg::new(&[0xC9, x]))));
    let mut voci = [60; 4];
    for verso in 0..versi {
        let ultimo = verso + 1 == versi;
        // Si comincia da soli, poi entrano gli altri; il ponte sta a due terzi, e lì la batteria tace.
        let al_ponte = versi >= 6 && (verso == versi * 2 / 3 || verso == versi * 2 / 3 + 1);
        let canta = verso > 0 && !ultimo && verso % 4 != 3;
        let pieno = verso > 1 && !ultimo && !al_ponte;
        let accordi = if al_ponte { ponte } else { strofa };
        for (b, &grado) in accordi.iter().enumerate() {
            let t0 = verso * 32 + b as u32 * 8;
            // Ogni voce dell'accordo va alla nota più vicina a dov'era: le mani non saltano.
            for (i, v) in voci.iter_mut().enumerate() {
                let n = nota(grado + i as i32 * 2).rem_euclid(12);
                *v = (52 + i as i32 * 3..76).filter(|x| x % 12 == n).min_by_key(|x| (x - *v).abs()).unwrap_or(*v);
            }
            for &(t, d, quali) in g.giro {
                for (i, &v) in voci.iter().enumerate().filter(|x| quali >> x.0 & 1 != 0) {
                    c.nota(0, v, t0 + t, d, 58 + 8 * (t == 0) as u32 + 2 * i as u32);
                }
            }
            if g.suoni[2].1 > 0 && verso > 0 {
                voci[..3].iter().for_each(|&v| c.nota(2, v, t0, 8, 60));
            }
            let fondo = nota(grado - 7) - 12 * (nota(grado - 7) > 47) as i32;
            if g.basso.is_some() && verso > 0 {
                c.nota(3, fondo, t0, 3, 88);
                c.nota(3, fondo + if pieno { 7 } else { 0 }, t0 + 4, 3, 78);
                if pieno && b % 2 == 1 {
                    c.nota(3, nota(accordi[(b + 1) % 4] - 7 + 1).min(fondo + 7), t0 + 7, 1, 70);
                }
            }
            if g.batteria.is_some() && pieno {
                for &(tasto, quando, forza) in g.colpi {
                    (0..8).filter(|e| quando >> e & 1 != 0).for_each(|e| c.nota(9, tasto as i32, t0 + e, 1, forza as u32));
                }
                if b == 3 && verso % 4 == 3 {
                    [(4, 47), (5, 47), (6, 45), (7, 43)].into_iter().for_each(|(e, k)| c.nota(9, k, t0 + e, 1, 78));
                }
            }
        }
        if canta {
            let tema = &temi[al_ponte as usize];
            let mut grado = 9 + (verso % 4) as i32;
            for (i, &(t, d, passo)) in tema.iter().enumerate() {
                grado += passo;
                // Mai troppo lontano dal centro.
                grado += (grado < 5) as i32 * 3 - (grado > 14) as i32 * 3;
                let acc = accordi[(t / 8) as usize];
                // Sui battiti forti e alla fine del verso una nota dell'accordo.
                let fine = i == tema.len() - 1;
                if t % 4 == 0 || fine {
                    grado = (grado - 2..=grado + 2).filter(|x| [0, 2, 4].contains(&(x - acc).rem_euclid(7))).min_by_key(|x| (x - grado).abs()).unwrap_or(grado);
                }
                c.nota(1, nota(grado), verso * 32 + t, if fine { d + 5 } else { d }, 78 + 10 * (t % 8 == 0) as u32);
            }
        }
    }
    // La fine: la tonica, tenuta.
    [-14, -7, 0, 2, 4, 7].into_iter().for_each(|x| c.nota(0, nota(x), versi * 32, 8, 60));
    let len = secs as u64 * HZ;
    c.ev.retain(|e| e.0 < len);
    c.ev.sort_by_key(|e| (e.0, e.1.b[0] >> 4 == 9));
    Song { events: c.ev, len }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brani_interi_e_sempre_uguali() {
        for (g, seme, secs) in [("Lumen Trio", 0, 150), ("Mare Calmo", 2, 224), ("Orsa Minore", 4, 158), ("Città Aperta", 6, 232), ("Nessuno", 3, 90)] {
            let s = componi(g, seme, secs);
            assert_eq!(s.len, secs as u64 * HZ);
            assert_eq!(s.events, componi(g, seme, secs).events);
            // Ogni nota accesa si spegne, e nessuna canta troppo in alto o in basso.
            let (mut giu, mut canto) = ([0i32; 2048], 0);
            for (_, m) in &s.events {
                let k = (m.b[0] & 15) as usize * 128 + m.b[1] as usize;
                match m.b[0] >> 4 {
                    9 => {
                        giu[k] += 1;
                        canto += (m.b[0] & 15 == 1) as u32;
                        assert!(m.b[0] & 15 != 1 || (55..=98).contains(&m.b[1]), "{g}: {}", m.b[1]);
                    }
                    8 => giu[k] -= 1,
                    _ => {}
                }
            }
            assert!(giu.iter().sum::<i32>().abs() <= 8, "{g}");
            assert!(canto > 0 && canto % 17 == 0, "{g}: versi di cinque, sette e cinque, non {canto}");
        }
    }
}
