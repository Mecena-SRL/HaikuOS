//! Modello software di un controller EHCI con porte e dispositivi: legge i QH e i qTD dalla
//! regione condivisa come farebbe il chip e li esegue contro dispositivi finti. Dice che i
//! descrittori sono scritti come vuole la specifica (toggle, PID, puntatori); non è un chip vero.

use super::*;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq)]
enum Speed {
    High,
    Full,
    Low,
}

struct Dev {
    addr: u8,
    pending_addr: Option<u8>,
    dd: [u8; 18],
    cfg: Vec<u8>,
    configured: u8,
    dead: bool,
    setup: [u8; 8],
    resp: Vec<u8>,
    ctl_is_in: bool,
    data_done: bool,
    toggle: [[bool; 2]; 16],
    bulk_in: VecDeque<Vec<u8>>,
    bulk_out: Vec<Vec<u8>>,
}

impl Dev {
    fn new(vid: u16, pid: u16, class: u8) -> Dev {
        let mut dd = [0u8; 18];
        dd[0] = 18;
        dd[1] = 1;
        dd[2] = 0;
        dd[3] = 2;
        dd[4] = class;
        dd[7] = 64;
        dd[8..10].copy_from_slice(&vid.to_le_bytes());
        dd[10..12].copy_from_slice(&pid.to_le_bytes());
        dd[17] = 1;
        let mut cfg = vec![9, 2, 0, 0, 1, 1, 0, 0x80, 50];
        cfg.extend_from_slice(&[9, 4, 0, 0, 2, 8, 6, 0x50, 0]); // interfaccia mass storage
        cfg.extend_from_slice(&[7, 5, 0x81, 2, 0, 2, 0]);
        cfg.extend_from_slice(&[7, 5, 0x02, 2, 0, 2, 0]);
        let n = cfg.len() as u16;
        cfg[2..4].copy_from_slice(&n.to_le_bytes());
        Dev {
            addr: 0,
            pending_addr: None,
            dd,
            cfg,
            configured: 0,
            dead: false,
            setup: [0; 8],
            resp: vec![],
            ctl_is_in: false,
            data_done: false,
            toggle: [[false; 2]; 16],
            bulk_in: VecDeque::new(),
            bulk_out: vec![],
        }
    }
}

struct Port {
    dev: Option<Dev>,
    speed: Speed,
    sc: u32,
    in_reset: bool,
    resets: u32,
}

struct St {
    ports: Vec<Port>,
    cmd: u32,
    async_addr: u32,
    cflag: u32,
    legsup: u32,
    bios_cooperates: bool,
    stuck_reset: bool,
    clock: u64,
    virt: usize,
    phys: u64,
    errors: Vec<String>,
}

#[derive(Clone)]
struct Fake(Arc<Mutex<St>>);

const CAPLEN: usize = 0x20;
const EECP: u8 = 0x60;

impl Fake {
    fn new(devs: Vec<(Speed, Option<Dev>)>) -> Fake {
        let ports = devs
            .into_iter()
            .map(|(speed, dev)| {
                let mut sc = 0;
                if dev.is_some() {
                    sc |= PORT_CONNECT | PORT_CSC;
                    if speed == Speed::Low {
                        sc |= 1 << 10;
                    }
                }
                Port { dev, speed, sc, in_reset: false, resets: 0 }
            })
            .collect();
        Fake(Arc::new(Mutex::new(St {
            ports,
            cmd: 0,
            async_addr: 0,
            cflag: 0,
            legsup: 1 | LEGSUP_BIOS,
            bios_cooperates: true,
            stuck_reset: false,
            clock: 0,
            virt: 0,
            phys: 0,
            errors: vec![],
        })))
    }
    fn s(&self) -> std::sync::MutexGuard<'_, St> {
        self.0.lock().unwrap()
    }
    fn attach(&self, m: Mem) {
        let mut s = self.s();
        s.virt = m.virt as usize;
        s.phys = m.phys;
    }
}

fn rd(s: &St, phys: u32) -> u32 {
    unsafe { *((s.virt + (phys as u64 - s.phys) as usize) as *const u32) }
}
fn wr(s: &St, phys: u32, v: u32) {
    unsafe { *((s.virt + (phys as u64 - s.phys) as usize) as *mut u32) = v }
}
fn at(virt: usize, base: u64, phys: u32) -> *mut u8 {
    (virt + (phys as u64 - base) as usize) as *mut u8
}

/// Esegue la lista asincrona: un QH, la sua catena di qTD.
fn run_async(s: &mut St) {
    if s.cmd & CMD_ASE == 0 {
        return;
    }
    let qh = s.async_addr;
    let (info1, qtd0) = (rd(s, qh + 4), rd(s, qh + 16));
    let (addr, ep, mps) = ((info1 & 0x7F) as u8, ((info1 >> 8) & 0xF) as usize, (info1 >> 16) & 0x7FF);
    if (info1 >> 12) & 3 != 2 || info1 & (1 << 14) == 0 || info1 & (1 << 15) == 0 {
        s.errors.push(format!("QH info1 errato {info1:#x}"));
        return;
    }
    if rd(s, qh) != qh | 2 {
        s.errors.push("la testa non punta a se stessa".into());
        return;
    }
    let mut q = qtd0;
    while q & 1 == 0 {
        let (next, alt, tok) = (rd(s, q), rd(s, q + 4), rd(s, q + 8));
        if tok & QTD_ACTIVE == 0 {
            break;
        }
        let pid = (tok >> 8) & 3;
        let len = ((tok >> 16) & 0x7FFF) as usize;
        let toggle = tok >> 31 != 0;
        if (tok >> 10) & 3 != 3 {
            s.errors.push("CERR non 3".into());
        }
        let b0 = rd(s, q + 12);
        for k in 1..5 {
            if rd(s, q + 12 + 4 * k) != (b0 & !0xFFF) + 0x1000 * k as u32 {
                s.errors.push("puntatori di buffer non a pagine consecutive".into());
            }
        }
        // Trova il dispositivo.
        let mut idx = None;
        for (i, p) in s.ports.iter().enumerate() {
            if p.sc & PORT_PE != 0 && p.sc & PORT_OWNER == 0 {
                if let Some(d) = &p.dev {
                    if d.addr == addr && p.speed == Speed::High {
                        idx = Some(i);
                    }
                }
            }
        }
        let Some(i) = idx else { break };
        let (sv, sp) = (s.virt, s.phys);
        let mut remaining = 0usize;
        let mut halt = false;
        let mut nak = false;
        {
            let d = s.ports[i].dev.as_mut().unwrap();
            if d.dead {
                nak = true;
            } else if ep == 0 {
                match pid {
                    PID_SETUP => {
                        if toggle || len != 8 {
                            halt = true;
                        } else {
                            for k in 0..8 {
                                d.setup[k] = unsafe { *at(sv, sp, b0).add(k) };
                            d.data_done = false;
                            }
                            let st = d.setup;
                            d.ctl_is_in = st[0] & 0x80 != 0;
                            let wlen = u16::from_le_bytes([st[6], st[7]]) as usize;
                            d.resp = match (st[0], st[1], st[3]) {
                                (0x80, 6, 1) => d.dd.to_vec(),
                                (0x80, 6, 2) => d.cfg.clone(),
                                (0, 5, _) | (0, 9, _) => vec![],
                                _ => {
                                    halt = true;
                                    vec![]
                                }
                            };
                            d.resp.truncate(wlen);
                        }
                    }
                    _ => {
                        let wlen = u16::from_le_bytes([d.setup[6], d.setup[7]]) as usize;
                        let want_data = if d.ctl_is_in { PID_IN } else { PID_OUT };
                        if !toggle {
                            halt = true;
                        } else if wlen > 0 && !d.data_done {
                            // fase dati
                            if pid != want_data {
                                halt = true;
                            } else {
                                d.data_done = true;
                                if d.ctl_is_in {
                                    let n = d.resp.len().min(len);
                                    for k in 0..n {
                                        unsafe { *at(sv, sp, b0).add(k) = d.resp[k] };
                                    }
                                    remaining = len - n;
                                }
                            }
                        } else {
                            // stato: direzione opposta alla fase dati; senza dati è IN
                            let want = if wlen > 0 && d.ctl_is_in { PID_OUT } else { PID_IN };
                            if pid != want || len != 0 {
                                halt = true;
                            } else if d.setup[0] == 0 && d.setup[1] == 5 {
                                d.pending_addr = Some(d.setup[2]);
                            } else if d.setup[0] == 0 && d.setup[1] == 9 {
                                d.configured = d.setup[2];
                            }
                        }
                    }
                }
                if let Some(a) = d.pending_addr {
                    // l'indirizzo vale dopo la fase di stato
                    if pid != PID_SETUP && len == 0 {
                        d.addr = a;
                        d.pending_addr = None;
                    }
                }
            } else {
                let dir = (pid == PID_IN) as usize;
                if d.toggle[ep][dir] != toggle {
                    s.errors.push("toggle bulk sbagliato".into());
                    halt = true;
                } else if pid == PID_IN {
                    match d.bulk_in.pop_front() {
                        None => nak = true,
                        Some(v) => {
                            let n = v.len().min(len);
                            for k in 0..n {
                                unsafe { *at(sv, sp, b0).add(k) = v[k] };
                            }
                            remaining = len - n;
                            let pk = if n == 0 { 1 } else { (n as u32).div_ceil(mps) };
                            if pk % 2 == 1 {
                                d.toggle[ep][dir] = !d.toggle[ep][dir];
                            }
                        }
                    }
                } else {
                    let v: Vec<u8> = (0..len).map(|k| unsafe { *at(sv, sp, b0).add(k) }).collect();
                    d.bulk_out.push(v);
                    let pk = if len == 0 { 1 } else { (len as u32).div_ceil(mps) };
                    if pk % 2 == 1 {
                        d.toggle[ep][dir] = !d.toggle[ep][dir];
                    }
                }
            }
        }
        if nak {
            break;
        }
        let new_tok = (tok & !(QTD_ACTIVE | 0x7FFF0000)) | (remaining as u32) << 16 | if halt { QTD_HALT } else { 0 };
        wr(s, q + 8, new_tok);
        if halt {
            break;
        }
        q = if remaining > 0 && pid == PID_IN { alt } else { next };
    }
}

impl Hw for Fake {
    fn r32(&mut self, off: usize) -> u32 {
        let mut s = self.s();
        match off {
            0 => 0x0100_0000 | CAPLEN as u32,
            4 => s.ports.len() as u32 | 1 << 4,
            8 => (EECP as u32) << 8,
            _ => {
                let o = off - CAPLEN;
                match o {
                    0 => s.cmd,
                    4 => {
                        run_async(&mut s);
                        let mut v = 0;
                        if s.cmd & CMD_RUN == 0 {
                            v |= STS_HALT;
                        }
                        if s.cmd & CMD_ASE != 0 {
                            v |= STS_ASS;
                        }
                        v
                    }
                    0x18 => s.async_addr,
                    0x40 => s.cflag,
                    0x44.. => s.ports[(o - 0x44) / 4].sc,
                    _ => 0,
                }
            }
        }
    }
    fn w32(&mut self, off: usize, v: u32) {
        let mut s = self.s();
        let o = off - CAPLEN;
        match o {
            0 => {
                if v & CMD_RESET != 0 && !s.stuck_reset {
                    s.cmd = 0;
                    s.cflag = 0;
                } else if v & CMD_RESET != 0 {
                    s.cmd = v;
                } else {
                    s.cmd = v;
                }
            }
            0x18 => s.async_addr = v,
            0x40 => s.cflag = v,
            0x44.. => {
                let i = (o - 0x44) / 4;
                let p = &mut s.ports[i];
                // bit RWC: scrivere 1 li azzera
                p.sc &= !(v & PORT_RWC);
                p.sc = (p.sc & !(PORT_POWER | PORT_OWNER)) | (v & (PORT_POWER | PORT_OWNER));
                if v & PORT_PE == 0 && !p.in_reset {
                    p.sc &= !PORT_PE;
                }
                if v & PORT_RESET != 0 && p.sc & PORT_OWNER == 0 {
                    p.in_reset = true;
                    p.sc |= PORT_RESET;
                    p.sc &= !PORT_PE;
                } else if p.in_reset {
                    p.in_reset = false;
                    p.sc &= !PORT_RESET;
                    p.resets += 1;
                    if p.speed == Speed::High && p.dev.is_some() {
                        p.sc |= PORT_PE;
                    }
                    if let Some(d) = p.dev.as_mut() {
                        d.addr = 0;
                    }
                }
            }
            _ => {}
        }
    }
    fn cfg_r32(&mut self, off: u8) -> u32 {
        let s = self.s();
        if off == EECP { s.legsup } else { 0 }
    }
    fn cfg_w32(&mut self, off: u8, v: u32) {
        let mut s = self.s();
        if off == EECP {
            let coop = s.bios_cooperates;
            s.legsup = if v & LEGSUP_OS != 0 && coop { v & !LEGSUP_BIOS } else { v | (s.legsup & LEGSUP_BIOS) };
            if !coop {
                s.legsup = v;
            }
            // il BIOS "rilascia" solo se coopera; altrimenti il bit scritto da noi vale (forzatura)
            if !coop && v & LEGSUP_BIOS != 0 {
                s.legsup = v;
            }
        }
    }
    fn delay_us(&mut self, us: u32) {
        self.s().clock += us as u64;
    }
    fn now_us(&mut self) -> u64 {
        let mut s = self.s();
        s.clock += 5;
        run_async(&mut s); // il chip lavora mentre il tempo passa
        s.clock
    }
}

fn region() -> (Vec<u8>, Mem) {
    let mut v = vec![0u8; REGION + 4096];
    let off = (4096 - (v.as_ptr() as usize % 4096)) % 4096;
    let virt = unsafe { v.as_mut_ptr().add(off) };
    (v, Mem { virt, phys: 0x1000_0000 })
}

fn start(devs: Vec<(Speed, Option<Dev>)>) -> (Result<Ehci<Fake>, Error>, Fake, Vec<u8>) {
    let (keep, mem) = region();
    let f = Fake::new(devs);
    f.attach(mem);
    let r = Ehci::init(f.clone(), mem);
    (r, f, keep)
}

fn hs(vid: u16, pid: u16) -> (Speed, Option<Dev>) {
    (Speed::High, Some(Dev::new(vid, pid, 0)))
}

#[test]
fn handoff_reset_and_configflag() {
    let (r, f, _k) = start(vec![(Speed::High, None)]);
    let e = r.unwrap();
    let s = f.s();
    assert_eq!(s.legsup & LEGSUP_BIOS, 0, "il BIOS ha lasciato");
    assert_ne!(s.legsup & LEGSUP_OS, 0);
    assert_ne!(s.cmd & CMD_RUN, 0);
    assert_eq!(s.cflag, 1);
    assert_eq!(s.async_addr as u64, s.phys);
    assert_eq!(e.nports, 1);
    assert!(s.errors.is_empty());
}

#[test]
fn enumerates_a_high_speed_device() {
    let (r, f, _k) = start(vec![hs(0x0781, 0x5581)]);
    let mut e = r.unwrap();
    let mut out = [Device::EMPTY; 4];
    assert_eq!(e.enumerate(&mut out), 1);
    let d = out[0];
    assert_eq!((d.vid, d.pid, d.addr, d.mps0), (0x0781, 0x5581, 1, 64));
    assert_eq!(d.cfg_len, 9 + 9 + 7 + 7);
    assert_eq!(&d.cfg[..2], &[9, 2]);
    let s = f.s();
    assert_eq!(s.ports[0].resets, 1, "reset della porta fatto una volta");
    assert_eq!(s.ports[0].dev.as_ref().unwrap().addr, 1);
    assert_eq!(s.ports[0].sc & PORT_CSC, 0, "cambio di stato azzerato");
    assert!(s.errors.is_empty(), "{:?}", s.errors);
}

#[test]
fn two_devices_get_distinct_addresses() {
    let (r, _f, _k) = start(vec![hs(1, 1), (Speed::High, None), hs(2, 2)]);
    let mut e = r.unwrap();
    let mut out = [Device::EMPTY; 4];
    assert_eq!(e.enumerate(&mut out), 2);
    assert_eq!((out[0].addr, out[0].port, out[1].addr, out[1].port), (1, 0, 2, 2));
}

#[test]
fn low_and_full_speed_go_to_the_companion() {
    let (r, f, _k) = start(vec![
        (Speed::Low, Some(Dev::new(3, 3, 3))),
        (Speed::Full, Some(Dev::new(4, 4, 0))),
        hs(5, 5),
    ]);
    let mut e = r.unwrap();
    let mut out = [Device::EMPTY; 4];
    assert_eq!(e.enumerate(&mut out), 1);
    assert_eq!(out[0].vid, 5);
    assert_eq!(e.released, 2);
    let s = f.s();
    assert_ne!(s.ports[0].sc & PORT_OWNER, 0);
    assert_ne!(s.ports[1].sc & PORT_OWNER, 0);
    assert_eq!(s.ports[0].resets, 0, "il low speed non si resetta qui");
    assert_eq!(s.ports[2].sc & PORT_OWNER, 0);
}

#[test]
fn bios_that_never_lets_go_is_forced_after_a_second() {
    let (_k, mem) = region();
    let f = Fake::new(vec![(Speed::High, None)]);
    f.attach(mem);
    f.s().bios_cooperates = false;
    let _e = Ehci::init(f.clone(), mem).unwrap();
    let s = f.s();
    assert_eq!(s.legsup & LEGSUP_BIOS, 0, "forzato");
    assert!(s.clock >= 1_000_000);
}

#[test]
fn init_errors() {
    let (_k, mut mem) = region();
    mem.phys += 64;
    assert_eq!(Ehci::init(Fake::new(vec![(Speed::High, None)]), mem).err(), Some(Error::Misaligned));
    let (_k, mut mem) = region();
    mem.phys = 0xFFFF_F000;
    assert_eq!(Ehci::init(Fake::new(vec![(Speed::High, None)]), mem).err(), Some(Error::HighMemory));
    let (_k, mem) = region();
    let f = Fake::new(vec![]);
    f.attach(mem);
    assert_eq!(Ehci::init(f, mem).err(), Some(Error::NoPorts));
    let (_k, mem) = region();
    let f = Fake::new(vec![(Speed::High, None)]);
    f.attach(mem);
    f.s().stuck_reset = true;
    assert_eq!(Ehci::init(f, mem).err(), Some(Error::Timeout("reset")));
}

#[test]
fn unsupported_request_stalls() {
    let (r, _f, _k) = start(vec![hs(1, 1)]);
    let mut e = r.unwrap();
    let mut out = [Device::EMPTY; 1];
    e.enumerate(&mut out);
    let d = out[0];
    let mut b = [0u8; 4];
    // GET_STATUS non modellato dal dispositivo finto: risponde STALL
    assert_eq!(e.control(d.addr, 64, [0x80, 0, 0, 0, 0, 0, 2, 0], &mut b), Err(Error::Stall));
    // e dopo lo stallo il controller funziona ancora
    assert!(e.control(d.addr, 64, [0x80, 6, 0, 1, 0, 0, 18, 0], &mut [0u8; 18]).is_ok());
}

#[test]
fn set_configuration_reaches_the_device() {
    let (r, f, _k) = start(vec![hs(1, 1)]);
    let mut e = r.unwrap();
    let mut out = [Device::EMPTY; 1];
    e.enumerate(&mut out);
    e.set_configuration(&out[0], 1).unwrap();
    assert_eq!(f.s().ports[0].dev.as_ref().unwrap().configured, 1);
}

fn ready() -> (Ehci<Fake>, Fake, Device, Vec<u8>) {
    let (r, f, k) = start(vec![hs(1, 1)]);
    let mut e = r.unwrap();
    let mut out = [Device::EMPTY; 1];
    e.enumerate(&mut out);
    (e, f, out[0], k)
}

#[test]
fn bulk_out_and_toggle_follow_packet_parity() {
    let (mut e, f, d, _k) = ready();
    let mut ep = Ep { addr: d.addr, num: 2, mps: 512, toggle: false };
    let mut a = vec![7u8; 600]; // 2 pacchetti: il toggle torna uguale
    assert_eq!(e.bulk(&mut ep, false, &mut a), Ok(600));
    assert!(!ep.toggle);
    let mut b = vec![9u8; 100]; // 1 pacchetto: il toggle cambia
    assert_eq!(e.bulk(&mut ep, false, &mut b), Ok(100));
    assert!(ep.toggle);
    assert_eq!(e.bulk(&mut ep, false, &mut []), Ok(0)); // pacchetto vuoto
    assert!(!ep.toggle);
    let s = f.s();
    let dev = s.ports[0].dev.as_ref().unwrap();
    assert_eq!(dev.bulk_out.len(), 3);
    assert_eq!(dev.bulk_out[0], vec![7u8; 600]);
    assert_eq!(dev.bulk_out[1], vec![9u8; 100]);
    assert!(s.errors.is_empty(), "{:?}", s.errors);
}

#[test]
fn bulk_in_short_reads_report_the_real_length() {
    let (mut e, f, d, _k) = ready();
    f.s().ports[0].dev.as_mut().unwrap().bulk_in.push_back((0..13).collect());
    f.s().ports[0].dev.as_mut().unwrap().bulk_in.push_back(vec![0xAA; 1024]);
    let mut ep = Ep { addr: d.addr, num: 1, mps: 512, toggle: false };
    let mut buf = [0u8; 64];
    assert_eq!(e.bulk(&mut ep, true, &mut buf), Ok(13));
    assert_eq!(&buf[..13], &(0..13).collect::<Vec<u8>>()[..]);
    assert!(ep.toggle);
    let mut big = vec![0u8; 2048];
    assert_eq!(e.bulk(&mut ep, true, &mut big), Ok(1024));
    assert!(big[..1024].iter().all(|&x| x == 0xAA));
    assert!(f.s().errors.is_empty());
}

#[test]
fn a_dead_device_times_out_and_the_schedule_is_left_stopped() {
    let (mut e, f, d, _k) = ready();
    f.s().ports[0].dev.as_mut().unwrap().dead = true;
    let mut ep = Ep { addr: d.addr, num: 1, mps: 512, toggle: false };
    assert_eq!(e.bulk(&mut ep, true, &mut [0u8; 8]), Err(Error::Timeout("trasferimento")));
    assert_eq!(f.s().cmd & CMD_ASE, 0, "lista asincrona spenta");
}

#[test]
fn oversized_transfers_are_refused() {
    let (mut e, _f, d, _k) = ready();
    let mut ep = Ep { addr: d.addr, num: 1, mps: 512, toggle: false };
    assert_eq!(e.bulk(&mut ep, true, &mut vec![0u8; MAX_XFER + 1]), Err(Error::TooBig));
}
