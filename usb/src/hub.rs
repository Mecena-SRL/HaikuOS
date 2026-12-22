//! Atomo hub (USB 2): descrittore e stato delle porte. Solo logica: l'enumerazione a valle
//! (reset di porta, TT) è nel crate `haiku-usbhost`.

pub const PORT_ENABLE: u16 = 1;
pub const PORT_RESET: u16 = 4;
pub const PORT_POWER: u16 = 8;
pub const C_PORT_CONNECTION: u16 = 16;
pub const C_PORT_ENABLE: u16 = 17;
pub const C_PORT_RESET: u16 = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HubDesc {
    pub ports: u8,
    pub characteristics: u16,
    /// Attesa dopo l'accensione di una porta, in ms.
    pub power_on_ms: u16,
    /// Bitmap delle porte con dispositivo non rimovibile (bit 1 = porta 1), fino a 15 porte.
    pub fixed: u16,
}

pub fn parse_hub(b: &[u8]) -> Option<HubDesc> {
    if b.len() < 8 || b[1] != crate::desc::HUB || (b[0] as usize) < 7 + (b[2] as usize / 8) {
        return None;
    }
    let ports = b[2];
    let fixed = if b.len() > 8 { u16::from_le_bytes([b[7], b[8]]) } else { b[7] as u16 };
    Some(HubDesc { ports, characteristics: u16::from_le_bytes([b[3], b[4]]), power_on_ms: b[5] as u16 * 2, fixed })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortStatus {
    pub status: u16,
    pub change: u16,
}

impl PortStatus {
    pub fn parse(b: &[u8]) -> Option<PortStatus> {
        (b.len() >= 4).then(|| PortStatus { status: u16::from_le_bytes([b[0], b[1]]), change: u16::from_le_bytes([b[2], b[3]]) })
    }
    pub fn connected(&self) -> bool {
        self.status & 1 != 0
    }
    pub fn enabled(&self) -> bool {
        self.status & 2 != 0
    }
    pub fn resetting(&self) -> bool {
        self.status & 0x10 != 0
    }
    pub fn powered(&self) -> bool {
        self.status & 0x100 != 0
    }
    /// 0 full, 1 low, 2 high speed.
    pub fn speed(&self) -> u8 {
        if self.status & 0x200 != 0 {
            1
        } else if self.status & 0x400 != 0 {
            2
        } else {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descrittore_e_stato_porta() {
        // Hub a 4 porte, nessuna fissa, 50 ms di accensione (25 x 2).
        let d = parse_hub(&[9, 0x29, 4, 0x09, 0, 25, 0, 0, 0xFF]).unwrap();
        assert_eq!((d.ports, d.power_on_ms, d.characteristics), (4, 50, 9));
        assert!(parse_hub(&[9, 0x29]).is_none());
        let s = PortStatus::parse(&[0x03, 0x05, 0x01, 0x00]).unwrap();
        assert!(s.connected() && s.enabled() && s.powered());
        assert_eq!(s.speed(), 2);
        assert_eq!(s.change, 1);
    }
}
