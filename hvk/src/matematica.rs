//! Le funzioni della libreria GLSL (`GLSL.std.450`) scritte nella nostra lingua, con la precisione che chiede Vulkan.
use crate::modulo::{Errore, Esito};
use crate::{B, F, I, U};
use alloc::{vec, vec::Vec};
use core::f32::consts::{FRAC_PI_2, LN_2, LOG2_E, PI};
use haiku_gpu::typed::Writer;

pub fn f<'a>(v: U<'a>) -> F<'a> {
    v.bits()
}
pub fn i<'a>(v: U<'a>) -> I<'a> {
    v.bits()
}
/// Gli stessi bit, come li tiene chi traduce.
pub fn b<'a, T: haiku_gpu::typed::Num>(v: haiku_gpu::typed::V<'a, T>) -> U<'a> {
    v.bits()
}

/// a₀ + a₁·z + a₂·z² + …
fn polinomio<'a>(g: &'a Writer, z: F<'a>, a: &[f32]) -> F<'a> {
    let (ultimo, altri) = a.split_last().unwrap();
    altri.iter().rev().fold(g.k(*ultimo), |r, a| r.mad(z, *a))
}
/// `a·b + c·d + …`, arrotondando ogni passo se `esatta`.
pub fn somma<'a>(v: impl IntoIterator<Item = (F<'a>, F<'a>)>, esatta: bool) -> F<'a> {
    let mut v = v.into_iter();
    let (a, b) = v.next().unwrap();
    v.fold(a * b, |s, (a, b)| if esatta { s + a * b } else { a.mad(b, s) })
}
fn quadrati<'a>(v: &[F<'a>]) -> F<'a> {
    somma(v.iter().map(|v| (*v, *v)), false)
}

/// I coefficienti di arcotangente e arcoseno sono i minimi quadrati ripesati fino al minimo errore massimo, per `x²` fra 0 e 1 e fra 0 e ¼.
fn atan<'a>(g: &'a Writer, x: F<'a>) -> F<'a> {
    const A: [f32; 8] = [-0.33333153, 0.19993773, -0.14211053, 0.10665993, -0.075521894, 0.043211564, -0.016367743, 0.002920646];
    let a = x.abs();
    let grande = a.gt(1.0);
    let t = grande.sel(a.rcp(), a);
    let z = t * t;
    let r = (t * z).mad(polinomio(g, z, &A), t);
    segno_di(grande.sel(FRAC_PI_2 - r, r), x)
}
/// `y / x` coi quattro quarti di giro.
fn atan2<'a>(g: &'a Writer, y: F<'a>, x: F<'a>) -> F<'a> {
    let (ay, ax) = (y.abs(), x.abs());
    let (basso, alto) = (ay.min(ax), ay.max(ax));
    // Due infiniti, o due zeri: fa 1, o 0.
    let r = atan(g, basso.eq(alto).sel(alto.gt(0.0).sel(1.0, 0.0), basso / alto));
    let r = ay.gt(ax).sel(FRAC_PI_2 - r, r);
    segno_di(i(b(x)).lt(0).sel(PI - r, r), y)
}
fn asin<'a>(g: &'a Writer, x: F<'a>) -> F<'a> {
    const A: [f32; 5] = [0.16666752, 0.074952975, 0.045470376, 0.024179526, 0.042166285];
    let a = x.abs();
    let grande = a.gt(0.5);
    // Vicino a 1 si parte da metà angolo.
    let z = grande.sel((1.0 - a) * 0.5, a * a);
    let t = grande.sel(z.sqrt(), a);
    let r = (t * z).mad(polinomio(g, z, &A), t);
    segno_di(grande.sel(FRAC_PI_2 - r * 2.0, r), x)
}
/// `v`, non negativo, col segno di `di`.
fn segno_di<'a>(v: F<'a>, di: F<'a>) -> F<'a> {
    f(b(v) | b(di) & 0x8000_0000)
}
fn exp<'a>(x: F<'a>) -> F<'a> {
    (x * LOG2_E).exp2()
}
fn ln<'a>(x: F<'a>) -> F<'a> {
    x.log2() * LN_2
}
fn segno<'a>(x: F<'a>) -> F<'a> {
    x.gt(0.0).sel(1.0, x.lt(0.0).sel(-1.0, x))
}
/// Un numero come `r · 2^e`, con `r` da mezzo a uno.
pub fn spezza<'a>(x: F<'a>) -> (F<'a>, I<'a>) {
    let (v, zero) = (b(x), x.eq(0.0));
    (f(zero.sel(v, v & 0x807F_FFFF | 0x3F00_0000)), zero.sel(0, i(v >> 23 & 255) - 126))
}
/// `x · 2^e`, in due passi perché il primo può non starci.
fn scala<'a>(x: F<'a>, e: I<'a>) -> F<'a> {
    let e = e.clamp(-252, 254);
    let meta = e >> 1;
    let due = |e: I<'a>| f(b(e + 127) << 23);
    x * due(meta) * due(e - meta)
}

/// Il determinante e i cofattori di una matrice quadrata, colonna per colonna.
fn cofattori<'a>(m: &[F<'a>], n: usize) -> (F<'a>, Vec<F<'a>>) {
    let a = |r: usize, c: usize| m[c * n + r];
    let due = |r: [usize; 2], c: [usize; 2]| a(r[0], c[0]) * a(r[1], c[1]) - a(r[0], c[1]) * a(r[1], c[0]);
    let altri = |k: usize| (0..n).filter(move |x| *x != k).collect::<Vec<_>>();
    let mut v = Vec::new();
    for r in 0..n {
        for c in 0..n {
            // La trasposta dei cofattori: riga e colonna scambiate.
            let (righe, colonne) = (altri(c), altri(r));
            let x = match n {
                2 => a(righe[0], colonne[0]),
                3 => due([righe[0], righe[1]], [colonne[0], colonne[1]]),
                _ => {
                    let d = |k: usize| due([righe[1], righe[2]], [colonne[(k == 0) as usize], colonne[2 - (k == 2) as usize]]);
                    a(righe[0], colonne[0]) * d(0) - a(righe[0], colonne[1]) * d(1) + a(righe[0], colonne[2]) * d(2)
                }
            };
            v.push(((r + c) % 2 == 0, x));
        }
    }
    // `v[r * n + c]` è il cofattore della riga `c` e colonna `r`: sommato lungo la prima colonna dà il determinante.
    let v: Vec<F<'a>> = v.into_iter().map(|(piu, x)| if piu { x } else { -x }).collect();
    let det = somma((0..n).map(|k| (a(k, 0), v[k])), false);
    // In uscita colonna per colonna.
    (det, (0..n * n).map(|k| v[k % n * n + k / n]).collect())
}

/// Una funzione della libreria: `v` i suoi argomenti, un numero per registro. Quelle che scrivono in memoria le fa chi traduce.
pub fn glsl<'a>(g: &'a Writer, quale: u32, v: &[Vec<U<'a>>]) -> Esito<Vec<U<'a>>> {
    let arg = |k: usize| v.get(k).filter(|v| !v.is_empty()).ok_or(Errore::Rotto("argomenti"));
    let n = arg(0)?.len();
    let lungo = |k: usize| arg(k).and_then(|a| if a.len() == n { Ok(a) } else { Err(Errore::Rotto("argomenti")) });
    let vf = |k: usize| arg(k).map(|v| v.iter().map(|x| f(*x)).collect::<Vec<_>>());
    let uno = |h: &dyn Fn(F<'a>) -> F<'a>| Ok(arg(0)?.iter().map(|x| b(h(f(*x)))).collect());
    let unoi = |h: &dyn Fn(U<'a>) -> U<'a>| Ok(arg(0)?.iter().map(|x| h(*x)).collect());
    let due = |h: &dyn Fn(F<'a>, F<'a>) -> F<'a>| Ok(arg(0)?.iter().zip(lungo(1)?).map(|(x, y)| b(h(f(*x), f(*y)))).collect());
    let duei = |h: &dyn Fn(U<'a>, U<'a>) -> U<'a>| Ok(arg(0)?.iter().zip(lungo(1)?).map(|(x, y)| h(*x, *y)).collect());
    let tre = |h: &dyn Fn(F<'a>, F<'a>, F<'a>) -> F<'a>| Ok(arg(0)?.iter().zip(lungo(1)?).zip(lungo(2)?).map(|((x, y), z)| b(h(f(*x), f(*y), f(*z)))).collect());
    let trei = |h: &dyn Fn(U<'a>, U<'a>, U<'a>) -> U<'a>| Ok(arg(0)?.iter().zip(lungo(1)?).zip(lungo(2)?).map(|((x, y), z)| h(*x, *y, *z)).collect());
    let vero = |c: B<'a>, si: U<'a>, no: U<'a>| c.sel(si, no);
    match quale {
        1 | 2 => uno(&|x| x.round()),
        3 => uno(&|x| x.trunc()),
        4 => uno(&|x| x.abs()),
        5 => unoi(&|x| b(i(x).abs())),
        6 => uno(&segno),
        7 => unoi(&|x| b(i(x).clamp(-1, 1))),
        8 => uno(&|x| x.floor()),
        9 => uno(&|x| x.ceil()),
        10 => uno(&|x| x - x.floor()),
        11 => uno(&|x| x * (PI / 180.0)),
        12 => uno(&|x| x * (180.0 / PI)),
        13 => uno(&|x| x.sin()),
        14 => uno(&|x| x.cos()),
        15 => uno(&|x| x.sin() / x.cos()),
        16 => uno(&|x| asin(g, x)),
        17 => uno(&|x| FRAC_PI_2 - asin(g, x)),
        18 => uno(&|x| atan(g, x)),
        19 => uno(&|x| (exp(x) - exp(-x)) * 0.5),
        20 => uno(&|x| (exp(x) + exp(-x)) * 0.5),
        // Oltre 10 è già 1, e i due esponenziali non ci starebbero.
        21 => uno(&|x| {
            let (a, c) = (exp(x.clamp(-10.0, 10.0)), exp(-x.clamp(-10.0, 10.0)));
            (a - c) / (a + c)
        }),
        22 => uno(&|x| segno_di(ln(x.abs() + (x * x + 1.0).sqrt()), x)),
        23 => uno(&|x| ln(x + (x * x - 1.0).sqrt())),
        24 => uno(&|x| ln((1.0 + x) / (1.0 - x)) * 0.5),
        25 => due(&|y, x| atan2(g, y, x)),
        26 => due(&|x, y| (x.log2() * y).exp2()),
        27 => uno(&exp),
        28 => uno(&ln),
        29 => uno(&|x| x.exp2()),
        30 => uno(&|x| x.log2()),
        31 => uno(&|x| x.sqrt()),
        32 => uno(&|x| x.rsq()),
        33 | 34 => {
            let m = vf(0)?;
            let lato = match n {
                4 => 2,
                9 => 3,
                16 => 4,
                _ => return Err(Errore::Rotto("matrice non quadrata")),
            };
            let (det, c) = cofattori(&m, lato);
            Ok(if quale == 33 { vec![b(det)] } else { c.into_iter().map(|c| b(c / det)).collect() })
        }
        37 | 79 => due(&|x, y| x.min(y)),
        38 => duei(&|x, y| x.min(y)),
        39 => duei(&|x, y| b(i(x).min(i(y)))),
        40 | 80 => due(&|x, y| x.max(y)),
        41 => duei(&|x, y| x.max(y)),
        42 => duei(&|x, y| b(i(x).max(i(y)))),
        43 | 81 => tre(&|x, a, z| x.clamp(a, z)),
        44 => trei(&|x, a, z| x.clamp(a, z)),
        45 => trei(&|x, a, z| b(i(x).clamp(i(a), i(z)))),
        46 => tre(&|x, y, a| y.mad(a, x * (1.0 - a))),
        48 => due(&|lato, x| x.lt(lato).sel(0.0, 1.0)),
        49 => tre(&|da, a, x| {
            let t = ((x - da) / (a - da)).clamp(0.0, 1.0);
            t * t * (3.0 - t * 2.0)
        }),
        50 => tre(&|a, x, c| a.mad(x, c)),
        53 => Ok(arg(0)?.iter().zip(lungo(1)?).map(|(x, e)| b(scala(f(*x), i(*e)))).collect()),
        54..=57 => {
            // Quanti numeri in una parola, e se hanno il segno.
            let (segno, bit) = (quale.is_multiple_of(2), if quale < 56 { 8 } else { 16 });
            let massimo = ((1u32 << (bit - segno as u32)) - 1) as f32;
            let maschera = (1u32 << bit) - 1;
            let pezzi = vf(0)?.into_iter().map(|x| if segno { b((x.clamp(-1.0, 1.0) * massimo).round().i()) & maschera } else { (x.clamp(0.0, 1.0) * massimo).round().u() });
            Ok(vec![pezzi.enumerate().map(|(k, x)| if k == 0 { x } else { x << (k as u32 * bit) }).reduce(|a, c| a | c).unwrap()])
        }
        58 => Ok(vec![f(arg(0)?[0]).half() | f(*arg(0)?.get(1).ok_or(Errore::Rotto("argomenti"))?).half() << 16]),
        60 | 61 | 63 | 64 => {
            let (segno, bit) = (quale == 60 || quale == 63, if quale < 62 { 16 } else { 8 });
            let massimo = 1.0 / ((1u32 << (bit - segno as u32)) - 1) as f32;
            let p = arg(0)?[0];
            Ok((0..32 / bit)
                .map(|k| {
                    let alto = p << (32 - bit * (k + 1));
                    b(if segno { ((i(alto) >> (32 - bit)).f() * massimo).clamp(-1.0, 1.0) } else { (alto >> (32 - bit)).f() * massimo })
                })
                .collect())
        }
        62 => Ok(vec![b((arg(0)?[0] & 0xFFFF).unhalf()), b((arg(0)?[0] >> 16).unhalf())]),
        66 => Ok(vec![b(if n == 1 { vf(0)?[0].abs() } else { quadrati(&vf(0)?).sqrt() })]),
        67 => {
            let d: Vec<F<'a>> = vf(0)?.into_iter().zip(lungo(1)?).map(|(x, y)| x - f(*y)).collect();
            Ok(vec![b(if n == 1 { d[0].abs() } else { quadrati(&d).sqrt() })])
        }
        68 => {
            let (x, y) = (vf(0)?, vf(1)?);
            if x.len() != 3 || y.len() != 3 {
                return Err(Errore::Rotto("argomenti"));
            }
            Ok([(1, 2), (2, 0), (0, 1)].map(|(j, k)| b(x[j] * y[k] - y[j] * x[k])).to_vec())
        }
        69 => {
            let x = vf(0)?;
            let k = quadrati(&x).rsq();
            Ok(x.into_iter().map(|x| b(x * k)).collect())
        }
        70 => {
            let c = somma(vf(2)?.into_iter().zip(vf(1)?), false).lt(0.0);
            Ok(vf(0)?.into_iter().map(|x| vero(c, b(x), b(-x))).collect())
        }
        71 => {
            let (x, y) = (vf(0)?, vf(1)?);
            let d = somma(y.iter().copied().zip(x.iter().copied()), false) * 2.0;
            Ok(x.into_iter().zip(y).map(|(x, y)| b(x - d * y)).collect())
        }
        72 => {
            let (x, y, eta) = (vf(0)?, vf(1)?, vf(2)?[0]);
            let d = somma(y.iter().copied().zip(x.iter().copied()), false);
            let k = 1.0 - eta * eta * (1.0 - d * d);
            let (fuori, s) = (k.lt(0.0), eta * d + k.max(0.0).sqrt());
            Ok(x.into_iter().zip(y).map(|(x, y)| b(fuori.sel(0.0, eta * x - s * y))).collect())
        }
        73 => unoi(&|x| x.lsb()),
        74 => unoi(&|x| (x ^ b(i(x) >> 31)).msb()),
        75 => unoi(&|x| x.msb()),
        _ => Err(Errore::Manca("una funzione GLSL", quale)),
    }
}
