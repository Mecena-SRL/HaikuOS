//! Driver virtio-net (docs/rete-aggiornamenti.md): code RX (0) e TX (1), polling con budget.
//! Registri qui, framing nel crate `haiku-virtio` (net), IP/DHCP nel crate `haiku-net` (smoltcp).
//! Al boot fa DHCP da solo e stampa il contratto di rete: prova che i frame escono e tornano.
//! Solo QEMU (virtio è virtuale): hardware vero non esiste per questo driver.
use core::ptr::{read_volatile, write_volatile};

use haiku_virtio::net::{self, F_MAC, FRAME_MAX};
use haiku_virtio::{common as cc, negotiate, status as st, Caps, Error, Mem, Queue, Seg};

use crate::blkdev::{window, Dma};
use crate::console::puts;
use crate::{pci, timer};

/// ID PCI di virtio-net: 0x1000 transizionale (default di QEMU), 0x1041 moderno.
/// Voci per coda (QEMU ne offre 256: bastano poche).
const QN: usize = 16;
/// Buffer per voce RX: un frame più l'intestazione, arrotondato a 2 KB.
const BUF: usize = 2048;
const RX: u16 = 0;
const TX: u16 = 1;

/// Indirizzo fisico = virtuale (mappa identità): accessi volatili.
struct Phys;
impl Mem for Phys {
    fn r16(&self, a: u64) -> u16 {
        unsafe { read_volatile(a as *const u16) }
    }
    fn r32(&self, a: u64) -> u32 {
        unsafe { read_volatile(a as *const u32) }
    }
    fn w16(&mut self, a: u64, v: u16) {
        unsafe { write_volatile(a as *mut u16, v) }
    }
    fn w32(&mut self, a: u64, v: u32) {
        unsafe { write_volatile(a as *mut u32, v) }
    }
    fn w64(&mut self, a: u64, v: u64) {
        unsafe { write_volatile(a as *mut u64, v) }
    }
}

#[derive(Clone, Copy)]
struct Regs(usize);

impl Regs {
    fn r8(self, o: usize) -> u8 {
        unsafe { read_volatile((self.0 + o) as *const u8) }
    }
    fn w8(self, o: usize, v: u8) {
        unsafe { write_volatile((self.0 + o) as *mut u8, v) }
    }
    fn r16(self, o: usize) -> u16 {
        unsafe { read_volatile((self.0 + o) as *const u16) }
    }
    fn w16(self, o: usize, v: u16) {
        unsafe { write_volatile((self.0 + o) as *mut u16, v) }
    }
    fn r32(self, o: usize) -> u32 {
        unsafe { read_volatile((self.0 + o) as *const u32) }
    }
    fn w32(self, o: usize, v: u32) {
        unsafe { write_volatile((self.0 + o) as *mut u32, v) }
    }
    fn w64(self, o: usize, v: u64) {
        self.w32(o, v as u32);
        self.w32(o + 4, (v >> 32) as u32);
    }
}

/// Una coda con i suoi buffer: `addr[head]` è il buffer della catena che inizia in `head`.
struct Ring {
    q: Queue<QN>,
    _mem: Dma,
    bell: usize,
    addr: [u64; QN],
}

pub struct Net {
    rx: Ring,
    tx: Ring,
    _data: Dma,
    pub mac: [u8; 6],
    /// Voce 0 della tabella MSI-X (interrupt della coda RX), se la scheda la offre.
    msix: Option<usize>,
    rid: u16,
}

/// Capacità MSI-X (PCI id 0x11) nella configurazione: indirizzo della tabella, già mappato.
fn msix_table(d: pci::Dev, cfg: &[u8; 256]) -> Option<(u8, usize)> {
    let mut p = cfg[0x34] as usize & 0xFC;
    for _ in 0..48 {
        if p < 0x40 {
            return None;
        }
        if cfg[p] == 0x11 {
            let t = u32::from_le_bytes(cfg[p + 4..p + 8].try_into().ok()?);
            let a = bar(d, (t & 7) as u8) + (t & !7) as u64;
            return Some((p as u8, window(a, 16)?));
        }
        p = cfg[p + 1] as usize & 0xFC;
    }
    None
}

/// Indirizzo fisico di una BAR di memoria (32 o 64 bit).
fn bar(d: pci::Dev, n: u8) -> u64 {
    let reg = 0x10 + 4 * n;
    let lo = pci::read(d.bus, d.dev, d.func, reg);
    let hi = if lo & 0x6 == 0x4 { pci::read(d.bus, d.dev, d.func, reg + 4) } else { 0 };
    (hi as u64) << 32 | (lo & 0xFFFF_FFF0) as u64
}

/// Imposta la coda `sel`, la crea con `QN` voci e la attiva. Restituisce l'anello.
fn setup_queue(r: Regs, sel: u16, notify: usize, caps: &Caps) -> Result<Ring, Error> {
    r.w16(cc::Q_SELECT, sel);
    let size = r.r16(cc::Q_SIZE).min(QN as u16);
    let mem = Dma::new(0).ok_or(Error::QueueSize)?;
    let q = Queue::<QN>::new(size, mem.phys, &mut Phys)?;
    r.w16(cc::Q_SIZE, size);
    r.w16(cc::Q_MSIX, 0xFFFF);
    let (de, av, us) = q.addrs();
    r.w64(cc::Q_DESC, de);
    r.w64(cc::Q_DRIVER, av);
    r.w64(cc::Q_DEVICE, us);
    let bell = notify + (caps.notify_at(r.r16(cc::Q_NOTIFY_OFF)) - caps.notify.offset) as usize;
    r.w16(cc::Q_ENABLE, 1);
    Ok(Ring { q, _mem: mem, bell, addr: [0; QN] })
}

impl Net {
    fn probe() -> Result<Net, Error> {
        let mut found = None;
        pci::scan(|d| {
            if d.vendor == haiku_virtio::VENDOR && matches!(pci::read(d.bus, d.dev, d.func, 0) >> 16, 0x1000 | 0x1041) {
                found.get_or_insert(d);
            }
        });
        let d = found.ok_or(Error::NoCaps)?;
        let mut cfg = [0u8; 256];
        for (i, w) in cfg.chunks_exact_mut(4).enumerate() {
            w.copy_from_slice(&pci::read(d.bus, d.dev, d.func, 4 * i as u8).to_le_bytes());
        }
        let caps = Caps::parse(&cfg)?;
        let at = |c: haiku_virtio::Cap, len: u64| {
            let a = if c.bar < 6 { bar(d, c.bar) } else { 0 };
            if a == 0 { None } else { window(a + c.offset as u64, len) }
        };
        let common = at(caps.common, 0x38).ok_or(Error::NoCaps)?;
        let notify = at(caps.notify, caps.notify.length as u64).ok_or(Error::NoCaps)?;
        let dev_cfg = caps.device.and_then(|c| at(c, 6)).ok_or(Error::NoCaps)?;
        pci::write(d.bus, d.dev, d.func, 0x04, pci::read(d.bus, d.dev, d.func, 0x04) & 0xFFFF | 0x6);
        let r = Regs(common);
        r.w8(cc::STATUS, 0);
        if !crate::blkdev::wait_until(200_000, || r.r8(cc::STATUS) == 0) {
            return Err(Error::Timeout);
        }
        r.w8(cc::STATUS, st::ACK | st::DRIVER);
        let feat = |sel: u32| {
            r.w32(cc::DF_SELECT, sel);
            r.r32(cc::DF) as u64
        };
        let ok = negotiate(feat(0) | feat(1) << 32, F_MAC).inspect_err(|_| r.w8(cc::STATUS, st::FAILED))?;
        if ok & F_MAC == 0 {
            r.w8(cc::STATUS, st::FAILED);
            return Err(Error::Features);
        }
        for sel in 0..2 {
            r.w32(cc::GF_SELECT, sel);
            r.w32(cc::GF, (ok >> (32 * sel)) as u32);
        }
        r.w8(cc::STATUS, st::ACK | st::DRIVER | st::FEATURES_OK);
        if r.r8(cc::STATUS) & st::FEATURES_OK == 0 {
            r.w8(cc::STATUS, st::FAILED);
            return Err(Error::Features);
        }
        let mut mac = [0u8; 6];
        for (i, b) in mac.iter_mut().enumerate() {
            *b = unsafe { read_volatile((dev_cfg + i) as *const u8) };
        }
        // MSI-X attivo con la voce 0 mascherata: la coda RX la usa, il core di rete la indirizza
        // a sé (`route_irq`). Nessun interrupt per i cambi di configurazione.
        let msix = msix_table(d, &cfg).map(|(cap, table)| {
            unsafe { write_volatile((table + 12) as *mut u32, 1) };
            let ctl = pci::read(d.bus, d.dev, d.func, cap);
            pci::write(d.bus, d.dev, d.func, cap, ctl | 1 << 31);
            r.w16(0x10, 0xFFFF);
            table
        });
        let rx = setup_queue(r, RX, notify, &caps)?;
        let msix = msix.filter(|_| {
            r.w16(cc::Q_SELECT, RX);
            r.w16(cc::Q_MSIX, 0);
            r.r16(cc::Q_MSIX) == 0
        });
        if msix.is_some() {
            // La coda RX deve chiedere interrupt: via il flag "nessun interrupt" del driver.
            Phys.w16(rx.q.addrs().1, 0);
        }
        let tx = setup_queue(r, TX, notify, &caps)?;
        r.w8(cc::STATUS, st::ACK | st::DRIVER | st::FEATURES_OK | st::DRIVER_OK);
        // Buffer: QN voci RX da BUF byte, poi il buffer TX (64 KB in tutto).
        let data = Dma::new(4).ok_or(Error::QueueSize)?;
        let mut n = Net { rx, tx, _data: data, mac, msix, rid: (d.bus as u16) << 8 | (d.dev as u16) << 3 | d.func as u16 };
        let base = n._data.phys;
        for i in 0..QN {
            n.rx_push(base + (i * BUF) as u64)?;
        }
        Ok(n)
    }

    fn rx_push(&mut self, addr: u64) -> Result<(), Error> {
        let segs = [Seg { addr, len: BUF as u32, write: true }];
        let head = self.rx.q.push(&mut Phys, &segs)?;
        self.rx.addr[head as usize] = addr;
        unsafe { write_volatile(self.rx.bell as *mut u16, 0) };
        Ok(())
    }

    /// Manda un frame Ethernet e attende che il dispositivo lo restituisca (polling).
    pub fn send(&mut self, frame: &[u8]) -> Result<(), Error> {
        let buf = self.tx_buf();
        let n = net::encode_tx(frame, buf).ok_or(Error::QueueSize)?;
        let addr = self.tx_addr();
        let head = self.tx.q.push(&mut Phys, &[Seg { addr, len: n as u32, write: false }])?;
        self.tx.addr[head as usize] = addr;
        unsafe { write_volatile(self.tx.bell as *mut u16, 1) };
        let end = timer::now_us() + 200_000;
        while self.tx.q.pop(&Phys)?.is_none() {
            if timer::now_us() > end {
                return Err(Error::Timeout);
            }
            core::hint::spin_loop();
        }
        Ok(())
    }

    /// Primo frame ricevuto entro `us` µs; copiato in `out`. `None` se scade il tempo.
    pub fn recv(&mut self, out: &mut [u8; FRAME_MAX], us: u64) -> Option<usize> {
        let end = timer::now_us() + us;
        loop {
            if let Ok(Some((head, written))) = self.rx.q.pop(&Phys) {
                let addr = self.rx.addr[head as usize];
                let raw = unsafe { core::slice::from_raw_parts(addr as *const u8, (written as usize).min(BUF)) };
                let n = net::decode_rx(raw).map(|f| {
                    out[..f.len()].copy_from_slice(f);
                    f.len()
                });
                let _ = self.rx_push(addr);
                if let Some(n) = n {
                    return Some(n);
                }
            }
            if timer::now_us() > end {
                return None;
            }
            core::hint::spin_loop();
        }
    }

    /// Manda l'interrupt della coda RX al core con ID APIC `apic`, vettore `vec`. Falso senza MSI-X.
    pub fn route_irq(&mut self, apic: u32, vec: u8) -> bool {
        let Some(t) = self.msix else { return false };
        let (addr, data) = crate::iommu::msi(self.rid, apic as u8, vec);
        // SAFETY: tabella MSI-X mappata (msix_table); voce 0: indirizzo, dati, controllo.
        unsafe {
            write_volatile((t + 12) as *mut u32, 1); // mascherata mentre cambia
            write_volatile(t as *mut u32, addr as u32);
            write_volatile((t + 4) as *mut u32, (addr >> 32) as u32);
            write_volatile((t + 8) as *mut u32, data);
            write_volatile((t + 12) as *mut u32, 0);
        }
        true
    }

    fn tx_addr(&self) -> u64 {
        self._data.phys + (QN * BUF) as u64
    }
    fn tx_buf(&mut self) -> &mut [u8] {
        unsafe { core::slice::from_raw_parts_mut(self.tx_addr() as *mut u8, BUF) }
    }
}

/// Avvio del dispositivo virtio-net, se c'è. DHCP e registro in `nic.rs`.
pub fn probe() -> Option<Net> {
    match Net::probe() {
        Ok(n) => Some(n),
        Err(Error::NoCaps) => None,
        Err(e) => {
            puts("[vnet] avvio: ");
            puts(match e {
                Error::Timeout => "timeout",
                Error::Features => "feature",
                _ => "errore",
            });
            puts("\n");
            None
        }
    }
}
