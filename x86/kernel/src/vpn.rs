//! VPN WireGuard nel kernel: un'interfaccia IP (tunnel) sopra un socket UDP della scheda predefinita.
//! Crittografia e handshake: crate `haiku-wg`. Pacchetti del tunnel: smoltcp (`Link` senza Ethernet).
use alloc::collections::VecDeque;
use alloc::vec::Vec;

use haiku_net::{Handle, Lease, Link, Nic, MTU};
use haiku_wg::{tai64n, Peer, Recv};

use crate::console::{put_dec, puts};
use crate::{nic, rng, rtc, timer};

/// Il lato "scheda" del tunnel: smoltcp scrive e legge pacchetti IP qui.
#[derive(Default)]
pub struct Tun {
    out: VecDeque<Vec<u8>>,
    inq: VecDeque<Vec<u8>>,
}

impl Nic for Tun {
    fn mac(&self) -> [u8; 6] {
        [0; 6]
    }
    fn tx(&mut self, p: &[u8]) -> bool {
        if self.out.len() < 64 {
            self.out.push_back(p.to_vec());
        }
        true
    }
    fn rx(&mut self, out: &mut [u8; MTU]) -> Option<usize> {
        let p = self.inq.pop_front()?;
        let n = p.len().min(MTU);
        out[..n].copy_from_slice(&p[..n]);
        Some(n)
    }
    fn ip_only(&self) -> bool {
        true
    }
}

pub struct Vpn {
    peer: Peer,
    pub link: Link<Tun>,
    /// Scheda e socket UDP in uso: seguono la rete predefinita (WireGuard ammette il cambio).
    idx: usize,
    udp: Handle,
    endpoint: ([u8; 4], u16),
    last_init_ms: Option<u64>,
    /// Microsecondi Unix all'avvio del TSC: il timestamp dell'handshake deve sempre crescere.
    epoch_us: u64,
}

const PORT: u16 = 51820;

fn now_ms() -> u64 {
    timer::now_us() / 1000
}

impl Vpn {
    /// Prepara il tunnel; l'handshake parte al primo `poll`.
    pub fn new(private: [u8; 32], peer_public: [u8; 32], psk: Option<[u8; 32]>, endpoint: ([u8; 4], u16), ip: [u8; 4], prefix: u8) -> Option<Vpn> {
        let idx = nic::uplink()?;
        let udp = nic::with(idx, |i| i.link.udp_bind(PORT))?.ok()?;
        let mut link = Link::new(Tun::default(), now_ms() as i64, rng::u64());
        link.set_static(Lease { ip, prefix, router: None, dns: None });
        let peer = Peer::new(private, peer_public, psk, rng::u64() as u32);
        let epoch_us = (rtc::unix() * 1_000_000).saturating_sub(timer::now_us());
        Some(Vpn { peer, link, idx, udp, endpoint, last_init_ms: None, epoch_us })
    }

    pub fn established(&self) -> bool {
        self.peer.established(now_ms())
    }

    fn send(&self, d: &[u8]) {
        let (ip, port) = self.endpoint;
        let _ = nic::with(self.idx, |i| i.link.udp_send(self.udp, ip, port, d));
    }

    /// Se la rete predefinita è cambiata, sposta il socket UDP sulla nuova scheda. La sessione
    /// resta valida: il peer aggiorna l'indirizzo al primo pacchetto autenticato.
    fn roam(&mut self) {
        let Some(n) = nic::uplink() else { return };
        if n == self.idx {
            return;
        }
        if let Some(Ok(h)) = nic::with(n, |i| i.link.udp_bind(PORT)) {
            let (old, oh) = (self.idx, self.udp);
            nic::with(old, |i| i.link.udp_remove(oh));
            self.idx = n;
            self.udp = h;
            // Keepalive subito, così il peer impara il nuovo indirizzo.
            let mut out = [0u8; 64];
            if let Ok(k) = self.peer.encrypt(now_ms(), &[], &mut out) {
                let m = out[..k].to_vec();
                self.send(&m);
            }
        }
    }

    /// Un giro: datagrammi in arrivo, handshake, pacchetti del tunnel in uscita.
    pub fn poll(&mut self) {
        let now = now_ms();
        nic::poll_all();
        self.roam();
        let mut buf = [0u8; 2048];
        let mut out = [0u8; 2048];
        while let Some(Some((n, ip, port))) = nic::with(self.idx, |i| i.link.udp_recv(self.udp, &mut buf)) {
            if (ip, port) != self.endpoint {
                continue;
            }
            match self.peer.receive(rng::bytes32(), now, &buf[..n], &mut out) {
                Ok(Recv::Reply(r)) => {
                    let r = r.to_vec();
                    self.send(&r);
                }
                Ok(Recv::Packet(p)) => {
                    if self.link.nic.inq.len() < 64 {
                        self.link.nic.inq.push_back(p.to_vec());
                    }
                }
                Ok(Recv::Keepalive) | Err(_) => {}
            }
        }
        if self.peer.needs_rekey(now) && self.last_init_ms.is_none_or(|t| now - t >= 5000) {
            self.last_init_ms = Some(now);
            let us = self.epoch_us + timer::now_us();
            let ts = tai64n(us / 1_000_000, (us % 1_000_000) as u32 * 1000);
            if let Ok(n) = self.peer.initiate(rng::bytes32(), ts, &mut out) {
                let m = out[..n].to_vec();
                self.send(&m);
            }
        }
        self.link.poll(now as i64);
        if self.peer.established(now) {
            while let Some(p) = self.link.nic.out.pop_front() {
                if let Ok(n) = self.peer.encrypt(now, &p, &mut out) {
                    let m = out[..n].to_vec();
                    self.send(&m);
                }
            }
        }
    }
}

/// Prova in QEMU: tunnel verso il peer di prova sull'host (wg/examples/peer.rs) e ping dentro il tunnel.
pub fn test() {
    let public = haiku_wg::public_key(&[1; 32]);
    let Some(mut v) = Vpn::new([2; 32], public, Some([9; 32]), ([10, 0, 2, 2], 51820), [10, 9, 0, 2], 24) else {
        puts("[rete] vpn: nessuna scheda attiva\n");
        return;
    };
    let Ok(h) = v.link.icmp_bind(0x4b1d) else { return };
    let start = now_ms();
    let mut seq = 0u16;
    let mut sent = 0;
    while now_ms() - start < 20_000 {
        v.poll();
        if v.established() && now_ms() - sent >= 1000 {
            sent = now_ms();
            seq += 1;
            let _ = v.link.ping(h, [10, 9, 0, 1], 0x4b1d, seq);
        }
        if v.link.pong(h).is_some() {
            puts("[ok] vpn: tunnel WireGuard attivo, il peer risponde (");
            put_dec((now_ms() - start) as u32);
            puts(" ms)\n");
            return;
        }
    }
    puts("[rete] vpn: nessuna risposta dal peer\n");
}
