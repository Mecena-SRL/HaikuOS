//! Posta come KMail: lo stesso cuore dell'app isolata (`haiku_posta`, `apps/postacore`), che
//! disegna a comandi (`iso::paint_cmds`) e dichiara ☰, verbi e riga in fondo (`iso::decl`).
//! Qui le cartelle vivono con la finestra; nel kernel le salva l'app isolata. Cerca sta nel
//! titolo (`SYS_CERCA`, record 10).
use super::iso;
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_posta::{stamp, Posta, K_MENU, K_SYS, SYS_CERCA};

pub struct Mail {
    pub p: Posta,
    /// Angolo dell'area, misure mandate, comandi e dichiarazione dell'ultimo disegno.
    at: (i32, i32),
    sent: iso::Misure,
    buf: Vec<u8>,
    d: iso::Decl,
}

impl Default for Mail {
    fn default() -> Self {
        Self::new()
    }
}

impl Mail {
    pub fn new() -> Mail {
        let mut m = Mail { p: Posta::new(), at: (0, 0), sent: Default::default(), buf: Vec::new(), d: iso::Decl::default() };
        m.p.key(K_SYS | SYS_CERCA);
        m.sync();
        m
    }

    /// Dichiarazione del cuore (☰, verbi, riga in fondo), pronta prima del disegno.
    fn sync(&mut self) {
        self.p.declare(&mut self.buf);
        self.d = iso::decl(&self.buf);
    }

    /// Un messaggio al cuore: vero se lo usa.
    fn send(&mut self, k: u32) -> bool {
        let used = self.p.key(k).is_some();
        if used {
            self.sync();
        }
        used
    }
}

impl App for Mail {
    fn go(&mut self, to: &str) {
        self.p.write_to(to);
        self.sync();
    }
    fn kind(&self) -> AppKind {
        AppKind::Mail
    }
    /// La cartella in corso, come KMail.
    fn title(&self, _fs: &Fs) -> String {
        haiku_posta::FOLDERS[self.p.folder as usize].into()
    }
    fn size(&self) -> (i32, i32) {
        (900, 560)
    }
    fn typing(&self) -> bool {
        self.p.compose.is_some() || self.p.finding
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.sent.di(p, &th, r, &self.d, |k| _ = self.p.key(k));
        let t = cx.time;
        self.p.now = stamp(t.year, t.month, t.day, t.hour, t.min);
        self.at = (r.x, r.y);
        self.p.paint(&mut self.buf);
        self.sent.disegna(p, &th, r, &self.buf, Some(&mut *cx.icons));
        self.sync();
    }
    fn status(&self) -> Option<&str> {
        Some(&self.d.status)
    }
    fn head(&self) -> Vec<MenuItem> {
        self.d.head.clone()
    }
    fn down(&mut self, _cx: &mut Ctx, x: i32, y: i32, _c: u8, m: Mods) {
        self.send(iso::clic((x - self.at.0, y - self.at.1), m));
    }
    fn wheel(&mut self, _cx: &mut Ctx, x: i32, _y: i32, d: i32) {
        self.send(iso::rotella(x - self.at.0, d));
    }
    /// Ctrl+lettera (Ctrl+N scrive, come KMail) e tasti F prima del sistema; Ctrl+W, Q e S
    /// restano al sistema.
    fn claims(&self, k: Key, m: Mods) -> bool {
        m.ctrl && !m.sup && !m.alt && !matches!(k, Key::Char('w' | 'q' | 's')) || matches!(k, Key::F(_))
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        let f = self.d.fuoco();
        let r = self.sent.3.tasto(&self.d, k, m).is_some_and(|v| v.into_iter().fold(true, |_, c| self.send(c)));
        self.d.segui(f, cx.reqs);
        r
    }
    fn pagina(&self) -> Option<String> {
        self.d.pagina.clone()
    }
    fn lati(&self) -> [Option<(u16, bool)>; 3] {
        self.d.lati
    }
    fn cerca(&self) -> Option<(crate::ui::TextField, String)> {
        self.sent.3.casella(&self.d)
    }
    fn filtri(&self, _fs: &Fs) -> Vec<Filtro> {
        self.d.filtri.clone()
    }
    fn cerca_mut(&mut self) -> Option<&mut crate::ui::TextField> {
        self.sent.3.titolo(&self.d)
    }
    fn campi(&mut self) -> Vec<&mut crate::ui::TextField> {
        self.sent.3.campi()
    }
    fn cerca_key(&mut self, cx: &mut Ctx, k: Key, m: Mods) {
        self.key(cx, k, m);
    }
    fn cerca_su(&mut self, su: bool) {
        self.send(K_SYS | SYS_CERCA | su as u32);
    }
    fn scelti(&self) -> Option<Scelti> {
        self.d.scelti(self.at)
    }
    fn suggeriti(&self) -> Option<Suggeriti> {
        self.d.suggeriti(self.at)
    }
    fn fatto(&self) -> Option<Fatto> {
        self.d.fatto.clone()
    }
    fn righe(&mut self) -> Option<&mut crate::anteprima::Righe> {
        Some(&mut self.sent.3.righe)
    }
    fn di_lato(&mut self, _cx: &mut Ctx, x: i32, y: i32, destra: bool) {
        self.send(iso::di_lato((x - self.at.0, y - self.at.1), destra));
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        self.d.menus.clone()
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        if let Some(id) = id.checked_sub(iso::APP_IDS) {
            let f = self.d.fuoco();
            self.send(K_MENU | id as u32);
            self.d.segui(f, cx.reqs);
        }
    }
}
