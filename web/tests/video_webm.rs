//! `<video>`: riproduzione a tempo, col suono. I codec si provano in `hvideo` e `prisma`.
use web::video::Player;

fn open(f: &str) -> Player {
    Player::open("v".into(), &std::fs::read(format!("{}/testdata/video/{f}", env!("CARGO_MANIFEST_DIR"))).unwrap()).unwrap()
}

fn shot(p: &Player) -> Option<std::sync::Arc<prisma::video::Shot>> {
    p.movie.as_ref().unwrap().shot.clone()
}

/// Dieci fotogrammi da 100 ms, VP8 e VP9.
#[test]
fn player_segue_il_tempo() {
    for f in ["prova.webm", "vp9_prova.webm"] {
        let mut p = open(f);
        assert_eq!((p.movie.as_ref().unwrap().w, p.movie.as_ref().unwrap().h), (64, 48));
        assert!(!p.advance(100) && p.pos == 0, "fermo finché non parte");
        let mut m = open(f).movie.unwrap();
        let mut at = |ms| {
            m.seek(ms, usize::MAX);
            m.shot.clone()
        };
        let all: Vec<_> = (0..10).map(|i| at(i * 100)).collect();
        assert_eq!(shot(&p), all[0]);
        p.playing = true;
        assert!(p.advance(250) && shot(&p) == all[2]);
        assert!(!p.advance(40), "{f}: lo stesso fotogramma non è una novità");
        // Un salto lungo si recupera un po' per volta, senza fermare chi chiama.
        assert!(p.advance(10_000) && shot(&p) == all[6]);
        assert!(p.advance(10) && shot(&p) == all[9] && p.playing);
        // In fondo si ferma sull'ultimo; ripartendo, o in giro, ricomincia dal primo.
        assert!(!p.advance(10) && !p.playing && shot(&p) == all[9]);
        (p.playing, p.looped) = (true, true);
        assert!(p.advance(10) && shot(&p) == all[0]);
        for _ in 0..11 {
            p.advance(100);
        }
        assert!(p.playing && p.pos == 100 && shot(&p) == all[1], "{f} {}", p.pos);
    }
    assert!(Player::open("v".into(), b"niente").is_none());
}

/// Audio del video alla sua frequenza (Opus a 48 kHz, Vorbis a 44,1): seno a 440 Hz, 1 s.
#[test]
fn suono_alla_sua_frequenza() {
    for (f, rate) in [("suono_opus.webm", 48_000), ("suono_vorbis.webm", 44_100)] {
        let mut p = open(f);
        let a = p.audio.as_mut().unwrap();
        assert_eq!((a.rate, a.channels), (rate, 1), "{f}");
        let mut l: Vec<i32> = Vec::new();
        while let Some(x) = a.next_q31() {
            l.extend(x);
        }
        let r = rate as usize;
        assert!(l.len().abs_diff(r) <= r / 20, "{f}: {} campioni", l.len());
        // 440 Hz: 704 passaggi per lo zero in 0,8 s, e il seno si sente.
        let z = l[r / 10..r * 9 / 10].windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count();
        assert!((702..=706).contains(&z), "{f}: {z} passaggi in 0,8 s");
        assert!(l.iter().map(|x| x.unsigned_abs() >> 16).max().unwrap() > 3000);
    }
}
