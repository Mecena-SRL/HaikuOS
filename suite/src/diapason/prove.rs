//! Registrare e scegliere. Ciò che si suona sopra il brano diventa un pezzo; suonato di nuovo nello stesso punto, le
//! prove restano tutte nella cartella della traccia (`Track::prove`, una riga per prova) e nella traccia, la voce
//! unica, si sente quella scelta blocco per blocco (`Region::prova`).
use super::{monta::Pezzo, segni::VERDE, Body, Note, Region, Song, MAX_BARS, TPQ};
use alloc::vec::Vec;

/// Quando è arrivato un messaggio MIDI, in tick da cima al brano senza tornare indietro a ogni giro del ciclo.
pub type Colpo = (i64, [u8; 3]);

/// Chi suona un poco prima del tempo sta suonando quello che viene.
pub const PRIMA: i64 = TPQ as i64 / 6;
/// Quante prove tiene una cartella: le altre vanno sopra l'ultima.
const TANTE: usize = 99;

/// Le note suonate, col pedale che le tiene: inizio, fine, tasto, forza. Quelle ancora giù finiscono a `fine`.
fn suonate(colpi: &[Colpo], fine: i64) -> Vec<(i64, i64, u8, u8)> {
    // Una nota giù: dov'è in `v`, e se la tiene solo il pedale.
    let mut giu: [Option<(usize, bool)>; 128] = [None; 128];
    let (mut v, mut pedale) = (Vec::<(i64, i64, u8, u8)>::new(), false);
    for &(t, [s, k, f]) in colpi.iter().filter(|c| c.0 < fine) {
        let k = k as usize & 127;
        match (s >> 4, k) {
            (9, _) if f > 0 => {
                if let Some((i, _)) = giu[k].replace((v.len(), false)) {
                    v[i].1 = t;
                }
                v.push((t, fine, k as u8, f));
            }
            (8 | 9, _) => match &mut giu[k] {
                Some(n) if pedale => n.1 = true,
                n => _ = n.take().map(|n| v[n.0].1 = t),
            },
            (11, 64) => {
                pedale = f >= 64;
                giu.iter_mut().filter(|n| !pedale && n.is_some_and(|n| n.1)).for_each(|n| _ = n.take().map(|n| v[n.0].1 = t));
            }
            (11, 120 | 123) => giu.iter_mut().for_each(|n| _ = n.take().map(|n| v[n.0].1 = t)),
            _ => {}
        }
    }
    v
}

/// Un giro del ciclo: da dove a dove, contando i tick senza tornare indietro, e dove comincia nel brano.
pub(super) struct Giro {
    pub da: i64,
    pub a: i64,
    pub qui: u32,
}

impl Song {
    /// Il giro `k` di chi è partito da `da`.
    pub(super) fn giro_n(&self, da: u32, k: i64) -> Giro {
        match self.giro_da(da) {
            None if k > 0 => Giro { da: i64::MAX, a: i64::MAX, qui: 0 },
            None => Giro { da: da as i64, a: i64::MAX, qui: da },
            Some((_, b)) if k == 0 => Giro { da: da as i64, a: b as i64, qui: da },
            Some((a, b)) => Giro { da: b as i64 + (k - 1) * (b - a) as i64, a: b as i64 + k * (b - a) as i64, qui: a },
        }
    }

    /// Il ciclo in tick, se chi parte da `da` ci gira dentro.
    pub fn giro_da(&self, da: u32) -> Option<(u32, u32)> {
        let (a, b) = (self.cycle.0 * self.bar(), self.cycle.1 * self.bar());
        (self.cycle_on && a < b && da < b).then_some((a, b))
    }

    /// Ciò che si è suonato partendo da `da` fino a `fine`, un pezzo per giro del ciclo. Un giro in cui non si è suonato
    /// niente non è una prova; l'ultimo finisce con la battuta dell'ultima nota, non dove si è fermato.
    pub fn suonato(&self, da: u32, fine: i64, colpi: &[Colpo]) -> Vec<Region> {
        let bar = self.bar();
        let mut v: Vec<Region> = Vec::new();
        let mut k = 0;
        let mut note: Vec<Note> = Vec::new();
        let mut tutte = suonate(colpi, fine).into_iter().filter(|n| n.0 >= da as i64 - TPQ as i64 / 4).peekable();
        while tutte.peek().is_some() {
            let Giro { da: a, a: b, qui } = self.giro_n(da, k);
            // Fermarsi appena ricominciato il giro non è una prova.
            if k > 0 && fine - a < bar as i64 {
                break;
            }
            let intero = b <= fine;
            while let Some((da, z, key, vel)) = tutte.next_if(|n| n.0 < b - if intero { PRIMA } else { 0 }) {
                let at = (da - a).max(0);
                note.push(Note::new(at, z.min(b) - a - at, key as i64, vel as i64));
            }
            if !note.is_empty() {
                let ultima = note.iter().map(|n| qui + (n.at + 1).max(n.end().saturating_sub(TPQ / 2))).max().unwrap_or(qui);
                let lungo = (ultima.div_ceil(bar) * bar).min(MAX_BARS * bar) - qui.min(ultima);
                let r = Region::new(qui, if intero { (b - a) as u32 } else { (lungo as i64).min(b - a) as u32 }, "", Body::Midi(core::mem::take(&mut note)));
                v.push(r);
            }
            k += 1;
        }
        v
    }

    /// La parte di `r` fra `a` e `b`.
    pub fn fetta(&self, r: &Region, a: u32, b: u32) -> Region {
        self.rifilato(&self.rifilato(r, true, a.max(r.at)), false, b.min(r.end()))
    }

    /// Mette nella traccia `t` ciò che si è appena suonato. Se lì c'era già qualcosa niente va perso: diventa una prova
    /// anche quello, e si sente l'ultima, tranne dove ce n'è già una verde.
    pub fn prova(&mut self, t: usize, mut r: Region) -> Pezzo {
        self.custodisci(t);
        let k = &mut self.tracks[t];
        let sotto = |q: &Region| q.at < r.end() && r.at < q.end();
        let mut prove = core::mem::take(&mut k.prove);
        if k.regions.iter().chain(prove.iter().flatten()).any(sotto) {
            for q in k.regions.iter_mut().filter(|q| q.prova == 0 && sotto(q)) {
                aggiungi(&mut prove, q);
            }
            aggiungi(&mut prove, &mut r);
        }
        k.prove = prove;
        // Una riga può averne tenuta un'altra, lì: i colori erano suoi.
        self.pulisci(t, r.prova, r.at, r.end());
        let (n, da, a) = (r.prova, r.at, r.end());
        let verdi: Vec<_> = self.tracks[t].segni.iter().filter(|s| s.voto == VERDE && s.da < a && da < s.a && self.si_sente(t, s.da, s.a) == s.prova).copied().collect();
        let mut p = self.metti(t, r);
        for s in verdi {
            p = self.scegli(t, s.prova, s.da.max(da), s.a.min(a)).unwrap_or(p);
        }
        (t, self.tracks[t].regions.iter().position(|q| q.prova == n && q.at < a && da < q.end()).unwrap_or(p.1))
    }

    /// Fa del pezzo `p`, da solo, la prima prova di una cartella.
    pub fn in_cartella(&mut self, (t, i): Pezzo) {
        let k = &mut self.tracks[t];
        if let Some(r) = k.regions.get_mut(i).filter(|r| r.prova == 0) {
            aggiungi(&mut k.prove, r);
        }
    }

    /// Ciò che si è ritoccato nella voce unica si scrive nella sua prova: cambiando prova e tornando, è ancora lì.
    fn custodisci(&mut self, t: usize) {
        let mut prove = core::mem::take(&mut self.tracks[t].prove);
        for r in &self.tracks[t].regions {
            let Some(riga) = prove.get_mut((r.prova as usize).wrapping_sub(1)) else { continue };
            let uguale = |q: &Region| q.at <= r.at && r.end() <= q.end() && {
                let f = self.fetta(q, r.at, r.end());
                (&f.body, f.skip, f.gain, f.shift) == (&r.body, r.skip, r.gain, r.shift)
            };
            if !riga.iter().any(uguale) {
                self.posa(riga, r.clone());
            }
        }
        self.tracks[t].prove = prove;
    }

    /// Fra `a` e `b` nella voce unica si sente la prova `n` (la prima è 1).
    pub fn scegli(&mut self, t: usize, n: u8, a: u32, b: u32) -> Option<Pezzo> {
        self.custodisci(t);
        let k = &self.tracks[t];
        let q = k.prove.get((n as usize).wrapping_sub(1))?.iter().find(|q| q.at < b && a < q.end())?;
        let (mut a, mut b) = (a.max(q.at), b.min(q.end()));
        // Se accanto si sente già la stessa prova, diventano un pezzo solo.
        for r in k.regions.iter().filter(|r| r.prova == n && q.at <= r.at && r.end() <= q.end()) {
            if r.end() >= a && r.at <= b {
                (a, b) = (a.min(r.at), b.max(r.end()));
            }
        }
        let f = self.fetta(q, a, b);
        Some(self.metti(t, f))
    }

    /// Si sente la prova `n`, tutta.
    pub fn scegli_tutta(&mut self, t: usize, n: u8) {
        let riga = self.tracks[t].prove.get((n as usize).wrapping_sub(1));
        for (a, b) in riga.into_iter().flatten().map(|q| (q.at, q.end())).collect::<Vec<_>>() {
            self.scegli(t, n, a, b);
        }
    }

    /// Butta la prova `n`; dove si sentiva resta, come un pezzo qualunque.
    pub fn butta_prova(&mut self, t: usize, n: u8) {
        let k = &mut self.tracks[t];
        if let Some(riga) = k.prove.get_mut((n as usize).wrapping_sub(1)) {
            riga.clear();
        }
        while k.prove.last().is_some_and(Vec::is_empty) {
            k.prove.pop();
        }
        k.segni.retain(|s| s.prova != n);
        k.regions.iter_mut().filter(|r| r.prova == n).for_each(|r| r.prova = 0);
    }

    /// Tiene solo ciò che si sente.
    pub fn butta_prove(&mut self, t: usize) {
        self.tracks[t].prove.clear();
        self.tracks[t].segni.clear();
        self.tracks[t].regions.iter_mut().for_each(|r| r.prova = 0);
    }

    /// I confini dove si scelgono le prove: ogni due battute, o una se si è suonato poco, spostati prima di chi anticipa
    /// il tempo. Dove una prova comincia, o la voce unica cambia, il confine è quello.
    pub fn blocchi(&self, t: usize) -> Vec<(u32, u32)> {
        let (k, bar) = (&self.tracks[t], self.bar());
        let mut tratti: Vec<(u32, u32)> = k.prove.iter().flatten().map(|r| (r.at, r.end())).collect();
        tratti.sort_unstable();
        let mut fissi: Vec<u32> = tratti.iter().flat_map(|t| [t.0, t.1]).collect();
        fissi.extend(k.regions.iter().filter(|r| r.prova > 0).flat_map(|r| [r.at, r.end()]));
        let inizi: Vec<u32> = k.prove.iter().flatten().flat_map(|r| r.notes().iter().filter(|n| (r.skip..r.skip + r.len).contains(&n.at)).map(|n| r.at + n.at - r.skip)).collect();
        let mut v = Vec::new();
        let mut resto = tratti.into_iter().peekable();
        while let Some((a, mut z)) = resto.next() {
            while let Some(x) = resto.next_if(|x| x.0 < z) {
                z = z.max(x.1);
            }
            let passo = if z - a > 4 * bar { 2 * bar } else { bar };
            let mut c: Vec<u32> = fissi.iter().copied().filter(|&f| a <= f && f <= z).collect();
            let giusti = (a / bar * bar + passo..z).step_by(passo as usize).filter(|&g| fissi.iter().all(|f| f.abs_diff(g) >= bar / 2));
            c.extend(giusti.map(|g| inizi.iter().copied().filter(|&i| i < g && i + PRIMA as u32 > g).min().unwrap_or(g)));
            c.sort_unstable();
            c.dedup();
            v.extend(c.windows(2).map(|w| (w[0], w[1])));
        }
        v
    }

    /// Il numero della prova che si sente a metà fra `a` e `b`; 0 se è altro.
    pub fn si_sente(&self, t: usize, a: u32, b: u32) -> u8 {
        let m = a + (b - a) / 2;
        self.tracks[t].regions.iter().find(|r| r.at <= m && m < r.end()).map_or(0, |r| r.prova)
    }
}

/// Mette `r` nella prima riga libera dopo tutte quelle che coprono lo stesso punto, e gli dà quel numero.
fn aggiungi(prove: &mut Vec<Vec<Region>>, r: &mut Region) {
    let riga = prove.iter().rposition(|v| v.iter().any(|q| q.at < r.end() && r.at < q.end())).map_or(0, |i| i + 1).min(TANTE - 1);
    if riga == prove.len() {
        prove.push(Vec::new());
    }
    r.prova = riga as u8 + 1;
    let v = &mut prove[riga];
    v.retain(|q| q.end() <= r.at || r.end() <= q.at);
    let i = v.partition_point(|q| q.at < r.at);
    v.insert(i, r.clone());
}

#[cfg(test)]
mod tests {
    use super::super::Kind;
    use super::*;
    use alloc::vec;

    const Q: i64 = TPQ as i64;

    fn brano() -> Song {
        let mut s = Song::default();
        s.add_track(Kind::Inst, None);
        s
    }
    /// Una nota per movimento da `da`, quattro per battuta, tutte sul tasto `k`.
    fn giro(da: i64, battute: i64, k: u8) -> Vec<Colpo> {
        (0..4 * battute).flat_map(|i| [(da + i * Q, [0x90, k, 90]), (da + i * Q + Q / 2, [0x80, k, 0])]).collect()
    }
    fn tasti(s: &Song) -> Vec<(u32, u8, u8)> {
        s.tracks[0].regions.iter().flat_map(|r| s.region_notes(r).into_iter().filter(|n| n.at < r.len).map(|n| ((r.at + n.at) / TPQ, n.key, r.prova))).collect()
    }

    #[test]
    fn cio_che_si_suona_diventa_un_pezzo() {
        let s = brano();
        let bar = s.bar();
        // Una nota nel conteggio, una un filo prima del tempo, una tenuta dal pedale, e il tasto ferma una battuta dopo.
        let c = [(3 * bar as i64 - Q, [0x90, 40, 90]), (3 * bar as i64 - 40, [0x90, 60, 90]), (3 * bar as i64 + 20, [0xB0, 64, 127]), (3 * bar as i64 + 300, [0x80, 60, 0]), (3 * bar as i64 + 2 * Q, [0xB0, 64, 0]), (4 * bar as i64 + 7, [0x90, 64, 70])];
        let v = s.suonato(3 * bar, 6 * bar as i64 + 11, &c);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].notes(), [Note { at: 0, len: 2 * TPQ, key: 60, vel: 90 }, Note { at: bar + 7, len: 2 * bar + 4, key: 64, vel: 70 }]);
        assert_eq!((v[0].at, v[0].len), (3 * bar, 3 * bar), "la nota tenuta giù finisce quando si ferma");
        assert!(s.suonato(0, 9999, &[]).is_empty());
    }

    #[test]
    fn ogni_giro_e_una_prova() {
        let mut s = brano();
        let bar = s.bar();
        (s.cycle, s.cycle_on) = ((2, 4), true);
        // Tre giri: il primo e il terzo suonati (il terzo a metà, e attaccato un filo prima), il secondo zitto.
        let mut c = giro(2 * bar as i64, 2, 60);
        c.extend(giro(6 * bar as i64 - 30, 1, 62));
        let v = s.suonato(2 * bar, 7 * bar as i64 + 500, &c);
        assert_eq!(v.iter().map(|r| (r.at, r.len, r.notes().len(), r.notes()[0].at)).collect::<Vec<_>>(), [(2 * bar, 2 * bar, 8, 0), (2 * bar, bar, 4, 0)]);
        v.into_iter().for_each(|r| _ = s.prova(0, r));
        // La seconda copre la prima battuta; la prima si sente ancora nell'altra.
        assert_eq!(tasti(&s).iter().map(|n| (n.1, n.2)).collect::<Vec<_>>(), [[(62, 2); 4], [(60, 1); 4]].concat());
        assert_eq!(s.tracks[0].prove.iter().map(Vec::len).collect::<Vec<_>>(), [1, 1]);
        assert_eq!(Song::from_text(&s.to_text()).unwrap(), s, "le prove si salvano");
    }

    #[test]
    fn si_sceglie_blocco_per_blocco() {
        let mut s = brano();
        let bar = s.bar();
        for k in [60, 62, 64] {
            for r in s.suonato(0, 8 * bar as i64, &giro(0, 8, k)) {
                s.prova(0, r);
            }
        }
        assert_eq!((s.tracks[0].prove.len(), s.tracks[0].regions.len()), (3, 1));
        let b = s.blocchi(0);
        assert_eq!(b, [(0, 2 * bar), (2 * bar, 4 * bar), (4 * bar, 6 * bar), (6 * bar, 8 * bar)]);
        // Il secondo blocco dalla prima prova, il terzo pure: diventano un pezzo solo.
        s.scegli(0, 1, b[1].0, b[1].1);
        s.scegli(0, 1, b[2].0, b[2].1);
        assert_eq!(s.tracks[0].regions.iter().map(|r| (r.at / bar, r.end() / bar, r.prova)).collect::<Vec<_>>(), [(0, 2, 3), (2, 6, 1), (6, 8, 3)]);
        assert_eq!((s.blocchi(0), s.si_sente(0, b[1].0, b[1].1), s.si_sente(0, b[3].0, b[3].1)), (vec![b[0], (2 * bar, 4 * bar), b[2], b[3]], 1, 3));
        // Il confine fra le due si sposta e niente resta scoperto, da una parte e dall'altra.
        s.rifila((0, 0), false, bar);
        assert_eq!((s.tracks[0].regions[0].end(), s.tracks[0].regions[1].at, tasti(&s).len()), (bar, bar, 32));
        s.rifila((0, 1), true, 3 * bar);
        assert_eq!((s.tracks[0].regions[0].end(), s.tracks[0].regions[1].at, tasti(&s).len()), (3 * bar, 3 * bar, 32));
        assert_eq!(tasti(&s)[11].1, 64);
        // Una nota ritoccata resta nella sua prova, anche dopo averne sentita un'altra.
        let mut v = s.suonate((0, 1));
        v[0].key = 72;
        s.scrivi((0, 1), v);
        s.scegli_tutta(0, 2);
        assert!(tasti(&s).iter().all(|n| n.1 == 62) && s.tracks[0].regions.len() == 1);
        s.scegli_tutta(0, 1);
        assert_eq!(tasti(&s).iter().filter(|n| n.1 == 72).count(), 1);
        // Portato altrove, un pezzo non è più una prova; buttate le prove, resta ciò che si sente.
        let prima = tasti(&s);
        s.butta_prova(0, 1);
        assert_eq!((s.tracks[0].prove[0].len(), s.tracks[0].regions[0].prova), (0, 0));
        s.scegli_tutta(0, 3);
        s.butta_prove(0);
        assert!(s.tracks[0].prove.is_empty() && s.blocchi(0).is_empty() && prima.len() == 32);
    }

    #[test]
    fn cio_che_c_era_diventa_la_prima_prova() {
        let mut s = brano();
        let bar = s.bar();
        s.tracks[0].regions.push(Region::new(0, 8 * bar, "Scritta", Body::Midi((0..8).map(|i| Note::new(i * 4 * Q, Q, 50, 80)).collect())));
        let r = s.suonato(2 * bar, 4 * bar as i64, &giro(2 * bar as i64 - 20, 2, 60)).remove(0);
        s.prova(0, r);
        let k = &s.tracks[0];
        assert_eq!((k.prove.len(), k.prove[0][0].len, k.regions.iter().map(|r| r.prova).collect::<Vec<_>>()), (2, 8 * bar, vec![1, 2, 1]));
        // E in un punto nuovo si ricomincia dalla prima riga.
        let r = Region::new(20 * bar, bar, "", Body::Midi(Vec::new()));
        s.prova(0, r.clone());
        assert_eq!((s.tracks[0].prove[0].len(), s.tracks[0].regions[3].prova), (1, 0), "da solo è un pezzo e basta");
        s.prova(0, r);
        assert_eq!((s.tracks[0].prove[0].len(), s.tracks[0].regions[3].prova), (2, 2));
    }
}
