// Piano di ridisegno: puntatore e trascinamento ricompongono, il resto ridisegna tutto.
use haiku_gui::damage::{layout_sig, pointer_rect, union, Damage, Repaint};
use haiku_gui::layout::Rect;
use haiku_gui::{Icon, Key, Shell};

static ICONS: [Icon; 1] = [Icon { label: "FILE", app: 1, title: "FILE", w: 200, h: 120 }];

fn shell() -> Shell {
    let mut s = Shell::new(&ICONS, 480, 272);
    s.prefs.anim = false;
    s
}

#[test]
fn first_frame_and_content_changes_are_full() {
    let s = shell();
    let mut d = Damage::new();
    assert_eq!(d.take(&s), Repaint::Full);
    assert_eq!(d.take(&s), Repaint::None);
    d.everything();
    assert_eq!(d.take(&s), Repaint::Full);
}

#[test]
fn pointer_move_composes_old_and_new_spot() {
    let s = shell();
    let mut d = Damage::new();
    d.take(&s);
    d.pointer((10, 10), (14, 12));
    assert_eq!(d.take(&s), Repaint::Compose(union(pointer_rect(10, 10), pointer_rect(14, 12))));
    d.pointer((5, 5), (5, 5));
    assert_eq!(d.take(&s), Repaint::None);
}

#[test]
fn dragging_a_window_composes_both_positions() {
    let mut s = shell();
    s.key(Key::A);
    let mut d = Damage::new();
    d.take(&s);
    let f = s.wm.top().unwrap().frame;
    s.press(f.x + 20, f.y + 2);
    assert_eq!(s.dragging(), Some((1, false)));
    s.drag(f.x + 50, f.y + 12);
    let g = s.wm.top().unwrap().frame;
    d.moved(f, g);
    let Repaint::Compose(r) = d.take(&s) else { panic!("ricomposizione") };
    assert!(r.contains(f.x, f.y) && r.contains(g.x + g.w + 1, g.y + g.h + 1));
    s.release();
    assert_eq!(s.dragging(), None);
}

#[test]
fn resize_or_open_menu_needs_full_repaint() {
    let mut s = shell();
    s.key(Key::A);
    let mut d = Damage::new();
    d.take(&s);
    let f = s.wm.top().unwrap().frame;
    d.moved(f, Rect::new(f.x, f.y, f.w + 10, f.h));
    assert_eq!(d.take(&s), Repaint::Full);
    s.toggle_menu();
    d.pointer((1, 1), (2, 2));
    assert_eq!(d.take(&s), Repaint::Full, "con il menu aperto il puntatore lo coprirebbe");
}

#[test]
fn opening_animation_composes_whole_screen() {
    let mut s = Shell::new(&ICONS, 480, 272);
    s.tick(100);
    s.key(Key::A);
    let mut d = Damage::new();
    d.take(&s);
    assert_eq!(d.take(&s), Repaint::Compose(Rect::new(0, 0, 480, 272)));
    s.tick(100 + haiku_gui::shell::OPEN_MS);
    assert!(!s.animating());
    assert_eq!(d.take(&s), Repaint::Compose(Rect::new(0, 0, 480, 272)), "ultimo fotogramma a posto");
    assert_eq!(d.take(&s), Repaint::None);
}

#[test]
fn typing_in_a_window_repaints_only_that_window() {
    static TWO: [Icon; 2] = [
        Icon { label: "FILE", app: 1, title: "FILE", w: 200, h: 120 },
        Icon { label: "TERM", app: 2, title: "TERMINALE", w: 200, h: 120 },
    ];
    let mut s = Shell::new(&TWO, 480, 272);
    s.prefs.anim = false;
    s.key(Key::Right);
    s.key(Key::A); // terminale
    let mut d = Damage::new();
    d.take(&s);
    let sig = layout_sig(&s);
    s.text(b'l');
    s.text(b's');
    assert_eq!(layout_sig(&s), sig, "solo contenuto");
    let f = s.wm.top().unwrap().frame;
    d.window(2, f);
    d.pointer((1, 1), (3, 3));
    assert_eq!(d.take(&s), Repaint::Window(2, union(union(f, pointer_rect(1, 1)), pointer_rect(3, 3))));
    // `cd` cambia il titolo: la firma cambia, serve il ridisegno completo.
    for b in b"\rcd documenti\r" {
        s.text(*b);
    }
    assert_ne!(layout_sig(&s), sig);
    // Due finestre diverse nello stesso fotogramma: completo.
    d.window(1, f);
    d.window(2, f);
    assert_eq!(d.take(&s), Repaint::Full);
}
