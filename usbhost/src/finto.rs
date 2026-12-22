//! Dispositivi e hub USB software, un pacchetto alla volta, per i test dei controller. Un hub vero:
//! porte da accendere, reset, traduttore. Chi non rispetta le regole (toggle, direzioni,
//! due dispositivi all'indirizzo 0, TT sbagliato) fa fallire la prova.
use std::collections::VecDeque;
use std::vec;
use std::vec::Vec;

use crate::Speed;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pid {
    Setup,
    In,
    Out,
}

pub enum Resp {
    Ack(Vec<u8>),
    Nak,
    Stall,
}

#[derive(Default)]
pub struct HubPort {
    pub dev: Option<Dev>,
    pub power: bool,
    pub enabled: bool,
    pub c_conn: bool,
    pub c_reset: bool,
    /// Letture di stato che mancano alla fine del reset.
    resetting: u8,
    pub resets: u32,
    /// Letture di stato in cui il contatto rimbalza.
    pub bounce: u8,
}

pub struct Hub {
    pub ports: Vec<HubPort>,
    /// `wValue`, `wIndex` di ogni CLEAR_TT_BUFFER.
    pub cleared: Vec<(u16, u16)>,
}

pub struct Dev {
    pub speed: Speed,
    pub addr: u8,
    pub dd: Vec<u8>,
    pub cfg: Vec<u8>,
    pub configured: u8,
    setup: [u8; 8],
    ctl: Vec<u8>,
    ctl_tog: bool,
    ep_tog: [[bool; 2]; 16],
    pub ep_mps: usize,
    pub reports: VecDeque<Vec<u8>>,
    pub got: Vec<Vec<u8>>,
    /// Quante volte risponde NAK prima di ogni risposta.
    pub naks: u32,
    pub nak_left: u32,
    pub dead: bool,
    /// Non risponde finché la sua porta non è stata resettata più di tante volte.
    pub deaf: u32,
    pub hub: Option<Hub>,
}

/// Tastiera boot a `speed`.
pub fn dev(speed: Speed, vid: u16) -> Dev {
    let v = vid.to_le_bytes();
    let mps0 = if speed == Speed::Low { 8 } else { 64 };
    let dd = vec![18, 1, 0x10, 1, 0, 0, 0, mps0, v[0], v[1], 0x34, 0x12, 0, 1, 0, 0, 0, 1];
    let cfg = vec![9, 2, 34, 0, 1, 1, 0, 0xA0, 50, 9, 4, 0, 0, 1, 3, 1, 1, 0, 9, 0x21, 0x11, 1, 0, 1, 0x22, 63, 0, 7, 5, 0x81, 3, 8, 0, 10];
    Dev {
        speed,
        addr: 0,
        dd,
        cfg,
        configured: 0,
        setup: [0; 8],
        ctl: vec![],
        ctl_tog: false,
        ep_tog: [[false; 2]; 16],
        ep_mps: 8,
        reports: VecDeque::new(),
        got: vec![],
        naks: 1,
        nak_left: 1,
        dead: false,
        deaf: 0,
        hub: None,
    }
}

/// Hub a `speed` con quello che ha attaccato (`None`: porta vuota).
pub fn hub(speed: Speed, vid: u16, down: Vec<Option<Dev>>) -> Dev {
    let mut d = dev(speed, vid);
    d.dd[4] = 9;
    d.cfg = vec![9, 2, 25, 0, 1, 1, 0, 0xE0, 0, 9, 4, 0, 0, 1, 9, 0, 0, 0, 7, 5, 0x81, 3, 1, 0, 12];
    let ports = down.into_iter().map(|dev| HubPort { dev, ..HubPort::default() }).collect();
    d.hub = Some(Hub { ports, cleared: vec![] });
    d
}

impl HubPort {
    fn status(&mut self) -> [u8; 4] {
        if self.bounce > 0 {
            self.bounce -= 1;
            self.c_conn = true;
        }
        if self.resetting > 0 {
            self.resetting -= 1;
            if self.resetting == 0 {
                self.c_reset = true;
                self.resets += 1;
                self.enabled = self.dev.is_some();
                if let Some(d) = &mut self.dev {
                    d.reset();
                    d.deaf = d.deaf.saturating_sub(1);
                }
            }
        }
        let on = self.power && self.dev.is_some();
        let sp = self.dev.as_ref().map(|d| d.speed);
        let speed = if on { (sp == Some(Speed::Low)) as u16 * 0x200 | (sp == Some(Speed::High)) as u16 * 0x400 } else { 0 };
        let s = on as u16 | (self.enabled as u16) << 1 | ((self.resetting > 0) as u16) << 4 | (self.power as u16) << 8 | speed;
        let c = self.c_conn as u16 | (self.c_reset as u16) << 4;
        [s as u8, (s >> 8) as u8, c as u8, 0]
    }
}

impl Hub {
    /// Richiesta di classe: `None` = STALL.
    fn request(&mut self, s: [u8; 8]) -> Option<Vec<u8>> {
        let (value, index) = (u16::from_le_bytes([s[2], s[3]]), u16::from_le_bytes([s[4], s[5]]));
        if (s[0], s[1], value) == (0xA0, 6, 0x2900) {
            return Some(vec![9, 0x29, self.ports.len() as u8, 0, 0, 5, 0, 0, 0xFF]);
        }
        if (s[0], s[1]) == (0x23, 8) {
            self.cleared.push((value, index));
            return Some(vec![]);
        }
        let p = self.ports.get_mut((index as usize).checked_sub(1)?)?;
        match (s[0], s[1], value) {
            (0xA3, 0, 0) => return Some(p.status().to_vec()),
            (0x23, 3, 8) => {
                p.c_conn = p.dev.is_some() && !p.power;
                p.power = true;
            }
            (0x23, 3, 4) => {
                assert!(p.power, "reset di una porta spenta");
                assert!(p.dev.is_some(), "reset di una porta vuota");
                p.enabled = false;
                p.resetting = 3;
            }
            (0x23, 1, 1) => p.enabled = false,
            (0x23, 1, 16) => p.c_conn = false,
            (0x23, 1, 20) => p.c_reset = false,
            _ => return None,
        }
        Some(vec![])
    }
}

impl Dev {
    /// Reset del bus: indirizzo 0, niente configurazione.
    pub fn reset(&mut self) {
        self.addr = 0;
        self.configured = 0;
        self.ep_tog = [[false; 2]; 16];
    }

    pub fn mps(&self, ep: u8) -> usize {
        if ep == 0 { self.dd[7] as usize } else { self.ep_mps }
    }

    fn known(&self) -> bool {
        matches!((self.setup[0], self.setup[1]), (0x80, 6) | (0, 5) | (0, 9) | (0x21, _))
    }

    fn transact(&mut self, pid: Pid, ep: u8, tog: bool, data: &[u8], len: usize) -> Resp {
        if self.nak_left > 0 && pid != Pid::Setup {
            self.nak_left -= 1;
            return Resp::Nak;
        }
        self.nak_left = self.naks;
        if ep != 0 {
            let dir = (pid == Pid::In) as usize;
            if dir == 1 && self.reports.is_empty() {
                return Resp::Nak;
            }
            assert_eq!(self.ep_tog[ep as usize][dir], tog, "toggle dell'endpoint {ep}");
            self.ep_tog[ep as usize][dir] = !tog;
            if dir == 1 {
                let r = self.reports.pop_front().unwrap();
                assert!(r.len() <= len);
                return Resp::Ack(r);
            }
            self.got.push(data.to_vec());
            return Resp::Ack(vec![]);
        }
        if pid == Pid::Setup {
            assert!(!tog && data.len() == 8);
            self.setup.copy_from_slice(data);
            self.ctl_tog = true;
            let want = u16::from_le_bytes([data[6], data[7]]) as usize;
            self.ctl = match (data[0], data[1], data[3]) {
                (0x80, 6, 1) => self.dd.clone(),
                (0x80, 6, 2) => self.cfg.clone(),
                _ => vec![],
            };
            if let (true, Some(h)) = (data[0] & 0x60 == 0x20 && self.configured != 0, &mut self.hub) {
                match h.request(self.setup) {
                    Some(r) => self.ctl = r,
                    None => self.setup = [0xFF; 8],
                }
            }
            self.ctl.truncate(want);
            return Resp::Ack(vec![]);
        }
        assert!(tog == self.ctl_tog || (tog && len == 0), "toggle del controllo");
        let hub = self.hub.is_some() && matches!(self.setup[0], 0xA0 | 0xA3 | 0x23) && self.configured != 0;
        if !self.known() && !hub {
            return Resp::Stall;
        }
        self.ctl_tog = !tog;
        if len > 0 {
            assert_eq!(pid == Pid::In, self.setup[0] & 0x80 != 0, "direzione dei dati");
            if pid == Pid::Out {
                self.got.push(data.to_vec());
                return Resp::Ack(vec![]);
            }
            let n = self.ctl.len().min(len).min(self.mps(0));
            return Resp::Ack(self.ctl.drain(..n).collect());
        }
        // Stato: direzione opposta ai dati, IN se non ce ne sono.
        assert_eq!(pid == Pid::Out, self.setup[0] & 0x80 != 0, "direzione dello stato");
        assert!(tog, "lo stato è DATA1");
        match (self.setup[0], self.setup[1]) {
            (0, 5) => self.addr = self.setup[2],
            (0, 9) => self.configured = self.setup[2],
            _ => {}
        }
        Resp::Ack(vec![])
    }

    /// Chi risponde a `addr` da qui in giù, con il traduttore che serve per arrivarci.
    fn collect<'a>(&'a mut self, addr: u8, tt: Option<(u8, u8)>, out: &mut Vec<(&'a mut Dev, Option<(u8, u8)>)>) {
        if self.dead || self.deaf > 0 {
            return;
        }
        if self.addr == addr {
            // Un hub non configurato non ha porte accese: sotto non risponde nessuno.
            assert!(self.hub.as_ref().is_none_or(|h| h.ports.iter().all(|p| !p.enabled) || addr != 0));
            out.push((self, tt));
            return;
        }
        let (mine, speed) = (self.addr, self.speed);
        if self.configured == 0 {
            return;
        }
        for (i, p) in self.hub.iter_mut().flat_map(|h| h.ports.iter_mut()).enumerate() {
            let on = p.enabled && p.power;
            let Some(d) = p.dev.as_mut().filter(|_| on) else { continue };
            let t = match (speed, d.speed) {
                (_, Speed::High) => None,
                (Speed::High, _) => Some((mine, i as u8 + 1)),
                _ => tt,
            };
            d.collect(addr, t, out);
        }
    }

    /// Dispositivo dietro le porte (da 0) di `path`, un hub alla volta.
    pub fn at(&mut self, path: &[usize]) -> &mut Dev {
        match path {
            [] => self,
            [p, rest @ ..] => self.hub.as_mut().unwrap().ports[*p].dev.as_mut().unwrap().at(rest),
        }
    }
}

/// Un pacchetto verso `addr`. `None`: nessuno risponde (indirizzo, velocità o traduttore sbagliati).
#[allow(clippy::too_many_arguments)]
pub fn transact<'a>(
    roots: impl Iterator<Item = &'a mut Dev>,
    pid: Pid,
    addr: u8,
    ep: u8,
    speed: Speed,
    tt: Option<(u8, u8)>,
    tog: bool,
    data: &[u8],
    len: usize,
) -> Option<Resp> {
    let mut who = vec![];
    for d in roots {
        d.collect(addr, None, &mut who);
    }
    assert!(who.len() < 2, "due dispositivi all'indirizzo {addr}");
    let (d, need) = who.pop()?;
    if d.speed != speed || need != tt {
        return None;
    }
    assert!(len <= d.mps(ep), "pacchetto più grande del massimo");
    Some(d.transact(pid, ep, tog, data, len))
}
