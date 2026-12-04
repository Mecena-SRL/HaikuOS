//! Lumen nella scrivania: sviluppo con tastiera e mouse, documento accanto alla foto,
//! copie virtuali, istantanee, esportazione; disegno in tutte le viste, anche a 480×272.
use haiku_desk::app::{App, AppKind};
use haiku_desk::apps::lumen::{Lumen, Mode, Tab};
use haiku_desk::input::{Key, Mods};
use haiku_desk::Desk;
use suite::lumen::{Doc, EXPOSURE, ROTATE, TEMP};

const SHIFT_CMD: Mods = Mods { shift: true, ctrl: false, alt: false, sup: true };

fn lumen(d: &mut Desk, id: u32) -> &mut Lumen {
    let a = d.app_of(id).unwrap();
    unsafe { &mut *(a.as_mut() as *mut dyn App as *mut Lumen) }
}

fn frame(d: &mut Desk) {
    let (w, h) = (d.dw as usize, d.dh as usize);
    let mut px = vec![0u32; w * h];
    d.frame(&mut px, w);
}

fn find(d: &Desk, name: &str) -> usize {
    d.fs.all_of(d.fs.home, |_| true).into_iter().find(|&i| d.fs.node(i).name == name).unwrap()
}

#[test]
fn develop_save_copy_export() {
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    let f = find(&d, "Dolomiti 1.jpg");
    let id = d.open(AppKind::Lumen, Some(f));
    d.zoom(id);
    frame(&mut d);
    // contagocce: clic al centro della foto
    d.key(Key::Char('w'), Mods::NONE);
    frame(&mut d);
    let c = {
        let l = lumen(&mut d, id);
        assert!(l.picking);
        l.live.v[TEMP]
    };
    let fr = d.frame_of(id).unwrap();
    d.click(fr.x + fr.w / 2 - 150, fr.y + fr.h / 3);
    frame(&mut d);
    let l = lumen(&mut d, id);
    assert!(!l.picking);
    assert_ne!((l.live.v[TEMP], l.doc.version().steps.len()), (c, 1), "bilanciamento applicato");
    // ruota, annulla, ripeti
    d.key(Key::Char('r'), Mods::CMD);
    assert_eq!(lumen(&mut d, id).live.v[ROTATE], 3);
    d.key(Key::Char('z'), Mods::CMD);
    assert_eq!(lumen(&mut d, id).live.v[ROTATE], 0);
    d.key(Key::Char('z'), SHIFT_CMD);
    assert_eq!(lumen(&mut d, id).live.v[ROTATE], 3);
    // copia virtuale e istantanea
    d.key(Key::Char('\''), Mods::CMD);
    d.key(Key::Char('n'), Mods::CMD);
    let side = d.fs.lookup(d.fs.node(f).parent, ".Dolomiti 1.jpg.lumen").expect("documento accanto alla foto");
    let doc = Doc::from_text(d.fs.text(side).unwrap()).unwrap();
    assert_eq!((doc.versions.len(), doc.cur, doc.version().snaps.len()), (2, 1, 1));
    assert!(doc.photo.ends_with("/Dolomiti 1.jpg"));
    // copia e incolla su un'altra foto
    d.key(Key::Char('c'), SHIFT_CMD);
    d.key(Key::Right, Mods::NONE);
    let other = lumen(&mut d, id).file.unwrap();
    assert_ne!(other, f);
    d.key(Key::Char('v'), SHIFT_CMD);
    assert_eq!(lumen(&mut d, id).live.v[TEMP], doc.recipe().v[TEMP]);
    assert_eq!(lumen(&mut d, id).live.v[ROTATE], 0, "la geometria non si incolla");
    // esportazione (lato lungo 640)
    {
        let l = lumen(&mut d, id);
        l.live.set(EXPOSURE, 50);
    }
    d.key(Key::Char('e'), Mods::CMD);
    lumen(&mut d, id).export.as_mut().unwrap().1 = 3;
    frame(&mut d);
    d.key(Key::Enter, Mods::NONE);
    let n = d.fs.node(other).name.clone();
    let stem = n.rsplit_once('.').unwrap().0;
    let out = d.fs.lookup(d.fs.node(other).parent, &format!("{stem} (Lumen).jpg")).expect("esportata");
    let info = prisma::probe::probe(d.fs.bytes(out).unwrap()).unwrap();
    let (w, h) = haiku_desk::app::aspect(&d.fs, other);
    assert_eq!(info.w.max(info.h) as i32, w.max(h).min(640));
    // tutte le viste si disegnano
    for (m, t) in [(Mode::Browse, Tab::Adjust), (Mode::Loupe, Tab::Presets), (Mode::Compare, Tab::Crop), (Mode::Loupe, Tab::Adjust)] {
        let l = lumen(&mut d, id);
        (l.mode, l.tab) = (m, t);
        frame(&mut d);
    }
}

#[test]
fn compact_views_draw() {
    let mut d = Desk::new(480, 272, 256);
    d.tick(1000);
    let f = find(&d, "Sfumatura.png");
    let id = d.open(AppKind::Lumen, Some(f));
    d.zoom(id);
    for (m, t, ex) in [(Mode::Loupe, Tab::Adjust, false), (Mode::Compare, Tab::Presets, false), (Mode::Loupe, Tab::Crop, true), (Mode::Browse, Tab::Adjust, false)] {
        let l = lumen(&mut d, id);
        (l.mode, l.tab) = (m, t);
        l.export = ex.then(Default::default);
        frame(&mut d);
        assert!(lumen(&mut d, id).narrow);
    }
    // ricerca senza risultati e vista vuota
    d.key(Key::Char('f'), Mods::CMD);
    d.type_text("zzz");
    frame(&mut d);
    assert_eq!(lumen(&mut d, id).query, "zzz");
    let id2 = d.open(AppKind::Lumen, None);
    frame(&mut d);
    assert_eq!(lumen(&mut d, id2).mode, Mode::Browse);
}
