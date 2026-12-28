//! IOMMU Intel VT-d: il DMA di ogni dispositivo vede solo la memoria che il monolite gli dà.
//!
//! - Dominio di base (id 1): identità su 0..4 GB per tutti i bus e dispositivi, così nulla si rompe.
//! - `isolate`: un dispositivo passa a un dominio proprio, con un buco dove non deve scrivere.
//! - Guasti letti dai registri di guasto (`take_fault`).
//! Formati in `haiku_mk::vtd`. Attivo solo con la feature `iommu` finché non è provato su hardware
//! vero (**da verificare**: RMRR del firmware, dispositivi dietro ponti PCIe).

use haiku_gpu::host::Host;
use haiku_mk::vtd::{self, Pages, R, W};

use crate::gpus::Kern;
use crate::{mem, pci};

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
    Kern.clean(pa as usize, 4096);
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
/// Una seconda chiamata non rifà nulla.
pub fn init() -> bool {
    if unit().is_some() {
        return true;
    }
    let Some(dmar) = crate::acpi::table(b"DMAR") else { return false };
    // DRHD (tipo 0) dopo l'intestazione di 48 byte: indirizzo dei registri a +8.
    accendi(unsafe { core::ptr::read_unaligned((dmar + 48 + 8) as *const u64) } as usize)
}

/// La scheda `bus:dev.func` fa DMA **solo** in `[phys, phys + len)`, in un dominio tutto suo, anche se è
/// interna. Falso: non c'è un'IOMMU che la copra. Accende l'unità giusta se è ancora tutto spento (sui
/// portatili la prima è quella della sola grafica Intel).
pub fn confine(bus: u8, dev: u8, func: u8, phys: u64, len: u64) -> bool {
    use haiku_discovery::acpi::{table, unit_of};
    // La DMAR nomina ciò che sta sul bus 0: per una scheda dietro un ponte conta il ponte.
    let mut porta = (bus == 0).then_some((dev, func));
    pci::scan(|d| {
        let b = pci::read(d.bus, d.dev, d.func, 0x18);
        if bus != 0 && d.bus == 0 && d.class == 6 && d.sub == 4 && ((b >> 8) as u8..=(b >> 16) as u8).contains(&bus) {
            porta = Some((d.dev, d.func));
        }
    });
    let Some(((pd, pf), t)) = porta.zip(crate::acpi::table(b"DMAR")) else { return false };
    let Some(base) = table(crate::acpi::bytes(t), b"DMAR").ok().and_then(|t| unit_of(t, pd, pf)) else { return false };
    if unit().is_none() && !accendi(base as usize) {
        return false;
    }
    let Some(u) = unit().filter(|u| u.base == base as usize) else { return false };
    let mut p = Phys;
    let mut ctx = p.table(u.root)[2 * bus as usize] & ADDR;
    // SAFETY: un solo core.
    if ctx == u.ctx || ctx == 0 || ctx == unsafe { DENY } {
        // Il bus ha una tabella condivisa: se ne fa una copia sua.
        let Some(n) = p.alloc() else { return false };
        if ctx != 0 {
            *p.table(n) = *p.table(ctx);
        }
        ctx = n;
    }
    // SAFETY: un solo core.
    let did = unsafe {
        NEXT_DID = NEXT_DID.wrapping_add(1).max(0x10);
        NEXT_DID
    };
    let Some(slpt) = p.alloc() else { return false };
    if vtd::map(&mut p, slpt, u.levels, phys, phys + len, R | W, false).is_none() {
        return false;
    }
    let f = (dev as usize) << 3 | func as usize;
    p.table(ctx)[2 * f..2 * f + 2].copy_from_slice(&vtd::context_entry(slpt, u.levels, did));
    flush_tree(&mut p, slpt, u.levels);
    flush(ctx);
    p.table(u.root)[2 * bus as usize..2 * bus as usize + 2].copy_from_slice(&vtd::root_entry(ctx));
    flush(u.root);
    invalidate(u)
}

fn accendi(base: usize) -> bool {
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

// ---------------------------------------------------------------- dispositivi esterni (PCIe hotplug)

const ADDR: u64 = 0x000F_FFFF_FFFF_F000;
/// Tabella di contesto vuota: un bus che punta qui non fa DMA (contesto assente = guasto).
static mut DENY: u64 = 0;
static mut NEXT_DID: u16 = 0x10;

/// Vero se la traduzione è attiva e copre ciò che sta sotto il bridge `dev.func` del bus 0.
/// `init` accende solo la prima unità della DMAR: sui PC con più unità (portatili) una porta può
/// stare sotto un'altra, spenta. Allora si risponde falso e i dispositivi inseriti lì restano bloccati.
pub fn covers(dev: u8, func: u8) -> bool {
    use haiku_discovery::acpi::{table, unit_below};
    let Some(t) = crate::acpi::table(b"DMAR") else { return false };
    let base = table(crate::acpi::bytes(t), b"DMAR").ok().and_then(|t| unit_below(t, dev, func));
    unit().is_some_and(|u| base == Some(u.base as u64))
}

/// I bus `[first, last]` (dietro una porta hotplug) non fanno DMA finché il monolite non concede
/// una finestra: la loro voce radice punta a una tabella di contesto vuota.
pub fn deny_buses(first: u8, last: u8) -> bool {
    let Some(u) = unit() else { return false };
    let mut p = Phys;
    // SAFETY: un solo core tocca le tabelle dell'IOMMU (avvio e ciclo principale).
    let deny = unsafe {
        if DENY == 0 {
            let Some(d) = p.alloc() else { return false };
            flush(d);
            DENY = d;
        }
        DENY
    };
    for bus in first as usize..=last as usize {
        p.table(u.root)[2 * bus..2 * bus + 2].copy_from_slice(&vtd::root_entry(deny));
    }
    flush(u.root);
    invalidate(u)
}

/// Tabelle di secondo livello del dominio di base (condivise: non si toccano mai qui).
fn base_slpt(u: &Unit, p: &mut Phys) -> u64 {
    p.table(u.ctx)[0] & ADDR
}

/// Concede al dispositivo `rid` (bus << 8 | dev << 3 | fn) la finestra `[phys, phys + len)`, in
/// identità (indirizzo del dispositivo = fisico). Solo per bus negati con `deny_buses`.
pub fn grant(rid: u16, phys: u64, len: u64, write: bool) -> bool {
    let Some(u) = unit() else { return false };
    let mut p = Phys;
    let (bus, f) = ((rid >> 8) as usize, (rid & 0xFF) as usize);
    let mut ctx = p.table(u.root)[2 * bus] & ADDR;
    // SAFETY: un solo core.
    let deny = unsafe { DENY };
    if ctx == u.ctx || ctx == 0 {
        return false; // bus interno o non gestito: niente finestre qui
    }
    if ctx == deny {
        let Some(n) = p.alloc() else { return false };
        ctx = n;
        flush(ctx);
        p.table(u.root)[2 * bus..2 * bus + 2].copy_from_slice(&vtd::root_entry(ctx));
        flush(u.root);
    }
    let e = p.table(ctx)[2 * f];
    let slpt = if e & 1 == 0 {
        let Some(t) = p.alloc() else { return false };
        // SAFETY: un solo core.
        let did = unsafe {
            NEXT_DID = NEXT_DID.wrapping_add(1).max(0x10);
            NEXT_DID
        };
        p.table(ctx)[2 * f..2 * f + 2].copy_from_slice(&vtd::context_entry(t, u.levels, did));
        t
    } else {
        e & ADDR
    };
    if slpt == base_slpt(u, &mut p) {
        return false;
    }
    let perm = if write { R | W } else { R };
    if vtd::map(&mut p, slpt, u.levels, phys, phys + len, perm, false).is_none() {
        return false;
    }
    flush_tree(&mut p, slpt, u.levels);
    flush(ctx);
    invalidate(u)
}

/// Revoca tutte le finestre di `rid`: voce di contesto tolta, IOTLB invalidata, tabelle liberate.
/// Vero se c'era qualcosa da togliere.
pub fn revoke(rid: u16) -> bool {
    let Some(u) = unit() else { return false };
    let mut p = Phys;
    let (bus, f) = ((rid >> 8) as usize, (rid & 0xFF) as usize);
    let ctx = p.table(u.root)[2 * bus] & ADDR;
    // SAFETY: un solo core.
    if ctx == u.ctx || ctx == 0 || ctx == unsafe { DENY } {
        return false;
    }
    let e = p.table(ctx)[2 * f];
    if e & 1 == 0 {
        return false;
    }
    let slpt = e & ADDR;
    p.table(ctx)[2 * f..2 * f + 2].copy_from_slice(&[0, 0]);
    flush(ctx);
    let ok = invalidate(u);
    // Dopo l'invalidazione nessuna cache dell'IOMMU punta più alle tabelle: si liberano.
    free_tree(&mut p, slpt, u.levels);
    ok
}

fn free_tree(p: &mut Phys, t: u64, lvl: u8) {
    if lvl > 1 {
        for i in 0..512 {
            let e = p.table(t)[i];
            if e & 3 != 0 && e & (1 << 7) == 0 {
                free_tree(p, e & ADDR, lvl - 1);
            }
        }
    }
    *p.table(t) = [0; 512];
    mem::free_pages(t, 0);
}
