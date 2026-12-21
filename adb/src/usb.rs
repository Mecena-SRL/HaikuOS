//! Interfaccia USB di ADB: classe 0xFF, sottoclasse 0x42, protocollo 1, due endpoint bulk.
//! Sola lettura dei descrittori: nessun comando vendor.

use haiku_usb::desc;

pub const CLASS: u8 = 0xFF;
pub const SUBCLASS: u8 = 0x42;
pub const PROTOCOL: u8 = 0x01;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AdbInterface {
    pub number: u8,
    pub alt: u8,
    pub bulk_in: u8,
    pub bulk_out: u8,
    pub max_packet_in: u16,
    pub max_packet_out: u16,
}

/// Cerca la prima interfaccia ADB nel descrittore di configurazione, in ogni impostazione
/// alternativa. None anche se il descrittore è rotto.
pub fn find(cfg: &[u8]) -> Option<AdbInterface> {
    let mut cur: Option<AdbInterface> = None;
    let mut found: Option<AdbInterface> = None;
    let complete = |c: &AdbInterface| c.bulk_in != 0 && c.bulk_out != 0;
    for d in desc::iter(cfg) {
        let desc::Desc { kind, bytes: d } = d.ok()?;
        match kind {
            desc::INTERFACE if d.len() >= 9 => {
                found = found.or(cur.take().filter(complete));
                cur = (d[5] == CLASS && d[6] == SUBCLASS && d[7] == PROTOCOL)
                    .then(|| AdbInterface { number: d[2], alt: d[3], ..Default::default() });
            }
            desc::ENDPOINT if d.len() >= 7 && d[3] & 3 == 2 => {
                if let Some(c) = cur.as_mut() {
                    let mp = u16::from_le_bytes([d[4], d[5]]) & 0x7FF;
                    if d[2] & 0x80 != 0 {
                        c.bulk_in = d[2];
                        c.max_packet_in = mp;
                    } else {
                        c.bulk_out = d[2];
                        c.max_packet_out = mp;
                    }
                }
            }
            _ => {}
        }
    }
    found.or(cur.filter(complete))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telefono_con_mtp_e_adb() {
        // Interfaccia 0: MTP (classe 6). Interfaccia 1: ADB. Interfaccia 2: altro vendor.
        let mut c = vec![9, 2, 0, 0, 3, 1, 0, 0x80, 250];
        c.extend([9, 4, 0, 0, 2, 6, 1, 1, 0, 7, 5, 0x81, 2, 0, 2, 0, 7, 5, 0x01, 2, 0, 2, 0]);
        c.extend([9, 4, 1, 0, 2, 0xFF, 0x42, 1, 0, 7, 5, 0x83, 2, 0, 2, 0, 7, 5, 0x03, 2, 0, 2, 0]);
        c.extend([9, 4, 2, 0, 0, 0xFF, 0x42, 3, 0]);
        let a = find(&c).unwrap();
        assert_eq!((a.number, a.bulk_in, a.bulk_out, a.max_packet_in), (1, 0x83, 0x03, 512));
        assert_eq!(find(&c[..9 + 23]), None);
        // Descrittore troncato dopo l'interfaccia ADB: rifiutato per intero.
        assert_eq!(find(&c[..c.len() - 1]), None);
    }
}
