//! Kernel compute riusabile per lo stesso resize RGBA8 nearest di Fusion.
//! Interpretabile sulla CPU e traducibile in TGSI; il driver deve ancora
//! collegare upload, binding, dispatch e readback delle fasce.

use crate::Program;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dispatch {
    params: [u32; 6],
    pixels: u32,
}

impl Dispatch {
    /// Buffer 0: immagine sorgente intera. Buffer 1: sola fascia di destinazione.
    /// Limiti in byte coerenti col backend TGSI (indirizzi a 32 bit).
    pub fn new(sw: u16, sh: u16, dw: u16, dh: u16, from: u16, to: u16) -> Option<Self> {
        if sw == 0 || sh == 0 || dw == 0 || dh == 0 || from >= to || to > dh {
            return None;
        }
        let [sw, sh, dw, dh, from, to] = [sw, sh, dw, dh, from, to].map(u32::from);
        if sw * sh > u32::MAX / 4 || dw * dh > u32::MAX / 4 {
            return None;
        }
        let pixels = (to - from) * dw;
        Some(Self { params: [sw, sh, dw, dh, from, pixels], pixels })
    }

    pub fn params(&self) -> &[u32] { &self.params }
    pub fn pixels(&self) -> u32 { self.pixels }
}

/// (x,y) destinazione → (floor(x·sw/dw), floor(y·sh/dh)) sorgente.
/// Il guard rende innocui i fili in eccesso nell'ultimo workgroup.
pub fn program() -> Program<32> {
    let mut p: Program<32> = Program::new();
    let gid = p.gid();
    let n = p.param(5);
    let valid = p.lt(gid, n);
    p.begin_if(valid);
    let sw = p.param(0);
    let sh = p.param(1);
    let dw = p.param(2);
    let dh = p.param(3);
    let from = p.param(4);
    let row = p.div(gid, dw);
    let row_offset = p.mul(row, dw);
    let x = p.sub(gid, row_offset);
    let y = p.add(row, from);
    let sx_scaled = p.mul(x, sw);
    let sy_scaled = p.mul(y, sh);
    let sx = p.div(sx_scaled, dw);
    let sy = p.div(sy_scaled, dh);
    let index = p.mad(sy, sw, sx);
    let word_shift = p.konst(2);
    let src_byte = p.shl(index, word_shift);
    let dst_byte = p.shl(gid, word_shift);
    let color = p.load(0, src_byte);
    p.store(1, dst_byte, color);
    p.end_if();
    p
}
