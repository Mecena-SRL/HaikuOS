//! Chi può passare davanti ai disegni. Un'app che fra un disegno e l'altro copia pochi byte finisce ogni volta la passata, e ognuna costa.
//! Se quei byte ai disegni di prima non importano la copia si fa prima di loro: i disegni restano aperti, e si fanno tutti insieme.
use crate::comandi::{Intorno, Se};
use crate::istanza::Dispositivo;
use h3d::quadro::Disegno;
use hvk::calcolo::{Guardati, Legami, DESCRITTORE, TAVOLA};
use hvk::disegno::FILA;
use hvk::programma::Programma;
use std::collections::BTreeMap;

/// Un pezzo della memoria: da che parola comincia, e dove finisce.
pub type Tratto = [u64; 2];
/// Da che byte, e quanti.
pub fn tratto(da: u64, byte: u64) -> Tratto {
    [da / 4, (da + byte).div_ceil(4)]
}
pub fn si_toccano(a: Tratto, b: Tratto) -> bool {
    a[0].max(b[0]) < a[1].min(b[1])
}

/// Tanti pezzi, che non si toccano fra loro.
#[derive(Default)]
struct Tratti(BTreeMap<u64, u64>);
impl Tratti {
    fn metti(&mut self, [mut da, mut a]: Tratto) {
        while let Some((&p, &q)) = self.0.range(..=a).next_back().filter(|t| *t.1 >= da) {
            self.0.remove(&p);
            (da, a) = (da.min(p), a.max(q));
        }
        self.0.insert(da, a);
    }
    fn tocca(&self, [da, a]: Tratto) -> bool {
        self.0.range(..a).next_back().is_some_and(|t| *t.1 > da)
    }
}

/// Ciò che i programmi di una pipeline leggono della memoria dell'app: i descrittori, e le file di vertici.
pub struct Letture {
    guardati: Vec<Guardati>,
    file: Vec<u32>,
}
/// Una fila di descrittori più lunga non si guarda tutta.
const TANTI: u32 = 64;
impl Letture {
    /// Niente, se non si può dire, o se qualcuno ci scrive anche.
    pub fn nuove<'p>(programmi: impl Iterator<Item = &'p Programma<'p>>, legami: &Legami, mut file: Vec<u32>) -> Option<Letture> {
        let guardati = programmi.map(|p| legami.guardati(p).filter(|_| !p.scrive())).collect::<Option<Vec<_>>>()?.concat();
        file.sort_unstable();
        file.dedup();
        (guardati.iter().map(|g| g.quanti).sum::<u32>() <= TANTI).then_some(Letture { guardati, file })
    }
    fn ognuna(&self, d: &Dispositivo, tavola: u32, mut f: impl FnMut(Tratto)) {
        // SAFETY: parole della nostra memoria, che i programmi leggeranno allo stesso modo. Finché servono l'app non può cambiarle.
        let parole = |da: u32, n: u32| unsafe { d.parole(da, n) };
        let t = parole(tavola, TAVOLA);
        for g in &self.guardati {
            for (k, v) in (0..).zip(parole(t[g.gruppo as usize] + g.da, g.quanti * DESCRITTORE).chunks_exact(DESCRITTORE as usize)) {
                let sposta = g.mobile.map_or(0, |m| t[(m + k) as usize]);
                f(if g.immagini { d.tratto(v[0]) } else { tratto((v[0] + sposta) as u64, v[1] as u64) });
            }
        }
        for fila in &self.file {
            let v = parole(tavola + TAVOLA + FILA * fila, 2);
            f(tratto(v[0] as u64, v[1] as u64));
        }
    }
}

/// Ciò che legge un disegno.
#[derive(Clone, Copy)]
pub struct Letto {
    tavola: u32,
    indici: Tratto,
    letture: Option<&'static Letture>,
    se: Option<Se>,
}
impl Letto {
    pub fn nuovo(q: &Disegno, i: &Intorno) -> Letto {
        let indici = q.indici.map_or([0; 2], |[da, larghi, quanti]| tratto(da as u64, larghi as u64 * quanti.min(q.vertici) as u64));
        Letto { tavola: q.costanti, indici, letture: i.letture, se: i.se }
    }
    /// Niente, se non si sa.
    fn ognuna(&self, d: &Dispositivo, mut f: impl FnMut(Tratto)) -> Option<()> {
        let mut f = |t: Tratto| if t[0] < t[1] { f(t) };
        f(self.indici);
        f(self.se.map_or([0; 2], |se| [se.dove as u64, se.dove as u64 + 1]));
        self.letture?.ognuna(d, self.tavola, f);
        Some(())
    }
    /// Legge qualcosa di quei pezzi, o non si sa?
    pub fn tocca(&self, d: &Dispositivo, tratti: &[Tratto]) -> bool {
        let mut tocca = false;
        self.ognuna(d, |t| tocca |= tratti.iter().any(|q| si_toccano(*q, t))).is_none() || tocca
    }
}
/// Ciò che leggono dei disegni: si guarda solo se qualcuno chiede di passare.
#[derive(Default)]
pub struct Letti {
    nuovi: Vec<Letto>,
    visti: Tratti,
    ignoti: bool,
}
impl Letti {
    pub fn aggiungi(&mut self, l: Letto) {
        self.nuovi.push(l);
    }
    /// Come [`Letto::tocca`], per tutti.
    pub fn toccano(&mut self, d: &Dispositivo, tratti: &[Tratto]) -> bool {
        for n in self.nuovi.drain(..) {
            self.ignoti |= n.ognuna(d, |t| self.visti.metti(t)).is_none();
        }
        self.ignoti || tratti.iter().any(|t| self.visti.tocca(*t))
    }
}
