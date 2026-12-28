//! Matroska/WebM (EBML). Lettura a flusso: intestazioni fino al primo Cluster (più i Tags
//! indicati dal SeekHead), poi un elemento alla volta; SimpleBlock e BlockGroup, lacing
//! Xiph/EBML/fisso, compressione per rimozione dell'intestazione o zlib.
//! Scrittura: SeekHead, Info, Tracks, Tags, Cluster con SimpleBlock e Cues in fondo;
//! DocType "webm" se tutti i codec lo permettono. Matroska non ha dts: `dts = pts`.
use super::*;
use alloc::{collections::VecDeque, vec};

const SEGMENT: u32 = 0x1853_8067;
const CLUSTER: u32 = 0x1F43_B675;
const INFO: u32 = 0x1549_A966;
const TRACKS: u32 = 0x1654_AE6B;
const TAGS: u32 = 0x1254_C367;
const SEEKHEAD: u32 = 0x114D_9B74;
const CUES: u32 = 0x1C53_BB6B;

const IDS: [(&str, Codec); 22] = [
    ("V_MPEG4/ISO/AVC", Codec::H264),
    ("V_MPEGH/ISO/HEVC", Codec::H265),
    ("V_VP8", Codec::Vp8),
    ("V_VP9", Codec::Vp9),
    ("V_AV1", Codec::Av1),
    ("V_MPEG4/ISO/ASP", Codec::Mpeg4),
    ("V_MPEG2", Codec::Mpeg2),
    ("V_MJPEG", Codec::Mjpeg),
    ("V_THEORA", Codec::Theora),
    ("V_PRORES", Codec::Prores),
    ("A_AAC", Codec::Aac),
    ("A_ALAC", Codec::Alac),
    ("A_MPEG/L3", Codec::Mp3),
    ("A_MPEG/L2", Codec::Mp2),
    ("A_VORBIS", Codec::Vorbis),
    ("A_OPUS", Codec::Opus),
    ("A_FLAC", Codec::Flac),
    ("A_AC3", Codec::Ac3),
    ("A_EAC3", Codec::Eac3),
    ("A_PCM/INT/LIT", Codec::Pcm),
    ("A_PCM/INT/BIG", Codec::PcmBe),
    ("A_PCM/FLOAT/IEEE", Codec::PcmF32),
];

/// Intero a lunghezza variabile da `p`: (valore, byte). `id` tiene il marcatore.
fn vint(b: &[u8], p: usize, id: bool) -> Option<(u64, usize)> {
    let f = *b.get(p)?;
    let n = f.leading_zeros() as usize + 1;
    if n > 8 {
        return None;
    }
    let v = if id { f as u64 } else { f as u64 & (0xFF >> n) };
    Some((b.get(p + 1..p + n)?.iter().fold(v, |v, &x| v << 8 | x as u64), n))
}

fn uint(d: &[u8]) -> u64 {
    d.iter().take(8).fold(0, |v, &x| v << 8 | x as u64)
}

fn float(d: &[u8]) -> f64 {
    match d.len() {
        4 => f32::from_bits(uint(d) as u32) as f64,
        8 => f64::from_bits(uint(d)),
        _ => 0.0,
    }
}

/// Figli di un elemento master: (id, contenuto); la misura ignota arriva alla fine.
fn elems(b: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    let mut p = 0;
    core::iter::from_fn(move || {
        let (id, a) = vint(b, p, true)?;
        let (sz, c) = vint(b, p + a, false)?;
        let s = p + a + c;
        let e = if sz == (1 << (7 * c)) - 1 { b.len() } else { s.saturating_add(sz as usize).min(b.len()) };
        p = e;
        Some((id as u32, b.get(s..e)?))
    })
}

/// Intestazione di un elemento nel file: (id, misura se nota, byte d'intestazione).
fn head(read: &mut ReadAt, f: File, p: u64) -> Result<(u32, Option<u64>, u64)> {
    let mut h = [0; 12];
    let n = (f.len - p.min(f.len)).min(12) as usize;
    let n = read(p, &mut h[..n]).min(n);
    let h = &h[..n];
    let (id, a) = vint(h, 0, true).ok_or(Error::Corrupt)?;
    let (sz, c) = vint(h, a, false).ok_or(Error::Corrupt)?;
    Ok((id as u32, (sz != (1 << (7 * c)) - 1).then_some(sz), (a + c) as u64))
}

/// Traccia in lettura: numero, durata predefinita in tick, compressione.
#[derive(Clone, Default)]
struct Tk {
    num: u64,
    id: u32,
    video: bool,
    dur: i64,
    /// CodecDelay (Opus): i tempi dei blocchi lo includono.
    delay: i64,
    /// Intestazione tolta a ogni fotogramma (algoritmo 3) o zlib (algoritmo 0).
    strip: Vec<u8>,
    zlib: bool,
}

pub struct Cursor {
    pos: u64,
    end: u64,
    tc: i64,
    tks: Vec<Tk>,
    q: VecDeque<Packet>,
    /// Byte sciolti da fotogrammi zlib rotti o troppo grandi, e buttati.
    waste: usize,
    /// Dove comincia il segmento, il primo cluster, e l'indice dei salti (`Cues`) se il file dice dov'è.
    start: u64,
    first: u64,
    cues_at: Option<u64>,
    /// L'indice: istante in tick, cluster. Si legge al primo salto; senza, un elenco dei cluster incontrati.
    cues: Option<Vec<(i64, u64)>>,
    /// Solo questa traccia (0 = tutte).
    only: u64,
}

/// Pochi byte zlib ne danno mille volte tanti: oltre questi buttati il file si lascia.
const WASTE: usize = 1 << 28;

pub(super) fn open(f: File, read: &mut ReadAt) -> Result<(Vec<Track>, Meta, Cursor)> {
    let len = f.len;
    let (id, sz, hl) = head(read, f, 0)?;
    if id != 0x1A45_DFA3 {
        return Err(Error::Format);
    }
    let seg = hl + sz.ok_or(Error::Corrupt)?;
    let (id, sz, hl) = head(read, f, seg)?;
    if id != SEGMENT {
        return Err(Error::Corrupt);
    }
    let start = seg + hl;
    let end = sz.map_or(len, |s| start.saturating_add(s).min(len));
    let (mut tracks, mut tks, mut meta) = (Vec::new(), Vec::new(), Meta::default());
    let (mut scale, mut dur, mut tags_at, mut cues_at) = (1_000_000u64, 0.0, None, None);
    let mut p = start;
    let mut parse = |id: u32, d: &[u8], tags_at: &mut Option<u64>| match id {
        INFO => {
            for (i, x) in elems(d) {
                match i {
                    0x2AD7B1 => scale = uint(x).max(1),
                    0x4489 => dur = float(x),
                    0x7BA9 => meta.set("TITLE", &text(x)),
                    _ => {}
                }
            }
        }
        TRACKS => {
            for (_, e) in elems(d).filter(|e| e.0 == 0xAE) {
                if tracks.len() < MOST {
                    let (t, k) = entry(e);
                    tracks.push(t);
                    tks.push(k);
                }
            }
        }
        TAGS => tags(d, &mut meta),
        SEEKHEAD => {
            for (_, s) in elems(d).filter(|e| e.0 == 0x4DBB) {
                let f = |w| elems(s).find(|e| e.0 == w).map(|e| uint(e.1));
                if f(0x53AB) == Some(TAGS as u64) {
                    *tags_at = f(0x53AC);
                }
                if f(0x53AB) == Some(CUES as u64) {
                    cues_at = f(0x53AC);
                }
            }
        }
        _ => {}
    };
    let (mut tags_seen, mut cues_seen) = (false, None);
    while p < end {
        let (id, sz, hl) = head(read, f, p)?;
        if id == CLUSTER {
            break;
        }
        let sz = sz.ok_or(Error::Corrupt)?;
        if id == CUES {
            cues_seen = Some(p - start);
        }
        if matches!(id, INFO | TRACKS | TAGS | SEEKHEAD) {
            parse(id, &fetch(read, f, p + hl, sz as usize)?, &mut tags_at);
            tags_seen |= id == TAGS;
        }
        p = p + hl + sz;
    }
    // Tags dopo i cluster (come li scrive chi aggiorna il file alla fine)
    if let (false, Some(t)) = (tags_seen, tags_at.and_then(|t| t.checked_add(start)).filter(|&t| t < len)) {
        if let Ok((TAGS, Some(sz), hl)) = head(read, f, t) {
            if let Ok(d) = fetch(read, f, t + hl, sz as usize) {
                parse(TAGS, &d, &mut None);
            }
        }
    }
    let ts = (1_000_000_000 / scale).max(1) as u32;
    for (t, k) in tracks.iter_mut().zip(&mut tks) {
        t.timescale = ts;
        t.duration_ms = (dur * scale as f64 / 1e6) as u64;
        k.dur /= scale as i64;
        k.delay = k.delay.saturating_add(scale as i64 / 2) / scale as i64;
    }
    Ok((tracks, meta, Cursor { pos: p, end, tc: 0, tks, q: VecDeque::new(), waste: 0, start, first: p, cues_at: cues_seen.or(cues_at), cues: None, only: 0 }))
}

fn entry(e: &[u8]) -> (Track, Tk) {
    let (mut t, mut k) = (Track::default(), Tk::default());
    let mut id = String::new();
    for (i, x) in elems(e) {
        match i {
            0xD7 => k.num = uint(x),
            0x83 => t.video = uint(x) == 1,
            0x86 => id = text(x),
            0x63A2 => t.codec_private = x.to_vec(),
            0x22B59C => t.lang = text(x),
            0x23E383 => k.dur = uint(x) as i64,
            0x56AA => k.delay = uint(x) as i64,
            0xE0 => {
                for (i, x) in elems(x) {
                    match i {
                        0xB0 => t.w = uint(x) as u32,
                        0xBA => t.h = uint(x) as u32,
                        0x2EB524 => t.tag = tag4(x, 0),
                        _ => {}
                    }
                }
            }
            0xE1 => {
                for (i, x) in elems(x) {
                    match i {
                        0xB5 => t.rate = float(x) as u32,
                        0x9F => t.channels = uint(x) as u16,
                        0x6264 => t.bits = uint(x) as u16,
                        _ => {}
                    }
                }
            }
            0x6D80 => {
                for (_, enc) in elems(x).filter(|e| e.0 == 0x6240) {
                    for (_, c) in elems(enc).filter(|e| e.0 == 0x5034) {
                        let algo = elems(c).find(|e| e.0 == 0x4254).map_or(0, |e| uint(e.1));
                        k.zlib = algo == 0;
                        if algo == 3 {
                            k.strip = elems(c).find(|e| e.0 == 0x4255).map_or(vec![], |e| e.1.to_vec());
                        }
                    }
                }
            }
            _ => {}
        }
    }
    (t.id, k.id, k.video) = (k.num as u32, k.num as u32, t.video);
    t.codec = IDS.iter().find(|x| id.starts_with(x.0)).map_or(Codec::Unknown, |x| x.1);
    if id == "V_MS/VFW/FOURCC" {
        let cp = core::mem::take(&mut t.codec_private);
        read_bitmap_info(&cp, &mut t);
        t.codec_private = cp.get(40..).unwrap_or(&[]).to_vec();
    } else if id == "A_MS/ACM" {
        let cp = core::mem::take(&mut t.codec_private);
        (t.codec, t.channels, t.rate, t.bits) = wave_format(&cp);
        t.codec_private = cp.get(18..).unwrap_or(&[]).to_vec();
    } else if id == "V_UNCOMPRESSED" {
        t.codec = Codec::Raw;
    }
    if t.codec == Codec::Opus {
        t.rate = 48000;
    }
    (t, k)
}

fn tags(d: &[u8], m: &mut Meta) {
    for (_, tag) in elems(d).filter(|e| e.0 == 0x7373) {
        // solo i tag globali, non quelli di una traccia
        let per_track = elems(tag).filter(|e| e.0 == 0x63C0).flat_map(|e| elems(e.1)).any(|e| e.0 == 0x63C5 && uint(e.1) != 0);
        for (_, s) in elems(tag).filter(|e| e.0 == 0x67C8 && !per_track) {
            let f = |w| elems(s).find(|e| e.0 == w).map_or(String::new(), |e| text(e.1));
            m.set(&f(0x45A3), &f(0x4487));
        }
    }
}

/// Salti nell'elenco al più: uno al secondo per un giorno e più.
const CUES_MOST: usize = 100_000;

impl Cursor {
    /// D'ora in poi solo la traccia `id`: delle altre non si leggono nemmeno i byte.
    pub(super) fn only(&mut self, id: u32) {
        self.only = id as u64;
        self.q.retain(|p| p.track == id);
    }

    /// Si mette all'inizio di un cluster da cui, andando avanti, si trova un fotogramma chiave della traccia `num` entro
    /// l'istante `to` (in tick).
    pub(super) fn seek(&mut self, f: File, read: &mut ReadAt, num: u64, to: i64) -> Result<()> {
        if self.cues.is_none() {
            let l = self.index(f, read).filter(|l| !l.is_empty());
            self.cues = Some(match l {
                Some(l) => l,
                None => self.clusters(f, read)?,
            });
        }
        let l = self.cues.as_deref().unwrap_or(&[]);
        let mut i = l.partition_point(|c| c.0 <= to);
        self.pos = loop {
            i = match i {
                0 => break self.first,
                i => i - 1,
            };
            if i == 0 || self.has_key(f, read, l[i].1, num, to) {
                break l[i].1;
            }
        };
        self.tc = 0;
        self.q.clear();
        Ok(())
    }

    /// L'elemento `Cues`: istanti e cluster, in ordine.
    fn index(&self, f: File, read: &mut ReadAt) -> Option<Vec<(i64, u64)>> {
        let at = self.start.checked_add(self.cues_at?)?;
        let (id, sz, hl) = head(read, f, at).ok()?;
        if id != CUES {
            return None;
        }
        let d = fetch(read, f, at + hl, usize::try_from(sz?).ok()?).ok()?;
        let mut v = Vec::new();
        for (_, c) in elems(&d).filter(|e| e.0 == 0xBB).take(CUES_MOST) {
            let t = elems(c).find(|e| e.0 == 0xB3).map(|e| uint(e.1))?;
            let p = elems(c).filter(|e| e.0 == 0xB7).find_map(|e| elems(e.1).find(|e| e.0 == 0xF1)).map(|e| uint(e.1))?;
            let p = self.start.checked_add(p).filter(|&p| p < self.end)?;
            f.free.push(&mut v, (t.min(1 << 60) as i64, p)).ok()?;
        }
        v.sort_unstable();
        v.dedup_by_key(|x| x.1);
        Some(v)
    }

    /// Senza indice: i cluster del file, uno per uno, dalle loro intestazioni.
    fn clusters(&self, f: File, read: &mut ReadAt) -> Result<Vec<(i64, u64)>> {
        let (mut v, mut p) = (Vec::new(), self.first);
        while p < self.end && v.len() < CUES_MOST {
            let Ok((id, sz, hl)) = head(read, f, p) else { break };
            match (id, sz) {
                (CLUSTER, _) => {
                    // L'istante è di solito il primo elemento: si guarda dentro fino a trovarlo.
                    let (mut q, end) = (p + hl, sz.map_or(self.end, |s| p.saturating_add(hl).saturating_add(s)));
                    for _ in 0..4 {
                        let Ok((id, Some(n), h)) = head(read, f, q) else { break };
                        if id == 0xE7 {
                            let d = fetch(read, f, q + h, n.min(8) as usize)?;
                            f.free.push(&mut v, (uint(&d).min(1 << 60) as i64, p))?;
                            break;
                        }
                        q = q.saturating_add(h).saturating_add(n);
                    }
                    p = if sz.is_some() { end } else { p + hl };
                }
                (_, Some(n)) => p = p.saturating_add(hl).saturating_add(n),
                _ => break,
            }
        }
        v.sort_unstable();
        Ok(v)
    }

    /// Nel cluster in `at` c'è un fotogramma chiave della traccia `num` entro l'istante `to`? Si leggono solo le
    /// intestazioni dei blocchi.
    fn has_key(&self, f: File, read: &mut ReadAt, at: u64, num: u64, to: i64) -> bool {
        let Ok((CLUSTER, sz, hl)) = head(read, f, at) else { return false };
        let (mut p, mut tc) = (at + hl, 0);
        let end = sz.map_or(self.end, |s| p.saturating_add(s)).min(self.end);
        while p < end {
            let Ok((id, Some(sz), hl)) = head(read, f, p) else { return false };
            let body = p + hl;
            match id {
                CLUSTER | CUES => return false,
                0xE7 => tc = fetch(read, f, body, sz.min(8) as usize).map_or(0, |d| uint(&d)) as i64,
                0xA3 => {
                    let d = fetch(read, f, body, sz.min(12) as usize).unwrap_or_default();
                    if let Some((_, n)) = vint(&d, 0, false).filter(|v| v.0 == num && d.len() >= v.1 + 3) {
                        let t = tc.saturating_add(i16::from_be_bytes([d[n], d[n + 1]]) as i64);
                        if t > to {
                            return false;
                        }
                        if d[n + 2] & 0x80 != 0 {
                            return true;
                        }
                    }
                }
                0xA0 => {
                    let Ok(d) = fetch(read, f, body, sz as usize) else { return false };
                    let b = elems(&d).find(|e| e.0 == 0xA1).map_or(&[][..], |e| e.1);
                    if let Some((_, n)) = vint(b, 0, false).filter(|v| v.0 == num && b.len() >= v.1 + 3) {
                        if tc.saturating_add(i16::from_be_bytes([b[n], b[n + 1]]) as i64) <= to && !elems(&d).any(|e| e.0 == 0xFB) {
                            return true;
                        }
                    }
                }
                _ => {}
            }
            p = body.saturating_add(sz);
        }
        false
    }

    pub(super) fn next(&mut self, f: File, read: &mut ReadAt) -> Result<Option<Packet>> {
        loop {
            if let Some(p) = self.q.pop_front() {
                return Ok(Some(p));
            }
            if self.pos >= self.end {
                return Ok(None);
            }
            // fine dei dati utili o file troncato: ci si ferma
            let Ok((id, sz, hl)) = head(read, f, self.pos) else { return Ok(None) };
            let body = self.pos + hl;
            if matches!(id, SEGMENT | CLUSTER) {
                self.pos = body;
                continue;
            }
            let Some(sz) = sz else { return Ok(None) };
            if id == 0xA3 && self.only != 0 {
                let mut h = [0; 8];
                let n = read(body, &mut h[..sz.min(8) as usize]).min(8);
                if vint(&h[..n], 0, false).is_some_and(|v| v.0 != self.only) {
                    self.pos = body.saturating_add(sz);
                    continue;
                }
            }
            if matches!(id, 0xE7 | 0xA3 | 0xA0) {
                let d = match fetch(read, f, body, sz as usize) {
                    Err(Error::Eof) => return Ok(None),
                    d => d?,
                };
                match id {
                    0xE7 => self.tc = uint(&d) as i64,
                    0xA3 => self.block(&d, None, f.free)?,
                    _ => {
                        let refs = elems(&d).any(|e| e.0 == 0xFB);
                        if let Some((_, b)) = elems(&d).find(|e| e.0 == 0xA1) {
                            self.block(b, Some(!refs), f.free)?;
                        }
                    }
                }
            }
            self.pos = body + sz;
        }
    }

    /// Un blocco: uno o più fotogrammi (lacing) → pacchetti in coda. Uno rotto si salta.
    fn block(&mut self, d: &[u8], key: Option<bool>, free: Free) -> Result<()> {
        let Some((num, n)) = vint(d, 0, false) else { return Ok(()) };
        let Some(t) = self.tks.iter().find(|t| t.num == num && (self.only == 0 || self.only == num)) else { return Ok(()) };
        if d.len() < n + 3 {
            return Ok(());
        }
        let pts = self.tc.wrapping_add(i16::from_be_bytes([d[n], d[n + 1]]) as i64).wrapping_sub(t.delay);
        let flags = d[n + 2];
        let key = key.unwrap_or(flags & 0x80 != 0);
        let mut p = n + 3;
        let mut sizes = Vec::new();
        if flags & 6 != 0 {
            let Some(&c) = d.get(p) else { return Ok(()) };
            p += 1;
            let count = c as usize + 1;
            match flags >> 1 & 3 {
                1 => {
                    for _ in 1..count {
                        let mut s = 0;
                        loop {
                            let Some(&x) = d.get(p) else { return Ok(()) };
                            (s, p) = (s + x as usize, p + 1);
                            if x < 255 {
                                break;
                            }
                        }
                        sizes.push(s);
                    }
                }
                3 => {
                    let mut s = 0i64;
                    for i in 1..count {
                        let Some((v, l)) = vint(d, p, false) else { return Ok(()) };
                        s = if i == 1 { v as i64 } else { s + v as i64 - ((1i64 << (7 * l - 1)) - 1) };
                        p += l;
                        if s < 0 {
                            return Ok(());
                        }
                        sizes.push(s as usize);
                    }
                }
                _ => sizes = vec![(d.len() - p) / count; count - 1],
            }
        }
        let used: usize = sizes.iter().sum();
        let Some(last) = d.len().checked_sub(p + used) else { return Ok(()) };
        sizes.push(last);
        for (i, s) in sizes.into_iter().enumerate() {
            let f = &d[p..p + s];
            p += s;
            let data = if t.zlib {
                let most = (f.len() * 1032 + 4096).min(1 << 26).min(free.share(4));
                match crate::image::zlib::decompress(f, most) {
                    Ok(x) => x,
                    Err(e) => {
                        self.waste += most;
                        if self.waste > WASTE {
                            return Err(e);
                        }
                        continue;
                    }
                }
            } else {
                free.need(t.strip.len() + f.len())?;
                [&t.strip[..], f].concat()
            };
            let pts = pts.wrapping_add((i as i64).wrapping_mul(t.dur));
            self.q.push_back(Packet { track: t.id, pts, dts: pts, key: key || !t.video, data });
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- scrittura

pub(super) fn el(id: u32, body: &[u8]) -> Vec<u8> {
    let mut v: Vec<u8> = id.to_be_bytes().into_iter().skip_while(|&x| x == 0).collect();
    let n = body.len() as u64;
    let w = (1..8).find(|&w| n < (1 << (7 * w)) - 1).unwrap_or(8);
    v.extend(((1u64 << (7 * w)) | n).to_be_bytes()[8 - w..].iter());
    v.extend(body);
    v
}

pub(super) fn eu(id: u32, x: u64) -> Vec<u8> {
    let b = x.to_be_bytes();
    el(id, &b[(x.leading_zeros() as usize / 8).min(7)..])
}

pub(super) fn es(id: u32, s: &str) -> Vec<u8> {
    el(id, s.as_bytes())
}

/// CodecDelay in ms (il pre-skip di Opus), che i tempi dei blocchi includono.
fn delay(t: &Track) -> i64 {
    if t.codec == Codec::Opus { rescale(le(&t.codec_private, 10, 2) as i64, 48000, 1000) } else { 0 }
}

/// Matroska, o WebM se i codec sono VP8/VP9/AV1/Vorbis/Opus. Tempi arrotondati al ms.
pub fn mux(tracks: &[Track], packets: &[Packet], meta: &Meta) -> Result<Vec<u8>> {
    use Codec::*;
    let order = interleave(tracks, packets)?;
    let webm = tracks.iter().all(|t| matches!(t.codec, Vp8 | Vp9 | Av1 | Vorbis | Opus));
    let mut te = Vec::new();
    for (k, t) in tracks.iter().enumerate() {
        let mut e = [eu(0xD7, k as u64 + 1), eu(0x73C5, k as u64 + 1), eu(0x83, if t.video { 1 } else { 2 }), eu(0x9C, 0)].concat();
        let mut cp = t.codec_private.clone();
        let id = match IDS.iter().find(|x| x.1 == t.codec && t.codec != Unknown) {
            Some(x) => x.0,
            None if t.video => {
                let f = vfw_fourcc(t).ok_or(Error::Unsupported)?;
                cp = [&bitmap_info(t, f)[..], &cp].concat();
                "V_MS/VFW/FOURCC"
            }
            None => return Err(Error::Unsupported),
        };
        e.extend(es(0x86, id));
        if !cp.is_empty() {
            e.extend(el(0x63A2, &cp));
        }
        if !t.lang.is_empty() {
            e.extend(es(0x22B59C, &t.lang));
        }
        if t.codec == Opus {
            e.extend(eu(0x56AA, delay(t) as u64 * 1_000_000));
            e.extend(eu(0x56BB, 80_000_000));
        }
        if t.video {
            e.extend(el(0xE0, &[eu(0xB0, t.w as u64), eu(0xBA, t.h as u64)].concat()));
        } else {
            let mut a = [el(0xB5, &(t.rate as f64).to_bits().to_be_bytes()), eu(0x9F, t.channels as u64)].concat();
            if t.bits > 0 {
                a.extend(eu(0x6264, t.bits as u64));
            }
            e.extend(el(0xE1, &a));
        }
        te.extend(el(0xAE, &e));
    }
    // cluster: nuovo a ogni chiave video, oltre 5 s o 5 MiB, o quando il tempo relativo esce da i16
    let has_video = tracks.iter().any(|t| t.video);
    let (mut clusters, mut cur, mut tc) = (Vec::new(), Vec::new(), 0i64);
    let mut cues: Vec<(i64, usize, usize)> = Vec::new();
    let mut dur = 0i64;
    for &i in &order {
        let p = &packets[i];
        let k = find(tracks, p.track)?;
        let t = &tracks[k];
        let ms = rescale(p.pts, t.timescale, 1000) + delay(t);
        let vkey = t.video && p.key;
        if cur.is_empty() || vkey || !(-32768..=32767).contains(&(ms - tc)) || ms - tc > 5000 || cur.len() > 5 << 20 {
            if !cur.is_empty() {
                clusters.extend(el(CLUSTER, &core::mem::take(&mut cur)));
            }
            tc = ms.max(0);
            cur = eu(0xE7, tc as u64);
            if !has_video {
                cues.push((tc, k, clusters.len()));
            }
        }
        if vkey {
            cues.push((ms.max(0), k, clusters.len()));
        }
        let rel = i16::try_from(ms - tc).map_err(|_| Error::Unsupported)?;
        let mut b = vec![0x80 | (k as u8 + 1)];
        b.extend(rel.to_be_bytes());
        b.push(if p.key || !t.video { 0x80 } else { 0 });
        b.extend(&p.data);
        cur.extend(el(0xA3, &b));
        dur = dur.max(ms);
    }
    if !cur.is_empty() {
        clusters.extend(el(CLUSTER, &cur));
    }
    if tracks.len() > 126 {
        return Err(Error::Unsupported);
    }
    let mut info = [eu(0x2AD7B1, 1_000_000), es(0x4D80, "prisma"), es(0x5741, "prisma"), el(0x4489, &(dur as f64).to_bits().to_be_bytes())].concat();
    if !meta.title.is_empty() {
        info.extend(es(0x7BA9, &meta.title));
    }
    let info = el(INFO, &info);
    let tracks_el = el(TRACKS, &te);
    let tags = if meta.is_empty() {
        vec![]
    } else {
        let mut tag = el(0x63C0, &eu(0x68CA, 50));
        for (k, s) in meta.fields().into_iter().filter(|f| !f.1.is_empty()) {
            tag.extend(el(0x67C8, &[es(0x45A3, k), es(0x4487, s)].concat()));
        }
        el(TAGS, &el(0x7373, &tag))
    };
    let seek = |pos: &[(u32, u64)]| {
        let s: Vec<u8> = pos.iter().flat_map(|&(id, p)| el(0x4DBB, &[el(0x53AB, &id.to_be_bytes()), el(0x53AC, &p.to_be_bytes())].concat())).collect();
        el(SEEKHEAD, &s)
    };
    let mut ids = vec![INFO, TRACKS, CUES];
    if !tags.is_empty() {
        ids.push(TAGS);
    }
    let sh = seek(&ids.iter().map(|&i| (i, 0)).collect::<Vec<_>>()).len();
    let pre = sh + info.len() + tracks_el.len() + tags.len();
    let cue: Vec<u8> = cues
        .iter()
        .flat_map(|&(t, k, c)| el(0xBB, &[eu(0xB3, t as u64), el(0xB7, &[eu(0xF7, k as u64 + 1), eu(0xF1, (pre + c) as u64)].concat())].concat()))
        .collect();
    let at = |id| match id {
        INFO => sh,
        TRACKS => sh + info.len(),
        TAGS => sh + info.len() + tracks_el.len(),
        _ => pre + clusters.len(),
    } as u64;
    let body = [seek(&ids.iter().map(|&i| (i, at(i))).collect::<Vec<_>>()), info, tracks_el, tags, clusters, el(CUES, &cue)].concat();
    let doc = if webm { "webm" } else { "matroska" };
    let mut v = el(0x1A45_DFA3, &[eu(0x4286, 1), eu(0x42F7, 1), eu(0x42F2, 4), eu(0x42F3, 8), es(0x4282, doc), eu(0x4287, 4), eu(0x4285, 2)].concat());
    v.extend(SEGMENT.to_be_bytes());
    v.push(1);
    v.extend(&(body.len() as u64).to_be_bytes()[1..]);
    v.extend(body);
    Ok(v)
}
