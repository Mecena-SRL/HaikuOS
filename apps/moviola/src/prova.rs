//! Il film di prova «Vacanze»: lo montano la pagina web la prima volta che si apre, e le foto.
use crate::{Moviola, TUTTE};
use alloc::vec;
use haiku_moviola::{
    film::{Id, Passaggio, Pezzo, Ripresa, Segno, Titolo, TITOLO},
    tempo::{Tempo, SECONDO},
};

/// I file, coi nomi con cui arrivano.
pub const FILE: [&str; 9] = ["Onde.mp4", "Spiaggia 9.mp4", "Tramonto sul mare.mp4", "Dune 3.mp4", "Aurora boreale.mp4", "Città che dorme.mp4", "Sereno.m4a", "Gabbiani.m4a", "Vento.m4a"];

fn s(x: f64) -> Tempo {
    (x * SECONDO as f64) as Tempo
}

impl Moviola {
    /// Monta il film con le riprese di [`FILE`], già arrivate.
    pub fn monta_prova(&mut self) {
        let trova = |m: &Moviola, n: &str| m.film.tutti::<Ripresa>().find(|x| x.1.nome == n).map(|x| x.0);
        let serie = self.serie();
        let Some(onde) = trova(self, "Onde") else { return };
        self.adatta_serie(onde);
        let prima = self.film.prima(serie);
        let suoni: vec::Vec<Id> = self.film.tracce(serie).iter().filter(|t| t.1.specie == "a").map(|t| t.0).collect();
        let mut film = vec![];
        for (n, a, lungo, da) in [("Onde", 0.0, 12.0, 4.0), ("Tramonto sul mare", 12.0, 9.0, 3.0), ("Aurora boreale", 21.0, 10.0, 20.0), ("Dune 3", 31.0, 6.0, 2.0)] {
            let Some(fonte) = trova(self, n) else { continue };
            let p = Pezzo { traccia: prima, a: s(a), lungo: s(lungo), da: s(da), fonte, ..Default::default() };
            let v = self.film.metti(p.clone());
            let w = self.film.metti(Pezzo { traccia: suoni[0], lega: v, ..p });
            self.film.cambia::<Pezzo>(v).unwrap().lega = v;
            film.push((v, w));
        }
        for (i, j) in [(0, 1), (2, 3)] {
            let (Some(a), Some(b)) = (film.get(i), film.get(j)) else { continue };
            for (esce, entra) in [(a.0, b.0), (a.1, b.1)] {
                self.film.metti(Passaggio { esce, entra, avanti: s(0.48), dopo: s(0.48), tipo: "dissolvenza".into(), ..Default::default() });
            }
        }
        let su = |m: &mut Moviola, n: &str, dove: &str, a: f64, lungo: f64, da: f64, entra: f64, esce: f64| {
            let Some(fonte) = trova(m, n) else { return };
            let traccia = if dove == "Musica" { suoni[1] } else { m.film.libera(serie, dove, s(a), s(a + lungo), &[]) };
            m.film.metti(Pezzo { traccia, a: s(a), lungo: s(lungo), da: s(da), fonte, entra: s(entra), esce: s(esce), ..Default::default() });
        };
        su(self, "Spiaggia 9", "Sopra", 7.0, 3.0, 9.0, 0.0, 0.0);
        su(self, "Gabbiani", "Suono", 4.0, 5.0, 0.0, 0.0, 0.0);
        su(self, "Vento", "Suono", 23.0, 7.0, 1.0, 0.6, 0.6);
        su(self, "Sereno", "Musica", 0.0, 37.0, 0.0, 1.5, 3.0);
        for (testo, a) in [("Vacanze d'estate", 1.52), ("Le luci del nord", 23.52)] {
            let traccia = self.film.libera(serie, "Titoli", s(a), s(a + 4.5), &[]);
            self.film.metti(Pezzo { traccia, a: self.formato().fps.posa(s(a)), lungo: s(4.48), genera: "titolo".into(), testo: testo.into(), dati: "corpo=0.12".into(), entra: s(0.32), esce: s(0.32), ..Default::default() });
        }
        for (nome, a, colore) in [("Entra la musica", 9.0, "glicine"), ("Da rivedere", 21.0, "salvia")] {
            self.film.metti(Segno { su: serie, a: s(a), nome: nome.into(), colore: colore.into(), ..Default::default() });
        }
        let t = self.film.cambia::<Titolo>(TITOLO).unwrap();
        t.nome = "Vacanze".into();
        self.v.ripresa = None;
        self.v.scheda_m = 0;
        self.segna("Il film di prova");
        self.tutto_in_vista();
        self.vai(s(15.2));
        self.rifai = TUTTE;
    }
}
