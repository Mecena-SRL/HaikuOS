//! Macchina finta per i test: zona DMA in memoria, orologio che avanza a ogni lettura e un modello
//! di scheda che reagisce alle scritture dei registri come dice il datasheet.
#![allow(dead_code)]

use haiku_nicdrv::{Hw, W};

/// Indirizzo «fisico» della zona DMA nei test.
pub const BASE: u64 = 0x0010_0000;

pub trait Model {
    fn read(&mut self, mem: &mut Mem, w: W, off: u32) -> u32;
    fn write(&mut self, mem: &mut Mem, w: W, off: u32, v: u32);
}

pub struct Mem {
    pub bytes: Vec<u8>,
    pub base: u64,
}

impl Mem {
    /// Byte all'indirizzo fisico `addr` (come lo vede la scheda).
    pub fn at(&mut self, addr: u64, len: usize) -> &mut [u8] {
        let o = (addr - self.base) as usize;
        &mut self.bytes[o..o + len]
    }
    pub fn r32(&mut self, addr: u64) -> u32 {
        u32::from_le_bytes(self.at(addr, 4).try_into().unwrap())
    }
    pub fn w32(&mut self, addr: u64, v: u32) {
        self.at(addr, 4).copy_from_slice(&v.to_le_bytes())
    }
    pub fn r64(&mut self, addr: u64) -> u64 {
        u64::from_le_bytes(self.at(addr, 8).try_into().unwrap())
    }
}

pub struct Machine<M: Model> {
    pub dev: M,
    pub mem: Mem,
    pub clock: u64,
}

impl<M: Model> Machine<M> {
    pub fn new(dev: M, len: usize) -> Self {
        Machine { dev, mem: Mem { bytes: vec![0; len], base: BASE }, clock: 0 }
    }
}

impl<M: Model> Hw for Machine<M> {
    fn read(&mut self, w: W, off: u32) -> u32 {
        self.dev.read(&mut self.mem, w, off)
    }
    fn write(&mut self, w: W, off: u32, v: u32) {
        self.dev.write(&mut self.mem, w, off, v)
    }
    fn dma_base(&self) -> u64 {
        self.mem.base
    }
    fn dma_len(&self) -> usize {
        self.mem.bytes.len()
    }
    fn dma_read(&mut self, off: usize, out: &mut [u8]) {
        out.copy_from_slice(&self.mem.bytes[off..off + out.len()])
    }
    fn dma_write(&mut self, off: usize, data: &[u8]) {
        self.mem.bytes[off..off + data.len()].copy_from_slice(data)
    }
    fn now_us(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }
}

/// Registri a byte (little-endian), per i modelli con mappa piatta.
pub struct Regs(pub Vec<u8>);

impl Regs {
    pub fn get(&self, w: W, off: u32) -> u32 {
        let o = off as usize;
        match w {
            W::B8 => self.0[o] as u32,
            W::B16 => u16::from_le_bytes([self.0[o], self.0[o + 1]]) as u32,
            W::B32 => u32::from_le_bytes(self.0[o..o + 4].try_into().unwrap()),
        }
    }
    pub fn set(&mut self, w: W, off: u32, v: u32) {
        let o = off as usize;
        let b = v.to_le_bytes();
        self.0[o..o + w.bytes() as usize].copy_from_slice(&b[..w.bytes() as usize]);
    }
}

/// Frame di prova: intestazione Ethernet e contenuto che dipende da `seed`.
pub fn frame(len: usize, seed: u8) -> Vec<u8> {
    let mut f = vec![0u8; len];
    f[..6].copy_from_slice(&[0x02, 0, 0, 0, 0, 1]);
    f[6..12].copy_from_slice(&[0x02, 0, 0, 0, 0, 2]);
    f[12] = 0x08;
    for (i, b) in f.iter_mut().enumerate().skip(14) {
        *b = (i as u8).wrapping_mul(7).wrapping_add(seed);
    }
    f
}
