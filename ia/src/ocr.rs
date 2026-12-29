//! Testo nelle immagini: PP-OCRv6 small (Apache 2.0, PaddleOCR) sul nostro esecutore ONNX. Due reti: una trova
//! le righe (mappa di probabilità), l'altra legge ogni riga (un carattere per passo, CTC). I tre file li
//! prende `scarica.sh`. A passi: [`Ocr::trova`] una volta, poi [`Ocr::riga`] per ogni riquadro.
use crate::onnx::{Net, Tensor};
use crate::Team;
use alloc::{string::String, vec, vec::Vec};

/// Lato più lungo dato al rilevatore; per le immagini molto grandi (schermate) metà del loro, fino al tetto.
const LATO: usize = 960;
const LATO_MASSIMO: usize = 1600;
const SOGLIA: f32 = 0.2;
const SOGLIA_RIQUADRO: f32 = 0.45;
const ALLARGA: f32 = 1.4;
const ALTA: usize = 48;

/// Un riquadro di testo nell'immagine, in punti.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Riquadro {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// Un'immagine 0xAARRGGBB, righe di `larga` punti.
#[derive(Clone, Copy)]
pub struct Immagine<'a> {
    pub px: &'a [u32],
    pub larga: usize,
}

pub struct Ocr<'a> {
    trova: Net<'a>,
    leggi: Net<'a>,
    /// Il carattere della classe `i + 1` (0 è «niente»; l'ultima è lo spazio).
    caratteri: Vec<String>,
}

/// L'elenco `character_dict` del file YAML di PaddleOCR.
fn caratteri(yml: &str) -> Vec<String> {
    let lista = yml.split_once("character_dict:").map_or("", |s| s.1);
    let mut out: Vec<String> = lista.lines().skip(1).map_while(|l| l.trim_start().strip_prefix("- ")).map(uno).collect();
    out.push(" ".into());
    out
}
fn uno(s: &str) -> String {
    if let Some(s) = s.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        return s.replace("''", "'");
    }
    let Some(s) = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else { return s.into() };
    let (mut out, mut c) = (String::new(), s.chars());
    while let Some(a) = c.next() {
        if a != '\\' {
            out.push(a);
            continue;
        }
        let n = match c.next() {
            Some('x') => 2,
            Some('u') => 4,
            Some('U') => 8,
            Some(a) => {
                out.push(match a {
                    't' => '\t',
                    '_' => '\u{a0}',
                    'N' => '\u{85}',
                    'L' => '\u{2028}',
                    'P' => '\u{2029}',
                    a => a,
                });
                continue;
            }
            None => break,
        };
        let hex: String = c.by_ref().take(n).collect();
        out.extend(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32));
    }
    out
}

/// Il rettangolo `r` portato a `w`×`h` (bilineare), canali B, G, R, ognuno `(v/255 − media) / scarto`.
fn ritaglio(img: Immagine, r: Riquadro, w: usize, h: usize, media: [f32; 3], scarto: [f32; 3]) -> Tensor {
    let alta = img.px.len() / img.larga;
    let (sx, sy) = (r.w as f32 / w as f32, r.h as f32 / h as f32);
    let mut v = vec![0.0; 3 * w * h];
    for j in 0..h {
        let fy = (r.y as f32 + (j as f32 + 0.5) * sy - 0.5).clamp(0.0, (alta - 1) as f32);
        let (y0, dy) = (fy as usize, fy - fy as usize as f32);
        let y1 = (y0 + 1).min(alta - 1);
        for i in 0..w {
            let fx = (r.x as f32 + (i as f32 + 0.5) * sx - 0.5).clamp(0.0, (img.larga - 1) as f32);
            let (x0, dx) = (fx as usize, fx - fx as usize as f32);
            let x1 = (x0 + 1).min(img.larga - 1);
            for c in 0..3 {
                let p = |x: usize, y: usize| (img.px[y * img.larga + x] >> (8 * c) & 255) as f32;
                let top = p(x0, y0) * (1.0 - dx) + p(x1, y0) * dx;
                let low = p(x0, y1) * (1.0 - dx) + p(x1, y1) * dx;
                v[(c * h + j) * w + i] = ((top * (1.0 - dy) + low * dy) / 255.0 - media[c]) / scarto[c];
            }
        }
    }
    Tensor::new(&[1, 3, h, w], v)
}

/// Le macchie sopra soglia della mappa, ognuna col suo rettangolo allargato, in punti della mappa.
fn macchie(p: &[f32], w: usize, h: usize) -> Vec<[f32; 4]> {
    let mut visto = vec![false; w * h];
    let (mut out, mut pila) = (Vec::new(), Vec::new());
    for start in 0..w * h {
        if visto[start] || p[start] <= SOGLIA {
            continue;
        }
        visto[start] = true;
        pila.push(start);
        let (mut x0, mut y0, mut x1, mut y1, mut somma, mut n) = (w, h, 0, 0, 0.0, 0);
        while let Some(i) = pila.pop() {
            let (x, y) = (i % w, i / w);
            (x0, y0, x1, y1, somma, n) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1), somma + p[i], n + 1);
            for ny in y.saturating_sub(1)..(y + 2).min(h) {
                for nx in x.saturating_sub(1)..(x + 2).min(w) {
                    let j = ny * w + nx;
                    if !visto[j] && p[j] > SOGLIA {
                        visto[j] = true;
                        pila.push(j);
                    }
                }
            }
        }
        let (bw, bh) = ((x1 - x0) as f32, (y1 - y0) as f32);
        if n < 9 || somma / (n as f32) < SOGLIA_RIQUADRO || bw < 3.0 || bh < 3.0 {
            continue;
        }
        // La rete segna il cuore della riga: si allarga di area · rapporto / perimetro.
        // ponytail: rettangoli dritti; per testo storto serve il rettangolo ruotato.
        let d = bw * bh * ALLARGA / (2.0 * (bw + bh));
        out.push([x0 as f32 - d, y0 as f32 - d, x1 as f32 + d, y1 as f32 + d]);
    }
    out
}

impl<'a> Ocr<'a> {
    pub fn new(trova: &'a [u8], leggi: &'a [u8], yml: &str) -> Option<Ocr<'a>> {
        Some(Ocr { trova: Net::new(trova)?, leggi: Net::new(leggi)?, caratteri: caratteri(yml) })
    }

    /// I riquadri di testo, in ordine di lettura. `None` se le misure non tornano.
    pub fn trova(&self, img: Immagine, team: &dyn Team) -> Option<Vec<Riquadro>> {
        let (iw, ih) = (img.larga, img.px.len().checked_div(img.larga)?);
        if iw == 0 || ih == 0 || img.px.len() != iw * ih {
            return None;
        }
        let lungo = iw.max(ih);
        let k = ((lungo / 2).clamp(LATO, LATO_MASSIMO) as f32 / lungo as f32).min(1.0);
        let lato = |n: usize| ((n as f32 * k / 32.0 + 0.5) as usize).max(1) * 32;
        let (w, h) = (lato(iw), lato(ih));
        let x = ritaglio(img, Riquadro { x: 0, y: 0, w: iw as u32, h: ih as u32 }, w, h, [0.485, 0.456, 0.406], [0.229, 0.224, 0.225]);
        let mappa = self.trova.run(x, team)?;
        let [_, _, mh, mw] = *mappa.dims.as_slice() else { return None };
        let (sx, sy) = (iw as f32 / mw as f32, ih as f32 / mh as f32);
        let mut out: Vec<Riquadro> = macchie(&mappa.v, mw, mh)
            .into_iter()
            .filter_map(|[x0, y0, x1, y1]| {
                let (x0, y0) = ((x0 * sx).max(0.0) as u32, (y0 * sy).max(0.0) as u32);
                let (x1, y1) = (((x1 * sx) as u32).min(iw as u32), ((y1 * sy) as u32).min(ih as u32));
                (x1 > x0 && y1 > y0).then(|| Riquadro { x: x0, y: y0, w: x1 - x0, h: y1 - y0 })
            })
            .collect();
        ordina(&mut out);
        Some(out)
    }

    /// Il testo di un riquadro.
    pub fn riga(&self, img: Immagine, r: Riquadro, team: &dyn Team) -> Option<String> {
        if r.w == 0 || r.h == 0 {
            return None;
        }
        let w = ((ALTA * r.w as usize).div_ceil(r.h as usize)).clamp(16, 3200).next_multiple_of(8);
        let y = self.leggi.run(ritaglio(img, r, w, ALTA, [0.5; 3], [0.5; 3]), team)?;
        let classi = *y.dims.last()?;
        if classi != self.caratteri.len() + 1 {
            return None;
        }
        let (mut out, mut prima, mut sicurezza, mut n) = (String::new(), 0, 0.0, 0);
        for t in y.v.chunks(classi) {
            let c = t.iter().enumerate().fold((0, f32::MIN), |m, (i, &v)| if v > m.1 { (i, v) } else { m }).0;
            if c != 0 && c != prima {
                out.push_str(&self.caratteri[c - 1]);
                sicurezza += t[c];
                n += 1;
            }
            prima = c;
        }
        // Le icone e i fregi si leggono come caratteri a caso, ma con poca sicurezza: via.
        if sicurezza < 0.7 * n as f32 {
            out.clear();
        }
        Some(out)
    }
}

/// Dall'alto in basso; sulla stessa riga (centri vicini) da sinistra a destra.
fn ordina(v: &mut [Riquadro]) {
    v.sort_by_key(|r| (r.y + r.h / 2, r.x));
    let mut i = 0;
    while i < v.len() {
        let c = v[i].y + v[i].h / 2;
        let n = v[i..].iter().take_while(|r| r.y + r.h / 2 <= c + v[i].h / 2).count();
        v[i..i + n].sort_by_key(|r| r.x);
        i += n;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn elenco_dei_caratteri() {
        let c = super::caratteri("x:\n  character_dict:\n  - a\n  - ''''\n  - '-'\n  - \"\\u3000\"\n  - \"\\\"\"\n");
        assert_eq!(c, ["a", "'", "-", "\u{3000}", "\"", " "]);
    }
}
