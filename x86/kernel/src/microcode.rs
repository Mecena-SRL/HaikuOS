//! Microcodice della CPU (docs/microcode.md): l'aggiornamento del produttore, se è più nuovo di quello messo dal
//! BIOS, su ogni core prima di decidere le difese (Spectre, MDS). Si perde a ogni spegnimento e nella
//! sospensione: si ricarica ogni volta.
//!
//! I file arrivano col modulo GRUB "ucod", che il loader copia a 88 MB; la scelta è in `cpu/src/ucode.rs`.
//! Sotto un ipervisore non si fa nulla: ci pensa la macchina vera.

use core::arch::x86_64::{__cpuid, _mm_clflush, _mm_mfence, _mm_pause};
use core::arch::{asm, global_asm};
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use haiku_cpu::ucode;

use crate::console::puts;
use crate::{idt, mem};

const REV_MSR: u32 = 0x8B;

global_asm!(
    // edi = registro, rsi = valore. eax = 0, o 1 se la CPU ha rifiutato con #GP (`trapped`).
    ".global ucode_wrmsr",
    "ucode_wrmsr:",
    "mov ecx, edi",
    "mov eax, esi",
    "mov rdx, rsi",
    "shr rdx, 32",
    ".global ucode_wrmsr_at",
    "ucode_wrmsr_at: wrmsr",
    "xor eax, eax",
    "ret",
    ".global ucode_wrmsr_bad",
    "ucode_wrmsr_bad: mov eax, 1",
    "ret",
);

extern "C" {
    pub fn ucode_wrmsr(msr: u32, v: u64) -> u32;
    static ucode_wrmsr_at: u8;
    static ucode_wrmsr_bad: u8;
}

/// #GP a `rip`: se è la nostra scrittura, dove riprendere.
pub fn trapped(rip: u64) -> Option<u64> {
    (rip == core::ptr::addr_of!(ucode_wrmsr_at) as u64).then_some(core::ptr::addr_of!(ucode_wrmsr_bad) as u64)
}

/// Aggiornamento scelto: indirizzo (0 = nessuno) e revisione. Scritti una volta dal core di avvio.
static AT: AtomicUsize = AtomicUsize::new(0);
static REV: AtomicU32 = AtomicU32::new(0);
/// Core che sono alla revisione nuova dall'ultimo avvio.
static DONE: AtomicU32 = AtomicU32::new(0);
/// Un core alla volta: due thread dello stesso core fisico non devono caricare insieme.
static LOCK: AtomicBool = AtomicBool::new(false);

fn vendor() -> [u8; 12] {
    let l = __cpuid(0);
    let mut v = [0u8; 12];
    for (d, r) in v.chunks_exact_mut(4).zip([l.ebx, l.edx, l.ecx]) {
        d.copy_from_slice(&r.to_le_bytes());
    }
    v
}

fn intel() -> bool {
    &vendor() == b"GenuineIntel"
}

/// SAFETY: il registro deve esistere su questa CPU.
pub unsafe fn rdmsr(n: u32) -> u64 {
    let (lo, hi): (u32, u32);
    unsafe { asm!("rdmsr", in("ecx") n, out("eax") lo, out("edx") hi, options(nomem, nostack)) };
    (hi as u64) << 32 | lo as u64
}

/// Prova: QEMU non cambia revisione; per AMD si finge che ogni core l'abbia presa, per Intel che la rifiuti.
#[cfg(feature = "prova-microcodice")]
static TAKEN: [AtomicU32; idt::CPUS] = [const { AtomicU32::new(0) }; idt::CPUS];

/// Revisione caricata su questo core. Solo Intel e AMD.
fn revision() -> u32 {
    #[cfg(feature = "prova-microcodice")]
    match TAKEN[idt::cpu()].load(Ordering::Relaxed) {
        0 => {}
        r => return r,
    }
    // SAFETY: registro presente su ogni CPU a 64 bit dei due produttori. Intel (SDM 3 §10.11.7.1): si azzera,
    // CPUID lo riempie, sta nella metà alta.
    unsafe {
        if intel() {
            ucode_wrmsr(REV_MSR, 0);
            __cpuid(1);
            (rdmsr(REV_MSR) >> 32) as u32
        } else {
            rdmsr(REV_MSR) as u32
        }
    }
}

/// Dà l'aggiornamento scelto a questo core, se gli manca.
pub fn cpu_init() {
    let at = AT.load(Ordering::Acquire);
    if at == 0 {
        return;
    }
    while LOCK.swap(true, Ordering::Acquire) {
        _mm_pause();
    }
    let new = REV.load(Ordering::Relaxed);
    // L'altro thread dello stesso core può averlo già caricato per tutti e due.
    if revision() != new {
        // SAFETY: `AT` è una copia intera e allineata dell'aggiornamento, in memoria che nessun altro usa; la
        // CPU la verifica da sé e se non le va resta com'era.
        unsafe {
            if intel() {
                asm!("wbinvd", options(nostack));
                ucode_wrmsr(0x79, at as u64 + 48);
            } else {
                ucode_wrmsr(0xC001_0020, at as u64);
                #[cfg(feature = "prova-microcodice")]
                TAKEN[idt::cpu()].store(new, Ordering::Relaxed);
            }
        }
    }
    if revision() == new {
        DONE.fetch_add(1, Ordering::Relaxed);
    }
    LOCK.store(false, Ordering::Release);
}

fn hex(v: u32) {
    idt::put_hex(v as u64);
}

/// Sceglie l'aggiornamento e lo carica sul core di avvio. Prima di `spectre::init` e di `mem::init_phys`.
pub fn init() {
    let v = vendor();
    if !matches!(&v, b"GenuineIntel" | b"AuthenticAMD") {
        return;
    }
    let l1 = __cpuid(1);
    let forced = cfg!(feature = "prova-microcodice");
    if l1.ecx >> 31 != 0 && !forced {
        puts("[ok] microcodice: macchina virtuale, tocca a quella vera\n");
        return;
    }
    #[cfg(feature = "prova-microcodice")]
    // SAFETY: PKRS senza che la CPU lo dichiari: #GP, da cui si deve tornare.
    puts(if unsafe { ucode_wrmsr(0x6E1, 1 << 40) } == 1 { "[ok] microcodice: rifiuto della CPU gestito\n" } else { "[ERRORE] microcodice: rifiuto non visto\n" });
    let rev = revision();
    let Some(tar) = mem::ucode_module() else {
        puts("[avviso] microcodice: quello del BIOS (");
        hex(rev);
        puts("), aggiornamenti assenti\n");
        return;
    };
    // SAFETY: registro presente su ogni Intel a 64 bit.
    let platform = if intel() { (unsafe { rdmsr(0x17) } >> 50) as u32 & 7 } else { 0 };
    let Some(u) = ucode::pick(tar, &v, l1.eax, platform, rev) else {
        puts("[ok] microcodice: ");
        hex(rev);
        puts(", niente di più nuovo\n");
        return;
    };
    let Some(to) = mem::keep_ucode(u.data) else {
        puts("[avviso] microcodice: memoria insufficiente per l'aggiornamento\n");
        return;
    };
    for p in (0..u.data.len()).step_by(64) {
        // SAFETY: dentro la copia appena fatta.
        unsafe { _mm_clflush((to + p) as *const u8) };
    }
    // SAFETY: solo una barriera.
    unsafe { _mm_mfence() };
    REV.store(u.rev, Ordering::Relaxed);
    AT.store(to, Ordering::Release);
    cpu_init();
    let ok = DONE.load(Ordering::Relaxed) == 1;
    puts(if ok { "[ok] microcodice: da " } else { "[avviso] microcodice: la CPU ha rifiutato il passaggio da " });
    hex(rev);
    puts(" a ");
    hex(u.rev);
    puts("\n");
    if !ok {
        // Inutile riprovare sugli altri core.
        AT.store(0, Ordering::Release);
    }
}

/// Al risveglio dalla sospensione la CPU è tornata alla revisione del BIOS.
pub fn wake() {
    DONE.store(0, Ordering::Relaxed);
    #[cfg(feature = "prova-microcodice")]
    TAKEN.iter().for_each(|t| t.store(0, Ordering::Relaxed));
    cpu_init();
}

/// C'è un aggiornamento da dare a ogni core (che quindi ci mette di più a presentarsi).
pub fn active() -> bool {
    AT.load(Ordering::Relaxed) != 0
}

/// Dopo l'accensione degli altri core: sono tutti alla stessa revisione?
pub fn report(cores: u32) {
    if active() {
        puts(if DONE.load(Ordering::Relaxed) == cores { "[ok] microcodice: aggiornato su tutti i core\n" } else { "[ERRORE] microcodice: core con revisioni diverse\n" });
    }
}
