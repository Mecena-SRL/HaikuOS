//! App: finestra del browser con eventi di input. Il trasporto di rete arriva dal sistema.

use crate::chrome::{self, Action, ChromeLayout};
use crate::faces::UI;
use crate::surface::RgbSurface;
use crate::view::Painter;
use alloc::string::String;
use web::browser::Browser;
use web::host::input::{Act, Mods};
use web::http::{Client, Connector};

/// Px CSS per uno scatto della rotella.
const NOTCH: f64 = 40.0;

pub struct BrowserApp {
    pub browser: Browser,
    pub w: i32,
    pub h: i32,
    pub painter: Painter,
}

/// Zoom della pagina: 1 a 480×272, 1,5 a 1280×800, 2 a 1920×1080.
pub fn page_zoom(u: i32) -> f32 {
    0.5 + 0.5 * u as f32
}

impl BrowserApp {
    pub fn new(w: i32, h: i32) -> Self {
        let mut a = Self { browser: Browser::new((0.0, 0.0), &UI), w, h, painter: Painter::default() };
        a.resize(w, h);
        a
    }

    pub fn layout(&self) -> ChromeLayout {
        chrome::layout(self.w, self.h, self.browser.tabs.len())
    }

    pub fn resize(&mut self, w: i32, h: i32) {
        (self.w, self.h) = (w, h);
        let l = self.layout();
        let z = page_zoom(l.u);
        self.browser.viewport = (l.content.w as f32 / z, l.content.h as f32 / z);
    }

    /// Apre un indirizzo come se fosse digitato nella barra.
    pub fn open<C: Connector>(&mut self, client: &mut Client<C>, text: &str) {
        let i = self.browser.active;
        let t = &mut self.browser.tabs[i];
        (t.address, t.editing) = (text.into(), false);
        self.browser.submit_address(client);
    }

    /// Passa il tempo: rete, script, animazioni. Vero se c'è da ridisegnare.
    pub fn tick<C: Connector>(&mut self, client: &mut Client<C>, now: f64) -> bool {
        self.browser.tick(client, now)
    }

    /// Dalla finestra alla pagina.
    fn at(&self, x: i32, y: i32) -> (f64, f64) {
        let l = self.layout();
        let z = page_zoom(l.u) as f64;
        ((x - l.content.x) as f64 / z, (y - l.content.y) as f64 / z)
    }

    pub fn hover(&mut self, x: i32, y: i32, m: Mods) {
        let (x, y) = self.at(x, y);
        self.browser.input(Act::Move(x, y), m);
    }

    pub fn up(&mut self, x: i32, y: i32, m: Mods) {
        let (x, y) = self.at(x, y);
        self.browser.input(Act::Up(x, y, 0), m);
    }

    pub fn wheel(&mut self, x: i32, y: i32, notches: i32) {
        let (x, y) = self.at(x, y);
        self.browser.input(Act::Wheel(x, y, 0.0, notches as f64 * NOTCH), Mods::default());
    }

    pub fn down<C: Connector>(&mut self, client: &mut Client<C>, x: i32, y: i32, m: Mods) -> Option<Action> {
        let action = chrome::hit(&self.layout(), x, y)?;
        let i = self.browser.active;
        self.browser.tabs[i].editing = action == Action::Address;
        match action {
            Action::Back => drop(self.browser.back(client)),
            Action::Forward => drop(self.browser.forward(client)),
            Action::Reload => self.browser.reload(client),
            Action::Address => {}
            Action::Bookmark => drop(self.browser.toggle_bookmark()),
            Action::NewTab => {
                let i = self.browser.new_tab();
                self.browser.tabs[i].editing = true;
            }
            Action::SelectTab(i) => self.browser.select_tab(i),
            Action::CloseTab(i) => self.browser.close_tab(i),
            Action::Content(..) => {
                let (x, y) = self.at(x, y);
                self.browser.input(Act::Down(x, y, 0), m);
            }
        }
        Some(action)
    }

    /// Un tasto, col nome di `KeyboardEvent.key`: alla barra se ci si scrive, se no alla pagina.
    pub fn key<C: Connector>(&mut self, client: &mut Client<C>, k: &str, m: Mods) -> bool {
        let i = self.browser.active;
        let t = &mut self.browser.tabs[i];
        match k {
            "BrowserBack" => return self.browser.back(client),
            "BrowserForward" => return self.browser.forward(client),
            _ if !t.editing => return self.browser.input(Act::Key(k), m),
            "Enter" => {
                t.editing = false;
                self.browser.submit_address(client);
            }
            "Backspace" => drop(t.address.pop()),
            "Escape" => {
                t.editing = false;
                t.address = t.current().map_or(String::new(), |e| e.url.clone());
            }
            _ if k.chars().count() == 1 => t.address.push_str(k),
            _ => return false,
        }
        true
    }

    pub fn draw(&mut self, s: &mut RgbSurface) {
        let l = self.layout();
        chrome::draw(s, &l, &self.browser);
        if let Some((it, page)) = self.browser.page().zip(self.browser.layout()) {
            self.painter.page(s, page, Some(&it.host.show.images), l.content, &self.browser.view(), page_zoom(l.u));
        } else {
            s.ink = None;
            haiku_gui::render::Canvas::fill(s, l.content, haiku_gui::Tok::T1);
        }
    }
}
