//! Driver virtio-net (docs/rete-aggiornamenti.md): code RX (0) e TX (1), polling con budget.
//! Registri qui, framing nel crate `haiku-virtio` (net), DHCP nel crate `haiku-dhcp`.
//! Al boot fa DHCP da solo e stampa il contratto di rete: prova che i frame escono e tornano.
//! Solo QEMU (virtio è virtuale): hardware vero non esiste per questo driver.
use core::ptr::{read_volatile, write_volatile};

use haiku_dhcp::Lease;
use haiku_virtio::net::{self, F_MAC, FRAME_MAX};
use haiku_netstack::Host;
use haiku_virtio::{common as cc, negotiate, status as st, Caps, Error, Mem, Queue, Seg};

use crate::blkdev::{mapped, Dma};
use crate::console::{put_dec, puts};
use crate::{pci, timer};

/// ID PCI di virtio-net: 0x1000 transizionale (default di QEMU), 0x1041 moderno.
/// Voci per coda (QEMU ne offre 256: bastano poche).
const QN: usize = 16;
/// Buffer per voce RX: un frame più l'intestazione, arrotondato a 2 KB.
const BUF: usize = 2048;
const RX: u16 = 0;
const TX: u16 = 1;
/// Attesa di DHCP in µs (polling).
const DHCP_US: u64 = 5_000_000;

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
    lease: Option<Lease>,
}

static mut NET: Option<Net> = None;

/// Indirizzo fisico di una BAR di memoria (32 o 64 bit).
fn bar(d: pci::Dev, n: u8) -> u64 {
    let reg = 0x10 + 4 * n;
    let lo = pci::read(0, d.dev, d.func, reg);
    let hi = if lo & 0x6 == 0x4 { pci::read(0, d.dev, d.func, reg + 4) } else { 0 };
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
            if d.vendor == haiku_virtio::VENDOR && matches!(pci::read(0, d.dev, d.func, 0) >> 16, 0x1000 | 0x1041) {
                found.get_or_insert(d);
            }
        });
        let d = found.ok_or(Error::NoCaps)?;
        let mut cfg = [0u8; 256];
        for (i, w) in cfg.chunks_exact_mut(4).enumerate() {
            w.copy_from_slice(&pci::read(0, d.dev, d.func, 4 * i as u8).to_le_bytes());
        }
        let caps = Caps::parse(&cfg)?;
        let at = |c: haiku_virtio::Cap, len: u64| {
            let a = bar(d, c.bar) + c.offset as u64;
            (c.bar < 6 && a > c.offset as u64 && mapped(a, len)).then_some(a as usize)
        };
        let common = at(caps.common, 0x38).ok_or(Error::NoCaps)?;
        let notify = at(caps.notify, caps.notify.length as u64).ok_or(Error::NoCaps)?;
        let dev_cfg = caps.device.and_then(|c| at(c, 6)).ok_or(Error::NoCaps)?;
        pci::write(d.dev, d.func, 0x04, pci::read(0, d.dev, d.func, 0x04) & 0xFFFF | 0x6);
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
        let rx = setup_queue(r, RX, notify, &caps)?;
        let tx = setup_queue(r, TX, notify, &caps)?;
        r.w8(cc::STATUS, st::ACK | st::DRIVER | st::FEATURES_OK | st::DRIVER_OK);
        // Buffer: QN voci RX da BUF byte, poi il buffer TX (64 KB in tutto).
        let data = Dma::new(4).ok_or(Error::QueueSize)?;
        let mut n = Net { rx, tx, _data: data, mac, lease: None };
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
                let raw = unsafe { core::slice::from_raw_parts(addr as *const u8, written as usize) };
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

    fn tx_addr(&self) -> u64 {
        self._data.phys + (QN * BUF) as u64
    }
    fn tx_buf(&mut self) -> &mut [u8] {
        unsafe { core::slice::from_raw_parts_mut(self.tx_addr() as *mut u8, BUF) }
    }
}

/// Avvio: probe, DHCP, stampa. `true` se il driver è pronto.
pub fn init() -> bool {
    let mut n = match Net::probe() {
        Ok(n) => n,
        Err(Error::NoCaps) => {
            puts("[vnet] nessun dispositivo o capability mancanti\n");
            return false;
        }
        Err(e) => {
            puts("[vnet] avvio: ");
            puts(match e {
                Error::Timeout => "timeout",
                Error::Features => "feature",
                _ => "errore",
            });
            puts("\n");
            return false;
        }
    };
    puts("[ok] virtio-net: MAC ");
    for (i, b) in n.mac.iter().enumerate() {
        if i > 0 {
            puts(":");
        }
        put_hex(*b);
    }
    puts("\n");
    match dhcp(&mut n) {
        Some(l) => {
            puts("[ok] DHCP: ip ");
            put_ip(l.ip);
            puts(" router ");
            put_ip(l.router);
            puts(" dns ");
            put_ip(l.dns);
            puts("\n");
            n.lease = Some(l);
            unsafe { *core::ptr::addr_of_mut!(NET) = Some(n) };
            true
        }
        None => {
            puts("[vnet] DHCP: nessuna risposta\n");
            false
        }
    }
}

fn dhcp(n: &mut Net) -> Option<haiku_dhcp::Lease> {
    let xid = 0x4841_4B55;
    let mut f = [0u8; haiku_dhcp::FRAME_LEN];
    let len = haiku_dhcp::discover(&n.mac, xid, &mut f)?;
    n.send(&f[..len]).ok()?;
    let mut rx = [0u8; FRAME_MAX];
    let end = timer::now_us() + DHCP_US;
    let mut lease = None;
    while timer::now_us() < end {
        let Some(k) = n.recv(&mut rx, 500_000) else { continue };
        if let Some((haiku_dhcp::Kind::Offer, l)) = haiku_dhcp::parse(&rx[..k], xid) {
            let len = haiku_dhcp::request(&n.mac, xid, &l, &mut f)?;
            n.send(&f[..len]).ok()?;
            lease = Some(l);
            break;
        }
    }
    let l = lease?;
    while timer::now_us() < end {
        let Some(k) = n.recv(&mut rx, 500_000) else { continue };
        if let Some((haiku_dhcp::Kind::Ack, a)) = haiku_dhcp::parse(&rx[..k], xid) {
            return Some(a);
        }
    }
    Some(l)
}

/// Accesso al driver dopo l'avvio: `None` se non è partito o non ha un indirizzo.
pub fn with_net<R>(f: impl FnOnce(&mut Net) -> R) -> Option<R> {
    // SAFETY: kernel a un solo core; il driver si usa solo dal ciclo principale.
    unsafe { (*core::ptr::addr_of_mut!(NET)).as_mut().map(f) }
}

impl Net {
    pub fn send_frame(&mut self, f: &[u8]) -> bool {
        self.send(f).is_ok()
    }
    pub fn recv_frame(&mut self, out: &mut [u8; FRAME_MAX], us: u64) -> Option<usize> {
        self.recv(out, us)
    }
    /// Indirizzi IPv4 ottenuti dal DHCP, per il socket.
    pub fn host(&self) -> Option<Host> {
        let l = self.lease?;
        Some(Host { mac: self.mac, ip: l.ip, mask: l.mask, router: l.router })
    }
}

fn put_hex(b: u8) {
    const H: &[u8; 16] = b"0123456789abcdef";
    puts(core::str::from_utf8(&[H[(b >> 4) as usize], H[(b & 15) as usize]]).unwrap_or("??"));
}

fn put_ip(ip: [u8; 4]) {
    for (i, b) in ip.iter().enumerate() {
        if i > 0 {
            puts(".");
        }
        put_dec(*b as u32);
    }
}
