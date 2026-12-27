//! Conti fra numeri di cui si sa già qualcosa: byte, parti di un intero, limiti messi due volte, confronti dall'esito scontato. È lì che
//! l'ottimizzatore toglie ciò che non serve, e i bit devono restare quelli.
use super::{Caso, Rng, IN, OPS, OUT};
use haiku_gpu::BinOp::*;
use haiku_gpu::UnOp::*;
use haiku_gpu::{Program, R};

/// Zeri coi due segni, confini degli interi, chi non è un numero.
const SCOMODI: [f32; 20] = [
    0.0, -0.0, 1.0, -1.0, 0.5, -0.5, 1.0000001, 0.99999994, 255.0, 2.5, -1.5, 2147483648.0, -2147483648.0, 2147483520.0, 4294967296.0, 1e-40, 3e38, f32::INFINITY, f32::NEG_INFINITY, f32::NAN,
];

pub fn numeri(seed: u64) -> Caso {
    let mut rng = Rng(seed ^ 0x5eed_0f_0123);
    let mut p = Box::new(Program::<OPS>::new());
    p.block = rng.of(&[1, 8, 64]);
    let input = (0..IN).map(|_| if rng.below(2) == 0 { rng.of(&SCOMODI) } else { rng.float(true) }.to_bits()).collect();
    let (g, two, zero) = (p.gid(), p.konst(2), p.konst(0));
    let mut v: Vec<R> = Vec::new();
    for k in 0..4 {
        let (by, mask) = (p.konst(2 * k + 1), p.konst(IN as u32 - 1));
        let at = p.mul(g, by);
        let at = p.and(at, mask);
        let at = p.shl(at, two);
        let w = p.load(0, at);
        let byte = p.konst(rng.of(&[255, 1, 0xffff]));
        let byte = p.and(w, byte);
        v.extend([w, p.un(IToF, byte)]);
    }
    let mut outs: Vec<(R, bool)> = Vec::new();
    for _ in 0..12 + rng.below(40) {
        // Più spesso gli ultimi: vengono conti lunghi.
        let any = |rng: &mut Rng| if rng.below(3) > 0 { v[v.len() - 1 - rng.below(3)] } else { rng.of(&v) };
        let (a, mut b, c) = (any(&mut rng), any(&mut rng), any(&mut rng));
        if rng.below(3) > 0 {
            b = p.konst(rng.of(&SCOMODI[..15]).to_bits());
        }
        let r = match rng.below(12) {
            0..=2 => p.bin(rng.of(&[FAdd, FSub, FMul, FDiv]), a, b),
            3 | 4 => p.bin(rng.of(&[FMin, FMax]), a, b),
            5 => p.un(rng.of(&[FNeg, FAbs, FSqrt, FRcp, FCeil, FTrunc, FRound]), a),
            6 => {
                let f = p.un(FFloor, a);
                p.bin(FSub, a, f)
            }
            7 => p.fmad(a, b, c),
            8 => {
                let one = p.konst(rng.of(&[1f32, 255.0, 4e9]).to_bits());
                let r = p.bin(FMax, a, zero);
                p.bin(FMin, r, one)
            }
            9 | 10 => {
                let i = p.un(rng.of(&[FToI, FToU]), a);
                outs.push((i, false));
                p.un(rng.of(&[IToF, UToF]), i)
            }
            _ => {
                let i = p.bin(rng.of(&[FLt, FGe, FEq, FNe]), a, b);
                outs.push((i, false));
                let (x, y) = rng.of(&[(a, c), (c, zero), (zero, c)]);
                p.sel(i, x, y)
            }
        };
        v.push(r);
        outs.push((r, true));
    }
    let width = p.konst(OUT as u32 * 4);
    let own = p.mul(g, width);
    let float = core::array::from_fn(|k| {
        let (r, float) = outs[(outs.len() - 1).saturating_sub(k)];
        let off = p.konst(4 * k as u32);
        let at = p.add(own, off);
        p.store(1, at, r);
        float
    });
    Caso { p, params: vec![0; 32], input, float, planes: false }
}
