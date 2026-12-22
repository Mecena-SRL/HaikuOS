//! Pacchetti SETUP (8 byte) delle richieste di controllo, e la regola della scoperta:
//! durante la scoperta passano solo richieste standard o di classe nota, in lettura (`discovery_safe`).

use crate::desc;

/// Pacchetto SETUP. `to_bytes` dà gli 8 byte little-endian da mettere sul filo (o in un TRB).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setup {
    pub request_type: u8,
    pub request: u8,
    pub value: u16,
    pub index: u16,
    pub length: u16,
}

// bmRequestType: direzione, tipo, destinatario.
pub const IN: u8 = 0x80;
pub const STANDARD: u8 = 0x00;
pub const CLASS: u8 = 0x20;
pub const VENDOR: u8 = 0x40;
pub const DEVICE: u8 = 0x00;
pub const INTERFACE: u8 = 0x01;
pub const ENDPOINT: u8 = 0x02;
pub const OTHER: u8 = 0x03;

// Richieste standard.
pub const GET_STATUS: u8 = 0;
pub const CLEAR_FEATURE: u8 = 1;
pub const SET_FEATURE: u8 = 3;
const SET_HUB_DEPTH: u8 = 12;
pub const SET_ADDRESS: u8 = 5;
pub const GET_DESCRIPTOR: u8 = 6;
pub const GET_CONFIGURATION: u8 = 8;
pub const SET_CONFIGURATION: u8 = 9;
pub const GET_INTERFACE: u8 = 10;
pub const SET_INTERFACE: u8 = 11;

// HID.
pub const HID_GET_REPORT: u8 = 0x01;
pub const HID_GET_IDLE: u8 = 0x02;
pub const HID_GET_PROTOCOL: u8 = 0x03;
pub const HID_SET_IDLE: u8 = 0x0A;
pub const HID_SET_PROTOCOL: u8 = 0x0B;
/// Tipo di report in `wValue` alto: 1 input, 2 output, 3 feature.
pub const HID_FEATURE: u8 = 3;

// Mass storage Bulk-Only.
pub const MSC_RESET: u8 = 0xFF;
pub const MSC_GET_MAX_LUN: u8 = 0xFE;

// Stampanti (USB Printer Class 1.1, §4.2).
pub const PRN_GET_DEVICE_ID: u8 = 0x00;
pub const PRN_GET_PORT_STATUS: u8 = 0x01;

// Audio: UAC2 usa CUR e RANGE in entrambe le direzioni, UAC1 ha GET_* distinti.
pub const UAC2_CUR: u8 = 0x01;
pub const UAC2_RANGE: u8 = 0x02;
pub const UAC1_GET_CUR: u8 = 0x81;
pub const UAC1_GET_RES: u8 = 0x84;

// Video (UVC 1.5, §A.8): GET_CUR, MIN, MAX, RES, LEN, INFO, DEF.
pub const UVC_GET_CUR: u8 = 0x81;
pub const UVC_GET_DEF: u8 = 0x87;

// Immagini (Still Image Class 1.0, §5.2).
pub const PTP_GET_DEVICE_STATUS: u8 = 0x67;

// CDC.
pub const CDC_SET_LINE_CODING: u8 = 0x20;
pub const CDC_GET_LINE_CODING: u8 = 0x21;
pub const CDC_SET_CONTROL_LINE_STATE: u8 = 0x22;

/// Feature standard ENDPOINT_HALT (CLEAR_FEATURE dopo uno stallo).
pub const ENDPOINT_HALT: u16 = 0;

impl Setup {
    pub const fn new(request_type: u8, request: u8, value: u16, index: u16, length: u16) -> Setup {
        Setup { request_type, request, value, index, length }
    }

    pub fn to_bytes(&self) -> [u8; 8] {
        let [v0, v1] = self.value.to_le_bytes();
        let [i0, i1] = self.index.to_le_bytes();
        let [l0, l1] = self.length.to_le_bytes();
        [self.request_type, self.request, v0, v1, i0, i1, l0, l1]
    }

    pub fn from_bytes(b: [u8; 8]) -> Setup {
        Setup {
            request_type: b[0],
            request: b[1],
            value: u16::from_le_bytes([b[2], b[3]]),
            index: u16::from_le_bytes([b[4], b[5]]),
            length: u16::from_le_bytes([b[6], b[7]]),
        }
    }

    /// Dati dal dispositivo all'host.
    pub fn is_in(&self) -> bool {
        self.request_type & IN != 0
    }

    fn kind(&self) -> u8 {
        self.request_type & 0x60
    }

    /// Regola di sicurezza della scoperta (docs/atomic-protocols.md, §5): solo letture standard,
    /// o letture di classe che la specifica della classe definisce. Mai richieste vendor, mai SET_*,
    /// mai richieste che cambiano stato: possono avviare l'aggiornamento del firmware o muovere
    /// parti meccaniche. `class` è la classe dell'interfaccia destinataria (0 se il device).
    pub fn discovery_safe(&self, class: u8) -> bool {
        if !self.is_in() {
            return false;
        }
        match self.kind() {
            STANDARD => matches!(self.request, GET_STATUS | GET_DESCRIPTOR | GET_CONFIGURATION | GET_INTERFACE),
            CLASS => match class {
                0x03 => matches!(self.request, HID_GET_REPORT | HID_GET_IDLE | HID_GET_PROTOCOL),
                0x08 => self.request == MSC_GET_MAX_LUN,
                0x02 => self.request == CDC_GET_LINE_CODING,
                0x07 => matches!(self.request, PRN_GET_DEVICE_ID | PRN_GET_PORT_STATUS),
                0x01 => matches!(self.request, UAC2_CUR | UAC2_RANGE | UAC1_GET_CUR..=UAC1_GET_RES),
                0x0E => matches!(self.request, UVC_GET_CUR..=UVC_GET_DEF),
                0x06 => self.request == PTP_GET_DEVICE_STATUS,
                0x09 => matches!(self.request, GET_STATUS | GET_DESCRIPTOR),
                _ => false,
            },
            _ => false,
        }
    }
}

pub fn get_descriptor(kind: u8, index: u8, lang: u16, len: u16) -> Setup {
    Setup::new(IN | STANDARD | DEVICE, GET_DESCRIPTOR, (kind as u16) << 8 | index as u16, lang, len)
}

/// Descrittore di classe chiesto all'interfaccia (es. report descriptor HID).
pub fn get_iface_descriptor(kind: u8, iface: u8, len: u16) -> Setup {
    Setup::new(IN | STANDARD | INTERFACE, GET_DESCRIPTOR, (kind as u16) << 8, iface as u16, len)
}

pub fn get_status_device() -> Setup {
    Setup::new(IN | STANDARD | DEVICE, GET_STATUS, 0, 0, 2)
}

pub fn get_configuration() -> Setup {
    Setup::new(IN | STANDARD | DEVICE, GET_CONFIGURATION, 0, 0, 1)
}

pub fn set_configuration(value: u8) -> Setup {
    Setup::new(STANDARD | DEVICE, SET_CONFIGURATION, value as u16, 0, 0)
}

pub fn set_interface(iface: u8, alt: u8) -> Setup {
    Setup::new(STANDARD | INTERFACE, SET_INTERFACE, alt as u16, iface as u16, 0)
}

pub fn clear_halt(ep: u8) -> Setup {
    Setup::new(STANDARD | ENDPOINT, CLEAR_FEATURE, ENDPOINT_HALT, ep as u16, 0)
}

pub fn hid_set_idle(iface: u8) -> Setup {
    Setup::new(CLASS | INTERFACE, HID_SET_IDLE, 0, iface as u16, 0)
}

/// 0 = boot, 1 = report.
pub fn hid_set_protocol(iface: u8, proto: u8) -> Setup {
    Setup::new(CLASS | INTERFACE, HID_SET_PROTOCOL, proto as u16, iface as u16, 0)
}

pub fn hid_get_feature(iface: u8, report_id: u8, len: u16) -> Setup {
    Setup::new(IN | CLASS | INTERFACE, HID_GET_REPORT, (HID_FEATURE as u16) << 8 | report_id as u16, iface as u16, len)
}

pub fn msc_get_max_lun(iface: u8) -> Setup {
    Setup::new(IN | CLASS | INTERFACE, MSC_GET_MAX_LUN, 0, iface as u16, 1)
}

pub fn msc_reset(iface: u8) -> Setup {
    Setup::new(CLASS | INTERFACE, MSC_RESET, 0, iface as u16, 0)
}

pub fn cdc_set_line_coding(iface: u8) -> Setup {
    Setup::new(CLASS | INTERFACE, CDC_SET_LINE_CODING, 0, iface as u16, 7)
}

pub fn cdc_get_line_coding(iface: u8) -> Setup {
    Setup::new(IN | CLASS | INTERFACE, CDC_GET_LINE_CODING, 0, iface as u16, 7)
}

/// DTR (bit 0) e RTS (bit 1).
pub fn cdc_set_control_lines(iface: u8, dtr: bool, rts: bool) -> Setup {
    Setup::new(CLASS | INTERFACE, CDC_SET_CONTROL_LINE_STATE, dtr as u16 | (rts as u16) << 1, iface as u16, 0)
}

/// Descrittore dell'hub (USB 2: 0x29; SuperSpeed: 0x2A).
pub fn hub_get_descriptor(superspeed: bool, len: u16) -> Setup {
    let kind = if superspeed { desc::SS_HUB } else { desc::HUB };
    Setup::new(IN | CLASS | DEVICE, GET_DESCRIPTOR, (kind as u16) << 8, 0, len)
}

/// SuperSpeed: quanti hub ci sono prima di questo.
pub fn hub_set_depth(depth: u8) -> Setup {
    Setup::new(CLASS | DEVICE, SET_HUB_DEPTH, depth as u16, 0, 0)
}

pub fn hub_clear_feature(feature: u16) -> Setup {
    Setup::new(CLASS | DEVICE, CLEAR_FEATURE, feature, 0, 0)
}

pub fn hub_get_port_status(port: u8) -> Setup {
    Setup::new(IN | CLASS | OTHER, GET_STATUS, 0, port as u16, 4)
}

pub fn hub_set_port_feature(port: u8, feature: u16) -> Setup {
    Setup::new(CLASS | OTHER, SET_FEATURE, feature, port as u16, 0)
}

pub fn hub_clear_port_feature(port: u8, feature: u16) -> Setup {
    Setup::new(CLASS | OTHER, CLEAR_FEATURE, feature, port as u16, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_little_endian() {
        let s = get_descriptor(desc::CONFIGURATION, 0, 0, 0x0109);
        assert_eq!(s.to_bytes(), [0x80, 6, 0, 2, 0, 0, 0x09, 0x01]);
        assert_eq!(Setup::from_bytes(s.to_bytes()), s);
        assert_eq!(hid_get_feature(2, 5, 64).to_bytes(), [0xA1, 1, 5, 3, 2, 0, 64, 0]);
        assert_eq!(cdc_set_control_lines(1, true, true).to_bytes(), [0x21, 0x22, 3, 0, 1, 0, 0, 0]);
    }

    #[test]
    fn regola_della_scoperta() {
        // Letture standard: sì.
        assert!(get_descriptor(desc::DEVICE, 0, 0, 18).discovery_safe(0));
        assert!(get_status_device().discovery_safe(0));
        assert!(get_configuration().discovery_safe(0));
        assert!(get_iface_descriptor(desc::HID_REPORT, 0, 64).discovery_safe(3));
        // Letture di classe previste dalla classe giusta: sì. Sulla classe sbagliata: no.
        assert!(hid_get_feature(0, 1, 8).discovery_safe(3));
        assert!(msc_get_max_lun(0).discovery_safe(8));
        assert!(!msc_get_max_lun(0).discovery_safe(3));
        assert!(cdc_get_line_coding(0).discovery_safe(2));
        // Qualunque SET, reset o richiesta vendor: no.
        assert!(!set_configuration(1).discovery_safe(0));
        assert!(!hid_set_protocol(0, 0).discovery_safe(3));
        assert!(!msc_reset(0).discovery_safe(8));
        assert!(!cdc_set_line_coding(0).discovery_safe(2));
        assert!(!clear_halt(0x81).discovery_safe(0));
        assert!(!Setup::new(IN | VENDOR | DEVICE, 0x01, 0, 0, 4).discovery_safe(0xFF));
        // Stampa, audio, video, immagini: le letture sì, i gemelli in scrittura no.
        for (class, read) in [(7, PRN_GET_DEVICE_ID), (1, UAC2_RANGE), (1, UAC1_GET_CUR), (0x0E, UVC_GET_DEF), (6, PTP_GET_DEVICE_STATUS)] {
            assert!(Setup::new(IN | CLASS | INTERFACE, read, 0, 0, 4).discovery_safe(class));
            assert!(!Setup::new(CLASS | INTERFACE, read, 0, 0, 4).discovery_safe(class));
        }
        // Stampante SOFT_RESET (2), PTP DEVICE_RESET (0x66), UAC2 CUR in scrittura.
        assert!(!Setup::new(CLASS | INTERFACE, 2, 0, 0, 0).discovery_safe(7));
        assert!(!Setup::new(IN | CLASS | INTERFACE, 2, 0, 0, 0).discovery_safe(7));
        assert!(!Setup::new(CLASS | INTERFACE, 0x66, 0, 0, 0).discovery_safe(6));
        assert!(!Setup::new(CLASS | INTERFACE, UAC2_CUR, 0x0100, 0, 4).discovery_safe(1));
        // Classe sconosciuta: nessuna richiesta di classe, anche in lettura.
        assert!(!Setup::new(IN | CLASS | INTERFACE, 0x01, 0, 0, 4).discovery_safe(0xFF));
    }
}
