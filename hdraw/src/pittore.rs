//! La scrivania dipinta da una scheda video (docs/disegno.md), dentro il kernel o in un processo: ciò che cambia lo dà [`Schede`].
//! All'inizio ogni scheda fa una gara col processore sullo stesso foglio: resta la più svelta fra quelle che danno gli stessi pixel.
//! Poi a ogni fotogramma dipinge chi ci mette meno: il processore dove cambia poco, la scheda dove cambia molto.
use crate::geom::Rect;
use crate::{Costo, Lista, Scheda};
use alloc::{format, vec::Vec};
use haiku_gpu::hal::{Error, Gpu, Mem, Part, Point};

/// Le schede video come le dà il sistema.
pub trait Schede {
    /// Quelle che possono dipingere: il posto e il nome.
    fn quali(&self) -> Vec<(usize, &'static str)>;
    /// Chiama `f` con la scheda `k` e nessun'altra.
    fn con(&self, k: usize, f: &mut dyn FnMut(&mut dyn Gpu));
    /// Un punto già arrivato, su una linea che resta di chi dipinge.
    fn da(&self) -> Point;
    /// Come [`crate::Aspetta`].
    fn aspetta(&self, gpu: &mut dyn Gpu, p: Point) -> Result<(), Error>;
    /// L'orologio, in nanosecondi.
    fn ora(&self) -> u64;
    /// Una riga nel registro.
    fn scrivi(&self, riga: &str);
}

fn con<R>(s: &dyn Schede, k: usize, f: impl FnOnce(&mut dyn Gpu) -> Result<R, Error>) -> Result<R, Error> {
    let (mut f, mut r) = (Some(f), Err(Error::Lost));
    s.con(k, &mut |g| r = f.take().map_or(Err(Error::Lost), |f| f(g)));
    r
}

/// La scheda che dipinge, coi suoi conti.
pub struct Pittore {
    schede: &'static dyn Schede,
    /// Dove dipinge il processore, e la stessa memoria vista da lei.
    tela: Part,
    uscita: Option<Mem>,
    /// `None` dopo un errore: dipinge il processore.
    scheda: Option<Scheda>,
    k: usize,
    nome: &'static str,
    /// Quanto costa dipingere al processore e a lei.
    costi: [Costo; 2],
    fatti: u32,
}

impl Pittore {
    /// La gara: chi dipinge, se almeno una scheda è più svelta del processore.
    ///
    /// # Safety
    /// `tela` è la memoria in cui si dipingerà: esiste finché c'è il pittore, e le schede la possono scrivere.
    pub unsafe fn scegli(schede: &'static dyn Schede, tela: Part) -> Option<Pittore> {
        let mut meglio: Option<Pittore> = None;
        for (k, nome) in schede.quali() {
            let prova = con(schede, k, |g| {
                let mut s = Scheda::nuova(g, schede.da())?;
                match s.gara(g, &|g, p| schede.aspetta(g, p), hvideo::team(), &|| schede.ora()) {
                    Ok(Some(c)) => Ok(Some((s, c))),
                    r => {
                        s.libera(g);
                        r.map(|_| None)
                    }
                }
            });
            let esito = match prova {
                Ok(Some((scheda, costi))) => {
                    // Da quante tessere conviene lei; nessuno schermo ne ha più di 4096. Se una tessera le costa di più, mai.
                    let da = (1..4096).find(|&n| costi[1].tessera <= costi[0].tessera && costi[1].di(n) < costi[0].di(n));
                    let us = costi.map(|c| [4, 64].map(|n| c.di(n) / 1000));
                    let nuovo = Pittore { schede, tela, uscita: None, scheda: Some(scheda), k, nome, costi, fatti: 0 };
                    let resta = da.is_some() && meglio.as_ref().is_none_or(|p| costi[1].di(256) < p.costi[1].di(256));
                    let via = if resta { meglio.replace(nuovo) } else { Some(nuovo) };
                    via.into_iter().for_each(|mut p| p.lascia());
                    let chi = da.map_or("dipinge sempre il processore".into(), |n| format!("dipinge da {n} tessere in su"));
                    format!("stessi pixel, 4 tessere in {} us e 64 in {}, processore {} e {}: {chi}", us[1][0], us[1][1], us[0][0], us[0][1])
                }
                Ok(None) => "pixel DIVERSI, dipinge il processore".into(),
                Err(e) => format!("errore {e:?}, dipinge il processore"),
            };
            schede.scrivi(&format!("[gpu] scrivania, {nome}: {esito}"));
        }
        meglio
    }

    fn lascia(&mut self) {
        let (s, m) = (self.scheda.take(), self.uscita.take());
        _ = con(self.schede, self.k, |g| {
            m.map(|m| g.free(m));
            s.into_iter().for_each(|s| s.libera(g));
            Ok(())
        });
    }

    /// Quanti fotogrammi ha dipinto la scheda.
    pub fn fatti(&self) -> u32 {
        self.fatti
    }

    /// Come [`Lista::dipingi`]. `None`: questa volta tocca al processore, perché gli conviene o perché `px` non è la tela.
    pub fn dipingi(&mut self, l: &mut Lista, px: &mut [u32], passo: usize) -> Option<Vec<Rect>> {
        let (schede, tela, s) = (self.schede, self.tela, self.scheda.as_mut()?);
        let [cpu, lei] = l.quante(s);
        if px.as_ptr() as usize != tela.addr || 4 * px.len() > tela.len || passo != l.misure().0 as usize || self.costi[1].di(lei) >= self.costi[0].di(cpu) {
            return None;
        }
        let (mut zone, uscita) = (None, &mut self.uscita);
        let r = con(schede, self.k, |g| {
            let m = match *uscita {
                Some(m) => m,
                // SAFETY: lo promette chi chiama `scegli`.
                None => *uscita.insert(unsafe { g.import(&[tela]) }?),
            };
            let aspetta = |g: &mut dyn Gpu, p| schede.aspetta(g, p);
            zone = Some(l.dipingi_su(s, g, &aspetta, Some(m))?);
            s.consegna(g, &aspetta, l)
        });
        self.fatti += zone.is_some() as u32;
        if let Err(e) = r {
            // Se era già partita, i pixel di questo fotogramma mancano: li mette il processore al prossimo.
            schede.scrivi(&format!("[gpu] scrivania, {}: errore {e:?}, da ora dipinge il processore", self.nome));
            l.dimentica();
            self.lascia();
        }
        zone
    }
}
