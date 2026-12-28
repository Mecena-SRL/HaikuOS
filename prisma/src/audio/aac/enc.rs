//! Codificatore AAC Low Complexity: blocchi lunghi, e corti dove arriva un colpo secco; finestra a seno, M/S, soglie
//! di mascheramento semplici, un serbatoio di bit. Dopo `new` non prende memoria, e un blocco si può fare a pezzetti
//! (`push`, poi `step` finché non è pronto): così sta nel giro del motore audio, per le cuffie Bluetooth.
//! Le tabelle sono quelle del decodificatore.
use super::{BANDS, BOOKS, LEN, LONG, ORDER, RATES, SFB, SHORT};
use crate::audio::vorbis::Mdct;
use crate::container::{Codec, Packet, Track};
use crate::image::ops::m;
use crate::{Error, Result};
use alloc::{vec, vec::Vec};
use core::f32::consts::{LN_2, PI};

/// Righe di un blocco corto.
const Q: usize = LEN / 8;
/// Quanto si guarda avanti: un colpo va saputo un blocco prima.
const AHEAD: usize = LEN / 2;
/// Quanti campioni escono prima del suono: il primo blocco comincia qui sotto lo zero.
pub const DELAY: usize = LEN + AHEAD;
/// Il meno e il più di rumore, rispetto a quello che non si sente, in passi da 1,5 dB.
const LOUD: (f32, f32) = (-24.0, 120.0);
/// Quanti blocchi di bit si possono tenere da parte.
const RESERVE: f32 = 4.0;

/// Bit in fila, dal più alto.
#[derive(Default)]
struct Bits {
    v: Vec<u8>,
    acc: u64,
    n: u32,
}

impl Bits {
    fn put(&mut self, len: u32, x: u32) {
        self.acc = self.acc << len | (x as u64 & ((1u64 << len) - 1));
        self.n += len;
        while self.n >= 8 {
            self.n -= 8;
            self.v.push((self.acc >> self.n) as u8);
        }
    }
}

/// Valore più grande e forma di ogni libro: (righe per simbolo, base, scarto, massimo).
const SHAPE: [(usize, i32, i32, i32); 11] = [(4, 3, 1, 1), (4, 3, 1, 1), (4, 3, 0, 2), (4, 3, 0, 2), (2, 9, 4, 4), (2, 9, 4, 4), (2, 8, 0, 7), (2, 8, 0, 7), (2, 13, 0, 12), (2, 13, 0, 12), (2, 17, 0, 8191)];

struct Chan {
    /// I campioni dei due blocchi della finestra, e quelli in anticipo.
    past: Vec<f32>,
    /// Chi cerca i colpi: il filtro (ingresso e uscita di prima), e quanta energia c'era.
    high: (f32, f32),
    calm: f32,
    /// Le righe nell'ordine in cui si scrivono, la loro grandezza alla 3/4, e quantizzate.
    x: Vec<f32>,
    p: Vec<f32>,
    q: Vec<i32>,
    /// Per banda: il rumore permesso; il fattore di scala che lo dà, e il più piccolo che si può scrivere; e da
    /// quanto rumore in più tace.
    mask: [f32; SFB],
    base: [f32; SFB],
    least: [i32; SFB],
    gone: [f32; SFB],
    book: [u8; SFB],
    sf: [i32; SFB],
}

/// Uno o due canali insieme.
struct Element {
    id: u32,
    tag: u32,
    from: usize,
    n: usize,
    /// Il tipo di blocco: lungo, prima di un colpo, corti, dopo un colpo.
    seq: u32,
    /// In quale ottavo del blocco dopo c'è un colpo.
    next: Option<usize>,
    /// Finestre per gruppo, bande per gruppo, inizio di ogni banda.
    groups: [usize; 3],
    per: usize,
    edges: [usize; SFB + 1],
    /// Bande scritte come somma e differenza.
    ms: [bool; SFB],
}

impl Element {
    fn groups(&self) -> impl Iterator<Item = usize> + '_ {
        self.groups.iter().copied().filter(|g| *g > 0)
    }
    /// Quante bande in tutto.
    fn len(&self) -> usize {
        self.groups().count() * self.per
    }
}

/// A che punto è un blocco.
#[derive(PartialEq)]
enum Stage {
    Ready,
    Lines,
    Search,
    Write,
}

pub struct AacEncoder {
    rate: u32,
    channels: usize,
    sfi: usize,
    chans: Vec<Chan>,
    elements: Vec<Element>,
    /// Blocchi lunghi e corti: larghezza delle bande che si scrivono, energia che non si sente, quanto un suono copre
    /// (la parte che dipende solo dalla frequenza), trasformata e metà crescente della finestra.
    bands: [Vec<Band>; 2],
    mdct: [Mdct; 2],
    win: [Vec<f32>; 2],
    /// Per ogni libro, (codice, lunghezza) di ogni simbolo; l'ultimo è quello dei fattori di scala.
    codes: Vec<Vec<(u32, u32)>>,
    /// 2^(-3/16 (n - 100)).
    gain: Vec<f32>,
    tmp: (Vec<f32>, Vec<(f32, f32)>),
    /// Bit per blocco voluti, quelli risparmiati, e il massimo; e il rumore dei blocchi di prima, in media.
    budget: f32,
    saved: f32,
    most: f32,
    usual: f32,
    /// La ricerca: quanto rumore si prova, da quanto in su, fra quali, di quanto si salta, e quanti bit ci sono.
    stage: Stage,
    loud: f32,
    floor: f32,
    lo: Option<f32>,
    hi: Option<f32>,
    jump: f32,
    want: f32,
    out: Bits,
    count: i64,
}

#[derive(Clone, Copy)]
struct Band {
    w: usize,
    quiet: f32,
    ratio: f32,
}

fn lg(x: f32) -> f32 {
    m::ln(x) / LN_2
}
fn exp2(x: f32) -> f32 {
    m::exp(x * LN_2)
}

impl AacEncoder {
    /// Fino a 5.1 (canali nell'ordine di WAV); `kbps` in tutto.
    pub fn new(rate: u32, channels: u16, kbps: u32) -> Result<AacEncoder> {
        let sfi = RATES.iter().position(|&r| r == rate).ok_or(Error::Unsupported)?;
        // tipo, numero, canali
        let kinds: &[(u32, u32, usize)] = match channels {
            1 => &[(0, 0, 1)],
            2 => &[(1, 0, 2)],
            6 => &[(0, 0, 1), (1, 0, 2), (1, 1, 2), (3, 0, 1)],
            _ => return Err(Error::Unsupported),
        };
        let mut from = 0;
        let elements = kinds
            .iter()
            .map(|&(id, tag, n)| {
                from += n;
                Element { id, tag, from: from - n, n, seq: 0, next: None, groups: [1, 0, 0], per: 0, edges: [0; SFB + 1], ms: [false; SFB] }
            })
            .collect();
        let channels = channels as usize;
        let per = (kbps * 1000 / channels as u32).clamp(8000, 6 * rate);
        // a pochi bit meglio tagliare gli acuti che sporcare tutto
        let top = match per {
            0..24_000 => 7_000,
            24_000..48_000 => 12_000,
            48_000..80_000 => 16_000,
            80_000..128_000 => 19_000,
            _ => 22_000,
        };
        let bands = [(LONG[BANDS[sfi].0], LEN), (SHORT[BANDS[sfi].1], Q)].map(|(table, len)| {
            let hz = |line: usize| line as f32 * rate as f32 / 2.0 / len as f32;
            let mut at = 0;
            let mut v = Vec::new();
            for w in table.iter().map(|&w| w as usize) {
                if hz(at) >= top as f32 {
                    break;
                }
                // soglia di udibilità (Terhardt): il più forte possibile è a 108 dB, e lì una nota vale 1300 per campione
                let f = hz(2 * at + w).max(100.0) / 2000.0;
                let db = 3.64 * m::pow(f, -0.8) - 6.5 * m::exp(-0.6 * (f - 3.3) * (f - 3.3)) + 0.001 * f * f * f * f;
                let full = 1300.0 * 32768.0;
                let quiet = full * full * m::pow(10.0, (db.min(70.0) - 108.0) / 10.0) * m::pow(len as f32 / LEN as f32, 2.0) / w as f32;
                // sotto i 4 kHz l'orecchio distingue di più
                let ratio = m::pow(10.0, -(9.0 + 6.0 * (1.0 - hz(at) / 4000.0).max(0.0)) / 10.0);
                v.push(Band { w, quiet, ratio });
                at += w;
            }
            v
        });
        let codes = BOOKS
            .iter()
            .map(|&(count, syms)| {
                let mut out = vec![(0, 0); syms.len()];
                let mut code = 0u64;
                let lens = (1u32..).zip(count).flat_map(|(l, &n)| core::iter::repeat_n(l, n as usize));
                for (l, &s) in lens.zip(syms) {
                    out[s as usize] = ((code >> (32 - l)) as u32, l);
                    code += 1 << (32 - l);
                }
                out
            })
            .collect();
        let chan = || Chan {
            past: vec![0.0; 2 * LEN + AHEAD],
            high: (0.0, 0.0),
            calm: 0.0,
            x: vec![0.0; LEN],
            p: vec![0.0; LEN],
            q: vec![0; LEN],
            mask: [0.0; SFB],
            base: [0.0; SFB],
            least: [0; SFB],
            gone: [0.0; SFB],
            book: [0; SFB],
            sf: [0; SFB],
        };
        let most = (6144 * channels) as f32;
        Ok(AacEncoder {
            rate,
            channels,
            sfi,
            chans: (0..channels).map(|_| chan()).collect(),
            elements,
            bands,
            mdct: [2 * LEN, 2 * Q].map(Mdct::new),
            win: [LEN, Q].map(|n| (0..n).map(|i| m::sin(PI * (i as f32 + 0.5) / (2 * n) as f32)).collect()),
            codes,
            gain: (0..256).map(|n| exp2(-3.0 / 16.0 * (n - 100) as f32)).collect(),
            tmp: (vec![0.0; 3 * LEN], vec![(0.0, 0.0); LEN / 2]),
            budget: (per * channels as u32) as f32 * LEN as f32 / rate as f32,
            saved: 0.0,
            most,
            stage: Stage::Ready,
            usual: LOUD.0,
            loud: 0.0,
            floor: 0.0,
            lo: None,
            hi: None,
            jump: 0.0,
            want: 0.0,
            // un tentativo può passare il massimo: al più 8191 per riga
            out: Bits { v: Vec::with_capacity(LEN * channels * 4), ..Default::default() },
            count: 0,
        })
    }

    /// Nessun blocco più lungo di così, in byte.
    pub fn at_most(&mut self, bytes: usize) {
        self.most = self.most.min(bytes as f32 * 8.0);
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// La traccia per il contenitore, con l'AudioSpecificConfig. La scala del tempo è la frequenza.
    pub fn track(&self) -> Track {
        let config = if self.channels == 6 { 6 } else { self.channels };
        let asc = (2u16 << 11 | (self.sfi as u16) << 7 | (config as u16) << 3).to_be_bytes();
        Track { id: 2, codec: Codec::Aac, rate: self.rate, channels: self.channels as u16, bits: 16, timescale: self.rate, codec_private: asc.to_vec(), ..Default::default() }
    }

    /// Un blocco di fino a 1024 campioni per canale (Q31 interlacciati); ciò che manca è silenzio. Il suono esce con
    /// `DELAY` campioni di ritardo: a fine filmato si finisce con `finish`.
    pub fn encode(&mut self, pcm: &[i32]) -> Packet {
        self.push(pcm);
        while !self.step() {}
        let pts = self.count * LEN as i64 - DELAY as i64;
        self.count += 1;
        Packet { track: 2, pts, dts: pts, key: true, data: self.data().to_vec() }
    }

    /// Gli ultimi blocchi, dopo `samples` campioni in tutto: ciò che è ancora dentro.
    pub fn finish(&mut self, samples: usize) -> Vec<Packet> {
        let all = (samples + DELAY).div_ceil(LEN) as i64;
        (self.count..all).map(|_| self.encode(&[])).collect()
    }

    /// Un blocco nuovo da fare, coi campioni come in `encode`.
    pub fn push(&mut self, pcm: &[i32]) {
        let (ch, stage) = (self.channels, Stage::Lines);
        self.stage = stage;
        for (k, c) in self.chans.iter_mut().enumerate() {
            let from = ORDER[ch].iter().position(|&x| x == k).unwrap_or(k);
            c.past.copy_within(LEN.., 0);
            c.past[LEN + AHEAD..].iter_mut().enumerate().for_each(|(i, v)| *v = pcm.get(i * ch + from).map_or(0.0, |&v| v as f32 / 65536.0));
        }
        for e in &mut self.elements {
            // il canale dei bassi non ha blocchi corti
            let hit = if e.id == 3 { None } else { self.chans[e.from..][..e.n].iter_mut().filter_map(Chan::hit).min() };
            let now = core::mem::replace(&mut e.next, hit);
            e.seq = match (e.seq, now, hit) {
                (_, Some(_), _) | (2, _, Some(_)) => 2,
                (_, _, Some(_)) => 1,
                (2, ..) => 3,
                _ => 0,
            };
            // la finestra che arriva al colpo sta da sola: il rumore che copre lui, prima si sentirebbe
            e.groups = match now.map(|i| i.max(1)) {
                _ if e.seq != 2 => [1, 0, 0],
                Some(i) => [i - 1, 1, 8 - i],
                None => [8, 0, 0],
            };
            let short = (e.seq == 2) as usize;
            e.per = self.bands[short].len();
            let (mut n, mut at) = (0, 0);
            for g in e.groups.into_iter().filter(|g| *g > 0) {
                for b in &self.bands[short] {
                    e.edges[n] = at;
                    n += 1;
                    at += b.w * g;
                }
                e.edges[n] = at;
            }
        }
    }

    /// Un pezzetto di lavoro (pochi centesimi di millisecondo). Vero quando il blocco è pronto, in `data`.
    pub fn step(&mut self) -> bool {
        match self.stage {
            Stage::Ready => return true,
            Stage::Lines => {
                (0..self.elements.len()).for_each(|e| self.lines(e));
                // Un blocco facile non viene meglio degli altri: risparmia, e un colpo trova di che spendere.
                let kept = self.saved / self.budget;
                self.floor = (self.usual + 2.0 - 8.0 * kept / RESERVE).max(LOUD.0);
                self.want = (self.budget * (1.0 + kept * 0.6).max(0.5)).min(self.most);
                self.loud = self.usual.max(self.floor);
                (self.lo, self.hi, self.jump, self.stage) = (None, None, 2.0, Stage::Search);
            }
            Stage::Search => {
                let bits = self.quantize() as f32;
                let fits = bits <= self.want || self.loud >= LOUD.1;
                *if fits { &mut self.hi } else { &mut self.lo } = Some(self.loud);
                self.loud = match (self.lo, self.hi) {
                    // quasi pieno, o non serve meno rumore di così
                    (_, Some(hi)) if fits && (bits > self.want * 0.98 || hi <= self.floor) => return self.found(true),
                    (Some(lo), Some(hi)) if hi - lo < 0.4 => {
                        self.loud = hi;
                        return self.found(fits);
                    }
                    (Some(lo), Some(hi)) => (lo + hi) / 2.0,
                    (Some(lo), None) => (lo + self.jump).min(LOUD.1),
                    (_, Some(hi)) => (hi - self.jump).max(self.floor),
                    _ => 0.0,
                };
                self.jump *= 2.0;
            }
            Stage::Write => {
                self.write();
                while self.bits() as f32 > self.most && self.loud < LOUD.1 {
                    self.loud += 1.0;
                    self.quantize();
                    self.write();
                }
                self.usual += 0.1 * (self.loud - self.usual);
                self.saved = (self.saved + self.budget - self.bits() as f32).clamp(-self.budget * RESERVE, self.budget * RESERVE);
                self.stage = Stage::Ready;
                return true;
            }
        }
        false
    }

    /// Trovato quanto rumore: se le righe non sono quelle di quel tentativo, si rifanno.
    fn found(&mut self, done: bool) -> bool {
        if !done {
            self.quantize();
        }
        self.stage = Stage::Write;
        false
    }

    /// L'ultimo blocco finito.
    pub fn data(&self) -> &[u8] {
        &self.out.v
    }

    fn bits(&self) -> usize {
        self.out.v.len() * 8
    }

    /// Le righe di un elemento, il rumore permesso, e somma o differenza.
    fn lines(&mut self, e: usize) {
        let e = &mut self.elements[e];
        let short = (e.seq == 2) as usize;
        let (z, tmp) = &mut self.tmp;
        let (z, rows) = z.split_at_mut(2 * LEN);
        let (win, mdct, bands) = (&self.win[short], &self.mdct[short], &self.bands[short]);
        for c in &mut self.chans[e.from..][..e.n] {
            c.x.fill(0.0);
            if short == 1 {
                for w in 0..8 {
                    let from = &c.past[(LEN - Q) / 2 + w * Q..][..2 * Q];
                    for i in 0..Q {
                        z[i] = 2.0 * from[i] * win[i];
                        z[2 * Q - 1 - i] = 2.0 * from[2 * Q - 1 - i] * win[i];
                    }
                    mdct.forward(&z[..2 * Q], &mut tmp[..Q / 2], &mut rows[w * Q..][..Q]);
                }
                // gruppo per gruppo, banda per banda, finestra per finestra
                let (mut to, mut w0) = (0, 0);
                for g in e.groups() {
                    let mut at = 0;
                    for b in bands {
                        for w in w0..w0 + g {
                            c.x[to..to + b.w].copy_from_slice(&rows[w * Q + at..][..b.w]);
                            to += b.w;
                        }
                        at += b.w;
                    }
                    w0 += g;
                }
            } else {
                // un lato scende (o sale) in fretta, se di là ci sono i blocchi corti
                let flat = (LEN - Q) / 2;
                let edge = |quick: bool, i: usize| match i {
                    _ if !quick => win[i],
                    _ if i < flat => 0.0,
                    _ if i < flat + Q => self.win[1][i - flat],
                    _ => 1.0,
                };
                for i in 0..LEN {
                    z[i] = 2.0 * c.past[i] * edge(e.seq == 3, i);
                    z[2 * LEN - 1 - i] = 2.0 * c.past[2 * LEN - 1 - i] * edge(e.seq == 1, i);
                }
                mdct.forward(z, tmp, &mut c.x);
                if e.id == 3 {
                    // al canale dei bassi bastano le prime righe
                    c.x[24..].fill(0.0);
                }
            }
            c.masks(e, bands, short == 0);
        }
        if let [l, r] = &mut self.chans[e.from..][..e.n] {
            for (k, w) in e.edges[..=e.len()].windows(2).enumerate() {
                let (a, b) = (&mut l.x[w[0]..w[1]], &mut r.x[w[0]..w[1]]);
                // somma e differenza quando costano meno di sinistra e destra
                let (mut lr, mut ms) = (0.0, 0.0);
                for (a, b) in a.iter().zip(b.iter()) {
                    lr += m::sqrt(a.abs()) + m::sqrt(b.abs());
                    ms += m::sqrt((a + b).abs() * 0.5) + m::sqrt((a - b).abs() * 0.5);
                }
                e.ms[k] = ms < 0.9 * lr;
                if e.ms[k] {
                    a.iter_mut().zip(b).for_each(|(a, b)| (*a, *b) = ((*a + *b) * 0.5, (*a - *b) * 0.5));
                    let t = l.mask[k].min(r.mask[k]) * 0.5;
                    (l.mask[k], r.mask[k]) = (t, t);
                }
            }
        }
        self.chans[e.from..][..e.n].iter_mut().for_each(|c| c.ready(e));
    }

    /// Quantizza tutto col rumore di adesso, e dice quanti bit costa.
    fn quantize(&mut self) -> u32 {
        let mut bits = 3;
        for e in &self.elements {
            bits += 24 + if e.n == 2 { e.len() as u32 } else { 0 };
            for c in &mut self.chans[e.from..][..e.n] {
                c.quantize(e, self.loud, &self.gain);
                bits += 11 + books(&self.codes, c, e);
            }
        }
        bits
    }

    fn write(&mut self) {
        let AacEncoder { out: o, elements, chans, codes, .. } = self;
        o.v.clear();
        for e in elements {
            let info = |o: &mut Bits| {
                o.put(1, 0);
                o.put(2, e.seq);
                o.put(1, 0); // finestra a seno
                if e.seq == 2 {
                    o.put(4, e.per as u32);
                    // un 1 per ogni finestra che sta con quella di prima
                    let mut same = 0;
                    e.groups().for_each(|g| same = (same << g) | ((1 << (g - 1)) - 1));
                    o.put(7, same);
                } else {
                    o.put(6, e.per as u32);
                    o.put(1, 0);
                }
            };
            o.put(3, e.id);
            o.put(4, e.tag);
            if e.n == 2 {
                o.put(1, 1); // finestra in comune
                info(o);
                let used = &e.ms[..e.len()];
                let some = used.contains(&true);
                o.put(2, some as u32);
                if some {
                    used.iter().for_each(|&u| o.put(1, u as u32));
                }
            }
            for c in &chans[e.from..][..e.n] {
                c.write(o, e, codes, if e.n == 1 { Some(&info) } else { None });
            }
        }
        o.put(3, 7);
        o.put((8 - o.n) % 8, 0);
    }
}

impl Chan {
    /// Un colpo negli ultimi campioni arrivati (che sono il centro del blocco dopo): in che ottavo.
    fn hit(&mut self) -> Option<usize> {
        let mut hit = None;
        for (i, w) in self.past[LEN + AHEAD..].chunks(Q).enumerate() {
            let mut e = 0.0;
            for &x in w {
                // via i bassi, che salgono piano
                let y = 0.7548 * (x - self.high.0) + 0.5095 * self.high.1;
                self.high = (x, y);
                e += y * y;
            }
            if e > 5.0 * self.calm && e > 1e6 && hit.is_none() {
                hit = Some(i);
            }
            self.calm = 0.7 * self.calm + 0.3 * e;
        }
        hit
    }

    /// Rumore che si può aggiungere a ogni banda senza sentirlo: una frazione dell'energia, sua e delle vicine.
    /// Una riga che spicca (una nota) copre meno del fruscio.
    fn masks(&mut self, e: &Element, bands: &[Band], long: bool) {
        for g in 0..e.groups().count() {
            let edges = &e.edges[g * e.per..][..=e.per];
            let t = &mut self.mask[g * e.per..][..e.per];
            let mut ratio = [0f32; SFB];
            let mut all = 0.0;
            for (k, w) in edges.windows(2).enumerate() {
                let n = (w[1] - w[0]) as f32;
                let (sum, peak) = self.x[w[0]..w[1]].iter().fold((0f32, 0f32), |(s, p), v| (s + v * v, p.max(v * v)));
                let mean = sum / n;
                let tonal = if long { ((peak / mean.max(1e-9) - 2.0) / n * 3.0).clamp(0.0, 1.0) } else { 0.0 };
                ratio[k] = bands[k].ratio * m::pow(10.0, -1.0 * tonal);
                t[k] = mean;
                all += sum;
            }
            // una banda forte copre quelle sopra (-12 dB a banda) più di quelle sotto (-20 dB)
            for k in 1..t.len() {
                t[k] = t[k].max(t[k - 1] * 0.063);
            }
            for k in (0..t.len().saturating_sub(1)).rev() {
                t[k] = t[k].max(t[k + 1] * 0.01);
            }
            // il rumore permesso cresce un po' meno dell'energia: le bande deboli non restano vuote
            let avg = (all / (edges[e.per] - edges[0]) as f32).max(1e-9);
            for (k, t) in t.iter_mut().enumerate() {
                *t = (m::pow(t.max(1e-9) / avg, 0.75) * avg * ratio[k]).max(bands[k].quiet) * (edges[k + 1] - edges[k]) as f32;
            }
        }
    }

    /// Prepara ciò che ogni tentativo usa.
    fn ready(&mut self, e: &Element) {
        for (k, w) in e.edges[..=e.len()].windows(2).enumerate() {
            let (mut sum, mut peak, mut roots) = (0f32, 0f32, 0f32);
            for (x, p) in self.x[w[0]..w[1]].iter().zip(&mut self.p[w[0]..w[1]]) {
                let a = x.abs();
                let r = m::sqrt(a);
                *p = m::sqrt(a * r);
                (sum, peak, roots) = (sum + a * a, peak.max(a), roots + r);
            }
            // il passo che dà quel rumore: l'errore cresce col passo^1,5 per la radice delle righe
            self.base[k] = 100.5 + 8.0 / 3.0 * lg(self.mask[k] / (0.148 * roots).max(1e-9));
            self.gone[k] = 2.0 * lg(sum.max(1e-9) / self.mask[k]);
            // né righe oltre 8191
            self.least[k] = 101 + m::floor(4.0 * lg(peak.max(1e-9) / 165_000.0)) as i32;
        }
    }

    fn quantize(&mut self, e: &Element, loud: f32, gain: &[f32]) {
        let n = e.len();
        let mut top = 0;
        for k in 0..n {
            self.book[k] = (loud < self.gone[k]) as u8;
            self.sf[k] = (m::floor(self.base[k] + loud * 4.0 / 3.0) as i32).max(self.least[k]).clamp(0, 255);
            top = top.max(self.sf[k] * self.book[k] as i32);
        }
        for k in 0..n {
            let r = e.edges[k]..e.edges[k + 1];
            if self.book[k] == 0 {
                self.q[r].fill(0);
                continue;
            }
            // né salti di scala che non si possono scrivere
            self.sf[k] = self.sf[k].max(top - 60);
            let g = gain[self.sf[k] as usize];
            let mut any = 0;
            for ((q, p), x) in self.q[r.clone()].iter_mut().zip(&self.p[r.clone()]).zip(&self.x[r]) {
                let v = ((p * g + 0.4054) as i32).min(8191);
                *q = if *x < 0.0 { -v } else { v };
                any |= v;
            }
            self.book[k] = (any != 0) as u8;
        }
    }

    /// `individual_channel_stream`: guadagno, (descrizione,) libri, fattori di scala, righe.
    fn write(&self, o: &mut Bits, e: &Element, codes: &[Vec<(u32, u32)>], info: Option<&dyn Fn(&mut Bits)>) {
        let n = e.len();
        let first = (0..n).find(|&k| self.book[k] != 0).map_or(100, |k| self.sf[k]);
        o.put(8, first as u32);
        if let Some(f) = info {
            f(o);
        }
        let len = if e.seq == 2 { 3 } else { 5 };
        for g in self.book[..n].chunks(e.per) {
            let mut k = 0;
            while k < g.len() {
                let mut run = g[k..].iter().take_while(|&&b| b == g[k]).count() as u32;
                o.put(4, g[k] as u32);
                k += run as usize;
                while run >= (1 << len) - 1 {
                    o.put(len, (1 << len) - 1);
                    run -= (1 << len) - 1;
                }
                o.put(len, run);
            }
        }
        let mut last = first;
        for k in (0..n).filter(|&k| self.book[k] != 0) {
            let (code, len) = codes[11][(self.sf[k] - last + 60) as usize];
            o.put(len, code);
            last = self.sf[k];
        }
        o.put(3, 0); // niente impulsi, TNS o controllo di guadagno
        for k in (0..n).filter(|&k| self.book[k] != 0) {
            band(codes, &self.q[e.edges[k]..e.edges[k + 1]], self.book[k] as usize, Some(o));
        }
    }
}

/// Bit di una banda scritta col libro `b`. Se `o` c'è, la scrive.
fn band(codes: &[Vec<(u32, u32)>], q: &[i32], b: usize, mut o: Option<&mut Bits>) -> u32 {
    let (dim, base, off, _) = SHAPE[b - 1];
    let mut bits = 0;
    for v in q.chunks_exact(dim) {
        let sym = v.iter().fold(0, |s, &x| s * base + if off == 0 { x.abs().min(16) } else { x + off });
        let (code, len) = codes[b - 1][sym as usize];
        bits += len;
        if let Some(o) = o.as_deref_mut() {
            o.put(len, code);
        }
        if off == 0 {
            for &x in v {
                bits += (x != 0) as u32;
                if let Some(o) = o.as_deref_mut().filter(|_| x != 0) {
                    o.put(1, (x < 0) as u32);
                }
            }
        }
        if b == 11 {
            for &x in v.iter().filter(|x| x.abs() >= 16) {
                let a = x.unsigned_abs();
                let n = 31 - a.leading_zeros();
                bits += 2 * n - 3;
                if let Some(o) = o.as_deref_mut() {
                    o.put(n - 3, (1 << (n - 3)) - 2);
                    o.put(n, a - (1 << n));
                }
            }
        }
    }
    bits
}

/// Sceglie i libri di tutte le bande insieme, perché cambiare libro costa; e dice quanti bit fa il canale.
fn books(codes: &[Vec<(u32, u32)>], c: &mut Chan, e: &Element) -> u32 {
    const NO: u32 = u32::MAX / 2;
    let head = if e.seq == 2 { 7 } else { 9 };
    let mut bits = 0;
    let mut last = None;
    for g in 0..e.len() / e.per {
        let mut from = [[0u8; 12]; SFB];
        let mut cost = [0u32; 12];
        for k in 0..e.per {
            let at = g * e.per + k;
            let best = (0..12).min_by_key(|&b| cost[b]).unwrap();
            let mut next = [NO; 12];
            let q = &c.q[e.edges[at]..e.edges[at + 1]];
            // i libri che bastano: i quattro più piccoli
            let first = if c.book[at] == 0 { 0 } else {
                let sf = c.sf[at];
                bits += codes[11][(sf - last.replace(sf).unwrap_or(sf) + 60) as usize].1;
                let top = q.iter().fold(0, |a, v| a.max(v.abs()));
                1 + SHAPE.iter().position(|s| top <= s.3).unwrap_or(10)
            };
            for b in if first == 0 { 0..1 } else { first..(first + 4).min(12) } {
                let own = if first == 0 { 0 } else { band(codes, q, b, None) };
                let (prev, base) = if k > 0 && cost[b] <= cost[best] + head { (b, cost[b]) } else { (best, cost[best] + head) };
                from[k][b] = prev as u8;
                next[b] = base + own;
            }
            cost = next;
        }
        let mut b = (0..12).min_by_key(|&b| cost[b]).unwrap();
        bits += cost[b];
        for k in (0..e.per).rev() {
            c.book[g * e.per + k] = b as u8;
            b = from[k][b] as usize;
        }
    }
    bits
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::audio::aac::AacDecoder;
    use std::process::Command;

    /// Due note, un po' di fruscio e una parte diversa per canale.
    fn signal(ch: usize, frames: usize) -> Vec<i32> {
        let mut r = 1u32;
        (0..frames * ch)
            .map(|i| {
                let (t, c) = ((i / ch) as f32 / 48000.0, i % ch);
                r ^= r << 13;
                r ^= r >> 17;
                r ^= r << 5;
                let f = if c == 3 && ch == 6 { 60.0 } else { 440.0 + 110.0 * c as f32 };
                let v = 0.3 * (2.0 * PI * f * t).sin() + 0.1 * (2.0 * PI * 3000.0 * t).sin() + 0.01 * (r as i32 as f32 / 2147483648.0);
                (v * 2147483647.0) as i32
            })
            .collect()
    }

    fn snr(a: &[i32], b: &[i32]) -> f64 {
        let (mut s, mut e) = (0.0, 0.0);
        for (&a, &b) in a.iter().zip(b) {
            s += (a as f64).powi(2);
            e += (a as f64 - b as f64).powi(2);
        }
        10.0 * (s / e.max(1.0)).log10()
    }

    #[test]
    fn readable_by_us_and_ffmpeg() {
        for (ch, kbps) in [(1u16, 96), (2, 192), (6, 384), (2, 32)] {
            let n = ch as usize;
            let src = signal(n, 48000);
            let mut e = AacEncoder::new(48000, ch, kbps).unwrap();
            let mut packets: Vec<Packet> = src.chunks(LEN * n).map(|b| e.encode(b)).collect();
            packets.extend(e.finish(src.len() / n));
            let size: usize = packets.iter().map(|p| p.data.len()).sum();
            let rate = size * 8 * 48000 / (packets.len() * LEN) / 1000;
            assert!(rate <= kbps as usize * 11 / 10, "{ch}: {rate} kbit/s");
            let mut d = AacDecoder::new(&e.track().codec_private).unwrap();
            let mut out = Vec::new();
            packets.iter().for_each(|p| d.decode(&p.data, &mut out).unwrap());
            let q = snr(&src, &out[DELAY * n..]);
            assert!(q > if kbps < 64 { 12.0 } else if ch == 6 { 15.0 } else { 25.0 }, "{ch} canali a {kbps}: {q} dB");
            
            if Command::new("ffmpeg").arg("-version").output().is_ok() {
                let dir = std::env::temp_dir();
                let name = std::format!("prisma-aac-{}-{ch}-{kbps}", std::process::id());
                let (mp4, raw) = (dir.join(name.clone() + ".m4a"), dir.join(name + ".raw"));
                std::fs::write(&mp4, crate::container::mp4::mux(&[e.track()], &packets, &Default::default()).unwrap()).unwrap();
                let o = Command::new("ffmpeg").args(["-v", "error", "-y", "-xerror", "-i"]).arg(&mp4).args(["-f", "s32le"]).arg(&raw).output().unwrap();
                assert!(o.status.success() && o.stderr.is_empty(), "{}", std::string::String::from_utf8_lossy(&o.stderr));
                let got: Vec<i32> = std::fs::read(&raw).unwrap().chunks_exact(4).map(|b| i32::from_le_bytes(b.try_into().unwrap())).collect();
                // ffmpeg salta il blocco d'avvio perché glielo dice il file; i 5.1 li riordina come noi
                assert!(got.len() >= src.len(), "{} {}", got.len(), src.len());
                let q = snr(&src, &got);
                assert!(q > if kbps < 64 { 12.0 } else if ch == 6 { 15.0 } else { 25.0 }, "ffmpeg, {ch} canali a {kbps}: {q} dB");
                let _ = (std::fs::remove_file(mp4), std::fs::remove_file(raw));
            }
        }
    }

    /// Un colpo secco dopo il silenzio: prima del colpo non si sente niente, e intorno alle note tutto torna uguale.
    #[test]
    fn colpo_secco() {
        let hit = 20 * LEN + 300;
        let src: Vec<i32> = (0..40 * LEN)
            .flat_map(|i| {
                let t = i.saturating_sub(hit) as f32;
                let v = if i < hit { 0.0 } else { 0.7 * (t * 0.31).sin() * (-t / 200.0).exp() } + 0.001 * (i as f32 * 0.05).sin();
                [(v * 2147483647.0) as i32; 2]
            })
            .collect();
        // un limite stretto, come quello delle cuffie
        let mut e = AacEncoder::new(48000, 2, 192).unwrap();
        e.at_most(600);
        let mut d = AacDecoder::new(&e.track().codec_private).unwrap();
        let (mut out, mut kinds) = (Vec::new(), Vec::new());
        for b in src.chunks(2 * LEN).chain([&[][..], &[]]) {
            let p = e.encode(b);
            kinds.push(e.elements[0].seq);
            assert!(p.data.len() <= 600, "{}", p.data.len());
            d.decode(&p.data, &mut out).unwrap();
        }
        assert!(kinds.windows(3).any(|w| w == [1, 2, 3]), "{kinds:?}");
        let out = &out[2 * DELAY..];
        let noise = |a: usize, b: usize| (2 * a..2 * b).map(|i| ((out[i] as f64 - src[i] as f64) / 2f64.powi(31)).abs()).fold(0.0, f64::max);
        // fino a 3 ms prima del colpo il rumore sta 57 dB sotto: con un blocco lungo comincerebbe venti millesimi prima
        assert!(noise(hit - 3 * LEN, hit - 144) < 1e-3, "{}", noise(hit - 3 * LEN, hit - 144));
        assert!(snr(&src[2 * hit..2 * hit + 2 * LEN], &out[2 * hit..]) > 25.0);
    }
}
