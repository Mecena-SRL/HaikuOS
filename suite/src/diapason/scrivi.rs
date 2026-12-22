//! Le note di un pezzo: leggerle, riscriverle e muoverle. La stessa mossa disegna la prova mentre la mano
//! tira e scrive il risultato quando lascia (`muovi`), quindi quello che si vede è quello che resta.
use super::{gen, monta::Pezzo, plugin, Body, Note, Song};
use alloc::vec::Vec;

/// Le righe della batteria, dal basso: tasto e nome. Prima quelle che si suonano sempre.
pub const RITMO: [(u8, &str); 20] = [
    (36, "Cassa"), (38, "Rullante"), (42, "Charleston"), (46, "Charleston aperto"), (51, "Ride"), (49, "Crash"),
    (41, "Tom grave"), (43, "Tom basso"), (45, "Tom medio basso"), (47, "Tom medio"), (48, "Tom alto"), (50, "Tom acuto"),
    (39, "Mani"), (70, "Shaker"), (54, "Tamburello"), (56, "Campanaccio"), (37, "Bordo"), (40, "Rullante forte"), (44, "Charleston piede"), (53, "Campana del ride"),
];

/// La riga di un tasto: la sua, o quella del pezzo che gli somiglia.
pub fn fila(key: u8) -> usize {
    let k = match key {
        35 => 36,
        52 | 55 | 57 => 49,
        59 => 51,
        69 | 82 => 70,
        k => k,
    };
    let v = RITMO.iter().enumerate();
    v.min_by_key(|r| (r.1 .0 as i32 - k as i32).abs()).map_or(0, |r| r.0)
}

/// Che cosa si fa alle note scelte.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mossa {
    /// Nel tempo (tick) e in altezza: semitoni, o righe della batteria se `ritmo`.
    Sposta { dt: i64, su: i32, ritmo: bool },
    /// Il bordo sinistro (`da`) o destro.
    Bordo { da: bool, dt: i64 },
    Forza(i32),
    /// Sulla griglia, tutto (100) o in parte.
    ATempo { passo: u32, quanto: u8 },
    /// Ognuna fino alla prossima; o a metà della sua durata.
    Legate,
    Staccate,
    /// La nota più vicina della scala del brano.
    Scala,
}

impl Song {
    /// Le note di un pezzo come si suonano, dal suo inizio.
    pub fn suonate(&self, p: Pezzo) -> Vec<Note> {
        let Some(r) = self.pezzo(p) else { return Vec::new() };
        let mut v = gen::notes(self, r);
        v.retain(|n| n.at < r.len);
        v
    }

    /// Riscrive le note di un pezzo, nello stesso ordine. Chi le suonava da sé (un musicista, un giro) lascia il
    /// posto a note scritte; quelle nascoste dai bordi restano dov'erano.
    pub fn scrivi(&mut self, p: Pezzo, v: Vec<Note>) {
        let Some(r) = self.tracks.get_mut(p.0).and_then(|t| t.regions.get_mut(p.1)) else { return };
        let mut tutte = match &mut r.body {
            Body::Midi(n) => core::mem::take(n),
            _ => {
                r.skip = 0;
                Vec::new()
            }
        };
        tutte.retain(|n| !(r.skip..r.skip + r.len).contains(&n.at));
        tutte.extend(v.into_iter().map(|n| Note { at: n.at + r.skip, ..n }));
        r.body = Body::Midi(tutte);
    }

    /// Le note `v` di un pezzo lungo `len` dopo la mossa `m` su quelle scelte. Il gruppo si ferma tutto insieme ai
    /// bordi del pezzo e della tastiera: le distanze restano.
    pub fn muovi(&self, len: u32, v: &[Note], scelte: &[usize], m: Mossa) -> Vec<Note> {
        let mut v = v.to_vec();
        let prese: Vec<Note> = scelte.iter().filter_map(|&i| v.get(i).copied()).collect();
        let (Some(primo), Some(ultimo)) = (prese.iter().map(|n| n.at).min(), prese.iter().map(|n| n.at).max()) else { return v };
        let ogni = |v: &mut Vec<Note>, f: &dyn Fn(&mut Note)| scelte.iter().for_each(|&i| if let Some(n) = v.get_mut(i) { f(n) });
        match m {
            Mossa::Sposta { dt, su, ritmo } => {
                let dt = dt.clamp(-(primo as i64), len as i64 - 1 - ultimo as i64);
                let riga = |k: u8| if ritmo { fila(k) as i32 } else { k as i32 };
                let (lo, hi) = (prese.iter().map(|n| riga(n.key)).min().unwrap_or(0), prese.iter().map(|n| riga(n.key)).max().unwrap_or(0));
                let su = su.clamp(-lo, if ritmo { RITMO.len() as i32 - 1 } else { 127 } - hi);
                ogni(&mut v, &|n| {
                    n.at = (n.at as i64 + dt) as u32;
                    n.key = if su == 0 { n.key } else if ritmo { RITMO[(riga(n.key) + su) as usize].0 } else { (n.key as i32 + su) as u8 };
                });
            }
            Mossa::Bordo { da, dt } => ogni(&mut v, &|n| {
                let (a, z) = (n.at as i64, n.end() as i64);
                if da {
                    n.at = (a + dt).clamp(0, z - 1) as u32;
                    n.len = z as u32 - n.at;
                } else {
                    n.len = (n.len as i64 + dt).clamp(1, len as i64 - a) as u32;
                }
            }),
            Mossa::Forza(d) => ogni(&mut v, &|n| n.vel = (n.vel as i32 + d).clamp(1, 127) as u8),
            Mossa::ATempo { passo, quanto } => ogni(&mut v, &|n| {
                let q = self.aggancia(n.at as i64, passo) as i64;
                n.at = (n.at as i64 + (q - n.at as i64) * quanto.min(100) as i64 / 100).min(len as i64 - 1) as u32;
            }),
            Mossa::Legate => {
                let mut dopo: Vec<u32> = prese.iter().map(|n| n.at).collect();
                dopo.sort_unstable();
                // Un accordo che entra una corda dopo l'altra è un attacco solo.
                ogni(&mut v, &|n| n.len = dopo.iter().find(|&&a| a > n.at + 60).unwrap_or(&len) - n.at);
            }
            Mossa::Staccate => ogni(&mut v, &|n| n.len = (n.len / 2).max(1)),
            Mossa::Scala => {
                let sc = self.scale();
                ogni(&mut v, &|n| n.key = plugin::snap(n.key, self.key, &sc));
            }
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::super::{vento, Kind, Region, TPQ};
    use super::*;

    #[test]
    fn le_note_si_muovono_insieme_e_tornano_al_loro_posto() {
        let mut s = Song::default();
        let t = s.add_track(Kind::Inst, None);
        let q = TPQ as i64;
        let v = alloc::vec![Note::new(10, q, 60, 80), Note::new(q, q, 64, 90), Note::new(2 * q, q, 67, 100), Note::new(9 * q, q, 72, 100)];
        s.tracks[t].regions = alloc::vec![Region::new(0, 8 * TPQ, "", Body::Midi(v))];
        // Accorciato da sinistra di un movimento: si vedono due note, le altre restano nascoste.
        let p = s.rifila((t, 0), true, TPQ);
        let v = s.suonate(p);
        assert_eq!(v.iter().map(|n| (n.at, n.key)).collect::<Vec<_>>(), [(0, 64), (TPQ, 67)]);
        let len = s.pezzo(p).unwrap().len;
        // Più indietro dell'inizio non si va, e le distanze restano.
        let w = s.muovi(len, &v, &[0, 1], Mossa::Sposta { dt: -q, su: 2, ritmo: false });
        assert_eq!(w.iter().map(|n| (n.at, n.key)).collect::<Vec<_>>(), [(0, 66), (TPQ, 69)]);
        let w = s.muovi(len, &v, &[1], Mossa::Bordo { da: true, dt: q / 2 });
        assert_eq!((w[1].at, w[1].end()), (TPQ * 3 / 2, v[1].end()));
        assert_eq!(s.muovi(len, &v, &[0, 1], Mossa::Legate).iter().map(|n| n.end()).collect::<Vec<_>>(), [TPQ, len]);
        s.scrivi(p, w.clone());
        assert_eq!(s.suonate(p), w);
        let p = s.rifila(p, true, 0);
        assert_eq!(s.suonate(p).iter().map(|n| n.key).collect::<Vec<_>>(), [60, 64, 67], "le nascoste ci sono ancora");
    }

    #[test]
    fn un_pezzo_del_batterista_diventa_note() {
        let mut s = vento::brano();
        let v = s.suonate((0, 0));
        let len = s.pezzo((0, 0)).unwrap().len;
        let i = v.iter().position(|n| n.key == 36).unwrap();
        let w = s.muovi(len, &v, &[i], Mossa::Sposta { dt: 0, su: 1, ritmo: true });
        assert_eq!(w[i].key, 38);
        s.scrivi((0, 0), w.clone());
        assert!(matches!(&s.tracks[0].regions[0].body, Body::Midi(n) if *n == w));
        assert!(RITMO.iter().enumerate().all(|(i, r)| fila(r.0) == i));
    }
}
