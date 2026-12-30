//! Il canale di servizio dei DisplayPort (AUX), su cui parlano il pannello dopo il sonno (`screen.rs`) e il suono
//! dei monitor (`sound.rs`). Registri e tempi da `intel_dp_aux.c` di i915 (Linux, Copyright © Intel Corporation,
//! licenza MIT). Il file non si chiama `aux` perché Windows non accetta quel nome, e lì il repo non si scaricava.

use haiku_gpu::host::Host;

use super::chip::{Hw, Model, BDW, HSW};
use super::Regs;
use crate::sound::Reply;

/// L'orologio dello schermo, da Haswell in poi.
pub const CLOCK: u32 = 0x13_0040;
const BUSY: u32 = 1 << 31;
/// Finito, nessuno ha risposto, risposta rovinata: si cancellano riscrivendoli.
const DONE: u32 = 1 << 30;
const BAD: u32 = 1 << 28 | 1 << 25;

/// Un canale: dove sta il comando (dopo vengono cinque parole di dati), e la parte che non cambia.
#[derive(Clone, Copy)]
pub struct Aux {
    at: u32,
    how: u32,
}

impl Aux {
    /// `beat` = quanto va diviso il suo orologio perché vada a 2 MHz; dalla 9ª generazione lo sa la scheda.
    pub fn new(model: Model, at: u32, beat: u32) -> Self {
        let how = if model.ver > 8 { 3 << 26 | 17 << 5 | 31 } else { (model.is(BDW) as u32) << 26 | 3 << 16 | beat };
        Aux { at, how }
    }

    /// Una richiesta: comando, indirizzo, e i byte da mandare o da riempire. Chi non risponde vale come un no.
    pub fn ask<H: Host, R: Regs>(self, hw: &mut Hw<H, R>, how: u8, to: u32, d: &mut [u8]) -> Reply {
        let (read, n) = (how & 1 == 1, d.len());
        let mut m = [0; 20];
        m[..4].copy_from_slice(&[how << 4 | (to >> 16) as u8, (to >> 8) as u8, to as u8, (n as u8).wrapping_sub(1)]);
        if !read {
            m[4..][..n].copy_from_slice(d);
        }
        // Senza byte, basta l'indirizzo.
        let size = if n == 0 { 3 } else if read { 4 } else { 4 + n as u32 };
        for (i, w) in (1..).zip(m.chunks_exact(4)) {
            hw.io.w32(self.at + 4 * i, u32::from_be_bytes([w[0], w[1], w[2], w[3]]));
        }
        hw.io.w32(self.at, BUSY | DONE | BAD | size << 20 | self.how);
        hw.until(10_000, |r| r.r32(self.at) & BUSY == 0);
        let end = hw.io.r32(self.at);
        hw.io.w32(self.at, end & !BUSY | DONE | BAD);
        let byte = |i: usize| (hw.io.r32(self.at + 4 + (i as u32 & !3)) >> (24 - 8 * (i % 4))) as u8;
        // Il primo byte dice com'è andata, a chi parla DisplayPort e a chi parla coi due fili: zero è «fatto».
        let got = (end >> 20 & 0x1f) as usize;
        match byte(0) >> 4 {
            _ if end & (BUSY | DONE | BAD) != DONE || !(1..=20).contains(&got) => Reply::No,
            0 => {
                if read {
                    d.iter_mut().take(got - 1).enumerate().for_each(|(i, b)| *b = byte(1 + i));
                }
                Reply::Got(got - 1)
            }
            2 | 8 => Reply::Later,
            _ => Reply::No,
        }
    }
}

impl<H: Host, R: Regs> Hw<H, R> {
    /// Mezzo orologio dello schermo, in MHz, fino a Broadwell. `low` = Haswell a basso consumo.
    pub fn beat(&self, low: bool) -> u32 {
        let v = if self.model.ivy() { 0 } else { self.io.r32(CLOCK) };
        match v >> 26 & 3 {
            _ if self.model.ivy() => 200,
            0 => 225,
            _ if self.io.r32(0x4_2014) & 1 << 24 != 0 => 225,
            _ if self.model.is(HSW) => if low { 169 } else { 270 },
            1 => 270,
            2 => 169,
            _ => 338,
        }
    }
}
