//! Calendario isolato (ring 3 / EL0): mese con oggi evidenziato, mesi avanti e indietro,
//! promemoria per giorno (in memoria, come il Calendario della scrivania). Data con `Time`,
//! tasti e clic con `Input`, disegno con `Paint`.
#![no_std]
#![no_main]

#[path = "../../kit.rs"]
mod kit;
use kit::*;

const MONTHS: [&str; 12] = ["Gennaio", "Febbraio", "Marzo", "Aprile", "Maggio", "Giugno", "Luglio", "Agosto", "Settembre", "Ottobre", "Novembre", "Dicembre"];
const DAYS: [&[u8]; 7] = [b"Lun", b"Mar", b"Mer", b"Gio", b"Ven", b"Sab", b"Dom"];
/// Griglia: angolo, cella, colonna laterale (punti; finestra 640x480 in `iso::PROGS`).
const GX: u16 = 12;
const GY: u16 = 76;
const CW: u16 = 57;
const CH: u16 = 56;
const SX: u16 = 424;
const SW: u16 = 204;
/// Pulsanti ‹ Oggi › in alto a destra: (x, w).
const NAV: [(u16, u16); 3] = [(480, 32), (520, 60), (588, 32)];
const NOTE: usize = 40;
/// Voci del ☰ e Ctrl+T (Oggi).
const M_PREV: u32 = K_MENU | 1;
const M_NEXT: u32 = K_MENU | 2;
const M_TODAY: u32 = K_MENU | 3;
const T_KEY: u32 = K_CTRL | 't' as u32;

#[repr(C)]
struct Out {
    cmds: [u8; 4096],
    reply: [u8; 16],
}
/// Manifest: schermo e tasti (`haiku-caps`). Nota ELF `Haiku`, tipo 1.
#[used]
#[link_section = ".note.haiku"]
static CAPS: [u32; 6] = [6, 4, 1, u32::from_le_bytes(*b"Haik"), u32::from_le_bytes(*b"u\0\0\0"), 0x03];
#[link_section = ".bss.app"]
static mut OUT: Out = Out { cmds: [0; 4096], reply: [0; 16] };
/// Promemoria da salvare (32 da 4 + `NOTE` byte).
static mut SAVE: [u8; 32 * (4 + NOTE)] = [0; 32 * (4 + NOTE)];
const FILE: &[u8] = b"promemoria";
/// Stato nelle pagine dati, non sullo stack (una pagina).
static mut CAL: Cal = Cal { y: 2026, m: 1, sel: 1, today: (0, 0, 0), ev: [(0, 0, 0, 0, [0; NOTE]); 32], nev: 0, input: [0; NOTE], n: 0 };

fn weekday(y: u32, m: u32, d: u32) -> u32 {
    const T: [u32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    (y + y / 4 - y / 100 + y / 400 + T[(m - 1) as usize] + d) % 7
}

fn days_in(y: u32, m: u32) -> u32 {
    match m {
        2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Promemoria: anno, mese, giorno, lunghezza del testo, testo UTF-8.
type Event = (u32, u32, u32, u8, [u8; NOTE]);

struct Cal {
    /// Mese mostrato e giorno scelto; oggi dalla data di sistema.
    y: u32,
    m: u32,
    sel: u32,
    today: (u32, u32, u32),
    ev: [Event; 32],
    nev: usize,
    input: [u8; NOTE],
    n: usize,
}

impl Cal {
    fn shift(&mut self, d: i32) {
        let m = self.m as i32 - 1 + d;
        (self.y, self.m) = ((self.y as i32 + m.div_euclid(12)) as u32, m.rem_euclid(12) as u32 + 1);
        self.sel = self.sel.min(days_in(self.y, self.m));
    }
    fn go_today(&mut self) {
        (self.y, self.m, self.sel) = self.today;
    }
    /// Sposta il giorno scelto di `d`, passando di mese se serve.
    fn step(&mut self, d: i32) {
        let s = self.sel as i32 + d;
        if s < 1 {
            self.shift(-1);
            self.sel = (days_in(self.y, self.m) as i32 + s) as u32;
        } else if s > days_in(self.y, self.m) as i32 {
            self.sel = (s - days_in(self.y, self.m) as i32) as u32;
            self.shift(1);
        } else {
            self.sel = s as u32;
        }
    }
    fn of_day(&self, d: u32) -> impl Iterator<Item = &[u8]> {
        let (y, m) = (self.y, self.m);
        self.ev[..self.nev].iter().filter(move |e| (e.0, e.1, e.2) == (y, m, d)).map(|e| &e.4[..e.3 as usize])
    }
    fn key(&mut self, k: u32) {
        match k {
            13 | 10 if self.n > 0 && self.nev < self.ev.len() => {
                self.ev[self.nev] = (self.y, self.m, self.sel, self.n as u8, self.input);
                (self.nev, self.n) = (self.nev + 1, 0);
            }
            8 => {
                while self.n > 0 {
                    self.n -= 1;
                    if self.input[self.n] & 0xC0 != 0x80 {
                        break;
                    }
                }
            }
            27 => self.n = 0,
            K_PGUP => self.shift(-1),
            K_PGDN => self.shift(1),
            M_TODAY | T_KEY => self.go_today(),
            M_PREV => self.shift(-1),
            M_NEXT => self.shift(1),
            K_LEFT => self.step(-1),
            K_RIGHT => self.step(1),
            K_UP => self.step(-7),
            K_DOWN => self.step(7),
            _ => {
                let Some(c) = char::from_u32(k).filter(|c| !c.is_control()) else { return };
                if self.n + c.len_utf8() <= NOTE {
                    self.n += c.encode_utf8(&mut self.input[self.n..]).len();
                }
            }
        }
    }
    fn first(&self) -> u32 {
        (weekday(self.y, self.m, 1) + 6) % 7
    }
    fn click(&mut self, x: u16, y: u16) {
        if (12..38).contains(&y) {
            match NAV.iter().position(|&(nx, w)| (nx..nx + w).contains(&x)) {
                Some(0) => self.shift(-1),
                Some(1) => self.go_today(),
                Some(2) => self.shift(1),
                _ => {}
            }
        } else if x >= GX && y >= GY && x < GX + 7 * CW {
            let k = ((y - GY) / CH * 7 + (x - GX) / CW) as u32;
            let d = (k + 1).wrapping_sub(self.first());
            if (1..=days_in(self.y, self.m)).contains(&d) {
                self.sel = d;
            }
        }
    }
}

fn paint(d: &mut Cmds, c: &Cal) {
    let mut b = [0u8; 24];
    let name = MONTHS[(c.m - 1) as usize].as_bytes();
    b[..name.len()].copy_from_slice(name);
    b[name.len()] = b' ';
    let n = num(&mut b, name.len() + 1, c.y, 4);
    d.text(16, 12, 0, 1, T_TEXT, true, &b[..n]);
    for (i, l) in [b"\xE2\x80\xB9" as &[u8], b"Oggi", b"\xE2\x80\xBA"].iter().enumerate() {
        d.button_h(NAV[i].0, 12, NAV[i].1, 26, l, false);
    }
    for (i, l) in DAYS.iter().enumerate() {
        d.text(GX + i as u16 * CW, 54, CW, 12, T_TEXT2, false, l);
    }
    let first = c.first();
    for day in 1..=days_in(c.y, c.m) {
        let k = first + day - 1;
        let (x, y) = (GX + (k % 7) as u16 * CW, GY + (k / 7) as u16 * CH);
        if day == c.sel {
            d.rect(x + 2, y + 2, CW - 4, CH - 4, 8, T_SEL);
        }
        let today = (c.y, c.m, day) == c.today;
        if today {
            d.circle(x + 19, y + 19, 13, T_RED);
        }
        let n = num(&mut b, 0, day, 1);
        d.text(x + 6, y + 10, 26, 0, if today { T_WHITE } else { T_TEXT }, false, &b[..n]);
        if c.of_day(day).next().is_some() {
            d.circle(x + CW / 2, y + CH - 10, 3, T_ACCENT);
        }
    }
    // Colonna del giorno scelto: promemoria e campo per aggiungerne.
    d.rect(SX, 52, SW, 372, 10, T_SIDEBAR);
    let n = num(&mut b, 0, c.sel, 1);
    b[n] = b' ';
    let name = MONTHS[(c.m - 1) as usize].as_bytes();
    b[n + 1..n + 1 + name.len()].copy_from_slice(name);
    d.text(SX + 12, 62, 0, 0, T_TEXT, true, &b[..n + 1 + name.len()]);
    let mut y = 92;
    for e in c.of_day(c.sel) {
        let mut l = [0u8; NOTE + 4];
        l[..4].copy_from_slice("• ".as_bytes());
        l[4..4 + e.len()].copy_from_slice(e);
        d.text(SX + 12, y, 0, 13, T_TEXT, false, &l[..4 + e.len()]);
        y += 20;
    }
    if y == 92 {
        d.text(SX + 12, y, 0, 13, T_TEXT3, false, b"Nessun promemoria");
    }
    d.rect(SX + 8, 384, SW - 16, 30, 6, T_SEP);
    d.rect(SX + 9, 385, SW - 18, 28, 5, T_FIELD);
    if c.n == 0 {
        d.text(SX + 16, 391, 0, 13, T_TEXT3, false, b"Nuovo promemoria, Invio");
    } else {
        d.text(SX + 16, 391, 0, 13, T_TEXT, false, &c.input[..c.n]);
    }
}

#[no_mangle]
#[link_section = ".text._start"]
extern "C" fn _start() -> ! {
    // SAFETY: un solo thread; `OUT` è nella pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    call(&WANT, &mut out.reply);
    call(&TIME, &mut out.reply);
    let today = (2000 + out.reply[9] as u32, (out.reply[10] as u32).clamp(1, 12), (out.reply[11] as u32).max(1));
    // SAFETY: un solo thread.
    let c = unsafe { &mut *core::ptr::addr_of_mut!(CAL) };
    c.today = today;
    c.go_today();
    // Promemoria salvati nella cartella dell'app: anno-2000, mese, giorno, n, testo.
    let mut d = Cmds { b: &mut out.cmds, n: 0 };
    d.file(false, FILE, 0, &[], &mut out.reply);
    let n = d.file_wait(&mut out.reply).unwrap_or(0);
    let mut i = 0;
    while i + 4 <= n && c.nev < c.ev.len() {
        let (b, l) = (&out.cmds[i..], (out.cmds[i + 3] as usize).min(NOTE));
        let e = &mut c.ev[c.nev];
        (e.0, e.1, e.2, e.3) = (2000 + b[0] as u32, b[1] as u32, b[2] as u32, l as u8);
        e.4[..l].copy_from_slice(&b[4..(4 + l).min(b.len())]);
        (c.nev, i) = (c.nev + 1, i + 4 + l);
    }
    let mut dirty = true;
    loop {
        if dirty {
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            paint(&mut d, c);
            d.send(&mut out.reply);
            d.menu(b"Vai");
            d.item(1, 0, b"PagSu", b"Mese precedente");
            d.item(2, 0, b"PagGi\xc3\xb9", b"Mese successivo");
            d.sep();
            d.item(3, 0, b"Ctrl+T", b"Oggi");
            let mut b = [0u8; 24];
            let i = num(&mut b, 0, c.nev as u32, 1);
            b[i..i + 11].copy_from_slice(b" promemoria");
            d.status(&b[..i + 11]);
            d.declare(&mut out.reply);
        }
        call(&INPUT, &mut out.reply);
        if out.reply[0] != 0x85 {
            // Oggi cambia a mezzanotte: la data si rilegge quando non ci sono tasti.
            call(&TIME, &mut out.reply);
            let t = (2000 + out.reply[9] as u32, out.reply[10] as u32, out.reply[11] as u32);
            dirty = t != c.today && t.1 >= 1;
            c.today = if t.1 >= 1 { t } else { c.today };
            call(&IDLE, &mut out.reply);
            continue;
        }
        let k = u32_at(&out.reply, 1);
        let before = c.nev;
        if k & CLICK != 0 {
            c.click((k >> 12 & 0xFFF) as u16, (k & 0xFFF) as u16);
        } else {
            c.key(k);
        }
        if c.nev != before {
            // SAFETY: un solo thread.
            let buf = unsafe { &mut *core::ptr::addr_of_mut!(SAVE) };
            let mut n = 0;
            for e in &c.ev[..c.nev] {
                buf[n..n + 4].copy_from_slice(&[(e.0 - 2000) as u8, e.1 as u8, e.2 as u8, e.3]);
                buf[n + 4..n + 4 + e.3 as usize].copy_from_slice(&e.4[..e.3 as usize]);
                n += 4 + e.3 as usize;
            }
            Cmds { b: &mut out.cmds, n: 0 }.file(true, FILE, 0, &buf[..n], &mut out.reply);
        }
        dirty = true;
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
