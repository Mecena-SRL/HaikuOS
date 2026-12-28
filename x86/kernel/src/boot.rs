// Punto d'ingresso del kernel: stack, azzeramento BSS, poi kmain().
core::arch::global_asm!(
    ".section .text.boot, \"ax\"",
    ".global _start",
    "_start:",
    // SSE acceso prima di ogni riga di Rust, che lo usa: CR0 senza EM e TS, con MP; CR4 con OSFXSR e OSXMMEXCPT.
    "mov rax, cr0",
    "and eax, ~0xC",
    "or eax, 2",
    "mov cr0, rax",
    "mov rax, cr4",
    "or eax, 3 << 9",
    "mov cr4, rax",
    // Il pacco dei file (src/pacco.rs) sta dove comincia la BSS: va spostato prima di azzerarla.
    "mov rsp, 0x8f000",
    "call pacco_sposta",
    "lea rsp, [rip + __stack_top]",
    "lea rdi, [rip + __bss_start]",
    "lea rcx, [rip + __bss_end]",
    "sub rcx, rdi",
    "xor eax, eax",
    "rep stosb",
    "call kmain",
    "2:",
    "hlt",
    "jmp 2b",
);
