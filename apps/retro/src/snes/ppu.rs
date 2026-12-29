//! La grafica del SNES, una riga per volta: modi 0-7, figure, finestre, somma dei colori.
//! Mancano lo scorrimento per casella (modi 2, 4, 6), l'interlacciato e il colore diretto;
//! i modi ad alta risoluzione mostrano un punto sì e uno no.
use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;

/// Un punto di uno strato: colore (indice della tavolozza) e profondità; z = 0 è trasparente.
#[derive(Clone, Copy, Default)]
struct Px {
    color: u8,
    z: u8,
}

const OBJ: usize = 4;
const BACK: usize = 5;

pub struct Ppu {
    reg: [u8; 64],
    vram: Box<[u8]>,
    cgram: [u16; 256],
    oam: [u8; 544],
    oam_addr: u16,
    oam_latch: u8,
    vaddr: u16,
    vbuffer: u16,
    cg_addr: u16,
    cg_latch: u8,
    /// Scorrimento di BG1-4: orizzontale e verticale.
    scroll: [[u16; 2]; 4],
    ofs_latch: u8,
    h_latch: u8,
    /// Mode 7: A, B, C, D, centro X e Y, scorrimento X e Y.
    m7: [i16; 8],
    m7_latch: u8,
    fixed: u16,
    pub vcount: u16,
    pub hcount: u16,
    h_high: bool,
    v_high: bool,
    pub screen: Vec<u32>,
}

impl Default for Ppu {
    fn default() -> Ppu {
        let mut reg = [0; 64];
        reg[0] = 0x80;
        Ppu {
            reg,
            vram: vec![0; 0x1_0000].into_boxed_slice(),
            cgram: [0; 256],
            oam: [0; 544],
            oam_addr: 0,
            oam_latch: 0,
            vaddr: 0,
            vbuffer: 0,
            cg_addr: 0,
            cg_latch: 0,
            scroll: [[0; 2]; 4],
            ofs_latch: 0,
            h_latch: 0,
            m7: [0; 8],
            m7_latch: 0,
            fixed: 0,
            vcount: 0,
            hcount: 0,
            h_high: false,
            v_high: false,
            screen: vec![0xff00_0000; 256 * 224],
        }
    }
}

impl Ppu {
    fn step(&self) -> u16 {
        [1, 32, 128, 128][(self.reg[0x15] & 3) as usize]
    }
    /// L'indirizzo in VRAM dopo la rotazione dei bit chiesta da VMAIN.
    fn vram_at(&self) -> usize {
        let a = self.vaddr;
        let r = match self.reg[0x15] >> 2 & 3 {
            0 => a,
            1 => a & 0xff00 | (a & 0x001f) << 3 | (a >> 5 & 7),
            2 => a & 0xfe00 | (a & 0x003f) << 3 | (a >> 6 & 7),
            _ => a & 0xfc00 | (a & 0x007f) << 3 | (a >> 7 & 7),
        };
        (r as usize & 0x7fff) * 2
    }
    fn prefetch(&mut self) {
        let a = self.vram_at();
        self.vbuffer = u16::from_le_bytes([self.vram[a], self.vram[a + 1]]);
    }

    /// Scrittura su 0x2100 + `r`.
    pub fn write(&mut self, r: u8, v: u8) {
        let r = r as usize & 63;
        match r {
            0x02 | 0x03 => {
                self.reg[r] = v;
                self.oam_addr = ((self.reg[2] as u16) | (self.reg[3] as u16 & 1) << 8) * 2;
                return;
            }
            0x04 => {
                let a = self.oam_addr as usize;
                if a >= 512 {
                    self.oam[512 + (a & 31)] = v;
                } else if a & 1 == 0 {
                    self.oam_latch = v;
                } else {
                    self.oam[a - 1] = self.oam_latch;
                    self.oam[a] = v;
                }
                self.oam_addr = (self.oam_addr + 1) & 0x3ff;
                return;
            }
            0x0d..=0x14 => {
                let (bg, vert) = ((r - 0x0d) / 2, (r - 0x0d) & 1);
                self.scroll[bg][vert] = if vert == 0 {
                    (v as u16) << 8 | (self.ofs_latch & !7) as u16 | (self.h_latch & 7) as u16
                } else {
                    (v as u16) << 8 | self.ofs_latch as u16
                };
                self.ofs_latch = v;
                if vert == 0 {
                    self.h_latch = v;
                }
                if bg == 0 {
                    self.m7[6 + vert] = (((v as u16) << 8 | self.m7_latch as u16) << 3) as i16 >> 3;
                    self.m7_latch = v;
                }
                return;
            }
            0x16 | 0x17 => {
                self.reg[r] = v;
                self.vaddr = u16::from_le_bytes([self.reg[0x16], self.reg[0x17]]);
                self.prefetch();
                return;
            }
            0x18 | 0x19 => {
                let high = r == 0x19;
                let a = self.vram_at() + high as usize;
                self.vram[a] = v;
                if high == (self.reg[0x15] & 0x80 != 0) {
                    self.vaddr = self.vaddr.wrapping_add(self.step());
                }
                return;
            }
            0x1b..=0x20 => {
                let w = (v as u16) << 8 | self.m7_latch as u16;
                self.m7_latch = v;
                self.m7[r - 0x1b] = if r >= 0x1f { (w << 3) as i16 >> 3 } else { w as i16 };
            }
            0x21 => {
                self.cg_addr = v as u16 * 2;
                return;
            }
            0x22 => {
                if self.cg_addr & 1 == 0 {
                    self.cg_latch = v;
                } else {
                    self.cgram[(self.cg_addr >> 1) as usize] = u16::from_le_bytes([self.cg_latch, v]) & 0x7fff;
                }
                self.cg_addr = (self.cg_addr + 1) & 0x1ff;
                return;
            }
            0x32 => {
                let c = v as u16 & 31;
                for k in 0..3 {
                    if v & (0x20 << k) != 0 {
                        self.fixed = self.fixed & !(31 << (5 * k)) | c << (5 * k);
                    }
                }
            }
            _ => {}
        }
        self.reg[r] = v;
    }

    /// Lettura di 0x2100 + `r`.
    pub fn read(&mut self, r: u8) -> u8 {
        match r & 63 {
            0x34..=0x36 => {
                let p = self.m7[0] as i32 * (self.m7[1] >> 8) as i32;
                (p >> (8 * ((r & 63) - 0x34))) as u8
            }
            0x37 => {
                (self.h_high, self.v_high) = (false, false);
                0
            }
            0x38 => {
                let a = self.oam_addr as usize;
                self.oam_addr = (self.oam_addr + 1) & 0x3ff;
                self.oam[if a >= 512 { 512 + (a & 31) } else { a }]
            }
            x @ (0x39 | 0x3a) => {
                let high = x == 0x3a;
                let v = self.vbuffer.to_le_bytes()[high as usize];
                if high == (self.reg[0x15] & 0x80 != 0) {
                    self.prefetch();
                    self.vaddr = self.vaddr.wrapping_add(self.step());
                }
                v
            }
            0x3b => {
                let v = self.cgram[(self.cg_addr >> 1) as usize].to_le_bytes()[(self.cg_addr & 1) as usize];
                self.cg_addr = (self.cg_addr + 1) & 0x1ff;
                v
            }
            0x3c => {
                self.h_high = !self.h_high;
                self.hcount.to_le_bytes()[!self.h_high as usize]
            }
            0x3d => {
                self.v_high = !self.v_high;
                self.vcount.to_le_bytes()[!self.v_high as usize]
            }
            0x3e => 1,
            0x3f => {
                (self.h_high, self.v_high) = (false, false);
                2
            }
            _ => 0,
        }
    }

    fn word(&self, at: usize) -> u16 {
        u16::from_le_bytes([self.vram[at & 0xfffe], self.vram[at & 0xfffe | 1]])
    }

    /// Il colore del punto `x` di una riga di casella con `bpp` piani a partire da `at`.
    fn dot(&self, at: usize, x: usize, bpp: usize) -> u8 {
        let b = 7 - x;
        let mut c = 0;
        for pair in 0..bpp / 2 {
            let p = (at + pair * 16) & 0xfffe;
            c |= (self.vram[p] >> b & 1) << (pair * 2) | (self.vram[p + 1] >> b & 1) << (pair * 2 + 1);
        }
        c
    }

    fn background(&self, out: &mut [Px; 256], bg: usize, y: usize, bpp: usize, z: [u8; 2]) {
        let mode = self.reg[5] & 7;
        let hires = mode == 5 || mode == 6;
        let tall = self.reg[5] & (0x10 << bg) != 0;
        let (tw, th) = (if tall || hires { 16 } else { 8 }, if tall { 16 } else { 8 });
        let sc = self.reg[7 + bg];
        let map = (sc as usize & 0xfc) << 9;
        let chars = ((self.reg[0x0b + bg / 2] >> (4 * (bg & 1))) as usize & 15) << 13;
        let mosaic = if self.reg[6] & (1 << bg) != 0 { (self.reg[6] >> 4) as usize + 1 } else { 1 };
        let y = y - (y.wrapping_sub(1) % mosaic);
        let sy = (y + self.scroll[bg][1] as usize) & 1023;
        let base = if mode == 0 { bg * 32 } else { 0 };
        let mut cached = (usize::MAX, 0u16);
        for x in 0..256 {
            let mx = x - x % mosaic;
            let sx = if hires { mx * 2 + self.scroll[bg][0] as usize * 2 } else { mx + self.scroll[bg][0] as usize } & 1023;
            let (col, row) = (sx / tw, sy / th);
            let mut at = map + ((row & 31) * 32 + (col & 31)) * 2;
            if col & 32 != 0 && sc & 1 != 0 {
                at += 0x800;
            }
            if row & 32 != 0 && sc & 2 != 0 {
                at += if sc & 1 != 0 { 0x1000 } else { 0x800 };
            }
            if cached.0 != at {
                cached = (at, self.word(at));
            }
            let e = cached.1 as usize;
            let px = if e & 0x4000 != 0 { tw - 1 - sx % tw } else { sx % tw };
            let py = if e & 0x8000 != 0 { th - 1 - sy % th } else { sy % th };
            let tile = (e & 0x3ff) + px / 8 + py / 8 * 16;
            let c = self.dot(chars + (tile & 0x3ff) * 8 * bpp + py % 8 * 2, px % 8, bpp);
            if c != 0 {
                let palette = if bpp == 8 { 0 } else { base + (e >> 10 & 7) * (1 << bpp) };
                out[x] = Px { color: (palette + c as usize) as u8, z: z[e >> 13 & 1] };
            }
        }
    }

    fn mode7(&self, out: &mut [Px; 256], y: usize, z: u8) {
        let [a, b, c, d, cx, cy, hofs, vofs] = self.m7.map(|v| v as i32);
        let sel = self.reg[0x1a];
        let y = if sel & 2 != 0 { 255 - y as i32 } else { y as i32 };
        let clip = |v: i32| if v & 0x2000 != 0 { v | !0x3ff } else { v & 0x3ff };
        let (h, v) = (clip(hofs - cx), clip(vofs - cy) + y);
        for (x, p) in out.iter_mut().enumerate() {
            let x = if sel & 1 != 0 { 255 - x as i32 } else { x as i32 };
            let px = (a * (h + x) + b * v >> 8) + cx;
            let py = (c * (h + x) + d * v >> 8) + cy;
            let outside = (px | py) & !1023 != 0;
            let tile = match sel >> 6 {
                2 if outside => continue,
                3 if outside => 0,
                _ => self.vram[(((py >> 3 & 127) * 128 + (px >> 3 & 127)) * 2) as usize] as i32,
            };
            let color = self.vram[((tile * 64 + (py & 7) * 8 + (px & 7)) * 2 + 1) as usize];
            if color != 0 {
                *p = Px { color, z };
            }
        }
    }

    fn sprites(&self, out: &mut [Px; 256], y: usize, z: [u8; 4]) {
        const SIZES: [[(usize, usize); 2]; 8] = [
            [(8, 8), (16, 16)],
            [(8, 8), (32, 32)],
            [(8, 8), (64, 64)],
            [(16, 16), (32, 32)],
            [(16, 16), (64, 64)],
            [(32, 32), (64, 64)],
            [(16, 32), (32, 64)],
            [(16, 32), (32, 32)],
        ];
        let sel = self.reg[1];
        let base = (sel as usize & 7) << 14;
        let gap = ((sel as usize >> 3 & 3) + 1) << 13;
        let first = if self.reg[3] & 0x80 != 0 { (self.oam_addr >> 2) as usize & 127 } else { 0 };
        let (mut count, mut tiles) = (0, 0);
        for i in 0..128 {
            let n = (first + i) & 127;
            let o = &self.oam[n * 4..n * 4 + 4];
            let high = self.oam[512 + n / 4] >> (n % 4 * 2);
            let (w, h) = SIZES[(sel >> 5) as usize][(high >> 1 & 1) as usize];
            let line = y.wrapping_sub(1).wrapping_sub(o[1] as usize) & 255;
            if line >= h {
                continue;
            }
            let x0 = o[0] as i32 - if high & 1 != 0 { 256 } else { 0 };
            if x0 <= -(w as i32) {
                continue;
            }
            count += 1;
            tiles += w / 8;
            if count > 32 || tiles > 34 {
                break;
            }
            let attr = o[3] as usize;
            let line = if attr & 0x80 != 0 { h - 1 - line } else { line };
            let table = base + if attr & 1 != 0 { gap } else { 0 };
            for dx in 0..w {
                let x = x0 + dx as i32;
                if !(0..256).contains(&x) || out[x as usize].z != 0 {
                    continue;
                }
                let sx = if attr & 0x40 != 0 { w - 1 - dx } else { dx };
                let tile = o[2] as usize;
                let tile = ((tile & 0xf0) + line / 8 * 16) & 0xf0 | (tile + sx / 8) & 15;
                let c = self.dot(table + tile * 32 + line % 8 * 2, sx % 8, 4);
                if c != 0 {
                    out[x as usize] = Px { color: (128 + (attr >> 1 & 7) * 16) as u8 + c, z: z[attr >> 4 & 3] };
                }
            }
        }
    }

    /// Dove la finestra dello strato `layer` (5 = colore) è attiva.
    fn window(&self, layer: usize) -> [bool; 256] {
        let sel = self.reg[0x23 + layer / 2] >> (4 * (layer & 1));
        let logic = if layer < 4 { self.reg[0x2a] >> (2 * layer) } else { self.reg[0x2b] >> (2 * (layer - 4)) } & 3;
        let inside = |x: u8, lo: u8, inv: u8| (x >= self.reg[lo as usize] && x <= self.reg[lo as usize + 1]) != (inv != 0);
        core::array::from_fn(|x| {
            let x = x as u8;
            let a = (sel & 2 != 0).then(|| inside(x, 0x26, sel & 1));
            let b = (sel & 8 != 0).then(|| inside(x, 0x28, sel & 4));
            match (a, b) {
                (Some(a), Some(b)) => [a || b, a && b, a != b, a == b][logic as usize],
                (a, b) => a.or(b).unwrap_or(false),
            }
        })
    }

    /// Disegna la riga `y` (1-224).
    pub fn draw(&mut self, y: usize) {
        if !(1..=224).contains(&y) {
            return;
        }
        let row = (y - 1) * 256;
        let bright = (self.reg[0] & 15) as u32;
        if self.reg[0] & 0x80 != 0 || bright == 0 {
            self.screen[row..row + 256].fill(0xff00_0000);
            return;
        }
        let mode = self.reg[5] & 7;
        let mut layers = [[Px::default(); 256]; 5];
        let used = self.reg[0x2c] | self.reg[0x2d];
        let (objz, bgs): ([u8; 4], &[(usize, [u8; 2])]) = match mode {
            0 => ([3, 6, 9, 12], &[(2, [8, 11]), (2, [7, 10]), (2, [2, 5]), (2, [1, 4])]),
            1 if self.reg[5] & 8 != 0 => ([2, 4, 7, 10], &[(4, [6, 9]), (4, [5, 8]), (2, [1, 11])]),
            1 => ([2, 4, 7, 10], &[(4, [6, 9]), (4, [5, 8]), (2, [1, 3])]),
            2 => ([2, 4, 6, 8], &[(4, [3, 7]), (4, [1, 5])]),
            3 => ([2, 4, 6, 8], &[(8, [3, 7]), (4, [1, 5])]),
            4 => ([2, 4, 6, 8], &[(8, [3, 7]), (2, [1, 5])]),
            5 => ([2, 4, 6, 8], &[(4, [3, 7]), (2, [1, 5])]),
            6 => ([2, 4, 6, 8], &[(4, [3, 7])]),
            _ => ([2, 4, 5, 6], &[]),
        };
        for (i, &(bpp, z)) in bgs.iter().enumerate() {
            if used & (1 << i) != 0 {
                self.background(&mut layers[i], i, y, bpp, z);
            }
        }
        if mode == 7 && used & 1 != 0 {
            self.mode7(&mut layers[0], y, 3);
        }
        if used & 0x10 != 0 {
            self.sprites(&mut layers[OBJ], y, objz);
        }
        // Schermo principale e secondario: il punto più avanti e il suo strato.
        let compose = |ppu: &Ppu, on: u8, masked: u8| -> [(u8, u8); 256] {
            let mut out = [(0u8, BACK as u8); 256];
            let mut depth = [0u8; 256];
            for (l, layer) in layers.iter().enumerate() {
                if on & (1 << l) == 0 {
                    continue;
                }
                let window = (masked & (1 << l) != 0).then(|| ppu.window(l));
                for x in 0..256 {
                    let p = layer[x];
                    if p.z > depth[x] && !window.is_some_and(|w| w[x]) {
                        depth[x] = p.z;
                        out[x] = (p.color, l as u8);
                    }
                }
            }
            out
        };
        let main = compose(self, self.reg[0x2c], self.reg[0x2e]);
        let (sel, math) = (self.reg[0x30], self.reg[0x31]);
        let sub = if sel & 2 != 0 { compose(self, self.reg[0x2d], self.reg[0x2f]) } else { [(0, BACK as u8); 256] };
        let cw = self.window(5);
        let region = |k: u8, inside: bool| match k {
            0 => false,
            1 => !inside,
            2 => inside,
            _ => true,
        };
        for x in 0..256 {
            let (color, layer) = main[x];
            let mut c = if layer as usize == BACK { self.cgram[0] } else { self.cgram[color as usize] };
            let black = region(sel >> 6, cw[x]);
            if black {
                c = 0;
            }
            // Le figure con le prime quattro tavolozze non si sommano.
            let allowed = math & (1 << layer) != 0 && (layer as usize != OBJ || color >= 192);
            if allowed && !region(sel >> 4 & 3, cw[x]) {
                let (other, empty) = match sub[x] {
                    (_, l) if sel & 2 == 0 || l as usize == BACK => (self.fixed, sel & 2 != 0),
                    (i, _) => (self.cgram[i as usize], false),
                };
                let half = math & 0x40 != 0 && !black && !empty;
                let mut r = 0;
                for k in [0, 5, 10] {
                    let (a, b) = ((c >> k & 31) as i32, (other >> k & 31) as i32);
                    let mut v = if math & 0x80 != 0 { a - b } else { a + b };
                    v = v.max(0);
                    if half {
                        v /= 2;
                    }
                    r |= (v.min(31) as u16) << k;
                }
                c = r;
            }
            let level = |k: u16| {
                let v = (c >> k & 31) as u32;
                (v << 3 | v >> 2) * bright / 15
            };
            self.screen[row + x] = 0xff00_0000 | level(0) << 16 | level(5) << 8 | level(10);
        }
    }
}
