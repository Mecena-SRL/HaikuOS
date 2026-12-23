//! Montare il brano: tagliare, spostare, accorciare, copiare i pezzi. Chi arriva copre: due pezzi
//! della stessa traccia non stanno mai uno sull'altro, e ciò che resta sotto si accorcia.
//! Accorciare non butta via niente: il contenuto resta, cambia da dove comincia (`Region::skip`).
use super::{gen, Body, Region, Song, BATTUTA, G, MAX_BARS};
use alloc::vec::Vec;

/// Un pezzo: traccia e posto nella traccia.
pub type Pezzo = (usize, usize);

impl Song {
    pub fn pezzo(&self, p: Pezzo) -> Option<&Region> {
        self.tracks.get(p.0)?.regions.get(p.1)
    }

    /// Il tick più vicino sulla griglia di `passo` (0 = libero).
    pub fn aggancia(&self, t: i64, passo: u32) -> u32 {
        let g = passo.max(1) as i64;
        ((t.max(0) + g / 2) / g * g) as u32
    }

    /// Ogni quanto si ripete il contenuto di un pezzo; `None` per note e registrazioni.
    fn giro(&self, r: &Region) -> Option<u32> {
        match &r.body {
            Body::Drums(_) | Body::Session(_) => Some(self.bar()),
            Body::Loop(id) => Some(gen::loop_at(*id).bars * BATTUTA),
            Body::Steps(s) => Some((s.grid as u32 * s.len as u32 * G).max(1)),
            Body::Midi(_) | Body::Audio(_) => None,
        }
    }

    /// Sposta l'inizio di un pezzo in `at`, col contenuto che resta fermo nel brano.
    fn inizio(&self, r: &mut Region, at: u32) {
        let mut d = at as i64 - r.at as i64;
        let da = r.skip as i64 + d;
        match (self.giro(r), &mut r.body) {
            (Some(g), _) if da < 0 => r.skip = da.rem_euclid(g as i64) as u32,
            (None, Body::Midi(n)) if da < 0 => {
                n.iter_mut().for_each(|n| n.at += -da as u32);
                r.skip = 0;
            }
            (None, _) if da < 0 => {
                d -= da;
                r.skip = 0;
            }
            _ => r.skip = da as u32,
        }
        r.at = (r.at as i64 + d) as u32;
        r.len = (r.len as i64 - d).max(1) as u32;
        r.fade_in = r.fade_in.min(r.len);
    }

    /// Mette `r` fra i pezzi `v`, che gli fanno posto, e dice dove è finito.
    pub(super) fn posa(&self, v: &mut Vec<Region>, r: Region) -> usize {
        let (a, b) = (r.at, r.end());
        let mut i = 0;
        for x in core::mem::take(v) {
            if x.at < a {
                let mut s = x.clone();
                s.len = s.len.min(a - s.at);
                s.fade_out = if x.end() > a { 0 } else { s.fade_out };
                v.push(s);
                i = v.len();
            }
            if x.end() > b && x.at < b {
                let mut d = x;
                self.inizio(&mut d, b);
                d.fade_in = 0;
                v.push(d);
            } else if x.at >= b {
                v.push(x);
            }
        }
        v.insert(i, r);
        i
    }

    /// Mette un pezzo al suo posto nella traccia `t` e dice quale è diventato.
    pub fn metti(&mut self, t: usize, r: Region) -> Pezzo {
        let mut v = core::mem::take(&mut self.tracks[t].regions);
        let i = self.posa(&mut v, r);
        self.tracks[t].regions = v;
        (t, i)
    }

    /// Taglia un pezzo al tick `at` del brano; ritorna la parte di destra.
    pub fn taglia(&mut self, p: Pezzo, at: u32) -> Option<Pezzo> {
        let r = self.pezzo(p).filter(|r| r.at < at && at < r.end())?.clone();
        let mut d = r.clone();
        self.inizio(&mut d, at);
        d.fade_in = 0;
        let s = &mut self.tracks[p.0].regions;
        (s[p.1].len, s[p.1].fade_out) = (at - r.at, 0);
        s.insert(p.1 + 1, d);
        Some((p.0, p.1 + 1))
    }

    /// Come diventa un pezzo col bordo in `at`: il sinistro se `da`, se no il destro.
    pub fn rifilato(&self, r: &Region, da: bool, at: u32) -> Region {
        let mut r = r.clone();
        if da {
            let at = at.min(r.end() - 1);
            self.inizio(&mut r, at);
        } else {
            r.len = at.max(r.at + 1) - r.at;
            r.fade_out = r.fade_out.min(r.len);
        }
        r
    }
    /// Fra due prove attaccate il confine è uno solo: una finisce dove comincia l'altra.
    pub fn rifila(&mut self, p: Pezzo, da: bool, mut at: u32) -> Pezzo {
        let i = if da { p.1.wrapping_sub(1) } else { p.1 };
        if let Some([a, b]) = self.tracks.get(p.0).and_then(|t| t.regions.get(i..i.checked_add(2)?)) {
            if a.end() == b.at && a.prova > 0 && b.prova > 0 {
                at = at.clamp((a.at + 1).max(b.at.saturating_sub(b.skip)), b.end() - 1);
                let (a, b) = (self.rifilato(a, false, at), self.rifilato(b, true, at));
                let v = &mut self.tracks[p.0].regions;
                (v[i], v[i + 1]) = (a, b);
                return p;
            }
        }
        let Some(r) = self.pezzo(p).map(|r| self.rifilato(r, da, at)) else { return p };
        self.tracks[p.0].regions.remove(p.1);
        self.metti(p.0, r)
    }

    /// Sposta i pezzi scelti di `dt` tick e `di` tracce, tutti insieme; con `copia` gli originali
    /// restano. Un pezzo va solo su una traccia che suona allo stesso modo, se no resta sulla sua.
    pub fn sposta(&mut self, v: &[Pezzo], dt: i64, di: i32, copia: bool) -> Vec<Pezzo> {
        let mut v: Vec<Pezzo> = v.iter().copied().filter(|&p| self.pezzo(p).is_some()).collect();
        v.sort_unstable();
        v.dedup();
        let presi: Vec<(usize, Region)> = v.iter().map(|&p| (p.0, self.tracks[p.0].regions[p.1].clone())).collect();
        let (Some(primo), Some(ultimo)) = (presi.iter().map(|p| p.1.at).min(), presi.iter().map(|p| p.1.end()).max()) else { return Vec::new() };
        let dt = dt.clamp(-(primo as i64), (MAX_BARS * self.bar()) as i64 - ultimo as i64);
        let su = |t: usize| (t as i64 + di as i64) as usize;
        let di_ok = presi.iter().all(|&(t, _)| self.tracks.get(su(t)).is_some_and(|d| d.kind == self.tracks[t].kind));
        if !copia {
            v.iter().rev().for_each(|&(t, i)| drop(self.tracks[t].regions.remove(i)));
        }
        let messi: Vec<(usize, u32)> = presi.into_iter().map(|(t, mut r)| {
            r.at = (r.at as i64 + dt) as u32;
            // Altrove non è più una prova di quel punto.
            r.prova = if dt == 0 && (di == 0 || !di_ok) { r.prova } else { 0 };
            let (t, at) = (if di_ok { su(t) } else { t }, r.at);
            self.metti(t, r);
            (t, at)
        }).collect();
        // Gli indici si leggono alla fine: mettendone uno, gli altri scorrono.
        messi.iter().filter_map(|&(t, at)| self.tracks[t].regions.iter().position(|r| r.at == at).map(|i| (t, i))).collect()
    }

    /// Una copia subito dopo la fine dei pezzi scelti.
    pub fn doppia(&mut self, v: &[Pezzo]) -> Vec<Pezzo> {
        let r = || v.iter().filter_map(|&p| self.pezzo(p));
        let (Some(a), Some(b)) = (r().map(|r| r.at).min(), r().map(Region::end).max()) else { return Vec::new() };
        self.sposta(v, (b - a) as i64, 0, true)
    }

    pub fn togli(&mut self, v: &[Pezzo]) {
        let mut v = v.to_vec();
        v.sort_unstable();
        v.dedup();
        for (t, i) in v.into_iter().rev().filter(|&p| self.pezzo(p).is_some()).collect::<Vec<_>>() {
            self.tracks[t].regions.remove(i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Groove, Kind, Note, Player};
    use alloc::vec;
    use super::*;
    use crate::diapason::TPQ;

    fn brano() -> Song {
        let mut s = Song::default();
        s.add_track(Kind::Inst, None);
        s.add_track(Kind::Inst, None);
        s.add_track(Kind::Drummer, None);
        let n = (0..16).map(|i| Note::new(i * TPQ as i64, TPQ as i64, 60 + i, 90)).collect();
        s.tracks[0].regions.push(Region::new(0, 4 * BATTUTA, "a", Body::Midi(n)));
        s.tracks[1].regions.push(Region::new(BATTUTA, 2 * BATTUTA, "b", Body::Session(Player::new(0))));
        s.tracks[2].regions.push(Region::new(0, 4 * BATTUTA, "c", Body::Drums(Groove::default())));
        s
    }
    /// Tutto ciò che suona, col tempo del brano.
    fn suona(s: &Song, t: usize) -> Vec<(u32, u8)> {
        s.tracks[t].regions.iter().flat_map(|r| gen::notes(s, r).into_iter().filter(|n| n.at < r.len).map(|n| (r.at + n.at, n.key))).collect()
    }

    #[test]
    fn tagliare_non_cambia_cio_che_suona() {
        for t in 0..3 {
            let mut s = brano();
            let prima = suona(&s, t);
            for at in [5 * TPQ, 204 * G, 10 * TPQ] {
                let i = s.tracks[t].regions.iter().position(|r| r.at < at && at < r.end()).unwrap();
                assert_eq!(s.taglia((t, i), at), Some((t, i + 1)));
            }
            assert_eq!(suona(&s, t), prima, "traccia {t}");
            assert_eq!(Song::from_text(&s.to_text()).unwrap(), s, "anche salvato e riaperto");
        }
        assert_eq!(brano().taglia((0, 0), 4 * BATTUTA), None);
    }

    #[test]
    fn accorciare_e_riallungare_ridanno_il_pezzo() {
        for t in 0..3 {
            let mut s = brano();
            let (a, b) = (s.tracks[t].regions[0].at, s.tracks[t].regions[0].end());
            let prima = suona(&s, t);
            s.rifila((t, 0), true, a + 108 * G);
            s.rifila((t, 0), false, b - 60 * G);
            assert!(suona(&s, t).len() < prima.len());
            s.rifila((t, 0), true, a);
            s.rifila((t, 0), false, b);
            assert_eq!(suona(&s, t), prima, "traccia {t}");
        }
    }

    #[test]
    fn chi_arriva_copre() {
        let mut s = brano();
        let v = s.doppia(&[(0, 0)]);
        assert_eq!((v.clone(), s.tracks[0].regions[1].at), (vec![(0, 1)], 4 * BATTUTA));
        // Il secondo torna indietro di due battute: il primo si accorcia, niente si sovrappone.
        let v = s.sposta(&v, -2 * BATTUTA as i64, 0, false);
        assert_eq!((s.tracks[0].regions[0].len, s.tracks[0].regions[1].at), (2 * BATTUTA, 2 * BATTUTA));
        // Messo in mezzo a un altro pezzo, quello si divide.
        s.sposta(&[(1, 0)], 5 * TPQ as i64, 0, true);
        s.sposta(&v, 0, 1, false);
        assert_eq!((s.tracks[0].regions.len(), s.tracks[1].regions.len()), (1, 2));
        assert!(s.tracks[1].regions.windows(2).all(|w| w[0].end() <= w[1].at));
        // Sulla batteria uno strumento non ci va, prima dell'inizio nemmeno.
        let v = s.sposta(&[(0, 0)], -500 * G as i64, 2, false);
        assert_eq!((v, s.tracks[0].regions[0].at), (vec![(0, 0)], 0));
        s.togli(&[(1, 0), (1, 1), (9, 9)]);
        assert!(s.tracks[1].regions.is_empty());
        assert_eq!((s.aggancia(130, 96), s.aggancia(-5, 24), s.aggancia(131, 0)), (96, 0, 131));
    }
}
