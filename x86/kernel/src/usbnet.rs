//! Schede di rete USB (CDC-ECM, CDC-NCM, RNDIS: adattatori, dock, telefoni in tethering) sui controller
//! di `usbhid.rs`, che le trova e le stacca anche a macchina accesa. I protocolli stanno in
//! `haiku_usb::eth`; qui i trasferimenti. Ogni scheda ha un anello di eventi suo, come l'audio: la rete la
//! fa girare da qualunque core o dal timer senza toccare il controller, che resta del ciclo principale.
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{fence, AtomicBool, Ordering};

use haiku_net::MTU as FRAME_MAX;
use haiku_usb::eth::{self, Cursor, Eth, Session, RX_MAX, TX_MAX};

use crate::blkdev::Dma;
use crate::nic::{self, Port};
use crate::xhci::{Dev, Events, Hc, Ring, EP_RING, EVT_TRANSFER, IOC, ISP, RING, TRB_NORMAL};

/// Buffer di ricezione (`RX_MAX`) e d'invio (`TX_MAX`).
const N_RX: usize = 8;
const N_TX: usize = 16;

pub struct UsbNet {
    s: Session,
    d: Dev,
    door: usize,
    ir: u32,
    events: Events,
    _ev: Dma,
    rx_mem: Dma,
    tx_mem: Dma,
    rx: Ring,
    tx: Ring,
    dci_in: u32,
    dci_out: u32,
    /// Di ogni TRB di ricezione, il suo buffer.
    tags: [u8; RING],
    /// Il trasferimento che si sta leggendo: buffer, byte, posizione.
    cur: Option<(usize, usize, Cursor)>,
    /// Ricezioni finite e non ancora lette (buffer, byte): al più una per buffer.
    ready: VecDeque<(usize, usize)>,
    /// Invii in volo (finiscono in ordine) e il prossimo buffer.
    flying: usize,
    next_tx: usize,
    /// Un endpoint si è fermato: `usbhid` fa ripartire la scheda da capo.
    broken: Arc<AtomicBool>,
}

/// Un posto nel registro della rete. La scheda va e viene, il posto resta: chi ricollega la stessa la
/// ritrova dov'era.
struct Slot {
    name: &'static str,
    mac: [u8; 6],
    /// Posizione nel registro (`nic.rs`), dopo l'avvio della rete.
    iface: Option<usize>,
    net: Option<UsbNet>,
}

/// Solo sotto il lock della rete (`nic::locked` e il giro delle schede).
static mut SLOTS: Vec<Slot> = Vec::new();

fn slots() -> &'static mut Vec<Slot> {
    // SAFETY: vedi `SLOTS`.
    unsafe { &mut *core::ptr::addr_of_mut!(SLOTS) }
}

/// La funzione di rete di un dispositivo, se ne ha una: si guardano tutte le sue configurazioni.
pub fn find(hc: &mut Hc, d: &mut Dev, configs: u8) -> Option<Eth> {
    (0..configs.min(8)).fold(None, |best, c| {
        let e = hc.config_desc(d, c).and_then(|n| eth::parse(hc.ctrl_buf(n)));
        // La prova vuole l'RNDIS di QEMU, che offre anche ECM.
        let rndis = |e: &Option<Eth>| e.is_some_and(|e| e.proto == eth::Proto::Rndis);
        if cfg!(feature = "usbnet-test") && (rndis(&best) || rndis(&e)) {
            return if rndis(&best) { best } else { e };
        }
        eth::better(best, e)
    })
}

/// Un adattatore col suo chip (per il sistema è un cavo), non un telefono o un dispositivo generico.
fn adapter(vendor: u16, product: u16) -> bool {
    use haiku_nicdrv::catalog::{usb_all, Kind};
    const GENERIC: [&str; 6] = ["usb/cdc_ether", "usb/cdc_ncm", "usb/cdc_eem", "usb/cdc_subset", "usb/rndis_host", "usb/zaurus"];
    usb_all(vendor, product).any(|f| f.kind == Kind::UsbEthernet && !GENERIC.contains(&f.linux))
}

/// Accende la scheda `e` del dispositivo `d` e le dà un posto. `None`, detto sulla seriale, se non va.
pub fn start(hc: &mut Hc, mut d: Dev, e: Eth, id: (u16, u16)) -> Option<(usize, Arc<AtomicBool>)> {
    let (tx, rx) = (Ring::new(d.at(EP_RING[0])), Ring::new(d.at(EP_RING[1])));
    // Tutto ciò che può mancare si prende prima di accendere.
    let r = (|| {
        let mem = hc.pool.alloc(0).zip(hc.pool.alloc(5)).zip(hc.pool.alloc(3)).map(|((a, b), c)| (a, b, c)).ok_or("memoria")?;
        // Un trasferimento non attraversa 64 KB: i buffer stanno su multipli della loro misura.
        if mem.1.phys as usize % RX_MAX != 0 {
            return Err("memoria");
        }
        let eps = [(e.ep_out, 2, e.mps_out as u32, 0, tx.base() as u64), (e.ep_in, 6, e.mps_in as u32, 0, rx.base() as u64)];
        if !hc.configure(&mut d, e.config, &eps) {
            return Err("configurazione");
        }
        let s = eth::open(&mut crate::usbatom::Port::control(hc, &mut d), &e, &mut || {
            crate::blkdev::wait_until(20_000, || false);
        })
        .map_err(|_| "apertura")?;
        let lane = hc.lane(&mem.0).ok_or("anello di eventi")?;
        Ok((mem, s, lane))
    })();
    let ((ev, rx_mem, tx_mem), s, (ir, events)) = match r {
        Ok(r) => r,
        Err(why) => {
            let (v, p, how) = (id.0, id.1, e.proto.name());
            crate::kprintln!(&alloc::format!("[avviso] rete USB {v:04x}:{p:04x} ({how}): non si accende ({why})"));
            hc.disable(d);
            return None;
        }
    };
    let broken = Arc::new(AtomicBool::new(false));
    let mut n = UsbNet {
        s,
        door: hc.doorbell(d.slot),
        d,
        ir,
        events,
        _ev: ev,
        rx_mem,
        tx_mem,
        rx,
        tx,
        dci_in: 2 * (e.ep_in & 0xF) as u32 + 1,
        dci_out: 2 * (e.ep_out & 0xF) as u32,
        tags: [0; RING],
        cur: None,
        ready: VecDeque::with_capacity(N_RX),
        flying: 0,
        next_tx: 0,
        broken: broken.clone(),
    };
    (0..N_RX).for_each(|k| n.give(k));
    let (name, mac) = (if adapter(id.0, id.1) { "usb-lan" } else { "usb-net" }, s.mac);
    let (v, p, how) = (id.0, id.1, e.proto.name());
    crate::kprintln!(&alloc::format!("[ok] rete USB {v:04x}:{p:04x}: {how}, {name}"));
    let k = nic::locked(|| {
        let v = slots();
        let free = |x: &Slot| x.net.is_none() && x.name == name;
        let k = v.iter().position(|x| free(x) && x.mac == mac).or_else(|| v.iter().position(free)).unwrap_or_else(|| {
            v.push(Slot { name, mac, iface: None, net: None });
            v.len() - 1
        });
        (v[k].mac, v[k].net) = (mac, Some(n));
        k
    });
    // Prima di `nic::init` il posto aspetta: lo prende lei.
    if nic::ready() {
        plug(k);
    }
    Some((k, broken))
}

/// Mette nel registro la scheda del posto `k`, o la rimette dov'era.
fn plug(k: usize) {
    let (old, p) = nic::locked(|| (slots()[k].iface, Box::new(UsbPort { k, name: slots()[k].name, mac: slots()[k].mac })));
    let i = match old {
        Some(i) => {
            nic::replace(i, p);
            i
        }
        None => nic::add(p),
    };
    nic::locked(|| slots()[k].iface = Some(i));
}

/// Avvio della rete: le schede già collegate entrano nel registro.
pub fn plug_all() {
    (0..nic::locked(|| slots().len())).filter(|&k| nic::locked(|| slots()[k].net.is_some())).for_each(plug);
}

/// La scheda del posto `k` non c'è più: il controller smette di usare la sua memoria, le connessioni cadono.
pub fn stop(hc: &mut Hc, k: usize) {
    let (n, i) = nic::locked(|| (slots()[k].net.take(), slots()[k].iface));
    if let Some(n) = n {
        hc.free_slot(n.d.slot);
        hc.end_lane(n.ir);
    }
    if let Some(i) = i {
        nic::gone(i);
    }
}

impl UsbNet {
    fn ring(&self, target: u32) {
        fence(Ordering::SeqCst);
        // SAFETY: registro del campanello dello slot di questa scheda.
        unsafe { (self.door as *mut u32).write_volatile(target) };
    }

    /// Il buffer `k` torna al controller.
    fn give(&mut self, k: usize) {
        let trb = self.rx.push(self.rx_mem.phys + (k * RX_MAX) as u64, RX_MAX as u32 | self.ir << 22, TRB_NORMAL << 10 | ISP | IOC);
        if let Some(i) = self.rx.index(trb) {
            self.tags[i] = k as u8;
        }
        self.ring(self.dci_in);
    }

    /// Smista gli eventi arrivati.
    fn pump(&mut self) {
        while let Some(e) = self.events.next() {
            // 14, 15 coda svuotata e 26-28 endpoint fermato: di nessun trasferimento.
            if e.kind() != EVT_TRANSFER || matches!(e.code(), 14 | 15 | 26..=28) {
                continue;
            }
            if !matches!(e.code(), 1 | 13) {
                self.broken.store(true, Ordering::Relaxed);
                continue;
            }
            if e.ep() == self.dci_out {
                self.flying = self.flying.saturating_sub(1);
            } else if let (true, Some(i)) = (e.ep() == self.dci_in, self.rx.index(e.param)) {
                self.ready.push_back((self.tags[i] as usize % N_RX, RX_MAX.saturating_sub((e.status & 0xFF_FFFF) as usize)));
            }
        }
    }

    fn send(&mut self, frame: &[u8]) -> bool {
        self.pump();
        // Tutti i buffer in volo: si aspetta il primo che torna.
        let end = crate::timer::now_us() + 5000;
        while self.flying == N_TX {
            if crate::timer::now_us() > end {
                return false;
            }
            core::hint::spin_loop();
            self.pump();
        }
        let at = self.tx_mem.phys as usize + self.next_tx * TX_MAX;
        // SAFETY: buffer d'invio libero: i suoi trasferimenti sono finiti.
        let Some((len, zlp)) = self.s.encode(frame, unsafe { &mut *(at as *mut [u8; TX_MAX]) }) else { return false };
        self.next_tx = (self.next_tx + 1) % N_TX;
        self.flying += 1;
        let ir = self.ir << 22;
        self.tx.push(at as u64, len as u32 | ir, TRB_NORMAL << 10 | if zlp { 0 } else { IOC });
        if zlp {
            // Un trasferimento lungo un multiplo del pacchetto USB va chiuso da un pacchetto vuoto.
            self.tx.push(0, ir, TRB_NORMAL << 10 | IOC);
        }
        self.ring(self.dci_out);
        true
    }

    fn recv(&mut self, out: &mut [u8; FRAME_MAX]) -> Option<usize> {
        loop {
            if self.cur.is_none() {
                self.pump();
                self.cur = self.ready.pop_front().map(|(k, n)| (k, n, Cursor::default()));
            }
            let (k, n, mut c) = self.cur?;
            // SAFETY: buffer `k`, finito di scrivere dal controller e non ancora ridato.
            let b = unsafe { core::slice::from_raw_parts((self.rx_mem.phys as usize + k * RX_MAX) as *const u8, n) };
            if let Some((at, len)) = self.s.next(b, &mut c) {
                out[..len].copy_from_slice(&b[at..at + len]);
                self.cur = Some((k, n, c));
                return Some(len);
            }
            self.cur = None;
            self.give(k);
        }
    }
}

/// La scheda come la vede il registro: passa dal posto, che può essere vuoto.
struct UsbPort {
    k: usize,
    name: &'static str,
    mac: [u8; 6],
}

impl Port for UsbPort {
    fn name(&self) -> &'static str {
        self.name
    }
    fn mac(&self) -> [u8; 6] {
        self.mac
    }
    fn tx(&mut self, frame: &[u8]) -> bool {
        slots()[self.k].net.as_mut().is_some_and(|n| n.send(frame))
    }
    fn rx(&mut self, out: &mut [u8; FRAME_MAX], _: u64) -> Option<usize> {
        slots()[self.k].net.as_mut()?.recv(out)
    }
}

/// Prova in QEMU (`usbnet-test`, scripts/test-usb-rete.sh): ogni volta che una scheda USB prende un
/// indirizzo scarica 2 MB dall'host e dice in quanto.
pub fn test() {
    static mut DONE: Vec<(usize, bool)> = Vec::new();
    // SAFETY: solo dal ciclo della scrivania.
    let done = unsafe { &mut *core::ptr::addr_of_mut!(DONE) };
    let now: Vec<(usize, bool, &'static str)> = nic::locked(|| slots().iter().filter_map(|s| s.iface.map(|i| (i, s.name))).collect::<Vec<_>>())
        .into_iter()
        .map(|(i, name)| (i, nic::with(i, |x| x.link.lease.is_some()).unwrap_or(false), name))
        .collect();
    for (i, up, name) in now {
        let was = done.iter().find(|x| x.0 == i).is_some_and(|x| x.1);
        done.retain(|x| x.0 != i);
        done.push((i, up));
        if up && !was {
            let t = crate::timer::now_us();
            let r = crate::netio::fetch_test(i, [10, 0, 2, 2], 8098);
            let ms = (crate::timer::now_us() - t) / 1000;
            crate::kprintln!(&alloc::format!("[ok] prova {name} posto {i}: {r} byte giusti in {ms} ms"));
        }
    }
}
