//! App in ring 3 dietro la sandbox (docs/app-sandbox.md). Isolamento vero, fatto dalla CPU:
//! - l'app vede solo le sue pagine (bit utente in `paging::map_user`): codice in sola lettura,
//!   dati e stack non eseguibili; il kernel non è raggiungibile;
//! - parla con il monolite solo con `int 0x80`: puntatore a un messaggio da 12 byte (`Call`) e
//!   puntatore alla risposta (`Reply`). Il kernel copia dentro e fuori, controllando i puntatori;
//! - le quote le decide il registro del monolite (`ledger`), che tiene la riserva;
//! - un guasto dell'app (#PF, #GP, ...) ferma solo l'app: le sue risorse tornano al sistema.
//! Un'app alla volta, interrupt spenti mentre gira (niente prelazione ancora).

use core::arch::global_asm;
use core::ptr::{addr_of, addr_of_mut};

use haiku_mk::ledger::Res;
use haiku_mk::userland::{self, Monolith, Page, Space, EXITED, TEST_APP};

use crate::idt;
use crate::paging::{self, USER_BASE};

static mut UCODE: Page = Page::ZERO;
static mut UDATA: [Page; 2] = [Page::ZERO, Page::ZERO];
#[repr(C, align(16))]
struct KStack([u8; 16 * 1024]);
static mut KSTACK: KStack = KStack([0; 16 * 1024]);
/// RSP del kernel salvato da `user_enter`, ripreso da `user_leave`.
#[no_mangle]
static mut USER_KSAVE: u64 = 0;
static mut MONO: Option<Monolith> = None;

/// Monolite e memoria dell'app. Un solo core esegue app, interrupt spenti mentre gira.
fn state() -> (&'static mut Monolith, Space<'static>) {
    // SAFETY: un solo chiamante alla volta (vedi sopra); inizializzato in `selftest`.
    unsafe {
        ((*addr_of_mut!(MONO)).as_mut().expect("monolite"), Space { base: USER_BASE, code: &mut *addr_of_mut!(UCODE), data: &mut *addr_of_mut!(UDATA) })
    }
}

global_asm!(
    // user_enter(rip, rsp) -> esito. Salva i registri del kernel e salta in ring 3.
    ".global user_enter",
    "user_enter:",
    "push rbx", "push rbp", "push r12", "push r13", "push r14", "push r15",
    // RFLAGS del kernel (IF): l'uscita passa da un interrupt, che spegne IF.
    "pushfq", "sub rsp, 8",
    "mov [rip + USER_KSAVE], rsp",
    "push {uds}", "push rsi", "push 0x2", "push {ucs}", "push rdi",
    "xor eax, eax", "xor ebx, ebx", "xor ecx, ecx", "xor edx, edx", "xor esi, esi", "xor edi, edi", "xor ebp, ebp",
    "xor r8d, r8d", "xor r9d, r9d", "xor r10d, r10d", "xor r11d, r11d", "xor r12d, r12d", "xor r13d, r13d", "xor r14d, r14d", "xor r15d, r15d",
    "iretq",
    // user_leave(esito): torna dopo `user_enter` con lo stack e i registri del kernel.
    ".global user_leave",
    "user_leave:",
    "mov rax, rdi",
    "mov rsp, [rip + USER_KSAVE]",
    "mov cx, {kds}", "mov ss, cx",
    "add rsp, 8", "popfq",
    "pop r15", "pop r14", "pop r13", "pop r12", "pop rbp", "pop rbx",
    "ret",
    // int 0x80: rdi = messaggio, rsi = risposta. Esito in rax. 40 + 64 + 8 = 112: allineato.
    ".global user_int80",
    "user_int80:",
    "push rcx", "push rdx", "push rsi", "push rdi", "push r8", "push r9", "push r10", "push r11",
    "sub rsp, 8",
    "cld",
    "call user_call",
    "add rsp, 8",
    "pop r11", "pop r10", "pop r9", "pop r8", "pop rdi", "pop rsi", "pop rdx", "pop rcx",
    "iretq",
    uds = const idt::USER_DS as u64,
    ucs = const idt::USER_CS as u64,
    kds = const idt::KERNEL_DS as u64,
);

// App di prova, codice indipendente dalla posizione. DATA = USER_BASE + 0x1000.
global_asm!(
    ".section .rodata",
    // Chiede 4 thread, 40% GPU, 1 MB RAM; poi esce.
    ".global app_good", ".global app_good_end",
    "app_good:",
    "lea rdi, [rip + 1f]", "movabs rsi, 0x8000001000", "int 0x80",
    "lea rdi, [rip + 2f]", "movabs rsi, 0x8000001010", "int 0x80",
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
    "mov edi, 0x100000", "movabs rsi, 0x8000001000", "int 0x80",
    "movabs rcx, 0x8000001020", "mov [rcx], rax",
    "lea rdi, [rip + 2f]", "movabs rsi, 0x8000001010", "int 0x80",
    "ud2",
    "2: .byte 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0",
    "app_badptr_end:",
    ".text",
);

extern "C" {
    fn user_enter(rip: u64, rsp: u64) -> u64;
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
}

#[no_mangle]
extern "C" fn user_call(msg: u64, reply: u64) -> u64 {
    let (m, mut sp) = state();
    let (r, exited) = m.call(&mut sp, msg, reply);
    if exited {
        // SAFETY: `user_enter` ha salvato lo stato del kernel.
        unsafe { user_leave(EXITED) };
    }
    r
}

/// Chiamata da `idt::exception_entry` per un guasto in ring 3: l'app si ferma, le risorse tornano.
pub fn fault(vector: u64, rip: u64, addr: u64) -> ! {
    state().0.fault();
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

/// Carica il programma, avvia l'app col minimo, la esegue fino all'uscita o al guasto.
fn run(code: (&u8, &u8)) -> Option<u64> {
    let (m, mut sp) = state();
    let len = code.1 as *const u8 as usize - code.0 as *const u8 as usize;
    // SAFETY: intervallo tra due etichette dello stesso blocco di codice.
    sp.load(unsafe { core::slice::from_raw_parts(code.0, len) }, &[0xCC]); // int3 dove non c'è codice
    if !m.launch(&TEST_APP) {
        return None;
    }
    let top = sp.stack_top();
    // SAFETY: pagine e gate pronti; `user_enter` ritorna con `user_leave`.
    Some(unsafe { user_enter(USER_BASE, top) })
}

/// Prova all'avvio: quattro app in ring 3. `total` sono le risorse vere del monolite.
/// `None` se il ring 3 non è disponibile (W^X non attivo), altrimenti l'esito.
pub fn selftest(total: Res) -> Option<bool> {
    // Indirizzi delle statiche del kernel (identità fisico = virtuale).
    let (code, data) = (addr_of!(UCODE) as u64, [addr_of!(UDATA) as u64, addr_of!(UDATA) as u64 + 4096]);
    paging::map_user(&[code], &data).ok()?;
    idt::set_user_gate(0x80, user_int80 as *const () as u64);
    idt::set_rsp0(addr_of!(KSTACK) as u64 + core::mem::size_of::<KStack>() as u64);
    // SAFETY: un solo core, prima di qualsiasi app.
    unsafe { *addr_of_mut!(MONO) = Some(Monolith::new(total)) };
    // SAFETY: simboli delle app di prova definiti sopra.
    let (good, peek, cli, bad) = unsafe {
        ((&app_good, &app_good_end), (&app_peek, &app_peek_end), (&app_cli, &app_cli_end), (&app_badptr, &app_badptr_end))
    };
    let ok_good = run(good) == Some(EXITED) && userland::good_reply(&mut state().1) && state().0.idle();
    let ok_peek = run(peek) == Some(1 + 14) && state().0.idle(); // #PF
    let ok_cli = run(cli) == Some(1 + 13) && state().0.idle(); // #GP
    let ok_bad = run(bad) == Some(EXITED) && userland::data_u64(&mut state().1, 0x20) == userland::EFAULT;
    Some(ok_good && ok_peek && ok_cli && ok_bad)
}
