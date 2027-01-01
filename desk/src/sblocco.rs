//! La password dei dischi cifrati, chiesta all'avvio prima che la scrivania esista (docs/kintsugi.md §10): i dischi
//! sono chiusi, quindi niente sfondo, niente nomi, niente preferenze; solo il logo, una capsula e due righe.
//! Va con la tastiera, col mouse e col dito (tastiera sullo schermo).
use crate::geom::*;
use crate::icons::{draw_logo, draw_sym, Icons, Sym};
use crate::input::{Dito, Event, Key, Mods};
use crate::keyboard::{Action, Form, Keyboard, Out, Placed, MAX_KEYS};
use crate::lang::say;
use crate::paint::Painter;
use crate::text::{Fonts, Weight};
use crate::theme::Theme;
use crate::ui::TextField;
use alloc::string::String;
use alloc::vec::Vec;

/// Che cosa ha deciso chi è davanti.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Scelta {
    /// Provare questa password (o chiave di recupero).
    Prova(String),
    /// Avviare senza i dischi cifrati.
    Senza,
    Spegni,
}

/// Quel che è scritto sotto la capsula.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stato {
    Attesa,
    /// La chiave si sta calcolando.
    Controllo,
    Sbagliata,
}

/// I byte in chiaro lasciati sul disco per questa schermata: la lingua. Niente che dica di chi è.
pub fn indizio() -> [u8; 3] {
    [1, crate::lang::get() as u8, 0]
}

/// Rimette la lingua dell'indizio.
pub fn leggi_indizio(b: &[u8]) {
    if b.len() >= 2 && b[0] == 1 {
        crate::lang::load(if b[1] == crate::lang::Lang::En as u8 { "en" } else { "it" });
    }
}

pub struct Sblocco {
    w: i32,
    h: i32,
    scale: i32,
    pub campo: TextField,
    pub stato: Stato,
    /// Non il disco: la casa di questa persona, su dischi rovinati da cui si salvano i file.
    pub casa: Option<String>,
    mostra: bool,
    tasti: Option<Keyboard>,
    mouse: Option<(i32, i32)>,
    giu: bool,
    fonts: Fonts,
    icons: Icons,
    th: Theme,
}

struct Posti {
    logo: Rect,
    titolo: Rect,
    campo: Rect,
    occhio: Rect,
    entra: Rect,
    sotto: Rect,
    senza: Rect,
    spegni: Rect,
    tasti: Rect,
}

impl Sblocco {
    /// `w`, `h` in pixel; `scale` 256 = 1.
    pub fn new(w: i32, h: i32, scale: i32) -> Sblocco {
        let (lw, lh) = (w * 256 / scale, h * 256 / scale);
        let cfg = crate::config::Config { mode: crate::config::Mode::Dark, ..crate::config::Config::from_configurator() };
        Sblocco { w: lw, h: lh, scale, campo: TextField::default(), stato: Stato::Attesa, casa: None, mostra: false, tasti: None, mouse: None, giu: false, fonts: Fonts::new(), icons: Icons::new(), th: Theme::new(&cfg, 22, lh) }
    }

    fn posti(&self) -> Posti {
        let (w, h, fs) = (self.w, self.h, self.th.fs);
        // La tastiera sullo schermo prende la metà di sotto; il resto si stringe sopra.
        let kh = if self.tasti.is_some() { (h * 45 / 100).min(300) } else { 0 };
        let tasti = Rect::new(6, h - kh, w - 12, kh - 6);
        let alto = h - kh;
        let eh = if alto < 300 { 30 } else { 38 };
        let k = if alto < 220 { 0 } else { (alto / 5).clamp(40, 140) };
        let cw = 320.min(w - 32);
        let tot = k + 14 + fs * 2 + 10 + eh + 8 + fs * 2;
        let y = ((alto - tot - fs * 3) / 2).max(6);
        let logo = Rect::new((w - k) / 2, y, k, k);
        let titolo = Rect::new(8, logo.b() + 14, w - 16, fs * 2);
        let campo = Rect::new((w - cw) / 2, titolo.b() + 10, cw, eh);
        let entra = Rect::new(campo.r() - eh + 4, campo.y + 4, eh - 8, eh - 8);
        let occhio = Rect::new(entra.x - eh + 6, entra.y, eh - 8, eh - 8);
        let sotto = Rect::new(8, campo.b() + 8, w - 16, fs * 2);
        let bw = 190.min((w - 24) / 2);
        let by = alto - fs * 2 - (alto / 24).max(6);
        Posti { logo, titolo, campo, occhio, entra, sotto, senza: Rect::new(w / 2 - bw - 4, by, bw, fs * 2), spegni: Rect::new(w / 2 + 4, by, bw, fs * 2), tasti }
    }

    /// La password non è quella: si riscrive.
    pub fn sbagliata(&mut self) {
        self.stato = Stato::Sbagliata;
        self.vuota();
    }

    fn vuota(&mut self) {
        // SAFETY: gli zeri sono testo valido; la password non resta in memoria.
        unsafe { self.campo.text.as_bytes_mut() }.fill(0);
        self.campo = TextField::default();
    }

    fn prova(&mut self) -> Option<Scelta> {
        if self.campo.text.is_empty() {
            return None;
        }
        self.stato = Stato::Controllo;
        Some(Scelta::Prova(self.campo.text.clone()))
    }

    fn scrivi(&mut self, k: Key, m: Mods) {
        if self.campo.key(k, m) && self.stato == Stato::Sbagliata {
            self.stato = Stato::Attesa;
        }
    }

    pub fn evento(&mut self, e: Event) -> Option<Scelta> {
        match e {
            Event::Key(Key::Enter, _) => return self.prova(),
            Event::Key(Key::Esc, _) => return Some(Scelta::Senza),
            Event::Key(Key::Tab, _) => self.mostra = !self.mostra,
            Event::Key(k, m) => self.scrivi(k, m),
            Event::Motion(dx, dy) => {
                let (x, y) = self.mouse.unwrap_or((self.w / 2, self.h * 3 / 4));
                self.mouse = Some(((x + dx).clamp(0, self.w - 1), (y + dy).clamp(0, self.h - 1)));
            }
            Event::Button { left, .. } => {
                let prima = core::mem::replace(&mut self.giu, left);
                if let Some((x, y)) = self.mouse.filter(|_| left && !prima) {
                    return self.premi(x, y);
                }
            }
            _ => {}
        }
        None
    }

    pub fn dito(&mut self, e: Dito) -> Option<Scelta> {
        let Dito::Giu(_, x, y) = e else { return None };
        self.mouse = None;
        let (x, y) = (x as i32 * self.w / 65536, y as i32 * self.h / 65536);
        let r = self.premi(x, y);
        // Chi tocca lo schermo può non avere altri tasti.
        if r.is_none() && self.tasti.is_none() && self.posti().campo.contains(x, y) {
            self.tasti = Some(Keyboard::new(if self.w < 500 { Form::Phone } else { Form::Tablet }));
        }
        r
    }

    fn premi(&mut self, x: i32, y: i32) -> Option<Scelta> {
        let p = self.posti();
        if let Some(k) = self.tasti.as_mut().filter(|_| p.tasti.contains(x, y)) {
            match k.hit(p.tasti, x, y).map(|a| k.press(a)) {
                Some(Out::Text(c)) => self.scrivi(Key::Char(c), Mods::NONE),
                Some(Out::Del) => self.scrivi(Key::Backspace, Mods::NONE),
                Some(Out::Enter) => return self.prova(),
                Some(Out::Hide) => self.tasti = None,
                _ => {}
            }
            return None;
        }
        if p.entra.contains(x, y) {
            return self.prova();
        }
        if p.occhio.contains(x, y) {
            self.mostra = !self.mostra;
        } else if p.campo.contains(x, y) {
            self.campo.premi(x, y, false, 1);
        } else if p.senza.contains(x, y) {
            return Some(Scelta::Senza);
        } else if p.spegni.contains(x, y) {
            return Some(Scelta::Spegni);
        }
        None
    }

    /// Dove sta il campo, l'occhio, il tasto per entrare, «senza», «spegni» (per le prove).
    pub fn zone(&self) -> [Rect; 5] {
        let p = self.posti();
        [p.campo, p.occhio, p.entra, p.senza, p.spegni]
    }

    pub fn disegna(&mut self, buf: &mut [u32], w: i32, h: i32, stride: usize) {
        let z = self.posti();
        let th = self.th;
        let mut p = Painter::new(buf, w, h, stride, self.scale, Some(&mut self.fonts));
        let bianco = rgb(0xF4EFE6);
        p.rrect_grad(Rect::new(0, 0, self.w, self.h), 0, rgb(0x0E1424), rgb(0x1B2A4A));
        if z.logo.w > 0 {
            p.shadow(z.logo, z.logo.w * 23 / 100, z.logo.w / 6, z.logo.w / 20, rgba(0, 140));
            draw_logo(&mut p, z.logo, true);
        }
        let titolo = match &self.casa {
            Some(n) => alloc::format!("{} {n}", say("Per recuperare i file di", "To recover the files of")),
            None => say("Questo computer è cifrato", "This computer is encrypted").into(),
        };
        let campo = if self.casa.is_some() { say("La sua password", "Their password") } else { say("Password del disco", "Disk password") };
        let senza = if self.casa.is_some() { say("Salta", "Skip") } else { say("Avvia senza i miei dati", "Start without my data") };
        p.text_center(z.titolo, th.fs * 5 / 4, &titolo, bianco, Weight::Bold);
        let attende = self.stato == Stato::Controllo;
        // La scritta finisce prima dei due tondi.
        p.rrect(z.campo, z.campo.h / 2, th.field);
        p.stroke(z.campo, z.campo.h / 2, 2, if self.stato == Stato::Sbagliata { th.red } else { th.accent });
        let pad = z.campo.h * 2 / 5;
        self.campo.fisso = self.mostra;
        self.campo.scrivi(&mut p, z.campo, (z.campo.x + pad, z.occhio.x - z.campo.x - pad - 4), campo, !self.mostra, !attende, &th);
        draw_sym(&mut p, &mut self.icons, Sym::Eye, z.occhio.centered(15, 15), if self.mostra { th.accent } else { th.text3 });
        if !self.campo.text.is_empty() {
            p.circle(z.entra.cx(), z.entra.cy(), z.entra.h / 2, if attende { th.text3 } else { th.accent });
            draw_sym(&mut p, &mut self.icons, Sym::Forward, z.entra.centered(12, 12), th.on(th.accent));
        }
        let (t, c) = match self.stato {
            Stato::Attesa => (say("O la chiave di recupero, se l'hai dimenticata", "Or the recovery key, if you forgot it"), rgba(0xF4EFE6, 170)),
            Stato::Controllo => (say("Controllo…", "Checking…"), rgba(0xF4EFE6, 220)),
            Stato::Sbagliata => (say("Password sbagliata: riprova", "Wrong password: try again"), rgb(0xFF9A84)),
        };
        p.text_center(z.sotto, th.fs, t, c, Weight::Regular);
        for (r, t) in [(z.senza, senza), (z.spegni, say("Spegni", "Shut down"))] {
            let sopra = self.mouse.is_some_and(|m| r.contains(m.0, m.1));
            p.rrect(r, r.h / 2, rgba(0xFFFFFF, if sopra { 44 } else { 22 }));
            p.text_center(r, th.fs, t, bianco, Weight::Regular);
        }
        if let Some(k) = &self.tasti {
            let mut v = [Placed { r: Rect::default(), a: Action::Blank }; MAX_KEYS];
            let n = k.place(z.tasti, &mut v);
            let v: Vec<Placed> = v[..n].iter().copied().filter(|q| q.a != Action::Blank).collect();
            for q in v {
                let mut b = [0; 4];
                let su = q.a == Action::Shift && (k.shift || k.caps);
                p.rrect(q.r, 6, if su { th.accent } else { rgba(0xFFFFFF, 34) });
                p.text_center(q.r, th.fs * 5 / 4, k.caption(q.a, &mut b), bianco, Weight::Regular);
            }
        }
        if let Some((x, y)) = self.mouse {
            // Un puntatore semplice: quello della scrivania arriva con lei.
            p.circle(x, y, 6, rgba(0, 120));
            p.circle(x, y, 4, bianco);
        }
    }
}

impl Drop for Sblocco {
    fn drop(&mut self) {
        self.vuota();
    }
}
