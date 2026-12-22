//! Realtek RTL8111/8168 (famiglie G e H): sottile strato sul crate `haiku-rtl8169`, che ha la
//! sequenza di avvio e gli anelli. Qui ci sono solo la BAR, la regione DMA e i registri in MMIO.
//! Polling, niente interrupt. Provato solo con il modello software del crate (QEMU non emula la
//! RTL8168): su scheda vera **da verificare**. docs/driver-sources.md.
use core::ptr::{read_volatile, write_volatile};

use haiku_net::MTU as FRAME_MAX;
use haiku_rtl8169::{Error, Hw, Mem, Rtl, REGION};

use crate::blkdev::{window, Dma};
use crate::console::puts;
use crate::{pci, timer};

/// Vendor Realtek e ID della RTL8111/8168/8411 PCIe.
const VENDOR: u16 = 0x10EC;
const IDS: &[u16] = &[0x8168];

struct Mmio(usize);

impl Hw for Mmio {
    fn r8(&mut self, o: usize) -> u8 {
        unsafe { read_volatile((self.0 + o) as *const u8) }
    }
    fn r16(&mut self, o: usize) -> u16 {
        unsafe { read_volatile((self.0 + o) as *const u16) }
    }
    fn r32(&mut self, o: usize) -> u32 {
        unsafe { read_volatile((self.0 + o) as *const u32) }
    }
    fn w8(&mut self, o: usize, v: u8) {
        unsafe { write_volatile((self.0 + o) as *mut u8, v) }
    }
    fn w16(&mut self, o: usize, v: u16) {
        unsafe { write_volatile((self.0 + o) as *mut u16, v) }
    }
    fn w32(&mut self, o: usize, v: u32) {
        unsafe { write_volatile((self.0 + o) as *mut u32, v) }
    }
    fn delay_us(&mut self, us: u32) {
        let end = timer::now_us() + us as u64;
        while timer::now_us() < end {
            core::hint::spin_loop();
        }
    }
    fn now_us(&mut self) -> u64 {
        timer::now_us()
    }
}

pub struct R8169 {
    rtl: Rtl<Mmio>,
    _mem: Dma,
    pub mac: [u8; 6],
}

impl R8169 {
    pub fn send(&mut self, frame: &[u8]) -> bool {
        self.rtl.send(frame)
    }

    pub fn recv(&mut self, out: &mut [u8; FRAME_MAX], us: u64) -> Option<usize> {
        self.rtl.recv(out, us)
    }
}

/// Prima BAR di memoria (la scheda ha una BAR di I/O e una di memoria a 64 bit).
fn mem_bar(d: pci::Dev) -> Option<u64> {
    let mut i = 0;
    while i < 6 {
        let off = 0x10 + 4 * i as u8;
        let lo = pci::read(d.bus, d.dev, d.func, off);
        let wide = lo & 1 == 0 && lo & 0x6 == 0x4;
        if lo & 1 == 0 && lo & 0xFFFF_FFF0 != 0 {
            let hi = if wide { pci::read(d.bus, d.dev, d.func, off + 4) } else { 0 };
            return Some((hi as u64) << 32 | (lo & 0xFFFF_FFF0) as u64);
        }
        i += if wide { 2 } else { 1 };
    }
    None
}

/// Cerca la prima RTL8168 e la avvia.
pub fn probe() -> Option<R8169> {
    let mut found = None;
    pci::scan(|d| {
        let id = (pci::read(d.bus, d.dev, d.func, 0) >> 16) as u16;
        if d.vendor == VENDOR && IDS.contains(&id) {
            found.get_or_insert(d);
        }
    });
    let d = found?;
    let base = mem_bar(d)?;
    let Some(at) = window(base, 0x1000) else {
        puts("[r8169] BAR di memoria fuori dalla mappa: non avviato\n");
        return None;
    };
    // Bus master e memoria accesi.
    pci::write(d.bus, d.dev, d.func, 0x04, pci::read(d.bus, d.dev, d.func, 0x04) & 0xFFFF | 0x6);
    let mut mem = Dma::new(6)?;
    debug_assert!(mem.len() >= REGION);
    let m = Mem { virt: mem.bytes().as_mut_ptr(), phys: mem.phys };
    match Rtl::init(Mmio(at), m, d.func as u32) {
        Ok(mut rtl) => {
            let mac = rtl.mac;
            if !rtl.wait_link(3_000_000) {
                puts("[r8169] link giù: continuo\n");
            }
            Some(R8169 { rtl, _mem: mem, mac })
        }
        Err(Error::UnsupportedChip(xid)) => {
            puts("[r8169] XID 0x");
            put_hex(xid as u32);
            puts(": non è una RTL8168g/gu/h, passa al driver generico\n");
            None
        }
        Err(e) => {
            puts("[r8169] avvio fallito: ");
            puts(match e {
                Error::ResetTimeout => "reset",
                Error::IndirectTimeout(_) => "registro indiretto",
                Error::Misaligned => "DMA non allineato",
                Error::UnsupportedChip(_) => "chip",
            });
            puts("\n");
            None
        }
    }
}

fn put_hex(v: u32) {
    const H: &[u8; 16] = b"0123456789abcdef";
    let mut started = false;
    for sh in (0..8).rev() {
        let n = ((v >> (4 * sh)) & 0xF) as usize;
        if n != 0 || started || sh == 0 {
            started = true;
            puts(core::str::from_utf8(&[H[n]]).unwrap_or("?"));
        }
    }
}
