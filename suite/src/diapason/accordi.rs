//! Gli accordi del brano: chi li cambia, che cosa fanno le note già scritte, e che cosa si può vedere prima di
//! deciderlo. I musicisti (`studio`) li seguono da sé; una registrazione non si tocca.
use super::studio::{chord_at, diatonic, vicino, Chord, QUALITIES};
use super::{gen, Body, Kind, Note, Song, Track, TPQ};
use alloc::{format, string::String, vec::Vec};

/// Che cosa fa una traccia quando un accordo cambia (`Track::segue`).
pub const SEGUE: [&str; 3] = ["Tutto", "Solo il basso", "Niente"];

/// I giri pronti: il nome e i gradi, uno per battuta, in maggiore e in minore.
pub const GIRI: [(&str, [u8; 4], [u8; 4]); 5] = [
    ("Solare", [0, 4, 5, 3], [0, 5, 2, 6]), ("Malinconico", [5, 3, 0, 4], [0, 3, 5, 4]), ("Sospeso", [3, 0, 4, 5], [5, 6, 0, 2]),
    ("Epico", [5, 4, 3, 4], [0, 6, 5, 6]), ("Di una volta", [0, 5, 3, 4], [0, 3, 6, 2]),
];

/// Chi suona arriva un poco prima del tempo: una nota è di un accordo già da qui.
const PRIMA: i64 = TPQ as i64 / 8;
/// Una nota che continua nell'accordo dopo per meno di così è solo il pedale.
const CODA: i64 = TPQ as i64 / 2;

const LETTERE: [&str; 12] = ["Do", "Do♯", "Re", "Mi♭", "Mi", "Fa", "Fa♯", "Sol", "La♭", "La", "Si♭", "Si"];

/// Una nota senza la sua ottava: «Fa♯».
pub fn lettera(pc: u8) -> &'static str {
    LETTERE[pc as usize % 12]
}

/// Un accordo con dove comincia e dove finisce.
pub type Tratto = (u32, u32, Chord);

/// Che cosa cambia in una traccia dentro un tratto: le note che se ne vanno e quelle che arrivano (dall'inizio del
/// brano), e quante altezze diverse c'erano.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cambio {
    pub via: Vec<Note>,
    pub nuove: Vec<Note>,
    pub tutte: usize,
}

impl Chord {
    /// Come si legge: «La m 7», «Fa♯».
    pub fn scritto(&self) -> String {
        let q = QUALITIES[self.q as usize % QUALITIES.len()].0;
        match q.strip_prefix('m').filter(|r| !r.starts_with('a')) {
            Some("") => format!("{} m", lettera(self.root)),
            Some(r) => format!("{} m {r}", lettera(self.root)),
            None if q.is_empty() || q == "°" => format!("{}{q}", lettera(self.root)),
            None => format!("{} {q}", lettera(self.root)),
        }
    }
    pub fn minore(&self) -> bool {
        matches!(self.q, 1 | 4 | 6)
    }
    pub fn uguale(&self, a: &Chord) -> bool {
        (self.root, self.q) == (a.root, a.q)
    }
    fn dentro(&self, key: u8) -> bool {
        self.intervals().contains(&((key + 12 - self.root % 12) % 12))
    }
}

/// Che cosa dà un accordo in questa tonalità, in una parola.
pub fn dice(key: u8, minor: bool, c: &Chord) -> &'static str {
    const MAGG: [&str; 7] = ["a casa", "in cammino", "sognante", "aperto", "vuole tornare", "malinconico", "teso"];
    const MIN: [&str; 7] = ["a casa", "teso", "luminoso", "profondo", "vuole tornare", "aperto", "in cammino"];
    match diatonic(key, minor).iter().position(|d| d.root == c.root && (d.minore() == c.minore() || minor && !c.minore() && d.root == (key + 7) % 12)) {
        Some(_) if matches!(c.q, 5 | 7) => "sospeso",
        Some(g) => if minor { MIN[g] } else { MAGG[g] },
        None => "a sorpresa",
    }
}

/// Le quattro voci di ogni accordo, dal basso: le tre di sopra si muovono meno che possono.
pub fn voci(v: &[Tratto]) -> Vec<[u8; 4]> {
    let mut prima = [59, 62, 67];
    v.iter().map(|(_, _, c)| {
        // Con quattro note la fondamentale la tiene il basso.
        let iv = c.intervals();
        let su = vicino(c.root, &iv[iv.len() - 3..], &prima);
        prima = [su[0], su[1], su[2]];
        [c.bass(43), su[0], su[1], su[2]]
    }).collect()
}

/// L'accordo che le note `v` dicono (altezza, e quanto pesano). `casa`: gli accordi che ci si aspetta.
pub fn accordo_di(v: &[(u8, u32)], casa: &[Chord]) -> Option<(u8, u8)> {
    let basso = v.iter().map(|n| n.0).min()? % 12;
    let mut pesi = [0i64; 12];
    v.iter().for_each(|n| pesi[n.0 as usize % 12] += n.1.max(1) as i64);
    let tutto: i64 = pesi.iter().sum();
    let voto = |c: &Chord| -> i64 {
        let iv = c.intervals();
        let (mut su, mut manca) = (0, 0);
        for (i, p) in iv.iter().map(|i| pesi[((c.root + i) % 12) as usize]).enumerate() {
            su += p;
            // La quinta può mancare; la terza e la settima fanno l'accordo.
            manca += (p * 25 < tutto) as i64 * if i == 2 { tutto / 12 } else { tutto / 5 };
        }
        let casa = casa.iter().any(|k| k.root == c.root && (k.q == c.q || c.q == if k.q == 1 { 4 } else { 3 })) as i64;
        2 * su - tutto - manca + (c.root == basso) as i64 * tutto / 6 + casa * tutto / 8 - (iv.len() as i64 - 3) * tutto / 14 - matches!(c.q, 5..=8) as i64 * tutto / 10
    };
    (0..12 * QUALITIES.len() as u8).map(|i| Chord { at: 0, root: i % 12, q: i / 12 }).max_by_key(voto).map(|c| (c.root, c.q))
}

/// Dove va una nota scritta sull'accordo `p` quando diventa `d`. `basso`: tiene la sua parte (fondamentale, terza,
/// quinta); se no resta dov'è finché può, e poi va alla più vicina.
fn va(key: u8, basso: bool, p: &Chord, d: &Chord, scala: &[u8; 12]) -> u8 {
    let vicina = |f: &dyn Fn(u8) -> bool| (0..7).flat_map(|i| [key.saturating_sub(i), (key + i).min(127)]).find(|&k| f(k)).unwrap_or(key);
    let grado = p.intervals().iter().position(|&i| i == (key + 12 - p.root % 12) % 12);
    match grado {
        Some(g) if basso => {
            let pc = (d.root + d.intervals().get(g).copied().unwrap_or(0)) % 12;
            vicina(&|k| k % 12 == pc)
        }
        Some(_) if !d.dentro(key) => vicina(&|k| d.dentro(k)),
        // Una nota di passaggio resta, se l'accordo nuovo non ne ha una sua a un semitono fuori dalla scala.
        None if !d.dentro(key) => [key.saturating_sub(1), (key + 1).min(127)].into_iter().find(|&k| d.dentro(k) && scala[k as usize % 12] == 0).unwrap_or(key),
        _ => key,
    }
}

/// Le note di un pezzo, quando fra `da` e `a` (dal suo inizio) l'accordo `p` diventa `d`.
fn segui(n: &mut Vec<Note>, da: i64, a: i64, segue: u8, basso: bool, p: &Chord, d: &Chord, scala: &[u8; 12]) {
    let tocca = |x: &Note| (x.at as i64) < a - PRIMA && x.end() as i64 > da + CODA.min((a - da) / 2);
    let Some(fondo) = n.iter().filter(|x| tocca(x)).map(|x| x.key).min() else { return };
    let mut v = Vec::with_capacity(n.len());
    for x in n.drain(..) {
        let (i, f) = (x.at as i64, x.end() as i64);
        let sotto = basso || x.key % 12 == p.root % 12 && x.key <= fondo + 12 && x.key < 60;
        let k = if sotto || segue == 0 { va(x.key, sotto, p, d, scala) } else { x.key };
        if !tocca(&x) || k == x.key || i < da - PRIMA && f < da + CODA {
            v.push(x);
            continue;
        }
        // Una nota tenuta da prima, o che continua dopo, lì resta com'era.
        let (m0, m1) = (if i < da - PRIMA { da } else { i }, if f > a + CODA { a } else { f });
        for (i, f, key) in [(i, m0, x.key), (m0, m1, k), (m1, f, x.key)] {
            if i < f {
                v.push(Note { at: i as u32, len: (f - i) as u32, key, ..x });
            }
        }
    }
    *n = v;
}

impl Track {
    /// Suona note che un accordo può cambiare.
    pub fn accorda(&self) -> bool {
        !matches!(self.kind, Kind::Drummer | Kind::Audio) && self.patch().cat != 7
    }
}

impl Song {
    /// Gli accordi uno per uno, fino in fondo al brano. Dove nessuno li ha scritti c'è il giro che i musicisti suonano
    /// intanto, uno per battuta.
    pub fn accordi(&self) -> Vec<Tratto> {
        let bar = self.bar();
        let ultimo = self.chords.last().map_or(0, |c| c.at + bar);
        let fine = self.end().max(ultimo).max(8 * bar).div_ceil(bar) * bar;
        let v: Vec<Chord> = if self.chords.is_empty() { (0..fine / bar).map(|b| Chord { at: b * bar, ..chord_at(self, b * bar) }).collect() } else { self.chords.clone() };
        (0..v.len()).map(|i| (if i == 0 { 0 } else { v[i].at }, v.get(i + 1).map_or(fine, |c| c.at), v[i])).collect()
    }
    /// Scrive gli accordi `v`, senza due nello stesso punto.
    fn scrivi_accordi(&mut self, v: impl Iterator<Item = (u32, Chord)>) {
        let mut v: Vec<Chord> = v.map(|(at, c)| Chord { at, ..c }).collect();
        v.sort_by_key(|c| c.at);
        v.dedup_by_key(|c| c.at);
        self.chords = v;
    }
    /// L'accordo `c` da `da` ad `a`; poi riprende quello che c'era. Le note scritte lo seguono, come vuole ogni traccia.
    pub fn metti_accordo(&mut self, da: u32, a: u32, c: Chord) {
        let v = self.accordi();
        let mut dopo: Vec<(u32, Chord)> = v.iter().filter(|x| !(da..a).contains(&x.0)).map(|x| (x.0, x.2)).collect();
        dopo.push((da, c));
        dopo.extend(v.iter().filter(|x| x.0 < a && a < x.1).map(|x| (a, x.2)));
        for x in v.iter().filter(|x| x.0 < a && x.1 > da) {
            self.riaccorda(x.0.max(da), x.1.min(a), &x.2, &c);
        }
        self.scrivi_accordi(dopo.into_iter());
    }
    /// Lo stesso accordo dappertutto.
    pub fn metti_ovunque(&mut self, prima: Chord, c: Chord) {
        for x in self.accordi().into_iter().filter(|x| x.2.uguale(&prima)) {
            self.metti_accordo(x.0, x.1, c);
        }
    }
    /// L'accordo che comincia a `at` comincia a `dove`, e quello prima dura di più o di meno.
    pub fn sposta_accordo(&mut self, at: u32, dove: u32) {
        let v = self.accordi();
        let Some(i) = v.iter().position(|x| x.0 == at).filter(|&i| i > 0) else { return };
        let passo = self.beat();
        let dove = dove.clamp(v[i - 1].0 + passo, (v[i].1 - passo).max(v[i - 1].0 + passo));
        if dove > at { self.riaccorda(at, dove, &v[i].2, &v[i - 1].2) } else { self.riaccorda(dove, at, &v[i - 1].2, &v[i].2) }
        self.scrivi_accordi(v.iter().map(|x| (if x.0 == at { dove } else { x.0 }, x.2)));
    }
    /// Via l'accordo che comincia a `at`: quello prima continua (o quello dopo, se era il primo).
    pub fn togli_accordo(&mut self, at: u32) {
        let v = self.accordi();
        let Some(i) = v.iter().position(|x| x.0 == at).filter(|_| v.len() > 1) else { return };
        let altro = v[if i == 0 { 1 } else { i - 1 }].2;
        self.riaccorda(v[i].0, v[i].1, &v[i].2, &altro);
        self.scrivi_accordi(v.iter().enumerate().filter(|(k, _)| *k != i.max(1)).map(|(k, x)| (x.0, if k == i { altro } else { x.2 })));
    }
    /// Lo stesso accordo due volte, tagliato a metà sul movimento: la seconda si può cambiare. Torna dove comincia.
    pub fn dividi_accordo(&mut self, at: u32) -> Option<u32> {
        let v = self.accordi();
        let x = v.iter().find(|x| x.0 == at)?;
        let m = at + (x.1 - at) / self.beat() / 2 * self.beat();
        (m > at).then(|| self.scrivi_accordi(v.iter().map(|x| (x.0, x.2)).chain([(m, x.2)]))).map(|_| m)
    }
    /// Il giro pronto `g` (`GIRI`) da `da` ad `a`, un accordo per battuta.
    pub fn metti_giro(&mut self, da: u32, a: u32, g: usize) {
        let (d, bar) = (diatonic(self.key, self.minor), self.bar());
        let gradi = if self.minor { GIRI[g].2 } else { GIRI[g].1 };
        for (i, at) in (da..a).step_by(bar as usize).enumerate() {
            self.metti_accordo(at, (at + bar).min(a), d[gradi[i % 4] as usize]);
        }
    }
    /// Gli accordi che la traccia `t` suona già, battuta per battuta; dove tace restano quelli che c'erano.
    pub fn accordi_da(&mut self, t: usize) {
        let (bar, casa) = (self.bar(), diatonic(self.key, self.minor));
        let note: Vec<Note> = self.tracks[t].regions.iter().flat_map(|r| gen::notes(self, r).into_iter().map(|n| Note { at: n.at + r.at, ..n })).collect();
        let v: Vec<(u32, Chord)> = (0..self.end().div_ceil(bar)).map(|b| {
            let (da, a) = ((b * bar) as i64 - PRIMA, ((b + 1) * bar) as i64 - PRIMA);
            // Pesa quanto dura, di più in basso: sopra c'è la melodia, che passa. Una coda dell'accordo prima conta poco.
            let qui: Vec<(u8, u32)> = note.iter().filter(|n| (n.at as i64) < a && n.end() as i64 > da).map(|n| {
                let dura = (n.end() as i64).min(a) - (n.at as i64).max(da);
                (n.key, dura as u32 * if n.key < 60 { 3 } else { 2 } / if (n.at as i64) < da { 8 } else { 2 })
            }).filter(|n| n.1 > 60).collect();
            let (root, q) = accordo_di(&qui, &casa).unwrap_or_else(|| (chord_at(self, b * bar).root, chord_at(self, b * bar).q));
            (b * bar, Chord { at: 0, root, q })
        }).collect();
        self.scrivi_accordi(v.into_iter());
    }

    fn riaccorda(&mut self, da: u32, a: u32, p: &Chord, d: &Chord) {
        if p.uguale(d) || da >= a {
            return;
        }
        let mut scala = [0u8; 12];
        self.scale().iter().for_each(|g| scala[((self.key + g) % 12) as usize] = 1);
        for t in self.tracks.iter_mut().filter(|t| t.segue < 2 && t.accorda()) {
            let (segue, basso) = (t.segue, t.patch().cat == 4);
            for r in t.regions.iter_mut().chain(t.prove.iter_mut().flatten()) {
                let da_qui = |x: u32| x as i64 - r.at as i64 + r.skip as i64;
                let (da, a, vivo) = (da_qui(da), da_qui(a), r.at < a && r.end() > da);
                if let (Body::Midi(n), true) = (&mut r.body, vivo) {
                    segui(n, da, a, segue, basso, p, d, &scala);
                }
            }
        }
    }

    /// Che cosa cambia nella traccia `t` fra `da` e `a` se il brano diventa `dopo`.
    pub fn cambio(&self, dopo: &Song, t: usize, da: u32, a: u32) -> Cambio {
        let note = |s: &Song| -> Vec<Note> {
            let v = s.tracks[t].regions.iter().filter(|r| r.at < a && r.end() > da);
            v.flat_map(|r| gen::notes(s, r).into_iter().filter(|n| n.at < r.len).map(|n| Note { at: n.at + r.at, ..n })).filter(|n| (n.at as i64) < a as i64 - PRIMA && n.end() as i64 > da as i64 + CODA / 2).collect()
        };
        let (p, d) = (note(self), note(dopo));
        let manca = |v: &[Note], w: &[Note]| v.iter().filter(|x| !w.iter().any(|y| y.key == x.key && y.at == x.at)).copied().collect::<Vec<_>>();
        // Una nota tenuta che si spezza ha lo stesso suono di prima, da un altro punto.
        let nuove = manca(&d, &p).into_iter().filter(|x| !p.iter().any(|y| y.key == x.key && y.at < x.at && y.end() >= x.end())).collect();
        let mut alte: Vec<u8> = p.iter().map(|n| n.key).collect();
        alte.sort_unstable();
        alte.dedup();
        Cambio { via: manca(&p, &d), nuove, tutte: alte.len() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diapason::{vento, BATTUTA};

    fn nomi(s: &Song) -> Vec<String> {
        s.accordi().iter().map(|x| x.2.scritto()).collect()
    }
    fn acc(root: u8, q: u8) -> Chord {
        Chord { at: 0, root, q }
    }

    /// Un accordo cambiato: il basso va alla fondamentale nuova, chi già ci sta non si muove, il resto del brano è lo stesso.
    #[test]
    fn le_note_seguono_l_accordo() {
        let mut s = vento::brano();
        let prima = s.clone();
        let (da, a) = (16 * BATTUTA, 17 * BATTUTA);
        assert_eq!(s.accordi()[16].2.scritto(), "Do");
        s.metti_accordo(da, a, acc(9, 4));
        assert_eq!((s.accordi()[16].2.scritto(), s.chords.len()), ("La m 7".into(), 42));
        let c = |t: usize| prima.cambio(&s, t, da, a);
        // Il basso: ogni nota tiene la sua parte, e resta fra le sue corde.
        let basso = prima.tracks.iter().position(|t| t.name == "Basso").unwrap();
        let b = c(basso);
        assert!(b.via.iter().any(|n| n.key % 12 == 0) && b.nuove.iter().all(|n| n.key >= 26 && [9, 0, 4, 7].contains(&(n.key % 12))), "{b:?}");
        // Gli altri: solo i Do in fondo diventano La, perché Do, Mi e Sol ci stanno.
        for t in (0..prima.tracks.len()).filter(|&t| t != basso) {
            assert!(c(t).via.iter().all(|n| n.key % 12 == 0 && n.key < 60) && c(t).nuove.iter().all(|n| n.key % 12 == 9), "{} {:?}", prima.tracks[t].name, c(t));
        }
        // Fuori dalla battuta non cambia niente, e tornando indietro le note sono quelle.
        for t in 0..prima.tracks.len() {
            assert_eq!((prima.cambio(&s, t, 0, da).via.len(), prima.cambio(&s, t, a, 42 * BATTUTA).via.len()), (0, 0), "{}", prima.tracks[t].name);
        }
        // Chi non lo segue resta com'è; chi segue col solo basso muove solo quello.
        let mut f = prima.clone();
        f.tracks[basso].segue = 2;
        f.tracks[5].segue = 1;
        f.metti_accordo(da, a, acc(2, 0));
        assert_eq!(prima.cambio(&f, basso, da, a), Cambio { tutte: b.tutte, ..Cambio::default() });
        assert!(prima.cambio(&f, 5, da, a).via.iter().all(|n| n.key % 12 == 0 && n.key < 60));
        assert_eq!(Song::from_text(&f.to_text()).unwrap(), f);
    }

    /// Una nota tenuta su due accordi si spezza solo dove serve.
    #[test]
    fn le_note_tenute() {
        let mut s = Song::default();
        let t = s.add_track(Kind::Inst, Some(0));
        s.chords = studio_accordi("Do Fa Do Do");
        let n = |b: u32, l: u32, key: i64| Note::new((b * BATTUTA) as i64, (l * BATTUTA) as i64, key, 80);
        s.tracks[t].regions.push(crate::diapason::Region::new(0, 4 * BATTUTA, "", Body::Midi(alloc::vec![n(0, 4, 72), n(0, 1, 64), n(1, 1, 69)])));
        s.metti_accordo(BATTUTA, 2 * BATTUTA, acc(7, 0));
        let v: Vec<(u32, u32, u8)> = s.tracks[t].regions[0].notes().iter().map(|n| (n.at / BATTUTA, n.len / BATTUTA, n.key)).collect();
        assert_eq!(v, [(0, 1, 72), (1, 1, 71), (2, 2, 72), (0, 1, 64), (1, 1, 67)]);
    }
    fn studio_accordi(v: &str) -> Vec<Chord> {
        crate::diapason::studio::parse_chords(&Song::default(), v).unwrap()
    }

    /// Dividere, spostare il confine, togliere, un giro pronto: gli accordi restano in fila.
    #[test]
    fn la_fila_degli_accordi() {
        let mut s = Song::default();
        // Nessuno li ha scritti: c'è il giro di partenza, e cambiarne uno scrive gli altri.
        assert_eq!(nomi(&s)[..4], ["Do", "Sol", "La m", "Fa"]);
        s.metti_accordo(BATTUTA, 2 * BATTUTA, acc(4, 1));
        assert_eq!(nomi(&s)[..4], ["Do", "Mi m", "La m", "Fa"]);
        assert_eq!(s.dividi_accordo(BATTUTA), Some(BATTUTA + BATTUTA / 2));
        s.metti_accordo(BATTUTA + BATTUTA / 2, 2 * BATTUTA, acc(6, 6));
        assert_eq!(nomi(&s)[..4], ["Do", "Mi m", "Fa♯°", "La m"]);
        s.sposta_accordo(2 * BATTUTA, BATTUTA);
        assert_eq!(s.accordi()[3].0, BATTUTA * 7 / 4, "non passa sopra a quello prima");
        s.togli_accordo(BATTUTA + BATTUTA / 2);
        s.togli_accordo(0);
        assert_eq!((nomi(&s)[..2].to_vec(), s.accordi()[1].0), (alloc::vec!["Mi m".into(), String::from("La m")], BATTUTA * 7 / 4));
        s.metti_giro(0, 4 * BATTUTA, 4);
        assert_eq!(nomi(&s)[..5], ["Do", "La m", "Fa", "Sol", "Do"]);
        s.metti_ovunque(acc(0, 0), acc(0, 3));
        assert_eq!(nomi(&s)[..5], ["Do maj7", "La m", "Fa", "Sol", "Do maj7"]);
        let v = voci(&s.accordi());
        assert!(v.windows(2).all(|w| (1..4).all(|i| w[0][i].abs_diff(w[1][i]) <= 5)) && v.iter().all(|v| v[0] < v[1] && v[1] < v[2] && v[2] < v[3]), "{v:?}");
        assert_eq!([(5, 0), (9, 1), (2, 0), (7, 5)].map(|(r, q)| dice(0, false, &acc(r, q))), ["aperto", "malinconico", "a sorpresa", "sospeso"]);
    }

    /// Gli accordi si leggono da chi li suona già.
    #[test]
    fn si_riconoscono() {
        let casa = diatonic(0, false);
        for (note, nome) in [(&[60, 64, 67][..], "Do"), (&[57, 60, 64, 67], "La m 7"), (&[59, 62, 65, 67], "Sol 7"), (&[60, 65, 69], "Fa"), (&[62, 66, 69], "Re"), (&[60, 65, 67], "Do sus4"), (&[36], "Do")] {
            let v: Vec<(u8, u32)> = note.iter().map(|&k| (k, 100)).collect();
            let (root, q) = accordo_di(&v, &casa).unwrap();
            assert_eq!(acc(root, q).scritto(), nome, "{note:?}");
        }
        // Dalla chitarra e dal pianoforte di «Vento di mare», senza la sua traccia degli accordi.
        let vero = vento::brano();
        for t in [3, 5] {
            let mut s = vero.clone();
            s.chords.clear();
            s.accordi_da(t);
            let giusti = vero.accordi().iter().zip(s.accordi()).filter(|(a, b)| a.2.root == b.2.root && a.2.minore() == b.2.minore()).count();
            assert!(giusti >= 34, "{} {giusti} su 42: {:?}", vero.tracks[t].name, nomi(&s));
        }
    }
}
