//! I formati di un pixel: dai bit ai numeri e ritorno.
use crate::programmi::{F, U};
use alloc::vec::Vec;
use haiku_gpu::typed::Writer;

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
    /// Tre numeri da 9 bit con lo stesso esponente, nei 5 bit alti. Si legge soltanto.
    Condiviso,
}

/// Rosso, verde, blu e alfa: da che bit comincia ognuno e quanti ne ha (0 = non c'è: vale 0, e l'alfa 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Formato {
    pub canali: [(u8, u8); 4],
    pub numeri: Numeri,
}

const fn pari(n: u8) -> [(u8, u8); 4] {
    [(0, n), (n, n), (2 * n, n), (3 * n, n)]
}
const OTTO: [(u8, u8); 4] = pari(8);
/// I modi in cui stanno i bit, a parte l'ordine dei colori: a un formato che si scopre solo mentre il programma gira basta il numero.
/// Prima quelli che danno float, poi quelli che danno interi; [`PAROLE`] va bene per tutti e due.
pub const CASI: [Formato; 19] = {
    use Numeri::*;
    const fn f(canali: [(u8, u8); 4], numeri: Numeri) -> Formato {
        Formato { canali, numeri }
    }
    const DIECI: [(u8, u8); 4] = [(0, 10), (10, 10), (20, 10), (30, 2)];
    [
        f(OTTO, Unorm),
        f(OTTO, Srgb),
        f(OTTO, Snorm),
        f(pari(16), Float),
        f(pari(16), Unorm),
        f(pari(16), Snorm),
        f([(0, 5), (5, 6), (11, 5), (0, 0)], Unorm),
        f([(0, 5), (5, 5), (10, 5), (15, 1)], Unorm),
        f([(1, 5), (6, 5), (11, 5), (0, 1)], Unorm),
        f(pari(4), Unorm),
        f(DIECI, Unorm),
        f([(0, 11), (11, 11), (22, 10), (0, 0)], Float),
        f([(0, 9), (9, 9), (18, 9), (0, 0)], Condiviso),
        f(pari(32), Uint),
        f(OTTO, Uint),
        f(OTTO, Sint),
        f(pari(16), Uint),
        f(pari(16), Sint),
        f(DIECI, Uint),
    ]
};
/// Le parole così come sono: float, interi e profondità da 32 bit.
pub const PAROLE: u32 = 13;

impl Formato {
    pub const RGBA8: Formato = Formato { canali: OTTO, numeri: Numeri::Unorm };
    pub const RGBA8_SRGB: Formato = Formato { canali: OTTO, numeri: Numeri::Srgb };
    /// Quello degli schermi.
    pub const BGRA8: Formato = Formato { canali: [OTTO[2], OTTO[1], OTTO[0], OTTO[3]], numeri: Numeri::Unorm };

    /// Quale dei [`CASI`] è, e per ognuno dei quattro valori quale campo di quel caso (4 = zero, 5 = uno).
    pub fn caso(&self) -> Option<(u32, [u32; 4])> {
        let larghi = self.canali.iter().any(|c| c.1 == 32);
        CASI.iter().enumerate().find_map(|(n, c)| {
            if if larghi { n as u32 != PAROLE } else { c.numeri != self.numeri || n as u32 == PAROLE } {
                return None;
            }
            let mut v = [4, 4, 4, 5];
            for (v, q) in v.iter_mut().zip(self.canali).filter(|q| q.1.1 > 0) {
                *v = c.canali.iter().position(|c| *c == q)? as u32;
            }
            Some((n as u32, v))
        })
    }

    /// Parole di un pixel.
    pub fn parole(&self) -> u32 {
        self.canali.iter().map(|c| (c.0 + c.1) as u32).max().unwrap_or(0).div_ceil(32)
    }

    /// I quattro valori di un pixel: i bit di un float, o un intero.
    pub fn leggi<'a>(&self, g: &'a Writer, w: &[U<'a>]) -> [U<'a>; 4] {
        let intero = matches!(self.numeri, Numeri::Uint | Numeri::Sint);
        // Due alla quanto vale l'esponente di tutti.
        let insieme = || ((w[0] >> 27) + (127 - 15 - 9) << 23).bits::<f32>();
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
                Numeri::Srgb => lineare(senza().f()).bits(),
                Numeri::Float if n == 32 => p,
                // Quelli piccoli hanno gli stessi cinque bit di esponente: cambia la coda.
                Numeri::Float => (if n == 16 { senza() } else { senza() << (15 - n) }).unhalf().bits(),
                Numeri::Condiviso => (senza().f() * insieme()).bits(),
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
                Numeri::Srgb if k < 3 => curva(x.clamp(0.0, 1.0), 0.5).u(),
                // Mezzo in più e via il resto: con più bit il mezzo non ci starebbe.
                Numeri::Unorm | Numeri::Srgb if n <= 16 => x.clamp(0.0, 1.0).mad(massimo, 0.5).u(),
                Numeri::Unorm | Numeri::Srgb => (x.clamp(0.0, 1.0) * massimo).round().u(),
                Numeri::Snorm => (x.clamp(-1.0, 1.0) * ((1u32 << (n - 1)) - 1) as f32).round().i().bits::<u32>() & (1 << n) - 1,
                Numeri::Float if n == 32 => c,
                Numeri::Float if n == 16 => x.half(),
                // Senza segno, tagliato.
                Numeri::Float | Numeri::Condiviso => x.max(0.0).half() >> (15 - n),
            };
            let v = if da % 32 == 0 { v } else { v << (da % 32) };
            let (p, bit) = (&mut w[da as usize / 32], (!0u32 >> (32 - n)) << (da % 32));
            *p = Some(p.map_or((v, bit), |p| (p.0 | v, p.1 | bit)));
        }
        w.into_iter().map(|p| p.unwrap_or((g.k(0u32), 0))).collect()
    }
}

/// Dalla curva di sRGB, da 0 a 255, alla luce vera, da 0 a 1, e ritorno. Una retta, e da dove comincia la curva quanto se ne allontana:
/// un polinomio che parte piatto, così non c'è niente da scegliere. L'errore è un ventesimo di gradino all'andata e un decimo al ritorno
/// (Direct3D ne concede mezzo all'andata, e al ritorno un decimo oltre a quello che si perde arrotondando); il bianco resta uno.
/// Al ritorno si può aggiungere `piu`, per esempio il mezzo di chi poi tronca.
pub fn lineare<'a>(k: F<'a>) -> F<'a> {
    let u = (k - 10.65).max(0.0);
    (u * u).mad(polinomio(u, &[-2.636_659_1e-11, 3.017_332_2e-8, 9.647_284e-6]), k * 3.049_992e-4)
}
pub fn curva<'a>(l: F<'a>, piu: f32) -> F<'a> {
    let u = (l.sqrt() - 0.0535).max(0.0);
    (u * u).mad(polinomio(u, &[142.736_3, -405.706_6, 457.297_94, -3602.626_2]), l.mad(3311.973_4, piu))
}
fn polinomio<'a>(x: F<'a>, c: &[f32]) -> F<'a> {
    c[2..].iter().fold(x.mad(c[0], c[1]), |v, k| v.mad(x, *k))
}
