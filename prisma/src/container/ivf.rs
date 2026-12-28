//! IVF: il contenitore minimo di libvpx/libaom (VP8, VP9, AV1), una sola traccia video.
use super::*;

pub(crate) fn demux(b: &[u8], free: Free) -> Result<(Vec<Track>, Vec<Packet>, Meta)> {
    let hl = le(b, 6, 2) as usize;
    if b.len() < 32 || hl < 32 {
        return Err(Error::Corrupt);
    }
    let tag = tag4(b, 8);
    let codec = match &tag {
        b"VP80" => Codec::Vp8,
        b"VP90" => Codec::Vp9,
        b"AV01" => Codec::Av1,
        _ => from_fourcc(tag),
    };
    let (den, num) = (le(b, 16, 4) as u32, le(b, 20, 4).max(1) as i64);
    let t = Track { id: 0, codec, video: true, w: le(b, 12, 2) as u32, h: le(b, 14, 2) as u32, timescale: den, tag, duration_ms: (le(b, 24, 4) * num as u64).saturating_mul(1000).checked_div(den as u64).unwrap_or(0), ..Default::default() };
    let mut ps = Vec::new();
    let mut p = hl;
    while p + 12 <= b.len() {
        let n = le(b, p, 4) as usize;
        let Some(d) = b.get(p + 12..p + 12 + n) else { break };
        let pts = (le(b, p + 4, 8) as i64).saturating_mul(num);
        add(&mut ps, free, Packet { pts, dts: pts, key: key(codec, d), ..Default::default() }, d)?;
        p += 12 + n;
    }
    Ok((vec![t], ps, Meta::default()))
}

/// Fotogramma chiave dall'intestazione del bitstream.
pub(crate) fn key(c: Codec, d: &[u8]) -> bool {
    let Some(&x) = d.first() else { return false };
    match c {
        Codec::Vp8 => x & 1 == 0,
        // frame_marker(2) profilo(2, +1 riservato se 3) show_existing(1) frame_type(1)
        Codec::Vp9 => {
            let profile = (x >> 5 & 1) | (x >> 3 & 2);
            let at = if profile == 3 { 2 } else { 3 };
            x >> 6 == 2 && x >> at & 1 == 0 && x >> (at - 1) & 1 == 0
        }
        // AV1: un'unità temporale con l'intestazione di sequenza (OBU tipo 1) apre un GOP
        Codec::Av1 => {
            let mut p = 0;
            while let Some(&h) = d.get(p) {
                if h >> 3 & 15 == 1 {
                    return true;
                }
                let ext = (h >> 2 & 1) as usize;
                if h & 2 == 0 {
                    return false;
                }
                let (mut size, mut q, mut s) = (0usize, p + 1 + ext, 0);
                while let Some(&c) = d.get(q) {
                    size |= ((c & 0x7F) as usize) << s;
                    q += 1;
                    s += 7;
                    if c & 0x80 == 0 || s > 56 {
                        break;
                    }
                }
                p = q.saturating_add(size);
            }
            false
        }
        _ => true,
    }
}

/// IVF con l'unica traccia video VP8/VP9/AV1.
pub fn mux(tracks: &[Track], packets: &[Packet], _meta: &Meta) -> Result<Vec<u8>> {
    let [t] = tracks else { return Err(Error::Unsupported) };
    let tag = match t.codec {
        Codec::Vp8 => b"VP80",
        Codec::Vp9 => b"VP90",
        Codec::Av1 => b"AV01",
        _ => return Err(Error::Unsupported),
    };
    let mut v = b"DKIF\0\0\x20\0".to_vec();
    v.extend(tag);
    v.extend((t.w as u16).to_le_bytes());
    v.extend((t.h as u16).to_le_bytes());
    v.extend(t.timescale.to_le_bytes());
    v.extend(1u32.to_le_bytes());
    v.extend((packets.len() as u32).to_le_bytes());
    v.extend([0; 4]);
    for p in packets {
        v.extend((p.data.len() as u32).to_le_bytes());
        v.extend(p.pts.to_le_bytes());
        v.extend(&p.data);
    }
    Ok(v)
}
