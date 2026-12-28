//! Robustezza: ogni file di prova, troncato o rovinato a caso, passa per tutti i
//! decodificatori e i separatori (audio, immagini, video, contenitori) senza panic, in tempi e memoria limitati; le "bombe" note
//! (file minuscoli che chiederebbero gigabyte o minuti) vengono rifiutate in fretta.
use prisma::mem::Free;
use prisma::{audio, container, image, probe, video};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// Allocatore che misura il picco di memoria viva.
struct Peak;
static NOW: AtomicUsize = AtomicUsize::new(0);
static TOP: AtomicUsize = AtomicUsize::new(0);
/// Memoria al più per un file, e quella che resta: un filmato la chiede prima di prenderla.
const MOST: usize = 300 << 20;
static LEFT: AtomicUsize = AtomicUsize::new(MOST);

unsafe impl GlobalAlloc for Peak {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let n = NOW.fetch_add(l.size(), Relaxed) + l.size();
        TOP.fetch_max(n, Relaxed);
        LEFT.store(MOST.saturating_sub(n), Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        let n = NOW.fetch_sub(l.size(), Relaxed) - l.size();
        LEFT.store(MOST.saturating_sub(n), Relaxed);
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static A: Peak = Peak;

fn listen<B: AsRef<[u8]>>(s: &mut audio::Stream<B>) {
    for k in 0..6 {
        if k == 3 {
            s.seek(s.frames / 2);
        }
        let _ = s.next_frame();
    }
}

/// Tutti i decodificatori su `b`: (tempo, memoria di picco in più).
fn run(b: &[u8]) -> (Duration, usize) {
    let base = NOW.load(Relaxed);
    TOP.store(base, Relaxed);
    let t = Instant::now();
    let _ = image::decode_frames(b);
    let _ = image::decode(b);
    let _ = image::jpeg::exif(b);
    let _ = audio::decode(b);
    let _ = audio::meta(b);
    let _ = probe::probe(b);
    let _ = audio::tags(b);
    if let Ok(mut s) = audio::Stream::open(b) {
        listen(&mut s);
    }
    if let Some(mut s) = container::demux(b).ok().and_then(|mut d| audio::Stream::track(&mut d)) {
        listen(&mut s);
    }
    if let Ok(d) = container::demux(b) {
        for t in d.tracks.iter().filter(|t| t.codec_private.starts_with(b"OpusHead")) {
            if let Ok(mut o) = audio::opus::OpusDecoder::new(&t.codec_private) {
                let mut v = Vec::new();
                d.packets.iter().filter(|p| p.track == t.id).take(200).for_each(|p| {
                    let _ = o.decode(&p.data, &mut v);
                });
            }
        }
    }
    let mut read = container::from_slice(b);
    if let Ok(mut r) = container::Reader::open(b.len() as u64, &mut read) {
        (0..10_000).map_while(|_| r.next(&mut read).ok().flatten()).for_each(drop);
    }
    if let Ok(mut m) = container::demux_within(b, Free(&LEFT)).and_then(|mut d| video::Movie::take(&mut d)) {
        for t in [m.ms, 0, m.ms / 2, u64::MAX / 2] {
            let _ = m.frame(t);
        }
    }
    let _ = video::hkv::demux(b);
    for c in [container::Codec::Vp8, container::Codec::Vp9] {
        let _ = video::Decoder::new(&container::Track { codec: c, free: Free(&LEFT), ..Default::default() }).unwrap().decode(b);
    }
    let _ = video::HkvDecoder::new().decode(b);
    (t.elapsed(), TOP.load(Relaxed) - base)
}

/// Un'unica funzione di test: il contatore di memoria è globale al processo.
#[test]
fn robust() {
    fixtures();
    bombs();
}

fn fixtures() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data");
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| !matches!(p.extension().and_then(|e| e.to_str()), Some("rgba" | "rgb" | "py" | "s16")))
        .collect();
    files.sort();
    // sviluppo: ROBUST=vp9_ prova solo i file che cominciano così
    if let Ok(pre) = std::env::var("ROBUST") {
        files.retain(|p| p.file_name().unwrap().to_string_lossy().starts_with(&pre));
    }
    assert!(std::env::var("ROBUST").is_ok() || files.len() >= 70, "fixture mancanti: {}", files.len());
    let mut s = 0x2545_F491u32;
    let mut rnd = |n: usize| {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s as usize % n.max(1)
    };
    // in debug basta meno giri: il limite di tempo è largo per lo stesso motivo
    let iters = if cfg!(debug_assertions) { 60 } else { 300 };
    for f in &files {
        let orig = std::fs::read(f).unwrap();
        let name = f.file_name().unwrap().to_string_lossy();
        for k in 0..iters {
            let mut b = orig.clone();
            match k % 5 {
                0 => b.truncate(rnd(b.len())),
                1 => (0..1 + rnd(4)).for_each(|_| {
                    let i = rnd(b.len().min(64));
                    b[i] = rnd(256) as u8;
                }),
                2 => (0..1 + rnd(8)).for_each(|_| {
                    let i = rnd(b.len());
                    b[i] ^= 1 << rnd(8);
                }),
                3 => (0..1 + rnd(4)).for_each(|_| {
                    let i = rnd(b.len().min(400));
                    b[i] = [0, 0xFF, 0x7F, 0x80, 1][rnd(5)];
                }),
                _ => {
                    let i = rnd(b.len());
                    let n = rnd(16).min(b.len() - i);
                    b[i..i + n].iter_mut().for_each(|x| *x = rnd(256) as u8);
                }
            }
            let (t, mem) = run(&b);
            assert!(t < Duration::from_secs(3), "{name} #{k}: {t:?}");
            // il tetto dei decodificatori è 1<<26 pixel (256 MB) per immagine
            assert!(mem < MOST, "{name} #{k}: {} MB", mem >> 20);
        }
    }
}

fn png_chunk(o: &mut Vec<u8>, ty: &[u8], d: &[u8]) {
    o.extend((d.len() as u32).to_be_bytes());
    let s = o.len();
    o.extend(ty);
    o.extend(d);
    let c = image::zlib::crc32(0, &o[s..]);
    o.extend(c.to_be_bytes());
}

/// File ostili minuscoli: errore (o immagine) in fretta e con poca memoria.
fn bombs() {
    let mut all: Vec<(&str, Vec<u8>)> = Vec::new();
    // GIF: tela 8192² e 200 fotogrammi da un pixel (ogni fotogramma copia la tela)
    let mut g = b"GIF89a".to_vec();
    g.extend(8192u16.to_le_bytes());
    g.extend(8192u16.to_le_bytes());
    g.extend([0, 0, 0]);
    (0..200).for_each(|_| g.extend([0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x4C, 0x01, 0]));
    g.push(0x3B);
    all.push(("gif fotogrammi", g));
    // GIF: tela 1×1 con riquadri 16383²
    let mut g = b"GIF89a\x01\0\x01\0\0\0\0".to_vec();
    (0..50).for_each(|_| g.extend([0x2C, 0, 0, 0, 0, 0xFF, 0x3F, 0xFF, 0x3F, 0, 2, 0]));
    g.push(0x3B);
    all.push(("gif riquadri", g));
    // PNG 1×1 il cui IDAT si espande a 20 MB
    let raw = vec![0u8; 20 << 20];
    let mut z = vec![0x78, 0x9C];
    z.extend(image::zlib::deflate(&raw, 1, false));
    z.extend(image::zlib::adler32(1, &raw).to_be_bytes());
    let mut p = b"\x89PNG\r\n\x1a\n".to_vec();
    png_chunk(&mut p, b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 0, 0, 0, 0]);
    png_chunk(&mut p, b"IDAT", &z);
    png_chunk(&mut p, b"IEND", &[]);
    all.push(("png zip", p));
    // JPEG 4000² con la stessa scansione ripetuta 50 volte
    let mut d = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/b444.jpg")).unwrap();
    let sof = d.windows(2).position(|w| w == [0xFF, 0xC0]).unwrap();
    d[sof + 5..sof + 9].copy_from_slice(&[0x0F, 0xA0, 0x0F, 0xA0]);
    let sos = d.windows(2).position(|w| w == [0xFF, 0xDA]).unwrap();
    let seg = d[sos..sos + 2 + (d[sos + 2] as usize) * 256 + d[sos + 3] as usize].to_vec();
    d.truncate(sos);
    (0..50).for_each(|_| d.extend(&seg));
    d.extend([0xFF, 0xD9]);
    all.push(("jpeg scansioni", d));
    // FLAC: intestazione con 2^36 fotogrammi; poi false sincronie a raffica
    let pcm = prisma::Pcm { rate: 44100, channels: 2, data: vec![0; 8] };
    let mut f = audio::encode(&pcm, audio::Format::Flac).unwrap();
    f.truncate(42);
    f[21] |= 0x0F;
    f[22..26].fill(0xFF);
    all.push(("flac fotogrammi dichiarati", f.clone()));
    while f.len() < 300_000 {
        f.extend([0xFF, 0xF8, 0xC0, 0x18, 0x00, 0x00, 0x02]);
    }
    all.push(("flac false sincronie", f));
    // intestazioni enormi senza dati
    all.push(("ppm ascii", b"P3 8000 8000 255\n".to_vec()));
    all.push(("qoi", b"qoif\0\0\x20\0\0\0\x20\0\x04\0".to_vec()));
    all.push(("tga rle", [&[0u8, 0, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF, 0x1F, 0xFF, 0x1F, 32, 0x28][..], &[0xFF; 64]].concat()));
    // MP4: 200000 scatole moov annidate
    let mut m = vec![0, 0, 0, 16, b'f', b't', b'y', b'p', b'i', b's', b'o', b'm', 0, 0, 0, 0];
    for k in (1..=200_000u32).rev() {
        m.extend((k * 8).to_be_bytes());
        m.extend(b"moov");
    }
    all.push(("mp4 annidato", m));
    // AVI I420 131072² (w·h trabocca u32) e VP8 con un fotogramma chiave rotto dopo il cambio di misura
    for f in ["bomba_i420.avi", "bomba_vp8.ivf"] {
        all.push((f, std::fs::read(format!("{}/tests/data/{f}", env!("CARGO_MANIFEST_DIR"))).unwrap()));
    }
    for (name, b) in &all {
        let (t, mem) = run(b);
        assert!(t < Duration::from_secs(if cfg!(debug_assertions) { 20 } else { 2 }), "{name}: {t:?}");
        assert!(mem < 300 << 20, "{name}: {} MB", mem >> 20);
    }
}
