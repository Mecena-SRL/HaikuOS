//! I programmi di un disegno: quello dei vertici e quello dei pixel dell'app, messi insieme come li vuole il motore 3D ([`Fase`]).
//!
//! La tavola di un disegno, dopo ciò che c'è in quella di un calcolo, dice dove stanno i dati dei vertici: [`FILA`] parole per ogni fila.
use crate::calcolo::{dalla_tavola, Legami, Note, Tavola, TAVOLA};
use crate::modulo::{Errore, Esito};
use crate::programma::{Numero, Programma, Risorsa, Sfuma};
use crate::traduci::{Figura, Memoria, Mondo, Quale};
use crate::{F, U};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::cell::Cell;
use h3d::formati::{Formato, Numeri};
use h3d::programmi::{Fase, Pixel, Tinta, Vertice};
use haiku_gpu::typed::Writer;

/// Di una fila di dati dei vertici: da che byte comincia, quanti sono, quanti da un vertice all'altro.
pub const FILA: u32 = 3;

/// Un dato di un vertice nella memoria dell'app.
#[derive(Clone, Copy, Debug)]
pub struct Attributo {
    pub fila: u32,
    /// Da che byte di ogni vertice.
    pub da: u32,
    pub formato: Formato,
    /// Numeri interi che al programma arrivano come float.
    pub sciolto: bool,
    /// Uno per vertice, o uno ogni tante istanze (0 = lo stesso per tutte).
    pub istanze: Option<u32>,
}

/// I numeri che danno o ricevono i due programmi (`BuiltIn`).
const POSTO: u32 = 0;
const GROSSO: u32 = 1;
const TAGLIO: u32 = 3;
const ESCLUSO: u32 = 4;
const PRIMITIVA: u32 = 7;
const NEL_PUNTO: u32 = 16;
const PROFONDITA: u32 = 22;
const CAMPIONI: u32 = 20;
/// Modo di un programma: la profondità si prova prima di eseguirlo.
const PRESTO: u32 = 9;

/// Un numero che passa dai vertici ai pixel: uno di quelli qui sopra col suo pezzo, o il suo posto.
type Chi = (Option<(u32, u32)>, u32);

pub struct Disegno<'p> {
    vertici: &'p Programma<'p>,
    pixel: Option<&'p Programma<'p>>,
    legami: &'p Legami,
    note: &'p Note,
    /// Per `Location`.
    attributi: &'p BTreeMap<u32, Attributo>,
    /// Immagini su cui si disegna.
    uscite: u32,
    passano: Vec<Chi>,
    /// [`Fase`] non può dire di no: ciò che va storto resta qui.
    errore: Cell<Option<Errore>>,
}
impl<'p> Disegno<'p> {
    /// Se si disegnano `punti`, quanto è grosso ognuno è l'ultimo dei valori: chi non lo dice dà zero.
    pub fn nuovo(vertici: &'p Programma<'p>, pixel: Option<&'p Programma<'p>>, legami: &'p Legami, note: &'p Note, attributi: &'p BTreeMap<u32, Attributo>, uscite: u32, punti: bool) -> Disegno<'p> {
        let chi = |n: Numero| (n.interno, n.posto);
        // Ciò che i pixel leggono dei vertici, e le distanze da chi taglia: quelle si guardano sempre.
        let letti = pixel.iter().flat_map(|p| p.entrano()).map(chi).filter(|c| matches!(c.0, None | Some((TAGLIO | ESCLUSO | PRIMITIVA, _))));
        let mut passano: Vec<Chi> = letti.chain(vertici.escono().map(chi).filter(|c| matches!(c.0, Some((TAGLIO | ESCLUSO, _))))).collect();
        passano.sort_unstable();
        passano.dedup();
        passano.extend(punti.then_some((Some((GROSSO, 0)), 0)));
        Disegno { vertici, pixel, legami, note, attributi, uscite, passano, errore: Cell::new(None) }
    }
    /// Il programma dei pixel dà un colore a quell'immagine?
    pub fn colora(&self, quale: u32) -> bool {
        self.pixel.is_some_and(|p| p.escono().any(|n| n.interno.is_none() && n.posto / 4 == quale))
    }
    /// Da guardare dopo aver scritto i programmi.
    pub fn fatto(&self) -> Esito<()> {
        self.errore.get().map_or(Ok(()), Err)
    }
    fn taglia(&self) -> bool {
        self.passano.iter().any(|c| matches!(c.0, Some((TAGLIO | ESCLUSO, _))))
    }
}

impl Fase for Disegno<'_> {
    fn valori(&self) -> u32 {
        self.passano.len() as u32
    }
    fn vertice<'a>(&self, v: &Vertice<'a>) -> ([F<'a>; 4], Vec<F<'a>>) {
        let tavola = Tavola { ferma: v.mem, viva: v.viva, da: v.costanti, legami: self.legami, note: self.note };
        let esce = self.vertici.scrivi(v.g, &Vertici { v, attributi: self.attributi, tavola }).map_or_else(
            |e| {
                self.errore.set(Some(e));
                Vec::new()
            },
            |e| e.0,
        );
        let valore = |c: Chi| match self.vertici.escono().zip(&esce).find(|(n, _)| (n.interno, n.posto) == c) {
            Some((_, v)) => v.bits(),
            None if c.0 == Some((PRIMITIVA, 0)) => v.triangolo.bits(),
            None => v.g.k(0.0),
        };
        ([0, 1, 2, 3].map(|k| valore((Some((POSTO, k)), 0))), self.passano.iter().map(|c| valore(*c)).collect())
    }
    fn colore<'a>(&self, p: &Pixel<'a>) -> Tinta<'a> {
        let g = p.g;
        if !self.presto() {
            self.copre(p);
        }
        let Some(programma) = self.pixel else { return Tinta::default() };
        let tavola = Tavola { ferma: p.mem, viva: p.viva, da: p.costanti, legami: self.legami, note: self.note };
        let (esce, butta) = programma.scrivi(g, &Pixels { p, passano: &self.passano, tavola }).unwrap_or_else(|e| {
            self.errore.set(Some(e));
            (Vec::new(), g.k(0))
        });
        let valore = |c: Chi| programma.escono().zip(&esce).find(|(n, _)| (n.interno, n.posto) == c).map(|(_, v)| *v);
        let fuori = valore((Some((CAMPIONI, 0)), 0)).map(|m| (m & 1).eq(0));
        let scarta = [programma.butta().then(|| butta.ne(0)), fuori].into_iter().flatten().reduce(|a, b| a | b);
        let fondo = valore((Some((PROFONDITA, 0)), 0)).filter(|_| self.tardi()).map(|v| v.bits());
        let colori = (0..self.uscite).map(|k| [0, 1, 2, 3].map(|c| valore((None, 4 * k + c)).map_or(g.k(0.0), |v| v.bits()))).collect();
        Tinta { colori, scarta, fondo }
    }
    /// Le distanze da chi taglia.
    fn copre(&self, p: &Pixel) {
        for (i, c) in (0..).zip(&self.passano) {
            match c.0 {
                Some((TAGLIO, _)) => p.g.next_if(p.valore(i, p.qui).lt(0.0)),
                Some((ESCLUSO, _)) => p.g.next_if([0, 1, 2].map(|k| p.angolo(i, k).bits::<f32>().lt(0.0)).into_iter().reduce(|a, b| a & b).unwrap()),
                _ => {}
            }
        }
    }
    fn presto(&self) -> bool {
        self.pixel.is_some_and(|p| p.modo(PRESTO))
    }
    fn scrive(&self) -> bool {
        self.pixel.is_some_and(|p| p.scrive())
    }
    /// Anche chi scrive in memoria va eseguito per ogni triangolo, uno dopo l'altro.
    fn scarta(&self) -> bool {
        self.taglia() || self.scrive() || self.pixel.is_some_and(|p| p.butta() || p.escono().any(|n| n.interno == Some((CAMPIONI, 0))))
    }
    fn tardi(&self) -> bool {
        !self.presto() && (self.scrive() || self.pixel.is_some_and(|p| p.escono().any(|n| n.interno == Some((PROFONDITA, 0)))))
    }
}

struct Vertici<'a, 'l> {
    v: &'l Vertice<'a>,
    attributi: &'l BTreeMap<u32, Attributo>,
    tavola: Tavola<'a, 'l>,
}
impl<'a> Vertici<'a, '_> {
    fn attributo(&self, g: &'a Writer, a: &Attributo, pezzo: usize) -> U<'a> {
        let (v, f) = (self.v, &a.formato);
        let [da, lunga, passo] = [0, 1, 2].map(|k| v.mem.at(v.costanti + (TAVOLA + FILA * a.fila + k)));
        let quale = match a.istanze {
            None => v.indice,
            Some(0) => v.prima,
            Some(1) => v.istanza,
            Some(n) => v.prima + (v.istanza - v.prima) / n,
        };
        let dentro = quale * passo + a.da;
        let (byte, bit) = (da + dentro, f.canali.map(|c| (c.0 + c.1) as u32).into_iter().max().unwrap());
        // Un dato sta a un multiplo dei suoi pezzi: solo quelli da uno o due byte possono cominciare a metà di una parola.
        let intero = bit % 32 == 0 && f.canali.iter().any(|c| c.1 % 8 != 0 || c.1 == 32);
        let parole: Vec<U<'a>> = (0..f.parole())
            .map(|k| {
                let p = (byte >> 2) + k;
                if intero {
                    return v.mem.at(p);
                }
                let resto = (byte & 3) << 3;
                v.mem.at(p) >> resto | v.mem.at(p + 1) << 1 << (resto ^ 31)
            })
            .collect();
        let n = f.leggi(g, &parole)[pezzo];
        let n = match f.numeri {
            Numeri::Uint if a.sciolto => n.f().bits(),
            Numeri::Sint if a.sciolto => n.bits::<i32>().f().bits(),
            _ => n,
        };
        if self.tavola.legami.robusta { (dentro + bit.div_ceil(8)).le(lunga).sel(n, 0u32) } else { n }
    }
}
impl<'a> Mondo<'a> for Vertici<'a, '_> {
    fn entra(&self, g: &'a Writer, n: &Numero, _: usize) -> Esito<U<'a>> {
        let v = self.v;
        Ok(match n.interno.map(|q| q.0) {
            None => self.attributi.get(&(n.posto / 4)).map_or(g.k(0), |a| self.attributo(g, a, n.posto as usize % 4)),
            Some(42) => v.indice,
            Some(43) => v.istanza,
            Some(4424) => v.primo,
            Some(4425) => v.prima,
            Some(4426) => v.numero,
            // La vista.
            Some(4440) => g.k(0),
            Some(q) => return Err(Errore::Manca("un numero che entra in un vertice", q)),
        })
    }
    fn accanto(&self, g: &'a Writer) -> [F<'a>; 2] {
        [g.k(0.0); 2]
    }
    dalla_tavola!();
}

struct Pixels<'a, 'l> {
    p: &'l Pixel<'a>,
    passano: &'l [Chi],
    tavola: Tavola<'a, 'l>,
}
impl<'a> Mondo<'a> for Pixels<'a, '_> {
    fn entra(&self, g: &'a Writer, n: &Numero, punto: usize) -> Esito<U<'a>> {
        let p = self.p;
        let sposta = [1, 2].map(|asse| (asse == punto).then(|| p.verso()[asse - 1]));
        let [dx, dy] = sposta;
        if let Some(i) = self.passano.iter().position(|c| *c == (n.interno, n.posto)) {
            let i = i as u32;
            return Ok(match n.sfuma {
                _ if n.interno == Some((PRIMITIVA, 0)) => p.angolo(i, 0),
                Sfuma::Piatto => p.angolo(i, 0),
                Sfuma::Liscio => p.valore(i, p.punto(dx, dy)).bits(),
                Sfuma::Dritto => p.valore(i, p.dritto(dx, dy)).bits(),
            });
        }
        let (quale, k) = n.interno.ok_or(Errore::Rotto("un numero che nessun vertice dà"))?;
        let centro = |v: U<'a>, d: Option<F<'a>>| d.map_or(v.f() + 0.5, |d| v.f() + 0.5 + d);
        Ok(match (quale, k) {
            (15, 0) => centro(p.x, dx).bits(),
            (15, 1) => centro(p.y, dy).bits(),
            (15, 2) => p.fondo(dx, dy).bits(),
            (15, _) => p.punto(dx, dy).q.bits(),
            (NEL_PUNTO, _) => p.punto(dx, dy).nel_punto()[k as usize & 1].bits(),
            (17, _) => p.davanti.mask(),
            // Un campione solo, nel mezzo.
            (18, _) => g.k(0),
            (19, _) => g.k(0.5f32).bits(),
            (CAMPIONI, _) => g.k((k == 0) as u32),
            // Strato, finestra, pixel di aiuto, vista.
            (9 | 10 | 23 | 4440, _) => g.k(0),
            _ => return Err(Errore::Manca("un numero che entra in un pixel", quale)),
        })
    }
    fn accanto(&self, _: &'a Writer) -> [F<'a>; 2] {
        self.p.verso()
    }
    dalla_tavola!();
}
