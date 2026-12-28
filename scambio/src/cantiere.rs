//! Chi legge un formato costruisce il film di qui: tracce per posto, riprese una volta sola.
use alloc::{collections::BTreeMap, format, string::String};
use haiku_moviola::film::{Film, Pezzo, Ripresa, Serie, Titolo, Traccia, TITOLO};
use haiku_moviola::valori::Mappa;
use haiku_moviola::{Cadenza, Id, Tempo};

/// Oltre questi pezzi un file è rotto o ostile.
pub const MASSIMO: usize = 100_000;

pub struct Cantiere {
    pub film: Film,
    pub serie: Id,
    tracce: BTreeMap<(Id, &'static str, i32), Id>,
    riprese: BTreeMap<String, Id>,
    /// Gli intervalli occupati, traccia per traccia.
    pieni: BTreeMap<Id, alloc::vec::Vec<(Tempo, Tempo)>>,
}

impl Cantiere {
    pub fn nuovo(nome: &str, serie: Serie) -> Cantiere {
        let mut film = Film::default();
        film.metti(Titolo { nome: nome.into(), ..Default::default() });
        let id = film.metti(serie);
        if let Some(t) = film.cambia::<Titolo>(TITOLO) {
            t.serie = id;
        }
        Cantiere { film, serie: id, tracce: BTreeMap::new(), riprese: BTreeMap::new(), pieni: BTreeMap::new() }
    }
    /// La traccia `posto` (0 = la prima) di specie `v`, `a` o `t`; la crea se manca.
    pub fn traccia(&mut self, specie: &'static str, posto: i32) -> Id {
        self.traccia_di(self.serie, specie, posto)
    }
    /// Lo stesso, in un'altra sequenza.
    pub fn traccia_di(&mut self, serie: Id, specie: &'static str, posto: i32) -> Id {
        *self.tracce.entry((serie, specie, posto)).or_insert_with(|| {
            let nome = format!("{}{}", specie.to_ascii_uppercase(), posto + 1);
            self.film.metti(Traccia { serie, specie: specie.into(), nome, posto, prima: specie == "v" && posto == 0, ..Default::default() })
        })
    }
    /// La prima traccia da `posto` in su libera fra `a` e `fine`, che resta occupata.
    pub fn libera(&mut self, serie: Id, specie: &'static str, mut posto: i32, a: Tempo, fine: Tempo) -> Id {
        loop {
            let t = self.traccia_di(serie, specie, posto);
            let v = self.pieni.entry(t).or_default();
            if posto >= 63 || !v.iter().any(|x| a < x.1 && x.0 < fine) {
                v.push((a, fine));
                return t;
            }
            posto += 1;
        }
    }
    pub fn ripresa_gia(&self, chiave: &str) -> Option<Id> {
        self.riprese.get(chiave).copied()
    }
    /// La ripresa con quella chiave.
    pub fn ripresa(&mut self, chiave: &str, fai: impl FnOnce() -> Ripresa) -> Id {
        if let Some(&id) = self.riprese.get(chiave) {
            return id;
        }
        let id = self.film.metti(fai());
        self.riprese.insert(chiave.into(), id);
        id
    }
    /// Il film finito, senza un gesto in corso.
    pub fn chiudi(mut self) -> Film {
        // Dove il file non dice che cosa c'è in una ripresa, lo dicono le tracce che la usano.
        let mut usi = BTreeMap::<Id, (bool, bool)>::new();
        for (_, p) in self.film.tutti::<Pezzo>() {
            let u = usi.entry(p.fonte).or_default();
            match self.film.get::<Traccia>(p.traccia).map(|t| t.specie.as_str()) {
                Some("v") => u.0 = true,
                Some("a") => u.1 = true,
                _ => {}
            }
        }
        for (id, (video, audio)) in usi {
            if self.film.get::<Ripresa>(id).is_some_and(|x| x.larga == 0 && x.canali == 0) {
                if let Some(x) = self.film.cambia::<Ripresa>(id) {
                    if video {
                        (x.larga, x.alta) = (1920, 1080);
                    }
                    if audio {
                        x.canali = 2;
                    }
                }
            }
        }
        self.film.gesto();
        self.film
    }
}

/// Un pezzo che parte dal punto `da` della ripresa; in `lungo` ne percorre `corsa` (diverso = velocità cambiata).
pub fn pezzo(traccia: Id, a: Tempo, lungo: Tempo, da: Tempo, corsa: Tempo) -> Pezzo {
    let velocita = if corsa == lungo { Mappa::default() } else { Mappa(alloc::vec![(da, da), (da + lungo.max(1), da + corsa)]) };
    Pezzo { traccia, a, lungo, da, velocita, ..Default::default() }
}

/// Il montaggio da aprire: fra quelli che nessuno usa dentro un altro, il più ricco.
pub fn principale(film: &Film, serie: impl Iterator<Item = Id>) -> Option<Id> {
    let usate: alloc::collections::BTreeSet<Id> = film.tutti::<Pezzo>().map(|x| x.1.fonte).collect();
    let quanti = |s: Id| film.tracce(s).iter().map(|t| film.fila(t.0).len()).sum::<usize>();
    let mut migliore = None;
    for s in serie.filter(|s| !usate.contains(s)) {
        let n = quanti(s);
        if migliore.is_none_or(|m: (Id, usize)| n > m.1) {
            migliore = Some((s, n));
        }
    }
    migliore.map(|m| m.0)
}

/// Il nome del file in fondo a un percorso o a un indirizzo.
pub fn base(p: &str) -> &str {
    p.rsplit(['/', '\\']).next().unwrap_or(p)
}

/// Un timecode letto da un file: con campi enormi (file rovinato) il conto del film traboccherebbe.
pub fn leggi_tc(c: Cadenza, s: &str) -> Option<Tempo> {
    s.split([':', ';', ',', '.']).all(|x| x.trim().trim_start_matches(['-', '+', '0']).len() < 4).then(|| c.leggi(s)).flatten()
}
