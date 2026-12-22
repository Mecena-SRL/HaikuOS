//! Posta isolata (ring 3 / EL0) col cuore `haiku-posta` (come KMail), lo stesso della scrivania
//! (`desk/src/apps/mail.rs`): disegno a comandi, ☰ e verbi dichiarati, cartelle salvate nella
//! cartella dell'app (`Call::File`), ora da `Call::Time`.
#![no_std]
#![no_main]
extern crate alloc;

#[path = "../../heap.rs"]
mod heap;
#[path = "../../kit.rs"]
mod kit;
use alloc::vec::Vec;
use haiku_posta::{stamp, Posta};
use kit::*;

const FILE: &[u8] = b"posta";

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

fn send(out: &mut Out, v: &[u8], declare: bool) {
    let n = v.len().min(out.cmds.len());
    out.cmds[..n].copy_from_slice(&v[..n]);
    let mut d = Cmds { b: &mut out.cmds, n };
    if declare {
        d.declare(&mut out.reply)
    } else {
        d.send(&mut out.reply)
    }
}

/// Le cartelle salvate (`Posta::save`), a pezzi da 4 KB.
fn load(out: &mut Out) -> Vec<u8> {
    let mut v = Vec::new();
    loop {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.file(false, FILE, v.len() as u32, &[], &mut out.reply);
        let Some(n) = d.file_wait(&mut out.reply) else { return v };
        v.extend_from_slice(&out.cmds[..n]);
        if n < 4096 {
            return v;
        }
    }
}

/// Riscrive tutto: ogni scrittura taglia il file dove comincia.
fn save(out: &mut Out, s: &str) {
    let mut off = 0;
    for part in s.as_bytes().chunks(4000).chain(s.is_empty().then_some(&b""[..])) {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.file(true, FILE, off, part, &mut out.reply);
        if d.file_wait(&mut out.reply).is_none() {
            return;
        }
        off += part.len() as u32;
    }
}

/// Adesso dal kernel: data [anno-2000, mese, giorno] e secondi del giorno.
fn now(r: &mut [u8; 16]) -> u32 {
    call(&TIME, r);
    let s = u32_at(r, 5);
    stamp(2000 + r[9] as u32, r[10] as u32, r[11] as u32, s / 3600 % 24, s / 60 % 60)
}

#[no_mangle]
#[link_section = ".text._start"]
extern "C" fn _start() -> ! {
    // SAFETY: un solo thread; `OUT` è all'inizio della pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    call(&WANT, &mut out.reply);
    let mut p = Posta::new();
    if let Ok(s) = core::str::from_utf8(&load(out)) {
        p.load(s);
    }
    let (mut v, mut redraw) = (Vec::new(), true);
    loop {
        if redraw {
            p.now = now(&mut out.reply);
            p.paint(&mut v);
            send(out, &v, false);
            p.declare(&mut v);
            send(out, &v, true);
        }
        // Tutti i tasti in coda (un testo incollato), poi un disegno solo.
        redraw = false;
        while let Some(k) = next_key(&mut out.reply) {
            if k & 0xF000_0000 != K_FILE && p.key(k) == Some(true) {
                save(out, &p.save());
            }
            redraw = true;
        }
        if !redraw {
            call(&IDLE, &mut out.reply);
        }
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
