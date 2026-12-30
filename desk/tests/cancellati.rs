//! Dal Cestino vuoto ai file che le copie automatiche hanno ancora: si cercano, e uno torna dov'era.
use haiku_desk::app::{App, AppKind};
use haiku_desk::apps::files::Files;
use haiku_desk::desk::Desk;
use haiku_desk::input::{Key, Mods};

#[path = "comune/disco_copie.rs"]
mod disco_copie;

fn file(d: &mut Desk, id: u32) -> &mut Files {
    unsafe { &mut *(d.app_of(id).unwrap().as_mut() as *mut dyn App as *mut Files) }
}

#[test]
fn dal_cestino_un_file_torna_dalle_copie() {
    for (w, h) in [(1280, 800), (480, 272)] {
        let mut d = Desk::new(w, h, 256);
        d.tick(1000);
        haiku_desk::custodia::carica(&mut d.fs, Box::new(disco_copie::DiscoCopie::nuovo()));
        d.fs.empty_trash();
        let id = d.open(AppKind::Files, None);
        let cestino = d.fs.trash;
        file(&mut d, id).go(cestino);
        let mut buf = vec![0u32; (w * h) as usize];
        let mut giro = |d: &mut Desk| {
            d.settle();
            (1..6).for_each(|k| _ = d.tick(d.now + k));
            d.frame(&mut buf, w as usize);
        };
        giro(&mut d);
        let (cerca, _) = file(&mut d, id).copie_r();
        assert!(!cerca.is_empty(), "{w}x{h}: nel Cestino vuoto si offre di cercare");
        // L'app disegna nel suo foglio: il punto sullo schermo è quello del foglio più il suo.
        let tocca = |d: &mut Desk, r: haiku_desk::geom::Rect| d.click(r.cx(), r.cy());
        tocca(&mut d, cerca);
        giro(&mut d);
        assert_eq!(file(&mut d, id).title(&haiku_desk::fs::Fs::new()), "File cancellati");
        assert_eq!(file(&mut d, id).copie_r().1.len(), 3, "{w}x{h}: tre in due copie, la lettera una volta sola");
        assert_eq!(file(&mut d, id).status(), Some("3 file cancellati"));
        // Il più recente è il primo; con frecce e Invio torna dov'era prima del Cestino.
        d.key(Key::Down, Mods::NONE);
        d.key(Key::Enter, Mods::NONE);
        giro(&mut d);
        let f = d.fs.resolve(d.fs.docs, "Lettere/Lettera a Marta.txt").expect("tornata");
        assert_eq!(d.fs.node(f).size, 10);
        let (_, tasti) = file(&mut d, id).copie_r();
        assert_eq!(tasti.len(), 2, "{w}x{h}");
        tocca(&mut d, tasti[0]);
        giro(&mut d);
        assert_eq!(file(&mut d, id).copie_r().1.len(), 1);
        // «Annulla» la rimette nel Cestino; tornando al Cestino la ricerca si ferma.
        d.key(Key::Char('z'), Mods { ctrl: true, ..Mods::NONE });
        assert_eq!(d.fs.trash_items().len(), 1);
        file(&mut d, id).go(cestino);
        giro(&mut d);
        assert!(file(&mut d, id).copie_r().1.is_empty());
    }
}
