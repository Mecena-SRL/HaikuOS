//! Testo isolato (ring 3 / EL0): lo stesso cuore della scrivania (`apps/testocore`, come Kate).
//! Vede solo il file che l'utente gli dà (Apri con, `K_OPEN`) o quello nuovo che crea in
//! Documenti al primo salvataggio; salva da solo poco dopo l'ultima modifica.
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
use haiku_testo::forma::{leggi, MAX_FILE};
use haiku_testo::{parole, Testo};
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
/// Il filtro del correttore (1 MB del file del Dizionario), letto a pezzi quando non c'è altro da fare.
static mut PAROLE: [u8; parole::BYTE] = [0; parole::BYTE];

/// File dato dall'utente (0 = ancora nessuno), modifiche da salvare e ora dell'ultima.
struct Doc {
    h: u8,
    dirty: bool,
    at: u32,
    /// Com'era l'ultima volta sul disco, da quando il foglio è diviso: serve a unire quel che scrive l'altra metà.
    base: Option<String>,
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

/// Un altro pezzo del filtro; `preso` va a `usize::MAX` se non c'è. Vero quando è tutto qui.
fn parole_avanti(out: &mut Out, posto: &mut u32, preso: &mut usize) -> bool {
    if *preso >= parole::BYTE {
        return false;
    }
    // La testata dice dove sta (byte 24) e quanto è lungo.
    let at = if *posto == 0 { 24 } else { *posto + *preso as u32 };
    let mut d = Cmds { b: &mut out.cmds, n: 0 };
    d.req(53, 0, &[], at, &[], &mut out.reply);
    let Some(n) = d.file_wait(&mut out.reply).filter(|&n| n >= 8) else {
        *preso = usize::MAX;
        return false;
    };
    if *posto == 0 {
        let u = |i: usize| u32::from_le_bytes([out.cmds[i], out.cmds[i + 1], out.cmds[i + 2], out.cmds[i + 3]]);
        *posto = u(0);
        if u(4) as usize != parole::BYTE {
            *preso = usize::MAX;
        }
        return false;
    }
    let n = n.min(parole::BYTE - *preso);
    // SAFETY: un solo thread; il buffer è consegnato al cuore solo quando è pieno, e non cambia più.
    unsafe {
        let f = &mut *core::ptr::addr_of_mut!(PAROLE);
        f[*preso..*preso + n].copy_from_slice(&out.cmds[..n]);
        *preso += n;
        if *preso < parole::BYTE {
            return false;
        }
        parole::usa(&*core::ptr::addr_of!(PAROLE));
    }
    true
}

/// Gli appunti del sistema, se la persona ha appena incollato.
fn appunti(out: &mut Out) -> Option<String> {
    let mut v = Vec::new();
    loop {
        let b = ask(out, 24, 0, v.len() as u32)?;
        v.extend_from_slice(b);
        if b.len() < 4096 || v.len() > MAX_FILE {
            return Some(String::from_utf8_lossy(&v).into_owned());
        }
    }
}

/// Quel che si è copiato va negli appunti del sistema, a pezzi.
fn copia(out: &mut Out, mut s: &str) {
    for i in 0.. {
        if s.is_empty() {
            return;
        }
        let mut n = s.len().min(4000);
        while !s.is_char_boundary(n) {
            n -= 1;
        }
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req(23, 0, b"", i, s[..n].as_bytes(), &mut out.reply);
        if d.file_wait(&mut out.reply).is_none() {
            return;
        }
        s = &s[n..];
    }
}

/// Legge tutto il file `h` dato dall'utente (non oltre quel che Testo apre).
fn load(out: &mut Out, h: u8) -> Option<Vec<u8>> {
    let mut v = Vec::new();
    loop {
        let b = ask(out, 1, h, v.len() as u32)?;
        v.extend_from_slice(b);
        if b.len() < 4096 || v.len() > MAX_FILE {
            return Some(v);
        }
    }
}

/// Salva: al primo salvataggio senza file ne crea uno nuovo in Documenti.
fn save(out: &mut Out, t: &mut Testo, doc: &mut Doc) {
    if t.muto {
        return;
    }
    if doc.h == 0 {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req(5, 0, "Senza titolo.txt".as_bytes(), 0, &[], &mut out.reply);
        match d.file_wait(&mut out.reply) {
            Some(1..) => doc.h = out.cmds[0],
            _ => return,
        }
    }
    let v = t.bytes();
    let mut off = 0;
    for part in v.chunks(4000).chain(v.is_empty().then_some(&b""[..])) {
        let mut d = Cmds { b: &mut out.cmds, n: 0 };
        d.req(2, doc.h, b"", off, part, &mut out.reply);
        if d.file_wait(&mut out.reply).is_none() {
            return;
        }
        off += part.len() as u32;
    }
    doc.dirty = false;
    if doc.base.is_some() {
        doc.base = Some(t.text());
    }
}

fn now(reply: &mut [u8; 16]) -> u32 {
    call(&TIME, reply);
    u32_at(reply, 1)
}

extern "C" fn vai() -> ! {
    // SAFETY: un solo thread; `OUT` è all'inizio della pagina dati dell'app.
    let out = unsafe { &mut *core::ptr::addr_of_mut!(OUT) };
    call(&WANT, &mut out.reply);
    let (mut t, mut doc, mut v) = (Testo::new("", "Senza titolo.txt"), Doc { h: 0, dirty: false, at: 0, base: None }, Vec::new());
    (t.suggerisce, t.rivede, t.appunti_fuori) = (true, true, true);
    // Gli appunti già mandati al sistema.
    let mut mandati = String::new();
    let mut redraw = true;
    let (mut posto, mut preso) = (0, 0);
    loop {
        if redraw {
            t.paint(&mut v);
            send(out, &v, false);
            t.declare(&mut v);
            send(out, &v, true);
        }
        let Some(k) = next_key(&mut out.reply) else {
            if doc.dirty && now(&mut out.reply).wrapping_sub(doc.at) > 800 {
                save(out, &mut t, &mut doc);
            }
            redraw = parole_avanti(out, &mut posto, &mut preso);
            if preso >= parole::BYTE && !redraw {
                call(&IDLE, &mut out.reply);
            }
            continue;
        };
        let volte = t.esegui;
        if k == K_OPEN | doc.h as u32 && doc.base.is_some() {
            // L'altra metà del foglio diviso ha salvato lo stesso documento.
            if let Some(Ok((text, forma))) = load(out, doc.h).map(leggi) {
                t.forma = forma;
                let base = doc.base.take().filter(|_| doc.dirty).map(|b| Testo::new(&b, ""));
                t.riprendi(&Testo::new(&text, ""), base.as_ref());
                doc.base = Some(text);
            }
        } else if k & 0xFF00_0000 == K_OPEN {
            // Il file scelto dall'utente (anche mentre ne ha già uno: prima salva quello); il
            // nome dice la lingua del codice.
            if doc.dirty {
                save(out, &mut t, &mut doc);
            }
            doc.h = k as u8;
            let bytes = load(out, doc.h);
            let name = ask(out, 3, doc.h, 0).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
            let m = t.m;
            let (suggerisce, rivede, dorme) = (t.suggerisce, t.rivede, t.dorme);
            // Se la lettura non riesce non si scrive sopra quel che c'è.
            t = match bytes {
                Some(b) => Testo::apri(b, &name),
                None => Testo::chiuso("Non riesco a leggere questo file."),
            };
            let text = t.text();
            doc.base = doc.base.map(|_| text.clone());
            t.segna(text);
            (t.suggerisce, t.rivede, t.dorme, t.esegui) = (suggerisce, rivede, dorme, volte);
            t.appunti_fuori = true;
            mandati.clear();
            t.resize(m);
        } else if k & 0xF000_0000 != K_FILE {
            if k == haiku_testo::K_CTRL | 'v' as u32 || k == haiku_testo::K_MENU | 5 {
                if let Some(s) = appunti(out) {
                    t.clip_in(&s);
                    mandati = s;
                }
            }
            let cambiato = t.key(k) == Some(true);
            if cambiato {
                (doc.dirty, doc.at) = (true, now(&mut out.reply));
            }
            // Copia e Taglia: dal cuore agli appunti del sistema.
            if t.clip != mandati {
                mandati.clone_from(&t.clip);
                copia(out, &mandati);
            }
            if !cambiato && k & !1 == haiku_testo::K_SYS | haiku_testo::SYS_DORME {
                if doc.dirty {
                    save(out, &mut t, &mut doc);
                }
                doc.base.get_or_insert_with(|| t.text());
            }
        } else if k & !1 == haiku_testo::K_SYS | haiku_testo::SYS_DORME {
            // Si va a scrivere altrove, o si chiude: si salva subito.
            if doc.dirty {
                save(out, &mut t, &mut doc);
            }
            doc.base.get_or_insert_with(|| t.text());
        }
        if t.esegui != volte && doc.dirty {
            // Il sistema esegue quel che trova nel file.
            save(out, &mut t, &mut doc);
        }
        redraw = true;
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}
