//! I programmi di calcolo, e la tavola: le parole che dicono a un programma dove sono le sue risorse.
//!
//! Tutta la memoria dell'app è un buffer solo. La tavola di un lancio o di un disegno sta lì dentro, scritta dal processore: dove comincia
//! ogni gruppo di descrittori, quanto si spostano quelli mobili, le costanti. Un descrittore è di [`DESCRITTORE`] parole.
use crate::modulo::{Errore, Esito};
use crate::programma::{Numero, Programma, Risorsa};
use crate::traduci::{Memoria, Mondo};
use crate::{F, U};
use alloc::collections::BTreeMap;
use haiku_gpu::typed::{Buf, Shader, Writer};

/// Gruppi di descrittori, e descrittori che si spostano a ogni lancio.
pub const GRUPPI: u32 = 8;
pub const MOBILI: u32 = 16;
/// Byte di costanti: i 128 che Vulkan vuole almeno, per due.
pub const COSTANTI: u32 = 256;
/// Parole della tavola: i gruppi (da che parola), gli spostamenti (byte), le costanti, uno zero e un pozzo per chi va fuori posto.
pub const TAVOLA: u32 = GRUPPI + MOBILI + COSTANTI / 4 + 2;
/// Parole di un descrittore. Quello di un buffer: da che byte comincia, quanti sono.
pub const DESCRITTORE: u32 = 4;

#[derive(Clone, Debug, Default)]
pub struct Legami {
    /// Dove sta ogni descrittore: per gruppo e legame, da che parola del gruppo comincia, e quale spostamento gli si somma.
    pub posti: BTreeMap<(u32, u32), (u32, Option<u32>)>,
    /// Chi legge oltre la fine di una memoria trova zero, e chi ci scrive non scrive.
    pub robusta: bool,
}

/// La tavola vista da un programma.
pub(crate) struct Tavola<'a, 'l> {
    pub ferma: Buf<'a>,
    pub viva: Buf<'a>,
    pub da: U<'a>,
    pub legami: &'l Legami,
}
impl<'a> Tavola<'a, '_> {
    pub fn memoria(&self, r: &Risorsa, quale: Option<U<'a>>) -> Esito<Memoria<'a>> {
        let (primo, mobile) = *self.legami.posti.get(&(r.gruppo, r.legame)).filter(|_| r.gruppo < GRUPPI).ok_or(Errore::Rotto("risorsa non legata"))?;
        let gruppo = self.ferma.at(self.da + r.gruppo);
        let d = gruppo + primo;
        let d = quale.map_or(d, |q| d + q * DESCRITTORE);
        let da = self.ferma.at(d);
        // Ogni elemento di una fila ha il suo spostamento.
        let da = mobile.map_or(da, |m| da + self.ferma.at(quale.map_or(self.da + (GRUPPI + m), |q| self.da + (GRUPPI + m) + q)));
        Ok(Memoria { ferma: self.ferma, viva: self.viva, da, lunga: self.ferma.at(d + 1) })
    }
    pub fn zero(&self) -> Option<U<'a>> {
        self.legami.robusta.then(|| (self.da + (TAVOLA - 2)) << 2)
    }
    pub fn costanti(&self, g: &'a Writer) -> Memoria<'a> {
        Memoria { ferma: self.ferma, viva: self.viva, da: (self.da + (GRUPPI + MOBILI)) << 2, lunga: g.k(COSTANTI) }
    }
}

/// Parametri di un lancio: la tavola, quanti blocchi nelle tre direzioni, da quale si comincia.
pub const PARAMETRI: usize = 7;

/// Un programma di calcolo. Memorie: 0 e 1 quella dell'app, da leggere e da scrivere.
pub fn calcolo(p: &Programma, legami: &Legami) -> Esito<Shader> {
    fn corpo(g: &Writer, p: &Programma, legami: &Legami) -> Esito<()> {
        let [tavola, nx, ny, nz, bx, by, bz] = g.params::<PARAMETRI>();
        let tavola = Tavola { ferma: g.buf(0), viva: g.buf(1), da: tavola, legami };
        p.scrivi(g, &Calcolo { tavola, blocco: p.blocco(), quanti: [nx, ny, nz], primo: [bx, by, bz] }).map(|_| ())
    }
    let [x, y, z] = p.blocco();
    let mut esito = Ok(());
    let s = Shader::write(x.saturating_mul(y).saturating_mul(z), |g| esito = corpo(g, p, legami));
    esito.map(|_| s)
}

struct Calcolo<'a, 'l> {
    tavola: Tavola<'a, 'l>,
    blocco: [u32; 3],
    quanti: [U<'a>; 3],
    primo: [U<'a>; 3],
}
impl<'a> Mondo<'a> for Calcolo<'a, '_> {
    fn entra(&self, g: &'a Writer, n: &Numero, _: usize) -> Esito<U<'a>> {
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
    fn memoria(&self, _: &'a Writer, r: &Risorsa, quale: Option<U<'a>>) -> Esito<Memoria<'a>> {
        self.tavola.memoria(r, quale)
    }
    fn costanti(&self, g: &'a Writer) -> Esito<Memoria<'a>> {
        Ok(self.tavola.costanti(g))
    }
    fn zero(&self, _: &'a Writer) -> Option<U<'a>> {
        self.tavola.zero()
    }
}
