//! Tablet virtio-input (virtio-mmio v2 e, con la scrivania, PCI; polling). Il decodificatore è quello di
//! `sim/src/virtio_input.rs`, incluso come sorgente condiviso. Nessun heap: code e buffer sono
//! statici, identità 1:1 con la RAM (MMU). Regole: docs/phone.md.

use crate::virtio_input::{decode, Decoder, ScreenMap, EV_SYN, SYN_REPORT, FRAME_OUT};
use crate::multitouch::Contact;
use core::arch::asm;
#[cfg(feature = "desk")]
use haiku_virtio::common;
use core::ptr::{addr_of, addr_of_mut, read_volatile as rv, write_volatile as wv};

const MAGIC: u32 = 0x7472_6976;
const DEV_INPUT: u32 = 18;
const QN: usize = 16;

const R_MAGIC: u64 = 0x000;
const R_VERSION: u64 = 0x004;
const R_DEVID: u64 = 0x008;
const R_DFEAT: u64 = 0x010;
const R_DFEATSEL: u64 = 0x014;
const R_DRVFEAT: u64 = 0x020;
const R_DRVFEATSEL: u64 = 0x024;
const R_QSEL: u64 = 0x030;
const R_QNUMMAX: u64 = 0x034;
const R_QNUM: u64 = 0x038;
const R_QREADY: u64 = 0x044;
const R_QNOTIFY: u64 = 0x050;
const R_STATUS: u64 = 0x070;
const R_QDESC: u64 = 0x080;
const R_QAVAIL: u64 = 0x090;
const R_QUSED: u64 = 0x0a0;
const R_CFG: u64 = 0x100;

const ST_DRIVER: u32 = 2;
const ST_DRIVER_OK: u32 = 4;
const ST_FEATURES_OK: u32 = 8;
const VIRTIO_F_VERSION_1: u32 = 1; // bit 32, nella parola di selezione 1
const CFG_ABS_INFO: u8 = 0x12;
const DESC_WRITE: u16 = 2;

#[repr(C)]
#[derive(Clone, Copy)]
struct Desc {
    addr: u64,
    len: u32,
    flags: u16,
    next: u16,
}

#[repr(C)]
struct Avail {
    flags: u16,
    idx: u16,
    ring: [u16; QN],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct UsedElem {
    id: u32,
    len: u32,
}

#[repr(C, align(4))]
struct Used {
    flags: u16,
    idx: u16,
    ring: [UsedElem; QN],
}

static mut DESC: [Desc; QN] = [Desc { addr: 0, len: 0, flags: 0, next: 0 }; QN];
static mut AVAIL: Avail = Avail { flags: 0, idx: 0, ring: [0; QN] };
static mut USED: Used = Used { flags: 0, idx: 0, ring: [UsedElem { id: 0, len: 0 }; QN] };
static mut BUFS: [[u8; 8]; QN] = [[0; 8]; QN];

fn r(base: u64, off: u64) -> u32 {
    unsafe { rv((base + off) as *const u32) }
}

fn w(base: u64, off: u64, v: u32) {
    unsafe { wv((base + off) as *mut u32, v) }
}

fn barrier() {
    unsafe { asm!("dsb sy") }
}

fn w64(base: u64, off: u64, v: u64) {
    w(base, off, v as u32);
    w(base, off + 4, (v >> 32) as u32);
}

/// I registri del dispositivo: agli indirizzi fissi (virtio-mmio v2) o su una scheda PCI.
#[derive(Clone, Copy)]
enum Regs {
    Mmio(u64),
    #[cfg(feature = "desk")]
    Pci { common: u64, bell: u64, step: u64, conf: u64 },
}

impl Regs {
    /// I dispositivi virtio-input della macchina.
    fn all() -> impl Iterator<Item = Regs> {
        let fixed = crate::board::get().virtio.iter().copied();
        let fixed = fixed.filter(|&b| r(b, R_MAGIC) == MAGIC && r(b, R_VERSION) == 2 && r(b, R_DEVID) == DEV_INPUT).map(Regs::Mmio);
        #[cfg(feature = "desk")]
        let fixed = {
            let mut v = alloc::vec::Vec::new();
            crate::pci::scan(|d| {
                let id = crate::pci::read(d.bus, d.dev, d.func, 0) >> 16;
                if d.vendor != haiku_virtio::VENDOR || id != 0x1040 + DEV_INPUT {
                    return;
                }
                let cmd = crate::pci::read(d.bus, d.dev, d.func, 4) & 0xFFFF;
                crate::pci::write(d.bus, d.dev, d.func, 4, cmd | 0b110); // memoria, DMA
                if let Some(haudio::virtio::Way::Pci { common, bell, step, conf }) = crate::sndpci::way(d) {
                    v.push(Regs::Pci { common: common as u64, bell: bell as u64, step: step as u64, conf: conf as u64 });
                }
            });
            fixed.chain(v)
        };
        fixed
    }

    fn status(self) -> u32 {
        match self {
            Regs::Mmio(b) => r(b, R_STATUS),
            #[cfg(feature = "desk")]
            Regs::Pci { common, .. } => unsafe { rv((common + common::STATUS as u64) as *const u8) as u32 },
        }
    }

    fn set_status(self, v: u32) {
        match self {
            Regs::Mmio(b) => w(b, R_STATUS, v),
            #[cfg(feature = "desk")]
            Regs::Pci { common, .. } => unsafe { wv((common + common::STATUS as u64) as *mut u8, v as u8) },
        }
    }

    /// Accetta solo `VERSION_1`; falso se il dispositivo non la offre.
    fn features(self) -> bool {
        let (base, df_select, df, gf_select, gf) = match self {
            Regs::Mmio(b) => (b, R_DFEATSEL, R_DFEAT, R_DRVFEATSEL, R_DRVFEAT),
            #[cfg(feature = "desk")]
            Regs::Pci { common, .. } => (common, common::DF_SELECT as u64, common::DF as u64, common::GF_SELECT as u64, common::GF as u64),
        };
        w(base, df_select, 1);
        if r(base, df) & VIRTIO_F_VERSION_1 == 0 {
            return false;
        }
        w(base, gf_select, 1);
        w(base, gf, VIRTIO_F_VERSION_1);
        w(base, gf_select, 0);
        w(base, gf, 0);
        true
    }

    /// Accende la coda 0 con gli anelli statici. Restituisce il suo campanello.
    fn queue(self) -> Option<u64> {
        let rings = [addr_of!(DESC) as u64, addr_of!(AVAIL) as u64, addr_of!(USED) as u64];
        match self {
            Regs::Mmio(b) => {
                w(b, R_QSEL, 0);
                if r(b, R_QNUMMAX) < QN as u32 {
                    return None;
                }
                w(b, R_QNUM, QN as u32);
                [R_QDESC, R_QAVAIL, R_QUSED].iter().zip(rings).for_each(|(o, a)| w64(b, *o, a));
                w(b, R_QREADY, 1);
                Some(b + R_QNOTIFY)
            }
            #[cfg(feature = "desk")]
            // SAFETY: registri a 16 bit della configurazione comune, dentro la finestra di `way`.
            Regs::Pci { common: c, bell, step, .. } => unsafe {
                let at = |o: usize| (c + o as u64) as *mut u16;
                wv(at(common::Q_SELECT), 0);
                if (rv(at(common::Q_SIZE)) as usize) < QN {
                    return None;
                }
                wv(at(common::Q_SIZE), QN as u16);
                [common::Q_DESC, common::Q_DRIVER, common::Q_DEVICE].iter().zip(rings).for_each(|(o, a)| w64(c, *o as u64, a));
                let bell = bell + rv(at(common::Q_NOTIFY_OFF)) as u64 * step;
                wv(at(common::Q_ENABLE), 1);
                Some(bell)
            },
        }
    }

    fn conf(self) -> u64 {
        match self {
            Regs::Mmio(b) => b + R_CFG,
            #[cfg(feature = "desk")]
            Regs::Pci { conf, .. } => conf,
        }
    }
}

/// Avverte il dispositivo che la coda 0 ha posti nuovi: a 32 bit in virtio-mmio, a 16 sul PCI.
fn ring(d: Regs, bell: u64) {
    barrier();
    match d {
        Regs::Mmio(_) => w(bell, 0, 0),
        #[cfg(feature = "desk")]
        // SAFETY: registro di avviso trovato da `queue`.
        Regs::Pci { .. } => unsafe { wv(bell as *mut u16, 0) },
    }
}

pub struct VInput {
    regs: Regs,
    bell: u64,
    avail_idx: u16,
    used_seen: u16,
    dec: Decoder,
}

/// Cerca un tablet virtio-input e lo avvia. `width`×`height`: schermo a cui scalare il tocco.
pub fn init(width: u32, height: u32) -> Option<VInput> {
    Regs::all().find_map(|d| {
        let t = start(d, width, height);
        if t.is_none() {
            d.set_status(0); // tastiera, mouse o altro: si lascia spento
        }
        t
    })
}

fn start(d: Regs, width: u32, height: u32) -> Option<VInput> {
    d.set_status(0);
    d.set_status(1 | ST_DRIVER); // ACK | DRIVER
    if !d.features() {
        return None;
    }
    d.set_status(1 | ST_DRIVER | ST_FEATURES_OK);
    if d.status() & ST_FEATURES_OK == 0 {
        return None;
    }
    let max_x = abs_max(d.conf(), 0);
    let max_y = abs_max(d.conf(), 1);
    if max_x == 0 || max_y == 0 {
        return None;
    }
    unsafe {
        for i in 0..QN {
            let buf = addr_of_mut!(BUFS[i]) as u64;
            wv(addr_of_mut!(DESC[i]), Desc { addr: buf, len: 8, flags: DESC_WRITE, next: 0 });
            wv(addr_of_mut!((*addr_of_mut!(AVAIL)).ring[i]), i as u16);
        }
        wv(addr_of_mut!((*addr_of_mut!(AVAIL)).idx), QN as u16);
    }
    let bell = d.queue()?;
    d.set_status(1 | ST_DRIVER | ST_FEATURES_OK | ST_DRIVER_OK);
    ring(d, bell);
    Some(VInput {
        regs: d,
        bell,
        avail_idx: QN as u16,
        used_seen: 0,
        dec: Decoder::new(ScreenMap { width, height, max_x, max_y }),
    })
}

/// Massimo del dispositivo su un asse (0 = X, 1 = Y), dalla configurazione virtio-input. Zero se
/// l'asse non c'è.
fn abs_max(conf: u64, axis: u8) -> u32 {
    unsafe {
        wv(conf as *mut u8, CFG_ABS_INFO);
        wv((conf + 1) as *mut u8, axis);
        barrier();
        if rv((conf + 2) as *const u8) == 0 {
            return 0;
        }
        // struct virtio_input_absinfo: min, max, fuzz, flat, res (u32 ciascuno) a offset 8.
        rv((conf + 8 + 4) as *const u32)
    }
}

impl VInput {
    /// Legge gli eventi completati, li decodifica e stampa i contatti di tocco. Ritorna quanti eventi.
    pub fn poll(&mut self, on: &mut dyn FnMut(&Contact)) -> usize {
        barrier();
        let mut n = 0;
        loop {
            let used_idx = unsafe { rv(addr_of!(USED.idx)) };
            if self.used_seen == used_idx {
                break;
            }
            let e = unsafe { rv(addr_of!(USED.ring[self.used_seen as usize % QN])) };
            let id = e.id as usize % QN;
            let raw = unsafe { rv(addr_of!(BUFS[id])) };
            let ev = decode(&raw);
            n += 1;
            if ev.ty == EV_SYN && ev.code == SYN_REPORT {
                let mut out = [Contact::Up { id: 0, at: 0 }; FRAME_OUT];
                let k = self.dec.sync(0, &mut out);
                for c in &out[..k] {
                    report(c);
                    on(c);
                }
            } else {
                self.dec.push(ev);
            }
            // Il buffer torna disponibile al dispositivo.
            unsafe {
                let slot = self.avail_idx as usize % QN;
                wv(addr_of_mut!((*addr_of_mut!(AVAIL)).ring[slot]), id as u16);
            }
            self.avail_idx = self.avail_idx.wrapping_add(1);
            unsafe { wv(addr_of_mut!((*addr_of_mut!(AVAIL)).idx), self.avail_idx) };
            self.used_seen = self.used_seen.wrapping_add(1);
        }
        if n > 0 {
            ring(self.regs, self.bell);
        }
        n
    }
}

fn report(c: &Contact) {
    match *c {
        Contact::Down { id, x, y, .. } => say("[touch] down", id, x, y),
        Contact::Move { id, x, y, .. } => say("[touch] move", id, x, y),
        Contact::Up { id, .. } => say("[touch] up", id, 0, 0),
    }
}

fn say(what: &str, id: u8, x: i32, y: i32) {
    crate::puts(what);
    crate::puts(" ");
    crate::put_dec(id as u64);
    crate::puts(" ");
    crate::put_dec(x.max(0) as u64);
    crate::puts(" ");
    crate::put_dec(y.max(0) as u64);
    crate::puts("\n");
}
