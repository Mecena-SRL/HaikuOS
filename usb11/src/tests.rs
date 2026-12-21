//! Dispositivo USB finto, con due modelli di controller (UHCI e OHCI) che leggono frame list, QH,
//! ED e TD dalla regione condivisa come farebbe il chip, mentre il tempo passa.
use super::*;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Pid {
    Setup,
    In,
    Out,
}
enum Resp {
    Ack(Vec<u8>),
    Nak,
    Stall,
}

struct Dev {
    low: bool,
    addr: u8,
    dd: Vec<u8>,
    cfg: Vec<u8>,
    configured: u8,
    setup: [u8; 8],
    ctl: Vec<u8>,
    ctl_tog: bool,
    new_addr: Option<u8>,
    ep_tog: [[bool; 2]; 16],
    reports: VecDeque<Vec<u8>>,
    got: Vec<Vec<u8>>,
    /// Quante volte risponde NAK prima di ogni risposta.
    naks: u32,
    nak_left: u32,
    dead: bool,
}

fn dev(low: bool, vid: u16) -> Dev {
    let v = vid.to_le_bytes();
    let mps0 = if low { 8 } else { 64 };
    let dd = vec![18, 1, 0x10, 1, 0, 0, 0, mps0, v[0], v[1], 0x34, 0x12, 0, 1, 0, 0, 0, 1];
    let cfg = vec![9, 2, 34, 0, 1, 1, 0, 0xA0, 50, 9, 4, 0, 0, 1, 3, 1, 1, 0, 9, 0x21, 0x11, 1, 0, 1, 0x22, 63, 0, 7, 5, 0x81, 3, 8, 0, 10];
    Dev { low, addr: 0, dd, cfg, configured: 0, setup: [0; 8], ctl: vec![], ctl_tog: false, new_addr: None, ep_tog: [[false; 2]; 16], reports: VecDeque::new(), got: vec![], naks: 1, nak_left: 1, dead: false }
}

impl Dev {
    fn mps(&self, ep: u8) -> usize {
        if ep == 0 && !self.low { 64 } else { 8 }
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
            self.ctl.truncate(want);
            return Resp::Ack(vec![]);
        }
        assert!(tog == self.ctl_tog || (tog && len == 0), "toggle del controllo");
        if !matches!((self.setup[0], self.setup[1]), (0x80, 6) | (0, 5) | (0, 9) | (0x21, _)) {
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
            (0, 5) => self.new_addr = Some(self.setup[2]),
            (0, 9) => self.configured = self.setup[2],
            _ => {}
        }
        if let Some(a) = self.new_addr.take() {
            self.addr = a;
        }
        Resp::Ack(vec![])
    }
}

struct Port {
    dev: Option<Dev>,
    enabled: bool,
    reset: bool,
    change: bool,
}

/// Quello che i due modelli hanno in comune: memoria, porte, tempo.
struct Hc {
    virt: usize,
    phys: u64,
    ports: Vec<Port>,
    now: u64,
    frame: u64,
    run: bool,
    base: u32,
    clf: bool,
    legsup: u16,
    ir: bool,
    stuck: bool,
    fmi: u32,
}

const PHYS: u64 = 0x0123_4000;

impl Hc {
    fn at(&self, p: u32) -> *mut u8 {
        (self.virt + (p as u64 - self.phys) as usize) as *mut u8
    }
    fn rd(&self, p: u32) -> u32 {
        unsafe { core::ptr::read_volatile(self.at(p) as *const u32) }
    }
    fn wr(&self, p: u32, v: u32) {
        unsafe { core::ptr::write_volatile(self.at(p) as *mut u32, v) }
    }
    /// `None`: nessuno risponde (indirizzo, velocità o porta sbagliati).
    fn transact(&mut self, pid: Pid, addr: u8, ep: u8, low: bool, tog: bool, buf: u32, len: usize) -> Option<Resp> {
        let out: Vec<u8> = if pid == Pid::In { vec![] } else { (0..len).map(|i| unsafe { *self.at(buf + i as u32) }).collect() };
        let d = self.ports.iter_mut().filter(|p| p.enabled).filter_map(|p| p.dev.as_mut()).find(|d| d.addr == addr && d.low == low && !d.dead)?;
        assert!(len <= d.mps(ep), "pacchetto più grande del massimo");
        let r = d.transact(pid, ep, tog, &out, len);
        if let (Pid::In, Resp::Ack(b)) = (pid, &r) {
            for (i, x) in b.iter().enumerate() {
                unsafe { *self.at(buf + i as u32) = *x };
            }
        }
        Some(r)
    }
    fn tick(&mut self, us: u64, frame: fn(&mut Hc)) {
        self.now += us;
        while self.frame < self.now / 1000 {
            self.frame += 1;
            if self.run {
                frame(self);
            }
        }
    }
    fn dev(&mut self, i: usize) -> &mut Dev {
        self.ports[i].dev.as_mut().unwrap()
    }
}

fn uhci_frame(h: &mut Hc) {
    let mut link = h.rd(h.base + 4 * (h.frame % 1024) as u32);
    let mut hops = 0;
    while link & 1 == 0 {
        hops += 1;
        assert!(hops < 20 && link & 2 != 0, "solo QH, senza giri infiniti");
        let qh = link & !0xF;
        let el = h.rd(qh + 4);
        if el & 1 == 0 {
            let td = el & !0xF;
            let (ctl, tok, buf) = (h.rd(td + 4), h.rd(td + 8), h.rd(td + 12));
            if ctl & (1 << 23) != 0 {
                assert_eq!(ctl >> 27 & 3, 3, "tre tentativi");
                let pid = match tok & 0xFF {
                    0x2D => Pid::Setup,
                    0x69 => Pid::In,
                    0xE1 => Pid::Out,
                    x => panic!("PID {x:#x}"),
                };
                let len = ((tok >> 21) + 1 & 0x7FF) as usize;
                let r = h.transact(pid, (tok >> 8 & 0x7F) as u8, (tok >> 15 & 0xF) as u8, ctl >> 26 & 1 != 0, tok >> 19 & 1 != 0, buf, len);
                let done = ctl & !(1 << 23 | 0x7FF);
                match r {
                    Some(Resp::Nak) => h.wr(td + 4, ctl | 1 << 19),
                    Some(Resp::Stall) => h.wr(td + 4, done | 1 << 22),
                    None => h.wr(td + 4, done | 1 << 22 | 1 << 18),
                    Some(Resp::Ack(b)) => {
                        let n = if pid == Pid::In { b.len() } else { len };
                        h.wr(td + 4, done | (n as u32).wrapping_sub(1) & 0x7FF);
                        let next = h.rd(td);
                        h.wr(qh + 4, next);
                    }
                }
            }
        }
        link = h.rd(qh);
    }
}

fn ohci_frame(h: &mut Hc) {
    if !h.clf {
        return;
    }
    h.clf = false;
    let mut ed = h.base;
    let mut hops = 0;
    while ed != 0 {
        hops += 1;
        assert!(hops < 20);
        let (d0, tail, head) = (h.rd(ed), h.rd(ed + 4), h.rd(ed + 8));
        if d0 & (1 << 14) == 0 && head & 1 == 0 && head & !0xF != tail & !0xF {
            h.clf = true;
            let td = head & !0xF;
            let (t0, cbp, next, be) = (h.rd(td), h.rd(td + 4), h.rd(td + 8), h.rd(td + 12));
            assert_eq!(t0 >> 28, 0xF);
            assert_eq!(t0 >> 25 & 1, 1, "toggle esplicito nel TD");
            let pid = [Pid::Setup, Pid::Out, Pid::In][(t0 >> 19 & 3) as usize];
            let len = if cbp == 0 { 0 } else { (be - cbp + 1) as usize };
            assert!(len <= (d0 >> 16 & 0x7FF) as usize);
            let r = h.transact(pid, (d0 & 0x7F) as u8, (d0 >> 7 & 0xF) as u8, d0 >> 13 & 1 != 0, t0 >> 24 & 1 != 0, cbp, len);
            let retire = |h: &mut Hc, cc: u32, cbp: u32| {
                h.wr(td, t0 & 0x0FFF_FFFF | cc << 28);
                h.wr(td + 4, cbp);
                h.wr(td + 8, 0xDEAD_BEE0); // la catena dei finiti riusa NextTD
                h.wr(ed + 8, next | (cc != 0) as u32);
            };
            match r {
                Some(Resp::Nak) => {}
                Some(Resp::Stall) => retire(h, 4, cbp),
                None => retire(h, 5, cbp),
                Some(Resp::Ack(b)) => {
                    let n = if pid == Pid::In { b.len() } else { len };
                    let short = n < len;
                    let cc = if short && t0 & 1 << 18 == 0 { 9 } else { 0 };
                    retire(h, cc, if short { cbp + n as u32 } else { 0 });
                }
            }
        }
        ed = h.rd(ed + 12) & !0xF;
    }
}

#[derive(Clone)]
struct Fake(Rc<RefCell<Hc>>);

impl uhci::Hw for Fake {
    fn r16(&mut self, o: u16) -> u16 {
        let h = self.0.borrow();
        match o {
            0 if h.stuck => 2,
            0 => h.run as u16,
            2 => (!h.run as u16) << 5,
            16.. => match h.ports.get((o as usize - 16) / 2) {
                None => 0xFFFF,
                Some(p) => 0x80 | p.dev.is_some() as u16 | (p.change as u16) << 1 | (p.enabled as u16) << 2 | (p.dev.as_ref().is_some_and(|d| d.low) as u16) << 8 | (p.reset as u16) << 9,
            },
            _ => 0,
        }
    }
    fn w8(&mut self, o: u16, v: u8) {
        assert_eq!((o, v), (12, 64));
    }
    fn w16(&mut self, o: u16, v: u16) {
        let mut h = self.0.borrow_mut();
        match o {
            0 => h.run = v & 1 != 0,
            16.. => {
                let p = &mut h.ports[(o as usize - 16) / 2];
                assert_eq!(v & 0xE000, 0, "bit riservati a zero");
                if v & 2 != 0 {
                    p.change = false;
                }
                let r = v & 0x200 != 0;
                if r {
                    p.enabled = false;
                    if let Some(d) = &mut p.dev {
                        d.addr = 0;
                    }
                } else if p.reset {
                    p.change = true;
                } else {
                    p.enabled = v & 4 != 0;
                }
                p.reset = r;
            }
            _ => {}
        }
    }
    fn w32(&mut self, o: u16, v: u32) {
        assert_eq!(o, 8);
        self.0.borrow_mut().base = v;
    }
    fn cfg_w16(&mut self, o: u8, v: u16) {
        assert_eq!(o, 0xC0);
        self.0.borrow_mut().legsup = v;
    }
    fn delay_us(&mut self, us: u32) {
        self.0.borrow_mut().tick(us as u64, uhci_frame);
    }
    fn now_us(&mut self) -> u64 {
        self.0.borrow_mut().tick(1, uhci_frame);
        self.0.borrow().now
    }
}

impl ohci::Hw for Fake {
    fn r32(&mut self, o: usize) -> u32 {
        let h = self.0.borrow();
        match o {
            0 => 0x110,
            4 => (h.ir as u32) << 8 | (h.run as u32) << 7,
            8 => h.stuck as u32,
            0x34 => h.fmi,
            0x48 => 5 << 24 | h.ports.len() as u32,
            0x54.. => {
                let p = &h.ports[(o - 0x54) / 4];
                p.dev.is_some() as u32 | (p.enabled as u32) << 1 | (p.dev.as_ref().is_some_and(|d| d.low) as u32) << 9 | (p.change as u32) << 20
            }
            _ => 0,
        }
    }
    fn w32(&mut self, o: usize, v: u32) {
        let mut h = self.0.borrow_mut();
        match o {
            4 => h.run = v >> 6 & 3 == 2 && v & 1 << 4 != 0,
            8 => {
                if v & 8 != 0 {
                    h.ir = false;
                }
                if v & 1 != 0 {
                    h.run = false;
                    h.fmi = 0;
                }
                if v & 2 != 0 {
                    h.clf = true;
                }
            }
            0x18 => assert_eq!(v & 0xFF, 0, "HCCA allineata"),
            0x20 => h.base = v,
            0x34 => h.fmi = v,
            0x54.. => {
                let p = &mut h.ports[(o - 0x54) / 4];
                if v & 1 << 4 != 0 {
                    p.enabled = p.dev.is_some();
                    p.change = true;
                    if let Some(d) = &mut p.dev {
                        d.addr = 0;
                    }
                }
                if v & 1 << 20 != 0 {
                    p.change = false;
                }
            }
            _ => {}
        }
    }
    fn delay_us(&mut self, us: u32) {
        self.0.borrow_mut().tick(us as u64, ohci_frame);
    }
    fn now_us(&mut self) -> u64 {
        self.0.borrow_mut().tick(1, ohci_frame);
        self.0.borrow().now
    }
}

#[repr(align(4096))]
struct Page(#[allow(dead_code)] [u8; 0x2000]);

fn fake(devs: Vec<Option<Dev>>) -> (Fake, Mem, Box<Page>) {
    let mut page = Box::new(Page([0; 0x2000]));
    let virt = &mut *page as *mut Page as *mut u8;
    let ports = devs.into_iter().map(|dev| Port { dev, enabled: false, reset: false, change: false }).collect();
    let h = Hc { virt: virt as usize, phys: PHYS, ports, now: 0, frame: 0, run: false, base: 0, clf: false, legsup: 0x2010, ir: true, stuck: false, fmi: 0x2EDF };
    (Fake(Rc::new(RefCell::new(h))), Mem { virt, phys: PHYS }, page)
}

/// Le stesse prove sui due controller.
fn common<B: Bus>(b: &mut B, f: &Fake) {
    let mut out = [Device::EMPTY; 4];
    let mut next = 1;
    assert_eq!(enumerate(b, &mut next, &mut out), 2);
    assert_eq!((out[0].vid, out[0].low, out[0].mps0, out[0].addr, out[0].port), (0xAAAA, true, 8, 1, 0));
    assert_eq!((out[1].vid, out[1].low, out[1].mps0, out[1].addr, out[1].port), (0xBBBB, false, 64, 2, 1));
    assert_eq!(out[0].cfg_len, 34);
    assert_eq!(out[0].cfg[..34], f.0.borrow_mut().dev(0).cfg[..]);
    set_configuration(b, &out[0], 1).unwrap();
    assert_eq!(f.0.borrow_mut().dev(0).configured, 1);

    // Risposta corta a una richiesta lunga: la fase di stato arriva lo stesso.
    let mut big = [0u8; 200];
    assert_eq!(b.control(1, true, 8, [0x80, 6, 0, 2, 0, 0, 200, 0], &mut big), Ok(34));
    // Dati in uscita su due pacchetti.
    assert_eq!(b.control(1, true, 8, [0x21, 9, 0, 0, 0, 0, 10, 0], &mut [5; 10]), Ok(10));
    assert_eq!(f.0.borrow_mut().dev(0).got, vec![vec![5u8; 8], vec![5; 2]]);
    // STALL, poi si continua.
    assert_eq!(b.control(1, true, 8, [0xC0, 0x77, 0, 0, 0, 0, 4, 0], &mut [0; 4]), Err(Error::Stall));
    assert_eq!(b.control(1, true, 8, [0x80, 6, 0, 1, 0, 0, 18, 0], &mut [0; 18]), Ok(18));

    // Slot interrupt: niente, poi rapporti in ordine, col lavoro in mezzo.
    let mut k = Ep { addr: 1, num: 1, mps: 8, toggle: false, low: true };
    let mut m = Ep { addr: 2, num: 1, mps: 8, toggle: false, low: false };
    b.submit_in(0, &k, 8).unwrap();
    b.submit_in(1, &m, 8).unwrap();
    assert_eq!(b.submit_in(0, &k, 8), Err(Error::BadSlot));
    let mut r = [0u8; 8];
    b.delay_us(20_000);
    assert_eq!(b.poll_in(0, &mut k, &mut r), Ok(None));
    for i in 0..5u8 {
        f.0.borrow_mut().dev(0).reports.push_back(vec![i, 0, 4, 0, 0, 0, 0, 0]);
        f.0.borrow_mut().dev(1).reports.push_back(vec![0, i, 9]);
        assert_eq!(b.control(2, false, 64, [0x80, 6, 0, 1, 0, 0, 18, 0], &mut [0; 18]), Ok(18));
        b.delay_us(10_000);
        assert_eq!(b.poll_in(0, &mut k, &mut r), Ok(Some(8)));
        assert_eq!(r, [i, 0, 4, 0, 0, 0, 0, 0]);
        assert_eq!(b.poll_in(1, &mut m, &mut r), Ok(Some(3)), "rapporto corto");
        assert_eq!(r[..3], [0, i, 9]);
        b.submit_in(0, &k, 8).unwrap();
        b.submit_in(1, &m, 8).unwrap();
    }
    // Annullato: lo slot si riusa.
    b.cancel(0);
    b.submit_in(0, &k, 8).unwrap();
    // Dispositivo staccato: errore di linea, non un blocco.
    f.0.borrow_mut().dev(0).dead = true;
    b.delay_us(5_000);
    assert!(matches!(b.poll_in(0, &mut k, &mut r), Err(Error::Transfer(_))));
    assert!(matches!(b.control(1, true, 8, [0x80, 6, 0, 1, 0, 0, 18, 0], &mut [0; 18]), Err(Error::Transfer(_))));
    // Chi risponde solo NAK: scade, e dopo si continua.
    f.0.borrow_mut().dev(1).naks = 100_000;
    assert_eq!(b.control(2, false, 64, [0x80, 6, 0, 1, 0, 0, 18, 0], &mut [0; 18]), Err(Error::Timeout("trasferimento")));
    f.0.borrow_mut().dev(1).naks = 1;
    f.0.borrow_mut().dev(1).nak_left = 0;
    assert_eq!(b.control(2, false, 64, [0x80, 6, 0, 1, 0, 0, 18, 0], &mut [0; 18]), Ok(18));
    assert_eq!(b.submit_in(SLOTS, &k, 8), Err(Error::BadSlot));
}

fn two() -> Vec<Option<Dev>> {
    vec![Some(dev(true, 0xAAAA)), Some(dev(false, 0xBBBB))]
}

#[test]
fn uhci_low_and_full_speed() {
    let (f, m, _p) = fake(two());
    let mut u = uhci::Uhci::init(f.clone(), m, 32).unwrap();
    assert_eq!(u.nports(), 2);
    assert_eq!(f.0.borrow().legsup, 0x8F00, "emulazione del BIOS spenta");
    common(&mut u, &f);
}

#[test]
fn ohci_low_and_full_speed() {
    let (f, m, _p) = fake(two());
    let mut o = ohci::Ohci::init(f.clone(), m).unwrap();
    assert!(!f.0.borrow().ir, "il BIOS ha lasciato");
    assert_eq!(f.0.borrow().fmi, 1 << 31 | 0x2778 << 16 | 0x2EDF);
    common(&mut o, &f);
}

fn bulk(run: impl Fn(&mut Ep, bool, &mut [u8]) -> Result<usize, Error>, f: &Fake) {
    f.0.borrow_mut().ports[0].enabled = true;
    let mut e = Ep { addr: 0, num: 2, mps: 8, toggle: false, low: false };
    assert_eq!(run(&mut e, false, &mut [3; 20]), Ok(20));
    assert_eq!(f.0.borrow_mut().dev(0).got.iter().map(|v| v.len()).collect::<Vec<_>>(), [8, 8, 4]);
    for n in [8, 8, 1] {
        f.0.borrow_mut().dev(0).reports.push_back(vec![n as u8; n]);
    }
    let mut i = Ep { num: 1, toggle: false, ..e };
    let mut b = [0; 64];
    assert_eq!(run(&mut i, true, &mut b), Ok(17));
    assert_eq!((b[15], b[16], i.toggle), (8, 1, true));
    assert_eq!(run(&mut i, true, &mut [0; MAX_XFER + 1]), Err(Error::TooBig));
}

#[test]
fn bulk_splits_packets_and_stops_on_short() {
    let (f, m, _p) = fake(vec![Some(dev(false, 1))]);
    let u = RefCell::new(uhci::Uhci::init(f.clone(), m, 32).unwrap());
    bulk(|e, d, b| u.borrow_mut().bulk(e, d, b), &f);
    let (f, m, _p) = fake(vec![Some(dev(false, 1))]);
    let o = RefCell::new(ohci::Ohci::init(f.clone(), m).unwrap());
    bulk(|e, d, b| o.borrow_mut().bulk(e, d, b), &f);
}

#[test]
fn init_errors() {
    let (f, m, _p) = fake(vec![None]);
    let bad = |d: u64| Mem { phys: d, ..m };
    assert_eq!(uhci::Uhci::init(f.clone(), bad(PHYS + 16), 32).err(), Some(Error::Misaligned));
    assert_eq!(ohci::Ohci::init(f.clone(), bad(PHYS + 16)).err(), Some(Error::Misaligned));
    assert_eq!(uhci::Uhci::init(f.clone(), bad(1 << 32), 32).err(), Some(Error::HighMemory));
    assert_eq!(ohci::Ohci::init(f.clone(), bad(1 << 32)).err(), Some(Error::HighMemory));
    assert_eq!(enumerate(&mut ohci::Ohci::init(f.clone(), m).unwrap(), &mut 1, &mut [Device::EMPTY; 2]), 0);
    f.0.borrow_mut().stuck = true;
    assert_eq!(uhci::Uhci::init(f.clone(), m, 32).err(), Some(Error::Timeout("reset")));
    assert_eq!(ohci::Ohci::init(f.clone(), m).err(), Some(Error::Timeout("reset")));
    let (f, m, _p) = fake(vec![]);
    assert_eq!(uhci::Uhci::init(f.clone(), m, 32).err(), Some(Error::NoPorts));
    assert_eq!(ohci::Ohci::init(f, m).err(), Some(Error::NoPorts));
}
