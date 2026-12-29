//! ISO BMFF: MP4, MOV, M4A. Lettura dalle tabelle `stbl` (stsz/stz2, stsc, stco/co64,
//! stts, ctts, stss) con le edit list semplici (ritardo iniziale e media_time), senza
//! caricare `mdat`: il cursore avanza traccia per traccia nell'ordine dei byte.
//! Scrittura "faststart": `moov` prima di `mdat`, co64 se serve, ctts ed edit list
//! quando i tempi lo richiedono. Non gestiti: MP4 frammentati (`moof`), più `stsd` per traccia.
use crate::timecode::Timecode;
use super::*;
use alloc::vec;

/// Scatole figlie: (tipo, contenuto). Si ferma alla prima misura impossibile.
pub(crate) fn boxes(b: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    let mut p = 0usize;
    core::iter::from_fn(move || {
        if p + 8 > b.len() {
            return None;
        }
        let (mut n, mut h) = (be(b, p, 4) as usize, 8);
        if n == 1 {
            (n, h) = (be(b, p + 8, 8) as usize, 16);
        } else if n == 0 {
            n = b.len() - p;
        }
        if n < h || p + h > b.len() {
            return None;
        }
        let r = (tag4(b, p + 4), &b[p + h..p.saturating_add(n).min(b.len())]);
        p = p.saturating_add(n);
        Some(r)
    })
}

fn child<'a>(b: &'a [u8], t: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(b).find(|x| &x.0 == t).map(|x| x.1)
}

fn path<'a>(mut b: &'a [u8], p: &[&[u8; 4]]) -> Option<&'a [u8]> {
    for t in p {
        b = child(b, t)?;
    }
    Some(b)
}

/// Una traccia in lettura: tabelle e posizione del cursore.
#[derive(Default)]
struct Trak {
    id: u32,
    count: u32,
    fixed: u32,
    sizes: Vec<u32>,
    chunks: Vec<u64>,
    stsc: Vec<(u32, u32)>,
    stts: Vec<(u32, u32)>,
    ctts: Vec<(u32, i32)>,
    stss: Option<Vec<u32>>,
    shift: i64,
    /// PCM: byte per fotogramma; un pacchetto per chunk invece che per campione.
    pcm: u32,
    // cursore
    s: u32,
    chunk: usize,
    sc: usize,
    left: u32,
    off: u64,
    dts: i64,
    tt: usize,
    tt_left: u32,
    ct: usize,
    ct_left: u32,
    ss: usize,
}

pub struct Cursor {
    t: Vec<Trak>,
}

/// Tabella di una full box: `n` voci da `w` byte dopo versione, flag e conteggio.
fn table(b: &[u8], skip: usize, w: usize) -> impl Iterator<Item = &[u8]> {
    let n = be(b, skip - 4, 4) as usize;
    b.get(skip..).unwrap_or(&[]).chunks_exact(w).take(n)
}

pub(super) fn open(f: File, read: &mut ReadAt) -> Result<(Vec<Track>, Meta, Option<Timecode>, Cursor)> {
    let mut off = 0;
    let moov = loop {
        let h = fetch(read, f, off, (f.len - off).min(16) as usize)?;
        let (mut n, mut hl) = (be(&h, 0, 4), 8);
        if n == 1 {
            (n, hl) = (be(&h, 8, 8), 16);
        } else if n == 0 {
            n = f.len - off;
        }
        if n < hl || h.len() < 8 {
            return Err(Error::Corrupt);
        }
        if &h[4..8] == b"moov" {
            break fetch(read, f, off + hl, (n - hl) as usize)?;
        }
        off = off.checked_add(n).filter(|&o| o + 8 <= f.len).ok_or(Error::Corrupt)?;
    };
    // le tabelle prendono al più il doppio, le configurazioni dei codec altrettanto di ciò che c'è scritto
    f.free.need(3 * moov.len())?;
    let mvhd = child(&moov, b"mvhd").ok_or(Error::Corrupt)?;
    let movie_ts = if be(mvhd, 0, 1) == 1 { be(mvhd, 20, 4) } else { be(mvhd, 12, 4) } as u32;
    let mut meta = Meta::default();
    if let Some(u) = child(&moov, b"udta") {
        for (ty, d) in boxes(u) {
            match ty {
                [0xA9, ..] => set(&mut meta, &ty, d.get(4..4 + be(d, 0, 2) as usize).unwrap_or(&[])),
                _ if &ty == b"meta" => ilst(d).for_each(|(ty, x)| set(&mut meta, &ty, x)),
                _ => {}
            }
        }
    }
    if let Some(m) = child(&moov, b"meta") {
        ilst(m).for_each(|(ty, x)| set(&mut meta, &ty, x));
    }
    let (mut tracks, mut traks) = (Vec::new(), Vec::new());
    for (_, b) in boxes(&moov).filter(|x| &x.0 == b"trak").take(MOST) {
        if let Some((t, k)) = trak(b, movie_ts, f.free) {
            tracks.push(t);
            traks.push(k);
        }
    }
    if let (Some((delay, long)), [t], [k]) = (smpb(&moov), &mut tracks[..], &mut traks[..]) {
        if t.codec == Codec::Aac && t.timescale == t.rate {
            k.shift = if k.shift == 0 { delay } else { k.shift };
            t.end = Some(long);
        }
    }
    let time = boxes(&moov).filter(|x| &x.0 == b"trak").find_map(|(_, b)| timecode(b, f, read));
    Ok((tracks, meta, time, Cursor { t: traks }))
}

/// Il numero del primo fotogramma, da una traccia `tmcd`.
fn timecode(trak: &[u8], f: File, read: &mut ReadAt) -> Option<Timecode> {
    let stbl = path(trak, &[b"mdia", b"minf", b"stbl"])?;
    let (_, e) = boxes(child(stbl, b"stsd")?.get(8..)?).next().filter(|x| &x.0 == b"tmcd")?;
    let at = child(stbl, b"stco").map(|d| be(d, 8, 4)).or(child(stbl, b"co64").map(|d| be(d, 8, 8)))?;
    let (num, den) = (be(e, 16, 4) as u32, be(e, 20, 4) as u32);
    let frame = be(&fetch(read, f, at, 4).ok()?, 0, 4) as u32;
    (num > 0 && den > 0).then_some(Timecode { frame, rate: (num, den), drop: be(e, 12, 4) & 1 == 1 })
}

const ILST: [(&[u8; 4], &str); 6] = [(b"\xa9nam", "TITLE"), (b"\xa9ART", "ARTIST"), (b"\xa9alb", "ALBUM"), (b"\xa9day", "DATE"), (b"\xa9cmt", "COMMENT"), (b"\xa9gen", "GENRE")];

fn set(m: &mut Meta, ty: &[u8; 4], s: &[u8]) {
    if let Some((_, k)) = ILST.iter().find(|x| x.0 == ty) {
        m.set(k, &text(s));
    }
}

/// Le voci di `meta` con `ilst` (iTunes); quella di QuickTime non ha versione e flag.
fn ilst(d: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    let d = if &tag4(d, 4) == b"hdlr" { d } else { d.get(4..).unwrap_or(&[]) };
    child(d, b"ilst").into_iter().flat_map(boxes).filter_map(|(ty, item)| Some((ty, child(item, b"data")?.get(8..)?)))
}

/// Numero del brano, del disco e copertina, dalle voci di iTunes.
pub(crate) fn album(b: &[u8]) -> (u32, u32, Option<Vec<u8>>) {
    let mut r = (0, 0, None);
    let moov = child(b, b"moov").unwrap_or(&[]);
    for (ty, d) in path(moov, &[b"udta", b"meta"]).into_iter().chain(child(moov, b"meta")).flat_map(ilst) {
        match &ty {
            b"trkn" => r.0 = be(d, 2, 2) as u32,
            b"disk" => r.1 = be(d, 2, 2) as u32,
            b"covr" if r.2.is_none() => r.2 = Some(d.to_vec()),
            _ => {}
        }
    }
    r
}

fn trak(b: &[u8], movie_ts: u32, free: Free) -> Option<(Track, Trak)> {
    let tkhd = child(b, b"tkhd")?;
    let mdia = child(b, b"mdia")?;
    let mdhd = child(mdia, b"mdhd")?;
    let stbl = path(mdia, &[b"minf", b"stbl"])?;
    let v1 = be(mdhd, 0, 1) == 1;
    let (ts, dur, lang) = if v1 { (be(mdhd, 20, 4), be(mdhd, 24, 8), be(mdhd, 32, 2)) } else { (be(mdhd, 12, 4), be(mdhd, 16, 4), be(mdhd, 20, 2)) };
    let video = match &tag4(child(mdia, b"hdlr")?, 8) {
        b"vide" => true,
        b"soun" => false,
        _ => return None,
    };
    let mut t = Track { id: be(tkhd, if be(tkhd, 0, 1) == 1 { 20 } else { 12 }, 4) as u32, video, timescale: ts as u32, ..Default::default() };
    t.duration_ms = dur.saturating_mul(1000).checked_div(ts).unwrap_or(0);
    // la matrice dice dove va a finire l'asse orizzontale: a destra, in basso, a sinistra o in alto
    let m = |k: usize| be(tkhd, if be(tkhd, 0, 1) == 1 { 52 } else { 40 } + 4 * k, 4) as i32;
    t.turns = match (m(0).signum(), m(1).signum(), m(4).signum()) {
        (0, 1, 0) => 1,
        (-1, 0, -1) => 2,
        (0, -1, 0) => 3,
        _ => 0,
    };
    if lang != 0 && lang != 0x7FFF {
        t.lang = (0..3).map(|i| ((lang >> (10 - 5 * i) & 31) as u8 + 0x60) as char).collect();
    }
    let (ty, e) = boxes(child(stbl, b"stsd")?.get(8..)?).next()?;
    let pcm = entry(ty, e, &mut t);
    let mut k = Trak { id: t.id, ..Default::default() };
    for (ty, d) in boxes(stbl) {
        match &ty {
            b"stsz" => {
                (k.fixed, k.count) = (be(d, 4, 4) as u32, be(d, 8, 4) as u32);
                if k.fixed == 0 {
                    k.sizes = table(d, 12, 4).map(|x| be(x, 0, 4) as u32).collect();
                }
            }
            b"stz2" => {
                let bits = Some(be(d, 7, 1) as usize).filter(|b| matches!(b, 4 | 8 | 16))?;
                let raw = d.get(12..).unwrap_or(&[]);
                k.count = be(d, 8, 4).min((raw.len() * 8 / bits) as u64) as u32;
                free.need(4 * k.count as usize).ok()?;
                k.sizes = (0..k.count as usize)
                    .map(|i| match bits {
                        4 => raw[i / 2] as u32 >> (4 - i % 2 * 4) & 15,
                        _ => be(raw, i * bits / 8, bits / 8) as u32,
                    })
                    .collect();
            }
            b"stco" => k.chunks = table(d, 8, 4).map(|x| be(x, 0, 4)).collect(),
            b"co64" => k.chunks = table(d, 8, 8).map(|x| be(x, 0, 8)).collect(),
            b"stsc" => k.stsc = table(d, 8, 12).map(|x| (be(x, 0, 4) as u32, be(x, 4, 4) as u32)).collect(),
            b"stts" => k.stts = table(d, 8, 8).map(|x| (be(x, 0, 4) as u32, be(x, 4, 4) as u32)).collect(),
            b"ctts" => k.ctts = table(d, 8, 8).map(|x| (be(x, 0, 4) as u32, be(x, 4, 4) as i32)).collect(),
            b"stss" => k.stss = Some(table(d, 8, 4).map(|x| be(x, 0, 4) as u32).collect()),
            _ => {}
        }
    }
    if k.fixed == 0 {
        k.count = k.count.min(k.sizes.len() as u32);
    }
    if pcm > 0 && k.stts.iter().all(|x| x.1 == 1) {
        k.pcm = pcm;
    }
    // edit list: ritardi iniziali vuoti e poi il punto del media da cui partire
    if let Some(el) = path(b, &[b"edts", b"elst"]) {
        let w = if be(el, 0, 1) == 1 { 8 } else { 4 };
        let mut empty = 0i64;
        for e in table(el, 8, 2 * w + 4) {
            let mt = be(e, w, w) as i64;
            let mt = if w == 4 { mt as i32 as i64 } else { mt };
            if mt == -1 {
                empty = empty.wrapping_add(be(e, 0, w) as i64);
            } else {
                let empty = rescale(empty, movie_ts, t.timescale);
                k.shift = mt.wrapping_sub(empty);
                let long = be(e, 0, w) as i64;
                // Contata con un orologio grosso non dice a che campione.
                if long > 0 && movie_ts >= t.timescale {
                    t.end = Some(rescale(long, movie_ts, t.timescale).wrapping_add(empty));
                }
                break;
            }
        }
    }
    let all = k.stts.iter().fold(0i64, |n, x| n.saturating_add(x.0 as i64 * x.1 as i64)).wrapping_sub(k.shift);
    if !t.video && !k.stts.is_empty() {
        t.end = Some(t.end.map_or(all, |e| e.min(all)));
    }
    Some((t, k))
}

/// Quanti campioni aggiunge iTunes davanti al suono, e quanti sono quelli veri (`iTunSMPB`).
fn smpb(moov: &[u8]) -> Option<(i64, i64)> {
    let m = path(moov, &[b"udta", b"meta"])?;
    let il = child(if &tag4(m, 4) == b"hdlr" { m } else { m.get(4..)? }, b"ilst")?;
    let x = boxes(il).filter(|x| &x.0 == b"----").find(|x| child(x.1, b"name").is_some_and(|n| n.ends_with(b"iTunSMPB")))?.1;
    let mut n = core::str::from_utf8(child(x, b"data")?.get(8..)?).ok()?.split_ascii_whitespace().map(|h| i64::from_str_radix(h, 16));
    let (delay, long) = (n.nth(1)?.ok()?, n.nth(1)?.ok()?);
    (long > 0).then_some((delay, long))
}

/// Voce di `stsd`: codec e parametri; ritorna i byte per fotogramma se è PCM.
fn entry(ty: [u8; 4], b: &[u8], t: &mut Track) -> u32 {
    use Codec::*;
    t.tag = ty;
    let kids;
    let mut flags = 0;
    if t.video {
        (t.w, t.h, t.bits) = (be(b, 24, 2) as u32, be(b, 26, 2) as u32, be(b, 74, 2) as u16);
        kids = b.get(78..).unwrap_or(&[]);
    } else {
        (t.channels, t.bits, t.rate) = (be(b, 16, 2) as u16, be(b, 18, 2) as u16, (be(b, 24, 4) >> 16) as u32);
        kids = match be(b, 8, 2) {
            1 => b.get(44..),
            2 => {
                (t.rate, t.channels, t.bits) = (f64::from_bits(be(b, 32, 8)) as u32, be(b, 40, 4) as u16, be(b, 48, 4) as u16);
                flags = be(b, 52, 4);
                b.get(64..)
            }
            _ => b.get(28..),
        }
        .unwrap_or(&[]);
    }
    let mut little = match &ty {
        b"sowt" | b"raw " => true,
        b"lpcm" => flags & 2 == 0,
        _ => false,
    };
    t.codec = match &ty {
        b"avc1" | b"avc3" => H264,
        b"hvc1" | b"hev1" => H265,
        b"vp08" => Vp8,
        b"vp09" => Vp9,
        b"av01" => Av1,
        b"apco" | b"apcs" | b"apcn" | b"apch" | b"ap4h" | b"ap4x" => Prores,
        b"mp4v" => Mpeg4,
        b"jpeg" | b"mjpa" | b"mjpb" => Mjpeg,
        b"png " => Png,
        b"hkv1" => Hkv,
        b"raw " if t.video => Raw,
        b"mp4a" => Aac,
        b"alac" => Alac,
        b".mp3" => Mp3,
        b"Opus" => Opus,
        b"fLaC" => Flac,
        b"ac-3" => Ac3,
        b"ec-3" => Eac3,
        b"sowt" | b"twos" | b"raw " | b"in24" | b"in32" | b"ipcm" | b"lpcm" => Pcm,
        _ => Unknown,
    };
    if t.codec == Raw {
        t.tag = [b'R', b'G', b'B', t.bits as u8];
    }
    let wave = child(kids, b"wave").unwrap_or(&[]);
    for (k, d) in boxes(kids).chain(boxes(wave)) {
        match &k {
            b"avcC" | b"hvcC" | b"av1C" | b"vpcC" => t.codec_private = d.to_vec(),
            b"esds" => {
                let (obj, dsi) = esds(d);
                t.codec_private = dsi.to_vec();
                t.codec = match obj {
                    0x40 | 0x66..=0x68 => Aac,
                    0x69 | 0x6B => Mp3,
                    0x20 => Mpeg4,
                    0x21 => H264,
                    0x6C => Mjpeg,
                    0x60..=0x65 => Mpeg2,
                    0xDD => Vorbis,
                    _ => t.codec,
                };
            }
            b"dOps" => {
                let mut h = b"OpusHead\x01".to_vec();
                h.push(be(d, 1, 1) as u8);
                h.extend((be(d, 2, 2) as u16).to_le_bytes());
                h.extend((be(d, 4, 4) as u32).to_le_bytes());
                h.extend((be(d, 8, 2) as u16).to_le_bytes());
                h.extend(d.get(10..).unwrap_or(&[]));
                t.codec_private = h;
                t.rate = 48000;
            }
            b"alac" if t.codec == Alac => t.codec_private = d.get(4..).unwrap_or(&[]).to_vec(),
            b"dfLa" => t.codec_private = [b"fLaC", d.get(4..).unwrap_or(&[])].concat(),
            b"pcmC" => little = be(d, 4, 1) & 1 == 1,
            b"enda" => little = be(d, 0, 2) == 1,
            _ => {}
        }
    }
    if t.codec != Pcm {
        return 0;
    }
    if matches!(&ty, b"in24" | b"in32") {
        t.bits = if &ty == b"in24" { 24 } else { 32 };
    }
    if flags & 1 == 1 || &ty == b"fl32" {
        t.codec = if little { PcmF32 } else { Unknown };
    } else if !little {
        t.codec = PcmBe;
    }
    t.channels as u32 * t.bits.div_ceil(8) as u32
}

/// esds: tipo di oggetto e DecoderSpecificInfo.
fn esds(d: &[u8]) -> (u8, &[u8]) {
    let (mut p, mut obj) = (4, 0);
    while p + 2 <= d.len() {
        let tag = d[p];
        let (mut n, mut q) = (0usize, p + 1);
        for _ in 0..4 {
            let Some(&c) = d.get(q) else { return (obj, &[]) };
            n = n << 7 | (c & 0x7F) as usize;
            q += 1;
            if c & 0x80 == 0 {
                break;
            }
        }
        p = match tag {
            3 => {
                let f = be(d, q + 2, 1);
                q + 3 + if f & 0x80 != 0 { 2 } else { 0 } + if f & 0x40 != 0 { 1 + be(d, q + 3, 1) as usize } else { 0 } + if f & 0x20 != 0 { 2 } else { 0 }
            }
            4 => {
                obj = be(d, q, 1) as u8;
                q + 13
            }
            5 => return (obj, d.get(q..q.saturating_add(n).min(d.len())).unwrap_or(&[])),
            _ => q.saturating_add(n),
        };
    }
    (obj, &[])
}

impl Trak {
    /// Da capo.
    fn rewind(&mut self) {
        (self.s, self.chunk, self.sc, self.left, self.off, self.dts) = (0, 0, 0, 0, 0, 0);
        (self.tt, self.tt_left, self.ct, self.ct_left, self.ss) = (0, 0, 0, 0, 0);
    }

    /// Offset del prossimo campione (carica il chunk se serve).
    fn peek(&mut self) -> Option<u64> {
        if self.s >= self.count {
            return None;
        }
        while self.left == 0 {
            let c = self.chunk;
            let off = *self.chunks.get(c)?;
            while self.sc + 1 < self.stsc.len() && self.stsc[self.sc + 1].0 as usize <= c + 1 {
                self.sc += 1;
            }
            (self.left, self.off, self.chunk) = (self.stsc.get(self.sc).map_or(0, |e| e.1), off, c + 1);
        }
        Some(self.off)
    }

    /// Il campione (o, per il PCM, il chunk): offset, misura, dts, scarto pts, chiave.
    fn take(&mut self) -> (u64, u64, i64, i64, bool) {
        let n = if self.pcm > 0 { self.left.min(self.count - self.s) } else { 1 };
        let size = match (self.pcm, self.fixed) {
            (0, 0) => self.sizes[self.s as usize] as u64,
            (0, f) => f as u64,
            (b, _) => n as u64 * b as u64,
        };
        let (off, dts, s) = (self.off, self.dts, self.s + 1);
        self.off = self.off.wrapping_add(size);
        self.left -= n;
        self.s += n;
        let mut todo = n;
        while todo > 0 {
            if self.tt_left == 0 {
                let Some(&(c, _)) = self.stts.get(self.tt) else { break };
                (self.tt_left, self.tt) = (c, self.tt + 1);
                continue;
            }
            let k = todo.min(self.tt_left);
            self.dts = self.dts.wrapping_add((k as i64).wrapping_mul(self.stts[self.tt - 1].1 as i64));
            (self.tt_left, todo) = (self.tt_left - k, todo - k);
        }
        while self.ct_left == 0 && self.ct < self.ctts.len() {
            (self.ct_left, self.ct) = (self.ctts[self.ct].0, self.ct + 1);
        }
        let cto = if self.ct_left > 0 && self.pcm == 0 {
            self.ct_left -= 1;
            self.ctts[self.ct - 1].1 as i64
        } else {
            0
        };
        let key = self.stss.as_ref().is_none_or(|v| {
            while self.ss < v.len() && v[self.ss] < s {
                self.ss += 1;
            }
            v.get(self.ss) == Some(&s)
        });
        (off, size, dts, cto, key)
    }
}

impl Cursor {
    /// D'ora in poi solo la traccia `id`.
    pub(super) fn only(&mut self, id: u32) {
        self.t.retain(|t| t.id == id);
    }

    /// Porta ogni traccia all'ultimo campione chiave che si vede entro `ms` (il primo, se non ce n'è): solo tabelle, il file
    /// non si legge.
    pub(super) fn seek(&mut self, scale: impl Fn(u32) -> u32, ms: u64) {
        for t in &mut self.t {
            let to = (ms as i128 * scale(t.id) as i128 / 1000).min(1 << 60) as i64;
            let mut walk = |stop: Option<u32>| {
                t.rewind();
                let mut best = 0;
                while stop.is_none_or(|s| t.s < s) && t.peek().is_some() {
                    let s = t.s;
                    let (.., dts, cto, key) = t.take();
                    if stop.is_none() && dts.wrapping_sub(t.shift) > to {
                        break;
                    }
                    if key && dts.wrapping_add(cto).wrapping_sub(t.shift) <= to {
                        best = s;
                    }
                }
                best
            };
            let best = walk(None);
            walk(Some(best));
        }
    }

    /// Il prossimo pacchetto in ordine di file: dove sta.
    pub(super) fn place(&mut self) -> Option<Place> {
        let mut best: Option<(usize, u64)> = None;
        for (k, t) in self.t.iter_mut().enumerate() {
            if let Some(o) = t.peek() {
                if best.is_none_or(|b| o < b.1) {
                    best = Some((k, o));
                }
            }
        }
        let t = &mut self.t[best?.0];
        let (off, size, dts, cto, key) = t.take();
        Some(Place { track: t.id, pts: dts.wrapping_add(cto).wrapping_sub(t.shift), dts: dts.wrapping_sub(t.shift), key, off, len: usize::try_from(size).unwrap_or(usize::MAX) })
    }

    pub(super) fn next(&mut self, f: File, read: &mut ReadAt) -> Result<Option<Packet>> {
        let Some(p) = self.place() else { return Ok(None) };
        match fetch(read, f, p.off, p.len) {
            // file troncato: finisce qui
            Err(Error::Eof) => Ok(None),
            d => Ok(Some(Packet { track: p.track, pts: p.pts, dts: p.dts, key: p.key, data: d? })),
        }
    }
}

// ---------------------------------------------------------------- scrittura

fn bx(t: &[u8], parts: &[&[u8]]) -> Vec<u8> {
    let n = 8 + parts.iter().map(|p| p.len()).sum::<usize>();
    let mut v = Vec::with_capacity(n);
    v.extend((n as u32).to_be_bytes());
    v.extend(t);
    parts.iter().for_each(|p| v.extend_from_slice(p));
    v
}

fn full(t: &[u8], ver: u8, flags: u32, parts: &[&[u8]]) -> Vec<u8> {
    bx(t, &[&((ver as u32) << 24 | flags).to_be_bytes(), &parts.concat()])
}

fn u32s(xs: &[u32]) -> Vec<u8> {
    xs.iter().flat_map(|x| x.to_be_bytes()).collect()
}

/// Descrittore MPEG-4 con la lunghezza su 4 byte.
fn desc(tag: u8, body: &[u8]) -> Vec<u8> {
    let n = body.len() as u32;
    [&[tag, 0x80 | (n >> 21 & 0x7F) as u8, 0x80 | (n >> 14 & 0x7F) as u8, 0x80 | (n >> 7 & 0x7F) as u8, (n & 0x7F) as u8], body].concat()
}

fn esds_box(id: u32, obj: u8, video: bool, dsi: &[u8]) -> Vec<u8> {
    let mut dc = vec![obj, if video { 0x11 } else { 0x15 }, 0, 0, 0];
    dc.extend([0; 8]);
    if !dsi.is_empty() {
        dc.extend(desc(5, dsi));
    }
    let es = [&(id as u16).to_be_bytes()[..], &[0], &desc(4, &dc), &desc(6, &[2])].concat();
    full(b"esds", 0, 0, &[&desc(3, &es)])
}

const MATRIX: [u32; 9] = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000];

fn sample_entry(t: &Track, id: u32) -> Result<Vec<u8>> {
    use Codec::*;
    let cp = &t.codec_private[..];
    // configurazione obbligatoria del decoder
    let need = |b: &[u8], ty: &[u8; 4]| if b.is_empty() { Err(Error::Corrupt) } else { Ok(bx(ty, &[b])) };
    if t.video {
        let (ty, kid): (&[u8; 4], Vec<u8>) = match t.codec {
            H264 => (b"avc1", need(cp, b"avcC")?),
            H265 => (b"hvc1", need(cp, b"hvcC")?),
            Av1 => (b"av01", need(cp, b"av1C")?),
            Vp8 | Vp9 => {
                let def = [1, 0, 0, 0, 0, 10, 0x82, 2, 2, 2, 0, 0];
                (if t.codec == Vp8 { b"vp08" } else { b"vp09" }, bx(b"vpcC", &[if cp.is_empty() { &def } else { cp }]))
            }
            Mpeg4 => (b"mp4v", esds_box(id, 0x20, true, cp)),
            Mjpeg => (b"jpeg", vec![]),
            Png => (b"png ", vec![]),
            Raw if t.tag == *b"RGB\x18" => (b"raw ", vec![]),
            Hkv => (b"hkv1", bx(b"hkvC", &[cp])),
            // come li scrive il codificatore di Avid: gamma ridotta e profilo; e per tutti gli altri, BT.709
            Dnx if cp.len() == 4 => {
                let aclr = bx(b"ACLR", &[b"ACLR0001", &u32s(&[1, 0])]);
                (b"AVdh", [aclr, bx(b"ADHR", &[b"0001", cp, &u32s(&[0, 1, 0, 0])]), bx(b"colr", &[b"nclc", &[0, 1, 0, 1, 0, 1]])].concat())
            }
            Dnx => (b"AVdh", vec![]),
            _ => return Err(Error::Unsupported),
        };
        let mut v = vec![0; 6];
        v.extend([0, 1]);
        v.extend([0; 16]);
        v.extend((t.w as u16).to_be_bytes());
        v.extend((t.h as u16).to_be_bytes());
        v.extend(u32s(&[0x0048_0000, 0x0048_0000, 0]));
        v.extend(1u16.to_be_bytes());
        v.extend([0; 32]);
        v.extend([0, 24, 0xFF, 0xFF]);
        return Ok(bx(ty, &[&v, &kid]));
    }
    let (ty, kid): (&[u8; 4], Vec<u8>) = match t.codec {
        Aac if !cp.is_empty() => (b"mp4a", esds_box(id, 0x40, false, cp)),
        Mp3 => (b"mp4a", esds_box(id, 0x6B, false, &[])),
        Opus if cp.starts_with(b"OpusHead") && cp.len() >= 19 => {
            let mut d = vec![0, cp[9]];
            d.extend((le(cp, 10, 2) as u16).to_be_bytes());
            d.extend((le(cp, 12, 4) as u32).to_be_bytes());
            d.extend((le(cp, 16, 2) as u16).to_be_bytes());
            d.extend(&cp[18..]);
            (b"Opus", bx(b"dOps", &[&d]))
        }
        Flac if cp.starts_with(b"fLaC") => (b"fLaC", full(b"dfLa", 0, 0, &[&cp[4..]])),
        Pcm if t.bits == 24 => (b"in24", bx(b"wave", &[&bx(b"frma", &[b"in24"]), &bx(b"enda", &[&[0, 1]]), &[0, 0, 0, 8, 0, 0, 0, 0]])),
        Pcm if t.bits > 8 => (b"sowt", vec![]),
        PcmBe => (b"twos", vec![]),
        _ => return Err(Error::Unsupported),
    };
    let bits = if matches!(t.codec, Pcm | PcmBe) { t.bits } else { 16 };
    let rate = if t.codec == Opus { 48000 } else { t.rate };
    // oltre i 16 bit QuickTime vuole la seconda forma: dice 16, e le misure vere stanno in fondo
    let piu = if ty == b"in24" { u32s(&[1, 3, 3 * t.channels as u32, 2]) } else { vec![] };
    let mut v = vec![0; 6];
    v.extend([0, 1]);
    v.extend([0, !piu.is_empty() as u8, 0, 0, 0, 0, 0, 0]);
    v.extend(t.channels.to_be_bytes());
    v.extend((if piu.is_empty() { bits } else { 16 }).to_be_bytes());
    v.extend([0; 4]);
    v.extend((if rate < 65536 { rate << 16 } else { 0 }).to_be_bytes());
    Ok(bx(ty, &[&v, &piu, &kid]))
}

/// Valori consecutivi uguali → (ripetizioni, valore).
fn runs<T: PartialEq + Copy>(xs: impl Iterator<Item = T>) -> Vec<(u32, T)> {
    let mut r: Vec<(u32, T)> = Vec::new();
    for x in xs {
        match r.last_mut() {
            Some(l) if l.1 == x => l.0 += 1,
            _ => r.push((1, x)),
        }
    }
    r
}

/// MP4 faststart (moov prima di mdat). I pacchetti di ogni traccia in ordine di decodifica.
pub fn mux(tracks: &[Track], packets: &[Packet], meta: &Meta) -> Result<Vec<u8>> {
    mux_with(tracks, packets, meta, false, None)
}

/// MOV di QuickTime, con la traccia timecode se `time` c'è: è ciò che chiedono i montaggi e chi fa il suono.
pub fn mov(tracks: &[Track], packets: &[Packet], meta: &Meta, time: Option<Timecode>) -> Result<Vec<u8>> {
    mux_with(tracks, packets, meta, false, Some(time))
}

/// `co64`: offset a 64 bit anche se non servono (per le prove).
pub(crate) fn mux_with(tracks: &[Track], packets: &[Packet], meta: &Meta, co64: bool, mov: Option<Option<Timecode>>) -> Result<Vec<u8>> {
    let order: Vec<&Packet> = interleave(tracks, packets)?.into_iter().map(|i| &packets[i]).collect();
    let places: Vec<Place> = order.iter().map(|p| Place { track: p.track, pts: p.pts, dts: p.dts, key: p.key, off: 0, len: p.data.len() }).collect();
    let mut v = head_with(tracks, &places, meta, co64, mov)?;
    v.reserve_exact(places.iter().map(|p| p.len).sum());
    order.iter().for_each(|p| v.extend(&p.data));
    Ok(v)
}

/// Tutto ciò che sta prima dei pacchetti, che vanno messi dietro nell'ordine di `places` (`off` non conta): chi esporta un
/// film lungo li scrive man mano, senza tenerli in memoria. `mov` come in [`mov`]; `None` = MP4.
pub fn head(tracks: &[Track], places: &[Place], meta: &Meta, mov: Option<Option<Timecode>>) -> Result<Vec<u8>> {
    head_with(tracks, places, meta, false, mov)
}

fn head_with(tracks: &[Track], places: &[Place], meta: &Meta, co64: bool, mov: Option<Option<Timecode>>) -> Result<Vec<u8>> {
    let time = mov.flatten().filter(|_| tracks.iter().any(|t| t.video));
    const MOVIE: u32 = 1000;
    let n = tracks.len();
    let pcm: Vec<u32> = tracks.iter().map(|t| if matches!(t.codec, Codec::Pcm | Codec::PcmBe) { t.channels as u32 * t.bits.div_ceil(8) as u32 } else { 0 }).collect();
    // chunk: (offset dentro mdat, campioni) per traccia; un chunk = pacchetti consecutivi
    let mut chunks: Vec<Vec<(u64, u32)>> = vec![vec![]; n];
    let mut mine: Vec<Vec<&Place>> = vec![vec![]; n];
    // il numero del primo fotogramma sta davanti ai pacchetti, quattro byte
    let (mut pos, mut last) = (if time.is_some() { 4 } else { 0 }, usize::MAX);
    for p in places {
        let k = find(tracks, p.track)?;
        let s = if pcm[k] > 0 { (p.len as u32 / pcm[k].max(1)).max(1) } else { 1 };
        match chunks[k].last_mut() {
            Some(c) if last == k && pcm[k] == 0 => c.1 += s,
            _ => chunks[k].push((pos, s)),
        }
        mine[k].push(p);
        (pos, last) = (pos + p.len as u64, k);
    }
    let big = co64 || pos + 1024 * 1024 > u32::MAX as u64;
    let mdat_head = if pos + 8 > u32::MAX as u64 { 16 } else { 8 };
    // gli id originali se validi (non nulli e distinti), altrimenti 1, 2, ...
    let ok = tracks.iter().enumerate().all(|(k, t)| t.id != 0 && tracks[..k].iter().all(|u| u.id != t.id));
    let ids: Vec<u32> = tracks.iter().enumerate().map(|(k, t)| if ok { t.id } else { k as u32 + 1 }).collect();
    let mut durs = vec![0i64; n];
    let build = |base: u64, durs: &mut Vec<i64>| -> Result<Vec<u8>> {
        let mut traks = Vec::new();
        for (k, t) in tracks.iter().enumerate() {
            let ps = &mine[k];
            let ts = if pcm[k] > 0 { t.rate.max(1) } else { t.timescale.max(1) };
            // dts mancanti o disordinati (es. da Matroska): i pts in ordine, spostati quanto basta
            let mut dts: Vec<i64> = ps.iter().map(|p| p.dts).collect();
            if dts.windows(2).any(|w| w[1] < w[0]) {
                dts = ps.iter().map(|p| p.pts).collect();
                dts.sort_unstable();
                let lag = ps.iter().zip(&dts).map(|(p, d)| p.pts - d).min().unwrap_or(0);
                dts.iter_mut().for_each(|d| *d += lag);
            }
            let (stts, total, first) = if pcm[k] > 0 {
                let f: u32 = chunks[k].iter().map(|c| c.1).sum();
                (vec![(f, 1u32)], f as i64, dts.first().map_or(0, |&d| rescale(d, t.timescale, ts)))
            } else {
                let d: Vec<u32> = dts.windows(2).map(|w| (w[1] - w[0]) as u32).collect();
                let tail = d.last().copied().unwrap_or(0);
                let total = d.iter().map(|&x| x as i64).sum::<i64>() + tail as i64;
                (runs(d.into_iter().chain((!ps.is_empty()).then_some(tail))), total, dts.first().copied().unwrap_or(0))
            };
            let mut stbl = full(b"stsd", 0, 0, &[&1u32.to_be_bytes(), &sample_entry(t, ids[k])?]);
            let tt: Vec<u32> = stts.iter().flat_map(|&(c, d)| [c, d]).collect();
            stbl.extend(full(b"stts", 0, 0, &[&u32s(&[stts.len() as u32]), &u32s(&tt)]));
            if pcm[k] == 0 && ps.iter().zip(&dts).any(|(p, &d)| p.pts != d) {
                let r = runs(ps.iter().zip(&dts).map(|(p, &d)| (p.pts - d) as i32));
                let neg = r.iter().any(|x| x.1 < 0);
                let e: Vec<u32> = r.iter().flat_map(|&(c, o)| [c, o as u32]).collect();
                stbl.extend(full(b"ctts", neg as u8, 0, &[&u32s(&[r.len() as u32]), &u32s(&e)]));
            }
            if pcm[k] == 0 && ps.iter().any(|p| !p.key) {
                let ks: Vec<u32> = ps.iter().enumerate().filter(|x| x.1.key).map(|x| x.0 as u32 + 1).collect();
                stbl.extend(full(b"stss", 0, 0, &[&u32s(&[ks.len() as u32]), &u32s(&ks)]));
            }
            let sc = runs(chunks[k].iter().map(|c| c.1));
            let mut e = Vec::new();
            let mut at = 1;
            for (c, s) in sc.iter() {
                e.extend(u32s(&[at, *s, 1]));
                at += c;
            }
            stbl.extend(full(b"stsc", 0, 0, &[&u32s(&[sc.len() as u32]), &e]));
            let sizes: Vec<u32> = ps.iter().map(|p| p.len as u32).collect();
            stbl.extend(if pcm[k] > 0 {
                full(b"stsz", 0, 0, &[&u32s(&[pcm[k], total as u32])])
            } else if sizes.windows(2).all(|w| w[0] == w[1]) && !sizes.is_empty() {
                full(b"stsz", 0, 0, &[&u32s(&[sizes[0], sizes.len() as u32])])
            } else {
                full(b"stsz", 0, 0, &[&u32s(&[0, sizes.len() as u32]), &u32s(&sizes)])
            });
            let offs = chunks[k].iter().map(|c| c.0 + base);
            stbl.extend(if big {
                full(b"co64", 0, 0, &[&u32s(&[chunks[k].len() as u32]), &offs.flat_map(|o| o.to_be_bytes()).collect::<Vec<_>>()])
            } else {
                full(b"stco", 0, 0, &[&u32s(&[chunks[k].len() as u32]), &offs.flat_map(|o| (o as u32).to_be_bytes()).collect::<Vec<_>>()])
            });
            let stbl = bx(b"stbl", &[&stbl]);
            let dinf = bx(b"dinf", &[&full(b"dref", 0, 0, &[&1u32.to_be_bytes(), &full(b"url ", 0, 1, &[])])]);
            let mh = if t.video { full(b"vmhd", 0, 1, &[&[0; 8]]) } else { full(b"smhd", 0, 0, &[&[0; 4]]) };
            let minf = bx(b"minf", &[&mh, &dinf, &stbl]);
            let l = t.lang.as_bytes();
            let lang = if l.len() == 3 && l.iter().all(|c| c.is_ascii_lowercase()) { l.iter().fold(0u16, |v, &c| v << 5 | (c - 0x60) as u16) } else { 0x55C4 };
            let mdhd = full(b"mdhd", 1, 0, &[&[0; 16], &ts.to_be_bytes(), &(total as u64).to_be_bytes(), &lang.to_be_bytes(), &[0, 0]]);
            let (hd, name): (&[u8; 4], &[u8]) = if t.video { (b"vide", b"VideoHandler\0") } else { (b"soun", b"SoundHandler\0") };
            let hdlr = full(b"hdlr", 0, 0, &[&[0; 4], hd, &[0; 12], name]);
            let mdia = bx(b"mdia", &[&mdhd, &hdlr, &minf]);
            // edit list: rende i tempi letti uguali a quelli scritti (dts iniziale ≠ 0)
            let dur = rescale(total, ts, MOVIE);
            let edts = match first {
                0 => vec![],
                f if f < 0 => bx(b"edts", &[&full(b"elst", 1, 0, &[&1u32.to_be_bytes(), &(dur as u64).to_be_bytes(), &(-f).to_be_bytes(), &0x10000u32.to_be_bytes()])]),
                f => {
                    let e = rescale(f, ts, MOVIE);
                    let a = [&(e as u64).to_be_bytes()[..], &(-1i64).to_be_bytes(), &0x10000u32.to_be_bytes()].concat();
                    let b = [&(dur as u64).to_be_bytes()[..], &0i64.to_be_bytes(), &0x10000u32.to_be_bytes()].concat();
                    bx(b"edts", &[&full(b"elst", 1, 0, &[&2u32.to_be_bytes(), &a, &b])])
                }
            };
            durs[k] = dur + if first > 0 { rescale(first, ts, MOVIE) } else { 0 };
            let mut th = vec![0; 16];
            th.extend(u32s(&[ids[k], 0]));
            th.extend((durs[k] as u64).to_be_bytes());
            th.extend([0; 8]);
            th.extend([0, 0, 0, 0, if t.video { 0 } else { 1 }, 0, 0, 0]);
            th.extend(u32s(&MATRIX));
            th.extend(u32s(&[t.w << 16, t.h << 16]));
            let tkhd = full(b"tkhd", 1, 3, &[&th]);
            let tref = match time {
                Some(_) if t.video => bx(b"tref", &[&bx(b"tmcd", &[&(ids.iter().max().unwrap_or(&0) + 1).to_be_bytes()])]),
                _ => vec![],
            };
            traks.extend(bx(b"trak", &[&tkhd, &tref, &edts, &mdia]));
        }
        let mut next = ids.iter().max().unwrap_or(&0) + 1;
        if let Some(t) = time {
            let dur = durs.iter().copied().max().unwrap_or(0) as u64;
            traks.extend(timecode_trak(t, next, dur, base, big));
            next += 1;
        }
        let mut mv = vec![0; 16];
        mv.extend(MOVIE.to_be_bytes());
        mv.extend((durs.iter().copied().max().unwrap_or(0) as u64).to_be_bytes());
        mv.extend(u32s(&[0x10000]));
        mv.extend([1, 0]);
        mv.extend([0; 10]);
        mv.extend(u32s(&MATRIX));
        mv.extend([0; 24]);
        mv.extend(next.to_be_bytes());
        let mut udta = vec![];
        if !meta.is_empty() {
            let mut il = Vec::new();
            for ((ty, _), (_, s)) in ILST.iter().zip(meta.fields()) {
                if !s.is_empty() {
                    il.extend(bx(*ty, &[&bx(b"data", &[&[0, 0, 0, 1, 0, 0, 0, 0], s.as_bytes()])]));
                }
            }
            let hdlr = full(b"hdlr", 0, 0, &[&[0; 4], b"mdirappl", &[0; 9]]);
            udta = bx(b"udta", &[&full(b"meta", 0, 0, &[&hdlr, &bx(b"ilst", &[&il])])]);
        }
        Ok(bx(b"moov", &[&full(b"mvhd", 1, 0, &[&mv]), &traks, &udta]))
    };
    let ftyp = match mov {
        Some(_) => bx(b"ftyp", &[b"qt  ", &0x200u32.to_be_bytes(), b"qt  "]),
        None => bx(b"ftyp", &[b"isom", &0x200u32.to_be_bytes(), b"isomiso2mp41"]),
    };
    let size = build(0, &mut durs)?.len() as u64;
    let moov = build(ftyp.len() as u64 + size + mdat_head, &mut durs)?;
    let mut v = ftyp;
    v.extend(moov);
    if mdat_head == 16 {
        v.extend(1u32.to_be_bytes());
        v.extend(b"mdat");
        v.extend((pos + 16).to_be_bytes());
    } else {
        v.extend((pos as u32 + 8).to_be_bytes());
        v.extend(b"mdat");
    }
    if let Some(t) = time {
        v.extend(t.frame.to_be_bytes());
    }
    Ok(v)
}

/// La traccia `tmcd` di QuickTime: un solo campione, il numero del primo fotogramma, lungo quanto il filmato.
fn timecode_trak(t: Timecode, id: u32, dur: u64, at: u64, big: bool) -> Vec<u8> {
    let (num, den) = t.rate;
    // timecode su 24 ore, drop se serve
    let flags = 2 | t.drop as u32;
    let entry = bx(b"tmcd", &[&[0; 6], &1u16.to_be_bytes(), &[0; 4], &flags.to_be_bytes(), &num.to_be_bytes(), &den.to_be_bytes(), &[t.base() as u8, 0]]);
    let span = (dur * num as u64 / 1000).min(u32::MAX as u64) as u32;
    let offs = if big { full(b"co64", 0, 0, &[&u32s(&[1]), &at.to_be_bytes()]) } else { full(b"stco", 0, 0, &[&u32s(&[1, at as u32])]) };
    let stbl = bx(b"stbl", &[&full(b"stsd", 0, 0, &[&1u32.to_be_bytes(), &entry]), &full(b"stts", 0, 0, &[&u32s(&[1, 1, span])]), &full(b"stsc", 0, 0, &[&u32s(&[1, 1, 1, 1])]), &full(b"stsz", 0, 0, &[&u32s(&[4, 1])]), &offs]);
    let dinf = bx(b"dinf", &[&full(b"dref", 0, 0, &[&1u32.to_be_bytes(), &full(b"url ", 0, 1, &[])])]);
    let tcmi = full(b"tcmi", 0, 0, &[&[0; 4], &12u16.to_be_bytes(), &[0, 0], &[0xFF; 6], &[0; 6], b"\x07Prisma\0"]);
    let gmhd = bx(b"gmhd", &[&full(b"gmin", 0, 0, &[&[0, 0x40, 0x80, 0, 0x80, 0, 0x80, 0, 0, 0, 0, 0]]), &bx(b"tmcd", &[&tcmi])]);
    let minf = bx(b"minf", &[&gmhd, &dinf, &stbl]);
    let mdhd = full(b"mdhd", 1, 0, &[&[0; 16], &num.to_be_bytes(), &(span as u64).to_be_bytes(), &[0x55, 0xC4, 0, 0]]);
    let hdlr = full(b"hdlr", 0, 0, &[&[0; 4], b"tmcd", &[0; 12], b"TimeCodeHandler\0"]);
    let mdia = bx(b"mdia", &[&mdhd, &hdlr, &minf]);
    let mut th = vec![0; 16];
    th.extend(u32s(&[id, 0]));
    th.extend(dur.to_be_bytes());
    th.extend([0; 16]);
    th.extend(u32s(&MATRIX));
    th.extend([0; 8]);
    bx(b"trak", &[&full(b"tkhd", 1, 3, &[&th]), &mdia])
}
