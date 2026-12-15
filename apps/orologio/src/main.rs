//! Orologio isolato (ring 3 / EL0) col cuore `haiku-orologio` (come GNOME Orologi), lo stesso
//! della scrivania (`desk/src/apps/clock.rs`): disegno a comandi, ☰ e verbi dichiarati; città,
//! sveglie e timer nel file `orologio` della cartella dell'app (`Call::File`). Le prossime
//! sveglie e la fine dei timer vanno nella dichiarazione (record 7): le tiene il sistema, che
//! avvisa anche a Orologio chiuso. Adesso da `Call::Time`.
#![no_std]
#![no_main]
extern crate alloc;

#[path = "../../heap.rs"]
mod heap;
#[path = "../../kit.rs"]
mod kit;
use alloc::vec::Vec;
use haiku_orologio::{days, Orologio};
use kit::*;

const FILE: &[u8] = b"orologio";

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

/// Adesso: ms del sistema, giorni dal 2000 e secondi del giorno; niente senza data.
fn now(r: &mut [u8; 16]) -> Option<(u32, i32, u32)> {
    call(&TIME, r);
    (r[10] >= 1).then(|| (u32_at(r, 1), days(2000 + r[9] as i32, r[10] as u32, r[11] as u32), u32_at(r, 5) % 86_400))
}

#[no_mangle]
#[link_section = ".text._start"]
extern "C" fn _start() -> ! {
    // SAFETY: un solo thread; `OUT` è all'inizio della pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    call(&WANT, &mut out.reply);
    let mut c = Orologio::new();
    match core::str::from_utf8(&load(out)) {
        Ok(s) if !s.is_empty() => c.load(s),
        _ => c.sample(),
    }
    let (mut v, mut redraw) = (Vec::new(), true);
    loop {
        if let Some((ms, d, s)) = now(&mut out.reply) {
            redraw |= c.set_now(ms, d, s);
        }
        if core::mem::take(&mut c.dirty) {
            save(out, &c.save());
        }
        if core::mem::take(&mut redraw) {
            c.paint(&mut v);
            send(out, &v, false);
            c.declare(&mut v);
            send(out, &v, true);
        }
        match next_key(&mut out.reply) {
            Some(k) if k & 0xF000_0000 != K_FILE => {
                if c.key(k) == Some(true) {
                    save(out, &c.save());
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
