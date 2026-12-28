//! Opus (RFC 6716 con le correzioni di RFC 8251): pacchetti con TOC e codici 0–3 (padding
//! compreso), modi SILK, CELT e ibrido, cambi di modo con le transizioni e i frame di ridondanza
//! CELT come libopus; uscita a 48 kHz in i16 interlacciati, con il guadagno dell'OpusHead e il
//! soft clip di libopus. Il pre-skip lo toglie chi chiama. Pacchetto vuoto o frame di ≤ 1 byte:
//! CELT con il rumore di occultamento, SILK con silenzio.
#![allow(clippy::too_many_arguments, clippy::needless_range_loop, clippy::excessive_precision)]
mod celt;
mod rc;
mod silk;
mod tab;

use crate::audio::math::exp2;
use crate::{Error, Result};
use alloc::{vec, vec::Vec};
use celt::Celt;
use rc::Rc;
use silk::Silk;

const SILK: u8 = 1;
const HYBRID: u8 = 2;
const CELT: u8 = 3;

pub struct OpusDecoder {
    pub channels: u16,
    pub pre_skip: u16,
    gain: f32,
    silk: Silk,
    celt: Celt,
    /// Modo, banda (0 NB … 4 FB), durata e canali del pacchetto corrente.
    mode: u8,
    bw: u8,
    frame: usize,
    stream_ch: usize,
    prev_mode: u8,
    prev_redundancy: bool,
    last: usize,
    clip: [f32; 2],
}

/// Durata di un frame a 48 kHz dal TOC.
fn frame_len(toc: u8) -> usize {
    let s = (toc >> 3) & 3;
    if toc & 0x80 != 0 {
        120 << s
    } else if toc & 0x60 == 0x60 {
        if toc & 8 != 0 { 960 } else { 480 }
    } else if s == 3 {
        2880
    } else {
        480 << s
    }
}

fn size(d: &mut &[u8]) -> Result<usize> {
    let (s, k) = match *d {
        [a, ..] if *a < 252 => (*a as usize, 1),
        [a, b, ..] => (4 * *b as usize + *a as usize, 2),
        _ => return Err(Error::Corrupt),
    };
    *d = &d[k..];
    Ok(s)
}

/// `n` byte (usize::MAX = il resto).
fn take<'a>(d: &mut &'a [u8], mut n: usize) -> Result<&'a [u8]> {
    if n == usize::MAX {
        n = d.len();
    }
    if n > d.len() || n > 1275 {
        return Err(Error::Corrupt);
    }
    let (a, b) = d.split_at(n);
    *d = b;
    Ok(a)
}

/// Frame di un pacchetto (RFC 6716 §3.2).
fn frames(p: &[u8]) -> Result<Vec<&[u8]>> {
    let (&toc, mut d) = p.split_first().ok_or(Error::Corrupt)?;
    let mut v = Vec::new();
    match toc & 3 {
        0 => v.push(take(&mut d, usize::MAX)?),
        1 => {
            if d.len() & 1 != 0 { return Err(Error::Corrupt) }
            let h = d.len() / 2;
            v.push(take(&mut d, h)?);
            v.push(take(&mut d, h)?);
        }
        2 => {
            let s = size(&mut d)?;
            v.push(take(&mut d, s)?);
            v.push(take(&mut d, usize::MAX)?);
        }
        _ => {
            let (&ch, r) = d.split_first().ok_or(Error::Corrupt)?;
            d = r;
            let n = (ch & 0x3F) as usize;
            if n == 0 || n * frame_len(toc) > 5760 { return Err(Error::Corrupt) }
            if ch & 0x40 != 0 {
                let mut pad = 0;
                loop {
                    let (&b, r) = d.split_first().ok_or(Error::Corrupt)?;
                    d = r;
                    pad += if b == 255 { 254 } else { b as usize };
                    if b != 255 { break }
                }
                d = &d[..d.len().checked_sub(pad).ok_or(Error::Corrupt)?];
            }
            if ch & 0x80 != 0 {
                let mut s = Vec::new();
                for _ in 1..n {
                    s.push(size(&mut d)?);
                }
                for s in s {
                    v.push(take(&mut d, s)?);
                }
                v.push(take(&mut d, usize::MAX)?);
            } else {
                if d.len() % n != 0 { return Err(Error::Corrupt) }
                let s = d.len() / n;
                for _ in 0..n {
                    v.push(take(&mut d, s)?);
                }
            }
        }
    }
    Ok(v)
}

/// Dissolvenza con la finestra CELT al quadrato da `a` a `b` su 2,5 ms, in `a`.
fn fade(a: &mut [f32], b: &[f32], ch: usize) {
    for i in 0..120 {
        let w = tab::WINDOW[i] * tab::WINDOW[i];
        for c in 0..ch {
            let k = i * ch + c;
            a[k] = w * b[k] + (1.0 - w) * a[k];
        }
    }
}

impl OpusDecoder {
    /// Dall'OpusHead (CodecPrivate di Matroska o primo pacchetto Ogg).
    pub fn new(head: &[u8]) -> Result<OpusDecoder> {
        if head.len() < 19 || !head.starts_with(b"OpusHead") || head[8] >> 4 != 0 {
            return Err(Error::Format);
        }
        let ch = head[9];
        match (head[18], ch) {
            (0, 1 | 2) => {}
            (1, 1 | 2) if head.len() >= 21 + ch as usize && head[19] == 1 && head[20] == ch - 1 && (0..ch).all(|i| head[21 + i as usize] == i) => {}
            _ => return Err(Error::Unsupported),
        }
        let g = i16::from_le_bytes([head[16], head[17]]);
        Ok(OpusDecoder::with(ch as u16, u16::from_le_bytes([head[10], head[11]]), exp2(g as f32 * 6.488_140_8e-4)))
    }

    /// Dalla traccia di un contenitore. Qualcuno non porta l'OpusHead: mono o stereo, senza pre-skip né guadagno.
    pub(crate) fn of(t: &crate::container::Track) -> Result<OpusDecoder> {
        match t.channels {
            ch @ 1..=2 if t.codec_private.is_empty() => Ok(OpusDecoder::with(ch, 0, 1.0)),
            _ => OpusDecoder::new(&t.codec_private),
        }
    }

    fn with(channels: u16, pre_skip: u16, gain: f32) -> OpusDecoder {
        let ch = channels as usize;
        OpusDecoder {
            channels,
            pre_skip,
            gain,
            silk: Silk::new(),
            celt: Celt::new(ch),
            mode: 0,
            bw: 0,
            frame: 0,
            stream_ch: ch,
            prev_mode: 0,
            prev_redundancy: false,
            last: 960,
            clip: [0.0; 2],
        }
    }

    /// Decodifica un pacchetto in Q31 interlacciati a 48 kHz, aggiunti a `out`; dà i campioni
    /// per canale. Pacchetto vuoto: occultamento lungo quanto l'ultimo pacchetto.
    pub fn decode(&mut self, pk: &[u8], out: &mut Vec<i32>) -> Result<usize> {
        let ch = self.channels as usize;
        let mut pcm;
        let n;
        if pk.is_empty() {
            n = self.last;
            pcm = vec![0f32; n * ch];
            let mut k = 0;
            while k < n {
                k += self.frame(None, n - k, &mut pcm[k * ch..]);
            }
        } else {
            let fr = frames(pk)?;
            let (toc, fl) = (pk[0], frame_len(pk[0]));
            self.mode = if toc & 0x80 != 0 { CELT } else if toc & 0x60 == 0x60 { HYBRID } else { SILK };
            self.bw = if toc & 0x80 != 0 {
                match (toc >> 5) & 3 { 0 => 0, b => b + 1 }
            } else if self.mode == HYBRID {
                3 + ((toc >> 4) & 1)
            } else {
                (toc >> 5) & 3
            };
            self.frame = fl;
            self.stream_ch = 1 + ((toc >> 2) & 1) as usize;
            n = fl * fr.len();
            pcm = vec![0f32; n * ch];
            for (i, f) in fr.iter().enumerate() {
                self.frame(Some(f), fl, &mut pcm[i * fl * ch..]);
            }
            self.last = n;
        }
        self.soft_clip(&mut pcm, n);
        out.extend(pcm.iter().map(|&x| (x * 2_147_483_648.0) as i32)); // la conversione satura
        Ok(n)
    }

    /// opus_decode_frame: un frame (o un tratto perso se `data` è None) in `pcm`.
    fn frame(&mut self, data: Option<&[u8]>, mut size: usize, pcm: &mut [f32]) -> usize {
        let ch = self.channels as usize;
        let (f20, f10, f5, f25) = (960, 480, 240, 120);
        size = size.min(2880);
        let data = data.filter(|d| d.len() > 1);
        let (mut audio, mode, bw);
        if data.is_some() {
            (audio, mode, bw) = (self.frame, self.mode, Some(self.bw));
        } else {
            size = size.min(self.frame.max(f25));
            (audio, mode, bw) = (size, self.prev_mode, None);
            if mode == 0 {
                pcm[..audio * ch].fill(0.0);
                return audio;
            }
            if audio > f20 {
                let mut k = 0;
                while k < audio {
                    k += self.frame(None, (audio - k).min(f20), &mut pcm[k * ch..]);
                }
                return audio;
            } else if audio < f20 {
                if audio > f10 {
                    audio = f10;
                } else if mode != SILK && audio > f5 && audio < f10 {
                    audio = f5;
                }
            }
        }
        let mut rc = data.map(Rc::new);
        let mut len = data.map_or(0, |d| d.len() as i32);
        let mut transition = data.is_some()
            && self.prev_mode > 0
            && ((mode == CELT && self.prev_mode != CELT && !self.prev_redundancy) || (mode != CELT && self.prev_mode == CELT));
        let mut trans = vec![0f32; f5 * ch];
        if transition && mode == CELT {
            self.frame(None, f5.min(audio), &mut trans);
        }
        let size = audio;
        let mut silk = vec![0i16; f10.max(size) * ch];
        if mode != CELT {
            if self.prev_mode == CELT {
                self.silk = Silk::new();
            }
            if let Some(rc) = rc.as_mut() {
                let fs = if mode == SILK { [8, 12, 16][self.bw.min(2) as usize] } else { 16 };
                let ms = (1000 * audio / 48000).max(10);
                let mut k = 0;
                while k < size {
                    k += self.silk.decode(rc, ch, self.stream_ch, fs, ms, k == 0, &mut silk[k * ch..]);
                }
            }
        }
        let (mut redundancy, mut to_silk, mut rbytes) = (false, false, 0i32);
        if let Some(rc) = rc.as_mut().filter(|_| mode != CELT) {
            if rc.tell() + 17 + 20 * (mode == HYBRID) as i32 <= 8 * len {
                redundancy = mode != HYBRID || rc.bit_logp(12);
                if redundancy {
                    to_silk = rc.bit_logp(1);
                    rbytes = if mode == HYBRID { rc.uint(256) as i32 + 2 } else { len - ((rc.tell() + 7) >> 3) };
                    len -= rbytes;
                    if len * 8 < rc.tell() {
                        (len, rbytes, redundancy) = (0, 0, false);
                    }
                    rc.shrink(rbytes as usize);
                }
            }
        }
        let start = if mode != CELT { 17 } else { 0 };
        if redundancy {
            transition = false;
        }
        if transition && mode != CELT {
            self.frame(None, f5.min(audio), &mut trans);
        }
        if let Some(bw) = bw {
            self.celt.end = [13, 17, 17, 19, 21][bw as usize];
        }
        self.celt.c = self.stream_ch;
        let red_data = data.map(|d| &d[len.max(0) as usize..(len + rbytes).max(0) as usize]);
        let mut red = vec![0f32; f5 * ch];
        if redundancy && to_silk {
            self.celt.start = 0;
            self.celt.decode(red_data.map(Rc::new).as_mut(), f5, &mut red);
        }
        self.celt.start = start;
        if mode != SILK {
            if mode != self.prev_mode && self.prev_mode > 0 && !self.prev_redundancy {
                self.celt.reset();
            }
            let rc = rc.as_mut().filter(|_| len > 1);
            self.celt.decode(rc, size.min(f20), pcm);
        } else {
            pcm[..size * ch].fill(0.0);
            if self.prev_mode == HYBRID && !(redundancy && to_silk && self.prev_redundancy) {
                self.celt.start = 0;
                self.celt.decode(Some(&mut Rc::new(&[0xFF, 0xFF])), f25, pcm);
            }
        }
        if mode != CELT {
            for (p, s) in pcm[..size * ch].iter_mut().zip(&silk) {
                *p += *s as f32 * (1.0 / 32768.0);
            }
        }
        if redundancy && !to_silk {
            self.celt.reset();
            self.celt.start = 0;
            self.celt.decode(red_data.map(Rc::new).as_mut(), f5, &mut red);
            fade(&mut pcm[ch * (size - f25)..], &red[ch * f25..], ch);
        }
        if redundancy && to_silk {
            pcm[..f25 * ch].copy_from_slice(&red[..f25 * ch]);
            let mut r = red[ch * f25..].to_vec();
            fade(&mut r, &pcm[ch * f25..], ch);
            pcm[ch * f25..ch * 2 * f25].copy_from_slice(&r[..ch * f25]);
        }
        if transition {
            if audio >= f5 {
                pcm[..f25 * ch].copy_from_slice(&trans[..f25 * ch]);
                let mut t = trans[ch * f25..].to_vec();
                fade(&mut t, &pcm[ch * f25..], ch);
                pcm[ch * f25..ch * 2 * f25].copy_from_slice(&t[..ch * f25]);
            } else {
                let mut t = trans.clone();
                fade(&mut t, pcm, ch);
                pcm[..ch * f25].copy_from_slice(&t[..ch * f25]);
            }
        }
        if self.gain != 1.0 {
            pcm[..size * ch].iter_mut().for_each(|x| *x *= self.gain);
        }
        self.prev_mode = mode;
        self.prev_redundancy = redundancy && !to_silk;
        audio
    }

    /// opus_pcm_soft_clip: limita a ±1 piegando dolcemente i picchi.
    fn soft_clip(&mut self, x: &mut [f32], n: usize) {
        let c = self.channels as usize;
        x.iter_mut().for_each(|v| *v = v.clamp(-2.0, 2.0));
        for ch in 0..c {
            let at = |i: usize| i * c + ch;
            let mut a = self.clip[ch];
            for i in 0..n {
                let v = x[at(i)];
                if v * a >= 0.0 { break }
                x[at(i)] = v + a * v * v;
            }
            let (mut cur, x0) = (0, x[at(0)]);
            loop {
                let Some(i) = (cur..n).find(|&i| x[at(i)].abs() > 1.0) else {
                    a = 0.0;
                    break;
                };
                let (mut s, mut e, mut peak) = (i, i, i);
                let mut mx = x[at(i)].abs();
                while s > 0 && x[at(i)] * x[at(s - 1)] >= 0.0 {
                    s -= 1;
                }
                while e < n && x[at(i)] * x[at(e)] >= 0.0 {
                    if x[at(e)].abs() > mx {
                        mx = x[at(e)].abs();
                        peak = e;
                    }
                    e += 1;
                }
                let special = s == 0 && x[at(i)] * x[at(0)] >= 0.0;
                a = (mx - 1.0) / (mx * mx);
                a += a * 2.4e-7;
                if x[at(i)] > 0.0 {
                    a = -a;
                }
                for j in s..e {
                    let v = x[at(j)];
                    x[at(j)] = v + a * v * v;
                }
                if special && peak >= 2 {
                    let mut off = x0 - x[at(0)];
                    let d = off / peak as f32;
                    for j in cur..peak {
                        off -= d;
                        let v = x[at(j)] + off;
                        x[at(j)] = v.clamp(-1.0, 1.0);
                    }
                }
                cur = e;
                if cur == n { break }
            }
            self.clip[ch] = a;
        }
    }
}

impl crate::codec::AudioDecoder for OpusDecoder {
    fn rate(&self) -> u32 {
        48_000
    }
    fn channels(&self) -> u16 {
        self.channels
    }
    fn samples(&self, p: &[u8]) -> usize {
        crate::container::opus_samples(p) as usize
    }
    fn delay(&self) -> usize {
        self.pre_skip as usize
    }
    /// 80 ms per assestarsi.
    fn warm(&self) -> (usize, usize) {
        (3840, 0)
    }
    fn decode(&mut self, p: &[u8], out: &mut Vec<i32>) -> Result<()> {
        OpusDecoder::decode(self, p, out).map(drop)
    }
    fn reset(&mut self) {
        *self = OpusDecoder::with(self.channels, self.pre_skip, self.gain);
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    /// Codificati con libopus: (nome, differenza massima ammessa per campione).
    const FIXTURES: &[(&str, i32)] = &[
        ("celt_st20", 2),
        ("celt_mono10", 2),
        ("celt_st5", 2),
        ("celt_st25", 2),
        ("celt_noise", 2),
        // Tanti bit che la ripartizione passa l'ultima riga della tabella.
        ("celt_510k", 2),
        ("silk_nb", 2),
        ("silk_mb", 2),
        ("silk_wb40", 2),
        ("silk_st", 2),
        ("hybrid", 2),
    ];

    fn load(name: &str) -> (crate::container::Demuxed, crate::Pcm) {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/");
        let b = std::fs::read(alloc::format!("{dir}opus_{name}.ogg")).unwrap();
        let r = std::fs::read(alloc::format!("{dir}opus_{name}.flac")).unwrap();
        (crate::container::demux(&b).unwrap(), crate::audio::decode(&r).unwrap())
    }

    /// Confronto con l'uscita di libopus (via ffmpeg): stesso allineamento al campione.
    #[test]
    fn fixtures_match_libopus() {
        for &(name, tol) in FIXTURES {
            let (d, want) = load(name);
            let t = d.tracks.iter().find(|t| !t.video).unwrap();
            let mut dec = OpusDecoder::of(t).unwrap();
            assert_eq!(want.channels, dec.channels, "{name}");
            let mut got = Vec::new();
            for p in d.packets.iter().filter(|p| p.track == t.id) {
                dec.decode(&p.data, &mut got).unwrap();
            }
            assert!(got.len() + 2000 > want.data.len(), "{name}: {} {}", got.len(), want.data.len());
            let got = &got[dec.pre_skip as usize * dec.channels as usize..];
            let worst = got.iter().zip(&want.data).map(|(a, b)| ((a.saturating_add(1 << 15) >> 16) - *b as i32).abs()).max().unwrap();
            std::println!("{name}: differenza massima {worst}");
            assert!(worst <= tol, "{name}: {worst}");
        }
    }

    /// Un brano finisce dove finisce, non dove finisce l'ultimo pacchetto; e da un salto si arriva allo stesso punto.
    #[test]
    fn the_end_is_exact() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/");
        for &(name, _) in FIXTURES {
            let want = load(name).1.frames();
            let mut s = crate::audio::Stream::open(std::fs::read(alloc::format!("{dir}opus_{name}.ogg")).unwrap()).unwrap();
            let ch = s.channels as usize;
            for from in [0, want / 2, want - 10] {
                s.seek(from as u64);
                let mut n = from;
                while let Some(x) = s.next_q31() {
                    n += x.len() / ch;
                }
                assert_eq!((n, s.frames), (want, want as u64), "{name} da {from}");
            }
        }
    }

    /// Pacchetti rovinati non devono mandare in panico il decoder.
    #[test]
    fn corrupted_streams_do_not_panic() {
        let mut seed = std::env::var("OPUS_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(1u64);
        let rounds: usize = std::env::var("OPUS_FUZZ").ok().and_then(|s| s.parse().ok()).unwrap_or(40);
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for &(name, _) in FIXTURES {
            let (d, _) = load(name);
            let t = d.tracks.iter().find(|t| !t.video).unwrap();
            let pk: Vec<_> = d.packets.iter().filter(|p| p.track == t.id).collect();
            for _ in 0..rounds {
                let mut dec = OpusDecoder::of(t).unwrap();
                let mut out = Vec::new();
                for p in pk.iter().take(30) {
                    let mut data = p.data.clone();
                    match rnd() % 5 {
                        0 => {}
                        1 => {
                            let n = (rnd() % 4 + 1) as usize;
                            for _ in 0..n {
                                let i = rnd() as usize % data.len();
                                data[i] ^= 1 << (rnd() % 8);
                            }
                        }
                        2 => {
                            let k = (rnd() as usize % data.len()).max(1);
                            data.truncate(k);
                        }
                        3 => {
                            let i = rnd() as usize % data.len();
                            data[i] = rnd() as u8;
                        }
                        _ => {
                            data[0] = rnd() as u8;
                        }
                    }
                    out.clear();
                    let _ = dec.decode(&data, &mut out);
                }
            }
        }
    }
    /// Il registro di sistema fornisce Opus e `Stream` lo suona, anche dopo un salto.
    #[test]
    fn stream_opens_the_registry_codec() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/");
        let b = std::fs::read(alloc::format!("{dir}opus_celt_st20.ogg")).unwrap();
        assert!(crate::codec::can_decode(crate::container::Codec::Opus));
        let mut s = crate::audio::Stream::open(b).unwrap();
        assert_eq!((s.rate, s.channels), (48000, 2));
        let mut all = Vec::new();
        while let Some(x) = s.next_frame() {
            all.extend_from_slice(x);
        }
        // 1,2 s a 48 kHz stereo, tolto il pre-skip
        assert!(all.len() / 2 >= 57000 && all.len() / 2 <= 59000, "{}", all.len() / 2);
        assert!(all.iter().any(|&v| v.abs() > 1000));
        s.seek(30000);
        let mut g = Vec::new();
        while g.len() < 4000 {
            let Some(x) = s.next_frame() else { break };
            g.extend_from_slice(x);
        }
        assert!(g.len() >= 4000);
        assert!(g.iter().any(|&v| v.abs() > 100));
    }

}
