//! L'evidenziatore sulle prove: verde piace, giallo così così, rosso no. Il verde va da solo nella voce unica, e ciò che non
//! ha né un verde né un giallo è da rifare.
use super::{Song, TPQ};
use alloc::vec::Vec;

pub const ROSSO: u8 = 1;
pub const GIALLO: u8 = 2;
pub const VERDE: u8 = 3;

/// Un tratto della prova `prova` passato con l'evidenziatore, in tick del brano.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Segno {
    pub prova: u8,
    pub da: u32,
    pub a: u32,
    pub voto: u8,
}

impl Song {
    /// Passa il colore `voto` sulla prova `n` fra `a` e `b`; con 0 lo toglie. Se è verde, lì si sente quella.
    pub fn segna(&mut self, t: usize, n: u8, a: u32, b: u32, voto: u8) {
        self.pulisci(t, n, a, b);
        if voto == 0 || a >= b {
            return;
        }
        let v = &mut self.tracks[t].segni;
        v.push(Segno { prova: n, da: a, a: b, voto });
        v.sort_unstable_by_key(|s| (s.prova, s.da));
        if voto == VERDE {
            self.scegli(t, n, a, b);
        }
    }
    /// Toglie i colori alla prova `n` fra `a` e `b`.
    pub(super) fn pulisci(&mut self, t: usize, n: u8, a: u32, b: u32) {
        let v = &mut self.tracks[t].segni;
        *v = v.iter().flat_map(|&s| {
            let fuori = s.prova != n || s.a <= a || s.da >= b;
            let (x, y) = if fuori { (s, Segno { a: 0, ..s }) } else { (Segno { a: s.a.min(a), ..s }, Segno { da: s.da.max(b), ..s }) };
            [x, y]
        }).filter(|s| s.da < s.a).collect();
    }
    /// Il colore della prova `n` a metà fra `a` e `b`; 0 se non ne ha.
    pub fn voto(&self, t: usize, n: u8, a: u32, b: u32) -> u8 {
        let m = a + (b - a) / 2;
        self.tracks[t].segni.iter().find(|s| s.prova == n && s.da <= m && m < s.a).map_or(0, |s| s.voto)
    }
    /// Le frasi senza un verde o un giallo. Due blocchi vicini fanno una frase sola, se non è più lunga di quattro battute.
    pub fn da_rifare(&self, t: usize) -> Vec<(u32, u32)> {
        let mut v: Vec<(u32, u32)> = Vec::new();
        for (a, b) in self.blocchi(t) {
            let m = a + (b - a) / 2;
            if self.tracks[t].segni.iter().any(|s| s.voto > ROSSO && s.da <= m && m < s.a) || b - a < TPQ / 2 {
                continue;
            }
            match v.last_mut() {
                Some(u) if u.1 == a && b - u.0 <= 4 * self.bar() => u.1 = b,
                _ => v.push((a, b)),
            }
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Body, Kind, Region};
    use super::*;

    #[test]
    fn il_verde_si_sente_e_il_resto_si_rifa() {
        let mut s = Song::default();
        s.add_track(Kind::Inst, None);
        let b = s.bar();
        for _ in 0..3 {
            s.prova(0, Region::new(0, 8 * b, "", Body::Midi(Vec::new())));
        }
        assert_eq!(s.da_rifare(0), [(0, 4 * b), (4 * b, 8 * b)]);
        s.segna(0, 1, 2 * b, 4 * b, VERDE);
        s.segna(0, 2, 4 * b, 6 * b, GIALLO);
        s.segna(0, 2, 0, 2 * b, ROSSO);
        assert_eq!(s.tracks[0].regions.iter().map(|r| (r.at / b, r.prova)).collect::<Vec<_>>(), [(0, 3), (2, 1), (4, 3)]);
        assert_eq!((s.da_rifare(0), s.voto(0, 2, 4 * b, 6 * b), s.voto(0, 1, 4 * b, 6 * b)), ([(0, 2 * b), (6 * b, 8 * b)].to_vec(), GIALLO, 0));
        assert_eq!(Song::from_text(&s.to_text()).unwrap(), s, "i colori si salvano");
        // Una prova nuova non copre ciò che è verde.
        let mut dopo = s.clone();
        dopo.prova(0, Region::new(0, 8 * b, "", Body::Midi(Vec::new())));
        assert_eq!(dopo.tracks[0].regions.iter().map(|r| (r.at / b, r.prova)).collect::<Vec<_>>(), [(0, 4), (2, 1), (4, 4)]);
        // Passarne un altro su metà copre solo quella metà; con 0 si toglie.
        s.segna(0, 1, 3 * b, 5 * b, ROSSO);
        assert_eq!(s.tracks[0].segni.iter().filter(|x| x.prova == 1).map(|x| (x.da / b, x.a / b, x.voto)).collect::<Vec<_>>(), [(2, 3, VERDE), (3, 5, ROSSO)]);
        s.segna(0, 1, 0, 8 * b, 0);
        assert_eq!(s.tracks[0].segni.len(), 2);
        // Buttata la prova, se ne vanno i suoi colori.
        s.butta_prova(0, 2);
        assert!(s.tracks[0].segni.is_empty());
    }
}
