//! Modello software della scheda: prova la sequenza di avvio, gli anelli e le regole sui registri.
//! Non è la scheda vera: dice che il driver segue l'ordine e i valori letti da Linux, non che la
//! RTL8168 li accetti.

use super::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct State {
    regs: Vec<u8>,
    xid: u16,
    reset_reads: u32,
    never_reset: bool,
    locked: bool,
    violations: Vec<String>,
    eri: HashMap<u32, u32>,
    ephy: HashMap<u32, u16>,
    csi: HashMap<u32, u32>,
    mac_ocp: HashMap<u32, u16>,
    phy_ocp: HashMap<u32, u16>,
    log: Vec<(&'static str, usize, u32)>,
    sent: Vec<Vec<u8>>,
    tx_cur: usize,
    rx_cur: usize,
    link: bool,
    virt: usize,
    phys: u64,
    clock: u64,
}

#[derive(Clone)]
struct Nic(Arc<Mutex<State>>);

impl Nic {
    fn new(xid: u16) -> Nic {
        let mut s = State { xid, locked: true, regs: vec![0; 256], ..Default::default() };
        s.regs[..6].copy_from_slice(&[0x52, 0x54, 0x00, 0x12, 0x34, 0x56]);
        s.phy_ocp.insert(0xA400, 0x1140);
        Nic(Arc::new(Mutex::new(s)))
    }
    fn s(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }
    fn le32(s: &State, o: usize) -> u32 {
        u32::from_le_bytes(s.regs[o..o + 4].try_into().unwrap())
    }
    fn put32(s: &mut State, o: usize, v: u32) {
        s.regs[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }
    fn v(s: &State, phys: u64) -> *mut u8 {
        (s.virt + (phys - s.phys) as usize) as *mut u8
    }
    fn tx_kick(s: &mut State) {
        let base = Self::le32(s, reg::TX_DESC_LO) as u64 | (Self::le32(s, reg::TX_DESC_HI) as u64) << 32;
        loop {
            let d = Self::v(s, base + (s.tx_cur * 16) as u64) as *mut u32;
            let o1 = unsafe { *d };
            if o1 & OWN == 0 {
                break;
            }
            assert!(s.regs[reg::CHIP_CMD] & CMD_TX_EN != 0, "TX acceso?");
            let len = (o1 & 0xFFFF) as usize;
            let addr = unsafe { *d.add(2) as u64 | (*d.add(3) as u64) << 32 };
            let mut f = vec![0u8; len];
            unsafe { std::ptr::copy_nonoverlapping(Self::v(s, addr), f.as_mut_ptr(), len) };
            s.sent.push(f);
            unsafe { *d = o1 & !OWN };
            s.tx_cur = if o1 & RING_END != 0 { 0 } else { s.tx_cur + 1 };
        }
    }
    /// Inserisce un frame nel primo descrittore RX della scheda; `flags` sostituisce First|Last.
    fn inject(&self, frame: &[u8], flags: u32) -> bool {
        let mut s = self.s();
        let base = Self::le32(&s, reg::RX_DESC_LO) as u64 | (Self::le32(&s, reg::RX_DESC_HI) as u64) << 32;
        let d = Self::v(&s, base + (s.rx_cur * 16) as u64) as *mut u32;
        let o1 = unsafe { *d };
        if o1 & OWN == 0 {
            return false;
        }
        let addr = unsafe { *d.add(2) as u64 | (*d.add(3) as u64) << 32 };
        unsafe { std::ptr::copy_nonoverlapping(frame.as_ptr(), Self::v(&s, addr), frame.len()) };
        let total = frame.len() as u32 + 4;
        unsafe { *d = (o1 & RING_END) | flags | total };
        s.rx_cur = if o1 & RING_END != 0 { 0 } else { s.rx_cur + 1 };
        true
    }
}

impl Hw for Nic {
    fn r8(&mut self, o: usize) -> u8 {
        let mut s = self.s();
        if o == reg::CHIP_CMD && s.regs[o] & CMD_RESET != 0 && !s.never_reset {
            s.reset_reads += 1;
            if s.reset_reads >= 2 {
                s.regs[o] &= !CMD_RESET;
            }
        }
        if o == reg::PHY_STATUS {
            return if s.link { 0x02 } else { 0 };
        }
        s.regs[o]
    }
    fn r16(&mut self, o: usize) -> u16 {
        let s = self.s();
        u16::from_le_bytes(s.regs[o..o + 2].try_into().unwrap())
    }
    fn r32(&mut self, o: usize) -> u32 {
        let s = self.s();
        if o == reg::TX_CONFIG {
            return (s.xid as u32) << 20;
        }
        Self::le32(&s, o)
    }
    fn w8(&mut self, o: usize, v: u8) {
        let mut s = self.s();
        s.log.push(("w8", o, v as u32));
        match o {
            reg::CFG9346 => {
                s.locked = v != CFG_UNLOCK;
                s.regs[o] = v;
            }
            0x51..=0x56 | reg::MAX_TX_PACKET | reg::DLLPR if s.locked => {
                s.violations.push(format!("scrittura {:#x} con Cfg9346 chiuso", o));
                s.regs[o] = v;
            }
            reg::CHIP_CMD => s.regs[o] = v,
            reg::TX_POLL => {
                if v & NPQ != 0 {
                    Self::tx_kick(&mut s);
                }
            }
            _ => s.regs[o] = v,
        }
    }
    fn w16(&mut self, o: usize, v: u16) {
        let mut s = self.s();
        s.log.push(("w16", o, v as u32));
        s.regs[o..o + 2].copy_from_slice(&v.to_le_bytes());
    }
    fn w32(&mut self, o: usize, v: u32) {
        let mut s = self.s();
        s.log.push(("w32", o, v));
        match o {
            reg::RX_CONFIG | reg::TX_CONFIG => {
                if s.regs[reg::CHIP_CMD] & (CMD_RX_EN | CMD_TX_EN) != (CMD_RX_EN | CMD_TX_EN) {
                    s.violations.push(format!("{:#x} scritto prima di ChipCmd Tx|Rx", o));
                }
                Self::put32(&mut s, o, v);
            }
            reg::ERIAR => {
                let addr = v & 0xFFF;
                if v & FLAG != 0 {
                    let d = Self::le32(&s, reg::ERIDR);
                    let mask = (v >> 12) & 0xF;
                    let old = *s.eri.get(&addr).unwrap_or(&0);
                    let mut new = old;
                    for b in 0..4 {
                        if mask & (1 << b) != 0 {
                            new = new & !(0xFF << (8 * b)) | (d & (0xFF << (8 * b)));
                        }
                    }
                    s.eri.insert(addr, new);
                    Self::put32(&mut s, o, v & !FLAG);
                } else {
                    let d = *s.eri.get(&addr).unwrap_or(&0);
                    Self::put32(&mut s, reg::ERIDR, d);
                    Self::put32(&mut s, o, v | FLAG);
                }
            }
            reg::EPHYAR => {
                let r = (v >> 16) & 0x1F;
                if v & FLAG != 0 {
                    s.ephy.insert(r, v as u16);
                    Self::put32(&mut s, o, v & !FLAG);
                } else {
                    let d = *s.ephy.get(&r).unwrap_or(&0) as u32;
                    Self::put32(&mut s, o, FLAG | r << 16 | d);
                }
            }
            reg::CSIAR => {
                let a = v & 0xFFF;
                if v & FLAG != 0 {
                    let d = Self::le32(&s, reg::CSIDR);
                    s.csi.insert(a, d);
                    Self::put32(&mut s, o, v & !FLAG);
                } else {
                    let d = *s.csi.get(&a).unwrap_or(&0);
                    Self::put32(&mut s, reg::CSIDR, d);
                    Self::put32(&mut s, o, v | FLAG);
                }
            }
            reg::OCPDR => {
                let r = (v >> 15) & 0xFFFF;
                if v & FLAG != 0 {
                    s.mac_ocp.insert(r, v as u16);
                    Self::put32(&mut s, o, v);
                } else {
                    let d = *s.mac_ocp.get(&r).unwrap_or(&0) as u32;
                    Self::put32(&mut s, o, d);
                }
            }
            reg::GPHY_OCP => {
                let r = (v >> 15) & 0xFFFF;
                if v & FLAG != 0 {
                    let d = v as u16;
                    if r == 0xA400 {
                        // BMCR: reset si azzera da solo; autoneg acceso e riavviato = link.
                        let d = d & !0x8000;
                        s.link = d & 0x1200 == 0x1200;
                        s.phy_ocp.insert(r, d);
                    } else {
                        s.phy_ocp.insert(r, d);
                    }
                    Self::put32(&mut s, o, v & !FLAG);
                } else {
                    let d = *s.phy_ocp.get(&r).unwrap_or(&0) as u32;
                    Self::put32(&mut s, o, FLAG | d);
                }
            }
            _ => Self::put32(&mut s, o, v),
        }
    }
    fn delay_us(&mut self, us: u32) {
        self.s().clock += us as u64;
    }
    fn now_us(&mut self) -> u64 {
        let mut s = self.s();
        s.clock += 10;
        s.clock
    }
}

/// Regione DMA allineata a 256 byte, azzerata.
fn region() -> (Vec<u8>, Mem) {
    let mut v = vec![0u8; REGION + 256];
    let off = (256 - (v.as_ptr() as usize % 256)) % 256;
    let virt = unsafe { v.as_mut_ptr().add(off) };
    (v, Mem { virt, phys: 0x1_2340_0000 })
}

fn start(xid: u16) -> (Rtl<Nic>, Nic, Vec<u8>) {
    let (keep, mem) = region();
    let nic = Nic::new(xid);
    {
        let mut s = nic.s();
        s.virt = mem.virt as usize;
        s.phys = mem.phys;
    }
    let r = Rtl::init(nic.clone(), mem, 0).expect("init");
    (r, nic, keep)
}

#[test]
fn xid_mapping() {
    assert_eq!(chip_from_xid(0x4c0), Ok(Chip::G1));
    assert_eq!(chip_from_xid(0x509), Ok(Chip::G2));
    assert_eq!(chip_from_xid(0x541), Ok(Chip::H1));
    // XID con bit di revisione sopra la maschera 0x7cf.
    assert_eq!(chip_from_xid(0x8c0 | 0x4c0 & 0x7cf), Ok(Chip::G1));
    assert_eq!(chip_from_xid(0x281), Err(Error::UnsupportedChip(0x281))); // 8168d: non gestito
    assert_eq!(chip_from_xid(0x641), Err(Error::UnsupportedChip(0x641))); // 8125B: altro driver
}

#[test]
fn unsupported_chip_is_reported_before_any_write() {
    let (_k, mem) = region();
    let nic = Nic::new(0x481);
    let e = Rtl::init(nic.clone(), mem, 0).err().unwrap();
    assert_eq!(e, Error::UnsupportedChip(0x481));
    assert!(nic.s().log.is_empty(), "nessuna scrittura su un chip sconosciuto");
}

#[test]
fn misaligned_region_is_refused() {
    let (_k, mut mem) = region();
    mem.phys += 16;
    assert_eq!(Rtl::init(Nic::new(0x4c0), mem, 0).err().unwrap(), Error::Misaligned);
}

#[test]
fn reset_timeout() {
    let (_k, mem) = region();
    let nic = Nic::new(0x4c0);
    nic.s().never_reset = true;
    assert_eq!(Rtl::init(nic, mem, 0).err().unwrap(), Error::ResetTimeout);
}

#[test]
fn g1_start_sequence() {
    let (mut r, nic, _k) = start(0x4c0);
    assert_eq!(r.chip, Chip::G1);
    assert_eq!(r.mac, [0x52, 0x54, 0x00, 0x12, 0x34, 0x56]);
    assert!(r.wait_link(100_000));
    let s = nic.s();
    assert!(s.violations.is_empty(), "{:?}", s.violations);
    assert!(s.locked, "Cfg9346 richiuso alla fine");
    // FIFO e soglie di pausa come Linux (rtl_set_fifo_size 8,0x10,2,6; pause 0x38,0x48).
    assert_eq!(s.eri[&0xC8], 8 << 16 | 2);
    assert_eq!(s.eri[&0xE8], 0x10 << 16 | 6);
    assert_eq!(s.eri[&0xCC] & 0xFF, 0x38);
    assert_eq!(s.eri[&0xD0] & 0xFF, 0x48);
    assert_eq!(s.eri[&0x2F8] & 0xFFFF, 0x1D8F);
    // ASPM: 0x27 nel byte alto della parola 0x70c, via CSI.
    assert_eq!(s.csi[&0x70C] >> 24, 0x27);
    // Reset del filtro pacchetti: bit 0 di ERI 0xdc riacceso.
    assert_eq!(s.eri[&0xDC] & 1, 1);
    // Tabella EPHY g_1: reg 0x0c = (0 & !0x3ff0) | 0x0820; reg 0x1e = 1.
    assert_eq!(s.ephy[&0x0C], 0x0820);
    assert_eq!(s.ephy[&0x1E], 0x0001);
    // exit L1 e configurazioni di ricezione.
    assert_eq!(s.mac_ocp[&0xC0AC] & 0x1F80, 0x1F80);
    assert_eq!(s.regs[reg::MAX_TX_PACKET], 0x27);
    assert_eq!(NicRegs::rx_config(&s) & ACCEPT_OK, 0x0E);
    assert_eq!(NicRegs::rx_config(&s) & !ACCEPT_OK, RX_CONFIG_G);
    assert_eq!(Nic::le32(&s, reg::TX_CONFIG), TX_CONFIG_G);
    assert_eq!(Nic::le32(&s, reg::MAR0), u32::MAX);
    assert_eq!(Nic::le32(&s, reg::MAR0 + 4), u32::MAX);
    assert_eq!(s.regs[reg::CHIP_CMD], CMD_TX_EN | CMD_RX_EN);
    assert_eq!(s.regs[reg::INTR_MASK], 0, "polling: interrupt spenti");
    // Indirizzi degli anelli, alto prima del basso (come Linux).
    let hi = s.log.iter().position(|e| *e == ("w32", reg::TX_DESC_HI, 1)).unwrap();
    let lo = s.log.iter().position(|e| e.0 == "w32" && e.1 == reg::TX_DESC_LO).unwrap();
    assert!(hi < lo);
    assert_eq!(Nic::le32(&s, reg::TX_DESC_LO), (s.phys as u32).wrapping_add(RX_N as u32 * 16));
    assert_eq!(Nic::le32(&s, reg::RX_DESC_LO), s.phys as u32);
}

struct NicRegs;
impl NicRegs {
    fn rx_config(s: &State) -> u32 {
        Nic::le32(s, reg::RX_CONFIG)
    }
}

#[test]
fn g2_uses_its_own_ephy_table() {
    let (_r, nic, _k) = start(0x509);
    let s = nic.s();
    assert!(s.violations.is_empty());
    // L'ultima scrittura del reg 0x1d azzera il bit 14; reg 0x1e = 0x20eb.
    assert_eq!(s.ephy[&0x1E], 0x20EB);
    assert_eq!(s.ephy[&0x04] & 0x0010, 0x0010);
    assert_eq!(s.ephy[&0x06], 0xF050);
}

#[test]
fn h1_phy_and_mac_ocp_setup() {
    let (_k, mem) = region();
    let nic = Nic::new(0x541);
    {
        let mut s = nic.s();
        s.virt = mem.virt as usize;
        s.phys = mem.phys;
        // Contatore del PHY (pagina 0x0c42, reg 0x13) = 0x1000: 16_000_000/4096 = 3906 = 0xf42.
        s.phy_ocp.insert(0xC420 + 6, 0x1000);
    }
    let r = Rtl::init(nic.clone(), mem, 0).unwrap();
    assert_eq!(r.chip, Chip::H1);
    let s = nic.s();
    assert!(s.violations.is_empty());
    assert_eq!(s.mac_ocp[&0xD412] & 0x0FFF, 3906);
    assert_eq!(s.mac_ocp[&0xE056] & 0x00F0, 0x0070);
    assert_eq!(s.mac_ocp[&0xD420] & 0x0FFF, 0x047F);
    assert_eq!(s.mac_ocp[&0xE63E], 0);
    assert_eq!(s.eri[&0x5F0] & 0xFFFF, 0x4F87);
    assert_eq!(s.ephy[&0x01], 0x068B);
    assert_eq!(s.regs[reg::DLLPR] & (1 << 6 | 1 << 7), 0);
}

#[test]
fn h1_without_phy_counter_skips_the_adjustment() {
    let (_r, nic, _k) = start(0x541);
    assert!(!nic.s().mac_ocp.contains_key(&0xD412));
}

#[test]
fn phy_autoneg_is_started() {
    let (mut r, nic, _k) = start(0x4c0);
    let s = nic.s();
    assert_eq!(s.phy_ocp[&(0xA400 + 4 * 2)], 0x01E1);
    assert_eq!(s.phy_ocp[&(0xA400 + 9 * 2)], 0x0300);
    drop(s);
    assert!(r.link_up());
}

#[test]
fn send_pads_and_wraps() {
    let (mut r, nic, _k) = start(0x4c0);
    for n in 0..(TX_N * 2 + 3) {
        let f: Vec<u8> = (0..(14 + n % 40)).map(|i| (i + n) as u8).collect();
        assert!(r.send(&f), "frame {n}");
        let s = nic.s();
        let got = s.sent.last().unwrap();
        assert!(got.len() >= 60);
        assert_eq!(&got[..f.len()], &f[..]);
        assert!(got[f.len()..].iter().all(|&b| b == 0), "padding a zero");
    }
    assert_eq!(nic.s().sent.len(), TX_N * 2 + 3);
}

#[test]
fn send_refuses_empty_and_oversize() {
    let (mut r, _n, _k) = start(0x4c0);
    assert!(!r.send(&[]));
    assert!(!r.send(&vec![0; BUF + 1]));
}

#[test]
fn last_tx_descriptor_has_ring_end() {
    let (mut r, nic, _k) = start(0x4c0);
    for _ in 0..TX_N {
        assert!(r.send(&[1; 64]));
    }
    let s = nic.s();
    let base = s.virt + RX_N * 16;
    let last = unsafe { *((base + (TX_N - 1) * 16) as *const u32) };
    assert_ne!(last & RING_END, 0);
}

#[test]
fn recv_strips_crc_and_rearms() {
    let (mut r, nic, _k) = start(0x4c0);
    let mut out = [0u8; 1600];
    for n in 0..(RX_N * 2 + 5) {
        let f: Vec<u8> = (0..(60 + n % 100)).map(|i| (i * 3 + n) as u8).collect();
        assert!(nic.inject(&f, FIRST | LAST), "il driver deve aver riarmato il descrittore {n}");
        assert_eq!(r.recv(&mut out, 1000), Some(f.len()));
        assert_eq!(&out[..f.len()], &f[..]);
    }
    assert_eq!(r.recv(&mut out, 1000), None);
}

#[test]
fn recv_drops_errors_and_fragments() {
    let (mut r, nic, _k) = start(0x4c0);
    let mut out = [0u8; 1600];
    assert!(nic.inject(&[9; 80], FIRST | LAST | RX_RES));
    assert!(nic.inject(&[8; 80], FIRST)); // frammento
    assert!(nic.inject(&[7; 90], FIRST | LAST));
    assert_eq!(r.recv(&mut out, 1000), Some(90));
    assert_eq!(out[0], 7);
    // I due scartati sono stati riarmati.
    assert!(nic.inject(&[6; 70], FIRST | LAST));
    assert_eq!(r.recv(&mut out, 1000), Some(70));
}

#[test]
fn recv_too_big_for_buffer_is_dropped() {
    let (mut r, nic, _k) = start(0x4c0);
    let mut small = [0u8; 50];
    assert!(nic.inject(&[1; 100], FIRST | LAST));
    assert_eq!(r.recv(&mut small, 500), None);
}

#[test]
fn link_down_is_reported_not_fatal() {
    let (_k, mem) = region();
    let nic = Nic::new(0x4c0);
    {
        let mut s = nic.s();
        s.virt = mem.virt as usize;
        s.phys = mem.phys;
    }
    let mut r = Rtl::init(nic.clone(), mem, 0).unwrap();
    nic.s().link = false;
    assert!(!r.wait_link(50_000));
}
