//! Contatti isolati (ring 3 / EL0) col cuore `haiku-contatti` (come GNOME Contatti), lo stesso
//! della scrivania (`desk/src/apps/contacts.rs`), sopra la rubrica del telefono (`haiku-phonecore`):
//! disegno a comandi, ☰ e verbi dichiarati, rubrica in `rubrica.vcf` e ordine in `ordine` nella
//! cartella dell'app (`Call::File`); un `.vcf` dato dall'utente (Apri con, `K_OPEN`) si importa,
//! «Esporta» crea Contatti.vcf in Documenti. Oggi da `Call::Time` (anni e compleanni).
#![no_std]
#![no_main]
extern crate alloc;

#[path = "../../heap.rs"]
mod heap;
#[path = "../../kit.rs"]
mod kit;
use alloc::vec::Vec;
use haiku_contatti::Rubrica;
use kit::*;

const FILE: &[u8] = b"rubrica.vcf";
const ORDER: &[u8] = b"ordine";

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

/// Tutto un file a pezzi da 4 KB: `h` 0 = `name` nella cartella dell'app, altrimenti quello
/// dato dall'utente.
fn load(out: &mut Out, h: u8, name: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    loop {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req(1, h, name, v.len() as u32, &[], &mut out.reply);
        let Some(n) = d.file_wait(&mut out.reply) else { return v };
        v.extend_from_slice(&out.cmds[..n]);
        if n < 4096 {
            return v;
        }
    }
}

/// Riscrive tutto (ogni scrittura taglia il file dove comincia); falso se il disco non risponde.
fn save(out: &mut Out, h: u8, name: &[u8], s: &str) -> bool {
    let mut off = 0;
    for part in s.as_bytes().chunks(4000).chain(s.is_empty().then_some(&b""[..])) {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req(2, h, name, off, part, &mut out.reply);
        if d.file_wait(&mut out.reply).is_none() {
            return false;
        }
        off += part.len() as u32;
    }
    true
}

/// Contatti.vcf nuovo in Documenti (col nome libero più vicino), poi la rubrica dentro.
fn export(out: &mut Out, s: &str) -> bool {
    let mut d = Cmds { b: &mut out.cmds, n: 0 };
    d.req(5, 0, b"Contatti.vcf", 0, &[], &mut out.reply);
    match d.file_wait(&mut out.reply) {
        Some(1..) => {
            let h = out.cmds[0];
            save(out, h, b"", s)
        }
        _ => false,
    }
}

#[no_mangle]
#[link_section = ".text._start"]
extern "C" fn _start() -> ! {
    // SAFETY: un solo thread; `OUT` è all'inizio della pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    call(&WANT, &mut out.reply);
    let mut c = Rubrica::new();
    if let Ok(s) = core::str::from_utf8(&load(out, 0, FILE)) {
        c.load(s);
    }
    c.surname = load(out, 0, ORDER) == b"cognome";
    c.refresh();
    call(&TIME, &mut out.reply);
    let r = &out.reply;
    if r[10] >= 1 {
        c.today = (2000 + r[9] as i32, r[10] as u32, r[11] as u32);
    }
    let (mut v, mut redraw) = (Vec::new(), true);
    loop {
        if redraw {
            c.paint(&mut v);
            send(out, &v, false);
            c.declare(&mut v);
            send(out, &v, true);
        }
        let Some(k) = next_key(&mut out.reply) else {
            call(&IDLE, &mut out.reply);
            redraw = false;
            continue;
        };
        if k & 0xFF00_0000 == K_OPEN {
            if let Ok(s) = core::str::from_utf8(&load(out, k as u8, b"")) {
                c.import(s);
                save(out, 0, FILE, &c.save());
            }
        } else if k & 0xF000_0000 != K_FILE {
            let order = c.surname;
            if c.key(k) == Some(true) {
                save(out, 0, FILE, &c.save());
            }
            if c.surname != order {
                save(out, 0, ORDER, if c.surname { "cognome" } else { "nome" });
            }
            if let Some(s) = c.export.take() {
                if !export(out, &s) {
                    c.note = "Esportazione non riuscita: Documenti non risponde".into();
                }
            }
        }
        redraw = true;
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
