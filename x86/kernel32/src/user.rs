//! App in ring 3 dietro la sandbox, come nel kernel a 64 bit: la parte comune è `mk::userland`, qui solo pagine PAE,
//! ingresso, uscita e `int 0x80` (eax = numero, ecx = messaggio, edx = risposta). Un'app alla volta, su un core.
use crate::{idt, paging, serial};
use alloc::{boxed::Box, vec::Vec};
use core::arch::{asm, global_asm};
use core::ptr::addr_of_mut;
use haiku_mk::ledger::Res;
use haiku_mk::userland::{ciao_ok, layout, Monolith, Page, Space, APP, KILLED, MAX_THREADS, PAGE, SYS_MSG, SYS_THREAD_END};

/// Le app stanno nel terzo GB: il kernel usa la RAM solo nel primo.
const BASE: u32 = 0x8000_0000;
const EM_386: u16 = 3;
/// Un'app che non restituisce il processore entro tanti battiti si chiude.
const MAX_TICKS: u32 = 200;

static mut MONO: Option<Box<Monolith>> = None;
static mut SPACE: Option<Space<'static>> = None;
static mut START: u32 = 0;
/// Pila del kernel salvata all'ingresso nell'app; sotto ci vanno trappole e chiamate.
static mut KSP: u32 = 0;

global_asm!(
    ".section .text",
    // user_enter(eip, esp) -> esito. Si torna da `user_leave`.
    "user_enter:",
    "push ebp", "push ebx", "push esi", "push edi", "pushfd",
    "mov [{ksp}], esp",
    "mov [{tss} + 4], esp",
    "mov eax, [esp + 24]", "mov ecx, [esp + 28]",
    "push 0x23", "push ecx", "push 0x202", "push 0x1B", "push eax",
    // L'app parte coi registri a zero, anche quelli vettoriali: niente del kernel passa.
    "pxor xmm0, xmm0", "pxor xmm1, xmm1", "pxor xmm2, xmm2", "pxor xmm3, xmm3",
    "pxor xmm4, xmm4", "pxor xmm5, xmm5", "pxor xmm6, xmm6", "pxor xmm7, xmm7",
    "mov ax, 0x23", "mov ds, ax", "mov es, ax", "mov fs, ax", "mov gs, ax",
    "xor eax, eax", "xor ebx, ebx", "xor ecx, ecx", "xor edx, edx", "xor esi, esi", "xor edi, edi", "xor ebp, ebp",
    "iretd",
    // user_leave(esito): abbandona la trappola in corso e rientra da `user_enter`.
    "user_leave:",
    "mov eax, [esp + 4]",
    "mov cx, 0x10", "mov ds, cx", "mov es, cx", "mov fs, cx", "mov gs, cx",
    "mov esp, [{ksp}]",
    "popfd", "pop edi", "pop esi", "pop ebx", "pop ebp",
    "ret",
    ksp = sym KSP,
    tss = sym idt::TSS,
);

extern "C" {
    fn user_enter(eip: u32, esp: u32) -> u32;
    fn user_leave(code: u32) -> !;
}

/// Trappola arrivata dal ring 3 (`idt::handler`): chiamata di sistema, guasto o timer.
pub fn trap(f: &mut idt::Frame) {
    let [_, _, _, _, _, edx, ecx, eax] = f.regs;
    match f.vector {
        128 if eax as u64 == SYS_MSG => {
            // SAFETY: un solo core; `run` li ha messi prima di entrare.
            let (Some(m), Some(sp)) = (unsafe { (*addr_of_mut!(MONO)).as_mut() }, unsafe { (*addr_of_mut!(SPACE)).as_mut() }) else { unsafe { user_leave(KILLED as u32) } };
            let (res, exited) = m.call(APP, sp, ecx as u64, edx as u64);
            if exited {
                unsafe { user_leave(0) }
            }
            f.regs[7] = res as u32;
        }
        128 if eax as u64 == SYS_THREAD_END => unsafe { user_leave(0) },
        128 => f.regs[7] = u32::MAX,
        32 => {
            if idt::ticks().wrapping_sub(unsafe { START }) > MAX_TICKS {
                unsafe { user_leave(KILLED as u32) }
            }
        }
        v if v < 32 => unsafe { user_leave(1 + v) },
        _ => {}
    }
}

/// Esegue il programma già caricato in `sp` da `entry`; 0 = uscito da solo, 1 + vettore = guasto.
fn run(sp: Space<'static>, entry: u64) -> u32 {
    let (code, total) = (sp.code, sp.code + sp.data + MAX_THREADS);
    let stack = sp.stack_top(0) as u32;
    let pages = sp.pages.as_ptr() as u32;
    let cr3 = paging::app_space(sp.base as u32, pages, code, total);
    // SAFETY: un solo core; `cr3` mappa il kernel come sempre più le pagine dell'app.
    unsafe {
        SPACE = Some(sp);
        START = idt::ticks();
        paging::load(cr3.root());
        let r = user_enter(entry as u32, stack);
        paging::load(paging::kernel_root());
        r
    }
}

/// Uno spazio nuovo a un indirizzo a caso (ASLR, pagine intere).
fn space(code: usize, data: usize) -> Space<'static> {
    let pages: Vec<Page> = (0..code + data + MAX_THREADS).map(|_| Page::ZERO).collect();
    let t: u32;
    unsafe { asm!("rdtsc", out("eax") t, out("edx") _) };
    let base = BASE + (t >> 6) % 512 * 0x20_0000;
    let skew = (t >> 4) % (512 - pages.len().min(511)) as u32;
    Space { base: (base + skew * PAGE as u32) as u64, pages: pages.leak(), code, data, zeroed: true }
}

/// Le pagine tornano allo heap.
fn free(sp: Space<'static>) {
    // SAFETY: venivano da `space`, e nessuno le mappa più.
    drop(unsafe { Vec::from_raw_parts(sp.pages.as_mut_ptr(), sp.pages.len(), sp.pages.len()) });
}

/// Carica ed esegue un ELF32; dà l'esito e lo spazio, per chi vuole guardare cosa ha lasciato.
fn run_elf(elf: &[u8]) -> Option<(u32, Space<'static>)> {
    let (code, data) = layout(elf, EM_386)?;
    let mut sp = space(code, data);
    let entry = sp.load_elf(elf, EM_386, &[0xCC])?;
    let r = run(sp, entry);
    Some((r, unsafe { (*addr_of_mut!(SPACE)).take() }?))
}

/// Prova all'avvio: `apps/ciao` in ring 3 con la sua finestra, poi due app cattive fermate.
pub fn selftest(total: Res) {
    let mut m = Box::<Monolith>::new_uninit();
    // SAFETY: `init_at` scrive tutti i campi.
    let m = unsafe {
        Monolith::init_at(m.as_mut_ptr(), total);
        m.assume_init()
    };
    unsafe { MONO = Some(m) };
    let Some(m) = (unsafe { (*addr_of_mut!(MONO)).as_mut() }) else { return };

    if !m.launch(APP, &haiku_mk::userland::TEST_APP) {
        return;
    }
    if let Some((0, mut sp)) = run_elf(include_bytes!("../../../apps/bin/ciao-i686.elf")) {
        if ciao_ok(m, APP, &mut sp) && m.idle() {
            serial("[ok] app in ring 3: ciao disegna la sua finestra ed esce\r\n");
        }
        free(sp);
    }

    // Legge il kernel; poi un'istruzione privilegiata. Eccezioni 14 e 13.
    let bad: [(&[u8], u32); 2] = [(&[0xA1, 0x00, 0x00, 0x10, 0x00], 14), (&[0xF4], 13)];
    let mut stopped = 0;
    for (prog, vector) in bad {
        if m.launch(APP, &haiku_mk::userland::TEST_APP) {
            let mut sp = space(1, 1);
            sp.load(prog, &[0xCC]);
            let entry = sp.base;
            stopped += (run(sp, entry) == 1 + vector) as u32;
            if let Some(sp) = unsafe { (*addr_of_mut!(SPACE)).take() } {
                free(sp);
            }
            m.fault(APP);
        }
    }
    if stopped == 2 && m.idle() {
        serial("[ok] app cattive fermate: kernel e istruzioni privilegiate vietati\r\n");
    }
}
