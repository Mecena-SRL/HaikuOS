//! La rete del kernel a 32 bit: le schede dei driver comuni (`e1000.rs`, `nicpci.rs`), ognuna col suo DHCP.
//! Offre a `netio.rs` (comune) ciò che il 64 bit gli dà da `nic.rs`, senza fusione, hotspot né core di rete.
use alloc::boxed::Box;
use alloc::vec::Vec;
use haiku_net::{Link, MTU as FRAME_MAX};
use haiku_router::fuse::{Class, Medium, Prefer};

#[path = "../../kernel/src/porta.rs"]
mod porta;
pub use porta::Port;

pub struct PortNic {
    pub port: Box<dyn Port>,
}

impl haiku_net::Nic for PortNic {
    fn mac(&self) -> [u8; 6] {
        self.port.mac()
    }
    fn tx(&mut self, frame: &[u8]) -> bool {
        self.port.tx(frame)
    }
    fn rx(&mut self, out: &mut [u8; FRAME_MAX]) -> Option<usize> {
        let n = self.port.rx(out, 0)?;
        crate::rng::stir(n as u64);
        Some(n)
    }
}

pub struct Iface {
    pub name: &'static str,
    pub link: Link<PortNic>,
    /// Ha già detto il suo indirizzo sulla seriale.
    told: bool,
}

/// La scheda come la mostra Impostazioni › Rete.
pub struct FuseInfo {
    pub name: &'static str,
    pub medium: Medium,
    pub healthy: bool,
    pub rtt_ms: u32,
    pub rate_bps: u64,
    pub cap_bps: u64,
    pub flows: u32,
}

static mut IFACES: Vec<Iface> = Vec::new();

pub fn all() -> &'static mut Vec<Iface> {
    // SAFETY: un solo filo.
    unsafe { &mut *core::ptr::addr_of_mut!(IFACES) }
}

pub fn now_ms() -> i64 {
    (crate::timer::now_us() / 1000) as i64
}

/// Cerca le schede e chiede un indirizzo per ognuna (arriva mentre la scrivania gira).
pub fn init() {
    let mut ports: Vec<Box<dyn Port>> = Vec::new();
    if let Some(e) = crate::e1000::probe() {
        ports.push(Box::new(e));
    }
    ports.extend(crate::nicpci::probe(false));
    for port in ports {
        let name = port.name();
        let mut link = Link::new(PortNic { port }, now_ms(), crate::rng::u64());
        link.start_dhcp();
        all().push(Iface { name, link, told: false });
    }
}

pub fn poll_all() {
    let now = now_ms();
    for i in all() {
        i.link.poll(now);
        if let (false, Some(l)) = (i.told, i.link.lease) {
            i.told = true;
            crate::console::puts("[ok] rete: indirizzo ");
            for (k, b) in l.ip.iter().enumerate() {
                crate::console::puts(if k == 0 { "" } else { "." });
                crate::console::put_dec(*b as u32);
            }
            crate::console::puts("\n");
        }
    }
}

pub fn with<R>(n: usize, f: impl FnOnce(&mut Iface) -> R) -> Option<R> {
    all().get_mut(n).map(f)
}

/// La prima scheda con un gateway.
pub fn uplink() -> Option<usize> {
    all().iter().position(|i| i.link.lease.is_some_and(|l| l.router.is_some()))
}

pub fn with_default<R>(f: impl FnOnce(&mut Iface) -> R) -> Option<R> {
    with(uplink()?, f)
}

pub fn uplink_for(_: Class) -> Option<usize> {
    uplink()
}

pub fn con<R>(_: Prefer, f: impl FnOnce() -> R) -> R {
    f()
}

pub fn flow_open(_: usize) {}
pub fn flow_close(_: usize) {}

pub fn fusion() -> Vec<FuseInfo> {
    all().iter().map(|i| FuseInfo { name: i.name, medium: Medium::Cable, healthy: i.link.lease.is_some(), rtt_ms: 0, rate_bps: 0, cap_bps: 0, flows: 0 }).collect()
}
