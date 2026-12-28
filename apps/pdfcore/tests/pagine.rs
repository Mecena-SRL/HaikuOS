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

#[test]
fn testo_firma_e_moduli() {
    let ap = "<</Type/XObject/Subtype/Form/BBox[0 0 10 10]/Length 12>>\nstream\n0 0 10 10 re f\nendstream";
    let mut pdf = format!("%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Count 1/Kids[3 0 R]>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]/Annots[4 0 R 5 0 R]>>endobj\n4 0 obj<</Type/Annot/Subtype/Widget/FT/Tx/T(nome)/Rect[20 160 180 180]>>endobj\n5 0 obj<</Type/Annot/Subtype/Widget/FT/Btn/T(si)/Rect[20 120 30 130]/AS/Off/AP<</N<</Si 6 0 R/Off 7 0 R>>>>>>endobj\n6 0 obj{ap}endobj\n7 0 obj<</Type/XObject/Subtype/Form/BBox[0 0 10 10]/Length 0>>\nstream\n\nendstream endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n").into_bytes();
    let apply = |pdf: &mut Vec<u8>, f: &dyn Fn(&Doc) -> Option<Vec<u8>>| {
        let tail = f(&Doc::open(pdf.clone(), "").unwrap()).unwrap();
        pdf.extend(tail);
    };
    let fields = Doc::open(pdf.clone(), "").unwrap().fields(0);
    assert_eq!((fields.len(), fields[0].r, fields[1].kind), (2, [20.0, 20.0, 180.0, 40.0], haiku_pdf::Kind::Check(false)));
    apply(&mut pdf, &|d| d.set_field(0, 4, "Ivo Rossi è qui"));
    apply(&mut pdf, &|d| d.set_field(0, 5, ""));
    apply(&mut pdf, &|d| d.add_text(0, (20.0, 100.0), "Ciao (mondo)", 12.0));
    apply(&mut pdf, &|d| d.add_ink(0, [20.0, 150.0, 120.0, 190.0], &[vec![(0.0, 0.5), (1.0, 0.5)]]));
    let doc = Doc::open(pdf, "").unwrap();
    let fields = doc.fields(0);
    assert_eq!((fields[0].value.as_str(), fields[1].kind), ("Ivo Rossi è qui", haiku_pdf::Kind::Check(true)));
    let p = doc.render(0, 1.0, 0, 0, 200, 200);
    let ink = |x0: usize, y0: usize, x1: usize, y1: usize| (y0..y1).flat_map(|y| (x0..x1).map(move |x| (x, y))).filter(|&(x, y)| p.px[y * 200 + x] != 0xFF_FFFF).count();
    assert!(ink(20, 20, 180, 40) > 50 && ink(20, 70, 30, 80) == 100 && ink(20, 100, 120, 116) > 40 && ink(20, 168, 120, 172) > 90, "{} {} {} {}", ink(20, 20, 180, 40), ink(20, 70, 30, 80), ink(20, 100, 120, 116), ink(20, 168, 120, 172));
    assert!(p.text.contains("Ciao (mondo)"), "{}", p.text);
}

#[test]
fn riordina_togli_e_unisci() {
    let pdf = |words: &[&str]| {
        let mut s = format!("%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Count {}/MediaBox[0 0 200 100]/Resources<</Font<</F 3 0 R>>>>/Kids[", words.len());
        (0..words.len()).for_each(|i| s.push_str(&format!("{} 0 R ", 4 + i * 2)));
        s.push_str("]>>endobj\n3 0 obj<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>endobj\n");
        for (i, w) in words.iter().enumerate() {
            let c = format!("BT /F 20 Tf 20 40 Td ({w}) Tj ET");
            s.push_str(&format!("{} 0 obj<</Type/Page/Parent 2 0 R/Contents {} 0 R>>endobj\n{} 0 obj<</Length {}>>\nstream\n{c}\nendstream endobj\n", 4 + i * 2, 5 + i * 2, 5 + i * 2, c.len()));
        }
        s.push_str("trailer<</Root 1 0 R>>\n%%EOF\n");
        Doc::open(s.into_bytes(), "").unwrap()
    };
    let (a, b) = (pdf(&["uno", "segreto", "tre"]), pdf(&["quattro"]));
    let out = haiku_pdf::compose(&[&a, &b], &[(0, 2, 90), (0, 0, 0), (1, 0, 0)]).unwrap();
    // La pagina tolta non resta nel file.
    assert!(!out.windows(7).any(|w| w == b"segreto"));
    let d = Doc::open(out, "").unwrap();
    assert_eq!((d.pages(), d.size(0), d.size(1)), (3, (100.0, 200.0), (200.0, 100.0)));
    assert_eq!([0, 1, 2].map(|p| d.letters(p).0), ["tre", "uno", "quattro"]);
}

#[test]
fn scelta_e_togli() {
    let mut pdf = Vec::from(&b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Count 1/Kids[3 0 R]>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]/Annots[4 0 R]>>endobj\n4 0 obj<</Type/Annot/Subtype/Widget/FT/Ch/Ff 131072/T(citta)/Rect[20 160 180 180]/Opt[[(mi)(Milano)][(rm)(Roma)]]/V(mi)>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n"[..]);
    let apply = |pdf: &mut Vec<u8>, f: &dyn Fn(&Doc) -> Option<Vec<u8>>| {
        let tail = f(&Doc::open(pdf.clone(), "").unwrap()).unwrap();
        pdf.extend_from_slice(&tail);
    };
    apply(&mut pdf, &|d| d.set_field(0, 4, "rm"));
    apply(&mut pdf, &|d| d.add_text(0, (20.0, 100.0), "da togliere", 12.0));
    let d = Doc::open(pdf.clone(), "").unwrap();
    let f = &d.fields(0)[0];
    assert_eq!((f.value.as_str(), f.options.len()), ("rm", 2));
    let (r, id) = d.marks(0)[0];
    assert_eq!((r[0], r[1]), (20.0, 100.0));
    let pdf = d.remove(0, id).unwrap();
    // Nel file salvato non resta niente di quel che si è tolto: né il testo, né il suo disegno.
    let hex: String = "da togliere".bytes().map(|b| format!("{b:02X}")).collect();
    for old in ["da togliere", &hex, "/FreeText"] {
        assert!(!pdf.windows(old.len()).any(|w| w == old.as_bytes()), "{old}");
    }
    let d = Doc::open(pdf, "").unwrap();
    assert!(d.marks(0).is_empty() && d.fields(0).len() == 1);
}
