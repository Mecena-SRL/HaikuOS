//! Il player del sistema (bibbia §7 «Player», `design/banco/player.html`): uno solo, uguale in Musica,
//! nelle Regolazioni e sullo schermo bloccato. L'app dice cosa suona (`Media`), il sistema disegna
//! tasti, tempo e volume. Riproduci è l'unico tasto col fondo, il tondo di luce; gli altri sono segni
//! d'inchiostro; il tempo e il volume sono il cursore del sistema.
use crate::app::{Ctx, Media};
use crate::geom::*;
use crate::icons::{draw_sym, Icons, Sym};
use crate::lang::tr;
use crate::paint::Painter;
use crate::text::Weight;
use crate::theme::Theme;
use crate::ui;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Le misure del player.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Misura {
    /// In fondo ai fogli larghi: titolo a sinistra, tasti e tempo al centro, volume a destra.
    Barra,
    /// Sotto i 560 punti e nelle Regolazioni: titolo e tre tasti, sotto il tempo.
    Riga,
    /// Una riga sola (schermo bloccato, schermi bassi): senza tempo, o col filo in cima (`filo`).
    Corta { filo: bool },
}

impl Misura {
    /// La misura per un foglio largo `w` in una finestra alta `h`.
    pub fn di(w: i32, h: i32, telefono: bool) -> Misura {
        match w {
            _ if telefono || h < 300 => Misura::Corta { filo: true },
            560.. => Misura::Barra,
            _ => Misura::Riga,
        }
    }
    /// Altezza della striscia in fondo al foglio, coi margini.
    pub fn alta(self) -> i32 {
        match self {
            Misura::Barra => 76,
            Misura::Riga => ALTA_RIGA + 16,
            Misura::Corta { .. } => 60,
        }
    }
}

/// Altezza della `Riga` senza margini: copertina 40, 4 d'aria, il tempo 22.
pub const ALTA_RIGA: i32 = 66;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tasto {
    /// Copertina e titolo: aprono l'app che suona.
    Brano,
    Casuale,
    Prec,
    Suona,
    Succ,
    Ripeti,
    Tempo,
    Muto,
    Volume,
}

impl Tasto {
    /// Il nome per il lettore di schermo e il cartellino, col tasto.
    pub fn nome(self, m: &Media) -> String {
        let (t, k) = match self {
            Tasto::Brano => return m.title.clone(),
            Tasto::Tempo => return format!("{} {} / {}", tr("Tempo"), mmss(m.pos), mmss(m.dur)),
            Tasto::Volume => return format!("{} {}%", tr("Volume"), m.volume.clamp(0, 1000) / 10),
            Tasto::Casuale => ("Casuale", ""),
            Tasto::Ripeti => ("Ripeti", ""),
            Tasto::Prec => ("Brano precedente", "Ctrl ←"),
            Tasto::Succ => ("Brano successivo", "Ctrl →"),
            Tasto::Suona => (if m.playing { "Pausa" } else { "Riproduci" }, "Spazio"),
            Tasto::Muto => (if m.volume > 0 { "Muto" } else { "Riattiva il suono" }, "M"),
        };
        if k.is_empty() { tr(t).into() } else { format!("{} · {}", tr(t), tr(k)) }
    }
}

pub fn mmss(ms: u32) -> String {
    let s = ms / 1000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// I pezzi del player in `r` (senza margini). I tempi hanno un posto fisso: le cifre non ballano.
pub fn zone(k: Misura, r: Rect, m: &Media, th: &Theme) -> Vec<(Rect, Tasto)> {
    let cifre = mmss(m.dur).len() as i32 * th.fs_small * 3 / 5 + 2;
    // Tre tasti da 28, 36 e 28 a quattro punti; coi due ai lati nella barra.
    let tasti = |x: i32, cy: i32, v: &mut Vec<(Rect, Tasto)>| {
        for (dx, d, t) in [(0, 28, Tasto::Prec), (32, 36, Tasto::Suona), (72, 28, Tasto::Succ)] {
            v.push((Rect::new(x + dx, cy - d / 2, d, d), t));
        }
    };
    let mut v = Vec::new();
    match k {
        Misura::Barra => {
            let cw = 440.min(r.w * 9 / 20);
            let c = Rect::new(r.cx() - cw / 2, r.y, cw, r.h);
            v.push((Rect::new(r.x, r.cy() - 20, c.x - 16 - r.x, 40), Tasto::Brano));
            tasti(c.cx() - 50, r.y + 18, &mut v);
            v.push((Rect::new(c.cx() - 82, r.y + 4, 28, 28), Tasto::Casuale));
            v.push((Rect::new(c.cx() + 54, r.y + 4, 28, 28), Tasto::Ripeti));
            v.push((Rect::new(c.x + cifre + 14, r.y + 38, c.w - 2 * cifre - 28, 22), Tasto::Tempo));
            let vr = Rect::new(r.r() - 150.min(r.r() - c.r() - 16), r.cy() - 14, 150.min(r.r() - c.r() - 16), 28);
            if vr.w == 150 {
                let (s, t) = ui::slider_zone(vr, 28);
                v.push((s, Tasto::Muto));
                v.push((t, Tasto::Volume));
            } else {
                v.push((Rect::new(r.r() - 28, r.cy() - 14, 28, 28), Tasto::Muto));
            }
        }
        Misura::Riga => {
            v.push((Rect::new(r.x, r.y, r.w - 110, 40), Tasto::Brano));
            tasti(r.r() - 100, r.y + 20, &mut v);
            let y = r.y + 44;
            v.push((Rect::new(r.x - 3, y, 22, 22), Tasto::Casuale));
            v.push((Rect::new(r.r() - 21, y, 22, 22), Tasto::Ripeti));
            v.push((Rect::new(r.x + 28 + cifre + 14, y, r.w - 56 - 2 * cifre - 28, 22), Tasto::Tempo));
        }
        Misura::Corta { filo } => {
            v.push((Rect::new(r.x, r.cy() - 20, r.w - 110, 40), Tasto::Brano));
            tasti(r.r() - 100, r.cy(), &mut v);
            if filo {
                v.push((Rect::new(r.x - 12, r.y - 14, r.w + 24, 12), Tasto::Tempo));
            }
        }
    }
    v
}

/// Disegna il player in `r`. `cop` mette la copertina; `m` è il puntatore, `fuoco` il pezzo scelto coi
/// tasti. Torna le zone, per i clic.
#[allow(clippy::too_many_arguments)]
pub fn draw(p: &mut Painter, ic: &mut Icons, k: Misura, r: Rect, s: &Media, cop: &mut dyn FnMut(&mut Painter, &mut Icons, Rect), m: (i32, i32), fuoco: Option<Tasto>, th: &Theme) -> Vec<(Rect, Tasto)> {
    let v = zone(k, r, s, th);
    for &(q, t) in &v {
        let foc = fuoco == Some(t);
        let hot = q.contains(m.0, m.1);
        let (sy, acceso) = match t {
            Tasto::Brano => {
                cop(p, ic, Rect::new(q.x, q.y, 40, 40));
                let x = q.x + 50;
                let vuoto = s.title.is_empty();
                let y = if s.artist.is_empty() { q.y + (40 - th.fs * 5 / 4) / 2 } else { q.y + 3 };
                p.text_fit(x, y, th.fs, if vuoto { tr("Nessun brano") } else { &s.title }, if vuoto { th.text2 } else { th.text }, q.r() - x, if vuoto { Weight::Regular } else { Weight::Bold });
                p.text_fit(x, q.y + 5 + th.fs * 5 / 4, th.fs_small, &s.artist, th.text2, q.r() - x, Weight::Regular);
                continue;
            }
            Tasto::Tempo => {
                let v = (s.pos.min(s.dur) as u64 * 1000 / s.dur.max(1) as u64) as i32;
                if matches!(k, Misura::Corta { .. }) {
                    // Dove mostra soltanto è un filo senza pomo.
                    p.fill(Rect::new(q.x, q.cy() - 1, q.w * v / 1000, 2), th.accent);
                    continue;
                }
                let (a, b) = (mmss(s.pos), mmss(s.dur));
                let y = q.y + (q.h - th.fs_small * 5 / 4) / 2;
                let w = p.text_w(th.fs_small, &a);
                p.text(q.x - 14 - w, y, th.fs_small, &a, th.text2);
                p.text(q.r() + 14, y, th.fs_small, &b, th.text2);
                ui::slider_foc(p, q, v, foc, th);
                continue;
            }
            Tasto::Volume => {
                ui::slider_foc(p, q, s.volume, foc, th);
                let n = format!("{}%", s.volume.clamp(0, 1000) / 10);
                let w = p.text_w(th.fs_small, &n);
                p.text(r.r() - w, q.y + (q.h - th.fs_small * 5 / 4) / 2, th.fs_small, &n, th.text2);
                continue;
            }
            Tasto::Suona => {
                if foc {
                    p.circle(q.cx(), q.cy(), q.w / 2 + 4, th.accent);
                    p.circle(q.cx(), q.cy(), q.w / 2 + 2, th.window);
                }
                p.circle(q.cx(), q.cy(), q.w / 2, if hot { mix(th.accent, th.text, 40) } else { th.accent });
                draw_sym(p, ic, if s.playing { Sym::Pause } else { Sym::Play }, q.centered(20, 20), th.on(th.accent));
                continue;
            }
            Tasto::Muto => (ui::segno_volume(s.volume), false),
            Tasto::Casuale => (Sym::Shuffle, s.casuale),
            Tasto::Ripeti => (Sym::Repeat, s.ripeti),
            Tasto::Prec => (Sym::Prev, false),
            Tasto::Succ => (Sym::Next, false),
        };
        if hot {
            p.circle(q.cx(), q.cy(), q.w / 2, th.hover);
        }
        if foc {
            p.stroke(q, q.w / 2, 2, th.accent);
        }
        let g = if matches!(t, Tasto::Prec | Tasto::Succ) { 18 } else { 16 };
        draw_sym(p, ic, sy, q.centered(g, g), if acceso { th.accent } else if matches!(t, Tasto::Muto | Tasto::Casuale | Tasto::Ripeti) { th.text2 } else { th.text });
    }
    v
}

/// Un pezzo premuto o trascinato in `x`: cambia `Media`; i comandi li prende l'app che suona. Vero se
/// il pezzo segue il trascinamento.
pub fn premi(m: &mut Media, t: Tasto, q: Rect, x: i32) -> bool {
    match t {
        Tasto::Tempo => {
            m.pos = (ui::slider_value(q, x) as u64 * m.dur as u64 / 1000) as u32;
            m.vai = Some(m.pos);
        }
        Tasto::Volume => (m.volume, m.muto) = (ui::slider_value(q, x), 0),
        Tasto::Muto => m.muta(),
        _ => m.cmd = match t { Tasto::Suona => 1, Tasto::Succ => 2, Tasto::Prec => 3, Tasto::Casuale => 4, Tasto::Ripeti => 5, _ => return false },
    }
    matches!(t, Tasto::Tempo | Tasto::Volume)
}

impl Media {
    /// Muto, o il volume di prima.
    pub fn muta(&mut self) {
        (self.muto, self.volume) = if self.volume > 0 { (self.volume, 0) } else { (0, if self.muto > 0 { self.muto } else { 300 }) };
    }
}

/// Il player in fondo al foglio dell'app che suona: la striscia, i suoi clic e i cartellini. Lo usano la
/// Musica della scrivania e le app isolate che lo dichiarano (record 12).
#[derive(Default)]
pub struct Striscia {
    zone: Vec<(Rect, Tasto)>,
    preso: Option<(Rect, Tasto)>,
    cart: Option<(Rect, String)>,
}

impl Striscia {
    /// Divide il foglio `r`: la striscia in fondo e quel che resta all'app.
    pub fn dividi(cx: &Ctx, r: Rect) -> (Rect, Rect) {
        r.split_bottom(Self::misura(cx, r).alta().min(r.h / 3))
    }
    fn misura(cx: &Ctx, r: Rect) -> Misura {
        Misura::di(r.w, r.h, cx.forma == crate::config::Forma::Telefono)
    }
    /// Disegna in `bar` il player del foglio `r`, con quel che dice `cx.media`.
    pub fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, bar: Rect) {
        let (th, misura, m) = (*cx.th, Self::misura(cx, r), cx.mouse);
        p.fill(bar, th.toolbar);
        p.fill(Rect::new(bar.x, bar.y, bar.w, 1), th.sep);
        let q = bar.inset_xy(12, if misura == Misura::Barra { 8 } else { (bar.h - ALTA_RIGA).max(0) / 2 });
        let (fs, thumbs, t) = (&*cx.fs, &mut *cx.thumbs, cx.media.track);
        self.zone = draw(p, cx.icons, misura, q, cx.media, &mut |p, ic, a| crate::desk::copertina(p, ic, fs, thumbs, t, a), m, None, &th);
        self.cart = self.zone.iter().find(|(q, t)| *t != Tasto::Brano && q.contains(m.0, m.1)).map(|&(q, t)| (q, t.nome(cx.media)));
    }
    /// Clic: vero se era nel player.
    pub fn down(&mut self, m: &mut Media, x: i32, y: i32) -> bool {
        let Some(&(q, t)) = self.zone.iter().rev().find(|(r, _)| r.contains(x, y)) else { return false };
        if premi(m, t, q, x) {
            self.preso = Some((q, t));
        }
        true
    }
    /// Trascinando il tempo o il volume: vero se il player ha il dito.
    pub fn drag(&mut self, m: &mut Media, x: i32) -> bool {
        self.preso.map(|(q, t)| premi(m, t, q, x)).is_some()
    }
    pub fn up(&mut self) {
        self.preso = None;
    }
    pub fn cartellino(&self, x: i32, y: i32) -> Option<(Rect, String)> {
        self.cart.clone().filter(|c| c.0.contains(x, y))
    }
}
