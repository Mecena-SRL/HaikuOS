//! App in EL0 dietro la sandbox (docs/app-sandbox.md), come `x86/kernel/src/user.rs`:
//! - ogni app ha il suo TTBR0 (`mmu::app_space`): vede solo le sue pagine; il kernel è AP=00 e UXN;
//! - parla col monolite solo con `svc #0`: x8 = numero (`SYS_MSG`, `SYS_THREAD_END`),
//!   x0 = messaggio da 12 byte, x1 = risposta, esito in x0;
//! - più thread per app, quanti ne concede il monolite, sui core del dominio pesante;
//! - un guasto o un'uscita chiudono l'app intera: gli altri thread si fermano alla prossima trappola
//!   o tick, e pagine, tabelle e quote tornano al sistema solo a zero thread vivi (`userland::Life`);
//! - il timer interrompe l'app in EL0 su ogni core (`el0_irq`): il contesto completo, registri
//!   vettoriali compresi, si salva per (app, thread) e `user_resume` lo riprende; nessuna app tiene
//!   un core per sempre. Ogni ingresso in EL0 parte coi registri a zero.

use core::arch::{asm, global_asm};
use core::ptr::{addr_of, addr_of_mut};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use haiku_mk::ledger::Res;
use haiku_mk::sandbox::AppManifest;
use haiku_mk::userland::{self, Life, Monolith, Page, Space, EXITED, KILLED, MAX_APPS, MAX_THREADS, PAGE, PAGES, SYS_MSG, SYS_THREAD_END, TEST_APP};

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
static mut MONO: core::mem::MaybeUninit<Monolith> = core::mem::MaybeUninit::uninit();
static MONO_READY: AtomicBool = AtomicBool::new(false);

/// Monolite sotto lucchetto: i thread delle app lo chiamano da più core.
fn with_mono<R>(f: impl FnOnce(&mut Monolith) -> R) -> R {
    while LOCK.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
        core::hint::spin_loop();
    }
    // SAFETY: accesso esclusivo grazie a LOCK; inizializzato in `selftest`.
    let r = {
        assert!(MONO_READY.load(Ordering::Acquire), "monolite");
        // SAFETY: inizializzato da `Monolith::init_at` (MONO_READY).
        f(unsafe { (*addr_of_mut!(MONO)).assume_init_mut() })
    };
    LOCK.store(false, Ordering::Release);
    r
}

/// Memoria dell'app vista dal kernel. Va usata sotto LOCK o con l'app ferma.
fn space(app: u8) -> Space<'static> {
    // SAFETY: vedi sopra; `app < MAX_APPS` garantito dai chiamanti.
    let (pages, (code, data)) = unsafe { (&mut (*addr_of_mut!(APAGES))[app as usize], (*addr_of!(LAYOUT))[app as usize]) };
    Space { base: BASES[app as usize].load(Ordering::Relaxed), pages, code, data, zeroed: false }
}

/// Pagine di codice e di dati di ogni app, dentro le `PAGES` della sua statica.
static mut LAYOUT: [(usize, usize); MAX_APPS] = [(userland::CODE_PAGES, userland::DATA_PAGES); MAX_APPS];

global_asm!(
    // Salva i registri del kernel (x19..x30 e d8..d15, da preservare per l'ABI) e la maschera degli
    // interrupt (l'uscita passa da un'eccezione, che la cambia) sullo stack del chiamante, la SP in
    // [ktop-8] (ktop in x3), poi passa allo stack del thread.
    ".macro KSAVE",
    "stp x19, x20, [sp, #-16]!", "stp x21, x22, [sp, #-16]!", "stp x23, x24, [sp, #-16]!",
    "stp x25, x26, [sp, #-16]!", "stp x27, x28, [sp, #-16]!", "stp x29, x30, [sp, #-16]!",
    "stp d8, d9, [sp, #-16]!", "stp d10, d11, [sp, #-16]!", "stp d12, d13, [sp, #-16]!", "stp d14, d15, [sp, #-16]!",
    "mrs x5, daif", "stp x5, xzr, [sp, #-16]!",
    "mov x5, sp", "stur x5, [x3, #-8]",
    "sub x5, x3, #32", "mov sp, x5",
    ".endm",
    // Contesto completo dell'app (`Frame`, 800 byte): x0..x30, ELR, SPSR, SP_EL0, FPCR, FPSR, q0..q31.
    // Salvato a ogni ingresso da EL0: il kernel usa NEON e i suoi valori non devono arrivare all'app.
    ".macro USAVE",
    "sub sp, sp, #800",
    "stp x0, x1, [sp, #0]", "stp x2, x3, [sp, #16]", "stp x4, x5, [sp, #32]",
    "stp x6, x7, [sp, #48]", "stp x8, x9, [sp, #64]", "stp x10, x11, [sp, #80]",
    "stp x12, x13, [sp, #96]", "stp x14, x15, [sp, #112]", "stp x16, x17, [sp, #128]",
    "stp x18, x19, [sp, #144]", "stp x20, x21, [sp, #160]", "stp x22, x23, [sp, #176]",
    "stp x24, x25, [sp, #192]", "stp x26, x27, [sp, #208]", "stp x28, x29, [sp, #224]",
    "mrs x0, elr_el1", "stp x30, x0, [sp, #240]",
    "mrs x0, spsr_el1", "mrs x1, sp_el0", "stp x0, x1, [sp, #256]",
    "mrs x0, fpcr", "mrs x1, fpsr", "stp x0, x1, [sp, #272]",
    "stp q0, q1, [sp, #288]", "stp q2, q3, [sp, #320]", "stp q4, q5, [sp, #352]", "stp q6, q7, [sp, #384]",
    "stp q8, q9, [sp, #416]", "stp q10, q11, [sp, #448]", "stp q12, q13, [sp, #480]", "stp q14, q15, [sp, #512]",
    "stp q16, q17, [sp, #544]", "stp q18, q19, [sp, #576]", "stp q20, q21, [sp, #608]", "stp q22, q23, [sp, #640]",
    "stp q24, q25, [sp, #672]", "stp q26, q27, [sp, #704]", "stp q28, q29, [sp, #736]", "stp q30, q31, [sp, #768]",
    ".endm",
    // Ricarica il contesto da \b (sp o x0), x0 e x1 per ultimi.
    ".macro ULOAD b",
    "ldp x2, x3, [\\b, #248]", "msr elr_el1, x2", "msr spsr_el1, x3",
    "ldp x2, x3, [\\b, #264]", "msr sp_el0, x2", "msr fpcr, x3",
    "ldr x2, [\\b, #280]", "msr fpsr, x2",
    "ldp q0, q1, [\\b, #288]", "ldp q2, q3, [\\b, #320]", "ldp q4, q5, [\\b, #352]", "ldp q6, q7, [\\b, #384]",
    "ldp q8, q9, [\\b, #416]", "ldp q10, q11, [\\b, #448]", "ldp q12, q13, [\\b, #480]", "ldp q14, q15, [\\b, #512]",
    "ldp q16, q17, [\\b, #544]", "ldp q18, q19, [\\b, #576]", "ldp q20, q21, [\\b, #608]", "ldp q22, q23, [\\b, #640]",
    "ldp q24, q25, [\\b, #672]", "ldp q26, q27, [\\b, #704]", "ldp q28, q29, [\\b, #736]", "ldp q30, q31, [\\b, #768]",
    "ldp x2, x3, [\\b, #16]", "ldp x4, x5, [\\b, #32]", "ldp x6, x7, [\\b, #48]",
    "ldp x8, x9, [\\b, #64]", "ldp x10, x11, [\\b, #80]", "ldp x12, x13, [\\b, #96]",
    "ldp x14, x15, [\\b, #112]", "ldp x16, x17, [\\b, #128]", "ldp x18, x19, [\\b, #144]",
    "ldp x20, x21, [\\b, #160]", "ldp x22, x23, [\\b, #176]", "ldp x24, x25, [\\b, #192]",
    "ldp x26, x27, [\\b, #208]", "ldp x28, x29, [\\b, #224]", "ldr x30, [\\b, #240]",
    "ldp x0, x1, [\\b, #0]",
    ".endm",
    // user_enter(pc, sp, arg, ktop, spsr) -> esito: scende a EL0 con x0 = arg, tutto il resto a zero
    // (registri generali, vettoriali, FPCR, FPSR): niente valori del kernel o di altre app.
    ".global user_enter",
    "user_enter:",
    "KSAVE",
    "msr sp_el0, x1",
    "msr elr_el1, x0",
    "msr spsr_el1, x4",
    "msr fpcr, xzr", "msr fpsr, xzr",
    ".irp r, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31",
    "movi v\\r\\().2d, #0",
    ".endr",
    "mov x0, x2",
    ".irp r, 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30",
    "mov x\\r, xzr",
    ".endr",
    "eret",
    // user_resume(ctx, _, _, ktop) -> esito: riprende un thread interrotto dal suo contesto salvato.
    ".global user_resume",
    "user_resume:",
    "KSAVE",
    "ULOAD x0",
    "eret",
    // user_leave(esito): dallo stack del kernel del thread risale a [cima-8] e torna da `user_enter`.
    ".global user_leave",
    "user_leave:",
    "mov x1, sp", "orr x1, x1, #{mask}", "add x1, x1, #1", "ldur x1, [x1, #-8]", "mov sp, x1",
    "ldp x1, xzr, [sp], #16", "msr daif, x1",
    "msr fpcr, xzr", // il kernel riparte con l'arrotondamento di sempre, non con quello dell'app
    "ldp d14, d15, [sp], #16", "ldp d12, d13, [sp], #16", "ldp d10, d11, [sp], #16", "ldp d8, d9, [sp], #16",
    "ldp x29, x30, [sp], #16", "ldp x27, x28, [sp], #16", "ldp x25, x26, [sp], #16",
    "ldp x23, x24, [sp], #16", "ldp x21, x22, [sp], #16", "ldp x19, x20, [sp], #16",
    "ret",
    // Eccezione sincrona da EL0: salva il contesto, Rust decide (chiamata o guasto), eret.
    ".global el0_sync",
    "el0_sync:",
    "USAVE",
    "mov x0, sp",
    "bl user_trap",
    "ULOAD sp",
    "add sp, sp, #800",
    "eret",
    // IRQ da EL0: salva il contesto; Rust riprende l'app o la ferma a fine turno.
    ".global el0_irq",
    "el0_irq:",
    "USAVE",
    "mov x0, sp",
    "bl user_irq",
    "ULOAD sp",
    "add sp, sp, #800",
    "eret",
    mask = const KSTACK - 1,
);

// App di prova, codice indipendente dalla posizione. Dati a USER_BASE + 0x4000 = 0x8000_4000.
global_asm!(
    ".section .rodata",
    ".balign 4",
    // Chiede 4 thread, 40% GPU, 1 MB RAM; poi esce.
    ".global app_good", ".global app_good_end",
    "app_good:",
    "adr x0, 1f", "mov x1, #0x4000", "movk x1, #0x8000, lsl #16", "movk x1, #0x60, lsl #32", "mov x8, #0", "svc #0",
    "adr x0, 2f", "mov x1, #0x4010", "movk x1, #0x8000, lsl #16", "movk x1, #0x60, lsl #32", "mov x8, #0", "svc #0",
    "brk #1",
    "1: .byte 1, 4, 0, 40, 0x00, 0x04, 0, 0, 0, 0, 0, 0",
    "2: .byte 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0",
    ".balign 4",
    "app_good_end:",
    // Prova a leggere il kernel, all'indirizzo dov'è davvero (rilocato): abort dati da EL0.
    ".balign 8",
    ".global app_peek", ".global app_peek_end",
    "app_peek:",
    "ldr x2, 1f", "ldr x3, [x2]", "brk #1",
    ".balign 8", "1: .quad __image_start",
    "app_peek_end:",
    // Registro di sistema da EL0: istruzione non permessa.
    ".global app_priv", ".global app_priv_end",
    "app_priv:",
    "mrs x0, sctlr_el1", "brk #1",
    "app_priv_end:",
    // Passa al kernel un suo puntatore: rifiutato senza leggerlo. Salva l'esito, esce.
    ".balign 8",
    ".global app_badptr", ".global app_badptr_end",
    "app_badptr:",
    "ldr x0, 3f", "mov x1, #0x4000", "movk x1, #0x8000, lsl #16", "movk x1, #0x60, lsl #32", "mov x8, #0", "svc #0",
    "mov x2, #0x4020", "movk x2, #0x8000, lsl #16", "movk x2, #0x60, lsl #32", "str x0, [x2]",
    "adr x0, 2f", "mov x1, #0x4010", "movk x1, #0x8000, lsl #16", "movk x1, #0x60, lsl #32", "mov x8, #0", "svc #0",
    "brk #1",
    "2: .byte 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0",
    ".balign 8", "3: .quad __image_start",
    "app_badptr_end:",
    // App a più thread. Principale (offset 0): chiede 4 thread e 1 MB, poi finisce il suo thread.
    // Lavoratore (offset 0x200, x0 = indice t): somma splitmix64 su 65536 numeri da t*65536,
    // scrive il risultato a dati + 0x100 + 8t, finisce il thread.
    ".balign 512",
    ".global app_par", ".global app_par_end",
    "app_par:",
    "adr x0, 1f", "mov x1, #0x4000", "movk x1, #0x8000, lsl #16", "movk x1, #0x60, lsl #32", "mov x8, #0", "svc #0",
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
    "mov x1, #0x4100", "movk x1, #0x8000, lsl #16", "movk x1, #0x60, lsl #32", "str x12, [x1, x9, lsl #3]",
    "mov x8, #1", "svc #0",
    "brk #1",
    "app_par_end:",
    // Ogni thread conta senza fine in un registro e copia il conto in dati + 8*t: un contesto perso
    // nel passaggio tra due core farebbe ripartire il conto da zero.
    ".global app_count", ".global app_count_end",
    "app_count:",
    "mov x1, #0x4000", "movk x1, #0x8000, lsl #16", "movk x1, #0x60, lsl #32", "add x1, x1, x0, lsl #3", "mov x2, #0",
    "3: add x2, x2, #1", "str x2, [x1]", "b 3b",
    "app_count_end:",
    // Gira per sempre contando in dati + 0: si ferma solo col timer.
    ".global app_spin", ".global app_spin_end",
    "app_spin:",
    "mov x1, #0x4000", "movk x1, #0x8000, lsl #16", "movk x1, #0x60, lsl #32",
    "3: ldr x2, [x1]", "add x2, x2, #1", "str x2, [x1]", "b 3b",
    "app_spin_end:",
    // Controlla di partire pulita: OR di x1..x30, v0..v31, FPSR e FPCR in dati + 0 (deve essere 0),
    // poi 1 in dati + 8; finisce il thread.
    ".global app_vec", ".global app_vec_end",
    "app_vec:",
    ".irp r, 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30",
    "orr x0, x0, x\\r",
    ".endr",
    ".irp r, 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31",
    "orr v0.16b, v0.16b, v\\r\\().16b",
    ".endr",
    "umov x1, v0.d[0]", "umov x2, v0.d[1]", "orr x0, x0, x1", "orr x0, x0, x2",
    "mrs x1, fpsr", "mrs x2, fpcr", "orr x0, x0, x1", "orr x0, x0, x2",
    "mov x1, #0x4000", "movk x1, #0x8000, lsl #16", "movk x1, #0x60, lsl #32", "mov x2, #1", "stp x0, x2, [x1]",
    "mov x8, #1", "svc #0",
    "app_vec_end:",
    // CFI: firma l'indirizzo di ritorno (paciasp = hint #25): con PAC attivo x30 cambia. Scrive
    // (x30 cambiato) in dati + 0, poi lo verifica (autiasp = hint #29) e finisce il thread.
    ".global app_pac", ".global app_pac_end",
    "app_pac:",
    "mov x2, x30", "hint #25", "cmp x30, x2", "cset x3, ne", "hint #29",
    "mov x1, #0x4000", "movk x1, #0x8000, lsl #16", "movk x1, #0x60, lsl #32", "str x3, [x1]",
    "mov x8, #1", "svc #0",
    "app_pac_end:",
    // CFI: salto indiretto su un'istruzione che non è `bti`. Con BTI attivo è un guasto e dati + 0
    // resta 0.
    ".global app_bti", ".global app_bti_end",
    "app_bti:",
    "adr x1, 1f", "br x1",
    "1: mov x1, #0x4000", "movk x1, #0x8000, lsl #16", "movk x1, #0x60, lsl #32", "mov x3, #1", "str x3, [x1]",
    "mov x8, #1", "svc #0",
    "app_bti_end:",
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
    static app_count: u8;
    static app_count_end: u8;
    static app_spin: u8;
    static app_spin_end: u8;
    static app_vec: u8;
    static app_vec_end: u8;
    static app_pac: u8;
    static app_pac_end: u8;
    static app_bti: u8;
    static app_bti_end: u8;
}

/// CFI in EL0 (dopo `mmu::cfi_init` su ogni core): PAC firma gli indirizzi di ritorno, BTI ferma un
/// salto indiretto fuori da `bti`. Esito per (BTI, PAC): `None` se la CPU non ce l'ha.
pub fn cfi_selftest(bti: bool, pac: bool) -> (Option<bool>, Option<bool>) {
    use userland::APP;
    let mut once = |code: (&u8, &u8)| {
        let ok = load(APP, &TEST_APP, code);
        let r = ok.then(|| run_thread(APP, 0, USER_BASE));
        let d = userland::data_u64(&mut space(APP), 0);
        close(APP);
        (r, d)
    };
    // SAFETY: simboli delle app definiti sopra.
    let (pac_r, bti_r) = unsafe { (once((&app_pac, &app_pac_end)), once((&app_bti, &app_bti_end))) };
    (
        bti.then(|| matches!(bti_r, (Some(r), 0) if r != EXITED)),
        pac.then(|| pac_r == (Some(EXITED), 1)),
    )
}

/// Contesto di un thread interrotto, come lo salva `USAVE`: x0..x30, ELR, SPSR, SP_EL0, FPCR, FPSR,
/// q0..q31.
type Frame = [u64; 100];
static mut CTX: [[Option<Frame>; MAX_THREADS]; MAX_APPS] = [[None; MAX_THREADS]; MAX_APPS];
/// Esito di `run_slice`: il thread ha finito il suo turno e va ripreso.
pub const PREEMPTED: u64 = u64::MAX - 1;
static PREEMPTIONS: AtomicU32 = AtomicU32::new(0);
/// SPSR per EL0: IRQ aperti (il timer può interrompere), D, A, F mascherati.
const SPSR_IRQ: u64 = 0x340;
static LIFE: Life = Life::new();

/// Chiude l'app; se nessun suo thread è vivo, la libera subito.
fn close(app: u8) {
    crate::cpumk::closed(app);
    if LIFE.kill(app) {
        free(app);
    }
}

/// Libera l'app chiusa, a zero thread vivi: contesti dimenticati, quote e slot al sistema.
fn free(app: u8) {
    // SAFETY: nessun thread dell'app è vivo.
    unsafe { (*addr_of_mut!(CTX))[app as usize] = [None; MAX_THREADS] };
    with_mono(|m| m.fault(app));
}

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

/// IRQ arrivato mentre l'app girava: col tick del timer il turno finisce (o il thread si ferma, se
/// l'app è in chiusura).
#[no_mangle]
extern "C" fn user_irq(f: *const Frame) {
    if crate::irq_handler() != crate::timer::irq() {
        return;
    }
    let (app, t) = current();
    // SAFETY: `f` è il frame di `el0_irq`; (app, t) gira solo su questo core; si torna in `enter`.
    unsafe {
        if LIFE.dying(app) {
            user_leave(KILLED)
        }
        (*addr_of_mut!(CTX))[app as usize][t] = Some(*f);
        PREEMPTIONS.fetch_add(1, Ordering::Relaxed);
        user_leave(PREEMPTED)
    }
}

/// L'app grande (`x86.rs`) in EL0: la sua regione, per controllare quello che chiede di scrivere.
#[cfg(feature = "x86")]
static mut BIG: (u64, u64) = (0, 0);

/// Esegue l'app grande fino alla sua uscita, con gli interrupt chiusi: è la prova d'avvio, sul core 0 e da sola.
#[cfg(feature = "x86")]
pub fn run_big(ttbr: u64, pc: u64, sp: u64, mem: &[u8]) -> u64 {
    // SAFETY: un core solo usa `BIG` e lo stack dell'app 0.
    unsafe {
        BIG = (mem.as_ptr() as u64, mem.len() as u64);
        // L'app misura i tempi col contatore: CNTKCTL_EL1.EL0VCTEN.
        asm!("msr cntkctl_el1, {}", "isb", in(reg) 2u64);
        let top = addr_of!((*addr_of!(KSTACKS))[0][0]) as u64 + KSTACK as u64;
        *((top - 16) as *mut u64) = 0;
        *((top - 24) as *mut u64) = 0;
        mmu::switch(ttbr);
        // L'app riceve dove comincia la finestra del traduttore: è lì che finisce la pila.
        let r = user_enter(pc, sp, sp, top, 0x3c0);
        mmu::switch(mmu::kernel_ttbr());
        BIG = (0, 0);
        r
    }
}

/// `svc` dell'app grande: 100 scrive sul seriale, 101 cambia un blocco della finestra del traduttore, 1 esce col suo codice.
#[cfg(feature = "x86")]
fn big_call(regs: *mut u64) -> bool {
    // SAFETY: `regs` è il frame salvato; `BIG` non cambia mentre l'app gira.
    unsafe {
        let ((pa, len), nr, a, n) = (BIG, *regs.add(8), *regs, *regs.add(1));
        if len == 0 {
            return false;
        }
        match nr {
            100 => {
                let at = a.wrapping_sub(USER_BASE);
                if at <= len && n <= len - at {
                    core::slice::from_raw_parts((pa + at) as *const u8, n as usize).iter().for_each(|&c| crate::putc(c));
                }
            }
            101 if a < (crate::x86::JIT >> 21) as u64 => mmu::big_exec(((len as usize - crate::x86::JIT) >> 21) + a as usize, n != 0),
            SYS_THREAD_END => user_leave(a),
            _ => *regs = userland::EFAULT,
        }
        true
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
    #[cfg(feature = "x86")]
    if ec == 0x15 && big_call(regs) {
        return;
    }
    let app = current().0;
    if LIFE.dying(app) {
        // SAFETY: si arriva qui solo da EL0, quindi dopo `user_enter`.
        unsafe { user_leave(KILLED) };
    }
    if ec == 0x15 {
        // SAFETY: `regs` punta al frame salvato da `el0_sync`.
        let (nr, msg, reply) = unsafe { (*regs.add(8), *regs, *regs.add(1)) };
        let (r, exited) = match nr {
            SYS_THREAD_END => (EXITED, true),
            SYS_MSG => match with_mono(|m| m.call(app, &mut space(app), msg, reply)) {
                (r, true) => {
                    close(app); // `Exit`: l'app intera
                    (r, true)
                }
                other => other,
            },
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
    close(app);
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
/// altrimenti parte da `pc`. Fino alla fine, al guasto o al tick del timer (`PREEMPTED`).
fn enter(app: u8, t: usize, pc: u64) -> u64 {
    let (a, t) = (app as usize, t.min(MAX_THREADS - 1));
    if !LIFE.enter(app) {
        return KILLED;
    }
    // SAFETY: stack e tabelle dell'app; ogni (app, thread) gira su un solo core alla volta.
    unsafe {
        let top = addr_of!((*addr_of!(KSTACKS))[a][t]) as u64 + KSTACK as u64;
        *((top - 16) as *mut u64) = app as u64;
        *((top - 24) as *mut u64) = t as u64;
        mmu::switch((*addr_of!(TTBRS))[a]);
        let r = match (*addr_of_mut!(CTX))[a][t].take() {
            Some(ctx) => user_resume(&ctx, 0, 0, top),
            None => user_enter(pc, space(app).stack_top(t), t as u64, top, SPSR_IRQ),
        };
        mmu::switch(mmu::kernel_ttbr());
        if LIFE.leave(app) {
            free(app);
        }
        r
    }
}

/// Esegue il thread `t` dell'app `app` da `pc` fino alla fine, al guasto o alla chiusura dell'app.
/// Il timer lo interrompe a ogni tick anche sui core secondari: tra un turno e l'altro il kernel
/// riprende il core, e un'app chiusa si ferma.
pub fn run_thread(app: u8, t: usize, pc: u64) -> u64 {
    let ap = crate::core_id() != 0;
    let r = loop {
        if ap {
            crate::timer::arm_tick(crate::TICK_MS.load(Ordering::Relaxed));
        }
        match enter(app, t, pc) {
            PREEMPTED => continue,
            r => break r,
        }
    };
    if ap {
        crate::timer::stop();
    }
    r
}

/// Come `run_thread`, ma lascia il core anche quando il monolite lo rivuole (`smp::preempt`): torna
/// `PREEMPTED` col contesto salvato, e il thread riprende da lì su qualunque core. Sul core 0 fa un
/// turno solo.
pub fn run_until_asked(app: u8, t: usize, pc: u64) -> u64 {
    /// Ogni quanto un core secondario guarda se glielo richiedono (ms).
    const LOOK_MS: u64 = 2;
    let c = crate::core_id() as usize;
    if c == 0 {
        return run_slice(app, t, pc);
    }
    let asked = &crate::smp::PREEMPT[c];
    let r = loop {
        crate::timer::arm_tick(LOOK_MS);
        match enter(app, t, pc) {
            PREEMPTED if !asked.swap(false, Ordering::SeqCst) => continue,
            r => break r,
        }
    };
    crate::timer::stop();
    if r != PREEMPTED {
        asked.store(false, Ordering::SeqCst); // finito prima: richiesta vecchia
    }
    r
}

/// Un turno del thread (core 0): fino al prossimo tick del timer, poi `PREEMPTED`; il turno dopo
/// riprende da dove era. Esito: `EXITED`, guasto (`1 + EC`), `KILLED` o `PREEMPTED`.
pub fn run_slice(app: u8, t: usize, pc: u64) -> u64 {
    enter(app, t, pc)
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
    let before = PREEMPTIONS.load(Ordering::Relaxed);
    let mut ok = true;
    for _ in 0..ROUNDS {
        for app in [A, B] {
            ok &= run_slice(app, 0, USER_BASE) == PREEMPTED;
        }
    }
    let count = |app| userland::data_u64(&mut space(app), 0);
    ok &= count(A) > 0 && count(B) > 0;
    close(A);
    close(B);
    let turns = PREEMPTIONS.load(Ordering::Relaxed) - before;
    (ok && turns == 2 * ROUNDS && with_mono(|m| m.idle())).then_some(turns)
}

/// Base di ogni app: `USER_BASE` per le app di prova in assembly, casuale per gli ELF (ASLR).
static BASES: [core::sync::atomic::AtomicU64; MAX_APPS] = [const { core::sync::atomic::AtomicU64::new(USER_BASE) }; MAX_APPS];

/// Codice dell'app coi thread che contano ognuno per sé, e il conto del thread `t`.
pub fn count_code() -> (&'static u8, &'static u8) {
    // SAFETY: simboli dell'app definiti sopra.
    unsafe { (&app_count, &app_count_end) }
}

pub fn count_of(app: u8, t: usize) -> u64 {
    userland::data_u64(&mut space(app), 8 * t as u64)
}

/// Thread che il monolite concede adesso all'app, che ne ha `live` non finiti.
pub fn cpu_threads(app: u8, live: usize) -> usize {
    with_mono(|m| m.cpu_threads(app, live))
}

/// Nessuna quota concessa ad app.
pub fn idle() -> bool {
    with_mono(|m| m.idle())
}

/// Chiude l'app: i suoi thread si fermano, le quote tornano al sistema.
pub fn kill(app: u8) {
    close(app);
}

/// Carica il programma nell'app `app`, prepara il suo spazio e la avvia col minimo.
pub fn load(app: u8, m: &AppManifest, code: (&u8, &u8)) -> bool {
    load_at(app, m, code, USER_BASE, (userland::CODE_PAGES, userland::DATA_PAGES))
}

/// Come `load`, con lo spazio dell'app a `base` e `lay` pagine di codice e di dati.
fn load_at(app: u8, m: &AppManifest, code: (&u8, &u8), base: u64, lay: (usize, usize)) -> bool {
    if !LIFE.reuse(app) || lay.0 + lay.1 + MAX_THREADS > PAGES {
        return false; // un thread della vecchia app gira ancora, o l'app non entra
    }
    // SAFETY: l'app non gira.
    unsafe { (*addr_of_mut!(LAYOUT))[app as usize] = lay };
    BASES[app as usize].store(base, Ordering::Relaxed);
    let len = code.1 as *const u8 as usize - code.0 as *const u8 as usize;
    // SAFETY: intervallo tra due etichette dello stesso blocco.
    space(app).load(unsafe { core::slice::from_raw_parts(code.0, len) }, &[0x20, 0x00, 0x20, 0xd4]); // brk #1
    let mut pa = [0u64; PAGES];
    for (i, p) in pa.iter_mut().enumerate() {
        // SAFETY: indirizzo di una statica del kernel (identità fisico = virtuale).
        *p = unsafe { addr_of!((*addr_of!(APAGES))[app as usize][i]) as u64 };
    }
    mmu::sync_icache(pa[0], (lay.0 * PAGE) as u64);
    let Some(ttbr) = mmu::app_space(app as usize, &pa, base, lay.0) else { return false };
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

fn spin_job(_: usize) -> usize {
    run_thread(PAR, 0, USER_BASE) as usize
}

/// Sicurezza: (1) un'app parte coi registri a zero anche se il kernel ha appena usato NEON;
/// (2) un'app in ciclo infinito (su un core secondario, se c'è) si ferma quando il monolite la chiude, e lo
/// slot si riusa solo dopo. Dopo `smp::start`.
pub fn guard_selftest() -> bool {
    use crate::smp::POOL;
    // SAFETY: simboli delle app definiti sopra.
    let (vec, spin) = unsafe { ((&app_vec, &app_vec_end), (&app_spin, &app_spin_end)) };
    if !load(userland::APP, &TEST_APP, vec) {
        return false;
    }
    // SAFETY: valori del kernel nei registri vettoriali: non devono arrivare all'app.
    unsafe { asm!("movi v0.16b, #0x55", "movi v31.16b, #0xaa", out("v0") _, out("v31") _) };
    let clean = run_thread(userland::APP, 0, USER_BASE) == EXITED
        && userland::data_u64(&mut space(userland::APP), 0) == 0
        && userland::data_u64(&mut space(userland::APP), 8) == 1;
    close(userland::APP);
    if !load(PAR, &TEST_APP, spin) {
        return false;
    }
    if crate::CORES.load(Ordering::Relaxed) < 2 {
        // Un core solo: l'app fa un turno qui, e dopo la chiusura non riparte.
        let ran = run_slice(PAR, 0, USER_BASE) == PREEMPTED && userland::data_u64(&mut space(PAR), 0) != 0;
        close(PAR);
        return clean && ran && run_slice(PAR, 0, USER_BASE) == KILLED && LIFE.reuse(PAR) && with_mono(|m| m.idle());
    }
    while !POOL.submit(1, spin_job, 0) {}
    // SAFETY: sveglia i core in `wfe`.
    unsafe { asm!("dsb ish", "sev", options(nostack)) };
    // Il contatore dell'app sale: gira sul core 1. Lo slot non si può riusare.
    while userland::data_u64(&mut space(PAR), 0) == 0 {
        core::hint::spin_loop();
    }
    let busy = !LIFE.reuse(PAR);
    close(PAR);
    let r = loop {
        if let Some(v) = POOL.take(1) {
            break v as u64;
        }
        core::hint::spin_loop();
    };
    clean && busy && r == KILLED && LIFE.reuse(PAR) && with_mono(|m| m.idle())
}

fn worker_job(t: usize) -> usize {
    run_thread(PAR, t, USER_BASE + WORKER) as usize
}

/// App a più thread sui core del dominio pesante, quanti ne concede il monolite (almeno 1).
/// Restituisce (thread, maschera dei core), se i risultati tornano.
fn parallel(online: usize) -> Option<(usize, u64)> {
    use crate::smp::POOL;
    // SAFETY: simboli dell'app definiti sopra.
    let code = unsafe { (&app_par, &app_par_end) };
    if !load(PAR, &PAR_APP, code) || run_thread(PAR, 0, USER_BASE) != EXITED {
        return None;
    }
    let n = (with_mono(|m| m.grant(PAR))?.cpu_threads as usize).clamp(1, MAX_THREADS);
    // Quanti thread lo decide il monolite, su quali core la federazione dei microkernel CPU.
    let given = crate::cpumk::app_cores(PAR, n, online);
    let mask = given.mask();
    let mut cores = [0usize; MAX_THREADS];
    for (c, g) in cores.iter_mut().zip(given.cpu).take(n) {
        *c = g.unwrap_or(0) as usize; // senza core liberi: core 0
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
    close(PAR); // fine dell'app: quote restituite
    crate::cpumk::release(PAR);
    (ok && with_mono(|m| m.idle())).then_some((n, mask))
}

/// Prova all'avvio: quattro app in EL0, poi un'app a più thread. Dopo `mmu::enable` e `smp::start`.
/// Restituisce l'esito, i thread e la maschera dei core.
pub fn selftest(total: Res) -> (bool, usize, u64) {
    // SAFETY: un solo core, prima di qualsiasi app.
    unsafe { Monolith::init_at((*addr_of_mut!(MONO)).as_mut_ptr(), total) };
    MONO_READY.store(true, Ordering::Release);
    // SAFETY: simboli delle app di prova definiti sopra.
    let (good, peek, privileged, bad) = unsafe {
        ((&app_good, &app_good_end), (&app_peek, &app_peek_end), (&app_priv, &app_priv_end), (&app_badptr, &app_badptr_end))
    };
    let idle = || with_mono(|m| m.idle());
    let ok_good = run(good) == Some(EXITED) && userland::good_reply(&mut space(userland::APP)) && idle();
    let ok_peek = run(peek) == Some(1 + 0x24) && idle(); // abort dati da EL0
    let ok_priv = run(privileged) == Some(1) && idle(); // EC 0: istruzione non permessa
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
    let Some(lay) = userland::layout(CIAO, haiku_elfload::EM_AARCH64) else { return false };
    if !load_at(APP, &TEST_APP, unsafe { (&app_spin, &app_spin) }, mmu::aslr_base(PAGES), lay) {
        return false;
    }
    let Some(entry) = space(APP).load_elf(CIAO, haiku_elfload::EM_AARCH64, &[0x20, 0x00, 0x20, 0xd4]) else {
        return false;
    };
    // SAFETY: indirizzo della pagina del codice (identità fisico = virtuale).
    mmu::sync_icache(unsafe { addr_of!((*addr_of!(APAGES))[APP as usize][0]) as u64 }, (lay.0 * PAGE) as u64);
    let ok = run_thread(APP, 0, entry) == EXITED && with_mono(|m| userland::ciao_ok(m, APP, &mut space(APP)) && m.idle());
    if ok {
        // Finestra disegnata dall'app, una riga ogni due: '#' testo, '.' bordo.
        with_mono(|m| {
            for row in m.win.0[APP as usize].chunks(userland::WIN_W).take(userland::CIAO_H).step_by(2) {
                let mut line = [b' '; userland::CIAO_W + 1];
                for (c, &p) in line.iter_mut().zip(row) {
                    *c = b" #."[p.min(2) as usize];
                }
                line[userland::CIAO_W] = b'\n';
                crate::puts(core::str::from_utf8(&line).unwrap_or(""));
            }
        });
    }
    ok
}
