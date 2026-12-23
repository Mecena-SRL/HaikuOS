//! Le immagini: come sono fatte, come si legge un punto e come si scrive un colore.
//!
//! Un'immagine sta in memoria a blocchi di 8×8 pixel, uno dopo l'altro riga per riga: chi disegna un blocco scrive di fila, e chi
//! legge un punto trova i vicini accanto. Un pixel occupa parole intere, coi bit nell'ordine del suo formato.
use crate::programmi::{F, I, U};
use alloc::vec::Vec;
use haiku_gpu::typed::{Buf, Writer};

/// Che numeri ci sono in un pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Numeri {
    /// Da 0 a 1, o da -1 a 1.
    Unorm,
    Snorm,
    /// Da 0 a 1, i tre colori con la curva di sRGB.
    Srgb,
    /// Interi: i registri tengono il numero, non un float.
    Uint,
    Sint,
    /// A 32 o a 16 bit; a 11 e 10 bit, senza segno.
    Float,
}

/// Rosso, verde, blu e alfa: da che bit comincia ognuno e quanti ne ha (0 = non c'è: vale 0, e l'alfa 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Formato {
    pub canali: [(u8, u8); 4],
    pub numeri: Numeri,
}

const OTTO: [(u8, u8); 4] = [(0, 8), (8, 8), (16, 8), (24, 8)];
impl Formato {
    pub const RGBA8: Formato = Formato { canali: OTTO, numeri: Numeri::Unorm };
    pub const RGBA8_SRGB: Formato = Formato { canali: OTTO, numeri: Numeri::Srgb };
    /// Quello degli schermi.
    pub const BGRA8: Formato = Formato { canali: [OTTO[2], OTTO[1], OTTO[0], OTTO[3]], numeri: Numeri::Unorm };

    /// Parole di un pixel.
    pub fn parole(&self) -> u32 {
        self.canali.iter().map(|c| (c.0 + c.1) as u32).max().unwrap_or(0).div_ceil(32)
    }

    /// I quattro valori di un pixel: i bit di un float, o un intero.
    pub fn leggi<'a>(&self, g: &'a Writer, w: &[U<'a>]) -> [U<'a>; 4] {
        let intero = matches!(self.numeri, Numeri::Uint | Numeri::Sint);
        core::array::from_fn(|k| {
            let (da, n) = (self.canali[k].0 as u32, self.canali[k].1 as u32);
            if n == 0 {
                return if k < 3 { g.k(0u32) } else if intero { g.k(1u32) } else { g.k(1.0f32).bits() };
            }
            let p = w[da as usize / 32];
            let (senza, col) = (|| if n == 32 { p } else { p >> (da % 32) & (1 << n) - 1 }, || (p << (32 - da % 32 - n)).bits::<i32>() >> (32 - n));
            let massimo = ((1u64 << n) - 1) as f32;
            match self.numeri {
                Numeri::Uint => senza(),
                Numeri::Sint => col().bits(),
                Numeri::Unorm => (senza().f() * (1.0 / massimo)).bits(),
                Numeri::Snorm => (col().f() * (1.0 / ((1u32 << (n - 1)) - 1) as f32)).max(-1.0).bits(),
                Numeri::Srgb if k == 3 => (senza().f() * (1.0 / massimo)).bits(),
                Numeri::Srgb => lineare(senza().f() * (1.0 / massimo)).bits(),
                Numeri::Float if n == 32 => p,
                // Quelli piccoli hanno gli stessi cinque bit di esponente: cambia la coda.
                Numeri::Float => (if n == 16 { senza() } else { senza() << (15 - n) }).unhalf().bits(),
            }
        })
    }

    /// Le parole di un pixel di quel colore, coi soli valori di `maschera`, e per ogni parola i bit che occupano.
    pub fn scrivi<'a>(&self, g: &'a Writer, c: [U<'a>; 4], maschera: u8) -> Vec<(U<'a>, u32)> {
        let mut w: Vec<Option<(U<'a>, u32)>> = alloc::vec![None; self.parole() as usize];
        for (k, c) in c.into_iter().enumerate() {
            let (da, n) = (self.canali[k].0 as u32, self.canali[k].1 as u32);
            if n == 0 || maschera & 1 << k == 0 {
                continue;
            }
            let (x, massimo) = (c.bits::<f32>(), ((1u64 << n) - 1) as f32);
            let v = match self.numeri {
                Numeri::Uint if n == 32 => c,
                Numeri::Sint if n == 32 => c,
                Numeri::Uint => c.min((1u32 << n) - 1),
                Numeri::Sint => c.bits::<i32>().clamp(-(1 << (n - 1)), (1 << (n - 1)) - 1).bits::<u32>() & (1 << n) - 1,
                Numeri::Srgb if k < 3 => (curva(x.clamp(0.0, 1.0)) * massimo).round().u(),
                Numeri::Unorm | Numeri::Srgb => (x.clamp(0.0, 1.0) * massimo).round().u(),
                Numeri::Snorm => (x.clamp(-1.0, 1.0) * ((1u32 << (n - 1)) - 1) as f32).round().i().bits::<u32>() & (1 << n) - 1,
                Numeri::Float if n == 32 => c,
                Numeri::Float if n == 16 => x.half(),
                // Senza segno, tagliato.
                Numeri::Float => x.max(0.0).half() >> (15 - n),
            };
            let v = if da % 32 == 0 { v } else { v << (da % 32) };
            let (p, bit) = (&mut w[da as usize / 32], (!0u32 >> (32 - n)) << (da % 32));
            *p = Some(p.map_or((v, bit), |p| (p.0 | v, p.1 | bit)));
        }
        w.into_iter().map(|p| p.unwrap_or((g.k(0u32), 0))).collect()
    }
}

/// Dalla curva di sRGB alla luce vera, e ritorno.
pub fn lineare<'a>(c: F<'a>) -> F<'a> {
    c.lt(0.04045).sel(c * (1.0 / 12.92), potenza((c + 0.055) * (1.0 / 1.055), 2.4))
}
pub fn curva<'a>(c: F<'a>) -> F<'a> {
    c.lt(0.0031308).sel(c * 12.92, potenza(c, 1.0 / 2.4) * 1.055 - 0.055)
}
fn potenza<'a>(x: F<'a>, e: f32) -> F<'a> {
    (x.log2() * e).exp2()
}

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
/// Peso del nuovo, peso di ciò che c'è sotto, e che cosa se ne fa: per i tre colori e per l'alfa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Miscela(pub [(Peso, Peso, Conto); 2]);

impl Miscela {
    /// Un vetro: il nuovo per la sua alfa, sopra ciò che c'è.
    pub const VETRO: Miscela = {
        let sotto = Peso::MenoAlfa(Chi::Nuovo);
        Miscela([(Peso::Alfa(Chi::Nuovo), sotto, Conto::Somma), (Peso::Uno, sotto, Conto::Somma)])
    };

    /// `limita` tiene nuovo, fisso, pesi e risultato fra i numeri che l'immagine sa tenere.
    fn mescola<'a>(&self, g: &'a Writer, s: [F<'a>; 4], d: [F<'a>; 4], fisso: [F<'a>; 4], limita: impl Fn(F<'a>) -> F<'a>) -> [F<'a>; 4] {
        let (s, fisso) = (s.map(&limita), fisso.map(&limita));
        let di = |c: Chi| match c {
            Chi::Nuovo => s,
            Chi::Sotto => d,
            Chi::Fisso => fisso,
        };
        core::array::from_fn(|k| {
            let (a, b, conto) = self.0[k / 3];
            let peso = |p: Peso| match p {
                Peso::Zero => None,
                Peso::Uno => Some(g.k(1.0f32)),
                Peso::Colore(c) => Some(di(c)[k]),
                Peso::MenoColore(c) => Some(1.0 - di(c)[k]),
                Peso::Alfa(c) => Some(di(c)[3]),
                Peso::MenoAlfa(c) => Some(1.0 - di(c)[3]),
                Peso::Satura => Some(if k == 3 { g.k(1.0f32) } else { s[3].min(1.0 - d[3]) }),
            };
            let per = |v: F<'a>, p: Peso| peso(p).map_or(g.k(0.0f32), |p| v * limita(p));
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
    /// Il colore che resta, messo `nuovo` sopra `sotto`.
    pub fn sopra<'a>(&self, g: &'a Writer, nuovo: [F<'a>; 4], sotto: [F<'a>; 4], fisso: [F<'a>; 4]) -> [F<'a>; 4] {
        let limita = |v: F<'a>| match self.formato.numeri {
            Numeri::Unorm | Numeri::Srgb => v.clamp(0.0, 1.0),
            Numeri::Snorm => v.clamp(-1.0, 1.0),
            _ => v,
        };
        let v = self.miscela.map_or(nuovo, |m| m.mescola(g, nuovo, sotto, fisso, limita));
        core::array::from_fn(|k| if self.maschera & 1 << k != 0 { v[k] } else { sotto[k] })
    }
    pub fn leggi<'a>(&self, g: &'a Writer, mem: Buf<'a>, posto: U<'a>) -> [F<'a>; 4] {
        let w: Vec<_> = (0..self.formato.parole()).map(|k| mem.at(posto + k)).collect();
        self.formato.leggi(g, &w).map(|v| v.bits())
    }
    /// Scrive un pixel. I valori fuori dalla maschera restano quelli che erano, bit per bit.
    pub fn scrivi<'a>(&self, g: &'a Writer, mem: Buf<'a>, posto: U<'a>, c: [F<'a>; 4]) {
        for (k, (w, bit)) in self.formato.scrivi(g, c.map(|v| v.bits()), self.maschera).into_iter().enumerate() {
            let p = posto + k as u32;
            if self.maschera == 15 {
                mem.put(p, w);
            } else if bit != 0 {
                mem.put(p, mem.at(p) & !bit | w);
            }
        }
    }
}

/// Oltre il bordo di un'immagine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bordo {
    Ripete,
    Specchio,
    /// Resta l'ultimo pixel.
    Fermo,
}

/// Come si legge un'immagine. Si sa quando si scrive il programma: dentro c'è solo ciò che serve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lettura {
    pub formato: Formato,
    pub bordo: [Bordo; 2],
    /// Fra i pixel vicini si sfuma: quando l'immagine è ingrandita, e quando è rimpicciolita.
    pub sfuma: [bool; 2],
    /// Fra due livelli si sfuma?
    pub sfuma_livelli: bool,
}

/// Parole di chi descrive un'immagine: `larga | alta << 16`, quanti livelli, e da che parola comincia ognuno (al più 14).
pub const DESCRITTA: u32 = 16;

/// Quanto occupa e com'è fatta un'immagine con `livelli` rimpicciolimenti (compresa lei), dalla parola `da`: chi la descrive, e parole.
pub fn descrivi(da: u32, larga: u32, alta: u32, livelli: u32, parole: u32) -> ([u32; DESCRITTA as usize], u32) {
    let mut d = [0; DESCRITTA as usize];
    d[..2].copy_from_slice(&[larga | alta << 16, livelli]);
    let mut n = 0;
    for l in 0..livelli {
        d[2 + l as usize] = da + n;
        let (largo, alto) = blocchi((larga >> l).max(1), (alta >> l).max(1));
        n += largo * alto * 64 * parole;
    }
    (d, n)
}
/// Blocchi per riga e righe di blocchi.
pub fn blocchi(larga: u32, alta: u32) -> (u32, u32) {
    (larga.div_ceil(8).max(2), alta.div_ceil(8))
}

/// Un'immagine da leggere: chi la descrive sta in `chi`, dalla parola `posto`.
#[derive(Clone, Copy)]
pub struct Immagine<'a> {
    pub g: &'a Writer,
    pub mem: Buf<'a>,
    pub chi: Buf<'a>,
    pub posto: U<'a>,
    pub come: Lettura,
}

/// Un livello: dove comincia, e le sue misure.
#[derive(Clone, Copy)]
struct Livello<'a> {
    da: U<'a>,
    lati: [U<'a>; 2],
}

impl<'a> Immagine<'a> {
    fn livello(&self, l: U<'a>) -> Livello<'a> {
        let m = self.chi.at(self.posto);
        Livello { da: self.chi.at(self.posto + 2 + l), lati: [m & 0xFFFF, m >> 16].map(|m| (m >> l).max(1)) }
    }
    /// Il pixel (`x`, `y`), dentro l'immagine, di un livello.
    pub fn pixel(&self, x: U<'a>, y: U<'a>, l: U<'a>) -> [U<'a>; 4] {
        let l = self.livello(l);
        let w = self.parole(l, colonna(x) + riga(y, l.lati[0]));
        self.come.formato.leggi(self.g, &w)
    }
    fn parole(&self, l: Livello<'a>, posto: U<'a>) -> Vec<U<'a>> {
        let n = self.come.formato.parole();
        let da = l.da + if n == 1 { posto } else { posto * n };
        (0..n).map(|k| self.mem.at(da + k)).collect()
    }

    /// Quanto è rimpicciolita, in livelli, se andando a destra e in giù di un pixel il punto si sposta così.
    pub fn lontana(&self, destra: [F<'a>; 2], giu: [F<'a>; 2]) -> F<'a> {
        let m = self.chi.at(self.posto);
        let lati = [m & 0xFFFF, m >> 16].map(|v| v.f());
        let [a, b] = [destra, giu].map(|d| [d[0] * lati[0], d[1] * lati[1]]).map(|[x, y]| x * x + y * y);
        // Il quadrato di una distanza: il suo logaritmo si dimezza.
        a.max(b).log2() * 0.5
    }

    /// Il colore nel punto `p` (da 0 a 1 tutta l'immagine), rimpicciolita di `lontana` livelli.
    pub fn leggi(&self, p: [F<'a>; 2], lontana: Option<F<'a>>) -> [F<'a>; 4] {
        let c = self.come;
        let Some(l) = lontana else { return self.piana(p, self.g.k(0u32), c.sfuma[0]) };
        let ultimo = (self.chi.at(self.posto + 1) - 1).f();
        let vicina = l.le(0.0);
        let l = l.clamp(0.0, ultimo);
        let sotto = if c.sfuma_livelli { l.floor() } else { (l + 0.5).ceil() - 1.0 };
        let giu = |l: F<'a>| {
            let l = l.max(0.0).u();
            if c.sfuma[0] == c.sfuma[1] {
                return self.piana(p, l, c.sfuma[0]);
            }
            let v = [(); 4].map(|_| self.g.var(0.0f32));
            let segna = |c: [F<'a>; 4]| c.into_iter().zip(v).for_each(|(c, v)| v.set(c));
            self.g.when(vicina, || segna(self.piana(p, l, c.sfuma[0])));
            self.g.when(!vicina, || segna(self.piana(p, l, c.sfuma[1])));
            v.map(|v| v.get())
        };
        let a = giu(sotto);
        if !c.sfuma_livelli {
            return a;
        }
        // Il secondo livello si guarda solo se conta qualcosa.
        let (v, t) = (a.map(|a| self.g.var(a)), l - sotto);
        self.g.when(t.gt(0.0), || giu(sotto + 1.0).into_iter().zip(a).zip(v).for_each(|((b, a), v)| v.set(a + (b - a) * t)));
        v.map(|v| v.get())
    }

    /// Un livello solo.
    fn piana(&self, p: [F<'a>; 2], l: U<'a>, sfuma: bool) -> [F<'a>; 4] {
        let (g, f, l) = (self.g, self.come.formato, self.livello(l));
        let assi = [0, 1].map(|k| asse(p[k], l.lati[k], self.come.bordo[k], sfuma));
        let [(x0, x1, tx), (y0, y1, ty)] = assi;
        let [r0, r1] = [y0, y1].map(|y| riga(y, l.lati[0]));
        if !sfuma {
            return f.leggi(g, &self.parole(l, colonna(x0) + r0)).map(|v| v.bits());
        }
        let [c0, c1] = [x0, x1].map(colonna);
        let w = [c0 + r0, c1 + r0, c0 + r1, c1 + r1].map(|p| self.parole(l, p));
        let otto = f.numeri == Numeri::Unorm && f.canali.iter().all(|c| c.0 % 8 == 0 && c.1 == 8);
        if otto {
            // Quattro numeri da 8 bit: due per volta in una parola, coi pesi che fanno 256.
            let (tx, ty) = ((tx * 256.0).u(), (ty * 256.0).u());
            let d = tx * ty >> 8;
            let pesi = [256 - tx - ty + d, tx - d, ty - d, d];
            let due = |s: u32| {
                let v = [0, 1, 2, 3].map(|k| (if s == 0 { w[k][0] } else { w[k][0] >> s } & 0xFF_00FF) * pesi[k]);
                v[0] + v[1] + v[2] + v[3]
            };
            let (pari, dispari) = (due(0), due(8));
            return f.canali.map(|(da, _)| {
                let v = if da % 16 == 0 { pari } else { dispari };
                (if da < 16 { v & 0xFFFF } else { v >> 16 }).f() * (1.0 / 65280.0)
            });
        }
        let c = w.map(|w| f.leggi(g, &w).map(|v| v.bits::<f32>()));
        core::array::from_fn(|k| {
            let verso = |a: F<'a>, b: F<'a>, t: F<'a>| a + (b - a) * t;
            verso(verso(c[0][k], c[1][k], tx), verso(c[2][k], c[3][k], tx), ty)
        })
    }
}

/// Dove sta un pixel nei blocchi: la parte che dipende da `x`, e quella da `y`.
fn colonna<'a>(x: U<'a>) -> U<'a> {
    x + (x >> 3) * 56
}
fn riga<'a>(y: U<'a>, larga: U<'a>) -> U<'a> {
    (y << 3) + (y >> 3) * (((larga + 7) >> 3).max(2) - 1 << 6)
}

/// I due pixel fra cui cade `s` su un lato, e quanto è vicino al secondo. Senza sfumare è quello in cui cade.
fn asse<'a>(s: F<'a>, lato: U<'a>, bordo: Bordo, sfuma: bool) -> (U<'a>, U<'a>, F<'a>) {
    let (n, ultimo) = (lato.f(), lato.bits::<i32>() - 1);
    // Da qui `s` sta fra 0 e 1: i due pixel escono al più di uno, il primo prima dell'inizio e il secondo dopo la fine.
    let s = match bordo {
        Bordo::Ripete => s - s.floor(),
        Bordo::Specchio => (s - (s * 0.5).round() * 2.0).abs(),
        Bordo::Fermo => s.clamp(0.0, 1.0),
    };
    let x = s * n - if sfuma { 0.5 } else { 0.0 };
    let base = x.floor();
    let i = base.i();
    // Se l'immagine si ripete, prima del primo c'è l'ultimo e dopo l'ultimo il primo.
    let prima = |i: I<'a>| if bordo == Bordo::Ripete { i.lt(0).sel(ultimo, i) } else { i.max(0) }.bits::<u32>();
    let dopo = |i: I<'a>| if bordo == Bordo::Ripete { i.gt(ultimo).sel(0, i) } else { i.min(ultimo) }.bits::<u32>();
    if sfuma { (prima(i), dopo(i + 1), x - base) } else { (dopo(i), i.bits(), x - base) }
}
