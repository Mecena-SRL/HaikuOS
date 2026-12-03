//! GPU NVIDIA, passo (a) di docs/gpu-nvidia.md: microkernel `gpu-nvidia`, prova in sola lettura.
//!
//! Trova le schede video NVIDIA sul PCI, legge da BAR0 chip, VRAM, temperatura e firma della
//! VBIOS, e dalla configurazione PCI il collegamento PCIe. Niente clock, niente motori: lo schermo
//! resta sul framebuffer GOP. Registri presi da nouveau (Linux, licenza MIT).

use alloc::format;
use alloc::vec::Vec;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{AtomicU32, Ordering};

use haiku_mk::{Arch, Kind, Manifest};

use crate::blkdev::mapped;
use crate::console::puts;
use crate::{paging, pci};

pub const MANIFEST: Manifest = Manifest {
    name: "gpu-nvidia",
    kind: Kind::Gpu,
    archs: &[Arch::X86_64],
    required: false,
    bytes: 4096,
    queue_depth: 0,
    deps: &[Kind::Memory],
};

/// BAR0 (registri) è di 16 MB fino a Pascal (nouveau mappa tutta la risorsa PRI).
const BAR0_LEN: u64 = 16 << 20;
/// Finestra PROM in BAR0: la ROM della scheda, 1 MB (nouveau `shadowrom.c`).
const PROM: usize = 0x30_0000;
const PROM_LEN: u32 = 0x10_0000;

/// VRAM della prima scheda Pascal provata, in KB (0 = nessuna).
static VRAM_KB: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy)]
struct Bar0(usize);

impl Bar0 {
    fn rd(self, o: usize) -> u32 {
        // SAFETY: `o` < 16 MB, BAR0 mappato non in cache da `probe`.
        unsafe { read_volatile((self.0 + o) as *const u32) }
    }
    fn wr(self, o: usize, v: u32) {
        // SAFETY: come `rd`; usata solo sull'ombra della ROM.
        unsafe { write_volatile((self.0 + o) as *mut u32, v) }
    }
}

fn log(s: &str) {
    puts(s);
    puts("\n");
}

/// Valori 0xbadXXXXX: registro di un'unità spenta o senza clock (**da verificare** su Pascal).
fn bad(v: u32) -> bool {
    v >> 20 == 0xbad
}

/// Nome dei chip Pascal discreti (nouveau `engine/device/base.c`).
fn pascal(chipset: u32) -> Option<&'static str> {
    Some(match chipset {
        0x130 => "GP100",
        0x132 => "GP102",
        0x134 => "GP104",
        0x136 => "GP106",
        0x137 => "GP107",
        0x138 => "GP108",
        _ => return None,
    })
}

/// Famiglia dal chipset (nouveau `nvkm_device_ctor`).
fn family(chipset: u32) -> &'static str {
    match chipset & 0x1f0 {
        0x0c0 | 0x0d0 => "Fermi",
        0x0e0 | 0x0f0 | 0x100 => "Kepler",
        0x110 | 0x120 => "Maxwell",
        0x130 => "Pascal",
        0x140 => "Volta",
        0x160 => "Turing",
        0x170 => "Ampere",
        0x180 => "Hopper",
        0x190 => "Ada",
        0x1a0 | 0x1b0 => "Blackwell",
        _ => "sconosciuta",
    }
}

/// VRAM in MB da 0x100ce0 (nouveau `gp102_fb_vidmem_size`): mantissa << (scala + 20) byte.
fn vram_mb(r: Bar0) -> Result<u32, u32> {
    let d = r.rd(0x10_0ce0);
    let mb = (d >> 4 & 0x3f) << (d & 0xf);
    match (bad(d), d & 1 << 30 != 0) {
        (true, _) => Err(d),
        (_, true) => Ok(mb / 16 * 15),
        _ => Ok(mb),
    }
}

/// Temperatura in °C dal sensore interno 0x020460 (nouveau `gp100_temp_get`): bit 29 = valida.
fn temp_c(r: Bar0) -> Result<u32, u32> {
    let t = r.rd(0x02_0460);
    if bad(t) || t & 1 << 29 == 0 {
        return Err(t);
    }
    Ok((t & 0x1_fff8) >> 8)
}

/// Inizio dell'immagine PCI nella PROM, saltando l'intestazione IFR se c'è (nouveau `nvbios_prom_init`).
fn rom_offset(r: Bar0) -> Result<u32, &'static str> {
    let at = |o: u32| if o <= PROM_LEN - 4 { Ok(r.rd(PROM + o as usize)) } else { Err("IFR: puntatore fuori dalla PROM") };
    if at(0)? != 0x4947_564e {
        return Ok(0); // niente "NVGI": la ROM PCI parte da 0
    }
    let f1 = at(4)?;
    match f1 >> 8 & 0xff {
        1 | 2 => at((f1 >> 16 & 0x7fff) + 4),
        3 => {
            let dir = at(at(8)? & 0xf_ffff)?.saturating_add(4096);
            if at(dir)? != 0x4452_4652 {
                return Err("IFR: directory ROM \"RFRD\" assente");
            }
            at(dir.saturating_add(8))
        }
        _ => Err("IFR: versione sconosciuta"),
    }
}

/// Firma 0x55AA della VBIOS nella PROM; ritorna la misura in KB. Per leggere la PROM va spenta
/// l'ombra della ROM (bit 0 di 0x088050, copia della config PCI 0x50, nouveau `nvkm_pci_rom_shadow`):
/// è l'unica scrittura del driver, e il valore di prima torna subito.
fn vbios_kb(r: Bar0) -> Result<u32, &'static str> {
    let shadow = r.rd(0x08_8050);
    if bad(shadow) {
        return Err("registro ombra ROM non leggibile");
    }
    r.wr(0x08_8050, shadow & !1);
    let head = rom_offset(r).and_then(|o| if o <= PROM_LEN - 4 { Ok(r.rd(PROM + o as usize)) } else { Err("offset ROM oltre 1 MB") });
    r.wr(0x08_8050, shadow);
    match head? {
        // Byte 2: misura della prima immagine in blocchi da 512 byte.
        h if h & 0xffff == 0xaa55 => Ok((h >> 16 & 0xff) / 2),
        _ => Err("firma 0x55AA assente nella PROM"),
    }
}

/// Collegamento PCIe dalla capacità standard 0x10: (gen attuale, linee, gen massima, linee massime).
fn pcie(d: pci::Dev) -> Option<[u32; 4]> {
    let rd = |o: u32| pci::read(d.bus, d.dev, d.func, o as u8);
    if rd(0x04) >> 16 & 0x10 == 0 {
        return None;
    }
    let mut p = rd(0x34) & 0xfc;
    for _ in 0..48 {
        if !(0x40..=0xec).contains(&p) {
            return None;
        }
        let h = rd(p);
        if h & 0xff == 0x10 {
            let (cap, st) = (rd(p + 0x0c), rd(p + 0x10) >> 16);
            return Some([st & 0xf, st >> 4 & 0x3f, cap & 0xf, cap >> 4 & 0x3f]);
        }
        p = h >> 8 & 0xfc;
    }
    None
}

/// Prova una scheda. `true` solo se è un Pascal letto per intero.
fn probe(d: pci::Dev) -> bool {
    let id = pci::read(d.bus, d.dev, d.func, 0) >> 16;
    let at = format!("[nv] {:02x}:{:02x}.{} 10de:{:04x}", d.bus, d.dev, d.func, id);
    let cmd = pci::read(d.bus, d.dev, d.func, 0x04) & 0xffff;
    if cmd & 2 == 0 {
        log(&format!("{}: decodifica memoria spenta (comando PCI {:#06x}), non la accendo", at, cmd));
        return false;
    }
    let raw = pci::read(d.bus, d.dev, d.func, 0x10);
    let hi = if raw & 6 == 4 { pci::read(d.bus, d.dev, d.func, 0x14) } else { 0 };
    let base = (hi as u64) << 32 | (raw & 0xffff_fff0) as u64;
    if raw & 1 != 0 || base == 0 {
        log(&format!("{}: BAR0 non valido ({:#x})", at, raw));
        return false;
    }
    if !mapped(base, BAR0_LEN) && !paging::map_mmio(base, BAR0_LEN) {
        log(&format!("{}: BAR0 {:#x} non mappabile", at, base));
        return false;
    }
    let r = Bar0(base as usize);
    let (boot0, boot1) = (r.rd(0), r.rd(4));
    if boot0 == 0xffff_ffff || boot0 & 0x1f00_0000 == 0 {
        log(&format!("{}: PMC_BOOT_0 {:#010x}, scheda spenta o fuori dal bus", at, boot0));
        return false;
    }
    // PMC_BOOT_1 0x01000001 = registri in big endian (nouveau `nvkm_device_endianness`).
    if boot1 == 0x0100_0001 {
        log(&format!("{}: registri in big endian (PMC_BOOT_1), non li cambio", at));
        return false;
    }
    let chipset = boot0 >> 20 & 0x1ff;
    let link = match pcie(d) {
        Some([g, w, mg, mw]) => format!("PCIe Gen{} x{} (max Gen{} x{})", g, w, mg, mw),
        None => "PCIe: capacita' non trovata".into(),
    };
    log(&format!("{}: PMC_BOOT_0 {:#010x}, chipset {:#x} ({}), rev {:#04x}, {}", at, boot0, chipset, family(chipset), boot0 & 0xff, link));
    let Some(name) = pascal(chipset) else {
        log(&format!("{}: non Pascal, solo identificata", at));
        return false;
    };
    if chipset == 0x130 {
        log(&format!("{}: GP100 (HBM2): VRAM con altri registri, non letta", at));
        return false;
    }
    let vram = vram_mb(r);
    let temp = temp_c(r);
    let rom = vbios_kb(r);
    match vram {
        // Al monolite va la VRAM della prima scheda letta.
        Ok(mb) => _ = VRAM_KB.compare_exchange(0, mb << 10, Ordering::Relaxed, Ordering::Relaxed),
        Err(v) => log(&format!("{}: VRAM non leggibile, 0x100ce0 = {:#010x}", at, v)),
    }
    if let Err(v) = temp {
        log(&format!("{}: temperatura non valida, 0x020460 = {:#010x}", at, v));
    }
    if let Err(e) = rom {
        log(&format!("{}: VBIOS: {}", at, e));
    }
    match (vram, temp, rom) {
        (Ok(mb), Ok(t), Ok(kb)) => {
            log(&format!("[ok] NVIDIA {}: VRAM {} MB, {} C, VBIOS ok ({} KB)", name, mb, t, kb));
            true
        }
        _ => false,
    }
}

/// Prova tutte le schede video NVIDIA (classe PCI 0x03). Senza schede: nessuna riga.
pub fn init() -> bool {
    let mut found = Vec::new();
    pci::scan(|d| {
        if d.vendor == 0x10de && d.class == 0x03 {
            found.push(d);
        }
    });
    found.into_iter().fold(false, |ok, d| probe(d) | ok)
}

/// VRAM della scheda NVIDIA per il registro del monolite, se letta.
pub fn vram_kb() -> Option<u32> {
    Some(VRAM_KB.load(Ordering::Relaxed)).filter(|&k| k > 0)
}
