//! Cuscinetto Linux del processo ([docs/process-cushion.md]).
//!
//! Traduce una syscall Linux (x86-64 o AArch64) in un'azione HaikuOS. Funzione pura:
//! non tocca memoria né hardware; chi esegue l'azione (il runner nello stesso processo,
//! ring 3 / EL0) legge e scrive solo la memoria del processo e parla solo col monolite.
//! Non è fidato: le risorse vere passano da `Call`, con gli stessi controlli di un'app nativa.
//!
//! Politica misurata su `hello` statico glibc 2.39 (strace con iniezione di errori):
//! servono davvero `arch_prctl`, `brk`, `write`, `exit_group`; `mprotect` deve riuscire;
//! tutto il resto può fallire. Ogni numero sconosciuto → `-ENOSYS` (rifiuto di base).

#![no_std]
#![forbid(unsafe_code)]

pub use haiku_mk::sandbox::Call;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    X86_64,
    Aarch64,
}

/// Syscall gestite, indipendenti dall'architettura.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sys {
    Write,
    Writev,
    Exit,
    ExitGroup,
    ArchPrctl,
    Brk,
    Mprotect,
    SetTidAddress,
    Getpid,
    Gettid,
    Ioctl,
}

use Sys::*;

/// Numeri da `asm/unistd_64.h` (x86-64) e `asm-generic/unistd.h` (AArch64).
const X86_64: [(u64, Sys); 11] = [
    (1, Write), (20, Writev), (60, Exit), (231, ExitGroup), (158, ArchPrctl), (12, Brk),
    (10, Mprotect), (218, SetTidAddress), (39, Getpid), (186, Gettid), (16, Ioctl),
];
const AARCH64: [(u64, Sys); 10] = [
    (64, Write), (66, Writev), (93, Exit), (94, ExitGroup), (214, Brk),
    (226, Mprotect), (96, SetTidAddress), (172, Getpid), (178, Gettid), (29, Ioctl),
];

pub const EBADF: i64 = 9;
pub const EACCES: i64 = 13;
pub const EINVAL: i64 = 22;
pub const ENOTTY: i64 = 25;
pub const ENOSYS: i64 = 38;

const ARCH_SET_FS: u64 = 0x1002;
const PROT_WRITE: u64 = 2;
const PROT_EXEC: u64 = 4;
/// Un processo Linux vede un solo thread con id 1 (fase 1).
pub const TID: i64 = 1;

/// Cosa deve fare il runner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// Al monolite, come un'app nativa.
    Mono(Call),
    /// Terminale del processo: `len` byte da `ptr`.
    Out { ptr: u64, len: u64 },
    /// Terminale del processo: `cnt` iovec da `iov`.
    OutV { iov: u64, cnt: u64 },
    /// Registro TLS (FS su x86-64).
    Tls(u64),
    /// Nuova fine del heap (0 = chiedi la attuale); cresce solo entro la RAM concessa.
    Brk(u64),
    /// Permessi di pagina già filtrati: mai scrivibile ed eseguibile insieme.
    Protect { addr: u64, len: u64, prot: u64 },
    /// Risposta immediata, nessun lavoro.
    Ret(i64),
}

pub fn sys(arch: Arch, nr: u64) -> Option<Sys> {
    let t: &[(u64, Sys)] = match arch {
        Arch::X86_64 => &X86_64,
        Arch::Aarch64 => &AARCH64,
    };
    t.iter().find(|e| e.0 == nr).map(|e| e.1)
}

/// `nr` e `a` sono i registri della trappola (rax/rdi.. su x86-64, x8/x0.. su AArch64).
pub fn translate(arch: Arch, nr: u64, a: [u64; 6]) -> Act {
    let out = a[0] == 1 || a[0] == 2;
    match sys(arch, nr) {
        Some(Write) if out => Act::Out { ptr: a[1], len: a[2] },
        Some(Writev) if out => Act::OutV { iov: a[1], cnt: a[2] },
        Some(Write | Writev) => Act::Ret(-EBADF),
        Some(Exit | ExitGroup) => Act::Mono(Call::Exit),
        Some(ArchPrctl) if a[0] == ARCH_SET_FS => Act::Tls(a[1]),
        Some(ArchPrctl) => Act::Ret(-EINVAL),
        Some(Brk) => Act::Brk(a[0]),
        Some(Mprotect) if a[2] & (PROT_WRITE | PROT_EXEC) == PROT_WRITE | PROT_EXEC => Act::Ret(-EACCES),
        Some(Mprotect) => Act::Protect { addr: a[0], len: a[1], prot: a[2] },
        Some(SetTidAddress | Getpid | Gettid) => Act::Ret(TID),
        Some(Ioctl) => Act::Ret(-ENOTTY),
        None => Act::Ret(-ENOSYS),
    }
}
