//! Un processo grande in ring 3: un programma PIE su pagine da 2 MB, con le finestre che il kernel
//! gli concede. Lo usano la scrivania fuori dal kernel e i driver isolati.
use core::alloc::Layout;
use haiku_elfload::{parse64, PF_W};

use crate::paging;

const MB2: usize = 2 << 20;
const STACK: usize = 4 << 20;
/// Scostamenti delle finestre nello spazio del processo.
pub const REGISTRI: usize = 256 << 20;
pub const FINESTRA: usize = 512 << 20;

pub struct Processo {
    pub cr3: u64,
    /// Lo stesso di [`Processo::carica`]: dice al kernel quali chiamate ha.
    pub quale: usize,
    /// Per la barriera tra programmi (`spectre::enter`).
    pub id: u64,
    pub entry: u64,
    pub rsp: u64,
    /// Immagine e stack, come li vede il kernel.
    mem: usize,
    total: usize,
    codice: usize,
}

impl Processo {
    /// `finestra`: (fisico, byte) a `FINESTRA`, scrivibile; `altre`: parti in più, come in `big_space`; `registri`: (fisico, byte) da `REGISTRI`.
    pub fn carica(quale: usize, elf: &[u8], finestra: (u64, usize), altre: &[(usize, u64, usize, bool)], registri: &[(u64, usize)]) -> Option<Processo> {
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
        if total > REGISTRI {
            return None;
        }
        // SAFETY: misura non nulla.
        let mem = unsafe { alloc::alloc::alloc_zeroed(Layout::from_size_align(total, MB2).ok()?) };
        if mem.is_null() {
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
        let mut parti = alloc::vec![(0, mem as u64, code, false), (code, mem as u64 + code as u64, total - code, true), (FINESTRA, finestra.0, finestra.1, true)];
        parti.extend_from_slice(altre);
        let cr3 = paging::big_space(quale, &parti, REGISTRI, registri).ok()?;
        // Alla funzione d'ingresso lo stack arriva come dopo una `call`.
        Some(Processo { cr3, quale, id: crate::spectre::program(), entry: base + entry, rsp: base + total as u64 - 8, mem: mem as usize, total, codice: code })
    }

    /// Come `bytes`, fuori dal codice: dove il kernel può scrivere per conto del processo.
    pub fn scrivibile(&self, va: u64, len: u64) -> Option<*mut u8> {
        (va >= paging::USER_BASE + self.codice as u64).then(|| self.bytes(va, len)).flatten().map(|b| b.as_ptr() as *mut u8)
    }

    /// Byte del processo in `[va, va+len)` (immagine e stack), visti dal kernel.
    pub fn bytes(&self, va: u64, len: u64) -> Option<&'static [u8]> {
        let off = va.checked_sub(paging::USER_BASE)? as usize;
        let len = len as usize;
        // SAFETY: dentro la memoria del processo, mai liberata, fermo mentre il kernel guarda.
        (off.checked_add(len)? <= self.total).then(|| unsafe { core::slice::from_raw_parts((self.mem + off) as *const u8, len) })
    }
}
