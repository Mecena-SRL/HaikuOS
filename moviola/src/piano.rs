//! Che cosa si vede e che cosa si sente in un istante del film: quali pezzi, a che punto della loro ripresa, dove e quanto.
//! Chi disegna sullo schermo, chi esporta e chi mescola il suono partono tutti da qui: così esce uguale.
use crate::film::{Film, Id, Passaggio, Pezzo, Ripresa, Serie, Traccia};
use crate::tempo::Tempo;
use crate::valori::Par;
use alloc::{collections::BTreeMap, vec::Vec};

/// Un'immagine da comporre. Vengono in ordine, dal basso.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strato {
    pub pezzo: Id,
    /// L'istante della ripresa. Può cadere fuori (un passaggio senza code): allora vale il suo primo o ultimo fotogramma.
    pub quando: Tempo,
    /// Da un punto dell'immagine (`u`, `v` da 0 a 1) al quadro, in altezze del quadro dal suo centro:
    /// `x = m[0]·u + m[1]·v + m[2]`, `y = m[3]·u + m[4]·v + m[5]`.
    pub m: [f32; 6],
    /// Ciò che si vede dell'immagine (sinistra, alto, destra, basso) e dove può stare nel quadro, da 0 a 1.
    pub ritaglio: [f32; 4],
    pub finestra: [f32; 4],
    /// Quanto copre, da 0 a 1.
    pub quanto: f32,
    /// In una dissolvenza: si somma a quello prima di lui, che sta lasciando il posto.
    pub somma: bool,
    /// Un colore (r, g, b) e quanto ci si va, da 0 a 1: il passaggio attraverso il nero.
    pub tinta: [f32; 4],
}

/// Un pezzo che si vede o si sente, fra due istanti della sequenza.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tratto {
    pub pezzo: Id,
    pub da: Tempo,
    pub a: Tempo,
}

/// Un passaggio aperto: chi, da quando a quando.
struct Aperto<'a> {
    p: &'a Passaggio,
    da: Tempo,
    a: Tempo,
}

impl Film {
    /// Le tracce di una specie che si vedono o si sentono, col loro posto.
    fn vive(&self, serie: Id, camera: Id, specie: &str) -> BTreeMap<Id, i32> {
        let v: Vec<_> = self.tutti::<Traccia>().filter(|(i, t)| t.serie == serie && t.specie == specie && (camera == 0 || camera == *i)).collect();
        let sola = v.iter().any(|(_, t)| t.sola);
        v.iter().filter(|(_, t)| !t.muta && (t.sola || !sola)).map(|(i, t)| (*i, t.posto)).collect()
    }
    /// I passaggi che toccano il tratto da `da` ad `a`.
    fn aperti(&self, da: Tempo, a: Tempo) -> Vec<Aperto<'_>> {
        let dove = |(_, p)| -> Option<Aperto> {
            let p: &Passaggio = p;
            let t = self.get::<Pezzo>(p.entra).map(|x| x.a).or(self.get::<Pezzo>(p.esce).map(Pezzo::fine))?;
            Some(Aperto { p, da: t - p.avanti, a: t + p.dopo })
        };
        self.tutti::<Passaggio>().filter_map(dove).filter(|x| x.da < a && da < x.a).collect()
    }

    /// Le immagini di una sequenza all'istante `t`. `camera`: solo quella traccia (0 = tutte).
    pub fn strati(&self, serie: Id, camera: Id, t: Tempo) -> Vec<Strato> {
        let Some(s) = self.get::<Serie>(serie) else { return Vec::new() };
        let (vive, aperti) = (self.vive(serie, camera, "v"), self.aperti(t, t + 1));
        let mut v = Vec::new();
        for (id, p) in self.tutti::<Pezzo>().filter(|(_, p)| !p.spento && p.alternativa == 0) {
            let Some(posto) = vive.get(&p.traccia) else { continue };
            let passo = aperti.iter().find(|x| x.p.esce == id || x.p.entra == id);
            if !(p.a <= t && t < p.fine()) && passo.is_none() {
                continue;
            }
            let entra = passo.is_some_and(|x| x.p.entra == id);
            if let Some(x) = self.strato(s, id, p, t, passo.map(|x| (x.p, (t - x.da) as f32 / (x.a - x.da) as f32, entra))) {
                v.push((*posto, entra, x));
            }
        }
        v.sort_by_key(|x| (x.0, x.1));
        v.into_iter().map(|x| x.2).collect()
    }

    fn strato(&self, s: &Serie, id: Id, p: &Pezzo, t: Tempo, passo: Option<(&Passaggio, f32, bool)>) -> Option<Strato> {
        let d = p.dentro(t);
        let val = |x| p.valori.a(x, d);
        let quadro = s.larga.max(1) as f32 / s.alta.max(1) as f32;
        // Quant'è larga per ogni altezza, e quant'è alta rispetto al quadro se la si lascia com'è.
        let (forma, alta) = match (self.get::<Ripresa>(p.fonte), self.get::<Serie>(p.fonte)) {
            (Some(r), _) if r.larga > 0 && r.alta > 0 => (r.larga as f32 / r.alta as f32, r.alta as f32 / s.alta.max(1) as f32),
            (_, Some(q)) if q.larga > 0 && q.alta > 0 => (q.larga as f32 / q.alta as f32, q.alta as f32 / s.alta.max(1) as f32),
            _ => (quadro, 1.0),
        };
        let h = match p.adatta {
            0 => (quadro / forma).min(1.0),
            1 => (quadro / forma).max(1.0),
            _ => alta,
        };
        let mut o = Strato { pezzo: id, quando: p.quando(t), m: [0.0; 6], ritaglio: [val(Par::Sinistra), val(Par::Alto), 1.0 - val(Par::Destra), 1.0 - val(Par::Basso)], finestra: [0.0, 0.0, 1.0, 1.0], quanto: val(Par::Opacita) * appare(p, t), somma: false, tinta: [0.0; 4] };
        let (mut x, mut scala) = (val(Par::X), 1.0);
        if let Some((q, u, entra)) = passo {
            let (due, va) = (q.esce != 0 && q.entra != 0, if entra { u } else { 1.0 - u });
            match q.tipo.as_str() {
                "nero" | "colore" => {
                    // In due metà: chi esce ci arriva, chi entra ne viene.
                    let via = if due { 2.0 * va - 1.0 } else { va };
                    if via < 0.0 || (via == 0.0 && due && !entra) {
                        return None;
                    }
                    let c = if q.tipo == "nero" { [0.0; 3] } else { colore(&q.dati) };
                    o.tinta = [c[0], c[1], c[2], 1.0 - via];
                }
                "tendina" if entra => o.finestra[2] = u,
                "tendina" if !due => o.finestra[0] = u,
                "scorre" => x += if entra { 1.0 - u } else { -u } * quadro,
                "cresce" if entra => (scala, o.quanto) = (0.5 + 0.5 * u, o.quanto * u),
                "tendina" => {}
                "cresce" if due => {}
                _ => (o.quanto, o.somma) = (o.quanto * va, due && entra),
            }
        }
        let (sn, cs) = giro(val(Par::Giro));
        let (sx, sy, px, py) = (val(Par::ScalaX) * scala, val(Par::ScalaY) * scala, val(Par::PernoX), val(Par::PernoY));
        // Prima la grandezza e il giro attorno al perno, poi lo spostamento.
        let (l, a) = (forma * h, h);
        let (dx, dy) = ((-l / 2.0 - px) * sx, (-a / 2.0 - py) * sy);
        o.m = [cs * sx * l, -sn * sy * a, cs * dx - sn * dy + px + x, sn * sx * l, cs * sy * a, sn * dx + cs * dy + py + val(Par::Y)];
        Some(o)
    }

    /// I pezzi di una sequenza fra `da` e `a`, coi passaggi ai capi: `v` immagini, `a` suoni.
    pub fn tratti(&self, serie: Id, camera: Id, specie: &str, da: Tempo, a: Tempo) -> Vec<Tratto> {
        let (vive, aperti) = (self.vive(serie, camera, specie), self.aperti(da, a));
        let mut v = Vec::new();
        for (id, p) in self.tutti::<Pezzo>().filter(|(_, p)| !p.spento && p.alternativa == 0 && vive.contains_key(&p.traccia)) {
            let (mut x, mut y) = (p.a, p.fine());
            for q in &aperti {
                x = if q.p.entra == id { x.min(q.da) } else { x };
                y = if q.p.esce == id { y.max(q.a) } else { y };
            }
            if x < a && da < y {
                v.push(Tratto { pezzo: id, da: x.max(da), a: y.min(a) });
            }
        }
        v
    }

    /// Quanto forte esce un pezzo di suono a sinistra e a destra (1 = com'è): volumi, pan, apparire e sparire, passaggi.
    pub fn forza(&self, pezzo: Id, t: Tempo) -> [f32; 2] {
        let Some(p) = self.get::<Pezzo>(pezzo) else { return [0.0; 2] };
        let (zero, d) = (Default::default(), p.dentro(t));
        let di = self.get::<Traccia>(p.traccia).map_or(&zero, |x| &x.valori);
        let mut g = decibel(p.valori.a(Par::Volume, d) + di.a(Par::Volume, t)) * appare(p, t);
        for q in self.aperti(t, t + 1).iter().filter(|q| q.p.esce == pezzo || q.p.entra == pezzo) {
            // Un quarto di giro: insieme i due suoni restano forti uguale.
            let (esce, entra) = { let (s, c) = giro(90.0 * (t - q.da) as f32 / (q.a - q.da) as f32); (c, s) };
            g *= if q.p.entra == pezzo { entra } else { esce };
        }
        let pan = (p.valori.a(Par::Pan, d) + di.a(Par::Pan, t)).clamp(-1.0, 1.0);
        [g * (1.0 - pan).min(1.0), g * (1.0 + pan).min(1.0)]
    }
}

/// Quanto è già apparso, e quanto non è ancora sparito.
fn appare(p: &Pezzo, t: Tempo) -> f32 {
    let u = |fatto: Tempo, tutto: Tempo, come: f32| {
        let u = if tutto > 0 { (fatto as f32 / tutto as f32).clamp(0.0, 1.0) } else { 1.0 };
        u + come * u * (1.0 - u)
    };
    u(t - p.a, p.entra, p.entra_come) * u(p.fine() - t, p.esce, p.esce_come)
}

/// `rgb=0.9 0.9 0.9`; bianco se non lo dice.
fn colore(dati: &str) -> [f32; 3] {
    let mut c = [1.0; 3];
    if let Some(v) = dati.lines().find_map(|r| r.strip_prefix("rgb=")) {
        c.iter_mut().zip(v.split(' ')).for_each(|(c, v)| *c = v.parse().unwrap_or(1.0));
    }
    c
}

/// Seno e coseno di un angolo in gradi.
pub fn giro(gradi: f32) -> (f32, f32) {
    let q = (gradi / 90.0) as i32 as f32;
    let r = (gradi - q * 90.0) * (core::f32::consts::PI / 180.0);
    let x = r * r;
    let s = r * (1.0 - x / 6.0 * (1.0 - x / 20.0 * (1.0 - x / 42.0 * (1.0 - x / 72.0))));
    let c = 1.0 - x / 2.0 * (1.0 - x / 12.0 * (1.0 - x / 30.0 * (1.0 - x / 56.0 * (1.0 - x / 90.0))));
    match (q as i32).rem_euclid(4) {
        0 => (s, c),
        1 => (c, -s),
        2 => (-s, -c),
        _ => (-c, s),
    }
}

/// Da decibel a quante volte. Da −96 in giù è silenzio.
pub fn decibel(db: f32) -> f32 {
    if db <= -96.0 {
        return 0.0;
    }
    let e = db.min(60.0) * (core::f32::consts::LOG2_10 / 20.0);
    let n = e as i32 - (e < 0.0) as i32;
    let x = (e - n as f32) * core::f32::consts::LN_2;
    let m = 1.0 + x * (1.0 + x / 2.0 * (1.0 + x / 3.0 * (1.0 + x / 4.0 * (1.0 + x / 5.0 * (1.0 + x / 6.0)))));
    m * f32::from_bits(((127 + n) as u32) << 23)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{film::Campo, valori::Valori, Cadenza};

    fn vicino(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4 * b.abs().max(1.0)
    }

    #[test]
    fn i_conti() {
        for (g, s, c) in [(0.0, 0.0, 1.0), (30.0, 0.5, 0.866_025_4), (90.0, 1.0, 0.0), (135.0, 0.707_106_77, -0.707_106_77), (-90.0, -1.0, 0.0), (180.0, 0.0, -1.0), (270.0, -1.0, 0.0), (-30.0, -0.5, 0.866_025_4)] {
            let (x, y) = giro(g);
            assert!(vicino(x, s) && vicino(y, c), "{g}: {x} {y}");
        }
        for (d, g) in [(0.0, 1.0), (20.0, 10.0), (-20.0, 0.1), (-6.0, 0.501_187), (-60.0, 0.001), (12.0, 3.981_07), (-96.0, 0.0)] {
            assert!((decibel(d) - g).abs() < 1e-4 * g.max(0.01), "{d}: {}", decibel(d));
        }
    }

    #[test]
    fn che_cosa_si_vede() {
        let k = Cadenza::default();
        let f = |n| k.da(n);
        let mut film = Film::nuovo("Prova", Serie { larga: 1920, alta: 1080, ..Default::default() });
        let s = film.titolo().serie;
        let v = film.prima(s);
        let r = film.metti(Ripresa { lunga: f(500), larga: 1440, alta: 1080, ..Default::default() });
        let uno = film.metti(Pezzo { traccia: v, lungo: f(100), fonte: r, da: f(50), ..Default::default() });
        let due = film.metti(Pezzo { traccia: v, a: f(100), lungo: f(100), fonte: r, ..Default::default() });
        // Un 4:3 in un 16:9 entra tutto, al centro.
        let q = film.strati(s, 0, f(10));
        assert!(q.len() == 1 && q[0].pezzo == uno && q[0].quando == f(60) && q[0].quanto == 1.0);
        assert!(q[0].m.iter().zip([4.0 / 3.0, 0.0, -2.0 / 3.0, 0.0, 1.0, -0.5]).all(|(a, b)| vicino(*a, b)), "{:?}", q[0].m);
        assert!(film.strati(s, 0, f(200)).is_empty());
        // Una dissolvenza: a metà, metà e metà; chi entra comincia prima del suo inizio.
        let p = film.metti(Passaggio { esce: uno, entra: due, avanti: f(10), dopo: f(10), ..Default::default() });
        let q = film.strati(s, 0, f(100));
        assert_eq!(q.iter().map(|x| (x.pezzo, x.quando, x.quanto, x.somma)).collect::<Vec<_>>(), [(uno, f(150), 0.5, false), (due, 0, 0.5, true)]);
        assert_eq!(film.strati(s, 0, f(95))[1].quando, f(-5));
        assert_eq!((film.strati(s, 0, f(89)).len(), film.strati(s, 0, f(110)).len()), (1, 1));
        // Attraverso il nero se ne vede sempre uno solo.
        film.cambia::<Passaggio>(p).unwrap().tipo = "nero".into();
        let q = [95, 100, 105].map(|t| film.strati(s, 0, f(t)));
        assert!(q.iter().map(|x| (x.len(), x[0].pezzo, x[0].tinta[3])).eq([(1, uno, 0.5), (1, due, 1.0), (1, due, 0.5)]), "{q:?}");
        // Grandezza, giro e posto: l'angolo in alto a sinistra gira attorno al centro.
        let x = film.cambia::<Pezzo>(uno).unwrap();
        x.valori = Valori::leggi("x 0.25|sx 0.5|sy 0.5|giro 90").unwrap();
        let m = film.strati(s, 0, f(10))[0].m;
        assert!(vicino(m[2], 0.5) && vicino(m[5], -1.0 / 3.0), "{m:?}");
        // Spenta la traccia non si vede niente.
        film.cambia::<Traccia>(v).unwrap().muta = true;
        assert!(film.strati(s, 0, f(10)).is_empty());
    }

    #[test]
    fn che_cosa_si_sente() {
        let f = |n| Cadenza::default().da(n);
        let mut film = Film::nuovo("Prova", Serie::default());
        let s = film.titolo().serie;
        let a = film.tracce(s)[1].0;
        let uno = film.metti(Pezzo { traccia: a, lungo: f(100), entra: f(10), ..Default::default() });
        let due = film.metti(Pezzo { traccia: a, a: f(100), lungo: f(100), valori: Valori::leggi("vol -20|pan 1").unwrap(), ..Default::default() });
        assert_eq!(film.tratti(s, 0, "a", f(90), f(110)).len(), 2);
        assert_eq!(film.tratti(s, 0, "a", f(90), f(100)), [Tratto { pezzo: uno, da: f(90), a: f(100) }]);
        assert!(vicino(film.forza(uno, f(5))[0], 0.5) && vicino(film.forza(uno, f(50))[0], 1.0));
        assert!(film.forza(due, f(150))[0] == 0.0 && vicino(film.forza(due, f(150))[1], 0.1));
        // Nel passaggio si sentono insieme, e la forza non cala.
        film.cambia::<Pezzo>(due).unwrap().valori = Valori::default();
        film.metti(Passaggio { esce: uno, entra: due, avanti: f(10), dopo: f(10), ..Default::default() });
        assert_eq!(film.tratti(s, 0, "a", f(90), f(100)).len(), 2);
        for t in [90, 95, 100, 107] {
            let (x, y) = (film.forza(uno, f(t))[0], film.forza(due, f(t))[0]);
            assert!(vicino(x * x + y * y, 1.0), "{t}: {x} {y}");
        }
        // Una traccia da sola fa tacere le altre.
        let m = film.tracce(s)[2].0;
        film.cambia::<Traccia>(m).unwrap().sola = true;
        assert!(film.tratti(s, 0, "a", 0, f(200)).is_empty());
    }
}
