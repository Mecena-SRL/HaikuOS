//! Eccezioni x86-64: GDT del kernel con TSS, IDT con i 32 vettori di eccezione.
//!
//! Prima di questo modulo ogni eccezione (#PF, #GP, #DF...) era un triplo fault: la macchina
//! ripartiva senza dire nulla. Ora:
//! - ogni eccezione stampa nome, codice d'errore, RIP, CS, RFLAGS, RSP, CR2 e i registri, su
//!   seriale e su schermo, poi ferma la CPU;
//! - il double fault gira su uno stack proprio (IST 1 nel TSS): anche con lo stack del kernel
//!   rotto (overflow) il messaggio esce;
//! - #BP (int3) e #DB riprendono l'esecuzione: servono alla prova all'avvio e a un debugger.

use core::arch::{asm, global_asm};
use core::ptr::{addr_of, addr_of_mut};

use crate::console::puts;
use crate::fpu::{fpu_in, fpu_load, fpu_out, fpu_poison, fpu_save};

/// Selettori della GDT del kernel.
pub const KERNEL_CS: u16 = 0x08;
pub const KERNEL_DS: u16 = 0x10;
const TSS_SEL: u16 = 0x40;
/// Selettori dell'app in ring 3 (RPL 3): dati a 0x28, codice a 64 bit a 0x30, a 32 bit a 0x20. Sono gli stessi numeri di Linux
/// e di Windows, e così le tre voci del thread (`tls`): un programma può averli scritti dentro.
pub const USER_DS: u16 = 0x28 | 3;
pub const USER_CS: u16 = 0x30 | 3;

#[repr(C, packed)]
struct Tss {
    _r0: u32,
    rsp: [u64; 3],
    _r1: u64,
    ist: [u64; 7],
    _r2: u64,
    _r3: u16,
    iomap: u16,
}

#[repr(C, align(16))]
struct Stack([u8; 16 * 1024]);

static mut DF_STACK: Stack = Stack([0; 16 * 1024]);
const TSS0: Tss = Tss { _r0: 0, rsp: [0; 3], _r1: 0, ist: [0; 7], _r2: 0, _r3: 0, iomap: 104 };
type Gdt = [u64; 16];
/// Le voci del thread: selettori 0x63, 0x6B e 0x73.
const TLS: usize = 12;
/// GDT e TSS del core 0, da soli in una pagina: la finestra dei programmi Linux (`linux.rs`) la mostra
/// anche a un altro indirizzo, senza portarsi dietro altro del kernel.
#[repr(C, align(4096))]
pub struct Head {
    gdt: Gdt,
    tss: Tss,
}
impl Head {
    pub const NEW: Head = Head { gdt: GDT0, tss: TSS0 };
}
static mut HEAD: Head = Head::NEW;

/// null, codice 64 bit, dati, poi quelli delle app (DPL 3): codice a 32 bit, dati, codice a 64 bit. Il TSS (16 byte) lo mette `load`.
const GDT0: Gdt = {
    let mut g = [0; 16];
    (g[1], g[2]) = (0x00af_9b00_0000_ffff, 0x00cf_9300_0000_ffff);
    (g[4], g[5], g[6]) = (0x00cf_fb00_0000_ffff, 0x00cf_f300_0000_ffff, 0x00af_fb00_0000_ffff);
    g
};

/// Core logici con GDT e TSS propri (il TSS non si condivide: `ltr` lo segna occupato).
/// Il limite è quello delle maschere di core (`haiku_sched::cores::Mask`).
pub const CPUS: usize = haiku_sched::cores::MASK_BITS;
#[repr(C, align(16))]
struct SmallStack([u8; 4096]);
static mut AP_TSS: [Tss; CPUS] = [TSS0; CPUS];
static mut AP_GDT: [Gdt; CPUS] = [GDT0; CPUS];
static mut AP_DF: [SmallStack; CPUS] = [const { SmallStack([0; 4096]) }; CPUS];

#[repr(C, packed)]
struct Pointer {
    limit: u16,
    base: u64,
}

#[derive(Clone, Copy)]
#[repr(C)]
struct Gate {
    off_lo: u16,
    sel: u16,
    ist: u8,
    attr: u8,
    off_mid: u16,
    off_hi: u32,
    _r: u32,
}

const MISSING: Gate = Gate { off_lo: 0, sel: 0, ist: 0, attr: 0, off_mid: 0, off_hi: 0, _r: 0 };
/// 32 eccezioni + interrupt dell'APIC (apic.rs): timer a 32, spurio a 47.
/// Fino a 0x80: chiamata di sistema delle app in ring 3 (user.rs).
pub const NGATES: usize = 0x81;
static mut IDT: [Gate; NGATES] = [MISSING; NGATES];

// Stub per vettore: chi non ha codice d'errore ne spinge uno finto (0), così il frame è uguale
// per tutti. Poi il numero di vettore e il salto alla parte comune.
// Vettori con codice d'errore: 8, 10, 11, 12, 13, 14, 17, 21, 29, 30.
global_asm!(
    ".macro EXC_STUB v, err",
    ".global exc_stub_\\v",
    "exc_stub_\\v:",
    ".if \\err == 0",
    "push 0",
    ".endif",
    "push \\v",
    "jmp exc_common",
    ".endm",
    "EXC_STUB 0,0", "EXC_STUB 1,0", "EXC_STUB 2,0", "EXC_STUB 3,0",
    "EXC_STUB 4,0", "EXC_STUB 5,0", "EXC_STUB 6,0", "EXC_STUB 7,0",
    "EXC_STUB 8,1", "EXC_STUB 9,0", "EXC_STUB 10,1", "EXC_STUB 11,1",
    "EXC_STUB 12,1", "EXC_STUB 13,1", "EXC_STUB 14,1", "EXC_STUB 15,0",
    "EXC_STUB 16,0", "EXC_STUB 17,1", "EXC_STUB 18,0", "EXC_STUB 19,0",
    "EXC_STUB 20,0", "EXC_STUB 21,1", "EXC_STUB 22,0", "EXC_STUB 23,0",
    "EXC_STUB 24,0", "EXC_STUB 25,0", "EXC_STUB 26,0", "EXC_STUB 27,0",
    "EXC_STUB 28,0", "EXC_STUB 29,1", "EXC_STUB 30,1", "EXC_STUB 31,0",
    // Tabella degli indirizzi degli stub, letta da `init`.
    ".section .rodata",
    ".balign 8",
    ".global exc_stub_table",
    "exc_stub_table:",
    ".irp n, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31",
    ".quad exc_stub_\\n",
    ".endr",
    ".text",
    // Parte comune: salva i registri, chiama Rust con il puntatore al frame, ripristina.
    "exc_common:",
    "push rax", "push rbx", "push rcx", "push rdx", "push rsi", "push rdi", "push rbp",
    "push r8", "push r9", "push r10", "push r11", "push r12", "push r13", "push r14", "push r15",
    "cld",
    "mov rdi, rsp",
    fpu_in!(),
    "call exception_entry",
    fpu_out!(),
    "pop r15", "pop r14", "pop r13", "pop r12", "pop r11", "pop r10", "pop r9", "pop r8",
    "pop rbp", "pop rdi", "pop rsi", "pop rdx", "pop rcx", "pop rbx", "pop rax",
    "add rsp, 16",
    // Verso un'app si passa sempre da `to_user` (kpti.rs).
    "test byte ptr [rsp + 8], 3", "jnz to_user",
    "iretq",
);

extern "C" {
    static exc_stub_table: [u64; 32];
}

/// Registri salvati da `exc_common`, nell'ordine in cui stanno sullo stack.
#[repr(C)]
pub struct Frame {
    pub r15: u64,
    pub r14: u64,
    pub r13: u64,
    pub r12: u64,
    pub r11: u64,
    pub r10: u64,
    pub r9: u64,
    pub r8: u64,
    pub rbp: u64,
    pub rdi: u64,
    pub rsi: u64,
    pub rdx: u64,
    pub rcx: u64,
    pub rbx: u64,
    pub rax: u64,
    pub vector: u64,
    pub error: u64,
    pub rip: u64,
    pub cs: u64,
    pub rflags: u64,
    pub rsp: u64,
    pub ss: u64,
}

const NAMES: [&str; 32] = [
    "#DE divisione per zero",
    "#DB debug",
    "NMI",
    "#BP breakpoint",
    "#OF overflow",
    "#BR fuori limiti",
    "#UD istruzione non valida",
    "#NM FPU assente",
    "#DF double fault",
    "coprocessore",
    "#TS TSS non valido",
    "#NP segmento assente",
    "#SS errore di stack",
    "#GP protezione generale",
    "#PF errore di pagina",
    "riservato",
    "#MF errore x87",
    "#AC allineamento",
    "#MC machine check",
    "#XM errore SIMD",
    "#VE virtualizzazione",
    "#CP protezione del controllo",
    "riservato", "riservato", "riservato", "riservato", "riservato", "riservato",
    "#HV iniezione hypervisor",
    "#VC comunicazione VMM",
    "#SX sicurezza",
    "riservato",
];

/// Eccezioni da cui si riprende: breakpoint e debug.
fn resumable(v: u64) -> bool {
    v == 1 || v == 3
}

static mut BREAKPOINTS: u32 = 0;

/// Breakpoint gestiti dall'avvio (per la prova).
pub fn breakpoints() -> u32 {
    unsafe { *addr_of!(BREAKPOINTS) }
}

pub fn put_hex(v: u64) {
    let mut buf = [b'0'; 18];
    buf[1] = b'x';
    for i in 0..16 {
        let d = (v >> ((15 - i) * 4)) & 0xf;
        buf[2 + i] = if d < 10 { b'0' + d as u8 } else { b'a' + d as u8 - 10 };
    }
    puts(unsafe { core::str::from_utf8_unchecked(&buf) });
}

fn field(name: &str, v: u64) {
    puts(name);
    put_hex(v);
}

#[no_mangle]
pub extern "C" fn exception_entry(f: &mut Frame) {
    let v = f.vector;
    if v == 2 && crate::unimem::on_nmi() {
        return;
    }
    // Pagina assente: può essere memoria unificata, da portare in RAM (di un'app o del kernel).
    if v == 14 && f.error & 1 == 0 {
        let va: u64;
        unsafe { asm!("mov {}, cr2", out(reg) va, options(nomem, nostack)) };
        if if f.cs & 3 == 3 { crate::user::page_in(va) } else { crate::unimem::kernel_fault(va) } {
            return;
        }
    }
    if v == 13 && f.cs & 3 == 0 {
        if let Some(to) = crate::microcode::trapped(f.rip) {
            f.rip = to;
            return;
        }
    }
    if f.cs & 3 == 3 {
        // Guasto di un'app in ring 3: si ferma solo l'app, il sistema continua.
        let cr2: u64;
        unsafe { asm!("mov {}, cr2", out(reg) cr2, options(nomem, nostack)) };
        crate::user::fault(v, f.rip, cr2);
    }
    if resumable(v) {
        unsafe { *addr_of_mut!(BREAKPOINTS) += 1 };
        puts("[exc] ");
        puts(NAMES[v as usize & 31]);
        field(" a rip=", f.rip);
        puts(", ripreso\n");
        return;
    }
    let cr2: u64;
    unsafe { asm!("mov {}, cr2", out(reg) cr2, options(nomem, nostack)) };
    crate::console::quiet(false);
    puts("\n[ECCEZIONE] ");
    puts(NAMES[v as usize & 31]);
    puts(" (vettore ");
    crate::console::put_dec(v as u32);
    puts(")\n");
    field("  errore=", f.error);
    field(" rip=", f.rip);
    field(" cs=", f.cs);
    puts("\n");
    field("  rflags=", f.rflags);
    field(" rsp=", f.rsp);
    field(" ss=", f.ss);
    puts("\n");
    if v == 14 {
        field("  cr2=", cr2);
        puts(if f.error & 1 == 0 { " pagina assente" } else { " violazione di protezione" });
        puts(if f.error & 2 != 0 { ", scrittura" } else { ", lettura" });
        puts(if f.error & 16 != 0 { ", esecuzione" } else { "" });
        puts("\n");
    }
    field("  rax=", f.rax);
    field(" rbx=", f.rbx);
    field(" rcx=", f.rcx);
    field(" rdx=", f.rdx);
    puts("\n");
    field("  rsi=", f.rsi);
    field(" rdi=", f.rdi);
    field(" rbp=", f.rbp);
    puts("\n[ECCEZIONE] sistema fermo\n");
    loop {
        unsafe { asm!("cli; hlt", options(nomem, nostack)) };
    }
}

/// GDT con il TSS di questo core, CS/DS ricaricati, `ltr`. `df_top`: stack del double fault (IST 1).
unsafe fn load(gdt: *mut Gdt, tss: *mut Tss, df_top: u64) {
    (*tss).ist[0] = df_top;
    let base = tss as u64;
    let limit = core::mem::size_of::<Tss>() as u64 - 1;
    let gdt = &mut *gdt;
    gdt[TSS_SEL as usize / 8] = (limit & 0xffff)
        | (base & 0xff_ffff) << 16
        | 0x89 << 40 // presente, TSS a 64 bit disponibile
        | ((limit >> 16) & 0xf) << 48
        | ((base >> 24) & 0xff) << 56;
    gdt[TSS_SEL as usize / 8 + 1] = base >> 32;
    let gp = Pointer { limit: (core::mem::size_of::<Gdt>() - 1) as u16, base: gdt.as_ptr() as u64 };
    asm!(
        "lgdt [{gp}]",
        // Ricarica CS con un ritorno lontano, poi i segmenti dati.
        "push {cs}",
        "lea {tmp}, [rip + 2f]",
        "push {tmp}",
        "retfq",
        "2:",
        "mov ds, {ds:x}",
        "mov es, {ds:x}",
        "mov ss, {ds:x}",
        "ltr {tss:x}",
        gp = in(reg) &gp,
        cs = in(reg) KERNEL_CS as u64,
        ds = in(reg) KERNEL_DS as u64,
        tss = in(reg) TSS_SEL as u64,
        tmp = out(reg) _,
    );
}

/// Core secondario `cpu` (1..CPUS): GDT e TSS propri, poi la IDT comune.
pub fn init_ap(cpu: usize) {
    assert!((1..CPUS).contains(&cpu));
    // SAFETY: ogni core tocca solo le proprie voci, una volta all'avvio.
    unsafe {
        if crate::kpti::window() {
            // GDT e TSS dove li vede anche un'app: la CPU li legge a ogni trappola.
            let h = crate::kpti::head(cpu);
            load(addr_of_mut!((*h).gdt), addr_of_mut!((*h).tss), fault_stack(cpu));
        } else {
            load(addr_of_mut!(AP_GDT[cpu]), addr_of_mut!(AP_TSS[cpu]), fault_stack(cpu));
        }
    }
    load_idt();
    crate::kpti::cpu_init(cpu);
}

/// Cima dello stack del double fault del core `cpu`.
pub fn fault_stack(cpu: usize) -> u64 {
    // SAFETY: solo indirizzi.
    unsafe {
        if cpu == 0 { addr_of!(DF_STACK) as u64 + core::mem::size_of::<Stack>() as u64 } else { addr_of!(AP_DF[cpu]) as u64 + 4096 }
    }
}

/// Carica GDT, TSS e IDT. Va chiamata presto, prima di qualsiasi codice che possa fallire.
pub fn init() {
    unsafe {
        load(addr_of_mut!(HEAD.gdt), addr_of_mut!(HEAD.tss), fault_stack(0));

        let table = &*addr_of!(exc_stub_table);
        let idt = &mut *addr_of_mut!(IDT);
        for (v, gate) in idt.iter_mut().enumerate().take(32) {
            let h = table[v];
            *gate = Gate {
                off_lo: h as u16,
                sel: KERNEL_CS,
                // Double fault e machine check sullo stack dedicato.
                ist: if v == 8 || v == 18 { 1 } else { 0 },
                attr: 0x8E, // presente, DPL 0, interrupt gate
                off_mid: (h >> 16) as u16,
                off_hi: (h >> 32) as u32,
                _r: 0,
            };
        }
        let ip = Pointer { limit: (core::mem::size_of::<[Gate; NGATES]>() - 1) as u16, base: idt.as_ptr() as u64 };
        asm!("lidt [{}]", in(reg) &ip, options(nostack));
    }
}

/// Core secondari: stessa IDT del core di avvio (la GDT del trampolino ha gli stessi selettori).
pub fn load_idt() {
    if crate::kpti::load_idt() {
        return;
    }
    unsafe {
        let idt = &*addr_of!(IDT);
        let ip = Pointer { limit: (core::mem::size_of::<[Gate; NGATES]>() - 1) as u16, base: idt.as_ptr() as u64 };
        asm!("lidt [{}]", in(reg) &ip, options(nostack));
    }
}

/// Installa un gestore di interrupt (vettori 32..47), DPL 0, stack corrente.
pub fn set_irq(v: usize, h: u64) {
    assert!((32..NGATES).contains(&v));
    // SAFETY: un solo core; il gate si scrive prima di abilitare la sorgente dell'interrupt.
    unsafe {
        (*addr_of_mut!(IDT))[v] = Gate { off_lo: h as u16, sel: KERNEL_CS, ist: 0, attr: 0x8E, off_mid: (h >> 16) as u16, off_hi: (h >> 32) as u32, _r: 0 };
    }
    crate::kpti::sync();
}

/// Indice logico del core che chiama (0 = core di avvio), dalla GDT caricata: ogni core ha la sua.
pub fn cpu() -> usize {
    let mut p = Pointer { limit: 0, base: 0 };
    // SAFETY: `sgdt` scrive 10 byte in `p`.
    unsafe { asm!("sgdt [{}]", in(reg) &mut p, options(nostack)) };
    let base = p.base;
    if let Some(c) = crate::kpti::cpu_of(base) {
        return c;
    }
    let first = addr_of!(AP_GDT) as u64;
    let size = core::mem::size_of::<Gdt>() as u64;
    if (first..first + size * CPUS as u64).contains(&base) { ((base - first) / size) as usize } else { 0 }
}

/// Stack del kernel usato quando un'app in ring 3 entra nel kernel (TSS.RSP0) sul core che chiama.
/// Ogni core lo imposta prima di entrare in ring 3.
pub fn set_rsp0(top: u64) {
    // SAFETY: solo il TSS di questo core; letto dalla CPU al passaggio ring 3 → ring 0.
    unsafe { (*tss()).rsp[0] = top }
}

/// TSS del core che chiama.
fn tss() -> *mut Tss {
    // SAFETY: solo indirizzi.
    unsafe {
        match cpu() {
            0 => addr_of_mut!(HEAD.tss),
            c if crate::kpti::window() => addr_of_mut!((*crate::kpti::head(c)).tss),
            c => addr_of_mut!(AP_TSS[c]),
        }
    }
}

/// Le tre voci del thread che sta per girare sul core che chiama. Chi le cambia ricarica FS e GS.
///
/// # Safety
/// Solo descrittori di dati del ring 3 (`haiku_cushion::Cpu::tidy`).
pub unsafe fn tls(v: &[u64; 3]) {
    let g = &mut *match cpu() {
        0 => addr_of_mut!(HEAD.gdt),
        c if crate::kpti::window() => addr_of_mut!((*crate::kpti::head(c)).gdt),
        c => addr_of_mut!(AP_GDT[c]),
    };
    g[TLS..TLS + 3].copy_from_slice(v);
}

/// Stack `n` (1..=7) della IST del core che chiama.
pub fn set_ist(n: usize, top: u64) {
    // SAFETY: come `set_rsp0`; il gate che lo usa si carica dopo.
    unsafe { (*tss()).ist[n - 1] = top }
}

/// Gate di interrupt verso `h`, chiamabile dal ring `dpl`, sullo stack `ist` (0 = quello corrente).
pub fn gate(h: u64, dpl: u64, ist: u64) -> [u64; 2] {
    [h & 0xffff | (KERNEL_CS as u64) << 16 | ist << 32 | (0x8E | dpl << 5) << 40 | (h >> 16 & 0xffff) << 48, h >> 32]
}

/// Pagina con GDT e TSS del core 0.
pub fn head() -> u64 {
    addr_of!(HEAD) as u64
}

/// GDT e TSS del core 0 letti dalla CPU all'indirizzo `at`, dove la stessa pagina è mappata anche nelle
/// tabelle dei programmi Linux. Dal core 0, dopo `init`.
pub fn alias(at: u64) {
    let tss = at + core::mem::offset_of!(Head, tss) as u64;
    let gp = Pointer { limit: (core::mem::size_of::<Gdt>() - 1) as u16, base: at };
    // SAFETY: stessa memoria di prima, vista da un altro indirizzo; `ltr` vuole il TSS segnato libero.
    unsafe {
        let g = &mut (*addr_of_mut!(HEAD)).gdt;
        let (lo, hi) = (TSS_SEL as usize / 8, TSS_SEL as usize / 8 + 1);
        g[lo] = g[lo] & !(0xff_ffff << 16 | 0xff << 40 | 0xff << 56) | (tss & 0xff_ffff) << 16 | 0x89 << 40 | (tss >> 24 & 0xff) << 56;
        g[hi] = tss >> 32;
        asm!("lgdt [{}]", "ltr {:x}", in(reg) &gp, in(reg) TSS_SEL as u64);
    }
}

/// Gestore installato per il vettore `v`, 0 se manca.
pub fn handler(v: usize) -> u64 {
    // SAFETY: tabella scritta all'avvio, qui solo letta.
    let g = unsafe { (*addr_of!(IDT)).get(v).copied().unwrap_or(MISSING) };
    g.off_lo as u64 | (g.off_mid as u64) << 16 | (g.off_hi as u64) << 32
}

/// Tabella di 256 gate verso `at(v)`; quelli senza gestore restano assenti.
pub fn fill(t: &mut [[u64; 2]; 256], at: impl Fn(usize) -> Option<u64>) {
    for (v, g) in t.iter_mut().enumerate() {
        *g = at(v).map_or([0; 2], |h| gate(h, 0, 0));
    }
}

/// Carica la tabella delle interruzioni che sta all'indirizzo `base` (una pagina).
pub fn load_table(base: u64) {
    // SAFETY: tabella preparata da `fill`.
    unsafe { asm!("lidt [{}]", in(reg) &Pointer { limit: 4095, base }, options(nostack)) };
}

/// Gate chiamabile dal ring 3 (DPL 3, interrupt gate: interrupt disattivati nel gestore).
pub fn set_user_gate(v: usize, h: u64) {
    // SAFETY: un solo core; scritto prima che un'app possa girare.
    unsafe {
        (*addr_of_mut!(IDT))[v] = Gate { off_lo: h as u16, sel: KERNEL_CS, ist: 0, attr: 0xEE, off_mid: (h >> 16) as u16, off_hi: (h >> 32) as u32, _r: 0 };
    }
    crate::kpti::sync();
}

/// `iretq` verso l'istruzione dopo: riaccende gli NMI su questo core. Mai dentro un gestore di NMI.
pub fn unmask_nmi() {
    // SAFETY: torna qui con gli stessi stack, selettori e flag.
    unsafe {
        asm!("mov {0}, rsp", "push {ds}", "push {0}", "pushfq", "push {cs}", "lea {0}, [rip + 2f]", "push {0}", "iretq", "2:",
            out(reg) _, ds = const KERNEL_DS as u64, cs = const KERNEL_CS as u64);
    }
}

/// Prova: un breakpoint deve passare dal gestore e tornare qui, coi registri vettoriali di prima.
pub fn self_test() -> bool {
    let before = breakpoints();
    crate::fpu::keep(0) && breakpoints() == before + 1
}
