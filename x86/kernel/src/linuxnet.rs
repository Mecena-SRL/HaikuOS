//! La rete dei programmi Linux (`haiku_cushion::net::Net`) sopra i socket TCP del kernel: niente qui aspetta,
//! tranne i nomi, che passano dal DNS cifrato di `netio` come quelli del Browser.
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};
use core::net::{IpAddr, SocketAddr};
use haiku_cushion::net::{Net, FIN};
use haiku_cushion::{EMFILE, ENETUNREACH};
use haiku_net::{Handle, TcpState};
use haiku_router::fuse::{Medium, Prefer};

use crate::{netio, nic};

/// Connessioni aperte insieme per programma: ognuna costa 128 KB.
const MAX: usize = 64;
/// Millisecondi per mandare via gli ultimi byte di una connessione chiusa.
const LINGER: i64 = 5000;

struct Conn {
    nic: usize,
    h: Handle,
    /// Chiusa dal programma: si toglie quando ha finito, o a quest'ora.
    end: Option<i64>,
}

pub struct KNet {
    /// Il programma, per la sua preferenza di rete (letta a ogni connessione: si cambia mentre gira).
    chi: String,
    c: RefCell<BTreeMap<u32, Conn>>,
    /// Quando si è mosso l'ultimo byte (ms).
    last: Cell<i64>,
}

pub fn new(chi: &str) -> Box<dyn Net> {
    Box::new(KNet { chi: chi.into(), c: RefCell::default(), last: Cell::new(0) })
}

/// Numeri mai riusati: chi ha ancora il numero di una rete tolta trova una connessione caduta.
static mut NEXT: u32 = 0;

fn drop_conn(c: &Conn) {
    nic::with(c.nic, |i| i.link.tcp_remove(c.h));
    nic::flow_close(c.nic);
}

impl KNet {
    fn on<R>(&self, c: u32, f: impl FnOnce(&mut haiku_net::Link<nic::PortNic>, Handle) -> R) -> Option<R> {
        let m = self.c.borrow();
        let c = m.get(&c).filter(|c| c.end.is_none())?;
        nic::with(c.nic, |i| {
            i.link.poll(nic::now_ms());
            f(&mut i.link, c.h)
        })
    }

    /// Toglie le connessioni chiuse che hanno finito di mandare.
    fn sweep(&self) {
        let now = nic::now_ms();
        self.c.borrow_mut().retain(|_, c| {
            let Some(end) = c.end else { return true };
            let done = nic::with(c.nic, |i| matches!(i.link.tcp(c.h).state(), TcpState::Closed | TcpState::TimeWait)).unwrap_or(true) || now >= end;
            if done {
                drop_conn(c);
            }
            !done
        });
    }
}

impl Net for KNet {
    fn connect(&self, to: SocketAddr) -> Result<u32, i64> {
        self.sweep();
        if self.c.borrow().len() >= MAX {
            return Err(EMFILE);
        }
        let p = netio::prefer(&self.chi);
        let n = nic::uplink_prefer(haiku_router::fuse::Class::Normal, p).ok_or(ENETUNREACH)?;
        // Come per il Browser: le reti precise della VPN passano dal tunnel, e «solo VPN» non va altrove.
        let n = match to.ip() {
            IpAddr::V4(a) if p == Prefer::Only(Medium::Tunnel) && !crate::vpn::porta(a.octets()) => return Err(ENETUNREACH),
            IpAddr::V4(a) => crate::vpn::via(p, a.octets()).unwrap_or(n),
            IpAddr::V6(_) if p == Prefer::Only(Medium::Tunnel) => return Err(ENETUNREACH),
            IpAddr::V6(_) => n,
        };
        // SAFETY: core 0, dal ciclo della scrivania.
        let id = unsafe {
            NEXT = NEXT.wrapping_add(1);
            NEXT
        };
        // Porte 20000..29999: le altre sono del Browser e degli aggiornamenti.
        let local = 20000 + (id % 10000) as u16;
        let h = nic::with(n, |i| i.link.tcp_connect_ip(to.ip(), to.port(), local)).ok_or(ENETUNREACH)?.map_err(|_| ENETUNREACH)?;
        nic::flow_open(n);
        self.c.borrow_mut().insert(id, Conn { nic: n, h, end: None });
        Ok(id)
    }

    fn ready(&self, c: u32) -> u64 {
        self.on(c, |l, h| {
            let s = l.tcp(h);
            let data = s.can_recv() as u64;
            match s.state() {
                TcpState::SynSent | TcpState::SynReceived => 0,
                TcpState::Closed if data == 0 => 8,
                _ => data | if s.may_recv() { 0 } else { 1 | FIN } | if s.can_send() { 4 } else { 0 },
            }
        })
        .unwrap_or(8)
    }

    fn recv(&self, c: u32, b: &mut [u8]) -> Option<usize> {
        let n = self.on(c, |l, h| {
            let s = l.tcp(h);
            match s.recv_slice(b) {
                Ok(0) if s.may_recv() => None,
                r => Some(r.unwrap_or(0)),
            }
        });
        if let Some(Some(1..)) = n {
            self.last.set(nic::now_ms());
        }
        n.unwrap_or(Some(0))
    }

    fn send(&self, c: u32, b: &[u8]) -> Option<usize> {
        let n = self.on(c, |l, h| {
            let n = l.tcp(h).send_slice(b).ok();
            l.poll(nic::now_ms());
            n
        })??;
        self.last.set(nic::now_ms());
        Some(n)
    }

    fn shut(&self, c: u32) {
        self.on(c, |l, h| l.tcp(h).close());
    }

    fn close(&self, c: u32) {
        self.shut(c);
        if let Some(c) = self.c.borrow_mut().get_mut(&c) {
            c.end = Some(nic::now_ms() + LINGER);
        }
        self.sweep();
    }

    fn busy(&self) -> bool {
        nic::now_ms() - self.last.get() < 50
    }

    fn resolve(&self, name: &str, v6: bool) -> Option<Vec<IpAddr>> {
        nic::con(netio::prefer(&self.chi), || {
            let n = nic::uplink_for(haiku_router::fuse::Class::Interactive)?;
            Some(if !v6 {
                netio::resolve(name).map(IpAddr::from).into_iter().collect()
            } else if nic::with(n, |i| i.link.ipv6().is_some())? {
                netio::resolve6(name).map(IpAddr::from).into_iter().collect()
            } else {
                Vec::new()
            })
        })
    }
}

impl Drop for KNet {
    fn drop(&mut self) {
        self.c.borrow().values().for_each(drop_conn);
    }
}
