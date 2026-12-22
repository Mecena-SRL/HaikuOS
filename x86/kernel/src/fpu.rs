//! Virgola mobile e registri vettoriali (docs/build-kernel.md). Il kernel li usa come ogni programma, quindi
//! chi viene interrotto non deve accorgersene: ogni ingresso in assembly che chiama Rust li salva sotto
//! la pila (`fpu_in!`) e li rimette prima di uscire (`fpu_out!`).
use core::arch::{asm, global_asm, x86_64::__cpuid_count};

use haiku_cushion::Fpu;

/// Dentro una prova (`prova-fpu`) il kernel sporca apposta i registri appena salvati: chi si dimentica di
/// rimetterli non passa inosservato.
#[cfg(feature = "prova-fpu")]
macro_rules! fpu_poison {
    () => { ".irp n, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15\n pcmpeqd xmm\\n, xmm\\n\n .endr\n" };
}
#[cfg(not(feature = "prova-fpu"))]
macro_rules! fpu_poison {
    () => { "" };
}

/// Salva i registri vettoriali in `[$at]` (832 byte allineati a 64, con l'intestazione a zero) e lascia al kernel
/// i suoi valori: MXCSR di partenza, metà alte libere (occupate rallenterebbero ogni istruzione SSE).
/// Sporca rax e rdx.
macro_rules! fpu_save {
    ($at:literal) => {
        concat!(
            "mov rax, cr4\n bt eax, 18\n jnc 2f\n mov eax, 7\n xor edx, edx\n xsave64 [", $at, "]\n vzeroupper\n jmp 3f\n",
            "2: fxsave64 [", $at, "]\n 3: push 0x1F80\n ldmxcsr [rsp]\n pop rax\n",
            fpu_poison!(),
        )
    };
}
/// Rimette i registri salvati in `[$at]`. Sporca rax e rdx.
macro_rules! fpu_load {
    ($at:literal) => {
        concat!(
            "mov rax, cr4\n bt eax, 18\n jnc 2f\n mov eax, 7\n xor edx, edx\n xrstor64 [", $at, "]\n jmp 3f\n",
            "2: fxrstor64 [", $at, "]\n 3:\n",
        )
    };
}
/// Dopo i registri generali: salva quelli vettoriali sotto la pila e la lascia allineata per una `call`. La pila di
/// prima resta in rbp, i registri salvati a rsp. Sporca rax e rdx.
macro_rules! fpu_in {
    () => {
        concat!(
            "mov rbp, rsp\n sub rsp, 832\n and rsp, -64\n xor eax, eax\n",
            "mov [rsp + 512], rax\n mov [rsp + 520], rax\n mov [rsp + 528], rax\n",
            fpu_save!("rsp"),
        )
    };
}
/// Il contrario di `fpu_in!`.
macro_rules! fpu_out {
    () => { concat!(fpu_load!("rsp"), "mov rsp, rbp\n") };
}
pub(crate) use {fpu_in, fpu_load, fpu_out, fpu_poison, fpu_save};

/// Stato di partenza: tutto a zero, controllo x87 0x37F, MXCSR 0x1F80 (valori di reset).
#[no_mangle]
static FPU_CLEAN: Fpu = {
    let mut b = [0u8; 832];
    (b[0], b[1], b[24], b[25]) = (0x7F, 0x03, 0x80, 0x1F);
    Fpu(b)
};

/// AVX acceso su questo core (allora anche `xsave`: CR4.OSXSAVE vale solo insieme).
pub fn avx() -> bool {
    let cr4: u64;
    // SAFETY: lettura di CR4 a ring 0.
    unsafe { asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack, preserves_flags)) };
    cr4 & 1 << 18 != 0
}

/// Accende XSAVE e AVX sul core che chiama, se la CPU li ha; SSE è già acceso da `boot.rs` o dal trampolino
/// di `smp.rs`. La prima cosa di ogni core, anche al risveglio, prima di ogni interruzione.
pub fn init() {
    let c1 = __cpuid_count(1, 0).ecx;
    // XSAVE (bit 26), AVX (bit 28) e XCR0 che può tenere lo stato di AVX (foglia 0xD).
    let avx = c1 & 5 << 26 == 5 << 26 && __cpuid_count(0, 0).eax >= 0xD && __cpuid_count(0xD, 0).eax & 7 == 7;
    // SAFETY: bit verificati con CPUID; CR4.OSXSAVE lasciato dal firmware senza AVX si spegne.
    unsafe {
        let mut cr4: u64;
        asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack, preserves_flags));
        cr4 = cr4 & !(1 << 18) | (avx as u64) << 18;
        asm!("mov cr4, {}", in(reg) cr4, options(nostack, preserves_flags));
        if avx {
            asm!("xsetbv", in("ecx") 0u32, in("eax") 7u32, in("edx") 0u32, options(nostack, preserves_flags));
        }
        asm!("fninit", "ldmxcsr [{}]", in(reg) FPU_CLEAN.0.as_ptr().add(24), options(nostack, preserves_flags));
    }
}

global_asm!(
    // fpu_keep(valori, dove, avx, tick): riempie i registri, passa da un'eccezione (tick = 0) o aspetta le
    // interruzioni del timer, e li riscrive in `dove`.
    "fpu_keep:",
    "test edx, edx",
    "jz 2f",
    ".irp n, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15", "vmovups ymm\\n, [rdi + 32 * \\n]", ".endr",
    "jmp 3f",
    "2:",
    ".irp n, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15", "movups xmm\\n, [rdi + 32 * \\n]", ".endr",
    "3:",
    "test ecx, ecx",
    "jnz 4f",
    "int3",
    "jmp 5f",
    "4:",
    "add rcx, [rip + APIC_TICKS]",
    "6: pause",
    "cmp [rip + APIC_TICKS], rcx",
    "jb 6b",
    "5:",
    "test edx, edx",
    "jz 7f",
    ".irp n, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15", "vmovups [rsi + 32 * \\n], ymm\\n", ".endr",
    "vzeroupper",
    "ret",
    "7:",
    ".irp n, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15", "movups [rsi + 32 * \\n], xmm\\n", ".endr",
    "ret",
);

extern "C" {
    fn fpu_keep(vals: *const u8, back: *mut u8, avx: u32, ticks: u32);
}

/// Prova: sedici registri con valori noti attraversano un'eccezione (`ticks` 0) o `ticks` interruzioni del timer.
pub fn keep(ticks: u32) -> bool {
    let avx = avx();
    let vals: [[u8; 32]; 16] = core::array::from_fn(|r| core::array::from_fn(|i| (r * 37 + i * 11 + 1) as u8));
    let mut back = [[0u8; 32]; 16];
    // SAFETY: due aree da 512 byte; con `ticks` il timer è acceso.
    unsafe { fpu_keep(vals.as_ptr().cast(), back.as_mut_ptr().cast(), avx as u32, ticks) };
    let n = if avx { 32 } else { 16 };
    vals.iter().zip(&back).all(|(a, b)| a[..n] == b[..n])
}
