//! Kernel fuori dalle tabelle delle app (KPTI), contro Meltdown. Progetto: docs/memory-security.md.
//!
//! Su una CPU vulnerabile un'app legge, passando dalla cache, tutto ciò che è mappato nel suo spazio di
//! indirizzi, anche le pagine del kernel vietate al ring 3. Allora non ce ne sono: mentre gira un'app,
//! del kernel resta solo la finestra che già usano i programmi Linux (voce 510 della PML4), con ciò che
//! serve alla CPU per entrare e uscire. Per ogni core: GDT e TSS, uno stack d'ingresso, uno per gli NMI e
//! uno per i guasti gravi. Per tutti: il codice qui sotto, la IDT e gli indirizzi dei gestori.
//!
//! - **Ingresso**: sullo stack della finestra, poi tabelle del kernel, frame ricopiato sullo stack del
//!   thread, e si salta al gestore di sempre, che non si accorge di nulla.
//! - **Uscita** (`to_user`): il frame torna nella finestra, si svuotano i buffer della CPU (`verw`, contro
//!   MDS), si rimettono le tabelle dell'app.
//! - **NMI, double fault, machine check** arrivano anche a metà di questi passaggi: hanno stack propri e
//!   rimettono le tabelle che hanno trovato.
//!
//! Su AMD e sugli Intel recenti resta tutto come prima: stesse tabelle, stessa IDT, solo `verw`.
//! I programmi Linux hanno la stessa protezione da sempre (`linux.rs`).

use core::arch::{asm, global_asm};
use core::ptr::{addr_of, addr_of_mut};
use core::sync::atomic::{AtomicBool, Ordering};

use haiku_cpu::vuln::{self, Vuln};

use crate::fpu::{fpu_in, fpu_load, fpu_out, fpu_poison, fpu_save};
use crate::idt::{self, Frame, Head, CPUS, KERNEL_CS, KERNEL_DS, NGATES};
use crate::paging;
use crate::spectre::{retpoline_call, retpoline_jmp};

/// Pagine della finestra: le prime quattro sono dei programmi Linux (`linux.rs`).
const WIN: u64 = crate::linux::WIN;
const FIRST: usize = 4;
const SHARED: u64 = WIN + 0x4000;
const TABLE: u64 = WIN + 0x5000;
const CODE: u64 = WIN + 0x6000;
const CPU0: u64 = WIN + 0x8000;
const PER_CPU: u64 = core::mem::size_of::<Cpu>() as u64;
/// Voce di `Shared::handler` col gestore di NMI e guasti gravi.
const GRAVE: usize = 255;

global_asm!(
    ".balign 4096",
    "kp_code:",
    ".set kp_v, 0",
    ".rept {gates}",
    ".balign 16",
    ".if (kp_v == 2) || (kp_v == 18)",
    ".byte 0x6a, 0",
    ".endif",
    ".byte 0x68", ".long kp_v",
    ".if (kp_v == 2) || (kp_v == 8) || (kp_v == 18)",
    "jmp kp_grave",
    ".elseif (kp_v >= 10 && kp_v <= 14) || (kp_v == 17) || (kp_v == 21) || (kp_v == 29) || (kp_v == 30)",
    "jmp kp_enter_8",
    ".else",
    "jmp kp_enter_0",
    ".endif",
    ".set kp_v, kp_v + 1",
    ".endr",
    // Pila: vettore, [errore,] rip, cs, rflags, rsp, ss. `e` = byte dell'errore.
    ".macro KP_ENTER e",
    "kp_enter_\\e:",
    "test byte ptr [rsp + 16 + \\e], 3",
    "jnz 1f",
    // Dal kernel: le tabelle sono già le sue. L'indirizzo del gestore prende il posto del vettore.
    "push rax", "push rcx",
    "mov eax, [rsp + 16]",
    "movabs rcx, {handlers}",
    "mov rax, [rcx + rax * 8]",
    "mov [rsp + 16], rax",
    "pop rcx", "pop rax",
    "ret",
    // Da un'app: tabelle del kernel, poi lo stesso frame sullo stack del suo thread.
    "1:",
    "push rax", "push rcx", "push rdx",
    "movabs rax, {shared}",
    "mov rcx, [rax]",
    "mov cr3, rcx",
    "mov rcx, rsp", "and rcx, -4096", "mov rcx, [rcx]",
    "mov rdx, [rsp + 64 + \\e]", "mov [rcx - 8], rdx",
    "mov rdx, [rsp + 56 + \\e]", "mov [rcx - 16], rdx",
    "mov rdx, [rsp + 48 + \\e]", "mov [rcx - 24], rdx",
    "mov rdx, [rsp + 40 + \\e]", "mov [rcx - 32], rdx",
    "mov rdx, [rsp + 32 + \\e]", "mov [rcx - 40], rdx",
    ".if \\e", "mov rdx, [rsp + 32]", "mov [rcx - 48], rdx", ".endif",
    "mov edx, [rsp + 24]", "mov rdx, [rax + {htab} + rdx * 8]", "mov [rcx - 48 - \\e], rdx",
    "mov rdx, [rsp + 16]", "mov [rcx - 56 - \\e], rdx",
    "mov rdx, [rsp + 8]", "mov [rcx - 64 - \\e], rdx",
    "mov rdx, [rsp]", "mov [rcx - 72 - \\e], rdx",
    "lea rsp, [rcx - 72 - \\e]",
    "pop rdx", "pop rcx", "pop rax",
    "ret",
    ".endm",
    "KP_ENTER 0",
    "KP_ENTER 8",
    // Stack proprio (IST), da qualunque punto: si salvano le tabelle trovate e si rimettono.
    "kp_grave:",
    "push rax", "push rbx", "push rcx", "push rdx", "push rsi", "push rdi", "push rbp",
    "push r8", "push r9", "push r10", "push r11", "push r12", "push r13", "push r14", "push r15",
    "mov rbx, cr3",
    "movabs rbp, {shared}",
    "mov rax, [rbp]",
    "mov cr3, rax",
    "mov rdi, rsp",
    "mov r12, rsp",
    "mov rax, rsp", "and rax, -4096", "mov rsp, [rax]",
    "cld",
    "mov r13, rbp",
    fpu_in!(),
    "mov rax, [r13 + {htab} + 255 * 8]",
    retpoline_call!("rax"),
    fpu_out!(),
    "mov rsp, r12",
    "verw word ptr [r13 + 8]",
    "mov cr3, rbx",
    "pop r15", "pop r14", "pop r13", "pop r12", "pop r11", "pop r10", "pop r9", "pop r8",
    "pop rbp", "pop rdi", "pop rsi", "pop rdx", "pop rcx", "pop rbx", "pop rax",
    "add rsp, 16",
    "iretq",
    // Fine di `to_user`: rcx = cima dello stack d'ingresso, dove ci sono già registri e frame.
    "kp_exit:",
    "lea rsp, [rcx - 64]",
    "mov rax, [rcx - 4096 + 8]",
    "movabs rdx, {shared}",
    "verw word ptr [rdx + 8]",
    "mov cr3, rax",
    "pop rdx", "pop rcx", "pop rax",
    "iretq",
    "kp_end:",
    ".balign 4096",
    // to_user: l'unica strada verso un'app. In cima alla pila il frame per `iretq`, nei registri i
    // valori dell'app, pila = stack del kernel del thread. In [cima - 32] lo stack d'ingresso di questo
    // core, 0 se il kernel resta nelle tabelle dell'app.
    ".global to_user",
    "to_user:",
    "cli",
    "push rax", "push rcx", "push rdx",
    "mov rax, rsp", "or rax, {mask}", "mov rcx, [rax - 31]",
    "test rcx, rcx",
    "jz 2f",
    "mov rdx, [rsp + 56]", "mov [rcx - 8], rdx",
    "mov rdx, [rsp + 48]", "mov [rcx - 16], rdx",
    "mov rdx, [rsp + 40]", "mov [rcx - 24], rdx",
    "mov rdx, [rsp + 32]", "mov [rcx - 32], rdx",
    "mov rdx, [rsp + 24]", "mov [rcx - 40], rdx",
    "mov rdx, [rsp + 16]", "mov [rcx - 48], rdx",
    "mov rdx, [rsp + 8]", "mov [rcx - 56], rdx",
    "mov rdx, [rsp]", "mov [rcx - 64], rdx",
    "lea rax, [rip + kp_exit]",
    "lea rdx, [rip + kp_code]",
    "sub rax, rdx",
    "movabs rdx, {code}",
    "add rax, rdx",
    retpoline_jmp!("rax"),
    "2: verw word ptr [rip + KP_SEL]",
    "pop rdx", "pop rcx", "pop rax",
    "iretq",
    gates = const NGATES,
    shared = const SHARED,
    handlers = const SHARED + 16,
    htab = const 16,
    code = const CODE,
    mask = const crate::user::KSTACK - 1,
);

extern "C" {
    static kp_code: u8;
    static kp_end: u8;
}

/// Selettore scrivibile per `verw`.
#[no_mangle]
static KP_SEL: u16 = KERNEL_DS;

/// `[0]` CR3 del kernel, `[8]` selettore per `verw`, poi i gestori. Un'app su CPU vulnerabile può leggerla:
/// ci sono solo indirizzi, che senza KASLR sono comunque noti.
#[repr(C, align(4096))]
struct Shared {
    cr3: u64,
    sel: u64,
    handler: [u64; 256],
}
static mut SH: Shared = Shared { cr3: 0, sel: KERNEL_DS as u64, handler: [0; 256] };

#[repr(C, align(4096))]
struct Table([[u64; 2]; 256]);
static mut IDT: Table = Table([[0; 2]; 256]);

/// Stack di una pagina nella finestra. In fondo: stack del kernel su cui proseguire e, per quello
/// d'ingresso, CR3 dell'app.
#[repr(C, align(4096))]
struct Page([u64; 512]);

#[repr(C)]
struct Cpu {
    head: Head,
    entry: Page,
    nmi: Page,
    fault: Page,
}
static mut CPU: [Cpu; CPUS] = [const { Cpu { head: Head::NEW, entry: Page([0; 512]), nmi: Page([0; 512]), fault: Page([0; 512]) } }; CPUS];
/// Stack del kernel per il gestore degli NMI, uno a core.
#[repr(C, align(16))]
struct Kstack([u8; 8192]);
static mut NMI: [Kstack; CPUS] = [const { Kstack([0; 8192]) }; CPUS];

static ON: AtomicBool = AtomicBool::new(false);
static WINDOW: AtomicBool = AtomicBool::new(false);

/// Le pagine di ogni core sono nella finestra.
pub fn window() -> bool {
    WINDOW.load(Ordering::Relaxed)
}

/// Il kernel non è nelle tabelle delle app.
pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Difetti di questa CPU.
pub fn vulnerable() -> Vuln {
    use core::arch::x86_64::{__cpuid, __cpuid_count};
    let l0 = __cpuid(0);
    let mut v = [0u8; 12];
    for (d, r) in v.chunks_exact_mut(4).zip([l0.ebx, l0.edx, l0.ecx]) {
        d.copy_from_slice(&r.to_le_bytes());
    }
    let edx7 = if l0.eax >= 7 { __cpuid_count(7, 0).edx } else { 0 };
    vuln::x86(&v, edx7, arch_caps())
}

/// `IA32_ARCH_CAPABILITIES`, 0 se la CPU non ce l'ha.
pub fn arch_caps() -> u64 {
    use core::arch::x86_64::{__cpuid, __cpuid_count};
    let edx7 = if __cpuid(0).eax >= 7 { __cpuid_count(7, 0).edx } else { 0 };
    if edx7 & vuln::HAS_ARCH_CAPS != 0 {
        let (lo, hi): (u32, u32);
        // SAFETY: la CPU dichiara il registro.
        unsafe { asm!("rdmsr", in("ecx") vuln::ARCH_CAPS_MSR, out("eax") lo, out("edx") hi, options(nomem, nostack)) };
        (hi as u64) << 32 | lo as u64
    } else {
        0
    }
}

/// NMI e guasti gravi, sullo stack del kernel apposito.
extern "C" fn grave(f: &mut Frame) {
    if f.vector == 2 && crate::unimem::on_nmi() {
        return;
    }
    // Non si può incolpare l'app che girava: guasto della macchina o del kernel.
    f.cs = KERNEL_CS as u64;
    idt::exception_entry(f);
}

/// Accende la protezione se la CPU ne ha bisogno. Dopo `linux::init` (che prepara la finestra) e prima dei
/// core secondari e delle app.
pub fn init() -> bool {
    // Quattro pagine a core: servono anche ai programmi Linux, su qualunque CPU (`linux.rs`).
    // SAFETY: solo indirizzi.
    let at = |c: usize| unsafe { addr_of!(CPU[c]) as u64 };
    let ok = (0..CPUS).all(|c| paging::window_add(FIRST + 4 + 4 * c, &[0, 1, 2, 3].map(|i| (at(c) + i * 4096, true))));
    WINDOW.store(ok, Ordering::SeqCst);
    if !vulnerable().meltdown {
        return true;
    }
    // SAFETY: un solo core; strutture solo di questo modulo.
    unsafe {
        if addr_of!(kp_end) as u64 - addr_of!(kp_code) as u64 > 4096 {
            return false;
        }
        (*addr_of_mut!(SH)).cr3 = paging::kernel_cr3();
        (*addr_of_mut!(SH)).handler[GRAVE] = grave as *const () as u64;
        // Condivise (sola lettura), codice, una pagina vuota.
        if !ok || !paging::window_add(FIRST, &[(addr_of!(SH) as u64, false), (addr_of!(IDT) as u64, false), (addr_of!(kp_code) as u64, false)]) {
            return false;
        }
    }
    ON.store(true, Ordering::SeqCst);
    sync();
    // Core 0: GDT e TSS restano nella pagina che ha già, vista dalla finestra (`linux::init`).
    cpu_init(0);
    true
}

/// Riallinea la IDT della finestra a quella del kernel: da `idt` a ogni gestore nuovo.
pub fn sync() {
    if !on() {
        return;
    }
    // SAFETY: si chiama all'avvio, prima che la sorgente dell'interrupt sia accesa.
    unsafe {
        let (t, sh) = (&mut (*addr_of_mut!(IDT)).0, &mut *addr_of_mut!(SH));
        for v in 0..NGATES {
            let h = idt::handler(v);
            sh.handler[v] = h;
            let ist = match v {
                2 => 2,
                8 | 18 => 3,
                _ => 0,
            };
            t[v] = if h == 0 { [0; 2] } else { idt::gate(CODE + v as u64 * 16, if v == 0x80 { 3 } else { 0 }, ist) };
        }
    }
}

/// Finestra di GDT e TSS del core `c` (1..), da caricare al posto di quelle normali.
pub fn head(c: usize) -> *mut Head {
    (CPU0 + c as u64 * PER_CPU) as *mut Head
}

/// Core che ha caricato la GDT a `base`, se sta nella finestra.
pub fn cpu_of(base: u64) -> Option<usize> {
    let c = base.checked_sub(CPU0)? / PER_CPU;
    (c < CPUS as u64).then_some(c as usize)
}

/// Pagina d'ingresso del core `c` (1..): la usa anche `linux.rs`, che non gira mai insieme a un'app sullo stesso core.
pub fn entry(c: usize) -> u64 {
    CPU0 + c as u64 * PER_CPU + 4096
}

/// Stack e IDT del core `c`, che chiama. Dopo che ha caricato GDT e TSS dalla finestra.
pub fn cpu_init(c: usize) {
    if !on() {
        return;
    }
    let base = CPU0 + c as u64 * PER_CPU;
    // SAFETY: ogni core tocca solo le proprie pagine.
    unsafe {
        let me = &mut (*addr_of_mut!(CPU))[c];
        me.nmi.0[0] = addr_of!(NMI[c]) as u64 + 8192;
        me.fault.0[0] = idt::fault_stack(c);
        idt::set_ist(2, base + 3 * 4096);
        idt::set_ist(3, base + 4 * 4096);
        idt::load_table(TABLE);
    }
}

/// Rimette la IDT della finestra (dopo un programma Linux). Falso se non è in uso.
pub fn load_idt() -> bool {
    if on() {
        idt::load_table(TABLE);
    }
    on()
}

/// Prepara questo core a far girare un'app: tabelle `cr3`, trappole sullo stack `ktop`. Torna la cima dello
/// stack d'ingresso, da lasciare a `to_user`.
pub fn arm(ktop: u64, cr3: u64) -> u64 {
    let c = idt::cpu();
    // SAFETY: pagina di questo core; nessuna app ci sta girando.
    unsafe {
        let e = &mut (*addr_of_mut!(CPU))[c].entry.0;
        e[0] = ktop;
        e[1] = cr3;
    }
    let top = entry(c) + 4096;
    idt::set_rsp0(top);
    top
}

/// Tutto ciò che la CPU può raggiungere con le tabelle `cr3`: (pagine dell'app, pagine del kernel). `None`
/// se tra quelle del kernel ce n'è una che non è della finestra.
pub fn audit(cr3: u64) -> Option<(usize, usize)> {
    let entry = |t: u64, i: u64| {
        // SAFETY: tabelle nel kernel, in identità.
        unsafe { *((t & 0x000F_FFFF_FFFF_F000) as *const u64).add(i as usize) }
    };
    let (mut user, mut kernel) = (0, 0);
    let own = paging::window_pages();
    for a in (0..512).map(|i| (i, entry(cr3, i))).filter(|(_, e)| e & 1 != 0) {
        for b in (0..512).map(|i| entry(a.1, i)).filter(|e| e & 1 != 0) {
            for c in (0..512).map(|i| entry(b, i)).filter(|e| e & 1 != 0) {
                if (b | c) & 0x80 != 0 {
                    return None; // pagine grandi: solo il kernel ne ha
                }
                for d in (0..512).map(|i| entry(c, i)).filter(|e| e & 1 != 0) {
                    if a.1 & b & c & d & 4 != 0 {
                        user += 1;
                    } else if a.0 == 510 && own.contains(&(d & 0x000F_FFFF_FFFF_F000)) {
                        kernel += 1;
                    } else {
                        return None;
                    }
                }
            }
        }
    }
    Some((user, kernel))
}
