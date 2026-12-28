//! YUV4MPEG2 (.y4m): video grezzo, una riga di intestazione e poi "FRAME\n" + piani.
//! Il formato dei pixel ("420jpeg", "422", "444p10"...) sta in `codec_private`.
use super::*;

/// Byte per fotogramma e fourcc del formato `c` (parametro C).
fn layout(c: &str, w: usize, h: usize) -> Option<(usize, [u8; 4])> {
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let wide = if c.contains("p1") || c.contains("p9") { 2 } else { 1 };
    let (n, tag) = match c.get(..3)? {
        "420" => (w * h + 2 * cw * ch, *b"I420"),
        "422" => (w * h + 2 * cw * h, *b"Y42B"),
        "444" if c.starts_with("444alpha") => (4 * w * h, *b"YUVA"),
        "444" => (3 * w * h, *b"Y444"),
        "411" => (w * h + 2 * w.div_ceil(4) * h, *b"Y41B"),
        "mon" => (w * h, *b"Y800"),
        _ => return None,
    };
    Some((n * wide, tag))
}

/// Intestazione letta.
pub(crate) struct Head<'a> {
    pub w: usize,
    pub h: usize,
    /// Fotogrammi al secondo come frazione.
    pub fps: (u32, u32),
    /// Parametro C (formato dei pixel).
    pub c: &'a str,
    /// Byte per fotogramma.
    pub n: usize,
    pub tag: [u8; 4],
    /// Inizio del primo fotogramma.
    pub at: usize,
}

pub(crate) fn header(b: &[u8]) -> Result<Head<'_>> {
    let e = b.iter().take(4096).position(|&c| c == b'\n').ok_or(Error::Corrupt)?;
    let head = core::str::from_utf8(&b[..e]).map_err(|_| Error::Corrupt)?;
    let (mut w, mut h, mut fps, mut c) = (0, 0, (25, 1), "420jpeg");
    for f in head.split(' ').skip(1).filter(|f| !f.is_empty()) {
        let (k, v) = f.split_at(1);
        let ratio = || v.split_once(':').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)));
        match k {
            "W" => w = v.parse().map_err(|_| Error::Corrupt)?,
            "H" => h = v.parse().map_err(|_| Error::Corrupt)?,
            "F" => fps = ratio().filter(|r: &(u32, u32)| r.0 > 0 && r.1 > 0).ok_or(Error::Corrupt)?,
            "C" => c = v,
            _ => {}
        }
    }
    if w == 0 || h == 0 || w > 1 << 16 || h > 1 << 16 {
        return Err(Error::Corrupt);
    }
    let (n, tag) = layout(c, w, h).ok_or(Error::Unsupported)?;
    Ok(Head { w, h, fps, c, n, tag, at: e + 1 })
}

pub(crate) fn demux(b: &[u8], free: Free) -> Result<(Vec<Track>, Vec<Packet>, Meta)> {
    let Head { w, h, fps, c, n, tag, at: mut p } = header(b)?;
    let mut ps = Vec::new();
    while b.get(p..p + 5) == Some(b"FRAME") {
        let Some(l) = b[p..].iter().position(|&c| c == b'\n') else { break };
        let Some(d) = b.get(p + l + 1..p + l + 1 + n) else { break };
        let pts = ps.len() as i64 * fps.1 as i64;
        add(&mut ps, free, Packet { pts, dts: pts, key: true, ..Default::default() }, d)?;
        p += l + 1 + n;
    }
    let ms = (ps.len() as u64 * fps.1 as u64).saturating_mul(1000) / fps.0 as u64;
    let bits = match &tag {
        b"I420" | b"Y41B" => 12,
        b"Y42B" => 16,
        b"Y800" => 8,
        b"YUVA" => 32,
        _ => 24,
    } * if c.contains("p1") || c.contains("p9") { 2 } else { 1 };
    let t = Track { bits, codec: Codec::Raw, video: true, w: w as u32, h: h as u32, timescale: fps.0, codec_private: c.as_bytes().to_vec(), duration_ms: ms, tag, ..Default::default() };
    Ok((vec![t], ps, Meta::default()))
}

/// Y4M dall'unica traccia `Raw`; il passo fra i fotogrammi dà la frequenza.
pub fn mux(tracks: &[Track], packets: &[Packet], _meta: &Meta) -> Result<Vec<u8>> {
    let [t] = tracks else { return Err(Error::Unsupported) };
    let c = match (&t.tag, core::str::from_utf8(&t.codec_private)) {
        (_, Ok(c)) if !c.is_empty() => c,
        (b"Y42B", _) => "422",
        (b"Y444", _) => "444",
        (b"Y800", _) => "mono",
        _ => "420jpeg",
    };
    let (n, _) = layout(c, t.w as usize, t.h as usize).filter(|_| t.codec == Codec::Raw).ok_or(Error::Unsupported)?;
    let step = packets.windows(2).map(|w| w[1].pts - w[0].pts).find(|&d| d > 0).unwrap_or(1);
    let mut v = alloc::format!("YUV4MPEG2 W{} H{} F{}:{} Ip A1:1 C{}\n", t.w, t.h, t.timescale, step, c).into_bytes();
    for p in packets {
        if p.data.len() != n {
            return Err(Error::Corrupt);
        }
        v.extend(b"FRAME\n");
        v.extend(&p.data);
    }
    Ok(v)
}
