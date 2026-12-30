//! Il player del sistema (bibbia §7 «Player», `design/banco/player.html`): uno solo, uguale in Musica,
//! nelle Regolazioni e sullo schermo bloccato. L'app dice cosa suona (`Media`), il sistema disegna
//! tasti, tempo e volume. Riproduci è l'unico tasto col fondo, il tondo di luce; gli altri sono segni
//! d'inchiostro; il tempo e il volume sono il cursore del sistema.
use crate::app::{Ctx, Media};
use crate::geom::*;
use crate::icons::{draw_sym, Icons, Sym};
use crate::input::{Key, Mods};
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
    /// In fondo al telefono: titolo, Riproduci e Successivo a 44 punti, il tempo come filo in cima.
    Dito,
    /// Il riproduttore intero, che sul telefono sale toccando la riga: tutti i tasti a 44 punti.
    Intero,
    /// Sopra un video: tempo e tasti a 10 punti dai bordi; il volume si allarga sul posto (0..=1024).
    Sopra(i32),
    /// Il foglio di un brano (anteprima rapida): copertina grande, tempo, titolo e tre tasti.
    Scheda,
}

/// La `Scheda` attorno alla copertina: quanto è più larga e più alta (testa 40, tempo, titolo e tasti).
pub const SCHEDA: (i32, i32) = (56, 188);

impl Misura {
    /// La misura per un foglio largo `w` in una finestra alta `h`.
    pub fn di(w: i32, h: i32, telefono: bool) -> Misura {
        match w {
            _ if h < 300 => Misura::Corta { filo: true },
            _ if telefono => Misura::Dito,
            560.. => Misura::Barra,
            _ => Misura::Riga,
        }
    }
    /// Altezza della striscia in fondo al foglio, coi margini.
    pub fn alta(self) -> i32 {
        match self {
            Misura::Barra => 76,
            Misura::Riga => ALTA_RIGA + 16,
            Misura::Dito => 64,
            _ => 60,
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
    Pieno,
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
            Tasto::Pieno => ("Schermo intero", "F"),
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
            // Casuale sta in mezzo sotto la copertina, Ripeti alla stessa distanza dall'altro capo (lì
            // accanto c'è la presa del foglio).
            let y = r.y + 44;
            v.push((Rect::new(r.x + 9, y, 22, 22), Tasto::Casuale));
            v.push((Rect::new(r.r() - 31, y, 22, 22), Tasto::Ripeti));
            v.push((Rect::new(r.x + 40 + cifre + 14, y, r.w - 80 - 2 * cifre - 28, 22), Tasto::Tempo));
        }
        Misura::Sopra(e) => {
            let (cy, d) = (r.b() - 28, r.r() - 42);
            v.push((Rect::new(r.x + 10, r.b() - 69, r.w - 20, 22), Tasto::Tempo));
            v.push((Rect::new(r.x + 10, cy - 18, 36, 36), Tasto::Suona));
            v.push((Rect::new(d + 4, cy - 14, 28, 28), Tasto::Pieno));
            let x = d - 28 - 124 * e / 1024;
            v.push((Rect::new(x, cy - 14, 28, 28), Tasto::Muto));
            if e == 1024 {
                v.push((Rect::new(x + 36, cy - 14, 72, 28), Tasto::Volume));
            }
        }
        Misura::Scheda => {
            let c = r.w - SCHEDA.0;
            let q = Rect::new(r.x + SCHEDA.0 / 2, r.y + 40, c, c);
            v.push((q, Tasto::Brano));
            v.push((Rect::new(q.x, q.b() + 9, q.w, 22), Tasto::Tempo));
            for (dx, d, t) in [(-48, 28, Tasto::Prec), (0, 36, Tasto::Suona), (48, 28, Tasto::Succ)] {
                v.push((Rect::new(r.cx() + dx - d / 2, r.b() - 46 - d / 2, d, d), t));
            }
        }
        Misura::Dito => {
            v.push((Rect::new(r.x, r.cy() - 20, r.w - 100, 40), Tasto::Brano));
            v.push((Rect::new(r.r() - 92, r.cy() - 22, 44, 44), Tasto::Suona));
            v.push((Rect::new(r.r() - 40, r.cy() - 22, 44, 44), Tasto::Succ));
            v.push((Rect::new(r.x - 12, r.y - 6, r.w + 24, 12), Tasto::Tempo));
        }
        Misura::Intero => {
            let c = (r.w - 48).min(r.h - 200).max(80);
            let q = Rect::new(r.cx() - c / 2, r.y + ((r.h - c - 170) / 2).max(12), c, c);
            v.push((q, Tasto::Brano));
            v.push((Rect::new(q.x, q.b() + 9, q.w, 22), Tasto::Tempo));
            let l = (c / 2 - 22).max(118);
            for (dx, d, t) in [(-l, 44, Tasto::Casuale), (-66, 44, Tasto::Prec), (0, 60, Tasto::Suona), (66, 44, Tasto::Succ), (l, 44, Tasto::Ripeti)] {
                v.push((Rect::new(r.cx() + dx - d / 2, q.b() + 136 - d / 2, d, d), t));
            }
        }
        Misura::Corta { filo } => {
            v.push((Rect::new(r.x, r.cy() - 20, r.w - 110, 40), Tasto::Brano));
            tasti(r.r() - 100, r.cy(), &mut v);
            if filo {
                v.push((Rect::new(r.x - 12, r.y - 6, r.w + 24, 12), Tasto::Tempo));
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
        let hot = p.tocco(q) > 0 || q.contains(m.0, m.1);
        let (sy, acceso) = match t {
            Tasto::Brano if matches!(k, Misura::Scheda | Misura::Intero) => {
                p.shadow(q, 10, 20, 4, rgba(0, 90));
                cop(p, ic, q);
                // Il titolo sta fra i due tempi, subito sotto la linea; l'autore sotto.
                let mut riga = |cy: i32, fs: i32, t: &str, c: Color, k: Weight, max: i32| {
                    let w = p.text_w_ex(fs, t, crate::text::Face::Ui, k).min(max);
                    p.text_fit(q.cx() - w / 2, q.b() + cy - fs * 5 / 8, fs, t, c, max, k);
                };
                let g = if k == Misura::Intero { 4 } else { 0 };
                riga(43 + g, th.fs + 2 + g, &s.title, th.text, Weight::Bold, q.w - 88);
                riga(63 + 2 * g, th.fs + g / 2, &s.artist, th.text2, Weight::Regular, q.w);
                continue;
            }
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
                if matches!(k, Misura::Corta { .. } | Misura::Dito) {
                    // Dove mostra soltanto è un filo senza pomo.
                    p.fill(Rect::new(q.x, q.cy() - 1, q.w * v / 1000, 2), th.accent);
                    continue;
                }
                let (a, b) = (mmss(s.pos), mmss(s.dur));
                let (y, fs) = (q.y + (q.h - th.fs_small * 5 / 4) / 2, th.fs_small);
                match k {
                    // Accanto a Riproduci, una cosa sola.
                    Misura::Sopra(_) => {
                        let (x, y) = (q.x + 44, r.b() - 28 - th.fs * 5 / 8);
                        let x = x + p.text(x, y, th.fs, &format!("{a} / {b}"), th.text) + 10;
                        // Il volume aperto (da 152 a 42 dal bordo) vuole il suo posto.
                        p.text_fit(x, y, th.fs, &s.title, th.text, (r.r() - 206 - x).max(0), Weight::Regular);
                    }
                    // Sotto, ai due capi.
                    Misura::Scheda | Misura::Intero => {
                        let w = p.text_w(fs, &b);
                        p.text(q.x, y + 23, fs, &a, th.text2);
                        p.text(q.r() - w, y + 23, fs, &b, th.text2);
                    }
                    _ => {
                        let w = p.text_w(fs, &a);
                        p.text(q.x - 14 - w, y, fs, &a, th.text2);
                        p.text(q.r() + 14, y, fs, &b, th.text2);
                    }
                }
                ui::slider_foc(p, q, v, foc, th);
                continue;
            }
            Tasto::Volume => {
                ui::slider_foc(p, q, s.volume, foc, th);
                let n = format!("{}%", s.volume.clamp(0, 1000) / 10);
                let w = p.text_w(th.fs_small, &n);
                let x = if let Misura::Sopra(_) = k { r.r() - 52 } else { r.r() };
                p.text(x - w, q.y + (q.h - th.fs_small * 5 / 4) / 2, th.fs_small, &n, th.text2);
                continue;
            }
            Tasto::Suona => {
                if foc {
                    p.circle(q.cx(), q.cy(), q.w / 2 + 4, th.accent);
                    p.circle(q.cx(), q.cy(), q.w / 2 + 2, th.window);
                }
                p.circle(q.cx(), q.cy(), q.w / 2, if hot { mix(th.accent, th.text, 40) } else { th.accent });
                draw_sym(p, ic, if s.playing { Sym::Pause } else { Sym::Play }, q.centered(q.w * 5 / 9, q.w * 5 / 9), th.on(th.accent));
                continue;
            }
            Tasto::Muto => {
                // La capsula che si allarga verso sinistra, ferma a destra.
                if let Misura::Sopra(1..) = k {
                    p.rrect(Rect::new(q.x, q.y, r.r() - 42 - q.x, q.h), 14, th.hover);
                }
                (ui::segno_volume(s.volume), false)
            }
            Tasto::Pieno => (Sym::Fullscreen, false),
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
        let sopra = matches!(k, Misura::Sopra(_));
        let g = if matches!(t, Tasto::Prec | Tasto::Succ) { 18 } else { 16 } + if q.w == 44 { 4 } else { 0 };
        draw_sym(p, ic, sy, q.centered(g, g), if acceso { th.accent } else if !sopra && matches!(t, Tasto::Muto | Tasto::Casuale | Tasto::Ripeti) { th.text2 } else { th.text });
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

/// I tasti sopra un video: ci sono quando il puntatore si muove o il video è fermo, e se ne vanno dopo
/// 2 s. Il volume si apre passandoci sopra. Lo usano l'anteprima rapida e Musica.
#[derive(Default)]
pub struct Velo {
    zone: Vec<(Rect, Tasto)>,
    preso: Option<(Rect, Tasto)>,
    m: (i32, i32),
    mosso: u32,
    cart: Option<(Rect, String)>,
    /// Il volume aperto, e da quando.
    vol: (bool, u32),
}

impl Velo {
    /// Li fa vedere da adesso.
    pub fn mostra(&mut self, now: u32) {
        self.mosso = now;
    }
    /// Vero mentre i tasti vanno o vengono, o il volume si apre.
    pub fn muove(&self, suona: bool, now: u32) -> bool {
        now.wrapping_sub(self.vol.1) < 300 || suona && now.wrapping_sub(self.mosso) < 2300
    }
    /// Quanto si vedono i tasti, 0..=255.
    pub fn luce(&self, suona: bool, now: u32) -> i32 {
        let t = now.wrapping_sub(self.mosso) as i32;
        if !suona || self.preso.is_some() || t < 2000 { 255 } else { 255 - (t - 2000).min(200) * 255 / 200 }
    }
    /// Disegna i pezzi della misura `k` in `r`; con `Sopra` anche il velo sfumato in fondo (`th`: `sul_buio`).
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, p: &mut Painter, ic: &mut Icons, k: Misura, (r, rad): (Rect, i32), s: &Media, cop: &mut dyn FnMut(&mut Painter, &mut Icons, Rect), m: (i32, i32), now: u32, th: &Theme) {
        if m != self.m {
            self.m = m;
            if r.contains(m.0, m.1) {
                self.mosso = now;
            }
        }
        let Misura::Sopra(_) = k else {
            self.zone = draw(p, ic, k, r, s, cop, m, None, th);
            self.cart = cart(&self.zone, s, m);
            return;
        };
        let luce = self.luce(s.playing, now);
        let capsula = |q: Rect| Rect::new(q.x, q.y, r.r() - 42 - q.x, q.h).contains(m.0, m.1);
        let sul_volume = self.zone.iter().any(|(q, t)| *t == Tasto::Muto && capsula(*q)) || matches!(self.preso, Some((_, Tasto::Volume)));
        if sul_volume != self.vol.0 {
            self.vol = (sul_volume, now);
        }
        let e = crate::desk::ease((now.wrapping_sub(self.vol.1).min(200) * 1024 / 200) as i32, false);
        let old = p.opacity;
        p.opacity = old * luce as u32 / 255;
        let v = 120.min(r.h);
        p.rrect_grad(Rect::new(r.x, r.b() - v, r.w, v), rad, rgba(0, 0), rgba(0, 200));
        if luce > 0 {
            self.zone = draw(p, ic, Misura::Sopra(if self.vol.0 { e } else { 1024 - e }), r, s, cop, m, None, th);
        } else {
            self.zone.clear();
        }
        self.cart = cart(&self.zone, s, m);
        p.opacity = old;
    }
    /// Il pezzo premuto in (x, y), coi comandi già dati a `m`.
    pub fn down(&mut self, m: &mut Media, x: i32, y: i32) -> Option<Tasto> {
        let &(q, t) = self.zone.iter().rev().find(|(r, _)| r.contains(x, y))?;
        if premi(m, t, q, x) {
            self.preso = Some((q, t));
        }
        Some(t)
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

/// Il video da mostrare: pixel già fatti, o il fotogramma com'è uscito dal decoder.
#[derive(Clone, Copy)]
pub enum Quadro<'a> {
    Foto(&'a crate::paint::Bitmap),
    Film(&'a hdraw::Film),
}

impl Quadro<'_> {
    pub fn misura(&self) -> (i32, i32) {
        match self {
            Quadro::Foto(b) => (b.w, b.h),
            Quadro::Film(f) => (f.w, f.h),
        }
    }
}

/// Un video che si guarda: riempie il foglio, al buio, coi tasti sopra e quelli della tastiera. È quello
/// di `cx.media`; lo usano la Musica della scrivania e le app isolate che lo dichiarano (record 13).
#[derive(Default)]
pub struct Visione {
    velo: Velo,
    pieno: bool,
    /// Quanto si vedevano i tasti all'ultimo disegno.
    luce: i32,
}

impl Visione {
    pub fn mostra(&mut self, now: u32) {
        self.velo.mostra(now);
    }
    /// A schermo intero: Esc torna prima al foglio.
    pub fn pieno(&self) -> bool {
        self.pieno
    }
    pub fn muove(&self, suona: bool, now: u32) -> bool {
        self.velo.muove(suona, now)
    }
    /// Quanto si vedono i tasti (0..=255), per ciò che va e viene con loro.
    pub fn luce(&self) -> i32 {
        self.luce
    }
    /// `video`: il fotogramma di chi lo decodifica; se no il video di `cx.media`, dalle miniature.
    pub fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, video: Option<Quadro>) {
        self.pieno = r.h >= cx.screen.1;
        p.fill(r, if self.pieno { rgb(0) } else { cx.th.window });
        if let Some(q) = video {
            let (bw, bh) = q.misura();
            if bw > 0 && bh > 0 {
                p.fill(r, rgb(0));
                let (w, h) = if r.w as i64 * bh as i64 <= r.h as i64 * bw as i64 { (r.w, (r.w as i64 * bh as i64 / bw as i64) as i32) } else { ((r.h as i64 * bw as i64 / bh as i64) as i32, r.h) };
                match q {
                    Quadro::Foto(b) => p.image(b, r.centered(w, h), 0),
                    Quadro::Film(f) => p.film(f, r.centered(w, h)),
                }
            }
            return self.tasti(cx, p, r);
        }
        let k = (r.w * 1024 / 16).min(r.h * 1024 / 9);
        let vr = r.centered(16 * k / 1024, 9 * k / 1024);
        if let Some(f) = cx.media.track.filter(|&f| cx.fs.exists(f)) {
            let d = p.dev(vr);
            let b = cx.thumbs.frame(cx.fs, f, d.w.min(960), d.h.min(540), crate::apps::music::fotogramma(&cx.fs.node(f).kind, cx.media.pos)).clone();
            p.image(&b, vr, 0);
        }
        self.tasti(cx, p, r);
    }
    fn tasti(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect) {
        self.velo.draw(p, cx.icons, Misura::Sopra(0), (r, 0), cx.media, &mut |_, _, _| {}, cx.mouse, cx.now_ms, &sul_buio(cx.th));
        self.luce = self.velo.luce(cx.media.playing, cx.now_ms);
    }
    pub fn schermo(&mut self, cx: &mut Ctx) {
        self.pieno = !self.pieno;
        cx.reqs.push(crate::app::Req::Full(self.pieno));
    }
    /// Un clic sul video lo ferma o lo fa andare, due lo mettono a schermo intero.
    pub fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, clicks: u8) {
        let t = self.velo.down(cx.media, x, y);
        if t.is_none() {
            cx.media.cmd = 1;
        }
        if t == Some(Tasto::Pieno) || t.is_none() && clicks == 2 {
            self.schermo(cx);
        }
    }
    pub fn drag(&mut self, m: &mut Media, x: i32) -> bool {
        self.velo.drag(m, x)
    }
    pub fn up(&mut self) {
        self.velo.up();
    }
    pub fn cartellino(&self, x: i32, y: i32) -> Option<(Rect, String)> {
        self.velo.cartellino(x, y)
    }
    /// I tasti di ogni player (bibbia §7): falso se il tasto è dell'app (Esc fuori dallo schermo intero).
    pub fn tasto(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        self.velo.mostra(cx.now_ms);
        let ctrl = m.ctrl && !m.sup;
        let md = &mut *cx.media;
        match k {
            Key::Char(' ') => md.cmd = 1,
            Key::Right if ctrl => md.cmd = 2,
            Key::Left if ctrl => md.cmd = 3,
            Key::Left | Key::Right if !m.alt => {
                let da = md.vai.unwrap_or(md.pos);
                md.pos = if k == Key::Left { da.saturating_sub(5000) } else { (da + 5000).min(md.dur) };
                md.vai = Some(md.pos);
            }
            Key::Up => md.volume = (md.volume + 100).min(1000),
            Key::Down => md.volume = (md.volume - 100).max(0),
            Key::Char('m' | 'M') if !m.cmd() => md.muta(),
            Key::Char('f' | 'F') if !m.cmd() => self.schermo(cx),
            Key::Esc if self.pieno => self.schermo(cx),
            _ => return false,
        }
        true
    }
}

/// Il cartellino del pezzo sotto il puntatore; copertina e titolo si leggono da sé, il volume ha il numero.
fn cart(zone: &[(Rect, Tasto)], s: &Media, m: (i32, i32)) -> Option<(Rect, String)> {
    zone.iter().find(|(q, t)| !matches!(t, Tasto::Brano | Tasto::Volume) && q.contains(m.0, m.1)).map(|&(q, t)| (q, t.nome(s)))
}

/// I colori per scrivere sopra un'immagine scura: bianco, e la luce del tema.
pub fn sul_buio(th: &Theme) -> Theme {
    let b = rgb(0xFFFFFF);
    Theme { text: b, text2: fade(b, 200), text3: fade(b, 170), window: b, field: fade(b, 60), sep: fade(b, 0), hover: fade(b, 40), ..*th }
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
    /// Sul telefono, toccando il brano sale il riproduttore intero (chi lo vuole lo dice): su o giù, da quando.
    pub sale: bool,
    su: (bool, u32),
    now: u32,
}

impl Striscia {
    /// Il riproduttore intero è su: Indietro lo chiude.
    pub fn intero(&self) -> bool {
        self.su.0
    }
    pub fn chiudi(&mut self) {
        self.su = (false, self.now);
    }
    /// Vero mentre sale o scende.
    pub fn muove(&self, now: u32) -> bool {
        now.wrapping_sub(self.su.1) < 300
    }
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
        let mut cop = |p: &mut Painter, ic: &mut Icons, a: Rect| crate::desk::copertina(p, ic, fs, thumbs, t, a);
        self.zone = draw(p, cx.icons, misura, q, cx.media, &mut cop, m, None, &th);
        self.now = cx.now_ms;
        self.sale &= misura == Misura::Dito;
        self.su.0 &= self.sale;
        let e = crate::desk::ease((self.now.wrapping_sub(self.su.1).min(240) * 1024 / 240) as i32, false);
        let e = if self.su.0 { e } else { 1024 - e };
        if self.sale && e > 0 {
            let s = Rect::new(r.x, r.y + r.h * (1024 - e) / 1024, r.w, r.h);
            p.fill(s, th.window);
            self.zone = draw(p, cx.icons, Misura::Intero, s, cx.media, &mut cop, m, None, &th);
        }
        self.cart = cart(&self.zone, cx.media, m);
    }
    /// Clic: vero se era nel player.
    pub fn down(&mut self, m: &mut Media, x: i32, y: i32) -> bool {
        let Some(&(q, t)) = self.zone.iter().rev().find(|(r, _)| r.contains(x, y)) else { return false };
        if t == Tasto::Brano && self.sale && !self.su.0 {
            self.su = (true, self.now);
        }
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
