//! Interfacce di rete del kernel: un registro di schede (virtio-net, e1000), DHCP per ognuna,
//! interfaccia predefinita per il traffico in uscita. Base per multi-rete e router.
use alloc::boxed::Box;
use alloc::vec::Vec;

use haiku_net::{Link, MTU as FRAME_MAX};

use crate::console::{put_dec, puts};
use crate::{e1000, timer, vnet};

/// Una scheda: invio e ricezione di frame Ethernet.
pub trait Port {
    fn name(&self) -> &'static str;
    fn mac(&self) -> [u8; 6];
    fn tx(&mut self, frame: &[u8]) -> bool;
    fn rx(&mut self, out: &mut [u8; FRAME_MAX], us: u64) -> Option<usize>;
}

impl Port for vnet::Net {
    fn name(&self) -> &'static str {
        "virtio-net"
    }
    fn mac(&self) -> [u8; 6] {
        self.mac
    }
    fn tx(&mut self, frame: &[u8]) -> bool {
        self.send(frame).is_ok()
    }
    fn rx(&mut self, out: &mut [u8; FRAME_MAX], us: u64) -> Option<usize> {
        self.recv(out, us)
    }
}

impl Port for e1000::E1000 {
    fn name(&self) -> &'static str {
        "e1000"
    }
    fn mac(&self) -> [u8; 6] {
        self.mac
    }
    fn tx(&mut self, frame: &[u8]) -> bool {
        self.send(frame)
    }
    fn rx(&mut self, out: &mut [u8; FRAME_MAX], us: u64) -> Option<usize> {
        self.recv(out, us)
    }
}

/// Una scheda vista da smoltcp: ricezione senza attesa. `idx`: posizione nel registro.
/// I frame passano prima dall'hotspot, che si tiene quelli da inoltrare.
pub struct PortNic {
    pub port: Box<dyn Port>,
    pub idx: usize,
}

impl haiku_net::Nic for PortNic {
    fn mac(&self) -> [u8; 6] {
        self.port.mac()
    }
    fn tx(&mut self, frame: &[u8]) -> bool {
        self.port.tx(frame)
    }
    fn rx(&mut self, out: &mut [u8; FRAME_MAX]) -> Option<usize> {
        loop {
            let n = self.port.rx(out, 0)?;
            if !crate::hotspot::filter(self.idx, &mut out[..n]) {
                return Some(n);
            }
        }
    }
}

pub struct Iface {
    pub name: &'static str,
    pub link: Link<PortNic>,
}

static mut IFACES: Vec<Iface> = Vec::new();

fn ifaces() -> &'static mut Vec<Iface> {
    // SAFETY: kernel a un solo core; la rete si usa solo dal ciclo principale.
    unsafe { &mut *core::ptr::addr_of_mut!(IFACES) }
}

/// Millisecondi dall'avvio: il tempo di smoltcp.
pub fn now_ms() -> i64 {
    (timer::now_us() / 1000) as i64
}

/// Avvio: cerca tutte le schede e chiede un indirizzo per ognuna (DHCP, 5 s al massimo).
/// Ritorna quante hanno un indirizzo.
pub fn init() -> usize {
    let mut ports: Vec<Box<dyn Port>> = Vec::new();
    if let Some(n) = vnet::probe() {
        ports.push(Box::new(n));
    }
    if let Some(e) = e1000::probe() {
        ports.push(Box::new(e));
    }
    for p in ports {
        puts("[ok] ");
        puts(p.name());
        puts(": MAC ");
        put_mac(p.mac());
        puts("\n");
        let name = p.name();
        // Seme per ISN e porte (RFC 6528/6056).
        let idx = ifaces().len();
        let mut link = Link::new(PortNic { port: p, idx }, now_ms(), crate::rng::u64());
        link.start_dhcp();
        ifaces().push(Iface { name, link });
    }
    let end = now_ms() + 5000;
    while now_ms() < end && ifaces().iter().any(|i| i.link.lease.is_none()) {
        for i in ifaces().iter_mut() {
            i.link.poll(now_ms());
        }
    }
    let mut up = 0;
    for i in ifaces().iter() {
        match i.link.lease {
            Some(l) => {
                puts("[ok] DHCP: ip ");
                put_ip(l.ip);
                puts(" router ");
                put_ip(l.router.unwrap_or([0; 4]));
                puts(" dns ");
                put_ip(l.dns.unwrap_or([0; 4]));
                puts(" (");
                puts(i.name);
                puts(")\n");
                up += 1;
            }
            None => {
                puts("[rete] ");
                puts(i.name);
                puts(": DHCP senza risposta\n");
            }
        }
    }
    up
}

/// Interfaccia predefinita: la prima con un indirizzo.
pub fn with_default<R>(f: impl FnOnce(&mut Iface) -> R) -> Option<R> {
    ifaces().iter_mut().find(|i| i.link.lease.is_some()).map(f)
}

/// Fa girare tutte le interfacce (timer TCP, rinnovo DHCP, inoltro dell'hotspot).
/// Da chiamare nel ciclo principale.
pub fn poll_all() {
    for i in ifaces().iter_mut() {
        i.link.poll(now_ms());
    }
    crate::hotspot::flush(ifaces());
}

/// Tutte le interfacce (per l'hotspot).
pub fn all() -> &'static mut Vec<Iface> {
    ifaces()
}

pub fn put_mac(m: [u8; 6]) {
    const H: &[u8; 16] = b"0123456789abcdef";
    for (i, b) in m.iter().enumerate() {
        if i > 0 {
            puts(":");
        }
        let s = [H[(b >> 4) as usize], H[(b & 15) as usize]];
        puts(core::str::from_utf8(&s).unwrap_or("??"));
    }
}

pub fn put_ip(ip: [u8; 4]) {
    for (i, b) in ip.iter().enumerate() {
        if i > 0 {
            puts(".");
        }
        put_dec(*b as u32);
    }
}
