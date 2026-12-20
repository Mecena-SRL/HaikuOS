//! Voce di HaikuOS (scelta di Ivan, 20/12/2026: «voce nostra, piccola»): sintesi a formanti
//! dell'italiano, senza registrazioni e senza tabelle grandi. `no_std`, solo interi nel giro per
//! campione (il kernel non ha SSE): i float servono una volta ogni 5 ms per i coefficienti.
//!
//! Testo → `fonemi` (regole dell'ortografia italiana, accento sulla penultima o sulla vocale
//! accentata) → `parla` (sorgente a dente di sega e rumore, tre risonatori in cascata) → PCM 16 kHz.
#![no_std]
extern crate alloc;
use alloc::vec::Vec;

/// Campioni al secondo dell'uscita (mono, 16 bit).
pub const RATE: u32 = 16_000;

/// Un suono: formanti, durata, quanto è voce e quanto rumore.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fono {
    pub simbolo: char,
    pub f: [u16; 3],
    pub ms: u16,
    /// Ampiezza della voce e del rumore, 0..=255.
    pub voce: u8,
    pub rumore: u8,
    /// Chiusura muta prima del suono (occlusive e affricate), in ms.
    pub chiusa: u16,
}

/// Tabella dei suoni: simbolo, F1-F3, ms, voce, rumore, chiusura.
const SUONI: &[(char, [u16; 3], u16, u8, u8, u16)] = &[
    ('a', [700, 1250, 2600], 85, 255, 0, 0),
    ('e', [480, 1900, 2550], 80, 255, 0, 0),
    ('i', [290, 2250, 2900], 75, 240, 0, 0),
    ('o', [500, 900, 2450], 85, 255, 0, 0),
    ('u', [320, 750, 2350], 75, 230, 0, 0),
    ('y', [290, 2200, 2900], 40, 200, 0, 0),
    ('w', [320, 750, 2300], 40, 200, 0, 0),
    ('m', [280, 1000, 2300], 65, 150, 0, 0),
    ('n', [280, 1600, 2600], 60, 150, 0, 0),
    ('N', [280, 2000, 2700], 75, 150, 0, 0),
    ('l', [350, 1200, 2700], 55, 190, 0, 0),
    ('L', [300, 2000, 2800], 75, 190, 0, 0),
    ('r', [450, 1300, 1700], 50, 180, 0, 0),
    ('v', [300, 1300, 2400], 60, 140, 50, 0),
    ('f', [1400, 2500, 5000], 80, 0, 90, 0),
    ('s', [4300, 5800, 7000], 85, 0, 90, 0),
    ('z', [4300, 5800, 7000], 70, 120, 120, 0),
    ('S', [2500, 3400, 5300], 95, 0, 100, 0),
    ('p', [800, 1500, 2500], 15, 0, 120, 55),
    ('b', [800, 1500, 2500], 15, 120, 60, 45),
    ('t', [1800, 3500, 5000], 15, 0, 130, 55),
    ('d', [1800, 3500, 5000], 15, 120, 60, 45),
    ('k', [1500, 2500, 3500], 20, 0, 130, 55),
    ('g', [1500, 2500, 3500], 20, 120, 60, 45),
    ('c', [2500, 3400, 5300], 65, 0, 160, 45),
    ('j', [2500, 3400, 5300], 55, 120, 110, 40),
    ('T', [4300, 5800, 7000], 60, 0, 160, 45),
    ('D', [4300, 5800, 7000], 55, 120, 110, 40),
    // Pause: tra parole, virgola, punto.
    (' ', [500, 1500, 2500], 15, 0, 0, 0),
    (',', [500, 1500, 2500], 160, 0, 0, 0),
    ('.', [500, 1500, 2500], 320, 0, 0, 0),
];

fn suono(c: char) -> Fono {
    let s = SUONI.iter().find(|s| s.0 == c).unwrap_or(&SUONI[SUONI.len() - 3]);
    Fono { simbolo: s.0, f: s.1, ms: s.2, voce: s.3, rumore: s.4, chiusa: s.5 }
}

fn vocale(c: char) -> bool {
    matches!(c, 'a' | 'e' | 'i' | 'o' | 'u')
}

/// Vocale senza accento e se lo aveva (à è é ì í ò ó ù ú).
fn base(c: char) -> (char, bool) {
    match c {
        'à' | 'á' => ('a', true),
        'è' | 'é' => ('e', true),
        'ì' | 'í' => ('i', true),
        'ò' | 'ó' => ('o', true),
        'ù' | 'ú' => ('u', true),
        c => (c.to_ascii_lowercase(), false),
    }
}

const CIFRE: [&str; 10] = ["zero", "uno", "due", "tre", "quattro", "cinque", "sei", "sette", "otto", "nove"];

/// Testo italiano → suoni. Le cifre si dicono una per una; segni e lettere sconosciute tacciono.
pub fn fonemi(testo: &str) -> Vec<Fono> {
    // Lettere minuscole senza accenti, con l'accento a parte; cifre in parole.
    let mut l: Vec<(char, bool)> = Vec::new();
    for c in testo.chars() {
        if let Some(d) = c.to_digit(10) {
            l.push((' ', false));
            l.extend(CIFRE[d as usize].chars().map(|c| (c, false)));
            l.push((' ', false));
        } else {
            let c = c.to_lowercase().next().unwrap_or(c);
            l.push(base(c));
        }
    }
    let at = |i: usize| l.get(i).map_or(' ', |c| c.0);
    let mut out: Vec<(char, bool, bool)> = Vec::new(); // simbolo, accentata, doppia
    let (mut i, mut dbl) = (0, false);
    while i < l.len() {
        let (c, acc) = l[i];
        let (n1, n2) = (at(i + 1), at(i + 2));
        // Doppia: la stessa consonante due volte allunga la chiusura o il suono che segue.
        if c.is_ascii_alphabetic() && !vocale(c) && c != 'h' && n1 == c {
            dbl = true;
            i += 1;
            continue;
        }
        let soft = matches!(n1, 'e' | 'i');
        // «i» muta tra c, g, sc e una vocale (ciao, giallo, sciopero).
        let skip_i = n1 == 'i' && vocale(n2) && !l[i + 1].1;
        let d = core::mem::take(&mut dbl);
        let mut push = |s: char| out.push((s, acc, d));
        match c {
            'c' if n1 == 'h' => {
                push('k');
                i += 1;
            }
            'c' if soft => {
                push('c');
                i += skip_i as usize;
            }
            'c' | 'k' | 'q' => push('k'),
            'g' if n1 == 'h' => {
                push('g');
                i += 1;
            }
            'g' if n1 == 'n' => {
                push('N');
                i += 1;
            }
            'g' if n1 == 'l' && n2 == 'i' => {
                push('L');
                i += 1 + (vocale(at(i + 3)) as usize);
            }
            'g' if soft => {
                push('j');
                i += skip_i as usize;
            }
            's' if n1 == 'c' && matches!(n2, 'e' | 'i') => {
                push('S');
                i += 1 + (n2 == 'i' && vocale(at(i + 3))) as usize;
            }
            's' if matches!(n1, 'b' | 'd' | 'g' | 'l' | 'm' | 'n' | 'r' | 'v') => push('z'),
            'z' => push('T'),
            'x' => {
                push('k');
                push('s');
            }
            'j' => push('y'),
            'y' => push('i'),
            'h' => {}
            'u' if matches!(at(i.wrapping_sub(1)), 'q' | 'g') && vocale(n1) => push('w'),
            'i' | 'u' if vocale(n1) && !acc && (i == 0 || !vocale(at(i - 1))) => push(if c == 'i' { 'y' } else { 'w' }),
            ',' | ';' | ':' | '(' | ')' | '-' | '—' => push(','),
            '.' | '!' | '?' | '\n' | '«' | '»' => push('.'),
            c if c.is_whitespace() => push(' '),
            c if vocale(c) || SUONI.iter().any(|s| s.0 == c && c.is_ascii_lowercase()) => push(c),
            _ => {}
        }
        i += 1;
    }
    // Accento: la vocale accentata, se no la penultima vocale della parola (piana, la più comune).
    let mut v: Vec<Fono> = Vec::with_capacity(out.len());
    let mut w0 = 0;
    for k in 0..=out.len() {
        let fine = k == out.len() || matches!(out[k].0, ' ' | ',' | '.');
        if !fine {
            continue;
        }
        let parola = &out[w0..k];
        let voc: Vec<usize> = (0..parola.len()).filter(|&j| vocale(parola[j].0)).collect();
        let forte = parola.iter().position(|p| p.1 && vocale(p.0)).or_else(|| voc.len().checked_sub(2).map(|j| voc[j]).or(voc.first().copied()));
        for (j, p) in parola.iter().enumerate() {
            let mut f = suono(p.0);
            if Some(j) == forte && voc.len() > 1 {
                f.ms = f.ms * 3 / 2;
            }
            if p.2 {
                f.chiusa = f.chiusa * 2 + 20;
                f.ms = f.ms * 9 / 5;
            }
            v.push(f);
        }
        if k < out.len() {
            v.push(suono(out[k].0));
        }
        w0 = k + 1;
    }
    v
}

/// Seno e coseno senza libm: Taylor su [-π, π] (bastano per i coefficienti).
fn cos(x: f32) -> f32 {
    let mut x = x % (2.0 * core::f32::consts::PI);
    if x > core::f32::consts::PI {
        x -= 2.0 * core::f32::consts::PI;
    }
    let x2 = x * x;
    1.0 - x2 / 2.0 + x2 * x2 / 24.0 - x2 * x2 * x2 / 720.0 + x2 * x2 * x2 * x2 / 40320.0 - x2 * x2 * x2 * x2 * x2 / 3628800.0
}

fn sqrt(x: f32) -> f32 {
    let mut g = if x > 1.0 { x } else { 1.0 };
    for _ in 0..20 {
        g = 0.5 * (g + x / g);
    }
    g
}

fn exp_neg(x: f32) -> f32 {
    // e^-x per 0 ≤ x ≤ 1 circa (banda/frequenza piccola).
    1.0 - x + x * x / 2.0 - x * x * x / 6.0 + x * x * x * x / 24.0
}

/// Risonatore di Klatt in Q24: y = A x + B y1 + C y2.
#[derive(Default, Clone, Copy)]
struct Ris {
    a: i64,
    b: i64,
    c: i64,
    y1: i64,
    y2: i64,
}

impl Ris {
    fn set(&mut self, f: u32, bw: u32) {
        let t = core::f32::consts::PI / RATE as f32;
        let r = exp_neg(t * bw as f32);
        let c = -(r * r);
        let th = 2.0 * t * f as f32;
        let (co, c2) = (cos(th), cos(2.0 * th));
        let (si, s2) = (cos(th - core::f32::consts::FRAC_PI_2), cos(2.0 * th - core::f32::consts::FRAC_PI_2));
        let b = 2.0 * r * co;
        // Guadagno 1 al centro della formante: le tre in cascata non esplodono.
        let (re, im) = (1.0 - b * co - c * c2, b * si + c * s2);
        let a = sqrt(re * re + im * im);
        const Q: f32 = (1 << 24) as f32;
        (self.a, self.b, self.c) = ((a * Q) as i64, (b * Q) as i64, (c * Q) as i64);
    }
    fn run(&mut self, x: i64) -> i64 {
        let y = (self.a * x + self.b * self.y1 + self.c * self.y2) >> 24;
        let y = y.clamp(-(1 << 36), 1 << 36);
        (self.y2, self.y1) = (self.y1, y);
        y
    }
}

/// Suoni → PCM a `RATE`. Il tono scende lungo la frase (da 130 a 100 Hz); col «?» sale in fondo.
pub fn parla(f: &[Fono], domanda: bool) -> Vec<i16> {
    let tot: u32 = f.iter().map(|f| (f.ms + f.chiusa) as u32).sum::<u32>().max(1);
    let mut raw: Vec<i64> = Vec::with_capacity((tot * RATE / 1000) as usize);
    let mut ris = [Ris::default(); 3];
    let (mut fase, mut seme, mut lp, mut prev_n) = (0u32, 0x1234_5678u32, 0i64, 0i64);
    // Ampiezze di voce e rumore in 1/256, ammorbidite campione per campione (niente clic).
    let (mut cva, mut cna) = (0i64, 0i64);
    let mut prima = f.first().map_or([500, 1500, 2500], |f| f.f);
    let mut t_ms = 0u32;
    for s in f {
        // Chiusura: silenzio (occlusive sorde) o un ronzio basso (sonore).
        let chiusa = s.chiusa as u32 * RATE / 1000;
        let lungo = s.ms as u32 * RATE / 1000;
        for k in 0..chiusa + lungo {
            if k % 80 == 0 {
                // Ogni 5 ms: formanti verso il bersaglio nel primo 40% del suono.
                let q = if k < chiusa { 0 } else { ((k - chiusa) * 1024 / (lungo * 2 / 5).max(1)).min(1024) };
                for j in 0..3 {
                    let fj = (prima[j] as u32 * (1024 - q) + s.f[j] as u32 * q) / 1024;
                    let bw = if s.rumore > s.voce { 300 + j as u32 * 100 } else { 60 + j as u32 * 40 };
                    ris[j].set(fj.min(RATE / 2 - 200), bw);
                }
            }
            let ms = t_ms + k * 1000 / RATE;
            let p = ms * 1024 / tot;
            let f0 = if domanda && p > 820 { 100 + (p - 820) * 60 / 204 } else { 130 - p * 30 / 1024 };
            fase = fase.wrapping_add(f0 * (u32::MAX / RATE));
            // Dente di sega ammorbidito: la voce; xorshift: il rumore (derivato, per le sibilanti).
            let saw = (fase >> 16) as i64 - 32768;
            lp += (saw - lp) >> 2;
            seme ^= seme << 13;
            seme ^= seme >> 17;
            seme ^= seme << 5;
            let n = (seme >> 16) as i64 - 32768;
            let hn = n - prev_n;
            prev_n = n;
            let (va, na) = if k < chiusa { (if s.voce > 0 { 40 } else { 0 }, 0) } else { (s.voce as i64, s.rumore as i64) };
            let r = if s.simbolo == 'r' && (k / 320) % 2 == 1 { 3 } else { 4 }; // vibrante: battiti
            cva += ((va << 8) - cva) >> 5;
            cna += ((na << 8) - cna) >> 5;
            let x = (lp * cva * r / 4 + hn * cna / 4) >> 4;
            if va == 0 && na == 0 && cva < 64 && cna < 64 {
                // Pausa: i risonatori tacciono davvero (niente code d'arrotondamento).
                for rj in ris.iter_mut() {
                    (rj.y1, rj.y2) = (0, 0);
                }
            }
            let mut y = x;
            for rj in ris.iter_mut() {
                y = rj.run(y);
            }
            raw.push(y);
        }
        if s.voce > 0 || s.rumore > 0 {
            prima = s.f;
        }
        t_ms += s.ms as u32 + s.chiusa as u32;
    }
    // Volume: il picco della frase a 3/4 della scala.
    let picco = raw.iter().map(|y| y.abs()).max().unwrap_or(1).max(1);
    let mut out: Vec<i16> = raw.iter().map(|y| (y * 24_000 / picco) as i16).collect();
    // Attacco e coda dolci (niente clic).
    let n = out.len().min(160);
    for k in 0..n {
        let len = out.len();
        out[k] = (out[k] as i32 * k as i32 / n as i32) as i16;
        out[len - 1 - k] = (out[len - 1 - k] as i32 * k as i32 / n as i32) as i16;
    }
    out
}

/// Testo → PCM a `RATE`, in un passo.
pub fn di(testo: &str) -> Vec<i16> {
    parla(&fonemi(testo), testo.trim_end().ends_with('?'))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(t: &str) -> alloc::string::String {
        fonemi(t).iter().map(|f| f.simbolo).collect()
    }
    #[test]
    fn regole_italiane() {
        assert_eq!(s("ciao"), "cao");
        assert_eq!(s("chiesa"), "kyesa");
        assert_eq!(s("gnocchi"), "Noki");
        assert_eq!(s("figlio"), "fiLo");
        assert_eq!(s("scena"), "Sena");
        assert_eq!(s("quattro"), "kwatro");
        assert_eq!(s("pizza"), "piTa");
        assert!(s("Già, 3.").starts_with("ja,") && s("Già, 3.").contains("tre"));
    }
    #[test]
    fn accento_penultima_o_segnato() {
        let v = fonemi("casa città");
        let ms: Vec<u16> = v.iter().filter(|f| vocale(f.simbolo)).map(|f| f.ms).collect();
        assert!(ms[0] > ms[1], "cAsa");
        assert!(ms[3] > ms[2], "cittÀ");
    }
    #[test]
    fn suona_e_non_satura() {
        let pcm = di("Avvisi e calendario.");
        assert!(pcm.len() > RATE as usize / 2);
        let picco = pcm.iter().map(|x| (*x as i32).abs()).max().unwrap();
        assert!(picco > 2000 && picco < 32767, "picco {picco}");
    }
}
