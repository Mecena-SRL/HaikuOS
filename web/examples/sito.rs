//! Fa girare gli script di una pagina salvata come fa il browser e stampa la console.
//! `cargo run --release --example sito -- DIR ORIGINE` con `DIR/index.html`, `DIR/manifest.txt`
//! (righe `src<TAB>file`) e `DIR/css.txt` (un foglio per riga). `NOJS=1` salta gli script,
//! `DUMP=1` stampa il testo disposto, `SRC=1` la sorgente viva.
use std::time::Instant;
use web::css::selector::MatchState;
use web::layout::ApproxMeasure;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let dir = &a[0];
    let origin = a.get(1).cloned().unwrap_or_else(|| "https://example.com".into());
    let html = std::fs::read_to_string(format!("{dir}/index.html")).unwrap();
    let man = std::fs::read_to_string(format!("{dir}/manifest.txt")).unwrap_or_default();
    let map: Vec<(String, String)> = man.lines().filter_map(|l| l.split_once('\t')).map(|(u, f)| (u.replace("&amp;", "&"), f.to_string())).collect();
    let css: Vec<String> = std::fs::read_to_string(format!("{dir}/css.txt")).unwrap_or_default().lines().filter(|l| !l.is_empty()).map(|f| std::fs::read_to_string(format!("{dir}/{f}")).unwrap_or_default()).collect();
    let mut source = html.clone();
    if std::env::var("NOJS").is_err() {
        let doc = web::html::parse(&html);
        let t = Instant::now();
        let mut it = web::js::dom::live(doc, &origin);
        eprintln!("live: {} ms", t.elapsed().as_millis());
        let t = Instant::now();
        let mut look = |u: &str| {
            let f = &map.iter().find(|p| p.0 == u)?.1;
            let s = std::fs::read(format!("{dir}/{f}")).ok().filter(|b| !b.is_empty())?;
            Some(String::from_utf8_lossy(&s).into_owned())
        };
        web::js::dom::run_in(&mut it, &mut look);
        let _ = it.run_micro();
        let _ = it.run_timers(50);
        // `fetch` della pagina: risposte dai file salvati (manifest), il resto 404
        let base = web::url::Url::parse(&format!("{origin}/")).unwrap();
        let abs = |u: &str| web::url::Url::parse_with_base(u, Some(&base)).map(|x| x.to_string()).unwrap_or_default();
        for _ in 0..4 {
            if it.requests.is_empty() {
                break;
            }
            for f in std::mem::take(&mut it.requests) {
                let want = abs(&f.url);
                let file = map.iter().find(|p| abs(&p.0) == want).map(|p| p.1.clone());
                let body = file.and_then(|f| std::fs::read(format!("{dir}/{f}")).ok()).map(|b| String::from_utf8_lossy(&b).into_owned());
                eprintln!("fetch {} {} -> {}", f.method, f.url, if body.is_some() { "file" } else { "404" });
                let res = Some(match body {
                    Some(b) => (200, want.clone(), vec![], b),
                    None => (404, want.clone(), vec![], String::new()),
                });
                web::js::fetch::respond(&mut it, &f, res);
            }
            let _ = it.run_micro();
            let _ = it.run_timers(50);
        }
        eprintln!("script: {} ms, {} passi, {} fetch in attesa", t.elapsed().as_millis(), it.steps, it.requests.len());
        let errs = it.log.iter().filter(|l| l.starts_with("Uncaught") || l.starts_with("[error]")).count();
        for l in &it.log {
            println!("{:.400}", l);
        }
        eprintln!("errori: {errs}");
        let mut out = String::new();
        web::js::dom::serialize(&it.doc, web::dom::Document::ROOT, &mut out);
        source = out;
    }
    if std::env::var("SRC").is_ok() {
        println!("{source}");
    }
    if std::env::var("DUMP").is_ok() {
        let mut sheets: Vec<&str> = css.iter().map(String::as_str).collect();
        if std::env::var("NOJS").is_err() {
            sheets.push("noscript{display:none!important}");
        }
        let (_, p) = web::render_html(&source, None, &sheets, (1280.0, 800.0), &ApproxMeasure, &MatchState::default());
        for i in &p.items {
            if let web::layout::Item::Text { text, x, y, .. } = i {
                eprintln!("{x:7.1} {y:7.1} {text}");
            }
        }
    }
}
