//! I valori di un pezzo (opacità, posizione, volume…), fermi o che cambiano nel tempo.
use crate::film::Campo;
use crate::tempo::Tempo;
use alloc::{string::String, vec::Vec};
use core::fmt::Write;

/// Come un valore va verso il punto dopo.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Come {
    /// Parte e arriva piano.
    #[default]
    Piano,
    Dritto,
    /// Resta fermo, poi salta.
    Fermo,
    /// Le due maniglie, da 0 a 1.
    Curva([f32; 4]),
}

/// Un punto. Il tempo è quello della ripresa (`Pezzo::da`): accorciando il pezzo i punti restano sull'immagine.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Punto {
    pub t: Tempo,
    pub v: f32,
    pub come: Come,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Valore {
    /// Il valore senza punti.
    pub fisso: f32,
    /// In ordine di tempo.
    pub punti: Vec<Punto>,
}

impl Valore {
    pub fn a(&self, t: Tempo) -> f32 {
        let i = self.punti.partition_point(|p| p.t <= t);
        let Some(b) = self.punti.get(i) else { return self.punti.last().map_or(self.fisso, |p| p.v) };
        let Some(a) = i.checked_sub(1).map(|i| self.punti[i]) else { return b.v };
        let u = (t - a.t) as f32 / (b.t - a.t).max(1) as f32;
        a.v + (b.v - a.v) * a.come.passo(u)
    }
    /// Mette o cambia il punto a `t`.
    pub fn punta(&mut self, t: Tempo, v: f32) {
        let i = self.punti.partition_point(|p| p.t < t);
        match self.punti.get_mut(i) {
            Some(p) if p.t == t => p.v = v,
            _ => self.punti.insert(i, Punto { t, v, come: Come::Piano }),
        }
    }
}

impl Come {
    /// Quanta strada è fatta quando è passata la parte `u` del tempo.
    pub fn passo(self, u: f32) -> f32 {
        match self {
            Come::Piano => u * u * (3.0 - 2.0 * u),
            Come::Dritto => u,
            Come::Fermo => 0.0,
            Come::Curva([x1, y1, x2, y2]) => {
                let b = |t: f32, a: f32, b: f32| 3.0 * (1.0 - t) * (1.0 - t) * t * a + 3.0 * (1.0 - t) * t * t * b + t * t * t;
                let (mut a, mut z) = (0.0, 1.0);
                for _ in 0..16 {
                    let m = (a + z) / 2.0;
                    if b(m, x1, x2) < u {
                        a = m
                    } else {
                        z = m
                    }
                }
                b(a, y1, y2)
            }
        }
    }
}

macro_rules! par {
    ($($(#[$d:meta])* $n:ident $s:literal $v:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Par { $($(#[$d])* $n,)* }
        impl Par {
            pub const TUTTI: &'static [Par] = &[$(Par::$n),*];
            pub fn nome(self) -> &'static str { match self { $(Par::$n => $s),* } }
            /// Quanto vale quando nessuno l'ha toccato.
            pub fn zero(self) -> f32 { match self { $(Par::$n => $v),* } }
            pub fn di(s: &str) -> Option<Par> { match s { $($s => Some(Par::$n),)* _ => None } }
        }
    };
}
par! {
    /// Da 0 a 1.
    Opacita "op" 1.0,
    /// Spostamento dal centro, in altezze dell'immagine; in giù è positivo.
    X "x" 0.0,
    Y "y" 0.0,
    ScalaX "sx" 1.0,
    ScalaY "sy" 1.0,
    /// Gradi, in senso orario.
    Giro "giro" 0.0,
    /// Il punto fermo di scala e giro, in altezze dal centro.
    PernoX "px" 0.0,
    PernoY "py" 0.0,
    /// Quanto si toglie da ogni lato della ripresa, da 0 a 1.
    Sinistra "ts" 0.0,
    Alto "ta" 0.0,
    Destra "td" 0.0,
    Basso "tb" 0.0,
    /// Decibel.
    Volume "vol" 0.0,
    /// Da −1 (sinistra) a 1.
    Pan "pan" 0.0,
}

/// Solo i valori diversi da quelli di partenza.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Valori(Vec<(Par, Valore)>);

impl Valori {
    pub fn di(&self, p: Par) -> Option<&Valore> {
        self.0.iter().find(|x| x.0 == p).map(|x| &x.1)
    }
    pub fn a(&self, p: Par, t: Tempo) -> f32 {
        self.di(p).map_or(p.zero(), |v| v.a(t))
    }
    pub fn metti(&mut self, p: Par, v: Valore) {
        self.0.retain(|x| x.0 != p);
        if !v.punti.is_empty() || v.fisso != p.zero() {
            let i = self.0.partition_point(|x| (x.0 as u8) < p as u8);
            self.0.insert(i, (p, v));
        }
    }
    pub fn fissa(&mut self, p: Par, v: f32) {
        self.metti(p, Valore { fisso: v, punti: Vec::new() });
    }
    pub fn iter(&self) -> impl Iterator<Item = &(Par, Valore)> {
        self.0.iter()
    }
    /// Sposta i punti che stanno proprio sui bordi del pezzo: loro seguono il bordo, gli altri l'immagine.
    pub fn bordo(&mut self, da: Tempo, a: Tempo) {
        for (_, v) in &mut self.0 {
            if let Some(i) = v.punti.iter().position(|p| p.t == da) {
                let mut p = v.punti.remove(i);
                p.t = a;
                let i = v.punti.partition_point(|q| q.t < a);
                if v.punti.get(i).is_none_or(|q| q.t != a) {
                    v.punti.insert(i, p);
                }
            }
        }
    }
}

/// `op 0.5|vol -6;0:-60;254016000000:0:d`
impl Campo for Valori {
    fn scrivi(&self, o: &mut String) {
        for (i, (p, v)) in self.0.iter().enumerate() {
            let _ = write!(o, "{}{} {}", if i > 0 { "|" } else { "" }, p.nome(), v.fisso);
            for k in &v.punti {
                let _ = write!(o, ";{}:{}", k.t, k.v);
                let _ = match k.come {
                    Come::Piano => Ok(()),
                    Come::Dritto => write!(o, ":d"),
                    Come::Fermo => write!(o, ":f"),
                    Come::Curva([a, b, c, d]) => write!(o, ":{a}/{b}/{c}/{d}"),
                };
            }
        }
    }
    fn leggi(s: &str) -> Option<Self> {
        let mut o = Valori::default();
        for x in s.split('|').filter(|x| !x.is_empty()) {
            let (n, r) = x.split_once(' ')?;
            let mut r = r.split(';');
            let mut v = Valore { fisso: f32::leggi(r.next()?)?, punti: Vec::new() };
            for k in r {
                let mut c = k.splitn(3, ':');
                let (t, w) = (c.next()?.parse().ok()?, f32::leggi(c.next()?)?);
                let come = match c.next() {
                    None => Come::Piano,
                    Some("d") => Come::Dritto,
                    Some("f") => Come::Fermo,
                    Some(m) => {
                        let mut q = [0.0; 4];
                        let mut m = m.split('/');
                        for q in &mut q {
                            *q = f32::leggi(m.next()?)?;
                        }
                        Come::Curva(q)
                    }
                };
                v.punti.push(Punto { t, v: w, come });
            }
            v.punti.sort_by_key(|p| p.t);
            o.metti(Par::di(n)?, v);
        }
        Some(o)
    }
}

/// La velocità: coppie (tempo del pezzo, tempo della ripresa), in ordine. Vuota = com'è stata girata. Fuori dalle
/// coppie continua la velocità dell'ultimo tratto.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mappa(pub Vec<(Tempo, Tempo)>);

impl Mappa {
    /// Una velocità sola: `per` su `su` (1, 2 = metà; negativa = al contrario).
    pub fn costante(per: i64, su: i64) -> Mappa {
        let g = 3600 * crate::SECONDO;
        Mappa(alloc::vec![(0, 0), (g * su.max(1), g * per)])
    }
    /// Da dove a dove si può andare restando dentro una ripresa lunga `lunga` (0 = non finisce mai).
    pub fn corsa(&self, lunga: Tempo) -> (Tempo, Tempo) {
        const LONTANO: Tempo = Tempo::MAX / 4;
        let v = &self.0;
        let (Some(a), Some(z), true) = (v.first(), v.last(), lunga > 0) else {
            return if lunga > 0 { (0, lunga) } else { (-LONTANO, LONTANO) };
        };
        // Il primo e l'ultimo tratto continuano come sono; un fermo immagine non finisce mai.
        let fino = |p: &(Tempo, Tempo), q: &(Tempo, Tempo), da: &(Tempo, Tempo), dopo: bool| match q.1 - p.1 {
            0 => if dopo { LONTANO } else { -LONTANO },
            dy => da.0 + ((if (dy > 0) == dopo { lunga } else { 0 } - da.1) as i128 * (q.0 - p.0) as i128 / dy as i128) as Tempo,
        };
        (fino(a, v.get(1).unwrap_or(a), a, false), fino(&v[v.len().saturating_sub(2)], z, z, true))
    }
    /// Il tempo della ripresa quando il pezzo è a `t`.
    pub fn a(&self, t: Tempo) -> Tempo {
        let v = &self.0;
        if v.len() < 2 {
            return v.first().map_or(t, |p| p.1);
        }
        let i = v.partition_point(|p| p.0 <= t).clamp(1, v.len() - 1);
        let ((x0, y0), (x1, y1)) = (v[i - 1], v[i]);
        y0 + ((t - x0) as i128 * (y1 - y0) as i128).div_euclid((x1 - x0).max(1) as i128) as i64
    }
}

impl Campo for Mappa {
    fn scrivi(&self, o: &mut String) {
        for (i, (a, b)) in self.0.iter().enumerate() {
            let _ = write!(o, "{}{a}:{b}", if i > 0 { "," } else { "" });
        }
    }
    fn leggi(s: &str) -> Option<Self> {
        let v: Vec<(Tempo, Tempo)> = s.split(',').map(|p| p.split_once(':').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))).collect::<Option<_>>()?;
        v.windows(2).all(|w| w[0].0 < w[1].0).then_some(Mappa(v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SECONDO;

    #[test]
    fn si_scrivono_e_si_rileggono() {
        let mut v = Valori::default();
        v.fissa(Par::Opacita, 0.5);
        let mut k = Valore { fisso: -6.0, punti: Vec::new() };
        k.punta(SECONDO, 0.0);
        k.punta(0, -60.0);
        k.punti[0].come = Come::Curva([0.4, 0.0, 0.2, 1.0]);
        v.metti(Par::Volume, k);
        let mut s = String::new();
        v.scrivi(&mut s);
        assert_eq!(s, "op 0.5|vol -6;0:-60:0.4/0/0.2/1;254016000000:0");
        assert_eq!(Valori::leggi(&s), Some(v.clone()));
        assert_eq!(v.a(Par::Volume, 2 * SECONDO), 0.0);
        assert!(v.a(Par::Volume, SECONDO / 2) > -30.0);
        v.fissa(Par::Opacita, 1.0);
        assert!(v.di(Par::Opacita).is_none());
        assert!(Valori::leggi("op nan").is_none() && Valori::leggi("boh 1").is_none());
    }

    #[test]
    fn velocita() {
        let m = Mappa::costante(1, 2);
        assert_eq!((m.a(0), m.a(SECONDO), m.a(-SECONDO)), (0, SECONDO / 2, -SECONDO / 2));
        assert_eq!(Mappa::costante(-1, 1).a(SECONDO), -SECONDO);
        let r = Mappa(alloc::vec![(0, 0), (100, 100), (200, 100), (300, 400)]);
        assert_eq!([50, 150, 250, 400].map(|t| r.a(t)), [50, 100, 250, 700]);
        let mut s = String::new();
        r.scrivi(&mut s);
        assert_eq!(Mappa::leggi(&s), Some(r));
        assert!(Mappa::leggi("5:1,2:3").is_none());
    }
}
