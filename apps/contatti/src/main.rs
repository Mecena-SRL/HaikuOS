//! Contatti isolati (ring 3 / EL0) col cuore `haiku-contatti` (come GNOME Contatti), lo stesso
//! della scrivania (`desk/src/apps/contacts.rs`), sopra la rubrica del telefono (`haiku-phonecore`):
//! disegno a comandi, ☰ e verbi dichiarati, rubrica di sistema (`File` op 60-61) e ordine in `ordine`
//! nella cartella dell'app; un `.vcf` dato dall'utente (Apri con, `K_OPEN`) si importa,
//! «Esporta» crea Contatti.vcf in Documenti. Oggi da `Call::Time` (anni e compleanni).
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

/// La rubrica di sistema (op 60), la legge anche Telefono; `None` se il sistema non risponde.
fn rubrica(out: &mut Out) -> Option<Vec<u8>> {
    let mut v = Vec::new();
    loop {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req(60, 0, b"", v.len() as u32, &[], &mut out.reply);
        let n = d.file_wait(&mut out.reply)?;
        v.extend_from_slice(&out.cmds[..n]);
        if n < 4096 {
            return Some(v);
        }
    }
}

/// La riscrive (op 61): a pezzi, e il pezzo vuoto chiude.
fn keep(out: &mut Out, s: &str) -> bool {
    let mut off = 0;
    for part in s.as_bytes().chunks(4000).chain(Some(&b""[..])) {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req(61, 0, b"", off, part, &mut out.reply);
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

/// La rete dell'app vista dalla sincronizzazione (`File` op 30-34, come Posta).
struct Rete<'a>(&'a mut Out);

impl Rete<'_> {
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

impl haiku_contatti::Filo for Rete<'_> {
    fn apri(&mut self, k: usize, host: &str, porta: u16, cifrato: bool) -> bool {
        self.chiedi(30, k, host.as_bytes(), porta as u32 | (cifrato as u32) << 16, &[]).is_some()
    }
    fn scrivi(&mut self, k: usize, d: &[u8]) -> bool {
        self.passa(31, k, d.as_ptr() as u64, d.len()).is_some()
    }
    fn leggi(&mut self, k: usize, b: &mut [u8]) -> Option<usize> {
        self.passa(32, k, b.as_mut_ptr() as u64, b.len())?;
        core::hint::black_box(b);
        Some(u32::from_le_bytes([self.0.cmds[0], self.0.cmds[1], self.0.cmds[2], self.0.cmds[3]]) as usize)
    }
    fn chiudi(&mut self, k: usize) {
        self.chiedi(34, k, &[], 0, &[]);
    }
}

/// Foto e nomi cambiati al sistema (op 62): è lui che le disegna nei ritratti.
fn ritratti(out: &mut Out, c: &mut Rubrica) {
    let mut op = |nome: &str, off: u32, pezzo: &[u8]| {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req(62, 0, nome.as_bytes(), off, pezzo, &mut out.reply);
        d.file_wait(&mut out.reply).is_some()
    };
    for (nome, dati) in core::mem::take(&mut c.foto) {
        for p in dati.chunks(3800).chain(dati.is_empty().then_some(&b""[..])) {
            if !op(&nome, dati.len() as u32, p) {
                break;
            }
        }
    }
    for (da, a) in core::mem::take(&mut c.rinomine) {
        op(&a, u32::MAX, da.as_bytes());
    }
}

extern "C" fn vai() -> ! {
    // SAFETY: un solo thread; `OUT` è all'inizio della pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    call(&WANT, &mut out.reply);
    let mut c = Rubrica::new();
    // Fino a ieri la rubrica stava nella cartella dell'app: se quella di sistema è vuota, ci passa.
    let mut s = rubrica(out).unwrap_or_default();
    if s.is_empty() {
        s = load(out, 0, FILE);
        if !s.is_empty() && keep(out, core::str::from_utf8(&s).unwrap_or("")) {
            save(out, 0, FILE, "");
        }
    }
    if let Ok(s) = core::str::from_utf8(&s) {
        c.load(s);
    }
    c.surname = load(out, 0, ORDER) == b"cognome";
    c.refresh();
    call(&TIME, &mut out.reply);
    let r = &out.reply;
    if r[10] >= 1 {
        c.today = (2000 + r[9] as i32, r[10] as u32, r[11] as u32);
    }
    // Gli account di Posta (op 41), se la rete è concessa.
    let mut d = Cmds { b: &mut out.cmds, n: 0 };
    d.req(41, 0, b"", 0, &[], &mut out.reply);
    if let Some(n) = d.file_wait(&mut out.reply) {
        c.conti = core::str::from_utf8(&out.cmds[..n]).unwrap_or("").into();
    }
    let (mut v, mut redraw, mut giro) = (Vec::new(), true, 0u32);
    loop {
        // La rete cinque volte al secondo.
        if c.sync.attivo() {
            call(&TIME, &mut out.reply);
            let ms = u32_at(&out.reply, 1);
            let adesso = u32_at(&out.reply, 5) as u64 ^ (ms as u64) << 32;
            if ms.wrapping_sub(giro) >= 200 {
                giro = ms;
                let prima = c.save();
                if c.giro(&mut Rete(out), ms, adesso) {
                    redraw = true;
                }
                if c.save() != prima && !keep(out, &c.save()) {
                    c.note = "Non salvato: la rubrica non risponde".into();
                }
            }
        }
        ritratti(out, &mut c);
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
            // Dal primo pezzo si vede cos'è: una foto può essere più grande della memoria dell'app.
            let mut d = Cmds { b: &mut out.cmds, n: 0 };
            d.req(1, k as u8, b"", 0, &[], &mut out.reply);
            let n = d.file_wait(&mut out.reply).unwrap_or(0);
            let biglietti = out.cmds[..n].windows(11).any(|w| w == b"BEGIN:VCARD");
            let file = if biglietti { load(out, k as u8, b"") } else { Vec::new() };
            match core::str::from_utf8(&file) {
                Ok(s) if biglietti => {
                    c.import(s);
                    keep(out, &c.save());
                }
                // Un'immagine: è la foto della persona aperta.
                _ => {
                    if let Some(n) = c.cur().map(|p| p.name.clone()) {
                        let mut d = Cmds { b: &mut out.cmds, n: 0 };
                        d.req(62, k as u8, n.as_bytes(), 0, &[], &mut out.reply);
                        c.note = if d.file_wait(&mut out.reply).is_some() { "Foto messa" } else { "Questo file non è un'immagine" }.into();
                    }
                }
            }
        } else if k & 0xF000_0000 != K_FILE {
            let order = c.surname;
            if c.key(k) == Some(true) && !keep(out, &c.save()) {
                c.note = "Non salvato: la rubrica non risponde".into();
            }
            if c.surname != order {
                save(out, 0, ORDER, if c.surname { "cognome" } else { "nome" });
            }
            if let Some((chi, dati)) = c.salva_conto.take() {
                let mut d = Cmds { b: &mut out.cmds, n: 0 };
                d.req(40, 0, chi.as_bytes(), 0, dati.as_bytes(), &mut out.reply);
                if d.file_wait(&mut out.reply).is_none() {
                    c.note = "La password non si è potuta salvare".into();
                }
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
