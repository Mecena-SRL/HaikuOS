//! La scrivania dipinta da una scheda video (docs/disegno.md). All'avvio ogni scheda fa una gara col processore sullo stesso
//! foglio: resta la più svelta fra quelle che danno gli stessi pixel. Poi a ogni fotogramma dipinge chi ci mette meno: il
//! processore dove cambia poco, la scheda dove cambia molto. I pixel stanno sempre nel buffer di lavoro (`fb::BACK`).
use alloc::{format, vec::Vec};

use haiku_gpu::conform;
use haiku_gpu::hal::{Error, Gpu, Mem, Part, Point};
use hdraw::geom::Rect;
use hdraw::{Costo, Lista, Scheda};

use crate::{fb, gpus, timer};

struct Pittore {
    scheda: Scheda,
    /// Il suo posto fra le schede, e il nome.
    k: usize,
    nome: &'static str,
    /// Quanto costa dipingere al processore e a lei.
    costi: [Costo; 2],
    /// Il buffer di lavoro come lo vede lei.
    uscita: Option<Mem>,
    /// Quanti fotogrammi ha dipinto.
    fatti: u32,
}

fn pittore() -> &'static mut Option<Pittore> {
    static mut CHI: Option<Pittore> = None;
    // SAFETY: si dipinge solo dal ciclo principale, sul core di avvio.
    unsafe { &mut *core::ptr::addr_of_mut!(CHI) }
}

fn aspetta(gpu: &mut dyn Gpu, p: Point) -> Result<(), Error> {
    conform::wait(gpu, &gpus::LINES, p, &timer::now_us)
}

/// Quanti fotogrammi ha dipinto finora la scheda.
pub fn fatti() -> u32 {
    pittore().as_ref().map_or(0, |p| p.fatti)
}

/// La gara: ritorna chi chiamare per dipingere, se almeno una scheda è più svelta del processore.
pub fn scegli() -> Option<haiku_desk::desk::Pittore> {
    for (k, nome) in gpus::painters() {
        let prova = |g: &mut dyn Gpu| -> Result<_, Error> {
            let mut s = Scheda::nuova(g, Point { line: gpus::PAINT, value: gpus::LINES.next(gpus::PAINT).value - 1 })?;
            match s.gara(g, &aspetta, hvideo::team(), &timer::now_ns) {
                Ok(Some(c)) => return Ok(Some((s, c))),
                r => {
                    s.libera(g);
                    r.map(|_| None)
                }
            }
        };
        match gpus::on(k, prova) {
            Ok(Some((scheda, costi))) => {
                // Da quante tessere conviene lei; nessuno schermo ne ha più di 4096.
                let da = (1..4096).find(|&n| costi[1].di(n) < costi[0].di(n));
                let us = costi.map(|c| [4, 64].map(|n| c.di(n) / 1000));
                let esito = da.map_or("dipinge sempre il processore".into(), |n| format!("dipinge da {n} tessere in su"));
                kprintln!(&format!("[gpu] scrivania, {nome}: stessi pixel, 4 tessere in {} us e 64 in {}, processore {} e {}: {esito}", us[1][0], us[1][1], us[0][0], us[0][1]));
                let costo = |c: &[Costo; 2]| c[1].di(256);
                let nuovo = Pittore { scheda, k, nome, costi, uscita: None, fatti: 0 };
                let resta = da.is_some() && pittore().as_ref().is_none_or(|p| costo(&costi) < costo(&p.costi));
                let via = if resta { pittore().replace(nuovo) } else { Some(nuovo) };
                via.into_iter().for_each(lascia);
            }
            Ok(None) => kprintln!(&format!("[gpu] scrivania, {nome}: pixel DIVERSI, dipinge il processore")),
            Err(e) => kprintln!(&format!("[gpu] scrivania, {nome}: errore {e:?}, dipinge il processore")),
        }
    }
    pittore().is_some().then_some(dipingi)
}

fn lascia(p: Pittore) {
    gpus::on(p.k, |g| {
        p.uscita.map(|m| g.free(m));
        p.scheda.libera(g);
    });
}

/// `haiku_desk::desk::Pittore`: niente se questa volta conviene il processore.
fn dipingi(l: &mut Lista, px: &mut [u32], passo: usize) -> Option<Vec<Rect>> {
    let p = pittore().as_mut()?;
    let [cpu, lei] = l.quante(&p.scheda);
    if px.as_ptr() as usize != fb::BACK || passo != l.misure().0 as usize || p.costi[1].di(lei) >= p.costi[0].di(cpu) {
        return None;
    }
    let mut zone = None;
    let r = gpus::on(p.k, |g| {
        let uscita = match p.uscita {
            Some(m) => m,
            // SAFETY: il buffer di lavoro esiste per tutta la vita del kernel.
            None => *p.uscita.insert(unsafe { g.import(&[Part { addr: fb::BACK, len: 4 * px.len() }]) }?),
        };
        zone = Some(l.dipingi_su(&mut p.scheda, g, &aspetta, Some(uscita))?);
        p.fatti += 1;
        p.scheda.consegna(g, &aspetta, l)
    });
    if let Err(e) = r {
        // Se era già partita, i pixel di questo fotogramma mancano: li mette il processore al prossimo.
        kprintln!(&format!("[gpu] scrivania, {}: errore {e:?}, da ora dipinge il processore", p.nome));
        l.dimentica();
        pittore().take().into_iter().for_each(lascia);
    }
    zone
}
