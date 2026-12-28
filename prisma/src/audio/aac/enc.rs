//! Codificatore AAC Low Complexity: blocchi lunghi, finestra a seno, M/S, soglie di mascheramento semplici, un
//! serbatoio di bit. Niente blocchi corti né TNS: sui colpi secchi si può sentire un leggero anticipo.
//! Le tabelle sono quelle del decodificatore.
use super::{BANDS, BOOKS, LEN, LONG, ORDER, RATES};
use crate::audio::vorbis::Mdct;
use crate::container::{Codec, Packet, Track};
use crate::image::ops::m;
use crate::{Error, Result};
use alloc::{vec, vec::Vec};
use core::f32::consts::{LN_2, PI};

/// Bit in fila, dal più alto.
#[derive(Default, Clone)]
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
    fn len(&self) -> usize {
        self.v.len() * 8 + self.n as usize
    }
    fn done(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.put(8 - self.n, 0);
        }
        self.v
    }
}

/// Valore più grande e forma di ogni libro: (righe per simbolo, base, scarto).
const SHAPE: [(usize, i32, i32, i32); 11] = [(4, 3, 1, 1), (4, 3, 1, 1), (4, 3, 0, 2), (4, 3, 0, 2), (2, 9, 4, 4), (2, 9, 4, 4), (2, 8, 0, 7), (2, 8, 0, 7), (2, 13, 0, 12), (2, 13, 0, 12), (2, 17, 0, 8191)];

/// Il massimo di bande a blocco lungo.
const SFB: usize = 51;

/// Un canale pronto da scrivere.
struct Chan {
    /// Righe quantizzate, col segno.
    q: [i32; LEN],
    /// Libro e fattore di scala di ogni banda.
    book: [u8; SFB],
    sf: [i32; SFB],
}

/// Uno o due canali insieme: ciò che diventa un elemento del flusso.
#[derive(Clone, Copy)]
enum Element {
    Single(usize),
    Pair(usize, usize),
    Low(usize),
}

pub struct AacEncoder {
    rate: u32,
    channels: usize,
    sfi: usize,
    /// Inizio di ogni banda, fino all'ultima che si scrive.
    bands: Vec<usize>,
    elements: Vec<Element>,
    mdct: Mdct,
    win: Vec<f32>,
    /// Per ogni libro, (codice, lunghezza) di ogni simbolo; l'ultimo è quello dei fattori di scala.
    codes: Vec<Vec<(u32, u32)>>,
    /// I campioni del blocco di prima, per canale del flusso.
    last: Vec<Vec<f32>>,
    /// Soglia assoluta di udibilità per banda, in energia di riga.
    quiet: Vec<f32>,
    /// Bit per blocco voluti, e quelli risparmiati.
    budget: f32,
    saved: f32,
    count: i64,
}

impl AacEncoder {
    /// Fino a 5.1 (canali nell'ordine di WAV); `kbps` in tutto.
    pub fn new(rate: u32, channels: u16, kbps: u32) -> Result<AacEncoder> {
        let sfi = RATES.iter().position(|&r| r == rate).ok_or(Error::Unsupported)?;
        use Element::*;
        let elements = match channels {
            1 => vec![Single(0)],
            2 => vec![Pair(0, 1)],
            6 => vec![Single(0), Pair(1, 2), Pair(3, 4), Low(5)],
            _ => return Err(Error::Unsupported),
        };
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
        let mut bands = vec![0];
        for &w in LONG[BANDS[sfi].0] {
            let at = bands[bands.len() - 1];
            if at as u32 * (rate / 2) / LEN as u32 >= top {
                break;
            }
            bands.push(at + w as usize);
        }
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
        // soglia di udibilità (Terhardt), con 16 bit pieni a circa 96 dB
        let quiet = bands
            .windows(2)
            .map(|b| {
                let f = ((b[0] + b[1]) as f32 / 2.0 * rate as f32 / 2.0 / LEN as f32).max(50.0) / 1000.0;
                let db = 3.64 * m::pow(f, -0.8) - 6.5 * m::exp(-0.6 * (f - 3.3) * (f - 3.3)) + 0.001 * f * f * f * f;
                m::pow(10.0, (db.min(70.0) - 6.0) / 10.0)
            })
            .collect();
        Ok(AacEncoder {
            rate,
            channels,
            sfi,
            bands,
            elements,
            mdct: Mdct::new(2 * LEN),
            win: (0..2 * LEN).map(|i| m::sin(PI * (i as f32 + 0.5) / (2 * LEN) as f32)).collect(),
            codes,
            last: vec![vec![0.0; LEN]; channels],
            quiet,
            budget: (per * channels as u32) as f32 * LEN as f32 / rate as f32,
            saved: 0.0,
            count: 0,
        })
    }

    /// La traccia per il contenitore, con l'AudioSpecificConfig. La scala del tempo è la frequenza.
    pub fn track(&self) -> Track {
        let config = if self.channels == 6 { 6 } else { self.channels };
        let asc = (2u16 << 11 | (self.sfi as u16) << 7 | (config as u16) << 3).to_be_bytes();
        Track { id: 2, codec: Codec::Aac, rate: self.rate, channels: self.channels as u16, bits: 16, timescale: self.rate, codec_private: asc.to_vec(), ..Default::default() }
    }

    /// Un blocco di fino a 1024 campioni per canale (Q31 interlacciati); ciò che manca è silenzio. Il suono esce con
    /// un blocco di ritardo (il primo pacchetto ha tempo -1024): a fine filmato si chiama ancora una volta con niente.
    pub fn encode(&mut self, pcm: &[i32]) -> Packet {
        let ch = self.channels;
        let order: &[usize] = ORDER[if ch == 6 { 6 } else { ch }];
        // spettro di ogni canale del flusso
        let spectra: Vec<Vec<f32>> = (0..ch)
            .map(|k| {
                let from = order.iter().position(|&x| x == k).unwrap_or(k);
                let now: Vec<f32> = (0..LEN).map(|i| pcm.get(i * ch + from).map_or(0.0, |&v| v as f32 / 65536.0)).collect();
                let z: Vec<f32> = self.last[k].iter().chain(&now).zip(&self.win).map(|(v, w)| 2.0 * v * w).collect();
                self.last[k] = now;
                let mut x = vec![0.0; LEN];
                self.mdct.forward(&z, &mut x);
                x
            })
            .collect();
        // ciò che si scrive in ogni elemento: righe (eventualmente somma e differenza) e rumore permesso
        let mut ms = Vec::new();
        let mut ready: Vec<(Vec<f32>, Vec<f32>)> = Vec::new();
        for &e in &self.elements {
            match e {
                Element::Pair(a, b) => {
                    let (l, r) = (&spectra[a], &spectra[b]);
                    let mid: Vec<f32> = l.iter().zip(r).map(|(l, r)| (l + r) * 0.5).collect();
                    let side: Vec<f32> = l.iter().zip(r).map(|(l, r)| (l - r) * 0.5).collect();
                    let (mut x, mut y) = (l.clone(), r.clone());
                    let (mut tx, mut ty) = (self.masks(l), self.masks(r));
                    let mut used = vec![false; self.bands.len() - 1];
                    for (k, w) in self.bands.windows(2).enumerate() {
                        let size = |v: &[f32]| v[w[0]..w[1]].iter().map(|v| m::sqrt(v.abs())).sum::<f32>();
                        // somma e differenza quando costano meno di sinistra e destra
                        if size(&mid) + size(&side) < 0.9 * (size(l) + size(r)) {
                            used[k] = true;
                            let t = tx[k].min(ty[k]) * 0.5;
                            (tx[k], ty[k]) = (t, t);
                            x[w[0]..w[1]].copy_from_slice(&mid[w[0]..w[1]]);
                            y[w[0]..w[1]].copy_from_slice(&side[w[0]..w[1]]);
                        }
                    }
                    ms.push(used);
                    ready.push((x, tx));
                    ready.push((y, ty));
                }
                Element::Single(a) => {
                    ready.push((spectra[a].clone(), self.masks(&spectra[a])));
                    ms.push(Vec::new());
                }
                Element::Low(a) => {
                    // al canale dei bassi bastano le prime righe
                    let mut x = spectra[a].clone();
                    x[24..].fill(0.0);
                    let t = self.masks(&x);
                    ready.push((x, t));
                    ms.push(Vec::new());
                }
            }
        }
        // quanto rumore in più (o in meno) del permesso per stare nei bit: ricerca a metà
        let want = (self.budget + self.saved * 0.3).clamp(self.budget * 0.5, (6144 * ch - 64) as f32);
        let (mut lo, mut hi) = (-24.0f32, 80.0);
        let mut best = self.write(&ready, &ms, hi);
        for _ in 0..9 {
            let mid = (lo + hi) / 2.0;
            let bits = self.write(&ready, &ms, mid);
            if bits.len() as f32 <= want {
                (best, hi) = (bits, mid);
            } else {
                lo = mid;
            }
        }
        self.saved = (self.saved + self.budget - best.len() as f32).clamp(-self.budget * 4.0, self.budget * 4.0);
        let pts = (self.count - 1) * LEN as i64;
        self.count += 1;
        Packet { track: 2, pts, dts: pts, key: true, data: best.done() }
    }

    /// Rumore che si può aggiungere a ogni banda senza sentirlo: una frazione dell'energia, sua e delle vicine.
    /// Una riga che spicca (una nota) copre meno del fruscio, e sotto i 2 kHz l'orecchio distingue di più.
    fn masks(&self, x: &[f32]) -> Vec<f32> {
        let mut ratio = Vec::with_capacity(self.bands.len() - 1);
        let mut t: Vec<f32> = self
            .bands
            .windows(2)
            .map(|w| {
                let (sum, peak) = x[w[0]..w[1]].iter().fold((0f32, 0f32), |(s, p), v| (s + v * v, p.max(v * v)));
                let mean = sum / (w[1] - w[0]) as f32;
                let tonal = ((peak / mean.max(1e-9) - 2.0) / (w[1] - w[0]) as f32 * 3.0).clamp(0.0, 1.0);
                let low = (1.0 - w[0] as f32 * self.rate as f32 / 2.0 / LEN as f32 / 4000.0).max(0.0);
                ratio.push(m::pow(10.0, -(9.0 + 14.0 * tonal + 6.0 * low) / 10.0));
                mean
            })
            .collect();
        // una banda forte copre quelle sopra (-12 dB a banda) più di quelle sotto (-20 dB)
        for k in 1..t.len() {
            t[k] = t[k].max(t[k - 1] * 0.063);
        }
        for k in (0..t.len().saturating_sub(1)).rev() {
            t[k] = t[k].max(t[k + 1] * 0.01);
        }
        // il rumore permesso cresce un po' meno dell'energia: le bande deboli non restano vuote
        let avg = (x.iter().map(|v| v * v).sum::<f32>() / LEN as f32).max(1e-9);
        for (k, (t, w)) in t.iter_mut().zip(self.bands.windows(2)).enumerate() {
            *t = (m::pow(t.max(1e-9) / avg, 0.75) * avg * ratio[k]).max(self.quiet[k]) * (w[1] - w[0]) as f32;
        }
        t
    }

    /// Quantizza e scrive tutto il blocco col rumore alzato di `loud` sesti di ottava.
    fn write(&self, ready: &[(Vec<f32>, Vec<f32>)], ms: &[Vec<bool>], loud: f32) -> Bits {
        let mut o = Bits::default();
        let max = self.bands.len() - 1;
        let info = |o: &mut Bits| {
            o.put(4, 0); // riservato, solo blocchi lunghi, finestra a seno
            o.put(6, max as u32);
            o.put(1, 0);
        };
        let mut at = 0;
        let (mut single, mut pair, mut low) = (0, 0, 0);
        for (e, used) in self.elements.iter().zip(ms) {
            match e {
                Element::Pair(..) => {
                    o.put(3, 1);
                    o.put(4, pair);
                    pair += 1;
                    o.put(1, 1); // finestra in comune
                    info(&mut o);
                    let some = used.iter().any(|&u| u);
                    o.put(2, some as u32);
                    if some {
                        used.iter().for_each(|&u| o.put(1, u as u32));
                    }
                    for (x, t) in &ready[at..at + 2] {
                        self.stream(&mut o, &self.quantize(x, t, loud), None);
                    }
                    at += 2;
                }
                _ => {
                    let (id, tag) = if matches!(e, Element::Low(_)) { (3, &mut low) } else { (0, &mut single) };
                    o.put(3, id);
                    o.put(4, *tag);
                    *tag += 1;
                    let (x, t) = &ready[at];
                    self.stream(&mut o, &self.quantize(x, t, loud), Some(&info));
                    at += 1;
                }
            }
        }
        o.put(3, 7);
        o
    }

    fn quantize(&self, x: &[f32], mask: &[f32], loud: f32) -> Chan {
        let mut c = Chan { q: [0; LEN], book: [0; SFB], sf: [0; SFB] };
        let mut before = None;
        for (k, w) in self.bands.windows(2).enumerate() {
            let r = w[0]..w[1];
            let allowed = mask[k] * m::exp(loud * LN_2 / 2.0);
            let energy: f32 = x[r.clone()].iter().map(|v| v * v).sum();
            if energy <= allowed {
                continue;
            }
            // il passo che dà quel rumore: l'errore cresce col passo^1,5 per la radice delle righe
            let roots: f32 = x[r.clone()].iter().map(|v| m::sqrt(v.abs())).sum();
            let step = m::pow(allowed / (0.148 * roots).max(1e-9), 2.0 / 3.0);
            let peak = x[r.clone()].iter().fold(0f32, |a, v| a.max(v.abs()));
            // né righe oltre 8191 né salti di scala che non si possono scrivere
            let least = 100 + (4.0 * m::ln(peak / 165_000.0) / LN_2) as i32 + 1;
            let mut sf = (100 + m::floor(4.0 * m::ln(step.max(1e-9)) / LN_2 + 0.5) as i32).max(least).clamp(0, 255);
            if let Some(b) = before {
                sf = sf.clamp(b - 60, b + 60);
            }
            let inv = m::exp((100 - sf) as f32 * LN_2 / 4.0);
            let mut any = false;
            for i in r {
                let a = x[i].abs() * inv;
                let v = (m::sqrt(a * m::sqrt(a)) + 0.4054) as i32;
                let v = v.min(8191);
                c.q[i] = if x[i] < 0.0 { -v } else { v };
                any |= v != 0;
            }
            if any {
                c.sf[k] = sf;
                c.book[k] = 1;
                before = Some(sf);
            }
        }
        self.books(&mut c);
        c
    }

    /// Bit di una banda scritta col libro `b`; `None` se i valori non ci stanno. Se `o` c'è, la scrive.
    fn band(&self, q: &[i32], b: usize, mut o: Option<&mut Bits>) -> Option<u32> {
        let (dim, modulo, off, top) = SHAPE[b - 1];
        let mut bits = 0;
        for v in q.chunks(dim) {
            if v.iter().any(|v| v.abs() > top) {
                return None;
            }
            let sym = v.iter().fold(0, |s, &x| s * modulo + if off == 0 { x.abs().min(16) } else { x + off });
            let (code, len) = self.codes[b - 1][sym as usize];
            bits += len;
            if let Some(o) = o.as_deref_mut() {
                o.put(len, code);
            }
            if off == 0 {
                for &x in v.iter().filter(|&&x| x != 0) {
                    bits += 1;
                    if let Some(o) = o.as_deref_mut() {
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
        Some(bits)
    }

    /// Sceglie i libri di tutte le bande insieme: cambiare libro costa 9 bit.
    fn books(&self, c: &mut Chan) {
        const HEAD: u32 = 9;
        let n = self.bands.len() - 1;
        let mut from = [[0u8; 12]; SFB];
        let mut cost = [0u32; 12];
        for k in 0..n {
            let q = &c.q[self.bands[k]..self.bands[k + 1]];
            let best = (0..12).min_by_key(|&b| cost[b]).unwrap();
            let mut next = [u32::MAX / 2; 12];
            for b in 0..12 {
                let fits = match (b, c.book[k]) {
                    (0, 0) => Some(0),
                    (0, _) | (_, 0) => None,
                    _ => self.band(q, b, None),
                };
                let Some(bits) = fits else { continue };
                let (prev, base) = if k > 0 && cost[b] <= cost[best] + HEAD { (b, cost[b]) } else { (best, cost[best] + HEAD) };
                from[k][b] = prev as u8;
                next[b] = base + bits;
            }
            cost = next;
        }
        let mut b = (0..12).min_by_key(|&b| cost[b]).unwrap();
        for k in (0..n).rev() {
            c.book[k] = b as u8;
            b = from[k][b] as usize;
        }
    }

    /// `individual_channel_stream`: guadagno, (descrizione,) libri, fattori di scala, righe.
    fn stream(&self, o: &mut Bits, c: &Chan, info: Option<&dyn Fn(&mut Bits)>) {
        let n = self.bands.len() - 1;
        let first = (0..n).find(|&k| c.book[k] != 0).map_or(100, |k| c.sf[k]);
        o.put(8, first as u32);
        if let Some(f) = info {
            f(o);
        }
        let mut k = 0;
        while k < n {
            let run = c.book[k..n].iter().take_while(|&&b| b == c.book[k]).count();
            o.put(4, c.book[k] as u32);
            let mut left = run;
            while left >= 31 {
                o.put(5, 31);
                left -= 31;
            }
            o.put(5, left as u32);
            k += run;
        }
        let mut last = first;
        for k in (0..n).filter(|&k| c.book[k] != 0) {
            let (code, len) = self.codes[11][(c.sf[k] - last + 60) as usize];
            o.put(len, code);
            last = c.sf[k];
        }
        o.put(3, 0); // niente impulsi, TNS o controllo di guadagno
        for k in (0..n).filter(|&k| c.book[k] != 0) {
            self.band(&c.q[self.bands[k]..self.bands[k + 1]], c.book[k] as usize, Some(o));
        }
    }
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
            packets.push(e.encode(&[]));
            let size: usize = packets.iter().map(|p| p.data.len()).sum();
            let rate = size * 8 * 48000 / (packets.len() * LEN) / 1000;
            assert!(rate <= kbps as usize * 11 / 10, "{ch}: {rate} kbit/s");
            let mut d = AacDecoder::new(&e.track().codec_private).unwrap();
            let mut out = Vec::new();
            packets.iter().for_each(|p| d.decode(&p.data, &mut out).unwrap());
            let q = snr(&src, &out[LEN * n..]);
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
}
