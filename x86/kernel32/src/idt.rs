//! GDT nostra (quella del loader sta in RAM che poi si riusa) ed eccezioni: chi sbaglia si legge sulla seriale.
use crate::{hex, serial};
use core::arch::{asm, global_asm};
use core::ptr::{addr_of, addr_of_mut};

/// Indirizzo da cui riprendere se l'accesso provato da `probe` fallisce. 0 = nessuna prova in corso.
static mut PROBE: u32 = 0;
static mut GDT: [u64; 3] = [0, 0x00CF_9A00_0000_FFFF, 0x00CF_9200_0000_FFFF];
static mut IDT: [u64; 32] = [0; 32];

// Uno stub per vettore, di 16 byte: dove la CPU non mette un codice d'errore si mette 0.
global_asm!(
    ".section .text",
    ".balign 16",
    "isr0:",
    ".set v, 0",
    ".rept 32",
    ".balign 16",
    ".if v != 8 && v != 10 && v != 11 && v != 12 && v != 13 && v != 14 && v != 17 && v != 21",
    "push 0",
    ".endif",
    "push v",
    "jmp isr_common",
    ".set v, v + 1",
    ".endr",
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
struct Frame {
    regs: [u32; 8],
    vector: u32,
    error: u32,
    eip: u32,
}

extern "C" fn handler(f: &mut Frame) {
    let probe = unsafe { addr_of!(PROBE).read_volatile() };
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
    }
    #[repr(C, packed)]
    struct Ptr(u16, u32);
    unsafe {
        let gdt = Ptr(size_of::<[u64; 3]>() as u16 - 1, addr_of!(GDT) as u32);
        asm!("lgdt [{g}]", "push 8", "lea {t}, [2f]", "push {t}", "retf", "2:",
             "mov ds, {d:x}", "mov es, {d:x}", "mov ss, {d:x}", "mov fs, {d:x}", "mov gs, {d:x}",
             g = in(reg) &gdt, t = out(reg) _, d = in(reg) 0x10u32);
        for (i, e) in (*addr_of_mut!(IDT)).iter_mut().enumerate() {
            let a = (isr0 as *const () as usize + i * 16) as u64;
            *e = (a & 0xFFFF) | (8 << 16) | (0x8E << 40) | ((a >> 16) << 48);
        }
        let idt = Ptr(size_of::<[u64; 32]>() as u16 - 1, addr_of!(IDT) as u32);
        asm!("lidt [{}]", in(reg) &idt);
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
