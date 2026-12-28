//! App browser: chrome a 480×272 e in HD, azioni dei clic, pixel della pagina e avviso http.
#[path = "../examples/common/demo_site.rs"]
mod demo_site;

use haiku_browser::app::BrowserApp;
use haiku_browser::chrome::{self, Action};
use haiku_browser::surface::RgbSurface;
use haiku_gui::Tok;
use web::host::input::Mods;
use web::http::Client;

fn go(app: &mut BrowserApp, c: &mut Client<demo_site::Demo>, url: &str) {
    app.open(c, url);
    app.browser.settle(c, 300.0);
}

fn render(app: &mut BrowserApp) -> Vec<u32> {
    let mut buf = vec![0u32; (app.w * app.h) as usize];
    let mut s = RgbSurface::new(&mut buf, app.w, app.h);
    app.draw(&mut s);
    buf.iter().map(|p| p & 0xff_ffff).collect()
}

#[test]
fn chrome_fits_psp_and_scales_up() {
    for (w, h, u) in [(480, 272, 1), (1280, 800, 2), (1920, 1080, 3)] {
        let l = chrome::layout(w, h, 3);
        assert_eq!(l.u, u);
        assert_eq!(l.content.y, 38 * u, "schede 16u + barra 22u");
        assert!(l.address.w > 300 * u, "barra indirizzi ampia a {w}x{h}");
        assert!(l.bookmark.x + l.bookmark.w <= w);
        assert!(l.tabs.iter().all(|(t, c)| t.x + t.w <= w && t.contains(c.x, c.y)));
        assert_eq!(chrome::hit(&l, l.back.x + 1, l.back.y + 1), Some(Action::Back));
        assert_eq!(chrome::hit(&l, l.content.x + 5, l.content.y + 7), Some(Action::Content(5, 7)));
        let (_, close) = l.tabs[1];
        assert_eq!(chrome::hit(&l, close.x + 1, close.y + 1), Some(Action::CloseTab(1)));
    }
}

#[test]
fn page_pixels_and_secure_lock() {
    let mut app = BrowserApp::new(480, 272);
    let mut c = Client::new(demo_site::Demo);
    go(&mut app, &mut c, "https://notizie.haiku.test/");
    assert_eq!(app.browser.tab().title(), "HaikuOS Notizie");
    let buf = render(&mut app);
    let l = app.layout();
    // Intestazione della pagina: fondo #102139 subito sotto il chrome.
    assert_eq!(buf[((l.content.y + 2) * 480 + 240) as usize], 0x102139);
    // Fondo della pagina altrove.
    assert!(buf.iter().filter(|&&p| p == 0xfbf7f2).count() > 10_000);
    // Nessun badge di avviso in https: niente T2 nella barra a sinistra.
    let a = l.address;
    let warn = (a.y..a.y + a.h).flat_map(|y| (a.x..a.x + 60).map(move |x| (x, y))).filter(|&(x, y)| buf[(y * 480 + x) as usize] == Tok::T2.rgb()).count();
    assert_eq!(warn, 0);
}

#[test]
fn http_shows_warning_badge() {
    let mut app = BrowserApp::new(480, 272);
    let mut c = Client::new(demo_site::Demo);
    go(&mut app, &mut c, "http://notizie.haiku.test/");
    let buf = render(&mut app);
    let a = app.layout().address;
    let warn = (a.y..a.y + a.h).flat_map(|y| (a.x..a.x + 60).map(move |x| (x, y))).filter(|&(x, y)| buf[(y * 480 + x) as usize] == Tok::T2.rgb()).count();
    assert!(warn > 50, "badge «Non sicuro» atteso");
}

#[test]
fn clicks_typing_scroll_and_tabs() {
    let mut app = BrowserApp::new(480, 272);
    let mut c = Client::new(demo_site::Demo);
    let none = Mods::default();
    go(&mut app, &mut c, "https://notizie.haiku.test/");
    // Clic sul link "Tecnologia" nella pagina (coordinate schermo = contenuto + chrome).
    let l = app.layout();
    let it = app.browser.page_mut().unwrap();
    let link = it.host.doc.find_all("a").into_iter().find(|n| it.host.doc.element(*n).unwrap().attr("href") == Some("/tech")).unwrap();
    let r = it.rect(link);
    let (x, y) = (l.content.x + r[0] as i32 + 2, l.content.y + r[1] as i32 + 2);
    app.hover(x, y, none);
    assert_eq!(app.down(&mut c, x, y, none), Some(Action::Content(x, y - l.content.y)));
    app.up(x, y, none);
    app.browser.settle(&mut c, 300.0);
    assert_eq!(app.browser.tab().title(), "/tech");
    // Indietro dal pulsante.
    app.down(&mut c, l.back.x + 2, l.back.y + 2, none);
    assert_eq!(app.browser.tab().title(), "HaikuOS Notizie");
    // Scorrimento con rotella e tasti.
    app.wheel(x, y, 2);
    assert!(app.browser.scroll() > 0.0);
    app.key(&mut c, "Home", none);
    assert_eq!(app.browser.scroll(), 0.0);
    // Digitazione nella barra.
    app.down(&mut c, l.address.x + 5, l.address.y + 2, none);
    assert!(app.browser.tab().editing);
    for _ in 0..40 {
        app.key(&mut c, "Backspace", none);
    }
    for ch in "notizie.haiku.test/info".chars() {
        app.key(&mut c, &ch.to_string(), none);
    }
    app.key(&mut c, "Enter", none);
    assert!(!app.browser.tab().editing);
    app.browser.settle(&mut c, 300.0);
    assert_eq!(app.browser.tab().current().unwrap().url, "https://notizie.haiku.test/info");
    // Nuova scheda e segnalibro.
    app.down(&mut c, l.bookmark.x + 2, l.bookmark.y + 2, none);
    assert!(app.browser.is_bookmarked());
    app.down(&mut c, l.new_tab.x + 2, l.new_tab.y + 2, none);
    assert_eq!(app.browser.tabs.len(), 2);
    assert!(app.browser.tab().editing, "la nuova scheda apre la barra in modifica");
    let _ = render(&mut app);
}

#[test]
fn png_images_are_decoded_sized_and_drawn() {
    let mut app = BrowserApp::new(1280, 800);
    let mut c = Client::new(demo_site::Demo);
    go(&mut app, &mut c, "https://notizie.haiku.test/");
    let images = &app.browser.page().unwrap().host.show.images;
    let img = images.find("https://notizie.haiku.test/foto.png").expect("PNG scaricato");
    assert_eq!(img.natural(1.0, 1.0), (120.0, 60.0));
    assert!(images.find("https://notizie.haiku.test/manca.jpg").is_none());
    // Il layout usa la dimensione intrinseca (120×60 px CSS).
    let page = app.browser.layout().unwrap();
    let rect = page.items.iter().find_map(|i| match i {
        web::layout::Item::Image { rect, src: Some(s), .. } if s.ends_with("foto.png") => Some(*rect),
        _ => None,
    }).unwrap();
    assert_eq!((rect.w, rect.h), (120.0, 60.0));
    // Scorre fino all'immagine e controlla un pixel del cerchio (#de7b63) al suo centro.
    app.browser.scroll_by(rect.y - 10.0);
    let buf = render(&mut app);
    let l = app.layout();
    let z = haiku_browser::app::page_zoom(l.u);
    let scroll = app.browser.scroll();
    let px = l.content.x + ((rect.x + 90.0) * z) as i32;
    let py = l.content.y + ((rect.y + 30.0 - scroll) * z) as i32;
    assert_eq!(buf[(py * app.w + px) as usize], 0xde7b63);
}

#[test]
fn cinese_giapponese_e_coreano_nelle_pagine() {
    use web::font::{FontSet, Want};
    let want = Want { families: std::rc::Rc::new(vec!["arial".into()]), weight: 400, italic: false, stretch: 100.0, size: 16.0, axes: Default::default(), features: Default::default() };
    let face = FontSet::default().face(&haiku_browser::faces::SYSTEM, want);
    let mut segni = Vec::new();
    face.shape("a中あ한。", false, &mut segni);
    assert!(segni.iter().all(|g| g.gid != 0), "nessun riquadro");
    assert!(segni[1..].iter().all(|g| g.adv > 40_000 && !face.outline(g).0.is_empty()), "larghi un em e disegnati");
}
