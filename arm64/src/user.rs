//! App in EL0 dietro la sandbox (docs/app-sandbox.md), come `x86/kernel/src/user.rs`:
//! - l'app vede solo le sue pagine (`mmu::map_user`): codice in sola lettura, dati non eseguibili;
//!   il kernel è AP=00 e UXN: EL0 non lo legge né lo esegue;
//! - parla col monolite solo con `svc #0`: x0 = messaggio da 12 byte, x1 = risposta, esito in x0;
//! - un guasto dell'app ferma solo l'app: le risorse tornano al sistema.
//! Un'app alla volta, interrupt mascherati mentre gira.

use core::arch::{asm, global_asm};
use core::ptr::{addr_of, addr_of_mut};

use haiku_mk::ledger::Res;
use haiku_mk::userland::{self, Monolith, Page, Space, EXITED, PAGE, TEST_APP};

use crate::mmu::{self, USER_BASE};

static mut UCODE: Page = Page::ZERO;
static mut UDATA: [Page; 2] = [Page::ZERO, Page::ZERO];
/// SP del kernel salvato da `user_enter`, ripreso da `user_leave`.
#[no_mangle]
static mut USER_KSAVE: u64 = 0;
static mut MONO: Option<Monolith> = None;

fn state() -> (&'static mut Monolith, Space<'static>) {
    // SAFETY: un solo core esegue app, interrupt mascherati; inizializzato in `selftest`.
    unsafe {
        ((*addr_of_mut!(MONO)).as_mut().expect("monolite"), Space { base: USER_BASE, code: &mut *addr_of_mut!(UCODE), data: &mut *addr_of_mut!(UDATA) })
    }
}

global_asm!(
    // user_enter(pc, sp) -> esito. Salva i registri del kernel e scende a EL0 (DAIF mascherati).
    ".global user_enter",
    "user_enter:",
    "stp x19, x20, [sp, #-16]!", "stp x21, x22, [sp, #-16]!", "stp x23, x24, [sp, #-16]!",
    "stp x25, x26, [sp, #-16]!", "stp x27, x28, [sp, #-16]!", "stp x29, x30, [sp, #-16]!",
    // Maschera degli interrupt del kernel: l'uscita passa da un'eccezione, che la cambia.
    "mrs x2, daif", "stp x2, xzr, [sp, #-16]!",
    "mov x2, sp",
    "adrp x3, USER_KSAVE", "str x2, [x3, :lo12:USER_KSAVE]",
    "msr sp_el0, x1",
    "msr elr_el1, x0",
    "mov x2, #0x3c0",
    "msr spsr_el1, x2",
    ".irp r, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30",
    "mov x\\r, xzr",
    ".endr",
    "eret",
    // user_leave(esito): torna dopo `user_enter` con lo stack e i registri del kernel.
    ".global user_leave",
    "user_leave:",
    "adrp x1, USER_KSAVE", "ldr x1, [x1, :lo12:USER_KSAVE]", "mov sp, x1",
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
);

// App di prova, codice indipendente dalla posizione. Dati a USER_BASE + 0x1000 = 0x8000_1000.
global_asm!(
    ".section .rodata",
    ".balign 4",
    // Chiede 4 thread, 40% GPU, 1 MB RAM; poi esce.
    ".global app_good", ".global app_good_end",
    "app_good:",
    "adr x0, 1f", "mov x1, #0x1000", "movk x1, #0x8000, lsl #16", "svc #0",
    "adr x0, 2f", "mov x1, #0x1010", "movk x1, #0x8000, lsl #16", "svc #0",
    "brk #1",
    "1: .byte 1, 4, 0, 40, 0x00, 0x04, 0, 0, 0, 0, 0, 0",
    "2: .byte 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0",
    ".balign 4",
    "app_good_end:",
    // Prova a leggere il kernel (0x4008_0000): abort dati da EL0.
    ".global app_peek", ".global app_peek_end",
    "app_peek:",
    "mov x2, #0x40080000", "ldr x3, [x2]", "brk #1",
    "app_peek_end:",
    // Registro di sistema da EL0: istruzione non permessa.
    ".global app_priv", ".global app_priv_end",
    "app_priv:",
    "mrs x0, sctlr_el1", "brk #1",
    "app_priv_end:",
    // Passa al kernel un suo puntatore: rifiutato senza leggerlo. Salva l'esito, esce.
    ".global app_badptr", ".global app_badptr_end",
    "app_badptr:",
    "mov x0, #0x40080000", "mov x1, #0x1000", "movk x1, #0x8000, lsl #16", "svc #0",
    "mov x2, #0x1020", "movk x2, #0x8000, lsl #16", "str x0, [x2]",
    "adr x0, 2f", "mov x1, #0x1010", "movk x1, #0x8000, lsl #16", "svc #0",
    "brk #1",
    "2: .byte 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0",
    ".balign 4",
    "app_badptr_end:",
    ".text",
);

extern "C" {
    fn user_enter(pc: u64, sp: u64) -> u64;
    fn user_leave(code: u64) -> !;
    static app_good: u8;
    static app_good_end: u8;
    static app_peek: u8;
    static app_peek_end: u8;
    static app_priv: u8;
    static app_priv_end: u8;
    static app_badptr: u8;
    static app_badptr_end: u8;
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
    let (m, mut sp) = state();
    if ec == 0x15 {
        // SAFETY: `regs` punta al frame salvato da `el0_sync`.
        let (r, exited) = unsafe { m.call(&mut sp, *regs, *regs.add(1)) };
        if exited {
            // SAFETY: `user_enter` ha salvato lo stato del kernel.
            unsafe { user_leave(EXITED) };
        }
        // SAFETY: come sopra.
        unsafe { *regs = r };
        return;
    }
    m.fault();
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

fn run(code: (&u8, &u8)) -> Option<u64> {
    let (m, mut sp) = state();
    let len = code.1 as *const u8 as usize - code.0 as *const u8 as usize;
    // SAFETY: intervallo tra due etichette dello stesso blocco.
    sp.load(unsafe { core::slice::from_raw_parts(code.0, len) }, &[0x20, 0x00, 0x20, 0xd4]); // brk #1
    mmu::sync_icache(addr_of!(UCODE) as u64, PAGE as u64);
    if !m.launch(&TEST_APP) {
        return None;
    }
    let top = sp.stack_top();
    // SAFETY: pagine mappate; `user_enter` ritorna con `user_leave`.
    Some(unsafe { user_enter(USER_BASE, top) })
}

/// Prova all'avvio: quattro app in EL0. Dopo `mmu::enable`.
pub fn selftest(total: Res) -> bool {
    let d = addr_of!(UDATA) as u64;
    mmu::map_user(addr_of!(UCODE) as u64, [d, d + PAGE as u64]);
    // SAFETY: un solo core, prima di qualsiasi app.
    unsafe { *addr_of_mut!(MONO) = Some(Monolith::new(total)) };
    // SAFETY: simboli delle app di prova definiti sopra.
    let (good, peek, privileged, bad) = unsafe {
        ((&app_good, &app_good_end), (&app_peek, &app_peek_end), (&app_priv, &app_priv_end), (&app_badptr, &app_badptr_end))
    };
    let ok_good = run(good) == Some(EXITED) && userland::good_reply(&mut state().1) && state().0.idle();
    let ok_peek = run(peek) == Some(1 + 0x24) && state().0.idle(); // abort dati da EL0
    let ok_priv = run(privileged) == Some(1 + 0x00) && state().0.idle(); // istruzione non permessa
    let ok_bad = run(bad) == Some(EXITED) && userland::data_u64(&mut state().1, 0x20) == userland::EFAULT;
    ok_good && ok_peek && ok_priv && ok_bad
}
