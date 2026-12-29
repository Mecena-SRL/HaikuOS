// Enumerazione PCI (bus 0 e i bus dietro i bridge) via porte di configurazione legacy 0xCF8/0xCFC. Lo stesso
// file serve al kernel ARM64, dove la configurazione è in memoria (`arm64/src/ecam.rs`).
// Serve a rilevare le schede prima di caricare i driver: nessuna lista di modelli.
use haiku_profile::hw::pci as pcid;

#[cfg(target_arch = "aarch64")]
pub use crate::ecam::{read, write};
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
pub use ports::{read, write};
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
use crate::console;
use core::sync::atomic::{AtomicU64, Ordering};

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
mod ports {
    use crate::io::{inl, outl};

    const ADDR: u16 = 0xCF8;
    const DATA: u16 = 0xCFC;

    pub fn read(bus: u8, dev: u8, func: u8, reg: u8) -> u32 {
        let addr = 0x8000_0000u32
            | (bus as u32) << 16
            | (dev as u32 & 0x1F) << 11
            | (func as u32 & 0x7) << 8
            | (reg as u32 & 0xFC);
        unsafe {
            outl(ADDR, addr);
            inl(DATA)
        }
    }

    /// Scrive un registro di configurazione (32 bit).
    pub fn write(bus: u8, dev: u8, func: u8, reg: u8, val: u32) {
        let addr = 0x8000_0000u32 | (bus as u32) << 16 | (dev as u32 & 0x1F) << 11 | (func as u32 & 0x7) << 8 | (reg as u32 & 0xFC);
        unsafe {
            outl(ADDR, addr);
            outl(DATA, val);
        }
    }
}

/// Fa rispondere il dispositivo ai suoi indirizzi di memoria, e gli lascia toccare la RAM.
pub fn wake(d: Dev) {
    write(d.bus, d.dev, d.func, 0x04, read(d.bus, d.dev, d.func, 0x04) & 0xFFFF | 0x6);
}

/// Riaccende il dispositivo se il firmware l'ha lasciato in risparmio (D3): stato D0 nella capacità 1.
#[cfg(target_arch = "x86_64")]
pub fn d0(d: Dev) {
    let rd = |r| read(d.bus, d.dev, d.func, r);
    if rd(4) >> 16 & 0x10 == 0 {
        return;
    }
    let mut at = rd(0x34) as u8 & 0xFC;
    for _ in 0..48 {
        if at < 0x40 {
            return;
        }
        let head = rd(at);
        if head as u8 == 1 {
            let pm = rd(at + 4);
            if pm & 3 != 0 {
                // Lo stato PME (bit 15) si cancella scrivendolo: non toccarlo.
                write(d.bus, d.dev, d.func, at + 4, pm & 0xFFFF & !0x8003);
                crate::blkdev::wait_until(10_000, || false);
            }
            return;
        }
        at = (head >> 8) as u8 & 0xFC;
    }
}

/// Un dispositivo trovato: classe e sottoclasse PCI (es. 0x01/0x06 = AHCI).
#[derive(Clone, Copy)]
pub struct Dev {
    pub bus: u8,
    pub dev: u8,
    pub func: u8,
    pub vendor: u16,
    pub class: u8,
    pub sub: u8,
    pub prog_if: u8,
}

/// Le sei BAR e il comando.
const KEEP: [u8; 7] = [0x10, 0x14, 0x18, 0x1C, 0x20, 0x24, 4];
pub type Kept = [u32; 7];

/// Ciò che S3 cancella: comando e indirizzi.
pub fn save(d: Dev) -> Kept {
    KEEP.map(|r| read(d.bus, d.dev, d.func, r))
}

pub fn restore(d: Dev, mut r: Kept) {
    // Prima gli indirizzi, poi il comando che li accende. I bit alti sono stato: scriverli lo cancella.
    r[6] &= 0xFFFF;
    for (reg, v) in KEEP.into_iter().zip(r) {
        write(d.bus, d.dev, d.func, reg, v);
    }
}

/// Scansiona il bus 0 e, dietro ogni bridge, il bus secondario (NVMe, USB Thunderbolt e schede
/// sui PC veri non stanno sul bus 0). Chiama `f` per ogni funzione presente.
pub fn scan(mut f: impl FnMut(Dev)) {
    let mut seen = [0u64; 4];
    scan_bus(0, &mut seen, &mut f);
}

/// Bus dietro le porte hotplug (`pcie.rs`): ciò che arriva lì non è dei driver di avvio, che gli
/// darebbero memoria di sistema. Chi cerca le sue schede non li vede.
static EXTERNAL: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

pub fn set_external(first: u8, last: u8) {
    for b in first..=last {
        EXTERNAL[b as usize / 64].fetch_or(1 << (b % 64), Ordering::Relaxed);
    }
}

fn external(bus: u8) -> bool {
    // Nella prova il dock è già attaccato all'avvio: i driver di avvio non devono prenderlo.
    EXTERNAL[bus as usize / 64].load(Ordering::Relaxed) & 1 << (bus % 64) != 0 || cfg!(feature = "pcie-test") && bus > 0
}

fn scan_bus(bus: u8, seen: &mut [u64; 4], f: &mut impl FnMut(Dev)) {
    if seen[bus as usize / 64] & 1 << (bus % 64) != 0 {
        return;
    }
    seen[bus as usize / 64] |= 1 << (bus % 64);
    if external(bus) {
        return;
    }
    for dev in 0..32u8 {
        if read(bus, dev, 0, 0) & 0xFFFF == 0xFFFF {
            continue;
        }
        let multi = (read(bus, dev, 0, 0x0C) >> 16) & 0x80 != 0;
        for func in 0..if multi { 8 } else { 1 } {
            let id = read(bus, dev, func, 0);
            if id & 0xFFFF == 0xFFFF {
                continue;
            }
            let cls = read(bus, dev, func, 0x08);
            let d = Dev { bus, dev, func, vendor: (id & 0xFFFF) as u16, class: (cls >> 24) as u8, sub: (cls >> 16) as u8, prog_if: (cls >> 8) as u8 };
            f(d);
            // Bridge PCI-PCI (intestazione tipo 1): bus secondario nel byte 1 del registro 0x18.
            if (read(bus, dev, func, 0x0C) >> 16) & 0x7F == 1 {
                let sec = (read(bus, dev, func, 0x18) >> 8) as u8;
                if sec > bus {
                    scan_bus(sec, seen, f);
                }
            }
        }
    }
}

/// Una BAR di memoria: indirizzo e byte. Per misurarla la scheda smette un momento di rispondere.
pub fn bar(d: Dev, n: u8) -> (u64, u64) {
    let reg = 0x10 + 4 * n;
    let rd = |r| read(d.bus, d.dev, d.func, r);
    let wr = |r, v| write(d.bus, d.dev, d.func, r, v);
    let (cmd, lo) = (rd(0x04), rd(reg));
    let hi = pcid::bar_is_64(lo).then(|| rd(reg + 4));
    wr(0x04, cmd & !3);
    let probe = |r, old| {
        wr(r, !0);
        let v = rd(r);
        wr(r, old);
        v
    };
    let len = pcid::bar_size(probe(reg, lo), hi.map(|h| probe(reg + 4, h)));
    wr(0x04, cmd);
    ((hi.unwrap_or(0) as u64) << 32 | (lo & !0xF) as u64, len)
}

/// Chi serve il dispositivo secondo la mappa `hwdb` (docs/driver-sources.md), per il log di avvio. Vuoto per i
/// pezzi della scheda madre che non vogliono un driver.
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
fn served(d: Dev) -> alloc::string::String {
    use haiku_hwdb::{lookup, Id, Pci, State, ENTRIES};
    let device = (read(d.bus, d.dev, d.func, 0) >> 16) as u16;
    let id = Id { pci: Some(Pci { vendor: d.vendor, device, class: d.class, sub: d.sub, prog: d.prog_if }), ..Id::default() };
    let mut hit = [&ENTRIES[0]; 4];
    let n = lookup(&id, &mut hit);
    let known = &hit[..n];
    let what = match (known.iter().find(|e| e.state != State::Planned), known.first()) {
        (Some(e), _) if e.state == State::Done => alloc::format!(": {}", e.driver),
        (Some(e), _) => alloc::format!(": {}, mai provato su hardware vero", e.driver),
        (None, Some(e)) => alloc::format!(": manca il driver {}", e.driver),
        // Bridge, memoria, sensori: 05, 06, 08, 11.
        _ if matches!(d.class, 0x05 | 0x06 | 0x08 | 0x11) => return alloc::string::String::new(),
        _ => ": nessun driver nella mappa".into(),
    };
    alloc::format!(" {:04x}:{:04x}{}", d.vendor, device, what)
}

/// Nome leggibile della classe, solo per il log di avvio.
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
pub fn class_name(d: Dev) -> &'static str {
    match (d.class, d.sub, d.prog_if) {
        (0x01, 0x06, _) => "SATA AHCI",
        (0x01, 0x08, 0x02) => "NVMe",
        (0x01, 0x01, _) => "IDE",
        (0x02, _, _) => "rete",
        (0x03, _, _) => "video",
        (0x04, 0x03, _) => "audio HDA",
        (0x06, 0x04, _) => "bridge PCI",
        (0x08, 0x05, _) => "lettore SD",
        (0x0C, 0x03, 0x30) => "USB xHCI",
        _ => "altro",
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
pub fn report() -> u32 {
    let mut n = 0;
    scan(|d| {
        n += 1;
        console::puts("[pci] ");
        console::puts(class_name(d));
        console::puts(&served(d));
        console::puts("\n");
    });
    n
}
