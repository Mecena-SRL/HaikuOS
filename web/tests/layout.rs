//! Layout: geometrie calcolate a mano con `ApproxMeasure` (0,5 em per carattere, 16 px → 8 px).
//! Viewport minimo di progetto 480×272 (prima PSP), più una prova a 1280×800.

mod comune;

use web::css::selector::MatchState;
use web::css::values::Color;
use web::layout::{ApproxMeasure, Item, Page, Rect, View};
use web::url::Url;

const PSP: (f32, f32) = (480.0, 272.0);

fn page(html: &str, vp: (f32, f32)) -> Page {
    let base = Url::parse("https://example.org/dir/index.html").unwrap();
    web::render_html(html, Some(&base), &[], vp, &ApproxMeasure, &MatchState::default()).1
}

use comune::words as texts;

/// Comandi di testo interi.
fn runs(p: &Page) -> Vec<&str> {
    p.items.iter().filter_map(|i| match i { Item::Text { text, .. } => Some(text.trim_end()), _ => None }).collect()
}

fn rects(p: &Page, color: Color) -> Vec<Rect> {
    p.items
        .iter()
        .filter_map(|i| match i {
            Item::Rect { rect, color: c } if *c == color => Some(*rect),
            _ => None,
        })
        .collect()
}

const RED: Color = Color::rgb(255, 0, 0);
const BLUE: Color = Color::rgb(0, 0, 255);

#[test]
fn block_width_padding_border_and_auto_margins() {
    let p = page(
        "<!DOCTYPE html><style>body{margin:0} div{width:200px;padding:10px;border:5px solid red;margin:0 auto;background:blue}</style><div>x</div>",
        PSP,
    );
    let bg = rects(&p, BLUE);
    // Bordo largo 200 + 2·10 + 2·5 = 230, centrato in 480 → x = 125; una riga è alta 13 + 3 + 3 px.
    assert_eq!(bg[0], Rect { x: 125.0, y: 0.0, w: 230.0, h: 19.0 + 30.0 });
    let t = texts(&p);
    assert_eq!((t[0].1, t[0].0.as_str()), (140.0, "x"));
}

#[test]
fn box_sizing_and_max_width() {
    let p = page(
        "<!DOCTYPE html><style>body{margin:0} #a{box-sizing:border-box;width:100px;padding:10px;background:red} #b{max-width:300px;margin:0 auto;background:blue}</style><div id=a>a</div><div id=b>b</div>",
        PSP,
    );
    assert_eq!(rects(&p, RED)[0].w, 100.0);
    let b = rects(&p, BLUE)[0];
    assert_eq!((b.x, b.w), (90.0, 300.0));
}

#[test]
fn sibling_margins_collapse() {
    let p = page(
        "<!DOCTYPE html><style>body{margin:0} p{margin:20px 0;line-height:20px} .n{margin-top:-5px}</style><p>a</p><p>b</p><p class=n>c</p>",
        PSP,
    );
    let t = texts(&p);
    // Primo p a y = 20 (margine del primo figlio, senza collasso col genitore);
    // tra a e b: max(20, 20) = 20; tra b e c: 20 + (-5) = 15.
    let ys: Vec<f32> = t.iter().map(|x| x.2 - (20.0 - 16.0) / 2.0).collect();
    assert_eq!(ys, vec![20.0, 60.0, 95.0]);
}

#[test]
fn line_breaking_and_text_align() {
    // Ogni carattere 8 px; spazio 8 px. Larghezza 100: "aaaa bbbb cccc" → "aaaa bbbb" (72) + "cccc".
    let p = page(
        "<!DOCTYPE html><style>body{margin:0} div{width:100px;line-height:20px}</style><div>aaaa bbbb cccc</div><div style='text-align:right'>dd</div><div style='text-align:center'>ee</div>",
        PSP,
    );
    let t = texts(&p);
    assert_eq!(t[0].0, "aaaa");
    assert_eq!((t[1].1, t[1].2), (40.0, 2.0));
    assert_eq!((t[2].1, t[2].2), (0.0, 22.0));
    assert_eq!(t[3].1, 84.0, "right: 100 - 16");
    assert_eq!(t[4].1, 42.0, "center: (100 - 16) / 2");
}

#[test]
fn whitespace_collapsing_and_pre() {
    let p = page("<!DOCTYPE html><p>  a   b\n c  </p><pre>x  y\nz</pre>", PSP);
    assert_eq!(runs(&p), ["a b c", "x  y", "z"]);
    let p2 = page("<!DOCTYPE html><p style='white-space:nowrap;width:10px'>aa bb cc</p>", PSP);
    let ys: Vec<f32> = texts(&p2).iter().map(|x| x.2).collect();
    assert!(ys.windows(2).all(|w| w[0] == w[1]), "nowrap: una sola riga");
}

#[test]
fn inline_styles_links_and_br() {
    let p = page("<!DOCTYPE html><p>uno <b>due</b> <a href='../x.html'>tre</a><br>quattro</p>", PSP);
    let items: Vec<&Item> = p.items.iter().filter(|i| matches!(i, Item::Text { text, .. } if !text.trim().is_empty())).collect();
    match items[1] {
        Item::Text { text, face, .. } => assert!(text == "due" && face.want.weight == 700),
        _ => unreachable!(),
    }
    match items[2] {
        Item::Text { underline, color, .. } => assert!(*underline && *color == Color::rgb(0, 0, 0xee)),
        _ => unreachable!(),
    }
    let t = texts(&p);
    assert!(t[3].2 > t[0].2, "<br> manda a capo");
    let link = &p.links[0];
    assert_eq!(p.hrefs[link.link as usize - 1], "https://example.org/x.html");
    assert_eq!(p.link_at(link.rect.x + 1.0, link.rect.y + 1.0), Some("https://example.org/x.html"));
    assert_eq!(p.link_at(0.0, 0.0), None);
}

#[test]
fn lists_get_markers() {
    let p = page("<!DOCTYPE html><ul><li>a</li></ul><ol start=3><li>b</li><li>c</li></ol><ol style='list-style-type:upper-roman'><li>d</li></ol>", PSP);
    assert!(p.items.iter().any(|i| matches!(i, Item::Bullet { .. })));
    let t: Vec<String> = texts(&p).into_iter().map(|x| x.0).collect();
    assert!(t.contains(&"3.".to_string()) && t.contains(&"4.".to_string()) && t.contains(&"I.".to_string()), "{t:?}");
}

#[test]
fn flex_row_grow_and_justify() {
    let p = page(
        "<!DOCTYPE html><style>body{margin:0} .f{display:flex;width:300px} .a{width:50px;background:red} .b{flex:1;background:blue}</style>\
         <div class=f><div class=a>a</div><div class=b>b</div></div>\
         <div class=f style='justify-content:space-between'><div class=a>x</div><div class=a>y</div></div>",
        PSP,
    );
    let a = rects(&p, RED);
    let b = rects(&p, BLUE);
    assert_eq!((a[0].x, a[0].w), (0.0, 50.0));
    assert_eq!((b[0].x, b[0].w), (50.0, 250.0));
    assert_eq!(a[0].h, b[0].h, "stretch: stessa altezza");
    assert_eq!((a[1].x, a[2].x), (0.0, 250.0));
}

#[test]
fn flex_wrap_gap_and_column() {
    let p = page(
        "<!DOCTYPE html><style>body{margin:0} .f{display:flex;flex-wrap:wrap;gap:10px;width:200px} .i{width:90px;height:10px;background:red}\
         .c{display:flex;flex-direction:column;align-items:center;width:200px} .k{width:40px;height:10px;background:blue}</style>\
         <div class=f><div class=i></div><div class=i></div><div class=i></div></div><div class=c><div class=k></div><div class=k></div></div>",
        PSP,
    );
    let r = rects(&p, RED);
    assert_eq!((r[0].x, r[0].y), (0.0, 0.0));
    assert_eq!((r[1].x, r[1].y), (100.0, 0.0));
    assert_eq!((r[2].x, r[2].y), (0.0, 20.0), "terza va a capo dopo il gap");
    let k = rects(&p, BLUE);
    assert_eq!((k[0].x, k[0].y, k[1].y), (80.0, 30.0, 40.0));
}

#[test]
fn tables_share_width_by_content() {
    let p = page(
        "<!DOCTYPE html><style>body{margin:0} td{padding:0}</style><table><tr><td>aa</td><td>bbbbbbbb</td></tr><tr><td colspan=2>c</td></tr></table>",
        PSP,
    );
    let t = texts(&p);
    // Colonne max-content 16 e 64, spaziatura 2: x = 2 e 2 + 16 + 2 = 20.
    assert_eq!(t[0].1, 2.0);
    assert_eq!(t[1].1, 20.0);
    assert_eq!(t[2].1, 2.0);
    assert!(t[2].2 > t[0].2);
}

#[test]
fn images_are_placeholders_with_resolved_src() {
    let p = page("<!DOCTYPE html><p><img src=a.png width=40 height=30 alt=Logo> testo</p>", PSP);
    let img = p.items.iter().find_map(|i| match i {
        Item::Image { rect, src, alt, .. } => Some((*rect, src.clone(), alt.clone())),
        _ => None,
    });
    let (rect, src, alt) = img.expect("segnaposto");
    assert_eq!((rect.w, rect.h), (40.0, 30.0));
    assert_eq!(src.as_deref(), Some("https://example.org/dir/a.png"));
    assert_eq!(alt, "Logo");
}

#[test]
fn display_none_hidden_and_body_background() {
    let p = page("<!DOCTYPE html><body style='background:#eee'><p style='display:none'>no</p><p style='visibility:hidden'>nascosto</p><p>si</p>", PSP);
    assert_eq!(runs(&p), ["si"]);
    assert_eq!(p.background, Color::rgb(0xee, 0xee, 0xee));
    assert!(p.height >= 272.0);
}

#[test]
fn media_query_changes_layout_between_psp_and_hd() {
    let html = "<!DOCTYPE html><style>body{margin:0} .s{display:none} @media (min-width: 1000px){ .s{display:block} }</style><div class=s>laterale</div><div>main</div>";
    assert_eq!(page(html, PSP).text(), "main");
    assert_eq!(page(html, (1280.0, 800.0)).text(), "laterale main");
}

#[test]
fn realistic_page_does_not_panic_and_fits() {
    let html = r#"<!DOCTYPE html><html lang=it><head><title>Notizie</title>
      <style>:root{--accent:#c00} header{display:flex;justify-content:space-between;padding:8px;background:var(--accent);color:white}
      nav a{margin-left:1em;color:inherit} main{max-width:60em;margin:auto;padding:0 1em} article{border-bottom:1px solid #ccc}
      .card{display:inline-block;width:120px;margin:4px;padding:4px;border:1px solid #999}
      footer{font-size:small;text-align:center}</style></head>
      <body><header><b>Testata</b><nav><a href=/>Home</a><a href=/sport>Sport</a></nav></header>
      <main><article><h1>Titolo lungo che deve andare a capo su uno schermo piccolo</h1><p>Testo <em>enfatico</em> e <code>codice</code>.</p>
      <div><span class=card>Uno</span><span class=card>Due</span><span class=card>Tre</span><span class=card>Quattro</span></div>
      <table border=1><tr><th>A</th><th>B</th></tr><tr><td>1</td><td>2</td></tr></table>
      <form><input name=q placeholder=Cerca><button>Vai</button><select><option>x<option selected>y</select></form></article></main>
      <footer>© 2026</footer></body></html>"#;
    for vp in [PSP, (1280.0, 800.0), (1920.0, 1080.0)] {
        let p = page(html, vp);
        assert!(p.text().contains("Testata") && p.text().contains("2026"));
        assert!(p.hrefs.iter().any(|h| h == "https://example.org/sport"));
        // A 480 px il titolo va su più righe; niente deve sbordare oltre la larghezza a destra
        // tranne parole singole più lunghe della riga.
        assert!(p.width <= vp.0 + 1.0, "pagina più larga della finestra a {vp:?}: {}", p.width);
    }
}

#[test]
fn pseudo_elementi_before_e_after_con_content() {
    let p = page(
        "<style>a::before{content:'[';color:#f00}a::after{content:' ' attr(href) ']'}\
         p::after{content:none}b:before{content:\"*\"}</style>\
         <p><a href='/x'>link</a></p><p><b>t</b></p>",
        (480.0, 272.0),
    );
    let all: String = texts(&p).iter().map(|(t, _, _)| t.as_str()).collect::<Vec<_>>().join("|");
    assert!(all.contains('['), "{all}");
    assert!(all.contains("/x"), "{all}");
    assert!(all.contains('*'), "{all}");
    let (i0, i1) = (all.find('[').unwrap(), all.find("link").unwrap());
    assert!(i0 < i1, "::before deve stare prima del testo: {all}");
    // `content: none` non genera niente e il colore del ::before è quello della sua regola
    assert!(!all.contains("none"));
    let red = p.items.iter().any(|i| matches!(i, Item::Text { text, color, .. } if text.contains('[') && *color == RED));
    assert!(red);
}

#[test]
fn pseudo_non_altera_i_selettori_dei_fratelli() {
    let p = page(
        "<style>li:first-child{color:#f00}li::before{content:'- '}</style><ul><li>uno</li><li>due</li></ul>",
        (480.0, 272.0),
    );
    let t = texts(&p);
    assert!(t.iter().any(|(s, _, _)| s.trim() == "-"), "{t:?}");
    assert!(p.items.iter().any(|i| matches!(i, Item::Text { text, color, .. } if text.contains("uno") && *color == RED)));
}

fn grid_page(css: &str, body: &str) -> Page {
    page(&format!("<style>body{{margin:0}} .g{{display:grid;width:400px;{css}}} .g>div{{height:20px}}</style><div class=g>{body}</div>"), (800.0, 600.0))
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.6
}

#[test]
fn grid_tracce_fisse_e_fr() {
    let p = grid_page(
        "grid-template-columns:100px 1fr 2fr;gap:10px",
        "<div style='background:#f00'></div><div style='background:#00f'></div><div style='background:#f00'></div>",
    );
    let r = rects(&p, RED);
    assert!(near(r[0].x, 0.0) && near(r[0].w, 100.0), "{:?}", r);
    // 400 - 100 - 2·10 = 280 → 1fr = 93,33; 2fr = 186,67
    let b = rects(&p, BLUE);
    assert!(near(b[0].x, 110.0) && near(b[0].w, 93.33), "{:?}", b);
    assert!(near(r[1].x, 213.33) && near(r[1].w, 186.67), "{:?}", r);
}

#[test]
fn grid_collocazione_span_e_righe() {
    let p = grid_page(
        "grid-template-columns:repeat(3,100px);row-gap:5px",
        "<div style='background:#f00;grid-column:1/3'></div><div style='background:#00f'></div><div style='background:#00f;grid-column:3;grid-row:1'></div>",
    );
    let r = rects(&p, RED);
    assert!(near(r[0].w, 200.0) && near(r[0].y, 0.0), "{:?}", r);
    let b = rects(&p, BLUE);
    // il primo azzurro va alla riga 2, colonna 1; il secondo è fissato a riga 1, colonna 3
    assert!(b.iter().any(|b| near(b.x, 0.0) && near(b.y, 25.0)), "{:?}", b);
    assert!(b.iter().any(|b| near(b.x, 200.0) && near(b.y, 0.0)), "{:?}", b);
}

#[test]
fn grid_auto_fill_minmax() {
    let p = grid_page(
        "width:450px;grid-template-columns:repeat(auto-fill,minmax(100px,1fr));gap:10px",
        "<div style='background:#f00'></div><div style='background:#f00'></div><div style='background:#f00'></div><div style='background:#f00'></div><div style='background:#f00'></div>",
    );
    let r = rects(&p, RED);
    // 4 colonne da (450 - 30)/4 = 105; il quinto va a capo.
    assert!(near(r[0].w, 105.0), "{:?}", r);
    assert!(near(r[3].x, 345.0) && near(r[4].x, 0.0) && near(r[4].y, 30.0), "{:?}", r);
}

#[test]
fn grid_aree_con_nome() {
    let p = grid_page(
        "grid-template-columns:100px 1fr;grid-template-areas:'h h' 's m';",
        "<div style='background:#f00;grid-area:h'></div><div style='background:#00f;grid-area:s'></div><div style='background:#0f0;grid-area:m'></div>",
    );
    let r = rects(&p, RED);
    assert!(near(r[0].w, 400.0), "{:?}", r);
    let b = rects(&p, BLUE);
    assert!(near(b[0].w, 100.0) && near(b[0].y, 20.0), "{:?}", b);
    let g = rects(&p, Color::rgb(0, 255, 0));
    assert!(near(g[0].x, 100.0) && near(g[0].w, 300.0) && near(g[0].y, 20.0), "{:?}", g);
}

#[test]
fn z_index_ordina_i_box_assoluti() {
    let p = page(
        "<style>body{margin:0} .a{position:absolute;left:0;top:0;width:10px;height:10px}</style>\
         <div style='position:relative;height:50px;background:#00f'>\
         <div class=a style='background:#f00;z-index:5'></div>\
         <div class=a style='background:#0f0;z-index:1'></div>\
         <div class=a style='background:#ff0;z-index:-1'></div></div>",
        (480.0, 272.0),
    );
    let order: Vec<Color> = p.items.iter().filter_map(|i| match i { Item::Rect { color, .. } => Some(*color), _ => None }).collect();
    let pos = |c: Color| order.iter().position(|x| *x == c).unwrap();
    let (y, b, g, r) = (pos(Color::rgb(255, 255, 0)), pos(BLUE), pos(Color::rgb(0, 255, 0)), pos(RED));
    assert!(y < b && b < g && g < r, "{order:?}");
}

#[test]
fn tabella_rowspan_colspan_e_spaziatura() {
    let p = page(
        "<style>body{margin:0} table{border-spacing:0;width:300px} td{padding:0;height:20px}</style>\
         <table><tr><td rowspan=2 style='background:#f00'>a</td><td style='background:#00f'>b</td><td style='background:#00f'>c</td></tr>\
         <tr><td colspan=2 style='background:#0f0'>d</td></tr></table>",
        (800.0, 600.0),
    );
    let r = rects(&p, RED);
    assert!(near(r[0].h, 40.0), "{:?}", r); // rowspan = due righe
    let g = rects(&p, Color::rgb(0, 255, 0));
    assert!(near(g[0].y, 20.0) && near(g[0].x, r[0].w), "{:?} {:?}", g, r); // colspan nella seconda riga, dopo la colonna a
    let total = g[0].w + r[0].w;
    assert!(near(total, 300.0), "{total}");
}

#[test]
fn tabella_cellspacing_e_collapse() {
    let sp = page("<style>body{margin:0} td{padding:0;height:10px;background:#f00}</style><table cellspacing=6><tr><td>x</td></tr></table>", (800.0, 600.0));
    assert!(near(rects(&sp, RED)[0].x, 6.0));
    let co = page("<style>body{margin:0} table{border-collapse:collapse} td{padding:0;height:10px;background:#f00}</style><table><tr><td>x</td></tr></table>", (800.0, 600.0));
    assert!(near(rects(&co, RED)[0].x, 0.0));
}

#[test]
fn fissi_e_appiccicosi_seguono_lo_scorrimento() {
    let p = page(
        r#"<body style="margin:0"><div style="position:fixed;top:0;height:20px;z-index:1"><a href="/su">Su</a></div>
        <section style="height:400px"><h2 style="position:sticky;top:0;height:30px;margin:0">Capitolo</h2><p style="height:300px">x</p></section>
        <p style="height:800px">fine</p></body>"#,
        (300.0, 200.0),
    );
    assert_eq!(p.pins.len(), 2, "{:?}", p.pins.iter().map(|p| p.fixed).collect::<Vec<_>>());
    let fixed = p.pins.iter().find(|p| p.fixed).unwrap();
    let sticky = p.pins.iter().find(|p| !p.fixed).unwrap();
    let at = |scroll| View { scroll, inner: &[], height: 200.0, off: false };
    let dy = |pin: &web::layout::Pin, s| p.pin_dy(p.pins.iter().position(|q| q == pin).unwrap() as u32, &at(s));
    assert_eq!(dy(fixed, 250.0), 250.0);
    assert_eq!(dy(sticky, 0.0), 0.0);
    assert_eq!(sticky.top + dy(sticky, 100.0), 100.0, "resta in cima");
    assert_eq!(sticky.top + dy(sticky, 1000.0), sticky.range.1, "non esce dalla sua sezione");
    assert!((sticky.range.1 - (sticky.top + 400.0 - 30.0)).abs() < 1.0);
    // Il link fisso si clicca anche con la pagina scorsa.
    let l = &p.links[0];
    assert_eq!(p.link_in(l.rect.x + 1.0, l.rect.y + 1.0 + 300.0, &at(300.0)), Some("https://example.org/su"));
    assert!(p.text().contains("Capitolo"));
}

#[test]
fn larghezza_percentuale_non_gonfia_la_misura() {
    // Barra di Bootstrap: il campo largo il 100% dentro un modulo flessibile non spinge fuori il resto.
    let p = page("<div style='display:flex;width:600px'><form style='display:flex'><input style='width:100%'><button>Cerca</button></form><a style='display:block;background:red;width:80px'>Carrello</a></div>", (800.0, 600.0));
    let red = p.items.iter().find_map(|i| match i {
        Item::Rect { rect, color } if color.r == 255 && color.g == 0 => Some(*rect),
        _ => None,
    }).unwrap();
    assert!(red.x + red.w <= 610.0, "{red:?}");
}

#[test]
fn campo_vuoto_mostra_il_testo_guida() {
    let p = page("<input value='' placeholder='Cerca'><input type=password value='abc'>", (800.0, 600.0));
    assert!(p.text().contains("Cerca") && p.text().contains("•••"), "{}", p.text());
}

#[test]
fn titolo_sul_bordo_del_riquadro_e_campi_stirati() {
    // il titolo sta sul bordo di sopra: il bordo gli passa a metà altezza, e quello che c'è dentro comincia sotto di lui
    let css = "body{margin:0} fieldset{margin:0;padding:10px;border:4px solid #0f0;width:200px} legend{padding:0;width:50px;height:20px;background:#f00}";
    let p = page(&format!("<style>{css}</style><fieldset><legend></legend><div style='height:30px;background:#00f'></div></fieldset>"), PSP);
    assert_eq!(rects(&p, RED), [Rect { x: 14.0, y: 0.0, w: 50.0, h: 20.0 }]);
    assert_eq!(rects(&p, BLUE), [Rect { x: 14.0, y: 30.0, w: 200.0, h: 30.0 }]);
    // in una griglia un campo prende tutta la casella, un'immagine no
    let p = grid_page("grid-template-columns:300px", "<input style='background:#f00;border:0;border-radius:0;padding:0'><img src=x width=30 height=20 style='background:#00f'>");
    assert_eq!((rects(&p, RED)[0].w, rects(&p, BLUE)[0].w), (300.0, 30.0));
}
