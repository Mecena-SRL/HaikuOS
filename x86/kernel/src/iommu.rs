//! IOMMU: il DMA di ogni dispositivo vede solo la memoria che il monolite gli dà. Qui Intel VT-d; sui PC AMD
//! le stesse funzioni passano ad `amdvi.rs`.
//!
//! - Dominio di base (id 1) per tutti i bus: passaggio diretto se tutte le unità lo sanno fare, se
//!   no identità su tutta la RAM. Così nulla si rompe, comprese le zone del firmware (RMRR).
//! - Le unità VT-d del segmento 0 si accendono tutte, con la stessa tabella radice; se una non
//!   parte si spengono tutte e i dispositivi esterni restano bloccati (`covers`).
//! - `isolate`: un dispositivo passa a un dominio proprio, con un buco dove non deve scrivere.
//! - `deny_buses`, `grant`, `revoke`: dispositivi collegati da fuori (`pcie.rs`).
//!
//! - Interrupt: accesa la rimappatura, un MSI vale solo se `msi` gli ha dato una voce, e solo dal suo
//!   dispositivo. Un esterno non ne ha: non può fingere un interrupt scrivendo in `0xFEEx_xxxx`.
//! - `confine`: una scheda interna col driver isolato vede solo la zona del suo driver.
//!
//! Formati in `haiku_mk::vtd`. Accesa con la voce «protezione DMA» del menu di avvio, con la feature
//! `iommu` (prove), o quando un driver isolato la chiede: su hardware vero è **da verificare**.

use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering::SeqCst};

use haiku_discovery::acpi as tables;
use haiku_gpu::host::Host;
use haiku_mk::vtd::{self, Pages, R, W};

use crate::gpus::Kern;
use crate::{amdvi, mem, pci};

const GB4: u64 = 4 << 30;
const CAP: usize = 0x08;
const ECAP: usize = 0x10;
const GCMD: usize = 0x18;
const GSTS: usize = 0x1C;
const RTADDR: usize = 0x20;
const CCMD: usize = 0x28;
const FSTS: usize = 0x34;
const PMEN: usize = 0x64;
const IQT: usize = 0x88;
const IQA: usize = 0x90;
const IRTA: usize = 0xB8;
const TE: u32 = 1 << 31;
const SRTP: u32 = 1 << 30;
/// Svuotamento del buffer di scrittura (chipset vecchi, CAP bit 4).
const WBF: u32 = 1 << 27;
/// Coda di invalidazione.
const QIE: u32 = 1 << 26;
/// Rimappatura degli interrupt, tabella letta, e permesso ai vecchi MSI senza voce (resta spento).
const IRE: u32 = 1 << 25;
const SIRTP: u32 = 1 << 24;
const CFI: u32 = 1 << 23;

pub struct Phys;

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
    cap: u64,
    fro: usize,
    nfr: usize,
    iotlb: usize,
    /// Coda di invalidazione (256 descrittori) e posto dove scriverne il prossimo. La pagina dopo
    /// riceve il segno di fine. 0 = l'unità usa i registri.
    queue: u64,
    tail: usize,
    mark: u32,
}

struct State {
    units: Vec<Unit>,
    levels: u8,
    big: bool,
    root: u64,
    /// Tabella di contesto condivisa da tutti i bus: dominio di base.
    ctx: u64,
    /// Tabelle in identità del dominio di base; 0 = passaggio diretto.
    slpt: u64,
    /// Tabella degli interrupt; 0 = non rimappati, e allora niente esterni.
    irt: u64,
}

/// Tabella degli interrupt in uso. La legge anche il core di rete.
static IRT: AtomicU64 = AtomicU64::new(0);
/// Chi manda interrupt: rid << 16 | APIC << 8 | vettore. Il posto è il numero della voce; lo 0 resta vuoto.
static ROUTES: [AtomicU32; vtd::IRQS] = [const { AtomicU32::new(0) }; vtd::IRQS];

static mut STATE: Option<State> = None;
/// `init` è già fallita: non si riprova.
static mut FAILED: bool = false;

fn r32(b: usize, o: usize) -> u32 {
    unsafe { core::ptr::read_volatile((b + o) as *const u32) }
}
pub fn r64(b: usize, o: usize) -> u64 {
    unsafe { core::ptr::read_volatile((b + o) as *const u64) }
}
fn w32(b: usize, o: usize, v: u32) {
    unsafe { core::ptr::write_volatile((b + o) as *mut u32, v) }
}
pub fn w64(b: usize, o: usize, v: u64) {
    unsafe { core::ptr::write_volatile((b + o) as *mut u64, v) }
}

pub fn wait(ok: impl FnMut() -> bool) -> bool {
    crate::blkdev::wait_until(100_000, ok)
}

/// Le tabelle devono arrivare in memoria prima che l'IOMMU le legga (se non è coerente).
pub fn flush(pa: u64) {
    Kern.clean(pa as usize, 4096);
}

/// Richiesta dal menu di avvio (`loader.asm`) o dalla feature di prova.
pub fn wanted() -> bool {
    // SAFETY: parola lasciata dal loader nella memoria bassa, in identità.
    cfg!(feature = "iommu") || unsafe { core::ptr::read_volatile(0x694 as *const u32) == u32::from_le_bytes(*b"IOMU") }
}

impl Unit {
    /// Comando globale: accende `on` o spegne `off`, un bit per volta come vuole la specifica, e attende.
    fn command(&self, on: u32, off: u32) -> bool {
        let keep = r32(self.base, GSTS) & (TE | QIE | IRE | CFI);
        w32(self.base, GCMD, (keep | on) & !off);
        // WBF torna a 0 da solo; gli altri si leggono nello stato.
        wait(|| if on == WBF { r32(self.base, GSTS) & WBF == 0 } else { r32(self.base, GSTS) & (on | off) == on })
    }

    /// Accende l'unità con la radice `root`, da qualunque stato l'abbia lasciata il firmware.
    fn start(&mut self, root: u64, irt: u64) -> bool {
        let st = r32(self.base, GSTS);
        // La coda del firmware punta a memoria sua; gli interrupt rimappati li gestiva lui.
        for bit in [IRE, CFI, QIE] {
            if st & bit != 0 && !self.command(0, bit) {
                return false;
            }
        }
        if self.queue != 0 {
            (self.tail, self.mark) = (0, 0);
            w64(self.base, IQT, 0);
            w64(self.base, IQA, self.queue); // 256 voci da 128 bit
            if !self.command(QIE, 0) {
                return false;
            }
        }
        if irt != 0 {
            w64(self.base, IRTA, vtd::irq_table(irt));
            if !self.command(SIRTP, 0) || !self.submit(&[vtd::QI_INTERRUPTS]) {
                return false;
            }
        }
        w64(self.base, RTADDR, root);
        if !self.command(SRTP, 0) || !self.invalidate() || !self.command(TE, 0) || irt != 0 && !self.command(IRE, 0) {
            return false;
        }
        // Zone protette del firmware: ora comanda la traduzione, e lì il DMA sarebbe rifiutato.
        if self.cap & 3 << 5 != 0 && r32(self.base, PMEN) & 1 != 0 {
            w32(self.base, PMEN, 0);
            return wait(|| r32(self.base, PMEN) & 1 == 0);
        }
        true
    }

    /// Invalida cache di contesto e IOTLB (globale).
    fn invalidate(&mut self) -> bool {
        if self.cap & 1 << 4 != 0 && !self.command(WBF, 0) {
            return false;
        }
        if self.queue == 0 {
            w64(self.base, CCMD, 1 << 63 | 1 << 61);
            let c = wait(|| r64(self.base, CCMD) >> 63 == 0);
            w64(self.base, self.iotlb, 1 << 63 | 1 << 60 | (self.cap >> 54 & 3) << 48);
            return c && wait(|| r64(self.base, self.iotlb) >> 63 == 0);
        }
        self.submit(&[vtd::QI_CONTEXT, vtd::qi_iotlb(self.cap)])
    }

    /// Mette i descrittori nella coda e aspetta che l'unità li abbia eseguiti.
    fn submit(&mut self, what: &[[u64; 2]]) -> bool {
        self.mark = self.mark.wrapping_add(1).max(1);
        let done = self.queue + 4096;
        for d in what.iter().copied().chain([vtd::qi_wait(done, self.mark)]) {
            let at = self.queue + self.tail as u64 * 16;
            // SAFETY: pagina della coda, `tail` < 256.
            unsafe { core::ptr::write_volatile(at as *mut [u64; 2], d) };
            self.tail = (self.tail + 1) % 256;
        }
        flush(self.queue);
        w64(self.base, IQT, (self.tail as u64) << 4);
        // SAFETY: pagina del segno, la scrive l'unità.
        wait(|| unsafe { core::ptr::read_volatile(done as *const u32) } == self.mark)
    }
}

fn invalidate(s: &mut State) -> bool {
    s.units.iter_mut().fold(true, |ok, u| u.invalidate() && ok)
}

/// Accende la traduzione con il dominio di base. `false` = nessuna IOMMU, non richiesta o non
/// utilizzabile. Una seconda chiamata non rifà nulla.
pub fn init() -> bool {
    if wanted() { turn_on() } else { state().is_some() || amdvi::on() }
}

fn turn_on() -> bool {
    if crate::acpi::table(b"DMAR").is_none() {
        return amdvi::turn_on();
    }
    // SAFETY: un solo core tocca l'IOMMU (avvio e ciclo principale).
    unsafe {
        if state().is_some() || FAILED {
            return state().is_some();
        }
        STATE = build();
        FAILED = state().is_none();
        !FAILED
    }
}

fn build() -> Option<State> {
    let t = crate::acpi::table(b"DMAR")?;
    let t = tables::table(crate::acpi::bytes(t), b"DMAR").ok()?;
    let mut p = Phys;
    let mut units = Vec::new();
    for base in tables::units(t) {
        if !crate::blkdev::mapped(base, 0x1000) {
            return None;
        }
        let base = base as usize;
        let (cap, ecap) = (r64(base, CAP), r64(base, ECAP));
        // Registri di guasto e IOTLB possono stare oltre la prima pagina.
        let (fro, iotlb) = ((cap >> 24 & 0x3FF) as usize * 16, (ecap >> 8 & 0x3FF) as usize * 16 + 8);
        let nfr = (cap >> 40 & 0xFF) as usize + 1;
        if cap == u64::MAX || !crate::blkdev::mapped(base as u64, (fro + 16 * nfr).max(iotlb + 8) as u64) {
            return None;
        }
        let queue = if ecap & 2 != 0 { mem::alloc_pages(1)? } else { 0 };
        if queue != 0 {
            // SAFETY: due pagine appena prese, in identità.
            unsafe { core::ptr::write_bytes(queue as *mut u8, 0, 8192) };
        }
        units.push(Unit { base, cap, fro, nfr, iotlb, queue, tail: 0, mark: 0 });
    }
    if units.is_empty() {
        return None;
    }
    let levels = vtd::levels(units.iter().map(|u| u.cap))?;
    let big = units.iter().all(|u| u.cap >> 34 & 1 != 0);
    let direct = units.iter().all(|u| r64(u.base, ECAP) >> 6 & 1 != 0);
    let (root, ctx) = (p.alloc()?, p.alloc()?);
    let mut slpt = 0;
    let e = if direct {
        vtd::passthrough_entry(levels, 1)
    } else {
        let mut end = GB4;
        mem::each_ram(|at, len| end = end.max(at + len));
        slpt = p.alloc()?;
        vtd::map(&mut p, slpt, levels, 0, end.next_multiple_of(2 << 20), R | W, big)?;
        flush_tree(&mut p, slpt, levels);
        vtd::context_entry(slpt, levels, 1)
    };
    for f in 0..256 {
        p.table(ctx)[2 * f..2 * f + 2].copy_from_slice(&e);
    }
    for bus in 0..256 {
        p.table(root)[2 * bus..2 * bus + 2].copy_from_slice(&vtd::root_entry(ctx));
    }
    flush(ctx);
    flush(root);
    let remap = tables::dmar(t).is_some_and(|d| d.0.flags & tables::DMAR_INTR_REMAP != 0);
    // Ogni unità deve saperli rimappare (ECAP bit 3) e avere la coda, che serve a dimenticare le voci.
    let remap = remap && units.iter().all(|u| u.queue != 0 && r64(u.base, ECAP) >> 3 & 1 != 0);
    let irt = if remap { p.alloc()? } else { 0 };
    let mut s = State { units, levels, big, root, ctx, slpt, irt };
    if !start(&mut s) {
        crate::console::puts("[avviso] IOMMU: un'unità VT-d non parte, protezione spenta\n");
        return None;
    }
    crate::console::puts(&alloc::format!(
        "[ok] IOMMU: {} unità VT-d accese, {} livelli, interni {}, invalidazione {}, interrupt {}\n",
        s.units.len(),
        levels,
        if direct { "a passaggio diretto" } else { "in identità" },
        if s.units.iter().all(|u| u.queue != 0) { "a coda" } else { "a registri" },
        if irt != 0 { "rimappati" } else { "NON rimappabili (esterni bloccati)" },
    ));
    Some(s)
}

/// Tutte o nessuna: una sola unità accesa darebbe un'idea falsa di protezione.
fn start(s: &mut State) -> bool {
    let (root, irt) = (s.root, s.irt);
    if irt != 0 {
        // Prima la tabella, poi le voci: chi chiede un MSI in mezzo, da un altro core, ne scrive una sua.
        IRT.store(irt, SeqCst);
        (1..vtd::IRQS).for_each(|n| route(irt, n, ROUTES[n].load(SeqCst)));
    }
    let ok = s.units.iter_mut().all(|u| u.start(root, irt));
    if !ok {
        IRT.store(0, SeqCst);
        for u in &s.units {
            u.command(0, IRE);
            u.command(0, TE);
        }
    }
    // Chi aveva già un MSI lo riscrive nella forma nuova (o in quella vecchia, se è andata male).
    if irt != 0 {
        crate::nic::reroute();
    }
    ok
}

fn route(irt: u64, n: usize, key: u32) {
    if key == 0 {
        return;
    }
    let e = vtd::irq_entry((key >> 16) as u16, (key >> 8) as u8, key as u8);
    let at = (irt + n as u64 * 16) as *mut u64;
    // SAFETY: tabella degli interrupt, `n` < IRQS. La metà col bit «presente» per ultima.
    unsafe {
        at.add(1).write_volatile(e[1]);
        core::sync::atomic::fence(SeqCst);
        at.write_volatile(e[0]);
    }
    flush(irt);
}

/// Indirizzo e dato con cui il dispositivo interno `rid` manda il vettore `vec` all'APIC `apic`. Da
/// qualunque core. Se la IOMMU si accende dopo, va richiesto (`nic::reroute`).
pub fn msi(rid: u16, apic: u8, vec: u8) -> (u64, u32) {
    let key = (rid as u32) << 16 | (apic as u32) << 8 | vec as u32;
    let n = (1..vtd::IRQS).find(|&n| ROUTES[n].compare_exchange(0, key, SeqCst, SeqCst).map_or_else(|k| k == key, |_| true));
    match (IRT.load(SeqCst), n) {
        (irt, Some(n)) if irt != 0 => {
            route(irt, n, key);
            vtd::irq_message(n as u16)
        }
        _ => haiku_pcie::msi::x86_message(apic, vec),
    }
}

/// Dopo S3 i registri sono azzerati, le tabelle in RAM no. Prima che i dispositivi facciano DMA.
pub fn wake() {
    let ok = match state() {
        Some(s) => start(s),
        None if amdvi::on() => amdvi::wake(),
        None => return,
    };
    crate::console::puts(if ok { "[ok] IOMMU: ripristinata dopo S3\n" } else { "[ERRORE] IOMMU: non riparte dopo S3\n" });
    if !ok {
        // SAFETY: un solo core. Da qui `covers` risponde falso: gli esterni restano bloccati.
        unsafe {
            STATE = None;
            FAILED = true;
        }
    }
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

fn state() -> Option<&'static mut State> {
    unsafe { (*core::ptr::addr_of_mut!(STATE)).as_mut() }
}

/// Dominio proprio per bus 0, `dev`.`func`: identità 0..4 GB tranne `[hole, hole + len)`.
/// Con `hole_len == 0` il bus 0 torna al dominio di base.
#[cfg_attr(not(feature = "iommu"), allow(dead_code))]
pub fn isolate(dev: u8, func: u8, hole: u64, hole_len: u64) -> bool {
    if amdvi::on() {
        return amdvi::isolate((dev as u16) << 3 | func as u16, hole, hole_len);
    }
    let Some(u) = state() else { return false };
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

/// La scheda `bus:dev.func` fa DMA **solo** in `[phys, phys + len)`, in un dominio tutto suo, anche se è
/// interna. Falso: non c'è un'IOMMU che la copra. Accende l'IOMMU se è ancora spenta.
pub fn confine(bus: u8, dev: u8, func: u8, phys: u64, len: u64) -> bool {
    if crate::acpi::table(b"DMAR").is_none() {
        return amdvi::confine((bus as u16) << 8 | (dev as u16) << 3 | func as u16, phys, len);
    }
    // La DMAR nomina ciò che sta sul bus 0: per una scheda dietro un ponte conta il ponte.
    let mut porta = (bus == 0).then_some((dev, func));
    pci::scan(|d| {
        let b = pci::read(d.bus, d.dev, d.func, 0x18);
        if bus != 0 && d.bus == 0 && d.class == 6 && d.sub == 4 && ((b >> 8) as u8..=(b >> 16) as u8).contains(&bus) {
            porta = Some((d.dev, d.func));
        }
    });
    let Some(((pd, pf), t)) = porta.zip(crate::acpi::table(b"DMAR")) else { return false };
    let Some(base) = tables::table(crate::acpi::bytes(t), b"DMAR").ok().and_then(|t| tables::unit_of(t, pd, pf)) else { return false };
    if !turn_on() {
        return false;
    }
    let Some(s) = state().filter(|s| s.units.iter().any(|u| u.base == base as usize)) else { return false };
    let mut p = Phys;
    let mut ctx = p.table(s.root)[2 * bus as usize] & ADDR;
    // SAFETY: un solo core.
    if ctx == s.ctx || ctx == 0 || ctx == unsafe { DENY } {
        // Il bus ha una tabella condivisa: se ne fa una copia sua.
        let Some(n) = p.alloc() else { return false };
        if ctx != 0 {
            *p.table(n) = *p.table(ctx);
        }
        ctx = n;
    }
    let Some(slpt) = p.alloc() else { return false };
    if vtd::map(&mut p, slpt, s.levels, phys, phys + len, R | W, false).is_none() {
        return false;
    }
    let Some(did) = take_did(s) else { return false };
    let f = (dev as usize) << 3 | func as usize;
    p.table(ctx)[2 * f..2 * f + 2].copy_from_slice(&vtd::context_entry(slpt, s.levels, did));
    flush_tree(&mut p, slpt, s.levels);
    flush(ctx);
    p.table(s.root)[2 * bus as usize..2 * bus as usize + 2].copy_from_slice(&vtd::root_entry(ctx));
    flush(s.root);
    invalidate(s)
}

/// Un dominio libero, tra quelli che tutte le unità sanno distinguere (CAP.ND, almeno 16).
fn take_did(s: &State) -> Option<u16> {
    let most = s.units.iter().map(|u| 1u32 << (4 + 2 * (u.cap & 7)).min(6)).min()?;
    // SAFETY: un solo core.
    unsafe {
        let d = DIDS.trailing_ones();
        if d >= most {
            return None;
        }
        DIDS |= 1 << d;
        Some(d as u16)
    }
}

/// Primo guasto registrato (bus:dev.fn, motivo, indirizzo, scrittura), poi lo cancella.
pub fn take_fault() -> Option<(u16, u8, u64, bool)> {
    if amdvi::on() {
        return amdvi::take_fault();
    }
    for u in &state()?.units {
        for i in 0..u.nfr {
            let o = u.fro + 16 * i;
            if let Some(f) = vtd::fault(r64(u.base, o), r64(u.base, o + 8)) {
                w64(u.base, o + 8, 1 << 63); // F: scrivere 1 lo spegne
                w32(u.base, FSTS, r32(u.base, FSTS));
                return Some(f);
            }
        }
    }
    None
}

// ---------------------------------------------------------------- dispositivi esterni (PCIe hotplug)

const ADDR: u64 = 0x000F_FFFF_FFFF_F000;
/// Tabella di contesto vuota: un bus che punta qui non fa DMA (contesto assente = guasto).
static mut DENY: u64 = 0;
/// Domini in uso (bit = id), al massimo 64: 0 riservato, 1 di base, 2 delle prove.
static mut DIDS: u64 = 0b111;

/// Vero se la traduzione è attiva e copre ciò che sta sotto il bridge `dev.func` del bus 0, bus
/// `[first, last]`, interrupt compresi.
pub fn covers(dev: u8, func: u8, first: u8, last: u8) -> bool {
    if amdvi::on() {
        return amdvi::covers((dev as u16) << 3 | func as u16, first, last);
    }
    let Some(t) = crate::acpi::table(b"DMAR") else { return false };
    let base = tables::table(crate::acpi::bytes(t), b"DMAR").ok().and_then(|t| tables::unit_below(t, dev, func));
    state().is_some_and(|s| s.irt != 0 && s.units.iter().any(|u| base == Some(u.base as u64)))
}

/// I bus `[first, last]` (dietro una porta hotplug) non fanno DMA finché il monolite non concede
/// una finestra: la loro voce radice punta a una tabella di contesto vuota.
pub fn deny_buses(first: u8, last: u8) -> bool {
    if amdvi::on() {
        return amdvi::deny_buses(first, last);
    }
    let Some(u) = state() else { return false };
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

/// Concede al dispositivo `rid` (bus << 8 | dev << 3 | fn) la finestra `[phys, phys + len)`, in
/// identità (indirizzo del dispositivo = fisico). Solo per bus negati con `deny_buses`.
pub fn grant(rid: u16, phys: u64, len: u64, write: bool) -> bool {
    if amdvi::on() {
        return amdvi::grant(rid, phys, len, write);
    }
    let Some(u) = state() else { return false };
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
        let Some(did) = take_did(u) else {
            mem::free_pages(t, 0);
            return false;
        };
        p.table(ctx)[2 * f..2 * f + 2].copy_from_slice(&vtd::context_entry(t, u.levels, did));
        t
    } else {
        e & ADDR
    };
    if slpt == u.slpt {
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
/// Falso se un'unità non conferma: il dispositivo potrebbe ancora arrivare alle pagine, che non si
/// devono riusare.
pub fn revoke(rid: u16) -> bool {
    if amdvi::on() {
        return amdvi::revoke(rid);
    }
    let Some(u) = state() else { return true };
    let mut p = Phys;
    let (bus, f) = ((rid >> 8) as usize, (rid & 0xFF) as usize);
    let ctx = p.table(u.root)[2 * bus] & ADDR;
    // SAFETY: un solo core.
    if ctx == u.ctx || ctx == 0 || ctx == unsafe { DENY } {
        return true;
    }
    let e = p.table(ctx)[2 * f];
    if e & 1 == 0 {
        return true;
    }
    let slpt = e & ADDR;
    let did = p.table(ctx)[2 * f + 1] >> 8 & 0x3F;
    p.table(ctx)[2 * f..2 * f + 2].copy_from_slice(&[0, 0]);
    flush(ctx);
    let ok = invalidate(u);
    if !ok {
        // L'unità non conferma: potrebbe ancora usare le tabelle. Meglio perderle che riusarle.
        return false;
    }
    // SAFETY: un solo core.
    unsafe { DIDS &= !(1 << did) };
    // Dopo l'invalidazione nessuna cache dell'IOMMU punta più alle tabelle: si liberano.
    free_tree(&mut p, slpt, u.levels);
    true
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
