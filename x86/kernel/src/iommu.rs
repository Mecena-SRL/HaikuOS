//! IOMMU Intel VT-d: il DMA di ogni dispositivo vede solo la memoria che il monolite gli dà.
//!
//! - Dominio di base (id 1): identità su 0..4 GB per tutti i bus e dispositivi, così nulla si rompe.
//! - `isolate`: un dispositivo passa a un dominio proprio, con un buco dove non deve scrivere.
//! - Guasti letti dai registri di guasto (`take_fault`).
//! Formati in `haiku_mk::vtd`. Attivo solo con la feature `iommu` finché non è provato su hardware
//! vero (**da verificare**: RMRR del firmware, dispositivi dietro ponti PCIe).

use haiku_mk::vtd::{self, Pages, R, W};

use crate::mem;

const GB4: u64 = 4 << 30;
const GCMD: usize = 0x18;
const GSTS: usize = 0x1C;
const RTADDR: usize = 0x20;
const CCMD: usize = 0x28;
const FSTS: usize = 0x34;
const TE: u32 = 1 << 31;
const SRTP: u32 = 1 << 30;

struct Phys;

impl Pages for Phys {
    fn alloc(&mut self) -> Option<u64> {
        let pa = mem::alloc_pages(0)?;
        // SAFETY: pagina fisica appena presa, mappata in identità.
        unsafe { core::ptr::write_bytes(pa as *mut u8, 0, 4096) };
        Some(pa)
    }
    fn table(&mut self, pa: u64) -> &mut [u64; 512] {
        // SAFETY: solo pagine date da `alloc`, mappate in identità.
        unsafe { &mut *(pa as *mut [u64; 512]) }
    }
}

struct Unit {
    base: usize,
    levels: u8,
    big: bool,
    fro: usize,
    nfr: usize,
    iotlb: usize,
    root: u64,
    /// Tabella di contesto condivisa da tutti i bus: dominio di base.
    ctx: u64,
}

static mut UNIT: Option<Unit> = None;

fn r32(b: usize, o: usize) -> u32 {
    unsafe { core::ptr::read_volatile((b + o) as *const u32) }
}
fn r64(b: usize, o: usize) -> u64 {
    unsafe { core::ptr::read_volatile((b + o) as *const u64) }
}
fn w32(b: usize, o: usize, v: u32) {
    unsafe { core::ptr::write_volatile((b + o) as *mut u32, v) }
}
fn w64(b: usize, o: usize, v: u64) {
    unsafe { core::ptr::write_volatile((b + o) as *mut u64, v) }
}

fn wait(mut ok: impl FnMut() -> bool) -> bool {
    (0..1_000_000).any(|_| ok())
}

/// Le tabelle devono arrivare in memoria prima che l'IOMMU le legga (se non è coerente).
fn flush(pa: u64) {
    for l in (0..4096).step_by(64) {
        unsafe { core::arch::asm!("clflush [{}]", in(reg) pa + l, options(nostack)) };
    }
    unsafe { core::arch::asm!("mfence", options(nostack)) };
}

/// Tabella ACPI `sig` dalla RSDP nell'area del BIOS.
fn acpi(sig: &[u8; 4]) -> Option<usize> {
    let rd = |a: usize, n: usize| unsafe { core::slice::from_raw_parts(a as *const u8, n) };
    let rsdp = (0xE0000..0x100000).step_by(16).find(|a| rd(*a, 8) == b"RSD PTR ")?;
    let (xsdt, rsdt) = (u64::from_le_bytes(rd(rsdp + 24, 8).try_into().ok()?), u32::from_le_bytes(rd(rsdp + 16, 4).try_into().ok()?));
    let (t, w) = if rd(rsdp + 15, 1)[0] >= 2 && xsdt != 0 { (xsdt as usize, 8) } else { (rsdt as usize, 4) };
    let len = u32::from_le_bytes(rd(t + 4, 4).try_into().ok()?) as usize;
    (t + 36..t + len).step_by(w).map(|e| {
        let b = rd(e, w);
        if w == 8 { u64::from_le_bytes(b.try_into().unwrap()) as usize } else { u32::from_le_bytes(b.try_into().unwrap()) as usize }
    }).find(|h| rd(*h, 4) == sig)
}

/// Comando globale: imposta `bit` (insieme a quelli già attivi) e attende lo stato.
fn gcmd(b: usize, bit: u32) -> bool {
    let keep = r32(b, GSTS) & (TE | 1 << 26 | 1 << 25 | 1 << 23); // TE, QIE, IRE, CFI
    w32(b, GCMD, keep | bit);
    wait(|| r32(b, GSTS) & bit != 0)
}

/// Invalida cache di contesto e IOTLB (globale).
fn invalidate(u: &Unit) -> bool {
    w64(u.base, CCMD, 1 << 63 | 1 << 61);
    let c = wait(|| r64(u.base, CCMD) >> 63 == 0);
    w64(u.base, u.iotlb, 1 << 63 | 1 << 60);
    c && wait(|| r64(u.base, u.iotlb) >> 63 == 0)
}

/// Accende la traduzione con il dominio di base. `false` = nessuna IOMMU (o non utilizzabile).
pub fn init() -> bool {
    let Some(dmar) = acpi(b"DMAR") else { return false };
    // DRHD (tipo 0) dopo l'intestazione di 48 byte: indirizzo dei registri a +8.
    let base = unsafe { core::ptr::read_unaligned((dmar + 48 + 8) as *const u64) } as usize;
    let (cap, ecap) = (r64(base, 0x8), r64(base, 0x10));
    let sagaw = (cap >> 8) & 0x1F;
    let levels = if sagaw & 4 != 0 { 4 } else if sagaw & 2 != 0 { 3 } else { return false };
    let mut p = Phys;
    let (Some(root), Some(ctx), Some(slpt)) = (p.alloc(), p.alloc(), p.alloc()) else { return false };
    let big = (cap >> 34) & 1 != 0;
    if vtd::map(&mut p, slpt, levels, 0, GB4, R | W, big).is_none() {
        return false;
    }
    let e = vtd::context_entry(slpt, levels, 1);
    for f in 0..256 {
        p.table(ctx)[2 * f..2 * f + 2].copy_from_slice(&e);
    }
    for bus in 0..256 {
        p.table(root)[2 * bus..2 * bus + 2].copy_from_slice(&vtd::root_entry(ctx));
    }
    flush_tree(&mut p, slpt, levels);
    flush(ctx);
    flush(root);
    let u = Unit {
        base,
        levels,
        big,
        fro: ((cap >> 24) & 0x3FF) as usize * 16,
        nfr: ((cap >> 40) & 0xFF) as usize + 1,
        iotlb: ((ecap >> 8) & 0x3FF) as usize * 16 + 8,
        root,
        ctx,
    };
    w64(base, RTADDR, root);
    if !gcmd(base, SRTP) || !invalidate(&u) || !gcmd(base, TE) {
        return false;
    }
    unsafe { UNIT = Some(u) };
    true
}

fn flush_tree(p: &mut Phys, t: u64, lvl: u8) {
    if lvl > 1 {
        for i in 0..512 {
            let e = p.table(t)[i];
            if e & 3 != 0 && e & (1 << 7) == 0 {
                flush_tree(p, e & 0x000F_FFFF_FFFF_F000, lvl - 1);
            }
        }
    }
    flush(t);
}

fn unit() -> Option<&'static mut Unit> {
    unsafe { (*core::ptr::addr_of_mut!(UNIT)).as_mut() }
}

/// Dominio proprio per bus 0, `dev`.`func`: identità 0..4 GB tranne `[hole, hole + len)`.
/// Con `hole_len == 0` il bus 0 torna al dominio di base.
pub fn isolate(dev: u8, func: u8, hole: u64, hole_len: u64) -> bool {
    let Some(u) = unit() else { return false };
    let mut p = Phys;
    if hole_len == 0 {
        p.table(u.root)[0..2].copy_from_slice(&vtd::root_entry(u.ctx));
        flush(u.root);
        return invalidate(u);
    }
    // Le tabelle del dominio precedente restano (poche pagine): **da verificare** il riuso.
    let Some(ctx) = p.alloc() else { return false };
    *p.table(ctx) = *p.table(u.ctx);
    {
        let Some(slpt) = p.alloc() else { return false };
        let ok = vtd::map(&mut p, slpt, u.levels, 0, hole, R | W, u.big).is_some()
            && vtd::map(&mut p, slpt, u.levels, hole + hole_len, GB4, R | W, u.big).is_some();
        if !ok {
            return false;
        }
        let f = (dev as usize) << 3 | func as usize;
        p.table(ctx)[2 * f..2 * f + 2].copy_from_slice(&vtd::context_entry(slpt, u.levels, 2));
        flush_tree(&mut p, slpt, u.levels);
    }
    flush(ctx);
    p.table(u.root)[0..2].copy_from_slice(&vtd::root_entry(ctx));
    flush(u.root);
    invalidate(u)
}

/// Primo guasto registrato (bus:dev.fn, motivo, indirizzo, scrittura), poi lo cancella.
pub fn take_fault() -> Option<(u16, u8, u64, bool)> {
    let u = unit()?;
    for i in 0..u.nfr {
        let o = u.fro + 16 * i;
        if let Some(f) = vtd::fault(r64(u.base, o), r64(u.base, o + 8)) {
            w64(u.base, o + 8, 1 << 63); // F: scrivere 1 lo spegne
            w32(u.base, FSTS, r32(u.base, FSTS));
            return Some(f);
        }
    }
    None
}
