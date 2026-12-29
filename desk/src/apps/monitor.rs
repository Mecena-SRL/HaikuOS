//! Monitor attività (docs/monitor.md): lo stesso cuore dell'app isolata (`haiku_monitor`, `apps/monitorcore`), disegnato
//! a comandi. Le misure le chiede a `crate::misure` una volta al secondo; chiudere e fermare le fa la scrivania
//! (`Req::Finestra`). Nel kernel gira l'app isolata: qui serve alle anteprime e a chi non ha le app fuori.
use super::iso;
use crate::app::*;
use crate::fs::{Fs, Kind};
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_monitor::{Fai, Monitor as Core, K_CLICK, K_MENU};

pub struct Monitor {
    pub c: Core,
    at: (i32, i32),
    sent: iso::Misure,
    buf: Vec<u8>,
    d: iso::Decl,
}

impl Default for Monitor {
    fn default() -> Self {
        Monitor::new()
    }
}

impl Monitor {
    pub fn new() -> Monitor {
        let mut m = Monitor { c: Core::new(), at: (0, 0), sent: Default::default(), buf: Vec::new(), d: iso::Decl::default() };
        m.sync();
        m
    }

    fn sync(&mut self) {
        self.c.declare(&mut self.buf);
        self.d = iso::decl(&self.buf);
    }

    fn send(&mut self, cx: &mut Ctx, k: u32) -> bool {
        let suo = self.c.key(k).is_some();
        for f in core::mem::take(&mut self.c.fai) {
            esegui(cx, f);
        }
        if suo {
            self.sync();
        }
        suo
    }
}

/// Quel che il cuore chiede alla scrivania.
pub(super) fn esegui(cx: &mut Ctx, f: Fai) {
    match f {
        Fai::Chiudi(w) => cx.reqs.push(Req::Finestra(w, 0)),
        Fai::Ferma(w) => cx.reqs.push(Req::Finestra(w, 1)),
        Fai::Mostra(w) => cx.reqs.push(Req::Finestra(w, 2)),
        Fai::Salva(nome, testo) => {
            let nome = cx.fs.free_name(cx.fs.docs, &nome);
            let bene = cx.office_store.is_none_or(|w| w(&nome, testo.as_bytes(), false));
            if bene {
                let n = testo.len() as u64;
                cx.fs.add(cx.fs.docs, &nome, Kind::Text(testo), n, cx.now_min);
            }
            let body = if bene { alloc::format!("Pronto nei Documenti: {nome}") } else { "Non salvato: il disco non risponde.".into() };
            super::office_files::notify(cx, AppKind::Monitor, &body);
        }
    }
}

impl App for Monitor {
    fn kind(&self) -> AppKind {
        AppKind::Monitor
    }
    fn title(&self, _fs: &Fs) -> String {
        AppKind::Monitor.name().into()
    }
    fn size(&self) -> (i32, i32) {
        (1180, 740)
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.sent.di(p, &th, r, &self.d, |k| _ = self.c.key(k));
        self.at = (r.x, r.y);
        self.c.paint(&mut self.buf);
        let old = p.clip_to(r);
        self.sent.disegna(p, &th, r, &self.buf, Some(&mut *cx.icons));
        p.restore(old);
        self.sync();
    }
    fn tick(&mut self, _cx: &mut Ctx) -> bool {
        let muto = crate::misure::ganci().is_none() && self.c.foto.ora == 0;
        let nuova = crate::misure::testo().is_some_and(|t| self.c.leggi(&t)) || muto != core::mem::replace(&mut self.c.muto, muto);
        if nuova {
            self.sync();
        }
        nuova
    }
    fn status(&self) -> Option<&str> {
        Some(&self.d.status)
    }
    fn head(&self) -> Vec<MenuItem> {
        self.d.head.clone()
    }
    fn lati(&self) -> [Option<(u16, bool)>; 3] {
        self.d.lati
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        let (x, y) = ((x - self.at.0).clamp(0, 0xFFF) as u32, (y - self.at.1).clamp(0, 0xFFF) as u32);
        self.send(cx, K_CLICK | x << 12 | y);
    }
    fn wheel(&mut self, cx: &mut Ctx, x: i32, _y: i32, d: i32) {
        self.send(cx, iso::rotella(x - self.at.0, d));
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        self.sent.3.tasto(&self.d, k, m).is_some_and(|v| v.into_iter().fold(true, |_, c| self.send(cx, c)))
    }
    /// Alt+1…9 (le viste) prima del sistema.
    fn claims(&self, k: Key, m: Mods) -> bool {
        m.alt && !m.ctrl && !m.sup && matches!(k, Key::Char('1'..='9'))
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        self.d.menus.clone()
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        if let Some(id) = id.checked_sub(iso::APP_IDS) {
            self.send(cx, K_MENU | id as u32);
        }
    }
}
