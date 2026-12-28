//! Formati e lettura delle immagini, contro gli stessi conti scritti a parte coi float a 64 bit.
mod carta;
#[path = "../../hgpu/tests/exec/mod.rs"]
mod exec;

use carta::{casuale, fra};
use h3d::formati::{Formato, Numeri};
use h3d::immagini::*;
use h3d::parola::Parola;
use h3d::programmi::U;
use haiku_gpu::opt::tune;
use haiku_gpu::typed::Shader;
use haiku_gpu::{cpu, jit};

const fn formato(canali: [(u8, u8); 4], numeri: Numeri) -> Formato {
    Formato { canali, numeri }
}
const fn pari(n: u8, quanti: u8) -> [(u8, u8); 4] {
    let mut c = [(0, 0); 4];
    let mut k = 0;
    while k < quanti {
        c[k as usize] = (n * k, n);
        k += 1;
    }
    c
}
use Numeri::*;
const FORMATI: [Formato; 25] = [
    Formato::RGBA8,
    Formato::BGRA8,
    Formato::RGBA8_SRGB,
    formato(pari(8, 4), Snorm),
    formato(pari(8, 4), Uint),
    formato(pari(8, 4), Sint),
    formato(pari(8, 1), Unorm),
    formato(pari(8, 2), Unorm),
    formato([(11, 5), (5, 6), (0, 5), (0, 0)], Unorm),
    formato([(10, 5), (5, 5), (0, 5), (15, 1)], Unorm),
    formato([(0, 10), (10, 10), (20, 10), (30, 2)], Unorm),
    formato([(0, 10), (10, 10), (20, 10), (30, 2)], Uint),
    formato([(0, 11), (11, 11), (22, 10), (0, 0)], Float),
    formato(pari(16, 1), Float),
    formato(pari(16, 2), Float),
    formato(pari(16, 4), Float),
    formato(pari(16, 4), Unorm),
    formato(pari(16, 4), Snorm),
    formato(pari(16, 2), Sint),
    formato(pari(32, 1), Float),
    formato(pari(32, 4), Float),
    formato(pari(32, 2), Uint),
    formato([(4, 4), (8, 4), (12, 4), (0, 4)], Unorm),
    formato([(11, 5), (6, 5), (1, 5), (0, 1)], Unorm),
    formato([(0, 9), (9, 9), (18, 9), (0, 0)], Condiviso),
];

/// Il valore di un canale dai suoi bit.
fn valore(f: &Formato, k: usize, w: &[u32]) -> f64 {
    let (da, n) = (f.canali[k].0 as usize, f.canali[k].1 as u32);
    if n == 0 {
        return (k == 3) as u32 as f64;
    }
    let v = (w[da / 32] as u64 >> (da % 32) & ((1u64 << n) - 1)) as i64;
    let col = if v >> (n - 1) != 0 { v - (1 << n) } else { v };
    let massimo = ((1u64 << n) - 1) as f64;
    // Un float piccolo: segno, 5 bit di esponente, e il resto.
    let piccolo = |v: i64, coda: u32| {
        let (e, m) = (v >> coda & 31, (v & ((1 << coda) - 1)) as f64 / (1u64 << coda) as f64);
        match e {
            0 => m * 2f64.powi(-14),
            31 => if m == 0.0 { f64::INFINITY } else { f64::NAN },
            _ => (1.0 + m) * 2f64.powi(e as i32 - 15),
        }
    };
    match f.numeri {
        Uint => v as f64,
        Sint => col as f64,
        Unorm => v as f64 / massimo,
        Srgb if k == 3 => v as f64 / massimo,
        Srgb => {
            let c = v as f64 / massimo;
            if c < 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        }
        Snorm => (col as f64 / ((1u64 << (n - 1)) - 1) as f64).max(-1.0),
        Float if n == 32 => f32::from_bits(v as u32) as f64,
        Float if n == 16 => if v >> 15 != 0 { -piccolo(v, 10) } else { piccolo(v, 10) },
        Float => piccolo(v, n - 5),
        Condiviso => v as f64 * 2f64.powi((w[0] >> 27) as i32 - 24),
    }
}

/// Lo stesso programma interpretato e compilato: stessi bit, moltiplicando e sommando come sa fare ogni livello.
fn esegui(p: &Shader, params: &[u32], bufs: &[&[u32]], fuori: usize, fili: u32) -> Vec<u32> {
    let c = p.code().unwrap();
    let giro = |f: &dyn Fn(&mut [&mut [u32]])| {
        let mut b: Vec<Vec<u32>> = bufs.iter().map(|b| b.to_vec()).chain([vec![0; fuori]]).collect();
        f(&mut b.iter_mut().map(|b| &mut b[..]).collect::<Vec<_>>());
        b.pop().unwrap()
    };
    for l in exec::levels() {
        let come = tune(c, jit::target(l)).unwrap();
        let lento = giro(&|b| cpu::run_code(come.code(), params, b, fili).unwrap());
        assert_eq!(giro(&|b| exec::Exec::new(c, l).run(params, b, 0, fili).unwrap()), lento, "{l:?}");
    }
    giro(&|b| cpu::run_code(c, params, b, fili).unwrap())
}

/// Un gradino degli 8 bit di sRGB, vicino a questa luce.
fn gradino(vero: f64) -> f64 {
    (2.275 * vero.abs().powf(1.4 / 2.4)).max(1.0 / 12.92) / 255.0
}
/// Quanto può sbagliare una lettura. La curva di sRGB la segue un polinomio: mai oltre il 6% di un gradino.
fn errore(f: &Formato, canale: usize, vero: f64) -> f64 {
    vero.abs() * 3e-6 + if f.numeri == Srgb && canale < 3 { 0.06 * gradino(vero) } else { 0.0 }
}

/// Un colore scritto è il più vicino che il formato sa tenere, e si rilegge uguale. I float a 10 e 11 bit si tagliano, come in DirectX
/// (dopo l'arrotondamento a 16).
#[test]
fn formati() {
    let mut s = 0x7777_1234_abcd_0001;
    for f in FORMATI.into_iter().filter(|f| f.numeri != Condiviso) {
        let intero = matches!(f.numeri, Uint | Sint);
        let n = 4096;
        let ingresso: Vec<u32> = (0..n * 4)
            .map(|i| match (f.numeri, i / 4 % 8) {
                (Uint | Sint, 0) => casuale(&mut s),
                (Uint, _) => casuale(&mut s) >> (casuale(&mut s) % 32),
                (Sint, _) => (casuale(&mut s) as i32 >> (casuale(&mut s) % 32)) as u32,
                (_, 0) => fra(&mut s, -2.0, 2.0).to_bits(),
                (Float, k) => (fra(&mut s, -2.0, 2.0) * 2f32.powi(k as i32 * 5 - 20)).to_bits(),
                _ => fra(&mut s, 0.0, 1.0).to_bits(),
            })
            .collect();
        let parole = f.parole();
        let p = Shader::write(64, |g| {
            let (da, a) = (g.buf(0), g.buf(1));
            let i = g.gid();
            let w: Vec<_> = f.scrivi(g, [0, 1, 2, 3].map(|k| da.at(i * 4 + k)), 15).into_iter().map(|w| w.0).collect();
            w.iter().enumerate().for_each(|(k, w)| a.put(i * 8 + k as u32, *w));
            f.leggi(g, &w).into_iter().enumerate().for_each(|(k, v)| a.put(i * 8 + 4 + k as u32, v));
        });
        for (i, w) in esegui(&p, &[], &[&ingresso], n * 8, n as u32).chunks(8).enumerate() {
            for k in 0..4 {
                let letto = if f.numeri == Uint { w[4 + k] as f64 } else if f.numeri == Sint { w[4 + k] as i32 as f64 } else { f32::from_bits(w[4 + k]) as f64 };
                let vero = valore(&f, k, &w[..parole as usize]);
                assert!(letto == vero || (letto - vero).abs() <= errore(&f, k, vero) || letto.is_nan() && vero.is_nan(), "{f:?} {k}: legge {letto} invece di {vero}");
                let bit = f.canali[k].1 as u32;
                if bit == 0 || vero.is_infinite() {
                    continue;
                }
                let v = ingresso[i * 4 + k];
                let v = if f.numeri == Uint { v as f64 } else if f.numeri == Sint { v as i32 as f64 } else { f32::from_bits(v) as f64 };
                // I vicini: nessuno dei due è più vicino di quello scelto. La curva di sRGB sbaglia di un decimo di gradino, quanto
                // concede Direct3D: chi sta lì in mezzo può andare di qua o di là.
                let (da, m) = (f.canali[k].0 as u32, (1u64 << bit) - 1);
                let v = match f.numeri {
                    Unorm | Srgb => v.clamp(0.0, 1.0),
                    Snorm => v.clamp(-1.0, 1.0),
                    Float if bit < 16 => v.max(0.0),
                    _ => v,
                };
                for passo in [1, m] {
                    let mut altro = w[..parole as usize].to_vec();
                    let u = &mut altro[da as usize / 32];
                    let ora = *u as u64 >> (da % 32) & m;
                    *u = (*u as u64 & !(m << (da % 32)) | (ora + passo & m) << (da % 32)) as u32;
                    let lui = valore(&f, k, &altro);
                    // Dove i bit fanno il giro il vicino non c'è.
                    let salto = (lui - vero).abs() > vero.abs() * 1.1 + if intero { 1.0 } else { 0.51 };
                    if f.numeri == Float && bit < 16 {
                        let v = v * (1.0 + 1.0 / 2048.0) + 2f64.powi(-24);
                        assert!(vero <= v && (salto || lui.is_nan() || lui <= vero || lui > v * (1.0 - 1.0 / 1024.0) - 2f64.powi(-23)), "{f:?} {k}: {v} diventa {vero}, e non {lui}");
                        continue;
                    }
                    let largo = if f.numeri == Srgb && k < 3 { 0.2 * gradino(vero.max(lui)) } else { 1e-7 };
                    assert!(salto || lui.is_nan() || lui.is_infinite() || (v - vero).abs() <= (v - lui).abs() + largo, "{f:?} {k}: {v} diventa {vero}, ma {lui} è più vicino");
                }
            }
        }
    }
}

/// Il pixel `i` di un lato lungo `n`, anche fuori. Al bordo colorato non ce n'è.
fn dentro(i: i64, n: i64, b: Bordo) -> Option<i64> {
    let specchio = |i: i64| if i < 0 { -1 - i } else { i };
    Some(match b {
        Bordo::Ripete => i.rem_euclid(n),
        Bordo::Fermo => i.clamp(0, n - 1),
        Bordo::Specchio => n - 1 - specchio(i.rem_euclid(2 * n) - n),
        Bordo::SpecchioFermo => specchio(i).min(n - 1),
        Bordo::Colore => return Some(i).filter(|i| (0..n).contains(i)),
    })
}
/// Il centro di un pixel di una faccia, sul cubo di lato 2n: i numeri dispari da -n a n.
fn sul_cubo(faccia: u32, x: i64, y: i64, n: i64) -> [i64; 3] {
    let [s, t] = [x, y].map(|v| 2 * v + 1 - n);
    [[n, -t, -s], [-n, -t, s], [s, n, t], [s, -n, -t], [s, -t, n], [-s, -t, -n]][faccia as usize]
}

/// Un'immagine in memoria e la parte che se ne guarda, con le stesse letture rifatte a parte.
#[derive(Debug)]
struct Modello {
    f: Formato,
    volta: [u32; 4],
    forma: Forma,
    fila: bool,
    m: Misure,
    livelli: [u32; 2],
    fette: [u32; 2],
    bordo: [f32; 4],
}
/// Un punto da leggere. `cambia`: quanto cambia andando a destra e in giù; se no il livello è il primo numero.
#[derive(Clone, Copy, Debug)]
struct Punto {
    p: [f32; 4],
    cambia: [[f32; 3]; 2],
    piu: f32,
    minimo: f32,
    r: f32,
    sposta: [i32; 3],
}
/// Quanto conta ogni pixel, e dov'è: fetta, x e y. `None` è il bordo.
type Pesati = Vec<(f64, Option<(u32, [i64; 2])>)>;

impl Modello {
    fn a_caso(s: &mut u64, f: Formato, forma: Forma) -> Modello {
        let mut n = |q: u32| casuale(s) % q;
        let fila = forma != Forma::Solida && n(2) == 0;
        let mut lato = |q: usize| [1, 5, 8, 13, 64, 100][n(q as u32) as usize] + n(3);
        let lati = match forma {
            Forma::Riga => [lato(6), 1, 1],
            Forma::Solida => [lato(4), lato(4), lato(4)],
            Forma::Cubo => [lato(3); 3],
            _ => [lato(6), lato(6), 1],
        };
        let lati = if forma == Forma::Cubo { [lati[0], lati[0], 1] } else { lati };
        let livelli = 1 + n(lati.into_iter().max().unwrap().ilog2() + 1);
        let sei = if forma == Forma::Cubo { 6 } else { 1 };
        let quanti = if fila { 1 + n(3) } else { 1 } * sei;
        let prima = if forma == Forma::Solida { 0 } else { n(3) };
        let da = n(livelli);
        let m = Misure { lati, livelli, strati: if forma == Forma::Solida { 1 } else { prima + quanti + n(2) }, campioni: 1, parole: f.parole() };
        let volta = if n(3) == 0 { [(); 4].map(|_| n(6)) } else { [0, 1, 2, 3] };
        let guarda = 1 + n(livelli - da);
        let fette = if forma == Forma::Solida { [0, m.lati(da)[2]] } else { [prima, quanti] };
        Modello { f, volta, forma, fila, m, livelli: [da, guarda], fette, bordo: [(); 4].map(|_| fra(s, 0.0, 1.0)) }
    }
    fn come(&self, intera: bool) -> u32 {
        come(&self.f, self.m.parole * 4, self.volta, self.livelli[1] == 1, intera).unwrap()
    }
    /// Pixel a caso, con numeri che si possono confrontare.
    fn memoria(&self, s: &mut u64, da: u32) -> Vec<u32> {
        let sistema = |w: u32, s: &mut u64| match (self.f.numeri, self.f.canali[0].1) {
            (Float, 32) => fra(s, -4.0, 4.0).to_bits(),
            (Float, 16) => w & 0x83FF_83FF | 0x3C00_3C00,
            (Float, _) => w & 0x0FC3_F03F | 15 << 6 | 15 << 17 | 15 << 27,
            (Condiviso, _) => w & 0x07FF_FFFF | 15 << 27,
            _ => w,
        };
        (0..da as u64 + self.m.livello(self.m.livelli)).map(|k| { let w = casuale(s); if k < da as u64 { w } else { sistema(w, s) } }).collect()
    }
    /// Da che parola comincia un pixel: la regola scritta in `immagini.rs`, rifatta.
    fn dove(&self, da: u32, l: u32, fetta: u32, [x, y]: [i64; 2]) -> usize {
        let l = self.livelli[0] + l;
        let blocchi = |l: u32| { let [a, b, _] = self.m.lati(l).map(|v| v as usize); (a.div_ceil(8).max(2), b.div_ceil(8)) };
        let fette = |l: u32| if self.forma == Forma::Solida { self.m.lati(l)[2] } else { self.m.strati * self.m.campioni } as usize;
        let prima: usize = (0..l).map(|l| blocchi(l).0 * blocchi(l).1 * 64 * fette(l)).sum();
        let ((largo, alto), fetta, x, y) = (blocchi(l), (self.fette[0] * self.m.campioni + fetta) as usize, x as usize, y as usize);
        da as usize + (prima + fetta * largo * alto * 64 + (y / 8 * largo + x / 8) * 64 + y % 8 * 8 + x % 8) * self.m.parole as usize
    }
    fn lati(&self, l: u32) -> [i64; 3] {
        self.m.lati(self.livelli[0] + l).map(|v| v as i64)
    }
    /// I canali di un pixel o del bordo, prima di cambiarli di posto.
    fn pixel(&self, mem: &[u32], da: u32, l: u32, q: Option<(u32, [i64; 2])>) -> [f64; 4] {
        let Some((fetta, p)) = q else { return core::array::from_fn(|k| if self.f.canali[k].1 == 0 { (k == 3) as u32 as f64 } else { self.bordo[k] as f64 }) };
        let i = self.dove(da, l, fetta, p);
        core::array::from_fn(|k| valore(&self.f, k, &mem[i..][..self.m.parole as usize]))
    }
    fn volta(&self, c: [f64; 4]) -> [f64; 4] {
        self.volta.map(|k| if k < 4 { c[k as usize] } else { (k - 4) as f64 })
    }

    /// Il punto su una faccia, o sull'immagine com'è, e la fetta.
    fn posto(&self, q: &Punto) -> ([f64; 3], u32, [[f64; 3]; 2]) {
        let p = q.p.map(|v| v as f64);
        let cambia = q.cambia.map(|c| c.map(|v| v as f64));
        let strato = |v: f64, n: u32| v.round_ties_even().clamp(0.0, n as f64 - 1.0) as u32;
        if self.forma != Forma::Cubo {
            let quale = if self.forma == Forma::Riga { p[1] } else { p[2] };
            return ([p[0], p[1], p[2]], if self.fila { strato(quale, self.fette[1]) } else { 0 }, cambia);
        }
        let lungo = [0, 1, 2].map(|k| p[k].abs());
        let asse = if lungo[2] >= lungo[0] && lungo[2] >= lungo[1] { 2 } else if lungo[1] >= lungo[0] { 1 } else { 0 };
        let faccia = asse as u32 * 2 + (p[asse] < 0.0) as u32;
        let su = |d: [f64; 3]| {
            let [x, y, z] = d.map(|v| v / d[asse].abs());
            let (s, t) = [(-z, -y), (z, -y), (x, z), (x, -z), (x, -y), (-x, -y)][faccia as usize];
            [s * 0.5 + 0.5, t * 0.5 + 0.5, 0.0]
        };
        let qui = su([p[0], p[1], p[2]]);
        let cambia = cambia.map(|c| { let v = su([0, 1, 2].map(|k| p[k] + c[k])); [0, 1, 2].map(|k| v[k] - qui[k]) });
        (qui, faccia + if self.fila { strato(p[3], self.fette[1] / 6) * 6 } else { 0 }, cambia)
    }
    /// Quanti pixel copre andando a destra, e in giù.
    fn copre(&self, q: &Punto, come: &Lettura) -> [f64; 2] {
        let (_, _, c) = self.posto(q);
        let lati = self.lati(0).map(|v| if come.pixel { 1.0 } else { v as f64 });
        let quanti = [1, 2, 3, 2][self.forma as usize];
        c.map(|c| (0..quanti).map(|k| (c[k] * lati[k]).powi(2)).sum::<f64>().sqrt())
    }
    /// Quanti punti può leggere chi guarda di sbieco.
    fn tanti(&self, livello: bool, come: &Lettura) -> f64 {
        let si = !livello && matches!(self.forma, Forma::Piana | Forma::Cubo) && !matches!(self.f.numeri, Uint | Sint);
        if si { come.tanti.max(1) as f64 } else { 1.0 }
    }
    /// I punti di cui si fa la media: di sbieco sono più d'uno. Niente se non è chiaro quanti.
    fn sbieco(&self, q: &Punto, livello: bool, come: &Lettura) -> Option<Vec<Punto>> {
        let tanti = self.tanti(livello, come);
        let [x, y] = self.copre(q, come);
        let lungo = x.max(y);
        let quanti = (lungo / x.min(y).max(1.0)).min(tanti) - 0.2;
        if tanti == 1.0 || quanti < 0.99 {
            return Some(vec![*q]);
        }
        if (quanti - quanti.round()).abs() < 1e-3 || (x - y).abs() < lungo * 1e-3 {
            return None;
        }
        let (n, passo) = (quanti.ceil(), q.cambia[(y > x) as usize]);
        let coordinate = if self.forma == Forma::Cubo { 3 } else { 2 };
        let p = |i: f64| core::array::from_fn(|k| if k < coordinate { (q.p[k] as f64 + passo[k] as f64 * (i / (n + 1.0) - 0.5)) as f32 } else { q.p[k] });
        Some((1..=n as u32).map(|i| Punto { p: p(i as f64), ..*q }).collect())
    }
    /// Quanto è rimpicciolita, dentro ai limiti del lettore e senza.
    fn lontana(&self, q: &Punto, livello: bool, come: &Lettura, limiti: [f32; 3]) -> [f64; 2] {
        let [x, y] = self.copre(q, come);
        let lungo = x.min(y).max(x.max(y) / self.tanti(livello, come));
        let mut libera = if livello { q.cambia[0][0] as f64 } else { lungo.log2() } + q.piu as f64;
        let mut l = libera;
        if come.limiti {
            libera += limiti[0] as f64;
            l = libera.clamp(limiti[1] as f64, limiti[2] as f64);
        }
        [l.max(q.minimo as f64), libera]
    }
    /// I pixel che contano per un punto di un livello. Niente se è troppo vicino al confine fra due.
    fn quali(&self, l: u32, q: &Punto, come: &Lettura, sfuma: bool) -> Option<Pesati> {
        let ((p, fetta, _), lati, cubo) = (self.posto(q), self.lati(l), self.forma == Forma::Cubo);
        let mut assi: Vec<Vec<(f64, Option<i64>)>> = Vec::new();
        for k in 0..[1, 2, 3, 2][self.forma as usize] {
            let u = p[k] * if come.pixel { 1.0 } else { lati[k] as f64 } + if cubo { 0 } else { q.sposta[k] } as f64 - if sfuma { 0.5 } else { 0.0 };
            if !sfuma && (u - u.round()).abs() < 1e-3 {
                return None;
            }
            let (i, t) = (u.floor() as i64, u - u.floor());
            let v = if sfuma { vec![(1.0 - t, i), (t, i + 1)] } else { vec![(1.0, i)] };
            // Oltre il bordo di una faccia ci si pensa dopo.
            assi.push(v.into_iter().map(|(p, i)| (p, if !cubo { dentro(i, lati[k], come.bordo[k]) } else if sfuma { Some(i) } else { Some(i.clamp(0, lati[k] - 1)) })).collect());
        }
        let uno = vec![(1.0, Some(0))];
        assi.resize(3, uno);
        let mut v: Pesati = Vec::new();
        for &(c, z) in &assi[2] {
            for &(b, y) in &assi[1] {
                for &(a, x) in &assi[0] {
                    let dove = (|| Some((if self.forma == Forma::Solida { z? as u32 } else { fetta }, [x?, y?])))();
                    v.push((a * b * c, dove));
                }
            }
        }
        if !cubo {
            return Some(v);
        }
        let n = lati[0];
        let fuori = |[x, y]: [i64; 2]| [x, y].iter().filter(|v| !(0..n).contains(v)).count();
        for (_, d) in v.iter_mut() {
            let (f, [x, y]) = d.unwrap();
            if fuori([x, y]) == 1 {
                // Piegando il bordo, ciò che esce di mezzo pixel scende di mezzo pixel sulla faccia accanto.
                let p = sul_cubo(f % 6, x, y, n).map(|v| if v.abs() > n { n * v.signum() } else if v.abs() == n { (n - 1) * v.signum() } else { v });
                *d = (0..6 * n * n).map(|k| ((k / (n * n)) as u32, [k % n, k / n % n])).find(|(f, [x, y])| sul_cubo(*f, *x, *y, n) == p).map(|(g, p)| (f / 6 * 6 + g, p));
                assert!(d.is_some());
            }
        }
        // All'angolo il quarto pixel non c'è: vale quanto gli altri tre insieme.
        if let Some(k) = v.iter().position(|(_, d)| fuori(d.unwrap().1) == 2) {
            let peso = v.remove(k).0 / 3.0;
            v.iter_mut().for_each(|v| v.0 += peso);
        }
        Some(v)
    }
}

fn passa(quale: u32, r: f64, d: f64) -> f64 {
    [false, r < d, r == d, r <= d, r > d, r != d, r >= d, true][quale as usize] as u32 as f64
}

/// Punti a caso di immagini di ogni forma, misura e formato, a ogni livello e fuori dai bordi: che chi scrive il programma sappia già
/// com'è l'immagine, o che lo dica la memoria, i bit sono gli stessi.
#[test]
fn letture() {
    let mut s = 0x5151_0101_2323_7777;
    let giri = std::env::var("GIRI").map_or(60, |g| g.parse().unwrap());
    let (mut visti, mut saltati, mut piu_punti) = (0, 0, 0);
    let forme = [Forma::Piana, Forma::Cubo, Forma::Solida, Forma::Riga];
    let bordi = [Bordo::Ripete, Bordo::Specchio, Bordo::Fermo, Bordo::Colore, Bordo::SpecchioFermo];
    for giro in 0..giri {
        let (f, forma) = (FORMATI[giro % FORMATI.len()], forme[casuale(&mut s) as usize % 4]);
        let intera = matches!(f.numeri, Uint | Sint);
        let m = Modello::a_caso(&mut s, f, forma);
        let mut uno = || casuale(&mut s) % 2 == 0;
        let (sfuma, sfuma_livelli, limiti, livello, tra_0_e_1, sposta) = ([uno(), uno()], uno(), uno(), uno(), uno(), uno());
        let pixel = !intera && forma == Forma::Piana && !m.fila && m.livelli[1] == 1 && casuale(&mut s) % 4 == 0;
        let mut bordo = [(); 3].map(|_| bordi[casuale(&mut s) as usize % 5]);
        if intera {
            // Un bordo di interi ha bisogno di numeri interi: lo guarda la prova dei pixel.
            bordo = bordo.map(|b| if b == Bordo::Colore { Bordo::Fermo } else { b });
        }
        if pixel {
            // Chi conta in pixel non può né ripetere né specchiare.
            bordo = bordo.map(|b| if matches!(b, Bordo::Ripete | Bordo::Specchio) { Bordo::Colore } else { b });
        }
        let tanti = if !pixel && casuale(&mut s) % 2 == 0 { casuale(&mut s) % 17 } else { 0 };
        let come = Lettura { bordo, sfuma, sfuma_livelli, confronta: Some(casuale(&mut s) % 8), pixel, limiti, tanti };
        let campo = casuale(&mut s) % 4;
        let da = DESCRITTA + LETTORE;
        let mut mem = m.memoria(&mut s, da);
        mem[..DESCRITTA as usize].copy_from_slice(&descrivi(&m.m, da, m.come(tra_0_e_1), m.livelli, m.fette));
        let limiti = [fra(&mut s, -1.0, 1.0), 0.3, m.livelli[1] as f32 - 0.6];
        mem[DESCRITTA as usize..][..8].copy_from_slice(&[[come.stato(), 0, 0, 0], m.bordo.map(f32::to_bits)].concat());
        mem[DESCRITTA as usize + 1..][..3].copy_from_slice(&limiti.map(f32::to_bits));
        let n = 256;
        let lati = m.lati(0).map(|v| v as f32);
        let mut caso = |a: f32, b: f32| fra(&mut s, a, b);
        let punti: Vec<Punto> = (0..n)
            .map(|_| {
                let mut p = [0, 1].map(|k| caso(-2.5, 3.5) * if pixel { lati[k] * 0.4 } else { 1.0 }).to_vec();
                p.extend([caso(-2.5, 3.5), caso(-0.5, 3.5)]);
                if forma == Forma::Cubo {
                    // Metà vicino agli spigoli, dove le facce si toccano.
                    let (k, vicino) = (caso(0.0, 3.0) as usize, caso(0.0, 1.0) < 0.5);
                    (0..3).for_each(|j| p[j] = caso(-1.0, 1.0));
                    if vicino {
                        p[k] = p[(k + 1) % 3] * caso(0.9, 1.1);
                    }
                }
                let largo = 2f32.powf(caso(-2.0, m.livelli[1] as f32));
                let mut cambia = [(); 2].map(|_| [0, 1, 2].map(|k| caso(-1.0, 1.0) * largo / if pixel { 1.0 } else { lati[k.min(1)] }));
                if livello {
                    cambia[0][0] = caso(-1.0, m.livelli[1] as f32 + 0.5);
                } else if tanti > 1 {
                    // Di sbieco: da una parte copre molto più che dall'altra.
                    let (quale, piu) = (caso(0.0, 2.0) as usize, 2f32.powf(caso(0.0, 8.0)));
                    cambia[quale] = cambia[quale].map(|v| v * piu);
                }
                let sposta = [(); 3].map(|_| if sposta { caso(-8.0, 8.0) as i32 } else { 0 });
                Punto { p: [p[0], p[1], p[2], p[3]], cambia, piu: caso(-0.5, 0.5), minimo: caso(-2.0, 1.0), r: caso(-0.2, 1.2), sposta }
            })
            .collect();
        const DATI: u32 = 16;
        let p = Shader::write(64, |g| {
            let (mem, dati, a, i) = (g.buf(0), g.buf(1), g.buf(2), g.gid());
            let (zero, resto) = (g.k(0u32), g.k(DESCRITTA));
            let k = |k: u32| dati.at(i * DATI + k);
            let v = |j: u32| k(j).bits::<f32>();
            let lontana = if livello { Lontana::Livello(v(4)) } else { Lontana::Cambia([[v(4), v(5), v(6)], [v(7), v(8), v(9)]]) };
            let sposta = sposta.then(|| [13, 14, 15].map(|j| k(j).bits::<i32>()));
            let d = Domanda { punto: [v(0), v(1), v(2), v(3)], lontana: Some(lontana), piu: Some(v(10)), minimo: Some(v(11)), sposta };
            for (n, (come_e, stato)) in [(Parola::Nota(m.come(tra_0_e_1)), Parola::Nota(come.stato())), (Parola::Viva(mem.at(2)), Parola::Viva(mem.at(resto)))].into_iter().enumerate() {
                let vista = Vista { g, mem, chi: mem, posto: zero, come: come_e, forma, fila: m.fila, intera };
                let lett = Lettore { stato, resto: Some((mem, resto)) };
                let mut v: Vec<U> = vista.leggi(&lett, &d).to_vec();
                v.extend(vista.quale_livello(&lett, &d).map(|v| v.bits::<u32>()));
                if !intera {
                    v.push(vista.ombra(&lett, &d, k(12).bits()).bits());
                    if matches!(forma, Forma::Piana | Forma::Cubo) {
                        v.extend(vista.quattro(&lett, &d, campo, None));
                        v.extend(vista.quattro(&lett, &d, 0, Some(k(12).bits())));
                    }
                }
                v.into_iter().enumerate().for_each(|(k, v)| a.put(i * 32 + n as u32 * 16 + k as u32, v));
            }
        });
        let ingresso: Vec<u32> = punti.iter().flat_map(|q| q.p.into_iter().chain(q.cambia.concat()).chain([q.piu, q.minimo, q.r]).map(f32::to_bits).chain(q.sposta.map(|v| v as u32)).collect::<Vec<_>>()).collect();
        let avuto = esegui(&p, &[], &[&mem, &ingresso], n * 32, n as u32);
        for (q, w) in punti.iter().zip(avuto.chunks(32)) {
            let chi = || format!("giro {giro} {m:?}\n{come:?}\n{q:?}");
            assert_eq!(w[..16], w[16..], "saputo prima e letto dalla memoria: {}", chi());
            let num = |k: usize| if f.numeri == Uint { w[k] as f64 } else if f.numeri == Sint { w[k] as i32 as f64 } else { f32::from_bits(w[k]) as f64 };
            let [l, libera] = m.lontana(q, livello, &come, limiti);
            let vero = f32::from_bits(w[5]) as f64;
            assert!((libera - vero).abs() < 2e-3 || libera < -20.0 && vero < -20.0, "livello {vero} invece di {libera}: {}", chi());
            let sfuma = !intera && come.sfuma[(l > 0.0) as usize];
            let ferma = l.clamp(0.0, m.livelli[1] as f64 - 1.0);
            let tra = !intera && sfuma_livelli;
            let (basso, peso) = if tra { (ferma.floor(), ferma.fract()) } else { ((ferma + 0.5).ceil() - 1.0, 0.0) };
            let mezzo = (ferma + 0.5).fract();
            let dubbio = l.abs() < 1e-3 && come.sfuma[0] != come.sfuma[1] || !tra && m.livelli[1] > 1 && !(1e-3..0.999).contains(&mezzo) && l > 0.0;
            let primo = f32::from_bits(w[4]) as f64;
            assert!(dubbio || intera || (primo - basso - peso).abs() < 2e-3, "si legge il livello {primo} invece di {}: {}", basso + peso, chi());
            // I pixel che contano, di uno o due livelli.
            let quali = |q: &Punto, l: f64, sfuma: bool| Some(m.quali(l as u32, q, &come, sfuma)?.into_iter().map(|(p, d)| (p, m.pixel(&mem, da, l as u32, d))).collect::<Vec<_>>());
            let punti = m.sbieco(q, livello, &come);
            let tutti = (|| {
                let punti = punti.as_ref()?;
                piu_punti += (punti.len() > 1) as u32;
                let mut tutti = Vec::new();
                for (livello, peso) in [(basso, 1.0 - peso), (basso + 1.0, peso)] {
                    for q in punti.iter().filter(|_| peso > 0.0) {
                        tutti.extend(quali(q, livello, sfuma)?.into_iter().map(|(p, c)| (p * peso / punti.len() as f64, c)));
                    }
                }
                Some(tutti)
            })();
            let Some(tutti) = tutti.filter(|_| !dubbio) else {
                saltati += 1;
                continue;
            };
            visti += 1;
            // Con 8 bit i pesi sono in 256esimi.
            let largo = if f.canali[0].1 == 8 { 0.013 } else { 0.004 } * if matches!(f.numeri, Float | Condiviso) { 4.0 } else { 1.0 };
            let vuole = m.volta(core::array::from_fn(|k| tutti.iter().map(|(p, c)| p * c[k]).sum()));
            for (k, vuole) in vuole.into_iter().enumerate() {
                assert!((num(k) - vuole).abs() <= largo, "valore {k}: {} invece di {vuole}: {}", num(k), chi());
            }
            if intera {
                continue;
            }
            let r = if tra_0_e_1 { q.r.clamp(0.0, 1.0) } else { q.r } as f64;
            let passa = |c: &[f64; 4]| passa(come.confronta.unwrap(), r, c[0]);
            // Due numeri quasi uguali possono dare l'uno o l'altro. E una profondità è sempre il primo campo.
            let uguali = |v: &[(f64, [f64; 4])]| f.canali[0].0 > 0 || v.iter().any(|(_, c)| (c[0] - r).abs() < 1e-5 + errore(&f, 0, c[0]));
            let ombra: f64 = tutti.iter().map(|(p, c)| p * passa(c)).sum();
            assert!(uguali(&tutti) || (num(6) - ombra).abs() <= 0.004, "ombra {} invece di {ombra}: {}", num(6), chi());
            if matches!(forma, Forma::Piana | Forma::Cubo) && !pixel {
                let v = quali(q, 0.0, true).unwrap();
                if v.len() < 4 || v.iter().any(|v| v.0 < 1e-3) {
                    continue;
                }
                for (k, d) in [2, 3, 1, 0].into_iter().enumerate() {
                    let c = m.volta(v[d].1)[campo as usize];
                    assert!((num(7 + k) - c).abs() <= 1e-5 + errore(&f, m.volta[campo as usize] as usize, c).max(1e-5 * c.abs()), "raccolto {k}: {} invece di {c}: {}", num(7 + k), chi());
                    assert!(uguali(&v) || num(11 + k) == passa(&v[d].1), "confronto {k}: {} per {r} e {:?}: {}", num(11 + k), v[d].1, chi());
                }
            }
        }
    }
    println!("{visti} letture, {saltati} saltate, {piu_punti} di sbieco");
    assert!(saltati * 10 < visti && piu_punti * 40 > visti);
}

/// Un pixel per volta: si legge, si scrive, si chiedono le misure. Fuori dall'immagine si legge zero e non si scrive niente.
#[test]
fn uno_per_volta() {
    let mut s = 0x1010_4242_7777_0005;
    let giri = std::env::var("GIRI").map_or(100, |g| g.parse().unwrap());
    let forme = [Forma::Piana, Forma::Cubo, Forma::Solida, Forma::Riga, Forma::Memoria];
    let mut dentro = 0;
    for giro in 0..giri {
        let (f, forma) = (FORMATI[giro % FORMATI.len()], forme[casuale(&mut s) as usize % 5]);
        let (intera, scrive) = (matches!(f.numeri, Uint | Sint), f.numeri != Condiviso);
        let mut m = Modello::a_caso(&mut s, f, if forma == Forma::Memoria { Forma::Riga } else { forma });
        let byte = f.canali.iter().map(|c| (c.0 + c.1) as u32).max().unwrap().div_ceil(8).next_power_of_two();
        let piu = forma == Forma::Piana && casuale(&mut s) % 2 == 0;
        if piu {
            (m.m, m.livelli) = (Misure { livelli: 1, campioni: 4, ..m.m }, [0, 1]);
        }
        if forma == Forma::Memoria {
            // Tanti pixel di fila, anche più piccoli di una parola.
            m = Modello { fila: false, livelli: [0, 1], fette: [0, 1], m: Misure { lati: [1 + casuale(&mut s) % 200, 1, 1], livelli: 1, strati: 1, ..m.m }, ..m };
        }
        // Chi si legge, e due copie dove si scrive.
        let (n, da) = (256, DESCRITTA * 3);
        let mut mem = m.memoria(&mut s, da);
        let lunga = mem.len() as u32 - da;
        let diritta = [0, 1, 2, 3];
        for (k, base) in [da, n * 40, n * 40 + lunga].into_iter().enumerate() {
            let come = come(&f, if forma == Forma::Memoria { byte } else { m.m.parole * 4 }, if k == 0 { m.volta } else { diritta }, m.livelli[1] == 1, false).unwrap();
            let mut d = descrivi(&m.m, base, come, m.livelli, m.fette);
            if forma == Forma::Memoria {
                d[0] = m.m.lati[0];
            }
            mem[k * DESCRITTA as usize..][..DESCRITTA as usize].copy_from_slice(&d);
        }
        let numero = |s: &mut u64| if intera { casuale(s) >> (casuale(s) % 32) } else { fra(s, -0.2, 1.2).to_bits() };
        let quante = [m.lati(0)[0] as u32, m.lati(0)[1] as u32, m.fette[1]];
        let mut presi = std::collections::HashSet::new();
        // Il punto, il livello, il campione, il punto dove si scrive (uno diverso per ognuno), il colore.
        let ingresso: Vec<u32> = (0..n)
            .flat_map(|_| {
                let livello = casuale(&mut s) % (m.livelli[1] + 1);
                let punto = |s: &mut u64, l: u32| {
                    let [x, y, _] = m.lati(l.min(m.livelli[1] - 1)).map(|v| v as u32);
                    let z = if forma == Forma::Solida { m.lati(l.min(m.livelli[1] - 1))[2] as u32 } else { m.fette[1] };
                    let mut q = [x, y, z].map(|v| casuale(s) % (v + v / 8 + 1));
                    if casuale(s) % 16 == 0 {
                        q[casuale(s) as usize % 3] = u32::MAX - casuale(s) % 3;
                    }
                    if forma == Forma::Riga { [q[0], q[2], 0] } else { q }
                };
                let leggi = punto(&mut s, livello);
                let mut scrivi = punto(&mut s, 0);
                if !presi.insert(match forma { Forma::Memoria => [scrivi[0], 0, 0], Forma::Riga if !m.fila => [scrivi[0], 0, 0], Forma::Piana if !m.fila => [scrivi[0], scrivi[1], 0], _ => scrivi }) {
                    scrivi[0] = quante[0];
                }
                let mut v = [leggi.to_vec(), vec![livello, casuale(&mut s) % 5], scrivi.to_vec()].concat();
                v.extend([(); 4].map(|_| numero(&mut s)));
                v.resize(16, 0);
                v
            })
            .collect();
        let p = Shader::write(64, |g| {
            let (mem, dati, a, i) = (g.buf(0), g.buf(1), g.buf(2), g.gid());
            let k = |k: u32| dati.at(i * 16 + k);
            let colore = [8, 9, 10, 11].map(k);
            let mut v = Vec::new();
            for vivo in [false, true] {
                let vista = |n: u32, mem| {
                    let come = come(&f, if forma == Forma::Memoria { byte } else { m.m.parole * 4 }, if n == 0 { m.volta } else { diritta }, m.livelli[1] == 1, false).unwrap();
                    let come = if vivo { Parola::Viva(g.buf(0).at(n * DESCRITTA + 2)) } else { Parola::Nota(come) };
                    Vista { g, mem, chi: g.buf(0), posto: g.k(n * DESCRITTA), come, forma, fila: m.fila, intera }
                };
                let zero = g.k(0u32);
                let img = vista(0, mem);
                v.extend(img.pixel([k(0), k(1), k(2), zero], (forma != Forma::Memoria).then(|| k(3)), piu.then(|| k(4))));
                v.extend(img.lati(Some(k(3))));
                v.extend([img.strati(), img.livelli(), img.campioni()]);
                if scrive {
                    vista(1 + vivo as u32, a).scrivi([k(5), k(6), k(7), zero], colore);
                }
            }
            v.extend(if scrive { f.scrivi(g, colore, 15).into_iter().map(|w| w.0).collect() } else { Vec::new() });
            v.into_iter().enumerate().for_each(|(k, v)| a.put(i * 40 + k as u32, v));
        });
        let avuto = esegui(&p, &[], &[&mem, &ingresso], (n * 40 + lunga * 2) as usize, n);
        let mut scritta = vec![0; lunga as usize];
        for (q, w) in ingresso.chunks(16).zip(avuto.chunks(40)) {
            let chi = || format!("giro {giro} {forma:?} {m:?} {q:?}");
            assert_eq!(w[..10], w[10..20], "saputo prima e letto dalla memoria: {}", chi());
            let lati = m.lati(q[3].min(m.livelli[1] - 1)).map(|v| v as u32);
            // Dove sta un pixel, se c'è: la parola, e il bit da cui comincia.
            let dove = |p: &[u32], l: u32, campione: u32, da: u32| -> Option<(usize, u32)> {
                let lati = m.lati(l.min(m.livelli[1] - 1)).map(|v| v as u32);
                let conta = m.fila || matches!(forma, Forma::Solida | Forma::Cubo);
                let (y, z) = match forma { Forma::Riga => (0, p[1] * conta as u32), Forma::Memoria => (0, 0), _ => (p[1], p[2] * conta as u32) };
                let fette = if forma == Forma::Solida { lati[2] } else { m.fette[1] };
                let c = if piu { 4 } else { 1 };
                if p[0] >= lati[0] || y >= lati[1] || z >= fette || l >= m.livelli[1] || campione >= c {
                    return None;
                }
                if forma == Forma::Memoria {
                    return Some(((da + p[0] * byte / 4) as usize, p[0] * byte % 4 * 8));
                }
                Some((m.dove(da, l, z * c + campione, [p[0] as i64, y as i64]), 0))
            };
            let c = dove(q, if forma == Forma::Memoria { 0 } else { q[3] }, if piu { q[4] } else { 0 }, da).map_or([0.0, 0.0, 0.0, (f.canali[3].1 == 0) as u32 as f64], |(i, bit)| {
                let mut w = mem[i..][..f.parole() as usize].to_vec();
                w[0] >>= bit;
                core::array::from_fn(|k| valore(&f, k, &w))
            });
            dentro += (c[0] != 0.0) as u32;
            for (k, vero) in m.volta(c).into_iter().enumerate() {
                let letto = if w[k] == 1 && m.volta[k] == 5 || f.numeri == Uint { w[k] as f64 } else if f.numeri == Sint { w[k] as i32 as f64 } else { f32::from_bits(w[k]) as f64 };
                assert!((letto - vero).abs() <= errore(&f, m.volta[k] as usize, vero) || letto.is_nan() && vero.is_nan(), "valore {k}: {letto} invece di {vero}: {}", chi());
            }
            if q[3] < m.livelli[1] && forma != Forma::Memoria {
                assert_eq!(w[4..7], lati, "misure: {}", chi());
                assert_eq!(w[7..10], [m.fette[1] / if forma == Forma::Cubo { 6 } else { 1 }, m.livelli[1], m.m.campioni], "quante: {}", chi());
            }
            // Dove si scrive il campione è uno solo.
            if let Some((i, bit)) = dove(&q[5..], 0, 0, 0).filter(|_| scrive) {
                let parole = f.parole() as usize;
                let piccolo = if byte < 4 && forma == Forma::Memoria { (1u32 << (byte * 8)) - 1 } else { !0 };
                w[20..20 + parole].iter().enumerate().for_each(|(k, w)| scritta[i + k] |= (w & piccolo) << bit);
            }
        }
        // I bit che il formato non usa possono avere qualunque valore.
        let usati = |k: usize| if forma == Forma::Memoria { !0 } else { f.canali.iter().filter(|c| c.1 > 0 && c.0 as usize / 32 == k % f.parole() as usize).fold(0, |m, c| m | (!0u32 >> (32 - c.1)) << (c.0 % 32)) };
        for k in 0..2 {
            let qui = &avuto[(n * 40 + lunga * k) as usize..][..lunga as usize];
            let diversa = (0..lunga as usize).find(|k| (qui[*k] ^ scritta[*k]) & usati(*k) != 0);
            assert!(piu || diversa.is_none(), "giro {giro} {forma:?} {m:?} copia {k}: parola {diversa:?}");
        }
    }
    println!("{dentro} pixel letti dentro");
    assert!(dentro > giri as u32 * 50);
}
