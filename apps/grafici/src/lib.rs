//! Grafici per Griglia, Carta e Scena: dati e rettangolo dentro, forme e testi fuori, su una `Tela` di chi disegna.
#![no_std]
extern crate alloc;
use alloc::{string::String, vec, vec::Vec};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tipo {
    #[default]
    Colonne,
    Barre,
    Linee,
    Torta,
}

pub const TIPI: [Tipo; 4] = [Tipo::Colonne, Tipo::Barre, Tipo::Linee, Tipo::Torta];
/// I nomi, nell'ordine di `TIPI`.
pub const NOMI: [&str; 4] = ["Grafico a colonne", "Grafico a barre", "Grafico a linee", "Grafico a torta"];

/// Le categorie (l'asse, o le fette) e le serie di numeri, ognuna col suo nome.
#[derive(Default)]
pub struct Dati {
    pub categorie: Vec<String>,
    pub serie: Vec<(String, Vec<f64>)>,
}

/// Colori (0xRRGGBB) e corpo del testo.
pub struct Stile {
    pub testo: u32,
    pub muto: u32,
    pub filo: u32,
    pub tinte: [u32; 6],
    pub corpo: i32,
}

pub trait Tela {
    fn rett(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32);
    fn linea(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, spesso: i32, c: u32);
    /// Poligono pieno.
    fn forma(&mut self, punti: &[(f32, f32)], c: u32);
    /// Testo col bordo in alto in `y`; `dove`: -1 comincia in `x`, 0 centrato, 1 finisce in `x`.
    fn testo(&mut self, x: i32, y: i32, dove: i8, largo: i32, s: &str, c: u32);
    fn misura(&mut self, s: &str) -> i32;
}

/// Il passo «tondo» (1, 2 o 5 per una potenza di dieci) che divide `ampio` in circa `n` parti.
fn passo(ampio: f64, n: f64) -> f64 {
    let grezzo = ampio / n;
    let base = libm::pow(10.0, libm::floor(libm::log10(grezzo)));
    let k = grezzo / base;
    base * if k <= 1.0 { 1.0 } else if k <= 2.0 { 2.0 } else if k <= 5.0 { 5.0 } else { 10.0 }
}

/// Disegna nel rettangolo `(x, y, w, h)`; `numero` scrive i valori dell'asse come nel documento.
pub fn disegna(t: &mut dyn Tela, (x, y, w, h): (i32, i32, i32, i32), titolo: &str, tipo: Tipo, d: &Dati, st: &Stile, numero: &dyn Fn(f64) -> String) {
    let riga = st.corpo * 3 / 2;
    let (mut top, mut fondo) = (y + 8, y + h - 8);
    if !titolo.is_empty() {
        t.testo(x + w / 2, top, 0, w - 16, titolo, st.testo);
        top += riga + 4;
    }
    let punti = d.serie.iter().map(|s| s.1.len()).max().unwrap_or(0);
    if punti == 0 {
        t.testo(x + w / 2, y + h / 2 - riga / 2, 0, w - 16, "Nessun numero da mostrare", st.muto);
        return;
    }
    let nome = |i: usize| d.categorie.get(i).map_or("", |s| s.as_str());
    // La legenda: le fette della torta, o le serie se sono più d'una.
    let voci: Vec<&str> = if tipo == Tipo::Torta { (0..punti.min(12)).map(nome).collect() } else if d.serie.len() > 1 { d.serie.iter().map(|s| s.0.as_str()).collect() } else { vec![] };
    if !voci.is_empty() {
        let larghe: Vec<i32> = voci.iter().map(|v| t.misura(v).min(w / 3) + 26).collect();
        let mut righe: Vec<(usize, usize, i32)> = vec![(0, 0, 0)];
        for (i, l) in larghe.iter().enumerate() {
            let r = righe.last_mut().unwrap();
            if r.2 + l > w - 16 && r.1 > r.0 { righe.push((i, i + 1, *l)); } else { (r.1, r.2) = (i + 1, r.2 + l); }
        }
        righe.truncate(3);
        fondo -= riga * righe.len() as i32;
        for (k, &(a, b, tot)) in righe.iter().enumerate() {
            let (mut vx, vy) = (x + (w - tot) / 2, fondo + 2 + riga * k as i32);
            for i in a..b {
                t.rett(vx, vy + riga / 2 - 4, 9, 9, st.tinte[i % 6]);
                t.testo(vx + 14, vy, -1, larghe[i] - 26, voci[i], st.testo);
                vx += larghe[i];
            }
        }
    }
    if tipo == Tipo::Torta {
        let v: Vec<f64> = d.serie[0].1.iter().map(|&v| v.max(0.0)).collect();
        let tot: f64 = v.iter().sum();
        let (cx, cy, r) = ((x + w / 2) as f32, ((top + fondo) / 2) as f32, ((fondo - top).min(w - 16) / 2 - 2).max(4) as f32);
        let mut da = -core::f32::consts::FRAC_PI_2;
        for (i, &q) in v.iter().enumerate().filter(|q| *q.1 > 0.0) {
            let a = (q / tot) as f32 * core::f32::consts::TAU;
            let n = (a * r / 6.0) as usize + 2;
            let mut giro = vec![(cx, cy)];
            giro.extend((0..=n).map(|k| {
                let g = da + a * k as f32 / n as f32;
                (cx + r * libm::cosf(g), cy + r * libm::sinf(g))
            }));
            t.forma(&giro, st.tinte[i % 6]);
            // La parte di ognuna, sulla fetta se ci sta.
            if a > 0.45 {
                let g = da + a / 2.0;
                let pc = alloc::format!("{}%", libm::round(q / tot * 100.0) as i64);
                // Scritta scura sulle fette chiare.
                let v = st.tinte[i % 6];
                let chiara = (v >> 16 & 255) * 3 + (v >> 8 & 255) * 6 + (v & 255) > 1280;
                t.testo((cx + r * 0.65 * libm::cosf(g)) as i32, (cy + r * 0.65 * libm::sinf(g)) as i32 - riga / 2, 0, r as i32, &pc, if chiara { 0x1A1A1A } else { 0xFFFFFF });
            }
            da += a;
        }
        return;
    }
    let tutti = || d.serie.iter().flat_map(|s| s.1.iter().copied()).filter(|v| v.is_finite());
    let (mut min, mut max) = (tutti().fold(0.0f64, f64::min), tutti().fold(0.0f64, f64::max));
    if max - min <= 0.0 { max = min + 1.0; }
    let p = passo(max - min, 4.0);
    (min, max) = (libm::floor(min / p) * p, libm::ceil(max / p) * p);
    let tacche = libm::round((max - min) / p) as usize;
    let scritte: Vec<String> = (0..=tacche).map(|k| numero(min + p * k as f64)).collect();
    let coricato = tipo == Tipo::Barre;
    // Spazio per le scritte a sinistra: i valori, o le categorie se le barre sono coricate.
    let sin = if coricato { (0..punti.min(50)).map(|i| t.misura(nome(i))).max().unwrap_or(0).min(w / 3) } else { scritte.iter().map(|s| t.misura(s)).max().unwrap_or(0) };
    let (a, b) = (x + sin + 14, x + w - 12);
    fondo -= riga;
    top += riga / 2;
    let (largo, alto) = ((b - a).max(1), (fondo - top).max(1));
    let dove = |v: f64| if coricato { a + ((v - min) / (max - min) * largo as f64) as i32 } else { fondo - ((v - min) / (max - min) * alto as f64) as i32 };
    for (k, s) in scritte.iter().enumerate() {
        let q = dove(min + p * k as f64);
        if coricato {
            t.rett(q, top, 1, alto, st.filo);
            t.testo(q, fondo + 3, 0, largo / tacche.max(1) as i32, s, st.muto);
        } else {
            t.rett(a, q, largo, 1, st.filo);
            t.testo(a - 6, q - riga / 2, 1, sin, s, st.muto);
        }
    }
    let fascia = if coricato { alto } else { largo } as f32 / punti as f32;
    let centro = |i: usize| (if coricato { top } else { a }) + (fascia * (i as f32 + 0.5)) as i32;
    // Le categorie, saltandone quando non ci stanno.
    let ogni = if coricato { (riga as f32 / fascia) as usize + 1 } else { ((0..punti.min(50)).map(|i| t.misura(nome(i))).max().unwrap_or(0).min(80) as f32 / fascia) as usize + 1 };
    for i in (0..punti).step_by(ogni) {
        if coricato { t.testo(a - 6, centro(i) - riga / 2, 1, sin, nome(i), st.muto); } else { t.testo(centro(i), fondo + 3, 0, (fascia * ogni as f32) as i32 - 4, nome(i), st.muto); }
    }
    let n = d.serie.len().max(1);
    let spesso = ((fascia * 0.7) as i32 / n as i32).clamp(1, 48);
    let zero = dove(0.0f64.clamp(min, max));
    for (k, (_, valori)) in d.serie.iter().enumerate() {
        let c = st.tinte[k % 6];
        let mut prima = None;
        for (i, &v) in valori.iter().enumerate().filter(|v| v.1.is_finite()) {
            let (q, m) = (dove(v), centro(i));
            let lato = m - spesso * n as i32 / 2 + spesso * k as i32;
            match tipo {
                Tipo::Linee => {
                    if let Some((px, py)) = prima { t.linea(px, py, m, q, 2, c); }
                    if punti < 40 { t.rett(m - 3, q - 3, 6, 6, c); }
                    prima = Some((m, q));
                }
                Tipo::Barre => t.rett(q.min(zero), lato, (q - zero).abs(), (spesso - 1).max(1), c),
                _ => t.rett(lato, q.min(zero), (spesso - 1).max(1), (q - zero).abs(), c),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passi_tondi() {
        assert_eq!([super::passo(15500.0, 4.0), super::passo(7.0, 4.0), super::passo(0.3, 4.0)], [5000.0, 2.0, 0.1]);
    }
}
