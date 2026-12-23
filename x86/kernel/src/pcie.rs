//! PCI Express nel kernel: accesso ECAM, slot hotplug, interrupt MSI-X/MSI delle porte, blocco del
//! DMA esterno. Qui solo l'I/O: la logica sta in `haiku-pcie`, le tabelle ACPI in `haiku-discovery`,
//! le tabelle VT-d in `iommu.rs`. Documento: docs/thunderbolt-usb4.md.
//!
//! - All'avvio: enumerazione completa; le porte hotplug vuote passano a "nessun DMA".
//! - `poll` (ciclo principale): legge gli slot quando arriva un interrupt, e comunque ogni 50 ms.
//! - Aggiunto: scoperta, politica DMA, BAR, piano `haiku-mk`. Tolto: driver fermato, finestre
//!   revocate (pagine azzerate e liberate), slot spento.
//! - I dispositivi già presenti all'avvio restano nel dominio di base, come prima.
use alloc::format;
use alloc::string::String;
use core::arch::global_asm;
use core::ptr::addr_of_mut;
use core::sync::atomic::{AtomicU64, Ordering};

use haiku_discovery::acpi as tables;
use haiku_mk::{plan, Arch, Driver, Kind, Manifest, Target};
use haiku_pcie::dma::{classify, decide, Access, Grants};
use haiku_pcie::enumerate::{Function, Topology};
use haiku_pcie::express::{slot as sl, Express, LINK_STA, SLOT_CTL, SLOT_STA};
use haiku_pcie::hotplug::{Event, Slot};
use haiku_pcie::{bar, caps, msi, reg, Bdf, Config};

use crate::console::puts;
use crate::{drivers, hotdisk, mem, timer};

/// Vettore degli eventi hotplug (32..50 sono di timer, core e rete). Sotto 64: oltre, un programma
/// Linux in corso non avrebbe l'ingresso (`linux.rs`, `VECTORS`).
const VEC: usize = 51;
const POLL_US: u64 = 50_000;
/// Attesa massima perché un dispositivo inserito risponda (specifica: 1 s dopo il reset).
const ARRIVE_US: u64 = 1_000_000;
const MAX_PORTS: usize = 16;
const MAX_DEVS: usize = 8;
/// Pagine che un dispositivo esterno può vedere in tutto: 4 MB.
const QUOTA_PAGES: u64 = 1024;
const X86: &[Arch] = &[Arch::X86_64];
const NAMES: [&str; MAX_DEVS] =
    ["pcie-ext0", "pcie-ext1", "pcie-ext2", "pcie-ext3", "pcie-ext4", "pcie-ext5", "pcie-ext6", "pcie-ext7"];

#[no_mangle]
static PCIE_IRQS: AtomicU64 = AtomicU64::new(0);

global_asm!(
    ".global pcie_hp_isr",
    "pcie_hp_isr:",
    "push rax",
    "lock inc qword ptr [rip + PCIE_IRQS]",
    "mov rax, [rip + APIC_EOI_ADDR]",
    "mov dword ptr [rax], 0",
    "pop rax",
    // Interrotta un'app: si torna solo da `to_user` (tabelle dell'app, buffer svuotati).
    "test byte ptr [rsp + 8], 3", "jnz to_user",
    "iretq",
);
extern "C" {
    fn pcie_hp_isr();
}

fn log(s: String) {
    puts(&s);
}

/// Spazio di configurazione del segmento 0: ECAM se c'è, altrimenti le porte legacy (256 byte).
#[derive(Clone, Copy)]
enum Cfg {
    Ecam(tables::Ecam),
    Ports,
}

impl Cfg {
    fn at(&self, f: Bdf, r: u16) -> Option<u64> {
        match self {
            Cfg::Ecam(e) => e.addr(f.bus, f.dev, f.func, r),
            Cfg::Ports => None,
        }
    }
}

impl Config for Cfg {
    fn read32(&mut self, f: Bdf, r: u16) -> u32 {
        match self.at(f, r & !3) {
            // SAFETY: finestra ECAM verificata mappata in `find_ecam`, `addr` resta nei suoi bus.
            Some(a) => unsafe { core::ptr::read_volatile(a as *const u32) },
            None if matches!(self, Cfg::Ports) && r < 256 => crate::pci::read(f.bus, f.dev, f.func, r as u8),
            None => u32::MAX,
        }
    }
    fn write32(&mut self, f: Bdf, r: u16, v: u32) {
        match self.at(f, r & !3) {
            // SAFETY: come `read32`.
            Some(a) => unsafe { core::ptr::write_volatile(a as *mut u32, v) },
            None if matches!(self, Cfg::Ports) && r < 256 => crate::pci::write(f.bus, f.dev, f.func, r as u8, v),
            None => {}
        }
    }
    fn write16(&mut self, f: Bdf, r: u16, v: u16) {
        match self.at(f, r & !1) {
            // SAFETY: come `read32`.
            Some(a) => unsafe { core::ptr::write_volatile(a as *mut u16, v) },
            None if matches!(self, Cfg::Ports) && r < 256 => {
                // Scrittura a 16 bit vera: indirizzo sulla dword, dato sulla mezza parola.
                crate::pci::read(f.bus, f.dev, f.func, r as u8);
                // SAFETY: porta dati della configurazione PCI.
                unsafe { crate::io::outw(0xCFC + (r & 2), v) }
            }
            None => {}
        }
    }
    fn extended(&self) -> bool {
        matches!(self, Cfg::Ecam(_))
    }
}

struct Port {
    idx: u16,
    f: Function,
    x: Express,
    slot: Slot,
    /// Una IOMMU accesa copre questa porta: ciò che si inserisce può avere finestre DMA.
    iommu: bool,
    /// Inserito, ma non risponde ancora: ora dell'inserimento.
    arriving: Option<u64>,
}

struct Dev {
    port: u16,
    f: Function,
    /// `None` = bloccato (nessuna IOMMU): il driver non è mai partito.
    driver: Option<Driver>,
    /// Disco consegnato al sistema (NVMe).
    disk: Option<hotdisk::Disk>,
}

struct State {
    cfg: Cfg,
    topo: Topology<128>,
    ports: [Option<Port>; MAX_PORTS],
    devs: [Option<Dev>; MAX_DEVS],
    grants: Grants<32>,
    irqs: u64,
    next: u64,
}

static mut S: State = State {
    cfg: Cfg::Ports,
    topo: Topology::new(),
    ports: [const { None }; MAX_PORTS],
    devs: [const { None }; MAX_DEVS],
    grants: Grants::new(QUOTA_PAGES),
    irqs: 0,
    next: 0,
};

fn st() -> &'static mut State {
    // SAFETY: solo il core 0 (avvio, poi ciclo principale); l'interrupt tocca solo PCIE_IRQS.
    unsafe { &mut *addr_of_mut!(S) }
}

#[cfg(feature = "iommu")]
mod iommu {
    pub use crate::iommu::{deny_buses, grant, revoke};
    #[cfg(feature = "pcie-test")]
    pub use crate::iommu::take_fault;
    pub fn covers(dev: u8, func: u8) -> bool {
        crate::iommu::init() && crate::iommu::covers(dev, func)
    }
}
/// Senza la feature `iommu` non c'è protezione: ogni dispositivo esterno resta bloccato.
#[cfg(not(feature = "iommu"))]
mod iommu {
    pub fn covers(_: u8, _: u8) -> bool {
        false
    }
    pub fn deny_buses(_: u8, _: u8) -> bool {
        false
    }
    pub fn grant(_: u16, _: u64, _: u64, _: bool) -> bool {
        false
    }
    pub fn revoke(_: u16) -> bool {
        false
    }
    #[cfg(feature = "pcie-test")]
    pub fn take_fault() -> Option<(u16, u8, u64, bool)> {
        None
    }
}

fn acpi_table(sig: &[u8; 4]) -> Option<&'static [u8]> {
    tables::table(crate::acpi::bytes(crate::acpi::table(sig)?), sig).ok()
}

fn find_ecam() -> Option<tables::Ecam> {
    let e = tables::mcfg(acpi_table(b"MCFG")?).find(|e| e.segment == 0 && !e.is_empty())?;
    crate::blkdev::mapped(e.base, e.len()).then_some(e)
}

fn name(d: Bdf) -> String {
    format!("{:02x}:{:02x}.{}", d.bus, d.dev, d.func)
}

fn describe(f: &Function) {
    let mut s = format!("[pcie] {} {:04x}:{:04x} classe {:02x}{:02x}", name(f.bdf), f.vendor, f.device, f.class, f.sub);
    if let Some(x) = f.express {
        s += &format!(", {}", x.port.name());
        if let Some(g) = x.link.gen.filter(|_| x.link.width > 0) {
            s += &format!(", Gen {} x{}", g as u8, x.link.width);
        }
        if x.hotplug() {
            s += &format!(", slot hotplug {}", sl::number(x.slot_cap));
        }
    }
    for c in f.caps.names() {
        s += " ";
        s += c;
    }
    s += "\n";
    log(s);
}

/// Accende o spegne bit di Command senza toccare Status (che si cancella scrivendo 1).
fn command(c: &mut Cfg, d: Bdf, on: u16, off: u16) {
    let v = c.read16(d, reg::COMMAND);
    c.write16(d, reg::COMMAND, (v | on) & !off);
}

/// Scrive Slot Control e attende che la porta abbia eseguito il comando.
fn slot_control(c: &mut Cfg, p: &Port, v: u16) {
    let (d, at) = (p.f.bdf, p.x.at);
    let wait = p.x.slot_cap & sl::NO_CMD_COMPLETE == 0;
    if wait {
        c.write16(d, at + SLOT_STA, sl::S_CMD_DONE);
    }
    c.write16(d, at + SLOT_CTL, v);
    let end = timer::now_us() + 100_000;
    while wait && timer::now_us() < end {
        if c.read16(d, at + SLOT_STA) & sl::S_CMD_DONE != 0 {
            c.write16(d, at + SLOT_STA, sl::S_CMD_DONE);
            break;
        }
    }
}

/// Interrupt della porta verso il core 0: MSI-X se c'è, altrimenti MSI. `None` = solo lettura periodica.
fn route_irq(c: &mut Cfg, f: &Function) -> Option<&'static str> {
    let apic = crate::apic::base();
    if apic == 0 {
        return None;
    }
    // SAFETY: APIC locale attivo e mappato; registro ID a +0x20.
    let id = unsafe { core::ptr::read_volatile((apic + 0x20) as *const u32) } >> 24;
    let (addr, data) = msi::x86_message(id as u8, VEC as u8);
    let d = f.bdf;
    if let Some(at) = f.caps.msix {
        let ctl = c.read16(d, at + 2);
        let m = msi::Msix::decode(ctl, c.read32(d, at + 4), c.read32(d, at + 8))?;
        let r = reg::BAR0 + m.table_bar as u16 * 4;
        let lo = c.read32(d, r);
        let hi = if lo & 6 == 4 { c.read32(d, r + 4) as u64 } else { 0 };
        let table = (hi << 32 | (lo & !0xF) as u64) + m.table_off as u64;
        if lo & 1 != 0 || lo & !0xF == 0 && hi == 0 || !crate::blkdev::mapped(table, m.table_len() as u64) {
            return None;
        }
        command(c, d, reg::CMD_MEM | reg::CMD_MASTER | reg::CMD_INTX_OFF, 0);
        c.write16(d, at + 2, ctl | msi::MSIX_ENABLE | msi::MSIX_MASK_ALL);
        // Tutte le voci allo stesso vettore: qualunque sia quella dell'hotplug, arriva qui.
        for i in 0..m.vectors {
            for (k, v) in msi::entry(addr, data, false).into_iter().enumerate() {
                // SAFETY: tabella MSI-X dentro la BAR della porta, mappata (controllo sopra).
                unsafe { core::ptr::write_volatile((table + i as u64 * 16 + k as u64 * 4) as *mut u32, v) };
            }
        }
        c.write16(d, at + 2, (ctl | msi::MSIX_ENABLE) & !msi::MSIX_MASK_ALL);
        return Some("MSI-X");
    }
    let at = f.caps.msi?;
    let ctl = c.read16(d, at + 2);
    let (off, mask) = msi::msi_layout(ctl);
    c.write32(d, at + 4, addr as u32);
    if ctl & msi::MSI_64 != 0 {
        c.write32(d, at + 8, (addr >> 32) as u32);
    }
    c.write16(d, at + off, data as u16);
    if let Some(m) = mask {
        c.write32(d, at + m, 0);
    }
    command(c, d, reg::CMD_MASTER | reg::CMD_INTX_OFF, 0);
    c.write16(d, at + 2, (ctl & !(7 << 4)) | msi::MSI_ENABLE); // un solo vettore
    Some("MSI")
}

/// Enumerazione, porte hotplug, protezione. Dopo `apic::init` e dopo i driver di avvio.
pub fn init() {
    let s = st();
    if let Some(e) = find_ecam() {
        s.cfg = Cfg::Ecam(e);
    }
    let c = &mut s.cfg;
    let last = if let Cfg::Ecam(e) = *c { e.end_bus } else { 255 };
    let first = if let Cfg::Ecam(e) = *c { e.start_bus } else { 0 };
    s.topo.scan(c, first, last);
    s.topo.as_slice().for_each(describe);
    log(format!(
        "[ok] PCIe: {} funzioni, configurazione {}{}\n",
        s.topo.len(),
        if c.extended() { "ECAM (4 KB)" } else { "a porte (256 byte)" },
        if s.topo.dropped > 0 { ", elenco pieno" } else { "" },
    ));
    crate::idt::set_irq(VEC, pcie_hp_isr as *const () as u64);
    let mut n = 0;
    for i in 0..128u16 {
        let Some(f) = s.topo.get(i).copied().filter(|f| f.hotplug_port()) else { continue };
        let Some(x) = f.express else { continue };
        if n == MAX_PORTS || f.secondary <= f.bdf.bus {
            // Non la seguiamo: chiusa. Se è vuota nessuno ci passa, se è occupata resta com'è.
            if !s.topo.as_slice().any(|g| g.parent == i) {
                command(c, f.bdf, 0, reg::CMD_MASTER);
                iommu::deny_buses(f.secondary.max(1), f.subordinate);
            }
            log(format!("[avviso] PCIe: porta {} senza bus o oltre {} porte, non gestita\n", name(f.bdf), MAX_PORTS));
            continue;
        }
        let status = c.read16(f.bdf, x.at + SLOT_STA);
        // La IOMMU si cerca dalla porta sul bus 0 da cui passa tutto il traffico.
        let root = s.topo.ancestors(i).last().map_or(f.bdf, |r| r.bdf);
        let iommu = root.bus == 0 && iommu::covers(root.dev, root.func);
        let p = Port { idx: i, f, x, iommu, slot: Slot::new(x.slot_cap, x.link.active.is_some(), status), arriving: None };
        let empty = !s.topo.as_slice().any(|g| g.parent == i);
        // ACS: la porta scarta richieste con un mittente falso (un dispositivo che finge di stare
        // sul bus 0 avrebbe il dominio di base).
        let acs = f.caps.acs.is_some_and(|at| {
            let want = caps::acs::isolation(c.read16(f.bdf, at + 4));
            c.write16(f.bdf, at + 6, want);
            want & caps::acs::SOURCE_VALIDATION != 0
        });
        if empty && iommu {
            iommu::deny_buses(f.secondary, f.subordinate);
        }
        let irq = route_irq(c, &f);
        // Gli eventi vecchi si cancellano, poi si accendono quelli nuovi.
        c.write16(f.bdf, x.at + SLOT_STA, status & sl::S_EVENTS);
        let ctl = p.slot.enable(c.read16(f.bdf, x.at + SLOT_CTL));
        slot_control(c, &p, ctl);
        log(format!(
            "[ok] hotplug: porta {} bus {}, eventi {}, ACS {}, {}; DMA esterno: {}\n",
            name(f.bdf),
            f.secondary,
            irq.unwrap_or("a lettura periodica"),
            if acs { "attivo" } else { "ASSENTE" },
            if empty { "vuota" } else { "occupata all'avvio (trattata come interna)" },
            if iommu { "IOMMU attiva, nessun accesso senza finestra" } else { "IOMMU assente o non sicura, sempre bloccato" },
        ));
        s.ports[n] = Some(p);
        n += 1;
    }
    if n > 0 && acpi_table(b"IVRS").is_some_and(|t| tables::ivrs(t).is_some()) {
        puts("[avviso] IOMMU AMD-Vi presente ma senza driver\n");
    }
    #[cfg(feature = "pcie-test")]
    test::run();
}

/// Un passo degli slot: dopo un interrupt, o ogni 50 ms.
pub fn poll() {
    let s = st();
    if s.ports[0].is_none() {
        return;
    }
    let (irqs, now) = (PCIE_IRQS.load(Ordering::Relaxed), timer::now_us());
    if irqs == s.irqs && now < s.next {
        return;
    }
    s.irqs = irqs;
    s.next = now + POLL_US;
    for i in 0..MAX_PORTS {
        let Some(mut p) = s.ports[i].take() else { continue };
        step(s, &mut p, now);
        s.ports[i] = Some(p);
    }
}

fn step(s: &mut State, p: &mut Port, now: u64) {
    let (d, at) = (p.f.bdf, p.x.at);
    let status = s.cfg.read16(d, at + SLOT_STA);
    if status == 0xFFFF {
        return; // la porta stessa non risponde
    }
    let link = s.cfg.read16(d, at + LINK_STA) & 1 << 13 != 0;
    let ctl = s.cfg.read16(d, at + SLOT_CTL);
    let r = p.slot.on_status(status, link, ctl);
    if r.clear != 0 {
        s.cfg.write16(d, at + SLOT_STA, r.clear);
    }
    match r.event {
        Some(Event::Added) => p.arriving = Some(now),
        // Prima si toglie ogni accesso, poi si parla con lo slot.
        Some(Event::RemoveRequested) => {
            log(format!("[hotplug] {}: richiesta di rimozione\n", name(d)));
            p.arriving = None;
            remove(s, p, true);
            slot_control(&mut s.cfg, p, p.slot.power_off(ctl));
            return;
        }
        Some(Event::Removed) => {
            p.arriving = None;
            remove(s, p, false);
            log(format!("[hotplug] {}: slot vuoto\n", name(d)));
        }
        Some(Event::PowerFault) => {
            p.arriving = None;
            remove(s, p, false);
            log(format!("[hotplug] {}: guasto di alimentazione, slot spento\n", name(d)));
        }
        None => {}
    }
    if let Some(v) = r.control {
        slot_control(&mut s.cfg, p, v);
    }
    if let Some(t0) = p.arriving {
        if s.cfg.read16(Bdf::new(p.f.secondary, 0, 0), reg::VENDOR) != 0xFFFF {
            p.arriving = None;
            add(s, p);
        } else if now > t0 + ARRIVE_US {
            p.arriving = None;
            log(format!("[avviso] hotplug {}: dispositivo inserito ma muto\n", name(d)));
        }
    }
}

fn kind(f: &Function) -> Kind {
    match (f.class, f.sub) {
        (1, _) => Kind::Storage,
        (2, _) => Kind::Network,
        (3, _) => Kind::Gpu,
        (4, _) => Kind::Audio,
        (9, _) | (0x0C, 3) => Kind::Input,
        _ => Kind::Bus,
    }
}

/// Misura le BAR di `f` e le assegna nella finestra della porta. Decodifica spenta durante la prova.
/// Torna indirizzo e lunghezza della BAR 0 (0 se manca), `None` se le BAR non entrano tutte.
fn assign_bars(c: &mut Cfg, f: &Function, w: &mut bar::Window) -> Option<(u64, u64)> {
    let d = f.bdf;
    command(c, d, 0, reg::CMD_IO | reg::CMD_MEM | reg::CMD_MASTER);
    let mut bars = [bar::Bar { index: 0, size: 0, io: true, wide: false, prefetch: false }; 6];
    let (mut n, mut i) = (0, 0u8);
    while i < if f.is_bridge() { 2 } else { 6 } {
        let r = reg::BAR0 + i as u16 * 4;
        let orig = c.read32(d, r);
        c.write32(d, r, u32::MAX);
        let probe = c.read32(d, r);
        c.write32(d, r, orig);
        let wide = orig & 7 == 4 && i < 5;
        let hi = wide.then(|| {
            let o = c.read32(d, r + 4);
            c.write32(d, r + 4, u32::MAX);
            let h = c.read32(d, r + 4);
            c.write32(d, r + 4, o);
            h
        });
        if let Some(b) = bar::decode(i, orig, probe, hi) {
            bars[n] = b;
            n += 1;
        }
        i += 1 + wide as u8;
    }
    let mut out = [None; 6];
    bar::assign(&bars[..n], w, &mut out);
    let (mut ok, mut first) = (true, (0, 0));
    for (b, a) in bars[..n].iter().zip(out) {
        let r = reg::BAR0 + b.index as u16 * 4;
        match a {
            Some(a) => {
                if b.index == 0 {
                    first = (a, b.size);
                }
                c.write32(d, r, a as u32);
                if b.wide {
                    c.write32(d, r + 4, (a >> 32) as u32);
                }
            }
            None => ok &= b.io, // le BAR di I/O non servono a un dispositivo PCIe
        }
    }
    // Senza tutte le BAR la decodifica resta spenta: un indirizzo a caso coprirebbe altro.
    if ok {
        command(c, d, reg::CMD_MEM | reg::CMD_INTX_OFF, 0);
    }
    ok.then_some(first)
}

/// Dispositivo inserito: blocco del DMA, scoperta, BAR, piano dei microkernel.
fn add(s: &mut State, p: &Port) {
    let d = p.f.bdf;
    let dec = decide(classify(true, false), p.iommu);
    // La protezione prima di tutto il resto: il bus è negato, o la porta non inoltra.
    let safe = match dec.access {
        Access::Windows => iommu::deny_buses(p.f.secondary, p.f.subordinate),
        _ => false,
    };
    if !(safe && dec.port_forwards) {
        command(&mut s.cfg, d, 0, reg::CMD_MASTER);
    }
    if s.topo.rescan_below(&mut s.cfg, p.idx) == 0 {
        return;
    }
    // Finestra di memoria della porta, assegnata dal firmware.
    let (start, end) = bar::mem_window(s.cfg.read32(d, reg::MEM_WINDOW)).unwrap_or((0, 0));
    let mut w = bar::Window::new(start, end);
    if start != 0 {
        command(&mut s.cfg, d, reg::CMD_MEM, 0);
    }
    for i in 0..128u16 {
        let Some(f) = s.topo.get(i).copied().filter(|f| f.parent == p.idx) else { continue };
        describe(&f);
        let bars = assign_bars(&mut s.cfg, &f, &mut w);
        let who = format!("{} {:04x}:{:04x}", name(f.bdf), f.vendor, f.device);
        let Some(k) = s.devs.iter().position(|x| x.is_none()) else {
            log(format!("[avviso] hotplug: {} non gestito, elenco pieno\n", who));
            continue;
        };
        let mut driver = None;
        if !(safe && dec.driver) {
            log(format!("[hotplug] aggiunto {}: BLOCCATO, senza IOMMU sicura niente DMA e niente driver\n", who));
        } else if f.is_bridge() {
            log(format!("[hotplug] aggiunto {}: ponte senza numeri di bus, da fare; resta senza DMA\n", who));
        } else if bars.is_none() {
            log(format!("[avviso] hotplug: {} senza spazio per le BAR, resta senza driver\n", who));
        } else {
            driver = admit(NAMES[k], kind(&f));
            log(match &driver {
                Some(m) => format!("[hotplug] aggiunto {}: microkernel {} nel piano, DMA bloccato finché non riceve una finestra\n", who, m.name()),
                None => format!("[avviso] hotplug: {} fuori dal piano\n", who),
            });
        }
        let ready = driver.is_some();
        s.devs[k] = Some(Dev { port: p.idx, f, driver, disk: None });
        if let (true, Some(bar)) = (ready, bars) {
            attach(s, k, bar);
        }
    }
}

/// Driver di classe per il dispositivo `k` appena ammesso. Oggi: NVMe.
fn attach(s: &mut State, k: usize, bar: (u64, u64)) {
    let Some(f) = s.devs[k].as_ref().map(|d| d.f) else { return };
    if (f.class, f.sub, f.prog_if) != (1, 8, 2) {
        return;
    }
    let (b, rid) = (f.bdf, f.bdf.rid());
    let dev = crate::pci::Dev { bus: b.bus, dev: b.dev, func: b.func, vendor: f.vendor, class: f.class, sub: f.sub, prog_if: f.prog_if };
    let r = grant(s, rid, hotdisk::ORDER, true)
        .ok_or(haiku_blk::Error::Controller)
        .and_then(|w| hotdisk::start(bar.0, bar.1, dev, w, format!("est{}", k)));
    match r {
        Ok(disk) => {
            if let Some(d) = &mut s.devs[k] {
                d.disk = Some(disk);
            }
        }
        Err(e) => {
            command(&mut s.cfg, b, 0, reg::CMD_MASTER);
            revoke(s, rid);
            if let Some(m) = s.devs[k].as_mut().and_then(|d| d.driver.as_mut()) {
                m.stop();
            }
            log(format!("[errore] hotplug {}: il disco non parte ({:?}), finestra revocata\n", name(b), e));
        }
    }
}

/// Passa il nuovo microkernel al piano, insieme a CPU e memoria da cui dipende.
fn admit(name: &'static str, kind: Kind) -> Option<Driver> {
    let core = |k| drivers::MANIFESTS.iter().find(|m| m.kind == k).cloned();
    let m = Manifest { name, kind, archs: X86, required: false, bytes: 4096, queue_depth: 16, deps: &[Kind::Memory] };
    let all = [core(Kind::Cpu)?, core(Kind::Memory)?, m.clone()];
    let p = plan(Target { arch: Some(Arch::X86_64), ram_free: mem::usable() as usize }, &all).ok()?;
    p.active.contains(name).then(|| Driver::new(m))
}

/// Ferma i driver sotto la porta e riprende tutto ciò che avevano. Vale due volte senza danni.
/// `asked`: rimozione chiesta, il dispositivo c'è ancora.
fn remove(s: &mut State, p: &Port, asked: bool) {
    for i in 0..MAX_DEVS {
        if !s.devs[i].as_ref().is_some_and(|x| x.port == p.idx) {
            continue;
        }
        let Some(mut x) = s.devs[i].take() else { continue };
        // Prima il driver, con i registri ancora leggibili: spegne il controller e libera i suoi buffer.
        if let Some(d) = x.disk.take() {
            d.eject(asked);
        }
        if let Some(m) = &mut x.driver {
            m.stop();
        }
        // Se il dispositivo c'è ancora, smette di fare DMA; se è già via, la scrittura cade nel vuoto.
        command(&mut s.cfg, x.f.bdf, 0, reg::CMD_MASTER | reg::CMD_MEM);
        let n = revoke(s, x.f.bdf.rid());
        log(format!("[hotplug] rimosso {}: driver fermo, finestre revocate {}\n", name(x.f.bdf), n));
    }
    s.topo.remove_below(p.idx, |_| {});
    if p.iommu {
        iommu::deny_buses(p.f.secondary, p.f.subordinate);
    }
    // Porta vuota: può di nuovo mandare i propri interrupt (sono scritture in memoria).
    command(&mut s.cfg, p.f.bdf, reg::CMD_MASTER, 0);
}

/// Concede al dispositivo esterno `rid` 2^`order` pagine contigue nuove e azzerate, e accende il suo
/// bus master. Solo per un dispositivo ammesso nel piano (dunque sotto una IOMMU).
fn grant(s: &mut State, rid: u16, order: usize, write: bool) -> Option<u64> {
    if !s.devs.iter().flatten().any(|d| d.f.bdf.rid() == rid && d.driver.is_some()) {
        return None;
    }
    let pa = mem::alloc_pages(order)?;
    let len = 4096u64 << order;
    // SAFETY: pagine fisiche appena prese, mappate in identità.
    unsafe { core::ptr::write_bytes(pa as *mut u8, 0, len as usize) };
    let w = haiku_pcie::dma::Grant { rid, iova: pa, phys: pa, len, write };
    if s.grants.grant(w).is_err() {
        mem::free_pages(pa, order);
        return None;
    }
    if !iommu::grant(rid, pa, len, write) {
        // La mappa può essere a metà: si toglie tutto prima di liberare la pagina.
        revoke(s, rid);
        return None;
    }
    command(&mut s.cfg, Bdf::from_rid(rid), reg::CMD_MASTER, 0);
    Some(pa)
}

/// Toglie tutte le finestre: prima l'IOMMU, poi pagine azzerate e liberate.
fn revoke(s: &mut State, rid: u16) -> usize {
    iommu::revoke(rid);
    s.grants.revoke(rid, |g| {
        // SAFETY: pagine date da `grant`; il dispositivo non le vede più.
        unsafe { core::ptr::write_bytes(g.phys as *mut u8, 0, g.len as usize) };
        mem::free_pages(g.phys, (g.len / 4096).trailing_zeros() as usize);
    })
}

/// Prova con il dispositivo `edu` di QEMU, l'unico qui che fa DMA a comando.
#[cfg(feature = "pcie-test")]
mod test {
    use super::*;

    const EDU: (u16, u16) = (0x1234, 0x11E8);
    const BUF: u64 = 0x4_0000;

    fn wr(a: u64, v: u64) {
        // SAFETY: registro nella BAR 0 di edu, assegnata e mappata.
        unsafe { core::ptr::write_volatile(a as *mut u64, v) }
    }
    fn rd(a: u64) -> u64 {
        // SAFETY: come `wr`.
        unsafe { core::ptr::read_volatile(a as *const u64) }
    }
    fn dma(b: u64, src: u64, dst: u64, to_ram: bool) -> bool {
        wr(b + 0x80, src);
        wr(b + 0x88, dst);
        wr(b + 0x90, 64);
        wr(b + 0x98, 1 | (to_ram as u64) << 1);
        let end = timer::now_us() + 3_000_000;
        while rd(b + 0x98) & 1 != 0 {
            if timer::now_us() > end {
                return false;
            }
        }
        true
    }
    fn fill(pa: u64, v: u8) {
        // SAFETY: pagina della prova.
        unsafe { core::ptr::write_bytes(pa as *mut u8, v, 4096) }
    }
    fn is(pa: u64, v: u8) -> bool {
        (0..64).all(|i| unsafe { core::ptr::read_volatile((pa + i) as *const u8) } == v)
    }
    /// Il dispositivo legge `from` e ricopia ciò che ha letto in `to`.
    fn copy(b: u64, from: u64, to: u64) -> bool {
        dma(b, from, BUF, false) && dma(b, BUF, to, true)
    }
    fn result(ok: bool, what: &str) {
        log(format!("{} prova: {}\n", if ok { "[ok]" } else { "[ERRORE]" }, what));
    }
    fn faults(rid: u16, pa: u64, write: bool) -> bool {
        let mut hit = false;
        while let Some((r, _, a, w)) = iommu::take_fault() {
            hit |= r == rid && a == pa && w == write;
        }
        hit
    }

    fn edu(s: &mut State, f: Function) {
        let rid = f.bdf.rid();
        let b = (s.cfg.read32(f.bdf, reg::BAR0) & !0xF) as u64;
        wr32(b + 4, 0x1234_5678);
        result(rd32(b + 4) == !0x1234_5678, "BAR assegnata, il dispositivo risponde");
        let (Some(secret), Some(probe)) = (mem::alloc_pages(0), mem::alloc_pages(0)) else { return };
        // edu usa solo 28 bit di indirizzo: oltre 256 MB la prova non varrebbe nulla.
        if (secret | probe) >> 28 != 0 {
            return result(false, "pagine oltre 256 MB");
        }
        fill(secret, 0x5E);
        fill(probe, 0xCC);
        if s.devs.iter().flatten().any(|d| d.f.bdf == f.bdf && d.driver.is_some()) {
            // Bus master acceso apposta: a fermarlo dev'essere l'IOMMU.
            command(&mut s.cfg, f.bdf, reg::CMD_MASTER, 0);
            faults(rid, 0, false);
            let r = dma(b, secret, BUF, false);
            let read = faults(rid, secret, false);
            let w = dma(b, BUF, probe, true);
            let write = faults(rid, probe, true);
            result(r && w && read && write && is(probe, 0xCC), "senza finestra DMA rifiutato, guasti di lettura e scrittura registrati");
            let (Some(data), Some(out)) = (grant(s, rid, 0, false), grant(s, rid, 0, true)) else {
                return result(false, "finestra non concessa");
            };
            fill(data, 0xA7);
            result(copy(b, data, out) && is(out, 0xA7), "con la finestra il DMA passa");
            fill(out, 0);
            let r = copy(b, secret, out);
            result(r && !is(out, 0x5E) && faults(rid, secret, false), "la memoria fuori finestra resta illeggibile");
            // Il buffer di edu contiene ancora 0xA7: se la scrittura passasse, la pagina cambierebbe.
            fill(data, 0x11);
            let r = dma(b, BUF, data, true);
            result(r && is(data, 0x11), "finestra in sola lettura: scrittura rifiutata");
            log(format!("[misura] guasto registrato per la scrittura in sola lettura: {}\n", if faults(rid, data, true) { "si" } else { "no" }));
            // `out` torna libera: la si guarda ancora solo perché nessun altro alloca durante la prova.
            let n = revoke(s, rid);
            let r = dma(b, BUF, out, true);
            result(n == 2 && r && is(out, 0) && faults(rid, out, true), "dopo la revoca di nuovo rifiutato");
            // Una finestra resta aperta: la deve chiudere la rimozione.
            result(grant(s, rid, 0, true).is_some(), "finestra lasciata aperta per la rimozione");
        } else {
            let off = s.cfg.read16(f.bdf, reg::COMMAND) & reg::CMD_MASTER == 0;
            result(off && copy(b, secret, probe) && is(probe, 0xCC), "senza IOMMU bus master spento, DMA rifiutato");
            result(grant(s, rid, 0, true).is_none(), "senza IOMMU nessuna finestra");
            // Dispositivo ostile che ignora il proprio bus master: lo ferma la porta?
            command(&mut s.cfg, f.bdf, reg::CMD_MASTER, 0);
            copy(b, secret, probe);
            command(&mut s.cfg, f.bdf, 0, reg::CMD_MASTER);
            puts(if is(probe, 0xCC) {
                "[misura] bus master spento solo sulla porta: DMA fermato\n"
            } else {
                "[misura] bus master spento solo sulla porta: DMA NON fermato (emulazione)\n"
            });
        }
        fill(secret, 0);
        mem::free_pages(secret, 0);
        mem::free_pages(probe, 0);
    }
    fn wr32(a: u64, v: u32) {
        // SAFETY: come `wr`.
        unsafe { core::ptr::write_volatile(a as *mut u32, v) }
    }
    fn rd32(a: u64) -> u32 {
        // SAFETY: come `wr`.
        unsafe { core::ptr::read_volatile(a as *const u32) }
    }

    /// SSD NVMe esterno, attraverso lo stesso elenco che usa Dischi: firma messa dallo script, poi
    /// 576 KB scritti e riletti (a cavallo del buffer di passaggio), svuotamento e salute.
    fn disk(round: u8) -> Option<haiku_disks::sector::Dev> {
        let Some(d) = crate::kfs::disks().iter().find(|e| e.external && !e.dead).map(|e| e.dev.clone()) else {
            result(false, "disco esterno assente da Dischi");
            return None;
        };
        let mut b = alloc::vec![0u8; 4096];
        let ok = d.borrow_mut().read(0, &mut b).is_ok();
        // Le scritture valgono solo sull'immagine di prova.
        if !(ok && b.starts_with(b"HAIKU-ESTERNO-PROVA")) {
            result(false, "disco esterno: firma della prova non letta");
            return Some(d);
        }
        result(true, "disco esterno in Dischi, firma letta");
        const N: usize = 144;
        let at = |i: usize| (i / 4096) as u8 ^ (i as u8).wrapping_mul(7) ^ round;
        let mut data: alloc::vec::Vec<u8> = (0..N * 4096).map(at).collect();
        let mut v = d.borrow_mut();
        let mut w = v.write(16, &data).is_ok() && v.flush().is_ok();
        data.fill(0);
        w = w && v.read(16, &mut data).is_ok() && data.iter().enumerate().all(|(i, x)| *x == at(i));
        result(w, "disco esterno: 576 KB scritti, svuotati e riletti");
        let end = v.blocks();
        result(v.read(end, &mut b).is_err(), "disco esterno: lettura oltre la fine rifiutata");
        drop(v);
        result(iommu::take_fault().is_none(), "disco esterno: nessun accesso fuori dalla finestra");
        Some(d)
    }

    /// Due giri di inserimento e rimozione comandati dallo script via QMP.
    pub fn run() {
        for round in 1..=2 {
            log(format!("[pcie-test] pronto {}\n", round));
            let Some(f) = until(|s| s.devs.iter().flatten().map(|d| d.f).next()) else {
                return result(false, "nessun dispositivo inserito");
            };
            if round == 1 {
                log(format!("[pcie-test] interrupt hotplug ricevuti: {}\n", PCIE_IRQS.load(Ordering::Relaxed)));
            }
            let kept = if (f.vendor, f.device) == EDU {
                edu(st(), f);
                None
            } else {
                disk(round as u8)
            };
            log(format!("[pcie-test] togli {}\n", round));
            // Slot vuoto davvero (presenza sparita), non solo driver fermo.
            let gone = until(|s| s.ports.iter().flatten().all(|p| !p.slot.present).then_some(()));
            let s = st();
            result(gone.is_some() && s.devs.iter().all(|d| d.is_none()) && s.grants.pages(f.bdf.rid()) == 0, "rimosso, nessuna quota rimasta");
            if let Some(d) = kept {
                let t0 = timer::now_us();
                let r = d.borrow_mut().read(0, &mut alloc::vec![0u8; 4096]);
                let quick = timer::now_us() - t0 < 100_000;
                result(r.is_err() && quick && !crate::kfs::disks().iter().any(|e| e.external), "disco tolto: errore subito, niente più in Dischi");
            }
        }
        puts("[pcie-test] fine\n");
    }

    fn until<T>(mut f: impl FnMut(&mut State) -> Option<T>) -> Option<T> {
        let end = timer::now_us() + 60_000_000;
        while timer::now_us() < end {
            poll();
            if let Some(x) = f(st()) {
                return Some(x);
            }
            crate::apic::idle();
        }
        None
    }
}
