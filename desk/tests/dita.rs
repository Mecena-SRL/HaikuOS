//! Lo schermo a tocco sulla scrivania: colpetto, trascinamento, dito fermo, due dita, puntatore assoluto.
use haiku_desk::app::AppKind;
use haiku_desk::fs::Kind;
use haiku_desk::input::Dito::{self, *};
use haiku_desk::{Desk, Overlay};

fn desk() -> Desk {
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    d
}

/// Punto della scrivania → coordinate del vetro (arrotondate in su, come farebbe il centro del pixel).
fn v(x: i32, y: i32) -> (u16, u16) {
    ((x * 65535 / 1279 + 25).min(65535) as u16, (y * 65535 / 799 + 40).min(65535) as u16)
}

fn giu(d: &mut Desk, id: u8, x: i32, y: i32) {
    let (x, y) = v(x, y);
    d.dito(Giu(id, x, y));
}

fn muovi(d: &mut Desk, id: u8, x: i32, y: i32) {
    let (x, y) = v(x, y);
    d.dito(Muovi(id, x, y));
}

fn colpo(d: &mut Desk, x: i32, y: i32) {
    giu(d, 1, x, y);
    d.dito(Su(1));
}

#[test]
fn colpetto_e_doppio_colpetto() {
    let mut d = desk();
    // Un'icona della scrivania: due colpetti un po' storti la aprono, uno no.
    let r = {
        let f = d.fs.lookup(d.fs.desktop, "Benvenuto.txt").unwrap();
        d.desk_icon_rect(f).unwrap()
    };
    colpo(&mut d, r.cx(), r.cy());
    d.settle();
    assert!(d.window_ids().is_empty());
    d.tick(d.now + 2000);
    colpo(&mut d, r.cx(), r.cy());
    d.tick(d.now + 150);
    colpo(&mut d, r.cx() + 9, r.cy() - 7);
    d.settle();
    assert_eq!(d.window_ids().len(), 1, "il doppio colpetto apre");
}

#[test]
fn un_dito_trascina_il_foglio() {
    let mut d = desk();
    let id = d.open(AppKind::Calculator, None);
    d.settle();
    let f = d.frame_of(id).unwrap();
    let (x, y) = (f.r() - 60, f.y + 12);
    giu(&mut d, 5, x, y);
    muovi(&mut d, 5, x + 4, y + 3);
    assert_eq!(d.frame_of(id).unwrap(), f, "un dito che trema non trascina");
    muovi(&mut d, 5, x - 100, y + 80);
    d.dito(Su(5));
    d.settle();
    let g = d.frame_of(id).unwrap();
    assert!((g.x - f.x + 100).abs() <= 2 && (g.y - f.y - 80).abs() <= 2, "{f:?} {g:?}");
}

#[test]
fn un_dito_fermo_apre_il_menu() {
    let mut d = desk();
    giu(&mut d, 1, 700, 400);
    d.tick(d.now + 300);
    assert_eq!(d.overlay, Overlay::None);
    d.tick(d.now + 300);
    assert_eq!(d.overlay, Overlay::Context);
    // Alzarlo non sceglie niente.
    d.dito(Su(1));
    assert_eq!(d.overlay, Overlay::Context);
}

#[test]
fn due_dita_scorrono_e_non_premono() {
    let mut d = desk();
    let f = d.fs.add(d.fs.docs, "Lungo.txt", Kind::Text("Una riga\n".repeat(300)), 0, 0);
    let id = d.open(AppKind::Preview, Some(f));
    d.settle();
    let r = d.frame_of(id).unwrap();
    let foto = |d: &mut Desk| {
        let mut px = vec![0u32; 1280 * 800];
        d.settle();
        d.draw_scene(&mut px, 1280);
        px
    };
    let prima = foto(&mut d);
    giu(&mut d, 1, r.cx(), r.cy());
    giu(&mut d, 2, r.cx() + 60, r.cy());
    muovi(&mut d, 1, r.cx(), r.cy() - 120);
    d.tick(d.now + 700);
    d.dito(Su(1));
    muovi(&mut d, 2, r.cx() + 60, r.cy() - 160);
    d.dito(Su(2));
    assert_eq!(d.overlay, Overlay::None);
    assert!(foto(&mut d) != prima, "il documento è scorso");
    // Poi un dito solo torna a valere.
    giu(&mut d, 1, 30, 700);
    d.tick(d.now + 600);
    assert_eq!(d.overlay, Overlay::Context);
}

#[test]
fn puntatore_assoluto_e_schermo_staccato() {
    let mut d = desk();
    let p = |x, y, s, r| {
        let (x, y) = v(x, y);
        Dito::Punta { x, y, sinistro: s, destro: r, ruota: 0 }
    };
    d.dito(p(700, 400, false, true));
    d.dito(p(700, 400, false, false));
    assert_eq!(d.overlay, Overlay::Context);
    // Staccato a metà di un trascinamento: il foglio resta dov'è arrivato e non segue più nessuno.
    let mut d = desk();
    let id = d.open(AppKind::Calculator, None);
    d.settle();
    let f = d.frame_of(id).unwrap();
    giu(&mut d, 1, f.r() - 60, f.y + 12);
    muovi(&mut d, 1, f.r() - 160, f.y + 60);
    d.dito(Via);
    d.settle();
    let g = d.frame_of(id).unwrap();
    d.dito(p(200, 600, false, false));
    d.settle();
    assert_eq!(d.frame_of(id).unwrap(), g);
}
