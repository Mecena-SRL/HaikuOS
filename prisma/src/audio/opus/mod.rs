//! Decoder Opus (RFC 6716): CELT, SILK e ibrido. Scritto dalla specifica; le tabelle numeriche
//! normative vengono da FFmpeg (vedi `prisma/data/NOTICE-opus.txt`).
//! Uscita sempre a 48 kHz.
mod celt;
mod mdct;
mod pvq;
mod rc;
mod resample;
mod silk;
mod tab;

use crate::{Error, Result};
use alloc::{vec, vec::Vec};
use celt::Celt;
use rc::Rc;
use resample::Resampler;
use silk::Silk;

pub struct OpusDecoder {
    channels: usize,
    pre_skip: usize,
    skip: usize,
    celt: [Option<Celt>; 2],
    silk: Silk,
    /// Righe di ritardo per canale: CELT e SILK (vedi `DELTA`).
    dl_celt: [Vec<f32>; 2],
    dl_silk: [Vec<f32>; 2],
    /// Interpolatori SILK per canale, col fattore a cui sono stati costruiti.
    rs: [Option<(usize, Resampler)>; 2],
}

/// Semi-ampiezza (in campioni SILK) del filtro d'interpolazione.
const RS_HALF: usize = 8;
/// Ritardo totale (campioni a 48 kHz) del cammino SILK di libopus per NB, MB, WB: servono a tenere
/// SILK, ibrido e CELT allineati come nel decoder di riferimento.
const SILK_DELAY: [usize; 3] = [20, 29, 31];
/// Ritardo costante di tutta l'uscita rispetto a libopus (il filtro d'interpolazione non può avere
/// meno ritardo di così in NB); si toglie dall'inizio insieme al pre-skip.
const DELTA: usize = 28;

/// Ritarda `x` di `n` campioni passando per `line`.
fn delay(line: &mut Vec<f32>, n: usize, x: &mut Vec<f32>) {
    if line.len() != n {
        *line = vec![0.0; n];
    }
    let k = x.len();
    line.extend_from_slice(x);
    x.clear();
    x.extend_from_slice(&line[..k]);
    line.drain(..k);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Silk,
    Hybrid,
    Celt,
}

struct Toc {
    mode: Mode,
    /// 0 NB, 1 MB, 2 WB, 3 SWB, 4 FB
    bw: usize,
    /// durata del fotogramma in campioni a 48 kHz
    frame: usize,
    stereo: bool,
}

fn parse_toc(b: u8) -> Toc {
    let config = (b >> 3) as usize;
    let stereo = b & 4 != 0;
    let (mode, bw, frame) = match config {
        0..=11 => (Mode::Silk, config / 4, [480, 960, 1920, 2880][config % 4]),
        12..=15 => (Mode::Hybrid, if config < 14 { 3 } else { 4 }, [480, 960][config % 2]),
        _ => {
            let c = config - 16;
            (Mode::Celt, [0, 2, 3, 4][c / 4], [120, 240, 480, 960][c % 4])
        }
    };
    Toc { mode, bw, frame, stereo }
}

/// Divide un pacchetto nei suoi fotogrammi (RFC 6716 §3).
fn split_frames(p: &[u8]) -> Result<Vec<&[u8]>> {
    if p.is_empty() {
        return Err(Error::Corrupt);
    }
    let code = p[0] & 3;
    let mut d = &p[1..];
    fn len(d: &mut &[u8]) -> Result<usize> {
        let a = *d.first().ok_or(Error::Corrupt)? as usize;
        if a < 252 {
            *d = &d[1..];
            Ok(a)
        } else {
            let b = *d.get(1).ok_or(Error::Corrupt)? as usize;
            *d = &d[2..];
            Ok(a + 4 * b)
        }
    }
    match code {
        0 => Ok(vec![d]),
        1 => {
            if d.len() % 2 != 0 {
                return Err(Error::Corrupt);
            }
            let h = d.len() / 2;
            Ok(vec![&d[..h], &d[h..]])
        }
        2 => {
            let l = len(&mut d)?;
            if l > d.len() {
                return Err(Error::Corrupt);
            }
            Ok(vec![&d[..l], &d[l..]])
        }
        _ => {
            let h = *d.first().ok_or(Error::Corrupt)?;
            d = &d[1..];
            let m = (h & 0x3f) as usize;
            let vbr = h & 0x80 != 0;
            let mut pad = 0usize;
            if h & 0x40 != 0 {
                loop {
                    let v = *d.first().ok_or(Error::Corrupt)? as usize;
                    d = &d[1..];
                    if v == 255 {
                        pad += 254;
                    } else {
                        pad += v;
                        break;
                    }
                }
            }
            if m == 0 || m > 48 || pad > d.len() {
                return Err(Error::Corrupt);
            }
            d = &d[..d.len() - pad];
            let mut lens = Vec::new();
            if vbr {
                for _ in 0..m - 1 {
                    lens.push(len(&mut d)?);
                }
                let used: usize = lens.iter().sum();
                if used > d.len() {
                    return Err(Error::Corrupt);
                }
                lens.push(d.len() - used);
            } else {
                if d.len() % m != 0 {
                    return Err(Error::Corrupt);
                }
                lens = vec![d.len() / m; m];
            }
            let mut out = Vec::new();
            for l in lens {
                out.push(&d[..l]);
                d = &d[l..];
            }
            Ok(out)
        }
    }
}

impl OpusDecoder {
    /// `head`: l'intestazione `OpusHead` (pre-skip e canali).
    pub fn new(head: &[u8], channels: u16) -> Result<OpusDecoder> {
        let (mut ch, mut pre) = (channels.clamp(1, 2) as usize, 0usize);
        if head.len() >= 19 && head.starts_with(b"OpusHead") {
            ch = (head[9] as usize).clamp(1, 2);
            pre = u16::from_le_bytes([head[10], head[11]]) as usize;
            if head[18] != 0 {
                return Err(Error::Unsupported); // famiglie di mapping multicanale
            }
        }
        Ok(OpusDecoder { channels: ch, pre_skip: pre, skip: pre + DELTA, celt: [None, None], silk: Silk::new(), rs: [None, None], dl_celt: [Vec::new(), Vec::new()], dl_silk: [Vec::new(), Vec::new()] })
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    pub fn reset(&mut self) {
        self.celt = [None, None];
        self.silk = Silk::new();
        self.rs = [None, None];
        self.dl_celt = [Vec::new(), Vec::new()];
        self.dl_silk = [Vec::new(), Vec::new()];
        self.skip = 0;
        let _ = self.pre_skip;
    }

    /// Decodifica un pacchetto; accoda i16 interlacciati a 48 kHz; ritorna i fotogrammi aggiunti.
    pub fn decode(&mut self, p: &[u8], out: &mut Vec<i16>) -> Result<usize> {
        if p.is_empty() {
            return Err(Error::Corrupt);
        }
        let toc = parse_toc(p[0]);
        let frames = split_frames(p)?;
        let sch = if toc.stereo { 2 } else { 1 };
        let mut added = 0;
        let mut pcm = vec![Vec::<f32>::new(); sch];
        for f in frames {
            match toc.mode {
                Mode::Celt => {
                    let lm = match toc.frame {
                        120 => 0,
                        240 => 1,
                        480 => 2,
                        _ => 3,
                    };
                    let end = [13, 17, 17, 19, 21][toc.bw];
                    let c = self.celt[sch - 1].get_or_insert_with(|| Celt::new(sch));
                    let mut rc = Rc::new(f);
                    c.decode(&mut rc, lm, 0, end, &mut pcm);
                    for ch in 0..sch {
                        delay(&mut self.dl_celt[ch], DELTA, &mut pcm[ch]);
                    }
                    self.silk.flush();
                }
                Mode::Silk | Mode::Hybrid => {
                    let sbw = toc.bw.min(2);
                    let dur_ms = toc.frame / 48;
                    let mut rc = Rc::new(f);
                    let mut sout: [Vec<f32>; 2] = [Vec::new(), Vec::new()];
                    self.silk.decode(&mut rc, sbw, sch, dur_ms, &mut sout);
                    let l = [6usize, 4, 3][sbw];
                    for c in 0..sch {
                        let rs = &mut self.rs[c];
                        if rs.as_ref().map(|r| r.0) != Some(l) {
                            *rs = Some((l, Resampler::new(l, RS_HALF)));
                        }
                        pcm[c].clear();
                        rs.as_mut().unwrap().1.process(&sout[c], &mut pcm[c]);
                        let extra = SILK_DELAY[sbw] + DELTA - RS_HALF * l;
                        delay(&mut self.dl_silk[c], extra, &mut pcm[c]);
                    }
                    let mut redundancy = false;
                    let size = f.len();
                    let consumed = rc.tell();
                    if toc.mode == Mode::Hybrid && consumed + 37 <= (size * 8) as i32 {
                        redundancy = rc.bit_log(12);
                    } else if toc.mode == Mode::Silk && consumed + 17 <= (size * 8) as i32 {
                        redundancy = true;
                    }
                    let mut red_frame: Option<(usize, usize)> = None;
                    if redundancy {
                        let pos = rc.bit_log(1);
                        let rsz = if toc.mode == Mode::Hybrid { rc.uint(256) as usize + 2 } else { size.saturating_sub(((consumed + 7) / 8) as usize) };
                        if rsz > size {
                            return Err(Error::Corrupt);
                        }
                        rc.shrink(size - rsz);
                        if !pos {
                            // SILK -> CELT: il fotogramma ridondante da 5 ms prepara lo stato di CELT
                            red_frame = Some((size - rsz, size));
                        }
                    }
                    if toc.mode == Mode::Hybrid {
                        let lm = if toc.frame == 480 { 2 } else { 3 };
                        let end = [13, 17, 17, 19, 21][toc.bw];
                        let c = self.celt[sch - 1].get_or_insert_with(|| Celt::new(sch));
                        let mut cp = vec![Vec::<f32>::new(); sch];
                        c.decode(&mut rc, lm, 17, end, &mut cp);
                        for ch in 0..sch {
                            delay(&mut self.dl_celt[ch], DELTA, &mut cp[ch]);
                            for (a, b) in pcm[ch].iter_mut().zip(cp[ch].iter()) {
                                *a += *b;
                            }
                        }
                    } else if let Some(c) = self.celt[sch - 1].as_mut() {
                        c.reset();
                    }
                    if let Some((a, b)) = red_frame {
                        let c = self.celt[sch - 1].get_or_insert_with(|| Celt::new(sch));
                        c.reset();
                        let mut rr = Rc::new(&f[a..b]);
                        let mut scratch = vec![Vec::<f32>::new(); sch];
                        c.decode(&mut rr, 1, 0, [13, 17, 17, 19, 21][toc.bw], &mut scratch);
                    }
                }
            }
            let n = pcm[0].len();
            for i in 0..n {
                let mut l = pcm[0][i];
                let mut r = if sch == 2 { pcm[1][i] } else { l };
                if self.channels == 1 {
                    l = if sch == 2 { 0.5 * (l + r) } else { l };
                    r = l;
                }
                let q = |v: f32| crate::audio::math::round(v * 32768.0).clamp(-32768.0, 32767.0) as i16;
                if self.skip > 0 {
                    self.skip -= 1;
                    continue;
                }
                out.push(q(l));
                if self.channels == 2 {
                    out.push(q(r));
                }
                added += 1;
            }
        }
        Ok(added)
    }
}

impl crate::codec::AudioDecoder for OpusDecoder {
    fn rate(&self) -> u32 {
        48000
    }
    fn channels(&self) -> u16 {
        self.channels as u16
    }
    fn frame_len(&self) -> usize {
        960
    }
    fn decode(&mut self, p: &[u8], out: &mut Vec<i16>) -> Result<usize> {
        OpusDecoder::decode(self, p, out)
    }
    fn reset(&mut self) {
        OpusDecoder::reset(self)
    }
}

pub fn make(t: &crate::container::Track) -> Result<alloc::boxed::Box<dyn crate::codec::AudioDecoder>> {
    Ok(alloc::boxed::Box::new(OpusDecoder::new(&t.codec_private, t.channels)?))
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    /// Decodifica `OPUS_FILE` e lo confronta (SNR) con `OPUS_REF` (f32le interlacciato di ffmpeg).
    #[test]
    fn dev_file() {
        let Ok(f) = std::env::var("OPUS_FILE") else { return };
        let b = std::fs::read(&f).unwrap();
        let d = crate::container::demux(&b).unwrap();
        let t = d.tracks.iter().find(|t| !t.video).unwrap();
        let mut dec = OpusDecoder::new(&t.codec_private, t.channels).unwrap();
        let mut all = Vec::new();
        let mut fails = 0;
        let mut cfgs = std::collections::BTreeSet::new();
        for p in d.packets.iter().filter(|p| p.track == t.id) {
            cfgs.insert(p.data[0] >> 3);
            if std::env::var("OPUS_VERBOSE").is_ok() {
                std::println!("pkt {} cfg {}", all.len() / dec.channels, p.data[0] >> 3);
            }
            if dec.decode(&p.data, &mut all).is_err() {
                fails += 1;
            }
        }
        std::println!("{} campioni i16, {} pacchetti rifiutati, config {:?}, canali {}", all.len(), fails, cfgs, dec.channels);
        if let Ok(o) = std::env::var("OPUS_OUT") {
            let v: Vec<u8> = all.iter().flat_map(|x| x.to_le_bytes()).collect();
            std::fs::write(o, v).unwrap();
        }
        if let Ok(r) = std::env::var("OPUS_REF") {
            let rb = std::fs::read(&r).unwrap();
            let rf: Vec<f32> = rb.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
            let n = rf.len().min(all.len());
            std::println!("ref {} campioni, confronto su {}", rf.len(), n);
            let (mut es, mut en, mut best) = (0f64, 0f64, (0f64, 0usize));
            for lag in [0usize] {
                let _ = lag;
            }
            for i in 0..n {
                let a = all[i] as f64 / 32768.0;
                let r = rf[i] as f64;
                es += r * r;
                en += (a - r) * (a - r);
                let _ = &mut best;
            }
            let snr = 10.0 * (es / en.max(1e-30)).log10();
            std::println!("SNR {:.1} dB (segnale {:.4} errore {:.6})", snr, es / n as f64, en / n as f64);
            // gain stimato
            let (mut num, mut den) = (0f64, 0f64);
            for i in 0..n {
                num += all[i] as f64 / 32768.0 * rf[i] as f64;
                den += rf[i] as f64 * rf[i] as f64;
            }
            std::println!("guadagno stimato decoder/rif = {:.4}", num / den);
            if let Ok(w) = std::env::var("OPUS_SNR_MIN") {
                assert!(snr >= w.parse::<f64>().unwrap(), "SNR {snr}");
            }
        }
    }

    /// (nome, SNR minimo in dB per pacchetto, quota di pacchetti che devono raggiungerlo)
    /// I pacchetti dove il flusso cambia modalità non hanno il raccordo di libopus e non contano.
    const FIXTURES: &[(&str, f64, f64)] = &[
        ("celt_st20", 70.0, 0.95),
        ("celt_mono10", 70.0, 0.95),
        ("celt_st5", 70.0, 0.95),
        ("celt_st25", 70.0, 0.95),
        ("celt_noise", 70.0, 0.95),
        ("silk_nb", 25.0, 0.85),
        ("silk_mb", 28.0, 0.85),
        ("silk_wb40", 38.0, 0.85),
        ("silk_st", 20.0, 0.80),
        ("hybrid", 20.0, 0.60),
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
        for &(name, min_snr, share) in FIXTURES {
            let (d, want) = load(name);
            let t = d.tracks.iter().find(|t| !t.video).unwrap();
            let mut dec = OpusDecoder::new(&t.codec_private, t.channels).unwrap();
            let ch = dec.channels();
            assert_eq!(want.channels as usize, ch, "{name}");
            let (mut ok, mut all, mut pos) = (0, 0, 0usize);
            for p in d.packets.iter().filter(|p| p.track == t.id) {
                let mut got = Vec::new();
                dec.decode(&p.data, &mut got).unwrap();
                let n = got.len().min(want.data.len().saturating_sub(pos * ch));
                if n == 0 {
                    pos += got.len() / ch;
                    continue;
                }
                let refs = &want.data[pos * ch..pos * ch + n];
                let (mut es, mut en) = (0f64, 0f64);
                for (a, b) in got[..n].iter().zip(refs) {
                    es += (*b as f64) * (*b as f64);
                    en += (*a as f64 - *b as f64) * (*a as f64 - *b as f64);
                }
                pos += got.len() / ch;
                if es < 1e3 {
                    continue; // silenzio
                }
                all += 1;
                if 10.0 * (es / en.max(1e-9)).log10() >= min_snr {
                    ok += 1;
                }
            }
            std::println!("{name}: {ok}/{all} pacchetti >= {min_snr} dB");
            assert!(all > 5 && ok as f64 >= share * all as f64, "{name}: {ok}/{all}");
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
        for &(name, _, _) in FIXTURES {
            let (d, _) = load(name);
            let t = d.tracks.iter().find(|t| !t.video).unwrap();
            let pk: Vec<_> = d.packets.iter().filter(|p| p.track == t.id).collect();
            for _ in 0..rounds {
                let mut dec = OpusDecoder::new(&t.codec_private, t.channels).unwrap();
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
    fn stream_from_container() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/");
        let b = std::fs::read(alloc::format!("{dir}opus_celt_st20.ogg")).unwrap();
        assert!(crate::codec::can_decode(crate::container::Codec::Opus));
        let mut s = crate::audio::Stream::<Vec<u8>>::from_container(&b).unwrap();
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
