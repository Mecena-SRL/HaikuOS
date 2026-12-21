//! Sfondo dinamico (`art::wallpaper`) scritto nella lingua GPU di HaikuOS (`haiku_gpu`, docs/gpu-api.md).
//! Un filo per pixel. Deve dare gli stessi pixel della versione CPU: lo prova il test qui sotto.

use crate::art::wall_setup;
use haiku_gpu::{Program, R};

/// Operazioni massime del programma.
pub const OPS: usize = 1024;
/// Fili per blocco.
pub const BLOCK: u32 = 64;

/// Parametri del lancio (`params`).
pub const P_W: u8 = 0;
pub const P_H: u8 = 1;
const P_TOP: u8 = 2;
const P_HOR: u8 = 3;
const P_HILL: u8 = 4;
const P_DAY: u8 = 5;
const P_SX: u8 = 6;
const P_SY: u8 = 7;
const P_SR: u8 = 8;
const P_SUN: u8 = 9;
const P_NEAR: u8 = 10;
/// Primo pixel del lancio (si lancia a pezzi: al massimo 65535 blocchi per volta).
pub const P_BASE: u8 = 11;
pub const PARAMS: usize = 12;

/// Parametri per `w`×`h` all'ora `hour16` (in sedicesimi d'ora), con `P_BASE` = 0.
pub fn params(w: i32, h: i32, hour16: i32) -> [u32; PARAMS] {
    let s = wall_setup(w, h, hour16);
    let near = if s.day { 0xFF1F3A2A } else { 0xFF080A14 };
    [w as u32, h as u32, s.top, s.horizon, s.hill, if s.day { !0 } else { 0 }, s.sx as u32, s.sy as u32, s.sr as u32, s.sun_col, near, 0]
}

/// Valore calcolato in registri temporanei: alla fine restano liberi, il risultato è copiato in `out`.
fn scoped<const N: usize>(p: &mut Program<N>, f: impl FnOnce(&mut Program<N>) -> R) -> R {
    let out = p.reg();
    let m = p.mark();
    let r = f(p);
    p.set(out, r);
    p.release(m);
    out
}

/// `geom::mix`: (a·(255−t) + b·t) / 255 per canale, alfa compresa.
fn mix<const N: usize>(p: &mut Program<N>, a: R, b: R, t: R) -> R {
    scoped(p, |p| {
        let c255 = p.konst(255);
        let u = p.sub(c255, t);
        let mut out = None;
        for s in [24, 16, 8, 0] {
            let sh = p.konst(s);
            let x = p.shr(a, sh);
            let x = p.and(x, c255);
            let y = p.shr(b, sh);
            let y = p.and(y, c255);
            let x = p.mul(x, u);
            let y = p.mul(y, t);
            let x = p.add(x, y);
            let x = p.div(x, c255);
            let x = p.shl(x, sh);
            out = Some(match out {
                Some(o) => p.or(o, x),
                None => x,
            });
        }
        out.unwrap_or(a)
    })
}

/// `art::lerpc`: alfa piena, `t` limitato a 0..=255.
fn lerpc<const N: usize>(p: &mut Program<N>, a: R, b: R, t: R) -> R {
    scoped(p, |p| {
        let ff = p.konst(0xFF00_0000);
        let a = p.or(a, ff);
        let b = p.or(b, ff);
        let (z, c255) = (p.konst(0), p.konst(255));
        let t = p.imax(t, z);
        let t = p.imin(t, c255);
        mix(p, a, b, t)
    })
}

/// `art::hash`: intero → 0..1024.
fn hash<const N: usize>(p: &mut Program<N>, i: R, seed: R) -> R {
    scoped(p, |p| {
        let (k1, k2) = (p.konst(0x9E37_79B1), p.konst(0x85EB_CA77));
        let x = p.mul(i, k1);
        let s = p.mul(seed, k2);
        let mut x = p.xor(x, s);
        for (sh, m) in [(15, Some(0x2C1B_3C6D)), (12, Some(0x297A_2D39)), (15, None)] {
            let sh = p.konst(sh);
            let y = p.shr(x, sh);
            x = p.xor(x, y);
            if let Some(m) = m {
                let m = p.konst(m);
                x = p.mul(x, m);
            }
        }
        let m = p.konst(1023);
        p.and(x, m)
    })
}

/// `art::noise1`: rumore a valori, `x` in 1/1024, uscita 0..1024.
fn noise1<const N: usize>(p: &mut Program<N>, x: R, seed: R) -> R {
    scoped(p, |p| {
        let (ten, m, c1024, c3072, one) = (p.konst(10), p.konst(1023), p.konst(1024), p.konst(3072), p.konst(1));
        let i = p.shr(x, ten);
        let f = p.and(x, m);
        let s = p.mul(f, f);
        let s = p.div(s, c1024);
        let f2 = p.add(f, f);
        let g = p.sub(c3072, f2);
        let s = p.mul(s, g);
        let s = p.div(s, c1024);
        let a = hash(p, i, seed);
        let i1 = p.add(i, one);
        let b = hash(p, i1, seed);
        let d = p.sub(b, a);
        let d = p.mul(d, s);
        let d = p.idiv(d, c1024);
        p.add(a, d)
    })
}

/// `art::fbm1`: tre ottave.
fn fbm1<const N: usize>(p: &mut Program<N>, x: R, seed: R) -> R {
    scoped(p, |p| {
        let mut acc = None;
        for (o, wgt) in [(0u32, 4u32), (1, 2), (2, 1)] {
            let (sh, ov, wv) = (p.konst(o), p.konst(o), p.konst(wgt));
            let xo = p.shl(x, sh);
            let so = p.xor(seed, ov);
            let n = noise1(p, xo, so);
            let n = p.mul(n, wv);
            acc = Some(match acc {
                Some(a) => p.add(a, n),
                None => n,
            });
        }
        let seven = p.konst(7);
        let a = acc.unwrap_or(x);
        p.div(a, seven)
    })
}

/// `geom::isqrt` (Newton).
fn isqrt<const N: usize>(p: &mut Program<N>, v: R) -> R {
    let x = p.reg();
    p.set(x, v);
    let y = p.reg();
    let m = p.mark();
    let (one, two) = (p.konst(1), p.konst(2));
    let t = p.add(v, one);
    let t = p.div(t, two);
    p.set(y, t);
    p.begin_loop();
    let done = p.ge(y, x);
    p.break_if(done);
    p.set(x, y);
    let q = p.div(v, x);
    let s = p.add(x, q);
    let s = p.div(s, two);
    p.set(y, s);
    p.end_loop();
    p.release(m);
    x
}

/// Costruisce il programma dello sfondo: pixel `gid + P_BASE` (riga per riga) nel buffer 0.
pub fn program(p: &mut Program<OPS>) {
    p.block = BLOCK;
    let g = p.gid();
    let base = p.param(P_BASE);
    let idx = p.add(g, base);
    let (w, h) = (p.param(P_W), p.param(P_H));
    let y = p.div(idx, w);
    let yw = p.mul(y, w);
    let x = p.sub(idx, yw);
    let inside = p.lt(y, h);
    p.begin_if(inside);
    let (top, hor, hill, day) = (p.param(P_TOP), p.param(P_HOR), p.param(P_HILL), p.param(P_DAY));
    let (sx, sy, sr, sun) = (p.param(P_SX), p.param(P_SY), p.param(P_SR), p.param(P_SUN));
    let near_t = p.param(P_NEAR);
    let c1024 = p.konst(1024);
    let zero = p.konst(0);
    let v = p.mul(y, c1024);
    let v = p.div(v, h);
    let u = p.mul(x, c1024);
    let u = p.div(u, w);
    let c = p.reg();
    let sky = scoped(p, |p| {
        let (c255, c700) = (p.konst(255), p.konst(700));
        let t = p.mul(v, c255);
        let t = p.div(t, c700);
        let t = p.imin(t, c255);
        lerpc(p, top, hor, t)
    });
    p.set(c, sky);
    // Sole o luna.
    let d = scoped(p, |p| {
        let dx = p.sub(x, sx);
        let dy = p.sub(y, sy);
        let a = p.mul(dx, dx);
        let b = p.mul(dy, dy);
        let d2 = p.add(a, b);
        isqrt(p, d2)
    });
    let m = p.mark();
    let inner = p.ilt(d, sr);
    p.begin_if(inner);
    let n = scoped(p, |p| {
        let (two, k120, c255) = (p.konst(2), p.konst(120), p.konst(255));
        let t = p.sub(d, sr);
        let t = p.add(t, two);
        let t = p.imax(t, zero);
        let t = p.mul(t, k120);
        let t = p.sub(c255, t);
        lerpc(p, c, sun, t)
    });
    p.set(c, n);
    p.end_if();
    let outer = p.ige(d, sr);
    p.begin_if(outer);
    let n = scoped(p, |p| {
        let (nine, k90) = (p.konst(9), p.konst(90));
        let sr9 = p.mul(sr, nine);
        let t = p.sub(sr9, d);
        let t = p.imax(t, zero);
        let t = p.mul(t, k90);
        let t = p.idiv(t, sr9);
        lerpc(p, c, sun, t)
    });
    p.set(c, n);
    p.end_if();
    // Stelle di notte.
    let star = scoped(p, |p| {
        let (all, k77, k1019, k600) = (p.konst(!0), p.konst(77), p.konst(1019), p.konst(600));
        let (k7919, k104729) = (p.konst(7919), p.konst(104_729));
        let night = p.xor(day, all);
        let a = p.mul(x, k7919);
        let b = p.mul(y, k104729);
        let i = p.xor(a, b);
        let hs = hash(p, i, k77);
        let bright = p.lt(k1019, hs);
        let high = p.lt(v, k600);
        let s = p.and(night, outer);
        let s = p.and(s, bright);
        p.and(s, high)
    });
    p.begin_if(star);
    let n = scoped(p, |p| {
        let (white, k180) = (p.konst(0xFFFFFF), p.konst(180));
        lerpc(p, c, white, k180)
    });
    p.set(c, n);
    p.end_if();
    p.release(m);
    // Colline: dalla più lontana alla più vicina.
    let k = p.reg();
    p.set(k, zero);
    p.begin_loop();
    let m = p.mark();
    let four = p.konst(4);
    let done = p.ge(k, four);
    p.break_if(done);
    let (k560, k110, k150, k18, k1400, k900, k5000, k11) =
        (p.konst(560), p.konst(110), p.konst(150), p.konst(18), p.konst(1400), p.konst(900), p.konst(5000), p.konst(11));
    let t = p.mul(k, k110);
    let base = p.add(k560, t);
    let t = p.mul(k, k18);
    let amp = p.sub(k150, t);
    let t = p.mul(k, k900);
    let freq = p.add(k1400, t);
    let t = p.mul(u, freq);
    let t = p.div(t, c1024);
    let t2 = p.mul(k, k5000);
    let xin = p.add(t, t2);
    let seed = p.add(k11, k);
    let f = fbm1(p, xin, seed);
    let two = p.konst(2);
    let t = p.mul(f, amp);
    let t = p.mul(t, two);
    let t = p.idiv(t, c1024);
    let hy = p.sub(base, amp);
    let hy = p.add(hy, t);
    let under = p.ige(v, hy);
    p.begin_if(under);
    let n = scoped(p, |p| {
        let (k190, k55, k70, k255, k260, k110b, ff) =
            (p.konst(190), p.konst(55), p.konst(70), p.konst(255), p.konst(260), p.konst(110), p.konst(0xFF00_0000));
        let t = p.mul(k, k55);
        let fog = p.sub(k190, t);
        let fog = p.imax(fog, zero);
        let hl = p.or(hill, ff);
        let t = p.mul(k, k70);
        let near = mix(p, hl, near_t, t);
        let t = p.sub(v, hy);
        let t = p.mul(t, k255);
        let t = p.idiv(t, k260);
        let shade = p.imin(t, k110b);
        let one = p.konst(1);
        let half = p.shr(shade, one);
        let col = mix(p, near, ff, half);
        lerpc(p, col, hor, fog)
    });
    p.set(c, n);
    p.end_if();
    let one = p.konst(1);
    let n = p.add(k, one);
    p.set(k, n);
    p.release(m);
    p.end_loop();
    let four = p.konst(4);
    let at = p.mul(idx, four);
    p.store(0, at, c);
    p.end_if();
}

#[cfg(test)]
mod tests {
    use super::*;
    use haiku_gpu::{cpu, tgsi};

    #[test]
    fn uguale_alla_cpu() {
        let mut p = Program::<OPS>::new();
        program(&mut p);
        assert_eq!(p.check(), Ok(()));
        for (w, h, hour16) in [(64, 40, 12 * 16), (97, 61, 2 * 16), (80, 50, 6 * 16 + 3), (120, 30, 19 * 16 + 9), (50, 90, 23 * 16)] {
            let want = crate::art::wallpaper(w, h, hour16);
            let mut out = vec![0u32; (w * h) as usize + BLOCK as usize];
            let mut prm = params(w, h, hour16);
            // Due lanci, come nel kernel: il secondo parte da P_BASE.
            let half = (w * h / 2) as u32 / BLOCK * BLOCK;
            cpu::run(&p, &prm, &mut [&mut out], half).unwrap();
            prm[P_BASE as usize] = half;
            cpu::run(&p, &prm, &mut [&mut out], (w * h) as u32 - half).unwrap();
            for (i, (a, b)) in out.iter().zip(want.px.iter()).enumerate() {
                assert_eq!(a, b, "{w}x{h} ora {hour16}: pixel {i}");
            }
        }
        let mut text = vec![0u8; 128 * 1024];
        let n = tgsi::emit(p.code().unwrap(), &mut text).unwrap();
        eprintln!("sfondo: {} operazioni, {} registri, {} byte di TGSI", p.ops().len(), p.regs(), n);
    }
}
