//! Modello software di un controller EHCI con porte e dispositivi: legge i QH e i qTD dalla
//! regione condivisa come farebbe il chip e li esegue contro i dispositivi finti di `haiku-usbhost`,
//! un pacchetto alla volta. Dice che i
//! descrittori sono scritti come vuole la specifica (toggle, PID, puntatori); non è un chip vero.

use super::*;
use haiku_usbhost::finto::{self, hub, Dev, Pid, Resp};
use std::sync::{Arc, Mutex};

/// Chiavetta high speed (o altro, se la si ritocca).
fn stick(vid: u16, pid: u16) -> Dev {
    let mut d = finto::dev(Speed::High, vid);
    d.dd[10..12].copy_from_slice(&pid.to_le_bytes());
    d.cfg = vec![9, 2, 32, 0, 1, 1, 0, 0x80, 50, 9, 4, 0, 0, 2, 8, 6, 0x50, 0, 7, 5, 0x81, 2, 0, 2, 0, 7, 5, 0x02, 2, 0, 2, 0];
    d.ep_mps = 512;
    d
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
    periodic: u32,
    frame: u64,
    /// Slot serviti dalla lista periodica: quante volte, per frame modulo 8.
    polls: [u32; 8],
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
            periodic: 0,
            frame: 0,
            polls: [0; 8],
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

/// Controlla le parole 1 e 2 di un QH e dice (velocità, traduttore) come le legge il chip.
fn path(s: &mut St, qh: u32, periodic: bool) -> (Speed, Option<(u8, u8)>) {
    let (i1, i2) = (rd(s, qh + 4), rd(s, qh + 8));
    let speed = [Speed::Full, Speed::Low, Speed::High][(i1 >> 12 & 3) as usize];
    let (hub, port) = ((i2 >> 16 & 0x7F) as u8, (i2 >> 23 & 0x7F) as u8);
    let split = speed != Speed::High;
    let (sm, cm) = (i2 & 0xFF, i2 >> 8 & 0xFF);
    let mut bad = |c: bool, m: &str| {
        if c {
            s.errors.push(format!("{m}: {i1:#x} {i2:#x}"));
        }
    };
    bad(i1 & QH_DTC == 0, "DTC spento");
    bad((i1 & QH_HEAD != 0) == periodic, "testa solo nella lista asincrona");
    bad((i1 & QH_CONTROL != 0) != (split && i1 >> 8 & 0xF == 0), "bit di controllo");
    bad(i2 >> 30 == 0, "mult");
    bad((sm != 0) != periodic, "S-mask");
    bad((cm != 0) != (periodic && split), "C-mask");
    // La risposta si ritira almeno due microframe dopo la richiesta.
    bad(cm != 0 && cm.trailing_zeros() < sm.trailing_zeros() + 2, "C-mask troppo presto");
    (speed, split.then_some((hub, port)))
}

/// Esegue un qTD fino in fondo, o finché il dispositivo risponde NAK. `None`: ancora attivo.
/// Altrimenti il token nuovo, già scritto.
fn run_qtd(s: &mut St, qh: u32, q: u32, max: usize) -> Option<u32> {
    let (speed, tt) = path(s, qh, max == 1);
    let i1 = rd(s, qh + 4);
    let (addr, ep, mps) = ((i1 & 0x7F) as u8, (i1 >> 8 & 0xF) as u8, (i1 >> 16 & 0x7FF) as usize);
    let mut tok = rd(s, q + 8);
    if (tok >> 10) & 3 != 3 {
        s.errors.push("CERR non 3".into());
    }
    let b0 = rd(s, q + 12);
    for k in 1..5 {
        if rd(s, q + 12 + 4 * k) != (b0 & !0xFFF) + 0x1000 * k {
            s.errors.push("puntatori di buffer non a pagine consecutive".into());
        }
    }
    let pid = [Pid::Out, Pid::In, Pid::Setup][(tok >> 8 & 3) as usize];
    // I byte già fatti stanno nella parola 3, bit 0-11 (il chip fa avanzare l'offset).
    let mut buf = b0;
    for _ in 0..max {
        let left = (tok >> 16 & 0x7FFF) as usize;
        let len = left.min(mps);
        let (sv, sp) = (s.virt, s.phys);
        let data: Vec<u8> = if pid == Pid::In { vec![] } else { (0..len).map(|k| unsafe { *at(sv, sp, buf).add(k) }).collect() };
        let up = s.ports.iter_mut().filter(|p| p.sc & PORT_PE != 0 && p.sc & PORT_OWNER == 0).filter_map(|p| p.dev.as_mut());
        let n = match finto::transact(up, pid, addr, ep, speed, tt, tok >> 31 != 0, &data, len) {
            Some(Resp::Nak) => break,
            Some(Resp::Stall) => {
                tok = tok & !QTD_ACTIVE | QTD_HALT;
                break;
            }
            None => {
                tok = tok & !QTD_ACTIVE | QTD_HALT | 1 << 3;
                break;
            }
            Some(Resp::Ack(b)) if pid == Pid::In => {
                for (k, x) in b.iter().enumerate() {
                    unsafe { *at(sv, sp, buf).add(k) = *x };
                }
                b.len()
            }
            Some(Resp::Ack(_)) => len,
        };
        buf += n as u32;
        tok = (tok ^ 1 << 31) & !0x7FFF_0000 | ((left - n) as u32) << 16;
        if n == left || n < mps {
            tok &= !QTD_ACTIVE;
            break;
        }
    }
    // Il modello tiene l'avanzamento nel qTD stesso (il chip lo tiene nel QH).
    if tok & QTD_ACTIVE != 0 {
        wr(s, q + 12, buf);
    }
    wr(s, q + 8, tok);
    (tok & QTD_ACTIVE == 0).then_some(tok)
}

/// La lista asincrona: un QH, la sua catena di qTD.
fn run_async(s: &mut St) {
    if s.cmd & CMD_ASE == 0 {
        return;
    }
    let qh = s.async_addr;
    if rd(s, qh) != qh | 2 {
        s.errors.push("la testa non punta a se stessa".into());
        return;
    }
    let mut q = rd(s, qh + 16);
    while q & 1 == 0 {
        let tok = rd(s, q + 8);
        if tok & QTD_ACTIVE != 0 && run_qtd(s, qh, q, 64).is_none() || rd(s, q + 8) & QTD_HALT != 0 {
            break;
        }
        let short = rd(s, q + 8) >> 16 & 0x7FFF != 0;
        q = rd(s, q + if short { 4 } else { 0 });
    }
}

/// Un frame della lista periodica: al massimo una transazione per QH.
fn run_frame(s: &mut St) {
    let mut link = rd(s, s.periodic + 4 * (s.frame % 1024) as u32);
    while link & 1 == 0 {
        assert_eq!(link & 6, 2, "solo QH");
        let qh = link & !0x1F;
        s.polls[(s.frame % 8) as usize] += 1;
        let (next, over) = (rd(s, qh + 16), rd(s, qh + 24));
        // Halt nel QH: fermo finché qualcuno non lo pulisce.
        if over & QTD_HALT == 0 && next & 1 == 0 && rd(s, next + 8) & QTD_ACTIVE != 0 {
            if let Some(t) = run_qtd(s, qh, next, 1) {
                wr(s, qh + 24, t);
                if t & QTD_HALT == 0 {
                    let n = rd(s, next);
                    wr(s, qh + 16, n);
                }
            }
        }
        link = rd(s, qh);
    }
}

fn tick(s: &mut St, us: u64) {
    s.clock += us;
    while s.frame < s.clock / 1000 {
        s.frame += 1;
        if s.cmd & CMD_PSE != 0 {
            run_frame(s);
        }
    }
    run_async(s);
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
            0x14 => s.periodic = v,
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
                        d.reset();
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
        tick(&mut self.s(), us as u64);
    }
    fn now_us(&mut self) -> u64 {
        let mut s = self.s();
        tick(&mut s, 5); // il chip lavora mentre il tempo passa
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
    (Speed::High, Some(stick(vid, pid)))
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
    assert_eq!(enumerate(&mut e, &mut 1, &mut out), 1);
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
    assert_eq!(enumerate(&mut e, &mut 1, &mut out), 2);
    assert_eq!((out[0].addr, out[0].port, out[1].addr, out[1].port), (1, 0, 2, 2));
}

#[test]
fn low_and_full_speed_go_to_the_companion() {
    let (r, f, _k) = start(vec![
        (Speed::Low, Some(finto::dev(Speed::Low, 3))),
        (Speed::Full, Some(finto::dev(Speed::Full, 4))),
        hs(5, 5),
    ]);
    let mut e = r.unwrap();
    let mut out = [Device::EMPTY; 4];
    assert_eq!(enumerate(&mut e, &mut 1, &mut out), 1);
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
    enumerate(&mut e, &mut 1, &mut out);
    let d = out[0];
    let mut b = [0u8; 4];
    // GET_STATUS: il dispositivo finto risponde STALL
    assert_eq!(e.control(d.addr, d.link, 64, [0x80, 0, 0, 0, 0, 0, 2, 0], &mut b), Err(Error::Stall));
    // e dopo lo stallo il controller funziona ancora
    assert!(e.control(d.addr, d.link, 64, [0x80, 6, 0, 1, 0, 0, 18, 0], &mut [0u8; 18]).is_ok());
}

#[test]
fn set_configuration_reaches_the_device() {
    let (r, f, _k) = start(vec![hs(1, 1)]);
    let mut e = r.unwrap();
    let mut out = [Device::EMPTY; 1];
    enumerate(&mut e, &mut 1, &mut out);
    set_configuration(&mut e, &out[0], 1).unwrap();
    assert_eq!(f.s().ports[0].dev.as_ref().unwrap().configured, 1);
}

fn ready() -> (Ehci<Fake>, Fake, Device, Vec<u8>) {
    let (r, f, k) = start(vec![hs(1, 1)]);
    let mut e = r.unwrap();
    let mut out = [Device::EMPTY; 1];
    enumerate(&mut e, &mut 1, &mut out);
    (e, f, out[0], k)
}

#[test]
fn bulk_out_and_toggle_follow_packet_parity() {
    let (mut e, f, d, _k) = ready();
    let mut ep = Ep { addr: d.addr, num: 2, mps: 512, toggle: false, link: d.link };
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
    assert_eq!(dev.got.iter().map(|v| (v.len(), v.first().copied())).collect::<Vec<_>>(), [(512, Some(7)), (88, Some(7)), (100, Some(9)), (0, None)]);
    assert!(s.errors.is_empty(), "{:?}", s.errors);
}

#[test]
fn bulk_in_short_reads_report_the_real_length() {
    let (mut e, f, d, _k) = ready();
    f.s().ports[0].dev.as_mut().unwrap().reports.push_back((0..13).collect());
    f.s().ports[0].dev.as_mut().unwrap().reports.extend([vec![0xAA; 512], vec![0xAA; 512], vec![]]);
    let mut ep = Ep { addr: d.addr, num: 1, mps: 512, toggle: false, link: d.link };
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
fn a_device_that_only_naks_times_out_and_the_schedule_is_left_stopped() {
    let (mut e, f, d, _k) = ready();
    f.s().ports[0].dev.as_mut().unwrap().naks = u32::MAX;
    f.s().ports[0].dev.as_mut().unwrap().nak_left = u32::MAX;
    let mut ep = Ep { addr: d.addr, num: 1, mps: 512, toggle: false, link: d.link };
    assert_eq!(e.bulk(&mut ep, true, &mut [0u8; 8]), Err(Error::Timeout("trasferimento")));
    assert_eq!(f.s().cmd & CMD_ASE, 0, "lista asincrona spenta");
}

#[test]
fn oversized_transfers_are_refused() {
    let (mut e, _f, d, _k) = ready();
    let mut ep = Ep { addr: d.addr, num: 1, mps: 512, toggle: false, link: d.link };
    assert_eq!(e.bulk(&mut ep, true, &mut vec![0u8; MAX_XFER + 1]), Err(Error::TooBig));
}

/// Hub high speed con: tastiera low speed, hub full speed con un mouse, tastiera high speed.
fn tree() -> (Speed, Option<Dev>) {
    let inner = hub(Speed::Full, 0x20, vec![None, Some(finto::dev(Speed::Full, 0x21))]);
    (Speed::High, Some(hub(Speed::High, 0x10, vec![Some(finto::dev(Speed::Low, 0x11)), Some(inner), Some(finto::dev(Speed::High, 0x12))])))
}

#[test]
fn keyboards_behind_a_high_speed_hub() {
    let (r, f, _k) = start(vec![tree()]);
    let mut e = r.unwrap();
    let mut out = [Device::EMPTY; 8];
    let n = enumerate(&mut e, &mut 1, &mut out);
    let l = |speed, tt| Link { speed, tt };
    assert_eq!(
        out[..n].iter().map(|d| (d.vid, d.link)).collect::<Vec<_>>(),
        [(0x10, l(Speed::High, None)), (0x11, l(Speed::Low, Some((1, 1)))), (0x20, l(Speed::Full, Some((1, 2)))), (0x12, l(Speed::High, None)), (0x21, l(Speed::Full, Some((1, 2))))]
    );
    let mut eps: Vec<Ep> = [1, 3, 4].iter().map(|&i| Ep { addr: out[i].addr, num: 1, mps: 8, toggle: false, link: out[i].link }).collect();
    for (i, ep) in eps.iter().enumerate() {
        e.submit_in(i, ep, 8).unwrap();
    }
    assert_eq!(e.submit_in(0, &eps[0], 8), Err(Error::BadSlot));
    let mut b = [0u8; 8];
    e.delay_us(50_000);
    assert_eq!(e.poll_in(0, &mut eps[0], &mut b), Ok(None));
    for k in 0..5u8 {
        for (i, at) in [&[0][..], &[2], &[1, 1]].iter().enumerate() {
            f.s().ports[0].dev.as_mut().unwrap().at(at).reports.push_back(vec![k, i as u8, 9]);
        }
        // Il controllo e la lista periodica vanno insieme.
        assert_eq!(e.control(out[1].addr, out[1].link, 8, [0x80, 6, 0, 1, 0, 0, 18, 0], &mut [0; 18]), Ok(18));
        e.delay_us(40_000);
        for (i, ep) in eps.iter_mut().enumerate() {
            assert_eq!(e.poll_in(i, ep, &mut b), Ok(Some(3)), "giro {k}, slot {i}");
            assert_eq!(b[..3], [k, i as u8, 9]);
            e.submit_in(i, ep, 8).unwrap();
        }
    }
    e.cancel(0);
    e.submit_in(0, &eps[0], 8).unwrap();
    // Staccata: errore, e lo slot torna libero e pulito.
    f.s().ports[0].dev.as_mut().unwrap().at(&[0]).dead = true;
    e.delay_us(20_000);
    assert!(matches!(e.poll_in(0, &mut eps[0], &mut b), Err(Error::Transfer(_))));
    f.s().ports[0].dev.as_mut().unwrap().at(&[0]).dead = false;
    e.submit_in(0, &eps[0], 8).unwrap();
    f.s().ports[0].dev.as_mut().unwrap().at(&[0]).reports.push_back(vec![7; 8]);
    e.delay_us(40_000);
    assert_eq!(e.poll_in(0, &mut eps[0], &mut b), Ok(Some(8)));
    let s = f.s();
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    assert!(s.polls[..3].iter().all(|&p| p > 0) && s.polls[3..].iter().all(|&p| p == 0), "uno slot per frame: {:?}", s.polls);
}

#[test]
fn a_failed_split_clears_the_translator() {
    let (r, f, _k) = start(vec![tree()]);
    let mut e = r.unwrap();
    let mut out = [Device::EMPTY; 8];
    enumerate(&mut e, &mut 1, &mut out);
    let kbd = out[1];
    assert!(f.s().ports[0].dev.as_ref().unwrap().hub.as_ref().unwrap().cleared.is_empty());
    // STALL: la transazione è finita, il traduttore è libero.
    assert_eq!(e.control(kbd.addr, kbd.link, 8, [0xC0, 9, 0, 0, 0, 0, 1, 0], &mut [0]), Err(Error::Stall));
    f.s().ports[0].dev.as_mut().unwrap().at(&[0]).dead = true;
    assert!(matches!(e.control(kbd.addr, kbd.link, 8, [0x80, 6, 0, 1, 0, 0, 18, 0], &mut [0; 18]), Err(Error::Transfer(_))));
    // Bulk IN sull'endpoint 3: solo la sua direzione.
    let mut ep = Ep { addr: kbd.addr, num: 3, mps: 8, toggle: false, link: kbd.link };
    assert!(e.bulk(&mut ep, true, &mut [0; 8]).is_err());
    let a = (kbd.addr as u16) << 4;
    let s = f.s();
    assert_eq!(s.ports[0].dev.as_ref().unwrap().hub.as_ref().unwrap().cleared, [(a, 1), (a | 1 << 15, 1), (a | 3 | 2 << 11 | 1 << 15, 1)]);
    assert!(s.errors.is_empty(), "{:?}", s.errors);
}

#[test]
fn full_and_low_speed_need_a_translator() {
    let (mut e, _f, d, _k) = ready();
    let l = Link::root(Speed::Low);
    assert_eq!(e.control(d.addr, l, 8, [0x80, 6, 0, 1, 0, 0, 18, 0], &mut [0; 18]), Err(Error::Unsupported));
    assert_eq!(e.submit_in(0, &Ep { addr: 1, num: 1, mps: 8, toggle: false, link: l }, 8), Err(Error::Unsupported));
}
