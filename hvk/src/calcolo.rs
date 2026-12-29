//! I programmi di calcolo, e la tavola: le parole che dicono a un programma dove sono le sue risorse.
//!
//! Tutta la memoria dell'app è un buffer solo. La tavola di un lancio o di un disegno sta lì dentro, scritta dal processore: dove comincia
//! ogni gruppo di descrittori, quanto si spostano quelli mobili, le costanti. Un descrittore è di [`DESCRITTORE`] parole.
use crate::modulo::{Errore, Esito, Tipo};
use crate::programma::{Numero, Programma, Risorsa};
use crate::traduci::{Dove, Figura, Memoria, Mondo, Quale};
use crate::{F, U};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;
use core::cell::RefCell;
use haiku_gpu::typed::{Buf, Shader, Writer};

/// Gruppi di descrittori, e descrittori che si spostano a ogni lancio.
pub const GRUPPI: u32 = 8;
pub const MOBILI: u32 = 16;
/// Byte di costanti: i 128 che Vulkan vuole almeno, per due.
pub const COSTANTI: u32 = 256;
/// Parole della tavola: i gruppi (da che parola), gli spostamenti (byte), le costanti, uno zero e un pozzo per chi va fuori posto.
pub const TAVOLA: u32 = GRUPPI + MOBILI + COSTANTI / 4 + 2;
/// Parole di un descrittore. Quello di un buffer: da che byte comincia, quanti sono. Quello di un'immagine: da che parola comincia chi la
/// descrive, e due dopo da che parola comincia chi dice come leggerla.
pub const DESCRITTORE: u32 = 4;

#[derive(Clone, Debug, Default)]
pub struct Legami {
    /// Dove sta ogni descrittore: per gruppo e legame, da che parola del gruppo comincia, e quale spostamento gli si somma.
    pub posti: BTreeMap<(u32, u32), (u32, Option<u32>)>,
    /// Chi legge oltre la fine di una memoria trova zero, e chi ci scrive non scrive.
    pub robusta: bool,
}

/// Descrittori di fila da cui un programma arriva alla memoria dell'app: di che gruppo, da che sua parola, quanti.
#[derive(Clone, Copy, Debug)]
pub struct Guardati {
    pub gruppo: u32,
    pub da: u32,
    pub quanti: u32,
    /// Quale spostamento si somma al primo.
    pub mobile: Option<u32>,
    pub immagini: bool,
}
impl Legami {
    /// Tutto ciò che un programma nomina. Niente, se non si può sapere quanto è lunga una fila.
    pub fn guardati(&self, p: &Programma) -> Option<Vec<Guardati>> {
        let mut v = Vec::new();
        for r in p.risorse() {
            let immagini = match p.m.tipo(r.tipo).ok()? {
                Tipo::Lettore => continue,
                t => matches!(t, Tipo::Immagine(_) | Tipo::Letta(_)),
            };
            let (da, mobile) = *self.posti.get(&(r.gruppo, r.legame))?;
            v.push(Guardati { gruppo: r.gruppo, da, quanti: r.quante, mobile: mobile.map(|m| GRUPPI + m), immagini });
        }
        v.iter().all(|g| g.gruppo < GRUPPI && g.quanti > 0).then_some(v)
    }
}

/// Com'è fatta un'immagine e come la si legge sta in memoria: un programma che non lo sa deve guardare ogni volta, e prepararsi a tutto.
/// Di quelle che nomina una per una, chi disegna può dirglielo prima.
#[derive(Default)]
pub struct Note {
    /// Quali servono: il gruppo, e la parola del gruppo dove c'è il posto dell'immagine (la prima di un descrittore) o di chi dice come
    /// leggerla (la terza).
    pub servono: RefCell<BTreeSet<(u32, u32)>>,
    /// Quelle che si sanno: [`h3d::immagini::come`] o [`h3d::immagini::Lettura::stato`].
    pub valori: BTreeMap<(u32, u32), u32>,
}

/// La tavola vista da un programma.
pub(crate) struct Tavola<'a, 'l> {
    pub ferma: Buf<'a>,
    pub viva: Buf<'a>,
    pub da: U<'a>,
    pub legami: &'l Legami,
    pub note: &'l Note,
}
impl<'a> Tavola<'a, '_> {
    /// Da che parola del suo gruppo comincia un descrittore senza contare ciò che si sa solo mentre gira, da che parola della memoria,
    /// e quale spostamento gli si somma: ogni elemento di una fila ha il suo.
    fn descrittore(&self, r: &Risorsa, quale: Quale<'a>) -> Esito<(u32, U<'a>, Option<u32>)> {
        let (primo, mobile) = *self.legami.posti.get(&(r.gruppo, r.legame)).filter(|_| r.gruppo < GRUPPI).ok_or(Errore::Rotto("risorsa non legata"))?;
        let primo = primo + quale.fisso * DESCRITTORE;
        let d = self.ferma.at(self.da + r.gruppo) + primo;
        Ok((primo, quale.mobile.map_or(d, |q| d + q * DESCRITTORE), mobile.map(|m| GRUPPI + m + quale.fisso)))
    }
    pub fn memoria(&self, r: &Risorsa, quale: Quale<'a>) -> Esito<Memoria<'a>> {
        let (_, d, mobile) = self.descrittore(r, quale)?;
        let sposta = mobile.map(|m| self.ferma.at(quale.mobile.map_or(self.da, |q| self.da + q) + m));
        let da = self.ferma.at(d);
        Ok(Memoria { ferma: self.ferma, viva: self.viva, da: sposta.map_or(da, |s| da + s), lunga: self.ferma.at(d + 1) })
    }
    /// Un'immagine (`pezzo` 0) o come leggerla (2).
    pub fn figura(&self, r: &Risorsa, quale: Quale<'a>, pezzo: u32) -> Esito<Figura<'a>> {
        let (primo, d, _) = self.descrittore(r, quale)?;
        let nota = quale.mobile.is_none().then_some((r.gruppo, primo + pezzo)).and_then(|chi| {
            self.note.servono.borrow_mut().insert(chi);
            self.note.valori.get(&chi).copied()
        });
        Ok(Figura { ferma: self.ferma, viva: self.viva, posto: self.ferma.at(d + pezzo), nota })
    }
    pub fn zero(&self) -> Option<U<'a>> {
        self.legami.robusta.then(|| (self.da + (TAVOLA - 2)) << 2)
    }
    pub fn costanti(&self, g: &'a Writer) -> Memoria<'a> {
        Memoria { ferma: self.ferma, viva: self.viva, da: (self.da + (GRUPPI + MOBILI)) << 2, lunga: g.k(COSTANTI) }
    }
}

/// Le risorse di un mondo che ha una tavola.
macro_rules! dalla_tavola {
    () => {
        fn memoria(&self, _: &'a Writer, r: &Risorsa, quale: Quale<'a>) -> Esito<Memoria<'a>> {
            self.tavola.memoria(r, quale)
        }
        fn immagine(&self, _: &'a Writer, r: &Risorsa, quale: Quale<'a>) -> Esito<Figura<'a>> {
            self.tavola.figura(r, quale, 0)
        }
        fn lettore(&self, _: &'a Writer, r: &Risorsa, quale: Quale<'a>) -> Esito<Figura<'a>> {
            self.tavola.figura(r, quale, 2)
        }
        fn costanti(&self, g: &'a Writer) -> Esito<Memoria<'a>> {
            Ok(self.tavola.costanti(g))
        }
        fn zero(&self, _: &'a Writer) -> Option<U<'a>> {
            self.tavola.zero()
        }
    };
}
pub(crate) use dalla_tavola;

/// Parametri di un lancio: la tavola, quanti blocchi nelle tre direzioni, da quale si comincia.
pub const PARAMETRI: usize = 7;

/// Un programma di calcolo. Memorie: 0 e 1 quella dell'app, da leggere e da scrivere.
pub fn calcolo(p: &Programma, legami: &Legami, note: &Note) -> Esito<Shader> {
    fn corpo(g: &Writer, p: &Programma, legami: &Legami, note: &Note) -> Esito<()> {
        let [tavola, nx, ny, nz, bx, by, bz] = g.params::<PARAMETRI>();
        let tavola = Tavola { ferma: g.buf(0), viva: g.buf(1), da: tavola, legami, note };
        p.scrivi(g, &Calcolo { tavola, blocco: p.blocco(), quanti: [nx, ny, nz], primo: [bx, by, bz] }).map(|_| ())
    }
    let [x, y, z] = p.blocco();
    let mut esito = Ok(());
    let s = Shader::write(x.saturating_mul(y).saturating_mul(z), |g| esito = corpo(g, p, legami, note));
    esito.map(|_| s)
}

struct Calcolo<'a, 'l> {
    tavola: Tavola<'a, 'l>,
    blocco: [u32; 3],
    quanti: [U<'a>; 3],
    primo: [U<'a>; 3],
}
impl<'a> Mondo<'a> for Calcolo<'a, '_> {
    fn entra(&self, g: &'a Writer, n: &Numero, _: usize, _: Option<Dove<'a>>) -> Esito<U<'a>> {
        let (quale, k) = n.interno.map(|(q, k)| (q, k as usize)).ok_or(Errore::Rotto("un calcolo riceve solo i suoi numeri"))?;
        let [sx, sy, _] = self.blocco;
        let [nx, ny, _] = self.quanti;
        let blocco = || {
            let b = g.block();
            self.primo[k]
                + match k {
                    0 => b % nx,
                    1 => b / nx % ny,
                    _ => b / (nx * ny),
                }
        };
        let filo = || {
            let l = g.lid();
            match k {
                0 => l % sx,
                1 => l / sx % sy,
                _ => l / (sx * sy),
            }
        };
        Ok(match quale {
            24 => self.quanti[k],
            25 => g.k(self.blocco[k]),
            26 => blocco(),
            27 => filo(),
            28 => blocco() * self.blocco[k] + filo(),
            29 => g.lid(),
            // Un gruppo piccolo è di un filo solo.
            36 | 37 => g.k(1),
            38 => g.k(self.blocco.iter().product()),
            40 => g.lid(),
            41 => g.k(0),
            4416 | 4417 | 4419 => g.k((k == 0) as u32),
            4418 | 4420 => g.k(0),
            _ => return Err(Errore::Manca("un numero che entra in un calcolo", quale)),
        })
    }
    fn accanto(&self, g: &'a Writer) -> [F<'a>; 2] {
        [g.k(0.0); 2]
    }
    dalla_tavola!();
}
