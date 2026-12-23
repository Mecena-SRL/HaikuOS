//! Un triangolo guardato un pixel per volta, con interi a 64 bit e float a 64: scritto a parte dal motore, per confrontarli.
#![allow(dead_code)]

pub type P4 = [f32; 4];

pub fn casuale(s: &mut u64) -> u32 {
    *s ^= *s << 13;
    *s ^= *s >> 7;
    *s ^= *s << 17;
    (*s >> 16) as u32
}
pub fn fra(s: &mut u64, a: f32, b: f32) -> f32 {
    a + (b - a) * (casuale(s) % 65536) as f32 / 65535.0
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
    fondo: [f64; 2],
}

pub struct Punto {
    pub dentro: bool,
    /// Troppo vicino a un bordo perché i float debbano dire la stessa cosa.
    pub incerto: bool,
    pub z: f64,
    /// Quanto conta ogni vertice, in prospettiva.
    pub pesi: [f64; 3],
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
        Tri {
            q,
            v: g,
            area: (q[1][0] - q[0][0]) as i128 * (q[2][1] - q[0][1]) as i128 - (q[2][0] - q[0][0]) as i128 * (q[1][1] - q[0][1]) as i128,
            volume: (0..3).map(|k| o[0][k] * lati[0][k]).sum(),
            lati,
            esatto: !enorme && v.iter().all(|p| p[3] > 0.0),
            fondo: [kz as f64, oz as f64],
        }
    }
    /// Come gira sullo schermo: positivo in senso orario, zero se è di taglio. Di chi è in parte alle spalle lo dice il volume.
    pub fn gira(&self) -> f64 {
        if self.esatto { self.area.signum() as f64 } else { self.volume }
    }

    pub fn punto(&self, x: u32, y: u32) -> Punto {
        let (cx, cy) = (x as f64 + 0.5, y as f64 + 0.5);
        let (px, py) = (x as i64 * 256 + 128, y as i64 * 256 + 128);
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
        Punto { dentro, incerto, z: (0..3).map(|i| n[i] * self.v[i][2]).sum::<f64>() * k + o, pesi: n.map(|n| n / q) }
    }
}
