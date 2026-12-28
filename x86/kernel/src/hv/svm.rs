//! AMD-V con le tabelle annidate (AMD APM vol. 2, capitolo 15): la metà di `hv` per i processori AMD.
use alloc::boxed::Box;
use core::arch::{global_asm, x86_64::__cpuid};

use haiku_cushion::Fpu;

use super::abi::{self, *};
use super::{msr_liberi, pa, rdmsr, wrmsr, EFER};
use crate::fpu::{fpu_load, fpu_poison, fpu_save};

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

/// Tutto ciò che la CPU legge per far girare l'ospite: solo del kernel.
#[repr(C, align(4096))]
struct Svm {
    vmcb: [u8; 4096],
    casa: [u8; 4096],
    macchina_vera: [u8; 4096],
    iopm: [u8; 3 * 4096],
    msrpm: [u8; 2 * 4096],
}

impl Svm {
    fn u64(&mut self, at: usize) -> &mut u64 {
        // SAFETY: `at` è uno scostamento fisso, allineato, dentro il VMCB.
        unsafe { &mut *self.vmcb.as_mut_ptr().add(at).cast() }
    }
}

/// AMD-V con le tabelle annidate, non spento dal firmware.
pub fn c_e() -> bool {
    __cpuid(0x8000_0000).eax >= 0x8000_000A && __cpuid(0x8000_0001).ecx & 4 != 0 && __cpuid(0x8000_000A).edx & 1 != 0 && rdmsr(VM_CR) & 1 << 4 == 0
}

/// Aree e VMCB dell'ospite.
pub struct Cpu(Box<Svm>);

/// Bit di una voce di ultimo livello delle tabelle annidate (P, scrivibile, utente).
pub const FOGLIA: u64 = 7;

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

impl Cpu {
    /// `radice`: le tabelle annidate.
    pub fn new(radice: u64) -> Self {
        // SAFETY: tutti zeri è uno stato valido.
        let mut cpu: Box<Svm> = unsafe { Box::new_zeroed().assume_init() };
        let c = &mut *cpu;
        c.iopm.fill(0xFF);
        c.msrpm.fill(0xFF);
        // Passano diritti solo gli MSR che `vmload`/`vmsave` cambiano con noi: SYSENTER, syscall, FS e GS.
        for n in msr_liberi() {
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
        Self(cpu)
    }

    /// Copia `s` nel VMCB, fa girare l'ospite e lo ricopia indietro.
    pub fn gira(&mut self, s: &mut Stato, fpu: &mut Fpu) {
        let c = &mut *self.0;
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
        unsafe { hv_gira(s.r.as_mut_ptr(), pa(c.vmcb.as_ptr()), pa(c.macchina_vera.as_ptr()), fpu) };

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
    }
}
