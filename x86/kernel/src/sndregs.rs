use alloc::boxed::Box;

use haudio::ac97;
use haudio::hal::{Bus, Mem};

use crate::sndhw::{dma, free};
use crate::{io, timer};

/// I registri di una scheda: in memoria, o porte di I/O (mixer e controller dell'AC97).
pub enum Regs {
    Mem(usize),
    Io(u16, u16),
}

impl Regs {
    fn port(a: u16, m: u16, off: usize) -> u16 {
        if off < ac97::CTL { a + off as u16 } else { m + (off - ac97::CTL) as u16 }
    }
}

// SAFETY dei blocchi qui sotto: BAR della scheda, verificata in `sndpci`; `off` lo dà il suo driver.
impl Bus for Regs {
    fn read(&self, off: usize, size: u8) -> u32 {
        unsafe {
            match (self, size) {
                (Regs::Mem(b), 1) => ((b + off) as *const u8).read_volatile() as u32,
                (Regs::Mem(b), 2) => ((b + off) as *const u16).read_volatile() as u32,
                (Regs::Mem(b), _) => ((b + off) as *const u32).read_volatile(),
                (&Regs::Io(a, m), 1) => io::inb(Self::port(a, m, off)) as u32,
                (&Regs::Io(a, m), 2) => io::inw(Self::port(a, m, off)) as u32,
                (&Regs::Io(a, m), _) => io::inl(Self::port(a, m, off)),
            }
        }
    }

    fn write(&self, off: usize, size: u8, v: u32) {
        unsafe {
            match (self, size) {
                (Regs::Mem(b), 1) => ((b + off) as *mut u8).write_volatile(v as u8),
                (Regs::Mem(b), 2) => ((b + off) as *mut u16).write_volatile(v as u16),
                (Regs::Mem(b), _) => ((b + off) as *mut u32).write_volatile(v),
                (&Regs::Io(a, m), 1) => io::outb(Self::port(a, m, off), v as u8),
                (&Regs::Io(a, m), 2) => io::outw(Self::port(a, m, off), v as u16),
                (&Regs::Io(a, m), _) => io::outl(Self::port(a, m, off), v),
            }
        }
    }

    fn dma(&mut self, bytes: usize) -> Option<Mem> {
        dma(bytes)
    }

    fn free(&mut self, m: Mem) {
        free(m);
    }

    fn now_us(&self) -> u64 {
        timer::now_us()
    }
}

/// I registri di una scheda in memoria.
pub fn regs(at: usize) -> Box<dyn Bus> {
    Box::new(Regs::Mem(at))
}
