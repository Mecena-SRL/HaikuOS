//! PPP lato client (RFC 1661, 1662, 1332, 1334) per i dati del modem. Dopo `CONNECT` la porta
//! del modem porta solo frame PPP: qui HDLC asincrono, LCP, PAP se il modem lo chiede, IPCP
//! (indirizzo e DNS) e pacchetti IPv4 per il nostro stack TCP/IP. Il modem resta scatola nera.
//! Nessun heap: buffer fissi.

pub const PROTO_LCP: u16 = 0xC021;
pub const PROTO_PAP: u16 = 0xC023;
pub const PROTO_IPCP: u16 = 0x8021;
pub const PROTO_IP: u16 = 0x0021;
/// MRU di default (RFC 1661): non negoziato.
pub const MTU: usize = 1500;
pub const FCS_INIT: u16 = 0xFFFF;
/// Residuo FCS di un frame integro (RFC 1662).
pub const FCS_GOOD: u16 = 0xF0B8;

const FLAG: u8 = 0x7E;
const ESC: u8 = 0x7D;
const CONF_REQ: u8 = 1;
const CONF_ACK: u8 = 2;
const CONF_NAK: u8 = 3;
const CONF_REJ: u8 = 4;
const TERM_REQ: u8 = 5;
const TERM_ACK: u8 = 6;
const CODE_REJ: u8 = 7;
const PROTO_REJ: u8 = 8;
const ECHO_REQ: u8 = 9;
const ECHO_REP: u8 = 10;
const DISC_REQ: u8 = 11;
const OPT_IP: u8 = 3;
const OPT_DNS1: u8 = 129;
/// Ritrasmissione delle richieste di configurazione (RFC 1661: 3 s; qui 1 s, modem locale).
const RETRY_MS: u64 = 1000;
const MAX_TRIES: u8 = 10;
const INBOX: usize = 4;
const FRAME_MAX: usize = MTU + 8;
const ENC_MAX: usize = 2 * FRAME_MAX + 2;

/// FCS-16 (RFC 1662), polinomio 0x8408, bit meno significativo per primo.
pub fn fcs16(mut fcs: u16, data: &[u8]) -> u16 {
    for &b in data {
        fcs ^= b as u16;
        for _ in 0..8 {
            fcs = if fcs & 1 != 0 {
                (fcs >> 1) ^ 0x8408
            } else {
                fcs >> 1
            };
        }
    }
    fcs
}

/// Codifica un frame HDLC: flag, FF 03, protocollo, dati, FCS, flag. Tutti i byte < 0x20, 7D e 7E
/// sono preceduti da 7D e invertiti di 0x20 (ACCM completo: sicuro con ogni modem).
pub fn encode(proto: u16, payload: &[u8], out: &mut [u8]) -> Option<usize> {
    let hdr = [0xFF, 0x03, (proto >> 8) as u8, proto as u8];
    let fcs = !fcs16(fcs16(FCS_INIT, &hdr), payload);
    let mut n = 0;
    let mut put = |b: u8, out: &mut [u8]| -> Option<()> {
        *out.get_mut(n)? = b;
        n += 1;
        Some(())
    };
    put(FLAG, out)?;
    for &b in hdr.iter().chain(payload).chain(&fcs.to_le_bytes()) {
        if b < 0x20 || b == FLAG || b == ESC {
            put(ESC, out)?;
            put(b ^ 0x20, out)?;
        } else {
            put(b, out)?;
        }
    }
    put(FLAG, out)?;
    Some(n)
}

/// Ricompone i frame dal flusso di byte. FCS errato, troppo lungo o troppo corto: scartato.
struct Deframer {
    buf: [u8; FRAME_MAX],
    len: usize,
    esc: bool,
    overflow: bool,
}

impl Deframer {
    /// Ritorna la lunghezza del frame completo (senza FCS) in `buf`.
    fn push(&mut self, b: u8) -> Result<Option<usize>, ()> {
        if b == FLAG {
            let (n, bad) = (self.len, self.overflow);
            self.len = 0;
            self.esc = false;
            self.overflow = false;
            if n == 0 {
                return Ok(None);
            }
            if bad || n < 4 || fcs16(FCS_INIT, &self.buf[..n]) != FCS_GOOD {
                return Err(());
            }
            return Ok(Some(n - 2));
        }
        // ACCM completo: ogni byte di controllo sulla linea è rumore (XON/XOFF), si scarta prima
        // di togliere l'escape (RFC 1662, 4.2).
        if b < 0x20 {
            return Ok(None);
        }
        if b == ESC {
            self.esc = true;
            return Ok(None);
        }
        let b = if self.esc { b ^ 0x20 } else { b };
        self.esc = false;
        if self.len < self.buf.len() {
            self.buf[self.len] = b;
            self.len += 1;
        } else {
            self.overflow = true;
        }
        Ok(None)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Dead,
    /// LCP in negoziazione.
    Establish,
    /// PAP verso il modem.
    Authenticate,
    /// IPCP in negoziazione.
    Network,
    /// IPv4 attivo.
    Open,
    Terminated,
}

/// Stato di una negoziazione (LCP o IPCP): noi abbiamo accettato, loro hanno accettato.
#[derive(Clone, Copy, Default)]
struct Neg {
    we_acked: bool,
    they_acked: bool,
    id: u8,
    sent_at: u64,
    tries: u8,
}

pub struct Ppp {
    phase: Phase,
    rx: Deframer,
    lcp: Neg,
    ipcp: Neg,
    pap: Neg,
    need_pap: bool,
    user: [u8; 32],
    user_len: usize,
    pass: [u8; 32],
    pass_len: usize,
    local_ip: [u8; 4],
    peer_ip: Option<[u8; 4]>,
    dns: [u8; 4],
    want_dns: bool,
    inbox: [[u8; MTU]; INBOX],
    inbox_len: [usize; INBOX],
    head: usize,
    count: usize,
    now: u64,
    /// Frame scartati: FCS errato, coda IP piena, troppo lunghi.
    pub scartati: u32,
}

type Tx<'a> = &'a mut dyn FnMut(&[u8]);

impl Default for Ppp {
    fn default() -> Self {
        Self::new()
    }
}

impl Ppp {
    pub fn new() -> Self {
        Ppp {
            phase: Phase::Dead,
            rx: Deframer {
                buf: [0; FRAME_MAX],
                len: 0,
                esc: false,
                overflow: false,
            },
            lcp: Neg::default(),
            ipcp: Neg::default(),
            pap: Neg::default(),
            need_pap: false,
            user: [0; 32],
            user_len: 0,
            pass: [0; 32],
            pass_len: 0,
            local_ip: [0; 4],
            peer_ip: None,
            dns: [0; 4],
            want_dns: true,
            inbox: [[0; MTU]; INBOX],
            inbox_len: [0; INBOX],
            head: 0,
            count: 0,
            now: 0,
            scartati: 0,
        }
    }

    /// Credenziali PAP dell'APN (spesso vuote). Troncate a 32 byte.
    pub fn set_credentials(&mut self, user: &[u8], pass: &[u8]) {
        self.user_len = user.len().min(32);
        self.user[..self.user_len].copy_from_slice(&user[..self.user_len]);
        self.pass_len = pass.len().min(32);
        self.pass[..self.pass_len].copy_from_slice(&pass[..self.pass_len]);
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// Indirizzo assegnato dalla rete, solo a collegamento aperto.
    pub fn local_ip(&self) -> Option<[u8; 4]> {
        (self.phase == Phase::Open).then_some(self.local_ip)
    }

    pub fn peer_ip(&self) -> Option<[u8; 4]> {
        self.peer_ip.filter(|a| *a != [0; 4])
    }

    /// DNS primario ricevuto in IPCP, se il modem lo ha dato.
    pub fn dns(&self) -> Option<[u8; 4]> {
        (self.phase == Phase::Open && self.want_dns && self.dns != [0; 4]).then_some(self.dns)
    }

    /// Avvia la negoziazione (subito dopo `CONNECT`).
    pub fn start(&mut self, now: u64, tx: Tx) {
        *self = Ppp {
            user: self.user,
            user_len: self.user_len,
            pass: self.pass,
            pass_len: self.pass_len,
            ..Ppp::new()
        };
        self.now = now;
        self.phase = Phase::Establish;
        self.send_lcp_req(tx);
    }

    /// Chiude il collegamento (Terminate-Request).
    pub fn close(&mut self, tx: Tx) {
        if matches!(self.phase, Phase::Dead | Phase::Terminated) {
            return;
        }
        self.lcp.id = self.lcp.id.wrapping_add(1);
        let p = [TERM_REQ, self.lcp.id, 0, 4];
        send(PROTO_LCP, &p, tx);
        self.phase = Phase::Terminated;
    }

    /// Byte ricevuti dalla porta del modem.
    pub fn input(&mut self, now: u64, bytes: &[u8], tx: Tx) {
        self.now = now;
        for &b in bytes {
            match self.rx.push(b) {
                Ok(Some(n)) => {
                    let mut f = [0u8; FRAME_MAX];
                    f[..n].copy_from_slice(&self.rx.buf[..n]);
                    self.frame(&f[..n], tx);
                }
                Ok(None) => {}
                Err(()) => self.scartati += 1,
            }
        }
    }

    /// Ritrasmissioni. Da chiamare periodicamente.
    pub fn tick(&mut self, now: u64, tx: Tx) {
        self.now = now;
        let (neg, what) = match self.phase {
            Phase::Establish if !self.lcp.they_acked => (self.lcp, 0),
            Phase::Authenticate => (self.pap, 1),
            Phase::Network if !self.ipcp.they_acked => (self.ipcp, 2),
            _ => return,
        };
        if now.saturating_sub(neg.sent_at) < RETRY_MS {
            return;
        }
        if neg.tries >= MAX_TRIES {
            self.phase = Phase::Dead;
            return;
        }
        match what {
            0 => self.send_lcp_req(tx),
            1 => self.send_pap(tx),
            _ => self.send_ipcp_req(tx),
        }
    }

    /// Invia un pacchetto IPv4. Falso se il collegamento non è aperto o il pacchetto è troppo lungo.
    pub fn send_ip(&mut self, pkt: &[u8], tx: Tx) -> bool {
        if self.phase != Phase::Open || pkt.is_empty() || pkt.len() > MTU {
            return false;
        }
        send(PROTO_IP, pkt, tx);
        true
    }

    /// Prossimo pacchetto IPv4 ricevuto.
    pub fn recv_ip(&mut self, out: &mut [u8]) -> Option<usize> {
        if self.count == 0 {
            return None;
        }
        let n = self.inbox_len[self.head].min(out.len());
        out[..n].copy_from_slice(&self.inbox[self.head][..n]);
        self.head = (self.head + 1) % INBOX;
        self.count -= 1;
        Some(n)
    }

    fn frame(&mut self, f: &[u8], tx: Tx) {
        // Indirizzo e controllo possono mancare (ACFC), il protocollo può essere di 1 byte (PFC).
        let f = if f.starts_with(&[0xFF, 0x03]) {
            &f[2..]
        } else {
            f
        };
        let (proto, info) = match f {
            [p, rest @ ..] if p & 1 == 1 => (*p as u16, rest),
            [a, b, rest @ ..] => (u16::from_be_bytes([*a, *b]), rest),
            _ => return,
        };
        match proto {
            PROTO_LCP => self.on_lcp(info, tx),
            PROTO_PAP if self.phase == Phase::Authenticate => self.on_pap(info, tx),
            PROTO_IPCP if matches!(self.phase, Phase::Network | Phase::Open) => {
                self.on_ipcp(info, tx)
            }
            PROTO_IP if self.phase == Phase::Open => {
                if self.count == INBOX || info.len() > MTU {
                    self.scartati += 1;
                    return;
                }
                let slot = (self.head + self.count) % INBOX;
                self.inbox[slot][..info.len()].copy_from_slice(info);
                self.inbox_len[slot] = info.len();
                self.count += 1;
            }
            _ if matches!(
                self.phase,
                Phase::Authenticate | Phase::Network | Phase::Open
            ) =>
            {
                // Protocollo non supportato (es. IPv6CP, CCP): Protocol-Reject (RFC 1661 5.7).
                let mut p = [0u8; 64];
                let k = info.len().min(p.len() - 6);
                self.lcp.id = self.lcp.id.wrapping_add(1);
                p[..2].copy_from_slice(&[PROTO_REJ, self.lcp.id]);
                p[2..4].copy_from_slice(&((6 + k) as u16).to_be_bytes());
                p[4..6].copy_from_slice(&proto.to_be_bytes());
                p[6..6 + k].copy_from_slice(&info[..k]);
                send(PROTO_LCP, &p[..6 + k], tx);
            }
            _ => {}
        }
    }

    fn on_lcp(&mut self, pkt: &[u8], tx: Tx) {
        let Some((code, id, data)) = split(pkt) else {
            return;
        };
        match code {
            CONF_REQ => {
                if self.phase != Phase::Establish {
                    // Rinegoziazione chiesta dal modem: si riparte da LCP.
                    self.phase = Phase::Establish;
                    self.lcp = Neg::default();
                    self.ipcp = Neg::default();
                    self.send_lcp_req(tx);
                }
                let mut rej = [0u8; 64];
                let mut nak = [0u8; 8];
                let (mut nr, mut nn) = (0, 0);
                let mut pap = false;
                for opt in options(data) {
                    match (opt[0], opt.len()) {
                        // MRU, ACCM, Magic-Number: accettati.
                        (1, 4) | (2, 6) | (5, 6) => {}
                        // Autenticazione: solo PAP. Altro (CHAP): proponiamo PAP.
                        (3, 4) if opt[2..4] == [0xC0, 0x23] => pap = true,
                        (3, _) if nn == 0 => {
                            nak[..4].copy_from_slice(&[3, 4, 0xC0, 0x23]);
                            nn = 4;
                        }
                        _ => {
                            if nr + opt.len() <= rej.len() {
                                rej[nr..nr + opt.len()].copy_from_slice(opt);
                                nr += opt.len();
                            }
                        }
                    }
                }
                if nr > 0 {
                    reply(PROTO_LCP, CONF_REJ, id, &rej[..nr], tx);
                } else if nn > 0 {
                    reply(PROTO_LCP, CONF_NAK, id, &nak[..nn], tx);
                } else {
                    reply(PROTO_LCP, CONF_ACK, id, data, tx);
                    self.lcp.we_acked = true;
                    self.need_pap = pap;
                }
            }
            CONF_ACK if id == self.lcp.id => self.lcp.they_acked = true,
            CONF_NAK | CONF_REJ if id == self.lcp.id => self.send_lcp_req(tx),
            TERM_REQ => {
                reply(PROTO_LCP, TERM_ACK, id, &[], tx);
                self.phase = Phase::Terminated;
            }
            TERM_ACK => {
                if self.phase == Phase::Terminated {
                    self.phase = Phase::Dead;
                }
            }
            ECHO_REQ if self.phase != Phase::Establish => {
                // Magic-Number non negoziato: il nostro vale 0. Si rimanda il resto dei dati.
                let mut p = [0u8; 64];
                let k = data.len().saturating_sub(4).min(p.len() - 4);
                p[4..4 + k].copy_from_slice(&data[4..4 + k]);
                reply(PROTO_LCP, ECHO_REP, id, &p[..4 + k], tx);
            }
            ECHO_REP | DISC_REQ | CODE_REJ | PROTO_REJ | CONF_ACK | CONF_NAK | CONF_REJ
            | ECHO_REQ => {}
            _ => {
                let k = pkt.len().min(60);
                reply(PROTO_LCP, CODE_REJ, id, &pkt[..k], tx);
            }
        }
        if self.phase == Phase::Establish && self.lcp.we_acked && self.lcp.they_acked {
            if self.need_pap {
                self.phase = Phase::Authenticate;
                self.send_pap(tx);
            } else {
                self.phase = Phase::Network;
                self.send_ipcp_req(tx);
            }
        }
    }

    fn on_pap(&mut self, pkt: &[u8], tx: Tx) {
        let Some((code, id, _)) = split(pkt) else {
            return;
        };
        if id != self.pap.id {
            return;
        }
        match code {
            2 => {
                self.phase = Phase::Network;
                self.send_ipcp_req(tx);
            }
            3 => self.phase = Phase::Dead, // Authenticate-Nak: credenziali rifiutate.
            _ => {}
        }
    }

    fn on_ipcp(&mut self, pkt: &[u8], tx: Tx) {
        let Some((code, id, data)) = split(pkt) else {
            return;
        };
        match code {
            CONF_REQ => {
                let mut rej = [0u8; 64];
                let mut nr = 0;
                for opt in options(data) {
                    if opt[0] == OPT_IP && opt.len() == 6 {
                        self.peer_ip = Some([opt[2], opt[3], opt[4], opt[5]]);
                    } else if nr + opt.len() <= rej.len() {
                        // Compressione VJ e altro: non supportati.
                        rej[nr..nr + opt.len()].copy_from_slice(opt);
                        nr += opt.len();
                    }
                }
                if nr > 0 {
                    reply(PROTO_IPCP, CONF_REJ, id, &rej[..nr], tx);
                } else if self.peer_ip == Some([0; 4]) {
                    // Il modem chiede a noi il suo indirizzo: gliene diamo uno convenzionale.
                    reply(PROTO_IPCP, CONF_NAK, id, &[OPT_IP, 6, 10, 64, 64, 64], tx);
                } else {
                    reply(PROTO_IPCP, CONF_ACK, id, data, tx);
                    self.ipcp.we_acked = true;
                }
            }
            CONF_ACK if id == self.ipcp.id => self.ipcp.they_acked = true,
            CONF_NAK if id == self.ipcp.id => {
                for opt in options(data) {
                    if opt.len() == 6 {
                        let v = [opt[2], opt[3], opt[4], opt[5]];
                        match opt[0] {
                            OPT_IP => self.local_ip = v,
                            OPT_DNS1 => self.dns = v,
                            _ => {}
                        }
                    }
                }
                self.send_ipcp_req(tx);
            }
            CONF_REJ if id == self.ipcp.id => {
                for opt in options(data) {
                    if opt[0] == OPT_DNS1 {
                        self.want_dns = false;
                    }
                }
                self.send_ipcp_req(tx);
            }
            TERM_REQ => {
                reply(PROTO_IPCP, TERM_ACK, id, &[], tx);
                self.phase = Phase::Terminated;
            }
            _ => {}
        }
        if self.phase == Phase::Network && self.ipcp.we_acked && self.ipcp.they_acked {
            self.phase = Phase::Open;
        }
    }

    fn send_lcp_req(&mut self, tx: Tx) {
        bump(&mut self.lcp, self.now);
        // Nessuna opzione: valori di default (MRU 1500, ACCM completo, niente compressione).
        reply(PROTO_LCP, CONF_REQ, self.lcp.id, &[], tx);
    }

    fn send_pap(&mut self, tx: Tx) {
        bump(&mut self.pap, self.now);
        let mut p = [0u8; 66];
        let (u, w) = (self.user_len, self.pass_len);
        p[0] = u as u8;
        p[1..1 + u].copy_from_slice(&self.user[..u]);
        p[1 + u] = w as u8;
        p[2 + u..2 + u + w].copy_from_slice(&self.pass[..w]);
        reply(PROTO_PAP, 1, self.pap.id, &p[..2 + u + w], tx);
    }

    fn send_ipcp_req(&mut self, tx: Tx) {
        bump(&mut self.ipcp, self.now);
        let mut o = [0u8; 12];
        o[..2].copy_from_slice(&[OPT_IP, 6]);
        o[2..6].copy_from_slice(&self.local_ip);
        let mut n = 6;
        if self.want_dns {
            o[6..8].copy_from_slice(&[OPT_DNS1, 6]);
            o[8..12].copy_from_slice(&self.dns);
            n = 12;
        }
        reply(PROTO_IPCP, CONF_REQ, self.ipcp.id, &o[..n], tx);
    }
}

fn bump(n: &mut Neg, now: u64) {
    n.id = n.id.wrapping_add(1);
    n.sent_at = now;
    n.tries += 1;
}

/// Pacchetto di controllo: codice, id, dati (lunghezza dal campo, mai oltre il frame).
fn split(pkt: &[u8]) -> Option<(u8, u8, &[u8])> {
    if pkt.len() < 4 {
        return None;
    }
    let len = (u16::from_be_bytes([pkt[2], pkt[3]]) as usize).clamp(4, pkt.len());
    Some((pkt[0], pkt[1], &pkt[4..len]))
}

/// Opzioni tipo-lunghezza-valore. Si ferma alla prima malformata.
fn options(mut d: &[u8]) -> impl Iterator<Item = &[u8]> {
    core::iter::from_fn(move || {
        if d.len() < 2 || (d[1] as usize) < 2 || d[1] as usize > d.len() {
            return None;
        }
        let (o, rest) = d.split_at(d[1] as usize);
        d = rest;
        Some(o)
    })
}

fn reply(proto: u16, code: u8, id: u8, data: &[u8], tx: Tx) {
    let mut p = [0u8; 128];
    let k = data.len().min(p.len() - 4);
    p[0] = code;
    p[1] = id;
    p[2..4].copy_from_slice(&((4 + k) as u16).to_be_bytes());
    p[4..4 + k].copy_from_slice(&data[..k]);
    send(proto, &p[..4 + k], tx);
}

fn send(proto: u16, payload: &[u8], tx: Tx) {
    let mut f = [0u8; ENC_MAX];
    if let Some(n) = encode(proto, payload, &mut f) {
        tx(&f[..n]);
    }
}

/// Porta seriale del modem in modo dati (dopo `CONNECT`): byte grezzi, senza bloccare.
pub trait Serial {
    fn write(&mut self, bytes: &[u8]);
    /// Copia i byte disponibili in `buf`; 0 se nulla.
    fn read(&mut self, buf: &mut [u8]) -> usize;
}

/// Scheda IP per `Link` sopra PPP: pacchetti IPv4 nudi (`ip_only`).
pub struct PppNic<S: Serial> {
    pub ppp: Ppp,
    pub port: S,
    now: u64,
}

impl<S: Serial> PppNic<S> {
    pub fn new(port: S) -> Self {
        PppNic {
            ppp: Ppp::new(),
            port,
            now: 0,
        }
    }

    /// Avvia la negoziazione.
    pub fn start(&mut self, now: u64) {
        let port = &mut self.port;
        self.now = now;
        self.ppp.start(now, &mut |d: &[u8]| port.write(d));
    }

    /// Legge la porta e fa avanzare PPP (ritrasmissioni comprese).
    pub fn pump(&mut self, now: u64) {
        self.now = now;
        let mut buf = [0u8; 512];
        loop {
            let n = self.port.read(&mut buf);
            if n == 0 {
                break;
            }
            let port = &mut self.port;
            self.ppp
                .input(now, &buf[..n], &mut |d: &[u8]| port.write(d));
        }
        let port = &mut self.port;
        self.ppp.tick(now, &mut |d: &[u8]| port.write(d));
    }

    pub fn close(&mut self) {
        let port = &mut self.port;
        self.ppp.close(&mut |d: &[u8]| port.write(d));
    }
}

impl<S: Serial> crate::Nic for PppNic<S> {
    fn mac(&self) -> [u8; 6] {
        [0; 6]
    }
    fn tx(&mut self, frame: &[u8]) -> bool {
        let port = &mut self.port;
        self.ppp.send_ip(frame, &mut |d: &[u8]| port.write(d))
    }
    fn rx(&mut self, out: &mut [u8; crate::MTU]) -> Option<usize> {
        let now = self.now;
        self.pump(now);
        self.ppp.recv_ip(out)
    }
    fn ip_only(&self) -> bool {
        true
    }
}
