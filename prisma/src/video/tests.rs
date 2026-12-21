//! Prove dei codec video. Con ffmpeg (e libvpx) installati si generano clip VP8
//! con impostazioni diverse e si confrontano i nostri fotogrammi con quelli di
//! ffmpeg, che per VP8 è identico a libvpx; senza ffmpeg restano le prove sulle
//! fixture in tests/data.
extern crate std;

use super::*;
use crate::Image;
use std::process::Command;
use std::string::String;
use std::{format, vec};

fn fixture(n: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/data/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// Tutti i fotogrammi mostrati di un IVF VP8, come YUV 4:2:0 concatenato.
fn decode_ivf(b: &[u8]) -> (Vec<Vec<u8>>, usize) {
    let f = ivf(b).unwrap();
    assert_eq!(&f.fourcc, b"VP80");
    let mut d = Vp8Decoder::new();
    let mut out = Vec::new();
    let mut hidden = 0;
    for p in &f.frames {
        let fr = d.decode(p).unwrap();
        assert_eq!((fr.w, fr.h), (f.w as u32, f.h as u32));
        if fr.shown {
            out.push([&fr.y[..], &fr.u, &fr.v].concat());
        } else {
            hidden += 1;
        }
    }
    (out, hidden)
}

fn psnr(a: &[u8], b: &[u8]) -> f64 {
    let se: f64 = a.iter().zip(b).map(|(&x, &y)| (x as f64 - y as f64).powi(2)).sum();
    if se == 0.0 { 99.0 } else { 10.0 * (255.0f64 * 255.0 * a.len() as f64 / se).log10() }
}

fn has_libvpx() -> bool {
    Command::new("ffmpeg")
        .args(["-hide_banner", "-encoders"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains("libvpx "))
        .unwrap_or(false)
}

fn ffmpeg(args: &[&str]) {
    let o = Command::new("ffmpeg").args(["-hide_banner", "-loglevel", "error", "-y"]).args(args).output().unwrap();
    assert!(o.status.success(), "ffmpeg {args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

/// Clip fissa (64×48, 12 fotogrammi, intra e inter) con i CRC32 dei fotogrammi
/// decodificati da ffmpeg: vale anche dove ffmpeg non c'è.
#[test]
fn vp8_fixture_matches_libvpx() {
    let (frames, _) = decode_ivf(&fixture("vp8_clip.ivf"));
    let crc: Vec<u32> = frames.iter().map(|f| crate::image::zlib::crc32(0, f)).collect();
    let want: Vec<u32> = std::str::from_utf8(&fixture("vp8_clip.crc"))
        .unwrap()
        .split_whitespace()
        .map(|s| u32::from_str_radix(s, 16).unwrap())
        .collect();
    assert_eq!(crc, want);
}

/// Clip generate al volo con libvpx, una per funzione del formato.
#[test]
fn vp8_libvpx_clips_bit_exact() {
    if !has_libvpx() {
        std::eprintln!("ffmpeg con libvpx assente: prova saltata");
        return;
    }
    let dir = std::env::temp_dir().join(format!("prisma_vp8_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cases: &[(&str, &str, &[&str])] = &[
        ("base", "testsrc2=size=176x144:rate=25:duration=2", &["-b:v", "300k"]),
        ("dispari", "testsrc2=size=99x67:rate=25:duration=1", &["-b:v", "200k"]),
        ("partizioni", "testsrc2=size=320x240:rate=25:duration=1", &["-b:v", "500k", "-slices", "8"]),
        ("altref", "testsrc2=size=160x120:rate=25:duration=4", &["-b:v", "150k", "-auto-alt-ref", "1", "-lag-in-frames", "25", "-pass", "2"]),
        ("profilo1", "testsrc2=size=128x96:rate=25:duration=1", &["-b:v", "200k", "-profile:v", "1"]),
        ("profilo2", "testsrc2=size=128x96:rate=25:duration=1", &["-b:v", "200k", "-profile:v", "2"]),
        ("profilo3", "testsrc2=size=128x96:rate=25:duration=1", &["-b:v", "200k", "-profile:v", "3"]),
        ("nitidezza", "mandelbrot=size=160x120:rate=25", &["-frames:v", "20", "-b:v", "100k", "-sharpness", "6"]),
        ("altissima", "testsrc2=size=96x64:rate=25:duration=1", &["-qmin", "0", "-qmax", "0", "-b:v", "20M"]),
        ("bassissima", "testsrc2=size=160x120:rate=25:duration=2", &["-qmin", "63", "-qmax", "63", "-b:v", "10k"]),
        ("tempo_reale", "testsrc2=size=176x144:rate=30:duration=2", &["-deadline", "realtime", "-cpu-used", "8", "-b:v", "150k", "-error-resilient", "1", "-noise-sensitivity", "1"]),
        ("rumore", "testsrc2=size=128x96:rate=25:duration=1,noise=alls=40:allf=t", &["-b:v", "400k", "-g", "10"]),
    ];
    for (name, src, opts) in cases {
        let ivf_p = dir.join(format!("{name}.ivf"));
        let yuv_p = dir.join(format!("{name}.yuv"));
        let log = dir.join(name);
        let mut a = vec!["-f", "lavfi", "-i", src, "-c:v", "libvpx", "-pix_fmt", "yuv420p", "-passlogfile", log.to_str().unwrap()];
        a.extend_from_slice(opts);
        if opts.contains(&"-pass") {
            // primo passo per gli altref nascosti (libvpx li fa solo in due passi)
            let mut p1 = a.clone();
            *p1.last_mut().unwrap() = "1";
            ffmpeg(&[&p1[..], &["-f", "null", "-"]].concat());
        }
        a.push(ivf_p.to_str().unwrap());
        ffmpeg(&a);
        ffmpeg(&["-i", ivf_p.to_str().unwrap(), "-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", "yuv420p", yuv_p.to_str().unwrap()]);
        let (ours, hidden) = decode_ivf(&std::fs::read(&ivf_p).unwrap());
        let want = std::fs::read(&yuv_p).unwrap();
        let n = ours.first().map_or(1, |f| f.len());
        assert_eq!(ours.len(), want.len() / n, "{name}: numero di fotogrammi ({hidden} nascosti)");
        for (k, (a, b)) in ours.iter().zip(want.chunks(n)).enumerate() {
            assert!(a[..] == b[..], "{name}: fotogramma {k} diverso, PSNR {:.2} dB", psnr(a, b));
        }
        assert!(hidden > 0 || !opts.contains(&"-auto-alt-ref"), "{name}: nessun altref nascosto");
        std::eprintln!("vp8 {name}: {} fotogrammi identici ({hidden} nascosti)", ours.len());
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// Sequenza di prova: sfondo sfumato che scorre, trama fine, un disco che si muove.
fn clip(w: u32, h: u32, n: u32) -> Vec<Frame> {
    (0..n)
        .map(|t| {
            let mut img = Image::new(w, h);
            for y in 0..h {
                for x in 0..w {
                    let (fx, fy) = ((x + 2 * t) as f32, (y + t) as f32);
                    let r = 128.0 + 90.0 * (fx * 0.05).sin() * (fy * 0.03).cos();
                    let g = 100.0 + 0.5 * fy + 20.0 * ((fx * 0.4).sin() * (fy * 0.3).sin());
                    let b = 60.0 + 0.6 * fx;
                    let (dx, dy) = (x as f32 - (20.0 + 3.0 * t as f32), y as f32 - h as f32 / 2.0);
                    let px = if dx * dx + dy * dy < 150.0 { [240.0, 220.0, 30.0] } else { [r, g, b] };
                    let c = |v: f32| v.clamp(0.0, 255.0) as u32;
                    img.px[(y * w + x) as usize] = 0xFF00_0000 | c(px[0]) << 16 | c(px[1]) << 8 | c(px[2]);
                }
            }
            Frame::from_image(&img, Colors::default())
        })
        .collect()
}

fn planes(f: &Frame) -> Vec<u8> {
    [&f.y[..], &f.u, &f.v].concat()
}

#[test]
fn hkv_roundtrip_quality_and_size() {
    let src = clip(96, 64, 30);
    let mut e = HkvEncoder::new(hkv::DEFAULT_QUALITY);
    e.keyint = 15;
    let packets: Vec<Vec<u8>> = src.iter().map(|f| e.encode(f).unwrap()).collect();
    let mut d = HkvDecoder::new();
    let mut worst = 99.0f64;
    for (k, (p, s)) in packets.iter().zip(&src).enumerate() {
        let f = d.decode(p).unwrap();
        assert_eq!(f.key, k % 15 == 0);
        assert_eq!((f.w, f.h), (96, 64));
        worst = worst.min(psnr(&planes(f), &planes(s)));
    }
    let total: usize = packets.iter().map(|p| p.len()).sum();
    let raw = 96 * 64 * 3 / 2 * 30;
    let key = (packets[0].len() + packets[15].len()) / 2;
    let inter = (total - 2 * key) / 28;
    std::eprintln!("hkv q{}: PSNR minimo {worst:.2} dB, {total} byte (grezzo {raw}), chiave {key}, inter {inter}", hkv::DEFAULT_QUALITY);
    assert!(worst > 35.0, "PSNR {worst:.2}");
    assert!(total * 10 < raw, "troppo grande: {total}");
    assert!(inter * 3 < key, "inter {inter} vs chiave {key}");
}

#[test]
fn hkv_quality_scale_odd_sizes_and_file() {
    // qualità più alta → più byte e meno errore; dimensioni dispari; file .hkv
    let src = clip(37, 23, 6);
    let mut last = (0usize, 0.0f64);
    for q in [10u8, 50, 90, 100] {
        let mut e = HkvEncoder::new(q);
        let packets: Vec<Vec<u8>> = src.iter().map(|f| e.encode(f).unwrap()).collect();
        let file = hkv::mux(37, 23, (25, 1), &packets);
        let h = hkv::demux(&file).unwrap();
        assert_eq!((h.w, h.h, h.fps, h.packets.len()), (37, 23, (25, 1), 6));
        let mut d = HkvDecoder::new();
        let mut p = 99.0f64;
        for (pk, s) in h.packets.iter().zip(&src) {
            let f = d.decode(pk).unwrap();
            assert_eq!(f.u.len(), 19 * 12);
            p = p.min(psnr(&planes(f), &planes(s)));
        }
        let size = file.len();
        assert!(size > last.0 && p > last.1, "q{q}: {size} byte, {p:.2} dB dopo {last:?}");
        last = (size, p);
    }
    assert!(last.1 > 45.0, "q100: {:.2} dB", last.1);
}

#[test]
fn hkv_static_scene_is_almost_free() {
    let f = clip(64, 64, 1).remove(0);
    let mut e = HkvEncoder::new(80);
    let key = e.encode(&f).unwrap().len();
    let next = e.encode(&f).unwrap().len();
    assert!(next < 16 && next * 20 < key, "{next} vs {key}");
}

/// File troncati o rovinati: errore o fotogramma qualsiasi, mai panic.
#[test]
fn damaged_streams_do_not_panic() {
    let mut s = 0x2545_F491u32;
    let mut rnd = |n: usize| {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s as usize % n.max(1)
    };
    let ivf_b = fixture("vp8_clip.ivf");
    let packets: Vec<Vec<u8>> = ivf(&ivf_b).unwrap().frames.iter().map(|p| p.to_vec()).collect();
    let mut e = HkvEncoder::new(60);
    let hk: Vec<Vec<u8>> = clip(48, 32, 4).iter().map(|f| e.encode(f).unwrap()).collect();
    for round in 0..300 {
        for (set, vp8) in [(&packets, true), (&hk, false)] {
            let mut v8 = Vp8Decoder::new();
            let mut hd = HkvDecoder::new();
            for p in set.iter() {
                let mut p = p.clone();
                match round % 3 {
                    0 => p.truncate(rnd(p.len())),
                    1 => {
                        for _ in 0..1 + rnd(4) {
                            let i = rnd(p.len());
                            p[i] ^= 1 << rnd(8);
                        }
                    }
                    _ => {
                        let i = rnd(p.len());
                        p[i] = rnd(256) as u8;
                    }
                }
                if vp8 {
                    let _ = v8.decode(&p);
                } else {
                    let _ = hd.decode(&p);
                }
            }
        }
    }
    // vettori che escono molto dal quadro: VP8 senza clamping li limita, HKV ripete i bordi
    assert!(Vp8Decoder::new().decode(&[0x10, 0, 0]).is_err());
    assert!(HkvDecoder::new().decode(&[1, 50, 8, 0, 8, 0]).is_err());
}

#[test]
fn ivf_and_animation() {
    let b = fixture("vp8_clip.ivf");
    let f = ivf(&b).unwrap();
    assert_eq!((&f.fourcc, f.w, f.h, f.frames.len()), (b"VP80", 64, 48, 12));
    assert!(ivf(b"RIFF").is_err());
    // un ultimo pacchetto troncato viene scartato
    assert_eq!(ivf(&b[..b.len() - 3]).unwrap().frames.len(), 11);
    let g = animation(&fixture("gif_anim.gif")).unwrap();
    assert!(g.len() > 1);
    assert_eq!(animation(&fixture("png_anim.png")).unwrap().len(), crate::image::decode_frames(&fixture("png_anim.png")).unwrap().len());
    assert!(animation(&fixture("b420.jpg")).is_err());
    let j = mjpeg(&fixture("b420.jpg")).unwrap();
    assert_eq!(j, crate::image::decode(&fixture("b420.jpg")).unwrap());
}

#[test]
fn frame_to_image() {
    let f = Frame::new(3, 3);
    let img = f.to_image();
    assert_eq!((img.w, img.h), (3, 3));
    assert!(img.px.iter().all(|&p| p == 0xFF00_0000));
    let w = Frame { y: vec![235; 9], ..f };
    assert!(w.to_image().px.iter().all(|&p| p == 0xFFFF_FFFF));
}

/// HKV su contenuto vero (la clip VP8 decodificata, con rumore): qualità e peso.
#[test]
fn hkv_on_decoded_video() {
    let b = fixture("vp8_clip.ivf");
    let mut d = Vp8Decoder::new();
    let src: Vec<Frame> = ivf(&b).unwrap().frames.iter().map(|p| d.decode(p).unwrap().clone()).collect();
    let mut e = HkvEncoder::new(hkv::DEFAULT_QUALITY);
    let mut h = HkvDecoder::new();
    let (mut total, mut worst) = (0, 99.0f64);
    for f in &src {
        let p = e.encode(f).unwrap();
        total += p.len();
        worst = worst.min(psnr(&planes(h.decode(&p).unwrap()), &planes(f)));
    }
    // clip piccola e piena di rumore: il caso peggiore, si chiede meno
    std::eprintln!("hkv su clip vp8: {total} byte (vp8 {}), PSNR minimo {worst:.2} dB", b.len());
    assert!(worst > 30.0 && total < b.len() / 2, "{total} byte, {worst:.2} dB");
}

/// HKV su sorgenti di ffmpeg (testsrc2: testo, bordi netti, moto; mandelbrot:
/// dettaglio fine), se c'è ffmpeg: PSNR > 35 dB alla qualità predefinita.
#[test]
fn hkv_on_ffmpeg_sources() {
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("prisma_hkv_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, src, w, h) in [("testsrc2", "testsrc2=size=320x240:rate=25:duration=2", 320, 240), ("mandelbrot", "mandelbrot=size=240x160:rate=25,trim=end_frame=30", 240, 160)] {
        let p = dir.join(format!("{name}.yuv"));
        ffmpeg(&["-f", "lavfi", "-i", src, "-f", "rawvideo", "-pix_fmt", "yuv420p", p.to_str().unwrap()]);
        let raw = std::fs::read(&p).unwrap();
        let (n, c) = (w * h, (w / 2) * (h / 2));
        let mut e = HkvEncoder::new(hkv::DEFAULT_QUALITY);
        let mut d = HkvDecoder::new();
        let (mut total, mut worst, mut frames) = (0, 99.0f64, 0);
        for fr in raw.chunks_exact(n + 2 * c) {
            let f = Frame { w: w as u32, h: h as u32, y: fr[..n].to_vec(), u: fr[n..n + c].to_vec(), v: fr[n + c..].to_vec(), ..Frame::new(1, 1) };
            let pk = e.encode(&f).unwrap();
            total += pk.len();
            worst = worst.min(psnr(&planes(d.decode(&pk).unwrap()), &planes(&f)));
            frames += 1;
        }
        let bpp = total as f64 * 8.0 / (frames * n) as f64;
        std::eprintln!("hkv {name}: {frames} fotogrammi, {total} byte ({bpp:.3} bit/pixel), PSNR minimo {worst:.2} dB");
        assert!(worst > 35.0, "{name}: {worst:.2} dB");
        assert!(bpp < 1.0, "{name}: {bpp:.3} bit/pixel");
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// `PRISMA_BENCH_VIDEO=dir cargo test --release -- --ignored bench_video --nocapture`:
/// tempi di decodifica VP8 (dir/big.ivf) e codifica/decodifica HKV (dir/big.yuv, 1280×720).
#[test]
#[ignore]
fn bench_video() {
    use std::time::Instant;
    let dir = std::env::var("PRISMA_BENCH_VIDEO").unwrap();
    let b = std::fs::read(format!("{dir}/big.ivf")).unwrap();
    let f = ivf(&b).unwrap();
    let mut d = Vp8Decoder::new();
    let t = Instant::now();
    for p in &f.frames {
        d.decode(p).unwrap();
    }
    std::eprintln!("vp8 {}x{}: {} fotogrammi in {:?}", f.w, f.h, f.frames.len(), t.elapsed());
    let raw = std::fs::read(format!("{dir}/big.yuv")).unwrap();
    let (n, c) = (1280 * 720, 640 * 360);
    let frames: Vec<Frame> = raw
        .chunks_exact(n + 2 * c)
        .map(|fr| Frame { w: 1280, h: 720, y: fr[..n].to_vec(), u: fr[n..n + c].to_vec(), v: fr[n + c..].to_vec(), ..Frame::new(1, 1) })
        .collect();
    let mut e = HkvEncoder::new(hkv::DEFAULT_QUALITY);
    let t = Instant::now();
    let pk: Vec<Vec<u8>> = frames.iter().map(|f| e.encode(f).unwrap()).collect();
    let te = t.elapsed();
    let mut d = HkvDecoder::new();
    let t = Instant::now();
    for p in &pk {
        d.decode(p).unwrap();
    }
    std::eprintln!("hkv 1280x720: {} fotogrammi, codifica {te:?}, decodifica {:?}, {} byte", pk.len(), t.elapsed(), pk.iter().map(|p| p.len()).sum::<usize>());
}

/// `Movie` in avanti, indietro e a salti dà sempre l'immagine di una decodifica da capo;
/// vale per VP8 (IVF, WebM), MJPEG (AVI), PNG (MKV), I420 (Y4M) e per l'HKV in MKV.
#[test]
fn movie_any_order() {
    let hkv = {
        let d = container::demux(&fixture("vp8_clip.ivf")).unwrap();
        let mut dec = Decoder::new(&d.tracks[0]).unwrap();
        let mut enc = HkvEncoder::new(80);
        let ps: Vec<Packet> = (d.packets.iter())
            .filter_map(|p| {
                let data = enc.encode(&dec.frame(&p.data).unwrap()?).unwrap();
                Some(Packet { key: data[0] & 1 == 0, data, ..p.clone() })
            })
            .collect();
        let t = Track { codec: Codec::Hkv, tag: *b"HKV1", ..d.tracks[0].clone() };
        container::mux_mkv(&[t], &ps, &d.meta).unwrap()
    };
    for (n, b) in [("vp8_clip.ivf", fixture("vp8_clip.ivf")), ("ct_vp8_opus.webm", fixture("ct_vp8_opus.webm")), ("ct_mjpeg_pcm.avi", fixture("ct_mjpeg_pcm.avi")), ("ct_png_flac.mkv", fixture("ct_png_flac.mkv")), ("ct_raw.y4m", fixture("ct_raw.y4m")), ("hkv", hkv)] {
        let mut m = Movie::open(&b).unwrap();
        assert!(m.ms > 0 && (m.w, m.h) == (64, 48), "{n}");
        let fresh = |t: u64| Movie::open(&b).unwrap().frame(t).cloned().expect(n);
        for t in [0, 100, 101, 300, 40, 0, 450, 200, 10_000] {
            assert!(m.frame(t) == Some(&fresh(t)), "{n} @{t}");
        }
        assert!(fresh(0) != fresh(m.ms), "{n}: fotogrammi tutti uguali");
    }
}
