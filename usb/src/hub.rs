//! Atomo hub: descrittore e stato delle porte (USB 2 e SuperSpeed), accensione e reset di una porta,
//! e il percorso di un dispositivo a valle come lo vuole il controller xHCI (`Path`). Parla solo con
//! `Pipes`: gli eventi e gli indirizzi li fa la piattaforma (`x86/kernel/src/usbhid.rs`).

use core::fmt;

use crate::pipe::{Pipes, XferError};
use crate::setup;

pub const PORT_ENABLE: u16 = 1;
pub const PORT_RESET: u16 = 4;
pub const PORT_POWER: u16 = 8;
pub const C_PORT_CONNECTION: u16 = 16;
pub const C_PORT_ENABLE: u16 = 17;
pub const C_PORT_RESET: u16 = 20;
/// Solo SuperSpeed: reset «caldo», per un collegamento che il reset normale non rimette in piedi.
pub const BH_PORT_RESET: u16 = 28;

/// Hub in fila, al massimo.
pub const MAX_DEPTH: u8 = 5;

/// Velocità come le numera xHCI.
pub const FULL: u8 = 1;
pub const LOW: u8 = 2;
pub const HIGH: u8 = 3;
pub const SUPER: u8 = 4;

/// Dove sta un dispositivo: porta del controller e porte degli hub attraversati.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Path {
    pub root: u8,
    /// Route string: 4 bit per hub, il primo in basso.
    pub route: u32,
    /// Hub attraversati (0 = attaccato al controller). Per un hub è anche la sua «Hub Depth».
    pub depth: u8,
    pub speed: u8,
    /// Slot e porta dell'hub high speed che traduce per un dispositivo full o low speed.
    pub tt: Option<(u8, u8)>,
}

impl Path {
    pub fn root(root: u8, speed: u8) -> Path {
        Path { root, route: 0, depth: 0, speed, tt: None }
    }

    /// Dispositivo sulla porta `port` di questo hub, che ha lo slot `slot`. `None`: troppi hub in fila.
    pub fn child(&self, slot: u8, port: u8, speed: u8) -> Option<Path> {
        if self.depth >= MAX_DEPTH || port == 0 {
            return None;
        }
        let route = self.route | (port.min(15) as u32) << (4 * self.depth);
        let tt = match speed {
            FULL | LOW if self.speed == HIGH => Some((slot, port)),
            FULL | LOW => self.tt,
            _ => None,
        };
        Some(Path { root: self.root, route, depth: self.depth + 1, speed, tt })
    }

    /// Prime tre parole del contesto di slot xHCI, con il solo EP0.
    pub fn slot(&self) -> [u32; 3] {
        let tt = self.tt.map_or(0, |(s, p)| s as u32 | (p as u32) << 8);
        [self.route | (self.speed as u32) << 20 | 1 << 27, (self.root as u32) << 16, tt]
    }
}

/// `3.2.1`: porta 3 del controller, porta 2 del primo hub, porta 1 del secondo.
impl fmt::Display for Path {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}", self.root)?;
        (0..self.depth).try_for_each(|k| write!(f, ".{}", self.route >> (4 * k) & 0xF))
    }
}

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
    if b.len() < 8 || !matches!(b[1], crate::desc::HUB | crate::desc::SS_HUB) || (b[0] as usize) < 7 + (b[2] as usize / 8) {
        return None;
    }
    let ports = b[2];
    let fixed = if b[1] == crate::desc::SS_HUB {
        if b.len() < 12 {
            return None;
        }
        u16::from_le_bytes([b[10], b[11]])
    } else if b.len() > 8 { u16::from_le_bytes([b[7], b[8]]) } else { b[7] as u16 };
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

/// Un hub acceso.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hub {
    pub ports: u8,
    /// Attesa dopo l'accensione delle porte, in ms.
    pub wait_ms: u16,
    /// Tempo di reazione del traduttore (TT Think Time), come lo vuole il contesto di slot.
    pub think: u8,
    ss: bool,
}

impl Hub {
    /// Hub già configurato: legge il descrittore e accende le porte.
    pub fn open(p: &mut impl Pipes, path: &Path) -> Result<Hub, XferError> {
        let ss = path.speed >= SUPER;
        if ss {
            p.control(setup::hub_set_depth(path.depth), &mut [])?;
        }
        let mut b = [0u8; 15];
        let len = if ss { 12 } else { b.len() };
        let n = p.control(setup::hub_get_descriptor(ss, len as u16), &mut b[..len])?.min(len);
        let d = parse_hub(&b[..n]).filter(|d| d.ports > 0).ok_or(XferError::Io)?;
        let think = if path.speed == HIGH { (d.characteristics >> 5 & 3) as u8 } else { 0 };
        let hub = Hub { ports: d.ports.min(15), wait_ms: d.power_on_ms, think, ss };
        for port in 1..=hub.ports {
            // Chi tiene le porte sempre accese può rifiutare.
            let _ = p.control(setup::hub_set_port_feature(port, PORT_POWER), &mut []);
        }
        Ok(hub)
    }

    pub fn status(&self, p: &mut impl Pipes, port: u8) -> Option<PortStatus> {
        let mut b = [0u8; 4];
        let n = p.control(setup::hub_get_port_status(port), &mut b).ok()?;
        PortStatus::parse(&b[..n.min(4)])
    }

    /// La porta `port`: c'è qualcosa, e se da allora è stato staccato o collegato. Lo dice una volta:
    /// azzera ciò che è cambiato, altrimenti l'hub continua a segnalarlo.
    pub fn port(&self, p: &mut impl Pipes, port: u8) -> (bool, bool) {
        let Some(s) = self.status(p, port) else { return (false, false) };
        self.clear(p, port, s.change);
        // Dopo un sovraccarico la porta resta spenta: si riaccende.
        let powered = s.status & if self.ss { 0x200 } else { 0x100 } != 0;
        if s.change & 8 != 0 && !powered {
            let _ = p.control(setup::hub_set_port_feature(port, PORT_POWER), &mut []);
        }
        (s.connected(), s.change & 1 != 0)
    }

    fn clear(&self, p: &mut impl Pipes, port: u8, change: u16) {
        let five = if self.ss { 29 } else { 23 };
        for (bit, feature) in [C_PORT_CONNECTION, 17, 18, 19, C_PORT_RESET, five, 25, 26].into_iter().enumerate() {
            if change >> bit & 1 != 0 {
                let _ = p.control(setup::hub_clear_port_feature(port, feature), &mut []);
            }
        }
    }

    /// Reset della porta `port`: velocità (xHCI) di ciò che c'è. `pause` aspetta tanti ms.
    pub fn reset(&self, p: &mut impl Pipes, port: u8, pause: &mut impl FnMut(u32)) -> Option<u8> {
        let kinds: &[u16] = if self.ss { &[PORT_RESET, BH_PORT_RESET] } else { &[PORT_RESET] };
        for &kind in kinds {
            p.control(setup::hub_set_port_feature(port, kind), &mut []).ok()?;
            for _ in 0..80 {
                pause(10);
                let s = self.status(p, port)?;
                if s.resetting() || s.change & 0x30 == 0 {
                    continue;
                }
                // Il segno di «staccato o collegato» resta: è di `port`.
                self.clear(p, port, s.change & !1);
                if s.connected() && s.enabled() {
                    return Some(match (self.ss, s.speed()) {
                        // Anche a 10 Gbit/s: il controller la velocità vera la sa da sé.
                        (true, _) => SUPER,
                        (_, 1) => LOW,
                        (_, 2) => HIGH,
                        _ => FULL,
                    });
                }
                break;
            }
        }
        None
    }

    /// Azzera i segni dell'hub intero (alimentazione, sovraccarico).
    pub fn quiet(&self, p: &mut impl Pipes) {
        for feature in [0, 1] {
            let _ = p.control(setup::hub_clear_feature(feature), &mut []);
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
