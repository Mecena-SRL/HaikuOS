//! Lo schermo bloccato (docs/manuale-design.md, «Avvisi e stato»): sullo sfondo, senza le finestre, data e
//! ora in cifre leggere; sotto, di carta, gli ultimi biglietti e il player se qualcosa suona; in fondo
//! l'avatar e la password in una capsula. Niente vetro.
use super::*;
use crate::text::Face;

/// Il player dello schermo bloccato: una riga, senza il tempo.
const PLAYER: player::Misura = player::Misura::Corta { filo: false };

/// Dove sta tutto, per il disegno e i clic.
struct Blocco {
    /// Riga della data, altezza delle cifre.
    y: i32,
    big: i32,
    carte: Vec<Rect>,
    player: Option<Rect>,
    avatar: Rect,
    campo: Rect,
}

impl Desk {
    fn blocco_layout(&self) -> Blocco {
        // Con la tastiera sullo schermo tutto sta sopra di lei.
        let (w, h, fs) = (self.w, self.tasti_area().map_or(self.h, |r| r.y), self.th.fs);
        let big = (h / 5).clamp(40, 150);
        let y = h / 12;
        let eh = if h < 400 { 30 } else { 36 };
        let lw = 340.min(w - 24);
        let e = Rect::new((w - (eh + 8 + 240.min(lw - eh - 8))) / 2, h - eh - (h / 14).max(12), eh, eh);
        let campo = Rect::new(e.r() + 8, e.y, 240.min(lw - eh - 8), eh);
        // Tra l'ora e il nome: prima il player, poi i biglietti che ci stanno.
        let (mut c, fine) = (y + fs * 2 + big * 9 / 8 + 14, e.y - fs * 2 - 14);
        let player = ((self.media.playing || self.suonava) && fine - c >= 60).then(|| Rect::new((w - lw) / 2, 0, lw, 60));
        let resta = fine - c - if player.is_some() { 68 } else { 0 };
        let mut carte = Vec::new();
        for _ in 0..(resta / 64).clamp(0, 2).min(self.notifs.len() as i32) {
            carte.push(Rect::new((w - lw) / 2, c, lw, 56));
            c += 64;
        }
        Blocco { y, big, carte, player: player.map(|p| Rect::new(p.x, c, p.w, p.h)), avatar: e, campo }
    }

    /// Si scrive la password qui, e non c'è la chiave di recupero da leggere.
    pub(super) fn blocco_campo(&self) -> Option<Rect> {
        (self.recovery.is_empty() && self.acc.needs_login()).then(|| self.blocco_layout().campo)
    }

    /// Il tondo di luce in fondo alla capsula: entra, come Invio.
    fn blocco_entra(c: Rect) -> Rect {
        Rect::new(c.r() - c.h + 4, c.y + 4, c.h - 8, c.h - 8)
    }

    /// Per i test: un tasto del player dello schermo bloccato, o il tondo per entrare.
    pub fn blocco_rect(&self, t: Option<Tasto>) -> Option<Rect> {
        let b = self.blocco_layout();
        let Some(t) = t else { return Some(Self::blocco_entra(b.campo)) };
        player::zone(PLAYER, b.player?.inset_xy(10, 0), &self.media, &self.th).into_iter().find(|e| e.1 == t).map(|e| e.0)
    }

    /// Clic o tocco: i tasti del player, l'utente dopo, il cursore nella password, entra.
    pub(super) fn blocco_premi(&mut self, x: i32, y: i32) {
        if !self.recovery.is_empty() {
            return self.key(Key::Enter, Mods::NONE);
        }
        let b = self.blocco_layout();
        if let Some(r) = b.player {
            let z = player::zone(PLAYER, r.inset_xy(10, 0), &self.media, &self.th);
            if let Some(&(q, t)) = z.iter().find(|e| e.1 != Tasto::Brano && e.0.contains(x, y)) {
                player::premi(&mut self.media, t, q, x);
            }
        }
        if b.avatar.contains(x, y) {
            self.key(Key::Tab, Mods::NONE);
        } else if Self::blocco_entra(b.campo).contains(x, y) || b.campo.contains(x, y) && !self.acc.needs_login() {
            self.key(Key::Enter, Mods::NONE);
        } else if b.campo.contains(x, y) {
            self.query.premi(x, y, false, 1);
        }
    }

    pub(super) fn paint_lock(&mut self, p: &mut Painter) {
        let (th, tr) = (self.th, crate::lang::tr);
        let bianco = rgb(0xFFFFFF);
        // Un velo d'inchiostro, perché le cifre bianche si leggano su ogni sfondo.
        p.fill(Rect::new(0, 0, self.w, self.h), rgba(0x0D1B2E, if th.dark { 70 } else { 46 }));
        let b = self.blocco_layout();
        let t = self.time;
        let d = format!("{} {} {}", tr(WEEKDAYS_LONG[weekday(t.year, t.month, t.day)]), t.day, crate::fs::lower(tr(MONTHS_LONG[(t.month - 1) as usize])));
        p.text_center(Rect::new(0, b.y, self.w, th.fs * 2), th.fs * 5 / 4, &d, bianco, Weight::Bold);
        let s = format!("{:02}:{:02}", t.hour, t.min);
        let sw = p.width_raw(b.big, &s, Face::Ora, Weight::Regular);
        p.text_raw((self.w - sw) / 2, b.y + th.fs * 2 - b.big / 14, b.big, &s, bianco, Face::Ora, Weight::Regular);
        if !self.recovery.is_empty() {
            return self.paint_chiave(p, b.y + th.fs * 2 + b.big * 5 / 4);
        }
        for (r, n) in b.carte.iter().zip(self.notifs.clone()) {
            self.paper(p, *r, 18);
            draw_app(p, &mut self.icons, n.app.icon(), Rect::new(r.x + 10, r.y + 10, 36, 36));
            p.text_fit(r.x + 56, r.y + 10, th.fs, &n.title, th.text, r.w - 68, Weight::Bold);
            p.text_fit(r.x + 56, r.y + 11 + th.fs * 5 / 4, th.fs, &n.body, th.text2, r.w - 68, Weight::Regular);
        }
        if let Some(r) = b.player {
            self.paper(p, r, 18);
            let (fs, thumbs, m) = (&self.fs, &mut self.thumbs, (self.mx, self.my));
            player::draw(p, &mut self.icons, PLAYER, r.inset_xy(10, 0), &self.media, &mut |p, ic, a| copertina(p, ic, fs, thumbs, self.media.track, a), m, None, &th);
        }
        // Chi entra: il nome sopra, l'avatar e la capsula.
        let nomi = self.login_names();
        let nome = nomi.get(self.login_sel).cloned().unwrap_or_else(|| tr("utente").into());
        let serve = self.acc.needs_login();
        let su = if self.reset_pw.is_some() {
            tr("La password è cambiata: la casa si apre con quella di prima o con la chiave di recupero").into()
        } else if nomi.len() > 1 && serve {
            format!("{nome} · {}", tr("Tab: cambia utente"))
        } else {
            nome.clone()
        };
        p.text_center(Rect::new(8, b.avatar.y - th.fs * 2 - 4, self.w - 16, th.fs * 2), th.fs, &su, bianco, Weight::Bold);
        let (a, c) = (b.avatar, b.campo);
        p.circle(a.cx(), a.cy(), a.h / 2, rgb(if th.dark { 0xB68CFF } else { 0x7653D6 }));
        let iniziali: String = nome.split_whitespace().take(2).filter_map(|w| w.chars().next()).flat_map(char::to_uppercase).collect();
        p.text_center(a, th.fs, &iniziali, if th.dark { rgb(0x12161D) } else { bianco }, Weight::Bold);
        let wait = nomi.get(self.login_sel).map_or(0, |n| self.acc.wait(n, self.now));
        let errore = if wait > 0 { format!("{} {} s", tr("Riprova tra"), wait.div_ceil(1000)) } else { tr(self.lock_msg).into() };
        let hint = if !errore.is_empty() { "" } else if self.reset_pw.is_some() { "Password di prima o chiave" } else if serve { "Password" } else { "Premi Invio per entrare" };
        self.paper(p, c, c.h / 2);
        self.query.campo(p, c, hint, true, true, &th);
        if self.query.text.is_empty() && !errore.is_empty() {
            p.text_fit(c.x + c.h / 3 + 2, c.y + (c.h - th.fs * 5 / 4) / 2, th.fs, &errore, th.seal, c.w - c.h * 4 / 3, Weight::Regular);
        }
        if !serve || !self.query.text.is_empty() {
            let e = Self::blocco_entra(c);
            p.circle(e.cx(), e.cy(), e.h / 2, th.accent);
            draw_sym(p, &mut self.icons, Sym::Forward, e.centered(12, 12), th.on(th.accent));
        }
    }

    /// La chiave di recupero, una volta sola, su un foglio.
    fn paint_chiave(&mut self, p: &mut Painter, y: i32) {
        let th = self.th;
        let w = 560.min(self.w - 24);
        let r = Rect::new((self.w - w) / 2, y.min(self.h - 208), w, 196);
        self.paper(p, r, 20);
        let lines: [(&str, i32, i32, u32, Weight); 5] = [
            ("Chiave di recupero della tua casa", 16, th.fs, th.text, Weight::Bold),
            (&self.recovery, 48, th.fs * 3 / 2, th.accent, Weight::Bold),
            ("Scrivila su carta: apre la tua casa se dimentichi la password.", 96, th.fs, th.text2, Weight::Regular),
            ("Nessun altro la conosce, nemmeno l'amministratore.", 120, th.fs, th.text2, Weight::Regular),
            ("Premi Invio quando l'hai scritta", 158, th.fs, th.text, Weight::Bold),
        ];
        for (t, dy, fs, col, w) in lines {
            p.text_center(Rect::new(r.x + 12, r.y + dy, r.w - 24, fs + 8), fs, t, col, w);
        }
    }
}
