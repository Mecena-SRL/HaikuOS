// Output su seriale COM1 e su schermo VGA testo (80x25).
use crate::io::{inb, outb};
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

const COM1: u16 = 0x3F8;
const VGA: usize = 0xB8000;
const COLS: usize = 80;
const ROWS: usize = 25;
const BLANK: u16 = 0x0F20;

static mut ROW: usize = 0;
static mut COL: usize = 0;

pub fn init() {
    unsafe {
        outb(COM1 + 1, 0x00); // COM1 a 115200 baud, 8N1, FIFO attivo
        outb(COM1 + 3, 0x80);
        outb(COM1, 0x01);
        outb(COM1 + 1, 0x00);
        outb(COM1 + 3, 0x03);
        outb(COM1 + 2, 0xC7);
        outb(COM1 + 4, 0x0B);
        for i in 0..COLS * ROWS {
            write_volatile((VGA + i * 2) as *mut u16, BLANK);
        }
        ROW = 0;
        COL = 0;
    }
}

fn serial_byte(b: u8) {
    unsafe {
        for _ in 0..100_000 {
            if inb(COM1 + 5) & 0x20 != 0 {
                break;
            }
        }
        outb(COM1, b);
    }
}

fn vga_byte(b: u8) {
    unsafe {
        if b == b'\n' {
            return newline();
        }
        let i = ROW * COLS + COL;
        write_volatile((VGA + i * 2) as *mut u16, 0x0F00 | b as u16);
        COL += 1;
        if COL == COLS {
            newline();
        }
    }
}

unsafe fn newline() {
    COL = 0;
    if ROW + 1 < ROWS {
        ROW += 1;
        return;
    }
    for r in 1..ROWS {
        for c in 0..COLS {
            let v = read_volatile((VGA + (r * COLS + c) * 2) as *const u16);
            write_volatile((VGA + ((r - 1) * COLS + c) * 2) as *mut u16, v);
        }
    }
    for c in 0..COLS {
        write_volatile((VGA + ((ROWS - 1) * COLS + c) * 2) as *mut u16, BLANK);
    }
}

/// Console condivisa tra i core (il core di rete stampa gli avvisi). Rientrante sullo stesso core.
static LOCK: crate::corelock::CoreLock = crate::corelock::CoreLock::new();

/// Vero se qualcuno sta scrivendo: la rete in sottofondo non scrive a metà di un'altra riga.
pub fn busy() -> bool {
    LOCK.held()
}

/// `f` con la console ferma (nessun altro core scrive): per provare COM1 in loopback (`uart.rs`).
/// `f` non deve scrivere sulla console.
pub fn exclusive<R>(f: impl FnOnce() -> R) -> R {
    let _g = LOCK.enter();
    f()
}

pub fn puts(s: &str) {
    let _g = LOCK.enter();
    puts_raw(s);
}

/// Terminale sulla seriale (docs/forme.md): le righe del registro non ci vanno più, la seriale mostra
/// la scrivania in caratteri. Panico ed eccezioni la riaprono.
static QUIET: AtomicBool = AtomicBool::new(false);

pub fn quiet(on: bool) {
    QUIET.store(on, Relaxed);
}

/// Byte grezzi sulla sola seriale (sequenze ANSI del terminale).
pub fn serial(s: &str) {
    let _g = LOCK.enter();
    s.bytes().for_each(serial_byte);
}

/// Un byte arrivato dalla seriale, se c'è.
pub fn serial_read() -> Option<u8> {
    unsafe { (inb(COM1 + 5) & 1 != 0).then(|| inb(COM1)) }
}

fn puts_raw(s: &str) {
    let quiet = QUIET.load(Relaxed);
    for b in s.bytes() {
        if b == b'\n' && !quiet {
            serial_byte(b'\r');
        }
        if !quiet {
            serial_byte(b);
        }
        vga_byte(b);
        keep(b);
    }
}

/// Righe dei driver che sullo schermo UEFI non si vedrebbero (niente VGA testo, niente seriale sui
/// Mac, PC con UEFI): `[bce]`, `[ok] Apple`, `[nv]`, `[ok] NVIDIA`, e gli errori di `[intel]`, di `[amd]`
/// e dello schermo. `main` le mostra prima della scrivania.
static mut LINE: ([u8; 96], usize) = ([0; 96], 0);
static mut KEPT: ([u8; 1536], usize) = ([0; 1536], 0);

fn keep(b: u8) {
    // SAFETY: chiamato sotto LOCK.
    let (line, kept) = unsafe { (&mut *core::ptr::addr_of_mut!(LINE), &mut *core::ptr::addr_of_mut!(KEPT)) };
    if b != b'\n' {
        if line.1 < line.0.len() {
            line.0[line.1] = b;
            line.1 += 1;
        }
        return;
    }
    let l = &line.0[..line.1];
    if [&b"[bce]"[..], b"[ok] Apple", b"[nv]", b"[ok] NVIDIA", b"[intel]", b"[amd]", b"[mk] schermo: errore"].iter().any(|p| l.starts_with(p)) && kept.1 + l.len() < kept.0.len() {
        kept.0[kept.1..kept.1 + l.len()].copy_from_slice(l);
        kept.0[kept.1 + l.len()] = b'\n';
        kept.1 += l.len() + 1;
    }
    line.1 = 0;
}

/// Righe tenute da `keep` (testo ASCII, una per riga).
pub fn kept() -> &'static str {
    let _g = LOCK.enter();
    // SAFETY: solo byte ASCII dalle stringhe dei driver; si scrive solo all'avvio.
    let k = unsafe { &*core::ptr::addr_of!(KEPT) };
    core::str::from_utf8(&k.0[..k.1]).unwrap_or("")
}

pub fn put_dec(mut n: u32) {
    let mut buf = [0u8; 10];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    puts(unsafe { core::str::from_utf8_unchecked(&buf[i..]) });
}

#[macro_export]
macro_rules! kprintln {
    ($s:expr) => {{
        $crate::console::puts($s);
        $crate::console::puts("\n");
    }};
}
