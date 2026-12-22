//! Riconoscimento rapido di un file media: tipo, formato, dimensioni e durata,
//! leggendo solo le intestazioni (come `ffprobe`).
use crate::{audio, image};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Image,
    Audio,
    Video,
}

/// Quel che si sa del file; i campi ignoti restano a 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Info {
    pub kind: Kind,
    /// Nome breve del formato: "png", "jpeg", "flac", "mp4", "webm"...
    pub format: &'static str,
    pub w: u32,
    pub h: u32,
    /// Durata in millisecondi.
    pub ms: u64,
    pub rate: u32,
    pub channels: u16,
}

pub fn probe(b: &[u8]) -> Option<Info> {
    let mut i = Info { kind: Kind::Video, format: "", w: 0, h: 0, ms: 0, rate: 0, channels: 0 };
    if let Some(f) = video(b, &mut i) {
        i.format = f;
        return Some(i);
    }
    if let Some(f) = audio::sniff(b) {
        use audio::Format::*;
        i.kind = Kind::Audio;
        i.format = match f {
            Wav => "wav",
            Aiff => "aiff",
            Flac => "flac",
            Mp3 => "mp3",
            Ogg => ogg_codec(b),
            Track => "aac",
        };
        if let Some((r, c, ms)) = (f == Ogg).then(|| crate::container::ogg::info(b)).flatten() {
            (i.rate, i.channels, i.ms) = (r, c, ms);
        }
        if let Ok(m) = audio::meta(b) {
            (i.rate, i.channels, i.ms) = (m.rate, m.channels, m.ms());
        }
        return Some(i);
    }
    let f = image::sniff(b)?;
    use image::Format::*;
    i.kind = Kind::Image;
    i.format = match f {
        Png => "png",
        Jpeg => "jpeg",
        Gif => "gif",
        Bmp => "bmp",
        Qoi => "qoi",
        Tga => "tga",
        Ppm => "ppm",
        Pgm => "pgm",
        Pam => "pam",
        WebP => "webp",
        Ico => "ico",
    };
    let be = |k: usize| b.get(k..k + 4).map_or(0, |s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]));
    let le = |k: usize| b.get(k..k + 4).map_or(0, |s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]));
    (i.w, i.h) = match f {
        Png => (be(16), be(20)),
        Qoi => (be(4), be(8)),
        Gif => (le(6) & 0xFFFF, le(8) & 0xFFFF),
        Bmp => (le(18), (le(22) as i32).unsigned_abs()),
        Jpeg => jpeg_dims(b),
        Tga => (le(12) & 0xFFFF, le(14) & 0xFFFF),
        Ppm | Pgm | Pam => image::pnm::dims(b).unwrap_or((0, 0)),
        WebP => match b.get(12..16) {
            Some(b"VP8L") => ((le(21) & 0x3FFF) + 1, (le(21) >> 14 & 0x3FFF) + 1),
            Some(b"VP8X") => ((le(24) & 0xFF_FFFF) + 1, (le(27) & 0xFF_FFFF) + 1),
            Some(b"VP8 ") => (le(26) & 0x3FFF, le(28) & 0x3FFF),
            _ => (0, 0),
        },
        // la voce più grande della directory, come sceglie `ico::decode`
        Ico => (0..(le(4) & 0xFFFF) as usize)
            .filter_map(|k| b.get(6 + 16 * k..8 + 16 * k))
            .map(|e| (if e[0] == 0 { 256 } else { e[0] as u32 }, if e[1] == 0 { 256 } else { e[1] as u32 }))
            .max_by_key(|&(w, h)| w * h)
            .unwrap_or((0, 0)),
    };
    Some(i)
}

fn jpeg_dims(b: &[u8]) -> (u32, u32) {
    let mut p = 2;
    while p + 9 < b.len() {
        if b[p] != 0xFF {
            p += 1;
            continue;
        }
        let m = b[p + 1];
        let len = u16::from_be_bytes([b[p + 2], b[p + 3]]) as usize;
        if matches!(m, 0xC0..=0xCF) && !matches!(m, 0xC4 | 0xC8 | 0xCC) {
            let u = |k| u16::from_be_bytes([b[p + k], b[p + k + 1]]) as u32;
            return (u(7), u(5));
        }
        p += 2 + if matches!(m, 0xD0..=0xD9 | 0x01 | 0xFF) { 0 } else { len };
    }
    (0, 0)
}

fn ogg_codec(b: &[u8]) -> &'static str {
    let h = &b[..b.len().min(512)];
    let has = |s: &[u8]| h.windows(s.len()).any(|w| w == s);
    if has(b"OpusHead") {
        "opus"
    } else if has(b"\x7fFLAC") {
        "ogg-flac"
    } else {
        "vorbis"
    }
}

/// Contenitori video (o audio in contenitore video, es. m4a): nome se riconosciuto.
fn video(b: &[u8], i: &mut Info) -> Option<&'static str> {
    let f = match b {
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => {
            mp4(b, i, 0);
            audio_track(b, i);
            if i.w == 0 && b.get(8..11) == Some(b"M4A") {
                i.kind = Kind::Audio;
                "m4a"
            } else if b.get(8..10) == Some(b"qt") {
                "mov"
            } else {
                "mp4"
            }
        }
        [0x1A, 0x45, 0xDF, 0xA3, ..] => {
            let mut scale = 1_000_000u64;
            let mut dur = 0f64;
            ebml(b, i, &mut scale, &mut dur, 0);
            i.ms = (dur * scale as f64 / 1e6) as u64;
            if b[..b.len().min(64)].windows(4).any(|w| w == b"webm") { "webm" } else { "mkv" }
        }
        [b'R', b'I', b'F', b'F', _, _, _, _, b'A', b'V', b'I', b' ', ..] => {
            if let Some(k) = b[..b.len().min(1024)].windows(4).position(|w| w == b"avih") {
                let le = |o: usize| b.get(k + 8 + o..k + 12 + o).map_or(0, |s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]));
                (i.ms, i.w, i.h) = (le(0) as u64 * le(16) as u64 / 1000, le(32), le(36));
            }
            "avi"
        }
        [b'O', b'g', b'g', b'S', ..] if b[..b.len().min(512)].windows(7).any(|w| w == b"\x80theora") => "ogv",
        [b'D', b'K', b'I', b'F', ..] => {
            let le = |o: usize, n: usize| crate::container::le(b, o, n);
            (i.w, i.h) = (le(12, 2) as u32, le(14, 2) as u32);
            i.ms = (le(24, 4) * le(20, 4)).saturating_mul(1000).checked_div(le(16, 4)).unwrap_or(0);
            "ivf"
        }
        [b'Y', b'U', b'V', b'4', b'M', b'P', b'E', b'G', b'2', ..] => {
            if let Ok(y) = crate::container::y4m::header(b) {
                // fotogrammi senza parametri: "FRAME\n" + piani
                let frames = (b.len() - y.at) / (y.n + 6);
                (i.w, i.h, i.ms) = (y.w as u32, y.h as u32, (frames as u64 * y.fps.1 as u64).saturating_mul(1000) / y.fps.0 as u64);
            }
            "y4m"
        }
        [b'F', b'L', b'V', 1, ..] => "flv",
        [0x47, ..] if b.get(188) == Some(&0x47) && b.get(376).is_none_or(|&x| x == 0x47) => "ts",
        [0, 0, 1, 0xBA, ..] => "mpeg",
        _ => return None,
    };
    Some(f)
}

/// Frequenza e canali della prima traccia audio, dal `moov` letto da `container`.
fn audio_track(b: &[u8], i: &mut Info) {
    if let Ok(r) = crate::container::Reader::open(b.len() as u64, &mut crate::container::from_slice(b)) {
        if let Some(t) = r.tracks.iter().find(|t| !t.video) {
            (i.rate, i.channels) = (t.rate, t.channels);
        }
    }
}

/// Scatole MP4: durata da `mvhd`, dimensioni dalla prima traccia con `tkhd` non nulla.
/// `moov/trak/tkhd` sta a profondità 2: oltre 8 è un file ostile (pila del kernel).
fn mp4(b: &[u8], i: &mut Info, depth: u32) {
    if depth > 8 {
        return;
    }
    let mut p = 0;
    while p + 8 <= b.len() {
        let mut len = u32::from_be_bytes([b[p], b[p + 1], b[p + 2], b[p + 3]]) as usize;
        let mut hdr = 8;
        if len == 1 {
            len = b.get(p + 8..p + 16).map_or(0, |s| u64::from_be_bytes(s.try_into().unwrap()) as usize);
            hdr = 16;
        } else if len == 0 {
            len = b.len() - p;
        }
        if len < hdr {
            return;
        }
        let c = &b[p + hdr..p.saturating_add(len).min(b.len())];
        let be = |k: usize| c.get(k..k + 4).map_or(0, |s| u32::from_be_bytes([s[0], s[1], s[2], s[3]])) as u64;
        let v1 = c.first() == Some(&1);
        match &b[p + 4..p + 8] {
            b"moov" | b"trak" => mp4(c, i, depth + 1),
            b"mvhd" => {
                let (ts, d) = if v1 { (be(20), be(24) << 32 | be(28)) } else { (be(12), be(16)) };
                i.ms = d.saturating_mul(1000).checked_div(ts).unwrap_or(0);
            }
            b"tkhd" if i.w == 0 => {
                let o = if v1 { 88 } else { 76 };
                (i.w, i.h) = ((be(o) >> 16) as u32, (be(o + 4) >> 16) as u32);
            }
            _ => {}
        }
        p = p.saturating_add(len);
    }
}

/// Elementi EBML (Matroska/WebM): entra solo nei contenitori che servono.
fn ebml(b: &[u8], i: &mut Info, scale: &mut u64, dur: &mut f64, depth: u32) {
    let vint = |p: usize, keep: bool| -> Option<(u64, usize)> {
        let f = *b.get(p)?;
        let n = f.leading_zeros() as usize + 1;
        if n > 8 {
            return None;
        }
        let mut v = if keep { f as u64 } else { (f as u64) & (0xFF >> n) };
        for k in 1..n {
            v = v << 8 | *b.get(p + k)? as u64;
        }
        Some((v, n))
    };
    if depth > 8 {
        return;
    }
    let mut p = 0;
    loop {
        let Some((id, a)) = vint(p, true) else { return };
        let Some((sz, c)) = vint(p + a, false) else { return };
        let s = p + a + c;
        let unknown = sz == (1u64 << (7 * c)) - 1;
        let e = if unknown { b.len() } else { s.saturating_add(sz as usize).min(b.len()) };
        let d = &b[s.min(e)..e];
        let uint = || d.iter().fold(0u64, |v, &x| v << 8 | x as u64);
        match id {
            0x18538067 | 0x1549A966 | 0x1654AE6B | 0xAE | 0xE0 => ebml(d, i, scale, dur, depth + 1),
            0x2AD7B1 => *scale = uint(),
            0x4489 if d.len() == 4 => *dur = f32::from_bits(uint() as u32) as f64,
            0x4489 if d.len() == 8 => *dur = f64::from_bits(uint()),
            0xB0 if i.w == 0 => i.w = uint() as u32,
            0xBA if i.h == 0 => i.h = uint() as u32,
            0xB5 if i.rate == 0 => i.rate = (if d.len() == 4 { f32::from_bits(uint() as u32) as f64 } else { f64::from_bits(uint()) }) as u32,
            0x9F if i.channels == 0 => i.channels = uint() as u16,
            _ => {}
        }
        if e <= p {
            return;
        }
        p = e;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;

    fn f(n: &str) -> std::vec::Vec<u8> {
        std::fs::read(std::format!("{}/tests/data/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    #[test]
    fn kinds() {
        let cases: [(&str, Kind, &str, u32, u32, u64); 9] = [
            ("png_rgba.png", Kind::Image, "png", 0, 0, 0),
            ("b420.jpg", Kind::Image, "jpeg", 0, 0, 0),
            ("gif_anim.gif", Kind::Image, "gif", 0, 0, 0),
            ("tone16.flac", Kind::Audio, "flac", 0, 0, 150),
            ("tone16.wav", Kind::Audio, "wav", 0, 0, 150),
            ("tone.aiff", Kind::Audio, "aiff", 0, 0, 150),
            ("clip.mp4", Kind::Video, "mp4", 64, 48, 400),
            ("clip.webm", Kind::Video, "webm", 64, 48, 400),
            ("clip.avi", Kind::Video, "avi", 64, 48, 400),
        ];
        for (n, k, fmt, w, h, ms) in cases {
            let b = f(n);
            let i = probe(&b).unwrap();
            assert_eq!((i.kind, i.format), (k, fmt), "{n}");
            if k == Kind::Image {
                let m = image::decode(&b).unwrap();
                assert_eq!((i.w, i.h), (m.w, m.h), "{n}");
            } else {
                assert_eq!((i.w, i.h), (w, h), "{n}");
                assert!(i.ms.abs_diff(ms) <= 30, "{n} {}", i.ms);
            }
        }
        // le dimensioni lette dalle intestazioni coincidono con quelle decodificate
        for n in ["tga32.tga", "tga_pal.tga", "pnm_p1.pbm", "pnm_p3.ppm", "pnm_p6.ppm", "pnm_rgba.pam", "webp_rgba.webp", "webp_anim.webp", "ico_png.ico", "qoi_rgba.qoi", "bmp24.bmp"] {
            let b = f(n);
            let (i, m) = (probe(&b).unwrap(), image::decode(&b).unwrap());
            assert_eq!((i.w, i.h), (m.w, m.h), "{n}");
        }
        // MP4 annidato all'infinito: nessuna ricorsione profonda
        let mut b = std::vec![0, 0, 0, 16, b'f', b't', b'y', b'p', b'i', b's', b'o', b'm', 0, 0, 0, 0];
        for k in (1..=100_000u32).rev() {
            b.extend((k * 8).to_be_bytes());
            b.extend(b"moov");
        }
        assert_eq!(probe(&b).unwrap().format, "mp4");
        assert!(probe(b"hello world").is_none());
        // Intestazioni rovinate: nessun panico.
        let mut s = 1u32;
        for n in ["clip.mp4", "clip.webm", "clip.avi", "b420.jpg", "tone16.flac"] {
            let b = f(n);
            for k in 0..3000 {
                let mut x = b[..b.len().min(600)].to_vec();
                for _ in 0..1 + k % 4 {
                    s = s.wrapping_mul(1103515245).wrapping_add(12345);
                    let i = (s >> 8) as usize % x.len();
                    x[i] = (s >> 3) as u8;
                }
                x.truncate(x.len() - k % 300);
                let _ = probe(&x);
            }
        }
    }
}
