//! Server VPN WireGuard: i dispositivi abbinati con il codice (HaikuNet) entrano nel tunnel con la
//! loro chiave HaikuNet; il NAS usa la sua. Il tunnel è una scheda di rete (`nic::add_tunnel`,
//! 10.9.0.1) su cui ascoltano solo i servizi del NAS (`nasd`): niente inoltro verso la rete di casa.
//! Ogni dispositivo ha un indirizzo fisso nel tunnel: 10.9.0.(2 + posizione nell'elenco degli abbinati).
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::vec::Vec;

use haiku_net::{Handle, MTU};
use haiku_wg::{Peer, Recv};

use crate::nic::{self, Port};
use crate::{hnet, rng, timer};

const SERVER: [u8; 4] = [10, 9, 0, 1];

static mut TIN: VecDeque<Vec<u8>> = VecDeque::new();
static mut TOUT: VecDeque<Vec<u8>> = VecDeque::new();

fn q(out: bool) -> &'static mut VecDeque<Vec<u8>> {
    // SAFETY: kernel a un solo core per la rete; si usa solo dal ciclo principale.
    unsafe { &mut *if out { core::ptr::addr_of_mut!(TOUT) } else { core::ptr::addr_of_mut!(TIN) } }
}

/// Il lato «scheda» del tunnel: pacchetti IP nudi.
pub struct TunPort;

impl Port for TunPort {
    fn name(&self) -> &'static str {
        "vpn"
    }
    fn mac(&self) -> [u8; 6] {
        [0; 6]
    }
    fn tx(&mut self, p: &[u8]) -> bool {
        if q(true).len() < 64 {
            q(true).push_back(p.to_vec());
        }
        true
    }
    fn rx(&mut self, out: &mut [u8; MTU], _: u64) -> Option<usize> {
        let p = q(false).pop_front()?;
        let n = p.len().min(MTU);
        out[..n].copy_from_slice(&p[..n]);
        Some(n)
    }
    fn ip_only(&self) -> bool {
        true
    }
}

struct P {
    key: [u8; 32],
    peer: Peer,
    ep: Option<([u8; 4], u16)>,
}

struct Vs {
    iface: Option<usize>,
    /// Scheda, socket UDP e porta in uso.
    udp: Option<(usize, Handle, u16)>,
    peers: Vec<P>,
}

static mut VS: Vs = Vs { iface: None, udp: None, peers: Vec::new() };

fn vs() -> &'static mut Vs {
    // SAFETY: vedi `q`.
    unsafe { &mut *core::ptr::addr_of_mut!(VS) }
}

fn now() -> u64 {
    timer::now_us() / 1000
}

fn ip_of(k: usize) -> [u8; 4] {
    [10, 9, 0, 2 + k as u8]
}

/// Un giro (da `nasd::poll`): `on` e `port` vengono dall'interruttore del Server.
pub fn poll(on: bool, port: u16) {
    let v = vs();
    if !on || port == 0 {
        if let Some((i, h, _)) = v.udp.take() {
            nic::with(i, |x| x.link.udp_remove(h));
        }
        v.peers.clear();
        q(false).clear();
        q(true).clear();
        return;
    }
    let Some((secret, keys)) = hnet::vpn_keys() else { return };
    if v.iface.is_none() {
        v.iface = Some(nic::add_tunnel("vpn", Box::new(TunPort), SERVER, 24, false));
    }
    // Il socket segue la rete predefinita e la porta scelta.
    let Some(up) = nic::uplink() else { return };
    if v.udp.is_some_and(|(i, _, p)| i != up || p != port) {
        let (i, h, _) = v.udp.take().unwrap();
        nic::with(i, |x| x.link.udp_remove(h));
    }
    if v.udp.is_none() {
        if let Some(Ok(h)) = nic::with(up, |x| x.link.udp_bind(port)) {
            v.udp = Some((up, h, port));
        }
    }
    let Some((ui, uh, _)) = v.udp else { return };
    // L'elenco dei dispositivi cambiato (abbinato o tolto): si riparte, i client rifanno la stretta di mano.
    if v.peers.len() != keys.len() || v.peers.iter().zip(&keys).any(|(p, k)| p.key != *k) {
        v.peers = keys.iter().take(250).map(|&k| P { key: k, peer: Peer::new(secret, k, None, rng::u64() as u32), ep: None }).collect();
    }
    let t = now();
    let (mut buf, mut out) = ([0u8; 2048], [0u8; 2048]);
    let send = |ep: ([u8; 4], u16), d: &[u8]| {
        let _ = nic::with(ui, |x| x.link.udp_send(uh, ep.0, ep.1, d));
    };
    while let Some(Some((n, ip, sport))) = nic::with(ui, |x| x.link.udp_recv(uh, &mut buf)) {
        let from = (ip, sport);
        // Prima chi ha già scritto da questo indirizzo, poi gli altri (la stretta di mano dice chi è).
        let mut order: Vec<usize> = (0..v.peers.len()).filter(|&k| v.peers[k].ep == Some(from)).collect();
        let rest: Vec<usize> = (0..v.peers.len()).filter(|k| !order.contains(k)).collect();
        order.extend(rest);
        for k in order {
            match v.peers[k].peer.receive(rng::bytes32(), t, &buf[..n], &mut out) {
                Ok(Recv::Reply(r)) => {
                    v.peers[k].ep = Some(from);
                    send(from, r);
                }
                Ok(Recv::Packet(p)) => {
                    v.peers[k].ep = Some(from);
                    // Solo con il suo indirizzo: un dispositivo non si spaccia per un altro.
                    if p.len() >= 20 && p[12..16] == ip_of(k) && p[16..20] == SERVER && q(false).len() < 64 {
                        q(false).push_back(p.to_vec());
                    }
                }
                Ok(Recv::Keepalive) => v.peers[k].ep = Some(from),
                Err(_) => continue,
            }
            break;
        }
    }
    // Risposte dei servizi verso il dispositivo giusto.
    while let Some(p) = q(true).pop_front() {
        if p.len() < 20 {
            continue;
        }
        let Some(k) = (0..v.peers.len()).find(|&k| p[16..20] == ip_of(k)) else { continue };
        let Some(ep) = v.peers[k].ep else { continue };
        if let Ok(n) = v.peers[k].peer.encrypt(t, &p, &mut out) {
            send(ep, &out[..n]);
        }
    }
}
