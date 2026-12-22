//! Trasformate inverse di VP9, otto righe o colonne alla volta. I coefficienti stanno per colonne (`co[colonna·n + riga]`):
//! così il primo passaggio, sulle righe, li trova già pronti.

use crate::simd::V;

const C: [i16; 33] = [
    16384, 16364, 16305, 16207, 16069, 15893, 15679, 15426, 15137, 14811, 14449, 14053, 13623, 13160, 12665, 12140, 11585, 11003, 10394, 9760, 9102, 8423,
    7723, 7005, 6270, 5520, 4756, 3981, 3196, 2404, 1606, 804, 0,
];

/// `(a·cos i − b·cos j, a·cos j + b·cos i)`.
#[inline(always)]
fn rot(a: V, b: V, i: usize, j: usize) -> (V, V) {
    a.dot2(b, [C[i], -C[j], C[j], C[i]])
}

/// `(−a·cos i − b·cos j, a·cos j − b·cos i)`.
#[inline(always)]
fn tor(a: V, b: V, i: usize, j: usize) -> (V, V) {
    a.dot2(b, [-C[i], -C[j], C[j], -C[i]])
}

#[inline(always)]
fn bf(a: V, b: V) -> (V, V) {
    (a.add(b), a.sub(b))
}

#[inline(always)]
fn dct4(x: [V; 4]) -> [V; 4] {
    let (b, a) = rot(x[0], x[2], 16, 16);
    let (c, d) = rot(x[1], x[3], 24, 8);
    let ((o0, o3), (o1, o2)) = (bf(a, d), bf(b, c));
    [o0, o1, o2, o3]
}

#[inline(always)]
fn dct8(x: [V; 8]) -> [V; 8] {
    let e = dct4([x[0], x[2], x[4], x[6]]);
    let ((a4, a7), (a5, a6)) = (rot(x[1], x[7], 28, 4), rot(x[5], x[3], 12, 20));
    let ((b4, b5), (b7, b6)) = (bf(a4, a5), bf(a7, a6));
    let (c5, c6) = rot(b6, b5, 16, 16);
    let ((o0, o7), (o1, o6), (o2, o5), (o3, o4)) = (bf(e[0], b7), bf(e[1], c6), bf(e[2], c5), bf(e[3], b4));
    [o0, o1, o2, o3, o4, o5, o6, o7]
}

#[inline(always)]
fn dct16(x: [V; 16]) -> [V; 16] {
    let e = dct8([x[0], x[2], x[4], x[6], x[8], x[10], x[12], x[14]]);
    let ((a8, a15), (a9, a14)) = (rot(x[1], x[15], 30, 2), rot(x[9], x[7], 14, 18));
    let ((a10, a13), (a11, a12)) = (rot(x[5], x[11], 22, 10), rot(x[13], x[3], 6, 26));
    let ((b8, b9), (b11, b10), (b12, b13), (b15, b14)) = (bf(a8, a9), bf(a11, a10), bf(a12, a13), bf(a15, a14));
    let ((c9, c14), (c10, c13)) = (rot(b14, b9, 24, 8), tor(b13, b10, 8, 24));
    let ((d8, d11), (d9, d10), (d15, d12), (d14, d13)) = (bf(b8, b11), bf(c9, c10), bf(b15, b12), bf(c14, c13));
    let ((f10, f13), (f11, f12)) = (rot(d13, d10, 16, 16), rot(d12, d11, 16, 16));
    let o = [d8, d9, f10, f11, f12, f13, d14, d15];
    core::array::from_fn(|i| if i < 8 { e[i].add(o[7 - i]) } else { e[15 - i].sub(o[i - 8]) })
}

#[inline(always)]
fn dct32(x: &[V; 32]) -> [V; 32] {
    let e = dct16(core::array::from_fn(|i| x[2 * i]));
    let ((a16, a31), (a17, a30)) = (rot(x[1], x[31], 31, 1), rot(x[17], x[15], 15, 17));
    let ((a18, a29), (a19, a28)) = (rot(x[9], x[23], 23, 9), rot(x[25], x[7], 7, 25));
    let ((a20, a27), (a21, a26)) = (rot(x[5], x[27], 27, 5), rot(x[21], x[11], 11, 21));
    let ((a22, a25), (a23, a24)) = (rot(x[13], x[19], 19, 13), rot(x[29], x[3], 3, 29));
    let ((b16, b17), (b19, b18), (b20, b21), (b23, b22)) = (bf(a16, a17), bf(a19, a18), bf(a20, a21), bf(a23, a22));
    let ((b24, b25), (b27, b26), (b28, b29), (b31, b30)) = (bf(a24, a25), bf(a27, a26), bf(a28, a29), bf(a31, a30));
    let ((c17, c30), (c18, c29)) = (rot(b30, b17, 28, 4), tor(b29, b18, 4, 28));
    let ((c21, c26), (c22, c25)) = (rot(b26, b21, 12, 20), tor(b25, b22, 20, 12));
    let ((d16, d19), (d17, d18), (d23, d20), (d22, d21)) = (bf(b16, b19), bf(c17, c18), bf(b23, b20), bf(c22, c21));
    let ((d24, d27), (d25, d26), (d31, d28), (d30, d29)) = (bf(b24, b27), bf(c25, c26), bf(b31, b28), bf(c30, c29));
    let ((f18, f29), (f19, f28)) = (rot(d29, d18, 24, 8), rot(d28, d19, 24, 8));
    let ((f20, f27), (f21, f26)) = (tor(d27, d20, 8, 24), tor(d26, d21, 8, 24));
    let ((g16, g23), (g17, g22), (g18, g21), (g19, g20)) = (bf(d16, d23), bf(d17, d22), bf(f18, f21), bf(f19, f20));
    let ((g31, g24), (g30, g25), (g29, g26), (g28, g27)) = (bf(d31, d24), bf(d30, d25), bf(f29, f26), bf(f28, f27));
    let ((h20, h27), (h21, h26)) = (rot(g27, g20, 16, 16), rot(g26, g21, 16, 16));
    let ((h22, h25), (h23, h24)) = (rot(g25, g22, 16, 16), rot(g24, g23, 16, 16));
    let o = [g16, g17, g18, g19, h20, h21, h22, h23, h24, h25, h26, h27, g28, g29, g30, g31];
    core::array::from_fn(|i| if i < 16 { e[i].add(o[15 - i]) } else { e[31 - i].sub(o[i - 16]) })
}

#[inline(always)]
fn neg(v: V) -> V {
    V::all(0).sub(v)
}

/// `a·cos i + b·cos j` e `a·cos j − b·cos i`, coppie da sommare e sottrarre prima di arrotondare.
#[inline(always)]
fn quad(a: V, b: V, c: V, d: V, i: usize, j: usize, k: usize, l: usize) -> [V; 4] {
    let (s, t) = V::dot4(a, b, c, d, [C[i], C[j], C[k], C[l]]);
    let (u, v) = V::dot4(a, b, c, d, [C[j], -C[i], C[l], -C[k]]);
    [s, u, t, v]
}

/// Come `quad`, con la seconda coppia ruotata al contrario: `−c·cos i + d·cos j` e `c·cos j + d·cos i`, con `i`, `j` scambiati.
#[inline(always)]
fn qua2(a: V, b: V, c: V, d: V, i: usize, j: usize) -> [V; 4] {
    let (s, t) = V::dot4(a, b, c, d, [C[i], C[j], -C[j], C[i]]);
    let (u, v) = V::dot4(a, b, c, d, [C[j], -C[i], C[i], C[j]]);
    [s, u, t, v]
}

#[inline(always)]
fn adst4(x: [V; 4]) -> [V; 4] {
    const S: [i16; 4] = [5283, 9929, 13377, 15212];
    let (o0, _) = V::dot4(x[0], x[1], x[2], x[3], [S[0], S[2], S[3], S[1]]);
    let (o1, _) = V::dot4(x[0], x[1], x[2], x[3], [S[1], S[2], -S[0], -S[3]]);
    let (o2, _) = V::dot4(x[0], x[1], x[2], x[3], [S[2], 0, -S[2], S[2]]);
    let (o3, _) = V::dot4(x[0], x[1], x[2], x[3], [S[3], -S[2], S[1], -S[0]]);
    [o0, o1, o2, o3]
}

#[inline(always)]
fn adst8(x: [V; 8]) -> [V; 8] {
    let [a0, a1, a4, a5] = quad(x[7], x[0], x[3], x[4], 2, 30, 18, 14);
    let [a2, a3, a6, a7] = quad(x[5], x[2], x[1], x[6], 10, 22, 26, 6);
    let ((b0, b2), (b1, b3)) = (bf(a0, a2), bf(a1, a3));
    let [b4, b5, b6, b7] = qua2(a4, a5, a6, a7, 8, 24);
    // (x + y)·cos16 e (x − y)·cos16
    let ((c3, c2), (c7, c6)) = (rot(b2, b3, 16, 16), rot(b6, b7, 16, 16));
    [b0, neg(b4), c6, neg(c2), c3, neg(c7), b5, neg(b1)]
}

#[inline(always)]
fn adst16(x: [V; 16]) -> [V; 16] {
    let [a0, a1, a8, a9] = quad(x[15], x[0], x[7], x[8], 1, 31, 17, 15);
    let [a2, a3, a10, a11] = quad(x[13], x[2], x[5], x[10], 5, 27, 21, 11);
    let [a4, a5, a12, a13] = quad(x[11], x[4], x[3], x[12], 9, 23, 25, 7);
    let [a6, a7, a14, a15] = quad(x[9], x[6], x[1], x[14], 13, 19, 29, 3);
    let ((b0, b4), (b1, b5), (b2, b6), (b3, b7)) = (bf(a0, a4), bf(a1, a5), bf(a2, a6), bf(a3, a7));
    let [b8, b9, b12, b13] = qua2(a8, a9, a12, a13, 4, 28);
    let [b10, b11, b14, b15] = qua2(a10, a11, a14, a15, 20, 12);
    let ((c0, c2), (c1, c3)) = (bf(b0, b2), bf(b1, b3));
    let [c4, c5, c6, c7] = qua2(b4, b5, b6, b7, 8, 24);
    let ((c8, c10), (c9, c11)) = (bf(b8, b10), bf(b9, b11));
    let [c12, c13, c14, c15] = qua2(b12, b13, b14, b15, 8, 24);
    const N: i16 = -C[16];
    const P: i16 = C[16];
    let (d2, d3) = c2.dot2(c3, [N, N, P, N]);
    let (d6, d7) = c6.dot2(c7, [P, P, N, P]);
    let (d10, d11) = c10.dot2(c11, [P, P, N, P]);
    let (d14, d15) = c14.dot2(c15, [N, N, P, N]);
    [c0, neg(c8), c12, neg(c4), d6, d14, d10, d2, d3, d11, d15, d7, c5, neg(c13), c9, neg(c1)]
}

/// Somma `r` (già arrotondata) agli 8 pixel in `d`.
#[inline(always)]
unsafe fn put(d: *mut u8, r: V) {
    V::load8(d).add(r).store8(d)
}

#[inline(always)]
fn at(co: &[i16], i: usize) -> V {
    V::load(co[i..i + 8].first_chunk().unwrap())
}

/// Trasformata inversa di `co` sommata ai pixel in `d`, poi `co` torna a zero.
/// `tt`: 0 DCT, 1 ADST sulle colonne, 2 sulle righe, 3 entrambe. `far`: OR delle posizioni non nulle, dice dove finiscono i dati.
///
/// # Safety
/// `d` deve avere `n` righe da `n` pixel scrivibili ogni `s` byte.
pub unsafe fn add(co: &mut [i16; 1024], tx: usize, tt: usize, eob: usize, far: usize, d: *mut u8, s: usize) {
    let n = 4usize << tx;
    if tt == 0 && eob == 1 {
        let r14 = |v: i32| (v + 8192) >> 14;
        let v = r14(r14(co[0] as i32 * 11585) * 11585);
        co[0] = 0;
        let sh = [4, 5, 6, 6][tx];
        let v = V::all(((v + (1 << (sh - 1))) >> sh) as i16);
        for y in 0..n {
            let d = d.add(y * s);
            if n == 4 {
                V::load4(d).add(v).store4(d);
            } else {
                (0..n).step_by(8).for_each(|x| put(d.add(x), v));
            }
        }
        return;
    }
    let o = V::all(0);
    match tx {
        0 => {
            let c: &mut [i16; 16] = co.first_chunk_mut().unwrap();
            let r = |i: usize| V::load(&[c[i * 4], c[i * 4 + 1], c[i * 4 + 2], c[i * 4 + 3], 0, 0, 0, 0]);
            let x = [r(0), r(1), r(2), r(3)];
            c.fill(0);
            let x = if tt >= 2 { adst4(x) } else { dct4(x) };
            let t = V::turn([x[0], x[1], x[2], x[3], o, o, o, o]);
            let x = [t[0], t[1], t[2], t[3]];
            let x = if tt & 1 == 1 { adst4(x) } else { dct4(x) };
            for (y, v) in x.into_iter().enumerate() {
                let d = d.add(y * s);
                V::load4(d).add(v.add(V::all(8)).shr::<4>()).store4(d);
            }
        }
        1 => {
            let x = core::array::from_fn(|i| at(co, i * 8));
            co[..64].fill(0);
            let x = V::turn(if tt >= 2 { adst8(x) } else { dct8(x) });
            let x = if tt & 1 == 1 { adst8(x) } else { dct8(x) };
            for (y, v) in x.into_iter().enumerate() {
                put(d.add(y * s), v.add(V::all(16)).shr::<5>());
            }
        }
        2 => {
            // Due fasce di 8 righe; la seconda spesso è tutta zeri.
            let two = far & 8 != 0;
            let mut m = [[o; 16]; 2];
            for b in 0..1 + two as usize {
                let x: [V; 16] = core::array::from_fn(|i| at(co, i * 16 + b * 8));
                let x = if tt >= 2 { adst16(x) } else { dct16(x) };
                for h in 0..2 {
                    let t = V::turn(*x[h * 8..].first_chunk().unwrap());
                    m[h][b * 8..b * 8 + 8].copy_from_slice(&t);
                }
            }
            co[..256].fill(0);
            for (h, x) in m.into_iter().enumerate() {
                let x = if tt & 1 == 1 { adst16(x) } else { dct16(x) };
                for (y, v) in x.into_iter().enumerate() {
                    put(d.add(y * s + h * 8), v.add(V::all(32)).shr::<6>());
                }
            }
        }
        _ => {
            let bands = 1 + ((far >> 3) & 3);
            let mut m = [[o; 32]; 4];
            for b in 0..bands {
                let x: [V; 32] = core::array::from_fn(|i| at(co, i * 32 + b * 8));
                let x = dct32(&x);
                for h in 0..4 {
                    let t = V::turn(*x[h * 8..].first_chunk().unwrap());
                    m[h][b * 8..b * 8 + 8].copy_from_slice(&t);
                }
            }
            // Le colonne oltre l'ultima con dati sono già a zero.
            let last = usize::BITS - (far >> 5).leading_zeros();
            co[..32 << last].fill(0);
            for (h, x) in m.iter().enumerate() {
                for (y, v) in dct32(x).into_iter().enumerate() {
                    put(d.add(y * s + h * 8), v.add(V::all(32)).shr::<6>());
                }
            }
        }
    }
}

/// Walsh-Hadamard 4×4 dei fotogrammi senza perdita.
///
/// # Safety
/// Come [`add`], con `n` = 4.
pub unsafe fn wht(co: &mut [i16; 1024], d: *mut u8, s: usize) {
    let f = |t: [i32; 4], sh: u32| {
        let (mut a, mut c, mut d, mut b) = (t[0] >> sh, t[1] >> sh, t[2] >> sh, t[3] >> sh);
        a += c;
        d -= b;
        let e = (a - d) >> 1;
        b = e - b;
        c = e - c;
        [a - b, b, c, d + c]
    };
    let mut m = [[0i32; 4]; 4];
    for i in 0..4 {
        for (j, v) in f(core::array::from_fn(|j| co[j * 4 + i] as i32), 2).into_iter().enumerate() {
            m[j][i] = v;
        }
    }
    co[..16].fill(0);
    for (j, col) in m.into_iter().enumerate() {
        for (i, v) in f(col, 0).into_iter().enumerate() {
            let p = d.add(i * s + j);
            *p = (*p as i32 + v).clamp(0, 255) as u8;
        }
    }
}
