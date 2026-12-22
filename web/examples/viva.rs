//! Apre una pagina locale con i suoi script e stampa la console: `cargo run --release --example viva -- pagina.html`.
//! `MS` = tempo simulato (1000), `E` = codice da provare alla fine, `TESTO=1` = il testo disposto.
use web::host::net::Answer;
use web::js::Interp;

fn kind(p: &str) -> &'static str {
    match p.rsplit('.').next().unwrap_or("") {
        "html" => "text/html",
        "js" | "mjs" => "text/javascript",
        "css" => "text/css",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" => "image/jpeg",
        "wasm" => "application/wasm",
        _ => "text/plain",
    }
}

fn main() {
    let var = |n: &str| std::env::var(n).ok();
    for path in std::env::args().skip(1) {
        let dir = std::path::Path::new(&path).parent().unwrap().to_path_buf();
        let text = web::charset::decode(&std::fs::read(&path).unwrap(), None);
        let t = std::time::Instant::now();
        let mut it = Interp::new();
        it.host.viewport = (1280.0, 800.0);
        it.host.store = Some(web::storage::new_shared("http://prova.test"));
        it.host.session = Some(web::storage::new_shared("http://prova.test"));
        it.host.random = Some(|b| b.iter_mut().enumerate().for_each(|(i, x)| *x = i as u8 * 37 + 5));
        let mut now = 1_800_000_000_000.0;
        it.set_clock(now);
        let base = format!("http://prova.test/{}", path.rsplit('/').next().unwrap());
        it.open_page(web::html::parse(&text), &base);
        let mut end = now + var("MS").and_then(|m| m.parse().ok()).unwrap_or(1000.0);
        let (mut frames, mut asked) = (0, 0);
        while now <= end {
            while let Some(f) = it.next_fetch() {
                asked += 1;
                let p = f.url.strip_prefix("http://prova.test/").map(|p| dir.join(p.split(['?', '#']).next().unwrap()));
                let r = p.ok_or("rete chiusa".to_string()).map(|p| match std::fs::read(&p) {
                    Ok(body) => Answer { status: 200, reason: "OK".into(), url: f.url.clone(), headers: vec![("content-type".into(), kind(&f.url).into())], body },
                    Err(_) => Answer { status: 404, reason: "Not Found".into(), url: f.url.clone(), headers: vec![], body: b"manca".to_vec() },
                });
                if var("RETE").is_some() {
                    eprintln!("{} {} {}", f.method, f.url, r.as_ref().map_or(0, |r| r.status));
                }
                it.arrived(f.id, r);
            }
            frames += it.turn(now) as u32;
            if let Some(web::host::window::Go::Step(d)) = it.host.go.take() {
                it.travel(d);
            }
            for l in it.log.drain(..) {
                println!("{l}");
            }
            if it.host.load.busy() == 0 && it.next_due().is_none() && it.host.ready == 3 {
                end = now;
            }
            now += it.next_due().unwrap_or(0.0).max(16.0);
        }
        if let Some(e) = var("E") {
            match it.eval_source(&e) {
                Ok(v) => println!("= {}", it.inspect(&v, 0)),
                Err(e) => println!("ERR {e}"),
            }
        }
        if var("TESTO").is_some() {
            println!("{}", it.host.show.page.text());
        }
        eprintln!("{path}: {} ms, {frames} fotogrammi, {asked} richieste, pronta {}, fermo {:?}", t.elapsed().as_millis(), it.host.ready, it.halt);
    }
}
