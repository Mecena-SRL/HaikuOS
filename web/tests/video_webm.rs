//! WebM: indice dei fotogrammi e riproduzione a tempo.
use web::video::{vp8::Decoder, webm, Player};

const CLIP: &[u8] = include_bytes!("../testdata/video/prova.webm");

#[test]
fn webm_indice_dei_fotogrammi() {
    let w = webm::parse(CLIP).unwrap();
    assert_eq!((w.width, w.height, w.frames.len()), (64, 48, 10));
    assert_eq!(w.frames.iter().map(|f| f.ms).collect::<Vec<_>>(), (0..10).map(|i| i * 100).collect::<Vec<_>>());
    assert!(w.frames[0].key && !w.frames[1].key);
    assert!(webm::parse(&CLIP[..40]).is_err());
}

#[test]
fn player_segue_il_tempo() {
    let (mut p, first) = Player::open("v".into(), CLIP.to_vec()).unwrap();
    assert_eq!((first.width, first.height), (64, 48));
    assert!(p.advance(100).is_none(), "fermo finché non parte");
    p.playing = true;
    let w = webm::parse(CLIP).unwrap();
    let mut d = Decoder::new();
    let all: Vec<_> = w.frames.iter().map(|f| d.decode(&CLIP[f.at..f.at + f.len]).unwrap().unwrap()).collect();
    assert_eq!(p.advance(250).unwrap().pixels, all[2].pixels);
    assert_eq!(p.advance(10_000).unwrap().pixels, all[9].pixels);
    assert!(!p.playing || p.advance(10).is_none());
    // In loop ricomincia dal primo.
    p.looped = true;
    p.playing = true;
    assert_eq!(p.advance(10).unwrap().pixels, all[0].pixels);
}

/// Audio del video (Opus a 48 kHz, Vorbis a 44,1 kHz): seno a 440 Hz, 1 s, portato a 48 kHz stereo.
#[test]
fn audio_opus_e_vorbis_a_48k() {
    for f in ["suono_opus.webm", "suono_vorbis.webm"] {
        let data = std::fs::read(format!("{}/testdata/video/{f}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let (mut p, _) = Player::open("v".into(), data).unwrap();
        assert!(p.audio.is_some(), "{f}");
        (p.playing, p.sound) = (true, true);
        let mut pcm = Vec::new();
        for _ in 0..12 {
            p.advance(100);
            pcm.extend(p.audio.as_mut().unwrap().out.drain(..));
        }
        let n = pcm.len() / 2;
        assert!((46_000..=50_000).contains(&n), "{f}: {n} campioni");
        let l: Vec<i16> = pcm.iter().step_by(2).copied().collect();
        assert_eq!(l, pcm.iter().skip(1).step_by(2).copied().collect::<Vec<_>>(), "mono su due canali");
        // 440 Hz: ~880 passaggi per lo zero al secondo, e il seno si sente.
        let z = l[4800..43_200].windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
        assert!((680..=730).contains(&z), "{f}: {z} passaggi in 0,8 s");
        assert!(l.iter().map(|&x| x.unsigned_abs()).max().unwrap() > 3000);
    }
}
