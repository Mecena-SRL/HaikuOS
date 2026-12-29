//! Telefono isolato (ring 3 / EL0) col cuore `haiku-telefono` (docs/telefono.md §7), lo stesso
//! della scrivania (`desk/src/apps/phone.rs`): chiamate, filtro con l'assistente, registrazione,
//! Protezione. Disegno a comandi coi segni del telefono, ☰, verbi e promemoria dichiarati;
//! cronologia, spam, bloccati e scelte nel file `telefono` della cartella dell'app (`Call::File`).
//! L'ora da `Call::Time` a ogni giro. La linea è un account SIP (`linea.rs`, password nel cassetto cifrato);
//! senza, le chiamate non partono (lo dice);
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
#[path = "../../rete.rs"]
mod rete;
mod cifrata;
mod linea;
use alloc::vec::Vec;
use linea::Linea;
use rete::Rete;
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
static CAPS: [u32; 6] = [6, 4, 1, u32::from_le_bytes(*b"Haik"), u32::from_le_bytes(*b"u\0\0\0"), 0x03 | 1 << 2 | 1 << 5 | 1 << 7 | 1 << 11 | 1 << 12];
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

/// L'account salvato, se c'è.
fn conto(rete: &mut Rete) -> Option<[alloc::string::String; 3]> {
    let tutti = rete.conti();
    let mut f = tutti.split('\x1d');
    let (chi, password) = (f.next()?, f.next()?);
    let (utente, server) = chi.rsplit_once('@').filter(|_| !password.is_empty())?;
    Some([server.into(), utente.into(), password.into()])
}

/// Collega la linea con quel che c'è nella pagina Linea; dice com'è andata.
fn collega(t: &mut Telefono, out: &mut Out, seme: u64) -> Option<Linea> {
    let [server, utente, password] = t.conto.clone().map(|c| alloc::string::String::from(c.trim()));
    if server.is_empty() {
        return None;
    }
    let conto = haiku_sip::Conto { server, utente, password };
    match Linea::apri(&mut Rete(&mut out.cmds, &mut out.reply), conto, seme) {
        Ok(l) => Some(l),
        Err(e) => {
            t.stato_linea = e.into();
            None
        }
    }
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
    if let Some(c) = conto(&mut Rete(&mut out.cmds, &mut out.reply)) {
        t.conto = c;
        t.collega = true;
    }
    // La linea, e quando ritentare se al momento di collegarla la rete non c'era.
    let (mut linea, mut ritenta) = (None::<Linea>, u64::MAX);
    let (mut audio, mut cifrata) = (linea::Audio::default(), cifrata::Cifrata::default());
    loop {
        if let Some((m, s)) = now(&mut out.reply) {
            redraw |= t.tick(s, m);
        }
        // Chi si aggiunge in Contatti compare qui entro un minuto.
        if letta != t.now {
            letta = t.now;
            redraw |= t.contatti(core::str::from_utf8(&rubrica(out)).unwrap_or(""));
        }
        call(&TIME, &mut out.reply);
        let ms = linea::millisecondi(&out.reply);
        if core::mem::take(&mut t.collega) || ms >= ritenta {
            linea = collega(&mut t, out, ms ^ 0x9E37_79B9_7F4A_7C15);
            let [server, utente, password] = &t.conto;
            ritenta = if linea.is_none() && !server.is_empty() { ms + 15_000 } else { u64::MAX };
            // Salvato nel cassetto cifrato; scollegando resta senza server.
            let dati = if server.is_empty() { alloc::string::String::from("-@-\x1d\x1dsip\x1dsip") } else { alloc::format!("{}@{}\x1d{password}\x1dsip\x1dsip", utente.trim(), server.trim()) };
            Rete(&mut out.cmds, &mut out.reply).salva_conto("", &dati);
            redraw = true;
        }
        let dati = out.cmds.as_mut_ptr();
        // Prima le chiamate cifrate: quando ce n'è una, i tasti sono suoi e la linea sta a guardare.
        redraw |= cifrata.giro(&mut t, &mut Rete(&mut out.cmds, &mut out.reply), &mut audio, dati, ms);
        if let (Some(l), false) = (&mut linea, cifrata.attiva) {
            redraw |= l.giro(&mut t, &mut Rete(&mut out.cmds, &mut out.reply), &mut audio, dati, ms);
        }
        audio.squillo(t.squilla(), dati);
        t.ph.modem.acts.clear();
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
