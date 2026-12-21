//! Firewall del dispositivo stesso (non del router): in ingresso passa solo ciò che serve.
//! Passano: ARP e non-IPv4, risposte a ciò che il dispositivo ha iniziato (tracciamento delle
//! connessioni), DHCP, i pacchetti diretti a una porta di un servizio acceso e il multicast.
//! Il resto è scartato. Sans-io: il chiamante passa frame (con Ethernet) e il tempo in ms.
use alloc::vec::Vec;

const HDR: usize = 14;
const MAX_FLOWS: usize = 256;
const TCP_MS: u64 = 300_000;
const UDP_MS: u64 = 60_000;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Flow {
    proto: u8,
    /// Porta del dispositivo, indirizzo e porta dell'altro capo.
    lport: u16,
    rip: [u8; 4],
    rport: u16,
    last: u64,
}

#[derive(Default)]
pub struct HostFw {
    pub on: bool,
    /// Servizi in ascolto: (protocollo IP, porta).
    pub open: Vec<(u8, u16)>,
    pub flows: Vec<Flow>,
}

/// (protocollo, sorgente, destinazione, porta sorgente, porta destinazione) di un frame IPv4.
fn parse(f: &[u8]) -> Option<(u8, [u8; 4], [u8; 4], u16, u16, u8)> {
    if f.len() < HDR + 20 || f[12] != 8 || f[13] != 0 {
        return None;
    }
    let ip = &f[HDR..];
    let ihl = (ip[0] & 15) as usize * 4;
    let p = ip[9];
    let (sp, dp) = if (p == 6 || p == 17) && ip.len() >= ihl + 4 { (u16::from_be_bytes([ip[ihl], ip[ihl + 1]]), u16::from_be_bytes([ip[ihl + 2], ip[ihl + 3]])) } else { (0, 0) };
    let kind = if p == 1 && ip.len() > ihl { ip[ihl] } else { 0 };
    Some((p, ip[12..16].try_into().ok()?, ip[16..20].try_into().ok()?, sp, dp, kind))
}

impl HostFw {
    /// Un frame uscito dal dispositivo: ricorda il flusso, così la risposta passa.
    pub fn out(&mut self, f: &[u8], now: u64) {
        if !self.on {
            return;
        }
        let Some((p, _, dst, sp, dp, _)) = parse(f) else { return };
        if p != 6 && p != 17 {
            return;
        }
        let fl = Flow { proto: p, lport: sp, rip: dst, rport: dp, last: now };
        if let Some(x) = self.flows.iter_mut().find(|x| x.proto == p && x.lport == sp && x.rip == dst && x.rport == dp) {
            x.last = now;
            return;
        }
        if self.flows.len() >= MAX_FLOWS {
            self.flows.retain(|x| now - x.last < if x.proto == 6 { TCP_MS } else { UDP_MS });
            if self.flows.len() >= MAX_FLOWS {
                self.flows.remove(0);
            }
        }
        self.flows.push(fl);
    }

    /// Un frame in arrivo: vero se passa.
    pub fn inbound(&mut self, f: &[u8], now: u64) -> bool {
        if !self.on {
            return true;
        }
        let Some((p, src, dst, sp, dp, kind)) = parse(f) else { return true };
        let ip = &f[HDR..];
        // Frammenti dopo il primo: il kernel non li riassembla.
        if u16::from_be_bytes([ip[6], ip[7]]) & 0x1FFF != 0 {
            return false;
        }
        if dst[0] >= 224 {
            return true;
        }
        match p {
            // Risposta di eco e messaggi d'errore sì; richiesta di eco no.
            1 => matches!(kind, 0 | 3 | 11 | 12),
            6 | 17 => {
                if p == 17 && sp == 67 && dp == 68 {
                    return true;
                }
                if self.open.contains(&(p, dp)) {
                    return true;
                }
                let life = if p == 6 { TCP_MS } else { UDP_MS };
                match self.flows.iter_mut().find(|x| x.proto == p && x.lport == dp && x.rip == src && x.rport == sp && now - x.last < life) {
                    Some(x) => {
                        x.last = now;
                        true
                    }
                    None => false,
                }
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn pkt(p: u8, src: [u8; 4], dst: [u8; 4], sp: u16, dp: u16) -> Vec<u8> {
        let mut f = vec![0u8; HDR + 28];
        f[12] = 8;
        f[HDR] = 0x45;
        f[HDR + 9] = p;
        f[HDR + 12..HDR + 16].copy_from_slice(&src);
        f[HDR + 16..HDR + 20].copy_from_slice(&dst);
        f[HDR + 20..HDR + 22].copy_from_slice(&sp.to_be_bytes());
        f[HDR + 22..HDR + 24].copy_from_slice(&dp.to_be_bytes());
        f
    }
    const ME: [u8; 4] = [10, 0, 0, 2];
    const WEB: [u8; 4] = [1, 2, 3, 4];

    #[test]
    fn spento_passa_tutto() {
        let mut fw = HostFw::default();
        assert!(fw.inbound(&pkt(6, WEB, ME, 1, 2), 0));
    }

    #[test]
    fn solo_risposte_e_servizi() {
        let mut fw = HostFw { on: true, open: vec![(6, 443)], ..Default::default() };
        assert!(!fw.inbound(&pkt(6, WEB, ME, 80, 40000), 0), "nessuno l'ha chiesto");
        fw.out(&pkt(6, ME, WEB, 40000, 80), 0);
        assert!(fw.inbound(&pkt(6, WEB, ME, 80, 40000), 10), "risposta");
        assert!(!fw.inbound(&pkt(6, [9, 9, 9, 9], ME, 80, 40000), 10), "altro indirizzo");
        assert!(!fw.inbound(&pkt(6, WEB, ME, 80, 40000), 10 + TCP_MS), "scaduto");
        assert!(fw.inbound(&pkt(6, [9, 9, 9, 9], ME, 5555, 443), 0), "servizio acceso");
        assert!(!fw.inbound(&pkt(6, [9, 9, 9, 9], ME, 5555, 22), 0), "servizio spento");
        assert!(fw.inbound(&pkt(17, WEB, ME, 67, 68), 0), "DHCP");
        assert!(!fw.inbound(&pkt(17, WEB, ME, 1, 5353), 0), "UDP non richiesto");
    }

    #[test]
    fn eco_e_non_ip() {
        let mut fw = HostFw { on: true, ..Default::default() };
        let mut p = pkt(1, WEB, ME, 0, 0);
        p[HDR + 20] = 8;
        assert!(!fw.inbound(&p, 0), "richiesta di eco");
        p[HDR + 20] = 0;
        assert!(fw.inbound(&p, 0), "risposta di eco");
        let mut arp = vec![0u8; 42];
        arp[12] = 8;
        arp[13] = 6;
        assert!(fw.inbound(&arp, 0));
    }
}
