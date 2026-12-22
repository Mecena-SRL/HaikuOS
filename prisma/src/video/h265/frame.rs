//! Un'immagine in arrivo: geometria, fette, e le righe di CTB che la lettura consegna alla ricostruzione.
use super::pic::{MvField, Pic};
use super::syntax::{Pps, SliceHeader, Sps};
use crate::{Error, Result};
use alloc::{sync::Arc, vec::Vec};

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

pub struct RefEntry {
    pub pic: Arc<Pic>,
    pub poc: i32,
    pub long: bool,
}

/// Una fetta: ciò che vale per tutti i suoi segmenti.
pub struct SliceInfo {
    pub hdr: SliceHeader,
    pub refs: [Vec<RefEntry>; 2],
    /// Nessun riferimento viene dopo l'immagine corrente.
    pub no_backward: bool,
}

/// Un segmento di fetta con i suoi dati compressi.
pub struct Segment {
    pub hdr: SliceHeader,
    pub data: Vec<u8>,
    /// La sua fetta.
    pub slice: usize,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Sao {
    pub typ: [u8; 3],
    pub band: [u8; 3],
    pub eo: [u8; 3],
    pub off: [[i8; 4]; 3],
}

/// Non si predice: il blocco è solo residuo.
pub const NO_PRED: u8 = 255;

/// Come si ottengono i residui dai livelli letti.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum How {
    Dct,
    Dst,
    /// Senza trasformata.
    Skip,
    /// I livelli sono già i residui.
    Bypass,
}

/// Un passo della ricostruzione. Le coordinate sono pixel del piano, con `y` dall'inizio della riga di CTB.
#[derive(Clone, Copy, Debug)]
pub enum Op {
    /// Predizione dal moto (coordinate di luma); il moto sta in `Row::mvf`.
    Inter { x: u16, y: u16, w: u8, h: u8 },
    /// Blocco di trasformata del piano `c`: predizione intra e `n` livelli da `at`.
    Block { c: u8, log2: u8, mode: u8, qp: u8, how: How, x: u16, y: u16, n: u16, at: u32 },
    /// Campioni non compressi dei tre piani, da `at`.
    Pcm { x: u16, y: u16, log2: u8, at: u32 },
}

/// Una riga di CTB letta dal flusso. Le mappe sono per blocco 4×4.
#[derive(Default)]
pub struct Row {
    pub flags: Vec<u8>,
    pub depth: Vec<u8>,
    pub ipm: Vec<u8>,
    pub qp: Vec<i8>,
    pub edges: Vec<u8>,
    pub mvf: Vec<MvField>,
    /// Per CTB: indice della fetta, -1 se non è arrivato.
    pub slice: Vec<i32>,
    pub sao: Vec<Sao>,
    /// Per CTB: dove stanno i suoi passi in `ops`.
    pub span: Vec<(u32, u32)>,
    pub ops: Vec<Op>,
    /// (posizione nel blocco, livello).
    pub coef: Vec<(u16, i16)>,
}

impl Row {
    /// Vuota, riusando la memoria che c'è.
    pub fn clear(&mut self, g: &Geo) {
        let n = g.w4 << (g.sh - 2);
        for v in [&mut self.flags, &mut self.edges] {
            v.clear();
            v.resize(n, 0);
        }
        self.depth.resize(n, 0);
        self.ipm.resize(n, 1);
        self.qp.resize(n, 0);
        self.mvf.resize(n, MvField::default());
        self.slice.clear();
        self.slice.resize(g.cw, -1);
        self.sao.clear();
        self.sao.resize(g.cw, Sao::default());
        self.span.resize(g.cw, (0, 0));
        self.ops.clear();
        self.coef.clear();
    }
}

/// Misure dell'immagine, ordine dei CTB e tile.
pub struct Geo {
    pub sps: Sps,
    pub pps: Pps,
    pub w: usize,
    pub h: usize,
    /// Larghezza in blocchi 4×4.
    pub w4: usize,
    /// Lato dei CTB: 2^`sh`.
    pub sh: u32,
    pub cw: usize,
    pub ch: usize,
    pub tile: Vec<u16>,
    pub rs2ts: Vec<usize>,
    pub ts2rs: Vec<usize>,
    /// Per colonna di CTB: dove comincia la sua tile; lo stesso per riga.
    pub col0: Vec<usize>,
    pub row0: Vec<usize>,
    /// Ordine z dei blocchi 4×4 in un CTB, 16 per riga.
    z: [u8; 256],
}

impl Geo {
    pub fn new(sps: &Sps, pps: &Pps) -> Result<Geo> {
        let (w, h) = (sps.w as usize, sps.h as usize);
        let (cw, ch) = (sps.ctb_w(), sps.ctb_h());
        let (colw, rowh) = pps.tile_layout(cw, ch)?;
        // Per ogni colonna (riga) di CTB: inizio e indice della tile.
        let place = |sizes: &[usize], n: usize| -> Result<Vec<(usize, usize)>> {
            let mut v = Vec::with_capacity(n);
            for (i, &s) in sizes.iter().enumerate() {
                let at = v.len();
                v.resize(at + s, (at, i));
            }
            if v.len() == n { Ok(v) } else { Err(Error::Corrupt) }
        };
        let (cols, rows) = (place(&colw, cw)?, place(&rowh, ch)?);
        let mut g = Geo {
            sps: sps.clone(),
            pps: pps.clone(),
            w,
            h,
            w4: w / 4,
            sh: sps.ctb_log2,
            cw,
            ch,
            tile: alloc::vec![0; cw * ch],
            rs2ts: alloc::vec![0; cw * ch],
            ts2rs: alloc::vec![0; cw * ch],
            col0: cols.iter().map(|c| c.0).collect(),
            row0: rows.iter().map(|r| r.0).collect(),
            z: core::array::from_fn(|i| (0..4).fold(0, |z, b| z | ((i >> b) & 1) << (2 * b) | ((i >> (4 + b)) & 1) << (2 * b + 1)) as u8),
        };
        for rs in 0..cw * ch {
            let ((x0, tx), (y0, ty)) = (cols[rs % cw], rows[rs / cw]);
            let ts = y0 * cw + x0 * rowh[ty] + (rs / cw - y0) * colw[tx] + rs % cw - x0;
            g.rs2ts[rs] = ts;
            g.ts2rs[ts] = rs;
            g.tile[rs] = (ty * colw.len() + tx) as u16;
        }
        Ok(g)
    }

    /// Indice di (x, y) nelle mappe della sua riga di CTB.
    #[inline(always)]
    pub fn i4(&self, x: usize, y: usize) -> usize {
        ((y & ((1 << self.sh) - 1)) >> 2) * self.w4 + (x >> 2)
    }

    /// Disponibilità secondo l'ordine z (6.4.1): (xn, yn) già decodificato, stessa fetta e stessa tile.
    /// `slice` dà la fetta di un CTB, che sta nella riga di (xc, yc) o in quella sopra.
    #[inline]
    pub fn avail(&self, xc: usize, yc: usize, xn: i32, yn: i32, slice: impl Fn(usize, usize) -> i32) -> bool {
        if xn < 0 || yn < 0 || xn as usize >= self.w || yn as usize >= self.h {
            return false;
        }
        let (xn, yn, sh) = (xn as usize, yn as usize, self.sh);
        let (cx, cy, nx, ny) = (xc >> sh, yc >> sh, xn >> sh, yn >> sh);
        if (cx, cy) == (nx, ny) {
            let m = (1 << sh) - 1;
            let z = |x: usize, y: usize| self.z[((y & m) >> 2 << 4 | (x & m) >> 2) & 255];
            return z(xn, yn) <= z(xc, yc);
        }
        let (rc, rn) = (cy * self.cw + cx, ny * self.cw + nx);
        if self.rs2ts[rn] > self.rs2ts[rc] || self.tile[rn] != self.tile[rc] {
            return false;
        }
        let (sc, sn) = (slice(cx, cy), slice(nx, ny));
        sc >= 0 && sc == sn
    }
}
