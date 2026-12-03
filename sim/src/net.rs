//! Microkernel rete nel simulatore: frame ethernet e checksum IPv4 (RFC 1071).
//! Code a byte a dimensione fissa: il link non alloca. Lo stack TCP/IP è un microkernel separato
//! che usa questo livello. Nessun hardware reale.
//! Regole: docs/resource-microkernels.md, sezione 4.1.

use crate::resource::{Arch, Kind, Manifest, Microkernel, Status};

pub const MTU: usize = 1500;
pub const ETH_HEADER: usize = 14;
/// Frame massimo sul filo: intestazione più MTU.
pub const FRAME_MAX: usize = ETH_HEADER + MTU;
/// Byte per coda (ricezione e trasmissione). Ogni frame occupa 2 byte di prefisso più il frame.
pub const LINK_BYTES: usize = 4096;

pub const NET_MANIFEST: Manifest = Manifest {
    name: "net-ethernet-generic",
    kind: Kind::Network,
    archs: &[Arch::Arm64, Arch::X86_64],
    required: true,
    bytes: 8 * 1024,
    queue_depth: 16,
    deps: &[],
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetError {
    TooShort,
    TooLarge,
    /// Coda piena (numero di frame o byte).
    Full,
    /// Buffer di uscita troppo piccolo.
    NoSpace,
    /// Link giù.
    Down,
    /// MAC sorgente multicast o broadcast: non valido su ethernet (IEEE 802.3).
    BadSource,
    /// Tabella dei gruppi multicast piena.
    NoGroup,
}

/// Gruppi multicast iscrivibili insieme (es. IPv6 all-nodes, solicited-node, mDNS).
pub const MAX_GROUPS: usize = 4;

fn is_multicast(mac: &[u8; 6]) -> bool {
    mac[0] & 1 != 0
}

/// Contatori del link: il monitor di rete e il monolite li leggono senza toccare le code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkCounters {
    pub rx_ok: u32,
    /// Frame non per noi (altro MAC o gruppo non iscritto).
    pub rx_filtered: u32,
    /// Frame malformati o con sorgente non valida.
    pub rx_bad: u32,
    /// Frame validi persi per coda piena.
    pub rx_full: u32,
    pub tx_ok: u32,
    pub tx_full: u32,
}

pub use crate::csum::internet_checksum;

pub const BROADCAST: [u8; 6] = [0xff; 6];

/// Vista di un frame grezzo: il payload è una fetta di `raw`, nessuna copia.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameRef<'a> {
    pub dst: [u8; 6],
    pub src: [u8; 6],
    pub ethertype: u16,
    pub payload: &'a [u8],
}

impl<'a> FrameRef<'a> {
    pub fn parse(raw: &'a [u8]) -> Result<FrameRef<'a>, NetError> {
        if raw.len() < ETH_HEADER {
            return Err(NetError::TooShort);
        }
        if raw.len() - ETH_HEADER > MTU {
            return Err(NetError::TooLarge);
        }
        Ok(FrameRef {
            dst: raw[0..6].try_into().unwrap(),
            src: raw[6..12].try_into().unwrap(),
            ethertype: u16::from_be_bytes([raw[12], raw[13]]),
            payload: &raw[ETH_HEADER..],
        })
    }
}

/// Scrive un frame in `out`. Ritorna la lunghezza scritta.
pub fn encode_frame(
    out: &mut [u8],
    dst: &[u8; 6],
    src: &[u8; 6],
    ethertype: u16,
    payload: &[u8],
) -> Result<usize, NetError> {
    if payload.len() > MTU {
        return Err(NetError::TooLarge);
    }
    let total = ETH_HEADER + payload.len();
    if out.len() < total {
        return Err(NetError::NoSpace);
    }
    out[0..6].copy_from_slice(dst);
    out[6..12].copy_from_slice(src);
    out[12..14].copy_from_slice(&ethertype.to_be_bytes());
    out[ETH_HEADER..total].copy_from_slice(payload);
    Ok(total)
}

/// Coda FIFO di frame grezzi in un buffer circolare a byte fisso.
struct Ring {
    buf: [u8; LINK_BYTES],
    /// Indice del byte più vecchio.
    head: usize,
    /// Byte occupati, prefissi compresi.
    used: usize,
    frames: usize,
    /// Numero massimo di frame in coda.
    cap: usize,
}

impl Ring {
    const fn new(cap: usize) -> Self {
        Self { buf: [0; LINK_BYTES], head: 0, used: 0, frames: 0, cap }
    }

    fn push(&mut self, raw: &[u8]) -> Result<(), NetError> {
        let need = raw.len() + 2;
        if self.frames >= self.cap || LINK_BYTES - self.used < need {
            return Err(NetError::Full);
        }
        let mut at = (self.head + self.used) % LINK_BYTES;
        for &b in (raw.len() as u16).to_be_bytes().iter().chain(raw) {
            self.buf[at] = b;
            at = (at + 1) % LINK_BYTES;
        }
        self.used += need;
        self.frames += 1;
        Ok(())
    }

    fn pop(&mut self, out: &mut [u8; FRAME_MAX]) -> Option<usize> {
        if self.frames == 0 {
            return None;
        }
        let len = u16::from_be_bytes([self.buf[self.head], self.buf[(self.head + 1) % LINK_BYTES]]) as usize;
        let mut at = (self.head + 2) % LINK_BYTES;
        for o in out[..len].iter_mut() {
            *o = self.buf[at];
            at = (at + 1) % LINK_BYTES;
        }
        self.head = at;
        self.used -= len + 2;
        self.frames -= 1;
        Some(len)
    }
}

/// Link ethernet con stato: code di ricezione e trasmissione a byte fissi, filtro per MAC.
pub struct NetLink {
    mac: [u8; 6],
    up: bool,
    rx: Ring,
    tx: Ring,
    groups: [Option<[u8; 6]>; MAX_GROUPS],
    counters: LinkCounters,
}

impl NetLink {
    /// `depth` è il numero massimo di frame per coda; lo spazio in byte è `LINK_BYTES`.
    pub fn new(mac: [u8; 6], depth: usize) -> Self {
        Self {
            mac,
            up: true,
            rx: Ring::new(depth),
            tx: Ring::new(depth),
            groups: [None; MAX_GROUPS],
            counters: LinkCounters::default(),
        }
    }

    pub fn counters(&self) -> LinkCounters {
        self.counters
    }

    /// Iscrive il link a un gruppo multicast. Iscriversi due volte non occupa due posti.
    pub fn join(&mut self, group: [u8; 6]) -> Result<(), NetError> {
        if !is_multicast(&group) || group == BROADCAST {
            return Err(NetError::BadSource);
        }
        if self.groups.contains(&Some(group)) {
            return Ok(());
        }
        let free = self.groups.iter_mut().find(|g| g.is_none()).ok_or(NetError::NoGroup)?;
        *free = Some(group);
        Ok(())
    }

    pub fn leave(&mut self, group: [u8; 6]) {
        for g in self.groups.iter_mut().filter(|g| **g == Some(group)) {
            *g = None;
        }
    }

    fn accepts(&self, dst: &[u8; 6]) -> bool {
        *dst == self.mac || *dst == BROADCAST || (is_multicast(dst) && self.groups.contains(&Some(*dst)))
    }

    pub fn set_link(&mut self, up: bool) {
        self.up = up;
    }

    /// Accoda un frame in trasmissione. Rifiuta payload oltre MTU prima di accodare.
    pub fn send(&mut self, dst: &[u8; 6], src: &[u8; 6], ethertype: u16, payload: &[u8]) -> Result<(), NetError> {
        if !self.up {
            return Err(NetError::Down);
        }
        if is_multicast(src) {
            return Err(NetError::BadSource);
        }
        let mut buf = [0u8; FRAME_MAX];
        let n = encode_frame(&mut buf, dst, src, ethertype, payload)?;
        let r = self.tx.push(&buf[..n]);
        match r {
            Ok(()) => self.counters.tx_ok += 1,
            Err(_) => self.counters.tx_full += 1,
        }
        r
    }

    /// Riceve un frame grezzo. Accetta il proprio MAC, il broadcast e i gruppi iscritti.
    /// Ritorna true se accettato.
    pub fn receive(&mut self, raw: &[u8]) -> Result<bool, NetError> {
        if !self.up {
            return Err(NetError::Down);
        }
        let f = match FrameRef::parse(raw) {
            Ok(f) => f,
            Err(e) => {
                self.counters.rx_bad += 1;
                return Err(e);
            }
        };
        if is_multicast(&f.src) {
            self.counters.rx_bad += 1;
            return Err(NetError::BadSource);
        }
        if !self.accepts(&f.dst) {
            self.counters.rx_filtered += 1;
            return Ok(false);
        }
        match self.rx.push(raw) {
            Ok(()) => {
                self.counters.rx_ok += 1;
                Ok(true)
            }
            Err(e) => {
                self.counters.rx_full += 1;
                Err(e)
            }
        }
    }

    /// Estrae il prossimo frame ricevuto in `out`; ritorna la sua lunghezza.
    pub fn next_rx(&mut self, out: &mut [u8; FRAME_MAX]) -> Option<usize> {
        self.rx.pop(out)
    }

    /// Estrae il prossimo frame da trasmettere in `out`; ritorna la sua lunghezza.
    pub fn next_tx(&mut self, out: &mut [u8; FRAME_MAX]) -> Option<usize> {
        self.tx.pop(out)
    }
}

impl Microkernel for NetLink {
    fn manifest(&self) -> Manifest {
        NET_MANIFEST
    }
    fn status(&self) -> Status {
        if self.up { Status::Ready } else { Status::Stopped }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: [u8; 6] = [2, 0, 0, 0, 0, 1];
    const PEER: [u8; 6] = [2, 0, 0, 0, 0, 2];
    const MDNS: [u8; 6] = [0x01, 0x00, 0x5e, 0x00, 0x00, 0xfb];

    fn frame(dst: [u8; 6], src: [u8; 6]) -> ([u8; FRAME_MAX], usize) {
        let mut b = [0u8; FRAME_MAX];
        let n = encode_frame(&mut b, &dst, &src, 0x0800, &[1, 2, 3]).unwrap();
        (b, n)
    }

    #[test]
    fn sorgente_multicast_rifiutata() {
        let mut l = NetLink::new(ME, 4);
        let (b, n) = frame(ME, MDNS);
        assert_eq!(l.receive(&b[..n]), Err(NetError::BadSource));
        assert_eq!(l.send(&PEER, &BROADCAST, 0x0800, &[]), Err(NetError::BadSource));
        assert_eq!(l.counters().rx_bad, 1);
    }

    #[test]
    fn multicast_solo_se_iscritti() {
        let mut l = NetLink::new(ME, 4);
        let (b, n) = frame(MDNS, PEER);
        assert_eq!(l.receive(&b[..n]), Ok(false));
        l.join(MDNS).unwrap();
        l.join(MDNS).unwrap(); // idempotente
        assert_eq!(l.receive(&b[..n]), Ok(true));
        l.leave(MDNS);
        assert_eq!(l.receive(&b[..n]), Ok(false));
        let c = l.counters();
        assert_eq!((c.rx_ok, c.rx_filtered), (1, 2));
    }

    #[test]
    fn tabella_gruppi_limitata() {
        let mut l = NetLink::new(ME, 4);
        for i in 0..MAX_GROUPS as u8 {
            l.join([0x33, 0x33, 0, 0, 0, i]).unwrap();
        }
        assert_eq!(l.join([0x33, 0x33, 0, 0, 0, 99]), Err(NetError::NoGroup));
        assert_eq!(l.join(PEER), Err(NetError::BadSource)); // unicast non è un gruppo
    }

    #[test]
    fn contatori_coda_piena() {
        let mut l = NetLink::new(ME, 1);
        let (b, n) = frame(ME, PEER);
        l.receive(&b[..n]).unwrap();
        assert_eq!(l.receive(&b[..n]), Err(NetError::Full));
        l.send(&PEER, &ME, 0x0800, &[]).unwrap();
        assert_eq!(l.send(&PEER, &ME, 0x0800, &[]), Err(NetError::Full));
        let c = l.counters();
        assert_eq!((c.rx_ok, c.rx_full, c.tx_ok, c.tx_full), (1, 1, 1, 1));
    }
}
