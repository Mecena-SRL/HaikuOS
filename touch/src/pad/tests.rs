use super::*;
use haiku_hid::{parse, Field};

/// Touchpad di precisione da 100 x 60 mm, un'unità ogni 0,1 mm, due slot, un pulsante.
fn layout() -> Layout {
    let finger = [
        0x05, 0x0D, 0x09, 0x22, 0xA1, 0x02, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x02, 0x09, 0x47, 0x09, 0x42, 0x81, 0x02,
        0x75, 0x06, 0x95, 0x01, 0x09, 0x51, 0x25, 0x3F, 0x81, 0x02, 0x05, 0x01, 0x75, 0x10, 0x55, 0x0E, 0x65, 0x11, 0x35, 0x00,
        0x26, 0xE8, 0x03, 0x46, 0xE8, 0x03, 0x09, 0x30, 0x81, 0x02, 0x26, 0x58, 0x02, 0x46, 0x58, 0x02, 0x09, 0x31, 0x81, 0x02, 0xC0,
    ];
    let mut d = vec![0x05, 0x0D, 0x09, 0x05, 0xA1, 0x01, 0x85, 0x04];
    d.extend(finger);
    d.extend(finger);
    d.extend([0x05, 0x0D, 0x75, 0x07, 0x95, 0x01, 0x25, 0x7F, 0x09, 0x54, 0x81, 0x02, 0x05, 0x09, 0x09, 0x01, 0x25, 0x01, 0x75, 0x01, 0x81, 0x02, 0xC0]);
    let mut f = [Field::default(); 64];
    let n = parse(&d, &mut f).unwrap();
    Layout::from_fields(&f[..n]).unwrap()
}

struct T {
    p: Pad,
    now: u64,
    out: Vec<[u8; 4]>,
}

impl T {
    fn new() -> T {
        T { p: Pad::new(&layout()), now: 1_000_000, out: vec![] }
    }
    /// Un fotogramma dopo `ms`: dita (id, x, y) in decimi di millimetro.
    fn f(&mut self, ms: u64, fingers: &[(u8, i32, i32)], buttons: u8) {
        self.now += ms * 1000;
        let mut f = Frame { n: fingers.len(), buttons, ..Frame::default() };
        for (c, &(id, x, y)) in f.contacts.iter_mut().zip(fingers) {
            *c = Contact { id, tip: true, confident: true, x, y, ..Contact::default() };
        }
        let out = &mut self.out;
        self.p.frame(&f, self.now, &mut |r| out.push(r));
    }
    fn wait(&mut self, ms: u64) {
        self.now += ms * 1000;
        let out = &mut self.out;
        self.p.tick(self.now, &mut |r| out.push(r));
    }
    fn take(&mut self) -> Vec<[u8; 4]> {
        core::mem::take(&mut self.out)
    }
    fn moved(&mut self) -> (i32, i32) {
        self.take().iter().fold((0, 0), |a, r| (a.0 + (r[1] as i8) as i32, a.1 + (r[2] as i8) as i32))
    }
}

#[test]
fn descrittore() {
    let l = layout();
    assert_eq!((l.um, l.kind, l.slots(), l.report_id), ((100_000, 60_000), Some(crate::Kind::TouchPad), 2, 4));
    // id 1 con conferma e punta, X 100, Y 50; conteggio 1 e pulsante.
    let d = l.decode(&[4, 0b0000_0111, 100, 0, 50, 0, 0, 0, 0, 0, 0, 0x81]).unwrap();
    assert_eq!((d.count, d.buttons), (Some(1), 1));
    assert_eq!((d.contacts[0].id, d.contacts[0].tip, d.contacts[0].x, d.contacts[0].y), (1, true, 100, 50));
}

#[test]
fn un_dito_muove_e_accelera() {
    let mut t = T::new();
    let run = |t: &mut T, step: i32, n: i32| {
        t.f(300, &[(1, 100, 100)], 0);
        (1..=n).for_each(|i| t.f(8, &[(1, 100 + step * i, 100)], 0));
        t.f(8, &[], 0);
        t.moved()
    };
    // Stessa strada, 40 mm: piano (12 mm/s) e di corsa (500 mm/s).
    let slow = run(&mut t, 1, 400);
    let fast = run(&mut t, 40, 10);
    assert!((460..=560).contains(&slow.0) && slow.1 == 0, "{slow:?}");
    assert!((1500..=1610).contains(&fast.0) && fast.1 == 0, "{fast:?}");
}

#[test]
fn tocco_clic_doppio_e_trascina() {
    let mut t = T::new();
    t.f(0, &[(1, 500, 300)], 0);
    t.f(60, &[], 0);
    assert_eq!(t.take(), [[1, 0, 0, 0]]);
    t.wait(200);
    assert_eq!(t.take(), [[0, 0, 0, 0]]);
    // Doppio clic.
    for _ in 0..2 {
        t.f(60, &[(1, 500, 300)], 0);
        t.f(60, &[], 0);
    }
    t.wait(200);
    assert_eq!(t.take().iter().map(|r| r[0]).collect::<Vec<_>>(), [1, 0, 1, 0]);
    // Tocco, poi il dito torna e si muove: pulsante tenuto fino a quando si alza.
    t.f(300, &[(1, 500, 300)], 0);
    t.f(60, &[], 0);
    t.f(60, &[(2, 500, 300)], 0);
    (1..=20).for_each(|i| t.f(20, &[(2, 500 + 5 * i, 300)], 0));
    assert!(t.out.len() > 5 && t.out.iter().all(|r| r[0] == 1));
    t.f(8, &[], 0);
    assert_eq!(t.take().last(), Some(&[0, 0, 0, 0]));
}

#[test]
fn due_e_tre_dita() {
    let mut t = T::new();
    t.f(0, &[(1, 400, 300)], 0);
    t.f(10, &[(1, 400, 300), (2, 600, 300)], 0);
    t.f(40, &[(2, 600, 300)], 0);
    t.f(10, &[], 0);
    t.wait(300);
    assert_eq!(t.take().iter().map(|r| r[0]).collect::<Vec<_>>(), [RIGHT, 0]);
    // Due dita scorrono in giù di 20 mm: cinque scatti in su, il puntatore resta fermo.
    t.f(300, &[(1, 400, 100), (2, 600, 100)], 0);
    (1..=100).for_each(|i| t.f(8, &[(1, 400, 100 + 2 * i), (2, 600, 100 + 2 * i)], 0));
    t.f(8, &[], 0);
    let r = t.take();
    assert!(r.iter().all(|r| r[0] == 0 && r[1] == 0 && r[2] == 0));
    assert!((4..=5).contains(&r.iter().map(|r| r[3] as i8).sum::<i8>()));
    t.f(300, &[(1, 400, 300), (2, 500, 300), (3, 600, 300)], 0);
    t.f(50, &[], 0);
    assert_eq!(t.take(), [[MIDDLE, 0, 0, 0]]);
}

#[test]
fn superficie_che_si_schiaccia() {
    let mut t = T::new();
    t.f(0, &[(1, 500, 300)], 0);
    t.f(50, &[(1, 500, 300)], 1);
    // Un secondo dito arriva e trascina: il pulsante resta quello di prima.
    t.f(50, &[(1, 500, 300), (2, 300, 300)], 1);
    t.f(10, &[(1, 500, 300), (2, 350, 300)], 1);
    assert!(t.out.iter().all(|r| r[0] == LEFT) && t.moved().0 > 50);
    t.f(10, &[(1, 500, 300)], 0);
    t.f(10, &[], 0);
    t.wait(300);
    assert_eq!(t.take(), [[0, 0, 0, 0]], "niente clic in più dopo quello vero");
    // Schiacciata con due dita: destro.
    t.f(300, &[(1, 500, 300), (2, 300, 300)], 0);
    t.f(20, &[(1, 500, 300), (2, 300, 300)], 1);
    assert_eq!(t.take(), [[RIGHT, 0, 0, 0]]);
    let out = &mut t.out;
    t.p.release(&mut |r| out.push(r));
    assert_eq!(t.take(), [[0, 0, 0, 0]]);
}

#[test]
fn mentre_si_scrive() {
    let mut t = T::new();
    t.p.typing(t.now);
    t.f(50, &[(1, 500, 300)], 0);
    (1..=30).for_each(|i| t.f(8, &[(1, 500 + 10 * i, 300)], 0));
    t.f(8, &[], 0);
    assert_eq!(t.take(), Vec::<[u8; 4]>::new());
    t.f(400, &[(1, 500, 300)], 0);
    t.f(50, &[], 0);
    assert_eq!(t.take(), [[1, 0, 0, 0]]);
}

#[test]
fn pizzico() {
    let mut t = T::new();
    let turns = |v: Vec<[u8; 4]>| v.iter().map(|r| (r[0], (r[3] as i8) as i32)).fold((0, 0), |a, r| if r.0 & PINCH != 0 { (a.0 + r.1, a.1) } else { (a.0, a.1 + r.1) });
    // Si allargano di 24 mm, poi si stringono; il puntatore non si muove.
    t.f(10, &[(1, 400, 300), (2, 600, 300)], 0);
    (1..=12).for_each(|k| t.f(10, &[(1, 400 - k * 10, 300), (2, 600 + k * 10, 300)], 0));
    let v = t.take();
    assert!(v.iter().all(|r| r[1] == 0 && r[2] == 0));
    assert_eq!(turns(v), (6, 0));
    (1..=12).for_each(|k| t.f(10, &[(1, 280 + k * 10, 300), (2, 720 - k * 10, 300)], 0));
    assert_eq!(turns(t.take()), (-6, 0));
    t.f(10, &[], 0);
    t.wait(300);
    t.take();
    // Un dito fermo e l'altro che va: pizzico lo stesso, senza clic alla fine.
    t.f(10, &[(1, 400, 300), (2, 600, 300)], 0);
    (1..=12).for_each(|k| t.f(20, &[(1, 400, 300), (2, 600 + k * 10, 300)], 0));
    assert_eq!(turns(t.take()), (3, 0));
    t.f(10, &[], 0);
    t.wait(300);
    assert!(t.take().is_empty());
    // Due dita insieme, non proprio alla stessa distanza: scorrimento, e resta tale.
    t.f(10, &[(1, 400, 100), (2, 600, 100)], 0);
    (1..=20).for_each(|k| t.f(10, &[(1, 400, 100 + k * 10), (2, 600 + k * 3, 100 + k * 10)], 0));
    assert_eq!(turns(t.take()).0, 0);
}

/// Rotella e segni del primo byte in ciò che è uscito.
fn wheel(v: Vec<[u8; 4]>) -> (i32, u8) {
    v.iter().fold((0, 0), |a, r| (a.0 + (r[3] as i8) as i32, a.1 | r[0]))
}

#[test]
fn di_lato_e_inerzia() {
    let mut t = T::new();
    for k in 0..12 {
        t.f(10, &[(1, 500 - 20 * k, 300), (2, 700 - 20 * k, 300)], 0);
    }
    let (w, b) = wheel(t.take());
    assert!(w < -2 && b == SIDE, "{w} {b}");
    // Alzate di slancio: continua da sé dalla stessa parte, sempre più piano, poi si ferma.
    t.f(10, &[], 0);
    assert_eq!(wheel(t.take()).0, 0);
    let mut parts = [0; 4];
    for p in &mut parts {
        for _ in 0..50 {
            t.wait(16);
        }
        *p = wheel(t.take()).0;
    }
    assert!(parts[0] < parts[1] && parts[1] <= parts[2] && parts[0] < -8, "{parts:?}");
    for _ in 0..500 {
        t.wait(16);
    }
    t.take();
    t.wait(1000);
    assert!(t.take().is_empty() && t.p.coast.is_none());
    // Un tocco la ferma, e non è un clic.
    for k in 0..12 {
        t.f(10, &[(1, 500, 100 + 20 * k), (2, 700, 100 + 20 * k)], 0);
    }
    t.f(10, &[], 0);
    t.wait(100);
    let (w, b) = wheel(t.take());
    assert!(w > 2 && b == 0, "{w} {b}");
    t.f(10, &[(3, 500, 300)], 0);
    // Al più il passo che era già ora di fare.
    assert!(t.take().iter().all(|m| m[0] == 0));
    t.f(50, &[], 0);
    t.wait(1000);
    assert_eq!(t.take(), Vec::<[u8; 4]>::new());
    // Fermate prima di alzarle: niente slancio.
    for k in 0..12 {
        t.f(10, &[(1, 500, 100 + 20 * k), (2, 700, 100 + 20 * k)], 0);
    }
    t.f(200, &[(1, 500, 320), (2, 700, 320)], 0);
    t.f(10, &[], 0);
    t.take();
    t.wait(500);
    assert!(t.take().is_empty());
}

#[test]
fn tre_dita() {
    let go = |dx: i32, dy: i32, on: bool| {
        let mut t = T::new();
        t.p.scelte.tre = on;
        for k in 0..20 {
            t.f(10, &[(1, 300 + dx * k, 300 + dy * k), (2, 500 + dx * k, 300 + dy * k), (3, 700 + dx * k, 300 + dy * k)], 0);
        }
        t.f(10, &[], 0);
        t.wait(1000);
        t.take()
    };
    // Una volta sola per gesto; in giù niente.
    assert_eq!(go(-10, 1, true), [[TO_RIGHT, 0, 0, 0]]);
    assert_eq!(go(10, 1, true), [[TO_LEFT, 0, 0, 0]]);
    assert_eq!(go(1, -10, true), [[UP, 0, 0, 0]]);
    assert!(go(1, 10, true).is_empty() && go(-10, 1, false).is_empty());
}

#[test]
fn scelte() {
    let run = |c: Scelte| {
        let mut t = T::new();
        t.p.scelte = c;
        let mut r = Vec::new();
        for k in 0..12 {
            t.f(10, &[(1, 300 + 10 * k, 300)], 0);
        }
        r.push(t.moved().0);
        t.f(10, &[], 0);
        t.wait(1000);
        t.take();
        for n in [1, 2] {
            t.f(10, &[(1, 300, 300), (2, 500, 300)][..n], 0);
            t.f(50, &[], 0);
            t.wait(1000);
            r.push(t.take().first().map_or(0, |m| m[0]) as i32);
        }
        for k in 0..12 {
            t.f(10, &[(1, 500, 100 + 20 * k), (2, 700, 100 + 20 * k)], 0);
        }
        r.push(wheel(t.take()).0.signum());
        t.f(10, &[], 0);
        t.wait(500);
        t.wait(500);
        r.push(!t.take().is_empty() as i32);
        t.wait(20_000);
        for _ in 0..500 {
            t.wait(16);
        }
        t.take();
        for k in 0..12 {
            t.f(10, &[(1, 500 - 15 * k, 300), (2, 600 + 15 * k, 300)], 0);
        }
        r.push((wheel(t.take()).1 & PINCH) as i32);
        r
    };
    let on = run(Scelte::default());
    assert_eq!(on[1..], [LEFT as i32, RIGHT as i32, 1, 1, PINCH as i32]);
    let off = run(Scelte { velocita: 200, tocco: true, destro: false, naturale: false, inerzia: false, zoom: false, tre: true });
    assert_eq!(off[1..], [LEFT as i32, LEFT as i32, -1, 0, 0]);
    assert!((off[0] - 2 * on[0]).abs() <= 1, "{on:?} {off:?}");
    assert_eq!(run(Scelte { tocco: false, ..Scelte::default() })[1..3], [0, 0]);
}
