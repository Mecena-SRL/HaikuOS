//! Il traduttore dei programmi: contro il Vulkan di Mesa, contro i valori veri delle funzioni, e coi programmi guasti.
mod banco;

use haiku_gpu::opt::{tune, Target};
use haiku_gpu::{Op, TriOp};
use std::fs;

const QUI: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/programmi/");

fn programma(nome: &str) -> Vec<u32> {
    banco::parole(&fs::read(format!("{QUI}{nome}")).unwrap())
}

/// I programmi a caso di `prove/genera.py`, com'escono da glslang e passati da spirv-opt: le stesse parole di Mesa.
#[test]
fn come_mesa() {
    let entra = banco::entrata();
    for riga in fs::read_to_string(format!("{QUI}mesa.txt")).unwrap().lines() {
        let (nome, atteso) = riga.split_once(' ').unwrap();
        let s = banco::traduci(&programma(nome), &[]).unwrap();
        for compila in [false, true] {
            let v = banco::esegui(s.code().unwrap(), &entra, 16384, [3, 2, 1], compila);
            // Dalla parola 128 ci sono dei float: il segno dello zero non conta.
            let trita = v.iter().enumerate().fold(0xcbf2_9ce4_8422_2325u64, |h, (k, &w)| {
                let w = if k >= 128 && w == 1 << 31 { 0 } else { w };
                (h ^ w as u64).wrapping_mul(0x100_0000_01b3)
            });
            assert_eq!(format!("{trita:016x}"), atteso, "{nome}, compilato: {compila}");
        }
    }
}

/// Un programma che non chiede di tenere separati prodotti e somme li fa insieme: dove si fanno lo stesso in due conti dà gli stessi bit.
/// `PROGRAMMI` è una cartella con altri programmi da provare.
#[test]
fn prodotti_e_somme() {
    let entra = banco::entrata();
    let cartella = std::env::var("PROGRAMMI").unwrap_or(QUI.into());
    let insieme = |c: &[Op]| c.iter().filter(|o| matches!(o, Op::Tri(TriOp::FMad, ..))).count();
    let mut fusi = 0;
    for nome in fs::read_dir(cartella).unwrap().map(|f| f.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "spv") && !p.ends_with("funzioni.spv")) {
        let spv = banco::parole(&fs::read(&nome).unwrap());
        // Senza le decorazioni (71) che tengono separati (42) i conti di un valore.
        let (mut libero, mut da) = (spv[..5].to_vec(), 5);
        while da < spv.len() {
            let n = (spv[da] >> 16) as usize;
            if spv[da] as u16 != 71 || spv[da + 2] != 42 {
                libero.extend(&spv[da..da + n]);
            }
            da += n;
        }
        let [s, l] = [&spv, &libero].map(|p| banco::traduci(p, &[]).unwrap());
        let due = Target { native: |o| !matches!(o, Op::Tri(TriOp::FMad, ..)), imm: |_| false, flat: false };
        let [a, b] = [s.code(), l.code()].map(|c| tune(c.unwrap(), due).unwrap());
        fusi += insieme(l.code().unwrap().ops()) - insieme(s.code().unwrap().ops());
        let [a, b] = [a, b].map(|c| banco::esegui(c.code(), &entra, 16384, [3, 2, 1], false));
        assert!(a == b, "{}", nome.display());
    }
    assert!(fusi > 20, "solo {fusi}");
}

/// Un nome, il valore vero, e quanto ci si può scostare: unità dell'ultima cifra, o in assoluto.
type Vera = (&'static str, fn(f64, f64, f64) -> f64, f64, f64);

#[test]
fn funzioni() {
    let vere: &[Vera] = &[
        ("sin", |x, _, _| x.sin(), 2.0, 1e-6),
        ("cos", |x, _, _| x.cos(), 2.0, 1e-6),
        ("tan", |x, _, _| x.tan(), 200.0, 1e-5),
        ("asin", |x, _, _| x.clamp(-1.0, 1.0).asin(), 3.0, 0.0),
        ("acos", |x, _, _| x.clamp(-1.0, 1.0).acos(), 6.0, 0.0),
        ("atan", |x, _, _| x.atan(), 2.0, 0.0),
        ("atan2", |x, y, _| y.atan2(x), 3.0, 0.0),
        ("sinh", |x, _, _| x.sinh(), 130.0, 1e-6),
        ("cosh", |x, _, _| x.cosh(), 130.0, 0.0),
        ("tanh", |x, _, _| x.tanh(), 4.0, 3e-7),
        ("asinh", |x, _, _| x.asinh(), 4.0, 6e-7),
        ("acosh", |x, _, _| ((x.abs() as f32 + 1.0) as f64).acosh(), 8.0, 1e-4),
        ("atanh", |x, _, _| ((x.clamp(-1.0, 1.0) as f32 * 0.99f32) as f64).atanh(), 8.0, 1e-6),
        ("exp", |x, _, _| x.exp(), 130.0, 0.0),
        ("exp2", |x, _, _| x.exp2(), 3.0, 0.0),
        ("log", |x, _, _| x.abs().ln(), 3.0, 1e-7),
        ("log2", |x, _, _| x.abs().log2(), 3.0, 1e-7),
        ("sqrt", |x, _, _| x.abs().sqrt(), 1.0, 0.0),
        ("inversesqrt", |x, _, _| 1.0 / x.abs().sqrt(), 2.0, 0.0),
        ("pow", |x, y, _| x.abs().powf(y), 500.0, 0.0),
        ("roundEven", |x, _, _| x.round_ties_even(), 0.0, 0.0),
        ("trunc", |x, _, _| x.trunc(), 0.0, 0.0),
        ("floor", |x, _, _| x.floor(), 0.0, 0.0),
        ("ceil", |x, _, _| x.ceil(), 0.0, 0.0),
        ("fract", |x, _, _| x - x.floor(), 1.0, 0.0),
        ("sign", |x, _, _| if x == 0.0 { 0.0 } else { x.signum() }, 0.0, 0.0),
        ("mod", |x, y, _| x - y * (x / y).floor(), 2.0, 1e-4),
        ("div", |x, y, _| x / y, 1.0, 0.0),
        ("min", |x, y, _| x.min(y), 0.0, 0.0),
        ("max", |x, y, _| x.max(y), 0.0, 0.0),
        ("clamp", |x, _, _| x.clamp(-1.5, 2.5), 0.0, 0.0),
        ("mix", |x, y, _| x * 0.75 + y * 0.25, 2.0, 1e-5),
        ("step", |x, y, _| if y < x { 0.0 } else { 1.0 }, 0.0, 0.0),
        ("smoothstep", |x, _, _| ((x + 2.0) / 5.0).clamp(0.0, 1.0).powi(2) * (3.0 - 2.0 * ((x + 2.0) / 5.0).clamp(0.0, 1.0)), 4.0, 1e-6),
        ("fma", |x, y, z| x * y + z, 1.0, 1e-3),
        ("ldexp", |x, y, _| x * y.trunc().exp2(), 0.0, 0.0),
        ("frexp", |x, _, _| if x == 0.0 { 0.0 } else { x / (x.abs().log2().floor() + 1.0).exp2() }, 0.0, 0.0),
        ("frexp, esponente", |x, _, _| if x == 0.0 { 0.0 } else { x.abs().log2().floor() + 1.0 }, 0.0, 0.0),
        ("modf, intero", |x, _, _| x.trunc(), 0.0, 0.0),
        ("modf", |x, _, _| x.fract(), 0.0, 0.0),
        ("length", |x, y, z| (x * x + y * y + z * z).sqrt(), 2.0, 0.0),
        ("distance", |x, y, z| ((x - z).powi(2) + (y - x).powi(2)).sqrt(), 3.0, 0.0),
        ("normalize", |x, y, z| y / (x * x + y * y + z * z).sqrt(), 3.0, 0.0),
        ("cross", |_, y, z| y - z * z, 2.0, 1e-3),
        ("faceforward", |x, y, z| if z * y < 0.0 { x } else { -x }, 0.0, 0.0),
        ("reflect", |_, y, _| -y, 0.0, 0.0),
        ("determinant 2", |x, y, z| x - z * y, 2.0, 1e-3),
        ("determinant 3", |x, y, z| x * (z * 3.0 - 2.0 * x) - (3.0 * y - 2.0 * z) + y * (y * x - z * z), 8.0, 1e-1),
        ("inverse 3", |_, _, _| 1.0, 0.0, 2e-2),
        ("inverse 4", |_, _, _| 1.0, 0.0, 2e-2),
        ("half", |_, y, _| (y as f32 as f64 * 1024.0 / 2f64.powi(y.abs().log2().floor() as i32)).round_ties_even() / 1024.0 * 2f64.powi(y.abs().log2().floor() as i32), 0.0, 6e-8),
        ("unorm", |x, _, _| (x.abs().min(1.0) * 255.0).round_ties_even() / 255.0, 2.0, 0.0),
        ("snorm", |x, _, _| (x.clamp(-1.0, 1.0) * 32767.0).round_ties_even() / 32767.0, 2.0, 0.0),
    ];
    const N: usize = 512;
    let mut entra: Vec<f32> = banco::entrata().iter().chain(&banco::entrata()).take(3 * N).map(|&w| {
        // Tre misure: fino a 8, a 1, a 60.
        (w >> 9) as f32 / (1 << 22) as f32 * [8.0, 1.0, 60.0][w as usize % 3] - [8.0, 1.0, 60.0][w as usize % 3]
    }).collect();
    entra[..8].copy_from_slice(&[0.0, 1.0, -1.0, 0.5, -0.5, 2.0, 1e-5, 100.5]);
    let s = banco::traduci(&programma("funzioni.spv"), &[]).unwrap();
    let v = banco::esegui(s.code().unwrap(), &entra.iter().map(|v| v.to_bits()).collect::<Vec<_>>(), N * vere.len(), [N as u32 / 16, 1, 1], true);
    for ((nome, vera, cifre, scarto), v) in vere.iter().zip(v.chunks(N)) {
        for i in 0..N {
            let [x, y, z] = [0, 1, 2].map(|k| entra[i + k * N] as f64);
            let (t, v) = (vera(x, y, z), f32::from_bits(v[i]));
            // Oltre ciò che un float sa tenere, e fra i numeri che le schede azzerano, non si guarda.
            if !t.is_finite() || t.abs() > 3e38 || t != 0.0 && t.abs() < 1.2e-38 {
                continue;
            }
            let e = (v as f64 - t).abs();
            let cifra = f64::from((t.abs() as f32).next_up() - t.abs() as f32);
            assert!(e <= scarto.max(cifre * cifra) || v == t as f32, "{nome}({x}, {y}, {z}) = {v}, vero {t}: {:.1} cifre", e / cifra);
        }
    }
}

/// Programmi guasti: chi traduce dice di no, o dà un programma che la lingua accetta o rifiuta; non si ferma mai male.
#[test]
fn guasti() {
    let mut seme = 88172645463325252u64;
    let mut caso = |n: usize| {
        seme ^= seme << 13;
        seme ^= seme >> 7;
        seme ^= seme << 17;
        (seme >> 11) as usize % n
    };
    let (mut si, mut no) = (0, 0);
    for nome in ["60065-opt.spv", "60052-opt.spv", "50033.spv", "funzioni.spv"] {
        let buono = programma(nome);
        for _ in 0..150 {
            let mut w = buono.clone();
            for _ in 0..1 + caso(3) {
                let k = 5 + caso(w.len() - 5);
                w[k] = match caso(5) {
                    0 => w[5 + caso(w.len() - 5)],
                    1 => w[k] ^ 1 << caso(32),
                    2 => caso(w[3] as usize) as u32,
                    3 => caso(500) as u32 | w[k] & 0xFFFF_0000,
                    _ => [0, !0, 1 << 31, 0x10000][caso(4)],
                };
            }
            w.truncate(if caso(20) == 0 { caso(w.len()) } else { w.len() });
            match banco::traduci(&w, &[]).map(|s| s.code().map(|_| ())) {
                Ok(Ok(())) => si += 1,
                _ => no += 1,
            }
        }
    }
    assert!(si > 10 && no > 100, "{si} tradotti, {no} rifiutati");
}

/// Trenta funzioni, ognuna chiama due volte la prossima: copiarle tutte non finirebbe mai.
#[test]
fn a_catena() {
    let mut w = vec![0x0723_0203, 0x1_0000, 0, 200, 0];
    let mut op = |codice: u32, resto: &[u32]| {
        w.push((resto.len() as u32 + 1) << 16 | codice);
        w.extend_from_slice(resto);
    };
    op(17, &[1]);
    op(14, &[0, 1]);
    op(15, &[5, 10, 0x6e69_616d, 0]);
    op(16, &[10, 17, 1, 1, 1]);
    op(19, &[1]);
    op(33, &[2, 1]);
    for k in 10..40 {
        op(54, &[1, k, 0, 2]);
        op(248, &[k + 100]);
        if k < 39 {
            op(57, &[1, k + 40, k + 1]);
            op(57, &[1, k + 70, k + 1]);
        }
        op(253, &[]);
        op(56, &[]);
    }
    assert!(matches!(banco::traduci(&w, &[]), Err(hvk::modulo::Errore::Grande)));
}
