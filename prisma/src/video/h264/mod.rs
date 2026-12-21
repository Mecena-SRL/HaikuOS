//! H.264 / AVC (ISO/IEC 14496-10): decoder di sistema.
//!
//! Profili Baseline, Main e High a 8 bit 4:2:0, progressivi: CAVLC e CABAC, fette I/P/B,
//! trasformata 8×8 e matrici di scala, predizione pesata (esplicita e implicita), predizione
//! diretta spaziale e temporale, più riferimenti con riordino e MMCO, filtro anti-blocchi.
//! Non coperti (si risponde `Unsupported`): interlacciato (PAFF/MBAFF), FMO/ASO, fette ridondanti
//! e partizionate, SVC/MVC (si decodifica solo lo strato base), 4:2:2/4:4:4 e profondità oltre 8 bit.
mod deblock;
mod dsp;
mod entropy;
mod mb;
pub(crate) mod syntax;
pub(crate) mod tab;

use self::mb::{Cur, Pic, Slice, SliceInfo};
use self::syntax::{unescape, Pps, SliceHeader, SliceType, Sps};
use super::yuv::{Colors, Matrix};
use super::Frame;
use crate::codec::VideoDecoder;
use crate::container::Track;
use crate::{Error, Result};
use alloc::{boxed::Box, rc::Rc, vec::Vec};

struct Ref {
    pic: Rc<Pic>,
    frame_num: u32,
    /// -1 = a breve termine; altrimenti LongTermFrameIdx
    long: i32,
}

struct CurPic {
    c: Cur,
    hdr: SliceHeader,
    sps: Sps,
    pps: Pps,
    poc: i32,
    top_poc: i32,
    bottom_poc: i32,
    frame_num_offset: i32,
}

pub struct H264Decoder {
    sps: Vec<Option<Sps>>,
    pps: Vec<Option<Pps>>,
    vlc: entropy::Vlcs,
    nal_len: usize,
    dpb: Vec<Ref>,
    next_id: i32,
    cur: Option<CurPic>,
    out: Option<Frame>,
    prev_poc_msb: i32,
    prev_poc_lsb: i32,
    prev_fn_offset: i32,
    prev_fn: u32,
    max_long: i32,
    err: Option<Error>,
    /// La configurazione era un avcC: i pacchetti hanno sempre i NAL con prefisso di lunghezza.
    length_prefixed: bool,
}

fn annexb_split(d: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= d.len() {
        if d[i] == 0 && d[i + 1] == 0 && d[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut v = Vec::new();
    for (k, &s) in starts.iter().enumerate() {
        let mut e = if k + 1 < starts.len() { starts[k + 1] - 3 } else { d.len() };
        while e > s && d[e - 1] == 0 {
            e -= 1;
        }
        if e > s {
            v.push(&d[s..e]);
        }
    }
    v
}

impl H264Decoder {
    pub fn new(config: &[u8]) -> Result<H264Decoder> {
        let mut d = H264Decoder {
            sps: alloc::vec![None; 32],
            pps: alloc::vec![None; 256],
            vlc: entropy::Vlcs::new(),
            nal_len: 4,
            dpb: Vec::new(),
            next_id: 0,
            cur: None,
            out: None,
            prev_poc_msb: 0,
            prev_poc_lsb: 0,
            prev_fn_offset: 0,
            prev_fn: 0,
            max_long: -1,
            err: None,
            length_prefixed: false,
        };
        // avcC
        if config.len() >= 7 && config[0] == 1 {
            d.nal_len = (config[4] & 3) as usize + 1;
            d.length_prefixed = true;
            let mut p = 5;
            let n = (config[p] & 31) as usize;
            p += 1;
            let mut nals: Vec<&[u8]> = Vec::new();
            for _ in 0..n {
                let l = u16::from_be_bytes([*config.get(p).ok_or(Error::Eof)?, *config.get(p + 1).ok_or(Error::Eof)?]) as usize;
                nals.push(config.get(p + 2..p + 2 + l).ok_or(Error::Eof)?);
                p += 2 + l;
            }
            let m = *config.get(p).ok_or(Error::Eof)? as usize;
            p += 1;
            for _ in 0..m {
                let l = u16::from_be_bytes([*config.get(p).ok_or(Error::Eof)?, *config.get(p + 1).ok_or(Error::Eof)?]) as usize;
                nals.push(config.get(p + 2..p + 2 + l).ok_or(Error::Eof)?);
                p += 2 + l;
            }
            for n in nals {
                d.param_nal(n);
            }
        } else if !config.is_empty() {
            for n in annexb_split(config) {
                d.param_nal(n);
            }
        }
        Ok(d)
    }

    fn param_nal(&mut self, nal: &[u8]) {
        if nal.is_empty() {
            return;
        }
        let t = nal[0] & 31;
        let rbsp = unescape(&nal[1..]);
        match t {
            7 => {
                if let Ok(s) = Sps::parse(&rbsp) {
                    let id = s.id as usize;
                    self.sps[id] = Some(s);
                }
            }
            8 => {
                let sps = &self.sps;
                if let Ok(p) = Pps::parse(&rbsp, &|id| sps.get(id as usize).cloned().flatten()) {
                    let id = p.id as usize;
                    self.pps[id] = Some(p);
                }
            }
            _ => {}
        }
    }

    fn lookup(&self, id: u32) -> Option<(Sps, Pps)> {
        let p = self.pps.get(id as usize)?.clone()?;
        let s = self.sps.get(p.sps as usize)?.clone()?;
        Some((s, p))
    }

    fn handle_nal(&mut self, nal: &[u8]) -> Result<()> {
        if nal.is_empty() {
            return Ok(());
        }
        let t = nal[0] & 31;
        let ref_idc = (nal[0] >> 5) & 3;
        match t {
            7 | 8 => {
                // un nuovo SPS/PPS chiude l'immagine in corso
                self.finish_picture();
                self.param_nal(nal);
                Ok(())
            }
            1 | 5 => self.slice(nal, t, ref_idc),
            9 | 10 | 11 => {
                self.finish_picture();
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn new_picture(&self, h: &SliceHeader, sps: &Sps) -> bool {
        let Some(c) = &self.cur else { return true };
        let o = &c.hdr;
        o.frame_num != h.frame_num
            || o.pps != h.pps
            || (o.nal_ref_idc == 0) != (h.nal_ref_idc == 0)
            || o.idr != h.idr
            || (h.idr && o.idr_pic_id != h.idr_pic_id)
            || (sps.poc_type == 0 && (o.poc_lsb != h.poc_lsb || o.delta_poc_bottom != h.delta_poc_bottom))
            || (sps.poc_type == 1 && (o.delta_poc != h.delta_poc))
    }

    fn slice(&mut self, nal: &[u8], t: u8, ref_idc: u8) -> Result<()> {
        let rbsp = unescape(&nal[1..]);
        let (h, sps, pps) = {
            let this = &*self;
            SliceHeader::parse(&rbsp, t, ref_idc, &|id| this.lookup(id))?
        };
        if h.redundant_pic_cnt > 0 {
            return Ok(());
        }
        if self.new_picture(&h, &sps) {
            self.finish_picture();
            self.start_picture(&h, &sps, &pps)?;
        }
        let mut cur = self.cur.take().ok_or(Error::Corrupt)?;
        let r = self.decode_slice(&mut cur, &h, &rbsp, &sps, &pps);
        self.cur = Some(cur);
        r
    }

    fn start_picture(&mut self, h: &SliceHeader, sps: &Sps, pps: &Pps) -> Result<()> {
        let (mbw, mbh) = (sps.mbw as usize, sps.mbh as usize);
        if let Some(r) = self.dpb.first() {
            if r.pic.w != mbw * 16 || r.pic.h != mbh * 16 {
                self.dpb.clear();
            }
        }
        if h.idr {
            self.dpb.clear();
        }
        // numero d'ordine
        let max_fn = 1i32 << sps.log2_max_frame_num;
        let fno = if h.idr {
            0
        } else if self.prev_fn > h.frame_num {
            self.prev_fn_offset + max_fn
        } else {
            self.prev_fn_offset
        };
        let (top, bottom);
        match sps.poc_type {
            0 => {
                let (pm, pl) = if h.idr { (0, 0) } else { (self.prev_poc_msb, self.prev_poc_lsb) };
                let max_lsb = 1i32 << sps.log2_max_poc_lsb;
                let lsb = h.poc_lsb as i32;
                let msb = if lsb < pl && pl - lsb >= max_lsb / 2 {
                    pm + max_lsb
                } else if lsb > pl && lsb - pl > max_lsb / 2 {
                    pm - max_lsb
                } else {
                    pm
                };
                top = msb + lsb;
                bottom = top + h.delta_poc_bottom;
            }
            1 => {
                let n = sps.offset_ref_frame.len() as i32;
                let mut abs = if n != 0 { fno + h.frame_num as i32 } else { 0 };
                if h.nal_ref_idc == 0 && abs > 0 {
                    abs -= 1;
                }
                let mut expected = 0;
                if abs > 0 {
                    let cycle = (abs - 1) / n;
                    let inc = ((abs - 1) % n) as usize;
                    let per: i32 = sps.offset_ref_frame.iter().sum();
                    expected = cycle * per + sps.offset_ref_frame[..=inc].iter().sum::<i32>();
                }
                if h.nal_ref_idc == 0 {
                    expected += sps.offset_non_ref;
                }
                top = expected + h.delta_poc[0];
                bottom = top + sps.offset_top_to_bottom + h.delta_poc[1];
            }
            _ => {
                let t = if h.idr { 0 } else if h.nal_ref_idc != 0 { 2 * (fno + h.frame_num as i32) } else { 2 * (fno + h.frame_num as i32) - 1 };
                top = t;
                bottom = t;
            }
        }
        let poc = top.min(bottom);
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(0);
        let c = Cur::new(mbw, mbh, id, poc);
        let _ = pps;
        self.cur = Some(CurPic { c, hdr: h.clone(), sps: sps.clone(), pps: pps.clone(), poc, top_poc: top, bottom_poc: bottom, frame_num_offset: fno });
        Ok(())
    }

    fn decode_slice(&mut self, cur: &mut CurPic, h: &SliceHeader, rbsp: &[u8], sps: &Sps, pps: &Pps) -> Result<()> {
        let max_fn = 1i32 << sps.log2_max_frame_num;
        let cur_fn = h.frame_num as i32;
        let wrap = |r: &Ref| -> i32 { if r.frame_num as i32 > cur_fn { r.frame_num as i32 - max_fn } else { r.frame_num as i32 } };
        let mut lists: [Vec<usize>; 2] = [Vec::new(), Vec::new()];
        if h.kind != SliceType::I {
            let mut shorts: Vec<usize> = (0..self.dpb.len()).filter(|&i| self.dpb[i].long < 0).collect();
            let mut longs: Vec<usize> = (0..self.dpb.len()).filter(|&i| self.dpb[i].long >= 0).collect();
            longs.sort_by_key(|&i| self.dpb[i].long);
            let poc = |i: usize| self.dpb[i].pic.poc;
            if h.kind == SliceType::P {
                shorts.sort_by_key(|&i| core::cmp::Reverse(wrap(&self.dpb[i])));
                lists[0] = shorts.iter().chain(longs.iter()).copied().collect();
            } else {
                let mut before: Vec<usize> = shorts.iter().copied().filter(|&i| poc(i) <= cur.poc).collect();
                let mut after: Vec<usize> = shorts.iter().copied().filter(|&i| poc(i) > cur.poc).collect();
                before.sort_by_key(|&i| core::cmp::Reverse(poc(i)));
                after.sort_by_key(|&i| poc(i));
                lists[0] = before.iter().chain(after.iter()).chain(longs.iter()).copied().collect();
                lists[1] = after.iter().chain(before.iter()).chain(longs.iter()).copied().collect();
                if lists[1].len() > 1 && lists[0] == lists[1] {
                    lists[1].swap(0, 1);
                }
            }
            for l in 0..if h.kind == SliceType::B { 2 } else { 1 } {
                let n = h.num_ref_idx[l];
                lists[l].resize(n, usize::MAX);
                let mut idx = 0;
                let mut pred = cur_fn;
                for &(idc, v) in &h.reorder[l] {
                    let target = if idc < 2 {
                        let d = v as i32 + 1;
                        let mut nw = if idc == 0 { pred - d } else { pred + d };
                        if idc == 0 && nw < 0 {
                            nw += max_fn;
                        }
                        if idc == 1 && nw >= max_fn {
                            nw -= max_fn;
                        }
                        pred = nw;
                        let pn = if nw > cur_fn { nw - max_fn } else { nw };
                        (0..self.dpb.len()).find(|&i| self.dpb[i].long < 0 && wrap(&self.dpb[i]) == pn)
                    } else {
                        (0..self.dpb.len()).find(|&i| self.dpb[i].long == v as i32)
                    };
                    let Some(t) = target else { continue };
                    if idx >= n {
                        break;
                    }
                    lists[l].insert(idx, t);
                    idx += 1;
                    let mut k = idx;
                    for j in idx..lists[l].len() {
                        if lists[l][j] != t {
                            lists[l][k] = lists[l][j];
                            k += 1;
                        }
                    }
                    lists[l].truncate(k);
                    lists[l].truncate(n);
                    lists[l].resize(n, usize::MAX);
                }
            }
        }
        let mut refs: [Vec<Rc<Pic>>; 2] = [Vec::new(), Vec::new()];
        let mut long: [Vec<bool>; 2] = [Vec::new(), Vec::new()];
        for l in 0..2 {
            let first = lists[l].iter().copied().find(|&i| i != usize::MAX);
            for &i in &lists[l] {
                let i = if i == usize::MAX { first.ok_or(Error::Corrupt)? } else { i };
                refs[l].push(self.dpb[i].pic.clone());
                long[l].push(self.dpb[i].long >= 0);
            }
        }
        if h.kind != SliceType::I && refs[0].is_empty() {
            return Err(Error::Corrupt);
        }
        if h.kind == SliceType::B && refs[1].is_empty() {
            return Err(Error::Corrupt);
        }
        let sid = cur.c.slices.len() as i32;
        cur.c.slices.push(SliceInfo { idc: h.deblock_idc, alpha: h.alpha_off, beta: h.beta_off, cqo: pps.chroma_qp_offset });
        let mut s = Slice::new(&mut cur.c, refs, h, sps, pps, &self.vlc, rbsp, sid, cur.poc);
        s.long = long;
        s.run()
    }

    fn finish_picture(&mut self) {
        let Some(mut cp) = self.cur.take() else { return };
        let (sps, h) = (cp.sps.clone(), cp.hdr.clone());
        let total = cp.c.mbw * cp.c.mbh;
        if cp.c.decoded == 0 {
            return;
        }
        // macroblocchi mancanti: si copia l'immagine di riferimento più recente
        if cp.c.decoded < total {
            if let Some(r) = self.dpb.last() {
                let (pw, mbw) = (cp.c.pic.w, cp.c.mbw);
                for a in 0..total {
                    if cp.c.mb[a].slice >= 0 {
                        continue;
                    }
                    let (px, py) = ((a % mbw) * 16, (a / mbw) * 16);
                    for y in 0..16 {
                        let o = (py + y) * pw + px;
                        cp.c.pic.y[o..o + 16].copy_from_slice(&r.pic.y[o..o + 16]);
                    }
                    for y in 0..8 {
                        let o = (py / 2 + y) * (pw / 2) + px / 2;
                        cp.c.pic.u[o..o + 8].copy_from_slice(&r.pic.u[o..o + 8]);
                        cp.c.pic.v[o..o + 8].copy_from_slice(&r.pic.v[o..o + 8]);
                    }
                }
            }
        }
        deblock::deblock(&mut cp.c);
        // immagine in uscita
        let (w, hh) = sps.size();
        let (cl, ct) = (sps.crop[0] as usize * 2, sps.crop[2] as usize * 2);
        let (w, hh) = (w as usize, hh as usize);
        let pic = &cp.c.pic;
        let mut y = Vec::with_capacity(w * hh);
        for r in 0..hh {
            let o = (ct + r) * pic.w + cl;
            y.extend_from_slice(&pic.y[o..o + w]);
        }
        let (cw, ch) = (w.div_ceil(2), hh.div_ceil(2));
        let mut u = Vec::with_capacity(cw * ch);
        let mut v = Vec::with_capacity(cw * ch);
        for r in 0..ch {
            let o = (ct / 2 + r) * (pic.w / 2) + cl / 2;
            u.extend_from_slice(&pic.u[o..o + cw]);
            v.extend_from_slice(&pic.v[o..o + cw]);
        }
        let matrix = if w >= 1280 || hh >= 720 { Matrix::Bt709 } else { Matrix::Bt601 };
        self.out = Some(Frame { w: w as u32, h: hh as u32, y, u, v, colors: Colors { matrix, full: false }, key: h.idr, shown: true });
        // marcatura dei riferimenti
        let max_fn = 1i32 << sps.log2_max_frame_num;
        let mut frame_num = h.frame_num;
        let mut mmco5 = false;
        let mut poc = cp.poc;
        if h.nal_ref_idc != 0 {
            let mut long_idx = -1;
            if h.idr {
                self.dpb.clear();
                if h.long_term_ref {
                    long_idx = 0;
                    self.max_long = 0;
                } else {
                    self.max_long = -1;
                }
            } else if h.adaptive_marking {
                let cur_fn = h.frame_num as i32;
                let wrap = |r: &Ref| -> i32 { if r.frame_num as i32 > cur_fn { r.frame_num as i32 - max_fn } else { r.frame_num as i32 } };
                for m in &h.mmco {
                    match m.op {
                        1 => {
                            let pn = cur_fn - (m.a as i32 + 1);
                            if let Some(i) = (0..self.dpb.len()).find(|&i| self.dpb[i].long < 0 && wrap(&self.dpb[i]) == pn) {
                                self.dpb.remove(i);
                            }
                        }
                        2 => {
                            if let Some(i) = (0..self.dpb.len()).find(|&i| self.dpb[i].long == m.a as i32) {
                                self.dpb.remove(i);
                            }
                        }
                        3 => {
                            let pn = cur_fn - (m.a as i32 + 1);
                            self.dpb.retain(|r| r.long != m.b as i32);
                            if let Some(i) = (0..self.dpb.len()).find(|&i| self.dpb[i].long < 0 && wrap(&self.dpb[i]) == pn) {
                                self.dpb[i].long = m.b as i32;
                            }
                        }
                        4 => {
                            self.max_long = m.a as i32 - 1;
                            let ml = self.max_long;
                            self.dpb.retain(|r| r.long < 0 || r.long <= ml);
                        }
                        5 => {
                            self.dpb.clear();
                            self.max_long = -1;
                            mmco5 = true;
                        }
                        6 => {
                            self.dpb.retain(|r| r.long != m.a as i32);
                            long_idx = m.a as i32;
                        }
                        _ => {}
                    }
                }
            } else {
                let cur_fn = h.frame_num as i32;
                let max = (sps.max_num_ref_frames as usize).max(1);
                while self.dpb.len() >= max {
                    let wrap = |r: &Ref| -> i32 { if r.frame_num as i32 > cur_fn { r.frame_num as i32 - max_fn } else { r.frame_num as i32 } };
                    let Some(i) = (0..self.dpb.len()).filter(|&i| self.dpb[i].long < 0).min_by_key(|&i| wrap(&self.dpb[i])) else {
                        self.dpb.remove(0);
                        continue;
                    };
                    self.dpb.remove(i);
                }
            }
            if mmco5 {
                frame_num = 0;
                let m = cp.top_poc.min(cp.bottom_poc);
                cp.top_poc -= m;
                cp.bottom_poc -= m;
                poc = cp.top_poc.min(cp.bottom_poc);
            }
            let mut pic = cp.c.pic;
            pic.poc = poc;
            // sicurezza: mai più riferimenti di quanti ne ammette l'SPS
            let max = (sps.max_num_ref_frames as usize).max(1);
            while self.dpb.len() >= max.max(1) + 1 {
                self.dpb.remove(0);
            }
            self.dpb.push(Ref { pic: Rc::new(pic), frame_num, long: long_idx });
            // stato per il calcolo dei POC
            if mmco5 {
                self.prev_poc_msb = 0;
                self.prev_poc_lsb = cp.top_poc;
            } else {
                self.prev_poc_msb = cp.top_poc - (h.poc_lsb as i32);
                self.prev_poc_lsb = h.poc_lsb as i32;
            }
        }
        self.prev_fn = if mmco5 { 0 } else { h.frame_num };
        self.prev_fn_offset = if mmco5 { 0 } else { cp.frame_num_offset };
    }
}

impl VideoDecoder for H264Decoder {
    fn decode(&mut self, p: &[u8]) -> Result<Option<Frame>> {
        self.out = None;
        self.err = None;
        let annexb = !self.length_prefixed && p.len() >= 5 && (p[..3] == [0, 0, 1] || p[..4] == [0, 0, 0, 1]) && {
            // 00 00 01 xx può essere anche la lunghezza di un NAL (256..511 byte)
            let l = u32::from_be_bytes([p[0], p[1], p[2], p[3]]) as usize;
            !(l > 1 && l <= p.len() - 4 && p[4] & 0x80 == 0 && matches!(p[4] & 31, 1..=12))
        };
        let mut first: Option<Error> = None;
        if annexb {
            for n in annexb_split(p) {
                if let Err(e) = self.handle_nal(n) {
                    first.get_or_insert(e);
                }
            }
        } else {
            let mut i = 0;
            while i + self.nal_len <= p.len() {
                let mut l = 0usize;
                for k in 0..self.nal_len {
                    l = l << 8 | p[i + k] as usize;
                }
                i += self.nal_len;
                if l == 0 || i + l > p.len() {
                    break;
                }
                if let Err(e) = self.handle_nal(&p[i..i + l]) {
                    first.get_or_insert(e);
                }
                i += l;
            }
        }
        self.finish_picture();
        match (self.out.take(), first) {
            (Some(f), _) => Ok(Some(f)),
            (None, Some(e)) => Err(e),
            (None, None) => Ok(None),
        }
    }

    fn reset(&mut self) {
        self.dpb.clear();
        self.cur = None;
        self.out = None;
        self.prev_poc_msb = 0;
        self.prev_poc_lsb = 0;
        self.prev_fn = 0;
        self.prev_fn_offset = 0;
    }
}

/// Costruttore per il registro dei codec.
pub fn make(t: &Track) -> Result<Box<dyn VideoDecoder>> {
    Ok(Box::new(H264Decoder::new(&t.codec_private)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container;
    extern crate std;

    fn fnv(b: &[u8]) -> u64 {
        b.iter().fold(0xcbf29ce484222325u64, |h, &x| (h ^ x as u64).wrapping_mul(0x100000001b3))
    }

    fn decode_file(b: &[u8]) -> Vec<Frame> {
        let d = container::demux(b).unwrap();
        let t = d.tracks.iter().find(|t| t.video).unwrap();
        let mut dec = H264Decoder::new(&t.codec_private).unwrap();
        let mut v: Vec<(i64, Frame)> = Vec::new();
        for p in d.packets.iter().filter(|p| p.track == t.id) {
            match dec.decode(&p.data) {
                Ok(Some(f)) => v.push((p.pts, f)),
                r => std::eprintln!("pacchetto pts {} -> {:?} ({} byte)", p.pts, r.map(|x| x.is_some()), p.data.len()),
            }
        }
        v.sort_by_key(|x| x.0);
        v.into_iter().map(|x| x.1).collect()
    }

    fn check(name: &str, mp4: &[u8], hashes: &str) {
        let fr = decode_file(mp4);
        let want: Vec<u64> = hashes.lines().map(|l| u64::from_str_radix(l, 16).unwrap()).collect();
        assert_eq!(fr.len(), want.len(), "{name}: numero di fotogrammi");
        let dir = std::env::var("H264_REF").ok();
        let raw = dir.and_then(|d| std::fs::read(alloc::format!("{d}/{name}.yuv")).ok());
        for (i, f) in fr.iter().enumerate() {
            let mut all = f.y.clone();
            all.extend_from_slice(&f.u);
            all.extend_from_slice(&f.v);
            if fnv(&all) != want[i] {
                if let Some(r) = &raw {
                    let fs = all.len();
                    let rf = &r[i * fs..(i + 1) * fs];
                    let bad = all.iter().zip(rf).position(|(a, b)| a != b).unwrap();
                    let n = all.iter().zip(rf).filter(|(a, b)| a != b).count();
                    let (w, h) = (f.w as usize, f.h as usize);
                    let (plane, x, y) = if bad < w * h { ("Y", bad % w, bad / w) } else { ("C", (bad - w * h) % (w / 2), ((bad - w * h) % (w * h / 4)) / (w / 2)) };
                    panic!("{name}: fotogramma {i} (di {}) diverso: {n} byte, il primo in {plane} ({x},{y}) mb ({},{}) ours={} ref={}", fr.len(), x / 16, y / 16, all[bad], rf[bad]);
                }
                panic!("{name}: fotogramma {i} diverso");
            }
        }
    }

    #[test]
    fn movie_shows_frames_in_display_order_with_random_access() {
        use crate::video::Movie;
        let b = include_bytes!("../../../tests/data/h264_mainp.mp4");
        let want: Vec<_> = decode_file(b).iter().map(|f| f.to_image()).collect();
        let mut m = Movie::open(b).unwrap();
        assert_eq!(m.frames(), want.len());
        assert_eq!((m.w, m.h), (128, 96));
        // in avanti, poi a salti avanti e indietro
        let order: Vec<usize> = (0..want.len()).chain([9, 2, 11, 0, 5, 4, 3, 10, 1]).collect();
        for i in order {
            let ms = m.frame_ms(i);
            let img = m.frame(ms).unwrap();
            assert!(img == &want[i], "fotogramma {i} diverso");
        }
    }

    /// Prova di sviluppo: H264_FILE=clip.mp4 H264_YUV=riferimento.yuv
    #[test]
    fn dev_file() {
        let (Ok(f), Ok(y)) = (std::env::var("H264_FILE"), std::env::var("H264_YUV")) else { return };
        let b = std::fs::read(f).unwrap();
        let raw = std::fs::read(y).unwrap();
        let fr = decode_file(&b);
        for (i, f) in fr.iter().enumerate() {
            let mut all = f.y.clone();
            all.extend_from_slice(&f.u);
            all.extend_from_slice(&f.v);
            let rf = &raw[i * all.len()..(i + 1) * all.len()];
            let n = all.iter().zip(rf).filter(|(a, b)| a != b).count();
            let first = all.iter().zip(rf).position(|(a, b)| a != b);
            std::eprintln!("frame {i}: {n} byte diversi, primo {:?} (mb {:?})", first, first.map(|p| (p % f.w as usize / 16, p / f.w as usize / 16)));
        }
    }

    macro_rules! case {
        ($n:ident) => {
            #[test]
            fn $n() {
                check(stringify!($n), include_bytes!(concat!("../../../tests/data/h264_", stringify!($n), ".mp4")), include_str!(concat!("../../../tests/data/h264_", stringify!($n), ".hash")));
            }
        };
    }
    case!(intra);
    case!(base);
    case!(basemr);
    case!(cavlcb);
    case!(cavlc8);
    case!(main);
    case!(mainp);
    case!(high);
    case!(highw);
    case!(fade);
    case!(slices);
    case!(allpart);
    case!(nodbk);
    case!(qpvar);

    /// Flussi rovinati: nessun panico e nessun ciclo infinito, qualunque cosa arrivi.
    #[test]
    fn corrupted_streams_do_not_panic() {
        let rounds: u32 = std::env::var("H264_FUZZ").ok().and_then(|v| v.parse().ok()).unwrap_or(12);
        let files: [&[u8]; 4] = [include_bytes!("../../../tests/data/h264_allpart.mp4"), include_bytes!("../../../tests/data/h264_cavlcb.mp4"), include_bytes!("../../../tests/data/h264_slices.mp4"), include_bytes!("../../../tests/data/h264_fade.mp4")];
        let mut seed = std::env::var("H264_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(0x1234_5678_9abc_def0u64);
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for f in files {
            let d = container::demux(f).unwrap();
            let t = d.tracks.iter().find(|t| t.video).unwrap();
            for round in 0..rounds {
                let mut cfg = t.codec_private.clone();
                if round % 4 == 3 {
                    let i = 7 + (rnd() as usize) % (cfg.len() - 7);
                    cfg[i] = rnd() as u8;
                }
                let Ok(mut dec) = H264Decoder::new(&cfg) else { continue };
                for p in d.packets.iter().filter(|p| p.track == t.id) {
                    let mut data = p.data.clone();
                    if round > 0 {
                        for _ in 0..1 + rnd() % 6 {
                            let i = (rnd() as usize) % data.len();
                            match rnd() % 4 {
                                0 => data[i] ^= 1 << (rnd() % 8),
                                1 => data[i] = rnd() as u8,
                                2 => data.truncate(i.max(1)),
                                _ => data[i % 12] = rnd() as u8,
                            }
                        }
                    }
                    let _ = dec.decode(&data);
                }
            }
        }
    }
}
