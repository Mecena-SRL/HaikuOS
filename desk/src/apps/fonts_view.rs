//! Caratteri, come GNOME Caratteri e il Visualizzatore di font di KDE: i caratteri che il sistema ha
//! davvero, ognuno scritto col suo disegno, e per ognuno l'alfabeto, le misure, una prova da scrivere
//! e che cosa contiene. Non c'è niente da gestire: i caratteri di sistema sono incorporati.
use super::mini::Hits;
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::icons::Sym;
use crate::input::{Key, Mods};
use crate::lang::{say, tr};
use crate::paint::Painter;
use crate::text::{Face, Weight};
use crate::lato::{El, Lato, Segno, Voce};
use crate::ui;
use alloc::string::String;
use alloc::vec::Vec;
use alloc::{format, vec};

struct Fam {
    name: &'static str,
    role: &'static str,
    uso: &'static str,
    face: Face,
}

/// I caratteri incorporati (`desk/src/text.rs`, `haiku-gui`), tutti SIL Open Font License 1.1.
const FAMS: [Fam; 7] = [
    Fam { name: "Inter", role: "Interfaccia", uso: "Menu, pulsanti, finestre e testi di tutto il sistema", face: Face::Ui },
    Fam { name: "Atkinson Hyperlegible", role: "Leggibilità", uso: "Pensato per chi vede poco: si usa all'avvio e quando Inter manca", face: Face::Hyper },
    Fam { name: "Source Serif 4", role: "Titoli", uso: "Il nome delle app e i titoli delle pagine", face: Face::Title },
    Fam { name: "JetBrains Mono", role: "Codice", uso: "Terminale e codice, con le cifre allineate", face: Face::Mono },
    Fam { name: "Courier Prime", role: "Macchina da scrivere", uso: "Per lettere e copioni", face: Face::Typewriter },
    Fam { name: "Comic Neue", role: "Fumetto", uso: "Per testi leggeri e giochi", face: Face::Comic },
    Fam { name: "Caveat", role: "A mano", uso: "Per note e dediche come scritte a penna", face: Face::Script },
];

/// Che cosa si controlla che il carattere contenga: nome e una lettera di prova.
const SCRIPTS: [(&str, char); 5] = [("Latino", 'è'), ("Greco", 'α'), ("Cirillico", 'ж'), ("Euro", '€'), ("Frecce", '→')];

const SIZES: [i32; 9] = [12, 16, 20, 24, 28, 36, 48, 64, 96];
const NORMAL_SIZE: usize = 4;
const MAX_TEST: usize = 160;
/// Voci di menu: fuori da 1-52 e 900-999, che sono del sistema.
const COPY: u16 = 1510;
const BIGGER: u16 = 1511;
const SMALLER: u16 = 1512;
const NORMAL: u16 = 1513;
const CLEAR: u16 = 1514;
const SIDE: u16 = 1515;
/// Aree: 0-6 le famiglie, poi le frecce della finestra stretta e i pulsanti di misura.
const PREV: u16 = 20;
const NEXT: u16 = 21;
const BAR_H: i32 = 44;
const SAID: u32 = 2200;

pub struct FontsView {
    pub sel: usize,
    /// Misura della prova (indice in `SIZES`).
    pub size: usize,
    /// Quel che si scrive per provare.
    pub test: String,
    scroll: i32,
    total: i32,
    view: i32,
    barra: Lato,
    /// La famiglia scelta va resa visibile nell'elenco al prossimo disegno.
    reveal: bool,
    wide: bool,
    /// Barra laterale: chiusa dal suo tasto; aperta sopra il contenuto, nel foglio stretto.
    chiusa: bool,
    sopra: bool,
    list: Rect,
    hits: Hits,
    said: Option<u32>,
}

impl FontsView {
    pub fn new() -> FontsView {
        FontsView { sel: 0, size: NORMAL_SIZE, test: String::new(), scroll: 0, total: 0, view: 0, barra: Lato::default(), reveal: false, wide: true, chiusa: false, sopra: false, list: Rect::new(0, 0, 0, 0), hits: Hits::default(), said: None }
    }

    /// L'elenco nell'isola di sistema: ogni nome col suo disegno, sotto a che serve.
    fn elenco(&mut self, cx: &mut Ctx, p: &mut Painter, l: Rect) {
        self.list = l;
        if core::mem::take(&mut self.reveal) {
            self.barra.mostra = Some(self.sel as u16);
        }
        let grande = cx.th.fs + 3;
        let els: Vec<El> = FAMS.iter().enumerate().map(|(i, f)| El::Voce(Voce::new(i as u16, Segno::No, f.name, i == self.sel).sotto(f.role.into(), false).carattere(f.face, grande))).collect();
        self.barra.righe(cx, p, l.y + 6, &els);
    }

    fn pick(&mut self, i: usize) {
        let i = i.min(FAMS.len() - 1);
        if i != self.sel {
            (self.sel, self.scroll, self.reveal) = (i, 0, true);
        }
    }
}

impl Default for FontsView {
    fn default() -> Self {
        Self::new()
    }
}

/// Il testo a capo entro `w` (punti) nel carattere `face`, una stringa per riga.
fn wrap(p: &mut Painter, w: i32, px: i32, s: &str, face: Face) -> Vec<String> {
    let ch: Vec<char> = s.chars().collect();
    let st = p.stops(px, s, face, Weight::Regular);
    let mut out = Vec::new();
    let mut a = 0;
    while a < ch.len() {
        let (mut b, mut sp) = (a, None);
        while b < ch.len() && st[b + 1] - st[a] <= w {
            if ch[b] == ' ' {
                sp = Some(b);
            }
            b += 1;
        }
        let cut = if b >= ch.len() { b } else { sp.map_or(b.max(a + 1), |i| i + 1) };
        out.push(String::from(ch[a..cut].iter().collect::<String>().trim_end()));
        a = cut;
    }
    out
}

/// Righe a capo di `s` dentro una scheda: la disegna se `draw`, e ritorna dove finisce.
#[allow(clippy::too_many_arguments)]
fn lines(p: &mut Painter, x: i32, y: i32, w: i32, px: i32, s: &str, c: Color, face: Face, draw: bool) -> i32 {
    let lh = px * 5 / 4 + 3;
    let rows = wrap(p, w, px, s, face);
    if draw {
        for (i, l) in rows.iter().enumerate() {
            p.text_raw(x, y + i as i32 * lh, px, l, c, face, Weight::Regular);
        }
    }
    y + rows.len() as i32 * lh
}

impl App for FontsView {
    fn kind(&self) -> AppKind {
        AppKind::Fonts
    }
    fn title(&self, _fs: &Fs) -> String {
        tr("Caratteri").into()
    }
    fn size(&self) -> (i32, i32) {
        (760, 580)
    }
    fn min_size(&self) -> (i32, i32) {
        (240, 240)
    }
    fn typing(&self) -> bool {
        true
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.hits.clear();
        self.view = r.h;
        self.wide = crate::stile::lato_a_fianco(r.w);
        self.sopra &= !self.wide;
        self.list = Rect::default();
        self.barra.togli();
        let (l, det) = r.split_left(ui::larghi(p, r.w, [self.wide && !self.chiusa, false])[0]);
        if !l.is_empty() {
            let l = self.barra.isola(p, l, &th);
            self.elenco(cx, p, l);
        }
        let top = det.y + if self.wide { 0 } else { BAR_H };
        let view = Rect::new(det.x, top, det.w, det.b() - top);
        self.scroll = self.scroll.clamp(0, (self.total - view.h).max(0));
        let m = if det.w >= 340 { 24 } else { 12 };
        let (colw, f) = ((det.w - 2 * m).min(560), &FAMS[self.sel]);
        let x = det.x + (det.w - colw) / 2;
        let old = p.clip_to(view);
        let mut y = top + 14 - self.scroll;
        // Nome nel suo carattere, sotto a che serve e quali pesi ha.
        if self.wide {
            p.fit_raw(x, y, 28, f.name, th.text, colw, f.face, Weight::Regular);
            y += 38;
        }
        let stile = if f.face == Face::Ui { "Regular e Semigrassetto" } else { "Regular" };
        p.text_fit(x, y, th.fs_small, &format!("{} · {}", tr(f.role), tr(stile)), th.text2, colw, Weight::Regular);
        y += th.fs_small + 24;
        let pad = 14;
        let iw = colw - 2 * pad;
        // Prova: quel che si scrive, alla misura scelta; se nulla, una frase d'esempio.
        p.text(x + 4, y, th.fs_small, tr("Prova"), th.text2);
        let (bw, by) = (34, y - 6);
        let (minus, plus) = (Rect::new(x + colw - 2 * bw - 6, by, bw, 26), Rect::new(x + colw - bw, by, bw, 26));
        p.text_raw(minus.x - 52, y, th.fs_small, &format!("{} px", SIZES[self.size]), th.text3, Face::Ui, Weight::Regular);
        for (b, l, id) in [(minus, "A−", SMALLER), (plus, "A+", BIGGER)] {
            if b.b() > view.y && b.y < view.b() {
                self.hits.button(p, &th, b, l, false, id);
            }
        }
        if self.test.is_empty() {
            let hint = tr("scrivi per cambiare il testo");
            let tw = p.text_w(th.fs_small, "Prova") + 12;
            p.text_fit(x + 4 + tw, y, th.fs_small, hint, th.text3, (minus.x - 60 - x - 4 - tw).max(0), Weight::Regular);
        }
        y += 28;
        let txt = if self.test.is_empty() { say("Quel fez sghembo copre davanti.", "The quick brown fox jumps over the lazy dog.") } else { self.test.as_str() };
        let h = (lines(p, 0, 0, iw, SIZES[self.size], txt, 0, f.face, false) + 2 * pad - 3).max(60);
        let card = Rect::new(x, y, colw, h);
        ui::group(p, card, &th);
        lines(p, card.x + pad, card.y + pad - 3, iw, SIZES[self.size], txt, th.text, f.face, true);
        y = card.b() + 18;
        // Alfabeto e cifre.
        p.text(x + 4, y, th.fs_small, tr("Alfabeto"), th.text2);
        y += th.fs_small + 8;
        let px = if colw < 300 { 16 } else { 22 };
        let abc = ["ABCDEFGHIJKLMNOPQRSTUVWXYZ", "abcdefghijklmnopqrstuvwxyz", "0123456789 .,;:!?&@€%()"];
        let hh = abc.iter().fold(0, |y, s| lines(p, 0, y, iw, px, s, 0, f.face, false));
        let card = Rect::new(x, y, colw, hh + 2 * pad - 3);
        ui::group(p, card, &th);
        let mut ly = card.y + pad - 3;
        for s in abc {
            ly = lines(p, card.x + pad, ly, iw, px, s, th.text, f.face, true);
        }
        y = card.b() + 18;
        // Misure.
        p.text(x + 4, y, th.fs_small, tr("Misure"), th.text2);
        y += th.fs_small + 8;
        let sample = say("Quel fez sghembo copre davanti.", "The quick brown fox jumps over the lazy dog.");
        let sizes: &[i32] = if colw < 300 { &[12, 18, 28] } else { &[12, 18, 24, 36] };
        let lw = 34;
        let hh = sizes.iter().fold(0, |y, &s| lines(p, 0, y, iw - lw, s, sample, 0, f.face, false) + 8);
        let card = Rect::new(x, y, colw, hh + 2 * pad - 8);
        ui::group(p, card, &th);
        let mut ly = card.y + pad;
        for &s in sizes {
            p.text_raw(card.x + pad, ly + (s * 5 / 4 - th.fs_small) / 2, th.fs_small, &format!("{s}"), th.text3, Face::Ui, Weight::Regular);
            ly = lines(p, card.x + pad + lw, ly, iw - lw, s, sample, th.text, f.face, true) + 8;
        }
        y = card.b() + 18;
        // Che contiene.
        let found: Vec<&str> = SCRIPTS.iter().filter(|s| p.fonts.as_ref().is_some_and(|fo| fo.covers(f.face, s.1))).map(|s| tr(s.0)).collect();
        let rows = [("Si usa per", String::from(tr(f.uso))), ("Contiene", found.join(", ")), ("Licenza", String::from("SIL Open Font License 1.1"))];
        let lw = (colw * 28 / 100).max(88);
        let hs: Vec<i32> = rows.iter().map(|r| lines(p, 0, 0, iw - lw, th.fs, &r.1, 0, Face::Ui, false) + 14).collect();
        let card = Rect::new(x, y, colw, hs.iter().sum());
        ui::group(p, card, &th);
        let mut ry = card.y;
        for (i, (r, h)) in rows.iter().zip(&hs).enumerate() {
            if i > 0 {
                p.rrect(Rect::new(card.x + 12, ry, card.w - 24, 1), 0, th.sep);
            }
            p.text_fit(card.x + pad, ry + 7, th.fs_small.max(th.fs - 1), tr(r.0), th.text2, lw - 8, Weight::Regular);
            lines(p, card.x + pad + lw, ry + 7, iw - lw, th.fs, &r.1, th.text, Face::Ui, true);
            ry += h;
        }
        y = card.b() + 22;
        self.total = y + self.scroll - top;
        p.restore(old);
        ui::scrollbar(p, view, self.total, view.h, self.scroll, &th);
        // Finestra stretta: niente elenco, le frecce passano da un carattere all'altro.
        if !self.wide {
            let bar = Rect::new(det.x, det.y, det.w, BAR_H);
            p.fill(bar, th.window);
            p.rrect(Rect::new(bar.x, bar.b() - 1, bar.w, 1), 0, th.sep);
            p.center_ex(Rect::new(bar.x + 48, bar.y, bar.w - 96, BAR_H), th.fs + 3, f.name, th.text, f.face, Weight::Regular);
            for (i, id) in [(0, PREV), (1, NEXT)] {
                let b = Rect::new(if i == 0 { bar.x + 4 } else { bar.r() - 44 }, bar.y, 40, BAR_H);
                let on = if i == 0 { self.sel > 0 } else { self.sel + 1 < FAMS.len() };
                let (cx0, cy, d) = (b.cx(), b.cy(), if i == 0 { -1 } else { 1 });
                let c = if on { th.text } else { th.spento };
                p.line(cx0 - 3 * d, cy - 7, cx0 + 3 * d, cy, 36, c);
                p.line(cx0 + 3 * d, cy, cx0 - 3 * d, cy + 7, 36, c);
                self.hits.area(b, id);
            }
        }
        if self.sopra {
            let (_, l) = ui::sopra(p, r, 0, &th);
            self.barra.sul(l);
            self.elenco(cx, p, l);
        }
        if self.said.is_some_and(|t| cx.now_ms.wrapping_sub(t) < SAID) {
            ui::biglietto(p, r, tr("Nome copiato"), false, &th);
        }
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        // Aperta sopra: la riga sceglie, fuori si chiude.
        if core::mem::take(&mut self.sopra) {
            return self.pick(self.barra.hit(x, y).map_or(self.sel, usize::from));
        }
        match self.hits.at(x, y).or(self.barra.hit(x, y)) {
            Some(i) if (i as usize) < FAMS.len() => self.pick(i as usize),
            Some(PREV) => self.pick(self.sel.saturating_sub(1)),
            Some(NEXT) => self.pick(self.sel + 1),
            Some(SMALLER) => self.menu(cx, SMALLER),
            Some(BIGGER) => self.menu(cx, BIGGER),
            _ => {}
        }
    }
    fn wheel(&mut self, _cx: &mut Ctx, x: i32, y: i32, d: i32) {
        if !self.barra.wheel(x, y, d) {
            self.scroll = (self.scroll - d * 16).clamp(0, (self.total - self.view).max(0));
        }
    }
    fn claims(&self, k: Key, m: Mods) -> bool {
        m.ctrl && !m.sup && !m.alt && matches!(k, Key::Char('c' | '+' | '=' | '-' | '0'))
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if m.ctrl || m.sup || m.alt {
            match k {
                Key::Char('c') if m.ctrl => self.menu(cx, COPY),
                Key::Char('+' | '=') if m.ctrl => self.menu(cx, BIGGER),
                Key::Char('-') if m.ctrl => self.menu(cx, SMALLER),
                Key::Char('0') if m.ctrl => self.menu(cx, NORMAL),
                _ => return false,
            }
            return true;
        }
        let (max, page) = ((self.total - self.view).max(0), (self.view - 40).max(40));
        match k {
            Key::Char(c) if !c.is_control() => {
                if self.test.chars().count() < MAX_TEST {
                    self.test.push(c);
                    self.scroll = self.scroll.min(max);
                }
            }
            Key::Backspace => {
                self.test.pop();
            }
            Key::Esc if self.sopra => self.sopra = false,
            Key::Esc if !self.test.is_empty() => self.test.clear(),
            Key::Left => self.pick(self.sel.saturating_sub(1)),
            Key::Right => self.pick(self.sel + 1),
            Key::Tab => self.pick((self.sel + 1) % FAMS.len()),
            Key::Up if self.wide => self.pick(self.sel.saturating_sub(1)),
            Key::Down if self.wide => self.pick(self.sel + 1),
            Key::Up => self.scroll = (self.scroll - 40).max(0),
            Key::Down => self.scroll = (self.scroll + 40).min(max),
            Key::PgUp => self.scroll = (self.scroll - page).max(0),
            Key::PgDn => self.scroll = (self.scroll + page).min(max),
            Key::Home => self.scroll = 0,
            Key::End => self.scroll = max,
            _ => return false,
        }
        true
    }
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        self.said.is_some_and(|t| cx.now_ms.wrapping_sub(t) < SAID + 100)
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        vec![(
            "Carattere",
            vec![
                MenuItem::new("Copia il nome", "Ctrl C", COPY).sym(Sym::Copy),
                MenuItem::sep(),
                MenuItem::new("Più grande", "Ctrl +", BIGGER).sym(Sym::Plus).enabled(self.size + 1 < SIZES.len()),
                MenuItem::new("Più piccola", "Ctrl −", SMALLER).sym(Sym::Minus).enabled(self.size > 0),
                MenuItem::new("Misura predefinita", "Ctrl 0", NORMAL).enabled(self.size != NORMAL_SIZE),
                MenuItem::sep(),
                MenuItem::new("Cancella la prova", "Esc", CLEAR).enabled(!self.test.is_empty()),
                MenuItem::new("Barra laterale", "F9", SIDE).on(if self.wide { !self.chiusa } else { self.sopra }),
            ],
        )]
    }
    fn lati(&self) -> [Option<(u16, bool)>; 3] {
        [Some((SIDE, if self.wide { !self.chiusa } else { self.sopra })), None, None]
    }
    fn head(&self) -> Vec<MenuItem> {
        vec![MenuItem::new("Copia il nome", "", COPY).sym(Sym::Copy)]
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        match id {
            COPY => {
                *cx.clip = FAMS[self.sel].name.into();
                self.said = Some(cx.now_ms);
            }
            BIGGER => self.size = (self.size + 1).min(SIZES.len() - 1),
            SMALLER => self.size = self.size.saturating_sub(1),
            NORMAL => self.size = NORMAL_SIZE,
            CLEAR => self.test.clear(),
            SIDE if self.wide => self.chiusa = !self.chiusa,
            SIDE => self.sopra = !self.sopra,
            _ => {}
        }
    }
}
