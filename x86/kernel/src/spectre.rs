//! Spectre: un'app non deve guidare da fuori ciò che il kernel esegue "in anticipo". docs/memory-security.md §11.
//!
//! - **v2, dentro il kernel**: ogni salto indiretto (compilatore e assembly) passa da
//!   `__x86_indirect_thunk_r11` o da `retpoline_jmp!`, che la CPU non può indovinare. Dove l'hardware
//!   protegge da sé (`cpu/src/vuln.rs`), all'avvio il primo diventa un salto semplice.
//! - **v2, tra programmi**: quando un core passa a un altro programma dimentica i salti imparati (IBPB) e i
//!   ritorni (`fill`).
//! - **v1**: gli indici scelti dalle app si azzerano anche "in anticipo" se fuori limite (`haiku_caps::nospec`).

use core::arch::{asm, global_asm};
use core::sync::atomic::{AtomicU64, Ordering};

use haiku_cpu::vuln::{self, Defences, Spectre, PRED_CMD_MSR, SPEC_CTRL_MSR};

use crate::idt::{self, CPUS};

/// Salto a `$r` senza predizione: chi prova ad anticiparlo gira a vuoto in `1:`. Usa 8 byte di pila e li rende.
macro_rules! retpoline_jmp {
    ($r:literal) => {
        concat!("call 22f\n 21: pause\n lfence\n jmp 21b\n .balign 16\n 22: mov [rsp], ", $r, "\n ret\n int3\n")
    };
}
/// Come sopra, ma torna alla riga dopo.
macro_rules! retpoline_call {
    ($r:literal) => {
        concat!("jmp 24f\n 23:\n", crate::spectre::retpoline_jmp!($r), "24: call 23b\n")
    };
}
pub(crate) use {retpoline_call, retpoline_jmp};

global_asm!(
    // Nella seconda metà di una linea di cache: su alcuni Intel i salti nella prima sfuggono a eIBRS (ITS).
    ".balign 64",
    ".skip 32, 0xCC",
    ".global __x86_indirect_thunk_r11",
    "__x86_indirect_thunk_r11:",
    retpoline_jmp!("r11"),
);

extern "C" {
    static __x86_indirect_thunk_r11: u8;
}

fn defences() -> Defences {
    use core::arch::x86_64::{__cpuid, __cpuid_count};
    if cfg!(feature = "prova-spectre") {
        // Tutto acceso: QEMU senza KVM non ha questi registri, ma accetta le scritture.
        return Defences { edx7: 3 << 26, edx7_2: 1 << 4, ebx8: 0, eax21: 0, caps: 2 };
    }
    let (max, ext) = (__cpuid(0).eax, __cpuid(0x8000_0000).eax);
    let l7 = if max >= 7 { Some(__cpuid_count(7, 0)) } else { None };
    Defences {
        edx7: l7.map_or(0, |l| l.edx),
        edx7_2: if l7.is_some_and(|l| l.eax >= 2) { __cpuid_count(7, 2).edx } else { 0 },
        ebx8: if ext >= 0x8000_0008 { __cpuid(0x8000_0008).ebx } else { 0 },
        eax21: if ext >= 0x8000_0021 { __cpuid(0x8000_0021).eax } else { 0 },
        caps: crate::kpti::arch_caps(),
    }
}

static mut PLAN: Spectre = Spectre { direct: false, spec_ctrl: None, auto_ibrs: false, ibpb: false };

/// Sceglie le difese e, se la CPU basta a sé, toglie i retpoline. Sul core di avvio, prima di `paging::harden`
/// (dopo, il codice non si scrive più).
pub fn init() -> Spectre {
    let p = vuln::spectre(defences());
    // SAFETY: un solo core, codice ancora scrivibile; `jmp r11` ha lo stesso effetto della sequenza che copre.
    unsafe {
        *core::ptr::addr_of_mut!(PLAN) = p;
        if p.direct {
            let t = core::ptr::addr_of!(__x86_indirect_thunk_r11) as *mut u32;
            t.write_volatile(u32::from_le_bytes([0x41, 0xFF, 0xE3, 0xCC]));
            core::arch::x86_64::__cpuid(0); // la CPU rilegge il codice
        }
    }
    cpu_init();
    p
}

/// Registri di questo core: all'avvio, sui core secondari e al risveglio dalla sospensione.
pub fn cpu_init() {
    // SAFETY: `PLAN` si scrive una volta, prima degli altri core; si toccano solo i bit che la CPU dichiara.
    unsafe {
        let p = *core::ptr::addr_of!(PLAN);
        if let Some(v) = p.spec_ctrl {
            wrmsr(SPEC_CTRL_MSR, v);
        }
        if p.auto_ibrs {
            let (lo, hi): (u32, u32);
            asm!("rdmsr", in("ecx") 0xC000_0080u32, out("eax") lo, out("edx") hi, options(nomem, nostack));
            wrmsr(0xC000_0080, (hi as u64) << 32 | (lo | 1 << 21) as u64);
        }
    }
}

unsafe fn wrmsr(n: u32, v: u64) {
    asm!("wrmsr", in("ecx") n, in("eax") v as u32, in("edx") (v >> 32) as u32, options(nostack));
}

/// Numero nuovo per un programma (mai riusato: lo stesso posto può ospitare un'altra app).
pub fn program() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Ultimo programma passato su ogni core, e quante volte si è cambiato.
static LAST: [AtomicU64; CPUS] = [const { AtomicU64::new(0) }; CPUS];
static SWITCHES: AtomicU64 = AtomicU64::new(0);

pub fn switches() -> u64 {
    SWITCHES.load(Ordering::Relaxed)
}

/// Il core che chiama sta per eseguire il programma `id`: se prima ne girava un altro, la CPU dimentica i
/// salti che le ha insegnato. A interruzioni spente, o col thread fermo su questo core.
pub fn enter(id: u64) {
    if LAST[idt::cpu()].swap(id, Ordering::Relaxed) == id {
        return;
    }
    SWITCHES.fetch_add(1, Ordering::Relaxed);
    // SAFETY: MSR dichiarato dalla CPU; il giro di `call` riempie i 32 posti dei ritorni e rende la pila.
    unsafe {
        if (*core::ptr::addr_of!(PLAN)).ibpb {
            wrmsr(PRED_CMD_MSR, 1);
        }
        asm!(".rept 32", "call 2f", "int3", "2:", ".endr", "add rsp, 256", "lfence");
    }
}
