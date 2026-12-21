//! Misura i tempi di una pagina salvata: `cargo run --release --example pagina -- pagina.html [foglio.css…]`.
use std::time::Instant;
use web::css::selector::MatchState;
use web::layout::ApproxMeasure;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let html = std::fs::read_to_string(&a[0]).unwrap();
    let css: Vec<String> = a[1..].iter().map(|f| std::fs::read_to_string(f).unwrap()).collect();
    let css: Vec<&str> = css.iter().map(String::as_str).collect();
    let t = Instant::now();
    let doc = web::html::parse(&html);
    eprintln!("html: {} ms, {} nodi", t.elapsed().as_millis(), doc.nodes.len());
    let t = Instant::now();
    let (_, p) = web::render_html(&html, None, &css, (1200.0, 800.0), &ApproxMeasure, &MatchState::default());
    eprintln!("cascata+layout: {} ms, {} disegni, alta {}", t.elapsed().as_millis(), p.items.len(), p.height);
    pins(&p);
    if std::env::var("DUMP").is_ok() {
        for i in &p.items {
            match i {
                web::layout::Item::Text { text, x, y, color, .. } => eprintln!("{x:7.1} {y:7.1} {text} {color:?}"),
                web::layout::Item::Text { .. } => {}
                other if std::env::var("DUMP").as_deref() == Ok("2") => eprintln!("{:.600}", format!("{other:?}")),
                _ => {}
            }
        }
    }
}

#[allow(dead_code)]
fn pins(p: &web::layout::Page) {
    for pin in &p.pins {
        let t: Vec<String> = pin.items.iter().filter_map(|i| match i { web::layout::Item::Text { text, .. } => Some(text.clone()), web::layout::Item::Image { alt, .. } => Some(format!("[img {alt}]")), _ => None }).take(6).collect();
        eprintln!("pin fixed={} top={} h={} items={} {:?}", pin.fixed, pin.top, pin.h, pin.items.len(), t);
    }
}
