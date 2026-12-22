//! `<video>`: riproduzione a tempo, col suono. I codec si provano in `hvideo` e `prisma`.
use web::video::Player;

fn open(f: &str) -> Player {
    Player::open("v".into(), &std::fs::read(format!("{}/testdata/video/{f}", env!("CARGO_MANIFEST_DIR"))).unwrap()).unwrap()
}

/// Dieci fotogrammi da 100 ms, VP8 e VP9.
#[test]
fn player_segue_il_tempo() {
    for f in ["prova.webm", "vp9_prova.webm"] {
        let mut p = open(f);
        assert_eq!((p.movie.w, p.movie.h), (64, 48));
        assert!(!p.advance(100) && p.pos == 0, "fermo finché non parte");
        let mut m = open(f).movie;
        let mut at = |ms| {
            m.seek(ms, usize::MAX);
            m.shot.clone()
        };
        let all: Vec<_> = (0..10).map(|i| at(i * 100)).collect();
        assert_eq!(p.movie.shot, all[0]);
        p.playing = true;
        assert!(p.advance(250) && p.movie.shot == all[2]);
        assert!(!p.advance(40), "{f}: lo stesso fotogramma non è una novità");
        // Un salto lungo si recupera un po' per volta, senza fermare chi chiama.
        assert!(p.advance(10_000) && p.movie.shot == all[6]);
        assert!(p.advance(10) && p.movie.shot == all[9] && p.playing);
        // In fondo si ferma sull'ultimo; ripartendo, o in giro, ricomincia dal primo.
        assert!(!p.advance(10) && !p.playing && p.movie.shot == all[9]);
        (p.playing, p.looped) = (true, true);
        assert!(p.advance(10) && p.movie.shot == all[0]);
        for _ in 0..11 {
            p.advance(100);
        }
        assert!(p.playing && p.pos == 100 && p.movie.shot == all[1], "{f} {}", p.pos);
    }
    assert!(Player::open("v".into(), b"niente").is_none());
}

/// Audio del video (Opus a 48 kHz, Vorbis a 44,1 kHz): seno a 440 Hz, 1 s, portato a 48 kHz stereo.
#[test]
fn audio_opus_e_vorbis_a_48k() {
    for f in ["suono_opus.webm", "suono_vorbis.webm"] {
        let mut p = open(f);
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
