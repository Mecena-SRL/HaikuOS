//! Un file aperto con un'app isolata che lo ha già avuto: le si riapre lui, non anche quelli arrivati dopo.
use haiku_desk::app::AppKind;
use haiku_desk::apps::iso::{set_hooks, Hooks};
use haiku_desk::fs::Kind;
use haiku_desk::Desk;
use std::sync::Mutex;

static TASTI: Mutex<Vec<u32>> = Mutex::new(Vec::new());

#[test]
fn si_riapre_solo_quello_scelto() {
    set_hooks(Hooks {
        seq: |_| None,
        surf: |_, _| false,
        big: || true,
        load: |_| Err("no"),
        frame: |_, _, _, _| true,
        wants: |_| 0,
        key: |_, k| {
            TASTI.lock().unwrap().push(k);
            true
        },
        close: |_| {},
        req: |_| None,
        answer: |_, _| {},
        sorda: |_| false,
    });
    haiku_desk::setup::finish();
    let mut d = Desk::new(1280, 800, 256);
    let brani: Vec<_> = (0..3)
        .map(|i| {
            let pcm = prisma::Pcm { rate: 8000, channels: 1, data: vec![i; 8000] };
            let b = prisma::audio::encode(&pcm, prisma::audio::Format::Wav).unwrap();
            let n = b.len() as u64;
            d.fs.add(d.fs.music, &format!("{i}.wav"), Kind::Office(b), n, 0)
        })
        .collect();
    let mut apri = |i: usize| {
        TASTI.lock().unwrap().clear();
        d.open(AppKind::Music, Some(brani[i]));
        for _ in 0..4 {
            d.tick(d.now + 50);
        }
        // `KEY_OPEN | numero del file`.
        TASTI.lock().unwrap().iter().filter(|&&k| k & 0xF800_0000 == 0x0800_0000).map(|k| k & 0xFFFF).collect::<Vec<_>>()
    };
    assert_eq!([apri(0), apri(1), apri(2)], [[1], [2], [3]]);
    assert_eq!([apri(0), apri(2), apri(1)], [[1], [3], [2]]);
}
