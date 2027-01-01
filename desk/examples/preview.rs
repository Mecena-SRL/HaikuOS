//! Anteprime della scrivania sull'host: `preview <larghezza> <altezza> <cartella>`.
//! Scrive una PNG per scena (desktop, file, foto, musica, impostazioni, overlay).
#[path = "common/misure.rs"]
mod misure;
#[path = "common/png.rs"]
mod png;
use haiku_desk::app::AppKind;
use haiku_desk::apps::files::{Files, View};
use haiku_desk::input::{Event, Key, Mods};
use haiku_desk::{Desk, Overlay, Time};
use haiku_strumenti::Pagina;

/// Porta il puntatore a (x, y) dopo un fotogramma: la forma la decide ciò che è già disegnato lì sotto.
fn punta(d: &mut Desk, x: i32, y: i32) {
    d.frame(&mut vec![0u32; (d.dw * d.dh) as usize], d.dw as usize);
    d.pointer(x, y);
}

#[path = "../tests/comune/disco_copie.rs"]
mod disco_copie;

fn shot(d: &mut Desk, dir: &str, name: &str) {
    // Un fotogramma prima: ciò che si decide al disegno (la barra unica che sale o scende, l'ispettore
    // che si chiude) ha il tempo di finire, se no la foto coglie l'inizio del movimento.
    d.frame(&mut vec![0u32; (d.dw * d.dh) as usize], d.dw as usize);
    d.settle();
    snap(d, dir, name);
}

/// Come `shot` ma senza far passare il tempo (lo stato preparato a mano resta com'è).
fn snap(d: &mut Desk, dir: &str, name: &str) {
    let (w, h) = (d.dw as usize, d.dh as usize);
    let mut buf = vec![0u32; w * h];
    d.invalidate();
    let t0 = std::time::Instant::now();
    d.frame(&mut buf, w);
    let ms = t0.elapsed().as_millis();
    png::write(&format!("{}/{}_{}x{}.png", dir, name, w, h), w, h, &buf);
    eprintln!("{name}: {ms} ms");
}

/// Terminale (docs/forme.md): la griglia di caratteri come la mostrerebbe un terminale (celle 16×32,
/// JetBrains Mono) e le sequenze ANSI vere in `.ans` (`cat` in un terminale a 24 bit).
fn cells(d: &mut Desk, dir: &str, name: &str) {
    use haiku_desk::geom::Rect;
    use haiku_desk::text::{Face, Fonts, Weight};
    d.settle();
    let (w, h) = (d.dw as usize, d.dh as usize);
    let mut buf = vec![0u32; w * h];
    d.frame(&mut buf, w);
    let g = d.celle().expect("terminale");
    std::fs::write(format!("{dir}/{name}_{}x{}.ans", g.w, g.h), g.ansi(None)).unwrap();
    let (cw, ch) = (16, 32);
    let (iw, ih) = ((g.w * cw) as usize, (g.h * ch) as usize);
    let mut img = vec![0u32; iw * ih];
    let mut fonts = Fonts::new();
    let mut p = haiku_desk::paint::Painter::new(&mut img, iw as i32, ih as i32, iw, 256, Some(&mut fonts));
    for k in 0..g.ch.len() {
        let (x, y) = (k as i32 % g.w * cw, k as i32 / g.w * ch);
        p.fill(Rect::new(x, y, cw, ch), g.bg[k] | 0xFF00_0000);
        p.text_ex(x, y + 1, 25, &g.ch[k].to_string(), g.fg[k] | 0xFF00_0000, Face::Mono, Weight::Regular);
    }
    png::write(&format!("{dir}/{name}_{}x{}.png", g.w, g.h), iw, ih, &img);
}

fn phone_of(d: &mut Desk, id: u32) -> &mut haiku_desk::apps::phone::PhoneApp {
    let a = d.app_of(id).unwrap();
    unsafe { &mut *(a.as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::phone::PhoneApp) }
}

fn dischi_of(d: &mut Desk, id: u32) -> &mut haiku_desk::apps::dischi::Dischi {
    let a = d.app_of(id).unwrap();
    unsafe { &mut *(a.as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::dischi::Dischi) }
}

/// Un fotogramma perso: i modelli delle app si aprono al primo disegno.
fn warm(d: &mut Desk) {
    d.settle();
    let (w, h) = (d.dw as usize, d.dh as usize);
    d.frame(&mut vec![0u32; w * h], w);
}

/// Clic sull'area `area` di Dischi (la trova nell'ultimo disegno).
fn dclick(d: &mut Desk, id: u32, area: u16) {
    let r = dischi_of(d, id).hit(area).expect("area di Dischi");
    d.click(r.cx(), r.cy());
    warm(d);
}

fn files_of(d: &mut Desk, id: u32) -> &mut Files {
    let a = d.app_of(id).unwrap();
    unsafe { &mut *(a.as_mut() as *mut dyn haiku_desk::app::App as *mut Files) }
}

/// Rete finta per il Browser: `carta.haikuos.org` risponde con una pagina, gli altri siti no.
fn fake_net(_chi: &str, host: &str, _port: u16, _tls: bool) -> Result<Box<dyn web::http::Stream>, web::http::HttpError> {
    struct Reply(Vec<u8>, usize);
    impl web::http::Stream for Reply {
        fn write_all(&mut self, _: &[u8]) -> Result<(), web::http::HttpError> {
            Ok(())
        }
        fn read(&mut self, buf: &mut [u8]) -> Result<usize, web::http::HttpError> {
            let n = buf.len().min(self.0.len() - self.1);
            buf[..n].copy_from_slice(&self.0[self.1..self.1 + n]);
            self.1 += n;
            Ok(n)
        }
    }
    // Altri siti noti: una pagina di prova col loro nome, per vedere più schede.
    let other = [("it.wikipedia.org", "Game Boy Advance - Wikipedia"), ("www.rust-lang.org", "Rust Programming Language"), ("www.openstreetmap.org", "OpenStreetMap")];
    let login = "<html><head><title>Accedi</title></head><body><h1>Accedi</h1><p>Nome utente</p><input type=\"text\"><p>Password</p><input type=\"password\"><p><button>Entra</button></p></body></html>";
    if host == "scarica.haikuos.org" {
        let body = "immagine di prova di HaikuOS 0.5\n".repeat(64);
        let head = format!("HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"haiku-0.5.iso\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
        return Ok(Box::new(Reply((head + &body).into_bytes(), 0)));
    }
    let body = match other.iter().find(|o| o.0 == host) {
        Some((_, t)) => format!("<meta name=theme-color content={}><title>{t}</title><nav style=\"position:sticky;top:0;background:#fffcf7;padding:8px 0;border-bottom:1px solid #dcd6cc\"><b>{t}</b> · <a href=/>Voce</a> · <a href=/>Discussione</a></nav><h1>{t}</h1>", if host.contains("rust") {"#F8E5C8"} else {"#2B59E8"}) + &"<p>Pagina di prova della rete finta: testo che riempie la pagina per poterla scorrere.</p>".repeat(40),
        None if host == "carta.haikuos.org" => include_str!("carta.html").into(),
        None if host == "carica.haikuos.org" => "<title>Manda un file</title><body style=\"margin:0;padding:12px 16px\"><form method=post enctype=multipart/form-data><input type=file name=f></form><h1>Manda un file</h1><p>Allega il documento da firmare.</p></body>".into(),
        None if host == "modulo.haikuos.org" => "<title>Iscrizione</title><body style=\"margin:0;padding:12px 16px\"><select name=lingua><option>Italiano<option>English<option selected>Français<option>Deutsch<option>Español</select><h1>Iscriviti al diario</h1><p>Scegli la lingua delle lettere.</p></body>".into(),
        None if host == "accesso.poste.it" || host == "p0ste.it" => login.into(),
        None => return Err(web::http::HttpError::Transport("rete finta".into())),
    };
    let head = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    Ok(Box::new(Reply((head + &body).into_bytes(), 0)))
}

/// Rete vera per le prove sui siti: la richiesta HTTP/1.1 scritta dal motore la manda `curl`
/// (TLS e proxy dell'ambiente), la risposta grezza (`--raw`: niente decodifica) torna al motore.
fn curl_net(_chi: &str, host: &str, port: u16, tls: bool) -> Result<Box<dyn web::http::Stream>, web::http::HttpError> {
    struct Curl(String, Vec<u8>, usize);
    impl web::http::Stream for Curl {
        fn write_all(&mut self, req: &[u8]) -> Result<(), web::http::HttpError> {
            let (head, body) = match req.windows(4).position(|w| w == b"\r\n\r\n") {
                Some(i) => (&req[..i], &req[i + 4..]),
                None => (req, &[][..]),
            };
            let head = String::from_utf8_lossy(head);
            let mut lines = head.lines();
            let mut first = lines.next().unwrap_or("").split(' ');
            let (method, path) = (first.next().unwrap_or("GET"), first.next().unwrap_or("/"));
            let mut cmd = std::process::Command::new("curl");
            cmd.args(["-s", "-i", "--raw", "--http1.1", "--max-time", "20", "-X", method]);
            for l in lines.filter(|l| !l.to_ascii_lowercase().starts_with("host:")) {
                cmd.args(["-H", l]);
            }
            if !body.is_empty() {
                cmd.args(["--data-binary", "@-"]);
            }
            cmd.arg(format!("{}{}", self.0, path)).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped());
            let mut ch = cmd.spawn().map_err(|e| web::http::HttpError::Transport(e.to_string()))?;
            use std::io::Write;
            let _ = ch.stdin.take().unwrap().write_all(body);
            let mut out = ch.wait_with_output().map_err(|e| web::http::HttpError::Transport(e.to_string()))?.stdout;
            // Il proxy dell'ambiente antepone la sua risposta al CONNECT: va tolta.
            while out.starts_with(b"HTTP/1.1 200 Connection") || out.starts_with(b"HTTP/1.0 200 Connection") {
                let i = out.windows(4).position(|w| w == b"\r\n\r\n").map_or(out.len(), |i| i + 4);
                out.drain(..i);
            }
            if out.is_empty() {
                return Err(web::http::HttpError::Transport("nessuna risposta".into()));
            }
            (self.1, self.2) = (out, 0);
            Ok(())
        }
        fn read(&mut self, buf: &mut [u8]) -> Result<usize, web::http::HttpError> {
            let n = buf.len().min(self.1.len() - self.2);
            buf[..n].copy_from_slice(&self.1[self.2..self.2 + n]);
            self.2 += n;
            Ok(n)
        }
    }
    let base = format!("{}://{host}{}", if tls { "https" } else { "http" }, if port == 443 || port == 80 { String::new() } else { format!(":{port}") });
    Ok(Box::new(Curl(base, Vec::new(), 0)))
}

fn type_in(d: &mut Desk, text: &str) {
    for ch in text.chars() { d.key(Key::Char(ch), Mods::NONE); }
}

/// Documento `.hdoc` da righe con stile (titolo 0-3, allineamento << 2):
/// `*grassetto*`, `~corsivo~`, `_sottolineato_`.
fn hdoc(rows: &[(&str, u8)]) -> String {
    let (mut lines, mut tags, mut runs) = (Vec::new(), Vec::new(), Vec::new());
    for &(s, t) in rows {
        let (mut l, mut r, mut k) = (String::new(), Vec::new(), 0u64);
        for c in s.chars() {
            match c {
                '*' => k ^= 1,
                '~' => k ^= 2,
                '_' => k ^= 4,
                _ => {
                    l.push(c);
                    r.push(k);
                }
            }
        }
        lines.push(l);
        tags.push(t);
        runs.push(r);
    }
    haiku_carta::rich::encode(&lines, &haiku_carta::rich::Rich { tags, runs, ..Default::default() })
}

fn sample(d: &Desk, dir: &str, name: &str, out: &str) {
    let id = d.fs.lookup(d.fs.docs, name).expect("File Office salvato");
    let haiku_desk::fs::Kind::Office(data) = &d.fs.node(id).kind else { panic!("File Office atteso"); };
    std::fs::write(format!("{dir}/{out}"), data).expect("Copia fixture nell'anteprima");
}

/// Tre conversazioni finte (SMS, Trama, gruppo, carta, adesivo).
fn messaggi_di_prova() {
    let c = |id: u32, ch: u8, pin: u8, un: u32, name: &str, peer: &str| format!("C\t{id}\t{ch}\t{pin}\t0\t0\t{}\t{un}\t{name}\t{peer}\t-\t-\t-\t-\t\t0\t0\t\n", (ch == 0) as u8);
    let m = |mine: u8, t: u32, text: &str| format!("M\t{mine}\t{t}\t1\t{text}\nX\t{:x}\t{:x}\t0\t\t\t{}\n", t + 16, if t == 2 { 1_000_016u32 } else { 0 }, if t == 2 { "aa=Cuore" } else { "" });
    let mut t = String::from("S\t0\t12\t1\t0\t0\t5\t0\n");
    let parts = [
        c(1, 0, 1, 2, "Giulia", "aa11bb22"), m(0, 1_000_000, "Ci vediamo alle otto?"), m(1, 2, "Sì, prenoto io"),
        m(0, 3, "\u{5}luogo\u{5}Trattoria da Nino\u{5}via Roma 12, ore 20"),
        m(0, 4, "\u{5}adesivo\u{5}Bravo\u{5}"), m(1, 5, "\u{5}adesivo\u{5}Grazie\u{5}"),
        c(2, 1, 0, 0, "Mamma", "+393331112233"), m(0, 1, "Hai mangiato?"), m(1, 2, "Sì, tranquilla"),
        c(3, 0, 0, 0, "Condominio", "g:77"), m(0, 1, "Marco: assemblea giovedì"),
    ];
    t.push_str(&parts.concat());
    haiku_desk::messaggi_dati::put(t);
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let w: i32 = a.get(1).and_then(|s| s.parse().ok()).unwrap_or(1920);
    let h: i32 = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(1080);
    let dir = a.get(3).cloned().unwrap_or("/tmp".into());
    if std::env::var("HAIKU_LANG").as_deref() == Ok("en") {
        haiku_desk::lang::set(haiku_desk::lang::Lang::En);
    }
    let only = a.get(4).cloned();
    // HAIKU_SCALE=2: stessi punti, pixel doppi (anteprime nitide da mostrare).
    let scale = std::env::var("HAIKU_SCALE").ok().and_then(|s| s.parse::<i32>().ok()).map_or(if w >= 2560 { 512 } else { 256 }, |k| k * 256);
    let want = |n: &str| only.as_deref().map_or(true, |o| o == n);
    // HAIKU_HOUR forza l'ora (le quattro luci di Carta e luce: 7, 12, 17, 22).
    let fixed: Option<u32> = std::env::var("HAIKU_HOUR").ok().and_then(|s| s.parse().ok());
    let new = |hour: u32| {
        let hour = fixed.unwrap_or(hour);
        let mut d = Desk::new(w, h, scale);
        // HAIKU_TOUCH: schermo a tocco senza mouse (forme tablet e telefono, docs/forme.md).
        if std::env::var("HAIKU_TOUCH").is_ok() {
            d.set_inputs(haiku_desk::config::Ingressi { tocco: true, pad: false, puntatore: false, celle: false, tasti: false });
        }
        // HAIKU_PAD: solo pad, come una TV o un palmare (forma console).
        if std::env::var("HAIKU_PAD").is_ok() {
            d.set_inputs(haiku_desk::config::Ingressi { tocco: false, pad: true, puntatore: false, celle: false, tasti: false });
        }
        d.set_time(Time { year: 2026, month: 12, day: 1, hour, min: 30, sec: 0 });
        d.tick(1000);
        d
    };
    if want("frecce") {
        // Frecce ovunque (docs/carta-e-luce.md §5, fase 8): Orizzonte con Super+T, Avvisi, Tavoli.
        let (n, sup) = (Mods::NONE, Mods::CMD);
        let mut d = new(12);
        d.key(Key::Char('t'), sup);
        d.key(Key::Right, n);
        snap(&mut d, &dir, "frecce_orizzonte");
        d.key(Key::Esc, n);
        d.notify(AppKind::Mail, "Posta nuova", "Da Anna: ci vediamo alle 18?");
        d.notify(AppKind::Calendar, "Riunione", "Alle 15 in sala grande");
        d.key(Key::Char('n'), sup);
        d.settle();
        d.key(Key::Down, n);
        d.key(Key::Down, n);
        snap(&mut d, &dir, "frecce_avvisi");
        d.key(Key::Esc, n);
        d.open(AppKind::Calculator, None);
        d.open(AppKind::Clock, None);
        d.settle();
        d.key(Key::Tab, sup);
        d.settle();
        d.key(Key::Right, n);
        d.key(Key::Right, n);
        snap(&mut d, &dir, "frecce_tavoli");
    }
    if want("porta") {
        // Un file portato fuori da File sulla linguetta di Anteprima: il filo di luce dice dove cade.
        let mut d = new(12);
        let pics = d.fs.pictures;
        let a = d.open(AppKind::Preview, None);
        let id = d.open(AppKind::Files, Some(pics));
        d.settle();
        snap(&mut d, &dir, "porta");
        for _ in 0..30 {
            d.key(Key::Right, Mods::NONE);
            if d.app_of(id).unwrap().selected().is_some_and(|s| !d.fs.node(s).is_dir()) {
                break;
            }
        }
        let (x, y) = d.wins.iter().find(|w| w.id == id).unwrap().app.anchor().unwrap();
        let t = d.horizon_tab(a).unwrap();
        d.pointer(x, y);
        d.event(haiku_desk::input::Event::Button { left: true, right: false, middle: false });
        d.pointer(x + 12, y + 4);
        d.pointer(t.cx(), t.cy());
        snap(&mut d, &dir, "porta");
    }
    if want("puntatore") {
        // Famiglia 5 (design/banco/puntatore.html): le forme del puntatore sul testo, sui bordi, su un
        // campo e su un collegamento; File che porta tre foto, il lazo, il rilascio; un foglio portato.
        use haiku_desk::geom::Rect;
        use haiku_desk::input::Event;
        let (giu, su) = (Event::Button { left: true, right: false, middle: false }, Event::Button { left: false, right: false, middle: false });
        let mut d = new(12);
        let t = d.open(AppKind::Documents, None);
        d.set_frame(t, Rect::new(120, 60, 720, 460));
        type_in(&mut d, "Il puntatore dice cosa si può fare dove sta.");
        let f = d.frame_of(t).unwrap();
        for (n, x, y) in [("testo", f.x + 300, f.y + 150), ("bordo", f.r() - 1, f.y + 250), ("presa", f.r() - 6, f.b() - 6), ("testa", f.x + 200, f.y + 20)] {
            d.pointer(x, y);
            shot(&mut d, &dir, &format!("puntatore_{n}"));
        }
        // Un foglio portato sul bordo sinistro (Affianca) e sull'intestazione di un altro (fascicolo).
        let e = d.open(AppKind::Editor, None);
        d.set_frame(e, Rect::new(520, 300, 640, 360));
        d.settle();
        d.pointer(840, 320);
        d.event(giu);
        for x in (40..=840).rev().step_by(40) {
            d.pointer(x, 330);
        }
        d.pointer(0, 330);
        snap(&mut d, &dir, "puntatore_affianca");
        d.pointer(400, 80);
        snap(&mut d, &dir, "puntatore_fascicolo");
        // Impostazioni: il campo di Cerca della barra laterale.
        let mut d = new(12);
        d.open(AppKind::Settings, None);
        d.key(Key::Esc, Mods::NONE);
        punta(&mut d, 300, 148);
        shot(&mut d, &dir, "puntatore_campo");
        // Browser: un collegamento della pagina.
        haiku_desk::apps::web::set_net(fake_net);
        let mut d = new(12);
        d.open(AppKind::Browser, None);
        type_in(&mut d, "carta.haikuos.org");
        d.key(Key::Enter, Mods::NONE);
        d.settle();
        shot(&mut d, &dir, "puntatore_link"); // la pagina arriva dalla rete coi primi fotogrammi
        punta(&mut d, 240, 362);
        shot(&mut d, &dir, "puntatore_link");
        // File: tre foto prese e portate sulla cartella Viaggi, poi il rilascio e il lazo.
        let mut d = new(12);
        let pics = d.fs.pictures;
        let id = d.open(AppKind::Files, Some(pics));
        d.settle();
        d.frame(&mut vec![0u32; (d.dw * d.dh) as usize], d.dw as usize);
        for _ in 0..30 {
            d.key(Key::Right, Mods::NONE);
            if d.app_of(id).unwrap().selected().is_some_and(|s| !d.fs.node(s).is_dir()) {
                break;
            }
        }
        d.key(Key::Right, Mods { shift: true, ..Mods::NONE });
        d.key(Key::Right, Mods { shift: true, ..Mods::NONE });
        d.settle();
        d.frame(&mut vec![0u32; (d.dw * d.dh) as usize], d.dw as usize);
        let (x, y) = d.wins.iter().find(|w| w.id == id).unwrap().app.anchor().unwrap();
        d.pointer(x, y);
        d.event(giu);
        for k in 1..=18 {
            d.pointer(x - k * 19, y + k / 3);
        }
        snap(&mut d, &dir, "puntatore_porta");
        // Fuori dal foglio diventa il gettone; con Ctrl la freccia ha il più.
        d.pointer(60, 420);
        d.event(Event::ModsDown(Mods { ctrl: true, ..Mods::NONE }));
        snap(&mut d, &dir, "puntatore_gettone");
        d.event(Event::ModsUp(Mods::NONE));
        d.pointer(x - 342, y + 6);
        d.event(su);
        snap(&mut d, &dir, "puntatore_rilascio");
        d.key(Key::Esc, Mods::NONE);
        d.pointer(x + 230, y + 410);
        d.event(giu);
        for k in 1..=8 {
            d.pointer(x + 230 - k * 45, y + 410 - k * 30);
        }
        snap(&mut d, &dir, "puntatore_lazo");
        d.event(su);
        // Una tessera dell'Orizzonte portata più in là, e il mirino delle istantanee.
        let mut d = new(12);
        d.settle();
        d.pointer(64, 772);
        d.event(giu);
        for x in (70..=150).step_by(10) {
            d.pointer(x, 766);
        }
        snap(&mut d, &dir, "puntatore_orizzonte");
        d.event(su);
        d.start_capture(haiku_desk::desk::CapMode::Area, false);
        d.pointer(640, 400);
        shot(&mut d, &dir, "puntatore_istantanea");
    }
    if want("cartellini") {
        // Timer di Orologio in corsa: i cartellini pendono dalla barra (docs/carta-e-luce.md §4).
        let mut d = new(12);
        let now = d.adesso();
        d.alarms.push((AppKind::Clock, now + 42, "Timer finito: Tè".into()));
        d.alarms.push((AppKind::Clock, now + 8 * 60, "Timer finito: Pasta".into()));
        d.open(AppKind::Documents, None);
        shot(&mut d, &dir, "cartellini");
    }
    if want("attivita") {
        // Attività lunghe: l'isola con l'anello accanto allo stato, il foglietto, la × al passaggio.
        let mut d = new(10);
        let v = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let id = d.open(AppKind::Photos, None);
        *d.app_of(id).unwrap() = Box::new(Lavora(v.clone()));
        d.open(AppKind::Files, None);
        d.settle();
        let l = |n: &str, t: &str, percento| haiku_desk::app::Lavoro { nome: n.into(), testo: t.into(), percento };
        *v.borrow_mut() = vec![l("Esporta «Vacanze»", "", 12), l("Copia in Archivio", "4 di 31", 14)];
        d.tick(d.now + 300);
        v.borrow_mut()[0].percento = 62;
        d.tick(d.now + 100_000);
        d.tick(d.now + 10_000);
        snap(&mut d, &dir, "attivita");
        let r = d.attivita().1;
        d.click(r.cx(), r.cy());
        d.tick(d.now + 500);
        snap(&mut d, &dir, "attivita_aperta");
        let q = r.r() - 22;
        d.pointer(q, r.b() + 24);
        d.tick(d.now + 500);
        snap(&mut d, &dir, "attivita_ferma");
    }
    if want("puntini") {
        // Strumenti che non ci stanno: la finestra si stringe, i verbi scendono sotto i tre puntini.
        let mut d = new(10);
        for (k, w) in [(AppKind::Griglia, 360), (AppKind::Officina, 360), (AppKind::Documents, 420)] {
            let id = d.open(k, None);
            d.settle();
            let f = d.frame_of(id).unwrap();
            d.set_frame(id, haiku_desk::geom::Rect::new(f.x, f.y, w, f.h));
            d.settle();
            snap(&mut d, &dir, &format!("puntini_{}_{w}", k.name()));
            if let Some((r, _)) = d.head_view(id).into_iter().find(|v| v.1 == "…") {
                d.click(r.cx(), r.cy());
                d.tick(d.now + 300);
                snap(&mut d, &dir, &format!("puntini_{}_{w}_aperti", k.name()));
                d.key(Key::Esc, Mods::NONE);
            }
            d.close(id);
        }
    }
    if want("fascia") {
        // Fascia sotto il titolo (Cestino pieno, documento buttato) e Vuoto.
        let mut d = new(10);
        let cestino = d.fs.trash;
        d.open(AppKind::Files, Some(cestino));
        d.settle();
        shot(&mut d, &dir, "fascia_vuoto");
        let f = d.fs.children(d.fs.desktop)[0];
        let id = d.open(AppKind::Editor, Some(f));
        d.settle();
        d.fs.trash_it(f).unwrap();
        shot(&mut d, &dir, "fascia_documento");
        d.close(id);
        shot(&mut d, &dir, "fascia_cestino");
        d.open(AppKind::Preview, None);
        shot(&mut d, &dir, "fascia_anteprima");
    }
    if want("spiega") {
        // Il cartellino grande: il puntatore fermo un secondo di più su ogni comando del titolo.
        for k in [AppKind::Files, AppKind::Browser, AppKind::Preview, AppKind::Terminal, AppKind::Calendar, AppKind::Mail, AppKind::Editor] {
            let mut d = new(10);
            let id = d.open(k, if k == AppKind::Preview { d.fs.lookup(d.fs.desktop, "Cartolina.jpg") } else { None });
            d.settle();
            let (f, mut buf, mut visti) = (d.frame_of(id).unwrap(), vec![0u32; (d.dw * d.dh) as usize], Vec::new());
            for y in [f.y + 20, f.y + 60] {
                for x in (f.x + 70..f.r()).step_by(9) {
                    d.pointer(x, y);
                    d.frame(&mut buf, d.dw as usize);
                    d.tick(d.now + 1600);
                    if let Some((nome, _)) = d.spiegato().filter(|s| !visti.contains(&s.0)) {
                        snap(&mut d, &dir, &format!("spiega_{}_{}", k.name(), nome.replace(' ', "_")));
                        visti.push(nome);
                    }
                }
            }
        }
    }
    if want("posto") {
        // Una tessera in basso trascinata: le altre fanno posto, fuori dalla barra il vuoto si chiude.
        let mut d = new(10);
        d.open(AppKind::Files, None);
        d.settle();
        let ks = d.pinned.clone();
        let (a, b) = (d.dock_icon(ks[0]).unwrap_or_default(), d.dock_icon(ks[ks.len() - 2]).unwrap_or_default());
        d.pointer(a.cx(), a.cy());
        d.event(haiku_desk::input::Event::Button { left: true, right: false, middle: false });
        d.pointer(a.cx() + 12, a.cy() - 8);
        d.pointer(b.cx(), b.cy());
        d.tick(d.now + 60);
        snap(&mut d, &dir, "posto_scivola");
        d.tick(d.now + 200);
        snap(&mut d, &dir, "posto_fatto");
        d.pointer(b.cx(), b.cy() - 160);
        d.tick(d.now + 200);
        snap(&mut d, &dir, "posto_fuori");
        d.key(Key::Esc, Mods::NONE);
        d.tick(d.now + 60);
        snap(&mut d, &dir, "posto_esc");
        // L'anello d'attesa, quattro momenti del giro: la figura ingrandita otto volte.
        for n in [0, 3, 6, 9] {
            d.pointer(d.w / 2, d.h / 3);
            let mut buf = vec![0u32; (d.dw * d.dh) as usize];
            d.frame(&mut buf, d.dw as usize);
            d.cursor = haiku_desk::app::Cursor::Attesa(n);
            d.frame(&mut buf, d.dw as usize);
            std::fs::write(format!("{dir}/attesa_{n}_{}.raw", d.dw), buf.iter().flat_map(|p| p.to_le_bytes()).collect::<Vec<u8>>()).ok();
        }
        // Un file portato col tasto destro: il cartellino, poi il menu quando lo si lascia.
        let mut d = new(10);
        let pics = d.fs.pictures;
        let id = d.open(AppKind::Files, Some(pics));
        d.settle();
        let mut buf = vec![0u32; (d.dw * d.dh) as usize];
        d.frame(&mut buf, d.dw as usize);
        let cella = |d: &mut Desk, n: &str| {
            let f = d.fs.lookup(pics, n).unwrap();
            let a = d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::files::Files;
            unsafe { &*a }.cell(f).unwrap_or_default()
        };
        let (a, b) = (cella(&mut d, "Bosco 12.jpg"), cella(&mut d, "Viaggi"));
        let destro = |right| haiku_desk::input::Event::Button { left: false, right, middle: false };
        d.pointer(a.cx(), a.cy());
        d.event(destro(true));
        d.pointer(a.cx() + 9, a.cy());
        d.pointer(b.cx(), b.cy());
        snap(&mut d, &dir, "posto_destro_porta");
        d.event(destro(false));
        snap(&mut d, &dir, "posto_destro_menu");
    }
    if want("comandi") {
        let ctrl = Mods { ctrl: true, ..Mods::NONE };
        // I comandi nella casella di Cerca del titolo.
        for (k, q) in [(AppKind::Documents, "espo"), (AppKind::Documents, "gras"), (AppKind::Files, "nuo"), (AppKind::Editor, "vai"), (AppKind::Mail, "arch"), (AppKind::Notes, "nuo"), (AppKind::Calendar, "sett")] {
            let mut d = new(10);
            d.open(k, None);
            d.settle();
            let mut buf = vec![0u32; (d.dw * d.dh) as usize];
            d.frame(&mut buf, d.dw as usize);
            d.key(Key::Char('f'), ctrl);
            d.settle();
            type_in(&mut d, q);
            shot(&mut d, &dir, &format!("comandi_{}_{q}", k.name()));
            println!("{} {q}: {:?}", k.name(), d.comandi_view().iter().map(|c| (&c.1, c.2)).collect::<Vec<_>>());
        }
    }
    if want("luce") {
        // Luce app per app: Fotocamera nasce al buio, File messo sempre scuro, la pagina Aspetto li elenca.
        let mut d = new(10);
        d.luci.push((AppKind::Files, true));
        d.open(AppKind::Camera, None);
        shot(&mut d, &dir, "luce_fotocamera");
        d.open(AppKind::Files, None);
        shot(&mut d, &dir, "luce_file");
        let id = d.open(AppKind::Settings, None);
        d.settle();
        d.app_of(id).unwrap().goto("aspetto");
        shot(&mut d, &dir, "luce_aspetto");
    }
    if want("vuoti") {
        // Il vuoto nelle app a cuore: lo stesso `ui::vuoto`, detto a comandi (record 16).
        for k in [AppKind::Notes, AppKind::Contacts, AppKind::Clock, AppKind::Base, AppKind::Officina, AppKind::Phone, AppKind::Messages, AppKind::Passwords, AppKind::Mail, AppKind::Calendar] {
            let mut d = new(10);
            d.open(k, None);
            d.settle();
            shot(&mut d, &dir, &format!("vuoti_{}", k.name()));
        }
    }
    if want("annulla") {
        // Un solo biglietto «Annulla»: il foglio chiuso (scrivania) e il file nel Cestino (dentro File).
        let mut d = new(10);
        d.open(AppKind::Files, Some(d.fs.desktop));
        let id = d.open(AppKind::Clock, None);
        d.settle();
        d.close(id);
        d.tick(d.now + 1000);
        d.tick(d.now + 1000);
        snap(&mut d, &dir, "annulla_foglio");
        // Il cartellino a capsula sotto il primo verbo del titolo.
        let id = d.window_ids()[0];
        if let Some((r, _)) = d.head_view(id).into_iter().find(|v| v.1 != "glifo") {
            d.pointer(r.cx(), r.cy());
            d.tick(d.now + 700);
            shot(&mut d, &dir, "annulla_cartellino");
        }
        d.tick(d.now + 9000);
        d.key(Key::Down, Mods::NONE);
        d.key(Key::Right, Mods::NONE);
        d.key(Key::Delete, Mods::NONE);
        d.tick(d.now + 1000);
        snap(&mut d, &dir, "annulla_file");
    }
    if want("protetta") {
        // Barra di sistema protetta: a tutto schermo la scritta per uscire, poi la password che
        // pende dalla barra; sulla scrivania l'intestazione vera accende la sua linguetta
        // (docs/carta-e-luce.md §5, fase 8).
        let mut d = new(12);
        d.set_password_with(Some("uno"), 10);
        let id = d.open(AppKind::Documents, None);
        d.settle();
        d.toggle_full(id);
        d.pointer(640, 400);
        for _ in 0..5 {
            let t = d.now + 400;
            d.tick(t);
        }
        snap(&mut d, &dir, "protetta_full");
        d.open(AppKind::Disks, None);
        shot(&mut d, &dir, "protetta_password");
        d.key(Key::Esc, Mods::default());
        d.toggle_full(id);
        d.open(AppKind::Files, None);
        d.settle();
        let f = d.frame_of(id).unwrap();
        d.pointer(f.x + f.w / 2, f.y + 12);
        shot(&mut d, &dir, "protetta_testa");
    }
    if want("apricon") {
        // Apri con ›: icona della scrivania, lista accanto con le app, «Usa sempre», File, Impostazioni.
        let mut d = new(12);
        d.settle();
        let jpg = d.fs.lookup(d.fs.desktop, "Cartolina.jpg").unwrap();
        let r = d.desk_icon_rect(jpg).unwrap();
        let riga = |v: Vec<(haiku_desk::geom::Rect, String)>, t: &str| v.into_iter().find(|m| m.1.ends_with(t)).map(|m| m.0);
        d.right(r.cx(), r.cy());
        snap(&mut d, &dir, "apricon_icona");
        if let Some(ac) = riga(d.menu_view(), "Apri con") {
            d.pointer(ac.cx(), ac.cy());
        }
        if let Some(f) = riga(d.accanto_view(), "Foto") {
            d.pointer(f.x + 60, f.cy());
        }
        snap(&mut d, &dir, "apricon_lista");
        if let Some(s) = riga(d.accanto_view(), ".jpg") {
            d.click(s.cx(), s.cy());
        }
        snap(&mut d, &dir, "apricon_sempre");
        if let Some(f) = riga(d.accanto_view(), "Foto") {
            d.click(f.x + 60, f.cy());
        }
        shot(&mut d, &dir, "apricon_foto");
        let id = d.open(AppKind::Files, Some(d.fs.desktop));
        d.settle();
        let txt = d.fs.lookup(d.fs.desktop, "Benvenuto.txt").unwrap();
        d.frame(&mut vec![0u32; (d.dw * d.dh) as usize], d.dw as usize);
        let f = d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut Files;
        if let Some(c) = unsafe { &mut *f }.cell(txt) {
            d.right(c.cx(), c.cy());
            if let Some(ac) = riga(d.menu_view(), "Apri con") {
                d.pointer(ac.cx(), ac.cy());
            }
            if let Some(a) = riga(d.accanto_view(), "Anteprima") {
                d.pointer(a.x + 60, a.cy());
            }
        }
        snap(&mut d, &dir, "apricon_file");
        d.key(Key::Esc, Mods::default());
        d.open(AppKind::Settings, None);
        d.menu_action(1000 + haiku_desk::apps::settings::pane_names().position(|n| n == "App predefinite").unwrap() as u16);
        shot(&mut d, &dir, "apricon_impostazioni");
    }
    if want("proprieta") {
        // Menu del file e Proprietà in finestre a parte (Ivan, 21/12/2026): Generale, Dettagli, nome
        // da cambiare, due finestre insieme.
        use haiku_desk::apps::proprieta::{Proprieta, SCHEDA};
        let mut d = new(12);
        d.settle();
        let jpg = d.fs.lookup(d.fs.desktop, "Cartolina.jpg").unwrap();
        let txt = d.fs.lookup(d.fs.desktop, "Benvenuto.txt").unwrap();
        let r = d.desk_icon_rect(jpg).unwrap();
        d.right(r.cx(), r.cy());
        snap(&mut d, &dir, "prop_menu");
        d.key(Key::Esc, Mods::default());
        d.fs.node_mut(jpg).tags = 0b101;
        d.proprieta(jpg, false);
        shot(&mut d, &dir, "prop_foto");
        let id = *d.window_ids().last().unwrap();
        let a = d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut Proprieta;
        if let Some(t) = unsafe { &*a }.zona(SCHEDA + 1) {
            d.click(t.cx(), t.cy());
            d.pointer(t.x - 160, t.y + 220);
        }
        snap(&mut d, &dir, "prop_dettagli");
        if let Some(t) = unsafe { &*a }.zona(SCHEDA) {
            d.click(t.cx(), t.cy());
        }
        d.proprieta(jpg, true);
        snap(&mut d, &dir, "prop_nome");
        d.key(Key::Esc, Mods::default());
        // Due finestre insieme: una per file, si spostano.
        d.proprieta(txt, false);
        d.settle();
        let ids = d.window_ids();
        let (w, h) = (d.dw, d.dh);
        d.set_frame(ids[0], haiku_desk::geom::Rect::new(w / 2 - 470, 110, 440, 380));
        d.set_frame(ids[1], haiku_desk::geom::Rect::new(w / 2 + 30, 170, 440, 380));
        shot(&mut d, &dir, "prop_due");
    }
    if want("archivi") {
        // Imposta come sfondo, Comprimi ed Estrai qui (21/12/2026): il menu della foto e quello
        // dell'archivio, la foto come sfondo, la scelta «Immagine» nelle Impostazioni, File.
        let mut d = new(12);
        d.settle();
        let scr = d.fs.desktop;
        let jpg = d.fs.lookup(scr, "Cartolina.jpg").unwrap();
        let pick = |d: &mut Desk, f, t: &str| {
            let r = d.desk_icon_rect(f).unwrap();
            d.right(r.cx(), r.cy());
            if let Some(m) = d.menu_view().into_iter().find(|m| m.1 == t) {
                d.click(m.0.cx(), m.0.cy());
            }
        };
        let r = d.desk_icon_rect(jpg).unwrap();
        d.right(r.cx(), r.cy());
        snap(&mut d, &dir, "arch_menu_foto");
        d.key(Key::Esc, Mods::default());
        pick(&mut d, jpg, "Comprimi");
        let z = d.fs.lookup(scr, "Cartolina.zip").unwrap();
        d.settle();
        let r = d.desk_icon_rect(z).unwrap();
        d.right(r.cx(), r.cy());
        if let Some(m) = d.menu_view().into_iter().find(|m| m.1 == "Estrai qui") {
            d.pointer(m.0.cx(), m.0.cy());
        }
        snap(&mut d, &dir, "arch_menu_zip");
        d.key(Key::Esc, Mods::default());
        pick(&mut d, jpg, "Imposta come sfondo");
        shot(&mut d, &dir, "arch_sfondo");
        let id = d.open(AppKind::Settings, None);
        d.key(Key::Esc, Mods::NONE);
        type_in(&mut d, "sfondo");
        d.key(Key::Enter, Mods::NONE);
        shot(&mut d, &dir, "arch_impostazioni");
        d.close(id);
        // File: una cartella da comprimere (il suo menu) accanto all'archivio.
        let p = d.fs.mkdir(scr, "Progetto", 0);
        d.fs.add(p, "Leggimi.md", haiku_desk::fs::Kind::Text("# Progetto\n".into()), 11, 0);
        let f = d.open(AppKind::Files, Some(scr));
        d.settle();
        let t = d.now + 8000;
        d.tick(t);
        let mut b = vec![0u32; (d.dw * d.dh) as usize];
        d.frame(&mut b, d.dw as usize);
        let a = d.app_of(f).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::files::Files;
        if let Some(c) = unsafe { &mut *a }.cell(p) {
            d.right(c.cx(), c.cy());
            if let Some(m) = d.menu_view().into_iter().find(|m| m.1 == "Comprimi") {
                d.pointer(m.0.cx(), m.0.cy());
            }
        }
        snap(&mut d, &dir, "arch_file");
    }
    if want("isola") {
        // Isola dell'app allungata con la sezione Formato aperta (docs/carta-e-luce.md, Isole).
        let mut d = new(12);
        d.open(AppKind::Documents, None);
        d.settle();
        let a = d.isola_view()[0].0;
        d.click(a.cx(), a.cy());
        d.settle();
        if let Some(m) = d.isola_view().into_iter().find(|s| s.1 == "Formato" || s.1 == "Modifica") {
            d.click(m.0.cx(), m.0.cy());
        }
        snap(&mut d, &dir, "isola");
    }
    if want("menu_isola") {
        // I menu dell'isola dell'app aperti uno per uno; poi la barra trasparente con tutte le voci.
        let mut d = new(12);
        d.open(AppKind::Documents, None);
        d.settle();
        let a = d.isola_view()[0].0;
        d.click(a.cx(), a.cy());
        d.settle();
        // Il primo con un clic, gli altri passandoci sopra (come sul Mac: il menu segue il puntatore).
        for (k, (r, _)) in d.isola_view().into_iter().enumerate().skip(1).take(4) {
            if k == 1 {
                d.click(r.cx(), r.cy());
            } else {
                d.pointer(r.cx(), r.cy());
            }
            d.settle();
            snap(&mut d, &dir, &format!("menu_isola_{k}"));
        }
        d.key(Key::Esc, Mods::NONE);
        d.cfg.isole = 2;
        d.settle();
        d.invalidate();
        snap(&mut d, &dir, "barra_trasparente");
        let m = d.isola_view()[2].0;
        d.click(m.cx(), m.cy());
        d.settle();
        snap(&mut d, &dir, "barra_trasparente_menu");
    }
    if want("isola_freccia") {
        // La freccia dell'isola dell'app (Ivan 21/12/2026): le sezioni escono in 200 ms e la freccia
        // corre in fondo girandosi; un clic su ‹ le richiude. Poi lo stesso a tutto schermo.
        let mut d = new(12);
        let id = d.open(AppKind::Documents, None);
        d.settle();
        let mut film = |d: &mut Desk, nome: &str| {
            let f = d.freccia_isola();
            d.click(f.cx(), f.cy());
            let t0 = d.now;
            for i in 0..12 {
                d.tick(t0 + i * 20);
                d.invalidate();
                snap(d, &dir, &format!("{nome}_{i:02}"));
            }
        };
        film(&mut d, "freccia_apre");
        film(&mut d, "freccia_chiude");
        d.toggle_full(id);
        d.settle();
        d.pointer(640, 1);
        d.settle();
        film(&mut d, "freccia_pieno");
        let m = d.isola_view()[2].0;
        d.click(m.cx(), m.cy());
        d.settle();
        snap(&mut d, &dir, "freccia_pieno_menu");
    }
    if want("regolazioni") {
        // Isola dello stato e Regolazioni (Ivan 21/12/2026): un segno acceso, tre dietro la freccia,
        // l'isola allungata, la capsula ambra con le icone, il foglio «cinque, sette, cinque».
        let mut d = new(12);
        d.open(AppKind::Documents, None);
        d.settle();
        d.battery = Some(87);
        d.focus_mode = true;
        d.invalidate();
        snap(&mut d, &dir, "regolazioni_1_segno");
        d.cfg.contrasto = true;
        d.cfg.lettore = true;
        d.rec = Some(haiku_desk::desk::Recording { area: haiku_desk::geom::Rect::new(0, 0, 10, 10), frames: Vec::new(), last: 0, t0: 0 });
        d.invalidate();
        snap(&mut d, &dir, "regolazioni_2_freccia");
        let f = d.isola_stato().1;
        d.click(f.cx(), f.cy());
        d.invalidate();
        snap(&mut d, &dir, "regolazioni_3_lunga");
        d.key(Key::Esc, Mods::NONE);
        (d.cfg.contrasto, d.cfg.lettore, d.rec) = (false, false, None);
        let song = d.fs.all_of(d.fs.home, |k| matches!(k, haiku_desk::fs::Kind::Audio { .. }))[0];
        if let haiku_desk::fs::Kind::Audio { title, artist, secs, .. } = d.fs.node(song).kind.clone() {
            (d.media.title, d.media.artist, d.media.dur) = (title, artist, secs * 1000);
        }
        (d.media.track, d.media.pos, d.media.playing, d.media.volume) = (Some(song), 72_000, true, 560);
        d.brightness = 1000; // il velo della luce bassa scurirebbe la prova
        let p = d.isola_stato().0;
        d.click(p.cx(), p.cy());
        d.tick(d.now + 400);
        d.invalidate();
        snap(&mut d, &dir, "regolazioni_4_foglio");
        d.key(Key::Down, Mods::NONE);
        d.key(Key::Down, Mods::NONE);
        d.invalidate();
        snap(&mut d, &dir, "regolazioni_5_tasti");
    }
    if want("player") {
        // Famiglia 6 (design/banco/player.html): l'anteprima rapida di un video e di un brano (Spazio
        // in File), Musica stretta con un video.
        for (n, video) in [("video", true), ("brano", false)] {
            let mut d = new(12);
            let cartella = if video { d.fs.movies } else { d.fs.music };
            let id = d.open(AppKind::Files, Some(cartella));
            d.settle();
            d.frame(&mut vec![0u32; (d.dw * d.dh) as usize], d.dw as usize);
            if video {
                while !d.app_of(id).unwrap().selected().is_some_and(|s| !d.fs.node(s).is_dir()) {
                    d.key(Key::Right, Mods::NONE);
                }
                d.key(Key::Char(' '), Mods::NONE);
            } else {
                // In Musica ci sono solo le cartelle degli album: il brano direttamente.
                let song = d.fs.all_of(d.fs.music, |k| matches!(k, haiku_desk::fs::Kind::Audio { .. }))[0];
                d.quick_look(Some(song));
            }
            d.tick(d.now + 3000);
            shot(&mut d, &dir, &format!("player_anteprima_{n}"));
            if video {
                // Il volume si allarga sul posto passandoci sopra; poi i tasti se ne vanno.
                let r = d.ql_rect();
                d.pointer(r.r() - 56, r.b() - 28);
                for _ in 0..2 {
                    snap(&mut d, &dir, "player_anteprima_volume");
                    d.tick(d.now + 300);
                }
                snap(&mut d, &dir, "player_anteprima_volume");
                d.pointer(r.cx(), r.cy());
                snap(&mut d, &dir, "player_anteprima_senza");
                d.tick(d.now + 2500);
                snap(&mut d, &dir, "player_anteprima_senza");
            }
        }
        // Le altre cose: una foto, un testo, una cartella.
        for n in ["Cartolina.jpg", "Benvenuto.txt", ""] {
            let mut d = new(12);
            let f = d.fs.lookup(d.fs.desktop, n).unwrap_or(d.fs.pictures);
            d.quick_look(Some(f));
            d.tick(d.now + 500);
            snap(&mut d, &dir, &format!("anteprima_{}", n.split('.').next().unwrap().to_lowercase()));
        }
        let mut d = new(12);
        let vid = d.fs.all_of(d.fs.movies, |k| matches!(k, haiku_desk::fs::Kind::Video { .. }))[1];
        let id = d.open(AppKind::Music, Some(vid));
        d.set_frame(id, haiku_desk::geom::Rect::new(300, 80, 560, 600));
        d.tick(d.now + 5000);
        d.pointer(580, 300);
        shot(&mut d, &dir, "player_stretto");
    }
    if want("stato") {
        // Isola dello stato: capsula ambra mentre si registra lo schermo, Silenzio, Spegni.
        let mut d = new(12);
        d.open(AppKind::Documents, None);
        d.settle();
        d.battery = Some(87);
        d.focus_mode = true;
        d.rec = Some(haiku_desk::desk::Recording { area: haiku_desk::geom::Rect::new(0, 0, 10, 10), frames: Vec::new(), last: 0, t0: 0 });
        d.open(AppKind::Files, None);
        d.open(AppKind::Music, None);
        d.settle();
        snap(&mut d, &dir, "stato");
    }
    if want("cerchi") {
        // I tre cerchi della finestra: a riposo, poi col puntatore su ognuno (cerchi_1..3).
        let mut d = new(12);
        let b = d.open(AppKind::Files, None);
        let a = d.open(AppKind::Documents, None);
        d.settle();
        d.set_frame(b, haiku_desk::geom::Rect::new(60, 60, 520, 300));
        d.set_frame(a, haiku_desk::geom::Rect::new(300, 200, 760, 480));
        d.settle();
        snap(&mut d, &dir, "cerchi_0");
        let hh = d.th.head_h;
        for k in 1..=3 {
            // Il puntatore nella presa, sotto il cerchio, perché il segno si veda.
            d.pointer(300 + hh / 2 + (k - 1) * hh * 5 / 8 + 6, 200 + hh - 6);
            d.tick(d.now + 200);
            d.invalidate();
            snap(&mut d, &dir, &format!("cerchi_{k}"));
        }
    }
    if want("pieno") {
        // Foglio a tutto schermo: i comandi della finestra stanno nell'isola dell'app.
        let mut d = new(12);
        d.cfg.isole = std::env::var("HAIKU_ISOLE").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        let id = d.open(AppKind::Documents, None);
        d.settle();
        d.toggle_full(id);
        d.settle();
        d.pointer(640, if std::env::var("HAIKU_TOP").is_ok() { 1 } else { 400 });
        snap(&mut d, &dir, "pieno");
    }
    if want("tavoli") {
        // Tre tavoli: i puntini accanto all'ora (il secondo è quello davanti).
        let mut d = new(12);
        d.notify(AppKind::Mail, "Nuovo messaggio", "");
        d.add_space();
        d.add_space();
        d.go_space(1);
        d.open(AppKind::Music, None);
        d.settle();
        snap(&mut d, &dir, "tavoli");
    }
    if want("analisi") {
        // docs/analisi-ui-ux.md: vassoio degli appunti (Super+V) e foglio dei tasti (Super+/).
        let mut d = new(12);
        d.open(AppKind::Editor, None);
        d.settle();
        let ctrl = Mods { ctrl: true, ..Mods::NONE };
        for t in ["Lista della spesa: pane, latte", "https://haikuos.org/manuale", "Riunione giovedì alle 10"] {
            d.type_text(t);
            d.key(Key::Char('a'), ctrl);
            d.key(Key::Char('c'), ctrl);
        }
        d.key(Key::Char('v'), Mods::CMD);
        shot(&mut d, &dir, "vassoio");
        d.key(Key::Esc, Mods::NONE);
        d.key(Key::Char('/'), Mods::CMD);
        shot(&mut d, &dir, "tasti");
        d.key(Key::Esc, Mods::NONE);
        let f = d.open(AppKind::Files, None);
        let _ = f;
        d.key(Key::Char('a'), Mods::CMD);
        shot(&mut d, &dir, "pannello");
        d.menu_action(934);
        shot(&mut d, &dir, "contrasto");
        d.key(Key::Char('a'), Mods::CMD);
        d.menu_action(934);
        d.pointer(d.w / 3, d.h / 3);
        d.key(Key::Char('+'), Mods::CMD);
        d.key(Key::Char('+'), Mods::CMD);
        shot(&mut d, &dir, "lente");
        d.key(Key::Char('-'), Mods::CMD);
        d.key(Key::Char('-'), Mods::CMD);
        d.menu_action(935);
        d.key(Key::Char('/'), Mods::CMD);
        let r = d.menu_rect_of(4);
        d.pointer(r.x + 30, r.cy());
        d.tick(9_000);
        shot(&mut d, &dir, "lettore");
    }
    if want("messaggi") {
        // Messaggi con conversazioni di prova (SMS, Trama, gruppo, carta, adesivo), nelle quattro forme:
        // `… 240 320` (tasti), `HAIKU_TOUCH=1 … 360 780`, `HAIKU_TOUCH=1 … 960 600`, `… 1280 800`.
        messaggi_di_prova();
        let mut d = new(10);
        d.open(AppKind::Messages, None);
        shot(&mut d, &dir, "messaggi_elenco");
        d.key(Key::Down, Mods::NONE);
        d.key(Key::Enter, Mods::NONE);
        shot(&mut d, &dir, "messaggi_chat");
        // Un messaggio scelto: le azioni sopra il campo.
        d.key(Key::Up, Mods { alt: true, ..Mods::NONE });
        d.tick(9_000);
        shot(&mut d, &dir, "messaggi_azioni");
        d.overlay = Overlay::None;
    }
    if want("griglia") {
        let mut d = new(10);
        let id = d.open(AppKind::Griglia, None);
        d.set_frame(id, haiku_desk::geom::Rect::new(d.w / 20, 52, d.w * 9 / 10, (d.h - 135).max(240)));
        // A first frame sets the scroll viewport as when launched normally.
        d.settle();
        let stride = d.dw as usize;
        let mut frame = vec![0u32; stride * d.dh as usize];
        d.frame(&mut frame, stride);
        let (ctrl, shift, alt) = (Mods { ctrl: true, ..Mods::NONE }, Mods { shift: true, ..Mods::NONE }, Mods { alt: true, shift: true, ..Mods::NONE });
        // Tab tra le colonne, Invio torna alla prima (come Calc); Alt+= somma i numeri sopra.
        type_in(&mut d, "Preventivo documentario");
        d.key(Key::Enter, Mods::NONE);
        for row in [["Voce", "Costo", "Giorni", "Al giorno"], ["Ricerca", "1500", "10", "=b3/c3"], ["Riprese", "10000", "20", ""], ["Montaggio", "3000", "15", ""], ["Archivio", "1000", "5", ""]] {
            for (k, f) in row.iter().enumerate().filter(|f| !f.1.is_empty()) {
                if k > 0 { d.key(Key::Tab, Mods::NONE); }
                type_in(&mut d, f);
            }
            d.key(Key::Enter, Mods::NONE);
        }
        type_in(&mut d, "Totale");
        for _ in 0..2 {
            d.key(Key::Tab, Mods::NONE);
            d.key(Key::Char('='), alt);
        }
        d.key(Key::Tab, Mods::NONE);
        type_in(&mut d, "=b7/c7");
        d.key(Key::Enter, Mods::NONE);
        // D3 riempita in basso (Ctrl+D) coi riferimenti spostati.
        let go = |d: &mut Desk, down: usize, right: usize| {
            d.key(Key::Home, ctrl);
            for _ in 0..down { d.key(Key::Down, Mods::NONE); }
            for _ in 0..right { d.key(Key::Right, Mods::NONE); }
        };
        go(&mut d, 2, 3);
        for _ in 0..3 { d.key(Key::Down, shift); }
        d.key(Key::Char('d'), ctrl);
        // Formati dalla barra: intestazione e totale in grassetto con un fondo, i soldi in euro, un secondo foglio.
        go(&mut d, 1, 0);
        for _ in 0..3 { d.key(Key::Right, shift); }
        d.key(Key::Char('b'), ctrl);
        d.menu_action(1270);
        d.key(Key::PgDn, Mods { alt: true, ..Mods::NONE });
        d.key(Key::PgUp, Mods { alt: true, ..Mods::NONE });
        for col in [1, 3] {
            go(&mut d, 2, col);
            for _ in 0..4 { d.key(Key::Down, shift); }
            d.menu_action(1237);
        }
        // I costi scelti: nella riga in fondo somma, media e conteggio.
        go(&mut d, 2, 1);
        for _ in 0..3 { d.key(Key::Down, shift); }
        shot(&mut d, &dir, "griglia");
        d.key(Key::Down, Mods::NONE);
        d.key(Key::F(2), Mods::NONE);
        shot(&mut d, &dir, "griglia_formula");
        d.key(Key::Esc, Mods::NONE);
        d.key(Key::Char('f'), ctrl);
        type_in(&mut d, "rip");
        d.key(Key::Enter, Mods::NONE);
        shot(&mut d, &dir, "griglia_cerca");
        // Un grafico dai costi scelti, poi a torta.
        d.key(Key::Esc, Mods::NONE);
        go(&mut d, 1, 0);
        for _ in 0..4 { d.key(Key::Down, shift); }
        d.key(Key::Right, shift);
        d.menu_action(1280);
        shot(&mut d, &dir, "griglia_grafico");
        d.menu_action(1283);
        shot(&mut d, &dir, "griglia_torta");
        d.menu_action(1280);
        d.tick(d.now + 1600);
        d.settle();
        sample(&d, &dir, "Senza titolo.xlsx", "Griglia-demo.xlsx");
        d.menu_action(1284);
        // Barre nel costo, scala di colori nei giorni, filtro sui titoli e il titolo unito.
        go(&mut d, 2, 1);
        d.menu_action(1295);
        go(&mut d, 2, 2);
        d.menu_action(1294);
        go(&mut d, 1, 0);
        d.menu_action(1286);
        go(&mut d, 0, 0);
        for _ in 0..3 { d.key(Key::Right, shift); }
        d.menu_action(1287);
        go(&mut d, 3, 1);
        shot(&mut d, &dir, "griglia_colori");
        go(&mut d, 1, 0);
        if let Some((x, y)) = d.frame_of(id).map(|f| (f.x, f.y)) {
            d.click(x + 183, y + 132);
        }
        shot(&mut d, &dir, "griglia_filtro");
    }
    if want("lente") {
        // La lente si allarga sul posto in casella, verso sinistra (Ivan 21/12/2026).
        let mut d = new(12);
        let id = d.open(AppKind::Terminal, None);
        d.set_frame(id, haiku_desk::geom::Rect::new(60, 60, 440, 300));
        d.settle();
        shot(&mut d, &dir, "lente_chiusa");
        if let Some(l) = d.head_view(id).into_iter().find(|v| v.1 == "lente").map(|v| v.0) {
            d.click(l.cx(), l.cy());
        }
        shot(&mut d, &dir, "lente_aperta");
    }
    if want("riquadro") {
        // Il messaggio di Posta: testo a più righe del sistema, una citazione, un tratto scelto.
        let mut d = new(12);
        d.open(AppKind::Mail, None);
        d.settle();
        d.key(Key::Char('n'), Mods { ctrl: true, ..Mods::NONE });
        d.key(Key::Tab, Mods::NONE);
        d.key(Key::Tab, Mods::NONE);
        shot(&mut d, &dir, "riquadro_vuoto");
        for t in ["> Ci vediamo domani alla stazione?", "> Porto io i biglietti.", "", "Ciao Anna, va benissimo: arrivo col treno delle nove e ti aspetto davanti all'edicola, così facciamo colazione insieme prima di partire. Se piove ci troviamo dentro, vicino al tabellone.", "", "A domani"] {
            d.type_text(t);
            d.key(Key::Enter, Mods::NONE);
        }
        shot(&mut d, &dir, "riquadro");
        for k in [Key::Up, Key::Up, Key::Up, Key::Up] {
            d.key(k, Mods { shift: true, ..Mods::NONE });
        }
        shot(&mut d, &dir, "riquadro_scelto");
    }
    if want("campi") {
        // Casella di Cerca nel titolo con la × sotto il puntatore, una parola scelta; Indice; rinominare.
        let mut d = new(12);
        let id = d.open(AppKind::Terminal, None);
        d.set_frame(id, haiku_desk::geom::Rect::new(60, 60, 900, 420));
        d.settle();
        shot(&mut d, &dir, "campi_vuota");
        let c = d.head_view(id).into_iter().find(|v| v.1 == "Cerca").unwrap().0;
        d.click(c.cx(), c.cy());
        d.type_text("parola scelta");
        d.key(Key::Left, Mods { ctrl: true, shift: true, ..Mods::NONE });
        punta(&mut d, c.r() - c.h / 2, c.cy());
        shot(&mut d, &dir, "campi_titolo");
        d.show(Overlay::Launcher);
        d.type_text("cal");
        shot(&mut d, &dir, "campi_indice");
        d.key(Key::Esc, Mods::NONE);
        d.key(Key::Esc, Mods::NONE);
        d.open(AppKind::Settings, None);
        d.type_text("rete");
        shot(&mut d, &dir, "campi_impostazioni");
    }
    if want("indice") {
        // L'Indice aperto: pagina, cartellino, cartella, trascinamenti, ricerca, mentre sale, di sera.
        for (ora, coda) in [(12, ""), (21, "_sera")] {
            let mut d = new(ora);
            let docs = d.fs.docs;
            let oggi = d.fs.visto(docs).max(500_000);
            for (n, fa) in [("Presentazione.odp", 9000), ("Bilancio 2026.ods", 1500), ("Lista della spesa.txt", 70), ("Leggimi.txt", 10)] {
                if let Some(f) = d.fs.lookup(docs, n) {
                    let _ = (oggi, fa);
                    let ora = haiku_desk::fs::mins_of(d.time.day, d.time.month - 1, d.time.year, d.time.hour, d.time.min);
                    d.fs.touch_recent(f, ora.saturating_sub(fa));
                }
            }
            let id = d.open(AppKind::Files, Some(docs));
            d.set_frame(id, haiku_desk::geom::Rect::new(160, 80, 900, 560));
            d.open(AppKind::Terminal, None);
            d.settle();
            d.cfg.anim_ms = 260;
            d.event(Event::ModsDown(Mods::CMD));
            d.event(Event::ModsUp(Mods::NONE));
            d.tick(d.now + 60);
            snap(&mut d, &dir, &format!("indice_sale{coda}"));
            d.settle();
            shot(&mut d, &dir, &format!("indice{coda}"));
            let c = d.app_rect(AppKind::Music).unwrap();
            d.pointer(c.cx(), c.cy());
            d.tick(d.now + 900);
            shot(&mut d, &dir, &format!("indice_cartellino{coda}"));
            let c = d.app_rect(AppKind::Documents).unwrap();
            d.click(c.cx(), c.cy());
            shot(&mut d, &dir, &format!("indice_cartella{coda}"));
            d.key(Key::Esc, Mods::NONE);
            d.type_text("cal");
            shot(&mut d, &dir, &format!("indice_cerca{coda}"));
            d.key(Key::Esc, Mods::NONE);
            for (n, a, b, dx) in [("tra", AppKind::Camera, AppKind::Music, -44), ("sopra", AppKind::Mail, AppKind::Phone, 0)] {
                let (a, b) = (d.app_rect(a).unwrap(), d.app_rect(b).unwrap());
                d.event(Event::Motion(a.cx() - d.mx, a.cy() - d.my));
                d.event(Event::Button { left: true, right: false, middle: false });
                d.event(Event::Motion(b.cx() + dx - a.cx(), b.y + 30 - a.cy()));
                shot(&mut d, &dir, &format!("indice_{n}{coda}"));
                d.event(Event::Button { left: false, right: false, middle: false });
                shot(&mut d, &dir, &format!("indice_{n}_dopo{coda}"));
                if n == "sopra" {
                    d.key(Key::Enter, Mods::NONE);
                }
                d.key(Key::Char('z'), Mods { ctrl: true, ..Mods::NONE });
            }
            let a = d.app_rect(AppKind::Mail).unwrap();
            d.event(Event::Motion(a.cx() - d.mx, a.cy() - d.my));
            d.event(Event::Button { left: true, right: false, middle: false });
            d.event(Event::Motion(64 - a.cx(), d.h - 30 - a.cy()));
            shot(&mut d, &dir, &format!("indice_fissa{coda}"));
            d.key(Key::Esc, Mods::NONE);
            d.event(Event::Button { left: false, right: false, middle: false });
            let a = d.app_rect(AppKind::Mail).unwrap();
            d.event(Event::Motion(a.cx() - d.mx, a.cy() - d.my));
            d.event(Event::Button { left: false, right: true, middle: false });
            d.event(Event::Button { left: false, right: false, middle: false });
            shot(&mut d, &dir, &format!("indice_menu{coda}"));
            d.key(Key::Esc, Mods::NONE);
            d.show(Overlay::Launcher);
            shot(&mut d, &dir, &format!("indice_piccolo{coda}"));
        }
    }
    if want("pallino") {
        // Il pallino del titolo racconta il documento (da salvare, poi salvato).
        let mut d = new(12);
        let id = d.open(AppKind::Editor, None);
        d.set_frame(id, haiku_desk::geom::Rect::new(60, 60, 560, 300));
        d.settle();
        d.type_text("ciao");
        snap(&mut d, &dir, "pallino_da_salvare");
        d.settle();
        snap(&mut d, &dir, "pallino_dopo");
    }
    if want("regia") {
        // Chi presenta: le note sotto la diapositiva, la vista sua, e l'altro schermo.
        let mut d = new(10);
        let ctrl = Mods { ctrl: true, ..Mods::NONE };
        let id = d.open(AppKind::Scena, None);
        if d.w >= 840 {
            d.set_frame(id, haiku_desk::geom::Rect::new(d.w / 20, 52, d.w * 9 / 10, d.h - 135));
        }
        if d.h < 400 {
            d.menu_action(1320);
            d.key(Key::PgUp, Mods::NONE);
            d.key(Key::Tab, Mods::NONE);
        }
        let deck: [(&str, &[&str], &str); 4] = [
            ("L'archivio", &["Ottanta bobine, una città"], "Salutare, dire chi siamo e quanto dura: venti minuti."),
            ("Che cosa c'è dentro", &["Quaranta ore di pellicola", "Le voci di dodici persone", "Una mappa disegnata a mano"], "Dire delle ottanta bobine, mostrare la scatola.\nFar passare la foto di via Roma: è la stessa di adesso, senza le macchine.\nSe chiedono dei costi, rimandare alla fine."),
            ("Come lo salviamo", &["Pulire", "Leggere", "Mettere via"], "Tre passi soli. Contarli con le dita."),
            ("Grazie", &[], ""),
        ];
        for (k, (t, b, n)) in deck.iter().enumerate() {
            if k > 0 { d.key(Key::Char('m'), ctrl); }
            type_in(&mut d, t);
            for l in b.iter() {
                d.key(Key::Enter, Mods::NONE);
                type_in(&mut d, l);
            }
            d.settle();
            d.frame(&mut vec![0; (d.dw * d.dh) as usize], d.dw as usize);
            if b.is_empty() { d.key(Key::Tab, Mods::NONE); }
            d.key(Key::Tab, Mods::NONE);
            for (i, l) in n.split('\n').enumerate() {
                if i > 0 { d.key(Key::Enter, Mods::NONE); }
                type_in(&mut d, l);
            }
        }
        d.key(Key::PgUp, Mods::NONE);
        d.key(Key::PgUp, Mods::NONE);
        shot(&mut d, &dir, "regia1");
        d.key(Key::F(5), Mods { alt: true, ..Mods::NONE });
        d.settle();
        d.tick(d.now + 402_000);
        shot(&mut d, &dir, "regia2");
        d.key(Key::End, Mods::NONE);
        shot(&mut d, &dir, "regia3");
        d.key(Key::Esc, Mods::NONE);
        let (w, h) = (d.w, d.w * 9 / 16);
        d.set_altro(Some((w, h)));
        let mut px = vec![0; (w * h) as usize];
        d.key(Key::F(5), Mods { shift: true, ..Mods::NONE });
        d.settle();
        assert!(d.altro(&mut px) && !d.altro(&mut px));
        png::write(&format!("{dir}/regia4_{}x{}.png", d.dw, d.dh), w as usize, h as usize, &px);
    }
    if want("scena") {
        let mut d = new(10);
        let ctrl = Mods { ctrl: true, ..Mods::NONE };
        let id = d.open(AppKind::Scena, None);
        if d.w >= 840 {
            d.set_frame(id, haiku_desk::geom::Rect::new(d.w / 20, 52, d.w * 9 / 10, d.h - 135));
        }
        // Come in Impress: si scrive nel titolo, Invio va al testo, Ctrl+M aggiunge una diapositiva.
        let deck: [&[&str]; 4] = [
            &["HaikuOS", "Carta e luce, dal Game Boy Advance al PC"],
            &["Un sistema, cinque forme", "Scrivania, tablet e telefono", "Console col pad, terminale a caratteri", "Stessi nomi e stessi posti ovunque"],
            &["Le app, una per una", "File come Dolphin, Testo come Kate", "Documenti come Writer, Griglia come Calc", "Scena come Impress"],
            &["Grazie"],
        ];
        for (k, s) in deck.iter().enumerate() {
            if k > 0 { d.key(Key::Char('m'), ctrl); }
            for (i, l) in s.iter().enumerate() {
                if i > 0 { d.key(Key::Enter, Mods::NONE); }
                type_in(&mut d, l);
            }
        }
        d.key(Key::Esc, Mods::NONE);
        d.key(Key::Up, Mods::NONE);
        d.key(Key::Up, Mods::NONE);
        d.key(Key::Tab, Mods::NONE);
        d.key(Key::Tab, Mods::NONE);
        d.key(Key::End, ctrl);
        shot(&mut d, &dir, "scena");
        sample(&d, &dir, "Senza titolo.pptx", "Scena-demo.pptx");
        // La prima: la foto dalla finestra di File, poi forme e una casella di testo.
        d.key(Key::Esc, Mods::NONE);
        d.key(Key::Home, Mods::NONE);
        d.key(Key::Down, Mods::NONE);
        d.key(Key::Down, Mods::NONE);
        d.key(Key::Down, Mods::NONE);
        let voce = |d: &mut Desk, t: &str| {
            let r = d.head_view(id).into_iter().find(|r| r.1 == "Inserisci").expect("Inserisci nell'intestazione").0;
            d.click(r.cx(), r.cy());
            d.settle();
            let r = d.menu_view().into_iter().find(|r| r.1 == t).expect("voce di Inserisci").0;
            d.click(r.cx(), r.cy());
            d.settle();
        };
        for (t, frecce) in [("Ellisse", [-10, 4]), ("Freccia", [2, 4]), ("Angoli tondi", [9, 3])] {
            voce(&mut d, t);
            for _ in 0..i32::abs(frecce[0]) {
                d.key(if frecce[0] < 0 { Key::Left } else { Key::Right }, Mods { shift: true, ..Mods::NONE });
            }
            for _ in 0..frecce[1] {
                d.key(Key::Down, Mods { shift: true, ..Mods::NONE });
            }
        }
        d.key(Key::Enter, Mods::NONE);
        type_in(&mut d, "Da qui si parte");
        shot(&mut d, &dir, "scena_forme");
        d.key(Key::Esc, Mods::NONE);
        d.key(Key::Esc, Mods::NONE);
        voce(&mut d, "Immagine…");
        shot(&mut d, &dir, "scena_scegli");
        d.click(620, 320);
        d.settle();
        d.click(925, 229);
        d.settle();
        shot(&mut d, &dir, "scena_immagine");
        d.key(Key::Esc, Mods::NONE);
        d.key(Key::Home, Mods::NONE);
        d.key(Key::Down, Mods::NONE);
        d.key(Key::Down, Mods::NONE);
        voce(&mut d, "Grafico a colonne");
        for _ in 0..3 {
            d.key(Key::Down, Mods { shift: true, ..Mods::NONE });
        }
        shot(&mut d, &dir, "scena_grafico");
        d.key(Key::Enter, Mods::NONE);
        shot(&mut d, &dir, "scena_grafico_dati");
        d.key(Key::Esc, Mods::NONE);
        d.key(Key::Esc, Mods::NONE);
        d.key(Key::Home, Mods::NONE);
        d.key(Key::Down, Mods::NONE);
        voce(&mut d, "Tabella");
        for (k, c) in ["Forma", "Schermo", "Quando", "Scrivania", "1280 × 800", "oggi", "Telefono", "360 × 780", "oggi"].into_iter().enumerate() {
            if k > 0 { d.key(Key::Tab, Mods::NONE); }
            type_in(&mut d, c);
        }
        d.key(Key::Esc, Mods::NONE);
        for _ in 0..4 {
            d.key(Key::Down, Mods { shift: true, ..Mods::NONE });
        }
        d.key(Key::Char('b'), ctrl);
        d.key(Key::Esc, Mods::NONE);
        // Nel titolo: corsivo e più grande.
        d.key(Key::Tab, Mods::NONE);
        d.key(Key::Char('i'), ctrl);
        d.key(Key::Char('+'), ctrl);
        d.key(Key::Esc, Mods::NONE);
        shot(&mut d, &dir, "scena_tabella");
        d.key(Key::Char('s'), ctrl);
        d.settle();
        sample(&d, &dir, "Senza titolo.pptx", "Scena-oggetti.pptx");
        // PDF con le note (1346), poi senza (1317): si disegnano al giro dopo.
        for (id, nome, out) in [(1346, "Senza titolo.pdf", "Scena-note.pdf"), (1317, "Senza titolo 2.pdf", "Scena.pdf")] {
            d.menu_action(id);
            shot(&mut d, &dir, "scena_pdf");
            sample(&d, &dir, nome, out);
        }
        d.key(Key::Esc, Mods::NONE);
        let r = d.head_view(id).into_iter().find(|r| r.1 == "Inserisci").unwrap().0;
        d.right(r.cx() - 500, r.cy() + 150);
        // Sullo stretto non ci sono miniature: l'Ordine sta nel menu Vista.
        match d.menu_view().into_iter().find(|r| r.1 == "Ordine diapositive") {
            Some(r) => d.click(r.0.cx(), r.0.cy()),
            None => d.key(Key::Esc, Mods::NONE),
        }
        shot(&mut d, &dir, "scena_ordine");
        d.key(Key::Home, Mods::NONE);
        d.key(Key::Enter, Mods::NONE);
        d.key(Key::F(5), Mods::NONE);
        shot(&mut d, &dir, "scena_presenta");
        d.key(Key::Right, Mods::NONE);
        shot(&mut d, &dir, "scena_presenta2");
    }
    if want("banco") {
        // Banco di prova (Ivan 21/12/2026: «tre o quattro tipologie di app per renderci conto
        // dell'impatto delle scelte»): File, Carta, Officina e Musica, larghe e strette; col tocco
        // la forma del telefono. `design/banco/fai.sh` le mette in una tavola: giorno, sera, stretta, telefono.
        use haiku_desk::app::App;
        use haiku_desk::geom::Rect;
        let touch = std::env::var("HAIKU_TOUCH").is_ok();
        // Le celle si riempiono al disegno: prima dei tasti un fotogramma.
        let draw = |d: &mut Desk| {
            d.settle();
            d.frame(&mut vec![0u32; (d.dw * d.dh) as usize], d.dw as usize);
        };
        for app in ["file", "carta", "officina", "musica", "posta", "messaggi", "telefono", "testo"] {
            let mut d = new(12);
            let id = match app {
                "file" => {
                    let (id, pics) = (d.open(AppKind::Files, None), d.fs.pictures);
                    let f = files_of(&mut d, id);
                    f.go(pics);
                    f.set_view(View::Icons);
                    f.info = true;
                    draw(&mut d);
                    d.key(Key::Right, Mods::NONE);
                    d.key(Key::Right, Mods::NONE);
                    id
                }
                "carta" => {
                    let text = hdoc(&[
                        ("Napoli a passo ridotto", 1),
                        ("Dossier di documentario", 2),
                        ("~Un archivio in movimento.~", 0),
                        ("Il progetto attraversa le immagini e le voci del *Fondo Salvatore Confessore*, a partire dai materiali di Camerafilm.", 3 << 2),
                        ("L’archivio", 2),
                        ("• Pellicole 8 e Super 8", 0),
                        ("• Interviste ai cineamatori", 0),
                    ]);
                    let size = text.len() as u64;
                    let f = d.fs.add(d.fs.docs, "Napoli a passo ridotto.hdoc", haiku_desk::fs::Kind::Rich(text), size, 0);
                    d.open(AppKind::Documents, Some(f))
                }
                "officina" => {
                    let id = d.open(AppKind::Officina, None);
                    d.settle();
                    let c = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut haiku_desk::apps::gestionale::Gestionale) };
                    (c.c.base, c.c.today, c.c.screen) = (Default::default(), "2026-12-21".into(), None);
                    c.c.base.add_table("Note");
                    for (k, s) in [(30, "Nuova fattura"), (40, "Cliente"), (42, "Data"), (43, "Pagata"), (47, "Righe: Descrizione, Quantità, Prezzo"), (46, "Totale")] {
                        c.c.menu(k);
                        for ch in s.chars() {
                            c.c.key(ch as u32);
                        }
                        c.c.key(13);
                    }
                    id
                }
                "posta" => {
                    let id = d.open(AppKind::Mail, None);
                    draw(&mut d);
                    for k in [Key::Down, Key::Down, Key::Down, Key::Enter] {
                        d.key(k, Mods::NONE);
                    }
                    id
                }
                "messaggi" => {
                    messaggi_di_prova();
                    let id = d.open(AppKind::Messages, None);
                    draw(&mut d);
                    d.key(Key::Down, Mods::NONE);
                    d.key(Key::Enter, Mods::NONE);
                    id
                }
                "telefono" => d.open(AppKind::Phone, None),
                "testo" => {
                    let pro = d.fs.lookup(d.fs.docs, "Progetti").unwrap();
                    let main = d.fs.lookup(pro, "main.rs");
                    d.open(AppKind::Editor, main)
                }
                _ => {
                    let id = d.open(AppKind::Music, None);
                    draw(&mut d);
                    for k in [Key::Right, Key::Right, Key::Enter, Key::Char(' ')] {
                        d.key(k, Mods::NONE);
                    }
                    d.tick(40000);
                    id
                }
            };
            if !touch {
                d.set_frame(id, Rect::new(40, 48, d.w - 80, d.h - 125));
            }
            shot(&mut d, &dir, &format!("banco_{app}"));
            if touch && app == "musica" {
                // Toccando il brano in fondo sale il riproduttore intero.
                let f = d.frame_of(id).unwrap();
                d.click(f.x + 60, f.b() - 32);
                shot(&mut d, &dir, "banco_musica_sale");
                d.tick(d.now + 400);
                shot(&mut d, &dir, "banco_musica_intero");
            }
            if !touch {
                d.set_frame(id, Rect::new(40, 48, 500, d.h - 125));
                shot(&mut d, &dir, &format!("banco_{app}_stretta"));
            }
        }
    }
    if want("passaggio") {
        // I controlli del sistema sotto il puntatore: li accende il sistema, le app non lo sanno.
        use haiku_desk::input::Event;
        let mut d = new(12);
        let trash = d.fs.trash;
        let id = d.open(AppKind::Files, None);
        d.set_frame(id, haiku_desk::geom::Rect::new(60, 60, 900, 520));
        files_of(&mut d, id).go(trash);
        d.settle();
        shot(&mut d, &dir, "passaggio_riposo");
        // «Svuota il Cestino»: largo quanto la sua scritta.
        let b = (100..200).find_map(|w| d.zona_calda(id, w)).unwrap();
        d.pointer(b.cx(), b.cy());
        shot(&mut d, &dir, "passaggio_sopra");
        d.event(Event::Button { left: true, right: false, middle: false });
        snap(&mut d, &dir, "passaggio_premuto");
    }
    if want("foglio") {
        // Tavola 16 del manuale (il foglio): File che si stringe da 1200 a 500 punti, F9 sopra il
        // contenuto, Cerca aperta sopra gli strumenti saliti, foglio dietro, tutto schermo.
        use haiku_desk::geom::Rect;
        let mut d = new(12);
        // Scrivania sgombra: nei ritagli c'è solo il foglio.
        for c in d.fs.children(d.fs.desktop) {
            d.fs.remove(c);
        }
        let (id, pics) = (d.open(AppKind::Files, None), d.fs.pictures);
        let f = files_of(&mut d, id);
        f.go(pics);
        f.set_view(View::Icons);
        f.info = true;
        d.settle();
        d.frame(&mut vec![0u32; (d.dw * d.dh) as usize], d.dw as usize);
        d.key(Key::Right, Mods::NONE);
        d.key(Key::Right, Mods::NONE);
        // A 60 dal bordo, lontano dalle icone della scrivania; il puntatore fuori dal foglio.
        d.pointer(d.w - 5, d.h / 2);
        // A 700 l'ispettore acceso non ci sta a fianco e sta sopra il contenuto; a 500 è spento.
        for w in [1200, 900, 700, 500] {
            if w == 500 {
                files_of(&mut d, id).info = false;
            }
            d.set_frame(id, Rect::new(60, 48, w, d.h - 125));
            shot(&mut d, &dir, &format!("foglio_{w}"));
        }
        d.key(Key::F(9), Mods::NONE);
        shot(&mut d, &dir, "foglio_500_f9");
        d.key(Key::Esc, Mods::NONE);
        files_of(&mut d, id).info = true;
        d.set_frame(id, Rect::new(60, 48, 1200, d.h - 125));
        d.key(Key::Char('f'), Mods { ctrl: true, ..Mods::NONE });
        type_in(&mut d, "dune");
        shot(&mut d, &dir, "foglio_cerca");
        d.key(Key::Esc, Mods::NONE);
        d.toggle_full(id);
        shot(&mut d, &dir, "foglio_pieno");
        d.pointer(d.w * 3 / 4, 2);
        shot(&mut d, &dir, "foglio_pieno_su");
        d.pointer(d.w - 5, d.h / 2);
        d.toggle_full(id);
        let t = d.open(AppKind::Editor, None);
        d.set_frame(t, Rect::new(520, 300, 640, 360));
        shot(&mut d, &dir, "foglio_dietro");
    }
    if want("carta") {
        use haiku_desk::geom::Rect;
        let mut d = new(10);
        let docs = d.fs.docs;
        let text = hdoc(&[
            ("Napoli a passo ridotto", 1),
            ("Dossier di documentario", 2),
            ("~Un archivio in movimento.~", 0),
            ("Il progetto attraversa le immagini e le voci del *Fondo Salvatore Confessore*, a partire dai materiali di Camerafilm.", 3 << 2),
            ("L’archivio", 2),
            ("Pellicole e testimonianze da mettere in dialogo con le riprese contemporanee.", 3 << 2),
            ("• Pellicole 8 e Super 8", 0),
            ("• Interviste ai cineamatori", 0),
            ("Il racconto", 2),
            ("1. Il porto", 0),
            ("2. I quartieri", 0),
        ]);
        let size = text.len() as u64;
        let f = d.fs.add(docs, "Napoli a passo ridotto.hdoc", haiku_desk::fs::Kind::Rich(text), size, 0);
        let id = d.open(AppKind::Documents, Some(f));
        d.set_frame(id, Rect::new((d.w / 20).max(5), 48, d.w * 9 / 10, (d.h - 125).max(260)));
        shot(&mut d, &dir, "carta");
    }
    if want("documenti") {
        // Documenti come Writer: pagine A4, stili, parole in grassetto e corsivo, elenchi,
        // struttura dei titoli (F5), cerca e sostituisci; poi lo stesso foglio nel terminale.
        let mut d = new(10);
        let docs = d.fs.docs;
        let body = hdoc(&[
            ("Relazione di prova", 1),
            ("Un paragrafo con una parola in *grassetto*, una in ~corsivo~ e una _sottolineata_, abbastanza lungo da andare a capo e mostrare la giustificazione.", 3 << 2),
            ("Che cosa c’è", 2),
            ("• Stili di paragrafo e titoli", 0),
            ("• Elenchi puntati e numerati", 0),
            ("• Pagine A4 con lo zoom, o testo che scorre", 0),
            ("Riga centrata", 1 << 2),
            ("Prossimi passi", 2),
            ("1. Rileggere", 0),
            ("2. Esportare in Word o ODT", 0),
        ]);
        let f = d.fs.add(docs, "Relazione.hdoc", haiku_desk::fs::Kind::Rich(body), 200, 0);
        d.open(AppKind::Documents, Some(f));
        d.settle();
        let ctrl = Mods { ctrl: true, ..Mods::NONE };
        d.key(Key::Down, Mods::NONE);
        for _ in 0..6 {
            d.key(Key::Right, ctrl);
        }
        d.key(Key::Right, Mods::NONE);
        d.key(Key::Right, Mods { shift: true, ..ctrl });
        shot(&mut d, &dir, "desk_documenti");
        d.key(Key::F(5), Mods::NONE);
        shot(&mut d, &dir, "desk_documenti_struttura");
        d.key(Key::F(5), Mods::NONE);
        d.key(Key::Char('h'), ctrl);
        type_in(&mut d, "paragrafo");
        d.key(Key::Tab, Mods::NONE);
        type_in(&mut d, "capoverso");
        shot(&mut d, &dir, "desk_documenti_sostituisci");
        d.key(Key::Esc, Mods::NONE);
        d.set_inputs(haiku_desk::config::Ingressi { tocco: false, pad: false, puntatore: false, celle: true, tasti: false });
        cells(&mut d, &dir, "terminale_documenti");
    }
    if want("siti") {
        // Siti veri via curl: `HAIKU_SITES="pypi.org crates.io …" preview 1280 800 DIR siti`.
        haiku_desk::apps::web::set_net(curl_net);
        let mut d = new(10);
        let ctrl = Mods { ctrl: true, ..Mods::NONE };
        let mut scratch = vec![0u32; (d.dw * d.dh) as usize];
        let list = std::env::var("HAIKU_SITES").unwrap_or_default();
        let mut first = true;
        for u in list.split_whitespace() {
            if first {
                d.open(AppKind::Browser, None);
                first = false;
            }
            d.settle();
            d.key(Key::Char('l'), ctrl);
            type_in(&mut d, u);
            let t0 = std::time::Instant::now();
            d.key(Key::Enter, Mods::NONE);
            for k in 0..200 {
                d.settle();
                d.frame(&mut scratch, d.dw as usize);
                let id = d.window_ids()[d.top_index().unwrap()];
                let w = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::web::Web) };
                if k > 2 && !w.b.busy() {
                    break;
                }
            }
            eprintln!("{u}: {} ms", t0.elapsed().as_millis());
            let name: String = u.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
            shot(&mut d, &dir, &format!("sito_{name}"));
        }
    }
    if want("browser") {
        use haiku_desk::geom::Rect;
        haiku_desk::apps::web::set_net(fake_net);
        let mut d = new(10);
        let ctrl = Mods { ctrl: true, ..Mods::NONE };
        // Segnalibri e visite di qualche giorno, come li scrive il Browser nel promemoria.
        let m = |day: u32, h: u32| haiku_desk::fs::mins_of(day, if day > 1 { 10 } else { 11 }, 2026, h, 12);
        d.memo = format!(
            "web* {} 0 https://carta.haikuos.org/ Carta e luce, il diario di HaikuOS\nweb* {} 0 https://it.wikipedia.org/wiki/Game_Boy_Advance Game Boy Advance - Wikipedia\n\
             web~ {} 2 https://www.openstreetmap.org/ OpenStreetMap\nweb~ {} 3 https://docs.kde.org/ KDE Documentation\nweb~ {} 3 https://apps.gnome.org/Epiphany/ Web - Apps for GNOME\n\
             web~ {} 4 https://www.rust-lang.org/ Rust Programming Language\nweb~ {} 5 https://it.wikipedia.org/wiki/Game_Boy_Advance Game Boy Advance - Wikipedia\nweb~ {} 1 https://duckduckgo.com/ DuckDuckGo\n",
            m(28, 18), m(30, 9), m(28, 21), m(29, 11), m(30, 16), m(30, 22), m(1, 9), m(1, 10)
        );
        let id = d.open(AppKind::Browser, None);
        if d.w >= 840 {
            d.set_frame(id, Rect::new(d.w / 20, 52, d.w * 9 / 10, d.h - 135));
        }
        shot(&mut d, &dir, "browser");
        type_in(&mut d, "carta");
        shot(&mut d, &dir, "browser_suggerimenti");
        // Invio sul suggerimento: si disegna l'attesa, poi la pagina arriva dalla rete finta.
        d.key(Key::Down, Mods::NONE);
        d.key(Key::Enter, Mods::NONE);
        d.settle();
        let mut scratch = vec![0u32; d.dw as usize * d.dh as usize];
        d.frame(&mut scratch, d.dw as usize);
        shot(&mut d, &dir, "browser_pagina");
        {
            // Foglio Protezione: un clic sul lucchetto.
            let f = d.frame_of(id).unwrap();
            // Il lucchetto è all'inizio dell'indirizzo, nell'intestazione dopo la linguetta e ‹ › ↻.
            let z = d.zone_of(id).filter(|z| z.w > 0).unwrap_or(Rect::new(f.x, f.y, f.w, 48));
            let b = if z.h <= 40 { z.h } else { (z.h - 12).clamp(26, 36) };
            d.click(z.x + 16, z.y + z.h / 2);
            shot(&mut d, &dir, "browser_protezione");
            d.key(Key::Esc, Mods::NONE);
        }
        let f = d.frame_of(id).unwrap();
        d.right(f.x + f.w * 2 / 3, f.y + f.h * 2 / 3);
        shot(&mut d, &dir, "browser_menu");
        d.key(Key::Esc, Mods::NONE);
        d.key(Key::Char('f'), ctrl);
        type_in(&mut d, "luce");
        d.key(Key::Enter, Mods::NONE);
        shot(&mut d, &dir, "browser_trova");
        d.key(Key::Esc, Mods::NONE);
        d.key(Key::Char('h'), ctrl);
        shot(&mut d, &dir, "browser_cronologia");
        // Più schede nello stesso foglio: Ctrl+T e un indirizzo, tre volte.
        d.key(Key::Left, Mods { alt: true, ..Mods::NONE });
        for u in ["it.wikipedia.org", "www.rust-lang.org", "www.openstreetmap.org"] {
            d.key(Key::Char('t'), ctrl);
            d.settle();
            type_in(&mut d, u);
            d.key(Key::Enter, Mods::NONE);
            d.settle();
            d.frame(&mut scratch, d.dw as usize);
            d.settle();
        }
        shot(&mut d, &dir, "browser_schede");
        d.key(Key::Char('b'), ctrl);
        shot(&mut d, &dir, "browser_pannello");
        d.key(Key::Char('b'), ctrl);
        for u in ["carta.haikuos.org", "it.wikipedia.org", "www.rust-lang.org", "www.openstreetmap.org"] {
            d.key(Key::Char('t'), ctrl);
            d.settle();
            type_in(&mut d, u);
            d.key(Key::Enter, Mods::NONE);
            d.settle();
            d.frame(&mut scratch, d.dw as usize);
            d.settle();
        }
        shot(&mut d, &dir, "browser_tante");
        // Rotella in giù sulla pagina: l'intestazione si ritira a striscia (un clic la riapre).
        let f = d.frame_of(id).unwrap_or_default();
        let _ = f;
        d.event(haiku_desk::input::Event::Wheel(-2));
        shot(&mut d, &dir, "browser_striscia");
        // Un file al posto della pagina: va in Download e il pannello si apre su Scaricati.
        d.key(Key::Char('l'), ctrl);
        type_in(&mut d, "scarica.haikuos.org");
        d.key(Key::Enter, Mods::NONE);
        for _ in 0..3 {
            d.settle();
            d.frame(&mut scratch, d.dw as usize);
        }
        shot(&mut d, &dir, "browser_scaricati");
        // Menu a tendina di un modulo: un clic sul select apre le opzioni sotto il campo.
        d.key(Key::Char('b'), ctrl);
        d.key(Key::Char('l'), ctrl);
        type_in(&mut d, "modulo.haikuos.org");
        d.key(Key::Enter, Mods::NONE);
        for _ in 0..3 {
            d.settle();
            d.frame(&mut scratch, d.dw as usize);
        }
        let f = d.frame_of(id).unwrap_or_default();
        d.click(f.x + 40, f.y + 58);
        shot(&mut d, &dir, "browser_tendina");
        d.key(Key::Esc, Mods::NONE);
        d.key(Key::Char('l'), ctrl);
        type_in(&mut d, "carica.haikuos.org");
        d.key(Key::Enter, Mods::NONE);
        for _ in 0..3 {
            d.settle();
            d.frame(&mut scratch, d.dw as usize);
        }
        d.click(f.x + 40, f.y + 58);
        shot(&mut d, &dir, "browser_file");
    }
    if want("contatti_app") {
        // Contatti con gruppi e doppioni nella forma dello schermo: `HAIKU_TOUCH=1 preview 384 640 DIR contatti_app`
        // (telefono), `… 960 600` (tablet), `… 1280 800` (scrivania), `… 240 320` (a tasti).
        use haiku_contatti::Contact;
        let mut d = new(13);
        if d.w < 300 {
            d.set_inputs(haiku_desk::config::Ingressi { tocco: false, pad: false, puntatore: false, celle: false, tasti: true });
        }
        d.set_time(Time { year: 2026, month: 12, day: 19, hour: 13, min: 27, sec: 0 });
        let f = d.fs.lookup(d.fs.downloads, "Amici.vcf");
        let id = d.open(AppKind::Contacts, f);
        d.settle();
        let k = |d: &mut Desk| unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::contacts::Contacts) };
        let c = |d: &mut Desk| &mut k(d).c;
        for (i, g) in [(1, "Lavoro"), (3, "Famiglia"), (5, "Amici"), (6, "Famiglia")] {
            let mut p = c(&mut d).book.get(i).unwrap().clone();
            p.groups = vec![g.into()];
            c(&mut d).book.put(p).unwrap();
        }
        let tel = c(&mut d).book.get(1).unwrap().phones[0].clone();
        c(&mut d).book.put(Contact { name: "A. Rossi".into(), phones: vec![tel, "025550142".into()], emails: vec!["a.rossi@esempio.it".into()], groups: vec!["Lavoro".into()], ..Contact::default() }).unwrap();
        c(&mut d).refresh();
        k(&mut d).sync();
        shot(&mut d, &dir, "contatti_elenco");
        c(&mut d).sel = Some(3);
        c(&mut d).page = true;
        k(&mut d).sync();
        shot(&mut d, &dir, "contatti_scheda");
        c(&mut d).menu(2);
        k(&mut d).sync();
        shot(&mut d, &dir, "contatti_modifica");
        c(&mut d).menu(31);
        k(&mut d).sync();
        // Chiama dalla scheda: il Telefono si apre e compone.
        d.key(Key::Enter, Mods { ctrl: true, ..Mods::NONE });
        d.settle();
        shot(&mut d, &dir, "contatti_chiama");
        c(&mut d).page = false;
        c(&mut d).menu(13);
        k(&mut d).sync();
        shot(&mut d, &dir, "contatti_doppioni");
        c(&mut d).dup = false;
        c(&mut d).group = Some("Famiglia".into());
        c(&mut d).refresh();
        k(&mut d).sync();
        shot(&mut d, &dir, "contatti_gruppo");
    }
    if want("contatti") {
        // Gli amici di Scaricati aperti con Contatti (come «Apri con» da File).
        let mut d = new(10);
        let f = d.fs.lookup(d.fs.downloads, "Amici.vcf");
        d.open(AppKind::Contacts, f);
        shot(&mut d, &dir, "contatti");
        // Si scrive e si cerca: nome, azienda, email o numero.
        type_in(&mut d, "co");
        shot(&mut d, &dir, "contatti_cerca");
        d.key(Key::Esc, Mods::NONE);
        // Invio: sullo stretto la scheda, poi il modulo; sul largo subito il modulo.
        d.key(Key::Enter, Mods::NONE);
        if d.w < 840 {
            shot(&mut d, &dir, "contatti_scheda");
            d.key(Key::Enter, Mods::NONE);
        }
        shot(&mut d, &dir, "contatti_modifica");
    }
    if want("fotocamera") {
        use haiku_desk::app::App;
        let mut d = new(10);
        let id = d.open(AppKind::Camera, None);
        d.settle();
        let c = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut haiku_desk::apps::camera::Camera) };
        shot(&mut d, &dir, "fotocamera");
        // Video, Pro: Ripresa, Big 6 con l'otturatore aperto, Fn, MENU.
        for (k, n) in [(9u32, ""), (0x70, "fotocamera_pro"), (0x62, "fotocamera_big6"), (0x66, "fotocamera_fn"), (0x6D, "fotocamera_menu")] {
            c.c.key(k);
            if !n.is_empty() {
                shot(&mut d, &dir, n);
            }
        }
        for k in [haiku_fotocamera::K_DOWN, 13, 13] {
            c.c.key(k);
        }
        shot(&mut d, &dir, "fotocamera_codec");
    }
    if want("browser_password") {
        // Password nel Browser: sulla pagina di accesso di un sito salvato la riga per copiare;
        // su un sito che lo imita l'avviso corallo e niente da copiare.
        use haiku_desk::app::App;
        use haiku_password::vault::{Field, Item, Kind};
        haiku_desk::apps::web::set_net(fake_net);
        haiku_desk::password_dati::set_key([5; 32]);
        let it = Item { kind: Kind::Login, id: [1; 16], when: 1, fields: vec![(Field::Site, "poste.it".into()), (Field::User, "ivan".into()), (Field::Secret, "kpqrwz-mta7hc".into()), (Field::Totp, "otpauth://totp/Poste?secret=JBSWY3DPEHPK3PXP".into())] };
        haiku_desk::password_dati::save(&[it], &mut |b: &mut [u8]| b.fill(9));
        let mut d = new(10);
        let id = d.open(AppKind::Browser, None);
        d.settle();
        let w = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut haiku_desk::apps::web::Web) };
        w.go("https://accesso.poste.it/");
        d.settle();
        shot(&mut d, &dir, "browser_password");
        w.go("https://p0ste.it/");
        d.settle();
        shot(&mut d, &dir, "browser_password_finto");
    }
    if want("diapason") || want("diapason_accordi") || want("diapason_musicisti") || want("diapason_suono") || want("diapason_semplice") || want("diapason_canta") || want("diapason_condividi") {
        // Diapason (docs/diapason.md): il brano «Vento di mare» che suona, con una scheda finta che
        // va avanti da sé; un pezzo in mano, le forbici, la pagina «Comincia da».
        use haiku_desk::suono::Cosa;
        struct Scheda(u32, Option<()>, Option<Box<dyn haiku_desk::suono::Fonte>>, u64);
        // Chi suona dal vivo va avanti insieme al brano.
        std::thread_local!(static VIVA: std::cell::RefCell<Option<Box<dyn haudio::engine::Play>>> = const { std::cell::RefCell::new(None) });
        // Chi canta nel microfono: frasi di due battute, a sillabe, a tempo col brano.
        std::thread_local!(static ORA: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });
        struct Cantante(u64, u64);
        impl haiku_desk::suono::Voce for Cantante {
            fn posto(&self) -> usize {
                0
            }
            fn scrivi(&mut self, _: &[i32]) {}
            fn ms(&mut self) -> u32 {
                0
            }
            fn vai(&mut self, _: u32) {}
            fn suona(&mut self, _: bool) {}
            fn vuota(&self) -> bool {
                false
            }
            fn raccogli(&mut self, q31: &mut Vec<i32>) -> Option<(u64, u32)> {
                let ora = ORA.get() as u64 * 48;
                self.0 = self.0.min(ora);
                q31.extend((self.0..ora).flat_map(|f| {
                    let t = f as f32 / 48000.0;
                    let (frase, s) = ((t / 5.1) as u32, t * 3.1);
                    let caso = |n: u32| (n.wrapping_mul(2654435761) >> 20) as f32 / 4096.0;
                    let (n, dentro) = (s as u32, s.fract());
                    let canta = t % 5.1 < 3.2 + 1.6 * caso(frase) && caso(n + 7) > 0.12;
                    let onda = (dentro * 9.0).min(1.0) * (1.0 - dentro).powf(0.6) * (0.25 + 0.6 * caso(n)) * (1.0 + 0.15 * (t * 34.0).sin());
                    let x = if canta { onda * (t * 1382.0 * (1.0 + 0.1 * caso(n + 3))).sin() * 0.6 } else { 0.0 } + (caso(f as u32) - 0.5) * 0.002;
                    [(x * 2147483000.0) as i32; 2]
                }));
                self.1 += ora - self.0;
                self.0 = ora;
                Some((self.1, 4000))
            }
        }
        impl haiku_desk::suono::Voce for Scheda {
            fn nota(&mut self, m: haudio::midi::Msg) {
                VIVA.with_borrow_mut(|d| d.iter_mut().for_each(|d| d.midi(m)));
            }
            fn ritardo(&mut self) -> Option<u32> {
                Some(5800)
            }
            fn posto(&self) -> usize {
                48000
            }
            fn scrivi(&mut self, _: &[i32]) {}
            fn ms(&mut self) -> u32 {
                self.0
            }
            fn vai(&mut self, ms: u32) {
                (self.0, self.3) = (ms, ms as u64 * 48);
                ORA.set(ms);
            }
            fn suona(&mut self, si: bool) {
                self.0 += si as u32 * 40;
                if self.1.is_some() {
                    ORA.set(self.0);
                }
                // Calcola come farebbe il sistema, 40 millesimi avanti: così gli strumenti si muovono.
                let mut q = [0; 512];
                while let Some(f) = self.2.as_mut().filter(|_| si && self.3 < (self.0 as u64 + 40) * 48) {
                    f.riempi(&mut q);
                    self.3 += 256;
                }
                if si && self.1.is_some() {
                    VIVA.with_borrow_mut(|d| d.iter_mut().for_each(|d| (0..80).for_each(|_| _ = d.play(&mut [0; 48], 2))));
                }
            }
            fn vuota(&self) -> bool {
                false
            }
        }
        haiku_desk::suono::set_apri(|c| Some(Box::new(match c {
            Cosa::Ascolta(_) => return Some(Box::new(Cantante(0, 0))),
            Cosa::Viva(_, d, _) => {
                VIVA.set(Some(d));
                Scheda(0, None, None, 0)
            }
            Cosa::Fonte(_, _, f) => Scheda(0, Some(()), Some(f), 0),
            _ => Scheda(0, None, None, 0),
        })));
        // Con `STRUMENTI=strumenti.tar` gli strumenti registrati sono già sul disco, se no si offrono.
        use haiku_desk::apps::diapason::suoni::{set_disco, Disco};
        fn tar() -> Option<std::fs::File> {
            std::fs::File::open(std::env::var("STRUMENTI").ok()?).ok()
        }
        static DISCO: Disco = Disco {
            lungo: || Some(tar().map_or(0, |f| f.metadata().unwrap().len())),
            leggi: |at, n| {
                let mut b = vec![0; n];
                std::os::unix::fs::FileExt::read_exact_at(&tar()?, &mut b, at).ok()?;
                Some(b)
            },
            scrivi: |_, _| false,
        };
        set_disco(&DISCO);
        // Le registrazioni restano nella memoria di questo programma.
        use haiku_desk::apps::diapason::nastri::{set_casa, Casa};
        set_casa(&Casa { lungo: |_| None, leggi: |_, _, _| None, scrivi: |_, _, _, _| true, libera: || 1 << 30 });
        if want("diapason_accordi") {
            // Gli accordi: il pannello mentre il ritornello suona, poi La minore provato al posto di Do.
            let mut d = new(21);
            let id = d.open(AppKind::Diapason, None);
            d.settle();
            d.app_of(id).unwrap().modello(1, 0);
            d.zoom(id);
            d.settle();
            d.key(Key::Char('a'), Mods::NONE);
            shot(&mut d, &dir, "diapason_accordi");
            let f = d.frame_of(id).unwrap();
            let bar = |b: i32| f.x + 232 + (f.w - 232 - 237) * b / 42;
            d.click(bar(13) + 14, f.y + 44 + 32 + 48);
            d.key(Key::Char(' '), Mods::NONE);
            for _ in 0..120 {
                d.settle();
            }
            shot(&mut d, &dir, "diapason_accordi");
            d.key(Key::Char(' '), Mods::NONE);
            shot(&mut d, &dir, "diapason_accordi");
            d.click(bar(16) + 8, f.y + 44 + 32 + 26);
            shot(&mut d, &dir, "diapason_accordi_prova");
            let (cx, cy) = (f.r() - 237 - 166, f.b() - 154);
            d.click(cx - 42, cy - 73);
            shot(&mut d, &dir, "diapason_accordi_prova");
        }
        if want("diapason_suono") {
            // Lo strumento da suonare: fermo sull'accordo, poi mentre il brano va.
            let mut d = new(21);
            let id = d.open(AppKind::Diapason, None);
            d.settle();
            d.app_of(id).unwrap().modello(1, 0);
            d.zoom(id);
            d.settle();
            d.key(Key::Char('u'), Mods::NONE);
            for (t, nome) in ["batteria", "percussioni", "basso", "chitarra", "chitarra2", "pianoforte", "archi"].into_iter().enumerate() {
                if t > 0 {
                    d.key(Key::Down, Mods::NONE);
                }
                if matches!(t, 1 | 4) {
                    continue;
                }
                shot(&mut d, &dir, &format!("diapason_suono_{nome}"));
                if t == 3 {
                    d.key(Key::Char(' '), Mods::NONE);
                    for _ in 0..90 {
                        d.settle();
                    }
                    shot(&mut d, &dir, "diapason_suono_chitarra_suona");
                    d.key(Key::Char(' '), Mods::NONE);
                }
            }
        }
        if want("diapason_semplice") {
            // Semplice: lo strumento, le note della scala, i giri pronti, chi suona, i passi, mixare.
            let mut d = new(21);
            let id = d.open(AppKind::Diapason, None);
            d.settle();
            d.app_of(id).unwrap().modello(1, 0);
            d.cfg.dia_facile = true;
            d.zoom(id);
            d.settle();
            d.key(Key::Char('n'), Mods::NONE);
            shot(&mut d, &dir, "diapason_semplice_passi");
            for (giu, tasto, nome) in [(3, 'u', "crea"), (3, 'n', "note"), (0, 'a', "accordi"), (0, 'p', "archi")] {
                for _ in 0..giu {
                    d.key(Key::Down, Mods::NONE);
                }
                d.key(Key::Char(tasto), Mods::NONE);
                shot(&mut d, &dir, &format!("diapason_semplice_{nome}"));
            }
            d.key(Key::Up, Mods::NONE);
            shot(&mut d, &dir, "diapason_semplice_musicista");
            d.key(Key::Char('x'), Mods::NONE);
            for _ in 0..1200 {
                d.settle();
            }
            shot(&mut d, &dir, "diapason_semplice_mixa");
            // Un carattere: il secondo della colonna a destra.
            let f = d.frame_of(id).unwrap();
            d.click(f.r() - 140, f.y + 150);
            for _ in 0..1200 {
                d.settle();
            }
            d.key(Key::Char(' '), Mods::NONE);
            for _ in 0..500 {
                d.settle();
            }
            shot(&mut d, &dir, "diapason_semplice_caldo");
        }
        if want("diapason_canta") {
            // Registra a finestra intera: una voce nuova sulla strofa, due prove, i colori, la terza che nasce.
            let mut d = new(21);
            let id = d.open(AppKind::Diapason, None);
            d.settle();
            d.app_of(id).unwrap().modello(1, 0);
            d.cfg.dia_facile = true;
            d.zoom(id);
            d.settle();
            d.menu_action(4747);
            d.menu_action(4240 + 8);
            for _ in 0..1200 {
                d.settle();
            }
            shot(&mut d, &dir, "diapason_canta_vuota");
            let f = d.frame_of(id).unwrap();
            let passi = |d: &mut Desk, n: u32| (0..n).for_each(|_| {
                let t = d.now + 1;
                d.tick(t);
            });
            // La seconda sezione, che gira, e il testo incollato.
            d.click(f.x + 150 + (f.w - 190) * 5 / 42, f.y + 44 + 62 + 40);
            d.key(Key::Char('c'), Mods::NONE);
            d.clip = "Porta via le barche\ne il sale\nresta la mia voce\nsul mare\n\nTorna\nda me\n".into();
            d.key(Key::Char('v'), Mods { ctrl: true, ..Mods::NONE });
            shot(&mut d, &dir, "diapason_canta");
            d.key(Key::Char('r'), Mods::NONE);
            passi(&mut d, 25);
            snap(&mut d, &dir, "diapason_canta_conta");
            passi(&mut d, 1450);
            d.key(Key::Char(' '), Mods::NONE);
            // L'evidenziatore sulle parole: frasi intere, mezze frasi, i tre colori.
            shot(&mut d, &dir, "diapason_canta_prove");
            let (cx, cw, y) = (f.x + 150, f.w - 190, f.y + 44 + 62 + if f.h > 760 { 268 } else { 207 } + 8 + 52 + 46);
            let pennarello = |d: &mut Desk, k: i32| d.click(f.r() - 40 - 3 * 34 + 34 * k + 16, f.y + 44 + 31);
            for (k, segni) in [(0, &[(0, 0, 100), (1, 1, 100), (2, 2, 45)][..]), (1, &[(0, 1, 100), (1, 2, 100), (2, 1, 100)]), (2, &[(1, 0, 40), (2, 0, 100), (0, 2, 100), (2, 2, 145)])] {
                pennarello(&mut d, k);
                for &(riga, frase, fin) in segni {
                    shot(&mut d, &dir, "diapason_canta_prove");
                    let (x, y) = (cx + cw * frase / 4 + 8, y + 62 * riga);
                    let da = if fin > 100 { 60 } else { 0 };
                    d.pointer(x + cw / 4 * da / 100, y);
                    d.event(Event::Button { left: true, right: false, middle: false });
                    if fin != 100 {
                        d.pointer(x + cw / 4 * (fin % 100) / 100, y);
                        d.event(Event::Motion(0, 0));
                    }
                    d.event(Event::Button { left: false, right: false, middle: false });
                }
            }
            pennarello(&mut d, 0);
            d.pointer(f.cx(), y + 62 * 3 + 40);
            shot(&mut d, &dir, "diapason_canta_prove");
            snap(&mut d, &dir, "diapason_canta_prove");
            d.key(Key::Char('r'), Mods::NONE);
            passi(&mut d, 330);
            d.key(Key::Char('1'), Mods::NONE);
            passi(&mut d, 20);
            snap(&mut d, &dir, "diapason_canta");
            d.key(Key::Char(' '), Mods::NONE);
            shot(&mut d, &dir, "diapason_canta_scrive");
            // Una frase riscritta, in Avanzata.
            d.menu_action(4746);
            shot(&mut d, &dir, "diapason_canta_scrive");
            d.click(cx + cw / 4 + 60, y - 72);
            " e la notte".chars().for_each(|c| d.key(Key::Char(c), Mods::NONE));
            shot(&mut d, &dir, "diapason_canta_scrive");
            d.key(Key::Esc, Mods::NONE);
            // Un pianoforte: la tastiera in fondo.
            d.menu_action(4753);
            shot(&mut d, &dir, "diapason_canta_strumento");
        }
        if want("diapason_condividi") {
            // Il brano che esce: una voce registrata, il foglio, le copertine, il titolo, i file che nascono.
            let mut d = new(21);
            let id = d.open(AppKind::Diapason, None);
            d.settle();
            d.app_of(id).unwrap().modello(1, 0);
            d.zoom(id);
            d.settle();
            d.cfg.dia_facile = true;
            let passi = |d: &mut Desk, n: u32| (0..n).for_each(|_| {
                let t = d.now + 1;
                d.tick(t);
            });
            d.menu_action(4747);
            d.menu_action(4240 + 8);
            shot(&mut d, &dir, "diapason_condividi");
            d.key(Key::Char('r'), Mods::NONE);
            passi(&mut d, 900);
            d.key(Key::Char(' '), Mods::NONE);
            d.menu_action(4853);
            passi(&mut d, 1200);
            let f = d.frame_of(id).unwrap();
            let c = (f.cx() - 488 + 24, f.y + 44 + (f.h - 44) / 2 - 260 + 60);
            shot(&mut d, &dir, "diapason_condividi");
            d.click(f.cx() + 100, c.1 + 80);
            shot(&mut d, &dir, "diapason_condividi");
            d.click(c.0 + 300, c.1 + 346);
            shot(&mut d, &dir, "diapason_condividi_copertine");
            d.click(c.0 + 120, c.1 + 120);
            d.click(c.0 + 40, c.1 + 346);
            shot(&mut d, &dir, "diapason_condividi_titolo");
            d.key(Key::Enter, Mods::NONE);
            d.key(Key::Down, Mods::NONE);
            d.key(Key::Down, Mods::NONE);
            d.key(Key::Down, Mods::NONE);
            shot(&mut d, &dir, "diapason_condividi_titolo_dopo");
            d.key(Key::Enter, Mods::NONE);
            passi(&mut d, 20);
            shot(&mut d, &dir, "diapason_condividi_salva");
            d.key(Key::Esc, Mods::NONE);
            shot(&mut d, &dir, "diapason_condividi_mixa");
            d.cfg.dia_facile = false;
            d.settle();
            shot(&mut d, &dir, "diapason_condividi_avanzata");
            // La consegna: chi mixa, più due parti; poi la fila che lavora, su un disco finto.
            haiku_desk::apps::diapason::consegna::set_casa(&haiku_desk::apps::diapason::consegna::Casa { c_e: |_| false, scrivi: |_, _, _, _| true, numero: |_| 0, via: |_| {} });
            d.click(f.x + 195, f.y + 60);
            shot(&mut d, &dir, "diapason_consegna_vuota");
            d.menu_action(4854 + 4);
            shot(&mut d, &dir, "diapason_consegna_vuota");
            let (w, alto) = (f.w - 237, f.y + 44 + 32);
            let (primo, ultimo) = ((w / 5).clamp(130, 260), 60);
            let h = f.h - 44;
            let da = alto + if h >= 560 { h / 8 + 1 } else { 0 } + 52;
            let alta = ((h - 32 - h / 8 - 1 - (h * 28 / 100).clamp(130, 270) - 1 - 52) / 5).clamp(20, 62);
            for (c, r) in [(1, 2), (0, 3), (1, 3), (2, 3)] {
                d.click(f.x + primo + (w - primo - ultimo) / 5 * c + 60, da + alta * r + alta / 2);
                shot(&mut d, &dir, "diapason_consegna");
            }
            passi(&mut d, 700);
            shot(&mut d, &dir, "diapason_consegna");
            d.click(f.r() - 110, f.b() - 35);
            passi(&mut d, 60);
            shot(&mut d, &dir, "diapason_consegna_fila");
            // Il brano finito: prima com'è, poi col carattere aperto, poi mentre suona.
            d.click(f.x + 100, f.y + 60);
            passi(&mut d, 900);
            shot(&mut d, &dir, "diapason_finito_nudo");
            d.menu_action(4869 + 2);
            passi(&mut d, 900);
            shot(&mut d, &dir, "diapason_finito");
            // Un punto tirato a mano: si vede prima che la misura torni.
            d.double_click(f.x + 420, f.y + 300);
            shot(&mut d, &dir, "diapason_finito_mano");
        }
        if want("diapason_musicisti") {
            // Chi suona: la batteria dall'alto col brano che va, poi il basso dato a qualcuno.
            let mut d = new(21);
            let id = d.open(AppKind::Diapason, None);
            d.settle();
            d.app_of(id).unwrap().modello(1, 0);
            d.zoom(id);
            d.settle();
            let f = d.frame_of(id).unwrap();
            let bar = |b: i32| f.x + 232 + (f.w - 232 - 237) * b / 42;
            d.click(bar(13) + 14, f.y + 44 + 32 + 28);
            d.key(Key::Char('p'), Mods::NONE);
            shot(&mut d, &dir, "diapason_musicisti");
            d.key(Key::Char(' '), Mods::NONE);
            for _ in 0..90 {
                d.settle();
            }
            shot(&mut d, &dir, "diapason_musicisti");
            d.key(Key::Char(' '), Mods::NONE);
            d.click(f.x + 100, f.y + 44 + 32 + 47 + 66 * 2 + 20);
            shot(&mut d, &dir, "diapason_musicisti_basso");
            d.click(f.x + 100, f.b() - 200);
            shot(&mut d, &dir, "diapason_musicisti_basso");
        }
        if !want("diapason") {
            return;
        }
        let mut d = new(21);
        let id = d.open(AppKind::Diapason, None);
        d.settle();
        d.app_of(id).unwrap().modello(1, 0);
        shot(&mut d, &dir, "diapason");
        let f = d.frame_of(id).unwrap();
        // Un clic sui numeri del righello porta lì la testina, un altro sceglie un pezzo dell'arco.
        let (x, y) = (f.x + 232 + (f.w - 232 - 237) * 14 / 42, f.y + 44 + 32);
        d.click(x + 6, y + 30);
        d.click(x + 20, y + 40 + 66 * 5 + 30);
        d.key(Key::Char('c'), Mods::NONE);
        d.key(Key::Char(' '), Mods::NONE);
        shot(&mut d, &dir, "diapason_suona");
        d.key(Key::Char(' '), Mods::NONE);
        // Le linee di volume, con qualche punto messo a mano (dopo la testina, sulle prime corsie).
        d.key(Key::Char('v'), Mods::NONE);
        shot(&mut d, &dir, "diapason_linee");
        for (dx, t, dy) in [(20, 0, -6), (150, 0, -6), (210, 0, 14), (330, 0, 14), (380, 0, -10), (20, 3, 12), (200, 3, -12), (420, 3, -12), (60, 5, 0), (300, 5, 16)] {
            d.click(x + dx, y + 70 + 66 * t + dy);
            shot(&mut d, &dir, "diapason_linee");
        }
        d.key(Key::Char('v'), Mods::NONE);
        d.key(Key::Char('v'), Mods::NONE);
        // Il mixer, fermo (col volume di tutto il brano) e che suona; poi le finestre degli effetti, dai
        // punti dati in `PUNTI=x,y;x,y` (due clic sul secondo dell'eq).
        d.key(Key::Char('x'), Mods::NONE);
        for _ in 0..800 {
            d.settle();
        }
        shot(&mut d, &dir, "diapason_mixa");
        for (i, q) in std::env::var("PUNTI").unwrap_or_default().split(';').filter(|q| !q.is_empty()).enumerate() {
            let (x, y) = q.split_once(',').unwrap();
            // La schermata ridisegna: se no il clic cade sulle zone di prima.
            shot(&mut d, &dir, "diapason_mixa");
            d.click(x.parse().unwrap(), y.parse().unwrap());
            d.key(Key::Char(' '), Mods::NONE);
            for _ in 0..300 {
                d.settle();
            }
            shot(&mut d, &dir, &format!("diapason_fx{i}"));
            d.key(Key::Char(' '), Mods::NONE);
            d.key(Key::Esc, Mods::NONE);
        }
        d.key(Key::Char('x'), Mods::NONE);
        let tasto = |left| Event::Button { left, right: false, middle: false };
        d.event(Event::Motion(x + 40 - d.mx, y + 40 + 66 * 3 + 30 - d.my));
        d.event(tasto(true));
        d.event(Event::Motion(50, 66));
        snap(&mut d, &dir, "diapason_sposta");
        d.event(tasto(false));
        // Due clic su un pezzo aprono le sue note: il pianoforte con qualche nota scelta, poi la batteria.
        d.settle();
        d.key(Key::Char('z'), Mods { ctrl: true, ..Mods::NONE });
        for (t, n) in [(5, "diapason_note"), (0, "diapason_note_batteria")] {
            d.double_click(x + 60, y + 40 + 66 * t + 30);
            snap(&mut d, &dir, n);
            let (x, y) = (f.x + 47 + (f.w - 237 - 44) / 2, f.b() - 252);
            d.drag_mouse(x, y, x + 110, y + 60);
            shot(&mut d, &dir, n);
            d.key(Key::Char('n'), Mods::NONE);
        }
        // Dal vivo, coi tasti del computer: un accordo al pianoforte, poi cassa e charleston.
        d.key(Key::Char('z'), Mods::NONE);
        d.event(Event::KeyUp(Key::Char('z')));
        for (t, tasti, n) in [(5, "dgk", "diapason_vivo"), (0, "ad", "diapason_vivo_batteria")] {
            shot(&mut d, &dir, n);
            d.click(f.x + 60, y + 40 + 66 * t + 12);
            d.key(Key::Char('k'), Mods { ctrl: true, ..Mods::NONE });
            d.settle();
            tasti.chars().for_each(|c| d.event(Event::Key(Key::Char(c), Mods::NONE)));
            shot(&mut d, &dir, n);
            tasti.chars().for_each(|c| d.event(Event::KeyUp(Key::Char(c))));
            d.key(Key::Esc, Mods::NONE);
        }
        // Si registra: tre giri del ritornello sugli archi, poi le prove aperte, qualche blocco scelto, e un'altra prova
        // che nasce.
        d.zoom(id);
        shot(&mut d, &dir, "diapason_registra");
        d.key(Key::Char('z'), Mods::NONE);
        let f = d.frame_of(id).unwrap();
        let (x, y) = (f.x + 232 + (f.w - 232 - 237) * 12 / 42, f.y + 44 + 32);
        d.click(f.x + 60, y + 40 + 66 * 6 + 12);
        d.key(Key::Char('r'), Mods::NONE);
        let mut dopo = 0u32;
        let mut suona = |d: &mut Desk, passi: u32, melodia: &str| {
            for i in 0..passi {
                if i % 12 == 0 {
                    let m: Vec<char> = melodia.chars().collect();
                    let c = m[(dopo as usize * 7 / 3) % m.len()];
                    dopo += 1;
                    d.event(Event::Key(Key::Char(c), Mods::NONE));
                    d.settle();
                    d.event(Event::KeyUp(Key::Char(c)));
                } else {
                    let t = d.now + 1;
                    d.tick(t);
                }
            }
        };
        d.settle();
        snap(&mut d, &dir, "diapason_registra_conta");
        (0..4).for_each(|_| d.settle());
        for m in ["dgjhg", "sfhkj", "kjhgf", "adgdk"] {
            suona(&mut d, 260, m);
        }
        snap(&mut d, &dir, "diapason_registra");
        d.key(Key::Char(' '), Mods::NONE);
        shot(&mut d, &dir, "diapason_prove");
        // Il secondo blocco dalla terza riga, il terzo dalla seconda.
        let largo = (f.w - 232 - 237) * 2 / 42;
        for (j, i) in [(1, 2), (2, 1), (3, 3)] {
            shot(&mut d, &dir, "diapason_prove");
            d.click(x + largo * j + 30, y + 40 + 66 * 7 + 44 * i + 20);
        }
        shot(&mut d, &dir, "diapason_prove");
        // Una voce nuova sulla strofa: il microfono, la forma d'onda che nasce, tre prove.
        d.menu_action(4240 + 8);
        d.key(Key::Char('c'), Mods::NONE);
        shot(&mut d, &dir, "diapason_voce");
        let sezione = (f.w - 232 - 237) * 5 / 42;
        d.click(f.x + 232 + sezione, y - 10);
        d.key(Key::Char('r'), Mods::NONE);
        let passi = |d: &mut Desk, n: u32| (0..n).for_each(|_| {
            let t = d.now + 1;
            d.tick(t);
        });
        passi(&mut d, 1380);
        snap(&mut d, &dir, "diapason_voce");
        d.key(Key::Char(' '), Mods::NONE);
        shot(&mut d, &dir, "diapason_voce_prove");
        // L'evidenziatore: verde, giallo e rosso sui blocchi, poi si rifanno solo le frasi che ne sono senza.
        let (v, lung) = (y + 66 * 7 + 44, (f.w - 232 - 237) * 2 / 42);
        for (j, i, k) in [(0, 1, '3'), (1, 0, '2'), (1, 1, '1'), (2, 1, '1'), (2, 0, '1'), (3, 2, '3'), (0, 0, '1')] {
            d.pointer(x + lung * j + 20, v + 66 + 44 * i + 20);
            shot(&mut d, &dir, "diapason_colori");
            d.key(Key::Char(k), Mods::NONE);
        }
        d.pointer(x + lung + 20, v + 66 + 44 + 20);
        shot(&mut d, &dir, "diapason_colori");
        snap(&mut d, &dir, "diapason_colori");
        d.menu_action(4256);
        passi(&mut d, 330);
        d.key(Key::Char('2'), Mods::NONE);
        d.settle();
        snap(&mut d, &dir, "diapason_rifai");
        d.key(Key::Char(' '), Mods::NONE);
        d.avvia(AppKind::Diapason);
        shot(&mut d, &dir, "diapason_inizio");
    }
    if want("gestionale") {
        // Gestionale (docs/gestionale.md): l'archivio d'esempio Negozio, la scheda di una riga, la lavagna
        // della vista «Per stato», il tipo di un campo nuovo.
        use haiku_desk::app::App;
        let mut d = new(10);
        let id = d.open(AppKind::Base, None);
        d.settle();
        shot(&mut d, &dir, "gestionale");
        let c = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut haiku_desk::apps::gestionale::Gestionale) };
        (c.c.sel, c.c.col) = (Some(2), 3);
        shot(&mut d, &dir, "gestionale_scheda");
        c.c.menu(202);
        c.c.sel = None;
        shot(&mut d, &dir, "gestionale_lavagna");
        c.c.menu(203);
        shot(&mut d, &dir, "gestionale_grafico");
        c.c.menu(13);
        shot(&mut d, &dir, "gestionale_modelli");
        c.c.key(27);
        c.c.menu(200);
        c.c.menu(2);
        for ch in "Sconto\n".chars() {
            c.c.key(if ch == '\n' { 13 } else { ch as u32 });
        }
        shot(&mut d, &dir, "gestionale_campo");
        c.c.key(27);
        c.c.menu(200);
        (c.c.sel, c.c.col, c.c.today) = (None, 8, "2026-12-21".into());
        c.c.menu(53);
        shot(&mut d, &dir, "gestionale_calendario");
        c.c.menu(200);
        (c.c.col, c.c.sel) = (3, Some(1));
        c.c.menu(27);
        c.c.menu(21);
        shot(&mut d, &dir, "gestionale_tipo");
        c.c.key(27);
        c.c.menu(20);
        shot(&mut d, &dir, "gestionale_togli");
    }
    if want("costruttore") {
        // Costruttore (docs/costruttore.md): una frase per programma, la proposta, poi il programma costruito.
        use haiku_desk::app::App;
        for (k, frase, vista) in [(0, "un registro clienti con fatture e scadenze", 201), (1, "voglio scrivere una sceneggiatura", 202), (2, "una chat come whatsapp", 200), (7, "un programma come movie magic", 200), (3, "lettere e relazioni come word", 200)] {
            let mut d = new(10);
            let id = d.open(AppKind::Base, None);
            d.settle();
            let c = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut haiku_desk::apps::gestionale::Gestionale) };
            c.c.base = Default::default();
            c.c.base.add_table("Note");
            c.c.menu(17);
            for ch in frase.chars() {
                c.c.key(ch as u32);
            }
            c.c.key(13);
            shot(&mut d, &dir, &format!("costruttore_{k}_proposta"));
            c.c.key(13);
            c.c.menu(vista);
            shot(&mut d, &dir, &format!("costruttore_{k}"));
            c.c.screen = Some(0);
            if k == 2 {
                for ch in "Ci vediamo alle 8".chars() {
                    c.c.key(ch as u32);
                }
                c.c.key(13);
                for ch in "Porto il vino".chars() {
                    c.c.key(ch as u32);
                }
            }
            if k == 3 {
                for ch in " Cordiali saluti, Ivan".chars() {
                    c.c.key(ch as u32);
                }
            }
            if k == 0 {
                c.c.today = "2026-12-21".into();
                c.c.msg = c.c.rule_test(0);
            }
            shot(&mut d, &dir, &format!("costruttore_{k}_schermata"));
            if k == 0 {
                c.c.filtro = Some((c.c.base.table("Fatture").unwrap(), "Cliente".into(), "Rossi Srl".into()));
                shot(&mut d, &dir, "costruttore_0_filtro");
                c.c.filtro = None;
            }
            if k == 7 {
                c.c.drag = Some((0, 4));
                shot(&mut d, &dir, "costruttore_7_trascina");
                c.c.drag = None;
                c.c.screen = Some(1);
                shot(&mut d, &dir, "costruttore_7_budget");
            }
            if k == 0 {
                // La regola scatta: «Pagata» spuntata, lo Stato diventa Pagata da sé.
                c.c.screen = None;
                c.c.open_table(c.c.base.table("Fatture").unwrap());
                (c.c.sel, c.c.col) = (Some(0), c.c.base.tables[c.c.t].field("Pagata").unwrap());
                c.c.key(13);
                shot(&mut d, &dir, "costruttore_0_regola");
            }
        }
    }
    if want("officina") {
        // Officina (docs/costruttore.md §15): si disegna «Nuova fattura», il dietro si deduce, una domanda, il Filo.
        use haiku_desk::app::App;
        let mut d = new(10);
        let id = d.open(AppKind::Officina, None);
        d.settle();
        let c = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut haiku_desk::apps::gestionale::Gestionale) };
        c.c.base = Default::default();
        c.c.base.add_table("Note");
        c.c.today = "2026-12-21".into();
        let typed = |c: &mut haiku_desk::apps::gestionale::Gestionale, k: Option<u16>, s: &str| {
            if let Some(k) = k {
                c.c.menu(k);
            }
            for ch in s.chars() {
                c.c.key(ch as u32);
            }
            c.c.key(13);
        };
        c.c.screen = None;
        typed(c, Some(30), "Nuova fattura");
        for (k, n) in [(0, "Cliente"), (2, "Data"), (0, "Scadenza"), (3, "Pagata"), (7, "Righe: Descrizione, Quantità, Prezzo"), (6, "Totale")] {
            typed(c, Some(40 + k), n);
        }
        shot(&mut d, &dir, "officina");
        // I due posti laterali: F9 e Ctrl+Alt+I (sul foglio stretto si aprono sopra la schermata).
        for (k, n) in [(0x11_0018, "officina_lato"), ('i' as u32 | 3 << 24, "officina_ispettore")] {
            c.c.key(k);
            shot(&mut d, &dir, n);
            c.c.key(k);
        }
        c.c.menu(30);
        "Scheda cliente".chars().for_each(|ch| _ = c.c.key(ch as u32));
        shot(&mut d, &dir, "officina_domanda");
        c.c.key(27);
        c.c.menu(31);
        shot(&mut d, &dir, "officina_risposta");
        c.c.piece = Some(5);
        c.c.move_piece(5, 4);
        typed(c, Some(33), "da fare: numerazione per anno");
        shot(&mut d, &dir, "officina_sposta");
        c.c.menu(30);
        for ch in "Cruscotto".chars() {
            c.c.key(ch as u32);
        }
        c.c.key(13);
        c.c.menu(34);
        shot(&mut d, &dir, "officina_mappa");
        c.c.base = haiku_archivio::Base::parse(haiku_archivio::piano::PROGRAMMI[0].2);
        shot(&mut d, &dir, "officina_mappa_fatture");
        // Un cruscotto a parole: ogni pezzo è una frase, il resto si deduce.
        c.c.map = false;
        typed(c, Some(30), "Cruscotto vendite");
        for (k, frase) in [(0, "Da incassare: Totale dove Pagata = false"), (0, "Fatture"), (4, "Obiettivo: Totale 5000"), (2, "Totale per mese"), (3, "Per stato: Totale per Stato"), (1, "Per cliente: Totale per Cliente"), (6, "Migliori clienti: Clienti per Fatturato")] {
            typed(c, Some(40 + k), frase);
        }
        c.c.piece = Some(2);
        shot(&mut d, &dir, "officina_cruscotto");
    }
    if want("appunti") {
        // Appunti (docs/appunti.md): la nota d'esempio, poi il cursore in un paragrafo (scrittura viva)
        // e il Diario di oggi. Sul telefono: `HAIKU_TOUCH=1 preview 384 640 DIR appunti`.
        use haiku_desk::app::App;
        let mut d = new(10);
        let id = d.open(AppKind::Notes, None);
        d.settle();
        shot(&mut d, &dir, "appunti");
        let c = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut haiku_desk::apps::appunti::Appunti) };
        let i = c.c.notes.iter().position(|n| n.0 == "Progetti/Progetto Alba").unwrap();
        c.c.open(i);
        c.c.t.go(haiku_appunti::at(7, 30), false);
        shot(&mut d, &dir, "appunti_viva");
        c.c.t.go(haiku_appunti::at(0, 0), false);
        c.c.key(haiku_appunti::K_SYS | haiku_appunti::SYS_WHEEL | (-12i8 as u8 as u32));
        shot(&mut d, &dir, "appunti_immagini");
        c.c.menu(28);
        shot(&mut d, &dir, "appunti_modelli");
        c.c.pick = None;
        c.c.models = false;
        c.c.from_model("Riunione");
        shot(&mut d, &dir, "appunti_riunione");
        c.c.key(haiku_appunti::K_SYS | haiku_appunti::SYS_WHEEL | 12);
        c.c.key(haiku_appunti::K_CTRL | 'd' as u32);
        type_in(&mut d, "Oggi ho provato [[Benvenuto in Appunti]] #diario");
        d.key(Key::Enter, Mods::NONE);
        shot(&mut d, &dir, "appunti_diario");
        type_in(&mut d, "/ta");
        shot(&mut d, &dir, "appunti_slash");
        d.key(Key::Esc, Mods::NONE);
        let i = c.c.notes.iter().position(|n| n.0 == "Lavagna dei progetti").unwrap();
        c.c.open(i);
        let r = c.c.t.lines.len() - 1;
        c.c.t.go(haiku_appunti::at(r, 0), false);
        shot(&mut d, &dir, "appunti_lavagna");
        if d.w >= 1000 {
            // La carta «Progetto Alba» trascinata da «in corso» a «fatto».
            use haiku_desk::input::Event;
            d.pointer(730, 320);
            d.event(Event::Button { left: true, right: false, middle: false });
            for x in (740..=880).step_by(20) {
                d.pointer(x, 330);
            }
            snap(&mut d, &dir, "appunti_trascina");
            d.event(Event::Button { left: false, right: false, middle: false });
            shot(&mut d, &dir, "appunti_spostata");
        }
        c.c.key(haiku_appunti::K_SYS | haiku_appunti::SYS_WHEEL | (-8i8 as u8 as u32));
        shot(&mut d, &dir, "appunti_tabella");
        let i = c.c.notes.iter().position(|n| n.0 == "Idee per Alba.canvas").unwrap();
        c.c.open(i);
        shot(&mut d, &dir, "appunti_canvas");
        if d.w >= 1000 {
            // Scelta la scheda «Perché»: bordo e pallino per collegare.
            use haiku_desk::input::Event;
            d.pointer(600, 380);
            d.event(Event::Button { left: true, right: false, middle: false });
            d.event(Event::Button { left: false, right: false, middle: false });
            shot(&mut d, &dir, "appunti_canvas_scelta");
        }
        c.c.open(c.c.notes.iter().position(|n| n.0 == "Progetti/Progetto Alba").unwrap());
        c.c.key(haiku_appunti::K_CTRL | 'g' as u32);
        shot(&mut d, &dir, "appunti_grafo");
        c.c.key(haiku_appunti::K_CTRL | '.' as u32);
        c.c.open(c.c.notes.iter().position(|n| n.0 == "Benvenuto in Appunti").unwrap());
        shot(&mut d, &dir, "appunti_focus");
        c.c.key(haiku_appunti::K_CTRL | '.' as u32);
        c.c.menu(24);
        for ch in "alba".chars() {
            c.c.key(ch as u32);
        }
        shot(&mut d, &dir, "appunti_cifra");
    }
    if want("password") {
        // Password (docs/password.md): voci d'esempio, Salute, modulo col generatore, Conferma.
        use haiku_desk::app::App;
        use haiku_portachiavi::{K_ALT, K_CTRL};
        let mut d = new(10);
        let id = d.open(AppKind::Passwords, None);
        d.settle();
        let c = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut haiku_desk::apps::passwords::Passwords) };
        c.c.import("name,url,username,password\nAruba PEC,https://pec.aruba.it,ivan@pec.it,kpqrwz-mta7hc-xsbnUd\nAmazon,https://amazon.it,ivan@mail.it,123456789\nBanca Sella,https://sella.it,33018,Qm7-ttrwpz-Kxbnae-Pp\nFatture in Cloud,https://fattureincloud.it,mecena,casa2019\nNetflix,https://netflix.com,casa,casa2019\nGitHub,https://github.com,ivan-94m,hhq2-WmrTz-pp9xk-Qa\n");
        c.c.import("otpauth://totp/Aruba%20PEC:ivan?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&digits=8&issuer=Aruba%20PEC otpauth://totp/GitHub:ivan-94m?secret=JBSWY3DPEHPK3PXP&issuer=GitHub");
        c.c.note.clear();
        c.c.key(K_ALT | '3' as u32);
        shot(&mut d, &dir, "password");
        c.c.key(K_ALT | '1' as u32);
        shot(&mut d, &dir, "password_salute");
        c.c.key(K_ALT | '2' as u32);
        c.c.key(K_CTRL | 'n' as u32);
        type_in(&mut d, "Router di casa");
        shot(&mut d, &dir, "password_nuova");
        c.c.key(27);
        c.c.key(13);
        shot(&mut d, &dir, "password_conferma");
    }
    if want("indice_apre") {
        // L'Indice aperto mentre si apre e si chiude, sulla carta e sul vetro, e con tante app.
        use haiku_desk::{geom::Rect, pacchetti};
        pacchetti::set_test_root(haiku_pkg::public_key(&[1; 32]));
        for (n, ora, isole) in [("", 12, 0), ("_unica", 12, 1), ("_vetro", 12, 2), ("_sera", 21, 0), ("_vetro_sera", 21, 2)] {
            let mut d = new(ora);
            let docs = d.fs.docs;
            d.cfg.isole = isole;
            for (k, x, r) in [(AppKind::Files, Some(docs), Rect::new(132, 77, 920, 560)), (AppKind::Music, None, Rect::new(214, 142, 900, 580)), (AppKind::Editor, d.fs.lookup(docs, "Leggimi.txt"), Rect::new(348, 200, 680, 480))] {
                let id = d.open(k, x);
                d.set_frame(id, r);
            }
            d.settle();
            d.cfg.anim_ms = 260;
            d.pointer(1400, 400);
            snap(&mut d, &dir, &format!("apre{n}_0"));
            d.show(Overlay::Indice);
            for t in [60, 120, 180, 240, 330, 420] {
                d.tick(d.now + if t == 330 || t == 420 { 90 } else { 60 });
                snap(&mut d, &dir, &format!("apre{n}_{t}"));
            }
            d.show(Overlay::None);
            d.tick(d.now + 1);
            for t in [60, 120, 180, 300] {
                d.tick(d.now + if t == 300 { 120 } else { 60 });
                snap(&mut d, &dir, &format!("chiude{n}_{t}"));
            }
            if n.contains("unica") {
                continue;
            }
            for k in 0..30 {
                let m = format!("id = \"org.prova.a{k}\"\nname = \"Prova {}\"\nversion = \"1.0.0\"\narch = \"any\"\nentry = \"bin/x\"\n", k + 1);
                let b = haiku_pkg::pack(&m, &[("bin/x", b"\x7fELF", haiku_pkg::EXEC)], &[2; 32], &haiku_pkg::sign_dev_key(&[1; 32], &haiku_pkg::public_key(&[2; 32]))).unwrap();
                pacchetti::installa(&mut d.fs, &b, 0).unwrap();
            }
            d.show(Overlay::Indice);
            shot(&mut d, &dir, &format!("pagine{n}_1"));
            d.key(Key::PgDn, Mods::NONE);
            d.tick(d.now + 40);
            snap(&mut d, &dir, &format!("pagine{n}_giro"));
            d.tick(d.now + 300);
            d.pointer(d.w / 2 + 12, d.h - 59);
            shot(&mut d, &dir, &format!("pagine{n}_2"));
        }
    }
    if want("installa") {
        use haiku_desk::apps::installer::{Installer, Step};
        use haiku_desk::fs::Kind::Office;
        use haiku_desk::{app::App, pacchetti};
        pacchetti::set_test_root(haiku_pkg::public_key(&[1; 32]));
        [haiku_pkg::Origin::Linux, haiku_pkg::Origin::Windows, haiku_pkg::Origin::Android, haiku_pkg::Origin::Mac].map(pacchetti::set_strato);
        let fai = |id: &str, nome: &str, ver: &str, extra: &str| {
            let m = format!("id = \"org.esempio.{id}\"\nname = \"{nome}\"\nversion = \"{ver}\"\narch = \"any\"\nentry = \"bin/x\"\n{extra}\n");
            haiku_pkg::pack(&m, &[("bin/x", b"\x7fELF", haiku_pkg::EXEC)], &[2; 32], &haiku_pkg::sign_dev_key(&[1; 32], &haiku_pkg::public_key(&[2; 32]))).unwrap()
        };
        let chiede = "caps = [\"input\", \"net\", \"fs-write\"]";
        let mut d = new(10);
        let scarica = |d: &mut Desk, b: Vec<u8>, n: &str| {
            let dl = d.fs.downloads;
            let f = d.fs.add(dl, n, Office(b.clone()), b.len() as u64, 0);
            (d.open(AppKind::Installer, Some(f)), f)
        };
        // I pulsanti si armano dopo una breve pausa.
        let pronta = |d: &mut Desk| {
            for _ in 0..60 {
                let t = d.now + 50;
                d.tick(t);
            }
            d.settle();
        };
        let (id, _) = scarica(&mut d, fai("sentieri", "Sentieri", "1.2.0", chiede), "sentieri.hpk");
        pronta(&mut d);
        shot(&mut d, &dir, "installa");
        let w = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Installer) };
        w.allow = 0x20;
        w.run(&mut d.fs, 0);
        assert!(w.step == Step::Fatto);
        pronta(&mut d);
        shot(&mut d, &dir, "installa_fatto");
        d.close(id);
        // Un aggiornamento, un'app di Linux che non chiede niente e un pacchetto rovinato.
        let (id, _) = scarica(&mut d, fai("sentieri", "Sentieri", "1.3.0", chiede), "sentieri-1.3.hpk");
        pronta(&mut d);
        shot(&mut d, &dir, "installa_aggiorna");
        d.close(id);
        let (id, _) = scarica(&mut d, fai("tratto", "Tratto", "4.0.1", "origin = \"linux\""), "tratto.hlw");
        pronta(&mut d);
        shot(&mut d, &dir, "installa_linux");
        d.close(id);
        let mut rotto = fai("rotto", "Rotto", "1.0.0", "");
        let k = rotto.len() - 200;
        rotto[k] ^= 1;
        let (id, _) = scarica(&mut d, rotto, "rotto.hpk");
        pronta(&mut d);
        shot(&mut d, &dir, "installa_rotto");
        d.close(id);
        // Applicazioni: un posto solo, col segno del sistema d'origine su quelle non nostre.
        for (id, n, o) in [("tratto", "Tratto", "linux"), ("conti", "Conti", "windows"), ("bosco", "Bosco", "android"), ("scatto", "Scatto", "mac")] {
            pacchetti::installa(&mut d.fs, &fai(id, n, "1.0.0", &format!("origin = \"{o}\"")), 0).unwrap();
        }
        let apps = d.fs.apps;
        d.open(AppKind::Files, Some(apps));
        pronta(&mut d);
        shot(&mut d, &dir, "installa_applicazioni");
        let via = d.fs.lookup(apps, "Conti.hwin").unwrap();
        d.fs.trash_it(via).unwrap();
        pronta(&mut d);
        let cestino = d.fs.trash;
        d.open(AppKind::Files, Some(cestino));
        pronta(&mut d);
        shot(&mut d, &dir, "installa_cestino");
    }
    if want("webcam") {
        // Una webcam finta (gradiente 640×480): mirino vivo e indicatore del sistema.
        use haiku_desk::apps::camera::{set_sorgente, Fotogramma, Sorgente};
        fn frame() -> Option<Fotogramma> {
            let px = (0..640 * 480u32).map(|i| 0xFF00_0000 | (i % 640 * 255 / 640) << 16 | (i / 640 * 255 / 480) << 8 | 0x60).collect();
            Some(Fotogramma { w: 640, h: 480, px, jpeg: Vec::new() })
        }
        fn archivio(n: &str, d: &[u8]) -> bool {
            std::fs::write(std::env::temp_dir().join(n), d).is_ok()
        }
        set_sorgente(Sorgente { modo: |_, _, _| true, frame, fps: |w, _| if w <= 640 { 30 } else { 0 }, regola: |_| {}, archivio });
        let mut d = new(10);
        let id = d.open(AppKind::Camera, None);
        d.settle();
        shot(&mut d, &dir, "webcam");
        use haiku_desk::app::App;
        use haiku_fotocamera::Misura::*;
        let c = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut haiku_desk::apps::camera::Camera) };
        // Pro con griglia, livella, zebra, falsi colori e cornice 2.39: lo scatto e un breve video vanno su disco.
        c.c.key(0x70);
        for (m, i) in [(Griglia, 1), (Livella, 1), (Zebra, 1), (Cornice, 1)] {
            c.c.imposta(m, i);
        }
        c.c.inclinazione = Some(32);
        d.settle();
        shot(&mut d, &dir, "webcam_pro");
        c.c.imposta(Falsi, 1);
        c.c.imposta(Onda, 1);
        d.settle();
        shot(&mut d, &dir, "webcam_falsi");
        c.c.key(32);
        c.c.key(9);
        c.c.key(32);
        d.settle();
        c.c.key(32);
        d.settle();
    }
    if want("orologio") {
        use haiku_desk::app::App;
        use haiku_orologio::Alarm;
        // Mondo: l'ora di qui grande e le città d'esempio, come GNOME Orologi.
        let mut d = new(10);
        let h = d.time.hour;
        let at = |min, sec| Time { year: 2026, month: 12, day: 1, hour: h, min, sec };
        let id = d.open(AppKind::Clock, None);
        d.settle();
        let c = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut haiku_desk::apps::clock::Clock) };
        shot(&mut d, &dir, "orologio");
        // Si scrive il nome di una città e si sceglie.
        type_in(&mut d, "s");
        shot(&mut d, &dir, "orologio_aggiungi");
        type_in(&mut d, "yd");
        d.key(Key::Enter, Mods::NONE);
        // Sveglie: ora, nome, giorni e interruttore.
        for (at, days, on, name) in [(405, 0x15, true, "Palestra"), (450, 0x1F, true, "Lavoro"), (570, 0x60, false, "")] {
            c.c.alarms.push(Alarm { at, days, on, name: name.into(), snooze: 10, again: 0 });
        }
        let alt = Mods { alt: true, ..Mods::NONE };
        d.key(Key::Char('2'), alt);
        shot(&mut d, &dir, "orologio_sveglie");
        d.key(Key::Down, Mods::NONE);
        d.key(Key::Enter, Mods::NONE);
        shot(&mut d, &dir, "orologio_modifica");
        d.key(Key::Esc, Mods::NONE);
        // Cronometro con due giri.
        d.key(Key::Char('3'), alt);
        d.key(Key::Char(' '), Mods::NONE);
        for _ in 0..2 {
            d.settle();
            d.key(Key::Enter, Mods::NONE);
        }
        shot(&mut d, &dir, "orologio_cronometro");
        // Timer: le durate pronte, poi 5 minuti che corrono.
        d.key(Key::Char('4'), alt);
        shot(&mut d, &dir, "orologio_timer_nuovo");
        d.key(Key::Enter, Mods::NONE);
        d.set_time(at(31, 15));
        shot(&mut d, &dir, "orologio_timer");
        // Una sveglia che suona.
        c.c.alarms.push(Alarm { at: h as u16 * 60 + 32, days: 0x7F, on: true, name: "Chiamare Anna".into(), snooze: 10, again: 0 });
        d.set_time(at(32, 0));
        shot(&mut d, &dir, "orologio_suona");
    }
    if want("informazioni") {
        // Una macchina di prova: nel kernel vero la descrive il kernel (`sysinfo::set`).
        fn macchina() -> haiku_desk::sysinfo::Hw {
            haiku_desk::sysinfo::Hw {
                cpu: haiku_desk::sysinfo::tidy("Intel(R) Core(TM) i7-1165G7 @ 2.80GHz"),
                cpu_detail: "x86-64-v3 · AVX2 · cache 12 MB".into(),
                cores: 8,
                ram_mb: 15900,
                gpus: vec![("Intel 8086:9a49".into(), 412)],
                audio: vec!["Realtek ALC256".into()],
                arch: "x86-64",
            }
        }
        haiku_desk::sysinfo::set(macchina);
        let mut d = new(10);
        d.open(AppKind::About, None);
        d.settle();
        shot(&mut d, &dir, "informazioni");
    }
    if ["monitor", "monitor_mappa", "monitor_app", "monitor_pezzo", "monitor_elenco", "monitor_memoria", "monitor_processore", "monitor_avanzate"].iter().any(|n| want(n)) {
        // Monitor attività (docs/monitor.md): una macchina inventata (`misure.rs`), un minuto e mezzo di letture.
        use haiku_desk::app::App;
        use haiku_monitor::{strati::Strato, Sel, Vista};
        let mut d = new(10);
        let id = d.open(AppKind::Monitor, None);
        d.settle();
        let c = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut haiku_desk::apps::monitor::Monitor) };
        for s in 0..90 {
            c.c.leggi(&misure::lettura(s));
        }
        let app = |n: &str| Sel::App(n.into());
        for (nome, vista, sel, avanzata) in [
            ("monitor", Vista::Cruscotto, Sel::Tutto, false),
            ("monitor_mappa", Vista::Mappa, Sel::Tutto, false),
            ("monitor_app", Vista::Mappa, app("w1"), false),
            ("monitor_pezzo", Vista::Mappa, Sel::Pezzo(Strato::Micro, "gpu"), false),
            ("monitor_elenco", Vista::App, app("w2"), false),
            ("monitor_memoria", Vista::Risorsa(1), Sel::Pezzo(Strato::Hardware, "ram"), false),
            ("monitor_processore", Vista::Risorsa(0), Sel::Pezzo(Strato::Hardware, "cpu"), false),
            ("monitor_avanzate", Vista::Tempi, app("w1"), true),
        ] {
            if want(nome) {
                (c.c.avanzata, c.c.sel) = (avanzata, sel);
                c.c.vai(vista);
                shot(&mut d, &dir, nome);
            }
        }
    }
    if want("calcolatrice") {
        use haiku_desk::app::App;
        // Base: la cronologia sopra, l'espressione con il risultato che compare mentre si scrive.
        let mut d = new(10);
        let ctrl = Mods { ctrl: true, ..Mods::NONE };
        let id = d.open(AppKind::Calculator, None);
        d.settle();
        for e in ["12*8", "1200/16", "250+15%", "2^10", "sqrt(144)+3"] {
            type_in(&mut d, e);
            d.key(Key::Enter, Mods::NONE);
        }
        d.key(Key::Esc, Mods::NONE);
        type_in(&mut d, "(3,5+1,5)*12");
        shot(&mut d, &dir, "calcolatrice");
        // Scientifica: sopra i tasti del tastierino; gradi, funzioni e memoria.
        d.key(Key::Char('2'), ctrl);
        d.key(Key::Esc, Mods::NONE);
        type_in(&mut d, "sin(30)+2*sqrt(");
        shot(&mut d, &dir, "calcolatrice_scientifica");
        // Larga: le due tastiere una accanto all'altra e più cronologia.
        let c = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut haiku_desk::apps::calc::Calc) };
        c.c.inv = true;
        d.set_frame(id, haiku_desk::geom::Rect::new(60, 60, 780, 560));
        shot(&mut d, &dir, "calcolatrice_larga");
        // Un errore e una conversione.
        let c = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut haiku_desk::apps::calc::Calc) };
        c.c.inv = false;
        d.key(Key::Esc, Mods::NONE);
        type_in(&mut d, "5/0");
        d.key(Key::Enter, Mods::NONE);
        shot(&mut d, &dir, "calcolatrice_errore");
        d.key(Key::Esc, Mods::NONE);
        type_in(&mut d, "5 km in mi");
        shot(&mut d, &dir, "calcolatrice_conversione");
    }
    for (n, k) in [("calendario", AppKind::Calendar), ("posta", AppKind::Mail), ("server", AppKind::Server)] {
        if want(n) {
            let mut d = new(10);
            d.open(k, None);
            shot(&mut d, &dir, &format!("desk_{n}"));
        }
    }
    if want("lati") {
        // La barra laterale delle app a cuore: com'è, e dopo F9 (chiusa, o aperta sopra sul foglio stretto).
        for (n, k) in [("telefono", AppKind::Phone), ("posta", AppKind::Mail), ("appunti", AppKind::Notes), ("password", AppKind::Passwords), ("calendario", AppKind::Calendar), ("gestionale", AppKind::Base)] {
            let mut d = new(10);
            d.open(k, None);
            d.settle();
            shot(&mut d, &dir, &format!("lati_{n}"));
            d.key(Key::F(9), Mods::default());
            d.settle();
            shot(&mut d, &dir, &format!("lati_{n}_f9"));
            // La rotella sopra la barra, poi una pagina: il messaggio e quello nuovo, l'evento nuovo.
            d.event(Event::Wheel(-2));
            d.settle();
            shot(&mut d, &dir, &format!("lati_{n}_giu"));
            d.key(Key::F(9), Mods::default());
            if n == "posta" {
                d.key(Key::Enter, Mods::NONE);
                d.key(Key::Enter, Mods::NONE);
                shot(&mut d, &dir, "lati_posta_pagina");
                d.key(Key::Esc, Mods::NONE);
            }
            if n == "posta" || n == "calendario" {
                d.key(Key::Char('n'), Mods { ctrl: true, ..Mods::NONE });
                shot(&mut d, &dir, &format!("lati_{n}_nuovo"));
            }
        }
    }
    if want("bordi") {
        // Il bordo dei posti in ogni app: la maniglia sotto il puntatore, tirato tutto largo e tutto stretto.
        for (n, k) in [("file", AppKind::Files), ("impostazioni", AppKind::Settings), ("server", AppKind::Server), ("dischi", AppKind::Disks), ("caratteri", AppKind::Fonts), ("telefono", AppKind::Phone), ("posta", AppKind::Mail), ("appunti", AppKind::Notes), ("password", AppKind::Passwords), ("calendario", AppKind::Calendar), ("gestionale", AppKind::Base)] {
            let mut d = new(10);
            let id = d.open(k, None);
            d.settle();
            d.key(Key::Char('i'), Mods { ctrl: true, alt: true, ..Mods::NONE });
            shot(&mut d, &dir, &format!("bordi_{n}"));
            for (l, x) in [(0u8, 900), (0, 0), (1, 0), (1, 2000)] {
                let Some((b, _)) = d.bordo_di(id, l) else { println!("{n}: niente bordo {l}"); continue };
                d.pointer(b.cx(), b.cy());
                if x == 900 {
                    shot(&mut d, &dir, &format!("bordi_{n}_sopra"));
                }
                d.event(Event::Button { left: true, right: false, middle: false });
                d.pointer(x, b.cy());
                shot(&mut d, &dir, &format!("bordi_{n}_{l}_{x}"));
                d.event(Event::Button { left: false, right: false, middle: false });
                shot(&mut d, &dir, &format!("bordi_{n}_fine"));
                println!("{n} {l} -> {:?}", d.bordo_di(id, l).map(|b| b.1));
            }
        }
    }
    if want("schede") {
        // Le schede: File con quattro cartelle (riga propria), due fissate, tante, una portata; Terminale nel
        // titolo; Browser con una fissata.
        let vai = |d: &mut Desk, nomi: &[&str]| {
            for n in nomi {
                let f = d.fs.lookup(d.fs.home, n).unwrap();
                d.key(Key::Char('t'), Mods { ctrl: true, ..Mods::NONE });
                let id = *d.window_ids().last().unwrap();
                let a = d.app_of(id).unwrap();
                unsafe { &mut *(a.as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::files::Files) }.go(f);
            }
            d.settle();
        };
        let posto = |d: &Desk, n: &str| d.head_view(*d.window_ids().last().unwrap()).into_iter().rfind(|h| h.1 == n).map(|h| h.0);
        let mut d = new(10);
        d.open(AppKind::Files, None);
        d.settle();
        vai(&mut d, &["Pictures", "Documents", "Downloads"]);
        shot(&mut d, &dir, "schede_file");
        if let Some(r) = posto(&d, "Immagini") {
            d.pointer(r.cx(), r.cy());
            shot(&mut d, &dir, "schede_file_sopra");
        }
        for n in ["Casa", "Documenti"] {
            // Sul telefono il titolo ha solo il nome.
            let Some(r) = posto(&d, n) else { continue };
            d.drag_mouse(r.cx(), r.cy(), r.cx(), r.cy() + 44);
            d.settle();
            shot(&mut d, &dir, "schede_fissate");
        }
        vai(&mut d, &["Music", "Movies", "Pictures", "Music", "Movies", "Pictures", "Documents", "Downloads"]);
        shot(&mut d, &dir, "schede_tante");
        let r = posto(&d, "Musica").unwrap_or_default();
        d.event(Event::Button { left: false, right: false, middle: false });
        d.pointer(r.cx(), r.cy());
        d.event(Event::Button { left: true, right: false, middle: false });
        d.pointer(r.cx() - 60, r.cy() + 3);
        shot(&mut d, &dir, "schede_portata");
        d.event(Event::Button { left: false, right: false, middle: false });
        // Una sul Cestino pieno: la fascia sta sotto le righe.
        let f = d.fs.children(d.fs.desktop)[0];
        d.fs.trash_it(f).unwrap();
        let c = d.fs.trash;
        let id = *d.window_ids().last().unwrap();
        let a = d.app_of(id).unwrap();
        unsafe { &mut *(a.as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::files::Files) }.go(c);
        d.settle();
        shot(&mut d, &dir, "schede_fascia");
        let mut d = new(10);
        d.open(AppKind::Terminal, None);
        d.settle();
        d.key(Key::Char('t'), Mods { ctrl: true, shift: true, ..Mods::NONE });
        d.settle();
        shot(&mut d, &dir, "schede_terminale");
        let mut d = new(10);
        d.open(AppKind::Browser, None);
        d.settle();
        for _ in 0..2 {
            d.key(Key::Char('t'), Mods { ctrl: true, ..Mods::NONE });
        }
        d.settle();
        shot(&mut d, &dir, "schede_browser");
        // La prima fissata, dal menu della scheda.
        if let Some(r) = d.head_view(*d.window_ids().last().unwrap()).into_iter().find(|h| h.1 == "Nuova scheda") {
            d.right(r.0.cx(), r.0.cy());
            shot(&mut d, &dir, "schede_browser_menu");
            if let Some(v) = d.menu_view().into_iter().find(|v| v.1 == "Fissa la scheda") {
                d.click(v.0.cx(), v.0.cy());
            }
            d.settle();
        }
        shot(&mut d, &dir, "schede_browser");
    }
    if want("barra") {
        // «Personalizza la barra…»: il cassetto aperto in sei app, una voce portata nel titolo, e com'è dopo.
        for (n, k) in [("file", AppKind::Files), ("testo", AppKind::Editor), ("documenti", AppKind::Documents), ("musica", AppKind::Music), ("browser", AppKind::Browser), ("griglia", AppKind::Griglia)] {
            let mut d = new(10);
            let id = d.open(k, None);
            d.settle();
            d.apri_cassetto(id);
            d.settle();
            shot(&mut d, &dir, &format!("barra_{n}"));
            let v = d.cassetto_view();
            let Some(a) = v.iter().find(|v| ["Copia", "Annulla", "Nuova finestra"].contains(&&*v.1)).map(|v| v.0) else { continue };
            d.pointer(a.cx(), a.cy());
            d.event(Event::Button { left: true, right: false, middle: false });
            let t = d.frame_of(id).unwrap();
            d.pointer(t.cx(), t.y + 60);
            d.pointer(t.x + 250, t.y + 20);
            shot(&mut d, &dir, &format!("barra_{n}_porta"));
            d.event(Event::Button { left: false, right: false, middle: false });
            d.settle();
            shot(&mut d, &dir, &format!("barra_{n}_posata"));
            if let Some(p) = d.cassetto_view().iter().find(|v| v.1 == "Segni e parole").map(|v| v.0) {
                d.click(p.cx(), p.cy());
            }
            shot(&mut d, &dir, &format!("barra_{n}_parole"));
            d.key(Key::Esc, Mods::NONE);
            d.settle();
            shot(&mut d, &dir, &format!("barra_{n}_dopo"));
        }
    }
    if want("sotto") {
        // Il posto sotto (il terminale di File): com'è, col bordo tirato, a tutta altezza; con l'ispettore.
        let mut d = new(10);
        let id = d.open(AppKind::Files, None);
        d.settle();
        d.key(Key::F(4), Mods::NONE);
        shot(&mut d, &dir, "sotto_file");
        let (b, _) = d.bordo_di(id, 2).unwrap();
        d.pointer(b.cx(), b.cy());
        shot(&mut d, &dir, "sotto_file_sopra");
        d.drag_mouse(b.cx(), b.cy(), b.cx(), b.cy() - 90);
        d.key(Key::Char('i'), Mods { ctrl: true, alt: true, ..Mods::NONE });
        shot(&mut d, &dir, "sotto_file_tirato");
        let (t, _) = d.bordo_di(id, 3).unwrap();
        d.double_click(t.x + 150, t.cy());
        shot(&mut d, &dir, "sotto_file_intero");
        println!("{:?}", d.bordo_di(id, 3));
        for (n, k) in [("impostazioni", AppKind::Settings), ("server", AppKind::Server), ("caratteri", AppKind::Fonts)] {
            let mut d = new(10);
            let id = d.open(k, None);
            if k == AppKind::Settings {
                let a = d.app_of(id).unwrap();
                haiku_desk::apps::settings::open_pane(unsafe { &mut *(a.as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::settings::Settings) }, haiku_desk::apps::settings::Pane::Quick);
            }
            d.settle();
            shot(&mut d, &dir, &format!("sotto_{n}"));
            d.key(Key::F(9), Mods::NONE);
            shot(&mut d, &dir, &format!("sotto_{n}_f9"));
        }
    }
    // La scheda di un servizio: WebDAV con la porta, il VPN che l'interruttore non accende ancora.
    for (n, svc) in [("server_servizio", "webdav"), ("server_vpn", "vpn")] {
        if want(n) {
            let mut d = new(10);
            let id = d.open(AppKind::Server, None);
            let a = d.app_of(id).unwrap();
            let sv = unsafe { &mut *(a.as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::server::Server) };
            let adm = sv.actor;
            for s in ["webdav", "vpn"] {
                let _ = sv.reg.set_enabled(&sv.acc, adm, s, true);
            }
            sv.pick(svc);
            shot(&mut d, &dir, &format!("desk_{n}"));
            // Finestra stretta: anche in fondo alla pagina.
            d.key(Key::End, Mods::NONE);
            snap(&mut d, &dir, &format!("desk_{n}_fondo"));
        }
    }
    // HaikuNet: un NAS in attesa di abbinamento e uno già abbinato (kernel finto).
    if want("server_haikunet") {
        use haiku_desk::net::{set_hnet, Hnet};
        fn pending() -> Option<(String, u32)> { Some(("Cantina".into(), 48_213)) }
        fn approve(_: u32) -> bool { true }
        fn reject() {}
        fn peers() -> Vec<String> { vec!["Studio".into(), "Casa al mare".into()] }
        fn remove(_: &str) -> bool { true }
        static H: Hnet = Hnet { pending, approve, reject, peers, remove };
        set_hnet(&H);
        let mut d = new(10);
        let id = d.open(AppKind::Server, None);
        let a = d.app_of(id).unwrap();
        let sv = unsafe { &mut *(a.as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::server::Server) };
        let adm = sv.actor;
        let _ = sv.reg.set_enabled(&sv.acc, adm, "haikunet", true);
        sv.pick("haikunet");
        shot(&mut d, &dir, "desk_server_haikunet");
    }
    for (n, pane, acc) in [("server_panoramica", 0usize, false), ("server_rete", 3usize, false), ("server_utenti", 8, true), ("server_condivisioni", 1, false)] {
        if want(n) {
            let mut d = new(10);
            let id = d.open(AppKind::Server, None);
            let a = d.app_of(id).unwrap();
            let sv = unsafe { &mut *(a.as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::server::Server) };
            sv.show(pane, acc);
            shot(&mut d, &dir, &format!("desk_{n}"));
            d.key(Key::End, Mods::NONE);
            snap(&mut d, &dir, &format!("desk_{n}_fondo"));
        }
    }
    if want("cancellati") {
        let mut d = new(10);
        haiku_desk::custodia::carica(&mut d.fs, Box::new(disco_copie::DiscoCopie::nuovo()));
        d.fs.empty_trash();
        let id = d.open(AppKind::Files, None);
        let t = d.fs.trash;
        files_of(&mut d, id).go(t);
        shot(&mut d, &dir, "desk_cancellati_offre");
        files_of(&mut d, id).vai_copie();
        for k in 1..6 {
            d.tick(d.now + k);
        }
        shot(&mut d, &dir, "desk_cancellati");
    }
    if want("server_riservata") {
        use haiku_desk::apps::server::{set_regole, Cancellato, Regole, Server};
        use haiku_server::Access;
        static R: Regole = Regole { cartelle: |_| vec![("Conti".into(), Some(vec![(1000, Access::ReadWrite), (1001, Access::Read)])), ("Vacanze".into(), None)], cambia: |_, _| true, spazio: |_, _| (31_400_000_000, 50_000_000_000), limita: |_, _, _| true, rimetti: |_, _| Ok(1), cerca: |_, _| Some(1), cancellati: |_| {
            static DATI: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if DATI.swap(true, std::sync::atomic::Ordering::Relaxed) {
                return None;
            }
            let c = |nome: &str, cartella, quando, byte| Cancellato { nome: nome.into(), cartella, quando, byte, copia: 1, file: (quando as u64, 0) };
            Some(vec![c("Compleanno di mamma.mp4", false, 480_000, 812_000_000), c("Estate/Grecia/Tramonto a Santorini.jpg", false, 401_000, 4_300_000), c("Vecchi conti", true, 300_000, 0)])
        } };
        set_regole(&R);
        let mut d = new(10);
        let id = d.open(AppKind::Server, None);
        let a = d.app_of(id).unwrap();
        let sv = unsafe { &mut *(a.as_mut() as *mut dyn haiku_desk::app::App as *mut Server) };
        sv.show(1, false);
        sv.apri_cartella(0);
        shot(&mut d, &dir, "server_riservata");
        for k in 1..3 {
            d.pointer(d.w / 2 + 60, d.h / 2);
            d.event(haiku_desk::input::Event::Wheel(-4));
            snap(&mut d, &dir, &format!("server_riservata_{k}"));
        }
        // I file cancellati.
        for z in [haiku_desk::apps::server::CERCA_C, haiku_desk::apps::server::RIMETTI] {
            for giu in 0..40 {
                let sv = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut Server) };
                if let Some(r) = sv.hit(z) {
                    if z == haiku_desk::apps::server::CERCA_C {
                        d.click(r.cx(), r.cy());
                    }
                    break;
                }
                d.pointer(d.w / 2 + 60, d.h / 2);
                d.event(haiku_desk::input::Event::Wheel(if giu < 20 { 5 } else { -1 }));
                snap(&mut d, &dir, "server_cancellati");
            }
        }
        d.event(haiku_desk::input::Event::Wheel(if h < 400 { -1 } else { -3 }));
        snap(&mut d, &dir, "server_cancellati");
        // Il limite di spazio di un utente.
        let sv = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut Server) };
        sv.show(8, false);
        snap(&mut d, &dir, "server_utenti");
        let sv = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut Server) };
        if let Some(r) = sv.hit(200) {
            d.click(r.cx(), r.cy());
        }
        for k in 0..3 {
            snap(&mut d, &dir, &format!("server_utente_{k}"));
            d.pointer(d.w / 2 + 60, d.h / 2);
            d.event(haiku_desk::input::Event::Wheel(-3));
        }
    }
    if want("desktop") {
        let mut d = new(10);
        let f = d.open(AppKind::Files, None);
        let p = d.open(AppKind::Photos, None);
        let (lw, lh) = (d.w, d.h);
        if lw >= 900 {
            d.set_frame(p, haiku_desk::geom::Rect::new(lw / 2 - 40, 60, lw / 2 - 20, lh * 6 / 10));
            d.set_frame(f, haiku_desk::geom::Rect::new(40, lh / 4, lw / 2 + 40, lh / 2));
        }
        d.pointer(lw / 2, lh - 40);
        shot(&mut d, &dir, "desk_desktop");
    }
    if want("scena_carattere") {
        let mut d = new(10);
        let cartella = d.fs.mkdirs(d.fs.docs, "Caratteri", 0);
        d.fs.add(cartella, "ComicNeue.ttf", haiku_desk::fs::Kind::Office(include_bytes!("../../fonts/ComicNeue/ComicNeue-Regular.ttf").to_vec()), 1, 0);
        use haiku_office::slides::{write_pptx_objects, Stile, SIGILLO};
        let (mut xml, mut zip) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
        let scelto = Stile { carattere: "Comic Neue", ..Stile::default() };
        let n = write_pptx_objects(&["Titolo in Comic Neue\nIl testo di sotto ha il carattere del tema: città, però".as_bytes()], &[b""], &[&[]], &[[scelto, Stile::default()]], &[0], SIGILLO, &mut xml, &mut zip).unwrap();
        let file = d.fs.add(d.fs.docs, "Prova.pptx", haiku_desk::fs::Kind::Office(zip[..n].to_vec()), 1, 0);
        d.open(AppKind::Scena, Some(file));
        d.settle();
        shot(&mut d, &dir, "scena_carattere");
    }
    if want("carta_carattere") {
        let mut d = new(10);
        let cartella = d.fs.mkdirs(d.fs.docs, "Caratteri", 0);
        d.fs.add(cartella, "ComicNeue.ttf", haiku_desk::fs::Kind::Office(include_bytes!("../../fonts/ComicNeue/ComicNeue-Regular.ttf").to_vec()), 1, 0);
        let testo = "@\u{ea00}\u{e400}@Scritto con il carattere di sempre.\n@\u{ef01}Comic Neue\u{e400}\u{ee01}Scritto con Comic Neue, installato: \u{e001}anche grassetto\u{e000} e città però.".replace("\u{ea00}\u{e400}@", "");
        let doc = d.fs.add(d.fs.docs, "Prova.hdoc", haiku_desk::fs::Kind::Rich(testo.into()), 1, 0);
        d.open(AppKind::Documents, Some(doc));
        d.settle();
        shot(&mut d, &dir, "carta_carattere");
    }
    if want("griglia_carattere") {
        let mut d = new(10);
        let cartella = d.fs.mkdirs(d.fs.docs, "Caratteri", 0);
        d.fs.add(cartella, "ComicNeue.ttf", haiku_desk::fs::Kind::Office(include_bytes!("../../fonts/ComicNeue/ComicNeue-Regular.ttf").to_vec()), 1, 0);
        let mut b = haiku_griglia::Book::new();
        let font = haiku_griglia::font_id(&mut b.fonts, "Comic Neue");
        b.put(0, 0, 0, "Carattere di sempre", Default::default());
        b.put(0, 1, 0, "Scritto con Comic Neue, città", haiku_griglia::Style { font, ..Default::default() });
        b.put(0, 2, 0, "1234.5", haiku_griglia::Style { font, bold: true, ..Default::default() });
        let data = haiku_griglia::file::write(&b, "Prova.xlsx").unwrap();
        let doc = d.fs.add(d.fs.docs, "Prova.xlsx", haiku_desk::fs::Kind::Office(data), 1, 0);
        d.open(AppKind::Griglia, Some(doc));
        d.settle();
        shot(&mut d, &dir, "griglia_carattere");
    }
    for (n, sel, testo, file) in [("caratteri_scritture", 1, "Ciao! 😀👨\u{200d}👩\u{200d}👧🇮🇹 中文 日本語 한글 שלום مرحبا Γειά Привет ★♥→", false), ("caratteri_simboli", 0, "", false), ("caratteri_cjk", 10, "", false), ("caratteri_file", 0, "", true)] {
        if want(n) {
            let mut d = new(10);
            let f = file.then(|| d.fs.add(d.fs.downloads, "Gelasio.ttf", haiku_desk::fs::Kind::Office(include_bytes!("../../fonts/Gelasio/Gelasio-Roman.ttf").to_vec()), 1, 0));
            let id = d.open(AppKind::Fonts, f);
            if !file {
                let a = d.app_of(id).unwrap();
                unsafe { &mut *(a.as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::fonts_view::FontsView) }.sel = sel;
            }
            d.type_text(testo);
            d.settle();
            shot(&mut d, &dir, n);
        }
    }
    if want("caratteri") || want("caratteri_corsivo") {
        let mut d = new(10);
        let id = d.open(AppKind::Fonts, None);
        let corsivo = want("caratteri_corsivo");
        let a = d.app_of(id).unwrap();
        let v = unsafe { &mut *(a.as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::fonts_view::FontsView) };
        v.sel = if corsivo { 7 } else { 1 };
        if corsivo {
            d.type_text("Una cartolina dal mare");
        }
        d.pointer(d.w * 7 / 8, d.h / 2);
        shot(&mut d, &dir, if corsivo { "caratteri_corsivo" } else { "caratteri" });
    }
    // Strumenti: lo stato vuoto (nessun sensore), poi i dati di prova pagina per pagina.
    for (n, pg) in [("strumenti", None), ("strumenti_posizione", Some(Pagina::Posizione)), ("strumenti_radio", Some(Pagina::Radio)), ("strumenti_bussola", Some(Pagina::Bussola)), ("strumenti_rete", Some(Pagina::Rete))] {
        if want(n) {
            let mut d = new(10);
            let id = d.open(AppKind::Tools, None);
            if let Some(pg) = pg {
                let a = d.app_of(id).unwrap();
                let t = unsafe { &mut *(a.as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::tools::Tools) };
                t.st.esempio();
                t.st.pagina = pg;
            }
            shot(&mut d, &dir, n);
        }
    }
    // Dischi: prima senza dischi (il sistema non li ha dati), poi quelli di prova: SSD, HDD, chiavetta, pool.
    if want("dischi_vuoto") {
        let mut d = new(10);
        d.open(AppKind::Disks, None);
        shot(&mut d, &dir, "dischi_vuoto");
    }
    if ["dischi", "dischi_coda", "dischi_nuova", "dischi_pool", "dischi_sblocca", "dischi_protezione", "dischi_spazio", "dischi_salute", "dischi_scorta", "dischi_veloce", "dischi_esce", "dischi_cambia", "dischi_pagina"].iter().any(|n| want(n)) {
        use haiku_desk::apps::dischi::{set_host, Host, ADDD, D_PROT, DISK, POOL, ROW, TOOL, VOLR};
        let host = Host { disks: haiku_disks::demo::disks, copies: |_, _, _| Ok(()), pool: haiku_disks::demo::pool, new_volume: |_, _, _, _| true, unlock: |_, p| p == "segreto", add_disk: |_, _| Ok(()), add_spare: |_, _| Ok(()), add_fast: |_, _| Ok(()), replace_disk: |_, _, _| Ok("0 persi".into()), protect: |_, _, _| Ok(()), limits: |_, _, _| Ok(()), names: |_, _| Ok(()), remove_disk: |_| Ok(()), keep_disk: || Ok(()), check: || Ok("0 errori".into()), cover: |_, _, _| Ok(None) };
        set_host(host);
        let ctrl = Mods { ctrl: true, ..Mods::NONE };
        if want("dischi") {
            let mut d = new(10);
            let id = d.open(AppKind::Disks, None);
            warm(&mut d);
            dclick(&mut d, id, ROW + 1);
            shot(&mut d, &dir, "dischi");
        }
        if want("dischi_coda") || want("dischi_nuova") {
            // La WD Red: una partizione nuova e l'eliminazione di quella che c'è, in coda.
            let mut d = new(10);
            let id = d.open(AppKind::Disks, None);
            warm(&mut d);
            dclick(&mut d, id, DISK + 1);
            d.key(Key::Down, Mods::NONE);
            d.key(Key::Char('n'), ctrl);
            type_in(&mut d, "Film");
            if want("dischi_nuova") {
                shot(&mut d, &dir, "dischi_nuova");
                // Su: il fuoco passa a «Formato», destra lo cambia; ancora su, la taglia.
                for k in [Key::Up, Key::Right, Key::Up, Key::Up] {
                    d.key(k, Mods::NONE);
                }
                shot(&mut d, &dir, "dischi_nuova_su");
            }
            if want("dischi_coda") {
                d.key(Key::Enter, Mods::NONE);
                warm(&mut d);
                dclick(&mut d, id, ROW);
                dclick(&mut d, id, TOOL + 2);
                d.pointer(d.w * 7 / 8, d.h / 2);
                shot(&mut d, &dir, "dischi_coda");
            }
        }
        if want("dischi_pool") || want("dischi_sblocca") {
            let mut d = new(10);
            let id = d.open(AppKind::Disks, None);
            warm(&mut d);
            dclick(&mut d, id, POOL);
            if want("dischi_pool") {
                shot(&mut d, &dir, "dischi_pool");
            }
            if want("dischi_sblocca") {
                dclick(&mut d, id, VOLR + 3);
                type_in(&mut d, "seg");
                shot(&mut d, &dir, "dischi_sblocca");
            }
        }
        if want("dischi_spazio") {
            let mut d = new(10);
            let id = d.open(AppKind::Disks, None);
            warm(&mut d);
            dclick(&mut d, id, POOL);
            for k in [Key::Down, Key::Down, Key::End] {
                d.key(k, Mods::NONE);
                warm(&mut d);
            }
            shot(&mut d, &dir, "dischi_spazio_volume");
            dclick(&mut d, id, haiku_desk::apps::dischi::LIMS);
            shot(&mut d, &dir, "dischi_spazio");
            dclick(&mut d, id, haiku_desk::apps::dischi::D_NO);
            // «Documenti» distingue ancora.
            warm(&mut d);
            for k in [Key::Up, Key::End] {
                d.key(k, Mods::NONE);
                warm(&mut d);
            }
            dclick(&mut d, id, haiku_desk::apps::dischi::NAMES);
            shot(&mut d, &dir, "dischi_nomi");
            dclick(&mut d, id, haiku_desk::apps::dischi::D_NO);
            warm(&mut d);
            d.key(Key::Up, Mods::NONE);
            warm(&mut d);
            d.key(Key::End, Mods::NONE);
            warm(&mut d);
            shot(&mut d, &dir, "dischi_copie_volume");
            dclick(&mut d, id, haiku_desk::apps::dischi::COPIES);
            shot(&mut d, &dir, "dischi_copie");
        }
        if want("dischi_protezione") {
            // Con un disco che manca la protezione non si cambia: pool di prova tutto sano.
            let sano = || {
                let mut p = haiku_disks::demo::pool();
                p.devs.iter_mut().for_each(|d| d.failed = false);
                p
            };
            set_host(Host { pool: sano, ..host });
            let mut d = new(10);
            let id = d.open(AppKind::Disks, None);
            warm(&mut d);
            dclick(&mut d, id, POOL);
            dclick(&mut d, id, haiku_desk::apps::dischi::PROT);
            shot(&mut d, &dir, "dischi_protezione");
            set_host(host);
        }
        if want("dischi_esce") {
            // Un disco esce dal pool in sottofondo: il pulsante serve a tenerlo.
            set_host(Host { pool: || {
                let mut p = haiku_disks::demo::pool();
                p.devs.iter_mut().for_each(|d| d.failed = false);
                p.devs[0].leaving = true;
                p.work = Some(haiku_disks::pool::Work { kind: haiku_disks::pool::WorkKind::Leave, percent: 62 });
                p
            }, ..host });
            let mut d = new(10);
            let id = d.open(AppKind::Disks, None);
            warm(&mut d);
            dclick(&mut d, id, POOL);
            shot(&mut d, &dir, "dischi_esce");
            set_host(host);
        }
        if want("dischi_cambia") {
            // Un volume passa a un'altra protezione in sottofondo.
            set_host(Host { pool: || {
                use haiku_disks::pool::{Protection, Work, WorkKind};
                let mut p = haiku_disks::demo::pool();
                p.devs.iter_mut().for_each(|d| d.failed = false);
                p.vols[1].to = Some(Protection::Parity(2));
                p.work = Some(Work { kind: WorkKind::Protect, percent: 27 });
                p
            }, ..host });
            let mut d = new(10);
            let id = d.open(AppKind::Disks, None);
            warm(&mut d);
            dclick(&mut d, id, POOL);
            shot(&mut d, &dir, "dischi_cambia");
            set_host(host);
        }
        if want("dischi_scorta") {
            // Un disco si è rotto, la scorta è entrata e si ricostruisce; una seconda scorta è pronta.
            let host = Host { pool: || {
                let mut p = haiku_disks::demo::pool();
                p.devs[3].failed = false;
                p.devs[3].rebuilding = true;
                p.devs.push(haiku_disks::pool::PoolDev { name: "WD Red 4 TB (5)".into(), spare: true, ..p.devs[0].clone() });
                p.work = Some(haiku_disks::pool::Work { kind: haiku_disks::pool::WorkKind::Rebuild, percent: 43 });
                p
            }, ..host };
            set_host(host);
            let mut d = new(10);
            let id = d.open(AppKind::Disks, None);
            warm(&mut d);
            dclick(&mut d, id, POOL);
            shot(&mut d, &dir, "dischi_scorta");
        }
        if want("dischi_veloce") {
            // Un SSD fa da memoria veloce dei dischi rotanti; prima, il foglio per aggiungerlo.
            let host = Host { disks: || {
                let mut v = haiku_disks::demo::disks();
                v.push(haiku_disks::demo::empty_ssd());
                v
            }, pool: || {
                let mut p = haiku_disks::demo::pool();
                p.devs.iter_mut().for_each(|d| (d.failed, d.slow) = (false, true));
                p
            }, ..host };
            set_host(host);
            let mut d = new(10);
            let id = d.open(AppKind::Disks, None);
            warm(&mut d);
            dclick(&mut d, id, POOL);
            dclick(&mut d, id, ADDD);
            dclick(&mut d, id, D_PROT);
            dclick(&mut d, id, D_PROT);
            shot(&mut d, &dir, "dischi_veloce_aggiungi");
            let host = Host { pool: || {
                let mut p = haiku_disks::demo::pool();
                p.devs.iter_mut().for_each(|d| (d.failed, d.slow) = (false, true));
                p.devs.push(haiku_disks::pool::PoolDev { name: "Samsung 990 EVO 1 TB".into(), bytes: 1_000_000_000_000, spare: true, fast: true, ..Default::default() });
                p
            }, ..host };
            set_host(host);
            let mut d = new(10);
            let id = d.open(AppKind::Disks, None);
            warm(&mut d);
            dclick(&mut d, id, POOL);
            shot(&mut d, &dir, "dischi_veloce");
            set_host(host);
        }
        set_host(host);
        if want("dischi_salute") {
            // HDD con qualche errore: il riquadro della salute, in fondo alla pagina.
            let mut d = new(10);
            let id = d.open(AppKind::Disks, None);
            warm(&mut d);
            dclick(&mut d, id, DISK + 1);
            // Il puntatore resta sul disco: si porta sulla pagina, poi si scorre.
            d.event(haiku_desk::input::Event::Motion(d.dw / 4, d.dh / 8));
            d.event(haiku_desk::input::Event::Wheel(-20));
            warm(&mut d);
            shot(&mut d, &dir, "dischi_salute");
        }
        if want("dischi_pagina") {
            // Finestra stretta (PSP, telefono): l'elenco dei dispositivi, poi la pagina del disco.
            let mut d = new(10);
            let id = d.open(AppKind::Disks, None);
            warm(&mut d);
            shot(&mut d, &dir, "dischi_elenco");
            dclick(&mut d, id, DISK);
            shot(&mut d, &dir, "dischi_pagina");
            // Con le frecce la riga scelta scorre in vista (la PSP mostra poche righe).
            for _ in 0..3 {
                d.key(Key::Down, Mods::NONE);
            }
            shot(&mut d, &dir, "dischi_giu");
        }
    }
    if want("dizionario") {
        let mut d = new(10);
        let id = d.open(AppKind::Dictionary, None);
        let a = d.app_of(id).unwrap();
        let dict = unsafe { &mut *(a.as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::dict::Dict) };
        dict.query = "ca".into();
        shot(&mut d, &dir, "dizionario");
    }
    if want("files") {
        for (v, name) in [(View::Icons, "icone"), (View::Compact, "compatta"), (View::List, "elenco"), (View::Columns, "colonne")] {
            let mut d = new(10);
            let id = d.open(AppKind::Files, None);
            let pics = d.fs.pictures;
            let first = d.fs.sorted(pics, haiku_desk::fs::Sort::Name, false)[2];
            {
                let f = files_of(&mut d, id);
                f.go(pics);
                f.set_view(v);
                if v != View::Icons {
                    f.info = v == View::List;
                }
            }
            let _ = first;
            d.key(Key::Right, Mods::NONE);
            d.key(Key::Right, Mods::NONE);
            d.key(Key::Right, Mods::NONE);
            d.zoom(id);
            shot(&mut d, &dir, &format!("desk_file_{}", name));
        }
        let mut d = new(10);
        let id = d.open(AppKind::Files, None);
        {
            let f = files_of(&mut d, id);
            f.toggle_split();
            f.set_view(View::List);
        }
        d.zoom(id);
        shot(&mut d, &dir, "desk_file_divisa");
        // Cestino con «Annulla» (GNOME), poi il menu del tasto destro sul vuoto.
        let mut d = new(10);
        let id = d.open(AppKind::Files, None);
        let pics = d.fs.pictures;
        files_of(&mut d, id).go(pics);
        d.zoom(id);
        d.key(Key::Down, Mods::NONE);
        d.key(Key::Delete, Mods::NONE);
        shot(&mut d, &dir, "desk_file_annulla");
        d.right(d.w * 3 / 4, d.h * 3 / 4);
        shot(&mut d, &dir, "desk_file_menu");
        // Albero di sistema (docs/system-tree.md): radice e casa con le cartelle tradotte.
        for (name, home) in [("radice", false), ("casa", true)] {
            let mut d = new(10);
            let id = d.open(AppKind::Files, None);
            let dir_id = if home { d.fs.home } else { 0 };
            files_of(&mut d, id).go(dir_id);
            files_of(&mut d, id).set_view(View::Icons);
            d.zoom(id);
            shot(&mut d, &dir, &format!("desk_file_{}", name));
        }
    }
    if want("photos") {
        let mut d = new(10);
        let id = d.open(AppKind::Photos, None);
        d.zoom(id);
        shot(&mut d, &dir, "desk_foto");
        // Vista Album (Alt+2): copertine delle cartelle.
        let alt = Mods { alt: true, ..Mods::NONE };
        d.key(Key::Char('2'), alt);
        shot(&mut d, &dir, "desk_foto_album");
        d.key(Key::Char('1'), alt);
        for c in "mare".chars() {
            d.key(Key::Char(c), Mods::NONE);
        }
        shot(&mut d, &dir, "desk_foto_cerca");
        d.key(Key::Esc, Mods::NONE);
        {
            let ph = d.app_of(id).unwrap();
            let ph = unsafe { &mut *(ph.as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::photos::Photos) };
            let fsr: *const haiku_desk::fs::Fs = &d.fs;
            let fs = unsafe { &*fsr };
            let l = ph.photos(fs);
            ph.show(*l.iter().skip(3).find(|&&i| matches!(fs.node(i).kind, haiku_desk::fs::Kind::Image { .. })).unwrap());
        }
        // Visore come Loupe: proprietà (F9) e regolazioni.
        d.key(Key::F(9), Mods::NONE);
        d.key(Key::Char('.'), Mods::NONE);
        shot(&mut d, &dir, "desk_foto_visore");
        {
            let ph = d.app_of(id).unwrap();
            let ph = unsafe { &mut *(ph.as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::photos::Photos) };
            (ph.info, ph.editing, ph.look, ph.contrast, ph.saturation) = (false, true, 2, 150, 100);
        }
        shot(&mut d, &dir, "desk_foto_editor");
        // Canc: nel Cestino, avviso con «Annulla».
        d.key(Key::Delete, Mods::NONE);
        shot(&mut d, &dir, "desk_foto_cestino");
    }
    if want("scelta") {
        // Scelta multipla: in File (icone ed elenco) e in Foto, coi comandi in basso.
        let ctrl = Mods { ctrl: true, ..Mods::NONE };
        for (v, n) in [(View::Icons, "scelta_icone"), (View::List, "scelta_elenco")] {
            let mut d = new(12);
            let id = d.open(AppKind::Files, None);
            d.settle();
            let docs = d.fs.docs;
            let f = files_of(&mut d, id);
            f.go(docs);
            f.set_view(v);
            shot(&mut d, &dir, n);
            let w: Vec<_> = d.fs.sorted(docs, haiku_desk::fs::Sort::Name, false)[1..4].iter().map(|&i| files_of(&mut d, id).cell(i).unwrap()).collect();
            for (k, r) in w.iter().enumerate() {
                d.mods = if k > 0 { ctrl } else { Mods::NONE };
                d.click(r.cx(), r.y + 10);
                d.mods = Mods::NONE;
            }
            shot(&mut d, &dir, n);
        }
        let mut d = new(12);
        d.open(AppKind::Photos, None);
        shot(&mut d, &dir, "scelta_foto");
        d.key(Key::Char('a'), ctrl);
        shot(&mut d, &dir, "scelta_foto_tutte");
    }
    if want("gettoni") {
        // Filtri a gettone nella Cerca: Posta, File, Foto, Contatti.
        let ctrl = Mods { ctrl: true, ..Mods::NONE };
        for (k, n, giu, scrivi) in [(AppKind::Mail, "gettoni_posta", 1, "giu"), (AppKind::Files, "gettoni_file", 1, "imma"), (AppKind::Photos, "gettoni_foto", 2, "nove"), (AppKind::Contacts, "gettoni_contatti", 2, "")] {
            let mut d = new(12);
            let f = d.fs.lookup(d.fs.downloads, "Amici.vcf").filter(|_| k == AppKind::Contacts);
            d.open(k, f);
            shot(&mut d, &dir, n);
            d.key(Key::Char('f'), ctrl);
            shot(&mut d, &dir, &format!("{n}_1"));
            for _ in 0..giu {
                d.key(Key::Down, Mods::NONE);
            }
            d.key(Key::Enter, Mods::NONE);
            shot(&mut d, &dir, n);
            d.type_text(scrivi);
            shot(&mut d, &dir, &format!("{n}_2"));
            d.key(Key::Down, Mods::NONE);
            d.key(Key::Enter, Mods::NONE);
            shot(&mut d, &dir, &format!("{n}_3"));
        }
    }
    if want("sezioni") {
        // Lato a pagine e sezioni: Testo (indice, trovati), Carta, File con sezioni piegate, Anteprima, Gestionale.
        let mut d = new(12);
        let f = d.fs.all_of(d.fs.home, |k| matches!(k, haiku_desk::fs::Kind::Code(_))).first().copied();
        d.open(AppKind::Editor, f);
        d.settle();
        d.frame(&mut vec![0; (d.dw * d.dh) as usize], d.dw as usize);
        d.key(Key::F(9), Mods::NONE);
        shot(&mut d, &dir, "sezioni_testo");
        d.key(Key::Char('f'), Mods { ctrl: true, ..Mods::NONE });
        d.type_text("let");
        d.settle();
        shot(&mut d, &dir, "sezioni_testo_trovati");
        let mut d = new(12);
        d.open(AppKind::Documents, None);
        for (n, t) in [('1', "Il viaggio"), ('0', "Si parte da casa la mattina presto."), ('2', "La strada"), ('0', "Tre ore di mare e una di bosco."), ('2', "L'arrivo"), ('1', "Il ritorno"), ('0', "Più lento.")] {
            d.key(Key::Char(n), Mods { ctrl: true, ..Mods::NONE });
            d.type_text(t);
            d.key(Key::Enter, Mods::NONE);
        }
        d.settle();
        d.frame(&mut vec![0; (d.dw * d.dh) as usize], d.dw as usize);
        d.key(Key::F(9), Mods::NONE);
        shot(&mut d, &dir, "sezioni_carta");
        let mut d = new(12);
        let id = d.open(AppKind::Files, None);
        shot(&mut d, &dir, "sezioni_file");
        for n in ["Recenti", "Cerca"] {
            let r = unsafe { &*(d.app_of(id).unwrap().as_ref() as *const dyn haiku_desk::app::App as *const haiku_desk::apps::files::Files) }.lato.testa(n);
            if let Some(r) = r {
                d.click(r.cx(), r.cy());
                d.settle();
                shot(&mut d, &dir, &format!("sezioni_file_{n}"));
            }
        }
        let mut d = new(12);
        let f = d.fs.lookup(d.fs.docs, "Negozio.hbase");
        d.open(AppKind::Base, f);
        shot(&mut d, &dir, "sezioni_gestionale");
        let mut d = new(12);
        let f = d.fs.lookup(d.fs.downloads, "manuale.pdf");
        d.open(AppKind::Preview, f);
        d.settle();
        d.frame(&mut vec![0; (d.dw * d.dh) as usize], d.dw as usize);
        d.key(Key::F(9), Mods::NONE);
        shot(&mut d, &dir, "sezioni_anteprima");
    }
    if want("anteprime") {
        // Elenco con anteprima e tre colonne: Posta, poi la scelta, la riga tirata di lato, il biglietto.
        let mut d = new(12);
        let id = d.open(AppKind::Mail, None);
        d.settle();
        d.key(Key::Down, Mods::NONE);
        shot(&mut d, &dir, "anteprime_posta");
        let r = d.righe_di_lato(id);
        if r.len() > 2 {
            if d.ingressi.tocco {
                let (x, y) = (r[2].cx(), r[2].cy());
                let dito = |left| haiku_desk::input::Event::Button { left, right: false, middle: false };
                d.pointer(x, y);
                d.event(dito(true));
                for k in 1..=4 {
                    d.pointer(x - 40 * k, y);
                    d.tick(d.now + 16);
                    if k != 3 {
                        shot(&mut d, &dir, &format!("anteprime_posta_tira{k}"));
                    }
                }
                d.event(dito(false));
                d.settle();
            } else {
                d.mods = Mods { ctrl: true, ..Mods::NONE };
                d.click(r[2].cx(), r[2].cy());
                d.mods = Mods::NONE;
                shot(&mut d, &dir, "anteprime_posta_scelta");
                d.key(Key::Char('e'), Mods::NONE);
                d.settle();
            }
            shot(&mut d, &dir, "anteprime_posta_fatto");
        }
        messaggi_di_prova();
        let mut d = new(12);
        d.open(AppKind::Messages, None);
        shot(&mut d, &dir, "anteprime_messaggi");
        d.key(Key::Down, Mods::NONE);
        d.key(Key::Enter, Mods::NONE);
        shot(&mut d, &dir, "anteprime_messaggi_1");
        let mut d = new(12);
        d.open(AppKind::Phone, None);
        shot(&mut d, &dir, "anteprime_telefono");
        let mut d = new(12);
        let f = d.fs.lookup(d.fs.downloads, "Amici.vcf");
        d.open(AppKind::Contacts, f);
        d.settle();
        d.key(Key::Down, Mods::NONE);
        shot(&mut d, &dir, "anteprime_contatti");
        // Più stretta: due colonne, le cartelle si aprono sopra.
        if !d.ingressi.tocco && d.w > 1000 {
            let mut d = new(12);
            let id = d.open(AppKind::Mail, None);
            d.set_frame(id, haiku_desk::geom::Rect::new(100, 80, 700, 560));
            d.settle();
            d.key(Key::Down, Mods::NONE);
            shot(&mut d, &dir, "anteprime_posta_due");
            d.set_frame(id, haiku_desk::geom::Rect::new(100, 80, 480, 560));
            shot(&mut d, &dir, "anteprime_posta_una");
        }
    }
    if want("testate") {
        // Testata di una persona o di una cosa: Contatti, Telefono, Messaggi aperti in testa, l'album di Musica.
        let mut d = new(12);
        let f = d.fs.lookup(d.fs.downloads, "Amici.vcf");
        d.open(AppKind::Contacts, f);
        shot(&mut d, &dir, "testate_contatti");
        if d.w < 500 {
            // Foglio stretto: la prima riga apre la persona.
            d.click(120, if d.h < 400 { 84 } else { 143 });
        }
        shot(&mut d, &dir, "testate_contatti");
        let mut d = new(12);
        let id = d.open(AppKind::Phone, None);
        shot(&mut d, &dir, "testate_telefono1");
        for k in [1, 0] {
            if let Some(r) = d.righe_di_lato(id).get(k).copied() {
                d.click(r.cx(), r.cy());
            }
            shot(&mut d, &dir, &format!("testate_telefono{k}"));
        }
        messaggi_di_prova();
        let mut d = new(12);
        d.open(AppKind::Messages, None);
        d.settle();
        d.key(Key::Down, Mods::NONE);
        d.key(Key::Enter, Mods::NONE);
        d.settle();
        d.key(Key::Char('i'), Mods { ctrl: true, ..Mods::NONE });
        shot(&mut d, &dir, "testate_messaggi");
        let mut d = new(12);
        d.open(AppKind::Music, None);
        shot(&mut d, &dir, "testate_musica");
        d.key(Key::Right, Mods::NONE);
        d.key(Key::Enter, Mods::NONE);
        shot(&mut d, &dir, "testate_musica");
    }
    if want("conversazione") {
        // Bolle su misura e il campo che cresce: vuoto, una riga, tre righe, più di sei.
        let c = "C\t1\t0\t1\t0\t0\t1\t0\tGiulia\taa11bb22\t-\t-\t-\t-\t\t0\t0\t\n";
        let m = |mine: u8, t: &str| format!("M\t{mine}\t{}\t1\t{t}\n", 1_000_000);
        haiku_desk::messaggi_dati::put(["S\t1\t16\t1\t0\t0\t5\t0\t1\n", c].concat() + &[
            m(0, "Ci vediamo alle dieci?"), m(1, "Sì, porto io lo schermo"), m(0, "Perfetto"), m(0, "Allora prendo le sedie da mia sorella e qualcosa da bere, così non dobbiamo fermarci per strada"),
            m(0, "\u{5}luogo\u{5}Cinema all'aperto\u{5}via Roma 12, ore 21"), m(1, "Ok"), m(1, "Ci sono"),
        ].concat());
        let mut d = new(12);
        d.open(AppKind::Messages, None);
        shot(&mut d, &dir, "conversazione_1");
        d.key(Key::Down, Mods::NONE);
        d.key(Key::Enter, Mods::NONE);
        shot(&mut d, &dir, "conversazione_1");
        d.type_text("E anche due sedie");
        shot(&mut d, &dir, "conversazione_2");
        d.type_text(", che l'ultima volta non bastavano e siamo rimasti in piedi per tutto il film, te lo ricordi? Io porto anche una coperta");
        shot(&mut d, &dir, "conversazione_3");
        for r in ["", "uno", "due", "tre", "quattro", "cinque", "sei"] {
            d.key(Key::Enter, Mods { shift: true, ..Mods::NONE });
            d.type_text(r);
        }
        shot(&mut d, &dir, "conversazione_4");
    }
    if want("accanto") {
        // Strumenti accanto alla scelta: Carta, Appunti, Scena.
        let su = Mods { shift: true, ..Mods::NONE };
        let mut d = new(12);
        d.open(AppKind::Documents, None);
        d.settle();
        d.type_text("Sono ottanta bobine girate tra il 1961 e il 1979, quasi tutte senza sonoro. Le scatole portano solo una data e un nome, e per questo il primo lavoro è stato mettere in ordine i volti.");
        d.settle();
        d.key(Key::Home, Mods::NONE);
        d.key(Key::Up, Mods::NONE);
        (0..5).for_each(|_| d.key(Key::Right, Mods::NONE));
        (0..43).for_each(|_| d.key(Key::Right, su));
        d.key(Key::Char('i'), Mods { ctrl: true, ..Mods::NONE });
        shot(&mut d, &dir, "accanto_carta");
        let mut d = new(12);
        d.open(AppKind::Notes, None);
        d.settle();
        d.key(Key::Char('n'), Mods { ctrl: true, ..Mods::NONE });
        d.settle();
        d.key(Key::End, Mods { ctrl: true, ..Mods::NONE });
        d.type_text("La prima bobina è di mio nonno");
        (0..9).for_each(|_| d.key(Key::Left, su));
        d.key(Key::Char('b'), Mods { ctrl: true, ..Mods::NONE });
        shot(&mut d, &dir, "accanto_appunti");
        let mut d = new(12);
        d.open(AppKind::Scena, None);
        d.settle();
        d.type_text("Le bobine di famiglia");
        (0..11).for_each(|_| d.key(Key::Left, su));
        shot(&mut d, &dir, "accanto_scena");
    }
    if want("stretta") {
        // La barra di Carta quando non ci sta: gli altri strumenti sotto i tre puntini.
        let mut d = new(12);
        let id = d.open(AppKind::Documents, None);
        if d.w > 1000 {
            d.set_frame(id, haiku_desk::geom::Rect::new(d.w / 4, 60, 400, 460));
        }
        d.settle();
        d.type_text("Il laboratorio apre alle nove.");
        d.settle();
        shot(&mut d, &dir, "stretta");
        // SAFETY: il foglio davanti è Carta.
        let c = unsafe { &mut *(&mut *d.wins.last_mut().unwrap().app as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::documents::Documents) };
        c.c.act(55);
        d.settle();
        shot(&mut d, &dir, "stretta_aperta");
    }
    if want("versioni") {
        use haiku_desk::fs::Kind;
        // Il filo delle versioni in Carta, Testo e Griglia, il confronto, e quello fra due file.
        let mut d = new(12);
        let (docs, ora) = (d.fs.docs, d.now_min());
        let sempre = [
            "ARelazione sul laboratorio", "@", "@Il laboratorio di stampa apre tutte le mattine alle nove e chiude alle sei. Le bobine si preparano la sera prima, così la mattina si comincia subito.",
            "BChe cosa serve", "@Tre bobine di carta, due di cartone e il colore nero per tutta la settimana.", "@Il magazzino risponde entro un giorno.",
            "BChi viene", "@Lunedì e martedì la scuola media, venti ragazzi per volta.", "@Mercoledì chi si è iscritto dal sito.", "@Giovedì è chiuso per le pulizie.", "@Venerdì la biblioteca porta i libri da rilegare.",
            "BDopo", "@Le prove restano appese una settimana, poi vanno in archivio.",
        ];
        let mut testi: Vec<Vec<String>> = vec![sempre[..3].iter().map(|s| s.to_string()).collect()];
        testi.push(sempre[..6].iter().map(|s| s.to_string()).collect());
        testi.push(sempre.iter().map(|s| s.to_string()).collect());
        let mut v = testi[2].clone();
        v[2] = v[2].replace("alle sei", "alle sette").replace("la sera prima", "il pomeriggio prima");
        testi.push(v.clone());
        v[4] = "@Quattro bobine di carta, due di cartone e il colore nero per tutta la settimana.".into();
        v.insert(5, "@\u{E001}Da ordinare:\u{E000} il cartone, che è quasi finito.".into());
        v.remove(9);
        testi.push(v);
        let f = d.fs.add(docs, "Relazione sul laboratorio.hdoc", Kind::Rich(testi[4].join("\n")), 900, ora);
        for (t, fa) in testi.iter().zip([1500, 190, 150, 38]) {
            d.fs.seals.push((f, ora - fa, Kind::Rich(t.join("\n"))));
        }
        let id = d.open(AppKind::Documents, Some(f));
        d.settle();
        let maiusc = Mods { ctrl: true, shift: true, ..Mods::NONE };
        d.key(Key::Char('S'), maiusc);
        shot(&mut d, &dir, "versioni");
        d.key(Key::Left, Mods::NONE);
        d.key(Key::Left, Mods::NONE);
        shot(&mut d, &dir, "versioni_prima");
        d.key(Key::Right, Mods::NONE);
        d.key(Key::Char('c'), Mods::NONE);
        shot(&mut d, &dir, "versioni_confronto");
        d.key(Key::Enter, Mods::NONE);
        shot(&mut d, &dir, "versioni_pezzo");
        d.close(id);
        let rs = |n: u32, x: &str| {
            let mut s = String::from("//! Le bobine del laboratorio.\nuse std::collections::BTreeMap;\n\n");
            for i in 0..n {
                s += &format!("/// Passo {i}.\nfn passo_{i}(v: &mut Vec<u32>) {{\n    v.push({i});\n    v.sort();\n}}\n\n");
            }
            s + x
        };
        let vecchio = rs(6, "fn main() {\n    let mut v = Vec::new();\n    passo_0(&mut v);\n    println!(\"{}\", v.len());\n}\n");
        let nuovo = vecchio.replace("    v.push(2);\n", "    v.push(2 * v.len() as u32);\n    v.dedup();\n").replace("println!(\"{}\", v.len())", "println!(\"{} bobine\", v.len())").replace("use std::collections::BTreeMap;\n", "");
        let f = d.fs.add(docs, "bobine.rs", Kind::Code(nuovo.clone()), 900, ora);
        let g = d.fs.add(docs, "bobine-vecchio.rs", Kind::Code(vecchio.clone()), 900, ora - 3000);
        d.fs.seals.push((f, ora - 60, Kind::Code(vecchio)));
        let id = d.open(AppKind::Editor, Some(f));
        d.settle();
        d.key(Key::Char('S'), maiusc);
        shot(&mut d, &dir, "versioni_testo");
        d.key(Key::Char('c'), Mods::NONE);
        shot(&mut d, &dir, "versioni_testo_confronto");
        d.close(id);
        d.confronta(g, f);
        d.settle();
        shot(&mut d, &dir, "versioni_due_file");
    }
    if want("codice") {
        // Il margine del codice: che cosa è cambiato, le parti che si piegano, prima e dopo il passaggio.
        let mut d = new(12);
        let f = d.fs.search(0, "haiku.js", 1)[0];
        d.open(AppKind::Editor, Some(f));
        d.settle();
        (0..7).for_each(|_| _ = d.key(Key::Down, Mods::NONE));
        d.key(Key::End, Mods::NONE);
        d.key(Key::Enter, Mods::NONE);
        d.type_text("    console.log(parola);");
        d.settle();
        let a = d.wins.last().map(|w| w.frame).unwrap();
        d.pointer(a.x + 20, a.y + 40 + 4 + 20 * 13 + 9);
        d.settle();
        shot(&mut d, &dir, "codice1");
        d.menu_action(haiku_desk::apps::iso::APP_IDS + 23);
        d.settle();
        shot(&mut d, &dir, "codice2");
    }
    if want("prova") {
        // Un programma fermo a un punto di sosta: console, valori, un'espressione provata; poi lo sbaglio.
        let mut d = new(12);
        let f = d.fs.search(0, "haiku.js", 1)[0];
        let id = d.open(AppKind::Editor, Some(f));
        d.settle();
        let ctrl = Mods { ctrl: true, ..Mods::NONE };
        (0..16).for_each(|_| _ = d.key(Key::Down, Mods::NONE));
        d.key(Key::Char('b'), ctrl);
        d.key(Key::F(5), Mods::NONE);
        d.settle();
        d.key(Key::F(5), Mods::NONE);
        d.settle();
        shot(&mut d, &dir, "prova1");
        if let Some(r) = d.prova_zona(id, "1/versi") {
            d.click(r.x + 12, r.cy());
        }
        d.key(Key::F(11), Mods::NONE);
        if let Some(r) = d.prova_campo(id) {
            d.click(r.cx(), r.cy());
        }
        for t in ["parola.length * 2", "versi.map(v => v.length)", "sillaba"] {
            d.type_text(t);
            d.key(Key::Enter, Mods::NONE);
        }
        d.settle();
        shot(&mut d, &dir, "prova2");
        d.key(Key::Esc, Mods::NONE);
        d.key(Key::Char('b'), ctrl);
        d.menu_action(haiku_desk::apps::iso::APP_IDS + 42);
        d.type_text("errore.qui();");
        d.settle();
        shot(&mut d, &dir, "prova3");
        d.key(Key::F(5), Mods::NONE);
        d.settle();
        shot(&mut d, &dir, "prova4");
    }
    if want("divisa") {
        // L'opera divisa: due punti dello stesso codice, due documenti di Carta, i conti accanto e uno sotto l'altro.
        use haiku_desk::fs::Kind;
        let mezzo = Mods { ctrl: true, alt: true, ..Mods::NONE };
        let calma = |d: &mut Desk| { let t = d.now; (1..14).for_each(|i| _ = d.tick(t + i * 60)) };
        let mut d = new(12);
        let f = d.fs.search(0, "main.rs", 1)[0];
        d.open(AppKind::Editor, Some(f));
        d.settle();
        d.key(Key::Char('d'), mezzo);
        d.settle();
        d.key(Key::F(6), Mods::NONE);
        d.key(Key::End, Mods { ctrl: true, ..Mods::NONE });
        d.type_text("// in fondo\n");
        calma(&mut d);
        shot(&mut d, &dir, "divisa_testo");
        let (docs, ora) = (d.fs.docs, d.now_min());
        let mut d = new(12);
        for (n, t) in [("Relazione.hdoc", "ARelazione di fine anno\n`Anna Bianchi\n@\nBIn breve\n@Il laboratorio ha aperto a marzo, coi primi dodici iscritti. A dicembre sono quarantuno, e i turni non bastano più.\n@\nBCosa serve\n@Un secondo tavolo, due lampade e una persona in più il giovedì."), ("Appunti riunione.hdoc", "AAppunti riunione\n`12 dicembre\n@\n@Marco: il tavolo c'è già, è in magazzino.\n@Lucia: per il giovedì può venire Paolo.\n@\nBDa decidere\n@Le lampade: nuove o usate?")] {
            let f = d.fs.add(docs, n, Kind::Rich(t.into()), t.len() as u64, ora);
            d.open(AppKind::Documents, Some(f));
            d.settle();
        }
        d.key(Key::Char('d'), mezzo);
        d.settle();
        shot(&mut d, &dir, "divisa_carta1");
        d.menu_action(3041);
        d.settle();
        shot(&mut d, &dir, "divisa_carta2");
        // Stretta: la riga degli strumenti resta sopra alle due metà; dal titolo si cambia documento.
        d.wins.last_mut().unwrap().frame.w = 560;
        d.settle();
        shot(&mut d, &dir, "divisa_carta3");
        if let Some((m, ..)) = d.wins.last().map(|w| w.id).and_then(|id| d.divisa_di(id)) {
            d.click(m[0].x + 40, m[0].y + 10);
            calma(&mut d);
            shot(&mut d, &dir, "divisa_carta4");
        }
        let mut d = new(12);
        let mut t = String::from("Mese,Entrate,Uscite,Resta\n");
        (1..=40).for_each(|k| t += &format!("Mese {k},{},{},=B{}-C{}\n", 900 + k * 7, 640 + k * 5 % 90, k + 1, k + 1));
        t += "Totale,=SUM(B2:B41),=SUM(C2:C41),=B42-C42\n";
        let f = d.fs.add(docs, "Conti.csv", Kind::Office(t.into_bytes()), 900, ora);
        d.open(AppKind::Griglia, Some(f));
        d.settle();
        d.key(Key::Char('d'), mezzo);
        d.menu_action(47);
        d.settle();
        d.key(Key::F(6), Mods::NONE);
        d.key(Key::End, Mods { ctrl: true, ..Mods::NONE });
        calma(&mut d);
        shot(&mut d, &dir, "divisa_griglia");
    }
    if want("commenti") {
        // I commenti di Carta: a riposo, uno aperto, uno che si scrive, la pagina del lato.
        use haiku_desk::fs::Kind;
        let mut d = new(12);
        let (docs, ora) = (d.fs.docs, d.now_min());
        let voce = |chi: &str, fa: u32, t: &str| format!("{chi}\u{E401}{}\u{E401}{t}", ora - fa);
        let t = format!(
            "ANapoli a passo ridotto\n`Appunti per il documentario\n@\n@Dai \u{E301}{}\u{E403}{}\u{E400}\u{E201}materiali girati in casa\u{E200} nasce tutto il racconto: compleanni, gite, la prima neve sul Vesuvio. Sono bobine da otto millimetri, senza suono, quasi sempre senza una data.\n@\nBChi parla\n@Tre voci: chi ha girato, chi è stato ripreso e chi ha ritrovato le bobine. \u{E302}{}\u{E400}\u{E202}Le interviste\u{E200} si fanno nelle case, davanti al proiettore acceso.\n@\nBI luoghi\n@Il porto, la funicolare, il cortile di via Foria.",
            voce("Anna", 190, "Aggiungerei l'anno dei primi rulli."), voce("Marco", 2, "Sulla scatola c'è scritto 1961."), voce("Marco", 1500, "Quante? Io ne farei cinque, non di più.")
        );
        let f = d.fs.add(docs, "Napoli a passo ridotto.hdoc", Kind::Rich(t), 900, ora);
        d.open(AppKind::Documents, Some(f));
        d.settle();
        shot(&mut d, &dir, "commenti");
        let nota = Mods { ctrl: true, alt: true, ..Mods::NONE };
        let calma = |d: &mut Desk| { let t = d.now; (1..12).for_each(|i| _ = d.tick(t + i * 40)) };
        (0..3).for_each(|_| _ = d.key(Key::Down, Mods::NONE));
        (0..8).for_each(|_| _ = d.key(Key::Right, Mods::NONE));
        d.key(Key::Char('m'), nota);
        calma(&mut d);
        d.key(Key::Esc, Mods::NONE);
        shot(&mut d, &dir, "commenti_aperto");
        d.key(Key::Esc, Mods::NONE);
        calma(&mut d);
        (0..4).for_each(|_| _ = d.key(Key::Right, Mods { ctrl: true, shift: true, ..Mods::NONE }));
        shot(&mut d, &dir, "commenti_scelta");
        d.key(Key::Esc, Mods::NONE);
        d.key(Key::Down, Mods::NONE);
        d.key(Key::Char('m'), nota);
        calma(&mut d);
        d.type_text("Manca chi le ha donate: la famiglia Russo, credo. Lo chiedo a mia zia.");
        shot(&mut d, &dir, "commenti_scrivi");
        d.key(Key::Enter, Mods::NONE);
        d.key(Key::F(9), Mods::NONE);
        d.menu_action(haiku_desk::apps::iso::APP_IDS + 994);
        calma(&mut d);
        shot(&mut d, &dir, "commenti_lato");
        // Sulla cella di Griglia e sulle parole di Scena: a riposo, aperto, mentre si scrive.
        let mut d = new(12);
        let docs = d.fs.docs;
        let commenta = |d: &mut Desk, t: &str| {
            d.key(Key::Char('m'), nota);
            calma(d);
            d.type_text(t);
        };
        let conti = "Spese della casa,Costo\nAffitto,650\nLuce,48\nGas,40\nSpesa,310\nTotale,=SUM(B2:B5)\n";
        let f = d.fs.add(docs, "Casa.csv", Kind::Office(conti.as_bytes().to_vec()), 900, ora);
        d.open(AppKind::Griglia, Some(f));
        d.settle();
        for (giu, destra, t) in [(2, 1, "Bolletta di novembre, manca dicembre."), (2, 0, "Dividiamo in tre?")] {
            (0..giu).for_each(|_| _ = d.key(Key::Down, Mods::NONE));
            (0..destra).for_each(|_| _ = d.key(Key::Right, Mods::NONE));
            commenta(&mut d, t);
            d.key(Key::Enter, Mods::NONE);
            d.key(Key::Esc, Mods::NONE);
            d.key(Key::Esc, Mods::NONE);
            calma(&mut d);
        }
        d.key(Key::Home, Mods { ctrl: true, ..Mods::NONE });
        d.settle();
        shot(&mut d, &dir, "commenti_griglia");
        sample(&d, &dir, "Casa.xlsx", "commenti.xlsx");
        d.menu_action(1220);
        calma(&mut d);
        shot(&mut d, &dir, "commenti_griglia_aperto");
        commenta(&mut d, "Arriva a gennaio, la aggiungo io.");
        shot(&mut d, &dir, "commenti_griglia_scrivi");
        let mut d = new(12);
        d.open(AppKind::Scena, None);
        d.settle();
        d.type_text("Napoli a passo ridotto");
        d.key(Key::Enter, Mods::NONE);
        d.type_text("Un film di famiglia");
        d.key(Key::Char('m'), Mods { ctrl: true, ..Mods::NONE });
        d.type_text("Chi parla");
        d.key(Key::Enter, Mods::NONE);
        for t in ["Chi ha girato i rulli", "Chi è stato ripreso", "Chi li ha ritrovati"] {
            d.type_text(t);
            d.key(Key::Enter, Mods::NONE);
        }
        d.key(Key::Backspace, Mods::NONE);
        d.key(Key::Up, Mods::NONE);
        d.key(Key::Home, Mods::NONE);
        (0..11).for_each(|_| _ = d.key(Key::Right, Mods::NONE));
        (0..8).for_each(|_| _ = d.key(Key::Right, Mods { shift: true, ..Mods::NONE }));
        commenta(&mut d, "Qui metterei una foto della zia.");
        d.key(Key::Enter, Mods::NONE);
        d.settle();
        calma(&mut d);
        shot(&mut d, &dir, "commenti_scena_aperto");
        sample(&d, &dir, "Senza titolo.pptx", "commenti.pptx");
        d.key(Key::Esc, Mods::NONE);
        d.key(Key::Esc, Mods::NONE);
        calma(&mut d);
        shot(&mut d, &dir, "commenti_scena");
    }
    if want("inizio") {
        // L'inizio di Carta, Griglia e Scena, coi loro ultimi; poi un modello aperto.
        for (k, n) in [(AppKind::Documents, "carta"), (AppKind::Griglia, "griglia"), (AppKind::Scena, "scena")] {
            let mut d = new(12);
            for j in [2, 3] {
                d.avvia(k);
                d.settle();
                shot(&mut d, &dir, &format!("inizio_{n}{j}"));
                (0..j).for_each(|_| _ = d.key(Key::Right, Mods::NONE));
                d.key(Key::Enter, Mods::NONE);
                d.settle();
                d.type_text("1");
                d.key(Key::Enter, Mods::NONE);
                d.settle();
                let id = d.wins.last().unwrap().id;
                d.close(id);
                d.settle();
            }
            d.avvia(k);
            d.settle();
            shot(&mut d, &dir, &format!("inizio_{n}"));
            d.key(Key::Right, Mods::NONE);
            shot(&mut d, &dir, &format!("inizio_{n}_scelto"));
            d.key(Key::Enter, Mods::NONE);
            d.settle();
            shot(&mut d, &dir, &format!("inizio_{n}_modello"));
            if k == AppKind::Documents {
                // Tutto scelto: gli strumenti restano sotto l'intestazione, col testo che le scorre dietro.
                d.key(Key::Char('a'), Mods { ctrl: true, ..Mods::NONE });
                d.settle();
                shot(&mut d, &dir, "inizio_carta_tutto");
            }
        }
    }
    if want("colore") {
        // La scelta del colore in Carta e sulla lavagna, il contagocce, le guide.
        let mut d = new(12);
        d.open(AppKind::Documents, None);
        d.settle();
        d.type_text("Il laboratorio apre alle nove. Le bobine rosse si preparano prima.");
        (0..20).for_each(|_| _ = d.key(Key::Left, Mods::NONE));
        (0..5).for_each(|_| _ = d.key(Key::Left, Mods { shift: true, ..Mods::NONE }));
        d.settle();
        shot(&mut d, &dir, "colore_accanto");
        let id = d.wins.last().unwrap().id;
        let r = d.scelti_di(id)[3].0;
        d.click(r.cx(), r.cy());
        d.settle();
        shot(&mut d, &dir, "colore_carta");
        let (v, [campo, goccia, ..]) = d.colore_di().unwrap();
        d.click(v[5].cx(), v[5].cy());
        d.settle();
        d.click(campo.x + campo.w * 3 / 4, campo.y + campo.h / 3);
        d.settle();
        shot(&mut d, &dir, "colore_scelto");
        d.click(goccia.cx(), goccia.cy());
        d.pointer(d.w / 2 + 40, d.h / 3);
        d.settle();
        d.settle();
        shot(&mut d, &dir, "colore_goccia");
        d.key(Key::Esc, Mods::NONE);
        d.key(Key::Esc, Mods::NONE);
        let mut d = new(12);
        d.open(AppKind::Notes, None);
        d.settle();
        // SAFETY: come nella scena «appunti»: il foglio davanti è Appunti.
        let c = unsafe { &mut *(&mut *d.wins.last_mut().unwrap().app as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::appunti::Appunti) };
        let k = c.c.notes.iter().position(|n| n.0.ends_with(".canvas")).unwrap();
        c.c.open(k);
        d.settle();
        shot(&mut d, &dir, "colore_lavagna0");
        let tasto = |d: &mut Desk, left: bool| d.event(Event::Button { left, right: false, middle: false });
        let (x, y) = if d.w > 1000 { (660, 365) } else { (d.w / 2, d.h / 2) };
        d.pointer(x, y);
        tasto(&mut d, true);
        tasto(&mut d, false);
        d.settle();
        d.menu_action(haiku_desk::apps::iso::APP_IDS + 29);
        d.settle();
        shot(&mut d, &dir, "colore_lavagna");
        if let Some((v, _)) = d.colore_di() {
            d.click(v[4].cx(), v[4].cy());
            d.key(Key::Esc, Mods::NONE);
        }
        d.settle();
        // La scheda a destra scende accanto all'ultima nota: stessa altezza, e quanti punti in mezzo.
        let (x, y) = if d.w > 1000 { (1000, 365) } else { (x, y) };
        d.pointer(x, y);
        tasto(&mut d, true);
        for k in 0..=17 {
            d.pointer(x + k / 8, y + k * 105 / 17);
        }
        shot(&mut d, &dir, "colore_guide");
        tasto(&mut d, false);
        // E la presentazione: fili e pallini di tutte le diapositive.
        let mut d = new(12);
        d.open(AppKind::Scena, None);
        d.settle();
        d.type_text("Stampe di primavera");
        d.key(Key::Enter, Mods::NONE);
        d.type_text("Sala piccola, dal 21 marzo");
        d.key(Key::Char('m'), Mods { ctrl: true, ..Mods::NONE });
        d.type_text("Che cosa si vede");
        d.key(Key::Enter, Mods::NONE);
        d.type_text("Trenta stampe a due colori");
        d.key(Key::Enter, Mods::NONE);
        d.type_text("Le matrici e il torchio");
        d.settle();
        shot(&mut d, &dir, "colore_scena0");
        d.menu_action(1319);
        d.settle();
        if let Some((v, _)) = d.colore_di() {
            d.click(v[3].cx(), v[3].cy());
        }
        d.settle();
        shot(&mut d, &dir, "colore_scena");
    }
    if want("sbagli") {
        // Segnalazioni sulla riga: Testo (prosa e codice), Carta, Griglia.
        let mut d = new(12);
        d.open(AppKind::Editor, None);
        d.settle();
        for t in ["E' la prima versione del programma, qual'è il titolo giusto?", "Le le prove cominciano lunedì ,poi si vedrà.", "Non so perchè il montaggio sta  in fondo"] {
            d.type_text(t);
            d.key(Key::Enter, Mods::NONE);
        }
        d.type_text("Un pò di pioggia");
        (0..11).for_each(|_| _ = d.key(Key::Left, Mods::NONE));
        d.settle();
        shot(&mut d, &dir, "sbagli_testo");
        let mut d = new(12);
        d.open(AppKind::Documents, None);
        d.settle();
        d.type_text("Il laboratorio apre alle nove. Le bobine si preparano prima, perchè la macchina ha bisogno di scaldarsi e nessuno vuole aspettare. Un'altro giorno si vedrà il resto, daccordo con la produzione.");
        (0..126).for_each(|_| _ = d.key(Key::Left, Mods::NONE));
        d.settle();
        shot(&mut d, &dir, "sbagli_carta");
        let mut d = new(12);
        d.open(AppKind::Griglia, None);
        d.settle();
        for t in ["120", "340", "85", "=SOMA(A1:A3", "=A1/A9", "=A3*2"] {
            d.type_text(t);
            d.key(Key::Enter, Mods::NONE);
            d.settle();
        }
        (0..3).for_each(|_| _ = d.key(Key::Up, Mods::NONE));
        shot(&mut d, &dir, "sbagli_griglia");
        d.key(Key::Down, Mods::NONE);
        shot(&mut d, &dir, "sbagli_griglia2");
    }
    if want("suggeriti") {
        // Suggerimenti sotto il cursore e formule a colori: Posta, Griglia, Testo, Appunti, Browser.
        let ctrl = Mods { ctrl: true, ..Mods::NONE };
        let mut d = new(12);
        d.open(AppKind::Mail, None);
        d.settle();
        d.key(Key::Char('n'), ctrl);
        d.settle();
        d.type_text("giu");
        d.settle();
        d.key(Key::Down, Mods::NONE);
        d.key(Key::Enter, Mods::NONE);
        d.settle();
        d.type_text("esem");
        d.settle();
        d.key(Key::Down, Mods::NONE);
        shot(&mut d, &dir, "suggeriti_posta");
        let mut d = new(12);
        d.open(AppKind::Griglia, None);
        d.settle();
        for t in ["Rossi", "Bianchi", "Verdi", "Ro"] {
            d.type_text(t);
            d.settle();
            if t != "Ro" {
                d.key(Key::Enter, Mods::NONE);
            }
        }
        shot(&mut d, &dir, "suggeriti_testi");
        d.key(Key::Enter, Mods::NONE);
        d.type_text("=SOMMA(B1:B3)+C2*B5+s");
        d.settle();
        d.key(Key::Down, Mods::NONE);
        shot(&mut d, &dir, "suggeriti_formula");
        let mut d = new(12);
        d.open(AppKind::Editor, None);
        d.settle();
        d.type_text("Il laboratorio apre alle nove. Le laboranti preparano le bobine e labellano le scatole.");
        d.key(Key::Enter, Mods::NONE);
        d.type_text("Nel lab");
        d.settle();
        d.key(Key::Down, Mods::NONE);
        shot(&mut d, &dir, "suggeriti_testo");
        let mut d = new(12);
        d.open(AppKind::Notes, None);
        d.settle();
        d.key(Key::Char('n'), ctrl);
        d.settle();
        d.key(Key::End, ctrl);
        d.type_text("Vedi [[pro");
        shot(&mut d, &dir, "suggeriti_note");
        d.key(Key::Enter, Mods::NONE);
        d.key(Key::Enter, Mods::NONE);
        d.type_text("/");
        shot(&mut d, &dir, "suggeriti_blocchi");
    }
    if want("elenchi") {
        // Albero coi fili, gruppi che si piegano e tabella col totale, a cominciare da File.
        let mut d = new(12);
        let id = d.open(AppKind::Files, None);
        d.settle();
        let (home, docs) = (d.fs.home, d.fs.docs);
        let dentro = d.fs.sorted(docs, haiku_desk::fs::Sort::Name, false).into_iter().find(|&i| d.fs.node(i).is_dir());
        let f = files_of(&mut d, id);
        f.go(home);
        f.set_view(View::List);
        f.apri_rami(&[docs, dentro.unwrap_or(docs)]);
        shot(&mut d, &dir, "elenchi_albero");
        files_of(&mut d, id).group = haiku_desk::apps::files::Group::Kind;
        shot(&mut d, &dir, "elenchi_gruppi");
        let r = files_of(&mut d, id).gruppi_r()[0].0;
        d.click(r.cx(), r.cy());
        shot(&mut d, &dir, "elenchi_piegato");
        let mut d = new(12);
        d.open(AppKind::Music, None);
        d.settle();
        d.key(Key::Char('3'), Mods { alt: true, ..Mods::NONE });
        shot(&mut d, &dir, "elenchi_musica");
    }
    if want("music") {
        // GNOME Musica: copertine, scheda dell'album (Invio), poi Artisti e Brani (Alt+2, Alt+3).
        let mut d = new(21);
        let alt = Mods { alt: true, ..Mods::NONE };
        let id = d.open(AppKind::Music, None);
        d.zoom(id);
        shot(&mut d, &dir, "desk_musica_album");
        for k in [Key::Right, Key::Right, Key::Enter] {
            d.key(k, Mods::NONE);
        }
        d.key(Key::Char(' '), Mods::NONE);
        d.tick(5000);
        d.tick(40000);
        shot(&mut d, &dir, "desk_musica");
        d.key(Key::Char('2'), alt);
        shot(&mut d, &dir, "desk_musica_artisti");
        d.key(Key::Char('3'), alt);
        shot(&mut d, &dir, "desk_musica_brani");
        let vid = d.fs.all_of(d.fs.movies, |k| matches!(k, haiku_desk::fs::Kind::Video { .. }))[1];
        d.open(AppKind::Music, Some(vid));
        d.tick(45000);
        d.tick(47000);
        shot(&mut d, &dir, "desk_video");
        d.key(Key::Char(' '), Mods::NONE);
        d.tick(d.now + 100);
        d.key(Key::Char('f'), Mods::NONE);
        shot(&mut d, &dir, "desk_video_pieno");
        d.key(Key::Esc, Mods::NONE);
        d.key(Key::Esc, Mods::NONE);
        shot(&mut d, &dir, "desk_video_elenco");
    }
    if want("konsole") {
        // Konsole: vista divisa (Ctrl+( ), Cerca in fondo (Ctrl+Maiusc+F), schede nel fascicolo.
        let mut d = new(21);
        let cs = Mods { ctrl: true, shift: true, ..Mods::NONE };
        let run = |d: &mut Desk, ls: &[&str]| for l in ls {
            type_in(d, l);
            d.key(Key::Enter, Mods::NONE);
        };
        let id = d.open(AppKind::Terminal, None);
        d.zoom(id);
        run(&mut d, &["cd Documenti", "ls -l", "cat Leggimi.txt"]);
        d.key(Key::Char('('), cs);
        run(&mut d, &["help", "date"]);
        type_in(&mut d, "open Le");
        shot(&mut d, &dir, "desk_konsole");
        d.key(Key::Char('F'), cs);
        type_in(&mut d, "doc");
        d.key(Key::Enter, Mods::NONE);
        shot(&mut d, &dir, "desk_konsole_cerca");
        d.key(Key::Esc, Mods::NONE);
        d.key(Key::Char('T'), cs);
        run(&mut d, &["uname", "whoami"]);
        let f = d.frame_of(*d.window_ids().last().unwrap()).unwrap();
        d.right(f.x + f.w / 3, f.y + f.h / 3);
        shot(&mut d, &dir, "desk_konsole_schede");
    }
    if want("okular") {
        // Anteprima come Okular: il manuale in PDF a pagine, pannello (F9), Cerca, Sommario, presentazione.
        let mut d = new(10);
        let ctrl = Mods { ctrl: true, ..Mods::NONE };
        let f = d.fs.lookup(d.fs.downloads, "manuale.pdf").unwrap();
        let id = d.open(AppKind::Preview, Some(f));
        d.zoom(id);
        d.key(Key::F(9), Mods::NONE);
        d.key(Key::Char('b'), ctrl);
        shot(&mut d, &dir, "desk_okular");
        d.key(Key::Char('f'), ctrl);
        type_in(&mut d, "sandbox");
        d.key(Key::Enter, Mods::NONE);
        d.key(Key::Enter, Mods::NONE);
        shot(&mut d, &dir, "desk_okular_cerca");
        d.key(Key::Esc, Mods::NONE);
        // Linguetta «Sommario» del pannello (a foglio intero sugli schermi stretti, dove Cerca lo chiude).
        let (f, th) = (d.frame_of(id).unwrap(), d.th);
        if f.w < 560 {
            d.key(Key::F(9), Mods::NONE);
            d.settle();
            d.frame(&mut vec![0u32; (d.dw * d.dh) as usize], d.dw as usize);
        }
        // Linguette nell'isola: 6 punti dal bordo del foglio, poi 6 dentro l'isola.
        let w = (if f.w < 560 { f.w } else { haiku_desk::ui::LATO } - 24) / 3;
        d.click(f.x + 12 + w * 3 / 2, f.y + th.head_h + 12 + th.row_h / 2);
        shot(&mut d, &dir, "desk_okular_sommario");
        d.key(Key::Char('P'), Mods { shift: true, ..ctrl });
        d.key(Key::Right, Mods::NONE);
        shot(&mut d, &dir, "desk_okular_presentazione");
    }
    if want("kmail") {
        // Posta come KMail: discussioni, il messaggio con la citazione, la risposta.
        let mut d = new(10);
        let id = d.open(AppKind::Mail, None);
        d.zoom(id);
        for _ in 0..3 {
            d.key(Key::Down, Mods::NONE);
        }
        shot(&mut d, &dir, "desk_kmail");
        d.key(Key::Enter, Mods::NONE);
        shot(&mut d, &dir, "desk_kmail_lettura");
        d.key(Key::Char('r'), Mods::NONE);
        type_in(&mut d, "Ci sono, a lunedì!");
        shot(&mut d, &dir, "desk_kmail_scrivi");
    }
    if want("merkuro") {
        // Calendario come Merkuro: mese, settimana, un evento aperto, agenda.
        let mut d = new(10);
        let id = d.open(AppKind::Calendar, None);
        d.zoom(id);
        shot(&mut d, &dir, "desk_merkuro");
        let alt = Mods { alt: true, ..Mods::NONE };
        d.key(Key::Char('2'), alt);
        shot(&mut d, &dir, "desk_merkuro_settimana");
        d.key(Key::Tab, Mods::NONE);
        d.key(Key::Tab, Mods::NONE);
        d.key(Key::Enter, Mods::NONE);
        shot(&mut d, &dir, "desk_merkuro_evento");
        d.key(Key::Esc, Mods::NONE);
        d.key(Key::Char('4'), alt);
        shot(&mut d, &dir, "desk_merkuro_agenda");
    }
    // Impostazioni › Rete › Rete per app: con le scelte in fila o, a 480×272, col pulsante.
    if want("rete_app") {
        haiku_desk::perms::set(haiku_desk::linux::TERMINALE, haiku_caps::Caps::NET.bits(), true);
        haiku_desk::vie::set(haiku_desk::vie::BROWSER, haiku_desk::vie::Via::Cavo);
        let mut d = new(10);
        haiku_desk::setup::finish();
        let id = d.open(AppKind::Settings, None);
        let a = d.app_of(id).unwrap();
        haiku_desk::apps::settings::open_pane(unsafe { &mut *(a.as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::settings::Settings) }, haiku_desk::apps::settings::Pane::Network);
        shot(&mut d, &dir, "rete_app");
        d.key(Key::Down, Mods::NONE);
        d.key(Key::Down, Mods::NONE);
        d.key(Key::Right, Mods::NONE);
        shot(&mut d, &dir, "rete_app_tasti");
        println!("aggiornamenti: {:?}", haiku_desk::vie::get(haiku_desk::vie::AGGIORNAMENTI));
        // La VPN: prima coi file trovati nei Documenti, poi accesa.
        let conf = "[Interface]\nPrivateKey = AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI=\nAddress = 10.9.0.2/24\n[Peer]\nPublicKey = AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=\nAllowedIPs = 0.0.0.0/0\nEndpoint = vpn.casa.it:51820\n";
        let docs = d.fs.docs;
        d.fs.add(docs, "casa.conf", haiku_desk::fs::Kind::Text(conf.into()), conf.len() as u64, 0);
        shot(&mut d, &dir, "rete_vpn_file");
        haiku_desk::vpn::set_stato(|| haiku_desk::vpn::Stato::Attiva(48_300_000, 2_100_000));
        haiku_desk::vpn::importa("casa.conf", conf).unwrap();
        haiku_desk::vpn::set_tutto(true);
        shot(&mut d, &dir, "rete_vpn");
    }
    // Impostazioni › Rete › Wi-Fi con una radio finta: cerca, sceglie, collega.
    if want("wifi") {
        use haiku_desk::wifi::{Lavoro, Radio, Rete, Stato};
        use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
        /// Lavori chiesti e finiti; quello chiesto per ultimo è una ricerca (0) o un collegamento (1).
        static FATTI: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];
        static RADIO: Radio = Radio {
            chiedi: |l| {
                FATTI[2].store(matches!(l, Lavoro::Collega { .. }) as u32, Relaxed);
                FATTI[0].fetch_add(1, Relaxed) + 1
            },
            esito: |id| {
                let r = |nome: &str, segnale, protetta| Rete { nome: nome.into(), canale: 6, segnale, protetta, ok: true };
                (id <= FATTI[1].load(Relaxed)).then(|| Ok(if FATTI[2].load(Relaxed) == 0 { vec![r("Casa", -41, true), r("Bar Centrale", -63, false), r("Officina", -78, true)] } else { vec![] }))
            },
            ricorda: |_, _| {},
            stato: || (FATTI[2].load(Relaxed) == 1).then(|| Stato { rete: "Bar Centrale".into(), collegata: FATTI[1].load(Relaxed) == FATTI[0].load(Relaxed), smesso: false }),
        };
        haiku_desk::wifi::set(&RADIO);
        let mut d = new(10);
        haiku_desk::setup::finish();
        let id = d.open(AppKind::Settings, None);
        let st = |d: &mut Desk| unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::settings::Settings) };
        haiku_desk::apps::settings::open_pane(st(&mut d), haiku_desk::apps::settings::Pane::Network);
        for (n, fatto, k) in [("wifi_ferma", 0, 0), ("wifi_cerca", 0, 600), ("wifi_reti", 1, 0), ("wifi_scelta", 1, 2001), ("wifi_collega", 1, 601), ("wifi_collegata", 2, 0)] {
            FATTI[1].store(fatto, Relaxed);
            if k > 0 {
                d.settle();
                d.frame(&mut vec![0u32; (d.dw * d.dh) as usize], d.dw as usize);
                let r = d.frame_of(id).unwrap().inset(24);
                let (x, y) = loop {
                    let (x, y) = haiku_desk::apps::settings::dove(st(&mut d), k).expect(n);
                    if r.contains(x, y) {
                        break (x, y);
                    }
                    d.key(Key::Down, Mods::NONE);
                    d.frame(&mut vec![0u32; (d.dw * d.dh) as usize], d.dw as usize);
                };
                d.click(x, y);
            }
            shot(&mut d, &dir, n);
        }
        haiku_desk::wifi::accendi(false);
        shot(&mut d, &dir, "wifi_spento");
        d.show(Overlay::Control);
        shot(&mut d, &dir, "wifi_regolazioni");
        haiku_desk::wifi::in_aereo(true);
        shot(&mut d, &dir, "wifi_aereo");
        haiku_desk::wifi::accendi(true);
    }
    // Impostazioni › Suono con un motore finto: tutto automatico, poi scelto, poi senza schede.
    if want("suono") {
        use haiku_desk::porte::{self, Cosa, Motore, Porta};
        use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
        static FASE: AtomicU32 = AtomicU32::new(0);
        static MOTORE: Motore = Motore {
            porte: || {
                let f = FASE.load(Relaxed);
                let p = |scheda: &str, numero, cosa, ingresso, collegata, usata| Porta { scheda: scheda.into(), numero, cosa, ingresso, collegata, usata };
                let v = vec![
                    p("Intel HDA, Realtek ALC257", 0, Cosa::Altoparlanti, false, true, f == 1),
                    p("Intel HDA, Realtek ALC257", 1, Cosa::Microfono, true, true, f == 0),
                    p("WH-1000XM4", 0, Cosa::Bluetooth, false, true, f == 0),
                    p("WH-1000XM4", 1, Cosa::Bluetooth, true, true, false),
                    p("Scarlett 2i2 USB", 0, Cosa::Usb, false, true, false),
                    p("Scarlett 2i2 USB", 1, Cosa::Usb, true, f == 0, false),
                ];
                if f == 2 { vec![] } else { v }
            },
            scegli: |_, _| {},
        };
        porte::set(&MOTORE);
        let mut d = new(10);
        haiku_desk::setup::finish();
        let id = d.open(AppKind::Settings, None);
        shot(&mut d, &dir, "suono_categorie");
        let st = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::settings::Settings) };
        haiku_desk::apps::settings::open_pane(st, haiku_desk::apps::settings::Pane::Sound);
        shot(&mut d, &dir, "suono_da_solo");
        porte::load("haikusuono1\n0\t0\tIntel HDA, Realtek ALC257\n1\t1\tScarlett 2i2 USB\n");
        FASE.store(1, Relaxed);
        shot(&mut d, &dir, "suono_scelto");
        FASE.store(2, Relaxed);
        porte::load("haikusuono1\n");
        shot(&mut d, &dir, "suono_assente");
    }
    // Impostazioni › Bluetooth con una radio finta: ogni stato del pannello.
    if want("bluetooth") {
        use haiku_desk::bluetooth::{Cosa, Dispositivo, Passo, Radio, Stato};
        use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
        static FASE: AtomicU32 = AtomicU32::new(0);
        fn d1(n: u8, nome: &str, cosa: Cosa, collegato: bool, batteria: Option<u8>, da_rifare: bool) -> Dispositivo {
            Dispositivo { id: [n; 6], nome: nome.into(), cosa, collegato, batteria, da_rifare }
        }
        static RADIO: Radio = Radio {
            stato: || {
                let f = FASE.load(Relaxed);
                let vicini = vec![d1(4, "Tastiera Pebble", Cosa::Tastiera, false, None, false), d1(5, "MX Anywhere", Cosa::Ingresso, false, None, false), d1(6, "Cuffie di Ada", Cosa::Suono, false, None, false), d1(7, "Pad rosso", Cosa::Gamepad, false, None, false), d1(9, "BT-2041", Cosa::Ignoto, false, None, false), d1(8, "Bilancia", Cosa::Altro, false, None, false)];
                let passo = [Passo::Scrivi(482913), Passo::Confronta(7042), Passo::Fallito("il codice non è giusto"), Passo::Fatto].get((f as usize).wrapping_sub(3));
                let abbinati = vec![d1(1, "Mouse dello studio", Cosa::Mouse, true, Some(77), false), d1(2, "Tastiera del soggiorno", Cosa::Tastiera, false, None, f == 1), d1(3, "Cassa in cucina", Cosa::Suono, false, None, false)];
                (f != 9).then(|| Stato { cerca: f == 1, abbinati: if f == 0 { vec![] } else { abbinati }, vicini: if f < 2 { vec![] } else { vicini }, abbina: passo.map(|p| ("Tastiera Pebble".into(), *p)) })
            },
            accendi: |_| {},
            cerca: || {},
            abbina: |_| {},
            rispondi: |_| {},
            collega: |_, _| {},
            dimentica: |_| {},
            tasto: || None,
            chiavi: || vec![],
            cambiate: || false,
            ricorda: |_| {},
        };
        haiku_desk::bluetooth::set(&RADIO);
        let mut d = new(10);
        haiku_desk::setup::finish();
        let id = d.open(AppKind::Settings, None);
        shot(&mut d, &dir, "bt_categorie");
        let st = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::settings::Settings) };
        haiku_desk::apps::settings::open_pane(st, haiku_desk::apps::settings::Pane::Bluetooth);
        for (f, n) in [(0, "bt_vuoto"), (1, "bt_cerca"), (2, "bt_trovati"), (3, "bt_scrivi"), (4, "bt_confronta"), (5, "bt_fallito"), (6, "bt_fatto"), (9, "bt_assente")] {
            FASE.store(f, Relaxed);
            shot(&mut d, &dir, n);
        }
        FASE.store(2, Relaxed);
        haiku_desk::bluetooth::accendi(false);
        shot(&mut d, &dir, "bt_spento");
        haiku_desk::bluetooth::accendi(true);
    }
    if want("settings") {
        // Impostazioni come KDE: primo avvio (passo Atmosfera), categorie, Scelte rapide, Cerca che
        // porta alla voce, frecce, Evidenzia le modifiche.
        let mut d = new(10);
        let id = d.open(AppKind::Settings, None);
        for _ in 0..3 {
            d.key(Key::Enter, Mods::NONE);
        }
        shot(&mut d, &dir, "desk_impostazioni_primo");
        d.key(Key::Esc, Mods::NONE);
        shot(&mut d, &dir, "desk_impostazioni");
        d.key(Key::Enter, Mods::NONE);
        shot(&mut d, &dir, "desk_impostazioni_rapide");
        d.key(Key::Esc, Mods::NONE);
        type_in(&mut d, "accento");
        shot(&mut d, &dir, "desk_impostazioni_cerca");
        for _ in 0..3 {
            d.key(Key::Down, Mods::NONE);
        }
        d.key(Key::Enter, Mods::NONE);
        shot(&mut d, &dir, "desk_impostazioni_voce");
        d.key(Key::Right, Mods::NONE);
        d.key(Key::Right, Mods::NONE);
        let a = d.app_of(id).unwrap();
        unsafe { (*(a.as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::settings::Settings)).hl = true };
        shot(&mut d, &dir, "desk_impostazioni_modifiche");
    }
    if want("impostazioni_pagine") {
        // Le pagine nate dopo: Avvisi, Rete, Permessi, Persone (si arriva dalla ricerca).
        for (q, n) in [("avvisi", "avvisi"), ("rete", "rete"), ("permessi", "permessi"), ("persone", "persone")] {
            let mut d = new(10);
            d.open(AppKind::Settings, None);
            d.key(Key::Esc, Mods::NONE);
            type_in(&mut d, q);
            d.key(Key::Enter, Mods::NONE);
            shot(&mut d, &dir, &format!("desk_impostazioni_{n}"));
        }
    }
    if want("aggiornamenti") {
        // Impostazioni › Sistema con un kernel finto: build 2 disponibile, poi pronta.
        use haiku_desk::updates::{set_hooks, Hooks};
        static H: Hooks = Hooks { slots: || Some((b'a', Some(1))), check: |_| Ok(2), install: |_| Ok(2), rollback: || true, reboot: || {} };
        set_hooks(&H);
        let mut d = new(10);
        let id = d.open(AppKind::Settings, None);
        d.app_of(id).unwrap().goto("aggiornamenti");
        let st = |d: &mut Desk| unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::settings::Settings) };
        st(&mut d).updates.check(false);
        d.invalidate();
        shot(&mut d, &dir, "desk_aggiornamenti_disponibile");
        st(&mut d).updates.install(false);
        d.invalidate();
        shot(&mut d, &dir, "desk_aggiornamenti_pronto");
    }
    if want("overlays") {
        let mut d = new(10);
        d.open(AppKind::Files, None);
        d.open(AppKind::Terminal, None);
        d.open(AppKind::Music, None);
        d.open(AppKind::Calculator, None);
        d.show(Overlay::Mission);
        shot(&mut d, &dir, "desk_mission");
        d.overlay = Overlay::None;
        d.show(Overlay::Launcher);
        shot(&mut d, &dir, "desk_menu_app");
        d.show(Overlay::None);
        d.show(Overlay::Control);
        shot(&mut d, &dir, "desk_controllo");
        d.overlay = Overlay::None;
        d.notify(AppKind::Files, "Cestino svuotato", "3 elementi eliminati");
        d.notify(AppKind::Messages, "Marta", "Ci vediamo alle 18 in piazza?");
        d.show(Overlay::Notifications);
        shot(&mut d, &dir, "desk_notifiche");
        d.overlay = Overlay::None;
        d.show(Overlay::Indice);
        shot(&mut d, &dir, "desk_applicazioni");
        d.overlay = Overlay::None;
        d.key(Key::Tab, Mods { alt: true, ..Mods::NONE });
        shot(&mut d, &dir, "desk_cmdtab");
        d.overlay = Overlay::None;
        d.lock();
        shot(&mut d, &dir, "desk_blocco");
    }
    if want("giorno") {
        // Il Foglio del giorno: avvisi per app, mese e programma; poi vuoto, il solo giorno.
        let mut d = new(10);
        d.open(AppKind::Editor, None);
        d.settle();
        let g = d.adesso() / 86_400;
        let ev = |k: AppKind, n: u32, h: u32, m: u32, s: &str| (k, (g + n) * 86_400 + h * 3600 + m * 60, String::from(s));
        d.alarms = vec![
            ev(AppKind::Calendar, 0, 23, 15, "Prova del coro: Sala grande"),
            ev(AppKind::Calendar, 0, 23, 45, "Marta in piazza"),
            ev(AppKind::Calendar, 3, 0, 0, "Vigilia"),
            ev(AppKind::Calendar, 10, 21, 0, "Cenone: Dai nonni"),
            ev(AppKind::Clock, 1, 7, 0, "Sveglia"),
        ];
        d.show(Overlay::Notifications);
        shot(&mut d, &dir, "giorno_solo");
        d.overlay = Overlay::None;
        d.notify(AppKind::Files, "Cestino svuotato", "3 elementi eliminati");
        d.notify(AppKind::Mail, "Biblioteca civica", "Il libro che hai prenotato è arrivato");
        d.notify(AppKind::Calendar, "Prova del coro", "Sala grande");
        d.notify(AppKind::Messages, "Luca", "Porto io le partiture");
        d.notify(AppKind::Messages, "Marta", "Ci vediamo alle 18 in piazza?");
        d.show(Overlay::Notifications);
        shot(&mut d, &dir, "giorno_avvisi");
        let r = d.giorno_rect("Avviso(0)").unwrap();
        d.pointer(r.x + 40, r.y + 20);
        shot(&mut d, &dir, "giorno_sotto");
    }
    if want("blocco") {
        // Lo schermo bloccato: coi biglietti e la musica, poi senza niente.
        let mut d = new(10);
        d.lock();
        shot(&mut d, &dir, "blocco_vuoto");
        d.overlay = Overlay::None;
        let brano = d.fs.lookup(d.fs.desktop, "Cartolina.jpg");
        d.notify(AppKind::Calendar, "Prova del coro", "Sala grande");
        d.notify(AppKind::Messages, "Marta", "Ci vediamo alle 18 in piazza?");
        d.media.title = "Neve sul lago".into();
        d.media.artist = "Lumen Trio".into();
        (d.media.playing, d.media.track, d.media.dur) = (true, brano, 214_000);
        d.lock();
        shot(&mut d, &dir, "blocco_musica");
    }
    if want("verbi") {
        // Elenco dei verbi: Cerca trova i comandi per sinonimo, con tasto, menu e spiegazione.
        let mut d = new(10);
        let pics = d.fs.pictures;
        d.open(AppKind::Files, Some(pics));
        d.settle();
        d.key(Key::Right, Mods::NONE);
        d.key(Key::Char(' '), Mods::CMD);
        type_in(&mut d, "elimina");
        shot(&mut d, &dir, "desk_cerca_verbi");
        d.key(Key::Esc, Mods::NONE);
        d.key(Key::Char(' '), Mods::CMD);
        type_in(&mut d, "screenshot");
        shot(&mut d, &dir, "desk_cerca_cattura");
    }
    if want("orizzonte") {
        // Orizzonte: una linguetta per foglio del tavolo (il ridotto attenuato), preferiti a sinistra.
        let mut d = new(10);
        let docs = d.fs.docs;
        let leggimi = d.fs.lookup(docs, "Leggimi.txt");
        d.open(AppKind::Files, Some(docs));
        let t = d.open(AppKind::Terminal, None);
        d.open(AppKind::Music, None);
        let e = d.open(AppKind::Editor, leggimi);
        d.minimize(t);
        d.settle();
        shot(&mut d, &dir, "desk_orizzonte");
        let r = d.horizon_tab(e).unwrap();
        d.right(r.cx(), r.cy());
        shot(&mut d, &dir, "desk_orizzonte_menu");
    }
    if want("isole_basso") {
        // Le tre isole in basso (Ivan 21/12/2026): coi nomi, senza (linea e pallini), le anteprime al
        // passaggio, trasparenti e coi pallini dei tavoli.
        let mut d = new(12);
        let docs = d.fs.docs;
        let leggimi = d.fs.lookup(docs, "Leggimi.txt");
        let pics = d.fs.pictures;
        let f = d.open(AppKind::Files, Some(docs));
        d.open(AppKind::Files, Some(pics));
        let t = d.open(AppKind::Terminal, None);
        d.open(AppKind::Music, None);
        d.open(AppKind::Editor, leggimi);
        d.minimize(t);
        d.pointer(900, 300);
        shot(&mut d, &dir, "isole_basso");
        d.cfg.nomi = false;
        shot(&mut d, &dir, "isole_basso_icone");
        let r = d.horizon_tab(f).unwrap();
        d.pointer(r.cx(), r.cy());
        shot(&mut d, &dir, "isole_basso_anteprime");
        d.pointer(900, 300);
        d.cfg.nomi = true;
        d.cfg.isole = 2;
        shot(&mut d, &dir, "isole_basso_trasparenti");
        // Sopra due foto, una chiara e una scura; poi il velo a metà strada e col Contrasto alto.
        for (n, foto) in [("prato", "Prato fiorito 5.jpg"), ("milano", "Milano di notte 2.jpg")] {
            d.sfondo = d.fs.lookup(pics, foto);
            d.cfg.wallpaper = haiku_desk::config::Wallpaper::Photo;
            shot(&mut d, &dir, &format!("isole_basso_{n}"));
        }
        (d.cfg.isole, d.cfg.wallpaper) = (0, haiku_desk::config::Wallpaper::Dynamic);
        shot(&mut d, &dir, "isole_basso_velo_0");
        let r = d.horizon_tab(f).unwrap();
        d.click(r.cx(), r.cy());
        for k in 1..4 {
            snap(&mut d, &dir, &format!("isole_basso_velo_{k}"));
            d.tick(d.now + 60);
        }
        d.menu_action(934);
        shot(&mut d, &dir, "isole_basso_contrasto");
        d.menu_action(934);
        d.add_space();
        d.add_space();
        shot(&mut d, &dir, "isole_basso_tavoli");
    }
    if want("barra_unica") {
        // Barra unica (Ivan 21/12/2026): la riga degli strumenti sale nel titolo se ci sta intera col
        // nome del documento; i verbi vanno accanto ai cerchi. Larga, stretta, a metà salita (100 ms),
        // a tutto schermo; poi Orologio (le viste) e File (la barra di Dolphin).
        use haiku_desk::geom::Rect;
        let (larga, stretta) = (Rect::new(60, 60, 1160, 560), Rect::new(60, 60, 640, 560));
        let mut d = new(12);
        let id = d.open(AppKind::Documents, None);
        d.set_frame(id, larga);
        shot(&mut d, &dir, "barra_unica");
        d.set_frame(id, stretta);
        snap(&mut d, &dir, "barra_unica_giu");
        shot(&mut d, &dir, "barra_unica_stretta");
        d.set_frame(id, larga);
        snap(&mut d, &dir, "barra_unica_0");
        for ms in [50, 100, 150] {
            let t = d.now + 50;
            d.tick(t);
            d.set_frame(id, larga);
            snap(&mut d, &dir, &format!("barra_unica_{ms}"));
        }
        d.toggle_full(id);
        shot(&mut d, &dir, "barra_unica_pieno");
        let mut d = new(12);
        let id = d.open(AppKind::Clock, None);
        d.set_frame(id, Rect::new(330, 90, 620, 560));
        shot(&mut d, &dir, "barra_unica_orologio");
        let mut d = new(12);
        let id = d.open(AppKind::Files, None);
        d.set_frame(id, Rect::new(60, 60, 1160, 600));
        shot(&mut d, &dir, "barra_unica_file");
    }
    if want("apertura") {
        // Per la prova dell'Indice aperto (design/banco/indice-aperto-prova.html): la scrivania senza barre né fogli e
        // il suo sfondo sfocato da `frost`, anche con due foto affollate; poi i fogli di `isole_basso` uno alla volta
        // al loro posto, da dietro (spenti) e davanti.
        use haiku_desk::config::{Bar, DockHide, Wallpaper};
        use haiku_desk::geom::Rect;
        for (n, foto) in [("", ""), ("_fiori", "Prato fiorito 5.jpg"), ("_milano", "Milano di notte 2.jpg")] {
            let mut d = new(12);
            d.cfg.bar = Bar::TopAuto;
            d.cfg.dock_hide = DockHide::Auto;
            d.pointer(1400, 400);
            if let Some(f) = d.fs.lookup(d.fs.pictures, foto) {
                (d.sfondo, d.cfg.wallpaper) = (Some(f), Wallpaper::Photo);
            }
            shot(&mut d, &dir, &format!("apertura_vuota{n}"));
            d.cfg.desktop_icons = false;
            let (w, h) = (d.dw, d.dh);
            let mut buf = vec![0u32; (w * h) as usize];
            d.draw_scene(&mut buf, w as usize);
            // Quattro volte: le luci della città e i petali non devono restare grandi come le parole.
            for _ in 0..4 {
                haiku_desk::paint::Painter::new(&mut buf, w, h, w as usize, w * 256 / 1280, None).frost(Rect::new(0, 0, 1280, h * 1280 / w), 0, 0);
            }
            png::write(&format!("{dir}/apertura_vetro{n}_{w}x{h}.png"), w as usize, h as usize, &buf);
        }
        for (n, k, r) in [
            ("documenti", AppKind::Files, Rect::new(132, 77, 920, 560)),
            ("immagini", AppKind::Files, Rect::new(156, 101, 920, 560)),
            ("musica", AppKind::Music, Rect::new(214, 142, 900, 580)),
            ("leggimi", AppKind::Editor, Rect::new(348, 200, 680, 480)),
        ] {
            let mut d = new(12);
            let docs = d.fs.docs;
            let cosa = match n {
                "documenti" => Some(docs),
                "immagini" => Some(d.fs.pictures),
                "leggimi" => d.fs.lookup(docs, "Leggimi.txt"),
                _ => None,
            };
            let id = d.open(k, cosa);
            d.set_frame(id, r);
            d.pointer(1400, 400);
            // Due volte: gli strumenti di File salgono nel titolo solo dopo il primo giro.
            for _ in 0..2 {
                shot(&mut d, &dir, &format!("apertura_{n}_davanti"));
            }
            let altro = d.open(AppKind::Clock, None);
            d.set_frame(altro, Rect::new(1130, 730, 140, 60));
            shot(&mut d, &dir, &format!("apertura_{n}"));
        }
    }
    if want("isole_pieno") {
        // A tutto schermo le isole salgono sopra il foglio col puntatore sul bordo in basso.
        let mut d = new(12);
        d.set_password_with(Some("uno"), 10);
        let id = d.open(AppKind::Documents, None);
        d.settle();
        d.toggle_full(id);
        d.pointer(640, d.dh * 256 / d.scale - 1);
        shot(&mut d, &dir, "isole_pieno");
    }
    if want("indice") {
        // Indice: categorie in fila, voci in colonna; scrivere usa la ricerca di Cerca.
        let mut d = new(10);
        let docs = d.fs.docs;
        for n in ["Presentazione.odp", "Bilancio 2026.ods", "Lista della spesa.txt", "Leggimi.txt"] {
            if let Some(f) = d.fs.lookup(docs, n) {
                d.fs.touch_recent(f, 0);
            }
        }
        d.open(AppKind::Files, Some(docs));
        d.show(Overlay::Launcher);
        shot(&mut d, &dir, "desk_indice");
        d.key(Key::Right, Mods::NONE);
        shot(&mut d, &dir, "desk_indice_nuovo");
        for _ in 0..3 {
            d.key(Key::Right, Mods::NONE);
        }
        d.key(Key::Down, Mods::NONE);
        shot(&mut d, &dir, "desk_indice_comandi");
        type_in(&mut d, "copia");
        shot(&mut d, &dir, "desk_indice_cerca");
    }
    if want("tavoli") {
        // Tavoli con nome: la barra alta mostra quello corrente, F2 lo rinomina nella panoramica.
        let mut d = new(10);
        for (i, n) in ["Tesi", "Bollette", "Gioco"].iter().enumerate() {
            d.rename_space(i, n);
        }
        let docs = d.fs.docs;
        let leggimi = d.fs.lookup(docs, "Leggimi.txt");
        d.open(AppKind::Files, Some(docs));
        d.open(AppKind::Editor, leggimi);
        let sc = Mods { sup: true, ctrl: true, ..Mods::NONE };
        d.key(Key::Right, sc);
        d.open(AppKind::Griglia, None);
        d.key(Key::Left, sc);
        d.settle();
        shot(&mut d, &dir, "desk_tavoli_barra");
        d.key(Key::Tab, Mods::CMD);
        shot(&mut d, &dir, "desk_tavoli");
        d.key(Key::F(2), Mods::NONE);
        shot(&mut d, &dir, "desk_tavoli_rinomina");
    }
    if want("nuovo") {
        // File alla Dolphin: dettagli ad albero, terminale integrato, filtro.
        let mut d = new(10);
        let id = d.open(AppKind::Files, None);
        {
            let f = files_of(&mut d, id);
            f.set_view(View::List);
        }
        d.zoom(id);
        d.settle();
        let w = d.frame_of(id).unwrap();
        // apri l'albero su Documenti con un clic sul triangolo
        let mut buf = vec![0u32; (d.dw * d.dh) as usize];
        d.frame(&mut buf, d.dw as usize);
        let _ = w;
        d.key(Key::F(4), Mods::NONE);
        d.type_text("ls -l");
        d.key(Key::Enter, Mods::NONE);
        d.key(Key::Esc, Mods::NONE);
        shot(&mut d, &dir, "desk_file_dolphin");
        let mut d = new(10);
        let id = d.open(AppKind::Files, None);
        let pics = d.fs.pictures;
        {
            let f = files_of(&mut d, id);
            f.go(pics);
            f.set_view(View::Compact);
        }
        d.zoom(id);
        shot(&mut d, &dir, "desk_file_compatta");
        // Anteprima rapida con Spazio.
        let mut d = new(10);
        let id = d.open(AppKind::Files, None);
        {
            let f = files_of(&mut d, id);
            f.go(pics);
        }
        d.settle();
        d.key(Key::Right, Mods::NONE);
        d.key(Key::Right, Mods::NONE);
        d.key(Key::Char(' '), Mods::NONE);
        shot(&mut d, &dir, "desk_anteprima_rapida");
        // Barra Istantanea (Cmd+Maiusc+5).
        let mut d = new(10);
        d.open(AppKind::Photos, None);
        d.settle();
        d.start_capture(haiku_desk::desk::CapMode::Area, true);
        shot(&mut d, &dir, "desk_istantanea");
        // Impostazioni del dock e scorciatoie.
        let mut d = new(10);
        d.open_settings("dock");
        let id = *d.window_ids().last().unwrap();
        d.zoom(id);
        shot(&mut d, &dir, "desk_impostazioni_dock");
        d.open_settings("tasti");
        shot(&mut d, &dir, "desk_scorciatoie");
        // Dock a sinistra, allineato all'inizio, indicatore a linea (configurazione KDE).
        let mut d = new(10);
        d.cfg.dock = haiku_desk::config::DockPos::Left;
        d.cfg.task_line = true;
        d.open(AppKind::Terminal, None);
        shot(&mut d, &dir, "desk_dock_sinistra");
    }
    if want("dolphin") {
        // File come Dolphin (KDE): passaggio del puntatore e Informazioni, schede e vista divisa
        // con Cartelle (F7) e gruppi, ricerca, menu al rilascio e delle briciole, rinomina multipla.
        let mut d = new(10);
        let id = d.open(AppKind::Files, None);
        let (pics, docs) = (d.fs.pictures, d.fs.docs);
        {
            let f = files_of(&mut d, id);
            f.go(pics);
            f.set_view(View::Icons);
            f.info = true;
        }
        d.zoom(id);
        d.settle();
        d.key(Key::Right, Mods::NONE);
        d.key(Key::Right, Mods::NONE);
        shot(&mut d, &dir, "desk_file_dolphin_icone");
        let (dune, viaggi) = (d.fs.lookup(pics, "Dune 3.jpg").unwrap(), d.fs.lookup(pics, "Viaggi").unwrap());
        let c = files_of(&mut d, id).cell(dune).unwrap();
        d.pointer(c.cx(), c.cy());
        shot(&mut d, &dir, "desk_file_dolphin_icone");
        // Rilascio su «Viaggi»: Sposta qui, Copia qui, Annulla.
        let v = files_of(&mut d, id).cell(viaggi).unwrap();
        d.drag_mouse(c.cx(), c.cy(), v.cx(), v.cy());
        shot(&mut d, &dir, "desk_file_dolphin_rilascio");
        d.key(Key::Esc, Mods::NONE);
        // Freccia delle briciole: le sottocartelle.
        let fsp: *const haiku_desk::fs::Fs = &d.fs;
        files_of(&mut d, id).show_subdirs(unsafe { &*fsp });
        shot(&mut d, &dir, "desk_file_dolphin_briciole");
        d.key(Key::Esc, Mods::NONE);
        // Rinomina multipla.
        d.key(Key::Char('a'), Mods { ctrl: true, ..Mods::NONE });
        d.key(Key::F(2), Mods::NONE);
        shot(&mut d, &dir, "desk_file_dolphin_rinomina");
        d.key(Key::Esc, Mods::NONE);
        // Due schede, vista divisa: Immagini a icone, Documenti a dettagli per tipo, Cartelle.
        let ctrl = Mods { ctrl: true, ..Mods::NONE };
        d.key(Key::Char('t'), ctrl);
        {
            let f = files_of(&mut d, id);
            f.toggle_split();
            f.go(docs);
            f.set_view(View::List);
            f.group = haiku_desk::apps::files::Group::Kind;
            f.folders = true;
        }
        d.key(Key::Down, Mods::NONE);
        d.key(Key::Down, Mods::NONE);
        let mut tmp = vec![0u32; (d.dw * d.dh) as usize];
        d.frame(&mut tmp, d.dw as usize);
        shot(&mut d, &dir, "desk_file_dolphin_divisa");
        // Ricerca con i filtri per tipo.
        {
            let home = d.fs.home;
            let f = files_of(&mut d, id);
            f.toggle_split();
            f.group = haiku_desk::apps::files::Group::None;
            f.go(home);
            f.set_view(View::Icons);
            f.search_for("o", Some(1));
        }
        shot(&mut d, &dir, "desk_file_dolphin_cerca");
        // Foglio stretto: niente barra accanto, F9 la apre sopra il contenuto.
        d.key(Key::Esc, Mods::NONE);
        d.key(Key::Char('w'), ctrl);
        {
            let f = files_of(&mut d, id);
            f.folders = false;
            f.go(pics);
        }
        d.zoom(id);
        d.set_frame(id, haiku_desk::geom::Rect::new(380, 80, 520, 560));
        snap(&mut d, &dir, "desk_file_dolphin_stretta");
        d.key(Key::F(9), Mods::NONE);
        shot(&mut d, &dir, "desk_file_dolphin_stretta");
    }
    if want("kate") {
        // Testo come Kate: numeri di riga, colori del codice, selezione, Cerca nel titolo e Sostituisci lì sotto.
        let mut d = new(10);
        let pro = d.fs.lookup(d.fs.docs, "Progetti").unwrap();
        let main = d.fs.lookup(pro, "main.rs").unwrap();
        d.open(AppKind::Editor, Some(main));
        d.settle();
        let (sh, ctrl) = (Mods { shift: true, ..Mods::NONE }, Mods { ctrl: true, ..Mods::NONE });
        for k in [Key::Down, Key::Down, Key::Down] {
            d.key(k, Mods::NONE);
        }
        d.key(Key::Down, sh);
        d.key(Key::End, sh);
        shot(&mut d, &dir, "desk_testo_kate_codice");
        d.key(Key::Esc, Mods::NONE);
        d.key(Key::Char('r'), ctrl);
        type_in(&mut d, "verso");
        d.key(Key::Tab, Mods::NONE);
        type_in(&mut d, "strofa");
        shot(&mut d, &dir, "desk_testo_kate_cerca");
        let leggimi = d.fs.lookup(d.fs.docs, "Leggimi.txt").unwrap();
        d.open(AppKind::Editor, Some(leggimi));
        d.settle();
        d.key(Key::Char('f'), ctrl);
        type_in(&mut d, "tasto");
        shot(&mut d, &dir, "desk_testo_kate_testo");
        // Lo stesso Testo nel terminale: una lettera per cella.
        d.set_inputs(haiku_desk::config::Ingressi { tocco: false, pad: false, puntatore: false, celle: true, tasti: false });
        cells(&mut d, &dir, "terminale_testo");
        d.key(Key::Char('r'), ctrl);
        type_in(&mut d, "pulsante");
        cells(&mut d, &dir, "terminale_testo_sostituisci");
        d.key(Key::Esc, Mods::NONE);
        cells(&mut d, &dir, "terminale_testo_cursore");
    }
    if want("finestra") {
        // Fase 4: intestazione con linguetta, sigillo e angolo piegato; comandi dell'app sotto.
        let mut d = new(10);
        let docs = d.fs.docs;
        let leggimi = d.fs.lookup(docs, "Leggimi.txt");
        let f = d.open(AppKind::Files, Some(docs));
        let t = d.open(AppKind::Terminal, None);
        let e = d.open(AppKind::Editor, leggimi);
        let (lw, lh) = (d.w, d.h);
        if lw >= 900 {
            d.set_frame(f, haiku_desk::geom::Rect::new(40, 50, lw * 55 / 100, lh * 6 / 10));
            d.set_frame(t, haiku_desk::geom::Rect::new(lw * 45 / 100, lh * 45 / 100, lw * 45 / 100, lh * 35 / 100));
            d.set_frame(e, haiku_desk::geom::Rect::new(lw * 30 / 100, 90, lw * 50 / 100, lh * 55 / 100));
        }
        d.pointer(lw / 2, lh - 40);
        shot(&mut d, &dir, "desk_finestra");
        // Il Terminale davanti (linguetta dell'Orizzonte), clic sul sigillo: si chiude,
        // «Foglio chiuso · Annulla» per 8 s.
        let r = d.horizon_tab(t).unwrap();
        d.click(r.cx(), r.cy());
        d.settle();
        let ft = d.frame_of(t).unwrap();
        let hh = d.th.head_h;
        d.click(ft.r() - hh / 2 - 6, ft.y + hh / 2);
        d.pointer(lw / 2, lh - 40);
        shot(&mut d, &dir, "desk_finestra_chiusa");
        // Sigillo tenuto premuto: il menu della finestra.
        let fe = d.frame_of(e).unwrap();
        d.pointer(fe.r() - hh / 2 - 6, fe.y + hh / 2);
        d.event(haiku_desk::input::Event::Button { left: true, right: false, middle: false });
        shot(&mut d, &dir, "desk_finestra_sigillo");
    }
    if want("menu") {
        // Fase 5: il menu del tasto destro (fila di segni dei verbi comuni come Windows 11, poi una
        // colonna di parole con «Apri» in cima), il menu del foglio dal sigillo tenuto, la schermata
        // del sistema.
        use haiku_desk::input::Event;
        let mut d = new(10);
        let pics = d.fs.pictures;
        let id = d.open(AppKind::Files, Some(pics));
        let e = d.open(AppKind::Editor, None);
        d.minimize(e);
        d.zoom(id);
        d.settle();
        let mut scratch = vec![0u32; (d.dw * d.dh) as usize];
        d.frame(&mut scratch, d.dw as usize);
        for _ in 0..30 {
            d.key(Key::Right, Mods::NONE);
            if d.app_of(id).unwrap().selected().is_some_and(|s| !d.fs.node(s).is_dir()) {
                break;
            }
        }
        d.frame(&mut scratch, d.dw as usize);
        let (x, y) = d.app_of(id).unwrap().anchor().unwrap();
        d.right(x, y);
        let r = d.menu_view().into_iter().find(|r| r.1 == "Copia").unwrap().0;
        d.pointer(r.x + r.w * 2 / 3, r.cy());
        shot(&mut d, &dir, "desk_menu");
        d.key(Key::Esc, Mods::NONE);
        let r = d.horizon_tab(e).unwrap();
        d.click(r.cx(), r.cy());
        d.settle();
        if d.w >= 900 {
            d.set_frame(e, haiku_desk::geom::Rect::new(d.w / 5, d.h / 6, d.w * 55 / 100, d.h * 6 / 10));
        }
        let fe = d.frame_of(e).unwrap();
        let hh = d.th.head_h;
        d.pointer(fe.r() - hh / 2 - 6, fe.y + hh / 2);
        d.event(Event::Button { left: true, right: false, middle: false });
        d.settle();
        d.event(Event::Button { left: false, right: false, middle: false });
        shot(&mut d, &dir, "desk_menu_foglio");
        d.key(Key::Esc, Mods::NONE);
        d.open(AppKind::Terminal, None);
        d.key(Key::Delete, Mods { shift: false, ctrl: true, alt: true, sup: false });
        d.pointer(d.w / 2, d.h - 20);
        shot(&mut d, &dir, "desk_sistema");
    }
    if want("aiuto") {
        // Fase 5, seconda parte: riga in fondo (tasti, eco, stato), ☰ coi frequenti, «Che cos'è?».
        let mut d = new(10);
        let pics = d.fs.pictures;
        let id = d.open(AppKind::Files, Some(pics));
        d.zoom(id);
        d.settle();
        let mut scratch = vec![0u32; (d.dw * d.dh) as usize];
        let copy = |d: &mut Desk, scratch: &mut Vec<u32>| {
            d.key(Key::Right, Mods::NONE);
            d.frame(scratch, d.dw as usize);
            d.key(Key::Menu, Mods::NONE);
            let r = d.menu_view().into_iter().find(|r| r.1 == "Copia").unwrap().0;
            d.click(r.cx(), r.cy());
        };
        // Copia usata due volte: all'accesso dopo è tra i frequenti del ☰.
        d.frame(&mut scratch, d.dw as usize);
        copy(&mut d, &mut scratch);
        copy(&mut d, &mut scratch);
        let t = d.tables_text();
        d.load_tables(&t);
        let id = d.window_ids()[0];
        d.settle();
        d.frame(&mut scratch, d.dw as usize);
        d.pointer(d.w - 40, d.h / 2);
        d.settle();
        copy(&mut d, &mut scratch);
        // Senza `settle`: l'eco dura 3 s.
        let (w, h) = (d.dw as usize, d.dh as usize);
        d.frame(&mut scratch, w);
        png::write(&format!("{}/desk_riga_{}x{}.png", dir, w, h), w, h, &scratch);
        let f = d.frame_of(id).unwrap();
        let hh = d.th.head_h;
        d.click(f.r() - hh - 6 - hh * 3 / 10, f.y + hh / 2);
        let r = d.menu_view().into_iter().find(|r| r.1 == "Cerca un comando…").unwrap().0;
        d.pointer(r.x + r.w / 2, r.cy());
        shot(&mut d, &dir, "desk_frequenti");
        d.key(Key::Esc, Mods::NONE);
        let (x, y) = d.app_of(id).unwrap().anchor().unwrap();
        d.key(Key::F(1), Mods { shift: true, ctrl: false, alt: false, sup: false });
        d.click(x, y);
        d.pointer(x, y);
        shot(&mut d, &dir, "desk_checose");
    }
    if want("fogli") {
        // Fase 6: il lavoro si salva da solo; Ctrl+S sigilla, il glifo apre il foglietto coi sigilli.
        let mut d = new(10);
        let id = d.open(AppKind::Editor, None);
        d.settle();
        let ctrl = Mods { ctrl: true, ..Mods::NONE };
        type_in(&mut d, "Gita al lago");
        d.key(Key::Enter, Mods::NONE);
        type_in(&mut d, "- mappa");
        d.key(Key::Char('s'), ctrl);
        d.set_time(Time { year: 2026, month: 12, day: 1, hour: fixed.unwrap_or(10), min: 45, sec: 0 });
        d.key(Key::Enter, Mods::NONE);
        type_in(&mut d, "- panini e acqua");
        d.key(Key::Char('s'), ctrl);
        // Senza `settle`: l'eco dura 3 s.
        let (w, h) = (d.dw as usize, d.dh as usize);
        let mut buf = vec![0u32; w * h];
        d.invalidate();
        d.frame(&mut buf, w);
        png::write(&format!("{}/desk_sigillo_{}x{}.png", dir, w, h), w, h, &buf);
        let f = d.frame_of(id).unwrap();
        let hh = d.th.head_h;
        d.click(f.x + hh, f.y + hh / 2);
        if let Some(r) = d.menu_view().into_iter().filter(|r| r.1.starts_with("Oggi")).nth(1) {
            d.pointer(r.0.x + r.0.w / 2, r.0.cy());
        }
        shot(&mut d, &dir, "desk_foglietto");
    }
    if want("fascicolo") {
        // Fase 6: zona libera dell'intestazione (Anteprima: ruota e zoom) e fascicolo a schede.
        use haiku_desk::geom::Rect;
        let mut d = new(10);
        let img = d.fs.all_of(d.fs.home, |k| matches!(k, haiku_desk::fs::Kind::Image { .. }))[0];
        let p = d.open(AppKind::Preview, Some(img));
        d.settle();
        let (w, h) = (d.dw as usize, d.dh as usize);
        let mut buf = vec![0u32; w * h];
        d.frame(&mut buf, w);
        if let Some(z) = d.head_view(p).into_iter().find(|v| v.1 == "Zoom avanti") {
            d.pointer(z.0.cx(), z.0.cy());
        }
        shot(&mut d, &dir, "desk_zona");
        let mut d = new(10);
        let hh = d.th.head_h;
        let fa = Rect::new(d.w / 12, d.th.bar_h + 20, d.w * 2 / 3, d.h * 2 / 3);
        let a = d.open(AppKind::Editor, None);
        type_in(&mut d, "Lista della spesa");
        d.settle();
        d.set_frame(a, fa);
        let mut ids = Vec::new();
        for k in [AppKind::Terminal, AppKind::Calculator] {
            let id = d.open(k, None);
            d.settle();
            ids.push(id);
            // Dalla parte dell'intestazione che sporge dal fascicolo.
            let r = Rect::new(d.w - d.w / 3 - 8, d.h / 2, d.w / 3, d.h / 3);
            d.set_frame(id, r);
            d.frame(&mut buf, w);
            d.drag_mouse((fa.r() + r.r() - hh * 2) / 2, r.y + hh / 2, fa.x + fa.w * 3 / 4, fa.y + hh / 2);
        }
        d.frame(&mut buf, w);
        if let Some(t) = d.head_view(ids[1]).into_iter().find(|v| v.1.starts_with("Senza")) {
            d.click(t.0.cx(), t.0.cy());
        }
        d.pointer(d.w - 40, d.h - 40);
        shot(&mut d, &dir, "desk_fascicolo");
    }
    if want("forme") {
        // Un sistema, cinque forme (docs/forme.md): la stessa scrivania su telefono, tablet e PC.
        let mut d = new(10);
        d.open(AppKind::Files, None);
        d.open(AppKind::Editor, None);
        type_in(&mut d, "Cara Marta,");
        d.key(Key::Enter, Mods::NONE);
        type_in(&mut d, "lo stesso foglio, su ogni schermo.");
        shot(&mut d, &dir, "forme");
        // La scelta della forma: Impostazioni › Schermo e testo.
        let mut d = new(10);
        d.open_settings("schermo");
        shot(&mut d, &dir, "forme_impostazioni");
        // I verbi dell'app: nella riga del titolo sul telefono, nell'intestazione altrove.
        let mut d = new(10);
        let img = d.fs.all_of(d.fs.home, |k| matches!(k, haiku_desk::fs::Kind::Image { .. }))[0];
        d.open(AppKind::Files, None);
        d.open(AppKind::Preview, Some(img));
        shot(&mut d, &dir, "forme_anteprima");
    }
    if want("telefono") {
        // Il telefono (docs/telefono.md): `HAIKU_TOUCH=1 preview 360 780 DIR telefono`.
        let mut d = new(10);
        shot(&mut d, &dir, "telefono_inizio");
        d.show(Overlay::Launcher);
        shot(&mut d, &dir, "telefono_indice");
        d.type_text("fo");
        shot(&mut d, &dir, "telefono_cerca");
        d.show(Overlay::None);
        d.overlay = Overlay::None;
        let img = d.fs.all_of(d.fs.home, |k| matches!(k, haiku_desk::fs::Kind::Image { .. }))[0];
        d.open(AppKind::Files, None);
        d.open(AppKind::Editor, None);
        type_in(&mut d, "Cara Marta,");
        d.key(Key::Enter, Mods::NONE);
        type_in(&mut d, "lo stesso foglio, sotto il pollice.");
        d.open(AppKind::Preview, Some(img));
        shot(&mut d, &dir, "telefono_app");
        d.show(Overlay::Switcher);
        shot(&mut d, &dir, "telefono_fogli");
        d.overlay = Overlay::None;
        d.notify(AppKind::Files, "Cestino svuotato", "3 elementi eliminati");
        d.notify(AppKind::Messages, "Marta", "Ci vediamo alle 18 in piazza?");
        d.show(Overlay::Notifications);
        shot(&mut d, &dir, "telefono_avvisi");
        d.overlay = Overlay::None;
        d.show(Overlay::Control);
        shot(&mut d, &dir, "telefono_rapide");
    }
    if want("telefono_app") {
        // L'app Telefono (docs/telefono.md §7) nella forma dello schermo: `HAIKU_TOUCH=1 preview 384 640
        // DIR telefono_app` (telefono), `HAIKU_TOUCH=1 … 960 600` (tablet), `… 1280 800` (scrivania),
        // `… 240 320` (a tasti). Sabato 19 dicembre: alle 13:27 le chiamate, alle 21:14 la chiamata.
        use haiku_telefono::{Event, Pagina, K_CTRL};
        let mut d = new(13);
        if d.w < 300 {
            d.set_inputs(haiku_desk::config::Ingressi { tocco: false, pad: false, puntatore: false, celle: false, tasti: true });
        }
        let ora = |d: &mut Desk, hour, min| d.set_time(Time { year: 2026, month: 12, day: 19, hour, min, sec: 0 });
        ora(&mut d, 13, 27);
        let id = d.open(AppKind::Phone, None);
        d.settle(); // Il primo giro legge l'ora e la rubrica; poi i dati di prova delle tavole.
        let a = phone_of(&mut d, id);
        a.t.ph.modem.online = true;
        a.t.esempio();
        a.sync();
        shot(&mut d, &dir, "tel_chiamate");
        // La tastiera: 333 482 19 e l'ultima tessera accesa; sotto chi corrisponde.
        d.key(Key::Char('t'), Mods { ctrl: true, ..Mods::NONE });
        type_in(&mut d, "33348219");
        d.settle();
        let a = phone_of(&mut d, id);
        a.t.lit = Some(('9', a.t.sec + 1));
        a.sync();
        snap(&mut d, &dir, "tel_tastiera");
        // Uno sconosciuto: risponde l'assistente e scrive dal vivo.
        d.key(Key::Esc, Mods::NONE);
        let a = phone_of(&mut d, id);
        (a.t.pagina, a.t.find) = (Pagina::Chiamate, String::new());
        a.t.ph.modem.push(Event::Ringing("+393290001122".into()));
        d.settle();
        let a = phone_of(&mut d, id);
        a.t.voce(false, "Buongiorno, sono il corriere: ho un pacco per lei, sono al portone.");
        a.sync();
        shot(&mut d, &dir, "tel_filtro");
        let a = phone_of(&mut d, id);
        a.t.termina(false);
        // La registrazione di Studio Ferri, ferma sulla proposta di martedì.
        let a = phone_of(&mut d, id);
        a.t.sel = a.t.log.iter().position(|c| c.dur == 843);
        (a.t.pagina, a.t.pos) = (Pagina::Scheda, 50);
        // Il telefono a tasti non ha la scheda né Protezione (si sceglie dal ☰ coi numeri).
        phone_of(&mut d, id).sync();
        if d.w >= 300 {
            shot(&mut d, &dir, "tel_registrata");
            let a = phone_of(&mut d, id);
            a.t.pagina = Pagina::Protezione;
            a.sync();
            shot(&mut d, &dir, "tel_protezione");
        }
        // Sera: Mamma, registrata con l'avviso, la trascrizione dal vivo.
        ora(&mut d, 21, 14);
        let a = phone_of(&mut d, id);
        a.t.pagina = Pagina::Chiamate;
        a.t.chiama("3471125590");
        a.t.ph.modem.push(Event::Connected);
        d.settle();
        let a = phone_of(&mut d, id);
        a.t.key(K_CTRL | 'r' as u32);
        a.t.voce(false, "Allora domenica venite a pranzo? Faccio le lasagne.");
        a.t.voce(true, "Sì, arriviamo verso mezzogiorno.");
        a.t.voce(false, "Portate il pane, che il forno qui è chiuso.");
        a.t.cur.as_mut().unwrap().su = Some(a.t.sec - 272);
        a.sync();
        snap(&mut d, &dir, "tel_chiamata");
        // Il menu vocale della banca diventa pulsanti; «Aspetta per me» tiene la linea.
        let a = phone_of(&mut d, id);
        a.t.termina(false);
        a.t.chiama("800905117");
        a.t.ph.modem.push(Event::Connected);
        d.settle();
        let a = phone_of(&mut d, id);
        a.t.voce(false, "Per conto e carte premi 1, per mutui e prestiti premi 2. Per parlare con un operatore prema 9.");
        a.t.comando(5);
        a.t.cur.as_mut().unwrap().su = Some(a.t.sec - 95);
        a.sync();
        snap(&mut d, &dir, "tel_menu_vocale");
    }
    if want("tastierino") {
        // Telefono a tasti (docs/tastierino.md): `HAIKU_PAD=1 preview 240 320 DIR tastierino`.
        let mut d = new(10);
        d.set_inputs(haiku_desk::config::Ingressi { tocco: false, pad: false, puntatore: false, celle: false, tasti: true });
        shot(&mut d, &dir, "tastierino_inizio");
        // Menu a icone (Symbian), a elenco (tasto sinistro), cartella «Altre app» (ultima voce).
        d.show(Overlay::Launcher);
        for _ in 0..3 { d.key(Key::Right, Mods::NONE); }
        shot(&mut d, &dir, "tastierino_indice");
        let alt = Mods { alt: true, ..Mods::NONE };
        d.event(haiku_desk::input::Event::ModsDown(alt));
        d.event(haiku_desk::input::Event::ModsUp(Mods::NONE));
        shot(&mut d, &dir, "tastierino_elenco");
        d.event(haiku_desk::input::Event::ModsDown(alt));
        d.event(haiku_desk::input::Event::ModsUp(Mods::NONE));
        for _ in 0..4 { d.key(Key::Left, Mods::NONE); }
        shot(&mut d, &dir, "tastierino_fondo");
        d.key(Key::Enter, Mods::NONE);
        shot(&mut d, &dir, "tastierino_altre");
        d.overlay = Overlay::None;
        d.open(AppKind::Phone, None);
        type_in(&mut d, "3401234567");
        shot(&mut d, &dir, "tastierino_telefono");
        d.open(AppKind::Messages, None);
        shot(&mut d, &dir, "tastierino_messaggi");
        let f = d.fs.lookup(d.fs.downloads, "Amici.vcf");
        d.open(AppKind::Contacts, f);
        shot(&mut d, &dir, "tastierino_rubrica");
        d.open_settings("");
        shot(&mut d, &dir, "tastierino_impostazioni");
        d.open(AppKind::Photos, None);
        shot(&mut d, &dir, "tastierino_foto");
        d.key(Key::Right, Mods::NONE);
        d.key(Key::Down, Mods::NONE);
        d.key(Key::Enter, Mods::NONE);
        shot(&mut d, &dir, "tastierino_foto_visore");
    }
    if want("tastierino_browser") {
        // Browser sul telefono a tasti: numeri sui collegamenti, 1-9 li apre.
        haiku_desk::apps::web::set_net(fake_net);
        let mut d = new(10);
        d.set_inputs(haiku_desk::config::Ingressi { tocco: false, pad: false, puntatore: false, celle: false, tasti: true });
        d.open(AppKind::Browser, None);
        d.key(Key::Char('l'), Mods { ctrl: true, ..Mods::NONE });
        type_in(&mut d, "carta.haikuos.org");
        d.key(Key::Enter, Mods::NONE);
        d.settle();
        let mut scratch = vec![0u32; d.dw as usize * d.dh as usize];
        d.frame(&mut scratch, d.dw as usize);
        d.settle();
        shot(&mut d, &dir, "tastierino_browser");
    }
    if want("tastierino_app") {
        // Ogni app sullo schermo del telefono a tasti: serve a scegliere quali stanno nel menu.
        use haiku_desk::app::ALL_APPS;
        for (i, k) in ALL_APPS.iter().enumerate() {
            let mut d = new(10);
            d.set_inputs(haiku_desk::config::Ingressi { tocco: false, pad: false, puntatore: false, celle: false, tasti: true });
            d.open(*k, None);
            shot(&mut d, &dir, &format!("tapp{:02}_{}", i, k.name().replace(' ', "_")));
        }
    }
    if want("terminale") {
        // La scrivania intera in caratteri: `preview 640 384 DIR terminale` = 80×24 celle.
        let mut d = new(10);
        d.set_inputs(haiku_desk::config::Ingressi { tocco: false, pad: false, puntatore: false, celle: true, tasti: false });
        d.open(AppKind::Files, None);
        cells(&mut d, &dir, "terminale");
        // F10 come lo manda un terminale: il ☰ del foglio davanti.
        for e in haiku_desk::celle::tasti(b"\x1b[21~") {
            d.event(e);
        }
        cells(&mut d, &dir, "terminale_menu");
        // Ctrl+Spazio: l'Indice.
        for e in haiku_desk::celle::tasti(b"\x1b\x00") {
            d.event(e);
        }
        cells(&mut d, &dir, "terminale_indice");
    }
    if want("night") {
        // La sera la carta si scalda; lo scuro (la notte) resta a scelta.
        let mut d = new(22);
        d.open(AppKind::Terminal, None);
        d.right(d.w / 2 + 200, d.h / 2 + 100);
        shot(&mut d, &dir, "desk_sera");
        d.cfg.mode = haiku_desk::config::Mode::Dark;
        d.restyle();
        shot(&mut d, &dir, "desk_notte");
    }
}

/// Un'app con due lavori lunghi, che vanno avanti da fuori.
struct Lavora(std::rc::Rc<std::cell::RefCell<Vec<haiku_desk::app::Lavoro>>>);
impl haiku_desk::app::App for Lavora {
    fn kind(&self) -> AppKind {
        AppKind::Photos
    }
    fn title(&self, _: &haiku_desk::fs::Fs) -> String {
        "Lavora".into()
    }
    fn size(&self) -> (i32, i32) {
        (400, 300)
    }
    fn draw(&mut self, _: &mut haiku_desk::app::Ctx, _: &mut haiku_desk::paint::Painter, _: haiku_desk::geom::Rect, _: bool) {}
    fn lavori(&self) -> Vec<haiku_desk::app::Lavoro> {
        self.0.borrow().clone()
    }
    fn ferma(&mut self, n: usize) {
        self.0.borrow_mut().remove(n);
    }
}
