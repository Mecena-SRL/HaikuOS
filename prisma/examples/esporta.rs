//! Riscrive un filmato in MP4 H.264: `cargo run --release --example esporta -- entrata uscita.mp4 [qp] [kbps]`,
//! oppure in DNxHR (MOV, o MXF col suono PCM a 24 bit): `… -- entrata uscita.mov|.mxf lb|sq|hq`.
use prisma::{audio, codec, container, video};

struct Threads(usize);

impl hvideo::Team for Threads {
    fn cores(&self) -> usize {
        self.0
    }
    fn each(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        let next = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..self.0 {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if i >= n {
                        break;
                    }
                    job(i)
                });
            }
        });
    }
}

fn main() {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    hvideo::set_team(Box::leak(Box::new(Box::leak(Box::new(Threads(cores))) as &dyn hvideo::Team)));
    let a: Vec<String> = std::env::args().collect();
    let file = std::fs::read(&a[1]).expect("entrata");
    let mut m = video::Movie::open(&file).expect("filmato");
    // 29,97 e parenti sono in realtà 30000/1001
    let ntsc = (m.fps() * 1.001).round();
    let (fps, den) = if (m.fps() - ntsc / 1.001).abs() < 0.02 {
        (ntsc as u32 * 1000, 1001)
    } else {
        ((m.fps() * 1000.0).round() as u32, 1000)
    };
    let (w, h) = (m.w & !1, m.h & !1);
    let dnx = a.get(3).and_then(|p| match p.as_str() {
        "lb" => Some(video::dnx::Profile::Lb),
        "sq" => Some(video::dnx::Profile::Sq),
        "hq" => Some(video::dnx::Profile::Hq),
        _ => None,
    });
    type Enc = Box<dyn FnMut(&video::Frame) -> (Vec<u8>, bool)>;
    let (mut enc, mut track): (Enc, container::Track) = match dnx {
        Some(p) => {
            let mut e = video::dnx::DnxEncoder::new(w, h, p).expect("DNxHR");
            let t = e.track(fps);
            (Box::new(move |f| (e.encode(f).unwrap(), true)), t)
        }
        None => {
            let mut cfg = video::h264::enc::Config::new(w, h, (fps, den));
            cfg.qp = a.get(3).map_or(cfg.qp, |v| v.parse().unwrap());
            cfg.kbps = a.get(4).map_or(0, |v| v.parse().unwrap());
            let mut e = video::h264::enc::H264Encoder::new(cfg).unwrap();
            let t = container::Track { id: 1, codec: container::Codec::H264, video: true, w, h, timescale: fps, codec_private: e.avcc(), ..Default::default() };
            (Box::new(move |f| e.encode(f).unwrap()), t)
        }
    };
    let mut packets = Vec::new();
    let mut s = 0.0;
    for i in 0..m.frames() {
        m.seek(m.frame_ms(i), usize::MAX);
        let f = m.shot.as_ref().expect("fotogramma").frame();
        let t = std::time::Instant::now();
        let (data, key) = enc(&f);
        s += t.elapsed().as_secs_f32();
        let pts = i as i64 * den as i64;
        packets.push(container::Packet { track: 1, pts, dts: pts, key, data });
    }
    track.id = 1;
    let mut tracks = vec![track];
    // il suono, se c'è e si sa leggere, diventa AAC
    let d = container::demux(&file).expect("contenitore");
    if let Some((t, mut dec)) = d.tracks.iter().filter(|t| !t.video).find_map(|t| Some((t, codec::audio_decoder(t).ok()?))) {
        let mut pcm = Vec::new();
        d.packets.iter().filter(|p| p.track == t.id).for_each(|p| dec.decode(&p.data, &mut pcm).unwrap());
        let skip = dec.delay() * dec.channels() as usize;
        if a[2].ends_with(".mxf") {
            let data = pcm[skip..].iter().flat_map(|v| <[u8; 3]>::try_from(&v.to_le_bytes()[1..]).unwrap()).collect();
            packets.push(container::Packet { track: 2, data, ..Default::default() });
            tracks.push(container::Track { id: 2, codec: container::Codec::Pcm, rate: dec.rate(), channels: dec.channels(), bits: 24, ..Default::default() });
        } else {
        let mut e = audio::aac::enc::AacEncoder::new(dec.rate(), dec.channels(), 96 * dec.channels() as u32).expect("suono");
        for block in pcm[skip..].chunks(1024 * dec.channels() as usize) {
            packets.push(e.encode(block));
        }
        packets.extend(e.finish(pcm[skip..].len() / dec.channels() as usize));
        tracks.push(e.track());
        }
    }
    let frames = packets.iter().filter(|p| p.track == 1).count();
    // verso un .mov si aggiunge il timecode, da 10:00:00:00 come si usa per le consegne
    let time = prisma::timecode::Timecode { frame: 10 * 3600 * fps.div_ceil(den), rate: (fps, den), drop: false };
    let out = if a[2].ends_with(".mxf") {
        let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos().to_be_bytes();
        container::mxf::mux(&tracks, &packets, (fps, den), time, id)
    } else if a[2].ends_with(".mov") {
        container::mp4::mov(&tracks, &packets, &Default::default(), Some(time))
    } else {
        container::mp4::mux(&tracks, &packets, &Default::default())
    }
    .unwrap();
    std::fs::write(&a[2], &out).expect("uscita");
    println!("{} fotogrammi in {s:.2} s ({:.1} al secondo), {} KB", frames, frames as f32 / s, out.len() / 1024);
}
