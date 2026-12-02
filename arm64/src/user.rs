//! App in EL0 dietro la sandbox (docs/app-sandbox.md), come `x86/kernel/src/user.rs`:
//! - ogni app ha il suo TTBR0 (`mmu::app_space`): vede solo le sue pagine; il kernel è AP=00 e UXN;
//! - parla col monolite solo con `svc #0`: x8 = numero (`SYS_MSG`, `SYS_THREAD_END`),
//!   x0 = messaggio da 12 byte, x1 = risposta, esito in x0;
//! - più thread per app, quanti ne concede il monolite, sui core del dominio pesante;
//! - un guasto dell'app ferma solo l'app: le risorse tornano al sistema.
//! - prelazione (core 0): con `run_slice` il timer interrompe l'app in EL0 (`el0_irq`), il contesto
//!   si salva per (app, thread) e il turno dopo `user_resume` lo riprende. Con `run_thread` gli
//!   interrupt restano mascherati.

use core::arch::{asm, global_asm};
use core::ptr::{addr_of, addr_of_mut};
use core::sync::atomic::{AtomicBool, Ordering};

use haiku_mk::ledger::Res;
use haiku_mk::sandbox::AppManifest;
use haiku_mk::userland::{self, Monolith, Page, Space, EXITED, MAX_APPS, MAX_THREADS, PAGE, PAGES, SYS_MSG, SYS_THREAD_END, TEST_APP};

use crate::mmu::{self, USER_BASE};

static mut APAGES: [[Page; PAGES]; MAX_APPS] = [const { [const { Page::ZERO }; PAGES] }; MAX_APPS];
static mut TTBRS: [u64; MAX_APPS] = [0; MAX_APPS];
const KSTACK: usize = 16 * 1024;
/// Stack del kernel di un thread di app, allineato alla sua dimensione: dalla SP si trova la cima.
/// In cima: `[top-8]` SP salvato da `user_enter`, `[top-16]` app, `[top-24]` thread. Sotto, le trappole.
#[repr(C, align(16384))]
struct KStack([u8; KSTACK]);
static mut KSTACKS: [[KStack; MAX_THREADS]; MAX_APPS] = [const { [const { KStack([0; KSTACK]) }; MAX_THREADS] }; MAX_APPS];
static LOCK: AtomicBool = AtomicBool::new(false);
static mut MONO: Option<Monolith> = None;

/// Monolite sotto lucchetto: i thread delle app lo chiamano da più core.
fn with_mono<R>(f: impl FnOnce(&mut Monolith) -> R) -> R {
    while LOCK.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
        core::hint::spin_loop();
    }
    // SAFETY: accesso esclusivo grazie a LOCK; inizializzato in `selftest`.
    let r = f(unsafe { (*addr_of_mut!(MONO)).as_mut().expect("monolite") });
    LOCK.store(false, Ordering::Release);
    r
}

/// Memoria dell'app vista dal kernel. Va usata sotto LOCK o con l'app ferma.
fn space(app: u8) -> Space<'static> {
    // SAFETY: vedi sopra; `app < MAX_APPS` garantito dai chiamanti.
    Space { base: USER_BASE, pages: unsafe { &mut (*addr_of_mut!(APAGES))[app as usize] } }
}

global_asm!(
    // Salva i registri del kernel e la maschera degli interrupt (l'uscita passa da un'eccezione, che
    // la cambia) sullo stack del chiamante, la SP in [ktop-8] (ktop in x3), poi stack del thread.
    ".macro KSAVE",
    "stp x19, x20, [sp, #-16]!", "stp x21, x22, [sp, #-16]!", "stp x23, x24, [sp, #-16]!",
    "stp x25, x26, [sp, #-16]!", "stp x27, x28, [sp, #-16]!", "stp x29, x30, [sp, #-16]!",
    "mrs x5, daif", "stp x5, xzr, [sp, #-16]!",
    "mov x5, sp", "stur x5, [x3, #-8]",
    "sub x5, x3, #32", "mov sp, x5",
    ".endm",
    // user_enter(pc, sp, arg, ktop, spsr) -> esito: scende a EL0 con x0 = arg.
    ".global user_enter",
    "user_enter:",
    "KSAVE",
    "msr sp_el0, x1",
    "msr elr_el1, x0",
    "msr spsr_el1, x4",
    "mov x0, x2",
    ".irp r, 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30",
    "mov x\\r, xzr",
    ".endr",
    "eret",
    // user_resume(ctx, _, _, ktop) -> esito: riprende un thread interrotto dal suo contesto salvato.
    ".global user_resume",
    "user_resume:",
    "KSAVE",
    "ldr x2, [x0, #248]", "msr elr_el1, x2",
    "ldr x2, [x0, #256]", "msr spsr_el1, x2",
    "ldr x2, [x0, #264]", "msr sp_el0, x2",
    "ldp x2, x3, [x0, #16]", "ldp x4, x5, [x0, #32]", "ldp x6, x7, [x0, #48]",
    "ldp x8, x9, [x0, #64]", "ldp x10, x11, [x0, #80]", "ldp x12, x13, [x0, #96]",
    "ldp x14, x15, [x0, #112]", "ldp x16, x17, [x0, #128]", "ldp x18, x19, [x0, #144]",
    "ldp x20, x21, [x0, #160]", "ldp x22, x23, [x0, #176]", "ldp x24, x25, [x0, #192]",
    "ldp x26, x27, [x0, #208]", "ldp x28, x29, [x0, #224]", "ldr x30, [x0, #240]",
    "ldp x0, x1, [x0, #0]",
    "eret",
    // user_leave(esito): dallo stack del kernel del thread risale a [cima-8] e torna da `user_enter`.
    ".global user_leave",
    "user_leave:",
    "mov x1, sp", "orr x1, x1, #{mask}", "add x1, x1, #1", "ldur x1, [x1, #-8]", "mov sp, x1",
    "ldp x1, xzr, [sp], #16", "msr daif, x1",
    "ldp x29, x30, [sp], #16", "ldp x27, x28, [sp], #16", "ldp x25, x26, [sp], #16",
    "ldp x23, x24, [sp], #16", "ldp x21, x22, [sp], #16", "ldp x19, x20, [sp], #16",
    "ret",
    // Eccezione sincrona da EL0: salva x0..x30, Rust decide (chiamata o guasto), eret.
    ".global el0_sync",
    "el0_sync:",
    "sub sp, sp, #256",
    "stp x0, x1, [sp, #0]", "stp x2, x3, [sp, #16]", "stp x4, x5, [sp, #32]",
    "stp x6, x7, [sp, #48]", "stp x8, x9, [sp, #64]", "stp x10, x11, [sp, #80]",
    "stp x12, x13, [sp, #96]", "stp x14, x15, [sp, #112]", "stp x16, x17, [sp, #128]",
    "stp x18, x19, [sp, #144]", "stp x20, x21, [sp, #160]", "stp x22, x23, [sp, #176]",
    "stp x24, x25, [sp, #192]", "stp x26, x27, [sp, #208]", "stp x28, x29, [sp, #224]",
    "str x30, [sp, #240]",
    "mov x0, sp",
    "bl user_trap",
    "ldp x0, x1, [sp, #0]", "ldp x2, x3, [sp, #16]", "ldp x4, x5, [sp, #32]",
    "ldp x6, x7, [sp, #48]", "ldp x8, x9, [sp, #64]", "ldp x10, x11, [sp, #80]",
    "ldp x12, x13, [sp, #96]", "ldp x14, x15, [sp, #112]", "ldp x16, x17, [sp, #128]",
    "ldp x18, x19, [sp, #144]", "ldp x20, x21, [sp, #160]", "ldp x22, x23, [sp, #176]",
    "ldp x24, x25, [sp, #192]", "ldp x26, x27, [sp, #208]", "ldp x28, x29, [sp, #224]",
    "ldr x30, [sp, #240]",
    "add sp, sp, #256",
    "eret",
    // IRQ da EL0 (solo con `run_slice`): salva x0..x30, ELR, SPSR, SP_EL0; Rust decide se riprendere.
    ".global el0_irq",
    "el0_irq:",
    "sub sp, sp, #272",
    "stp x0, x1, [sp, #0]", "stp x2, x3, [sp, #16]", "stp x4, x5, [sp, #32]",
    "stp x6, x7, [sp, #48]", "stp x8, x9, [sp, #64]", "stp x10, x11, [sp, #80]",
    "stp x12, x13, [sp, #96]", "stp x14, x15, [sp, #112]", "stp x16, x17, [sp, #128]",
    "stp x18, x19, [sp, #144]", "stp x20, x21, [sp, #160]", "stp x22, x23, [sp, #176]",
    "stp x24, x25, [sp, #192]", "stp x26, x27, [sp, #208]", "stp x28, x29, [sp, #224]",
    "mrs x0, elr_el1", "stp x30, x0, [sp, #240]",
    "mrs x0, spsr_el1", "mrs x1, sp_el0", "stp x0, x1, [sp, #256]",
    "mov x0, sp",
    "bl user_irq",
    "ldp x0, x1, [sp, #256]", "msr spsr_el1, x0", "msr sp_el0, x1",
    "ldp x30, x0, [sp, #240]", "msr elr_el1, x0",
    "ldp x0, x1, [sp, #0]", "ldp x2, x3, [sp, #16]", "ldp x4, x5, [sp, #32]",
    "ldp x6, x7, [sp, #48]", "ldp x8, x9, [sp, #64]", "ldp x10, x11, [sp, #80]",
    "ldp x12, x13, [sp, #96]", "ldp x14, x15, [sp, #112]", "ldp x16, x17, [sp, #128]",
    "ldp x18, x19, [sp, #144]", "ldp x20, x21, [sp, #160]", "ldp x22, x23, [sp, #176]",
    "ldp x24, x25, [sp, #192]", "ldp x26, x27, [sp, #208]", "ldp x28, x29, [sp, #224]",
    "add sp, sp, #272",
    "eret",
    mask = const KSTACK - 1,
);

// App di prova, codice indipendente dalla posizione. Dati a USER_BASE + 0x1000 = 0x8000_1000.
global_asm!(
    ".section .rodata",
    ".balign 4",
    // Chiede 4 thread, 40% GPU, 1 MB RAM; poi esce.
    ".global app_good", ".global app_good_end",
    "app_good:",
    "adr x0, 1f", "mov x1, #0x1000", "movk x1, #0x8000, lsl #16", "mov x8, #0", "svc #0",
    "adr x0, 2f", "mov x1, #0x1010", "movk x1, #0x8000, lsl #16", "mov x8, #0", "svc #0",
    "brk #1",
    "1: .byte 1, 4, 0, 40, 0x00, 0x04, 0, 0, 0, 0, 0, 0",
    "2: .byte 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0",
    ".balign 4",
    "app_good_end:",
    // Prova a leggere il kernel (0x4020_0000): abort dati da EL0.
    ".global app_peek", ".global app_peek_end",
    "app_peek:",
    "mov x2, #0x40200000", "ldr x3, [x2]", "brk #1",
    "app_peek_end:",
    // Registro di sistema da EL0: istruzione non permessa.
    ".global app_priv", ".global app_priv_end",
    "app_priv:",
    "mrs x0, sctlr_el1", "brk #1",
    "app_priv_end:",
    // Passa al kernel un suo puntatore: rifiutato senza leggerlo. Salva l'esito, esce.
    ".global app_badptr", ".global app_badptr_end",
    "app_badptr:",
    "mov x0, #0x40200000", "mov x1, #0x1000", "movk x1, #0x8000, lsl #16", "mov x8, #0", "svc #0",
    "mov x2, #0x1020", "movk x2, #0x8000, lsl #16", "str x0, [x2]",
    "adr x0, 2f", "mov x1, #0x1010", "movk x1, #0x8000, lsl #16", "mov x8, #0", "svc #0",
    "brk #1",
    "2: .byte 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0",
    ".balign 4",
    "app_badptr_end:",
    // App a più thread. Principale (offset 0): chiede 4 thread e 1 MB, poi finisce il suo thread.
    // Lavoratore (offset 0x200, x0 = indice t): somma splitmix64 su 65536 numeri da t*65536,
    // scrive il risultato a dati + 0x100 + 8t, finisce il thread.
    ".balign 512",
    ".global app_par", ".global app_par_end",
    "app_par:",
    "adr x0, 1f", "mov x1, #0x1000", "movk x1, #0x8000, lsl #16", "mov x8, #0", "svc #0",
    "mov x8, #1", "svc #0",
    "brk #1",
    "1: .byte 1, 4, 0, 0, 0x00, 0x04, 0, 0, 0, 0, 0, 0",
    ".balign 512",
    "mov x9, x0",
    "lsl x10, x0, #16",
    "add x11, x10, #0x10000",
    "mov x12, #0",
    "movz x13, #0x7C15", "movk x13, #0x7F4A, lsl #16", "movk x13, #0x79B9, lsl #32", "movk x13, #0x9E37, lsl #48",
    "movz x15, #0xE5B9", "movk x15, #0x1CE4, lsl #16", "movk x15, #0x476D, lsl #32", "movk x15, #0xBF58, lsl #48",
    "movz x16, #0x11EB", "movk x16, #0x1331, lsl #16", "movk x16, #0x49BB, lsl #32", "movk x16, #0x94D0, lsl #48",
    "2:",
    "add x14, x10, x13",
    "eor x14, x14, x14, lsr #30", "mul x14, x14, x15",
    "eor x14, x14, x14, lsr #27", "mul x14, x14, x16",
    "eor x14, x14, x14, lsr #31",
    "add x12, x12, x14",
    "add x10, x10, #1", "cmp x10, x11", "b.lo 2b",
    "mov x1, #0x1100", "movk x1, #0x8000, lsl #16", "str x12, [x1, x9, lsl #3]",
    "mov x8, #1", "svc #0",
    "brk #1",
    "app_par_end:",
    // Gira per sempre contando in dati + 0: si ferma solo col timer.
    ".global app_spin", ".global app_spin_end",
    "app_spin:",
    "mov x1, #0x1000", "movk x1, #0x8000, lsl #16",
    "3: ldr x2, [x1]", "add x2, x2, #1", "str x2, [x1]", "b 3b",
    "app_spin_end:",
    ".text",
);

/// Offset dell'ingresso dei lavoratori in `app_par`.
const WORKER: u64 = 0x200;

extern "C" {
    fn user_enter(pc: u64, sp: u64, arg: u64, ktop: u64, spsr: u64) -> u64;
    fn user_resume(ctx: *const Frame, _: u64, _: u64, ktop: u64) -> u64;
    fn user_leave(code: u64) -> !;
    static app_good: u8;
    static app_good_end: u8;
    static app_peek: u8;
    static app_peek_end: u8;
    static app_priv: u8;
    static app_priv_end: u8;
    static app_badptr: u8;
    static app_badptr_end: u8;
    static app_par: u8;
    static app_par_end: u8;
    static app_spin: u8;
    static app_spin_end: u8;
}

/// Registri di un thread interrotto, nell'ordine di `el0_irq`: x0..x30, ELR, SPSR, SP_EL0.
type Frame = [u64; 34];
static mut CTX: [[Option<Frame>; MAX_THREADS]; MAX_APPS] = [[None; MAX_THREADS]; MAX_APPS];
/// Esito di `run_slice`: il thread ha finito il suo turno e va ripreso.
pub const PREEMPTED: u64 = u64::MAX - 1;
static mut PREEMPTIONS: u32 = 0;
/// SPSR per EL0: DAIF tutti mascherati (`run_thread`) o IRQ aperti (`run_slice`).
const SPSR_MASKED: u64 = 0x3c0;
const SPSR_IRQ: u64 = 0x340;

/// (app, thread) in corso, scritti da `enter` in cima al suo stack del kernel.
fn current() -> (u8, usize) {
    let sp: u64;
    // SAFETY: si chiama solo da trappole di EL0, sullo stack del kernel del thread.
    unsafe {
        asm!("mov {}, sp", out(reg) sp, options(nomem, nostack));
        let top = (sp | (KSTACK as u64 - 1)) + 1;
        (*((top - 16) as *const u64) as u8, *((top - 24) as *const u64) as usize)
    }
}

/// IRQ arrivato mentre l'app girava in un turno: col tick del timer il turno finisce.
#[no_mangle]
extern "C" fn user_irq(f: *const Frame) {
    if crate::irq_handler() != crate::timer::IRQ {
        return;
    }
    let (app, t) = current();
    // SAFETY: core 0, `f` è il frame di `el0_irq`; si torna in `run_slice`.
    unsafe {
        (*addr_of_mut!(CTX))[app as usize][t] = Some(*f);
        *addr_of_mut!(PREEMPTIONS) += 1;
        user_leave(PREEMPTED)
    }
}

/// Eccezione da EL0. `regs` = x0..x30 salvati: per `svc` si scrive l'esito in x0 e si torna all'app.
#[no_mangle]
extern "C" fn user_trap(regs: *mut u64) {
    let (esr, elr, far): (u64, u64, u64);
    // SAFETY: lettura di registri di sistema.
    unsafe {
        asm!("mrs {}, esr_el1", out(reg) esr);
        asm!("mrs {}, elr_el1", out(reg) elr);
        asm!("mrs {}, far_el1", out(reg) far);
    }
    let ec = (esr >> 26) & 0x3f;
    let app = current().0;
    if ec == 0x15 {
        // SAFETY: `regs` punta al frame salvato da `el0_sync`.
        let (nr, msg, reply) = unsafe { (*regs.add(8), *regs, *regs.add(1)) };
        let (r, exited) = match nr {
            SYS_THREAD_END => (EXITED, true),
            SYS_MSG => with_mono(|m| m.call(app, &mut space(app), msg, reply)),
            _ => (userland::EFAULT, false),
        };
        if exited {
            // SAFETY: `user_enter` ha salvato lo stato del kernel in cima a questo stack.
            unsafe { user_leave(EXITED) };
        }
        // SAFETY: come sopra.
        unsafe { *regs = r };
        return;
    }
    with_mono(|m| m.fault(app));
    crate::puts("[sandbox] app fermata: EC ");
    crate::put_hex(ec);
    crate::puts(" elr=");
    crate::put_hex(elr);
    if ec == 0x24 {
        crate::puts(" indirizzo=");
        crate::put_hex(far);
    }
    crate::puts("\n");
    // SAFETY: si arriva qui solo da EL0, quindi dopo `user_enter`.
    unsafe { user_leave(1 + ec) }
}

/// Porta il thread `t` dell'app in EL0 (TTBR0 dell'app): riprende il contesto salvato, se c'è,
/// altrimenti parte da `pc`.
fn enter(app: u8, t: usize, pc: u64, spsr: u64) -> u64 {
    let (a, t) = (app as usize, t.min(MAX_THREADS - 1));
    // SAFETY: stack e tabelle dell'app; ogni (app, thread) gira su un solo core alla volta.
    unsafe {
        let top = addr_of!((*addr_of!(KSTACKS))[a][t]) as u64 + KSTACK as u64;
        *((top - 16) as *mut u64) = app as u64;
        *((top - 24) as *mut u64) = t as u64;
        mmu::switch((*addr_of!(TTBRS))[a]);
        let r = match (*addr_of_mut!(CTX))[a][t].take() {
            Some(ctx) => user_resume(&ctx, 0, 0, top),
            None => user_enter(pc, space(app).stack_top(t), t as u64, top, spsr),
        };
        mmu::switch(mmu::kernel_ttbr());
        r
    }
}

/// Esegue il thread `t` dell'app `app` da `pc` fino alla fine o al guasto, interrupt mascherati.
pub fn run_thread(app: u8, t: usize, pc: u64) -> u64 {
    enter(app, t, pc, SPSR_MASKED)
}

/// Un turno del thread (core 0): fino al prossimo tick del timer, poi `PREEMPTED`; il turno dopo
/// riprende da dove era. Esito: `EXITED`, guasto (`1 + EC`) o `PREEMPTED`.
pub fn run_slice(app: u8, t: usize, pc: u64) -> u64 {
    enter(app, t, pc, SPSR_IRQ)
}

/// Ferma l'app: thread interrotti dimenticati, quote restituite.
fn kill(app: u8) {
    // SAFETY: l'app non gira.
    unsafe { (*addr_of_mut!(CTX))[app as usize] = [None; MAX_THREADS] };
    with_mono(|m| m.fault(app));
}

/// Prelazione: due app che non finiscono mai, a turni sul core 0, interrupt del kernel attivi.
/// Restituisce i turni chiusi dal timer.
pub fn preempt_selftest() -> Option<u32> {
    const A: u8 = 1;
    const B: u8 = 3;
    const ROUNDS: u32 = 10;
    // SAFETY: simboli dell'app definiti sopra.
    let code = unsafe { (&app_spin, &app_spin_end) };
    if !load(A, &TEST_APP, code) || !load(B, &TEST_APP, code) {
        return None;
    }
    // SAFETY: lettura del contatore.
    let before = unsafe { *addr_of!(PREEMPTIONS) };
    let mut ok = true;
    for _ in 0..ROUNDS {
        for app in [A, B] {
            ok &= run_slice(app, 0, USER_BASE) == PREEMPTED;
        }
    }
    let count = |app| userland::data_u64(&mut space(app), 0);
    ok &= count(A) > 0 && count(B) > 0;
    kill(A);
    kill(B);
    // SAFETY: come sopra.
    let turns = unsafe { *addr_of!(PREEMPTIONS) } - before;
    (ok && turns == 2 * ROUNDS && with_mono(|m| m.idle())).then_some(turns)
}

/// Carica il programma nell'app `app`, prepara il suo spazio e la avvia col minimo.
fn load(app: u8, m: &AppManifest, code: (&u8, &u8)) -> bool {
    let len = code.1 as *const u8 as usize - code.0 as *const u8 as usize;
    // SAFETY: intervallo tra due etichette dello stesso blocco.
    space(app).load(unsafe { core::slice::from_raw_parts(code.0, len) }, &[0x20, 0x00, 0x20, 0xd4]); // brk #1
    let mut pa = [0u64; PAGES];
    for (i, p) in pa.iter_mut().enumerate() {
        // SAFETY: indirizzo di una statica del kernel (identità fisico = virtuale).
        *p = unsafe { addr_of!((*addr_of!(APAGES))[app as usize][i]) as u64 };
    }
    mmu::sync_icache(pa[0], PAGE as u64);
    let Some(ttbr) = mmu::app_space(app as usize, &pa) else { return false };
    // SAFETY: l'app non gira mentre si scrive il suo TTBR0.
    unsafe { (*addr_of_mut!(TTBRS))[app as usize] = ttbr };
    with_mono(|mono| mono.launch(app, m))
}

fn run(code: (&u8, &u8)) -> Option<u64> {
    load(userland::APP, &TEST_APP, code).then(|| run_thread(userland::APP, 0, USER_BASE))
}

const PAR_APP: AppManifest = AppManifest {
    name: "prova-thread",
    caps: haiku_caps::Caps::INPUT,
    min: Res { cpu_threads: 0, gpu_pct: 0, ram_kb: 64, vram_kb: 0 },
    max: Res { cpu_threads: MAX_THREADS as u16, gpu_pct: 0, ram_kb: 4096, vram_kb: 0 },
};
const PAR: u8 = 2;

fn worker_job(t: usize) -> usize {
    run_thread(PAR, t, USER_BASE + WORKER) as usize
}

/// App a più thread sui core del dominio pesante, quanti ne concede il monolite (almeno 1).
/// Restituisce (thread, maschera dei core), se i risultati tornano.
fn parallel(online: usize) -> Option<(usize, u32)> {
    use crate::smp::POOL;
    use haiku_sched::{cores::pick, governor::split};
    // SAFETY: simboli dell'app definiti sopra.
    let code = unsafe { (&app_par, &app_par_end) };
    if !load(PAR, &PAR_APP, code) || run_thread(PAR, 0, USER_BASE) != EXITED {
        return None;
    }
    let n = (with_mono(|m| m.grant(PAR))?.cpu_threads as usize).clamp(1, MAX_THREADS);
    let mask = pick(&split(online).1, online, n);
    let mut cores = [0usize; MAX_THREADS];
    let mut it = (0..32).filter(|b| mask & (1 << b) != 0);
    for c in cores.iter_mut().take(n) {
        *c = it.next().unwrap_or(0); // senza core liberi: core 0
    }
    for (t, &c) in cores.iter().enumerate().take(n).filter(|&(_, &c)| c != 0) {
        while !POOL.submit(c, worker_job, t) {}
    }
    // SAFETY: sveglia i core in `wfe`.
    unsafe { asm!("dsb ish", "sev", options(nostack)) };
    let mut ok = true;
    for (t, &c) in cores.iter().enumerate().take(n) {
        let r = if c == 0 {
            worker_job(t)
        } else {
            loop {
                if let Some(v) = POOL.take(c) {
                    break v;
                }
                core::hint::spin_loop();
            }
        };
        ok &= r as u64 == EXITED;
    }
    let mut sp = space(PAR);
    ok &= (0..n as u64).all(|t| userland::data_u64(&mut sp, userland::WORK_OFF + 8 * t) == userland::work(t));
    with_mono(|m| m.fault(PAR)); // fine dell'app: quote restituite
    (ok && with_mono(|m| m.idle())).then_some((n, mask))
}

/// Prova all'avvio: quattro app in EL0, poi un'app a più thread. Dopo `mmu::enable` e `smp::start`.
/// Restituisce l'esito, i thread e la maschera dei core.
pub fn selftest(total: Res) -> (bool, usize, u32) {
    // SAFETY: un solo core, prima di qualsiasi app.
    unsafe { *addr_of_mut!(MONO) = Some(Monolith::new(total)) };
    // SAFETY: simboli delle app di prova definiti sopra.
    let (good, peek, privileged, bad) = unsafe {
        ((&app_good, &app_good_end), (&app_peek, &app_peek_end), (&app_priv, &app_priv_end), (&app_badptr, &app_badptr_end))
    };
    let idle = || with_mono(|m| m.idle());
    let ok_good = run(good) == Some(EXITED) && userland::good_reply(&mut space(userland::APP)) && idle();
    let ok_peek = run(peek) == Some(1 + 0x24) && idle(); // abort dati da EL0
    let ok_priv = run(privileged) == Some(1 + 0x00) && idle(); // istruzione non permessa
    let ok_bad = run(bad) == Some(EXITED) && userland::data_u64(&mut space(userland::APP), 0x20) == userland::EFAULT;
    let par = parallel(total.cpu_threads as usize);
    let (n, mask) = par.unwrap_or((0, 0));
    (ok_good && ok_peek && ok_priv && ok_bad && par.is_some(), n, mask)
}

/// Prima app fuori dal kernel (`apps/ciao`, `apps/build.sh`): ELF64 caricato nel suo spazio.
static CIAO: &[u8] = include_bytes!("../../apps/bin/ciao-aarch64.elf");

/// Carica `apps/ciao` dal file ELF, la esegue in EL0, controlla la sua pagina dati e la sua
/// finestra (stampata sul seriale).
pub fn elf_selftest() -> bool {
    use userland::APP;
    // SAFETY: simbolo dell'app; programma vuoto, poi sostituito dal file ELF.
    if !load(APP, &TEST_APP, unsafe { (&app_spin, &app_spin) }) {
        return false;
    }
    let Some(entry) = space(APP).load_elf(CIAO, haiku_elfload::EM_AARCH64, &[0x20, 0x00, 0x20, 0xd4]) else {
        return false;
    };
    // SAFETY: indirizzo della pagina del codice (identità fisico = virtuale).
    mmu::sync_icache(unsafe { addr_of!((*addr_of!(APAGES))[APP as usize][0]) as u64 }, PAGE as u64);
    let ok = run_thread(APP, 0, entry) == EXITED && with_mono(|m| userland::ciao_ok(m, APP, &mut space(APP)) && m.idle());
    if ok {
        // Finestra disegnata dall'app, una riga ogni due: '#' testo, '.' bordo.
        with_mono(|m| {
            for row in m.win.0[APP as usize].chunks(userland::WIN_W).step_by(2) {
                let mut line = [b' '; userland::WIN_W + 1];
                for (c, &p) in line.iter_mut().zip(row) {
                    *c = b" #."[p.min(2) as usize];
                }
                line[userland::WIN_W] = b'\n';
                crate::puts(core::str::from_utf8(&line).unwrap_or(""));
            }
        });
    }
    ok
}
