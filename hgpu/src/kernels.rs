//! Programmi pronti, scritti nella lingua. Gli interi a 64 bit sono coppie (basso, alto).

use crate::{Program, R};

/// Coppia di registri: metà bassa e alta di un intero a 64 bit.
pub type R64 = (R, R);

/// a × (cl, ch) a 64 bit; `a.1 = None` se la metà alta di `a` è zero.
pub fn mul64<const N: usize>(p: &mut Program<N>, l: R, h: Option<R>, c: R64) -> R64 {
    let lo = p.mul(l, c.0);
    let hi = p.mul_hi(l, c.0);
    let hi = p.mad(l, c.1, hi);
    let hi = match h {
        Some(h) => p.mad(h, c.0, hi),
        None => hi,
    };
    (lo, hi)
}

/// z ^ (z >> s), con 0 < s < 32; `s` e `32 - s` sono registri costanti.
pub fn xorshr64<const N: usize>(p: &mut Program<N>, z: R64, s: R, s32: R) -> R64 {
    let a = p.shr(z.0, s);
    let b = p.shl(z.1, s32);
    let a = p.or(a, b);
    let hi = p.shr(z.1, s);
    (p.xor(z.0, a), p.xor(z.1, hi))
}

/// a + b a 64 bit.
pub fn add64<const N: usize>(p: &mut Program<N>, a: R64, b: R64) -> R64 {
    let lo = p.add(a.0, b.0);
    let carry = p.lt(lo, a.0); // !0 se c'è riporto: sottrarlo vale +1
    let hi = p.add(a.1, b.1);
    (lo, p.sub(hi, carry))
}

/// Parametri di `splitmix_sum`.
pub const SEED_LO: u8 = 0;
pub const SEED_HI: u8 = 1;
pub const START: u8 = 2;
pub const PER_THREAD: u8 = 3;
pub const END: u8 = 4;

/// Lavoro di prova (splitmix64), per la conformità e per misurare una scheda: il filo `g` somma le
/// unità `start + g·K .. min(start + (g+1)·K, end)` e scrive la somma a 64 bit nel buffer 0,
/// all'indirizzo g × 8.
pub fn splitmix_sum<const N: usize>(p: &mut Program<N>) {
    let k = |p: &mut Program<N>, v: u64| (p.konst(v as u32), p.konst((v >> 32) as u32));
    let c1 = k(p, 0x9e37_79b9_7f4a_7c15);
    let c2 = k(p, 0xbf58_476d_1ce4_e5b9);
    let c3 = k(p, 0x94d0_49bb_1331_11eb);
    let sh: [(R, R); 3] = [30, 27, 31].map(|s| (p.konst(s), p.konst(32 - s)));
    let (one, eight, four) = (p.konst(1), p.konst(8), p.konst(4));
    let seed = (p.param(SEED_LO), p.param(SEED_HI));
    let (start, per, end) = (p.param(START), p.param(PER_THREAD), p.param(END));
    let g = p.gid();
    let u = p.mad(g, per, start);
    let i = p.konst(0);
    let acc = (p.konst(0), p.konst(0));
    p.begin_loop();
    let done = p.ge(i, per);
    p.break_if(done);
    let done = p.ge(u, end);
    p.break_if(done);
    let z = mul64(p, u, None, c1);
    let z = (p.xor(z.0, seed.0), p.xor(z.1, seed.1));
    let z = xorshr64(p, z, sh[0].0, sh[0].1);
    let z = mul64(p, z.0, Some(z.1), c2);
    let z = xorshr64(p, z, sh[1].0, sh[1].1);
    let z = mul64(p, z.0, Some(z.1), c3);
    let z = xorshr64(p, z, sh[2].0, sh[2].1);
    let s = add64(p, acc, z);
    p.set(acc.0, s.0);
    p.set(acc.1, s.1);
    let n = p.add(u, one);
    p.set(u, n);
    let n = p.add(i, one);
    p.set(i, n);
    p.end_loop();
    let at = p.mul(g, eight);
    p.store(0, at, acc.0);
    let at = p.add(at, four);
    p.store(0, at, acc.1);
}

/// Per le schede senza un motore che riempie: `n` parole del buffer 0 da `at`, quattro per filo.
/// Parametri: valore, `at`, `n`.
pub fn fill<const N: usize>(p: &mut Program<N>) {
    let (v, at, n) = (p.param(0), p.param(1), p.param(2));
    let (g, one, two) = (p.gid(), p.konst(1), p.konst(2));
    let mut i = p.shl(g, two);
    for _ in 0..4 {
        let go = p.lt(i, n);
        p.begin_if(go);
        let w = p.add(at, i);
        let w = p.shl(w, two);
        p.store(0, w, v);
        p.end_if();
        i = p.add(i, one);
    }
}

/// Copia tutto il buffer 0 nel buffer 1, quattro parole per filo. Conta sui limiti dei buffer: ciò che
/// l'ultimo filo legge e scrive oltre la fine non c'è.
pub fn copy<const N: usize>(p: &mut Program<N>) {
    let (g, four, sixteen) = (p.gid(), p.konst(4), p.konst(16));
    let mut at = p.mul(g, sixteen);
    for _ in 0..4 {
        let v = p.load(0, at);
        p.store(1, at, v);
        at = p.add(at, four);
    }
}

/// Copia a righe dal buffer 0 al buffer 1, una parola per filo. Parametri, in parole: riga, tutte,
/// poi passo e inizio da dove si legge, passo e inizio dove si scrive.
pub fn copy_rect<const N: usize>(p: &mut Program<N>) {
    let [line, all, sp, sat, dp, dat] = core::array::from_fn(|i| p.param(i as u8));
    let (g, two) = (p.gid(), p.konst(2));
    let go = p.lt(g, all);
    p.begin_if(go);
    let (y, x) = (p.div(g, line), p.rem(g, line));
    let mut at = |pitch, start| {
        let w = p.mad(y, pitch, x);
        let w = p.add(w, start);
        p.shl(w, two)
    };
    let (s, d) = (at(sp, sat), at(dp, dat));
    let v = p.load(0, s);
    p.store(1, d, v);
    p.end_if();
}

/// Matrice per vettore a 8 bit con segno: il conto che riempie un modello linguistico. Il filo `g` somma
/// i prodotti tra la riga `g` del buffer 0 e il vettore nel buffer 1, e scrive i 32 bit nel buffer 2.
/// Parametro: parole di una riga (quattro numeri l'una). Solo interi: uguale su ogni scheda.
pub fn matvec8<const N: usize>(p: &mut Program<N>) {
    let words = p.param(0);
    let (g, one, two, by) = (p.gid(), p.konst(1), p.konst(2), p.konst(24));
    let row = p.mul(g, words);
    let (sum, i) = (p.konst(0), p.konst(0));
    let left: [R; 4] = [24, 16, 8, 0].map(|s| p.konst(s));
    p.begin_loop();
    let done = p.ge(i, words);
    p.break_if(done);
    let at = p.add(row, i);
    let at = p.shl(at, two);
    let a = p.load(0, at);
    let at = p.shl(i, two);
    let b = p.load(1, at);
    for l in left {
        let [x, y] = [a, b].map(|v| {
            let v = p.shl(v, l);
            p.sar(v, by)
        });
        let s = p.mad(x, y, sum);
        p.set(sum, s);
    }
    let n = p.add(i, one);
    p.set(i, n);
    p.end_loop();
    let at = p.shl(g, two);
    p.store(2, at, sum);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cpu, tgsi};

    #[test]
    fn riempire_e_copiare_a_righe() {
        let (mut f, mut c) = (Program::<64>::new(), Program::<64>::new());
        fill(&mut f);
        copy_rect(&mut c);
        let mut b = [1u32; 300];
        cpu::run(&f, &[9, 3, 261], &mut [&mut b], 261u32.div_ceil(4)).unwrap();
        assert!(b.iter().enumerate().all(|(i, &v)| v == if (3..264).contains(&i) { 9 } else { 1 }));
        // Tre righe da 5 parole: passo 8 da 2, passo 10 da 1.
        let mut a: [u32; 300] = core::array::from_fn(|i| i as u32);
        let mut d = [0u32; 300];
        cpu::run(&c, &[5, 15, 8, 2, 10, 1], &mut [&mut a, &mut d], 15).unwrap();
        for (i, &v) in d.iter().enumerate() {
            let (y, x) = (i.wrapping_sub(1) / 10, i.wrapping_sub(1) % 10);
            assert_eq!(v, if y < 3 && x < 5 { (2 + 8 * y + x) as u32 } else { 0 });
        }
    }

    #[test]
    fn matrice_per_vettore() {
        let mut p = Program::<96>::new();
        p.block = 1;
        matvec8(&mut p);
        assert_eq!(p.check(), Ok(()));
        let byte = |i: u32| (i.wrapping_mul(0x9e37_79b9) >> 11) as i8;
        let pack = |n: u32, seed: u32| (0..n).map(|w| u32::from_le_bytes(core::array::from_fn(|k| byte(seed + w * 4 + k as u32) as u8))).collect::<Vec<_>>();
        let (mut m, mut v, mut out) = (pack(7 * 5, 0), pack(5, 1000), [9u32; 8]);
        cpu::run(&p, &[5], &mut [&mut m, &mut v, &mut out], 7).unwrap();
        for g in 0..7 {
            let want: i32 = (0..20).map(|i| byte(g * 20 + i) as i32 * byte(1000 + i) as i32).sum();
            assert_eq!(out[g as usize] as i32, want);
        }
        assert_eq!(out[7], 9);
    }

    fn unit_value(seed: u64, u: u64) -> u64 {
        let mut z = seed ^ u.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    #[test]
    fn splitmix_somma_le_unita() {
        let mut p = Program::<128>::new();
        p.block = 8;
        splitmix_sum(&mut p);
        assert_eq!(p.check(), Ok(()));
        for seed in [0u64, 42, u64::MAX, 0x1234_5678_9abc_def0] {
            let (start, k, end) = (1000u32, 7u32, 1000 + 7 * 13 + 3); // l'ultimo filo è parziale
            let threads = (end - start).div_ceil(k);
            let mut out = [0u32; 32];
            let params = [seed as u32, (seed >> 32) as u32, start, k, end];
            cpu::run(&p, &params, &mut [&mut out], threads).unwrap();
            for g in 0..16u32 {
                let a = (start + g * k).min(end);
                let b = (start + (g + 1) * k).min(end);
                let want = (a..b).fold(0u64, |s, u| s.wrapping_add(unit_value(seed, u as u64)));
                let got = out[2 * g as usize] as u64 | (out[2 * g as usize + 1] as u64) << 32;
                assert_eq!(got, want, "seme {seed} filo {g}");
            }
        }
    }

    #[test]
    fn splitmix_in_tgsi() {
        let mut p = Program::<128>::new();
        splitmix_sum(&mut p);
        let mut out = [0u8; 8192];
        let n = tgsi::emit(p.code().unwrap(), &mut out).unwrap();
        let t = core::str::from_utf8(&out[..n]).unwrap();
        assert!(t.starts_with("COMP\n") && t.ends_with("END\n"));
        assert!(t.contains("STORE BUFFER[0].x") && t.contains("BGNLOOP") && t.contains("UMUL_HI"));
        // Ogni costante a 64 bit è presente come due decimali.
        for c in [2135587861u32, 2654435769, 484763065, 3210233709, 321982955, 2496678331] {
            assert!(t.contains(&c.to_string()));
        }
        eprintln!("splitmix: {} operazioni, {} registri, {} byte di TGSI", p.ops().len(), p.regs(), n);
    }
}
