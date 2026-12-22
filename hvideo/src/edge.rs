//! Filtro sui bordi fra i blocchi, comune a VP8 e VP9: otto linee alla volta che attraversano il bordo.

use crate::simd::V;

/// Soglie del filtro.
pub struct Lim {
    /// Differenza massima fra vicini dalla stessa parte.
    lim: V,
    /// Salto massimo sul bordo.
    blim: V,
    /// Oltre questa differenza c'è un contorno vero: si toccano meno campioni.
    thr: V,
}

impl Lim {
    /// `more`: quanto si aggiunge al livello per la soglia sul bordo.
    pub fn new(lvl: i16, sharp: i16, more: i16, thr: i16) -> Lim {
        let l = if sharp > 0 { (lvl >> (1 + (sharp > 4) as i16)).clamp(1, 9 - sharp) } else { lvl.max(1) };
        Lim { lim: V::all(l), blim: V::all(2 * (lvl + more) + l), thr: V::all(thr) }
    }

    /// Filtro semplice di VP8: conta solo il salto sul bordo, e si toccano solo i due campioni vicini.
    pub fn simple(self) -> Lim {
        Lim { lim: V::all(255), thr: V::all(-1), ..self }
    }
}

/// Larghezza del filtro: 1, 2, 3 a 4, 8 e 16 campioni; `MACRO` è quello di VP8 fra i macroblocchi.
pub const MACRO: u8 = 4;

/// Bordo orizzontale: `p` è il primo pixel sotto.
///
/// # Safety
/// Da `p` devono esserci 8 colonne e, da una parte e dall'altra, 4 righe (8 se `w` è 3) leggibili e scrivibili.
pub unsafe fn horz(p: *mut u8, s: usize, l: &Lim, w: u8) {
    let at = |k: isize| p.offset(k * s as isize);
    let r = if w == 3 { 8 } else { 4 };
    let mut v = [V::all(0); 16];
    for (k, v) in v.iter_mut().enumerate().take(8 + r).skip(8 - r) {
        *v = V::load8(at(k as isize - 8));
    }
    let n = filter(&mut v, l, w);
    for k in 8 - n..8 + n {
        v[k].store8(at(k as isize - 8));
    }
}

/// Bordo verticale: `p` è il primo pixel a destra.
///
/// # Safety
/// Come [`horz`], con righe e colonne scambiate.
pub unsafe fn vert(p: *mut u8, s: usize, l: &Lim, w: u8) {
    let mut v = [V::all(0); 16];
    if w == 3 {
        v[..8].copy_from_slice(&V::cols8(p.sub(8), s));
        v[8..].copy_from_slice(&V::cols8(p, s));
    } else {
        v[4..12].copy_from_slice(&V::cols8(p.sub(4), s));
    }
    match filter(&mut v, l, w) {
        0 => {}
        1..=3 => V::put_cols8(*v[4..].first_chunk().unwrap(), p.sub(4), s),
        _ => {
            V::put_cols8(*v.first_chunk().unwrap(), p.sub(8), s);
            V::put_cols8(*v[8..].first_chunk().unwrap(), p, s);
        }
    }
}

/// Filtra le otto linee `v[0..16]` (p7..p0, q0..q7); restituisce quanti campioni per parte possono essere cambiati.
#[inline(always)]
fn filter(v: &mut [V; 16], l: &Lim, w: u8) -> usize {
    let [p3, p2, p1, p0, q0, q1, q2, q3] = *v[4..].first_chunk().unwrap();
    let (dp, dq) = (p1.dist(p0), q1.dist(q0));
    let d = p3.dist(p2).max(p2.dist(p1)).max(dp).max(dq).max(q2.dist(q1)).max(q3.dist(q2));
    let e = p0.dist(q0);
    let off = d.gt(l.lim).or(e.add(e).add(p1.dist(q1).shr::<1>()).gt(l.blim));
    let on = off.andnot(V::all(-1));
    if !on.any() {
        return 0;
    }
    let (one, b) = (V::all(1), V::all(128));
    // Quanto spostare i campioni ai due lati, in passi di 1/8.
    let step = |f: V| (f.add(V::all(4)).byte().shr::<3>(), f.add(V::all(3)).byte().shr::<3>());
    let hev = dp.max(dq).gt(l.thr);
    if w == MACRO {
        let [a2, a1, a0, b0, b1, b2] = [p2, p1, p0, q0, q1, q2].map(|v| v.sub(b));
        let g = b0.sub(a0);
        let f = a1.sub(b1).byte().add(g).add(g).add(g).byte().and(on);
        // Su un contorno vero solo i due campioni vicini, se no tre per parte con pesi 27, 18 e 9.
        let ((f1, f2), f) = (step(f.and(hev)), hev.andnot(f));
        let [x, y, z] = [27, 18, 9].map(|k| f.mul(V::all(k)).add(V::all(63)).shr::<7>().byte());
        let r = [a2.add(z), a1.add(y), a0.add(f2).add(x), b0.sub(f1).sub(x), b1.sub(y), b2.sub(z)];
        v[5..11].copy_from_slice(&r.map(|v| v.byte().add(b)));
        return 3;
    }
    let mut flat = V::all(0);
    if w > 1 {
        let d = dp.max(dq).max(p2.dist(p0)).max(q2.dist(q0)).max(p3.dist(p0)).max(q3.dist(q0));
        flat = d.gt(one).andnot(on);
    }
    // Filtro a 4: serve se qualche linea non è piatta.
    let sharp = flat.andnot(on);
    let mut r = [p2, p1, p0, q0, q1, q2];
    let mut n = 0;
    if sharp.any() {
        n = 2;
        let [a1, a0, b0, b1] = [p1, p0, q0, q1].map(|v| v.sub(b));
        let g = b0.sub(a0);
        let f = hev.and(a1.sub(b1).byte()).add(g).add(g).add(g).byte().and(sharp);
        let (f1, f2) = step(f);
        let h = hev.andnot(f1.add(one).shr::<1>());
        r[3] = b0.sub(f1).byte().add(b);
        r[2] = a0.add(f2).byte().add(b);
        r[4] = b1.sub(h).byte().add(b);
        r[1] = a1.add(h).byte().add(b);
    }
    let mut wide = V::all(0);
    if flat.any() {
        n = 3;
        if w == 3 {
            let mut d = V::all(0);
            for k in 0..4 {
                d = d.max(v[k].dist(p0)).max(v[15 - k].dist(q0));
            }
            wide = d.gt(one).andnot(flat);
        }
        if wide.andnot(flat).any() {
            // Media dei sette campioni attorno, il centro due volte: la finestra scorre da p3 a q3.
            let x = [p3, p3, p3, p3, p2, p1, p0, q0, q1, q2, q3, q3, q3, q3];
            let mut t = p3.add(p3).add(p3).add(p2).add(p1).add(p0).add(q0).add(V::all(4));
            for k in 0..6 {
                r[k] = t.add(x[k + 4]).shr::<3>().pick(flat, r[k]);
                t = t.sub(x[k + 1]).add(x[k + 8]);
            }
        }
    }
    if wide.any() {
        let x: [V; 16] = *v;
        let at = |k: isize| x[k.clamp(0, 15) as usize];
        // Somma dei quindici campioni attorno a p6; il centro conta due volte.
        let mut t = V::all(8);
        for k in -6..=8isize {
            t = t.add(at(k));
        }
        for k in 1..15isize {
            let m = t.add(at(k)).shr::<4>();
            let below = if (5..11).contains(&k) { r[k as usize - 5] } else { at(k) };
            v[k as usize] = m.pick(wide, below);
            t = t.sub(at(k - 7)).add(at(k + 8));
        }
        return 7;
    }
    v[5..11].copy_from_slice(&r);
    n
}
