//! Foto isolata (ring 3 / EL0): galleria della raccolta Immagini per mese, con visore. Vede la
//! raccolta solo col permesso «Immagini» (`File` op 6) e non tocca i pixel: ogni foto la disegna
//! il sistema per handle (comando 9). Scelta di Ivan (21/12/2026).
#![no_std]
#![no_main]

#[path = "../../kit.rs"]
mod kit;
use kit::*;

/// Finestra in punti (come `haiku_desk::apps::iso::PROGS`).
const WW: u16 = 880;
/// Altezza utile: la finestra meno la barra del titolo e la riga in fondo.
const WH: u16 = 528;
const COLS: usize = 5;
const CELL: u16 = 160;
const GAP: u16 = 8;
const TOP: u16 = 52;
const HEAD: u16 = 30;
const MAX: usize = 1024;
const MONTHS: [&str; 12] = ["Gennaio", "Febbraio", "Marzo", "Aprile", "Maggio", "Giugno", "Luglio", "Agosto", "Settembre", "Ottobre", "Novembre", "Dicembre"];
const VIEWS: [&str; 3] = ["Libreria", "Preferiti", "Video"];

#[repr(C)]
struct Out {
    cmds: [u8; 16384],
    reply: [u8; 16],
}
/// Manifest: schermo, tasti e raccolta Immagini (`haiku-caps`). Nota ELF `Haiku`, tipo 1.
#[used]
#[link_section = ".note.haiku"]
static CAPS: [u32; 6] = [6, 4, 1, u32::from_le_bytes(*b"Haik"), u32::from_le_bytes(*b"u\0\0\0"), 0x03 | 1 << 9];
#[link_section = ".bss.app"]
static mut OUT: Out = Out { cmds: [0; 16384], reply: [0; 16] };

#[derive(Clone, Copy)]
struct Pic {
    h: u16,
    video: bool,
    fav: bool,
    secs: u16,
    min: u32,
    name: (u16, u8),
}
const NONE: Pic = Pic { h: 0, video: false, fav: false, secs: 0, min: 0, name: (0, 0) };
static mut PICS: [Pic; MAX] = [NONE; MAX];
static mut NAMES: [u8; 32768] = [0; 32768];

struct App {
    n: usize,
    /// Indici di `PICS` nella vista, dal più recente.
    list: [u16; MAX],
    shown: usize,
    view: usize,
    sel: usize,
    top: usize,
    open: bool,
    denied: bool,
}

fn pics() -> &'static mut [Pic; MAX] {
    // SAFETY: un solo thread per app.
    unsafe { &mut *core::ptr::addr_of_mut!(PICS) }
}
fn names() -> &'static mut [u8; 32768] {
    // SAFETY: un solo thread per app.
    unsafe { &mut *core::ptr::addr_of_mut!(NAMES) }
}
fn name(p: &Pic) -> &'static [u8] {
    &names()[p.name.0 as usize..p.name.0 as usize + p.name.1 as usize]
}

/// Mese (0-11) e anno dai minuti dal 1/1/2026 (come `haiku_desk::fs::date_of`).
fn month(min: u32) -> (usize, u32, u32) {
    let (mut d, mut y) = (min / 1440, 2026);
    loop {
        let n = if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) { 366 } else { 365 };
        if d < n {
            break;
        }
        d -= n;
        y += 1;
    }
    let feb = if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) { 29 } else { 28 };
    let mut m = 0;
    for len in [31, feb, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if d < len {
            break;
        }
        d -= len;
        m += 1;
    }
    (m, y, d + 1)
}

/// Legge la raccolta a pezzi da 4 KB finché il sistema ne dà.
fn load(a: &mut App, out: &mut Out) {
    let (mut from, mut pool) = (0u32, 0usize);
    loop {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req16(6, 1, b"", from, &[], &mut out.reply);
        let Some(len) = d.file_wait(&mut out.reply) else {
            a.denied = from == 0;
            return;
        };
        let (b, mut i, before) = (&out.cmds[..len], 0, from);
        while i + 20 <= len {
            let u16_at = |k: usize| u16::from_le_bytes([b[k], b[k + 1]]);
            let (t, secs, min, fav) = (b[i + 2], u16_at(i + 7), u32::from_le_bytes([b[i + 9], b[i + 10], b[i + 11], b[i + 12]]), b[i + 17] & 1 != 0);
            let h = u16_at(i);
            i += 18;
            let mut nm = (0u16, 0u8);
            for k in 0..if t == 3 { 5 } else { 2 } {
                let n = *b.get(i).unwrap_or(&0) as usize;
                if k == 0 && pool + n <= names().len() && i + 1 + n <= len {
                    names()[pool..pool + n].copy_from_slice(&b[i + 1..i + 1 + n]);
                    nm = (pool as u16, n as u8);
                    pool += n;
                }
                i += 1 + n;
            }
            from += 1;
            if t != 3 && a.n < MAX {
                pics()[a.n] = Pic { h, video: t == 2, fav, secs, min, name: nm };
                a.n += 1;
            }
        }
        if from == before {
            return;
        }
    }
}

impl App {
    fn filter(&mut self) {
        self.shown = 0;
        for i in 0..self.n {
            let p = &pics()[i];
            if self.view == 0 || self.view == 1 && p.fav || self.view == 2 && p.video {
                // Inserimento dal più recente (al massimo 1024 foto).
                let mut j = self.shown;
                while j > 0 && pics()[self.list[j - 1] as usize].min < p.min {
                    self.list[j] = self.list[j - 1];
                    j -= 1;
                }
                self.list[j] = i as u16;
                self.shown += 1;
            }
        }
        (self.sel, self.top) = (0, 0);
    }
    fn pic(&self, k: usize) -> &'static Pic {
        &pics()[self.list[k] as usize]
    }
    /// Righe della griglia: `(primo, quanti, intestazione)`, una riga per mese che cambia.
    fn rows(&self, mut f: impl FnMut(usize, usize, bool) -> bool) {
        let mut k = 0;
        while k < self.shown {
            let m = month(self.pic(k).min);
            if (k == 0 || month(self.pic(k - 1).min).0 != m.0 || month(self.pic(k - 1).min).1 != m.1) && !f(k, 0, true) {
                return;
            }
            let mut n = 0;
            while n < COLS && k + n < self.shown && month(self.pic(k + n).min).0 == m.0 && month(self.pic(k + n).min).1 == m.1 {
                n += 1;
            }
            if !f(k, n, false) {
                return;
            }
            k += n;
        }
    }
    fn key(&mut self, k: u32) {
        let last = self.shown.saturating_sub(1);
        match k & !K_CTRL {
            13 if self.shown > 0 => self.open = true,
            27 | 8 => self.open = false,
            9 => {
                self.view = (self.view + 1) % VIEWS.len();
                self.filter();
            }
            K_LEFT => self.sel = self.sel.saturating_sub(1),
            K_RIGHT => self.sel = (self.sel + 1).min(last),
            K_UP if !self.open => self.sel = self.sel.saturating_sub(COLS),
            K_DOWN if !self.open => self.sel = (self.sel + COLS).min(last),
            K_PGUP => self.sel = self.sel.saturating_sub(COLS * 3),
            K_PGDN => self.sel = (self.sel + COLS * 3).min(last),
            K_HOME => self.sel = 0,
            K_END => self.sel = last,
            _ if k & K_MENU != 0 && (k & 0xFF) as usize <= VIEWS.len() => {
                self.view = (k & 0xFF) as usize - 1;
                self.open = false;
                self.filter();
            }
            _ => {}
        }
    }
    /// Prima riga visibile tale che la foto scelta si veda (con la sua intestazione, se c'è).
    fn scroll(&mut self) {
        let (sel, mut row, mut first) = (self.sel, 0, 0);
        self.rows(|k, c, head| {
            if head {
                first = row;
            }
            row += 1;
            head || !(k..k + c).contains(&sel)
        });
        let (row, first) = (row - 1, if first + 1 == row - 1 { first } else { row - 1 });
        self.top = self.top.min(first);
        loop {
            let (top, mut i, mut h) = (self.top, 0, 0);
            self.rows(|_, _, head| {
                if i >= top {
                    h += if head { HEAD } else { CELL + GAP };
                }
                i += 1;
                i <= row
            });
            if h <= WH - TOP || self.top >= row {
                return;
            }
            self.top += 1;
        }
    }
    fn click(&mut self, x: u16, y: u16) {
        if y < TOP {
            if let Some(v) = (x >= 12).then(|| (x - 12) as usize / 112).filter(|&v| v < VIEWS.len()) {
                self.view = v;
                self.open = false;
                self.filter();
            }
            return;
        }
        if self.open {
            self.open = false;
            return;
        }
        let (mut yy, mut row, top) = (TOP, 0, self.top);
        let mut hit = None;
        self.rows(|k, n, head| {
            row += 1;
            if row <= top {
                return true;
            }
            let h = if head { HEAD } else { CELL + GAP };
            if !head && y >= yy && y < yy + CELL {
                let c = (x.saturating_sub(16) / (CELL + GAP)) as usize;
                hit = (c < n).then_some(k + c);
                return false;
            }
            yy += h;
            yy < WH
        });
        if let Some(k) = hit {
            self.open = self.sel == k;
            self.sel = k;
        }
    }
}

fn paint(d: &mut Cmds, a: &App) {
    for (i, v) in VIEWS.iter().enumerate() {
        d.button_h(12 + i as u16 * 112, 8, 104, 32, v.as_bytes(), i == a.view);
    }
    if a.denied {
        d.text(0, 200, WW, 1, T_TEXT, true, b"Foto non vede le tue immagini");
        d.text(0, 240, WW, 0, T_TEXT2, false, "Concedi «Immagini» in Impostazioni › Privacy e permessi.".as_bytes());
        return;
    }
    if a.shown == 0 {
        d.text(0, 220, WW, 1, T_TEXT2, false, if a.view == 0 { b"Nessuna foto" } else { b"Niente qui" });
        return;
    }
    if a.open {
        let p = a.pic(a.sel);
        d.rect(0, TOP, WW, WH - TOP, 0, T_TEXT);
        d.image(8, TOP + 8, WW - 16, WH - TOP - 52, p.h, 0, true);
        let mut b = [0u8; 160];
        let n = name(p).len().min(100);
        b[..n].copy_from_slice(&name(p)[..n]);
        d.text_st(16, WH - 36, 0, 0, T_WINDOW, 4, &b[..n]);
        let (m, y, day) = month(p.min);
        let mut i = num(&mut b, 0, day, 1);
        b[i] = b' ';
        i += 1;
        b[i..i + MONTHS[m].len()].copy_from_slice(MONTHS[m].as_bytes());
        i += MONTHS[m].len();
        b[i] = b' ';
        i = num(&mut b, i + 1, y, 4);
        d.text_st(0, WH - 36, WW - 16, 0, T_WINDOW, 2, &b[..i]);
        return;
    }
    let (mut y, mut row) = (TOP, 0);
    a.rows(|k, n, head| {
        row += 1;
        if row <= a.top {
            return true;
        }
        if head {
            let (m, yr, _) = month(a.pic(k).min);
            let mut b = [0u8; 24];
            b[..MONTHS[m].len()].copy_from_slice(MONTHS[m].as_bytes());
            b[MONTHS[m].len()] = b' ';
            let e = num(&mut b, MONTHS[m].len() + 1, yr, 4);
            d.text(16, y + 4, 0, 18, T_TEXT, true, &b[..e]);
            y += HEAD;
        } else {
            for c in 0..n {
                let (x, p) = (16 + c as u16 * (CELL + GAP), a.pic(k + c));
                if k + c == a.sel {
                    d.rect(x - 4, y - 4, CELL + 8, CELL + 8, 12, T_ACCENT);
                }
                d.image(x, y, CELL, CELL, p.h, 8, false);
                if p.video {
                    let mut b = [0u8; 8];
                    let mut i = num(&mut b, 0, p.secs as u32 / 60, 1);
                    b[i] = b':';
                    i = num(&mut b, i + 1, p.secs as u32 % 60, 2);
                    d.rect(x + CELL - 52, y + CELL - 28, 44, 20, 6, T_TEXT);
                    d.text(x + CELL - 52, y + CELL - 26, 44, 12, T_WINDOW, false, &b[..i]);
                }
            }
            y += CELL + GAP;
        }
        y + CELL <= WH
    });
}

fn declare(d: &mut Cmds, a: &App) {
    d.menu(b"Vista");
    for (i, v) in VIEWS.iter().enumerate() {
        d.item(i as u16 + 1, if i == a.view { 2 } else { 0 }, b"", v.as_bytes());
    }
    let mut b = [0u8; 24];
    let i = num(&mut b, 0, a.shown as u32, 1);
    b[i..i + 5].copy_from_slice(b" foto");
    d.status(&b[..i + 5]);
}

#[no_mangle]
#[link_section = ".text._start"]
extern "C" fn _start() -> ! {
    // SAFETY: un solo thread; `OUT` è nella pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    call(&WANT, &mut out.reply);
    let mut a = App { n: 0, list: [0; MAX], shown: 0, view: 0, sel: 0, top: 0, open: false, denied: false };
    load(&mut a, out);
    a.filter();
    let mut dirty = true;
    loop {
        if dirty {
            a.scroll();
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            declare(&mut d, &a);
            d.declare(&mut out.reply);
            paint(&mut d, &a);
            d.send(&mut out.reply);
        }
        let Some(k) = next_key(&mut out.reply) else {
            call(&IDLE, &mut out.reply);
            dirty = false;
            continue;
        };
        if k & CLICK != 0 {
            a.click(((k >> 12) & 0xFFF) as u16, (k & 0xFFF) as u16);
        } else {
            a.key(k);
        }
        dirty = true;
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
