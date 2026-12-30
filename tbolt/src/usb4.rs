//! USB4 comandato dal sistema: AMD (dai Ryzen 6000), Intel da Lunar Lake, controller Thunderbolt 5.
//! Qui il sistema accende i router uno a uno, sente chi viene attaccato e staccato, e apre i
//! collegamenti: USB 3 da solo (vale come una presa USB), PCIe solo col permesso della persona.
//! Anche i dispositivi Thunderbolt 3 e precedenti, ma solo per il PCIe: l'USB ce l'hanno dentro.
//!
//! Gli schermi no: nessun driver video del sistema riconosce uno schermo attaccato dopo l'avvio. Per
//! questo, se il firmware ne ha già acceso uno da qui, [`Cm::new`] non tocca niente.
//!
//! Le attese sono limitate (mezzo secondo al massimo, di solito pochi ms); ciò che può durare di più,
//! il cavo che si allena, si riguarda a ogni [`Cm::poll`].
use crate::icm::Tunnel;
use crate::{Bus, Error, Nhi, HOPS, LANE, PCIE_DOWN, PCIE_UP, PORT, RX_OPTIONS, SWITCH, TX_OPTIONS};
use alloc::vec::Vec;

pub const USB3_DOWN: u32 = 0x20_0101;
pub const USB3_UP: u32 = 0x20_0102;
pub const DP_IN: u32 = 0x0E_0101;
pub const DP_OUT: u32 = 0x0E_0102;

/// Capacità di una porta.
pub const CAP_LANE: u32 = 1;
pub const CAP_ADAPTER: u32 = 4;
pub const CAP_USB4: u32 = 6;

pub const CAPS: usize = 0x3_9640;
pub const RESET: usize = 0x3_9898;

const INTEL: u16 = 0x8086;
/// Il primo HopID libero, e quello fisso delle porte PCIe e USB 3.
const FIRST_HOP: u16 = 8;
const LOOK_US: u64 = 100_000;
/// Sguardi a una porta che non si accende, uno ogni 100 ms.
const LOOKS: u8 = 20;
const WAIT_US: u64 = 500_000;
/// Livelli della catena: di più lo standard non ne ammette.
const DEPTH: usize = 6;

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// Uno schermo acceso dal firmware passa da qui.
    Screen,
    /// Il controller non risponde, o non è USB4.
    Silent,
    /// Il firmware non cede il comando.
    Firmware,
}

#[derive(Clone, Copy, Debug, Default)]
struct Port {
    kind: u32,
    /// Posizione delle capacità, 0 se mancano.
    lane: u16,
    adapter: u16,
    usb4: u16,
    max_hop: u16,
}

/// Posti in memoria chiesti da un router USB4 per ogni tipo di collegamento.
#[derive(Clone, Copy, Debug)]
struct Room {
    usb3: u32,
    aux: u32,
    video: u32,
    pcie: u32,
}

#[derive(Debug)]
struct Router {
    route: u64,
    up: u8,
    vendor: u16,
    device: u16,
    /// Versione USB4; 0 per i Thunderbolt 3 e precedenti.
    usb4: u8,
    /// Il cavo parla USB4 (e non Thunderbolt 3).
    link: bool,
    /// Le due corsie del cavo unite.
    wide: bool,
    ports: Vec<Port>,
    room: Option<Room>,
    /// 0 per il controller del PC.
    id: u32,
    pcie: Tunnel,
}

impl Router {
    fn is(&self, p: u8, kind: u32) -> bool {
        self.ports.get(p as usize).is_some_and(|q| q.kind == kind)
    }
    fn of(&self, kind: u32) -> impl Iterator<Item = u8> + '_ {
        (1..self.ports.len() as u8).filter(move |&p| self.is(p, kind))
    }
    /// Le prese: la prima corsia di ogni coppia, senza quella verso il PC.
    fn sockets(&self) -> Vec<u8> {
        let (mut out, mut p) = (Vec::new(), 1);
        while (p as usize) < self.ports.len() {
            if self.is(p, LANE) {
                let pair = self.is(p + 1, LANE);
                if p != self.up && !(pair && p + 1 == self.up) {
                    out.push(p);
                }
                p += pair as u8;
            }
            p += 1;
        }
        out
    }
}

/// Un passo di un percorso: dove si entra, con che HopID, e da dove si esce.
struct Step {
    route: u64,
    port: u8,
    hop: u16,
    out: u8,
    next: u16,
}

struct Link {
    kind: u32,
    /// Il dispositivo in fondo.
    child: u64,
    /// Porte PCIe o USB 3 ai due capi: del router sopra e del dispositivo.
    ends: [(u64, u8); 2],
    steps: [(u64, u8, u16); 4],
}

/// Un dispositivo attaccato, per chi lo mostra.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Device {
    /// Non cambia finché resta attaccato, e non torna a un altro.
    pub id: u32,
    pub route: u64,
    pub vendor: u16,
    pub device: u16,
    /// Falso se di PCIe non ha niente da offrire.
    pub pcie: bool,
    pub tunnel: Tunnel,
    pub usb3: bool,
}

pub struct Cm<B: Bus> {
    n: Nhi<B>,
    routers: Vec<Router>,
    links: Vec<Link>,
    /// Prese da guardare: strada, porta, sguardi rimasti.
    look: Vec<(u64, u8, u8)>,
    at: u64,
    id: u32,
    usb3: bool,
}

fn depth(route: u64) -> usize {
    (64 - route.leading_zeros()).div_ceil(8) as usize
}

/// La strada di chi è attaccato alla porta `p` di `route`.
fn below(route: u64, p: u8) -> u64 {
    route | (p as u64) << (8 * depth(route))
}

fn parent(route: u64) -> (u64, u8) {
    let at = 8 * (depth(route).max(1) - 1);
    (route & !(0xFF << at), (route >> at) as u8)
}

/// `route` è `top` o sta sotto.
fn under(route: u64, top: u64) -> bool {
    let d = 8 * depth(top);
    depth(top) <= depth(route) && (d == 0 || route & (u64::MAX >> (64 - d)) == top)
}

type R<T> = Result<T, Error>;

impl<B: Bus> Cm<B> {
    /// Prende il controller: cancella i collegamenti lasciati dal firmware e riparte da zero. Se non si
    /// può, ridà l'hardware com'era. `grant` chiede il comando al firmware, dopo aver guardato e prima di
    /// toccare: `None` se non lo cede, se no se si può portare l'USB 3.
    pub fn new(bus: B, grant: impl FnOnce() -> Option<bool>) -> Result<Cm<B>, (B, Refused)> {
        let mut c = Cm { n: Nhi::new(bus), routers: Vec::new(), links: Vec::new(), look: Vec::new(), at: 0, id: 0, usb3: false };
        match c.start(grant) {
            Ok(None) => Ok(c),
            Ok(Some(why)) => Err((c.stop(), why)),
            Err(_) => Err((c.stop(), Refused::Silent)),
        }
    }

    fn start(&mut self, grant: impl FnOnce() -> Option<bool>) -> R<Option<Refused>> {
        let mut h = [0; 5];
        self.n.read(0, SWITCH, 0, 0, &mut h)?;
        if h[4] >> 29 == 0 {
            return Ok(Some(Refused::Silent));
        }
        // Router già acceso dal firmware: prima di toccarlo si guarda se tiene uno schermo.
        if h[3] >> 31 != 0 {
            for p in 1..=(h[1] >> 14 & 0x3F) as u8 {
                let Ok(q) = self.port(0, p) else { continue };
                if q.kind == DP_IN && q.adapter != 0 && self.word(0, PORT, p, q.adapter)? >> 30 != 0 {
                    return Ok(Some(Refused::Screen));
                }
            }
        }
        match grant() {
            Some(usb3) => self.usb3 = usb3,
            None => return Ok(Some(Refused::Firmware)),
        }
        let fresh = self.n.bus.r32(CAPS) >> 16 & 0xFF >= 0x40;
        if fresh {
            // USB4 versione 2: si azzera tutto in una volta, anelli compresi.
            self.n.bus.w32(RESET, 1);
            let end = self.n.bus.now_us() + WAIT_US;
            while self.n.bus.r32(RESET) & 1 != 0 {
                if self.n.bus.now_us() > end {
                    return Err(Error::Timeout);
                }
            }
            self.n.start();
        }
        let up = self.enroll(0)?;
        self.routers.push(up);
        if !fresh {
            self.clear()?;
        }
        self.look = self.routers[0].sockets().into_iter().map(|p| (0, p, LOOKS)).collect();
        Ok(None)
    }

    /// Spegne porte e percorsi lasciati dal firmware nel controller, e fa ripartire i cavi.
    fn clear(&mut self) -> R<()> {
        for p in 1..self.routers[0].ports.len() as u8 {
            let q = self.routers[0].ports[p as usize];
            match q.kind {
                PCIE_DOWN | USB3_DOWN if q.adapter != 0 => self.power(0, p, false)?,
                LANE if q.usb4 != 0 && p != self.routers[0].up => {}
                _ => continue,
            }
            for hop in FIRST_HOP..=q.max_hop {
                self.unhop(0, p, hop)?;
            }
            if q.kind == LANE {
                let at = q.usb4 + 0x13;
                let v = self.word(0, PORT, p, at)?;
                self.n.write(0, PORT, p, at, &[v | 1])?;
                self.pause(10_000);
                self.n.write(0, PORT, p, at, &[v & !1])?;
            }
        }
        Ok(())
    }

    fn pause(&mut self, us: u64) {
        let end = self.n.bus.now_us() + us;
        while self.n.bus.now_us() < end {}
    }

    fn word(&mut self, route: u64, space: u8, port: u8, at: u16) -> R<u32> {
        let mut w = [0];
        self.n.read(route, space, port, at, &mut w)?;
        Ok(w[0])
    }

    fn change(&mut self, route: u64, space: u8, port: u8, at: u16, off: u32, on: u32) -> R<()> {
        let v = self.word(route, space, port, at)?;
        self.n.write(route, space, port, at, &[v & !off | on])
    }

    /// Aspetta che `at & mask` valga `want`.
    fn wait(&mut self, route: u64, space: u8, port: u8, at: u16, mask: u32, want: u32, us: u64) -> R<()> {
        let end = self.n.bus.now_us() + us;
        loop {
            if self.word(route, space, port, at)? & mask == want {
                return Ok(());
            }
            if self.n.bus.now_us() > end {
                return Err(Error::Timeout);
            }
        }
    }

    fn port(&mut self, route: u64, p: u8) -> R<Port> {
        let mut c = [0; 8];
        self.n.read(route, PORT, p, 0, &mut c)?;
        let mut q = Port { kind: c[2] & 0xFF_FFFF, max_hop: (c[5] & 0x7FF) as u16, ..Port::default() };
        let first = c[1] & 0xFF;
        match q.kind {
            LANE => {
                q.lane = self.n.cap(route, p, first, CAP_LANE).unwrap_or(0);
                q.usb4 = self.n.cap(route, p, first, CAP_USB4).unwrap_or(0);
            }
            PCIE_DOWN | PCIE_UP | USB3_DOWN | USB3_UP | DP_IN | DP_OUT => q.adapter = self.n.cap(route, p, first, CAP_ADAPTER).unwrap_or(0),
            _ => {}
        }
        Ok(q)
    }

    fn get(&self, route: u64) -> Option<&Router> {
        self.routers.iter().find(|r| r.route == route)
    }

    /// Dà la strada al router in fondo a `route` e legge che cosa ha.
    fn enroll(&mut self, route: u64) -> R<Router> {
        let mut h = [0; 5];
        let up = self.n.read(route, SWITCH, 0, 0, &mut h)?;
        let (vendor, device, usb4) = (h[0] as u16, (h[0] >> 16) as u16, (h[4] >> 29) as u8);
        let max = (h[1] >> 14 & 0x3F) as u8;
        h[1] = h[1] & !(0x3F << 8 | 7 << 20) | (up as u32) << 8 | (depth(route) as u32) << 20;
        h[2] = route as u32;
        h[3] = (route >> 32) as u32 & 0x7FFF_FFFF | 1 << 31;
        // Pausa fra gli avvisi, e la versione che parliamo: senza, un router USB4 nasconde metà di sé.
        h[4] = h[4] & !0xFFFF | match usb4 {
            0 => h[4] & 0xFF00 | 0xFF,
            1 => 0x100A,
            _ => 0x200A,
        };
        self.n.write(route, SWITCH, 0, 1, &h[1..5])?;
        let mut r = Router { route, up, vendor, device, usb4, link: false, wide: false, ports: Vec::new(), room: None, id: 0, pcie: Tunnel::Waiting };
        if usb4 == 0 {
            self.old_plugs(route, vendor, device, h[1] & 0xFF)?;
        } else if route != 0 {
            let (top, p) = parent(route);
            let (usb3, pcie, socket) = match self.get(top) {
                Some(t) => (t.of(USB3_DOWN).next().is_some(), t.of(PCIE_DOWN).next().is_some(), t.ports.get(p as usize).map_or(0, |q| q.usb4)),
                None => return Err(Error::Timeout),
            };
            r.link = socket != 0 && self.word(top, PORT, p, socket + 0x12)? >> 9 & 1 == 0;
            let own = self.word(route, SWITCH, 0, 6)? >> 18 & 1 != 0;
            // Che cosa il router può offrire: USB 3 dal cavo, PCIe, o il suo controller USB via PCIe.
            let usb = r.link && usb3 && self.usb3;
            let on = (usb as u32) << 25 | (pcie as u32) << 24 | ((pcie && own && !usb) as u32) << 26;
            self.change(route, SWITCH, 0, 5, 1 << 23, on)?;
            self.wait(route, SWITCH, 0, 6, 1 << 24, 1 << 24, WAIT_US)?;
        }
        r.ports.push(Port::default());
        for p in 1..=max {
            // Una porta che non risponde non esiste.
            let q = self.port(route, p).unwrap_or_default();
            if usb4 != 0 && q.kind != 0 {
                self.change(route, PORT, p, 5, 1 << 31, 0)?; // avvisa quando cambia
            }
            r.ports.push(q);
        }
        if usb4 != 0 {
            r.room = self.room(route).ok().flatten();
        }
        Ok(r)
    }

    /// Gli avvisi dei dispositivi Thunderbolt: accesi in una capacità del produttore.
    fn old_plugs(&mut self, route: u64, vendor: u16, device: u16, first: u32) -> R<()> {
        let mut at = first as u16;
        for _ in 0..16 {
            if at == 0 || vendor != INTEL {
                break;
            }
            let mut c = [0; 2];
            self.n.read(route, SWITCH, 0, at, &mut c)?;
            let (kind, id, len) = (c[0] >> 8 & 0xFF, c[0] >> 16 & 0xFF, c[0] >> 24);
            if (kind, id) == (5, 1) {
                // Gli Alpine Ridge tengono acceso l'avviso USB, che serve al loro controller.
                let usb = !matches!(device, 0x1576 | 0x1578 | 0x15C0 | 0x15D3 | 0x15DA);
                return self.change(route, SWITCH, 0, at + 1, 0x7C, (usb as u32) << 2);
            }
            at = if kind == 5 && len == 0 { c[1] as u16 } else { (c[0] & 0xFF) as u16 };
        }
        Ok(())
    }

    /// I posti in memoria che il router chiede (operazione 0x33); `None` se non lo dice.
    fn room(&mut self, route: u64) -> R<Option<Room>> {
        self.n.write(route, SWITCH, 0, 0x19, &[0])?;
        self.n.write(route, SWITCH, 0, 0x1A, &[1 << 31 | 0x33])?;
        self.wait(route, SWITCH, 0, 0x1A, 1 << 31, 0, WAIT_US)?;
        if self.word(route, SWITCH, 0, 0x1A)? >> 24 & 0x7F != 0 {
            return Ok(None);
        }
        let n = (self.word(route, SWITCH, 0, 0x19)? & 0xFF) as usize;
        let mut d = [0; 16];
        self.n.read(route, SWITCH, 0, 9, &mut d)?;
        let get = |id| d.iter().take(n).find(|w| *w & 0xFFFF == id).map(|w| w >> 16);
        Ok(match (get(1), get(4)) {
            (Some(usb3), Some(pcie)) => Some(Room { usb3, pcie, aux: get(2).unwrap_or(0), video: get(3).unwrap_or(0) }),
            _ => None,
        })
    }

    /// Ascolta gli avvisi e guarda le prese cambiate. Vero se l'elenco è cambiato.
    pub fn poll(&mut self) -> bool {
        let mut r = [0; 64];
        for _ in 0..crate::SLOTS {
            let Some((kind, len)) = self.n.recv(&mut r) else { break };
            self.n.notice(kind, &r, len);
        }
        let mut new = false;
        for (route, p, gone) in core::mem::take(&mut self.n.plugs) {
            // Strada e porta le scrive un dispositivo: valgono solo se sono una presa che conosciamo.
            if !self.get(route).is_some_and(|r| r.sockets().contains(&p)) {
                continue;
            }
            if !gone {
                self.watch(route, p);
            } else if self.get(below(route, p)).is_some() {
                // Subito, perché al suo posto può già esserci un altro.
                self.drop_below(below(route, p));
                new = true;
            }
        }
        let now = self.n.bus.now_us();
        if now < self.at || self.look.is_empty() {
            return new;
        }
        self.at = now + LOOK_US;
        for (route, p, left) in core::mem::take(&mut self.look) {
            if self.get(route).is_none() || self.get(below(route, p)).is_some() {
                continue;
            }
            if self.up(route, p) {
                new |= self.attach(route, p).is_ok();
            } else if left > 1 {
                self.look.push((route, p, left - 1));
            }
        }
        new
    }

    fn watch(&mut self, route: u64, p: u8) {
        self.look.retain(|l| (l.0, l.1) != (route, p));
        self.look.push((route, p, LOOKS));
    }

    /// Il cavo alla porta `p` è pronto.
    fn up(&mut self, route: u64, p: u8) -> bool {
        let at = self.get(route).map_or(0, |r| r.ports[p as usize].lane);
        at != 0 && self.word(route, PORT, p, at + 1).is_ok_and(|v| (2..=6).contains(&(v >> 26 & 0xF)))
    }

    /// Accende il router attaccato alla porta `p` di `top`, e ciò che gli serve per funzionare.
    fn attach(&mut self, top: u64, p: u8) -> R<()> {
        let route = below(top, p);
        if depth(route) > DEPTH {
            return Err(Error::Timeout);
        }
        let socket = self.get(top).ok_or(Error::Timeout)?.ports[p as usize].usb4;
        if socket != 0 {
            self.change(top, PORT, p, 4, 1 << 31, 0)?; // la porta parte chiusa a chiave
        }
        let mut r = self.enroll(route)?;
        r.wide = self.join(top, p, &r).unwrap_or(false);
        // «Configurato» ai due capi del cavo, poi il dispositivo intero.
        let own = r.ports.get(r.up as usize).map_or(0, |q| q.usb4);
        for (route, p, at) in [(top, p, socket), (route, r.up, own)] {
            if at != 0 {
                self.change(route, PORT, p, at + 0x13, 0, 1 << 3)?;
            }
        }
        if r.usb4 != 0 {
            self.change(route, SWITCH, 0, 5, 0, 1 << 31)?;
            self.wait(route, SWITCH, 0, 6, 1 << 25, 1 << 25, WAIT_US)?;
        }
        self.id += 1;
        r.id = self.id;
        let (usb, next) = (r.link && self.usb3, r.sockets());
        self.routers.push(r);
        if usb {
            // Senza USB 3 il resto funziona lo stesso.
            let _ = self.open(route, USB3_DOWN, USB3_UP);
        }
        for p in next {
            self.watch(route, p);
        }
        Ok(())
    }

    /// Unisce le due corsie del cavo, se ci sono e sono sveglie: doppia velocità.
    fn join(&mut self, top: u64, p: u8, r: &Router) -> R<bool> {
        let ends = [(r.route, r.up, r.ports.clone()), (top, p, self.get(top).map_or(Vec::new(), |t| t.ports.clone()))];
        for (route, p, ports) in &ends {
            let two = |p: u8| ports.get(p as usize).is_some_and(|q| q.kind == LANE && q.lane != 0);
            if !two(*p) || !two(p + 1) || self.word(*route, PORT, *p, ports[*p as usize].lane)? >> 20 & 2 == 0 {
                return Ok(false);
            }
        }
        let lane = |k: usize, i: u8| (ends[k].0, ends[k].1 + i, ends[k].2[(ends[k].1 + i) as usize].lane + 1);
        let (route, port, at) = lane(1, 0);
        // Già unite dal firmware, o cavo che nasce doppio (Thunderbolt 5).
        if self.word(route, PORT, port, at)? >> 20 & 0x3F != 1 {
            return Ok(true);
        }
        let (route, port, second) = lane(1, 1);
        self.wait(route, PORT, port, second, 0xF << 26, 2 << 26, LOOK_US)?;
        for k in 0..2 {
            for i in 0..2 {
                let (route, port, at) = lane(k, i);
                self.change(route, PORT, port, at, 3 << 4, 3 << 4)?;
            }
        }
        let (route, port, at) = lane(1, 0);
        self.change(route, PORT, port, at, 0, 1 << 15)?;
        let done = self.wait(route, PORT, port, at, 2 << 20, 2 << 20, LOOK_US);
        if done.is_err() {
            for k in 0..2 {
                for i in 0..2 {
                    let (route, port, at) = lane(k, i);
                    self.change(route, PORT, port, at, 3 << 4 | 1 << 15, 1 << 4)?;
                }
            }
        }
        Ok(done.is_ok())
    }

    /// Toglie il router `top` e tutto quello che ha sotto. Lui non risponde più; chi sta sopra sì.
    fn drop_below(&mut self, top: u64) {
        while let Some(i) = self.links.iter().rposition(|l| under(l.child, top)) {
            let l = self.links.remove(i);
            self.shut(&l, top);
        }
        self.routers.retain(|r| r.route == 0 || !under(r.route, top));
        self.look.retain(|l| !under(l.0, top));
        let (above, p) = parent(top);
        if let Some(at) = self.get(above).map(|r| r.ports[p as usize].usb4).filter(|&at| at != 0) {
            let _ = self.change(above, PORT, p, at + 0x13, 1 << 3, 0);
        }
    }

    /// Chiude un collegamento; ciò che sta sotto `gone` non c'è più e non si interpella.
    fn shut(&mut self, l: &Link, gone: u64) {
        for (route, p) in l.ends.into_iter().filter(|e| !under(e.0, gone)) {
            let _ = self.power(route, p, false);
        }
        for (route, p, hop) in l.steps.into_iter().filter(|e| !under(e.0, gone)) {
            let _ = self.unhop(route, p, hop);
        }
    }

    /// Accende o spegne una porta PCIe o USB 3.
    fn power(&mut self, route: u64, p: u8, on: bool) -> R<()> {
        // Durante l'avvio il router 0 è già in elenco.
        let q = self.get(route).ok_or(Error::Timeout)?.ports[p as usize];
        let valid = if matches!(q.kind, USB3_DOWN | USB3_UP) { 1 << 30 } else { 0 };
        self.n.write(route, PORT, p, q.adapter, &[(on as u32) << 31 | valid])
    }

    fn unhop(&mut self, route: u64, p: u8, hop: u16) -> R<()> {
        let mut w = [0; 2];
        self.n.read(route, HOPS, p, 2 * hop, &mut w)?;
        if w[0] >> 31 != 0 {
            self.n.write(route, HOPS, p, 2 * hop, &[w[0] & !(1 << 31), w[1]])?;
            // Finché i pacchetti in viaggio non sono usciti.
            self.wait(route, HOPS, p, 2 * hop + 1, 1 << 28, 0, WAIT_US)?;
        }
        Ok(())
    }

    /// Il primo HopID libero all'ingresso `p`.
    fn free(&self, route: u64, p: u8) -> Option<u16> {
        let max = self.get(route)?.ports[p as usize].max_hop;
        (FIRST_HOP..=max).find(|h| !self.links.iter().any(|l| l.steps.contains(&(route, p, *h))))
    }

    /// Posti da riservare all'ingresso di una corsia.
    fn credits(&mut self, route: u64, p: u8, kind: u32) -> R<u32> {
        let total = self.word(route, PORT, p, 4)? >> 20 & 0x3FF;
        let r = self.get(route).ok_or(Error::Timeout)?;
        // La larghezza del cavo la sa chi sta sotto.
        let wide = if p == r.up { r.wide } else { self.get(below(route, p)).is_some_and(|c| c.wide) };
        let Some(m) = r.room else { return Ok(if wide { 32 } else { 16 }) };
        if kind == USB3_DOWN {
            return Ok(m.usb3);
        }
        let own = (self.word(route, HOPS, p, 0)? >> 17 & 0x7F).max(2);
        let left = total.saturating_sub(own + m.usb3);
        // Il posto degli schermi resta libero.
        let video = m.aux + m.video;
        let screens = left.saturating_sub(m.pcie).checked_div(video).unwrap_or(0);
        let got = m.pcie.min(left - screens * video);
        if got < 6 { Err(Error::Timeout) } else { Ok(got) }
    }

    fn step(&mut self, s: &Step, kind: u32, first: bool) -> R<()> {
        self.unhop(s.route, s.port, s.hop)?;
        let mut old = [0; 2];
        self.n.read(s.route, HOPS, s.port, 2 * s.hop, &mut old)?;
        let r = self.get(s.route).ok_or(Error::Timeout)?;
        let lane = r.is(s.port, LANE);
        // Nelle porte PCIe e USB 3 di un router USB4 posti e controllo di flusso li decide lui.
        let (room, flow) = if lane {
            (self.credits(s.route, s.port, kind)? << 17, 1 << 24)
        } else if r.usb4 != 0 {
            (old[0] & 0x7F << 17, old[1] & 5 << 24)
        } else {
            (7 << 17, 1 << 24)
        };
        let weight = if kind == USB3_DOWN { 2 } else { 1 };
        let words = [s.next as u32 | (s.out as u32) << 11 | room | 1 << 31, weight | 3 << 8 | flow | (first as u32) << 25];
        self.n.write(s.route, HOPS, s.port, 2 * s.hop, &words)
    }

    /// La porta `kind` del router sopra per chi è attaccato alla presa `p`: quella con lo stesso numero
    /// d'ordine, così un dispositivo ritrova sempre la sua; se è occupata, la prima libera (solo PCIe).
    fn down(&self, top: u64, p: u8, kind: u32) -> Option<u8> {
        let r = self.get(top)?;
        let busy = |q: u8| self.links.iter().any(|l| l.ends[0] == (top, q));
        let same = r.sockets().iter().position(|&s| s == p).filter(|_| r.usb4 != 0).and_then(|i| r.of(kind).nth(i)).filter(|&q| !busy(q));
        same.or_else(|| r.of(kind).find(|&q| kind == PCIE_DOWN && !busy(q)))
    }

    /// Apre un collegamento fra il dispositivo `child` e il router sopra. Quattro passi, dall'ultimo al
    /// primo, poi le due porte.
    fn open(&mut self, child: u64, kind: u32, end: u32) -> R<()> {
        let (top, p) = parent(child);
        // Una catena vale solo se è intera.
        if top != 0 && !self.links.iter().any(|l| (l.child, l.kind) == (top, kind)) {
            return Err(Error::Timeout);
        }
        let none = Error::Timeout;
        let c = self.get(child).ok_or(none)?;
        let (up, e) = (c.up, c.of(end).next().ok_or(none)?);
        let d = self.down(top, p, kind).ok_or(none)?;
        let there = self.free(child, up).ok_or(none)?;
        let back = self.free(top, p).ok_or(none)?;
        let l = Link { kind, child, ends: [(top, d), (child, e)], steps: [(top, d, FIRST_HOP), (child, up, there), (child, e, FIRST_HOP), (top, p, back)] };
        let go = [
            Step { route: child, port: up, hop: there, out: e, next: FIRST_HOP },
            Step { route: top, port: d, hop: FIRST_HOP, out: p, next: there },
            Step { route: top, port: p, hop: back, out: d, next: FIRST_HOP },
            Step { route: child, port: e, hop: FIRST_HOP, out: up, next: back },
        ];
        let done = (|| {
            if kind == USB3_DOWN && top == 0 {
                self.band(d, child)?;
            }
            for (i, s) in go.iter().enumerate() {
                self.step(s, kind, i % 2 == 1)?;
            }
            // Il PCIe si accende dal fondo, l'USB 3 dal PC.
            let order = if kind == PCIE_DOWN { [(child, e), (top, d)] } else { [(top, d), (child, e)] };
            for (route, p) in order {
                self.power(route, p, true)?;
            }
            Ok(())
        })();
        if done.is_err() {
            self.shut(&l, u64::MAX); // più in fondo di tutti: nessuno è sparito
        } else {
            self.links.push(l);
        }
        done
    }

    /// Banda garantita all'USB 3 sul cavo: un quarto, al più 9 Gb/s. Il resto va a chi serve.
    fn band(&mut self, d: u8, child: u64) -> R<()> {
        let c = self.get(child).ok_or(Error::Timeout)?;
        let (wide, up, lane) = (c.wide, c.up, c.ports[c.up as usize].lane);
        let at = self.get(0).ok_or(Error::Timeout)?.ports[d as usize].adapter;
        let speed = match self.word(child, PORT, up, lane + 1)? >> 16 & 0xF {
            2 => 40_000,
            4 => 20_000,
            _ => 10_000,
        };
        let mbps = ((speed << wide as u32) * 9 / 40).min(9_000);
        self.change(0, PORT, d, at + 2, 0, 1 << 31)?;
        let done = (|| {
            self.wait(0, PORT, d, at + 1, 1 << 31, 1 << 31, WAIT_US)?;
            // Byte per microframe (125 µs), in unità di 512 << scala, su 12 bit: fino a 9 Gb/s basta scala 0.
            let units = (mbps * 125u32).div_ceil(512);
            self.n.write(0, PORT, d, at + 3, &[0])?;
            self.change(0, PORT, d, at + 2, 0xFF_FFFF, units << 12 | units)
        })();
        self.change(0, PORT, d, at + 2, 1 << 31, 0)?;
        done?;
        self.wait(0, PORT, d, at + 1, 1 << 31, 0, WAIT_US)
    }

    pub fn devices(&self) -> impl Iterator<Item = Device> + '_ {
        self.routers.iter().filter(|r| r.id != 0).map(|r| Device {
            id: r.id,
            route: r.route,
            vendor: r.vendor,
            device: r.device,
            pcie: r.of(PCIE_UP).next().is_some(),
            tunnel: r.pcie,
            usb3: self.links.iter().any(|l| (l.child, l.kind) == (r.route, USB3_DOWN)),
        })
    }

    /// La persona si fida del dispositivo `id`: si apre il PCIe. Falso se non aspettava, se quello a cui
    /// è attaccato non ha il permesso, o se non riesce.
    pub fn approve(&mut self, id: u32) -> bool {
        let Some(i) = self.routers.iter().position(|r| r.id == id && id != 0 && r.pcie != Tunnel::Open) else { return false };
        let ok = self.open(self.routers[i].route, PCIE_DOWN, PCIE_UP).is_ok();
        self.routers[i].pcie = if ok { Tunnel::Open } else { Tunnel::Waiting };
        ok
    }

    pub fn bus(&mut self) -> &mut B {
        &mut self.n.bus
    }

    /// Spegne gli anelli e ridà l'hardware. I collegamenti restano: li cancella il prossimo [`Cm::new`].
    pub fn stop(mut self) -> B {
        self.n.bus.w32(TX_OPTIONS, 0);
        self.n.bus.w32(RX_OPTIONS, 0);
        self.n.bus
    }
}
