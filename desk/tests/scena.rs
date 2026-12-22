//! La scrivania ridipinge solo ciò che cambia: qui riceve eventi a caso, e dopo ogni fotogramma lo
//! schermo deve essere quello che si avrebbe ridisegnando tutto da capo.
use haiku_desk::app::{AppKind, ALL_APPS};
use haiku_desk::config::Ingressi;
use haiku_desk::input::{Event, Key, Mods};
use haiku_desk::{Desk, Overlay, Time};

struct Caso(u64);

impl Caso {
    fn n(&mut self, m: i32) -> i32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 33) as i32 % m
    }
}

const TASTI: [Key; 15] = [Key::Enter, Key::Esc, Key::Tab, Key::Backspace, Key::Delete, Key::Up, Key::Down, Key::Left, Key::Right, Key::Home, Key::End, Key::PgUp, Key::PgDn, Key::Menu, Key::F(9)];
const VISTE: [Overlay; 7] = [Overlay::None, Overlay::Indice, Overlay::Control, Overlay::Notifications, Overlay::Mission, Overlay::Switcher, Overlay::Launcher];

/// Una scrivania per volta: la lingua è una sola per tutte, e a caso si può arrivare a cambiarla.
static UNA: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn prova(semi: core::ops::Range<u64>, (w, h, s): (i32, i32, i32), ingressi: Ingressi) {
    let _una = UNA.lock().unwrap_or_else(|e| e.into_inner());
    for seme in semi {
        let mut c = Caso(seme * 0x9E37_79B9 + 1);
        let mut d = Desk::new(w, h, s);
        d.set_inputs(ingressi);
        d.set_time(Time { year: 2026, month: 12, day: 22, hour: 10 + seme as u32 % 12, min: 30, sec: 0 });
        d.key(Key::Enter, Mods::NONE);
        d.settle();
        let (mut giu, mut ora) = (false, 5000);
        let (mut a, mut b) = (vec![0; (w * h) as usize], vec![0; (w * h) as usize]);
        for passo in 0..120 {
            let e = c.n(100);
            match e {
                0..=29 => d.pointer(c.n(d.w), c.n(d.h)),
                30..=49 => {
                    giu = !giu;
                    d.event(Event::Button { left: giu, right: false, middle: false });
                }
                50..=53 => [true, false].into_iter().for_each(|right| d.event(Event::Button { left: false, right, middle: false })),
                54..=59 => d.event(Event::Wheel(c.n(7) - 3)),
                60..=74 => {
                    let k = if c.n(2) == 0 { TASTI[c.n(15) as usize] } else { Key::Char((b'a' + c.n(26) as u8) as char) };
                    let m = c.n(16);
                    d.event(Event::Key(k, Mods { shift: m == 1, alt: m == 2, ctrl: m == 3, sup: m == 4 }));
                }
                75..=90 => ora += [33, 400, 1500][c.n(3) as usize],
                91..=95 => {
                    let k = ALL_APPS[c.n(ALL_APPS.len() as i32) as usize];
                    if k != AppKind::Camera {
                        d.open(k, None);
                    }
                }
                96 if c.n(2) == 0 => {
                    // Sullo schermo ha disegnato qualcun altro.
                    a.fill(passo | 0xFF00_0000);
                    d.invalidate();
                }
                // Una memoria nuova.
                96 => a.fill(0),
                97 => {
                    // La lente si accende e si spegne.
                    d.lente = 8;
                    d.frame(&mut a, w as usize);
                    d.lente = 4;
                }
                _ => d.show(VISTE[c.n(7) as usize]),
            }
            // Come fa il kernel: dopo gli eventi il tempo, poi il fotogramma. Due giri, perché un'app può cambiare disegnandosi.
            for _ in 0..2 {
                ora += 16;
                d.tick(ora);
                d.frame(&mut a, w as usize);
            }
            d.draw_scene(&mut b, w as usize);
            d.draw_pointer(&mut b, w as usize);
            let n = a.iter().zip(&b).filter(|(a, b)| a != b).count();
            assert_eq!(n, 0, "seme {seme} passo {passo} evento {e}: pixel rimasti indietro");
            assert!(a.iter().all(|p| p >> 24 == 255), "seme {seme} passo {passo} evento {e}: pixel non opachi");
        }
    }
}

#[test]
fn scrivania() {
    prova(1..4, (640, 400, 256), Ingressi::default());
}

#[test]
fn tablet() {
    prova(4..6, (480, 640, 256), Ingressi { tocco: true, puntatore: false, ..Ingressi::default() });
}

#[test]
fn tastierino() {
    prova(6..9, (240, 320, 256), Ingressi { tasti: true, puntatore: false, ..Ingressi::default() });
}

#[test]
fn terminale() {
    prova(9..11, (640, 400, 256), Ingressi { celle: true, puntatore: false, ..Ingressi::default() });
}
