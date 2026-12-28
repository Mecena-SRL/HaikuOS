//! Calendario isolato (ring 3 / EL0) col cuore `haiku-calendario` (come Merkuro), lo stesso
//! della scrivania (`desk/src/apps/calendar.rs`): disegno a comandi, ☰ e verbi dichiarati,
//! eventi in `calendario.ics` nella cartella dell'app (`Call::File`); un `.ics` dato
//! dall'utente (Apri con, `K_OPEN`) si importa. Oggi e adesso da `Call::Time`.
#![no_std]
#![no_main]
extern crate alloc;

#[path = "../../heap.rs"]
mod heap;
#[path = "../../pila.rs"]
mod pila;
#[path = "../../kit.rs"]
mod kit;
#[path = "../../rete.rs"]
mod rete;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_calendario::{days, Cal, Filo, Rete};
use kit::*;

const FILE: &[u8] = b"calendario.ics";

#[repr(C)]
struct Out {
    cmds: [u8; 16384],
    reply: [u8; 16],
}
#[used]
#[link_section = ".note.haiku"]
static CAPS: [u32; 6] = [6, 4, 1, u32::from_le_bytes(*b"Haik"), u32::from_le_bytes(*b"u\0\0\0"), 0x1023];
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

/// Tutto un file a pezzi da 4 KB: `h` 0 il calendario dell'app, altrimenti quello dell'utente.
fn load(out: &mut Out, h: u8) -> Vec<u8> {
    let mut v = Vec::new();
    loop {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req(1, h, if h == 0 { FILE } else { b"" }, v.len() as u32, &[], &mut out.reply);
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

/// Il file esportato: nuovo in Documenti (op 5, col nome libero più vicino), poi il contenuto (op 2).
fn export(out: &mut Out, name: &str, s: &str) -> bool {
    let mut d = Cmds { b: &mut out.cmds, n: 0 };
    d.req(5, 0, name.as_bytes(), 0, &[], &mut out.reply);
    let Some(1..) = d.file_wait(&mut out.reply) else { return false };
    let h = out.cmds[0];
    let mut off = 0;
    for part in s.as_bytes().chunks(4000) {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req(2, h, b"", off, part, &mut out.reply);
        if d.file_wait(&mut out.reply).is_none() {
            return false;
        }
        off += part.len() as u32;
    }
    true
}

/// La rubrica di sistema (op 60, col permesso dei contatti) dà i compleanni; vero se sono cambiati.
fn birthdays(out: &mut Out, c: &mut Cal) -> bool {
    let mut v = Vec::new();
    loop {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req(60, 0, b"", v.len() as u32, &[], &mut out.reply);
        let Some(n) = d.file_wait(&mut out.reply) else { return false };
        v.extend_from_slice(&out.cmds[..n]);
        if n < 4096 {
            break;
        }
    }
    core::str::from_utf8(&v).is_ok_and(|s| c.birthdays(s))
}

/// La rete comune (`apps/rete.rs`) vista dal cuore.
struct Net<'a>(rete::Rete<'a>);

impl Filo for Net<'_> {
    fn apri(&mut self, k: usize, host: &str, porta: u16, cifrato: bool) -> bool {
        self.0.apri(k, host, porta, cifrato)
    }
    fn scrivi(&mut self, k: usize, d: &[u8]) -> bool {
        self.0.scrivi(k, d)
    }
    fn leggi(&mut self, k: usize, b: &mut [u8]) -> Option<usize> {
        self.0.leggi(k, b)
    }
    fn chiudi(&mut self, k: usize) {
        self.0.chiudi(k)
    }
}

impl Rete for Net<'_> {
    fn conti(&mut self) -> String {
        self.0.conti()
    }
    fn salva_conto(&mut self, indirizzo: &str, dati: &str) {
        self.0.salva_conto(indirizzo, dati);
    }
}

/// Oggi (giorni dal 2000) e minuto del giorno; niente senza data.
fn now(r: &mut [u8; 16]) -> Option<(i32, u16)> {
    call(&TIME, r);
    (r[10] >= 1).then(|| (days(2000 + r[9] as i32, r[10] as u32, r[11] as u32), (u32_at(r, 5) / 60 % 1440) as u16))
}

extern "C" fn vai() -> ! {
    // SAFETY: un solo thread; `OUT` è all'inizio della pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    call(&WANT, &mut out.reply);
    let mut c = Cal::new();
    match core::str::from_utf8(&load(out, 0)) {
        Ok(s) if !s.is_empty() => c.load(s),
        _ => {}
    }
    birthdays(out, &mut c);
    let (mut v, mut redraw, mut at) = (Vec::new(), true, now(&mut out.reply));
    loop {
        if redraw {
            if let Some((d, m)) = at {
                c.set_now(d, m);
            }
            c.paint(&mut v);
            send(out, &v, false);
            c.declare(&mut v);
            send(out, &v, true);
        }
        let Some(k) = next_key(&mut out.reply) else {
            // La sincronizzazione va avanti fra un tasto e l'altro.
            call(&TIME, &mut out.reply);
            let ms = u32_at(&out.reply, 1);
            let sync = c.tick(&mut Net(rete::Rete(&mut out.cmds, &mut out.reply)), ms);
            if c.take_dirty() {
                save(out, &c.save());
            }
            // Senza tasti si ridisegna solo quando cambia il minuto (la riga di adesso); la rubrica
            // si rilegge allora (e finché il permesso non c'è).
            let t = now(&mut out.reply);
            redraw = sync || t.is_some() && t != at && { birthdays(out, &mut c); true };
            at = t.or(at);
            if !redraw {
                call(&IDLE, &mut out.reply);
            }
            continue;
        };
        if k & 0xFF00_0000 == K_OPEN {
            if let Ok(s) = core::str::from_utf8(&load(out, k as u8)) {
                c.import(s);
                save(out, &c.save());
            }
        } else if k & 0xF000_0000 != K_FILE && c.key(k) == Some(true) {
            save(out, &c.save());
        }
        if let Some((name, s)) = c.export.take() {
            c.note = if export(out, &name, &s) { "Salvato in Documenti".into() } else { "Non sono riuscito a salvarlo in Documenti".into() };
        }
        redraw = true;
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
