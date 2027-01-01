//! I file grandi del sistema (`sistema/`): app, caratteri, voce. Arrivano in coda al kernel (`__pak`,
//! dove comincia la BSS) e vanno spostati subito sopra lo stack, dove restano (docs/file-di-sistema.md).
use crate::mem;
use alloc::vec::Vec;
use core::mem::ManuallyDrop;
use haiku_scarta::lzma;
use haiku_sistema::{intestazione, LEN};

extern "C" {
    static __pak: u8;
    static __stack_top: u8;
}

fn posto() -> *mut u8 {
    (core::ptr::addr_of!(__stack_top) as usize).next_multiple_of(4096) as *mut u8
}

/// Prima pagina libera dopo il pacco.
pub fn fine() -> usize {
    posto() as usize + LEN.next_multiple_of(4096)
}

/// Chiamata da `_start` prima di azzerare la BSS, con lo stack di chi avvia: niente statiche qui.
#[no_mangle]
extern "C" fn pacco_sposta() {
    let da = core::ptr::addr_of!(__pak);
    // SAFETY: identità; `da` e il posto stanno nei primi 68 MB (controllato da build.sh), le aree possono
    // sovrapporsi e `copy` lo regge.
    unsafe {
        if intestazione(core::slice::from_raw_parts(da, 16)) {
            core::ptr::copy(da, posto(), LEN);
        }
    }
}

/// Il pacco, se è quello di questo kernel.
pub fn monta() -> bool {
    // SAFETY: RAM tolta all'allocatore (`mem::first_free_page`): dopo `pacco_sposta` nessuno ci scrive.
    haiku_sistema::monta(unsafe { core::slice::from_raw_parts(posto(), LEN) }, scioglie)
}

/// Un file del pacco, sciolto per sempre. Con poca RAM l'heap è di 2 MB: va nelle pagine fisiche.
fn scioglie(p: u8, b: &[u8], n: usize) -> Option<&'static [u8]> {
    if mem::big_heap() {
        return lzma::esatti(p, b, n, n).map(|v| &*v.leak());
    }
    let pagine = (n + lzma::AVANZO).div_ceil(4096);
    let ordine = pagine.next_power_of_two().trailing_zeros() as usize;
    let da = mem::alloc_pages(ordine)?;
    // SAFETY: pagine nostre, in identità. Lo spazio basta sempre, quindi il vettore non cresce, e `ManuallyDrop`
    // non lo rende all'heap, da cui non viene.
    let mut o = ManuallyDrop::new(unsafe { Vec::from_raw_parts(da as *mut u8, 0, pagine * 4096) });
    let ok = lzma::esatti_in(p, b, n, &mut o);
    // Quello che avanza dell'ultima potenza di due, o tutto.
    for i in if ok { n.div_ceil(4096) } else { 0 }..1 << ordine {
        mem::free_pages(da + (i as u64) * 4096, 0);
    }
    // SAFETY: `n` byte scritti, in pagine che nessuno libera più.
    ok.then(|| unsafe { core::slice::from_raw_parts(da as *const u8, n) })
}

/// Il pacco come sta in coda a `kernel.bin`: per l'installer, che lo ricompone.
pub fn coda() -> alloc::vec::Vec<u8> {
    // SAFETY: come in `monta`.
    let p = unsafe { core::slice::from_raw_parts(posto(), LEN) };
    [p, &(LEN as u32).to_le_bytes(), b"PAKT"].concat()
}
