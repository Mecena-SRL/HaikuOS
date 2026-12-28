//! Come un colore nuovo si mette sopra quello che c'è, e come lo si scrive.
use crate::formati::{Formato, Numeri};
use crate::programmi::{F, U};
use alloc::vec::Vec;
use haiku_gpu::typed::{Buf, Writer};

/// Quanto conta un colore quando si mescola: niente, tutto, o quanto dicono i colori o l'alfa di qualcuno (o il resto a 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Peso {
    Zero,
    Uno,
    Colore(Chi),
    MenoColore(Chi),
    Alfa(Chi),
    MenoAlfa(Chi),
    /// Il minore fra l'alfa nuova e ciò che manca a quella sotto.
    Satura,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chi {
    Nuovo,
    /// Il secondo colore che il programma dà insieme al nuovo: serve solo a pesare.
    Secondo,
    Sotto,
    Fisso,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conto {
    Somma,
    /// Il nuovo meno ciò che c'è sotto, e il contrario.
    Meno,
    Contro,
    /// Senza pesi.
    Minimo,
    Massimo,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Miscela {
    /// Peso del nuovo, peso di ciò che c'è sotto, e che cosa se ne fa: per i tre colori e per l'alfa.
    Pesi([(Peso, Peso, Conto); 2]),
    /// Un'operazione fra i bit del nuovo e quelli di ciò che c'è sotto. Uno per caso, dal più basso: accesi tutti e due, solo il nuovo,
    /// solo quello sotto, nessuno (come `VkLogicOp`). I float e sRGB non si toccano: resta il nuovo.
    Bit(u32),
}

impl Miscela {
    /// Un vetro: il nuovo per la sua alfa, sopra ciò che c'è.
    pub const VETRO: Miscela = {
        let sotto = Peso::MenoAlfa(Chi::Nuovo);
        Miscela::Pesi([(Peso::Alfa(Chi::Nuovo), sotto, Conto::Somma), (Peso::Uno, sotto, Conto::Somma)])
    };

    /// `colori`: nell'ordine di [`Chi`]. `limita` tiene i nuovi, il fisso e il risultato fra i numeri che l'immagine sa tenere. I pesi no:
    /// con un segno, il resto a 1 arriva a 2.
    fn mescola<'a>(&self, g: &'a Writer, formato: &Formato, colori: [[F<'a>; 4]; 4], limita: impl Fn(F<'a>) -> F<'a>) -> [F<'a>; 4] {
        let [s, secondo, d, fisso] = colori;
        let pesi = match self {
            Miscela::Pesi(p) => p,
            Miscela::Bit(_) if matches!(formato.numeri, Numeri::Float | Numeri::Srgb) => return s,
            Miscela::Bit(casi) => {
                let [s, d] = [s, d].map(|c| formato.scrivi(g, c.map(|v| v.bits()), 15));
                let caso = |k: u32, v: U<'a>| if casi >> k & 1 != 0 { v } else { g.k(0) };
                let tutti = s.iter().zip(&d).map(|((s, _), (d, _))| caso(0, *s & *d) | caso(1, *s & !*d) | caso(2, !*s & *d) | caso(3, !(*s | *d)));
                return formato.leggi(g, &tutti.collect::<Vec<_>>()).map(|v| v.bits());
            }
        };
        let [s, secondo, fisso] = [s, secondo, fisso].map(|c| c.map(&limita));
        let di = |c: Chi| match c {
            Chi::Nuovo => s,
            Chi::Secondo => secondo,
            Chi::Sotto => d,
            Chi::Fisso => fisso,
        };
        core::array::from_fn(|k| {
            let (a, b, conto) = pesi[k / 3];
            let peso = |p: Peso| match p {
                Peso::Zero => None,
                Peso::Uno => Some(g.k(1.0f32)),
                Peso::Colore(c) => Some(di(c)[k]),
                Peso::MenoColore(c) => Some(1.0 - di(c)[k]),
                Peso::Alfa(c) => Some(di(c)[3]),
                Peso::MenoAlfa(c) => Some(1.0 - di(c)[3]),
                Peso::Satura => Some(if k == 3 { g.k(1.0f32) } else { s[3].min(1.0 - d[3]) }),
            };
            let per = |v: F<'a>, p: Peso| peso(p).map_or(g.k(0.0f32), |p| v * p);
            match conto {
                Conto::Somma => limita(per(s[k], a) + per(d[k], b)),
                Conto::Meno => limita(per(s[k], a) - per(d[k], b)),
                Conto::Contro => limita(per(d[k], b) - per(s[k], a)),
                Conto::Minimo => s[k].min(d[k]),
                Conto::Massimo => s[k].max(d[k]),
            }
        })
    }
}

/// Un'immagine su cui si disegna.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Uscita {
    pub formato: Formato,
    pub miscela: Option<Miscela>,
    /// Quali dei quattro valori si scrivono: un bit l'uno.
    pub maschera: u8,
}
impl Uscita {
    pub const fn nuova(formato: Formato) -> Uscita {
        Uscita { formato, miscela: None, maschera: 15 }
    }
    /// Il colore che resta, messo il nuovo sopra ciò che c'è. `colori`: nell'ordine di [`Chi`].
    pub fn sopra<'a>(&self, g: &'a Writer, colori: [[F<'a>; 4]; 4]) -> [F<'a>; 4] {
        let [nuovo, _, sotto, _] = colori;
        let limita = |v: F<'a>| match self.formato.numeri {
            Numeri::Unorm | Numeri::Srgb => v.clamp(0.0, 1.0),
            Numeri::Snorm => v.clamp(-1.0, 1.0),
            _ => v,
        };
        let v = self.miscela.map_or(nuovo, |m| m.mescola(g, &self.formato, colori, limita));
        // Come lo rileggerà il triangolo dopo: ciò che l'immagine non tiene non cambia (l'alfa di chi non ce l'ha è sempre 1), e sotto i 16
        // bit i float non hanno il segno.
        core::array::from_fn(|k| match self.formato.canali[k].1 {
            n if n == 0 || self.maschera & 1 << k == 0 => sotto[k],
            n if n < 16 && self.formato.numeri == Numeri::Float => v[k].max(0.0),
            _ => v[k],
        })
    }
    pub fn leggi<'a>(&self, g: &'a Writer, mem: Buf<'a>, posto: U<'a>) -> [F<'a>; 4] {
        let w: Vec<_> = (0..self.formato.parole()).map(|k| mem.at(posto + k)).collect();
        self.formato.leggi(g, &w).map(|v| v.bits())
    }
    /// Le parole di un pixel di quel colore, e i bit che cambiano: quelli fuori dalla maschera restano com'erano.
    pub fn parole<'a>(&self, g: &'a Writer, c: [F<'a>; 4]) -> Vec<(U<'a>, u32)> {
        self.formato.scrivi(g, c.map(|v| v.bits()), self.maschera)
    }
    pub fn metti<'a>(&self, mem: Buf<'a>, posto: U<'a>, parole: &[(U<'a>, u32)]) {
        for (k, (w, bit)) in (0..).zip(parole) {
            let p = posto + k;
            if self.maschera == 15 {
                mem.put(p, *w);
            } else if *bit != 0 {
                mem.put(p, mem.at(p) & !bit | *w);
            }
        }
    }
}
