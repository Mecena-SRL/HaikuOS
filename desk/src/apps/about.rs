//! Informazioni su HaikuOS, come le Informazioni di GNOME e il Centro informazioni di KDE: logo e
//! versione, poi che macchina è (processore, memoria, grafica, schermo) e che sistema c'è sopra.
//! La macchina la descrive il kernel (`sysinfo`); senza kernel restano schermo e sistema.
//! «Copia i dettagli» mette tutto negli appunti come testo, per chi deve segnalare un problema;
//! «Aggiornamenti…» apre le Impostazioni sulla pagina Sistema.
use super::mini::Hits;
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::icons::{draw_logo, Sym};
use crate::input::{Key, Mods};
use crate::lang::{say, tr};
use crate::paint::Painter;
use crate::sysinfo::{self, Hw};
use crate::text::{Face, Weight};
use crate::{ui, updates};
use alloc::string::String;
use alloc::vec::Vec;
use alloc::{format, vec};

/// Voci di menu: fuori da 1-52 e 900-999, che sono del sistema.
const COPY: u16 = 1500;
const UPDATES: u16 = 1501;
/// Quanto resta il «copiato» (ms).
const SAID: u32 = 2200;

/// Una riga: cosa, valore e, sotto in piccolo, il dettaglio.
struct Row {
    label: &'static str,
    value: String,
    detail: String,
}

impl Row {
    fn new(label: &'static str, value: String) -> Row {
        Row { label, value, detail: String::new() }
    }
}

pub struct About {
    scroll: i32,
    total: i32,
    view: i32,
    hits: Hits,
    /// Quando si è copiato (`now_ms`), per dirlo per un attimo.
    said: Option<u32>,
    /// La macchina e la copia in uso si chiedono una volta, all'apertura: la seconda legge il disco.
    hw: Option<Hw>,
    slot: Option<char>,
}

impl About {
    pub fn new() -> About {
        let slot = updates::Updates::new().slots().map(|(s, _)| (s as char).to_ascii_uppercase());
        About { scroll: 0, total: 0, view: 0, hits: Hits::default(), said: None, hw: sysinfo::get(), slot }
    }
}

impl Default for About {
    fn default() -> Self {
        Self::new()
    }
}

/// Memoria: «512 MB», «15,6 GB».
pub(crate) fn mem(mb: u32) -> String {
    if mb < 1024 {
        // La mappa della memoria toglie qualche MB: 511 si legge 512.
        return format!("{} MB", (mb + 4) / 8 * 8);
    }
    let t = (mb * 10 + 512) / 1024;
    format!("{}{}{} GB", t / 10, say(",", "."), t % 10)
}

/// Da quanto è acceso: «meno di un minuto», «5 min», «2 h 5 min», «1 g 4 h».
pub(crate) fn since(ms: u32) -> String {
    let m = ms / 60_000;
    match m {
        0 => say("meno di un minuto", "under a minute").into(),
        1..=59 => format!("{m} min"),
        60..=1439 => format!("{} h {} min", m / 60, m % 60),
        _ => format!("{} {} {} h", m / 1440, say("g", "d"), m % 1440 / 60),
    }
}

fn arch(hw: &Option<Hw>) -> &'static str {
    match hw.as_ref().map_or("", |h| h.arch) {
        "" if cfg!(target_arch = "aarch64") => "ARM64",
        "" if cfg!(target_arch = "x86_64") => "x86-64",
        a => a,
    }
}

/// Le due liste di righe: la macchina e il sistema.
fn groups(cx: &Ctx, hw: &Option<Hw>, slot: Option<char>) -> Vec<(&'static str, Vec<Row>)> {
    let mut pc = Vec::new();
    if let Some(h) = hw {
        let name = if h.cpu.is_empty() { arch(hw).into() } else { h.cpu.clone() };
        let mut r = Row::new("Processore", if h.cores > 0 { format!("{name} · {} {}", h.cores, say("core", "cores")) } else { name });
        r.detail = h.cpu_detail.clone();
        pc.push(r);
        if h.ram_mb > 0 {
            pc.push(Row::new("Memoria", mem(h.ram_mb)));
        }
    }
    match hw.as_ref().filter(|h| !h.gpus.is_empty()) {
        Some(h) => pc.extend(h.gpus.iter().map(|g| Row::new("Grafica", g.clone()))),
        None => pc.push(Row::new("Grafica", tr("Compositore software").into())),
    }
    pc.extend(hw.iter().flat_map(|h| &h.audio).map(|a| Row::new("Audio", a.clone())));
    pc.push(Row::new("Schermo", format!("{} × {} {} · {}", cx.screen.0, cx.screen.1, say("punti", "points"), tr(cx.forma.nome()))));
    let mut sys = vec![Row::new("Kernel", format!("{}, {}", arch(hw), say("monolite orizzontale", "horizontal monolith")))];
    if let Some(s) = slot {
        sys.push(Row::new("Copia in uso", format!("{s}")));
    }
    sys.push(Row::new("Ambiente", "Carta e luce".into()));
    sys.push(Row::new("Lingua", if crate::lang::get() == crate::lang::Lang::En { "English" } else { "Italiano" }.into()));
    sys.push(Row::new("In funzione da", since(cx.now_ms)));
    vec![("Questo computer", pc), ("Sistema", sys)]
}

/// Tutto in testo, per gli appunti.
fn report(cx: &Ctx, hw: &Option<Hw>, slot: Option<char>) -> String {
    let mut s = format!("HaikuOS {} (build {})\n", updates::VERSION, updates::build());
    for (_, rows) in groups(cx, hw, slot) {
        for r in rows {
            s += &format!("{}: {}\n", tr(r.label), r.value);
            if !r.detail.is_empty() {
                s += &format!("  {}\n", r.detail);
            }
        }
    }
    s
}

impl App for About {
    fn kind(&self) -> AppKind {
        AppKind::About
    }
    fn title(&self, _fs: &Fs) -> String {
        tr("Informazioni").into()
    }
    fn size(&self) -> (i32, i32) {
        (440, 580)
    }
    fn min_size(&self) -> (i32, i32) {
        (240, 240)
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = *cx.th;
        self.hits.clear();
        self.view = r.h;
        self.scroll = self.scroll.clamp(0, (self.total - r.h).max(0));
        let wide = r.w >= 340;
        let m = if wide { 24 } else { 12 };
        let col = Rect::new(r.x + (r.w - (r.w - 2 * m).min(560)) / 2, r.y, (r.w - 2 * m).min(560), r.h);
        let mut y = r.y + 14 - self.scroll;
        // Logo, nome, versione: in colonna, o in riga se la finestra è bassa.
        let (name, ver) = ("HaikuOS", format!("{} {} · build {}", tr("Versione"), updates::VERSION, updates::build()));
        if r.h < 400 {
            let k = 52;
            let tx = col.x + k + 14;
            let lr = Rect::new(col.x, y, k, k);
            draw_logo(p, lr, true);
            p.text_ex(tx, y - 2, th.fs_title * 5 / 4, name, th.text, Face::Title, Weight::Regular);
            p.text(tx, y + th.fs_title * 3 / 2 + 2, th.fs_small, &ver, th.text2);
            p.text(tx, y + th.fs_title * 3 / 2 + th.fs_small * 5 / 4 + 4, th.fs_small, "«Cinque sette cinque»", th.text3);
            y += k + 16;
        } else {
            let k = (r.w / 4).clamp(56, 80);
            let lr = Rect::new(r.cx() - k / 2, y, k, k);
            p.shadow(lr, k * 23 / 100, 12, 4, rgba(0, 80));
            draw_logo(p, lr, true);
            y += k + 8;
            p.center_ex(Rect::new(r.x, y, r.w, th.fs_title * 2), th.fs_title * 3 / 2, name, th.text, Face::Title, Weight::Regular);
            y += th.fs_title * 2;
            p.text_center(Rect::new(r.x, y, r.w, th.fs + 6), th.fs_small, &ver, th.text2, Weight::Regular);
            y += th.fs + 4;
            p.text_center(Rect::new(r.x, y, r.w, th.fs + 6), th.fs_small, "«Cinque sette cinque»", th.text3, Weight::Regular);
            y += th.fs + 14;
        }
        for (title, rows) in groups(cx, &self.hw, self.slot) {
            p.text(col.x + 4, y, th.fs_small, tr(title), th.text2);
            y += th.fs_small + 8;
            // Larghezza della colonna dei nomi (se c'è posto) o nome sopra il valore.
            let lw = (col.w * 30 / 100).max(96);
            let heights: Vec<i32> = rows
                .iter()
                .map(|w| (if wide { th.fs * 9 / 4 } else { (th.fs_small + th.fs) * 5 / 4 + 14 }) + if w.detail.is_empty() { 0 } else { th.fs_small + 6 })
                .collect();
            let card = Rect::new(col.x, y, col.w, heights.iter().sum());
            ui::group(p, card, &th);
            let mut ry = card.y;
            for (i, (row, h)) in rows.iter().zip(&heights).enumerate() {
                if i > 0 {
                    p.rrect(Rect::new(card.x + 12, ry, card.w - 24, 1), 0, th.sep);
                }
                let (lx, vx, ly, vy) = if wide {
                    (card.x + 14, card.x + 14 + lw, ry + (th.fs * 9 / 4 - th.fs * 5 / 4) / 2, ry + (th.fs * 9 / 4 - th.fs * 5 / 4) / 2)
                } else {
                    (card.x + 12, card.x + 12, ry + 7, ry + 7 + th.fs_small * 5 / 4)
                };
                p.text_fit(lx, ly, th.fs_small.max(th.fs - 1), tr(row.label), th.text2, if wide { lw - 8 } else { card.w - 24 }, Weight::Regular);
                p.text_fit(vx, vy, th.fs, &row.value, th.text, card.r() - 12 - vx, Weight::Regular);
                if !row.detail.is_empty() {
                    p.text_fit(vx, ry + h - th.fs_small - 6, th.fs_small, &row.detail, th.text3, card.r() - 12 - vx, Weight::Regular);
                }
                ry += h;
            }
            y = card.b() + 18;
        }
        // Verbi: copiare i dettagli, andare agli aggiornamenti.
        let bw = if wide { 168 } else { col.w };
        let (b1, b2) = if wide {
            (Rect::new(r.cx() - bw - 6, y, bw, 30), Rect::new(r.cx() + 6, y, bw, 30))
        } else {
            (Rect::new(col.x, y, bw, 30), Rect::new(col.x, y + 38, bw, 30))
        };
        self.hits.button(p, &th, b1, tr("Copia i dettagli"), false, COPY);
        self.hits.button(p, &th, b2, tr("Aggiornamenti…"), false, UPDATES);
        y = b2.b() + 20;
        self.total = y + self.scroll - r.y;
        self.scroll = self.scroll.clamp(0, (self.total - r.h).max(0));
        ui::scrollbar(p, r, self.total, r.h, self.scroll, &th);
        if self.said.is_some_and(|t| cx.now_ms.wrapping_sub(t) < SAID) {
            ui::biglietto(p, r, tr("Dettagli copiati"), false, &th);
        }
    }
    fn down(&mut self, cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        match self.hits.at(x, y) {
            Some(COPY) => self.menu(cx, COPY),
            Some(UPDATES) => self.menu(cx, UPDATES),
            _ => {}
        }
    }
    fn wheel(&mut self, _cx: &mut Ctx, _x: i32, _y: i32, d: i32) {
        self.scroll = (self.scroll - d * 16).clamp(0, (self.total - self.view).max(0));
    }
    fn claims(&self, k: Key, m: Mods) -> bool {
        m.ctrl && !m.sup && !m.alt && matches!(k, Key::Char('c'))
    }
    fn key(&mut self, cx: &mut Ctx, k: Key, m: Mods) -> bool {
        let max = (self.total - self.view).max(0);
        let page = (self.view - 40).max(40);
        match k {
            Key::Char('c') if m.ctrl => self.menu(cx, COPY),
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
        // Il «copiato» sparisce da solo; l'orario in funzione cambia ogni minuto.
        self.said.is_some_and(|t| cx.now_ms.wrapping_sub(t) < SAID + 100) || cx.now_ms % 60_000 < 40
    }
    fn menus(&self, _fs: &Fs) -> Vec<Menu> {
        vec![("Informazioni", vec![MenuItem::new("Copia i dettagli", "Ctrl C", COPY).sym(Sym::Copy), MenuItem::new("Aggiornamenti…", "", UPDATES).sym(Sym::Download)])]
    }
    fn head(&self) -> Vec<MenuItem> {
        // Un verbo solo: con due il titolo non entra nei 240 punti del telefono.
        vec![MenuItem::new("Copia i dettagli", "", COPY).sym(Sym::Copy)]
    }
    fn menu(&mut self, cx: &mut Ctx, id: u16) {
        match id {
            COPY => {
                *cx.clip = report(cx, &self.hw, self.slot);
                self.said = Some(cx.now_ms);
            }
            UPDATES => cx.reqs.push(Req::To(AppKind::Settings, "sistema".into())),
            _ => {}
        }
    }
}
