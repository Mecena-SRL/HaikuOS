//! Browser della scrivania: la finestra ospita `haiku-browser` (motore `web`, schede, barra degli
//! indirizzi). La rete arriva dal kernel con `set_net`; senza rete restano le pagine interne
//! (`about:home`, cronologia) e un errore chiaro per gli indirizzi esterni.
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::{Bitmap, Painter};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec;
use core::sync::atomic::{AtomicPtr, Ordering};
use haiku_browser::app::BrowserApp;
use haiku_browser::surface::RgbSurface;
use haiku_gui::Key as GKey;
use web::http::{Client, Connector, HttpError, Stream};

/// Apre una connessione (host, porta, tls). Fornita dal kernel.
pub type NetFn = fn(&str, u16, bool) -> Result<Box<dyn Stream>, HttpError>;

static NET: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());

/// Collega la rete del sistema a tutti i browser aperti dopo questa chiamata.
pub fn set_net(f: NetFn) {
    NET.store(f as *mut (), Ordering::Relaxed);
}

pub struct Net;

impl Connector for Net {
    fn connect(&mut self, host: &str, port: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError> {
        let p = NET.load(Ordering::Relaxed);
        if p.is_null() {
            return Err(HttpError::Transport("rete non disponibile".into()));
        }
        // SAFETY: `p` arriva solo da `set_net`, che vi scrive un `NetFn`.
        let f: NetFn = unsafe { core::mem::transmute::<*mut (), NetFn>(p) };
        f(host, port, tls)
    }
}

pub struct Web {
    pub app: BrowserApp,
    client: Client<Net>,
    shot: Bitmap,
    /// Origine dell'area disegnata: i clic arrivano in coordinate della scrivania.
    org: (i32, i32),
}

impl Web {
    pub fn new() -> Web {
        let mut w = Web { app: BrowserApp::new(720, 520), client: Client::new(Net), shot: Bitmap { w: 0, h: 0, px: vec![] }, org: (0, 0) };
        w.app.open(&mut w.client, "about:home");
        w
    }

    /// Apre un indirizzo come se fosse scritto nella barra.
    pub fn go(&mut self, url: &str) {
        self.app.open(&mut self.client, url);
    }

    pub fn page_text(&self) -> String {
        self.app.browser.tab().address.clone()
    }
}

impl App for Web {
    fn kind(&self) -> AppKind {
        AppKind::Browser
    }
    fn title(&self, _fs: &Fs) -> String {
        String::new()
    }
    fn size(&self) -> (i32, i32) {
        (900, 620)
    }
    fn min_size(&self) -> (i32, i32) {
        (480, 300)
    }
    fn draw(&mut self, _cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        if r.w <= 0 || r.h <= 0 {
            return;
        }
        self.org = (r.x, r.y);
        if (self.app.w, self.app.h) != (r.w, r.h) {
            self.app.resize(r.w, r.h);
        }
        let n = (r.w * r.h) as usize;
        self.shot.px.resize(n, 0);
        (self.shot.w, self.shot.h) = (r.w, r.h);
        {
            let mut s = RgbSurface::new(&mut self.shot.px, r.w, r.h);
            self.app.draw(&mut s);
        }
        for px in self.shot.px.iter_mut() {
            *px |= 0xFF00_0000;
        }
        p.image(&self.shot, r, 0);
    }
    fn down(&mut self, _cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        self.app.click(&mut self.client, x - self.org.0, y - self.org.1);
    }
    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        self.app.wheel(-d);
    }
    fn key(&mut self, _cx: &mut Ctx, k: Key, m: Mods) -> bool {
        let c = &mut self.client;
        match k {
            Key::Char('l') | Key::Char('L') if m.cmd() => {
                let l = self.app.layout();
                self.app.click(c, l.address.x + 2, l.address.y + 2);
            }
            Key::Char('[') if m.cmd() => self.app.key(GKey::L),
            Key::Char(']') if m.cmd() => self.app.key(GKey::R),
            Key::Char(ch) if !m.cmd() => self.app.char(c, ch),
            Key::Enter => self.app.char(c, '\r'),
            Key::Backspace => self.app.char(c, '\u{8}'),
            Key::Esc => self.app.char(c, '\u{1b}'),
            Key::Up => self.app.key(GKey::Up),
            Key::Down => self.app.key(GKey::Down),
            Key::PgUp => self.app.key(GKey::PgUp),
            Key::PgDn => self.app.key(GKey::PgDn),
            Key::Home => self.app.key(GKey::Home),
            Key::End => self.app.key(GKey::End),
            _ => return false,
        }
        true
    }
}
