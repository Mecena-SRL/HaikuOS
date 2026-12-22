//! Anteprima isolata (ring 3 / EL0): immagini con zoom, rotazione e le altre della cartella (permesso
//! «leggere i file», `File` op 16). L'app non vede i pixel: l'immagine la disegna il sistema per
//! handle, già ruotata (comando 10), nel rettangolo che l'app calcola (posizione con segno).
#![no_std]
#![no_main]

#[path = "../../kit.rs"]
mod kit;
use kit::*;

/// Area in punti: all'inizio quella della finestra, poi quella che manda il sistema (`K_SYS`).
static mut AREA: (u16, u16) = (880, 528);
fn ww() -> i32 {
    // SAFETY: un solo thread per app.
    unsafe { (*core::ptr::addr_of!(AREA)).0 as i32 }
}
fn wh() -> i32 {
    // SAFETY: come sopra.
    unsafe { (*core::ptr::addr_of!(AREA)).1 as i32 }
}
const K_SYS: u32 = 0x8000_0000;
const SYS_WHEEL: u32 = 1 << 25;
const MAX: usize = 256;
const STRIP: i32 = 120;
const M_IN: u32 = 30;
const M_OUT: u32 = 31;
const M_FIT: u32 = 32;
const M_ROT: u32 = 33;
const M_THUMBS: u32 = 34;

#[repr(C)]
struct Out {
    cmds: [u8; 8192],
    reply: [u8; 16],
}
/// Manifest: schermo, tasti e lettura dei file (le immagini accanto a quella data). Nota ELF `Haiku`.
#[used]
#[link_section = ".note.haiku"]
static CAPS: [u32; 6] = [6, 4, 1, u32::from_le_bytes(*b"Haik"), u32::from_le_bytes(*b"u\0\0\0"), 0x03 | 1 << 3];
#[link_section = ".bss.app"]
static mut OUT: Out = Out { cmds: [0; 8192], reply: [0; 16] };

#[derive(Clone, Copy)]
struct Pic {
    h: u16,
    w: u16,
    hh: u16,
    name: (u16, u8),
}
static mut PICS: [Pic; MAX] = [Pic { h: 0, w: 1, hh: 1, name: (0, 0) }; MAX];
static mut NAMES: [u8; 12288] = [0; 12288];

fn pics() -> &'static mut [Pic; MAX] {
    // SAFETY: un solo thread per app.
    unsafe { &mut *core::ptr::addr_of_mut!(PICS) }
}
fn name(p: &Pic) -> &'static [u8] {
    // SAFETY: un solo thread per app.
    let n = unsafe { &*core::ptr::addr_of!(NAMES) };
    &n[p.name.0 as usize..p.name.0 as usize + p.name.1 as usize]
}

struct App {
    n: usize,
    cur: usize,
    /// Zoom in percento; 0 = adatta.
    zoom: i32,
    rot: u8,
    pan: (i32, i32),
    thumbs: bool,
    denied: bool,
    close: bool,
}
static mut APP: App = App { n: 0, cur: 0, zoom: 0, rot: 0, pan: (0, 0), thumbs: true, denied: false, close: false };

/// Le immagini della cartella del file `h`, a pezzi da 4 KB.
fn load(a: &mut App, out: &mut Out, h: u16) {
    let (mut from, mut pool) = (0u32, 0usize);
    a.n = 0;
    loop {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req16(16, h, b"", from, &[], &mut out.reply);
        let Some(len) = d.file_wait(&mut out.reply) else {
            a.denied = from == 0;
            return;
        };
        let (b, mut i, before) = (&out.cmds[..len], 0, from);
        while i + 7 <= len {
            let u = |k: usize| u16::from_le_bytes([b[k], b[k + 1]]);
            let (id, w, hh, n) = (u(i), u(i + 2), u(i + 4), b[i + 6] as usize);
            i += 7;
            // SAFETY: un solo thread per app.
            let names = unsafe { &mut *core::ptr::addr_of_mut!(NAMES) };
            if i + n <= len && pool + n <= names.len() && a.n < MAX {
                names[pool..pool + n].copy_from_slice(&b[i..i + n]);
                pics()[a.n] = Pic { h: id, w, hh, name: (pool as u16, n as u8) };
                (a.n, pool) = (a.n + 1, pool + n);
            }
            i += n;
            from += 1;
        }
        if from == before {
            return;
        }
    }
}

impl App {
    fn go(&mut self, i: usize) {
        self.cur = i;
        (self.zoom, self.rot, self.pan) = (0, 0, (0, 0));
    }
    fn step(&mut self, d: i32) {
        if self.n > 1 {
            self.go((self.cur as i32 + d).rem_euclid(self.n as i32) as usize);
        }
    }
    fn main_w(&self) -> i32 {
        ww() - if self.thumbs && self.n > 1 && ww() > 400 { STRIP } else { 0 }
    }
    fn zoom_by(&mut self, up: bool) {
        self.zoom = if up {
            if self.zoom == 0 { 150 } else { (self.zoom * 3 / 2).min(800) }
        } else if self.zoom <= 50 {
            0
        } else {
            self.zoom * 2 / 3
        };
        if self.zoom == 0 {
            self.pan = (0, 0);
        }
    }
    fn key(&mut self, out: &mut Out, k: u32) {
        if k & K_SYS != 0 {
            if k & SYS_WHEEL != 0 {
                // Rotella: su = ingrandisce.
                let d = k as u8 as i8;
                if d != 0 {
                    self.zoom_by(d > 0);
                }
            } else if k & 0x0F00_0000 == 0 {
                // SAFETY: un solo thread per app.
                unsafe { *core::ptr::addr_of_mut!(AREA) = (((k >> 12) & 0xFFF) as u16, (k & 0xFFF) as u16) };
            }
            return;
        }
        if k & 0xF800_0000 == K_OPEN {
            // File dato dal sistema: si apre, con le altre della sua cartella.
            let h = (k & 0xFFFF) as u16;
            if let Some(i) = pics()[..self.n].iter().position(|p| p.h == h) {
                return self.go(i);
            }
            load(self, out, h);
            if let Some(i) = pics()[..self.n].iter().position(|p| p.h == h) {
                self.go(i);
            } else if self.n == 0 {
                // Nessun permesso di lettura: solo il file dato, di forma nota (quadrata) al sistema.
                (pics()[0], self.n) = (Pic { h, w: 4, hh: 3, name: (0, 0) }, 1);
                self.go(0);
            }
            return;
        }
        let ctrl = k & K_CTRL != 0;
        let k = if k & K_MENU != 0 { k } else { k & !K_CTRL };
        let pan = |s: &mut Self, dx: i32, dy: i32| s.pan = (s.pan.0 + dx, s.pan.1 + dy);
        match k {
            43 | 61 if ctrl => self.zoom_by(true),
            45 if ctrl => self.zoom_by(false),
            48 if ctrl => (self.zoom, self.pan) = (0, (0, 0)),
            114 if ctrl => self.rot = (self.rot + 3) % 4,
            27 | 32 => self.close = true,
            _ if k == K_MENU | M_IN => self.zoom_by(true),
            _ if k == K_MENU | M_OUT => self.zoom_by(false),
            _ if k == K_MENU | M_FIT => (self.zoom, self.pan) = (0, (0, 0)),
            _ if k == K_MENU | M_ROT => self.rot = (self.rot + 3) % 4,
            _ if k == K_MENU | M_THUMBS => self.thumbs = !self.thumbs,
            K_LEFT if self.zoom > 0 => pan(self, 48, 0),
            K_RIGHT if self.zoom > 0 => pan(self, -48, 0),
            K_UP if self.zoom > 0 => pan(self, 0, 48),
            K_DOWN if self.zoom > 0 => pan(self, 0, -48),
            K_LEFT | K_UP | K_PGUP => self.step(-1),
            K_RIGHT | K_DOWN | K_PGDN => self.step(1),
            K_HOME => self.go(0),
            K_END => self.go(self.n.saturating_sub(1)),
            _ => {}
        }
    }
    fn click(&mut self, x: i32, y: i32) {
        let strip = self.main_w() < ww();
        if strip && x < STRIP {
            // Miniature: la prima in alto è quella che lascia vedere la scelta.
            let i = self.top() + ((y - 12) / 114).max(0) as usize;
            if i < self.n {
                self.go(i);
            }
        } else if self.n > 1 {
            let (m0, m1) = (if strip { STRIP } else { 0 }, ww());
            if x < m0 + 48 {
                self.step(-1);
            } else if x > m1 - 48 {
                self.step(1);
            }
        }
    }
    /// Prima miniatura in vista (la scelta resta visibile).
    fn top(&self) -> usize {
        let fit = ((wh() - 12) / 114).max(1) as usize;
        (self.cur + 1).saturating_sub(fit)
    }
}

/// Zoom, «3/12» e il nome per l'intestazione.
fn paint(d: &mut Cmds, a: &App) {
    let strip = a.main_w() < ww();
    let x0 = if strip { STRIP } else { 0 };
    d.rect(0, 0, ww() as u16, wh() as u16, 0, T_SIDEBAR);
    if a.denied || a.n == 0 {
        let z = [0, 0, ww() as u16, wh() as u16];
        if a.denied {
            d.vuoto(z, 25, "Anteprima non vede i tuoi file", "Concedili in Impostazioni › Privacy e permessi.");
        } else {
            d.vuoto(z, 41, "Nessun documento", "");
        }
        return;
    }
    if strip {
        d.rect(0, 0, STRIP as u16, wh() as u16, 0, T_WINDOW);
        d.rect(STRIP as u16 - 1, 0, 1, wh() as u16, 0, T_SEP);
        for (k, i) in (a.top()..a.n).enumerate() {
            let y = 12 + k as i32 * 114;
            if y > wh() {
                break;
            }
            if i == a.cur {
                d.rect(12, y as u16 - 4, 96, 74, 6, T_ACCENT);
            }
            d.image(16, y as u16, 88, 66, pics()[i].h, 3, false);
        }
    }
    let p = &pics()[a.cur];
    let (mut aw, mut ah) = (p.w.max(1) as i64, p.hh.max(1) as i64);
    if a.rot % 2 == 1 {
        core::mem::swap(&mut aw, &mut ah);
    }
    let (ax, ay, aw_, ah_) = (x0 + 16, 16, (ww() - x0 - 32).max(1) as i64, (wh() - 32).max(1) as i64);
    let fit = (aw_ * 1024 / aw).min(ah_ * 1024 / ah);
    let k = if a.zoom == 0 { fit } else { fit * a.zoom as i64 / 100 };
    let (w, h) = ((aw * k / 1024).clamp(1, 30000) as i32, (ah * k / 1024).clamp(1, 30000) as i32);
    let (x, y) = (ax + (aw_ as i32 - w) / 2 + a.pan.0, ay + (ah_ as i32 - h) / 2 + a.pan.1);
    d.image_ed(x as i16 as u16, y as i16 as u16, w as u16, h as u16, p.h, 0, true, [a.rot as i16, 0, 0, 0, 0, 0]);
    if a.n > 1 {
        for (s, cx) in [(18u8, x0 + 28), (23, ww() - 28)] {
            d.circle(cx as u16, (wh() / 2) as u16, 14, T_TEXT3);
            d.sym(cx as u16 - 8, (wh() / 2) as u16 - 8, 16, s, T_WHITE);
        }
    }
}

fn declare(d: &mut Cmds, a: &App) {
    d.sys();
    d.menu(b"Vista");
    d.item(M_IN as u16, 0, b"Ctrl +", b"Zoom avanti");
    d.item(M_OUT as u16, 0, b"Ctrl -", b"Zoom indietro");
    d.item(M_FIT as u16, 0, b"Ctrl 0", b"Adatta");
    d.item(M_ROT as u16, 0, b"Ctrl R", b"Ruota");
    d.item(M_THUMBS as u16, if a.thumbs { 2 } else { 0 }, b"", b"Miniature");
    if a.n > 0 {
        d.page(name(&pics()[a.cur]));
        let mut b = [0u8; 24];
        let mut i;
        if a.zoom == 0 {
            b[..6].copy_from_slice(b"Adatta");
            i = 6;
        } else {
            i = num(&mut b, 0, a.zoom as u32, 1);
            b[i] = b'%';
            i += 1;
        }
        if a.n > 1 {
            b[i..i + 3].copy_from_slice(" · ".as_bytes());
            i = num(&mut b, i + 3, a.cur as u32 + 1, 1);
            b[i] = b'/';
            i = num(&mut b, i + 1, a.n as u32, 1);
        }
        d.status(&b[..i]);
    }
}

#[no_mangle]
#[link_section = ".text._start"]
extern "C" fn _start() -> ! {
    // SAFETY: un solo thread; `OUT` è nella pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    // SAFETY: come sopra; lo stato sta nei dati, lo stack è di una pagina.
    let a = unsafe { &mut *core::ptr::addr_of_mut!(APP) };
    call(&WANT, &mut out.reply);
    let mut dirty = true;
    loop {
        if dirty {
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            declare(&mut d, a);
            d.declare(&mut out.reply);
            paint(&mut d, a);
            d.send(&mut out.reply);
        }
        if a.close {
            a.close = false;
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            d.req16(15, 0, b"", 0, &[], &mut out.reply);
            d.file_wait(&mut out.reply);
        }
        let Some(k) = next_key(&mut out.reply) else {
            call(&IDLE, &mut out.reply);
            dirty = false;
            continue;
        };
        if k & CLICK != 0 {
            a.click(((k >> 12) & 0xFFF) as i32, (k & 0xFFF) as i32);
        } else {
            a.key(out, k);
        }
        dirty = true;
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
