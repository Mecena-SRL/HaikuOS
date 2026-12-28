//! Assistente: la finestra di chat dell'IA locale (docs/ia-locale.md). La conversazione è quella del
//! servizio (`crate::ia`), la stessa di `ia` nel Terminale.
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::ia::Passo;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::Weight;
use crate::ui::{a_capo, TextField};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Default)]
pub struct Assistente {
    campo: TextField,
    /// (mio, testo).
    pub detti: Vec<(bool, String)>,
    /// Riga di stato mentre risponde.
    stato: Option<String>,
    /// Righe scorse all'indietro dal fondo.
    su: i32,
}

impl Assistente {
    pub fn new() -> Assistente {
        Assistente::default()
    }

    fn manda(&mut self) {
        let t = String::from(self.campo.text.trim());
        if t.is_empty() || self.stato.is_some() {
            return;
        }
        self.campo.set("");
        self.su = 0;
        let r = crate::ia::chiedi(&t);
        self.detti.push((true, t));
        match r {
            Ok(()) => {
                self.detti.push((false, String::new()));
                self.stato = Some("…".into());
            }
            Err(e) => self.detti.push((false, crate::lang::tr(e).into())),
        }
    }
}

impl App for Assistente {
    fn kind(&self) -> AppKind {
        AppKind::Assistente
    }
    fn title(&self, _fs: &Fs) -> String {
        crate::lang::tr("Assistente").into()
    }
    fn size(&self) -> (i32, i32) {
        (460, 560)
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, focus: bool) {
        let th = cx.th;
        let (size, lh) = (th.fs_title, th.fs_title * 3 / 2);
        let campo = Rect::new(r.x + 12, r.b() - 52, r.w - 24, 40);
        // Le bolle dal fondo in su: le mie a destra col colore d'accento, le sue a sinistra.
        let mut y = campo.y - 12 + self.su * lh;
        let largo = r.w * 4 / 5;
        if let Some(s) = self.stato.as_ref().filter(|_| self.detti.last().is_some_and(|d| d.1.is_empty())) {
            y -= lh;
            p.text_fit(r.x + 16, y, th.fs_small, s, th.text2, r.w - 32, Weight::Regular);
        }
        for (mio, t) in self.detti.iter().rev().filter(|d| !d.1.is_empty()) {
            let righe: Vec<String> = t.lines().flat_map(|l| a_capo(p, size, l, largo - 24)).collect();
            let w = righe.iter().map(|l| p.text_w(size, l)).max().unwrap_or(0).min(largo - 24) + 24;
            let h = righe.len().max(1) as i32 * lh + 16;
            y -= h + 8;
            if y >= campo.y || y + h <= r.y {
                continue;
            }
            let x = if *mio { r.r() - 12 - w } else { r.x + 12 };
            let bolla = Rect::new(x, y, w, h);
            // Il pezzo che esce dal foglio non si disegna.
            if y >= r.y {
                p.rrect(bolla, 12, if *mio { th.sel_soft } else { th.control });
            }
            for (i, l) in righe.iter().enumerate() {
                let ry = y + 8 + i as i32 * lh;
                if ry >= r.y && ry + lh <= campo.y {
                    p.text_fit(x + 12, ry, size, l, th.text, w - 24, Weight::Regular);
                }
            }
        }
        if self.detti.is_empty() {
            let ciao = crate::lang::tr("Chiedimi qualcosa: resta tutto su questo computer.");
            p.text_fit(r.x + 16, r.y + 16, th.fs_small, ciao, th.text2, r.w - 32, Weight::Regular);
        }
        self.campo.draw(p, campo, focus, th);
        if let Some(s) = self.stato.as_ref().filter(|_| self.detti.last().is_some_and(|d| !d.1.is_empty())) {
            p.text_fit(r.x + 16, r.y + 4, th.fs_small, &format!("{s}  Esc"), th.text3, r.w - 32, Weight::Regular);
        }
    }
    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        self.su = (self.su - d.signum() * 3).max(0);
    }
    fn key(&mut self, _cx: &mut Ctx, k: Key, m: Mods) -> bool {
        match k {
            Key::Enter => self.manda(),
            Key::Esc if self.stato.is_some() => {
                crate::ia::ferma();
                self.stato = None;
                self.detti.pop_if(|d| !d.0 && d.1.is_empty());
            }
            Key::PgUp => self.su += 5,
            Key::PgDn => self.su = (self.su - 5).max(0),
            _ => return self.campo.key(k, m),
        }
        true
    }
    fn typing(&self) -> bool {
        true
    }
    fn tick(&mut self, _cx: &mut Ctx) -> bool {
        if self.stato.is_none() {
            return false;
        }
        let mut s = String::new();
        let esito = crate::ia::passo(&mut s);
        if let Some(d) = self.detti.last_mut() {
            d.1.push_str(&s);
        }
        match esito {
            Passo::Carica(q) => self.stato = Some(format!("Apro il modello… {q}%")),
            Passo::Scrive => self.stato = Some("…".into()),
            Passo::Finito => self.stato = None,
            Passo::Errore(e) => {
                self.stato = None;
                if let Some(d) = self.detti.last_mut() {
                    d.1.push_str(crate::lang::tr(e));
                }
            }
        }
        true
    }
}
