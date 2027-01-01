//! Schede di rete PCI dei driver sans-io (`nicdrv/`): RTL8139, PCnet, igb,
//! igc, e1000e, r8169, r8125. Ogni scheda parte
//! dentro la sua corazza (`haiku_nicdrv::cage`): il driver tocca solo i registri del suo elenco e la
//! sua zona DMA. Le schede di rete che nessun driver prende vengono riconosciute col catalogo
//! (ID da Linux) e il registro dice quale famiglia serve e cosa manca. docs/rete-driver-linux.md.
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{fence, Ordering};

use haiku_net::MTU as FRAME_MAX;
use haiku_nicdrv::cage::{Cage, Policy};
use haiku_nicdrv::catalog;
use haiku_nicdrv::{e1000e, igb, pcnet, r8169, rtl8139, Error, Hw, Nic, W};

use crate::blkdev::{window, Dma, Mem};
use crate::console::{put_dec, puts};
use crate::io::{inb, inl, inw, outb, outl, outw};
use crate::nic::Port;
use crate::{pci, timer};

/// Registri della scheda (porte I/O o memoria) e zona DMA, come li vede un driver sans-io.
pub struct KHw {
    dev: pci::Dev,
    io: Option<u16>,
    mmio: usize,
    dma: Dma,
    /// Chi aspetta può cedere il posto (`fibra.rs`).
    calm: bool,
}

impl KHw {
    /// Per i driver che aspettano a lungo su una fibra.
    pub fn calm(mut self) -> KHw {
        self.calm = true;
        self
    }
}

/// Toglie il bus master: da qui la scheda non scrive più in memoria, qualunque cosa stesse facendo.
pub fn quiet(d: pci::Dev) {
    pci::write(d.bus, d.dev, d.func, 4, pci::read(d.bus, d.dev, d.func, 4) & 0xffff & !4);
    // La lettura aspetta che le scritture già partite siano arrivate.
    pci::read(d.bus, d.dev, d.func, 4);
}

impl Drop for KHw {
    /// La zona DMA torna a tutti (avvio fallito, scheda spenta): prima la scheda deve smettere di usarla.
    fn drop(&mut self) {
        quiet(self.dev);
    }
}

impl Hw for KHw {
    fn read(&mut self, w: W, off: u32) -> u32 {
        unsafe {
            match (self.io, w) {
                (Some(p), W::B8) => inb(p + off as u16) as u32,
                (Some(p), W::B16) => inw(p + off as u16) as u32,
                (Some(p), W::B32) => inl(p + off as u16),
                (None, W::B8) => read_volatile((self.mmio + off as usize) as *const u8) as u32,
                (None, W::B16) => read_volatile((self.mmio + off as usize) as *const u16) as u32,
                (None, W::B32) => read_volatile((self.mmio + off as usize) as *const u32),
            }
        }
    }
    fn write(&mut self, w: W, off: u32, v: u32) {
        // Le scritture in memoria del driver devono arrivare prima del campanello.
        fence(Ordering::SeqCst);
        unsafe {
            match (self.io, w) {
                (Some(p), W::B8) => outb(p + off as u16, v as u8),
                (Some(p), W::B16) => outw(p + off as u16, v as u16),
                (Some(p), W::B32) => outl(p + off as u16, v),
                (None, W::B8) => write_volatile((self.mmio + off as usize) as *mut u8, v as u8),
                (None, W::B16) => write_volatile((self.mmio + off as usize) as *mut u16, v as u16),
                (None, W::B32) => write_volatile((self.mmio + off as usize) as *mut u32, v),
            }
        }
    }
    fn dma_base(&self) -> u64 {
        self.dma.phys
    }
    fn dma_len(&self) -> usize {
        self.dma.len()
    }
    fn dma_read(&mut self, off: usize, out: &mut [u8]) {
        if off + out.len() <= self.dma.len() {
            fence(Ordering::SeqCst);
            unsafe { core::ptr::copy_nonoverlapping((self.dma.phys as usize + off) as *const u8, out.as_mut_ptr(), out.len()) };
        }
    }
    fn dma_write(&mut self, off: usize, data: &[u8]) {
        if off + data.len() <= self.dma.len() {
            unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), (self.dma.phys as usize + off) as *mut u8, data.len()) };
            fence(Ordering::SeqCst);
        }
    }
    fn now_us(&mut self) -> u64 {
        // L'ora di prima della pausa: chi aspetta guarda ancora una volta prima di dire che il tempo è finito.
        let t = timer::now_us();
        if self.calm {
            crate::fibra::pass(t);
        }
        t
    }
}

type Caged = Cage<KHw>;

/// Un driver nella corazza, visto dal registro delle schede (`nic.rs`).
struct CagedNic<N: Nic> {
    n: N,
    cage: fn(&mut N) -> &mut Caged,
    told: bool,
}

impl<N: Nic> CagedNic<N> {
    /// Corazza chiusa: la scheda resta muta e il registro lo dice una volta.
    fn closed(&mut self) -> bool {
        let c = (self.cage)(&mut self.n);
        if !c.stopped() {
            return false;
        }
        if !self.told {
            self.told = true;
            puts("[rete] corazza chiusa: ");
            puts(c.policy().name);
            if let Some(f) = c.last_fault() {
                puts(if f.dma { " DMA fuori zona a " } else if f.write { " scrittura vietata in " } else { " lettura vietata in " });
                puts("0x");
                put_hex16(f.off as u16);
            }
            puts(", scheda ferma\n");
        }
        true
    }
}

impl<N: Nic + 'static> Port for CagedNic<N> {
    fn name(&self) -> &'static str {
        self.n.name()
    }
    fn mac(&self) -> [u8; 6] {
        self.n.mac()
    }
    fn tx(&mut self, frame: &[u8]) -> bool {
        !self.closed() && self.n.send(frame)
    }
    fn rx(&mut self, out: &mut [u8; FRAME_MAX], _us: u64) -> Option<usize> {
        if self.closed() {
            return None;
        }
        self.n.recv(out)
    }
}

/// Schede che altri driver del kernel prendono già (vnet.rs, e1000.rs).
const ELSEWHERE: &[(u16, u16)] = &[(0x1AF4, 0x1000), (0x1AF4, 0x1041), (0x8086, 0x100E), (0x8086, 0x100F), (0x8086, 0x1004)];

/// BAR `n`: porta I/O o indirizzo fisico di memoria (32 o 64 bit).
fn bar(d: pci::Dev, n: u8) -> (bool, u64) {
    let r = 0x10 + 4 * n;
    let lo = pci::read(d.bus, d.dev, d.func, r);
    if lo & 1 != 0 {
        return (true, (lo & 0xFFFC) as u64);
    }
    let hi = if lo & 0x6 == 0x4 { pci::read(d.bus, d.dev, d.func, r + 4) } else { 0 };
    (false, (hi as u64) << 32 | (lo & 0xFFFF_FFF0) as u64)
}

fn order_for(len: usize) -> usize {
    let mut o = 0;
    while 4096 << o < len {
        o += 1;
    }
    o
}

/// Prima BAR di memoria della scheda (le Realtek PCIe hanno l'I/O in BAR0 e la memoria in BAR2).
fn mem_bar(d: pci::Dev) -> Option<u8> {
    (0..6).find(|&n| {
        let (io, base) = bar(d, n);
        !io && base != 0
    })
}

/// Registri e DMA per la scheda: `io` vuole la BAR0 di I/O, altrimenti BAR0 di memoria lunga `len`.
pub fn machine(d: pci::Dev, io: bool, len: u64, dma: usize) -> Option<KHw> {
    machine_bar(d, 0, io, len, dma)
}

/// Dove sta una scheda. `outside`: arrivata da fuori a sistema acceso; vale solo la sua BAR di memoria già misurata
/// (indirizzo, lunghezza), e la memoria viene dalla finestra che la IOMMU le concede.
struct Place {
    d: pci::Dev,
    outside: Option<((u64, u64), Mem)>,
}

impl Place {
    fn machine(&self, io: bool, len: u64, dma: usize) -> Option<KHw> {
        if self.outside.is_some() { self.memory(io, len, dma) } else { machine(self.d, io, len, dma) }
    }
    fn machine_mem(&self, len: u64, dma: usize) -> Option<KHw> {
        if self.outside.is_some() { self.memory(false, len, dma) } else { machine_mem(self.d, len, dma) }
    }
    fn memory(&self, io: bool, len: u64, dma: usize) -> Option<KHw> {
        let ((base, size), mem) = self.outside.as_ref()?;
        // Oltre la sua BAR ci sono i registri di un altro dispositivo.
        if io || *size < len {
            return None;
        }
        open(self.d, None, window(*base, len)?, mem.alloc(order_for(dma))?)
    }
}

/// Come `machine`, con la prima BAR di memoria.
pub fn machine_mem(d: pci::Dev, len: u64, dma: usize) -> Option<KHw> {
    machine_bar(d, mem_bar(d)?, false, len, dma)
}

fn machine_bar(d: pci::Dev, n: u8, io: bool, len: u64, dma: usize) -> Option<KHw> {
    let (is_io, base) = bar(d, n);
    if is_io != io || base == 0 {
        return None;
    }
    let Some(mmio) = (if io { Some(0) } else { window(base, len) }) else {
        puts("[rete] BAR fuori dalla mappa\n");
        return None;
    };
    open(d, io.then_some(base as u16), mmio, Dma::new(order_for(dma))?)
}

/// I/O o memoria, più bus master per il DMA.
fn open(d: pci::Dev, io: Option<u16>, mmio: usize, dma: Dma) -> Option<KHw> {
    let cmd = pci::read(d.bus, d.dev, d.func, 0x04);
    pci::write(d.bus, d.dev, d.func, 0x04, cmd & 0xFFFF | if io.is_some() { 0x5 } else { 0x6 });
    Some(KHw { dev: d, io, mmio, dma, calm: false })
}

fn report(name: &str, e: Error) {
    puts("[rete] ");
    puts(name);
    puts(match e {
        Error::Reset => ": reset non finito\n",
        Error::Dma => ": zona DMA non adatta\n",
        Error::Init => ": la scheda non risponde all'avvio\n",
        Error::Mac => ": MAC non valido\n",
    });
}

fn start<N: Nic + 'static>(
    hw: Option<KHw>,
    policy: Policy,
    init: impl FnOnce(Caged) -> Result<N, Error>,
    cage: fn(&mut N) -> &mut Caged,
    name: &str,
) -> Option<Box<dyn Port>> {
    match init(Cage::new(hw?, policy)) {
        Ok(n) => {
            puts("[ok] ");
            puts(name);
            puts(": nella corazza\n");
            Some(Box::new(CagedNic { n, cage, told: false }))
        }
        Err(e) => {
            report(name, e);
            None
        }
    }
}

fn put_hex16(x: u16) {
    const H: &[u8; 16] = b"0123456789abcdef";
    let s: [u8; 4] = core::array::from_fn(|j| H[(x >> (12 - 4 * j) & 0xF) as usize]);
    puts(core::str::from_utf8(&s).unwrap_or("?"));
}

fn put_id(v: u16, d: u16) {
    put_hex16(v);
    puts(":");
    put_hex16(d);
}

/// Avviso per i modelli mai provati su hardware vero o in QEMU.
fn unverified(name: &str, ok: &[(u16, u16)], key: (u16, u16)) {
    if !ok.contains(&key) {
        puts("[rete] ");
        puts(name);
        puts(" ");
        put_id(key.0, key.1);
        puts(": modello da verificare su hardware vero\n");
    }
}

/// Il driver della scheda `key`, acceso: `None` se non ce n'è uno, `Some(None)` se c'è ma non parte.
fn drive(at: &Place, key: (u16, u16)) -> Option<Option<Box<dyn Port>>> {
    let (v, id) = key;
    let family = catalog::pci(v, id).map(|f| f.linux);
    Some(if rtl8139::IDS.contains(&key) {
        start(at.machine(true, 0x100, rtl8139::DMA_LEN), rtl8139::POLICY, rtl8139::Rtl8139::init, rtl8139::Rtl8139::hw, "rtl8139")
    } else if pcnet::IDS.contains(&key) {
        start(at.machine(true, 0x20, pcnet::DMA_LEN), pcnet::POLICY, pcnet::Pcnet::init, pcnet::Pcnet::hw, "pcnet")
    } else if igb::IDS.contains(&key) {
        unverified("igb", igb::VERIFIED, key);
        start(at.machine(false, 0x2_0000, igb::DMA_LEN), igb::POLICY, igb::Igb::init, igb::Igb::hw, "igb")
    } else if igb::IDS_IGC.contains(&key) {
        unverified("igc", &[], key);
        start(at.machine(false, 0x2_0000, igb::DMA_LEN), igb::POLICY_IGC, igb::Igb::init_igc, igb::Igb::hw, "igc")
    } else if family == Some("ethernet/intel/e1000e") {
        unverified("e1000e", e1000e::VERIFIED, key);
        let kind = e1000e::variant(id);
        start(at.machine(false, 0x2_0000, e1000e::DMA_LEN), e1000e::POLICY, |hw| e1000e::E1000e::init(hw, kind), e1000e::E1000e::hw, "e1000e")
    } else if family == Some("ethernet/realtek/r8169") && !r8169::EXCLUDED.contains(&key) {
        unverified("r8169", r8169::VERIFIED, key);
        let mem = |len| at.machine_mem(len, r8169::DMA_LEN);
        if r8169::MULTI.contains(&key) {
            start(mem(0x1_0000), r8169::POLICY_MULTI, |hw| r8169::R8169::init(hw, true), r8169::R8169::hw, "r8125")
        } else {
            let hw = at.machine(true, 0x100, r8169::DMA_LEN).or_else(|| mem(0x100));
            start(hw, r8169::POLICY, |hw| r8169::R8169::init(hw, false), r8169::R8169::hw, "r8169")
        }
    } else {
        return None;
    })
}

/// Pagine (2^n) che bastano al più grande dei driver delle schede esterne.
#[cfg(target_arch = "x86_64")]
pub fn hot_order() -> usize {
    order_for(igb::DMA_LEN.max(e1000e::DMA_LEN).max(r8169::DMA_LEN))
}

/// Scheda arrivata a sistema acceso (`pcie.rs`): registri in `bar` (indirizzo, lunghezza), memoria solo da `mem`.
#[cfg(target_arch = "x86_64")]
pub fn hot(d: pci::Dev, id: u16, bar: (u64, u64), mem: Mem) -> Option<Box<dyn Port>> {
    let p = drive(&Place { d, outside: Some((bar, mem)) }, (d.vendor, id));
    if p.is_none() {
        tell(d.vendor, id, d.class, d.sub);
    }
    p.flatten()
}

/// Cerca le schede dei driver sans-io e le avvia; per ogni altra scheda di rete o modem PCI
/// scrive cosa è e cosa manca. `rtl8168`: la prima RTL8168 è già di `r8169.rs`
/// (8168g e h, con l'avvio completo); le altre revisioni e le altre schede partono qui.
pub fn probe(mut rtl8168: bool) -> Vec<Box<dyn Port>> {
    let mut found = Vec::new();
    pci::scan(|d| {
        let id = (pci::read(d.bus, d.dev, d.func, 0) >> 16) as u16;
        found.push((d, d.vendor, id));
    });
    let mut ports = Vec::new();
    for (d, v, id) in found {
        let key = (v, id);
        if key == (0x10EC, 0x8168) && core::mem::take(&mut rtl8168) {
            continue;
        }
        match drive(&Place { d, outside: None }, key) {
            Some(p) => ports.extend(p),
            None if !ELSEWHERE.contains(&key) && !crate::wifi::present(key) => tell(v, id, d.class, d.sub),
            None => {}
        }
    }
    ports
}

/// Schede trovate senza driver, per Impostazioni › Rete.
static mut SENZA: Vec<String> = Vec::new();

pub fn senza_driver() -> Vec<String> {
    // SAFETY: solo core 0: avvio (`probe`) e ciclo principale (`hot`, Impostazioni).
    unsafe { (*core::ptr::addr_of!(SENZA)).clone() }
}

/// Scheda senza driver: famiglia Linux, licenza, firmware e cosa serve.
fn tell(v: u16, id: u16, class: u8, sub: u8) {
    let fam = catalog::pci(v, id);
    let kind = fam.map(|f| f.kind).or_else(|| catalog::pci_class(class, sub));
    let Some(kind) = kind else { return };
    let t = match fam {
        Some(f) => format!("{} {v:04x}:{id:04x} · {} · {}", kind.name(), f.linux, catalog::advice(f)),
        None => format!("{} {v:04x}:{id:04x} · sconosciuta al catalogo", kind.name()),
    };
    // SAFETY: come sopra.
    let list = unsafe { &mut *core::ptr::addr_of_mut!(SENZA) };
    if !list.contains(&t) {
        list.push(t);
    }
    puts("[rete] ");
    puts(kind.name());
    puts(" ");
    put_id(v, id);
    match fam {
        Some(f) => {
            puts(": famiglia Linux ");
            puts(f.linux);
            puts(", ");
            puts(catalog::advice(f));
            puts("\n");
        }
        None => puts(": sconosciuta al catalogo\n"),
    }
}

/// Riga del registro all'avvio: quante schede conosce il catalogo.
pub fn banner() {
    let (p, u) = catalog::counts();
    puts("[ok] catalogo schede di rete: ");
    put_dec(p as u32);
    puts(" ID PCI, ");
    put_dec(u as u32);
    puts(" ID USB (Linux v7.4 e kernel derivati)\n");
}
