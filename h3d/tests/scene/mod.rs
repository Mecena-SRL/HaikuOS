//! Scene per le prove e le misure.
#![allow(dead_code)]
use h3d::formati::Formato;
use h3d::immagini::{self, blocchi, descrivi, Bordo, Domanda, Lettore, Lettura, Lontana, Vista, DESCRITTA};
use h3d::miscela::{Miscela, Uscita};
use h3d::programmi::*;
use h3d::quadro::{Disegno, Misure, Motore, Programma, Registro, Tela};
use haiku_gpu::hal::{Gpu, Heap, Lines, Span};

pub fn disegno(triangoli: u32, costanti: u32, [w, h]: [u32; 2]) -> Disegno {
    Disegno {
        triangoli,
        istanze: 1,
        prima_istanza: 0,
        vertice: 0,
        indici: None,
        costanti,
        vista: [0.0, 0.0, w as f32, h as f32],
        limiti: [0.0, 1.0],
        forbici: [0, 0, w, h],
        facce: facce(false, false, false),
        passa: 1,
        scrive: true,
        fisso: [0.0; 4],
    }
}

/// Un'immagine piana di quelle misure, dalla parola `da`.
pub fn piana(da: u32, [larga, alta]: [u32; 2], livelli: u32, f: &Formato) -> [u32; DESCRITTA as usize] {
    let come = immagini::come(f, f.parole() * 4, [0, 1, 2, 3], false, false).unwrap();
    descrivi(&immagini::Misure::piana(larga, alta, livelli, f.parole()), da, come, [0, livelli], [0, 1])
}

/// Un cubo con un'immagine per faccia. Costanti: matrice (16, a righe), chi descrive l'immagine (20), cubi per lato.
pub struct Cubo(pub Lettura);
/// Dove stanno i cubi per lato, poi i vertici.
pub const CUBI: u32 = 16 + DESCRITTA;
const FACCE_CUBO: [[f32; 3]; 6] = [[0.0, 0.0, 1.0], [0.0, 0.0, -1.0], [1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, -1.0, 0.0]];
/// Posizione, immagine e luce dei 36 vertici.
pub fn cubo() -> Vec<f32> {
    let mut v = Vec::new();
    for n in FACCE_CUBO {
        let a = [n[1], n[2], n[0]];
        let b = [n[1] * a[2] - n[2] * a[1], n[2] * a[0] - n[0] * a[2], n[0] * a[1] - n[1] * a[0]];
        let luce = 0.55 + 0.45 * (n[0] * 0.3 + n[1] * -0.8 + n[2] * -0.5f32).clamp(-1.0, 1.0);
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, -1.0), (1.0, 1.0), (-1.0, 1.0f32)] {
            v.extend((0..3).map(|k| n[k] + a[k] * x + b[k] * y));
            v.extend([(x + 1.0) * 0.5, (y + 1.0) * 0.5, luce]);
        }
    }
    v
}
impl Fase for Cubo {
    fn valori(&self) -> u32 {
        3
    }
    fn vertice<'a>(&self, v: &Vertice<'a>) -> ([F<'a>; 4], Vec<F<'a>>) {
        let m = |k: u32| v.mem.at(v.costanti + k).bits::<f32>();
        let dato = |k: u32| v.mem.at(v.costanti + CUBI + 1 + v.indice * 6 + k).bits::<f32>();
        // Le istanze in un cubo di cubi, `n` per lato.
        let (n, i) = (v.mem.at(v.costanti + CUBI), v.istanza);
        let posto = [i % n, i / n % n, i / (n * n)].map(|k| (k.f() - (n - 1).f() * 0.5) * 3.0);
        let p = [0, 1, 2].map(|k| dato(k as u32) + posto[k]);
        ([0, 1, 2, 3].map(|r| m(r * 4) * p[0] + m(r * 4 + 1) * p[1] + m(r * 4 + 2) * p[2] + m(r * 4 + 3)), [3, 4, 5].map(dato).to_vec())
    }
    fn colore<'a>(&self, p: &Pixel<'a>) -> Tinta<'a> {
        let img = Vista::nota(p.g, p.mem, p.mem, p.costanti + 16, &Formato::RGBA8);
        let uv = |q: Punto<'a>| [p.valore(0, q), p.valore(1, q)];
        let qui = uv(p.qui);
        let cambia = p.accanto().map(|(q, _)| uv(q)).map(|[u, v]| [u - qui[0], v - qui[1], p.g.k(0.0)]);
        let c = img.leggi(&Lettore::noto(self.0), &Domanda::nuova(p.g, qui, Some(Lontana::Cambia(cambia)))).map(|c| c.bits::<f32>());
        let luce = p.valore(2, p.qui);
        Tinta { colori: vec![[c[0] * luce, c[1] * luce, c[2] * luce, c[3]]], ..Default::default() }
    }
}

/// Rotazioni, distanza e proiezione: da un punto del cubo alle coordinate di Vulkan.
pub fn matrice(giro: f32, alzo: f32, lontano: f32, forma: f32) -> [f32; 16] {
    let ((s, c), (t, d)) = (giro.sin_cos(), alzo.sin_cos());
    let m = [[c, 0.0, s, 0.0], [t * s, d, -t * c, 0.0], [-d * s, t, d * c, lontano]];
    let (f, vicino, fondo) = (1.8, 0.1, 100.0);
    let mut r = [0.0; 16];
    for k in 0..4 {
        r[k] = m[0][k] * f / forma;
        r[4 + k] = m[1][k] * f;
        r[8 + k] = m[2][k] * fondo / (fondo - vicino) - if k == 3 { vicino * fondo / (fondo - vicino) } else { 0.0 };
        r[12 + k] = m[2][k];
    }
    r
}

/// Una scacchiera coi numeri dei lati nei colori, e i suoi rimpicciolimenti: ognuno la media di quattro pixel di quello prima.
pub fn scacchiera(mem: &mut [u32], da: u32, lato: u32) -> [u32; DESCRITTA as usize] {
    let livelli = lato.ilog2() + 1;
    let d = piana(da, [lato; 2], livelli, &Formato::RGBA8);
    let posto = |l: u32, x: u32, y: u32| (d[4 + l as usize] + ((y / 8) * ((lato >> l).div_ceil(8).max(2)) + x / 8) * 64 + y % 8 * 8 + x % 8) as usize;
    for (y, x) in (0..lato).flat_map(|y| (0..lato).map(move |x| (y, x))) {
        let (a, b) = (x * 255 / lato, y * 255 / lato);
        mem[posto(0, x, y)] = if (x / 16 + y / 16) % 2 == 0 { 0xFF00_0000 | a | b << 8 | 0x60_0000 } else { 0xFFF0_F0F0 };
    }
    for l in 1..livelli {
        for (y, x) in (0..lato >> l).flat_map(|y| (0..lato >> l).map(move |x| (y, x))) {
            let q = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(i, j)| mem[posto(l - 1, x * 2 + i, y * 2 + j)]);
            mem[posto(l, x, y)] = (0..4).map(|k| ((q.iter().map(|p| p >> (k * 8) & 255).sum::<u32>() + 2) / 4) << (k * 8)).sum();
        }
    }
    d
}

/// Posizione (4 numeri) e colore (4) di ogni vertice, dalla parola `costanti`.
pub struct Colorati;
impl Fase for Colorati {
    fn valori(&self) -> u32 {
        4
    }
    fn vertice<'a>(&self, v: &Vertice<'a>) -> ([F<'a>; 4], Vec<F<'a>>) {
        let dato = |k: u32| v.mem.at(v.costanti + v.indice * 8 + k).bits::<f32>();
        ([0, 1, 2, 3].map(dato), [4, 5, 6, 7].map(dato).to_vec())
    }
    fn colore<'a>(&self, p: &Pixel<'a>) -> Tinta<'a> {
        Tinta { colori: vec![[0, 1, 2, 3].map(|k| p.valore(k, p.qui))], ..Default::default() }
    }
}

/// Nove cubi con un'immagine per faccia e tre triangoli di vetro davanti (uno arriva fin dietro a chi guarda), su qualunque scheda: i
/// pixel, riga per riga.
pub fn quadro<G: Gpu>(g: &mut G, linee: &Lines, [w, h]: [u32; 2]) -> Vec<u32> {
    let (bw, bh) = blocchi(w, h);
    let (vetri, immagine, colore, pixel) = (512, 1024, 8192, bw * bh * 64);
    let parole = colore + pixel * 2;
    let app = Span { mem: g.alloc(parole as u64 * 4, Heap::Shared).unwrap(), off: 0, len: parole as u64 * 4 };
    let mut m = vec![0u32; parole as usize];
    let d = scacchiera(&mut m, immagine, 64);
    m[..16].copy_from_slice(&matrice(0.6, 0.4, 13.0, w as f32 / h as f32).map(f32::to_bits));
    m[16..CUBI as usize].copy_from_slice(&d);
    m[CUBI as usize] = 3;
    let v: [[f32; 8]; 9] = [
        [-0.9, -0.7, 0.5, 1.0, 1.0, 0.0, 0.0, 0.6],
        [0.5, -0.9, 0.5, 1.0, 0.0, 1.0, 0.0, 0.2],
        [-0.2, 0.8, 0.5, 1.0, 0.0, 0.0, 1.0, 0.9],
        [0.9, -0.5, 0.2, 1.0, 1.0, 1.0, 0.0, 0.5],
        [0.9, 0.9, 0.2, 1.0, 0.0, 1.0, 1.0, 0.5],
        [-0.6, 0.3, 0.2, 1.0, 1.0, 0.0, 1.0, 0.5],
        [-3.0, -1.0, 1.0, 2.0, 1.0, 0.6, 0.2, 0.7],
        [3.0, -1.0, 1.0, 2.0, 0.2, 0.6, 1.0, 0.7],
        [0.0, -1.0, -1.0, -0.5, 1.0, 1.0, 1.0, 0.0],
    ];
    cubo().iter().zip(&mut m[CUBI as usize + 1..vetri]).for_each(|(v, m)| *m = v.to_bits());
    v.iter().flatten().zip(&mut m[vetri..]).for_each(|(v, m)| *m = v.to_bits());
    m[colore as usize..][..pixel as usize].fill(0xFF30_2820);
    m[(colore + pixel) as usize..].fill(1.0f32.to_bits());
    g.map(app.mem).unwrap().chunks_exact_mut(4).zip(&m).for_each(|(b, v)| b.copy_from_slice(&v.to_le_bytes()));

    let come = Lettura { bordo: [Bordo::Ripete; 3], ..Lettura::default() };
    let uscita = Uscita::nuova(Formato::RGBA8);
    let cubi = Programma::nuovo(g, &Cubo(come), Fila::Sciolti, &[uscita]).unwrap();
    let vetro = Programma::nuovo(g, &Colorati, Fila::Sciolti, &[Uscita { miscela: Some(Miscela::VETRO), ..uscita }]).unwrap();
    let mut r = Registro::nuovo(Tela { larga: w, alta: h, colori: vec![colore], fondo: Some(colore + pixel) }, Misure::default());
    r.disegna(&cubi, &Disegno { facce: facce(false, true, false), istanze: 9, prima_istanza: 9, ..disegno(12, 0, [w, h]) });
    r.disegna(&vetro, &Disegno { scrive: false, ..disegno(3, vetri as u32, [w, h]) });
    r.chiudi();
    let (mut motore, p) = (Motore::nuovo(g).unwrap(), linee.next(0));
    motore.manda(g, &r, app, 0, &[], p).unwrap();
    while !linee.reached(p) {
        g.poll().unwrap();
    }
    let b = g.map(app.mem).unwrap();
    let px = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| (colore + ((y / 8) * bw + x / 8) * 64 + y % 8 * 8 + x % 8) as usize * 4).map(|k| u32::from_le_bytes(b[k..k + 4].try_into().unwrap())).collect();
    [cubi, vetro].into_iter().for_each(|p| p.libera(g));
    motore.libera(g);
    g.free(app.mem).unwrap();
    px
}
