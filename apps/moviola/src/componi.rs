//! Gli strati di un istante uno sull'altro: l'immagine che si vede. Lo stesso conto per lo schermo e per chi esporta.
use alloc::{rc::Rc, vec, vec::Vec};
use haiku_moviola::piano::Strato;
use libm::{floorf, roundf, sqrtf};
use prisma::Image;

/// L'immagine di uno strato, già della misura in cui si vede.
#[derive(Clone)]
pub struct Foto {
    pub img: Rc<Image>,
    /// Si sta muovendo: si disegna anche a frazioni di punto, se no trema.
    pub mossa: bool,
    /// Come si fonde con ciò che ha sotto: 0 = lo copre, poi l'ordine di `FUSIONI`.
    pub fonde: u8,
}

/// Quanti punti prende uno strato in un quadro alto `h`.
pub fn misura(s: &Strato, h: i32) -> (u32, u32) {
    let lungo = |a: f32, b: f32| (roundf(sqrtf(a * a + b * b) * h as f32) as u32).clamp(1, 8192);
    (lungo(s.m[0], s.m[3]), lungo(s.m[1], s.m[4]))
}

/// `foto` dà l'immagine di uno strato portata a quella misura; `None` = non si vede (ancora).
pub fn componi(px: &mut [u32], w: i32, h: i32, strati: &[Strato], foto: &mut dyn FnMut(&Strato, (u32, u32)) -> Option<Foto>) {
    px.fill(0xFF00_0000);
    let mut i = 0;
    while let Some(s) = strati.get(i) {
        i += 1;
        let Some(f) = foto(s, misura(s, h)) else { continue };
        let Some(d) = strati.get(i).filter(|x| x.somma) else {
            stendi(px, w, h, s, &f, s.quanto);
            continue;
        };
        i += 1;
        let Some(g) = foto(d, misura(d, h)) else {
            stendi(px, w, h, s, &f, s.quanto);
            continue;
        };
        if s.quanto + d.quanto > 0.999 && piena(s, &f, w, h) && piena(d, &g, w, h) {
            stendi(px, w, h, s, &f, 1.0);
            stendi(px, w, h, d, &g, d.quanto);
            continue;
        }
        // Dove si vede uno solo dei due deve tornare ciò che c'è sotto: la coppia si somma a parte, poi copre.
        let mut due = vec![0u32; px.len()];
        for (s, f) in [(s, &f), (d, &g)] {
            strato(&mut due, w, h, s, f, s.quanto, |q, c, a| {
                let k = |n: u32| (*q >> n & 255) + (((c >> n & 255) * a + 128) >> 8);
                *q = k(0).min(255) | k(8).min(255) << 8 | k(16).min(255) << 16 | ((*q >> 24) + a.min(255)).min(255) << 24;
            });
        }
        for (q, c) in px.iter_mut().zip(due) {
            let resta = 255 - (c >> 24);
            let k = |n: u32| ((*q >> n & 255) * resta + 127) / 255 + (c >> n & 255);
            *q = 0xFF00_0000 | k(16).min(255) << 16 | k(8).min(255) << 8 | k(0).min(255);
        }
    }
}

/// Copre tutto il quadro e non lascia vedere niente sotto.
fn piena(s: &Strato, f: &Foto, w: i32, h: i32) -> bool {
    let (hf, lato) = (h as f32, w as f32 / h as f32 / 2.0);
    let dritta = s.m[1].abs() + s.m[3].abs() < 1e-4 && s.ritaglio == [0.0, 0.0, 1.0, 1.0] && s.finestra == s.ritaglio;
    let (x0, x1, y0, y1) = (s.m[2], s.m[2] + s.m[0], s.m[5], s.m[5] + s.m[4]);
    let entro = |a: f32, b: f32| a * hf < b * hf + 0.6;
    dritta && f.fonde == 0 && entro(x0, -lato) && entro(lato, x1) && entro(y0, -0.5) && entro(0.5, y1) && f.img.px.iter().step_by(97).all(|p| p >> 24 == 255)
}

/// Due colori mescolati: `a` da 0 a 256.
#[inline]
pub fn mischia(d: u32, c: u32, a: u32) -> u32 {
    let rb = ((d & 0xFF_00FF) * (256 - a) + (c & 0xFF_00FF) * a) >> 8 & 0xFF_00FF;
    let g = ((d & 0xFF00) * (256 - a) + (c & 0xFF00) * a) >> 8 & 0xFF00;
    0xFF00_0000 | rb | g
}

fn stendi(px: &mut [u32], w: i32, h: i32, s: &Strato, f: &Foto, quanto: f32) {
    match f.fonde {
        0 => strato(px, w, h, s, f, quanto, |q, c, a| *q = if a >= 256 { c | 0xFF00_0000 } else { mischia(*q, c, a) }),
        m => strato(px, w, h, s, f, quanto, |q, c, a| *q = mischia(*q, fondi(m, *q, c), a)),
    }
}

/// Mette ogni punto dello strato al suo posto: `metti(punto, colore, quanto)`, con `quanto` da 0 a 256.
fn strato(px: &mut [u32], w: i32, h: i32, s: &Strato, f: &Foto, quanto: f32, metti: impl Fn(&mut u32, u32, u32)) {
    let (wf, hf, img) = (w as f32, h as f32, &*f.img);
    let [a, b, cx, d, e, cy] = s.m.map(|v| v * hf);
    let (cx, cy) = (cx + wf / 2.0, cy + hf / 2.0);
    let alfa = roundf(quanto.clamp(0.0, 1.0) * 256.0) as u32;
    let fin = [s.finestra[0] * wf, s.finestra[1] * hf, s.finestra[2] * wf, s.finestra[3] * hf].map(|v| roundf(v) as i32);
    let fin = [fin[0].max(0), fin[1].max(0), fin[2].min(w), fin[3].min(h)];
    let (iw, ih) = (img.w as f32, img.h as f32);
    let rit = [s.ritaglio[0] * iw, s.ritaglio[1] * ih, s.ritaglio[2] * iw, s.ritaglio[3] * ih];
    if alfa == 0 || img.px.is_empty() {
        return;
    }
    let tinta = (s.tinta[3].clamp(0.0, 1.0) * 256.0) as u32;
    let colore = s.tinta[..3].iter().fold(0, |v, &x| v << 8 | (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u32);
    let metti = |q: &mut u32, c: u32, copre: u32| {
        let k = (c >> 24) + (c >> 31);
        let k = if k == 256 && copre == 256 { alfa } else { (((k * copre) >> 8) * alfa) >> 8 };
        if k > 0 {
            metti(q, if tinta > 0 { mischia(c, colore, tinta) } else { c }, k);
        }
    };
    let intero = |v: f32| (v - roundf(v)).abs() < 0.02;
    if b.abs() + d.abs() < 0.01 && a > 0.0 && e > 0.0 && (!f.mossa || (intero(cx) && intero(cy) && intero(a) && intero(e))) {
        let (x0, y0) = (roundf(cx) as i32, roundf(cy) as i32);
        let r = rit.map(|v| roundf(v) as i32);
        let (xa, xb) = ((x0 + r[0]).max(fin[0]), (x0 + r[2]).min(fin[2]));
        for y in (y0 + r[1]).max(fin[1])..(y0 + r[3]).min(fin[3]) {
            if xa < xb {
                let da = ((y - y0) * img.w as i32 + xa - x0) as usize;
                let q = &mut px[(y * w + xa) as usize..(y * w + xb) as usize];
                q.iter_mut().zip(&img.px[da..]).for_each(|(q, &c)| metti(q, c, 256));
            }
        }
        return;
    }
    let det = a * e - b * d;
    if det.abs() < 1e-3 {
        return;
    }
    // Il rettangolo che la contiene.
    let (xs, ys) = ([0.0, a, b, a + b].map(|v| v + cx), [0.0, d, e, d + e].map(|v| v + cy));
    let giro = |v: [f32; 4]| (floorf(v.iter().copied().fold(f32::MAX, f32::min)) as i32, floorf(v.iter().copied().fold(f32::MIN, f32::max)) as i32 + 1);
    let ((xa, xb), (ya, yb)) = (giro(xs), giro(ys));
    let (ux, uy, vx, vy) = (e / det * iw, -b / det * iw, -d / det * ih, a / det * ih);
    for y in ya.max(fin[1])..yb.min(fin[3]) {
        let (dx, dy) = (xa.max(fin[0]) as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
        let (mut u, mut v) = (ux * dx + uy * dy, vx * dx + vy * dy);
        for x in xa.max(fin[0])..xb.min(fin[2]) {
            // Il bordo è morbido di un punto.
            let k = (u - rit[0]).min(rit[2] - u).min(v - rit[1]).min(rit[3] - v) + 0.5;
            if k > 0.0 {
                metti(&mut px[(y * w + x) as usize], campione(img, u - 0.5, v - 0.5), (k.min(1.0) * 256.0) as u32);
            }
            (u, v) = (u + ux, v + vx);
        }
    }
}

/// Il colore fra quattro punti vicini.
fn campione(i: &Image, u: f32, v: f32) -> u32 {
    let (w, h) = (i.w as i32, i.h as i32);
    let (x, y) = (floorf(u), floorf(v));
    let (fx, fy) = (((u - x) * 256.0) as u32, ((v - y) * 256.0) as u32);
    let p = |dx: i32, dy: i32| i.px[((y as i32 + dy).clamp(0, h - 1) * w + (x as i32 + dx).clamp(0, w - 1)) as usize];
    let due = |a: u32, b: u32, t: u32| {
        let k = |a: u32, b: u32| ((a & 0xFF_00FF) * (256 - t) + (b & 0xFF_00FF) * t) >> 8 & 0xFF_00FF;
        k(a, b) | k(a >> 8, b >> 8) << 8
    };
    due(due(p(0, 0), p(1, 0), fx), due(p(0, 1), p(1, 1), fx), fy)
}

/// Le fusioni di PDF e W3C (nell'ordine di `FUSIONI`, da 1): il colore che si vede dove `c` sta sopra `b`.
fn fondi(m: u8, b: u32, c: u32) -> u32 {
    let v = |p: u32| [16, 8, 0].map(|n| (p >> n & 255) as f32 / 255.0);
    let (b, s) = (v(b), v(c));
    let lum = |c: [f32; 3]| 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2];
    let sat = |c: [f32; 3]| c.iter().copied().fold(f32::MIN, f32::max) - c.iter().copied().fold(f32::MAX, f32::min);
    let con_lum = |c: [f32; 3], l: f32| {
        let c = c.map(|x| x + l - lum(c));
        let (l, n, x) = (lum(c), c.iter().copied().fold(f32::MAX, f32::min), c.iter().copied().fold(f32::MIN, f32::max));
        let c = if n < 0.0 { c.map(|v| l + (v - l) * l / (l - n)) } else { c };
        if x > 1.0 { c.map(|v| l + (v - l) * (1.0 - l) / (x - l)) } else { c }
    };
    let con_sat = |c: [f32; 3], t: f32| {
        let (n, k) = (c.iter().copied().fold(f32::MAX, f32::min), sat(c));
        if k > 0.0 { c.map(|v| (v - n) * t / k) } else { [0.0; 3] }
    };
    let scherma = |b: f32, s: f32| b + s - b * s;
    let intensa = |b: f32, s: f32| if s <= 0.5 { b * 2.0 * s } else { scherma(b, 2.0 * s - 1.0) };
    let uno = |b: f32, s: f32| match m {
        1 => b * s,
        2 => scherma(b, s),
        3 => intensa(s, b),
        4 => b.min(s),
        5 => b.max(s),
        6 => if b == 0.0 { 0.0 } else if s >= 1.0 { 1.0 } else { (b / (1.0 - s)).min(1.0) },
        7 => if b >= 1.0 { 1.0 } else if s <= 0.0 { 0.0 } else { 1.0 - ((1.0 - b) / s).min(1.0) },
        8 => intensa(b, s),
        9 if s <= 0.5 => b - (1.0 - 2.0 * s) * b * (1.0 - b),
        9 => b + (2.0 * s - 1.0) * (if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { sqrtf(b) } - b),
        10 => (b - s).abs(),
        11 => b + s - 2.0 * b * s,
        _ => b + s,
    };
    let r = match m {
        12 => con_lum(con_sat(s, sat(b)), lum(b)),
        13 => con_lum(con_sat(b, sat(s)), lum(b)),
        14 => con_lum(s, lum(b)),
        15 => con_lum(b, lum(s)),
        _ => [uno(b[0], s[0]), uno(b[1], s[1]), uno(b[2], s[2])],
    };
    r.iter().fold(0, |v, x| v << 8 | (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u32)
}

/// Un colore pieno, le barre, il nero: ciò che Moviola disegna da sé.
pub fn genera(che: &str, colore: u32, w: u32, h: u32) -> Option<Image> {
    let px = match che {
        "nero" => vec![0xFF00_0000; (w * h) as usize],
        "colore" => vec![colore | 0xFF00_0000; (w * h) as usize],
        // Le barre al 75 % (SMPTE EG 1): sette colori, la fila rovesciata, e sotto il nero con le tre tacche per regolarlo.
        "barre" => {
            const A: [u32; 7] = [0xBFBFBF, 0xBFBF00, 0x00BFBF, 0x00BF00, 0xBF00BF, 0xBF0000, 0x0000BF];
            const B: [u32; 7] = [0x0000BF, 0x131313, 0xBF00BF, 0x131313, 0x00BFBF, 0x131313, 0xBFBFBF];
            let mut v = Vec::with_capacity((w * h) as usize);
            for y in 0..h {
                for x in 0..w {
                    let k = (x * 7 / w) as usize;
                    v.push(0xFF00_0000 | if y * 3 < h * 2 { A[k] } else if y * 4 < h * 3 { B[k] } else {
                        match x * 28 / w {
                            0..=4 => 0x00214C,
                            5..=9 => 0xFFFFFF,
                            10..=14 => 0x32006A,
                            20 | 21 => 0x090909,
                            24 | 25 => 0x1D1D1D,
                            _ => 0x131313,
                        }
                    });
                }
            }
            v
        }
        _ => return None,
    };
    Some(Image { w, h, px })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tinta(c: u32, w: u32, h: u32) -> Foto {
        Foto { img: Rc::new(Image { w, h, px: vec![c; (w * h) as usize] }), mossa: false, fonde: 0 }
    }
    /// Uno strato che riempie il quadro largo due volte l'altezza.
    fn tutto() -> Strato {
        Strato { pezzo: 0, quando: 0, m: [2.0, 0.0, -1.0, 0.0, 1.0, -0.5], ritaglio: [0.0, 0.0, 1.0, 1.0], finestra: [0.0, 0.0, 1.0, 1.0], quanto: 1.0, somma: false, tinta: [0.0; 4] }
    }
    fn fa(strati: &[Strato], colori: &[u32]) -> Vec<u32> {
        let mut px = vec![0; 40 * 20];
        let mut i = 0;
        componi(&mut px, 40, 20, strati, &mut |_, (w, h)| {
            i += 1;
            Some(tinta(colori[i - 1], w, h))
        });
        px.iter().map(|p| p & 0xFF_FFFF).collect()
    }

    #[test]
    fn uno_sull_altro() {
        let (rosso, blu) = (0xFFFF_0000, 0xFF00_00FF);
        assert!(fa(&[tutto()], &[rosso]).iter().all(|&p| p == 0xFF_0000));
        // A metà dissolvenza metà e metà, senza che si veda il nero sotto.
        let (mut a, mut b) = (tutto(), tutto());
        (a.quanto, b.quanto, b.somma) = (0.5, 0.5, true);
        let p = fa(&[a, b], &[rosso, blu]);
        assert!(p.iter().all(|&p| (p >> 16).abs_diff(128) < 2 && (p & 255).abs_diff(128) < 2), "{:x}", p[0]);
        // Uno copre solo la metà sinistra: a destra torna il nero di sotto.
        a.m = [1.0, 0.0, -1.0, 0.0, 1.0, -0.5];
        let p = fa(&[a, b], &[rosso, blu]);
        assert!((p[5] >> 16).abs_diff(128) < 2 && p[35] >> 16 == 0 && (p[35] & 255).abs_diff(128) < 2);
        // Una tendina a metà.
        let mut c = tutto();
        c.finestra[2] = 0.5;
        let p = fa(&[tutto(), c], &[rosso, blu]);
        assert_eq!((p[19], p[20]), (0xFF, 0xFF_0000));
    }

    #[test]
    fn girata_e_sfumata() {
        // Un quarto di giro di un quadrato resta un quadrato, dallo stesso punto.
        let mut s = tutto();
        s.m = [0.0, -0.5, 0.25, 0.5, 0.0, -0.25];
        let p = fa(&[s], &[0xFF00_FF00]);
        assert_eq!((p[10 * 40 + 20], p[10 * 40 + 14], p[10 * 40 + 26]), (0xFF00, 0, 0));
        s.tinta = [0.0, 0.0, 0.0, 1.0];
        assert!(fa(&[s], &[0xFF00_FF00]).iter().all(|&p| p == 0));
        assert_eq!(fondi(1, 0x80FF00, 0xFF8040), 0x808000);
        assert_eq!(fondi(2, 0x000000, 0x123456), 0x123456);
        assert_eq!(fondi(15, 0x808080, 0xFFFFFF), 0xFFFFFF);
    }
}
