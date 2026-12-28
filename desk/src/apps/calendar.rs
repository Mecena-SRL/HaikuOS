//! Calendario come Merkuro e KOrganizer: lo stesso cuore dell'app isolata (`haiku_calendario`,
//! `apps/calendariocore`), che disegna a comandi (`iso::paint_cmds`) e dichiara ☰, verbi e riga
//! in fondo (`iso::decl`). Un `.ics` dato con Apri con si importa; qui gli eventi vivono con la
//! finestra, nel kernel li salva l'app isolata. Cerca sta nel titolo (`SYS_CERCA`, record 10).
use super::iso;
use crate::app::*;
use crate::fs::{Fs, Id, Kind};
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_calendario::{days, Cal, K_CLICK, K_MENU, K_SYS, SYS_CERCA};

pub struct Calendar {
    pub c: Cal,
    /// File `.ics` da importare al prossimo disegno (lì c'è l'albero dei file).
    pending: Vec<Id>,
    /// Angolo dell'area, misure mandate, comandi e dichiarazione dell'ultimo disegno.
    at: (i32, i32),
    sent: iso::Misure,
    buf: Vec<u8>,
    d: iso::Decl,
    /// Eventi in arrivo già dati al sistema (`Req::Alarms`).
    told: Option<Vec<(u32, String)>>,
    demo: bool,
}

impl Calendar {
    pub fn new(file: Option<Id>) -> Calendar {
        let mut c = Calendar { c: Cal::new(), pending: file.into_iter().collect(), at: (0, 0), sent: Default::default(), buf: Vec::new(), d: iso::Decl::default(), told: None, demo: false };
        // Qui (computer di prova e ARM64) gli eventi vivono con la finestra: si parte dagli esempi.
        c.c.key(K_SYS | SYS_CERCA);
        c.sync();
        c
    }

    /// Dichiarazione del cuore (☰, verbi, riga in fondo), pronta prima del disegno.
    fn sync(&mut self) {
        self.c.declare(&mut self.buf);
        self.d = iso::decl(&self.buf);
    }

    /// Un messaggio al cuore: vero se lo usa.
    fn send(&mut self, k: u32) -> bool {
        let used = self.c.key(k).is_some();
        if used {
            self.sync();
        }
        used
    }
}

impl App for Calendar {
    fn kind(&self) -> AppKind {
        AppKind::Calendar
    }
    fn title(&self, _fs: &Fs) -> String {
        "Calendario".into()
    }
    fn size(&self) -> (i32, i32) {
        (920, 580)
    }
    fn typing(&self) -> bool {
        self.c.ed.is_some() || self.c.finding
    }
    fn give(&mut self, f: Id) -> bool {
        self.pending.push(f);
        true
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.sent.di(p, &th, r, &self.d, |k| _ = self.c.key(k));
        let t = cx.time;
        self.c.set_now(days(t.year as i32, t.month, t.day), (t.hour * 60 + t.min) as u16);
        if !core::mem::replace(&mut self.demo, true) {
            self.c.sample();
            self.sync();
        }
        for f in core::mem::take(&mut self.pending) {
            if let Some(Kind::Text(s)) = cx.fs.exists(f).then(|| &cx.fs.node(f).kind) {
                self.c.import(s);
            }
        }
        self.at = (r.x, r.y);
        self.c.paint(&mut self.buf);
        self.sent.disegna(p, &th, r, &self.buf, Some(&mut *cx.icons));
        self.sync();
        // Gli eventi in arrivo vanno al sistema: Foglio del giorno e avviso quando cominciano.
        if self.told.as_ref() != Some(&self.d.alarms) {
            self.told = Some(self.d.alarms.clone());
            cx.reqs.push(Req::Alarms(AppKind::Calendar, self.d.alarms.clone()));
        }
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
    fn wheel(&mut self, _cx: &mut Ctx, x: i32, _y: i32, d: i32) {
        self.send(iso::rotella(x - self.at.0, d));
    }
    /// Ctrl+lettera (Ctrl+N nuovo, Ctrl+T oggi), Alt+1..4 (le viste) e tasti F prima del
    /// sistema; Ctrl+W, Q e S restano al sistema.
    fn claims(&self, k: Key, m: Mods) -> bool {
        m.ctrl && !m.sup && !m.alt && !matches!(k, Key::Char('w' | 'q' | 's')) || m.alt && matches!(k, Key::Char('1'..='4')) || matches!(k, Key::F(_))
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
