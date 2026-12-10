//! ACPI minimo: tabelle, spegnimento (S5) e riavvio. RSDP dal loader Multiboot2 (0x648, anche
//! con UEFI) o cercata nell'area del BIOS (0xE0000-0xFFFFF).
use crate::io::{inw, outb, outw};

fn rd(a: usize, n: usize) -> &'static [u8] {
    unsafe { core::slice::from_raw_parts(a as *const u8, n) }
}
fn u32at(a: usize) -> usize {
    u32::from_le_bytes(rd(a, 4).try_into().unwrap()) as usize
}

/// Tabella ACPI `sig` (indirizzo fisico, mappato 1:1).
pub fn table(sig: &[u8; 4]) -> Option<usize> {
    let from_loader = (rd(0x640, 4) == b"RSDP" && rd(0x648, 8) == b"RSD PTR ").then_some(0x648);
    let rsdp = from_loader.or_else(|| (0xE0000..0x100000).step_by(16).find(|a| rd(*a, 8) == b"RSD PTR "))?;
    let xsdt = u64::from_le_bytes(rd(rsdp + 24, 8).try_into().ok()?) as usize;
    let (t, w) = if rd(rsdp + 15, 1)[0] >= 2 && xsdt != 0 { (xsdt, 8) } else { (u32at(rsdp + 16), 4) };
    (t + 36..t + u32at(t + 4)).step_by(w).map(|e| if w == 8 { u32at(e) | u32at(e + 4) << 32 } else { u32at(e) }).find(|h| rd(*h, 4) == sig)
}

/// SLP_TYPa e SLP_TYPb dal pacchetto `_S5_` del DSDT (AML: Name, Package, due interi).
fn s5(dsdt: usize) -> Option<(u16, u16)> {
    let d = rd(dsdt, u32at(dsdt + 4));
    let mut p = d.windows(4).position(|w| w == b"_S5_")? + 4;
    if d.get(p)? != &0x12 {
        return None;
    }
    p += 1 + (d[p + 1] >> 6) as usize + 1 + 1; // PackageOp, PkgLength, NumElements
    let mut int = || {
        p += (d[p] == 0x0A) as usize; // BytePrefix
        p += 1;
        d[p - 1] as u16
    };
    Some((int(), int()))
}

/// Spegne la macchina (stato S5). Torna solo se ACPI manca o rifiuta.
pub fn poweroff() {
    let Some(f) = table(b"FACP") else { return };
    let (pm1a, pm1b) = (u32at(f + 64) as u16, u32at(f + 68) as u16);
    let Some((a, b)) = s5(u32at(f + 40)) else { return };
    unsafe {
        let (smi, on) = (u32at(f + 48) as u16, rd(f + 52, 1)[0]);
        if inw(pm1a) & 1 == 0 && smi != 0 {
            outb(smi, on); // passa da SMM ad ACPI (SCI_EN)
            for _ in 0..1_000_000 {
                if inw(pm1a) & 1 != 0 {
                    break;
                }
            }
        }
        outw(pm1a, a << 10 | 1 << 13);
        if pm1b != 0 {
            outw(pm1b, b << 10 | 1 << 13);
        }
    }
    for _ in 0..100_000_000 {
        core::hint::spin_loop(); // la macchina si spegne mentre aspettiamo
    }
}

/// Riavvio: reset del chipset (0xCF9), poi controller della tastiera.
pub fn reboot() {
    unsafe {
        outb(0xCF9, 0x06);
        outb(0x64, 0xFE);
    }
}
