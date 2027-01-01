//! Schede di rete che vanno e vengono a sistema acceso: USB (`usbnet.rs`) e PCIe (`pcie.rs`, docs/thunderbolt-usb4.md).
//! Nel registro della rete (`nic.rs`) ogni scheda ha un posto che resta anche quando lei non c'è: chi ricollega la
//! stessa la ritrova dov'era. Nessuna sveglia il core di rete: da fuori non si accettano interrupt, la guarda il timer.
use alloc::boxed::Box;
use alloc::vec::Vec;

use haiku_net::MTU as FRAME_MAX;

use crate::nic::{self, Port};
use crate::usbnet::UsbNet;

/// Frame che una scheda può consegnare in un millisecondo (6 Gbit/s di frame interi): una scheda che ne inventa senza
/// fine non tiene per sé il core e il lock della rete.
const PER_MS: u32 = 512;

pub enum Card {
    Usb(UsbNet),
    Pcie(Box<dyn Port>),
}

impl Card {
    fn send(&mut self, frame: &[u8]) -> bool {
        match self {
            Card::Usb(n) => n.send(frame),
            Card::Pcie(p) => p.tx(frame),
        }
    }
    fn recv(&mut self, out: &mut [u8; FRAME_MAX]) -> Option<usize> {
        match self {
            Card::Usb(n) => n.recv(out),
            Card::Pcie(p) => p.rx(out, 0),
        }
    }
}

struct Slot {
    name: &'static str,
    mac: [u8; 6],
    /// Posizione nel registro (`nic.rs`), dopo l'avvio della rete.
    iface: Option<usize>,
    card: Option<Card>,
    /// Il millisecondo in corso e i frame già consegnati.
    pace: (i64, u32),
    /// Da quando (µs) il cavo è staccato, per quel che ne sa il resto della rete.
    out: Option<u64>,
}

/// Solo sotto il lock della rete (`nic::locked` e il giro delle schede).
static mut SLOTS: Vec<Slot> = Vec::new();

fn slots() -> &'static mut Vec<Slot> {
    // SAFETY: vedi `SLOTS`.
    unsafe { &mut *core::ptr::addr_of_mut!(SLOTS) }
}

/// Dà un posto alla scheda, lo stesso di prima se c'era già stata, e la mette nel registro.
pub fn put(name: &'static str, mac: [u8; 6], card: Card) -> usize {
    let k = nic::locked(|| {
        let v = slots();
        let free = |x: &Slot| x.card.is_none() && x.name == name;
        let k = v.iter().position(|x| free(x) && x.mac == mac).or_else(|| v.iter().position(free)).unwrap_or_else(|| {
            v.push(Slot { name, mac, iface: None, card: None, pace: (0, 0), out: None });
            v.len() - 1
        });
        (v[k].mac, v[k].card, v[k].out) = (mac, Some(card), None);
        k
    });
    // Prima di `nic::init` il posto aspetta: lo prende lei.
    if nic::ready() {
        plug(k);
    }
    k
}

/// Mette nel registro la scheda del posto `k`, o la rimette dov'era.
fn plug(k: usize) {
    let (old, p) = nic::locked(|| (slots()[k].iface, Box::new(Seat { k, name: slots()[k].name, mac: slots()[k].mac })));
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
    (0..nic::locked(|| slots().len())).filter(|&k| nic::locked(|| slots()[k].card.is_some())).for_each(plug);
}

/// La scheda del posto `k` lascia la rete: da qui nessun core la usa, e chi la riceve può spegnerla. Le connessioni cadono.
pub fn take(k: usize) -> Option<Card> {
    let (c, i) = nic::locked(|| (slots()[k].card.take(), slots()[k].iface));
    if let Some(i) = i {
        nic::gone(i);
    }
    c
}

/// Dal ciclo della scrivania: un cavo staccato toglie subito la scheda dalla scelta della rete; riattaccato dopo
/// un po' (può essere un'altra rete), o se manca l'indirizzo, lo si chiede da capo.
pub fn watch() {
    const SHORT_US: u64 = 3_000_000;
    let now = crate::timer::now_us();
    for k in 0..nic::locked(|| slots().len()) {
        let change = nic::locked(|| {
            let s = &mut slots()[k];
            let (i, Card::Usb(n)) = (s.iface?, s.card.as_mut()?) else { return None };
            let (on, back) = n.cable();
            match s.out {
                None if !on => (s.out = Some(now), Some((i, s.name, None))).1,
                Some(t) if on => (s.out = None, Some((i, s.name, Some(now - t)))).1,
                None if back => Some((i, s.name, Some(0))),
                _ => None,
            }
        });
        let Some((i, name, back)) = change else { continue };
        crate::kprintln!(&alloc::format!("[rete] {name}: cavo {}", if back.is_some() { "collegato" } else { "staccato" }));
        match back {
            None => nic::dark(i),
            Some(t) if t > SHORT_US || nic::with(i, |x| x.link.lease.is_none()) == Some(true) => nic::gone(i),
            Some(_) => {}
        }
    }
}

/// La scheda come la vede il registro: passa dal posto, che può essere vuoto.
struct Seat {
    k: usize,
    name: &'static str,
    mac: [u8; 6],
}

impl Port for Seat {
    fn name(&self) -> &'static str {
        self.name
    }
    fn mac(&self) -> [u8; 6] {
        self.mac
    }
    fn tx(&mut self, frame: &[u8]) -> bool {
        slots()[self.k].card.as_mut().is_some_and(|c| c.send(frame))
    }
    fn rx(&mut self, out: &mut [u8; FRAME_MAX], _: u64) -> Option<usize> {
        let s = &mut slots()[self.k];
        let now = nic::now_ms();
        if s.pace.0 != now {
            s.pace = (now, 0);
        }
        if s.pace.1 >= PER_MS {
            return None;
        }
        let n = s.card.as_mut()?.recv(out)?;
        s.pace.1 += 1;
        Some(n)
    }
}

/// Prova della sola scheda, prima che la rete parta (`pcie-test`): il router di QEMU risponde a una richiesta ARP?
#[cfg(feature = "pcie-test")]
pub fn answers(k: usize) -> bool {
    use haiku_router::eth::{Arp, ARP_LEN};
    let (end, mut f, mut b) = (crate::timer::now_us() + 8_000_000, [0u8; ARP_LEN], [0u8; FRAME_MAX]);
    nic::locked(|| {
        let Some(s) = slots().get_mut(k) else { return false };
        Arp::request(s.mac, [10, 0, 2, 15], [10, 0, 2, 2]).write(&mut f);
        let Some(c) = s.card.as_mut() else { return false };
        while crate::timer::now_us() < end {
            c.send(&f);
            let next = crate::timer::now_us() + 100_000;
            while crate::timer::now_us() < next {
                if c.recv(&mut b).and_then(|n| Arp::parse(&b[..n])).is_some_and(|a| a.op == 2 && a.sender_ip == [10, 0, 2, 2]) {
                    return true;
                }
            }
        }
        false
    })
}

/// I posti occupati.
#[cfg(feature = "pcie-test")]
pub fn cards() -> Vec<usize> {
    nic::locked(|| (0..slots().len()).filter(|&k| slots()[k].card.is_some()).collect())
}

/// Prova in QEMU (`usbnet-test`, scripts/test-usb-rete.sh e test-pcie-rete.sh): ogni volta che una scheda prende un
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
            // Con `opt/prova/rete-s3` il computer dorme una volta, con la scheda collegata (test-pcie-rete.sh).
            #[cfg(feature = "usbnet-test")]
            {
                static SLEPT: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
                if !crate::fwcfg::file("rete-s3").is_empty() && !SLEPT.swap(true, core::sync::atomic::Ordering::Relaxed) {
                    crate::kprintln!(if crate::acpi::suspend() { "[ok] prova: risveglio da S3" } else { "[ERRORE] sospensione S3" });
                }
            }
        }
    }
}
