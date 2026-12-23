//! Un fotogramma nuovo ridipinge solo il video, e la pagina è la stessa che ridisegnandola tutta.
use haiku_browser::{surface::RgbSurface, view::Painter};
use haiku_gui::layout::Rect;
use web::css::selector::MatchState;
use web::image::ImageCache;
use web::layout::{ApproxMeasure, View};
use web::video::Player;

const W: i32 = 200;
const H: i32 = 160;

#[test]
fn solo_il_riquadro_del_video() {
    let mut film = Player::open("https://x.it/v.webm".into(), include_bytes!("../../../web/testdata/video/prova.webm")).unwrap();
    let film = film.movie.as_mut().unwrap();
    let first = film.shot.clone().unwrap();
    film.seek(500, usize::MAX);
    let next = film.shot.clone().unwrap();
    let base = web::url::Url::parse("https://x.it/").unwrap();
    // Stile del contenitore, stile del video, quanti pixel si rifanno di sicuro (tutti, se è girato).
    for (outer, inner, all) in [
        ("", "", false),
        ("", "width: 90px; height: 70px; border-radius: 12px", false),
        ("overflow: hidden; width: 50px; height: 40px; border-radius: 9px", "width: 100px; margin: -10px", false),
        ("transform: translate(20px, 5px) scale(1.4)", "", false),
        ("transform: rotate(20deg)", "", true),
        ("opacity: 0.5", "", true),
        ("filter: blur(2px)", "", true),
    ] {
        let html = format!("<style>body {{ margin: 0; background: #def }} video {{ {inner} }} div {{ {outer} }} p {{ margin: -30px 0 0 10px; color: #a00; opacity: 0.7 }}</style><div><video src=v.webm></video></div><p>sopra</p>");
        let cache = |f: &std::sync::Arc<prisma::video::Shot>| {
            let mut c = ImageCache::default();
            c.insert("https://x.it/v.webm".into(), f.clone());
            c
        };
        let (a, b) = (cache(&first), cache(&next));
        let page = web::render_html_with_images(&html, Some(&base), &[], &a, (W as f32, H as f32), &ApproxMeasure, &MatchState::default()).1;
        let view = View { height: H as f32, ..View::default() };
        let draw = |p: &mut Painter, px: &mut Vec<u32>, c: &ImageCache, films: bool| {
            let f = if films { Painter::films } else { Painter::page };
            f(p, &mut RgbSurface::new(px, W, H), &page, Some(c), Rect::new(0, 0, W, H), &view, 1.0);
        };
        let (mut p, mut px, mut want) = (Painter::default(), vec![0; (W * H) as usize], vec![7; (W * H) as usize]);
        draw(&mut p, &mut px, &a, false);
        draw(&mut Painter::default(), &mut want, &b, false);
        assert!(px != want, "{outer}: si vede");
        let far = (W * H - 1) as usize;
        let old = std::mem::replace(&mut px[far], 0x123456);
        draw(&mut p, &mut px, &b, true);
        assert_eq!(px[far] == 0x123456, !all, "{outer}: il resto della pagina non si tocca");
        px[far] = old;
        assert!(px == want, "{outer} {inner}");
        // Anche la volta dopo.
        draw(&mut p, &mut px, &a, true);
        draw(&mut p, &mut px, &b, true);
        assert!(px == want, "{outer} {inner}: di nuovo");
    }
}
