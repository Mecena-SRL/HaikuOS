//! La tastiera sullo schermo, per chi ha solo le dita: compare quando un dito tocca un posto in cui si scrive,
//! se ne va quando non si scrive più, col suo tasto, o appena arriva un tasto vero. I tasti sono di
//! `keyboard.rs`; quello che si batte arriva a `Desk::key`, come da una tastiera qualunque.
use super::*;
use crate::keyboard::{Action, Form, Keyboard, Out, Placed, MAX_KEYS};

/// Il dito del mouse e dei puntatori assoluti: gli schermi a tocco non arrivano a questo numero.
pub(super) const MOUSE: u8 = 255;
/// Canc tenuto: da quando ripete e ogni quanto.
const RIPETE: u32 = 450;
const OGNI: u32 = 60;

pub(super) struct Tastiera {
    k: Keyboard,
    /// Tasti giù: dito, tasto, prossima ripetizione.
    giu: Vec<(u8, Action, u32)>,
    /// Aperta da un campo dell'app (`App::campi`): il foglio, che resta quello finché il campo c'è.
    campo: Option<u32>,
    /// Foglio stretto per restare sopra i tasti: com'era e come l'abbiamo messo.
    foglio: Option<(u32, Rect, Rect)>,
}

impl Desk {
    /// Dove sta la tastiera, se è aperta.
    pub(super) fn tasti_area(&self) -> Option<Rect> {
        self.tastiera.as_ref()?;
        let h = (self.h * 42 / 100).min(330);
        Some(Rect::new(0, self.h - h, self.w, h))
    }

    fn tasti_dentro(&self) -> Option<Rect> {
        self.tasti_area().map(|r| r.inset_xy(8, 8))
    }

    /// Un dito ha toccato (x, y): se lì si scrive, servono i tasti.
    pub(super) fn tasti_serve(&mut self, x: i32, y: i32) {
        if self.tastiera.is_some() || self.forma == Forma::Tastierino {
            return;
        }
        // Un campo dichiarato dall'app: quelle isolate non sempre dicono che ci si scrive (`typing`).
        let campo = self.top_index().filter(|_| self.overlay == Overlay::None).filter(|&i| self.wins[i].app.campi().iter().any(|c| c.sotto(x, y))).map(|i| self.wins[i].id);
        let si = campo.is_some() || match self.overlay {
            Overlay::Lock => self.blocco_campo().is_some_and(|r| r.contains(x, y)),
            // Chiede solo una password: serve per forza.
            Overlay::Admin => true,
            Overlay::None => self.top_index().is_some_and(|i| {
                let w = &self.wins[i];
                w.frame.contains(x, y) && (w.cerca || w.app.typing() && y >= w.frame.y + self.top_h(i))
            }),
            _ => self.campo_di_sistema().is_some_and(|c| c.sotto(x, y)),
        };
        if si {
            self.tastiera = Some(Tastiera { k: Keyboard::new(if self.w < 500 { Form::Phone } else { Form::Tablet }), giu: Vec::new(), campo, foglio: None });
            self.tasti_foglio();
            self.scene_ok = false;
        }
    }

    /// Chiude la tastiera e rimette il foglio com'era, se nessuno l'ha spostato.
    pub(super) fn tasti_via(&mut self) {
        let Some(v) = self.tastiera.take() else { return };
        self.scene_ok = false;
        self.foglio_torna(v.foglio);
    }

    fn foglio_torna(&mut self, f: Option<(u32, Rect, Rect)>) {
        if let Some((id, prima, ora)) = f {
            if let Some(w) = self.wins.iter_mut().find(|w| w.id == id && w.frame == ora) {
                w.frame = prima;
            }
        }
    }

    /// Il foglio davanti sta sopra i tasti: sale, e se non basta si accorcia.
    fn tasti_foglio(&mut self) {
        let Some(area) = self.tasti_area() else { return };
        let top = self.top_index().filter(|_| matches!(self.overlay, Overlay::None | Overlay::Admin));
        let id = top.map(|i| self.wins[i].id);
        let Some(v) = &mut self.tastiera else { return };
        if v.foglio.map(|f| f.0) == id {
            return;
        }
        let prima = v.foglio.take();
        self.foglio_torna(prima);
        let Some(i) = top.filter(|&i| !self.wins[i].full && self.wins[i].anim.is_none()) else { return };
        let (f, su, fine) = (self.wins[i].frame, self.th.bar_h + 4, area.y - 4);
        let mut r = f;
        if f.b() > fine {
            if !self.wins[i].app.rigida() {
                r.h = f.h.min(fine - su);
            }
            r.y = (fine - r.h).max(su).min(f.y);
            self.wins[i].frame = r;
            self.scene_ok = false;
        }
        if let Some(v) = &mut self.tastiera {
            v.foglio = Some((self.wins[i].id, f, r));
        }
    }

    /// Un dito (o il mouse) giù in (x, y). Vero se era sulla tastiera.
    pub(super) fn tasti_giu(&mut self, id: u8, x: i32, y: i32) -> bool {
        let (Some(area), Some(q)) = (self.tasti_area(), self.tasti_dentro()) else { return false };
        if !area.contains(x, y) {
            return false;
        }
        self.scene_ok = false;
        let Some(v) = &mut self.tastiera else { return true };
        if let Some(a) = v.k.hit(q, x, y) {
            v.giu.push((id, a, self.now.wrapping_add(RIPETE)));
            let o = v.k.press(a);
            self.tasti_batti(o);
        }
        true
    }

    /// Quel dito si è alzato. Vero se teneva un tasto.
    pub(super) fn tasti_su(&mut self, id: u8) -> bool {
        let Some(v) = &mut self.tastiera else { return false };
        let n = v.giu.len();
        v.giu.retain(|g| g.0 != id);
        let si = v.giu.len() != n;
        self.scene_ok &= !si;
        si
    }

    fn tasti_batti(&mut self, o: Out) {
        let k = match o {
            Out::Text(c) => Key::Char(c),
            Out::Del => Key::Backspace,
            Out::Enter => Key::Enter,
            // La domanda della password non ha altri tasti per dire di no.
            Out::Hide if self.overlay == Overlay::Admin => Key::Esc,
            Out::Hide => return self.tasti_via(),
            Out::Nothing => return,
        };
        self.key(k, Mods::NONE);
    }

    /// Ogni giro: Canc tenuto ripete; dove non si scrive più la tastiera se ne va.
    pub(super) fn tasti_tick(&mut self) {
        let Some(v) = &mut self.tastiera else { return };
        let now = self.now;
        let ripeti = v.giu.iter_mut().find(|g| g.1 == Action::Del && now.wrapping_sub(g.2) as i32 >= 0);
        if let Some(g) = ripeti {
            g.2 = now.wrapping_add(OGNI);
            self.tasti_batti(Out::Del);
        }
        let suo = self.tastiera.as_ref().and_then(|v| v.campo);
        let suo = self.overlay == Overlay::None && suo.is_some() && self.top_index().is_some_and(|i| Some(self.wins[i].id) == suo && !self.wins[i].app.campi().is_empty());
        let campo = suo || self.campo_di_sistema().is_some();
        if !campo && !self.scrive() || self.overlay == Overlay::Lock && self.blocco_campo().is_none() {
            return self.tasti_via();
        }
        self.tasti_foglio();
    }

    pub(super) fn paint_tasti(&mut self, p: &mut Painter) {
        let (Some(area), Some(q)) = (self.tasti_area(), self.tasti_dentro()) else { return };
        let Some(v) = &self.tastiera else { return };
        let th = self.th;
        p.fill(area, th.window);
        p.fill(Rect::new(area.x, area.y, area.w, 1), th.sep);
        let mut t = [Placed { r: Rect::default(), a: Action::Blank }; MAX_KEYS];
        let n = v.k.place(q, &mut t);
        for k in t[..n].iter().filter(|k| k.a != Action::Blank) {
            let acceso = k.a == Action::Shift && (v.k.shift || v.k.caps) || k.a == Action::Enter;
            let (fondo, ink) = match () {
                _ if v.giu.iter().any(|g| g.1 == k.a) => (th.sel_soft, th.text),
                _ if acceso => (th.accent, th.on(th.accent)),
                _ => (th.field, th.text),
            };
            p.rrect(k.r, 8, fondo);
            p.stroke(k.r, 8, 1, th.sep);
            let mut b = [0; 4];
            let lettera = matches!(k.a, Action::Char(_));
            let s = match k.a {
                Action::Shift if v.k.caps => "⇪",
                Action::Shift => "⇧",
                Action::Hide if self.overlay == Overlay::Admin => "Annulla",
                Action::Hide => "Chiudi",
                a => v.k.caption(a, &mut b),
            };
            p.text_center(k.r, if lettera { th.fs * 3 / 2 } else { th.fs }, s, ink, Weight::Regular);
        }
    }

    /// Per i test e le anteprime: dove sta un tasto, se la tastiera è aperta e lo mostra.
    pub fn tasto_schermo(&self, a: Action) -> Option<Rect> {
        let mut t = [Placed { r: Rect::default(), a: Action::Blank }; MAX_KEYS];
        let n = self.tastiera.as_ref()?.k.place(self.tasti_dentro()?, &mut t);
        t[..n].iter().find(|k| k.a == a).map(|k| k.r)
    }

    /// Per i test: la capsula della password sullo schermo di blocco.
    pub fn campo_password(&self) -> Option<Rect> {
        self.blocco_campo()
    }
}
