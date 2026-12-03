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
    let a = m.find("```\nmoviola 2").unwrap() + 4;
    let b = a + m[a..].find("```").unwrap();
    let p = Project::from_text(&m[a..b]).unwrap();
    assert_eq!((p.clips.len(), p.titles.len(), p.overs.len(), p.sounds.len()), (2, 1, 1, 1));
    assert!(p.clips[1].is_photo() && p.music == "music:sereno");
    assert_eq!(Project::from_text(&p.to_text()).unwrap(), p);
}
