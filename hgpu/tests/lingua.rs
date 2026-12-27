//! Programmi a caso sull'interprete: sempre validi, e divisi in pezzi danno lo stesso risultato.
mod caso;
use caso::{caso, numeri::numeri, Taste, DUE};
use haiku_gpu::opt::{consts, tune, Target};
use haiku_gpu::{cpu, BinOp, Code, Op, TriOp, UnOp};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

#[test]
fn programmi_a_caso_divisi_in_pezzi() {
    for seed in 0..300 {
        let c = caso(seed, Taste { wild: true, loose: true, div: true, group: true, rows: seed % 2 == 0 });
        let code = c.p.code().unwrap_or_else(|e| panic!("seme {seed}: {e:?}"));
        let at = |v: &[u32]| v.iter().map(|&x| AtomicU32::new(x)).collect::<Vec<_>>();
        let [out, all] = c.start(128);
        let b = [at(&c.input), at(&out), at(&all)];
        for first in [64, 0] {
            cpu::range(code, &c.params(128), &[&b[0], &b[1], &b[2]], first, 64).unwrap();
        }
        let got = [1, 2].map(|k: usize| b[k].iter().map(|x| x.load(Relaxed)).collect());
        assert_eq!(c.differ(&c.want(128), &got, 0.0), None, "seme {seed}");
    }
}

/// Solo ciò che ogni scheda ha.
fn base(o: &Op) -> bool {
    match o {
        Op::Un(o, ..) => matches!(o, UnOp::Mov | UnOp::Not | UnOp::FSqrt | UnOp::FToI | UnOp::IToF),
        Op::Bin(o, ..) => !matches!(o, BinOp::Rem | BinOp::IRem | BinOp::IDiv | BinOp::IMulHi | BinOp::Min | BinOp::Max | BinOp::IMin | BinOp::IMax),
        Op::Tri(o, ..) => *o == TriOp::Sel,
        _ => true,
    }
}

#[test]
fn ottimizzato_da_gli_stessi_bit() {
    let mut size = [0usize; 6];
    for seed in 0..1800 {
        let c = if seed % 3 > 0 { numeri(seed) } else { caso(seed, Taste { wild: true, loose: true, div: true, group: true, rows: seed % 2 == 0 }) };
        let want = [Some(c.want(64)), c.want_as(DUE, &c.params(64), 64)];
        for (k, t) in [Target { native: |_| true, imm: |_| false, flat: false }, Target { native: base, imm: consts, flat: true }].into_iter().enumerate() {
            let code = c.p.code().unwrap();
            let t = tune(code, t).unwrap();
            let q = t.code();
            // Senza barriere: coi registri riusati non si vede più che i rami sono di tutti.
            let ops: Vec<Op> = q.ops().iter().copied().filter(|o| *o != Op::Barrier).collect();
            Code::new(&ops, q.regs() as u32, q.block(), q.group()).unwrap_or_else(|e| panic!("seme {seed}: {e:?}"));
            let [mut out, mut all] = c.start(64);
            cpu::run_code(q, &c.params(64), &mut [&mut c.input.clone(), &mut out, &mut all], 64).unwrap();
            assert_eq!(c.differ(want[k].as_ref().unwrap(), &[out, all], 0.0), None, "seme {seed}, scheda {k}");
            size[k * 3] += code.ops().len();
            size[k * 3 + 1] += q.ops().len();
            size[k * 3 + 2] += t.temps as usize;
        }
    }
    eprintln!("operazioni {size:?}");
}

#[test]
fn divisioni_per_una_costante() {
    let odd = [1u32, 2, 3, 5, 6, 7, 9, 10, 11, 12, 25, 60, 100, 125, 641, 1000, 255, 257, 65535, 65537, 6_700_417, 0x7fff_ffff, 1 << 31, (1 << 31) + 1, !0, !0 - 1, -3i32 as u32, -7i32 as u32, -100i32 as u32, 0];
    let mut rng = caso::Rng(7);
    let mut divisors = odd.to_vec();
    divisors.extend((0..300).map(|_| rng.int()));
    let xs: Vec<u32> = odd.iter().copied().chain((0..200).map(|_| rng.int())).chain((0..14).map(|k| 1 << (2 * k))).collect();
    for d in divisors {
        let mut p = haiku_gpu::Program::<32>::new();
        p.block = 1;
        let (g, two, d4) = (p.gid(), p.konst(2), p.konst(d));
        let at = p.shl(g, two);
        let x = p.load(0, at);
        for (k, o) in [BinOp::Div, BinOp::IDiv, BinOp::Rem, BinOp::IRem].into_iter().enumerate() {
            let q = p.bin(o, x, d4);
            let at = p.shl(g, two);
            p.store(1 + k as u8, at, q);
        }
        let t = tune(p.code().unwrap(), Target { native: base, imm: consts, flat: false }).unwrap();
        assert!(d == 0 || !t.code().ops().iter().any(|o| matches!(o, Op::Bin(BinOp::Div | BinOp::IDiv | BinOp::Rem | BinOp::IRem, ..))));
        let mut out = vec![vec![0u32; xs.len()]; 4];
        let mut xin = xs.clone();
        let mut b: Vec<&mut [u32]> = vec![&mut xin];
        b.extend(out.iter_mut().map(|v| &mut v[..]));
        cpu::run_code(t.code(), &[], &mut b, xs.len() as u32).unwrap();
        for (i, &x) in xs.iter().enumerate() {
            let want = [BinOp::Div, BinOp::IDiv, BinOp::Rem, BinOp::IRem].map(|o| o.eval(x, d));
            assert_eq!([out[0][i], out[1][i], out[2][i], out[3][i]], want, "{x} / {d}");
        }
    }
}
