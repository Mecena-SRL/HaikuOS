//! Moviola sulla scrivania: apertura, disegno stretto e largo, dividi/annulla da tastiera,
//! esportazione vera (HKV in MKV con FLAC) che finisce in Filmati e si rilegge con prisma.
use haiku_desk::app::AppKind;
use haiku_desk::fs::Kind;
use haiku_desk::input::{Key, Mods};
use haiku_desk::Desk;
use suite::moviola::Project;

fn desk(w: i32, h: i32) -> Desk {
    let mut d = Desk::new(w, h, 256);
    d.tick(1000);
    d
}

fn draw(d: &mut Desk) {
    let (w, h) = (d.dw as usize, d.dh as usize);
    let mut px = vec![0u32; w * h];
    d.frame(&mut px, w);
}

fn find(d: &Desk, n: &str) -> usize {
    d.fs.all_of(d.fs.home, |_| true).into_iter().find(|&i| d.fs.node(i).name == n).unwrap()
}

/// Un progetto breve (1,2 s) per esportare in fretta anche senza ottimizzazioni.
const BREVE: &str = "moviola 2\nname\tBreve\nclip\tgen:countdown\t0\t800\nclip\tgen:sky\t0\t400\ttr=dissolve\ttrms=200\ntitle\t1\t0\t600\tcenter\ttext=Ciao\nsound\t1\t0\tsfx:ding\t0\t500\tkind=sfx\nmusic\tmusic:sereno\t60\n";

#[test]
fn moviola_draws_everywhere() {
    for (w, h) in [(480, 272), (1280, 800)] {
        let mut d = desk(w, h);
        // griglia dei progetti, foglio «Nuovo», scelta del modello
        let id = d.open(AppKind::Moviola, None);
        d.zoom(id);
        draw(&mut d);
        d.key(Key::Char('n'), Mods::CMD);
        draw(&mut d);
        d.key(Key::Esc, Mods::NONE);
        // montaggio di Vacanze (formato vecchio), riproduzione e scorrimento
        let f = find(&d, "Vacanze.moviola");
        let id = d.open(AppKind::Moviola, Some(f));
        d.zoom(id);
        draw(&mut d);
        d.key(Key::Char(' '), Mods::NONE);
        d.tick(1500);
        d.tick(2500);
        draw(&mut d);
        d.key(Key::Char(' '), Mods::NONE);
        d.key(Key::Char('e'), Mods::CMD);
        draw(&mut d);
        d.key(Key::Esc, Mods::NONE);
        draw(&mut d);
    }
}

#[test]
fn moviola_split_undo_and_export() {
    let mut d = desk(1280, 800);
    let movies = d.fs.movies;
    let f = d.fs.add(movies, "Breve.moviola", Kind::Blob(BREVE.as_bytes().to_vec()), BREVE.len() as u64, 0);
    let id = d.open(AppKind::Moviola, Some(f));
    d.zoom(id);
    draw(&mut d);
    let doc = |d: &Desk| Project::from_text(d.fs.text(f).unwrap()).unwrap();
    assert_eq!(doc(&d).clips.len(), 2);
    // testina avanti di 10 fotogrammi (400 ms), poi Cmd B divide la prima clip
    for _ in 0..10 {
        d.key(Key::Right, Mods::NONE);
    }
    d.key(Key::Char('b'), Mods::CMD);
    let p = doc(&d);
    assert_eq!(p.clips.len(), 3, "{}", d.fs.text(f).unwrap());
    assert_eq!((p.clips[0].to, p.clips[1].from), (400, 400));
    assert_eq!(p.titles.len(), 1, "il titolo resta attaccato");
    d.key(Key::Char('z'), Mods::CMD);
    assert_eq!(doc(&d).clips.len(), 2, "annullato");
    d.key(Key::Char('z'), Mods { shift: true, ..Mods::CMD });
    assert_eq!(doc(&d).clips.len(), 3, "ripetuto");
    d.key(Key::Char('z'), Mods::CMD);
    // esporta: Cmd E, Invio, poi i tick fanno il lavoro
    let before = d.fs.all_of(movies, |_| true).len();
    d.key(Key::Char('e'), Mods::CMD);
    d.key(Key::Enter, Mods::NONE);
    let mut t = 2000;
    for _ in 0..200 {
        t += 40;
        d.tick(t);
        if d.fs.all_of(movies, |_| true).len() > before {
            break;
        }
    }
    draw(&mut d);
    let out = d.fs.all_of(movies, |_| true).into_iter().find(|&i| d.fs.node(i).name.ends_with(".mkv")).expect("filmato esportato");
    assert_eq!(d.fs.node(out).name, "Breve.mkv");
    let Kind::Blob(b) = &d.fs.node(out).kind else { panic!("blob") };
    let info = prisma::probe::probe(b).expect("si rilegge");
    assert!((1100..=1300).contains(&info.ms), "durata {}", info.ms);
    let mut m = prisma::video::Movie::open(b).expect("video HKV");
    let fr = m.frame(600).expect("fotogramma");
    assert_eq!((fr.w, fr.h), (640, 360));
    let pcm = suite::moviola::render::track_audio(b).expect("audio FLAC nel MKV");
    assert!(pcm.data.iter().any(|&s| s.unsigned_abs() > 500), "si sente qualcosa");
    d.key(Key::Esc, Mods::NONE);
}

/// L'esempio del manuale è un progetto valido, e torna uguale dopo un giro.
#[test]
fn manual_example_parses() {
    let m = include_str!("../../docs/manuali/moviola.md");
    let a = m.find("```\nmoviola 3").unwrap() + 4;
    let b = a + m[a..].find("```").unwrap();
    let p = Project::from_text(&m[a..b]).unwrap();
    assert_eq!((p.clips.len(), p.titles.len(), p.overs.len(), p.sounds.len()), (2, 1, 1, 1));
    assert!(p.clips[1].is_photo() && p.music == "music:sereno");
    assert_eq!(Project::from_text(&p.to_text()).unwrap(), p);
}

/// Pro: le cinque pagine si disegnano larghe e strette; entrata e uscita sulla linea del
/// tempo con Maiusc Canc (taglio che chiude il buco); dal visore sorgente F10 sovrascrive;
/// L e K muovono e fermano la sorgente; M mette un marcatore. Tutto finisce nel file.
#[test]
fn moviola_pro_pages_and_edits() {
    for (w, h) in [(480, 272), (1280, 800)] {
        let mut d = desk(w, h);
        let f = find(&d, "Vacanze.moviola");
        let id = d.open(AppKind::Moviola, Some(f));
        d.zoom(id);
        d.app_of(id).unwrap().goto("pro");
        for pg in ["media", "montaggio", "colore", "audio", "esporta", "montaggio"] {
            d.app_of(id).unwrap().goto(&format!("pagina:{pg}"));
            draw(&mut d);
        }
        d.app_of(id).unwrap().goto("tracce");
        draw(&mut d);
    }
    let mut d = desk(1280, 800);
    let movies = d.fs.movies;
    let f = d.fs.add(movies, "Breve.moviola", Kind::Blob(BREVE.as_bytes().to_vec()), BREVE.len() as u64, 0);
    let id = d.open(AppKind::Moviola, Some(f));
    d.zoom(id);
    d.app_of(id).unwrap().goto("pro");
    draw(&mut d);
    let doc = |d: &Desk| Project::from_text(d.fs.text(f).unwrap()).unwrap();
    assert_eq!(doc(&d).ms(), 1200);
    // I a 200 ms, O a 600 ms, Maiusc Canc: via 400 ms e il buco si chiude
    let step = |d: &mut Desk, n: usize| (0..n).for_each(|_| d.key(Key::Right, Mods::NONE));
    step(&mut d, 5);
    d.key(Key::Char('i'), Mods::NONE);
    step(&mut d, 10);
    d.key(Key::Char('o'), Mods::NONE);
    d.key(Key::Delete, Mods { shift: true, ..Mods::NONE });
    assert_eq!(doc(&d).ms(), 800);
    // sorgente: entrata a 400, uscita a 800 (un fotogramma = 40 ms), F10 sovrascrive all'inizio
    d.key(Key::Home, Mods::NONE);
    d.app_of(id).unwrap().goto("sorgente:gen:sky");
    step(&mut d, 10);
    d.key(Key::Char('i'), Mods::NONE);
    step(&mut d, 10);
    d.key(Key::Char('o'), Mods::NONE);
    d.key(Key::F(10), Mods::NONE);
    let p = doc(&d);
    assert_eq!((p.clips[0].src.as_str(), p.clips[0].from, p.clips[0].to), ("gen:sky", 400, 800), "{}", d.fs.text(f).unwrap());
    assert_eq!(p.asset("gen:sky").map(|a| (a.inp, a.out)), Some((400, 800)), "i segni restano nel catalogo");
    // L avanza la sorgente, K ferma; M mette un marcatore alla testina
    d.app_of(id).unwrap().goto("sorgente:gen:sky");
    d.key(Key::Char('l'), Mods::NONE);
    d.tick(3000);
    d.tick(3400);
    d.key(Key::Char('k'), Mods::NONE);
    draw(&mut d);
    d.key(Key::Char('m'), Mods::NONE);
    assert_eq!(doc(&d).markers.len(), 1);
    // coda d'esportazione: solo audio WAV, poi sequenza PNG in una cartella
    let mut t = 4000;
    for (preset, name) in [("wav", "Breve.wav"), ("png", "Breve PNG")] {
        if preset == "png" {
            // solo l'intervallo tra entrata e uscita: due fotogrammi
            d.key(Key::Char('q'), Mods::NONE);
            d.key(Key::Home, Mods::NONE);
            d.key(Key::Char('i'), Mods::NONE);
            step(&mut d, 2);
            d.key(Key::Char('o'), Mods::NONE);
            d.app_of(id).unwrap().goto("intervallo");
        }
        d.app_of(id).unwrap().goto(&format!("preset:{preset}"));
        d.key(Key::Char('e'), Mods { shift: true, ..Mods::CMD });
        for _ in 0..400 {
            t += 40;
            d.tick(t);
            if d.fs.lookup(movies, name).is_some() {
                break;
            }
        }
        draw(&mut d);
        let out = d.fs.lookup(movies, name).unwrap_or_else(|| panic!("{name} esportato"));
        match &d.fs.node(out).kind {
            Kind::Blob(b) => {
                let pcm = prisma::audio::decode(b).expect("WAV");
                assert_eq!(pcm.data.len() / 2, 48 * 800, "800 ms a 48 kHz");
            }
            Kind::Folder => {
                let frames = d.fs.children(out);
                assert_eq!(frames.len(), 2, "80 ms a 25 fps");
                let Kind::Blob(b) = &d.fs.node(frames[0]).kind else { panic!("png") };
                assert!(prisma::image::sniff(b).is_some());
            }
            k => panic!("{k:?}"),
        }
    }
    // e la modalità Semplice rilegge lo stesso progetto
    d.app_of(id).unwrap().goto("semplice");
    draw(&mut d);
}
