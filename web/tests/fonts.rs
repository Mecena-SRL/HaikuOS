//! Caratteri: regole `@font-face`, WOFF 1 e 2 → sfnt, scelta del file, segni e contorni. I valori
//! attesi dei caratteri finti vengono da HarfBuzz (`testdata/font/genera.py`).

use std::rc::Rc;
use web::font::{sfnt, Face, Family, Font, FontSet, Glyph, Rule, Source, Want};
use web::layout::{ApproxMeasure, TextMeasure};

const ASSE: &[u8] = include_bytes!("../testdata/font/asse.ttf");
const POST: &[u8] = include_bytes!("../testdata/font/post.otf");

fn rules(css: &str) -> Vec<Rule> {
    web::font::rules(css, Default::default())
}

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
    assert!(Font::open(out.clone()).is_some());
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
    assert!(Font::open(out.clone()).is_some());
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

fn want(families: &[&str], weight: u16) -> Want {
    let families = Rc::new(families.iter().map(|f| f.to_string()).collect());
    Want { families, weight, italic: false, stretch: 100.0, size: 0.0, axes: Rc::default(), features: Rc::default() }
}

/// Insieme di caratteri già scaricati: descrizione della regola e file.
fn loaded(fonts: &[(&str, &[u8])]) -> FontSet {
    let mut set = FontSet::default();
    for (css, data) in fonts {
        let r = rules(&format!("@font-face{{font-family:x;src:url(x);{css}}}")).pop().unwrap();
        set.add(r, Font::open(data.to_vec()).unwrap());
    }
    set
}

fn face(fonts: &[(&str, &[u8])], weight: u16, features: &[(&[u8; 4], u16)]) -> Rc<Face> {
    let features = Rc::new(features.iter().map(|f| (*f.0, f.1, 0)).collect());
    loaded(fonts).face(&ApproxMeasure, Want { features, ..want(&["x"], weight) })
}

fn shape(f: &Face, text: &str) -> Vec<Glyph> {
    let mut out = Vec::new();
    f.shape(text, false, &mut out);
    out
}

/// Segni di un testo: numero, avanzamento e spostamento in millesimi di em.
fn signs(f: &Face, text: &str) -> Vec<(u16, i32, i32, i32)> {
    let mil = |v: i32| (v as f32 / 65.536).round() as i32;
    shape(f, text).iter().map(|g| (g.gid, mil(g.adv), mil(g.dx), mil(g.dy))).collect()
}

/// Riquadri dei segni in millesimi di em: sinistra, alto, destra, basso (y verso l'alto).
fn boxes(f: &Face, text: &str) -> Vec<[i32; 4]> {
    shape(f, text).iter().filter_map(|g| f.outline(g).bounds(&[1000.0, 0.0, 0.0, -1000.0, 0.0, 0.0])).map(|b| [b[0], b[3], b[2], b[1]].map(|v| v.round() as i32)).collect()
}

#[test]
fn font_face_rules_pick_a_readable_source() {
    let f = rules("@font-face{font-family:'Mano';src:url(a.woff2) format('woff2'),url(a.woff) format('woff')} \
                   @font-face{font-family:Mano Libera;font-weight:700;font-style:italic;src:local(Arial),url(b.eot),url(b.ttf)} \
                   @font-face{font-family:Var;font-weight:100 900;font-stretch:75% 125%;size-adjust:90%;ascent-override:80%;src:url(c.woff2) format('woff2-variations');unicode-range:U+0-FF, U+131,U+4??} \
                   @font-face{font-family:Morto;src:url(d.svg#x) format('svg')}");
    let url = |s: &str| Source::Url(s.into());
    let got: Vec<_> = f.iter().map(|f| (f.family.as_str(), f.weight, f.italic, f.src.clone())).collect();
    assert_eq!(got, [
        ("mano", (400, 400), false, vec![url("a.woff2"), url("a.woff")]),
        ("mano libera", (700, 700), true, vec![Source::Local("arial".into()), url("b.ttf")]),
        ("var", (100, 900), false, vec![url("c.woff2")]),
    ]);
    assert_eq!((f[2].stretch, f[2].adjust, f[2].line), ((75.0, 125.0), 0.9, [Some(0.8), None, None]));
    assert_eq!(f[2].range, [(0, 0xff), (0x131, 0x131), (0x400, 0x4ff)]);
}

#[test]
fn weights_pick_the_nearest_file() {
    // Lo stesso carattere con la `a` larga quanto dice il peso.
    let wide = |w: u16| {
        let mut d = POST.to_vec();
        let at = table(&d, b"hmtx").as_ptr() as usize - d.as_ptr() as usize;
        d[at + 20..at + 22].copy_from_slice(&w.to_be_bytes());
        d
    };
    let files: Vec<(String, Vec<u8>)> = [200, 400, 600, 900].iter().map(|w| (format!("font-weight:{w}"), wide(*w))).collect();
    let fonts: Vec<(&str, &[u8])> = files.iter().map(|f| (f.0.as_str(), f.1.as_slice())).collect();
    // 500 scende prima di salire oltre, 700 sale, 300 scende.
    let got = [500, 600, 700, 300, 100].map(|w| signs(&face(&fonts, w, &[]), "a")[0].1);
    assert_eq!(got, [400, 600, 900, 200, 200]);
}

#[test]
fn variable_weight_moves_outlines_widths_and_pairs() {
    let at = |w| face(&[("font-weight:100 900", ASSE)], w, &[]);
    assert_eq!(signs(&at(400), "AVÁa$"), [(1, 520, 0, 0), (2, 580, 0, 0), (10, 600, 0, 0), (5, 500, 0, 0), (11, 500, 0, 0)]);
    assert_eq!(signs(&at(650), "AVÁa$"), [(1, 536, 0, 0), (2, 660, 0, 0), (10, 680, 0, 0), (5, 580, 0, 0), (11, 580, 0, 0)]);
    // A pieno peso il dollaro è un altro segno.
    assert_eq!(signs(&at(900), "AVÁa$"), [(1, 540, 0, 0), (2, 680, 0, 0), (10, 700, 0, 0), (5, 600, 0, 0), (17, 620, 0, 0)]);
    assert_eq!(boxes(&at(400), "AVÁa"), [[50, 700, 550, 0], [50, 700, 530, 0], [50, 900, 550, 0], [50, 500, 450, 0]]);
    assert_eq!(boxes(&at(650), "AVÁa"), [[50, 700, 630, 0], [50, 700, 610, 0], [50, 900, 630, 0], [50, 500, 530, 0]]);
    // Una regola che promette un peso solo tiene fermo l'asse e il resto lo fa il grassetto finto.
    let bold = face(&[("", ASSE)], 700, &[]);
    assert_eq!((signs(&bold, "V")[0].1, boxes(&bold, "V")[0]), (580, [29, 721, 551, -21]));
}

#[test]
fn postscript_outlines() {
    let f = face(&[("", POST)], 400, &[]);
    assert_eq!(signs(&f, "AVfia"), [(1, 520, 0, 0), (2, 580, 0, 0), (14, 450, 0, 0), (5, 500, 0, 0)]);
    assert_eq!(boxes(&f, "AV f i a"), [[50, 700, 550, 0], [50, 700, 530, 0], [50, 700, 250, 0], [50, 700, 150, 0], [50, 500, 450, 0]]);
    let at = |w| boxes(&face(&[("font-weight:100 900", include_bytes!("../testdata/font/postvar.otf"))], w, &[]), "Ai");
    assert_eq!([at(400), at(650), at(900)], [500, 580, 600].map(|w| vec![[50, 700, 50 + w, 0], [50, 700, w - 350, 0]]));
}

#[test]
fn ligatures_context_and_spacing() {
    let f = face(&[("", ASSE)], 400, &[]);
    assert_eq!(signs(&f, "fi->"), [(14, 450, 0, 0), (15, 800, 0, 0), (6, 250, 0, 0)]);
    // Con le lettere spaziate, o spente dalla pagina, niente legature.
    let apart = [(3, 300, 0, 0), (4, 200, 0, 0), (7, 400, 0, 0), (8, 400, 0, 0)];
    let mut spaced = Vec::new();
    f.shape("fi->", true, &mut spaced);
    assert_eq!(spaced.iter().map(|g| g.gid).collect::<Vec<_>>(), [3, 4, 7, 8]);
    assert_eq!(signs(&face(&[("", ASSE)], 400, &[(b"liga", 0), (b"calt", 0)]), "fi->"), apart);
    let width = |t: &str, gap| (f.width(t, 100.0, gap) * 100.0).round() / 100.0;
    assert_eq!(width("fi", (0.0, 0.0)), 45.0);
    assert_eq!(width("fi i", (2.0, 5.0)), 30.0 + 20.0 + 25.0 + 20.0 + 4.0 * 2.0 + 5.0);
}

#[test]
fn pairs_spaces_and_accents() {
    let f = face(&[("", ASSE)], 400, &[]);
    assert_eq!(signs(&f, "V A"), [(2, 560, 0, 0), (6, 250, 0, 0), (1, 600, 0, 0)]);
    assert_eq!(signs(&f, "a\u{301}"), [(5, 500, 0, 0), (9, 0, -100, 200)]);
    assert_eq!(signs(&face(&[("", ASSE)], 400, &[(b"kern", 0)]), "AV")[0].1, 600);
    // Un pezzo alla volta si misura come tutto insieme.
    let (mut prev, mut sum) = (None, 0.0);
    for part in ["AV", " ", "A"] {
        let (near, w) = f.width_after(&mut prev, part, 100.0, (0.0, 0.0));
        sum += near + w;
    }
    assert_eq!(sum, f.width("AV A", 100.0, (0.0, 0.0)));
    assert!((sum - (52.0 + 56.0 + 25.0 + 60.0)).abs() < 0.01, "{sum}");
}

#[test]
fn small_caps_real_or_made() {
    assert_eq!(signs(&face(&[("", ASSE)], 400, &[(b"smcp", 1)]), "Aa"), [(1, 600, 0, 0), (16, 450, 0, 0)]);
    // Un carattere senza maiuscoletto: maiuscole più piccole.
    let plain = include_bytes!("../testdata/font/noto-sub.ttf");
    let (small, big) = (face(&[("", plain)], 400, &[(b"smcp", 1)]), face(&[("", plain)], 400, &[]));
    let (s, b) = (signs(&small, "a"), signs(&big, "A"));
    assert!(s[0].0 == b[0].0 && (s[0].1 as f32 - b[0].1 as f32 * 0.7).abs() < 1.0, "{s:?} {b:?}");
}

struct System;

impl TextMeasure for System {
    fn families(&self) -> &'static [Family] {
        static ALL: [Family; 2] = [
            Family { names: &["serif", "times"], files: &[(400, 400, false, || include_bytes!("../testdata/font/noto-sub.ttf"))] },
            Family { names: &[], files: &[(400, 400, false, || ASSE)] },
        ];
        &ALL
    }
}

#[test]
fn fonts_download_only_when_a_letter_needs_them() {
    let set = FontSet::new(rules("@font-face{font-family:Web;src:url(latino.woff2);unicode-range:U+0-FF} \
        @font-face{font-family:Web;src:url(greco.woff2);unicode-range:U+370-3FF} \
        @font-face{font-family:Web;font-weight:700;src:url(forte.woff2)} \
        @font-face{font-family:Casa;src:local(Times),url(casa.woff2)}"));
    let gid = |text: &str| {
        let f = set.face(&System, want(&["Web", "serif"], 400));
        shape(&f, text).iter().map(|g| (g.cut, g.gid)).collect::<Vec<_>>()
    };
    // Intanto scrive il carattere di sistema.
    let before = gid("a");
    assert_eq!(set.wanted(), [(0, vec!["latino.woff2".to_string()])]);
    set.settle(0, Font::open(ASSE.to_vec()));
    assert_ne!(gid("a"), before);
    assert!(set.wanted().is_empty());
    // Uno scaricamento fallito non si ritenta.
    gid("α");
    assert_eq!(set.wanted().len(), 1);
    set.settle(1, None);
    gid("α");
    assert!(set.wanted().is_empty());
    // Un nome di sistema basta: niente da scaricare.
    shape(&set.face(&System, want(&["casa"], 400)), "a");
    assert!(set.wanted().is_empty());
    assert_eq!(set.loaded(), 2);
}

#[test]
fn emoji_have_their_own_colours() {
    let f = FontSet::default().face(&System, want(&["times"], 400));
    let g = shape(&f, "a😀");
    assert!(f.layers(&g[0]).is_none());
    let l: Vec<_> = f.layers(&g[1]).unwrap().iter().map(|(g, c)| (g.gid, c.map(|c| (c.r, c.g, c.b)))).collect();
    assert_eq!(l, [(18, Some((255, 204, 0))), (19, None)]);
    // Senza nessun carattere ogni lettera è mezzo em.
    assert_eq!(FontSet::default().face(&ApproxMeasure, want(&["x"], 400)).width("abc", 10.0, (0.0, 0.0)), 15.0);
}

#[test]
fn fields_are_as_wide_as_the_font_says() {
    let mut images = web::image::ImageCache::default();
    images.fonts = loaded(&[("font-family:A;src:url(a)", ASSE)]);
    let html = "<!DOCTYPE html><style>input,textarea{font:20px A;border:0;padding:0}</style><input size=10><textarea cols=10></textarea>";
    let page = web::render_html_with_images(html, None, &[], &images, (480.0, 272.0), &ApproxMeasure, &Default::default()).1;
    // Segno medio 11,64 → 12 px, il più largo 22: 10 × 12 + (22 − 12); l'area lascia il posto alla barra.
    for w in [130.0, 135.0] {
        assert!(page.boxes.iter().any(|b| b.1.w == w), "{w}: {:?}", page.boxes);
    }
}
