//! PCI Express nel kernel: accesso ECAM, slot hotplug, interrupt MSI-X/MSI delle porte, blocco del
//! DMA esterno. Qui solo l'I/O: la logica sta in `haiku-pcie`, le tabelle ACPI in `haiku-discovery`,
//! le tabelle VT-d in `iommu.rs`. Documento: docs/thunderbolt-usb4.md.
//!
//! - All'avvio: enumerazione completa; le porte hotplug vuote passano a "nessun DMA".
//! - `poll` (ciclo principale): legge gli slot quando arriva un interrupt, e comunque ogni 50 ms.
//! - Aggiunto: scoperta, politica DMA, BAR, piano `haiku-mk`. Tolto: driver fermato, finestre
//!   revocate (pagine azzerate e liberate), slot spento.
//! - Un dock è uno switch: riceve numeri di bus e indirizzi (`haiku_tbolt::pci`), poi ogni
//!   dispositivo che ha dentro si tratta come gli altri. Le sue porte con slot si seguono come quelle del
//!   PC, ma solo a lettura periodica: da fuori non si accettano interrupt.
//! - Già presenti all'avvio: dietro una porta rivolta all'esterno (`early`) valgono come appena inseriti;
//!   gli altri restano nel dominio di base.
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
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
use crate::blkdev::{Arena, Mem};
use crate::{drivers, hotdisk, hotnet, iommu, mem, nicpci, pci, timer, usbhid, xhci};

/// Vettore degli eventi hotplug (32..50 sono di timer, core e rete). Sotto 64: oltre, un programma
/// Linux in corso non avrebbe l'ingresso (`linux.rs`, `VECTORS`).
const VEC: usize = 51;
const POLL_US: u64 = 50_000;
/// Attesa massima perché un dispositivo inserito risponda (specifica: 1 s dopo il reset).
const ARRIVE_US: u64 = 1_000_000;
/// Uno switch risponde prima che i collegamenti sotto di lui siano pronti: si aspetta. **Da verificare**.
const SWITCH_US: u64 = 500_000;
/// Finestra di un controller USB esterno: 4 MB (2^10 pagine), per lui e per ciò che ha attaccato.
const USB_ORDER: usize = 10;
/// Attesa massima all'avvio e dopo S3 per ciò che è già attaccato. **Da verificare** con dock veri.
const SETTLE_US: u64 = 8_000_000;
/// Bastano a più dock in fila: ognuno porta qualche porta e qualche dispositivo.
const MAX_PORTS: usize = 32;
const MAX_DEVS: usize = 24;
/// Pagine che un dispositivo esterno può vedere in tutto: 4 MB.
const QUOTA_PAGES: u64 = 1024;
const X86: &[Arch] = &[Arch::X86_64];
const NAMES: [&str; MAX_DEVS] = [
    "pcie-ext0", "pcie-ext1", "pcie-ext2", "pcie-ext3", "pcie-ext4", "pcie-ext5", "pcie-ext6", "pcie-ext7",
    "pcie-ext8", "pcie-ext9", "pcie-ext10", "pcie-ext11", "pcie-ext12", "pcie-ext13", "pcie-ext14", "pcie-ext15",
    "pcie-ext16", "pcie-ext17", "pcie-ext18", "pcie-ext19", "pcie-ext20", "pcie-ext21", "pcie-ext22", "pcie-ext23",
];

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
        #[cfg(feature = "pcie-test")]
        if test::hidden(self, f) {
            return u32::MAX;
        }
        match self.at(f, r & !3) {
            // SAFETY: finestra ECAM verificata mappata in `find_ecam`, `addr` resta nei suoi bus.
            Some(a) => unsafe { core::ptr::read_volatile(a as *const u32) },
            None if matches!(self, Cfg::Ports) && r < 256 => pci::read(f.bus, f.dev, f.func, r as u8),
            None => u32::MAX,
        }
    }
    fn write32(&mut self, f: Bdf, r: u16, v: u32) {
        match self.at(f, r & !3) {
            // SAFETY: come `read32`.
            Some(a) => unsafe { core::ptr::write_volatile(a as *mut u32, v) },
            None if matches!(self, Cfg::Ports) && r < 256 => pci::write(f.bus, f.dev, f.func, r as u8, v),
            None => {}
        }
    }
    fn write16(&mut self, f: Bdf, r: u16, v: u16) {
        match self.at(f, r & !1) {
            // SAFETY: come `read32`.
            Some(a) => unsafe { core::ptr::write_volatile(a as *mut u16, v) },
            None if matches!(self, Cfg::Ports) && r < 256 => {
                // Scrittura a 16 bit vera: indirizzo sulla dword, dato sulla mezza parola.
                pci::read(f.bus, f.dev, f.func, r as u8);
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
    /// Il suo posto in `State::ports`, che resta suo anche mentre la si guarda.
    at: usize,
    f: Function,
    x: Express,
    slot: Slot,
    /// Una IOMMU accesa copre questa porta: ciò che si inserisce può avere finestre DMA.
    iommu: bool,
    /// Inserito, ma non risponde ancora: ora dell'inserimento.
    arriving: Option<u64>,
    /// Occupata all'avvio, e da allora mai svuotata: ciò che c'è sotto è trattato come interno.
    boot: bool,
    /// Sta dentro un dock: se ne va con lui.
    inside: bool,
}

/// Driver partito a caldo.
enum Hot {
    Disk(hotdisk::Disk),
    Usb(usize),
    /// Posto in `hotnet.rs`.
    Net(usize),
}

struct Dev {
    f: Function,
    /// `None` = bloccato (nessuna IOMMU): il driver non è mai partito.
    driver: Option<Driver>,
    hot: Option<Hot>,
    /// La finestra data al driver, per sapere se alla fine l'ha lasciata tutta.
    arena: Option<Arc<Arena>>,
}

/// Registri di un ponte da rimettere dopo S3; il comando per ultimo.
const KEEP: [u16; 9] = [0x10, 0x18, 0x1C, 0x20, 0x24, 0x28, 0x2C, 0x3C, 0x04];

struct State {
    cfg: Cfg,
    topo: Topology<128>,
    ports: [Option<Port>; MAX_PORTS],
    devs: [Option<Dev>; MAX_DEVS],
    grants: Grants<32>,
    /// Configurazione dei ponti durante S3.
    kept: Vec<(Bdf, [u32; KEEP.len()])>,
    /// Il registro della finestra ECAM, salvato prima di S3.
    ecam: Option<[u32; 2]>,
    /// Porte rivolte all'esterno, chiuse prima dei driver di avvio. Vero: lo schermo in uso è lì dietro.
    outside: Vec<(Bdf, bool)>,
    irqs: u64,
    next: u64,
}

static mut S: State = State {
    cfg: Cfg::Ports,
    topo: Topology::new(),
    ports: [const { None }; MAX_PORTS],
    devs: [const { None }; MAX_DEVS],
    grants: Grants::new(QUOTA_PAGES),
    kept: Vec::new(),
    ecam: None,
    irqs: 0,
    next: 0,
    outside: Vec::new(),
};

fn st() -> &'static mut State {
    // SAFETY: solo il core 0 (avvio, poi ciclo principale); l'interrupt tocca solo PCIE_IRQS.
    unsafe { &mut *addr_of_mut!(S) }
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
    let d = f.bdf;
    let (addr, data) = iommu::msi(d.rid(), id as u8, VEC as u8);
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

/// Legge da capo tutti i bus.
fn scan(s: &mut State) {
    if let Some(e) = find_ecam() {
        s.cfg = Cfg::Ecam(e);
    }
    let (first, last) = if let Cfg::Ecam(e) = s.cfg { (e.start_bus, e.end_bus) } else { (0, 255) };
    s.topo.clear();
    s.topo.scan(&mut s.cfg, first, last);
}

/// Controller Thunderbolt o USB4.
fn nhi(f: &Function) -> bool {
    (f.class, f.sub, f.prog_if) == (0x0C, 3, 0x40) || f.vendor == 0x8086 && haiku_tbolt::icm::family(f.device).is_some()
}

/// Prima di ogni driver PCI: le porte rivolte all'esterno del computer si chiudono, con ciò che hanno già
/// attaccato. Quei bus non sono dei driver di avvio e non fanno DMA; `init` poi li tratta come appena inseriti.
/// Dove la IOMMU manca, o non è sicura per quella porta, ciò che è già attaccato resta interno, con un avviso: spegnerlo
/// toglierebbe tastiera e disco a chi usa un dock. Chi arriva dopo resta bloccato.
pub fn early() {
    let s = st();
    scan(s);
    let facing: Vec<u16> = crate::battery::external_ports().iter().filter_map(|(bus, steps)| s.topo.follow(*bus, steps)).collect();
    let out = |i: u16| s.topo.outside(i, &facing, nhi);
    // Le porte dentro una già chiusa seguono lei.
    let ports: Vec<(u16, Function)> = (0..128)
        .filter(|&i| out(i) && !s.topo.ancestors(i).any(|a| s.topo.find(a.bdf).is_some_and(out)))
        .filter_map(|i| Some((i, *s.topo.get(i)?)))
        .filter(|(_, f)| f.secondary > f.bdf.bus)
        .collect();
    for (i, f) in ports {
        let below: Vec<Bdf> = s.topo.as_slice().filter(|g| (f.secondary..=f.subordinate).contains(&g.bdf.bus)).map(|g| g.bdf).collect();
        let who = format!("porta {} rivolta all'esterno, {} dispositivi", name(f.bdf), below.len());
        let root = s.topo.ancestors(i).last().map_or(f.bdf, |r| r.bdf);
        if !(iommu::wanted() && iommu::init() && covered(root, &f) && iommu::deny_buses(f.secondary, f.subordinate)) {
            if !below.is_empty() {
                log(format!("[avviso] PCIe: {}: senza protezione DMA valgono come interni\n", who));
            }
            continue;
        }
        let mut r = |x| s.cfg.read32(f.bdf, x);
        let open = [bar::mem_window(r(reg::MEM_WINDOW)), bar::pref_window(r(reg::PREF_WINDOW), r(reg::PREF_BASE_HI), r(reg::PREF_LIMIT_HI))];
        let screen = crate::fb::map_span().is_some_and(|(at, _)| open.iter().flatten().any(|w| (w.0..w.1).contains(&at)));
        pci::set_external(f.secondary, f.subordinate);
        log(format!(
            "[ok] PCIe: {}: chiusa prima dei driver, DMA negato dalla IOMMU{}{}\n",
            who,
            if screen { ", lo schermo è lì e resta acceso" } else { "" },
            if f.hotplug_port() { "" } else { ", senza hotplug: ciò che c'è resta spento" },
        ));
        s.outside.push((f.bdf, screen));
    }
}

/// Enumerazione, porte hotplug, protezione. Dopo `apic::init` e dopo i driver di avvio.
pub fn init() {
    let s = st();
    scan(s);
    let c = &mut s.cfg;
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
        // La IOMMU si cerca dalla porta sul bus 0 da cui passa tutto il traffico.
        let root = s.topo.ancestors(i).last().map_or(f.bdf, |r| r.bdf);
        let iommu = iommu::init() && covered(root, &f);
        // Nella prova un dock attaccato all'avvio si tratta come appena arrivato: QEMU non sa
        // inserire uno switch con dentro qualcosa.
        let there = s.topo.as_slice().any(|g| g.parent == i);
        // Con lo schermo dietro la porta non si tolgono indirizzi: resta com'è, ma senza DMA.
        let (out, screen) = s.outside.iter().find(|o| o.0 == f.bdf).map_or((cfg!(feature = "pcie-test"), false), |o| (true, o.1));
        let empty = !there || out && !screen;
        let mut p = Port { idx: i, at: n, f, x, iommu, slot: Slot::new(x.slot_cap, false, 0), arriving: None, boot: !empty, inside: s.topo.hotplug_port_of(i).is_some() };
        if empty {
            forget(c, &mut s.topo, &p);
            close(&p);
        }
        let (irq, acs) = arm(c, &mut p, !empty);
        log(format!(
            "[ok] hotplug: porta {} bus {}, eventi {}, ACS {}, {}; DMA esterno: {}\n",
            name(f.bdf),
            f.secondary,
            irq.unwrap_or("a lettura periodica"),
            if acs { "attivo" } else { "ASSENTE" },
            match (there, out, screen) {
                (false, ..) => "vuota",
                (_, true, false) => "occupata all'avvio (trattata come appena inserita)",
                (_, true, true) => "occupata all'avvio (lo schermo resta acceso, senza DMA)",
                _ => "occupata all'avvio (trattata come interna)",
            },
            if iommu { "IOMMU attiva, nessun accesso senza finestra" } else { "IOMMU assente o non sicura, sempre bloccato" },
        ));
        s.ports[n] = Some(p);
        n += 1;
    }
    #[cfg(feature = "pcie-test")]
    test::run();
    // Già attaccati da fuori all'accensione: pronti prima del file system, che può stare su uno di loro.
    if !s.outside.is_empty() {
        settle(|| false);
    }
}

/// Almeno una porta hotplug può dare finestre DMA: ciò che si collega da fuori può funzionare.
pub fn protected() -> bool {
    st().ports.iter().flatten().any(|p| p.iommu)
}

/// Una IOMMU accesa copre la porta `f`, che passa dalla porta `root` del bus 0.
fn covered(root: Bdf, f: &Function) -> bool {
    root.bus == 0 && iommu::covers(root.dev, root.func, f.secondary, f.subordinate)
}

/// Il bus dietro la porta non è dei driver di avvio, e non fa DMA.
fn close(p: &Port) {
    pci::set_external(p.f.secondary, p.f.subordinate);
    if p.iommu {
        iommu::deny_buses(p.f.secondary, p.f.subordinate);
    }
}

/// ACS: la porta scarta richieste con un mittente falso (un dispositivo che finge di stare sul bus 0
/// avrebbe il dominio di base) e non lascia parlare fra loro quelli sotto di lei.
fn isolate(c: &mut Cfg, f: &Function) -> bool {
    f.caps.acs.is_some_and(|at| {
        let want = caps::acs::isolation(c.read16(f.bdf, at + 4));
        c.write16(f.bdf, at + 6, want);
        want & caps::acs::SOURCE_VALIDATION != 0
    })
}

/// Accende gli eventi della porta. `known`: ciò che c'è sotto è già gestito; altrimenti si vedrà arrivare.
fn arm(c: &mut Cfg, p: &mut Port, known: bool) -> (Option<&'static str>, bool) {
    let (d, at) = (p.f.bdf, p.x.at);
    let status = c.read16(d, at + SLOT_STA);
    let acs = isolate(c, &p.f);
    p.slot = Slot::new(p.x.slot_cap, p.x.link.active.is_some(), if known { status } else { 0 });
    p.arriving = None;
    // Una porta dentro un dock è a sua volta un dispositivo esterno: niente interrupt.
    let irq = if p.inside { None } else { route_irq(c, &p.f) };
    // Gli eventi vecchi si cancellano, poi si accendono quelli nuovi.
    c.write16(d, at + SLOT_STA, status & sl::S_EVENTS);
    let ctl = p.slot.enable(c.read16(d, at + SLOT_CTL));
    slot_control(c, p, ctl);
    (irq, acs)
}

/// Toglie numeri di bus e indirizzi a ciò che sta sotto la porta, come se arrivasse ora.
fn forget(c: &mut Cfg, topo: &mut Topology<128>, p: &Port) {
    let mut below = Vec::new();
    topo.remove_below(p.idx, |f| below.push(*f));
    // Dal fondo: tolti i bus di un ponte, sotto di lui non si arriva più.
    below.sort_unstable_by_key(|f| core::cmp::Reverse(f.depth));
    for f in below {
        c.write16(f.bdf, reg::COMMAND, 0);
        if f.is_bridge() {
            c.write32(f.bdf, reg::BUSES, 0);
        }
    }
}

/// Registro dell'host bridge Intel che accende la finestra ECAM (basso, alto). Dopo S3 lo rimette il
/// firmware, ma non tutti lo fanno (SeaBIOS no): senza, ogni lettura delle porte andrebbe nel vuoto.
const ECAM_BASE: [u8; 2] = [0x60, 0x64];

/// Il registro, solo se dice proprio l'indirizzo della finestra che usiamo: altrove significa altro.
fn ecam_base(c: &Cfg) -> Option<[u32; 2]> {
    let Cfg::Ecam(e) = c else { return None };
    let v = ECAM_BASE.map(|r| pci::read(0, 0, 0, r));
    // Bit 0 = accesa, 1-2 = lunghezza (256, 128, 64 MB).
    let base = ((v[1] as u64) << 32 | v[0] as u64) & !0x3FF_FFFF;
    (pci::read(0, 0, 0, 0) & 0xFFFF == 0x8086 && v[0] & 1 != 0 && base == e.base).then_some(v)
}

/// Dopo S3 la finestra ECAM deve rispondere come le porte classiche, che non hanno bisogno di niente.
fn ecam_wake(s: &mut State) {
    let kept = s.ecam.take();
    if !matches!(s.cfg, Cfg::Ecam(_)) {
        return;
    }
    let host = Bdf::new(0, 0, 0);
    if s.cfg.read32(host, 0) == pci::read(0, 0, 0, 0) {
        return;
    }
    if let Some(v) = kept {
        // Prima la parte alta: la finestra si accende già al suo posto.
        pci::write(0, 0, 0, ECAM_BASE[1], v[1]);
        pci::write(0, 0, 0, ECAM_BASE[0], v[0]);
        if s.cfg.read32(host, 0) == pci::read(0, 0, 0, 0) {
            log("[ok] PCIe: finestra ECAM riaccesa dopo S3\n".into());
            return;
        }
    }
    s.cfg = Cfg::Ports;
    log("[avviso] PCIe: finestra ECAM persa dopo S3, si usano le porte classiche\n".into());
}

/// Prima di S3: ciò che è arrivato da fuori si lascia andare (i dischi scrivono ciò che hanno in
/// sospeso), e si salvano i ponti. Al risveglio tutto si ritrova come appena inserito.
pub fn sleep() {
    let s = st();
    if s.ports[0].is_none() {
        return;
    }
    for i in 0..MAX_PORTS {
        let Some(p) = s.ports[i].take() else { continue };
        if !p.boot {
            remove(s, &p, true);
        }
        s.ports[i] = Some(p);
    }
    s.ecam = ecam_base(&s.cfg);
    s.kept = s.topo.as_slice().filter(|f| f.is_bridge()).map(|f| (f.bdf, [0; KEEP.len()])).collect();
    for (d, k) in &mut s.kept {
        *k = KEEP.map(|r| s.cfg.read32(*d, r));
        k[KEEP.len() - 1] &= 0xFFFF; // solo Command
    }
}

/// Dopo S3 (`slept`) o una sospensione rifiutata. Prima di ogni altro driver.
pub fn wake(slept: bool) {
    if slept {
        iommu::wake();
    }
    let s = st();
    if s.ports[0].is_none() {
        return;
    }
    if slept {
        ecam_wake(s);
    }
    // Dall'alto verso il basso, nell'ordine dell'enumerazione.
    for (d, k) in core::mem::take(&mut s.kept) {
        for (r, v) in KEEP.into_iter().zip(k) {
            s.cfg.write32(d, r, v);
        }
    }
    for i in 0..MAX_PORTS {
        let Some(mut p) = s.ports[i].take() else { continue };
        let root = s.topo.ancestors(p.idx).last().map_or(p.f.bdf, |r| r.bdf);
        p.iommu = covered(root, &p.f);
        if !p.boot {
            close(&p);
        }
        let known = p.boot;
        arm(&mut s.cfg, &mut p, known);
        s.ports[i] = Some(p);
    }
    // Il disco di sistema deve esserci prima che qualcuno lo usi.
    if hotdisk::missing() {
        settle(|| !hotdisk::missing());
        if hotdisk::missing() {
            puts("[ERRORE] disco di sistema esterno non ritrovato dopo S3\n");
        }
    }
}

/// Aspetta che ciò che è già attaccato alle porte arrivi, o che `ok` sia vero; al massimo 8 secondi.
fn settle(ok: impl Fn() -> bool) {
    let start = timer::now_us();
    while !ok() && timer::now_us() < start + SETTLE_US {
        poll();
        // Due giri bastano a vedere chi c'è; poi si aspetta solo chi sta arrivando.
        if timer::now_us() > start + 3 * POLL_US && st().ports.iter().flatten().all(|p| p.arriving.is_none()) {
            break;
        }
        core::hint::spin_loop();
    }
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
            if s.devs.iter().flatten().any(|x| below(p, x.f.bdf) && matches!(&x.hot, Some(Hot::Disk(k)) if k.system)) {
                log(format!("[avviso] hotplug {}: c'è il disco di sistema, resta acceso\n", name(d)));
                p.slot.leaving = false;
                slot_control(&mut s.cfg, p, p.slot.power_on(ctl));
                return;
            }
            p.arriving = None;
            remove(s, p, true);
            slot_control(&mut s.cfg, p, p.slot.power_off(ctl));
            return;
        }
        Some(Event::Removed) => {
            p.arriving = None;
            p.boot = false;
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
        let first = Bdf::new(p.f.secondary, 0, 0);
        if s.cfg.read16(first, reg::VENDOR) != 0xFFFF {
            if s.cfg.read8(first, reg::HEADER) & 0x7F == 1 && now < t0 + SWITCH_US {
                return;
            }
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
/// Torna indirizzo e lunghezza della prima BAR di memoria (0 se manca), `None` se le BAR non entrano tutte.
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
                if first.1 == 0 {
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
    // Uno switch (dock): bus e indirizzi per tutto ciò che ha dentro, poi si guarda di nuovo.
    let dock = safe && s.topo.as_slice().any(|f| f.parent == p.idx && f.is_bridge());
    if dock {
        haiku_tbolt::pci::assign_dock(&mut Tree(&mut s.cfg), d.rid());
        s.topo.remove_below(p.idx, |_| {});
        s.topo.rescan_below(&mut s.cfg, p.idx);
    }
    // Finestra di memoria della porta, assegnata dal firmware.
    let (start, end) = bar::mem_window(s.cfg.read32(d, reg::MEM_WINDOW)).unwrap_or((0, 0));
    let mut w = bar::Window::new(start, end);
    if start != 0 {
        command(&mut s.cfg, d, reg::CMD_MEM, 0);
    }
    for i in 0..128u16 {
        let Some(f) = s.topo.get(i).copied().filter(|_| s.topo.ancestors(i).any(|a| a.bdf == d)) else { continue };
        describe(&f);
        let who = format!("{} {:04x}:{:04x}", name(f.bdf), f.vendor, f.device);
        if dock && f.is_bridge() {
            isolate(&mut s.cfg, &f);
            if f.secondary == 0 {
                log(format!("[avviso] hotplug: {} senza numeri di bus liberi, ciò che ha sotto resta spento\n", who));
            }
            continue;
        }
        let bars = if dock { placed(&mut s.cfg, &f) } else { assign_bars(&mut s.cfg, &f, &mut w) };
        let Some(k) = s.devs.iter().position(|x| x.is_none()) else {
            log(format!("[avviso] hotplug: {} non gestito, elenco pieno\n", who));
            continue;
        };
        let mut driver = None;
        if !(safe && dec.driver) {
            log(format!("[hotplug] aggiunto {}: BLOCCATO, senza IOMMU sicura niente DMA e niente driver\n", who));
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
        s.devs[k] = Some(Dev { f, driver, hot: None, arena: None });
        if let (true, Some(bar)) = (ready, bars) {
            attach(s, k, bar);
        }
    }
    if dock {
        inner(s, p);
    }
}

/// Le porte con slot di un dock appena arrivato: ciò che vi si collega dopo passa da `add`, come il dock.
fn inner(s: &mut State, p: &Port) {
    for i in 0..128u16 {
        let Some(f) = s.topo.get(i).copied().filter(|f| below(p, f.bdf) && f.hotplug_port() && f.secondary > f.bdf.bus) else { continue };
        let Some(x) = f.express else { continue };
        let Some(k) = s.ports.iter().enumerate().position(|(n, q)| q.is_none() && n != p.at) else {
            log(format!("[avviso] hotplug: porta {} del dock non seguita, elenco pieno\n", name(f.bdf)));
            continue;
        };
        let known = s.topo.as_slice().any(|g| g.parent == i);
        let mut q = Port { idx: i, at: k, f, x, iommu: p.iommu, slot: Slot::new(x.slot_cap, false, 0), arriving: None, boot: false, inside: true };
        let (_, acs) = arm(&mut s.cfg, &mut q, known);
        log(format!(
            "[ok] hotplug: porta {} dentro il dock, bus {}, ACS {}, {}\n",
            name(f.bdf),
            f.secondary,
            if acs { "attivo" } else { "ASSENTE" },
            if known { "occupata" } else { "vuota" },
        ));
        s.ports[k] = Some(q);
    }
}

/// `d` sta su uno dei bus dietro la porta `p`.
fn below(p: &Port, d: Bdf) -> bool {
    p.f.secondary != 0 && (p.f.secondary..=p.f.subordinate.max(p.f.secondary)).contains(&d.bus)
}

/// Configurazione vista da `haiku_tbolt::pci`.
struct Tree<'a>(&'a mut Cfg);

impl haiku_tbolt::pci::Cfg for Tree<'_> {
    fn read(&mut self, bdf: u16, r: u8) -> u32 {
        self.0.read32(Bdf::from_rid(bdf), r as u16)
    }
    fn write(&mut self, bdf: u16, r: u8, v: u32) {
        self.0.write32(Bdf::from_rid(bdf), r as u16, v);
    }
}

/// Prima BAR di memoria di un dispositivo già sistemato da `haiku_tbolt::pci`: indirizzo e lunghezza. Gli si toglie il
/// bus master, che avrà con la finestra. `None` se la memoria non è bastata.
fn placed(c: &mut Cfg, f: &Function) -> Option<(u64, u64)> {
    let d = f.bdf;
    let on = c.read16(d, reg::COMMAND) & reg::CMD_MEM != 0;
    command(c, d, 0, reg::CMD_MEM | reg::CMD_MASTER);
    // Le schede Realtek hanno prima una BAR di I/O.
    let first = (0..6u8).find_map(|i| {
        let r = reg::BAR0 + i as u16 * 4;
        let orig = c.read32(d, r);
        c.write32(d, r, u32::MAX);
        let probe = c.read32(d, r);
        c.write32(d, r, orig);
        // L'assegnazione mette le BAR a 64 bit sotto 4 GB: la parte alta è 0, la misura piena.
        let b = bar::decode(i, orig, probe, (orig & 7 == 4).then_some(u32::MAX)).filter(|b| !b.io)?;
        Some(((orig & !0xF) as u64, b.size))
    });
    if on {
        command(c, d, reg::CMD_MEM | reg::CMD_INTX_OFF, 0);
    }
    on.then_some(first.unwrap_or((0, 0)))
}

/// Driver di classe per il dispositivo `k` appena ammesso: NVMe, USB (xHCI) e schede di rete Ethernet.
fn attach(s: &mut State, k: usize, bar: (u64, u64)) {
    let Some(f) = s.devs[k].as_ref().map(|d| d.f) else { return };
    // Finestra, e quante delle sue pagine può prendere il driver.
    let (order, pages) = match (f.class, f.sub, f.prog_if) {
        (1, 8, 2) => (hotdisk::ORDER, hotdisk::HALF / 4096),
        (0x0C, 3, 0x30) => (USB_ORDER, 1 << USB_ORDER),
        (2, 0, _) => (nicpci::hot_order(), 1 << nicpci::hot_order()),
        _ => return,
    };
    let (b, rid) = (f.bdf, f.bdf.rid());
    let r = grant(s, rid, order, true).ok_or(haiku_blk::Error::Controller).and_then(|w| {
        let arena = Arc::new(Arena::new(w, pages));
        if let Some(d) = &mut s.devs[k] {
            d.arena = Some(arena.clone());
        }
        let mem = Mem::Window(arena);
        let dev = pci::Dev { bus: b.bus, dev: b.dev, func: b.func, vendor: f.vendor, class: f.class, sub: f.sub, prog_if: f.prog_if };
        if f.class == 2 {
            let n = nicpci::hot(dev, f.device, bar, mem).ok_or(haiku_blk::Error::Controller)?;
            log(format!("[ok] rete esterna {}: {} nella sua finestra\n", name(b), n.name()));
            return Ok(Hot::Net(hotnet::put(n.name(), n.mac(), hotnet::Card::Pcie(n))));
        }
        if f.class == 1 {
            return hotdisk::start(bar.0, bar.1, dev, w, mem, format!("est{}", k)).map(Hot::Disk);
        }
        let hc = Some(bar.0).filter(|&a| crate::blkdev::mapped(a, bar.1)).and_then(|a| xhci::Hc::hot(a, bar.1, mem));
        let id = usbhid::hot(hc.ok_or(haiku_blk::Error::Controller)?);
        log(format!("[ok] USB esterno {}: controller avviato nella sua finestra\n", name(b)));
        Ok(Hot::Usb(id))
    });
    let Some(d) = &mut s.devs[k] else { return };
    match r {
        Ok(h) => d.hot = Some(h),
        Err(e) => {
            if let Some(m) = &mut d.driver {
                m.stop();
            }
            let arena = d.arena.take();
            command(&mut s.cfg, b, 0, reg::CMD_MASTER);
            revoke(s, rid, arena);
            log(format!("[errore] hotplug {}: il dispositivo non parte ({:?}), finestra revocata\n", name(b), e));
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
    // Un dock porta via anche le sue porte.
    for i in 0..MAX_PORTS {
        if s.ports[i].as_ref().is_some_and(|q| q.inside && below(p, q.f.bdf)) {
            s.ports[i] = None;
        }
    }
    for i in 0..MAX_DEVS {
        if !s.devs[i].as_ref().is_some_and(|x| below(p, x.f.bdf)) {
            continue;
        }
        let Some(mut x) = s.devs[i].take() else { continue };
        // Prima il driver, con i registri ancora leggibili: spegne il controller e libera i suoi buffer.
        match x.hot.take() {
            Some(Hot::Disk(d)) => d.eject(asked),
            Some(Hot::Usb(id)) => usbhid::unplug(id),
            Some(Hot::Net(k)) => drop(hotnet::take(k)), // `Drop` del driver: bus master spento
            None => {}
        }
        if let Some(m) = &mut x.driver {
            m.stop();
        }
        // Se il dispositivo c'è ancora, smette di fare DMA; se è già via, la scrittura cade nel vuoto.
        command(&mut s.cfg, x.f.bdf, 0, reg::CMD_MASTER | reg::CMD_MEM);
        let n = revoke(s, x.f.bdf.rid(), x.arena.take());
        log(format!("[hotplug] rimosso {}: driver fermo, finestre revocate {}\n", name(x.f.bdf), n));
    }
    s.topo.remove_below(p.idx, |_| {});
    close(p);
    // Porta vuota: può di nuovo mandare i propri interrupt (sono scritture in memoria), e far passare il
    // traffico di ciò che arriverà.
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
        revoke(s, rid, None);
        return None;
    }
    command(&mut s.cfg, Bdf::from_rid(rid), reg::CMD_MASTER, 0);
    Some(pa)
}

/// Toglie tutte le finestre: prima l'IOMMU, poi pagine azzerate e liberate. Se l'IOMMU non conferma, o
/// un driver tiene ancora un pezzo di `arena`, le pagine non si riusano più.
fn revoke(s: &mut State, rid: u16, arena: Option<Arc<Arena>>) -> usize {
    let (done, idle) = (iommu::revoke(rid), arena.is_none_or(|a| a.idle()));
    if !done || !idle {
        log(format!("[ERRORE] finestra di {:04x} ancora in uso ({}), le pagine non si riusano\n", rid, if done { "driver" } else { "IOMMU" }));
    }
    let safe = done && idle;
    s.grants.revoke(rid, |g| {
        if !safe {
            return;
        }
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
    /// Switch di un dock, dal lato del computer (`x3130-upstream` di QEMU).
    const DOCK: u32 = 0x8232_104C;
    /// Bus del primo dock, finché il secondo in fila non deve comparire (0 = si vede tutto).
    static FIRST: AtomicU64 = AtomicU64::new(0);

    /// QEMU non sa inserire uno switch pieno: il secondo c'è dall'avvio, e non risponde finché la prova non lo «collega».
    pub fn hidden(c: &Cfg, f: Bdf) -> bool {
        let first = FIRST.load(Ordering::Relaxed) as u8;
        // SAFETY: finestra ECAM verificata mappata in `find_ecam`.
        first != 0 && f.bus > first && c.at(f, 0).is_some_and(|a| unsafe { core::ptr::read_volatile(a as *const u32) } == DOCK)
    }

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
        if crate::amdvi::on() {
            return true; // l'unità AMD di QEMU 8.2 non scrive mai il registro dei guasti
        }
        let mut hit = false;
        while let Some((r, _, a, w)) = iommu::take_fault() {
            hit |= r == rid && a == pa && w == write;
        }
        hit
    }

    /// Il dispositivo manda un interrupt con indirizzo e dato scelti da lui, come farebbe uno ostile (`edu` ha un
    /// MSI). Vero se il vettore dell'hotplug è scattato.
    fn forge(s: &mut State, f: &Function, b: u64, (addr, data): (u64, u32)) -> bool {
        let Some(at) = f.caps.msi else { return true };
        let (d, ctl) = (f.bdf, s.cfg.read16(f.bdf, at + 2));
        s.cfg.write32(d, at + 4, addr as u32);
        s.cfg.write32(d, at + 8, (addr >> 32) as u32);
        s.cfg.write16(d, at + msi::msi_layout(ctl).0, data as u16);
        s.cfg.write16(d, at + 2, ctl & !(7 << 4) | msi::MSI_ENABLE);
        let before = PCIE_IRQS.load(Ordering::Relaxed);
        wr32(b + 0x60, 1);
        let end = timer::now_us() + 20_000;
        while timer::now_us() < end && PCIE_IRQS.load(Ordering::Relaxed) == before {
            core::hint::spin_loop();
        }
        wr32(b + 0x64, 1);
        s.cfg.write16(d, at + 2, ctl & !msi::MSI_ENABLE);
        PCIE_IRQS.load(Ordering::Relaxed) != before
    }

    /// Interrupt falsi, con il bus master acceso. Ogni rifiuto ha accanto un caso che passa: la prova vale.
    fn interrupts(s: &mut State, f: &Function, b: u64) {
        // SAFETY: APIC locale attivo e mappato (`route_irq`).
        let me = (unsafe { core::ptr::read_volatile((crate::apic::base() + 0x20) as *const u32) } >> 24) as u8;
        let (plain, port) = (msi::x86_message(me, VEC as u8), s.ports.iter().flatten().next().map(|p| p.f.bdf.rid()));
        command(&mut s.cfg, f.bdf, reg::CMD_MASTER, 0);
        if !s.devs.iter().flatten().any(|d| d.f.bdf == f.bdf && d.driver.is_some()) {
            let got = forge(s, f, b, plain);
            log(format!("[misura] senza IOMMU un interrupt falso {}\n", if got { "arriva" } else { "non arriva" }));
        } else if crate::amdvi::on() {
            result(!forge(s, f, b, plain), "interrupt falso scartato");
        } else {
            while iommu::take_fault().is_some() {}
            let own = forge(s, f, b, iommu::msi(f.bdf.rid(), me, VEC as u8));
            let stolen = forge(s, f, b, iommu::msi(port.unwrap_or(0), me, VEC as u8));
            let fault = matches!(iommu::take_fault(), Some((r, 0x20..=0x26, _, _)) if r == f.bdf.rid());
            result(own && !stolen && fault, "interrupt falso scartato: la voce di un altro non vale, guasto registrato");
            let none = forge(s, f, b, (0xFEE0_0000 | 200 << 5 | 3 << 3, 0));
            result(!none && iommu::take_fault().is_some(), "interrupt falso scartato: voce vuota");
            // La specifica lo rifiuta (CFI spento), QEMU 8.2 no.
            let got = forge(s, f, b, plain);
            log(format!("[misura] interrupt falso nella forma vecchia: {}\n", if got { "passa (emulazione)" } else { "scartato" }));
        }
        command(&mut s.cfg, f.bdf, 0, reg::CMD_MASTER);
        while iommu::take_fault().is_some() {}
    }

    fn edu(s: &mut State, f: Function) {
        let rid = f.bdf.rid();
        let b = (s.cfg.read32(f.bdf, reg::BAR0) & !0xF) as u64;
        wr32(b + 4, 0x1234_5678);
        result(rd32(b + 4) == !0x1234_5678, "BAR assegnata, il dispositivo risponde");
        interrupts(s, &f, b);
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
            result(r && w && read && write && is(probe, 0xCC), if crate::amdvi::on() { "senza finestra DMA rifiutato" } else { "senza finestra DMA rifiutato, guasti di lettura e scrittura registrati" });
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
            let n = revoke(s, rid, None);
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

    fn externals() -> usize {
        crate::kfs::disks().iter().filter(|e| e.external && !e.dead).count()
    }

    /// Un secondo SSD si collega al dock già acceso, e se ne va: il resto del dock non se ne accorge.
    fn second(before: usize) {
        puts("[pcie-test] dock aggiungi\n");
        let came = until(|_| (externals() == before + 1).then_some(()));
        let mut b = alloc::vec![0u8; 4096];
        let last = crate::kfs::disks().iter().filter(|e| e.external && !e.dead).last().map(|e| e.dev.clone());
        let read = last.is_some_and(|d| d.borrow_mut().read(0, &mut b).is_ok()) && b.starts_with(b"HAIKU-SECONDA-FILA");
        result(came.is_some() && read && iommu::take_fault().is_none(), "dock già collegato: il secondo SSD arriva e si legge");
        puts("[pcie-test] dock togli\n");
        let gone = until(|_| (externals() == before).then_some(()));
        result(gone.is_some() && st().ports.iter().flatten().any(|p| p.inside), "secondo SSD tolto, il resto del dock resta");
    }

    /// Un dock in fila a un altro. Nel primo c'è una scheda di rete; il secondo, collegato dopo, ne ha una sua, un SSD e una
    /// porta vuota. Con AMD il secondo va via da solo; con Intel lo porta via il primo: la VT-d di
    /// QEMU 8.2 tiene puntatori agli switch tolti, e cade alla prima invalidazione dopo.
    fn chain() {
        let inside = || st().ports.iter().flatten().filter(|p| p.inside).count();
        let works = |n: usize| {
            let v = hotnet::cards();
            v.len() == n && v.into_iter().all(hotnet::answers)
        };
        let quiet = || iommu::take_fault().is_none();
        let (ports, root) = (inside(), st().ports.iter().flatten().find(|p| !p.inside).map(|p| (p.f.secondary, p.f.subordinate)));
        result(works(1) && externals() == 0 && quiet(), "dock: la scheda di rete manda e riceve dalla sua finestra");
        // Il cavo del secondo dock: lo switch ora risponde, e la sua porta lo vede arrivare.
        FIRST.store(0, Ordering::Relaxed);
        let s = st();
        for i in 0..MAX_PORTS {
            let Some(mut p) = s.ports[i].take() else { continue };
            if p.inside && s.cfg.read32(Bdf::new(p.f.secondary, 0, 0), 0) == DOCK {
                arm(&mut s.cfg, &mut p, false);
            }
            s.ports[i] = Some(p);
        }
        let came = until(|_| (externals() == 1 && hotnet::cards().len() == 2).then_some(()));
        let fits = root.is_some_and(|(a, b)| st().ports.iter().flatten().all(|p| !p.inside || a < p.f.secondary && p.f.subordinate <= b));
        result(came.is_some() && inside() > ports && fits, "secondo dock in fila: arriva, con bus dentro quelli del primo");
        result(works(2) && quiet(), "secondo dock: le due schede di rete rispondono");
        disk(1);
        second(1);
        if crate::amdvi::on() {
            puts("[pcie-test] togli il secondo dock\n");
            let gone = until(|_| (externals() == 0 && hotnet::cards().len() == 1 && inside() == ports).then_some(()));
            result(gone.is_some() && works(1) && quiet(), "secondo dock tolto: il primo resta e la sua rete va");
        }
    }

    /// Una nota senza fine, fatta nel giro del motore.
    struct Nota(usize);
    impl haudio::engine::Play for Nota {
        fn play(&mut self, out: &mut [i32], ch: usize) -> bool {
            for f in out.chunks_exact_mut(ch) {
                f.fill(if self.0 % 48 < 24 { 1 << 28 } else { -1 << 28 });
                self.0 += 1;
            }
            true
        }
    }

    /// La scheda audio del dock suona due secondi senza vuoti, e resta accesa: verrà staccata mentre suona. La
    /// velocità non si giudica: qui l'emulatore può restare indietro (la misura `test-audio.sh`, da sola).
    fn sound() {
        usbhid::sounds();
        let cfg = haudio::hal::Config::new(crate::snd::RATE, 2, haudio::fmt::Fmt::S32);
        let on = crate::snd::with(|e| {
            let d = e.ports().find(|p| !p.2.input).map(|p| p.0)?;
            Some((d, e.attach(crate::snd::SYSTEM, haudio::engine::To::Port(d), cfg, haudio::engine::Source::Live(alloc::boxed::Box::new(Nota(0)))).ok()?))
        });
        let Some((d, id)) = on.flatten() else { return result(false, "dock: scheda audio assente") };
        let end = timer::now_us() + 2_000_000;
        while timer::now_us() < end {
            crate::snd::poll();
            crate::apic::idle();
        }
        let (frames, xruns) = crate::snd::with(|e| Some((e.status(id)?.frames, e.health(d)?.xruns))).flatten().unwrap_or((0, 1));
        log(format!("[misura] audio dietro il dock: {} fotogrammi in 2 s, vuoti {}\n", frames, xruns));
        result(frames > crate::snd::RATE as u64 / 2 && xruns == 0 && iommu::take_fault().is_none(), "dock: la scheda audio suona, nessun accesso fuori dalla finestra");
    }

    /// Dock: tastiera e chiavetta dietro il suo controller USB.
    fn usb() {
        result(usbhid::inputs() == 1, "dock: tastiera USB accesa");
        let mut b = [0u8; 512];
        let read = usbhid::disks().first().and_then(|d| usbhid::with_disk(d.0, |hc, m| m.read(hc, 0, &mut b)));
        result(matches!(read, Some(Ok(_))) && &b[3..11] == b"HAIKUUSB", "dock: chiavetta USB letta");
        // La stampante risponde con le sue capacità (`[stampa]` nel log): invii e letture di `usbflow.rs`.
        let end = timer::now_us() + 5_000_000;
        while timer::now_us() < end {
            usbhid::byte();
        }
        result(iommu::take_fault().is_none(), "dock: nessun accesso USB fuori dalla finestra");
    }

    /// Due giri di inserimento e rimozione comandati dallo script via QMP.
    pub fn run() {
        FIRST.store(st().ports.iter().flatten().next().map_or(0, |p| p.f.secondary as u64), Ordering::Relaxed);
        for round in 1..=2 {
            log(format!("[pcie-test] pronto {}\n", round));
            let Some(f) = until(|s| s.devs.iter().flatten().map(|d| d.f).next()) else {
                return result(false, "nessun dispositivo inserito");
            };
            if round == 1 {
                log(format!("[pcie-test] interrupt hotplug ricevuti: {}\n", PCIE_IRQS.load(Ordering::Relaxed)));
            }
            let (dock, net) = (st().devs.iter().flatten().count() > 1, f.class == 2);
            if net {
                chain();
            }
            if dock {
                usb();
                second(1);
                result(usbhid::inputs() == 1, "dock: la tastiera c'è ancora");
                sound();
            }
            let kept = if net {
                None
            } else if (f.vendor, f.device) == EDU {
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
            if dock {
                result(usbhid::disks().is_empty() && usbhid::inputs() == 0 && crate::snd::names().is_empty(), "dock tolto: niente più USB, né scheda audio");
                result(!st().ports.iter().flatten().any(|p| p.inside), "dock tolto: le sue porte non ci sono più");
                break;
            }
            if net {
                result(hotnet::cards().is_empty() && externals() == 0 && !st().ports.iter().flatten().any(|p| p.inside), "dock in fila tolti: niente più rete, dischi e porte");
                break;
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
