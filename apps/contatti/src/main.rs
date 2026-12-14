//! Contatti isolati (ring 3 / EL0): stessa rubrica e stessi controlli del telefono
//! (`haiku-phonecore`), elenco con ricerca, nuovo contatto, rubrica salvata nella cartella
//! dell'app. Disegno con `Paint`, ☰ e stato con `Declare`, file con `File`.
#![no_std]
#![no_main]
extern crate alloc;

#[path = "../../heap.rs"]
mod heap;
#[path = "../../kit.rs"]
mod kit;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_phonecore::contacts::Book;
use kit::*;

/// Colonna dell'elenco e del modulo (punti; finestra in `iso::PROGS`).
const LW: u16 = 252;
const FX: u16 = 264;
const FW: u16 = 280;
const ROW: u16 = 44;
const FILE: &[u8] = b"rubrica";

#[repr(C)]
struct Out {
    cmds: [u8; 4096],
    reply: [u8; 16],
}
#[used]
#[link_section = ".note.haiku"]
static CAPS: [u32; 6] = [6, 4, 1, u32::from_le_bytes(*b"Haik"), u32::from_le_bytes(*b"u\0\0\0"), 0x03];
#[link_section = ".bss.app"]
static mut OUT: Out = Out { cmds: [0; 4096], reply: [0; 16] };

struct St {
    book: Book,
    /// Ricerca, nome, numero; `focus` è il campo attivo.
    f: [String; 3],
    focus: usize,
    sel: Option<u32>,
    /// Contatti mostrati (id), nell'ordine dell'elenco.
    rows: Vec<u32>,
}

impl St {
    fn refresh(&mut self) {
        let q = self.f[0].to_lowercase();
        self.rows = self.book.search("").iter().filter(|c| q.is_empty() || c.name.to_lowercase().contains(&q) || c.phones.iter().any(|p| p.contains(&q))).map(|c| c.id).collect();
    }
    /// Come `desk/src/apps/contacts.rs`: solo cifre e '+' nel numero.
    fn add(&mut self) -> bool {
        let num: String = self.f[2].chars().filter(|c| c.is_ascii_digit() || *c == '+').collect();
        let ok = self.book.add(self.f[1].trim(), &[num.as_str()], &[]).is_ok();
        if ok {
            self.f[1].clear();
            self.f[2].clear();
            self.focus = 1;
        }
        ok
    }
    fn step(&mut self, d: isize) {
        let i = self.sel.and_then(|s| self.rows.iter().position(|&r| r == s)).map_or(0, |i| (i as isize + d).clamp(0, self.rows.len() as isize - 1) as usize);
        self.sel = self.rows.get(i).copied();
    }
    /// Esito: la rubrica è cambiata (da salvare).
    fn key(&mut self, k: u32) -> bool {
        match k {
            9 => self.focus = (self.focus + 1) % 3,
            13 if self.focus > 0 => return self.add(),
            27 => self.f[self.focus].clear(),
            8 => drop(self.f[self.focus].pop()),
            K_UP => self.step(-1),
            K_DOWN => self.step(1),
            M_NEW | N_KEY => self.focus = 1,
            M_DEL => return self.sel.take().is_some_and(|s| self.book.remove(s).is_ok()),
            _ => {
                if let Some(c) = char::from_u32(k).filter(|c| !c.is_control()) {
                    if self.f[self.focus].len() < 64 {
                        self.f[self.focus].push(c);
                    }
                }
            }
        }
        false
    }
    fn click(&mut self, x: u16, y: u16) -> bool {
        if x < LW && (12..42).contains(&y) {
            self.focus = 0;
        } else if x < LW && y >= 50 {
            self.sel = self.rows.get(((y - 50) / ROW) as usize).copied().or(self.sel);
        } else if x >= FX && (40..70).contains(&y) {
            self.focus = 1;
        } else if x >= FX && (80..110).contains(&y) {
            self.focus = 2;
        } else if x >= FX + FW - 100 && (122..150).contains(&y) {
            return self.add();
        }
        false
    }
}

const M_NEW: u32 = K_MENU | 1;
const M_DEL: u32 = K_MENU | 2;
const N_KEY: u32 = K_CTRL | 'n' as u32;

fn field(d: &mut Cmds, x: u16, y: u16, w: u16, t: &str, hint: &[u8], on: bool) {
    d.rect(x, y, w, 30, 6, if on { T_ACCENT } else { T_SEP });
    d.rect(x + 1, y + 1, w - 2, 28, 5, T_FIELD);
    if t.is_empty() && !on {
        d.text(x + 9, y + 7, 0, 0, T_TEXT3, false, hint);
    } else {
        let mut b = [0u8; 70];
        b[..t.len()].copy_from_slice(t.as_bytes());
        let n = t.len() + on as usize;
        b[t.len()] = b'|';
        d.text(x + 9, y + 7, 0, 0, T_TEXT, false, &b[..n]);
    }
}

fn paint(d: &mut Cmds, s: &St) {
    field(d, 12, 12, LW - 12, &s.f[0], b"Cerca", s.focus == 0);
    if s.rows.is_empty() {
        d.text(22, 58, 0, 0, T_TEXT3, false, b"Nessun contatto");
    }
    for (i, &id) in s.rows.iter().enumerate().take(9) {
        let Some(c) = s.book.get(id) else { continue };
        let y = 50 + i as u16 * ROW;
        if s.sel == Some(id) {
            d.rect(12, y, LW - 12, ROW - 2, 6, T_SEL);
        }
        d.text(22, y + 5, 0, 0, T_TEXT, true, c.name.as_bytes());
        d.text(22, y + 23, 0, 0, T_TEXT2, false, c.phones.first().map_or(&b""[..], |p| p.as_bytes()));
    }
    d.text(FX, 14, 0, 0, T_TEXT2, true, b"Nuovo contatto");
    field(d, FX, 40, FW, &s.f[1], b"Nome", s.focus == 1);
    field(d, FX, 80, FW, &s.f[2], b"Numero", s.focus == 2);
    d.button_h(FX + FW - 100, 122, 100, 28, b"Aggiungi", true);
}

fn declare(d: &mut Cmds, s: &St, reply: &mut [u8; 16]) {
    d.menu(b"Contatto");
    d.item(1, 0, b"Ctrl+N", b"Nuovo contatto");
    d.item(2, s.sel.is_none() as u8, b"", b"Elimina");
    let mut b = [0u8; 24];
    let i = num(&mut b, 0, s.book.len() as u32, 1);
    let w: &[u8] = if s.book.len() == 1 { b" contatto" } else { b" contatti" };
    b[i..i + w.len()].copy_from_slice(w);
    d.status(&b[..i + w.len()]);
    d.declare(reply);
}

/// Rubrica nella cartella dell'app: una riga per contatto, `nome<TAB>numero`.
fn load(out: &mut Out, s: &mut St) {
    let mut text = Vec::new();
    loop {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.file(false, FILE, text.len() as u32, &[], &mut out.reply);
        let Some(n) = d.file_wait(&mut out.reply) else { break };
        text.extend_from_slice(&out.cmds[..n]);
        if n < 4096 {
            break;
        }
    }
    for l in core::str::from_utf8(&text).unwrap_or("").lines() {
        let (name, num) = l.split_once('\t').unwrap_or((l, ""));
        let _ = s.book.add(name, &[num], &[]);
    }
}

fn save(out: &mut Out, s: &St) {
    let mut t = String::new();
    for c in s.book.search("") {
        t.push_str(&c.name);
        t.push('\t');
        t.push_str(c.phones.first().map_or("", |p| p.as_str()));
        t.push('\n');
    }
    let mut off = 0;
    for part in t.as_bytes().chunks(4000).chain(t.is_empty().then_some(&b""[..])) {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.file(true, FILE, off, part, &mut out.reply);
        if d.file_wait(&mut out.reply).is_none() {
            break;
        }
        off += part.len() as u32;
    }
}

#[no_mangle]
#[link_section = ".text._start"]
extern "C" fn _start() -> ! {
    // SAFETY: un solo thread; `OUT` è all'inizio della pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    call(&WANT, &mut out.reply);
    let mut s = St { book: Book::new(), f: Default::default(), focus: 1, sel: None, rows: Vec::new() };
    load(out, &mut s);
    let mut dirty = true;
    loop {
        if dirty {
            s.refresh();
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            paint(&mut d, &s);
            d.send(&mut out.reply);
            declare(&mut d, &s, &mut out.reply);
        }
        let Some(k) = next_key(&mut out.reply) else {
            call(&IDLE, &mut out.reply);
            dirty = false;
            continue;
        };
        let changed = if k & CLICK != 0 && k & K_MENU == 0 { s.click((k >> 12 & 0xFFF) as u16, (k & 0xFFF) as u16) } else { s.key(k) };
        if changed {
            save(out, &s);
        }
        dirty = true;
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
