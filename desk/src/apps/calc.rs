//! Calcolatrice come GNOME Calcolatrice, con la tastiera scientifica di KCalc: lo stesso cuore
//! dell'app isolata (`haiku_calcolatrice`, `apps/calcolatricecore`) disegnato a comandi
//! (`iso::paint_cmds`), con ☰, verbi e riga in fondo dichiarati (`iso::decl`). Cronologia,
//! memoria e scelte stanno nel promemoria della persona (righe `calc`); nel kernel le salva l'app
//! isolata. Anche Cerca usa il cuore (`haiku_calcolatrice::calcola`).
use super::iso;
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_calcolatrice::{Calcolatrice, K_CLICK, K_MENU, K_SYS, SYS_WHEEL};

pub struct Calc {
    pub c: Calcolatrice,
    loaded: bool,
    /// Angolo dell'area, misure mandate, comandi e dichiarazione dell'ultimo disegno.
    at: (i32, i32),
    sent: iso::Misure,
    buf: Vec<u8>,
    d: iso::Decl,
}

impl Calc {
    pub fn new() -> Calc {
        Calc { c: Calcolatrice::new(), loaded: false, at: (0, 0), sent: Default::default(), buf: Vec::new(), d: iso::Decl::default() }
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

impl Default for Calc {
    fn default() -> Self {
        Self::new()
    }
}

impl App for Calc {
    fn kind(&self) -> AppKind {
        AppKind::Calculator
    }
    fn title(&self, _fs: &Fs) -> String {
        "Calcolatrice".into()
    }
    fn size(&self) -> (i32, i32) {
        (360, 500)
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.sent.di(p, &th, r, &self.d, |k| _ = self.c.key(k));
        self.at = (r.x, r.y);
        self.c.paint(&mut self.buf);
        self.sent.disegna(p, &th, r, &self.buf, None);
        self.sync();
    }
    /// Il promemoria della persona, all'apertura e quando cambia qualcosa da salvare.
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        if !core::mem::replace(&mut self.loaded, true) {
            let s: String = cx.memo.lines().filter_map(|l| l.strip_prefix("calc ")).flat_map(|l| [l, "\n"]).collect();
            self.c.load(&s);
        }
        if core::mem::take(&mut self.c.dirty) {
            let mut m: String = cx.memo.lines().filter(|l| !l.starts_with("calc ")).flat_map(|l| [l, "\n"]).collect();
            for l in self.c.save().lines() {
                m += "calc ";
                m += l;
                m.push('\n');
            }
            *cx.memo = m;
        }
        false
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
    /// Ctrl+lettera (Ctrl+Z annulla, Ctrl+1 e 2 le viste) prima del sistema; Ctrl+W, Q e S restano
    /// al sistema.
    fn claims(&self, k: Key, m: Mods) -> bool {
        m.ctrl && !m.sup && !m.alt && !matches!(k, Key::Char('w' | 'q' | 's'))
    }
    fn campi(&mut self) -> Vec<&mut crate::ui::TextField> {
        self.sent.3.campi()
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if let Some(v) = iso::tasto_appunti(k, m).and_then(|c| iso::appunti(&self.d, cx.clip, c)) {
            v.into_iter().for_each(|c| _ = self.send(c));
            return true;
        }
        self.sent.3.tasto(&self.d, k, m).is_some_and(|v| v.into_iter().fold(true, |_, c| self.send(c)))
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        self.d.menus.clone()
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        use haiku_testo::draw::{COPIA, INCOLLA};
        if let Some(id) = id.checked_sub(iso::APP_IDS) {
            if matches!(id, COPIA | INCOLLA) {
                iso::appunti(&self.d, cx.clip, id == COPIA).into_iter().flatten().for_each(|c| _ = self.send(c));
                return;
            }
            self.send(K_MENU | id as u32);
        }
    }
}
