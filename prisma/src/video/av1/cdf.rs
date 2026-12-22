//! Distribuzioni adattive: i valori di partenza stanno in `data/av1_cdf.bin`, nell'ordine dei campi.
//! Ogni riga è 32768 meno la cumulata, con lo zero finale, e in fondo il contatore.
use alloc::boxed::Box;

static INIT: &[u8] = include_bytes!("../../../data/av1_cdf.bin");
/// Byte dei modi e di una delle quattro serie di coefficienti.
const MODES: usize = 4096 * 2;
const COEFS: usize = 4129 * 2;

/// Righe di `u16` annidate a piacere.
trait Table {
    const ZERO: Self;
    const LEAF: bool = false;
    fn load(&mut self, src: &mut core::slice::ChunksExact<u8>);
    /// Azzera i contatori: tutto ciò che segue il primo zero di ogni riga.
    fn rest(&mut self) {}
    fn is_zero(&self) -> bool {
        false
    }
}

impl Table for u16 {
    const ZERO: Self = 0;
    const LEAF: bool = true;
    fn is_zero(&self) -> bool {
        *self == 0
    }
    fn load(&mut self, src: &mut core::slice::ChunksExact<u8>) {
        *self = src.next().map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
    }
}

impl<T: Table + Copy, const N: usize> Table for [T; N] {
    const ZERO: Self = [T::ZERO; N];
    fn rest(&mut self) {
        if T::LEAF {
            if let Some(i) = self.iter().position(|v| v.is_zero()) {
                self[i..].fill(T::ZERO);
            }
        } else {
            for t in self {
                t.rest();
            }
        }
    }
    fn load(&mut self, src: &mut core::slice::ChunksExact<u8>) {
        for t in self {
            t.load(src);
        }
    }
}

macro_rules! cdfs {
    ($doc:literal $name:ident { $($f:ident: $t:ty,)* }) => {
        #[doc = $doc]
        #[derive(Clone, Copy)]
        pub struct $name { $(pub $f: $t,)* }
        impl $name {
            const ZERO: Self = $name { $($f: <$t as Table>::ZERO,)* };
            fn rest(&mut self) {
                $(self.$f.rest();)*
            }
            fn load(&mut self, src: &mut core::slice::ChunksExact<u8>) {
                $(self.$f.load(src);)*
            }
        }
    };
}

cdfs! {
    "Modi, vettori, tavolozze e filtri."
    Modes {
        intra_y: [[[u16; 14]; 5]; 5],
        y_mode: [[u16; 14]; 4],
        uv_mode: [[u16; 14]; 13],
        uv_cfl: [[u16; 15]; 13],
        angle: [[u16; 8]; 8],
        intrabc: [u16; 3],
        part8: [[u16; 5]; 4],
        part: [[[u16; 11]; 4]; 3],
        part128: [[u16; 9]; 4],
        tx8: [[u16; 3]; 3],
        tx: [[[u16; 4]; 3]; 3],
        tx_split: [[u16; 3]; 21],
        fi_mode: [u16; 6],
        fi: [[u16; 3]; 22],
        seg: [[u16; 9]; 3],
        seg_pred: [[u16; 3]; 3],
        new_mv: [[u16; 3]; 6],
        zero_mv: [[u16; 3]; 2],
        ref_mv: [[u16; 3]; 6],
        drl: [[u16; 3]; 3],
        is_inter: [[u16; 3]; 4],
        comp: [[u16; 3]; 5],
        skip_mode: [[u16; 3]; 3],
        skip: [[u16; 3]; 3],
        comp_ref: [[[u16; 3]; 3]; 3],
        comp_bwd: [[[u16; 3]; 2]; 3],
        single_ref: [[[u16; 3]; 6]; 3],
        comp_mode: [[u16; 9]; 8],
        interp: [[u16; 4]; 16],
        motion: [[u16; 4]; 22],
        mv_joint: [[u16; 5]; 2],
        mv_class: [[[u16; 12]; 2]; 2],
        mv_class0: [[[u16; 3]; 2]; 2],
        mv_fr: [[[u16; 5]; 2]; 2],
        mv_fr0: [[[[u16; 5]; 2]; 2]; 2],
        mv_hp0: [[[u16; 3]; 2]; 2],
        mv_sign: [[[u16; 3]; 2]; 2],
        mv_bit: [[[[u16; 3]; 10]; 2]; 2],
        mv_hp: [[[u16; 3]; 2]; 2],
        pal_y: [[[u16; 3]; 3]; 7],
        pal_uv: [[u16; 3]; 2],
        pal_n: [[[u16; 8]; 7]; 2],
        pal_color: [[[[u16; 9]; 5]; 7]; 2],
        delta_q: [u16; 5],
        delta_lf: [[u16; 5]; 5],
        intra_tx1: [[[u16; 8]; 13]; 2],
        intra_tx2: [[[u16; 6]; 13]; 3],
        inter_tx1: [[u16; 17]; 2],
        inter_tx2: [u16; 13],
        inter_tx3: [[u16; 3]; 4],
        comp_idx: [[u16; 3]; 6],
        comp_group: [[u16; 3]; 6],
        comp_type: [[u16; 3]; 22],
        ii: [[u16; 3]; 3],
        ii_mode: [[u16; 5]; 3],
        wedge: [[u16; 17]; 22],
        ii_wedge: [[u16; 3]; 22],
        obmc: [[u16; 3]; 22],
        ref_type: [[u16; 3]; 5],
        uni_ref: [[[u16; 3]; 3]; 3],
        cfl_sign: [u16; 9],
        cfl_alpha: [[u16; 17]; 6],
        wiener: [u16; 3],
        sgr: [u16; 3],
        lr: [u16; 4],
    }
}

cdfs! {
    "Coefficienti."
    Coefs {
        zero: [[[u16; 3]; 13]; 5],
        eob: [[[[u16; 12]; 2]; 7]; 2],
        eob_extra: [[[[u16; 3]; 9]; 2]; 5],
        dc_sign: [[[u16; 3]; 3]; 2],
        base_eob: [[[[u16; 4]; 4]; 2]; 5],
        base: [[[[u16; 5]; 42]; 2]; 5],
        br: [[[[u16; 5]; 21]; 2]; 5],
    }
}

#[derive(Clone, Copy)]
pub struct Cdfs {
    pub m: Modes,
    pub c: Coefs,
}

impl Cdfs {
    pub fn new(q: i32) -> Box<Cdfs> {
        let mut c = Box::new(Cdfs { m: Modes::ZERO, c: Coefs::ZERO });
        c.m.load(&mut INIT[..MODES].chunks_exact(2));
        c.coefs(q);
        c
    }

    /// Riporta i coefficienti ai valori di partenza del quantizzatore.
    pub fn coefs(&mut self, q: i32) {
        let i = (q > 20) as usize + (q > 60) as usize + (q > 120) as usize;
        self.c.load(&mut INIT[MODES + i * COEFS..][..COEFS].chunks_exact(2));
    }

    pub fn rest(&mut self) {
        self.m.rest();
        self.c.rest();
    }
}

/// Decodificatore aritmetico. La finestra tiene i bit negati, il primo in cima.
pub struct Sym<'a> {
    d: &'a [u8],
    pos: usize,
    dif: u64,
    rng: u32,
    /// Bit pronti oltre i 16 in uso.
    cnt: i32,
    /// Bit inventati oltre la fine dei dati.
    pad: u32,
    adapt: bool,
}

impl<'a> Sym<'a> {
    pub fn new(d: &'a [u8], adapt: bool) -> Self {
        let mut s = Sym { d, pos: 0, dif: (1 << 63) - 1, rng: 0x8000, cnt: -15, pad: 0, adapt };
        s.refill();
        s
    }

    /// Il flusso ha chiesto molto più di quel che c'era.
    pub fn over(&self) -> bool {
        self.pad as i32 - self.cnt.max(0) > 64
    }

    #[inline(never)]
    fn refill(&mut self) {
        let mut c = 40 - self.cnt;
        while c >= 0 {
            match self.d.get(self.pos) {
                Some(&b) => self.dif ^= (b as u64) << c,
                None => self.pad += 8,
            }
            self.pos += 1;
            c -= 8;
        }
        self.cnt = 40 - c;
    }

    #[inline(always)]
    fn renorm(&mut self, dif: u64, rng: u32) {
        let d = rng.leading_zeros() - 16;
        self.dif = ((dif + 1) << d).wrapping_sub(1);
        self.rng = rng << d;
        self.cnt -= d as i32;
        if self.cnt < 0 {
            self.refill();
        }
    }

    #[inline(always)]
    fn raw(&mut self, c: &[u16], n: usize) -> usize {
        let (x, r) = ((self.dif >> 48) as u32, self.rng >> 8);
        let (mut u, mut v, mut i) = (self.rng, 0, 0);
        while i < n {
            v = ((r * (c[i] >> 6) as u32) >> 1) + 4 * (n - 1 - i) as u32;
            if x >= v {
                break;
            }
            u = v;
            i += 1;
        }
        self.renorm(self.dif - ((v as u64) << 48), u - v);
        i.min(n - 1)
    }

    /// Simbolo fra `n`; `c[n]` è il contatore.
    #[inline(always)]
    pub fn symn(&mut self, c: &mut [u16], n: usize) -> usize {
        let c = &mut c[..n + 1];
        let s = self.raw(c, n);
        if self.adapt {
            let k = c[n];
            let rate = 4 + (k >> 4) + (n > 3) as u16;
            for (i, v) in c[..n - 1].iter_mut().enumerate() {
                if i < s {
                    *v += (32768 - *v) >> rate;
                } else {
                    *v -= *v >> rate;
                }
            }
            c[n] = k + (k < 32) as u16;
        }
        s
    }

    #[inline(always)]
    pub fn sym<const K: usize>(&mut self, c: &mut [u16; K]) -> usize {
        self.symn(c, K - 1)
    }

    #[inline(always)]
    pub fn flag(&mut self, c: &mut [u16; 3]) -> bool {
        self.symn(c, 2) != 0
    }

    /// Vero con probabilità `p` su 32768, senza adattamento.
    pub fn chance(&mut self, p: u16) -> bool {
        self.raw(&[p, 0], 2) != 0
    }

    #[inline(always)]
    pub fn bit(&mut self) -> u32 {
        let v = ((self.rng >> 8) << 7) + 4;
        let w = (v as u64) << 48;
        if self.dif >= w {
            self.renorm(self.dif - w, self.rng - v);
            0
        } else {
            self.renorm(self.dif, v);
            1
        }
    }

    pub fn lit(&mut self, n: u32) -> u32 {
        (0..n).fold(0, |v, _| v << 1 | self.bit())
    }

    /// Valore uniforme in `0..n`.
    pub fn ns(&mut self, n: u32) -> u32 {
        let w = 32 - n.leading_zeros();
        let m = (1 << w) - n;
        let v = self.lit(w - 1);
        if v < m {
            v
        } else {
            (v << 1) - m + self.bit()
        }
    }
}
