//! Interfaccia USB Still Image (classe 6, sottoclasse 1, protocollo 1): bulk IN e OUT per i
//! container, interrupt IN per gli eventi. Alcuni telefoni Android espongono MTP come vendor
//! (0xFF) e lo dicono solo nel nome dell'interfaccia: qui non si riconoscono (**da verificare**).

use haiku_usb::desc;
use haiku_usb::setup::{self, Setup};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StillImage {
    pub number: u8,
    pub alt: u8,
    pub bulk_in: u8,
    pub bulk_out: u8,
    /// Endpoint degli eventi, 0 se assente.
    pub interrupt_in: u8,
}

/// Prima interfaccia PTP con i due bulk. None anche se il descrittore è rotto.
pub fn find(cfg: &[u8]) -> Option<StillImage> {
    let mut cur: Option<StillImage> = None;
    let mut found: Option<StillImage> = None;
    let complete = |c: &StillImage| c.bulk_in != 0 && c.bulk_out != 0;
    for d in desc::iter(cfg) {
        let desc::Desc { kind, bytes: d } = d.ok()?;
        match kind {
            desc::INTERFACE if d.len() >= 9 => {
                found = found.or(cur.take().filter(complete));
                cur = (d[5] == crate::CLASS_STILL_IMAGE && d[6] == crate::SUBCLASS_STILL_IMAGE && d[7] == crate::PROTO_PIMA15740)
                    .then(|| StillImage { number: d[2], alt: d[3], ..Default::default() });
            }
            desc::ENDPOINT if d.len() >= 7 => {
                if let Some(c) = cur.as_mut() {
                    match (d[3] & 3, d[2] & 0x80 != 0) {
                        (2, true) => c.bulk_in = d[2],
                        (2, false) => c.bulk_out = d[2],
                        (3, true) => c.interrupt_in = d[2],
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    found.or(cur.filter(complete))
}

/// Stato del dispositivo (Still Image Class 1.0, §5.2.4). Richiesta di classe, sola lettura.
pub fn get_device_status(iface: u8, len: u16) -> Setup {
    Setup::new(setup::IN | setup::CLASS | setup::INTERFACE, setup::PTP_GET_DEVICE_STATUS, 0, iface as u16, len)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fotocamera() {
        let mut c = vec![9, 2, 39, 0, 1, 1, 0, 0xC0, 1];
        c.extend([9, 4, 0, 0, 3, 6, 1, 1, 0]);
        c.extend([7, 5, 0x81, 2, 0, 2, 0, 7, 5, 0x02, 2, 0, 2, 0, 7, 5, 0x83, 3, 8, 0, 10]);
        assert_eq!(find(&c), Some(StillImage { number: 0, alt: 0, bulk_in: 0x81, bulk_out: 0x02, interrupt_in: 0x83 }));
        assert_eq!(find(&c[..c.len() - 1]), None);
        assert_eq!(find(&c[..25]), None); // solo bulk IN
        let s = get_device_status(0, 32);
        assert_eq!(s.to_bytes(), [0xA1, 0x67, 0, 0, 0, 0, 32, 0]);
        assert!(s.discovery_safe(crate::CLASS_STILL_IMAGE));
    }
}
