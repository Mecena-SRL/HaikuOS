//! Testo isolato (ring 3 / EL0): lo stesso cuore della scrivania (`apps/testocore`, come Kate).
//! Vede solo il file che l'utente gli dà (Apri con, `K_OPEN`) o quello nuovo che crea in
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
use haiku_testo::Testo;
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

/// File dato dall'utente (0 = ancora nessuno), modifiche da salvare e ora dell'ultima.
struct Doc {
    h: u8,
    dirty: bool,
    at: u32,
}

/// Comandi di disegno (`Paint`) o dichiarazione (`Declare`) scritti dal cuore.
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

/// Richiesta `op` sul file `h` (1 leggi da `off`, 3 nome): i byte della risposta.
fn ask(out: &mut Out, op: u8, h: u8, off: u32) -> Option<&[u8]> {
    let mut d = Cmds { b: &mut out.cmds, n: 0 };
    d.req(op, h, b"", off, &[], &mut out.reply);
    let n = d.file_wait(&mut out.reply)?;
    Some(&out.cmds[..n])
}

/// Legge tutto il file `h` dato dall'utente.
fn load(out: &mut Out, h: u8) -> Option<String> {
    let mut v = Vec::new();
    loop {
        let b = ask(out, 1, h, v.len() as u32)?;
        v.extend_from_slice(b);
        if b.len() < 4096 {
            return String::from_utf8(v).ok();
        }
    }
}

/// Salva: al primo salvataggio senza file ne crea uno nuovo in Documenti.
fn save(out: &mut Out, t: &Testo, doc: &mut Doc) {
    if doc.h == 0 {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req(5, 0, "Senza titolo.txt".as_bytes(), 0, &[], &mut out.reply);
        match d.file_wait(&mut out.reply) {
            Some(1..) => doc.h = out.cmds[0],
            _ => return,
        }
    }
    let t = t.text();
    let mut off = 0;
    for part in t.as_bytes().chunks(4000).chain(t.is_empty().then_some(&b""[..])) {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req(2, doc.h, b"", off, part, &mut out.reply);
        if d.file_wait(&mut out.reply).is_none() {
            return;
        }
        off += part.len() as u32;
    }
    doc.dirty = false;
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
    let (mut t, mut doc, mut v) = (Testo::new("", "Senza titolo.txt"), Doc { h: 0, dirty: false, at: 0 }, Vec::new());
    (t.suggerisce, t.rivede) = (true, true);
    let mut redraw = true;
    loop {
        if redraw {
            t.paint(&mut v);
            send(out, &v, false);
            t.declare(&mut v);
            send(out, &v, true);
        }
        let Some(k) = next_key(&mut out.reply) else {
            if doc.dirty && now(&mut out.reply).wrapping_sub(doc.at) > 800 {
                save(out, &t, &mut doc);
            }
            call(&IDLE, &mut out.reply);
            redraw = false;
            continue;
        };
        if k & 0xFF00_0000 == K_OPEN {
            // Il file scelto dall'utente (anche mentre ne ha già uno: prima salva quello); il
            // nome dice la lingua del codice.
            if doc.dirty {
                save(out, &t, &mut doc);
            }
            doc.h = k as u8;
            let text = load(out, doc.h).unwrap_or_default();
            let name = ask(out, 3, doc.h, 0).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
            let m = t.m;
            let (suggerisce, rivede) = (t.suggerisce, t.rivede);
            t = Testo::new(&text, &name);
            (t.suggerisce, t.rivede) = (suggerisce, rivede);
            t.resize(m);
        } else if k & 0xF000_0000 != K_FILE && t.key(k) == Some(true) {
            (doc.dirty, doc.at) = (true, now(&mut out.reply));
        }
        redraw = true;
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
