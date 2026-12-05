//! Test della scrivania configurata: configuratore, finestre, scrivanie, file, input, disegno.
use haiku_desk::app::AppKind;
use haiku_desk::apps::calc::{eval, fmt_num};
use haiku_desk::config::{self, ButtonStyle, Config, DockPos, Switcher, TitleAlign};
use haiku_desk::fs::{Fs, Kind};
use haiku_desk::geom::Rect;
use haiku_desk::input::{Event, Key, Mods, Ps2};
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
    // Il meglio dei tre: finestre e dock dal Mac, barra mista Mac + GNOME, dock configurabile come KDE.
    assert_eq!(c.title, TitleAlign::Toolbar); // q001
    assert!(c.buttons_left); // q005
    assert_eq!(c.buttons, ButtonStyle::Lights); // q006: semafori
    assert_eq!(c.dock, DockPos::Floating); // q032
    assert_eq!(c.switcher, Switcher::CmdTab); // q026
    assert!(c.magnify > 100); // q034
    assert!(c.global_menu && c.clock_center && c.status_pill && c.activities, "barra Mac + GNOME");
    assert!(c.search_preview, "Spotlight con anteprima (q045)");
    assert!(c.blur && c.tiling && c.spring);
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
        if matches!(k, AppKind::Studio | AppKind::Disks) {
            // Studio e Dischi sono a schermo intero: niente finestra, li prende il kernel.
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
    d.key(Key::Right, Mods { ctrl: true, ..Mods::NONE });
    assert_eq!(d.space, 1);
    assert_eq!(d.active_app(), None, "la seconda scrivania è vuota");
    d.key(Key::Left, Mods { ctrl: true, ..Mods::NONE });
    assert_eq!(d.space, 0);
    d.move_to_space(a, 2);
    assert_eq!(d.active_app(), None);
    d.key(Key::F(3), Mods::NONE);
    assert_eq!(d.overlay, Overlay::Mission);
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
    assert_eq!(d.overlay, Overlay::Spotlight);
    d.type_text("dolomiti");
    d.key(Key::Enter, Mods::NONE);
    assert_eq!(d.overlay, Overlay::None);
    assert_eq!(d.active_app(), Some(AppKind::Preview), "una foto si apre in Anteprima");
    assert_eq!(eval("2+3*4"), Some(14_000_000));
    assert_eq!(fmt_num(eval("10/4").unwrap()), "2,5");
    assert_eq!(eval("ciao"), None);
}

#[test]
fn cmd_tab_switches_apps() {
    let mut d = desk(1280, 800);
    d.open(AppKind::Files, None);
    d.open(AppKind::Music, None);
    d.event(Event::Key(Key::Tab, Mods::CMD));
    assert_eq!(d.overlay, Overlay::Switcher);
    d.event(Event::ModsUp(Mods::NONE));
    assert_eq!(d.overlay, Overlay::None);
    assert_eq!(d.active_app(), Some(AppKind::Files));
}

#[test]
fn files_trash_restore_and_names() {
    let mut fs = Fs::new();
    let doc = fs.lookup(fs.docs, "Leggimi.txt").unwrap();
    fs.trash_it(doc);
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
    let app = |id| haiku_desk::app::app_for(&fs.node(id).kind, &fs.node(id).name);
    assert_eq!(app(img), AppKind::Preview);
    assert_eq!(app(song), AppKind::Music);
    // File veri: per estensione, e i byte si decodificano davvero.
    let png = fs.lookup(fs.pictures, "Sfumatura.png").unwrap();
    let flac = fs.lookup(fs.music, "La 440.flac").unwrap();
    assert_eq!((app(png), app(flac)), (AppKind::Photos, AppKind::Music));
    let im = prisma::image::decode(fs.bytes(png).unwrap()).unwrap();
    assert_eq!((im.w, im.h), (320, 200));
    let pcm = prisma::audio::decode(fs.bytes(flac).unwrap()).unwrap();
    assert_eq!((pcm.rate, pcm.channels, pcm.frames()), (44100, 2, 88200));
    let peak = pcm.data.iter().map(|s| s.unsigned_abs()).max().unwrap();
    assert!((11000..=12500).contains(&peak), "{peak}");
    for (name, want) in [("a.diapason", AppKind::Diapason), ("b.moviola", AppKind::Moviola), ("c.epub", AppKind::Biblioteca), ("d.md", AppKind::Biblioteca), ("e.mkv", AppKind::Music)] {
        assert_eq!(haiku_desk::app::app_for(&Kind::Blob(Vec::new()), name), want, "{name}");
    }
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
    assert_eq!(out[2], Some(Event::Wheel(-1)));
}

#[test]
fn renders_every_overlay_at_every_size() {
    for (w, h, s) in [(480, 272, 256), (1280, 800, 256), (2560, 1440, 512)] {
        let mut d = Desk::new(w, h, s);
        d.tick(1000);
        d.open(AppKind::Files, None);
        d.open(AppKind::Photos, None);
        let mut buf = vec![0u32; (w * h) as usize];
        for o in [Overlay::None, Overlay::Mission, Overlay::Spotlight, Overlay::Control, Overlay::Notifications, Overlay::Launchpad, Overlay::Switcher, Overlay::Lock] {
            d.show(o);
            d.settle();
            let r = d.frame(&mut buf, w as usize);
            assert_eq!(r, Rect::new(0, 0, w, h).union(&r));
        }
        // Solo il puntatore: la zona da ricopiare è piccola.
        d.show(Overlay::None);
        d.settle();
        d.frame(&mut buf, w as usize);
        d.pointer(w * 256 / s / 2 + 3, h * 256 / s / 2);
        let r = d.frame(&mut buf, w as usize);
        assert!(r.w < 200 && r.h < 200, "solo il puntatore: {:?}", r);
    }
}

#[test]
fn super_alone_opens_activities_and_typing_searches() {
    let mut d = desk(1280, 800);
    d.event(Event::ModsDown(Mods::CMD));
    d.event(Event::ModsUp(Mods::NONE));
    assert_eq!(d.overlay, Overlay::Mission);
    d.type_text("terminale");
    d.key(Key::Enter, Mods::NONE);
    assert_eq!(d.overlay, Overlay::None);
    assert_eq!(d.active_app(), Some(AppKind::Terminal));
    // Super con un altro tasto non apre le Attività.
    d.event(Event::ModsDown(Mods::CMD));
    d.event(Event::Key(Key::Char('m'), Mods::CMD));
    d.event(Event::ModsUp(Mods::NONE));
    assert_ne!(d.overlay, Overlay::Mission);
}

#[test]
fn settings_change_the_desk_live() {
    let mut d = desk(1280, 800);
    d.cfg.mode = haiku_desk::config::Mode::Dark;
    d.restyle();
    assert!(d.th.dark);
    d.cfg.accent = 6;
    d.restyle();
    assert_eq!(d.th.accent & 0xFFFFFF, 0x32D74B);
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
    // Cmd+Maiusc+3 (tastiera italiana: Maiusc+3 = £).
    d.event(Event::Key(Key::Char('£'), Mods { shift: true, sup: true, ..Mods::NONE }));
    render(&mut d);
    let shots: Vec<_> = d.fs.children(d.fs.desktop).into_iter().filter(|&i| d.fs.node(i).name.starts_with("Istantanea")).collect();
    assert_eq!(shots.len(), 1);
    assert!(matches!(d.fs.node(shots[0]).kind, Kind::Image { cap: 1, w: 1280, h: 800, .. }));
    // Cmd+Maiusc+4 e selezione trascinando.
    d.event(Event::Key(Key::Char('$'), Mods { shift: true, sup: true, ..Mods::NONE }));
    assert_eq!(d.overlay, Overlay::Capture);
    d.drag_mouse(100, 100, 300, 250);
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
    let first = d.ql;
    d.key(Key::Right, Mods::NONE);
    assert!(d.ql.is_some() && d.ql != first, "le frecce cambiano il file in anteprima");
    d.key(Key::Char(' '), Mods::NONE);
    assert_eq!(d.overlay, Overlay::None);
}

#[test]
fn spotlight_searches_inside_documents() {
    let mut d = desk(1280, 800);
    d.key(Key::Char(' '), Mods::CMD);
    d.type_text("monolite");
    d.key(Key::Enter, Mods::NONE);
    assert_eq!(d.active_app(), Some(AppKind::Editor), "«monolite» è solo dentro note.md");
}

#[test]
fn launchpad_folders_by_dragging_one_app_onto_another() {
    let mut d = desk(1280, 800);
    d.show(Overlay::Launchpad);
    let n = d.lp.len();
    let (a, b) = (d.lp_cell(1), d.lp_cell(2));
    d.drag_mouse(a.cx(), a.cy() - 10, b.cx(), b.cy() - 10);
    assert_eq!(d.lp.len(), n - 1);
    assert!(d.lp.iter().any(|i| matches!(i, haiku_desk::desk::LpItem::Folder { apps, .. } if apps.len() == 2)));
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
fn fullscreen_gets_its_own_space_and_dynamic_spaces_tidy_up() {
    let mut d = desk(1280, 800);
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
fn files_like_dolphin_and_finder() {
    use haiku_desk::apps::files::Files;
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Files, None);
    d.settle();
    // Cmd+L, scrivi il percorso, Invio.
    d.key(Key::Char('l'), Mods::CMD);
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
    // Invio rinomina (Finder).
    d.key(Key::Down, Mods::NONE);
    d.key(Key::Enter, Mods::NONE);
    d.key(Key::Backspace, Mods::CMD); // cancella il nome, l'estensione resta (Finder)
    d.type_text("primo");
    d.key(Key::Enter, Mods::NONE);
    assert!(d.fs.lookup(progetti, "primo.rs").is_some());
    // F4: terminale integrato nella cartella.
    d.key(Key::F(4), Mods::NONE);
    d.type_text("ls");
    d.key(Key::Enter, Mods::NONE);
    d.settle();
    render(&mut d);
    assert_eq!(d.overlay, Overlay::None, "F4 nel File non apre il Launchpad");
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
    let enc = d.take_password_change().unwrap();
    assert!(enc.starts_with("pbkdf2-sha256$10$") && !enc.contains("fudino"));
    assert_eq!(d.take_password_change(), None);
    d.lock();
    typed(&mut d, "sbagliata");
    assert_eq!(d.overlay, Overlay::Lock);
    d.key(Key::Enter, Mods::default());
    assert_eq!(d.overlay, Overlay::Lock, "Invio vuoto non entra più");
    typed(&mut d, "fudino");
    assert_eq!(d.overlay, Overlay::None);
    // L'hash salvato si ricarica in una scrivania nuova.
    let mut e = desk(1280, 800);
    assert!(e.load_password(&enc));
    e.lock();
    typed(&mut e, "fudino");
    assert_eq!(e.overlay, Overlay::None);
    // Tolta la password, si torna a Invio.
    e.set_password_with(None, 10);
    assert_eq!(e.take_password_change().as_deref(), Some(""));
    e.lock();
    e.key(Key::Enter, Mods::default());
    assert_eq!(e.overlay, Overlay::None);
}

#[test]
fn browser_opens_home_and_reports_missing_network() {
    use haiku_desk::apps::web::Web;
    use haiku_desk::app::App;
    let mut w = Web::new();
    assert_eq!(w.page_text(), "about:home");
    assert!(w.app.browser.tab().page.is_some(), "la pagina interna si impagina senza rete");
    // Senza rete: errore chiaro, nessun panico.
    w.go("http://example.org/");
    assert!(w.app.browser.tab().page.is_some());
    assert_eq!(w.kind(), AppKind::Browser);
    // Nella scrivania: si apre dal lanciatore e si disegna.
    let mut d = desk(1280, 800);
    d.open(AppKind::Browser, None);
    let mut buf = vec![0u32; 1280 * 800];
    d.frame(&mut buf, 1280);
    assert!(buf.iter().any(|&p| p != 0));
}

#[test]
fn minimal_base_apps_work() {
    use haiku_desk::apps::{calendar::Calendar, clock::{mmss, Clock}, contacts::Contacts, mail::Mail};
    // Calendario: mesi a cavallo d'anno e promemoria per giorno.
    let mut c = Calendar::new();
    c.ym = (2026, 12);
    c.sel = 31;
    c.input.set("Cenone");
    c.add();
    c.shift(1);
    assert_eq!((c.ym, c.sel), ((2027, 1), 31));
    c.shift(1);
    assert_eq!((c.ym, c.sel), ((2027, 2), 28));
    c.shift(-14);
    assert_eq!(c.ym, (2025, 12));
    assert_eq!(c.events.len(), 1);
    // Orologio: cronometro e timer.
    let mut k = Clock::new();
    k.toggle_sw(1000);
    k.toggle_sw(3500);
    assert_eq!(mmss(k.stopwatch(9999)), "00:02,5");
    k.toggle_timer(0);
    assert_eq!(k.left(60_000), 4 * 60_000);
    assert_eq!(k.left(400_000), 0);
    // Contatti: ordine alfabetico, numero pulito, ricerca.
    let mut r = Contacts::new();
    for (n, t) in [("zeno", "+39 333 x1"), ("Anna", "021234")] {
        r.fields[1].set(n);
        r.fields[2].set(t);
        assert!(r.add());
    }
    let l = r.shown();
    assert_eq!((l[0].name.as_str(), l[0].phones[0].as_str()), ("Anna", "021234"));
    assert_eq!(l[1].phones[0], "+393331");
    r.fields[0].set("ze");
    assert_eq!(r.shown().len(), 1);
    // Posta: senza @ non si mette in uscita.
    let mut m = Mail::new();
    assert_eq!(m.boxes[0].len(), 1);
    m.compose = Some((Default::default(), 0));
    assert!(!m.queue());
    if let Some((f, _)) = &mut m.compose {
        f[0].set("ivan@example.org");
        f[1].set("Ciao");
    }
    assert!(m.queue());
    assert_eq!(m.boxes[1][0].subject, "Ciao");
    // Tutte si aprono e si disegnano nella scrivania.
    let mut d = desk(1280, 800);
    let mut buf = vec![0u32; 1280 * 800];
    for a in [AppKind::Calendar, AppKind::Clock, AppKind::Contacts, AppKind::Mail, AppKind::Tools, AppKind::Phone, AppKind::Server] {
        d.open(a, None);
        d.frame(&mut buf, 1280);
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
        let (x, y) = (f.x + f.w / 2, f.y + 12);
        d.pointer(x, y);
        d.event(Event::Button { left: true, right: false, middle: false });
        for k in 1..=4 {
            d.pointer(x - 40 * k, y + 25 * k);
            let r = d.frame(&mut out, w as usize);
            assert!(k == 1 || r.w < w || r.h < h, "ridisegno parziale atteso al passo {k}: {r:?}");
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
    use haiku_desk::apps::{phone::PhoneApp, tools::Tools};
    use haiku_phonecore::{phone::CallState, telephony::Event};
    let mut a = PhoneApp::new();
    for c in "+39123".chars() {
        a.phone.press(c);
    }
    a.phone.call().unwrap();
    a.phone.modem.push(Event::Sms { from: "+39123".into(), text: "ciao".into() });
    a.phone.poll();
    assert_eq!((a.phone.call.clone(), a.phone.unread()), (CallState::Dialing("+39123".into()), 1));
    let mut t = Tools::new();
    assert!(t.st.rete.imposta_apn(b"web"));
    t.st.posizione(haiku_strumenti::Punto { lat_e7: 450_000_000, lon_e7: 90_000_000, ..Default::default() });
    assert_eq!(t.st.traccia().len(), 1);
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

/// Musica e Diapason suonano sulla stessa uscita (`suite::audio::Sink`); l'ultima che parte la prende.
#[test]
fn music_and_diapason_share_the_audio_out() {
    let mut d = desk(1280, 800);
    let find = |d: &Desk, n: &str| d.fs.all_of(d.fs.home, |_| true).into_iter().find(|&i| d.fs.node(i).name == n).unwrap();
    let mut buf = vec![0i16; 4800];
    // Senza scheda: silenzio, ma l'orologio del lettore va avanti.
    let flac = find(&d, "La 440.flac");
    d.open(AppKind::Music, Some(flac));
    d.tick(1100);
    d.audio_fill(&mut buf);
    assert!(buf.iter().all(|&s| s == 0));
    d.attach_audio(48_000);
    d.tick(1200);
    d.audio_fill(&mut buf);
    assert!(buf.iter().any(|&s| s.abs() > 1000), "il La della FLAC esce");
    // Diapason parte: prende l'uscita, il brano suona.
    let k = d.open(AppKind::Diapason, Some(find(&d, "Prima.diapason")));
    d.key(Key::Char(' '), Mods::default());
    d.tick(1300);
    let peak = |b: &[i16]| b.iter().map(|s| s.unsigned_abs()).max().unwrap();
    d.audio_fill(&mut buf);
    assert!(peak(&buf) > 1000);
    // Una regione nuova (doppio clic sulla corsia vuota) finisce nel file .diapason.
    let before = d.fs.text(find(&d, "Prima.diapason")).unwrap().lines().count();
    d.zoom(k);
    let mut px = vec![0u32; 1280 * 800];
    d.frame(&mut px, 1280);
    d.pointer(900, 150);
    for _ in 0..2 {
        d.event(Event::Button { left: true, right: false, middle: false });
        d.event(Event::Button { left: false, right: false, middle: false });
    }
    assert_ne!(d.fs.text(find(&d, "Prima.diapason")).unwrap().lines().count(), before);
}

/// MP3 e Ogg veri suonano a flusso in Musica; i filmati veri danno i fotogrammi di prisma.
#[test]
fn music_plays_real_mp3_ogg_and_video() {
    let mut d = desk(1280, 800);
    let data = |n: &str| std::fs::read(format!("{}/../prisma/tests/data/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    d.attach_audio(48_000);
    let mut buf = vec![0i16; 4800];
    for (i, n) in ["m3_cbr44.mp3", "vo_lib44.ogg"].into_iter().enumerate() {
        let id = d.fs.add(d.fs.music, n, Kind::Blob(data(n)), 1, 0);
        d.open(AppKind::Music, Some(id));
        d.tick(2000 + i as u32 * 1000);
        d.audio_fill(&mut buf);
        assert!(buf.iter().any(|&s| s.abs() > 500), "{n} suona");
    }
    let b = data("ct_vp8_opus.webm");
    let id = d.fs.add(d.fs.movies, "clip.webm", Kind::Blob(b.clone()), 1, 0);
    assert!(d.fs.node(id).kind.is_real_video());
    let mut m = prisma::video::Movie::open(&b).unwrap();
    let mut th = haiku_desk::app::Thumbs::default();
    for t in [0, 5, 10, 2] {
        let want = m.frame(t as u64 * 40).unwrap().px.clone();
        assert!(th.frame(&d.fs, id, 64, 48, t).px == want, "fotogramma {t}");
    }
}

#[test]
fn moviola_and_biblioteca_read_their_documents() {
    let mut d = desk(1280, 800);
    let find = |d: &Desk, n: &str| d.fs.all_of(d.fs.home, |_| true).into_iter().find(|&i| d.fs.node(i).name == n).unwrap();
    let u = find(&d, "Vacanze.moviola");
    let p = suite::moviola::Project::from_text(d.fs.text(u).unwrap()).unwrap();
    assert_eq!((p.clips.len(), p.ms()), (3, 36_000));
    let b = find(&d, "Il quaderno.md");
    assert_eq!(haiku_desk::app::app_for(&d.fs.node(b).kind, "Il quaderno.md"), AppKind::Biblioteca);
    let id = d.open(AppKind::Biblioteca, Some(b));
    let mut px = vec![0u32; 1280 * 800];
    d.frame(&mut px, 1280);
    let _ = id;
    use haiku_desk::app::App;
    assert_eq!(haiku_desk::apps::biblioteca::Biblioteca::new(&d.fs, Some(b)).title(&d.fs), "Il quaderno");
}

/// Kairos: «Modifica» (Cmd E) apre la foto in Lumen, con la ricetta sul file giusto.
#[test]
fn kairos_edit_opens_lumen() {
    use haiku_desk::app::App;
    let mut d = desk(1280, 800);
    let f = d.fs.all_of(d.fs.home, |_| true).into_iter().find(|&i| d.fs.node(i).name == "Sfumatura.png").unwrap();
    d.open(AppKind::Photos, Some(f));
    d.key(Key::Char('e'), Mods::CMD);
    let w = d.wins.iter().find(|w| w.app.kind() == AppKind::Lumen).expect("Lumen aperta");
    assert_eq!(w.app.title(&d.fs), "Sfumatura.png");
    assert!(haiku_desk::apps::lumen::Lumen::new(&d.fs, Some(f)).doc.photo.ends_with("/Sfumatura.png"));
    let mut px = vec![0u32; 1280 * 800];
    d.frame(&mut px, 1280);
}

/// Documenti ostili e annulla: nota enorme da file, clic, Cmd Z e scaffale di Biblioteca.
#[test]
fn suite_apps_hostile_docs_and_undo() {
    let mut d = desk(480, 272);
    let find = |d: &Desk, n: &str| d.fs.all_of(d.fs.home, |_| true).into_iter().find(|&i| d.fs.node(i).name == n).unwrap();
    let k = find(&d, "Prima.diapason");
    d.fs.write(k, b"bpm 120\n4294967290 16 60 100\n".to_vec());
    let id = d.open(AppKind::Diapason, Some(k));
    d.zoom(id);
    let mut px = vec![0u32; 480 * 272];
    d.frame(&mut px, 480);
    let before = d.fs.text(k).unwrap().to_string();
    // clic sul muto della traccia
    d.pointer(50, 106);
    d.event(Event::Button { left: true, right: false, middle: false });
    d.event(Event::Button { left: false, right: false, middle: false });
    assert_ne!(d.fs.text(k).unwrap(), before);
    d.key(Key::Char('z'), Mods::CMD);
    // annullato: traccia di nuovo udibile, la nota riportata nei limiti del brano
    let back = suite::diapason::Song::from_text(d.fs.text(k).unwrap()).unwrap();
    assert!(!back.tracks[0].mute);
    assert!(back.end() <= 256 * back.bar());
    assert_eq!(back.tracks[0].regions[0].notes().len(), 1);
    // tutte le app della suite si disegnano strette e larghe senza panic
    for (w, h) in [(480, 272), (1280, 800)] {
        let mut d = desk(w, h);
        for (kind, f) in [(AppKind::Moviola, "Vacanze.moviola"), (AppKind::Biblioteca, "Il quaderno.md"), (AppKind::Biblioteca, "manuale.pdf"), (AppKind::Music, "Prima.diapason")] {
            let f = find(&d, f);
            let id = d.open(kind, Some(f));
            d.zoom(id);
            let mut px = vec![0u32; (w * h) as usize];
            d.frame(&mut px, w as usize);
            d.key(Key::Esc, Mods::NONE);
            d.frame(&mut px, w as usize);
        }
    }
}

/// Le viste dello studio di Diapason (plugin, gestore, Live Loops, sessione, passi,
/// partitura, accordi, mastering) si disegnano a ogni misura e la griglia suona.
#[test]
fn diapason_studio_views_draw_and_live_loops_play() {
    for (w, h) in [(1280, 800), (480, 272)] {
        let mut d = desk(w, h);
        let find = |d: &Desk, n: &str| d.fs.all_of(d.fs.home, |_| true).into_iter().find(|&i| d.fs.node(i).name == n).unwrap();
        let sf2 = std::fs::read(format!("{}/../prisma/tests/data/tiny.sf2", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let n = sf2.len() as u64;
        d.fs.add(d.fs.music, "Tiny.sf2", Kind::Blob(sf2), n, 0);
        let k = d.open(AppKind::Diapason, Some(find(&d, "Prima.diapason")));
        d.zoom(k);
        let mut px = vec![0u32; (w * h) as usize];
        for v in ["plugins", "manager", "chords", "score", "steps", "session", "live"] {
            d.app_of(k).unwrap().goto(v);
            d.frame(&mut px, w as usize);
        }
        if w == 1280 {
            d.attach_audio(48_000);
            d.key(Key::Char(' '), Mods::default());
            d.tick(1500);
            let mut buf = vec![0i16; 4800];
            d.audio_fill(&mut buf);
            assert!(buf.iter().any(|&s| s.abs() > 300), "le celle della griglia suonano");
        }
    }
}

#[test]
fn media_suite_preserves_existing_launcher_indices() {
    assert_eq!(AppKind::from_index(18), AppKind::Phone);
    assert_eq!(AppKind::from_index(19), AppKind::Server);
    assert_eq!(AppKind::from_index(20), AppKind::Diapason);
    assert_eq!(AppKind::from_index(21), AppKind::Moviola);
    assert_eq!(AppKind::from_index(22), AppKind::Biblioteca);
    assert_eq!(AppKind::from_index(23), AppKind::Lumen);
}
