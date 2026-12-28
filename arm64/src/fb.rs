//! Schermo: quello lasciato acceso dal firmware (`simple-framebuffer` nel device tree; da UEFI ce lo
//! mette il caricatore), oppure `ramfb` di QEMU (fw_cfg, accesso DMA), che legge la nostra RAM.

use core::ptr::{addr_of, addr_of_mut, read_volatile as rv, write_volatile as wv};

// Misure di ramfb. Profilo tablet (feature `tablet`): 1280x800 orizzontale; altrimenti 640x480.
#[cfg(feature = "tablet")]
const W: usize = 1280;
#[cfg(feature = "tablet")]
const H: usize = 800;
#[cfg(not(feature = "tablet"))]
const W: usize = 640;
#[cfg(not(feature = "tablet"))]
const H: usize = 480;
const FW_CFG_FILE_DIR: u16 = 0x19;
const DMA_SELECT: u32 = 0x08;
const DMA_WRITE: u32 = 0x10;
const DMA_ERROR: u32 = 0x01;
const FOURCC_XRGB8888: u32 = 0x3432_5258; // 'XR24'

static mut PIX: [u32; W * H] = [0; W * H];
/// Accesso DMA di fw_cfg: control, length, address, tutti big endian in memoria.
#[repr(C)]
struct DmaAcc {
    control: u32,
    length: u32,
    address: u64,
}
static mut DMA: DmaAcc = DmaAcc { control: 0, length: 0, address: 0 };
static mut CFG: [u8; 28] = [0; 28];

/// Base di fw_cfg: chi la usa è passato da `init`, che senza si ferma.
fn fwcfg() -> u64 {
    crate::board::get().fwcfg.unwrap_or(0)
}

fn select(sel: u16) {
    unsafe { wv((fwcfg() + 8) as *mut u16, sel.to_be()) }
}

fn read_byte() -> u8 {
    unsafe { rv(fwcfg() as *const u8) }
}

fn read_be32() -> u32 {
    u32::from_be_bytes([read_byte(), read_byte(), read_byte(), read_byte()])
}

/// Trova il selettore di un file di fw_cfg per nome (es. "etc/ramfb").
fn find_file(name: &[u8]) -> Option<u16> {
    select(FW_CFG_FILE_DIR);
    let count = read_be32();
    for _ in 0..count {
        let _size = read_be32();
        let sel = u16::from_be_bytes([read_byte(), read_byte()]);
        let _reserved = [read_byte(), read_byte()];
        let mut n = [0u8; 56];
        for b in n.iter_mut() {
            *b = read_byte();
        }
        if n.starts_with(name) && n[name.len()] == 0 {
            return Some(sel);
        }
    }
    None
}

/// Scrive `cfg` nel file fw_cfg `sel` con accesso DMA; ritorna false se fw_cfg segnala errore.
fn dma_write(sel: u16, cfg: &[u8]) -> bool {
    unsafe {
        let d = addr_of_mut!(DMA);
        wv(addr_of_mut!((*d).control), ((sel as u32) << 16 | DMA_SELECT | DMA_WRITE).to_be());
        wv(addr_of_mut!((*d).length), (cfg.len() as u32).to_be());
        wv(addr_of_mut!((*d).address), (cfg.as_ptr() as u64).to_be());
        wv((fwcfg() + 0x10) as *mut u64, (addr_of!(DMA) as u64).to_be());
        loop {
            let c = u32::from_be(rv(addr_of!((*d).control)));
            if c & DMA_ERROR != 0 {
                return false;
            }
            if c == 0 {
                return true;
            }
        }
    }
}

/// Lo schermo in uso: punti XRGB8888, a righe di `stride` punti.
#[derive(Clone, Copy)]
struct Screen {
    at: *mut u32,
    w: usize,
    h: usize,
    stride: usize,
    /// Il firmware vuole rosso e blu scambiati.
    rgb: bool,
}
static mut SCREEN: Screen = Screen { at: core::ptr::null_mut(), w: W, h: H, stride: W, rgb: false };

fn screen() -> Screen {
    // SAFETY: scritto una volta da `init`; solo il core di avvio disegna.
    unsafe { *addr_of!(SCREEN) }
}

/// Larghezza e altezza.
pub fn size() -> (usize, usize) {
    (screen().w, screen().h)
}

/// Attiva lo schermo: quello che il firmware ha lasciato acceso, se no ramfb. Dice quale; `None` se
/// non ce n'è.
pub fn init() -> Option<&'static str> {
    let b = crate::board::get();
    let (s, name) = match b.screen {
        Some(s) => (Screen { at: s.base as *mut u32, w: s.w as usize, h: s.h as usize, stride: s.stride as usize / 4, rgb: s.rgb }, "schermo del firmware"),
        None if b.fwcfg.is_some() && ramfb() => (Screen { at: addr_of_mut!(PIX) as *mut u32, ..screen() }, "ramfb"),
        None => return None,
    };
    // SAFETY: un core solo disegna, e non ha ancora cominciato.
    unsafe { *addr_of_mut!(SCREEN) = s };
    Some(name)
}

fn ramfb() -> bool {
    let Some(sel) = find_file(b"etc/ramfb") else { return false };
    let addr = addr_of!(PIX) as u64;
    let fields: [u32; 5] = [FOURCC_XRGB8888, 0, W as u32, H as u32, (W * 4) as u32];
    unsafe {
        let c = addr_of_mut!(CFG) as *mut u8;
        for (i, b) in addr.to_be_bytes().iter().enumerate() {
            wv(c.add(i), *b);
        }
        for (k, f) in fields.iter().enumerate() {
            for (i, b) in f.to_be_bytes().iter().enumerate() {
                wv(c.add(8 + 4 * k + i), *b);
            }
        }
        let cfg = core::slice::from_raw_parts(addr_of!(CFG) as *const u8, 28);
        dma_write(sel, cfg)
    }
}

/// Il punto (x, y), dentro lo schermo.
fn put(s: &Screen, x: usize, y: usize, c: u32) {
    let c = if s.rgb { c.swap_bytes() >> 8 } else { c };
    // SAFETY: chi chiama ha ritagliato allo schermo, mappato da `mmu::enable` (o è `PIX`).
    unsafe { wv(s.at.add(y * s.stride + x), c) }
}

/// Copia il rettangolo (x, y, w, h) da `px`, un'immagine grande quanto lo schermo.
#[cfg(feature = "desk")]
pub fn show(px: &[u32], (x, y, w, h): (usize, usize, usize, usize)) {
    let s = screen();
    let (right, end) = ((x + w).min(s.w), (y + h).min(s.h));
    for y in y..end {
        let row = &px[y * s.w..][..s.w];
        if s.rgb {
            (x..right).for_each(|x| put(&s, x, y, row[x]));
        } else if x < right {
            // SAFETY: riga ritagliata allo schermo; `px` è altra memoria.
            unsafe { s.at.add(y * s.stride + x).copy_from_nonoverlapping(row[x..right].as_ptr(), right - x) };
        }
    }
}

pub fn fill(color: u32) {
    let s = screen();
    (0..s.h).for_each(|y| (0..s.w).for_each(|x| put(&s, x, y, color)));
}

/// Un quadrato di 16 px centrato sul punto (x, y), ritagliato allo schermo.
pub fn dot(x: i32, y: i32, color: u32) {
    let s = screen();
    for py in (y - 8).max(0)..(y + 8).min(s.h as i32) {
        for px in (x - 8).max(0)..(x + 8).min(s.w as i32) {
            put(&s, px as usize, py as usize, color);
        }
    }
}
