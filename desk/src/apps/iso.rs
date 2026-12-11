//! Finestra di un'app isolata: il suo codice gira fuori dal kernel (ring 3 / EL0) dietro la
//! sandbox; qui arrivano solo i suoi pixel (fino a `W`x`H`, indici di colore) e partono i tasti.
//! Il kernel collega l'app con `set_hooks`; senza ganci la finestra lo dice e basta.
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use alloc::string::String;

/// Finestra massima di un'app isolata (come `haiku_mk::userland::WIN_W`/`WIN_H`).
pub const W: usize = 160;
pub const H: usize = 240;

/// Programmi isolati noti al kernel: titolo e parte della finestra che usano.
pub struct Prog {
    pub title: &'static str,
    pub w: usize,
    pub h: usize,
    pub kind: AppKind,
    /// Vero: l'app manda comandi di disegno (`Paint`) e `w`x`h` sono punti della finestra.
    pub vec: bool,
}
pub const PROGS: [Prog; 5] = [
    Prog { title: "Punto (app isolata)", w: 64, h: 32, kind: AppKind::Isolata, vec: false },
    Prog { title: "Calcolatrice", w: 300, h: 430, kind: AppKind::Calculator, vec: true },
    Prog { title: "Orologio", w: 360, h: 360, kind: AppKind::Clock, vec: true },
    Prog { title: "Dizionario", w: 360, h: 460, kind: AppKind::Dictionary, vec: true },
    Prog { title: "Calendario", w: 640, h: 480, kind: AppKind::Calendar, vec: true },
];
/// Clic nella finestra dell'app: `KEY_CLICK | x << 12 | y` (come `haiku_mk::sandbox::KEY_CLICK`).
const KEY_CLICK: u32 = 0x2000_0000;
/// Tasti speciali oltre Unicode, come `haiku_mk::sandbox::KEY_UP` e seguenti.
const KEY_UP: u32 = 0x11_0000;

#[derive(Clone, Copy)]
pub struct Hooks {
    /// Un turno all'app, poi copia i suoi pixel. Falso se l'app non c'è (più).
    /// Il secondo argomento sono i permessi concessi dall'utente.
    /// Poi: permessi concessi dall'utente, finestra ridotta (app in background).
    pub frame: fn(u8, u32, bool, &mut [u8]) -> bool,
    /// Permessi chiesti dal programma (manifest nel suo ELF).
    pub wants: fn(u8) -> u32,
    pub key: fn(u8, u32),
    /// Finestra chiusa: l'app si chiude e le sue risorse tornano al sistema.
    pub close: fn(u8),
}

static mut HOOKS: Option<Hooks> = None;

/// Vero se il kernel ha collegato le app isolate (sull'host no: restano le app interne).
pub fn ready() -> bool {
    hooks().is_some()
}

/// Permessi chiesti dal programma `prog`, 0 senza kernel.
pub fn wants(prog: u8) -> u32 {
    hooks().map_or(0, |h| (h.wants)(prog))
}

/// Dal kernel, prima della scrivania (un solo thread).
pub fn set_hooks(h: Hooks) {
    // SAFETY: scritto una volta all'avvio, prima che la scrivania legga.
    unsafe { HOOKS = Some(h) };
}
fn hooks() -> Option<Hooks> {
    // SAFETY: vedi `set_hooks`.
    unsafe { *core::ptr::addr_of!(HOOKS) }
}

pub struct Iso {
    prog: u8,
    px: alloc::vec::Vec<u8>,
    alive: bool,
    /// Ultimo disegno: angolo della finestra dell'app e grandezza di un suo pixel.
    at: (i32, i32, i32),
    /// Permessi da chiedere all'utente prima di avviare l'app; pulsanti Non consentire / Consenti.
    ask: u32,
    btn: [Rect; 2],
    bg: bool,
}

impl Iso {
    pub fn new(prog: u8) -> Iso {
        let ask = crate::perms::check(PROGS[prog as usize].title, wants(prog)).1;
        Iso { prog, px: alloc::vec![0; W * H], alive: false, at: (0, 0, 1), ask, btn: [Rect::new(0, 0, 0, 0); 2], bg: false }
    }
    /// Risposta dell'utente alla richiesta dei permessi.
    fn answer(&mut self, allow: bool) {
        crate::perms::set(self.info().title, self.ask, allow);
        self.ask = 0;
    }
    fn info(&self) -> &'static Prog {
        &PROGS[self.prog as usize]
    }
}

impl Drop for Iso {
    fn drop(&mut self) {
        if let Some(h) = hooks() {
            (h.close)(self.prog);
        }
    }
}

impl App for Iso {
    fn kind(&self) -> AppKind {
        self.info().kind
    }
    fn title(&self, _fs: &Fs) -> String {
        crate::lang::tr(self.info().title).into()
    }
    fn size(&self) -> (i32, i32) {
        let p = self.info();
        if p.vec {
            return (p.w as i32, p.h as i32);
        }
        let k = (384 / p.w).clamp(1, 6) as i32;
        (p.w as i32 * k, p.h as i32 * k)
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = cx.th;
        if self.ask != 0 {
            let tr = crate::lang::tr;
            let (x, mut y) = (r.x + 16, r.y + 16);
            p.text(x, y, th.fs, &alloc::format!("{} {}", tr(self.info().title), tr("chiede di:")), th.text);
            for n in crate::perms::names(self.ask) {
                y += th.fs + 8;
                p.text(x + 8, y, th.fs, &alloc::format!("• {n}"), th.text2);
            }
            let (bw, by) = ((r.w - 48) / 2, r.y + r.h - 52);
            self.btn = [Rect::new(x, by, bw, 32), Rect::new(x + bw + 16, by, bw, 32)];
            crate::ui::button(p, self.btn[0], tr("Non consentire"), false, th);
            crate::ui::button(p, self.btn[1], tr("Consenti"), true, th);
            return;
        }
        if !self.alive {
            p.text(r.x + 12, r.y + 12, th.fs, crate::lang::tr("App isolata non disponibile"), th.text2);
            return;
        }
        if self.info().vec {
            self.at = (r.x, r.y, 1);
            let old = p.clip_to(r);
            paint_cmds(p, th, r, &self.px);
            p.restore(old);
            return;
        }
        let pal = [th.window, th.text, th.sep, th.accent];
        let (pw, ph) = (self.info().w as i32, self.info().h as i32);
        let k = (r.w / pw).min(r.h / ph).max(1);
        let (ox, oy) = (r.x + (r.w - k * pw) / 2, r.y + (r.h - k * ph) / 2);
        self.at = (ox, oy, k);
        for y in 0..ph {
            for x in 0..pw {
                let c = self.px[y as usize * W + x as usize];
                p.fill(Rect::new(ox + x * k, oy + y * k, k, k), pal[c as usize & 3]);
            }
        }
    }
    fn key(&mut self, _cx: &mut Ctx, k: Key, _m: Mods) -> bool {
        if self.ask != 0 {
            match k {
                Key::Enter => self.answer(true),
                Key::Esc => self.answer(false),
                _ => return false,
            }
            return true;
        }
        let code = match k {
            Key::Up => KEY_UP,
            Key::Down => KEY_UP + 1,
            Key::Left => KEY_UP + 2,
            Key::Right => KEY_UP + 3,
            Key::PgUp => KEY_UP + 4,
            Key::PgDn => KEY_UP + 5,
            Key::Char(c) => c as u32,
            Key::Enter => 13,
            Key::Backspace => 8,
            Key::Tab => 9,
            Key::Esc => 27,
            _ => return false,
        };
        if let Some(h) = hooks() {
            (h.key)(self.prog, code);
        }
        true
    }
    fn down(&mut self, _cx: &mut Ctx, x: i32, y: i32, _clicks: u8, _m: Mods) {
        if self.ask != 0 {
            if let Some(i) = self.btn.iter().position(|b| b.contains(x, y)) {
                self.answer(i == 1);
            }
            return;
        }
        let (ox, oy, k) = self.at;
        let (px, py) = ((x - ox) / k, (y - oy) / k);
        let p = self.info();
        if x >= ox && y >= oy && (px as usize) < p.w && (py as usize) < p.h {
            if let Some(h) = hooks() {
                (h.key)(self.prog, KEY_CLICK | (px as u32) << 12 | py as u32);
            }
        }
    }
    fn background(&mut self, bg: bool) {
        self.bg = bg;
    }
    fn tick(&mut self, _cx: &mut Ctx) -> bool {
        if self.ask != 0 {
            return false;
        }
        let old = self.px.clone();
        let allow = crate::perms::check(self.info().title, wants(self.prog)).0;
        self.alive = hooks().is_some_and(|h| (h.frame)(self.prog, allow, self.bg, &mut self.px));
        old != self.px
    }
}

/// Disegna i comandi di un'app isolata (`Paint`): lunghezza u16, poi i comandi, little-endian.
/// I byte vengono dall'app: ogni lettura è controllata, un comando rotto ferma il disegno.
/// - `1` rettangolo: x, y, w, h (u16), raggio u8, colore u8.
/// - `2` testo: x, y, w (u16; w > 0 = centrato in w), grandezza u8 (0 normale, 1 titolo,
///   altrimenti punti), colore u8, stile u8 (bit 0 grassetto, bit 1 a destra in w), n u8, poi n byte UTF-8.
/// - `3` pulsante della scrivania: x, y, w, h (u16), principale u8, n u8, etichetta UTF-8.
/// Colori del tema: 0 finestra, 1 testo, 2 testo secondario, 3 separatore, 4 controllo,
/// 5 accento, 6 rosso, 7 verde, 8 campo, 9 bianco, 10 selezione, 11 barra laterale, 12 testo terziario.
/// - `4` cerchio: centro x, y (u16), raggio u8, colore u8.
pub fn paint_cmds(p: &mut Painter, th: &crate::theme::Theme, r: Rect, px: &[u8]) {
    let n = px.get(..2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]) as usize);
    let Some(mut c) = px.get(2..2 + n) else { return };
    let col = |i: u8| match i {
        0 => th.window,
        1 => th.text,
        2 => th.text2,
        3 => th.sep,
        4 => th.control,
        5 => th.accent,
        6 => th.red,
        7 => th.green,
        8 => th.field,
        10 => th.sel_soft,
        11 => th.sidebar,
        12 => th.text3,
        _ => crate::geom::rgb(0xFFFFFF),
    };
    let u = |b: &[u8], i: usize| u16::from_le_bytes([b[i], b[i + 1]]) as i32;
    while let Some(&op) = c.first() {
        match (op, c.len()) {
            (1, 11..) => {
                let rc = Rect::new(r.x + u(c, 1), r.y + u(c, 3), u(c, 5), u(c, 7));
                if c[9] == 0 { p.fill(rc, col(c[10])) } else { p.rrect(rc, c[9] as i32, col(c[10])) }
                c = &c[11..];
            }
            (2, 11..) if c.len() >= 11 + c[10] as usize => {
                let (x, y, w) = (r.x + u(c, 1), r.y + u(c, 3), u(c, 5));
                let size = match c[7] {
                    0 => th.fs,
                    1 => th.fs_title,
                    s => s as i32,
                };
                let wt = if c[9] & 1 != 0 { crate::text::Weight::Bold } else { crate::text::Weight::Regular };
                let s = core::str::from_utf8(&c[11..11 + c[10] as usize]).unwrap_or("?");
                let s = crate::lang::tr(s);
                if c[9] & 2 != 0 {
                    let tw = p.text_w_ex(size, s, crate::text::Face::Ui, wt);
                    p.text_ex(x + w - tw, y, size, s, col(c[8]), crate::text::Face::Ui, wt);
                } else if w > 0 {
                    p.text_center(Rect::new(x, y, w, size * 5 / 4), size, s, col(c[8]), wt);
                } else {
                    p.text_ex(x, y, size, s, col(c[8]), crate::text::Face::Ui, wt);
                }
                c = &c[11 + c[10] as usize..];
            }
            (3, 11..) if c.len() >= 11 + c[10] as usize => {
                let rc = Rect::new(r.x + u(c, 1), r.y + u(c, 3), u(c, 5), u(c, 7));
                let s = core::str::from_utf8(&c[11..11 + c[10] as usize]).unwrap_or("?");
                crate::ui::button(p, rc, crate::lang::tr(s), c[9] != 0, th);
                c = &c[11 + c[10] as usize..];
            }
            (4, 7..) => {
                p.circle(r.x + u(c, 1), r.y + u(c, 3), c[5] as i32, col(c[6]));
                c = &c[7..];
            }
            _ => return,
        }
    }
}
