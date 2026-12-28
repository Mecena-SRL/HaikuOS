//! H.265 / HEVC (ISO/IEC 23008-2): decoder di sistema.
//!
//! Profili Main e Main Still Picture a 8 bit 4:2:0: fette I/P/B, CTB da 16 a 64, partizioni AMP,
//! trasformate 4–32 con DST, salto della trasformata, matrici di scala, quantizzazione con delta-QP,
//! PCM, predizione intra a 35 modi, predizione del movimento (merge, AMVP, TMVP, pesi espliciti),
//! tile, onde parallele (WPP), fette e segmenti dipendenti, deblocking e SAO.
//! Non coperti (si risponde `Unsupported`): profondità oltre 8 bit, 4:2:2/4:4:4/4:0:0, estensioni RExt/SCC/MV-HEVC.
mod cabac;
mod dsp;
mod filter;
mod frame;
mod pic;
mod recon;
mod slice;
mod syntax;
mod tab;

use self::dsp::Scratch;
use self::frame::{Geo, RefEntry, Row, Segment, SliceInfo};
use self::pic::Pic;
use self::recon::{Band, View};
use self::slice::{Ctu, Reader, Scans};
use self::syntax::{Pps, SliceHeader, SliceType, Sps};
use super::yuv::{Colors, Matrix};
use super::{toll, WORK};
use crate::codec::VideoDecoder;
use crate::container::{nal::split, Track};
use crate::mem::Free;
use crate::video::h264::recon::Wave;
use crate::video::h264::syntax::unescape;
use crate::{Error, Result};
use alloc::{boxed::Box, sync::Arc, vec::Vec};
use hvideo::Hand;

/// Immagine in arrivo: i segmenti di fetta si leggono tutti insieme alla fine (`build`).
struct Cur {
    pic: Pic,
    geo: Geo,
    slices: Vec<SliceInfo>,
    segments: Vec<Segment>,
    output: bool,
    key: bool,
    /// (immagine, POC): prima, dopo, lungo termine
    before: Vec<(Arc<Pic>, i32)>,
    after: Vec<(Arc<Pic>, i32)>,
    lt: Vec<(Arc<Pic>, i32)>,
}

pub struct H265Decoder {
    sps: Vec<Option<Sps>>,
    pps: Vec<Option<Pps>>,
    nal_len: usize,
    length_prefixed: bool,
    dpb: Vec<Arc<Pic>>,
    /// Immagini da riusare quando nessuno le tiene più.
    pool: Vec<Arc<Pic>>,
    /// Righe già usate, senza il moto.
    spare: Vec<Row>,
    scratch: Vec<Scratch>,
    lines: Wave,
    edges: Wave,
    tops: Wave,
    cur: Option<Cur>,
    out: Option<super::Frame>,
    prev_lsb: i32,
    prev_msb: i32,
    after_eos: bool,
    skip_rasl: bool,
    scans: Scans,
    prev_hdr: Option<SliceHeader>,
    err: Option<Error>,
    /// L'ultimo SPS è di un tipo che non sappiamo leggere.
    alien: bool,
    free: Free,
    /// Pixel che questo pacchetto può ancora far decodificare.
    left: usize,
}

impl H265Decoder {
    pub fn new(config: &[u8]) -> Result<H265Decoder> {
        let mut d = H265Decoder {
            sps: alloc::vec![None; 16],
            pps: alloc::vec![None; 64],
            nal_len: 4,
            length_prefixed: false,
            dpb: Vec::new(),
            pool: Vec::new(),
            spare: Vec::new(),
            scratch: Vec::new(),
            lines: Wave::new(),
            edges: Wave::new(),
            tops: Wave::new(),
            cur: None,
            out: None,
            prev_lsb: 0,
            prev_msb: 0,
            after_eos: true,
            skip_rasl: true,
            scans: Scans::new(),
            prev_hdr: None,
            err: None,
            alien: false,
            free: Free::default(),
            left: 0,
        };
        if config.len() >= 23 && config[0] == 1 {
            d.nal_len = (config[21] & 3) as usize + 1;
            d.length_prefixed = true;
            let n = config[22] as usize;
            let mut p = 23;
            for _ in 0..n {
                let cnt = u16::from_be_bytes([*config.get(p + 1).ok_or(Error::Eof)?, *config.get(p + 2).ok_or(Error::Eof)?]) as usize;
                p += 3;
                for _ in 0..cnt {
                    let l = u16::from_be_bytes([*config.get(p).ok_or(Error::Eof)?, *config.get(p + 1).ok_or(Error::Eof)?]) as usize;
                    let nal = config.get(p + 2..p + 2 + l).ok_or(Error::Eof)?;
                    d.param_nal(nal);
                    p += 2 + l;
                }
            }
        } else if !config.is_empty() {
            for n in split(config) {
                d.param_nal(n);
            }
        }
        Ok(d)
    }

    fn param_nal(&mut self, nal: &[u8]) {
        if nal.len() < 3 {
            return;
        }
        let t = (nal[0] >> 1) & 0x3f;
        let rbsp = unescape(&nal[2..]);
        match t {
            33 => {
                let s = Sps::parse(&rbsp);
                self.alien = matches!(s, Err(Error::Unsupported));
                if let Ok(s) = s {
                    let id = s.id as usize;
                    self.sps[id] = Some(s);
                }
            }
            34 => {
                if let Ok(p) = Pps::parse(&rbsp) {
                    let id = p.id as usize;
                    self.pps[id] = Some(p);
                }
            }
            _ => {}
        }
    }

    fn handle_nal(&mut self, nal: &[u8]) -> Result<()> {
        if nal.len() < 3 || nal[0] & 0x80 != 0 {
            return Ok(());
        }
        let t = (nal[0] >> 1) & 0x3f;
        let layer = ((nal[0] & 1) << 5) | (nal[1] >> 3);
        if layer != 0 {
            return Ok(());
        }
        let tid = (nal[1] & 7) as i32 - 1;
        match t {
            33 | 34 => {
                // I parametri cominciano sempre un'immagine nuova.
                self.finish_picture();
                self.param_nal(nal);
                Ok(())
            }
            36 | 37 => {
                self.finish_picture();
                self.after_eos = true;
                Ok(())
            }
            0..=9 | 16..=21 => self.slice_nal(nal, t, tid),
            _ => Ok(()),
        }
    }

    fn slice_nal(&mut self, nal: &[u8], t: u8, tid: i32) -> Result<()> {
        // i suoi byte, l'intestazione e i riferimenti
        self.free.need(nal.len() + (16 << 10))?;
        let rbsp = unescape(&nal[2..]);
        // nuova immagine?
        if rbsp.first().map_or(false, |b| b & 0x80 != 0) {
            self.finish_picture();
        } else if self.cur.is_none() {
            return Ok(());
        }
        let hdr = SliceHeader::parse(&rbsp, t, &self.sps, &self.pps, self.prev_hdr.as_ref())?;
        if hdr.first {
            let pps = self.pps[hdr.pps as usize].clone().ok_or(Error::Corrupt)?;
            let sps = self.sps[pps.sps as usize].clone().ok_or(Error::Corrupt)?;
            if !self.start_picture(&hdr, &sps, &pps, t, tid)? {
                return Ok(());
            }
        }
        let Some(cur) = self.cur.as_mut() else { return Ok(()) };
        if hdr.pps != cur.geo.pps.id {
            return Err(Error::Corrupt);
        }
        if !hdr.dependent {
            let refs = Self::refs(cur, &hdr)?;
            let no_backward = refs.iter().flatten().all(|r| r.poc <= cur.pic.poc);
            self.free.push(&mut cur.slices, SliceInfo { hdr: hdr.clone(), refs, no_backward })?;
        } else if cur.slices.is_empty() {
            return Ok(());
        }
        self.prev_hdr = Some(hdr.clone());
        self.free.push(&mut cur.segments, Segment { hdr, data: rbsp, slice: cur.slices.len() - 1 })
    }

    /// Le liste di riferimento di una fetta.
    fn refs(cur: &Cur, hdr: &SliceHeader) -> Result<[Vec<RefEntry>; 2]> {
        let mut refs = [Vec::new(), Vec::new()];
        if hdr.kind == SliceType::I {
            return Ok(refs);
        }
        for l in 0..(if hdr.kind == SliceType::B { 2 } else { 1 }) {
            let (a, b) = if l == 0 { (&cur.before, &cur.after) } else { (&cur.after, &cur.before) };
            let all: Vec<_> = a.iter().chain(b).map(|e| (e, false)).chain(cur.lt.iter().map(|e| (e, true))).collect();
            if all.is_empty() {
                return Err(Error::Corrupt);
            }
            // La lista di partenza ripete quelle immagini fino ad averne abbastanza.
            let len = hdr.num_ref[l].max(hdr.num_pic_total_curr()).div_ceil(all.len()) * all.len();
            for i in 0..hdr.num_ref[l] {
                let k = hdr.list_mod[l].as_ref().map_or(i, |m| m[i] as usize);
                if k >= len {
                    return Err(Error::Corrupt);
                }
                let ((pic, poc), long) = all[k % all.len()];
                refs[l].push(RefEntry { pic: pic.clone(), poc: *poc, long });
            }
        }
        Ok(refs)
    }

    /// Prepara l'immagine; `false` se va scartata (RASL).
    fn start_picture(&mut self, h: &SliceHeader, sps: &Sps, pps: &Pps, t: u8, tid: i32) -> Result<bool> {
        let irap = (16..=23).contains(&t);
        let idr = t == 19 || t == 20;
        let no_rasl = irap && (idr || t <= 18 || self.after_eos);
        if irap {
            self.skip_rasl = no_rasl;
        }
        if (t == 8 || t == 9) && self.skip_rasl {
            return Ok(false);
        }
        let max_lsb = 1i32 << sps.log2_max_poc_lsb;
        let lsb = h.poc_lsb as i32;
        let msb = if irap && no_rasl {
            0
        } else if lsb < self.prev_lsb && self.prev_lsb - lsb >= max_lsb / 2 {
            self.prev_msb + max_lsb
        } else if lsb > self.prev_lsb && lsb - self.prev_lsb > max_lsb / 2 {
            self.prev_msb - max_lsb
        } else {
            self.prev_msb
        };
        let poc = msb + lsb;
        if tid == 0 && !(6..=9).contains(&t) && !(t < 16 && t % 2 == 0) {
            self.prev_lsb = lsb;
            self.prev_msb = msb;
        }
        self.after_eos = false;
        if irap && no_rasl {
            self.dpb.clear();
        }
        // RPS
        let (w, hh) = (sps.w as usize, sps.h as usize);
        toll(&mut self.left, w * hh)?;
        let geo = Geo::new(sps, pps)?;
        let (free, left) = (self.free, &mut self.left);
        let mut new = |poc: i32| -> Result<Pic> {
            toll(left, w * hh / 4)?;
            free.need(w * hh * 3 / 2)?;
            Ok(Pic::new(w, hh, poc))
        };
        let mut keep: Vec<Arc<Pic>> = Vec::new();
        let mut before = Vec::new();
        let mut after = Vec::new();
        let mut lt = Vec::new();
        let mut find = |dpb: &[Arc<Pic>], keep: &mut Vec<Arc<Pic>>, p: i32, mask: i32| -> Result<Arc<Pic>> {
            // Un riferimento che manca si sostituisce con un'immagine grigia.
            let pic = match dpb.iter().find(|e| e.poc & mask == p) {
                Some(p) => p.clone(),
                None => Arc::new(new(p)?),
            };
            if !keep.iter().any(|k| Arc::ptr_eq(k, &pic)) {
                keep.push(pic.clone());
            }
            Ok(pic)
        };
        if !idr {
            for &(d, used) in &h.rps.s0 {
                let p = poc + d;
                let pic = find(&self.dpb, &mut keep, p, -1)?;
                if used {
                    before.push((pic, p));
                }
            }
            for &(d, used) in &h.rps.s1 {
                let p = poc + d;
                let pic = find(&self.dpb, &mut keep, p, -1)?;
                if used {
                    after.push((pic, p));
                }
            }
            for &(l, used, present, cycle) in &h.lt {
                let (p, pic) = if present {
                    let full = poc - (cycle as i32) * max_lsb - (poc & (max_lsb - 1)) + l as i32;
                    (full, find(&self.dpb, &mut keep, full, -1)?)
                } else {
                    let pic = find(&self.dpb, &mut keep, l as i32, max_lsb - 1)?;
                    (pic.poc, pic)
                };
                if used {
                    lt.push((pic, p));
                }
            }
        }
        self.dpb = keep;
        self.pool.retain(|p| p.w == w && p.h == hh);
        let old = self.pool.iter().position(|p| Arc::strong_count(p) == 1).and_then(|i| Arc::try_unwrap(self.pool.swap_remove(i)).ok());
        if self.pool.is_empty() {
            self.spare.clear();
        }
        let mut pic = match old {
            Some(p) => p,
            None => new(poc)?,
        };
        pic.poc = poc;
        self.cur = Some(Cur { pic, geo, slices: Vec::new(), segments: Vec::new(), output: h.pic_output, key: irap, before, after, lt });
        Ok(true)
    }

    /// Legge, ricostruisce e filtra l'immagine dividendo il lavoro fra i processori; falso se non è arrivato niente.
    fn build(&mut self, cur: &mut Cur) -> bool {
        let Cur { pic, geo: g, slices, segments, .. } = cur;
        let (w, ch, poc) = (g.w, g.ch, pic.poc);
        self.lines.start(ch, w * 2);
        self.edges.start(ch, w * 6);
        self.tops.start(ch, w * 2);
        let rows: Vec<Hand<Row>> = (0..ch).map(|_| Hand::default()).collect();
        let mut free = core::mem::take(&mut self.spare);
        for (f, mo) in free.iter_mut().zip(pic.mo.drain(..)) {
            f.mvf = mo;
        }
        // Per i CTB mai arrivati: l'immagine più vicina nel tempo.
        let last = self.dpb.iter().filter(|p| p.w == w && p.h == g.h && !p.mo.is_empty()).min_by_key(|p| p.poc.abs_diff(poc));
        let mut read = Reader::new(g, slices, &self.scans, &rows, free, self.free);
        let view = View { g, rows: &rows, slices, lines: &self.lines, edges: &self.edges, tops: &self.tops, last: last.map(|p| &**p) };
        let filter = g.sps.sao || slices.iter().any(|s| !s.hdr.deblock_disabled);
        let mut err = None;
        {
            enum Job<'a, 'b> {
                Read(&'a mut Reader<'b>, &'a mut Option<Error>),
                Row(Band<'a>),
            }
            let bands = recon::bands(g, pic, &mut self.scratch);
            // La lettura è il primo lavoro: le righe che la aspettano la trovano già partita.
            let mut jobs: Vec<Job> = core::iter::once(Job::Read(&mut read, &mut err)).chain(bands.into_iter().map(Job::Row)).collect();
            hvideo::share(&mut jobs, |j| match j {
                Job::Read(r, err) => {
                    for s in segments.iter() {
                        if let Err(e) = Ctu::new(r, s, poc).decode() {
                            err.get_or_insert(e);
                        }
                    }
                    r.go(usize::MAX);
                }
                Job::Row(b) => {
                    view.recon(b);
                    if filter {
                        view.deblock(b);
                    }
                }
            });
        }
        if filter {
            hvideo::share(&mut recon::bands(g, pic, &mut self.scratch), |b| view.finish(b));
        }
        let (decoded, mut free) = (read.decoded, read.free);
        pic.sh = g.sh;
        for mut r in rows.into_iter().filter_map(Hand::into_inner) {
            pic.mo.push(core::mem::take(&mut r.mvf));
            free.push(r);
        }
        self.spare = free;
        self.err = self.err.take().or(err);
        decoded > 0
    }

    fn finish_picture(&mut self) {
        let Some(mut cur) = self.cur.take() else { return };
        // righe con la loro memoria di lavoro, moto e immagine in uscita; i livelli chiedono mentre crescono
        let work = cur.geo.ch.saturating_sub(self.scratch.len()) * (40 << 10);
        if let Err(e) = self.free.need(4 * cur.pic.w * cur.pic.h + work) {
            self.err.get_or_insert(e);
            return;
        }
        if !self.build(&mut cur) {
            self.pool.push(Arc::new(cur.pic));
            return;
        }
        let sps = &cur.geo.sps;
        if cur.output {
            let pic = &cur.pic;
            let (cl, cr, ct, cb) = (sps.crop[0] as usize, sps.crop[1] as usize, sps.crop[2] as usize, sps.crop[3] as usize);
            let (w, h) = (pic.w.saturating_sub(cl + cr), pic.h.saturating_sub(ct + cb));
            if w > 0 && h > 0 {
                let mut y = Vec::with_capacity(w * h);
                for r in 0..h {
                    let o = (ct + r) * pic.w + cl;
                    y.extend_from_slice(&pic.y[o..o + w]);
                }
                let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
                let (mut u, mut v) = (Vec::with_capacity(cw * ch), Vec::with_capacity(cw * ch));
                let pcw = pic.w / 2;
                for r in 0..ch {
                    let o = (ct / 2 + r) * pcw + cl / 2;
                    u.extend_from_slice(&pic.u[o..o + cw]);
                    v.extend_from_slice(&pic.v[o..o + cw]);
                }
                let matrix = match sps.matrix {
                    1 => Matrix::Bt709,
                    5 | 6 => Matrix::Bt601,
                    _ => {
                        if w >= 1280 || h >= 720 {
                            Matrix::Bt709
                        } else {
                            Matrix::Bt601
                        }
                    }
                };
                self.out = Some(super::Frame { w: w as u32, h: h as u32, y, u, v, colors: Colors { matrix, full: sps.full_range }, key: cur.key });
            }
        }
        let pic = Arc::new(cur.pic);
        self.pool.push(pic.clone());
        self.dpb.push(pic);
    }
}

impl VideoDecoder for H265Decoder {
    fn decode(&mut self, p: &[u8]) -> Result<Option<super::Frame>> {
        self.out = None;
        self.err = None;
        self.left = WORK;
        let annexb = !self.length_prefixed && p.len() >= 5 && (p[..3] == [0, 0, 1] || p[..4] == [0, 0, 0, 1]) && {
            let l = u32::from_be_bytes([p[0], p[1], p[2], p[3]]) as usize;
            !(l > 1 && l <= p.len() - 4 && p[4] & 0x80 == 0)
        };
        let mut first: Option<Error> = None;
        if annexb {
            for n in split(p) {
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
        match (self.out.take(), first.or(self.err.take())) {
            (Some(f), _) => Ok(Some(f)),
            (None, Some(_)) if self.alien => Err(Error::Unsupported),
            (None, Some(e)) => Err(e),
            (None, None) => Ok(None),
        }
    }

    fn reset(&mut self) {
        self.dpb.clear();
        self.cur = None;
        self.out = None;
        self.prev_lsb = 0;
        self.prev_msb = 0;
        self.after_eos = true;
        self.prev_hdr = None;
    }
}

/// Costruttore per il registro dei codec.
pub fn make(t: &Track) -> Result<Box<dyn VideoDecoder>> {
    Ok(Box::new(H265Decoder { free: t.free, ..H265Decoder::new(&t.codec_private)? }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container;
    extern crate std;

    fn fnv(b: &[u8]) -> u64 {
        b.iter().fold(0xcbf29ce484222325u64, |h, &x| (h ^ x as u64).wrapping_mul(0x100000001b3))
    }

    fn decode_file(b: &[u8]) -> Vec<super::super::Frame> {
        let d = container::demux(b).unwrap();
        let t = d.tracks.iter().find(|t| t.video).unwrap();
        let mut dec = H265Decoder::new(&t.codec_private).unwrap();
        let mut v: Vec<(i64, super::super::Frame)> = Vec::new();
        for p in d.packets.iter().filter(|p| p.track == t.id) {
            match dec.decode(&p.data) {
                Ok(Some(f)) => v.push((p.pts, f)),
                r => std::eprintln!("pacchetto pts {} -> {:?} ({} byte)", p.pts, r.map(|x| x.is_some()), p.data.len()),
            }
        }
        v.sort_by_key(|x| x.0);
        v.into_iter().map(|x| x.1).collect()
    }

    /// Confronto bit a bit con ffmpeg: un hash FNV-1a 64 per fotogramma (Y, U, V di seguito).
    fn check(name: &str, mp4: &[u8], hashes: &str) {
        let fr = decode_file(mp4);
        let want: Vec<u64> = hashes.lines().map(|l| u64::from_str_radix(l, 16).unwrap()).collect();
        assert_eq!(fr.len(), want.len(), "{name}: numero di fotogrammi");
        for (i, f) in fr.iter().enumerate() {
            let mut all = f.y.clone();
            all.extend_from_slice(&f.u);
            all.extend_from_slice(&f.v);
            assert_eq!(fnv(&all), want[i], "{name}: fotogramma {i} diverso");
        }
    }

    macro_rules! case {
        ($n:ident) => {
            #[test]
            fn $n() {
                check(stringify!($n), include_bytes!(concat!("../../../tests/data/h265_", stringify!($n), ".mp4")), include_str!(concat!("../../../tests/data/h265_", stringify!($n), ".hash")));
            }
        };
    }
    case!(intra);
    case!(pb);
    case!(amp);
    case!(ctb16);
    case!(ctb64);
    case!(nosao);
    case!(nodb);
    case!(nosign);
    case!(tskip);
    case!(weightp);
    case!(cip);
    case!(refs);
    case!(scal);
    case!(dqp);
    case!(cuqp);
    case!(strong);
    case!(tmvp);
    case!(slices);
    case!(nowpp);
    case!(limit);
    case!(tu);
    case!(cbqp);
    case!(cqp);
    case!(lookahead);
    case!(big);
    // Fatti con un generatore nostro: ffmpeg sbaglia qualche pixel del SAO, questi hash seguono la norma.
    case!(tiles);
    case!(tileslices);
    case!(tilewpp);
    case!(pcmslices);

    #[test]
    fn same_bits_on_many_cores() {
        for team in &crate::video::tests::TEAMS {
            hvideo::set_team(team);
            for n in ["intra", "pb", "amp", "ctb16", "ctb64", "nosao", "nodb", "nosign", "tskip", "weightp", "cip", "refs", "scal", "dqp", "cuqp", "strong", "tmvp", "slices", "nowpp", "limit", "tu", "cbqp", "cqp", "lookahead", "big", "tiles", "tileslices", "tilewpp", "pcmslices"] {
                let read = |e: &str| std::fs::read(std::format!("{}/tests/data/h265_{n}.{e}", env!("CARGO_MANIFEST_DIR"))).unwrap();
                check(n, &read("mp4"), core::str::from_utf8(&read("hash")).unwrap());
            }
        }
    }

    #[test]
    fn movie_shows_frames_in_display_order_with_random_access() {
        use crate::video::Movie;
        let b = include_bytes!("../../../tests/data/h265_refs.mp4");
        let want: Vec<_> = decode_file(b).iter().map(|f| f.to_image()).collect();
        let mut m = Movie::open(b).unwrap();
        assert_eq!(m.frames(), want.len());
        assert_eq!((m.w, m.h), (202, 114));
        let order: Vec<usize> = (0..want.len()).chain([9, 2, 11, 0, 5, 4, 3, 10, 1]).collect();
        for i in order {
            let ms = m.frame_ms(i);
            let img = m.frame(ms).unwrap();
            assert!(img == &want[i], "fotogramma {i} diverso");
        }
    }

    #[test]
    fn registry_finds_the_decoder() {
        assert!(crate::codec::can_decode(crate::container::Codec::H265));
    }

    /// Prova di sviluppo: H265_FILE=clip.mp4 H265_YUV=riferimento.yuv
    #[test]
    fn dev_file() {
        let (Ok(f), Ok(y)) = (std::env::var("H265_FILE"), std::env::var("H265_YUV")) else { return };
        let b = std::fs::read(f).unwrap();
        let raw = std::fs::read(y).unwrap();
        let fr = decode_file(&b);
        std::eprintln!("{} frame decodificati", fr.len());
        for (i, f) in fr.iter().enumerate() {
            let mut all = f.y.clone();
            all.extend_from_slice(&f.u);
            all.extend_from_slice(&f.v);
            if (i + 1) * all.len() > raw.len() {
                break;
            }
            let rf = &raw[i * all.len()..(i + 1) * all.len()];
            let n = all.iter().zip(rf).filter(|(a, b)| a != b).count();
            let first = all.iter().zip(rf).position(|(a, b)| a != b);
            std::eprintln!("frame {i}: {n} byte diversi, primo {:?} (xy {:?})", first, first.map(|p| (p % f.w as usize, p / f.w as usize)));
        }
    }

    /// Flussi rovinati: nessun panico e nessun ciclo infinito, qualunque cosa arrivi.
    #[test]
    fn corrupted_streams_do_not_panic() {
        hvideo::set_team(&crate::video::tests::TEAMS[1]);
        let rounds: u32 = std::env::var("H265_FUZZ").ok().and_then(|v| v.parse().ok()).unwrap_or(12);
        let files: [&[u8]; 7] = [
            include_bytes!("../../../tests/data/h265_amp.mp4"),
            include_bytes!("../../../tests/data/h265_slices.mp4"),
            include_bytes!("../../../tests/data/h265_weightp.mp4"),
            include_bytes!("../../../tests/data/h265_scal.mp4"),
            include_bytes!("../../../tests/data/h265_cuqp.mp4"),
            include_bytes!("../../../tests/data/h265_tileslices.mp4"),
            include_bytes!("../../../tests/data/h265_tilewpp.mp4"),
        ];
        let mut seed = std::env::var("H265_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(0x1234_5678_9abc_def0u64);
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
                    let i = 23 + (rnd() as usize) % (cfg.len() - 23);
                    cfg[i] = rnd() as u8;
                }
                let Ok(mut dec) = H265Decoder::new(&cfg) else { continue };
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
