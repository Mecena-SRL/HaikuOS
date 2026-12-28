//! Un triangolo guardato un pixel per volta, con interi a 64 bit e float a 64: scritto a parte dal motore, per confrontarli.
#![allow(dead_code)]
use h3d::programmi::Tipo;

pub type P4 = [f32; 4];

pub fn casuale(s: &mut u64) -> u32 {
    *s ^= *s << 13;
    *s ^= *s >> 7;
    *s ^= *s << 17;
    (*s >> 16) as u32
}
/// Quante scene: `n`, o quante ne dice `GIRI`. E da dove comincia il caso: con un `SEME` diverso sono altre, così se ne provano tante in
/// più processi insieme.
pub fn giri(n: usize) -> usize {
    std::env::var("GIRI").map_or(n, |g| g.parse().unwrap())
}
pub fn seme(s: u64) -> u64 {
    s ^ std::env::var("SEME").map_or(0, |g| g.parse::<u64>().unwrap().wrapping_mul(0x9E37_79B9_7F4A_7C15))
}
pub fn fra(s: &mut u64, a: f32, b: f32) -> f32 {
    a + (b - a) * (casuale(s) % 65536) as f32 / 65535.0
}

/// Il centro di un pixel, in sedicesimi. E i posti dei campioni: 1, 2, 4 e 8 (Vulkan, «Multisampling»), nell'angolo in alto a sinistra.
pub fn centro(x: u32, y: u32) -> [i64; 2] {
    [x, y].map(|v| v as i64 * 16 + 8)
}
pub fn campioni(x: u32, y: u32, lisci: u8) -> Vec<[i64; 2]> {
    let posti: &[[i64; 2]] = match lisci {
        0 => &[[8, 8]],
        1 => &[[12, 12], [4, 4]],
        2 => &[[6, 2], [14, 6], [2, 10], [10, 14]],
        _ => &[[9, 5], [7, 11], [13, 9], [5, 3], [3, 13], [1, 7], [11, 15], [15, 1]],
    };
    posti.iter().map(|[a, b]| [x as i64 * 16 + a, y as i64 * 16 + b]).collect()
}

pub struct Tri {
    /// I vertici in 256esimi di pixel, e come sono arrivati.
    q: [[i64; 2]; 3],
    v: [[f64; 4]; 3],
    area: i128,
    /// I lati prima della divisione per w, e il volume con l'occhio.
    lati: [[f64; 3]; 3],
    volume: f64,
    esatto: bool,
    /// Gli stessi conti dei lati e del volume, sommando sempre: quanto grandi sono i numeri che si cancellano fra loro.
    grandi: ([[f64; 3]; 3], f64),
    fondo: [f64; 2],
}

/// Una linea o un punto: ciò che sta entro metà della sua larghezza dal pezzo che si vede. O una linea a gradini, o sfumata.
pub struct Sottile {
    tipo: Tipo,
    /// I due capi prima della divisione per w, in pixel: `x`, `y`, `w`, `z`. In un punto sono lo stesso.
    capi: [[f64; 4]; 2],
    quali: [usize; 2],
    /// Che pezzo se ne vede, da 0 a 1.
    pezzo: [f64; 2],
    mezzo: f64,
    vago: f64,
}

pub struct Punto {
    pub dentro: bool,
    /// Troppo vicino a un bordo perché i float debbano dire la stessa cosa.
    pub incerto: bool,
    pub z: f64,
    /// Di quanto può essere diversa coi float: chi è di taglio e arriva alle spalle di chi guarda la perde.
    pub vago: f64,
    /// Quanto conta ogni vertice, in prospettiva. E dove si è dentro a un punto grosso.
    pub pesi: [f64; 3],
    pub nel_punto: [f64; 2],
    /// Di quanto possono essere diversi i pesi: i vertici di una linea stanno sui 256esimi di pixel, e una corta se ne accorge.
    pub mossi: f64,
    /// Di una linea: quanta strada c'è da dove comincia, in pixel. E se è sfumata il pezzo che ne sta nel pixel, e quanto è spesso lì.
    pub strada: f64,
    pub copre: [f64; 3],
}
/// Quanto può essere lontano un vertice da dove dovrebbe, in pixel.
const PASSO: f64 = 0.004;

/// Un triangolo com'è arrivato, prima che i suoi vertici vadano sui 256esimi di pixel. Come gira, come [`Tri::gira`]; quanto cambia la
/// profondità in un pixel, di lato o in giù, e quanto possono sbagliarla i float. Niente se è così di taglio che non sanno da che parte gira.
pub fn intero(v: &[P4; 3], [kx, ky, kz, ..]: [f32; 6]) -> Option<(f64, [f64; 2])> {
    let v = v.map(|p| p.map(|c| c as f64));
    // Il volume di tre colonne, e la somma dei numeri che si cancellano.
    let volume = |c: [usize; 3]| {
        let parti = [([0, 1, 2], 1.0), ([1, 2, 0], 1.0), ([2, 0, 1], 1.0), ([0, 2, 1], -1.0), ([1, 0, 2], -1.0), ([2, 1, 0], -1.0)].map(|(r, s)| s * v[r[0]][c[0]] * v[r[1]][c[1]] * v[r[2]][c[2]]);
        [parti.iter().sum::<f64>(), parti.iter().map(|p| p.abs()).sum()]
    };
    let [area, x, y] = [[0, 1, 3], [2, 1, 3], [0, 2, 3]].map(volume);
    let [dx, dy] = [(x, kx), (y, ky)].map(|([v, grandi], k)| [v, grandi].map(|v| (v * kz as f64 / (area[0] * k as f64)).abs()));
    let taglio = 4e-7 * area[1] / area[0].abs();
    if area[0].abs() < area[1] * 1e-12 {
        return Some((0.0, [0.0; 2]));
    }
    (taglio < 1.0).then(|| (area[0] * (kx * ky) as f64, [dx[0].max(dy[0]), 4e-7 * dx[1].max(dy[1]) + dx[0].max(dy[0]) * taglio]))
}

impl Sottile {
    /// Fra due degli angoli di una figura. Se è `intera` non si taglia dove la profondità esce dai limiti.
    pub fn nuovo(v: &[P4; 3], quali: [usize; 2], largo: f32, vista: [f32; 6], intera: bool, tipo: Tipo) -> Option<Sottile> {
        let [kx, ky, kz, ox, oy, oz] = vista.map(|v| v as f64);
        let capi = quali.map(|k| v[k].map(|c| c as f64)).map(|[x, y, z, w]| [x * kx + w * ox, y * ky + w * oy, w, z * kz + w * oz]);
        let mezzo = largo as f64 / 2.0;
        // Quanto è dentro ogni capo: davanti, fra il vicino e il lontano, e nella vista o abbastanza vicino da arrivarci.
        let dentro = quali.map(|k| {
            let [x, y, z, w] = v[k].map(|c| c as f64);
            let [lx, ly] = [kx, ky].map(|k| 1.0 + (mezzo + 1.0) / k.abs());
            [w - 1e-20, if intera { 1.0 } else { z }, if intera { 1.0 } else { w - z }, w * lx + x, w * lx - x, w * ly + y, w * ly - y]
        });
        let mut pezzo = [0.0f64, 1.0];
        for (a, b) in dentro[0].iter().zip(dentro[1]) {
            match (*a < 0.0, b < 0.0) {
                (true, true) => return None,
                (true, false) => pezzo[0] = pezzo[0].max(a / (a - b)),
                (false, true) => pezzo[1] = pezzo[1].min(a / (a - b)),
                _ => {}
            }
        }
        let z = pezzo.map(|t| { let [_, _, w, z] = Sottile::fra(&capi, t); (z / w).abs() });
        (pezzo[0] < pezzo[1]).then_some(Sottile { tipo, capi, quali, pezzo, mezzo, vago: 1e-5 + 1e-6 * z[0].max(z[1]) })
    }
    fn fra([a, b]: &[[f64; 4]; 2], t: f64) -> [f64; 4] {
        core::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
    }
    /// Lì, in sedicesimi di pixel.
    pub fn punto(&self, qui: [i64; 2]) -> Punto {
        let ([a, b], c) = (&self.capi, qui.map(|v| v as f64 / 16.0));
        let mut pesi = [0.0; 3];
        if self.quali[0] == self.quali[1] {
            // Dopo il peso del suo angolo c'è dove si è dentro al punto.
            let lontano = [0, 1].map(|k| c[k] - a[k] / a[2]);
            let fuori = lontano[0].abs().max(lontano[1].abs()) - self.mezzo;
            pesi[self.quali[0]] = 1.0;
            let nel_punto = lontano.map(|d| d / (2.0 * self.mezzo) + 0.5);
            return Punto { dentro: fuori < 0.0, incerto: fuori.abs() < PASSO, z: a[3] / a[2], vago: self.vago, pesi, nel_punto, mossi: PASSO / self.mezzo, strada: 0.0, copre: [0.0, 1.0, 1.0] };
        }
        // La retta che passa per i due capi, anche se uno sta alle spalle, e il suo punto più vicino al pixel.
        let l = [a[1] * b[2] - b[1] * a[2], b[0] * a[2] - a[0] * b[2], a[0] * b[1] - b[0] * a[1]];
        let lunga = l[0].hypot(l[1]);
        let (n, lontano) = ([l[0] / lunga, l[1] / lunga], (l[0] * c[0] + l[1] * c[1] + l[2]) / lunga);
        let mut piede = [c[0] - lontano * n[0], c[1] - lontano * n[1]];
        let k = if n[1].abs() > n[0].abs() { 0 } else { 1 };
        // A gradini conta solo la colonna, o la riga.
        if self.tipo == Tipo::Gradini {
            piede[k] = c[k];
        }
        let quanto = |c: f64| (c * a[2] - a[k]) / ((b[k] - a[k]) - c * (b[2] - a[2]));
        let z = |t: f64| { let [_, _, w, z] = Sottile::fra(&self.capi, t); z / w };
        let (t, altro) = (quanto(piede[k]), quanto(piede[k] + PASSO));
        let capi = self.pezzo.map(|t| { let [x, y, w, _] = Sottile::fra(&self.capi, t); [x / w, y / w] });
        let distanza = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
        let capo = capi.map(|p| distanza(p, piede));
        // Così corta che non si sa da che parte va: se è lunga zero non c'è.
        let corta = distanza(capi[0], capi[1]);
        if corta < 0.01 {
            let incerto = corta > 0.0 && distanza(capi[0], c) < self.mezzo * 1.5 + 0.1;
            return Punto { dentro: false, incerto, z: self.capi[0][3] / self.capi[0][2], vago: 1.0, pesi: [1.0, 0.0, 0.0], nel_punto: [0.0; 2], mossi: 1.0, strada: 0.0, copre: [0.0, 1.0, 1.0] };
        }
        pesi[self.quali[0]] = 1.0 - t;
        pesi[self.quali[1]] = t;
        let dentro = lontano.abs() < self.mezzo && (self.pezzo[0]..=self.pezzo[1]).contains(&t);
        let incerto = !((lontano.abs() - self.mezzo).abs() > PASSO && capo[0].min(capo[1]) > PASSO);
        let mut p = Punto { dentro, incerto, z: z(t), vago: self.vago + 2.0 * (z(altro) - z(t)).abs(), pesi, nel_punto: [0.0; 2], mossi: 2.0 * (altro - t).abs(), strada: 0.0, copre: [0.0, 1.0, 1.0] };
        // Lungo la linea, dal primo capo, e quanto è lunga.
        let lungo = if self.tipo == Tipo::Gradini { (c[k] - capi[0][k]) * (capi[1][k] - capi[0][k]).signum() } else { (0..2).map(|k| (c[k] - capi[0][k]) * (capi[1][k] - capi[0][k]) / corta).sum() };
        p.strada = lungo.max(0.0);
        match self.tipo {
            Tipo::Dritta => {}
            Tipo::Gradini => (p.dentro, p.incerto) = self.gradini(capi, k, c),
            Tipo::Sfumata => {
                let parte = |v: f64, a: f64, b: f64| [(v - 0.5).max(a), (v + 0.5).min(b)];
                let ([da, a], [su, giu]) = (parte(lungo, 0.0, corta), parte(lontano, -self.mezzo, self.mezzo));
                p.copre = [da, a.max(da), (giu - su).clamp(0.0, 1.0)];
                let bordo = (self.mezzo + 0.5 - lontano.abs()).min(lungo + 0.5).min(corta + 0.5 - lungo);
                (p.dentro, p.incerto) = (bordo > 0.0, bordo.abs() < 2.0 * PASSO);
                // Fuori dalla linea i suoi numeri sono quelli dei capi, ma non la profondità.
                let t = if lungo < 0.0 { self.pezzo[0] } else if lungo > corta { self.pezzo[1] } else { t };
                (p.pesi[self.quali[0]], p.pesi[self.quali[1]]) = (1.0 - t, t);
            }
        }
        p
    }
    /// La linea esce dal rombo di quel pixel, alto e largo uno? Se è più larga, in ogni colonna ce ne sono altri sopra (Vulkan,
    /// «Bresenham Line Segment Rasterization»).
    fn gradini(&self, capi: [[f64; 2]; 2], k: usize, c: [f64; 2]) -> (bool, bool) {
        let largo = (self.mezzo * 2.0).round_ties_even().max(1.0);
        let (mut dentro, mut incerto) = (false, false);
        for riga in 0..largo as u32 {
            let mut qui = c;
            qui[1 - k] += (largo - 1.0) / 2.0 - riga as f64;
            let rombo = |t: f64| (0..2).map(|k| (capi[0][k] + (capi[1][k] - capi[0][k]) * t - qui[k]).abs()).sum::<f64>();
            // Il punto della linea più dentro al rombo: un capo, o dove passa per una delle sue diagonali.
            let piu_dentro = [0.0, 1.0].into_iter().chain((0..2).map(|k| ((qui[k] - capi[0][k]) / (capi[1][k] - capi[0][k])).clamp(0.0, 1.0)).filter(|t| !t.is_nan())).map(rombo).fold(f64::MAX, f64::min);
            dentro |= piu_dentro < 0.5 && rombo(1.0) >= 0.5;
            incerto |= (piu_dentro - 0.5).abs() < 0.012 || piu_dentro < 0.5 && (rombo(1.0) - 0.5).abs() < 0.012;
        }
        (dentro, incerto)
    }
}

impl Tri {
    /// `vista`: per quanto si moltiplicano `x`, `y` e `z` dopo la divisione, e quanto si somma.
    pub fn nuovo(v: &[P4; 3], [kx, ky, kz, ox, oy, oz]: [f32; 6]) -> Tri {
        // Gli stessi float del programma, arrotondati allo stesso modo.
        let q = v.map(|[x, y, _, w]| {
            let i = 1.0 / w;
            [((x * i * kx + ox) * 256.0).round_ties_even() as i64, ((y * i * ky + oy) * 256.0).round_ties_even() as i64]
        });
        let lungo = |k: usize| (0..3).map(|i| q[i][k]).max().unwrap() - (0..3).map(|i| q[i][k]).min().unwrap();
        let enorme = q.iter().flatten().any(|c| c.abs() >= 1 << 22) || (lungo(0) / 256 + 9) * (lungo(1) / 256 + 9) >= 1 << 23;
        let g = v.map(|p| p.map(|c| c as f64));
        // Chi sta davanti si mette sui 256esimi anche se il resto del triangolo sta alle spalle.
        let o = [0, 1, 2].map(|k| {
            let ([x, y, _, w], fermo) = (g[k], v[k][3] > 0.0 && q[k].iter().all(|c| c.abs() < 1 << 22));
            if fermo { [q[k][0] as f64 / 256.0 * w, q[k][1] as f64 / 256.0 * w, w] } else { [x * kx as f64 + w * ox as f64, y * ky as f64 + w * oy as f64, w] }
        });
        let croce = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - b[1] * a[2], b[0] * a[2] - a[0] * b[2], a[0] * b[1] - b[0] * a[1]];
        let lati = [croce(o[1], o[2]), croce(o[2], o[0]), croce(o[0], o[1])];
        let somma = |a: [f64; 3], b: [f64; 3]| [(a[1] * b[2]).abs() + (b[1] * a[2]).abs(), (b[0] * a[2]).abs() + (a[0] * b[2]).abs(), (a[0] * b[1]).abs() + (b[0] * a[1]).abs()];
        let grandi = [somma(o[1], o[2]), somma(o[2], o[0]), somma(o[0], o[1])];
        Tri {
            q,
            v: g,
            area: (q[1][0] - q[0][0]) as i128 * (q[2][1] - q[0][1]) as i128 - (q[2][0] - q[0][0]) as i128 * (q[1][1] - q[0][1]) as i128,
            volume: (0..3).map(|k| o[0][k] * lati[0][k]).sum(),
            lati,
            grandi: (grandi, (0..3).map(|k| (o[0][k] * grandi[0][k]).abs()).sum()),
            esatto: !enorme && v.iter().all(|p| p[3] > 0.0),
            fondo: [kz as f64, oz as f64],
        }
    }
    /// Come gira sullo schermo: positivo in senso orario, zero se è di taglio. Di chi è in parte alle spalle lo dice il volume.
    pub fn gira(&self) -> f64 {
        if self.esatto { self.area.signum() as f64 } else { self.volume }
    }

    /// Lì, in sedicesimi di pixel.
    pub fn punto(&self, qui: [i64; 2]) -> Punto {
        let ([cx, cy], [px, py]) = (qui.map(|v| v as f64 / 16.0), qui.map(|v| v * 16));
        let [k, o] = self.fondo;
        // Quanto conta ogni vertice diviso per la sua w: la somma è 1/w di quel punto.
        let (dentro, incerto, n) = if self.esatto {
            let q = &self.q;
            let dentro = (0..3).all(|k| {
                let (a, b) = (q[(k + 1) % 3], q[(k + 2) % 3]);
                let (a, b) = if self.area > 0 { (a, b) } else { (b, a) };
                let e = (b[0] - a[0]) as i128 * (py - a[1]) as i128 - (b[1] - a[1]) as i128 * (px - a[0]) as i128;
                // In alto (piatto, verso destra) o a sinistra (verso l'alto): tiene i suoi.
                e > 0 || e == 0 && (b[1] < a[1] || b[1] == a[1] && b[0] > a[0])
            });
            let n = core::array::from_fn(|k| {
                let (a, b) = (q[(k + 1) % 3], q[(k + 2) % 3]);
                ((a[0] - px) as f64 * (b[1] - py) as f64 - (b[0] - px) as f64 * (a[1] - py) as f64) / self.area as f64 / self.v[k][3]
            });
            (dentro, false, n)
        } else {
            let n = self.lati.map(|l| (l[0] * cx + l[1] * cy + l[2]) / self.volume);
            let vicino = self.lati.iter().map(|l| ((l[0] * cx + l[1] * cy + l[2]) / l[0].hypot(l[1])).abs()).fold(f64::MAX, f64::min);
            (n.iter().all(|n| *n > 0.0), vicino < 0.02, n)
        };
        let q: f64 = n.iter().sum();
        let z = (0..3).map(|i| n[i] * self.v[i][2]).sum::<f64>() * k;
        let (vago, mossi) = if self.esatto {
            (1e-5, 0.0)
        } else {
            let ((lati, volume), e) = (self.grandi, 1.2e-7 / self.volume.abs());
            let suoi = lati.map(|l| l[0] * cx + l[1] * cy + l[2]);
            let suo: f64 = (0..3).map(|i| suoi[i] * self.v[i][2].abs()).sum();
            (1e-5 + e * (suo * k.abs() + volume * z.abs()), e * (suoi.iter().sum::<f64>() / q.abs() + volume))
        };
        Punto { dentro, incerto, z: z + o, vago, pesi: n.map(|n| n / q), nel_punto: [0.0; 2], mossi, strada: 0.0, copre: [0.0, 1.0, 1.0] }
    }
}
