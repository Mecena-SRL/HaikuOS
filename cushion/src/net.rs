//! Rete dei programmi Linux: TCP verso fuori, e i nomi. Le domande DNS (UDP, porta 53, verso chiunque) non
//! escono: risponde il risolutore di HaikuOS, che le cifra e le ricorda. Chi non ha il permesso di rete
//! (`World::net` assente) riceve `EACCES`. Su una porta si ascolta solo per la propria app: da fuori non si vede.
//! Non ci sono: UDP verso fuori, datagrammi Unix.
use super::sys::{le, pack};
use super::*;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

const EALREADY: i64 = 114;
const EINPROGRESS: i64 = 115;
const EISCONN: i64 = 106;
const ENOTCONN: i64 = 107;
const ECONNREFUSED: i64 = 111;
const ECONNRESET: i64 = 104;
const ENOPROTOOPT: i64 = 92;
/// L'altro capo non scrive più (`EPOLLRDHUP`).
pub const FIN: u64 = 0x2000;

/// La rete del sistema, vista da una sessione. Niente qui aspetta: chi non è pronto lo dice.
pub trait Net {
    /// Comincia a collegarsi e dà il numero della connessione.
    fn connect(&self, to: SocketAddr) -> Result<u32, i64>;
    /// 1 c'è da leggere (o è finita), 4 si può scrivere, 8 rifiutata o caduta, `FIN`; 0 mentre si collega.
    fn ready(&self, c: u32) -> u64;
    /// `None`: ancora niente. `Some(0)`: finita.
    fn recv(&self, c: u32, b: &mut [u8]) -> Option<usize>;
    fn send(&self, c: u32, b: &[u8]) -> Option<usize>;
    /// Non scriverà più.
    fn shut(&self, c: u32);
    fn close(&self, c: u32);
    /// Sta arrivando o partendo qualcosa proprio adesso: conviene riprovare subito.
    fn busy(&self) -> bool {
        false
    }
    /// Indirizzi di un nome; vuoto se non ne ha, `None` se nessuno risponde.
    fn resolve(&self, name: &str, v6: bool) -> Option<Vec<IpAddr>>;
}

pub(crate) struct Sock {
    /// È un netlink (`link.rs`): di quale processo.
    link: Option<u32>,
    v6: bool,
    udp: bool,
    to: Option<SocketAddr>,
    /// La sua porta, se ne ha chiesta una.
    at: u16,
    conn: Option<u32>,
    /// È stata collegata davvero: un errore dopo è una caduta, prima un rifiuto.
    up: bool,
    shut: bool,
    /// Già arrivato e non ancora letto (`MSG_PEEK`).
    buf: VecDeque<u8>,
    /// Risposte ai nomi chiesti, con chi le ha date.
    mail: VecDeque<(Vec<u8>, SocketAddr)>,
    /// Pazienza di chi legge e di chi scrive (`SO_RCVTIMEO`, `SO_SNDTIMEO`), in ns.
    pub(crate) wait: [Option<u64>; 2],
}

pub(crate) type SockRef = Rc<RefCell<Sock>>;

impl Sock {
    pub(crate) fn ready(&self, w: &World) -> u64 {
        match (self.udp, self.conn, w.net) {
            (true, ..) => 4 | !self.mail.is_empty() as u64,
            (_, Some(c), Some(n)) => match n.ready(c) {
                e if e & 8 != 0 => 1 | 4 | 8 | 16 | FIN,
                e => e | !self.buf.is_empty() as u64,
            },
            _ => 4 | 16,
        }
    }

    fn error(&self, w: &World) -> i64 {
        match self.conn {
            Some(_) if self.ready(w) & 8 != 0 => if self.up { ECONNRESET } else { ECONNREFUSED },
            _ => 0,
        }
    }

    /// Byte che si leggono subito.
    pub(crate) fn have(&mut self, w: &World) -> usize {
        let _ = self.fill(w);
        if self.udp { self.mail.front().map_or(0, |m| m.0.len()) } else { self.buf.len() }
    }

    /// Prende quello che è arrivato. `Ok(false)`: ancora niente.
    fn fill(&mut self, w: &World) -> Result<bool, i64> {
        let (Some(c), Some(n)) = (self.conn, w.net) else { return if self.udp { Ok(false) } else { Err(ENOTCONN) } };
        let mut b = [0; 16384];
        while self.buf.len() < 65536 {
            match n.recv(c, &mut b) {
                Some(k) if k > 0 => self.buf.extend(&b[..k]),
                Some(_) => return if self.error(w) == 0 || !self.buf.is_empty() { Ok(true) } else { Err(self.error(w)) },
                None => break,
            }
        }
        Ok(!self.buf.is_empty())
    }

    /// Fino a `n` byte e chi li manda; `None` se bisogna aspettare.
    pub(crate) fn recv(&mut self, w: &World, n: usize, peek: bool) -> Result<Option<(Vec<u8>, Option<SocketAddr>)>, i64> {
        if self.udp {
            return Ok(if peek { self.mail.front().cloned() } else { self.mail.pop_front() }.map(|(b, from)| (b, Some(from))));
        }
        if self.buf.is_empty() && !self.fill(w)? {
            return Ok(None);
        }
        self.up = true;
        let k = n.min(self.buf.len());
        Ok(Some((if peek { self.buf.iter().take(k).copied().collect() } else { self.buf.drain(..k).collect() }, None)))
    }

    /// Quanti byte sono partiti; `None` se bisogna aspettare.
    pub(crate) fn send(&mut self, w: &World, b: &[u8], to: Option<SocketAddr>) -> Result<Option<usize>, i64> {
        if let Some(pid) = self.link {
            let a = link::answer(b, pid, w.net.is_some());
            if !a.is_empty() && self.mail.len() < 64 {
                self.mail.push_back((a, SocketAddr::new(IpAddr::from([0; 4]), 0)));
            }
            return Ok(Some(b.len()));
        }
        let net = w.net.ok_or(EACCES)?;
        if self.udp {
            let to = to.or(self.to).ok_or(ENOTCONN)?;
            if to.port() != 53 {
                return Err(ENETUNREACH);
            }
            if let Some(a) = answer(net, b).filter(|_| self.mail.len() < 64) {
                self.mail.push_back((a, to));
            }
            return Ok(Some(b.len()));
        }
        let c = self.conn.ok_or(EPIPE)?;
        let e = net.ready(c);
        if e & 8 != 0 || self.shut {
            return Err(EPIPE);
        }
        self.up |= e != 0;
        Ok(if e & 4 != 0 { net.send(c, b).filter(|&k| k > 0 || b.is_empty()) } else { None })
    }

    fn addr(&self, a: SocketAddr) -> Vec<u8> {
        if self.link.is_some() {
            return pack(&[(16, 4), (0, 4), (0, 4)]);
        }
        write(self.v6, a)
    }
}

fn write(v6: bool, a: SocketAddr) -> Vec<u8> {
    let port = a.port().to_be() as u64;
    match a.ip() {
        IpAddr::V4(i) if !v6 => [pack(&[(2, 2), (port, 2)]), i.octets().to_vec(), alloc::vec![0; 8]].concat(),
        i => {
            let o = match i { IpAddr::V4(i) => i.to_ipv6_mapped(), IpAddr::V6(i) => i }.octets();
            [pack(&[(10, 2), (port, 2), (0, 4)]), o.to_vec(), alloc::vec![0; 4]].concat()
        }
    }
}

/// Questa macchina, a una porta.
fn local(v6: bool, port: u16) -> SocketAddr {
    SocketAddr::new(if v6 { Ipv6Addr::LOCALHOST.into() } else { Ipv4Addr::LOCALHOST.into() }, port)
}

pub(crate) fn here(v6: bool, port: u16) -> Vec<u8> {
    write(v6, local(v6, port))
}

/// Un indirizzo che resta dentro l'app.
fn inside(to: &SocketAddr) -> bool {
    to.ip().is_loopback() || to.ip().is_unspecified() || to.ip() == IpAddr::from(link::ME)
}

/// `struct sockaddr`: indirizzo e porta; gli IPv4 travestiti da IPv6 tornano IPv4.
fn parse(b: &[u8]) -> Result<SocketAddr, i64> {
    if b.len() < 12 || b.len() < 16 && b[0] != 16 {
        return Err(EINVAL);
    }
    let port = u16::from_be_bytes([b[2], b[3]]);
    let ip = match le(b, 0, 2) {
        2 => IpAddr::from([b[4], b[5], b[6], b[7]]),
        10 => IpAddr::from(<[u8; 16]>::try_from(b.get(8..24).ok_or(EINVAL)?).map_err(|_| EINVAL)?).to_canonical(),
        16 => IpAddr::from([0; 4]),
        _ => return Err(EAFNOSUPPORT),
    };
    Ok(SocketAddr::new(ip, port))
}

/// La risposta a una domanda DNS, chiesta al sistema. `None` se la domanda non si capisce.
fn answer(net: &dyn Net, q: &[u8]) -> Option<Vec<u8>> {
    if q.len() < 12 || q[2] & 0x80 != 0 || q[4..6] != [0, 1] {
        return None;
    }
    let (mut name, mut i) = (String::new(), 12);
    loop {
        let n = *q.get(i)? as usize;
        i += 1;
        if n == 0 {
            break;
        }
        if n > 63 || name.len() > 250 {
            return None;
        }
        name.push_str(core::str::from_utf8(q.get(i..i + n)?).ok()?);
        name.push('.');
        i += n;
    }
    let kind = u16::from_be_bytes([*q.get(i)?, *q.get(i + 1)?]);
    q.get(i + 3)?;
    let host = name.trim_end_matches('.');
    // Altri tipi di domanda (posta, servizi): il nome c'è, la risposta no.
    let ips = match kind {
        1 | 28 if host == "localhost" => Some(alloc::vec![if kind == 1 { IpAddr::from(Ipv4Addr::LOCALHOST) } else { IpAddr::from(Ipv6Addr::LOCALHOST) }]),
        1 | 28 => net.resolve(host, kind == 28),
        _ => Some(Vec::new()),
    };
    let mut r = [&q[..2], &[0x81, if ips.is_some() { 0x80 } else { 0x82 }, 0, 1, 0, 0, 0, 0, 0, 0], &q[12..i + 4]].concat();
    for ip in ips.into_iter().flatten().filter(|ip| ip.is_ipv6() == (kind == 28)).take(8) {
        r.extend([0xC0, 12, 0, kind as u8, 0, 1, 0, 0, 0, 60, 0]);
        match ip {
            IpAddr::V4(a) => { r.push(4); r.extend(a.octets()) }
            IpAddr::V6(a) => { r.push(16); r.extend(a.octets()) }
        }
        r[7] += 1;
    }
    Some(r)
}

impl Session {
    fn sock(&mut self, t: usize, fd: u64) -> Result<SockRef, i64> {
        match &self.open_of(t, fd)?.borrow().obj {
            Obj::Sock(s) => Ok(s.clone()),
            _ => Err(ENOTSOCK),
        }
    }

    /// Il programma può andare in rete? Finché la persona non ha deciso aspetta la sua risposta.
    pub(crate) fn may_net(&mut self, w: &World, t: usize) -> Result<(), Halt> {
        if self.p(t)?.alone {
            return Err(Halt::E(ENETUNREACH));
        }
        if w.net.is_none() {
            self.asks_net |= self.may_ask;
            return Err(if self.may_ask { Halt::Wait } else { Halt::E(EACCES) });
        }
        Ok(())
    }

    fn pair(&mut self, t: usize, fd: u64) -> Result<bool, i64> {
        Ok(matches!(self.open_of(t, fd)?.borrow().obj, Obj::Pipe(Some(_), Some(_)) | Obj::Props(..)))
    }

    fn addr_at(&mut self, t: usize, a: u64, n: u64) -> Result<Option<SocketAddr>, i64> {
        if a == 0 { Ok(None) } else { parse(&self.m(t)?.get(a, n.min(28))?).map(Some) }
    }

    /// Scrive un indirizzo in `a`, con la sua lunghezza in `len`.
    pub(crate) fn addr_out(&mut self, t: usize, b: &[u8], a: u64, len: u64) -> Out {
        if a != 0 && len != 0 {
            let n = self.m(t)?.u32(len)? as usize;
            self.m(t)?.write(a, &b[..n.min(b.len())])?;
            self.m(t)?.write(len, &(b.len() as u32).to_le_bytes())?;
        }
        Ok(0)
    }

    /// Un file di `/proc/net`. In `tcp` e `tcp6` ci sono le porte su cui l'app ascolta e i suoi collegamenti, anche con sé stessa:
    /// da lì, col numero del socket, `lsof` risale al programma.
    pub(crate) fn net_table(&self, name: &str, net: bool) -> Option<String> {
        let v6 = name.ends_with('6');
        let mut s: String = match name {
            // `lsof` guarda le parole, e per IPv6 una è diversa.
            "tcp" | "tcp6" | "udp" | "udp6" => format!("  sl  local_address {}   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n", if v6 { "remote_address" } else { "rem_address" }),
            "unix" => return Some("Num       RefCount Protocol Flags    Type St Inode Path\n".into()),
            "dev" => {
                let zeri = " 0".repeat(16);
                return Some(format!("Inter-|   Receive                                                |  Transmit\n face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n    lo:{zeri}\n{}", if net { format!("  eth0:{zeri}\n") } else { String::new() }));
            }
            "route" => return Some(format!("Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\tMTU\tWindow\tIRTT\n{}", if net { "eth0\t00000000\tFE00000A\t0003\t0\t0\t0\t00000000\t0\t0\t0\n" } else { "" })),
            _ => return None,
        };
        let hex = |b: &[u8]| {
            let ip = if v6 { &b[8..24] } else { &b[4..8] };
            format!("{}:{:02X}{:02X}", ip.chunks(4).map(|c| format!("{:08X}", le(c, 0, 4))).collect::<String>(), b[2], b[3])
        };
        let (mut seen, nobody) = (alloc::collections::BTreeSet::new(), SocketAddr::new(if v6 { Ipv6Addr::UNSPECIFIED.into() } else { Ipv4Addr::UNSPECIFIED.into() }, 0));
        for f in self.procs.values().filter(|_| name.starts_with("tcp")).flat_map(|p| p.fds.iter().flatten()) {
            let Ok(o) = f.open.try_borrow() else { continue };
            let (ino, from, to, st) = match &o.obj {
                Obj::Pipe(Some(End(p, _)), _) => match p.borrow().ports {
                    Some((v, a, b)) if v == v6 => (Rc::as_ptr(p) as *const u8 as u64, local(v6, a), local(v6, b), 1),
                    _ => continue,
                },
                Obj::Unix(n) => match n.borrow().port() {
                    Some((v, a)) if v == v6 => (Rc::as_ptr(n) as *const u8 as u64, local(v6, a), nobody, 10),
                    _ => continue,
                },
                Obj::Sock(s) => match s.try_borrow().ok().filter(|s| !s.udp && s.v6 == v6).and_then(|s| s.to) {
                    Some(to) => (Rc::as_ptr(s) as *const u8 as u64, SocketAddr::new(IpAddr::from(link::ME), 40000), to, 1),
                    None => continue,
                },
                _ => continue,
            };
            if seen.insert(ino) {
                s += &format!("{:4}: {} {} {st:02X} 00000000:00000000 00:00000000 00000000 {:5}        0 {ino} 1 0000000000000000 20 4 30 10 -1\n", seen.len() - 1, hex(&write(v6, from)), hex(&write(v6, to)), sys::UID);
            }
        }
        Some(s)
    }

    /// Una porta che nessuno usa.
    fn free_port(&mut self) -> u16 {
        loop {
            self.last_port = self.last_port.wrapping_add(1).max(32768);
            let p = self.last_port;
            if self.port(p).is_none() && self.socks.iter().all(|s| s.try_borrow().map_or(true, |s| s.at != p)) {
                return p;
            }
        }
    }

    fn connect(&mut self, w: &World, t: usize, a: [u64; 6]) -> Out {
        let s = self.sock(t, a[0])?;
        let mut s = s.borrow_mut();
        if s.link.is_some() {
            return Ok(0);
        }
        let net = w.net.ok_or(EACCES)?;
        if s.udp {
            s.to = self.addr_at(t, a[1], a[2]).unwrap_or(None);
            return Ok(0);
        }
        let first = s.conn.is_none();
        let c = match s.conn {
            // Seconda chiamata su un collegamento già cominciato.
            Some(c) => c,
            None => {
                let to = self.addr_at(t, a[1], a[2])?.ok_or(EFAULT)?;
                if inside(&to) {
                    let (v6, from) = (s.v6, s.at);
                    let from = if from == 0 { self.free_port() } else { from };
                    let o = self.call_port(self.tasks[t].pid, v6, from, to.port())?;
                    self.open_of(t, a[0])?.borrow_mut().obj = o;
                    return Ok(0);
                }
                let c = net.connect(to)?;
                (s.conn, s.to) = (Some(c), Some(to));
                c
            }
        };
        match net.ready(c) {
            e if e & 8 != 0 => Err(Halt::E(s.error(w))),
            0 if self.open_of(t, a[0])?.borrow().flags & 0x800 != 0 => Err(Halt::E(if first { EINPROGRESS } else { EALREADY })),
            0 => {
                let ns = s.wait[1];
                self.nap(w, t, ns).map_or_else(Err, |_| Err(Halt::E(EINPROGRESS)))
            }
            _ if s.up && !self.tasks[t].waiting => Err(Halt::E(EISCONN)),
            _ => {
                s.up = true;
                Ok(0)
            }
        }
    }

    /// `recvfrom` e simili: i dati, e chi li manda.
    fn take(&mut self, w: &World, t: usize, fd: u64, v: &[(u64, u64)], flags: u64) -> Result<(u64, Vec<u8>), Halt> {
        let s = self.sock(t, fd)?;
        let n = v.iter().fold(0u64, |a, x| a.saturating_add(x.1)).min(crate::CHUNK) as usize;
        let got = s.borrow_mut().recv(w, n, flags & 2 != 0)?;
        let Some((b, from)) = got else { return Err(self.later(w, t, fd, 0, flags)?) };
        let k = b.len().min(n);
        self.scatter(t, v, &b[..k])?;
        // MSG_TRUNC: quanto era lungo davvero.
        let n = if flags & 0x20 != 0 { b.len() } else { k };
        let from = from.map_or(Vec::new(), |f| s.borrow().addr(f));
        Ok((n as u64, from))
    }

    fn give(&mut self, w: &World, t: usize, fd: u64, v: &[(u64, u64)], flags: u64, to: Option<SocketAddr>) -> Out {
        let s = self.sock(t, fd)?;
        let b = self.gather(t, v)?;
        let dest = to.or(s.borrow().to).filter(|to| s.borrow().udp && s.borrow().link.is_none() && inside(to) && to.port() != 53);
        if let Some(to) = dest {
            if s.borrow().at == 0 {
                let p = self.free_port();
                s.borrow_mut().at = p;
            }
            let from = local(s.borrow().v6, s.borrow().at);
            // A chi non c'è il messaggio si perde, come in rete.
            if let Some(o) = self.socks.iter().find(|o| o.borrow().udp && o.borrow().at == to.port()) {
                let mut o = o.borrow_mut();
                if o.mail.len() < 256 {
                    o.mail.push_back((b.clone(), from));
                }
            }
            return Ok(b.len() as u64);
        }
        let r = s.borrow_mut().send(w, &b, to);
        match r {
            Ok(Some(k)) => Ok(k as u64),
            Ok(None) => Err(self.later(w, t, fd, 1, flags)?),
            Err(e) => {
                if e == EPIPE && flags & 0x4000 == 0 {
                    self.tasks[t].pending |= 1 << 12;
                }
                Err(Halt::E(e))
            }
        }
    }

    /// Niente da fare adesso: `EAGAIN` a chi non vuole aspettare o ha finito la pazienza (`side`: 0 legge, 1 scrive).
    pub(crate) fn later(&mut self, w: &World, t: usize, fd: u64, side: usize, flags: u64) -> Result<Halt, Halt> {
        let o = self.open_of(t, fd)?;
        let wait = match &o.borrow().obj { Obj::Sock(s) => s.borrow().wait[side], _ => None };
        let dry = o.borrow_mut().dry();
        if flags & 0x40 != 0 || matches!(dry, Halt::E(_)) {
            return Ok(Halt::E(EAGAIN));
        }
        self.nap(w, t, wait)?;
        Ok(Halt::E(EAGAIN))
    }

    /// `MSG_DONTWAIT` e `MSG_NOSIGNAL` su una `socketpair`: chi dovrebbe aspettare o prendersi un segnale riceve un errore.
    fn eager(&mut self, w: &World, t: usize, fd: u64, flags: u64, send: bool) -> Result<(), Halt> {
        let o = self.open_of(t, fd)?;
        let (r, want) = (self.ready(w, &o.borrow()), if send { 4 } else { 1 });
        match self.pair(t, fd)? {
            true if send && r & 8 != 0 && flags & 0x4000 != 0 => Err(Halt::E(EPIPE)),
            true if r & want == 0 && flags & 0x40 != 0 => {
                o.borrow_mut().dry();
                Err(Halt::E(EAGAIN))
            }
            _ => Ok(()),
        }
    }

    /// `MSG_PEEK` su una `socketpair`: i dati restano lì.
    fn peek(&mut self, w: &World, t: usize, fd: u64, v: &[(u64, u64)]) -> Out {
        let o = self.open_of(t, fd)?;
        if self.ready(w, &o.borrow()) & 1 == 0 {
            return Err(o.borrow_mut().dry());
        }
        let b: Vec<u8> = match &o.borrow().obj {
            Obj::Pipe(Some(End(p, _)), _) => {
                let p = p.borrow();
                let n = p.cuts.as_ref().and_then(|c| c.front()).map_or(p.buf.len(), |c| c.0);
                p.buf.iter().take(n.min(v.iter().map(|x| x.1 as usize).sum())).copied().collect()
            }
            _ => Vec::new(),
        };
        self.scatter(t, v, &b)?;
        Ok(b.len() as u64)
    }

    /// `sendmsg` e `recvmsg`: dati e indirizzo; i descrittori allegati solo fra socket Unix (`unix.rs`).
    fn message(&mut self, w: &mut World, t: usize, fd: u64, a: u64, flags: u64, send: bool) -> Out {
        // `struct msghdr`: nome (dove, quanto), pezzi (dove, quanti), allegati (dove, quanto), opzioni.
        let m = self.m(t)?;
        let (h, l) = (m.nums(a, 6)?, m.long());
        let v = self.iov(t, h[2], h[3])?;
        self.eager(w, t, fd, flags, send)?;
        let n = match (self.pair(t, fd)?, send) {
            (true, true) => {
                let fds = self.attached(t, h[4], h[5])?;
                let n = self.writev(w, t, fd, &v, None)?;
                self.attach(t, fd, fds, n)?;
                return Ok(n);
            }
            (true, false) if flags & 2 != 0 => self.peek(w, t, fd, &v)?,
            (true, false) => {
                let n = self.readv(w, t, fd, &v, None)?;
                let k = self.detach(t, fd, h[4], h[5], flags & 0x4000_0000 != 0)?;
                self.m(t)?.write(a + 5 * l, &pack(&[(k, l as usize), (0, 4)]))?;
                return Ok(n);
            }
            (_, true) => {
                let to = self.addr_at(t, h[0], h[1] as u32 as u64)?;
                return self.give(w, t, fd, &v, flags, to);
            }
            _ => {
                let (n, from) = self.take(w, t, fd, &v, flags)?;
                self.addr_out(t, &from, h[0], a + l)?;
                n
            }
        };
        self.m(t)?.write(a + 5 * l, &pack(&[(0, l as usize), (0, 4)]))?;
        Ok(n)
    }

    pub(crate) fn net(&mut self, w: &mut World, t: usize, nr: u64, a: [u64; 6]) -> Out {
        let sock = |s: &mut Session| s.sock(t, a[0]);
        if if nr == 41 { a[0] == 1 } else { matches!(nr, 42 | 43 | 49 | 50 | 288) && matches!(self.open_of(t, a[0])?.borrow().obj, Obj::Unix(_)) } {
            return self.unix(w, t, nr, a);
        }
        match nr {
            41 => {
                let (kind, v6) = (a[1] & 0xf, a[0] == 10);
                let link = (a[0] == 16 && matches!((kind, a[2]), (2 | 3, 0 | 15))).then_some(self.tasks[t].pid as u32);
                if link.is_none() && !(matches!(a[0], 2 | 10) && matches!(kind, 1 | 2)) {
                    return Err(Halt::E(EAFNOSUPPORT));
                }
                if link.is_none() {
                    self.may_net(w, t)?;
                }
                let s = Sock { link, v6, udp: kind == 2 || link.is_some(), to: None, at: 0, conn: None, up: false, shut: false, buf: VecDeque::new(), mail: VecDeque::new(), wait: [None; 2] };
                let s = Rc::new(RefCell::new(s));
                self.socks.push(s.clone());
                self.add(t, Obj::Sock(s), a[1] & 0x80800 | 2)
            }
            42 => self.connect(w, t, a),
            // Una `socketpair`: niente indirizzi.
            51 | 52 if self.pair(t, a[0])? || matches!(self.open_of(t, a[0])?.borrow().obj, Obj::Unix(_)) => {
                let b = Self::addr_of(&self.open_of(t, a[0])?.borrow().obj, nr == 52);
                self.addr_out(t, &b, a[1], a[2])
            }
            44 | 45 if self.pair(t, a[0])? => {
                let v = [(a[1], a[2])];
                self.eager(w, t, a[0], a[3], nr == 44)?;
                match nr {
                    44 => self.writev(w, t, a[0], &v, None),
                    _ if a[3] & 2 != 0 => self.peek(w, t, a[0], &v),
                    _ => self.readv(w, t, a[0], &v, None),
                }
            }
            44 => {
                let to = self.addr_at(t, a[4], a[5])?;
                self.give(w, t, a[0], &[(a[1], a[2])], a[3], to)
            }
            45 => {
                let (n, from) = self.take(w, t, a[0], &[(a[1], a[2])], a[3])?;
                self.addr_out(t, &from, a[4], a[5])?;
                Ok(n)
            }
            46 | 47 => self.message(w, t, a[0], a[1], a[2], nr == 46),
            // `sendmmsg` manda quello che può; `recvmmsg` ne prende uno alla volta.
            299 | 307 => {
                let l = self.m(t)?.long();
                let mut k = 0;
                while k < a[2].min(if nr == 307 { 64 } else { 1 }) {
                    match self.message(w, t, a[0], a[1] + k * 8 * l, a[3], nr == 307) {
                        Ok(n) => self.m(t)?.write(a[1] + (k * 8 + 7) * l, &(n as u32).to_le_bytes())?,
                        Err(e) if k == 0 => return Err(e),
                        Err(_) => break,
                    }
                    k += 1;
                }
                Ok(k)
            }
            48 => {
                if let Ok(s) = sock(self) {
                    let mut s = s.borrow_mut();
                    if let (Some(c), Some(n), true) = (s.conn, w.net, a[1] != 0) {
                        s.shut = true;
                        n.shut(c);
                    }
                } else if let Obj::Pipe(Some(r), Some(x)) = &mut self.open_of(t, a[0])?.borrow_mut().obj {
                    // Il verso che chiude diventa quello di un tubo senza nessuno dall'altra parte.
                    if a[1] != 1 {
                        *r = sys::tube().0;
                    }
                    if a[1] != 0 {
                        *x = sys::tube().1;
                        // L'ha chiuso lui: non è un guasto da segnalare a chi aspetta (`ready`).
                        x.0.borrow_mut().who = -1;
                    }
                }
                Ok(0)
            }
            49 => {
                let (s, to) = (sock(self)?, self.addr_at(t, a[1], a[2])?.ok_or(EFAULT)?);
                let udp = s.borrow().udp;
                if s.borrow().link.is_none() {
                    let used = |s: &Session, p| if udp { s.socks.iter().any(|s| s.borrow().udp && s.borrow().at == p) } else { s.port(p).is_some() };
                    let p = match to.port() {
                        0 => self.free_port(),
                        p if used(self, p) => return Err(Halt::E(98)), // EADDRINUSE
                        p => p,
                    };
                    s.borrow_mut().at = p;
                }
                Ok(0)
            }
            50 => {
                let s = sock(self)?;
                let (udp, v6, at) = (s.borrow().udp, s.borrow().v6, s.borrow().at);
                if udp {
                    return Err(Halt::E(EOPNOTSUPP));
                }
                let at = if at == 0 { self.free_port() } else { at };
                let o = self.listen_port(v6, at);
                self.open_of(t, a[0])?.borrow_mut().obj = o;
                Ok(0)
            }
            43 | 288 => Err(Halt::E(EOPNOTSUPP)),
            51 | 52 => {
                let s = sock(self)?;
                let s = s.borrow();
                let b = match (nr, s.to) {
                    (51, _) if s.link.is_some() => pack(&[(16, 4), (s.link.unwrap_or(0) as u64, 4), (0, 4)]),
                    (52, None) => return Err(Halt::E(ENOTCONN)),
                    (52, Some(to)) => s.addr(to),
                    (_, Some(to)) => s.addr(SocketAddr::new(if to.is_ipv4() { IpAddr::from(link::ME) } else { IpAddr::from([0xfd00, 0, 0, 0, 0, 0, 0, 1]) }, 40000)),
                    _ if s.at != 0 => here(s.v6, s.at),
                    _ => s.addr(SocketAddr::new(if s.v6 { IpAddr::from([0u16; 8]) } else { IpAddr::from([0u8; 4]) }, 0)),
                };
                self.addr_out(t, &b, a[1], a[2])
            }
            54 => {
                if let (Ok(s), 1, 20 | 21, true) = (sock(self), a[1], a[2], a[4] >= 16) {
                    let ns = sys::time(self.m(t)?, a[3], 1000)?.filter(|&n| n > 0);
                    s.borrow_mut().wait[a[2] as usize - 20] = ns;
                }
                if a[1] == 1 && a[2] == 16 {
                    let on = self.m(t)?.u32(a[3])? != 0;
                    match &self.open_of(t, a[0])?.borrow().obj {
                        Obj::Pipe(Some(End(p, _)), _) => p.borrow_mut().pass = on,
                        Obj::Unix(n) => n.borrow_mut().pass(on),
                        _ => {}
                    }
                }
                Ok(0)
            }
            _ => {
                let s = sock(self);
                let (packet, who) = match &self.open_of(t, a[0])?.borrow().obj {
                    Obj::Pipe(Some(End(p, _)), _) => (p.borrow().cuts.is_some(), p.borrow().who),
                    _ => (false, 0),
                };
                if (a[1], a[2]) == (1, 17) {
                    return self.addr_out(t, &sys::pack(&[(who as u64, 4), (sys::UID, 4), (sys::UID, 4)]), a[3], a[4]);
                }
                let v = match (a[1], a[2], &s) {
                    (1, 39, Err(_)) => Self::addr_of(&self.open_of(t, a[0])?.borrow().obj, false)[0] as i64,
                    (1, 30, _) => matches!(self.open_of(t, a[0])?.borrow().obj, Obj::Unix(_)) as i64,
                    (1, 3, _) if packet => 5,
                    (1, 3, Ok(s)) if s.borrow().udp => 2,
                    (1, 39, Ok(s)) if s.borrow().link.is_some() => 16,
                    (1, 3, _) => 1,
                    (1, 4, Ok(s)) => s.borrow().error(w),
                    (1, 7 | 8, _) => 65536,
                    (1, 39, Ok(s)) => if s.borrow().v6 { 10 } else { 2 },
                    // Chi c'è dall'altra parte, come descrittore (`SO_PEERPIDFD`): uno 0 sarebbe il descrittore 0, e chi lo riceve lo chiude.
                    (1, 77, _) if who != 0 => self.pidfd(t, who, 0)? as i64,
                    (6, 11, _) | (1, 76.., _) => return Err(Halt::E(ENOPROTOOPT)),
                    _ => 0,
                };
                self.addr_out(t, &(v as u32).to_le_bytes(), a[3], a[4])
            }
        }
    }

    /// Chiude le connessioni che nessun processo tiene più aperte.
    pub(crate) fn hang_up(&mut self, w: &World) {
        self.socks.retain(|s| {
            let held = Rc::strong_count(s) > 1;
            if let (false, Some(c), Some(n)) = (held, s.borrow().conn, w.net) {
                n.close(c);
            }
            held
        });
    }
}
