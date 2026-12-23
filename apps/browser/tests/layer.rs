//! Livelli trasformati e filtrati nel disegno della pagina.
use haiku_browser::surface::RgbSurface;
use haiku_browser::view::Painter;
use haiku_gui::layout::Rect;
use web::css::selector::MatchState;
use web::layout::{ApproxMeasure, View};

fn paint(css: &str) -> Vec<u32> {
    let html = format!("<style>body {{ margin: 0; background: #fff }} div {{ width: 40px; height: 10px; background: #f00; margin: 15px 0 0 0; {css} }}</style><div></div>");
    let page = web::render_html(&html, None, &[], (40.0, 40.0), &ApproxMeasure, &MatchState::default()).1;
    let mut buf = vec![0u32; 40 * 40];
    let mut s = RgbSurface::new(&mut buf, 40, 40);
    Painter::default().page(&mut s, &page, None, Rect::new(0, 0, 40, 40), &View { height: 40.0, ..View::default() }, 1.0);
    buf.iter().map(|p| p & 0xff_ffff).collect()
}

#[test]
fn rotate_turns_a_bar_upright() {
    let (flat, up) = (paint(""), paint("transform: rotate(90deg)"));
    // Barra orizzontale 40×10 al centro: ruotata diventa verticale 10×40.
    assert_eq!((flat[20 * 40 + 2], flat[2 * 40 + 20]), (0xff0000, 0xffffff));
    assert_eq!((up[20 * 40 + 2], up[2 * 40 + 20]), (0xffffff, 0xff0000));
}

#[test]
fn filters_change_colours() {
    let g = paint("filter: grayscale(1)")[20 * 40 + 20];
    let (r, gg, b) = (g >> 16 & 255, g >> 8 & 255, g & 255);
    assert!(r == gg && gg == b && r > 30 && r < 80, "{g:06x}");
    assert_eq!(paint("filter: invert(1)")[20 * 40 + 20], 0x00ffff);
}
