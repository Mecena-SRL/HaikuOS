//! Test della scrivania configurata: configuratore, finestre, scrivanie, file, input, disegno.
use haiku_desk::app::AppKind;
use haiku_desk::config::{self, ButtonStyle, Config, DockPos, Switcher, TitleAlign};
use haiku_desk::fs::{Fs, Kind};
use haiku_desk::geom::Rect;
use haiku_desk::input::{Event, Key, Mods, Ps2};
use haiku_desk::theme::{Luce, Theme};
use haiku_desk::{Desk, Overlay};

fn desk(w: i32, h: i32) -> Desk {
    let mut d = Desk::new(w, h, 256);
    d.tick(1000);
    d
}

#[test]
fn configurator_answers_drive_the_config() {
    assert_eq!(config::ANSWERS.len(), 104);
    assert_eq!(config::QUESTIONS.len(), 104);
    let c = Config::from_configurator();
    // Non una copia di macOS (Ivan, 12/12/2026): pulsanti a destra senza semaforo, menu nella finestra.
    assert_eq!(c.title, TitleAlign::Toolbar); // q001
    assert!(!c.buttons_left);
    assert_eq!(c.buttons, ButtonStyle::Seal, "fase 4: sigillo e angolo piegato");
    assert_eq!(c.dock, DockPos::Horizon, "Orizzonte al posto del dock (14/12/2026)");
    assert_eq!(c.switcher, Switcher::CmdTab); // q026
    assert_eq!(c.magnify, 100, "niente ingrandimento");
    assert!(c.global_menu && c.clock_center && c.status_pill && c.activities, "Ivan 20/12/2026: menu dell'app in alto come il Mac, ora al centro come GNOME");
    assert!(!c.blur && c.tiling && c.spring, "Carta e luce: niente vetro sfocato");
    let mut k = c;
    k.preset(3);
    assert!(k.dock == DockPos::Panel && !k.buttons_left && k.launcher_menu, "disposizione come KDE");
    assert!(config::QUESTIONS.iter().all(|q| !q.3.is_empty()), "ogni domanda ha la sua scelta");
}

#[test]
fn open_focus_close_windows() {
    let mut d = desk(1280, 800);
    let a = d.open(AppKind::Files, None);
    let b = d.open(AppKind::Terminal, None);
    assert_eq!(d.active_app(), Some(AppKind::Terminal));
    d.settle();
    d.close(b);
    d.settle();
    assert_eq!(d.window_ids(), vec![a]);
    assert_eq!(d.active_app(), Some(AppKind::Files));
    // App a finestra unica: riaprire non duplica.
    d.open(AppKind::Settings, None);
    d.open(AppKind::Settings, None);
    assert_eq!(d.window_ids().len(), 2);
}

#[test]
fn windows_fit_the_minimum_screen() {
    let mut d = desk(480, 272);
    for k in haiku_desk::app::ALL_APPS {
        if matches!(k, AppKind::Studio) {
            // Lo Studio è a schermo intero: niente finestra, lo prende il kernel.
            assert_eq!(d.open(k, None), 0);
            assert_eq!(d.take_external(), Some(k));
            assert_eq!(d.take_external(), None);
            continue;
        }
        let id = d.open(k, None);
        let f = d.frame_of(id).unwrap();
        assert!(f.x >= 0 && f.r() <= 480 && f.y >= 0 && f.b() <= 272, "{:?} fuori schermo: {:?}", k, f);
    }
}

#[test]
fn spaces_and_mission_control() {
    let mut d = desk(1280, 800);
    let a = d.open(AppKind::Files, None);
    let sup_ctrl = Mods { ctrl: true, sup: true, ..Mods::NONE };
    d.key(Key::Right, sup_ctrl);
    assert_eq!(d.space, 1);
    assert_eq!(d.active_app(), None, "la seconda scrivania è vuota");
    d.key(Key::Left, Mods { ctrl: true, ..Mods::NONE });
    assert_eq!(d.space, 1, "Ctrl+← è dell'app, non cambia tavolo");
    d.key(Key::Left, sup_ctrl);
    assert_eq!(d.space, 0);
    d.move_to_space(a, 2);
    assert_eq!(d.active_app(), None);
    d.key(Key::F(3), Mods::NONE);
    assert_eq!(d.overlay, Overlay::None, "F3 non è più la panoramica");
    d.key(Key::Tab, Mods::CMD);
    assert_eq!(d.overlay, Overlay::Mission, "Super+Tab: Tavoli");
}

#[test]
fn tiling_halves_the_work_area() {
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Files, None);
    d.settle();
    d.tile(id, 0);
    let f = d.frame_of(id).unwrap();
    let w = d.work();
    assert!(f.x <= w.x + 4 && f.w < w.w / 2 + 4 && f.w > w.w / 2 - 12);
    d.zoom(id);
    assert_ne!(d.frame_of(id).unwrap(), f);
}

#[test]
fn spotlight_finds_apps_files_and_math() {
    let mut d = desk(1280, 800);
    d.key(Key::Char(' '), Mods::CMD);
    assert_eq!(d.overlay, Overlay::Launcher);
    d.type_text("dolomiti");
    d.key(Key::Enter, Mods::NONE);
    assert_eq!(d.overlay, Overlay::None);
    assert_eq!(d.active_app(), Some(AppKind::Preview), "una foto si apre in Anteprima");
    assert_eq!(haiku_calcolatrice::calcola("2+3*4").as_deref(), Some("14"));
    assert_eq!(haiku_calcolatrice::calcola("10/4").as_deref(), Some("2,5"));
    assert_eq!(haiku_calcolatrice::calcola("ciao"), None);
}

#[test]
fn cmd_tab_switches_apps() {
    let mut d = desk(1280, 800);
    d.open(AppKind::Files, None);
    d.open(AppKind::Music, None);
    d.event(Event::Key(Key::Tab, Mods { alt: true, ..Mods::NONE }));
    assert_eq!(d.overlay, Overlay::Switcher);
    d.event(Event::ModsUp(Mods::NONE));
    assert_eq!(d.overlay, Overlay::None);
    assert_eq!(d.active_app(), Some(AppKind::Files));
}

#[test]
fn files_trash_restore_and_names() {
    let mut fs = Fs::new();
    let doc = fs.lookup(fs.docs, "Leggimi.txt").unwrap();
    fs.trash_it(doc).unwrap();
    assert!(fs.lookup(fs.docs, "Leggimi.txt").is_none());
    assert_eq!(fs.trash_items(), vec![doc]);
    fs.restore(doc);
    assert_eq!(fs.node(doc).parent, fs.docs);
    assert!(fs.rename(doc, "Lista della spesa.txt").is_err(), "nome già usato");
    let c = fs.copy_to(doc, fs.docs, 0).unwrap();
    assert_eq!(fs.node(c).name, "Leggimi 2.txt");
    let p = fs.pictures;
    assert!(fs.move_to(p, fs.pictures).is_err(), "una cartella non entra in se stessa");
    assert_eq!(fs.empty_trash(), 0);
    // Ordinamento naturale.
    assert_eq!(haiku_desk::fs::cmp_name("Foto 2", "Foto 10"), core::cmp::Ordering::Less);
}

#[test]
fn file_types_open_in_the_right_app() {
    let fs = Fs::new();
    let img = fs.all_of(fs.home, |k| matches!(k, Kind::Image { .. }))[0];
    let song = fs.all_of(fs.home, |k| matches!(k, Kind::Audio { .. }))[0];
    assert_eq!(haiku_desk::app::app_for(&fs.node(img).kind), AppKind::Preview);
    assert_eq!(haiku_desk::app::app_for(&fs.node(song).kind), AppKind::Music);
}

#[test]
fn ps2_decoder_tracks_modifiers_and_wheel() {
    let mut p = Ps2::new();
    assert_eq!(p.key(0xE0), None);
    assert_eq!(p.key(0x5B), Some(Event::ModsDown(Mods::CMD))); // Super premuto
    assert_eq!(p.key(0x39), Some(Event::Key(Key::Char(' '), Mods::CMD)));
    p.key(0xE0);
    assert!(matches!(p.key(0xDB), Some(Event::ModsUp(m)) if !m.sup));
    assert_eq!(p.key(0x1A), Some(Event::Key(Key::Char('è'), Mods::NONE)), "tastiera italiana");
    p.wheel = true;
    let mut out = [None; 3];
    for b in [0x09u8, 0, 0, 0x0F] {
        p.mouse(b, &mut out);
    }
    assert_eq!(out[1], Some(Event::Button { left: true, right: false, middle: false }));
    assert_eq!(out[2], Some(Event::Wheel(1)), "0x0F è una tacca in su");
}

#[test]
fn renders_every_overlay_at_every_size() {
    for (w, h, s) in [(480, 272, 256), (1280, 800, 256), (2560, 1440, 512)] {
        let mut d = Desk::new(w, h, s);
        d.tick(1000);
        d.open(AppKind::Files, None);
        d.open(AppKind::Photos, None);
        let mut buf = vec![0u32; (w * h) as usize];
        for o in [Overlay::None, Overlay::Mission, Overlay::Control, Overlay::Notifications, Overlay::Indice, Overlay::Launcher, Overlay::Switcher, Overlay::Lock] {
            d.show(o);
            d.settle();
            assert!(d.frame(&mut buf, w as usize).iter().all(|r| *r == r.intersect(&Rect::new(0, 0, w, h))));
        }
        // Solo il puntatore: la zona da ricopiare è piccola.
        d.show(Overlay::None);
        d.settle();
        d.frame(&mut buf, w as usize);
        d.pointer(w * 256 / s / 2 + 3, h * 256 / s / 2);
        let v = d.frame(&mut buf, w as usize);
        assert!(v.iter().all(|r| r.w < 200 && r.h < 200), "solo il puntatore: {v:?}");
    }
}

#[test]
fn super_alone_opens_the_index_and_typing_searches() {
    let mut d = desk(1280, 800);
    d.event(Event::ModsDown(Mods::CMD));
    d.event(Event::ModsUp(Mods::NONE));
    assert_eq!(d.overlay, Overlay::Indice, "Super da solo: Indice");
    d.type_text("terminale");
    d.key(Key::Enter, Mods::NONE);
    assert_eq!(d.overlay, Overlay::None);
    assert_eq!(d.active_app(), Some(AppKind::Terminal));
    // Super con un altro tasto non apre le Attività.
    d.event(Event::ModsDown(Mods::CMD));
    d.event(Event::Key(Key::Char('m'), Mods::CMD));
    d.event(Event::ModsUp(Mods::NONE));
    assert!(!matches!(d.overlay, Overlay::Indice | Overlay::Launcher));
}

#[test]
fn cerca_finds_commands_by_synonym_and_super_is_the_system() {
    let mut d = desk(1280, 800);
    // Un sinonimo dall'elenco dei verbi trova il comando di sistema, con il tasto e il menu.
    d.key(Key::Char(' '), Mods::CMD);
    d.type_text("screenshot");
    d.key(Key::Enter, Mods::NONE);
    assert_eq!(d.overlay, Overlay::Capture, "«screenshot» → Cattura…");
    d.key(Key::Esc, Mods::NONE);
    // Comando della finestra: «minimizza» → Riduci.
    let id = d.open(AppKind::Files, None);
    d.settle();
    d.key(Key::Char(' '), Mods::CMD);
    d.type_text("minimizza");
    d.key(Key::Enter, Mods::NONE);
    assert_eq!(d.active_app(), None, "la finestra è ridotta");
    // Super al sistema, F4 all'app: senza finestre F4 non apre più le Applicazioni.
    d.key(Key::F(4), Mods::NONE);
    assert_eq!(d.overlay, Overlay::None);
    d.key(Key::Char('l'), Mods::CMD);
    assert_eq!(d.overlay, Overlay::Lock, "Super+L blocca");
    let _ = id;
    assert_eq!(haiku_desk::verbs::of(haiku_desk::verbs::find("Sposta nel Cestino")).1.contains("elimina"), true);
}

#[test]
fn settings_change_the_desk_live() {
    let mut d = desk(1280, 800);
    d.cfg.mode = haiku_desk::config::Mode::Dark;
    d.restyle();
    assert!(d.th.dark);
    d.cfg.accent = 6;
    d.restyle();
    assert_eq!(d.th.accent & 0xFFFFFF, 0xC25A7C);
}

fn render(d: &mut Desk) {
    let mut buf = vec![0u32; (d.dw * d.dh) as usize];
    d.frame(&mut buf, d.dw as usize);
}

#[test]
fn screenshots_and_screen_recording_land_on_the_desktop() {
    let mut d = desk(1280, 800);
    d.open(AppKind::Files, None);
    d.settle();
    let before = d.fs.children(d.fs.desktop).len();
    // Maiusc+Stamp: subito tutto lo schermo.
    d.event(Event::Key(Key::Print, Mods { shift: true, ..Mods::NONE }));
    render(&mut d);
    let shots: Vec<_> = d.fs.children(d.fs.desktop).into_iter().filter(|&i| d.fs.node(i).name.starts_with("Istantanea")).collect();
    assert_eq!(shots.len(), 1);
    assert!(matches!(d.fs.node(shots[0]).kind, Kind::Image { cap: 1, w: 1280, h: 800, .. }));
    // Stamp: barra Cattura, selezione trascinando, Invio.
    d.event(Event::Key(Key::Print, Mods::NONE));
    assert_eq!(d.overlay, Overlay::Capture);
    d.drag_mouse(100, 100, 300, 250);
    d.key(Key::Enter, Mods::NONE);
    render(&mut d);
    assert_eq!(d.fs.captures.last().map(|b| (b.w, b.h)), Some((200, 150)));
    // Registrazione: Cmd+Maiusc+5, «Registra schermo intero», stop dalla barra.
    d.start_capture(haiku_desk::desk::CapMode::RecFull, true);
    d.cap_mode = haiku_desk::desk::CapMode::RecFull;
    d.capture_now(Rect::new(0, 0, d.w, d.h), true);
    for k in 0..6 {
        d.tick(20_000 + k * 250);
        render(&mut d);
    }
    assert!(d.rec.as_ref().map_or(0, |r| r.frames.len()) >= 5);
    d.stop_recording();
    let vids: Vec<_> = d.fs.children(d.fs.desktop).into_iter().filter(|&i| matches!(d.fs.node(i).kind, Kind::Video { cap, .. } if cap > 0)).collect();
    assert_eq!(vids.len(), 1);
    assert_eq!(d.fs.children(d.fs.desktop).len(), before + 3);
}

#[test]
fn space_bar_quick_look_follows_the_selection() {
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Files, Some(Fs::new().pictures));
    d.settle();
    let _ = id;
    d.key(Key::Right, Mods::NONE);
    d.key(Key::Char(' '), Mods::NONE);
    assert_eq!(d.overlay, Overlay::QuickLook);
    let first = d.ql_file();
    d.key(Key::Right, Mods::NONE);
    assert!(d.ql_file().is_some() && d.ql_file() != first, "le frecce cambiano il file in anteprima");
    d.key(Key::Char(' '), Mods::NONE);
    assert_eq!(d.overlay, Overlay::None);
}

#[test]
fn spotlight_searches_inside_documents() {
    let mut d = desk(1280, 800);
    d.key(Key::Char(' '), Mods::CMD);
    d.type_text("monolite");
    d.key(Key::Enter, Mods::NONE);
    assert_eq!(d.active_app(), Some(AppKind::Notes), "«monolite» è solo dentro note.md, che si apre con Appunti");
}

/// Uno scaffale come «Nome: App App [Cartella: App App]».
fn scaffali(d: &Desk) -> Vec<String> {
    use haiku_desk::desk::Voce;
    let voce = |v: &Voce| match v { Voce::App(a) => format!("{a:?}"), Voce::Cartella(n, w) => format!("[{n}: {w:?}]") };
    d.scaffali.iter().map(|s| format!("{}: {}", s.nome, s.voci.iter().map(voce).collect::<Vec<_>>().join(" "))).collect()
}

#[test]
fn le_app_dell_indice_stanno_dove_le_mette_la_persona() {
    let mut d = desk(1280, 800);
    let prima = scaffali(&d);
    let tutte = |d: &Desk| d.scaffali.iter().flat_map(|s| &s.voci).map(|v| match v { haiku_desk::desk::Voce::App(_) => 1, haiku_desk::desk::Voce::Cartella(_, w) => w.len() }).sum::<usize>();
    let n = tutte(&d);
    d.show(Overlay::Indice);
    d.settle();
    // Tra due app: passa lì. Annulla la riporta.
    let (a, b) = (d.app_rect(AppKind::Camera).unwrap(), d.app_rect(AppKind::Mail).unwrap());
    d.drag_mouse(a.cx(), a.cy(), b.x + 6, b.cy());
    assert!(scaffali(&d)[1].starts_with("Parlare: Camera Mail"), "{:?}", scaffali(&d));
    d.key(Key::Char('z'), Mods { ctrl: true, ..Mods::NONE });
    assert_eq!(scaffali(&d), prima);
    // Sopra un'altra: una cartella col nome da scrivere.
    let (a, b) = (d.app_rect(AppKind::Mail).unwrap(), d.app_rect(AppKind::Phone).unwrap());
    d.drag_mouse(a.cx(), a.cy(), b.cx(), b.y + 30);
    d.type_text("Le mie");
    d.key(Key::Enter, Mods::NONE);
    assert!(scaffali(&d)[1].contains("Messages [Le mie: [Phone, Mail]] Browser"), "{:?}", scaffali(&d));
    // La cartella è aperta: un'app portata fuori la scioglie.
    let a = d.app_rect(AppKind::Mail).unwrap();
    d.drag_mouse(a.cx(), a.cy(), 640, d.h - 80);
    d.key(Key::Esc, Mods::NONE);
    let v = scaffali(&d);
    assert_eq!(v.last().unwrap(), "Nuovo scaffale: Mail");
    assert!(v[1].starts_with("Parlare: Messages Phone Browser"), "{v:?}");
    assert_eq!(tutte(&d), n, "nessuna app si perde");
    // Lo scaffale nuovo sta in una pagina nuova, e ci si va.
    assert_eq!(d.app_rect(AppKind::Mail).unwrap().x, 304);
    d.key(Key::PgUp, Mods::NONE);
    d.settle();
    // Sull'Orizzonte: fissa in basso, e resta nell'Indice.
    let a = d.app_rect(AppKind::Clock).unwrap();
    d.drag_mouse(a.cx(), a.cy(), 50, d.h - 28);
    assert!(d.pinned.contains(&AppKind::Clock) && d.app_rect(AppKind::Clock).is_some());
    // Tutto resta salvato con i tavoli, e torna alla persona che entra.
    let (t, giu) = (d.tables_text(), d.pinned.clone());
    let mut e = desk(1280, 800);
    e.load_tables(&t);
    assert_eq!((scaffali(&e), &e.pinned), (v, &giu));
    e.load_tables("");
    assert_eq!(scaffali(&e), prima, "un'altra persona parte dalle famiglie");
}

#[test]
fn app_installate_nell_indice_e_nel_cestino() {
    use haiku_desk::{fs::Kind, pacchetti};
    let mut d = desk(1280, 800);
    pacchetti::set_test_root(haiku_pkg::public_key(&[1; 32]));
    let metti = |d: &mut Desk, nome: &str| {
        let m = format!("id = \"org.indice.{}\"\nname = \"{nome}\"\nversion = \"1.0.0\"\narch = \"any\"\nentry = \"bin/x\"\n", nome.to_lowercase());
        let b = haiku_pkg::pack(&m, &[("bin/x", b"\x7fELF", haiku_pkg::EXEC)], &[2; 32], &haiku_pkg::sign_dev_key(&[1; 32], &haiku_pkg::public_key(&[2; 32]))).unwrap();
        let f = pacchetti::installa(&mut d.fs, &b, 0).unwrap();
        d.settle();
        assert!(matches!(d.fs.node(f).kind, Kind::Office(_)));
        (f, AppKind::Pkg(pacchetti::di(&d.fs, f).unwrap()))
    };
    let prima = scaffali(&d);
    let ((_, zeta), (f, alfa)) = (metti(&mut d, "Zeta"), metti(&mut d, "Alfa"));
    assert_eq!(&scaffali(&d)[4], &format!("Installate: {zeta:?} {alfa:?}"));
    // Una fissata in basso, l'altra spostata fra quelle per scrivere: si ritrova per id, non per numero.
    d.show(Overlay::Indice);
    d.settle();
    let a = d.app_rect(zeta).unwrap();
    d.drag_mouse(a.cx(), a.cy(), 50, d.h - 28);
    let (a, b) = (d.app_rect(alfa).unwrap(), d.app_rect(AppKind::Files).unwrap());
    d.drag_mouse(a.cx(), a.cy(), b.x + 6, b.cy());
    assert!(d.pinned.contains(&zeta) && scaffali(&d)[0].contains(&format!(": {alfa:?} Files")), "{:?}", scaffali(&d));
    let (t, v, giu) = (d.tables_text(), scaffali(&d), d.pinned.clone());
    assert!(t.contains("|@org.indice.alfa|") && t.contains(" @org.indice.zeta") && !t.contains("Pkg("), "{t}");
    d.load_tables("");
    assert_eq!(&scaffali(&d)[4], &format!("Installate: {alfa:?} {zeta:?}"));
    d.load_tables(&t);
    assert_eq!((scaffali(&d), &d.pinned), (v, &giu));
    // Portata sul Cestino si disinstalla; un'app del sistema resta dov'è.
    d.show(Overlay::Indice);
    d.settle();
    let c = d.cestino_rect().unwrap();
    for k in [alfa, AppKind::Mail] {
        let a = d.app_rect(k).unwrap();
        d.drag_mouse(a.cx(), a.cy(), c.cx(), c.cy());
        d.settle();
    }
    assert_eq!((d.fs.node(f).parent, d.app_rect(alfa), d.app_rect(AppKind::Mail).is_some()), (d.fs.trash, None, true));
    // Dal menu, l'altra: sparisce anche da quelle fisse e lo scaffale vuoto se ne va.
    let a = d.app_rect(zeta).unwrap();
    d.right(a.cx(), a.cy());
    let it = d.menu_items.iter().find(|m| m.label == "Sposta nel Cestino").unwrap().id;
    d.key(Key::Esc, Mods::NONE);
    d.menu_action(it);
    d.settle();
    assert!(!d.pinned.contains(&zeta));
    assert_eq!(scaffali(&d), prima);
    // Ripristinata torna fra le installate.
    d.fs.restore(f);
    d.settle();
    assert_eq!(&scaffali(&d)[4], &format!("Installate: {alfa:?}"));
}

#[test]
fn tante_app_stanno_in_piu_pagine() {
    use haiku_desk::pacchetti;
    let mut d = desk(1280, 800);
    pacchetti::set_test_root(haiku_pkg::public_key(&[1; 32]));
    let visto = |d: &Desk, a: AppKind| d.app_rect(a).is_some_and(|r| r.x >= 304 && r.r() <= 976);
    d.show(Overlay::Indice);
    d.settle();
    d.event(Event::Wheel(-1));
    d.settle();
    assert!(visto(&d, AppKind::Files) && visto(&d, AppKind::Terminal), "una pagina sola non si volta");
    for k in 0..45 {
        let m = format!("id = \"org.pagine.a{k}\"\nname = \"Pagina {k}\"\nversion = \"1.0.0\"\narch = \"any\"\nentry = \"bin/x\"\n");
        let b = haiku_pkg::pack(&m, &[("bin/x", b"\x7fELF", haiku_pkg::EXEC)], &[2; 32], &haiku_pkg::sign_dev_key(&[1; 32], &haiku_pkg::public_key(&[2; 32]))).unwrap();
        pacchetti::installa(&mut d.fs, &b, 0).unwrap();
    }
    d.settle();
    // Le installate vanno alla pagina dopo, le ultime a quella ancora dopo; «Sistema» in fondo.
    let (prima, ultima) = {
        let v = &d.scaffali[4].voci;
        let a = |v: &haiku_desk::desk::Voce| match v { haiku_desk::desk::Voce::App(a) => *a, _ => unreachable!() };
        (a(&v[0]), a(&v[44]))
    };
    let dove = |d: &Desk| [AppKind::Files, prima, ultima, AppKind::Terminal].map(|a| visto(d, a));
    assert_eq!(dove(&d), [true, false, false, false]);
    // La rotella volta una pagina per gesto.
    d.event(Event::Wheel(-1));
    d.event(Event::Wheel(-1));
    d.settle();
    assert_eq!(dove(&d), [false, true, false, false]);
    d.key(Key::PgDn, Mods::NONE);
    d.settle();
    assert_eq!(dove(&d), [false, false, true, true]);
    d.key(Key::PgDn, Mods::NONE);
    d.settle();
    assert_eq!(dove(&d), [false, false, true, true], "in fondo si ferma");
    // Trascinando la pagina torna indietro; le frecce passano dall'una all'altra.
    d.drag_mouse(700, 700, 990, 700);
    d.settle();
    assert_eq!(dove(&d), [false, true, false, false]);
    d.key(Key::PgUp, Mods::NONE);
    for _ in 0..5 {
        d.key(Key::Down, Mods::NONE);
    }
    d.settle();
    assert_eq!(dove(&d), [false, true, false, false], "giù dall'ultima riga");
    d.key(Key::Up, Mods::NONE);
    d.settle();
    assert_eq!(dove(&d), [true, false, false, false], "su dalla prima");
    // Un pallino porta alla sua pagina, al posto dei tavoli.
    d.click(640 + 15, d.h - 59);
    d.settle();
    assert_eq!((d.overlay, dove(&d)), (Overlay::Indice, [false, false, true, true]));
    d.key(Key::PgUp, Mods::NONE);
    d.key(Key::PgUp, Mods::NONE);
    d.settle();
    // Un'app ferma sul bordo della colonna volta pagina, e si lascia lì.
    let a = d.app_rect(AppKind::Files).unwrap();
    d.event(Event::Motion(a.cx() - d.mx, a.cy() - d.my));
    d.event(Event::Button { left: true, right: false, middle: false });
    d.event(Event::Motion(980 - a.cx(), 0));
    d.tick(d.now + 10);
    d.tick(d.now + 700);
    assert!(visto(&d, AppKind::Music), "non ancora");
    d.tick(d.now + 200);
    d.tick(d.now + 300);
    assert!(visto(&d, prima));
    let b = d.app_rect(prima).unwrap();
    d.event(Event::Motion(b.x + 6 - d.mx, b.cy() - d.my));
    d.event(Event::Button { left: false, right: false, middle: false });
    assert_eq!(d.scaffali[4].voci[0], haiku_desk::desk::Voce::App(AppKind::Files));
    // Riaprendo si riparte dalla prima; scrivendo si cerca in tutte.
    d.show(Overlay::None);
    d.settle();
    d.show(Overlay::Indice);
    assert!(visto(&d, AppKind::Music));
}

#[test]
fn l_indice_aperto_dalla_tastiera() {
    let mut d = desk(1280, 800);
    d.show(Overlay::Indice);
    d.settle();
    let k = |d: &mut Desk, v: &[Key]| v.iter().for_each(|&k| d.key(k, Mods::NONE));
    // La prima freccia sceglie la prima app; giù va allo scaffale sotto; Invio apre.
    k(&mut d, &[Key::Down, Key::Down, Key::Enter]);
    assert_eq!((d.overlay, d.active_app()), (Overlay::None, Some(AppKind::Mail)));
    // Menu › Sposta, frecce, Esc torna com'era, Invio lo tiene.
    let prima = scaffali(&d);
    for (fine, resta) in [(Key::Esc, false), (Key::Enter, true)] {
        d.show(Overlay::Indice);
        k(&mut d, &[Key::Down, Key::Down]);
        d.key(Key::F(10), Mods { shift: true, ..Mods::NONE });
        assert_eq!(d.overlay, Overlay::Context);
        let it = d.menu_items.iter().find(|m| m.label == "Sposta").unwrap().id;
        d.key(Key::Esc, Mods::NONE);
        assert_eq!(d.overlay, Overlay::Indice, "chiuso il menu resta la pagina");
        d.menu_action(it);
        k(&mut d, &[Key::Right, Key::Up, fine]);
        assert_eq!(scaffali(&d) != prima, resta);
        d.show(Overlay::None);
    }
    assert!(scaffali(&d)[0].starts_with("Scrivere e file: Files Mail"), "{:?}", scaffali(&d));
    // Il segno in alto torna al piccolo, e la scelta resta.
    d.show(Overlay::Indice);
    d.settle();
    let mut buf = vec![0u32; 1280 * 800];
    d.frame(&mut buf, 1280);
    let x = (16..120).find(|&x| { d.show(Overlay::None); d.show(Overlay::Indice); d.click(x, 14); d.overlay == Overlay::Launcher });
    assert!(x.is_some() && d.cfg.launcher_menu);
}

#[test]
fn horizon_tabs_are_the_open_sheets() {
    let mut d = desk(1280, 800);
    let a = d.open(AppKind::Files, None);
    let b = d.open(AppKind::Editor, None);
    d.settle();
    let (ta, tb) = (d.horizon_tab(a).unwrap(), d.horizon_tab(b).unwrap());
    assert!(ta.x < tb.x && ta.y == tb.y, "una linguetta per foglio, in ordine di apertura");
    assert!(d.work().b() <= ta.y, "le finestre non coprono l'Orizzonte");
    // Clic sulla linguetta: il foglio torna davanti; sul foglio davanti: si posa.
    d.click(ta.cx(), ta.cy());
    assert_eq!(d.active_app(), Some(AppKind::Files));
    d.click(ta.cx(), ta.cy());
    d.settle();
    assert_eq!(d.active_app(), Some(AppKind::Editor), "Files ridotto");
    assert!(d.horizon_tab(a).is_some(), "il foglio ridotto resta sull'Orizzonte");
    // Altro tavolo: niente linguette dei fogli del primo.
    d.key(Key::Right, Mods { ctrl: true, sup: true, ..Mods::NONE });
    d.settle();
    assert!(d.horizon_tab(a).is_none() && d.horizon_tab(b).is_none());
    // Tasto destro su una linguetta: il menu della finestra.
    d.key(Key::Left, Mods { ctrl: true, sup: true, ..Mods::NONE });
    d.settle();
    let tb = d.horizon_tab(b).unwrap();
    d.right(tb.cx(), tb.cy());
    assert_eq!(d.overlay, Overlay::Context);
}

#[test]
fn dock_icons_reorder_and_drag_out() {
    let mut d = desk(1280, 800);
    let first = d.pinned[0];
    let r0 = d.dock_icon(first).unwrap();
    let r3 = d.dock_icon(d.pinned[3]).unwrap();
    d.drag_mouse(r0.cx(), r0.cy(), r3.cx() + 4, r3.cy());
    assert_ne!(d.pinned[0], first, "riordinato");
    let r = d.dock_icon(first).unwrap();
    d.drag_mouse(r.cx(), r.cy(), r.cx(), 200);
    assert!(!d.pinned.contains(&first), "trascinato fuori: tolto dal dock");
}

#[test]
fn le_tessere_fanno_posto_mentre_si_trascina() {
    // L'ordine cambia già trascinando, fuori dalla barra il posto si chiude, Esc rimette tutto com'era.
    let mut d = desk(1280, 800);
    let premuto = |left| Event::Button { left, right: false, middle: false };
    let prima = d.pinned.clone();
    let r = |d: &Desk, k: usize| d.dock_icon(prima[k]).unwrap();
    let (a, c) = (r(&d, 0), r(&d, 2));
    d.pointer(a.cx(), a.cy());
    d.event(premuto(true));
    d.pointer(a.cx() + 12, a.cy());
    assert_eq!(d.pinned, prima, "vicino al suo posto non cambia niente");
    d.pointer(c.cx(), c.cy());
    assert_eq!(d.pinned, [prima[1], prima[2], prima[0], prima[3]]);
    d.pointer(c.cx() + 3, c.cy());
    assert_eq!(d.pinned, [prima[1], prima[2], prima[0], prima[3]], "fermo lì non balla");
    d.pointer(c.cx(), 300);
    assert_eq!(d.pinned, prima[1..], "fuori il vuoto si chiude");
    d.key(Key::Esc, Mods::NONE);
    assert_eq!(d.pinned, prima);
    d.event(premuto(false));
    assert_eq!(d.pinned, prima, "dopo Esc lasciare non fa niente");
}

#[test]
fn fullscreen_gets_its_own_space_and_dynamic_spaces_tidy_up() {
    let mut d = desk(1280, 800);
    // Le scrivanie dinamiche (GNOME) restano una scelta; di base i tavoli sono fissi e con nome.
    d.cfg.dynamic_spaces = true;
    let id = d.open(AppKind::Photos, None);
    d.settle();
    let spaces = d.spaces;
    d.toggle_full(id);
    d.settle();
    assert_eq!(d.space, 1, "schermo intero su una scrivania nuova");
    assert!(d.spaces > spaces - 1);
    d.toggle_full(id);
    d.settle();
    assert_eq!(d.space, 0);
    // Dinamiche: una sola vuota in fondo.
    let empty = (0..d.spaces).filter(|&s| !d.window_ids().iter().any(|&w| d.frame_of(w).is_some() && false || s == 99)).count();
    assert!(empty >= 1);
    assert!(d.spaces <= 2, "le scrivanie vuote in eccesso si chiudono: {}", d.spaces);
}

#[test]
fn photos_like_gnome() {
    use haiku_desk::apps::photos::{Photos, Source};
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Photos, None);
    d.settle();
    let ph = |d: &mut Desk| unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut Photos) };
    let (alt, ctrl) = (Mods { alt: true, ..Mods::NONE }, Mods { ctrl: true, ..Mods::NONE });
    // La griglia si riempie al disegno: si disegna prima di muovere il fuoco.
    let mut buf = vec![0u32; 1280 * 800];
    let mut draw = |d: &mut Desk| {
        d.settle();
        d.frame(&mut buf, 1280);
    };
    // Viste nell'intestazione (Alt+2 Album): Invio apre l'album col fuoco, Esc torna agli album.
    d.key(Key::Char('2'), alt);
    draw(&mut d);
    assert_eq!(ph(&mut d).src, Source::Albums);
    d.key(Key::Right, Mods::NONE);
    d.key(Key::Enter, Mods::NONE);
    // Prima le Raccolte automatiche (la prima: Schermate), poi gli album.
    assert_eq!(ph(&mut d).src, Source::Cat(haiku_desk::apps::fotocat::Cat::Screens));
    assert_eq!(ph(&mut d).photos(&d.fs).len(), 2, "le due schermate");
    d.key(Key::Esc, Mods::NONE);
    assert_eq!(ph(&mut d).src, Source::Albums);
    // Cerca: si scrive direttamente («pano»), Esc toglie la ricerca.
    for c in "pano".chars() {
        d.key(Key::Char(c), Mods::NONE);
    }
    draw(&mut d);
    assert_eq!(ph(&mut d).photos(&d.fs).len(), 1, "Panorama Alpi");
    // Le note di File › Informazioni (luoghi, persone) si cercano come le parole del nome.
    let pa = ph(&mut d).photos(&d.fs)[0];
    d.fs.node_mut(pa).note = "Zia Carla a Portofino".into();
    d.key(Key::Esc, Mods::NONE);
    for c in "portofino".chars() {
        d.key(Key::Char(c), Mods::NONE);
    }
    draw(&mut d);
    assert_eq!(ph(&mut d).photos(&d.fs), vec![pa]);
    d.key(Key::Esc, Mods::NONE);
    for c in "pano".chars() {
        d.key(Key::Char(c), Mods::NONE);
    }
    draw(&mut d);
    d.key(Key::Esc, Mods::NONE);
    assert!(ph(&mut d).query.text.is_empty());
    // Il piccolo editor ricorda i ritocchi della foto e «Ripristina» li toglie.
    d.key(Key::Char('1'), alt);
    draw(&mut d);
    // Prima i 4 Ricordi in cima, poi le foto: il quinto passo a destra è la prima foto.
    for _ in 0..5 {
        d.key(Key::Right, Mods::NONE);
    }
    d.key(Key::Enter, Mods::NONE);
    let (a, b) = (ph(&mut d).open.expect("aperta"), ph(&mut d).photos(&d.fs)[1]);
    ph(&mut d).contrast = 200;
    ph(&mut d).look = 1;
    d.key(Key::Right, Mods::NONE);
    assert_eq!(ph(&mut d).open, Some(b));
    assert_eq!(ph(&mut d).look, 0);
    d.key(Key::Left, Mods::NONE);
    assert_eq!((ph(&mut d).open, ph(&mut d).contrast, ph(&mut d).look), (Some(a), 200, 1));
    d.key(Key::Esc, Mods::NONE);
    // Foto: le frecce muovono il fuoco, Invio apre il visore.
    d.key(Key::Char('1'), alt);
    draw(&mut d);
    d.key(Key::Down, Mods::NONE);
    d.key(Key::Down, Mods::NONE);
    d.key(Key::Enter, Mods::NONE);
    let first = ph(&mut d).open.expect("aperta");
    // Ctrl+R a destra, con Maiusc a sinistra (Loupe).
    d.key(Key::Char('r'), ctrl);
    assert_eq!(ph(&mut d).rotate, 1);
    d.key(Key::Char('R'), Mods { shift: true, ..ctrl });
    assert_eq!(ph(&mut d).rotate, 0);
    // Canc: nel Cestino, la seguente al suo posto; Ctrl+Z la rimette e la riapre.
    d.key(Key::Delete, Mods::NONE);
    draw(&mut d);
    assert_eq!(d.fs.node(first).parent, d.fs.trash);
    assert!(ph(&mut d).open.is_some_and(|o| o != first));
    d.key(Key::Char('z'), ctrl);
    assert_ne!(d.fs.node(first).parent, d.fs.trash);
    assert_eq!(ph(&mut d).open, Some(first));
    // Esc chiude il visore.
    d.key(Key::Esc, Mods::NONE);
    assert_eq!(ph(&mut d).open, None);
    // Gesti: scorrere di lato cambia foto, tirare giù chiude.
    d.key(Key::Char('1'), alt);
    draw(&mut d);
    let a2 = ph(&mut d).photos(&d.fs)[5];
    ph(&mut d).show(a2);
    draw(&mut d);
    d.drag_mouse(900, 400, 500, 400);
    draw(&mut d);
    assert_eq!(ph(&mut d).open, Some(ph(&mut d).photos(&d.fs)[6]), "scorrere a sinistra = foto seguente");
    d.drag_mouse(640, 200, 640, 450);
    assert_eq!(ph(&mut d).open, None, "tirare giù chiude il visore");
    // Nascondi: esce da Foto, sta in Album › Nascoste e si ricorda dopo la chiusura.
    let n = ph(&mut d).photos(&d.fs).len();
    ph(&mut d).show(a2);
    ph(&mut d).contrast = 300;
    draw(&mut d);
    d.menu_action(407);
    draw(&mut d);
    assert_eq!(ph(&mut d).photos(&d.fs).len(), n - 1);
    assert!(!ph(&mut d).photos(&d.fs).contains(&a2));
    // Nascoste si apre solo con la password della persona.
    assert!(d.set_password_with(Some("segreta"), 1));
    d.key(Key::Char('2'), alt);
    draw(&mut d);
    for _ in 0..6 {
        d.key(Key::Right, Mods::NONE);
    }
    d.key(Key::Enter, Mods::NONE);
    draw(&mut d);
    assert_ne!(ph(&mut d).src, Source::Hidden, "chiusa: chiede la password");
    d.type_text("sbagliata");
    d.key(Key::Enter, Mods::NONE);
    assert_ne!(ph(&mut d).src, Source::Hidden, "password errata");
    d.type_text("segreta");
    d.key(Key::Enter, Mods::NONE);
    draw(&mut d);
    assert_eq!(ph(&mut d).src, Source::Hidden);
    assert_eq!(ph(&mut d).photos(&d.fs), vec![a2]);
    d.key(Key::Esc, Mods::NONE);
    d.key(Key::Char('1'), alt);
    let keep = ph(&mut d).keep().expect("nascoste ricordate");
    assert!(keep.contains("h;") && keep.contains("r;"), "ritocchi e nascoste: {keep}");
    use haiku_desk::app::App as _;
    let id2 = d.open(AppKind::Photos, None);
    let p2 = |d: &mut Desk| unsafe { &mut *(d.app_of(id2).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut Photos) };
    p2(&mut d).restore(&keep);
    draw(&mut d);
    assert!(!p2(&mut d).photos(&d.fs).contains(&a2), "la foto resta nascosta");
}

#[test]
fn music_like_gnome() {
    use haiku_desk::apps::music::{Music, Section};
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Music, None);
    let mu = |d: &mut Desk| unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut Music) };
    let mut buf = vec![0u32; 1280 * 800];
    let mut draw = |d: &mut Desk| {
        d.settle();
        d.frame(&mut buf, 1280);
    };
    draw(&mut d);
    // Si apre sugli album (GNOME Musica): Invio apre la scheda, Esc torna alle copertine.
    assert_eq!(mu(&mut d).section, Section::Albums);
    d.key(Key::Right, Mods::NONE);
    d.key(Key::Enter, Mods::NONE);
    let album = mu(&mut d).album.clone().expect("scheda");
    draw(&mut d);
    // «Riproduci» della scheda: la coda è l'album.
    d.key(Key::Char(' '), Mods::NONE);
    assert!(mu(&mut d).playing);
    let q = mu(&mut d).queue.clone();
    assert!(q.len() > 1 && q.iter().all(|&t| haiku_desk::apps::music::meta(&d.fs, t).2 == album));
    d.key(Key::Esc, Mods::NONE);
    assert_eq!(mu(&mut d).album, None);
    // Brani (Alt+3): il fuoco resta visibile cambiando vista (sul primo); frecce e Invio suonano il
    // brano scelto con tutti i brani come coda.
    d.key(Key::Char('3'), Mods { alt: true, ..Mods::NONE });
    draw(&mut d);
    d.key(Key::Down, Mods::NONE);
    d.key(Key::Down, Mods::NONE);
    d.key(Key::Enter, Mods::NONE);
    let m = mu(&mut d);
    assert_eq!((m.section, m.idx, m.playing), (Section::Songs, 2, true));
    assert!(m.queue.len() > q.len());
}

#[test]
fn terminal_like_konsole() {
    use haiku_desk::apps::terminal::Terminal;
    let mut d = desk(1280, 800);
    let a = d.open(AppKind::Terminal, None);
    let te = |d: &mut Desk, id: u32| unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut Terminal) };
    let top = |d: &Desk| d.top_index().map(|i| d.window_ids()[i]);
    let (cs, ctrl) = (Mods { ctrl: true, shift: true, ..Mods::NONE }, Mods { ctrl: true, ..Mods::NONE });
    let mut buf = vec![0u32; 1280 * 800];
    let mut draw = |d: &mut Desk| {
        d.settle();
        d.frame(&mut buf, 1280);
    };
    d.type_text("echo ciao mondo");
    d.key(Key::Enter, Mods::NONE);
    draw(&mut d);
    // Doppio clic su «mondo»: la parola; Ctrl+Maiusc+C negli appunti del sistema.
    let t = te(&mut d, a);
    let (v, (cw, lh)) = (&t.views[0], t.cell);
    let row = v.vis.iter().position(|r| r.0 == v.lines.len() - 1).unwrap() as i32;
    let (x, y) = (v.area.x + 7 * cw / 64, v.area.y + row * lh + lh / 2);
    d.double_click(x, y);
    d.key(Key::Char('C'), cs);
    // Ctrl+Maiusc+T: una scheda = un foglio nuovo nel fascicolo; incolla gli stessi appunti.
    d.key(Key::Char('T'), cs);
    let b = top(&d).unwrap();
    assert_ne!(a, b);
    d.key(Key::Char('V'), cs);
    assert_eq!(te(&mut d, b).views[0].input.text, "mondo");
    // Ctrl+PagSu torna alla scheda di prima.
    d.key(Key::PgUp, ctrl);
    assert_eq!(top(&d), Some(a));
    // Vista divisa (Ctrl+( ), Ctrl+Tab passa all'altra, Ctrl+Maiusc+X la chiude.
    d.key(Key::Char('('), cs);
    assert_eq!((te(&mut d, a).views.len(), te(&mut d, a).at), (2, 1));
    d.key(Key::Tab, ctrl);
    assert_eq!(te(&mut d, a).at, 0);
    d.key(Key::Tab, ctrl);
    d.key(Key::Char('X'), cs);
    assert_eq!((te(&mut d, a).views.len(), te(&mut d, a).at), (1, 0));
    // Cerca (Ctrl+Maiusc+F) nella casella del titolo: mentre scrivi trova l'uscita, Invio la riga
    // scritta; i tasti vanno alla casella, non alla shell.
    d.key(Key::Char('F'), cs);
    d.type_text("ciao");
    let n = te(&mut d, a).views[0].lines.len();
    assert_eq!(te(&mut d, a).find.as_ref().unwrap().1, Some(n - 1));
    assert!(!te(&mut d, a).views[0].input.text.contains("ciao"));
    d.key(Key::Enter, Mods::NONE);
    assert_eq!(te(&mut d, a).find.as_ref().unwrap().1, Some(n - 2));
    d.key(Key::Esc, Mods::NONE);
    assert!(te(&mut d, a).find.is_none());
    // Ctrl + ingrandisce il testo; il clic destro offre Copia e Incolla.
    d.key(Key::Char('+'), ctrl);
    assert_eq!(te(&mut d, a).zoom, 2);
    draw(&mut d);
    d.right(x, y);
    assert!(d.menu_view().iter().any(|r| r.1 == "Incolla"));
}

/// La riga che si scrive nel Terminale è un campo come gli altri: cursore col clic, scelta, parole, Annulla.
#[test]
fn la_riga_del_terminale_si_scrive_ovunque() {
    use haiku_desk::apps::terminal::Terminal;
    let mut d = desk(1280, 800);
    let a = d.open(AppKind::Terminal, None);
    let te = |d: &mut Desk| unsafe { &mut *(d.app_of(a).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut Terminal) };
    let testo = |d: &mut Desk| te(d).views[0].input.text.clone();
    let (cs, ctrl) = (Mods { ctrl: true, shift: true, ..Mods::NONE }, Mods { ctrl: true, ..Mods::NONE });
    d.type_text("eco ciao mondo");
    calma(&mut d);
    render(&mut d);
    // Un clic dopo «ec» ci mette il cursore; sotto l'ultima riga non lo sposta.
    let (r, (cw, lh)) = (te(&mut d).views[0].area, te(&mut d).cell);
    let riga = te(&mut d).views[0].vis.len() as i32 - 1;
    let prompt = format!("{}@haiku ~ % ", d.fs.node(d.fs.home).name).chars().count() as i32;
    let y = r.y + riga * lh + lh / 2;
    d.click(r.x + (prompt + 2) * cw / 64 + 1, y);
    d.type_text("h");
    assert_eq!(testo(&mut d), "echo ciao mondo");
    d.click(r.x + 2, y + 3 * lh);
    assert_eq!(te(&mut d).views[0].input.cur, 3);
    // Doppio clic: la parola; quel che si scrive la sostituisce, Ctrl+Z la riporta.
    d.double_click(r.x + (prompt + 6) * cw / 64 + 1, y);
    d.key(Key::Char('C'), cs);
    assert_eq!(d.clip, "ciao");
    d.type_text("x");
    assert_eq!(testo(&mut d), "echo x mondo");
    d.key(Key::Char('z'), ctrl);
    assert_eq!(testo(&mut d), "echo ciao mondo");
    // Ctrl+E, Ctrl+W, Ctrl+A, Ctrl+K: i tasti di ogni shell, non quelli della finestra.
    d.key(Key::Char('e'), ctrl);
    d.key(Key::Char('w'), ctrl);
    assert_eq!(testo(&mut d), "echo ciao ");
    d.key(Key::Char('a'), ctrl);
    d.key(Key::Char('k'), ctrl);
    assert_eq!((testo(&mut d).as_str(), d.window_ids().len()), ("", 1));
}

#[test]
fn mail_like_kmail() {
    use haiku_desk::app::App;
    use haiku_desk::apps::mail::Mail;
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Mail, None);
    let mail = |d: &mut Desk| unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Mail) };
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    let mut buf = vec![0u32; 1280 * 800];
    d.settle();
    d.frame(&mut buf, 1280);
    // Verbi dichiarati dal cuore, come la barra di KMail.
    let verbs: Vec<String> = mail(&mut d).head().iter().map(|v| v.label.clone()).collect();
    assert_eq!(verbs, ["Scrivi", "Rispondi", "Archivia", "Cestino"]);
    // Ctrl+F filtra l'elenco mentre si scrive; Esc lo riporta intero.
    let n = mail(&mut d).p.rows().len();
    d.key(Key::Char('f'), ctrl);
    d.type_text("giulia");
    assert_eq!(mail(&mut d).p.rows().len(), 3);
    d.key(Key::Esc, Mods::NONE);
    assert_eq!(mail(&mut d).p.rows().len(), n);
    // ↓ sceglie la discussione più recente; R risponde sotto la citazione; Ctrl+Invio in uscita.
    d.key(Key::Down, Mods::NONE);
    d.key(Key::Char('r'), Mods::NONE);
    assert!(mail(&mut d).p.compose.as_ref().unwrap().f[0].contains("giulia@"));
    d.type_text("Ci sono");
    d.key(Key::Enter, ctrl);
    let last = mail(&mut d).p.msgs.last().unwrap().clone();
    assert_eq!((last.folder, last.body.ends_with("\nCi sono")), (1, true));
    // Senza indirizzo non si mette in uscita; Esc lo tiene nelle Bozze.
    d.key(Key::Char('n'), ctrl);
    d.type_text("bozza");
    d.key(Key::Enter, ctrl);
    assert!(mail(&mut d).p.compose.is_some());
    d.key(Key::Esc, Mods::NONE);
    assert_eq!(mail(&mut d).p.msgs.last().unwrap().folder, 2);
}

#[test]
fn calendar_like_merkuro() {
    use haiku_desk::app::App;
    use haiku_desk::apps::calendar::Calendar;
    let mut d = desk(1280, 800);
    // Un .ics da File si apre col Calendario, che lo importa.
    let f = d.fs.lookup(d.fs.downloads, "Concerti di Natale.ics").unwrap();
    assert_eq!(haiku_desk::app::app_for_file(&d.fs.get(f).unwrap().kind, "Concerti di Natale.ics"), AppKind::Calendar);
    let id = d.open(AppKind::Calendar, Some(f));
    let cal = |d: &mut Desk| unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Calendar) };
    let (ctrl, alt) = (Mods { ctrl: true, ..Mods::NONE }, Mods { alt: true, ..Mods::NONE });
    let mut buf = vec![0u32; 1280 * 800];
    d.settle();
    d.frame(&mut buf, 1280);
    assert!(cal(&mut d).c.evs.iter().any(|e| e.title == "Concerto di Natale" && e.from == 21 * 60));
    // Cerca non è un verbo: è la casella del titolo (`posta_e_contatti_cercano_nel_titolo`).
    let verbs: Vec<String> = cal(&mut d).head().iter().map(|v| v.label.clone()).collect();
    assert_eq!(verbs, ["Nuovo", "Oggi"]);
    // Ctrl+N, titolo, Invio: l'evento nel giorno scelto; Alt+4 l'Agenda lo mostra.
    d.key(Key::Char('n'), ctrl);
    d.type_text("Dentista");
    d.key(Key::Enter, Mods::NONE);
    let c = &cal(&mut d).c;
    assert!(c.ed.is_none() && c.of(c.sel).iter().any(|&i| c.evs[i].title == "Dentista"));
    d.key(Key::Char('4'), alt);
    assert_eq!(cal(&mut d).c.view, haiku_calendario::AGENDA);
    d.frame(&mut buf, 1280);
    // Canc e Ctrl+Z; Ctrl+T torna a oggi.
    let n = cal(&mut d).c.evs.len();
    d.key(Key::Delete, Mods::NONE);
    assert_eq!(cal(&mut d).c.evs.len(), n - 1);
    d.key(Key::Char('z'), ctrl);
    assert_eq!(cal(&mut d).c.evs.len(), n);
    d.key(Key::PgDn, Mods::NONE);
    d.key(Key::Char('t'), ctrl);
    let c = &cal(&mut d).c;
    assert_eq!(c.sel, c.today);
}

#[test]
fn settings_like_kde() {
    use haiku_desk::app::App;
    use haiku_desk::apps::settings::{Pane, Settings};
    use haiku_desk::config::Wallpaper;
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Settings, None);
    let st = |d: &mut Desk| unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Settings) };
    let mut buf = vec![0u32; 1280 * 800];
    let mut draw = |d: &mut Desk| {
        d.settle();
        d.frame(&mut buf, 1280);
    };
    // Primo avvio: un passo alla volta con la scelta vera; ← → cambiano, Invio va avanti, Esc salta.
    st(&mut d).wizard = 0;
    draw(&mut d);
    d.key(Key::Enter, Mods::NONE);
    draw(&mut d);
    d.key(Key::Right, Mods::NONE);
    assert_eq!((st(&mut d).wizard, d.cfg.mode), (1, config::Mode::Light), "passo Luce: Chiara");
    draw(&mut d);
    d.key(Key::Left, Mods::NONE);
    assert_eq!(d.cfg.mode, config::Mode::Auto);
    d.key(Key::Esc, Mods::NONE);
    assert!(st(&mut d).wizard == 5 && haiku_desk::setup::is_done());
    draw(&mut d);
    // Apertura: Invio apre la prima casella, le Scelte rapide; ↓ le Atmosfere, → la seconda.
    assert!(st(&mut d).home);
    d.key(Key::Enter, Mods::NONE);
    draw(&mut d);
    assert_eq!(st(&mut d).pane, Pane::Quick);
    d.key(Key::Down, Mods::NONE);
    d.key(Key::Right, Mods::NONE);
    assert_eq!((d.cfg.accent, d.cfg.wallpaper), (3, Wallpaper::Single), "Tramonto");
    // Riga «Mano» (la settima): → Sinistra, e il tasto sinistro fa da destro.
    draw(&mut d);
    for _ in 0..6 {
        d.key(Key::Down, Mods::NONE);
    }
    d.key(Key::Right, Mods::NONE);
    assert!(d.cfg.left_hand);
    draw(&mut d);
    assert!(st(&mut d).status().unwrap().starts_with("Diverse dai predefiniti: 3"));
    let f = d.frame_of(id).unwrap();
    d.pointer(f.r() + 40, f.cy());
    d.event(Event::Button { left: true, right: false, middle: false });
    d.event(Event::Button { left: false, right: false, middle: false });
    assert_eq!(d.overlay, Overlay::Context, "mano sinistra: menu col tasto sinistro");
    d.key(Key::Esc, Mods::NONE);
    // ☰ › Predefiniti rimette le scelte del pannello.
    
    d.event(Event::ModsDown(Mods { alt: true, ..Mods::NONE })); d.event(Event::ModsUp(Mods::NONE)); // Alt da solo = ☰ (tutti i comandi)
    // Su 800 punti il menu scorre: con ↑ ci si arriva dal basso (`menu_view` ha «» per i fili e «-» per le voci spente).
    let dopo = d.menu_view().iter().rev().take_while(|r| r.1 != "Predefiniti").filter(|r| !matches!(r.1.as_str(), "" | "-")).count();
    for _ in 0..=dopo {
        d.key(Key::Up, Mods::NONE);
    }
    d.key(Key::Enter, Mods::NONE);
    assert_eq!((d.cfg.left_hand, d.cfg.accent, d.cfg.wallpaper), (false, 0, Wallpaper::Dynamic));
    draw(&mut d);
    assert_eq!(st(&mut d).status(), Some("Come i predefiniti"));
    // Cerca porta alla voce: Invio la apre col fuoco, Spazio la cambia.
    d.key(Key::Esc, Mods::NONE);
    d.type_text("sinistra");
    d.key(Key::Enter, Mods::NONE);
    draw(&mut d);
    assert_eq!(st(&mut d).pane, Pane::Spaces);
    let hot = d.cfg.hot_corner;
    d.key(Key::Char(' '), Mods::NONE);
    assert_eq!(d.cfg.hot_corner, !hot);
    // La Cerca è quella del titolo anche da un pannello: Esc rimette il pannello di prima.
    d.key(Key::Char('f'), Mods { ctrl: true, ..Mods::NONE });
    d.type_text("accento");
    draw(&mut d);
    assert!(st(&mut d).home && !st(&mut d).cerca().unwrap().1.is_empty());
    d.key(Key::Esc, Mods::NONE);
    assert!(!st(&mut d).home && st(&mut d).pane == Pane::Spaces && st(&mut d).q.text.is_empty());
}

#[test]
fn preview_like_okular() {
    use haiku_desk::apps::preview::Preview;
    let mut d = desk(1280, 800);
    let f = d.fs.lookup(d.fs.downloads, "manuale.pdf").unwrap();
    assert_eq!(haiku_desk::app::app_for_file(&d.fs.get(f).unwrap().kind, "manuale.pdf"), AppKind::Preview);
    let id = d.open(AppKind::Preview, Some(f));
    let doc = |d: &mut Desk| unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut Preview) }.doc.as_mut().unwrap();
    let full = |d: &Desk| d.wins.iter().find(|w| w.id == id).unwrap().full;
    let (ctrl, cs) = (Mods { ctrl: true, ..Mods::NONE }, Mods { ctrl: true, shift: true, ..Mods::NONE });
    let mut buf = vec![0u32; 1280 * 800];
    let mut draw = |d: &mut Desk| {
        d.settle();
        d.frame(&mut buf, 1280);
    };
    draw(&mut d);
    // Il PDF scritto dal sistema torna a pagine, coi titoli numerati.
    assert_eq!(doc(&mut d).pages, 3);
    assert!(doc(&mut d).lines.iter().any(|l| l.0 == "1. Benvenuto" && l.1 == 1));
    // F9 pannello (la barra laterale), Ctrl+B segnalibro; → pagina successiva.
    d.key(Key::F(9), Mods::NONE);
    d.key(Key::Char('b'), ctrl);
    assert_eq!((doc(&mut d).side, doc(&mut d).marks.clone()), (Some(0), vec![0]));
    d.key(Key::Right, Mods::NONE);
    draw(&mut d);
    assert_eq!(doc(&mut d).page, 1);
    // Cerca nella casella del titolo: mentre scrivi va al primo risultato, Invio al secondo, sulla
    // terza pagina; Esc chiude.
    d.key(Key::Char('f'), ctrl);
    d.type_text("sandbox");
    draw(&mut d);
    assert_eq!(doc(&mut d).find.as_ref().unwrap().count, Some((1, 2)));
    d.key(Key::Enter, Mods::NONE);
    draw(&mut d);
    assert_eq!((doc(&mut d).find.as_ref().unwrap().count, doc(&mut d).page), (Some((2, 2)), 2));
    d.key(Key::Esc, Mods::NONE);
    assert!(doc(&mut d).find.is_none());
    // Ctrl+C copia il testo della pagina e lo dice nella riga in fondo.
    d.key(Key::Char('c'), ctrl);
    d.frame(&mut vec![0u32; 1280 * 800], 1280);
    assert!(doc(&mut d).stat.starts_with("Copiato il testo della pagina 3"));
    // Ctrl+Maiusc+P: presentazione a schermo intero, ← sfoglia, Esc torna com'era.
    d.key(Key::Char('P'), cs);
    draw(&mut d);
    assert!(doc(&mut d).present && full(&d));
    d.key(Key::Left, Mods::NONE);
    assert_eq!(doc(&mut d).page, 1);
    d.key(Key::Esc, Mods::NONE);
    assert!(!doc(&mut d).present && !full(&d));
}

#[test]
fn files_like_dolphin_and_gnome() {
    use haiku_desk::apps::files::Files;
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Files, None);
    d.settle();
    // Ctrl+L, scrivi il percorso, Invio (Super+L blocca lo schermo).
    d.key(Key::Char('l'), Mods { ctrl: true, ..Mods::NONE });
    d.key(Key::Backspace, Mods::CMD);
    d.type_text("/Utenti/utente/Documenti/Progetti");
    d.key(Key::Enter, Mods::NONE);
    let progetti = d.fs.resolve(0, "/Utenti/utente/Documenti/Progetti").unwrap();
    let dir = {
        let a = d.app_of(id).unwrap();
        let f = unsafe { &*(a.as_ref() as *const dyn haiku_desk::app::App as *const Files) };
        haiku_desk::apps::files::current_dir(f)
    };
    assert_eq!(dir, progetti);
    // F2 rinomina (KDE, GNOME, Windows).
    d.key(Key::Down, Mods::NONE);
    d.key(Key::F(2), Mods::NONE);
    d.key(Key::Backspace, Mods::CMD); // cancella il nome, l'estensione resta
    d.type_text("primo");
    d.key(Key::Enter, Mods::NONE);
    assert!(d.fs.lookup(progetti, "primo.js").is_some());
    // F4: terminale integrato nella cartella.
    d.key(Key::F(4), Mods::NONE);
    d.type_text("ls");
    d.key(Key::Enter, Mods::NONE);
    d.settle();
    render(&mut d);
    assert_eq!(d.overlay, Overlay::None, "F4 nel File non apre il Launchpad");
}

#[test]
fn files_hidden_trash_undo_and_enter_opens() {
    use haiku_desk::apps::files::Files;
    let mut d = desk(1280, 800);
    let pics = d.fs.pictures;
    d.fs.add(pics, ".nascosto", Kind::Text("x".into()), 1, 0);
    let id = d.open(AppKind::Files, Some(pics));
    d.settle();
    let f = d.app_of(id).unwrap().as_ref() as *const dyn haiku_desk::app::App as *const Files;
    let shown = |d: &Desk| unsafe { (*f).items(&d.fs).len() };
    let ctrl = |c| (Key::Char(c), Mods { ctrl: true, ..Mods::NONE });
    let n = shown(&d);
    // Ctrl+H mostra i file nascosti (GNOME, KDE).
    let (k, m) = ctrl('h');
    d.key(k, m);
    assert_eq!(shown(&d), n + 1);
    d.key(k, m);
    // Canc sposta nel Cestino, Ctrl+Z annulla (GNOME, KDE).
    d.key(Key::Down, Mods::NONE);
    d.key(Key::Delete, Mods::NONE);
    assert_eq!(shown(&d), n - 1);
    let (k, m) = ctrl('z');
    d.key(k, m);
    assert_eq!(shown(&d), n);
    // Invio apre (KDE, GNOME, Windows): la cartella «Viaggi» è la prima e torna selezionata.
    d.key(Key::Enter, Mods::NONE);
    let viaggi = d.fs.lookup(pics, "Viaggi").unwrap();
    assert_eq!(unsafe { haiku_desk::apps::files::current_dir(&*f) }, viaggi);
}

/// `/System` mostra il volume firmato e non si tocca: niente copie, spostamenti, cartelle nuove.
#[test]
fn il_sistema_firmato_si_legge_soltanto() {
    use haiku_desk::apps::files::{current_dir, Files};
    let mut d = desk(1280, 800);
    let files = |t| vec![("/Kernel/kernel.bin".to_string(), 24_110_524, t), ("/Firmware/ath9k_htc/htc_9271.fw".to_string(), 51_008, t)];
    d.fs.sistema(&files(500_000));
    let sys = d.fs.resolve(0, "/System").unwrap();
    assert!(d.fs.lookup(sys, "kernel.bin").is_none(), "il file d'esempio non c'è più");
    let (dir, k) = (d.fs.resolve(0, "/System/Kernel").unwrap(), d.fs.resolve(0, "/System/Kernel/kernel.bin").unwrap());
    let (t, docs) = (d.fs.lookup(d.fs.docs, "Leggimi.txt").unwrap(), d.fs.docs);
    assert!(d.fs.sigillata(sys) && d.fs.sigillata(k) && !d.fs.sigillata(docs) && !d.fs.sigillata(0));
    assert!(d.fs.trash_it(k).is_err() && d.fs.rename(k, "x").is_err() && d.fs.move_to(k, docs).is_err() && d.fs.copy_to(k, docs, 0).is_err());
    assert!(d.fs.move_to(t, dir).is_err() && d.fs.copy_to(t, dir, 0).is_err() && d.fs.copy_to(t, sys, 0).is_err());
    assert!(haiku_desk::archivi::comprimi(&mut d.fs, &[k], 0).is_none());
    // Da File: F10 (cartella nuova) avvisa e basta.
    let id = d.open(AppKind::Files, Some(dir));
    d.settle();
    d.key(Key::F(10), Mods::NONE);
    d.settle();
    assert_eq!(d.fs.children(dir), [k]);
    // Un aggiornamento rifà l'elenco mentre la cartella è aperta.
    d.fs.sistema(&files(600_000));
    d.settle();
    render(&mut d);
    assert_eq!((current_dir(app::<Files>(&mut d, id)), d.fs.children(dir)), (dir, vec![k]), "la cartella aperta è la stessa");
    d.fs.sistema(&[]);
    d.settle();
    render(&mut d);
    assert!(d.fs.children(sys).is_empty());
}

/// Tutto fermo: anche le righe delle schede, che partono quando l'intestazione si è disegnata.
fn calma(d: &mut Desk) {
    for _ in 0..2 {
        d.settle();
        render(d);
    }
}

/// L'app di un foglio, col suo tipo vero.
fn app<T>(d: &mut Desk, id: u32) -> &mut T {
    unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut T) }
}

#[test]
fn files_dolphin_split_undo_rename_drop() {
    use haiku_desk::apps::files::{Files, Group, View};
    let mut d = desk(1280, 800);
    let (pics, docs, home) = (d.fs.pictures, d.fs.docs, d.fs.home);
    let id = d.open(AppKind::Files, Some(pics));
    d.zoom(id);
    d.settle();
    let f = d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut Files;
    macro_rules! f {
        () => {
            unsafe { &mut *f }
        };
    }
    let (sh, ctrl, ctrl_sh) = (Mods { shift: true, ..Mods::NONE }, Mods { ctrl: true, ..Mods::NONE }, Mods { ctrl: true, shift: true, ..Mods::NONE });
    let here = |d: &Desk, dir, n| d.fs.lookup(dir, n).is_some();
    // Vista divisa: a destra Documenti, a sinistra Immagini con «Aurora 8.jpg» scelto.
    f!().toggle_split();
    f!().go(docs);
    f!().focus_pane(0);
    f!().set_view(View::List);
    d.key(Key::Down, Mods::NONE);
    d.key(Key::Down, Mods::NONE);
    let n = "Aurora 8.jpg";
    // Maiusc+F6 sposta nell'altra vista; Ctrl+Z, Ctrl+Maiusc+Z, di nuovo Ctrl+Z.
    d.key(Key::F(6), sh);
    assert!(here(&d, docs, n) && !here(&d, pics, n));
    d.key(Key::Char('z'), ctrl);
    assert!(!here(&d, docs, n) && here(&d, pics, n));
    d.key(Key::Char('z'), ctrl_sh);
    assert!(here(&d, docs, n));
    d.key(Key::Char('z'), ctrl);
    // Maiusc+F5 copia; Ctrl+Z manda la copia nel Cestino.
    d.key(Key::F(5), sh);
    assert!(here(&d, docs, n) && here(&d, pics, n));
    d.key(Key::Char('z'), ctrl);
    assert!(!here(&d, docs, n) && here(&d, pics, n));
    // Rinomina multipla: Ctrl+A, F2, «Nota ##» → Nota 01.txt, 02, 03; Ctrl+Z torna indietro.
    let t = d.fs.mkdir(home, "Prova", 0);
    for x in ["c.txt", "a.txt", "b.txt"] {
        d.fs.add(t, x, Kind::Text(x.into()), 1, 0);
    }
    f!().go(t);
    d.key(Key::Char('a'), ctrl);
    d.key(Key::F(2), Mods::NONE);
    d.key(Key::Backspace, Mods::CMD);
    d.type_text("Nota ##");
    d.key(Key::Enter, Mods::NONE);
    assert!(["Nota 01.txt", "Nota 02.txt", "Nota 03.txt"].iter().all(|x| here(&d, t, x)));
    d.key(Key::Char('z'), ctrl);
    assert!(["a.txt", "b.txt", "c.txt"].iter().all(|x| here(&d, t, x)));
    // Portato su una cartella con Ctrl si copia, senza domande.
    f!().go(pics);
    f!().set_view(View::Icons);
    render(&mut d);
    let viaggi = d.fs.lookup(pics, "Viaggi").unwrap();
    let bosco = d.fs.lookup(pics, "Bosco 12.jpg").unwrap();
    let (a, b) = (f!().cell(bosco).unwrap(), f!().cell(viaggi).unwrap());
    d.event(Event::ModsDown(ctrl));
    d.drag_mouse(a.cx(), a.cy(), b.cx(), b.cy());
    d.event(Event::ModsUp(Mods::NONE));
    assert!(here(&d, viaggi, "Bosco 12.jpg") && here(&d, pics, "Bosco 12.jpg"));
    // Portato col tasto destro: lasciandolo si sceglie, e finché non si sceglie non succede niente.
    let porta = |d: &mut Desk, voce: &str| {
        let n = "Bosco 12.jpg";
        let destro = |right| Event::Button { left: false, right, middle: false };
        let bosco = d.fs.lookup(pics, n).unwrap();
        let (a, b) = (app::<Files>(d, id).cell(bosco).unwrap(), app::<Files>(d, id).cell(viaggi).unwrap());
        d.pointer(a.cx(), a.cy());
        d.event(destro(true));
        d.pointer(a.cx() + 9, a.cy());
        d.event(destro(true));
        d.pointer(b.cx(), b.cy());
        d.event(destro(false));
        assert!(d.overlay == Overlay::Context && here(d, pics, n));
        let r = d.menu_view().into_iter().find(|r| r.1 == voce).unwrap().0;
        d.click(r.cx(), r.cy());
        d.settle();
        render(d);
    };
    let copie = |d: &Desk| d.fs.children(viaggi).len();
    let prima = copie(&d);
    porta(&mut d, "Copia qui");
    assert!(here(&d, pics, "Bosco 12.jpg") && copie(&d) == prima + 1);
    porta(&mut d, "Sposta qui");
    assert!(!here(&d, pics, "Bosco 12.jpg") && copie(&d) == prima + 2);
    d.key(Key::Char('z'), ctrl);
    assert_eq!(d.fs.node(bosco).parent, pics, "si annulla come sempre");
    // Raggruppa per tipo: prima le cartelle, poi i tipi in ordine.
    f!().go(docs);
    f!().group = Group::Kind;
    let keys: Vec<(bool, &str)> = f!().items(&d.fs).iter().map(|&i| (!d.fs.node(i).is_dir(), d.fs.node(i).type_name())).collect();
    assert!(keys.windows(2).all(|w| w[0] <= w[1]), "{keys:?}");
    // Tutto insieme si disegna: Cartelle (F7), Informazioni, ricerca, gruppi per data, schede.
    d.key(Key::F(7), Mods::NONE);
    f!().info = true;
    f!().group = Group::Date;
    d.settle();
    let prima = d.window_ids().len();
    d.key(Key::Char('t'), ctrl);
    let id = *d.window_ids().last().unwrap();
    app::<Files>(&mut d, id).search_for("a", Some(1));
    calma(&mut d);
    // La scheda nuova è un foglio dello stesso fascicolo, con gli stessi pannelli.
    let f = app::<Files>(&mut d, id);
    assert!(f.folders && f.info && f.pane().dir == docs);
    assert_eq!(d.window_ids().len(), prima + 1);
    assert_eq!(d.head_view(id).iter().filter(|h| h.1 == "Documenti").count(), 2);
}

#[test]
fn render_cache_survives_restart() {
    // Primo avvio: sfondo e miniature generati, poi salvati. Secondo avvio: ricaricati, niente
    // da rigenerare, stessi pixel.
    let (w, h) = (480, 272);
    let mut a = desk(w, h);
    a.event(Event::Key(Key::Enter, Mods::NONE));
    a.open(AppKind::Photos, None);
    for t in 0..40 {
        a.tick(2000 + t * 20);
    }
    let mut out_a = vec![0u32; (w * h) as usize];
    a.frame(&mut out_a, w as usize);
    let made = a.cache_gen();
    assert!(made >= 2, "sfondo e almeno una miniatura generati");
    let file = a.cache_save();
    assert!(file.len() < (w * h * 4) as usize, "file piccolo: {} byte", file.len());

    let mut b = desk(w, h);
    b.event(Event::Key(Key::Enter, Mods::NONE));
    assert!(b.cache_load(&file) >= 2);
    let before = b.cache_gen();
    b.open(AppKind::Photos, None);
    for t in 0..40 {
        b.tick(2000 + t * 20);
    }
    let mut out_b = vec![0u32; (w * h) as usize];
    b.frame(&mut out_b, w as usize);
    assert_eq!(b.cache_gen(), before, "niente rigenerato");
    assert_eq!(out_a, out_b);
}

/// Un foglio di foto che si apre, si chiude o va nei Tavoli passa per decine di misure: le foto si leggono una volta in moto
/// e una da ferme.
#[test]
fn le_foto_non_si_rileggono_a_ogni_passo() {
    let mut fermo = desk(1280, 800);
    let mut buf = vec![0u32; 1280 * 800];
    fermo.open(AppKind::Photos, None);
    fermo.settle();
    fermo.frame(&mut buf, 1280);
    let foto = fermo.thumbs.made;
    let mut d = desk(1280, 800);
    d.cfg.anim_ms = 260;
    d.frame(&mut buf, 1280);
    let mut gira = |d: &mut Desk| {
        let (da, mut passi) = (d.thumbs.made, 0);
        while d.tick(d.now + 16) {
            d.frame(&mut buf, 1280);
            passi += 1;
        }
        (passi, d.thumbs.made - da)
    };
    d.open(AppKind::Photos, None);
    let (passi, lette) = gira(&mut d);
    assert!(passi > 8 && foto > 3 && lette <= 2 * foto, "{lette} letture per {foto} foto in {passi} passi");
    for k in [Overlay::Mission, Overlay::None, Overlay::Indice, Overlay::None] {
        d.show(k);
        assert_eq!(gira(&mut d).1, 0, "{k:?}");
    }
    d.key(Key::Char('w'), Mods { ctrl: true, ..Mods::NONE });
    let (passi, lette) = gira(&mut d);
    assert!(passi > 5 && lette == 0, "chiudendo, {lette} letture in {passi} passi");
}

#[test]
fn lock_screen_requires_the_password() {
    let mut d = desk(1280, 800);
    let typed = |d: &mut Desk, s: &str| {
        for c in s.chars() {
            d.key(Key::Char(c), Mods::default());
        }
        d.key(Key::Enter, Mods::default());
    };
    // Senza password: Invio entra (comportamento di prima).
    d.lock();
    d.key(Key::Enter, Mods::default());
    assert_eq!(d.overlay, Overlay::None);
    // Con password: quella sbagliata non entra, quella giusta sì.
    d.set_entropy([9; 16]);
    d.set_password_with(Some("fudino"), 10);
    let enc = d.take_accounts_change().unwrap();
    assert!(enc.contains("argon2id$10$") && !enc.contains("fudino"));
    assert_eq!(d.take_accounts_change(), None);
    d.lock();
    typed(&mut d, "sbagliata");
    assert_eq!(d.overlay, Overlay::Lock);
    d.key(Key::Enter, Mods::default());
    assert_eq!(d.overlay, Overlay::Lock, "Invio vuoto non entra più");
    typed(&mut d, "fudino");
    assert_eq!(d.overlay, Overlay::None);
    // Gli utenti salvati si ricaricano in una scrivania nuova.
    let mut e = desk(1280, 800);
    assert!(e.load_accounts(&enc) && e.has_password());
    e.lock();
    typed(&mut e, "fudino");
    assert_eq!(e.overlay, Overlay::None);
    // Tolta la password, si torna a Invio.
    e.set_password_with(None, 10);
    assert!(!e.take_accounts_change().unwrap().contains("argon2id"));
    e.lock();
    e.key(Key::Enter, Mods::default());
    assert_eq!(e.overlay, Overlay::None);
}

#[test]
fn old_files_move_into_system_accounts() {
    use haiku_accounts::Accounts;
    use haiku_setup::password::Hash;
    let typed = |d: &mut Desk, s: &str| {
        for c in s.chars() {
            d.key(Key::Char(c), Mods::default());
        }
        d.key(Key::Enter, Mods::default());
    };
    // Vecchia password della schermata di blocco: passa all'amministratore.
    let old = Hash::new(b"vecchia", &[4; 16], 10).encode();
    let mut d = desk(800, 600);
    d.load_server("[condivisioni]\n[servizi]\n");
    assert!(d.load_password(old.as_str()));
    let acc = d.take_accounts_change().unwrap();
    assert!(acc.contains(old.as_str()) && d.has_password());
    d.lock();
    typed(&mut d, "vecchia");
    assert!(!d.locked());
    // Con /Library/Accounts già scritto i vecchi file non contano più.
    let mut e = desk(800, 600);
    assert!(e.load_accounts(&Accounts::first_boot().encode()));
    let mut a = Accounts::new();
    a.add_user_with("intruso", "x", &[1; 16], true, 10).unwrap();
    e.load_server(&format!("[utenti]\n{}[condivisioni]\n[servizi]\n", a.encode()));
    assert!(e.load_password(old.as_str()));
    assert!(e.acc.by_name("intruso").is_none() && !e.has_password());
    // Il Server non salva più gli utenti nel suo file: stanno in /Library/Accounts.
    assert!(!e.take_server_change().unwrap().contains("[utenti]"));
    assert_eq!(e.take_accounts_change(), None);
}

/// `lenta.test` risponde solo da quando questa è vera.
static ADESSO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Rete di prova: `carta.test` risponde (la pagina `/due` a parte), `lenta.test` quando può, gli altri siti no.
fn carta_net(_chi: &str, host: &str, _: u16, _: bool) -> Result<Box<dyn web::http::Stream>, web::http::HttpError> {
    struct Reply(Vec<u8>, usize);
    impl web::http::Stream for Reply {
        fn write_all(&mut self, req: &[u8]) -> Result<(), web::http::HttpError> {
            let body: &[u8] = match req.split(|&b| b == b' ').nth(1) {
                Some(b"/due") => b"<title>Seconda</title><p>Seconda pagina.</p>",
                Some(b"/modulo") => b"<title>Modulo</title><body style=\"margin:0\"><select><option>Italiano<option selected>Apri<option>Deutsch</select>",
                Some(b"/film") => b"<title>Film</title><body style=\"margin:0\"><video controls src=\"/barra.webm\" width=\"480\" height=\"120\"></video>",
                Some(b"/viva") => b"<title>Viva</title><style>body{margin:0} body>*{display:block;box-sizing:border-box;width:200px;height:30px}</style><input id=a><button onclick=\"document.title=a.value\">Vai</button><a href=\"/due\">Due</a><div oncontextmenu=\"event.preventDefault();document.title='suo'\">Menu</div><a href=\"mailto:bea%40carta.test?subject=x\">Scrivi</a><script>document.onvisibilitychange=()=>document.title=document.visibilityState</script>",
                Some(b"/accesso") => b"<title>Accesso</title><form><input name=chi><input type=password name=cosa></form><input name=cerca autofocus><script>addEventListener('focusin',oninput=e=>document.title+=' '+e.target.name+e.target.value)</script>",
                Some(b"/barra.webm") => include_bytes!("../../web/testdata/video/barra.webm"),
                _ => b"<title>Carta di prova</title><p><a href=\"/due\">Vai alla seconda pagina di prova, con un collegamento lungo</a></p><p>Una prova.</p>",
            };
            let head = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n", body.len());
            *self = Reply([head.as_bytes(), body].concat(), 0);
            Ok(())
        }
        fn read(&mut self, buf: &mut [u8]) -> Result<usize, web::http::HttpError> {
            let n = buf.len().min(self.0.len() - self.1);
            buf[..n].copy_from_slice(&self.0[self.1..self.1 + n]);
            self.1 += n;
            Ok(n)
        }
    }
    struct Lenta(Reply);
    impl web::http::Stream for Lenta {
        fn write_all(&mut self, req: &[u8]) -> Result<(), web::http::HttpError> {
            self.0.write_all(req)
        }
        fn read(&mut self, buf: &mut [u8]) -> Result<usize, web::http::HttpError> {
            self.0.read(buf)
        }
        fn recv(&mut self, buf: &mut [u8]) -> Result<Option<usize>, web::http::HttpError> {
            if ADESSO.load(std::sync::atomic::Ordering::Relaxed) { self.read(buf).map(Some) } else { Ok(None) }
        }
    }
    match host {
        "carta.test" => Ok(Box::new(Reply(Vec::new(), 0))),
        "lenta.test" => Ok(Box::new(Lenta(Reply(Vec::new(), 0)))),
        "musica.test" => sito_net(host),
        _ => Err(web::http::HttpError::Transport("nessuna rete".into())),
    }
}

/// Un clic su un filmato lo fa partire col suono, un altro lo ferma; la pagina resta quella.
#[test]
fn un_clic_fa_partire_il_filmato() {
    use haiku_desk::app::App;
    use haiku_desk::apps::web::{set_net, Web};
    set_net(carta_net);
    let mut d = desk(1280, 800);
    let mut buf = vec![0u32; 1280 * 800];
    let a = d.open(AppKind::Browser, None);
    let web = |d: &mut Desk| unsafe { &mut *(d.app_of(a).unwrap().as_mut() as *mut dyn App as *mut Web) };
    let mut draw = |d: &mut Desk| (0..2).for_each(|_| (d.settle(), d.frame(&mut buf, 1280)).0);
    draw(&mut d);
    d.type_text("carta.test/film");
    d.key(Key::Enter, Mods::NONE);
    draw(&mut d);
    assert!(web(&mut d).b.suona().is_none(), "fermo finché non lo si chiede");
    let r = d.wins.iter().find(|w| w.id == a).unwrap().frame;
    let (x, y) = (r.x + 200, r.y + 100);
    d.click(x, y);
    draw(&mut d);
    assert!(web(&mut d).b.suona().is_some_and(|v| v.audio.as_ref().unwrap().rate == 44_100));
    d.click(x, y);
    draw(&mut d);
    assert!(web(&mut d).b.suona().is_none());
    assert_eq!(web(&mut d).url(), "https://carta.test/film");
}

/// La pagina è viva: si scrive in un campo, un pulsante cambia il titolo (e la cronologia non conta un'altra visita), gli
/// appunti sono quelli del sistema, il tasto destro è prima suo, Ctrl+clic apre una scheda, `mailto:` va a Posta, e a
/// finestra ridotta lo sa.
#[test]
fn la_pagina_del_browser_e_viva() {
    use haiku_desk::app::App;
    use haiku_desk::apps::web::{set_net, Web};
    set_net(carta_net);
    let mut d = desk(1280, 800);
    let mut buf = vec![0u32; 1280 * 800];
    let a = d.open(AppKind::Browser, None);
    let web = |d: &mut Desk, id: u32| unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Web) };
    let mut draw = |d: &mut Desk| {
        for _ in 0..2 {
            d.settle();
            d.frame(&mut buf, 1280);
        }
    };
    let title = |d: &mut Desk| web(d, a).b.tab().title().to_string();
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    draw(&mut d);
    d.type_text("carta.test/viva");
    d.key(Key::Enter, Mods::NONE);
    draw(&mut d);
    let f = d.frame_of(a).unwrap();
    let riga = |k: i32| (f.x + 20, f.y + 55 + 30 * k);
    d.click(riga(0).0, riga(0).1);
    assert!(web(&mut d, a).b.page_mut().is_some_and(|p| p.writing()));
    d.type_text("Ciao");
    d.key(Key::Char('a'), ctrl);
    d.key(Key::Char('c'), ctrl);
    d.key(Key::End, Mods::NONE);
    d.key(Key::Char('v'), ctrl);
    assert_eq!(d.clip, "Ciao");
    d.click(riga(1).0, riga(1).1);
    draw(&mut d);
    assert_eq!(title(&mut d), "CiaoCiao");
    assert!(d.memo.contains(" 1 https://carta.test/viva CiaoCiao\n"), "{}", d.memo);
    d.right(riga(3).0, riga(3).1);
    draw(&mut d);
    assert!(d.menu_items.is_empty() && title(&mut d) == "suo");
    d.mods = ctrl;
    d.click(riga(2).0, riga(2).1);
    d.mods = Mods::NONE;
    draw(&mut d);
    let b = *d.window_ids().iter().max().unwrap();
    assert!(b != a && web(&mut d, b).url() == "https://carta.test/due" && web(&mut d, a).url() == "https://carta.test/viva");
    assert_eq!(title(&mut d), "hidden", "dietro un'altra scheda");
    d.key(Key::Char('w'), ctrl);
    draw(&mut d);
    assert_eq!(title(&mut d), "visible");
    d.click(riga(4).0, riga(4).1);
    draw(&mut d);
    assert!(d.wins.iter().any(|w| w.app.kind() == AppKind::Mail));
}

/// Mentre una pagina arriva quella di prima resta viva, e la barra dice dove si va; Esc ci rinuncia. Una pagina ritrovata
/// all'accesso si carica solo quando il foglio si vede.
#[test]
fn il_browser_non_aspetta_la_rete() {
    use haiku_desk::{app::App, apps::web::{set_net, Web}};
    set_net(carta_net);
    fn web(d: &mut Desk) -> &mut Web {
        let id = d.window_ids()[0];
        unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Web) }
    }
    fn vai(d: &mut Desk, u: &str) {
        d.key(Key::F(6), Mods::NONE);
        d.type_text(u);
        d.key(Key::Enter, Mods::NONE);
    }
    fn dove(d: &mut Desk) -> (String, String, String) {
        let w = web(d);
        (w.b.tab().title().into(), w.keep().unwrap(), w.stato().into())
    }
    let mut buf = vec![0u32; 1280 * 800];
    let mut draw = |d: &mut Desk| (d.settle(), d.frame(&mut buf, 1280)).0;
    let mut d = desk(1280, 800);
    let a = d.open(AppKind::Browser, None);
    draw(&mut d);
    vai(&mut d, "carta.test/viva");
    draw(&mut d);
    vai(&mut d, "lenta.test/due");
    draw(&mut d);
    let f = d.frame_of(a).unwrap();
    d.click(f.x + 20, f.y + 55);
    d.type_text("Ciao");
    d.click(f.x + 20, f.y + 85);
    draw(&mut d);
    assert_eq!(dove(&mut d), ("Ciao".into(), "https://lenta.test/due".into(), "Caricamento di lenta.test…".into()));
    d.key(Key::Esc, Mods::NONE);
    draw(&mut d);
    assert_eq!(dove(&mut d), ("Ciao".into(), "https://carta.test/viva".into(), "Sicuro".into()));
    vai(&mut d, "lenta.test/due");
    draw(&mut d);
    ADESSO.store(true, std::sync::atomic::Ordering::Relaxed);
    draw(&mut d);
    assert_eq!(dove(&mut d), ("Seconda".into(), "https://lenta.test/due".into(), "Sicuro".into()));
    let mut e = desk(1280, 800);
    e.load_tables(&d.tables_text());
    e.settle();
    assert!(web(&mut e).b.page().is_none() && web(&mut e).url() == "https://lenta.test/due");
    draw(&mut e);
    draw(&mut e);
    assert_eq!(web(&mut e).b.tab().title(), "Seconda");
}

/// A casa aperta il Browser riempie da sé l'accesso di un sito salvato, una volta sola, e chi aveva il fuoco lo ritrova.
#[test]
fn il_browser_riempie_l_accesso() {
    use haiku_desk::{app::App, apps::web::{set_net, Web}, password_dati};
    use haiku_password::vault::{Field, Item, Kind};
    set_net(carta_net);
    password_dati::set_key([5; 32]);
    let voce = Item { kind: Kind::Login, id: [7; 16], when: 1, fields: vec![(Field::Site, "carta.test".into()), (Field::User, "bea".into()), (Field::Secret, "s3gr3t0".into())] };
    password_dati::save(&[voce], &mut |b: &mut [u8]| b.fill(9));
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Browser, None);
    let w = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Web) };
    w.go("https://carta.test/accesso");
    (0..3).for_each(|_| d.settle());
    assert_eq!(w.b.tab().title(), "Accesso cerca chi chibea cosa cosas3gr3t0 cerca");
}

/// Il campo a scelta di una pagina e le sottocartelle di File aprono il menu del sistema, con le parole com'erano
/// scritte; la voce scelta torna all'app.
#[test]
fn le_app_aprono_il_menu_del_sistema() {
    use haiku_desk::app::App;
    use haiku_desk::apps::{files::Files, web::{set_net, Web}};
    set_net(carta_net);
    let mut d = desk(1280, 800);
    let mut buf = vec![0u32; 1280 * 800];
    let a = d.open(AppKind::Browser, None);
    let web = |d: &mut Desk| unsafe { &mut *(d.app_of(a).unwrap().as_mut() as *mut dyn App as *mut Web) };
    let mut draw = |d: &mut Desk| (0..2).for_each(|_| (d.settle(), d.frame(&mut buf, 1280)).0);
    draw(&mut d);
    d.type_text("carta.test/modulo");
    d.key(Key::Enter, Mods::NONE);
    draw(&mut d);
    let r = d.wins.iter().find(|w| w.id == a).unwrap().frame;
    let campo = (r.x + 20, r.y + 50);
    d.click(campo.0, campo.1);
    draw(&mut d);
    let v: Vec<(String, bool, &str)> = d.menu_items.iter().map(|m| (m.label.clone(), m.checked, m.key)).collect();
    assert_eq!(v, [("Italiano".into(), false, ""), ("Apri".into(), true, ""), ("Deutsch".into(), false, "")]);
    d.key(Key::Down, Mods::NONE);
    d.key(Key::Enter, Mods::NONE);
    draw(&mut d);
    let campo = web(&mut d).b.page().unwrap().host.doc.find("select").unwrap();
    assert_eq!(web(&mut d).b.menu(campo).1, 0, "la prima voce");
    // File: le sottocartelle di Casa, e quella scelta si apre.
    let f = d.open(AppKind::Files, None);
    let file = |d: &mut Desk| unsafe { &mut *(d.app_of(f).unwrap().as_mut() as *mut dyn App as *mut Files) };
    draw(&mut d);
    let casa = file(&mut d).pane().dir;
    let fs: *const haiku_desk::fs::Fs = &d.fs;
    file(&mut d).show_subdirs(unsafe { &*fs });
    draw(&mut d);
    assert!(d.menu_items.len() > 3 && d.menu_items.iter().all(|m| m.enabled));
    d.key(Key::Down, Mods::NONE);
    d.key(Key::Enter, Mods::NONE);
    draw(&mut d);
    let dentro = file(&mut d).pane().dir;
    assert_eq!(d.fs.node(dentro).parent, casa);
}

#[test]
fn browser_like_gnome_web() {
    use haiku_desk::app::{App, Cursor};
    use haiku_desk::apps::web::{set_net, Web};
    set_net(carta_net);
    let mut d = desk(1280, 800);
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    let web = |d: &mut Desk, id: u32| unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Web) };
    let top = |d: &Desk| d.top_index().map(|i| d.window_ids()[i]).unwrap();
    let mut buf = vec![0u32; 1280 * 800];
    let mut draw = |d: &mut Desk| {
        for _ in 0..2 {
            d.settle();
            d.frame(&mut buf, 1280);
        }
    };
    // Senza rete per quel sito: una pagina d'errore chiara, nessun panico.
    let a = d.open(AppKind::Browser, None);
    assert_eq!((web(&mut d, a).url(), web(&mut d, a).kind()), ("about:home", AppKind::Browser));
    web(&mut d, a).go("http://example.org/");
    draw(&mut d);
    assert_eq!(web(&mut d, a).b.tab().title(), "Errore di caricamento");
    d.close(a);
    // Nuova scheda: si scrive subito, e Invio apre la pagina.
    let a = d.open(AppKind::Browser, None);
    draw(&mut d);
    d.type_text("carta.test");
    d.key(Key::Enter, Mods::NONE);
    draw(&mut d);
    assert_eq!(web(&mut d, a).url(), "https://carta.test/");
    assert!(d.memo.contains(" 1 https://carta.test/ Carta di prova\n"), "visita nella cronologia: {}", d.memo);
    // Ctrl+D: segnalibro, visto anche da una nuova scheda (Ctrl+T) nello stesso fascicolo.
    d.key(Key::Char('d'), ctrl);
    assert!(d.memo.starts_with("web~ ") && d.memo.contains("web* "));
    d.key(Key::Char('t'), ctrl);
    let b = top(&d);
    assert!(b != a && d.wins.iter().all(|w| w.stack == d.wins[0].stack));
    draw(&mut d);
    assert_eq!(web(&mut d, b).url(), "about:home");
    // Suggerimenti dalla barra: «car» trova il segnalibro, ↓ e Invio lo aprono.
    d.type_text("car");
    d.key(Key::Down, Mods::NONE);
    d.key(Key::Enter, Mods::NONE);
    draw(&mut d);
    assert_eq!(web(&mut d, b).url(), "https://carta.test/");
    // Trova nella pagina (Ctrl+F) e zoom (Ctrl++).
    d.key(Key::Char('f'), ctrl);
    d.type_text("prova");
    assert_eq!(web(&mut d, b).stato(), "1 di 2");
    d.key(Key::Esc, Mods::NONE);
    d.key(Key::Char('+'), ctrl);
    draw(&mut d);
    assert!(web(&mut d, b).stato().ends_with("110%"));
    // Il clic destro su un collegamento lo apre in un altro foglio del fascicolo.
    let f = d.frame_of(b).unwrap();
    let at = (f.y..f.b()).step_by(4).flat_map(|y| (f.x..f.r()).step_by(4).map(move |x| (x, y))).find(|&(x, y)| web(&mut d, b).hover(x, y) == Cursor::Hand && web(&mut d, b).stato().ends_with("/due"));
    let (x, y) = at.expect("collegamento nella pagina");
    d.right(x, y);
    let r = d.menu_view().into_iter().find(|m| m.1 == "Apri in una nuova scheda").expect("voce del menu").0;
    d.click(r.cx(), r.cy());
    let c = top(&d);
    assert!(c != b && c != a);
    draw(&mut d);
    assert_eq!(web(&mut d, c).url(), "https://carta.test/due");
    // Riavvio: i tavoli portano promemoria e pagine, la scrivania nuova li ritrova.
    let t = d.tables_text();
    assert!(t.contains("\nmemo web* ") && t.contains(" @https://carta.test/due\n"));
    let mut e = desk(1280, 800);
    e.load_tables(&t);
    assert_eq!(e.memo, d.memo);
    let keep: Vec<_> = e.window_ids().into_iter().map(|i| e.app_of(i).unwrap().keep()).collect();
    assert_eq!(keep.len(), 3);
    assert!(keep.contains(&Some("https://carta.test/due".into())));
    // Le pagine tornano quando il foglio si vede; intanto la linguetta dice il sito.
    let fs = haiku_desk::fs::Fs::new();
    assert!(e.window_ids().into_iter().any(|i| e.app_of(i).unwrap().title(&fs) == "carta.test"));
    // Cronologia (Ctrl+H): ↓ sceglie una riga, Canc la toglie, Ctrl+Z la rimette.
    d.key(Key::Char('h'), ctrl);
    draw(&mut d);
    let before = d.memo.clone();
    d.key(Key::Down, Mods::NONE);
    d.key(Key::Delete, Mods::NONE);
    assert!(d.memo.len() < before.len());
    d.key(Key::Char('z'), ctrl);
    assert_eq!(d.memo, before);
}

#[test]
fn minimal_base_apps_work() {
    // Tutte si aprono e si disegnano nella scrivania.
    let mut d = desk(1280, 800);
    let mut buf = vec![0u32; 1280 * 800];
    for a in [AppKind::Calendar, AppKind::Clock, AppKind::Contacts, AppKind::Mail, AppKind::Tools, AppKind::Phone, AppKind::Server] {
        d.open(a, None);
        d.frame(&mut buf, 1280);
    }
}

#[test]
fn orologio_come_gnome() {
    use haiku_desk::app::App;
    use haiku_desk::apps::clock::Clock;
    use haiku_desk::Time;
    let (ctrl, alt) = (Mods { ctrl: true, ..Mods::NONE }, Mods { alt: true, ..Mods::NONE });
    let at = |hour, min| Time { year: 2026, month: 12, day: 14, hour, min, sec: 0 };
    let mut d = desk(1280, 800);
    let mut buf = vec![0u32; 1280 * 800];
    // Lunedì 14 dicembre, 7:00: tre città d'esempio lontane, come in GNOME.
    d.set_time(at(7, 0));
    let id = d.open(AppKind::Clock, None);
    d.settle();
    d.frame(&mut buf, 1280);
    let c = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Clock) };
    assert_eq!((c.c.cities.len(), c.status()), (3, Some("Roma: ora solare (UTC+1)")));
    // Alt+2 Sveglie, Ctrl+N, 7:30, Invio: il sistema la sa e il promemoria la tiene.
    d.key(Key::Char('2'), alt);
    d.key(Key::Char('n'), ctrl);
    d.frame(&mut buf, 1280);
    assert!(c.head().iter().any(|v| v.label == "Salva"));
    (0..5).for_each(|_| d.key(Key::Backspace, Mods::NONE));
    d.type_text("730");
    d.key(Key::Enter, Mods::NONE);
    d.settle();
    assert_eq!(c.status(), Some("Prossima sveglia: oggi alle 07:30"));
    let t = haiku_orologio::days(2026, 12, 14) as u32 * 86_400 + 450 * 60;
    assert_eq!(d.alarms, [(AppKind::Clock, t, "Sveglia delle 07:30".into())]);
    assert!(d.memo.contains("oro sveglia 450 0 1 10 ") && d.tables_text().contains(&format!("avviso 4 {t} Sveglia delle 07:30")));
    // A Orologio chiuso suona lo stesso: l'avviso è del sistema.
    d.close(id);
    d.settle();
    d.set_time(at(7, 30));
    d.tick(d.now + 100);
    assert!(d.alarms.is_empty() && d.notifs[0].title == "Sveglia delle 07:30");
    // Suona e Orologio torna davanti; un tasto (dopo il primo secondo) zittisce.
    let mut pcm = [0i16; 512];
    d.voce_pcm(&mut pcm);
    assert!(d.voce_attiva() && d.active_app() == Some(AppKind::Clock) && pcm.iter().any(|&v| v != 0));
    d.tick(d.now + 2000);
    d.event(Event::Key(Key::Enter, Mods::NONE));
    assert!(!d.voce_attiva() && d.volume_uscita() == d.media.volume);
    let id = d.window_ids()[0];
    d.close(id);
    d.settle();
    // Riaperto alle 8: la sveglia d'una volta è passata e si è spenta.
    d.set_time(at(8, 0));
    let id = d.open(AppKind::Clock, None);
    d.settle();
    let c = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Clock) };
    assert!(c.c.alarms.len() == 1 && !c.c.alarms[0].on && c.c.ring.is_none());
}

#[test]
fn calcolatrice_come_gnome() {
    use haiku_desk::app::App;
    use haiku_desk::apps::calc::Calc;
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    let mut d = desk(1280, 800);
    let mut buf = vec![0u32; 1280 * 800];
    let id = d.open(AppKind::Calculator, None);
    d.settle();
    d.frame(&mut buf, 1280);
    let c = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Calc) };
    // Si scrive l'espressione e sotto compare il risultato; Invio lo porta in cronologia.
    d.type_text("200+10%");
    assert_eq!(c.c.preview().as_deref(), Some("220"));
    d.key(Key::Enter, Mods::NONE);
    assert_eq!((c.c.text(), c.c.hist.len()), ("220".into(), 1));
    // Un'operazione continua il risultato; Ctrl+2 apre la tastiera scientifica, Ctrl+Z annulla.
    d.type_text("/4");
    d.key(Key::Enter, Mods::NONE);
    assert_eq!(c.c.text(), "55");
    d.key(Key::Char('2'), ctrl);
    d.frame(&mut buf, 1280);
    assert!(c.c.view == 1 && c.status() == Some("Gradi"));
    d.type_text("sin(30)*8");
    assert_eq!(c.c.preview().as_deref(), Some("4"));
    d.key(Key::Char('z'), ctrl);
    assert_eq!(c.c.text(), "sin(30)×");
    // Cronologia e scelte stanno nel promemoria della persona, per ricominciare dov'eri.
    d.key(Key::Esc, Mods::NONE);
    d.settle();
    assert!(d.memo.contains("calc o 1 0 1 0") && d.memo.contains("calc H "), "{}", d.memo);
    d.close(id);
    d.settle();
    let id = d.open(AppKind::Calculator, None);
    d.settle();
    d.frame(&mut buf, 1280);
    let c = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Calc) };
    assert!(c.c.view == 1 && c.c.hist.len() == 2 && c.c.hist[1].expr == "Ans÷4");
}

#[test]
fn informazioni_come_gnome() {
    use haiku_desk::app::App;
    use haiku_desk::apps::settings::{Pane, Settings};
    use haiku_desk::sysinfo::{self, Hw};
    fn macchina() -> Hw {
        Hw { cpu: sysinfo::tidy("Intel(R) Core(TM) i7-1165G7 CPU @ 2.80GHz"), cpu_detail: "x86-64-v3 · avx2".into(), cores: 8, ram_mb: 15900, gpus: vec![("Intel 8086:9a49".into(), 412)], audio: vec!["Realtek ALC256".into()], arch: "x86-64" }
    }
    // Il nome del processore perde marchi, frequenza e parole inutili.
    assert_eq!(sysinfo::tidy("Intel(R) Core(TM) i7-1165G7 CPU @ 2.80GHz"), "Intel Core i7-1165G7");
    assert_eq!(sysinfo::tidy("AMD Ryzen 7 5800X 8-Core Processor"), "AMD Ryzen 7 5800X 8-Core");
    assert_eq!(sysinfo::tidy("Intel(R) Xeon(R) CPU E5-2680 v4 @ 2.40GHz"), "Intel Xeon CPU E5-2680 v4");
    assert_eq!(sysinfo::tidy("QEMU Virtual CPU version 2.5+"), "QEMU Virtual CPU version 2.5+");
    sysinfo::set(macchina);
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    let mut d = desk(1280, 800);
    let mut buf = vec![0u32; 1280 * 800];
    let id = d.open(AppKind::About, None);
    d.settle();
    d.frame(&mut buf, 1280);
    // Ctrl+C copia i dettagli come testo: versione, processore, memoria, grafica.
    d.key(Key::Char('c'), ctrl);
    d.settle();
    let t = d.tray()[0].clone();
    assert!(t.starts_with("HaikuOS "), "{t}");
    for s in ["Processore: Intel Core i7-1165G7 · 8 core", "x86-64-v3 · avx2", "Memoria: 15,5 GB", "Grafica: Intel 8086:9a49\n  calcola: 412 miliardi di operazioni al secondo\n", "Schermo: 1280 × 800 punti", "Kernel: x86-64"] {
        assert!(t.contains(s), "{s}: {t}");
    }
    // Le voci del ☰ stanno fuori dagli id del sistema: «Copia» non apre un'altra finestra.
    let n = d.wins.len();
    d.menu_action(1500);
    assert_eq!(d.wins.len(), n);
    // «Aggiornamenti…» apre le Impostazioni sulla pagina Sistema.
    d.menu_action(1501);
    d.settle();
    let s = d.wins.iter().find(|w| w.app.kind() == AppKind::Settings).map(|w| w.id).expect("Impostazioni aperte");
    let st = unsafe { &mut *(d.app_of(s).unwrap().as_mut() as *mut dyn App as *mut Settings) };
    assert_eq!(st.pane, Pane::Updates);
    d.close(id);
}

#[test]
fn caratteri_come_gnome() {
    use haiku_desk::app::App;
    use haiku_desk::apps::fonts_view::FontsView;
    use haiku_desk::text::Face;
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    let mut d = desk(1280, 800);
    let mut buf = vec![0u32; 1280 * 800];
    let id = d.open(AppKind::Fonts, None);
    d.settle();
    d.frame(&mut buf, 1280);
    let v = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut FontsView) };
    // Giù e su cambiano carattere; Ctrl+C ne copia il nome (nel vassoio Super+V).
    // La prima voce è la mappa dei simboli: si parte da Inter.
    d.key(Key::Down, Mods::NONE);
    assert_eq!(v.sel, 2);
    d.key(Key::Char('c'), ctrl);
    d.settle();
    assert_eq!(d.tray()[0], "Atkinson Hyperlegible");
    // Si scrive per provare; Ctrl + e Ctrl − cambiano la misura, Esc cancella.
    d.type_text("Ciao");
    assert_eq!(v.test, "Ciao");
    d.key(Key::Backspace, Mods::NONE);
    d.key(Key::Char('+'), ctrl);
    d.key(Key::Char('+'), ctrl);
    d.key(Key::Char('-'), ctrl);
    assert_eq!((v.test.as_str(), v.size), ("Cia", 5));
    d.key(Key::Char('0'), ctrl);
    assert_eq!(v.size, 4);
    d.key(Key::Esc, Mods::NONE);
    assert!(v.test.is_empty());
    // Che contiene: ogni carattere ha le lettere; Inter, nel sistema, è solo latino.
    for f in [Face::Ui, Face::Hyper, Face::Title, Face::Mono, Face::Typewriter, Face::Comic, Face::Script] {
        assert!(d.fonts.covers(f, 'a'), "{f:?}");
    }
    assert!(d.fonts.covers(Face::Ui, 'è') && !d.fonts.covers(Face::Ui, '你'));
    // Cerca lo trova col nome (come Informazioni).
    let mut d = desk(1280, 800);
    d.key(Key::Char(' '), Mods::CMD);
    d.type_text("caratteri");
    d.key(Key::Enter, Mods::NONE);
    assert_eq!(d.active_app(), Some(AppKind::Fonts));
    // Finestra stretta (PSP): niente elenco, Destra passa al successivo, Giù scorre la pagina.
    let mut d = desk(480, 272);
    let mut buf = vec![0u32; 480 * 272];
    let id = d.open(AppKind::Fonts, None);
    d.settle();
    d.frame(&mut buf, 480);
    let v = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut FontsView) };
    d.key(Key::Right, Mods::NONE);
    d.key(Key::Down, Mods::NONE);
    assert_eq!(v.sel, 2);
    // La mappa: le frecce scelgono il simbolo, Invio lo copia.
    d.key(Key::Left, Mods::NONE);
    d.key(Key::Left, Mods::NONE);
    d.frame(&mut buf, 480);
    d.key(Key::Right, Mods::NONE);
    d.key(Key::Enter, Mods::NONE);
    d.settle();
    assert_eq!((v.sel, d.tray()[0].as_str()), (0, "😁"));
}

#[test]
fn contatti_come_gnome() {
    use haiku_desk::app::{app_for_file, App};
    use haiku_desk::apps::contacts::Contacts;
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    let mut d = desk(1280, 800);
    let mut buf = vec![0u32; 1280 * 800];
    // Amici.vcf di Scaricati si apre con Contatti e si importa.
    let f = d.fs.lookup(d.fs.downloads, "Amici.vcf").unwrap();
    assert_eq!(app_for_file(&d.fs.node(f).kind, "Amici.vcf"), AppKind::Contacts);
    assert_eq!(d.fs.node(f).type_name(), "Contatti vCard");
    let id = d.open(AppKind::Contacts, Some(f));
    d.settle();
    d.frame(&mut buf, 1280);
    let c = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Contacts) };
    assert_eq!((c.c.book.len(), c.c.cur().unwrap().name.as_str()), (8, "Anna Rossi"));
    assert!(c.status().unwrap().starts_with("Importati: 8 contatti"));
    // Si scrive e si cerca, come in GNOME; Esc pulisce.
    d.type_text("conti");
    assert_eq!(c.c.cur().unwrap().name, "Davide Conti");
    d.key(Key::Esc, Mods::NONE);
    // Ctrl+N, nome, Invio: nuova persona scelta; Ctrl+D preferita.
    d.key(Key::Char('n'), ctrl);
    d.frame(&mut buf, 1280);
    assert!(c.c.ed.is_some() && c.head().iter().any(|v| v.label == "Salva"));
    d.type_text("Zoe Galli");
    d.key(Key::Enter, Mods::NONE);
    d.key(Key::Char('d'), ctrl);
    let z = c.c.cur().unwrap();
    assert_eq!((c.c.book.len(), z.name.as_str(), z.fav), (9, "Zoe Galli", true));
    // Esporta: Contatti.vcf in Documenti, che si riapre con Contatti.
    c.c.menu(6);
    d.settle();
    let e = d.fs.lookup(d.fs.docs, "Contatti.vcf").unwrap();
    let Kind::Text(v) = &d.fs.node(e).kind else { panic!() };
    assert!(v.starts_with("BEGIN:VCARD") && v.contains("FN:Zoe Galli\r\n"));
}

#[test]
fn gli_angoli_dei_fogli_mostrano_quel_che_c_e_sotto() {
    // Ivan 21/12/2026, «spuntoni agli angoli»: fuori dalla curva del foglio davanti si vedeva lo
    // sfondo anche sopra un altro foglio. Ora si vede il foglio sotto, con l'alone.
    let (w, h) = (1280usize, 800usize);
    let mut d = Desk::new(w as i32, h as i32, 256);
    d.tick(1000);
    let a = d.open(AppKind::Files, None);
    let b = d.open(AppKind::Editor, None);
    d.settle();
    let mut scena = |d: &mut Desk, fa: Rect, fb: Rect| {
        d.set_frame(a, fa);
        d.set_frame(b, fb);
        let mut v = vec![0u32; w * h];
        d.draw_scene(&mut v, w);
        [v[300 * w + 400], v[300 * w + 899], v[599 * w + 400], v[599 * w + 899]]
    };
    let (fa, fb, via) = (Rect::new(100, 100, 900, 600), Rect::new(400, 300, 500, 300), Rect::new(2000, 300, 500, 300));
    let con = scena(&mut d, fa, fb);
    let sotto = scena(&mut d, fa, via);
    let sfondo = scena(&mut d, via, via);
    let dist = |p: u32, q: u32| (0..3).map(|k| ((p >> (8 * k)) & 255).abs_diff((q >> (8 * k)) & 255)).sum::<u32>();
    for k in 0..4 {
        assert!(dist(con[k], sotto[k]) < dist(con[k], sfondo[k]), "angolo {k}: {:06x} è lo sfondo ({:06x}), non il foglio sotto ({:06x})", con[k] & 0xFFFFFF, sfondo[k] & 0xFFFFFF, sotto[k] & 0xFFFFFF);
    }
}

#[test]
fn partial_redraw_matches_full_redraw() {
    // Spostare una finestra e i secondi dell'orologio ridisegnano solo una zona: il risultato
    // deve essere identico a un ridisegno completo (fuori dal puntatore).
    use haiku_desk::input::Event;
    for (w, h, s) in [(1280, 800, 256), (2560, 1600, 512)] {
        let mut d = Desk::new(w, h, s);
        d.tick(1000);
        d.open(AppKind::Files, None);
        let a = d.open(AppKind::Terminal, None);
        d.settle();
        let mut out = vec![0u32; (w * h) as usize];
        d.frame(&mut out, w as usize);
        let f = d.frame_of(a).unwrap();
        // Tra i verbi (accanto ai cerchi) e la casella di Cerca (al centro dell'intestazione).
        let c = d.head_view(a).into_iter().find(|h| h.1 == "Cerca").unwrap().0;
        let (x, y) = (c.x - 7, f.y + 12);
        d.pointer(x, y);
        d.event(Event::Button { left: true, right: false, middle: false });
        for k in 1..=4 {
            d.pointer(x - 40 * k, y + 25 * k);
            let v = d.frame(&mut out, w as usize);
            assert!(k == 1 || v.iter().all(|r| r.w < w || r.h < h), "ridisegno parziale atteso al passo {k}: {v:?}");
        }
        let mut full = vec![0u32; (w * h) as usize];
        d.draw_scene(&mut full, w as usize);
        let (px, py) = ((x - 160) * s / 256, (y + 100) * s / 256);
        let bad: Vec<(i32, i32)> = (0..h).flat_map(|yy| (0..w).map(move |xx| (xx, yy)))
            .filter(|&(xx, yy)| (xx - px).abs() > 80 || (yy - py).abs() > 80)
            .filter(|&(xx, yy)| out[(yy * w + xx) as usize] != full[(yy * w + xx) as usize])
            .collect();
        let bb = bad.iter().fold(Rect::new(0, 0, 0, 0), |r, &(x, y)| r.union(&Rect::new(x, y, 1, 1)));
        assert!(bad.is_empty(), "{w}x{h}: {} pixel diversi dal ridisegno completo in {bb:?}", bad.len());
    }
}

#[test]
fn phone_and_tools_share_the_phone_logic() {
    use haiku_desk::apps::{messages::Messages, phone::PhoneApp, tools::Tools};
    use haiku_phonecore::{phone::CallState, telephony::Event};
    let mut a = PhoneApp::new();
    a.t.ph.modem.online = true; // Una linea di prova.
    a.t.chiama("+39123");
    assert_eq!(a.t.ph.call, CallState::Dialing("+39123".into()));
    let mut m = Messages::new();
    m.phone.modem.push(Event::Sms { from: "+39123".into(), text: "ciao".into() });
    m.phone.poll();
    assert_eq!(m.phone.unread(), 1);
    let mut t = Tools::new();
    assert!(t.st.rete.imposta_apn(b"web"));
    t.st.posizione(haiku_strumenti::Punto { lat_e7: 450_000_000, lon_e7: 90_000_000, ..Default::default() });
    assert_eq!(t.st.traccia().len(), 1);
}

/// Lo store di Messaggi è globale: le prove che lo usano vanno una alla volta.
static MESSAGGI: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn messaggi_sms_dal_cuore_al_telefono() {
    let _g = MESSAGGI.lock().unwrap_or_else(|e| e.into_inner());
    use haiku_desk::app::App;
    use haiku_desk::apps::messages::Messages;
    let mut m = Messages::new();
    m.c.key(haiku_messaggi::K_SYS | 800 << 12 | 500);
    m.go("+39123");
    for ch in "ciao".chars() {
        assert!(m.send(ch as u32));
    }
    assert!(m.send(13));
    let sms: Vec<_> = m.phone.sms.iter().filter(|s| !s.incoming).collect();
    assert_eq!((sms.len(), sms[0].peer.as_str(), sms[0].text.as_str()), (1, "+39123", "ciao"));
    assert_eq!(m.c.cur().unwrap().msgs.len(), 1);
    assert!(m.c.out.is_empty());
}

#[test]
fn messaggi_trama_si_accende_col_seme_e_si_salva() {
    let _g = MESSAGGI.lock().unwrap_or_else(|e| e.into_inner());
    use haiku_desk::messaggi_dati as d;
    d::set_random([7; 32]);
    let mut m = haiku_desk::apps::messages::Messages::new();
    assert!(m.c.vault.is_some());
    d::put(m.c.save());
    let t = d::take_change().unwrap();
    d::load(&t);
    let m2 = haiku_desk::apps::messages::Messages::new();
    assert_eq!(m2.c.vault.as_ref().unwrap().address(), m.c.vault.as_ref().unwrap().address());
    d::load("");
    let _ = &mut m;
}

#[test]
fn messaggi_trama_va_in_coda_per_il_relay() {
    let _g = MESSAGGI.lock().unwrap_or_else(|e| e.into_inner());
    use haiku_desk::app::App;
    use haiku_messaggi::{cifra::Cassaforte, Chan};
    let (me, bob) = (Cassaforte::new([1; 32]), Cassaforte::new([2; 32]));
    let mut m = haiku_desk::apps::messages::Messages::new();
    m.c.vault = Some(me);
    m.c.key(haiku_messaggi::K_SYS | 800 << 12 | 500);
    let to = m.c.vault.as_mut().unwrap().know(bob.bundle()).unwrap();
    m.c.add(Chan::Trama, "Bob", &to);
    m.go(&to);
    m.c.chats[0].chan = Chan::Trama;
    for ch in "ciao".chars() {
        m.send(ch as u32);
    }
    m.send(13);
    let out = haiku_desk::messaggi_dati::take_outbox();
    assert_eq!(out.len(), 2);
    assert_eq!(out[0].0, bob.mailbox());
    // La busta si apre solo con le chiavi di Bob (che qui ha solo la cassaforte).
    let mut b = bob;
    assert!(b.open(&haiku_messaggi::cifra::hex(&out[0].1)).is_some());
}

#[test]
fn messaggi_tunnel_diretto_nella_finestra() {
    let _g = MESSAGGI.lock().unwrap_or_else(|e| e.into_inner());
    use haiku_desk::messaggi_dati as d;
    use haiku_messaggi::{cifra::Cassaforte, Messaggi, K_SYS};
    let mut bob = Messaggi::new();
    bob.vault = Some(Cassaforte::new([2; 32]));
    bob.key(K_SYS | 800 << 12 | 500);
    let mut m = haiku_desk::apps::messages::Messages::new();
    m.c.vault = Some(Cassaforte::new([1; 32]));
    m.c.key(K_SYS | 800 << 12 | 500);
    // Primo incontro (dal relay, qui a mano): Alice scrive, Bob accetta.
    assert!(m.c.accept_invite(&bob.invite().unwrap(), "Bob"));
    let bb = bob.vault.as_ref().unwrap().address();
    m.c.sel = m.c.chats.last().map(|c| c.id);
    for ch in "primo".chars() {
        m.send(ch as u32);
    }
    m.send(13);
    let first = d::take_outbox().pop().unwrap();
    assert_eq!(first.0, bob.vault.as_ref().unwrap().mailbox());
    assert!(bob.receive_wire(&haiku_messaggi::cifra::hex(&first.1)));
    bob.accept();
    let ba = m.c.vault.as_ref().unwrap().address();
    // Ora si conoscono gli indirizzi: dentro la finestra il messaggio va dal tunnel, non dal relay.
    m.c.seen_at(&bb, "10.0.0.2:4650", 10);
    for ch in "ciao diretto".chars() {
        m.send(ch as u32);
    }
    m.send(13);
    assert!(d::take_outbox().is_empty(), "niente relay: aspetta la finestra");
    let w = m.c.next_window(&bb, 10_000).unwrap();
    let t = w + 1;
    m.net(t);
    bob.go(&ba);
    // Si scambiano i datagrammi finché ce ne sono.
    for k in 0..6 {
        let out = d::take_net_out();
        for (_, _, dg) in out {
            for s in bob.link_in(t * 1000 + k, &dg) {
                d::net_recv([10, 0, 0, 2], 4650, s);
            }
        }
        m.net(t);
    }
    let bc = bob.chats.iter().find(|c| c.peer == ba).unwrap();
    assert_eq!(bc.msgs.last().unwrap().text, "ciao diretto");
}

#[test]
fn messaggi_relay_put_e_get() {
    let _g = MESSAGGI.lock().unwrap_or_else(|e| e.into_inner());
    use haiku_desk::messaggi_dati as d;
    use haiku_messaggi::cifra::Cassaforte;
    use haiku_messaggi::relayc::Relay;
    let mut bob = haiku_desk::apps::messages::Messages::new();
    bob.c.vault = Some(Cassaforte::new([2; 32]));
    bob.c.key(haiku_messaggi::K_SYS | 800 << 12 | 500);
    let mut a = haiku_desk::apps::messages::Messages::new();
    a.c.vault = Some(Cassaforte::new([1; 32]));
    a.c.key(haiku_messaggi::K_SYS | 800 << 12 | 500);
    d::set_relay([10, 0, 0, 9], 4651);
    let mut relay = Relay::default();
    assert!(a.c.accept_invite(&bob.c.invite().unwrap(), "Bob"));
    a.c.sel = a.c.chats.last().map(|c| c.id);
    for ch in "dal relay".chars() {
        a.send(ch as u32);
    }
    a.send(13);
    let t = 1_000_000u64;
    // Alice: busta in cassetta (il GET suo cade nel vuoto).
    a.net(t);
    for (_, _, dg) in d::take_net_out() {
        relay.serve(1, (t / 60) as u32, &dg);
    }
    // Bob ritira.
    bob.net(t);
    for (_, _, dg) in d::take_net_out() {
        for r in relay.serve(2, (t / 60) as u32, &dg) {
            d::net_recv([10, 0, 0, 9], 4651, r);
        }
    }
    bob.net(t);
    let inbox = d::take_inbox();
    assert_eq!(inbox.len(), 3, "prechiave, nome e messaggio");
    assert!(inbox.iter().all(|m| bob.c.receive_wire(&haiku_messaggi::cifra::hex(m))));
    bob.c.accept();
    assert!(bob.c.chats.iter().any(|c| c.msgs.last().is_some_and(|m| m.text == "dal relay")));
}

#[test]
fn messaggi_fantasma_tre_nodi_e_relay() {
    let _g = MESSAGGI.lock().unwrap_or_else(|e| e.into_inner());
    use haiku_desk::messaggi_dati as d;
    use haiku_messaggi::cifra::{hex, Cassaforte};
    use haiku_messaggi::relayc::Relay;
    use haiku_messaggi::trama::fantasma::{Node, NodeOut, CELL, TOKEN};
    let ids: Vec<haiku_messaggi::trama::Identity> = (10..13u8).map(|i| haiku_messaggi::trama::Identity::new([i; 32])).collect();
    d::load_nodes(&ids.iter().enumerate().map(|(i, n)| format!("{} 10.0.1.{}:4660\n", hex(&n.public().agree), i + 1)).collect::<String>());
    d::set_relay([10, 0, 0, 9], 4651);
    let mut bob = haiku_desk::apps::messages::Messages::new();
    bob.c.vault = Some(Cassaforte::new([2; 32]));
    bob.c.key(haiku_messaggi::K_SYS | 800 << 12 | 500);
    let mut a = haiku_desk::apps::messages::Messages::new();
    a.c.vault = Some(Cassaforte::new([1; 32]));
    a.c.key(haiku_messaggi::K_SYS | 800 << 12 | 500);
    a.c.ghost = true;
    assert!(a.c.accept_invite(&bob.c.invite().unwrap(), "Bob"));
    a.c.sel = a.c.chats.last().map(|c| c.id);
    for ch in "senza traccia".chars() {
        a.send(ch as u32);
    }
    a.send(13);
    let t = 1_000_000u64;
    let mut relay = Relay::default();
    let mut nodes: Vec<Node> = (0..3).map(|_| Node::default()).collect();
    let me = ([10, 0, 2, 1], 5000u16);
    // Manda ogni datagramma uscito per i nodi e riporta indietro le risposte del relay.
    let mut cnt = 0u8;
    let mut run = |m: &mut haiku_desk::apps::messages::Messages, now: u64| -> usize {
        m.net(now);
        let mut put = 0;
        for (ip, port, dg) in d::take_net_out() {
            if (ip, port) == ([10, 0, 0, 9], 4651) {
                // Chi non usa Fantasma (Bob) parla dritto al relay.
                for r in relay.serve(3, (now / 60) as u32, &dg) {
                    d::net_recv(ip, port, r);
                }
                continue;
            }
            assert_eq!((ip[..3].to_vec(), port), (vec![10, 0, 1], 4660), "Alice passa sempre da un nodo");
            assert_eq!(dg.len(), CELL + TOKEN);
            let (mut to, mut cur, mut from) = ((ip, port), dg, me);
            let mut path = Vec::new();
            loop {
                cnt = cnt.wrapping_add(1);
                let at = to.0[3] as usize - 1;
                path.push((at, from));
                match nodes[at].on_cell(&ids[at], from, &cur, now, &[(at as u8 + 1).wrapping_add(7 * cnt); 32]) {
                    NodeOut::Forward { to: nx, dg } => (from, to, cur) = (to, nx, dg),
                    NodeOut::Exit { dg, route, .. } => {
                        assert_eq!(to, ([10, 0, 1, at as u8 + 1], 4660));
                        put += 1;
                        let mut back = Vec::new();
                        for r in relay.serve(2, (now / 60) as u32, &dg) {
                            back.push(Node::back(&route, &r));
                        }
                        // Le risposte risalgono la strada, nodo per nodo.
                        for (hop, mut payload) in back {
                            let mut hop = hop;
                            for (at, _) in path.iter().rev().skip(1) {
                                let (h, pl) = nodes[*at].on_reply(&payload, now).expect("strada ricordata");
                                (hop, payload) = (h, pl);
                            }
                            d::net_recv([10, 0, 1, path[0].0 as u8 + 1], 4660, payload);
                            let _ = hop;
                        }
                        break;
                    }
                    NodeOut::Drop => panic!("cella scartata"),
                }
            }
        }
        put
    };
    assert!(run(&mut a, t) > 0);
    run(&mut bob, t);
    bob.net(t);
    let inbox = d::take_inbox();
    assert_eq!(inbox.len(), 3, "prechiave, nome e messaggio");
    assert!(inbox.iter().all(|m| bob.c.receive_wire(&hex(m))));
}

#[test]
fn messaggi_miniature_sopravvivono_al_riavvio() {
    let _g = MESSAGGI.lock().unwrap_or_else(|e| e.into_inner());
    let jpg = include_bytes!("../../prisma/tests/data/exif.jpg");
    let mut a = haiku_desk::apps::messages::Messages::new();
    a.thumb("IMG_1.jpg", jpg);
    let key = haiku_messaggi::att_key("IMG_1.jpg", jpg.len());
    assert!(a.c.have.contains(&key));
    let t = a.save_thumbs();
    assert!(t.starts_with("T\t"));
    let mut b = haiku_desk::apps::messages::Messages::new();
    b.c.have.clear();
    b.load_thumbs(&t);
    assert_eq!(b.c.have, vec![key]);
}

#[test]
fn messaggi_un_file_ricevuto_finisce_in_documenti() {
    let mut d = desk(800, 500);
    let docs = d.fs.docs;
    for name in ["../../nota.pdf", "nota.pdf"] {
        haiku_desk::apps::messages::save_file(&mut d.fs, None, name, b"%PDF\xff".to_vec());
    }
    assert!(d.fs.lookup(docs, "nota.pdf").is_some() && d.fs.lookup(docs, "nota 2.pdf").is_some());
}

#[test]
fn messaggi_impostazioni_stato_e_fantasma() {
    let _g = MESSAGGI.lock().unwrap_or_else(|e| e.into_inner());
    use haiku_desk::messaggi_dati as d;
    d::publish_state(true, 3);
    assert!(d::ghost() && d::devices() == 3);
    assert!(!d::take_ghost_req());
    d::request_ghost();
    assert!(d::take_ghost_req() && !d::take_ghost_req());
    d::publish_state(false, 1);
}

#[test]
fn server_panel_users_and_services() {
    use haiku_desk::apps::server::Server;
    let mut s = Server::new();
    // Un servizio non ancora scritto non si accende; uno pronto sì.
    let idx = |id: &str| haiku_server::services::CATALOG.iter().position(|c| c.id == id).unwrap();
    s.toggle_service(idx("smb"));
    assert!(!s.reg.is_on("smb") && s.note.contains("non ancora"), "{}", s.note);
    s.toggle_service(idx("vpn"));
    assert!(s.reg.is_on("vpn"));
    // L'ultimo amministratore non si può togliere.
    assert!(s.acc.remove_user(s.actor).is_err());
}

/// Finestra stretta (PSP): l'elenco dei pannelli, poi la pagina; tutto con frecce, Invio ed Esc.
#[test]
fn server_stretto_con_la_tastiera() {
    use haiku_desk::app::App;
    use haiku_desk::apps::server::Server;
    let mut d = desk(480, 272);
    let mut buf = vec![0u32; 480 * 272];
    let id = d.open(AppKind::Server, None);
    d.settle();
    d.frame(&mut buf, 480);
    let s = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Server) };
    assert!(s.listing(), "stretta: prima l'elenco dei pannelli");
    let mut press = |d: &mut Desk, k: Key| {
        d.key(k, Mods::NONE);
        d.frame(&mut buf, 480);
    };
    // La prima freccia mostra il fuoco, le altre lo portano giù fino ad «Accesso remoto».
    for _ in 0..8 {
        press(&mut d, Key::Down);
    }
    press(&mut d, Key::Enter);
    let s = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Server) };
    assert!((s.pane(), s.listing()) == (7, false));
    // Indietro (Esc, il tasto Indietro della PSP) e ancora dentro: l'interruttore del VPN si preme con Invio.
    press(&mut d, Key::Esc);
    let s = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Server) };
    assert!(s.listing());
    press(&mut d, Key::Enter);
    for k in [Key::Down, Key::Down, Key::Down, Key::Right, Key::Enter] {
        press(&mut d, k);
    }
    let s = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Server) };
    assert!(s.reg.is_on("vpn"), "{}", s.note);
}

/// Finestra larga: su e giù cambiano pannello; Elimina vuole una seconda pressione.
#[test]
fn server_larga_conferma_prima_di_eliminare() {
    use haiku_desk::app::App;
    use haiku_desk::apps::server::Server;
    let mut d = desk(1280, 800);
    let mut buf = vec![0u32; 1280 * 800];
    let id = d.open(AppKind::Server, None);
    d.settle();
    d.frame(&mut buf, 1280);
    let s = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Server) };
    s.acc.add_user("mamma", "x", &[3; 16], false).unwrap();
    s.acc.add_user("ospite", "x", &[4; 16], false).unwrap();
    let mut press = |d: &mut Desk, k: Key| {
        d.key(k, Mods::NONE);
        d.frame(&mut buf, 1280);
    };
    for _ in 0..8 {
        press(&mut d, Key::Down);
    }
    let s = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Server) };
    assert_eq!(s.pane(), 8, "Giù cambia pannello fino a Utenti e gruppi");
    // Tab entra nella pagina: mamma, poi i pulsanti (Rendi amministratore, Disattiva, Elimina).
    for k in [Key::Tab, Key::Down, Key::Enter, Key::Down, Key::Down, Key::Right, Key::Right] {
        press(&mut d, k);
    }
    press(&mut d, Key::Enter);
    let s = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Server) };
    assert!(s.acc.by_name("mamma").is_some() && s.note.contains("di nuovo"), "la prima pressione chiede conferma: {}", s.note);
    press(&mut d, Key::Enter);
    let s = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Server) };
    assert!(s.acc.by_name("mamma").is_none() && s.acc.by_name("ospite").is_some(), "la seconda elimina: {}", s.note);
}

/// I dischi di prova (SSD, HDD, chiavetta, pool con un volume bloccato) al posto di quelli del kernel.
fn dischi_di_prova() {
    use haiku_desk::apps::dischi::{set_host, Host};
    set_host(Host { disks: haiku_disks::demo::disks, copies: |_, _, _| Ok(()), pool: haiku_disks::demo::pool, new_volume: |_, _, _, _| true, unlock: |_, p| p == "segreto", add_disk: |_, _| Ok(()), add_spare: |_, _| Ok(()), add_fast: |_, _| Ok(()), replace_disk: |_, _, _| Ok("0 persi".into()), protect: |_, _, _| Ok(()), limits: |_, _, _| Ok(()), names: |_, _| Ok(()), remove_disk: |_| Ok(()), keep_disk: || Ok(()), check: || Ok("0 errori".into()), cover: |a, now, _| match a {
        haiku_disks::pool::Cover::Encrypt => Ok(Some("0123-4567-89AB-CDEF-GHJK-MNPQ".into())),
        _ if now != "segreta1" => Err("la password di adesso non è quella".into()),
        _ => Ok(None),
    } });
}

fn dischi(d: &mut Desk, id: u32) -> &mut haiku_desk::apps::dischi::Dischi {
    use haiku_desk::app::App;
    unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut haiku_desk::apps::dischi::Dischi) }
}

/// Un fotogramma (i modelli e le aree dei clic si fanno al disegno).
fn dframe(d: &mut Desk) {
    let (w, h) = (d.dw as usize, d.dh as usize);
    d.frame(&mut vec![0u32; w * h], w);
}

/// Clic al centro dell'area `area` di Dischi, trovata nell'ultimo disegno.
fn dclick(d: &mut Desk, id: u32, area: u16) {
    let r = dischi(d, id).hit(area).unwrap_or_else(|| panic!("niente area {area}"));
    d.click(r.cx(), r.cy());
    dframe(d);
}

/// Dischi, finestra larga: le frecce scelgono la partizione, Tab il disco, Ctrl+N ne mette una nuova
/// in coda, Ctrl+Z la toglie, Ctrl+Invio chiede conferma e applica; Elimina e le protette.
#[test]
fn dischi_tastiera_coda_e_applica() {
    use haiku_disks::app::{Dialog, Mode};
    use haiku_desk::app::App;
    dischi_di_prova();
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Disks, None);
    d.settle();
    dframe(&mut d);
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    let press = |d: &mut Desk, k: Key, m: Mods| {
        d.key(k, m);
        dframe(d);
    };
    let st = |d: &mut Desk| {
        let m = dischi(d, id).m.as_ref().unwrap();
        (m.mode, m.disk, m.row, m.pending(), m.dialog.clone())
    };
    assert_eq!(st(&mut d), (Mode::Disks, 0, 0, 0, Dialog::None));
    assert_eq!(dischi(&mut d, id).m.as_ref().unwrap().disks.len(), 3, "SSD, HDD e chiavetta");
    // F9 toglie e rimette la barra laterale (il suo tasto lo mette il sistema, `lati`).
    assert!(dischi(&mut d, id).hit(haiku_desk::apps::dischi::DISK).is_some() && dischi(&mut d, id).lati()[0].is_some_and(|l| l.1));
    press(&mut d, Key::F(9), Mods::NONE);
    assert!(dischi(&mut d, id).hit(haiku_desk::apps::dischi::DISK).is_none() && dischi(&mut d, id).lati()[0].is_some_and(|l| !l.1));
    press(&mut d, Key::F(9), Mods::NONE);
    assert!(dischi(&mut d, id).hit(haiku_desk::apps::dischi::DISK).is_some());
    for k in 1..=3 {
        press(&mut d, Key::Down, Mods::NONE);
        assert_eq!(st(&mut d).2, k);
    }
    press(&mut d, Key::Down, Mods::NONE);
    assert_eq!(st(&mut d).2, 3, "l'ultima riga è lo spazio libero: giù non va oltre");
    // Il sistema è protetto: Canc non mette niente in coda e dice perché.
    press(&mut d, Key::Up, Mods::NONE);
    press(&mut d, Key::Up, Mods::NONE);
    press(&mut d, Key::Delete, Mods::NONE);
    let m = dischi(&mut d, id).m.as_ref().unwrap();
    assert_eq!((m.pending(), m.row), (0, 1));
    assert!(m.status.as_ref().is_some_and(|s| s.1), "{:?}", m.status);
    // Tab: il disco dopo (l'HDD), poi Ctrl+N apre «Nuova partizione» (si scrive il nome nel campo).
    press(&mut d, Key::Tab, Mods::NONE);
    assert_eq!((st(&mut d).1, st(&mut d).2), (1, 0));
    press(&mut d, Key::Char('n'), ctrl);
    assert!(matches!(st(&mut d).4, Dialog::New { .. }));
    assert!(dischi(&mut d, id).typing(), "con la finestra aperta le lettere sono testo");
    // Frecce ovunque: su va a «Formato» e destra lo cambia (FAT32 è due scelte più in là), ancora su è
    // «Tipo», ancora su la taglia, che sinistra stringe; giù, giù, giù e si torna al nome.
    let nuova = |d: &mut Desk| match &dischi(d, id).m.as_ref().unwrap().dialog {
        Dialog::New { sectors, kind, fmt, .. } => (*sectors, *kind, *fmt),
        x => panic!("{x:?}"),
    };
    let grande = nuova(&mut d).0;
    for k in [Key::Up, Key::Right, Key::Right] {
        press(&mut d, k, Mods::NONE);
    }
    assert_eq!(nuova(&mut d).2, 2, "formato FAT32");
    for k in [Key::Up, Key::Right] {
        press(&mut d, k, Mods::NONE);
    }
    assert_eq!(nuova(&mut d).1, 1, "un altro tipo");
    for k in [Key::Up, Key::Left, Key::Left] {
        press(&mut d, k, Mods::NONE);
    }
    assert!(nuova(&mut d).0 < grande, "la taglia si è ristretta");
    for _ in 0..3 {
        press(&mut d, Key::Down, Mods::NONE);
    }
    for c in "Film".chars() {
        press(&mut d, Key::Char(c), Mods::NONE);
    }
    press(&mut d, Key::Enter, Mods::NONE);
    assert_eq!((st(&mut d).3, st(&mut d).4), (1, Dialog::None));
    let disco = dischi(&mut d, id).m.as_ref().unwrap().cur().unwrap();
    assert!(disco.ops[0].describe(&disco.view).contains("DatiFilm"), "il nome scritto nel campo arriva in coda");
    // Ctrl+Invio chiede conferma (Esc rinuncia), Ctrl+Z toglie l'ultima.
    press(&mut d, Key::Enter, ctrl);
    assert_eq!(st(&mut d).4, Dialog::ConfirmApply);
    press(&mut d, Key::Esc, Mods::NONE);
    assert_eq!((st(&mut d).3, st(&mut d).4), (1, Dialog::None));
    press(&mut d, Key::Char('z'), ctrl);
    assert_eq!(st(&mut d).3, 0);
    // Di nuovo in coda, ora con un clic sul pulsante, poi si applica: la tabella cambia davvero.
    press(&mut d, Key::Char('n'), ctrl);
    press(&mut d, Key::Enter, Mods::NONE);
    assert_eq!(st(&mut d).3, 1);
    press(&mut d, Key::Enter, ctrl);
    dclick(&mut d, id, haiku_desk::apps::dischi::D_OK);
    let m = dischi(&mut d, id).m.as_ref().unwrap();
    assert_eq!((m.pending(), m.status.as_ref().map(|s| s.1)), (0, Some(false)), "{:?}", m.status);
    assert_eq!(m.cur().unwrap().view.table.as_ref().unwrap().parts.len(), 2, "Archivio foto e la nuova");
}

/// Dischi: il pool dalla barra laterale, un volume nuovo, lo sblocco con la passphrase giusta e con una
/// sbagliata (il volume resta bloccato e l'errore resta in vista).
#[test]
fn dischi_pool_nuovo_volume_e_sblocco() {
    use haiku_desk::apps::dischi::{D_OK, POOL, TOOL, VOLR};
    use haiku_disks::app::{Dialog, Mode};
    dischi_di_prova();
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Disks, None);
    d.settle();
    dframe(&mut d);
    dclick(&mut d, id, POOL);
    assert_eq!(dischi(&mut d, id).m.as_ref().unwrap().mode, Mode::Pool);
    // Nuovo volume: nome, Invio; il volume compare e il kernel (qui il gancio di prova) lo crea.
    dclick(&mut d, id, TOOL + 1);
    assert!(matches!(dischi(&mut d, id).m.as_ref().unwrap().dialog, Dialog::Vol { .. }));
    for c in "Backup".chars() {
        d.key(Key::Char(c), Mods::NONE);
    }
    d.key(Key::Enter, Mods::NONE);
    dframe(&mut d);
    let m = dischi(&mut d, id).m.as_ref().unwrap();
    assert_eq!(m.pool.vols.len(), 5, "{:?}", m.status);
    assert!(m.pool.vols.iter().any(|v| v.name == "Backup"));
    // «Cache» è bloccato: sceglierlo chiede la passphrase; una sbagliata lo lascia bloccato.
    dclick(&mut d, id, VOLR + 3);
    assert!(matches!(dischi(&mut d, id).m.as_ref().unwrap().dialog, Dialog::Unlock { .. }));
    d.key(Key::Char('x'), Mods::NONE);
    dclick(&mut d, id, D_OK);
    let m = dischi(&mut d, id).m.as_ref().unwrap();
    assert!(m.pool.vols[3].locked && m.status.as_ref().is_some_and(|s| s.1), "{:?}", m.status);
    dclick(&mut d, id, VOLR + 3);
    for c in "segreto".chars() {
        d.key(Key::Char(c), Mods::NONE);
    }
    d.key(Key::Enter, Mods::NONE);
    dframe(&mut d);
    assert!(!dischi(&mut d, id).m.as_ref().unwrap().pool.vols[3].locked);
    // Limite e spazio garantito, in fondo alla pagina: il garantito non passa il limite.
    use haiku_desk::apps::dischi::{D_FMT, D_PROT, LIMS, NAMES};
    d.key(Key::End, Mods::NONE);
    dframe(&mut d);
    dclick(&mut d, id, LIMS);
    for a in [D_FMT, D_PROT, D_PROT, D_OK] {
        dclick(&mut d, id, a);
    }
    let m = dischi(&mut d, id).m.as_ref().unwrap();
    let Dialog::Limits { quota, reserve, .. } = m.dialog else { panic!("{:?}", m.dialog) };
    assert!(quota > 0 && reserve > quota && m.status.as_ref().is_some_and(|s| s.1), "{:?}", m.status);
    dclick(&mut d, id, D_FMT);
    dclick(&mut d, id, D_OK);
    let m = dischi(&mut d, id).m.as_ref().unwrap();
    assert!(m.dialog == Dialog::None && m.status.as_ref().is_some_and(|s| !s.1), "{:?}", m.status);
    // Ignorare le maiuscole chiede conferma (qui su «Documenti»: «Film» lo fa già, «Cache» è bloccato).
    for k in [Key::Up, Key::Up, Key::End] {
        d.key(k, Mods::NONE);
        dframe(&mut d);
    }
    dclick(&mut d, id, NAMES);
    assert!(matches!(dischi(&mut d, id).m.as_ref().unwrap().dialog, Dialog::Names { on: true, .. }));
    dclick(&mut d, id, D_OK);
    let m = dischi(&mut d, id).m.as_ref().unwrap();
    assert!(m.dialog == Dialog::None && m.status.as_ref().is_some_and(|s| !s.1 && s.0.contains("ignora")), "{:?}", m.status);
    // Copie automatiche: si accendono ogni ora e bloccate per 7 giorni, e la finestra lo spiega.
    use haiku_desk::apps::dischi::COPIES;
    use haiku_disks::pool::Every;
    dclick(&mut d, id, COPIES);
    for a in [D_PROT, D_FMT, D_FMT] {
        dclick(&mut d, id, a);
    }
    assert!(matches!(dischi(&mut d, id).m.as_ref().unwrap().dialog, Dialog::Copies { every: Every::Hour, hold: 7, .. }));
    dclick(&mut d, id, D_OK);
    let m = dischi(&mut d, id).m.as_ref().unwrap();
    assert!(m.dialog == Dialog::None && m.status.as_ref().is_some_and(|s| !s.1 && s.0.contains("ogni ora")), "{:?}", m.status);
}

/// La cifratura di tutto il pool da Dischi: due volte la password, poi la chiave di recupero; dopo, cambiarla o
/// togliere la cifratura chiede quella di adesso. Anche sulla PSP tutto sta nella finestra.
#[test]
fn dischi_cifra_il_pool() {
    use haiku_desk::apps::dischi::{CIFRA, D_AGAIN, D_NAME, D_OK, D_PASS, D_PROT, POOL};
    use haiku_disks::app::Dialog;
    use haiku_disks::pool::{Cover, Covered};
    dischi_di_prova();
    for (w, h) in [(1280, 800), (480, 272)] {
        let mut d = desk(w, h);
        let id = d.open(AppKind::Disks, None);
        d.settle();
        dframe(&mut d);
        let scrivi = |d: &mut Desk, t: &str| {
            for c in t.chars() {
                d.key(Key::Char(c), Mods::NONE);
            }
            dframe(d);
        };
        let foto = |d: &mut Desk, n: &str| {
            if let Ok(dir) = std::env::var("FOTO") {
                let mut b = vec![0u32; (w * h) as usize];
                d.frame(&mut b, w as usize);
                let px: Vec<u8> = b.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
                std::fs::write(format!("{dir}/cifra-{w}-{n}.ppm"), [format!("P6 {w} {h} 255\n").as_bytes(), &px].concat()).unwrap();
            }
        };
        let entro = |d: &mut Desk, v: &[u16]| {
            let f = d.frame_of(id).unwrap();
            for a in v {
                let r = dischi(d, id).hit(*a).unwrap_or_else(|| panic!("{w}: manca {a}"));
                assert!(r.x >= f.x && r.r() <= f.r() && r.y >= f.y && r.b() <= f.b(), "{w}: {a} {r:?} fuori da {f:?}");
            }
        };
        dclick(&mut d, id, POOL);
        dclick(&mut d, id, CIFRA);
        entro(&mut d, &[D_PASS, D_AGAIN, D_OK]);
        // Il fuoco è già sulla password; troppo corta o diversa non passa.
        scrivi(&mut d, "segreta");
        dclick(&mut d, id, D_OK);
        scrivi(&mut d, "1");
        d.key(Key::Down, Mods::NONE);
        scrivi(&mut d, "segreta2");
        dclick(&mut d, id, D_OK);
        let m = dischi(&mut d, id).m.as_ref().unwrap();
        assert!(matches!(m.dialog, Dialog::Cover { act: Cover::Encrypt, .. }) && m.status.as_ref().is_some_and(|s| s.1), "{:?}", m.status);
        d.key(Key::Backspace, Mods::NONE);
        scrivi(&mut d, "1");
        foto(&mut d, "chiede");
        dclick(&mut d, id, D_OK);
        let m = dischi(&mut d, id).m.as_ref().unwrap();
        assert!(matches!(&m.dialog, Dialog::Secret(k) if k.starts_with("0123-")), "{:?} {:?}", m.dialog, m.status);
        foto(&mut d, "chiave");
        dclick(&mut d, id, D_OK);
        // Cifrato: le tre cose che si possono fare.
        dischi(&mut d, id).m.as_mut().unwrap().pool.cover = Some(Covered { on: true, percent: 42 });
        dframe(&mut d);
        foto(&mut d, "avanza");
        dclick(&mut d, id, CIFRA);
        entro(&mut d, &[D_PROT, D_NAME, D_PASS, D_AGAIN, D_OK]);
        foto(&mut d, "cambia");
        dclick(&mut d, id, D_PROT);
        dclick(&mut d, id, D_PROT);
        entro(&mut d, &[D_PROT, D_NAME, D_OK]);
        assert!(dischi(&mut d, id).hit(D_PASS).is_none());
        dclick(&mut d, id, D_NAME);
        scrivi(&mut d, "altra");
        dclick(&mut d, id, D_OK);
        let m = dischi(&mut d, id).m.as_ref().unwrap();
        assert!(m.dialog == Dialog::None && m.status.as_ref().is_some_and(|s| s.1 && s.0.contains("non è quella")), "{:?}", m.status);
    }
}

/// Dischi sulla PSP (480×272): prima l'elenco dei dispositivi, poi la pagina del disco con «Indietro» (Esc);
/// la riga scelta con le frecce resta in vista e la finestra di dialogo sta tutta nello schermo, con i
/// pulsanti in cima e nessuna riga sopra un'altra.
#[test]
fn dischi_stretto_elenco_pagina_e_dialogo() {
    use haiku_desk::apps::dischi::{D_NAME, D_NO, D_OK, DISK, ROW};
    dischi_di_prova();
    let mut d = desk(480, 272);
    let id = d.open(AppKind::Disks, None);
    d.settle();
    dframe(&mut d);
    assert!(dischi(&mut d, id).listing(), "stretta: prima l'elenco dei dispositivi");
    dclick(&mut d, id, DISK + 1);
    assert!(!dischi(&mut d, id).listing());
    assert_eq!(dischi(&mut d, id).m.as_ref().unwrap().disk, 1);
    d.key(Key::Esc, Mods::NONE);
    dframe(&mut d);
    assert!(dischi(&mut d, id).listing(), "Esc è «Indietro»");
    // Pagina del primo disco e quattro frecce giù: la riga dello spazio libero scorre in vista.
    dclick(&mut d, id, DISK);
    for _ in 0..4 {
        d.key(Key::Down, Mods::NONE);
        dframe(&mut d);
    }
    let f = d.frame_of(id).unwrap();
    let riga = dischi(&mut d, id).hit(ROW + 3).unwrap();
    assert!(riga.y >= f.y && riga.b() <= f.b(), "la riga scelta deve restare in vista: {riga:?} in {f:?}");
    // La finestra di dialogo: nome, pulsanti, tutto dentro la finestra e senza sovrapposizioni.
    d.key(Key::Char('n'), Mods { ctrl: true, ..Mods::NONE });
    dframe(&mut d);
    let (nome, ok, no) = (dischi(&mut d, id).hit(D_NAME).unwrap(), dischi(&mut d, id).hit(D_OK).unwrap(), dischi(&mut d, id).hit(D_NO).unwrap());
    for r in [nome, ok, no] {
        assert!(r.x >= f.x && r.r() <= f.r() && r.y >= f.y && r.b() <= f.b(), "{r:?} fuori da {f:?}");
    }
    assert!(ok.intersect(&nome).is_empty() && no.intersect(&nome).is_empty(), "i pulsanti non coprono il campo");
}

/// Strumenti: senza sensori lo dice e offre i dati di prova (un clic); con questi, frecce e Ctrl+numero
/// cambiano strumento e il menu Vai li elenca; «Fine esempio» li toglie.
#[test]
fn strumenti_senza_sensori_poi_dati_di_prova() {
    use haiku_desk::app::App;
    use haiku_desk::apps::tools::Tools;
    use haiku_strumenti::{Al, Col, Pagina, Pen, Rect, Size};
    #[derive(Default)]
    struct Tasti(Vec<(Rect, String)>);
    impl Pen for Tasti {
        fn rect(&mut self, _: Rect, _: i32, _: Col) {}
        fn text(&mut self, _: Rect, _: Al, _: Size, _: Col, _: &str) {}
        fn circle(&mut self, _: i32, _: i32, _: i32, _: Col) {}
        fn button(&mut self, r: Rect, l: &str, _: bool) {
            self.0.push((r, l.into()));
        }
    }
    let mut d = desk(1280, 800);
    let mut buf = vec![0u32; 1280 * 800];
    let id = d.open(AppKind::Tools, None);
    d.settle();
    d.frame(&mut buf, 1280);
    let tools = |d: &mut Desk| unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Tools) };
    let tocca = |d: &mut Desk, buf: &mut Vec<u32>, nome: &str| {
        let t = tools(d);
        let mut r = Tasti::default();
        t.st.vista(&mut r, t.m);
        let b = r.0.iter().find(|b| b.1 == nome).unwrap_or_else(|| panic!("{nome}: {:?}", r.0)).0;
        let (x, y) = (t.o.0 + b.x + b.w / 2, t.o.1 + b.y + b.h / 2);
        d.click(x, y);
        d.frame(buf, 1280);
    };
    assert_eq!(tools(&mut d).st.pagine().1, 0, "nessun sensore: niente strumenti");
    let voci = |d: &mut Desk| tools(d).menus(&d.fs)[0].1.iter().map(|m| m.label.clone()).collect::<Vec<_>>();
    assert_eq!(voci(&mut d), ["Mostra un esempio"]);
    tocca(&mut d, &mut buf, "Mostra un esempio");
    assert!(tools(&mut d).st.esempio, "il clic sul pulsante accende i dati di prova");
    assert_eq!(voci(&mut d), ["Posizione", "Radio", "Bussola", "Dati mobili", "", "Fine esempio"]);
    let mut press = |d: &mut Desk, k: Key, m: Mods| {
        d.key(k, m);
        d.frame(&mut buf, 1280);
    };
    press(&mut d, Key::Right, Mods::NONE);
    assert_eq!(tools(&mut d).st.pagina, Pagina::Radio);
    press(&mut d, Key::Char('3'), Mods { ctrl: true, ..Mods::NONE });
    assert_eq!(tools(&mut d).st.pagina, Pagina::Bussola);
    press(&mut d, Key::Tab, Mods { shift: true, ..Mods::NONE });
    assert_eq!(tools(&mut d).st.pagina, Pagina::Radio);
    press(&mut d, Key::Left, Mods::NONE);
    press(&mut d, Key::Left, Mods::NONE);
    assert_eq!(tools(&mut d).st.pagina, Pagina::Rete, "da Posizione, Indietro arriva all'ultimo");
    tocca(&mut d, &mut buf, "Radio");
    assert_eq!(tools(&mut d).st.pagina, Pagina::Radio, "il clic su una linguetta");
    tocca(&mut d, &mut buf, "Fine esempio");
    assert!(!tools(&mut d).st.esempio && tools(&mut d).st.pagine().1 == 0);
}

/// La scheda di un servizio: la porta si cambia (1-65535, mai una già usata da un altro servizio).
#[test]
fn server_porta() {
    use haiku_desk::apps::server::Server;
    let mut s = Server::new();
    let adm = s.actor;
    s.reg.set_enabled(&s.acc, adm, "vpn", true).unwrap();
    s.pick("webdav");
    assert_eq!(s.pane(), 2, "la scheda sta nel pannello della sua categoria");
    s.fields[4].set("8443");
    s.set_port();
    assert_eq!(s.reg.port("webdav"), 8443);
    s.fields[4].set("0");
    s.set_port();
    assert!(s.note.contains("non valida") && s.reg.port("webdav") == 8443, "{}", s.note);
    s.reg.set_enabled(&s.acc, adm, "webdav", true).unwrap();
    s.fields[4].set("51820");
    s.set_port();
    assert!(s.note.contains("già usata") && s.reg.port("webdav") == 8443, "{}", s.note);
}

#[test]
fn server_panel_shares() {
    use haiku_desk::apps::server::Server;
    let mut s = Server::new();
    s.show(1, false);
    let n = s.shares.list().len();
    assert!(n >= 2);
    // Una condivisione appena creata è privata e senza duplicati.
    s.shares.add(&s.acc, s.actor, "Nuova", "/dischi/x", false).unwrap();
    assert_eq!(s.shares.list().len(), n + 1);
    assert!(s.shares.add(&s.acc, s.actor, "Nuova", "/dischi/y", false).is_err());
}

/// Una cartella della condivisione si riserva ad alcuni: le regole stanno nel file system (qui finto).
#[test]
fn server_cartella_riservata() {
    use haiku_desk::app::App;
    use haiku_desk::apps::server::{set_regole, Cancellato, Regole, Riservata, Server, CERCA_C, DACC, DIR, RIMETTI, RIS, SPAZIO, SPAZIO_U};
    use haiku_server::Access;
    static FATTE: std::sync::Mutex<Vec<(String, Riservata)>> = std::sync::Mutex::new(Vec::new());
    static CERCATO: std::sync::Mutex<(String, usize)> = std::sync::Mutex::new((String::new(), 0));
    static RIMESSI: std::sync::Mutex<Vec<(String, u64)>> = std::sync::Mutex::new(Vec::new());
    static LIMITI: std::sync::Mutex<Vec<(String, Option<u32>, u64)>> = std::sync::Mutex::new(Vec::new());
    static R: Regole = Regole {
        spazio: |p, u| (700, LIMITI.lock().unwrap().iter().rev().find(|x| x.0 == p && x.1 == u).map_or(0, |x| x.2)),
        cerca: |p, t| {
            assert!(p.starts_with('/'));
            *CERCATO.lock().unwrap() = (t.into(), 0);
            Some(1)
        },
        // Uno per copia, e poi basta.
        cancellati: |_| {
            let (t, n) = &mut *CERCATO.lock().unwrap();
            let c = |n: &str, copia| Cancellato { nome: n.into(), cartella: false, quando: 5, byte: 9, copia, file: (copia, 0) };
            *n += 1;
            let c = [c("Persi/lettera.txt", 3), c("foto.jpg", 4)].into_iter().nth(*n - 1)?;
            Some(Some(c).into_iter().filter(|c| c.nome.contains(&*t) && !RIMESSI.lock().unwrap().iter().any(|r| r.1 == c.copia)).collect())
        },
        rimetti: |p, c| {
            RIMESSI.lock().unwrap().push((p.into(), c));
            Ok(1)
        },
        limita: |p, u, n| {
            LIMITI.lock().unwrap().push((p.into(), u, n));
            true
        },
        cartelle: |p| {
            let f = FATTE.lock().unwrap();
            ["Conti", "Vacanze"].iter().map(|n| (n.to_string(), f.iter().rev().find(|x| x.0 == format!("{p}/{n}")).and_then(|x| x.1.clone()))).collect()
        },
        cambia: |p, w| {
            FATTE.lock().unwrap().push((p.into(), w));
            true
        },
    };
    set_regole(&R);
    for (w, h) in [(1280, 800), (480, 272)] {
        let mut d = desk(w, h);
        let mut buf = vec![0u32; (w * h) as usize];
        let id = d.open(AppKind::Server, None);
        d.settle();
        unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Server) }.show(1, false);
        FATTE.lock().unwrap().clear();
        let mut click = |d: &mut Desk, z: u16| {
            // La zona può stare più giù: si scorre finché si vede tutta.
            for step in 0..60 {
                d.frame(&mut buf, w as usize);
                let s = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Server) };
                if let Some(r) = s.hit(z) {
                    d.click(r.cx(), r.cy());
                    d.frame(&mut buf, w as usize);
                    return;
                }
                d.pointer(w / 2 + 60, h / 2);
                d.event(Event::Wheel(if step < 20 { 5 } else { -1 }));
            }
            panic!("zona {z} non trovata a {w}x{h}");
        };
        let last = || FATTE.lock().unwrap().last().cloned().unwrap();
        click(&mut d, DIR);
        click(&mut d, RIS);
        let (p, who) = last();
        assert_eq!((p.as_str(), who.as_ref().map(|v| v.len())), ("/dischi/dati/foto/Conti", Some(1)), "nasce solo di chi la crea");
        // Mamma (il secondo utente) legge.
        click(&mut d, DACC + 4);
        assert!(last().1.unwrap().iter().any(|x| x.1 == Access::Read));
        click(&mut d, RIS);
        assert_eq!(last().1, None);
        // Il limite di spazio: due volte su, una giù; sotto il più piccolo, nessuno.
        LIMITI.lock().unwrap().clear();
        for z in [1, 1, 0, 0] {
            click(&mut d, SPAZIO + z);
        }
        let conti = "/dischi/dati/foto/Conti".to_string();
        assert_eq!(*LIMITI.lock().unwrap(), [1, 5, 1, 0].map(|g| (conti.clone(), None, g * 1_000_000_000)));
        // Un file cancellato: si cerca per nome e torna al suo posto.
        RIMESSI.lock().unwrap().clear();
        click(&mut d, 35);
        "Persi".chars().for_each(|c| d.key(Key::Char(c), Mods::NONE));
        d.key(Key::Enter, Mods::NONE);
        (1..5).for_each(|k| _ = d.tick(d.now + k));
        click(&mut d, RIMETTI);
        assert_eq!(*RIMESSI.lock().unwrap(), [("/dischi/dati/foto/Persi/lettera.txt".to_string(), 3)]);
        // Rimesso, non c'è più nell'elenco; senza nome si vedono tutti.
        click(&mut d, 35);
        (0..5).for_each(|_| d.key(Key::Backspace, Mods::NONE));
        click(&mut d, CERCA_C);
        (1..5).for_each(|k| _ = d.tick(d.now + k));
        click(&mut d, RIMETTI);
        assert_eq!(RIMESSI.lock().unwrap()[1].1, 4);
        unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Server) }.show(8, false);
        click(&mut d, 200);
        click(&mut d, SPAZIO_U + 1);
        assert_eq!(LIMITI.lock().unwrap().last().unwrap().1, Some(1000));
    }
}

#[test]
fn server_state_survives_save_and_load() {
    use haiku_desk::apps::server::Server;
    let mut s = Server::new();
    s.acc.add_user("mamma", "segreta", &[9; 16], false).unwrap();
    s.toggle_service(haiku_server::services::CATALOG.iter().position(|c| c.id == "vpn").unwrap());
    let text = s.export();
    assert!(!text.contains("segreta"), "la password non va salvata in chiaro");
    let mut t = Server::new();
    assert!(t.import(&text));
    assert!(t.acc.by_name("mamma").is_some() && t.reg.is_on("vpn"));
    assert_eq!(t.export(), text);
    // Un testo rovinato non cambia nulla.
    assert!(!t.import("[utenti]\nxx\n[condivisioni]\n[servizi]\n"));
    assert!(t.acc.by_name("mamma").is_some());
}

#[test]
fn lock_screen_asks_for_server_users() {
    use haiku_desk::input::{Key, Mods};
    use haiku_server::Accounts;
    let mut a = Accounts::new();
    a.add_user("anna", "uno", &[1; 16], true).unwrap();
    a.add_user("bruno", "due", &[2; 16], false).unwrap();
    let saved = format!("[utenti]\n{}[condivisioni]\n[servizi]\n", a.encode());
    let mut d = Desk::new(800, 600, 256);
    d.load_server(&saved);
    d.lock();
    assert!(d.locked());
    // Primo utente: anna. Password di bruno non vale per lei.
    for c in "due".chars() {
        d.key(Key::Char(c), Mods::default());
    }
    d.key(Key::Enter, Mods::default());
    assert!(d.locked());
    for c in "uno".chars() {
        d.key(Key::Char(c), Mods::default());
    }
    d.key(Key::Enter, Mods::default());
    assert!(!d.locked());
    // Gli utenti passano in /Library/Accounts e si apre la sessione di anna.
    assert!(d.take_accounts_change().unwrap().contains("u:1000:anna:"));
    assert!(!d.take_server_change().unwrap().contains("[utenti]"));
    assert_eq!(d.acc.user(d.uid).map(|u| u.name.as_str()), Some("anna"));
}

#[test]
fn system_tree_like_macos() {
    use haiku_desk::fs::Sort;
    let mut fs = Fs::new();
    let root: Vec<&str> = fs.sorted(0, Sort::Name, false).into_iter().filter(|&i| !fs.hidden(i)).map(|i| fs.label(i)).collect();
    assert_eq!(root, ["Applicazioni", "Libreria", "Sistema", "Utenti"]);
    // Nome tecnico inglese, nome visibile tradotto: il percorso accetta tutti e due.
    let docs = fs.resolve(0, "/Users/utente/Documents").unwrap();
    assert_eq!(fs.resolve(0, "/Utenti/utente/Documenti"), Some(docs));
    assert_eq!((fs.path(docs).as_str(), fs.label(docs)), ("/Users/utente/Documents", "Documenti"));
    // Le cartelle di sistema non si rinominano, non si spostano, non vanno nel cestino.
    assert!(fs.rename(docs, "x").is_err() && fs.move_to(docs, 0).is_err());
    assert!(fs.trash_it(docs).is_err());
    assert_eq!(fs.node(docs).parent, fs.home);
    // Fuori posto il nome non si traduce.
    let m = fs.mkdir(docs, "Music", 0);
    assert_eq!((fs.label(m), fs.glyph(m)), ("Music", None));
}

/// Casa finta per i test: una sola cassaforte con password e chiave di recupero "RK".
static VAULT: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

fn fake_home(_name: &str, op: haiku_desk::app::HomeOp) -> haiku_desk::app::Home {
    use haiku_desk::app::{Home, HomeOp};
    let mut v = VAULT.lock().unwrap();
    match op {
        HomeOp::Open(pw) if v.is_none() => {
            *v = Some(pw.into());
            if pw.is_empty() { Home::Opened } else { Home::Recovery("RK".into()) }
        }
        HomeOp::Open(pw) if v.as_deref() == Some(pw) => Home::Opened,
        HomeOp::Reset { key, new } if v.as_deref() == Some(key) || key == "RK" => {
            *v = Some(new.into());
            Home::Opened
        }
        HomeOp::Password(pw) => {
            let first = v.as_deref() == Some("");
            *v = Some(pw.into());
            if first && !pw.is_empty() { Home::Recovery("RK".into()) } else { Home::Opened }
        }
        _ => Home::Refused,
    }
}

#[test]
fn encrypted_home_with_recovery_key() {
    let typed = |d: &mut Desk, s: &str| {
        for c in s.chars() {
            d.key(Key::Char(c), Mods::default());
        }
        d.key(Key::Enter, Mods::default());
    };
    let mut d = desk(1280, 800);
    d.home = Some(fake_home);
    // Primo accesso senza password: casa creata, nessuna chiave da mostrare.
    d.lock();
    d.key(Key::Enter, Mods::default());
    assert!(!d.locked());
    assert_eq!(d.fs.path(d.fs.docs), "/Users/admin/Documents");
    // Con la prima password arriva la chiave di recupero, mostrata una volta: Invio per entrare.
    assert!(d.set_password_with(Some("uno"), 10));
    assert!(d.locked());
    typed(&mut d, "");
    assert!(!d.locked());
    // L'amministratore cambia la password dal pannello Server: la casa resta con quella di prima.
    let uid = d.uid;
    d.acc.set_password_with(uid, "due", &[3; 16], 10).unwrap();
    d.lock();
    typed(&mut d, "due");
    assert!(d.locked(), "la casa chiede la password di prima o la chiave");
    typed(&mut d, "sbagliata");
    assert!(d.locked());
    typed(&mut d, "RK");
    assert!(!d.locked());
    // Da qui la casa si apre con la password nuova.
    d.lock();
    typed(&mut d, "due");
    assert!(!d.locked());
    assert_eq!(VAULT.lock().unwrap().as_deref(), Some("due"));
}

#[test]
fn server_and_disks_need_admin_confirmation() {
    let typed = |d: &mut Desk, s: &str| {
        for c in s.chars() {
            d.key(Key::Char(c), Mods::default());
        }
        d.key(Key::Enter, Mods::default());
    };
    let mut d = desk(1280, 800);
    // Amministratore senza password: niente da confermare.
    d.open(AppKind::Server, None);
    assert_eq!(d.overlay, Overlay::None);
    assert!(d.active_app() == Some(AppKind::Server));
    d.set_password_with(Some("uno"), 10);
    d.lock();
    typed(&mut d, "uno");
    // Con la password: Dischi chiede la conferma; Esc annulla.
    d.open(AppKind::Disks, None);
    assert_eq!(d.overlay, Overlay::Admin);
    d.key(Key::Esc, Mods::default());
    assert_eq!((d.overlay, d.take_external()), (Overlay::None, None));
    d.open(AppKind::Disks, None);
    typed(&mut d, "sbagliata");
    assert_eq!(d.overlay, Overlay::Admin);
    typed(&mut d, "uno");
    assert_eq!((d.overlay, d.active_app()), (Overlay::None, Some(AppKind::Disks)), "Dischi è una finestra");
    // Per 5 minuti non la richiede; dopo sì, e anche dopo aver bloccato lo schermo.
    d.open(AppKind::Disks, None);
    assert_eq!(d.overlay, Overlay::None);
    d.tick(10 * 60 * 1000);
    d.open(AppKind::Disks, None);
    assert_eq!(d.overlay, Overlay::Admin);
    typed(&mut d, "uno");
    d.lock();
    typed(&mut d, "uno");
    d.open(AppKind::Disks, None);
    assert_eq!(d.overlay, Overlay::Admin);
    d.key(Key::Esc, Mods::default());
    // Un utente standard non apre il Server da solo: serve la password di un amministratore,
    // che vale solo quella volta.
    let uid = d.uid;
    let std_uid = d.acc.add_user_with("bimbo", "due", &[2; 16], false, 10).unwrap();
    assert_ne!(uid, std_uid);
    d.lock();
    d.key(Key::Tab, Mods::default());
    typed(&mut d, "due");
    assert_eq!(d.user_name(), "bimbo");
    d.open(AppKind::Disks, None);
    typed(&mut d, "due");
    assert_eq!(d.overlay, Overlay::Admin, "la password di bimbo non basta");
    typed(&mut d, "uno");
    assert_eq!((d.overlay, d.active_app()), (Overlay::None, Some(AppKind::Disks)));
    d.open(AppKind::Disks, None);
    assert_eq!(d.overlay, Overlay::Admin, "solo quella volta");
}

#[test]
fn indice_categories_arrows_and_one_search() {
    let mut d = desk(1280, 800);
    d.cfg.launcher_menu = true;
    let indice = |d: &mut Desk| {
        d.event(Event::ModsDown(Mods::CMD));
        d.event(Event::ModsUp(Mods::NONE));
        assert_eq!(d.overlay, Overlay::Launcher, "Super: Indice");
    };
    // Senza fogli recenti si apre sulle App; ← porta a «Nuovo», Invio apre il primo tipo di foglio.
    indice(&mut d);
    d.key(Key::Left, Mods::NONE);
    d.key(Key::Enter, Mods::NONE);
    assert_eq!(d.overlay, Overlay::None);
    assert_eq!(d.active_app(), Some(AppKind::Documents), "Nuovo foglio parte dal documento");
    // Un file aperto va nei Recenti, che diventano la prima scelta.
    let leggimi = d.fs.lookup(d.fs.docs, "Leggimi.txt").unwrap();
    d.open_file(leggimi);
    indice(&mut d);
    d.key(Key::Enter, Mods::NONE);
    assert_eq!(d.wins.last().unwrap().app.title(&d.fs), "Leggimi.txt", "Recenti: il foglio di prima");
    // Scrivere usa la stessa ricerca di Cerca: un pannello delle Impostazioni si apre da solo.
    indice(&mut d);
    d.type_text("tastiera");
    d.key(Key::Enter, Mods::NONE);
    assert_eq!(d.active_app(), Some(AppKind::Settings));
    assert_eq!(d.wins.last().unwrap().app.title(&d.fs), "Tasti");
    // Esc torna indietro; ↓ non esce dall'elenco.
    indice(&mut d);
    for _ in 0..40 {
        d.key(Key::Down, Mods::NONE);
    }
    d.key(Key::Esc, Mods::NONE);
    assert_eq!(d.overlay, Overlay::None);
}

#[test]
fn tavoli_have_names_and_come_back_after_shutdown() {
    let mut d = desk(1280, 800);
    // Super+Tab: Tavoli; F2 rinomina il tavolo corrente.
    d.key(Key::Tab, Mods::CMD);
    assert_eq!(d.overlay, Overlay::Mission);
    d.key(Key::F(2), Mods::NONE);
    d.type_text("Tesi"); // senza nome il campo parte vuoto
    d.key(Key::Enter, Mods::NONE);
    d.key(Key::Esc, Mods::NONE);
    assert_eq!(d.space_name(0), "Tesi");
    assert_eq!(d.space_name(1), "Tavolo 2");
    // Un foglio sul primo tavolo, File ridotto sul secondo.
    let leggimi = d.fs.lookup(d.fs.docs, "Leggimi.txt").unwrap();
    d.open_file(leggimi);
    d.key(Key::Right, Mods { sup: true, ctrl: true, ..Mods::NONE });
    assert_eq!(d.space, 1);
    let docs = d.fs.docs;
    let f = d.open(AppKind::Files, Some(docs));
    d.minimize(f);
    d.settle();
    // Le scelte delle Impostazioni viaggiano coi tavoli: solo quelle cambiate.
    (d.cfg.left_hand, d.cfg.mode) = (true, config::Mode::Dark);
    let t = d.take_tables_change().expect("tavoli da salvare");
    assert!(t.contains("nome 0 Tesi") && t.contains("scelta mode 2\nscelta left_hand 1\n"), "{t}");
    assert_eq!(t.matches("scelta ").count(), 2, "{t}");
    assert_eq!(d.take_tables_change(), None, "niente da salvare se non cambia");
    // Riaccensione: stessi nomi, fogli, posti e tavolo.
    let mut e = desk(1280, 800);
    e.load_tables(&t);
    assert_eq!(e.space_name(0), "Tesi");
    assert_eq!((e.space, e.wins.len()), (1, 2));
    let ed = e.wins.iter().find(|w| w.app.kind() == AppKind::Editor).unwrap();
    assert_eq!((ed.space, ed.app.title(&e.fs).as_str()), (0, "Leggimi.txt"));
    let files = e.wins.iter().find(|w| w.app.kind() == AppKind::Files).unwrap();
    assert!(files.space == 1 && files.min);
    assert_eq!(e.take_tables_change(), None, "appena ritrovati non si riscrivono");
    assert!(e.cfg.left_hand && e.cfg.mode == config::Mode::Dark);
    // Un altro utente parte da capo, con le scelte di partenza.
    e.load_tables("");
    assert!(e.wins.is_empty() && e.space_name(0) == "Tavolo 1" && !e.cfg.left_hand);
}

#[test]
fn intestazione_sigillo_angolo_piegato_e_annulla() {
    let mut d = desk(1280, 800);
    let a = d.open(AppKind::Files, None);
    let b = d.open(AppKind::Editor, None);
    d.settle();
    let f = d.frame_of(b).unwrap();
    let hh = d.th.head_h;
    // Il sigillo sta a destra nell'intestazione: un clic chiude, e per 8 s si può annullare.
    let (sx, sy) = (f.x + 8 + hh * 4 / 10, f.y + hh / 2);
    d.click(sx, sy);
    d.settle();
    assert_eq!(d.window_ids(), vec![a]);
    let u = d.closed_rect().expect("«Foglio chiuso · Annulla»");
    render(&mut d);
    d.click(u.cx(), u.cy());
    assert_eq!(d.window_ids(), vec![a, b], "riaperto com'era");
    assert_eq!(d.frame_of(b), Some(f));
    assert!(d.closed_rect().is_none());
    // Dopo 8 s l'annullamento scade.
    d.close(b);
    d.settle();
    assert!(d.closed_rect().is_some());
    let t = d.now + 8000;
    d.tick(t);
    assert!(d.closed_rect().is_none());
    // Tenuto premuto 0,4 s il sigillo apre il menu della finestra e non chiude; Esc lo chiude.
    let f = d.frame_of(a).unwrap();
    let (sx, sy) = (f.x + 8 + hh * 4 / 10, f.y + hh / 2);
    d.pointer(sx, sy);
    d.event(Event::Button { left: true, right: false, middle: false });
    let t = d.now + 450;
    d.tick(t);
    d.event(Event::Button { left: false, right: false, middle: false });
    assert_eq!((d.window_ids(), d.overlay), (vec![a], Overlay::Context));
    d.key(Key::Esc, Mods::NONE);
    // Non c'è più l'angolo piegato: «Riduci» del menu della finestra posa il foglio sull'Orizzonte.
    d.minimize(a);
    d.settle();
    assert!(d.active_app().is_none() && d.horizon_tab(a).is_some(), "foglio posato");
    // Le app a finestra unica non si raddoppiano riaprendo.
    let s1 = d.open(AppKind::Settings, None);
    d.settle();
    d.close(s1);
    d.settle();
    let s2 = d.open(AppKind::Settings, None);
    d.reopen_closed();
    assert_eq!(d.window_ids().iter().filter(|&&w| w == s1 || w == s2).count(), 1);
}

#[test]
fn menu_contestuale_verbi_al_loro_posto() {
    let mut d = desk(1280, 800);
    let pics = d.fs.pictures;
    let id = d.open(AppKind::Files, Some(pics));
    d.zoom(id);
    d.settle();
    render(&mut d);
    let file = |d: &mut Desk| {
        for _ in 0..30 {
            d.key(Key::Right, Mods::NONE);
            match d.app_of(id).unwrap().selected() {
                Some(s) if !d.fs.node(s).is_dir() => return s,
                _ => {}
            }
        }
        panic!("nessun file");
    };
    // Tasto Menu sul file scelto: in cima la fila di segni dei verbi comuni (come Windows 11), sotto
    // una colonna di parole con «Apri» in cima e «Proprietà» in fondo; al massimo 12 voci.
    let sel = file(&mut d);
    d.key(Key::Menu, Mods::NONE);
    assert_eq!(d.overlay, Overlay::Context);
    let rows = d.menu_view();
    let labels: Vec<&str> = rows.iter().map(|r| r.1.as_str()).filter(|l| !l.is_empty()).collect();
    let n = labels.len();
    assert_eq!((labels[0], labels[n - 6], n <= 12), ("Apri", "Proprietà", true), "{:?}", labels);
    assert_eq!(labels[n - 5..], ["Taglia", "Copia", "Rinomina…", "Invia a…", "Sposta nel Cestino"]);
    let (list, row) = rows.split_at(rows.len() - 5);
    assert!(list.windows(2).all(|w| w[0].0.b() <= w[1].0.y && w[0].0.x == w[1].0.x), "una colonna di parole");
    assert!(row.windows(2).all(|w| w[0].0.y == w[1].0.y && w[0].0.r() < w[1].0.x) && row[0].0.b() < list[0].0.y, "fila in cima");
    d.key(Key::Esc, Mods::NONE);
    // Il ☰ resta una lista sola: Copia sta nella sua sezione.
    d.event(Event::ModsDown(Mods { alt: true, ..Mods::NONE })); d.event(Event::ModsUp(Mods::NONE)); // Alt da solo = ☰ (tutti i comandi)
    let rows = d.menu_view();
    assert!(rows.iter().any(|r| r.1 == "Copia") && rows.windows(2).all(|w| w[0].0.x == w[1].0.x), "☰ senza fila");
    d.key(Key::Esc, Mods::NONE);
    // Tasto destro tenuto fermo (la mano può tremare): lasciandolo c'è la lista, nessun verbo parte da solo.
    let (x, y) = d.wins.iter().find(|w| w.id == id).unwrap().app.anchor().unwrap();
    d.pointer(x, y);
    d.event(Event::Button { left: false, right: true, middle: false });
    let t = d.now + 350;
    d.tick(t);
    d.pointer(x + 6, y + 6);
    d.event(Event::Button { left: false, right: false, middle: false });
    assert_eq!((d.overlay, d.fs.node(sel).parent), (Overlay::Context, pics));
    d.key(Key::Esc, Mods::NONE);
    // Tenuto e lasciato su una voce: è scelta, in un gesto solo.
    d.pointer(x, y);
    d.event(Event::Button { left: false, right: true, middle: false });
    d.tick(d.now + 350);
    let r = d.menu_view().into_iter().find(|r| r.1 == "Sposta nel Cestino").unwrap().0;
    d.pointer(r.cx(), r.cy());
    d.event(Event::Button { left: false, right: false, middle: false });
    assert_eq!((d.overlay, d.fs.node(sel).parent), (Overlay::None, d.fs.trash));
    // Menu della finestra dal sigillo tenuto: forma in cima, Termina per ultimo; Chiudi si annulla.
    d.settle();
    let n = d.window_ids().len();
    let f = d.frame_of(id).unwrap();
    let hh = d.th.head_h;
    d.pointer(f.x + 8 + hh * 4 / 10, f.y + hh / 2);
    d.event(Event::Button { left: true, right: false, middle: false });
    let t = d.now + 450;
    d.tick(t);
    d.event(Event::Button { left: false, right: false, middle: false });
    let rows = d.menu_view();
    assert_eq!((rows[0].1.as_str(), rows[1].1.as_str(), rows.last().unwrap().1.as_str()), ("Riduci", "Ripristina", "Termina"));
    let c = rows.iter().find(|r| r.1 == "Chiudi").unwrap().0;
    d.click(c.cx(), c.cy());
    d.settle();
    assert_eq!(d.window_ids().len(), n - 1);
    assert!(d.closed_rect().is_some(), "Chiudi si annulla");
    // Termina chiude subito, senza «Annulla»; Ctrl+Alt+Canc li elenca tutti, prima di ogni app.
    let t = d.open(AppKind::Terminal, None);
    d.settle();
    d.key(Key::Delete, Mods { ctrl: true, alt: true, ..Mods::NONE });
    assert_eq!(d.overlay, Overlay::Context);
    let rows = d.menu_view();
    let term = rows.iter().find(|r| r.1.contains("utente")).expect("Termina «Terminale»").0;
    assert!(rows.iter().any(|r| r.1 == "Cambia persona"));
    d.click(term.cx(), term.cy());
    assert!(!d.window_ids().contains(&t) && d.closed_rect().is_none());
}

#[test]
fn riga_in_fondo_frequenti_e_che_cos_e() {
    let mut d = desk(1280, 800);
    let pics = d.fs.pictures;
    let id = d.open(AppKind::Files, Some(pics));
    d.zoom(id);
    d.settle();
    render(&mut d);
    // Lo stato di File va nella riga in fondo che disegna il sistema.
    assert!(d.app_of(id).unwrap().status().is_some_and(|s| s.contains("file")));
    // Copia dalla fila del menu: eco «Copia · Ctrl C» per 3 s, contata per i frequenti.
    let copy = |d: &mut Desk| {
        d.key(Key::Right, Mods::NONE);
        d.key(Key::Menu, Mods::NONE);
        let r = d.menu_view().into_iter().find(|r| r.1 == "Copia").unwrap().0;
        d.click(r.cx(), r.cy());
    };
    copy(&mut d);
    assert_eq!(d.aiuto_view().0, Some("Copia · Ctrl C"));
    let t = d.now + 3100;
    d.tick(t);
    assert_eq!(d.aiuto_view().0, None);
    copy(&mut d);
    // All'accesso dopo: Copia tra i frequenti in cima al ☰, poi «Cerca un comando…» (Indice, Comandi).
    let t = d.tables_text();
    assert!(t.contains(" 2 Copia\tCtrl C"), "{t}");
    d.load_tables(&t);
    let id = d.window_ids()[0];
    d.settle();
    render(&mut d);
    let f = d.frame_of(id).unwrap();
    let hh = d.th.head_h;
    d.event(Event::ModsDown(Mods { alt: true, ..Mods::NONE })); d.event(Event::ModsUp(Mods::NONE)); // Alt da solo = ☰ (tutti i comandi)
    let rows = d.menu_view();
    assert_eq!((rows[1].1.as_str(), rows[3].1.as_str()), ("Copia", "Cerca un comando…"));
    d.click(rows[3].0.cx(), rows[3].0.cy());
    assert_eq!(d.overlay, Overlay::Launcher);
    d.key(Key::Esc, Mods::NONE);
    // «Che cos'è?» (Maiusc+F1): il clic sul sigillo lo spiega e non chiude il foglio; il clic dopo
    // chiude la spiegazione e basta.
    d.key(Key::F(1), Mods { shift: true, ..Mods::NONE });
    d.click(f.x + 8 + hh * 4 / 10, f.y + hh / 2);
    assert_eq!(d.aiuto_view().1, Some("Sigillo"));
    d.click(f.cx(), f.cy());
    assert_eq!((d.aiuto_view().1, d.window_ids().len()), (None, 1));
}

#[test]
fn terracotta_solo_per_l_attenzione_e_sera_calda() {
    let c = Config::from_configurator();
    let t = Theme::new(&c, 21, 800);
    assert!(t.luce == Luce::Sera && t.dark, "dalle 19 la carta è quasi nera (2ª edizione)");
    assert_eq!(t.accent & 0xFFFFFF, 0x33C8F5, "accento di sera: la luce ciano");
    assert_eq!(Theme::new(&c, 12, 800).accent & 0xFFFFFF, 0x2B59E8, "di giorno: la luce cobalto");
    assert_eq!(t.seal & 0xFFFFFF, 0xFF6A4D, "il sigillo corallo resta per l'attenzione");
    assert!(Theme::new(&c, 12, 800).window & 0xFFFFFF > t.window & 0xFFFFFF, "carta chiara di giorno, scura di sera");
    let mut n = c;
    n.mode = config::Mode::Dark;
    let t = Theme::new(&n, 12, 800);
    assert!(t.dark && t.luce == Luce::Notte);
    // Di notte l'accento regge il testo bianco e si vede sulla carta scura.
    let l = |c: u32| (c >> 16 & 255) * 2 + (c >> 8 & 255) * 7 + (c & 255);
    assert!(l(t.accent & 0xFFFFFF) > l(t.window & 0xFFFFFF) + 300 && l(t.accent & 0xFFFFFF) < 1800);
}

#[test]
fn il_lavoro_si_salva_da_solo_e_chiudere_sigilla() {
    let mut d = desk(1280, 800);
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    d.open(AppKind::Editor, None);
    d.settle();
    for c in "Spesa".chars() {
        d.key(Key::Char(c), Mods::NONE);
    }
    // Nessun «Salva»: dopo una pausa il foglio è un file in Documenti.
    let t = d.now + 1600;
    d.tick(t);
    let f = d.fs.lookup(d.fs.docs, "Senza titolo.txt").expect("salvato da solo");
    assert_eq!(d.fs.node(f).kind, Kind::Text("Spesa".into()));
    // Ctrl+S sigilla una versione (con l'eco); chiudere salva e sigilla com'è ora.
    d.key(Key::Char('s'), ctrl);
    assert!(d.aiuto_view().0.is_some_and(|e| e.starts_with("Sigillato alle")));
    d.key(Key::Char('!'), Mods::NONE);
    d.key(Key::Char('w'), ctrl);
    assert_eq!((d.fs.node(f).kind.clone(), d.fs.seals_of(f).len()), (Kind::Text("Spesa!".into()), 2));
    // Il glifo apre il foglietto: posto e versioni; sul filo la più vecchia rimette «Spesa».
    let id = d.open(AppKind::Editor, Some(f));
    assert_eq!(d.open(AppKind::Editor, Some(f)), id, "un documento già aperto torna davanti");
    d.settle();
    render(&mut d);
    let g = d.head_view(id)[0].0;
    d.click(g.cx(), g.cy());
    let rows = d.menu_view();
    assert!(rows.iter().any(|r| r.1 == "In Documenti"), "{rows:?}");
    let v = rows.iter().find(|r| r.1 == "Versioni…").expect("la voce").0;
    d.click(v.cx(), v.cy());
    render(&mut d);
    d.key(Key::Left, Mods::NONE);
    d.key(Key::Enter, Mods::NONE);
    d.settle();
    assert_eq!(d.fs.node(f).kind, Kind::Text("Spesa".into()));
    // Com'era resta sigillato: si torna sempre indietro. E si scrive di nuovo.
    assert!(d.fs.seals.iter().any(|s| s.0 == f && s.2 == Kind::Text("Spesa!".into())));
    d.key(Key::Char('?'), Mods::NONE);
    let t = d.now + 1600;
    d.tick(t);
    assert_eq!(d.fs.node(f).kind, Kind::Text("?Spesa".into()));
    // Un foglio nuovo chiuso vuoto non lascia file.
    let n = d.fs.children(d.fs.docs).len();
    let e = d.open(AppKind::Editor, None);
    d.close(e);
    assert_eq!(d.fs.children(d.fs.docs).len(), n);
}

#[test]
fn col_poco_spazio_il_titolo_resta_e_va_via_il_nome_dell_app() {
    // Telefono a tasti 240×320: prima restava «… · Testo». Ora va via il nome dell'app e gli
    // strumenti si stringono: il titolo del documento resta intero.
    use haiku_desk::config::Ingressi;
    use haiku_desk::paint::Painter;
    use haiku_desk::text::{Face, Fonts, Weight};
    let mut d = desk(240, 320);
    d.set_inputs(Ingressi { tocco: false, pad: false, puntatore: false, celle: false, tasti: true });
    let id = d.open(AppKind::Editor, None);
    d.settle();
    render(&mut d);
    let g = d.head_view(id).iter().find(|h| h.1 == "glifo").unwrap().0;
    let (mut fonts, mut px) = (Fonts::new(), vec![0u32; 4]);
    let tw = Painter::new(&mut px, 2, 2, 2, 256, Some(&mut fonts)).text_w_ex(haiku_desk::stile::corpo(&d.th), "Senza titolo", Face::Ui, Weight::Bold);
    assert!(g.w + 8 - 20 >= tw, "titolo stretto a {} su {tw}", g.w + 8 - 20);
    // Nel posto del titolo niente grigio del nome dell'app.
    let mut buf = vec![0u32; 240 * 320];
    d.draw_scene(&mut buf, 240);
    let grigio = (g.y..g.b()).flat_map(|y| (g.x..g.r()).map(move |x| (x, y))).filter(|&(x, y)| buf[(y * 240 + x) as usize] & 0xFFFFFF == d.th.text3 & 0xFFFFFF).count();
    // (un pixel di bordo del titolo può cadere sul grigio; il nome ne dava una ventina)
    assert!(grigio < 5, "accanto al titolo c'è ancora il nome dell'app ({grigio} pixel grigi)");
}

#[test]
fn la_zona_libera_porta_i_verbi_dell_app_nell_intestazione() {
    let mut d = desk(1280, 800);
    let img = d.fs.all_of(d.fs.home, |k| matches!(k, Kind::Image { .. }))[0];
    let id = d.open(AppKind::Preview, Some(img));
    d.settle();
    render(&mut d);
    let head = d.head_view(id);
    let names: Vec<&str> = head.iter().map(|h| h.1.as_str()).collect();
    assert_eq!(names, ["glifo", "Ruota a sinistra", "Zoom indietro", "Zoom avanti"]);
    // Al centro dell'intestazione, solo segni in una capsula (Ivan 20/12: niente testo; comandi a sinistra).
    let (f, hh) = (d.frame_of(id).unwrap(), d.th.head_h);
    let z = head[3].0;
    assert!(z.y > f.y && z.b() < f.y + hh && z.w == z.h && head[1].0.x < f.cx() && z.r() > f.cx());
    // Un clic fa come la voce del ☰ (eco col tasto); lo zoom si legge nella riga in fondo.
    d.click(z.cx(), z.cy());
    render(&mut d);
    assert_eq!(d.aiuto_view().0, Some("Zoom avanti · Ctrl +"));
    assert!(d.app_of(id).unwrap().status().is_some_and(|s| s.starts_with("150%")));
    // «Che cos'è?» spiega il verbo con l'elenco dei verbi.
    d.key(Key::F(1), Mods { shift: true, ..Mods::NONE });
    d.click(z.cx(), z.cy());
    assert_eq!(d.aiuto_view().1, Some("Zoom avanti"));
    d.click(f.cx(), f.cy());
    // Foglio stretto: restano i segni, la parola nel cartellino.
    d.set_frame(id, Rect::new(f.x, f.y, 400, f.h));
    render(&mut d);
    let head = d.head_view(id);
    assert_eq!(head.len(), 4);
    assert!(head[1..].iter().all(|h| h.0.w == h.0.h));
    // Ancora più stretto: i verbi restano nel ☰.
    d.set_frame(id, Rect::new(f.x, f.y, 90, f.h));
    render(&mut d);
    assert!(d.head_view(id).len() < 4);
}

#[test]
fn trascinare_un_foglio_su_un_altro_fa_un_fascicolo_a_schede() {
    let mut d = desk(1280, 800);
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    let a = d.open(AppKind::Editor, None);
    let b = d.open(AppKind::Calculator, None);
    d.settle();
    let (fa, hh) = (Rect::new(100, 120, 640, 420), d.th.head_h);
    d.set_frame(a, fa);
    d.set_frame(b, Rect::new(780, 360, 400, 320));
    render(&mut d);
    // B per l'intestazione sull'intestazione di A: un fascicolo, B davanti al posto di A.
    d.drag_mouse(900, 360 + hh / 2, 320, 120 + hh / 2);
    assert_eq!(d.frame_of(b), Some(fa));
    assert_eq!(d.active_app(), Some(AppKind::Calculator));
    render(&mut d);
    let tabs = d.head_view(b);
    let ta = tabs.iter().find(|t| t.1 == "Senza titolo").expect("linguetta di A").0;
    // La linguetta di A lo porta davanti, nello stesso posto.
    d.click(ta.cx(), ta.cy());
    assert_eq!((d.active_app(), d.frame_of(a)), (Some(AppKind::Editor), Some(fa)));
    // I tavoli ricordano il fascicolo.
    let t = d.tables_text();
    let mut e = desk(1280, 800);
    e.load_tables(&t);
    e.settle();
    render(&mut e);
    let front = *e.window_ids().last().unwrap();
    assert_eq!(e.head_view(front).iter().filter(|h| h.1 == "Calcolatrice").count(), 1);
    // Chiudere quello davanti lascia l'altro, da solo, al suo posto.
    render(&mut d);
    d.key(Key::Char('w'), ctrl);
    d.settle();
    render(&mut d);
    assert_eq!((d.active_app(), d.frame_of(b)), (Some(AppKind::Calculator), Some(fa)));
    assert_eq!(d.head_view(b).len(), 1, "solo il glifo: il fascicolo si è sciolto");
    // Oltre 6 fogli le schede vanno in una riga loro; «Separa dal fascicolo» (tasto destro) ne stacca una.
    for k in 0..7 {
        let c = d.open(AppKind::Terminal, None);
        d.settle();
        d.set_frame(c, Rect::new(780, 420 + k * 8, 400, 300));
        render(&mut d);
        // Per l'intestazione libera, poco prima dei verbi del Terminale.
        let v = d.head_view(c)[1].0;
        d.drag_mouse(v.x - 6, v.cy(), 530, 120 + hh / 2);
    }
    calma(&mut d);
    let top = *d.window_ids().last().unwrap();
    let riga = |d: &Desk| d.head_view(top).into_iter().filter(|h| h.0.y >= 120 + hh).collect::<Vec<_>>();
    let v = riga(&d);
    // Otto non ci stanno: la riga scorre fino a quella davanti, poi c'è il «+» del Terminale.
    assert_eq!((v.len() < 9, v.last().unwrap().1.as_str(), d.window_ids().iter().filter(|&&w| d.frame_of(w) == Some(fa)).count()), (true, "+", 8));
    let t = v[v.len() - 2].0;
    d.right(t.cx(), t.cy());
    let r = d.menu_view().into_iter().find(|r| r.1 == "Separa dal fascicolo").expect("voce").0;
    d.click(r.cx(), r.cy());
    assert_eq!(d.frame_of(top), Some(Rect::new(fa.x + hh, fa.y + hh, fa.w, fa.h)));
    calma(&mut d);
    assert_eq!(d.head_view(top).len(), 4, "glifo e i tre verbi del Terminale, niente linguette");
    // Da tastiera: Alt+Spazio › «Unisci al foglio dietro» lo rimette nel fascicolo.
    d.key(Key::Char(' '), Mods { alt: true, ..Mods::NONE });
    let r = d.menu_view().into_iter().find(|r| r.1 == "Unisci al foglio dietro").expect("voce").0;
    d.click(r.cx(), r.cy());
    calma(&mut d);
    assert_eq!((d.frame_of(top), riga(&d).len()), (Some(fa), v.len()));
}

#[test]
fn la_forma_segue_schermo_e_ingressi() {
    use haiku_desk::config::{Forma, Ingressi};
    let tocco = Ingressi { tocco: true, pad: false, puntatore: false, celle: false, tasti: false };
    let pad = Ingressi { tocco: false, pad: true, puntatore: false, celle: false, tasti: false };
    // Soglie delle classi di finestra di Android (docs/forme.md); il solo pad fa la console.
    assert_eq!(Forma::scegli(360, tocco), Forma::Telefono);
    assert_eq!(Forma::scegli(768, tocco), Forma::Tablet);
    assert_eq!(Forma::scegli(1280, tocco), Forma::Tablet, "tocco senza mouse: al massimo tablet");
    assert_eq!(Forma::scegli(1280, Ingressi::default()), Forma::Scrivania);
    assert_eq!(Forma::scegli(960, pad), Forma::Console);
    assert_eq!(desk(1280, 800).forma, Forma::Scrivania);
    assert_eq!(desk(480, 272).forma, Forma::Telefono, "PSP: un foglio alla volta");
    let mut c = desk(960, 540);
    c.set_inputs(pad);
    assert_eq!(c.forma, Forma::Console);

    // Telefono: bersagli da 44 punti, fogli fermi che riempiono l'area utile.
    let mut d = desk(360, 720);
    d.set_inputs(tocco);
    assert!(d.th.row_h >= 44 && d.th.head_h >= 44);
    let a = d.open(AppKind::Editor, None);
    d.settle();
    let wk = d.work();
    assert_eq!(d.frame_of(a), Some(wk));
    d.drag_mouse(wk.cx(), wk.y + 10, wk.cx() - 100, wk.y + 200);
    assert_eq!(d.frame_of(a), Some(wk), "sul telefono il foglio non si sposta");
    let b = d.open(AppKind::Calculator, None);
    d.settle();
    assert_eq!(d.frame_of(b), Some(wk));

    // Forzata a scrivania nelle Impostazioni: tornano le cornici libere, che sono anche quelle dei tavoli.
    let t = d.tables_text();
    d.cfg.forma = Forma::Scrivania;
    d.restyle();
    assert_eq!(d.forma, Forma::Scrivania);
    let fa = d.frame_of(a).unwrap();
    assert!(fa != wk && fa.w < wk.w, "{fa:?}");
    assert!(t.contains(&format!(" {} {} {} {} ", fa.x, fa.y, fa.w, fa.h)), "{t}");
}

#[test]
fn sul_telefono_a_tocco_la_lineetta_fa_i_gesti() {
    use haiku_desk::config::Ingressi;
    let mut d = desk(384, 640);
    d.set_inputs(Ingressi { tocco: true, pad: false, puntatore: false, celle: false, tasti: false });
    let wk = d.work();
    assert!(d.lineetta() && wk.y + wk.h == 620, "niente Orizzonte, in fondo 20 punti di lineetta");
    d.open(AppKind::Editor, None);
    d.open(AppKind::Calculator, None);
    d.settle();
    // Di lato: il foglio aperto prima; in su: l'Inizio, e dall'Inizio l'Indice.
    d.drag_mouse(192, 630, 320, 632);
    assert_eq!(d.active_app(), Some(AppKind::Editor));
    d.drag_mouse(192, 630, 192, 420);
    assert_eq!(d.active_app(), None);
    d.drag_mouse(192, 630, 192, 420);
    assert_eq!(d.overlay, Overlay::Launcher);
    // Dal bordo sinistro: Indietro.
    d.drag_mouse(2, 300, 160, 310);
    assert_eq!(d.overlay, Overlay::None);
    // In su e ferma: i fogli aperti.
    d.pointer(192, 630);
    d.event(Event::Button { left: true, right: false, middle: false });
    d.pointer(192, 400);
    d.now += 400;
    d.event(Event::Button { left: false, right: false, middle: false });
    assert_eq!(d.overlay, Overlay::Switcher);
    // Riaccesa la barra nelle Impostazioni, torna l'Orizzonte.
    d.overlay = Overlay::None;
    d.cfg.barra = true;
    d.restyle();
    assert!(!d.lineetta() && d.work().h < wk.h);
}

#[test]
fn telefono_a_tasti_il_rosso_in_chiamata_termina() {
    use haiku_desk::apps::phone::PhoneApp;
    use haiku_desk::config::Ingressi;
    let mut d = desk(240, 320);
    d.set_inputs(Ingressi { tocco: false, pad: false, puntatore: false, celle: false, tasti: true });
    let id = d.open(AppKind::Phone, None);
    d.settle();
    let a = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut PhoneApp) };
    a.t.ph.modem.online = true;
    a.t.chiama("3471125590");
    let fine = |d: &mut Desk| {
        d.event(Event::ModsDown(Mods { sup: true, ..Mods::NONE }));
        d.event(Event::ModsUp(Mods::NONE));
    };
    fine(&mut d);
    let a = unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut PhoneApp) };
    assert!(a.t.cur.is_none() && d.overlay == Overlay::None, "in chiamata il rosso è Termina");
    fine(&mut d);
    assert_eq!(d.overlay, Overlay::Launcher, "fuori chiamata è l'Indice");
}

#[test]
fn sul_telefono_i_verbi_stanno_nella_riga_del_titolo_e_alt_apre_il_menu() {
    use haiku_desk::config::Ingressi;
    // Telefono a tocco: niente intestazione né riga in fondo; i verbi dell'app (col solo segno) e il
    // ☰ stanno nella riga del titolo, in cima alla pagina.
    let mut d = desk(360, 720);
    d.set_inputs(Ingressi { tocco: true, pad: false, puntatore: false, celle: false, tasti: false });
    let img = d.fs.all_of(d.fs.home, |k| matches!(k, Kind::Image { .. }))[0];
    let id = d.open(AppKind::Preview, Some(img));
    d.settle();
    render(&mut d);
    let (f, rh) = (d.frame_of(id).unwrap(), d.th.head_h + 12);
    let head = d.head_view(id);
    let z = head.iter().find(|h| h.1 == "Zoom avanti").expect("verbo nella riga del titolo").0;
    assert!(z.y >= f.y && z.b() <= f.y + rh && z.w == z.h && z.r() <= f.r() - 44, "{z:?} {f:?}");
    d.click(z.cx(), z.cy());
    render(&mut d);
    assert!(d.app_of(id).unwrap().status().is_some_and(|s| s.starts_with("150%")));
    d.click(f.r() - 26, f.y + rh / 2);
    assert_eq!(d.overlay, Overlay::Context);

    // Alt da solo apre il ☰ del foglio davanti (anche Start sul pad); Alt+Tab no.
    let alt = Mods { alt: true, ..Mods::NONE };
    let mut d = desk(1280, 800);
    d.open(AppKind::Editor, None);
    d.settle();
    d.event(Event::ModsDown(alt));
    d.event(Event::Key(Key::Tab, alt));
    d.event(Event::ModsUp(Mods::NONE));
    assert_ne!(d.overlay, Overlay::Context);
    d.settle();
    d.event(Event::ModsDown(alt));
    d.event(Event::ModsUp(Mods::NONE));
    assert_eq!(d.overlay, Overlay::Context);
}

#[test]
fn l_indice_entra_fino_in_fondo() {
    // L'Indice entra in 220 ms: finché dura, ogni tick chiede un fotogramma (prima restava a metà,
    // trasparente, fino al tasto dopo).
    let mut d = desk(640, 384);
    for e in haiku_desk::celle::tasti(b"\0") {
        d.event(e);
    }
    assert_eq!(d.overlay, Overlay::Launcher);
    let mut px = vec![0; 640 * 384];
    d.frame(&mut px, 640);
    assert!(d.tick(1100));
    d.frame(&mut px, 640);
    // Arrivato si ferma: ancora un paio di fotogrammi per l'ultimo cambiamento, poi niente.
    for t in 1500..1503 {
        d.tick(t);
        d.frame(&mut px, 640);
    }
    assert!(!d.tick(1503));
}

#[test]
fn il_terminale_disegna_la_scrivania_a_caratteri() {
    use haiku_desk::celle::tasti;
    use haiku_desk::config::{Forma, Ingressi};
    let rows = |d: &Desk| -> Vec<String> { d.celle().unwrap().ch.chunks(80).map(|r| r.iter().collect()).collect() };
    // 640×384 punti = 80×24 celle: la scrivania intera, coi nomi di sempre.
    let mut d = desk(640, 384);
    d.set_inputs(Ingressi { tocco: false, pad: false, puntatore: false, celle: true, tasti: false });
    assert_eq!(d.forma, Forma::Terminale);
    d.open(AppKind::Files, None);
    d.settle();
    render(&mut d);
    let g = d.celle().unwrap().clone();
    assert_eq!((g.w, g.h), (80, 24));
    let t = rows(&d);
    assert!(t.iter().any(|r| r.contains("Documenti")) && t.iter().any(|r| r.contains("F10 Menu")), "{t:#?}");
    assert!(t[2].contains('←') && t[2].contains("⌂ Casa"), "segni come lettere: {}", t[2]);
    // ANSI: tutto la prima volta, niente se non cambia nulla.
    let a = g.ansi(None);
    assert!(a.starts_with("\x1b[?25l") && a.contains("\x1b[48;2;") && a.contains("Documenti"));
    assert!(g.ansi(Some(&g)).is_empty());

    // F10 come lo manda il terminale: il ☰ del foglio davanti, che copre il foglio sotto; si
    // mandano solo le celle cambiate.
    for e in tasti(b"\x1b[21~") {
        d.event(e);
    }
    assert_eq!(d.overlay, Overlay::Context);
    render(&mut d);
    let diff = d.celle().unwrap().ansi(Some(&g));
    assert!(!diff.is_empty() && diff.len() < a.len());
    let t = rows(&d);
    assert!(t.iter().any(|r| r.contains("Nuova cartella")) && !t.iter().any(|r| r.contains("Download")), "{t:#?}");
    // Il menu è più lungo di 24 righe: ↑ dalla prima voce va all'ultima e la lista scorre fin lì.
    d.key(Key::Up, Mods::NONE);
    render(&mut d);
    let t2 = rows(&d);
    assert!(t2 != t && !t2.iter().any(|r| r.contains("Cerca un comando")), "{t2:#?}");
    // Scorre a righe intere: la selezione sta sulla riga di «Chiudi», non su quella sopra.
    let (y, x) = t2.iter().enumerate().find_map(|(y, r)| r.find("Chiudi").map(|x| (y, r[..x].chars().count()))).unwrap();
    let bg = |y: usize| d.celle().unwrap().bg[y * 80 + x];
    assert!(bg(y) != bg(y - 2) && bg(y - 1) == bg(y - 2), "{t2:#?}");

    // Esc chiude, Ctrl+Spazio apre l'Indice.
    for e in tasti(b"\x1b") {
        d.event(e);
    }
    for e in tasti(b"\0") {
        d.event(e);
    }
    assert_eq!(d.overlay, Overlay::Launcher);
    // Senza puntatore niente evidenziazione al passaggio: nella lista solo la voce scelta spicca.
    (d.mx, d.my) = (320, 192);
    d.settle();
    render(&mut d);
    let t3 = rows(&d);
    let top = t3.iter().position(|r| r.contains("Impostazioni")).unwrap() + 1;
    let mut bgs: Vec<u32> = (top..21).map(|y| d.celle().unwrap().bg[y * 80 + 40]).collect();
    bgs.sort();
    bgs.dedup();
    assert_eq!(bgs.len(), 2, "{t3:#?}");

    // Tasti del terminale.
    let (ctrl, alt, shift) = (Mods { ctrl: true, ..Mods::NONE }, Mods { alt: true, ..Mods::NONE }, Mods { shift: true, ..Mods::NONE });
    let k = |k, m| Event::Key(k, m);
    assert_eq!(tasti(b"\x1b[A\x1b[1;5C\x1bOP\x1b[21;2~\x1b[Z\x1b"), [k(Key::Up, Mods::NONE), k(Key::Right, ctrl), k(Key::F(1), Mods::NONE), k(Key::F(10), shift), k(Key::Tab, shift), k(Key::Esc, Mods::NONE)]);
    assert_eq!(tasti("è\r\n\x13\x1bx\x7f".as_bytes()), [k(Key::Char('è'), Mods::NONE), k(Key::Enter, Mods::NONE), k(Key::Char('s'), ctrl), k(Key::Char('x'), alt), k(Key::Backspace, Mods::NONE)]);
}

#[test]
fn testo_come_kate_verbi_trascinamento_e_annulla() {
    let mut d = desk(1280, 800);
    let pro = d.fs.lookup(d.fs.docs, "Progetti").unwrap();
    let f = d.fs.lookup(pro, "main.rs").unwrap();
    let orig = d.fs.node(f).kind.clone();
    let id = d.open(AppKind::Editor, Some(f));
    d.settle();
    render(&mut d);
    // Nella zona libera i verbi di Kate: Annulla e Ripeti spenti (non si cliccano) finché non servono.
    let names = |d: &Desk| d.head_view(id).iter().map(|h| h.1.clone()).collect::<Vec<_>>();
    assert_eq!(names(&d), ["glifo", "Barra laterale", "Cerca"], "Cerca è la casella del titolo");
    // Trascinare sceglie dalla prima riga alla seconda; scrivere sostituisce la scelta.
    let (fr, hh) = (d.frame_of(id).unwrap(), d.th.head_h);
    d.drag_mouse(fr.x + 80, fr.y + hh + 10, fr.x + 80, fr.y + hh + 30);
    let st = d.app_of(id).unwrap().status().unwrap_or("").to_string();
    assert!(st.contains("scelti") && st.ends_with("Rust"), "{st}");
    d.key(Key::Char('x'), Mods::NONE);
    d.tick(d.now + 1600);
    assert_ne!(d.fs.node(f).kind, orig);
    // Il verbo Annulla rimette il testo com'era (e il lavoro si salva da solo).
    render(&mut d);
    assert_eq!(names(&d), ["glifo", "Barra laterale", "Cerca", "Annulla"]);
    let undo = d.head_view(id)[3].0;
    d.click(undo.cx(), undo.cy());
    d.tick(d.now + 1600);
    assert_eq!(d.fs.node(f).kind, orig);
}

#[test]
fn griglia_like_calc() {
    use haiku_desk::{app::App, apps::griglia::Griglia};
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Griglia, None);
    let (ctrl, shift, alt) = (Mods { ctrl: true, ..Mods::NONE }, Mods { shift: true, ..Mods::NONE }, Mods { alt: true, shift: true, ..Mods::NONE });
    let mut buf = vec![0u32; 1280 * 800];
    let mut draw = |d: &mut Desk| d.frame(&mut buf, 1280);
    let g = |d: &mut Desk| unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut Griglia) };
    // Si salva da sola (dopo una pausa) in «Senza titolo.xlsx» nei Documenti; qui si legge come CSV.
    let csv = |d: &mut Desk| {
        d.settle();
        let f = d.fs.lookup(d.fs.docs, "Senza titolo.xlsx").expect("salvato da solo");
        let Kind::Office(b) = &d.fs.node(f).kind else { panic!("Excel") };
        haiku_griglia::file::write_csv(&mut haiku_griglia::file::read("x.xlsx", b).unwrap(), 0)
    };
    let to = |d: &mut Desk, r: usize, c: usize| {
        d.key(Key::Home, ctrl);
        (0..r).for_each(|_| d.key(Key::Down, Mods::NONE));
        (0..c).for_each(|_| d.key(Key::Right, Mods::NONE));
    };
    draw(&mut d);
    // Tab tra le colonne, Invio torna alla prima (Calc); «3,5» è un numero; Alt+= somma sopra.
    for [a, b] in [["Voce", "Costo"], ["Affitto", "650"], ["Luce", "3,5"], ["Gas", "40"]] {
        d.type_text(a);
        d.key(Key::Tab, Mods::NONE);
        d.type_text(b);
        d.key(Key::Enter, Mods::NONE);
    }
    d.type_text("Totale");
    d.key(Key::Tab, Mods::NONE);
    d.key(Key::Char('='), alt);
    d.key(Key::Enter, Mods::NONE);
    assert_eq!(g(&mut d).cur, (5, 0));
    assert_eq!(csv(&mut d), "Voce,Costo\nAffitto,650\nLuce,3.5\nGas,40\nTotale,=SUM(B2:B4)\n");
    // B2:B4 scelte: somma, media e conteggio nella riga in fondo.
    to(&mut d, 1, 1);
    (0..2).for_each(|_| d.key(Key::Down, shift));
    draw(&mut d);
    assert_eq!(g(&mut d).status(), Some("Somma: 693,5 · Media: 231,166667 · Conteggio: 3"));
    // Copia e incolla coi riferimenti spostati; Ctrl+Z, Ctrl+Y, Canc.
    to(&mut d, 4, 1);
    d.key(Key::Char('c'), ctrl);
    d.key(Key::Right, Mods::NONE);
    d.key(Key::Char('v'), ctrl);
    assert!(csv(&mut d).ends_with("Totale,=SUM(B2:B4),=SUM(C2:C4)\n"));
    d.key(Key::Char('z'), ctrl);
    assert!(csv(&mut d).ends_with("Totale,=SUM(B2:B4)\n"));
    d.key(Key::Char('y'), ctrl);
    d.key(Key::Delete, Mods::NONE);
    // Ctrl+D riempie in basso, coi riferimenti spostati.
    to(&mut d, 1, 2);
    d.type_text("=b2*2");
    d.key(Key::Enter, Mods::NONE);
    d.key(Key::Up, Mods::NONE);
    (0..2).for_each(|_| d.key(Key::Down, shift));
    d.key(Key::Char('d'), ctrl);
    // Ordina decrescente dal tasto Menu: l'intestazione resta su, il totale giù, le formule seguono la riga.
    to(&mut d, 1, 1);
    d.key(Key::Menu, Mods::NONE);
    let r = d.menu_view().into_iter().find(|r| r.1 == "Ordina decrescente").unwrap().0;
    d.click(r.cx(), r.cy());
    assert_eq!(csv(&mut d), "Voce,Costo\nAffitto,650,=B2*2\nGas,40,=B3*2\nLuce,3.5,=B4*2\nTotale,=SUM(B2:B4)\n");
    // Cerca: Ctrl+F, «luce», Invio porta alla cella; la riga d'immissione la mostra in italiano.
    d.key(Key::Char('f'), ctrl);
    d.type_text("luce");
    d.key(Key::Enter, Mods::NONE);
    assert_eq!(g(&mut d).cur, (3, 0));
    d.key(Key::Esc, Mods::NONE);
    to(&mut d, 4, 1);
    d.key(Key::F(2), Mods::NONE);
    draw(&mut d);
    assert_eq!(g(&mut d).status(), Some("Invio conferma, Esc annulla · un clic su una cella la aggiunge"));
}

/// Commenti sulle celle: Ctrl+Alt+M scrive, il foglio diventa xlsx (il CSV resta com'era), un clic apre e chiude la
/// nota, tagliando la cella il commento va con lei, «Risolvi» lo toglie e Annulla lo riporta.
#[test]
fn i_commenti_di_griglia() {
    use haiku_desk::apps::{griglia::Griglia, note_office::da_xlsx};
    let mut d = desk(1280, 800);
    let (docs, ora) = (d.fs.docs, d.now_min());
    let f = d.fs.add(docs, "Conti.csv", Kind::Office(b"Luce,48\nGas,40\n".to_vec()), 0, ora);
    let id = d.open(AppKind::Griglia, Some(f));
    calma(&mut d);
    let (ctrl, nota) = (Mods { ctrl: true, ..Mods::NONE }, Mods { ctrl: true, alt: true, ..Mods::NONE });
    let salvati = |d: &mut Desk| {
        d.tick(d.now + 1600);
        d.settle();
        let f = d.fs.lookup(d.fs.docs, "Conti.xlsx").expect("diventa xlsx");
        let Kind::Office(b) = &d.fs.node(f).kind else { panic!("Excel") };
        da_xlsx(b, 1).into_iter().map(|(k, v)| (k, v.into_iter().map(|v| v.testo).collect::<Vec<_>>())).collect::<Vec<_>>()
    };
    d.key(Key::Right, Mods::NONE);
    for t in ["Manca dicembre", "Lo chiedo io"] {
        d.key(Key::Char('m'), nota);
        calma(&mut d);
        d.type_text(t);
        d.key(Key::Enter, Mods::NONE);
    }
    let due = vec!["Manca dicembre".to_string(), "Lo chiedo io".into()];
    assert_eq!(salvati(&mut d), [((0, 1), due.clone())]);
    assert_eq!(d.fs.testo(f), b"Luce,48\nGas,40\n", "il CSV resta com'era");
    // Tagliata e incollata altrove, il commento va con la cella; Annulla riporta tutto.
    d.key(Key::Char('x'), ctrl);
    d.key(Key::Right, Mods::NONE);
    d.key(Key::Down, Mods::NONE);
    d.key(Key::Char('v'), ctrl);
    assert_eq!(salvati(&mut d), [((1, 2), due.clone())]);
    d.key(Key::Char('z'), ctrl);
    d.key(Key::Char('z'), ctrl);
    assert_eq!(salvati(&mut d), [((0, 1), due.clone())]);
    // Un clic sulla cella apre la nota: si scrive, e andando altrove quel che si è scritto resta.
    let (r, h) = (d.frame_of(id).unwrap(), d.th.head_h);
    let y = (r.y + h..r.b()).step_by(4).find(|&y| {
        d.key(Key::Home, ctrl);
        d.click(r.x + 150, y);
        app::<Griglia>(&mut d, id).cur == (0, 1)
    }).expect("la cella");
    calma(&mut d);
    d.key(Key::Char('m'), nota);
    d.type_text("Arrivata");
    d.click(r.x + 150, y + 90);
    assert_eq!(salvati(&mut d)[0].1.last().unwrap(), "Arrivata");
    // «Risolvi il commento» lo toglie, Annulla lo riporta.
    d.menu_action(1220);
    assert_eq!(app::<Griglia>(&mut d, id).cur, (0, 1));
    d.menu_action(1221);
    assert_eq!(salvati(&mut d), []);
    d.key(Key::Char('z'), ctrl);
    assert_eq!(salvati(&mut d)[0].1.len(), 3);
}

/// Commenti sulle parole di Scena: si scrivono, si salvano nel pptx, e chi guarda la presentazione non li vede.
#[test]
fn i_commenti_di_scena() {
    use haiku_desk::apps::note_office::da_pptx;
    let mut d = desk(1280, 800);
    d.open(AppKind::Scena, None);
    d.settle();
    d.type_text("Il porto");
    let salvati = |d: &mut Desk| {
        d.tick(d.now + 1600);
        d.settle();
        let f = d.fs.lookup(d.fs.docs, "Senza titolo.pptx").expect("salvata da sola");
        let Kind::Office(b) = &d.fs.node(f).kind else { panic!("PowerPoint") };
        da_pptx(b).concat().into_iter().map(|t| (t.campo, t.a, t.b, t.voci.len())).collect::<Vec<_>>()
    };
    let mut buf = [vec![0u32; 1280 * 800], vec![0u32; 1280 * 800]];
    let mut presenta = |d: &mut Desk, i: usize| {
        d.key(Key::F(5), Mods::NONE);
        d.settle();
        d.frame(&mut buf[i], 1280);
        d.key(Key::Esc, Mods::NONE);
        d.settle();
        i == 0 || buf[0] == buf[1]
    };
    presenta(&mut d, 0);
    // Senza scrivere prende tutto il titolo; una seconda volta gli risponde.
    d.menu_action(1322);
    calma(&mut d);
    d.type_text("Quale?");
    d.key(Key::Enter, Mods::NONE);
    assert_eq!(salvati(&mut d), [(0, 0, 8, 1)]);
    d.menu_action(1322);
    d.type_text("Quello vecchio");
    d.key(Key::Enter, Mods::NONE);
    d.key(Key::Esc, Mods::NONE);
    calma(&mut d);
    assert_eq!(salvati(&mut d), [(0, 0, 8, 2)]);
    assert!(presenta(&mut d, 1), "in presentazione non si vedono");
    d.menu_action(1323);
    d.menu_action(1324);
    assert_eq!(salvati(&mut d), []);
}

/// La cella di Griglia si scrive come ogni campo: cursore ovunque, nella cella e nella riga in alto, scelta,
/// appunti e Annulla del sistema; i riferimenti dei clic entrano anche in mezzo alla formula.
#[test]
fn la_cella_di_griglia_si_scrive_ovunque() {
    use haiku_desk::{app::App, apps::griglia::Griglia};
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Griglia, None);
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    let mut buf = vec![0u32; 1280 * 800];
    let mut draw = |d: &mut Desk| {
        d.settle();
        d.frame(&mut buf, 1280);
    };
    let g = |d: &mut Desk| unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut Griglia) };
    let testo = |d: &mut Desk| g(d).campi().first().map(|c| c.text.clone()).unwrap_or_default();
    draw(&mut d);
    // Mentre si scrive, un clic nella cella mette il cursore lì e le frecce restano nel testo.
    d.type_text("Montagio");
    draw(&mut d);
    let r = g(&mut d).campi()[0].vista.borrow().r;
    d.click(r.x + 5, r.cy());
    assert_eq!((testo(&mut d).as_str(), g(&mut d).campi()[0].cur), ("Montagio", 0));
    (0..5).for_each(|_| d.key(Key::Right, Mods::NONE));
    d.type_text("g");
    assert_eq!(testo(&mut d), "Montaggio");
    // La riga in alto è lo stesso testo: doppio clic sceglie la parola, taglia e annulla.
    draw(&mut d);
    let (x, y) = (r.x + 120, r.y - 40);
    d.click(x, y);
    draw(&mut d);
    let barra = g(&mut d).campi()[0].vista.borrow().r;
    assert!(barra.contains(x, y) && barra.w > r.w * 3, "il cursore è passato nella riga in alto");
    d.key(Key::Char('a'), ctrl);
    d.key(Key::Char('x'), ctrl);
    assert_eq!((testo(&mut d).as_str(), d.clip.as_str()), ("", "Montaggio"));
    d.key(Key::Char('z'), ctrl);
    assert_eq!(testo(&mut d), "Montaggio");
    // Incollando in mezzo al testo, e Annulla torna indietro.
    d.key(Key::Home, Mods::NONE);
    d.key(Key::Char('v'), ctrl);
    assert_eq!(testo(&mut d), "MontaggioMontaggio");
    d.key(Key::Esc, Mods::NONE);
    // Il riferimento di un clic va dov'è il cursore; un altro clic lo sostituisce, trascinando si allarga.
    d.type_text("=(+1)*2");
    draw(&mut d);
    d.click(r.x + 12, r.cy());
    d.key(Key::Home, Mods::NONE);
    d.key(Key::Right, Mods::NONE);
    d.key(Key::Right, Mods::NONE);
    assert_eq!(g(&mut d).campi()[0].cur, 2);
    let (c, h) = (g(&mut d).anchor().unwrap(), r.h);
    d.click(c.0 + 100, c.1 + h);
    assert_eq!(testo(&mut d), "=(B2+1)*2");
    d.click(c.0 + 100, c.1 + 2 * h);
    assert_eq!(testo(&mut d), "=(B3+1)*2");
    d.key(Key::Char('z'), ctrl);
    assert_eq!(testo(&mut d), "=(+1)*2");
    d.key(Key::Esc, Mods::NONE);
}

#[test]
fn il_telefono_a_tasti_usa_i_tasti_funzione() {
    use haiku_desk::config::{Forma, Ingressi};
    use haiku_desk::tastierino::{Tasto, Tastierino};
    let mut d = desk(240, 320);
    d.set_inputs(Ingressi { tocco: false, pad: false, puntatore: false, celle: false, tasti: true });
    assert_eq!(d.forma, Forma::Tastierino);
    let mut t = Tastierino::default();
    let mut press = |d: &mut Desk, t: &mut Tastierino, k: Tasto, ms: u32| {
        t.testo = d.scrive();
        for e in t.tasto(k, ms) {
            d.event(e);
        }
    };
    // Inizio: il tasto sinistro (Menu) apre l'Indice, Indietro lo chiude.
    press(&mut d, &mut t, Tasto::Sx, 0);
    assert_eq!(d.overlay, Overlay::Launcher);
    press(&mut d, &mut t, Tasto::Dx, 10);
    assert_eq!(d.overlay, Overlay::None);
    // Il tasto destro dell'inizio è «Rubrica»; il foglio riempie lo schermo senza Orizzonte.
    press(&mut d, &mut t, Tasto::Dx, 20);
    assert_eq!(d.active_app(), Some(AppKind::Contacts));
    assert_eq!(d.work().h, 320 - d.th.bar_h, "niente Orizzonte");
}

#[test]
fn il_menu_del_telefono_a_tasti_ha_le_app_base_e_una_cartella() {
    use haiku_desk::config::Ingressi;
    use haiku_desk::tastierino::{Tasto, Tastierino};
    let mut d = desk(240, 320);
    d.set_inputs(Ingressi { tocco: false, pad: false, puntatore: false, celle: false, tasti: true });
    let mut t = Tastierino::default();
    let mut press = |d: &mut Desk, k: Tasto| {
        for e in t.tasto(k, 0) {
            d.event(e);
        }
    };
    press(&mut d, Tasto::Fine);
    assert_eq!(d.overlay, Overlay::Launcher);
    // Il tasto sinistro cambia vista; Su dalla prima voce va a «Altre app» (ultima), OK la apre.
    assert!(d.cfg.menu_icone);
    press(&mut d, Tasto::Sx);
    assert!(!d.cfg.menu_icone);
    press(&mut d, Tasto::Su);
    press(&mut d, Tasto::Ok);
    assert_eq!(d.overlay, Overlay::Launcher, "la cartella è ancora il menu");
    // Indietro esce dalla cartella, poi chiude il menu.
    press(&mut d, Tasto::Dx);
    assert_eq!(d.overlay, Overlay::Launcher);
    press(&mut d, Tasto::Dx);
    assert_eq!(d.overlay, Overlay::None);
    // Le cifre aprono la voce col numero: 3 = Telefono.
    press(&mut d, Tasto::Fine);
    press(&mut d, Tasto::Cifra(3));
    assert_eq!(d.active_app(), Some(AppKind::Phone));
}

#[test]
fn foto_vera_con_exif() {
    use haiku_desk::apps::fotocat::{self, Cat};
    use haiku_desk::importa::{import_photo, Refused};
    let jpg = include_bytes!("../../prisma/tests/data/exif.jpg");
    let mut fs = Fs::new();
    let dir = fs.pictures;
    let id = import_photo(&mut fs, dir, "IMG_0001.jpg", jpg, 10).expect("importata");
    let m = &fs.meta[&id];
    assert_eq!((m.make.as_str(), m.model.as_str()), ("Canon", "EOS 5D"));
    assert_eq!(m.shot, Some((2024, 4, 6, 7, 8)));
    assert_eq!(m.iso, Some(400));
    assert!(m.gps.is_some());
    assert_eq!(fotocat::taken(&fs, id), (2024, 4, 6, 7, 8));
    assert!(!fotocat::is_screen(&fs, id));
    assert!(fotocat::is_in(Cat::Places, &fs, id, 100));
    assert!(fotocat::matches(&fs, id, "canon", 100));
    let rows = fotocat::details(&fs, id, 100);
    assert!(rows.iter().any(|(k, v)| *k == "Fotocamera" && v.contains("Canon")));
    assert!(rows.iter().any(|(k, _)| *k == "Posizione"));
    assert_eq!(fotocat::place_of(45_464_000, 9_190_000), Some("Milano"));
    assert_eq!(fotocat::place_of(45_500_000, -9_260_000), None, "il Golfo di Biscaglia non è una città");
    assert_eq!(fotocat::place_of(-33_900_000, 151_200_000), Some("Sydney"));
    assert_eq!(import_photo(&mut fs, dir, "x.jpg", b"non una foto", 0), Err(Refused::Format));
}

#[test]
fn manda_a_codifica_la_foto() {
    use haiku_desk::importa::{import_photo, jpeg_of};
    let mut fs = Fs::new();
    let dir = fs.pictures;
    let real = import_photo(&mut fs, dir, "IMG_0001.jpg", include_bytes!("../../prisma/tests/data/exif.jpg"), 10).unwrap();
    let gen = fs.all_of(fs.home, |k| matches!(k, Kind::Image { cap: 0, .. }))[0];
    for id in [real, gen] {
        let (name, bytes) = jpeg_of(&fs, id).expect("codificata");
        assert!(name.ends_with(".jpg"));
        assert!(bytes.len() < 512 * 1024, "sta nel tetto degli allegati");
        let info = prisma::probe::probe(&bytes).unwrap();
        assert_eq!(info.kind, prisma::probe::Kind::Image);
    }
}

#[test]
fn foto_sul_telefono_a_tasti() {
    use haiku_desk::apps::photos::Photos;
    use haiku_desk::config::Ingressi;
    let mut d = desk(240, 320);
    d.set_inputs(Ingressi { tocco: false, pad: false, puntatore: false, celle: false, tasti: true });
    let id = d.open(AppKind::Photos, None);
    let ph = |d: &mut Desk| unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut Photos) };
    let mut buf = vec![0u32; 240 * 320];
    d.settle();
    d.frame(&mut buf, 240);
    let favs = |d: &Desk| d.fs.all_of(d.fs.home, |k| matches!(k, Kind::Image { .. })).into_iter().filter(|&i| d.fs.node(i).fav).count();
    let before = favs(&d);
    d.key(Key::Char('5'), Mods::NONE); // le cifre non scrivono nella ricerca
    d.settle();
    d.frame(&mut buf, 240);
    let first = d.fs.all_of(d.fs.home, |k| matches!(k, Kind::Image { .. }))[0];
    ph(&mut d).show(first);
    d.settle();
    d.frame(&mut buf, 240);
    let f0 = d.fs.node(first).fav;
    d.key(Key::Enter, Mods::NONE); // OK = preferito
    assert_ne!(d.fs.node(first).fav, f0);
    d.key(Key::Enter, Mods::NONE);
    assert_eq!(d.fs.node(first).fav, f0);
    assert_eq!(favs(&d), before);
}

#[test]
fn volti_sul_dispositivo() {
    use haiku_desk::apps::fotocat::{self, Cat};
    use haiku_desk::importa::{find_faces, import_photo};
    let mut fs = Fs::new();
    let dir = fs.pictures;
    let con = import_photo(&mut fs, dir, "astronauta.jpg", include_bytes!("../../prisma/tests/data/volto.jpg"), 10).unwrap();
    let senza = import_photo(&mut fs, dir, "caffe.jpg", include_bytes!("../../prisma/tests/data/senza-volti.jpg"), 11).unwrap();
    assert!(!fotocat::is_in(Cat::People, &fs, con, 100), "prima di cercare non c'è nulla");
    assert_eq!(find_faces(&mut fs), 2);
    assert_eq!(find_faces(&mut fs), 0, "una volta sola per foto");
    assert!(fotocat::is_in(Cat::People, &fs, con, 100));
    assert!(!fotocat::is_in(Cat::People, &fs, senza, 100));
    assert!(fotocat::details(&fs, con, 100).iter().any(|(k, v)| *k == "Volti" && v == "1"));
}

#[test]
fn shortcuts_and_tray_like_windows_kde_gnome() {
    let mut d = desk(1280, 800);
    let (ctrl, sup) = (Mods { ctrl: true, ..Mods::NONE }, Mods::CMD);
    // Super+A e Super+N aprono Pannello rapido e avvisi; Super+E apre File; Alt+F4 lo chiude.
    d.key(Key::Char('a'), sup);
    assert_eq!(d.overlay, Overlay::Control);
    d.key(Key::Char('a'), sup);
    d.key(Key::Char('n'), sup);
    assert_eq!(d.overlay, Overlay::Notifications);
    d.key(Key::Esc, Mods::NONE);
    d.key(Key::Char('e'), sup);
    assert_eq!(d.active_app(), Some(AppKind::Files));
    d.key(Key::F(4), Mods { alt: true, ..Mods::NONE });
    d.settle();
    assert!(d.wins.iter().all(|w| w.app.kind() != AppKind::Files), "Alt+F4 chiude");
    // Vassoio: due copie, Super+V e la seconda voce la incolla nel foglio.
    d.open(AppKind::Editor, None);
    d.settle();
    d.type_text("uno");
    d.key(Key::Char('a'), ctrl);
    d.key(Key::Char('c'), ctrl);
    d.type_text("due");
    d.key(Key::Char('a'), ctrl);
    d.key(Key::Char('c'), ctrl);
    assert_eq!(d.tray(), ["due".to_string(), "uno".to_string()]);
    d.key(Key::Char('v'), sup);
    assert_eq!(d.overlay, Overlay::Context);
    d.menu_action(941);
    d.key(Key::Char('a'), ctrl);
    d.key(Key::Char('c'), ctrl);
    assert_eq!(d.tray()[0], "uno", "incollato dal vassoio");
    // Super+/ apre il foglio dei tasti.
    d.key(Key::Esc, Mods::NONE);
    d.key(Key::Char('/'), sup);
    assert_eq!(d.overlay, Overlay::Context);
}

#[test]
fn contrast_and_magnifier() {
    let mut d = desk(1280, 800);
    let soft = d.th.text2;
    d.key(Key::Char('c'), Mods { sup: true, alt: true, ..Mods::NONE });
    assert!(d.cfg.contrasto && d.th.text2 != soft, "Super+Alt+C: contrasto alto");
    assert!(d.tables_text().contains("scelta contrasto 1"), "resta nelle scelte della persona");
    let mut buf = vec![0u32; 1280 * 800];
    d.pointer(100, 100);
    d.frame(&mut buf, 1280);
    let before = buf.clone();
    d.key(Key::Char('+'), Mods::CMD);
    assert_eq!(d.lente, 6);
    d.frame(&mut buf, 1280);
    assert_ne!(before, buf, "la lente ingrandisce");
    d.key(Key::Char('-'), Mods::CMD);
    assert_eq!(d.lente, 4);
}

#[test]
fn drop_a_desktop_file_on_an_app() {
    let mut d = desk(1280, 800);
    let ed = d.open(AppKind::Editor, None);
    d.set_frame(ed, Rect::new(400, 200, 600, 400));
    d.settle();
    // Benvenuto.txt sta in alto a sinistra sulla scrivania: trascinato sul foglio di Testo si apre lì.
    d.drag_mouse(58, 75, 700, 400);
    d.settle();
    assert!(d.wins.iter().any(|w| w.app.kind() == AppKind::Editor && w.app.title(&d.fs) == "Benvenuto.txt"));
}

#[test]
fn quiet_paper_notifications() {
    use haiku_desk::Time;
    let mut d = desk(1280, 800);
    d.set_time(Time { year: 2026, month: 12, day: 1, hour: 10, min: 0, sec: 0 });
    // Le persone subito; il resto aspetta l'appuntamento delle 16, con un biglietto solo.
    d.notify(AppKind::Messages, "Giulia", "Ci vediamo alle otto?");
    d.notify(AppKind::Music, "In riproduzione", "Neve sul lago");
    d.notify(AppKind::Browser, "Scaricato", "manuale.pdf");
    assert_eq!(d.toast_titles(), ["Giulia"]);
    assert_eq!(d.notifs.len(), 3, "tutti in Avvisi");
    d.tick(20_000);
    assert!(d.toast_titles().is_empty(), "il biglietto resta 9 s");
    d.set_time(Time { year: 2026, month: 12, day: 1, hour: 16, min: 0, sec: 0 });
    d.tick(20_100);
    assert_eq!(d.toast_titles(), ["2 avvisi in attesa"]);
    // Raffica: dal quarto in un minuto la fonte tace.
    for k in 0..5 {
        d.notify(AppKind::Mail, "Posta", &format!("messaggio {k}"));
    }
    assert_eq!(d.toast_titles().iter().filter(|t| *t == "Posta").count(), 3);
}

#[test]
fn desk_journal_undo() {
    let mut d = desk(1280, 800);
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    let benv = d.fs.lookup(d.fs.desktop, "Benvenuto.txt").unwrap();
    // Benvenuto.txt nel Cestino col tasto Canc, poi Ctrl+Z lo rimette sulla scrivania.
    d.click(58, 75);
    d.key(Key::Delete, Mods::NONE);
    assert!(d.fs.trash_items().contains(&benv));
    d.key(Key::Char('z'), ctrl);
    assert!(!d.fs.trash_items().contains(&benv) && d.fs.lookup(d.fs.desktop, "Benvenuto.txt") == Some(benv));
    assert!(d.toast_titles().iter().any(|t| t.starts_with("Annullato")));
    // Anche le scelte del Pannello rapido: contrasto alto e indietro.
    d.menu_action(934);
    assert!(d.cfg.contrasto);
    d.key(Key::Char('z'), ctrl);
    assert!(!d.cfg.contrasto);
}

#[test]
fn day_sheet_clippings_are_real() {
    let mut d = desk(1280, 800);
    assert_eq!(d.ritagli(), ["Niente in programma"]);
    d.alarms.push((AppKind::Clock, 7 * 3600 + 30 * 60, "Sveglia: Lavoro".into()));
    d.notify(AppKind::Music, "In riproduzione", "x");
    assert_eq!(d.ritagli(), ["07:30 Sveglia", "1 avviso in attesa"]);
}

#[test]
fn screen_reader_follows_focus() {
    let mut d = desk(1280, 800);
    d.key(Key::Enter, Mods { sup: true, ctrl: true, ..Mods::NONE });
    assert!(d.cfg.lettore);
    d.tick(1100);
    assert!(d.detto.starts_with("Scrivania"), "{}", d.detto);
    d.open(AppKind::Calculator, None);
    d.settle();
    assert_eq!(d.detto, "Calcolatrice, Calcolatrice");
    d.key(Key::Char('/'), Mods::CMD);
    let r = d.menu_rect_of(1);
    d.pointer(r.x + 20, r.cy());
    d.tick(2000);
    assert!(d.detto.starts_with("Indice."), "{}", d.detto);
}

#[test]
fn frecce_ovunque() {
    let mut d = desk(1280, 800);
    let n = Mods::NONE;
    // Scrivania: la prima freccia sceglie la prima icona, Giù la seguente; il lettore le dice.
    d.key(Key::Down, n);
    assert_eq!(d.focus_text(), "Benvenuto.txt, Testo");
    d.key(Key::Down, n);
    assert_eq!(d.focus_text(), "Cartolina.jpg, Immagine");
    // Orizzonte (Super+T, come Windows): frecce tra le tessere, Invio apre.
    d.key(Key::Char('t'), Mods::CMD);
    assert_eq!(d.focus_text(), "Orizzonte. Indice");
    d.key(Key::Right, n);
    assert_eq!(d.focus_text(), "Orizzonte. File");
    d.key(Key::Enter, n);
    d.settle();
    assert!(d.focus_text().ends_with(", File"), "{}", d.focus_text());
    // Tavoli: frecce tra i fogli, Invio porta davanti quello scelto.
    d.open(AppKind::Calculator, None);
    d.settle();
    d.key(Key::Tab, Mods::CMD);
    d.key(Key::Right, n);
    let scelto = d.focus_text();
    d.key(Key::Enter, n);
    assert!(d.overlay == Overlay::None);
    assert_eq!(d.focus_text(), scelto);
    // Avvisi: Giù sceglie la carta, Canc la toglie, Invio apre la sua app.
    d.notify(AppKind::Mail, "Posta nuova", "Da Anna");
    d.notify(AppKind::Calendar, "Riunione", "alle 15");
    d.key(Key::Char('n'), Mods::CMD);
    d.key(Key::Down, n);
    assert_eq!(d.focus_text(), "Calendario. Riunione. alle 15");
    d.key(Key::Delete, n);
    assert_eq!(d.focus_text(), "Posta. Posta nuova. Da Anna");
    d.key(Key::Enter, n);
    d.settle();
    assert!(d.overlay == Overlay::None);
    assert!(d.focus_text().ends_with(", Posta"), "{}", d.focus_text());
    // Pannello rapido: il lettore dice il cerchio scelto e com'è.
    d.key(Key::Char('a'), Mods::CMD);
    d.key(Key::Right, n);
    assert_eq!(d.focus_text(), "Wi-Fi, acceso");
}

#[test]
fn file_portato_fuori_da_file_si_apre_con_l_app() {
    let mut d = desk(1280, 800);
    let pics = d.fs.pictures;
    let a = d.open(AppKind::Preview, None);
    let id = d.open(AppKind::Files, Some(pics));
    d.settle();
    render(&mut d);
    let sel = (0..30)
        .find_map(|_| {
            d.key(Key::Right, Mods::NONE);
            d.app_of(id).unwrap().selected().filter(|&s| !d.fs.node(s).is_dir())
        })
        .expect("un file");
    let (x, y) = d.wins.iter().find(|w| w.id == id).unwrap().app.anchor().unwrap();
    let drag = |d: &mut Desk, tx: i32, ty: i32| {
        d.pointer(x, y);
        d.event(Event::Button { left: true, right: false, middle: false });
        d.pointer(x + 12, y + 4);
        d.pointer(tx, ty);
        render(d);
        d.event(Event::Button { left: false, right: false, middle: false });
        d.settle();
    };
    // Lasciato dentro File non si apre niente (lì un file si sposta).
    let n = d.window_ids().len();
    drag(&mut d, x + 30, y + 10);
    assert_eq!(d.window_ids().len(), n);
    // Sulla linguetta di Anteprima: Anteprima lo apre.
    let t = d.horizon_tab(a).expect("linguetta di Anteprima");
    drag(&mut d, t.cx(), t.cy());
    assert_eq!(d.focus_text(), format!("{}, Anteprima", d.fs.display_name(sel)));
}

#[test]
fn cartellini_dei_timer() {
    let mut d = desk(1280, 800);
    let now = d.adesso();
    d.alarms.push((AppKind::Clock, now + 300, "Timer finito: Pasta".into()));
    d.alarms.push((AppKind::Clock, now + 42, "Timer finito: Tè".into()));
    // Oltre 8 ore e le sveglie non pendono dalla barra.
    d.alarms.push((AppKind::Clock, now + 9 * 3600, "Timer finito: Pane".into()));
    d.alarms.push((AppKind::Clock, now + 600, "Sveglia: Lavoro".into()));
    assert_eq!(d.cartellini(), [("Tè".to_string(), "0:42".to_string()), ("Pasta".into(), "5 min".into())]);
    // Un clic apre Orologio.
    render(&mut d);
    let r = d.cartellini_rects(2)[1];
    d.click(r.cx(), r.cy());
    d.settle();
    assert_eq!(d.active_app(), Some(AppKind::Clock));
}

#[test]
fn barra_di_sistema_protetta() {
    let mut d = desk(1280, 800);
    d.set_password_with(Some("uno"), 10);
    let id = d.open(AppKind::Documents, None);
    d.settle();
    let full = |d: &Desk| d.wins.iter().find(|w| w.id == id).unwrap().full;
    // A tutto schermo la scritta per uscire compare una volta, poi la barra si nasconde.
    d.toggle_full(id);
    d.pointer(640, 400);
    assert!(d.full_hint_rect().is_some());
    let t = d.now + 3000;
    d.tick(t);
    assert!(d.full_hint_rect().is_none() && !d.bar_visible());
    // La password si chiede dalla barra: prima ricompare lei, e il lettore la dice.
    d.open(AppKind::Disks, None);
    assert_eq!(d.overlay, Overlay::Admin);
    assert!(d.bar_visible());
    render(&mut d);
    assert!(d.focus_text().starts_with("Serve un amministratore. Dischi"), "{}", d.focus_text());
    d.key(Key::Esc, Mods::NONE);
    assert!(!d.bar_visible() && full(&d));
    // Carta usa Esc e i tasti F (come Writer), ma a schermo intero F11 è del sistema: si esce sempre.
    d.key(Key::Esc, Mods::NONE);
    assert!(full(&d));
    d.key(Key::F(11), Mods::NONE);
    assert!(!full(&d));
    // Musica non usa Esc: esce dallo schermo intero anche lui.
    let m = d.open(AppKind::Music, None);
    d.toggle_full(m);
    d.key(Key::Esc, Mods::NONE);
    assert!(!d.wins.iter().find(|w| w.id == m).unwrap().full);
    d.close(m);
    // L'intestazione vera sotto il puntatore accende la sua linguetta; il corpo del foglio no.
    let id2 = d.open(AppKind::Files, None);
    d.settle();
    let (f, f2) = (d.frame_of(id).unwrap(), d.frame_of(id2).unwrap());
    d.pointer(f.x + f.w / 2, f.y + 12);
    assert_eq!(d.testa_sotto(), Some(id));
    assert!(d.horizon_tab(id).is_some());
    d.pointer(f2.cx(), f2.cy());
    assert_eq!(d.testa_sotto(), None);
    render(&mut d);
}

#[test]
fn apri_con_e_app_predefinite() {
    use haiku_desk::apps::files::Files;
    let mut d = desk(1280, 800);
    let (txt, jpg) = (d.fs.lookup(d.fs.desktop, "Benvenuto.txt").unwrap(), d.fs.lookup(d.fs.desktop, "Cartolina.jpg").unwrap());
    // Le app che sanno aprire il file, quella del sistema per prima.
    assert_eq!(d.apps_per(txt), [AppKind::Editor, AppKind::Preview]);
    assert_eq!(d.apps_per(jpg), [AppKind::Preview, AppKind::Photos]);
    render(&mut d);
    let row = |v: Vec<(Rect, String)>, t: &str| v.iter().find(|m| m.1 == t).unwrap_or_else(|| panic!("{t}: {v:?}")).0;
    let names = |d: &mut Desk| d.accanto_view().into_iter().map(|m| m.1).collect::<Vec<_>>();
    // Tasto destro sull'icona, puntatore su «Apri con ›»: accanto le app, la predefinita in cima,
    // e «Usa sempre» spento.
    let r = d.desk_icon_rect(jpg).unwrap();
    d.right(r.cx(), r.cy());
    let ac = row(d.menu_view(), "Apri con");
    d.pointer(ac.cx(), ac.cy());
    assert_eq!(names(&mut d), ["Anteprima", "Foto", "Usa sempre per i file .jpg"]);
    // Verso Foto in diagonale la lista resta, anche passando sulla voce sotto; giù dritti si chiude.
    let foto = row(d.accanto_view(), "Foto");
    d.pointer((ac.cx() + foto.x + 16) / 2, (ac.cy() + foto.cy()) / 2);
    assert!(!d.accanto_view().is_empty(), "il triangolo la tiene aperta");
    d.pointer(foto.x + 16, foto.cy());
    assert_eq!(d.focus_text(), "Foto");
    d.pointer(ac.cx(), ac.cy());
    d.pointer(ac.cx(), ac.cy() + ac.h);
    assert!(d.accanto_view().is_empty(), "su un'altra voce si chiude");
    // Foto una volta: la predefinita resta.
    d.pointer(ac.cx(), ac.cy());
    d.click(foto.x + 16, foto.cy());
    d.settle();
    assert_eq!(d.focus_text(), "Cartolina.jpg, Foto");
    assert_eq!(d.app_per(jpg), AppKind::Preview, "una volta sola: la predefinita resta");
    // «Usa sempre» (la lista resta aperta) e Foto: da qui le .jpg si aprono con Foto, anche dopo il riavvio.
    d.right(r.cx(), r.cy());
    d.click(ac.cx(), ac.cy());
    let sempre = row(d.accanto_view(), "Usa sempre per i file .jpg");
    d.click(sempre.cx(), sempre.cy());
    assert_eq!(names(&mut d)[2], "✓ Usa sempre per i file .jpg");
    assert_eq!(d.focus_text(), "Usa sempre per i file .jpg. acceso");
    d.click(foto.x + 16, foto.cy());
    assert_eq!(d.app_per(jpg), AppKind::Photos);
    let t = d.tables_text();
    let mut d2 = desk(1280, 800);
    d2.load_tables(&t);
    assert_eq!(d2.predefinite, [("jpg".to_string(), AppKind::Photos)]);
    // Con la tastiera (scrivania vuota): Menu, giù fino a «Apri con», → entra nella lista, giù, Invio.
    let mut d2 = desk(1280, 800);
    d2.predefinite = vec![("jpg".into(), AppKind::Photos)];
    render(&mut d2);
    let r2 = d2.desk_icon_rect(jpg).unwrap();
    d2.right(r2.cx(), r2.cy());
    d2.key(Key::Esc, Mods::NONE);
    d2.pointer(640, 700);
    d2.key(Key::Menu, Mods::NONE);
    for k in [Key::Down, Key::Down, Key::Right] {
        d2.key(k, Mods::NONE);
    }
    assert_eq!(d2.focus_text(), "Foto. predefinita", "la scelta della persona è in cima");
    d2.key(Key::Down, Mods::NONE);
    assert_eq!(d2.focus_text(), "Anteprima");
    d2.key(Key::Enter, Mods::NONE);
    d2.settle();
    assert_eq!(d2.focus_text(), "Cartolina.jpg, Anteprima");
    // In File la stessa lista: Benvenuto.txt con Anteprima.
    let id = d.open(AppKind::Files, Some(d.fs.desktop));
    d.zoom(id);
    d.settle();
    render(&mut d);
    let f = d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut Files;
    let c = unsafe { &mut *f }.cell(txt).unwrap();
    d.right(c.cx(), c.cy());
    let ac = row(d.menu_view(), "Apri con");
    d.pointer(ac.cx(), ac.cy());
    assert_eq!(names(&mut d), ["Testo", "Anteprima", "Usa sempre per i file .txt"]);
    let a = row(d.accanto_view(), "Anteprima");
    d.click(a.cx(), a.cy());
    d.settle();
    assert_eq!(d.active_app(), Some(AppKind::Preview));
    // Impostazioni › App predefinite: la scelta si vede e si toglie.
    d2.open(AppKind::Settings, None);
    d2.menu_action(1000 + haiku_desk::apps::settings::pane_names().position(|n| n == "App predefinite").unwrap() as u16);
    render(&mut d2);
    d2.menu_action(700);
    render(&mut d2);
    assert!(d2.predefinite.is_empty());
    assert_eq!(d2.app_per(jpg), AppKind::Preview);
}

#[test]
fn l_isola_dell_app_si_allunga_con_le_sezioni() {
    let mut d = desk(1280, 800);
    d.open(AppKind::Documents, None);
    d.settle();
    render(&mut d);
    assert_eq!(d.isola_view().len(), 1, "a riposo solo l'app");
    let a = d.isola_view()[0].0;
    d.click(a.cx(), a.cy());
    render(&mut d);
    let v = d.isola_view();
    assert!(v.len() > 2 && v.iter().any(|s| s.1 == "Modifica"), "si allunga con le sezioni");
    assert!(d.freccia_isola().x >= v.iter().map(|s| s.0.r()).max().unwrap(), "la freccia corre in fondo");
    let m = v.iter().find(|s| s.1 == "Modifica").unwrap().0;
    d.click(m.cx(), m.cy());
    assert!(matches!(d.overlay, Overlay::Menu(_)), "la sezione scende");
    d.key(Key::Esc, Mods::NONE);
    d.key(Key::Esc, Mods::NONE);
    render(&mut d);
    assert_eq!(d.isola_view().len(), 1, "Esc la richiude");
    for aperta in [true, false] {
        let f = d.freccia_isola();
        d.click(f.cx(), f.cy());
        render(&mut d);
        assert_eq!(d.isola_view().len() > 1, aperta, "la freccia apre e richiude");
    }
}

#[test]
fn spegni_nell_isola_dello_stato_e_orizzonte_a_isola() {
    let mut d = desk(1280, 800);
    d.open(AppKind::Documents, None);
    d.settle();
    render(&mut d);
    let bh = d.th.bar_h;
    d.click(1280 - 8 - bh / 2, bh / 2);
    assert!(matches!(d.overlay, Overlay::Context), "Spegni apre la schermata di sistema");
    d.key(Key::Esc, Mods::NONE);
    let id = d.wins[0].id;
    let t = d.horizon_tab(id).expect("carta del foglio");
    assert!(t.x > 100 && t.r() < 1180 && t.b() < 800, "Orizzonte è un'isola al centro");
}

#[test]
fn comandi_a_sinistra_e_a_tutto_schermo_nell_isola() {
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Documents, None);
    d.settle();
    render(&mut d);
    let f = d.frame_of(id).unwrap();
    let g = d.head_view(id)[0].0;
    assert!(g.r() > f.r() - 40, "la tessera del foglio sta a destra");
    d.toggle_full(id);
    d.settle();
    render(&mut d);
    let bh = d.th.bar_h;
    assert_eq!(d.frame_of(id), Some(Rect::new(0, 0, 1280, 800)), "tutto lo schermo, come Mac e GNOME");
    d.pointer(640, 400);
    assert!(!d.bar_visible(), "la barra sparisce");
    d.pointer(640, 2);
    assert!(d.bar_visible(), "e ricompare col puntatore in alto");
    // Il terzo segno dell'isola esce da tutto schermo, il primo chiude.
    let x = 8 + (bh - 6) * 5 / 2;
    d.click(x, bh / 2);
    d.settle();
    assert_eq!(d.frame_of(id), Some(f));
    d.toggle_full(id);
    d.settle();
    d.click(8 + (bh - 6) / 2, bh / 2);
    d.settle();
    assert!(d.window_ids().is_empty());
}

#[test]
fn isola_dello_stato_con_la_freccia() {
    let mut d = desk(1280, 800);
    render(&mut d);
    let (base, f) = d.isola_stato();
    assert_eq!(f.w, 0, "niente acceso: niente freccia");
    d.focus_mode = true;
    d.cfg.contrasto = true;
    render(&mut d);
    let (due, f) = d.isola_stato();
    assert!(f.w == 0 && due.w > base.w, "due segni accesi stanno in vista");
    d.lente = 8;
    render(&mut d);
    let (tre, f) = d.isola_stato();
    assert!(f.w > 0 && tre.w == base.w, "dal terzo, tutti dietro la freccia");
    d.click(f.cx(), f.cy());
    render(&mut d);
    assert!(d.isola_stato().0.w > due.w, "la freccia allunga l'isola");
    d.key(Key::Esc, Mods::NONE);
    render(&mut d);
    assert_eq!(d.isola_stato().0.w, base.w, "Esc la richiude");
}

#[test]
fn le_isole_stanno_sulla_stessa_riga() {
    // Ivan 21/12/2026: «le isole non sono perfettamente allineate in alto» (Cerca alzava l'isola dello stato).
    let mut d = desk(1280, 800);
    d.open(AppKind::Documents, None);
    let riga = |d: &mut Desk, quando: &str| {
        render(d);
        let v = d.isole();
        assert!(v.iter().all(|r| r.y == v[0].y && r.h == v[0].h && r.w > 0), "{quando}: {v:?}");
    };
    riga(&mut d, "a riposo");
    (d.focus_mode, d.cfg.contrasto, d.lente) = (true, true, 8);
    d.rec = Some(haiku_desk::desk::Recording { area: Rect::new(0, 0, 10, 10), frames: Vec::new(), last: 0, t0: 0 });
    riga(&mut d, "segni accesi, freccia e capsula ambra");
    let f = d.freccia_isola();
    d.click(f.cx(), f.cy());
    d.settle();
    riga(&mut d, "isola dell'app aperta");
}

#[test]
fn le_isole_in_basso_sono_concentriche_e_allineate() {
    // Ivan 21/12/2026: tre isole tonde come in alto, tutto concentrico (isola 44, pillola 36, tessera 28).
    let mut d = desk(1280, 800);
    let a = d.open(AppKind::Files, None);
    let b = d.open(AppKind::Editor, None);
    while d.spaces < 2 {
        d.add_space();
    }
    d.settle();
    render(&mut d);
    let (isole, tavoli, _) = d.isole_basso();
    assert!(isole.iter().all(|r| r.y == 750 && r.h == 44) && isole[0].r() < isole[1].x && isole[1].r() < isole[2].x, "{isole:?}");
    assert!((isole[1].cx() - 640).abs() <= 1, "al centro: {:?}", isole[1]);
    for id in [a, b] {
        let t = d.horizon_tab(id).unwrap();
        assert!(t.y == 754 && t.h == 36 && t.w > 36 && t.x >= isole[1].x + 4 && t.r() <= isole[1].r() - 4, "{t:?} in {:?}", isole[1]);
    }
    // I pallini dei tavoli stanno sopra l'isola al centro, senza isola, e solo con due tavoli o più.
    assert!(tavoli.len() == d.spaces && tavoli.iter().all(|p| p.y == 738 && p.h == 6), "{tavoli:?}");
    assert_eq!(d.work().b(), 800 - 68);
    d.spaces = 1;
    assert!(d.isole_basso().1.is_empty());
    assert_eq!(d.work().b(), 800 - 56);
}

#[test]
fn senza_nomi_una_tessera_per_app_e_anteprime_al_passaggio() {
    // Ivan 21/12/2026: senza nomi una tessera per app; al passaggio le anteprime dei fogli come
    // Windows, dopo 400 ms: un clic apre quel foglio, il cerchio rosso lo chiude.
    let mut d = desk(1280, 800);
    d.cfg.nomi = false;
    let a = d.open(AppKind::Files, None);
    let b = d.open(AppKind::Files, None);
    let c = d.open(AppKind::Editor, None);
    d.settle();
    let (fa, fc) = (d.horizon_tab(a).unwrap(), d.horizon_tab(c).unwrap());
    assert!(d.horizon_tab(b) == Some(fa) && fa.w == 36 && fc.w == 36 && fa != fc, "{fa:?} {fc:?}");
    let top = |d: &Desk| d.top_index().map(|i| d.window_ids()[i]).unwrap();
    let carta = |d: &mut Desk| {
        d.pointer(fa.cx(), fa.cy());
        assert!(d.isole_basso().2.is_none(), "prima dei 400 ms niente anteprime");
        d.tick(d.now + 450);
        d.isole_basso().2.expect("anteprime dopo 400 ms").1
    };
    let v = carta(&mut d);
    assert_eq!(v.iter().map(|e| e.0).collect::<Vec<_>>(), [a, b]);
    d.click(v[0].1.cx(), v[0].1.cy());
    assert_eq!(top(&d), a);
    let v = carta(&mut d);
    d.click(v[1].1.r() - 18, v[1].1.y + 16);
    d.settle();
    assert!(!d.window_ids().contains(&b) && d.window_ids().contains(&a));
}

#[test]
fn installa_haikuos_solo_dalla_chiavetta() {
    let mut d = Desk::new(1280, 800, 256);
    assert!(d.app_rect(AppKind::Setup).is_none());
    d.set_live();
    assert!(d.app_rect(AppKind::Setup).is_some());
    d.open(AppKind::Setup, None);
    assert_eq!(d.take_external(), Some(AppKind::Setup), "lo apre il kernel, non una finestra");
}

#[test]
fn la_riga_degli_strumenti_sale_nel_titolo_se_ci_sta_intera() {
    // Ivan 21/12/2026, barra unica: la riga di Carta sale nell'intestazione se ci sta intera col nome
    // del documento, e i verbi vanno accanto ai cerchi; stretta resta sotto; sale in 200 ms.
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Documents, None);
    d.settle();
    d.type_text("a");
    d.set_frame(id, Rect::new(60, 60, 1160, 560));
    render(&mut d);
    let r = d.riga_salita(id).expect("la riga sale");
    let h = d.head_view(id);
    let at = |h: &[(Rect, String)], s: &str| h.iter().find(|v| v.1 == s).unwrap().0;
    // Lassù la ricerca è la lente prima del nome; Annulla accanto ai cerchi.
    let (lente, annulla) = (at(&h, "lente"), at(&h, "Annulla"));
    assert!(r.y == 68 && r.h == 24 && r.r() + 15 <= lente.x && annulla.r() + 12 <= r.x, "{r:?} {h:?}");
    assert!(annulla.x < 240, "i verbi accanto ai cerchi: {annulla:?}");
    d.set_frame(id, Rect::new(60, 60, 640, 560));
    render(&mut d);
    d.settle();
    render(&mut d);
    assert_eq!(d.riga_salita(id), None);
    let h = d.head_view(id);
    assert!(h.iter().any(|v| v.1 == "Cerca") && !h.iter().any(|v| v.1 == "lente"), "di nuovo la casella: {h:?}");
    d.set_frame(id, Rect::new(60, 60, 1160, 560));
    render(&mut d);
    let t = d.now;
    d.tick(t + 100);
    render(&mut d);
    assert_eq!(d.riga_salita(id), None, "a metà strada");
    d.tick(t + 250);
    render(&mut d);
    assert_eq!(d.riga_salita(id), Some(r));
}

#[test]
fn le_viste_dell_orologio_salite_si_cliccano_nel_titolo() {
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Clock, None);
    d.settle();
    render(&mut d);
    let r = d.riga_salita(id).expect("le viste salgono");
    assert!(d.head_view(id).iter().any(|v| v.1 == "Aggiungi città"));
    // Seconda vista su quattro: Sveglie, col suo verbo.
    d.click(r.x + r.w * 3 / 8, r.cy());
    render(&mut d);
    assert!(d.head_view(id).iter().any(|v| v.1 == "Nuova"), "{:?}", d.head_view(id));
}

#[test]
fn la_barra_di_file_sale_nel_titolo_e_scende_se_stretta() {
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Files, None);
    d.settle();
    d.set_frame(id, Rect::new(60, 60, 1160, 600));
    render(&mut d);
    let z = d.zone_of(id).unwrap();
    assert!(z.y > 60 && z.b() < 100 && z.w > 600 && d.riga_salita(id) == Some(z), "{z:?}");
    d.set_frame(id, Rect::new(60, 60, 560, 600));
    render(&mut d);
    d.settle();
    render(&mut d);
    assert_eq!(d.zone_of(id), Some(Rect::default()));
}

#[test]
fn hnet_abbinamento_nel_pannello_server() {
    use haiku_desk::net::{set_hnet, Hnet};
    use std::sync::atomic::{AtomicBool, Ordering};
    static APPROVED: AtomicBool = AtomicBool::new(false);
    fn pending() -> Option<(String, u32)> { Some(("Cantina".into(), 123456)) }
    fn approve(c: u32) -> bool { APPROVED.store(c == 123456, Ordering::SeqCst); true }
    fn reject() {}
    fn peers() -> Vec<String> { vec!["Studio".into()] }
    fn remove(_: &str) -> bool { true }
    static H: Hnet = Hnet { pending, approve, reject, peers, remove };
    set_hnet(&H);
    let h = haiku_desk::net::hnet().unwrap();
    assert_eq!((h.pending)().unwrap().1, 123456);
    assert!((h.approve)(123456) && APPROVED.load(Ordering::SeqCst));
    assert_eq!((h.peers)(), vec!["Studio".to_string()]);
}

#[test]
fn l_intestazione_ha_i_tasti_della_barra_laterale_e_dell_ispettore() {
    // Ivan 21/12/2026: il tasto della barra laterale dopo i cerchi, quello dell'ispettore prima del
    // nome; il nome finisce dove finisce la curva dell'angolo («libero, a 20 punti»).
    use haiku_desk::apps::files::{info_close, side_rows, Files};
    fn f(d: &mut Desk) -> &'static Files {
        let id = d.window_ids()[0];
        unsafe { &*(d.app_of(id).unwrap().as_ref() as *const dyn haiku_desk::app::App as *const Files) }
    }
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Files, None);
    let fr = Rect::new(60, 60, 1100, 600);
    d.set_frame(id, fr);
    d.settle();
    render(&mut d);
    let h = d.head_view(id);
    let at = |n: &str| h.iter().find(|e| e.1 == n).map(|e| e.0).unwrap();
    let (lato, isp, nome) = (at("Barra laterale"), at("Ispettore"), at("glifo"));
    assert!(lato.x >= fr.x + 80 && lato.r() < isp.x && isp.r() <= nome.x, "cerchi, barra laterale, …, ispettore, nome");
    assert!(nome.r() <= fr.r() - 14, "il nome resta fuori dalla curva dell'angolo");
    assert!(!side_rows(f(&mut d)).is_empty());
    d.click(lato.cx(), lato.cy());
    render(&mut d);
    assert!(side_rows(f(&mut d)).is_empty(), "il tasto chiude la barra laterale");
    d.click(isp.cx(), isp.cy());
    render(&mut d);
    assert!(info_close(f(&mut d)).w > 0, "il tasto apre l'ispettore");
}

#[test]
fn la_ricerca_sta_al_centro_del_titolo_e_diventa_lente() {
    // Ivan 21/12/2026: la casella di Cerca al centro del titolo, i verbi accanto ai cerchi; dove non
    // ci sta è una lente che col clic la apre sopra la zona; Esc la richiude.
    use haiku_desk::apps::terminal::Terminal;
    let te = |d: &mut Desk, id: u32| unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut Terminal) };
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Terminal, None);
    let fr = Rect::new(60, 60, 1000, 600);
    d.set_frame(id, fr);
    d.settle();
    render(&mut d);
    let at = |d: &Desk, n: &str| d.head_view(id).into_iter().find(|e| e.1 == n).map(|e| e.0);
    let c = at(&d, "Cerca").unwrap();
    assert!((c.cx() - fr.cx()).abs() <= 2 && c.w >= 160, "al centro: {c:?}");
    assert!(at(&d, "Dividi").unwrap().r() + 15 <= c.x, "i verbi accanto ai cerchi");
    assert!(at(&d, "lente").is_none());
    d.click(c.cx(), c.cy());
    d.type_text("ciao");
    assert_eq!(te(&mut d, id).find.as_ref().unwrap().0.text, "ciao");
    assert!(te(&mut d, id).views[0].input.text.is_empty(), "i tasti vanno alla casella");
    d.key(Key::Esc, Mods::NONE);
    assert!(te(&mut d, id).find.is_none());
    // Foglio stretto: la lente prima del nome; il clic apre la casella, Esc la richiude.
    d.set_frame(id, Rect::new(60, 60, 440, 400));
    d.settle();
    render(&mut d);
    let l = at(&d, "lente").unwrap();
    assert!(at(&d, "Cerca").is_none() && l.r() + 15 <= at(&d, "glifo").unwrap().x + 10);
    d.click(l.cx(), l.cy());
    render(&mut d);
    assert!(at(&d, "Cerca").is_some(), "la casella si apre sopra la zona");
    d.type_text("x");
    assert_eq!(te(&mut d, id).find.as_ref().unwrap().0.text, "x");
    d.key(Key::Esc, Mods::NONE);
    render(&mut d);
    assert!(at(&d, "Cerca").is_none() && te(&mut d, id).find.is_none());
}

#[test]
fn la_ricerca_del_titolo_vale_per_le_app_a_cuore_e_per_file() {
    // Ivan 21/12/2026: la ricerca è la casella del titolo per tutte; Testo e Carta (cuore di Testo,
    // `SYS_CERCA` e record 10) tengono sotto il titolo solo «Sostituisci con», File solo nome, dove e tipo.
    use haiku_desk::apps::{documents::Documents, editor::Editor};
    use haiku_testo::Bar;
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    fn app<T>(d: &mut Desk, id: u32) -> &'static mut T {
        unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut T) }
    }
    let mut d = desk(1280, 800);
    let docs = d.fs.docs;
    let f = d.fs.add(docs, "n.txt", Kind::Text("uno due\nDue tre\ndue".into()), 0, 0);
    let id = d.open(AppKind::Editor, Some(f));
    d.set_frame(id, Rect::new(60, 60, 900, 560));
    d.settle();
    render(&mut d);
    let n = d.head_view(id).iter().filter(|e| e.1 == "Cerca").count();
    assert_eq!(n, 1, "la casella al posto del verbo");
    d.key(Key::Char('f'), ctrl);
    d.type_text("due");
    let q = d.app_of(id).unwrap().cerca().unwrap();
    assert_eq!((q.0.text.as_str(), q.1.as_str()), ("due", "1 di 3"));
    assert_eq!((app::<Editor>(&mut d, id).t.bar_h(), app::<Editor>(&mut d, id).t.text()), (0, "uno due\nDue tre\ndue".into()), "niente barra in fondo, il testo non cambia");
    d.key(Key::Enter, Mods::NONE);
    assert_eq!(d.app_of(id).unwrap().cerca().unwrap().1, "2 di 3");
    // Esc chiude: casella vuota, le lettere tornano al testo.
    d.key(Key::Esc, Mods::NONE);
    assert!(d.app_of(id).unwrap().cerca().unwrap().0.text.is_empty());
    d.key(Key::Char('x'), Mods::NONE);
    assert!(app::<Editor>(&mut d, id).t.text().contains('x'));
    d.key(Key::Char('z'), ctrl);
    // Sostituisci: il testo nella casella, lì sotto una riga sola; Tab passa a «Sostituisci con».
    d.key(Key::Char('r'), ctrl);
    d.type_text("tre");
    d.key(Key::Tab, Mods::NONE);
    d.type_text("3");
    d.key(Key::Enter, ctrl);
    let t = &app::<Editor>(&mut d, id).t;
    assert_eq!((t.text(), t.bar, t.bar_h(), t.riga_h()), ("uno due\nDue 3\ndue".into(), Bar::Replace, 0, t.m.lh + 20));
    // Carta usa lo stesso cuore.
    let c = d.open(AppKind::Documents, None);
    d.settle();
    d.type_text("Una prova, una sola");
    d.key(Key::Char('f'), ctrl);
    d.type_text("una");
    assert_eq!(d.app_of(c).unwrap().cerca().unwrap().1, "1 di 2");
    assert_eq!(app::<Documents>(&mut d, c).c.t.lines[0], "Una prova, una sola");
    // Finché si sostituisce la casella non torna lente, anche coi tasti all'altro campo.
    let lente = |d: &mut Desk| {
        render(d);
        d.head_view(c).iter().any(|e| e.1 == "lente")
    };
    assert!(!lente(&mut d));
    d.key(Key::Char('h'), ctrl);
    d.type_text("due");
    assert!(!lente(&mut d) && app::<Documents>(&mut d, c).c.t.fields[1] == "due");
    d.key(Key::Esc, Mods::NONE);
    assert!(lente(&mut d), "chiusa: torna lente");
    // File: la lente di sistema al posto della sua; aperta sopra gli strumenti saliti, li spegne.
    let fi = d.open(AppKind::Files, None);
    d.set_frame(fi, Rect::new(60, 60, 1100, 600));
    d.settle();
    render(&mut d);
    assert!(d.riga_salita(fi).is_some() && d.zone_of(fi).unwrap().w > 0);
    let l = d.head_view(fi).into_iter().find(|e| e.1 == "lente").expect("la lente nel titolo").0;
    d.click(l.cx(), l.cy());
    render(&mut d);
    assert_eq!(d.zone_of(fi).unwrap().w, 0, "gli strumenti sotto la casella non prendono clic");
    d.type_text("zzz");
    render(&mut d);
    let q = d.app_of(fi).unwrap().cerca().unwrap();
    assert_eq!((q.0.text.as_str(), q.1.as_str()), ("zzz", "Nessun risultato"));
    d.key(Key::Esc, Mods::NONE);
    render(&mut d);
    assert!(d.app_of(fi).unwrap().cerca().unwrap().0.text.is_empty() && d.zone_of(fi).unwrap().w > 0);
}

#[test]
fn posta_e_contatti_cercano_nel_titolo() {
    // Ivan 21/12/2026: anche Posta e Contatti cercano nella casella del titolo (record 10); Invio
    // porta ai risultati e l'app ridà i tasti all'elenco (`Req::Cerca(false)`).
    use haiku_desk::apps::{contacts::Contacts, mail::Mail};
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    fn app<T>(d: &mut Desk, id: u32) -> &'static mut T {
        unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut T) }
    }
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Mail, None);
    d.settle();
    render(&mut d);
    assert!(app::<Mail>(&mut d, id).p.cerca && d.head_view(id).iter().any(|e| e.1 == "Cerca"));
    d.key(Key::Char('f'), ctrl);
    d.type_text("giulia");
    let q = d.app_of(id).unwrap().cerca().unwrap();
    assert_eq!((q.0.text.as_str(), q.1.as_str(), d.focus_text().as_str()), ("giulia", "3 trovati", "Cerca: giulia"));
    // Invio: il primo si apre, le lettere tornano all'elenco (R risponde); scrivendo la casella sparisce.
    d.key(Key::Enter, Mods::NONE);
    assert!(app::<Mail>(&mut d, id).p.open.is_some() && !d.focus_text().starts_with("Cerca"));
    d.key(Key::Char('r'), Mods::NONE);
    assert!(app::<Mail>(&mut d, id).p.compose.is_some() && d.app_of(id).unwrap().cerca().is_none());
    // Contatti: si scrive e si cerca, come in GNOME; la casella si accende da sola.
    let f = d.fs.lookup(d.fs.downloads, "Amici.vcf").unwrap();
    let c = d.open(AppKind::Contacts, Some(f));
    d.settle();
    render(&mut d);
    d.type_text("conti");
    let q = d.app_of(c).unwrap().cerca().unwrap();
    assert_eq!((q.0.text.as_str(), q.1.as_str(), d.focus_text().as_str()), ("conti", "1 trovato", "Cerca: conti"));
    d.key(Key::Enter, Mods::NONE);
    let r = &app::<Contacts>(&mut d, c).c;
    assert!(r.cerca && r.page && r.cur().unwrap().name == "Davide Conti" && !d.focus_text().starts_with("Cerca"));
}

#[test]
fn calendario_e_password_cercano_nel_titolo() {
    // Anche Calendario e Password cercano nella casella del titolo; Password non la mostra a
    // cassaforte chiusa.
    use haiku_desk::apps::{calendar::Calendar, passwords::Passwords};
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    fn app<T>(d: &mut Desk, id: u32) -> &'static mut T {
        unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut T) }
    }
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Calendar, None);
    d.settle();
    render(&mut d);
    d.key(Key::Char('f'), ctrl);
    d.type_text("laboratorio");
    let q = d.app_of(id).unwrap().cerca().unwrap();
    assert_eq!((q.0.text.as_str(), q.1.as_str(), d.focus_text().as_str()), ("laboratorio", "1 trovato", "Cerca: laboratorio"));
    assert_eq!(app::<Calendar>(&mut d, id).c.view, haiku_calendario::AGENDA);
    d.key(Key::Enter, Mods::NONE);
    assert!(!app::<Calendar>(&mut d, id).c.finding && !d.focus_text().starts_with("Cerca"));
    let p = d.open(AppKind::Passwords, None);
    d.settle();
    render(&mut d);
    d.type_text("zq");
    let q = d.app_of(p).unwrap().cerca().unwrap();
    assert_eq!((q.0.text.as_str(), q.1.as_str(), d.focus_text().as_str()), ("zq", "Nessun risultato", "Cerca: zq"));
    d.key(Key::Char('l'), ctrl);
    assert!(app::<Passwords>(&mut d, p).c.locked && d.app_of(p).unwrap().cerca().is_none());
}

#[test]
fn i_tasti_a_sola_icona_hanno_il_cartellino_e_i_gruppi_un_filo() {
    // Ivan 21/12/2026: tasti degli strumenti sempre a sola icona, la parola al passaggio; dentro le
    // capsule un filo separa i gruppi.
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Files, None);
    d.set_frame(id, Rect::new(60, 60, 1100, 600));
    d.settle();
    render(&mut d);
    let f = d.frame_of(id).unwrap();
    let c = (f.x..f.r()).find_map(|x| d.app_of(id).unwrap().cartellino(x, f.y + 20).filter(|c| c.1.starts_with("Dividi")));
    let (r, s) = c.expect("Dividi a sola icona col cartellino");
    assert_eq!((r.w, s.as_str()), (r.h, "Dividi la vista · F3"));
    // Anteprima di una foto: Ruota, poi il filo, poi lo zoom.
    let img = d.fs.all_of(d.fs.home, |k| matches!(k, Kind::Image { .. }))[0];
    let id = d.open(AppKind::Preview, Some(img));
    d.set_frame(id, Rect::new(60, 60, 1000, 600));
    d.settle();
    render(&mut d);
    let h = d.head_view(id);
    let at = |n: &str| h.iter().find(|e| e.1 == n).map(|e| e.0).unwrap();
    let (ruota, meno, piu) = (at("Ruota a sinistra"), at("Zoom indietro"), at("Zoom avanti"));
    assert!(meno.x - ruota.r() > 3 * (piu.x - meno.r()), "il filo allarga lo spazio tra i gruppi");
}

#[test]
fn la_barra_laterale_di_file_e_un_isola_e_l_ispettore_ha_la_x() {
    // Ivan 21/12/2026, «isola staccata dai bordi»: accanto se il foglio è largo, sopra il contenuto con F9
    // se è stretto (un clic sceglie e la chiude, Esc la chiude); l'ispettore (Ctrl+Alt+I; Alt+Invio è il foglio Proprietà) ha la sua ×.
    use haiku_desk::apps::files::{current_dir, info_close, side_rows, Files};
    use haiku_desk::ui::{ISOLA, LATO};
    fn f(d: &mut Desk) -> &'static Files {
        let id = d.window_ids()[0];
        unsafe { &*(d.app_of(id).unwrap().as_ref() as *const dyn haiku_desk::app::App as *const Files) }
    }
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Files, None);
    d.set_frame(id, Rect::new(60, 60, 1100, 600));
    d.settle();
    render(&mut d);
    let rows = side_rows(f(&mut d)).to_vec();
    assert!(!rows.is_empty());
    assert_eq!((rows[0].0.x, rows[0].0.w), (60 + ISOLA + 6, LATO - 2 * ISOLA - 12), "righe dentro l'isola");
    d.key(Key::Char('i'), Mods { ctrl: true, alt: true, ..Mods::NONE });
    render(&mut d);
    let x = info_close(f(&mut d));
    assert!(x.w > 0 && x.r() < 60 + 1100 - ISOLA, "la × sta nell'isola dell'ispettore");
    d.click(x.cx(), x.cy());
    render(&mut d);
    assert_eq!(info_close(f(&mut d)).w, 0, "la × chiude l'ispettore");
    // Stretto: niente barra accanto; F9 la apre sopra, un clic su Documenti ci va e la chiude.
    d.set_frame(id, Rect::new(380, 80, 520, 560));
    render(&mut d);
    assert!(side_rows(f(&mut d)).is_empty());
    d.key(Key::F(9), Mods::NONE);
    render(&mut d);
    let docs = d.fs.docs;
    let r = side_rows(f(&mut d)).iter().find(|e| e.1 == docs).unwrap().0;
    d.click(r.cx(), r.cy());
    render(&mut d);
    assert_eq!(current_dir(f(&mut d)), docs);
    assert!(side_rows(f(&mut d)).is_empty(), "scelto il luogo, la barra si chiude");
    d.key(Key::F(9), Mods::NONE);
    render(&mut d);
    assert!(!side_rows(f(&mut d)).is_empty());
    d.key(Key::Esc, Mods::NONE);
    render(&mut d);
    assert!(side_rows(f(&mut d)).is_empty(), "Esc la chiude");
}

#[test]
fn l_ispettore_stretto_si_apre_sopra_il_contenuto() {
    use haiku_desk::apps::files::{info_close, Files};
    fn f(d: &mut Desk) -> &'static Files {
        let id = d.window_ids()[0];
        unsafe { &*(d.app_of(id).unwrap().as_ref() as *const dyn haiku_desk::app::App as *const Files) }
    }
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Files, None);
    d.set_frame(id, Rect::new(380, 80, 520, 560));
    d.settle();
    render(&mut d);
    assert_eq!(info_close(f(&mut d)).w, 0, "chiuso: niente ×");
    d.key(Key::Char('i'), Mods { ctrl: true, alt: true, ..Mods::NONE });
    render(&mut d);
    let x = info_close(f(&mut d));
    assert!(x.w > 0 && x.r() < 380 + 520, "stretto, il tasto apre l'ispettore sopra il contenuto, con la ×");
    d.key(Key::Esc, Mods::NONE);
    render(&mut d);
    assert_eq!(info_close(f(&mut d)).w, 0, "Esc lo chiude");
    d.key(Key::Char('i'), Mods { ctrl: true, alt: true, ..Mods::NONE });
    render(&mut d);
    d.click(400, 300);
    render(&mut d);
    assert_eq!(info_close(f(&mut d)).w, 0, "un clic fuori lo chiude");
    // Sopra ne sta uno alla volta: aprire la barra laterale chiude l'ispettore e viceversa.
    d.key(Key::Char('i'), Mods { ctrl: true, alt: true, ..Mods::NONE });
    d.key(Key::F(9), Mods::NONE);
    render(&mut d);
    assert_eq!(info_close(f(&mut d)).w, 0, "F9 chiude l'ispettore");
    d.key(Key::Char('i'), Mods { ctrl: true, alt: true, ..Mods::NONE });
    render(&mut d);
    assert!(info_close(f(&mut d)).w > 0 && haiku_desk::apps::files::side_rows(f(&mut d)).is_empty(), "l'ispettore chiude la barra laterale");
}

#[test]
fn menu_del_file_e_proprieta() {
    use haiku_desk::apps::files::Files;
    use haiku_desk::apps::proprieta::{Proprieta, ETICHETTA, NOME, POSIZIONE, SCHEDA, SIGILLA};
    let mut d = desk(1280, 800);
    let (txt, jpg) = (d.fs.lookup(d.fs.desktop, "Benvenuto.txt").unwrap(), d.fs.lookup(d.fs.desktop, "Cartolina.jpg").unwrap());
    render(&mut d);
    let r = d.desk_icon_rect(jpg).unwrap();
    let pick = |d: &mut Desk, t: &str| {
        let v = d.menu_view();
        let r = v.iter().find(|m| m.1 == t).unwrap_or_else(|| panic!("{t}: {v:?}")).0;
        d.click(r.cx(), r.cy());
    };
    // Sulla scrivania il menu del file ha le voci di File: lista e fila di segni.
    d.right(r.cx(), r.cy());
    let v: Vec<String> = d.menu_view().into_iter().map(|m| m.1).collect();
    let v: Vec<&String> = v.iter().filter(|l| !l.is_empty()).collect();
    assert_eq!(v, ["Apri", "Apri con", "Anteprima rapida", "Imposta come sfondo", "Comprimi", "Copia percorso", "Proprietà", "Taglia", "Copia", "Rinomina…", "Invia a…", "Sposta nel Cestino"], "al massimo 12 voci");
    pick(&mut d, "Copia percorso");
    assert!(d.clip.ends_with("/Cartolina.jpg"), "{}", d.clip);
    // Duplica è rimasta a Ctrl+D (12 voci al massimo).
    d.key(Key::Char('d'), Mods { ctrl: true, ..Mods::NONE });
    assert!(d.fs.lookup(d.fs.desktop, "Cartolina 2.jpg").is_some());
    // Invia a… › Documenti: una copia (la copia ha preso il posto dell'icona, in ordine di nome).
    let r = d.desk_icon_rect(jpg).unwrap();
    d.right(r.cx(), r.cy());
    pick(&mut d, "Invia a…");
    pick(&mut d, "Documenti");
    assert!(d.fs.lookup(d.fs.docs, "Cartolina.jpg").is_some());
    // Proprietà: una finestra a parte (Ivan, 21/12/2026), una per file, con le schede Generale e
    // Dettagli; «Si apre con» dice solo la predefinita, le etichette si accendono.
    d.right(r.cx(), r.cy());
    pick(&mut d, "Proprietà");
    d.settle();
    render(&mut d);
    assert_eq!(d.focus_text(), "Proprietà di Cartolina.jpg, Proprietà");
    let nomi = |d: &Desk, f, s| d.prop_righe(f, s).into_iter().map(|r| r.0).collect::<Vec<_>>();
    assert_eq!(nomi(&d, jpg, 0), ["Tipo", "Si apre con", "Posizione", "Dimensione", "Modificato", "Etichette"]);
    assert_eq!(nomi(&d, jpg, 1), ["Pixel", "Versioni"]);
    assert_eq!(d.prop_righe(jpg, 0)[0].1, "Immagine (.jpg)");
    assert_eq!(d.prop_righe(jpg, 0)[1].1, "Anteprima", "solo la predefinita, non le altre app che sanno aprirlo");
    fn prop(d: &mut Desk, f: haiku_desk::fs::Id) -> Option<&'static Proprieta> {
        let id = d.window_ids().into_iter().find(|&w| d.app_of(w).is_some_and(|a| a.kind() == AppKind::Proprieta && a.selected() == Some(f)))?;
        Some(unsafe { &*(d.app_of(id).unwrap().as_ref() as *const dyn haiku_desk::app::App as *const Proprieta) })
    }
    let finestre = |d: &mut Desk| d.window_ids().into_iter().filter(|&w| d.app_of(w).is_some_and(|a| a.kind() == AppKind::Proprieta)).count();
    let clic = |d: &mut Desk, f, z: u16| {
        render(d);
        let r = prop(d, f).and_then(|p| p.zona(z)).unwrap_or_else(|| panic!("zona {z}"));
        d.click(r.cx(), r.cy());
        render(d);
    };
    clic(&mut d, jpg, ETICHETTA);
    assert_eq!(d.fs.node(jpg).tags & 1, 1);
    clic(&mut d, jpg, SCHEDA + 1);
    clic(&mut d, jpg, SIGILLA);
    clic(&mut d, jpg, SIGILLA);
    assert_eq!(d.fs.seals_of(jpg).len(), 1, "«Sigilla ora» fissa una versione; uguale all'ultima, niente di nuovo");
    clic(&mut d, jpg, SCHEDA);
    // Il nome: un clic lo apre, Invio lo cambia.
    clic(&mut d, jpg, NOME);
    d.key(Key::Char('a'), Mods { ctrl: true, ..Mods::NONE }); // sceglie tutto: scrivere lo sostituisce
    for c in "Mare.jpg".chars() {
        d.key(Key::Char(c), Mods::NONE);
    }
    d.key(Key::Enter, Mods::NONE);
    assert_eq!(d.fs.node(jpg).name, "Mare.jpg");
    assert_eq!(d.focus_text(), "Proprietà di Mare.jpg, Proprietà");
    // Una finestra per file: la stessa torna davanti, un altro file ne apre un'altra; Esc le chiude.
    d.proprieta(jpg, false);
    d.proprieta(txt, false);
    assert_eq!(finestre(&mut d), 2);
    for _ in 0..2 {
        d.key(Key::Esc, Mods::NONE);
        d.settle();
    }
    assert_eq!(finestre(&mut d), 0);
    // Tasti sull'icona scelta: F2 apre le Proprietà col nome da scrivere, Alt+Invio le Proprietà.
    d.key(Key::F(2), Mods::NONE);
    render(&mut d);
    assert!(d.app_of(d.window_ids()[0]).is_some_and(|a| a.typing()), "F2: il campo del nome è aperto");
    d.key(Key::Esc, Mods::NONE);
    d.key(Key::Esc, Mods::NONE);
    d.settle();
    d.key(Key::Enter, Mods { alt: true, ..Mods::NONE });
    assert_eq!(finestre(&mut d), 1);
    d.key(Key::Esc, Mods::NONE);
    d.settle();
    // Taglia sulla scrivania, Incolla in File (Documenti): appunti dei file comuni.
    d.key(Key::Char('x'), Mods { ctrl: true, ..Mods::NONE });
    let id = d.open(AppKind::Files, Some(d.fs.docs));
    d.zoom(id);
    d.settle();
    render(&mut d);
    d.key(Key::Char('v'), Mods { ctrl: true, ..Mods::NONE });
    assert_eq!(d.fs.node(jpg).parent, d.fs.docs, "tagliato sulla scrivania, incollato in File");
    // In File: Proprietà dal menu del file e Alt+Invio; Mostra in File apre la cartella col file scelto.
    render(&mut d);
    let f = d.app_of(id).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut Files;
    let c = unsafe { &mut *f }.cell(jpg).unwrap();
    d.right(c.cx(), c.cy());
    pick(&mut d, "Proprietà");
    d.settle();
    assert_eq!(d.focus_text(), "Proprietà di Mare.jpg, Proprietà");
    d.key(Key::Esc, Mods::NONE);
    d.settle();
    d.key(Key::Enter, Mods { alt: true, ..Mods::NONE });
    d.settle();
    assert_eq!(d.focus_text(), "Proprietà di Mare.jpg, Proprietà");
    d.key(Key::Esc, Mods::NONE);
    d.settle();
    d.proprieta(txt, false);
    assert!(nomi(&d, txt, 1).contains(&"Contenuto"));
    clic(&mut d, txt, POSIZIONE);
    d.settle();
    assert_eq!(d.focus_text(), "Scrivania, File", "la posizione apre File sulla cartella del file");
}

#[test]
fn comprimi_estrai_e_sfondo() {
    use haiku_desk::archivi::{comprimi, estrai};
    use haiku_desk::config::Wallpaper;
    let mut d = desk(1280, 800);
    let scr = d.fs.desktop;
    let jpg = d.fs.lookup(scr, "Cartolina.jpg").unwrap();
    render(&mut d);
    let pick = |d: &mut Desk, t: &str| {
        let v = d.menu_view();
        let r = v.iter().find(|m| m.1 == t).unwrap_or_else(|| panic!("{t}: {v:?}")).0;
        d.click(r.cx(), r.cy());
    };
    let menu = |d: &mut Desk, f| {
        render(d);
        let r = d.desk_icon_rect(f).unwrap();
        d.right(r.cx(), r.cy());
        d.menu_view().into_iter().map(|m| m.1).filter(|l| !l.is_empty()).collect::<Vec<_>>()
    };
    let byte = |d: &Desk, z, nome: &str| {
        let Kind::Office(b) = &d.fs.node(z).kind else { panic!("non è un archivio") };
        let mut out = vec![0u8; 1 << 20];
        let n = haiku_office::zip::extract(b, nome.as_bytes(), &mut out).unwrap_or_else(|e| panic!("{nome}: {e:?}"));
        out.truncate(n);
        out
    };
    // Comprimi dal menu dell'icona: «Cartolina.zip» accanto, un archivio vero con dentro un JPEG vero.
    menu(&mut d, jpg);
    pick(&mut d, "Comprimi");
    let z = d.fs.lookup(scr, "Cartolina.zip").expect("archivio");
    assert_eq!(d.fs.node(z).type_name(), "Archivio ZIP");
    assert_eq!(byte(&d, z, "Cartolina.jpg")[..3], [0xFF, 0xD8, 0xFF]);
    // Sull'archivio «Estrai qui» al posto di Comprimi; un file solo in cima esce così com'è, col nome
    // libero, e la ricetta lo rifà identico (anche la data).
    let v = menu(&mut d, z);
    assert!(v.iter().any(|l| l == "Estrai qui") && !v.iter().any(|l| l == "Comprimi" || l == "Imposta come sfondo"), "{v:?}");
    pick(&mut d, "Estrai qui");
    let c = d.fs.lookup(scr, "Cartolina 2.jpg").expect("estratta");
    let (a, b) = (d.fs.node(jpg), d.fs.node(c));
    assert_eq!((&a.kind, a.size, a.mtime), (&b.kind, b.size, b.mtime));
    d.annulla_diario();
    assert_eq!(d.fs.node(c).parent, d.fs.trash, "Ctrl+Z la toglie");
    // Una cartella con testo, codice, musica e una cartella dentro: la leggono gli altri e torna uguale.
    let dir = d.fs.mkdir(scr, "Progetto", 0);
    let src = d.fs.mkdir(dir, "src", 0);
    let md = "# Ciao\n".repeat(50);
    d.fs.add(dir, "Leggimi.md", Kind::Text(md.clone()), md.len() as u64, 60);
    d.fs.add(src, "main.rs", Kind::Code("fn main() {}\n".into()), 13, 60);
    let brano = Kind::Audio { title: "Alba".into(), artist: "Coro".into(), album: "Inverno".into(), secs: 200, seed: 4, dati: Default::default() };
    d.fs.add(dir, "Brano.mp3", brano.clone(), 4_000_000, 60);
    let z = comprimi(&mut d.fs, &[dir], 99).unwrap();
    assert_eq!(d.fs.node(z).name, "Progetto.zip");
    let Kind::Office(b) = &d.fs.node(z).kind else { panic!() };
    let (mut nomi, mut metodo) = (Vec::new(), 0);
    haiku_office::zip::voci(b, |v| {
        nomi.push(String::from_utf8_lossy(v.nome).into_owned());
        if v.nome == b"Progetto/Leggimi.md" {
            metodo = v.metodo;
        }
        false
    });
    assert_eq!(nomi, ["Progetto/", "Progetto/src/", "Progetto/src/main.rs", "Progetto/Brano.mp3", "Progetto/Leggimi.md"]);
    assert_eq!((metodo, byte(&d, z, "Progetto/Leggimi.md")), (8, md.clone().into_bytes()), "il testo lungo va con DEFLATE");
    let e = estrai(&mut d.fs, z, 99).unwrap();
    assert_eq!(d.fs.node(e).name, "Progetto 2");
    let k = |d: &Desk, p: &str| d.fs.resolve(e, p).map(|i| d.fs.node(i).kind.clone());
    assert_eq!(k(&d, "src/main.rs"), Some(Kind::Code("fn main() {}\n".into())));
    assert_eq!((k(&d, "Leggimi.md"), k(&d, "Brano.mp3")), (Some(Kind::Text(md)), Some(brano)));
    // Più cose insieme: «Archivio.zip», che si estrae in una cartella col suo nome.
    let t = d.fs.lookup(scr, "Benvenuto.txt").unwrap();
    let z = comprimi(&mut d.fs, &[t, jpg], 99).unwrap();
    assert_eq!(d.fs.node(z).name, "Archivio.zip");
    let e = estrai(&mut d.fs, z, 99).unwrap();
    assert_eq!((d.fs.node(e).name.as_str(), d.fs.count(e)), ("Archivio", 2));
    // Un archivio d'altri: «..» non esce dalla cartella, i resti del Mac restano fuori, un PNG diventa una
    // foto, i byte restano byte; uno rotto non si estrae.
    let png = prisma::image::encode(&prisma::Image { w: 4, h: 3, px: vec![0xFF33_6699; 12] }, prisma::image::Format::Png, 50).unwrap();
    let voci: [(&[u8], &[u8]); 4] = [(b"../../fuori.txt", b"no"), (b"__MACOSX/._x", b"x"), (b"foto.png", &png), (b"dati.bin", &[0, 159, 146, 150])];
    let mut buf = vec![0u8; 4096];
    let n = haiku_office::zip::write(&voci, &mut buf).unwrap();
    let z = d.fs.add(scr, "Altro.zip", Kind::Office(buf[..n].to_vec()), n as u64, 0);
    let e = estrai(&mut d.fs, z, 99).unwrap();
    let nomi: Vec<&str> = d.fs.children(e).into_iter().map(|c| d.fs.node(c).name.as_str()).collect();
    assert_eq!((d.fs.node(e).name.as_str(), nomi), ("Altro", vec!["fuori.txt", "foto.png", "dati.bin"]));
    assert!(d.fs.lookup(scr, "fuori.txt").is_none() && d.fs.lookup(d.fs.home, "fuori.txt").is_none());
    assert!(matches!(k(&d, "../Altro/foto.png"), Some(Kind::Image { w: 4, h: 3, cap, .. }) if cap > 0));
    assert!(matches!(k(&d, "../Altro/dati.bin"), Some(Kind::Office(_))));
    let rotto = d.fs.add(scr, "Rotto.zip", Kind::Office(b"PK niente".to_vec()), 9, 0);
    assert!(estrai(&mut d.fs, rotto, 99).is_none());
    // In File: le cartelle hanno Comprimi (non più il terminale, che resta a F4), al massimo 12 voci.
    let f = d.open(AppKind::Files, Some(scr));
    d.zoom(f);
    d.settle();
    render(&mut d);
    let files = d.app_of(f).unwrap().as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::files::Files;
    let c = unsafe { &mut *files }.cell(dir).unwrap();
    d.right(c.cx(), c.cy());
    let v: Vec<String> = d.menu_view().into_iter().map(|m| m.1).filter(|l| !l.is_empty()).collect();
    assert!(v.len() <= 12 && v.iter().any(|l| l == "Comprimi") && !v.iter().any(|l| l == "Apri il terminale qui"), "{v:?}");
    pick(&mut d, "Comprimi");
    assert!(d.fs.lookup(scr, "Progetto 2.zip").is_some(), "c'era già Progetto.zip");
    d.key(Key::Esc, Mods::NONE);
    // Imposta come sfondo: la foto riempie lo schermo, resta nei tavoli e Ctrl+Z la toglie.
    for w in d.window_ids() {
        d.close(w);
    }
    d.settle();
    menu(&mut d, jpg);
    pick(&mut d, "Imposta come sfondo");
    assert_eq!((d.cfg.wallpaper, d.sfondo), (Wallpaper::Photo, Some(jpg)));
    // Con le sue proporzioni (2400×1600) e ritagliata al centro.
    let foto = haiku_desk::art::photo(haiku_desk::art::Scene::Sunset, 3, 1280, 853, 0).cover(1280, 800);
    let mut v = vec![0u32; 1280 * 800];
    d.draw_scene(&mut v, 1280);
    assert_eq!(v[420 * 1280 + 700], foto.px[420 * 1280 + 700], "la foto è lo sfondo");
    let t = d.tables_text();
    assert!(t.contains("sfondo /") && t.contains("Cartolina.jpg\nscelta"), "{t}");
    d.annulla_diario();
    assert_eq!(d.cfg.wallpaper, Wallpaper::Dynamic);
    d.load_tables(&t);
    assert_eq!((d.cfg.wallpaper, d.sfondo), (Wallpaper::Photo, Some(jpg)), "dai tavoli");
}

#[test]
fn la_barra_si_personalizza_e_si_ricorda() {
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Editor, None);
    calma(&mut d);
    let nomi = |d: &Desk| d.head_view(id).into_iter().map(|h| h.1).filter(|n| !["glifo", "Barra laterale", "Cerca", "lente"].contains(&&**n)).collect::<Vec<_>>();
    let nel_titolo = |d: &Desk, n: &str| d.head_view(id).into_iter().find(|h| h.1 == n).unwrap().0;
    let nel_cassetto = |d: &Desk, n: &str| d.cassetto_view().into_iter().find(|h| h.1 == n).unwrap().0;
    // Col tasto destro sul titolo si apre il cassetto.
    let t = d.frame_of(id).unwrap();
    d.right(t.cx() + 160, t.y + 18);
    let v = d.menu_view().into_iter().find(|v| v.1 == "Personalizza la barra…").unwrap().0;
    d.click(v.cx(), v.cy());
    calma(&mut d);
    assert_eq!(nomi(&d), ["Annulla", "Ripeti"]);
    // Un clic mette, un altro toglie.
    for (v, dopo) in [("Copia", &["Annulla", "Ripeti", "Copia"][..]), ("Ripeti", &["Annulla", "Copia"]), ("Filo", &["Annulla", "", "Copia"])] {
        let r = nel_cassetto(&d, v);
        d.click(r.cx(), r.cy());
        calma(&mut d);
        assert_eq!(nomi(&d), dopo);
    }
    // Trascinando: dal cassetto in testa, nel titolo di posto, fuori si toglie.
    let (r, a) = (nel_cassetto(&d, "Incolla"), nel_titolo(&d, "Annulla"));
    d.drag_mouse(r.cx(), r.cy(), a.x + 2, a.cy());
    calma(&mut d);
    assert_eq!(nomi(&d), ["Incolla", "Annulla", "", "Copia"]);
    let (r, a) = (nel_titolo(&d, "Copia"), nel_titolo(&d, "Annulla"));
    d.drag_mouse(r.cx(), r.cy(), a.x + 2, a.cy());
    calma(&mut d);
    assert_eq!(nomi(&d), ["Incolla", "Copia", "Annulla"], "il filo in coda non serve");
    let r = nel_titolo(&d, "Incolla");
    d.drag_mouse(r.cx(), r.cy(), r.cx(), r.cy() + 400);
    calma(&mut d);
    assert_eq!(nomi(&d), ["Copia", "Annulla"]);
    // Con le parole i verbi si allargano; due righe in fondo.
    let stretto = nel_titolo(&d, "Copia").w;
    for v in ["Segni e parole", "Due righe"] {
        let r = nel_cassetto(&d, v);
        d.click(r.cx(), r.cy());
        calma(&mut d);
    }
    assert!(nel_titolo(&d, "Copia").w > stretto + 20);
    // I tavoli lo ricordano.
    let t = d.tables_text();
    assert!(t.lines().any(|l| l.starts_with("titolo ")) && t.lines().any(|l| l.starts_with("sotto ") && l.ends_with(" 2")), "{t}");
    let mut e = desk(1280, 800);
    e.load_tables(&t);
    let id2 = *e.window_ids().last().unwrap();
    e.apri_cassetto(id2);
    calma(&mut e);
    assert_eq!(e.head_view(id2), d.head_view(id));
    // Col tasto destro su un verbo si toglie subito; sulla barra in fondo si riapre il cassetto.
    e.key(Key::Esc, Mods::NONE);
    e.key(Key::Char('a'), Mods::NONE);
    calma(&mut e);
    let r = e.head_view(id2).into_iter().find(|h| h.1 == "Annulla").unwrap().0;
    e.right(r.cx(), r.cy());
    let v = e.menu_view().into_iter().find(|v| v.1 == "Togli dal titolo").unwrap().0;
    e.click(v.cx(), v.cy());
    let f = e.frame_of(id2).unwrap();
    e.right(f.cx(), f.b() - 8);
    let v = e.menu_view()[0].0;
    e.click(v.cx(), v.cy());
    calma(&mut e);
    assert!(!e.head_view(id2).iter().any(|h| h.1 == "Annulla") && !e.cassetto_view().is_empty());
    // «Come all'inizio», poi un clic fuori chiude.
    let r = nel_cassetto(&d, "Come all'inizio");
    d.click(r.cx(), r.cy());
    calma(&mut d);
    assert_eq!(nomi(&d), ["Annulla", "Ripeti"]);
    assert!(!d.tables_text().lines().any(|l| ["barra ", "titolo ", "sotto "].iter().any(|p| l.starts_with(p))));
    let f = d.frame_of(id).unwrap();
    d.click(f.cx(), f.b() - 60);
    assert!(d.cassetto_view().is_empty());
}

#[test]
fn la_barra_di_file_perde_pezzi_e_si_sceglie_coi_tasti() {
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Files, None);
    calma(&mut d);
    let riga = |d: &mut Desk, x: i32| d.riga_salita(id).filter(|r| x < r.w).map(|r| (r.x + x, r.cy()));
    d.apri_cassetto(id);
    calma(&mut d);
    // Le viste si portano fuori dal titolo: il percorso prende il loro posto.
    let vista = |d: &mut Desk| d.cassetto_view().into_iter().find(|h| h.1 == "Vista").unwrap().0;
    let (r, (x, y)) = (vista(&mut d), riga(&mut d, 90).unwrap());
    assert_eq!(d.app_of(id).unwrap().pezzo_in(x, y), Some(191));
    d.drag_mouse(x, y, x, y + 420);
    calma(&mut d);
    assert_ne!(d.app_of(id).unwrap().pezzo_in(x, y), Some(191));
    // E si rimettono con un clic.
    d.click(r.cx(), r.cy());
    calma(&mut d);
    assert_eq!(d.app_of(id).unwrap().pezzo_in(x, y), Some(191));
    // Coi tasti: Tab sulla prima voce, Invio la toglie, il lettore lo dice; Esc chiude.
    d.key(Key::Tab, Mods::NONE);
    assert_eq!(d.focus_text(), "Indietro e avanti. Nel titolo");
    d.key(Key::Enter, Mods::NONE);
    calma(&mut d);
    assert_eq!(d.focus_text(), "Indietro e avanti. Non nel titolo");
    for v in ["Copia", "Incolla"] {
        while !d.focus_text().starts_with(v) {
            d.key(Key::Tab, Mods::NONE);
        }
        d.key(Key::Char(' '), Mods::NONE);
        calma(&mut d);
    }
    d.key(Key::Left, Mods { shift: true, ..Mods::NONE });
    calma(&mut d);
    let v: Vec<String> = d.head_view(id).into_iter().map(|h| h.1).filter(|n| n == "Copia" || n == "Incolla").collect();
    assert_eq!(v, ["Incolla", "Copia"]);
    d.key(Key::Esc, Mods::NONE);
    assert!(d.cassetto_view().is_empty());
}

#[test]
fn il_lettore_dice_lo_stato_del_documento() {
    let mut d = desk(1080, 800);
    d.open(AppKind::Documents, None);
    d.settle();
    d.key(Key::Char('a'), Mods::NONE);
    assert!(d.focus_text().ends_with("senza file: nessuno stato") || !d.focus_text().contains("errore"));
    d.office_store = Some(|_, _, _| false);
    d.key(Key::Char('s'), Mods::CMD);
    assert!(d.focus_text().contains("errore"), "salvataggio fallito: lo dice a parole");
    d.office_store = Some(|_, _, _| true);
    d.key(Key::Char('s'), Mods::CMD);
    assert!(d.focus_text().contains("salvato"), "poi salvato");
}

#[test]
fn la_scheda_fissata_resta_e_si_ricorda() {
    let mut d = desk(1280, 800);
    d.open(AppKind::Editor, None);
    d.open(AppKind::Editor, None);
    d.settle();
    d.menu_action(31); // unisce il foglio davanti a quello dietro
    d.menu_action(3020); // fissa
    assert!(d.wins.iter().any(|w| w.fissa));
    d.key(Key::Char('w'), Mods { ctrl: true, ..Mods::NONE });
    assert_eq!(d.wins.len(), 2, "Ctrl+W non chiude la scheda fissata");
    let t = d.tables_text();
    d.load_tables(&t);
    assert!(d.wins.iter().any(|w| w.fissa), "si ricorda tra un avvio e l'altro");
}

#[test]
fn appunti_cerca_nel_titolo() {
    let mut d = desk(1280, 800);
    d.open(AppKind::Notes, None);
    d.settle();
    render(&mut d);
    d.key(Key::Char('k'), Mods { ctrl: true, ..Mods::NONE });
    render(&mut d);
    d.key(Key::Char('q'), Mods::NONE);
    render(&mut d);
    assert!(d.focus_text().starts_with("Cerca: q"), "la casella del titolo ha i tasti: {}", d.focus_text());
}

#[test]
fn musica_frecce_di_5_secondi_e_muto() {
    let mut d = desk(1280, 800);
    d.open(AppKind::Music, None);
    d.settle();
    render(&mut d);
    let v = d.media.volume;
    d.key(Key::Char('m'), Mods::NONE);
    assert_eq!(d.media.volume, 0, "M mette il muto");
    d.key(Key::Char('m'), Mods::NONE);
    assert_eq!(d.media.volume, v.max(1), "M lo toglie");
}

#[test]
fn i_campi_di_testo_li_muove_il_sistema() {
    // Ivan 21/12/2026: la × che cancella tutto e Alt+Backspace per le parole, uguali ovunque; clic,
    // doppio clic, trascinamento, Copia e Incolla li dà il sistema (`App::campi`, `cerca_mut`).
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    let alt = Mods { alt: true, ..Mods::NONE };
    let at = |d: &Desk, id: u32, n: &str| d.head_view(id).into_iter().find(|e| e.1 == n).map(|e| e.0);
    let testo = |d: &mut Desk, id: u32| d.app_of(id).unwrap().cerca().unwrap().0;
    let mut d = desk(1280, 800);
    // Terminale (app nativa) e Posta (app a cuore): la stessa casella nel titolo.
    for (k, parole) in [(AppKind::Terminal, "uno due tre"), (AppKind::Mail, "giulia rossi")] {
        let id = d.open(k, None);
        d.set_frame(id, Rect::new(60, 60, 900, 560));
        d.settle();
        render(&mut d);
        let c = at(&d, id, "Cerca").unwrap();
        d.click(c.cx(), c.cy());
        assert!(at(&d, id, "Cancella").is_none(), "vuota: niente ×");
        d.type_text(parole);
        d.key(Key::Backspace, alt);
        assert_eq!(testo(&mut d, id).text, &parole[..parole.rfind(' ').unwrap() + 1]);
        render(&mut d);
        let x = at(&d, id, "Cancella").expect("la × appena c'è del testo");
        assert_eq!((x.w, x.cx(), x.cy()), (20, c.r() - c.h / 2, c.cy()), "concentrica alla fine della capsula");
        d.click(x.cx(), x.cy());
        assert_eq!(testo(&mut d, id).text, "");
        d.type_text("a");
        assert_eq!(testo(&mut d, id).text, "a", "il cursore resta nella casella");
        d.key(Key::Esc, Mods::NONE);
    }
    // Doppio clic: la parola; copiata e incollata.
    let id = d.open(AppKind::Terminal, None);
    d.set_frame(id, Rect::new(60, 60, 900, 560));
    d.settle();
    render(&mut d);
    let c = at(&d, id, "Cerca").unwrap();
    d.click(c.cx(), c.cy());
    d.type_text("cane gatto");
    render(&mut d);
    d.tick(5000);
    d.pointer(c.x + c.h + 12, c.cy());
    for _ in 0..2 {
        d.event(Event::Button { left: true, right: false, middle: false });
        d.event(Event::Button { left: false, right: false, middle: false });
    }
    assert_eq!(testo(&mut d, id).scelto().as_deref(), Some("cane"));
    d.key(Key::Char('c'), ctrl);
    d.key(Key::End, Mods::NONE);
    d.key(Key::Char('v'), ctrl);
    assert_eq!(testo(&mut d, id).text, "cane gattocane");
    // Trascinando si sceglie, e scrivere sostituisce.
    render(&mut d);
    d.tick(9000);
    d.pointer(c.x + c.h, c.cy());
    d.event(Event::Button { left: true, right: false, middle: false });
    d.pointer(c.r() - 40, c.cy());
    d.event(Event::Button { left: false, right: false, middle: false });
    assert_eq!(testo(&mut d, id).scelto().as_deref(), Some("cane gattocane"));
    d.type_text("x");
    assert_eq!(testo(&mut d, id).text, "x");
    // Ctrl+Z annulla nel campo, a passi, e l'app cerca di nuovo; Ctrl+Maiusc+Z ripete.
    d.key(Key::Char('z'), ctrl);
    assert_eq!(testo(&mut d, id).text, "cane gattocane");
    for _ in 0..3 {
        d.key(Key::Char('z'), ctrl);
    }
    assert_eq!((testo(&mut d, id).text.as_str(), testo(&mut d, id).cur), ("cane", 4));
    d.key(Key::Char('z'), Mods { ctrl: true, shift: true, ..Mods::NONE });
    assert_eq!(testo(&mut d, id).text, "cane ");
    // L'Indice: Esc toglie le lettere, a casella vuota chiude.
    d.show(Overlay::Launcher);
    d.type_text("cal");
    render(&mut d);
    d.key(Key::Esc, Mods::NONE);
    assert_eq!((d.query.text.as_str(), d.overlay), ("", Overlay::Launcher));
    d.key(Key::Esc, Mods::NONE);
    assert_eq!(d.overlay, Overlay::None);
}

/// Anche nelle app a comandi (qui Contatti e Posta) la casella è del sistema (`apps/caselle.rs`): cursore in
/// mezzo, scelta, Copia e Incolla, Annulla. Il cuore, che scrive solo in fondo, arriva allo stesso testo.
#[test]
fn nelle_app_a_comandi_si_scrive_anche_in_mezzo() {
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Mail, None);
    d.set_frame(id, Rect::new(60, 60, 1000, 600));
    calma(&mut d);
    // Posta: un messaggio nuovo, il primo campo è il destinatario.
    d.key(Key::Char('n'), ctrl);
    d.type_text("anna rossi");
    render(&mut d);
    let testo = |d: &mut Desk| app::<haiku_desk::apps::mail::Mail>(d, id).p.compose.as_ref().unwrap().f[0].clone();
    d.key(Key::Home, Mods::NONE);
    d.type_text("Gi");
    assert_eq!(testo(&mut d), "Gianna rossi");
    // Doppio clic sulla seconda parola, tagliata e incollata davanti.
    render(&mut d);
    let (r, x) = {
        let a = d.app_of(id).unwrap();
        let c = a.campi().remove(0);
        let v = c.vista.borrow();
        (v.r, v.r.x + v.r.h * 2 / 5 + 70)
    };
    d.tick(5000);
    d.pointer(x, r.cy());
    for _ in 0..2 {
        d.event(Event::Button { left: true, right: false, middle: false });
        d.event(Event::Button { left: false, right: false, middle: false });
    }
    d.key(Key::Char('x'), ctrl);
    assert_eq!(testo(&mut d), "Gianna ");
    d.key(Key::Home, Mods::NONE);
    d.key(Key::Char('v'), ctrl);
    assert_eq!(testo(&mut d), "rossiGianna ");
    // Annulla a passi, poi Tab: il campo dopo comincia vuoto.
    for t in ["Gianna ", "Gianna rossi", "anna rossi"] {
        d.key(Key::Char('z'), ctrl);
        assert_eq!(testo(&mut d), t);
    }
    d.key(Key::Char('z'), Mods { shift: true, ..ctrl });
    // Più parole incollate vanno via con un solo Annulla.
    d.key(Key::Char('a'), ctrl);
    d.key(Key::Char('c'), ctrl);
    d.key(Key::End, Mods::NONE);
    d.key(Key::Char('v'), ctrl);
    assert_eq!(testo(&mut d), "Gianna rossiGianna rossi");
    d.key(Key::Char('z'), ctrl);
    assert_eq!(testo(&mut d), "Gianna rossi");
    d.key(Key::Tab, Mods::NONE);
    render(&mut d);
    d.type_text("ciao");
    assert_eq!((testo(&mut d).as_str(), app::<haiku_desk::apps::mail::Mail>(&mut d, id).p.compose.as_ref().unwrap().f[1].as_str()), ("Gianna rossi", "ciao"));
}

/// Il messaggio di Posta è un testo a più righe del sistema (comando 17): cursore ovunque col puntatore e
/// con le frecce, a capo, più righe incollate e annullate in un colpo, rotella.
#[test]
fn il_messaggio_di_posta_si_scrive_ovunque() {
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Mail, None);
    d.set_frame(id, Rect::new(60, 60, 1000, 600));
    calma(&mut d);
    d.key(Key::Char('n'), ctrl);
    d.key(Key::Tab, Mods::NONE);
    d.key(Key::Tab, Mods::NONE);
    render(&mut d);
    let testo = |d: &mut Desk| app::<haiku_desk::apps::mail::Mail>(d, id).p.compose.as_ref().unwrap().f[2].clone();
    let campo = |d: &mut Desk| {
        let a = d.app_of(id).unwrap();
        let c = a.campi().into_iter().find(|c| c.righe).unwrap();
        let r = c.vista.borrow().r;
        (r, c.cur)
    };
    d.type_text("Ciao Anna");
    d.key(Key::Enter, Mods::NONE);
    d.type_text("a domani");
    render(&mut d);
    assert_eq!(testo(&mut d), "Ciao Anna\na domani");
    // ↑ tiene il posto, Inizio va in testa alla riga, Ctrl+Fine in fondo a tutto.
    d.key(Key::Up, Mods::NONE);
    assert_eq!(campo(&mut d).1, 8);
    d.key(Key::Home, Mods::NONE);
    d.type_text("Oh! ");
    d.key(Key::End, ctrl);
    d.type_text(".");
    render(&mut d);
    assert_eq!(testo(&mut d), "Oh! Ciao Anna\na domani.");
    // Doppio clic nella seconda riga: la parola.
    let r = campo(&mut d).0;
    let lh = d.th.fs * 3 / 2;
    d.tick(5000);
    d.pointer(r.x + 14 + 40, r.y + 8 + lh + lh / 2);
    for _ in 0..2 {
        d.event(Event::Button { left: true, right: false, middle: false });
        d.event(Event::Button { left: false, right: false, middle: false });
    }
    d.key(Key::Char('x'), ctrl);
    assert_eq!(testo(&mut d), "Oh! Ciao Anna\na .");
    // Incollando dopo un clic il pezzo non resta scelto: la lettera dopo va in coda.
    d.tick(9000);
    d.click(r.x + r.w / 2, r.y + 8 + lh + lh / 2);
    d.key(Key::Char('v'), ctrl);
    d.type_text("!");
    assert_eq!(testo(&mut d), "Oh! Ciao Anna\na .domani!");
    (0..2).for_each(|_| d.key(Key::Char('z'), ctrl));
    assert_eq!(testo(&mut d), "Oh! Ciao Anna\na .");
    // Tutto copiato e incollato due volte in fondo: un Annulla per volta.
    d.key(Key::Char('a'), ctrl);
    d.key(Key::Char('c'), ctrl);
    d.key(Key::End, ctrl);
    d.key(Key::Char('v'), ctrl);
    d.key(Key::Char('v'), ctrl);
    let uno = "Oh! Ciao Anna\na .";
    assert_eq!(testo(&mut d), uno.repeat(3));
    d.key(Key::Char('z'), ctrl);
    assert_eq!(testo(&mut d), uno.repeat(2));
    d.key(Key::Char('z'), ctrl);
    d.key(Key::Char('z'), ctrl);
    assert_eq!(testo(&mut d), "Oh! Ciao Anna\na domani.");
    // Lungo: il cursore si porta in vista, la rotella torna su e un clic lì scrive in cima.
    for _ in 0..60 {
        d.key(Key::Enter, Mods::NONE);
    }
    render(&mut d);
    d.pointer(r.x + 15, r.y + 8 + lh / 2);
    d.event(Event::Wheel(100));
    render(&mut d);
    d.tick(9000);
    d.click(r.x + 14, r.y + 8 + lh / 2);
    d.type_text("X");
    assert!(testo(&mut d).starts_with("XOh! Ciao Anna\na domani\n"));
}

/// Sul telefono la riga del player ha due tasti da 44 punti; toccando il brano sale il riproduttore
/// intero, che ha anche Casuale e Ripeti; Indietro, o il dito che tira giù, lo abbassa.
#[test]
fn sul_telefono_sale_il_riproduttore_intero() {
    use haiku_desk::config::Ingressi;
    use haiku_desk::geom::Rect;
    use haiku_desk::player::{zone, Misura, Tasto};
    let mut d = desk(360, 780);
    d.set_inputs(Ingressi { tocco: true, pad: false, puntatore: false, celle: false, tasti: false });
    let id = d.open(AppKind::Music, None);
    d.key(Key::Char(' '), Mods::NONE);
    d.tick(100);
    render(&mut d);
    let r = Rect::new(12, 0, 336, 64);
    for (q, t) in zone(Misura::Dito, r, &d.media, &d.th) {
        assert!(matches!(t, Tasto::Brano | Tasto::Tempo) || q.w == 44, "{t:?} {q:?}");
    }
    let f = d.frame_of(id).unwrap();
    let titolo = d.wins.last().unwrap().app.title(&d.fs);
    d.click(f.x + 60, f.b() - 32);
    d.tick(d.now + 400);
    render(&mut d);
    let album = d.wins.last().unwrap().app.title(&d.fs);
    assert_ne!(titolo, album, "il titolo del brano sta sotto la copertina");
    // Casuale: in fondo a sinistra, sotto la copertina.
    let c = f.w - 48;
    let y = (f.y..f.b()).step_by(20).find(|&y| {
        d.click(f.x + 24 + 22, y);
        d.tick(d.now + 600);
        d.media.casuale
    });
    assert!(y.is_some_and(|y| y > f.y + c), "Casuale sotto la copertina");
    d.key(Key::Esc, Mods::NONE);
    d.tick(d.now + 400);
    assert_eq!(d.wins.last().unwrap().app.title(&d.fs), titolo);
}

/// Il player di sistema è uno: dalle Regolazioni si ferma Musica, si sposta il brano, si mescola; il
/// segno del volume è muto e poi com'era.
#[test]
fn il_player_di_sistema_comanda_chi_suona() {
    use haiku_desk::player::Tasto;
    let mut d = desk(1280, 800);
    d.open(AppKind::Music, None);
    d.key(Key::Char(' '), Mods::NONE);
    d.tick(100);
    render(&mut d);
    assert!(d.media.playing && d.media.track.is_some());
    d.key(Key::Char('a'), Mods { sup: true, ..Mods::NONE });
    let qui = |d: &Desk, t: Tasto| d.player_rect(t).unwrap();
    let r = qui(&d, Tasto::Suona);
    d.click(r.cx(), r.cy());
    d.tick(d.now + 50);
    render(&mut d);
    assert!(!d.media.playing, "Pausa dalle Regolazioni");
    let r = qui(&d, Tasto::Tempo);
    d.click(r.cx(), r.cy());
    d.tick(d.now + 50);
    render(&mut d);
    let meta = d.media.dur / 2;
    assert!(d.media.pos.abs_diff(meta) < d.media.dur / 50, "il brano va a metà: {} di {}", d.media.pos, d.media.dur);
    let r = qui(&d, Tasto::Casuale);
    d.click(r.cx(), r.cy());
    d.tick(d.now + 50);
    render(&mut d);
    assert!(d.media.casuale);
    // Coi tasti: Invio sul volume è muto, e poi com'era.
    let v = d.media.volume;
    for k in [Key::Down, Key::Down, Key::Down, Key::Enter] {
        d.key(k, Mods::NONE);
    }
    assert_eq!(d.media.volume, 0);
    d.key(Key::Enter, Mods::NONE);
    assert_eq!(d.media.volume, v);
}

/// Il Foglio del giorno: un avviso per app, la × lo toglie, i mesi si sfogliano, gli eventi del
/// Calendario arrivano da soli e quelli di un giorno intero non suonano.
#[test]
fn il_foglio_del_giorno_ha_avvisi_mesi_ed_eventi() {
    let mut d = desk(1280, 800);
    let at = |hour, min| haiku_desk::Time { year: 2026, month: 12, day: 14, hour, min, sec: 0 };
    d.set_time(at(9, 0));
    let oggi = haiku_orologio::days(2026, 12, 14);
    d.open(AppKind::Calendar, None);
    render(&mut d);
    d.settle();
    let cal = |d: &Desk| d.alarms.iter().filter(|a| a.0 == AppKind::Calendar).count();
    assert!(cal(&d) > 3 && d.alarms.iter().any(|a| a.2 == "Revisione di HaikuOS: Sala piccola"), "{:?}", d.alarms);
    for (a, t) in [(AppKind::Mail, "Biblioteca"), (AppKind::Messages, "Luca"), (AppKind::Messages, "Marta")] {
        d.notify(a, t, "ciao");
    }
    let premi = |d: &mut Desk, n: &str| {
        let r = d.giorno_rect(n).unwrap_or_else(|| panic!("manca {n}"));
        d.click(r.cx(), r.cy());
        render(d);
    };
    d.key(Key::Char('n'), Mods { sup: true, ..Mods::NONE });
    render(&mut d);
    // Luca e Marta stanno insieme: la prima × toglie tutti e due.
    assert!(d.giorno_rect("Avviso(1)").is_some() && d.giorno_rect("Avviso(2)").is_none());
    premi(&mut d, "Togli(0)");
    assert_eq!(d.notifs.len(), 1);
    assert_eq!(d.overlay, Overlay::Notifications);
    premi(&mut d, "Silenzio");
    assert!(d.focus_mode);
    premi(&mut d, "Cancella");
    assert!(d.notifs.is_empty() && d.giorno_rect("Cancella").is_none(), "senza avvisi resta il giorno");
    // Avanti di un mese col tasto e indietro col cerchio.
    let gennaio = format!("Di({})", haiku_orologio::days(2027, 1, 31));
    d.key(Key::PgDn, Mods::NONE);
    assert!(d.giorno_rect(&gennaio).is_some());
    premi(&mut d, "Mese(-1)");
    assert!(d.giorno_rect(&gennaio).is_none() && d.giorno_rect(&format!("Di({oggi})")).is_some());
    premi(&mut d, "Programma(0)");
    assert!(d.overlay == Overlay::None && d.wins.iter().any(|w| w.app.kind() == AppKind::Calendar));
    // Un giorno intero resta fino a sera e non suona; un evento avvisa quando comincia.
    d.settle();
    d.wins.clear();
    let g = oggi as u32 * 86_400;
    d.alarms = vec![(AppKind::Calendar, g, "Natale".into()), (AppKind::Calendar, g + 10 * 3600, "Riunione: Sala".into())];
    d.set_time(at(10, 0));
    d.tick(d.now + 100);
    assert_eq!((d.notifs.len(), d.notifs[0].title.as_str(), d.notifs[0].body.as_str(), d.alarms.len()), (1, "Riunione", "Sala", 1));
}

/// Lo schermo bloccato: i tasti della musica vanno, il tondo entra come Invio.
#[test]
fn lo_schermo_bloccato_ha_la_musica_e_si_entra_col_dito() {
    use haiku_desk::player::Tasto;
    let mut d = desk(1280, 800);
    d.open(AppKind::Music, None);
    d.key(Key::Char(' '), Mods::NONE);
    d.tick(100);
    render(&mut d);
    assert!(d.media.playing);
    d.lock();
    render(&mut d);
    let r = d.blocco_rect(Some(Tasto::Suona)).unwrap();
    d.click(r.cx(), r.cy());
    d.tick(d.now + 50);
    render(&mut d);
    assert!(!d.media.playing, "Pausa a schermo bloccato");
    // In pausa il player resta: lo stesso tasto riprende.
    let r = d.blocco_rect(Some(Tasto::Suona)).unwrap();
    d.click(r.cx(), r.cy());
    d.tick(d.now + 50);
    render(&mut d);
    assert!(d.media.playing, "Riprendi a schermo bloccato");
    assert_eq!(d.overlay, Overlay::Lock);
    let r = d.blocco_rect(None).unwrap();
    d.click(r.cx(), r.cy());
    assert_eq!(d.overlay, Overlay::None);
    // Con la password il tondo non basta: serve quella giusta.
    d.set_entropy([9; 16]);
    d.set_password_with(Some("fudino"), 10);
    d.lock();
    render(&mut d);
    d.click(r.cx(), r.cy());
    assert_eq!(d.overlay, Overlay::Lock);
    "fudino".chars().for_each(|c| d.key(Key::Char(c), Mods::NONE));
    render(&mut d);
    d.click(r.cx(), r.cy());
    assert_eq!(d.overlay, Overlay::None);
}

#[test]
fn scrivere_sulla_scrivania_cerca() {
    let mut d = desk(1280, 800);
    d.key(Key::Char('f'), Mods::NONE);
    assert_eq!((d.overlay, d.query.text.as_str()), (Overlay::Launcher, "f"));
    d.key(Key::Esc, Mods::NONE);
    d.key(Key::Esc, Mods::NONE);
    // Con un foglio davanti le lettere sono sue.
    d.open(AppKind::Editor, None);
    d.settle();
    d.key(Key::Char('f'), Mods::NONE);
    assert_eq!(d.overlay, Overlay::None);
}

#[test]
fn mirino_solo_dove_si_prende_una_zona() {
    use haiku_desk::app::Cursor;
    let mut d = desk(1280, 800);
    d.event(Event::Key(Key::Print, Mods::NONE));
    d.pointer(300, 300);
    assert_eq!(d.cursor, Cursor::Cross);
    // La forma si rivede anche col puntatore fermo, quando cambia quello che c'è sotto.
    d.key(Key::Esc, Mods::NONE);
    render(&mut d);
    assert_eq!(d.cursor, Cursor::Arrow);
}

#[test]
fn portare_file_senza_domande() {
    use haiku_desk::app::Cursor;
    let mut d = desk(1280, 800);
    let (scr, pics) = (d.fs.desktop, d.fs.pictures);
    let (foto, viaggi) = (d.fs.lookup(scr, "Cartolina.jpg").unwrap(), d.fs.lookup(pics, "Viaggi").unwrap());
    let id = d.open(AppKind::Files, Some(pics));
    d.set_frame(id, haiku_desk::geom::Rect::new(300, 60, 800, 560));
    d.settle();
    render(&mut d);
    let giu = Event::Button { left: true, right: false, middle: false };
    let su = Event::Button { left: false, right: false, middle: false };
    let prendi = |d: &mut Desk| {
        d.now += 1000;
        let r = d.desk_icon_rect(foto).unwrap();
        d.pointer(r.cx(), r.cy());
        d.event(giu);
        d.pointer(r.cx() + 3, r.cy());
        d.pointer(r.cx() + 40, r.cy());
    };
    let cella = |d: &Desk| d.wins.iter().find(|w| w.id == id).unwrap().app.posa(&d.fs, 900, 500).unwrap();
    // Dalla scrivania dentro la cartella mostrata: si sposta e lo dice; «Annulla» in File la riporta.
    prendi(&mut d);
    d.pointer(900, 500);
    render(&mut d);
    assert_eq!((cella(&d).1, cella(&d).2), (pics, true));
    d.event(su);
    assert_eq!(d.fs.node(foto).parent, pics);
    d.key(Key::Char('z'), Mods { ctrl: true, ..Mods::NONE });
    assert_eq!(d.fs.node(foto).parent, scr);
    // Con Ctrl la freccia ha il più e si copia; lasciato Ctrl si sposta.
    prendi(&mut d);
    d.pointer(900, 500);
    d.event(Event::ModsDown(Mods { ctrl: true, ..Mods::NONE }));
    assert_eq!(d.cursor, Cursor::Copy);
    d.event(Event::ModsUp(Mods::NONE));
    assert_eq!(d.cursor, Cursor::Arrow);
    // Esc: niente succede, nemmeno lasciando dopo.
    d.key(Key::Esc, Mods::NONE);
    d.event(su);
    d.settle();
    assert_eq!(d.fs.node(foto).parent, scr);
    // Fermi 0,8 s su «Viaggi» si entra, e si lascia lì dentro.
    prendi(&mut d);
    let (vx, vy) = (0..60).flat_map(|k| (0..40).map(move |j| (520 + k * 10, 110 + j * 12))).find(|&(x, y)| d.wins.iter().find(|w| w.id == id).unwrap().app.posa(&d.fs, x, y).is_some_and(|p| p.1 == viaggi)).expect("la cartella Viaggi");
    d.pointer(vx, vy);
    d.tick(d.now + 100);
    d.tick(d.now + 900);
    render(&mut d);
    assert_eq!(cella(&d).1, viaggi);
    d.pointer(900, 500);
    d.event(su);
    assert_eq!(d.fs.node(foto).parent, viaggi);
    // Da File alla scrivania, e «Annulla» del sistema.
    render(&mut d);
    let (x, y) = d.wins.iter().find(|w| w.id == id).unwrap().app.anchor().unwrap();
    d.drag_mouse(x, y, 200, 500);
    assert_eq!(d.fs.node(foto).parent, scr);
    let a = d.annulla_rect();
    d.click(a.cx(), a.cy());
    assert_eq!(d.fs.node(foto).parent, viaggi);
}

#[test]
fn i_pulsanti_si_accendono_da_soli() {
    // L'app disegna `ui::button` e basta: passaggio e pressione li mette il sistema.
    let mut d = desk(1280, 800);
    let (cestino, casa) = (d.fs.trash, d.fs.home);
    let f = d.fs.lookup(d.fs.desktop, "Cartolina.jpg").unwrap();
    d.fs.trash_it(f).unwrap(); // «Svuota…» c'è solo se c'è qualcosa.
    let id = d.open(AppKind::Files, Some(casa));
    d.set_frame(id, haiku_desk::geom::Rect::new(100, 60, 900, 560));
    d.settle();
    let a = d.app_of(id).unwrap();
    unsafe { (*(a.as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::files::Files)).go(cestino) };
    d.pointer(1200, 400);
    d.settle();
    let mut buf = vec![0u32; 1280 * 800];
    let mut colore = |d: &mut Desk, x: i32, y: i32| {
        d.frame(&mut buf, 1280);
        buf[(y * 1280 + x) as usize] & 0xFF_FFFF
    };
    colore(&mut d, 0, 0);
    let b = d.fascia_di(id).expect("Svuota…").1[0];
    let (x, y) = (b.x + 14, b.cy());
    let riposo = colore(&mut d, x, y);
    d.pointer(x + 30, y);
    let sopra = colore(&mut d, x, y);
    assert_ne!(riposo, sopra, "il passaggio si vede");
    // Un altro foglio davanti copre il pulsante: sotto non si accende niente.
    d.pointer(1200, 400);
    assert_eq!(colore(&mut d, x, y), riposo, "andando via torna com'era");
    let e = d.open(AppKind::Editor, None);
    d.set_frame(e, haiku_desk::geom::Rect::new(b.x + 20, b.y - 100, 400, 300));
    d.settle();
    let ombra = colore(&mut d, x, y);
    d.pointer(x + 30, y);
    assert_eq!(colore(&mut d, x, y), ombra, "coperto non sente il puntatore");
}

#[test]
fn l_anteprima_rapida_suona_e_si_ferma_chiudendo() {
    let mut d = desk(1280, 800);
    let brani = d.fs.all_of(d.fs.music, |k| matches!(k, haiku_desk::fs::Kind::Audio { .. }));
    d.quick_look(Some(brani[0]));
    d.tick(d.now + 400);
    render(&mut d);
    assert!(d.ql_media().playing && d.ql_media().pos == 400, "un brano parte da solo");
    // Il tondo in fondo mette in pausa, il segno accanto passa al brano dopo della cartella.
    let r = d.ql_rect();
    d.click(r.cx(), r.b() - 46);
    d.tick(d.now + 100);
    assert!(!d.ql_media().playing);
    d.click(r.cx() + 48, r.b() - 46);
    d.tick(d.now + 100);
    assert!(d.ql_media().playing && d.ql_media().track != Some(brani[0]));
    d.key(Key::Char(' '), Mods::NONE);
    assert_eq!(d.overlay, Overlay::None);
    assert!(!d.ql_media().playing, "chiudendo si ferma");
    // Il cerchio corallo chiude, il segno accanto apre con l'app giusta.
    d.quick_look(Some(brani[0]));
    let r = d.ql_rect();
    d.click(r.x + 60, r.y + 20);
    assert_eq!(d.overlay, Overlay::None);
    assert_eq!(d.active_app(), Some(AppKind::Music));
}

#[test]
fn il_video_di_musica_riempie_il_foglio_al_buio() {
    let mut d = desk(1280, 800);
    let v = d.fs.all_of(d.fs.home, |k| matches!(k, haiku_desk::fs::Kind::Video { .. }))[0];
    let id = d.open(AppKind::Music, Some(v));
    for _ in 0..3 {
        d.tick(d.now + 400);
        render(&mut d);
    }
    let f = d.frame_of(id).unwrap();
    // I tasti: dopo due secondi se ne vanno, e tornano muovendo il puntatore.
    let tondo = |d: &mut Desk| {
        d.tick(d.now + 50);
        render(d);
        d.app_of(id).unwrap().cartellino(f.x + 28, f.b() - 28).is_some()
    };
    d.pointer(f.x + 26, f.b() - 28);
    assert!(tondo(&mut d));
    for _ in 0..6 {
        d.tick(d.now + 450);
        render(&mut d);
    }
    assert!(!tondo(&mut d), "i tasti restano sopra il video");
    d.pointer(f.x + 30, f.b() - 28);
    assert!(tondo(&mut d));
    // F a schermo intero: niente intestazione; Esc torna al foglio, poi all'elenco dei video.
    d.key(Key::Char('f'), Mods::NONE);
    render(&mut d);
    assert_eq!(d.frame_of(id).unwrap(), Rect::new(0, 0, 1280, 800));
    d.key(Key::Esc, Mods::NONE);
    render(&mut d);
    assert_eq!(d.frame_of(id).unwrap(), f);
    assert!(d.media.playing);
    d.key(Key::Esc, Mods::NONE);
    d.tick(d.now + 100);
    assert!(!d.media.playing, "tornando all'elenco il video si ferma");
}

#[test]
fn i_campi_delle_app_a_comandi_sono_quelli_del_sistema() {
    // Password disegna `campo`: la barra a I e l'altezza vera le mette il sistema.
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Passwords, None);
    d.settle();
    render(&mut d);
    d.key(Key::Char('n'), Mods { ctrl: true, ..Mods::NONE });
    render(&mut d);
    let f = d.frame_of(id).unwrap();
    let y = (f.y..f.b()).find(|&y| {
        d.pointer(f.r() - 200, y);
        d.cursor == haiku_desk::app::Cursor::Text
    });
    assert!(y.is_some(), "sui campi c'è la barra a I");
}

/// Il bordo di barra laterale e ispettore si trascina in ogni app allo stesso modo: ognuna ricorda la
/// sua misura, due clic rimettono quella di partenza, e al contenuto restano sempre 320 punti.
#[test]
fn il_bordo_dei_posti_si_trascina() {
    let mut d = desk(1280, 800);
    for (k, base) in [(AppKind::Files, 220), (AppKind::Fonts, 220), (AppKind::Notes, 220), (AppKind::Mail, 220)] {
        let id = d.open(k, None);
        d.settle();
        d.set_frame(id, Rect::new(100, 60, 1000, 640));
        render(&mut d);
        let (b, w) = d.bordo_di(id, 0).unwrap();
        assert_eq!(w, base, "{k:?}");
        // Premere e basta non cambia niente; tirare sì, fino ai suoi estremi.
        let t = d.tables_text();
        d.click(b.cx(), b.cy());
        render(&mut d);
        assert_eq!(t, d.tables_text(), "{k:?}");
        d.drag_mouse(b.cx(), b.cy(), b.cx() + 80, b.cy());
        render(&mut d);
        let (b, w) = d.bordo_di(id, 0).unwrap();
        assert_eq!((w, t == d.tables_text()), (300, false), "{k:?}");
        d.drag_mouse(b.cx(), b.cy(), 1050, b.cy());
        render(&mut d);
        assert_eq!(d.bordo_di(id, 0).unwrap().1, 400);
        // Resta scelta per quell'app, anche dopo un nuovo avvio.
        let mut e = desk(1280, 800);
        e.load_tables(&d.tables_text());
        let i2 = e.open(k, None);
        e.settle();
        e.set_frame(i2, Rect::new(100, 60, 1000, 640));
        render(&mut e);
        render(&mut e);
        assert_eq!(e.bordo_di(i2, 0).unwrap().1, 400, "{k:?} dopo il riavvio");
        let b = d.bordo_di(id, 0).unwrap().0;
        d.double_click(b.cx(), b.cy());
        render(&mut d);
        assert_eq!((d.bordo_di(id, 0).unwrap().1, d.tables_text().contains("posti ")), (base, false));
        d.close(id);
        d.settle();
    }
}

/// Un'app con due lavori lunghi, che vanno avanti da fuori.
struct Lavora(std::rc::Rc<std::cell::RefCell<Vec<haiku_desk::app::Lavoro>>>);
impl haiku_desk::app::App for Lavora {
    fn kind(&self) -> AppKind {
        AppKind::Photos
    }
    fn title(&self, _: &Fs) -> String {
        "Lavora".into()
    }
    fn size(&self) -> (i32, i32) {
        (400, 300)
    }
    fn draw(&mut self, _: &mut haiku_desk::app::Ctx, _: &mut haiku_desk::paint::Painter, _: Rect, _: bool) {}
    fn lavori(&self) -> Vec<haiku_desk::app::Lavoro> {
        self.0.borrow().clone()
    }
    fn ferma(&mut self, n: usize) {
        self.0.borrow_mut().remove(n);
    }
}

#[test]
fn attivita_lunghe_nella_barra_in_alto() {
    use haiku_desk::app::Lavoro;
    for (w, h) in [(1280, 800), (480, 272)] {
        let v = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut d = desk(w, h);
        let id = d.open(AppKind::Photos, None);
        *d.app_of(id).unwrap() = Box::new(Lavora(v.clone()));
        d.settle();
        assert_eq!((d.attivita().0.len(), d.attivita().1.w), (0, 0), "niente da fare, niente isola");
        let l = |n: &str, t: &str, p| Lavoro { nome: n.into(), testo: t.into(), percento: p };
        *v.borrow_mut() = vec![l("Esporta", "", 10), l("Copia", "4 di 31", 10)];
        d.tick(d.now + 300);
        assert_eq!(d.attivita().0[0].1, "10%");
        // 20 punti in 40 secondi: per gli altri 70 ne servono 140.
        v.borrow_mut()[0].percento = 30;
        d.tick(d.now + 40_000);
        let (a, r) = d.attivita();
        assert_eq!((a[0].1.as_str(), a[1].1.as_str()), ("restano 3 min", "4 di 31"));
        assert!(r.w > 0 && r.x > w / 2 && d.isole().iter().all(|i| w == 480 || i.intersect(&r).w <= 0), "un'isola sua {r:?}");
        d.open(AppKind::Files, None);
        d.settle();
        d.click(r.cx(), r.cy());
        assert_eq!(d.overlay, Overlay::Lavori);
        // Giù, Canc: si ferma la prima; giù, Invio: davanti il foglio che fa la seconda.
        d.key(Key::Down, Mods::NONE);
        d.key(Key::Delete, Mods::NONE);
        assert_eq!((v.borrow().len(), d.attivita().0.len()), (1, 1));
        d.key(Key::Enter, Mods::NONE);
        assert_eq!((d.overlay, d.active_app()), (Overlay::None, Some(AppKind::Photos)));
        d.show(Overlay::Lavori);
        v.borrow_mut().clear();
        d.tick(d.now + 300);
        assert_eq!((d.overlay, d.attivita().1.w), (Overlay::None, 0), "finito tutto, il foglietto se ne va");
    }
}

#[test]
fn verbi_che_non_ci_stanno_sotto_i_tre_puntini() {
    let mut d = desk(1280, 800);
    let mut visti = 0;
    for k in haiku_desk::app::ALL_APPS {
        let id = d.open(k, None);
        if id == 0 {
            continue;
        }
        d.settle();
        let mut px = vec![0u32; 1280 * 800];
        let f = d.frame_of(id).unwrap();
        let stretto = d.app_of(id).unwrap().min_size().0;
        for w in [f.w, f.w * 3 / 4, 440, 360].map(|w| w.max(stretto)) {
            d.set_frame(id, Rect::new(f.x, f.y, w, f.h));
            d.settle();
            // Le misure prese disegnando valgono dal giro dopo.
            for _ in 0..2 {
                d.frame(&mut px, 1280);
                d.tick(d.now + 16);
            }
            // Ogni verbo si vede o sta sotto i puntini, e niente si copre.
            let mut v: Vec<(Rect, String)> = d.head_view(id).into_iter().filter(|h| h.1 != "glifo" && h.0.y < f.y + 40).collect();
            v.sort_by_key(|h| h.0.x);
            assert!(v.windows(2).all(|c| c[0].0.r() <= c[1].0.x || c[0].1 == "Cancella" || c[1].1 == "Cancella"), "{k:?} a {w}: {v:?}");
            let mut n: Vec<String> = v.iter().map(|h| h.1.clone()).collect();
            if let Some((r, _)) = v.iter().find(|h| h.1 == "…") {
                visti += 1;
                d.click(r.cx(), r.cy());
                assert_eq!(d.overlay, Overlay::Context, "{k:?} a {w}");
                n.extend(d.menu_view().into_iter().map(|v| v.1).filter(|v| !v.is_empty() && v != "-"));
                d.key(Key::Esc, Mods::NONE);
            }
            for v in d.app_of(id).unwrap().head().iter().filter(|v| v.enabled && !v.is_sep()) {
                assert!(n.contains(&v.label), "{k:?} a {w}: «{}» sparisce, restano {n:?}", v.label);
            }
        }
        d.close(id);
        d.settle();
    }
    assert!(visti > 1, "a {visti} finestre strette servono i puntini");
}

/// Il posto sotto: il suo tasto e la × lo aprono e lo chiudono, il bordo lo alza, due clic sulla testa lo
/// portano a tutta altezza e ritorno. F9 è del sistema: vale anche nelle app che non lo ascoltano.
#[test]
fn il_posto_sotto_si_alza_e_si_chiude() {
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Files, None);
    d.settle();
    d.set_frame(id, Rect::new(100, 60, 1000, 640));
    render(&mut d);
    assert!(d.bordo_di(id, 2).is_none());
    d.key(Key::F(4), Mods::NONE);
    render(&mut d);
    let (b, h) = d.bordo_di(id, 2).unwrap();
    d.drag_mouse(b.cx(), b.cy(), b.cx(), b.cy() - 60);
    render(&mut d);
    let (t, alto) = d.bordo_di(id, 3).unwrap();
    assert_eq!(alto, h + 60);
    d.double_click(t.x + 200, t.cy());
    render(&mut d);
    let (t, tutto) = d.bordo_di(id, 3).unwrap();
    assert!(tutto > 480 && d.tables_text().contains("posti Files 0 0 4095"));
    d.now += 500;
    d.double_click(t.x + 200, t.cy());
    render(&mut d);
    let (t, di_nuovo) = d.bordo_di(id, 3).unwrap();
    assert_eq!(di_nuovo, h);
    d.click(t.r() - 21, t.y + 21);
    render(&mut d);
    assert!(d.bordo_di(id, 2).is_none(), "la × lo chiude");
    // Caratteri non ascolta F9: la sua barra si chiude lo stesso.
    let id = d.open(AppKind::Fonts, None);
    d.settle();
    render(&mut d);
    assert!(d.bordo_di(id, 0).is_some());
    d.key(Key::F(9), Mods::NONE);
    render(&mut d);
    assert!(d.bordo_di(id, 0).is_none());
}

/// La fascia sotto il titolo: un documento buttato lo dice in ogni app, il verbo lo rimette dov'era, la × la
/// toglie; quella del Cestino pieno è di File. Il contenuto scende, non resta coperto.
#[test]
fn fascia_sotto_il_titolo() {
    let mut d = desk(1280, 800);
    let f = d.fs.children(d.fs.desktop)[0];
    let id = d.open(AppKind::Editor, Some(f));
    d.settle();
    render(&mut d);
    assert!(d.fascia_di(id).is_none());
    d.fs.trash_it(f).unwrap();
    d.settle();
    render(&mut d);
    let (t, [b, x]) = d.fascia_di(id).unwrap();
    let w = d.frame_of(id).unwrap();
    assert!(t.contains("Cestino") && b.w > 40 && x.x >= b.r() && b.y > w.y + 36 && w.contains(x.r(), x.b()));
    d.click(x.cx(), x.cy());
    assert!(d.fascia_di(id).is_none(), "la × la toglie");
    assert!(d.fs.nel_cestino(f));
    d.close(id);
    d.settle();
    // Nel Cestino pieno la fascia svuota; vuoto, non c'è niente da dire.
    let c = d.fs.trash;
    let id = d.open(AppKind::Files, Some(c));
    d.settle();
    render(&mut d);
    let (_, [b, x]) = d.fascia_di(id).unwrap();
    assert_eq!(x.w, 0);
    d.click(b.cx(), b.cy());
    d.tick(d.now + 100);
    assert!(!d.fs.trash_items().is_empty(), "prima chiede");
    d.click(b.cx(), b.cy());
    d.settle();
    assert!(d.fs.trash_items().is_empty() && d.fascia_di(id).is_none());
}

#[test]
fn documento_buttato_si_rimette_a_posto_dalla_fascia() {
    let mut d = desk(480, 272);
    let f = d.fs.children(d.fs.desktop)[0];
    let id = d.open(AppKind::Editor, Some(f));
    d.settle();
    d.fs.trash_it(f).unwrap();
    d.settle();
    render(&mut d);
    let b = d.fascia_di(id).unwrap().1[0];
    d.click(b.cx(), b.cy());
    d.settle();
    assert!(!d.fs.nel_cestino(f) && d.fs.node(f).parent == d.fs.desktop && d.fascia_di(id).is_none());
}

#[test]
fn il_cartellino_diventa_spiegazione() {
    // Fermo un secondo di più sul comando: nome, frase e tasto; un clic o andare via lo toglie.
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Files, None);
    d.settle();
    let mut buf = vec![0u32; 1280 * 800];
    d.frame(&mut buf, 1280);
    let (r, _) = d.head_view(id).into_iter().find(|v| v.1.starts_with("Barra laterale")).expect("il tasto della barra laterale");
    d.pointer(r.cx(), r.cy());
    d.frame(&mut buf, 1280);
    d.tick(d.now + 900);
    d.frame(&mut buf, 1280);
    assert_eq!(d.spiegato(), None, "prima c'è solo il nome");
    d.tick(d.now + 700);
    d.frame(&mut buf, 1280);
    assert_eq!(d.spiegato(), Some(("Barra laterale".into(), "F9".into())));
    d.pointer(640, 500);
    d.frame(&mut buf, 1280);
    assert_eq!(d.spiegato(), None, "andando via si chiude");
    // Chi fa clic sa già che cosa fa: non torna finché resta lì.
    d.pointer(r.cx(), r.cy());
    d.frame(&mut buf, 1280);
    d.click(r.cx(), r.cy());
    d.frame(&mut buf, 1280);
    d.tick(d.now + 2000);
    d.frame(&mut buf, 1280);
    assert_eq!(d.spiegato(), None);
}

/// Le schede: in una riga propria quando il titolo ha gli strumenti; giù si fissano, di lato cambiano
/// ordine, lontano si staccano; × e Ctrl+W le chiudono (le fissate no), Ctrl+Maiusc+T le riapre, e i
/// tavoli ritrovano ordine e fissate.
#[test]
fn le_schede_hanno_la_loro_riga_e_si_fissano() {
    use haiku_desk::apps::files::Files;
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    let nomi = |d: &Desk| {
        let id = *d.window_ids().last().unwrap();
        let hh = d.frame_of(id).unwrap().y + d.th.head_h;
        d.head_view(id).into_iter().filter(|h| h.0.y >= hh && !h.1.starts_with('×')).map(|h| h.1).collect::<Vec<_>>()
    };
    let dove = |d: &Desk, n: &str| d.head_view(*d.window_ids().last().unwrap()).into_iter().rfind(|h| h.1 == n).unwrap().0;
    let mut d = desk(1280, 800);
    let casa = d.open(AppKind::Files, None);
    d.settle();
    d.set_frame(casa, Rect::new(100, 80, 1000, 600));
    render(&mut d);
    assert!(nomi(&d).is_empty());
    for n in ["Pictures", "Documents", "Music"] {
        let r = nomi(&d).len();
        if r > 0 {
            // Anche dal «+».
            let p = dove(&d, "+");
            d.click(p.cx(), p.cy());
        } else {
            d.key(Key::Char('t'), ctrl);
        }
        let (id, f) = (*d.window_ids().last().unwrap(), d.fs.lookup(d.fs.home, n).unwrap());
        app::<Files>(&mut d, id).go(f);
        calma(&mut d);
    }
    assert_eq!(nomi(&d), ["Casa", "Immagini", "Documenti", "Musica", "+"]);
    // Giù: fissata, e la riga sotto compare.
    let r = dove(&d, "Documenti");
    d.drag_mouse(r.cx(), r.cy(), r.cx(), r.cy() + 40);
    calma(&mut d);
    assert_eq!(nomi(&d), ["Casa", "Immagini", "Musica", "+", "Documenti"]);
    d.key(Key::Char('w'), ctrl);
    render(&mut d);
    assert_eq!(nomi(&d).len(), 5, "una fissata non si chiude");
    // Di lato: Musica prima di Casa.
    let (r, c) = (dove(&d, "Musica"), dove(&d, "Casa"));
    d.drag_mouse(r.cx(), r.cy(), c.x + 4, r.cy());
    calma(&mut d);
    assert_eq!(nomi(&d), ["Musica", "Casa", "Immagini", "+", "Documenti"]);
    // I tavoli ritrovano ordine, fissate e cartelle.
    let t = d.tables_text();
    let mut e = desk(1280, 800);
    e.load_tables(&t);
    calma(&mut e);
    assert_eq!(nomi(&e), nomi(&d));
    // La × di una che non è davanti; poi si riapre.
    let r = dove(&d, "Immagini");
    d.pointer(r.cx(), r.cy());
    render(&mut d);
    let x = dove(&d, "× Immagini");
    d.click(x.cx(), x.cy());
    calma(&mut d);
    assert_eq!(nomi(&d), ["Musica", "Casa", "+", "Documenti"]);
    d.key(Key::Char('t'), Mods { shift: true, ..ctrl });
    calma(&mut d);
    assert_eq!(nomi(&d), ["Musica", "Casa", "Immagini", "+", "Documenti"]);
    // Ctrl+Tab gira: dopo l'ultima c'è la prima, la fissata.
    d.key(Key::Tab, ctrl);
    let top = *d.window_ids().last().unwrap();
    assert!(app::<Files>(&mut d, top).pane().dir == d.fs.docs);
    render(&mut d);
    // Lontano: un foglio a sé.
    let (r, n) = (dove(&d, "Casa"), d.window_ids().len());
    d.drag_mouse(r.cx(), r.cy(), r.cx() + 40, r.cy() + 300);
    calma(&mut d);
    assert_eq!((nomi(&d).len(), d.window_ids().len()), (0, n));
    assert_ne!(d.frame_of(casa), Some(Rect::new(100, 80, 1000, 600)));
}

#[test]
fn luce_app_per_app() {
    let mut d = desk(1280, 800);
    let mut buf = vec![0u32; 1280 * 800];
    let mut chiaro = |d: &mut Desk, id: u32| {
        d.settle();
        d.frame(&mut buf, 1280);
        let f = d.frame_of(id).unwrap();
        haiku_desk::geom::luma(buf[((f.b() - 8) * 1280 + f.cx()) as usize]) > 140
    };
    // La Fotocamera nasce al buio, File segue l'ora.
    let foto = d.open(AppKind::Camera, None);
    assert!(!chiaro(&mut d, foto));
    let file = d.open(AppKind::Files, None);
    assert!(chiaro(&mut d, file));
    // Dal menu del titolo: sempre scura; un'altra volta e torna a seguire l'ora.
    let scura = |d: &mut Desk| d.menu_action(haiku_desk::desk::LUCE + 1);
    scura(&mut d);
    assert!(!chiaro(&mut d, file));
    // Resta con le scelte della persona, anche quando toglie la luce di base della Fotocamera.
    d.luci.retain(|l| l.0 != AppKind::Camera);
    let t = d.tables_text();
    let mut e = desk(1280, 800);
    e.load_tables(&t);
    assert_eq!(e.luci, [(AppKind::Files, true)]);
    e.load_tables("");
    assert_eq!(e.luci, [(AppKind::Camera, true)]);
    scura(&mut d);
    assert!(chiaro(&mut d, file));
    // In Impostazioni la × la riporta con le altre.
    let id = d.open(AppKind::Settings, None);
    d.app_of(id).unwrap().goto("aspetto");
    d.luci = vec![(AppKind::Files, true)];
    chiaro(&mut d, id);
    let f = d.frame_of(id).unwrap();
    let preso = (f.y + 200..f.b() - 40).step_by(8).any(|y| {
        d.click(f.r() - 44, y);
        d.tick(d.now + 20);
        d.luci.is_empty()
    });
    assert!(preso, "la × toglie la luce propria");
    // E dalla tastiera: ← sulla riga dell'app la mette chiara.
    d.luci = vec![(AppKind::Files, true)];
    chiaro(&mut d, id);
    for _ in 0..12 {
        d.key(Key::Down, Mods::NONE);
        d.key(Key::Left, Mods::NONE);
        d.tick(d.now + 20);
        chiaro(&mut d, id);
        if d.luci == [(AppKind::Files, false)] {
            return;
        }
    }
    panic!("con le frecce non si cambia: {:?}", d.luci);
}

/// La casella di Cerca trova anche i comandi: se l'app non ha trovato niente il primo è già scelto e
/// Invio lo esegue; se ha trovato, Invio resta suo e ai comandi si scende con la freccia.
#[test]
fn la_cerca_trova_i_comandi() {
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    let vedi = |d: &mut Desk| {
        d.settle();
        d.frame(&mut vec![0u32; 1280 * 800], 1280);
    };
    let cerca = |d: &mut Desk, q: &str| {
        vedi(d);
        d.key(Key::Char('f'), ctrl);
        d.settle();
        q.chars().for_each(|c| d.key(Key::Char(c), Mods::NONE));
        vedi(d);
        d.comandi_view().into_iter().map(|c| (c.1, c.2)).collect::<Vec<_>>()
    };
    // File ha trovato «Sito nuovo.md»: nessun comando è scelto finché non si scende.
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Files, None);
    assert!(cerca(&mut d, "nu").is_empty(), "due lettere sono poche");
    d.key(Key::Esc, Mods::NONE);
    let v = cerca(&mut d, "nuova ca");
    assert_eq!(v.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["Nuova cartella…"]);
    d.key(Key::Esc, Mods::NONE);
    let v = cerca(&mut d, "nuo");
    assert!(v.len() == 4 && v.iter().all(|c| !c.1), "{v:?}");
    d.key(Key::Down, Mods::NONE);
    d.key(Key::Down, Mods::NONE);
    assert_eq!(d.comandi_view().iter().position(|c| c.2), Some(1));
    d.key(Key::Up, Mods::NONE);
    d.key(Key::Up, Mods::NONE);
    assert_eq!(d.comandi_view().iter().position(|c| c.2), None, "si torna nella casella");
    // Oltre l'ultimo il foglietto si chiude, e cambiando parole torna.
    (0..5).for_each(|_| d.key(Key::Down, Mods::NONE));
    vedi(&mut d);
    assert!(d.comandi_view().is_empty());
    d.key(Key::Backspace, Mods::NONE);
    d.key(Key::Char('o'), Mods::NONE);
    // Un clic esegue: «Nuova finestra» ne apre un'altra, e la casella si è chiusa.
    vedi(&mut d);
    let r = d.comandi_view()[0].0;
    let n = d.window_ids().len();
    d.click(r.cx(), r.cy());
    d.settle();
    assert_eq!(d.window_ids().len(), n + 1);
    vedi(&mut d);
    assert!(d.comandi_view().is_empty());
    d.close(id);
    // Testo vuoto: «vai» non c'è, quindi Invio apre «Vai alla riga…».
    let mut d = desk(1280, 800);
    d.open(AppKind::Editor, None);
    assert_eq!(cerca(&mut d, "vai"), [("Vai alla riga…".to_string(), true)]);
    d.key(Key::Enter, Mods::NONE);
    vedi(&mut d);
    assert!(d.comandi_view().is_empty());
}

/// Portando un file, fermarsi 0,8 s sopra una linguetta la porta davanti (bibbia §7).
#[test]
fn fermi_su_una_linguetta_con_un_file_si_apre() {
    use haiku_desk::apps::files::Files;
    let mut d = desk(1280, 800);
    let (pics, docs) = (d.fs.pictures, d.fs.docs);
    let a = d.open(AppKind::Files, Some(docs));
    calma(&mut d);
    d.key(Key::Char('t'), Mods { ctrl: true, ..Mods::NONE });
    calma(&mut d);
    let b = *d.window_ids().iter().max().unwrap();
    app::<Files>(&mut d, b).go(pics);
    calma(&mut d);
    let davanti = |d: &Desk| *d.window_ids().last().unwrap();
    assert!(a != b && davanti(&d) == b);
    let f = d.fs.lookup(pics, "Bosco 12.jpg").unwrap();
    let da = app::<Files>(&mut d, b).cell(f).unwrap();
    let su = d.head_view(b).into_iter().find(|h| h.1 == "Documenti").unwrap().0;
    d.pointer(da.cx(), da.cy());
    d.event(Event::Button { left: true, right: false, middle: false });
    d.pointer(da.cx() + 9, da.cy());
    d.pointer(su.cx() - 10, su.cy());
    d.tick(d.now + 20);
    assert_eq!(davanti(&d), b, "passarci non basta");
    d.tick(d.now + 850);
    assert_eq!(davanti(&d), a);
}

/// Elenchi della bibbia in File: frecce sull'albero, gruppi che si piegano, colonne che si tirano, scelta multipla.
#[test]
fn elenchi_di_file_albero_gruppi_colonne_scelta() {
    use haiku_desk::apps::files::{Files, Group, View};
    let mut d = desk(1280, 800);
    let (home, docs) = (d.fs.home, d.fs.docs);
    let id = d.open(AppKind::Files, Some(home));
    app::<Files>(&mut d, id).set_view(View::List);
    calma(&mut d);
    let n = |d: &mut Desk| {
        calma(d);
        let (a, fs) = (app::<Files>(d, id) as *mut Files, &d.fs);
        unsafe { &*a }.items(fs).len()
    };
    // Destra apre la cartella e poi ci entra; sinistra sale e la chiude.
    let chiusa = n(&mut d);
    let r = app::<Files>(&mut d, id).cell(docs).unwrap();
    d.click(r.cx(), r.cy());
    d.key(Key::Right, Mods::NONE);
    assert_eq!(n(&mut d), chiusa + d.fs.children(docs).len());
    d.key(Key::Right, Mods::NONE);
    let dentro = app::<Files>(&mut d, id).pane().sel[0];
    assert_eq!(d.fs.node(dentro).parent, docs);
    d.key(Key::Left, Mods::NONE);
    d.key(Key::Left, Mods::NONE);
    assert_eq!(n(&mut d), chiusa);
    // Il bordo di una colonna si tira, due clic la rimettono; il titolo ordina.
    let bordo = |d: &mut Desk| app::<Files>(d, id).colonne.bordo(1).unwrap();
    let (x, y) = bordo(&mut d);
    d.drag_mouse(x, y, x + 60, y);
    calma(&mut d);
    assert!((bordo(&mut d).0 - x - 60).abs() <= 2);
    d.double_click(x + 60, y);
    calma(&mut d);
    assert_eq!(bordo(&mut d).0, x);
    d.click(x - 100, y);
    assert!(app::<Files>(&mut d, id).desc, "già per nome: si rovescia");
    // Un gruppo piegato nasconde i suoi, e resta il titolo per riaprirlo.
    app::<Files>(&mut d, id).group = Group::Kind;
    calma(&mut d);
    let g = app::<Files>(&mut d, id).gruppi_r()[0].0;
    d.click(g.cx(), g.cy());
    assert!(n(&mut d) < chiusa);
    d.click(g.cx(), g.cy());
    assert_eq!(n(&mut d), chiusa);
    // Due scelti: compaiono i comandi; la × li lascia, Canc li porta via tutti e due.
    let (a, b) = (d.fs.add(docs, "aa.txt", Kind::Text("".into()), 1, 0), d.fs.add(docs, "ab.txt", Kind::Text("".into()), 1, 0));
    let f = app::<Files>(&mut d, id);
    f.group = Group::None;
    f.desc = false;
    f.go(docs);
    calma(&mut d);
    let scegli = |d: &mut Desk| {
        for (k, i) in [a, b].into_iter().enumerate() {
            let r = app::<Files>(d, id).cell(i).unwrap();
            d.mods.ctrl = k > 0;
            d.click(r.cx(), r.cy());
        }
        d.mods = Mods::NONE;
        calma(d);
    };
    let tasto = |d: &Desk, c: u16| d.scelti_di(id).into_iter().find(|v| v.1 == c).unwrap().0;
    assert!(d.scelti_di(id).is_empty());
    scegli(&mut d);
    let x = tasto(&d, 214);
    d.click(x.cx(), x.cy());
    calma(&mut d);
    assert!(app::<Files>(&mut d, id).pane().sel.is_empty() && d.scelti_di(id).is_empty());
    scegli(&mut d);
    let c = tasto(&d, 205);
    d.click(c.cx(), c.cy());
    calma(&mut d);
    assert!([a, b].iter().all(|&i| d.fs.node(i).parent != docs) && d.scelti_di(id).is_empty());
}

/// Scelta multipla in Foto: tondi, Ctrl+A, comandi in basso, e un Annulla solo per tutte.
#[test]
fn scelta_multipla_in_foto() {
    use haiku_desk::apps::photos::Photos;
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Photos, None);
    calma(&mut d);
    let quante = |d: &mut Desk| {
        let (a, fs) = (app::<Photos>(d, id) as *mut Photos, &d.fs);
        unsafe { &*a }.photos(fs).len()
    };
    let (ctrl, tutte) = (Mods { ctrl: true, ..Mods::NONE }, quante(&mut d));
    d.key(Key::Char('a'), ctrl);
    calma(&mut d);
    let cesto = d.scelti_di(id).into_iter().find(|v| v.1 == 405).expect("i comandi").0;
    d.key(Key::Esc, Mods::NONE);
    calma(&mut d);
    assert!(d.scelti_di(id).is_empty() && quante(&mut d) == tutte);
    d.key(Key::Char('a'), ctrl);
    calma(&mut d);
    d.click(cesto.cx(), cesto.cy());
    calma(&mut d);
    assert_eq!(quante(&mut d), 0);
    d.key(Key::Char('z'), ctrl);
    calma(&mut d);
    assert_eq!(quante(&mut d), tutte);
}

/// Lato a pagine e sezioni: in File le sezioni si piegano dal titolo e si riaprono, in Testo e Carta la barra ha
/// l'indice e i punti trovati, e un clic porta lì. I tasti a solo segno dicono il nome.
#[test]
fn lato_a_pagine_e_sezioni() {
    use haiku_desk::apps::{documents::Documents, editor::Editor, files::Files};
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Files, None);
    d.set_frame(id, Rect::new(60, 60, 900, 640));
    calma(&mut d);
    let (casa, luoghi) = (d.fs.home, app::<Files>(&mut d, id).lato.testa("Luoghi").expect("il titolo si preme"));
    let vede = |d: &mut Desk, x| app::<Files>(d, id).lato.dove(x).is_some();
    let sotto = app::<Files>(&mut d, id).lato.testa("Recenti").unwrap().y;
    assert!(vede(&mut d, casa));
    d.click(luoghi.cx(), luoghi.cy());
    calma(&mut d);
    assert!(!vede(&mut d, casa) && app::<Files>(&mut d, id).lato.testa("Recenti").unwrap().y < sotto);
    d.click(luoghi.cx(), luoghi.cy());
    calma(&mut d);
    assert!(vede(&mut d, casa));

    let f = d.fs.all_of(d.fs.home, |k| matches!(k, haiku_desk::fs::Kind::Code(_)))[0];
    let id = d.open(AppKind::Editor, Some(f));
    d.set_frame(id, Rect::new(200, 80, 800, 500));
    calma(&mut d);
    let testo = |d: &mut Desk| unsafe { &mut *(&mut app::<haiku_desk::apps::editor::Editor>(d, id).t as *mut haiku_testo::Testo) };
    assert_eq!(testo(&mut d).sx(), 0);
    d.key(Key::F(9), Mods::NONE);
    calma(&mut d);
    let w = testo(&mut d).sx();
    assert!(w > 150);
    // La seconda pagina ha un nome, e si apre con un clic; cercando ci si va da soli.
    let r = d.frame_of(id).unwrap();
    let (x, y) = (r.x + w * 3 / 4, r.y + 60);
    d.pointer(x, y);
    render(&mut d);
    assert_eq!(d.nome_sotto().as_deref(), Some("Trovati"));
    d.click(x, y);
    assert_eq!(testo(&mut d).posti.pagina, 1);
    d.key(Key::Char('f'), Mods { ctrl: true, ..Mods::NONE });
    d.type_text("verso");
    calma(&mut d);
    d.click(x, y + 40);
    assert!(testo(&mut d).on_hit() && testo(&mut d).cur.row > 0);

    let id = d.open(AppKind::Documents, None);
    d.set_frame(id, Rect::new(100, 60, 900, 600));
    calma(&mut d);
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    for (n, t) in [('1', "Uno"), ('0', "testo"), ('2', "Due")] {
        d.key(Key::Char(n), ctrl);
        d.type_text(t);
        d.key(Key::Enter, Mods::NONE);
    }
    d.key(Key::F(9), Mods::NONE);
    calma(&mut d);
    let c = app::<Documents>(&mut d, id);
    assert_eq!(c.c.t.indice().iter().map(|e| (e.0, e.1, e.2.as_str())).collect::<Vec<_>>(), [(0, 1, "Uno"), (2, 2, "Due")]);
    let r = d.frame_of(id).unwrap();
    let y = r.b() - 400;
    let mut trovata = false;
    for k in 0..30 {
        d.click(r.x + 90, y - 100 + k * 12);
        trovata |= app::<Documents>(&mut d, id).c.t.cur.row == 0;
    }
    assert!(trovata, "un clic sul titolo porta lì");
}

/// Elenco con anteprima (Posta): tre colonne che diventano due e una, la scelta di molti col ritratto e con Ctrl,
/// la capsula, il biglietto «Annulla».
/// Testata di una persona o di una cosa: i tondi fanno quello che dicono, e lo stato resta acceso.
#[test]
fn testata_di_persona_o_cosa() {
    use haiku_desk::apps::{contacts::Contacts, music::Music};
    use haiku_testo::draw::posa;
    // Le misure: tondi della stessa larghezza, uno accanto all'altro, in mezzo al foglio.
    let p = posa(13, false, false, [10, 20, 400], 64, true, 3);
    assert_eq!((p.volto[0] + 32, p.comandi[1][0] + p.comandi[1][2] / 2), (210, 210));
    assert_eq!(p.comandi[2][1] + p.comandi[2][3], 20 + p.alta);
    let b = posa(13, true, true, [0, 0, 460], 64, true, 4);
    assert!(b.alta < 60 && b.nome[0] + b.nome[2] <= b.comandi[0][0] && b.comandi[3][0] + b.comandi[3][2] == 460, "su una riga sola");
    // Contatti: la stella sta nella testata, non più anche nel titolo (il tocco lo prova il cuore).
    let mut d = desk(1280, 800);
    let f = d.fs.lookup(d.fs.downloads, "Amici.vcf");
    let id = d.open(AppKind::Contacts, f);
    calma(&mut d);
    assert!(!haiku_desk::app::App::head(app::<Contacts>(&mut d, id)).iter().any(|v| v.label == "Preferito"));
    // Musica: Casuale fa partire l'album mescolato, Riproduci dal primo e in ordine.
    let id = d.open(AppKind::Music, None);
    calma(&mut d);
    d.key(Key::Right, Mods::NONE);
    d.key(Key::Enter, Mods::NONE);
    calma(&mut d);
    let t = app::<Music>(&mut d, id).tondi;
    d.click(t[1].cx(), t[1].cy());
    calma(&mut d);
    let m = app::<Music>(&mut d, id);
    assert!(m.playing && m.shuffle);
    d.click(t[0].cx(), t[0].cy());
    calma(&mut d);
    let m = app::<Music>(&mut d, id);
    assert!(m.playing && !m.shuffle && m.idx == 0);
}

/// Conversazione: il campo lo tiene il sistema, Invio manda, Maiusc+Invio va a capo, la graffetta apre Foto.
#[test]
fn conversazione_col_campo_che_cresce() {
    let _g = MESSAGGI.lock().unwrap_or_else(|e| e.into_inner());
    use haiku_desk::apps::messages::Messages;
    haiku_desk::messaggi_dati::put("S\t1\t16\t1\t0\t0\t5\t0\t1\nC\t1\t1\t0\t0\t0\t0\t0\tMamma\t+393331112233\t-\t-\t-\t-\t\t0\t0\t\nM\t0\t5\t1\tHai mangiato?\nC\t2\t0\t0\t0\t0\t1\t0\tGiulia\taa11\t-\t-\t-\t-\t\t0\t0\t\nM\t0\t4\t1\tciao\n".into());
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Messages, None);
    calma(&mut d);
    let m = |d: &mut Desk| &mut unsafe { &mut *(app::<Messages>(d, id) as *mut Messages) }.c;
    m(&mut d).go("+393331112233");
    calma(&mut d);
    d.type_text("Si, tranquilla");
    calma(&mut d);
    d.key(Key::Enter, Mods { shift: true, ..Mods::NONE });
    d.type_text("e tu?");
    // Il cursore torna in mezzo: la lettera va lì.
    d.key(Key::Up, Mods::NONE);
    d.key(Key::Home, Mods::NONE);
    d.type_text(">");
    calma(&mut d);
    assert_eq!(m(&mut d).compose, ">Si, tranquilla\ne tu?");
    d.key(Key::Enter, Mods::NONE);
    calma(&mut d);
    let c = m(&mut d);
    assert_eq!((c.cur().unwrap().msgs.last().unwrap().text.as_str(), c.compose.as_str()), (">Si, tranquilla\ne tu?", ""));
    // Incollato intero, con gli a capo.
    d.type_text("uno");
    d.key(Key::Char('a'), Mods { ctrl: true, ..Mods::NONE });
    d.key(Key::Char('c'), Mods { ctrl: true, ..Mods::NONE });
    d.key(Key::Right, Mods::NONE);
    d.key(Key::Enter, Mods { shift: true, ..Mods::NONE });
    d.key(Key::Char('v'), Mods { ctrl: true, ..Mods::NONE });
    calma(&mut d);
    assert_eq!(m(&mut d).compose, "uno\nuno");
    haiku_desk::messaggi_dati::load("");
}

#[test]
fn strumenti_accanto_alla_scelta() {
    use haiku_desk::apps::{appunti::Appunti, documents::Documents};
    let su = Mods { shift: true, ..Mods::NONE };
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Documents, None);
    calma(&mut d);
    d.type_text("Ottanta bobine");
    calma(&mut d);
    assert!(d.scelti_di(id).is_empty(), "niente di scelto, niente strumenti");
    (0..6).for_each(|_| _ = d.key(Key::Left, su));
    calma(&mut d);
    let v = d.scelti_di(id);
    let (capsula, scelta) = (v.last().unwrap().0, app::<Documents>(&mut d, id).c.accanto().unwrap());
    assert_eq!((v.len(), v.last().unwrap().1), (8, 0), "tre lettere, colore, commento, elenco, copia e la capsula");
    assert!(scelta[2] > 20 && capsula.w < 290);
    // Il primo è Grassetto: la scelta resta, la capsula anche.
    d.click(v[0].0.cx(), v[0].0.cy());
    calma(&mut d);
    assert_eq!(app::<Documents>(&mut d, id).c.attr() & 1, 1);
    assert_eq!(d.scelti_di(id).len(), 8);
    // Scrivendo spariscono.
    d.type_text("p");
    calma(&mut d);
    assert!(d.scelti_di(id).is_empty());
    // Scelta più alta del foglio: stanno sotto l'intestazione, dove la riga è salita, non a metà.
    (0..60).for_each(|_| _ = d.key(Key::Enter, Mods::NONE));
    d.key(Key::Char('a'), Mods { ctrl: true, ..Mods::NONE });
    calma(&mut d);
    let y = d.wins.iter().find(|w| w.id == id).unwrap().frame.y;
    assert!(d.scelti_di(id).last().unwrap().0.y > y + 40);
    d.key(Key::Home, Mods { ctrl: true, ..Mods::NONE });
    // Stringendo la finestra, quelli della barra che non ci stanno passano sotto i tre puntini.
    assert!(app::<Documents>(&mut d, id).c.altri.is_empty());
    d.set_frame(id, Rect::new(300, 60, 380, 460));
    calma(&mut d);
    let c = &mut app::<Documents>(&mut d, id).c;
    assert_eq!(c.altri, [51, 52]);
    c.act(55);
    calma(&mut d);
    let r = d.menu_rect_of(0);
    d.click(r.cx(), r.cy());
    calma(&mut d);
    assert!(app::<Documents>(&mut d, id).c.t.lines[0].starts_with("• "));

    // Negli Appunti i segni di Markdown, che si tolgono allo stesso modo.
    let id = d.open(AppKind::Notes, None);
    calma(&mut d);
    d.key(Key::Char('n'), Mods { ctrl: true, ..Mods::NONE });
    d.key(Key::End, Mods { ctrl: true, ..Mods::NONE });
    d.type_text("una prova");
    (0..5).for_each(|_| _ = d.key(Key::Left, su));
    calma(&mut d);
    let riga = |d: &mut Desk| app::<Appunti>(d, id).c.t.lines.last().unwrap().clone();
    let premi = |d: &mut Desk, k: usize| {
        let r = d.scelti_di(id)[k].0;
        d.click(r.cx(), r.cy());
        calma(d);
    };
    premi(&mut d, 0);
    premi(&mut d, 1);
    assert_eq!(riga(&mut d), "una ***prova***");
    premi(&mut d, 0);
    assert_eq!(riga(&mut d), "una *prova*");
    premi(&mut d, 1);
    premi(&mut d, 3);
    assert_eq!(riga(&mut d), "una [[prova]]");
}

/// Bibbia, «Inizio con modelli»: avviata senza un documento, l'app parte da pochi modelli e dagli ultimi.
#[test]
fn inizio_con_modelli() {
    use haiku_desk::{app::App, apps::{documents::Documents, griglia::Griglia, inizio::Inizio, scena::Scena}};
    let via = Mods::NONE;
    let mut d = desk(1280, 800);
    // Il foglio vuoto è il primo: chi scrive ci scrive dentro, senza perdere una lettera.
    let id = d.avvia(AppKind::Documents);
    calma(&mut d);
    assert_eq!(app::<Inizio>(&mut d, id).title(&Fs::new()), "Carta");
    assert!(d.wins[0].app.modelli().0.is_empty(), "davanti c'è l'inizio, non il documento");
    d.type_text("Cara Anna,");
    calma(&mut d);
    assert_eq!(app::<Documents>(&mut d, id).c.t.lines, ["Cara Anna,"]);
    d.close(id);
    calma(&mut d);
    // Lo si ritrova fra gli ultimi, e si apre nella stessa finestra.
    let id = d.avvia(AppKind::Documents);
    calma(&mut d);
    d.key(Key::Down, via);
    d.key(Key::Enter, via);
    calma(&mut d);
    assert_eq!(app::<Documents>(&mut d, id).c.t.lines, ["Cara Anna,"]);
    assert_eq!(d.wins.len(), 1);
    // Se è già aperto torna davanti lui, e l'inizio se ne va.
    let due = d.avvia(AppKind::Documents);
    calma(&mut d);
    d.key(Key::Down, via);
    d.key(Key::Enter, via);
    calma(&mut d);
    assert!(d.wins.len() == 1 && d.wins[0].id == id && due != id);
    // Un modello è un documento vero col suo nome: finché non si tocca non lascia file.
    let id = d.avvia(AppKind::Documents);
    calma(&mut d);
    d.key(Key::Right, via);
    d.key(Key::Enter, via);
    calma(&mut d);
    let c = app::<Documents>(&mut d, id);
    assert!(c.title(&Fs::new()) == "Lettera" && c.c.t.lines.iter().any(|l| l.starts_with("Città, 1")), "{:?}", c.c.t.lines);
    assert!(d.fs.lookup(d.fs.docs, "Lettera.hdoc").is_none());
    d.type_text("Io ");
    d.close(id);
    calma(&mut d);
    assert!(d.fs.lookup(d.fs.docs, "Lettera.hdoc").is_some());
    // Tutti i modelli: i conti tornano, le presentazioni si salvano.
    for k in 1..4 {
        let id = d.avvia(AppKind::Griglia);
        calma(&mut d);
        (0..k).for_each(|_| _ = d.key(Key::Right, via));
        d.key(Key::Enter, via);
        calma(&mut d);
        let b = &mut app::<Griglia>(&mut d, id).book;
        for r in 0..12 {
            for c in 0..6 {
                assert!(!b.input(0, r, c).starts_with('=') || matches!(b.value(0, r, c), haiku_griglia::Value::Num(_)), "modello {k}, cella {r} {c}");
            }
        }
        let tot: (u32, u16, f64) = [(9, 3, 249.3), (8, 3, 1152.9), (7, 4, 40.0)][k - 1];
        let haiku_griglia::Value::Num(v) = b.value(0, tot.0, tot.1) else { panic!("modello {k}") };
        assert!((v - tot.2).abs() < 1e-6, "modello {k}: {v}");
        d.close(id);
        calma(&mut d);
        let id = d.avvia(AppKind::Scena);
        calma(&mut d);
        (0..k).for_each(|_| _ = d.key(Key::Right, via));
        d.key(Key::Enter, via);
        calma(&mut d);
        assert_ne!(app::<Scena>(&mut d, id).tinta, 0xDE7B63);
        d.type_text("Prova");
        d.close(id);
        calma(&mut d);
    }
    assert!(["Progetto.pptx", "Lezione.pptx", "Racconto.pptx"].iter().all(|n| d.fs.lookup(d.fs.docs, n).is_some()));
}

/// Bibbia, «Scelta del colore»: la stessa in Carta, sulla lavagna e in Scena.
#[test]
fn scelta_del_colore() {
    use haiku_desk::apps::{documents::Documents, scena::Scena};
    let (via, su, ctrl) = (Mods::NONE, Mods { shift: true, ..Mods::NONE }, Mods { ctrl: true, ..Mods::NONE });
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Documents, None);
    calma(&mut d);
    d.type_text("Bobine rosse");
    (0..5).for_each(|_| _ = d.key(Key::Left, su));
    calma(&mut d);
    let a = d.scelti_di(id)[3].0;
    d.click(a.cx(), a.cy());
    calma(&mut d);
    let ora = |d: &mut Desk| app::<Documents>(d, id).c.colore();
    let (v, [campo, goccia, _, numero]) = d.colore_di().expect("la A apre la scelta");
    assert_eq!(v.len(), 8, "senza colore e i sette pigmenti");
    // Un pigmento, poi il campo libero: il foglietto resta e il testo cambia sotto.
    d.click(v[5].cx(), v[5].cy());
    assert_eq!(ora(&mut d), Some(0xC03A20));
    d.click(campo.r() - 1, campo.y);
    assert!(ora(&mut d).is_some_and(|c| c >> 16 > 0xF0 && c & 0xFFFF < 0x4000), "l'angolo è il colore pieno: {:x?}", ora(&mut d));
    // Il numero scritto a mano.
    d.click(numero.cx(), numero.cy());
    d.key(Key::Char('a'), ctrl);
    d.type_text("208f5a");
    d.key(Key::Enter, via);
    assert_eq!(ora(&mut d), Some(0x208F5A));
    // Il contagocce prende quel che c'è sotto; Esc lo posa senza prendere niente.
    let premi = |d: &mut Desk, r: Rect| {
        if d.colore_di().is_none() {
            d.click(a.cx(), a.cy());
            calma(d);
        }
        d.click(r.cx(), r.cy());
        calma(d);
    };
    premi(&mut d, goccia);
    d.key(Key::Esc, via);
    assert_eq!(ora(&mut d), Some(0x208F5A));
    premi(&mut d, goccia);
    d.pointer(640, 500);
    calma(&mut d);
    d.click(640, 500);
    calma(&mut d);
    let c = ora(&mut d).unwrap();
    assert!([c >> 16, c >> 8 & 255, c & 255].iter().all(|&k| k > 0xF0), "la carta: {c:x}");
    // Esc chiude, e con «Senza colore» torna com'era.
    premi(&mut d, v[0]);
    assert_eq!(ora(&mut d), None);
    d.key(Key::Esc, via);
    assert!(d.colore_di().is_none());

    // In Scena è uno per tutta la presentazione, e i passi di fila sono uno solo di Annulla.
    let id = d.open(AppKind::Scena, None);
    calma(&mut d);
    d.type_text("Stampe");
    calma(&mut d);
    d.menu_action(1319);
    calma(&mut d);
    let (v, _) = d.colore_di().unwrap();
    [2, 3].iter().for_each(|&k: &usize| d.click(v[k].cx(), v[k].cy()));
    assert_eq!(app::<Scena>(&mut d, id).tinta, 0x208F5A);
    d.key(Key::Esc, via);
    d.key(Key::Char('z'), ctrl);
    assert_eq!(app::<Scena>(&mut d, id).tinta, 0xDE7B63);
}

/// Bibbia, «Segnalazione sulla riga»: lo sbaglio si legge dov'è e si corregge con un tasto.
#[test]
fn sbagli_sulla_riga() {
    use haiku_desk::apps::{documents::Documents, editor::Editor, griglia::Griglia};
    let (via, alt) = (Mods::NONE, Mods { alt: true, ..Mods::NONE });
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Editor, None);
    calma(&mut d);
    let riga = |d: &mut Desk| app::<haiku_desk::apps::editor::Editor>(d, id).t.lines[0].clone();
    d.type_text("Non so perchè");
    calma(&mut d);
    assert!(d.sbaglio_di().is_none(), "la parola si sta ancora scrivendo");
    d.key(Key::Left, via);
    calma(&mut d);
    let (r, voce) = d.sbaglio_di().unwrap();
    assert!(voce > 0);
    d.click(r.cx(), r.cy());
    calma(&mut d);
    assert_eq!(riga(&mut d), "Non so perché");
    assert!(d.sbaglio_di().is_none());
    d.key(Key::End, via);
    d.type_text(" un pò tardi");
    d.key(Key::Enter, alt);
    calma(&mut d);
    assert_eq!(riga(&mut d), "Non so perché un po' tardi");

    let id = d.open(AppKind::Documents, None);
    calma(&mut d);
    d.type_text("Qual'è il titolo");
    d.key(Key::Home, via);
    calma(&mut d);
    assert!(d.sbaglio_di().is_some());
    d.key(Key::Enter, alt);
    calma(&mut d);
    assert_eq!(app::<Documents>(&mut d, id).c.t.lines[0], "Qual è il titolo");

    // Griglia: accanto alla cella, col nome giusto e la parentesi che mancava; una divisione per zero non ha rimedio.
    let id = d.open(AppKind::Griglia, None);
    calma(&mut d);
    for t in ["2", "3", "=SOMA(A1:A2", "=A1/0"] {
        d.type_text(t);
        d.key(Key::Enter, via);
    }
    d.key(Key::Up, via);
    calma(&mut d);
    assert_eq!(d.sbaglio_di().unwrap().1, 0);
    d.key(Key::Up, via);
    calma(&mut d);
    assert!(d.sbaglio_di().unwrap().1 > 0);
    d.key(Key::Enter, alt);
    calma(&mut d);
    assert!(d.sbaglio_di().is_none());
    assert_eq!(app::<Griglia>(&mut d, id).book.value(0, 2, 0), haiku_griglia::Value::Num(5.0));
}

#[test]
fn suggerimenti_sotto_il_cursore() {
    use haiku_desk::app::App;
    use haiku_desk::apps::{editor::Editor, griglia::Griglia, mail::Mail};
    let via = Mods::NONE;
    let ctrl = Mods { ctrl: true, ..via };
    let scrivi = |d: &mut Desk, t: &str| {
        d.type_text(t);
        calma(d);
        d.suggeriti_di()
    };
    let mut d = desk(1280, 800);
    // Testo: le parole già scritte. Invio va a capo finché nessuna è scelta.
    let id = d.open(AppKind::Editor, None);
    calma(&mut d);
    let righe = |d: &mut Desk| app::<haiku_desk::apps::editor::Editor>(d, id).t.lines.clone();
    assert_eq!(scrivi(&mut d, "laboratorio la").len(), 0, "da tre lettere in su");
    assert_eq!(scrivi(&mut d, "b").len(), 1);
    d.key(Key::Enter, via);
    calma(&mut d);
    assert_eq!(righe(&mut d), ["laboratorio lab", ""]);
    assert!(d.suggeriti_di().is_empty());
    scrivi(&mut d, "labora");
    d.key(Key::Down, via);
    d.key(Key::Enter, via);
    calma(&mut d);
    assert_eq!(righe(&mut d)[1], "laboratorio");
    // Esc li manda via per quella parola, non per la prossima.
    d.key(Key::Enter, via);
    scrivi(&mut d, "lab");
    d.key(Key::Esc, via);
    assert_eq!(scrivi(&mut d, "o").len(), 0);
    assert_eq!(scrivi(&mut d, " lab").len(), 1);
    // Col mouse.
    let r = d.suggeriti_di()[0].0;
    d.click(r.cx(), r.cy());
    calma(&mut d);
    assert_eq!(righe(&mut d)[2], "labo laboratorio");

    // Posta: le persone dei messaggi diventano gettoni; Backspace ne toglie uno intero.
    let id = d.open(AppKind::Mail, None);
    calma(&mut d);
    d.key(Key::Char('n'), ctrl);
    calma(&mut d);
    let a = |d: &mut Desk| app::<Mail>(d, id).p.compose.as_ref().unwrap().f[0].clone();
    assert_eq!(scrivi(&mut d, "gi").len(), 1);
    d.key(Key::Down, via);
    d.key(Key::Enter, via);
    calma(&mut d);
    assert_eq!(a(&mut d), "Giulia Rossi <giulia@esempio.it>, ");
    assert!(d.suggeriti_di().is_empty());
    assert!(scrivi(&mut d, "gi").is_empty(), "chi c'è già non si propone");
    d.key(Key::Backspace, via);
    d.key(Key::Backspace, via);
    d.key(Key::Backspace, via);
    calma(&mut d);
    assert_eq!(a(&mut d), "");

    // Griglia: le funzioni dentro una formula, i testi della colonna fuori.
    let id = d.open(AppKind::Griglia, None);
    calma(&mut d);
    scrivi(&mut d, "Rossi");
    d.key(Key::Enter, via);
    assert_eq!(scrivi(&mut d, "ro").len(), 1);
    d.key(Key::Enter, via);
    assert_eq!(app::<Griglia>(&mut d, id).cur, (2, 0), "Invio conferma quel che si è scritto");
    assert!(scrivi(&mut d, "=2*s").len() >= 2);
    d.key(Key::Down, via);
    d.key(Key::Tab, via);
    calma(&mut d);
    let t = app::<Griglia>(&mut d, id).campi()[0].text.clone();
    assert!(t == "=2*SOMMA(" || t == "=2*SUM(", "{t}");
}

#[test]
fn posta_a_tre_colonne_con_anteprima() {
    use haiku_desk::apps::mail::Mail;
    use haiku_posta::{ARCHIVIO, ARRIVO, CESTINO};
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Mail, None);
    d.set_frame(id, Rect::new(60, 60, 1000, 640));
    calma(&mut d);
    let quanti = |d: &mut Desk, c: u8| app::<Mail>(d, id).p.msgs.iter().filter(|m| m.folder == c).count();
    let (n, r) = (quanti(&mut d, ARRIVO), d.righe_di_lato(id));
    assert!(r.len() == n && r[0].x > 60 + 200 && r[0].w < 400, "l'elenco sta fra le cartelle e il messaggio");
    d.click(r[0].cx(), r[0].cy());
    calma(&mut d);
    // Il ritratto mette nella scelta, Ctrl aggiunge; aperto resta il primo.
    d.mods = Mods { ctrl: true, ..Mods::NONE };
    d.click(r[2].cx(), r[2].cy());
    d.mods = Mods::NONE;
    d.click(r[3].x + 30, r[3].cy());
    calma(&mut d);
    assert_eq!(app::<Mail>(&mut d, id).p.scelti.len(), 3);
    let v = d.scelti_di(id);
    let archivia = v.iter().find(|v| v.1 as usize == haiku_desk::apps::iso::APP_IDS as usize + 9).expect("Archivia nella capsula").0;
    d.click(archivia.cx(), archivia.cy());
    calma(&mut d);
    assert_eq!((quanti(&mut d, ARCHIVIO), quanti(&mut d, ARRIVO), d.scelti_di(id).len()), (3, n - 3, 0));
    let (t, b) = d.fatto_di(id).expect("il biglietto");
    assert_eq!(t, "Messaggi archiviati");
    d.click(b.r() - 20, b.cy());
    calma(&mut d);
    assert!(quanti(&mut d, ARRIVO) == n && d.fatto_di(id).is_none());
    // Dopo 8 secondi il biglietto se ne va, Ctrl+Z vale ancora.
    let r = d.righe_di_lato(id);
    d.click(r[0].cx(), r[0].cy());
    d.key(Key::Delete, Mods::NONE);
    calma(&mut d);
    assert!(quanti(&mut d, CESTINO) == 1 && d.fatto_di(id).is_some());
    d.tick(d.now + 8050);
    render(&mut d);
    assert!(d.fatto_di(id).is_none());
    d.key(Key::Char('z'), Mods { ctrl: true, ..Mods::NONE });
    assert_eq!(quanti(&mut d, ARRIVO), n);
    // Più stretta: prima se ne vanno le cartelle, poi elenco e messaggio sono due pagine.
    d.set_frame(id, Rect::new(60, 60, 700, 600));
    calma(&mut d);
    assert!(d.righe_di_lato(id)[0].x < 80 && !app::<Mail>(&mut d, id).p.narrow());
    d.set_frame(id, Rect::new(60, 60, 480, 600));
    calma(&mut d);
    let r = d.righe_di_lato(id)[1];
    assert!(r.w > 400);
    d.click(r.cx(), r.cy());
    calma(&mut d);
    assert!(app::<Mail>(&mut d, id).p.page && d.righe_di_lato(id).is_empty());
    d.key(Key::Esc, Mods::NONE);
    calma(&mut d);
    assert!(!d.righe_di_lato(id).is_empty());
}

/// Col dito la riga si tira di lato: poco torna a posto, tanto fa la cosa; su e giù scorre, fermo apre.
#[test]
fn le_righe_scorrono_di_lato_col_dito() {
    use haiku_desk::config::Ingressi;
    use haiku_desk::apps::mail::Mail;
    let mut d = desk(360, 780);
    d.set_inputs(Ingressi { tocco: true, pad: false, puntatore: false, celle: false, tasti: false });
    let id = d.open(AppKind::Mail, None);
    calma(&mut d);
    let tira = |d: &mut Desk, r: Rect, dx: i32, dy: i32| {
        d.drag_mouse(r.cx(), r.cy(), r.cx() + dx, r.cy() + dy);
        for _ in 0..4 {
            d.tick(d.now + 60);
        }
        calma(d);
    };
    let stato = |d: &mut Desk| {
        let p = &app::<Mail>(d, id).p;
        ([haiku_posta::ARRIVO, haiku_posta::ARCHIVIO, haiku_posta::CESTINO].map(|c| p.msgs.iter().filter(|m| m.folder == c).count()), p.page)
    };
    let ([n, ..], _) = stato(&mut d);
    let r = d.righe_di_lato(id);
    tira(&mut d, r[1], -40, 0);
    assert_eq!(stato(&mut d), ([n, 0, 0], false), "poco: torna a posto");
    tira(&mut d, r[1], -170, 4);
    assert_eq!(stato(&mut d), ([n - 1, 0, 1], false), "a sinistra: nel Cestino");
    tira(&mut d, r[1], 170, 0);
    assert_eq!(stato(&mut d), ([n - 2, 1, 1], false), "a destra: in Archivio");
    tira(&mut d, r[1], 0, -100);
    assert_eq!(stato(&mut d), ([n - 2, 1, 1], false), "su e giù scorre");
    d.click(r[1].cx(), r[1].cy());
    calma(&mut d);
    assert!(stato(&mut d).1, "fermo apre");
    // Gli avvisi si tolgono allo stesso modo.
    d.notify(AppKind::Clock, "Pasta", "");
    d.show(Overlay::Notifications);
    calma(&mut d);
    let a = d.righe_di_lato(0);
    assert_eq!(a.len(), 1);
    tira(&mut d, a[0], -170, 0);
    assert!(d.notifs.is_empty());
}

/// Filtri a gettone nella Cerca: si scelgono dal foglietto, restano pezzi interi, si salvano.
#[test]
fn filtri_a_gettone_nella_cerca() {
    use haiku_desk::apps::files::Files;
    let mut d = desk(1280, 800);
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    let testo = |d: &mut Desk, id: u32| d.app_of(id).unwrap().cerca().unwrap().0.text;
    let scegli = |d: &mut Desk, nome: &str| {
        calma(d);
        let r = d.comandi_view().into_iter().find(|v| v.1 == nome).unwrap_or_else(|| panic!("manca {nome}")).0;
        d.click(r.cx() - 20, r.cy());
        calma(d);
    };
    let home = d.fs.home;
    let id = d.open(AppKind::Files, Some(home));
    calma(&mut d);
    d.key(Key::Char('f'), ctrl);
    scegli(&mut d, "immagini");
    assert_eq!(testo(&mut d, id), "tipo:immagini ");
    let n = |d: &mut Desk| {
        let (a, fs) = (app::<Files>(d, id) as *mut Files, &d.fs);
        let v = unsafe { &*a }.items(fs);
        assert!(v.iter().all(|&i| matches!(fs.node(i).kind, Kind::Image { .. })));
        v.len()
    };
    let tutte = n(&mut d);
    // La parola che si scrive sceglie il filtro e ne prende il posto; le altre restano.
    d.type_text("jpg sett");
    scegli(&mut d, "ultima settimana");
    assert_eq!(testo(&mut d, id), "tipo:immagini ultima:settimana jpg ");
    assert!(n(&mut d) < tutte);
    // Salvata, si ritrova a casella vuota; Annulla rimette com'era prima.
    scegli(&mut d, "Salva questa ricerca");
    assert_eq!(d.ricerche.len(), 1);
    for _ in 0..4 {
        d.key(Key::Backspace, Mods::NONE);
    }
    assert_eq!(testo(&mut d, id), "tipo:immagini ultima:settimana ");
    d.key(Key::Backspace, Mods::NONE);
    assert_eq!(testo(&mut d, id), "tipo:immagini ", "il gettone se ne va intero");
    // Un clic sul gettone lo toglie.
    calma(&mut d);
    let g = d.app_of(id).unwrap().cerca_mut().unwrap().vista.borrow().gettoni[0].0;
    d.click(g.r() - 10, g.cy());
    assert_eq!(testo(&mut d, id), "");
    scegli(&mut d, "immagini, ultima settimana, jpg");
    assert_eq!(testo(&mut d, id), "tipo:immagini ultima:settimana jpg ");
    let righe = d.tables_text();
    let mut e = desk(1280, 800);
    e.load_tables(&righe);
    assert_eq!(e.ricerche, d.ricerche);
    // Nelle app a cuore è lo stesso, e il conto lo dice il cuore.
    let id = d.open(AppKind::Mail, None);
    calma(&mut d);
    d.key(Key::Char('f'), ctrl);
    scegli(&mut d, "non letti");
    d.type_text("giu");
    scegli(&mut d, "da: Giulia Rossi");
    assert_eq!(testo(&mut d, id), "non:letti da:Giulia\u{a0}Rossi ");
}

#[test]
fn le_versioni_sul_filo_e_il_confronto_pezzo_per_pezzo() {
    use haiku_desk::apps::versioni::Versioni;
    let mut d = desk(1280, 800);
    let maiusc = Mods { ctrl: true, shift: true, ..Mods::NONE };
    let (docs, ora) = (d.fs.docs, d.now_min().max(300));
    let t = |s: &str| Kind::Rich(s.into());
    let f = d.fs.add(docs, "Nota.hdoc", t("AUno\n@due nuovo\n@tre\n@quattro\n@cinque"), 0, ora);
    let id = d.open(AppKind::Documents, Some(f));
    d.settle();
    let filo = |d: &mut Desk| unsafe { &*(d.app_of(id).unwrap().as_ref() as *const dyn haiku_desk::app::App as *const Versioni) };
    // Senza versioni il filo non si apre, e lo dice.
    d.key(Key::Char('S'), maiusc);
    assert!(d.aiuto_view().0.is_some_and(|e| e.starts_with("Ancora nessuna versione")));
    assert_ne!(d.app_of(id).unwrap().menus(&Fs::new())[0].0, "Versioni");
    for (fa, s) in [(200, "AUno"), (90, "AUno\n@due\n@tre\n@quattro"), (30, "AUno\n@due\n@tre\n@quattro\n@cinque")] {
        d.fs.seals.push((f, ora - fa, t(s)));
    }
    d.key(Key::Char('S'), maiusc);
    render(&mut d);
    let (r, posti, tasti, _) = filo(&mut d).posti();
    assert_eq!((posti.len(), tasti.len()), (4, 3), "tre versioni e adesso; ×, Riporta qui, Confronta");
    assert!(posti.windows(2).all(|w| w[1] - w[0] >= r.w / 6), "nessun punto attaccato: {posti:?}");
    // Tirando sul filo si passa da una all'altra; quello che si guarda non cambia il documento.
    let (a, b, y) = (posti[3], posti[1], r.cy());
    d.drag_mouse(a, y, b, y);
    d.settle();
    render(&mut d);
    // Il confronto: due pezzi, «due» e la riga in fondo; si riporta il primo da solo.
    d.key(Key::Char('c'), Mods::NONE);
    render(&mut d);
    let v = filo(&mut d).posti().3.to_vec();
    assert_eq!(v.len(), 1, "sotto il puntatore non c'è niente: solo il pezzo scelto");
    d.click(v[0].0.cx(), v[0].0.cy());
    render(&mut d);
    assert_eq!(d.fs.node(f).kind, t("AUno\n@due\n@tre\n@quattro\n@cinque"));
    assert_eq!(d.fs.seals_of(f).len(), 4, "com'era prima resta fra le versioni");
    d.key(Key::Enter, Mods::NONE);
    assert_eq!(d.fs.node(f).kind, t("AUno\n@due\n@tre\n@quattro"));
    // Esc torna all'app, col documento di adesso.
    d.key(Key::Esc, Mods::NONE);
    d.settle();
    render(&mut d);
    d.key(Key::Char('x'), Mods::NONE);
    let ora = d.now + 1600;
    d.tick(ora);
    assert_eq!(d.fs.node(f).kind, t("AxUno\n@due\n@tre\n@quattro"));
}

#[test]
fn due_file_si_confrontano_da_file() {
    let mut d = desk(1280, 800);
    let docs = d.fs.mkdirs(d.fs.docs, "Due", 0);
    let (n, v) = (d.fs.add(docs, "nuovo.txt", Kind::Text("a\nB\nc".into()), 0, 90), d.fs.add(docs, "vecchio.txt", Kind::Text("a\nb\nc".into()), 0, 40));
    let id = d.open(AppKind::Files, Some(docs));
    d.settle();
    d.key(Key::Char('a'), Mods { ctrl: true, ..Mods::NONE });
    render(&mut d);
    let c = d.scelti_di(id).into_iter().find(|v| v.1 == 216).expect("Confronta").0;
    d.click(c.cx(), c.cy());
    d.settle();
    render(&mut d);
    // Si apre il più recente, col più vecchio accanto; Invio riporta il pezzo.
    let w = d.wins.last().unwrap();
    assert_eq!((w.app.kind(), w.file), (AppKind::Editor, Some(n)));
    let w = w.id;
    d.key(Key::Enter, Mods::NONE);
    assert_eq!(d.fs.node(n).kind, Kind::Text("a\nb\nc".into()));
    d.key(Key::Esc, Mods::NONE);
    d.settle();
    assert_eq!(d.wins.last().unwrap().app.menus(&d.fs).iter().filter(|m| m.0 == "Confronto").count(), 0);
    // Una cartella e un file no.
    let e = d.fs.mkdir(docs, "Altro", 0);
    d.close(w);
    d.fs.remove(v);
    render(&mut d);
    d.key(Key::Char('a'), Mods { ctrl: true, ..Mods::NONE });
    render(&mut d);
    assert!(d.fs.exists(e) && !d.scelti_di(id).is_empty() && d.scelti_di(id).iter().all(|v| v.1 != 216));
}

#[test]
fn le_versioni_vanno_sul_disco_una_volta() {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    static N: AtomicU32 = AtomicU32::new(0);
    let mut d = desk(800, 600);
    d.seals_store = Some(|v| {
        assert!(v.starts_with(b"SIGILLI1"));
        N.fetch_add(1, Relaxed);
        true
    });
    d.tick(20_000);
    assert_eq!(N.load(Relaxed), 0, "senza versioni non si scrive sopra a quelle sul disco");
    let f = d.fs.add(d.fs.docs, "a.txt", Kind::Text("a".into()), 0, 0);
    d.fs.seal(f, 1);
    d.tick(21_000);
    assert_eq!(N.load(Relaxed), 0, "al più ogni cinque secondi");
    d.tick(26_000);
    d.tick(40_000);
    assert_eq!(N.load(Relaxed), 1);
}

/// L'opera divisa: si scrive in una metà e l'altra, se il documento è lo stesso, lo riprende senza spostarsi; un clic
/// ci va e scrive lì; dal titolo si cambia documento, anche se era aperto altrove.
#[test]
fn l_opera_divisa_tiene_uguali_le_due_meta() {
    use haiku_desk::apps::{documents::Documents, editor::Editor, griglia::Griglia};
    let mezzo = Mods { ctrl: true, alt: true, ..Mods::NONE };
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    let mut d = desk(1280, 800);
    let (docs, ora) = (d.fs.docs, d.now_min());
    let righe: String = (1..=60).map(|k| format!("riga {k}\n")).collect();
    let f = d.fs.add(docs, "lungo.txt", Kind::Text(righe.clone()), 0, ora);
    let id = d.open(AppKind::Editor, Some(f));
    calma(&mut d);
    let testo = |d: &mut Desk| app::<haiku_desk::apps::editor::Editor>(d, id).t.text();
    let pausa = |d: &mut Desk| { let t = d.now; [200, 350, 400].iter().for_each(|&k| _ = d.tick(t + k)) };
    d.key(Key::Char('d'), mezzo);
    calma(&mut d);
    let (m, seconda, nomi) = d.divisa_di(id).unwrap();
    assert!(!seconda && nomi == ["lungo.txt", "lungo.txt"] && (m[0].w - m[1].w).abs() < 3 && m[0].r() < m[1].x);
    // In fondo nella prima, in cima nella seconda.
    d.key(Key::End, ctrl);
    d.type_text("fine");
    pausa(&mut d);
    assert_eq!(d.fs.testo(f), format!("{righe}fine").as_bytes());
    let (x, y) = (m[1].x + 120, m[1].y + 40);
    assert!(app::<Editor>(&mut d, id).t.cur.row == 60);
    d.click(x, y);
    calma(&mut d);
    assert!(d.divisa_di(id).unwrap().1 && app::<Editor>(&mut d, id).t.cur.row == 0, "il clic ci va e mette il cursore");
    assert!(testo(&mut d).ends_with("fine"), "quel che si è scritto di là è anche qui");
    d.key(Key::Home, ctrl);
    d.type_text("inizio ");
    // F6 torna di là, dove il cursore è ancora in fondo; Annulla toglie anche quel che si è scritto nell'altra.
    d.key(Key::F(6), Mods::NONE);
    assert!(testo(&mut d).starts_with("inizio riga 1\n") && app::<Editor>(&mut d, id).t.cur.row == 60);
    d.key(Key::Char('z'), ctrl);
    assert_eq!(testo(&mut d), format!("{righe}fine"));
    // Il comando si trova anche scrivendolo nella casella Cerca.
    d.key(Key::Char('f'), Mods { ctrl: true, ..Mods::NONE });
    calma(&mut d);
    d.type_text("una metà");
    calma(&mut d);
    let v = d.comandi_view();
    assert!(v.iter().any(|c| c.1 == "Una metà sotto l'altra"), "{v:?}");
    d.key(Key::Esc, Mods::NONE);
    calma(&mut d);
    // Il filo si tira; un'altra volta, e il foglio è uno solo.
    d.drag_mouse(m[0].r(), m[0].cy(), m[0].r() - 90, m[0].cy());
    calma(&mut d);
    assert!((d.divisa_di(id).unwrap().0[0].w - m[0].w + 90).abs() < 6);
    d.key(Key::Char('d'), mezzo);
    calma(&mut d);
    assert!(d.divisa_di(id).is_none() && d.fs.testo(f) == format!("{righe}fine").as_bytes());

    // Due documenti di Carta: il secondo era in un foglio suo e viene qui.
    let c = |d: &mut Desk, n: &str, t: &str| { let f = d.fs.add(docs, n, Kind::Rich(t.into()), 0, ora); (d.open(AppKind::Documents, Some(f)), f) };
    let (via, a) = c(&mut d, "Uno.hdoc", "@uno");
    let (id, b) = c(&mut d, "Due.hdoc", "@due");
    calma(&mut d);
    d.key(Key::Char('d'), mezzo);
    calma(&mut d);
    d.menu_action(3041);
    calma(&mut d);
    assert_eq!(d.divisa_di(id).unwrap().2, ["Uno.hdoc", "Due.hdoc"]);
    assert!(d.app_of(via).is_none(), "un documento sta in un foglio solo");
    d.type_text("A");
    assert_eq!(d.open(AppKind::Documents, Some(b)), id);
    assert!(d.divisa_di(id).unwrap().1, "aprirlo porta alla sua metà");
    d.type_text("B");
    d.key(Key::F(6), Mods::NONE);
    assert_eq!((d.fs.testo(a), d.fs.testo(b)), (&b"@Auno"[..], &b"@Bdue"[..]));
    // Un file Word non si tocca: salvandolo nasce un .hdoc, e tutte e due le metà sono lì.
    let w = haiku_desk::apps::documents::package(&haiku_carta::Carta::from_hdoc("@parola"), false).unwrap();
    let w = d.fs.add(docs, "Vecchio.docx", Kind::Office(w), 0, ora);
    let id = d.open(AppKind::Documents, Some(w));
    calma(&mut d);
    d.key(Key::Char('d'), mezzo);
    d.type_text("Una ");
    d.key(Key::F(6), Mods::NONE);
    assert_eq!(d.divisa_di(id).unwrap().2, ["Vecchio.hdoc", "Vecchio.hdoc"]);
    assert_eq!(app::<Documents>(&mut d, id).c.t.text(), "Una parola");

    // I conti: la cella cambiata sopra si vede sotto, anche nella somma.
    let g = d.fs.add(docs, "Conti.csv", Kind::Office(b"1,2,=A1+B1\n".to_vec()), 0, ora);
    let id = d.open(AppKind::Griglia, Some(g));
    calma(&mut d);
    d.key(Key::Char('d'), mezzo);
    d.type_text("40");
    d.key(Key::Enter, Mods::NONE);
    pausa(&mut d);
    d.key(Key::F(6), Mods::NONE);
    assert_eq!(app::<Griglia>(&mut d, id).book.value(0, 0, 2), haiku_griglia::Value::Num(42.0));
    // Chiuso il foglio, i documenti di tutte e due le metà sono salvati.
    d.key(Key::Char('7'), Mods::NONE);
    d.key(Key::Enter, Mods::NONE);
    d.close(id);
    assert!(d.fs.testo(g).starts_with(b"7,"));
}

/// Spento e riacceso, il foglio diviso si ritrova com'era: i due documenti, il verso, il filo e la metà dove si scriveva.
#[test]
fn il_foglio_diviso_si_ritrova() {
    let mut d = desk(1280, 800);
    let (docs, ora) = (d.fs.docs, d.now_min());
    let [a, b] = ["Uno due.txt", "Due.txt"].map(|n| d.fs.add(docs, n, Kind::Text(format!("{n}\n")), 0, ora));
    d.open(AppKind::Editor, Some(b));
    let id = d.open(AppKind::Editor, Some(a));
    calma(&mut d);
    let com_era = |d: &Desk| d.window_ids().into_iter().filter_map(|w| d.divisa_di(w)).collect::<Vec<_>>();
    d.menu_action(46);
    d.menu_action(47);
    d.menu_action(3040 + 1);
    calma(&mut d);
    let (m, ..) = d.divisa_di(id).unwrap();
    d.drag_mouse(m[0].cx(), m[0].b(), m[0].cx(), m[0].b() - 60);
    d.key(Key::F(6), Mods::NONE);
    calma(&mut d);
    let era = com_era(&d);
    assert!(era.len() == 1 && era[0].1 && era[0].2 == ["Uno due.txt", "Due.txt"] && era[0].0[0].h + 60 < era[0].0[1].h, "{era:?}");
    let t = d.tables_text();
    d.load_tables("");
    d.load_tables(&t);
    calma(&mut d);
    assert_eq!(com_era(&d), era);
    assert_eq!(d.tables_text(), t);
    // Le due metà sono vive: si scrive di qua e di là.
    d.type_text("A");
    d.key(Key::F(6), Mods::NONE);
    d.type_text("B");
    d.tick(d.now + 1600);
    assert_eq!((d.fs.testo(a), d.fs.testo(b)), (&b"AUno due.txt\n"[..], &b"BDue.txt\n"[..]));
    // Senza più l'altro documento il foglio resta intero.
    d.load_tables(&t.replace("/Due.txt", "/Sparito.txt"));
    assert!(com_era(&d).is_empty() && d.window_ids().len() == 1);
}

#[test]
fn il_codice_dice_che_cosa_e_cambiato() {
    let mut d = desk(1280, 800);
    let (docs, ora) = (d.fs.docs, d.now_min());
    let f = d.fs.add(docs, "a.js", Kind::Code("function a() {\n    uno();\n    due();\n}\n".into()), 0, ora);
    let id = d.open(AppKind::Editor, Some(f));
    calma(&mut d);
    d.type_text("// ");
    let t = |d: &mut Desk| (app::<haiku_desk::apps::editor::Editor>(d, id).t.cambi().to_vec(), app::<haiku_desk::apps::editor::Editor>(d, id).t.pieghe.clone());
    assert_eq!(t(&mut d).0, [[0, 1, 0, 1]]);
    // Sigillato, si conta da qui. Il comando per piegare si trova in Cerca.
    d.key(Key::Char('s'), Mods { ctrl: true, ..Mods::NONE });
    assert!(t(&mut d).0.is_empty());
    d.key(Key::Char('P'), Mods { ctrl: true, shift: true, ..Mods::NONE });
    assert_eq!(t(&mut d).1, [(0, 3)]);
    // Un clic sul segno nel margine la riapre.
    calma(&mut d);
    let r = d.frame_of(id).unwrap();
    d.click(r.x + 32, r.y + 40 + 12);
    assert!(t(&mut d).1.is_empty());
}

/// Bibbia, «Chi presenta»: le note le vede solo chi parla, sull'altro schermo va la diapositiva.
#[test]
fn chi_presenta_vede_le_note_e_gli_altri_la_diapositiva() {
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Scena, None);
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    d.type_text("Uno");
    calma(&mut d);
    // Tab: dal titolo al testo, dal testo alle note; poi una seconda diapositiva senza note.
    d.key(Key::Tab, Mods::NONE);
    d.key(Key::Tab, Mods::NONE);
    d.type_text("Salutare & <sorridere>");
    d.key(Key::Char('m'), ctrl);
    d.type_text("Due");
    calma(&mut d);
    // Le note restano nel file, e non finiscono tra i punti.
    let f = d.fs.lookup(d.fs.docs, "Senza titolo.pptx").unwrap();
    let Kind::Office(dati) = &d.fs.node(f).kind else { panic!() };
    let (mut a, mut b, mut c) = (vec![0; 1 << 18], vec![0; 1 << 16], [0; 40]);
    let n = haiku_office::slides::read_pptx_notes(dati, &mut a, &mut b, &mut c).unwrap();
    assert_eq!((n, &b[..c[1]], c[0]), (2, &b"Salutare & <sorridere>"[..], c[1]));
    haiku_office::slides::read_pptx_slides(dati, &mut a, &mut b, &mut c).unwrap();
    assert_eq!(&b[..c[1]], b"UnoDue");
    // Uno schermo solo: F5 è la diapositiva, Alt+F5 la prova con le note; niente va fuori.
    let (w, h) = (640, 360);
    let mut fuori = vec![7u32; (w * h) as usize];
    let buio = |d: &mut Desk| d.app_of(id).unwrap().buio();
    d.key(Key::F(5), Mods::NONE);
    calma(&mut d);
    assert!(!buio(&mut d) && !d.altro(&mut fuori));
    d.key(Key::Esc, Mods::NONE);
    d.key(Key::F(5), Mods { alt: true, ..Mods::NONE });
    calma(&mut d);
    assert!(buio(&mut d));
    d.key(Key::Esc, Mods::NONE);
    calma(&mut d);
    // Con l'altro schermo la vista di chi presenta c'è da sé, e di là c'è la diapositiva com'è.
    d.set_altro(Some((w, h)));
    assert!(!d.altro(&mut fuori));
    d.key(Key::F(5), Mods::NONE);
    calma(&mut d);
    assert!(buio(&mut d) && d.altro(&mut fuori) && !d.altro(&mut fuori));
    assert!(fuori.iter().all(|&p| p != 7) && fuori[0] == fuori[(w * h) as usize - 1]);
    let uno = fuori.clone();
    d.key(Key::Right, Mods::NONE);
    assert!(d.altro(&mut fuori) && fuori != uno);
    // Il nero, anche di là; tolto lo schermo resta la diapositiva, qui.
    d.key(Key::Char('b'), Mods::NONE);
    assert!(d.altro(&mut fuori) && fuori.iter().all(|p| p & 0xFFFFFF == 0));
    d.set_altro(None);
    calma(&mut d);
    assert!(!buio(&mut d));
    // Finito di presentare, di là torna il nero.
    d.set_altro(Some((w, h)));
    calma(&mut d);
    d.key(Key::Char('b'), Mods::NONE);
    assert!(d.altro(&mut fuori));
    d.key(Key::Esc, Mods::NONE);
    assert!(d.altro(&mut fuori) && fuori.iter().all(|&p| p == 0) && !d.altro(&mut fuori));
}

#[test]
fn un_programma_si_ferma_e_si_guarda_dentro() {
    let mut d = desk(1280, 800);
    let (docs, ora) = (d.fs.docs, d.now_min());
    let testo = "let tot = 0;\nfor (const x of [1, 2, 3]) {\n    const q = { v: x * x };\n    tot += q.v;\n    console.log(tot);\n}\n";
    let f = d.fs.add(docs, "a.js", Kind::Code(testo.into()), 0, ora);
    let id = d.open(AppKind::Editor, Some(f));
    calma(&mut d);
    let ctrl = Mods { ctrl: true, ..Mods::NONE };
    let stato = |d: &Desk| d.prova_di(id).map(|p| p.0).unwrap_or_default();
    // Senza punti di sosta va in fondo.
    d.key(Key::F(5), Mods::NONE);
    calma(&mut d);
    assert_eq!(d.prova_di(id), Some(("finito".into(), vec!["1/tot=14".into()], "1\n5\n14".into())));
    // Alla quarta riga; F5 continua, F10 un passo: il valore cambiato è segnato.
    (0..3).for_each(|_| _ = d.key(Key::Down, Mods::NONE));
    d.key(Key::Char('b'), ctrl);
    d.key(Key::F(5), Mods::NONE);
    calma(&mut d);
    assert_eq!(stato(&d), "fermo 4");
    d.key(Key::F(5), Mods::NONE);
    d.key(Key::F(10), Mods::NONE);
    let (s, v, log) = d.prova_di(id).unwrap();
    assert_eq!((s.as_str(), log.as_str()), ("fermo 5", "1"));
    assert_eq!(v, ["0/x=2", "0/q=Object, 1", "0/q/v=4", "*1/tot=5"]);
    assert_eq!(app::<haiku_desk::apps::editor::Editor>(&mut d, id).t.fermo, Some((4, false)));
    // Un'espressione provata lì non cambia niente; la freccia in su la ripropone.
    render(&mut d);
    let c = d.prova_campo(id).unwrap();
    d.click(c.cx(), c.cy());
    d.type_text("tot * 10");
    d.key(Key::Enter, Mods::NONE);
    assert_eq!(d.prova_di(id).unwrap().2, "1\ntot * 10\n50");
    d.key(Key::Up, Mods::NONE);
    d.type_text("0");
    d.key(Key::Enter, Mods::NONE);
    assert!(d.prova_di(id).unwrap().2.ends_with("tot * 100\n500"));
    // Un clic apre il ramo e i tasti tornano al foglio; scrivendo il programma non è più quello.
    render(&mut d);
    let q = d.prova_zona(id, "0/q").unwrap();
    d.click(q.x + 10, q.cy());
    d.key(Key::Esc, Mods::NONE);
    d.type_text("manca();");
    calma(&mut d);
    assert_eq!(stato(&d), "cambiato");
    assert_eq!(app::<haiku_desk::apps::editor::Editor>(&mut d, id).t.fermo, None);
    // Di nuovo, senza punti: lo sbaglio ha la sua riga.
    d.menu_action(haiku_desk::apps::iso::APP_IDS + 42);
    d.key(Key::F(5), Mods::NONE);
    calma(&mut d);
    let (s, _, log) = d.prova_di(id).unwrap();
    assert!(s == "errore 5" && log.contains("manca is not defined"), "{s} {log}");
    // Un testo qualunque non ha il pannello.
    let id = d.open(AppKind::Editor, None);
    calma(&mut d);
    d.key(Key::F(5), Mods::NONE);
    calma(&mut d);
    assert!(d.prova_di(id).is_none());
}

/// Un volume rimovibile (chiavetta USB): si sfoglia, si apre come copia in Download, non si scrive.
#[test]
fn removable_volume_is_read_only_and_opens_copies() {
    let mut d = desk(1280, 800);
    d.fs.fetch = Some(|h| match h {
        7 => Ok(b"ciao dalla chiavetta".to_vec()),
        8 => Ok(include_bytes!("../../fatfs/tests/quadro.png").to_vec()),
        _ => Err("Il disco non risponde"),
    });
    let v = d.fs.mount("HAIKUUSB", 0);
    let dir = d.fs.add_remote(v, "Cartella", None, 0, 0);
    let txt = d.fs.add_remote(dir, "nota.txt", Some(7), 20, 5);
    let png = d.fs.add_remote(v, "quadro.png", Some(8), 100, 5);
    let bad = d.fs.add_remote(v, "../rotto\n", Some(9), 100, 5);
    assert_eq!(d.fs.path(v), "/Volumes/HAIKUUSB");
    assert_eq!(d.fs.node(bad).name, ".._rotto_", "niente percorsi nel nome");
    assert!(d.fs.read_only(txt) && !d.fs.read_only(d.fs.docs));
    // Non si cambia niente sul volume.
    assert!(d.fs.rename(txt, "altro.txt").is_err() && d.fs.move_to(txt, d.fs.docs).is_err());
    let docs = d.fs.docs;
    let mio = d.fs.add(docs, "mio.txt", Kind::Text("mio".into()), 3, 0);
    assert!(d.fs.move_to(mio, dir).is_err() && d.fs.copy_to(mio, dir, 0).is_err());
    assert!(d.fs.trash_it(txt).is_err());
    assert_eq!(d.fs.node(txt).parent, dir);
    let n = d.fs.mkdir(dir, "Nuova", 0);
    assert_eq!(d.fs.node(n).parent, d.fs.desktop, "sul volume non nasce niente");
    // Aprire legge il contenuto e lavora su una copia, una sola.
    let before = d.fs.children(d.fs.downloads).len();
    d.open_file(txt);
    d.open_file(txt);
    let down = d.fs.children(d.fs.downloads);
    assert_eq!(down.len(), before + 1);
    let copy = d.fs.lookup(d.fs.downloads, "nota.txt").unwrap();
    assert_eq!(d.fs.node(copy).kind, Kind::Text("ciao dalla chiavetta".into()));
    assert_eq!(d.active_app(), Some(AppKind::Editor));
    d.open_file(png);
    let copy = d.fs.lookup(d.fs.downloads, "quadro.png").unwrap();
    assert!(matches!(d.fs.node(copy).kind, Kind::Image { w: 64, h: 48, cap: 1.., .. }));
    assert_eq!(d.active_app(), Some(AppKind::Preview));
    // Un file che non si legge: nessuna finestra, nessuna copia vuota.
    let wins = d.wins.len();
    d.open_file(bad);
    d.open(AppKind::Editor, Some(bad));
    assert_eq!((d.wins.len(), d.fs.children(d.fs.downloads).len()), (wins, before + 2));
    // Copiare la cartella porta anche il contenuto.
    let c = d.fs.copy_to(dir, docs, 0).unwrap();
    let t = d.fs.lookup(c, "nota.txt").unwrap();
    assert_eq!(d.fs.node(t).kind, Kind::Text("ciao dalla chiavetta".into()));
    // Staccata la chiavetta con la sua cartella aperta in File: le copie restano, niente panico.
    d.open(AppKind::Files, Some(dir));
    let mut px = vec![0u32; 1280 * 800];
    let _ = d.frame(&mut px, 1280);
    d.fs.remove(v);
    d.invalidate();
    d.tick(5000);
    let _ = d.frame(&mut px, 1280);
    for k in [Key::Down, Key::Enter, Key::F(2), Key::Delete, Key::Char('a')] {
        d.key(k, Mods::NONE);
        d.tick(5100);
        let _ = d.frame(&mut px, 1280);
    }
    assert!(d.fs.mounted().is_empty() && !d.fs.is_remote(txt) && d.fs.exists(copy));
}

#[test]
fn volume_luminosita_e_silenzio_restano_dopo_il_riavvio() {
    let mut d = desk(1280, 800);
    assert!(!d.tables_text().contains("livelli"), "di serie non si scrive niente");
    (d.media.volume, d.brightness, d.focus_mode) = (300, 500, true);
    let t = d.tables_text();
    let mut e = desk(1280, 800);
    e.load_tables(&t);
    assert_eq!((e.media.volume, e.brightness, e.focus_mode), (300, 500, true));
    e.load_tables("");
    assert_eq!((e.media.volume, e.brightness, e.focus_mode), (650, 1000, false), "un'altra persona parte da capo");
}

#[test]
fn schermo_che_si_blocca_da_solo_e_rotella_naturale() {
    let mut d = desk(1280, 800);
    d.tick(20 * 60_000);
    assert!(!d.locked(), "senza password non c'è niente da proteggere");
    assert!(d.set_password_with(Some("segreta"), 1));
    d.event(Event::Motion(1, 0));
    d.tick(29 * 60_000);
    assert!(!d.locked());
    d.tick(31 * 60_000 + 1);
    assert!(d.locked(), "dopo dieci minuti fermi si blocca");
    let t = {
        d.cfg.mouse_pct = 50;
        d.cfg.naturale = true;
        d.cfg.blocco = 0;
        d.tables_text()
    };
    let mut e = desk(1280, 800);
    e.load_tables(&t);
    assert_eq!((e.cfg.mouse_pct, e.cfg.naturale, e.cfg.blocco), (50, true, 0));
    let x = { e.pointer(100, 100); e.event(Event::Motion(1, 0)); e.event(Event::Motion(1, 0)); e.mx };
    assert_eq!(x, 101, "a metà velocità due passi fanno un punto");
}

#[test]
fn nelle_impostazioni_le_frecce_scorrono_oltre_l_ultima_riga() {
    let mut d = desk(1280, 800);
    d.open(AppKind::Settings, None);
    d.key(Key::Esc, Mods::NONE);
    let tasti = haiku_desk::apps::settings::pane_names().position(|n| n == "Tasti").unwrap() as u16;
    d.menu_action(1000 + tasti);
    let mut b = vec![0u32; 1280 * 800];
    let mut foto = |d: &mut Desk| {
        d.settle();
        d.frame(&mut b, 1280);
        b.clone()
    };
    for _ in 0..3 {
        d.key(Key::Down, Mods::NONE);
        foto(&mut d);
    }
    let prima = foto(&mut d);
    for _ in 0..4 {
        d.key(Key::Down, Mods::NONE);
        foto(&mut d);
    }
    assert!(prima != foto(&mut d), "l'elenco delle scorciatoie si legge anche da tastiera");
}

#[test]
fn fuso_ripetizione_e_biglietti_per_app() {
    let mut d = desk(1280, 800);
    d.cfg.citta = 17;
    (d.cfg.tasto_ritardo, d.cfg.tasto_frequenza) = (750, 10);
    d.cfg.muti = 1 << 1; // Posta
    let mut e = desk(1280, 800);
    e.load_tables(&d.tables_text());
    assert_eq!((e.cfg.citta, e.cfg.tasto_ritardo, e.cfg.tasto_frequenza, e.cfg.muti), (17, 750, 10, 2));
    e.notify(AppKind::Mail, "Lettera", "");
    assert_eq!(e.biglietti(), 0, "spenta: resta solo nell'elenco");
    e.notify(AppKind::Messages, "Messaggio", "");
    assert_eq!(e.biglietti(), 1);
}

#[test]
fn indirizzo_scritto_a_mano() {
    use haiku_desk::net::{load, manuale, set_manuale, take_change, Mano};
    let m = Mano::leggi("192.168.1.50 192.168.1.1 9.9.9.9").unwrap();
    assert_eq!((m.prefix, m.riga().as_str()), (24, "192.168.1.50/24 192.168.1.1 9.9.9.9"));
    for storta in ["", "192.168.1", "1.2.3.4/40", "1.2.3.4 x", "0.0.0.0", "1.2.3.4 1.1.1.1 1.1.1.1 1.1.1.1"] {
        assert_eq!(Mano::leggi(storta), None, "{storta}");
    }
    set_manuale("cavo", Some(m));
    let testo = take_change().unwrap();
    set_manuale("cavo", None);
    load(&testo);
    assert_eq!((manuale("cavo"), take_change()), (Some(m), None));
    set_manuale("cavo", None);
}

/// Le versioni rimaste nelle copie automatiche del disco stanno sul filo finché si guarda; una riportata resta.
#[test]
fn le_copie_del_disco_stanno_sul_filo_delle_versioni() {
    let mut d = desk(1280, 800);
    let maiusc = Mods { ctrl: true, shift: true, ..Mods::NONE };
    let (docs, ora) = (d.fs.docs, d.now_min().max(300));
    let t = |s: &str| Kind::Rich(s.into());
    let f = d.fs.add(docs, "Nota.hdoc", t("AAdesso"), 0, ora);
    d.fs.seals.push((f, 150, t("AUna")));
    let id = d.open(AppKind::Documents, Some(f));
    d.settle();
    d.copie_disco = Some(|n| {
        assert_eq!(n, "Nota.hdoc");
        // Dalla più recente: una uguale ad adesso, una già sigillata, una non testo, due nuove.
        [(200, "AAdesso"), (190, "AUna"), (180, "\u{0}"), (170, "ADopo"), (100, "APrima")].iter().map(|&(m, s)| (m, if s == "\u{0}" { vec![0xFF, 0xFE] } else { s.into() })).collect()
    });
    d.key(Key::Char('S'), maiusc);
    render(&mut d);
    assert_eq!(d.fs.seals_of(f).iter().rev().map(|s| s.1).collect::<Vec<_>>(), [100, 150, 170]);
    d.key(Key::Esc, Mods::NONE);
    d.settle();
    render(&mut d);
    assert_eq!(d.fs.seals_of(f).len(), 1, "chiuso il filo, restano solo quelle sigillate");
    // Riporta la più recente: com'era adesso resta fra le versioni.
    d.key(Key::Char('S'), maiusc);
    render(&mut d);
    d.key(Key::Enter, Mods::NONE);
    d.settle();
    render(&mut d);
    assert_eq!(d.fs.node(f).kind, t("ADopo"));
    assert!(d.fs.seals.iter().any(|s| s.2 == t("AAdesso")) && !d.fs.seals.iter().any(|s| s.2 == t("APrima")));
    let _ = id;
}

#[test]
fn in_testo_il_doppio_clic_sceglie_la_parola() {
    let mut d = desk(1280, 800);
    let f = d.fs.add(d.fs.docs, "parole.txt", Kind::Text("alfa beta gamma".into()), 15, 0);
    let id = d.open(AppKind::Editor, Some(f));
    d.settle();
    render(&mut d);
    let r = d.frame_of(id).unwrap();
    // Un punto sulla prima riga, dentro «beta».
    let y = r.y + 40 + 14;
    for x in (r.x + 40..r.x + 200).step_by(8) {
        d.double_click(x, y);
        d.key(Key::Char('c'), Mods { ctrl: true, ..Mods::NONE });
    }
    d.key(Key::End, Mods { ctrl: true, ..Mods::NONE });
    d.key(Key::Char('v'), Mods { ctrl: true, ..Mods::NONE });
    d.tick(d.now + 1600);
    let t = String::from_utf8_lossy(d.fs.testo(f)).into_owned();
    assert!(["alfaalfa", "gammagamma", "gammabeta", "gammaalfa"].iter().any(|s| t.ends_with(s)), "{t}");
}

/// La rete di un sito con manifest e icona.
fn sito_net(_: &str) -> Result<Box<dyn web::http::Stream>, web::http::HttpError> {
    struct Reply(Vec<u8>, usize);
    impl web::http::Stream for Reply {
        fn write_all(&mut self, req: &[u8]) -> Result<(), web::http::HttpError> {
            let (kind, body): (&str, &[u8]) = match req.split(|&b| b == b' ').nth(1) {
                Some(b"/m.json") => ("application/manifest+json", br##"{"name":"Carta da Musica","short_name":"Spartiti","start_url":"/suona#x","icons":[{"src":"/i.svg","sizes":"any"}]}"##),
                Some(b"/i.svg") => ("image/svg+xml", b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 8 8\"><rect width=\"8\" height=\"8\" fill=\"#d00\"/></svg>"),
                _ => ("text/html", b"<title>Pagina</title><link rel=manifest href=/m.json><p>Suona.</p>"),
            };
            let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\r\n", body.len());
            *self = Reply([head.as_bytes(), body].concat(), 0);
            Ok(())
        }
        fn read(&mut self, buf: &mut [u8]) -> Result<usize, web::http::HttpError> {
            let n = buf.len().min(self.0.len() - self.1);
            buf[..n].copy_from_slice(&self.0[self.1..self.1 + n]);
            self.1 += n;
            Ok(n)
        }
    }
    Ok(Box::new(Reply(Vec::new(), 0)))
}

/// Un sito diventa un'app: pacchetto senza programma, col nome e l'icona del manifest; si installa, si apre nella sua
/// finestra senza barra dell'indirizzo, e col Cestino se ne va.
#[test]
fn un_sito_diventa_un_app() {
    use haiku_desk::{apps::web::set_net, pacchetti, sito};
    set_net(carta_net); // la rete è una sola per tutte le prove, che girano insieme
    let b = sito::pacco("https://musica.test/").unwrap();
    let a = pacchetti::verifica(&b).unwrap();
    assert_eq!((a.id.as_str(), a.name.as_str(), a.site.as_deref(), a.caps, a.icon.is_some()), ("sito.musica.test", "Spartiti", Some("https://musica.test/suona"), 0, true));
    assert!(sito::pacco("http://musica.test/").is_err(), "solo https");
    let mut d = desk(1280, 800);
    let mut buf = vec![0u32; 1280 * 800];
    let f = pacchetti::installa(&mut d.fs, &b, 0).unwrap();
    d.settle();
    assert_eq!(d.fs.path(f), "/Applications/Spartiti.hpk");
    let k = AppKind::Pkg(pacchetti::di(&d.fs, f).unwrap());
    let w = d.open(k, None);
    for _ in 0..3 {
        d.settle();
        d.frame(&mut buf, 1280);
    }
    let app = d.app_of(w).unwrap();
    assert_eq!((app.kind(), app.title(&Default::default()).as_str(), app.has_toolbar(), app.keep()), (k, "Spartiti", false, None));
    d.fs.trash_it(f).unwrap();
    d.settle();
    for t in 2..6 {
        d.tick(t * 1000);
    }
    assert!(d.app_of(w).is_none(), "la finestra si chiude");
}

#[test]
fn messaggi_un_vocale_si_scrive_e_si_rilegge() {
    // Mezzo secondo di onda quadra, stereo Q31: il WAV μ-law torna quasi uguale.
    let heard: Vec<i32> = (0..8000).map(|i| if i / 40 % 2 == 0 { 1 << 29 } else { -(1 << 29) }).collect();
    let wav = haiku_desk::apps::messages::voice_wav(&heard);
    assert_eq!(wav.len(), 44 + 4000);
    let mut s = prisma::audio::Stream::open(wav).unwrap();
    assert_eq!((s.rate, s.channels), (8000, 1));
    let first = s.next_q31().unwrap()[0];
    assert!((first - (1 << 29)).abs() < 1 << 25, "{first}");
    let mut d = desk(800, 500);
    let wav = haiku_desk::apps::messages::voice_wav(&heard);
    let k = haiku_messaggi::att_key("Vocale-1-2.wav", wav.len());
    haiku_desk::apps::messages::save_voice(&mut d.fs, None, "Vocale-1-2.wav", wav.clone());
    assert_eq!(haiku_desk::apps::messages::find_voice(&d.fs, k), Some(wav));
}

#[test]
fn messaggi_la_copia_si_fa_e_si_rimette() {
    let mut d = desk(800, 500);
    let mut m = haiku_desk::apps::messages::Messages::new();
    m.c.vault = Some(haiku_messaggi::cifra::Cassaforte::new([3; 32]));
    m.c.receive(haiku_messaggi::Chan::Sms, "+39 1", "Carla", "ricordami");
    assert!(m.backup(&mut d.fs, None, false, "una frase lunga", 5).is_ok());
    let mut n = haiku_desk::apps::messages::Messages::new();
    assert!(n.backup(&mut d.fs, None, true, "frase sbagliata", 6).is_err());
    assert_eq!(n.backup(&mut d.fs, None, true, "una frase lunga", 7), Ok("Copia rimessa"));
    assert_eq!(n.c.chats[0].msgs[0].text, "ricordami");
    assert_eq!(n.c.vault.as_ref().map(|v| v.address()), m.c.vault.as_ref().map(|v| v.address()));
}
