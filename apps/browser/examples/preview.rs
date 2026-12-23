//! Anteprime del browser: `cargo run --example preview -- <cartella>` scrive PPM a 480×272,
//! 1280×800 e 1920×1080 con il sito dimostrativo (https, nessuna rete reale).
#[path = "common/demo_site.rs"]
mod demo_site;

use haiku_browser::app::BrowserApp;
use haiku_browser::surface::RgbSurface;
use std::io::Write;
use web::http::Client;

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    for (w, h, scroll, url) in [(480, 272, 0, "https"), (480, 272, 3, "https"), (480, 272, 0, "http"), (1280, 800, 0, "https"), (1920, 1080, 0, "https")] {
        let mut app = BrowserApp::new(w, h);
        let mut client = Client::new(demo_site::Demo);
        app.open(&mut client, &format!("{url}://notizie.haiku.test/"));
        app.browser.settle(&mut client, 500.0);
        app.wheel(w / 2, h / 2, scroll);
        let mut buf = vec![0u32; (w * h) as usize];
        let mut s = RgbSurface::new(&mut buf, w, h);
        app.draw(&mut s);
        let suffix = if scroll > 0 { "-scroll" } else if url == "http" { "-http" } else { "" };
        let name = format!("{dir}/browser-{w}x{h}{suffix}.ppm");
        let mut f = std::fs::File::create(&name).unwrap();
        write!(f, "P6\n{w} {h}\n255\n").unwrap();
        for px in &buf {
            f.write_all(&[(px >> 16) as u8, (px >> 8) as u8, *px as u8]).unwrap();
        }
        println!("{name}");
    }
}
