//! Voce di HaikuOS (scelta di Ivan, 20/12/2026: «voce nostra, piccola»): sintesi a formanti
//! dell'italiano alla Klatt, senza registrazioni e senza tabelle grandi. `no_std`, solo interi nel
//! giro per campione (il kernel non ha SSE): i float servono una volta ogni 5 ms per i coefficienti.
//!
//! Testo → `fonemi` (regole dell'ortografia italiana, accento) → `parla`: segmenti con bersagli
//! (formanti, ampiezze, tono) e durate italiane, transizioni verso i luoghi delle consonanti;
//! impulso glottale KLGLOTT88 con un po' di irregolarità e respiro, cinque risonatori in cascata con
//! il polo e lo zero nasale, rumore in parallelo per fricative ed esplosioni → PCM 16 kHz.
#![no_std]
extern crate alloc;
use alloc::vec::Vec;

/// Campioni al secondo dell'uscita (mono, 16 bit).
pub const RATE: u32 = 16_000;

/// Un suono del testo: simbolo, se porta l'accento, se è doppio.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fono {
    pub simbolo: char,
    pub forte: bool,
    pub doppia: bool,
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
            c if vocale(c) || "mnlrvfspbtdkgz".contains(c) => push(c),
            _ => {}
        }
        i += 1;
    }
    // Accento: la vocale accentata, se no la penultima vocale della parola (piana, la più comune).
    let mut v: Vec<Fono> = Vec::with_capacity(out.len());
    let mut w0 = 0;
    for k in 0..=out.len() {
        if k < out.len() && !matches!(out[k].0, ' ' | ',' | '.') {
            continue;
        }
        let parola = &out[w0..k];
        let voc: Vec<usize> = (0..parola.len()).filter(|&j| vocale(parola[j].0)).collect();
        let forte = parola.iter().position(|p| p.1 && vocale(p.0)).or_else(|| voc.len().checked_sub(2).map(|j| voc[j]).or(voc.first().copied()));
        for (j, p) in parola.iter().enumerate() {
            v.push(Fono { simbolo: p.0, forte: Some(j) == forte && voc.len() > 1, doppia: p.2 });
        }
        if k < out.len() {
            v.push(Fono { simbolo: out[k].0, forte: false, doppia: false });
        }
        w0 = k + 1;
    }
    v
}

/// Coseno senza libm: Taylor su [-π, π] (basta per i coefficienti).
fn cos(x: f32) -> f32 {
    use core::f32::consts::PI;
    let mut x = x % (2.0 * PI);
    if x > PI {
        x -= 2.0 * PI;
    }
    let x2 = x * x;
    let mut t = 1.0;
    let mut s = 1.0;
    for k in 1..8 {
        t *= -x2 / ((2 * k - 1) * (2 * k)) as f32;
        s += t;
    }
    s
}

fn sqrt(x: f32) -> f32 {
    let mut g = if x > 1.0 { x } else { 1.0 };
    for _ in 0..20 {
        g = 0.5 * (g + x / g);
    }
    g
}

/// e^-x con x piccolo (x = π·banda/RATE < 0,5).
fn exp_neg(x: f32) -> f32 {
    let mut t = 1.0;
    let mut s = 1.0;
    for k in 1..8 {
        t *= -x / k as f32;
        s += t;
    }
    s
}

const Q: f32 = (1 << 24) as f32;

/// Risonatore di Klatt in Q24: y = A x + B y1 + C y2. `zero` lo rovescia in antirisonatore.
#[derive(Default, Clone, Copy)]
struct Ris {
    a: i64,
    b: i64,
    c: i64,
    s1: i64,
    s2: i64,
    zero: bool,
}

impl Ris {
    /// `picco`: guadagno 1 sulla formante (rami in parallelo); se no 1 a frequenza zero (cascata).
    fn set(&mut self, f: u32, bw: u32, picco: bool) {
        let t = core::f32::consts::PI / RATE as f32;
        let r = exp_neg(t * bw as f32);
        let c = -(r * r);
        let th = 2.0 * t * f.min(RATE / 2 - 300) as f32;
        let b = 2.0 * r * cos(th);
        let a = if picco {
            let (co, c2) = (cos(th), cos(2.0 * th));
            let (si, s2) = (cos(th - core::f32::consts::FRAC_PI_2), cos(2.0 * th - core::f32::consts::FRAC_PI_2));
            let (re, im) = (1.0 - b * co - c * c2, b * si + c * s2);
            sqrt(re * re + im * im)
        } else {
            1.0 - b - c
        };
        (self.a, self.b, self.c) = if self.zero { ((Q / a) as i64, (-b / a * Q) as i64, (-c / a * Q) as i64) } else { ((a * Q) as i64, (b * Q) as i64, (c * Q) as i64) };
    }
    fn run(&mut self, x: i64) -> i64 {
        if self.zero {
            let y = (self.a * x + self.b * self.s1 + self.c * self.s2) >> 24;
            (self.s2, self.s1) = (self.s1, x);
            return y;
        }
        let y = ((self.a * x + self.b * self.s1 + self.c * self.s2) >> 24).clamp(-(1 << 37), 1 << 37);
        (self.s2, self.s1) = (self.s1, y);
        y
    }
}

/// Bersagli di un segmento. Ampiezze in 1/256.
#[derive(Clone, Copy, Default)]
struct Par {
    av: u32,
    af: u32,
    ah: u32,
    f: [u32; 3],
    b: [u32; 3],
    /// Zero nasale (uguale al polo a 270 Hz = nessun effetto).
    nz: u32,
    /// Inclinazione della voce: quanto passa del filtro passa basso (256 = tutto).
    tilt: u32,
    f0: u32,
}

/// Tipo di segmento, per le transizioni.
#[derive(Clone, Copy, PartialEq)]
enum Tipo {
    Sonora,
    Chiusa,
    Scoppio,
    Fricativa,
    Pausa,
}

#[derive(Clone, Copy)]
struct Seg {
    n: u32,
    p: Par,
    tipo: Tipo,
    /// Spettro del rumore: (frequenza, banda, ampiezza/256) ×3 e diretto (bypass).
    fr: [(u32, u32, u32); 3],
    by: u32,
    /// Il fono da cui viene.
    fo: usize,
}

const VOC: [(char, [u32; 3], [u32; 3]); 7] = [
    ('a', [720, 1250, 2500], [80, 90, 160]),
    ('e', [450, 1950, 2600], [70, 100, 160]),
    ('i', [280, 2250, 2950], [60, 100, 200]),
    ('o', [480, 880, 2450], [70, 90, 160]),
    ('u', [300, 720, 2350], [60, 90, 160]),
    ('y', [260, 2200, 3000], [60, 100, 200]),
    ('w', [290, 650, 2300], [60, 90, 160]),
];

const NO: [(u32, u32, u32); 3] = [(0, 100, 0); 3];
const S_: [(u32, u32, u32); 3] = [(5300, 1200, 256), (7000, 1000, 150), (0, 100, 0)];
const SC: [(u32, u32, u32); 3] = [(2600, 400, 200), (3800, 800, 160), (5500, 1500, 80)];
const F_: [(u32, u32, u32); 3] = [(6500, 2500, 70), (0, 100, 0), (0, 100, 0)];

fn sonora(f: [u32; 3], b: [u32; 3], av: u32) -> Par {
    Par { av, f, b, nz: 270, tilt: 150, ..Par::default() }
}

/// Formanti verso cui va la vocale vicina a una consonante (luogo d'articolazione).
fn luogo(c: char, vic: Option<char>) -> [u32; 3] {
    let fronte = matches!(vic, Some('i' | 'e' | 'y'));
    match c {
        'p' | 'b' | 'm' | 'f' | 'v' => [250, 900, 2200],
        'k' | 'g' => if fronte { [250, 2300, 2900] } else if matches!(vic, Some('o' | 'u' | 'w')) { [250, 1100, 2300] } else { [250, 1700, 2400] },
        'c' | 'j' | 'S' | 'N' | 'L' => [250, 2000, 2800],
        _ => [250, 1700, 2650],
    }
}

/// Suoni → segmenti con le durate italiane (vocale accentata in sillaba aperta lunga, doppie lunghe).
fn segmenti(f: &[Fono], domanda: bool) -> Vec<Seg> {
    let ms = |m: u32| m * RATE / 1000;
    let mut v: Vec<Seg> = Vec::new();
    let voc_at = |i: usize| f.get(i).map(|x| x.simbolo).filter(|c| VOC.iter().any(|v| v.0 == *c));
    let ultima_forte = f.iter().rposition(|x| x.forte).unwrap_or(usize::MAX);
    let ultima_voc = f.iter().rposition(|x| vocale(x.simbolo)).unwrap_or(usize::MAX);
    let mut seg = |n: u32, p: Par, tipo: Tipo, fr, by, fo| v.push(Seg { n, p, tipo, fr, by, fo });
    for (i, x) in f.iter().enumerate() {
        let c = x.simbolo;
        let dop = x.doppia;
        // La vocale vicina (dopo, se no prima) decide il luogo delle velari.
        let vic = voc_at(i + 1).or(if i > 0 { voc_at(i - 1) } else { None });
        let lu = luogo(c, vic);
        let bw = [90, 150, 250];
        let nul = Par { nz: 270, tilt: 150, f: lu, b: bw, ..Par::default() };
        if let Some(&(_, fo, bo)) = VOC.iter().find(|v| v.0 == c) {
            let d = if c == 'y' || c == 'w' {
                45
            } else {
                // Sillaba chiusa: due consonanti (o una doppia) prima della vocale dopo.
                let mut k = i + 1;
                while f.get(k).is_some_and(|y| !vocale(y.simbolo) && !matches!(y.simbolo, ' ' | ',' | '.')) {
                    k += 1;
                }
                let chiusa = k - i > 2 || f.get(i + 1).is_some_and(|y| y.doppia);
                let mut d = match (x.forte, chiusa) {
                    (true, false) => 125,
                    (true, true) => 90,
                    _ => 70,
                };
                if i == ultima_voc {
                    d = d * 3 / 2;
                }
                d
            };
            let mut p = sonora(fo, bo, if x.forte { 256 } else { 220 });
            p.ah = 6;
            seg(ms(d), p, Tipo::Sonora, NO, 0, i);
            continue;
        }
        let g = |a: u32, b: u32| ms(if dop { b } else { a });
        match c {
            'm' | 'n' | 'N' => {
                let (f2, f3, nz) = match c { 'm' => (1100, 2300, 1000), 'n' => (1600, 2600, 1800), _ => (2000, 2800, 2500) };
                let mut p = sonora([250, f2, f3], [100, 300, 400], 100);
                p.nz = nz;
                seg(if c == 'N' { ms(95) } else { g(55, 120) }, p, Tipo::Sonora, NO, 0, i);
            }
            'l' => seg(g(55, 120), sonora([360, 1250, 2700], [80, 120, 200], 190), Tipo::Sonora, NO, 0, i),
            'L' => seg(ms(95), sonora([280, 2000, 2800], [70, 120, 200], 180), Tipo::Sonora, NO, 0, i),
            'r' => {
                // Vibrante: un battito della lingua (il suono quasi si spegne), poi il colore della r.
                let rp = sonora([420, 1350, 1700], [100, 150, 200], 200);
                let colpo = sonora([350, 1500, 1800], [150, 200, 250], 40);
                for _ in 0..if dop { 3 } else { 1 } {
                    seg(ms(18), colpo, Tipo::Sonora, NO, 0, i);
                    seg(ms(25), rp, Tipo::Sonora, NO, 0, i);
                }
            }
            'f' | 'v' | 's' | 'z' | 'S' => {
                let sonoro = matches!(c, 'v' | 'z');
                let (fr, by, af, d) = match c {
                    'f' => (F_, 60, 140, 85),
                    'v' => (F_, 40, 60, 55),
                    's' => (S_, 10, 200, 90),
                    'z' => (S_, 10, 110, 65),
                    _ => (SC, 0, 200, 100),
                };
                let mut p = nul;
                p.af = af;
                if sonoro {
                    p.av = 110;
                    p.f = [260, lu[1], lu[2]];
                }
                seg(g(d, d * 2), p, Tipo::Fricativa, fr, by, i);
            }
            'p' | 'b' | 't' | 'd' | 'k' | 'g' | 'c' | 'j' | 'T' | 'D' => {
                let sonoro = matches!(c, 'b' | 'd' | 'g' | 'j' | 'D');
                // Chiusura: silenzio, o la «barra di voce» bassa e cupa delle sonore.
                let mut ch = nul;
                if sonoro {
                    ch.av = 70;
                    ch.f = [200, lu[1], lu[2]];
                    ch.b = [150, 400, 500];
                    ch.tilt = 25;
                }
                let affr = matches!(c, 'c' | 'j' | 'T' | 'D');
                seg(g(if affr { 45 } else { 55 }, if affr { 100 } else { 120 }), ch, Tipo::Chiusa, NO, 0, i);
                let mut sc = nul;
                if sonoro {
                    sc.av = 90;
                    sc.f[0] = 250;
                }
                if affr {
                    sc.af = if sonoro { 110 } else { 200 };
                    seg(ms(if sonoro { 50 } else { 60 }), sc, Tipo::Fricativa, if matches!(c, 'c' | 'j') { SC } else { S_ }, 0, i);
                } else {
                    let (fr, by) = match c {
                        'p' | 'b' => ([(1200, 800, 120), (0, 100, 0), (0, 100, 0)], 90),
                        't' | 'd' => ([(4000, 1500, 230), (6000, 2000, 130), (0, 100, 0)], 0),
                        _ => ([(lu[1].max(1400), 500, 230), (3000, 900, 100), (0, 100, 0)], 0),
                    };
                    sc.af = if sonoro { 80 } else { 140 };
                    // Le sorde italiane non soffiano: poco respiro dopo lo scoppio.
                    sc.ah = 0;
                    seg(ms(if matches!(c, 'k' | 'g') { 12 } else { 8 }), sc, Tipo::Scoppio, fr, by, i);
                }
            }
            ' ' => {}
            ',' => seg(ms(180), Par { nz: 270, f: [500, 1500, 2500], b: bw, ..Par::default() }, Tipo::Pausa, NO, 0, i),
            '.' => seg(ms(350), Par { nz: 270, f: [500, 1500, 2500], b: bw, ..Par::default() }, Tipo::Pausa, NO, 0, i),
            _ => {}
        }
    }
    // Tono: scende lungo la frase (125 → 100 Hz), sale di 20 Hz sulle accentate; in fondo cala a
    // 85 Hz, o con la domanda sale a 170 dall'ultima accentata.
    let tot: u32 = v.iter().map(|s| s.n).sum::<u32>().max(1);
    let mut t = 0u32;
    for s in v.iter_mut() {
        let x = &f[s.fo];
        let mut f0 = 125 - (t + s.n / 2) * 25 / tot;
        if vocale(x.simbolo) {
            f0 += if x.forte { 20 } else { 0 };
            if domanda && s.fo >= ultima_forte {
                f0 = 170;
            } else if !domanda && s.fo == ultima_voc {
                f0 = 85;
            }
        }
        s.p.f0 = f0;
        t += s.n;
    }
    v
}

/// Gruppi di parametri con transizioni diverse.
#[derive(Clone, Copy)]
enum Gruppo {
    Formanti,
    Ampiezze,
    Tono,
}

/// Finestra della transizione tra `a` e `b` (campioni prima e dopo il confine).
fn finestra(a: &Seg, b: &Seg, g: Gruppo) -> (u32, u32) {
    use Tipo::*;
    let ms = |m: u32| m * RATE / 1000;
    let (l, r) = match g {
        // La vocale parte dal luogo della consonante (e ci va), la consonante resta ferma.
        Gruppo::Formanti => match (a.tipo, b.tipo) {
            (Pausa, _) | (_, Pausa) => (0, 0),
            (Chiusa | Scoppio, Sonora) => (0, ms(40)),
            (Sonora, Chiusa) => (ms(30), 0),
            (Fricativa, Sonora) => (ms(5), ms(30)),
            (Sonora, Fricativa) => (ms(25), ms(5)),
            _ => (ms(20), ms(20)),
        },
        Gruppo::Ampiezze => match (a.tipo, b.tipo) {
            (_, Scoppio) => (0, 0),
            (Scoppio, _) => (ms(2), ms(6)),
            _ => (ms(5), ms(5)),
        },
        Gruppo::Tono => (ms(40), ms(40)),
    };
    (l.min(a.n / 2), r.min(b.n / 2))
}

/// Al campione `d` del segmento `i`: da quale a quale segmento si va, e quanto (0..=1024).
fn peso(v: &[Seg], i: usize, d: u32, g: Gruppo) -> (usize, usize, u32) {
    if i > 0 {
        let (l, r) = finestra(&v[i - 1], &v[i], g);
        if d < r {
            return (i - 1, i, (l + d) * 1024 / (l + r));
        }
    }
    if i + 1 < v.len() {
        let (l, r) = finestra(&v[i], &v[i + 1], g);
        let resta = v[i].n - d;
        if resta <= l && l > 0 {
            return (i, i + 1, (l - resta) * 1024 / (l + r));
        }
    }
    (i, i, 0)
}

fn mix(a: u32, b: u32, w: u32) -> u32 {
    (a * (1024 - w) + b * w) / 1024
}

/// Suoni → PCM a `RATE`. `domanda`: il tono sale in fondo.
pub fn parla(f: &[Fono], domanda: bool) -> Vec<i16> {
    let mut v = segmenti(f, domanda);
    // Le pause prendono le formanti vicine (niente salti quando la voce riparte).
    for i in 0..v.len() {
        if v[i].tipo == Tipo::Pausa {
            let vic = (0..i).rev().chain(i + 1..v.len()).find(|&j| v[j].tipo != Tipo::Pausa);
            if let Some(j) = vic {
                (v[i].p.f, v[i].p.b, v[i].p.nz) = (v[j].p.f, v[j].p.b, v[j].p.nz);
            }
        }
    }
    let tot: u32 = v.iter().map(|s| s.n).sum();
    let mut raw: Vec<i64> = Vec::with_capacity(tot as usize);
    // Cascata: polo nasale, zero nasale, F1-F5. Parallelo: tre risonatori del rumore.
    let mut cas = [Ris::default(); 7];
    cas[1].zero = true;
    cas[5].set(3500, 250, false);
    cas[6].set(4500, 300, false);
    cas[0].set(270, 100, false);
    let mut par = [Ris::default(); 3];
    let (mut fase, mut seme, mut src) = (0u32, 0x1234_5678u32, 0i64);
    let (mut jit, mut shim) = (0i64, 256i64);
    let mut p = Par::default();
    let (mut fr, mut by) = (NO, 0u32);
    let aperta = (u32::MAX / 256) * 150; // fase aperta della glottide: 60% del periodo
    for (i, s) in v.iter().enumerate() {
        for d in 0..s.n {
            if d % 80 == 0 {
                // Ogni 5 ms: bersagli mescolati con i vicini, coefficienti nuovi.
                let (a, b, w) = peso(&v, i, d, Gruppo::Formanti);
                let (pa, pb) = (&v[a].p, &v[b].p);
                p.f = [0, 1, 2].map(|j| mix(pa.f[j], pb.f[j], w));
                p.b = [0, 1, 2].map(|j| mix(pa.b[j], pb.b[j], w));
                p.nz = mix(pa.nz, pb.nz, w);
                let (a, b, w) = peso(&v, i, d, Gruppo::Ampiezze);
                let (pa, pb) = (&v[a].p, &v[b].p);
                (p.av, p.af, p.ah, p.tilt) = (mix(pa.av, pb.av, w), mix(pa.af, pb.af, w), mix(pa.ah, pb.ah, w), mix(pa.tilt, pb.tilt, w));
                let k = if pa.af * (1024 - w) >= pb.af * w { a } else { b };
                (fr, by) = (v[k].fr, v[k].by);
                let (a, b, w) = peso(&v, i, d, Gruppo::Tono);
                p.f0 = mix(v[a].p.f0, v[b].p.f0, w);
                cas[1].set(p.nz, 100, false);
                for j in 0..3 {
                    cas[2 + j].set(p.f[j], p.b[j], false);
                    par[j].set(fr[j].0.max(100), fr[j].1, true);
                }
            }
            // Rumore bianco (xorshift).
            seme ^= seme << 13;
            seme ^= seme >> 17;
            seme ^= seme << 5;
            let n = (seme >> 16) as i64 - 32768;
            // Impulso glottale KLGLOTT88 (derivata del flusso: 2t − 3t² nella fase aperta).
            let inc = (p.f0 as i64 * (u32::MAX / RATE) as i64 * (4096 + jit) / 4096) as u32;
            let (nf, giro) = fase.overflowing_add(inc);
            fase = nf;
            if giro {
                // Ogni periodo un poco diverso: tono (±0,5%) e forza (±3%).
                jit = (n >> 4) * 20 / 2048;
                shim = 256 + (((seme >> 8) & 15) as i64 - 8);
            }
            let open = fase < aperta;
            let g = if open {
                let t = ((fase as u64) << 15) / aperta as u64;
                let t = t as i64;
                2 * t - 3 * t * t / 32768
            } else {
                0
            };
            src += ((g - src) * p.tilt as i64) >> 8;
            let voce = (src * p.av as i64 >> 8) * shim >> 8;
            let respiro = (n * p.ah as i64 >> 8) + if open { n * p.av as i64 >> 13 } else { 0 };
            let mut y = (voce + respiro) << 2;
            for r in cas.iter_mut() {
                y = r.run(y);
            }
            let x = n * p.af as i64 >> 8;
            let mut z = x * by as i64 >> 8;
            for (j, r) in par.iter_mut().enumerate() {
                let o = r.run(x) * fr[j].2 as i64 >> 8;
                z += if j % 2 == 0 { o } else { -o };
            }
            raw.push(y + z * GP);
        }
    }
    // Volume: il picco della frase a 3/4 della scala; attacco e coda dolci.
    let picco = raw.iter().map(|y| y.abs()).max().unwrap_or(1).max(1);
    let mut out: Vec<i16> = raw.iter().map(|y| (y * 24_000 / picco) as i16).collect();
    let n = out.len().min(160);
    let len = out.len();
    for k in 0..n {
        out[k] = (out[k] as i32 * k as i32 / n as i32) as i16;
        out[len - 1 - k] = (out[len - 1 - k] as i32 * k as i32 / n as i32) as i16;
    }
    out
}

/// Guadagno del rumore rispetto alla voce (tarato a orecchio di spettro: s ≈ −10 dB da «a»).
const GP: i64 = 5;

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
        let forti: Vec<bool> = v.iter().filter(|f| vocale(f.simbolo)).map(|f| f.forte).collect();
        assert_eq!(forti, [true, false, false, true]);
    }
    #[test]
    fn suona_e_non_satura() {
        let pcm = di("Avvisi e calendario.");
        assert!(pcm.len() > RATE as usize / 2);
        let picco = pcm.iter().map(|x| (*x as i32).abs()).max().unwrap();
        assert!(picco > 2000 && picco < 32767, "picco {picco}");
    }
}
