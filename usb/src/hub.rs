//! Atomo hub (USB 2): descrittore, accensione e reset delle porte, posizione dei dispositivi a
//! valle (route string e traduttore di transazioni). Slot e contesti xHCI li fa la piattaforma.
//! Gli hub SuperSpeed hanno un altro descrittore e un altro stato di porta: qui non ci sono.

use crate::pipe::{read_at_least, Pipes, XferError};
use crate::setup;

pub const PORT_RESET: u16 = 4;
pub const PORT_POWER: u16 = 8;
pub const C_PORT_CONNECTION: u16 = 16;
pub const C_PORT_RESET: u16 = 20;

/// Livelli di hub tra il controller e un dispositivo, al massimo (USB 2, 4.1.1).
pub const MAX_TIERS: u8 = 5;
/// Porte servite per hub: la route string ha 4 bit per livello.
pub const MAX_PORTS: u8 = 15;

/// Velocità con i codici xHCI (1 full, 2 low, 3 high).
pub const FULL: u8 = 1;
pub const LOW: u8 = 2;
pub const HIGH: u8 = 3;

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
    /// `LOW`, `HIGH` o `FULL`.
    pub fn speed(&self) -> u8 {
        if self.status & 0x200 != 0 {
            LOW
        } else if self.status & 0x400 != 0 {
            HIGH
        } else {
            FULL
        }
    }
}

/// Route string di un dispositivo sulla porta `port` di un hub che ha `route` ed è al livello
/// `tier` (0 = hub sulla porta del controller). `None` = troppo in fondo, o porta fuori misura.
pub fn child_route(route: u32, tier: u8, port: u8) -> Option<u32> {
    (tier < MAX_TIERS && (1..=MAX_PORTS).contains(&port)).then(|| route | (port as u32) << (4 * tier as u32))
}

/// Livello di un dispositivo dalla sua route string (0 = sulla porta del controller).
pub fn tier(route: u32) -> u8 {
    (0..MAX_TIERS).take_while(|t| route >> (4 * *t as u32) & 0xF != 0).count() as u8
}

/// Traduttore di transazioni di un dispositivo a valle: (slot dell'hub, porta). Serve ai
/// dispositivi full e low speed sotto un hub high speed; più in basso si eredita dal padre.
pub fn child_tt(hub_slot: u8, hub_speed: u8, hub_tt: Option<(u8, u8)>, port: u8, speed: u8) -> Option<(u8, u8)> {
    match (speed, hub_speed) {
        (HIGH, _) => None,
        (_, HIGH) => Some((hub_slot, port)),
        _ => hub_tt,
    }
}

/// Accende le porte di un hub già configurato e aspetta che i dispositivi siano stabili.
/// `wait` aspetta i millisecondi dati.
pub fn open(p: &mut impl Pipes, wait: &mut dyn FnMut(u32)) -> Result<HubDesc, XferError> {
    let mut b = [0u8; 71];
    let n = read_at_least(p, setup::hub_get_descriptor(false, 71), &mut b, 8)?;
    let d = parse_hub(&b[..n]).ok_or(XferError::Io)?;
    for port in 1..=d.ports.min(MAX_PORTS) {
        p.control(setup::hub_set_port_feature(port, PORT_POWER), &mut [])?;
    }
    // Attesa dichiarata dall'hub, poi 100 ms di assestamento del contatto (USB 2, 7.1.7.3).
    wait(d.power_on_ms as u32 + 100);
    Ok(d)
}

pub fn port_status(p: &mut impl Pipes, port: u8) -> Result<PortStatus, XferError> {
    let mut b = [0u8; 4];
    read_at_least(p, setup::hub_get_port_status(port), &mut b, 4)?;
    PortStatus::parse(&b).ok_or(XferError::Io)
}

/// Reset della porta. `Some(velocità)` = c'è un dispositivo pronto, che risponde all'indirizzo 0;
/// `None` = porta vuota. Va chiamata una porta alla volta, e si dà subito l'indirizzo.
pub fn reset_port(p: &mut impl Pipes, port: u8, wait: &mut dyn FnMut(u32)) -> Result<Option<u8>, XferError> {
    if !port_status(p, port)?.connected() {
        return Ok(None);
    }
    p.control(setup::hub_clear_port_feature(port, C_PORT_CONNECTION), &mut [])?;
    p.control(setup::hub_set_port_feature(port, PORT_RESET), &mut [])?;
    for _ in 0..50 {
        wait(10);
        let s = port_status(p, port)?;
        if s.resetting() || s.change & 0x10 == 0 {
            continue;
        }
        p.control(setup::hub_clear_port_feature(port, C_PORT_RESET), &mut [])?;
        wait(10); // ripresa dopo il reset (USB 2, 7.1.7.5)
        return if s.connected() && s.enabled() { Ok(Some(s.speed())) } else { Err(XferError::Io) };
    }
    Err(XferError::Timeout)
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
        assert_eq!(s.speed(), HIGH);
        assert_eq!(s.change, 1);
    }

    #[test]
    fn posizione_a_valle() {
        // Porta 2 di un hub sul controller, poi porta 3 di un hub sotto: 0x32.
        let r = child_route(0, 0, 2).unwrap();
        assert_eq!((r, tier(r)), (2, 1));
        let r = child_route(r, 1, 3).unwrap();
        assert_eq!((r, tier(r)), (0x32, 2));
        assert_eq!(tier(0x54321), 5);
        assert_eq!(child_route(0x54321, 5, 1), None);
        assert_eq!(child_route(0, 0, 16), None);
        assert_eq!(child_route(0, 0, 0), None);
        // Sotto un hub high speed serve il suo TT; sotto un hub full speed si eredita.
        assert_eq!(child_tt(4, HIGH, None, 2, FULL), Some((4, 2)));
        assert_eq!(child_tt(4, HIGH, None, 2, HIGH), None);
        assert_eq!(child_tt(5, FULL, Some((4, 2)), 1, LOW), Some((4, 2)));
        assert_eq!(child_tt(5, FULL, None, 1, FULL), None);
    }

    /// Hub finto a 4 porte: la 2 ha un dispositivo low speed, la 3 uno che non si abilita,
    /// la 4 uno che non finisce mai il reset.
    #[derive(Default)]
    struct FakeHub {
        power: u8,
        reset: u8,
        done: u8,
        cleared: Vec<(u16, u16)>,
    }

    impl Pipes for FakeHub {
        fn control(&mut self, s: setup::Setup, data: &mut [u8]) -> Result<usize, XferError> {
            let bit = 1u8 << (s.index & 7);
            match (s.request_type, s.request, s.value) {
                (0xA0, setup::GET_DESCRIPTOR, _) => {
                    data[..9].copy_from_slice(&[9, 0x29, 4, 0, 0, 10, 0, 0, 0xFF]);
                    Ok(9)
                }
                (0x23, setup::SET_FEATURE, PORT_POWER) => {
                    self.power |= bit;
                    Ok(0)
                }
                (0x23, setup::SET_FEATURE, PORT_RESET) => {
                    self.reset |= bit;
                    self.done |= if s.index == 4 { 0 } else { bit };
                    Ok(0)
                }
                (0x23, setup::CLEAR_FEATURE, f) => {
                    self.cleared.push((s.index, f));
                    Ok(0)
                }
                (0xA3, setup::GET_STATUS, _) => {
                    let mut st = if self.power & bit != 0 { 0x100u16 } else { 0 };
                    let mut ch = 0u16;
                    if s.index >= 2 && self.power & bit != 0 {
                        st |= 0x201;
                        ch |= 1;
                    }
                    if self.done & bit != 0 {
                        st |= if s.index == 2 { 2 } else { 0 };
                        ch |= 0x10;
                    } else if self.reset & bit != 0 {
                        st |= 0x10;
                    }
                    data[..2].copy_from_slice(&st.to_le_bytes());
                    data[2..4].copy_from_slice(&ch.to_le_bytes());
                    Ok(4)
                }
                _ => Err(XferError::Stall),
            }
        }
        fn bulk_in(&mut self, _: u8, _: &mut [u8]) -> Result<usize, XferError> {
            Err(XferError::Io)
        }
        fn bulk_out(&mut self, _: u8, _: &[u8]) -> Result<usize, XferError> {
            Err(XferError::Io)
        }
        fn reset_endpoint(&mut self, _: u8) -> Result<(), XferError> {
            Err(XferError::Io)
        }
    }

    #[test]
    fn accensione_e_reset_delle_porte() {
        let mut h = FakeHub::default();
        let mut ms = 0;
        let mut wait = |t| ms += t;
        assert_eq!(open(&mut h, &mut wait).unwrap().ports, 4);
        assert_eq!(h.power, 0b1_1110);
        assert_eq!(reset_port(&mut h, 1, &mut wait), Ok(None));
        assert_eq!(h.reset, 0); // porta vuota: nessun reset
        assert_eq!(reset_port(&mut h, 2, &mut wait), Ok(Some(LOW)));
        assert_eq!(h.cleared, vec![(2, C_PORT_CONNECTION), (2, C_PORT_RESET)]);
        assert_eq!(reset_port(&mut h, 3, &mut wait), Err(XferError::Io));
        assert_eq!(reset_port(&mut h, 4, &mut wait), Err(XferError::Timeout));
        assert!(ms >= 120);
    }
}
