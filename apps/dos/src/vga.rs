//! La scheda VGA: registri, i quattro piani di memoria e il disegno dell'immagine.
//! Modi: testo 80×25, 13h a 256 colori (e le sue varianti «mode X»), quelli a 16 colori e a 4 colori; e i VESA a
//! 256, 65 mila e 16 milioni di colori, a finestre o con la memoria tutta in fila a `LFB`.
use alloc::vec::Vec;

static FONT: &[u8; 4096] = include_bytes!("font.bin"); // CP437 8×16, da JetBrains Mono (OFL)

/// I 16 colori di sempre, in sestine di bit (0-63).
pub(crate) const BASE: [[u8; 3]; 16] = [
    [0, 0, 0], [0, 0, 42], [0, 42, 0], [0, 42, 42], [42, 0, 0], [42, 0, 42], [42, 21, 0], [42, 42, 42],
    [21, 21, 21], [21, 21, 63], [21, 63, 21], [21, 63, 63], [63, 21, 21], [63, 21, 63], [63, 63, 21], [63, 63, 63],
];

/// Dove sta la memoria video tutta in fila (indirizzo fisico).
pub const LFB: u32 = 0xe000_0000;
/// I modi VESA che ci sono: numero, larghezza, altezza, bit per punto.
pub const VESA: [(u16, u16, u16, u8); 12] = [(0x100, 640, 400, 8), (0x101, 640, 480, 8), (0x103, 800, 600, 8), (0x114, 800, 600, 16), (0x111, 640, 480, 16), (0x112, 640, 480, 32), (0x12f, 640, 480, 24),
    (0x115, 800, 600, 32), (0x105, 1024, 768, 8), (0x117, 1024, 768, 16), (0x118, 1024, 768, 32), (0x107, 1280, 1024, 8)];

#[derive(Default)]
pub struct Svga {
    /// Il modo VESA acceso, o zero.
    pub mode: u16,
    pub mem: Vec<u8>,
    /// Quale pezzo da 64 KiB si vede in A0000.
    pub bank: u16,
    /// Da che byte comincia l'immagine.
    pub start: usize,
    pub pitch: usize,
}

pub struct Vga {
    pub svga: Svga,
    pub mode: u8,
    /// Piani di 64 KiB uno dopo l'altro.
    mem: Vec<u8>,
    latch: [u8; 4],
    seq: [u8; 8],
    gc: [u8; 16],
    pub(crate) crtc: [u8; 32],
    attr: [u8; 32],
    attr_index: Option<u8>,
    pub(crate) dac: [u8; 768],
    seq_i: u8,
    gc_i: u8,
    crtc_i: u8,
    dac_at: usize,
}

impl Vga {
    pub fn new() -> Vga {
        Vga {
            svga: Svga::default(), mode: 3, mem: alloc::vec![0; 4 << 16], latch: [0; 4], seq: [0; 8], gc: [0; 16], crtc: [0; 32],
            attr: [0; 32], attr_index: None, dac: [0; 768], seq_i: 0, gc_i: 0, crtc_i: 0, dac_at: 0,
        }
    }
    /// Mette i registri come li lascia il BIOS per il modo chiesto.
    pub(crate) fn set_mode(&mut self, mode: u8, clear: bool) {
        self.mode = mode;
        self.svga = Svga::default();
        if clear { self.mem.fill(0); }
        self.seq = [3, 1, 0x0f, 0, if mode == 0x13 { 0x0e } else { 6 }, 0, 0, 0];
        self.gc = [0; 16];
        self.gc[8] = 0xff;
        self.crtc = [0; 32];
        self.crtc[0x13] = match mode { 0x0d => 20, _ => 40 };
        self.attr = [0; 32];
        // Palette: 256 colori in 13h (16 di base, grigi, poi tinte), negli altri i 16 di base.
        for i in 0..256usize {
            let c = if i < 16 || mode != 0x13 {
                BASE[i & 15]
            } else if i < 32 {
                [((i - 16) * 4) as u8; 3]
            } else {
                let k = i - 32;
                [(k / 36 % 6 * 12) as u8, (k / 6 % 6 * 12) as u8, (k % 6 * 12) as u8]
            };
            self.dac[i * 3..i * 3 + 3].copy_from_slice(&c);
        }
        for i in 0..16 { self.attr[i] = i as u8; }
        if matches!(mode, 4 | 5) { for (i, c) in [0, 11, 13, 15].into_iter().enumerate() { self.attr[i] = c; } }
    }
    /// Accende un modo VESA. Falso se non c'è.
    pub(crate) fn set_vesa(&mut self, mode: u16, clear: bool) -> bool {
        let Some(&(_, w, h, bpp)) = VESA.iter().find(|m| m.0 == mode) else { return false };
        self.set_mode(0x13, false);
        let pitch = w as usize * bpp as usize / 8;
        let mut mem = core::mem::take(&mut self.svga.mem);
        // Due pagine per chi le scambia, nei modi a 256 colori.
        mem.resize(pitch * h as usize * if bpp == 8 { 2 } else { 1 }, 0);
        if clear { mem.fill(0); }
        self.svga = Svga { mode, mem, bank: 0, start: 0, pitch };
        true
    }
    fn chain4(&self) -> bool { self.seq[4] & 8 != 0 }

    pub fn read(&mut self, a: usize) -> u8 {
        if self.svga.mode != 0 { return self.svga.mem.get(self.svga.bank as usize * 0x10000 + a).copied().unwrap_or(0xff); }
        if self.chain4() { return self.mem[(a & 3) << 16 | (a & 0xfffc)]; }
        for p in 0..4 { self.latch[p] = self.mem[p << 16 | a]; }
        if self.gc[5] & 8 != 0 {
            // Modo di lettura 1: quali punti hanno il colore cercato.
            return (0..4).fold(0xff, |r, p| {
                if self.gc[7] >> p & 1 == 0 { return r; }
                r & !(self.latch[p] ^ if self.gc[2] >> p & 1 != 0 { 0xff } else { 0 })
            });
        }
        self.latch[(self.gc[4] & 3) as usize]
    }
    pub fn write(&mut self, a: usize, v: u8) {
        if self.svga.mode != 0 {
            if let Some(x) = self.svga.mem.get_mut(self.svga.bank as usize * 0x10000 + a) { *x = v }
            return;
        }
        if self.chain4() {
            if self.seq[2] >> (a & 3) & 1 != 0 { self.mem[(a & 3) << 16 | (a & 0xfffc)] = v; }
            return;
        }
        let gc = self.gc;
        let mode = gc[5] & 3;
        let rot = v.rotate_right((gc[3] & 7) as u32);
        for p in 0..4 {
            if self.seq[2] >> p & 1 == 0 { continue; }
            let bit = |x: u8| if x >> p & 1 != 0 { 0xff } else { 0 };
            let l = self.latch[p];
            let out = if mode == 1 {
                l
            } else {
                let (src, mask) = match mode {
                    0 => (if gc[1] >> p & 1 != 0 { bit(gc[0]) } else { rot }, gc[8]),
                    2 => (bit(v), gc[8]),
                    _ => (bit(gc[0]), gc[8] & rot),
                };
                let x = match gc[3] >> 3 & 3 { 1 => src & l, 2 => src | l, 3 => src ^ l, _ => src };
                x & mask | l & !mask
            };
            self.mem[p << 16 | a] = out;
        }
    }
    pub fn input(&mut self, port: u16, time: u64) -> u8 {
        match port {
            0x3c1 => self.attr[(self.attr_index.unwrap_or(0) & 31) as usize],
            0x3c5 => self.seq[(self.seq_i & 7) as usize],
            0x3c9 => { let v = self.dac[self.dac_at % 768]; self.dac_at += 1; v }
            0x3cf => self.gc[(self.gc_i & 15) as usize],
            0x3d5 => self.crtc[(self.crtc_i & 31) as usize],
            // Stato: ritorno verticale 70 volte al secondo (bit 3) e orizzontale ogni 32 µs (bit 0).
            0x3da => {
                self.attr_index = None;
                let v = if time % 14_286 > 13_200 { 9 } else { 0 };
                v | (time % 32 > 25) as u8
            }
            _ => 0xff,
        }
    }
    pub fn output(&mut self, port: u16, v: u8) {
        match port {
            0x3c0 => match self.attr_index.take() {
                None => self.attr_index = Some(v),
                Some(i) => {
                    self.attr[(i & 31) as usize] = v;
                }
            },
            0x3c4 => self.seq_i = v,
            0x3c5 => self.seq[(self.seq_i & 7) as usize] = v,
            0x3c7 | 0x3c8 => self.dac_at = v as usize * 3,
            0x3c9 => { self.dac[self.dac_at % 768] = v & 63; self.dac_at += 1; }
            0x3ce => self.gc_i = v,
            0x3cf => self.gc[(self.gc_i & 15) as usize] = v,
            0x3d4 => self.crtc_i = v,
            0x3d5 => self.crtc[(self.crtc_i & 31) as usize] = v,
            _ => {}
        }
    }
    fn rgb(&self, i: u8) -> u32 {
        let c = |k: usize| { let v = self.dac[i as usize * 3 + k] as u32; v << 2 | v >> 4 };
        c(0) << 16 | c(1) << 8 | c(2)
    }

    fn vesa_frame(&self) -> (usize, usize, Vec<u32>) {
        let s = &self.svga;
        let &(_, w, h, bpp) = VESA.iter().find(|m| m.0 == s.mode).unwrap_or(&VESA[0]);
        let (w, h, n) = (w as usize, h as usize, bpp as usize / 8);
        let mut px = alloc::vec![0u32; w * h];
        for (y, row) in px.chunks_mut(w).enumerate() {
            let Some(line) = s.mem.get(s.start + y * s.pitch..).and_then(|l| l.get(..w * n)) else { continue };
            for (p, b) in row.iter_mut().zip(line.chunks_exact(n)) {
                *p = match n {
                    1 => self.rgb(b[0]),
                    2 => {
                        let v = u16::from_le_bytes([b[0], b[1]]) as u32;
                        let (r, g, bl) = (v >> 11, v >> 5 & 63, v & 31);
                        (r << 3 | r >> 2) << 16 | (g << 2 | g >> 4) << 8 | bl << 3 | bl >> 2
                    }
                    _ => u32::from_le_bytes([b[0], b[1], b[2], 0]),
                };
            }
        }
        (w, h, px)
    }

    pub fn frame(&self, ram: &[u8], time: u64) -> (usize, usize, Vec<u32>) {
        if self.svga.mode != 0 { return self.vesa_frame(); }
        let start = (self.crtc[0x0c] as usize) << 8 | self.crtc[0x0d] as usize;
        let (w, h) = match self.mode {
            4..=6 | 0x0d | 0x13 => (if self.mode == 6 { 640 } else { 320 }, 200),
            0x0e => (640, 200),
            0x10 => (640, 350),
            0x12 => (640, 480),
            _ => (640, 400),
        };
        let mut px = alloc::vec![0u32; w * h];
        match self.mode {
            0x13 => {
                // «Mode X» può raddoppiare le righe meno volte e arrivare a 240 o 400.
                let h = if !self.chain4() && self.crtc[9] & 0x1f == 0 { 400 } else { h };
                px.resize(w * h, 0);
                let stride = self.crtc[0x13] as usize * 2;
                for (i, p) in px.iter_mut().enumerate() {
                    let (x, y) = (i % w, i / w);
                    let at = if self.chain4() { (start * 4 + i) & 0xffff } else { 0 };
                    let c = if self.chain4() { self.mem[(at & 3) << 16 | (at & 0xfffc)] } else { self.mem[(x & 3) << 16 | ((start + y * stride + x / 4) & 0xffff)] };
                    *p = self.rgb(c);
                }
                return (w, h, px);
            }
            4..=6 => {
                // CGA: due banchi di righe in B8000.
                for (i, p) in px.iter_mut().enumerate() {
                    let (x, y) = (i % w, i / w);
                    let per = if self.mode == 6 { 8 } else { 4 };
                    let byte = ram[0xb8000 + (y & 1) * 0x2000 + y / 2 * 80 + x / per];
                    let bits = 8 / per;
                    let c = byte >> (8 - bits - x % per * bits) & ((1 << bits) - 1);
                    *p = self.rgb(if self.mode == 6 { c * 15 } else { self.attr[c as usize] });
                }
            }
            0x0d | 0x0e | 0x10 | 0x12 => {
                let stride = self.crtc[0x13] as usize * 2;
                for (i, p) in px.iter_mut().enumerate() {
                    let (x, y) = (i % w, i / w);
                    let at = (start + y * stride + x / 8) & 0xffff;
                    let c = (0..4).fold(0, |c, k| c | (self.mem[k << 16 | at] >> (7 - x % 8) & 1) << k);
                    let dac = self.attr[c as usize];
                    *p = self.rgb(dac);
                }
            }
            _ => {
                let blink = time / 250_000 % 2 == 0;
                for cell in 0..2000 {
                    let at = 0xb8000 + ((start + cell) * 2 & 0x7ffe);
                    let (ch, a) = (ram[at] as usize, ram[at + 1]);
                    let cursor = (self.crtc[0x0e] as usize) << 8 | self.crtc[0x0f] as usize;
                    for y in 0..16 {
                        let under = cursor == start + cell && y >= 14 && blink && self.crtc[0x0a] & 0x20 == 0;
                        for x in 0..8 {
                            let on = under || FONT[ch * 16 + y] >> (7 - x) & 1 != 0;
                            px[(cell / 80 * 16 + y) * w + cell % 80 * 8 + x] = self.rgb(if on { a & 15 } else { a >> 4 & 7 });
                        }
                    }
                }
            }
        }
        (w, h, px)
    }

    /// Disegna un carattere nei modi grafici (lo fa il BIOS quando il programma scrive testo).
    pub(crate) fn glyph(&mut self, ram: &mut [u8], ch: u8, col: usize, row: usize, color: u8) {
        for y in 0..8 {
            let bits = FONT[ch as usize * 16 + y * 2] | FONT[ch as usize * 16 + y * 2 + 1];
            for x in 0..8 {
                let c = if bits >> (7 - x) & 1 != 0 { color } else { 0 };
                let (px, py) = (col * 8 + x, row * 8 + y);
                match self.mode {
                    0x13 if px < 320 && py < 200 => { let a = py * 320 + px; self.mem[(a & 3) << 16 | (a & 0xfffc)] = c; }
                    0x0d | 0x0e | 0x10 | 0x12 => {
                        let a = (py * self.crtc[0x13] as usize * 2 + px / 8) & 0xffff;
                        for k in 0..4 {
                            let m = 0x80 >> (px % 8);
                            let v = &mut self.mem[k << 16 | a];
                            *v = if c >> k & 1 != 0 { *v | m } else { *v & !m };
                        }
                    }
                    4 | 5 if px < 320 && py < 200 => {
                        let v = &mut ram[0xb8000 + (py & 1) * 0x2000 + py / 2 * 80 + px / 4];
                        let s = 6 - px % 4 * 2;
                        *v = *v & !(3 << s) | (c & 3) << s;
                    }
                    _ => {}
                }
            }
        }
    }
}
