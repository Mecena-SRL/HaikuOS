//! Le finestre nel Monitor attività (docs/monitor.md): una riga `app` e una `uso` a testa, poi il conto del sistema.
use super::*;
use crate::misure::{conto, riga, Conto, Ganci, LUOGHI, MANCA, RICHIESTE, SISTEMA};
use haiku_monitor::foto::{AL_DAVANTI, AL_FERMA, AL_MUTA, AL_RIDOTTA};

impl Win {
    /// Da qui si lavora per questa finestra: il codice dell'app, o chi la tiene se l'app gira altrove.
    pub(super) fn conto(&self) -> Conto {
        let l = match self.app.guscio() {
            Guscio::Dentro => luogo::SUO,
            Guscio::Nativo(_) => luogo::SCRIVANIA,
            Guscio::Di(_) => luogo::GUSCIO,
        };
        conto(self.posto.0, l)
    }
}

impl Desk {
    /// Per chi suona il lettore del sistema: la finestra dell'app che ha avviato il brano.
    pub(super) fn suona_per(&self) -> u8 {
        let sua = |w: &&Win| match (w.app.guscio(), self.media.chi) {
            (Guscio::Nativo(p), Some(chi)) => p == chi,
            (g, None) => !matches!(g, Guscio::Nativo(_)) && w.app.kind() == AppKind::Music,
            _ => false,
        };
        self.wins.iter().find(sua).filter(|_| self.media.track.is_some()).map_or(0, |w| w.posto.0)
    }

    pub(super) fn conti(&self, g: &Ganci, o: &mut String) {
        for (i, w) in self.wins.iter().enumerate() {
            let k = w.app.kind();
            let mut n = [0; 2 * LUOGHI];
            let mut grafica = (g.tempi)(w.posto.0, &mut n);
            let (mut kb, mut fili, mut chiede, mut quote, mut ferma) = (MANCA, MANCA, [MANCA; RICHIESTE.len()], [MANCA; 4], false);
            let nota = match w.app.guscio() {
                Guscio::Dentro => "dentro il sistema".into(),
                Guscio::Nativo(p) => {
                    let i = (g.isolata)(p);
                    ferma = i.is_none();
                    if let Some(i) = i {
                        let mut suoi = [0; 2 * LUOGHI];
                        grafica += (g.tempi)(i.posto, &mut suoi);
                        n.iter_mut().zip(suoi).for_each(|(n, s)| *n += s);
                        (kb, fili, chiede, quote) = (i.kb, i.fili, i.chiede, i.quote);
                    }
                    "guscio nativo".into()
                }
                Guscio::Di(s) => {
                    (kb, fili) = w.app.peso().unwrap_or((MANCA, MANCA));
                    format!("guscio {s}")
                }
            };
            // Due finestre della stessa app si distinguono dal titolo.
            let mut nome = String::from(k.name());
            if self.wins.iter().filter(|x| x.app.kind() == k).count() > 1 {
                nome = nome + " · " + &w.app.title(&self.fs);
            }
            let al = |v: bool, s: u64| if v { s } else { 0 };
            let stato = al(self.top_index() == Some(i), AL_DAVANTI) | al(w.min, AL_RIDOTTA) | al(w.app.attesa(), AL_MUTA) | al(ferma, AL_FERMA);
            let mut v = vec![n[..LUOGHI].iter().sum(), grafica, kb, MANCA, fili, stato, w.id as u64];
            v.extend(chiede.iter().chain(&quote));
            let sigla = format!("w{}", w.id);
            riga(o, "app", &sigla, &nome, &nota, &v);
            riga(o, "uso", &sigla, "", "", &n);
        }
        let mut n = [0; 2 * LUOGHI];
        (g.tempi)(0, &mut n);
        riga(o, "uso", SISTEMA, "", "", &n);
    }
}
