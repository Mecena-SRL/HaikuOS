//! Anteprima a schermo delle tre schede (480x800). Scrive un PPM per scheda.
//! Uso: cargo run --example preview -- <cartella_output>
//! Poi per PNG: python3 -c "from PIL import Image; Image.open('f.ppm').save('f.png')"
use haiku_gui::layout::Rect;
use haiku_gui::palette::ACCENTS;
use haiku_gui::render::Canvas;
use haiku_gui::Tok;
use haiku_phone::layout::{Tab, PHONE_PORTRAIT as S};
use haiku_phone::telephony::{Event, SimModem};
use haiku_phone::draw::draw;
use haiku_phone::{Phone, Ui};
use std::io::Write;

const BG: u32 = 0x1B_1F_2A;

fn color(t: Tok) -> u32 {
    match t {
        Tok::T0 => BG,
        Tok::T1 => 0x2E_35_45,
        Tok::T2 => 0xF2_F2_F2,
        Tok::T3 => 0x3A_5A_8C,
        Tok::A(k) => ACCENTS[k as usize],
    }
}

struct Img {
    w: i32,
    h: i32,
    px: Vec<u32>,
}

impl Canvas for Img {
    fn fill(&mut self, r: Rect, t: Tok) {
        for y in r.y.max(0)..(r.y + r.h).min(self.h) {
            for x in r.x.max(0)..(r.x + r.w).min(self.w) {
                self.px[(y * self.w + x) as usize] = color(t);
            }
        }
    }

    fn text(&mut self, x: i32, y: i32, s: &str, _t: Tok) {
        self.vtext(x, y, 26, s, Tok::T2);
    }

    fn blend(&mut self, x: i32, y: i32, a: u8, t: Tok) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return;
        }
        let i = (y * self.w + x) as usize;
        let (s, d, a) = (color(t), self.px[i], a as u32);
        let ch = |sh: u32| {
            let (sv, dv) = ((s >> sh) & 255, (d >> sh) & 255);
            (((sv * a + dv * (255 - a) + 127) / 255) & 255) << sh
        };
        self.px[i] = ch(16) | ch(8) | ch(0);
    }
}

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let mut p = Phone::new(SimModem::new());
    p.book.add("Mario Rossi", &["+39111222333"], &[]).unwrap();
    p.book.add("Anna Bianchi", &["+39555666777"], &[]).unwrap();
    p.modem.push(Event::Sms { from: "+39555666777".into(), text: "Ci vediamo alle 8?".into() });
    p.modem.push(Event::Sms { from: "+39111222333".into(), text: "Ok, grazie".into() });
    p.poll();
    for k in "+3912".chars() {
        p.press(k);
    }

    let mut ui = Ui::new();
    for (name, tab) in [("telefono", Tab::Phone), ("messaggi", Tab::Messages), ("rubrica", Tab::Contacts)] {
        ui.tab = tab;
        let mut img = Img { w: S.w as i32, h: S.h as i32, px: vec![BG; (S.w * S.h) as usize] };
        draw(&mut img, &p, &ui, S);
        let path = format!("{out}/phone_{name}.ppm");
        let mut f = std::fs::File::create(&path).expect("crea file");
        write!(f, "P6\n{} {}\n255\n", img.w, img.h).unwrap();
        for px in &img.px {
            f.write_all(&[(px >> 16) as u8, (px >> 8) as u8, *px as u8]).unwrap();
        }
        println!("{path}");
    }
}
