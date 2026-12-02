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
use alloc::vec::Vec;
use haiku_strumenti::{rotta, sen_cos, Fase, Pagina, Strumenti};

const PAGES: [Pagina; 4] = [Pagina::Posizione, Pagina::Radio, Pagina::Bussola, Pagina::Rete];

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
        for (i, n) in ["Posizione", "Radio", "Bussola", "Rete"].iter().enumerate() {
            let w = (r.w - 24) / 4;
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
                        y += line;
                    }
                    // Mappa: traccia scalata (nord in alto), stessa scala sui due assi.
                    let a = Rect::new(x, y + 4, r.w - 32, r.b() - y - 16);
                    p.rrect(a, 6, th.field);
                    let t = self.st.traccia();
                    let (la, lo): (Vec<i32>, Vec<i32>) = t.iter().cloned().unzip();
                    let (l0, l1, o0, o1) = (*la.iter().min().unwrap(), *la.iter().max().unwrap(), *lo.iter().min().unwrap(), *lo.iter().max().unwrap());
                    let span = ((l1 - l0) as i64).max((o1 - o0) as i64).max(1);
                    let side = (a.w.min(a.h) - 24) as i64;
                    for (k, &(la, lo)) in t.iter().enumerate() {
                        let px = a.x + a.w / 2 + ((lo as i64 - (o0 as i64 + o1 as i64) / 2) * side / span) as i32;
                        let py = a.y + a.h / 2 - ((la as i64 - (l0 as i64 + l1 as i64) / 2) * side / span) as i32;
                        p.circle(px, py, if k + 1 == t.len() { 6 } else { 2 }, if k + 1 == t.len() { th.red } else { th.text3 });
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
                    p.text(x + 90, y + 6, th.fs, &format!("Inclinazione {} {} mg", self.st.acc[0], self.st.acc[1]), th.text2);
                    let g = self.st.giro;
                    p.text(x + 90, y + 6 + line, th.fs, &format!("Giroscopio {} {} {} gradi/s", g[0] / 1000, g[1] / 1000, g[2] / 1000), th.text2);
                }
            },
            Pagina::Rete => {
                let n = &self.st.rete;
                p.text(x, y, th.fs_title, ["Spenta", "Connessione...", "Attiva"][n.fase as usize], if n.fase == Fase::Attiva { th.green } else { th.text });
                p.text(x, y + line + 8, th.fs, &format!("APN {}", n.apn()), th.text2);
                for (k, (l, a)) in [("IP", n.ip), ("DNS", n.dns)].into_iter().enumerate() {
                    if let Some([a, b, c, d]) = a {
                        p.text(x, y + (k as i32 + 2) * line + 8, th.fs, &format!("{} {}.{}.{}.{}", l, a, b, c, d), th.text2);
                    }
                }
            }
        }
    }
    fn down(&mut self, _cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: crate::input::Mods) {
        if let Some(i) = self.hits.at(x, y) {
            self.st.pagina = PAGES[i as usize % 4];
        }
    }
}
