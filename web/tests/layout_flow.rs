//! Layout, secondo blocco: collasso dei margini genitore/figlio, float con testo che scorre
//! attorno, clear, contesti di formattazione, posizionamento assoluto/fisso, ancore.
//! `ApproxMeasure`: 16 px → 8 px per carattere, spazio compreso.

mod comune;

use web::css::selector::MatchState;
use web::css::values::Color;
use web::layout::{ApproxMeasure, Item, Page, Rect};

fn page(html: &str) -> Page {
    web::render_html(html, None, &[], (480.0, 272.0), &ApproxMeasure, &MatchState::default()).1
}

fn text_pos(p: &Page, word: &str) -> (f32, f32) {
    comune::words(p).iter().find(|w| w.0 == word).map(|w| (w.1, w.2)).unwrap_or_else(|| panic!("parola {word} non trovata"))
}

fn rect_of(p: &Page, c: Color) -> Rect {
    p.items
        .iter()
        .find_map(|i| match i {
            Item::Rect { rect, color } if *color == c => Some(*rect),
            _ => None,
        })
        .expect("rettangolo")
}

const RED: Color = Color::rgb(255, 0, 0);
const BLUE: Color = Color::rgb(0, 0, 255);
const LIME: Color = Color::rgb(0, 255, 0);

#[test]
fn parent_child_top_margins_collapse() {
    // body margin 8 e h1 margin-top 20 collassano: il titolo parte a 20, non a 28.
    let p = page("<!DOCTYPE html><style>h1{margin:20px 0;font-size:16px;line-height:20px}</style><h1>T</h1>");
    assert_eq!(text_pos(&p, "T").1, 20.0 + 2.0);
    // Un bordo sul genitore impedisce il collasso.
    let p = page("<!DOCTYPE html><style>body{margin:0} div{border-top:1px solid red} p{margin:10px 0;line-height:20px}</style><div><p>a</p></div>");
    assert_eq!(text_pos(&p, "a").1, 1.0 + 10.0 + 2.0);
    // Il collasso attraversa più livelli: max(5, 30, 12).
    let p = page("<!DOCTYPE html><style>body{margin:0} .a{margin-top:5px} .b{margin-top:30px} p{margin:12px 0;line-height:20px}</style><div class=a><div class=b><p>x</p></div></div>");
    assert_eq!(text_pos(&p, "x").1, 30.0 + 2.0);
}

#[test]
fn bottom_margins_collapse_through_parent() {
    // Ultimo figlio con margin-bottom 30 dentro un div senza bordo: il fratello dopo il div
    // sta a 30 dal testo, non 30 + 10.
    let p = page("<!DOCTYPE html><style>body{margin:0} p{margin:0 0 30px;line-height:20px} .n{margin:10px 0 0}</style><div><p>a</p></div><p class=n>b</p>");
    assert_eq!(text_pos(&p, "b").1 - text_pos(&p, "a").1, 20.0 + 30.0);
}

#[test]
fn floats_text_wraps_around_and_clear() {
    // Float a sinistra 100×40, testo accanto (x = 100) per le righe che lo affiancano, poi a x = 0.
    let p = page(
        "<!DOCTYPE html><style>body{margin:0;width:300px} .f{float:left;width:100px;height:40px;background:red} p{margin:0;line-height:20px}</style>\
         <div class=f></div><p>aaaa bbbb cccc dddd eeee ffff gggg hhhh iiii jjjj kkkk llll mmmm nnnn oooo pppp</p>",
    );
    let f = rect_of(&p, RED);
    assert_eq!((f.x, f.y, f.w, f.h), (0.0, 0.0, 100.0, 40.0));
    assert_eq!(text_pos(&p, "aaaa"), (100.0, 2.0));
    // Riga 3 (y = 40) è sotto il float: torna a x = 0.
    let third_line: Vec<f32> = p.items.iter().filter_map(|i| match i { Item::Text { x, y, .. } if *y == 42.0 => Some(*x), _ => None }).collect();
    assert_eq!(third_line.first(), Some(&0.0));
    // Float a destra e clear.
    let p = page(
        "<!DOCTYPE html><style>body{margin:0;width:300px} .r{float:right;width:50px;height:30px;background:blue} .c{clear:both;background:lime;height:5px}</style>\
         <div class=r></div><div class=c></div>",
    );
    let r = rect_of(&p, BLUE);
    assert_eq!((r.x, r.y), (250.0, 0.0));
    assert_eq!(rect_of(&p, LIME).y, 30.0);
}

#[test]
fn floats_stack_side_by_side_and_bfc_contains_them() {
    let p = page(
        "<!DOCTYPE html><style>body{margin:0;width:200px} .f{float:left;width:80px;height:20px} .a{background:red} .b{background:blue} .c{background:lime}\
         .box{overflow:hidden;background:#123456}</style>\
         <div class=box><div class='f a'></div><div class='f b'></div><div class='f c'></div></div>",
    );
    assert_eq!(rect_of(&p, RED).x, 0.0);
    assert_eq!(rect_of(&p, BLUE).x, 80.0);
    // Il terzo non entra (160 + 80 > 200): va sotto.
    let c = rect_of(&p, LIME);
    assert_eq!((c.x, c.y), (0.0, 20.0));
    // overflow:hidden crea un BFC che contiene i float: altezza 40.
    assert_eq!(rect_of(&p, Color::rgb(0x12, 0x34, 0x56)).h, 40.0);
}

#[test]
fn absolute_positioning_in_relative_parent_and_viewport() {
    let p = page(
        "<!DOCTYPE html><style>body{margin:0} .rel{position:relative;margin:10px;height:100px;padding:5px}\
         .tl{position:absolute;top:3px;left:4px;width:10px;height:10px;background:red}\
         .br{position:absolute;right:0;bottom:0;width:20px;height:6px;background:blue}\
         .fx{position:fixed;top:0;right:0;width:30px;height:8px;background:lime}</style>\
         <div class=rel><div class=tl></div><div class=br></div><p>flusso</p></div><div class=fx></div>",
    );
    // Blocco contenitore = padding box del .rel: x 10..470, y 10..120.
    let tl = rect_of(&p, RED);
    assert_eq!((tl.x, tl.y), (14.0, 13.0));
    let br = rect_of(&p, BLUE);
    assert_eq!((br.x + br.w, br.y + br.h), (470.0, 120.0));
    let fx = rect_of(&p, LIME);
    assert_eq!((fx.x + fx.w, fx.y), (480.0, 0.0));
    // Il testo in flusso non è spostato dagli assoluti.
    assert_eq!(text_pos(&p, "flusso").0, 15.0);
}

#[test]
fn anchors_for_ids_and_named_links() {
    let p = page(
        "<!DOCTYPE html><style>body{margin:0} p{margin:0;height:100px}</style><p>a</p><h2 id=sezione>S</h2><p>b <a name=qui>q</a></p><p id='spazio%20x'>c</p>",
    );
    let h2 = p.anchor_y("sezione").unwrap();
    assert!(h2 >= 100.0, "{h2}");
    assert!(p.anchor_y("qui").unwrap() > h2);
    assert_eq!(p.anchor_y(""), Some(0.0));
    assert_eq!(p.anchor_y("top"), Some(0.0));
    assert_eq!(p.anchor_y("nessuno"), None);
}

#[test]
fn modern_backgrounds_shadows_opacity_transform() {
    use web::{layout::Paint, raster::Kind};
    let p = page(
        "<div style='width:100px;height:40px;background:#f00;border-radius:8px;border:2px solid #00f;box-shadow:0 4px 10px rgba(0,0,0,.5)'></div>\
         <div style='height:20px;background:linear-gradient(to right,#f00,#00f)'></div>\
         <div style='height:20px;background:url(a.png) center/cover no-repeat'></div>\
         <div style='height:20px;background:#0f0;opacity:.5;transform:translate(10px,50%)'></div>",
    );
    let shadow = p.items.iter().find_map(|i| match i { Item::Shadow { rect, blur, .. } => Some((*rect, *blur)), _ => None }).expect("ombra");
    assert_eq!((shadow.0.y, shadow.0.w, shadow.1), (8.0 + 4.0, 104.0, 10.0));
    assert!(p.items.iter().any(|i| matches!(i, Item::Fill { radius, paint: Paint::Color(c), .. } if *radius == [(8.0, 8.0); 4] && *c == RED)));
    assert!(p.items.iter().any(|i| matches!(i, Item::Border { width, color, .. } if *width == [2.0; 4] && *color == [BLUE; 4])));
    assert!(p.items.iter().any(|i| matches!(i, Item::Fill { paint: Paint::Gradient(g, None), .. } if g.kind == Kind::Line && g.m[0] > 0.0 && g.m[1].abs() < 0.01 && g.stops.len() == 2)));
    assert!(p.items.iter().any(|i| matches!(i, Item::Fill { paint: Paint::Image { src, repeat: (false, false), .. }, .. } if src == "a.png")));
    let g = p.items.iter().find_map(|i| match i { Item::Rect { rect, color } if color.g == 255 && color.r == 0 => Some((*rect, color.a)), _ => None }).unwrap();
    assert_eq!((g.0.x, g.1), (18.0, 128));
    assert_eq!(g.0.y, 8.0 + 44.0 + 20.0 + 20.0 + 10.0);
}

#[test]
fn img_prefers_lazy_and_srcset() {
    let d = web::html::parse("<img id=a src='data:x' data-src='big.jpg'><img id=b src=s.jpg srcset='s.jpg 320w, m.jpg 640w, l.jpg 1280w'><img id=c src=c.jpg>");
    let src: Vec<&str> = d.find_all("img").into_iter().filter_map(|n| web::img_src(d.element(n)?)).collect();
    assert_eq!(src, ["big.jpg", "m.jpg", "c.jpg"]);
}

#[test]
fn keyframe_animation_opacity_and_translate() {
    let p = page(
        "<style>@keyframes su { from { opacity: 0; transform: translateY(20px) } to { opacity: 1; transform: none } }\
         .a { height: 10px; background: #f00; animation: su 1s linear 2 alternate }</style><div class=a></div>",
    );
    let a = p.items.iter().find_map(|i| match i { Item::Layer { spec: Some(l) } => l.anim.clone(), _ => None }).expect("animazione");
    assert_eq!((a.dur, a.iter, a.alternate, a.ease, a.frames.len()), (1000.0, 2.0, true, false, 2));
    assert_eq!(a.at(0.0), Some((0.0, 0.0, 20.0)));
    assert_eq!(a.at(500.0), Some((0.5, 0.0, 10.0)));
    assert_eq!(a.at(1250.0), Some((0.75, 0.0, 5.0)));
    assert_eq!(a.at(2000.0), None);
    assert_eq!(p.anim_end(), Some(2000.0));
}

#[test]
fn closed_dialog_and_details_are_hidden() {
    let p = page("<dialog><p>chiuso</p></dialog><dialog open><p>aperto</p></dialog><details><summary>titolo</summary><p>dentro</p></details>");
    let words: Vec<String> = comune::words(&p).into_iter().map(|w| w.0).collect();
    // Il `<dialog>` aperto è posizionato: si disegna sopra il resto.
    assert_eq!(words, ["titolo", "aperto"]);
}

#[test]
fn float_fits_block_child_with_padding_and_background() {
    let p = page("<div style='float:left'><a style='display:block;padding:10px;background:#00f'>About Packagist.org</a></div><div style='float:left'>Dopo</div>");
    assert_eq!(text_pos(&p, "Packagist.org").1, text_pos(&p, "About").1);
    // 19 caratteri da 8 px + 20 di padding: il secondo float parte subito dopo.
    assert_eq!(text_pos(&p, "Dopo").0, 8.0 + 152.0 + 20.0);
    assert_eq!(rect_of(&p, BLUE).w, 172.0);
}

#[test]
fn absolute_children_of_flex_and_grid_leave_the_flow() {
    for d in ["flex", "grid"] {
        let p = page(&format!("<div style='display:{d}'><span>A</span><div style='position:absolute;height:500px;width:10px;background:#f00'></div></div><p>dopo</p>"));
        assert_eq!(text_pos(&p, "dopo").1, 44.0, "{d}");
        assert_eq!(rect_of(&p, RED).h, 500.0);
    }
    // Senza lati dati sta dove starebbe da solo, anche se l'altezza del contenitore viene dal contenuto.
    let p = page("<style>body{margin:0} .f{display:flex;align-items:center;justify-content:flex-end;width:200px;position:relative} b{height:60px;width:9px} i{position:absolute;width:20px;height:20px;background:#f00}</style><div class=f><b></b><i></i></div>");
    let r = rect_of(&p, RED);
    assert_eq!((r.x, r.y), (180.0, 20.0));
}

/// Righe di `text` in una colonna in cui non entra niente, unite da `|`.
fn split(text: &str) -> String {
    let p = page(&format!("<!DOCTYPE html><div style='width:1px'>{text}</div>"));
    p.items.iter().filter_map(|i| if let Item::Text { text, .. } = i { Some(text.replace('\u{ad}', "")) } else { None }).collect::<Vec<_>>().join("|")
}

#[test]
fn lines_break_where_chromium_breaks_them() {
    for s in ["AB-|1234", "ab-|cd", "a|-5|b", "e/o", "http://a.it/b?|c=d", "sì|—|no", "sì…|no", "(a)|[b]", "f(x)", "x!|(y)", "«ciao»!", "中|文，|字", "50%", "uno&due", "👩\u{200d}💻|🇮🇹"] {
        assert_eq!(split(&s.replace(['|'], if s == "a|-5|b" { " " } else { "" })), s);
    }
    assert_eq!(split("tra\u{ad}dire"), "tra|-|dire");
    assert_eq!(split("lun\u{200b}go"), "lun|go");
    let p = page("<!DOCTYPE html><div>tra&shy;dire</div>");
    assert!(p.items.iter().any(|i| matches!(i, Item::Text { w, .. } if *w == 56.0)), "il trattino non si vede");
}

#[test]
fn animation_fill_mode_holds_frames() {
    let p = page("<style>@keyframes in { from { opacity: 0 } to { opacity: 1 } } div { height: 5px; background: #f00; opacity: 0; animation: in 1s 1s linear both }</style><div></div>");
    let a = p.items.iter().find_map(|i| match i { Item::Layer { spec: Some(l) } => l.anim.clone(), _ => None }).unwrap();
    assert_eq!((a.at(0.0), a.at(1500.0), a.at(5000.0), a.base.0), (Some((0.0, 0.0, 0.0)), Some((0.5, 0.0, 0.0)), Some((1.0, 0.0, 0.0)), 0.0));
    // Il colore resta intero: è il disegno ad applicare l'opacità.
    assert!(p.items.iter().any(|i| matches!(i, Item::Rect { color, .. } if color.r == 255 && color.a == 255)));
}

#[test]
fn absolute_background_paints_under_later_positioned_sibling() {
    let p = page("<div style='position:relative'><div style='position:absolute;inset:0;background:#f00'></div><p style='position:relative'>sopra</p></div>");
    let red = p.items.iter().position(|i| matches!(i, Item::Rect { color, .. } if *color == RED)).unwrap();
    let txt = p.items.iter().position(|i| matches!(i, Item::Text { text, .. } if text == "sopra")).unwrap();
    assert!(red < txt);
}

#[test]
fn balanced_lines_share_the_words() {
    // 30 caratteri per riga: senza bilanciare, sulla seconda resta una parola sola.
    let p = page("<p style='margin:0;width:240px;text-wrap:balance'>uno due tre quattro cinque sei sette</p>");
    assert!(text_pos(&p, "cinque").1 > text_pos(&p, "quattro").1 && text_pos(&p, "cinque").0 == 8.0);
    let p = page("<p style='margin:0;width:240px'>uno due tre quattro cinque sei sette</p>");
    assert_eq!((text_pos(&p, "sette").0, text_pos(&p, "sei").1), (8.0, text_pos(&p, "uno").1));
}

#[test]
fn absolutes_after_text_survive_measuring() {
    // Il riquadro stretto attorno al testo si misura prima di impaginarlo.
    let p = page("<div style='float:left;position:relative'>Menu<i style='position:absolute;right:0;top:0;width:4px;height:4px;background:#f00'></i></div>");
    assert_eq!(rect_of(&p, RED).x, 8.0 + 4.0 * 8.0 - 4.0);
}

#[test]
fn background_clip_text_colors_the_text() {
    let p = page("<h1 style='background:linear-gradient(90deg,#f00,#00f,#0f0);-webkit-background-clip:text;-webkit-text-fill-color:transparent'>Titolo</h1>");
    assert!(p.items.iter().all(|i| !matches!(i, Item::Fill { .. })));
    let fill = p.items.iter().find_map(|i| match i { Item::Text { fill, .. } => fill.clone(), _ => None }).expect("sfondo nel testo");
    assert!(matches!(&fill.1, web::layout::Paint::Gradient(g, _) if g.stops[1].1 == BLUE), "{fill:?}");
}

#[test]
fn keyframes_without_to_end_on_the_element_style() {
    let p = page("<style>@keyframes in { from { opacity: 0 } } div { height: 5px; background: #f00; opacity: .8; animation: in 1s linear }</style><div></div>");
    let a = p.items.iter().find_map(|i| match i { Item::Layer { spec: Some(l) } => l.anim.clone(), _ => None }).unwrap();
    assert_eq!(a.frames.iter().map(|f| (f.0, f.1)).collect::<Vec<_>>(), [(0.0, 0.0), (1.0, 0.8)]);
}

#[test]
fn transforms_and_filters_make_a_layer() {
    let p = page("<style>div { width: 100px; height: 40px; background: #f00; transform: translateX(10px) rotate(90deg) scale(2); transform-origin: left top; filter: grayscale(1) blur(2px) }</style><div></div>");
    let l = p.items.iter().find_map(|i| match i { Item::Layer { spec: Some(l) } => Some(l.clone()), _ => None }).expect("livello");
    let r = |v: f32| (v * 1000.0).round() / 1000.0;
    assert_eq!(l.m.map(r), [0.0, 2.0, -2.0, 0.0]);
    // Origine in alto a sinistra del box, spostata come il resto di 10 px.
    assert_eq!(l.origin, (18.0, 8.0));
    let f = l.filter.unwrap();
    assert_eq!((f.gray, f.blur, f.bright), (1.0, 2.0, 1.0));
    assert_eq!((l.bounds.x, l.bounds.w), (12.0, 112.0));
}

#[test]
fn spinning_animation_rotates_in_the_layer() {
    let p = page("<style>@keyframes g { to { transform: rotate(360deg) } } div { width: 20px; height: 20px; border: 3px solid #ddd; border-top-color: red; border-radius: 50%; animation: g 1s linear infinite }</style><div></div>");
    let a = p.items.iter().find_map(|i| match i { Item::Layer { spec: Some(l) } => l.anim.clone(), _ => None }).unwrap();
    assert_eq!(a.spin_at(250.0), Some((90.0, 1.0)));
    assert!(p.items.iter().any(|i| matches!(i, Item::Layer { spec: Some(l) } if l.anim.is_some())));
    assert!(p.items.iter().any(|i| matches!(i, Item::Border { color, width, .. } if color[0] == RED && color[1] != RED && *width == [3.0; 4])));
}

#[test]
fn transitions_start_from_the_old_value() {
    let css = |v: &str| format!("<style>div {{ height: 10px; background: #f00; transition: opacity 1s linear, transform 1s linear; {v} }}</style><div></div>");
    let old = page(&css("opacity: 1"));
    let mut new = page(&css("opacity: 0; transform: rotate(90deg)"));
    new.carry_transitions(&old, 0.0);
    let a = new.items.iter().find_map(|i| match i { Item::Layer { spec: Some(l) } => l.anim.clone(), _ => None }).unwrap();
    assert_eq!(a.at(500.0).map(|v| v.0), Some(0.5));
    // Mezza strada da 0° a 90°: -45° rispetto alla rotazione nuova.
    assert_eq!(a.spin_at(500.0), Some((-45.0, 1.0)));
    assert_eq!(a.at(1500.0).map(|v| v.0), Some(0.0));
    // Solo il colore: nessuna transizione da disegnare.
    let c = page("<style>div { height: 10px; transition: color .3s }</style><div></div>");
    assert!(!c.items.iter().any(|i| matches!(i, Item::Layer { .. })));
}

#[test]
fn flex_column_footer_after_content_and_at_bottom() {
    // `flex: 1` (base 0) non schiaccia il contenuto: il piè di pagina viene dopo (hex.pm).
    let tall = page("<style>body{margin:0}.w{min-height:100vh;display:flex;flex-direction:column}.m{flex:1}.m p{height:500px;margin:0}</style><div class=w><section class=m><p>alto</p></section><footer>PIEDE</footer></div>");
    assert_eq!(text_pos(&tall, "PIEDE").1, 501.0); // riga di 19 px, testo di 16: 1 px sopra e 2 sotto
    // Contenuto corto: `min-height` fa crescere la sezione e il piede resta in fondo.
    let short = page("<style>body{margin:0}.w{min-height:100vh;display:flex;flex-direction:column}.m{flex:1}footer{height:20px}</style><div class=w><section class=m>corto</section><footer>PIEDE</footer></div>");
    assert_eq!(text_pos(&short, "PIEDE").1, 253.0);
}

#[test]
fn background_position_in_px_for_sprites() {
    let mut images = web::image::ImageCache::default();
    images.insert(String::from("s.png"), web::image::Image { width: 20, height: 300, pixels: vec![0; 20 * 300] });
    let html = "<style>b{display:block;height:30px;background:url(s.png) 0 -261px repeat-x}</style><b></b>";
    let p = web::render_html_with_images(html, None, &[], &images, (480.0, 272.0), &ApproxMeasure, &MatchState::default()).1;
    assert!(p.items.iter().any(|i| matches!(i, Item::Fill { paint: web::layout::Paint::Image { tile, .. }, .. } if (tile.x, tile.y) == (8.0, 8.0 - 261.0))));
}

#[test]
fn replaced_respects_max_width() {
    let p = page("<img src=x.png alt='' style='width:100%;height:auto;max-width:100px'>");
    let r: Vec<(f32, f32)> = p.items.iter().filter_map(|i| match i { Item::Image { rect, .. } => Some((rect.w, rect.h)), _ => None }).collect();
    // Senza immagine e senza testo alternativo non c'è altezza da tenere.
    assert_eq!(r, [(100.0, 0.0)]);
}
