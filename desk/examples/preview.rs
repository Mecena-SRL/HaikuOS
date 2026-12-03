//! Anteprime della scrivania sull'host: `preview <larghezza> <altezza> <cartella>`.
//! Scrive una PNG per scena (desktop, file, foto, musica, impostazioni, overlay).
#[path = "common/png.rs"]
mod png;
use haiku_desk::app::AppKind;
use haiku_desk::apps::files::{Files, View};
use haiku_desk::input::{Key, Mods};
use haiku_desk::{Desk, Overlay, Time};

fn shot(d: &mut Desk, dir: &str, name: &str) {
    d.settle();
    let (w, h) = (d.dw as usize, d.dh as usize);
    let mut buf = vec![0u32; w * h];
    let t0 = std::time::Instant::now();
    d.frame(&mut buf, w);
    let ms = t0.elapsed().as_millis();
    png::write(&format!("{}/{}_{}x{}.png", dir, name, w, h), w, h, &buf);
    eprintln!("{name}: {ms} ms");
}

fn files_of(d: &mut Desk, id: u32) -> &mut Files {
    let a = d.app_of(id).unwrap();
    unsafe { &mut *(a.as_mut() as *mut dyn haiku_desk::app::App as *mut Files) }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let w: i32 = a.get(1).and_then(|s| s.parse().ok()).unwrap_or(1920);
    let h: i32 = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(1080);
    let dir = a.get(3).cloned().unwrap_or("/tmp".into());
    let only = a.get(4).cloned();
    let scale = if w >= 2560 { 512 } else { 256 };
    let want = |n: &str| only.as_deref().map_or(true, |o| o == n);
    let new = |hour: u32| {
        let mut d = Desk::new(w, h, scale);
        d.set_time(Time { year: 2026, month: 12, day: 1, hour, min: 30, sec: 0 });
        d.tick(1000);
        d
    };
    if want("browser") {
        let mut d = new(10);
        d.open(AppKind::Browser, None);
        shot(&mut d, &dir, "desk_browser");
    }
    for (n, k) in [("calendario", AppKind::Calendar), ("orologio", AppKind::Clock), ("contatti", AppKind::Contacts), ("posta", AppKind::Mail)] {
        if want(n) {
            let mut d = new(10);
            d.open(k, None);
            shot(&mut d, &dir, &format!("desk_{n}"));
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
    for (n, sel) in [("caratteri", 0), ("caratteri_corsivo", 12)] {
        if !want(n) {
            continue;
        }
        let mut d = new(10);
        let id = d.open(AppKind::Fonts, None);
        let a = d.app_of(id).unwrap();
        let v = unsafe { &mut *(a.as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::fonts_view::FontsView) };
        v.sel = sel;
        d.pointer(d.w / 2, d.h - 40);
        shot(&mut d, &dir, n);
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
        for (v, name) in [(View::Icons, "icone"), (View::List, "elenco"), (View::Columns, "colonne"), (View::Gallery, "galleria")] {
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
    }
    if want("photos") {
        let mut d = new(10);
        let id = d.open(AppKind::Photos, None);
        d.zoom(id);
        shot(&mut d, &dir, "desk_foto");
        let first = {
            let ph = d.app_of(id).unwrap();
            let ph = unsafe { &mut *(ph.as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::photos::Photos) };
            let fsr: *const haiku_desk::fs::Fs = &d.fs;
            let l = ph.photos(unsafe { &*fsr });
            ph.show(l[3]);
            ph.info = true;
            ph.editing = true;
            l[3]
        };
        let _ = first;
        shot(&mut d, &dir, "desk_foto_visore");
    }
    for (n, k, file) in [("diapason", AppKind::Diapason, "Prima.diapason"), ("moviola", AppKind::Moviola, "Vacanze.moviola"), ("lumen", AppKind::Lumen, "Sfumatura.png")] {
        if want(n) {
            let mut d = new(10);
            let f = d.fs.all_of(d.fs.home, |_| true).into_iter().find(|&i| d.fs.node(i).name == file);
            let id = d.open(k, f);
            d.zoom(id);
            shot(&mut d, &dir, &format!("desk_{n}"));
        }
    }
    biblioteca(&new, &want, &dir);
    if want("music") {
        let mut d = new(21);
        let song = d.fs.all_of(d.fs.music, |k| matches!(k, haiku_desk::fs::Kind::Audio { .. }))[2];
        let id = d.open(AppKind::Music, Some(song));
        d.zoom(id);
        d.tick(5000);
        d.tick(40000);
        shot(&mut d, &dir, "desk_musica");
        let vid = d.fs.all_of(d.fs.movies, |k| matches!(k, haiku_desk::fs::Kind::Video { .. }))[1];
        d.open(AppKind::Music, Some(vid));
        d.tick(45000);
        d.tick(47000);
        shot(&mut d, &dir, "desk_video");
    }
    if want("settings") {
        let mut d = new(10);
        let id = d.open(AppKind::Settings, None);
        shot(&mut d, &dir, "desk_impostazioni");
        let _ = id;
    }
    if want("overlays") {
        let mut d = new(10);
        d.open(AppKind::Files, None);
        d.open(AppKind::Terminal, None);
        d.open(AppKind::Music, None);
        d.open(AppKind::Calculator, None);
        d.show(Overlay::Mission);
        shot(&mut d, &dir, "desk_mission");
        d.type_text("fo");
        shot(&mut d, &dir, "desk_attivita_ricerca");
        d.query.set("");
        d.overlay = Overlay::None;
        d.show(Overlay::Launcher);
        shot(&mut d, &dir, "desk_menu_app");
        d.show(Overlay::None);
        d.show(Overlay::Spotlight);
        d.type_text("foto");
        shot(&mut d, &dir, "desk_spotlight");
        d.overlay = Overlay::None;
        d.show(Overlay::Control);
        shot(&mut d, &dir, "desk_controllo");
        d.overlay = Overlay::None;
        d.notify(AppKind::Files, "Cestino svuotato", "3 elementi eliminati");
        d.notify(AppKind::Music, "In riproduzione", "Neve sul lago — Trio Aurora");
        d.show(Overlay::Notifications);
        shot(&mut d, &dir, "desk_notifiche");
        d.overlay = Overlay::None;
        d.show(Overlay::Launchpad);
        shot(&mut d, &dir, "desk_applicazioni");
        d.overlay = Overlay::None;
        d.key(Key::Tab, Mods::CMD);
        shot(&mut d, &dir, "desk_cmdtab");
        d.overlay = Overlay::None;
        d.lock();
        shot(&mut d, &dir, "desk_blocco");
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
        // Spotlight nei documenti, con anteprima.
        let mut d = new(10);
        d.show(Overlay::Spotlight);
        d.type_text("monolite");
        shot(&mut d, &dir, "desk_spotlight_contenuti");
        // Launchpad con una cartella aperta.
        let mut d = new(10);
        d.show(Overlay::Launchpad);
        let (a, b) = (d.lp_cell(1), d.lp_cell(2));
        d.drag_mouse(a.cx(), a.cy() - 10, b.cx(), b.cy() - 10);
        shot(&mut d, &dir, "desk_launchpad_cartella_creata");
        let c = d.lp_cell(1);
        d.click(c.cx(), c.cy() - 10);
        shot(&mut d, &dir, "desk_launchpad_cartella");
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
    if want("night") {
        let mut d = new(22);
        d.open(AppKind::Terminal, None);
        d.right(d.w / 2 + 200, d.h / 2 + 100);
        shot(&mut d, &dir, "desk_notte");
    }
}

/// Biblioteca: una scena per vista (`biblioteca-<vista>`), con libri già iniziati.
fn biblioteca(new: &dyn Fn(u32) -> Desk, want: &dyn Fn(&str) -> bool, dir: &str) {
    const PIN: &str = "biblioteca:Le avventure di Pinocchio.epub";
    const CAN: &str = "biblioteca:Cantico delle creature.pdf";
    const MAN: &str = "biblioteca:manuali/haikuos.md";
    let scenes: [(&str, u32, &[&str]); 17] = [
        ("home", 10, &["home"]),
        ("home-notte", 22, &["home"]),
        ("libreria", 10, &["sezione:1"]),
        ("elenco", 10, &["sezione:1", "elenco"]),
        ("manuali", 10, &["sezione:6"]),
        ("info", 10, &["sezione:1", "info:biblioteca:Le avventure di Pinocchio.epub", "info_t"]),
        ("vuota", 10, &["raccolta:Viaggi", "sezione:8"]),
        ("lettura", 10, &["leggi:biblioteca:Le avventure di Pinocchio.epub", "pos:900", "evidenzia:un pezzo di legno da caminetto|0|Il legno parla!", "evidenzia:Figuratevi come rimase|3|", "segno"]),
        ("indice", 10, &["leggi:biblioteca:Le avventure di Pinocchio.epub", "pos:3000", "indice:0"]),
        ("note", 10, &["leggi:biblioteca:Le avventure di Pinocchio.epub", "pos:3000", "evidenzia:Questo legno è capitato a tempo|1|Inizia tutto qui", "evidenzia:Non mi picchiar tanto forte|0|", "segno", "indice:2"]),
        ("aspetto", 10, &["leggi:biblioteca:Le avventure di Pinocchio.epub", "pos:900", "tema:2", "aspetto"]),
        ("cerca", 10, &["leggi:biblioteca:Le avventure di Pinocchio.epub", "pos:900", "cerca:legno"]),
        ("evidenzia", 10, &["leggi:biblioteca:Le avventure di Pinocchio.epub", "pos:900", "seleziona:si rallegrò tutto"]),
        ("nota", 10, &["leggi:biblioteca:Le avventure di Pinocchio.epub", "pos:900", "evidenzia:si rallegrò tutto|2|", "nota:0"]),
        ("notte", 10, &["leggi:biblioteca:Le avventure di Pinocchio.epub", "pos:5200", "tema:6", "giustifica"]),
        ("pdf", 10, &["leggi:biblioteca:Cantico delle creature.pdf"]),
        ("manuale", 10, &["leggi:biblioteca:manuali/haikuos.md", "pos:1500", "tema:0"]),
    ];
    let prepare = |d: &mut Desk, id: u32| {
        // libri già iniziati per «Continua a leggere»
        let q = d.fs.all_of(d.fs.home, |_| true).into_iter().find(|&i| d.fs.node(i).name == "Il quaderno.md").map(|i| d.fs.path(i)).unwrap();
        let a = d.app_of(id).unwrap();
        for (p, pos) in [(CAN, 300), (MAN, 2500), (q.as_str(), 1800), (PIN, 4200)] {
            a.goto(&format!("leggi:{p}"));
            a.goto(&format!("pos:{pos}"));
        }
        a.goto("da_leggere:biblioteca:manuali/lumen.md");
        a.goto("da_leggere:biblioteca:manuali/diapason.md");
        a.goto("finito:biblioteca:manuali/mcp.md");
        a.goto("raccolta:Estate");
        a.goto("home");
    };
    for (name, hour, steps) in scenes {
        let n = format!("biblioteca-{name}");
        if !want(&n) && !want("biblioteca") {
            continue;
        }
        let mut d = new(hour);
        let id = d.open(AppKind::Biblioteca, None);
        d.zoom(id);
        prepare(&mut d, id);
        for s in steps {
            d.app_of(id).unwrap().goto(s);
        }
        d.pointer(d.w - 4, d.h - 4);
        shot(&mut d, dir, &n);
    }
    // voltapagina a metà: scorrimento e arricciata
    for (name, curl) in [("scorri", false), ("arriccia", true)] {
        let n = format!("biblioteca-{name}");
        if !want(&n) && !want("biblioteca") {
            continue;
        }
        let mut d = new(10);
        let id = d.open(AppKind::Biblioteca, None);
        d.zoom(id);
        let a = d.app_of(id).unwrap();
        a.goto(&format!("leggi:{PIN}"));
        a.goto("pos:2500");
        if curl {
            a.goto("arriccia");
        }
        d.settle();
        let (w, h) = (d.dw as usize, d.dh as usize);
        let mut buf = vec![0u32; w * h];
        d.frame(&mut buf, w);
        d.app_of(id).unwrap().goto("voltando:150");
        let t = d.now;
        d.tick(t);
        d.frame(&mut buf, w);
        png::write(&format!("{}/{}_{}x{}.png", dir, n, w, h), w, h, &buf);
    }
}
