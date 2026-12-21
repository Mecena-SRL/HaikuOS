//! Caratteri web: regole `@font-face`, WOFF 1 → sfnt, scelta per famiglia e variante.

use web::font::{choose, faces, has_glyf, sfnt, WebFont};

fn table<'a>(d: &'a [u8], tag: &[u8]) -> &'a [u8] {
    let n = u16::from_be_bytes([d[4], d[5]]) as usize;
    let r = (0..n).map(|i| 12 + 16 * i).find(|&r| &d[r..r + 4] == tag).expect("tabella");
    let be = |o: usize| u32::from_be_bytes(d[o..o + 4].try_into().unwrap()) as usize;
    &d[be(r + 8)..be(r + 8) + be(r + 12)]
}

#[test]
fn woff_decodes_to_the_same_tables() {
    let ttf = include_bytes!("../testdata/font/mini.ttf");
    let out = sfnt(include_bytes!("../testdata/font/mini.woff"), 1 << 20).expect("woff");
    assert!(has_glyf(&out));
    // `head` cambia (data e somma di controllo riscritte da chi ha fatto il WOFF).
    for tag in [b"glyf", b"cmap", b"hmtx", b"loca"] {
        assert_eq!(table(&out, tag), table(ttf, tag));
    }
    assert_eq!(sfnt(ttf, 1 << 20).as_deref(), Some(&ttf[..]));
    assert!(sfnt(b"wOF2xxxx", 1 << 20).is_none());
}

#[test]
fn font_face_rules_pick_a_readable_source() {
    let f = faces("@font-face{font-family:'Mano';src:url(a.woff2) format('woff2'),url(a.woff) format('woff')} \
                   @font-face{font-family:Mano;font-weight:700;font-style:italic;src:url(b.ttf)} \
                   @font-face{font-family:Solo2;src:url(c.woff2) format('woff2')}");
    let got: Vec<(&str, bool, bool, &str)> = f.iter().map(|f| (f.family.as_str(), f.bold, f.italic, f.url.as_str())).collect();
    assert_eq!(got, [("mano", false, false, "a.woff"), ("mano", true, true, "b.ttf")]);
    let w = |b, i| WebFont { family: "mano".into(), bold: b, italic: i, data: Vec::new() };
    let fonts = [w(false, false), w(true, true)];
    assert_eq!(choose(&fonts, &["Altro".into(), "Mano".into()], true, true), 2);
    assert_eq!(choose(&fonts, &["Mano".into()], false, false), 1);
    assert_eq!(choose(&fonts, &["serif".into()], false, false), 0);
}
