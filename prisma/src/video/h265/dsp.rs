//! Trasformate inverse, predizione intra e compensazione del movimento di H.265.
//! I cicli interni lavorano su righe intere di interi a 16 bit, così il compilatore li vettorizza.
use super::tab::DCT;
use alloc::vec::Vec;

const DST: [[i16; 4]; 4] = [[29, 55, 74, 84], [74, 74, 0, -74], [84, -29, -74, 55], [55, -84, 74, -29]];

/// Una passata della DCT inversa su `L` colonne alla volta. `src` ha `rows` righe di `N` coefficienti, di cui contano le
/// prime `cols` colonne; la colonna `x` diventa la riga `x` di `dst`.
///
/// Le righe pari della matrice sono simmetriche e le dispari antisimmetriche: basta calcolarne metà.
#[inline(always)]
fn pass<const N: usize, const L: usize>(src: &[i16], rows: usize, cols: usize, dst: &mut [i16], sh: u32) {
    let add = 1 << (sh - 1);
    for x in (0..cols).step_by(L) {
        let mut half = [[[0i32; L]; 16]; 2];
        for (j, r) in src.chunks_exact(N).take(rows).enumerate() {
            let s: &[i16; L] = r[x..x + L].try_into().unwrap();
            if *s == [0; L] {
                continue;
            }
            let basis = &DCT[j * 32 / N];
            for (acc, &b) in half[j & 1][..N / 2].iter_mut().zip(basis) {
                for k in 0..L {
                    acc[k] += b as i32 * s[k] as i32;
                }
            }
        }
        let dst: &mut [i16] = &mut dst[x * N..(x + L) * N];
        for i in 0..N / 2 {
            let (e, o) = (&half[0][i], &half[1][i]);
            for k in 0..L {
                dst[k * N + i] = ((e[k] + o[k] + add) >> sh).clamp(-32768, 32767) as i16;
                dst[k * N + N - 1 - i] = ((e[k] - o[k] + add) >> sh).clamp(-32768, 32767) as i16;
            }
        }
    }
}

/// Trasformata inversa di un blocco di lato 2^`log2` in ordine raster: i residui sostituiscono i coefficienti.
/// Quelli non nulli stanno nelle prime `maxx` colonne e `maxy` righe.
pub fn inverse_transform(c: &mut [i16], tmp: &mut [i16], log2: u32, maxx: usize, maxy: usize) {
    if maxx == 1 && maxy == 1 {
        // Solo la componente continua.
        let v = ((c[0] as i32 * 64 + 64) >> 7) * 64;
        c[..1 << (2 * log2)].fill(((v + 2048) >> 12) as i16);
        return;
    }
    macro_rules! both {
        ($n:literal, $l:literal) => {{
            pass::<$n, $l>(c, maxy, maxx, tmp, 7);
            pass::<$n, $l>(tmp, maxx, $n, c, 12);
        }};
    }
    match log2 {
        2 => both!(4, 4),
        3 => both!(8, 8),
        4 => both!(16, 8),
        _ => both!(32, 8),
    }
}

/// La trasformata 4×4 dei blocchi intra di luma.
pub fn inverse_dst(c: &mut [i16]) {
    for sh in [7, 12] {
        let s: [i16; 16] = c[..16].try_into().unwrap();
        for x in 0..4 {
            for i in 0..4 {
                let v: i32 = (0..4).map(|j| DST[j][i] as i32 * s[j * 4 + x] as i32).sum();
                c[x * 4 + i] = ((v + (1 << (sh - 1))) >> sh).clamp(-32768, 32767) as i16;
            }
        }
    }
}

pub fn transform_skip(c: &mut [i16]) {
    c.iter_mut().for_each(|v| *v = (((*v as i32) << 7) + 2048 >> 12) as i16);
}

/// Somma i residui `c`, di lato `n`, ai pixel.
pub fn add(out: &mut [u8], stride: usize, c: &[i16], n: usize) {
    #[inline(always)]
    fn rows<const N: usize>(out: &mut [u8], stride: usize, c: &[i16]) {
        for (o, c) in out.chunks_mut(stride).zip(c.chunks_exact(N)) {
            let o: &mut [u8; N] = (&mut o[..N]).try_into().unwrap();
            for i in 0..N {
                o[i] = (o[i] as i16).saturating_add(c[i]).clamp(0, 255) as u8;
            }
        }
    }
    let c = &c[..n * n];
    match n {
        4 => rows::<4>(out, stride, c),
        8 => rows::<8>(out, stride, c),
        16 => rows::<16>(out, stride, c),
        _ => rows::<32>(out, stride, c),
    }
}

const ANGLE: [i32; 35] = [0, 0, 32, 26, 21, 17, 13, 9, 5, 2, 0, -2, -5, -9, -13, -17, -21, -26, -32, -26, -21, -17, -13, -9, -5, -2, 0, 2, 5, 9, 13, 17, 21, 26, 32];
const INV_ANGLE: [i32; 15] = [-4096, -1638, -910, -630, -482, -390, -315, -256, -315, -390, -482, -630, -910, -1638, -4096];


/// I vicini di un blocco: `[0]` è l'angolo, poi i pixel verso il basso o verso destra (due volte il lato).
pub type Border = [u8; 65];

/// Filtra i vicini prima della predizione (8.4.4.2.3); `strong` = permesso il filtro forte.
pub fn smooth(left: &mut Border, top: &mut Border, n: usize, strong: bool) {
    let (l, t) = (*left, *top);
    let flat = |b: &Border| (b[0] as i32 + b[2 * n] as i32 - 2 * b[n] as i32).abs() < 8;
    if strong && n == 32 && flat(&l) && flat(&t) {
        for (o, b) in [(left, l), (top, t)] {
            for i in 1..64 {
                o[i] = (((64 - i) * b[0] as usize + i * b[64] as usize + 32) >> 6) as u8;
            }
        }
    } else {
        let corner = ((l[1] as u16 + 2 * l[0] as u16 + t[1] as u16 + 2) >> 2) as u8;
        for (o, b) in [(left, l), (top, t)] {
            for i in 1..2 * n {
                o[i] = ((b[i + 1] as u16 + 2 * b[i] as u16 + b[i - 1] as u16 + 2) >> 2) as u8;
            }
            o[0] = corner;
        }
    }
}

/// Predizione intra di un blocco n×n; `edge` = si filtrano anche i bordi (luma, n < 32).
pub fn intra_predict(out: &mut [u8], stride: usize, n: usize, mode: usize, left: &Border, top: &Border, edge: bool) {
    let log2 = n.trailing_zeros();
    let edge = edge && n < 32;
    match mode {
        0 => {
            let (tr, bl) = (top[1 + n] as u16, left[1 + n] as u16);
            for (y, o) in out.chunks_mut(stride).take(n).enumerate() {
                let (l, a, b) = (left[1 + y] as u16, (n - 1 - y) as u16, (y + 1) as u16 * bl + n as u16);
                for (x, (o, &t)) in o[..n].iter_mut().zip(&top[1..]).enumerate() {
                    let x = x as u16;
                    *o = (((n as u16 - 1 - x) * l + (x + 1) * tr + a * t as u16 + b) >> (log2 + 1)) as u8;
                }
            }
        }
        1 => {
            let sum: u32 = top[1..=n].iter().chain(&left[1..=n]).map(|&v| v as u32).sum();
            let dc = (sum + n as u32) >> (log2 + 1);
            out.chunks_mut(stride).take(n).for_each(|o| o[..n].fill(dc as u8));
            if edge {
                for x in 1..n {
                    out[x] = ((top[1 + x] as u32 + 3 * dc + 2) >> 2) as u8;
                    out[x * stride] = ((left[1 + x] as u32 + 3 * dc + 2) >> 2) as u8;
                }
                out[0] = ((left[1] as u32 + 2 * dc + top[1] as u32 + 2) >> 2) as u8;
            }
        }
        _ => {
            let ang = ANGLE[mode];
            let vertical = mode >= 18;
            // lato principale e lato laterale
            let (main, side) = if vertical { (top, left) } else { (left, top) };
            // `line[32 + k]` = riferimento k, da -n a 2n
            let mut line = [0u8; 100];
            line[32..=32 + 2 * n].copy_from_slice(&main[..=2 * n]);
            if ang < 0 {
                for x in (n as i32 * ang) >> 5..=-1 {
                    line[(32 + x) as usize] = side[((x * INV_ANGLE[mode - 11] + 128) >> 8) as usize];
                }
            }
            let row = |j: usize, o: &mut [u8]| {
                let d = (j as i32 + 1) * ang;
                let (at, f) = ((33 + (d >> 5)) as usize, (d & 31) as u16);
                let s = &line[at..at + n + 1];
                if f == 0 {
                    o.copy_from_slice(&s[..n]);
                } else {
                    for ((o, &a), &b) in o.iter_mut().zip(&s[..n]).zip(&s[1..]) {
                        *o = (((32 - f) * a as u16 + f * b as u16 + 16) >> 5) as u8;
                    }
                }
            };
            if vertical {
                out.chunks_mut(stride).take(n).enumerate().for_each(|(j, o)| row(j, &mut o[..n]));
            } else {
                let mut t = [0u8; 1024];
                t.chunks_exact_mut(n).take(n).enumerate().for_each(|(j, o)| row(j, o));
                for (i, o) in out.chunks_mut(stride).take(n).enumerate() {
                    o[..n].iter_mut().zip(t[i..].iter().step_by(n)).for_each(|(o, t)| *o = *t);
                }
            }
            if edge && (mode == 26 || mode == 10) {
                let st = if vertical { stride } else { 1 };
                for i in 0..n {
                    out[i * st] = (main[1] as i16 + ((side[1 + i] as i16 - side[0] as i16) >> 1)).clamp(0, 255) as u8;
                }
            }
        }
    }
}

const LUMA_F: [[i16; 8]; 4] = [[0, 0, 0, 64, 0, 0, 0, 0], [-1, 4, -10, 58, 17, -5, 1, 0], [-1, 4, -11, 40, 40, -11, 4, -1], [0, 1, -5, 17, 58, -10, 4, -1]];
const CHROMA_F: [[i16; 4]; 8] = [[0, 64, 0, 0], [-2, 58, 10, -2], [-4, 54, 16, -2], [-6, 46, 28, -4], [-4, 36, 36, -4], [-4, 28, 46, -6], [-2, 16, 54, -4], [-2, 10, 58, -2]];

/// Righe dei blocchi predetti: sempre distanti `MC`.
pub const MC: usize = 64;
/// Righe della copia con i bordi replicati.
const PAD: usize = 80;

/// Memoria di lavoro di una riga di CTB; sta nello heap perché i processori secondari hanno poco stack.
pub struct Scratch {
    pad: Vec<u8>,
    mid: Vec<i16>,
    /// Le predizioni delle due liste, a 14 bit.
    pub pred: [Vec<i16>; 2],
    pub coef: Vec<i16>,
    pub tmp: Vec<i16>,
    /// Le ultime linee della riga sopra, mentre se ne filtra il bordo.
    pub up: Vec<u8>,
    /// Linee prima del SAO: precedente, corrente, successiva.
    pub sao: [Vec<u8>; 3],
}

impl Scratch {
    pub fn new() -> Scratch {
        let v = |n: usize| alloc::vec![0i16; n];
        Scratch {
            pad: alloc::vec![0; PAD * PAD],
            mid: v(MC * 72),
            pred: [v(MC * 64), v(MC * 64)],
            coef: v(1024),
            tmp: v(1024),
            up: Vec::new(),
            sao: Default::default(),
        }
    }
}

/// Un piano di riferimento.
#[derive(Clone, Copy)]
pub struct Plane<'a> {
    pub d: &'a [u8],
    pub w: usize,
    pub h: usize,
}

/// `o[i]` = somma pesata dei campioni `i` delle `T` righe `s`, scalata. Il risultato sta sempre in 16 bit.
#[inline(always)]
fn fir8<const T: usize>(o: &mut [i16], s: [&[u8]; T], f: &[i16; T]) {
    let n = o.len();
    let s = s.map(|s| &s[..n]);
    for i in 0..n {
        let mut v = 0i16;
        for k in 0..T {
            v = v.wrapping_add(f[k].wrapping_mul(s[k][i] as i16));
        }
        o[i] = v;
    }
}

#[inline(always)]
fn fir16<const T: usize>(o: &mut [i16], s: [&[i16]; T], f: &[i16; T]) {
    let n = o.len();
    let s = s.map(|s| &s[..n]);
    for i in 0..n {
        let mut v = 0i32;
        for k in 0..T {
            v += f[k] as i32 * s[k][i] as i32;
        }
        o[i] = (v >> 6) as i16;
    }
}

/// Compensazione del movimento: blocco `w`×`h` di `p` da (x, y) più la frazione (`fx`, `fy`), nella predizione `l`.
#[allow(clippy::too_many_arguments)]
pub fn mc(sc: &mut Scratch, l: usize, p: Plane, luma: bool, x: i32, y: i32, fx: usize, fy: usize, w: usize, h: usize) {
    if luma {
        mc_t::<8>(sc, l, p, x, y, &LUMA_F[fx & 3], &LUMA_F[fy & 3], fx != 0, fy != 0, w, h)
    } else {
        mc_t::<4>(sc, l, p, x, y, &CHROMA_F[fx & 7], &CHROMA_F[fy & 7], fx != 0, fy != 0, w, h)
    }
}

#[allow(clippy::too_many_arguments)]
fn mc_t<const T: usize>(sc: &mut Scratch, l: usize, p: Plane, x: i32, y: i32, cx: &[i16; T], cy: &[i16; T], hx: bool, hy: bool, w: usize, h: usize) {
    let before = T / 2 - 1;
    // Righe a multipli di 8: qualche colonna in più, ma cicli tutti vettoriali.
    let w = (w + 7) & !7;
    let (tw, th) = (w + T - 1, h + T - 1);
    let (x0, y0) = (x - before as i32, y - before as i32);
    let Scratch { pad, mid, pred, .. } = sc;
    let (src, st): (&[u8], usize) = if x0 >= 0 && y0 >= 0 && x0 as usize + tw <= p.w && y0 as usize + th <= p.h {
        (&p.d[y0 as usize * p.w + x0 as usize..], p.w)
    } else {
        // Il blocco esce dall'immagine: se ne copia la zona, replicando i bordi.
        let (pw, ph) = (p.w as i32, p.h as i32);
        let a = (-x0).clamp(0, tw as i32) as usize; // colonne a sinistra dell'immagine
        let b = (pw - x0).clamp(a as i32, tw as i32) as usize; // prima colonna a destra
        for (r, d) in pad.chunks_exact_mut(PAD).take(th).enumerate() {
            let s = &p.d[(y0 + r as i32).clamp(0, ph - 1) as usize * p.w..][..p.w];
            d[..a].fill(s[0]);
            if b > a {
                let at = (x0 + a as i32) as usize;
                d[a..b].copy_from_slice(&s[at..at + b - a]);
            }
            d[b..tw].fill(s[p.w - 1]);
        }
        (pad, PAD)
    };
    let out = &mut pred[l];
    let line = |r: usize| &src[r * st..][..tw];
    if !hx && !hy {
        for (r, o) in out.chunks_exact_mut(MC).take(h).enumerate() {
            o[..w].iter_mut().zip(&line(r + before)[before..]).for_each(|(o, &s)| *o = (s as i16) << 6);
        }
    } else if !hy {
        for (r, o) in out.chunks_exact_mut(MC).take(h).enumerate() {
            let s = line(r + before);
            fir8(&mut o[..w], core::array::from_fn(|k| &s[k..]), cx);
        }
    } else if !hx {
        for (r, o) in out.chunks_exact_mut(MC).take(h).enumerate() {
            fir8(&mut o[..w], core::array::from_fn(|k| &line(r + k)[before..]), cy);
        }
    } else {
        for (r, o) in mid.chunks_exact_mut(MC).take(th).enumerate() {
            let s = line(r);
            fir8(&mut o[..w], core::array::from_fn(|k| &s[k..]), cx);
        }
        for (r, o) in out.chunks_exact_mut(MC).take(h).enumerate() {
            fir16(&mut o[..w], core::array::from_fn(|k| &mid[(r + k) * MC..][..w]), cy);
        }
    }
}

/// Mette nell'immagine la predizione della lista `a`, o la media di `a` e `b`.
/// `w`: pesi e offset espliciti, con il denominatore.
#[allow(clippy::too_many_arguments)]
pub fn weighted(dst: &mut [u8], stride: usize, bw: usize, bh: usize, a: &[i16], b: Option<&[i16]>, w: Option<(u32, [(i32, i32); 2])>) {
    let rows = dst.chunks_mut(stride).take(bh).map(|d| &mut d[..bw]).zip(a.chunks_exact(MC));
    match (b, w) {
        (None, None) => {
            for (d, a) in rows {
                d.iter_mut().zip(a).for_each(|(d, &a)| *d = (a.saturating_add(32) >> 6).clamp(0, 255) as u8);
            }
        }
        (Some(b), None) => {
            // Oltre i 16 bit il risultato è comunque 0 o 255: la somma può saturare.
            for ((d, a), b) in rows.zip(b.chunks_exact(MC)) {
                d.iter_mut().zip(a).zip(b).for_each(|((d, &a), &b)| *d = (a.saturating_add(b).saturating_add(64) >> 7).clamp(0, 255) as u8);
            }
        }
        (None, Some((denom, [(w0, o0), _]))) => {
            let sh = denom + 6;
            for (d, a) in rows {
                d.iter_mut().zip(a).for_each(|(d, &a)| *d = (((a as i32 * w0 + (1 << (sh - 1))) >> sh) + o0).clamp(0, 255) as u8);
            }
        }
        (Some(b), Some((denom, [(w0, o0), (w1, o1)]))) => {
            let sh = denom + 6;
            let add = (o0 + o1 + 1) << sh;
            for ((d, a), b) in rows.zip(b.chunks_exact(MC)) {
                d.iter_mut().zip(a).zip(b).for_each(|((d, &a), &b)| *d = ((a as i32 * w0 + b as i32 * w1 + add) >> (sh + 1)).clamp(0, 255) as u8);
            }
        }
    }
}
