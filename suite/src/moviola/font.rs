//! Carattere a tratti per i titoli: geometrico, tutto maiuscolo (le minuscole diventano
//! maiuscoletto), disegnato con linee spesse e antialiasing. Basta a sé: lo stesso titolo
//! esce uguale nella finestra, nell'esportazione e dal server MCP.
//!
//! Ogni glifo: tratti separati da spazi, punti di due cifre (x 0..8, y 0..12 dall'alto;
//! `a`=10, `b`=11, `c`=12, `d`=13, `e`=14).
use alloc::{vec, vec::Vec};
use prisma::Image;

fn glyph(c: char) -> &'static str {
    match c {
        'A' => "0c408c 1878",
        'B' => "0c005072745606 56787a6c0c",
        'C' => "826020020a2c6c8a",
        'D' => "0c0050828a5c0c",
        'E' => "80000c8c 0666",
        'F' => "80000c 0666",
        'G' => "826020020a2c6c8a87 5787",
        'H' => "000c 808c 0686",
        'I' => "000c",
        'J' => "808a6c2c0a",
        'K' => "000c 8007 358c",
        'L' => "000c8c",
        'M' => "0c0047808c",
        'N' => "0c008c80",
        'O' | '0' => "2060828a6c2c0a0220",
        'P' => "0c005082845606",
        'Q' => "2060828a6c2c0a0220 598c",
        'R' => "0c005082845606 568c",
        'S' => "82602002042666888a6c2c0a",
        'T' => "0080 404c",
        'U' => "000a2c6c8a80",
        'V' => "004c80",
        'W' => "002c456c80",
        'X' => "008c 800c",
        'Y' => "004680 464c",
        'Z' => "00800c8c",
        '1' => "22404c 2c6c",
        '2' => "02206082840c8c",
        '3' => "02206082846636 66888a6c2c0a",
        '4' => "6c600888",
        '5' => "80000565878a6c2c0a",
        '6' => "7020020a2c6c8a876505",
        '7' => "00803c",
        '8' => "260402206082846626 26080a2c6c8a8866",
        '9' => "872705022060828a6c1c",
        '.' => "0c0c",
        ',' => "1b0e",
        '!' => "0008 0c0c",
        '?' => "02206082844748 4c4c",
        '-' => "1656",
        '–' | '—' => "0686",
        ':' => "0404 0a0a",
        ';' => "0404 1b0e",
        '\'' | '’' => "0003",
        '"' | '“' | '”' => "0003 3033",
        '/' => "0c80",
        '(' => "30121a3c",
        ')' => "00222a0c",
        '+' => "4349 1676",
        '·' | '•' => "0606",
        '&' => "8c1305 0220406082 845a 3c0a",
        _ => "",
    }
}

/// Lettera base e accento (1 grave, 2 acuto) delle vocali accentate italiane.
fn base(c: char) -> (char, u8, bool) {
    let (b, acc) = match c {
        'à' | 'À' => ('a', 1),
        'è' | 'È' => ('e', 1),
        'é' | 'É' => ('e', 2),
        'ì' | 'Ì' => ('i', 1),
        'ò' | 'Ò' => ('o', 1),
        'ù' | 'Ù' => ('u', 1),
        _ => (c, 0),
    };
    let lower = b.is_lowercase() || (acc > 0 && c.is_lowercase());
    (b.to_ascii_uppercase(), acc, lower)
}

fn val(b: u8) -> f32 {
    (if b.is_ascii_digit() { b - b'0' } else { b - b'a' + 10 }) as f32
}

/// Forma del testo: altezza delle maiuscole in pixel, spessore (frazione dell'altezza),
/// spaziatura in più (frazione dell'altezza).
#[derive(Clone, Copy)]
pub struct Ink {
    pub size: f32,
    pub weight: f32,
    pub track: f32,
}

/// Segmenti del testo in pixel, origine in alto a sinistra delle maiuscole; e la larghezza.
fn layout(s: &str, ink: Ink) -> (Vec<[f32; 4]>, f32) {
    let u = ink.size / 12.0;
    let mut segs = Vec::new();
    let mut x = 0.0;
    for c in s.chars() {
        if c == ' ' {
            x += 5.0 * u + ink.track * ink.size;
            continue;
        }
        let (b, acc, lower) = base(c);
        let g = glyph(b);
        if g.is_empty() {
            continue;
        }
        let k = if lower { 0.78 } else { 1.0 };
        let (gu, top) = (u * k, ink.size * (1.0 - k));
        let mut wmax: f32 = 0.0;
        for st in g.split(' ') {
            let p: Vec<(f32, f32)> = st.as_bytes().chunks(2).map(|q| (val(q[0]), val(q[1]))).collect();
            for w in p.windows(2).chain(if p.len() == 1 { Some(&p[..1]) } else { None }) {
                let (a, b) = (w[0], *w.last().unwrap());
                wmax = wmax.max(a.0).max(b.0);
                segs.push([x + a.0 * gu, top + a.1 * gu, x + b.0 * gu, top + b.1 * gu]);
            }
        }
        if acc > 0 {
            let (y0, y1) = (top - 4.2 * gu, top - 1.8 * gu);
            let (a, b) = if acc == 1 { (2.5, 5.0) } else { (5.0, 2.5) };
            segs.push([x + a * gu, y0, x + b * gu, y1]);
        }
        x += (wmax + 3.2) * gu + ink.track * ink.size;
    }
    (segs, (x - 3.2 * u - ink.track * ink.size).max(0.0))
}

pub fn width(s: &str, ink: Ink) -> f32 {
    layout(s, ink).1
}

/// Disegna `s` con l'angolo in alto a sinistra delle maiuscole in (x, y); `argb` con alfa.
/// L'ombra (se c'è) è un secondo passaggio scuro, spostato e più morbido.
pub fn draw(img: &mut Image, s: &str, x: f32, y: f32, ink: Ink, argb: u32, shadow: bool) {
    let (segs, _) = layout(s, ink);
    if segs.is_empty() {
        return;
    }
    let r = (ink.size * ink.weight / 2.0).max(0.6);
    let segs: Vec<[f32; 4]> = segs.iter().map(|s| [s[0] + x, s[1] + y, s[2] + x, s[3] + y]).collect();
    stroke(img, &segs, r, argb, if shadow { (ink.size * 0.05).max(1.0) } else { 0.0 });
}

/// Linee spesse `r` (raggio, estremi tondi) in pixel, in un solo passaggio di colore:
/// le giunture non si scuriscono. `shadow` > 0: ombra scura spostata di tanto.
pub fn stroke(img: &mut Image, segs: &[[f32; 4]], r: f32, argb: u32, shadow: f32) {
    let b = segs.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, s| [b[0].min(s[0]).min(s[2]), b[1].min(s[1]).min(s[3]), b[2].max(s[0]).max(s[2]), b[3].max(s[1]).max(s[3])]);
    let pad = r + 2.0;
    let (x0, y0) = ((b[0] - pad).max(-1.0) as i32, (b[1] - pad).max(-1.0) as i32);
    let (x1, y1) = (((b[2] + pad) as i32 + 1).min(img.w as i32), ((b[3] + pad) as i32 + 1).min(img.h as i32));
    let (mw, mh) = (x1 - x0, y1 - y0);
    if mw <= 0 || mh <= 0 {
        return;
    }
    let mut m = vec![0u8; (mw * mh) as usize];
    for s in segs {
        let (ax, ay, bx, by) = (s[0] - x0 as f32, s[1] - y0 as f32, s[2] - x0 as f32, s[3] - y0 as f32);
        let (dx, dy) = (bx - ax, by - ay);
        let l2 = (dx * dx + dy * dy).max(1e-6);
        let (lx, hx) = ((ax.min(bx) - r - 1.0).max(0.0) as i32, ((ax.max(bx) + r + 2.0) as i32).min(mw));
        let (ly, hy) = ((ay.min(by) - r - 1.0).max(0.0) as i32, ((ay.max(by) + r + 2.0) as i32).min(mh));
        for py in ly..hy {
            for px in lx..hx {
                let (qx, qy) = (px as f32 + 0.5 - ax, py as f32 + 0.5 - ay);
                let t = ((qx * dx + qy * dy) / l2).clamp(0.0, 1.0);
                let (ex, ey) = (qx - t * dx, qy - t * dy);
                let d = prisma::audio::math::sqrt(ex * ex + ey * ey);
                let c = ((r + 0.5 - d).clamp(0.0, 1.0) * 255.0) as u8;
                let o = &mut m[(py * mw + px) as usize];
                *o = (*o).max(c);
            }
        }
    }
    if shadow > 0.0 {
        let k = shadow as i32;
        blit(img, &m, mw, mh, x0 + k, y0 + k, (argb >> 24) * 110 / 255 << 24);
    }
    blit(img, &m, mw, mh, x0, y0, argb);
}

/// Compone la maschera `m` col colore `argb` (l'alfa moltiplica la copertura).
fn blit(img: &mut Image, m: &[u8], mw: i32, mh: i32, x0: i32, y0: i32, argb: u32) {
    let a0 = argb >> 24;
    for my in 0..mh {
        let y = y0 + my;
        if y < 0 || y >= img.h as i32 {
            continue;
        }
        for mx in 0..mw {
            let x = x0 + mx;
            let c = m[(my * mw + mx) as usize] as u32;
            if c == 0 || x < 0 || x >= img.w as i32 {
                continue;
            }
            let a = c * a0 / 255;
            let p = &mut img.px[(y as u32 * img.w + x as u32) as usize];
            *p = mix(*p, argb, a);
        }
    }
}

/// `a` (0..=255) di `c` sopra `p`.
pub fn mix(p: u32, c: u32, a: u32) -> u32 {
    let ch = |s: u32| (((p >> s) & 255) * (255 - a) + ((c >> s) & 255) * a) / 255;
    0xFF00_0000 | ch(16) << 16 | ch(8) << 8 | ch(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_every_glyph() {
        let ink = Ink { size: 24.0, weight: 0.12, track: 0.0 };
        let s = "ABCDEFGHIJKLMNOPQRSTUVWXYZ 0123456789 àèéìòù .,!?-:;'\"/()+&";
        let mut img = Image::new(1400, 60);
        img.px.fill(0xFF00_0000);
        draw(&mut img, s, 10.0, 20.0, ink, 0xFFFF_FFFF, true);
        let lit = img.px.iter().filter(|&&p| p & 0xFF > 200).count();
        assert!(lit > 3000, "{lit}");
        assert!(width("AB", ink) > width("A", ink) && width("a", ink) < width("A", ink));
        // nessun glifo nell'elenco è rotto (numero dispari di cifre)
        for c in s.chars() {
            for st in glyph(base(c).0).split(' ').filter(|s| !s.is_empty()) {
                assert!(st.len() % 2 == 0 && st.len() >= 4, "{c}");
            }
        }
    }
}
