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
