//! virtio-gpu (docs/virtio-gpu.md): microkernel di risorsa `gpu-virtio`. Qui solo il trasporto PCI;
//! il driver è `haiku_gpudrv::virtio`, e da lì in poi è una scheda come le altre (`gpus.rs`).

use core::ptr::{read_volatile, write_volatile};

use haiku_gpu::host::{Dma, Host};
use haiku_gpudrv::virtio::{Link, Phys, VirtioGpu, QN};
use haiku_mk::{Kind, Manifest};
use haiku_virtio::{common as cc, gpu::F_VIRGL, negotiate, status as st, Cap, Caps, Error, Queue};

use crate::blkdev::{reach, wait_until};
use crate::gpus::{self, Kern};
use crate::pci;

/// Coda (4 KB) e otto invii in volo (32 KB l'uno), presi all'avvio.
pub const MANIFEST: Manifest = Manifest {
    name: "gpu-virtio",
    kind: Kind::Gpu,
    archs: &[haiku_mk::Arch::X86_64],
    required: false,
    bytes: 260 << 10,
    queue_depth: QN,
    deps: &[Kind::Memory],
};

/// Registri della struttura comune.
struct Regs(usize);

impl Regs {
    fn r8(&self, o: usize) -> u8 {
        unsafe { read_volatile((self.0 + o) as *const u8) }
    }
    fn w8(&self, o: usize, v: u8) {
        unsafe { write_volatile((self.0 + o) as *mut u8, v) }
    }
    fn r16(&self, o: usize) -> u16 {
        unsafe { read_volatile((self.0 + o) as *const u16) }
    }
    fn w16(&self, o: usize, v: u16) {
        unsafe { write_volatile((self.0 + o) as *mut u16, v) }
    }
    fn r32(&self, o: usize) -> u32 {
        unsafe { read_volatile((self.0 + o) as *const u32) }
    }
    fn w32(&self, o: usize, v: u32) {
        unsafe { write_volatile((self.0 + o) as *mut u32, v) }
    }
    fn w64(&self, o: usize, v: u64) {
        self.w32(o, v as u32);
        self.w32(o + 4, (v >> 32) as u32);
    }
}

struct Wire {
    regs: Regs,
    bell: usize,
}

impl Link for Wire {
    fn ring(&mut self) {
        unsafe { write_volatile(self.bell as *mut u16, 0) }
    }
    fn stop(&mut self) {
        self.regs.w8(cc::STATUS, 0)
    }
}

/// Indirizzo fisico di una BAR di memoria (32 o 64 bit).
fn bar(d: pci::Dev, n: u8) -> u64 {
    let reg = 0x10 + 4 * n;
    let lo = pci::read(d.bus, d.dev, d.func, reg);
    let hi = if lo & 0x6 == 0x4 { pci::read(d.bus, d.dev, d.func, reg + 4) } else { 0 };
    (hi as u64) << 32 | (lo & 0xFFFF_FFF0) as u64
}

/// Negozia e accende la coda dei comandi. Vero = l'host offre il 3D virgl.
fn start(d: pci::Dev) -> Result<(Wire, Queue<QN>, Dma, bool), Error> {
    let mut cfg = [0u8; 256];
    for (i, w) in cfg.chunks_exact_mut(4).enumerate() {
        w.copy_from_slice(&pci::read(d.bus, d.dev, d.func, 4 * i as u8).to_le_bytes());
    }
    let caps = Caps::parse(&cfg)?;
    let at = |c: Cap, len: u64| {
        let a = bar(d, c.bar) + c.offset as u64;
        (c.bar < 6 && a > c.offset as u64 && reach(a, len)).then_some(a as usize).ok_or(Error::NoCaps)
    };
    let r = Regs(at(caps.common, 0x38)?);
    let notify = at(caps.notify, caps.notify.length as u64)?;
    // Memoria e bus master accesi.
    pci::write(d.bus, d.dev, d.func, 0x04, pci::read(d.bus, d.dev, d.func, 0x04) & 0xFFFF | 0x6);
    r.w8(cc::STATUS, 0);
    if !wait_until(200_000, || r.r8(cc::STATUS) == 0) {
        return Err(Error::Timeout);
    }
    r.w8(cc::STATUS, st::ACK | st::DRIVER);
    let feat = |sel: u32| {
        r.w32(cc::DF_SELECT, sel);
        r.r32(cc::DF) as u64
    };
    let ok = negotiate(feat(0) | feat(1) << 32, F_VIRGL).inspect_err(|_| r.w8(cc::STATUS, st::FAILED))?;
    for sel in 0..2 {
        r.w32(cc::GF_SELECT, sel);
        r.w32(cc::GF, (ok >> (32 * sel)) as u32);
    }
    r.w8(cc::STATUS, st::ACK | st::DRIVER | st::FEATURES_OK);
    if r.r8(cc::STATUS) & st::FEATURES_OK == 0 {
        r.w8(cc::STATUS, st::FAILED);
        return Err(Error::Features);
    }
    r.w16(cc::Q_SELECT, 0);
    let size = r.r16(cc::Q_SIZE).min(QN as u16);
    let ring = Kern.dma(4096).ok_or(Error::QueueSize)?;
    let q = Queue::<QN>::new(size, ring.bus, &mut Phys)?;
    r.w16(cc::Q_SIZE, size);
    r.w16(cc::Q_MSIX, 0xFFFF);
    let (de, av, us) = q.addrs();
    r.w64(cc::Q_DESC, de);
    r.w64(cc::Q_DRIVER, av);
    r.w64(cc::Q_DEVICE, us);
    let bell = notify + (caps.notify_at(r.r16(cc::Q_NOTIFY_OFF)) - caps.notify.offset) as usize;
    r.w16(cc::Q_ENABLE, 1);
    r.w8(cc::STATUS, st::ACK | st::DRIVER | st::FEATURES_OK | st::DRIVER_OK);
    Ok((Wire { regs: r, bell }, q, ring, ok & F_VIRGL != 0))
}

/// Attivazione del microkernel: trova i dispositivi, li accende e li consegna a `gpus`.
pub fn init() -> bool {
    let mut found = alloc::vec::Vec::new();
    pci::scan(|d| {
        if d.vendor == haiku_virtio::VENDOR && pci::read(d.bus, d.dev, d.func, 0) >> 16 == haiku_virtio::DEV_GPU as u32 {
            found.push(d);
        }
    });
    for d in found {
        let made = start(d).map_err(|e| alloc::format!("{e:?}")).and_then(|(wire, q, ring, three)| {
            VirtioGpu::new(Kern, wire, &gpus::LINES, q, ring, three).map_err(|e| alloc::format!("{e:?}"))
        });
        match made {
            Ok(g) => gpus::add(alloc::boxed::Box::new(g)),
            Err(e) => kprintln!(&alloc::format!("[vgpu] avvio: errore {e}")),
        }
    }
    gpus::ready()
}
