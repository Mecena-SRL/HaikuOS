//! Macchina virtuale (docs/macchina-virtuale.md): nel kernel solo entrare e uscire dall'ospite (AMD-V con
//! tabelle annidate) e la sua memoria. L'hardware finto lo fa il gestore in ring 3 (`apps/vm`), che non
//! tocca il VMCB: scrive uno `Stato`, qui lo si copia.
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::arch::{asm, global_asm, x86_64::__cpuid};

use haiku_cushion::Fpu;

use crate::fpu::{fpu_load, fpu_poison, fpu_save};
use crate::processo::Processo;
use crate::{console, paging, timer, unimem, user};

#[path = "../../../vm/src/abi.rs"]
pub mod abi;
use abi::*;

/// Spazio del processo del gestore fra quelli grandi (`paging::big_space`).
const QUALE: usize = 3;
const EFER: u32 = 0xC000_0080;
const VM_CR: u32 = 0xC001_0114;
const HSAVE: u32 = 0xC001_0117;
const SVME: u64 = 1 << 12;

// Scostamenti nel VMCB (AMD APM vol. 2, appendice B).
const INTERCETTA: usize = 0x0C;
const IOPM: usize = 0x40;
const MSRPM: usize = 0x48;
const ASID: usize = 0x58;
const VINTR: usize = 0x60;
const OMBRA: usize = 0x68;
const CODICE: usize = 0x70;
const INFO1: usize = 0x78;
const INFO2: usize = 0x80;
const PENDENTE: usize = 0x88;
const ANNIDATE: usize = 0x90;
const INIETTA: usize = 0xA8;
const NCR3: usize = 0xB0;
const SEG: usize = 0x400;
const CPL: usize = 0x4CB;
const R_EFER: usize = 0x4D0;
const CR4: usize = 0x548;
const CR3: usize = 0x550;
const CR0: usize = 0x558;
const DR7: usize = 0x560;
const DR6: usize = 0x568;
const RFLAGS: usize = 0x570;
const RIP: usize = 0x578;
const RSP: usize = 0x5D8;
const RAX: usize = 0x5F8;
const CR2: usize = 0x640;
const G_PAT: usize = 0x668;

#[repr(C, align(4096))]
struct Pagina([u64; 512]);

/// Tutto ciò che la CPU legge per far girare l'ospite: solo del kernel.
#[repr(C, align(4096))]
struct Svm {
    vmcb: [u8; 4096],
    casa: [u8; 4096],
    macchina_vera: [u8; 4096],
    iopm: [u8; 3 * 4096],
    msrpm: [u8; 2 * 4096],
    fpu: Fpu,
}

impl Svm {
    fn u64(&mut self, at: usize) -> &mut u64 {
        // SAFETY: `at` è uno scostamento fisso, allineato, dentro il VMCB.
        unsafe { &mut *self.vmcb.as_mut_ptr().add(at).cast() }
    }
}

fn pa<T>(p: *const T) -> u64 {
    unimem::phys(p as u64)
}

fn rdmsr(n: u32) -> u64 {
    let (lo, hi): (u32, u32);
    // SAFETY: MSR che la CPU ha (controllato da `svm`).
    unsafe { asm!("rdmsr", in("ecx") n, out("eax") lo, out("edx") hi, options(nostack)) };
    u64::from(hi) << 32 | u64::from(lo)
}

fn wrmsr(n: u32, v: u64) {
    // SAFETY: come `rdmsr`; EFER.SVME e l'area dell'ospite non cambiano il resto del kernel.
    unsafe { asm!("wrmsr", in("ecx") n, in("eax") v as u32, in("edx") (v >> 32) as u32, options(nostack)) };
}

/// AMD-V con le tabelle annidate, non spento dal firmware.
fn svm() -> bool {
    __cpuid(0x8000_0000).eax >= 0x8000_000A && __cpuid(0x8000_0001).ecx & 4 != 0 && __cpuid(0x8000_000A).edx & 1 != 0 && rdmsr(VM_CR) & 1 << 4 == 0
}

/// Una macchina virtuale col suo gestore.
struct Vm {
    p: Processo,
    cpu: Box<Svm>,
    info: Concessione,
    /// Memoria dell'ospite e file, pagine sparse, e tabelle: vivono con la macchina.
    _pagine: Vec<Box<Pagina>>,
    _tabelle: Vec<Box<paging::Table>>,
    _annidate: Vec<Box<Pagina>>,
}

static mut VM: Option<Box<Vm>> = None;
static ATTIVA: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

fn vm() -> Option<&'static mut Vm> {
    // SAFETY: una macchina sola, chiamata dal core 0; le sue trappole arrivano sullo stesso core.
    unsafe { (*core::ptr::addr_of_mut!(VM)).as_deref_mut() }
}

/// Il processo in ring 3 che sta girando è il gestore.
pub fn attivo() -> bool {
    ATTIVA.load(core::sync::atomic::Ordering::Relaxed)
}

/// Tabelle annidate: l'indirizzo `i * 4096` dell'ospite è la pagina `pagine[i]`. Torna radice e tabelle.
fn annida(pagine: &[u64]) -> (u64, Vec<Box<Pagina>>) {
    // P, scrivibile, utente: per le tabelle annidate ogni accesso dell'ospite è «utente».
    const PWU: u64 = 7;
    let mut tutte = Vec::new();
    let mut piano: Vec<u64> = pagine.to_vec();
    let mut radice = 0;
    for _ in 0..4 {
        let su: Vec<u64> = piano
            .chunks(512)
            .map(|c| {
                let mut t = Box::new(Pagina([0; 512]));
                t.0.iter_mut().zip(c).for_each(|(e, &a)| *e = a | PWU);
                radice = pa(&*t as *const Pagina);
                tutte.push(t);
                radice
            })
            .collect();
        piano = su;
    }
    (radice, tutte)
}

/// `n` pagine a zero, sparse: vengono dalla riserva dei programmi Linux e dalla memoria unificata
/// (l'allocatore del kernel, a pagina intera), e ci tornano quando la macchina si spegne.
fn prendi(n: usize, pagine: &mut Vec<Box<Pagina>>) -> Option<Vec<u64>> {
    (0..n)
        .map(|_| {
            // SAFETY: misura non nulla; `alloc_zeroed` dà una `Pagina` valida o nulla.
            let p = unsafe { alloc::alloc::alloc_zeroed(core::alloc::Layout::new::<Pagina>()) }.cast::<Pagina>();
            if p.is_null() {
                return None;
            }
            // SAFETY: appena allocata con la disposizione di `Pagina`.
            pagine.push(unsafe { Box::from_raw(p) });
            Some(pa(p))
        })
        .collect()
}

/// Prepara una macchina con `mb` di memoria per il Linux `kernel` + `initrd`; `gestore` è `apps/vm`.
pub fn avvia(gestore: &[u8], kernel: &[u8], initrd: &[u8], riga: &[u8], mb: usize) -> Result<(), &'static str> {
    const POCA: &str = "memoria insufficiente";
    if !svm() {
        return Err("il processore non ha AMD-V con tabelle annidate (o è spento nel firmware)");
    }
    let p = Processo::carica(QUALE, gestore, (0, 0), &[], &[]).ok_or("il gestore non si carica")?;
    // SAFETY: tutti zeri è uno stato valido.
    let cpu: Box<Svm> = unsafe { Box::new_zeroed().assume_init() };
    let mut v = Box::new(Vm { p, cpu, info: Concessione::default(), _pagine: Vec::new(), _tabelle: Vec::new(), _annidate: Vec::new() });
    // File del gestore, di seguito: kernel, initrd, riga di comando.
    let file = [kernel, initrd, riga];
    let mut da = [0usize; 4];
    for i in 0..3 {
        da[i + 1] = da[i] + file[i].len().next_multiple_of(4096);
    }
    // 16 MB restano agli altri.
    if crate::mem::frames_free() < da[3] / 4096 + (mb << 8) + 4096 {
        return Err(POCA);
    }
    let copie = prendi(da[3] / 4096, &mut v._pagine).ok_or(POCA)?;
    for (i, f) in file.iter().enumerate() {
        for (k, pezzo) in f.chunks(4096).enumerate() {
            let dst = v._pagine[da[i] / 4096 + k].0.as_mut_ptr().cast::<u8>();
            // SAFETY: pagina intera, `pezzo` non la supera.
            unsafe { core::ptr::copy_nonoverlapping(pezzo.as_ptr(), dst, pezzo.len()) };
        }
    }
    let ram = prendi(mb << 8, &mut v._pagine).ok_or(POCA)?;
    let (su_ram, su_file) = (paging::USER_BASE + (1 << 30), paging::USER_BASE + (2 << 30));
    v._tabelle = paging::big_lent(QUALE, 1, &ram, true).ok_or(POCA)?;
    v._tabelle.extend(paging::big_lent(QUALE, 2, &copie, false).ok_or(POCA)?);
    let (radice, annidate) = annida(&ram);
    v._annidate = annidate;
    let zona = |i: usize| (su_file + da[i] as u64, file[i].len() as u64);
    v.info = Concessione { op: 0, tasto: u64::MAX, ram: (su_ram, (mb as u64) << 20), kernel: zona(0), initrd: zona(1), riga: zona(2) };

    let c = &mut *v.cpu;
    c.iopm.fill(0xFF);
    c.msrpm.fill(0xFF);
    // Passano diritti solo gli MSR che `vmload`/`vmsave` cambiano con noi: SYSENTER, syscall, FS e GS.
    for n in [0x174u32, 0x175, 0x176, 0xC000_0081, 0xC000_0082, 0xC000_0083, 0xC000_0084, 0xC000_0100, 0xC000_0101, 0xC000_0102] {
        let at = if n < 0x2000 { 0 } else { 0x800 };
        let bit = (n & 0x1FFF) as usize * 2;
        c.msrpm[at + bit / 8] &= !(3 << (bit % 8));
    }
    // INTR, NMI, INIT, CPUID, HLT, porte, MSR, triplo guasto.
    let prima: u32 = 1 | 1 << 1 | 1 << 3 | 1 << 18 | 1 << 24 | 1 << 27 | 1 << 28 | 1 << 31;
    // VMRUN, VMMCALL, VMLOAD, VMSAVE, STGI, CLGI, SKINIT, MONITOR, MWAIT, XSETBV; poi INVLPGA (sopra).
    let seconda: u32 = 0x7F | 1 << 10 | 1 << 11 | 1 << 13;
    *c.u64(INTERCETTA) = u64::from(prima | 1 << 26) | u64::from(seconda) << 32;
    *c.u64(IOPM) = pa(c.iopm.as_ptr());
    *c.u64(MSRPM) = pa(c.msrpm.as_ptr());
    // ASID 1, TLB svuotata a ogni ingresso: una macchina sola, niente da conservare.
    *c.u64(ASID) = 1 | 1 << 32;
    *c.u64(ANNIDATE) = 1;
    *c.u64(NCR3) = radice;
    *c.u64(DR6) = 0xFFFF_0FF0;
    *c.u64(DR7) = 0x400;
    // SAFETY: stato di partenza valido per `xrstor`.
    c.fpu = unsafe { core::mem::transmute::<[u8; 832], Fpu>(clean()) };
    // SAFETY: nessuna macchina in corso.
    unsafe { *core::ptr::addr_of_mut!(VM) = Some(v) };
    Ok(())
}

fn clean() -> [u8; 832] {
    let mut b = [0u8; 832];
    (b[0], b[1], b[24], b[25]) = (0x7F, 0x03, 0x80, 0x1F);
    b
}

/// Spegne la macchina e rende la memoria.
pub fn spegni() {
    // SAFETY: il gestore non sta girando.
    unsafe { *core::ptr::addr_of_mut!(VM) = None };
}

/// Un giro della macchina (circa 10 ms); `tasto` va nella seriale dell'ospite. `None` = non c'è o si è
/// spenta, e non c'è più.
pub fn passo(tasto: Option<u8>) -> Option<u64> {
    let v = vm()?;
    v.info.tasto = tasto.map_or(u64::MAX, u64::from);
    let size = core::mem::size_of::<Concessione>() as u64;
    let at = (v.p.rsp + 8 - size) & !15;
    let dst = v.p.bytes(at, size)?.as_ptr() as *mut Concessione;
    // SAFETY: memoria del processo, fermo, allineata a 16.
    unsafe { dst.write(v.info) };
    ATTIVA.store(true, core::sync::atomic::Ordering::Relaxed);
    let esito = user::run_driver(v.p.cr3, v.p.entry, at - 8, at, 2000);
    ATTIVA.store(false, core::sync::atomic::Ordering::Relaxed);
    v.info.op = 1;
    let esito = esito.filter(|&e| e != SPENTO);
    if esito.is_none() {
        spegni();
    }
    esito
}

/// Le chiamate del gestore, tranne `RITORNA` (la gestisce `user`).
pub fn call(nr: u64, a: u64, b: u64) -> u64 {
    let Some(v) = vm() else { return u64::MAX };
    match nr {
        GIRA => gira(v, a) as u64,
        ORA_US => timer::now_us(),
        SCRIVI => {
            if let Some(t) = v.p.bytes(a, b.min(512)).and_then(|t| core::str::from_utf8(t).ok()) {
                console::puts("[vm] ");
                console::puts(t);
            }
            0
        }
        _ => u64::MAX,
    }
}

global_asm!(
    // hv_gira(registri, vmcb, macchina_vera, fpu): entra nell'ospite e torna alla sua uscita. GIF spento
    // finché lo stato non è tutto rimesso; le interruzioni vere fanno uscire e aspettano `iretq`.
    "hv_gira:",
    "push rbx", "push rbp", "push r12", "push r13", "push r14", "push r15",
    "pushfq",
    "push rdi", "push rsi", "push rdx", "push rcx",
    "clgi",
    fpu_load!("rcx"),
    "mov rax, [rsp + 8]", "vmsave rax",
    "mov rax, [rsp + 16]", "vmload rax",
    "sti",
    "mov rax, [rsp + 24]",
    "mov rcx, [rax + 8]", "mov rdx, [rax + 16]", "mov rbx, [rax + 24]", "mov rbp, [rax + 40]",
    "mov rsi, [rax + 48]", "mov rdi, [rax + 56]",
    ".irp n, 8,9,10,11,12,13,14,15", "mov r\\n, [rax + 8 * \\n]", ".endr",
    "mov rax, [rsp + 16]",
    "vmrun rax",
    "cli",
    "vmsave rax",
    "mov rax, [rsp + 24]",
    "mov [rax + 8], rcx", "mov [rax + 16], rdx", "mov [rax + 24], rbx", "mov [rax + 40], rbp",
    "mov [rax + 48], rsi", "mov [rax + 56], rdi",
    ".irp n, 8,9,10,11,12,13,14,15", "mov [rax + 8 * \\n], r\\n", ".endr",
    "mov rax, [rsp + 8]", "vmload rax",
    "mov rcx, [rsp]",
    fpu_save!("rcx"),
    "stgi",
    "add rsp, 32",
    "popfq",
    "pop r15", "pop r14", "pop r13", "pop r12", "pop rbp", "pop rbx",
    "ret",
);

extern "C" {
    fn hv_gira(regs: *mut u64, vmcb: u64, vera: u64, fpu: *mut Fpu);
}

/// Copia lo `Stato` del gestore nel VMCB, fa girare l'ospite e lo ricopia indietro.
fn gira(v: &mut Vm, va: u64) -> bool {
    let size = core::mem::size_of::<Stato>() as u64;
    if va % 8 != 0 {
        return false;
    }
    let Some(dst) = v.p.scrivibile(va, size) else { return false };
    let dst = dst.cast::<Stato>();
    // SAFETY: dentro i dati del gestore, fermo nella trappola; ogni valore di `Stato` è valido.
    let mut s = unsafe { dst.read() };
    let c = &mut *v.cpu;
    for (i, g) in s.seg.iter().enumerate() {
        // SAFETY: dieci registri di segmento di 16 byte da `SEG`, con la disposizione di `Seg`.
        unsafe { c.vmcb.as_mut_ptr().add(SEG + 16 * i).cast::<Seg>().write(*g) };
    }
    c.vmcb[CPL] = (s.seg[SS].attr >> 5 & 3) as u8;
    for (at, val) in [(RIP, s.rip), (RFLAGS, s.rflags), (CR0, s.cr0), (CR2, s.cr2), (CR3, s.cr3), (CR4, s.cr4), (R_EFER, s.efer | SVME), (G_PAT, s.pat), (RAX, s.r[abi::RAX]), (RSP, s.r[abi::RSP])] {
        *c.u64(at) = val;
    }
    if s.inietta != 0 {
        *c.u64(INIETTA) = u64::from(s.inietta & 0x8000_00FF);
    }
    // Finestra: un'interruzione virtuale finta, che esce (intercettata) appena l'ospite la prenderebbe.
    const VIRQ: u64 = 1 << 8 | 0xF << 16 | 1 << 20;
    *c.u64(VINTR) = 1 << 24 | if s.vuole != 0 { VIRQ } else { 0 };
    let intercetta = c.u64(INTERCETTA);
    *intercetta = *intercetta & !(1 << 4) | u64::from(s.vuole != 0) << 4;

    wrmsr(EFER, rdmsr(EFER) | SVME);
    wrmsr(HSAVE, pa(c.casa.as_ptr()));
    // SAFETY: AMD-V acceso, VMCB e aree del kernel; l'ospite vede solo le sue pagine (tabelle annidate).
    unsafe { hv_gira(s.r.as_mut_ptr(), pa(c.vmcb.as_ptr()), pa(c.macchina_vera.as_ptr()), &mut c.fpu) };

    // Un evento interrotto a metà consegna si ripete al prossimo ingresso.
    let pendente = *c.u64(PENDENTE);
    *c.u64(INIETTA) = if pendente & 1 << 31 != 0 { pendente } else { 0 };
    for (i, g) in s.seg.iter_mut().enumerate() {
        // SAFETY: come sopra.
        *g = unsafe { c.vmcb.as_ptr().add(SEG + 16 * i).cast::<Seg>().read() };
    }
    (s.rip, s.rflags, s.cr0, s.cr2, s.cr3, s.cr4) = (*c.u64(RIP), *c.u64(RFLAGS), *c.u64(CR0), *c.u64(CR2), *c.u64(CR3), *c.u64(CR4));
    (s.efer, s.r[abi::RAX], s.r[abi::RSP]) = (*c.u64(R_EFER) & !SVME, *c.u64(RAX), *c.u64(RSP));
    s.accetta = u32::from(s.rflags & 1 << 9 != 0 && *c.u64(OMBRA) & 1 == 0 && pendente & 1 << 31 == 0);
    let (codice, info1, info2) = (*c.u64(CODICE), *c.u64(INFO1), *c.u64(INFO2));
    (s.uscita, s.info, s.lunga) = match codice {
        0x60 | 0x61 | 0x64 => (U_KERNEL, 0, 0),
        0x72 => (U_CPUID, 0, 2),
        0x78 => (U_HLT, 0, 1),
        // Le istruzioni a stringa sulle porte non servono a Linux.
        0x7B if info1 & 4 == 0 => (U_IO, info1 >> 16 & 0xFFFF | (info1 >> 4 & 7) << 16 | (info1 & 1) << 24, info2.wrapping_sub(s.rip)),
        0x7C => (U_MSR, info1 & 1, 2),
        0x7F => (U_SPENTO, 0, 0),
        0x400 => (U_GUASTO, info2, 0),
        n => (U_GUASTO, n, 0),
    };
    // SAFETY: come la lettura.
    unsafe { dst.write(s) };
    true
}

/// Prova in QEMU (`scripts/test-vm.sh`): gestore, kernel e initrd arrivano da `fw_cfg`; quando l'ospite
/// ha la shell le si scrive un comando.
#[cfg(feature = "vm-prova")]
pub fn prova() {
    let file = |n| crate::fwcfg::file(n).into_iter().next().map(|f| f.1);
    let (Some(g), Some(k), Some(r)) = (file("vm-gestore"), file("vm-kernel"), file("vm-initrd")) else { return };
    let riga = b"console=ttyS0 acpi=off noapic nolapic pci=off nokaslr reboot=k panic=-1 rdinit=/init";
    if let Err(e) = avvia(&g, &k, &r, riga, 256) {
        console::puts("[vm] non parte: ");
        console::puts(e);
        console::puts("\n[vm] prova finita\n");
        return;
    }
    drop((g, k, r));
    let comando = file("vm-comando").unwrap_or_default();
    let (mut scritti, inizio) = (0, timer::now_us());
    let mut dopo = 0;
    while timer::now_us() - inizio < 240_000_000 {
        // La shell è pronta quando l'ospite aspetta per un po'.
        let tasto = comando.get(scritti).copied().filter(|_| dopo > 50);
        match passo(tasto) {
            Some(e) => {
                scritti += usize::from(tasto.is_some());
                dopo = if e == FERMO && timer::now_us() - inizio > 2_000_000 { dopo + 1 } else { dopo };
                if e == FERMO {
                    // SAFETY: aspetta il prossimo tick.
                    unsafe { asm!("sti", "hlt", "cli", options(nomem, nostack)) };
                }
            }
            None => break,
        }
    }
    spegni();
    console::puts("[vm] prova finita\n");
}
