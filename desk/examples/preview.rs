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
    if want("documenti") {
        let mut d = new(10);
        let docs = d.fs.docs;
        let body = haiku_desk::apps::documents::encode(
            &["Relazione di prova".into(), "Testo normale di prova, con più parole per vedere come va a capo.".into(), "Riga centrata".into(), "Riga in grassetto".into(), "Riga in corsivo".into(), "Sezione".into()],
            &[haiku_office::rich::Fmt::new(1, 0, false, false), haiku_office::rich::Fmt::new(0, 0, false, false), haiku_office::rich::Fmt::new(0, 1, false, false), haiku_office::rich::Fmt::new(0, 0, true, false), haiku_office::rich::Fmt::new(0, 0, false, true), haiku_office::rich::Fmt::new(2, 0, false, false)],
        );
        let f = d.fs.add(docs, "Relazione.hdoc", haiku_desk::fs::Kind::Rich(body), 200, 0);
        d.open(AppKind::Documents, Some(f));
        shot(&mut d, &dir, "desk_documenti");
    }
    if want("browser") {
        let mut d = new(10);
        d.open(AppKind::Browser, None);
        shot(&mut d, &dir, "desk_browser");
    }
    for (n, k) in [("calendario", AppKind::Calendar), ("orologio", AppKind::Clock), ("contatti", AppKind::Contacts), ("posta", AppKind::Mail), ("server", AppKind::Server)] {
        if want(n) {
            let mut d = new(10);
            d.open(k, None);
            shot(&mut d, &dir, &format!("desk_{n}"));
        }
    }
    for (n, pane, acc) in [("server_rete", 3usize, false), ("server_utenti", 8, true), ("server_condivisioni", 1, false)] {
        if want(n) {
            let mut d = new(10);
            let id = d.open(AppKind::Server, None);
            let a = d.app_of(id).unwrap();
            let sv = unsafe { &mut *(a.as_mut() as *mut dyn haiku_desk::app::App as *mut haiku_desk::apps::server::Server) };
            sv.show(pane, acc);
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
        d.app_of(id).unwrap().goto("info");
        shot(&mut d, &dir, "desk_foto_visore");
    }
    // Kairos: una scena per vista. La foto di Portofino è un JPEG vero con EXIF e GPS.
    let kairos = [
        ("libreria", "tutte"),
        ("anni", "anni"),
        ("mesi", "mesi"),
        ("giorni", "giorni"),
        ("ricordi", "ricordi"),
        ("ricordo", "ricordo:0"),
        ("film", "presentazione:0:0:2200"),
        ("presentazione", "presentazione:x:3:400"),
        ("persone", "persone"),
        ("luoghi", "luoghi"),
        ("luogo", "luogo"),
        ("album", "album:Viaggi"),
        ("smart", "smart:Le migliori"),
        ("cerca", "cerca:mare"),
        ("visore", "visore"),
        ("info", "info:/Utenti/utente/Immagini/Portofino.jpg"),
        ("modifica", "modifica"),
        ("eliminati", "eliminati"),
        ("importa", "importa"),
        ("importa-avvio", "importa:avvio"),
        ("esporta", "esporta"),
        ("condivisi", "condivisi"),
        ("notte", "ricordi"),
        ("notte-info", "info:/Utenti/utente/Immagini/Portofino.jpg"),
    ];
    for (n, what) in kairos {
        if !(want("kairos") || want(&format!("kairos-{n}"))) {
            continue;
        }
        let mut d = new(if n.starts_with("notte") { 22 } else { 10 });
        let jpg = include_bytes!("data/portofino.jpg").to_vec();
        let (pics, dl) = (d.fs.pictures, d.fs.downloads);
        d.fs.add(if n.starts_with("importa") { dl } else { pics }, "Portofino.jpg", haiku_desk::fs::Kind::Blob(jpg.clone()), jpg.len() as u64, 1000);
        if n == "importa-avvio" {
            // una cartella grande: l'importazione è ancora a metà
            let dir = d.fs.mkdir(dl, "Vacanze 2026", 1000);
            for i in 0..120 {
                let sc = [haiku_desk::art::Scene::Sunset, haiku_desk::art::Scene::Flowers][i % 2];
                d.fs.add(dir, &format!("IMG_{:04}.jpg", 3100 + i), haiku_desk::fs::Kind::Image { scene: sc, seed: i as u32, w: 4032, h: 3024, cap: 0 }, 2_000_000, 1000);
            }
        }
        let id = d.open(AppKind::Photos, None);
        d.zoom(id);
        d.settle();
        d.app_of(id).unwrap().goto(what);
        d.settle();
        shot(&mut d, &dir, &format!("kairos-{n}"));
    }
    // Musica: una scena per vista, con un MP3 vero (tag e copertina), un WebM VP8+Vorbis
    // e i suoi sottotitoli SRT.
    let musica: [(&str, &str, u32); 24] = [
        ("recenti", "recenti", 10),
        ("album", "album", 10),
        ("album-dettaglio", "suona:Stagioni|album:Stagioni", 10),
        ("brani", "suona:Notturni|brani|sel:Faro", 10),
        ("artisti", "artisti", 10),
        ("generi", "generi", 10),
        ("compositori", "compositori", 10),
        ("video", "video", 10),
        ("playlist", "suona:Notturni|playlist:Sera tranquilla", 10),
        ("smart", "smart:Più ascoltati", 10),
        ("cerca", "cerca:luce", 10),
        ("in-riproduzione", "file:brano.mp3|ora", 10),
        ("prossimi", "tutti|album:Pendolari|prossimi", 10),
        ("testo", "file:clip.webm|video|testo|pos:4200|pausa", 10),
        ("lettore-video", "file:clip.webm|pos:4200|pausa|hud", 10),
        ("lettore-video-ab", "file:clip.webm|ab|pos:7000|pausa|hud", 22),
        ("equalizzatore", "suona:Primavera|album:Primavera|eq", 10),
        ("opzioni", "file:brano.mp3|brani|opzioni", 10),
        ("converti", "brani|converti:brano.mp3", 10),
        ("nuova-smart", "nuova-smart", 10),
        ("mini", "file:brano.mp3|mini", 10),
        ("testo-lrc", "file:brano.mp3|testo|pos:6200|pausa", 10),
        ("notte", "suona:Pendolari|album:Pendolari", 22),
        ("notte-ora", "suona:Primavera|ora", 22),
    ];
    for (n, what, hour) in musica {
        if !(want("musica") || want(&format!("musica-{n}"))) {
            continue;
        }
        let mut d = new(hour);
        let data = |f: &str| std::fs::read(format!("{}/examples/data/musica/{f}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let (mu, mo) = (d.fs.music, d.fs.movies);
        for (dir, f) in [(mu, "brano.mp3"), (mo, "clip.webm")] {
            let b = data(f);
            d.fs.add(dir, f, haiku_desk::fs::Kind::Blob(b.clone()), b.len() as u64, 1000);
        }
        let srt = String::from_utf8(data("clip.srt")).unwrap();
        d.fs.add(mo, "clip.srt", haiku_desk::fs::Kind::Text(srt), 300, 1000);
        // testo sincronizzato del brano (LRC)
        let lrc = "[ti:Lanterne sul porto]\n[00:00.50]Si accendono le lanterne\n[00:02.80]una a una sul porto\n[00:05.10]il mare tiene il tempo\n[00:07.40]delle barche che tornano\n[00:09.70]e la sera si fa piano\n[00:12.00]una luce sola\n";
        d.fs.add(mu, "brano.lrc", haiku_desk::fs::Kind::Text(lrc.into()), lrc.len() as u64, 1000);
        let id = d.open(AppKind::Music, None);
        if n == "mini" && d.w >= 900 {
            d.set_frame(id, haiku_desk::geom::Rect::new(d.w / 2 - 170, 120, 340, 400));
        } else {
            d.zoom(id);
        }
        d.settle();
        d.app_of(id).unwrap().goto(what);
        for k in 0..12 {
            d.tick(1500 + k * 500);
        }
        d.pointer(d.w - 4, d.h / 2);
        shot(&mut d, &dir, &format!("musica-{n}"));
    }
    for (n, k, file) in [("diapason", AppKind::Diapason, "Prima.diapason"), ("moviola", AppKind::Moviola, "Vacanze.moviola")] {
        if want(n) {
            let mut d = new(10);
            let f = d.fs.all_of(d.fs.home, |_| true).into_iter().find(|&i| d.fs.node(i).name == file);
            let id = d.open(k, f);
            d.zoom(id);
            shot(&mut d, &dir, &format!("desk_{n}"));
        }
    }
    // Lumen: alcune foto già sviluppate (documenti accanto alle foto, come li salva l'app).
    let lumen_scenes = ["lumen-libreria", "lumen-regola", "lumen-colore", "lumen-curva", "lumen-confronto", "lumen-preset", "lumen-ritaglio", "lumen-esporta", "lumen-vuota", "lumen-scuro", "lumen-ritocca", "lumen-pennello", "lumen-affiancata", "lumen-obiettivo"];
    for n in lumen_scenes {
        if !want(n) && !want("lumen") {
            continue;
        }
        use haiku_desk::apps::lumen::{Lumen, Mode, Tab};
        use suite::lumen as lm;
        let mut d = new(if n == "lumen-scuro" { 22 } else { 10 });
        let edits = [("Dolomiti 1.jpg", "esposizione 35\ncontrasto 18\nluci -40\nombre 30\nchiarezza 22\nvividezza 28\ntemperatura 8\ncurva 0,0 70,58 190,206 255,255\nvignetta -22\n"), ("Milano di notte 2.jpg", "bianconero 2\ncontrasto 45\nneri -30\nvignetta -45\ngrana 20\n"), ("Spiaggia 4.jpg", "temperatura 12\nsaturazione -12\nluci -25\nombre 18\ncurva 0,10 128,132 255,248\ngrana 18\n"), ("Aurora 8.jpg", "contrasto 20\nvividezza 40\nsaturazione 12\nchiarezza 15\nneri -10\n")];
        let all = d.fs.all_of(d.fs.home, |_| true);
        let find = |d: &haiku_desk::Desk, name: &str| all.iter().copied().find(|&i| d.fs.node(i).name == name);
        for (name, recipe) in edits {
            let Some(id) = find(&d, name) else { continue };
            let mut doc = lm::Doc::new(&d.fs.path(id));
            let r = lm::Recipe::from_text(recipe).unwrap();
            doc.version_mut().commit("Esposizione +0,35", r.clone());
            let mut r2 = r.clone();
            r2.set(lm::VIGNETTE, -30);
            doc.version_mut().commit("Vignettatura −30", r2);
            doc.version_mut().snaps.push(("Prima prova".into(), r));
            let parent = d.fs.node(id).parent;
            let t = doc.to_text();
            d.fs.add(parent, &format!(".{name}.lumen"), haiku_desk::fs::Kind::Blob(t.as_bytes().to_vec()), t.len() as u64, 0);
        }
        let photo = if n == "lumen-libreria" || n == "lumen-vuota" { None } else { find(&d, "Dolomiti 1.jpg") };
        let id = d.open(AppKind::Lumen, photo);
        d.zoom(id);
        {
            let a = d.app_of(id).unwrap();
            let l = unsafe { &mut *(a.as_mut() as *mut dyn haiku_desk::app::App as *mut Lumen) };
            match n {
                "lumen-colore" => {
                    l.folded = [true, true, true, true, false, false, true, true, true, true, true];
                    l.hsl_mode = 1;
                    l.live.hsl[5] = [-20, 35, -15];
                    l.live.hsl[3] = [10, -30, 0];
                    l.live.set(lm::SPLIT + 1, 30);
                    l.live.set(lm::SPLIT + 3, 45);
                }
                "lumen-curva" => {
                    l.folded = [true, true, true, false, true, true, false, false, true, true, true];
                    l.channel = 3;
                    l.live.curves[3] = vec![(0, 12), (90, 80), (180, 196), (255, 240)];
                    l.live.set(lm::SHARPEN, 60);
                    l.live.set(lm::GRAIN, 25);
                }
                "lumen-confronto" => l.mode = Mode::Compare,
                "lumen-preset" => l.tab = Tab::Presets,
                "lumen-ritaglio" => {
                    l.tab = Tab::Crop;
                    l.live.set_aspect(4, 4032, 3024);
                    l.live.set(lm::STRAIGHTEN, 18);
                }
                "lumen-esporta" => l.export = Some((lm::Export::default(), 0)),
                "lumen-vuota" => l.mode = Mode::Loupe,
                "lumen-ritocca" | "lumen-pennello" => {
                    l.tab = Tab::Local;
                    let mut m = lm::Mask::new(0);
                    (m.g, m.adj[0], m.adj[3]) = ([3200, 3600, 2200, 2600], 60, 25);
                    let mut g = lm::Mask::new(1);
                    (g.g, g.adj[0], g.adj[4]) = ([5000, 0, 5000, 4200], -55, -20);
                    let mut b = lm::Mask::new(2);
                    b.brush = (0..14).map(|k| (5600 + k * 220, 7000 + (k % 5) * 120)).collect();
                    (b.size, b.adj[3]) = (500, -80);
                    l.live.masks = vec![m, g, b];
                    l.live.spots = vec![lm::Spot { x: 7200, y: 2500, r: 300, sx: 6400, sy: 2500, clone: false }];
                    l.mask_sel = Some(if n == "lumen-ritocca" { 0 } else { 2 });
                }
                "lumen-affiancata" => {
                    l.mode = Mode::Compare;
                    l.side_by_side = true;
                }
                "lumen-obiettivo" => {
                    l.folded = [true, true, true, true, true, true, true, false, true, true, true];
                    l.live.set(lm::LENS, 35);
                    l.live.set(lm::LENS + 1, 40);
                    l.live.set(lm::NOISE, 30);
                    l.live.set(lm::NOISE_COLOR, 50);
                }
                "lumen-scuro" => l.mode = Mode::Compare,
                _ => {}
            }
        }
        if n == "lumen-libreria" {
            d.pointer(d.w / 2, d.h / 2);
        }
        shot(&mut d, &dir, &format!("desk_{n}"));
    }
    // Diapason: una scena per vista ("diapason-<vista>"), sui modelli di progetto
    for (v, tpl) in [("chooser", ""), ("tracks", "Songwriter"), ("library", "Collezione tastiere"), ("loops", "Hip hop"), ("editor", "Songwriter"), ("drummer", "Songwriter"), ("audio", "Hip hop"), ("smart", "Collezione tastiere"), ("eq", "Voce"), ("fx", "Amp"), ("mixer", "Elettronica"), ("keys", "Collezione tastiere"), ("automation", "Elettronica"), ("master", "Elettronica"), ("export", "Songwriter"), ("newtrack", "Progetto vuoto"), ("plugins", "Amp"), ("manager", "Amp"), ("live", "Elettronica"), ("session", "Songwriter"), ("steps", "Elettronica"), ("score", "Collezione tastiere"), ("chords", "Songwriter"), ("mastering", "Elettronica")] {
        let n = format!("diapason-{v}");
        if want(&n) {
            let mut d = new(10);
            if v == "manager" {
                // strumenti a campioni in Musica: SoundFont, SFZ e un campione
                let m = d.fs.music;
                let sf2 = include_bytes!("../../prisma/tests/data/tiny.sf2").to_vec();
                let wav = include_bytes!("../../prisma/tests/sfz/low.wav").to_vec();
                for (nm, b) in [("Pianoforte GM.sf2", sf2), ("Campana.wav", wav)] {
                    let len = b.len() as u64;
                    d.fs.add(m, nm, haiku_desk::fs::Kind::Blob(b), len, 0);
                }
            }
            let f = suite::diapason::TEMPLATES.iter().find(|t| t.name == tpl).map(|t| {
                let mut song = (t.make)();
                match v {
                    "session" | "chords" => {
                        suite::diapason::studio::add_session(&mut song, 0);
                        song.chords = suite::diapason::studio::parse_chords(&song, "1:Sol 3:Re 5:Mim 7:Do 9:Sol 11:Re 13:Do 15:Re 17:Mim 19:Do 21:Lam 23:Re 25:Sol 27:Re 29:Do 31:Re").unwrap_or_default();
                    }
                    "steps" => {
                        let t = song.add_track(suite::diapason::Kind::Drummer, None);
                        let bar = song.bar();
                        song.tracks[t].name = "Sequencer a passi".into();
                        song.tracks[t].regions.push(suite::diapason::Region::new(0, 8 * bar, "Passi", suite::diapason::Body::Steps(suite::diapason::Steps::drums())));
                    }
                    _ => {}
                }
                let b = song.to_text().into_bytes();
                let len = b.len() as u64;
                d.fs.add(d.fs.music, &format!("{tpl}.diapason"), haiku_desk::fs::Kind::Blob(b), len, 0)
            });
            let id = d.open(AppKind::Diapason, f);
            d.zoom(id);
            d.app_of(id).unwrap().goto(v);
            shot(&mut d, &dir, &format!("diapason_{v}"));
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
    if want("moviola") || only.as_deref().is_some_and(|o| o.starts_with("moviola-")) {
        moviola(w, h, &dir, &want);
    }
    if want("night") {
        let mut d = new(22);
        d.open(AppKind::Terminal, None);
        d.right(d.w / 2 + 200, d.h / 2 + 100);
        shot(&mut d, &dir, "desk_notte");
    }
}

/// Moviola: progetti, montaggio, trailer, titoli, regolazioni, esportazione.
fn moviola(w: i32, h: i32, dir: &str, want: &dyn Fn(&str) -> bool) {
    use haiku_desk::apps::moviola::{Moviola, Sel, Sheet, Tab, Tool, TrailerTab, View};
    use suite::moviola::trailer;
    let scale = if w >= 2560 { 512 } else { 256 };
    let open = |file: &str| {
        let mut d = Desk::new(w, h, scale);
        d.set_time(Time { year: 2026, month: 12, day: 1, hour: 10, min: 30, sec: 0 });
        d.tick(1000);
        let f = d.fs.all_of(d.fs.home, |_| true).into_iter().find(|&i| d.fs.node(i).name == file);
        let id = d.open(AppKind::Moviola, f);
        d.zoom(id);
        (d, id)
    };
    fn mv(d: &mut Desk, id: u32) -> &mut Moviola {
        let a = d.app_of(id).unwrap();
        unsafe { &mut *(a.as_mut() as *mut dyn haiku_desk::app::App as *mut Moviola) }
    }
    // Arricchisce Vacanze: foto con Ken Burns, titolo, PiP, effetti sonori, musica.
    let rich = |d: &mut Desk, id: u32| {
        let photo = d.fs.node(d.fs.all_of(d.fs.pictures, |k| matches!(k, haiku_desk::fs::Kind::Image { .. }))[2]).name.clone();
        let m = mv(d, id);
        let p = &mut m.doc;
        let i = p.push(suite::moviola::Clip::new(&photo, 0, 6000));
        p.clips[i].set("kb", "0,0,1000,1000,150,120,700,700").unwrap();
        p.clips[1].set("tr", "dissolve").unwrap();
        p.clips[2].set("tr", "slide").unwrap();
        p.clips[i].set("tr", "cube").unwrap();
        p.clips[2].set("filter", "vivid").unwrap();
        p.title(1500, 4000, 0, "Vacanze d'estate", "Liguria 2026");
        p.title(24000, 3500, 5, "Tramonto", "");
        p.connect(31000, "gen:bokeh", 0, 4000, 1);
        p.sound(13500, "sfx:whoosh", 0, 900, 0);
        p.sound(26000, "sfx:ding", 0, 1200, 0);
        p.set("music", "music:sereno").unwrap();
        m.head = 2600;
        m.sel = Sel::Clip(1);
    };
    if want("moviola-progetti") || want("moviola") {
        let (mut d, id) = open("");
        mv(&mut d, id).view = View::Projects;
        shot(&mut d, dir, "moviola_progetti");
        mv(&mut d, id).sheet = Sheet::New;
        shot(&mut d, dir, "moviola_nuovo");
        mv(&mut d, id).sheet = Sheet::Templates(4);
        shot(&mut d, dir, "moviola_modelli");
    }
    if want("moviola-editor") || want("moviola") {
        let (mut d, id) = open("Vacanze.moviola");
        rich(&mut d, id);
        shot(&mut d, dir, "moviola_montaggio");
        mv(&mut d, id).browse = true;
        shot(&mut d, dir, "moviola_browser");
        mv(&mut d, id).browse = false;
        let m = mv(&mut d, id);
        m.tool = Tool::Color;
        m.tab = Tab::Transitions;
        shot(&mut d, dir, "moviola_colore");
        let m = mv(&mut d, id);
        m.tool = Tool::Filter;
        m.tab = Tab::Audio;
        shot(&mut d, dir, "moviola_filtri");
        let m = mv(&mut d, id);
        m.tool = Tool::Info;
        m.tab = Tab::Titles;
        m.sel = Sel::Title(0);
        shot(&mut d, dir, "moviola_titoli");
        let m = mv(&mut d, id);
        m.tool = Tool::Info;
        m.sel = Sel::Over(0);
        m.head = 32000;
        m.tab = Tab::Backgrounds;
        shot(&mut d, dir, "moviola_collegati");
        let m = mv(&mut d, id);
        m.sel = Sel::Clip(2);
        m.tool = Tool::Speed;
        shot(&mut d, dir, "moviola_velocita");
        mv(&mut d, id).sheet = Sheet::Export(1, false, true, 1);
        shot(&mut d, dir, "moviola_esporta");
    }
    if want("moviola-pro") || want("moviola") {
        use haiku_desk::apps::moviola::{Page, PTool};
        use suite::moviola::{grade, pro as mp};
        let (mut d, id) = open("Vacanze.moviola");
        rich(&mut d, id);
        let m = mv(&mut d, id);
        m.pro = true;
        let p = &mut m.doc;
        // libreria: raccoglitori, parole chiave, preferiti
        p.bins = vec!["Girato".into(), "Musiche".into()];
        for (src, bin, kw, fav) in [("Onde.mp4", "Girato", "mare,estate", 1), ("Tramonto sul mare.mp4", "Girato", "mare,sera", 1), ("Aurora boreale.mp4", "", "notte", -1)] {
            let a = p.asset_mut(src);
            a.bin = bin.into();
            a.kw = kw.split(',').map(String::from).collect();
            a.fav = fav;
            a.inp = 2000;
            a.out = 8000;
        }
        // segni colorati e chiavi
        p.marker(4200, 0, "Inizio musica");
        p.marker(13000, 3, "Taglio da rivedere");
        p.marker(27000, 5, "Titolo finale");
        mp::set_key(&mut p.clips[1].keys, mp::Keyf { p: 3, t: 0, v: 100, curve: 1 });
        mp::set_key(&mut p.clips[1].keys, mp::Keyf { p: 3, t: 4000, v: 125, curve: 1 });
        mp::set_key(&mut p.clips[1].keys, mp::Keyf { p: 0, t: 0, v: 100, curve: 0 });
        p.clips[2].ramp = 200;
        p.clips[2].ain = 600;
        // correzione colore: due nodi, il secondo con un LUT
        let mut n = grade::Node::default();
        n.set("lift", "-6,0,4,0").unwrap();
        n.set("gain", "8,2,-6,4").unwrap();
        n.set("sat", "15").unwrap();
        n.set("curve", "0/0,64/52,192/210,255/255").unwrap();
        p.clips[1].grade = vec![n, grade::Node { lut: "builtin:teal-orange".into(), ..Default::default() }];
        p.mixer.set("dialog", "gain", "-20").unwrap();
        p.mixer.set("music", "gain", "-60").unwrap();
        p.mixer.set("music", "comp", "40").unwrap();
        p.mixer.set("effects", "pan", "-30").unwrap();
        p.mixer.set("master", "lufs", "-14").unwrap();
        m.ps.src = Some("Tramonto sul mare.mp4".into());
        m.ps.src_len = 9000;
        m.ps.src_head = 3400;
        (m.ps.src_in, m.ps.src_out) = (Some(2000), Some(6500));
        m.ps.rec_in = Some(9000);
        m.ps.pool = Some("Onde.mp4".into());
        m.ps.page = Page::Media;
        shot(&mut d, dir, "moviola_pro_media");
        let m = mv(&mut d, id);
        m.ps.page = Page::Edit;
        m.head = 5200;
        shot(&mut d, dir, "moviola_pro_montaggio");
        let m = mv(&mut d, id);
        m.ps.tracks = true;
        m.ps.tool = PTool::Trim;
        shot(&mut d, dir, "moviola_pro_tracce");
        // multicamera: tre angoli in sincrono, il visore sorgente mostra la griglia
        let m = mv(&mut d, id);
        let (tracks, src) = (m.ps.tracks, m.ps.src.take());
        let mut p = m.doc.clone();
        p.clips.truncate(0);
        (p.titles, p.overs, p.sounds, p.markers) = (vec![], vec![], vec![], vec![]);
        p.multicam("Concerto", vec!["Onde.mp4".into(), "Tramonto sul mare.mp4".into(), "Aurora boreale.mp4".into(), "Città che dorme.mp4".into()], 12000).unwrap();
        p.switch(4000, 1).unwrap();
        p.switch(8000, 2).unwrap();
        let keep = core::mem::replace(&mut m.doc, p);
        m.ps.tracks = false;
        m.head = 9000;
        m.sel = Sel::Clip(2);
        shot(&mut d, dir, "moviola_pro_multicamera");
        let m = mv(&mut d, id);
        (m.doc, m.ps.tracks, m.ps.src) = (keep, tracks, src);
        let m = mv(&mut d, id);
        m.ps.page = Page::Color;
        m.head = 3000;
        shot(&mut d, dir, "moviola_pro_colore");
        let m = mv(&mut d, id);
        m.ps.ctab = 1;
        m.ps.scope = 1;
        shot(&mut d, dir, "moviola_pro_curve");
        let m = mv(&mut d, id);
        m.ps.ctab = 2;
        m.ps.scope = 2;
        m.doc.clips[1].grade[0].set("qual", "30,30,20,20,90,30,10,-20,0").ok();
        m.ps.matte = true;
        shot(&mut d, dir, "moviola_pro_qualificatore");
        let m = mv(&mut d, id);
        m.ps.page = Page::Audio;
        m.head = 14000;
        shot(&mut d, dir, "moviola_pro_audio");
        let m = mv(&mut d, id);
        m.ps.page = Page::Deliver;
        m.ps.preset = 1;
        // coda: un lavoro finito, uno a metà, uno in attesa
        use haiku_desk::apps::moviola::Job;
        use suite::moviola::export;
        for (name, k, state, frac) in [("Onde.proxy.mkv", 4, 2u8, 100u32), ("Vacanze.mkv", 1, 1, 42), ("Vacanze.wav", 6, 0, 0)] {
            let pr = &export::PRESETS[k];
            let mut ex = export::Exporter::new(&m.doc, pr.options());
            ex.done = ex.total * frac / 100;
            let label = if k == 4 { String::from("Proxy 480×270") } else { pr.label.into() };
            m.ps.queue.push(Job { name: name.into(), label, doc: m.doc.clone(), ex: Some(Box::new(ex)), state, msg: if state == 2 { "fatto · 1.2 MB".into() } else { String::new() }, proxy: k == 4 });
        }
        shot(&mut d, dir, "moviola_pro_esporta");
    }
    if want("moviola-trailer") || want("moviola") {
        let (mut d, id) = open("");
        let m = mv(&mut d, id);
        m.doc = trailer::build("Il grande viaggio", 0, vec!["Il grande viaggio".into(), "Studio Haiku".into(), "Estate 2027".into(), "Marta".into(), "Ivan".into()]);
        m.view = View::Editor;
        m.ttab = TrailerTab::Outline;
        shot(&mut d, dir, "moviola_trailer_schema");
        let m = mv(&mut d, id);
        m.ttab = TrailerTab::Storyboard;
        m.head = 5200;
        shot(&mut d, dir, "moviola_trailer_storyboard");
        mv(&mut d, id).ttab = TrailerTab::Shots;
        shot(&mut d, dir, "moviola_trailer_inquadrature");
    }
}

/// Biblioteca: una scena per vista (`biblioteca-<vista>`), con libri già iniziati.
fn biblioteca(new: &dyn Fn(u32) -> Desk, want: &dyn Fn(&str) -> bool, dir: &str) {
    const PIN: &str = "biblioteca:Le avventure di Pinocchio.epub";
    const CAN: &str = "biblioteca:Cantico delle creature.pdf";
    const MAN: &str = "biblioteca:manuali/haikuos.md";
    const NEB: &str = "leggi:Fumetti/Gatto Nebbia/Capitolo 1.cbz";
    let scenes: [(&str, u32, &[&str]); 44] = [
        ("home", 10, &["home"]),
        ("home-notte", 22, &["home"]),
        ("libreria", 10, &["sezione:1"]),
        ("elenco", 10, &["sezione:6", "elenco"]),
        ("manuali", 10, &["sezione:5"]),
        ("documenti", 10, &["sezione:2"]),
        ("riviste", 10, &["sezione:4"]),
        ("filtro", 10, &["sezione:6", "filtro:1", "ordine:1"]),
        ("info", 10, &["sezione:6", "info:biblioteca:Le avventure di Pinocchio.epub", "info_t"]),
        ("vuota", 10, &["raccolta:Viaggi", "sezione:10"]),
        ("lettura", 10, &["leggi:biblioteca:Le avventure di Pinocchio.epub", "pos:900", "evidenzia:un pezzo di legno da caminetto|0|Il legno parla!", "evidenzia:Figuratevi come rimase|3|", "segno"]),
        ("indice", 10, &["leggi:biblioteca:Le avventure di Pinocchio.epub", "pos:3000", "indice:0"]),
        ("note", 10, &["leggi:biblioteca:Le avventure di Pinocchio.epub", "pos:3000", "evidenzia:Questo legno è capitato a tempo|1|Inizia tutto qui", "evidenzia:Non mi picchiar tanto forte|0|", "segno", "indice:2"]),
        ("aspetto", 10, &["leggi:biblioteca:Le avventure di Pinocchio.epub", "pos:900", "tema:2", "aspetto"]),
        ("cerca", 10, &["leggi:biblioteca:Le avventure di Pinocchio.epub", "pos:900", "cerca:legno"]),
        ("evidenzia", 10, &["leggi:biblioteca:Le avventure di Pinocchio.epub", "pos:900", "seleziona:si rallegrò tutto"]),
        ("nota", 10, &["leggi:biblioteca:Le avventure di Pinocchio.epub", "pos:900", "evidenzia:si rallegrò tutto|2|", "nota:0"]),
        ("notte", 10, &["leggi:biblioteca:Le avventure di Pinocchio.epub", "pos:5200", "tema:6", "giustifica"]),
        ("giustificato", 10, &["leggi:biblioteca:Le avventure di Pinocchio.epub", "pos:2200", "tema:2", "giustifica"]),
        ("dizionario", 10, &["leggi:biblioteca:Le avventure di Pinocchio.epub", "pos:900", "dizionario:vecchio"]),
        ("voce", 10, &["leggi:biblioteca:Le avventure di Pinocchio.epub", "pos:900", "voce"]),
        ("piede", 10, &["leggi:biblioteca:manuali/biblioteca.md", "piede:richiamo di nota|nota"]),
        ("pdf", 10, &["leggi:biblioteca:Cantico delle creature.pdf"]),
        ("manuale", 10, &["leggi:biblioteca:manuali/haikuos.md", "pos:1500", "tema:0"]),
        ("fumetti", 10, &["serie_categoria:Gatto Nebbia|Manga", "serie_categoria:Su per la torre|Webtoon", "fumetti:0"]),
        ("fumetti-categoria", 10, &["serie_categoria:Gatto Nebbia|Manga", "categoria:Manga", "fumetti:0"]),
        ("fumetti-serie", 10, &["serie_categoria:Gatto Nebbia|Manga", "serie:Gatto Nebbia"]),
        ("fumetti-novita", 10, &["registrate", "esplora:mangadex", "manga:0", "segui", "fumetti:1"]),
        ("fumetti-cronologia", 10, &["fumetti:2"]),
        ("fumetti-esplora", 10, &["esplora"]),
        ("fumetti-esplora-tutte", 22, &["lingua:", "esplora"]),
        ("fumetti-sorgenti", 10, &["esplora:impostazioni", "aperta:mangadex"]),
        ("fumetti-sorgenti-komga", 10, &["esplora:impostazioni", "aperta:komga"]),
        ("fumetti-mangadex", 10, &["registrate", "esplora:mangadex"]),
        ("fumetti-mangadex-manga", 10, &["registrate", "esplora:mangadex", "manga:0", "scarica:0"]),
        ("fumetti-prova", 10, &["esplora:prova"]),
        ("fumetti-download", 10, &["registrate", "esplora:mangadex", "manga:0", "scarica:0", "scarica:1", "fumetti:4"]),
        ("manga", 10, &[NEB, "cpagina:0"]),
        ("manga-doppia", 10, &[NEB, "cpagina:1"]),
        ("manga-impostazioni", 10, &[NEB, "cpagina:3", "cimpostazioni"]),
        ("fumetto-pixel", 10, &["leggi:Fumetti/Pixel e il faro.cbz", "cpagina:3"]),
        ("webtoon", 10, &["leggi:Fumetti/Su per la torre", "cpagina:1"]),
        ("rivista", 10, &["leggi:Riviste/Haiku Magazine 1.pdf", "cpagina:1"]),
        ("rivista-notte", 22, &["sezione:4"]),
    ];
    let prepare = |d: &mut Desk, id: u32| {
        // libri già iniziati per «Continua a leggere»
        let q = d.fs.all_of(d.fs.home, |_| true).into_iter().find(|&i| d.fs.node(i).name == "Il quaderno.md").map(|i| d.fs.path(i)).unwrap();
        let a = d.app_of(id).unwrap();
        for (p, pos) in [(CAN, 300), (MAN, 2500), (q.as_str(), 1800), (PIN, 4200)] {
            a.goto(&format!("leggi:{p}"));
            a.goto(&format!("pos:{pos}"));
        }
        // un capitolo a metà e uno finito: badge, Cronologia e «Continua a leggere»
        a.goto("leggi:Fumetti/Gatto Nebbia/Capitolo 1.cbz");
        a.goto("pos:3");
        a.goto("leggi:Fumetti/Pixel e il faro.cbz");
        a.goto("pos:2");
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
