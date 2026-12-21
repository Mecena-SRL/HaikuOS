//! Layout, secondo blocco: collasso dei margini genitore/figlio, float con testo che scorre
//! attorno, clear, contesti di formattazione, posizionamento assoluto/fisso, ancore.
//! `ApproxMeasure`: 16 px → 8 px per carattere, spazio compreso.

use web::css::selector::MatchState;
use web::css::values::Color;
use web::layout::{ApproxMeasure, Item, Page, Rect};

fn page(html: &str) -> Page {
    web::render_html(html, None, &[], (480.0, 272.0), &ApproxMeasure, &MatchState::default()).1
}

fn text_pos(p: &Page, word: &str) -> (f32, f32) {
    p.items
        .iter()
        .chain(p.pins.iter().flat_map(|p| &p.items))
        .find_map(|i| match i {
            Item::Text { text, x, y, .. } if text == word => Some((*x, *y)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("parola {word} non trovata"))
}

fn rect_of(p: &Page, c: Color) -> Rect {
    p.items
        .iter()
        .chain(p.pins.iter().flat_map(|p| &p.items))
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
    use web::layout::Paint;
    let p = page(
        "<div style='width:100px;height:40px;background:#f00;border-radius:8px;border:2px solid #00f;box-shadow:0 4px 10px rgba(0,0,0,.5)'></div>\
         <div style='height:20px;background:linear-gradient(to right,#f00,#00f)'></div>\
         <div style='height:20px;background:url(a.png) center/cover no-repeat'></div>\
         <div style='height:20px;background:#0f0;opacity:.5;transform:translate(10px,50%)'></div>",
    );
    let shadow = p.items.iter().find_map(|i| match i { Item::Shadow { rect, blur, .. } => Some((*rect, *blur)), _ => None }).expect("ombra");
    assert_eq!((shadow.0.y, shadow.0.w, shadow.1), (8.0 + 4.0, 104.0, 10.0));
    assert!(p.items.iter().any(|i| matches!(i, Item::Fill { radius, paint: Paint::Color(c), .. } if *radius == 8.0 && *c == RED)));
    assert!(p.items.iter().any(|i| matches!(i, Item::Ring { width, color, .. } if *width == 2.0 && *color == BLUE)));
    assert!(p.items.iter().any(|i| matches!(i, Item::Fill { paint: Paint::Gradient(g), .. } if g.angle == 90.0 && g.stops.len() == 2)));
    assert!(p.items.iter().any(|i| matches!(i, Item::Fill { paint: Paint::Image { src, size: 1, pos: (0.5, 0.5), repeat: false, .. }, .. } if src == "a.png")));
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
    let a = p.items.iter().find_map(|i| match i { Item::Anim { spec: Some(a) } => Some(a.clone()), _ => None }).expect("animazione");
    assert_eq!((a.dur, a.iter, a.alternate, a.ease, a.frames.len()), (1000.0, 2.0, true, false, 2));
    assert_eq!(a.at(0.0), Some((0.0, 0.0, 20.0)));
    assert_eq!(a.at(500.0), Some((0.5, 0.0, 10.0)));
    assert_eq!(a.at(1250.0), Some((0.75, 0.0, 5.0)));
    assert_eq!(a.at(2000.0), None);
    assert_eq!(p.anim_end(), Some(2000.0));
}
