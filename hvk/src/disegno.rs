//! I programmi di un disegno: quello dei vertici, quello che ne crea altri e quello dei pixel dell'app, messi insieme come li vuole il
//! motore 3D ([`Fase`]).
//!
//! La tavola di un disegno, dopo ciò che c'è in quella di un calcolo, dice dove stanno i dati dei vertici: [`FILA`] parole per ogni fila.
use crate::calcolo::{dalla_tavola, Legami, Note, Tavola, TAVOLA};
use crate::modulo::{Errore, Esito};
use crate::programma::{Numero, Programma, Punto, Risorsa, Sfuma};
use crate::traduci::{Dove, Figura, Memoria, Mondo, Quale};
use crate::{B, F, U};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::cell::Cell;
use h3d::formati::{Formato, Numeri};
use h3d::programmi::{Fase, Fuori, Geometria, Pixel, Salvati, Tinta, Vertice};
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
const GIRO: u32 = 8;
const STRATO: u32 = 9;
const RIQUADRO: u32 = 10;
const NEL_PUNTO: u32 = 16;
const CAMPIONE: u32 = 18;
const POSTO_CAMPIONE: u32 = 19;
const CAMPIONI: u32 = 20;
const PROFONDITA: u32 = 22;
/// Modo di un programma: la profondità si prova prima di eseguirlo.
const PRESTO: u32 = 9;

/// Un numero che passa dai vertici ai pixel: uno di quelli qui sopra col suo pezzo, o il suo posto.
type Chi = (Option<(u32, u32)>, u32);

pub struct Disegno<'p> {
    vertici: &'p Programma<'p>,
    geometria: Option<(&'p Programma<'p>, Geometria)>,
    pixel: Option<&'p Programma<'p>>,
    legami: &'p Legami,
    note: &'p Note,
    /// Per `Location`.
    attributi: &'p BTreeMap<u32, Attributo>,
    /// Immagini su cui si disegna.
    uscite: u32,
    /// La profondità arriva da −w a w, come in OpenGL: il motore la vuole da 0 a w.
    pub simmetrica: bool,
    passano: Vec<Chi>,
    /// [`Fase`] non può dire di no: ciò che va storto resta qui.
    errore: Cell<Option<Errore>>,
}
impl<'p> Disegno<'p> {
    /// Se si disegnano `punti`, quanto è grosso ognuno è l'ultimo dei valori: chi non lo dice dà zero.
    pub fn nuovo(vertici: &'p Programma<'p>, geometria: Option<(&'p Programma<'p>, Geometria)>, pixel: Option<&'p Programma<'p>>, legami: &'p Legami, note: &'p Note, attributi: &'p BTreeMap<u32, Attributo>, uscite: u32, punti: bool) -> Disegno<'p> {
        let (ultimo, disegna) = geometria.map_or((vertici, 0), |(p, e)| (p, e.disegna));
        let chi = |n: Numero| (n.interno, n.posto);
        // Ciò che i pixel leggono dei vertici. Le distanze da chi taglia, e dove va la figura, si guardano sempre.
        let letti = pixel.iter().flat_map(|p| p.entrano()).map(chi).filter(|c| matches!(c.0, None | Some((TAGLIO | ESCLUSO | PRIMITIVA, _))));
        let sempre = ultimo.escono().filter(|n| n.fila == disegna).map(chi).filter(|c| matches!(c.0, Some((TAGLIO | ESCLUSO | STRATO | RIQUADRO, _))));
        let mut passano: Vec<Chi> = letti.chain(sempre).collect();
        passano.sort_unstable();
        passano.dedup();
        passano.extend(punti.then_some((Some((GROSSO, 0)), 0)));
        Disegno { vertici, geometria, pixel, legami, note, attributi, uscite, simmetrica: false, passano, errore: Cell::new(None) }
    }
    /// Il programma dei pixel dà un colore a quell'immagine?
    pub fn colora(&self, quale: u32) -> bool {
        self.pixel.is_some_and(|p| p.escono().any(|n| (n.interno, n.fila, n.posto / 4) == (None, 0, quale)))
    }
    /// Da guardare dopo aver scritto i programmi.
    pub fn fatto(&self) -> Esito<()> {
        self.errore.get().map_or(Ok(()), Err)
    }
    fn dice(&self, quale: u32) -> bool {
        self.pixel.is_some_and(|p| p.escono().any(|n| n.interno == Some((quale, 0))))
    }
    /// Chi dà i vertici da disegnare.
    fn ultimo(&self) -> &'p Programma<'p> {
        self.geometria.map_or(self.vertici, |g| g.0)
    }
    fn tavola<'a>(&self, v: &Vertice<'a>) -> Tavola<'a, 'p> {
        Tavola { ferma: v.mem, viva: v.viva, da: v.costanti, legami: self.legami, note: self.note }
    }
    /// Ciò che esce da un programma, se non va storto niente.
    fn esce<'a>(&self, p: &Programma, g: &'a Writer, mondo: &dyn Mondo<'a>) -> (Vec<U<'a>>, U<'a>) {
        p.scrivi(g, mondo).unwrap_or_else(|e| {
            self.errore.set(Some(e));
            (Vec::new(), g.k(0))
        })
    }
    /// Un vertice come lo vuole il motore, da ciò che dà [`ultimo`](Disegno::ultimo) e dal numero della figura.
    fn vertice_di<'a>(&self, g: &'a Writer, esce: &[U<'a>], figura: U<'a>) -> ([F<'a>; 4], Vec<F<'a>>) {
        let disegna = self.geometria.map_or(0, |g| g.1.disegna);
        let valore = |c: Chi| match self.ultimo().escono().zip(esce).find(|(n, _)| (n.interno, n.posto, n.fila) == (c.0, c.1, disegna)) {
            Some((_, v)) => v.bits(),
            None if c.0 == Some((PRIMITIVA, 0)) => figura.bits(),
            None => g.k(0.0),
        };
        let mut posto = [0, 1, 2, 3].map(|k| valore((Some((POSTO, k)), 0)));
        if self.simmetrica {
            posto[2] = (posto[2] + posto[3]) * 0.5;
        }
        let salvati = self.ultimo().salvati().0.into_iter().map(|k| k.and_then(|k| esce.get(k)).map_or(g.k(0.0), |v| v.bits()));
        (posto, self.passano.iter().map(|c| valore(*c)).chain(salvati).collect())
    }
}

impl Fase for Disegno<'_> {
    fn valori(&self) -> u32 {
        self.passano.len() as u32
    }
    fn vertice<'a>(&self, v: &Vertice<'a>) -> ([F<'a>; 4], Vec<F<'a>>) {
        let esce = self.esce(self.vertici, v.g, &Vertici { v, attributi: self.attributi, tavola: self.tavola(v) }).0;
        self.vertice_di(v.g, &esce, v.figura)
    }
    fn sceglie(&self) -> [Option<u32>; 2] {
        [STRATO, RIQUADRO].map(|q| self.passano.iter().position(|c| c.0 == Some((q, 0))).map(|k| k as u32))
    }
    fn geometria(&self) -> Option<Geometria> {
        self.geometria.map(|g| g.1)
    }
    fn crea<'a>(&self, v: &[Vertice<'a>], fuori: &[Fuori<'a>]) {
        let (Some((programma, e)), g) = (self.geometria, v[0].g) else { return };
        let vertici: Vec<_> = v.iter().map(|v| self.esce(self.vertici, g, &Vertici { v, attributi: self.attributi, tavola: self.tavola(v) }).0).collect();
        let gira = |giro| _ = self.esce(programma, g, &Figure { disegno: self, vertici: &vertici, figura: v[0].figura, giro, fuori, tavola: self.tavola(&v[0]) });
        if e.giri == 1 {
            return gira(g.k(0));
        }
        g.each(e.giri, |k| {
            gira(k);
            fuori.iter().for_each(|f| f.finisci());
        });
    }
    fn salvati(&self) -> Salvati {
        self.ultimo().salvati().1
    }
    fn colore<'a>(&self, p: &Pixel<'a>) -> Tinta<'a> {
        let g = p.g;
        let Some(programma) = self.pixel else { return Tinta::default() };
        let tavola = Tavola { ferma: p.mem, viva: p.viva, da: p.costanti, legami: self.legami, note: self.note };
        let (esce, butta) = self.esce(programma, g, &Pixels { p, passano: &self.passano, tavola });
        let valore = |interno, posto, fila| programma.escono().zip(&esce).find(|(n, _)| (n.interno, n.posto, n.fila) == (interno, posto, fila)).map(|(_, v)| *v);
        let (maschera, scarta) = (valore(Some((CAMPIONI, 0)), 0, 0), programma.butta().then(|| butta.ne(0)));
        let fondo = valore(Some((PROFONDITA, 0)), 0, 0).filter(|_| self.tardi()).map(|v| v.bits());
        let colore = |k: u32, fila| [0, 1, 2, 3].map(|c| valore(None, 4 * k + c, fila).map_or(g.k(0.0), |v| v.bits()));
        Tinta { colori: (0..self.uscite).map(|k| colore(k, 0)).collect(), secondo: Some(colore(0, 1)), scarta, maschera, fondo }
    }
    // Per la regola basta che lo dichiari.
    fn campione(&self) -> bool {
        self.pixel.is_some_and(|p| p.dichiara().any(|n| n.punto == Punto::Campione || matches!(n.interno, Some((CAMPIONE | POSTO_CAMPIONE, _)))))
    }
    /// Le distanze da chi taglia.
    fn taglia<'a>(&self, p: &Pixel<'a>) -> Option<B<'a>> {
        let tagliato = |(i, c): (u32, &Chi)| match c.0 {
            Some((TAGLIO, _)) => Some(p.sotto_zero(i)),
            Some((ESCLUSO, _)) => [0, 1, 2].map(|k| p.angolo(i, k).bits::<f32>().lt(0.0)).into_iter().reduce(|a, b| a & b),
            _ => None,
        };
        (0..).zip(&self.passano).filter_map(tagliato).reduce(|a, b| a | b)
    }
    fn presto(&self) -> bool {
        self.pixel.is_some_and(|p| p.modo(PRESTO))
    }
    fn scrive(&self) -> bool {
        self.pixel.is_some_and(|p| p.scrive())
    }
    /// Anche chi scrive in memoria va eseguito per ogni triangolo, uno dopo l'altro.
    fn scarta(&self) -> bool {
        self.passano.iter().any(|c| matches!(c.0, Some((TAGLIO | ESCLUSO, _)))) || self.scrive() || self.pixel.is_some_and(|p| p.butta()) || self.dice(CAMPIONI)
    }
    fn tardi(&self) -> bool {
        !self.presto() && (self.scrive() || self.dice(PROFONDITA))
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
    fn entra(&self, g: &'a Writer, n: &Numero, _: usize, _: Option<Dove<'a>>) -> Esito<U<'a>> {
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

/// Intorno a un programma di geometria: ciò che danno i vertici di una figura, e dove vanno quelli che crea.
struct Figure<'a, 'l> {
    disegno: &'l Disegno<'l>,
    vertici: &'l [Vec<U<'a>>],
    figura: U<'a>,
    giro: U<'a>,
    fuori: &'l [Fuori<'a>],
    tavola: Tavola<'a, 'l>,
}
impl<'a> Mondo<'a> for Figure<'a, '_> {
    fn entra(&self, g: &'a Writer, n: &Numero, _: usize, _: Option<Dove<'a>>) -> Esito<U<'a>> {
        Ok(match n.interno {
            Some((PRIMITIVA, _)) => self.figura,
            Some((GIRO, _)) => self.giro,
            _ => {
                let suo = self.disegno.vertici.escono().position(|v| (v.interno, v.posto) == (n.interno, n.posto));
                suo.and_then(|k| self.vertici.get(n.vertice as usize)?.get(k)).copied().unwrap_or(g.k(0))
            }
        })
    }
    fn accanto(&self, g: &'a Writer) -> [F<'a>; 2] {
        [g.k(0.0); 2]
    }
    fn emette(&self, g: &'a Writer, fila: u32, esce: &[U<'a>]) {
        let (posto, valori) = self.disegno.vertice_di(g, esce, self.figura);
        self.fuori[fila as usize].vertice(posto, valori);
    }
    fn finisce(&self, fila: u32) {
        self.fuori[fila as usize].finisci();
    }
    dalla_tavola!();
}

struct Pixels<'a, 'l> {
    p: &'l Pixel<'a>,
    passano: &'l [Chi],
    tavola: Tavola<'a, 'l>,
}
impl<'a> Mondo<'a> for Pixels<'a, '_> {
    fn entra(&self, g: &'a Writer, n: &Numero, punto: usize, dove: Option<Dove<'a>>) -> Esito<U<'a>> {
        let p = self.p;
        // Quanto è lontano da quello che si colora: il pixel accanto, e un altro posto dentro al pixel.
        let mut sposta = [1, 2].map(|asse| (punto & asse != 0).then(|| p.verso()[asse - 1]));
        let dentro = match dove.or((n.punto == Punto::Coperto).then_some(Dove::Coperto)) {
            Some(Dove::Coperto) => Some(p.coperto()),
            Some(Dove::Campione(s)) => Some(p.campione(s)),
            Some(Dove::Dal(x, y)) => Some([x + 0.5 - p.dentro[0], y + 0.5 - p.dentro[1]]),
            None => None,
        };
        if let Some(d) = dentro {
            (0..2).for_each(|k| sposta[k] = Some(sposta[k].map_or(d[k], |s| s + d[k])));
        }
        let [dx, dy] = sposta;
        if let Some(i) = self.passano.iter().position(|c| *c == (n.interno, n.posto)) {
            let i = i as u32;
            return Ok(match n.sfuma {
                Sfuma::Piatto => p.piatto(i),
                Sfuma::Liscio => p.valore(i, p.punto(dx, dy)).bits(),
                Sfuma::Dritto => p.valore(i, p.dritto(dx, dy)).bits(),
            });
        }
        let (quale, k) = n.interno.ok_or(Errore::Rotto("un numero che nessun vertice dà"))?;
        let qui = |v: U<'a>, dentro: F<'a>, d: Option<F<'a>>| d.map_or(v.f() + dentro, |d| v.f() + dentro + d);
        Ok(match (quale, k) {
            (15, 0) => qui(p.x, p.dentro[0], dx).bits(),
            (15, 1) => qui(p.y, p.dentro[1], dy).bits(),
            (15, 2) => p.fondo(dx, dy).bits(),
            (15, _) => p.punto(dx, dy).q.bits(),
            (NEL_PUNTO, _) => p.nel_punto(dx, dy)[k as usize & 1].bits(),
            (17, _) => p.davanti.mask(),
            (CAMPIONE, _) => p.quale.unwrap_or(g.k(0)),
            (POSTO_CAMPIONE, _) => p.dentro[k as usize & 1].bits(),
            (CAMPIONI, 0) => p.coperti(),
            (CAMPIONI, _) => g.k(0),
            // Se nessuno dice altro. Poi pixel di aiuto, vista.
            (STRATO | RIQUADRO | 23 | 4440, _) => g.k(0),
            _ => return Err(Errore::Manca("un numero che entra in un pixel", quale)),
        })
    }
    fn accanto(&self, _: &'a Writer) -> [F<'a>; 2] {
        self.p.verso()
    }
    dalla_tavola!();
}
