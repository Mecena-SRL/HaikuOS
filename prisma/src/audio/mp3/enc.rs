//! Scrive MP3 (MPEG-1 Layer III, stereo, bitrate fisso) man mano che il suono arriva. Le tabelle sono quelle
//! del lettore. Dove va il rumore lo decide `mira` in un colpo solo, dal volume di ogni banda e di quelle vicine;
//! i quattro pezzi di un fotogramma si dividono i bit salendo insieme (`fotogramma`). Un colpo di batteria passa
//! ai blocchi corti (`forma`), se no il rumore si sentirebbe prima del colpo.
use super::*;

/// Ritardo dichiarato in testa: chi legge ne toglie altri 529, e il primo campione è il primo.
const DELAY: u64 = 528;
const TABS: [&[usize]; 16] = {
    let (a, b, c, d): (&[usize], &[usize], &[usize], &[usize]) = (&[5, 6], &[7, 8, 9], &[10, 11, 12], &[13, 15]);
    [&[0], &[1], &[2, 3], a, b, b, c, c, d, d, d, d, d, d, d, d]
};

/// Un granulo di un canale: righe, passo cercato per banda, valori scritti.
#[derive(Clone)]
struct Part {
    g: Gr,
    x: [f32; 576],
    /// |x|^(3/4).
    p: [f32; 576],
    sf: [u8; 39],
    q: [u16; 576],
    /// Guadagno di partenza, prima di dividere i bit.
    base: i32,
    /// Fine dei valori grandi e delle quadruple.
    big: usize,
    quad: usize,
    bits: usize,
    /// Bande nelle prime due regioni.
    reg: (usize, usize),
}

struct Out {
    b: Vec<u8>,
    acc: u64,
    n: u32,
}

impl Out {
    fn put(&mut self, v: u32, n: u32) {
        self.acc = self.acc << n | v as u64;
        self.n += n;
        while self.n >= 8 {
            self.n -= 8;
            self.b.push((self.acc >> self.n) as u8);
        }
    }
}

pub struct Mp3Encoder {
    st: Box<State>,
    /// Codici di Huffman: (codice, bit) per tabella e simbolo.
    codes: Vec<[(u16, u8); 256]>,
    h: Hdr,
    /// Campioni che aspettano di fare un granulo, gli ultimi 480 di prima davanti.
    hist: [Vec<f32>; 2],
    /// Sottobande di tre granuli per canale: prima, adesso, dopo.
    sb: [[[[f32; 32]; 18]; 3]; 2],
    /// Forza degli acuti negli ultimi sei passi, per canale.
    level: [[f32; 6]; 2],
    /// Granuli che un colpo vuole corti: adesso e i due dopo; e se quello di prima lo era.
    short: [bool; 3],
    was: bool,
    /// Granuli arrivati, fotogrammi da scrivere in tutto, scritti.
    seen: u64,
    frames: u64,
    done: u64,
    parts: Vec<Part>,
    /// Resto della divisione che decide il byte di riempimento (44,1 kHz).
    slack: usize,
    n: u64,
}

impl Mp3Encoder {
    /// `n`: campioni per canale che arriveranno. Frequenza: 32, 44,1 o 48 kHz.
    pub fn new(rate: u32, kbps: u16, n: u64) -> Result<Mp3Encoder> {
        let sr = RATES[..3].iter().position(|&r| r == rate).ok_or(Error::Unsupported)?;
        BITRATE[2][1..].iter().position(|&k| k == kbps).ok_or(Error::Unsupported)?;
        let mut codes = vec![[(0u16, 0u8); 256]; 16];
        for (i, &(c, l)) in QUAD.iter().enumerate() {
            codes[0][i] = (c as u16, l);
        }
        let mut a = 0;
        for (t, n) in HSIZE.into_iter().enumerate() {
            let mut code = 0u64;
            for (&l, &s) in HLEN[a..a + n].iter().zip(&HSYM[a..]) {
                codes[t + 1][s as usize] = ((code >> (32 - l)) as u16, l);
                code += 1 << (32 - l);
            }
            a += n;
        }
        Ok(Mp3Encoder {
            st: State::new(),
            codes,
            h: Hdr { v: 0, layer: 3, crc: false, kbps: kbps as usize, sr, pad: false, mode: 1, ext: 0 },
            hist: [vec![0.0; 480], vec![0.0; 480]],
            sb: [[[[0.0; 32]; 18]; 3]; 2],
            level: [[0.0; 6]; 2],
            short: [false; 3],
            was: false,
            seen: 0,
            frames: (n + DELAY + 529).div_ceil(1152),
            done: 0,
            parts: Vec::with_capacity(4),
            slack: 0,
            n,
        })
    }

    /// Byte che escono in tutto, testa compresa.
    pub fn len(&self) -> u64 {
        (self.frames + 1) * 144_000 * self.h.kbps as u64 / RATES[self.h.sr] as u64
    }

    /// Il primo fotogramma: quanti ne seguono e quanto silenzio togliere (etichetta «LAME», la leggono tutti).
    pub fn head(&mut self) -> Vec<u8> {
        let len = self.next_len();
        let mut o = self.header().to_vec();
        o.resize(36, 0);
        o.extend(b"Info\0\0\0\x07");
        o.extend((self.frames as u32).to_be_bytes());
        o.extend((self.len() as u32).to_be_bytes());
        o.extend((0..100).map(|i| (i * 256 / 100) as u8));
        o.extend(b"LAME-tag \x01\xC8\0\0\0\0\0\0\0\0\0\xFF");
        let pad = self.frames * 1152 - self.n - DELAY;
        o.extend(&((DELAY << 12 | pad) as u32).to_be_bytes()[1..]);
        o.resize(len, 0);
        o
    }

    fn header(&self) -> [u8; 4] {
        let bi = BITRATE[2].iter().position(|&k| k as usize == self.h.kbps).unwrap() as u8;
        let (sr, pad) = (self.h.sr as u8, self.h.pad as u8);
        [0xFF, 0xFB, bi << 4 | sr << 2 | pad << 1, self.h.mode << 6 | self.h.ext << 4 | 4]
    }

    /// Lunghezza del prossimo fotogramma, col byte in più quando serve.
    fn next_len(&mut self) -> usize {
        let rate = RATES[self.h.sr] as usize;
        self.slack += 144_000 * self.h.kbps % rate;
        self.h.pad = self.slack >= rate;
        self.slack -= rate * self.h.pad as usize;
        self.h.len(0)
    }

    /// Campioni L e R alternati, da ±1, quanti si vuole; i fotogrammi pronti vanno in fondo a `out`.
    pub fn push(&mut self, pcm: &[f32], out: &mut Vec<u8>) {
        for c in pcm.chunks_exact(2) {
            self.hist[0].push(c[0]);
            self.hist[1].push(c[1]);
            if self.hist[0].len() == 480 + 576 {
                self.granule(out);
            }
        }
    }

    pub fn finish(mut self, out: &mut Vec<u8>) {
        while self.done < self.frames {
            self.push(&[0.0; 1152], out);
        }
    }

    fn granule(&mut self, out: &mut Vec<u8>) {
        for c in 0..2 {
            self.sb[c].rotate_left(1);
            for t in 0..18 {
                self.sb[c][2][t] = analysis(&self.st, &self.hist[c][t * 32..]);
            }
            self.hist[c].drain(..576);
        }
        // un colpo nei primi due terzi vuole corto il granulo in cui arriva, dopo quello seguente
        self.short = [self.short[1], self.short[2], false];
        for c in 0..2 {
            for (k, s) in self.sb[c][2].chunks(3).enumerate() {
                let e = s.iter().flat_map(|s| &s[2..]).map(|x| x * x).sum::<f32>();
                if e > 1e-6 && e > 0.8 * self.level[c].iter().sum::<f32>() {
                    self.short[1 + (k >= 4) as usize] = true;
                }
                self.level[c].rotate_left(1);
                self.level[c][5] = e;
            }
        }
        let bt = match (self.was, self.short[0], self.short[1]) {
            (_, true, _) | (true, _, true) => 2,
            (true, ..) => 3,
            (_, _, true) => 1,
            _ => 0,
        };
        self.seen += 1;
        if self.seen > 1 && self.done < self.frames {
            self.was = bt == 2;
            for c in 0..2 {
                let part = self.lines(c, bt);
                self.parts.push(part);
            }
            if self.parts.len() == 4 {
                self.fotogramma(out);
            }
        }
    }
    /// Le 576 righe del granulo di adesso, sovrapposto a quello di prima (il contrario di `State::hybrid`).
    fn lines(&self, c: usize, bt: u8) -> Part {
        let (st, g) = (&self.st, Gr { bt, r2: 576, ..Gr::default() });
        let mut x = [0f32; 576];
        // sopra i 20 kHz niente
        for s in 0..(20_000 * 64usize).div_ceil(RATES[self.h.sr] as usize).min(32) {
            let mut z = [0f32; 36];
            for (i, z) in z.iter_mut().enumerate() {
                let v = self.sb[c][i / 18][i % 18][s];
                *z = if s & i % 18 & 1 == 1 { -v } else { v };
            }
            let x = &mut x[s * 18..s * 18 + 18];
            if bt == 2 {
                for (k, x) in x.iter_mut().enumerate() {
                    let z = &z[6 + k / 6 * 6..];
                    *x = (0..12).map(|i| z[i] * st.win[2][i] * st.c12[i][k % 6]).sum::<f32>() / 3.0;
                }
            } else {
                z.iter_mut().zip(&st.win[bt as usize]).for_each(|(z, w)| *z *= w);
                for i in 0..9 {
                    let (a, b) = (z[i] - z[17 - i], z[18 + i] + z[35 - i]);
                    for (x, (p, q)) in x.iter_mut().zip(st.c36[i].iter().zip(&st.c36[18 + i])) {
                        *x += (a * p + b * q) / 9.0;
                    }
                }
            }
        }
        if bt == 2 {
            let (b, t) = (bands(&self.h, &g), x);
            let mut f = 0;
            for &(p, w) in b.at[..b.n].iter().step_by(3) {
                for i in 0..3 * w {
                    let (win, l) = (i / w, f + i % w);
                    x[p + i] = t[l / 6 * 18 + win * 6 + l % 6];
                }
                f += w;
            }
        } else {
            for s in 1..32 {
                for i in 0..8 {
                    let (a, b) = (x[18 * s - 1 - i], x[18 * s + i]);
                    x[18 * s - 1 - i] = a * st.cs[i] + b * st.ca[i];
                    x[18 * s + i] = b * st.cs[i] - a * st.ca[i];
                }
            }
        }
        Part { g, x, p: [0.0; 576], sf: [0; 39], q: [0; 576], base: 0, big: 0, quad: 0, bits: 0, reg: (0, 0) }
    }

    fn fotogramma(&mut self, out: &mut Vec<u8>) {
        let len = self.next_len();
        let mut parts = core::mem::take(&mut self.parts);
        // somma e differenza quando costano meno di sinistra e destra
        let cost = |a: f32, b: f32| lg(a * a + 1e-12) + lg(b * b + 1e-12);
        let save: f32 = parts
            .chunks(2)
            .flat_map(|p| p[0].x.iter().zip(&p[1].x))
            .map(|(&l, &r)| cost(l, r) - cost((l + r) * FRAC_1_SQRT_2, (l - r) * FRAC_1_SQRT_2))
            .sum();
        self.h.ext = if save > 0.0 { 2 } else { 0 };
        for p in parts.chunks_mut(2) {
            let b = bands(&self.h, &p[0].g);
            let mut n = [mira(&b, &p[0].x), mira(&b, &p[1].x)];
            if save > 0.0 {
                for i in 0..b.n {
                    n[0][i] = n[0][i].min(n[1][i]);
                }
                n[1] = n[0];
                for i in 0..576 {
                    let (l, r) = (p[0].x[i], p[1].x[i]);
                    (p[0].x[i], p[1].x[i]) = ((l + r) * FRAC_1_SQRT_2, (l - r) * FRAC_1_SQRT_2);
                }
            }
            p.iter_mut().zip(&n).for_each(|(p, n)| p.passi(&b, n));
        }
        // lo stesso rumore in più o in meno per tutti e quattro: il meno che ci sta
        let room = (len - 36) * 8;
        let (mut lo, mut hi) = (-160i32, 160i32);
        while lo < hi {
            let x = (lo + hi).div_euclid(2);
            if parts.iter_mut().map(|p| self.conta(p, x)).sum::<usize>() <= room {
                hi = x;
            } else {
                lo = x + 1;
            }
        }
        parts.iter_mut().for_each(|p| _ = self.conta(p, lo));
        let mut o = Out { b: core::mem::take(out), acc: 0, n: 0 };
        let end = o.b.len() + len;
        self.header().iter().for_each(|&x| o.put(x as u32, 8));
        o.put(0, 20);
        parts.iter().for_each(|p| p.side(&mut o));
        parts.iter().for_each(|p| self.scrivi(p, &mut o));
        o.put(0, 7);
        o.b.resize(end, 0);
        *out = o.b;
        self.done += 1;
        parts.clear();
        self.parts = parts;
    }

    /// Quantizza col guadagno di partenza più `x` e conta i bit; un pezzo da solo non può passarne 4095.
    fn conta(&self, p: &mut Part, x: i32) -> usize {
        let b = bands(&self.h, &p.g);
        p.g.gain = (210 + p.base + x).clamp(0, 255);
        loop {
            let mut max = 0f32;
            for (i, &(at, w)) in b.at[..b.n].iter().enumerate() {
                let e = p.g.gain - 210 - ((p.sf[i] as i32) << (1 + p.g.sfs));
                let f = m::exp(e as f32 * (-3.0 / 16.0 * core::f32::consts::LN_2));
                for (q, p) in p.q[at..at + w].iter_mut().zip(&p.p[at..at + w]) {
                    let v = p * f + 0.4054;
                    max = max.max(v);
                    *q = v as u16;
                }
            }
            if max < 8191.0 {
                p.bits = self.bit(p);
                if p.bits <= 4095 {
                    return p.bits;
                }
            }
            p.g.gain += 1;
        }
    }

    /// Sceglie regioni e tabelle, e quanti bit fanno in tutto.
    fn bit(&self, p: &mut Part) -> usize {
        let last = |v: u16| p.q.iter().rposition(|&q| q > v).map_or(0, |i| i + 1);
        p.big = last(1).next_multiple_of(2);
        p.quad = p.big + (last(0).max(p.big) - p.big).next_multiple_of(4);
        // le quadruple partono da un numero pari e possono sporgere di due righe
        if p.quad > 576 {
            (p.big, p.quad) = (p.big + 2, p.quad - 2);
        }
        if p.g.bt == 0 {
            let (mut n, mut at) = (0, 0);
            while at < p.big {
                at += BAND_L[self.h.sr][n] as usize;
                n += 1;
            }
            p.reg = ((n / 3).clamp(1, 16), (n / 3).clamp(1, 8));
            let to = |n: usize| BAND_L[self.h.sr][..n].iter().map(|&w| w as usize).sum::<usize>();
            (p.g.r1, p.g.r2) = (to(p.reg.0), to(p.reg.0 + p.reg.1));
        } else {
            p.g.r1 = 36;
        }
        let mut bits = 0;
        for r in 0..3 {
            let (a, b) = p.region(r);
            let (t, n) = self.tabella(&p.q[a..b]);
            p.g.tbl[r] = t;
            bits += n;
        }
        let (mut a, mut b) = (0, 0);
        for q in p.q[p.big..p.quad].chunks_exact(4) {
            a += self.codes[0][quad(q)].1 as usize;
            b += 4;
            bits += q.iter().filter(|&&q| q > 0).count();
        }
        p.g.c1 = b < a;
        let (na, nb) = if p.g.bt == 2 { (18, 18) } else { (11, 10) };
        bits + a.min(b) + na * SLEN[0][p.g.sfc] as usize + nb * SLEN[1][p.g.sfc] as usize
    }

    /// La tabella più corta per queste coppie, e i suoi bit.
    fn tabella(&self, q: &[u16]) -> (usize, usize) {
        let max = q.iter().copied().max().unwrap_or(0);
        let one = |t: usize, linbits: u32| {
            let code = &self.codes[if t < 16 { HTAB[t] } else { 14 + (t >= 24) as usize }];
            let mut n = 0;
            for q in q.chunks_exact(2) {
                let (a, b) = (q[0].min(15), q[1].min(15));
                n += code[(a << 4 | b) as usize].1 as usize + (a > 0) as usize + (b > 0) as usize;
                n += ((a == 15) as u32 + (b == 15) as u32) as usize * linbits as usize;
            }
            (t, n)
        };
        match max {
            0 => (0, 0),
            1..=15 => TABS[max as usize].iter().map(|&t| one(t, 0)).min_by_key(|x| x.1).unwrap(),
            _ => {
                let first = |a: usize| (a..a + 8).find(|t| (max as u32 - 15) < 1 << LINBITS[t - 16]).unwrap();
                [first(16), first(24)].map(|t| one(t, LINBITS[t - 16])).into_iter().min_by_key(|x| x.1).unwrap()
            }
        }
    }

    /// Fattori di scala e valori, nell'ordine in cui `State::huffman` li legge.
    fn scrivi(&self, p: &Part, o: &mut Out) {
        let (a, n) = if p.g.bt == 2 { (18, 36) } else { (11, 21) };
        for (i, &s) in p.sf[..n].iter().enumerate() {
            o.put(s as u32, SLEN[(i >= a) as usize][p.g.sfc]);
        }
        for r in 0..3 {
            let (t, (a, b)) = (p.g.tbl[r], p.region(r));
            if t == 0 {
                continue;
            }
            let (code, lb) = if t < 16 { (HTAB[t], 0) } else { (14 + (t >= 24) as usize, LINBITS[t - 16]) };
            for i in (a..b).step_by(2) {
                let (c, l) = self.codes[code][(p.q[i].min(15) << 4 | p.q[i + 1].min(15)) as usize];
                o.put(c as u32, l as u32);
                for i in [i, i + 1] {
                    if p.q[i] >= 15 && lb > 0 {
                        o.put(p.q[i] as u32 - 15, lb);
                    }
                    p.segno(i, o);
                }
            }
        }
        for i in (p.big..p.quad).step_by(4) {
            let v = quad(&p.q[i..i + 4]);
            let (c, l) = if p.g.c1 { (15 - v as u16, 4) } else { self.codes[0][v] };
            o.put(c as u32, l as u32);
            (i..i + 4).for_each(|i| p.segno(i, o));
        }
    }
}

impl Part {
    /// Dai rumori cercati banda per banda ai fattori di scala: un passo A fa un rumore di circa 4/27·A^1,5·√|x|.
    fn passi(&mut self, b: &Bands, noise: &[f32; 39]) {
        for (p, x) in self.p.iter_mut().zip(&self.x) {
            *p = m::sqrt(x.abs() * m::sqrt(x.abs()));
        }
        // l'ultima banda non ha un fattore suo
        let (n, a) = if self.g.bt == 2 { (36, 18) } else { (21, 11) };
        let mut want = [f32::MAX; 39];
        for (i, &(at, w)) in b.at[..n].iter().enumerate() {
            let r = self.x[at..at + w].iter().map(|x| m::sqrt(x.abs())).sum::<f32>() / w as f32;
            if r > 1e-5 {
                want[i] = 8.0 / 3.0 * lg(noise[i] * 6.75 / r);
            }
        }
        let top = want[..n].iter().copied().filter(|&w| w < f32::MAX).fold(f32::MIN, f32::max);
        if top == f32::MIN {
            return;
        }
        // fin dove arrivano i fattori: 15 passi in basso e 7 in alto, da 1,5 o da 3 dB
        let reach = |unit: f32| {
            let hi = want[..a].iter().fold(f32::MAX, |m, w| m.min(w + 15.0 * unit));
            top.min(want[a..n].iter().fold(hi, |m, w| m.min(w + 7.0 * unit)))
        };
        self.g.sfs = (reach(2.0) < top - 2.0) as u32;
        let unit = (2 << self.g.sfs) as f32;
        let base = reach(unit);
        self.base = m::floor(base + 0.5) as i32;
        let mut max = [0; 2];
        for i in 0..n {
            let lim = if i < a { 15.0 } else { 7.0 };
            self.sf[i] = if want[i] < f32::MAX { ((base - want[i]) / unit + 0.5).clamp(0.0, lim) as u8 } else { 0 };
            max[(i >= a) as usize] = max[(i >= a) as usize].max(self.sf[i] as u32);
        }
        let fits = |&s: &usize| max[0] < 1 << SLEN[0][s] && max[1] < 1 << SLEN[1][s];
        self.g.sfc = (0..16).filter(fits).min_by_key(|&s| SLEN[0][s] * 11 + SLEN[1][s] * 10).unwrap();
    }

    fn region(&self, r: usize) -> (usize, usize) {
        let at = [0, self.g.r1, self.g.r2, 576];
        (at[r].min(self.big), at[r + 1].min(self.big))
    }

    fn segno(&self, i: usize, o: &mut Out) {
        if self.q[i] > 0 {
            o.put((self.x[i] < 0.0) as u32, 1);
        }
    }

    /// I 59 bit che descrivono il pezzo.
    fn side(&self, o: &mut Out) {
        let g = &self.g;
        o.put(self.bits as u32, 12);
        o.put(self.big as u32 / 2, 9);
        o.put(g.gain as u32, 8);
        o.put(g.sfc as u32, 4);
        o.put((g.bt > 0) as u32, 1);
        if g.bt > 0 {
            o.put((g.bt as u32) << 1, 3);
            o.put((g.tbl[0] << 5 | g.tbl[1]) as u32, 10);
            o.put(0, 9);
        } else {
            g.tbl.iter().for_each(|&t| o.put(t as u32, 5));
            o.put(self.reg.0 as u32 - 1, 4);
            o.put(self.reg.1 as u32 - 1, 3);
        }
        o.put(g.sfs << 1 | g.c1 as u32, 3);
    }
}

fn quad(q: &[u16]) -> usize {
    q.iter().fold(0, |a, &q| a << 1 | q as usize)
}

/// Logaritmo in base 2 alla buona (errore sotto 0,09): serve a confrontare.
fn lg(x: f32) -> f32 {
    x.to_bits() as f32 / (1 << 23) as f32 - 126.96
}

/// Un passo del banco di analisi: 32 campioni nuovi in fondo a `x[..512]` → 32 sottobande (`State::synth` al contrario).
fn analysis(st: &State, x: &[f32]) -> [f32; 32] {
    let mut y = [0f32; 64];
    for (j, y) in y.iter_mut().enumerate() {
        *y = (0..8).map(|i| st.d[j + 64 * i] * x[511 - j - 64 * i]).sum::<f32>() / 32.0;
    }
    let a = |j: usize| match j {
        0 => y[16],
        1..=16 => y[16 + j] + y[16 - j],
        _ => y[16 + j] - y[80 - j],
    };
    let mut o = [0f32; 32];
    let (mut even, mut odd) = ([0f32; 16], [0f32; 16]);
    for j in 0..32 {
        let v = if j & 1 == 0 { &mut even } else { &mut odd };
        let a = a(j);
        v.iter_mut().zip(&st.dct[j]).for_each(|(v, c)| *v += a * c);
    }
    for i in 0..16 {
        (o[i], o[31 - i]) = (even[i] + odd[i], even[i] - odd[i]);
    }
    o
}

/// Quanto rumore sopporta ogni banda: segue il suo volume e quello delle bande vicine, che lo coprono.
fn mira(b: &Bands, x: &[f32; 576]) -> [f32; 39] {
    let mut e = [0f32; 39];
    for (e, &(at, w)) in e.iter_mut().zip(&b.at[..b.n]) {
        *e = x[at..at + w].iter().map(|x| x * x).sum::<f32>() / w as f32 + 1e-14;
    }
    let step = if b.long == 0 { 3 } else { 1 };
    for i in step..b.n {
        e[i] = e[i].max(e[i - step] * 0.04);
    }
    for i in (0..b.n - step).rev() {
        e[i] = e[i].max(e[i + step] * 0.004);
    }
    e.map(|e| m::pow(e, 0.6))
}

/// Etichetta ID3v2.3 da mettere in testa al file: titolo, autore e copertina.
pub fn id3(title: &str, artist: &str, cover: Option<(&str, &[u8])>) -> Vec<u8> {
    let mut o = b"ID3\x03\0\0\0\0\0\0".to_vec();
    let mut frame = |id: &[u8], body: &[&[u8]]| {
        o.extend(id);
        o.extend((body.iter().map(|b| b.len()).sum::<usize>() as u32).to_be_bytes());
        o.extend([0; 2]);
        body.iter().for_each(|b| o.extend(*b));
    };
    for (id, t) in [(b"TIT2", title), (b"TPE1", artist)] {
        if !t.is_empty() {
            let t: Vec<u8> = t.encode_utf16().flat_map(u16::to_le_bytes).collect();
            frame(id, &[b"\x01\xFF\xFE", &t]);
        }
    }
    if let Some((mime, b)) = cover {
        frame(b"APIC", &[b"\0", mime.as_bytes(), b"\0\x03\0", b]);
    }
    let n = o.len() - 10;
    (0..4).for_each(|i| o[6 + i] = (n >> (21 - 7 * i) & 127) as u8);
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Scrive e rilegge: stessa lunghezza, byte previsti, e il rapporto fra segnale ed errore in dB.
    fn giro(rate: u32, n: usize, f: impl Fn(usize) -> [f32; 2]) -> f32 {
        let pcm: Vec<f32> = (0..n).flat_map(f).collect();
        let mut e = Mp3Encoder::new(rate, 320, n as u64).unwrap();
        let mut o = id3("Però", "Io", Some(("image/png", b"x")));
        let len = o.len() as u64 + e.len();
        o.extend(e.head());
        pcm.chunks(1000).for_each(|c| e.push(c, &mut o));
        e.finish(&mut o);
        assert_eq!(o.len() as u64, len);
        let t = tags(&o);
        assert_eq!((&*t.title, &*t.artist), ("Però", "Io"));
        let p = decode(&o).unwrap();
        assert_eq!((p.rate, p.data.len()), (rate, 2 * n));
        // Dal solo inizio si sa già quanto dura.
        let testa = &o[..o.len().min(3000)];
        assert_eq!(crate::audio::meta_testa(testa, o.len() as u64).unwrap().frames, n as u64);
        let err = pcm.iter().zip(&p.data).map(|(a, &b)| (a - b as f32 / 32768.0).powi(2)).sum::<f32>();
        10.0 * (pcm.iter().map(|x| x * x).sum::<f32>() / err.max(1e-20)).log10()
    }

    #[test]
    fn quello_che_scrive_si_rilegge() {
        for rate in [44_100, 48_000] {
            // un accordo, con un colpo secco ogni decimo di secondo solo a destra
            let r = rate as usize;
            let db = giro(rate, r + 123, |i| {
                let s = [220.0, 554.4, 3_000.0].iter().map(|f| m::sin(2.0 * PI * f * i as f32 / rate as f32)).sum::<f32>();
                let k = i % (r / 10);
                [s * 0.2, s * 0.1 + if k < 300 { m::sin(0.004 * (k * k) as f32) * (300 - k) as f32 / 600.0 } else { 0.0 }]
            });
            assert!(db > 25.0, "{rate}: {db}");
        }
        // casi storti: niente, silenzio, un campione, il massimo a ogni campione
        giro(48_000, 0, |_| [0.0; 2]);
        giro(48_000, 5_000, |_| [0.0; 2]);
        giro(44_100, 1, |_| [1.0; 2]);
        assert!(giro(48_000, 9_000, |i| [if i * i % 7 < 3 { 1.0 } else { -1.0 }, 1.0]) > 8.0);
        assert!(Mp3Encoder::new(22_050, 320, 1).is_err() && Mp3Encoder::new(48_000, 300, 1).is_err());
    }
}
