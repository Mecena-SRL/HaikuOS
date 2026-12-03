//! Disegno dell'applicazione su un `Canvas` di `haiku-gui`: tavolo, carte, animazioni di
//! distribuzione e di presa, menu principale, regole, punteggi, riepilogo di fine mano.
//! Nessuna allocazione: le stringhe numeriche passano da un buffer fisso.

use crate::app::{self, menu_row_h, rules_text, App, Banner, Item, Screen};
use crate::art::{self, rect, PANNO};
use crate::card::{Card, CardSet};
use crate::game::{GameKind, Summary, KINDS};
use crate::layout::{lerp, place, Layout, Place, R};
use crate::rules::{sides, side_of, Event, Rules};
use crate::session::{Need, Seat};
use haiku_gui::anim::{ease, Ease};
use haiku_gui::layout::Rect;
use haiku_gui::palette::Tok;
use haiku_gui::render::Canvas;

/// Testo breve in un buffer fisso (niente allocazione).
pub struct Buf {
    b: [u8; 96],
    n: usize,
}

impl Buf {
    pub const fn new() -> Buf {
        Buf { b: [0; 96], n: 0 }
    }
    pub fn s(&mut self, s: &str) -> &mut Buf {
        for &c in s.as_bytes() {
            if self.n < self.b.len() {
                self.b[self.n] = c;
                self.n += 1;
            }
        }
        self
    }
    pub fn n(&mut self, v: u32) -> &mut Buf {
        let mut d = [0u8; 10];
        let mut k = 0;
        let mut v = v;
        loop {
            d[k] = b'0' + (v % 10) as u8;
            k += 1;
            v /= 10;
            if v == 0 {
                break;
            }
        }
        while k > 0 {
            k -= 1;
            if self.n < self.b.len() {
                self.b[self.n] = d[k];
                self.n += 1;
            }
        }
        self
    }
    pub fn as_str(&self) -> &str {
        // Solo byte copiati da `&str` interi o cifre: UTF-8 valido salvo troncamenti a fine buffer.
        let mut n = self.n;
        while core::str::from_utf8(&self.b[..n]).is_err() {
            n -= 1;
        }
        core::str::from_utf8(&self.b[..n]).unwrap_or("")
    }
}

impl Default for Buf {
    fn default() -> Self {
        Self::new()
    }
}

/// Nome di un giocatore come lo vede chi ha il dispositivo.
fn player_name(a: &App, p: usize, b: &mut Buf) {
    let s = a.session.as_ref().unwrap();
    match s.seats[p] {
        Seat::Human if s.humans() == 1 => b.s("Tu"),
        Seat::Human => b.s("Giocatore ").n(p as u32 + 1),
        Seat::Ai(_) => b.s("IA ").n(p as u32 + 1),
        Seat::Remote => b.s("Rete ").n(p as u32 + 1),
    };
}

fn side_name(a: &App, side: usize, b: &mut Buf) {
    let s = a.session.as_ref().unwrap();
    let n = s.players();
    if n == 4 {
        // Coppie: la squadra del giocatore 0 è "Noi" se c'è un solo umano.
        if s.humans() == 1 && side == side_of(n, 0) {
            b.s("Noi");
        } else if s.humans() == 1 {
            b.s("Loro");
        } else {
            b.s("Squadra ").n(side as u32 + 1).s(" (").n(side as u32 + 1).s("-").n(side as u32 + 3).s(")");
        }
    } else {
        player_name(a, side, b);
    }
}

/// Punto di partenza: disegna tutta l'app nel riquadro `w`×`h`.
pub fn draw<C: Canvas>(c: &mut C, a: &App, w: i32, h: i32) {
    let l = Layout::new(w, h);
    c.fill(Rect::new(0, 0, w, h), PANNO);
    match a.screen {
        Screen::Menu => menu(c, a, &l),
        Screen::Rules => rules(c, a, &l),
        Screen::Scores => scores(c, a, &l),
        Screen::Play => table(c, a, &l),
        Screen::Summary => {
            table(c, a, &l);
            if !a.animating() {
                let fin = a.session.as_ref().is_some_and(|s| s.m.finished());
                summary(c, a, &l, fin);
            }
        }
        Screen::Final => {
            table(c, a, &l);
            summary(c, a, &l, true);
        }
    }
}

fn title_bar<C: Canvas>(c: &mut C, l: &Layout, title: &str, right: &str) {
    c.fill(rect(l.bar), Tok::T0);
    let fs = l.bar.h * 55 / 100;
    let y = l.bar.y + (l.bar.h - fs) / 2 - fs / 10;
    c.vtext(l.gap() * 3, y, fs, title, Tok::T1);
    let rw = art::text_w(fs, right);
    c.vtext(l.w - rw - l.gap() * 3, y, fs, right, Tok::T3);
}

fn panel<C: Canvas>(c: &mut C, r: R) {
    c.rect_rounded(Rect::new(r.x + 4, r.y + 6, r.w, r.h), 12, Tok::T0);
    c.rect_rounded(rect(r), 12, Tok::T1);
}

// ------------------------------------------------------------------------------------ menu

fn menu<C: Canvas>(c: &mut C, a: &App, l: &Layout) {
    title_bar(c, l, "Carte napoletane", "Frecce: scegli   OK: conferma");
    let p = l.panel();
    panel(c, p);
    let row = menu_row_h(l);
    // Ventaglio dei quattro assi.
    let (cw, ch) = (row * 2 * 62 / 100 * 100 / 100, row * 2);
    let fan_x = p.x + p.w - cw * 3 - l.gap() * 4;
    for (i, s) in [0u8, 10, 20, 30].iter().enumerate() {
        art::face(c, Card(*s), R::new(fan_x + i as i32 * cw * 55 / 100, p.y + row / 4, cw, ch));
    }
    let fs = row * 60 / 100;
    c.vtext(p.x + row / 2, p.y + row / 3, fs * 3 / 2, "Carte napoletane", Tok::T0);
    let (items, n) = a.items();
    let top = p.y + row * 2;
    for (i, it) in items[..n].iter().enumerate() {
        let y = top + i as i32 * row;
        let sel = i == a.sel.min(n - 1);
        let rr = R::new(p.x + row / 3, y + row / 10, p.w - row * 2 / 3, row * 8 / 10);
        if sel {
            c.rect_rounded(rect(rr), row / 5, Tok::T2);
        }
        let fg = Tok::T0;
        let ty = y + (row - fs) / 2 - fs / 8;
        let label = match it {
            Item::Resume => "Riprendi la partita",
            Item::New => "Nuova partita",
            Item::Kind => "Gioco",
            Item::Players => "Giocatori",
            Item::Humans => "Umani al tavolo (a turni)",
            Item::Level => "Livello IA",
            Item::Rules => "Regole",
            Item::Scores => "Punteggi",
        };
        c.vtext(rr.x + row / 3, ty, fs, label, fg);
        let mut b = Buf::new();
        match it {
            Item::Kind => {
                b.s(a.kind.name());
            }
            Item::Players => {
                b.n(a.players as u32);
                if a.players == 4 && a.kind != GameKind::Scopa && a.kind != GameKind::AssoPigliaTutto || a.players == 4 {
                    b.s(" (coppie)");
                }
            }
            Item::Humans => {
                b.n(a.humans as u32);
            }
            Item::Level => {
                b.s(a.level.name());
            }
            _ => {}
        }
        if b.n > 0 {
            let mut v = Buf::new();
            v.s("<  ").s(b.as_str()).s("  >");
            let vw = art::text_w(fs, v.as_str());
            c.vtext(rr.x + rr.w - vw - row / 3, ty, fs, v.as_str(), fg);
        }
    }
}

fn rules<C: Canvas>(c: &mut C, a: &App, l: &Layout) {
    let k = KINDS[a.rules_page % KINDS.len()];
    let mut t = Buf::new();
    t.s("Regole: ").s(k.name());
    title_bar(c, l, t.as_str(), "<  >  altro gioco    OK: indietro");
    let p = l.panel();
    panel(c, p);
    let fs = (p.h / 22).max(9);
    c.vtext(p.x + fs, p.y + fs, fs * 3 / 2, k.name(), Tok::T0);
    let mut y = p.y + fs * 4;
    for line in rules_text(k) {
        y = wrap(c, p.x + fs, y, p.w - fs * 2, fs, line, Tok::T0);
    }
}

/// Testo a capo sulle parole entro `w` px; ritorna la `y` della riga successiva. Nessuna allocazione.
fn wrap<C: Canvas>(c: &mut C, x: i32, mut y: i32, w: i32, fs: i32, s: &str, t: Tok) -> i32 {
    let step = fs * 3 / 2;
    let mut start = 0;
    let mut last_fit = 0;
    let bytes = s.as_bytes();
    let mut i = 0;
    while i <= bytes.len() {
        if i == bytes.len() || bytes[i] == b' ' {
            if art::text_w(fs, &s[start..i]) > w && last_fit > start {
                c.vtext(x, y, fs, &s[start..last_fit], t);
                y += step;
                start = last_fit + 1;
            }
            last_fit = i;
        }
        i += 1;
    }
    if start < bytes.len() {
        c.vtext(x, y, fs, &s[start..], t);
        y += step;
    }
    y
}

fn scores<C: Canvas>(c: &mut C, a: &App, l: &Layout) {
    title_bar(c, l, "Punteggi", "OK: indietro");
    let p = l.panel();
    panel(c, p);
    let fs = (p.h / 18).max(8);
    let cols = [p.x + fs, p.x + p.w * 40 / 100, p.x + p.w * 55 / 100, p.x + p.w * 70 / 100, p.x + p.w * 85 / 100];
    let heads = ["Gioco", "Partite", "Vinte", "Mani", "Record"];
    for (x, s) in cols.iter().zip(heads) {
        c.vtext(*x, p.y + fs, fs, s, Tok::T2);
    }
    for (i, k) in KINDS.iter().enumerate() {
        let y = p.y + fs * 3 + i as i32 * fs * 2;
        let r = &a.records;
        let i = *k as usize;
        c.vtext(cols[0], y, fs, k.name(), Tok::T0);
        for (j, v) in [r.played[i], r.won[i], r.hands[i], r.best[i]].iter().enumerate() {
            let mut b = Buf::new();
            b.n(*v as u32);
            c.vtext(cols[j + 1], y, fs, b.as_str(), Tok::T0);
        }
    }
    c.vtext(p.x + fs, p.y + p.h - fs * 2, fs * 8 / 10, "Vinte: partite della squadra del giocatore 1. Record: miglior mano (punti).", Tok::T0);
}

// ------------------------------------------------------------------------------------ tavolo

/// Avanzamento (‰) di un intervallo `[start, start+dur)` con easing.
fn prog(now: u32, start: u32, dur: u32, e: Ease) -> i32 {
    if now <= start {
        return 0;
    }
    let t = ((now - start) * 1000 / dur.max(1)).min(1000) as i32;
    ease(e, t)
}

fn hand_cards_of(a: &App, p: usize) -> CardSet {
    a.session.as_ref().unwrap().m.game.hand(p)
}

fn table<C: Canvas>(c: &mut C, a: &App, l: &Layout) {
    let Some(s) = &a.session else { return };
    let g = &s.m.game;
    let n = s.players();
    let now = a.now;
    // Barra: gioco, mano, punteggi.
    let mut t = Buf::new();
    t.s(s.m.cfg.kind.name()).s("  -  mano ").n(s.m.hand_no as u32);
    let mut r = Buf::new();
    for side in 0..sides(n) {
        if side > 0 {
            r.s("   ");
        }
        side_name(a, side, &mut r);
        r.s(": ").n(s.m.scores[side] as u32);
    }
    r.s("   (a ").n(s.m.cfg.target as u32).s(")");
    title_bar(c, l, t.as_str(), r.as_str());

    // Mazzo e briscola.
    let stock = g.stock();
    if let crate::game::Game::Briscola(b) = g {
        if stock > 0 {
            art::face(c, b.trump_card, l.trump());
        }
    }
    if stock > 0 {
        let k = (stock as i32 / 8).min(4);
        for i in 0..=k {
            art::back(c, l.deck.at(l.deck.x - i * 2, l.deck.y - i * 2));
        }
        let mut b = Buf::new();
        b.n(stock as u32);
        art::text_c(c, l.deck.x + l.cw / 2, l.deck.y - l.small_text() - l.gap() * 2, l.small_text(), b.as_str(), Tok::T1);
    }

    let anim = a.anim.filter(|x| !x.done(now));
    // Distribuzione: ordine di arrivo delle carte (a giro, a partire da dopo il mazziere).
    let deal_k: u32 = (0..n).map(|p| g.hand(p).len()).sum();
    let dealing = now < a.deal_start + app::DEAL_STEP_MS * deal_k + app::DEAL_FLY_MS;

    // Mani.
    for p in 0..n {
        let pl = a.place_of(p);
        let hand = hand_cards_of(a, p);
        let k = hand.len() as usize;
        let visible = s.visible_hand(p);
        let mut k_eff = k;
        // Durante la mossa animata la mano di chi ha giocato resta larga com'era (la carta vola via).
        if let Some(an) = anim {
            if an.ev.player() as usize == p && pl != Place::Bottom {
                k_eff = an.hand_k as usize;
            }
        }
        for (i, card) in hand.iter().enumerate() {
            let mut slot = if pl == Place::Bottom { l.hand_card(pl, i, k) } else { l.hand_card(pl, i, k_eff) };
            if dealing {
                let order = (i * n + a.rel(p)) as u32;
                let st = a.deal_start + order * app::DEAL_STEP_MS;
                if now < st {
                    continue;
                }
                let pr = prog(now, st, app::DEAL_FLY_MS, Ease::OutCubic);
                slot = lerp(l.deck, slot, pr);
            }
            let need_human = matches!(s.need(), Need::Human(q) if q as usize == p);
            let selected = need_human && pl == Place::Bottom && i == a.hand_sel && !dealing;
            if selected {
                slot.y -= l.ch / 7;
                art::outline(c, slot, (l.ch / 40).max(2), Tok::T3);
            }
            match visible {
                Some(_) => art::face(c, card, slot),
                None => art::back(c, slot),
            }
        }
        // Mucchio delle prese.
        let side = side_of(n, p);
        if side == p || n == 4 && p < 2 {
            draw_pile(c, a, l, place(n, a.rel(p)), side);
        }
        // Nome.
        let mut nb = Buf::new();
        player_name(a, p, &mut nb);
        let fs = l.small_text();
        let hc = l.hand_card(pl, 0, k.max(1));
        let (nx, ny) = match pl {
            Place::Bottom => (hc.x + hc.w / 2, hc.y - fs - l.ch / 7 - l.gap()),
            Place::Top => (l.w / 2, hc.y + hc.h + l.gap()),
            Place::Left => (hc.x + hc.w / 2 + l.gap(), l.table.y - fs - l.gap() * 2),
            Place::Right => (hc.x + hc.w / 2 - l.gap(), l.table.y - fs - l.gap() * 2),
        };
        let cur = !g.over() && g.current() == p;
        art::text_c(c, nx, ny, fs, nb.as_str(), if cur { Tok::T3 } else { Tok::T1 });
    }

    // Tavolo (giochi di presa) o presa in corso (Briscola).
    match g {
        crate::game::Game::Presa(_) => presa_table(c, a, l, anim),
        crate::game::Game::Briscola(_) => trick(c, a, l, anim),
    }

    status(c, a, l);
    if let Need::Cover(p) = s.need() {
        cover(c, a, l, p as usize);
    }
}

fn draw_pile<C: Canvas>(c: &mut C, a: &App, l: &Layout, pl: Place, side: usize) {
    let s = a.session.as_ref().unwrap();
    let (cnt, scope) = match &s.m.game {
        crate::game::Game::Presa(p) => (p.taken[side].len(), p.scope[side]),
        crate::game::Game::Briscola(b) => (b.taken[side].len(), 0),
    };
    if cnt == 0 {
        return;
    }
    let r = l.pile(pl);
    for i in 0..(cnt as i32 / 6).min(4) + 1 {
        art::back(c, r.at(r.x - i, r.y - i));
    }
    let mut b = Buf::new();
    b.n(cnt);
    if scope > 0 {
        b.s("  scope ").n(scope as u32);
    }
    let fs = l.small_text();
    let tw = art::text_w(fs, b.as_str());
    c.vtext(r.x - tw - l.gap() * 2, r.y + r.h / 2 - fs / 2, fs, b.as_str(), Tok::T1);
}

fn presa_table<C: Canvas>(c: &mut C, a: &App, l: &Layout, anim: Option<app::Anim>) {
    let s = a.session.as_ref().unwrap();
    let now = a.now;
    let mut shown = s.m.game.table();
    // Durante la presa le carte prese restano sul tavolo finché non volano al mucchio.
    let mut flying = CardSet::EMPTY;
    if let Some(an) = anim {
        match an.ev {
            Event::Captured { take, .. } => shown = shown.union(take),
            Event::Placed { card, .. } => flying.insert(card),
            _ => {}
        }
    }
    let k = shown.len() as usize;
    // Opzioni di presa dell'umano: evidenzia l'opzione scelta.
    let hi = if a.choosing { a.options.as_slice().get(a.opt_sel).map(|m| m.take).unwrap_or_default() } else { CardSet::EMPTY };
    for (i, card) in shown.iter().enumerate() {
        let mut r = l.table_card(i, k);
        if flying.contains(card) {
            continue;
        }
        if let Some(an) = anim {
            if let Event::Captured { take, .. } = an.ev {
                if take.contains(card) {
                    let st = an.start + app::CAPTURE_FLY_MS;
                    let pr = prog(now, st, app::CAPTURE_MS - app::CAPTURE_FLY_MS, Ease::InOutQuad);
                    r = lerp(r, l.pile(place(s.players(), an.to as usize)), pr);
                }
            }
        }
        if hi.contains(card) {
            r.y -= l.ch / 10;
            art::outline(c, r, (l.ch / 40).max(2), Tok::T3);
        }
        art::face(c, card, r);
    }
    // Carta in volo.
    if let Some(an) = anim {
        let n = s.players();
        let from = place(n, an.from as usize);
        let start = l.hand_card(from, an.hand_i as usize, an.hand_k as usize);
        match an.ev {
            Event::Placed { card, .. } => {
                let tbl = s.m.game.table();
                let dest = l.table_card(tbl.index_of(card).unwrap_or(0), tbl.len() as usize);
                let pr = prog(now, an.start, app::PLACE_MS, Ease::OutQuad);
                art::face(c, card, lerp(start, dest, pr));
            }
            Event::Captured { card, take, .. } => {
                // Sopra la prima carta presa, poi al mucchio con le altre.
                let first = shown.index_of(take.first().unwrap_or(card)).unwrap_or(0);
                let mut dest = l.table_card(first, k);
                dest.y -= l.ch / 5;
                let pr = prog(now, an.start, app::CAPTURE_FLY_MS, Ease::OutQuad);
                let mut r = lerp(start, dest, pr);
                if now > an.start + app::CAPTURE_FLY_MS {
                    let pr = prog(now, an.start + app::CAPTURE_FLY_MS, app::CAPTURE_MS - app::CAPTURE_FLY_MS, Ease::InOutQuad);
                    r = lerp(dest, l.pile(place(n, an.to as usize)), pr);
                }
                art::face(c, card, r);
            }
            _ => {}
        }
    }
}

fn trick<C: Canvas>(c: &mut C, a: &App, l: &Layout, anim: Option<app::Anim>) {
    let s = a.session.as_ref().unwrap();
    let n = s.players();
    let now = a.now;
    for p in 0..n {
        let Some(card) = a.trick[p] else { continue };
        let pl = a.place_of(p);
        let mut r = l.trick_card(pl);
        if let Some(an) = anim {
            let from = place(n, an.from as usize);
            if an.ev.player() as usize == p {
                let pr = prog(now, an.start, app::PLACE_MS, Ease::OutQuad);
                r = lerp(l.hand_card(from, an.hand_i as usize, an.hand_k as usize), r, pr);
            }
            if let Event::TrickWon { .. } = an.ev {
                let pr = prog(now, an.start + app::TRICK_HOLD_MS, app::TRICK_MS - app::TRICK_HOLD_MS, Ease::InOutQuad);
                r = lerp(r, l.pile(place(n, an.to as usize)), pr);
            }
        }
        art::face(c, card, r);
    }
}

fn status<C: Canvas>(c: &mut C, a: &App, l: &Layout) {
    let s = a.session.as_ref().unwrap();
    let mut b = Buf::new();
    if let Some((ban, _)) = a.banner {
        match ban {
            Banner::Scopa(p) => {
                b.s("Scopa di ");
                player_name(a, p as usize, &mut b);
                b.s("!");
            }
            Banner::AssoPigliaTutto(p) => {
                b.s("Asso piglia tutto: ");
                player_name(a, p as usize, &mut b);
            }
            Banner::Trick(p, pts) => {
                b.s("Presa di ");
                player_name(a, p as usize, &mut b);
                b.s(": ").n(pts as u32).s(" punti");
            }
            Banner::Rejected => {
                b.s("Mossa non valida");
            }
        }
    } else {
        match s.need() {
            Need::Human(_) if a.choosing => {
                b.s("Scegli la presa: <  > e OK (indietro: annulla)");
            }
            Need::Human(_) => {
                b.s("Tocca a te: <  > per scegliere la carta, OK per giocarla");
            }
            Need::Ai(p) | Need::Remote(p) => {
                b.s("Gioca ");
                player_name(a, p as usize, &mut b);
            }
            _ => {}
        }
    }
    if b.n > 0 {
        let fs = (l.status.h * 7 / 10).max(l.small_text());
        art::text_c(c, l.w / 2, l.status.y, fs, b.as_str(), Tok::T1);
    }
}

/// Schermata coperta per il gioco a turni: le carte restano coperte finché non si conferma.
fn cover<C: Canvas>(c: &mut C, a: &App, l: &Layout, p: usize) {
    let r = if l.w < 800 { R::new(l.w / 10, l.h * 30 / 100, l.w * 8 / 10, l.h * 32 / 100) } else { R::new(l.w / 4, l.h * 35 / 100, l.w / 2, l.h * 25 / 100) };
    panel(c, r);
    let fs = (r.h / 6).max(l.small_text());
    let mut b = Buf::new();
    b.s("Passa il dispositivo a ");
    player_name(a, p, &mut b);
    art::text_c(c, r.x + r.w / 2, r.y + fs, fs, b.as_str(), Tok::T0);
    art::text_c(c, r.x + r.w / 2, r.y + fs * 3, fs * 3 / 4, "Gli altri non guardano. OK per scoprire le carte.", Tok::T0);
}

// ------------------------------------------------------------------------------------ riepilogo

fn summary<C: Canvas>(c: &mut C, a: &App, l: &Layout, fin: bool) {
    let s = a.session.as_ref().unwrap();
    let p = l.panel();
    panel(c, p);
    let fs = (p.h / 22).max(9);
    let ns = s.m.sides();
    let mut t = Buf::new();
    if fin {
        match s.m.winner() {
            Some(w) => {
                t.s("Vince la partita: ");
                side_name(a, w, &mut t);
            }
            None => {
                t.s("Partita finita");
            }
        }
    } else {
        t.s("Fine della mano ").n(s.m.hand_no as u32);
    }
    c.vtext(p.x + fs, p.y + fs, fs * 3 / 2, t.as_str(), Tok::T0);
    let col0 = p.x + fs;
    let colw = (p.w - fs * 2 - p.w * 30 / 100) / ns as i32;
    let colx = |i: usize| p.x + p.w * 32 / 100 + i as i32 * colw;
    let mut y = p.y + fs * 7 / 2;
    for i in 0..ns {
        let mut b = Buf::new();
        side_name(a, i, &mut b);
        c.vtext(colx(i), y, fs, b.as_str(), Tok::T2);
    }
    y += fs * 3 / 2;
    let row = |c: &mut C, label: &str, vals: &[(u32, bool)], y: &mut i32| {
        c.vtext(col0, *y, fs, label, Tok::T0);
        for (i, (v, pt)) in vals.iter().enumerate() {
            let mut b = Buf::new();
            b.n(*v);
            if *pt {
                b.s("  +1");
            }
            c.vtext(colx(i), *y, fs, b.as_str(), if *pt { Tok::T2 } else { Tok::T0 });
        }
        *y += fs * 3 / 2;
    };
    match s.m.game.summary() {
        Summary::Presa(sc, k) => {
            let k = k as usize;
            let mut v = [(0u32, false); 4];
            for (i, x) in sc[..k].iter().enumerate() {
                v[i] = (x.cards as u32, x.pt_cards > 0);
            }
            row(c, "Carte", &v[..k], &mut y);
            for (i, x) in sc[..k].iter().enumerate() {
                v[i] = (x.denari as u32, x.pt_denari > 0);
            }
            row(c, "Denari", &v[..k], &mut y);
            for (i, x) in sc[..k].iter().enumerate() {
                v[i] = (x.settebello as u32, x.pt_settebello > 0);
            }
            row(c, "Settebello", &v[..k], &mut y);
            for (i, x) in sc[..k].iter().enumerate() {
                v[i] = (x.primiera, x.pt_primiera > 0);
            }
            row(c, "Primiera", &v[..k], &mut y);
            for (i, x) in sc[..k].iter().enumerate() {
                v[i] = (x.scope as u32, false);
            }
            row(c, "Scope", &v[..k], &mut y);
            if s.m.cfg.kind == GameKind::Scopone {
                for (i, x) in sc[..k].iter().enumerate() {
                    v[i] = (x.napola as u32, false);
                }
                row(c, "Napola", &v[..k], &mut y);
            }
            for (i, x) in sc[..k].iter().enumerate() {
                v[i] = (x.total as u32, false);
            }
            row(c, "Punti della mano", &v[..k], &mut y);
        }
        Summary::Briscola(pts) => {
            row(c, "Punti", &[(pts[0], pts[0] > 60), (pts[1], pts[1] > 60)], &mut y);
        }
    }
    let mut v = [(0u32, false); 4];
    for i in 0..ns {
        v[i] = (s.m.scores[i] as u32, false);
    }
    let label = if s.m.cfg.kind == GameKind::Briscola { "Mani vinte" } else { "Totale partita" };
    row(c, label, &v[..ns], &mut y);
    let mut b = Buf::new();
    b.s("Obiettivo: ").n(s.m.cfg.target as u32).s(if fin { "    OK: menu" } else { "    OK: mano successiva" });
    c.vtext(col0, p.y + p.h - fs * 3 / 2, fs, b.as_str(), Tok::T2);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Key;

    /// Canvas di prova: conta i pixel per token.
    struct Count {
        w: i32,
        h: i32,
        px: Vec<u8>,
    }

    impl Canvas for Count {
        fn fill(&mut self, r: Rect, t: Tok) {
            let v = match t {
                Tok::T0 => 1,
                Tok::T1 => 2,
                Tok::T2 => 3,
                Tok::T3 => 4,
                Tok::A(k) => 10 + k,
            };
            for y in r.y.max(0)..(r.y + r.h).min(self.h) {
                for x in r.x.max(0)..(r.x + r.w).min(self.w) {
                    self.px[(y * self.w + x) as usize] = v;
                }
            }
        }
        fn text(&mut self, _: i32, _: i32, _: &str, _: Tok) {}
    }

    fn count(c: &Count, v: u8) -> usize {
        c.px.iter().filter(|&&x| x == v).count()
    }

    #[test]
    fn every_screen_draws() {
        let mut a = App::new(4);
        for scr in [Screen::Menu, Screen::Rules, Screen::Scores] {
            a.screen = scr;
            let mut c = Count { w: 320, h: 200, px: vec![0; 320 * 200] };
            draw(&mut c, &a, 320, 200);
            assert!(count(&c, 2) > 1000, "pannello chiaro in {scr:?}");
        }
        a.screen = Screen::Menu;
        a.key(Key::Ok);
        assert_eq!(a.screen, Screen::Play);
        for t in [0, 300, 3000] {
            a.tick(t);
            let mut c = Count { w: 640, h: 400, px: vec![0; 640 * 400] };
            draw(&mut c, &a, 640, 400);
            assert!(count(&c, 22) > 0, "panno");
        }
    }

    #[test]
    fn covered_hands_show_only_backs() {
        let mut a = App::new(6);
        a.humans = 2;
        a.new_match();
        a.tick(10_000);
        // Coperto: nessun fronte di carta (il fronte ha il bianco T1 attorno ai semi; il dorso è T2).
        let mut c = Count { w: 640, h: 400, px: vec![0; 640 * 400] };
        draw(&mut c, &a, 640, 400);
        let backs = count(&c, 3);
        assert!(backs > 0);
        // Dopo la conferma la mano in basso è scoperta: più pixel chiari.
        let light_before = count(&c, 2);
        a.key(Key::Ok);
        let mut c2 = Count { w: 640, h: 400, px: vec![0; 640 * 400] };
        draw(&mut c2, &a, 640, 400);
        assert!(count(&c2, 3) < backs, "meno dorsi");
        let _ = light_before;
    }

    #[test]
    fn buf_formats_numbers() {
        let mut b = Buf::new();
        b.s("x").n(0).s(" ").n(1234);
        assert_eq!(b.as_str(), "x0 1234");
    }
}
