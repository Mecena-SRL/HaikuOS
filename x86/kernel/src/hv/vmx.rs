//! Intel VT-x con EPT (Intel SDM vol. 3C): la metà di `hv` per i processori Intel.
use alloc::boxed::Box;
use core::arch::{asm, global_asm, x86_64::__cpuid};

use haiku_cushion::Fpu;

use super::abi::{self, *};
use super::{msr_liberi, pa, rdmsr, wrmsr, Pagina, EFER};
use crate::fpu::{fpu_load, fpu_poison, fpu_save};

/// Voce di ultimo livello dell'EPT: leggi, scrivi, esegui, memoria write-back.
pub const FOGLIA: u64 = 7 | 6 << 3;
const PAT: u32 = 0x277;
/// MSR che VT-x non cambia da sé: STAR, LSTAR, CSTAR, SFMASK, GS del kernel.
const A_MANO: [u32; 5] = [0xC000_0081, 0xC000_0082, 0xC000_0083, 0xC000_0084, 0xC000_0102];

/// VT-x con EPT a 4 livelli, non chiuso dal firmware.
pub fn c_e() -> bool {
    if __cpuid(0).eax < 1 || __cpuid(1).ecx & 1 << 5 == 0 {
        return false;
    }
    let chiave = rdmsr(0x3A);
    // Chiuso senza il permesso: spento nel firmware. Poi: controlli secondari, EPT, write-back e 4 livelli.
    (chiave & 1 == 0 || chiave & 4 != 0) && rdmsr(0x482) >> 63 != 0 && rdmsr(0x48B) >> 33 & 1 != 0 && rdmsr(0x48C) & (1 << 6 | 1 << 14) == 1 << 6 | 1 << 14
}

pub struct Cpu {
    _vmxon: Box<Pagina>,
    vmcs: Box<Pagina>,
    msr: Box<Pagina>,
    lanciata: bool,
    /// Valori dell'ospite per gli `A_MANO`.
    suoi: [u64; 5],
}

/// Un'istruzione VMX con un indirizzo fisico in memoria; falso se fallisce.
macro_rules! vmx {
    ($istr:literal, $pa:expr) => {{
        let x: u64 = $pa;
        let no: u8;
        asm!(concat!($istr, " [{}]"), "setbe {}", in(reg) &x, out(reg_byte) no, options(nostack));
        no == 0
    }};
}

fn scrivi(campo: u64, v: u64) {
    // SAFETY: VMCS corrente; un campo che non c'è lascia solo i flag.
    unsafe { asm!("vmwrite {}, {}", in(reg) campo, in(reg) v, options(nostack)) };
}

fn leggi(campo: u64) -> u64 {
    let v;
    // SAFETY: come `scrivi`.
    unsafe { asm!("vmread {}, {}", out(reg) v, in(reg) campo, options(nostack)) };
    v
}

/// I controlli voluti, con quelli che la CPU impone (MSR «allowed0/allowed1»).
fn controlli(msr: u32, voluti: u32) -> u64 {
    // Con i controlli «veri» (IA32_VMX_BASIC bit 55) si possono spegnere anche le uscite su CR3.
    let msr = if msr != 0x48B && rdmsr(0x480) >> 55 & 1 != 0 { msr + 0xC } else { msr };
    let v = rdmsr(msr);
    u64::from((voluti | v as u32) & (v >> 32) as u32)
}

/// Campi della VMCS per il segmento `i` di `Stato` (selettore, limite, diritti, base); GDTR e IDTR non hanno
/// selettore né diritti (0).
fn campi(i: usize) -> (u64, u64, u64, u64) {
    let di = |n: u64| (0x800 + 2 * n, 0x4800 + 2 * n, 0x4814 + 2 * n, 0x6806 + 2 * n);
    match i {
        ES..=GS => di(i as u64),
        LDTR => di(6),
        TR => di(7),
        GDTR => (0, 0x4810, 0, 0x6816),
        _ => (0, 0x4812, 0, 0x6818),
    }
}

impl Drop for Cpu {
    fn drop(&mut self) {
        // SAFETY: VMX acceso da `new`, sullo stesso core.
        unsafe {
            let _ = vmx!("vmclear", pa(&*self.vmcs as *const Pagina));
            asm!("vmxoff", options(nostack));
        }
    }
}

impl Cpu {
    /// Accende VMX e prepara una VMCS; `radice`: le tabelle EPT.
    pub fn new(radice: u64) -> Option<Self> {
        let pagina = || Box::new(Pagina([0; 512]));
        let mut c = Self { _vmxon: pagina(), vmcs: pagina(), msr: pagina(), lanciata: false, suoi: [0; 5] };
        let revisione = rdmsr(0x480) & 0x7FFF_FFFF;
        c._vmxon.0[0] = revisione;
        c.vmcs.0[0] = revisione;
        if rdmsr(0x3A) & 1 == 0 {
            wrmsr(0x3A, rdmsr(0x3A) | 5);
        }
        // SAFETY: VT-x controllato da `c_e`; CR0.NE e CR4.VMXE sono richiesti e non toccano il resto.
        unsafe {
            asm!("mov {t}, cr0", "or {t}, 0x20", "mov cr0, {t}", "mov {t}, cr4", "or {t}, 0x2000", "mov cr4, {t}", t = out(reg) _);
            if !vmx!("vmxon", pa(&*c._vmxon as *const Pagina)) {
                return None;
            }
            if !vmx!("vmclear", pa(&*c.vmcs as *const Pagina)) || !vmx!("vmptrld", pa(&*c.vmcs as *const Pagina)) {
                return None;
            }
            // Traduzioni EPT di una macchina precedente, se la radice è la stessa pagina.
            let tutte = [0u64; 2];
            asm!("invept {}, [{}]", in(reg) 2u64, in(reg) &tutte, options(nostack));
        }
        // Uscite: interruzioni e NMI veri; HLT, CR8, porte, MSR; EPT, RDTSCP, MWAIT e MONITOR.
        scrivi(0x4000, controlli(0x481, 1 | 1 << 3));
        scrivi(0x4002, controlli(0x482, 1 << 7 | 1 << 10 | 1 << 19 | 1 << 20 | 1 << 24 | 1 << 28 | 1 << 29 | 1 << 31));
        scrivi(0x401E, controlli(0x48B, 1 << 1 | 1 << 3));
        // Ritorno a 64 bit; DR, PAT ed EFER salvati e rimessi.
        scrivi(0x400C, controlli(0x483, 1 << 2 | 1 << 9 | 0xF << 18));
        for campo in [0x4004, 0x4006, 0x4008, 0x400A, 0x400E, 0x4010, 0x4014, 0x4016] {
            scrivi(campo, 0);
        }
        // MSR: bit acceso = esce; lettura e scrittura, bassi e alti.
        c.msr.0 = [u64::MAX; 512];
        for n in msr_liberi() {
            let alto = if n < 0x2000 { 0 } else { 1024 };
            let bit = (n & 0x1FFF) as usize;
            for mappa in [alto, alto + 2048] {
                c.msr.0[(mappa * 8 + bit) / 64] &= !(1 << (bit % 64));
            }
        }
        scrivi(0x2004, pa(&*c.msr as *const Pagina));
        scrivi(0x201A, radice | 6 | 3 << 3);
        scrivi(0x2010, 0);
        scrivi(0x2800, u64::MAX);
        // CR0.NE e CR4.VMXE restano accesi; l'ospite legge NE acceso e VMXE spento.
        scrivi(0x6000, 0x20);
        scrivi(0x6004, 0x20);
        scrivi(0x6002, 0x2000);
        scrivi(0x6006, 0);
        scrivi(0x681A, 0x400);
        for campo in [0x2802u64, 0x4826, 0x482A, 0x6822, 0x6824, 0x6826, 0x4824] {
            scrivi(campo, 0);
        }
        Some(c)
    }

    /// Lo stato del kernel a cui tornare: può cambiare da un giro all'altro (CR3 è del gestore).
    fn casa() {
        let (cr0, cr3, cr4, tr): (u64, u64, u64, u16);
        let (cs, ss): (u16, u16);
        let mut gdt = [0u8; 10];
        let mut idt = [0u8; 10];
        // SAFETY: sole letture.
        unsafe {
            asm!("mov {}, cr0", out(reg) cr0);
            asm!("mov {}, cr3", out(reg) cr3);
            asm!("mov {}, cr4", out(reg) cr4);
            asm!("str {0:x}", "mov {1:x}, cs", "mov {2:x}, ss", out(reg) tr, out(reg) cs, out(reg) ss);
            asm!("sgdt [{}]", "sidt [{}]", in(reg) gdt.as_mut_ptr(), in(reg) idt.as_mut_ptr());
        }
        let base = |d: &[u8; 10]| u64::from_le_bytes(core::array::from_fn(|i| d[2 + i]));
        // Il TSS sta nel descrittore a 16 byte della GDT.
        // SAFETY: `tr` sta nella GDT in uso.
        let d = unsafe { ((base(&gdt) + u64::from(tr & !7)) as *const [u64; 2]).read_unaligned() };
        let tss = d[0] >> 16 & 0xFF_FFFF | (d[0] >> 56) << 24 | d[1] << 32;
        for (campo, v) in [(0x6C00, cr0), (0x6C02, cr3), (0x6C04, cr4), (0x6C06, rdmsr(0xC000_0100)), (0x6C08, rdmsr(0xC000_0101)), (0x6C0A, tss), (0x6C0C, base(&gdt)), (0x6C0E, base(&idt)), (0x6C10, rdmsr(0x175)), (0x6C12, rdmsr(0x176)), (0x4C00, rdmsr(0x174)), (0x2C00, rdmsr(PAT)), (0x2C02, rdmsr(EFER))] {
            scrivi(campo, v);
        }
        for (campo, sel) in [(0xC00, 0), (0xC02, cs), (0xC04, ss), (0xC06, 0), (0xC08, 0), (0xC0A, 0), (0xC0C, tr)] {
            scrivi(campo, u64::from(sel & !7));
        }
    }

    pub fn gira(&mut self, s: &mut Stato, fpu: &mut Fpu) {
        Self::casa();
        for (i, g) in s.seg.iter().enumerate() {
            let (sel, limite, ar, base) = campi(i);
            scrivi(limite, g.limite.into());
            scrivi(base, g.base);
            if sel != 0 {
                scrivi(sel, g.sel.into());
                // Diritti d'accesso: i bit alti stanno 4 posti più su; senza P il segmento non si usa.
                let a = u64::from(g.attr);
                scrivi(ar, if a & 0x80 == 0 { 1 << 16 } else { a & 0xFF | (a & 0xF00) << 4 });
            }
        }
        for (campo, v) in [(0x681E, s.rip), (0x681C, s.r[abi::RSP]), (0x6820, s.rflags), (0x6800, s.cr0 | 0x20), (0x6802, s.cr3), (0x6804, s.cr4 | 0x2000), (0x2806, s.efer), (0x2804, s.pat)] {
            scrivi(campo, v);
        }
        // Ingresso: DR, PAT, EFER, e a 64 bit se l'ospite c'è (EFER.LMA).
        scrivi(0x4012, controlli(0x484, 1 << 2 | 1 << 14 | 1 << 15 | u32::from(s.efer & 1 << 10 != 0) << 9));
        if s.inietta != 0 {
            scrivi(0x4016, u64::from(s.inietta & 0x8000_00FF));
        }
        // Finestra: esce appena l'ospite può prendere un'interruzione.
        let proc = leggi(0x4002) & !(1 << 2);
        scrivi(0x4002, proc | u64::from(s.vuole != 0) << 2);

        let veri: [u64; 5] = core::array::from_fn(|i| rdmsr(A_MANO[i]));
        let (mut gdt, mut idt) = ([0u8; 10], [0u8; 10]);
        // SAFETY: VMCS corrente e completa; l'ospite vede solo le sue pagine (EPT). GDT e IDT si
        // rimettono perché l'uscita ne allarga il limite.
        let fallito = unsafe {
            asm!("sgdt [{}]", "sidt [{}]", in(reg) gdt.as_mut_ptr(), in(reg) idt.as_mut_ptr(), options(nostack));
            A_MANO.iter().zip(self.suoi).for_each(|(&n, v)| wrmsr(n, v));
            asm!("mov cr2, {}", in(reg) s.cr2, options(nostack));
            let r = vmx_gira(s.r.as_mut_ptr(), u64::from(self.lanciata), 0, fpu);
            asm!("mov {}, cr2", out(reg) s.cr2, options(nostack));
            self.suoi = core::array::from_fn(|i| rdmsr(A_MANO[i]));
            A_MANO.iter().zip(veri).for_each(|(&n, v)| wrmsr(n, v));
            asm!("lgdt [{}]", "lidt [{}]", in(reg) gdt.as_ptr(), in(reg) idt.as_ptr(), options(nostack));
            r != 0
        };
        if fallito {
            (s.uscita, s.info) = (U_GUASTO, leggi(0x4400));
            return;
        }
        let motivo = leggi(0x4402);
        // Ingresso rifiutato (stato dell'ospite non valido): la VMCS non è partita.
        if motivo >> 31 & 1 != 0 {
            (s.uscita, s.info) = (U_GUASTO, motivo);
            return;
        }
        self.lanciata = true;
        for (i, g) in s.seg.iter_mut().enumerate() {
            let (sel, limite, ar, base) = campi(i);
            (g.limite, g.base) = (leggi(limite) as u32, leggi(base));
            if sel != 0 {
                let a = leggi(ar);
                (g.sel, g.attr) = (leggi(sel) as u16, if a >> 16 & 1 != 0 { 0 } else { (a & 0xFF | (a >> 4) & 0xF00) as u16 });
            }
        }
        (s.rip, s.r[abi::RSP], s.rflags) = (leggi(0x681E), leggi(0x681C), leggi(0x6820));
        (s.cr0, s.cr3, s.cr4) = (leggi(0x6800), leggi(0x6802), leggi(0x6804) & !0x2000);
        (s.efer, s.pat) = (leggi(0x2806), leggi(0x2804));
        // Un evento interrotto a metà consegna si ripete al prossimo ingresso.
        let pendente = leggi(0x4408);
        scrivi(0x4016, if pendente & 1 << 31 != 0 { pendente & 0x8000_0FFF } else { 0 });
        let qualifica = leggi(0x6400);
        let lunga = leggi(0x440C);
        (s.uscita, s.info, s.lunga) = match motivo & 0xFFFF {
            // NMI vero: l'uscita l'ha consumato, va al kernel.
            0 if leggi(0x4404) & 0x700 == 0x200 => {
                // SAFETY: vettore 2 del kernel.
                unsafe { asm!("int 2") };
                (U_KERNEL, 0, 0)
            }
            1 | 7 => (U_KERNEL, 0, 0),
            2 => (U_SPENTO, 0, 0),
            10 => (U_CPUID, 0, lunga),
            12 => (U_HLT, 0, lunga),
            // CR8 (priorità delle interruzioni): l'ospite non ha APIC, legge zero e scrive nel vuoto.
            28 if qualifica & 0xF == 8 && qualifica >> 4 & 3 <= 1 => {
                if qualifica >> 4 & 3 == 1 {
                    let r = (qualifica >> 8 & 0xF) as usize;
                    if r == abi::RSP {
                        scrivi(0x681C, 0);
                        s.r[abi::RSP] = 0;
                    } else {
                        s.r[r] = 0;
                    }
                }
                s.rip += lunga;
                (U_KERNEL, 0, 0)
            }
            30 if qualifica & 0x10 == 0 => (U_IO, qualifica >> 16 & 0xFFFF | ((qualifica & 7) + 1) << 16 | (qualifica >> 3 & 1) << 24, lunga),
            31 => (U_MSR, 0, lunga),
            32 => (U_MSR, 1, lunga),
            // XSETBV: XSAVE è nascosto, si salta.
            55 => {
                s.rip += lunga;
                (U_KERNEL, 0, 0)
            }
            48 => (U_GUASTO, leggi(0x2400), 0),
            n => (U_GUASTO, n, 0),
        };
        // Istruzione emulata: l'ombra di `sti` che la copriva è finita.
        if matches!(s.uscita, U_IO | U_CPUID | U_MSR | U_HLT) {
            scrivi(0x4824, leggi(0x4824) & !3);
        }
        s.accetta = u32::from(s.rflags & 1 << 9 != 0 && leggi(0x4824) & 3 == 0 && pendente & 1 << 31 == 0);
    }
}

global_asm!(
    // vmx_gira(registri, lanciata, _, fpu): entra nell'ospite e torna alla sua uscita; 1 se non entra.
    // L'uscita lascia le interruzioni spente: quelle vere aspettano `iretq`.
    "vmx_gira:",
    "push rbx", "push rbp", "push r12", "push r13", "push r14", "push r15",
    "pushfq",
    "push rdi", "push rcx",
    fpu_load!("rcx"),
    "mov eax, 0x6C14", "vmwrite rax, rsp",
    "mov eax, 0x6C16", "lea rdx, [rip + 3f]", "vmwrite rax, rdx",
    "test rsi, rsi",
    "mov rax, rdi",
    "mov rcx, [rax + 8]", "mov rdx, [rax + 16]", "mov rbx, [rax + 24]", "mov rbp, [rax + 40]",
    "mov rsi, [rax + 48]", "mov rdi, [rax + 56]",
    ".irp n, 8,9,10,11,12,13,14,15", "mov r\\n, [rax + 8 * \\n]", ".endr",
    "mov rax, [rax]",
    "jnz 2f",
    "vmlaunch",
    "jmp 4f",
    "2: vmresume",
    "4: mov r12d, 1",
    "jmp 5f",
    "3:",
    "push rax",
    "mov rax, [rsp + 16]",
    "mov [rax + 8], rcx", "mov [rax + 16], rdx", "mov [rax + 24], rbx", "mov [rax + 40], rbp",
    "mov [rax + 48], rsi", "mov [rax + 56], rdi",
    ".irp n, 8,9,10,11,12,13,14,15", "mov [rax + 8 * \\n], r\\n", ".endr",
    "pop rcx", "mov [rax], rcx",
    "xor r12d, r12d",
    "5: mov rcx, [rsp]",
    fpu_save!("rcx"),
    "mov eax, r12d",
    "add rsp, 16",
    "popfq",
    "pop r15", "pop r14", "pop r13", "pop r12", "pop rbp", "pop rbx",
    "ret",
);

extern "C" {
    fn vmx_gira(regs: *mut u64, lanciata: u64, zero: u64, fpu: *mut Fpu) -> u64;
}
