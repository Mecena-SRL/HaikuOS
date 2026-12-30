//! App in ring 3 dietro la sandbox (docs/app-sandbox.md). Isolamento fatto dalla CPU:
//! - ogni app ha il suo CR3 (`paging::app_space`): vede solo le sue pagine (codice in sola lettura,
//!   dati e stack non eseguibili); il kernel e le altre app non sono raggiungibili;
//! - parla con il monolite solo con `int 0x80`: rax = numero (`SYS_MSG`, `SYS_THREAD_END`),
//!   rdi = messaggio da 12 byte, rsi = risposta. Il kernel controlla i puntatori e copia;
//! - più thread per app, uno stack utente e uno stack del kernel a testa; quanti, lo decide la
//!   quota concessa dal monolite (`cpu_threads`);
//! - un guasto o un'uscita chiudono l'app intera: gli altri thread si fermano alla prossima trappola
//!   o tick, e pagine, tabelle e quote tornano al sistema solo a zero thread vivi (`userland::Life`);
//! - prelazione: il timer ferma il thread a fine turno e il contesto si salva per (app, thread),
//!   x87/SSE/AVX compresi (`fpu.rs`); ogni ingresso in ring 3 parte coi registri a zero e ogni
//!   chiamata al kernel li ritrova com'erano.
//! I programmi Linux non passano di qui: hanno uno spazio di indirizzi tutto loro (`linux.rs`).

use core::arch::{asm, global_asm};
use core::ptr::{addr_of, addr_of_mut};
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering};

use haiku_cushion::Fpu;
use haiku_mk::ledger::Res;
use haiku_mk::sandbox::AppManifest;
use haiku_mk::userland::{self, Life, Monolith, Page, Space, CODE_PAGES, DATA_PAGES, EXITED, KILLED, MAX_APPS, MAX_THREADS, PAGES, SYS_MSG, SYS_THREAD_END, SYS_THREAD_START, TEST_APP};

use crate::fpu::{fpu_in, fpu_load, fpu_out, fpu_poison, fpu_save};
use crate::idt;
use crate::paging::{self, USER_BASE};
use crate::processo::Processo;

/// Pagine di ogni app: (indirizzo, quante, blocco del heap). Vengono dalla memoria unificata
/// (`unimem.rs`, blocco = 0): si occupa solo ciò che l'app tocca. Se è spenta, dal heap del kernel.
static mut APAGES: [(usize, usize, usize); MAX_APPS] = [(0, 0, 0); MAX_APPS];
static mut LAYOUT: [(usize, usize); MAX_APPS] = [(CODE_PAGES, DATA_PAGES); MAX_APPS];

/// Restituisce le pagine dell'app (a zero thread vivi): il sistema impara come le ha usate.
fn release(app: u8) {
    // SAFETY: l'app non gira e nessuno legge più la sua memoria.
    unsafe {
        let e = &mut (*addr_of_mut!(APAGES))[app as usize];
        if e.1 != 0 && e.2 == 0 {
            crate::unimem::free(e.0 as *mut u8);
            crate::unimem::unshare(app as usize);
            *e = (0, 0, 0);
        }
    }
}

/// Prepara `code` + `data` + stack pagine per `app` (solo con l'app ferma). Falso senza memoria.
/// `key`: programma, per ciò che la memoria unificata ha imparato di lui.
/// Il heap allinea a 16 byte: si chiede una pagina in più e si allinea a mano.
fn alloc_pages(app: u8, key: u64, code: usize, data: usize) -> bool {
    use alloc::alloc::{alloc, dealloc, Layout};
    let n = code + data + MAX_THREADS;
    // SAFETY: l'app non gira (`LIFE.reuse`); pagine solo sue.
    unsafe {
        release(app);
        let mut p = crate::unimem::alloc(key, n);
        if p.is_none() && crate::unimem::stats().is_some() {
            // Spazio finito: le app chiuse di cui nessuno ha ancora ripreso la memoria.
            (1..MAX_APPS as u8).filter(|&a| a != app && LIFE.gone(a)).for_each(release);
            p = crate::unimem::alloc(key, n);
        }
        let e = &mut (*addr_of_mut!(APAGES))[app as usize];
        if let Some(p) = p {
            if e.2 != 0 {
                dealloc(e.2 as *mut u8, Layout::from_size_align_unchecked((e.1 + 1) * 4096, 16));
            }
            *e = (p as usize, n, 0);
        } else if e.1 != n {
            if e.2 != 0 {
                dealloc(e.2 as *mut u8, Layout::from_size_align_unchecked((e.1 + 1) * 4096, 16));
            }
            let raw = alloc(Layout::from_size_align_unchecked((n + 1) * 4096, 16)) as usize;
            *e = if raw == 0 { (0, 0, 0) } else { ((raw + 4095) & !4095, n, raw) };
            if raw == 0 {
                return false;
            }
        }
        (*addr_of_mut!(LAYOUT))[app as usize] = (code, data);
    }
    true
}
/// Numero del programma caricato in ogni posto (`spectre::program`).
static BORN: [AtomicU64; MAX_APPS] = [const { AtomicU64::new(0) }; MAX_APPS];
static mut CR3S: [u64; MAX_APPS] = [0; MAX_APPS];
pub const KSTACK: usize = 16 * 1024;
/// Stack del kernel di un thread di app, allineato alla sua dimensione: dalla RSP si trova la cima.
/// In cima: `[top-8]` RSP salvato da `user_enter`, `[top-16]` app, `[top-24]` thread, `[top-32]` stack
/// d'ingresso del core o 0 (kpti.rs). Sotto, le trappole dal ring 3.
#[repr(C, align(16384))]
struct KStack([u8; KSTACK]);
static mut KSTACKS: [[KStack; MAX_THREADS]; MAX_APPS] = [const { [const { KStack([0; KSTACK]) }; MAX_THREADS] }; MAX_APPS];
static LOCK: AtomicBool = AtomicBool::new(false);
static mut MONO: core::mem::MaybeUninit<Monolith> = core::mem::MaybeUninit::uninit();
static MONO_READY: AtomicBool = AtomicBool::new(false);

/// Monolite sotto lucchetto: i thread delle app possono chiamarlo da più core.
pub(crate) fn with_mono<R>(f: impl FnOnce(&mut Monolith) -> R) -> R {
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

/// Base di ogni app: `USER_BASE` per le app di prova in assembly, casuale per gli ELF (ASLR).
static BASES: [AtomicU64; MAX_APPS] = [const { AtomicU64::new(USER_BASE) }; MAX_APPS];

/// Memoria dell'app vista dal kernel. Va usata sotto LOCK o con l'app ferma.
fn space(app: u8) -> Space<'static> {
    // SAFETY: vedi sopra; `app < MAX_APPS` garantito dai chiamanti.
    // SAFETY: pagine dell'app preparate da `alloc_pages` (heap del kernel, identità).
    unsafe {
        let (p, n, heap) = (*addr_of!(APAGES))[app as usize];
        let p = if n == 0 { core::ptr::NonNull::<Page>::dangling().as_ptr() as usize } else { p };
        let (code, data) = (*addr_of!(LAYOUT))[app as usize];
        Space { base: BASES[app as usize].load(Ordering::Relaxed), pages: core::slice::from_raw_parts_mut(p as *mut Page, n), code, data, zeroed: heap == 0 }
    }
}

global_asm!(
    // user_enter(rip, rsp, arg, ktop, rflags) -> esito. Salva i registri del kernel in fondo allo
    // stack del chiamante, l'RSP in [ktop-8], e salta in ring 3 con rdi = arg.
    ".global user_enter",
    "user_enter:",
    "push rbx", "push rbp", "push r12", "push r13", "push r14", "push r15",
    // RFLAGS del kernel (IF): l'uscita passa da un interrupt, che spegne IF.
    "pushfq", "sub rsp, 8",
    "mov [rcx - 8], rsp",
    // Da qui sullo stack del thread: `to_user` trova in [ktop-32] come uscire.
    "lea rsp, [rcx - 32]",
    "push {uds}", "push rsi", "push r8", "push {ucs}", "push rdi",
    "mov rdi, rdx",
    "lea rcx, [rip + FPU_CLEAN]", // niente valori del kernel o di altre app
    fpu_load!("rcx"),
    "xor eax, eax", "xor ebx, ebx", "xor ecx, ecx", "xor edx, edx", "xor esi, esi", "xor ebp, ebp",
    "xor r8d, r8d", "xor r9d, r9d", "xor r10d, r10d", "xor r11d, r11d", "xor r12d, r12d", "xor r13d, r13d", "xor r14d, r14d", "xor r15d, r15d",
    "jmp to_user",
    // user_resume(ctx, ktop) -> esito. Come user_enter, ma riprende un thread interrotto: rimette i
    // registri vettoriali, copia i 20 generali (`UFrame`) sotto [ktop-32] e torna in ring 3 con `iretq`.
    ".global user_resume",
    "user_resume:",
    "push rbx", "push rbp", "push r12", "push r13", "push r14", "push r15",
    "pushfq", "sub rsp, 8",
    "mov [rsi - 8], rsp",
    "lea rsp, [rsi - 32 - 160]",
    "lea rcx, [rdi + {fpu}]",
    fpu_load!("rcx"),
    "mov rsi, rdi", "mov rdi, rsp", "mov ecx, 20", "cld", "rep movsq",
    "pop r15", "pop r14", "pop r13", "pop r12", "pop r11", "pop r10", "pop r9", "pop r8",
    "pop rbp", "pop rdi", "pop rsi", "pop rdx", "pop rcx", "pop rbx", "pop rax",
    "jmp to_user",
    // Dal timer APIC con un'app interrotta (rax già sulla pila): salva i registri come `UFrame`,
    // Rust decide se riprendere (ritorna) o fermare il thread per il suo turno (`user_leave`).
    ".global user_preempt",
    "user_preempt:",
    "pop rax",
    "push rax", "push rbx", "push rcx", "push rdx", "push rsi", "push rdi", "push rbp",
    "push r8", "push r9", "push r10", "push r11", "push r12", "push r13", "push r14", "push r15",
    "mov rdi, rsp",
    fpu_in!(),
    "mov rsi, rsp",
    "cld",
    "call user_timer",
    fpu_out!(),
    "pop r15", "pop r14", "pop r13", "pop r12", "pop r11", "pop r10", "pop r9", "pop r8",
    "pop rbp", "pop rdi", "pop rsi", "pop rdx", "pop rcx", "pop rbx", "pop rax",
    "jmp to_user",
    // user_leave(esito): dallo stack del kernel del thread risale a [cima-8] e torna da `user_enter`.
    ".global user_leave",
    "user_leave:",
    "mov rax, rdi",
    "mov rcx, rsp", "or rcx, {mask}", "mov rsp, [rcx - 7]",
    "mov cx, {kds}", "mov ss, cx",
    "add rsp, 8", "popfq",
    "pop r15", "pop r14", "pop r13", "pop r12", "pop rbp", "pop rbx",
    "ret",
    // int 0x80: rax = numero, rdi = messaggio, rsi = risposta. Esito in rax.
    ".global user_int80",
    "user_int80:",
    "push rcx", "push rdx", "push rsi", "push rdi", "push r8", "push r9", "push r10", "push r11", "push rbp",
    "cld",
    "mov rcx, rax",
    fpu_in!(),
    "mov rdx, rcx",
    "call user_call",
    "mov rcx, rax",
    fpu_out!(),
    "mov rax, rcx",
    "pop rbp", "pop r11", "pop r10", "pop r9", "pop r8", "pop rdi", "pop rsi", "pop rdx", "pop rcx",
    "jmp to_user",
    uds = const idt::USER_DS as u64,
    ucs = const idt::USER_CS as u64,
    kds = const idt::KERNEL_DS as u64,
    mask = const KSTACK - 1,
    fpu = const core::mem::offset_of!(UFrame, fpu),
);

// App di prova, codice indipendente dalla posizione. Dati a USER_BASE + 0x4000 = 0x80_0000_4000.
global_asm!(
    ".section .rodata",
    // Chiede 4 thread, 40% GPU, 1 MB RAM; poi esce.
    ".global app_good", ".global app_good_end",
    "app_good:",
    "lea rdi, [rip + 1f]", "movabs rsi, 0x8000004000", "xor eax, eax", "int 0x80",
    "lea rdi, [rip + 2f]", "movabs rsi, 0x8000004010", "xor eax, eax", "int 0x80",
    "ud2",
    "1: .byte 1, 4, 0, 40, 0x00, 0x04, 0, 0, 0, 0, 0, 0",
    "2: .byte 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0",
    "app_good_end:",
    // Prova a leggere il kernel: deve dare #PF.
    ".global app_peek", ".global app_peek_end",
    "app_peek:",
    "mov rax, qword ptr [0x100000]", "ud2",
    "app_peek_end:",
    // Istruzione privilegiata: deve dare #GP.
    ".global app_cli", ".global app_cli_end",
    "app_cli:",
    "cli", "ud2",
    "app_cli_end:",
    // Passa al kernel un puntatore nel kernel: rifiutato senza leggerlo. Salva l'esito, esce.
    ".global app_badptr", ".global app_badptr_end",
    "app_badptr:",
    "mov edi, 0x100000", "movabs rsi, 0x8000004000", "xor eax, eax", "int 0x80",
    "movabs rcx, 0x8000004020", "mov [rcx], rax",
    "lea rdi, [rip + 2f]", "movabs rsi, 0x8000004010", "xor eax, eax", "int 0x80",
    "ud2",
    "2: .byte 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0",
    "app_badptr_end:",
    // App a più thread. Principale (offset 0): chiede 4 thread e 1 MB, poi finisce il suo thread.
    // Lavoratore (offset 0x200, rdi = indice t): somma splitmix64 su 65536 numeri da t*65536,
    // scrive il risultato a dati + 0x100 + 8t, finisce il thread.
    ".balign 512",
    ".global app_par", ".global app_par_end",
    "app_par:",
    "lea rdi, [rip + 1f]", "movabs rsi, 0x8000004000", "xor eax, eax", "int 0x80",
    "mov eax, 1", "int 0x80",
    "ud2",
    "1: .byte 1, 4, 0, 0, 0x00, 0x04, 0, 0, 0, 0, 0, 0",
    ".balign 512",
    "mov r8, rdi",
    "mov rcx, rdi", "shl rcx, 16",
    "lea rdx, [rcx + 0x10000]",
    "xor r9d, r9d",
    "movabs r10, 0x9E3779B97F4A7C15",
    "movabs r11, 0xBF58476D1CE4E5B9",
    "movabs rbx, 0x94D049BB133111EB",
    "2:",
    "mov rax, rcx", "add rax, r10",
    "mov rsi, rax", "shr rsi, 30", "xor rax, rsi", "imul rax, r11",
    "mov rsi, rax", "shr rsi, 27", "xor rax, rsi", "imul rax, rbx",
    "mov rsi, rax", "shr rsi, 31", "xor rax, rsi",
    "add r9, rax",
    "inc rcx", "cmp rcx, rdx", "jb 2b",
    "movabs rax, 0x8000004100", "mov [rax + r8 * 8], r9",
    "mov eax, 1", "int 0x80",
    "ud2",
    "app_par_end:",
    // App che non finisce mai: conta all'infinito in dati + 0. Senza prelazione bloccherebbe il core. Tiene in
    // xmm0..15 valori suoi, diversi a ogni avvio (dati + 256): a ogni giro chiama il kernel (rifiutato),
    // li rilegge e conta in dati + 8 le volte che non li ritrova.
    ".global app_spin", ".global app_spin_end",
    "app_spin:",
    "movabs rbx, 0x8000004000",
    "rdtsc", "mov ecx, 64",
    "2: imul eax, eax, 1103515245", "add eax, 12345", "mov [rbx + rcx * 4 + 252], eax", "dec ecx", "jnz 2b",
    ".irp n, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15", "movups xmm\\n, [rbx + 256 + 16 * \\n]", ".endr",
    "3: inc qword ptr [rbx]",
    "mov edi, 0x100000", "mov esi, edi", "xor eax, eax", "int 0x80",
    ".irp n, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15", "movups [rbx + 512 + 16 * \\n], xmm\\n", ".endr",
    "lea rsi, [rbx + 256]", "lea rdi, [rbx + 512]", "mov ecx, 32", "repe cmpsq", "je 3b",
    "inc qword ptr [rbx + 8]", "jmp 3b",
    "app_spin_end:",
    // Thread 0 conta senza fine (dati + 0); gli altri thread fanno poco lavoro e finiscono.
    // Serve al monolite per vedere l'uso calare e restringere la quota da solo.
    ".global app_mixed", ".global app_mixed_end",
    "app_mixed:",
    "test rdi, rdi", "jz 4f",
    "mov ecx, 200000",
    "2: dec ecx", "jnz 2b",
    "mov eax, 1", "int 0x80",
    "ud2",
    "4: movabs rbx, 0x8000004000",
    "3: inc qword ptr [rbx]", "jmp 3b",
    "app_mixed_end:",
    // Ogni thread conta senza fine in un registro e copia il conto in dati + 8*t: un contesto perso
    // nel passaggio tra due core farebbe ripartire il conto da zero.
    ".global app_count", ".global app_count_end",
    "app_count:",
    "movabs rbx, 0x8000004000", "lea rbx, [rbx + rdi * 8]", "xor ecx, ecx",
    "3: inc rcx", "mov [rbx], rcx", "jmp 3b",
    "app_count_end:",
    // Controlla di partire pulita: OR di tutti i registri generali e di xmm0..xmm15 in dati + 0
    // (deve essere 0), poi 1 in dati + 8; finisce il thread.
    ".global app_vec", ".global app_vec_end",
    "app_vec:",
    "or rdi, rax", "or rdi, rbx", "or rdi, rcx", "or rdi, rdx", "or rdi, rsi", "or rdi, rbp",
    "or rdi, r8", "or rdi, r9", "or rdi, r10", "or rdi, r11", "or rdi, r12", "or rdi, r13", "or rdi, r14", "or rdi, r15",
    "por xmm0, xmm1", "por xmm0, xmm2", "por xmm0, xmm3", "por xmm0, xmm4", "por xmm0, xmm5", "por xmm0, xmm6",
    "por xmm0, xmm7", "por xmm0, xmm8", "por xmm0, xmm9", "por xmm0, xmm10", "por xmm0, xmm11", "por xmm0, xmm12",
    "por xmm0, xmm13", "por xmm0, xmm14", "por xmm0, xmm15",
    "movq rax, xmm0", "or rdi, rax", "punpckhqdq xmm0, xmm0", "movq rax, xmm0", "or rdi, rax",
    "movabs rbx, 0x8000004000", "mov [rbx], rdi", "mov qword ptr [rbx + 8], 1",
    "mov eax, 1", "int 0x80",
    "app_vec_end:",
    ".text",
);

/// Offset dell'ingresso dei lavoratori in `app_par`.
const WORKER: u64 = 0x200;

extern "C" {
    fn user_enter(rip: u64, rsp: u64, arg: u64, ktop: u64, rflags: u64) -> u64;
    fn user_resume(ctx: *const UFrame, ktop: u64) -> u64;
    fn user_leave(code: u64) -> !;
    fn user_int80();
    static app_good: u8;
    static app_good_end: u8;
    static app_peek: u8;
    static app_peek_end: u8;
    static app_cli: u8;
    static app_cli_end: u8;
    static app_badptr: u8;
    static app_badptr_end: u8;
    static app_par: u8;
    static app_par_end: u8;
    static app_spin: u8;
    static app_spin_end: u8;
    static app_mixed: u8;
    static app_mixed_end: u8;
    static app_count: u8;
    static app_count_end: u8;
    static app_vec: u8;
    static app_vec_end: u8;
}

/// Registri di un thread interrotto dal timer, nell'ordine di `user_preempt`: 15 generali, poi
/// rip, cs, rflags, rsp, ss.
type Regs = [u64; 20];

/// Thread interrotto: registri (letti da `user_resume`) e stato FPU.
#[repr(C)]
#[derive(Clone, Copy)]
struct UFrame {
    regs: Regs,
    fpu: Fpu,
}

/// Thread fermati a metà dal timer: da riprendere con `user_resume`.
static mut CTX: [[Option<UFrame>; MAX_THREADS]; MAX_APPS] = [[None; MAX_THREADS]; MAX_APPS];
/// Esito di `run_slice`: il thread ha finito il suo turno e va ripreso.
pub const PREEMPTED: u64 = u64::MAX - 1;
/// Esito di `run_turn`: il thread non ha nulla da fare (`Call::Idle`) e aspetta `cpumk::wake`.
pub const WAITING: u64 = u64::MAX - 3;
/// Core su cui gira un thread affidato all'organizzatore: solo lì `Idle` libera il core.
static TURN: [AtomicBool; idt::CPUS] = [const { AtomicBool::new(false) }; idt::CPUS];
/// `REST`: il thread ha detto `Idle` e lascia il core appena torna in ring 3 (`smp::subito`). `BACK`: è
/// ripartito da lì, magari fra lo sguardo a un tubo ancora pieno e l'`Idle` che ne segue. Quell'`Idle` non vale, se no
/// dormirebbe sulla sveglia che ha appena avuto.
static IDLE: [[AtomicU8; MAX_THREADS]; MAX_APPS] = [const { [const { AtomicU8::new(BUSY) }; MAX_THREADS] }; MAX_APPS];
const BUSY: u8 = 0;
const REST: u8 = 1;
const BACK: u8 = 2;
/// Tick del timer (1 ms) per turno.
const SLICE_TICKS: u32 = 5;
static mut SLICE_LEFT: u32 = 0;
/// Sul core 0 il prossimo `user_timer` viene da `smp::subito`, non dal timer del sistema.
static SUBITO: AtomicBool = AtomicBool::new(false);
/// Prelazioni fatte (per la prova).
static PREEMPTIONS: AtomicU32 = AtomicU32::new(0);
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
    with_mono(|m| {
        crate::usersnd::end(app);
        m.fault(app);
    });
}

/// Timer con un thread in ring 3. Core 0: timer APIC del sistema, turni da `SLICE_TICKS`.
/// Core secondari: timer di prelazione (`smp::slice_timer`), il thread si ferma solo quando il
/// monolite rivuole il core (`smp::preempt`) o quando non ha nulla da fare (`Idle`, solo i thread
/// dell'organizzatore): il core resta dedicato all'app finché serve.
#[no_mangle]
extern "C" fn user_timer(f: *const Regs, fpu: *const Fpu) {
    extern "C" {
        fn apic_tick_rust();
    }
    let c = idt::cpu();
    let top = ktop_here();
    // SAFETY: interrupt spenti nel gestore; SLICE_LEFT è solo del core 0; cima dello stack del thread.
    unsafe {
        let (a, t) = (*((top - 16) as *const u64) as usize, *((top - 24) as *const u64) as usize);
        if c == 0 && !SUBITO.swap(false, Ordering::Relaxed) {
            apic_tick_rust();
        }
        if in_driver() {
            if DRIVER_TICKS[c].fetch_sub(1, Ordering::Relaxed) <= 1 || BASTA.load(Ordering::Relaxed) {
                user_leave(KILLED);
            }
            return;
        }
        // La scrivania fuori dal kernel (slot 0) tiene il core di avvio: niente turni.
        if a == 0 && cfg!(feature = "scrivania-fuori") {
            return;
        }
        if LIFE.dying(a as u8) {
            user_leave(KILLED);
        }
        if c == 0 {
            if *addr_of!(SLICE_LEFT) > 1 {
                *addr_of_mut!(SLICE_LEFT) -= 1;
                return;
            }
        } else {
            let asked = crate::smp::PREEMPT[c].swap(false, Ordering::SeqCst);
            if !asked && !(TURN[c].load(Ordering::Relaxed) && IDLE[a][t].load(Ordering::Relaxed) == REST) {
                return;
            }
        }
        (*addr_of_mut!(CTX))[a][t] = Some(UFrame { regs: *f, fpu: *fpu });
        PREEMPTIONS.fetch_add(1, Ordering::Relaxed);
        user_leave(PREEMPTED)
    }
}

/// Cima dello stack del kernel del thread in corso (stack allineati a `KSTACK`).
fn ktop_here() -> u64 {
    let sp: u64;
    // SAFETY: lettura di RSP.
    unsafe { asm!("mov {}, rsp", out(reg) sp, options(nomem, nostack)) };
    (sp | (KSTACK as u64 - 1)) + 1
}

/// App del thread in corso, scritta da `run_thread` in cima al suo stack del kernel.
fn current_app() -> u8 {
    // SAFETY: si chiama solo da trappole del ring 3, sullo stack del kernel del thread.
    unsafe { *((ktop_here() - 16) as *const u64) as u8 }
}

#[no_mangle]
extern "C" fn user_call(msg: u64, reply: u64, nr: u64) -> u64 {
    if in_driver() {
        if nr == crate::driver::abi::RITORNA {
            // SAFETY: `run_driver` ha salvato lo stato del kernel in cima a questo stack.
            unsafe {
                DRIVER_ESITO[idt::cpu()].store(msg, Ordering::Relaxed);
                user_leave(EXITED)
            }
        }
        // Ognuno ha solo le sue: il servizio IA, che legge file di chiunque, non ne ha.
        return match IN_DRIVER[idt::cpu()].load(Ordering::Relaxed) {
            crate::driver::QUALE => crate::driver::call(nr, msg, reply),
            crate::hv::QUALE => crate::hv::call(nr, msg, reply),
            _ => u64::MAX,
        };
    }
    #[cfg(feature = "scrivania-fuori")]
    if current_app() == 0 {
        return crate::scrivania::call(nr, msg, reply);
    }
    match nr {
        // SAFETY: `user_enter` ha salvato lo stato del kernel in cima a questo stack.
        SYS_THREAD_END => unsafe { user_leave(EXITED) },
        SYS_MSG => {}
        // Solo per le app dell'organizzatore: è lui che trova un core al thread nuovo.
        SYS_THREAD_START if TURN[idt::cpu()].load(Ordering::Relaxed) => {
            let app = current_app();
            let t = with_mono(|m| m.thread_start(app, &space(app), msg));
            return t.map_or(userland::EFAULT, |t| {
                crate::cpumk::spawn(app, t, msg);
                t as u64
            });
        }
        _ => return userland::EFAULT,
    }
    let app = current_app();
    if LIFE.dying(app) {
        // SAFETY: come sopra.
        unsafe { user_leave(KILLED) };
    }
    let _t = crate::misure::qui(crate::misure::KERNEL);
    let ((r, exited), op, busy) = with_mono(|m| {
        let byte = |va| space(app).bytes(va, 1, false).map_or(0, |b| b[0]);
        let (op, sub) = (byte(msg), byte(msg + 1)); // prima della chiamata: la risposta può stare nello stesso posto
        let r = m.call(app, &mut space(app), msg, reply);
        // Dopo `Idle` ha di nuovo da fare: un tasto, o un suono (tranne un tubo da cui non passa niente).
        let busy = match op {
            8 => byte(reply) == 0x85,
            17 => sub != 2 || byte(reply) != 0x87 || byte(reply + 2) | byte(reply + 3) != 0,
            _ => false,
        };
        (r, op, busy)
    });
    let c = idt::cpu();
    if op == 2 || busy {
        // SAFETY: numero del thread scritto da `run_slice` in cima a questo stack.
        let t = unsafe { *((ktop_here() - 24) as *const u64) } as usize;
        let idle = &IDLE[app as usize][t];
        let back = idle.load(Ordering::Relaxed) == BACK;
        if op == 2 || !back {
            idle.store(if op == 2 && !back { REST } else { BUSY }, Ordering::Relaxed);
        }
        // `Idle`: il turno finisce adesso. Aspettare il tick (1 ms) girando a vuoto costava a ogni app ferma l'8% di un core.
        if op == 2 && !back {
            if c == 0 {
                // SAFETY: SLICE_LEFT è solo del core 0.
                unsafe { *addr_of_mut!(SLICE_LEFT) = 1 };
            }
            if TURN[c].load(Ordering::Relaxed) && crate::smp::subito() && c == 0 {
                SUBITO.store(true, Ordering::Relaxed);
            }
        }
    }
    if exited {
        close(app); // `Exit`: l'app intera
        // SAFETY: come sopra.
        unsafe { user_leave(EXITED) };
    }
    r
}

/// Pagina assente in ring 3 a `va`: vero se era una pagina dell'app rimasta fuori dalla RAM (o mai
/// usata), ora presente. Falso: è un guasto dell'app.
pub fn page_in(va: u64) -> bool {
    if in_driver() {
        return false;
    }
    let app = current_app() as usize;
    if app == 0 && cfg!(feature = "scrivania-fuori") {
        return false;
    }
    va.checked_sub(BASES[app].load(Ordering::Relaxed)).is_some_and(|o| crate::unimem::app_fault(app, (o / 4096) as usize))
}

/// L'app ha perso una pagina (disco guasto o dati alterati): i suoi thread si fermano al prossimo
/// tick. Non prende lucchetti: si chiama anche mentre il kernel legge la memoria dell'app.
pub fn doom(app: u8) {
    LIFE.kill(app);
    crate::console::puts("[sandbox] app fermata: una sua pagina e' andata persa\n");
}

/// Chiamata da `idt::exception_entry` per un guasto in ring 3: l'app si ferma, le risorse tornano.
pub fn fault(vector: u64, rip: u64, addr: u64) -> ! {
    if in_driver() {
        crate::console::puts("[sandbox] processo isolato guasto: vettore ");
        crate::console::put_dec(vector as u32);
        crate::console::puts("\n");
        // SAFETY: come in `user_call`.
        unsafe { user_leave(KILLED) }
    }
    let app = current_app();
    if app != 0 {
        close(app);
    }
    crate::console::puts("[sandbox] app fermata: vettore ");
    crate::console::put_dec(vector as u32);
    crate::console::puts(" rip=");
    idt::put_hex(rip);
    if vector == 14 {
        crate::console::puts(" indirizzo=");
        idt::put_hex(addr);
    }
    crate::console::puts("\n");
    // SAFETY: si arriva qui solo da ring 3, quindi dopo `user_enter`.
    unsafe { user_leave(1 + vector) }
}

/// Esegue il thread `t` dell'app `app` da `rip` fino alla fine o al guasto, sempre con il timer
/// attivo: un ciclo infinito nell'app non tiene il core per sempre. Sul core 0 i turni si
/// ripetono; sui core secondari torna `PREEMPTED` se il monolite chiede il core (`smp::preempt`).
pub fn run_thread(app: u8, t: usize, rip: u64) -> u64 {
    loop {
        let r = run_slice(app, t, rip);
        if r != PREEMPTED || idt::cpu() != 0 {
            return r;
        }
    }
}

/// Un turno del thread `t` dell'app `app`, con il timer attivo: parte da `rip` o riprende da dove
/// il timer l'aveva fermato, anche se allora girava su un altro core. Sul core 0 il turno dura
/// `SLICE_TICKS`; sui core secondari finché il monolite non chiede il core (`smp::preempt`).
/// Esito: `EXITED`, guasto (`1 + vettore`) o `PREEMPTED`.
pub fn run_slice(app: u8, t: usize, rip: u64) -> u64 {
    let (a, t) = (app as usize, t.min(MAX_THREADS - 1));
    if !LIFE.enter(app) {
        return KILLED;
    }
    let _t = crate::misure::per(app, crate::misure::SUO);
    let ap = idt::cpu() != 0;
    if ap {
        // La richiesta del monolite (`smp::preempt`) non si azzera qui: può arrivare prima che il
        // core prenda il lavoro, e perderla lascerebbe il thread sul core per sempre.
        crate::smp::slice_timer(1);
    }
    // SAFETY: thread non in esecuzione altrove; stack e tabelle dell'app.
    let r = unsafe {
        let top = addr_of!((*addr_of!(KSTACKS))[a][t]) as u64 + KSTACK as u64;
        *((top - 16) as *mut u64) = app as u64;
        *((top - 24) as *mut u64) = t as u64;
        *addr_of_mut!(SLICE_LEFT) = SLICE_TICKS;
        crate::spectre::enter(BORN[a].load(Ordering::Relaxed));
        let cr3 = (*addr_of!(CR3S))[a];
        *((top - 32) as *mut u64) = if crate::kpti::on() {
            crate::kpti::arm(top - 32, cr3) // le tabelle dell'app si caricano solo all'uscita
        } else {
            idt::set_rsp0(top - 32);
            asm!("mov cr3, {}", in(reg) cr3, options(nostack));
            0
        };
        let r = match (*addr_of_mut!(CTX))[a][t].take() {
            Some(ctx) => user_resume(&ctx, top),
            None => {
                let sp = space(a as u8).stack_top(t);
                user_enter(rip, sp, t as u64, top, 0x202) // IF: il timer può interrompere
            }
        };
        asm!("mov cr3, {}", in(reg) paging::kernel_cr3(), options(nostack));
        r
    };
    if ap {
        crate::smp::slice_timer(0);
        if r != PREEMPTED {
            crate::smp::PREEMPT[idt::cpu()].store(false, Ordering::SeqCst); // finito prima: richiesta vecchia
        }
    }
    if LIFE.leave(app) {
        free(app);
    }
    r
}

/// La scrivania fuori dal kernel: un thread in ring 3 nello slot 0, da `rip` con lo stack a `rsp`.
/// Torna solo se si guasta.
#[cfg(feature = "scrivania-fuori")]
pub fn run_desk(cr3: u64, rip: u64, rsp: u64, arg: u64) -> u64 {
    // SAFETY: lo slot 0 non è di nessuna app: stack del kernel e tabelle sono solo suoi.
    unsafe {
        DESK_CR3 = cr3;
        let top = arma_scrivania();
        let r = user_enter(rip, rsp, arg, top, 0x202);
        asm!("mov cr3, {}", in(reg) paging::kernel_cr3(), options(nostack));
        r
    }
}

#[cfg(feature = "scrivania-fuori")]
static mut DESK_CR3: u64 = 0;

/// Stack del kernel e tabelle della scrivania: alla partenza, e dopo ogni chiamata che può aver
/// eseguito un turno di un'app su questo core (`run_slice` cambia entrambi).
#[cfg(feature = "scrivania-fuori")]
pub fn arma_scrivania() -> u64 {
    // SAFETY: core di avvio; lo slot 0 è solo della scrivania.
    unsafe {
        let top = addr_of!((*addr_of!(KSTACKS))[0][0]) as u64 + KSTACK as u64;
        *((top - 16) as *mut u64) = 0;
        *((top - 24) as *mut u64) = 0;
        *((top - 32) as *mut u64) = if crate::kpti::on() {
            crate::kpti::arm(top - 32, DESK_CR3)
        } else {
            idt::set_rsp0(top - 32);
            asm!("mov cr3, {}", in(reg) DESK_CR3, options(nostack));
            0
        };
        top
    }
}

/// Il processo isolato in corso su ogni core (`Processo::quale`, mai zero): le trappole dal ring 3 sono sue.
static IN_DRIVER: [AtomicUsize; idt::CPUS] = [const { AtomicUsize::new(0) }; idt::CPUS];
/// Un core del servizio IA si è guastato: gli altri, che lo aspetterebbero, escono al prossimo tick.
pub static BASTA: AtomicBool = AtomicBool::new(false);
/// Tick (1 ms) che gli restano per tornare.
static DRIVER_TICKS: [AtomicU32; idt::CPUS] = [const { AtomicU32::new(0) }; idt::CPUS];
/// Uno per il core di avvio, gli altri per gli aiutanti dell'IA.
const DRIVER_POSTI: usize = 8;
static mut DRIVER_STACK: [KStack; DRIVER_POSTI] = [const { KStack([0; KSTACK]) }; DRIVER_POSTI];
static DRIVER_ESITO: [AtomicU64; idt::CPUS] = [const { AtomicU64::new(0) }; idt::CPUS];

/// Esegue il processo isolato `p` finché torna (`RITORNA`). `None` se si guasta o non torna entro `ms`.
/// Lo usa anche il servizio IA.
pub fn run_driver(p: &Processo, rsp: u64, arg: u64, ms: u32) -> Option<u64> {
    run_isolato(0, p, rsp, arg, ms)
}

/// Lo stesso su un core secondario, con lo stack `posto` (da 1): un aiutante del servizio IA. Se non torna bene
/// ferma anche gli altri ([`BASTA`]).
pub fn run_aiutante(posto: usize, p: &Processo, rsp: u64, arg: u64, ms: u32) {
    // Il tetto di tempo conta col timer di quel core.
    crate::smp::slice_timer(1);
    if run_isolato(posto, p, rsp, arg, ms) != Some(0) {
        BASTA.store(true, Ordering::Relaxed);
    }
    crate::smp::slice_timer(0);
}

fn run_isolato(posto: usize, p: &Processo, rsp: u64, arg: u64, ms: u32) -> Option<u64> {
    let c = idt::cpu();
    // SAFETY: lo stack `posto` è di questo core soltanto, e un isolato non ne chiama un altro.
    unsafe {
        let top = addr_of!(DRIVER_STACK) as u64 + (posto.min(DRIVER_POSTI - 1) as u64 + 1) * KSTACK as u64;
        crate::spectre::enter(p.id);
        *((top - 16) as *mut u64) = 0;
        *((top - 24) as *mut u64) = 0;
        *((top - 32) as *mut u64) = if crate::kpti::on() {
            crate::kpti::arm(top - 32, p.cr3)
        } else {
            idt::set_rsp0(top - 32);
            asm!("mov cr3, {}", in(reg) p.cr3, options(nostack));
            0
        };
        DRIVER_TICKS[c].store(ms, Ordering::Relaxed);
        IN_DRIVER[c].store(p.quale, Ordering::Relaxed);
        let r = user_enter(p.entry, rsp, arg, top, 0x202);
        IN_DRIVER[c].store(0, Ordering::Relaxed);
        asm!("mov cr3, {}", in(reg) paging::kernel_cr3(), options(nostack));
        (r == EXITED).then(|| DRIVER_ESITO[c].load(Ordering::Relaxed))
    }
}

fn in_driver() -> bool {
    IN_DRIVER[idt::cpu()].load(Ordering::Relaxed) != 0
}

/// Come `run_slice`, per un thread affidato all'organizzatore: `WAITING` se si è fermato perché non ha
/// nulla da fare.
pub fn run_turn(app: u8, t: usize, rip: u64) -> u64 {
    let (c, idle) = (idt::cpu(), &IDLE[app as usize][t.min(MAX_THREADS - 1)]);
    idle.store(if idle.load(Ordering::Relaxed) == BUSY { BUSY } else { BACK }, Ordering::Relaxed);
    TURN[c].store(true, Ordering::Relaxed);
    let r = run_slice(app, t, rip);
    TURN[c].store(false, Ordering::Relaxed);
    if r != PREEMPTED {
        // Il numero torna libero; chi aspettava questo thread riparte subito.
        with_mono(|m| m.thread_end(app, t));
        crate::cpumk::wake(app);
    }
    if r == PREEMPTED && idle.load(Ordering::Relaxed) == REST { WAITING } else { r }
}

/// Chiude l'app: thread interrotti dimenticati, quote restituite (subito se nessun thread gira).
pub(crate) fn kill(app: u8) {
    close(app);
}

/// Prelazione: due app che non finiscono mai, a turni sul core 0, ognuna coi suoi registri. Senza timer la
/// prima bloccherebbe il core per sempre. Dopo `apic::init`. Restituisce i turni fatti, se tornano.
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
    let data = |app, at| userland::data_u64(&mut space(app), at);
    ok &= [A, B].iter().all(|&a| data(a, 0) > 0 && data(a, 8) == 0);
    kill(A);
    kill(B);
    let turns = PREEMPTIONS.load(Ordering::Relaxed) - before;
    (ok && turns == 2 * ROUNDS && with_mono(|m| m.idle())).then_some(turns)
}

fn slice_job(_: usize) -> usize {
    run_slice(1, 0, USER_BASE) as usize
}

/// Prelazione tra core: un'app infinita gira sul core `a` finché il monolite non rivuole il core,
/// poi riprende sul core `b` da dove era. Restituisce i passi fatti su `a` e su `b`, se tornano.
pub fn migrate_selftest(a: usize, b: usize) -> Option<(u64, u64)> {
    use crate::smp::{preempt, wake, POOL};
    // SAFETY: simboli dell'app definiti sopra.
    let code = unsafe { (&app_spin, &app_spin_end) };
    if !load(1, &TEST_APP, code) {
        return None;
    }
    let count = || userland::data_u64(&mut space(1), 0);
    let mut ok = true;
    let mut steps = [0u64; 2];
    for (i, c) in [a, b].into_iter().enumerate() {
        while !POOL.submit(c, slice_job, 0) {}
        wake();
        // Il core può metterci più di 2 ms a partire: si aspetta che l'app faccia passi nuovi.
        let (from, t0) = (if i == 0 { 0 } else { steps[0] }, crate::timer::now_us());
        let ran = || crate::timer::now_us() - t0;
        while ran() < 2_000 || count() == from && ran() < 500_000 {}
        preempt(c);
        let r = loop {
            if let Some(v) = POOL.take(c) {
                break v as u64;
            }
            core::hint::spin_loop();
        };
        ok &= r == PREEMPTED;
        steps[i] = count();
    }
    ok &= userland::data_u64(&mut space(1), 8) == 0;
    kill(1);
    (ok && steps[0] > 0 && steps[1] > steps[0] && with_mono(|m| m.idle())).then_some((steps[0], steps[1] - steps[0]))
}

/// Codice dell'app che conta senza fine (dati + 0), per le prove di prelazione.
pub(crate) fn spin_code() -> (&'static u8, &'static u8) {
    // SAFETY: simboli dell'app definiti sopra.
    unsafe { (&app_spin, &app_spin_end) }
}

/// Codice dell'app mista: thread 0 senza fine, gli altri finiscono presto.
pub(crate) fn mixed_code() -> (&'static u8, &'static u8) {
    // SAFETY: simboli dell'app definiti sopra.
    unsafe { (&app_mixed, &app_mixed_end) }
}

/// Codice dell'app coi thread che contano ognuno per sé, e il conto del thread `t`.
pub(crate) fn count_code() -> (&'static u8, &'static u8) {
    // SAFETY: simboli dell'app definiti sopra.
    unsafe { (&app_count, &app_count_end) }
}

pub(crate) fn count_of(app: u8, t: usize) -> u64 {
    userland::data_u64(&mut space(app), 8 * t as u64)
}

/// Thread che il monolite concede adesso all'app, che ne ha `live` non finiti.
pub(crate) fn cpu_threads(app: u8, live: usize) -> usize {
    // Un'app che la scrivania non guarda più (foglio chiuso che si può ancora annullare, programma a
    // schermo intero) resta ferma dov'è, fino al prossimo fotogramma.
    let seen = ISO_SEEN[app as usize].load(Ordering::Relaxed);
    if seen != 0 && !LIFE.dying(app) && crate::timer::now_us().saturating_sub(seen) > ISO_LEASE_US {
        return 0;
    }
    with_mono(|m| m.cpu_threads(app, live))
}

/// Il ring 3 è attivo e il monolite c'è.
pub(crate) fn ready() -> bool {
    MONO_READY.load(Ordering::Acquire)
}

/// Nessuna quota concessa ad app.
pub(crate) fn idle() -> bool {
    with_mono(|m| m.idle())
}

/// Contatore dell'app che conta.
pub(crate) fn spin_count(app: u8) -> u64 {
    userland::data_u64(&mut space(app), 0)
}

/// Carica il programma nell'app `app`, prepara il suo spazio e la avvia col minimo.
pub(crate) fn load(app: u8, m: &AppManifest, code: (&u8, &u8)) -> bool {
    load_at(app, m.name, m, code, USER_BASE, (CODE_PAGES, DATA_PAGES))
}

/// Come `load`, con lo spazio dell'app a `base`.
/// `lay`: pagine di codice e di dati (`userland::layout` per un ELF).
fn load_at(app: u8, name: &str, m: &AppManifest, code: (&u8, &u8), base: u64, lay: (usize, usize)) -> bool {
    if !LIFE.reuse(app) || !alloc_pages(app, haiku_unimem::key(name, "app"), lay.0, lay.1) {
        return false; // un thread della vecchia app gira ancora, o manca memoria
    }
    BASES[app as usize].store(base, Ordering::Relaxed);
    crate::misure::azzera(app);
    let len = code.1 as *const u8 as usize - code.0 as *const u8 as usize;
    // SAFETY: intervallo tra due etichette dello stesso blocco di codice.
    space(app).load(unsafe { core::slice::from_raw_parts(code.0, len) }, &[0xCC]); // int3 dove non c'è codice
    let sp = space(app);
    let (at, n, lazy) = (sp.pages.as_ptr() as u64, sp.pages.len(), sp.zeroed);
    // Dal heap: identità, tutte presenti. Dalla memoria unificata: ognuna al primo uso (`page_in`).
    let Ok(cr3) = paging::app_space(app as usize, n, base, sp.code, |i| (!lazy).then_some(at + i as u64 * 4096)) else { return false };
    if lazy {
        crate::unimem::share(app as usize, at as *mut u8, n);
    }
    // SAFETY: l'app non gira mentre si scrive il suo CR3.
    unsafe { (*addr_of_mut!(CR3S))[app as usize] = cr3 };
    BORN[app as usize].store(crate::spectre::program(), Ordering::Relaxed);
    with_mono(|mono| mono.launch(app, m))
}

fn run(code: (&u8, &u8)) -> Option<u64> {
    load(userland::APP, &TEST_APP, code).then(|| run_thread(userland::APP, 0, USER_BASE))
}

/// Manifest dell'app a più thread: fino a 4 thread, 4 MB.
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

/// Sicurezza: (1) un'app parte coi registri a zero anche se il kernel ha appena usato xmm; (2) un'app
/// in ciclo infinito sul core 1 si ferma quando il monolite la chiude, e lo slot si riusa solo dopo.
pub fn guard_selftest() -> bool {
    use crate::smp::{wake, POOL};
    // SAFETY: simboli delle app definiti sopra.
    let (vec, spin) = unsafe { ((&app_vec, &app_vec_end), (&app_spin, &app_spin_end)) };
    if !load(userland::APP, &TEST_APP, vec) {
        return false;
    }
    // SAFETY: valori del kernel in xmm: non devono arrivare all'app.
    unsafe { asm!("pcmpeqd xmm0, xmm0", "pcmpeqd xmm15, xmm15", out("xmm0") _, out("xmm15") _) };
    let clean = run_thread(userland::APP, 0, USER_BASE) == EXITED
        && userland::data_u64(&mut space(userland::APP), 0) == 0
        && userland::data_u64(&mut space(userland::APP), 8) == 1;
    close(userland::APP);
    // Primo core secondario libero (il core 1 può avere il lavoro fisso della rete).
    let Some(c) = (1..crate::idt::CPUS).find(|&c| crate::smp::online(c) && !POOL.busy(c)) else { return clean };
    if !load(PAR, &TEST_APP, spin) {
        return false;
    }
    while !POOL.submit(c, spin_job, 0) {}
    wake();
    // Il contatore dell'app sale: gira sul core 1. Lo slot non si può riusare.
    while userland::data_u64(&mut space(PAR), 0) == 0 {
        core::hint::spin_loop();
    }
    let busy = !LIFE.reuse(PAR);
    close(PAR);
    let r = loop {
        if let Some(v) = POOL.take(c) {
            break v as u64;
        }
        core::hint::spin_loop();
    };
    clean && busy && r == KILLED && LIFE.reuse(PAR) && with_mono(|m| m.idle())
}

fn worker_job(t: usize) -> usize {
    run_thread(PAR, t, USER_BASE + WORKER) as usize
}

/// App a più thread: il principale chiede 4 thread; ne partono quanti ne concede il monolite
/// (almeno 1), ognuno su un core del dominio pesante scelto dallo scheduler, in parallelo.
/// `online` = core attivi. Restituisce (thread, core usati), se i risultati tornano.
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
    let cores: [usize; MAX_THREADS] = {
        let mut c = [0usize; MAX_THREADS];
        for (x, g) in c.iter_mut().zip(given.cpu).take(n) {
            *x = g.unwrap_or(0) as usize; // senza core liberi: core 0
        }
        c
    };
    for (t, &c) in cores.iter().enumerate().take(n).filter(|&(_, &c)| c != 0) {
        while !POOL.submit(c, worker_job, t) {}
    }
    crate::smp::wake();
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

/// Prova all'avvio. `total` sono le risorse vere del monolite. `None` se il ring 3 non è
/// disponibile (W^X non attivo); altrimenti l'esito, i thread dell'app a più thread e i core usati.
pub fn selftest(total: Res) -> Option<(bool, usize, u64)> {
    paging::app_space(0, 1, USER_BASE, 1, |_| Some(0)).ok()?; // W^X attivo?
    idt::set_user_gate(0x80, user_int80 as *const () as u64);
    // SAFETY: un solo core, prima di qualsiasi app.
    unsafe { Monolith::init_at((*addr_of_mut!(MONO)).as_mut_ptr(), total) };
    MONO_READY.store(true, Ordering::Release);
    with_mono(|m| m.sound = crate::usersnd::player);
    // SAFETY: simboli delle app di prova definiti sopra.
    let (good, peek, cli, bad) = unsafe {
        ((&app_good, &app_good_end), (&app_peek, &app_peek_end), (&app_cli, &app_cli_end), (&app_badptr, &app_badptr_end))
    };
    let idle = || with_mono(|m| m.idle());
    let ok_good = run(good) == Some(EXITED) && userland::good_reply(&mut space(userland::APP)) && idle();
    let ok_peek = run(peek) == Some(1 + 14) && idle(); // #PF
    let ok_cli = run(cli) == Some(1 + 13) && idle(); // #GP
    let ok_bad = run(bad) == Some(EXITED) && userland::data_u64(&mut space(userland::APP), 0x20) == userland::EFAULT;
    let par = parallel(total.cpu_threads as usize);
    let (n, mask) = par.unwrap_or((0, 0));
    Some((ok_good && ok_peek && ok_cli && ok_bad && par.is_some(), n, mask))
}

/// Due app a turno sullo stesso core: una barriera a ogni cambio, nessuna se resta la stessa.
pub fn spectre_selftest() -> bool {
    const B: u8 = 3;
    // SAFETY: simboli dell'app definiti sopra.
    let code = unsafe { (&app_spin, &app_spin_end) };
    let mut ok = load(userland::APP, &TEST_APP, code) && load(B, &TEST_APP, code);
    let before = crate::spectre::switches();
    for app in [userland::APP, B, B, userland::APP, userland::APP, B] {
        ok = ok && run_slice(app, 0, USER_BASE) == PREEMPTED;
    }
    let n = crate::spectre::switches() - before;
    close(userland::APP);
    close(B);
    ok && n == 4
}

/// Con la protezione da Meltdown accesa: nelle tabelle di un'app che ha già girato ci sono solo le sue
/// pagine e la finestra d'ingresso. Restituisce quante, o `None` se spunta altro del kernel.
pub fn kpti_selftest() -> Option<(usize, usize)> {
    // SAFETY: simboli dell'app definiti sopra.
    let code = unsafe { (&app_spin, &app_spin_end) };
    if !load(userland::APP, &TEST_APP, code) || run_slice(userland::APP, 0, USER_BASE) != PREEMPTED {
        return None;
    }
    // SAFETY: l'app è ferma.
    let r = crate::kpti::audit(unsafe { (*addr_of!(CR3S))[userland::APP as usize] });
    close(userland::APP);
    r.filter(|r| r.0 > 0)
}

/// Prima app fuori dal kernel (`apps/ciao`, `apps/build.sh`): ELF64 caricato nel suo spazio.
static CIAO: &[u8] = include_bytes!("../../../apps/bin/ciao-x86_64.elf");

/// Carica `apps/ciao` dal file ELF, la esegue in ring 3, controlla la sua pagina dati e la sua
/// finestra (stampata sul seriale).
pub fn elf_selftest() -> bool {
    use userland::APP;
    // SAFETY: simbolo dell'app; programma vuoto, poi sostituito dal file ELF.
    let Some(lay) = userland::layout(CIAO, haiku_elfload::EM_X86_64) else { return false };
    if !load_at(APP, "prova", &TEST_APP, unsafe { (&app_spin, &app_spin) }, paging::aslr_base(PAGES), lay) {
        return false;
    }
    let Some(entry) = space(APP).load_elf(CIAO, haiku_elfload::EM_X86_64, &[0xCC]) else { return false };
    let ok = run_thread(APP, 0, entry) == EXITED && with_mono(|m| userland::ciao_ok(m, APP, &mut space(APP)) && m.idle());
    if ok {
        crate::console::puts(&alloc::format!("[ok] ASLR: apps/ciao (PIE) caricata a {:#x}\n", BASES[APP as usize].load(Ordering::Relaxed)));
        // Finestra disegnata dall'app, una riga ogni due: '#' testo, '.' bordo.
        with_mono(|m| {
            for row in m.win.0[APP as usize].chunks(userland::WIN_W).take(userland::CIAO_H).step_by(2) {
                let mut line = [b' '; userland::CIAO_W + 1];
                for (c, &p) in line.iter_mut().zip(row) {
                    *c = b" #."[p.min(2) as usize];
                }
                line[userland::CIAO_W] = b'\n';
                crate::console::puts(core::str::from_utf8(&line).unwrap_or(""));
            }
        });
    }
    ok
}

/// App di prova per le app grandi (`apps/grande`): 257 pagine di dati, caricate perché attraversino due
/// tabelle delle pagine (partono dalla pagina 300 della prima). Ogni pagina riceve un valore diverso: se le
/// tabelle ne sovrapponessero due, la somma dell'app non tornerebbe.
static GRANDE: &[u8] = include_bytes!("../../../apps/bin/grande-x86_64.elf");

/// `apps/grande` con un quarto della RAM che le serve: mentre gira, le sue pagine vanno e tornano da
/// RAM compressa, VRAM o disco, e la somma deve tornare. Restituisce le pagine tornate; `None` se
/// sbaglia o se fuori dalla RAM non c'è posto (`Some(0)`: prova saltata).
pub fn strettezza_selftest() -> Option<u64> {
    use crate::unimem;
    const FRAMES: usize = 64;
    (1..MAX_APPS as u8).filter(|&a| LIFE.gone(a)).for_each(release);
    if !unimem::limit(Some(FRAMES)) {
        return None;
    }
    let back = |s: haiku_unimem::Stats| s.from_zram + s.from_vram + s.from_ssd;
    let n = if unimem::capacity() < 2 * userland::GRANDE_PAGES {
        Some(0)
    } else {
        let before = back(unimem::stats()?);
        let ok = grande_selftest();
        let n = back(unimem::stats()?) - before;
        (ok && n > FRAMES as u64).then_some(n)
    };
    release(userland::APP);
    unimem::limit(None).then_some(n?)
}

pub fn grande_selftest() -> bool {
    use userland::APP;
    // SAFETY: simbolo dell'app; programma vuoto, poi sostituito dal file ELF.
    let Some(lay) = userland::layout(GRANDE, haiku_elfload::EM_X86_64) else { return false };
    let base = USER_BASE + 3 * (1 << 30) + 5 * (1 << 21) + 300 * 4096;
    if lay.1 < userland::GRANDE_PAGES || !load_at(APP, "prova", &TEST_APP, unsafe { (&app_spin, &app_spin) }, base, lay) {
        return false;
    }
    let Some(entry) = space(APP).load_elf(GRANDE, haiku_elfload::EM_X86_64, &[0xCC]) else { return false };
    run_thread(APP, 0, entry) == EXITED
        && with_mono(|m| userland::data_u64(&mut space(APP), userland::GRANDE_SUM_AT) == userland::grande_sum() && m.idle())
}

/// App di prova per la superficie di pixel (`apps/pixel`): consegna due bitmap con `Call::Pixels`, poi due
/// consegne sbagliate. Si controllano le risposte, quale bitmap è l'ultima finita e i suoi pixel sul posto.
static PIXEL: &[u8] = include_bytes!("../../../apps/bin/pixel-x86_64.elf");

pub fn pixel_selftest() -> bool {
    use haiku_mk::sandbox::{Deny, Reply};
    use userland::{pixel_pattern, APP, PIXEL_H, PIXEL_STRIDE, PIXEL_W};
    // SAFETY: simbolo dell'app; programma vuoto, poi sostituito dal file ELF.
    let Some(lay) = userland::layout(PIXEL, haiku_elfload::EM_X86_64) else { return false };
    if !load_at(APP, "prova", &TEST_APP, unsafe { (&app_spin, &app_spin) }, paging::aslr_base(lay.0 + lay.1 + MAX_THREADS), lay) {
        return false;
    }
    let Some(entry) = space(APP).load_elf(PIXEL, haiku_elfload::EM_X86_64, &[0xCC]) else { return false };
    if run_thread(APP, 0, entry) != EXITED {
        return false;
    }
    let want = [Some(Reply::Granted(Res { cpu_threads: 1, gpu_pct: 0, ram_kb: 64, vram_kb: 0 })), Some(Reply::Ok), Some(Reply::Ok), Some(Reply::Denied(Deny::BadCall)), Some(Reply::Denied(Deny::BadCall)), Some(Reply::Granted(Res::default()))];
    with_mono(|m| {
        let mut sp = space(APP);
        let replies: alloc::vec::Vec<_> = (0..6).map(|k| sp.bytes(sp.data_va() + 16 * (1 + k), 12, false).and_then(|b| Reply::decode(b))).collect();
        let pixels = m.surface(APP, &mut sp).is_some_and(|(px, f)| {
            (f.sw as usize, f.sh as usize, f.stride as usize, f.seq) == (PIXEL_W, PIXEL_H, PIXEL_STRIDE, 2)
                && (0..PIXEL_H).all(|y| (0..PIXEL_W).all(|x| px[y * PIXEL_STRIDE + x] == pixel_pattern(1, x as u32, y as u32)))
        });
        replies == want && pixels && m.idle()
    })
}

/// Contatore delle consegne di bitmap (`Call::Pixels`) dell'app isolata `prog`, se ne ha una: la scrivania
/// lo guarda a ogni fotogramma per sapere se c'è un disegno nuovo. Solo dal core 0.
pub fn iso_seq(prog: u8) -> Option<u32> {
    let app = iso_slot(prog)?;
    with_mono(|m| Some(m.front[app as usize].seq).filter(|&s| s != 0))
}

/// Ultima bitmap finita dell'app isolata `prog`, letta sul posto: `f(pixel, larghezza, altezza, riga,
/// tipo)` come in `mk::Front`. Falso se l'app non c'è o non ne ha consegnata una. Il monolite resta bloccato
/// finché `f` gira: `f` non deve chiamarlo (il lucchetto non è rientrante), solo leggere. Solo dal core 0.
pub fn iso_surface(prog: u8, f: &mut dyn FnMut(&[u32], u16, u16, usize, u32)) -> bool {
    let Some(app) = iso_slot(prog) else { return false };
    with_mono(|m| {
        let mut sp = space(app);
        let Some((px, fr)) = m.surface(app, &mut sp) else { return false };
        f(px, fr.sw, fr.sh, fr.stride as usize, fr.tipo);
        true
    })
}

/// App isolate della scrivania: ELF per programma, indice di `haiku_desk::apps::iso::PROGS`.
const ISO_N: usize = haiku_desk::apps::iso::PROGS.len();
static ISO_PROGS: [fn() -> &'static [u8]; ISO_N - 2] = [
    || haiku_sistema::grande!("../../../apps/bin/punto-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/calc-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/orologio-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/dizionario-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/calendario-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/contatti-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/posta-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/telefono-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/strumenti-iso-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/testo-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/foto-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/musica-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/anteprima-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/studio-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/archivi-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/scacchi-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/carte-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/wilkanoid-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/pagine-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/ottone-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/kart-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/avventura-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/flipper-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/taverna-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/citta-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/dos-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/proiettore-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/console-x86_64.elf"),
    || haiku_sistema::grande!("../../../apps/bin/monitor-x86_64.elf"),
];
/// Il programma di un numero: il secondo Testo è lo stesso del primo, e chi viene dopo scala di un posto; l'anteprima
/// rapida è il programma dei PDF.
fn iso_elf(prog: u8) -> Option<&'static [u8]> {
    use haiku_desk::apps::iso::{PAGINE, RAPIDA, TESTO, TESTO_BIS};
    ISO_PROGS.get(match prog {
        RAPIDA => PAGINE - 1,
        TESTO_BIS => TESTO,
        p if p > RAPIDA => p - 2,
        p if p > TESTO_BIS => p - 1,
        p => p,
    } as usize).map(|f| f())
}
/// App dei pacchetti aperte insieme: quante le finestre isolate (slot da 2 in su).
const OSPITI_N: usize = MAX_APPS - 2;
pub const ISO_TOT: usize = ISO_N + OSPITI_N;
/// Ingresso e slot del programma aperto (0 = chiuso). Gli slot da 2 in su sono liberi dopo le prove
/// d'avvio: ogni finestra ne prende uno all'apertura, così più app isolate girano insieme.
static mut ISO_ENTRY: [u64; ISO_TOT] = [0; ISO_TOT];
static mut ISO_SLOT: [u8; ISO_TOT] = [0; ISO_TOT];
/// Ultimo fotogramma chiesto dalla scrivania per lo slot (µs, 0 = non è un'app della scrivania) e per quanto vale.
static ISO_SEEN: [AtomicU64; MAX_APPS] = [const { AtomicU64::new(0) }; MAX_APPS];
const ISO_LEASE_US: u64 = 1_000_000;
/// Il registro dice già su che core gira il programma aperto.
static mut ISO_DETTO: [bool; ISO_TOT] = [false; ISO_TOT];

/// App di un pacchetto `.hpk` (`haiku_desk::pacchetti`): programmi da `ISO_N` in su.
struct Ospite {
    elf: alloc::vec::Vec<u8>,
    id: alloc::string::String,
    m: AppManifest,
    /// Aperta senza installarla: i suoi file stanno qui e spariscono con la finestra.
    ram: Option<alloc::collections::BTreeMap<alloc::string::String, alloc::vec::Vec<u8>>>,
}
static mut OSPITI: [Option<Ospite>; OSPITI_N] = [const { None }; OSPITI_N];
/// File nella cartella di un'app dei pacchetti: byte di ognuno e quanti (installata; in prova un ottavo).
const OSPITE_FILE: (usize, usize) = (4 << 20, 64);

/// L'app del pacchetto col numero `prog`. Solo dal core 0.
fn ospite(prog: u8) -> Option<&'static mut Option<Ospite>> {
    // SAFETY: solo il core 0 (ciclo della scrivania) usa `OSPITI`.
    unsafe { (*addr_of_mut!(OSPITI)).get_mut((prog as usize).checked_sub(ISO_N)?) }
}

/// ELF e manifest del programma `prog`: del sistema, o di un pacchetto aperto.
fn iso_prog(prog: u8) -> Option<(&'static [u8], AppManifest)> {
    match iso_elf(prog) {
        Some(elf) => Some((elf, AppManifest { caps: haiku_caps::Caps::from_bits(iso_wants(prog)), ..TEST_APP })),
        None => ospite(prog)?.as_ref().map(|o| (&o.elf[..], o.m)),
    }
}

/// Prepara l'app di un pacchetto già verificato: parte al primo `iso_frame`, nella stessa sandbox
/// delle app isolate del sistema e con al massimo le loro risorse.
pub fn iso_load(p: &haiku_desk::apps::iso::Pacco) -> Result<u8, &'static str> {
    // Un gioco di Studio porta solo i dati: il programma è Studio stesso.
    const STUDIO: u8 = 13;
    let elf = match p.gioco {
        Some(_) => iso_elf(STUDIO).ok_or("Manca Haiku Studio.")?,
        None => p.elf,
    };
    if userland::layout(elf, haiku_elfload::EM_X86_64).is_none() {
        return Err("Il programma non è fatto per questo sistema.");
    }
    let i = (0..OSPITI_N).find(|&i| ospite((ISO_N + i) as u8).is_some_and(|o| o.is_none())).ok_or("Troppe app aperte: chiudine una e riprova.")?;
    let (n, q, t) = ((ISO_N + i) as u8, p.quota, TEST_APP.max);
    // Il manifest può chiedere meno del massimo, mai di più.
    let max = Res { cpu_threads: if q.threads == 0 { t.cpu_threads } else { q.threads.min(t.cpu_threads as u32) as _ }, ram_kb: if q.ram_kb == 0 { t.ram_kb } else { q.ram_kb.min(t.ram_kb) }, ..t };
    let m = AppManifest { name: "pacchetto", caps: haiku_caps::Caps::from_bits(p.caps), max, ..TEST_APP };
    let mut ram: Option<alloc::collections::BTreeMap<alloc::string::String, alloc::vec::Vec<u8>>> = p.prova.then(Default::default);
    if let Some(g) = p.gioco {
        let dir = alloc::format!("/Library/Application Support/{}", p.id);
        match &mut ram {
            Some(r) => _ = r.insert("gioco.hgame".into(), g.into()),
            None => {
                if !crate::kfs::write_in(&dir, &alloc::format!("{dir}/gioco.hgame"), g) {
                    return Err("Il disco non risponde.");
                }
            }
        }
    }
    *ospite(n).ok_or("Troppe app aperte: chiudine una e riprova.")? = Some(Ospite { elf: elf.into(), id: p.id.into(), m, ram });
    crate::console::puts(&alloc::format!("[hpk] {} pronta{}\n", p.id, if p.prova { ", senza installarla" } else { "" }));
    Ok(n)
}

/// Slot dell'app isolata `prog` se aperta. Solo dal core 0.
fn iso_slot(prog: u8) -> Option<u8> {
    // SAFETY: solo il core 0 (ciclo della scrivania) usa `ISO_SLOT`.
    unsafe { (*addr_of!(ISO_SLOT)).get(prog as usize).copied().filter(|&a| a != 0) }
}

/// Per il Monitor attività: il posto di un'app isolata, che cosa ha chiesto finora e le quote che ha.
pub fn iso_posto(prog: u8) -> Option<u8> {
    iso_slot(prog)
}

pub fn iso_conta(app: u8) -> ([u32; 7], Option<Res>) {
    with_mono(|m| (m.asks[app as usize], m.grant(app)))
}

/// Nome del programma: titolo dell'app di sistema o id del pacchetto.
fn iso_name(prog: u8) -> alloc::string::String {
    match ospite(prog).and_then(|o| o.as_ref()) {
        Some(o) => o.id.clone(),
        None => haiku_desk::apps::iso::PROGS.get(prog as usize).map_or("", |p| p.title).into(),
    }
}

/// L'app nello slot `app` è finita o va chiusa: fuori dai core, memoria e quote al sistema.
fn iso_end(app: u8) {
    ISO_SEEN[app as usize].store(0, Ordering::Relaxed);
    close(app);
    if crate::cpumk::drain(app) && LIFE.gone(app) {
        free(app); // anche se si è chiusa mentre aspettava, senza thread sui core (`doom`)
        release(app);
    }
}

/// Un fotogramma dell'app isolata `prog` (la carica la prima volta): copia la sua finestra in `px`, serve
/// i suoi file e la sveglia. L'app non gira qui: il suo thread è dell'organizzatore (`cpumk::launch`),
/// che la tiene sul core migliore mentre ha da fare e le toglie il core quando dice `Idle`.
/// Falso se non parte o se è uscita/guasta: la prossima chiamata la ricarica da capo.
/// Solo dal ciclo della scrivania, sul core 0.
/// `allow`: permessi concessi dall'utente; l'app riceve solo quelli chiesti nel suo manifest, e
/// quelli tolti mentre gira le vengono revocati al fotogramma dopo. `bg`: finestra ridotta; senza
/// `BACKGROUND` l'app resta ferma finché non torna visibile, con il permesso gira col minimo.
pub fn iso_frame(prog: u8, allow: u32, bg: bool, px: &mut [u8]) -> bool {
    let Some((elf, m)) = iso_prog(prog) else { return false };
    // SAFETY: solo il core 0 (ciclo della scrivania) usa `ISO_ENTRY` e `ISO_SLOT`.
    let (entry, slots) = unsafe { (&mut (*addr_of_mut!(ISO_ENTRY))[prog as usize], &mut *addr_of_mut!(ISO_SLOT)) };
    let allow = haiku_caps::Caps::from_bits(allow);
    if *entry == 0 {
        slots[prog as usize] = 0;
        let Some(app) = (2..MAX_APPS as u8).find(|&a| !slots.contains(&a) && !crate::cpumk::live(a)) else { return false };
        let m = AppManifest { caps: m.caps.restrict(allow), ..m };
        // Nome per ciò che la memoria unificata impara: titolo dell'app di sistema o id del pacchetto.
        let name = iso_name(prog);
        // SAFETY: simbolo dell'app; programma vuoto, poi sostituito dal file ELF.
        let Some((code, data)) = userland::layout(elf, haiku_elfload::EM_X86_64) else { return false };
        if !load_at(app, &name, &m, unsafe { (&app_spin, &app_spin) }, paging::aslr_base(code + data + MAX_THREADS), (code, data)) {
            return false;
        }
        let Some(e) = space(app).load_elf(elf, haiku_elfload::EM_X86_64, &[0xCC]) else {
            iso_end(app);
            return false;
        };
        // Il primo turno parte solo dopo l'orologio e i permessi qui sotto: l'organizzatore gira su questo core.
        if !crate::cpumk::launch(app, 1, e) {
            iso_end(app);
            return false;
        }
        *entry = e;
        slots[prog as usize] = app;
        // SAFETY: solo il core 0 (ciclo della scrivania).
        unsafe { (*addr_of_mut!(ISO_DETTO))[prog as usize] = false };
    }
    let app = slots[prog as usize];
    ISO_SEEN[app as usize].store(crate::timer::now_us().max(1), Ordering::Relaxed);
    let ms = crate::timer::now_us() / 1000;
    let (y, mo, d, h, mi, sec) = crate::rtc::datetime_a(ms);
    let clock = (ms as u32, h * 3600 + mi * 60 + sec, [(y - 2000) as u8, mo as u8, d as u8]);
    let run = with_mono(|m| {
        m.clock = clock;
        let drop = m.sb.caps(app).map_or(haiku_caps::Caps::none(), |c| c.without(allow));
        if drop != haiku_caps::Caps::none() {
            m.sb.revoke(&mut m.q, app, drop);
        }
        m.sb.set_background(&mut m.q, app, bg).unwrap_or(true)
    });
    if !run {
        return true;
    }
    if crate::cpumk::ended(app) {
        *entry = 0;
        slots[prog as usize] = 0;
        crate::flussi::chiudi_tutti(prog);
        iso_end(app);
        return false;
    }
    // SAFETY: solo il core 0 (ciclo della scrivania).
    let detto = unsafe { &mut (*addr_of_mut!(ISO_DETTO))[prog as usize] };
    if let Some((p, c)) = crate::cpumk::place(app).filter(|_| !*detto) {
        *detto = true;
        crate::console::puts(&alloc::format!("[iso] {}: core {c}, processore {p}\n", iso_name(prog)));
    }
    if let Some(ok) = crate::flussi::giro(prog, &mut space(app)) {
        with_mono(|m| m.file_answer(app, ok.then_some(&[][..])));
    }
    iso_file(prog, app);
    with_mono(|m| {
        let w = &m.win.0[app as usize];
        let n = px.len().min(w.len());
        px[..n].copy_from_slice(&w[..n]);
    });
    crate::cpumk::wake(app);
    true
}

type Req = Option<(u8, u16, u32, alloc::vec::Vec<u8>)>;
/// Richieste `File` per la scrivania (file dati dall'utente), una per programma.
static mut DESK_REQ: [Req; ISO_TOT] = [const { None }; ISO_TOT];

/// Lettura intera in corso (op 17): dove l'app la vuole, `(indirizzo, capienza)`.
static mut BULK: [Option<(u64, u32)>; ISO_TOT] = [None; ISO_TOT];
/// Misura massima di un file passato intero fra app e scrivania.
const MAX_BULK: usize = 48 << 20;

/// Richiesta `File` del programma `prog` da servire nella scrivania.
pub fn iso_req(prog: u8) -> Req {
    // SAFETY: solo il core 0 (ciclo della scrivania).
    unsafe { (*addr_of_mut!(DESK_REQ)).get_mut(prog as usize)?.take() }
}

/// Risposta della scrivania a `iso_req` (`None` = errore).
pub fn iso_answer(prog: u8, r: Option<&[u8]>) {
    if let Some(app) = iso_slot(prog) {
        // SAFETY: solo il core 0 (ciclo della scrivania).
        let bulk = unsafe { (*addr_of_mut!(BULK))[prog as usize].take() };
        let len;
        let r = match (bulk, r) {
            (Some((va, cap)), Some(d)) if d.len() <= MAX_BULK => {
                // Il file va dritto nella memoria dell'app; se non ci sta, l'app sa solo quanto è grande.
                if d.len() <= cap as usize {
                    if let Some(out) = space(app).bytes(va, d.len(), true) {
                        out.copy_from_slice(d);
                    }
                }
                len = (d.len() as u32).to_le_bytes();
                Some(&len[..])
            }
            (Some(_), _) => None,
            (None, r) => r,
        };
        with_mono(|m| m.file_answer(app, r));
        crate::cpumk::wake(app);
    }
}

/// Rete dell'app (permesso `NET`, `flussi`): `k` flusso 0 o 1. 30 apre (nome = server, `off` = porta, bit 16 =
/// TLS subito); 31 scrive e 32 legge nella memoria dell'app (dati = `va` u64, misura u32), senza pezzi da 4 KB;
/// 33 passa a TLS (STARTTLS); 34 chiude; bit 17 di `off` in 30 = UDP (telefonate), e 35 dice il nostro indirizzo. La lettura risponde coi byte arrivati (u32), anche 0. `Some(None)`: si risponde
/// quando è fatto (`flussi::giro`), e intanto aspetta solo l'app.
fn iso_rete(prog: u8, app: u8, op: u8, k: usize, off: u32, d: &[u8]) -> Option<Option<alloc::vec::Vec<u8>>> {
    if !with_mono(|m| m.sb.caps(app)).is_some_and(|c| c.has(haiku_caps::Caps::NET)) {
        return None;
    }
    let n = *d.first()? as usize;
    match op {
        30 if off & 1 << 17 != 0 => {
            let host = core::str::from_utf8(d.get(1..1 + n)?).ok().filter(|s| !s.is_empty())?;
            crate::flussi::udp(prog, k, host, off as u16).map(|_| None)
        }
        35 => crate::flussi::locale(prog, k).map(|a| Some(a.to_vec())),
        30 => {
            let host = core::str::from_utf8(d.get(1..1 + n)?).ok().filter(|s| !s.is_empty())?;
            crate::flussi::apri(prog, k, &iso_name(prog), host, off as u16, off & 1 << 16 != 0).map(|_| None)
        }
        31 | 32 => {
            let a = d.get(1 + n..13 + n)?;
            let (va, len) = (u64::from_le_bytes(a[..8].try_into().ok()?), u32::from_le_bytes(a[8..].try_into().ok()?));
            let len = (len as usize).min(MAX_BULK);
            if op == 31 {
                return crate::flussi::scrivi(prog, k, va, len).map(|_| None);
            }
            crate::flussi::leggi(prog, k, space(app).bytes(va, len, true)?).map(|n| Some((n as u32).to_le_bytes().to_vec()))
        }
        33 => crate::flussi::cifra(prog, k).map(|_| None),
        _ => {
            crate::flussi::chiude(prog, k);
            Some(Some(alloc::vec::Vec::new()))
        }
    }
}

/// Serve la richiesta `File` dell'app, fuori dalla trappola: solo la sua cartella
/// `/Library/Application Support/<app>/`, o la memoria per un'app aperta senza installarla.
fn iso_file(prog: u8, app: u8) {
    let Some((op, h, off, mut d)) = with_mono(|m| m.file_req(app).map(|(o, h, f, d)| (o, h, f as usize, d.to_vec()))) else { return };
    // Op 17 «leggi tutto il file h», 18 e 20 «scrivi (e apri) un file», 26 «un pezzo in più»: nella richiesta c'è solo dove sta nella
    // memoria dell'app (`[n][nome][va u64][misura u32]`), così non passa a pezzi da 4 KB.
    if matches!(op, 17 | 18 | 20 | 22 | 26) {
        let at = 1 + d.first().copied().unwrap_or(0) as usize;
        let Some(a) = d.get(at..at + 12) else { return iso_answer(prog, None) };
        let (va, n) = (u64::from_le_bytes(a[..8].try_into().unwrap_or_default()), u32::from_le_bytes(a[8..].try_into().unwrap_or_default()));
        let punto = d.get(at + 12..at + 20).and_then(|x| <[u8; 8]>::try_from(x).ok());
        d.truncate(at);
        if op == 22 {
            // Alla scrivania vanno il punto e quanto ne serve.
            let Some(punto) = punto else { return iso_answer(prog, None) };
            d.extend_from_slice(&punto);
            d.extend_from_slice(&n.to_le_bytes());
            if n > 0 {
                // SAFETY: solo il core 0 (ciclo della scrivania).
                unsafe { (*addr_of_mut!(BULK))[prog as usize] = Some((va, n)) };
            }
        } else if op == 17 {
            // SAFETY: solo il core 0 (ciclo della scrivania).
            unsafe { (*addr_of_mut!(BULK))[prog as usize] = Some((va, n)) };
        } else {
            let mut s = space(app);
            // Un file vuoto (o una cartella) non ha un indirizzo da guardare.
            let letto = if n == 0 { Some(&mut [][..]) } else { (n as usize <= MAX_BULK).then(|| s.bytes(va, n as usize, false)).flatten() };
            let Some(data) = letto.filter(|b| d.try_reserve_exact(b.len()).is_ok()) else {
                return iso_answer(prog, None);
            };
            d.extend_from_slice(data);
        }
    }
    if (30..=35).contains(&op) {
        let r = iso_rete(prog, app, op, h as usize, off as u32, &d);
        if r != Some(None) {
            with_mono(|m| m.file_answer(app, r.flatten().as_deref()));
        }
        return;
    }
    if h != 0 || op >= 3 {
        // File dati dall'utente: li conosce solo la scrivania (`iso_req`, `iso_answer`).
        // SAFETY: solo il core 0 (ciclo della scrivania).
        unsafe { (*addr_of_mut!(DESK_REQ))[prog as usize] = Some((op, h, off as u32, d)) };
        return;
    }
    let n = *d.first().unwrap_or(&0) as usize;
    let name = d.get(1..1 + n).and_then(|b| core::str::from_utf8(b).ok()).filter(|s| !s.is_empty() && !s.starts_with('.') && !s.contains('/'));
    let mut o = ospite(prog).and_then(|o| o.as_mut());
    let terza = o.is_some();
    let app_dir = iso_name(prog);
    let ram = o.as_mut().and_then(|o| o.ram.as_mut());
    let r = name.filter(|_| ram.is_some() || crate::kfs::ready()).and_then(|name| {
        let dir = alloc::format!("/Library/Application Support/{app_dir}");
        let path = alloc::format!("{dir}/{name}");
        // Un'app dei pacchetti non riempie il disco (né la memoria, se è in prova).
        let pieno = |quanti: usize, nuovo: bool, k: usize| terza && op == 2 && (off + d.len() > OSPITE_FILE.0 / k || nuovo && quanti >= OSPITE_FILE.1 / k);
        if let Some(ram) = ram {
            return match op {
                1 => Some(ram.get(name).and_then(|v| v.get(off..)).unwrap_or(&[]).to_vec()),
                2 if !pieno(ram.len(), !ram.contains_key(name), 8) && off <= ram.get(name).map_or(0, |v| v.len()) => {
                    let v = ram.entry(name.into()).or_default();
                    v.truncate(off);
                    v.extend_from_slice(&d[1 + n..]);
                    Some(alloc::vec::Vec::new())
                }
                _ => None,
            };
        }
        let old = crate::kfs::read(&path);
        if pieno(if terza && old.is_none() { crate::kfs::conta(&dir) } else { 0 }, old.is_none(), 1) {
            return None;
        }
        let old = old.unwrap_or_default();
        match op {
            1 => Some(old.get(off.min(old.len())..).unwrap_or(&[]).to_vec()),
            2 if off <= old.len() => {
                let mut v = old;
                v.truncate(off);
                v.extend_from_slice(&d[1 + n..]);
                crate::kfs::write_in(&dir, &path, &v).then(alloc::vec::Vec::new)
            }
            _ => None,
        }
    });
    with_mono(|m| m.file_answer(app, r.as_deref()));
}

/// Permessi chiesti dal programma `prog` (nota `Haiku` nel suo ELF), 0 se non ne chiede.
pub fn iso_wants(prog: u8) -> u32 {
    if let Some(Some(o)) = ospite(prog) {
        return o.m.caps.bits();
    }
    iso_elf(prog).and_then(|elf| haiku_elfload::parse64(elf, haiku_elfload::EM_X86_64).ok()?.caps_note()).unwrap_or(0)
}

/// Finestra chiusa: l'app si ferma, quote e slot tornano al sistema.
pub fn iso_close(prog: u8) {
    if let Some(o) = ospite(prog) {
        *o = None;
    }
    let Some(app) = iso_slot(prog) else { return };
    // SAFETY: solo il core 0 (ciclo della scrivania) usa `ISO_ENTRY` e `ISO_SLOT`.
    unsafe {
        (*addr_of_mut!(ISO_ENTRY))[prog as usize] = 0;
        (*addr_of_mut!(ISO_SLOT))[prog as usize] = 0;
        (*addr_of_mut!(DESK_REQ))[prog as usize] = None;
        (*addr_of_mut!(BULK))[prog as usize] = None;
    }
    crate::flussi::chiudi_tutti(prog);
    iso_end(app);
    crate::console::puts("[iso] app isolata chiusa\n");
}

/// L'app isolata `prog` ha tasti che non ha ancora letto.
pub fn iso_deaf(prog: u8) -> bool {
    iso_slot(prog).is_some_and(|app| with_mono(|m| m.keys.pending(app)))
}

/// Tasto per l'app isolata `prog` (coda nel monolite, 16 al massimo). Falso se la coda è piena: si riprova.
pub fn iso_key(prog: u8, k: u32) -> bool {
    iso_slot(prog).is_none_or(|app| {
        let ok = with_mono(|m| m.keys.push_user(app, k));
        crate::cpumk::wake(app);
        ok
    })
}

/// App di prova per i thread chiesti dall'app (`apps/fili`).
static FILI: &[u8] = include_bytes!("../../../apps/bin/fili-x86_64.elf");

/// Prova d'avvio dei thread chiesti da un'app: lo stesso calcolo da sola e poi insieme dà lo stesso
/// risultato, i thread sbagliati o di troppo sono rifiutati, tre thread senza fine avanzano tutti e la
/// chiusura li ferma. Restituisce (thread che hanno lavorato, µs da sola, µs insieme) o il passo mancato.
pub fn fili_selftest() -> Result<(u32, u64, u64), &'static str> {
    const APP: u8 = 2;
    let now = crate::timer::now_us;
    let at = |i: usize| userland::data_u64(&mut space(APP), userland::FILI[i]);
    let until = |ok: &dyn Fn() -> bool| {
        let t0 = now();
        while now() < t0 + 10_000_000 {
            crate::cpumk::organize();
            if ok() {
                return true;
            }
        }
        false
    };
    let run = || {
        let lay = userland::layout(FILI, haiku_elfload::EM_X86_64).ok_or("file")?;
        // SAFETY: simbolo dell'app; programma vuoto, poi sostituito dal file ELF.
        if !load_at(APP, "fili", &TEST_APP, unsafe { (&app_spin, &app_spin) }, paging::aslr_base(lay.0 + lay.1 + MAX_THREADS), lay) {
            return Err("memoria");
        }
        let entry = space(APP).load_elf(FILI, haiku_elfload::EM_X86_64, &[0xCC]).ok_or("file")?;
        let t0 = now();
        if !crate::cpumk::launch(APP, 1, entry) || !until(&|| at(0) >= 1) {
            return Err("non parte");
        }
        let t1 = now();
        if !until(&|| at(0) >= 2) {
            return Err("insieme non finisce");
        }
        let t2 = now();
        if at(1) == 0 || at(1) != at(2) {
            return Err("risultati diversi");
        }
        if !until(&|| at(0) >= 3) {
            return Err("thread che non ripartono");
        }
        if at(4) != 1 {
            return Err("rifiuti");
        }
        let from = [at(5), at(6), at(7)];
        if !until(&|| (0..3).all(|i| at(5 + i) > from[i])) {
            return Err("un thread non avanza");
        }
        Ok((at(3).count_ones(), t1 - t0, t2 - t1))
    };
    let r = run();
    iso_end(APP);
    if r.is_ok() && !(crate::cpumk::quiet() && !crate::cpumk::live(APP) && idle()) {
        return Err("chiusura");
    }
    r
}

/// App di prova per il suono (`apps/suono`).
static SUONO: &[u8] = include_bytes!("../../../apps/bin/suono-x86_64.elf");

/// Un'app isolata suona per un secondo da un tubo di venti millisecondi, svegliata dalla scheda, e poi registra: senza
/// il permesso del microfono non ci riesce, e nessuna delle due volte va oltre la sua quota. Alla fine dice `Idle` e
/// subito dopo apre un suono: se il tick cade proprio lì in mezzo dorme, e nessuno ha motivo di svegliarla. Una volta su
/// due la sveglia la prova; due su due è il sistema che addormenta chi ha da fare. Restituisce il ritardo (µs), quante
/// volte il tubo si è vuotato e i fotogrammi registrati, o il passo mancato.
pub fn suono_selftest() -> Result<(u64, u64, u64), &'static str> {
    use haiku_caps::Caps;
    const APP: u8 = 2;
    let at = |i: usize| userland::data_u64(&mut space(APP), userland::SUONO + 8 * i as u64);
    let mut poked = false;
    let mut run = |caps: Caps| {
        let lay = userland::layout(SUONO, haiku_elfload::EM_X86_64).ok_or("file")?;
        // SAFETY: simbolo dell'app; programma vuoto, poi sostituito dal file ELF.
        if !load_at(APP, "suono", &AppManifest { caps, ..TEST_APP }, unsafe { (&app_spin, &app_spin) }, paging::aslr_base(lay.0 + lay.1 + MAX_THREADS), lay) {
            return Err("memoria");
        }
        let entry = space(APP).load_elf(SUONO, haiku_elfload::EM_X86_64, &[0xCC]).ok_or("file")?;
        if !crate::cpumk::launch(APP, 1, entry) {
            return Err("non parte");
        }
        let t0 = crate::timer::now_us();
        while at(0) != 9 {
            crate::cpumk::organize();
            crate::snd::poll();
            let us = crate::timer::now_us() - t0;
            if us > 5_000_000 && at(0) == 3 && !poked {
                poked = true;
                crate::cpumk::wake(APP);
            }
            if us > 10_000_000 {
                return Err(match at(0) {
                    _ if !crate::cpumk::live(APP) => "esce prima",
                    0 => "non apre",
                    1 => "non suona",
                    2 => "non registra",
                    3 => "dorme invece di aprire",
                    _ => "non finisce",
                });
            }
        }
        if at(1) != 48_000 || at(5) != 1 {
            return Err(if at(5) != 1 { "oltre la quota" } else { "fotogrammi" });
        }
        Ok((at(2), at(3), at(4)))
    };
    let mut both = || {
        if run(Caps::AUDIO)?.2 != 0 {
            return Err("microfono senza permesso");
        }
        iso_end(APP);
        run(Caps::AUDIO.union(Caps::MIC))
    };
    let r = both();
    iso_end(APP);
    crate::snd::poll();
    if r.is_ok() && !(crate::usersnd::quiet() && idle()) { Err("chiusura") } else { r }
}

/// Prova d'avvio di un'app isolata vera (`apps/punto`) come la usa la scrivania: disegna senza occupare il
/// core di avvio (se ce n'è un altro), ferma lascia il core, risponde a un tasto, si guasta il processore
/// dove girava e risponde da un altro, si chiude senza lasciare nulla. Restituisce i posti (processore,
/// core) prima e dopo il guasto, o il passo mancato.
pub fn iso_selftest() -> Result<((u8, usize), Option<(u8, usize)>), &'static str> {
    const PROG: u8 = 0;
    let mut px = alloc::vec![0u8; userland::WIN_W * userland::WIN_H];
    let now = crate::timer::now_us;
    let app = || iso_slot(PROG).unwrap_or(0);
    // Fotogrammi ogni 4 ms finché `ok` non è vero.
    let mut until = |ok: &mut dyn FnMut(&[u8]) -> bool| {
        let (t0, mut next) = (now(), 0);
        while now() < t0 + 3_000_000 {
            crate::cpumk::organize();
            if now() >= next {
                next = now() + 4_000;
                if !iso_frame(PROG, u32::MAX, false, &mut px) {
                    return false;
                }
                if ok(&px) {
                    return true;
                }
            }
        }
        false
    };
    let mut steps = || {
        // Senza la finestra di prima: il colore del punto dice quanti tasti ha letto.
        let ink = |p: &[u8], c: u8| p.contains(&c);
        if !until(&mut |p| ink(p, 1)) {
            return Err("non disegna");
        }
        let quiet = || {
            let t0 = now();
            while now() < t0 + 1_000_000 {
                crate::cpumk::organize();
                if crate::cpumk::quiet() {
                    return true;
                }
            }
            false
        };
        if !quiet() {
            return Err("ferma, tiene il core");
        }
        let first = crate::cpumk::place(app()).ok_or("nessun core")?;
        iso_key(PROG, 'a' as u32);
        if !until(&mut |p| ink(p, 3)) {
            return Err("tasto non arrivato");
        }
        let all = crate::cpumk::alive();
        if all < 2 {
            return Ok((first, None));
        }
        // Fuori dal core prima del guasto: se no può leggere il tasto nell'ultimo millisecondo del suo turno.
        if !quiet() {
            return Err("ferma, tiene il core");
        }
        let was = crate::cpumk::place(app()).ok_or("nessun core")?;
        crate::cpumk::break_package(was.0);
        iso_key(PROG, 'a' as u32);
        if !until(&mut |p| ink(p, 1)) {
            return Err("ferma dopo il guasto");
        }
        let new = crate::cpumk::place(app()).ok_or("nessun core")?;
        if new.0 == was.0 {
            return Err("sul processore guasto");
        }
        // Il processore riparte: la scrivania li trova tutti.
        if !until(&mut |_| crate::cpumk::alive() == all) {
            return Err("processore non ripartito");
        }
        Ok((was, Some(new)))
    };
    let r = steps();
    iso_close(PROG);
    crate::cpumk::fresh();
    if r.is_ok() && !(crate::cpumk::quiet() && idle()) {
        return Err("risorse non tornate");
    }
    r
}
