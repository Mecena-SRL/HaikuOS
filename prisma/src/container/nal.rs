//! H.264/H.265 fra i contenitori: Annex B (TS, AVI) ↔ lunghezze di 4 byte (MP4, Matroska),
//! avcC/hvcC dai parametri in banda e dimensioni lette dall'SPS.
use super::*;
use alloc::vec;

/// Unità NAL fra i codici d'inizio 00 00 01 (o 00 00 00 01); oltre 65.536 sono una sola.
pub(crate) fn split(d: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= d.len() && starts.len() < 1 << 16 {
        if d[i] == 0 && d[i + 1] == 0 && d[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let ends = starts.iter().skip(1).map(|&s| s - 3).chain([d.len()]);
    starts
        .iter()
        .zip(ends)
        .filter_map(|(&s, mut e)| {
            while e > s && d[e - 1] == 0 {
                e -= 1;
            }
            (e > s).then(|| &d[s..e])
        })
        .collect()
}

/// Annex B → lunghezze a 4 byte, senza delimitatori d'unità. Tiene i primi VPS/SPS/PPS
/// in `ps`, ne fa `codec_private` (e w/h) appena li ha. Ritorna i dati e se c'è un IDR/IRAP.
pub(crate) fn from_annexb(t: &mut Track, ps: &mut [Vec<u8>; 3], d: &[u8]) -> (Vec<u8>, bool) {
    let h265 = t.codec == Codec::H265;
    let mut out = Vec::with_capacity(d.len() + 16);
    let mut key = false;
    for nal in split(d) {
        let ty = if h265 { nal[0] >> 1 & 63 } else { nal[0] & 31 };
        let slot = match (h265, ty) {
            (false, 9) | (true, 35) => continue,
            (true, 32) => Some(0),
            (false, 7) | (true, 33) => Some(1),
            (false, 8) | (true, 34) => Some(2),
            _ => None,
        };
        if let Some(s) = slot {
            // i parametri già in avcC/hvcC non si ripetono nei pacchetti
            if ps[s].is_empty() {
                ps[s] = nal.to_vec();
            }
            if ps[s] == nal {
                continue;
            }
        }
        key |= if h265 { (16..=21).contains(&ty) } else { ty == 5 };
        out.extend((nal.len() as u32).to_be_bytes());
        out.extend(nal);
    }
    if t.codec_private.is_empty() && !ps[1].is_empty() && !ps[2].is_empty() {
        t.codec_private = if h265 { hvcc(ps) } else { avcc(&ps[1], &ps[2]) };
        if t.w == 0 {
            (t.w, t.h) = dims(h265, &ps[1]).unwrap_or((0, 0));
        }
    }
    (out, key)
}

/// Lunghezze (misura da avcC/hvcC) → Annex B; sui fotogrammi chiave prima i parametri.
pub(crate) fn to_annexb(t: &Track, d: &[u8], key: bool) -> Vec<u8> {
    let cp = &t.codec_private[..];
    let h265 = t.codec == Codec::H265;
    let size = if h265 { be(cp, 21, 1) & 3 } else { be(cp, 4, 1) & 3 } as usize + 1;
    let mut out = Vec::with_capacity(d.len() + 64);
    if key {
        params(t).into_iter().for_each(|n| out.extend([&[0, 0, 0, 1], n].concat()));
    }
    let mut p = 0;
    while p + size <= d.len() {
        let n = be(d, p, size) as usize;
        let Some(nal) = d.get(p + size..p + size + n) else { break };
        out.extend([0, 0, 0, 1]);
        out.extend(nal);
        p += size + n;
    }
    out
}

/// I parametri dentro avcC/hvcC.
fn params(t: &Track) -> Vec<&[u8]> {
    let cp = &t.codec_private[..];
    let mut v = Vec::new();
    let mut take = |p: &mut usize| {
        let n = be(cp, *p, 2) as usize;
        if let Some(x) = cp.get(*p + 2..*p + 2 + n) {
            v.push(x);
        }
        *p += 2 + n;
    };
    if t.codec == Codec::H265 {
        let mut p = 23;
        for _ in 0..be(cp, 22, 1) {
            let n = be(cp, p + 1, 2);
            p += 3;
            for _ in 0..n {
                take(&mut p);
            }
        }
    } else {
        let mut p = 6;
        for _ in 0..be(cp, 5, 1) & 31 {
            take(&mut p);
        }
        let n = be(cp, p, 1);
        p += 1;
        for _ in 0..n {
            take(&mut p);
        }
    }
    v
}

fn avcc(sps: &[u8], pps: &[u8]) -> Vec<u8> {
    let mut v = vec![1, be(sps, 1, 1) as u8, be(sps, 2, 1) as u8, be(sps, 3, 1) as u8, 0xFF, 0xE1];
    v.extend((sps.len() as u16).to_be_bytes());
    v.extend(sps);
    v.push(1);
    v.extend((pps.len() as u16).to_be_bytes());
    v.extend(pps);
    v
}

/// Byte di emulazione (00 00 03) tolti.
fn rbsp(n: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(n.len());
    for &x in n {
        if !(x == 3 && v.len() >= 2 && v[v.len() - 1] == 0 && v[v.len() - 2] == 0) {
            v.push(x);
        }
    }
    v
}

/// hvcC: profilo e livello copiati dall'SPS; formato dichiarato 4:2:0 a 8 bit.
fn hvcc(ps: &[Vec<u8>; 3]) -> Vec<u8> {
    let raw = rbsp(&ps[1]);
    let mut v = vec![1];
    v.extend(raw.get(3..15).unwrap_or(&[0; 12]));
    v.extend([0xF0, 0, 0xFC, 0xFD, 0xF8, 0xF8, 0, 0, 0x0F]);
    let arrays: Vec<(u8, &Vec<u8>)> = [32, 33, 34].into_iter().zip(ps).filter(|x| !x.1.is_empty()).collect();
    v.push(arrays.len() as u8);
    for (ty, n) in arrays {
        v.push(0x80 | ty);
        v.extend(1u16.to_be_bytes());
        v.extend((n.len() as u16).to_be_bytes());
        v.extend(n);
    }
    v
}

/// Lettore di bit MSB-first con Exp-Golomb.
struct Bits<'a>(&'a [u8], usize);

impl Bits<'_> {
    fn u(&mut self, n: usize) -> Option<u32> {
        let mut v = 0;
        for _ in 0..n {
            v = v << 1 | (*self.0.get(self.1 / 8)? >> (7 - self.1 % 8) & 1) as u32;
            self.1 += 1;
        }
        Some(v)
    }
    fn skip(&mut self, n: usize) -> Option<()> {
        self.1 += n;
        (self.1 <= self.0.len() * 8).then_some(())
    }
    fn ue(&mut self) -> Option<u32> {
        let mut z = 0;
        while self.u(1)? == 0 {
            z += 1;
            if z > 31 {
                return None;
            }
        }
        Some((1u32 << z) - 1 + self.u(z)?)
    }
    fn se(&mut self) -> Option<i32> {
        let v = self.ue()?;
        Some(if v & 1 == 1 { v.div_ceil(2) as i32 } else { -((v / 2) as i32) })
    }
}

/// Dimensioni meno il ritaglio (in unità di crominanza).
fn crop(w: u32, h: u32, cx: u32, cy: u32, c: [u32; 4]) -> Option<(u32, u32)> {
    let c = c.map(|x| x.min(1 << 20));
    Some((w.checked_sub(cx * (c[0] + c[1]))?, h.checked_sub(cy * (c[2] + c[3]))?))
}

/// Larghezza e altezza visibili dall'SPS.
pub(crate) fn dims(h265: bool, sps: &[u8]) -> Option<(u32, u32)> {
    let raw = rbsp(sps);
    if h265 {
        let mut b = Bits(&raw, 16);
        b.skip(4)?;
        let sub = b.u(3)? as usize;
        b.u(1)?;
        b.skip(96)?; // profilo, compatibilità, vincoli, livello
        let flags: Vec<(u32, u32)> = (0..sub).map(|_| Some((b.u(1)?, b.u(1)?))).collect::<Option<_>>()?;
        if sub > 0 {
            b.skip(2 * (8 - sub))?;
        }
        for (p, l) in flags {
            b.skip(88 * p as usize + 8 * l as usize)?;
        }
        b.ue()?;
        let chroma = b.ue()?;
        if chroma == 3 {
            b.u(1)?;
        }
        let (w, h) = (b.ue()?.min(1 << 20), b.ue()?.min(1 << 20));
        let (cx, cy) = match chroma {
            1 => (2, 2),
            2 => (2, 1),
            _ => (1, 1),
        };
        if b.u(1)? == 1 {
            let (l, r, t, bt) = (b.ue()?, b.ue()?, b.ue()?, b.ue()?);
            return crop(w, h, cx, cy, [l, r, t, bt]);
        }
        return Some((w, h));
    }
    let mut b = Bits(&raw, 8);
    let profile = b.u(8)?;
    b.skip(16)?;
    b.ue()?;
    let mut chroma = 1;
    if matches!(profile, 100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135) {
        chroma = b.ue()?;
        if chroma == 3 {
            b.u(1)?;
        }
        b.ue()?;
        b.ue()?;
        b.u(1)?;
        if b.u(1)? == 1 {
            for i in 0..if chroma == 3 { 12 } else { 8 } {
                if b.u(1)? == 1 {
                    let (mut last, mut next) = (8i32, 8i32);
                    for _ in 0..if i < 6 { 16 } else { 64 } {
                        if next != 0 {
                            next = (last + b.se()? + 256) % 256;
                        }
                        last = if next == 0 { last } else { next };
                    }
                }
            }
        }
    }
    b.ue()?;
    match b.ue()? {
        0 => {
            b.ue()?;
        }
        1 => {
            b.u(1)?;
            b.se()?;
            b.se()?;
            for _ in 0..b.ue()?.min(255) {
                b.se()?;
            }
        }
        _ => {}
    }
    b.ue()?;
    b.u(1)?;
    let (wm, hm) = (b.ue()?.min(1 << 16) + 1, b.ue()?.min(1 << 16) + 1);
    let frames_only = b.u(1)?;
    if frames_only == 0 {
        b.u(1)?;
    }
    b.u(1)?;
    let (w, h) = (wm * 16, hm * 16 * (2 - frames_only));
    if b.u(1)? == 1 {
        let (cx, cy) = match chroma {
            1 => (2, 2 * (2 - frames_only)),
            2 => (2, 2 - frames_only),
            _ => (1, 2 - frames_only),
        };
        let (l, r, t, bt) = (b.ue()?, b.ue()?, b.ue()?, b.ue()?);
        return crop(w, h, cx, cy, [l, r, t, bt]);
    }
    Some((w, h))
}
