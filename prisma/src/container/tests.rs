//! Prove dei contenitori su clip minuscole fatte con ffmpeg (testsrc 64x48, sine):
//! demux contro i valori attesi e, se c'è, contro `ffprobe`; remux in tutti i formati
//! compatibili e rilettura; `ffprobe`/`ffmpeg` devono accettare i file scritti.
use super::*;
extern crate std;
use std::{format, fs, process::Command, string::ToString, vec::Vec};

fn data(n: &str) -> Vec<u8> {
    fs::read(format!("{}/tests/data/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn have(tool: &str) -> bool {
    Command::new(tool).arg("-version").output().is_ok_and(|o| o.status.success())
}

/// File temporaneo con nome unico per questa prova.
fn tmp(name: &str, b: &[u8]) -> std::path::PathBuf {
    let p = std::env::temp_dir().join(format!("prisma-ct-{}-{name}", std::process::id()));
    fs::write(&p, b).unwrap();
    p
}

/// Pacchetti secondo ffprobe: per flusso (time_base, [(pts, dts, misura, chiave)]).
type FfPackets = Vec<((i64, i64), Vec<(Option<i64>, Option<i64>, usize, bool)>)>;

fn ffprobe(path: &std::path::Path) -> Option<FfPackets> {
    let run = |what: &str| {
        let o = Command::new("ffprobe").args(["-v", "error", "-show_entries", what, "-of", "compact=p=0"]).arg(path).output().ok()?;
        o.status.success().then(|| std::string::String::from_utf8_lossy(&o.stdout).to_string())
    };
    let field = |l: &str, k: &str| l.split('|').find_map(|f| f.strip_prefix(&format!("{k}=")).map(|s| s.to_string()));
    let mut out: FfPackets = Vec::new();
    for l in run("stream=index,time_base")?.lines() {
        // il TS ripete i flussi sotto il programma: conta solo il primo
        let tb = || {
            let (a, b) = field(l, "time_base")?.split_once('/').map(|(a, b)| (a.parse().ok(), b.parse().ok()))?;
            Some((field(l, "index")?.parse::<usize>().ok()?, (a?, b?)))
        };
        match tb() {
            Some((i, tb)) if i == out.len() => out.push((tb, Vec::new())),
            _ => {}
        }
    }
    for l in run("packet=stream_index,pts,dts,size,flags")?.lines() {
        let n = |k| field(l, k).and_then(|s| s.parse::<i64>().ok());
        let (Some(k), Some(size), Some(f)) = (n("stream_index"), n("size"), field(l, "flags")) else { continue };
        out.get_mut(k as usize)?.1.push((n("pts"), n("dts"), size as usize, f.starts_with('K')));
    }
    Some(out)
}

/// (file, formato, [(codec, pacchetti)])
type Clip = (&'static str, Format, &'static [(Codec, usize)]);

const CLIPS: [Clip; 15] = [
    ("ct_av1.ivf", Format::Ivf, &[(Codec::Av1, 5)]),
    ("ct_hevc.ts", Format::Ts, &[(Codec::H265, 5)]),
    ("ct_aac.m4a", Format::Mp4, &[(Codec::Aac, 5)]),
    ("ct_flac.ogg", Format::Ogg, &[(Codec::Flac, 7)]),
    ("ct_h264_aac.mp4", Format::Mp4, &[(Codec::H264, 5), (Codec::Aac, 5)]),
    ("ct_h264_aac.ts", Format::Ts, &[(Codec::H264, 5), (Codec::Aac, 5)]),
    ("ct_mjpeg_pcm.avi", Format::Avi, &[(Codec::Mjpeg, 5), (Codec::Pcm, 4)]),
    ("ct_mjpeg_pcm.mov", Format::Mp4, &[(Codec::Mjpeg, 5), (Codec::PcmBe, 4)]),
    ("ct_opus.ogg", Format::Ogg, &[(Codec::Opus, 26)]),
    ("ct_png_flac.mkv", Format::Mkv, &[(Codec::Png, 5), (Codec::Flac, 7)]),
    ("ct_raw.avi", Format::Avi, &[(Codec::Raw, 2)]),
    ("ct_raw.y4m", Format::Y4m, &[(Codec::Raw, 5)]),
    ("ct_vorbis.ogg", Format::Ogg, &[(Codec::Vorbis, 17)]),
    ("ct_vp8_opus.webm", Format::Mkv, &[(Codec::Vp8, 5), (Codec::Opus, 26)]),
    ("ct_vp9.ivf", Format::Ivf, &[(Codec::Vp9, 5)]),
];

fn mine(d: &Demuxed, k: usize) -> Vec<&Packet> {
    d.packets.iter().filter(|p| p.track == d.tracks[k].id).collect()
}

#[test]
fn clips() {
    let ff = have("ffprobe");
    for (name, fmt, want) in CLIPS {
        let b = data(name);
        let d = demux(&b).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(d.format, fmt, "{name}");
        assert_eq!(d.tracks.len(), want.len(), "{name}");
        for (k, &(c, n)) in want.iter().enumerate() {
            let t = &d.tracks[k];
            assert_eq!((t.codec, mine(&d, k).len()), (c, n), "{name} traccia {k}");
            assert!(t.timescale > 0, "{name}");
            if t.video {
                assert_eq!((t.w, t.h), (64, 48), "{name}");
                assert!(mine(&d, k)[0].key, "{name}");
            } else {
                assert!(t.rate == 8000 || t.rate == 48000, "{name} {}", t.rate);
                assert_eq!(t.channels, 1, "{name}");
            }
        }
        if !ff {
            continue;
        }
        // stessi pacchetti di ffprobe, nell'unità di ciascuna traccia
        let path = tmp(name, &b);
        let f = ffprobe(&path).unwrap();
        let _ = fs::remove_file(path);
        for (k, ((num, den), fps)) in f.iter().enumerate() {
            let t = &d.tracks[k];
            let ps = mine(&d, k);
            assert_eq!(ps.len(), fps.len(), "{name} {k}");
            let conv = |v: i64| rescale(v * num, *den as u32, t.timescale);
            for (i, (p, &(pts, dts, size, key))) in ps.iter().zip(fps).enumerate() {
                if fmt != Format::Ts {
                    assert_eq!(p.data.len(), size, "{name} {k}/{i}");
                }
                // Vorbis: ffmpeg data ai pacchetti il tempo di fine, qui quello d'inizio
                if t.codec != Codec::Vorbis {
                    assert_eq!(Some(p.pts), pts.map(conv), "{name} {k}/{i} pts");
                }
                if fmt != Format::Mkv && t.codec != Codec::Vorbis {
                    assert_eq!(Some(p.dts), dts.map(conv), "{name} {k}/{i} dts");
                }
                assert_eq!(p.key, key, "{name} {k}/{i} key");
            }
        }
    }
}

#[test]
fn details() {
    // MP4 con B-frame: ctts ed edit list come le legge ffmpeg (verificato in `clips`)
    let d = demux(&data("ct_h264_aac.mp4")).unwrap();
    let v = mine(&d, 0);
    assert!(v.iter().any(|p| p.pts != p.dts) && v[0].pts == 0 && v[0].dts < 0);
    assert_eq!((d.meta.title.as_str(), d.meta.artist.as_str()), ("Prova", "Autore"));
    assert_eq!(d.tracks[0].codec_private[0], 1, "avcC");
    assert_eq!(d.tracks[1].codec_private[0] >> 3, 2, "AudioSpecificConfig AAC LC");
    // Vorbis: tre header, l'ultimo pacchetto finisce alla granule finale (4000 campioni)
    let d = demux(&data("ct_vorbis.ogg")).unwrap();
    assert_eq!(xiph_split(&d.tracks[0].codec_private).unwrap().len(), 3);
    let mut v = Vorbis::new(xiph_split(&d.tracks[0].codec_private).unwrap()[0], xiph_split(&d.tracks[0].codec_private).unwrap()[2]).unwrap();
    let last = d.packets.iter().map(|p| p.pts + v.samples(&p.data) as i64).last().unwrap();
    assert!(d.packets.windows(2).all(|w| w[0].pts <= w[1].pts));
    assert!((4000..=4096).contains(&last), "{last}");
    // Opus: pre-skip come in WebM
    let d = demux(&data("ct_opus.ogg")).unwrap();
    assert_eq!(d.packets[0].pts, -312);
    assert_eq!(d.meta.title, "Prova");
    let w = demux(&data("ct_vp8_opus.webm")).unwrap();
    assert!(w.tracks[1].codec_private.starts_with(b"OpusHead"));
    // TS: Annex B diventa lunghezze a 4 byte con avcC; AAC senza ADTS
    let d = demux(&data("ct_h264_aac.ts")).unwrap();
    let p = &mine(&d, 0)[0].data;
    assert!(be(p, 0, 4) as usize + 4 <= p.len());
    assert_eq!(d.tracks[0].codec_private[0], 1);
    assert_eq!(d.tracks[1].codec_private, [0x15, 0x88]);
    // Y4M e AVI grezzo: misura dei fotogrammi
    let d = demux(&data("ct_raw.y4m")).unwrap();
    assert_eq!((d.packets[0].data.len(), d.tracks[0].tag), (64 * 48 * 3 / 2, *b"I420"));
    let d = demux(&data("ct_raw.avi")).unwrap();
    assert_eq!((d.packets[0].data.len(), d.tracks[0].tag), (64 * 48 * 3, *b"BGR\x18"));
    // MKV: titolo e artista; FLAC con STREAMINFO
    let d = demux(&data("ct_png_flac.mkv")).unwrap();
    assert_eq!((d.meta.title.as_str(), d.meta.artist.as_str()), ("Prova", "Autore"));
    assert!(d.tracks[1].codec_private.starts_with(b"fLaC"));
    assert_eq!(demux(&data("ct_mjpeg_pcm.avi")).unwrap().meta.title, "Prova");
}

type Mux = fn(&[Track], &[Packet], &Meta) -> Result<Vec<u8>>;

/// Formati in cui ogni clip si può riscrivere.
fn targets(d: &Demuxed) -> Vec<(&'static str, Mux)> {
    use Codec::*;
    let all = |f: &dyn Fn(&Track) -> bool| d.tracks.iter().all(f);
    let mut v: Vec<(&str, Mux)> = std::vec![("mkv", mkv::mux)];
    if all(&|t| !matches!(t.codec, Vorbis | Raw) && !(t.codec == Av1 && t.codec_private.is_empty())) {
        v.push(("mp4", mp4::mux));
    }
    if all(&|t| !matches!(t.codec, Vorbis | Opus | PcmBe)) {
        v.push(("avi", avi::mux));
    }
    if all(&|t| matches!(t.codec, Vorbis | Opus | Flac)) {
        v.push(("ogg", ogg::mux));
    }
    if all(&|t| matches!(t.codec, Vp8 | Vp9 | Av1)) {
        v.push(("ivf", ivf::mux));
    }
    if all(&|t| t.tag == *b"I420") {
        v.push(("y4m", y4m::mux));
    }
    v
}

const FF: [(Codec, &str); 14] = [
    (Codec::H265, "hevc"),
    (Codec::H264, "h264"),
    (Codec::Aac, "aac"),
    (Codec::Flac, "flac"),
    (Codec::Mjpeg, "mjpeg"),
    (Codec::Pcm, "pcm_s16le"),
    (Codec::PcmBe, "pcm_s16be"),
    (Codec::Opus, "opus"),
    (Codec::Png, "png"),
    (Codec::Raw, "rawvideo"),
    (Codec::Vorbis, "vorbis"),
    (Codec::Vp8, "vp8"),
    (Codec::Vp9, "vp9"),
    (Codec::Av1, "av1"),
];

#[test]
fn remux() {
    let (ff, ffm) = (have("ffprobe"), have("ffmpeg"));
    let mut n = 0;
    for (name, ..) in CLIPS {
        let mut d = demux(&data(name)).unwrap();
        d.meta.title = "Titolo è".into();
        d.meta.artist = "Artista".into();
        for (ext, mux) in targets(&d) {
            let what = format!("{name} → {ext}");
            let b = mux(&d.tracks, &d.packets, &d.meta).unwrap_or_else(|e| panic!("{what}: {e:?}"));
            let e = demux(&b).unwrap_or_else(|e| panic!("{what}: {e:?}"));
            n += 1;
            assert_eq!(e.tracks.len(), d.tracks.len(), "{what}");
            if matches!(ext, "mkv" | "mp4" | "ogg") {
                assert_eq!(e.meta.title, d.meta.title, "{what}");
            }
            for k in 0..d.tracks.len() {
                let (a, c) = (&d.tracks[k], &e.tracks[k]);
                assert_eq!((c.codec, c.video, c.w, c.h, c.channels), (a.codec, a.video, a.w, a.h, a.channels), "{what}");
                if !a.video {
                    assert_eq!(c.rate, a.rate, "{what}");
                }
                // VP8/VP9 senza configurazione: MP4 scrive un vpcC predefinito
                let vpc = matches!(a.codec, Codec::Vp8 | Codec::Vp9) && a.codec_private.is_empty() && ext == "mp4";
                if !vpc && (!matches!(ext, "ogg" | "avi") || matches!(a.codec, Codec::Aac | Codec::Opus)) {
                    assert_eq!(c.codec_private, a.codec_private, "{what} codec_private");
                }
                let (pa, pc) = (mine(&d, k), mine(&e, k));
                assert_eq!(pc.len(), pa.len(), "{what} traccia {k}");
                for (x, y) in pa.iter().zip(&pc) {
                    assert!(x.data == y.data && x.key == y.key, "{what}: {} byte → {}", x.data.len(), y.data.len());
                    // stesso istante a meno dell'arrotondamento (Matroska: 1 ms)
                    let (tx, ty) = (x.pts as i128 * c.timescale as i128, y.pts as i128 * a.timescale as i128);
                    let tol = a.timescale.max(c.timescale) as i128 * a.timescale as i128 * c.timescale as i128 / 1000;
                    assert!((tx - ty).abs() <= tol.max(1), "{what} pts {} {}", x.pts, y.pts);
                }
            }
            if !ff {
                continue;
            }
            // ffprobe riconosce codec e pacchetti; ffmpeg decodifica senza errori
            let p = tmp(&format!("{n}.{ext}"), &b);
            let f = ffprobe(&p).unwrap_or_else(|| panic!("{what}: ffprobe rifiuta"));
            assert_eq!(f.len(), d.tracks.len(), "{what}");
            for (k, s) in f.iter().enumerate() {
                assert_eq!(s.1.len(), mine(&d, k).len(), "{what} ffprobe traccia {k}");
            }
            let o = Command::new("ffprobe").args(["-v", "error", "-show_entries", "stream=codec_name", "-of", "csv=p=0"]).arg(&p).output().unwrap();
            let names: Vec<std::string::String> = std::string::String::from_utf8_lossy(&o.stdout).lines().map(|s| s.trim_end_matches(',').to_string()).collect();
            for (t, nm) in d.tracks.iter().zip(&names) {
                if let Some(&(_, want)) = FF.iter().find(|x| x.0 == t.codec) {
                    assert_eq!(nm, want, "{what}");
                }
            }
            if ffm {
                let o = Command::new("ffmpeg").args(["-v", "error", "-i"]).arg(&p).args(["-f", "null", "-"]).output().unwrap();
                let err = std::string::String::from_utf8_lossy(&o.stderr);
                assert!(o.status.success() && err.trim().is_empty(), "{what}: {err}");
            }
            let _ = fs::remove_file(p);
        }
    }
    assert!(n >= 30, "{n}");
}

/// OpenDML: con un limite piccolo i dati vanno in più RIFF (AVI + AVIX) con indici ix##.
#[test]
fn opendml() {
    let d = demux(&data("ct_mjpeg_pcm.avi")).unwrap();
    let b = avi::mux_limit(&d.tracks, &d.packets, &d.meta, 6000).unwrap();
    assert!(b.windows(4).filter(|w| w == b"AVIX").count() >= 2);
    assert!(b.windows(4).any(|w| w == b"indx") && b.windows(4).any(|w| w == b"ix00"));
    let e = demux(&b).unwrap();
    assert_eq!(e.packets.len(), d.packets.len());
    // i pacchetti tornano tutti, per traccia nello stesso ordine
    for k in 0..2 {
        let (a, c) = (mine(&d, k), mine(&e, k));
        assert!(a.iter().zip(&c).all(|(x, y)| x.data == y.data && x.pts == y.pts && x.key == y.key));
    }
    // fotogrammi non chiave dall'indice ix##
    let mut h = demux(&data("ct_h264_aac.mp4")).unwrap();
    h.tracks[0].codec_private.clear();
    let b = avi::mux_limit(&h.tracks, &h.packets, &h.meta, 2000).unwrap();
    let e = demux(&b).unwrap();
    assert_eq!(mine(&e, 0).iter().map(|p| p.key).collect::<Vec<_>>(), mine(&h, 0).iter().map(|p| p.key).collect::<Vec<_>>());
    if have("ffprobe") {
        let path = tmp("odml.avi", &b);
        let f = ffprobe(&path).unwrap();
        let _ = fs::remove_file(path);
        assert_eq!((f[0].1.len(), f[1].1.len()), (5, 5));
    }
}

/// Il lettore a flusso legge solo intestazioni e pacchetti, a pezzi.
#[test]
fn reader() {
    for name in ["ct_h264_aac.mp4", "ct_mjpeg_pcm.mov", "ct_png_flac.mkv", "ct_vp8_opus.webm"] {
        let b = data(name);
        let all = demux(&b).unwrap();
        let mut biggest = 0;
        let mut read = |o: u64, d: &mut [u8]| {
            biggest = biggest.max(d.len());
            let s = &b[o as usize..];
            let n = s.len().min(d.len());
            d[..n].copy_from_slice(&s[..n]);
            n
        };
        let mut r = Reader::open(b.len() as u64, &mut read).unwrap();
        assert_eq!(r.tracks, all.tracks);
        let mut ps = Vec::new();
        while let Some(p) = r.next(&mut read).unwrap() {
            ps.push(p);
        }
        assert_eq!(ps, all.packets, "{name}");
        let largest = all.packets.iter().map(|p| p.data.len()).max().unwrap();
        assert!(biggest < b.len() / 2 && biggest <= largest.max(4096), "{name}: letture da {biggest} byte");
        // L'indice dice gli stessi pacchetti, senza leggerli.
        let v = Reader::open(b.len() as u64, &mut from_slice(&b)).unwrap().places();
        assert_eq!(v.is_none(), r.format == Format::Mkv);
        for (p, q) in v.iter().flatten().zip(&ps) {
            let got = (p.track, p.pts, p.dts, p.key, &b[p.off as usize..][..p.len]);
            assert!(got == (q.track, q.pts, q.dts, q.key, &q.data[..]), "{name}");
        }
        assert!(v.is_none_or(|v| v.len() == ps.len()), "{name}");
    }
}

/// Il timecode di un MOV e il verso di un filmato fatto col telefono.
#[test]
fn time_and_turns() {
    let d = demux(&data("ct_h264_aac.mp4")).unwrap();
    let time = Some(Timecode { frame: 107_892, rate: (30000, 1001), drop: true });
    let mut b = mp4::mov(&d.tracks, &d.packets, &d.meta, time).unwrap();
    let open = |b: &[u8]| Reader::open(b.len() as u64, &mut from_slice(b)).unwrap();
    assert_eq!((open(&b).time, open(&b).tracks[0].turns), (time, 0));
    let at = b.windows(4).position(|w| w == b"tkhd").unwrap() + 4;
    let at = at + if b[at] == 1 { 52 } else { 40 };
    for (turns, m) in [(1, [0i32, 1, 0, -1, 0]), (2, [-1, 0, 0, 0, -1]), (3, [0, -1, 0, 1, 0])] {
        for (k, v) in m.iter().enumerate() {
            b[at + 4 * k..][..4].copy_from_slice(&(v << 16).to_be_bytes());
        }
        assert_eq!(open(&b).tracks[0].turns, turns);
    }
}

/// File rovinati o troncati: nessun panico, tempi brevi.
#[test]
fn robust() {
    fuzz(7, 400);
}

/// Come `robust`, molto più a lungo: `cargo test --release -- --ignored fuzz_long`.
#[test]
#[ignore]
fn fuzz_long() {
    fuzz(std::process::id(), 20000);
}

fn fuzz(seed: u32, rounds: usize) {
    let mut s = seed;
    for (name, ..) in CLIPS {
        let b = data(name);
        for k in 0..rounds {
            let mut x = b.clone();
            for _ in 0..1 + k % 6 {
                s = s.wrapping_mul(1103515245).wrapping_add(12345);
                // metà delle volte nelle intestazioni, dove fa più danni
                let i = (s >> 4) as usize % if k % 2 == 0 { x.len().min(1024) } else { x.len() };
                x[i] = (s >> 13) as u8;
            }
            x.truncate(x.len() - (s as usize >> 3) % x.len().min(4000));
            if let Ok(d) = demux(&x) {
                // anche riscrivere ciò che si è letto non deve fare panico
                let _ = mkv::mux(&d.tracks, &d.packets, &d.meta);
                let _ = mp4::mux(&d.tracks, &d.packets, &d.meta);
            }
            let _ = crate::probe::probe(&x);
        }
    }
    for junk in [&b""[..], b"OggS", b"RIFF\0\0\0\0AVI ", b"\0\0\0\x08ftyp", b"\x1a\x45\xdf\xa3\x80", b"DKIF", b"YUV4MPEG2 W0 H0\n", &[0x47; 400]] {
        let _ = demux(junk);
    }
    // MP4 con un moov che dichiara 4 GB: errore, non allocazione
    assert!(demux(b"\0\0\0\x10ftypisom\0\0\0\0\xff\xff\xff\xf0moov").is_err());
}

#[test]
fn probe_containers() {
    use crate::probe::{probe, Kind};
    for (name, fmt, kind, w, ms) in [
        ("ct_vp9.ivf", "ivf", Kind::Video, 64, 500),
        ("ct_raw.y4m", "y4m", Kind::Video, 64, 500),
        ("ct_png_flac.mkv", "mkv", Kind::Video, 64, 500),
        ("ct_mjpeg_pcm.avi", "avi", Kind::Video, 64, 500),
        ("ct_h264_aac.mp4", "mp4", Kind::Video, 64, 500),
        ("ct_mjpeg_pcm.mov", "mov", Kind::Video, 64, 500),
        ("ct_aac.m4a", "m4a", Kind::Audio, 0, 500),
        ("ct_opus.ogg", "opus", Kind::Audio, 0, 500),
        ("ct_vorbis.ogg", "vorbis", Kind::Audio, 0, 500),
        ("ct_flac.ogg", "ogg-flac", Kind::Audio, 0, 500),
        ("ct_h264_aac.ts", "ts", Kind::Video, 0, 0),
    ] {
        let i = probe(&data(name)).unwrap();
        assert_eq!((i.format, i.kind, i.w), (fmt, kind, w), "{name}");
        assert!(i.ms.abs_diff(ms) <= 60, "{name} {}", i.ms);
        if kind == Kind::Audio {
            assert!(i.rate > 0 && i.channels == 1, "{name}");
        }
    }
}

/// Matroska scritto a mano: BlockGroup, lacing Xiph/EBML/fisso, rimozione dell'intestazione,
/// DefaultDuration, Segment e Cluster di misura ignota.
#[test]
fn mkv_lacing() {
    use mkv::{el, es, eu};
    let unknown = |id: u32, body: &[u8]| [&id.to_be_bytes()[..], &[0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF], body].concat();
    let strip = el(0x6D80, &el(0x6240, &el(0x5034, &[eu(0x4254, 3), el(0x4255, b"AB")].concat())));
    let track = el(0xAE, &[eu(0xD7, 1), eu(0x83, 2), es(0x86, "A_PCM/INT/LIT"), eu(0x23E383, 10_000_000), el(0xE1, &[el(0xB5, &8000f64.to_bits().to_be_bytes()), eu(0x9F, 1), eu(0x6264, 16)].concat()), strip].concat());
    let block = |lacing: u8, body: &[u8]| [&[0x81, 0, 5, lacing][..], body].concat();
    let xiph = block(2, &[2, 3, 1, b'x', b'x', b'x', b'y', b'z', b'z']); // 3, 1, resto 2
    let ebml = block(6, &[2, 0x82, 0xBF + 1, b'a', b'a', b'b', b'b', b'b', b'c']); // 2, 2+1=3, resto 1
    let fixed = block(4, &[1, b'p', b'p', b'q', b'q']);
    let group = el(0xA0, &[el(0xA1, &xiph), eu(0xFB, 1u64)].concat());
    let cluster = unknown(0x1F43_B675, &[eu(0xE7, 100), group, el(0xA3, &ebml), el(0xA3, &fixed)].concat());
    let head = el(0x1A45_DFA3, &es(0x4282, "matroska"));
    let file = [head, unknown(0x1853_8067, &[el(0x1654_AE6B, &track), cluster].concat())].concat();
    let d = demux(&file).unwrap();
    let got: Vec<(&[u8], i64, bool)> = d.packets.iter().map(|p| (&p.data[..], p.pts, p.key)).collect();
    let want: [(&[u8], i64, bool); 8] = [
        (b"ABxxx", 105, true),
        (b"ABy", 115, true),
        (b"ABzz", 125, true),
        (b"ABaa", 105, true),
        (b"ABbbb", 115, true),
        (b"ABc", 125, true),
        (b"ABpp", 105, true),
        (b"ABqq", 115, true),
    ];
    assert_eq!(got, want);
    assert_eq!((d.tracks[0].codec, d.tracks[0].rate, d.tracks[0].bits), (Codec::Pcm, 8000, 16));
}

/// MP4 con co64; più flussi nello stesso Ogg; MP4 (B-frame) → MKV → MP4 con i dts ricostruiti.
#[test]
fn remux_more() {
    let ff = have("ffprobe") && have("ffmpeg");
    let ok = |b: &[u8], name: &str| {
        if ff {
            let p = tmp(name, b);
            let o = Command::new("ffmpeg").args(["-v", "error", "-i"]).arg(&p).args(["-f", "null", "-"]).output().unwrap();
            assert!(o.status.success() && o.stderr.is_empty(), "{name}: {}", std::string::String::from_utf8_lossy(&o.stderr));
            let _ = fs::remove_file(p);
        }
    };
    let d = demux(&data("ct_h264_aac.mp4")).unwrap();
    let b = mp4::mux_with(&d.tracks, &d.packets, &d.meta, true, None).unwrap();
    assert!(b.windows(4).any(|w| w == b"co64"));
    assert_eq!(demux(&b).unwrap().packets, d.packets);
    ok(&b, "co64.mp4");
    // Opus e FLAC nello stesso Ogg
    let (o, f) = (demux(&data("ct_opus.ogg")).unwrap(), demux(&data("ct_flac.ogg")).unwrap());
    let mut tracks = std::vec![o.tracks[0].clone(), f.tracks[0].clone()];
    tracks[1].id = tracks[0].id ^ 1;
    let ps: Vec<Packet> = o.packets.iter().cloned().chain(f.packets.iter().map(|p| Packet { track: tracks[1].id, ..p.clone() })).collect();
    let b = ogg::mux(&tracks, &ps, &Meta::default()).unwrap();
    let e = demux(&b).unwrap();
    assert_eq!(e.tracks.len(), 2);
    for (k, t) in tracks.iter().enumerate() {
        let a: Vec<_> = ps.iter().filter(|p| p.track == t.id).collect();
        let c = mine(&e, k);
        assert!(a.len() == c.len() && a.iter().zip(&c).all(|(x, y)| x.data == y.data && x.pts == y.pts));
    }
    ok(&b, "due.ogg");
    // Matroska non ha dts: MP4 li ricostruisce dai pts
    let m = demux(&mkv::mux(&d.tracks, &d.packets, &d.meta).unwrap()).unwrap();
    let b = mp4::mux(&m.tracks, &m.packets, &m.meta).unwrap();
    let back = demux(&b).unwrap();
    for k in 0..2 {
        let ms = |p: &Packet, t: &Track| (rescale(p.pts, t.timescale, 1000), p.key);
        let a: Vec<_> = mine(&d, k).iter().map(|p| ms(p, &d.tracks[k])).collect();
        let c: Vec<_> = mine(&back, k).iter().map(|p| ms(p, &back.tracks[k])).collect();
        assert_eq!(a, c);
        // dts crescenti e mai dopo i pts
        let ps = mine(&back, k);
        assert!(ps.windows(2).all(|w| w[0].dts < w[1].dts) && ps.iter().all(|p| p.dts <= p.pts));
    }
    ok(&b, "da-mkv.mp4");
}
