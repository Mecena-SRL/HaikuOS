//! Hub USB 2 (e 1.1): accensione, attesa del collegamento, reset di una porta. Le richieste sono
//! quelle di `haiku_usb::setup`, i descrittori di `haiku_usb::hub`. Non fa gli hub SuperSpeed.
use haiku_usb::hub::{parse_hub, HubDesc, PortStatus, C_PORT_CONNECTION, C_PORT_ENABLE, C_PORT_RESET, PORT_ENABLE, PORT_POWER, PORT_RESET};
use haiku_usb::setup::{self, Setup};

use crate::{Error, Speed};

/// Hub in fila al massimo (USB 2.0, 4.1.1).
pub const MAX_DEPTH: usize = 5;

/// Richieste di controllo a un hub e tempo.
pub trait Io {
    fn control(&mut self, setup: [u8; 8], data: &mut [u8]) -> Result<usize, Error>;
    fn delay_us(&mut self, us: u32);
}

fn send(io: &mut impl Io, s: Setup) -> Result<(), Error> {
    io.control(s.to_bytes(), &mut []).map(|_| ())
}

pub fn status(io: &mut impl Io, port: u8) -> Option<PortStatus> {
    let mut b = [0u8; 4];
    let n = io.control(setup::hub_get_port_status(port).to_bytes(), &mut b).ok()?;
    PortStatus::parse(&b[..n.min(4)])
}

/// Configura l'hub (`config` dal suo descrittore), accende le porte e aspetta che siano stabili.
pub fn open(io: &mut impl Io, config: u8) -> Result<HubDesc, Error> {
    send(io, setup::set_configuration(config))?;
    let mut b = [0u8; 15];
    let n = io.control(setup::hub_get_descriptor(false, b.len() as u16).to_bytes(), &mut b)?;
    let d = parse_hub(&b[..n.min(15)]).ok_or(Error::Unsupported)?;
    for p in 1..=d.ports {
        send(io, setup::hub_set_port_feature(p, PORT_POWER))?;
    }
    // Il descrittore può dire meno del vero: come Linux, almeno 100 ms.
    io.delay_us((d.power_on_ms as u32).max(100) * 1000);
    Ok(d)
}

/// Aspetta che il collegamento sia fermo per 100 ms (al massimo 2 s). `false`: porta vuota.
fn settled(io: &mut impl Io, port: u8) -> bool {
    let (mut stable, mut was) = (0, false);
    for _ in 0..80 {
        let Some(s) = status(io, port) else { return false };
        let changed = s.change & 1 != 0;
        if changed {
            let _ = send(io, setup::hub_clear_port_feature(port, C_PORT_CONNECTION));
        }
        if !changed && s.connected() == was {
            stable += 1;
            // Porta vuota dall'inizio: non serve aspettare oltre.
            if stable == 4 || !was {
                return was;
            }
        } else {
            stable = 0;
            was = s.connected();
        }
        io.delay_us(25_000);
    }
    false
}

/// Resetta la porta `port` (da 1). `None`: vuota, o non si abilita.
pub fn port_up(io: &mut impl Io, port: u8) -> Option<Speed> {
    if !settled(io, port) {
        return None;
    }
    send(io, setup::hub_set_port_feature(port, PORT_RESET)).ok()?;
    // Il reset dura 10-20 ms e lo finisce l'hub; oltre 800 ms non arriva più.
    let mut s = status(io, port)?;
    for _ in 0..80 {
        if !s.resetting() && s.change & 1 << (C_PORT_RESET - 16) != 0 {
            break;
        }
        io.delay_us(10_000);
        s = status(io, port)?;
    }
    for c in [C_PORT_RESET, C_PORT_CONNECTION, C_PORT_ENABLE] {
        if s.change & 1 << (c - 16) != 0 {
            let _ = send(io, setup::hub_clear_port_feature(port, c));
        }
    }
    if s.resetting() || !s.connected() || !s.enabled() {
        return None;
    }
    // Ripresa dopo il reset (TRSTRCY 10 ms, con margine come Linux).
    io.delay_us(50_000);
    Some(match s.speed() {
        1 => Speed::Low,
        2 => Speed::High,
        _ => Speed::Full,
    })
}

/// Disabilita la porta: chi c'è attaccato non risponde più.
pub fn port_off(io: &mut impl Io, port: u8) {
    let _ = send(io, setup::hub_clear_port_feature(port, PORT_ENABLE));
}
