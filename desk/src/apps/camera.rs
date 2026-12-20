//! Fotocamera (docs/fotocamera.md): lo stesso cuore delle altre forme (`haiku_fotocamera`,
//! `apps/fotocameracore`), disegnato a comandi (`iso::paint_cmds`). Qui il sensore è finto: le foto
//! e i video vanno in Immagini › Fotocamera come file della scrivania, e Foto li trova subito.
//! Le capacità sono quelle di un telefono moderno finché un driver non dice le sue.
use super::iso;
use crate::app::*;
use crate::art::Scene;
use crate::fs::{Fs, Kind};
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_fotocamera::{formati::Capacita, Evento, Fotocamera, K_CLICK, K_MENU, K_SYS};

pub struct Camera {
    pub c: Fotocamera,
    at: (i32, i32),
    sent: (Rect, i32),
    buf: Vec<u8>,
    d: iso::Decl,
}

impl Camera {
    pub fn new() -> Camera {
        Camera { c: Fotocamera::new(Capacita::TELEFONO), at: (0, 0), sent: (Rect::default(), 0), buf: Vec::new(), d: iso::Decl::default() }
    }

    fn sync(&mut self) {
        self.c.declare(&mut self.buf);
        self.d = iso::decl(&self.buf);
    }

    fn send(&mut self, k: u32) -> bool {
        let r = self.c.key(k).is_some();
        if r {
            self.sync();
        }
        r
    }

    /// Scatti e registrazioni diventano file in Immagini › Fotocamera.
    fn salva(&mut self, cx: &mut Ctx) {
        for e in core::mem::take(&mut self.c.eventi) {
            let (nome, kind, peso) = match e {
                Evento::Foto(n) => {
                    let (w, h) = if self.c.imp.ris.0 >= 3840 { (4032, 3024) } else { (2016, 1512) };
                    (n, Kind::Image { scene: Scene::Beach, seed: self.c.n, w, h, cap: 0 }, w as u64 * h as u64 / 4)
                }
                Evento::Fine(n, ms) => {
                    let secs = (ms / 1000).max(1);
                    (n, Kind::Video { scene: Scene::Beach, seed: self.c.n, secs, cap: 0, frames: 0 }, self.c.imp.bitrate() / 8 * secs as u64)
                }
                Evento::Inizio(_) => continue,
            };
            let pics = cx.fs.pictures;
            let dir = match cx.fs.lookup(pics, "Fotocamera") {
                Some(d) => d,
                None => cx.fs.mkdir(pics, "Fotocamera", cx.now_min),
            };
            let nome = cx.fs.free_name(dir, &nome);
            cx.fs.add(dir, &nome, kind, peso, cx.now_min);
        }
    }
}

impl App for Camera {
    fn kind(&self) -> AppKind {
        AppKind::Camera
    }
    fn title(&self, _fs: &Fs) -> String {
        "Fotocamera".into()
    }
    fn size(&self) -> (i32, i32) {
        (760, 480)
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        if self.sent != (r, th.fs) {
            self.sent = (r, th.fs);
            iso::metrics(p, &th, r).into_iter().for_each(|k| _ = self.c.key(k));
        }
        self.at = (r.x, r.y);
        self.c.paint(&mut self.buf);
        iso::paint_cmds(p, &th, r, &self.buf);
        self.sync();
    }
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        let changed = self.c.set_now(cx.now_ms);
        if !self.c.eventi.is_empty() {
            self.salva(cx);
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
    fn key(&mut self, _cx: &mut Ctx, k: Key, m: Mods) -> bool {
        iso::code(k, m).is_some_and(|c| c & K_SYS == 0 && self.send(c))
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
