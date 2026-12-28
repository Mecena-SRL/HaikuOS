//! AVI (RIFF): lettura e scrittura, con OpenDML per i file oltre 1 GiB
//! (segmenti RIFF AVIX, indici `indx`/`ix##`). I fotogrammi chiave vengono dagli indici
//! (`ix##` se ci sono, altrimenti `idx1`); senza indici solo i codec intra sono tutti chiave.
use super::*;
use alloc::vec;

#[derive(Default, Clone, Copy)]
struct Stream {
    scale: u32,
    rate: u32,
    size: u32,
    align: u32,
    /// Pacchetti e byte letti finora (per i tempi).
    n: i64,
    bytes: i64,
}

#[derive(Default)]
struct Ctx {
    tracks: Vec<Track>,
    st: Vec<Stream>,
    ps: Vec<Packet>,
    /// Per ogni pacchetto, il numero del suo chunk nel flusso (vuoti compresi, come negli indici).
    ci: Vec<usize>,
    meta: Meta,
    idx1: Vec<Vec<bool>>,
    ix: Vec<Vec<bool>>,
}

pub(crate) fn demux(b: &[u8], free: Free) -> Result<(Vec<Track>, Vec<Packet>, Meta)> {
    let mut c = Ctx::default();
    walk(b, 0, &mut c, free)?;
    if c.tracks.is_empty() {
        return Err(Error::Corrupt);
    }
    let Ctx { mut tracks, mut ps, ci, meta, idx1, ix, .. } = c;
    let keys = if ix.iter().any(|k| !k.is_empty()) { ix } else { idx1 };
    let mut ps_sets = vec![<[Vec<u8>; 3]>::default(); tracks.len()];
    for (p, &n) in ps.iter_mut().zip(&ci) {
        let k = p.track as usize;
        let t = &tracks[k];
        p.key = match keys.get(k).and_then(|v| v.get(n)) {
            Some(&x) => x,
            None => !t.video || matches!(t.codec, Codec::Mjpeg | Codec::Png | Codec::Raw) || n == 0,
        };
        // H.264/H.265 in AVI sono Annex B: si portano alla forma di MP4/Matroska
        if matches!(tracks[k].codec, Codec::H264 | Codec::H265) {
            free.need(2 * p.data.len())?;
            let (d, idr) = nal::from_annexb(&mut tracks[k], &mut ps_sets[k], &p.data);
            (p.data, p.key) = (d, p.key || idr);
        }
    }
    Ok((tracks, ps, meta))
}

/// Visita i chunk di `b`; entra in RIFF e LIST.
fn walk(b: &[u8], depth: u32, c: &mut Ctx, free: Free) -> Result<()> {
    let mut p = 0;
    while p + 8 <= b.len() && depth < 6 {
        let id = tag4(b, p);
        let n = le(b, p + 4, 4) as usize;
        let d = &b[p + 8..(p + 8).saturating_add(n).min(b.len())];
        match &id {
            b"RIFF" | b"LIST" => match d.get(..4) {
                // i numeri dei flussi hanno due cifre
                Some(b"strl") if c.tracks.len() < 100 => {
                    c.tracks.push(Track { id: c.tracks.len() as u32, ..Default::default() });
                    c.st.push(Stream::default());
                    c.idx1.push(vec![]);
                    c.ix.push(vec![]);
                    walk(&d[4..], depth + 1, c, free)?;
                }
                Some(b"INFO") => info(&d[4..], &mut c.meta),
                Some(_) => walk(&d[4..], depth + 1, c, free)?,
                None => {}
            },
            b"strh" if !c.tracks.is_empty() => {
                let (t, s) = (c.tracks.last_mut().unwrap(), c.st.last_mut().unwrap());
                t.video = &d[..d.len().min(4)] == b"vids";
                t.tag = tag4(d, 4);
                (s.scale, s.rate, s.size) = (le(d, 20, 4) as u32, le(d, 24, 4) as u32, le(d, 44, 4) as u32);
                t.timescale = s.rate;
                t.duration_ms = (le(d, 32, 4) * s.scale as u64).saturating_mul(1000).checked_div(s.rate as u64).unwrap_or(0);
            }
            b"strf" if !c.tracks.is_empty() => {
                let (t, s) = (c.tracks.last_mut().unwrap(), c.st.last_mut().unwrap());
                if t.video {
                    read_bitmap_info(d, t);
                    t.codec_private = d.get(40..).unwrap_or(&[]).to_vec();
                } else {
                    (t.codec, t.channels, t.rate, t.bits) = wave_format(d);
                    s.align = le(d, 12, 2) as u32;
                    let extra = le(d, 16, 2) as usize;
                    t.codec_private = d.get(18..18 + extra).unwrap_or(&[]).to_vec();
                    if t.codec == Codec::Pcm && s.align > 0 {
                        t.timescale = t.rate;
                    }
                }
            }
            b"idx1" => {
                for e in d.chunks_exact(16) {
                    if let Some(k) = stream_no(&e[..4]).filter(|&k| k < c.idx1.len()) {
                        c.idx1[k].push(le(e, 4, 4) & 0x10 != 0);
                    }
                }
            }
            [b'i', b'x', ..] if le(d, 0, 2) == 2 && be(d, 3, 1) == 1 => {
                if let Some(k) = stream_no(&d[8..12]).filter(|&k| k < c.ix.len()) {
                    let n = le(d, 4, 4) as usize;
                    c.ix[k].extend(d[24..].chunks_exact(8).take(n).map(|e| le(e, 4, 4) & 0x8000_0000 == 0));
                }
            }
            [_, _, b'd' | b'w', b'c' | b'b'] => {
                if let Some(k) = stream_no(&id).filter(|&k| k < c.tracks.len()) {
                    let (t, s) = (&c.tracks[k], &mut c.st[k]);
                    let pts = if t.codec == Codec::Pcm && s.align > 0 {
                        s.bytes / s.align as i64
                    } else if s.size > 0 {
                        (s.bytes / s.size as i64).wrapping_mul(s.scale as i64)
                    } else {
                        s.n.wrapping_mul(s.scale as i64)
                    };
                    // un chunk vuoto (fotogramma saltato) conta per il tempo e per gli indici
                    if !d.is_empty() {
                        add(&mut c.ps, free, Packet { track: k as u32, pts, dts: pts, ..Default::default() }, d)?;
                        free.push(&mut c.ci, s.n as usize)?;
                    }
                    (s.n, s.bytes) = (s.n + 1, s.bytes + d.len() as i64);
                }
            }
            _ => {}
        }
        p = (p + 8).saturating_add(n + (n & 1));
    }
    Ok(())
}

fn stream_no(id: &[u8]) -> Option<usize> {
    let d = |x: u8| x.is_ascii_digit().then(|| (x - b'0') as usize);
    Some(d(*id.first()?)? * 10 + d(*id.get(1)?)?)
}

const INFO: [(&[u8; 4], usize); 6] = [(b"INAM", 0), (b"IART", 1), (b"IPRD", 2), (b"ICRD", 3), (b"ICMT", 4), (b"IGNR", 5)];

fn info(b: &[u8], m: &mut Meta) {
    let mut p = 0;
    while p + 8 <= b.len() {
        let n = le(b, p + 4, 4) as usize;
        let d = &b[p + 8..(p + 8).saturating_add(n).min(b.len())];
        if let Some(&(_, i)) = INFO.iter().find(|x| x.0 == &b[p..p + 4]) {
            m.set(m.fields()[i].0, &text(d));
        }
        p = (p + 8).saturating_add(n + (n & 1));
    }
}

// ---------------------------------------------------------------- scrittura

fn ck(v: &mut Vec<u8>, id: &[u8], body: &[u8]) {
    v.extend(id);
    v.extend((body.len() as u32).to_le_bytes());
    v.extend(body);
    if body.len() & 1 == 1 {
        v.push(0);
    }
}

fn list(typ: &[u8], body: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    ck(&mut v, b"LIST", &[typ, body].concat());
    v
}

fn u32s(xs: &[u32]) -> Vec<u8> {
    xs.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// Un elemento scritto: traccia, offset assoluto dei dati, misura, chiave.
type Entry = (usize, u64, u32, bool);

/// AVI 1.0; oltre 1 GiB di dati diventa OpenDML con segmenti AVIX.
pub fn mux(tracks: &[Track], packets: &[Packet], meta: &Meta) -> Result<Vec<u8>> {
    mux_limit(tracks, packets, meta, 1 << 30)
}

pub(crate) fn mux_limit(tracks: &[Track], packets: &[Packet], meta: &Meta, limit: usize) -> Result<Vec<u8>> {
    let order = interleave(tracks, packets)?;
    let n = tracks.len();
    if n == 0 || n > 99 {
        return Err(Error::Unsupported);
    }
    // per traccia: id del chunk, scala, frequenza, misura del campione, strf
    let mut ss = Vec::new();
    for (k, t) in tracks.iter().enumerate() {
        let mine: Vec<&Packet> = order.iter().map(|&i| &packets[i]).filter(|p| p.track == t.id).collect();
        let delta = mine.windows(2).map(|w| w[1].dts - w[0].dts).filter(|&d| d > 0).min().unwrap_or(1).max(1) as u32;
        let num = |s: &str| [b'0' + (k / 10) as u8, b'0' + (k % 10) as u8, s.as_bytes()[0], s.as_bytes()[1]];
        if t.video {
            let fcc = vfw_fourcc(t).ok_or(Error::Unsupported)?;
            ss.push((num(if t.codec == Codec::Raw { "db" } else { "dc" }), fcc, delta, t.timescale, 0, bitmap_info(t, fcc)));
        } else {
            let tag = wave_tag(t.codec).ok_or(Error::Unsupported)?;
            let pcm = matches!(t.codec, Codec::Pcm | Codec::PcmF32);
            let align = if pcm { (t.channels as u32 * t.bits.max(8) as u32 / 8).max(1) } else { delta };
            let (scale, rate, size) = if pcm { (align, t.rate * align, align) } else { (delta, t.timescale, 0) };
            let mut f = Vec::new();
            f.extend(tag.to_le_bytes());
            f.extend(t.channels.to_le_bytes());
            f.extend(u32s(&[t.rate, if pcm { t.rate * align } else { 0 }]));
            f.extend((align as u16).to_le_bytes());
            f.extend((if pcm { t.bits } else { 0 }).to_le_bytes());
            f.extend((t.codec_private.len() as u16).to_le_bytes());
            f.extend(&t.codec_private);
            ss.push((num("wb"), [0; 4], scale, rate, size, f));
        }
    }
    // segmenti RIFF: il primo AVI, i seguenti AVIX
    let mut segs: Vec<Vec<usize>> = vec![vec![]];
    let mut used = 0;
    for &i in &order {
        let s = packets[i].data.len() + 8 + (packets[i].data.len() & 1);
        if used + s > limit && !segs.last().unwrap().is_empty() {
            segs.push(vec![]);
            used = 0;
        }
        used += s;
        segs.last_mut().unwrap().push(i);
    }
    let odml = segs.len() > 1;
    let mut units = vec![0u32; n];
    let mut maxsize = vec![0u32; n];
    for p in packets {
        let k = find(tracks, p.track)?;
        units[k] += (p.data.len() as u32).checked_div(ss[k].4).unwrap_or(1);
        maxsize[k] = maxsize[k].max(p.data.len() as u32);
    }
    let video = tracks.iter().position(|t| t.video);
    let frames_in = |seg: &[usize]| video.map_or(0, |v| seg.iter().filter(|&&i| packets[i].track == tracks[v].id).count() as u32);
    // intestazione: con indici fittizi per la misura, poi con quelli veri
    let header = |indx: &[Vec<(u64, u32, u32)>]| {
        let mut h = Vec::new();
        let (sc, rt) = video.map_or((1, 1), |v| (ss[v].2, ss[v].3.max(1)));
        let (w, hh) = video.map_or((0, 0), |v| (tracks[v].w, tracks[v].h));
        let avih = u32s(&[(sc as u64 * 1_000_000 / rt as u64) as u32, 0, 0, 0x110, frames_in(&segs[0]), 0, n as u32, maxsize.iter().max().copied().unwrap_or(0) + 8, w, hh, 0, 0, 0, 0]);
        ck(&mut h, b"avih", &avih);
        for (k, t) in tracks.iter().enumerate() {
            let s = &ss[k];
            let mut strh = Vec::new();
            strh.extend(if t.video { b"vids" } else { b"auds" });
            strh.extend(s.1);
            strh.extend(u32s(&[0, 0, 0, s.2, s.3, 0, units[k], maxsize[k], u32::MAX, s.4]));
            for x in [0, 0, t.w as u16, t.h as u16] {
                strh.extend(x.to_le_bytes());
            }
            let mut l = Vec::new();
            ck(&mut l, b"strh", &strh);
            ck(&mut l, b"strf", &s.5);
            if odml {
                let mut x = vec![4, 0, 0, 0];
                x.extend(u32s(&[segs.len() as u32]));
                x.extend(s.0);
                x.extend([0; 12]);
                for &(o, size, dur) in &indx[k] {
                    x.extend(o.to_le_bytes());
                    x.extend(u32s(&[size, dur]));
                }
                ck(&mut l, b"indx", &x);
            }
            h.extend(list(b"strl", &l));
        }
        if odml {
            let mut d = Vec::new();
            ck(&mut d, b"dmlh", &u32s(&[frames_in(&order)]));
            h.extend(list(b"odml", &d));
        }
        let mut hl = list(b"hdrl", &h);
        let mut inf = Vec::new();
        for (id, i) in INFO {
            let s = meta.fields()[i].1;
            if !s.is_empty() {
                ck(&mut inf, id, &[s.as_bytes(), &[0]].concat());
            }
        }
        ck(&mut inf, b"ISFT", b"prisma\0");
        hl.extend(list(b"INFO", &inf));
        hl
    };
    let hlen = header(&vec![vec![(0, 0, 0); segs.len()]; n]).len();
    // i segmenti, con gli offset assoluti
    let mut body = Vec::new();
    let mut indx = vec![Vec::new(); n];
    let mut first: Vec<Entry> = Vec::new();
    let mut movi0 = 0;
    let idx_len = 8 + 16 * segs[0].len();
    for (si, seg) in segs.iter().enumerate() {
        let start = 12 + hlen + body.len() + if si > 0 { idx_len + 12 } else { 0 };
        let mut m = b"movi".to_vec();
        let mut es: Vec<Entry> = Vec::new();
        for &i in seg {
            let p = &packets[i];
            let k = find(tracks, p.track)?;
            let t = &tracks[k];
            let d = if matches!(t.codec, Codec::H264 | Codec::H265) { nal::to_annexb(t, &p.data, p.key) } else { p.data.clone() };
            es.push((k, (start + 8 + m.len() + 8) as u64, d.len() as u32, p.key));
            ck(&mut m, &ss[k].0, &d);
        }
        if odml {
            for k in 0..n {
                let mine: Vec<&Entry> = es.iter().filter(|e| e.0 == k).collect();
                let base = start as u64;
                let mut x = vec![2, 0, 0, 1];
                x.extend(u32s(&[mine.len() as u32]));
                x.extend(ss[k].0);
                x.extend(base.to_le_bytes());
                x.extend([0; 4]);
                let mut dur = 0;
                for e in &mine {
                    x.extend(u32s(&[(e.1 - base) as u32, e.2 | if e.3 { 0 } else { 0x8000_0000 }]));
                    dur += e.2.checked_div(ss[k].4).unwrap_or(1);
                }
                indx[k].push(((start + 8 + m.len()) as u64, x.len() as u32 + 8, dur));
                ck(&mut m, &[b'i', b'x', ss[k].0[0], ss[k].0[1]], &x);
            }
        }
        let ml = list(b"", &m);
        if si == 0 {
            (first, movi0) = (es, start + 8);
            body.extend(ml);
        } else {
            let mut r = Vec::new();
            ck(&mut r, b"RIFF", &[b"AVIX", &ml[..]].concat());
            body.extend(r);
        }
    }
    let mut idx = Vec::new();
    for &(k, off, size, key) in &first {
        idx.extend(ss[k].0);
        idx.extend(u32s(&[if key { 0x10 } else { 0 }, (off - 8 - movi0 as u64) as u32, size]));
    }
    let h = header(&indx);
    debug_assert_eq!(h.len(), hlen);
    let mut v = Vec::with_capacity(12 + h.len() + body.len() + idx_len);
    v.extend(b"RIFF");
    v.extend([0; 4]);
    v.extend(b"AVI ");
    v.extend(h);
    // il primo movi sta all'inizio di `body`; idx1 va subito dopo, prima degli AVIX
    let movi_len = 8 + le(&body, 4, 4) as usize;
    v.extend(&body[..movi_len]);
    ck(&mut v, b"idx1", &idx);
    let riff = (v.len() - 8) as u32;
    v[4..8].copy_from_slice(&riff.to_le_bytes());
    v.extend(&body[movi_len..]);
    Ok(v)
}
