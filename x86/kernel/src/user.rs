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

use haiku_mk::bus::Bus;
use haiku_mk::ledger::{Ledger, Res};
use haiku_mk::sandbox::{AppManifest, Call, Deny, Reply, Sandboxes, CALL_BYTES};
use haiku_caps::Caps;

use crate::idt;
use crate::paging::{self, USER_BASE};

const PAGE: u64 = 4096;
/// Pagine dell'app: 1 di codice, poi dati e stack.
const CODE: u64 = USER_BASE;
const DATA: u64 = USER_BASE + PAGE;
const STACK_TOP: u64 = USER_BASE + 3 * PAGE;
/// Endpoint/slot dell'app di prova.
const APP: u8 = 1;
/// Esito di `enter`: l'app è uscita da sola.
const EXITED: u64 = 0;

#[repr(C, align(4096))]
struct Page([u8; 4096]);
static mut UCODE: Page = Page([0; 4096]);
static mut UDATA: [Page; 2] = [Page([0; 4096]), Page([0; 4096])];
#[repr(C, align(16))]
struct KStack([u8; 16 * 1024]);
static mut KSTACK: KStack = KStack([0; 16 * 1024]);
/// RSP del kernel salvato da `user_enter`, ripreso da `user_leave`.
#[no_mangle]
static mut USER_KSAVE: u64 = 0;

struct Monolith {
    q: Ledger<4>,
    sb: Sandboxes<4>,
    bus: Bus<4, 4>,
}
static mut MONO: Option<Monolith> = None;

global_asm!(
    // user_enter(rip, rsp) -> esito. Salva i registri del kernel e salta in ring 3.
    ".global user_enter",
    "user_enter:",
    "push rbx", "push rbp", "push r12", "push r13", "push r14", "push r15",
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

/// Errore restituito in rax per un messaggio rifiutato prima di leggerlo.
const EFAULT: u64 = u64::MAX;

/// Vero se `[a, a+len)` sta tutto nelle pagine dati dell'app.
fn user_range(a: u64, len: u64) -> bool {
    a >= DATA.min(CODE) && a.checked_add(len).is_some_and(|e| e <= STACK_TOP)
}

fn monolith() -> &'static mut Monolith {
    // SAFETY: un solo core, interrupt spenti mentre l'app gira; inizializzato in `selftest`.
    unsafe { (*addr_of_mut!(MONO)).as_mut().expect("monolite") }
}

/// Copia dentro dalla memoria dell'app. Il codice e i dati dell'app sono nel kernel (identità).
fn user_ptr(a: u64) -> *mut u8 {
    // SAFETY dell'uso: `a` è già controllato da `user_range`; le pagine utente sono le statiche.
    unsafe {
        if a < DATA {
            (addr_of_mut!(UCODE) as *mut u8).add((a - CODE) as usize)
        } else {
            (addr_of_mut!(UDATA) as *mut u8).add((a - DATA) as usize)
        }
    }
}

#[no_mangle]
extern "C" fn user_call(msg: u64, reply: u64) -> u64 {
    let n = CALL_BYTES as u64;
    if !user_range(msg, n) || !user_range(reply, n) || reply < DATA {
        return EFAULT;
    }
    let mut buf = [0u8; CALL_BYTES];
    // SAFETY: intervalli controllati sopra.
    unsafe { core::ptr::copy_nonoverlapping(user_ptr(msg), buf.as_mut_ptr(), CALL_BYTES) };
    let m = monolith();
    let call = Call::decode(&buf);
    let r = match call {
        Some(c) => m.sb.handle(&mut m.q, APP, c),
        None => Reply::Denied(Deny::BadCall),
    };
    // SAFETY: come sopra.
    unsafe { core::ptr::copy_nonoverlapping(r.encode().as_ptr(), user_ptr(reply), CALL_BYTES) };
    if call == Some(Call::Exit) {
        // SAFETY: `user_enter` ha salvato lo stato del kernel.
        unsafe { user_leave(EXITED) };
    }
    0
}

/// Chiamata da `idt::exception_entry` per un guasto in ring 3: l'app si ferma, le risorse tornano.
pub fn fault(vector: u64, rip: u64, addr: u64) -> ! {
    let m = monolith();
    m.sb.handle(&mut m.q, APP, Call::Exit);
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

/// Carica `code` nella pagina dell'app, la avvia col minimo e la esegue fino all'uscita o al guasto.
fn run(m: &AppManifest, code: (&u8, &u8)) -> Option<u64> {
    let (start, end) = (code.0 as *const u8, code.1 as *const u8);
    let len = end as usize - start as usize;
    // SAFETY: un solo core; nessuna app in esecuzione mentre si riscrivono le pagine.
    unsafe {
        let c = &mut *addr_of_mut!(UCODE);
        c.0 = [0xCC; 4096]; // int3 dove non c'è codice
        core::ptr::copy_nonoverlapping(start, c.0.as_mut_ptr(), len.min(4096));
        for p in (*addr_of_mut!(UDATA)).iter_mut() {
            p.0 = [0; 4096];
        }
    }
    let mono = monolith();
    mono.sb.launch(&mut mono.q, &mut mono.bus, APP, m).ok()?;
    // SAFETY: pagine e gate pronti; `user_enter` ritorna con `user_leave`.
    Some(unsafe { user_enter(CODE, STACK_TOP) })
}

fn data_reply(off: usize) -> Option<Reply> {
    // SAFETY: lettura della pagina dati dopo che l'app è ferma.
    let d = unsafe { &(*addr_of!(UDATA))[0].0 };
    Reply::decode(&d[off..off + CALL_BYTES])
}

fn data_u64(off: usize) -> u64 {
    // SAFETY: come sopra.
    let d = unsafe { &(*addr_of!(UDATA))[0].0 };
    u64::from_le_bytes(d[off..off + 8].try_into().unwrap())
}

/// Prova all'avvio: quattro app in ring 3. `total` sono le risorse vere del monolite.
/// Ritorna `None` se il ring 3 non è disponibile (W^X non attivo), altrimenti l'esito.
pub fn selftest(total: Res) -> Option<bool> {
    // Indirizzi delle statiche del kernel (identità fisico = virtuale).
    let (code, data) = (addr_of!(UCODE) as u64, [addr_of!(UDATA) as u64, addr_of!(UDATA) as u64 + PAGE]);
    paging::map_user(&[code], &data).ok()?;
    // SAFETY: un solo core, prima di qualsiasi app.
    unsafe {
        idt::set_user_gate(0x80, user_int80 as *const () as u64);
        idt::set_rsp0(addr_of!(KSTACK) as u64 + core::mem::size_of::<KStack>() as u64);
        *addr_of_mut!(MONO) = Some(Monolith { q: Ledger::new(total, 10, Res::default()), sb: Sandboxes::default(), bus: Bus::new(4) });
    }
    let m = AppManifest {
        name: "prova-ring3",
        caps: Caps::DISPLAY.union(Caps::INPUT),
        min: Res { cpu_threads: 0, gpu_pct: 0, ram_kb: 64, vram_kb: 0 },
        max: Res { cpu_threads: 4, gpu_pct: 50, ram_kb: 4096, vram_kb: 0 },
    };
    // SAFETY: simboli delle app di prova definiti sopra.
    let (good, peek, cli, bad) = unsafe {
        ((&app_good, &app_good_end), (&app_peek, &app_peek_end), (&app_cli, &app_cli_end), (&app_badptr, &app_badptr_end))
    };

    // 1. Chiede di più e lo riceve (entro tetto e riserva), poi esce: tutto torna al sistema.
    let ok_good = run(&m, good) == Some(EXITED)
        && matches!(data_reply(0), Some(Reply::Granted(g)) if g.ram_kb == 1024 && g.cpu_threads <= 4 && g.gpu_pct == 40)
        && data_reply(16) == Some(Reply::Granted(Res::default()))
        && monolith().q.granted() == Res::default();
    // 2. Legge il kernel: #PF, solo l'app si ferma.
    let ok_peek = run(&m, peek) == Some(1 + 14) && monolith().q.granted() == Res::default();
    // 3. Istruzione privilegiata: #GP.
    let ok_cli = run(&m, cli) == Some(1 + 13) && monolith().q.granted() == Res::default();
    // 4. Puntatore nel kernel: rifiutato senza leggerlo, l'app continua ed esce.
    let ok_bad = run(&m, bad) == Some(EXITED) && data_u64(0x20) == EFAULT;
    Some(ok_good && ok_peek && ok_cli && ok_bad)
}
