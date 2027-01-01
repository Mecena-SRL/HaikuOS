//! La tastiera sullo schermo: con le sole dita si entra, si scrive e si danno le password.
use haiku_desk::app::AppKind;
use haiku_desk::fs::Kind;
use haiku_desk::input::{Dito, Event, Key, Mods};
use haiku_desk::keyboard::{Action, Layer};
use haiku_desk::{Desk, Overlay};

fn desk(w: i32, h: i32) -> Desk {
    let mut d = Desk::new(w, h, 256);
    d.tick(1000);
    d
}

fn vetro(d: &Desk, x: i32, y: i32) -> (u16, u16) {
    let f = |v: i32, n: i32| ((v * 65535 + n / 2) / (n - 1)).min(65535) as u16;
    (f(x, d.w), f(y, d.h))
}

fn colpo(d: &mut Desk, x: i32, y: i32) {
    let (a, b) = vetro(d, x, y);
    d.dito(Dito::Giu(1, a, b));
    d.tick(d.now + 40);
    d.dito(Dito::Su(1));
    d.tick(d.now + 600);
}

fn batti(d: &mut Desk, a: Action) {
    let r = d.tasto_schermo(a).unwrap_or_else(|| panic!("manca {a:?}"));
    colpo(d, r.cx(), r.cy());
}

fn scrivi(d: &mut Desk, s: &str) {
    for c in s.chars() {
        if c.is_uppercase() {
            batti(d, Action::Shift);
        }
        batti(d, Action::Char(c.to_lowercase().next().unwrap()));
    }
}

fn testo(d: &Desk, f: haiku_desk::fs::Id) -> String {
    match &d.fs.node(f).kind {
        Kind::Text(t) => t.clone(),
        _ => panic!(),
    }
}

#[test]
fn si_entra_con_le_sole_dita() {
    for (w, h) in [(1280, 800), (480, 800), (1024, 600)] {
        let mut d = desk(w, h);
        assert!(d.set_password_with(Some("Ab=1"), 1));
        d.lock();
        d.settle();
        assert!(d.tasto_schermo(Action::Enter).is_none(), "prima di toccare non c'è");
        let c = d.campo_password().unwrap();
        colpo(&mut d, c.x + 40, c.cy());
        let su = d.campo_password().unwrap();
        assert!(su.b() < d.tasto_schermo(Action::Char('q')).unwrap().y, "{w}x{h}: la capsula resta sopra i tasti");
        scrivi(&mut d, "Ab");
        batti(&mut d, Action::Layer(Layer::Symbols));
        batti(&mut d, Action::Layer(Layer::More));
        batti(&mut d, Action::Char('='));
        batti(&mut d, Action::Layer(Layer::Symbols));
        batti(&mut d, Action::Char('1'));
        batti(&mut d, Action::Enter);
        d.settle();
        assert_eq!(d.overlay, Overlay::None, "{w}x{h}: entrato");
        d.tick(d.now + 100);
        assert!(d.tasto_schermo(Action::Enter).is_none(), "dentro non serve più");
    }
}

#[test]
fn si_scrive_in_un_documento() {
    let mut d = desk(1280, 800);
    let f = d.fs.add(d.fs.docs, "Nota.txt", Kind::Text(String::new()), 0, 0);
    let id = d.open(AppKind::Editor, Some(f));
    d.settle();
    let prima = d.frame_of(id).unwrap();
    colpo(&mut d, prima.cx(), prima.y + prima.h / 2);
    let r = d.frame_of(id).unwrap();
    assert!(r.b() <= d.tasto_schermo(Action::Char('1')).unwrap().y && r.y >= 0 && r.h > 200, "il foglio sta sopra i tasti: {r:?}");
    scrivi(&mut d, "ciao");
    // Due dita quasi insieme: contano tutte e due, nell'ordine.
    for (k, c) in [(1, 'a'), (2, 'l')] {
        let t = d.tasto_schermo(Action::Char(c)).unwrap();
        let (x, y) = vetro(&d, t.cx(), t.cy());
        d.dito(Dito::Giu(k, x, y));
    }
    d.dito(Dito::Su(1));
    d.dito(Dito::Su(2));
    batti(&mut d, Action::Space);
    batti(&mut d, Action::Char('x'));
    batti(&mut d, Action::Del);
    d.tick(d.now + 3000);
    assert_eq!(testo(&d, f).trim_end(), "ciaoal");
    // Canc tenuto ripete.
    let t = d.tasto_schermo(Action::Del).unwrap();
    let (x, y) = vetro(&d, t.cx(), t.cy());
    d.dito(Dito::Giu(1, x, y));
    for _ in 0..40 {
        d.tick(d.now + 50);
    }
    d.dito(Dito::Su(1));
    d.tick(d.now + 3000);
    assert_eq!(testo(&d, f), "");
    batti(&mut d, Action::Hide);
    assert!(d.tasto_schermo(Action::Enter).is_none());
    assert_eq!(d.frame_of(id).unwrap(), prima, "il foglio torna com'era");
}

#[test]
fn un_tasto_vero_la_manda_via() {
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Terminal, None);
    d.settle();
    let prima = d.frame_of(id).unwrap();
    // Il mouse non la apre.
    d.click(prima.cx(), prima.cy());
    assert!(d.tasto_schermo(Action::Enter).is_none());
    d.tick(d.now + 1000);
    colpo(&mut d, prima.cx(), prima.cy());
    assert!(d.tasto_schermo(Action::Enter).is_some());
    d.event(Event::Key(Key::Char('l'), Mods::NONE));
    assert!(d.tasto_schermo(Action::Enter).is_none());
    assert_eq!(d.frame_of(id).unwrap(), prima);
}

#[test]
fn la_password_di_un_amministratore() {
    let mut d = desk(1280, 800);
    assert!(d.set_password_with(Some("uno"), 1));
    d.lock();
    for c in "uno".chars() {
        d.key(Key::Char(c), Mods::NONE);
    }
    d.key(Key::Enter, Mods::NONE);
    d.settle();
    d.open(AppKind::Disks, None);
    assert_eq!(d.overlay, Overlay::Admin);
    colpo(&mut d, 640, 150);
    batti(&mut d, Action::Hide);
    assert_eq!(d.overlay, Overlay::None, "Annulla");
    d.open(AppKind::Disks, None);
    colpo(&mut d, 640, 150);
    scrivi(&mut d, "uno");
    batti(&mut d, Action::Enter);
    d.settle();
    assert_eq!((d.overlay, d.active_app()), (Overlay::None, Some(AppKind::Disks)));
}

/// Sul bordo e fra un tasto e l'altro non succede niente, e sotto non si preme.
#[test]
fn i_vuoti_non_premono_sotto() {
    let mut d = desk(1280, 800);
    d.open(AppKind::Terminal, None);
    d.settle();
    colpo(&mut d, 640, 300);
    let q = d.tasto_schermo(Action::Char('q')).unwrap();
    for (x, y) in [(2, 798), (q.r() + 2, q.cy()), (640, 798)] {
        colpo(&mut d, x, y);
    }
    assert!(d.tasto_schermo(Action::Enter).is_some());
    assert_eq!((d.overlay, d.window_ids().len()), (Overlay::None, 1));
}

/// Un'app che dichiara il suo campo ma non dice che ci si scrive, come quelle isolate.
#[test]
fn il_campo_di_un_app_isolata() {
    use haiku_desk::app::{App, Ctx};
    use haiku_desk::geom::Rect;
    use haiku_desk::paint::Painter;
    use haiku_desk::ui::TextField;
    struct Modulo(TextField, bool);
    impl App for Modulo {
        fn kind(&self) -> AppKind {
            AppKind::Calculator
        }
        fn title(&self, _: &haiku_desk::fs::Fs) -> String {
            "Modulo".into()
        }
        fn size(&self) -> (i32, i32) {
            (500, 300)
        }
        fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _: bool) {
            if self.1 {
                let (c, th) = (Rect::new(r.x + 20, r.y + 20, 300, 30), *cx.th);
                self.0.scrivi(p, c, (c.x + 8, c.r() - 8), "Nome", false, true, &th);
            }
        }
        fn key(&mut self, _: &mut Ctx, k: Key, m: Mods) -> bool {
            self.1 = k != Key::Enter;
            self.0.key(k, m)
        }
        fn campi(&mut self) -> Vec<&mut TextField> {
            if self.1 { vec![&mut self.0] } else { vec![] }
        }
    }
    let mut d = desk(1280, 800);
    let id = d.open(AppKind::Calculator, None);
    *d.app_of(id).unwrap() = Box::new(Modulo(TextField::default(), true));
    d.settle();
    let mut px = vec![0u32; 1280 * 800];
    d.draw_scene(&mut px, 1280);
    let c = d.app_of(id).unwrap().campi()[0].vista.borrow().r;
    // Fuori dal campo no, dentro sì, e ci resta mentre si scrive.
    colpo(&mut d, c.x + 100, c.b() + 60);
    assert!(d.tasto_schermo(Action::Enter).is_none());
    colpo(&mut d, c.x + 60, c.cy());
    scrivi(&mut d, "eva");
    assert_eq!(d.app_of(id).unwrap().campi()[0].text, "eva");
    // Il campo sparisce: la tastiera anche.
    batti(&mut d, Action::Enter);
    d.tick(d.now + 50);
    assert!(d.tasto_schermo(Action::Enter).is_none());
}
