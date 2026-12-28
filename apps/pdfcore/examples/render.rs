//! `cargo run --release --example render -- file.pdf cartella [dpi] [password]`: le pagine in PPM.
use haiku_pdf::Doc;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let dpi: f32 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(72.0);
    let doc = match Doc::open(std::fs::read(&a[1]).unwrap(), a.get(4).map_or("", |s| s)) {
        Ok(d) => d,
        Err(e) => return println!("errore: {e:?}"),
    };
    let t = std::time::Instant::now();
    for k in 0..doc.pages().min(20) {
        let s = dpi / 72.0;
        let (w, h) = doc.size(k);
        let (w, h) = ((w * s + 0.999) as i32, (h * s + 0.999) as i32);
        let p = doc.render(k, s, 0, 0, w, h);
        let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
        out.extend(p.px.iter().flat_map(|&c| [(c >> 16) as u8, (c >> 8) as u8, c as u8]));
        std::fs::write(format!("{}/p{:02}.ppm", a[2], k + 1), out).unwrap();
        std::fs::write(format!("{}/p{:02}.txt", a[2], k + 1), p.text).unwrap();
    }
    println!("{} pagine, {} ms, sommario {}", doc.pages(), t.elapsed().as_millis(), doc.outline().len());
}
