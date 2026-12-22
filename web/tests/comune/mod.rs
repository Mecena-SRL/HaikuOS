//! Aiuti per le prove: parole di una pagina disposta, pagine coi loro script.
#![allow(dead_code)]

use web::host::net::Answer;
use web::js::Interp;
use web::layout::{Item, Page};
use web::storage::new_shared;

/// Parole della pagina e loro posizione: i comandi di testo sono righe intere.
pub fn words(p: &Page) -> Vec<(String, f32, f32)> {
    let mut out: Vec<(String, f32, f32)> = Vec::new();
    for i in &p.items {
        let Item::Text { text, x, y, size, face, gap, .. } = i else { continue };
        let step = face.width(" ", *size, (gap.0, 0.0));
        let (mut at, mut new) = (*x, true);
        for c in text.chars() {
            if c == ' ' {
                (at, new) = (at + step + gap.1, true);
                continue;
            }
            if new {
                out.push((String::new(), at, *y));
            }
            out.last_mut().unwrap().0.push(c);
            (at, new) = (at + step, false);
        }
    }
    out
}

/// Apre una pagina coi suoi script e fa passare `ms` millisecondi; `net` dà il testo di ogni indirizzo chiesto (`None` = 404).
pub fn open(html: &str, url: &str, ms: u32, net: &mut dyn FnMut(&str) -> Option<String>) -> Interp {
    let mut it = Interp::new();
    let own = web::url::Url::parse(url).unwrap().origin();
    let (h, mut now) = (&mut it.host, 1_800_000_000_000.0);
    (h.viewport, h.store, h.session) = ((1280.0, 800.0), Some(new_shared(&own)), Some(new_shared(&own)));
    it.set_clock(now);
    it.open_page(web::html::parse_live(html), url);
    for _ in 0..=ms / 5 {
        while let Some(f) = it.next_fetch() {
            let (body, status) = net(&f.url).map_or((String::new(), 404), |b| (b, 200));
            it.arrived(f.id, Ok(Answer { status, reason: String::new(), url: f.url, headers: vec![], body: body.into_bytes(), ..Answer::default() }));
        }
        it.turn(now);
        now += 5.0;
    }
    it
}
/// Fa passare altri `ms` millisecondi, senza rete.
pub fn pass(it: &mut Interp, ms: u32) {
    for _ in 0..ms / 5 {
        it.turn(it.now_ms + 5.0);
    }
}
/// Un'espressione nella pagina, scritta come testo.
pub fn eval(it: &mut Interp, e: &str) -> String {
    let v = it.eval_source(e).unwrap_or_else(|x| panic!("{x} — console {:?}", it.log));
    it.to_str(&v).map_or(String::new(), |s| s.as_str().into())
}
pub fn source(it: &mut Interp) -> String {
    eval(it, "document.documentElement.outerHTML")
}
