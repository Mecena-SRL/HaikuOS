//! VP9 profilo 0 (8 bit, 4:2:0): intestazioni, superframe, riferimenti (anche di altra misura).
//! Il risultato è identico bit per bit a libvpx. Tabelle e regole: vedi prisma/data/NOTICE-vp9.txt.
mod lf;
mod probs;
mod recon;
mod tab;
mod tile;
mod txfm;

use super::yuv::{Colors, Matrix};
use crate::codec::VideoDecoder;
use crate::container::Track;
use crate::{Error, Result};
use alloc::{boxed::Box, rc::Rc, vec, vec::Vec};
use probs::{Bool, Counts, HdrArgs, Probs, RefMode};
use recon::{Pic, Scale};
use tile::{Ctx, Mi, MvRef};

/// Oltre questa superficie (8192×4096: ci sta l'8K) il flusso è rotto o fuori portata.
const MAX_AREA: usize = 1 << 25;

#[derive(Clone)]
struct Seg {
    enabled: bool,
    update_map: bool,
    temporal: bool,
    abs: bool,
    tree: [u8; 7],
    pred: [u8; 3],
    /// Per segmento: quantizzatore, livello del filtro, riferimento, salto.
    data: [[Option<i32>; 4]; 8],
}

/// Intestazione del fotogramma; filtro e segmenti restano validi da un fotogramma all'altro.
#[derive(Clone)]
struct Hdr {
    intra: bool,
    lossless: bool,
    hp: bool,
    /// 0 regolare, 1 morbido, 2 nitido, 3 bilineare, 4 scelto per blocco.
    filter: u8,
    tx_mode: u8,
    ref_mode: RefMode,
    comp_fixed: i8,
    comp_var: [i8; 2],
    sign_bias: [bool; 4],
    seg: Seg,
    lf_level: u8,
    sharpness: u8,
    lf_delta: bool,
    ref_delta: [i8; 4],
    mode_delta: [i8; 2],
}

impl Default for Hdr {
    fn default() -> Self {
        Hdr {
            intra: false,
            lossless: false,
            hp: false,
            filter: 0,
            tx_mode: 0,
            ref_mode: RefMode::Single,
            comp_fixed: 3,
            comp_var: [1, 2],
            sign_bias: [false; 4],
            seg: Seg { enabled: false, update_map: false, temporal: false, abs: false, tree: [255; 7], pred: [255; 3], data: [[None; 4]; 8] },
            lf_level: 0,
            sharpness: 0,
            lf_delta: false,
            ref_delta: [1, 0, -1, -1],
            mode_delta: [0; 2],
        }
    }
}

/// Lettore di bit dell'intestazione in chiaro.
struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    fn u(&mut self, n: u32) -> Result<u32> {
        let mut v = 0;
        for _ in 0..n {
            let b = *self.d.get(self.pos >> 3).ok_or(Error::Eof)?;
            v = v << 1 | (b >> (7 - (self.pos & 7)) & 1) as u32;
            self.pos += 1;
        }
        Ok(v)
    }
    fn bit(&mut self) -> Result<bool> {
        Ok(self.u(1)? != 0)
    }
    /// Valore di `n` bit seguito dal segno.
    fn su(&mut self, n: u32) -> Result<i32> {
        let v = self.u(n)? as i32;
        Ok(if self.bit()? { -v } else { v })
    }
    fn opt(&mut self, n: u32) -> Result<i32> {
        if self.bit()? {
            self.su(n)
        } else {
            Ok(0)
        }
    }
    fn prob(&mut self) -> Result<u8> {
        Ok(if self.bit()? { self.u(8)? as u8 } else { 255 })
    }
}

/// Un'immagine di riferimento con quel che serve per mostrarla.
#[derive(Clone)]
struct Shown {
    pic: Rc<Pic>,
    colors: Colors,
}

#[derive(Default)]
pub struct Vp9Decoder {
    refs: [Option<Shown>; 8],
    ctx: [Probs; 4],
    hdr: Hdr,
    space: (u8, bool),
    /// Vettori, misura e stato dell'ultimo fotogramma decodificato.
    prev: Vec<MvRef>,
    seg_map: Vec<u8>,
    size: (usize, usize),
    grid: (usize, usize),
    last_shown: bool,
    last_key: bool,
}

impl Vp9Decoder {
    pub fn new() -> Self {
        Self::default()
    }

    fn colors(&self, w: usize, h: usize) -> Colors {
        let matrix = match self.space.0 {
            2 => Matrix::Bt709,
            1 | 3 => Matrix::Bt601,
            _ if w >= 1280 || h >= 720 => Matrix::Bt709,
            _ => Matrix::Bt601,
        };
        Colors { matrix, full: self.space.1 }
    }

    fn sync_and_colors(&mut self, b: &mut Bits, key: bool) -> Result<()> {
        if b.u(24)? != 0x498342 {
            return Err(Error::Corrupt);
        }
        if !key {
            // intra-only del profilo 0: sempre BT.601 a gamma limitata
            return Ok(());
        }
        let cs = b.u(3)? as u8;
        if cs == 7 {
            return Err(Error::Unsupported);
        }
        self.space = (cs, b.bit()?);
        Ok(())
    }

    /// Un fotogramma; `Some` se va mostrato (il booleano dice se è chiave).
    fn frame(&mut self, d: &[u8]) -> Result<Option<(Shown, bool)>> {
        let b = &mut Bits { d, pos: 0 };
        if b.u(2)? != 2 {
            return Err(Error::Corrupt);
        }
        if b.u(2)? != 0 {
            return Err(Error::Unsupported);
        }
        if b.bit()? {
            let r = self.refs[b.u(3)? as usize].clone().ok_or(Error::Corrupt)?;
            return Ok(Some((r, false)));
        }
        let key = !b.bit()?;
        let show = b.bit()?;
        let err = b.bit()?;
        let mut h = self.hdr.clone();
        h.intra = key;
        h.hp = false;
        let mut reset = 0;
        let mut refresh = 0xff;
        let mut idx = [0usize; 3];
        let (w, ht);
        if key {
            self.sync_and_colors(b, true)?;
            (w, ht) = size(b)?;
        } else {
            h.intra = !show && b.bit()?;
            reset = if err { 0 } else { b.u(2)? };
            if h.intra {
                self.sync_and_colors(b, false)?;
                refresh = b.u(8)?;
                (w, ht) = size(b)?;
            } else {
                refresh = b.u(8)?;
                for i in 0..3 {
                    idx[i] = b.u(3)? as usize;
                    h.sign_bias[i + 1] = b.bit()?;
                }
                let mut found = None;
                for i in idx {
                    if b.bit()? {
                        let r = self.refs[i].as_ref().ok_or(Error::Corrupt)?;
                        found = Some((r.pic.w, r.pic.h));
                        break;
                    }
                }
                (w, ht) = match found {
                    Some(s) => {
                        render(b)?;
                        s
                    }
                    None => size(b)?,
                };
                h.hp = b.bit()?;
                h.filter = if b.bit()? { 4 } else { [1, 0, 2, 3][b.u(2)? as usize] };
            }
        }
        if w * ht > MAX_AREA {
            return Err(Error::Unsupported);
        }
        let (refresh_ctx, parallel) = if err { (false, true) } else { (b.bit()?, b.bit()?) };
        let mut ci = b.u(2)? as usize;
        let (cols, rows) = (w.div_ceil(8), ht.div_ceil(8));
        if self.grid != (cols, rows) {
            self.grid = (cols, rows);
            self.seg_map = vec![0; cols * rows];
        }
        if h.intra || err {
            h.seg.data = [[None; 4]; 8];
            h.seg.abs = false;
            h.ref_delta = [1, 0, -1, -1];
            h.mode_delta = [0; 2];
            self.seg_map.fill(0);
            if key || err || reset == 3 {
                self.ctx = Default::default();
            } else if reset == 2 {
                self.ctx[ci] = Probs::default();
            }
            ci = 0;
        }
        h.lf_level = b.u(6)? as u8;
        h.sharpness = b.u(3)? as u8;
        h.lf_delta = b.bit()?;
        if h.lf_delta && b.bit()? {
            for v in h.ref_delta.iter_mut().chain(&mut h.mode_delta) {
                if b.bit()? {
                    *v = b.su(6)? as i8;
                }
            }
        }
        let q = b.u(8)? as i32;
        let dq = [b.opt(4)?, b.opt(4)?, b.opt(4)?];
        h.lossless = q == 0 && dq == [0; 3];
        segmentation(b, &mut h.seg)?;
        // piastrelle
        let sb = cols.div_ceil(8);
        let mut log2c = (0..6).find(|&k| 64 << k >= sb).unwrap_or(6);
        let maxc = (1..7).find(|&k| sb >> k < 4).unwrap_or(7) - 1;
        while log2c < maxc && b.bit()? {
            log2c += 1;
        }
        let log2r = if b.bit()? { 1 + b.u(1)? as usize } else { 0 };
        let hs = b.u(16)? as usize;
        let at = b.pos.div_ceil(8);
        if hs == 0 || at + hs > d.len() {
            return Err(Error::Corrupt);
        }

        let mut rf: [Option<(Rc<Pic>, Scale)>; 3] = Default::default();
        if !h.intra {
            for (o, i) in rf.iter_mut().zip(idx) {
                let r = &self.refs[i].as_ref().ok_or(Error::Corrupt)?.pic;
                *o = Scale::new(r.w, r.h, w, ht).map(|s| (r.clone(), s));
            }
            if rf.iter().all(|r| r.is_none()) {
                return Err(Error::Corrupt);
            }
            let s = &h.sign_bias;
            (h.comp_fixed, h.comp_var) = match () {
                _ if s[1] == s[2] => (3, [1, 2]),
                _ if s[1] == s[3] => (2, [1, 3]),
                _ => (1, [2, 3]),
            };
        }
        let compound_ok = h.sign_bias[2] != h.sign_bias[1] || h.sign_bias[3] != h.sign_bias[1];
        let pre = self.ctx[ci].clone();
        let mut p = pre.clone();
        let c = probs::compressed_header(&d[at..at + hs], &mut p, &HdrArgs { lossless: h.lossless, intra: h.intra, switchable: h.filter == 4, compound_ok, hp: h.hp })?;
        h.tx_mode = c.tx_mode;
        h.ref_mode = c.ref_mode;

        let use_prev = !err && self.size == (w, ht) && self.last_shown && self.prev.len() == cols * rows;
        // se qualcosa va storto qui sotto, il fotogramma dopo non si fida dei vettori vecchi
        let prev = core::mem::take(&mut self.prev);
        let kf_part: [[u8; 3]; 16] = core::array::from_fn(|i| core::array::from_fn(|k| tab::KF_PARTITION_PROBS[i * 3 + k]));
        let mut counts = Box::<Counts>::default();
        let wide = cols.next_multiple_of(8);
        let first = Bool::new(&[0])?;
        let mut t = Ctx {
            h: &h,
            p: &p,
            part: if h.intra { &kf_part } else { &p.partition },
            counts: &mut counts,
            cols,
            rows,
            mi: vec![Mi::default(); cols * rows],
            prev: use_prev.then_some(&prev[..]),
            prev_seg: &self.seg_map,
            seg: vec![0; if h.seg.enabled { cols * rows } else { 0 }],
            refs: &rf,
            cur: Pic::new(w, ht),
            dq: dequant(q, dq, &h.seg),
            above_nz: [vec![0; wide * 2], vec![0; wide], vec![0; wide]],
            left_nz: [[0; 16]; 3],
            above_part: vec![0; wide],
            left_part: [0; 8],
            r: first,
            c0: 0,
            c1: 0,
            coef: [0; 1024],
            cache: [0; 1024],
        };
        let mut data = &d[at + hs..];
        let edge = |i: usize, log2: usize, sb: usize, max: usize| ((i * sb >> log2) * 8).min(max);
        let (nr, nc) = (1usize << log2r, 1usize << log2c);
        for tr in 0..nr {
            for tc in 0..nc {
                let n = if tr == nr - 1 && tc == nc - 1 {
                    data.len()
                } else {
                    let s = data.get(..4).ok_or(Error::Corrupt)?;
                    data = &data[4..];
                    u32::from_be_bytes([s[0], s[1], s[2], s[3]]) as usize
                };
                if n > data.len() {
                    return Err(Error::Corrupt);
                }
                t.r = Bool::new(&data[..n])?;
                data = &data[n..];
                (t.c0, t.c1) = (edge(tc, log2c, sb, cols), edge(tc + 1, log2c, sb, cols));
                t.tile(edge(tr, log2r, rows.div_ceil(8), rows), edge(tr + 1, log2r, rows.div_ceil(8), rows))?;
            }
        }
        let Ctx { mi, seg, mut cur, .. } = t;
        if h.lf_level > 0 {
            lf::frame(&mut cur, &mi, rows, cols, &h);
        }
        if !err && !parallel {
            probs::adapt_coef(&mut p, &pre, &counts, !h.intra && self.last_key);
            if !h.intra {
                probs::adapt_modes(&mut p, &pre, &counts, h.filter == 4, h.tx_mode == 4, h.hp);
            }
        }
        if refresh_ctx {
            self.ctx[ci] = p;
        }
        if h.seg.enabled {
            self.seg_map = seg;
        }
        self.prev = mi.iter().map(|m| MvRef { rf: m.rf, mv: m.mv[3] }).collect();
        self.size = (w, ht);
        self.last_shown = show;
        self.last_key = key;
        self.hdr = h;
        let s = Shown { pic: Rc::new(cur), colors: self.colors(w, ht) };
        for (i, r) in self.refs.iter_mut().enumerate() {
            if refresh >> i & 1 != 0 {
                *r = Some(s.clone());
            }
        }
        Ok(show.then_some((s, key)))
    }

    /// Tutti i fotogrammi di un pacchetto; l'ultimo mostrato è il risultato.
    fn packet(&mut self, p: &[u8]) -> Result<Option<(Shown, bool)>> {
        let mut out = None;
        let mut first = None;
        let mut take = |s: &mut Self, d: &[u8]| match s.frame(d) {
            Ok(Some(f)) => out = Some(f),
            Ok(None) => {}
            Err(e) => {
                first.get_or_insert(e);
            }
        };
        match superframe(p) {
            Some(sizes) => {
                let mut rest = p;
                for n in sizes {
                    if n == 0 || n > rest.len() {
                        break;
                    }
                    take(self, &rest[..n]);
                    rest = &rest[n..];
                }
            }
            None => take(self, p),
        }
        match (out, first) {
            (None, Some(e)) => Err(e),
            (f, _) => Ok(f),
        }
    }
}

/// Misure dei fotogrammi di un superframe, se l'indice in coda è valido.
fn superframe(p: &[u8]) -> Option<Vec<usize>> {
    let m = *p.last()?;
    if m & 0xe0 != 0xc0 {
        return None;
    }
    let (n, mag) = ((m & 7) as usize + 1, (m >> 3 & 3) as usize + 1);
    let idx = p.len().checked_sub(2 + n * mag)?;
    if p[idx] != m {
        return None;
    }
    Some(p[idx + 1..p.len() - 1].chunks(mag).map(|c| c.iter().rev().fold(0, |v, &b| v << 8 | b as usize)).collect())
}

fn render(b: &mut Bits) -> Result<()> {
    if b.bit()? {
        b.u(32)?;
    }
    Ok(())
}

fn size(b: &mut Bits) -> Result<(usize, usize)> {
    let s = (b.u(16)? as usize + 1, b.u(16)? as usize + 1);
    render(b)?;
    Ok(s)
}

/// Misura scritta in un fotogramma chiave, senza decodificarlo.
pub fn key_size(p: &[u8]) -> Option<(u32, u32)> {
    let b = &mut Bits { d: p, pos: 0 };
    // marcatore, profilo 0, non «mostra esistente», chiave; poi mostra e resistenza agli errori
    if b.u(6).ok()? != 0b10_00_0_0 {
        return None;
    }
    b.u(2).ok()?;
    Vp9Decoder::new().sync_and_colors(b, true).ok()?;
    let (w, h) = size(b).ok()?;
    (w * h <= MAX_AREA).then_some((w as u32, h as u32))
}

fn segmentation(b: &mut Bits, s: &mut Seg) -> Result<()> {
    s.enabled = b.bit()?;
    s.update_map = false;
    s.temporal = false;
    if !s.enabled {
        return Ok(());
    }
    s.update_map = b.bit()?;
    if s.update_map {
        for p in &mut s.tree {
            *p = b.prob()?;
        }
        s.temporal = b.bit()?;
        s.pred = [255; 3];
        if s.temporal {
            for p in &mut s.pred {
                *p = b.prob()?;
            }
        }
    }
    if b.bit()? {
        s.abs = b.bit()?;
        for d in &mut s.data {
            for (f, (bits, max)) in [(8, 255), (6, 63), (2, 3), (0, 0)].into_iter().enumerate() {
                d[f] = None;
                if b.bit()? {
                    let v = b.u(bits)?.min(max) as i32;
                    d[f] = Some(if f < 2 && b.bit()? { -v } else { v });
                }
            }
        }
    }
    Ok(())
}

/// Passi di quantizzazione `[segmento][luminanza/crominanza][DC/AC]`.
fn dequant(q: i32, d: [i32; 3], s: &Seg) -> [[[i32; 2]; 2]; 8] {
    core::array::from_fn(|i| {
        let q = match s.data[i][0] {
            Some(v) if s.enabled => if s.abs { v } else { q + v }.clamp(0, 255),
            _ => q,
        };
        let at = |t: &[i16], k: i32| t[(q + k).clamp(0, 255) as usize] as i32;
        [[at(&tab::DC_QLOOKUP, d[0]), at(&tab::AC_QLOOKUP, 0)], [at(&tab::DC_QLOOKUP, d[1]), at(&tab::AC_QLOOKUP, d[2])]]
    })
}

fn to_frame(s: &Shown, key: bool) -> super::Frame {
    let cut = |p: usize| {
        let (w, h) = s.pic.dim(p);
        let mut v = Vec::with_capacity(w * h);
        for r in s.pic.p[p].chunks_exact(s.pic.stride[p]).take(h) {
            v.extend_from_slice(&r[..w]);
        }
        v
    };
    super::Frame { w: s.pic.w as u32, h: s.pic.h as u32, y: cut(0), u: cut(1), v: cut(2), colors: s.colors, key, shown: true }
}

impl VideoDecoder for Vp9Decoder {
    fn decode(&mut self, p: &[u8]) -> Result<Option<super::Frame>> {
        Ok(self.packet(p)?.map(|(s, key)| to_frame(&s, key)))
    }

    fn skip(&mut self, p: &[u8]) {
        let _ = self.packet(p);
    }

    fn reset(&mut self) {
        *self = Self::default();
    }
}

pub fn make(_: &Track) -> Result<Box<dyn VideoDecoder>> {
    Ok(Box::new(Vp9Decoder::new()))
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
        let mut dec = Vp9Decoder::new();
        let mut v = Vec::new();
        for p in d.packets.iter().filter(|p| p.track == t.id) {
            match dec.decode(&p.data) {
                Ok(Some(f)) => v.push(f),
                r => std::eprintln!("pacchetto pts {} -> {:?} ({} byte)", p.pts, r.map(|x| x.is_some()), p.data.len()),
            }
        }
        v
    }

    /// Confronto bit a bit con libvpx: un hash FNV-1a 64 per fotogramma (Y, U, V di seguito).
    fn check(name: &str, file: &[u8], hashes: &str) {
        let fr = decode_file(file);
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
                check(stringify!($n), include_bytes!(concat!("../../../tests/data/vp9_", stringify!($n), ".webm")), include_str!(concat!("../../../tests/data/vp9_", stringify!($n), ".hash")));
            }
        };
    }
    case!(key);
    case!(pb);
    case!(mandel);
    case!(odd);
    case!(lossless);
    case!(hiq);
    case!(loq);
    case!(rt);
    case!(err);
    case!(par);
    case!(aq1);
    case!(aq2);
    case!(aq3);
    case!(sharp);
    case!(tilec);
    case!(tiler);
    case!(tiny);
    case!(tiny2);
    case!(noise);
    case!(best);
    case!(arf);
    case!(layers);
    case!(resize);
    case!(intraonly);

    #[test]
    fn movie_shows_frames_with_random_access() {
        use crate::video::Movie;
        let b = include_bytes!("../../../tests/data/vp9_arf.webm");
        let want: Vec<_> = decode_file(b).iter().map(|f| f.to_image()).collect();
        let mut m = Movie::open(b).unwrap();
        assert_eq!(m.frames(), want.len());
        assert_eq!((m.w, m.h), (176, 120));
        for i in (0..want.len()).chain([9, 2, 59, 0, 25, 24, 3, 10, 1]) {
            let ms = m.frame_ms(i);
            assert!(m.frame(ms).unwrap() == &want[i], "fotogramma {i} diverso");
        }
    }

    /// Il flusso passa da 480×270 a una misura più piccola: le app vedono sempre 480×270.
    #[test]
    fn movie_keeps_its_size_when_the_stream_shrinks() {
        use crate::video::Movie;
        let b = include_bytes!("../../../tests/data/vp9_resize.webm");
        assert!(decode_file(b).last().unwrap().w < 480);
        let mut m = Movie::open(b).unwrap();
        let ms = m.frame_ms(m.frames() - 1);
        let i = m.frame(ms).unwrap();
        assert_eq!((i.w, i.h), (480, 270));
    }

    #[test]
    fn registry_finds_the_decoder() {
        assert!(crate::codec::can_decode(crate::container::Codec::Vp9));
    }

    #[test]
    fn other_profiles_are_refused_cleanly() {
        // marcatore 2, profilo 1 (4:4:4) e profilo 2 (10 bit)
        for b in [0xa0u8, 0x90] {
            assert!(matches!(Vp9Decoder::new().decode(&[b, 0x49, 0x83, 0x42, 0, 0, 0, 0]), Err(Error::Unsupported)));
        }
    }

    /// Flussi rovinati: nessun panico e nessun ciclo infinito, qualunque cosa arrivi.
    #[test]
    fn corrupted_streams_do_not_panic() {
        let rounds: u32 = std::env::var("VP9_FUZZ").ok().and_then(|v| v.parse().ok()).unwrap_or(12);
        let files: [&[u8]; 7] = [
            include_bytes!("../../../tests/data/vp9_layers.webm"),
            include_bytes!("../../../tests/data/vp9_resize.webm"),
            include_bytes!("../../../tests/data/vp9_aq3.webm"),
            include_bytes!("../../../tests/data/vp9_tiler.webm"),
            include_bytes!("../../../tests/data/vp9_tilec.webm"),
            include_bytes!("../../../tests/data/vp9_lossless.webm"),
            include_bytes!("../../../tests/data/vp9_tiny.webm"),
        ];
        let mut seed = std::env::var("VP9_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(0x1234_5678_9abc_def0u64);
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for f in files {
            let d = container::demux(f).unwrap();
            let t = d.tracks.iter().find(|t| t.video).unwrap();
            for _ in 0..rounds {
                let mut dec = Vp9Decoder::new();
                for p in d.packets.iter().filter(|p| p.track == t.id) {
                    let mut data = p.data.clone();
                    if rnd() % 3 != 0 {
                        for _ in 0..1 + rnd() % 4 {
                            let i = (rnd() as usize) % data.len();
                            match rnd() % 4 {
                                0 => data[i] ^= 1 << (rnd() % 8),
                                1 => data[i] = rnd() as u8,
                                2 => data.truncate(i.max(1)),
                                // l'intestazione, ma non i byte della misura: immagini enormi rallentano e basta
                                _ => {
                                    let k = 10 + i % 14;
                                    if k < data.len() {
                                        data[k] = rnd() as u8;
                                    }
                                }
                            }
                        }
                    }
                    let _ = dec.decode(&data);
                }
            }
        }
    }
}
