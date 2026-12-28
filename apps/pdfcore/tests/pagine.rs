use haiku_pdf::{Doc, Error};

#[test]
fn password_disegno_e_testo() {
    for d in [&include_bytes!("aes256.pdf")[..], include_bytes!("rc4.pdf")] {
        assert_eq!(Doc::open(d.to_vec(), "").err(), Some(Error::Password));
        for p in ["segreto", "padrone"] {
            let doc = Doc::open(d.to_vec(), p).unwrap();
            assert_eq!((doc.pages(), doc.size(0)), (1, (200.0, 100.0)));
            let pg = doc.render(0, 1.0, 0, 0, 200, 100);
            assert_eq!(pg.text, "Segreto uno");
            assert_eq!(haiku_pdf::testo(&pg.text, &pg.chars), "Segreto uno");
            // Il nero sta nella riga del testo, il resto è bianco.
            let ink = |y0: usize, y1: usize| pg.px[y0 * 200..y1 * 200].iter().filter(|&&p| p != 0xFF_FFFF).count();
            assert!(ink(38, 55) > 100 && ink(0, 35) == 0 && ink(60, 100) == 0);
        }
    }
}
