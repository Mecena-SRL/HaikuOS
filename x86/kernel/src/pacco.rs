//! I file grandi del sistema (`sistema/`): app, caratteri, voce. Arrivano in coda al kernel (`__pak`,
//! dove comincia la BSS) e vanno spostati subito sopra lo stack, dove restano (docs/file-di-sistema.md).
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
    haiku_sistema::monta(unsafe { core::slice::from_raw_parts(posto(), LEN) }, |p, b, n| haiku_scarta::lzma::esatti(p, b, n, n))
}

/// Il pacco come sta in coda a `kernel.bin`: per l'installer, che lo ricompone.
pub fn coda() -> alloc::vec::Vec<u8> {
    // SAFETY: come in `monta`.
    let p = unsafe { core::slice::from_raw_parts(posto(), LEN) };
    [p, &(LEN as u32).to_le_bytes(), b"PAKT"].concat()
}
