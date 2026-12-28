//! Disegni SVG: dalla pagina o da un file ai pixel.

mod comune;

use std::rc::Rc;
use web::css::selector::MatchState;
use web::image::Pic;
use web::layout::{ApproxMeasure, Item};
use web::mem::{Free, Meter};
use web::svg::Svg;

fn pixels(svg: &Svg, w: i32, h: i32) -> impl Fn(i32, i32) -> u32 {
    let px = svg.paint((w as f32, h as f32), (0, 0), w, h, &Meter::new(Free::default(), 0)).unwrap();
    move |x, y| px[(y * w + x) as usize]
}

fn scene(html: &str) -> Rc<Svg> {
    let p = web::render_html(html, None, &[], (480.0, 272.0), &ApproxMeasure, &MatchState::default()).1;
    p.items.iter().find_map(|i| match i { Item::Vector { svg, .. } => Some(svg.clone()), _ => None }).expect("disegno")
}

/// `body` dentro un disegno 40×20, in pixel.
fn draw(body: &str) -> impl Fn(i32, i32) -> u32 {
    pixels(&scene(&format!("<svg width=40 height=20>{body}</svg>")), 40, 20)
}

const RED: u32 = 0xffff0000;
const BLUE: u32 = 0xff0000ff;
const LIME: u32 = 0xff00ff00;

#[test]
fn use_inherits_from_its_place() {
    let p = draw(
        "<symbol id=a viewBox='0 0 10 10'><rect width=10 height=10 /></symbol>\
         <use href='#a' width=20 height=20 fill=red /><use xlink:href='#a' x=20 width=20 height=20 style='color:blue;fill:currentColor'/>",
    );
    assert_eq!((p(10, 10), p(30, 10)), (RED, BLUE));
    // Il disegno può stare in un altro, nascosto, più avanti nella pagina.
    let p = pixels(&scene("<svg width=40 height=20 fill=red><use href='#b'/></svg><svg style='display:none'><path id=b d='M0 0h40v20H0z'/></svg>"), 40, 20);
    assert_eq!(p(39, 19), RED);
}

#[test]
fn holes_follow_the_fill_rule() {
    // Il quadrato interno gira al contrario: buco. Nello stesso verso, solo con `evenodd`.
    let p = draw("<path d='M0 0h20v20H0zM5 5v10h10V5z'/><path d='M20 0h20v20H20zM25 5h10v10H25z' fill-rule=evenodd /><circle cx=30 cy=10 r=2 fill=lime />");
    assert_eq!((p(10, 10), p(2, 2)), (0, 0xff000000));
    assert_eq!((p(26, 6), p(30, 10), p(22, 2)), (0, LIME, 0xff000000));
}

#[test]
fn gradients_share_stops_and_units() {
    let p = draw(
        "<defs><linearGradient id=g><stop offset=0 stop-color=red /><stop offset=100% stop-color=blue /></linearGradient>\
         <linearGradient id=v href='#g' x2=0 y2=1 /><radialGradient id=r xlink:href='#g' gradientUnits=userSpaceOnUse cx=30 cy=10 r=5 /></defs>\
         <rect width=10 height=20 fill='url(#g)'/><rect x=10 width=10 height=20 fill='url(#v)'/><rect x=20 width=20 height=20 fill='url(#r)'/>",
    );
    let (r, b) = (|c: u32| c >> 16 & 255, |c: u32| c & 255);
    assert!(r(p(0, 10)) > 230 && b(p(9, 10)) > 230, "{:x} {:x}", p(0, 10), p(9, 10));
    assert!(r(p(15, 0)) > 230 && b(p(15, 19)) > 230);
    assert!(r(p(30, 10)) > 200 && p(38, 10) == BLUE);
    // Un riferimento perduto usa il colore di riserva, o niente.
    let p = draw("<rect width=20 height=20 fill='url(#no) lime'/><rect x=20 width=20 height=20 fill='url(#no)'/>");
    assert_eq!((p(5, 5), p(25, 5)), (LIME, 0));
}

#[test]
fn clips_masks_and_opacity() {
    let p = draw(
        "<clipPath id=c><circle cx=10 cy=10 r=8 /></clipPath><mask id=m><rect x=20 width=10 height=20 fill=white /><rect x=30 width=10 height=20 fill=white opacity=.5 /></mask>\
         <rect width=20 height=20 fill=red clip-path='url(#c)'/><rect x=20 width=20 height=20 fill=blue mask='url(#m)'/>",
    );
    assert_eq!((p(10, 10), p(1, 1)), (RED, 0));
    assert_eq!(p(25, 10), BLUE);
    assert!((0x7e..=0x81).contains(&(p(35, 10) >> 24)), "{:x}", p(35, 10));
    // Chi si fonde non vede sotto un gruppo isolato.
    let p = draw("<rect width=40 height=20 fill=blue /><g style='isolation:isolate'><rect width=20 height=20 fill=red style='mix-blend-mode:screen'/></g><rect x=20 width=20 height=20 fill=red style='mix-blend-mode:screen'/>");
    assert_eq!((p(5, 5), p(25, 5)), (RED, 0xffff00ff));
    // Un gruppo trasparente si fonde intero: sotto il rosso il blu non si vede.
    let p = draw("<g opacity=.5><rect width=20 height=20 fill=blue /><rect width=20 height=20 fill=red /></g>");
    assert_eq!(p(5, 5) & 255, 0);
}

#[test]
fn strokes_dashes_and_markers() {
    let p = draw(
        "<line x1=0 y1=5 x2=40 y2=5 stroke=red stroke-width=4 stroke-dasharray='10 10'/>\
         <marker id=k markerWidth=6 markerHeight=6 refX=3 refY=3 markerUnits=userSpaceOnUse><rect width=6 height=6 fill=blue /></marker>\
         <path d='M5 15H35' stroke=lime marker-end='url(#k)'/>",
    );
    assert_eq!((p(5, 5), p(15, 5), p(25, 4), p(5, 8)), (RED, 0, RED, 0));
    assert_eq!((p(33, 13), p(10, 13)), (BLUE, 0));
    let p = draw("<marker id=k markerWidth=6 markerHeight=6 refX=3 refY=3 markerUnits=userSpaceOnUse><rect width=6 height=6 fill=context-stroke /></marker><path d='M5 15H35' stroke=lime marker-end='url(#k)'/>");
    assert_eq!(p(33, 13), LIME);
    // Il tratto che non segue la scala resta di 2 px.
    let p = draw("<g transform='scale(10 1)'><line x1=1 y1=0 x2=1 y2=20 stroke=red stroke-width=2 vector-effect=non-scaling-stroke /></g>");
    assert_eq!((p(9, 5), p(10, 5), p(12, 5), p(7, 5)), (RED, RED, 0, 0));
}

#[test]
fn text_is_anchored_and_positioned() {
    let p = draw("<text x=20 y=15 font-size=10 text-anchor=middle fill=red>ab</text><text font-size=10 y=15 x='0 30'>x<tspan fill=blue>y</tspan></text>");
    assert_eq!((p(16, 12), p(24, 12), p(14, 12), p(26, 12)), (RED, RED, 0, 0));
    assert_eq!((p(2, 12), p(32, 12), p(7, 12)), (0xff000000, BLUE, 0));
}

#[test]
fn filters_build_a_shadow() {
    let p = draw(
        "<filter id=f x=-1 y=-1 width=3 height=3><feOffset dx=10 in=SourceAlpha result=o /><feFlood flood-color=blue /><feComposite in2=o operator=in />\
         <feMerge><feMergeNode/><feMergeNode in=SourceGraphic /></feMerge></filter><rect x=5 y=5 width=10 height=10 fill=red filter='url(#f)'/>",
    );
    assert_eq!((p(10, 10), p(20, 10), p(30, 10)), (RED, BLUE, 0));
}

#[test]
fn css_moves_shapes_around_their_box() {
    let p = draw("<rect x=10 width=10 height=20 fill=red style='transform:scale(2,1);transform-box:fill-box;transform-origin:50% 50%'/>");
    assert_eq!((p(6, 10), p(24, 10), p(3, 10), p(27, 10)), (RED, RED, 0, 0));
}

#[test]
fn view_box_keeps_the_ratio() {
    let square = |more: &str| pixels(&scene(&format!("<svg width=40 height=20 viewBox='0 0 10 10' {more}><rect width=10 height=10 fill=red /></svg>")), 40, 20);
    assert_eq!((square("")(5, 10), square("")(20, 10)), (0, RED));
    assert_eq!(square("preserveAspectRatio=xMinYMid")(5, 10), RED);
    assert_eq!(square("preserveAspectRatio=none")(39, 10), RED);
}

#[test]
fn files_are_pictures() {
    let load = |b: &[u8]| Pic::load(b.into(), &ApproxMeasure, Default::default());
    let Some(Pic::Vector(svg)) = load(&std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/img/forme.svg")).unwrap()) else { panic!("disegno") };
    let p = pixels(&svg, 120, 80);
    // Il cerchio blu, la carta, l'esterno dell'angolo arrotondato e il bordo scuro.
    assert!((p(28, 28) >> 16 & 255) < 0x60 && (p(28, 28) & 255) > 0xC0, "{:x}", p(28, 28));
    assert_eq!((p(110, 6), p(0, 0)), (0xfffffcf7, 0));
    assert!((p(60, 2) & 255) < 0x80);
    assert!(load(b"<html><svg></svg></html>").is_none());
    // Come immagine di una pagina, anche scritta nell'indirizzo.
    let (_, data) = web::url::data("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 4 2'%3E%3Cpath d='M0 0h4v2H0z'/%3E%3C/svg%3E").unwrap();
    assert_eq!(load(&data).unwrap().natural(300.0, 150.0), (300.0, 150.0));
}
