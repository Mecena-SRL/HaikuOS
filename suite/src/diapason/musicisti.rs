//! Chi suona una traccia: una persona per ogni strumento, quanto forte e quanto ricco pezzo per pezzo, e i colpi di
//! batteria messi a mano, che restano anche se lei cambia idea. Che cosa suonano lo sanno `gen` e `studio`.
use super::gen::{self, drummers, hash};
use super::mano::{Mano, S};
use super::monta::Pezzo;
use super::studio::{tempo, Player, STYLES};
use super::{Body, Groove, Kind, Note, Region, Song, Track, HATS, KICK, PERC, TOMS, TPQ};
use alloc::{string::String, vec::Vec};

/// Come una persona prende la sua parte, qualunque strumento suoni.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Modo {
    /// Le stesse cose dette in un altro modo: 0 la prima idea.
    pub idea: u8,
    /// Di quanti millesimi sta dietro al tempo.
    pub dietro: u8,
    /// Prende il tempo dal batterista, e lascia spazio dove canta la voce.
    pub segue: bool,
    pub spazio: bool,
}
impl Default for Modo {
    fn default() -> Modo {
        Modo { idea: 0, dietro: 0, segue: true, spazio: true }
    }
}
/// Dopo queste idee si torna alla prima.
const IDEE: u8 = 6;

/// La batteria vista dall'alto: nome, tasto, a che parte del suonare appartiene.
pub const TAMBURI: [(&str, u8, u8); 9] = [
    ("Cassa", 36, KICK), ("Rullante", 38, KICK), ("Charleston", 42, HATS), ("Tom", 48, TOMS), ("Tom medio", 45, TOMS), ("Tom basso", 43, TOMS),
    ("Piatto", 49, HATS), ("Ride", 51, HATS), ("Shaker", 70, PERC),
];
/// I colpi di chi scrive, tamburo per tamburo, un bit per sedicesimo: quelli messi e quelli tolti, in ogni battuta.
pub type Tuoi = [(u32, u32); 9];

pub fn tamburo(key: u8) -> usize {
    match key {
        35 | 36 => 0,
        37..=40 => 1,
        42 | 44 | 46 | 54 => 2,
        48 | 50 => 3,
        45 | 47 => 4,
        41 | 43 => 5,
        49 | 52 | 55 | 57 => 6,
        51 | 53 | 59 => 7,
        _ => 8,
    }
}
/// La battuta del pezzo e il sedicesimo dove cade un colpo, anche se è suonato un soffio prima o dopo.
pub fn passo(at: u32, bar: u32) -> (u32, u32) {
    let (s, n) = ((at + S / 2 - S / 8) / S, (bar / S).max(1));
    (s / n, s % n)
}

/// Chi suona nello stile `STYLES`: il nome e due parole su di lui.
const NOMI: [(&str, &str); 13] = [
    ("Rocco", "solido, poche note"), ("Dora", "pop, si muove"), ("Walter", "jazz, cammina"), ("Milo", "funk, stretto"),
    ("Bice", "accordi pieni"), ("Irene", "ballata, due mani"), ("Dino", "pop, con le spinte"), ("Lia", "arpeggi"),
    ("Pietro", "cantautore, pennate"), ("Anna", "dolce, con le dita"), ("Rudi", "rock, potente"), ("Zeno", "reggae, in levare"), ("Olga", "note lunghe"),
];
/// Due parole su ogni batterista, nell'ordine di `drummers`.
const TOCCO: [&str; 12] = [
    "pop, dritto", "cantautore, morbida", "rock, tanti tom", "hip hop, dondola", "elettronica, in quattro", "soul, note fantasma", "jazz, in swing", "trap, 808",
    "house, in quattro", "funk, stretto", "mediterranea, tamburello", "lo-fi, pigro",
];
/// Il nome di chi suona: il batterista `chi`, o lo stile `chi`.
pub fn nome(batteria: bool, chi: u8) -> &'static str {
    if batteria { drummers()[chi as usize % drummers().len()].name } else { NOMI[chi as usize % NOMI.len()].0 }
}

impl Body {
    /// Chi lo suona, se lo suona qualcuno: un batterista (`drummers`) o uno stile (`STYLES`).
    pub fn chi(&self) -> Option<u8> {
        match self {
            Body::Drums(g) => Some(g.who),
            Body::Session(p) => Some(p.style),
            _ => None,
        }
    }
    /// Quanto è ricco e quanto è forte.
    pub fn campo(&mut self) -> Option<(&mut u8, &mut u8)> {
        match self {
            Body::Drums(g) => Some((&mut g.x, &mut g.y)),
            Body::Session(p) => Some((&mut p.x, &mut p.y)),
            _ => None,
        }
    }
    pub fn dove(&self) -> Option<(u8, u8)> {
        self.clone().campo().map(|c| (*c.0, *c.1))
    }
    pub fn modo(&mut self) -> Option<&mut Modo> {
        match self {
            Body::Drums(g) => Some(&mut g.modo),
            Body::Session(p) => Some(&mut p.modo),
            _ => None,
        }
    }
}

impl Track {
    /// Che mestiere fa chi la suona: basso, tastiere, chitarra, batteria (3). Nessuno per una voce.
    pub fn mestiere(&self) -> Option<u8> {
        match (self.kind, self.patch().cat) {
            (Kind::Drummer, _) | (Kind::Inst, 7) => Some(3),
            (Kind::Inst, 4) => Some(0),
            (Kind::Inst, 3) => Some(2),
            (Kind::Inst, 0..=2 | 5 | 6) => Some(1),
            _ => None,
        }
    }
    /// Chi la può suonare: il numero, il nome, due parole.
    pub fn gente(&self) -> Vec<(u8, &'static str, &'static str)> {
        match (self.mestiere(), self.patch().cat) {
            (None, _) => Vec::new(),
            (Some(3), _) => drummers().iter().enumerate().map(|(i, d)| (i as u8, d.name, TOCCO[i])).collect(),
            // Archi e fiati prima di tutto tengono le note.
            (_, 5 | 6) => [12, 4, 7].iter().map(|&i| (i as u8, NOMI[i].0, NOMI[i].1)).collect(),
            (Some(m), _) => STYLES.iter().enumerate().filter(|s| s.1 .0 == m).map(|(i, _)| (i as u8, NOMI[i].0, NOMI[i].1)).collect(),
        }
    }
    pub fn chi(&self) -> Option<u8> {
        self.regions.iter().find_map(|r| r.body.chi())
    }
}

impl Song {
    /// Le parti di una traccia suonate da qualcuno: il pezzo, e la sezione del brano dov'è.
    pub fn parti(&self, t: usize) -> Vec<(usize, String)> {
        let bar = self.bar();
        let sezione = |r: &Region| self.markers.iter().find(|m| (m.at..m.at + m.len).contains(&(r.at / bar))).map_or(&r.name, |m| &m.name).clone();
        self.tracks[t].regions.iter().enumerate().filter(|r| r.1.body.chi().is_some()).map(|(i, r)| (i, sezione(r))).collect()
    }

    /// Dà la traccia a `chi`. I pezzi che ci sono restano dove sono, ricchi e forti com'erano; una traccia vuota si
    /// suona tutta, sezione per sezione. Le registrazioni non si toccano.
    pub fn affida(&mut self, t: usize, chi: u8) {
        let Some(m) = self.tracks[t].mestiere() else { return };
        let bar = self.bar();
        let corpo = |x, y| if m == 3 { Body::Drums(Groove { who: chi, x, y, ..Groove::default() }) } else { Body::Session(Player { style: chi, kind: STYLES[chi as usize].0, x, y, ..Player::new(m) }) };
        if self.tracks[t].regions.is_empty() {
            let v: Vec<Region> = self.markers.iter().map(|k| Region::new(k.at * bar, k.len * bar, &k.name, corpo(45, 55))).collect();
            let tutto = || [Region::new(0, self.bars().max(8) * bar, nome(m == 3, chi), corpo(45, 55))].into();
            self.tracks[t].regions = if v.is_empty() { tutto() } else { v };
        }
        for i in 0..self.tracks[t].regions.len() {
            let r = &self.tracks[t].regions[i];
            let mut nuovo = r.clone();
            match &mut nuovo.body {
                Body::Drums(g) if m == 3 => g.who = chi,
                Body::Session(p) if m < 3 => (p.style, p.kind) = (chi, STYLES[chi as usize].0),
                Body::Audio(_) => continue,
                _ => {
                    let v = gen::notes(self, r);
                    let forza = v.iter().map(|n| n.vel as u32).sum::<u32>() / (v.len() as u32).max(1);
                    let mut colpi: Vec<u32> = v.iter().map(|n| n.at / S).collect();
                    colpi.dedup();
                    let fitto = colpi.len() as u32 * bar / r.len.max(1);
                    nuovo.body = corpo((fitto * 7).clamp(15, 85) as u8, ((forza.saturating_sub(45)) * 5 / 3).clamp(12, 92) as u8);
                    // Chi suona da sé conta le battute dall'inizio del suo pezzo.
                    let (a, z) = ((r.at + bar / 2) / bar * bar, (r.end() + bar / 2) / bar * bar);
                    (nuovo.at, nuovo.len, nuovo.skip) = (a, z.saturating_sub(a), 0);
                }
            }
            self.tracks[t].regions[i] = nuovo;
        }
        self.tracks[t].regions.retain(|r| r.len > 0);
        if m == 3 {
            self.tracks[t].set_patch(super::sound::patch(drummers()[chi as usize].kit));
        }
    }

    /// La traccia torna a chi scrive: quello che si sentiva resta, in note.
    pub fn suono_io(&mut self, t: usize) {
        for i in 0..self.tracks[t].regions.len() {
            if self.tracks[t].regions[i].body.chi().is_some() {
                self.scrivi((t, i), self.suonate((t, i)));
            }
        }
    }

    pub fn altra_idea(&mut self, p: Pezzo) {
        if let Some(m) = self.tracks[p.0].regions[p.1].body.modo() {
            m.idea = (m.idea + 1) % IDEE;
        }
    }

    /// I colpi di una battuta di un pezzo, tamburo per tamburo: quanto forte su ogni sedicesimo (0: niente).
    pub fn colpi(&self, p: Pezzo, battuta: u32) -> [Vec<u8>; 9] {
        let bar = self.bar();
        let mut v: [Vec<u8>; 9] = core::array::from_fn(|_| alloc::vec![0; (bar / S) as usize]);
        for n in self.suonate(p) {
            let (b, s) = passo(n.at, bar);
            if b == battuta {
                let c = &mut v[tamburo(n.key)][s as usize];
                *c = n.vel.max(*c);
            }
        }
        v
    }
    /// Mette o toglie un colpo a mano, in ogni battuta del pezzo; `battuta` è quella che si guarda.
    pub fn tocca_colpo(&mut self, p: Pezzo, battuta: u32, tamburo: usize, s: u32) {
        if let Some(Body::Midi(_)) = self.pezzo(p).map(|r| &r.body) {
            // Scritto a mano: si tocca solo la sua battuta.
            let (bar, mut v) = (self.bar(), self.suonate(p));
            let (n, key) = (v.len(), v.iter().map(|n| n.key).find(|&k| self::tamburo(k) == tamburo).unwrap_or(TAMBURI[tamburo].1));
            v.retain(|n| passo(n.at, bar) != (battuta, s) || self::tamburo(n.key) != tamburo);
            if v.len() == n {
                v.push(Note { at: battuta * bar + s * S, len: S / 2, key, vel: 96 });
            }
            return self.scrivi(p, v);
        }
        let ce = |k: &Song| k.colpi(p, battuta)[tamburo][s as usize] > 0;
        let (prima, bit) = (ce(self), 1u32 << s);
        let tuoi = |k: &mut Song, f: fn(&mut (u32, u32), u32)| if let Body::Drums(g) = &mut k.tracks[p.0].regions[p.1].body { f(&mut g.tuoi[tamburo], bit) };
        // Prima si toglie il segno di prima; se non basta, se ne mette uno.
        tuoi(self, |c, b| *c = (c.0 & !b, c.1 & !b));
        if ce(self) == prima {
            if prima { tuoi(self, |c, b| c.1 |= b) } else { tuoi(self, |c, b| c.0 |= b) }
        }
    }

    /// Dove canta la voce, fra `da` e `a`.
    pub(super) fn canta(&self, da: u32, a: u32) -> Vec<(u32, u32)> {
        let voce = self.tracks.iter().filter(|t| !t.mute && t.kind == Kind::Audio && t.patch().cat == 8);
        voce.flat_map(|t| &t.regions).filter(|r| matches!(r.body, Body::Audio(_)) && r.at < a && r.end() > da).map(|r| (r.at, r.end())).collect()
    }
}

/// Quello che si aggiunge a ciò che un musicista suona da sé: i colpi messi a mano, lo spazio per la voce, un po' indietro.
pub(super) fn rifinisci(song: &Song, r: &Region, mut v: Vec<Note>) -> Vec<Note> {
    let bar = song.bar();
    let modo = r.body.clone().modo().copied().unwrap_or_default();
    if let Body::Drums(g) = &r.body {
        let voce = if modo.spazio { song.canta(r.at, r.end()) } else { Vec::new() };
        // Mentre si canta niente tom e niente note fantasma.
        v.retain(|n| {
            let zitto = matches!(tamburo(n.key), 3..=5) || n.vel < 45 && passo(n.at, bar).1 % 2 == 1;
            !zitto || !voce.iter().any(|c| (c.0..c.1).contains(&(r.at + n.at)))
        });
        if g.tuoi != Tuoi::default() {
            v.retain(|n| g.tuoi[tamburo(n.key)].1 >> passo(n.at, bar).1 & 1 == 0);
            let (aria, io) = (tempo(song, r), Mano(7, 0, 3.0, 5.0));
            for (i, &(messi, _)) in g.tuoi.iter().enumerate().filter(|t| t.1 .0 != 0) {
                let key = v.iter().map(|n| n.key).find(|&k| tamburo(k) == i).unwrap_or(TAMBURI[i].1);
                let mie: Vec<u32> = v.iter().filter(|n| tamburo(n.key) == i).map(|n| passo(n.at, bar)).map(|(b, s)| b * bar / S + s).collect();
                for p in (0..r.len / S).filter(|p| messi >> (p % (bar / S)) & 1 == 1 && !mie.contains(p)) {
                    v.push(Note { at: io.quando(&aria, p * S, 0, i as u32), len: S / 2, key, vel: io.forza(52.0 + g.y as f32 * 0.5, p * S, i as u32, 5.0) });
                }
            }
            v.sort_by_key(|n| (n.at, n.key));
        }
    }
    let dopo = modo.dietro as u32 * song.bpm as u32 * TPQ / 60_000;
    v.iter_mut().for_each(|n| n.at += dopo);
    v.retain(|n| n.at < r.len);
    v
}

/// Quale delle quattro battute di uno stile si suona, mezza battuta per volta, quando si chiede un'altra idea.
pub(super) fn variante(idea: u8, x: u8, battuta: u32, sedicesimo: u32) -> usize {
    let c = hash(idea as u32 * 977 + battuta % 4 * 31 + sedicesimo / 8);
    let (mia, altra) = if x > 60 { (2, 0) } else { (0, 2) };
    (if x > 30 && c / 2 % 5 == 0 { altra } else { mia }) + c as usize % 2
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diapason::{vento::brano as vento, BATTUTA};

    #[test]
    fn i_colpi_messi_a_mano_restano() {
        let mut s = vento();
        let p = (0, 1);
        let prima = s.colpi(p, 0);
        assert!(prima[0][0] > 0 && prima[1][4] > 0, "cassa in battere, rullante sul due: {prima:?}");
        // Una cassa in più dove non c'è, e via il rullante sul due.
        let vuoto = prima[0].iter().position(|&c| c == 0).unwrap() as u32;
        s.tocca_colpo(p, 0, 0, vuoto);
        s.tocca_colpo(p, 0, 1, 4);
        for b in 0..8 {
            let c = s.colpi(p, b);
            assert!(c[0][vuoto as usize] > 0 && c[1][4] == 0, "battuta {b}");
        }
        // Restano se cambia idea, se cambia chi suona, e nel file.
        s.altra_idea(p);
        s.affida(0, 1);
        assert!(s.colpi(p, 2)[0][vuoto as usize] > 0 && s.colpi(p, 2)[1][4] == 0);
        assert_eq!(Song::from_text(&s.to_text()).unwrap().tracks[0].regions, s.tracks[0].regions);
        // Gli stessi due clic e torna com'era.
        s.affida(0, 5);
        (0..5).for_each(|_| s.altra_idea(p));
        s.tocca_colpo(p, 0, 0, vuoto);
        s.tocca_colpo(p, 0, 1, 4);
        assert_eq!(s.colpi(p, 0), prima);
        assert_eq!(s.tracks[0].regions[1], vento().tracks[0].regions[1]);
    }

    #[test]
    fn una_traccia_si_affida_e_si_riprende() {
        let mut s = vento();
        let (prima, forte) = (s.tracks[2].regions.clone(), |s: &Song, i: usize| s.tracks[2].regions[i].body.dove().unwrap().1);
        s.affida(2, 1);
        assert_eq!(s.parti(2).iter().map(|p| p.1.as_str()).collect::<Vec<_>>(), ["Strofa", "Ritornello", "Strofa", "Ritornello", "Finale"]);
        assert!(forte(&s, 1) > forte(&s, 0) + 20, "il ritornello resta più forte");
        assert!(s.tracks[2].regions.iter().zip(&prima).all(|(a, b)| (a.at, a.len) == (b.at, b.len)));
        let uno = s.suonate((2, 1));
        s.altra_idea((2, 1));
        let due = s.suonate((2, 1));
        assert!(uno != due && uno.iter().chain(&due).all(|n| (28..60).contains(&n.key)));
        // Un po' indietro sposta tutto di altrettanto.
        s.tracks[2].regions[1].body.modo().unwrap().dietro = 20;
        assert_eq!(s.suonate((2, 1))[0].at, due[0].at + 20 * 94 * TPQ / 60_000);
        let suona = s.suonate((2, 1));
        s.suono_io(2);
        assert!(s.tracks[2].chi().is_none() && s.suonate((2, 1)) == suona);
        // Una traccia vuota la suona tutta.
        s.tracks[3].regions.clear();
        s.affida(3, 9);
        assert_eq!(s.parti(3).len(), s.markers.len());
    }

    #[test]
    fn dove_si_canta_c_e_spazio() {
        let mut s = vento();
        let tom = |s: &Song| s.suonate((0, 3)).iter().filter(|n| matches!(tamburo(n.key), 3..=5)).count();
        // Uno di quelli che in quel ritornello usano i tom.
        let prima = (0..12).map(|chi| {
            s.affida(0, chi);
            tom(&s)
        }).find(|&n| n > 3).unwrap();
        let t = s.add_track(Kind::Audio, crate::diapason::PATCHES.iter().position(|p| p.cat == 8).map(|i| i as u16));
        let voce = Body::Audio(crate::diapason::AudioRef { path: "x.wav".into(), bpm: 94, tune: 0, flex: false });
        s.tracks[t].regions.push(Region::new(28 * BATTUTA, 8 * BATTUTA, "voce", voce));
        assert_eq!(tom(&s), 0);
        s.tracks[0].regions[3].body.modo().unwrap().spazio = false;
        assert_eq!(tom(&s), prima);
    }
}
