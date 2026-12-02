//! Core secondari (SMP): INIT-SIPI-SIPI a tutti, trampolino a 0x6000, poi modo a 64 bit con le
//! stesse tabelle di pagina del core di avvio. I core si contano e restano fermi (`cli; hlt`):
//! il monolite li conta nel registro quote; lo scheduler che li usa è il passo successivo.
use core::arch::{asm, global_asm};
use core::sync::atomic::{AtomicU32, Ordering};

const BASE: usize = 0x6000; // vettore SIPI 0x06; pagina libera (mem.rs: tabelle 0x1000..0x5000)
const MAX_AP: usize = 15;
const STACK: usize = 16 * 1024;

#[no_mangle]
static mut AP_CR0: u32 = 0;
#[no_mangle]
static mut AP_CR3: u32 = 0;
#[no_mangle]
static mut AP_CR4: u32 = 0;
#[no_mangle]
static mut AP_EFER: u32 = 0;
#[no_mangle]
static AP_TICKET: AtomicU32 = AtomicU32::new(0);
static READY: AtomicU32 = AtomicU32::new(0);
#[repr(align(16))]
struct Stacks([[u8; STACK]; MAX_AP]);
#[no_mangle]
static mut AP_STACKS: Stacks = Stacks([[0; STACK]; MAX_AP]);

global_asm!(
    ".att_syntax",
    // Trampolino a 16 bit: copiato a 0x6000, eseguito in modo reale. Solo dati letti dopo il PG.
    ".section .rodata.ap_tramp, \"a\"",
    ".code16",
    ".global ap_tramp_start, ap_tramp_end",
    "ap_tramp_start:",
    "cli",
    "xorw %ax, %ax",
    "movw %ax, %ds",
    "lgdtl 0x6000 + (ap_gdtp - ap_tramp_start)",
    "movl %cr0, %eax",
    "orl $1, %eax",
    "movl %eax, %cr0",
    "ljmpl $0x18, $ap_entry32",
    ".p2align 3",
    // Stessi selettori della GDT del kernel (0x08 codice 64, 0x10 dati) + 0x18 codice 32.
    "ap_gdt: .quad 0, 0x00af9a000000ffff, 0x00cf92000000ffff, 0x00cf9a000000ffff",
    "ap_gdtp: .word 31",
    ".long 0x6000 + (ap_gdt - ap_tramp_start)",
    "ap_tramp_end:",
    // Modo protetto a 32 bit, nel testo del kernel (RX anche dopo il PG con NX).
    ".text",
    ".code32",
    "ap_entry32:",
    "movw $0x10, %ax",
    "movw %ax, %ds",
    "movw %ax, %es",
    "movw %ax, %ss",
    "movl AP_CR4, %eax",
    "movl %eax, %cr4",
    "movl AP_CR3, %eax",
    "movl %eax, %cr3",
    "movl $0xC0000080, %ecx",
    "rdmsr",
    "orl AP_EFER, %eax",
    "wrmsr",
    "movl AP_CR0, %eax",
    "movl %eax, %cr0",
    "ljmpl $0x08, $ap_entry64",
    ".code64",
    "ap_entry64:",
    "movl $1, %edi",
    "lock xaddl %edi, AP_TICKET(%rip)",
    "cmpl ${max}, %edi",
    "jae 2f",
    "movl %edi, %eax",
    "incl %eax",
    "imulq ${stack}, %rax",
    "leaq AP_STACKS(%rip), %rsp",
    "addq %rax, %rsp",
    "call ap_main",
    "2: cli",
    "hlt",
    "jmp 2b",
    ".intel_syntax noprefix",
    max = const MAX_AP,
    stack = const STACK,
);

extern "C" {
    static ap_tramp_start: u8;
    static ap_tramp_end: u8;
}

#[no_mangle]
extern "C" fn ap_main(_id: u32) -> ! {
    crate::idt::load_idt();
    READY.fetch_add(1, Ordering::SeqCst);
    loop {
        // SAFETY: core fermo senza interrupt; solo INIT/NMI lo svegliano.
        unsafe { asm!("cli", "hlt", options(nomem, nostack)) };
    }
}

fn icr(apic: u64, lo: u32) {
    let r = |off: u64| (apic + off) as *mut u32;
    // SAFETY: base APIC mappata (apic::init l'ha verificata).
    unsafe {
        r(0x310).write_volatile(0);
        r(0x300).write_volatile(lo);
        while r(0x300).read_volatile() & (1 << 12) != 0 {}
    }
}

fn wait_us(us: u64) {
    let t = crate::timer::now_us();
    while crate::timer::now_us() < t + us {}
}

/// Avvia i core secondari. Restituisce i core attivi, compreso quello di avvio (almeno 1).
pub fn start() -> u32 {
    let apic = crate::apic::base();
    if apic == 0 {
        return 1;
    }
    // SAFETY: pagina 0x6000 libera e mappata identica; registri letti dal core di avvio.
    unsafe {
        let (src, end) = (&ap_tramp_start as *const u8, &ap_tramp_end as *const u8);
        core::ptr::copy_nonoverlapping(src, BASE as *mut u8, end as usize - src as usize);
        let (cr0, cr3, cr4): (u64, u64, u64);
        asm!("mov {}, cr0", out(reg) cr0, options(nomem, nostack));
        asm!("mov {}, cr3", out(reg) cr3, options(nomem, nostack));
        asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack));
        let (lo, _hi): (u32, u32);
        asm!("rdmsr", in("ecx") 0xC000_0080u32, out("eax") lo, out("edx") _hi, options(nomem, nostack));
        AP_CR0 = cr0 as u32;
        AP_CR3 = cr3 as u32;
        AP_CR4 = cr4 as u32;
        AP_EFER = lo & !(1 << 10); // LMA è in sola lettura
    }
    // INIT a tutti tranne sé (shorthand 0b11), poi due SIPI (Intel MP spec).
    icr(apic, 0x000C_4500);
    wait_us(10_000);
    for _ in 0..2 {
        icr(apic, 0x000C_4600 | (BASE >> 12) as u32);
        wait_us(200);
    }
    // Attesa fino a 100 ms o finché il conto non cambia per 20 ms.
    let (mut last, mut calm) = (0, 0);
    for _ in 0..100 {
        wait_us(1_000);
        let n = READY.load(Ordering::SeqCst);
        if n == last && n > 0 {
            calm += 1;
            if calm >= 20 {
                break;
            }
        } else {
            calm = 0;
        }
        last = n;
    }
    1 + READY.load(Ordering::SeqCst)
}
