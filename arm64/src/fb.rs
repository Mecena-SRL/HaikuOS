//! Schermo su QEMU virt: framebuffer XRGB8888 consegnato a QEMU con `ramfb` (fw_cfg, accesso DMA).
//! Il kernel disegna nella RAM; QEMU legge quella memoria come schermo. Identità 1:1 con la RAM.

use core::ptr::{addr_of, addr_of_mut, read_volatile as rv, write_volatile as wv};

// Profilo tablet (feature `tablet`): 1280x800 orizzontale; altrimenti 640x480.
#[cfg(feature = "tablet")]
pub const W: usize = 1280;
#[cfg(feature = "tablet")]
pub const H: usize = 800;
#[cfg(not(feature = "tablet"))]
pub const W: usize = 640;
#[cfg(not(feature = "tablet"))]
pub const H: usize = 480;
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

/// Attiva lo schermo: indica a QEMU dove sta il framebuffer. Ritorna false se ramfb manca.
pub fn init() -> bool {
    crate::board::get().fwcfg.is_some_and(|_| ramfb())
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

/// Tutti i pixel dello schermo (XRGB8888), per chi disegna da sé (la scrivania).
#[cfg(feature = "desk")]
pub fn pixels() -> &'static mut [u32] {
    // SAFETY: PIX è una regione statica usata solo dal core di avvio; QEMU la legge come schermo.
    unsafe { core::slice::from_raw_parts_mut(addr_of_mut!(PIX) as *mut u32, W * H) }
}

pub fn fill(color: u32) {
    unsafe {
        let p = addr_of_mut!(PIX) as *mut u32;
        for i in 0..W * H {
            wv(p.add(i), color);
        }
    }
}

/// Un quadrato di 16 px centrato sul punto (x, y), ritagliato allo schermo.
pub fn dot(x: i32, y: i32, color: u32) {
    unsafe {
        let p = addr_of_mut!(PIX) as *mut u32;
        for dy in -8..8 {
            for dx in -8..8 {
                let (px, py) = (x + dx, y + dy);
                if px >= 0 && py >= 0 && (px as usize) < W && (py as usize) < H {
                    wv(p.add(py as usize * W + px as usize), color);
                }
            }
        }
    }
}
