//! Monitor attività isolato (ring 3 / EL0) col cuore `haiku-monitor`, lo stesso della scrivania
//! (`desk/src/apps/monitor.rs`): disegno a comandi, ☰ dichiarato. Le misure le chiede al sistema una volta al secondo
//! (`Call::File` op 50, a pezzi); chiudere, fermare e portare davanti una finestra li fa la scrivania (op 51), che scrive
//! anche il rapporto nei Documenti (op 52). Il sistema risponde solo a questa app.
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
use haiku_monitor::{Fai, Monitor};
use kit::*;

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

/// Una richiesta alla scrivania e la sua risposta; `None` = no.
fn chiedi(out: &mut Out, op: u8, h: u16, nome: &[u8], off: u32, dati: &[u8]) -> Option<usize> {
    let mut d = Cmds { b: &mut out.cmds, n: 0 };
    d.req16(op, h, nome, off, dati, &mut out.reply);
    d.file_wait(&mut out.reply)
}

/// L'ultima lettura, a pezzi da 4 KB; vuota finché la prima non è pronta, `None` se qui non si misura.
fn misure(out: &mut Out, v: &mut Vec<u8>) -> Option<()> {
    v.clear();
    loop {
        let n = chiedi(out, 50, 0, b"", v.len() as u32, b"")?;
        v.extend_from_slice(&out.cmds[..n]);
        if n < 4096 {
            return Some(());
        }
    }
}

fn fai(out: &mut Out, f: Fai) {
    match f {
        Fai::Chiudi(w) => _ = chiedi(out, 51, 0, b"", w, b""),
        Fai::Ferma(w) => _ = chiedi(out, 51, 1, b"", w, b""),
        Fai::Mostra(w) => _ = chiedi(out, 51, 2, b"", w, b""),
        Fai::Salva(nome, testo) => {
            for p in testo.as_bytes().chunks(4000) {
                if chiedi(out, 52, 0, nome.as_bytes(), testo.len() as u32, p).is_none() {
                    return;
                }
            }
        }
    }
}

extern "C" fn vai() -> ! {
    // SAFETY: un solo thread; `OUT` è all'inizio della pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    call(&WANT, &mut out.reply);
    let mut c = Monitor::new();
    let (mut v, mut t, mut redraw, mut letta) = (Vec::new(), Vec::new(), true, None::<u32>);
    loop {
        call(&TIME, &mut out.reply);
        let ms = u32_at(&out.reply, 1);
        // La prima lettura arriva subito dopo che la si è chiesta, poi una al secondo.
        if letta.is_none_or(|l| ms.wrapping_sub(l) >= if c.foto.ora == 0 { 100 } else { c.ogni() }) {
            letta = Some(ms);
            let muto = misure(out, &mut t).is_none();
            redraw |= muto != core::mem::replace(&mut c.muto, muto);
            redraw |= core::str::from_utf8(&t).is_ok_and(|t| c.leggi(t));
        }
        if core::mem::take(&mut redraw) {
            c.paint(&mut v);
            send(out, &v, false);
            c.declare(&mut v);
            send(out, &v, true);
        }
        match next_key(&mut out.reply) {
            Some(k) if k & 0xF000_0000 != K_FILE => {
                c.key(k);
                for f in core::mem::take(&mut c.fai) {
                    fai(out, f);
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
