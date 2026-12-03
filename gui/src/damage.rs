//! Cosa ridisegnare nel prossimo fotogramma, con il compositore (`compose.rs`):
//! - `Compose(r)`: le superfici sono già giuste, basta ricomporre lo schermo nel rettangolo `r`
//!   (puntatore che si muove, finestra trascinata, apertura animata);
//! - `Full`: qualche contenuto è cambiato (tasto, clic, orologio...): si ridisegnano sfondo e
//!   finestre nelle loro superfici e si ricompone tutto.
//!
//! Il chiamante segnala gli eventi; `take` dà il piano e azzera. Coordinate logiche.
use crate::layout::Rect;
use crate::shell::Shell;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Repaint {
    None,
    Full,
    Compose(Rect),
    /// Solo il contenuto della finestra dell'app è cambiato: si ridisegna la sua superficie e
    /// si ricompone il rettangolo (che comprende la finestra).
    Window(u8, Rect),
}

/// Firma di tutto ciò che sta fuori dal contenuto delle finestre: finestre (app, cornice, stato,
/// ordine), tema, fuoco, menu, banner, icona scelta, orologio, titoli dinamici. Se non cambia
/// dopo un tasto, è cambiato solo il contenuto della finestra attiva.
pub fn layout_sig(s: &Shell) -> u64 {
    // FNV-1a su pochi campi: nessuna allocazione.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |v: u64| {
        for b in v.to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100_0000_01b3);
        }
    };
    for i in 0..s.wm.len() {
        if let Some(w) = s.wm.get(i) {
            let f = w.frame;
            mix(w.app as u64 | (w.min as u64) << 8 | (w.max as u64) << 9);
            mix(((f.x as u64) << 48) ^ ((f.y as u64) << 32) ^ ((f.w as u64) << 16) ^ f.h as u64);
            let mut tb = [0u8; 48];
            for (k, b) in s.title(i, &mut tb).bytes().enumerate() {
                mix((k as u64) << 8 | b as u64);
            }
        }
    }
    mix(s.wm.len() as u64);
    mix(s.theme as u64 | (s.desk as u64) << 8 | (s.menu as u64) << 9 | (s.amenu.is_some() as u64) << 10);
    mix(s.sel as u64 | (s.qlen as u64) << 16 | (s.msel as u64) << 32);
    mix(s.notice().len() as u64);
    for &b in &s.clock {
        mix(b as u64);
    }
    h
}

/// Rettangolo occupato dal puntatore disegnato in (x, y) (`render::pointer`), con margine.
pub fn pointer_rect(x: i32, y: i32) -> Rect {
    Rect::new(x - 1, y - 1, 12, 14)
}

/// Unione (rettangolo che contiene entrambi).
pub fn union(a: Rect, b: Rect) -> Rect {
    let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
    let (x1, y1) = ((a.x + a.w).max(b.x + b.w), (a.y + a.h).max(b.y + b.h));
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

/// Ombra della finestra: 2 punti in basso a destra (`compose::scene`).
const SHADOW: i32 = 2;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Damage {
    full: bool,
    area: Option<Rect>,
    /// App il cui contenuto è cambiato (una sola; due o più = ridisegno completo).
    win: Option<u8>,
    /// Animazione in corso al fotogramma precedente: alla fine serve un ultimo fotogramma.
    anim: bool,
}

impl Damage {
    pub const fn new() -> Damage {
        Damage { full: true, area: None, win: None, anim: false }
    }

    fn add(&mut self, r: Rect) {
        self.area = Some(match self.area {
            Some(a) => union(a, r),
            None => r,
        });
    }

    /// Un contenuto è cambiato: ridisegno completo.
    pub fn everything(&mut self) {
        self.full = true;
    }

    /// È cambiato solo il contenuto della finestra `frame` dell'app (vedi `layout_sig`).
    pub fn window(&mut self, app: u8, frame: Rect) {
        match self.win {
            Some(a) if a != app => self.full = true,
            _ => {
                self.win = Some(app);
                self.add(frame);
            }
        }
    }

    /// Il puntatore si è spostato.
    pub fn pointer(&mut self, from: (i32, i32), to: (i32, i32)) {
        if from != to {
            self.add(pointer_rect(from.0, from.1));
            self.add(pointer_rect(to.0, to.1));
        }
    }

    /// Una finestra ha cambiato posto (stessa misura): vecchia e nuova posizione, ombra compresa.
    pub fn moved(&mut self, from: Rect, to: Rect) {
        if from == to {
            return;
        }
        if (from.w, from.h) != (to.w, to.h) {
            return self.everything(); // ridimensionata: la superficie va ridisegnata
        }
        let grow = |r: Rect| Rect::new(r.x, r.y, r.w + SHADOW + 1, r.h + SHADOW + 1);
        self.add(grow(from));
        self.add(grow(to));
    }

    /// Piano per il fotogramma, poi azzera. Menu, banner e animazioni dipendono dalla `Shell`:
    /// con un livello sopra le finestre aperto si ridisegna tutto (sono piccoli e rari);
    /// durante l'apertura animata si ricompone lo schermo intero (le superfici non cambiano).
    pub fn take(&mut self, s: &Shell) -> Repaint {
        let overlay = s.menu || s.amenu.is_some() || !s.notice().is_empty();
        let r = if self.full || (overlay && self.area.is_some()) {
            Repaint::Full
        } else if s.animating() || self.anim {
            // Anche il fotogramma dopo la fine: la finestra torna al suo posto esatto.
            match self.win {
                Some(app) => Repaint::Window(app, Rect::new(0, 0, s.w, s.h)),
                None => Repaint::Compose(Rect::new(0, 0, s.w, s.h)),
            }
        } else if let (Some(app), Some(a)) = (self.win, self.area) {
            Repaint::Window(app, a)
        } else {
            match self.area {
                Some(a) => Repaint::Compose(a),
                None => Repaint::None,
            }
        };
        self.full = false;
        self.area = None;
        self.win = None;
        self.anim = s.animating();
        r
    }
}
