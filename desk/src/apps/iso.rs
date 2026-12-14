//! Finestra di un'app isolata: il suo codice gira fuori dal kernel (ring 3 / EL0) dietro la
//! sandbox; qui arrivano solo i suoi pixel (fino a `W`x`H`, indici di colore) e partono i tasti.
//! Il kernel collega l'app con `set_hooks`; senza ganci la finestra lo dice e basta.
use crate::app::*;
use crate::fs::{Fs, Id, Kind};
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
pub const PROGS: [Prog; 10] = [
    Prog { title: "Punto (app isolata)", w: 64, h: 32, kind: AppKind::Isolata, vec: false },
    Prog { title: "Calcolatrice", w: 300, h: 430, kind: AppKind::Calculator, vec: true },
    Prog { title: "Orologio", w: 360, h: 360, kind: AppKind::Clock, vec: true },
    Prog { title: "Dizionario", w: 360, h: 460, kind: AppKind::Dictionary, vec: true },
    Prog { title: "Calendario", w: 640, h: 480, kind: AppKind::Calendar, vec: true },
    Prog { title: "Contatti", w: 560, h: 500, kind: AppKind::Contacts, vec: true },
    Prog { title: "Posta", w: 760, h: 540, kind: AppKind::Mail, vec: true },
    Prog { title: "Telefono", w: 380, h: 450, kind: AppKind::Phone, vec: true },
    Prog { title: "Strumenti", w: 460, h: 480, kind: AppKind::Tools, vec: true },
    Prog { title: "Testo", w: 680, h: 480, kind: AppKind::Editor, vec: true },
];
/// Clic nella finestra dell'app: `KEY_CLICK | x << 12 | y` (come `haiku_mk::sandbox::KEY_CLICK`).
const KEY_CLICK: u32 = 0x2000_0000;
/// Tasti speciali oltre Unicode, come `haiku_mk::sandbox::KEY_UP` e seguenti.
const KEY_UP: u32 = 0x11_0000;
/// Come `haiku_mk::sandbox::KEY_MENU`, `KEY_CTRL`, `KEY_ALT`, `KEY_F1`.
const KEY_MENU: u32 = 0x4000_0000;
const KEY_CTRL: u32 = 1 << 24;
const KEY_ALT: u32 = 1 << 25;
const KEY_F1: u32 = KEY_UP + 16;
/// Come `haiku_mk::sandbox::KEY_OPEN`: file dato all'app.
const KEY_OPEN: u32 = 0x0800_0000;
/// Come `haiku_mk::userland::DECL_AT`: dichiarazione dell'app dopo i comandi di disegno.
const DECL_AT: usize = 2 + 16384;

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
    /// Richiesta `File` sui file dati dall'utente (op, h, off, byte) e risposta della scrivania.
    pub req: fn(u8) -> Option<(u8, u8, u32, alloc::vec::Vec<u8>)>,
    pub answer: fn(u8, Option<&[u8]>),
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
    /// Stato dichiarato dall'app per la riga in fondo.
    status: String,
    /// File dati dall'utente (Apri con): l'app li vede come `h` = posizione + 1, solo questi.
    files: alloc::vec::Vec<Id>,
    /// File dati ma non ancora annunciati all'app (`KEY_OPEN`).
    told: usize,
}

impl Iso {
    pub fn new(prog: u8) -> Iso {
        let ask = crate::perms::check(PROGS[prog as usize].title, wants(prog)).1;
        Iso { prog, px: alloc::vec![0; W * H], alive: false, at: (0, 0, 1), ask, btn: [Rect::new(0, 0, 0, 0); 2], bg: false, status: String::new(), files: alloc::vec::Vec::new(), told: 0 }
    }
    /// Come `new`, col file scelto dall'utente (Apri con).
    pub fn with_file(prog: u8, file: Option<Id>) -> Iso {
        let mut i = Iso::new(prog);
        i.files.extend(file);
        i
    }
    /// Serve una richiesta `File` sui file dati dall'utente; le altre le serve il kernel.
    fn serve(&mut self, cx: &mut Ctx, (op, h, off, d): (u8, u8, u32, alloc::vec::Vec<u8>)) -> Option<alloc::vec::Vec<u8>> {
        let name = d.get(1..1 + *d.first()? as usize).and_then(|b| core::str::from_utf8(b).ok());
        if op == 5 {
            // Nuovo file in Documenti, col nome libero più vicino a quello chiesto.
            let name = name.filter(|n| !n.is_empty() && !n.contains('/') && !n.starts_with('.'))?;
            let docs = cx.fs.docs;
            let n = cx.fs.free_name(docs, name);
            let f = cx.fs.add(docs, &n, Kind::Text(String::new()), 0, cx.now_min);
            self.files.push(f);
            self.told = self.files.len();
            return Some(alloc::vec![self.files.len() as u8]);
        }
        let f = *self.files.get((h as usize).checked_sub(1)?).filter(|&&f| cx.fs.exists(f))?;
        let off = off as usize;
        let node = cx.fs.node(f);
        let bytes: &[u8] = match &node.kind {
            Kind::Text(t) | Kind::Code(t) | Kind::Rich(t) => t.as_bytes(),
            Kind::Office(v) => v,
            _ => return None,
        };
        match op {
            1 => Some(bytes.get(off.min(bytes.len())..)?.to_vec()),
            3 => Some(node.name.as_bytes().to_vec()),
            2 if off <= bytes.len() => {
                let mut v = bytes[..off].to_vec();
                v.extend_from_slice(&d[1 + d[0] as usize..]);
                let (docs, name) = (node.parent == cx.fs.docs, node.name.clone());
                if docs && cx.office_store.is_some_and(|w| !w(&name, &v, true)) {
                    cx.reqs.push(Req::Notify { app: self.info().kind, title: self.title(cx.fs), body: "Salvato solo in questa sessione: il disco non risponde.".into() });
                }
                let node = cx.fs.node_mut(f);
                (node.size, node.mtime) = (v.len() as u64, cx.now_min);
                node.kind = match &node.kind {
                    Kind::Office(_) => Kind::Office(v),
                    Kind::Code(_) => Kind::Code(String::from_utf8(v).ok()?),
                    Kind::Rich(_) => Kind::Rich(String::from_utf8(v).ok()?),
                    _ => Kind::Text(String::from_utf8(v).ok()?),
                };
                Some(alloc::vec::Vec::new())
            }
            _ => None,
        }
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
    fn title(&self, fs: &Fs) -> String {
        match self.files.first().filter(|&&f| fs.exists(f)) {
            Some(&f) => fs.node(f).name.clone(),
            None => crate::lang::tr(self.info().title).into(),
        }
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
    fn give(&mut self, f: Id) -> bool {
        if !self.files.contains(&f) {
            self.files.push(f);
        }
        let h = self.files.iter().position(|&x| x == f).unwrap_or(0) + 1;
        self.told = self.told.min(h - 1);
        true
    }
    fn typing(&self) -> bool {
        self.info().kind == AppKind::Editor
    }
    fn menus(&self, _fs: &Fs) -> alloc::vec::Vec<Menu> {
        if self.info().vec { decl(&self.px).0 } else { alloc::vec::Vec::new() }
    }
    fn menu(&mut self, _cx: &mut Ctx, id: u16) {
        if let Some(h) = hooks() {
            (h.key)(self.prog, KEY_MENU | id as u32);
        }
    }
    /// Ctrl+lettera e tasti F all'app, come le app interne; Super, Ctrl+Alt, Ctrl+W e Ctrl+Q
    /// (chiudi, esci) restano al sistema.
    fn claims(&self, k: Key, m: Mods) -> bool {
        self.info().vec && (m.ctrl && !m.sup && !m.alt && !matches!(k, Key::Char('w' | 'q')) || matches!(k, Key::F(_)))
    }
    fn status(&self) -> Option<&str> {
        (!self.status.is_empty()).then_some(self.status.as_str())
    }
    fn key(&mut self, _cx: &mut Ctx, k: Key, m: Mods) -> bool {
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
            Key::F(n) => KEY_F1 + n as u32 - 1,
            Key::Home => KEY_UP + 6,
            Key::End => KEY_UP + 7,
            Key::Delete => KEY_UP + 8,
            _ => return false,
        };
        let code = code | if m.ctrl { KEY_CTRL } else { 0 } | if m.alt { KEY_ALT } else { 0 };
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
    fn tick(&mut self, cx: &mut Ctx) -> bool {
        if self.ask != 0 {
            return false;
        }
        let old = self.px.clone();
        let allow = crate::perms::check(self.info().title, wants(self.prog)).0;
        self.alive = hooks().is_some_and(|h| (h.frame)(self.prog, allow, self.bg, &mut self.px));
        if let Some(h) = hooks().filter(|_| self.alive) {
            while self.told < self.files.len() {
                self.told += 1;
                (h.key)(self.prog, KEY_OPEN | self.told as u32);
            }
            if let Some(r) = (h.req)(self.prog) {
                let a = self.serve(cx, r);
                (h.answer)(self.prog, a.as_deref());
            }
        }
        if old[DECL_AT..] != self.px[DECL_AT..] && self.info().vec {
            self.status = decl(&self.px).1;
        }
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
/// - `5` testo a capo: x, y, w, h (u16), grandezza u8, colore u8, n u16, testo (non tradotto).
/// - `6` riga col cursore: x, y (u16), grandezza u8, colore u8, stile u8 (bit 0 spaziatura
///   fissa), cursore u16 (carattere, 0xFFFF nessuno), n u16, testo (non tradotto).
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
                let s = if c[9] & 4 != 0 { s } else { crate::lang::tr(s) };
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
            (6, 12..) if c.len() >= 12 + u(c, 10) as usize => {
                let n = u(c, 10) as usize;
                let s = core::str::from_utf8(&c[12..12 + n]).unwrap_or("?");
                let (x, y, caret) = (r.x + u(c, 1), r.y + u(c, 3), u(c, 8));
                let face = if c[7] & 1 != 0 { crate::text::Face::Mono } else { crate::text::Face::Ui };
                let size = if c[5] == 0 { th.fs } else { c[5] as i32 };
                p.text_ex(x, y, size, s, col(c[6]), face, crate::text::Weight::Regular);
                if caret != 0xFFFF {
                    let pre: String = s.chars().take(caret as usize).collect();
                    let w = p.text_w_ex(size, &pre, face, crate::text::Weight::Regular);
                    p.fill(Rect::new(x + w, y, 2, size + 5), th.accent);
                }
                c = &c[12 + n..];
            }
            (5, 13..) if c.len() >= 13 + u(c, 11) as usize => {
                let n = u(c, 11) as usize;
                let s = core::str::from_utf8(&c[13..13 + n]).unwrap_or("?");
                let size = if c[9] == 0 { th.fs } else { c[9] as i32 };
                paragraph(p, Rect::new(r.x + u(c, 1), r.y + u(c, 3), u(c, 5), u(c, 7)), size, s, col(c[10]));
                c = &c[13 + n..];
            }
            _ => return,
        }
    }
}

/// Testo dell'app (non tradotto) a capo per parole dentro `r`; `\n` va a capo. Le righe che
/// escono da `r` non si disegnano.
fn paragraph(p: &mut Painter, r: Rect, size: i32, s: &str, col: crate::geom::Color) {
    let (lh, mut y) = (size * 3 / 2, r.y);
    for par in s.split('\n') {
        let mut line = String::new();
        for w in par.split(' ') {
            if !line.is_empty() && p.text_w(size, &line) + p.text_w(size, w) > r.w {
                if y + lh > r.b() {
                    return;
                }
                p.text(r.x, y, size, line.trim_end(), col);
                (y, line) = (y + lh, String::new());
            }
            line.push_str(w);
            line.push(' ');
        }
        if y + lh > r.b() {
            return;
        }
        p.text(r.x, y, size, line.trim_end(), col);
        y += lh;
    }
}

/// Parole fisse delle dichiarazioni (titoli e tasti dei menu sono `&'static str`): ogni testo
/// diverso si tiene una volta sola. Solo dal ciclo della scrivania.
fn intern(t: &str) -> &'static str {
    static mut SEEN: alloc::vec::Vec<&'static str> = alloc::vec::Vec::new();
    // SAFETY: un solo thread (scrivania).
    let seen = unsafe { &mut *core::ptr::addr_of_mut!(SEEN) };
    if let Some(&s) = seen.iter().find(|&&s| s == t) {
        return s;
    }
    let s: &'static str = alloc::boxed::Box::leak(t.into());
    seen.push(s);
    s
}

fn text(b: &[u8]) -> &str {
    core::str::from_utf8(b).unwrap_or("?")
}

/// Dichiarazione dell'app (`Declare`): lunghezza u16 da `DECL_AT`, poi i record.
/// - `1` menu: n u8, titolo UTF-8; le voci che seguono sono sue.
/// - `2` voce: id u16, stato u8 (bit 0 spenta, bit 1 spuntata), n u8, tasto, n u8, parola.
/// - `3` separatore.
/// - `4` stato per la riga in fondo: n u8, testo.
/// Byte dell'app: ogni lettura è controllata, un record rotto ferma la lettura.
fn decl(px: &[u8]) -> (alloc::vec::Vec<Menu>, String) {
    let mut menus: alloc::vec::Vec<Menu> = alloc::vec::Vec::new();
    let mut status = String::new();
    let n = px.get(DECL_AT..DECL_AT + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]) as usize);
    let Some(mut c) = px.get(DECL_AT + 2..DECL_AT + 2 + n) else { return (menus, status) };
    while let Some(&op) = c.first() {
        match op {
            1 if c.len() >= 2 + c[1] as usize => {
                menus.push((intern(crate::lang::tr(text(&c[2..2 + c[1] as usize]))), alloc::vec::Vec::new()));
                c = &c[2 + c[1] as usize..];
            }
            2 if c.len() >= 5 => {
                let (id, st, kn) = (u16::from_le_bytes([c[1], c[2]]), c[3], c[4] as usize);
                let Some(&ln) = c.get(5 + kn) else { break };
                let ln = ln as usize;
                if c.len() < 6 + kn + ln {
                    break;
                }
                let mut it = MenuItem::new(text(&c[6 + kn..6 + kn + ln]), intern(text(&c[5..5 + kn])), id);
                it.enabled = st & 1 == 0;
                it.checked = st & 2 != 0;
                if let Some(m) = menus.last_mut() {
                    m.1.push(it);
                }
                c = &c[6 + kn + ln..];
            }
            3 => {
                if let Some(m) = menus.last_mut() {
                    m.1.push(MenuItem::sep());
                }
                c = &c[1..];
            }
            4 if c.len() >= 2 + c[1] as usize => {
                status = text(&c[2..2 + c[1] as usize]).into();
                c = &c[2 + c[1] as usize..];
            }
            _ => break,
        }
    }
    (menus, status)
}

#[cfg(test)]
mod tests {
    #[test]
    fn dichiarazione_letta() {
        let mut px = alloc::vec![0u8; super::W * super::H];
        let d: &[u8] = b"\x01\x03Vai\x02\x03\x00\x02\x06Ctrl+T\x04Oggi\x03\x04\x0c3 promemoria\x02\x09";
        px[super::DECL_AT..super::DECL_AT + 2].copy_from_slice(&(d.len() as u16).to_le_bytes());
        px[super::DECL_AT + 2..super::DECL_AT + 2 + d.len()].copy_from_slice(d);
        let (m, st) = super::decl(&px);
        assert_eq!((m.len(), m[0].1.len(), m[0].1[0].id, m[0].1[0].checked), (1, 2, 3, true));
        assert_eq!(st, "3 promemoria");
    }
}
