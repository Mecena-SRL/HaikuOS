//! Traduttore Maxwell/Pascal: parole note (dai listati `cuobjdump` e da Mesa), divisione di
//! `nir_lower_idiv` provata sulla CPU, e programmi tradotti eseguiti da un piccolo simulatore
//! SM50 (un filo alla volta) confrontati con l'interprete `cpu`.
use haiku_gpu::{cpu, kernels, sm50::*, Program, R};

#[test]
fn parole_note() {
    assert_eq!(exit(), 0xe300_0000_0007_000f);
    assert_eq!(nop(), 0x50b0_0000_0007_0f00);
    assert_eq!(mov_c(1, 0x20), 0x4c98_0780_0087_0001); // MOV R1, c[0x0][0x20]
    assert_eq!(s2r(0, 0x21), 0xf0c8_0000_0217_0000); // S2R R0, SR_TID.X
    assert_eq!(mov32i(1, 0), 0x0100_0000_0007_f001);
    // BRA su se stesso: offset -8.
    let bra = flow(BRA) | (0xff_fff8u64 << 20);
    assert_eq!(bra, 0xe240_0fff_ff87_000f);
}

/// `emit_udiv` sulla CPU, col reciproco IEEE al posto di MUFU.RCP.
fn udiv(n: u32, d: u32) -> u32 {
    let f2u = |x: f32| if x.is_nan() || x <= 0.0 { 0 } else if x >= 4294967296.0 { !0 } else { x as u32 };
    let mut r = f2u((1.0 / d as f32) * f32::from_bits(0x4f7f_fffe));
    let neg = r.wrapping_mul(d.wrapping_neg());
    r = r.wrapping_add(((r as u64 * neg as u64) >> 32) as u32);
    let mut q = ((n as u64 * r as u64) >> 32) as u32;
    let mut rem = n.wrapping_sub(q.wrapping_mul(d));
    if rem >= d {
        q = q.wrapping_add(1);
        rem -= d;
    }
    if rem >= d {
        q = q.wrapping_add(1);
    }
    if d == 0 { !0 } else { q }
}

#[test]
fn divisione() {
    let mut x = 0x1234_5678_9abc_def1u64;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x as u32 >> (x >> 59)
    };
    let edge = [0, 1, 2, 3, 7, 0xffff, 0x1_0000, 0x7fff_ffff, 0x8000_0000, 0xffff_fffe, 0xffff_ffff];
    for &n in &edge {
        for &d in &edge {
            assert_eq!(udiv(n, d), n.checked_div(d).unwrap_or(!0), "{n} / {d}");
        }
    }
    for _ in 0..200_000 {
        let (n, d) = (next(), next());
        assert_eq!(udiv(n, d), n.checked_div(d).unwrap_or(!0), "{n} / {d}");
    }
}

/// Simulatore SM50 per un filo: decodifica i campi usati dal traduttore.
fn sim(code: &[u32], cb: &[u32], mem: &mut [Vec<u32>], tid: u32, ctaid: u32) {
    let mut r = [0u32; 256];
    let mut p = [false; 8];
    p[7] = true;
    let mut carry = false;
    let mut stack: Vec<(u64, usize)> = Vec::new();
    let mut pc = 8usize;
    for _ in 0..1_000_000 {
        assert!(pc % 32 != 0 && pc / 4 + 1 < code.len(), "pc {pc:#x}");
        let i = code[pc / 4] as u64 | (code[pc / 4 + 1] as u64) << 32;
        let bits = |lo: u32, n: u32| (i >> lo) & ((1 << n) - 1);
        let g = |x: u64| if x == 255 { 0 } else { r[x as usize] };
        let (d, a, b) = (bits(0, 8), g(bits(8, 8)), g(bits(20, 8)));
        let guard = p[bits(16, 3) as usize] ^ (bits(19, 1) == 1);
        let target = || (pc as i64 + 8 + ((bits(20, 24) as i64) << 40 >> 40)) as usize;
        let mut next = pc + 8;
        if next % 32 == 0 {
            next += 8;
        }
        let mut w = None;
        if guard {
            // Le forme con costante a 32 bit hanno 12 bit di codice.
            // e alcuni campi (tipo, confronto, segno) cadono nei 4 bit bassi del codice.
            const KNOWN: [u64; 33] = [
                0xe300, 0x50b0, 0x0100, 0x5c98, 0x4c98, 0xf0c8, 0x5c10, 0x1c00, 0x4c10, 0x5b60, 0x5ca0, 0x5c20, 0x5c40, 0x5c48, 0x5c28, 0x5c38, 0x5a00,
                0x3400, 0x5c58, 0x5c68, 0x1e00, 0x5080, 0x5cb8, 0x5cb0, 0xeed0, 0xeed8, 0xe290, 0xe2a0, 0xe2b0, 0xf0f8, 0xe340, 0xe350, 0xe240,
            ];
            let x = i >> 48;
            let code = match i >> 52 {
                0x010 | 0x1c0 | 0x1e0 => i >> 52 << 4,
                _ => [x, x & !7, x & !0xf].into_iter().find(|c| KNOWN.contains(c)).unwrap_or(x),
            };
            match code {
                0xe300 => return,
                0x50b0 => {}
                0x0100 => w = Some(bits(20, 32) as u32),
                0x5c98 => w = Some(b),
                0x4c98 => w = Some(cb[bits(20, 14) as usize]),
                0xf0c8 => w = Some(if bits(20, 8) == 0x21 { tid } else { ctaid }),
                0x5c10 => w = Some(a.wrapping_add(if bits(48, 1) == 1 { b.wrapping_neg() } else { b })),
                0x1c00 => w = Some(a.wrapping_add(bits(20, 32) as u32)),
                0x4c10 => {
                    let c = cb[bits(20, 14) as usize] as u64;
                    let s = a as u64 + c + if bits(43, 1) == 1 { carry as u64 } else { 0 };
                    if bits(47, 1) == 1 {
                        carry = s >> 32 != 0;
                    }
                    w = Some(s as u32);
                }
                0x5b60 => {
                    let (x, y) = if bits(48, 1) == 1 { (a as i32 as i64, b as i32 as i64) } else { (a as i64, b as i64) };
                    let v = match bits(49, 3) {
                        1 => x < y,
                        2 => x == y,
                        5 => x != y,
                        6 => x >= y,
                        c => panic!("isetp {c}"),
                    };
                    p[bits(3, 3) as usize] = v;
                }
                0x5ca0 => w = Some(if p[bits(39, 3) as usize] ^ (bits(42, 1) == 1) { a } else { b }),
                0x5c20 => {
                    let min = p[bits(39, 3) as usize] ^ (bits(42, 1) == 1);
                    let (x, y) = (a as i32, b as i32);
                    w = Some(if min { x.min(y) } else { x.max(y) } as u32);
                }
                0x5c40 => w = Some(match bits(41, 2) {
                    0 => a & b,
                    1 => a | b,
                    _ => a ^ b,
                }),
                0x5c48 => w = Some(a << (b & 31)),
                0x5c28 => w = Some(a >> (b & 31)),
                0x5c38 => w = Some(if bits(39, 1) == 1 { ((a as u64 * b as u64) >> 32) as u32 } else { a.wrapping_mul(b) }),
                0x5a00 => w = Some(a.wrapping_mul(b).wrapping_add(g(bits(39, 8)))),
                0x3400 => w = Some(a.wrapping_mul(bits(20, 19) as u32).wrapping_add(g(bits(39, 8)))),
                0x5c58 => w = Some((f32::from_bits(a) + f32::from_bits(b)).to_bits()),
                0x5c68 => w = Some((f32::from_bits(a) * f32::from_bits(b)).to_bits()),
                0x1e00 => w = Some((f32::from_bits(a) * f32::from_bits(bits(20, 32) as u32)).to_bits()),
                0x5080 => w = Some((1.0 / f32::from_bits(a)).to_bits()),
                0x5cb8 => w = Some((b as f32).to_bits()),
                0x5cb0 => {
                    let x = f32::from_bits(b);
                    w = Some(if x.is_nan() || x <= 0.0 { 0 } else if x >= 4294967296.0 { !0 } else { x as u32 });
                }
                0xeed0 | 0xeed8 => {
                    let at = a as u64 | (g(bits(8, 8) + 1) as u64) << 32;
                    let (buf, off) = ((at >> 32) as usize - 1, (at as u32 / 4) as usize);
                    if code == 0xeed0 {
                        w = Some(mem[buf][off]);
                    } else {
                        mem[buf][off] = g(d);
                    }
                }
                0xe290 => stack.push((0xe290, target())),
                0xe2a0 => stack.push((0xe2a0, target())),
                0xe2b0 => stack.push((0xe2b0, target())),
                0xf0f8 | 0xe340 | 0xe350 => {
                    let want = match code {
                        0xf0f8 => 0xe290,
                        0xe340 => 0xe2a0,
                        _ => 0xe2b0,
                    };
                    loop {
                        let (k, t) = stack.pop().expect("pila vuota");
                        if k == want {
                            next = t;
                            break;
                        }
                    }
                }
                c => panic!("istruzione {c:#x} a {pc:#x}"),
            }
        }
        if let (Some(v), true) = (w, d != 255) {
            r[d as usize] = v;
        }
        pc = next;
    }
    panic!("troppi passi");
}

/// Traduce, poi confronta simulatore e interprete su `threads` fili.
fn same<const N: usize>(p: &Program<N>, params: &[u32], bufs: &[Vec<u32>], threads: u32) {
    let mut code = [0u32; 8192];
    let n = emit(p.code().unwrap(), &mut code).unwrap();
    let code = &code[..n];
    for g in code.chunks(8) {
        let c = g[0] as u64 | (g[1] as u64) << 32;
        for s in 0..3 {
            assert_eq!((c >> (21 * s)) & 15, 15);
        }
    }
    let mut want: Vec<Vec<u32>> = bufs.to_vec();
    {
        let mut refs: Vec<&mut [u32]> = want.iter_mut().map(|b| b.as_mut_slice()).collect();
        cpu::run(p, params, &mut refs, threads).unwrap();
    }
    let mut cb = vec![0u32; (CB_SIZE / 4) as usize];
    cb[..params.len()].copy_from_slice(params);
    for b in 0..4 {
        cb[(CB_BUFS / 4) as usize + 2 * b + 1] = b as u32 + 1; // buffer b a (b+1) << 32
    }
    let mut got: Vec<Vec<u32>> = bufs.to_vec();
    got.resize(4, Vec::new());
    for gid in 0..threads.div_ceil(p.block) * p.block {
        sim(code, &cb, &mut got, gid % p.block, gid / p.block);
    }
    assert_eq!(&got[..bufs.len()], &want[..]);
}

#[test]
fn splitmix() {
    let mut p = Program::<256>::new();
    kernels::splitmix_sum(&mut p);
    let params = [0x1234_5678, 0x9abc_def0, 100, 7, 600];
    same(&p, &params, &[vec![0; 2 * 128]], 128);
}

#[test]
fn controllo_e_divisioni() {
    // Per ogni filo: cicli con uscite, condizioni annidate, divisioni, confronti.
    let mut p = Program::<128>::new();
    p.block = 32;
    let g = p.gid();
    let four = p.konst(4);
    let at = p.mul(g, four);
    let x = p.load(0, at);
    let y = p.load(1, at);
    let acc = p.konst(0);
    let i = p.konst(0);
    let one = p.konst(1);
    let ten = p.konst(10);
    p.begin_loop();
    let stop = p.ge(i, ten);
    p.break_if(stop);
    let lt = p.ilt(x, y);
    p.begin_if(lt);
    let q = p.idiv(y, x);
    let s = p.add(acc, q);
    p.set(acc, s);
    let big = p.ge(acc, ten);
    p.begin_if(big);
    let m = p.imax(acc, x);
    p.set(acc, m);
    p.break_if(big);
    p.end_if();
    p.end_if();
    let d = p.div(x, y);
    let s = p.xor(acc, d);
    p.set(acc, s);
    let n = p.add(i, one);
    p.set(i, n);
    p.end_loop();
    let f = p.mul(x, y);
    let f = p.add(f, x);
    let m = p.imin(acc, f);
    let s = p.shl(m, one);
    let s = p.shr(s, one);
    let h = p.mul_hi(s, y);
    let o = p.or(h, acc);
    let o = p.and(o, s);
    let o = p.sub(o, x);
    p.store(2, at, o);
    let xs: Vec<u32> = (0..64u32).map(|k| (k.wrapping_mul(0x9e37_79b9) >> (k % 29)) ^ if k % 3 == 0 { 0x8000_0000 } else { 0 }).collect();
    let ys: Vec<u32> = (0..64u32).map(|k| if k % 7 == 0 { 0 } else { k.wrapping_mul(0x85eb_ca6b) >> (k % 31) }).collect();
    same(&p, &[], &[xs, ys, vec![0; 64]], 64);
}

#[test]
fn limiti() {
    let mut p = Program::<4>::new();
    let a = p.konst(1);
    p.store(0, a, a);
    let mut small = [0u32; 4];
    assert!(emit(p.code().unwrap(), &mut small).is_err());
    let _ = R(0);
    // I programmi della libreria si traducono tutti.
    let mut code = [0u32; 8192];
    assert!(emit(haiku_gpu::rgba32::program().code().unwrap(), &mut code).is_ok());
    assert!(emit(haiku_gpu::resize::program().code().unwrap(), &mut code).is_ok());
}

#[test]
fn qmd_come_nvc0() {
    // Attesi dal C: `gp100_compute_setup_launch_desc` con le macro di `drf.h` e `clc0c0qmd.h`.
    let c = |prog, regs, block, groups, cbuf| Launch { prog, regs, block, groups, cbuf }.qmd();
    let mut a = [0u32; 64];
    for (i, v) in [(4, 0x40), (11, 0x0401_4000), (12, 2), (13, 1), (14, 1), (18, 0x40_0021), (19, 0x1_0001), (20, 1), (30, 0x1800_0000), (31, 0x800), (32, 0xfff_ff00), (33, 0x60_0000)] {
        a[i] = v;
    }
    assert_eq!(c(0, 24, 64, 2, 0xfff_ff00), a);
    for (i, v) in [(8, 0x1000), (12, 0xffff), (18, 0x400_0021), (30, 0x2800_0000), (32, 0x71fb_04cb), (33, 0x60_011f)] {
        a[i] = v;
    }
    assert_eq!(c(0x1000, 40, 1024, 0xffff, 1_234_567_890_123), a);
}
