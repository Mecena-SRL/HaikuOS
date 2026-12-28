//! GDT nostra (quella del loader sta in RAM che poi si riusa), eccezioni (chi sbaglia si legge sulla seriale)
//! e interruzioni del PIC: timer a 100 Hz e tastiera PS/2.
use crate::{hex, inb, outb, serial, user};
use core::arch::{asm, global_asm};
use core::ptr::{addr_of, addr_of_mut};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// Battiti del timer (10 ms l'uno) e ultimo codice di tasto premuto (0 = nessuno).
pub static TICKS: AtomicU32 = AtomicU32::new(0);
pub static KEY: AtomicU32 = AtomicU32::new(0);

/// Indirizzo da cui riprendere se l'accesso provato da `probe` fallisce. 0 = nessuna prova in corso.
static mut PROBE: u32 = 0;
// Nulla, codice e dati del kernel (0x08, 0x10), codice e dati delle app (0x1B, 0x23), TSS (0x28).
static mut GDT: [u64; 6] = [0, 0x00CF_9A00_0000_FFFF, 0x00CF_9200_0000_FFFF, 0x00CF_FA00_0000_FFFF, 0x00CF_F200_0000_FFFF, 0];
/// Serve solo alla pila del kernel per le trappole dal ring 3 (`esp0`, `ss0`); la mappa di I/O è fuori: niente porte.
pub static mut TSS: [u32; 26] = [0; 26];
static mut IDT: [u64; 129] = [0; 129];

// Uno stub per vettore, di 16 byte: dove la CPU non mette un codice d'errore si mette 0.
global_asm!(
    ".section .text",
    ".balign 16",
    "isr0:",
    ".set v, 0",
    ".rept 48",
    ".balign 16",
    ".if v != 8 && v != 10 && v != 11 && v != 12 && v != 13 && v != 14 && v != 17 && v != 21",
    "push 0",
    ".endif",
    "push v",
    "jmp isr_common",
    ".set v, v + 1",
    ".endr",
    "isr128:",
    "push 0",
    "push 128",
    "jmp isr_common",
    // Registri, poi quelli SSE (il codice Rust li usa): la pila resta allineata a 16.
    "isr_common:",
    "pushad",
    "cld",
    "mov ebp, esp",
    "sub esp, 528",
    "and esp, -16",
    "fxsave [esp + 16]",
    "mov [esp], ebp",
    "call {handler}",
    "fxrstor [esp + 16]",
    "mov esp, ebp",
    "popad",
    "add esp, 8",
    "iretd",
    handler = sym handler,
);

/// Quello che gli stub lasciano in pila: registri di `pushad`, vettore, codice, ritorno.
#[repr(C)]
pub struct Frame {
    pub regs: [u32; 8],
    pub vector: u32,
    error: u32,
    eip: u32,
    cs: u32,
}

pub fn ticks() -> u32 {
    TICKS.load(Relaxed)
}

extern "C" fn handler(f: &mut Frame) {
    let probe = unsafe { addr_of!(PROBE).read_volatile() };
    if f.vector >= 32 {
        match f.vector {
            32 => _ = TICKS.fetch_add(1, Relaxed),
            33 => {
                let k = inb(0x60);
                if k < 0x80 {
                    KEY.store(k as u32, Relaxed); // rilascio (bit 7): si ignora
                }
            }
            _ => {}
        }
        if (40..48).contains(&f.vector) {
            outb(0xA0, 0x20);
        }
        if f.vector != 128 {
            outb(0x20, 0x20);
        }
        if f.cs & 3 == 3 {
            user::trap(f);
        }
        return;
    }
    if f.cs & 3 == 3 {
        user::trap(f);
        return;
    }
    if f.vector == 3 {
        return; // int3: si riprende
    }
    if f.vector == 14 && probe != 0 {
        f.eip = probe;
        unsafe { addr_of_mut!(PROBE).write_volatile(0) };
        return;
    }
    let cr2: u32;
    unsafe { asm!("mov {}, cr2", out(reg) cr2) };
    for (name, v) in [("ECCEZIONE ", f.vector), (" errore ", f.error), (" eip ", f.eip), (" cr2 ", cr2)] {
        serial(name);
        hex(v);
    }
    serial("\r\n");
    loop {
        unsafe { asm!("cli; hlt") }
    }
}

pub fn init() {
    extern "C" {
        fn isr0();
        fn isr128();
    }
    #[repr(C, packed)]
    struct Ptr(u16, u32);
    unsafe {
        let (base, limit) = (addr_of!(TSS) as u64, size_of::<[u32; 26]>() as u64 - 1);
        GDT[5] = limit | (base & 0xFF_FFFF) << 16 | 0x89 << 40 | (base >> 24) << 56;
        TSS[2] = 0x10;
        TSS[25] = (size_of::<[u32; 26]>() as u32) << 16;
        let gdt = Ptr(size_of::<[u64; 6]>() as u16 - 1, addr_of!(GDT) as u32);
        asm!("lgdt [{g}]", "push 8", "lea {t}, [2f]", "push {t}", "retf", "2:",
             "mov ds, {d:x}", "mov es, {d:x}", "mov ss, {d:x}", "mov fs, {d:x}", "mov gs, {d:x}",
             g = in(reg) &gdt, t = out(reg) _, d = in(reg) 0x10u32);
        asm!("ltr {0:x}", in(reg) 0x28u32);
        let gate = |a: u64, kind: u64| (a & 0xFFFF) | (8 << 16) | (kind << 40) | ((a >> 16) << 48);
        for (i, e) in (*addr_of_mut!(IDT)).iter_mut().enumerate().take(48) {
            *e = gate((isr0 as *const () as usize + i * 16) as u64, 0x8E);
        }
        IDT[128] = gate(isr128 as *const () as u64, 0xEE); // DPL 3: le app possono chiamarla
        let idt = Ptr(size_of::<[u64; 129]>() as u16 - 1, addr_of!(IDT) as u32);
        asm!("lidt [{}]", in(reg) &idt);
    }
    // I due PIC sui vettori 32..47, aperti solo timer e tastiera.
    for (port, v) in [(0x20, 0x11), (0xA0, 0x11), (0x21, 32), (0xA1, 40), (0x21, 4), (0xA1, 2), (0x21, 1), (0xA1, 1), (0x21, 0xFC), (0xA1, 0xFF)] {
        outb(port, v);
    }
    // PIT, canale 0: 1193182 / 11932 = 100 Hz.
    for (port, v) in [(0x43, 0x34), (0x40, 0x9C), (0x40, 0x2E)] {
        outb(port, v);
    }
}

#[derive(Clone, Copy)]
pub enum Access {
    Read,
    Write,
    Exec,
}

/// Vero se l'accesso a `addr` dà errore di pagina. `Exec` salta a `addr` senza toccare la pila.
pub fn faults(addr: u32, access: Access) -> bool {
    unsafe {
        let probe = addr_of_mut!(PROBE);
        match access {
            Access::Read => asm!("lea {t}, [2f]", "mov [{p}], {t}", "mov {t:e}, [{a}]", "2:",
                                 p = in(reg) probe, a = in(reg) addr, t = out(reg) _),
            Access::Write => asm!("lea {t}, [2f]", "mov [{p}], {t}", "mov byte ptr [{a}], 0x90", "2:",
                                  p = in(reg) probe, a = in(reg) addr, t = out(reg) _),
            Access::Exec => asm!("lea {t}, [2f]", "mov [{p}], {t}", "jmp {a}", "2:",
                                 p = in(reg) probe, a = in(reg) addr, t = out(reg) _),
        }
        let caught = probe.read_volatile() == 0;
        probe.write_volatile(0);
        caught
    }
}
