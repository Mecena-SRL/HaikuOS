//! Testo isolato (ring 3 / EL0), come `desk/src/apps/editor.rs`: righe, cursore, spaziatura
//! fissa. Vede solo il file che l'utente gli dà (Apri con, `K_OPEN`) o quello nuovo che crea in
//! Documenti al primo salvataggio; salva da solo poco dopo l'ultima modifica.
#![no_std]
#![no_main]
extern crate alloc;

#[path = "../../heap.rs"]
mod heap;
#[path = "../../kit.rs"]
mod kit;
use alloc::string::String;
use alloc::vec::Vec;
use kit::*;

/// Righe (punti; finestra in `iso::PROGS`): altezza di riga, righe visibili, larghezza media di
/// un carattere per il clic (come la scrivania).
const LH: u16 = 22;
const ROWS: usize = 17;
const AVG: u16 = 8;
const M_MONO: u32 = K_MENU | 1;

#[repr(C)]
struct Out {
    cmds: [u8; 16384],
    reply: [u8; 16],
}
#[used]
#[link_section = ".note.haiku"]
static CAPS: [u32; 6] = [6, 4, 1, u32::from_le_bytes(*b"Haik"), u32::from_le_bytes(*b"u\0\0\0"), 0x03];
#[link_section = ".bss.app"]
static mut OUT: Out = Out { cmds: [0; 16384], reply: [0; 16] };

struct Ed {
    lines: Vec<String>,
    row: usize,
    col: usize,
    scroll: usize,
    mono: bool,
    /// File dato dall'utente (0 = ancora nessuno), modifiche da salvare e ora dell'ultima.
    h: u8,
    dirty: bool,
    at: u32,
}

fn byte(l: &str, col: usize) -> usize {
    l.char_indices().nth(col).map_or(l.len(), |(b, _)| b)
}

impl Ed {
    fn len(&self, r: usize) -> usize {
        self.lines[r].chars().count()
    }
    fn insert(&mut self, c: char) {
        let b = byte(&self.lines[self.row], self.col);
        self.lines[self.row].insert(b, c);
        self.col += 1;
    }
    /// Esito: il testo è cambiato.
    fn key(&mut self, k: u32) -> bool {
        match k {
            M_MONO => self.mono = !self.mono,
            9 => (0..4).for_each(|_| self.insert(' ')),
            13 => {
                let b = byte(&self.lines[self.row], self.col);
                let rest = self.lines[self.row].split_off(b);
                self.lines.insert(self.row + 1, rest);
                (self.row, self.col) = (self.row + 1, 0);
            }
            8 if self.col > 0 => {
                let b = byte(&self.lines[self.row], self.col - 1);
                self.lines[self.row].remove(b);
                self.col -= 1;
            }
            8 if self.row > 0 => {
                let l = self.lines.remove(self.row);
                self.row -= 1;
                self.col = self.len(self.row);
                self.lines[self.row].push_str(&l);
            }
            K_DEL if self.col < self.len(self.row) => {
                let b = byte(&self.lines[self.row], self.col);
                self.lines[self.row].remove(b);
            }
            K_DEL if self.row + 1 < self.lines.len() => {
                let l = self.lines.remove(self.row + 1);
                self.lines[self.row].push_str(&l);
            }
            _ => {
                match k {
                    K_LEFT if self.col > 0 => self.col -= 1,
                    K_LEFT if self.row > 0 => (self.row, self.col) = (self.row - 1, self.len(self.row - 1)),
                    K_RIGHT if self.col < self.len(self.row) => self.col += 1,
                    K_RIGHT if self.row + 1 < self.lines.len() => (self.row, self.col) = (self.row + 1, 0),
                    K_UP => self.row = self.row.saturating_sub(1),
                    K_DOWN => self.row = (self.row + 1).min(self.lines.len() - 1),
                    K_PGUP => self.row = self.row.saturating_sub(ROWS),
                    K_PGDN => self.row = (self.row + ROWS).min(self.lines.len() - 1),
                    K_HOME => self.col = 0,
                    K_END => self.col = self.len(self.row),
                    _ => match char::from_u32(k).filter(|c| !c.is_control()) {
                        Some(c) => {
                            self.insert(c);
                            return true;
                        }
                        None => return false,
                    },
                }
                self.col = self.col.min(self.len(self.row));
                return false;
            }
        }
        k != M_MONO
    }
    fn click(&mut self, x: u16, y: u16) {
        self.row = (y.saturating_sub(12) / LH) as usize + self.scroll;
        self.row = self.row.min(self.lines.len() - 1);
        self.col = (x.saturating_sub(20) / AVG) as usize;
        self.col = self.col.min(self.len(self.row));
    }
    fn text(&self) -> String {
        self.lines.join("\n")
    }
}

fn paint(d: &mut Cmds, e: &mut Ed) {
    if e.row < e.scroll {
        e.scroll = e.row;
    } else if e.row >= e.scroll + ROWS {
        e.scroll = e.row + 1 - ROWS;
    }
    for (i, l) in e.lines.iter().enumerate().skip(e.scroll).take(ROWS) {
        let caret = if i == e.row { e.col as u16 } else { u16::MAX };
        d.caret_line(20, 12 + (i - e.scroll) as u16 * LH, T_TEXT, e.mono, caret, l.as_bytes());
    }
}

fn declare(d: &mut Cmds, e: &Ed, reply: &mut [u8; 16]) {
    d.menu(b"Formato");
    d.item(1, e.mono as u8 * 2, b"", b"Spaziatura fissa");
    let words: usize = e.lines.iter().map(|l| l.split_whitespace().count()).sum();
    let s = alloc::format!("{} parole — riga {}, colonna {}", words, e.row + 1, e.col + 1);
    d.status(s.as_bytes());
    d.declare(reply);
}

/// Legge tutto il file `h` dato dall'utente.
fn load(out: &mut Out, h: u8) -> Option<String> {
    let mut v = Vec::new();
    loop {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req(1, h, b"", v.len() as u32, &[], &mut out.reply);
        let n = d.file_wait(&mut out.reply)?;
        v.extend_from_slice(&out.cmds[..n]);
        if n < 4096 {
            return String::from_utf8(v).ok();
        }
    }
}

/// Salva: al primo salvataggio senza file ne crea uno nuovo in Documenti.
fn save(out: &mut Out, e: &mut Ed) {
    if e.h == 0 {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req(5, 0, "Senza titolo.txt".as_bytes(), 0, &[], &mut out.reply);
        match d.file_wait(&mut out.reply) {
            Some(1..) => e.h = out.cmds[0],
            _ => return,
        }
    }
    let t = e.text();
    let mut off = 0;
    for part in t.as_bytes().chunks(4000).chain(t.is_empty().then_some(&b""[..])) {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req(2, e.h, b"", off, part, &mut out.reply);
        if d.file_wait(&mut out.reply).is_none() {
            return;
        }
        off += part.len() as u32;
    }
    e.dirty = false;
}

fn now(reply: &mut [u8; 16]) -> u32 {
    call(&TIME, reply);
    u32_at(reply, 1)
}

#[no_mangle]
#[link_section = ".text._start"]
extern "C" fn _start() -> ! {
    // SAFETY: un solo thread; `OUT` è all'inizio della pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    call(&WANT, &mut out.reply);
    let mut e = Ed { lines: alloc::vec![String::new()], row: 0, col: 0, scroll: 0, mono: false, h: 0, dirty: false, at: 0 };
    let mut redraw = true;
    loop {
        if redraw {
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            paint(&mut d, &mut e);
            d.send(&mut out.reply);
            declare(&mut d, &e, &mut out.reply);
        }
        let Some(k) = next_key(&mut out.reply) else {
            if e.dirty && now(&mut out.reply).wrapping_sub(e.at) > 800 {
                save(out, &mut e);
            }
            call(&IDLE, &mut out.reply);
            redraw = false;
            continue;
        };
        if k & 0xFF00_0000 == K_OPEN {
            // Il file scelto dall'utente (anche mentre ne ha già uno: prima salva quello).
            if e.dirty {
                save(out, &mut e);
            }
            e.h = k as u8;
            let t = load(out, e.h).unwrap_or_default();
            e.lines = t.split('\n').map(|l| String::from(l.trim_end_matches('\r'))).collect();
            (e.row, e.col, e.scroll) = (0, 0, 0);
        } else if k & CLICK != 0 && k & K_MENU == 0 {
            e.click((k >> 12 & 0xFFF) as u16, (k & 0xFFF) as u16);
        } else if k & 0xF000_0000 != K_FILE && e.key(k) {
            (e.dirty, e.at) = (true, now(&mut out.reply));
        }
        redraw = true;
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
