//! Hotspot: condivide la connessione di una scheda (WAN) creando una rete su un'altra (LAN).
//! Server DHCP, NAT con firewall a stato e avvisi su dispositivi e reti nuove: crate `haiku-router`.
//! I frame da inoltrare si intercettano prima di smoltcp (`filter`) e si spediscono dopo (`flush`).
use alloc::vec::Vec;

use haiku_net::Lease;
use haiku_router::dhcpd::{self, Dhcpd};
use haiku_router::eth::{self, Arp, ARP_LEN};
use haiku_router::nat::Nat;
use haiku_router::privacy::Known;

use crate::console::puts;
use crate::nic::{self, put_ip, put_mac, Iface};
use crate::timer;

/// Rete creata dall'hotspot.
pub const LAN_IP: [u8; 4] = [192, 168, 77, 1];

struct Hotspot {
    wan: usize,
    lan: usize,
    wan_mac: [u8; 6],
    lan_mac: [u8; 6],
    wan_ip: [u8; 4],
    gateway: [u8; 4],
    gateway_mac: Option<[u8; 6]>,
    nat: Nat,
    dhcp: Dhcpd,
    /// Interruttori del Server: hotspot (inoltra e traduce) e DHCP (assegna indirizzi).
    on: bool,
    dhcp_on: bool,
    /// Dispositivi della rete locale: IP e MAC, imparati dai loro frame.
    hosts: Vec<([u8; 4], [u8; 6])>,
    known_nets: Known,
    /// Frame da spedire: (scheda, frame).
    queue: Vec<(usize, Vec<u8>)>,
    last_arp_ms: u64,
    last_expire_ms: u64,
}

static mut HOTSPOT: Option<Hotspot> = None;

fn state() -> Option<&'static mut Hotspot> {
    // SAFETY: kernel a un solo core; la rete si usa solo dal ciclo principale.
    unsafe { (*core::ptr::addr_of_mut!(HOTSPOT)).as_mut() }
}

fn now_ms() -> u64 {
    timer::now_us() / 1000
}

/// Avvia l'hotspot: WAN = prima scheda con indirizzo, LAN = prima scheda senza.
pub fn start() -> bool {
    let ifs = nic::all();
    let Some(wan) = ifs.iter().position(|i| i.link.lease.is_some()) else { return false };
    let Some(lan) = ifs.iter().position(|i| i.link.lease.is_none()) else { return false };
    let w = ifs[wan].link.lease.unwrap();
    let Some(gateway) = w.router else { return false };
    ifs[lan].link.set_static(Lease { ip: LAN_IP, prefix: 24, router: None, dns: None });
    let h = Hotspot {
        wan,
        lan,
        wan_mac: ifs[wan].link.nic.port.mac(),
        lan_mac: ifs[lan].link.nic.port.mac(),
        wan_ip: w.ip,
        gateway,
        gateway_mac: None,
        nat: Nat::new(w.ip, LAN_IP, 24, crate::rng::u64()),
        on: true,
        dhcp_on: true,
        dhcp: Dhcpd::new(LAN_IP, w.dns.unwrap_or(gateway)),
        hosts: Vec::new(),
        known_nets: Known::default(),
        queue: Vec::new(),
        last_arp_ms: 0,
        last_expire_ms: 0,
    };
    puts("[ok] hotspot: ");
    puts(ifs[wan].name);
    puts(" -> ");
    puts(ifs[lan].name);
    puts(", rete 192.168.77.0/24\n");
    // SAFETY: vedi `state`.
    unsafe { *core::ptr::addr_of_mut!(HOTSPOT) = Some(h) };
    true
}

/// Segue gli interruttori del Server (da `nasd::poll`): accende l'hotspot una volta per accensione, lo ferma allo spegnimento.
pub fn apply(hotspot: bool, dhcp: bool) {
    if cfg!(feature = "hotspot") {
        return; // prova a due schede: resta com'è
    }
    // SAFETY: vedi `state`.
    static mut TRIED: bool = false;
    let tried = unsafe { &mut *core::ptr::addr_of_mut!(TRIED) };
    match (hotspot, state()) {
        (true, None) if !*tried => {
            *tried = true;
            start();
        }
        (true, Some(h)) => h.on = true,
        (false, Some(h)) => h.on = false,
        _ => {}
    }
    if !hotspot {
        *tried = false;
    }
    if let Some(h) = state() {
        h.dhcp_on = dhcp;
    }
}

/// Esamina un frame ricevuto dalla scheda `idx`. `true` se l'hotspot lo prende (non va a smoltcp).
pub fn filter(idx: usize, f: &mut [u8]) -> bool {
    let Some(h) = state().filter(|h| h.on) else { return false };
    if idx == h.lan {
        h.from_lan(f)
    } else if idx == h.wan {
        h.from_wan(f)
    } else {
        false
    }
}

/// Spedisce i frame in coda e fa la manutenzione (ARP del gateway, flussi scaduti).
pub fn flush(ifs: &mut [Iface]) {
    let Some(h) = state() else { return };
    let now = now_ms();
    if h.gateway_mac.is_none() && now - h.last_arp_ms >= 1000 {
        h.last_arp_ms = now;
        let mut b = [0u8; ARP_LEN];
        Arp::request(h.wan_mac, h.wan_ip, h.gateway).write(&mut b);
        h.queue.push((h.wan, b.to_vec()));
    }
    if now - h.last_expire_ms >= 1000 {
        h.last_expire_ms = now;
        h.nat.expire(now);
    }
    for (i, f) in h.queue.drain(..) {
        if let Some(x) = ifs.get_mut(i) {
            x.link.nic.port.tx(&f);
        }
    }
}

impl Hotspot {
    fn learn(&mut self, ip: [u8; 4], mac: [u8; 6]) {
        if ip[..3] != LAN_IP[..3] || ip == LAN_IP {
            return;
        }
        if let Some(x) = self.hosts.iter_mut().find(|x| x.0 == ip) {
            x.1 = mac;
        } else if self.hosts.len() < 256 {
            self.hosts.push((ip, mac));
        }
    }

    fn from_lan(&mut self, f: &mut [u8]) -> bool {
        if let Some(a) = Arp::parse(f) {
            self.learn(a.sender_ip, a.sender_mac);
            return false;
        }
        if eth::ethertype(f) != eth::IPV4 || f.len() < eth::HDR + 20 {
            return false;
        }
        let ip = &f[eth::HDR..];
        let src: [u8; 4] = ip[12..16].try_into().unwrap();
        let dst: [u8; 4] = ip[16..20].try_into().unwrap();
        let ihl = ((ip[0] & 15) as usize) * 4;
        // DHCP verso il server dell'hotspot.
        if ip[9] == 17 && ip.len() >= ihl + 8 && u16::from_be_bytes([ip[ihl + 2], ip[ihl + 3]]) == dhcpd::SERVER_PORT {
            if !self.dhcp_on {
                return true;
            }
            let mut out = alloc::vec![0u8; 600];
            if let Some(r) = self.dhcp.handle(&ip[ihl + 8..], now_ms(), &mut out[eth::HDR + 28..]) {
                let n = eth::udp_frame(&mut out, eth::BROADCAST, self.lan_mac, (LAN_IP, dhcpd::SERVER_PORT), ([255; 4], dhcpd::CLIENT_PORT), r.len);
                out.truncate(n);
                self.queue.push((self.lan, out));
                if let Some(m) = r.new_device {
                    puts("[avviso] nuovo dispositivo sull'hotspot: MAC ");
                    put_mac(m);
                    puts("\n");
                }
            }
            return true;
        }
        self.learn(src, eth::src(f));
        if dst == LAN_IP || dst[..3] == LAN_IP[..3] || dst == [255; 4] || dst[0] >= 224 {
            return false;
        }
        let Some(gw) = self.gateway_mac else { return true };
        let len = eth::HDR + u16::from_be_bytes([ip[2], ip[3]]) as usize;
        if len > f.len() || self.nat.outbound(&mut f[eth::HDR..len], now_ms()).is_err() {
            return true;
        }
        eth::header(f, gw, self.wan_mac, eth::IPV4);
        self.queue.push((self.wan, f[..len].to_vec()));
        true
    }

    fn from_wan(&mut self, f: &mut [u8]) -> bool {
        if let Some(a) = Arp::parse(f) {
            if a.sender_ip == self.gateway && self.gateway_mac != Some(a.sender_mac) {
                self.gateway_mac = Some(a.sender_mac);
                if self.known_nets.check(a.sender_mac) {
                    puts("[avviso] rete nuova: gateway ");
                    put_ip(self.gateway);
                    puts(" MAC ");
                    put_mac(a.sender_mac);
                    puts("\n");
                }
            }
            return false;
        }
        if eth::ethertype(f) != eth::IPV4 || f.len() < eth::HDR + 20 {
            return false;
        }
        let len = eth::HDR + u16::from_be_bytes([f[eth::HDR + 2], f[eth::HDR + 3]]) as usize;
        if len > f.len() {
            return false;
        }
        // Se non risponde a un flusso dell'hotspot, il pacchetto è intatto e va al kernel.
        let Ok(d) = self.nat.inbound(&mut f[eth::HDR..len], now_ms()) else { return false };
        let Some(&(_, mac)) = self.hosts.iter().find(|x| x.0 == d.ip) else { return true };
        eth::header(f, mac, self.lan_mac, eth::IPV4);
        self.queue.push((self.lan, f[..len].to_vec()));
        true
    }
}
