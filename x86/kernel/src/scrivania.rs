//! La scrivania fuori dal kernel (docs/scrivania-fuori.md), in prova: `apps/scrivania` gira in ring 3
//! su pagine da 2 MB, disegna nel buffer di schermo mappato e chiede il resto con `int 0x80`.
use core::alloc::Layout;
use haiku_elfload::{parse64, PF_W};
use kintsugi::service::Mode;

use crate::{console, fb, paging, rtc, timer, user};

const MB2: usize = 2 << 20;
const STACK: usize = 4 << 20;
/// Scostamento del buffer di schermo nello spazio del processo (l'app ha lo stesso numero).
const FB_AT: usize = 512 << 20;

static mut SCHERMO: Option<&'static fb::Fb> = None;
/// Immagine del processo: base utente, indirizzo nel kernel, byte.
static mut MEM: (u64, usize, usize) = (0, 0, 0);

/// Carica e avvia il programma se QEMU lo passa (`-fw_cfg name=opt/prova/scrivania`). Se manca torna,
/// e parte la scrivania interna.
pub fn run(f: &'static fb::Fb, wheel: bool) {
    let Some((_, elf)) = crate::fwcfg::file("scrivania").into_iter().next() else { return };
    match load(f, &elf) {
        Some((cr3, entry, rsp)) => {
            let stride = f.w as u64;
            let arg = f.w as u64 | (f.h as u64) << 16 | stride << 32 | (wheel as u64) << 48;
            // SAFETY: un thread solo, prima di partire.
            unsafe { *core::ptr::addr_of_mut!(SCHERMO) = Some(f) };
            drop(elf);
            user::run_desk(cr3, entry, rsp, arg);
            console::puts("[ERRORE] scrivania fuori dal kernel fermata\n");
        }
        None => console::puts("[ERRORE] scrivania fuori dal kernel: non si carica\n"),
    }
}

fn load(f: &fb::Fb, elf: &[u8]) -> Option<(u64, u64, u64)> {
    let img = parse64(elf, 62).ok()?;
    if !img.pie {
        return None;
    }
    let (mut code, mut end) = (0usize, 0usize);
    for s in img.segments() {
        let s = s.ok()?;
        let e = usize::try_from(s.vaddr.checked_add(s.memsz)?).ok()?;
        if s.flags & PF_W == 0 {
            code = code.max(e);
        }
        end = end.max(e);
    }
    let code = code.next_multiple_of(MB2);
    let total = end.next_multiple_of(MB2) + STACK;
    // SAFETY: misura non nulla.
    let mem = unsafe { alloc::alloc::alloc_zeroed(Layout::from_size_align(total, MB2).ok()?) };
    if mem.is_null() || total > FB_AT {
        return None;
    }
    // SAFETY: `total` byte appena dati, solo nostri.
    let all = unsafe { core::slice::from_raw_parts_mut(mem, total) };
    let base = paging::USER_BASE;
    for s in img.segments() {
        let s = s.ok()?;
        let at = usize::try_from(s.vaddr).ok()?;
        // Il codice non si scrive: un segmento scrivibile sotto `code` è un file sbagliato.
        if s.flags & PF_W != 0 && s.memsz != 0 && at < code {
            return None;
        }
        all.get_mut(at..at.checked_add(s.file.len())?)?.copy_from_slice(s.file);
    }
    img.relocs(|at, add| {
        let at = usize::try_from(at).map_err(|_| haiku_elfload::Error::OutOfRange)?;
        let dst = all.get_mut(at..at + 8).ok_or(haiku_elfload::Error::OutOfRange)?;
        dst.copy_from_slice(&base.wrapping_add(add).to_le_bytes());
        Ok(())
    })
    .ok()?;
    let entry = img.entry;
    if entry >= code as u64 {
        return None;
    }
    let screen = f.w as usize * f.h as usize * 4;
    let cr3 = paging::big_space(&[(0, mem as u64, code, false), (code, mem as u64 + code as u64, total - code, true), (FB_AT, fb::BACK as u64, screen, true)]).ok()?;
    // SAFETY: come sopra.
    unsafe { *core::ptr::addr_of_mut!(MEM) = (base, mem as usize, total) };
    // Alla funzione d'ingresso lo stack arriva come dopo una `call`.
    Some((cr3, base + entry, base + total as u64 - 8))
}

/// Byte del processo in `[va, va+len)`, visti dal kernel.
fn bytes(va: u64, len: u64) -> Option<&'static [u8]> {
    // SAFETY: scritta prima della partenza.
    let (base, mem, total) = unsafe { *core::ptr::addr_of!(MEM) };
    let off = va.checked_sub(base)? as usize;
    let len = len as usize;
    (off.checked_add(len)? <= total).then(|| unsafe { core::slice::from_raw_parts((mem + off) as *const u8, len) })
}

/// I documenti salvati, uno dopo l'altro: lunghezza del nome, dei dati, nome, dati. Torna i byte che
/// servono; scrive in `[va, va+len)` solo se ci stanno tutti.
fn docs(va: u64, len: u64) -> u64 {
    let files = crate::kfs::carta_files();
    let need: usize = files.iter().map(|(n, d)| 8 + n.len() + d.len()).sum();
    if let Some(mut out) = bytes(va, len).filter(|_| need as u64 <= len).map(|o| o.as_ptr() as *mut u8) {
        for (n, d) in &files {
            for part in [&(n.len() as u32).to_le_bytes()[..], &(d.len() as u32).to_le_bytes(), n.as_bytes(), d] {
                // SAFETY: `need <= len` byte dentro la memoria del processo, fermo in questa chiamata.
                unsafe {
                    core::ptr::copy_nonoverlapping(part.as_ptr(), out, part.len());
                    out = out.add(part.len());
                }
            }
        }
    }
    need as u64
}

/// `open(modo, percorso)`: il primo byte è il modo (0 leggi, 1 nuovo, 2 sostituisci, 3 modifica).
fn apri(va: u64, len: u64) -> Option<u64> {
    let (&m, path) = bytes(va, len.min(512))?.split_first()?;
    let mode = [Mode::Read, Mode::New, Mode::Replace, Mode::Modify].into_iter().nth(m as usize)?;
    let path = core::str::from_utf8(path).ok()?;
    let h = crate::kfs::file_open(path, mode)?;
    if mode != Mode::Read {
        console::puts("[scrivania] scrivo ");
        console::puts(path);
        console::puts("\n");
    }
    Some(h as u64)
}

/// `read` (`scrivi` falso) e `write`: `args` punta a `[da, indirizzo, lunghezza]`. Torna i byte fatti.
fn pezzo(h: u64, args: u64, scrivi: bool) -> Option<u64> {
    let a = bytes(args, 24)?;
    let v = |i: usize| u64::from_le_bytes(core::array::from_fn(|k| a[8 * i + k]));
    let (off, buf) = (v(0), bytes(v(1), v(2))?);
    crate::kfs::files(|f, p, _| {
        if scrivi {
            return f.write(p, h as usize, off, buf).ok().map(|n| n as u64);
        }
        let got = f.read(p, h as usize, off, buf.len()).ok()?;
        // SAFETY: `got` non supera `buf`, che è memoria del processo, fermo in questa chiamata.
        unsafe { core::ptr::copy_nonoverlapping(got.as_ptr(), buf.as_ptr() as *mut u8, got.len()) };
        Some(got.len() as u64)
    })?
}

/// Le chiamate del processo (gli stessi numeri in `apps/scrivania`). Arriva con gli interrupt spenti.
pub fn call(nr: u64, a: u64, b: u64) -> u64 {
    match nr {
        // Un byte di tastiera o mouse (bit 8 = mouse), o niente.
        0x100 => crate::input::byte().map_or(u64::MAX, |(v, mouse)| v as u64 | (mouse as u64) << 8),
        0x101 => timer::now_us(),
        0x102 => {
            let (y, mo, d, h, mi, s) = rtc::datetime();
            (y as u64) << 40 | (mo as u64) << 32 | (d as u64) << 24 | (h as u64) << 16 | (mi as u64) << 8 | s as u64
        }
        0x103 => {
            let v = |n: u32| (a >> n & 0xffff) as i32;
            // SAFETY: scritto prima della partenza.
            if let Some(f) = unsafe { *core::ptr::addr_of!(SCHERMO) } {
                let (x, y) = (v(0).min(f.w), v(16).min(f.h));
                f.flush_rect(x, y, v(32).min(f.w - x), v(48).min(f.h - y));
                // Il processo torna subito a disegnare nello stesso buffer: la scheda deve averlo letto.
                crate::gpus::sync();
            }
            0
        }
        // Niente da fare: il lavoro periodico del kernel, poi CPU ferma fino al prossimo tick.
        0x104 => {
            crate::nic::poll_all();
            crate::cpumk::organize();
            crate::unimem::idle();
            // SAFETY: il timer è attivo; l'interrupt in ring 0 torna qui.
            unsafe { core::arch::asm!("sti", "hlt", "cli", options(nomem, nostack)) };
            0
        }
        0x105 => {
            if let Some(t) = bytes(a, b.min(512)).and_then(|t| core::str::from_utf8(t).ok()) {
                console::puts(t);
            }
            0
        }
        0x110 => docs(a, b),
        // Servizio dei file a pezzi (docs/servizio-file.md). Errore = `u64::MAX`.
        0x120 => apri(a, b).unwrap_or(u64::MAX),
        0x121 => pezzo(a, b, false).unwrap_or(u64::MAX),
        0x122 => pezzo(a, b, true).unwrap_or(u64::MAX),
        0x123 => crate::kfs::files(|f, p, _| f.close(p, a as usize, b != 0).is_ok()).map_or(0, u64::from),
        0x124 => crate::kfs::files(|f, p, _| f.size(p, a as usize).ok()).flatten().unwrap_or(u64::MAX),
        _ => u64::MAX,
    }
}
