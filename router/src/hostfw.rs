//! Firewall del dispositivo stesso (non del router): in ingresso passa solo ciò che serve.
//! Passano: ARP e non-IP, risposte a ciò che il dispositivo ha iniziato (tracciamento delle
//! connessioni), DHCP, i pacchetti diretti a una porta di un servizio acceso e il multicast.
//! IPv6 con le stesse regole; ICMPv6 passa tutto tranne la richiesta di eco (serve a NDP e SLAAC).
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
    /// IPv4 come IPv6 mappato (::ffff:a.b.c.d).
    rip: [u8; 16],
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

fn mapped(a: &[u8]) -> [u8; 16] {
    let mut m = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 0, 0, 0, 0];
    m[12..].copy_from_slice(a);
    m
}

/// Un frame IP: (protocollo, sorgente, destinazione, porta sorgente, porta destinazione, tipo
/// ICMP, frammento successivo al primo, multicast). Indirizzi IPv4 mappati in IPv6.
type Pkt = (u8, [u8; 16], [u8; 16], u16, u16, u8, bool, bool);
fn parse(f: &[u8]) -> Option<Pkt> {
    let ip = f.get(HDR..)?;
    let (p, src, dst, l4, frag, mc) = match (f[12], f[13]) {
        (8, 0) if ip.len() >= 20 => {
            let ihl = (ip[0] & 15) as usize * 4;
            let frag = u16::from_be_bytes([ip[6], ip[7]]) & 0x1FFF != 0;
            (ip[9], mapped(&ip[12..16]), mapped(&ip[16..20]), ihl, frag, ip[16] >= 224)
        }
        // Le intestazioni di estensione non si seguono: next header diverso da TCP/UDP/ICMPv6 non passa.
        (0x86, 0xdd) if ip.len() >= 40 => (ip[6], ip[8..24].try_into().ok()?, ip[24..40].try_into().ok()?, 40, false, ip[24] == 0xff),
        _ => return None,
    };
    let (sp, dp) = if (p == 6 || p == 17) && ip.len() >= l4 + 4 { (u16::from_be_bytes([ip[l4], ip[l4 + 1]]), u16::from_be_bytes([ip[l4 + 2], ip[l4 + 3]])) } else { (0, 0) };
    let kind = if (p == 1 || p == 58) && ip.len() > l4 { ip[l4] } else { 0 };
    Some((p, src, dst, sp, dp, kind, frag, mc))
}

impl HostFw {
    /// Un frame uscito dal dispositivo: ricorda il flusso, così la risposta passa.
    pub fn out(&mut self, f: &[u8], now: u64) {
        if !self.on {
            return;
        }
        let Some((p, _, dst, sp, dp, ..)) = parse(f) else { return };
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
        let Some((p, src, _, sp, dp, kind, frag, mc)) = parse(f) else { return true };
        // Frammenti dopo il primo: il kernel non li riassembla.
        if frag {
            return false;
        }
        if mc {
            return true;
        }
        match p {
            // Risposta di eco e messaggi d'errore sì; richiesta di eco no.
            1 => matches!(kind, 0 | 3 | 11 | 12),
            58 => kind != 128,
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

    /// Frame IPv6 con `p` (TCP, UDP o ICMPv6) e porte (o tipo ICMPv6 in `sp >> 8`).
    fn pkt6(p: u8, src: u8, dst: u8, sp: u16, dp: u16) -> Vec<u8> {
        let mut f = vec![0u8; HDR + 48];
        f[12..14].copy_from_slice(&[0x86, 0xdd]);
        f[HDR] = 0x60;
        f[HDR + 6] = p;
        f[HDR + 8] = 0x20;
        f[HDR + 23] = src;
        f[HDR + 24] = if dst == 0xff { 0xff } else { 0x20 };
        f[HDR + 39] = dst;
        f[HDR + 40..HDR + 42].copy_from_slice(&sp.to_be_bytes());
        f[HDR + 42..HDR + 44].copy_from_slice(&dp.to_be_bytes());
        f
    }

    #[test]
    fn ipv6_stesse_regole() {
        let mut fw = HostFw { on: true, open: vec![(6, 443)], ..Default::default() };
        assert!(!fw.inbound(&pkt6(6, 7, 2, 80, 40000), 0), "nessuno l'ha chiesto");
        fw.out(&pkt6(6, 2, 7, 40000, 80), 0);
        assert!(fw.inbound(&pkt6(6, 7, 2, 80, 40000), 10), "risposta");
        assert!(!fw.inbound(&pkt6(6, 9, 2, 80, 40000), 10), "altro indirizzo");
        assert!(fw.inbound(&pkt6(6, 9, 2, 5555, 443), 0), "servizio acceso");
        assert!(!fw.inbound(&pkt6(6, 9, 2, 5555, 22), 0), "servizio spento");
        assert!(!fw.inbound(&pkt6(17, 9, 2, 1, 5353), 0), "UDP non richiesto");
        assert!(fw.inbound(&pkt6(58, 9, 2, 134 << 8, 0), 0), "annuncio del router");
        assert!(fw.inbound(&pkt6(58, 9, 2, 135 << 8, 0), 0), "sollecitazione del vicino");
        assert!(!fw.inbound(&pkt6(58, 9, 2, 128 << 8, 0), 0), "richiesta di eco");
        assert!(fw.inbound(&pkt6(17, 9, 0xff, 1, 5353), 0), "multicast");
        assert!(!fw.inbound(&pkt6(0, 9, 2, 0, 0), 0), "intestazione di estensione");
        // Un IPv4 con la stessa coda dell'indirizzo non è lo stesso capo.
        assert!(!fw.inbound(&pkt(6, [0, 0, 0, 7], ME, 80, 40000), 10));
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
