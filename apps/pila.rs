//! Una pila vera per le app che usano `alloc`: il kernel ne dà una pagina, e chi scende oltre scrive sui propri dati
//! senza accorgersene (ordinare un elenco ne vuole già più di quattro KB). Si include con
//! `#[path = "../../pila.rs"] mod pila;`; l'app comincia da `extern "C" fn vai() -> !`.
#[allow(unexpected_cfgs)]
const PILA: usize = if cfg!(feature = "pila-grande") { 512 * 1024 } else { 64 * 1024 };
#[repr(C, align(16))]
struct Pila([u8; PILA]);
static mut P: Pila = Pila([0; PILA]);

#[cfg(target_arch = "x86_64")]
core::arch::global_asm!(
    ".section .text._start,\"ax\"", ".global _start", "_start:", "endbr64",
    "lea rsp, [rip + {p} + {n}]", "xor ebp, ebp", "call {vai}", "ud2", ".previous",
    p = sym P, n = const PILA, vai = sym crate::vai,
);
#[cfg(target_arch = "aarch64")]
core::arch::global_asm!(
    ".section .text._start,\"ax\"", ".global _start", "_start:", "bti c",
    "adrp x9, {p}", "add x9, x9, :lo12:{p}", "add x9, x9, #{n}, lsl #12", "mov sp, x9", "mov x29, xzr", "bl {vai}", "brk #1", ".previous",
    p = sym P, n = const PILA >> 12, vai = sym crate::vai,
);
