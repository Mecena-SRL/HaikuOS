//! App: finestra del browser con eventi di input. Il trasporto di rete arriva dal sistema.

use crate::chrome::{self, Action, ChromeLayout};
use crate::faces::Faces;
use crate::surface::RgbSurface;
use crate::view::Painter;
use haiku_gui::Key;
use web::browser::Browser;
use web::http::{Client, Connector};

pub struct BrowserApp {
    pub browser: Browser,
    pub w: i32,
    pub h: i32,
    pub editing: bool,
    pub painter: Painter,
    pub faces: Faces,
}

/// Zoom della pagina: 1 a 480×272, 1,5 a 1280×800, 2 a 1920×1080.
pub fn page_zoom(u: i32) -> f32 {
    0.5 + 0.5 * u as f32
}

impl BrowserApp {
    pub fn new(w: i32, h: i32) -> Self {
        let l = chrome::layout(w, h, 1);
        let z = page_zoom(l.u);
        let vp = (l.content.w as f32 / z, l.content.h as f32 / z);
        Self { browser: Browser::new(vp), w, h, editing: false, painter: Painter::default(), faces: Faces::default() }
    }

    pub fn layout(&self) -> ChromeLayout {
        chrome::layout(self.w, self.h, self.browser.tabs.len())
    }

    fn zoom(&self) -> f32 {
        page_zoom(self.layout().u)
    }

    pub fn resize(&mut self, w: i32, h: i32) {
        self.w = w;
        self.h = h;
        let l = self.layout();
        let z = page_zoom(l.u);
        self.browser.resize((l.content.w as f32 / z, l.content.h as f32 / z), &self.faces);
    }

    /// Apre un indirizzo come se fosse digitato nella barra.
    pub fn open<C: Connector>(&mut self, client: &mut Client<C>, text: &str) {
        let i = self.browser.active;
        self.browser.tabs[i].address = alloc::string::String::from(text);
        self.browser.submit_address(client, &self.faces);
        self.editing = false;
    }

    pub fn click<C: Connector>(&mut self, client: &mut Client<C>, x: i32, y: i32) -> Option<Action> {
        let l = self.layout();
        let action = chrome::hit(&l, x, y)?;
        let m = &self.faces.clone();
        if action != Action::Address {
            self.editing = false;
        }
        match action {
            Action::Back => {
                self.browser.back(m);
            }
            Action::Forward => {
                self.browser.forward(m);
            }
            Action::Reload => self.browser.reload(client, m),
            Action::Address => {
                self.editing = true;
                let i = self.browser.active;
                self.browser.tabs[i].editing = true;
            }
            Action::Bookmark => {
                self.browser.toggle_bookmark();
            }
            Action::NewTab => {
                self.browser.new_tab();
                self.editing = true;
                self.resize(self.w, self.h);
            }
            Action::SelectTab(i) => {
                self.browser.select_tab(i);
                self.resize(self.w, self.h);
            }
            Action::CloseTab(i) => {
                self.browser.close_tab(i);
                self.resize(self.w, self.h);
            }
            Action::Content(cx, cy) => {
                let z = self.zoom();
                self.browser.click(client, m, cx as f32 / z, cy as f32 / z);
            }
        }
        Some(action)
    }

    /// Carattere digitato. In modifica: testo, Invio, Backspace, Esc. Fuori: spazio = pagina giù.
    pub fn char<C: Connector>(&mut self, client: &mut Client<C>, ch: char) {
        let i = self.browser.active;
        if self.editing {
            match ch {
                '\r' | '\n' => {
                    self.editing = false;
                    self.browser.submit_address(client, &self.faces);
                }
                '\u{8}' | '\u{7f}' => {
                    self.browser.tabs[i].address.pop();
                }
                '\u{1b}' => {
                    self.editing = false;
                    self.browser.relayout(&self.faces);
                }
                c if !c.is_control() => self.browser.tabs[i].address.push(c),
                _ => {}
            }
        } else if ch == ' ' {
            self.browser.page_down();
        }
    }

    /// Tasti di sistema: frecce e pagina su/giù scorrono, L/R vanno indietro/avanti.
    pub fn key(&mut self, k: Key) {
        let m = &self.faces.clone();
        let page_h = self.browser.viewport.1;
        match k {
            Key::Up => self.browser.scroll_by(-web::browser::SCROLL_LINE),
            Key::Down => self.browser.scroll_by(web::browser::SCROLL_LINE),
            Key::PgUp => self.browser.page_up(),
            Key::PgDn => self.browser.page_down(),
            Key::Home => self.browser.scroll_by(-1.0e9),
            Key::End => self.browser.scroll_by(1.0e9),
            Key::L => {
                self.browser.back(m);
            }
            Key::R => {
                self.browser.forward(m);
            }
            _ => {}
        }
        let _ = page_h;
    }

    pub fn wheel(&mut self, notches: i32) {
        self.browser.scroll_by(notches as f32 * web::browser::SCROLL_LINE);
    }

    pub fn draw(&mut self, s: &mut RgbSurface) {
        let l = self.layout();
        chrome::draw(s, &l, &self.browser, self.editing);
        if let Some(page) = &self.browser.tab().page {
            let images = self.browser.tab().current().map(|e| &e.images);
            self.painter.page(s, page, images, l.content, &self.browser.view(), page_zoom(l.u), 0.0);
        } else {
            s.ink = None;
            haiku_gui::render::Canvas::fill(s, l.content, haiku_gui::Tok::T1);
        }
    }
}
