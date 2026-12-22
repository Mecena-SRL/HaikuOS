//! Caratteri web: regole `@font-face`, WOFF 1 e 2 → sfnt, scelta per famiglia e variante.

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

/// Confronta un WOFF2 decodificato con il TrueType d'origine: `glyf`/`loca` ricostruiti tornano
/// identici byte per byte (stesso riempimento e stessa codifica dei flag di fontTools); di `head`
/// cambiano somma di controllo, bit 11 dei flag (trasformazione WOFF2) e data di modifica.
fn same_font(ttf: &[u8], woff2: &[u8]) -> Vec<u8> {
    let out = sfnt(woff2, 1 << 20).expect("woff2");
    assert!(has_glyf(&out));
    for tag in [b"glyf", b"loca", b"cmap", b"hmtx", b"hhea", b"maxp", b"name", b"post", b"OS/2"] {
        assert!(table(&out, tag) == table(ttf, tag), "{}", String::from_utf8_lossy(tag));
    }
    assert_eq!(table(&out, b"head")[36..], table(ttf, b"head")[36..]);
    out
}

#[test]
fn woff2_decodes_to_the_same_tables() {
    let ttf = include_bytes!("../testdata/font/mini.ttf");
    same_font(ttf, include_bytes!("../testdata/font/mini.woff2"));
}

#[test]
fn woff2_composites_instructions_and_hmtx_transform() {
    // Sottoinsieme di Noto Serif (73 glifi, 9 composti accentati) con istruzioni su `a` ed `eacute`,
    // OVERLAP_SIMPLE su `o`, coda monospaziata in `hmtx` e `hmtx` trasformato (versione 1).
    let ttf = include_bytes!("../testdata/font/noto-sub.ttf");
    let woff2 = include_bytes!("../testdata/font/noto-sub.woff2");
    let out = same_font(ttf, woff2);
    let (glyf, loca) = (table(&out, b"glyf"), table(&out, b"loca"));
    let composites = loca.chunks(2).map(|c| 2 * u16::from_be_bytes([c[0], c[1]]) as usize).collect::<Vec<_>>();
    let composites = composites.windows(2).filter(|w| w[1] > w[0] && glyf[w[0]..w[0] + 2] == [0xff, 0xff]).count();
    assert_eq!(composites, 9);
    for n in [0, 48, woff2.len() / 2, woff2.len() - 8] {
        assert!(sfnt(&woff2[..n], 1 << 20).is_none(), "troncato a {n}");
    }
    assert!(sfnt(woff2, 4096).is_none(), "limite ignorato");
}

#[test]
fn font_face_rules_pick_a_readable_source() {
    let f = faces("@font-face{font-family:'Mano';src:url(a.woff2) format('woff2'),url(a.woff) format('woff')} \
                   @font-face{font-family:Mano;font-weight:700;font-style:italic;src:url(b.ttf)} \
                   @font-face{font-family:Solo2;src:url(c.woff2) format('woff2')}");
    let got: Vec<(&str, bool, bool, &str)> = f.iter().map(|f| (f.family.as_str(), f.bold, f.italic, f.url.as_str())).collect();
    assert_eq!(got, [("mano", false, false, "a.woff2"), ("mano", true, true, "b.ttf"), ("solo2", false, false, "c.woff2")]);
    let w = |b, i| WebFont { family: "mano".into(), bold: b, italic: i, data: Vec::new() };
    let fonts = [w(false, false), w(true, true)];
    assert_eq!(choose(&fonts, &["Altro".into(), "Mano".into()], true, true), 2);
    assert_eq!(choose(&fonts, &["Mano".into()], false, false), 1);
    assert_eq!(choose(&fonts, &["serif".into()], false, false), 0);
}
