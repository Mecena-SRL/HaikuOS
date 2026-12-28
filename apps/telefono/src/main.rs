//! Telefono isolato (ring 3 / EL0) col cuore `haiku-telefono` (docs/telefono.md §7), lo stesso
//! della scrivania (`desk/src/apps/phone.rs`): chiamate, filtro con l'assistente, registrazione,
//! Protezione. Disegno a comandi coi segni del telefono, ☰, verbi e promemoria dichiarati;
//! cronologia, spam, bloccati e scelte nel file `telefono` della cartella dell'app (`Call::File`).
//! L'ora da `Call::Time` a ogni giro. Senza una linea le chiamate non partono (lo dice);
//! gli SMS sono l'app Messaggi.
#![no_std]
#![no_main]
extern crate alloc;

#[path = "../../heap.rs"]
mod heap;
#[path = "../../pila.rs"]
mod pila;
#[path = "../../kit.rs"]
mod kit;
use alloc::vec::Vec;
use haiku_telefono::{minuti, Telefono};
use kit::*;

const FILE: &[u8] = b"telefono";

#[repr(C)]
struct Out {
    cmds: [u8; 16384],
    reply: [u8; 16],
}
#[used]
#[link_section = ".note.haiku"]
static CAPS: [u32; 6] = [6, 4, 1, u32::from_le_bytes(*b"Haik"), u32::from_le_bytes(*b"u\0\0\0"), 0x1003];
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

/// Il file dell'app a pezzi da 4 KB.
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

/// La rubrica di sistema (op 60); vuota senza il permesso della persona.
fn rubrica(out: &mut Out) -> Vec<u8> {
    let mut v = Vec::new();
    loop {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req(60, 0, b"", v.len() as u32, &[], &mut out.reply);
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
    for part in s.as_bytes().chunks(4000) {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.file(true, FILE, off, part, &mut out.reply);
        if d.file_wait(&mut out.reply).is_none() {
            return;
        }
        off += part.len() as u32;
    }
}

/// Adesso dal kernel: minuti dal 2000 e secondi dal 2000; niente senza data.
fn now(r: &mut [u8; 16]) -> Option<(u32, u32)> {
    call(&TIME, r);
    let s = u32_at(r, 5) % 86_400;
    (r[10] >= 1).then(|| {
        let m = minuti(2000 + r[9] as i32, r[10] as u32, r[11] as u32, s / 3600, s / 60 % 60);
        (m, m * 60 + s % 60)
    })
}

extern "C" fn vai() -> ! {
    // SAFETY: un solo thread; `OUT` è all'inizio della pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    call(&WANT, &mut out.reply);
    let mut t = Telefono::new();
    t.now = now(&mut out.reply).map_or(0, |n| n.0);
    // Il modem vero non c'è ancora: niente chiamate né cronologia finte.
    t.ph.modem.online = false;
    t.load(core::str::from_utf8(&load(out)).unwrap_or(""));
    let (mut v, mut redraw, mut letta) = (Vec::new(), true, u32::MAX);
    loop {
        if let Some((m, s)) = now(&mut out.reply) {
            redraw |= t.tick(s, m);
        }
        // Chi si aggiunge in Contatti compare qui entro un minuto.
        if letta != t.now {
            letta = t.now;
            redraw |= t.contatti(core::str::from_utf8(&rubrica(out)).unwrap_or(""));
        }
        if t.salvare() {
            save(out, &t.save());
        }
        if core::mem::take(&mut redraw) {
            t.paint(&mut v);
            send(out, &v, false);
            t.declare(&mut v);
            send(out, &v, true);
        }
        match next_key(&mut out.reply) {
            Some(k) if k & 0xF000_0000 != K_FILE => {
                if t.key(k) == Some(true) {
                    save(out, &t.save());
                }
                redraw = true;
            }
            Some(_) => {}
            None => call(&IDLE, &mut out.reply),
        }
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
