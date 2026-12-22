//! Framebuffer lineare RGB (da GRUB/Multiboot2 o da stage2), salvato a 0x600.
//! Modi fino a 3840×2160 a 32 bit (scelti da stage2). Formati: 15, 16, 24 e 32 bit con canali letti dal firmware.
//! Il sistema grafico lavora a 320×240 logici: ogni pixel logico diventa 2×2 (bibbia §9).
use haiku_gui::layout::Rect;
use haiku_gui::render::Canvas;
use haiku_gui::icons;
use haiku_gui::palette::ACCENTS;
use haiku_gui::Tok;

// Il font 3×5 è quello del GBA (solo maiuscole, puro core).
#[path = "../../../gba/src/font.rs"]
mod font;

const INFO: usize = 0x600;
const MAGIC: u32 = 0x5642_4531;

/// Temi di colore: stessi quattro token (T0..T3) con valori diversi. Tema 0 è il riferimento (bibbia §3).
/// Da verificare la leggibilità dei temi 1 e 2.
pub const THEMES: [[u32; 4]; 3] = [
    [0x08_10_31, 0xFF_FF_FF, 0xFF_84_00, 0x00_A5_FF],
    [0x0B_2E_1C, 0xF2_F7_F2, 0x7F_D1_7F, 0x2E_8B_57],
    [0x1E_1E_1E, 0xEE_EE_EE, 0xFF_B0_00, 0x5A_5A_5A],
];

/// Buffer di lavoro in RAM (32 bit per pixel): ogni quadro si disegna qui e poi si copia tutto insieme.
pub const BACK: usize = 0x0400_0000;
/// Copia massima del buffer di lavoro: 3840×2160×4 byte (4K, circa 32 MB, da 0x0400_0000 a ~0x0610_0000).
pub const BACK_MAX: usize = 3840 * 2160 * 4;

pub struct Fb {
    base: usize,
    back: usize,
    pitch: usize,
    bpp: usize,
    pub w: i32,
    pub h: i32,
    /// Pixel fisico per pixel logico: circa 640 colonne logiche su qualsiasi schermo.
    pub scale: i32,
    /// Canali: [rpos, rsize, gpos, gsize, bpos, bsize] (come li scrive il loader).
    rgb: [u8; 6],
}

/// Legge la configurazione grafica; None se non c'è un modo RGB valido (si resta sul testo).
pub fn init() -> Option<Fb> {
    unsafe {
        let rd = |o: usize| core::ptr::read_volatile((INFO + o) as *const u32);
        let rb = |o: usize| core::ptr::read_volatile((INFO + o) as *const u8);
        if rd(0) != MAGIC || rb(0x22) != 1 {
            return None;
        }
        let w = rd(12) as i32;
        let h = rd(16) as i32;
        let (pitch, bpp) = (rd(20) as usize, rd(24) as usize);
        let rgb = [rb(0x1C), rb(0x1D), rb(0x1E), rb(0x1F), rb(0x20), rb(0x21)];
        // Canali validi (1..=8 bit, dentro il pixel) e riga almeno larga quanto i pixel.
        let ok_ch = |p: u8, s: u8| (1..=8).contains(&s) && p as usize + s as usize <= bpp;
        if w <= 0 || h <= 0 || (w as usize) * (h as usize) * 4 > BACK_MAX
            || !matches!(bpp, 15 | 16 | 24 | 32) || pitch < w as usize * ((bpp + 7) / 8)
            || !ok_ch(rgb[0], rgb[1]) || !ok_ch(rgb[2], rgb[3]) || !ok_ch(rgb[4], rgb[5])
        {
            return None;
        }
        Some(Fb {
            base: ((rd(0x24) as u64) << 32 | rd(8) as u64) as usize,
            back: BACK,
            w,
            h,
            pitch,
            bpp,
            scale: scale_for(w),
            rgb,
        })
    }
}

/// Zona fisica del framebuffer (base, byte), per mapparla in `paging::map_fb`.
pub fn span() -> Option<(u64, u64)> {
    init().filter(|f| f.base != 0).map(|f| (f.base as u64, (f.pitch * f.h as usize) as u64))
}

/// Zona da mappare per lo schermo: tutta la VRAM se la scheda ne dichiara la misura (serve alla
/// memoria unificata), se no solo la parte visibile.
pub fn map_span() -> Option<(u64, u64)> {
    let (b, n) = span()?;
    Some((b, n.max(vram_kb().map_or(0, |k| (k as u64) << 10))))
}

/// VRAM che lo schermo non usa: (indirizzo, byte). `None` se la scheda non dice quanta ne ha.
pub fn spare_vram() -> Option<(u64, u64)> {
    let ((b, n), total) = (span()?, (vram_kb()? as u64) << 10);
    let from = n.next_multiple_of(2 << 20);
    (total > from).then(|| (b + from, total - from))
}

impl Fb {
    /// Schermo senza VRAM (solo virtio-gpu): si disegna nel buffer di lavoro e il driver lo manda
    /// all'host. 32 bit, canali standard.
    pub fn gpu_only(w: i32, h: i32) -> Option<Fb> {
        let ok = w > 0 && h > 0 && (w as usize) * (h as usize) * 4 <= BACK_MAX;
        ok.then(|| Fb { base: 0, back: BACK, pitch: w as usize * 4, bpp: 32, w, h, scale: scale_for(w), rgb: [16, 8, 8, 8, 0, 8] })
    }

    /// C'è una VRAM VBE dove copiare (falso per lo schermo solo virtio-gpu).
    pub fn has_vram(&self) -> bool {
        self.base != 0
    }
}

/// Converte un colore 0xRRGGBB nel formato del pixel (canali ridotti alla dimensione reale).
fn pack(rgb: &[u8; 6], c: u32) -> u32 {
    let ch = |v: u32, pos: u8, size: u8| ((v & 0xFF) >> (8 - size)) << pos;
    ch(c >> 16, rgb[0], rgb[1]) | ch(c >> 8, rgb[2], rgb[3]) | ch(c, rgb[4], rgb[5])
}

/// Scala intera: larghezza logica vicina a 640 (1024→2, 1280→2, 1920→3, 640→1).
pub fn scale_for(w: i32) -> i32 {
    ((w + 320) / 640).max(1)
}

impl Fb {
    /// Canvas logico: w/scale × h/scale, pixel fisici moltiplicati per scale.
    pub fn canvas(&self, theme: usize) -> Scaled<'_> {
        Scaled { fb: self, s: self.scale, lw: self.w / self.scale, lh: self.h / self.scale, pal: &THEMES[theme] }
    }

    /// Canvas a pixel fisici (scala 1): per i giochi che si impaginano da soli (carte napoletane).
    pub fn canvas_px(&self, theme: usize) -> Scaled<'_> {
        Scaled { fb: self, s: 1, lw: self.w, lh: self.h, pal: &THEMES[theme] }
    }

    /// Stesso schermo, ma il disegno va in una superficie fuori schermo di `w`×`h` pixel a
    /// `addr` (32 bit, passo = larghezza): per il compositore (`comp.rs`). Non va mai copiata
    /// sulla scheda con `flush`.
    pub fn offscreen(&self, addr: usize, w: i32, h: i32) -> Fb {
        Fb { base: 0, back: addr, pitch: w as usize * 4, bpp: 32, w, h, scale: self.scale, rgb: self.rgb }
    }

    /// Indirizzo del buffer di lavoro.
    pub fn back_addr(&self) -> usize {
        self.back
    }

    /// Buffer di lavoro a piena risoluzione (u32 per pixel, passo = larghezza).
    pub fn back_px(&self) -> &mut [u32] {
        // virtio-gpu può ancora leggere l'ultimo flush: si aspetta prima di ridisegnare.
        if self.back == BACK {
            crate::gpus::sync();
        }
        // SAFETY: area di lavoro riservata al framebuffer, w*h pixel da 32 bit.
        unsafe { core::slice::from_raw_parts_mut(self.back as *mut u32, self.w as usize * self.h as usize) }
    }

    pub fn bpp(&self) -> usize {
        self.bpp
    }

    pub fn pitch(&self) -> usize {
        self.pitch
    }

    fn put(&self, x: i32, y: i32, c: u32) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return;
        }
        let p = self.back + (y as usize * self.w as usize + x as usize) * 4;
        unsafe { core::ptr::write_volatile(p as *mut u32, c) }
    }

    /// Mescola il colore `c` sul pixel esistente con copertura `a` (antialiasing dei vettoriali).
    fn mix(&self, x: i32, y: i32, a: u8, c: u32) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return;
        }
        let p = (self.back + (y as usize * self.w as usize + x as usize) * 4) as *mut u32;
        let old = unsafe { core::ptr::read_volatile(p) };
        let a = a as u32;
        let ch = |sh: u32| {
            let (o, n) = ((old >> sh) & 0xFF, (c >> sh) & 0xFF);
            (o * (255 - a) + n * a) / 255
        };
        let out = (ch(16) << 16) | (ch(8) << 8) | ch(0);
        unsafe { core::ptr::write_volatile(p, out) }
    }

    /// Riempie un rettangolo fisico (ritagliato) nel buffer di lavoro, riga per riga.
    fn span(&self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        let x0 = x.max(0);
        let x1 = (x + w).min(self.w);
        if x0 >= x1 {
            return;
        }
        for py in y.max(0)..(y + h).min(self.h) {
            let p = (self.back + (py as usize * self.w as usize + x0 as usize) * 4) as *mut u32;
            // Buffer di lavoro in RAM (non MMIO): variante scelta dal profilo macchina.
            crate::profile::fill(unsafe { core::slice::from_raw_parts_mut(p, (x1 - x0) as usize) }, c)
        }
    }

    /// Mostra solo il rettangolo (x, y, w, h) del buffer di lavoro: virtio-gpu se attivo, poi il
    /// motore di copia NVIDIA, altrimenti copia la CPU nella VRAM VBE.
    pub fn flush_rect(&self, x: i32, y: i32, w: i32, h: i32) {
        if self.back == BACK && crate::gpus::flush(x, y, w, h) || self.nv_rect(x, y, w, h) {
            return;
        }
        self.vram_rect(x, y, w, h);
    }

    /// Rettangolo copiato dal motore di copia NVIDIA (`nvgpu`), se lo schermo GOP sta su quella
    /// scheda: la CPU non tocca i pixel. Falso = copia la CPU.
    fn nv_rect(&self, x: i32, y: i32, w: i32, h: i32) -> bool {
        let Some(off) = crate::nvgpu::screen() else { return false };
        let (x0, x1) = (x.clamp(0, self.w) as usize, (x + w).clamp(0, self.w) as usize);
        let (y0, y1) = (y.clamp(0, self.h) as usize, (y + h).clamp(0, self.h) as usize);
        if x0 >= x1 || y0 >= y1 {
            return true;
        }
        if self.back != BACK || !self.std32() {
            return false;
        }
        let (fw, p, line) = (self.w as usize * 4, self.pitch, (x1 - x0) * 4);
        let (src, dst) = ((BACK + y0 * fw + x0 * 4) as u64, off + (y0 * p + x0 * 4) as u64);
        if line == fw && fw == p {
            crate::nvgpu::copy(src, dst, (line * (y1 - y0)) as u32)
        } else {
            crate::nvgpu::copy_rect(src, fw as u32, dst, p as u32, line as u32, (y1 - y0) as u32)
        }
    }

    /// Copia il rettangolo nella VRAM VBE.
    pub fn vram_rect(&self, x: i32, y: i32, w: i32, h: i32) {
        let x0 = x.clamp(0, self.w) as usize;
        let x1 = (x + w).clamp(0, self.w) as usize;
        let y0 = y.clamp(0, self.h) as usize;
        let y1 = (y + h).clamp(0, self.h) as usize;
        if x0 >= x1 || y0 >= y1 || self.base == 0 {
            return;
        }
        let fw = self.w as usize;
        let nb = (self.bpp + 7) / 8;
        let std32 = self.bpp == 32 && self.rgb == [16, 8, 8, 8, 0, 8];
        unsafe {
            for yy in y0..y1 {
                let src = (self.back + (yy * fw + x0) * 4) as *const u32;
                let dst = self.base + yy * self.pitch + x0 * nb;
                if std32 {
                    core::ptr::copy_nonoverlapping(src, dst as *mut u32, x1 - x0);
                    continue;
                }
                for x in 0..x1 - x0 {
                    let v = pack(&self.rgb, core::ptr::read_volatile(src.add(x)));
                    let p = dst + x * nb;
                    for i in 0..nb {
                        core::ptr::write_volatile((p + i) as *mut u8, (v >> (8 * i)) as u8);
                    }
                }
            }
        }
    }

    /// Formato a 32 bit con canali standard (B, G, R): si copia senza conversione.
    pub fn std32(&self) -> bool {
        self.bpp == 32 && self.rgb == [16, 8, 8, 8, 0, 8]
    }

    /// Copia il buffer di lavoro sulla scheda video in un solo passo (niente sfarfallio).
    /// La variante di copia la sceglie il profilo macchina, che riceve il costo misurato.
    pub fn flush(&self) {
        if self.back == BACK && crate::gpus::flush(0, 0, self.w, self.h) || self.nv_rect(0, 0, self.w, self.h) {
            return;
        }
        match crate::profile::blit_pick() {
            Some(v) => {
                let t0 = crate::timer::cycles();
                self.flush_with(v);
                crate::profile::blit_report(v, crate::timer::cycles() - t0);
            }
            None => self.flush_with(0),
        }
    }

    /// Copia con una variante precisa di `blit` (vedi profile.rs). Solo il formato 32 bit
    /// standard usa le varianti; gli altri formati convertono pixel per pixel.
    pub fn flush_with(&self, v: u8) {
        self.flush_rows(v, self.h as usize);
    }

    /// Copia solo le prime `rows` righe (calibrazione su una striscia dello schermo).
    pub fn flush_rows(&self, v: u8, rows: usize) {
        let (w, h) = (self.w as usize, (self.h as usize).min(rows));
        if self.base == 0 {
            return;
        }
        let nb = (self.bpp + 7) / 8;
        let std32 = self.std32();
        unsafe {
            for y in 0..h {
                let src = (self.back + y * w * 4) as *const u32;
                let dst = self.base + y * self.pitch;
                if std32 {
                    crate::profile::blit_row(v, dst as *mut u32, src, w);
                    continue;
                }
                for x in 0..w {
                    let v = pack(&self.rgb, core::ptr::read_volatile(src.add(x)));
                    let p = dst + x * nb;
                    for i in 0..nb {
                        core::ptr::write_volatile((p + i) as *mut u8, (v >> (8 * i)) as u8);
                    }
                }
            }
        }
    }

    /// Verifica una copia: prima, ultima e riga centrale della scheda uguali al buffer di lavoro.
    pub fn rows_match(&self, rows: usize) -> bool {
        let (w, h) = (self.w as usize, (self.h as usize).min(rows));
        if self.base == 0 {
            return false;
        }
        [0, h / 2, h.saturating_sub(1)].iter().all(|&y| (0..w).all(|x| unsafe {
            let a = core::ptr::read_volatile((self.back as *const u32).add(y * w + x));
            let b = core::ptr::read_volatile(((self.base + y * self.pitch) as *const u32).add(x));
            a == b
        }))
    }
}

pub struct Scaled<'a> {
    fb: &'a Fb,
    /// Pixel fisici per pixel logico (di solito `fb.scale`; 1 per i giochi a piena risoluzione).
    s: i32,
    lw: i32,
    lh: i32,
    pal: &'a [u32; 4],
}

/// Colore di un token: T0..T3 dal tema, `A(k)` accento fisso a 32 bit.
fn col(pal: &[u32; 4], t: Tok) -> u32 {
    match t {
        Tok::T0 => pal[0],
        Tok::T1 => pal[1],
        Tok::T2 => pal[2],
        Tok::T3 => pal[3],
        Tok::A(k) => ACCENTS[k as usize % ACCENTS.len()],
    }
}

/// Angolo smussato: un pixel del piatto (lato k, raggio r) è dentro se non cade fuori dal cerchio d'angolo.
fn inside_plate(px: i32, py: i32, k: i32, r: i32) -> bool {
    let d = |v: i32| if v < r { r - 1 - v } else if v >= k - r { v - (k - r) } else { 0 };
    let (dx, dy) = (d(px), d(py));
    dx * dx + dy * dy < r * r
}

impl<'a> Scaled<'a> {
    fn block(&self, x: i32, y: i32, c: u32) {
        for dy in 0..self.s {
            for dx in 0..self.s {
                self.fb.put(x * self.s + dx, y * self.s + dy, c);
            }
        }
    }

}

impl<'a> Canvas for Scaled<'a> {
    fn rounded(&self) -> bool {
        true
    }

    /// Backend antialiasato: vfont e angoli usano `blend`.
    fn smooth(&self) -> bool {
        true
    }

    /// Pixel logico con copertura `a`, mescolato sul buffer (ogni pixel logico è `scale`×`scale`).
    fn blend(&mut self, x: i32, y: i32, a: u8, t: Tok) {
        let c = col(self.pal, t);
        let s = self.s;
        for dy in 0..s {
            for dx in 0..s {
                self.fb.mix(x * s + dx, y * s + dy, a, c);
            }
        }
    }

    /// Rettangolo con angoli di raggio `radius` (logici), bordi antialiasati a due livelli.
    fn rect_rounded(&mut self, r: Rect, radius: i32, t: Tok) {
        let rad = radius.clamp(0, r.w.min(r.h) / 2);
        if rad == 0 {
            return self.fill(r, t);
        }
        // Corpo pieno (le fasce tra gli angoli), poi i quattro angoli pixel per pixel.
        self.fill(Rect::new(r.x, r.y + rad, r.w, r.h - 2 * rad), t);
        self.fill(Rect::new(r.x + rad, r.y, r.w - 2 * rad, rad), t);
        self.fill(Rect::new(r.x + rad, r.y + r.h - rad, r.w - 2 * rad, rad), t);
        let (rr, r2, ri2) = (rad * rad, rad * rad, (rad - 1) * (rad - 1));
        for j in 0..rad {
            for i in 0..rad {
                // Centro del cerchio d'angolo; distanza al quadrato del centro del pixel (×4).
                let (cx, cy) = (rad * 2 - 1, rad * 2 - 1);
                let (dx, dy) = (2 * i + 1 - cx, 2 * j + 1 - cy);
                let d2 = (dx * dx + dy * dy) / 4;
                let a = if d2 <= ri2 { 255 } else if d2 <= r2 { 128 } else { 0 };
                let _ = rr;
                if a == 0 {
                    continue;
                }
                for (px, py) in [
                    (r.x + i, r.y + j),
                    (r.x + r.w - 1 - i, r.y + j),
                    (r.x + i, r.y + r.h - 1 - j),
                    (r.x + r.w - 1 - i, r.y + r.h - 1 - j),
                ] {
                    self.blend(px, py, a as u8, t);
                }
            }
        }
    }

    fn rich(&self) -> bool {
        true
    }

    /// Icona vera: piatto colorato con angoli smussati, poi i segni dell'icona (32 px per cella 16 logica).
    /// Con cella 8×8 (titoli) la scala è 16 px. Coordinate dei segni: griglia 32, scalate su `k`.
    fn icon(&mut self, cell: Rect, label: &str, app: u8) {
        let k = cell.w * self.s;
        let (ox, oy) = (cell.x * self.s, cell.y * self.s);
        let r = k / 8;
        let plate = col(self.pal, Tok::A(app));
        for py in 0..k {
            for px in 0..k {
                if inside_plate(px, py, k, r) {
                    self.fb.put(ox + px, oy + py, plate);
                }
            }
        }
        for &(x, y, w, h, t) in icons::art(label) {
            let (x0, x1) = (x * k / 32, ((x + w) * k / 32).max(x * k / 32 + 1));
            let (y0, y1) = (y * k / 32, ((y + h) * k / 32).max(y * k / 32 + 1));
            self.fb.span(ox + x0, oy + y0, x1 - x0, y1 - y0, col(self.pal, t));
        }
    }

    /// Riempimento a span: ogni riga logica è una sola scrittura contigua nel buffer (vettorizzata da LLVM).
    fn fill(&mut self, r: Rect, t: Tok) {
        let c = col(self.pal, t);
        let s = self.s;
        let (x0, x1) = (r.x.max(0), (r.x + r.w).min(self.lw));
        if x0 >= x1 {
            return;
        }
        for y in r.y.max(0)..(r.y + r.h).min(self.lh) {
            self.fb.span(x0 * s, y * s, (x1 - x0) * s, s, c);
        }
    }

    fn text(&mut self, x: i32, y: i32, s: &str, t: Tok) {
        let c = col(self.pal, t);
        for (i, &ch) in s.as_bytes().iter().enumerate() {
            let g = font::glyph(ch);
            for (row, bits) in g.iter().enumerate() {
                for col in 0..font::GLYPH_W {
                    if bits & (1 << (font::GLYPH_W - 1 - col)) != 0 {
                        let px = x + (i * font::ADVANCE + col) as i32;
                        let py = y + row as i32;
                        if px >= 0 && py >= 0 && px < self.lw && py < self.lh {
                            self.block(px, py, c);
                        }
                    }
                }
            }
        }
    }
}

/// VRAM della scheda in KB, letta dal registro Bochs/QEMU (`VBE_DISPI_INDEX_VIDEO_MEMORY_64K`).
/// `None` se la scheda non è compatibile (hardware vero: da leggere dal BAR, **da verificare**).
pub fn vram_kb() -> Option<u32> {
    use crate::io::{inw, outw};
    // SAFETY: porte VBE DISPI, solo lettura di registri di identità e memoria.
    unsafe {
        outw(0x1CE, 0);
        if inw(0x1CF) & 0xFFF0 != 0xB0C0 {
            return None;
        }
        outw(0x1CE, 0x0A);
        let n = inw(0x1CF) as u32;
        (n > 0).then_some(n * 64)
    }
}
