//! Stato dell'immagine in costruzione: mappe per blocco 4×4, fette, tile e parametri SAO.
use super::pic::Pic;
use super::syntax::{Pps, Sps};
use crate::{Error, Result};
use alloc::vec::Vec;

pub const F_INTRA: u8 = 1;
pub const F_SKIP: u8 = 2;
/// Nessun filtro in-loop sui campioni (transquant bypass, o PCM con filtro disabilitato).
pub const F_NOFILT: u8 = 4;
/// Il blocco di trasformata luma ha coefficienti non nulli.
pub const F_NZ: u8 = 8;

/// Bordi per blocco 4×4: sinistro/alto, di trasformata o di predizione.
pub const E_TU_V: u8 = 1;
pub const E_PU_V: u8 = 2;
pub const E_TU_H: u8 = 4;
pub const E_PU_H: u8 = 8;

#[derive(Clone, Default, Debug)]
pub struct SliceInfo {
    pub addr: usize,
    pub deblock_disabled: bool,
    pub beta_off: i32,
    pub tc_off: i32,
    pub lf_across: bool,
    pub sao_luma: bool,
    pub sao_chroma: bool,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Sao {
    pub typ: [u8; 3],
    pub band: [u8; 3],
    pub eo: [u8; 3],
    pub off: [[i8; 4]; 3],
}

pub struct Frame {
    pub sps: Sps,
    pub pps: Pps,
    pub pic: Pic,
    pub w4: usize,
    pub h4: usize,
    pub flags: Vec<u8>,
    pub depth: Vec<u8>,
    pub ipm: Vec<u8>,
    pub qp: Vec<i8>,
    pub edges: Vec<u8>,
    /// Ordine z per blocco 4×4 (include l'ordine delle tile).
    pub zs: Vec<u32>,
    pub cw: usize,
    pub ch: usize,
    pub tile_id: Vec<u16>,
    pub rs2ts: Vec<usize>,
    pub ts2rs: Vec<usize>,
    pub col_bd: Vec<usize>,
    pub row_bd: Vec<usize>,
    /// Per CTB (raster): indice in `slices`, -1 se non decodificato.
    pub ctb_slice: Vec<i32>,
    pub slices: Vec<SliceInfo>,
    pub sao: Vec<Sao>,
    pub last_qp: i32,
    pub decoded: usize,
    pub wpp_ctx: Option<[u8; super::tab::NCTX]>,
    pub ds_ctx: Option<[u8; super::tab::NCTX]>,
    pub key: bool,
}

impl Frame {
    pub fn new(sps: &Sps, pps: &Pps, poc: i32) -> Result<Frame> {
        let (w, h) = (sps.w as usize, sps.h as usize);
        let (cw, ch) = (sps.ctb_w(), sps.ctb_h());
        let (colw, rowh) = pps.tile_layout(cw, ch)?;
        let mut col_bd = alloc::vec![0usize];
        for x in &colw {
            col_bd.push(col_bd.last().unwrap() + x);
        }
        let mut row_bd = alloc::vec![0usize];
        for x in &rowh {
            row_bd.push(row_bd.last().unwrap() + x);
        }
        let mut rs2ts = alloc::vec![0usize; cw * ch];
        let mut ts2rs = alloc::vec![0usize; cw * ch];
        let mut tile_id = alloc::vec![0u16; cw * ch];
        for rs in 0..cw * ch {
            let (tbx, tby) = (rs % cw, rs / cw);
            let tx = (0..colw.len()).find(|&i| tbx >= col_bd[i] && tbx < col_bd[i + 1]).ok_or(Error::Corrupt)?;
            let ty = (0..rowh.len()).find(|&i| tby >= row_bd[i] && tby < row_bd[i + 1]).ok_or(Error::Corrupt)?;
            let mut v = 0;
            for i in 0..tx {
                v += rowh[ty] * colw[i];
            }
            for j in 0..ty {
                v += cw * rowh[j];
            }
            v += (tby - row_bd[ty]) * colw[tx] + tbx - col_bd[tx];
            rs2ts[rs] = v;
            ts2rs[v] = rs;
            tile_id[rs] = (ty * colw.len() + tx) as u16;
        }
        let (w4, h4) = (w / 4, h / 4);
        let sh = sps.ctb_log2 - 2;
        let mut zs = alloc::vec![0u32; w4 * h4];
        for y in 0..h4 {
            for x in 0..w4 {
                let rs = (y >> sh) * cw + (x >> sh);
                let mut z = 0u32;
                for b in 0..sh {
                    z |= (((x >> b) & 1) as u32) << (2 * b);
                    z |= (((y >> b) & 1) as u32) << (2 * b + 1);
                }
                zs[y * w4 + x] = ((rs2ts[rs] as u32) << (2 * sh)) + z;
            }
        }
        Ok(Frame {
            sps: sps.clone(),
            pps: pps.clone(),
            pic: Pic::new(w, h, poc, true),
            w4,
            h4,
            flags: alloc::vec![0; w4 * h4],
            depth: alloc::vec![0; w4 * h4],
            ipm: alloc::vec![1; w4 * h4],
            qp: alloc::vec![0; w4 * h4],
            edges: alloc::vec![0; w4 * h4],
            zs,
            cw,
            ch,
            tile_id,
            rs2ts,
            ts2rs,
            col_bd,
            row_bd,
            ctb_slice: alloc::vec![-1; cw * ch],
            slices: Vec::new(),
            sao: alloc::vec![Sao::default(); cw * ch],
            last_qp: 0,
            decoded: 0,
            wpp_ctx: None,
            ds_ctx: None,
            key: false,
        })
    }

    #[inline]
    pub fn i4(&self, x: usize, y: usize) -> usize {
        (y >> 2) * self.w4 + (x >> 2)
    }

    /// Disponibilità secondo l'ordine z (6.4.1): (xn,yn) già decodificato, stessa fetta e stessa tile.
    pub fn avail(&self, xc: usize, yc: usize, xn: i32, yn: i32) -> bool {
        if xn < 0 || yn < 0 || xn as usize >= self.pic.w || yn as usize >= self.pic.h {
            return false;
        }
        let (xn, yn) = (xn as usize, yn as usize);
        if self.zs[self.i4(xn, yn)] > self.zs[self.i4(xc, yc)] {
            return false;
        }
        let sh = self.sps.ctb_log2;
        let (rc, rn) = ((yc >> sh) * self.cw + (xc >> sh), (yn >> sh) * self.cw + (xn >> sh));
        if rc == rn {
            return true;
        }
        let (sc, sn) = (self.ctb_slice[rc], self.ctb_slice[rn]);
        if sn < 0 || sc < 0 || self.slices[sc as usize].addr != self.slices[sn as usize].addr {
            return false;
        }
        self.tile_id[rc] == self.tile_id[rn]
    }

    pub fn fill(a: &mut [u8], w4: usize, x: usize, y: usize, w: usize, h: usize, v: u8) {
        for r in 0..(h >> 2).max(1) {
            let o = ((y >> 2) + r) * w4 + (x >> 2);
            for c in 0..(w >> 2).max(1) {
                a[o + c] = v;
            }
        }
    }
}
