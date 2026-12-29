//! Posta isolata (ring 3 / EL0) col cuore `haiku-posta` (come KMail), lo stesso della scrivania
//! (`desk/src/apps/mail.rs`): disegno a comandi, ☰ e verbi dichiarati, cartelle salvate nella
//! cartella dell'app (`Call::File`), ora da `Call::Time`. Rete (permesso `NET`): `File` op 30-34, account nel
//! cassetto cifrato op 40-41.
#![no_std]
#![no_main]
extern crate alloc;

#[path = "../../heap.rs"]
mod heap;
#[path = "../../pila.rs"]
mod pila;
#[path = "../../kit.rs"]
mod kit;
use alloc::string::String;
use alloc::vec::Vec;
use haiku_posta::{stamp, Posta, Rete};
use kit::*;

const FILE: &[u8] = b"posta";
/// Gli allegati dei messaggi non ancora partiti.
const USCITE: &[u8] = b"posta-uscite";

#[repr(C)]
struct Out {
    cmds: [u8; 16384],
    reply: [u8; 16],
}
#[used]
#[link_section = ".note.haiku"]
static CAPS: [u32; 6] = [6, 4, 1, u32::from_le_bytes(*b"Haik"), u32::from_le_bytes(*b"u\0\0\0"), 0x23];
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
fn load(out: &mut Out, nome: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    loop {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.file(false, nome, v.len() as u32, &[], &mut out.reply);
        let Some(n) = d.file_wait(&mut out.reply) else { return v };
        v.extend_from_slice(&out.cmds[..n]);
        if n < 4096 {
            return v;
        }
    }
}

/// Riscrive tutto: ogni scrittura taglia il file dove comincia.
fn save(out: &mut Out, nome: &[u8], s: &str) {
    let mut off = 0;
    for part in s.as_bytes().chunks(4000).chain(s.is_empty().then_some(&b""[..])) {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.file(true, nome, off, part, &mut out.reply);
        if d.file_wait(&mut out.reply).is_none() {
            return;
        }
        off += part.len() as u32;
    }
}

/// Il file `h` scelto dall'utente: nome (n u8 + UTF-8) e byte, a pezzi.
fn allega(out: &mut Out, p: &mut Posta, h: u16) {
    let mut v = Vec::new();
    loop {
        let Some(n) = Filo(out).chiedi(44, h as usize, &[], v.len() as u32, &[]) else { return };
        v.extend_from_slice(&out.cmds[..n]);
        if n < 4096 || v.len() > 9 << 20 {
            break;
        }
    }
    let Some(nome) = v.first().and_then(|&n| v.get(1..1 + n as usize)).and_then(|b| core::str::from_utf8(b).ok()) else { return };
    p.allega(nome, v[1 + nome.len()..].to_vec());
}

/// Il file della posta di un account non a vista.
fn file_di(indirizzo: &str) -> Vec<u8> {
    let pulito = |c: u8| if c.is_ascii_alphanumeric() || b"@.-_+".contains(&c) { c } else { b'_' };
    b"posta-".iter().copied().chain(indirizzo.bytes().take(48).map(pulito)).collect()
}

/// La rete dell'app vista dal cuore: una richiesta `File` per volta, i byte passano dalla memoria dell'app.
struct Filo<'a>(&'a mut Out);

impl Filo<'_> {
    fn chiedi(&mut self, op: u8, k: usize, nome: &[u8], off: u32, dati: &[u8]) -> Option<usize> {
        let mut d = Cmds { b: &mut self.0.cmds, n: 0 };
        d.req16(op, k as u16, nome, off, dati, &mut self.0.reply);
        d.file_wait(&mut self.0.reply)
    }
    /// Op 31 e 32: dove stanno i byte e quanti.
    fn passa(&mut self, op: u8, k: usize, va: u64, n: usize) -> Option<usize> {
        let mut a = [0u8; 12];
        a[..8].copy_from_slice(&va.to_le_bytes());
        a[8..].copy_from_slice(&(n as u32).to_le_bytes());
        self.chiedi(op, k, &[], 0, &a)
    }
}

impl Rete for Filo<'_> {
    fn apri(&mut self, k: usize, host: &str, porta: u16, cifrato: bool) -> bool {
        self.chiedi(30, k, host.as_bytes(), porta as u32 | (cifrato as u32) << 16, &[]).is_some()
    }
    fn cifra(&mut self, k: usize) -> bool {
        self.chiedi(33, k, &[], 0, &[]).is_some()
    }
    fn scrivi(&mut self, k: usize, d: &[u8]) -> bool {
        self.passa(31, k, d.as_ptr() as u64, d.len()).is_some()
    }
    fn leggi(&mut self, k: usize, b: &mut [u8]) -> Option<usize> {
        self.passa(32, k, b.as_mut_ptr() as u64, b.len())?;
        // La risposta sono i byte arrivati (u32). `black_box`: il kernel ha scritto in `b`.
        core::hint::black_box(b);
        Some(u32::from_le_bytes([self.0.cmds[0], self.0.cmds[1], self.0.cmds[2], self.0.cmds[3]]) as usize)
    }
    fn chiudi(&mut self, k: usize) {
        self.chiedi(34, k, &[], 0, &[]);
    }
    fn conti(&mut self) -> String {
        // A pezzi: coi gettoni di rinnovo gli account sono lunghi.
        let mut v = Vec::new();
        while let Some(n) = self.chiedi(41, 0, &[], v.len() as u32, &[]) {
            v.extend_from_slice(&self.0.cmds[..n]);
            if n < 4096 || v.len() > 64 << 10 {
                break;
            }
        }
        core::str::from_utf8(&v).unwrap_or("").into()
    }
    fn salva_file(&mut self, nome: &str, dati: &[u8]) -> bool {
        // Nomi lunghi: si tiene la coda, con l'estensione.
        let nome: String = nome.chars().map(|c| if c == '/' { '_' } else { c }).collect();
        let da = nome.char_indices().rev().take_while(|(i, _)| nome.len() - i <= 120).last().map_or(0, |(i, _)| i);
        let nome = nome[da..].trim_start_matches('.');
        !dati.is_empty() && dati.chunks(8192).all(|p| self.chiedi(42, 0, nome.as_bytes(), dati.len() as u32, p).is_some())
    }
    fn salva_conto(&mut self, indirizzo: &str, dati: &str) {
        self.chiedi(40, 0, indirizzo.as_bytes(), 0, dati.as_bytes());
    }
}

/// Millisecondi dall'avvio e secondi di qui dal 2000.
fn orologio(r: &mut [u8; 16]) -> (u32, u32) {
    call(&TIME, r);
    let (y, m, d) = (2000 + r[9] as u32, r[10] as u32, r[11] as u32);
    // Giorni dal 1° gennaio 2000 (calendario vero, come `haiku_orologio::days`).
    let (y2, m2) = if m < 3 { (y - 1, m + 12) } else { (y, m) };
    let giorni = 365 * y2 + y2 / 4 - y2 / 100 + y2 / 400 + (153 * (m2 - 3) + 2) / 5 + d - 730_426;
    (u32_at(r, 1), giorni * 86_400 + u32_at(r, 5))
}

/// Adesso dal kernel: data [anno-2000, mese, giorno] e secondi del giorno.
fn now(r: &mut [u8; 16]) -> u32 {
    call(&TIME, r);
    let s = u32_at(r, 5);
    stamp(2000 + r[9] as u32, r[10] as u32, r[11] as u32, s / 3600 % 24, s / 60 % 60)
}

extern "C" fn vai() -> ! {
    // SAFETY: un solo thread; `OUT` è all'inizio della pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    call(&WANT, &mut out.reply);
    let mut p = Posta::new();
    if let Ok(s) = core::str::from_utf8(&load(out, FILE)) {
        p.load(s);
    }
    let (mut v, mut redraw, mut ultimo_giro) = (Vec::new(), true, 0u32);
    p.carica_uscite(core::str::from_utf8(&load(out, USCITE)).unwrap_or(""));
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
            if k & 0xFF00_0000 == K_OPEN {
                allega(out, &mut p, k as u16);
            } else if k & 0xF000_0000 != K_FILE && p.key(k) == Some(true) {
                save(out, FILE, &p.save());
            }
            redraw = true;
        }
        if core::mem::take(&mut p.scegli_file) {
            // Il file lo sceglie l'utente in un menu del sistema; arriva poi col tasto `K_OPEN`.
            Filo(out).chiedi(43, 0, &[], 0, &[]);
        }
        if let Some((c, firma)) = p.cambio.take() {
            // Ogni account ha il suo file; `FILE` è quello dell'account a vista.
            if let Some(prima) = &p.conto {
                save(out, &file_di(&prima.indirizzo), &p.save());
            }
            let salvato = load(out, &file_di(&c.indirizzo));
            p.cambia(c, firma, core::str::from_utf8(&salvato).unwrap_or(""));
            save(out, FILE, &p.save());
            redraw = true;
        }
        if core::mem::take(&mut p.uscite_nuove) {
            save(out, USCITE, &p.salva_uscite());
        }
        // La rete cinque volte al secondo.
        let (ms, secondi) = orologio(&mut out.reply);
        if ms.wrapping_sub(ultimo_giro) >= 200 {
            (ultimo_giro, p.secondi) = (ms, secondi);
            if p.giro(&mut Filo(out), ms) {
                redraw = true;
                save(out, FILE, &p.save());
                p.pulito();
            }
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
