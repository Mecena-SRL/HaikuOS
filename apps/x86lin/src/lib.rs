//! La macchina del cuscinetto fatta in software: il codice i386 del programma lo esegue `x86cpu`, un'istruzione alla volta,
//! mentre librerie e chiamate di sistema restano native (docs/traduttori.md). Gira su qualunque processore.
//! I programmi a 64 bit non li sa eseguire: si fermano con `SIGILL`.
#![no_std]
extern crate alloc;

use alloc::collections::BTreeMap;
use haiku_cushion::mem::{Frame, Page, R, W};
use haiku_cushion::*;
use x86cpu::{Bus, Seg, Stop, AX, BP, BX, CS, CX, DI, DS, DX, ES, FS, GS, SI, SP, SS};

/// Dove l'interprete crede che stia la tabella dei segmenti: l'ultima pagina, che il programma non ha.
const GDT: u32 = 0xFFFF_F000;
/// Istruzioni per turno.
const SLICE: u32 = 200_000;
/// I registri di x86cpu (AX CX DX BX SP BP SI DI) in quelli del cuscinetto.
const REGS: [(usize, usize); 8] = [(AX, RAX), (CX, RCX), (DX, RDX), (BX, 13), (SP, RSP), (BP, 8), (SI, RSI), (DI, RDI)];
/// Il coprocessore di ogni thread sta nel suo stato FPU, in un punto che il formato lascia libero.
const FPU_AT: usize = 416;
const MAGIC: u64 = 0x7838_3766_7075;

type Space = BTreeMap<u32, (*mut u8, u8)>;

/// Gli spazi d'indirizzi dei programmi.
#[derive(Default)]
pub struct Interp {
    spaces: BTreeMap<u32, Space>,
    next: u32,
}

/// La memoria di un programma durante un turno. Il primo accesso vietato ferma l'istruzione: da lì in poi non si scrive più.
struct Mem<'a> {
    space: &'a Space,
    gdt: [u64; 16],
    fault: Option<(u64, u8)>,
    /// Un'istruzione ripetuta si è fermata a metà: i giri fatti restano nei registri.
    partial: core::cell::Cell<bool>,
    /// L'ultima pagina usata.
    last: (u32, *mut u8, u8),
}

impl Mem<'_> {
    fn page(&mut self, a: u32, need: u8) -> Option<*mut u8> {
        if self.fault.is_some() {
            return None;
        }
        let n = a >> 12;
        if n != self.last.0 {
            let (p, prot) = self.space.get(&n).copied().unwrap_or((core::ptr::null_mut(), 0));
            self.last = (n, p, prot);
        }
        if self.last.2 & need == 0 {
            self.fault = Some((a as u64, need));
            return None;
        }
        Some(unsafe { self.last.1.add(a as usize & 4095) })
    }
}

impl Bus for Mem<'_> {
    fn read(&mut self, a: u32) -> u8 {
        match a.checked_sub(GDT) {
            Some(o) if o < 128 => (self.gdt[o as usize / 8] >> (o % 8 * 8)) as u8,
            // SAFETY: il puntatore è dentro una pagina che il cuscinetto tiene viva finché è nello spazio.
            _ => self.page(a, R).map_or(0, |p| unsafe { p.read() }),
        }
    }
    fn write(&mut self, a: u32, v: u8) {
        if let Some(p) = self.page(a, W) {
            // SAFETY: come in `read`.
            unsafe { p.write(v) }
        }
    }
    /// Controlla anche l'ultimo byte prima di scrivere: un valore a cavallo di due pagine va tutto o niente.
    fn store(&mut self, a: u32, size: u32, v: u32) {
        if self.page(a.wrapping_add(size - 1), W).is_some() {
            (0..size).for_each(|i| self.write(a.wrapping_add(i), (v >> (8 * i)) as u8));
        }
    }
    fn stopped(&self) -> bool {
        self.partial.set(self.fault.is_some());
        self.fault.is_some()
    }
}

impl Machine for Interp {
    fn space(&mut self) -> Option<u32> {
        self.next += 1;
        self.spaces.insert(self.next, Space::new());
        Some(self.next)
    }
    fn drop_space(&mut self, s: u32) {
        self.spaces.remove(&s);
    }
    fn map(&mut self, s: u32, va: u64, p: Option<(&Page, u8)>) -> bool {
        let Some(s) = self.spaces.get_mut(&s) else { return false };
        let Ok(n) = u32::try_from(va >> 12) else { return true };
        match p {
            Some((p, prot)) => s.insert(n, (&*p.0 as *const Frame as *mut u8, prot)),
            None => s.remove(&n),
        };
        true
    }
    fn run(&mut self, s: u32, cpu: &mut Cpu) -> Trap {
        let Some(space) = self.spaces.get(&s) else { return Trap::Killed };
        if cpu.regs[CS_REG] != CODE32 {
            return Trap::Signal(4);
        }
        // Le voci 4 e 5 sono codice e dati piatti, le 12-14 quelle del thread.
        let mut gdt = [0; 16];
        gdt[4] = 0x00CF_FA00_0000_FFFF;
        gdt[5] = 0x00CF_F200_0000_FFFF;
        gdt[12..15].copy_from_slice(&cpu.tls);
        let mut m = Mem { space, gdt, fault: None, partial: Default::default(), last: (u32::MAX, core::ptr::null_mut(), 0) };
        let mut c = x86cpu::Cpu { protected: true, gdt: (GDT, 128), flags: cpu.regs[RFLAGS] as u32, ip: cpu.regs[RIP] as u32, ..Default::default() };
        for (to, from) in REGS {
            c.r[to] = cpu.regs[from] as u32;
        }
        c.seg[CS] = Seg { sel: 0x23, base: 0, big: true };
        for i in [SS, DS, ES] {
            c.seg[i] = Seg { sel: 0x2B, base: 0, big: true };
        }
        for (i, sel, long) in [(FS, cpu.seg[0], cpu.fs), (GS, cpu.seg[1], cpu.gs)] {
            if sel == 0 || c.load(&mut m, i, sel).is_err() {
                c.seg[i] = Seg { sel, base: long as u32, big: true };
            }
        }
        let fpu = cpu.fpu.0[FPU_AT..].as_mut_ptr();
        // SAFETY: `FPU_AT` e il coprocessore stanno dentro lo stato, e la lettura non chiede allineamento.
        unsafe {
            if fpu.cast::<u64>().read_unaligned() == MAGIC {
                c.fpu = fpu.add(8).cast::<x86cpu::Fpu>().read_unaligned();
            }
        }
        let mut trap = Trap::Slice;
        for _ in 0..SLICE {
            let before = (c.r, c.ip, c.flags);
            let step = c.step(&mut m);
            if let Some((a, need)) = m.fault {
                if m.partial.get() {
                    c.ip = before.1;
                } else {
                    (c.r, c.ip, c.flags) = before;
                }
                trap = Trap::Page(a, need);
                break;
            }
            match step {
                Ok(()) => continue,
                // Il cuscinetto vuole il puntatore ancora sulla chiamata, lunga 2.
                Err(Stop::Int(0x80)) => (trap, c.ip) = (Trap::Syscall, c.ip.wrapping_sub(2)),
                Err(Stop::Int(3)) => trap = Trap::Signal(5),
                Err(Stop::Fault(0)) => trap = Trap::Signal(8),
                Err(Stop::Fault(6)) => trap = Trap::Signal(4),
                Err(_) => trap = Trap::Signal(11),
            }
            break;
        }
        for (from, to) in REGS {
            cpu.regs[to] = c.r[from] as u64;
        }
        (cpu.regs[RIP], cpu.regs[RFLAGS]) = (c.ip as u64, c.flags as u64);
        cpu.seg = [c.seg[FS].sel, c.seg[GS].sel];
        // SAFETY: come sopra.
        unsafe {
            fpu.cast::<u64>().write_unaligned(MAGIC);
            fpu.add(8).cast::<x86cpu::Fpu>().write_unaligned(c.fpu);
        }
        trap
    }
}

/// Il registro `CS` del cuscinetto (`CS` è già un nome di x86cpu).
const CS_REG: usize = haiku_cushion::CS;
const _: () = assert!(core::mem::size_of::<x86cpu::Fpu>() + 8 <= 512 - FPU_AT);
