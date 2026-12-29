//! La macchina del cuscinetto fatta in software: il codice del programma lo eseguono `x86cpu` (i386) e `x64` (x86-64),
//! un'istruzione alla volta, mentre librerie e chiamate di sistema restano native (docs/traduttori.md). Gira su qualunque
//! processore.
#![no_std]
extern crate alloc;

use alloc::collections::BTreeMap;
use haiku_cushion::mem::{Frame, Page, R, W};
#[cfg(target_arch = "aarch64")]
use haiku_cushion::mem::X;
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
/// Dove stanno nello stato FPU i registri SSE e il loro controllo.
const XMM: usize = 160;
const MXCSR: usize = 24;
/// I registri di x64, in ordine Intel, in quelli del cuscinetto.
const REGS64: [usize; 16] = [RAX, RCX, RDX, 13, RSP, 8, RSI, RDI, R8, R9, R10, 4, 3, 2, 1, 0];
/// Un posto libero fra i registri per il conto di `rdtsc`.
const TICKS: usize = 19;

type Space = BTreeMap<u64, (*mut u8, u8)>;

/// La memoria per il codice tradotto: due blocchi uguali, che diventano eseguibili o tornano scrivibili uno alla volta.
/// `seal(b, true)` rende eseguibile il blocco `b` (e allinea la cache delle istruzioni), `false` lo rende scrivibile.
pub struct Window {
    pub words: &'static mut [u32],
    pub seal: fn(usize, bool),
}

/// Gli spazi d'indirizzi dei programmi.
#[derive(Default)]
pub struct Interp {
    spaces: BTreeMap<u32, Space>,
    next: u32,
    #[cfg(target_arch = "aarch64")]
    cache: Cache,
}

/// I blocchi già tradotti, per spazio e indirizzo: dove stanno nella finestra e quante istruzioni fanno. 0 istruzioni: lì
/// non si traduce.
#[cfg(target_arch = "aarch64")]
#[derive(Default)]
struct Cache {
    window: Option<Window>,
    blocks: BTreeMap<(u32, u64), (u32, u32)>,
    used: usize,
}

#[cfg(target_arch = "aarch64")]
impl Cache {
    /// Il blocco che comincia a `ip`: il codice e le istruzioni. Traduce solo da pagine che il programma non può scrivere:
    /// così il codice non cambia sotto i piedi, e quando cambiano le pagine si butta tutto.
    fn find(&mut self, s: u32, space: &Space, ip: u64) -> Option<(*const u32, u32)> {
        let w = self.window.as_mut()?;
        let (at, count) = match self.blocks.get(&(s, ip)) {
            Some(&b) => b,
            None => {
                let fixed = |a: u64| space.get(&(a >> 12)).is_some_and(|p| p.1 & (X | W) == X);
                if !fixed(ip) || !fixed(ip.wrapping_add(1024)) {
                    return None;
                }
                let half = w.words.len() / 2;
                // Un blocco sta tutto in una metà: se in questa non c'è posto si passa all'altra, da capo.
                if half - self.used % half < 4096 {
                    self.used = (self.used / half + 1) % 2 * half;
                    let gone = self.used..self.used + half;
                    self.blocks.retain(|_, b| b.1 == 0 || !gone.contains(&(b.0 as usize)));
                }
                let (at, n) = (self.used, self.used / half);
                (w.seal)(n, false);
                let room = &mut w.words[at..at + 4096];
                let made = x64::jit::translate(&mut Mem::new(space), ip, room);
                (w.seal)(n, true);
                let b = made.map_or((0, 0), |(len, count)| {
                    self.used += len;
                    (at as u32, count)
                });
                self.blocks.insert((s, ip), b);
                b
            }
        };
        (count != 0).then(|| (w.words[at as usize..].as_ptr(), count))
    }
}

impl Interp {
    /// Da qui in poi il codice a 64 bit si traduce, in `window`. Solo su ARM64.
    #[cfg(target_arch = "aarch64")]
    pub fn translate_in(&mut self, window: Window) {
        self.cache.window = Some(window);
    }
}

/// La memoria di un programma durante un turno. Il primo accesso vietato ferma l'istruzione: da lì in poi non si scrive più.
struct Mem<'a> {
    space: &'a Space,
    gdt: [u64; 16],
    fault: Option<(u64, u8)>,
    /// Un'istruzione ripetuta si è fermata a metà: i giri fatti restano nei registri.
    partial: core::cell::Cell<bool>,
    /// L'ultima pagina usata.
    last: (u64, *mut u8, u8),
}

impl Mem<'_> {
    fn new(space: &Space) -> Mem<'_> {
        Mem { space, gdt: [0; 16], fault: None, partial: Default::default(), last: (u64::MAX, core::ptr::null_mut(), 0) }
    }
    fn page(&mut self, a: u64, need: u8) -> Option<*mut u8> {
        if self.fault.is_some() {
            return None;
        }
        let n = a >> 12;
        if n != self.last.0 {
            let (p, prot) = self.space.get(&n).copied().unwrap_or((core::ptr::null_mut(), 0));
            self.last = (n, p, prot);
        }
        if self.last.2 & need == 0 {
            self.fault = Some((a, need));
            return None;
        }
        Some(unsafe { self.last.1.add(a as usize & 4095) })
    }
}

impl Mem<'_> {
    /// `n` byte (al massimo 8): dentro una pagina in un colpo solo.
    fn take(&mut self, a: u64, n: u32) -> u64 {
        if a & 4095 > 4096 - n as u64 {
            return (0..n).fold(0, |v, i| v | self.take(a.wrapping_add(i as u64), 1) << (8 * i));
        }
        let mut v = [0; 8];
        if let Some(p) = self.page(a, R) {
            // SAFETY: il puntatore è dentro una pagina che il cuscinetto tiene viva finché è nello spazio, e i byte ci stanno.
            unsafe { core::ptr::copy_nonoverlapping(p, v.as_mut_ptr(), n as usize) }
        }
        u64::from_le_bytes(v)
    }
    /// Controlla anche l'ultimo byte prima di scrivere: un valore a cavallo di due pagine va tutto o niente.
    fn give(&mut self, a: u64, n: u32, v: u64) {
        let end = a.wrapping_add(n as u64 - 1);
        if self.page(end, W).is_none() {
            return;
        }
        if a >> 12 != end >> 12 {
            (0..n).for_each(|i| self.give(a.wrapping_add(i as u64), 1, v >> (8 * i)));
        } else if let Some(p) = self.page(a, W) {
            // SAFETY: come in `take`.
            unsafe { core::ptr::copy_nonoverlapping(v.to_le_bytes().as_ptr(), p, n as usize) }
        }
    }
}

impl x64::Bus for Mem<'_> {
    fn load(&mut self, a: u64, n: u32) -> u64 {
        self.take(a, n)
    }
    fn store(&mut self, a: u64, n: u32, v: u64) {
        self.give(a, n, v)
    }
    fn stopped(&self) -> bool {
        Bus::stopped(self)
    }
}

impl Bus for Mem<'_> {
    fn read(&mut self, a: u32) -> u8 {
        self.load(a, 1) as u8
    }
    fn write(&mut self, a: u32, v: u8) {
        self.give(a as u64, 1, v as u64)
    }
    fn load(&mut self, a: u32, size: u32) -> u32 {
        match a.checked_sub(GDT) {
            Some(o) if o < 128 => (0..size).fold(0, |v, i| v | ((self.gdt[(o + i) as usize / 8 % 16] >> ((o + i) % 8 * 8)) as u32 & 0xFF) << (8 * i)),
            _ => self.take(a as u64, size) as u32,
        }
    }
    fn store(&mut self, a: u32, size: u32, v: u32) {
        self.give(a as u64, size, v as u64)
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
        #[cfg(target_arch = "aarch64")]
        self.cache.blocks.retain(|k, _| k.0 != s);
        self.spaces.remove(&s);
    }
    fn map(&mut self, s: u32, va: u64, p: Option<(&Page, u8)>) -> bool {
        #[cfg(target_arch = "aarch64")]
        let id = s;
        let Some(s) = self.spaces.get_mut(&s) else { return false };
        let n = va >> 12;
        // Cambia una pagina di codice: quello tradotto da lì non vale più.
        #[cfg(target_arch = "aarch64")]
        if s.get(&n).is_some_and(|p| p.1 & X != 0) {
            self.cache.blocks.retain(|k, _| k.0 != id);
        }
        match p {
            Some((p, prot)) => s.insert(n, (&*p.0 as *const Frame as *mut u8, prot)),
            None => s.remove(&n),
        };
        true
    }
    fn run(&mut self, s: u32, cpu: &mut Cpu) -> Trap {
        let Some(space) = self.spaces.get(&s) else { return Trap::Killed };
        let m = Mem::new(space);
        if cpu.regs[haiku_cushion::CS] == CODE32 {
            return run32(m, cpu);
        }
        #[cfg(target_arch = "aarch64")]
        let cache = &mut self.cache;
        run64(m, cpu, |c, m| {
            #[cfg(target_arch = "aarch64")]
            if let Some((code, count)) = cache.find(s, space, c.ip) {
                // SAFETY: il codice è di `translate` per `Mem`, nella finestra sigillata.
                unsafe { x64::jit::run(code, c, m) };
                return Some(count);
            }
            None
        })
    }
}

/// Il coprocessore salvato l'altro turno, o uno nuovo.
fn x87(state: &[u8]) -> x86cpu::Fpu {
    let p = state[FPU_AT..].as_ptr();
    // SAFETY: `FPU_AT` e il coprocessore stanno dentro lo stato, la lettura non chiede allineamento, e il segno dice che lì
    // c'è quello che abbiamo scritto noi.
    unsafe { if p.cast::<u64>().read_unaligned() == MAGIC { p.add(8).cast::<x86cpu::Fpu>().read_unaligned() } else { Default::default() } }
}

fn keep_x87(state: &mut [u8], f: x86cpu::Fpu) {
    let p = state[FPU_AT..].as_mut_ptr();
    // SAFETY: come in `x87`.
    unsafe {
        p.cast::<u64>().write_unaligned(MAGIC);
        p.add(8).cast::<x86cpu::Fpu>().write_unaligned(f);
    }
}

/// `fast` esegue un blocco tradotto, se c'è, e dice quante istruzioni valeva.
fn run64<'a>(mut m: Mem<'a>, cpu: &mut Cpu, mut fast: impl FnMut(&mut x64::Cpu, &mut Mem<'a>) -> Option<u32>) -> Trap {
    let mut c = x64::Cpu { r: REGS64.map(|i| cpu.regs[i]), ip: cpu.regs[RIP], flags: cpu.regs[RFLAGS], fs: cpu.fs, gs: cpu.gs, ..Default::default() };
    // I registri SSE stanno dove li mette `fxsave`, così i segnali li ritrovano.
    let word = |f: &[u8], at: usize| u128::from_le_bytes(f[at..at + 16].try_into().unwrap_or_default());
    c.x = core::array::from_fn(|i| word(&cpu.fpu.0, XMM + 16 * i));
    c.mxcsr = word(&cpu.fpu.0, MXCSR) as u32;
    c.ticks = cpu.regs[TICKS];
    c.x87 = x87(&cpu.fpu.0);
    let mut trap = Trap::Slice;
    let mut done = 0;
    while done < SLICE {
        // Il codice tradotto si ferma da sé con `ip` e registri a posto.
        if let Some(n) = fast(&mut c, &mut m) {
            done += n;
            if let Some((a, need)) = m.fault {
                trap = Trap::Page(a, need);
                break;
            }
            continue;
        }
        done += 1;
        let before = c;
        let step = c.step(&mut m);
        if let Some((a, need)) = m.fault {
            // Di un'istruzione ripetuta restano i giri fatti.
            if m.partial.get() {
                c.ip = before.ip;
            } else {
                c = before;
            }
            trap = Trap::Page(a, need);
            break;
        }
        match step {
            Ok(()) => continue,
            // Il cuscinetto vuole il puntatore ancora sulla chiamata, lunga 2.
            Err(x64::Stop::Syscall) => (trap, c.ip) = (Trap::Syscall, c.ip.wrapping_sub(2)),
            Err(x64::Stop::Fault(3)) => trap = Trap::Signal(5),
            Err(x64::Stop::Fault(0)) => trap = Trap::Signal(8),
            Err(x64::Stop::Fault(6)) => trap = Trap::Signal(4),
            Err(_) => trap = Trap::Signal(11),
        }
        break;
    }
    for (i, at) in REGS64.into_iter().enumerate() {
        cpu.regs[at] = c.r[i];
    }
    (cpu.regs[RIP], cpu.regs[RFLAGS], cpu.regs[TICKS]) = (c.ip, c.flags, c.ticks);
    for (i, x) in c.x.iter().enumerate() {
        cpu.fpu.0[XMM + 16 * i..][..16].copy_from_slice(&x.to_le_bytes());
    }
    cpu.fpu.0[MXCSR..][..4].copy_from_slice(&c.mxcsr.to_le_bytes());
    keep_x87(&mut cpu.fpu.0, c.x87);
    trap
}

fn run32(mut m: Mem, cpu: &mut Cpu) -> Trap {
    // Le voci 4 e 5 sono codice e dati piatti, le 12-14 quelle del thread.
    let gdt = &mut m.gdt;
    gdt[4] = 0x00CF_FA00_0000_FFFF;
    gdt[5] = 0x00CF_F200_0000_FFFF;
    gdt[12..15].copy_from_slice(&cpu.tls);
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
    c.fpu = x87(&cpu.fpu.0);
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
    keep_x87(&mut cpu.fpu.0, c.fpu);
    trap
}

const _: () = assert!(core::mem::size_of::<x86cpu::Fpu>() + 8 <= 512 - FPU_AT);
