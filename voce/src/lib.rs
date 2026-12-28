//! Voce di HaikuOS. Ivan, 21/12/2026: «pezzi di voce vera» (dopo due voci a formule che suonavano
//! da robot). Sintesi a difoni: ogni pezzo va dalla metà di un suono alla metà del seguente; li ha
//! letti una volta sola Kokoro-82M (Apache-2.0) e li ha tagliati `strumenti/fai_voce.py`
//! (`dati/voce.bin`, mu-law 8 bit a 16 kHz, con i segni dei periodi della voce).
//!
//! Testo → `fonemi` (regole dell'ortografia italiana, accento) → durate e tono di ogni suono →
//! TD-PSOLA: un periodo alla volta, ripreso dal pezzo giusto e posato al tono voluto; i pezzi si
//! ricuciono da soli sovrapponendo i periodi. `no_std`, solo interi (il kernel non ha SSE).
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
            // Tra due vocali la s è sonora (casa, musica), come la dice Kokoro.
            's' if vocale(at(i.wrapping_sub(1))) && vocale(n1) => push('z'),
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


/// I pezzi di voce (vedi `strumenti/fai_voce.py`): intestazione, decodifica mu-law, tavola dei
/// difoni (20 byte l'uno), segni dei periodi (u16, bit alto = voce), campioni.
fn voce() -> &'static [u8] {
    haiku_sistema::grande!("../../voce/dati/voce.bin")
}

fn u16a(o: usize) -> u32 {
    u16::from_le_bytes([voce()[o], voce()[o + 1]]) as u32
}

fn u32a(o: usize) -> u32 {
    u32::from_le_bytes([voce()[o], voce()[o + 1], voce()[o + 2], voce()[o + 3]])
}

/// Un difone: dove stanno i campioni e quanti sono (con un margine ai lati per i grani), dove
/// comincia, dove finisce il primo suono, dove finisce; i segni dei periodi.
#[derive(Clone, Copy)]
struct Pezzo {
    off: usize,
    len: u32,
    ini: u32,
    cut: u32,
    fin: u32,
    nseg: usize,
    seg: usize,
}

struct Voce {
    foni: &'static [u8],
    /// [x · n + y] → difone + 1 (0: manca).
    indice: Vec<u16>,
    tab: usize,
    segni: usize,
    camp: usize,
    lut: [i16; 256],
    /// Tono medio della voce (Hz).
    f0: u32,
}

impl Voce {
    fn new() -> Voce {
        let n = voce()[9] as usize;
        let o = 10 + n;
        let (ndif, nseg) = (u16a(o) as usize, u32a(o + 2) as usize);
        let mut lut = [0i16; 256];
        for (k, l) in lut.iter_mut().enumerate() {
            *l = u16a(o + 6 + 2 * k) as u16 as i16;
        }
        let tab = o + 6 + 512;
        let mut indice = alloc::vec![0u16; n * n];
        for d in 0..ndif {
            let e = tab + 20 * d;
            indice[voce()[e] as usize * n + voce()[e + 1] as usize] = d as u16 + 1;
        }
        let segni = tab + 20 * ndif;
        Voce { foni: &voce()[10..10 + n], indice, tab, segni, camp: segni + 2 * nseg, lut, f0: u16a(7) }
    }
    fn fono(&self, c: char) -> Option<usize> {
        self.foni.iter().position(|&f| f as char == c)
    }
    fn cerca(&self, x: usize, y: usize) -> Option<usize> {
        match self.indice[x * self.foni.len() + y] {
            0 => None,
            d => Some(d as usize - 1),
        }
    }
    fn pezzo(&self, d: usize) -> Pezzo {
        let e = self.tab + 20 * d;
        Pezzo {
            off: u32a(e + 2) as usize,
            len: u16a(e + 6),
            ini: u16a(e + 8),
            cut: u16a(e + 10),
            fin: u16a(e + 12),
            nseg: u16a(e + 14) as usize,
            seg: u32a(e + 16) as usize,
        }
    }
    fn campione(&self, p: &Pezzo, i: i32) -> i32 {
        if i < 0 || i as u32 >= p.len {
            0
        } else {
            self.lut[voce()[self.camp + p.off + i as usize] as usize] as i32
        }
    }
    /// Il segno k del pezzo: posizione e se è un periodo di voce.
    fn segno(&self, p: &Pezzo, k: usize) -> (u32, bool) {
        let v = u16a(self.segni + 2 * (p.seg + k));
        (v & 0x7fff, v & 0x8000 != 0)
    }
}

/// Un suono da dire: quale, quanti campioni, che tono (Hz) a metà.
#[derive(Clone, Copy)]
struct Unita {
    f: usize,
    n: u32,
    f0: u32,
}

fn ms(m: u32) -> u32 {
    m * RATE / 1000
}

/// Durata di un suono in ms: accentata in sillaba aperta lunga, doppie lunghe, ultima allungata.
/// (Kokoro parla un poco più svelto, ma così si capisce meglio: 76% delle parole contro 68%.)
fn durata(f: &[Fono], i: usize, ultima: usize) -> u32 {
    let x = f[i];
    if vocale(x.simbolo) {
        let mut k = i + 1;
        while f.get(k).is_some_and(|y| !vocale(y.simbolo) && !matches!(y.simbolo, ' ' | ',' | '.')) {
            k += 1;
        }
        let chiusa = k - i > 2 || f.get(i + 1).is_some_and(|y| y.doppia);
        let d = match (x.forte, chiusa) {
            (true, false) => 120,
            (true, true) => 90,
            _ => 65,
        };
        return if i == ultima { d * 3 / 2 } else { d };
    }
    let d = match x.simbolo {
        'p' | 't' | 'k' | 'b' | 'd' | 'g' => 70,
        'c' | 'j' | 'T' | 's' | 'S' => 95,
        'f' | 'v' | 'z' => 75,
        'N' | 'L' => 90,
        'r' | 'y' | 'w' => 45,
        _ => 60,
    };
    if x.doppia { d * 9 / 5 } else { d }
}

/// Suoni → unità con durata e tono. Il tono scende piano lungo la frase, sale sulle accentate,
/// cala in fondo; nella domanda sale dall'ultima accentata.
fn unita(f: &[Fono], domanda: bool, v: &Voce) -> Vec<Unita> {
    let ultima = f.iter().rposition(|x| vocale(x.simbolo)).unwrap_or(usize::MAX);
    let ultima_forte = f.iter().rposition(|x| x.forte).unwrap_or(usize::MAX);
    let mut u: Vec<(usize, u32, u8)> = alloc::vec![(0, 30, 0)]; // fono, ms, tono
    for (i, x) in f.iter().enumerate() {
        let (fo, d) = match x.simbolo {
            ' ' => continue,
            ',' => (0, 180),
            '.' => (0, 300),
            c => match v.fono(c) {
                Some(k) => (k, durata(f, i, ultima)),
                None => continue,
            },
        };
        let tono = if !vocale(x.simbolo) {
            0
        } else if domanda && i >= ultima_forte {
            3
        } else if !domanda && i == ultima {
            2
        } else {
            x.forte as u8
        };
        match u.last_mut() {
            Some(l) if fo == 0 && l.0 == 0 => l.1 = l.1.max(d),
            _ => u.push((fo, d, tono)),
        }
    }
    if u.last().is_some_and(|l| l.0 != 0) {
        u.push((0, 30, 0));
    }
    let tot = u.iter().map(|x| x.1).sum::<u32>().max(1);
    let mut t = 0;
    u.iter()
        .map(|&(f, d, tono)| {
            // Centesimi del tono medio: da 108 a 92 lungo la frase.
            let base = 108 - (t + d / 2) * 16 / tot;
            t += d;
            let c = match tono {
                1 => base * 112 / 100,
                2 => 82,
                3 => 135,
                _ => base,
            };
            Unita { f, n: ms(d), f0: v.f0 * c / 100 }
        })
        .collect()
}

/// Un tratto dell'uscita: [o0, o1) viene da [a0, a1) del difone d.
struct Tratto {
    d: usize,
    a0: u32,
    a1: u32,
    o0: u32,
    o1: u32,
}

/// Somma all'uscita (centro `t`) il pezzo intorno al campione `c`: la finestra sale in `l`
/// campioni e scende in `r` (smoothstep: due finestre vicine sommano a 1).
fn grano(out: &mut [i32], v: &Voce, p: &Pezzo, t: i32, c: i32, l: i32, r: i32) {
    for j in -l..r {
        let o = t + j;
        if o < 0 || o as usize >= out.len() {
            continue;
        }
        let x = if j < 0 { ((l + j) << 15) / l } else { ((r - j) << 15) / r } as i64;
        let w = (x * x >> 15) * (3 * 32768 - 2 * x) >> 15;
        out[o as usize] += (v.campione(p, c + j) as i64 * w >> 15) as i32;
    }
}

/// Suoni → PCM a `RATE`. `domanda`: il tono sale in fondo.
pub fn parla(f: &[Fono], domanda: bool) -> Vec<i16> {
    let v = Voce::new();
    // Difoni tra suoni vicini; se una coppia manca, si passa per un attimo di silenzio.
    let mut u: Vec<Unita> = Vec::new();
    let mut dif: Vec<usize> = Vec::new();
    for x in unita(f, domanda, &v) {
        if let Some(p) = u.last().copied() {
            match v.cerca(p.f, x.f) {
                Some(d) => dif.push(d),
                None => {
                    let (Some(a), Some(b)) = (v.cerca(p.f, 0), v.cerca(0, x.f)) else { continue };
                    dif.push(a);
                    u.push(Unita { f: 0, n: ms(10), f0: x.f0 });
                    dif.push(b);
                }
            }
        }
        u.push(x);
    }
    // Ogni suono è la seconda metà di un difone e la prima del seguente, stirate alla sua durata.
    let mut tr: Vec<Tratto> = Vec::new();
    let mut mezzi: Vec<(u32, u32)> = Vec::new();
    let mut o = 0u32;
    for k in 0..u.len() {
        let a = (k > 0).then(|| (dif[k - 1], v.pezzo(dif[k - 1]).cut, v.pezzo(dif[k - 1]).fin));
        let b = (k + 1 < u.len()).then(|| (dif[k], v.pezzo(dif[k]).ini, v.pezzo(dif[k]).cut));
        let (na, nb) = (a.map_or(0, |x| x.2 - x.1), b.map_or(0, |x| x.2 - x.1));
        let oa = (u[k].n as u64 * na as u64 / (na + nb).max(1) as u64) as u32;
        for (x, o0, o1) in [(a, o, o + oa), (b, o + oa, o + u[k].n)] {
            if let Some((d, a0, a1)) = x {
                if o1 > o0 {
                    tr.push(Tratto { d, a0, a1, o0, o1 });
                }
            }
        }
        mezzi.push((o + u[k].n / 2, u[k].f0));
        o += u[k].n;
    }
    // TD-PSOLA: un grano per periodo al tono voluto; dove non c'è voce, grani fissi di 5 ms.
    let tot = o;
    let mut out = alloc::vec![0i32; tot as usize];
    let (mut t, mut k, mut m) = (0u32, 0usize, 0usize);
    while t < tot && !tr.is_empty() {
        while k + 1 < tr.len() && tr[k].o1 <= t {
            k += 1;
        }
        while m + 2 < mezzi.len() && mezzi[m + 1].0 <= t {
            m += 1;
        }
        let z = &tr[k];
        let p = v.pezzo(z.d);
        let a = z.a0 + (t.saturating_sub(z.o0) as u64 * (z.a1 - z.a0) as u64 / (z.o1 - z.o0) as u64) as u32;
        // Il segno più vicino ad `a`.
        let (mut lo, mut hi) = (0, p.nseg);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if v.segno(&p, mid).0 < a { lo = mid + 1 } else { hi = mid }
        }
        let j = if lo == p.nseg || (lo > 0 && a - v.segno(&p, lo - 1).0 < v.segno(&p, lo).0 - a) { lo.wrapping_sub(1) } else { lo };
        let (c, voce) = if j < p.nseg { v.segno(&p, j) } else { (a, false) };
        if voce {
            let periodo = |q: usize, r: usize| match (v.segno(&p, q), v.segno(&p, r)) {
                ((x, true), (y, true)) => y - x,
                _ => 0,
            };
            let l = if j > 0 { periodo(j - 1, j) } else { 0 };
            let r = if j + 1 < p.nseg { periodo(j, j + 1) } else { 0 };
            let (l, r) = match (l, r) {
                (0, 0) => (100, 100),
                (0, r) => (r, r),
                (l, 0) => (l, l),
                x => x,
            };
            grano(&mut out, &v, &p, t as i32, c as i32, l.clamp(32, 400) as i32, r.clamp(32, 400) as i32);
            let ((ta, fa), (tb, fb)) = (mezzi[m], mezzi[(m + 1).min(mezzi.len() - 1)]);
            let f0 = if tb > ta && t > ta { fa as i64 + (fb as i64 - fa as i64) * (t.min(tb) - ta) as i64 / (tb - ta) as i64 } else { fa as i64 };
            t += RATE / f0.max(50) as u32;
        } else {
            grano(&mut out, &v, &p, t as i32, a as i32, 80, 80);
            t += 80;
        }
    }
    let picco = out.iter().map(|x| x.abs()).max().unwrap_or(1).max(1) as i64;
    out.iter().map(|&x| (x as i64 * 24_000 / picco) as i16).collect()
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
        assert_eq!(s("chiesa"), "kyeza");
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
    fn ogni_suono_ha_i_suoi_pezzi() {
        let v = Voce::new();
        for c in "aeioupbtdkgfvszScjTmnNlLryw".chars() {
            let k = v.fono(c).unwrap();
            assert!(v.cerca(0, k).is_some() && v.cerca(k, 0).is_some(), "{c}");
        }
    }
    #[test]
    fn suona_e_non_satura() {
        let pcm = di("Avvisi e calendario.");
        assert!(pcm.len() > RATE as usize / 2);
        let picco = pcm.iter().map(|x| (*x as i32).abs()).max().unwrap();
        assert!(picco > 2000 && picco < 32767, "picco {picco}");
    }
}
