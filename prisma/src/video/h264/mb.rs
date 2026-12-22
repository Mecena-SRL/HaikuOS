//! Dati di fetta di H.264: macroblocchi, predizione del moto, residui e ricostruzione.
use super::dsp::{self, clip, Plane};
use super::entropy::{Cabac, Vlcs};
use super::syntax::{Bits, Pps, SliceHeader, SliceType, Sps, ZIGZAG4};
use super::tab::*;
use crate::{Error, Result};
use alloc::{rc::Rc, vec::Vec};

/// Immagine decodificata con i dati di moto che servono alla predizione diretta.
pub struct Pic {
    pub w: usize,
    pub h: usize,
    pub y: Vec<u8>,
    pub u: Vec<u8>,
    pub v: Vec<u8>,
    pub mv: [Vec<[i16; 2]>; 2],
    pub refi: [Vec<i8>; 2],
    pub refid: [Vec<i32>; 2],
    pub poc: i32,
    pub id: i32,
}

impl Pic {
    pub fn new(mbw: usize, mbh: usize, id: i32, poc: i32) -> Pic {
        let (w, h) = (mbw * 16, mbh * 16);
        Pic {
            w,
            h,
            y: alloc::vec![0; w * h],
            u: alloc::vec![128; w * h / 4],
            v: alloc::vec![128; w * h / 4],
            mv: [alloc::vec![[0; 2]; mbw * mbh * 16], alloc::vec![[0; 2]; mbw * mbh * 16]],
            refi: [alloc::vec![-1; mbw * mbh * 4], alloc::vec![-1; mbw * mbh * 4]],
            refid: [alloc::vec![-1; mbw * mbh * 4], alloc::vec![-1; mbw * mbh * 4]],
            poc,
            id,
        }
    }
}

#[derive(Clone)]
pub struct MbInfo {
    pub slice: i32,
    /// 0 inter, 1 I4x4, 2 I8x8, 3 I16x16, 4 PCM
    pub kind: u8,
    pub skip: bool,
    pub b_direct16: bool,
    pub t8: bool,
    pub qp: i8,
    pub cbp: u8,
    pub cmode: u8,
    pub direct: u8,
    pub nz: [u8; 24],
    pub cbf: u32,
    /// Un bit per blocco 4×4 luma: ha coefficienti (per il filtro; con 8×8 vale per tutto il blocco).
    pub cf: u16,
    pub ipm: [i8; 16],
    pub mvd: [[[u8; 2]; 16]; 2],
}

impl Default for MbInfo {
    fn default() -> MbInfo {
        MbInfo { slice: -1, kind: 0, skip: false, b_direct16: false, t8: false, qp: 0, cbp: 0, cmode: 0, direct: 0, nz: [0; 24], cbf: 0, cf: 0, ipm: [2; 16], mvd: [[[0; 2]; 16]; 2] }
    }
}

impl MbInfo {
    pub fn intra(&self) -> bool {
        self.kind != 0
    }
}

#[derive(Clone, Copy, Default)]
pub struct SliceInfo {
    pub idc: u32,
    pub alpha: i32,
    pub beta: i32,
    pub cqo: [i32; 2],
}

/// Immagine in costruzione.
pub struct Cur {
    pub pic: Pic,
    pub mb: Vec<MbInfo>,
    pub slices: Vec<SliceInfo>,
    pub mbw: usize,
    pub mbh: usize,
    pub decoded: usize,
}

impl Cur {
    pub fn new(mbw: usize, mbh: usize, id: i32, poc: i32) -> Cur {
        Cur { pic: Pic::new(mbw, mbh, id, poc), mb: alloc::vec![MbInfo::default(); mbw * mbh], slices: Vec::new(), mbw, mbh, decoded: 0 }
    }
}

const NORM4: [[i32; 3]; 6] = [[10, 16, 13], [11, 18, 14], [13, 20, 16], [14, 23, 18], [16, 25, 20], [18, 29, 23]];
const NORM8: [[i32; 6]; 6] = [[20, 18, 32, 19, 25, 24], [22, 19, 35, 21, 28, 26], [26, 23, 42, 24, 33, 31], [28, 25, 45, 26, 35, 33], [32, 28, 51, 30, 40, 38], [36, 32, 58, 34, 46, 43]];

fn norm8(m: usize, i: usize, j: usize) -> i32 {
    let k = if i % 4 == 0 && j % 4 == 0 {
        0
    } else if i % 2 == 1 && j % 2 == 1 {
        1
    } else if i % 4 == 2 && j % 4 == 2 {
        2
    } else if (i % 4 == 0 && j % 2 == 1) || (i % 2 == 1 && j % 4 == 0) {
        3
    } else if (i % 4 == 0 && j % 4 == 2) || (i % 4 == 2 && j % 4 == 0) {
        4
    } else {
        5
    };
    NORM8[m][k]
}

/// Posizione (x, y) in 4×4 del blocco luma `b` nell'ordine di decodifica.
pub fn blk_xy(b: usize) -> (usize, usize) {
    ((b & 1) + ((b >> 2) & 1) * 2, ((b >> 1) & 1) + ((b >> 3) & 1) * 2)
}

fn zidx(x: usize, y: usize) -> usize {
    ((y >> 1) * 2 + (x >> 1)) * 4 + (y & 1) * 2 + (x & 1)
}

pub struct Slice<'a> {
    pub cur: &'a mut Cur,
    pub refs: [Vec<Rc<Pic>>; 2],
    pub hdr: &'a SliceHeader,
    pub sps: &'a Sps,
    pub pps: &'a Pps,
    pub vlc: &'a Vlcs,
    pub sid: i32,
    pub data: &'a [u8],
    bits: Bits<'a>,
    stop: usize,
    cab: Option<Cabac<'a>>,
    qp: i32,
    last_dqp: bool,
    ls4: [[[i32; 16]; 6]; 6],
    ls8: [[[i32; 64]; 6]; 2],
    // macroblock corrente
    mbx: usize,
    mby: usize,
    addr: usize,
    done: u16,
    w4: usize,
    w8: usize,
    // coefficienti del macroblocco corrente
    luma: [[i32; 16]; 16],
    luma8: [[i32; 64]; 4],
    ldc: [i32; 16],
    cdc: [[i32; 4]; 2],
    cac: [[[i32; 16]; 4]; 2],
    cur_poc: i32,
    /// [lista][indice] = riferimento a lungo termine
    pub long: [Vec<bool>; 2],
}

type Mv = [i32; 2];

impl<'a> Slice<'a> {
    pub fn new(cur: &'a mut Cur, refs: [Vec<Rc<Pic>>; 2], hdr: &'a SliceHeader, sps: &'a Sps, pps: &'a Pps, vlc: &'a Vlcs, data: &'a [u8], sid: i32, poc: i32) -> Slice<'a> {
        let (w4, w8) = (cur.mbw * 4, cur.mbw * 2);
        // matrici di scala
        let flat4 = [[16u8; 16]; 6];
        let flat8 = [[16u8; 64]; 2];
        let (l4, l8) = match (&pps.scaling, &sps.scaling) {
            (Some(p), _) => (p.0, p.1),
            (None, Some(s)) => (s.0, s.1),
            _ => (flat4, flat8),
        };
        let mut ls4 = [[[0i32; 16]; 6]; 6];
        let mut ls8 = [[[0i32; 64]; 6]; 2];
        for m in 0..6 {
            for l in 0..6 {
                for p in 0..16 {
                    let (i, j) = (p / 4, p % 4);
                    let n = if i % 2 == 0 && j % 2 == 0 {
                        NORM4[m][0]
                    } else if i % 2 == 1 && j % 2 == 1 {
                        NORM4[m][1]
                    } else {
                        NORM4[m][2]
                    };
                    ls4[l][m][p] = l4[l][p] as i32 * n;
                }
            }
            for l in 0..2 {
                for p in 0..64 {
                    ls8[l][m][p] = l8[l][p] as i32 * norm8(m, p / 8, p % 8);
                }
            }
        }
        // posizione dell'ultimo bit a 1 (bit di arresto)
        let mut stop = data.len() * 8;
        while stop > 0 && (data[(stop - 1) >> 3] >> (7 - ((stop - 1) & 7))) & 1 == 0 {
            stop -= 1;
        }
        let stop = stop.saturating_sub(1);
        let mut bits = Bits::new(data);
        bits.pos = hdr.data_pos;
        let qp = hdr.qp;
        let mut s = Slice {
            cur,
            refs,
            hdr,
            sps,
            pps,
            vlc,
            sid,
            data,
            bits,
            stop,
            cab: None,
            qp,
            last_dqp: false,
            ls4,
            ls8,
            mbx: 0,
            mby: 0,
            addr: 0,
            done: 0,
            w4,
            w8,
            luma: [[0; 16]; 16],
            luma8: [[0; 64]; 4],
            ldc: [0; 16],
            cdc: [[0; 4]; 2],
            cac: [[[0; 16]; 4]; 2],
            cur_poc: poc,
            long: [Vec::new(), Vec::new()],
        };
        if pps.cabac {
            let byte = (hdr.data_pos + 7) >> 3;
            let model = if hdr.kind == SliceType::I { 0 } else { hdr.cabac_init_idc as usize + 1 };
            s.cab = Some(Cabac::new(data, byte, qp, model));
        }
        s
    }

    // ---------------------------------------------------------------- ciclo di fetta

    pub fn run(&mut self) -> Result<()> {
        let total = self.cur.mbw * self.cur.mbh;
        let mut addr = self.hdr.first_mb as usize;
        if addr >= total {
            return Err(Error::Corrupt);
        }
        let kind = self.hdr.kind;
        if self.cab.is_none() {
            loop {
                if kind != SliceType::I {
                    let run = self.bits.ue()? as usize;
                    if run > total {
                        return Err(Error::Corrupt);
                    }
                    for _ in 0..run {
                        if addr >= total {
                            return Err(Error::Corrupt);
                        }
                        self.skip_mb(addr)?;
                        addr += 1;
                    }
                    if run > 0 && self.bits.pos >= self.stop {
                        break;
                    }
                }
                if addr >= total {
                    break;
                }
                self.decode_mb(addr)?;
                addr += 1;
                if self.bits.pos >= self.stop || addr >= total {
                    break;
                }
            }
        } else {
            loop {
                self.set_pos(addr);
                if kind != SliceType::I {
                    let inc = self.skip_ctx();
                    let ctx = if kind == SliceType::P { 11 } else { 24 } + inc;
                    if self.cab().decision(ctx) == 1 {
                        self.skip_mb(addr)?;
                        addr += 1;
                        if self.cab().terminate() || addr >= total {
                            break;
                        }
                        continue;
                    }
                }
                self.decode_mb(addr)?;
                addr += 1;
                if self.cab().terminate() || addr >= total {
                    break;
                }
                if self.cab().overrun() {
                    return Err(Error::Eof);
                }
            }
        }
        Ok(())
    }

    fn cab(&mut self) -> &mut Cabac<'a> {
        self.cab.as_mut().unwrap()
    }

    fn set_pos(&mut self, addr: usize) {
        self.addr = addr;
        self.mbx = addr % self.cur.mbw;
        self.mby = addr / self.cur.mbw;
    }

    // ---------------------------------------------------------------- vicini

    fn avail(&self, a: usize) -> bool {
        self.cur.mb[a].slice == self.sid
    }
    fn left(&self) -> Option<usize> {
        (self.mbx > 0 && self.avail(self.addr - 1)).then(|| self.addr - 1)
    }
    fn top(&self) -> Option<usize> {
        (self.mby > 0 && self.avail(self.addr - self.cur.mbw)).then(|| self.addr - self.cur.mbw)
    }
    fn topright(&self) -> Option<usize> {
        (self.mby > 0 && self.mbx + 1 < self.cur.mbw && self.avail(self.addr - self.cur.mbw + 1)).then(|| self.addr - self.cur.mbw + 1)
    }
    fn topleft(&self) -> Option<usize> {
        (self.mby > 0 && self.mbx > 0 && self.avail(self.addr - self.cur.mbw - 1)).then(|| self.addr - self.cur.mbw - 1)
    }
    /// Vicino utilizzabile per la predizione intra.
    fn iok(&self, n: Option<usize>) -> bool {
        n.is_some_and(|a| !self.pps.constrained_intra || self.cur.mb[a].intra())
    }

    fn skip_ctx(&self) -> usize {
        let c = |n: Option<usize>| n.is_some_and(|a| !self.cur.mb[a].skip) as usize;
        c(self.left()) + c(self.top())
    }

    // ---------------------------------------------------------------- lettura sintassi

    fn ue(&mut self) -> Result<u32> {
        self.bits.ue()
    }

    fn rd_mb_type(&mut self) -> Result<u32> {
        if self.cab.is_none() {
            return self.ue();
        }
        let l = self.left();
        let t = self.top();
        match self.hdr.kind {
            SliceType::I => {
                let c = |n: Option<usize>| n.is_some_and(|a| !matches!(self.cur.mb[a].kind, 1 | 2)) as usize;
                let inc = c(l) + c(t);
                Ok(self.cabac_intra_type(3, true, inc))
            }
            SliceType::P => {
                let c = self.cab();
                if c.decision(14) == 0 {
                    if c.decision(15) == 0 {
                        Ok(3 * c.decision(16))
                    } else {
                        Ok(2 - c.decision(17))
                    }
                } else {
                    Ok(self.cabac_intra_type(17, false, 0) + 5)
                }
            }
            SliceType::B => {
                let cn = |n: Option<usize>| n.is_some_and(|a| !self.cur.mb[a].b_direct16) as usize;
                let inc = cn(l) + cn(t);
                let c = self.cab();
                if c.decision(27 + inc) == 0 {
                    return Ok(0);
                }
                if c.decision(27 + 3) == 0 {
                    return Ok(1 + c.decision(27 + 5));
                }
                let mut bits = c.decision(27 + 4) << 3;
                bits |= c.decision(27 + 5) << 2;
                bits |= c.decision(27 + 5) << 1;
                bits |= c.decision(27 + 5);
                Ok(if bits < 8 {
                    bits + 3
                } else if bits == 13 {
                    self.cabac_intra_type(32, false, 0) + 23
                } else if bits == 14 {
                    11
                } else if bits == 15 {
                    22
                } else {
                    let b = (bits << 1) | self.cab().decision(27 + 5);
                    b - 4
                })
            }
        }
    }

    fn cabac_intra_type(&mut self, base: usize, intra_slice: bool, inc: usize) -> u32 {
        let c = self.cab();
        let s = intra_slice as usize;
        let st;
        if intra_slice {
            if c.decision(base + inc) == 0 {
                return 0;
            }
            st = base + 2;
        } else {
            if c.decision(base) == 0 {
                return 0;
            }
            st = base;
        }
        if c.terminate() {
            return 25;
        }
        let mut t = 1;
        t += 12 * c.decision(st + 1);
        if c.decision(st + 2) == 1 {
            t += 4 + 4 * c.decision(st + 2 + s);
        }
        t += 2 * c.decision(st + 3 + s);
        t += c.decision(st + 3 + 2 * s);
        t
    }

    fn rd_sub_type(&mut self) -> Result<u32> {
        if self.cab.is_none() {
            return self.ue();
        }
        let isp = self.hdr.kind == SliceType::P;
        let c = self.cab();
        if isp {
            if c.decision(21) == 1 {
                return Ok(0);
            }
            if c.decision(22) == 0 {
                return Ok(1);
            }
            return Ok(if c.decision(23) == 1 { 2 } else { 3 });
        }
        if c.decision(36) == 0 {
            return Ok(0);
        }
        if c.decision(37) == 0 {
            return Ok(1 + c.decision(39));
        }
        let mut t = 3;
        if c.decision(38) == 1 {
            if c.decision(39) == 1 {
                return Ok(11 + c.decision(39));
            }
            t += 4;
        }
        t += 2 * c.decision(39);
        t += c.decision(39);
        Ok(t)
    }

    /// Indice di riferimento della partizione il cui blocco 8×8 in alto a sinistra è (b8x, b8y) locale al macroblocco.
    fn rd_ref(&mut self, l: usize, b8x: usize, b8y: usize, max: usize) -> Result<i32> {
        if max == 0 {
            return Ok(0);
        }
        if self.cab.is_none() {
            return if max == 1 { Ok(1 - self.bits.bit() as i32) } else {
                let v = self.ue()?;
                if v as usize > max { Err(Error::Corrupt) } else { Ok(v as i32) }
            };
        }
        // contesto: riferimento > 0 dei vicini A e B, esclusi i blocchi diretti
        let cond = |s: &Slice, gx: i32, gy: i32| -> usize {
            if gx < 0 || gy < 0 || gx >= s.w8 as i32 || gy >= (s.cur.mbh * 2) as i32 {
                return 0;
            }
            let ma = (gy as usize >> 1) * s.cur.mbw + (gx as usize >> 1);
            if ma != s.addr && s.cur.mb[ma].slice != s.sid {
                return 0;
            }
            let m = &s.cur.mb[ma];
            if m.direct >> (((gy & 1) * 2 + (gx & 1)) as u8) & 1 == 1 {
                return 0;
            }
            (s.cur.pic.refi[l][gy as usize * s.w8 + gx as usize] > 0) as usize
        };
        let (gx, gy) = ((self.mbx * 2 + b8x) as i32, (self.mby * 2 + b8y) as i32);
        let mut ctx = cond(self, gx - 1, gy) + 2 * cond(self, gx, gy - 1);
        let mut r = 0;
        while self.cab().decision(54 + ctx) == 1 {
            r += 1;
            ctx = (ctx >> 2) + 4;
            if r > 31 {
                return Err(Error::Corrupt);
            }
        }
        if r as usize > max {
            return Err(Error::Corrupt);
        }
        Ok(r)
    }

    /// mvd di una componente; (gx, gy) è il blocco 4×4 in alto a sinistra della partizione.
    fn rd_mvd(&mut self, l: usize, comp: usize, gx: usize, gy: usize) -> Result<i32> {
        if self.cab.is_none() {
            return self.bits.se();
        }
        let get = |s: &Slice, x: i32, y: i32| -> u32 {
            if x < 0 || y < 0 {
                return 0;
            }
            let ma = (y as usize >> 2) * s.cur.mbw + (x as usize >> 2);
            if ma != s.addr && s.cur.mb[ma].slice != s.sid {
                return 0;
            }
            s.cur.mb[ma].mvd[l][((y & 3) * 4 + (x & 3)) as usize][comp] as u32
        };
        let sum = get(self, gx as i32 - 1, gy as i32) + get(self, gx as i32, gy as i32 - 1);
        let base = if comp == 0 { 40 } else { 47 };
        let inc = if sum < 3 { 0 } else if sum > 32 { 2 } else { 1 };
        let c = self.cab();
        if c.decision(base + inc) == 0 {
            return Ok(0);
        }
        let mut mvd = 1i32;
        let mut ctx = 3;
        while mvd < 9 && c.decision(base + ctx) == 1 {
            if ctx < 6 {
                ctx += 1;
            }
            mvd += 1;
        }
        if mvd >= 9 {
            let mut k = 3;
            while c.bypass() == 1 {
                mvd += 1 << k;
                k += 1;
                if k > 24 {
                    return Err(Error::Corrupt);
                }
            }
            while k > 0 {
                k -= 1;
                mvd += (c.bypass() as i32) << k;
            }
        }
        Ok(if c.bypass() == 1 { -mvd } else { mvd })
    }

    fn rd_chroma_mode(&mut self) -> Result<u8> {
        if self.cab.is_none() {
            let v = self.ue()?;
            return if v > 3 { Err(Error::Corrupt) } else { Ok(v as u8) };
        }
        let c = |n: Option<usize>| n.is_some_and(|a| self.cur.mb[a].intra() && self.cur.mb[a].kind != 4 && self.cur.mb[a].cmode != 0) as usize;
        let inc = c(self.left()) + c(self.top());
        let c = self.cab();
        if c.decision(64 + inc) == 0 {
            return Ok(0);
        }
        if c.decision(67) == 0 {
            return Ok(1);
        }
        Ok(if c.decision(67) == 0 { 2 } else { 3 })
    }

    fn rd_cbp(&mut self, intra: bool) -> Result<u8> {
        if self.cab.is_none() {
            let v = self.ue()? as usize;
            if v >= 48 {
                return Err(Error::Corrupt);
            }
            return Ok(if intra { CBP_INTRA[v] } else { CBP_INTER[v] });
        }
        let l = self.left();
        let t = self.top();
        let mut luma = 0u8;
        for b8 in 0..4 {
            let (x, y) = (b8 & 1, b8 >> 1);
            let a = if x > 0 {
                (luma >> (b8 - 1)) & 1 == 0
            } else {
                l.is_some_and(|m| (self.cur.mb[m].cbp >> (b8 + 1)) & 1 == 0)
            };
            let b = if y > 0 {
                (luma >> (b8 - 2)) & 1 == 0
            } else {
                t.is_some_and(|m| (self.cur.mb[m].cbp >> (b8 + 2)) & 1 == 0)
            };
            let inc = a as usize + 2 * b as usize;
            let bit = self.cab().decision(73 + inc);
            luma |= (bit as u8) << b8;
        }
        let cc = |s: &Slice, n: Option<usize>, two: bool| n.is_some_and(|a| { let c = s.cur.mb[a].cbp >> 4; if two { c == 2 } else { c != 0 } }) as usize;
        let inc0 = cc(self, l, false) + 2 * cc(self, t, false);
        let inc1 = cc(self, l, true) + 2 * cc(self, t, true);
        let mut chroma = 0u8;
        if self.cab().decision(77 + inc0) == 1 {
            chroma = 1 + self.cab().decision(77 + 4 + inc1) as u8;
        }
        Ok(luma | (chroma << 4))
    }

    fn rd_qp_delta(&mut self) -> Result<i32> {
        if self.cab.is_none() {
            return self.bits.se();
        }
        let last = self.last_dqp as usize;
        let c = self.cab();
        if c.decision(60 + last) == 0 {
            return Ok(0);
        }
        let mut ctx = 2;
        let mut v = 1;
        while c.decision(60 + ctx) == 1 {
            ctx = 3;
            v += 1;
            if v > 110 {
                return Err(Error::Corrupt);
            }
        }
        Ok(if v & 1 == 1 { (v + 1) >> 1 } else { -(v >> 1) })
    }

    fn rd_t8(&mut self) -> bool {
        if self.cab.is_none() {
            return self.bits.flag();
        }
        let c = |n: Option<usize>| n.is_some_and(|a| self.cur.mb[a].t8) as usize;
        let inc = c(self.left()) + c(self.top());
        self.cab().decision(399 + inc) == 1
    }

    // ---------------------------------------------------------------- macroblocco

    fn new_mb(&mut self, addr: usize) {
        self.set_pos(addr);
        self.done = 0;
        let mut m = MbInfo::default();
        m.slice = self.sid;
        m.qp = self.qp as i8;
        self.cur.mb[addr] = m;
        self.cur.decoded += 1;
    }

    fn skip_mb(&mut self, addr: usize) -> Result<()> {
        self.new_mb(addr);
        self.last_dqp = false;
        self.cur.mb[addr].skip = true;
        if self.hdr.kind == SliceType::P {
            let mv = self.pskip_mv();
            self.set_part(0, 0, 0, 4, 4, 0, mv);
            self.mc_region(0, 0, 4, 4)?;
        } else {
            self.cur.mb[addr].b_direct16 = true;
            self.cur.mb[addr].direct = 15;
            self.direct_pred(0xF)?;
            self.mc_direct(0xF)?;
        }
        self.finish_mb(addr);
        Ok(())
    }

    fn finish_mb(&mut self, addr: usize) {
        // identificatori delle immagini di riferimento, per filtro e predizione diretta
        let (mbw, w8) = (self.cur.mbw, self.w8);
        for l in 0..2 {
            for b in 0..4 {
                let gi = ((addr / mbw) * 2 + (b >> 1)) * w8 + (addr % mbw) * 2 + (b & 1);
                let r = self.cur.pic.refi[l][gi];
                self.cur.pic.refid[l][gi] = if r >= 0 { self.refs[l].get(r as usize).map_or(-1, |p| p.id) } else { -1 };
            }
        }
    }

    pub fn decode_mb(&mut self, addr: usize) -> Result<()> {
        self.new_mb(addr);
        let kind = self.hdr.kind;
        let t = self.rd_mb_type()?;
        // numerazione unificata
        let (intra_t, inter_t): (Option<u32>, u32) = match kind {
            SliceType::I => (Some(t), 0),
            SliceType::P => {
                if t >= 5 { (Some(t - 5), 0) } else { (None, t) }
            }
            SliceType::B => {
                if t >= 23 { (Some(t - 23), 0) } else { (None, t) }
            }
        };
        if let Some(it) = intra_t {
            if it > 25 {
                return Err(Error::Corrupt);
            }
            return self.intra_mb(addr, it);
        }
        self.inter_mb(addr, inter_t)
    }

    // ---------------------------------------------------------------- intra

    fn intra_mb(&mut self, addr: usize, it: u32) -> Result<()> {
        if it == 25 {
            return self.pcm_mb(addr);
        }
        let mut cbp = 0u8;
        let mut i16mode = 0u8;
        let mut t8 = false;
        if it == 0 {
            self.cur.mb[addr].kind = 1;
            if self.pps.transform8x8 {
                t8 = self.rd_t8();
                if t8 {
                    self.cur.mb[addr].kind = 2;
                    self.cur.mb[addr].t8 = true;
                }
            }
            // modi di predizione
            let n = if t8 { 4 } else { 16 };
            for b in 0..n {
                let (flag, rem) = if self.cab.is_none() {
                    let f = self.bits.flag();
                    (f, if f { 0 } else { self.bits.bits(3) })
                } else {
                    let c = self.cab();
                    let f = c.decision(68) == 1;
                    let mut r = 0;
                    if !f {
                        r = c.decision(69);
                        r |= c.decision(69) << 1;
                        r |= c.decision(69) << 2;
                    }
                    (f, r)
                };
                let (bx, by) = if t8 { ((b & 1) * 2, (b >> 1) * 2) } else { blk_xy(b) };
                let pm = self.pred_ipm(bx, by);
                let mode = if flag { pm } else if (rem as i32) < pm { rem as i32 } else { rem as i32 + 1 };
                let m = &mut self.cur.mb[addr].ipm;
                if t8 {
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        m[(by + dy) * 4 + bx + dx] = mode as i8;
                    }
                } else {
                    m[by * 4 + bx] = mode as i8;
                }
            }
            self.cur.mb[addr].cmode = self.rd_chroma_mode()?;
            cbp = self.rd_cbp(true)?;
        } else {
            let k = it - 1;
            self.cur.mb[addr].kind = 3;
            i16mode = (k % 4) as u8;
            let cc = ((k / 4) % 3) as u8;
            cbp = (if k >= 12 { 15 } else { 0 }) | (cc << 4);
            self.cur.mb[addr].cmode = self.rd_chroma_mode()?;
        }
        self.cur.mb[addr].cbp = cbp;
        let i16 = it != 0;
        if cbp != 0 || i16 {
            let dq = self.rd_qp_delta()?;
            self.last_dqp = dq != 0;
            if !(-26..=25).contains(&dq) {
                return Err(Error::Corrupt);
            }
            self.qp = (self.qp + dq + 52) % 52;
            self.cur.mb[addr].qp = self.qp as i8;
        } else {
            self.last_dqp = false;
        }
        self.residual(addr, true, i16)?;
        self.recon_intra(addr, i16mode)?;
        self.finish_mb(addr);
        Ok(())
    }

    fn pred_ipm(&self, bx: usize, by: usize) -> i32 {
        let m = &self.cur.mb[self.addr];
        let nb = |ma: Option<usize>, idx: usize| -> Option<i32> {
            // None = non disponibile → predizione DC forzata
            let a = ma?;
            let n = &self.cur.mb[a];
            if !n.intra() && self.pps.constrained_intra {
                return None;
            }
            Some(if matches!(n.kind, 1 | 2) { n.ipm[idx] as i32 } else { 2 })
        };
        let a = if bx > 0 { Some(m.ipm[by * 4 + bx - 1] as i32) } else { nb(self.left(), by * 4 + 3) };
        let b = if by > 0 { Some(m.ipm[(by - 1) * 4 + bx] as i32) } else { nb(self.top(), 12 + bx) };
        match (a, b) {
            (Some(a), Some(b)) => a.min(b),
            _ => 2,
        }
    }

    fn pcm_mb(&mut self, addr: usize) -> Result<()> {
        self.cur.mb[addr].kind = 4;
        self.cur.mb[addr].cbp = 0x2f;
        self.cur.mb[addr].cbf = 0xffff_ffff;
        self.cur.mb[addr].nz = [16; 24];
        self.cur.mb[addr].qp = 0;
        self.last_dqp = false;
        let mut pos;
        if let Some(c) = self.cab.as_ref() {
            pos = (c.pos + 7) >> 3;
        } else {
            self.bits.align();
            pos = self.bits.pos >> 3;
        }
        let need = 384;
        if pos + need > self.data.len() {
            return Err(Error::Eof);
        }
        let (px, py) = (self.mbx * 16, self.mby * 16);
        let pw = self.cur.pic.w;
        for y in 0..16 {
            for x in 0..16 {
                self.cur.pic.y[(py + y) * pw + px + x] = self.data[pos + y * 16 + x];
            }
        }
        pos += 256;
        for p in 0..2 {
            for y in 0..8 {
                for x in 0..8 {
                    let v = self.data[pos + y * 8 + x];
                    let i = (self.mby * 8 + y) * (pw / 2) + self.mbx * 8 + x;
                    if p == 0 { self.cur.pic.u[i] = v } else { self.cur.pic.v[i] = v }
                }
            }
            pos += 64;
        }
        if self.cab.is_some() {
            self.cab().restart(pos);
        } else {
            self.bits.pos = pos * 8;
        }
        self.finish_mb(addr);
        Ok(())
    }

    // ---------------------------------------------------------------- residui

    fn nz_n(&self, plane: usize, x: usize, y: usize) -> i32 {
        let (n, base) = if plane == 0 { (4usize, 0usize) } else { (2, 16 + (plane - 1) * 4) };
        let m = &self.cur.mb[self.addr];
        let a = if x > 0 { Some(m.nz[base + y * n + x - 1]) } else { self.left().map(|l| self.cur.mb[l].nz[base + y * n + n - 1]) };
        let b = if y > 0 { Some(m.nz[base + (y - 1) * n + x]) } else { self.top().map(|t| self.cur.mb[t].nz[base + (n - 1) * n + x]) };
        match (a, b) {
            (Some(a), Some(b)) => (a as i32 + b as i32 + 1) >> 1,
            (Some(a), None) => a as i32,
            (None, Some(b)) => b as i32,
            _ => 0,
        }
    }

    /// Contesto di coded_block_flag per un blocco 4×4 (luma o croma) o DC.
    fn cbf_ctx(&self, cat: usize, plane: usize, x: usize, y: usize) -> usize {
        let m = &self.cur.mb[self.addr];
        let intra = m.intra();
        let unav = intra as usize;
        match cat {
            0 | 3 => {
                let bit = if cat == 0 { 24 } else { 24 + plane };
                let f = |n: Option<usize>, ex: bool| match n {
                    Some(a) => (self.cur.mb[a].cbf >> bit) & 1,
                    None => ex as u32,
                };
                (f(self.left(), intra) + 2 * f(self.top(), intra)) as usize
            }
            _ => {
                let (n, base) = if plane == 0 { (4usize, 0usize) } else { (2, 16 + (plane - 1) * 4) };
                let a = if x > 0 { (m.cbf >> (base + y * n + x - 1)) & 1 } else {
                    match self.left() {
                        Some(l) => (self.cur.mb[l].cbf >> (base + y * n + n - 1)) & 1,
                        None => unav as u32,
                    }
                };
                let b = if y > 0 { (m.cbf >> (base + (y - 1) * n + x)) & 1 } else {
                    match self.top() {
                        Some(t) => (self.cur.mb[t].cbf >> (base + (n - 1) * n + x)) & 1,
                        None => unav as u32,
                    }
                };
                (a + 2 * b) as usize
            }
        }
    }

    /// Un blocco di coefficienti. `out` riceve i livelli in ordine di scansione (posizione `k` = indice di scansione).
    /// `start`..`start+count`. Ritorna il numero di coefficienti non nulli.
    fn block(&mut self, cat: usize, plane: usize, x: usize, y: usize, out: &mut [i32; 64], start: usize, count: usize) -> Result<usize> {
        if self.cab.is_none() {
            let nc = match cat {
                3 => -1,
                0 => self.nz_n(0, 0, 0),
                _ => self.nz_n(plane, x, y),
            };
            return self.cavlc_block(nc, out, start, count);
        }
        if cat != 5 {
            let inc = self.cbf_ctx(cat, plane, x, y);
            if self.cab().decision(85 + [0, 4, 8, 12, 16][cat] + inc) == 0 {
                return Ok(0);
            }
        }
        let (sig_b, last_b, abs_b) = if cat == 5 { (402, 417, 426) } else {
            (105 + [0, 15, 29, 44, 47][cat], 166 + [0, 15, 29, 44, 47][cat], 227 + [0, 10, 20, 30, 39][cat])
        };
        let mut idx = [0usize; 64];
        let mut n = 0;
        let last_i = count - 1;
        let c = self.cab.as_mut().unwrap();
        let mut i = 0;
        let mut found_last = false;
        while i < last_i {
            let (si, li) = if cat == 5 { (SIG8[i] as usize, LAST8[i] as usize) } else if cat == 3 { (i.min(2), i.min(2)) } else { (i, i) };
            if c.decision(sig_b + si) == 1 {
                idx[n] = i;
                n += 1;
                if c.decision(last_b + li) == 1 {
                    found_last = true;
                    break;
                }
            }
            i += 1;
        }
        if !found_last {
            idx[n] = last_i;
            n += 1;
        }
        let (mut eq1, mut gt1) = (0usize, 0usize);
        for k in (0..n).rev() {
            let inc0 = if gt1 != 0 { 0 } else { (1 + eq1).min(4) };
            let mut lvl;
            if c.decision(abs_b + inc0) == 0 {
                lvl = 1;
                eq1 += 1;
            } else {
                let inc1 = 5 + gt1.min(4 - (cat == 3) as usize);
                let mut v = 2;
                while v < 15 && c.decision(abs_b + inc1) == 1 {
                    v += 1;
                }
                if v >= 15 {
                    let mut k = 0;
                    while c.bypass() == 1 {
                        v += 1 << k;
                        k += 1;
                        if k > 24 {
                            return Err(Error::Corrupt);
                        }
                    }
                    while k > 0 {
                        k -= 1;
                        v += (c.bypass() as i32) << k;
                    }
                }
                lvl = v;
                gt1 += 1;
            }
            if c.bypass() == 1 {
                lvl = -lvl;
            }
            out[start + idx[k]] = lvl;
        }
        Ok(n)
    }

    fn cavlc_block(&mut self, nc: i32, out: &mut [i32; 64], start: usize, count: usize) -> Result<usize> {
        let t = if nc < 0 { 4 } else if nc < 2 { 0 } else if nc < 4 { 1 } else if nc < 8 { 2 } else { 3 };
        let v = &self.vlc.coeff_token[t];
        let pk = self.bits.peek(16);
        let (len, val) = v.get(pk);
        if len == 0 {
            return Err(Error::Corrupt);
        }
        self.bits.pos += len as usize;
        let (tc, t1) = ((val >> 2) as usize, (val & 3) as usize);
        if tc == 0 {
            return Ok(0);
        }
        if tc > count {
            return Err(Error::Corrupt);
        }
        let mut level = [0i32; 16];
        let mut suffix = if tc > 10 && t1 < 3 { 1 } else { 0 };
        for i in 0..tc {
            if i < t1 {
                level[i] = 1 - 2 * self.bits.bit() as i32;
                continue;
            }
            let mut prefix = 0;
            while self.bits.bit() == 0 {
                prefix += 1;
                if prefix > 25 || self.bits.left() < 0 {
                    return Err(Error::Corrupt);
                }
            }
            let mut code = (prefix.min(15) << suffix) as i32;
            if suffix > 0 || prefix >= 14 {
                let size = if prefix == 14 && suffix == 0 { 4 } else if prefix >= 15 { prefix - 3 } else { suffix };
                if size > 0 {
                    code += self.bits.bits(size as u32) as i32;
                }
            }
            if prefix >= 15 && suffix == 0 {
                code += 15;
            }
            if prefix >= 16 {
                code += (1 << (prefix - 3)) - 4096;
            }
            if i == t1 && t1 < 3 {
                code += 2;
            }
            let l = if code & 1 == 0 { (code + 2) >> 1 } else { (-code - 1) >> 1 };
            level[i] = l;
            if suffix == 0 {
                suffix = 1;
            }
            if l.abs() > (3 << (suffix - 1)) && suffix < 6 {
                suffix += 1;
            }
        }
        let mut zeros = 0usize;
        if tc < count {
            let (len, z) = if count == 4 && nc < 0 {
                self.vlc.total_zeros_cdc[tc].get(self.bits.peek(3))
            } else {
                self.vlc.total_zeros[tc].get(self.bits.peek(9))
            };
            if len == 0 {
                return Err(Error::Corrupt);
            }
            self.bits.pos += len as usize;
            zeros = z as usize;
        }
        if tc + zeros > count {
            return Err(Error::Corrupt);
        }
        let mut run = [0usize; 16];
        let mut left = zeros;
        for i in 0..tc - 1 {
            if left > 0 {
                let (len, r) = self.vlc.run_before[left.min(7)].get(self.bits.peek(11));
                if len == 0 {
                    return Err(Error::Corrupt);
                }
                self.bits.pos += len as usize;
                run[i] = r as usize;
                if run[i] > left {
                    return Err(Error::Corrupt);
                }
                left -= run[i];
            }
        }
        run[tc - 1] = left;
        let mut pos: isize = -1;
        for i in (0..tc).rev() {
            pos += run[i] as isize + 1;
            out[start + pos as usize] = level[i];
        }
        Ok(tc)
    }

    /// Legge tutti i residui del macroblocco nei vettori dei coefficienti (già dequantizzati).
    fn residual(&mut self, addr: usize, intra: bool, i16: bool) -> Result<()> {
        self.luma = [[0; 16]; 16];
        self.luma8 = [[0; 64]; 4];
        self.ldc = [0; 16];
        self.cdc = [[0; 4]; 2];
        self.cac = [[[0; 16]; 4]; 2];
        let cbp = self.cur.mb[addr].cbp;
        let t8 = self.cur.mb[addr].t8;
        let qp = self.qp;
        let (qp6, qpm) = ((qp / 6) as u32, (qp % 6) as usize);
        let list = if intra { 0 } else { 3 };
        let cabac = self.cab.is_some();
        let mut buf = [0i32; 64];
        if i16 {
            buf.fill(0);
            let n = self.block(0, 0, 0, 0, &mut buf, 0, 16)?;
            if n > 0 {
                self.cur.mb[addr].cbf |= 1 << 24;
            }
            for k in 0..16 {
                self.ldc[ZIGZAG4[k] as usize] = buf[k];
            }
        }
        for b8 in 0..4 {
            if cbp >> b8 & 1 == 0 {
                continue;
            }
            if t8 && cabac {
                buf.fill(0);
                let n = self.block(5, 0, 0, 0, &mut buf, 0, 64)?;
                let (bx, by) = ((b8 & 1) * 2, (b8 >> 1) * 2);
                let ls = &self.ls8[if intra { 0 } else { 1 }][qpm];
                for k in 0..64 {
                    if buf[k] != 0 {
                        let p = ZIGZAG8[k] as usize;
                        let v = buf[k] * ls[p];
                        self.luma8[b8][p] = if qp6 >= 6 { v << (qp6 - 6) } else { (v + (1 << (5 - qp6))) >> (6 - qp6) };
                    }
                }
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let m = &mut self.cur.mb[addr];
                    m.nz[(by + dy) * 4 + bx + dx] = n as u8;
                    if n > 0 {
                        m.cbf |= 1 << ((by + dy) * 4 + bx + dx);
                    }
                }
                continue;
            }
            for k4 in 0..4 {
                let (bx, by) = ((b8 & 1) * 2 + (k4 & 1), (b8 >> 1) * 2 + (k4 >> 1));
                buf.fill(0);
                let (cat, start, count) = if i16 { (1, 1, 15) } else { (2, 0, 16) };
                // in CAVLC con 8×8 i coefficienti dei quattro blocchi 4×4 si intrecciano
                let n = self.block(cat, 0, bx, by, &mut buf, 0, count)?;
                let n_total = n;
                self.cur.mb[addr].nz[by * 4 + bx] = n as u8;
                if n > 0 {
                    self.cur.mb[addr].cbf |= 1 << (by * 4 + bx);
                }
                if t8 {
                    let ls = &self.ls8[if intra { 0 } else { 1 }][qpm];
                    for k in 0..16 {
                        if buf[k] != 0 {
                            let p = ZIGZAG8[4 * k + k4] as usize;
                            let v = buf[k] * ls[p];
                            self.luma8[b8][p] = if qp6 >= 6 { v << (qp6 - 6) } else { (v + (1 << (5 - qp6))) >> (6 - qp6) };
                        }
                    }
                } else {
                    let ls = &self.ls4[list][qpm];
                    let bi = by * 4 + bx;
                    for k in 0..count {
                        if buf[k] != 0 {
                            let p = ZIGZAG4[k + start] as usize;
                            let v = buf[k] * ls[p];
                            self.luma[bi][p] = if qp6 >= 4 { v << (qp6 - 4) } else { (v + (1 << (3 - qp6))) >> (4 - qp6) };
                        }
                    }
                }
                let _ = n_total;
            }
        }
        {
            // per il filtro, un blocco 8×8 conta come non nullo se uno dei suoi 4×4 lo è
            let m = &mut self.cur.mb[addr];
            let mut cf = 0u16;
            for b in 0..16 {
                if m.nz[b] > 0 {
                    cf |= 1 << b;
                }
            }
            if t8 {
                for b8 in 0..4 {
                    let sh = (b8 >> 1) * 8 + (b8 & 1) * 2;
                    if (cf >> sh) & 0x33 != 0 {
                        cf |= 0x33 << sh;
                    }
                }
            }
            m.cf = cf;
        }
        // croma
        let cc = cbp >> 4;
        if cc != 0 {
            for p in 0..2 {
                buf.fill(0);
                let n = self.block(3, p + 1, 0, 0, &mut buf, 0, 4)?;
                if n > 0 {
                    self.cur.mb[addr].cbf |= 1 << (25 + p);
                }
                self.cdc[p].copy_from_slice(&buf[..4]);
            }
        }
        if cc == 2 {
            for p in 0..2 {
                let qpc = CHROMA_QP[(qp + self.pps.chroma_qp_offset[p]).clamp(0, 51) as usize] as i32;
                let (c6, cm) = ((qpc / 6) as u32, (qpc % 6) as usize);
                let ls = self.ls4[list + 1 + p][cm];
                for b in 0..4 {
                    let (bx, by) = (b & 1, b >> 1);
                    buf.fill(0);
                    let n = self.block(4, p + 1, bx, by, &mut buf, 0, 15)?;
                    let base = 16 + p * 4;
                    self.cur.mb[addr].nz[base + b] = n as u8;
                    if n > 0 {
                        self.cur.mb[addr].cbf |= 1 << (base + b);
                    }
                    for k in 0..15 {
                        if buf[k] != 0 {
                            let q = ZIGZAG4[k + 1] as usize;
                            let v = buf[k] * ls[q];
                            self.cac[p][b][q] = if c6 >= 4 { v << (c6 - 4) } else { (v + (1 << (3 - c6))) >> (4 - c6) };
                        }
                    }
                }
            }
        }
        Ok(())
    }

    // ---------------------------------------------------------------- ricostruzione

    fn add4(plane: &mut [u8], stride: usize, x: usize, y: usize, c: &mut [i32; 16]) {
        dsp::idct4(c);
        for j in 0..4 {
            for i in 0..4 {
                let o = (y + j) * stride + x + i;
                plane[o] = clip(plane[o] as i32 + c[j * 4 + i]);
            }
        }
    }

    fn add8(plane: &mut [u8], stride: usize, x: usize, y: usize, c: &mut [i32; 64]) {
        dsp::idct8(c);
        for j in 0..8 {
            for i in 0..8 {
                let o = (y + j) * stride + x + i;
                plane[o] = clip(plane[o] as i32 + c[j * 8 + i]);
            }
        }
    }

    /// Dequantizza e trasforma il DC dei 16 blocchi luma di un Intra16x16 e li inserisce in `luma[..][0]`.
    fn luma_dc(&mut self, intra: bool) {
        let qp = self.qp;
        let ls0 = self.ls4[if intra { 0 } else { 3 }][(qp % 6) as usize][0];
        let c = self.ldc;
        let mut t = [0i32; 16];
        for i in 0..4 {
            let (a, b, cc, d) = (c[i * 4], c[i * 4 + 1], c[i * 4 + 2], c[i * 4 + 3]);
            t[i * 4] = a + b + cc + d;
            t[i * 4 + 1] = a + b - cc - d;
            t[i * 4 + 2] = a - b - cc + d;
            t[i * 4 + 3] = a - b + cc - d;
        }
        let mut f = [0i32; 16];
        for j in 0..4 {
            let (a, b, cc, d) = (t[j], t[4 + j], t[8 + j], t[12 + j]);
            f[j] = a + b + cc + d;
            f[4 + j] = a + b - cc - d;
            f[8 + j] = a - b - cc + d;
            f[12 + j] = a - b + cc - d;
        }
        let q6 = qp / 6;
        for k in 0..16 {
            let v = f[k] * ls0;
            self.luma[k][0] = if q6 >= 6 { v << (q6 - 6) } else { (v + (1 << (5 - q6))) >> (6 - q6) };
        }
    }

    fn chroma_recon(&mut self, addr: usize, intra: bool) {
        let cbp = self.cur.mb[addr].cbp;
        if cbp >> 4 == 0 {
            return;
        }
        let list = if intra { 0 } else { 3 };
        let (pw, cx, cy) = (self.cur.pic.w / 2, self.mbx * 8, self.mby * 8);
        for p in 0..2 {
            let qpc = CHROMA_QP[(self.qp + self.pps.chroma_qp_offset[p]).clamp(0, 51) as usize] as i32;
            let ls0 = self.ls4[list + 1 + p][(qpc % 6) as usize][0];
            let c = self.cdc[p];
            let f = [c[0] + c[1] + c[2] + c[3], c[0] - c[1] + c[2] - c[3], c[0] + c[1] - c[2] - c[3], c[0] - c[1] - c[2] + c[3]];
            for b in 0..4 {
                let dc = ((f[b] * ls0) << (qpc / 6)) >> 5;
                let mut blk = self.cac[p][b];
                blk[0] = dc;
                if blk.iter().all(|&v| v == 0) {
                    continue;
                }
                let plane = if p == 0 { &mut self.cur.pic.u } else { &mut self.cur.pic.v };
                Self::add4(plane, pw, cx + (b & 1) * 4, cy + (b >> 1) * 4, &mut blk);
            }
        }
    }

    fn recon_intra(&mut self, addr: usize, i16mode: u8) -> Result<()> {
        let kind = self.cur.mb[addr].kind;
        let pw = self.cur.pic.w;
        let (px, py) = (self.mbx * 16, self.mby * 16);
        let (l, t, tl, tr) = (self.left(), self.top(), self.topleft(), self.topright());
        let (hl, ht, htl, htr) = (self.iok(l), self.iok(t), self.iok(tl), self.iok(tr));
        match kind {
            3 => {
                self.luma_dc(true);
                let mut top = [128i32; 17];
                let mut left = [128i32; 16];
                if ht {
                    for x in 0..16 {
                        top[x + 1] = self.cur.pic.y[(py - 1) * pw + px + x] as i32;
                    }
                }
                if hl {
                    for y in 0..16 {
                        left[y] = self.cur.pic.y[(py + y) * pw + px - 1] as i32;
                    }
                }
                if htl {
                    top[0] = self.cur.pic.y[(py - 1) * pw + px - 1] as i32;
                } else {
                    top[0] = 128;
                }
                let mut out = [0u8; 256];
                dsp::pred16(i16mode, &top, &left, ht, hl, &mut out);
                for y in 0..16 {
                    self.cur.pic.y[(py + y) * pw + px..(py + y) * pw + px + 16].copy_from_slice(&out[y * 16..y * 16 + 16]);
                }
                for b in 0..16 {
                    let (bx, by) = (b % 4, b / 4);
                    let mut blk = self.luma[b];
                    if blk.iter().all(|&v| v == 0) {
                        continue;
                    }
                    Self::add4(&mut self.cur.pic.y, pw, px + bx * 4, py + by * 4, &mut blk);
                }
            }
            1 => {
                for b in 0..16 {
                    let (bx, by) = blk_xy(b);
                    let mode = self.cur.mb[addr].ipm[by * 4 + bx] as u8;
                    let (x0, y0) = (px + bx * 4, py + by * 4);
                    let have_top = by > 0 || ht;
                    let have_left = bx > 0 || hl;
                    let have_tl = if bx > 0 && by > 0 { true } else if bx > 0 { ht } else if by > 0 { hl } else { htl };
                    let have_tr = if by == 0 { if bx < 3 { ht } else { htr } } else { bx < 3 && zidx(bx + 1, by - 1) < zidx(bx, by) };
                    let mut top = [128i32; 9];
                    let mut left = [128i32; 4];
                    let pl = &self.cur.pic.y;
                    if have_top {
                        for x in 0..4 {
                            top[x + 1] = pl[(y0 - 1) * pw + x0 + x] as i32;
                        }
                        for x in 4..8 {
                            top[x + 1] = if have_tr { pl[(y0 - 1) * pw + x0 + x] as i32 } else { top[4] };
                        }
                    }
                    if have_left {
                        for y in 0..4 {
                            left[y] = pl[(y0 + y) * pw + x0 - 1] as i32;
                        }
                    }
                    if have_tl {
                        top[0] = pl[(y0 - 1) * pw + x0 - 1] as i32;
                    }
                    let mut out = [0u8; 16];
                    dsp::pred_nxn(4, mode, &top, &left, have_top, have_left, &mut out);
                    for y in 0..4 {
                        self.cur.pic.y[(y0 + y) * pw + x0..(y0 + y) * pw + x0 + 4].copy_from_slice(&out[y * 4..y * 4 + 4]);
                    }
                    let mut blk = self.luma[by * 4 + bx];
                    if blk.iter().any(|&v| v != 0) {
                        Self::add4(&mut self.cur.pic.y, pw, x0, y0, &mut blk);
                    }
                }
            }
            _ => {
                for b in 0..4 {
                    let (bx, by) = ((b & 1) * 2, (b >> 1) * 2);
                    let mode = self.cur.mb[addr].ipm[by * 4 + bx] as u8;
                    let (x0, y0) = (px + bx * 4, py + by * 4);
                    let have_top = by > 0 || ht;
                    let have_left = bx > 0 || hl;
                    let have_tl = if bx > 0 && by > 0 { true } else if bx > 0 { ht } else if by > 0 { hl } else { htl };
                    let have_tr = match b {
                        0 => ht,
                        1 => htr,
                        2 => true,
                        _ => false,
                    };
                    let mut top = [128i32; 17];
                    let mut left = [128i32; 8];
                    let pl = &self.cur.pic.y;
                    if have_top {
                        for x in 0..8 {
                            top[x + 1] = pl[(y0 - 1) * pw + x0 + x] as i32;
                        }
                        for x in 8..16 {
                            top[x + 1] = if have_tr { pl[(y0 - 1) * pw + x0 + x] as i32 } else { top[8] };
                        }
                    }
                    if have_left {
                        for y in 0..8 {
                            left[y] = pl[(y0 + y) * pw + x0 - 1] as i32;
                        }
                    }
                    if have_tl {
                        top[0] = pl[(y0 - 1) * pw + x0 - 1] as i32;
                    }
                    dsp::filter8(&mut top, &mut left, have_top, have_left, have_tl);
                    let mut out = [0u8; 64];
                    dsp::pred_nxn(8, mode, &top, &left, have_top, have_left, &mut out);
                    for y in 0..8 {
                        self.cur.pic.y[(y0 + y) * pw + x0..(y0 + y) * pw + x0 + 8].copy_from_slice(&out[y * 8..y * 8 + 8]);
                    }
                    let mut blk = self.luma8[b];
                    if blk.iter().any(|&v| v != 0) {
                        Self::add8(&mut self.cur.pic.y, pw, x0, y0, &mut blk);
                    }
                }
            }
        }
        // croma
        let cmode = self.cur.mb[addr].cmode;
        let cw = pw / 2;
        let (cx, cy) = (self.mbx * 8, self.mby * 8);
        for p in 0..2 {
            let mut top = [128i32; 9];
            let mut left = [128i32; 8];
            let pl = if p == 0 { &self.cur.pic.u } else { &self.cur.pic.v };
            if ht {
                for x in 0..8 {
                    top[x + 1] = pl[(cy - 1) * cw + cx + x] as i32;
                }
            }
            if hl {
                for y in 0..8 {
                    left[y] = pl[(cy + y) * cw + cx - 1] as i32;
                }
            }
            if htl {
                top[0] = pl[(cy - 1) * cw + cx - 1] as i32;
            }
            let mut out = [0u8; 64];
            dsp::pred_chroma(cmode, &top, &left, ht, hl, &mut out);
            let pl = if p == 0 { &mut self.cur.pic.u } else { &mut self.cur.pic.v };
            for y in 0..8 {
                pl[(cy + y) * cw + cx..(cy + y) * cw + cx + 8].copy_from_slice(&out[y * 8..y * 8 + 8]);
            }
        }
        self.chroma_recon(addr, true);
        Ok(())
    }

    fn recon_inter_residual(&mut self, addr: usize) {
        let cbp = self.cur.mb[addr].cbp;
        let t8 = self.cur.mb[addr].t8;
        let pw = self.cur.pic.w;
        let (px, py) = (self.mbx * 16, self.mby * 16);
        for b8 in 0..4 {
            if cbp >> b8 & 1 == 0 {
                continue;
            }
            if t8 {
                let (bx, by) = ((b8 & 1) * 8, (b8 >> 1) * 8);
                let mut blk = self.luma8[b8];
                if blk.iter().any(|&v| v != 0) {
                    Self::add8(&mut self.cur.pic.y, pw, px + bx, py + by, &mut blk);
                }
            } else {
                for k in 0..4 {
                    let (bx, by) = ((b8 & 1) * 2 + (k & 1), (b8 >> 1) * 2 + (k >> 1));
                    let mut blk = self.luma[by * 4 + bx];
                    if blk.iter().any(|&v| v != 0) {
                        Self::add4(&mut self.cur.pic.y, pw, px + bx * 4, py + by * 4, &mut blk);
                    }
                }
            }
        }
        self.chroma_recon(addr, false);
    }

    // ---------------------------------------------------------------- moto

    /// Vicino di moto in coordinate 4×4 assolute: None se non disponibile; (-1, 0) se intra o lista non usata.
    fn nb(&self, l: usize, gx: i32, gy: i32) -> Option<(i32, Mv)> {
        if gx < 0 || gy < 0 || gx >= self.w4 as i32 || gy >= (self.cur.mbh * 4) as i32 {
            return None;
        }
        let ma = (gy as usize >> 2) * self.cur.mbw + (gx as usize >> 2);
        if ma == self.addr {
            if (self.done >> (((gy & 3) * 4 + (gx & 3)) as u16)) & 1 == 0 {
                return None;
            }
        } else if self.cur.mb[ma].slice != self.sid {
            return None;
        }
        let r = self.cur.pic.refi[l][(gy as usize >> 1) * self.w8 + (gx as usize >> 1)] as i32;
        if r < 0 {
            return Some((-1, [0, 0]));
        }
        let m = self.cur.pic.mv[l][gy as usize * self.w4 + gx as usize];
        Some((r, [m[0] as i32, m[1] as i32]))
    }

    /// Predizione del vettore: partizione con angolo (gx, gy) e larghezza `w4`; `shape` 0 normale,
    /// 1 = 16×8 alto, 2 = 16×8 basso, 3 = 8×16 sinistra, 4 = 8×16 destra.
    fn pred_mv(&self, l: usize, gx: usize, gy: usize, w4: usize, r: i32, shape: u8) -> Mv {
        let (gx, gy) = (gx as i32, gy as i32);
        let a = self.nb(l, gx - 1, gy);
        let b = self.nb(l, gx, gy - 1);
        let mut c = self.nb(l, gx + w4 as i32, gy - 1);
        if c.is_none() {
            c = self.nb(l, gx - 1, gy - 1);
        }
        let get = |n: Option<(i32, Mv)>| n.unwrap_or((-1, [0, 0]));
        match shape {
            1 => {
                if let Some((rb, mb)) = b {
                    if rb == r {
                        return mb;
                    }
                }
            }
            2 => {
                if let Some((ra, ma)) = a {
                    if ra == r {
                        return ma;
                    }
                }
            }
            3 => {
                if let Some((ra, ma)) = a {
                    if ra == r {
                        return ma;
                    }
                }
            }
            4 => {
                if let Some((rc, mc)) = c {
                    if rc == r {
                        return mc;
                    }
                }
            }
            _ => {}
        }
        if b.is_none() && c.is_none() && a.is_some() {
            return a.unwrap().1;
        }
        let (ra, ma) = get(a);
        let (rb, mb) = get(b);
        let (rc, mc) = get(c);
        let n = (ra == r) as u8 + (rb == r) as u8 + (rc == r) as u8;
        if n == 1 {
            return if ra == r { ma } else if rb == r { mb } else { mc };
        }
        let med = |x: i32, y: i32, z: i32| x.max(y).min(x.min(y).max(z));
        [med(ma[0], mb[0], mc[0]), med(ma[1], mb[1], mc[1])]
    }

    fn pskip_mv(&self) -> Mv {
        let (gx, gy) = (self.mbx as i32 * 4, self.mby as i32 * 4);
        let a = self.nb(0, gx - 1, gy);
        let b = self.nb(0, gx, gy - 1);
        match (a, b) {
            (Some(a), Some(b)) => {
                if (a.0 == 0 && a.1 == [0, 0]) || (b.0 == 0 && b.1 == [0, 0]) {
                    return [0, 0];
                }
            }
            _ => return [0, 0],
        }
        self.pred_mv(0, self.mbx * 4, self.mby * 4, 4, 0, 0)
    }

    /// Scrive riferimento e vettore sui blocchi della partizione (coordinate 4×4 locali al macroblocco).
    fn set_part(&mut self, l: usize, x4: usize, y4: usize, w4: usize, h4: usize, r: i32, mv: Mv) {
        let (gx, gy) = (self.mbx * 4 + x4, self.mby * 4 + y4);
        let mvv = [mv[0].clamp(-32768, 32767) as i16, mv[1].clamp(-32768, 32767) as i16];
        for j in 0..h4 {
            for i in 0..w4 {
                self.cur.pic.mv[l][(gy + j) * self.w4 + gx + i] = mvv;
                self.done |= 1 << ((y4 + j) * 4 + x4 + i);
            }
        }
        self.set_ref(l, x4, y4, w4, h4, r);
    }

    fn set_ref(&mut self, l: usize, x4: usize, y4: usize, w4: usize, h4: usize, r: i32) {
        let (g8x, g8y) = ((self.mbx * 4 + x4) / 2, (self.mby * 4 + y4) / 2);
        for j in 0..h4.div_ceil(2) {
            for i in 0..w4.div_ceil(2) {
                self.cur.pic.refi[l][(g8y + j) * self.w8 + g8x + i] = r as i8;
            }
        }
    }

    fn set_mvd(&mut self, l: usize, x4: usize, y4: usize, w4: usize, h4: usize, d: [i32; 2]) {
        let v = [d[0].unsigned_abs().min(64) as u8, d[1].unsigned_abs().min(64) as u8];
        let addr = self.addr;
        for j in 0..h4 {
            for i in 0..w4 {
                self.cur.mb[addr].mvd[l][(y4 + j) * 4 + x4 + i] = v;
            }
        }
    }

    fn inter_mb(&mut self, addr: usize, t: u32) -> Result<()> {
        let kind = self.hdr.kind;
        let nref = self.hdr.num_ref_idx;
        // forma e modi per partizione: modi 1=L0 2=L1 3=Bi
        let mut shape = 0u8; // 0 16x16, 1 16x8, 2 8x16, 3 8x8
        let mut modes = [1u8, 1u8];
        let mut sub = [(0u8, 0u8); 4]; // (modo, forma) forma 0 8x8 1 8x4 2 4x8 3 4x4; modo 0 = diretto
        let mut direct16 = false;
        let mut ref0 = false;
        if kind == SliceType::P {
            match t {
                0 => {}
                1 => shape = 1,
                2 => shape = 2,
                3 | 4 => {
                    shape = 3;
                    ref0 = t == 4;
                }
                _ => return Err(Error::Corrupt),
            }
        } else {
            match t {
                0 => direct16 = true,
                1..=3 => modes = [t as u8, t as u8],
                22 => shape = 3,
                4..=21 => {
                    const PAIRS: [(u8, u8); 9] = [(1, 1), (2, 2), (1, 2), (2, 1), (1, 3), (2, 3), (3, 1), (3, 2), (3, 3)];
                    let k = ((t - 4) / 2) as usize;
                    shape = 1 + ((t - 4) & 1) as u8;
                    modes = [PAIRS[k].0, PAIRS[k].1];
                }
                _ => return Err(Error::Corrupt),
            }
        }
        if direct16 {
            self.cur.mb[addr].b_direct16 = true;
            self.cur.mb[addr].direct = 15;
            self.direct_pred(0xF)?;
            self.mc_direct(0xF)?;
            let cbp = self.rd_cbp(false)?;
            return self.inter_tail(addr, cbp, self.sps.direct_8x8_inference, true);
        }
        let mut allow8 = true;
        if shape == 3 {
            for s in sub.iter_mut() {
                let st = self.rd_sub_type()?;
                *s = if kind == SliceType::P {
                    if st > 3 { return Err(Error::Corrupt); }
                    (1, st as u8)
                } else {
                    match st {
                        0 => (0, 0),
                        1..=3 => (st as u8, 0),
                        4 => (1, 1),
                        5 => (1, 2),
                        6 => (2, 1),
                        7 => (2, 2),
                        8 => (3, 1),
                        9 => (3, 2),
                        10 => (1, 3),
                        11 => (2, 3),
                        12 => (3, 3),
                        _ => return Err(Error::Corrupt),
                    }
                };
            }
            let mut dmask = 0u8;
            for (i, s) in sub.iter().enumerate() {
                if s.0 == 0 {
                    dmask |= 1 << i;
                    if !self.sps.direct_8x8_inference {
                        allow8 = false;
                    }
                } else if s.1 != 0 {
                    allow8 = false;
                }
            }
            self.cur.mb[addr].direct = dmask;
            if dmask != 0 {
                self.direct_pred(dmask)?;
            }
        }
        // indici di riferimento
        let parts: Vec<(usize, usize, usize, usize)> = match shape {
            0 => alloc::vec![(0, 0, 4, 4)],
            1 => alloc::vec![(0, 0, 4, 2), (0, 2, 4, 2)],
            2 => alloc::vec![(0, 0, 2, 4), (2, 0, 2, 4)],
            _ => alloc::vec![(0, 0, 2, 2), (2, 0, 2, 2), (0, 2, 2, 2), (2, 2, 2, 2)],
        };
        let mut rf = [[-1i32; 4]; 2];
        for l in 0..2 {
            for (pi, &(x4, y4, w4, h4)) in parts.iter().enumerate() {
                let m = if shape == 3 { sub[pi].0 } else if shape == 0 { modes[0] } else { modes[pi] };
                if m == 0 {
                    continue; // diretto: già scritto
                }
                let uses = m & (1 << l) != 0;
                if !uses {
                    self.set_ref(l, x4, y4, w4, h4, -1);
                    continue;
                }
                let max = nref[l].saturating_sub(1);
                let r = if (kind == SliceType::P && ref0 && shape == 3) || nref[l] <= 1 { 0 } else { self.rd_ref(l, x4 / 2, y4 / 2, max)? };
                if r as usize >= self.refs[l].len() {
                    return Err(Error::Corrupt);
                }
                rf[l][pi] = r;
                self.set_ref(l, x4, y4, w4, h4, r);
            }
        }
        // vettori
        for l in 0..2 {
            self.done = 0;
            if shape == 3 {
                for pi in 0..4 {
                    let (x8, y8) = ((pi & 1) * 2, (pi >> 1) * 2);
                    let (m, sh) = sub[pi];
                    if m == 0 {
                        self.done |= 0x33 << (y8 * 4 + x8);
                        continue;
                    }
                    if m & (1 << l) == 0 {
                        self.done |= 0x33 << (y8 * 4 + x8);
                        continue;
                    }
                    let r = rf[l][pi];
                    let subs: &[(usize, usize, usize, usize)] = match sh {
                        0 => &[(0, 0, 2, 2)],
                        1 => &[(0, 0, 2, 1), (0, 1, 2, 1)],
                        2 => &[(0, 0, 1, 2), (1, 0, 1, 2)],
                        _ => &[(0, 0, 1, 1), (1, 0, 1, 1), (0, 1, 1, 1), (1, 1, 1, 1)],
                    };
                    for &(dx, dy, w4, h4) in subs {
                        let (x4, y4) = (x8 + dx, y8 + dy);
                        let (gx, gy) = (self.mbx * 4 + x4, self.mby * 4 + y4);
                        let pm = self.pred_mv(l, gx, gy, w4, r, 0);
                        let d = [self.rd_mvd(l, 0, gx, gy)?, self.rd_mvd(l, 1, gx, gy)?];
                        self.set_mvd(l, x4, y4, w4, h4, d);
                        self.set_part(l, x4, y4, w4, h4, r, [pm[0] + d[0], pm[1] + d[1]]);
                    }
                }
            } else {
                for (pi, &(x4, y4, w4, h4)) in parts.iter().enumerate() {
                    let m = if shape == 0 { modes[0] } else { modes[pi] };
                    if m & (1 << l) == 0 {
                        // lista non usata: vettore nullo
                        self.set_part(l, x4, y4, w4, h4, -1, [0, 0]);
                        continue;
                    }
                    let r = rf[l][pi];
                    let sh = match shape {
                        1 => 1 + pi as u8,
                        2 => 3 + pi as u8,
                        _ => 0,
                    };
                    let (gx, gy) = (self.mbx * 4 + x4, self.mby * 4 + y4);
                    let pm = self.pred_mv(l, gx, gy, w4, r, sh);
                    let d = [self.rd_mvd(l, 0, gx, gy)?, self.rd_mvd(l, 1, gx, gy)?];
                    self.set_mvd(l, x4, y4, w4, h4, d);
                    self.set_part(l, x4, y4, w4, h4, r, [pm[0] + d[0], pm[1] + d[1]]);
                }
            }
        }
        // moto compensato
        if shape == 3 {
            for pi in 0..4 {
                let (x8, y8) = ((pi & 1) * 2, (pi >> 1) * 2);
                if sub[pi].0 == 0 {
                    continue;
                }
                let regs: &[(usize, usize, usize, usize)] = match sub[pi].1 {
                    0 => &[(0, 0, 2, 2)],
                    1 => &[(0, 0, 2, 1), (0, 1, 2, 1)],
                    2 => &[(0, 0, 1, 2), (1, 0, 1, 2)],
                    _ => &[(0, 0, 1, 1), (1, 0, 1, 1), (0, 1, 1, 1), (1, 1, 1, 1)],
                };
                for &(dx, dy, w4, h4) in regs {
                    self.mc_region(x8 + dx, y8 + dy, w4, h4)?;
                }
            }
            let dm = self.cur.mb[addr].direct;
            if dm != 0 {
                self.mc_direct(dm)?;
            }
        } else {
            for &(x4, y4, w4, h4) in parts.iter() {
                self.mc_region(x4, y4, w4, h4)?;
            }
        }
        let mut cbp = self.rd_cbp(false)?;
        cbp &= 0x3f;
        self.inter_tail(addr, cbp, allow8, false)
    }

    fn inter_tail(&mut self, addr: usize, cbp: u8, allow8: bool, direct16: bool) -> Result<()> {
        let _ = direct16;
        self.cur.mb[addr].cbp = cbp;
        if cbp & 15 != 0 && self.pps.transform8x8 && allow8 {
            let t8 = self.rd_t8();
            self.cur.mb[addr].t8 = t8;
        }
        if cbp != 0 {
            let dq = self.rd_qp_delta()?;
            self.last_dqp = dq != 0;
            if !(-26..=25).contains(&dq) {
                return Err(Error::Corrupt);
            }
            self.qp = (self.qp + dq + 52) % 52;
            self.cur.mb[addr].qp = self.qp as i8;
        } else {
            self.last_dqp = false;
        }
        self.residual(addr, false, false)?;
        if cbp != 0 {
            self.recon_inter_residual(addr);
        }
        self.finish_mb(addr);
        Ok(())
    }

    // ---------------------------------------------------------------- predizione diretta

    /// Calcola riferimenti e vettori per i blocchi 8×8 indicati dalla maschera (diretto spaziale o temporale).
    fn direct_pred(&mut self, mask: u8) -> Result<()> {
        if self.refs[1].is_empty() || self.refs[0].is_empty() {
            return Err(Error::Corrupt);
        }
        let col = self.refs[1][0].clone();
        let inf = self.sps.direct_8x8_inference;
        let (mbx, mby, w4, w8) = (self.mbx, self.mby, self.w4, self.w8);
        // blocco co-locato per un 4×4 (x4, y4 locali)
        let colblk = |x4: usize, y4: usize| -> (usize, usize) {
            if inf { ((x4 >> 1) * 3, (y4 >> 1) * 3) } else { (x4, y4) }
        };
        if self.hdr.direct_spatial {
            // riferimenti dai vicini del macroblocco
            let (gx, gy) = ((mbx * 4) as i32, (mby * 4) as i32);
            let mut r = [-1i32; 2];
            for l in 0..2 {
                let a = self.nb(l, gx - 1, gy);
                let b = self.nb(l, gx, gy - 1);
                let mut c = self.nb(l, gx + 4, gy - 1);
                if c.is_none() {
                    c = self.nb(l, gx - 1, gy - 1);
                }
                let rr = |n: Option<(i32, Mv)>| n.map_or(-1, |x| x.0);
                let minpos = |a: i32, b: i32| if a >= 0 && b >= 0 { a.min(b) } else { a.max(b) };
                r[l] = minpos(rr(a), minpos(rr(b), rr(c)));
            }
            let zero = r[0] < 0 && r[1] < 0;
            if zero {
                r = [0, 0];
            }
            let mut mvp = [[0i32; 2]; 2];
            for l in 0..2 {
                if r[l] >= 0 && !zero {
                    mvp[l] = self.pred_mv(l, mbx * 4, mby * 4, 4, r[l], 0);
                }
            }
            for b8 in 0..4 {
                if mask >> b8 & 1 == 0 {
                    continue;
                }
                let (x8, y8) = ((b8 & 1) * 2, (b8 >> 1) * 2);
                for k in 0..4 {
                    let (x4, y4) = (x8 + (k & 1), y8 + (k >> 1));
                    let (cx, cy) = colblk(x4, y4);
                    let (cgx, cgy) = (mbx * 4 + cx, mby * 4 + cy);
                    // colZeroFlag
                    let mut colzero = false;
                    let c8 = (cgy / 2) * w8 + cgx / 2;
                    if col.id >= 0 && self.refs[1][0].refi[0].len() > c8 {
                        let (rc, mc) = if col.refi[0][c8] >= 0 {
                            (col.refi[0][c8] as i32, col.mv[0][cgy * w4 + cgx])
                        } else {
                            (col.refi[1][c8] as i32, col.mv[1][cgy * w4 + cgx])
                        };
                        colzero = rc == 0 && (-1..=1).contains(&(mc[0] as i32)) && (-1..=1).contains(&(mc[1] as i32));
                    }
                    for l in 0..2 {
                        let mut mv = mvp[l];
                        if r[l] < 0 || zero {
                            mv = [0, 0];
                        } else if r[l] == 0 && colzero {
                            mv = [0, 0];
                        }
                        let rr = if zero { 0 } else { r[l] };
                        self.set_part(l, x4, y4, 1, 1, rr, mv);
                    }
                }
            }
            // il blocco 8×8 non ha lo stato "done" fino al suo turno (vedi sotto)
        } else {
            // temporale
            let poc_cur = self.cur_poc;
            for b8 in 0..4 {
                if mask >> b8 & 1 == 0 {
                    continue;
                }
                let (x8, y8) = ((b8 & 1) * 2, (b8 >> 1) * 2);
                for k in 0..4 {
                    let (x4, y4) = (x8 + (k & 1), y8 + (k >> 1));
                    let (cx, cy) = colblk(x4, y4);
                    let (cgx, cgy) = (mbx * 4 + cx, mby * 4 + cy);
                    let c8 = (cgy / 2) * w8 + cgx / 2;
                    let (rc, mc, idc) = if col.refi[0][c8] >= 0 {
                        (col.refi[0][c8], col.mv[0][cgy * w4 + cgx], col.refid[0][c8])
                    } else if col.refi[1][c8] >= 0 {
                        (col.refi[1][c8], col.mv[1][cgy * w4 + cgx], col.refid[1][c8])
                    } else {
                        (-1, [0, 0], -1)
                    };
                    let (r0, mv0, mv1);
                    if rc < 0 {
                        r0 = 0;
                        mv0 = [0, 0];
                        mv1 = [0, 0];
                    } else {
                        r0 = self.refs[0].iter().position(|p| p.id == idc).unwrap_or(0) as i32;
                        let p0 = &self.refs[0][r0 as usize];
                        let tb = (poc_cur - p0.poc).clamp(-128, 127);
                        let td = (col.poc - p0.poc).clamp(-128, 127);
                        let mc = [mc[0] as i32, mc[1] as i32];
                        if td == 0 || self.is_long(0, r0 as usize) {
                            mv0 = mc;
                            mv1 = [0, 0];
                        } else {
                            let tx = (16384 + (td / 2).abs()) / td;
                            let dsf = ((tb * tx + 32) >> 6).clamp(-1024, 1023);
                            mv0 = [(dsf * mc[0] + 128) >> 8, (dsf * mc[1] + 128) >> 8];
                            mv1 = [mv0[0] - mc[0], mv0[1] - mc[1]];
                        }
                    }
                    self.set_part(0, x4, y4, 1, 1, r0, mv0);
                    self.set_part(1, x4, y4, 1, 1, 0, mv1);
                }
            }
        }
        // `done` non va lasciato a tutti 1: ogni sub-macroblocco lo aggiorna al suo turno
        if self.cur.mb[self.addr].direct != 0 && !self.cur.mb[self.addr].b_direct16 && !self.cur.mb[self.addr].skip {
            self.done = 0;
        }
        Ok(())
    }

    fn is_long(&self, l: usize, i: usize) -> bool {
        self.long[l].get(i).copied().unwrap_or(false)
    }

    /// Moto compensato dei blocchi diretti, accorpando le aree uguali.
    fn mc_direct(&mut self, mask: u8) -> Result<()> {
        let (gx0, gy0) = (self.mbx * 4, self.mby * 4);
        if mask == 0xF {
            // tutto uguale?
            let (r0, r1) = (self.cur.pic.refi[0][(self.mby * 2) * self.w8 + self.mbx * 2], self.cur.pic.refi[1][(self.mby * 2) * self.w8 + self.mbx * 2]);
            let first = (self.cur.pic.mv[0][gy0 * self.w4 + gx0], self.cur.pic.mv[1][gy0 * self.w4 + gx0]);
            let mut same = true;
            for b in 0..16 {
                let (x, y) = (b % 4, b / 4);
                let i = (gy0 + y) * self.w4 + gx0 + x;
                let i8 = (self.mby * 2 + y / 2) * self.w8 + self.mbx * 2 + x / 2;
                if self.cur.pic.mv[0][i] != first.0 || self.cur.pic.mv[1][i] != first.1 || self.cur.pic.refi[0][i8] != r0 || self.cur.pic.refi[1][i8] != r1 {
                    same = false;
                    break;
                }
            }
            if same {
                return self.mc_region(0, 0, 4, 4);
            }
        }
        for b8 in 0..4 {
            if mask >> b8 & 1 == 0 {
                continue;
            }
            let (x8, y8) = ((b8 & 1) * 2, (b8 >> 1) * 2);
            let i0 = (gy0 + y8) * self.w4 + gx0 + x8;
            let mut same = true;
            for (dx, dy) in [(1, 0), (0, 1), (1, 1)] {
                let i = i0 + dy * self.w4 + dx;
                if self.cur.pic.mv[0][i] != self.cur.pic.mv[0][i0] || self.cur.pic.mv[1][i] != self.cur.pic.mv[1][i0] {
                    same = false;
                }
            }
            if same {
                self.mc_region(x8, y8, 2, 2)?;
            } else {
                for k in 0..4 {
                    self.mc_region(x8 + (k & 1), y8 + (k >> 1), 1, 1)?;
                }
            }
        }
        Ok(())
    }

    // ---------------------------------------------------------------- compensazione del moto

    /// Predice la regione (coordinate 4×4 locali) con i riferimenti e i vettori già scritti.
    fn mc_region(&mut self, x4: usize, y4: usize, w4: usize, h4: usize) -> Result<()> {
        let (gx, gy) = (self.mbx * 4 + x4, self.mby * 4 + y4);
        let i8 = (gy / 2) * self.w8 + gx / 2;
        let r = [self.cur.pic.refi[0][i8] as i32, self.cur.pic.refi[1][i8] as i32];
        let mv = [self.cur.pic.mv[0][gy * self.w4 + gx], self.cur.pic.mv[1][gy * self.w4 + gx]];
        let (w, h) = (w4 * 4, h4 * 4);
        let (px, py) = (gx * 4, gy * 4);
        let pw = self.cur.pic.w;
        let mut ly: [[u8; 256]; 2] = [[0; 256]; 2];
        let mut lc: [[[u8; 64]; 2]; 2] = [[[0; 64]; 2]; 2];
        let mut used = [false; 2];
        for l in 0..2 {
            if r[l] < 0 {
                continue;
            }
            let rp = self.refs[l].get(r[l] as usize).ok_or(Error::Corrupt)?.clone();
            used[l] = true;
            let (mx, my) = (mv[l][0] as i32, mv[l][1] as i32);
            let pl = Plane { d: &rp.y, stride: rp.w, w: rp.w as i32, h: rp.h as i32 };
            dsp::mc_luma(&pl, px as i32 + (mx >> 2), py as i32 + (my >> 2), mx & 3, my & 3, w, h, &mut ly[l]);
            let (cw, ch) = (w / 2, h / 2);
            let (cx, cy) = ((px / 2) as i32 + (mx >> 3), (py / 2) as i32 + (my >> 3));
            let pu = Plane { d: &rp.u, stride: rp.w / 2, w: (rp.w / 2) as i32, h: (rp.h / 2) as i32 };
            dsp::mc_chroma(&pu, cx, cy, mx & 7, my & 7, cw, ch, &mut lc[l][0]);
            let pv = Plane { d: &rp.v, stride: rp.w / 2, w: (rp.w / 2) as i32, h: (rp.h / 2) as i32 };
            dsp::mc_chroma(&pv, cx, cy, mx & 7, my & 7, cw, ch, &mut lc[l][1]);
        }
        if !used[0] && !used[1] {
            return Err(Error::Corrupt);
        }
        // pesi
        let wp = self.weight_mode(r[0], r[1]);
        let blend = |a: &[u8], b: &[u8], n: usize, comp: usize, out: &mut [u8]| {
            for i in 0..n {
                out[i] = match &wp {
                    None => {
                        if used[0] && used[1] { ((a[i] as i32 + b[i] as i32 + 1) >> 1) as u8 } else if used[0] { a[i] } else { b[i] }
                    }
                    Some(wt) => {
                        let (lwd, ws) = (wt.0[comp], &wt.1);
                        if used[0] && used[1] {
                            let (w0, o0) = ws[0][comp];
                            let (w1, o1) = ws[1][comp];
                            clip(((a[i] as i32 * w0 + b[i] as i32 * w1 + (1 << lwd)) >> (lwd + 1)) + ((o0 + o1 + 1) >> 1))
                        } else {
                            let (idx, v) = if used[0] { (0, a[i] as i32) } else { (1, b[i] as i32) };
                            let (w, o) = ws[idx][comp];
                            if lwd >= 1 { clip(((v * w + (1 << (lwd - 1))) >> lwd) + o) } else { clip(v * w + o) }
                        }
                    }
                };
            }
        };
        let mut out = [0u8; 256];
        blend(&ly[0], &ly[1], w * h, 0, &mut out);
        for j in 0..h {
            let o = (py + j) * pw + px;
            self.cur.pic.y[o..o + w].copy_from_slice(&out[j * w..j * w + w]);
        }
        let (cw, ch) = (w / 2, h / 2);
        for c in 0..2 {
            let mut o2 = [0u8; 64];
            blend(&lc[0][c], &lc[1][c], cw * ch, 1 + c, &mut o2);
            let pl = if c == 0 { &mut self.cur.pic.u } else { &mut self.cur.pic.v };
            for j in 0..ch {
                let o = (py / 2 + j) * (pw / 2) + px / 2;
                pl[o..o + cw].copy_from_slice(&o2[j * cw..j * cw + cw]);
            }
        }
        Ok(())
    }

    /// Pesi di predizione per la coppia di riferimenti: (log2 denominatore per Y/Cb/Cr, [lista][componente] = (peso, scarto)).
    fn weight_mode(&self, r0: i32, r1: i32) -> Option<([u32; 3], [[(i32, i32); 3]; 2])> {
        let h = self.hdr;
        if h.kind == SliceType::B && self.pps.weighted_bipred == 2 {
            if r0 < 0 || r1 < 0 {
                return None;
            }
            let (p0, p1) = (self.refs[0].get(r0 as usize)?, self.refs[1].get(r1 as usize)?);
            let tb = (self.cur_poc - p0.poc).clamp(-128, 127);
            let td = (p1.poc - p0.poc).clamp(-128, 127);
            let (mut w0, mut w1) = (32, 32);
            if td != 0 && !self.is_long(0, r0 as usize) && !self.is_long(1, r1 as usize) {
                let tx = (16384 + (td / 2).abs()) / td;
                let dsf = ((tb * tx + 32) >> 6).clamp(-1024, 1023);
                let w = dsf >> 2;
                if (-64..=128).contains(&w) {
                    w1 = w;
                    w0 = 64 - w;
                }
            }
            return Some(([5, 5, 5], [[(w0, 0); 3], [(w1, 0); 3]]));
        }
        let w = h.weights.as_ref()?;
        let mut ws = [[(1, 0); 3]; 2];
        for l in 0..2 {
            let r = if l == 0 { r0 } else { r1 };
            for c in 0..3 {
                let lg = if c == 0 { w.luma_log2 } else { w.chroma_log2 };
                ws[l][c] = (1 << lg, 0);
            }
            if r >= 0 {
                if let Some(Some(e)) = w.w[l].get(r as usize) {
                    ws[l] = *e;
                }
            }
        }
        Some(([w.luma_log2, w.chroma_log2, w.chroma_log2], ws))
    }
}
