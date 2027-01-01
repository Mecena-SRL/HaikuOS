//! Enumerazione e hub su un bus senza controller: ogni richiesta va dritta ai dispositivi finti.
use super::finto::{dev, hub, transact, Dev, Pid, Resp};
use super::*;

struct Direct {
    roots: Vec<Dev>,
    on: Vec<bool>,
    us: u64,
}

impl Direct {
    fn new(roots: Vec<Dev>) -> Direct {
        Direct { on: vec![false; roots.len()], roots, us: 0 }
    }
    fn one(&mut self, pid: Pid, addr: u8, link: Link, tog: bool, data: &[u8], len: usize) -> Result<Vec<u8>, Error> {
        loop {
            let on = &self.on;
            let r = self.roots.iter_mut().enumerate().filter(|(i, _)| on[*i]).map(|(_, d)| d);
            match transact(r, pid, addr, 0, link.speed, link.tt, tog, data, len) {
                None => return Err(Error::Transfer(1)),
                Some(Resp::Stall) => return Err(Error::Stall),
                Some(Resp::Nak) => {}
                Some(Resp::Ack(b)) => return Ok(b),
            }
        }
    }
}

impl Bus for Direct {
    fn nports(&self) -> usize {
        self.roots.len()
    }
    fn delay_us(&mut self, us: u32) {
        self.us += us as u64;
    }
    fn port_reset(&mut self, p: usize) -> Option<Speed> {
        self.on[p] = true;
        self.roots[p].reset();
        self.roots[p].deaf = self.roots[p].deaf.saturating_sub(1);
        Some(self.roots[p].speed)
    }
    fn port_disable(&mut self, p: usize) {
        self.on[p] = false;
    }
    fn control(&mut self, addr: u8, link: Link, mps: u16, s: [u8; 8], data: &mut [u8]) -> Result<usize, Error> {
        assert!(s[0] & 0x80 != 0 || data.is_empty());
        self.one(Pid::Setup, addr, link, false, &s, 8)?;
        let (mut n, mut tog) = (0, true);
        while n < data.len() {
            let want = (data.len() - n).min(mps as usize);
            let b = self.one(Pid::In, addr, link, tog, &[], want)?;
            data[n..n + b.len()].copy_from_slice(&b);
            n += b.len();
            tog = !tog;
            if b.len() < want {
                break;
            }
        }
        self.one(if s[0] & 0x80 != 0 { Pid::Out } else { Pid::In }, addr, link, true, &[], 0)?;
        Ok(n)
    }
    fn submit_in(&mut self, _: usize, _: &Ep, _: usize) -> Result<(), Error> {
        Err(Error::BadSlot)
    }
    fn poll_in(&mut self, _: usize, _: &mut Ep, _: &mut [u8]) -> Result<Option<usize>, Error> {
        Err(Error::BadSlot)
    }
    fn cancel(&mut self, _: usize) {}
}

fn run(b: &mut Direct, max: usize) -> Vec<Device> {
    let mut out = vec![Device::EMPTY; max];
    let n = enumerate(b, &mut 1, &mut out);
    out.truncate(n);
    out
}

use Speed::{Full, High, Low};

#[test]
fn nested_hubs_get_the_right_translator() {
    // Hub HS: tastiera LS, hub FS (con mouse FS e LS), chiavetta HS, porta vuota, altro hub HS.
    let inner = hub(Full, 0x20, vec![Some(dev(Full, 0x21)), None, Some(dev(Low, 0x22))]);
    let deep = hub(High, 0x30, vec![Some(dev(Low, 0x31))]);
    let mut b = Direct::new(vec![hub(High, 0x10, vec![Some(dev(Low, 0x11)), Some(inner), Some(dev(High, 0x12)), None, Some(deep)]), dev(Full, 0x40)]);
    let d = run(&mut b, 16);
    let got: Vec<_> = d.iter().map(|d| (d.vid, d.addr, d.hub, d.port, d.depth, d.link)).collect();
    let l = |speed, tt| Link { speed, tt };
    assert_eq!(
        got,
        [
            (0x10, 1, 0, 0, 0, l(High, None)),
            (0x40, 2, 0, 1, 0, l(Full, None)),
            (0x11, 3, 1, 1, 1, l(Low, Some((1, 1)))),
            (0x20, 4, 1, 2, 1, l(Full, Some((1, 2)))),
            (0x12, 5, 1, 3, 1, l(High, None)),
            (0x30, 6, 1, 5, 1, l(High, None)),
            // Dietro l'hub full speed vale il traduttore dell'hub high speed più su.
            (0x21, 7, 4, 1, 2, l(Full, Some((1, 2)))),
            (0x22, 8, 4, 3, 2, l(Low, Some((1, 2)))),
            (0x31, 9, 6, 1, 2, l(Low, Some((6, 1)))),
        ]
    );
}

#[test]
fn a_full_speed_hub_needs_no_translator() {
    let mut b = Direct::new(vec![hub(Full, 1, vec![Some(dev(Low, 2)), Some(dev(Full, 3))])]);
    let d = run(&mut b, 16);
    assert_eq!(d.iter().map(|d| d.link).collect::<Vec<_>>(), [Link::root(Full), Link::root(Low), Link::root(Full)]);
}

#[test]
fn a_silent_device_is_switched_off_and_the_others_still_work() {
    let mut mute = dev(Low, 9);
    mute.deaf = 100;
    let mut slow = dev(Low, 8);
    slow.deaf = 2; // risponde al secondo reset
    let mut b = Direct::new(vec![hub(High, 1, vec![Some(mute), Some(slow), Some(dev(Full, 7))])]);
    let d = run(&mut b, 16);
    assert_eq!(d.iter().map(|d| d.vid).collect::<Vec<_>>(), [1, 8, 7]);
    let p = &b.roots[0].hub.as_ref().unwrap().ports;
    assert_eq!((p[0].resets, p[0].enabled), (3, false), "tre tentativi, poi la porta si spegne");
    assert_eq!(p[1].resets, 2);
}

#[test]
fn waits_for_the_contact_to_settle() {
    let mut h = hub(High, 1, vec![Some(dev(Low, 2))]);
    h.hub.as_mut().unwrap().ports[0].bounce = 10;
    let mut b = Direct::new(vec![h]);
    assert_eq!(run(&mut b, 4).len(), 2);
    assert!(b.us > 11 * 25_000 + 100_000);
    // Sempre instabile: si lascia perdere, senza bloccarsi.
    let mut h = hub(High, 1, vec![Some(dev(Low, 2))]);
    h.hub.as_mut().unwrap().ports[0].bounce = 255;
    assert_eq!(run(&mut Direct::new(vec![h]), 4).len(), 1);
}

#[test]
fn limits_depth_and_room() {
    let mut d = dev(Low, 0x99);
    for i in 0..7 {
        d = hub(Full, i, vec![Some(d)]);
    }
    // Cinque hub in fila; il sesto si vede ma non si apre.
    let out = run(&mut Direct::new(vec![d]), 16);
    assert_eq!(out.len(), 6);
    assert_eq!(out[5].depth, 5);
    let four = || hub(High, 1, (0..4).map(|i| Some(dev(Low, i))).collect());
    assert_eq!(run(&mut Direct::new(vec![four()]), 3).len(), 3);
    // Indirizzi finiti.
    let mut out = vec![Device::EMPTY; 8];
    assert_eq!(enumerate(&mut Direct::new(vec![four()]), &mut 126, &mut out), 2);
}
