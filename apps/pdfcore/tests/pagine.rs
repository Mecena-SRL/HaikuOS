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

#[test]
fn evidenzia_in_coda() {
    let mut pdf = Vec::from(&b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Count 1/Kids[3 0 R]>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]/Rotate 90>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n"[..]);
    let doc = Doc::open(pdf.clone(), "").unwrap();
    let tail = doc.highlight(0, &[[10.0, 20.0, 60.0, 34.0]]).unwrap();
    pdf.extend_from_slice(&tail);
    let doc = Doc::open(pdf, "").unwrap();
    assert_eq!((doc.pages(), doc.size(0)), (1, (100.0, 200.0)));
    let px = doc.render(0, 1.0, 0, 0, 100, 200).px;
    // Giallo dove si è chiesto (coi punti dello schermo), bianco accanto.
    let (c, out) = (px[27 * 100 + 35], px[27 * 100 + 80]);
    assert!(c & 0xFF < 0x80 && c >> 16 > 0xF0 && out == 0xFF_FFFF, "{c:06x} {out:06x}");
    assert!(px[10 * 100 + 35] == 0xFF_FFFF && px[60 * 100 + 35] == 0xFF_FFFF);
}
