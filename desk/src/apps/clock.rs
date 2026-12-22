//! Orologio come GNOME Orologi: lo stesso cuore dell'app isolata (`haiku_orologio`,
//! `apps/orologiocore`): Mondo, Sveglie, Cronometro e Timer disegnati a comandi
//! (`iso::paint_cmds`), con ☰, verbi e riga in fondo dichiarati (`iso::decl`). Sveglie e timer
//! li tiene il sistema (`Req::Alarms`): avvisano anche a Orologio chiuso. Qui i dati stanno nel
//! promemoria della persona (righe `oro`), nel kernel li salva l'app isolata.
use super::iso;
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_orologio::{days, Orologio, K_CLICK, K_MENU, K_SYS, SYS_RIGA, SYS_WHEEL};

pub struct Clock {
    pub c: Orologio,
    loaded: bool,
    /// Avvisi già dati al sistema (nessuno all'apertura: si mandano sempre).
    told: Option<Vec<(u32, String)>>,
    /// Angolo dell'area, misure mandate, comandi e dichiarazione dell'ultimo disegno.
    at: (i32, i32),
    sent: iso::Misure,
    buf: Vec<u8>,
    d: iso::Decl,
    /// Barra unica: l'ultimo `SYS_RIGA` mandato (su, spostamento).
    su: u32,
}

impl Clock {
    pub fn new() -> Clock {
        Clock { c: Orologio::new(), loaded: false, told: None, at: (0, 0), sent: Default::default(), buf: Vec::new(), d: iso::Decl::default(), su: 0 }
    }

    fn sync(&mut self) {
        self.c.declare(&mut self.buf);
        self.d = iso::decl(&self.buf);
    }

    /// Un messaggio al cuore: vero se lo usa; i dati cambiati si salvano al prossimo `tick`.
    fn send(&mut self, k: u32) -> bool {
        let r = self.c.key(k);
        if let Some(d) = r {
            self.c.dirty |= d;
            self.sync();
        }
        r.is_some()
    }
}

impl App for Clock {
    fn kind(&self) -> AppKind {
        AppKind::Clock
    }
    fn title(&self, _fs: &Fs) -> String {
        "Orologio".into()
    }
    /// Dal cartellino di un timer: si apre sui timer.
    fn go(&mut self, to: &str) {
        if to == "timer" {
            self.c.view = 3;
        }
    }
    fn size(&self) -> (i32, i32) {
        (620, 560)
    }
    fn typing(&self) -> bool {
        self.c.ed.is_some() || self.c.pick.is_some()
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.sent.di(p, &th, r, &self.d, |k| _ = self.c.key(k));
        self.at = (r.x, r.y);
        self.c.paint(&mut self.buf);
        self.sent.disegna(p, &th, r, &self.buf, None);
        self.sync();
    }
    fn riga(&self, _p: &mut Painter, _th: &crate::theme::Theme) -> Option<[i32; 5]> {
        self.d.riga
    }
    fn draw_riga(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        if let Some(v) = self.d.riga {
            self.c.paint(&mut self.buf);
            iso::paint_riga(p, cx.th, r, self.sent.0, v, &self.buf);
        }
    }
    fn riga_su(&mut self, su: bool, dx: i32) {
        let k = (su as u32) << 12 | dx.clamp(0, 0xFFF) as u32;
        if k != self.su {
            self.su = k;
            self.send(K_SYS | SYS_RIGA | k);
        }
    }
    /// L'ora (sveglie e timer suonano anche qui), il promemoria e gli avvisi per il sistema.
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        if !core::mem::replace(&mut self.loaded, true) {
            let s: String = cx.memo.lines().filter_map(|l| l.strip_prefix("oro ")).flat_map(|l| [l, "\n"]).collect();
            if s.is_empty() {
                self.c.sample();
            } else {
                self.c.load(&s);
            }
        }
        let t = cx.time;
        let changed = self.c.set_now(cx.now_ms, days(t.year as i32, t.month, t.day), t.hour * 3600 + t.min * 60 + t.sec);
        if core::mem::take(&mut self.c.dirty) {
            let mut m: String = cx.memo.lines().filter(|l| !l.starts_with("oro ")).flat_map(|l| [l, "\n"]).collect();
            for l in self.c.save().lines() {
                m += "oro ";
                m += l;
                m.push('\n');
            }
            *cx.memo = m;
        }
        if changed {
            self.sync();
        }
        if self.told.as_ref() != Some(&self.d.alarms) {
            self.told = Some(self.d.alarms.clone());
            cx.reqs.push(Req::Alarms(AppKind::Clock, self.d.alarms.clone()));
        }
        changed
    }
    fn status(&self) -> Option<&str> {
        Some(&self.d.status)
    }
    fn head(&self) -> Vec<MenuItem> {
        self.d.head.clone()
    }
    fn down(&mut self, _cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        let (x, y) = ((x - self.at.0).clamp(0, 0xFFF) as u32, (y - self.at.1).clamp(0, 0xFFF) as u32);
        self.send(K_CLICK | x << 12 | y);
    }
    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        self.send(K_SYS | SYS_WHEEL | d.clamp(-127, 127) as i8 as u8 as u32);
    }
    /// Ctrl+lettera (Ctrl+N nuovo, Ctrl+Z) e Alt+1…4 (viste) prima del sistema; Ctrl+W, Q e S
    /// restano al sistema.
    fn claims(&self, k: Key, m: Mods) -> bool {
        m.ctrl && !m.sup && !m.alt && !matches!(k, Key::Char('w' | 'q' | 's')) || m.alt && matches!(k, Key::Char('1'..='4'))
    }
    fn campi(&mut self) -> Vec<&mut crate::ui::TextField> {
        self.sent.3.campi()
    }
    fn key(&mut self, _cx: &mut Ctx, k: Key, m: Mods) -> bool {
        self.sent.3.tasto(&self.d, k, m).is_some_and(|v| v.into_iter().fold(true, |_, c| self.send(c)))
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        self.d.menus.clone()
    }
    fn menu(&mut self, _cx: &mut Ctx, id: u16) {
        if let Some(id) = id.checked_sub(iso::APP_IDS) {
            self.send(K_MENU | id as u32);
        }
    }
}
