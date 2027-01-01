//! Interfacce di rete del kernel: un registro di schede (virtio-net, e1000, rtl8168, e i driver
//! sans-io di `nicpci.rs`: RTL8139, PCnet, igb), DHCP per ognuna,
//! interfaccia predefinita per il traffico in uscita. Base per multi-rete e router.
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};

use crate::corelock::{core_id, CoreLock};

use haiku_net::{Link, MTU as FRAME_MAX};
use haiku_router::eth::{Arp, ARP_LEN};
use haiku_router::fuse::{Class, Fuse, Medium, Prefer};

use crate::console::{put_dec, puts};
use crate::{e1000, misure, r8169, timer, usbnet, vnet};

/// La scheda vista dal registro: comune col kernel a 32 bit.
#[path = "porta.rs"]
mod porta;
pub use porta::Port;

impl Port for vnet::Net {
    fn name(&self) -> &'static str {
        "virtio-net"
    }
    fn mac(&self) -> [u8; 6] {
        self.mac
    }
    fn tx(&mut self, frame: &[u8]) -> bool {
        self.send(frame).is_ok()
    }
    fn rx(&mut self, out: &mut [u8; FRAME_MAX], us: u64) -> Option<usize> {
        self.recv(out, us)
    }
    fn route_irq(&mut self, apic: u32, vec: u8) -> bool {
        vnet::Net::route_irq(self, apic, vec)
    }
}

impl Port for r8169::R8169 {
    fn name(&self) -> &'static str {
        "rtl8168"
    }
    fn mac(&self) -> [u8; 6] {
        self.mac
    }
    fn tx(&mut self, frame: &[u8]) -> bool {
        self.send(frame)
    }
    fn rx(&mut self, out: &mut [u8; FRAME_MAX], us: u64) -> Option<usize> {
        self.recv(out, us)
    }
}

/// Codice del canale per l'invio di un frame.
const TX: u8 = 1;
const RX: u8 = 2;
/// Indirizza gli interrupt di ricezione: argomento = ID APIC << 8 | vettore.
const ROUTE: u8 = 3;

/// La scheda vera, lato driver: vede solo il frame concesso per la chiamata in corso (nessuna copia).
struct PortDev(Box<dyn Port>);

impl haiku_mk::chan::Device for PortDev {
    fn call(&mut self, code: u8, _: u64, buf: &mut [u8], _: usize) -> Result<usize, u32> {
        if code != RX {
            return Err(1);
        }
        self.0.rx(buf.try_into().map_err(|_| 1u32)?, 0).ok_or(0)
    }
    fn call_ro(&mut self, code: u8, arg: u64, frame: &[u8]) -> Result<usize, u32> {
        match code {
            TX => self.0.tx(frame).then_some(0).ok_or(1),
            ROUTE => self.0.route_irq((arg >> 8) as u32, arg as u8).then_some(0).ok_or(1),
            _ => Err(1),
        }
    }
}

/// Scheda dietro il canale mk: lo stack manda messaggi, non tocca la scheda. docs/microkernel-layers.md.
/// I frame passano per concessione: il pool resta minimo (solo messaggi senza dati).
struct MkPort {
    /// Byte ricevuti e mandati.
    byte: [u64; 2],
    name: &'static str,
    mac: [u8; 6],
    ch: Box<haiku_mk::chan::Chan<PortDev, 8, 1>>,
}

impl Port for MkPort {
    fn name(&self) -> &'static str {
        self.name
    }
    fn mac(&self) -> [u8; 6] {
        self.mac
    }
    fn tx(&mut self, frame: &[u8]) -> bool {
        let _t = misure::qui(misure::MK_RETE);
        self.byte[1] += frame.len() as u64;
        self.ch.call_ro(TX, 0, frame).is_ok()
    }
    fn rx(&mut self, out: &mut [u8; FRAME_MAX], _: u64) -> Option<usize> {
        let _t = misure::qui(misure::MK_RETE);
        let n = self.ch.call_rw(RX, 0, out).ok()?;
        self.byte[0] += n as u64;
        Some(n)
    }
    fn byte(&self) -> [u64; 2] {
        self.byte
    }
    fn route_irq(&mut self, apic: u32, vec: u8) -> bool {
        self.ch.call_ro(ROUTE, (apic as u64) << 8 | vec as u64, &[]).is_ok()
    }
}

/// Una scheda vista da smoltcp: ricezione senza attesa. `idx`: posizione nel registro.
/// I frame passano prima dall'hotspot, che si tiene quelli da inoltrare.
pub struct PortNic {
    pub port: Box<dyn Port>,
    pub idx: usize,
    /// Controllo di salute: gateway e ultima risposta ARP ricevuta da lui.
    pub gw: Option<[u8; 4]>,
    pub gw_seen_ms: i64,
    probe_ms: i64,
}

impl haiku_net::Nic for PortNic {
    fn mac(&self) -> [u8; 6] {
        self.port.mac()
    }
    fn ip_only(&self) -> bool {
        self.port.ip_only()
    }
    fn tx(&mut self, frame: &[u8]) -> bool {
        if !self.port.ip_only() {
            fw().out(frame, now_ms() as u64);
        }
        fuse().bytes(self.idx, frame.len());
        self.port.tx(frame)
    }
    fn rx(&mut self, out: &mut [u8; FRAME_MAX]) -> Option<usize> {
        loop {
            let n = self.port.rx(out, 0)?;
            FRAMES.fetch_add(1, Ordering::Relaxed);
            fuse().bytes(self.idx, n);
            if self.port.ip_only() {
                return Some(n);
            }
            if let Some(a) = Arp::parse(&out[..n]) {
                if a.op == 2 && Some(a.sender_ip) == self.gw {
                    self.gw_seen_ms = now_ms();
                    // Ritardo della sonda (almeno 1 ms: 0 vuol dire «non misurato»), medio.
                    let rtt = (self.gw_seen_ms - self.probe_ms).clamp(1, 10_000) as u32;
                    if let Some(l) = fuse().link_mut(self.idx) {
                        l.rtt_ms = if l.rtt_ms == 0 { rtt } else { (l.rtt_ms * 3 + rtt) / 4 };
                    }
                }
            }
            if !crate::hotspot::filter(self.idx, &mut out[..n]) && fw().inbound(&out[..n], now_ms() as u64) {
                return Some(n);
            }
        }
    }
}

static mut FW: haiku_router::hostfw::HostFw = haiku_router::hostfw::HostFw { on: false, open: Vec::new(), flows: Vec::new() };

fn fw() -> &'static mut haiku_router::hostfw::HostFw {
    // SAFETY: kernel a un solo core; la rete si usa solo dal ciclo principale.
    unsafe { &mut *core::ptr::addr_of_mut!(FW) }
}

/// Firewall del dispositivo (interruttore del Server): acceso, passano solo risposte e porte dei servizi `open` (protocollo, porta).
pub fn firewall(on: bool, open: &[(u8, u16)]) {
    let f = fw();
    f.on = on;
    if f.open != open {
        f.open.clear();
        f.open.extend_from_slice(open);
    }
}

pub struct Iface {
    pub name: &'static str,
    pub link: Link<PortNic>,
}

static mut IFACES: Vec<Iface> = Vec::new();

/// Fusione delle schede in una rete sola (`haiku_router::fuse`, docs/rete-fusione.md).
static mut FUSE: Fuse = Fuse::new();

fn fuse() -> &'static mut Fuse {
    // SAFETY: come `ifaces`: si usa sotto il lock `NET` o dal ciclo principale.
    unsafe { &mut *core::ptr::addr_of_mut!(FUSE) }
}

/// Tipo di scheda dal nome del driver.
fn medium(name: &str) -> Medium {
    match name {
        "usb-net" => Medium::Usb,
        "ar9271" | "wifi" => Medium::Wifi,
        "vpn" | "hnet" => Medium::Tunnel,
        "ppp" | "modem" => Medium::Cellular,
        _ => Medium::Cable,
    }
}

fn ifaces() -> &'static mut Vec<Iface> {
    // SAFETY: kernel a un solo core; la rete si usa solo dal ciclo principale.
    unsafe { &mut *core::ptr::addr_of_mut!(IFACES) }
}

/// Aggiunge una scheda di tunnel (pacchetti IP nudi) con indirizzo fisso. Resta nel registro.
/// `esce`: porta fuori (VPN client) e la rete unica la può scegliere, se un'app la chiede.
pub fn add_tunnel(name: &'static str, port: Box<dyn Port>, ip: [u8; 4], prefix: u8, esce: bool) -> usize {
    let _g = NET.enter();
    let idx = ifaces().len();
    let mut link = Link::new(PortNic { port, idx, gw: None, gw_seen_ms: 0, probe_ms: 0 }, now_ms(), crate::rng::u64());
    link.set_static(haiku_net::Lease { ip, prefix, router: None, dns: None });
    ifaces().push(Iface { name, link });
    if esce {
        fuse().add(idx, Medium::Tunnel);
    }
    idx
}

/// Millisecondi dall'avvio: il tempo di smoltcp.
pub fn now_ms() -> i64 {
    (timer::now_us() / 1000) as i64
}

/// Il registro ha già le schede fisse: quelle USB entrano appena si collegano.
static READY: AtomicBool = AtomicBool::new(false);

pub fn ready() -> bool {
    READY.load(Ordering::Relaxed)
}

/// Mette la scheda dietro il canale mk.
fn channel(p: Box<dyn Port>) -> Box<dyn Port> {
    puts("[ok] ");
    puts(p.name());
    puts(": MAC ");
    put_mac(p.mac());
    puts("\n[ok] ");
    puts(p.name());
    puts(": dietro il canale mk\n");
    Box::new(MkPort { byte: [0; 2], name: p.name(), mac: p.mac(), ch: Box::new(haiku_mk::chan::Chan::new(PortDev(p))) })
}

/// Aggiunge una scheda in fondo al registro e chiede un indirizzo (DHCP).
pub fn add(p: Box<dyn Port>) -> usize {
    let name = p.name();
    let port = channel(p);
    let _g = NET.enter();
    let idx = ifaces().len();
    // Seme per ISN e porte (RFC 6528/6056).
    let mut link = Link::new(PortNic { port, idx, gw: None, gw_seen_ms: 0, probe_ms: 0 }, now_ms(), crate::rng::u64());
    link.start_dhcp();
    ifaces().push(Iface { name, link });
    fuse().add(idx, medium(name));
    // Può non avere interrupt suoi: il core di rete torna a svegliarsi col timer.
    ALL_IRQ.store(false, Ordering::Relaxed);
    idx
}

/// Al posto `n` torna una scheda, la stessa o un'altra dello stesso tipo.
pub fn replace(n: usize, p: Box<dyn Port>) {
    let port = channel(p);
    with(n, |i| {
        i.link.nic.port = port;
        i.link.restart();
    });
}

/// Il cavo della scheda `n` è staccato: le connessioni nuove vanno altrove. Quelle aperte aspettano: può tornare.
pub fn dark(n: usize) {
    with(n, |i| i.link.nic.gw_seen_ms = now_ms() - HEALTHY_MS);
}

/// La scheda `n` è stata staccata: il posto resta, senza indirizzo.
pub fn gone(n: usize) {
    with(n, |i| {
        i.link.restart();
        i.link.nic.gw = None;
    });
}

/// Avvio: cerca tutte le schede e chiede un indirizzo per ognuna (DHCP, 5 s al massimo).
/// Ritorna quante hanno un indirizzo.
pub fn init() -> usize {
    let mut ports: Vec<Box<dyn Port>> = Vec::new();
    if let Some(n) = vnet::probe() {
        ports.push(Box::new(n));
    }
    if let Some(e) = e1000::probe() {
        ports.push(Box::new(e));
    }
    if let Some(r) = r8169::probe() {
        ports.push(Box::new(r));
    }
    crate::nicpci::banner();
    let rtl8168 = ports.iter().any(|p| p.name() == "rtl8168");
    ports.extend(crate::nicpci::probe(rtl8168));
    for p in ports {
        add(p);
    }
    READY.store(true, Ordering::Relaxed);
    usbnet::plug_all();
    let end = now_ms() + 5000;
    while now_ms() < end && ifaces().iter().any(|i| i.link.lease.is_none()) {
        for i in ifaces().iter_mut() {
            i.link.poll(now_ms());
            // Il gateway si controlla già qui: una scheda pronta non deve sembrare guasta solo
            // perché l'avvio è lento o un'altra scheda fa aspettare.
            probe(i, now_ms());
        }
    }
    let mut up = 0;
    for i in ifaces().iter_mut() {
        match i.link.lease {
            Some(l) => {
                puts("[ok] DHCP: ip ");
                put_ip(l.ip);
                puts(" router ");
                put_ip(l.router.unwrap_or([0; 4]));
                puts(" dns ");
                put_ip(l.dns.unwrap_or([0; 4]));
                puts(" (");
                puts(i.name);
                puts(")\n");
                up += 1;
                if let Some((v6, _)) = i.link.ipv6() {
                    puts(&alloc::format!("[ok] IPv6: {} ({})\n", core::net::Ipv6Addr::from(v6), i.name));
                }
            }
            None => {
                puts("[rete] ");
                puts(i.name);
                puts(": DHCP senza risposta\n");
            }
        }
    }
    fuse_sync(now_ms());
    let (n, cap) = fuse().total();
    if n > 1 {
        puts("[ok] rete unica: ");
        put_dec(n as u32);
        puts(" schede insieme, ");
        put_dec((cap * 8 / 1_000_000) as u32);
        puts(" Mbit/s stimati\n");
    }
    up
}

/// Da qui la rete gira anche dall'interrupt del timer. Dopo l'avvio di hotspot e prove, che
/// toccano lo stato di rete senza guardie. Anche senza schede: USB e Wi-Fi arrivano dopo.
pub fn start_background() {
    BACKGROUND.store(true, Ordering::Relaxed);
}

/// Una scheda è sana se il suo gateway ha risposto all'ARP negli ultimi 7 s (sonda ogni 2 s).
const PROBE_MS: i64 = 2000;
const HEALTHY_MS: i64 = 7000;

fn has_route(i: &Iface) -> bool {
    i.link.lease.is_some_and(|l| l.router.is_some())
}

/// Rete in uscita: la prima scheda sana con un gateway (in ordine di scoperta); se nessuna
/// risulta sana, la prima con un gateway. Le connessioni già aperte restano dove sono.
pub fn uplink() -> Option<usize> {
    let _g = NET.enter();
    let now = now_ms();
    let ifs = ifaces();
    ifs.iter()
        .position(|i| has_route(i) && now - i.link.nic.gw_seen_ms < HEALTHY_MS)
        .or_else(|| ifs.iter().position(has_route))
}

/// Porta lo stato della fusione al registro: indirizzo, salute, tunnel accesi.
fn fuse_sync(now: i64) {
    for (k, i) in ifaces().iter().enumerate() {
        let tunnel = i.link.nic.port.ip_only();
        let healthy = if tunnel { i.link.nic.port.ready() } else { has_route(i) && now - i.link.nic.gw_seen_ms < HEALTHY_MS };
        if let Some(l) = fuse().link_mut(k) {
            l.up = i.link.lease.is_some() && (tunnel || has_route(i));
            l.healthy = healthy;
        }
    }
    fuse().tick(now);
}

/// Scheda per una connessione nuova della classe `class`: la rete unica sceglie tra tutte le
/// schede sane (capacità, ritardo, consumo), con la preferenza dell'app che la apre (`con`). Se
/// nessuna è sana, come `uplink`; con «solo questo tipo» invece niente rete.
pub fn uplink_for(class: Class) -> Option<usize> {
    // SAFETY: core 0, dal ciclo della scrivania, come `con`.
    uplink_prefer(class, unsafe { PREFER })
}

/// Preferenza dell'app per cui si sta aprendo una connessione.
static mut PREFER: Prefer = Prefer::Any;

/// Esegue `f` con la preferenza `p`: vale anche per i nomi che `f` chiede al DNS, così non escono
/// da una scheda che l'app non può usare.
pub fn con<R>(p: Prefer, f: impl FnOnce() -> R) -> R {
    // SAFETY: core 0, dal ciclo della scrivania; gli interrupt non aprono connessioni.
    let old = unsafe { core::mem::replace(&mut *core::ptr::addr_of_mut!(PREFER), p) };
    let r = f();
    // SAFETY: come sopra.
    unsafe { PREFER = old };
    r
}

pub fn uplink_prefer(class: Class, prefer: Prefer) -> Option<usize> {
    let _g = NET.enter();
    fuse_sync(now_ms());
    let p = fuse().pick(class, prefer);
    drop(_g);
    match (p, prefer) {
        (Some(n), _) => Some(n),
        (None, Prefer::Only(_)) => None,
        (None, _) => uplink(),
    }
}

/// Un flusso si apre o si chiude sulla scheda `n` (per il conto dei flussi della fusione).
pub fn flow_open(n: usize) {
    let _g = NET.enter();
    fuse().open(n);
}
pub fn flow_close(n: usize) {
    let _g = NET.enter();
    fuse().close(n);
}

/// Una scheda vista dalla fusione, per le Impostazioni.
pub struct FuseInfo {
    pub name: &'static str,
    pub medium: Medium,
    pub healthy: bool,
    pub rtt_ms: u32,
    pub rate_bps: u64,
    pub cap_bps: u64,
    pub flows: u32,
}

/// Preferenza in uso (`con`).
pub fn preferito() -> Prefer {
    // SAFETY: come `con`.
    unsafe { PREFER }
}

/// `ip` sta nella rete di una scheda vera (è un vicino, non serve un gateway)?
pub fn on_link(ip: [u8; 4]) -> bool {
    let _g = NET.enter();
    ifaces().iter().any(|i| !i.link.nic.port.ip_only() && i.link.lease.is_some_and(|l| haiku_wg::conf::dentro(ip, (l.ip, l.prefix))))
}

/// Stato della rete unica: una voce per scheda, nell'ordine del registro.
pub fn fusion() -> Vec<FuseInfo> {
    let _g = NET.enter();
    fuse_sync(now_ms());
    ifaces()
        .iter()
        .enumerate()
        .filter_map(|(k, i)| {
            let l = fuse().link(k)?;
            Some(FuseInfo { name: i.name, medium: l.medium, healthy: l.up && l.healthy, rtt_ms: l.rtt_ms, rate_bps: l.rate_bps, cap_bps: fuse().capacity(k), flows: l.flows })
        })
        .collect()
}

/// Esegue `f` sulla scheda `n`.
pub fn with<R>(n: usize, f: impl FnOnce(&mut Iface) -> R) -> Option<R> {
    let _t = misure::qui(misure::RETE);
    let _g = NET.enter();
    ifaces().get_mut(n).map(f)
}

/// Esegue `f` col lock della rete preso.
pub fn locked<R>(f: impl FnOnce() -> R) -> R {
    let _g = NET.enter();
    f()
}

/// La scheda `n` sotto un tunnel, da dentro la scheda del tunnel: il lock è già di chi chiama, e il
/// giro delle interfacce tiene solo quella del tunnel (`n` è un'altra).
pub fn under<R>(n: usize, f: impl FnOnce(&mut Iface) -> R) -> Option<R> {
    // SAFETY: sotto `NET`; l'elemento `n` non è in uso (vedi sopra) e il registro non si sposta.
    unsafe {
        let v = core::ptr::addr_of_mut!(IFACES);
        if n >= (*v).len() {
            return None;
        }
        Some(f(&mut *(*v).as_mut_ptr().add(n)))
    }
}

/// Lock delle interfacce tra i core (rientrante sullo stesso core). L'interrupt del timer entra
/// solo se è libero.
static NET: CoreLock = CoreLock::new();
/// Core di sistema dedicato alla rete (numero logico + 1), 0 se la rete gira sul core di avvio.
static NET_CORE: AtomicU32 = AtomicU32::new(0);
/// Ultimo giro completo delle interfacce (ms), da qualunque parte.
static LAST_POLL: AtomicI64 = AtomicI64::new(i64::MIN / 2);
/// Vettore degli interrupt di ricezione delle schede (MSI-X) verso il core di rete.
const NET_VEC: usize = 50;
/// Interrupt arrivati dalle schede (conta il gestore in assembly).
#[no_mangle]
static NET_IRQS: AtomicU64 = AtomicU64::new(0);
/// Tutte le schede svegliano il core da sole: il timer serve solo per i tempi di TCP, DHCP, ARP.
static ALL_IRQ: AtomicBool = AtomicBool::new(false);
/// Gli indirizzi degli MSI sono cambiati: il core di rete li richiede.
static REROUTE: AtomicBool = AtomicBool::new(false);

/// La IOMMU ora rimappa gli interrupt: quelli delle schede vanno riscritti. Fino ad allora sveglia il timer.
pub fn reroute() {
    REROUTE.store(true, Ordering::SeqCst);
    ALL_IRQ.store(false, Ordering::SeqCst);
}

core::arch::global_asm!(
    ".global net_irq_isr",
    "net_irq_isr:",
    "push rax",
    "lock inc qword ptr [rip + NET_IRQS]",
    "mov rax, [rip + APIC_EOI_ADDR]",
    "mov dword ptr [rax], 0",
    "pop rax",
    "test byte ptr [rsp + 8], 3", "jnz to_user",
    "iretq",
);

extern "C" {
    fn net_irq_isr();
}

/// Frame ricevuti da tutte le schede: dice al core di rete se c'è traffico.
static FRAMES: AtomicU32 = AtomicU32::new(0);
/// Tempo del core di rete a riposo e in totale (µs), per la misura del consumo.
static IDLE_US: AtomicI64 = AtomicI64::new(0);
/// Giro dall'interrupt attivo (dopo `init`).
static BACKGROUND: AtomicBool = AtomicBool::new(false);
/// Giri fatti dall'interrupt: diagnostica.
static BG_POLLS: AtomicU32 = AtomicU32::new(0);

/// Il giro in corso viene dall'interrupt del timer.
static IN_BG: AtomicBool = AtomicBool::new(false);

pub fn in_background() -> bool {
    IN_BG.load(Ordering::Relaxed)
}

/// Senza giri del ciclo principale per più di questo, la rete gira dall'interrupt del timer.
const STALL_MS: i64 = 10;

/// Dal gestore del timer (1 kHz, interrupt disabilitati). Fa girare la rete se il ciclo principale
/// è fermo (fotogramma lungo, app che calcola) e se nessuno sta usando heap, console o rete:
/// così DHCP, hotspot, NAT e connessioni non dipendono dalla scrivania.
pub fn background_tick() {
    if !BACKGROUND.load(Ordering::Relaxed) || NET_CORE.load(Ordering::Relaxed) != 0 || crate::mem::heap_busy() || crate::console::busy() {
        return;
    }
    if now_ms() - LAST_POLL.load(Ordering::Relaxed) < STALL_MS {
        return;
    }
    let Some(g) = NET.try_enter() else { return };
    BG_POLLS.fetch_add(1, Ordering::Relaxed);
    IN_BG.store(true, Ordering::Relaxed);
    poll_locked();
    IN_BG.store(false, Ordering::Relaxed);
    drop(g);
}

/// Se c'è un core di sistema oltre il core di avvio (da 8 core in su, vedi governor::split),
/// la rete gira lì in un ciclo continuo e l'interrupt del timer smette di occuparsene.
pub fn start_core(cores: u32) {
    if !BACKGROUND.load(Ordering::Relaxed) || ON.load(Ordering::Acquire) != 0 {
        return;
    }
    let sys = haiku_sched::governor::split(cores as usize).0.mask;
    let Some(c) = haiku_sched::cores::each(sys & !1).last() else { return };
    crate::idt::set_irq(NET_VEC, net_irq_isr as usize as u64);
    HALT.store(false, Ordering::Release);
    ON.store(c as u32, Ordering::Release);
    if crate::smp::POOL.submit(c, net_loop, 0) {
        crate::smp::wake();
        // In un colpo solo: il core della rete scrive già anche lui.
        puts(&alloc::format!("[ok] rete: gira sul core di sistema {c}\n"));
    } else {
        ON.store(0, Ordering::Release);
    }
}

/// Core logico col lavoro della rete (0 = nessuno), e la richiesta di lasciarlo.
static ON: AtomicU32 = AtomicU32::new(0);
static HALT: AtomicBool = AtomicBool::new(false);

/// Prima di spegnere i core (S3): quello della rete lascia il suo lavoro, che altrimenti andrebbe perso
/// col core, magari col lock in mano. Falso se non lo lascia entro 1 s.
pub fn sleep() -> bool {
    let c = ON.load(Ordering::Acquire) as usize;
    if c == 0 {
        return true;
    }
    HALT.store(true, Ordering::Release);
    let end = timer::now_us() + 1_000_000;
    while crate::smp::POOL.take(c).is_none() {
        if timer::now_us() > end {
            HALT.store(false, Ordering::Release);
            return false;
        }
        crate::smp::wake_one(c as u32);
        core::hint::spin_loop();
    }
    ON.store(0, Ordering::Release);
    true
}

/// Prova dopo S3: la rete gira di nuovo sul suo core (vero anche se non ne ha uno).
#[cfg(feature = "prova-s3")]
pub fn core_alive() -> bool {
    let (t0, end) = (LAST_POLL.load(Ordering::Relaxed), timer::now_us() + 1_000_000);
    while ON.load(Ordering::Acquire) != 0 && (NET_CORE.load(Ordering::Acquire) == 0 || LAST_POLL.load(Ordering::Relaxed) == t0) {
        if timer::now_us() > end {
            return false;
        }
        core::hint::spin_loop();
    }
    true
}

/// Il lavoro del core di rete. Con traffico gira senza sosta; senza traffico dorme (`hlt`) fino
/// al prossimo IPI: il core di avvio ne manda uno a ogni tick del timer (1 ms), quindi a riposo la
/// rete risponde entro 1 ms. Sveglia dagli interrupt delle schede (MSI): da fare.
fn net_loop(_: usize) -> usize {
    let me = core_id();
    // Gli interrupt di ricezione arrivano qui, dove la rete gira.
    let route = || {
        let _g = NET.enter();
        let ifs = ifaces();
        let n = ifs.iter_mut().map(|i| i.link.nic.port.route_irq(me, NET_VEC as u8)).filter(|&ok| ok).count();
        ALL_IRQ.store(n == ifs.len(), Ordering::Relaxed);
        n
    };
    REROUTE.store(false, Ordering::SeqCst);
    let routed = route();
    NET_CORE.store(crate::idt::cpu() as u32 + 1, Ordering::Release);
    puts(&alloc::format!("[ok] rete: schede che svegliano il core da sole: {routed}\n"));
    let start = timer::now_us();
    let mut reported = false;
    while !HALT.load(Ordering::Acquire) {
        if REROUTE.swap(false, Ordering::SeqCst) {
            route();
        }
        let before = FRAMES.load(Ordering::Relaxed);
        let changed = {
            let _g = NET.enter();
            poll_locked()
        };
        if changed || FRAMES.load(Ordering::Relaxed) != before {
            continue;
        }
        let t = timer::now_us();
        let _t = misure::riposo();
        // SAFETY: interrupt abilitati solo per l'attesa: l'IPI di risveglio fa solo EOI.
        unsafe { core::arch::asm!("sti", "hlt", "cli", options(nomem, nostack)) };
        IDLE_US.fetch_add((timer::now_us() - t) as i64, Ordering::Relaxed);
        if !reported && timer::now_us() - start >= 30_000_000 {
            reported = true;
            let pct = IDLE_US.load(Ordering::Relaxed) as u64 * 100 / (timer::now_us() - start);
            let irqs = NET_IRQS.load(Ordering::Relaxed);
            puts(&alloc::format!("[ok] rete: core di rete a riposo il {pct}% del tempo nei primi 30 s, interrupt dalle schede: {irqs}\n"));
        }
    }
    NET_CORE.store(0, Ordering::Release);
    0
}

/// Dal timer del core di avvio: sveglia il core di rete (se c'è) una volta per tick.
/// Se tutte le schede svegliano il core da sole, basta un colpo ogni 10 ms per i tempi dei protocolli.
pub fn kick_core() {
    let nc = NET_CORE.load(Ordering::Relaxed);
    static TICK: AtomicU32 = AtomicU32::new(0);
    let t = TICK.fetch_add(1, Ordering::Relaxed);
    if nc != 0 && (!ALL_IRQ.load(Ordering::Relaxed) || t % 10 == 0) {
        // Numero logico, non `nc - 1`: l'ID APIC è un altro numero.
        crate::smp::wake_one(ON.load(Ordering::Relaxed));
    }
}

/// Esegue `f` sulla rete in uscita.
pub fn with_default<R>(f: impl FnOnce(&mut Iface) -> R) -> Option<R> {
    with(uplink()?, f)
}

/// Fa girare tutte le interfacce (timer TCP, rinnovo DHCP, inoltro dell'hotspot, sonde ARP).
/// Da chiamare nel ciclo principale.
pub fn poll_all() {
    // Con il core di rete attivo ci pensa lui: gli altri non contendono il lock.
    let nc = NET_CORE.load(Ordering::Acquire);
    if nc != 0 && nc != crate::idt::cpu() as u32 + 1 {
        return;
    }
    let _g = NET.enter();
    poll_locked();
}

/// Un giro; vero se qualche socket ha cambiato stato.
fn poll_locked() -> bool {
    let _t = misure::per(0, misure::RETE);
    let now = now_ms();
    LAST_POLL.store(now, Ordering::Relaxed);
    let mut changed = false;
    for i in ifaces().iter_mut() {
        changed |= i.link.poll(now);
        probe(i, now);
    }
    fuse_sync(now);
    crate::hotspot::flush(ifaces());
    changed
}

/// Chiede al gateway "chi sei?" ogni 2 s: la risposta dice che la rete funziona davvero
/// (oltre il cavo), anche quando la scheda crede di essere collegata.
fn probe(i: &mut Iface, now: i64) {
    let Some(l) = i.link.lease else { return };
    let Some(gw) = l.router else { return };
    let nic = &mut i.link.nic;
    if nic.gw != Some(gw) {
        nic.gw = Some(gw);
        nic.gw_seen_ms = now; // appena configurata via DHCP: il gateway ha appena risposto
    }
    if now - nic.probe_ms >= PROBE_MS {
        nic.probe_ms = now;
        let mut f = [0u8; ARP_LEN];
        Arp::request(nic.port.mac(), l.ip, gw).write(&mut f);
        nic.port.tx(&f);
    }
}

/// Prova in QEMU: per 120 s segue la rete in uscita e stampa ogni cambio (lo script stacca e
/// riattacca il cavo virtuale della prima scheda).
pub fn uplink_test() {
    let end = now_ms() + 120_000;
    let mut cur = None;
    while now_ms() < end {
        poll_all();
        let u = uplink();
        if u != cur {
            cur = u;
            puts("[ok] uplink: ");
            puts(u.map_or("nessuna", |n| ifaces()[n].name));
            puts("\n");
        }
    }
}

/// Il core che si occupa solo della rete.
pub fn core() -> Option<usize> {
    (NET_CORE.load(Ordering::Relaxed) as usize).checked_sub(1)
}

/// Per il Monitor attività: ogni scheda, che cos'è, se è collegata, byte ricevuti e mandati.
pub fn conta(mut f: impl FnMut(&str, &str, bool, u64, u64)) {
    for i in fusion() {
        let Some(&[da, a]) = ifaces().iter().find(|x| x.name == i.name).map(|x| x.link.nic.port.byte()).as_ref() else { continue };
        let tipo = match i.medium {
            Medium::Usb => "USB",
            Medium::Wifi => "Wi-Fi",
            Medium::Tunnel => "tunnel",
            Medium::Cellular => "rete mobile",
            Medium::Cable => "cavo",
        };
        f(i.name, tipo, i.healthy, da, a);
    }
}

/// Tutte le interfacce (per l'hotspot).
pub fn all() -> &'static mut Vec<Iface> {
    ifaces()
}

pub fn put_mac(m: [u8; 6]) {
    const H: &[u8; 16] = b"0123456789abcdef";
    for (i, b) in m.iter().enumerate() {
        if i > 0 {
            puts(":");
        }
        let s = [H[(b >> 4) as usize], H[(b & 15) as usize]];
        puts(core::str::from_utf8(&s).unwrap_or("??"));
    }
}

pub fn put_ip(ip: [u8; 4]) {
    for (i, b) in ip.iter().enumerate() {
        if i > 0 {
            puts(".");
        }
        put_dec(*b as u32);
    }
}
