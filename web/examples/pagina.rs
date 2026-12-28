//! Misura i tempi di una pagina salvata: `cargo run --release --example pagina -- pagina.html [foglio.css…]`.
//! `DUMP=1` stampa i testi disposti, `DUMP=2` ogni comando di disegno; `W=390` cambia la larghezza.
use std::rc::Rc;
use std::time::Instant;
use web::css::cascade::{document_stylesheets, Origin, StyleEngine, Stylesheet, Viewport, UA_CSS};
use web::layout::{layout_document, ApproxMeasure, Input, Item};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let html = std::fs::read_to_string(&a[0]).unwrap();
    let css: Vec<String> = a[1..].iter().map(|f| std::fs::read_to_string(f).unwrap()).collect();
    let vp = (std::env::var("W").ok().and_then(|w| w.parse().ok()).unwrap_or(1200.0), 800.0);
    let ms = |t: Instant| t.elapsed().as_micros() as f32 / 1000.0;
    let t = Instant::now();
    let mut doc = web::html::parse(&html);
    eprint!("html {:.1} ms ({} nodi)", ms(t), doc.nodes.len());
    let t = Instant::now();
    let mut sheets = vec![Rc::new(Stylesheet::parse(UA_CSS, Origin::UserAgent))];
    sheets.extend(css.iter().map(|c| Rc::new(Stylesheet::parse(c, Origin::Author))));
    sheets.extend(document_stylesheets(&doc));
    eprint!(", fogli {:.1}", ms(t));
    let t = Instant::now();
    let mut engine = StyleEngine::new(sheets, Viewport { width: vp.0, height: vp.1 });
    let mut styles = engine.compute(&doc, &Default::default(), None);
    engine.pseudos(&mut doc, &Default::default(), &mut styles, None);
    eprint!(", stili {:.1}", ms(t));
    let (mut page, images) = Default::default();
    for _ in 0..2 {
        let t = Instant::now();
        page = layout_document(Input { doc: &doc, styles: &styles, measure: &ApproxMeasure, base: None, images: &images, viewport: vp, focus: None, limit: Default::default() }, None);
        eprint!(", layout {:.1}", ms(t));
    }
    eprintln!(": {} disegni, {} riquadri, {}x{}", page.items.len(), page.boxes.len(), page.width, page.height);
    let dump = std::env::var("DUMP").unwrap_or_default();
    for i in page.items.iter().filter(|_| !dump.is_empty()) {
        match i {
            Item::Text { text, x, y, color, .. } => eprintln!("{x:7.1} {y:7.1} {text} {color:?}"),
            other if dump == "2" => eprintln!("{:.600}", format!("{other:?}")),
            _ => {}
        }
    }
}
