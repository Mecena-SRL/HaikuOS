//! Formati e lettura delle immagini, contro gli stessi conti scritti a parte coi float a 64 bit.
mod carta;
#[path = "../../hgpu/tests/exec/mod.rs"]
mod exec;

use carta::{casuale, fra};
use h3d::immagini::*;
use haiku_gpu::cpu;
use haiku_gpu::typed::Shader;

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
const FORMATI: [Formato; 22] = [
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
    }
}

/// Lo stesso programma interpretato e compilato: stessi bit.
fn esegui(p: &Shader, params: &[u32], bufs: &[&[u32]], fuori: usize, fili: u32) -> Vec<u32> {
    let c = p.code().unwrap();
    let giro = |f: &dyn Fn(&mut [&mut [u32]])| {
        let mut b: Vec<Vec<u32>> = bufs.iter().map(|b| b.to_vec()).chain([vec![0; fuori]]).collect();
        f(&mut b.iter_mut().map(|b| &mut b[..]).collect::<Vec<_>>());
        b.pop().unwrap()
    };
    let lento = giro(&|b| cpu::run_code(c, params, b, fili).unwrap());
    for l in exec::levels() {
        assert_eq!(giro(&|b| exec::Exec::new(c, l).run(params, b, 0, fili).unwrap()), lento, "{l:?}");
    }
    lento
}

/// Un colore scritto è il più vicino che il formato sa tenere, e si rilegge uguale. I float a 10 e 11 bit si tagliano, come in DirectX
/// (dopo l'arrotondamento a 16).
#[test]
fn formati() {
    let mut s = 0x7777_1234_abcd_0001;
    for f in FORMATI {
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
                assert!(letto == vero || (letto - vero).abs() <= vero.abs() * 3e-6 || letto.is_nan() && vero.is_nan(), "{f:?} {k}: legge {letto} invece di {vero}");
                let bit = f.canali[k].1 as u32;
                if bit == 0 || vero.is_infinite() {
                    continue;
                }
                let v = ingresso[i * 4 + k];
                let v = if f.numeri == Uint { v as f64 } else if f.numeri == Sint { v as i32 as f64 } else { f32::from_bits(v) as f64 };
                // I vicini: nessuno dei due è più vicino di quello scelto (a parte l'errore della curva di sRGB).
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
                    let largo = if f.numeri == Srgb { 2e-5 } else { 1e-7 };
                    assert!(salto || lui.is_nan() || lui.is_infinite() || (v - vero).abs() <= (v - lui).abs() + largo, "{f:?} {k}: {v} diventa {vero}, ma {lui} è più vicino");
                }
            }
        }
    }
}

/// Il pixel `i` di un lato lungo `n`, anche fuori.
fn dentro(i: i64, n: i64, b: Bordo) -> i64 {
    match b {
        Bordo::Ripete => i.rem_euclid(n),
        Bordo::Fermo => i.clamp(0, n - 1),
        Bordo::Specchio => {
            let j = i.rem_euclid(2 * n);
            if j < n { j } else { 2 * n - 1 - j }
        }
    }
}

/// Punti a caso di immagini di ogni misura e formato, fuori dai bordi, a ogni livello.
#[test]
fn letture() {
    let mut s = 0x5151_0101_2323_7777;
    let giri = std::env::var("GIRI").map_or(60, |g| g.parse().unwrap());
    let (mut visti, mut saltati) = (0, 0);
    let leggibili: Vec<Formato> = FORMATI.into_iter().filter(|f| !matches!(f.numeri, Uint | Sint)).collect();
    for giro in 0..giri {
        let f = leggibili[giro % leggibili.len()];
        let lati = [0, 1].map(|_| [1, 7, 8, 13, 64, 100][casuale(&mut s) as usize % 6] + casuale(&mut s) % 3);
        let livelli = 1 + casuale(&mut s) % (lati[0].max(lati[1]).ilog2() + 1);
        let bordi = [Bordo::Ripete, Bordo::Specchio, Bordo::Fermo];
        let mut uno = || casuale(&mut s) % 2 == 0;
        let (sfuma, sfuma_livelli) = ([uno(), uno()], uno());
        let come = Lettura { formato: f, bordo: [(); 2].map(|_| bordi[casuale(&mut s) as usize % 3]), sfuma, sfuma_livelli };
        let parole = f.parole();
        let (d, quante) = descrivi(16, lati[0], lati[1], livelli, parole);
        let mut mem = d.to_vec();
        mem.extend((0..quante).map(|_| casuale(&mut s)));
        if f.numeri == Float {
            // Numeri normali: gli esponenti a caso non si confronterebbero.
            let bit = f.canali[0].1;
            mem[16..].iter_mut().for_each(|w| {
                *w = match bit {
                    32 => fra(&mut s, -4.0, 4.0).to_bits(),
                    16 => *w & 0x83FF_83FF | 0x3C00_3C00,
                    _ => *w & 0x0FC3_F03F_u32 | 15 << 6 | 15 << 17 | 15 << 27,
                };
            });
        }
        let n = 512;
        let punti: Vec<[f32; 4]> = (0..n).map(|_| [fra(&mut s, -2.5, 3.5), fra(&mut s, -2.5, 3.5), fra(&mut s, -1.0, livelli as f32 + 0.5), 0.0]).collect();
        let p = Shader::write(64, |g| {
            let (mem, da, a, i) = (g.buf(0), g.buf(1), g.buf(2), g.gid());
            let img = Immagine { g, mem, chi: mem, posto: g.k(0u32), come };
            let [u, v, l] = [0, 1, 2].map(|k| da.at(i * 4 + k).bits::<f32>());
            img.leggi([u, v], Some(l)).into_iter().enumerate().for_each(|(k, v)| a.put(i * 4 + k as u32, v));
        });
        let ingresso: Vec<u32> = punti.iter().flatten().map(|v| v.to_bits()).collect();
        let avuto = esegui(&p, &[], &[&mem, &ingresso], n * 4, n as u32);
        for (q, w) in punti.iter().zip(avuto.chunks(4)) {
            let l = q[2] as f64;
            let sfuma = come.sfuma[(l > 0.0) as usize];
            let l = l.clamp(0.0, livelli as f64 - 1.0);
            let (basso, peso) = if sfuma_livelli { (l.floor(), l.fract()) } else { ((l + 0.5).ceil() - 1.0, 0.0) };
            let mut incerto = !sfuma_livelli && ((l + 0.5).fract() < 1e-4 || (l + 0.5).fract() > 0.9999);
            let mut livello = |l: u32| -> [f64; 4] {
                let m = lati.map(|v| (v >> l).max(1) as i64);
                let pixel = |x: i64, y: i64| -> [f64; 4] {
                    let largo = (m[0] as usize).div_ceil(8).max(2);
                    let (x, y) = (dentro(x, m[0], come.bordo[0]) as usize, dentro(y, m[1], come.bordo[1]) as usize);
                    let da = d[2 + l as usize] as usize + ((y / 8 * largo + x / 8) * 64 + y % 8 * 8 + x % 8) * parole as usize;
                    core::array::from_fn(|k| valore(&f, k, &mem[da..da + parole as usize]))
                };
                let [x, y] = [0, 1].map(|k| q[k] as f64 * m[k] as f64);
                if !sfuma {
                    incerto |= [x, y].iter().any(|v| (v - v.round()).abs() < 1e-3);
                    return pixel(x.floor() as i64, y.floor() as i64);
                }
                let (x, y) = (x - 0.5, y - 0.5);
                let ((i, j), (a, b)) = ((x.floor() as i64, y.floor() as i64), (x - x.floor(), y - y.floor()));
                let v = [pixel(i, j), pixel(i + 1, j), pixel(i, j + 1), pixel(i + 1, j + 1)];
                core::array::from_fn(|k| (v[0][k] * (1.0 - a) + v[1][k] * a) * (1.0 - b) + (v[2][k] * (1.0 - a) + v[3][k] * a) * b)
            };
            let (a, b) = (livello(basso as u32), if peso > 0.0 { livello(basso as u32 + 1) } else { [0.0; 4] });
            if incerto {
                saltati += 1;
                continue;
            }
            visti += 1;
            // Con 8 bit i pesi sono in 256esimi.
            let largo = if f.canali[0].1 == 8 { 0.013 } else { 0.004 } * if f.numeri == Float { 4.0 } else { 1.0 };
            for k in 0..4 {
                let (ha, vuole) = (f32::from_bits(w[k]) as f64, a[k] + (b[k] - a[k]) * peso);
                assert!((ha - vuole).abs() <= largo, "giro {giro} {come:?} {lati:?} livelli {livelli} punto {q:?} valore {k}: {ha} invece di {vuole}");
            }
        }
    }
    println!("{visti} letture, {saltati} saltate");
    assert!(saltati * 20 < visti);
}
