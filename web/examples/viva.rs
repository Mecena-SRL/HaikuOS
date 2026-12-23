//! Apre una pagina locale con i suoi script e stampa la console: `cargo run --release --example viva -- pagina.html`.
//! `MS` = tempo simulato (1000), `E` = codice da provare alla fine, `TESTO=1` = il testo disposto. Accanto alla pagina,
//! `pagina.fai` elenca i gesti di chi la guarda, uno per riga (vedi `gesto`).
use web::host::input::{Act, Mods};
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
        "webm" => "video/webm",
        _ => "text/plain",
    }
}

/// `vai X Y`, `vai #id` (al centro), `giu N`, `su N`, `clic #id`, `doppio #id`, `tasto Control+a`, `scrivi testo`,
/// `rotella DX DY`, `incolla testo`, `attesa MS`. Torna quanto aspettare.
fn gesto(it: &mut Interp, l: &str) -> f64 {
    let (what, rest) = l.split_once(' ').unwrap_or((l, ""));
    let none = Mods::default();
    let nums: Vec<f64> = rest.split(' ').filter_map(|x| x.parse().ok()).collect();
    let at = |it: &mut Interp| {
        if nums.len() == 2 {
            return (nums[0], nums[1]);
        }
        let n = it.host.by_id(rest.trim_start_matches('#')).unwrap();
        let r = it.rect(n);
        ((r[0] + r[2] / 2.0).round(), (r[1] + r[3] / 2.0).round())
    };
    let here = it.host.hand.at.unwrap_or_default();
    match what {
        "vai" => { let (x, y) = at(it); it.input(Act::Move(x, y), none); }
        "giu" => { it.input(Act::Down(here.0, here.1, nums.first().map_or(0, |b| *b as i32)), none); }
        "su" => { it.input(Act::Up(here.0, here.1, nums.first().map_or(0, |b| *b as i32)), none); }
        "clic" | "doppio" => {
            let (x, y) = at(it);
            for _ in 0..if what == "clic" { 1 } else { 2 } {
                it.input(Act::Down(x, y, 0), none);
                it.input(Act::Up(x, y, 0), none);
            }
        }
        "tasto" => {
            let mut m = none;
            let mut k = rest;
            while let Some((a, b)) = k.split_once('+').filter(|x| !x.1.is_empty()) {
                *match a { "Control" => &mut m.ctrl, "Shift" => &mut m.shift, "Alt" => &mut m.alt, _ => &mut m.meta } = true;
                k = b;
            }
            it.input(Act::Key(if k == "Space" { " " } else { k }), m);
        }
        "scrivi" => for c in rest.chars() { it.input(Act::Key(&c.to_string()), none); },
        "rotella" => { it.input(Act::Wheel(here.0, here.1, nums[0], nums[1]), none); }
        "incolla" => {
            it.host.hand.board = rest.into();
            it.input(Act::Key("v"), Mods { ctrl: true, ..none });
        }
        "attesa" => return nums[0],
        _ => panic!("gesto sconosciuto: {l}"),
    }
    if let Some(t) = it.host.clip.take() {
        it.host.hand.board = t;
    }
    50.0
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
        let list = std::fs::read_to_string(path.replace(".html", ".fai")).unwrap_or_default();
        let mut acts = list.lines().filter(|l| !l.is_empty() && !l.starts_with('#'));
        let mut next = now + 300.0;
        let mut end = now + var("MS").and_then(|m| m.parse().ok()).unwrap_or(1000.0);
        let (mut frames, mut asked) = (0, 0);
        while now <= end {
            while let Some(f) = it.next_fetch() {
                asked += 1;
                let p = f.url.strip_prefix("http://prova.test/").map(|p| dir.join(p.split(['?', '#']).next().unwrap()));
                let r = p.ok_or("rete chiusa".to_string()).map(|p| match std::fs::read(&p) {
                    Ok(body) => Answer { status: 200, reason: "OK".into(), url: f.url.clone(), headers: vec![("content-type".into(), kind(&f.url).into())], body, ..Answer::default() },
                    Err(_) => Answer { status: 404, reason: "Not Found".into(), url: f.url.clone(), headers: vec![], body: b"manca".to_vec(), ..Answer::default() },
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
            if now >= next {
                if let Some(l) = acts.next() {
                    next = now + gesto(&mut it, l);
                    end = next + 300.0;
                }
            }
            let film = it.host.media.values().filter_map(|m| m.player.as_ref()).any(|p| p.playing || p.seeking());
            if !film && it.host.load.busy() == 0 && it.next_due().is_none() && it.host.ready == 3 && acts.clone().next().is_none() {
                end = end.min(now + 100.0);
            }
            now += it.next_due().unwrap_or(0.0).clamp(16.0, 50.0);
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
