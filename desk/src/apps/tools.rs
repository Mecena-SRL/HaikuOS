//! Strumenti: posizione (GPS), radio e bussola. Stato e calcoli sono quelli del telefono
//! (`haiku-strumenti`); qui cambia solo il disegno. I driver riempiono `st` con `posizione`,
//! `stazioni`, `mag`: senza sensori restano i messaggi di attesa.
use super::mini::Hits;
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::paint::Painter;
use alloc::format;
use alloc::string::String;
use haiku_strumenti::{rotta, sen_cos, Pagina, Strumenti};

pub struct Tools {
    pub st: Strumenti,
    hits: Hits,
}

impl Tools {
    pub fn new() -> Tools {
        Tools { st: Strumenti::new(), hits: Hits::default() }
    }
}

fn gradi(e7: i32, pos: char, neg: char) -> String {
    let a = e7.unsigned_abs();
    format!("{}.{:05}° {}", a / 10_000_000, a % 10_000_000 / 100, if e7 < 0 { neg } else { pos })
}

impl App for Tools {
    fn kind(&self) -> AppKind {
        AppKind::Tools
    }
    fn title(&self, _fs: &Fs) -> String {
        "Strumenti".into()
    }
    fn size(&self) -> (i32, i32) {
        (460, 440)
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.hits.clear();
        for (i, n) in ["Posizione", "Radio", "Bussola"].iter().enumerate() {
            let w = (r.w - 24) / 3;
            self.hits.button(p, &th, Rect::new(r.x + 12 + i as i32 * w, r.y + 10, w - 6, 28), n, i == self.st.pagina as usize, i as u16);
        }
        let (x, mut y) = (r.x + 16, r.y + 56);
        let line = th.fs + 8;
        match self.st.pagina {
            Pagina::Posizione => match self.st.ultimo {
                None => drop(p.text(x, y, th.fs, "In attesa dei satelliti...", th.text2)),
                Some(f) => {
                    p.text(x, y, th.fs_title, &gradi(f.lat_e7, 'N', 'S'), th.text);
                    p.text(x, y + line + 8, th.fs_title, &gradi(f.lon_e7, 'E', 'W'), th.text);
                    y += 2 * line + 24;
                    if let Some(q) = f.quota_cm {
                        p.text(x, y, th.fs, &format!("Quota {} m", q / 100), th.text2);
                        y += line;
                    }
                    if let Some(v) = f.velocita_cms {
                        p.text(x, y, th.fs, &format!("Velocità {} km/h", (v * 36 + 500) / 1000), th.text2);
                        y += line;
                    }
                    if let Some(s) = f.sats {
                        p.text(x, y, th.fs, &format!("Satelliti {}", s), th.text2);
                    }
                }
            },
            Pagina::Radio if !self.st.radio_presente => drop(p.text(x, y, th.fs, "Radio non collegata", th.text2)),
            Pagina::Radio => {
                let f = self.st.freq as i32;
                let t = if matches!(self.st.banda, haiku_strumenti::Banda::Fm) { format!("{}.{} MHz", f / 100, f % 100 / 10) } else { format!("{} kHz", f) };
                p.text(x, y, th.fs_title, &t, th.text);
                let n = core::str::from_utf8(&self.st.nome).unwrap_or("");
                if self.st.nome_ok {
                    p.text(x, y + line + 8, th.fs, n, th.text2);
                }
                y += 2 * line + 16;
                for c in self.st.lista().iter().take(8) {
                    p.text(x, y, th.fs, &format!("{}  ({})", c.freq, c.rssi), th.text2);
                    y += line;
                }
            }
            Pagina::Bussola => match self.st.mag {
                None => drop(p.text(x, y, th.fs, "Sensore non collegato", th.text2)),
                Some(m) => {
                    let g = rotta(m);
                    p.text(x, y, th.fs_title, &format!("{}°", g), th.text);
                    let (c, rad) = ((r.x + r.w / 2, y + 40 + (r.b() - y - 60) / 2), ((r.b() - y - 60) / 2).min(r.w / 2 - 20));
                    p.ring(c.0, c.1, rad, 2, th.text3);
                    // L'ago punta al nord: -rotta rispetto all'alto.
                    let (s, co) = sen_cos((360 - g as i32) % 360);
                    p.line(c.0, c.1, c.0 + rad * s / 1000, c.1 - rad * co / 1000, 3 << 4, th.red);
                }
            },
        }
    }
    fn down(&mut self, _cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: crate::input::Mods) {
        if let Some(i) = self.hits.at(x, y) {
            self.st.pagina = [Pagina::Posizione, Pagina::Radio, Pagina::Bussola][i as usize % 3];
        }
    }
}
