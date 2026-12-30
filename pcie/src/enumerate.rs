//! Enumerazione completa: dal bus di partenza si scende dietro ogni bridge (in profondità), poi si
//! guardano i bus non ancora visti dell'intervallo (altri bus radice, es. pxb-pcie in QEMU).
//! I numeri di bus sono quelli del firmware; un bridge senza bus secondario si segnala.
use crate::caps::Caps;
use crate::express::Express;
use crate::{reg, Bdf, Config};

pub const NONE: u16 = u16::MAX;
const MAX_DEPTH: u8 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Function {
    pub bdf: Bdf,
    pub vendor: u16,
    pub device: u16,
    pub class: u8,
    pub sub: u8,
    pub prog_if: u8,
    /// Tipo di intestazione: 0 dispositivo, 1 bridge PCI-PCI, 2 CardBus.
    pub header: u8,
    /// Per i bridge: bus secondario e subordinato (0 = non configurato).
    pub secondary: u8,
    pub subordinate: u8,
    /// Indice del bridge padre in `Topology`, `NONE` sul bus radice.
    pub parent: u16,
    pub depth: u8,
    pub caps: Caps,
    pub express: Option<Express>,
}

impl Function {
    pub fn is_bridge(&self) -> bool {
        self.header == 1
    }
    /// Porta con slot hotplug.
    pub fn hotplug_port(&self) -> bool {
        self.express.is_some_and(|e| e.hotplug())
    }
}

/// Legge una funzione (o `None` se assente).
pub fn probe(c: &mut impl Config, d: Bdf) -> Option<Function> {
    let id = c.read32(d, reg::VENDOR);
    let vendor = id as u16;
    if vendor == 0xFFFF || vendor == 0 {
        return None;
    }
    let cls = c.read32(d, reg::CLASS);
    let header = c.read8(d, reg::HEADER) & 0x7F;
    let (secondary, subordinate) = if header == 1 {
        let b = c.read32(d, reg::BUSES);
        ((b >> 8) as u8, (b >> 16) as u8)
    } else {
        (0, 0)
    };
    let caps = Caps::read(c, d);
    let express = caps.express.map(|at| Express::read(c, d, at));
    Some(Function {
        bdf: d,
        vendor,
        device: (id >> 16) as u16,
        class: (cls >> 24) as u8,
        sub: (cls >> 16) as u8,
        prog_if: (cls >> 8) as u8,
        header,
        secondary,
        subordinate,
        parent: NONE,
        depth: 0,
        caps,
        express,
    })
}

/// Albero delle funzioni a capacità fissa `N`.
pub struct Topology<const N: usize> {
    fns: [Option<Function>; N],
    len: usize,
    seen: [u64; 4],
    /// Funzioni non salvate per mancanza di posto.
    pub dropped: u16,
    /// Bridge con bus secondario non assegnato dal firmware.
    pub unconfigured: u16,
}

impl<const N: usize> Default for Topology<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> Topology<N> {
    pub const fn new() -> Self {
        Topology { fns: [None; N], len: 0, seen: [0; 4], dropped: 0, unconfigured: 0 }
    }

    pub fn as_slice(&self) -> impl Iterator<Item = &Function> {
        self.fns[..self.len].iter().flatten()
    }
    pub fn len(&self) -> usize {
        self.as_slice().count()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn get(&self, i: u16) -> Option<&Function> {
        self.fns.get(i as usize)?.as_ref()
    }
    pub fn find(&self, d: Bdf) -> Option<u16> {
        (0..self.len).find(|&i| self.fns[i].is_some_and(|f| f.bdf == d)).map(|i| i as u16)
    }
    fn seen(&self, bus: u8) -> bool {
        self.seen[bus as usize / 64] & 1 << (bus % 64) != 0
    }
    fn mark(&mut self, bus: u8) {
        self.seen[bus as usize / 64] |= 1 << (bus % 64);
    }

    /// Enumerazione di tutto l'intervallo di bus `[first, last]` (quello di MCFG, o 0..=255).
    pub fn scan(&mut self, c: &mut impl Config, first: u8, last: u8) {
        self.scan_bus(c, first, NONE, 0, first, last);
        for bus in first..=last {
            if !self.seen(bus) && probe(c, Bdf::new(bus, 0, 0)).is_some() {
                self.scan_bus(c, bus, NONE, 0, first, last);
            }
        }
    }

    /// Enumera il bus secondario del bridge `port` (dopo un hotplug). Restituisce quante funzioni
    /// nuove ha trovato.
    pub fn rescan_below(&mut self, c: &mut impl Config, port: u16) -> usize {
        let Some(p) = self.get(port).copied() else { return 0 };
        if p.secondary == 0 || p.secondary <= p.bdf.bus {
            return 0;
        }
        let before = self.len();
        self.forget(p.secondary, p.subordinate);
        self.scan_bus(c, p.secondary, port, p.depth + 1, p.secondary, p.subordinate.max(p.secondary));
        self.len().saturating_sub(before)
    }

    /// Toglie le funzioni sui bus `[sec, sub]` (dispositivo rimosso) e chiama `gone` per ognuna.
    pub fn remove_below(&mut self, port: u16, mut gone: impl FnMut(&Function)) {
        let Some(p) = self.get(port).copied() else { return };
        for slot in self.fns[..self.len].iter_mut() {
            if let Some(f) = slot {
                if p.secondary != 0 && (p.secondary..=p.subordinate.max(p.secondary)).contains(&f.bdf.bus) {
                    gone(f);
                    *slot = None;
                }
            }
        }
        self.forget(p.secondary, p.subordinate);
    }

    fn forget(&mut self, sec: u8, sub: u8) {
        if sec == 0 {
            return;
        }
        for b in sec..=sub.max(sec) {
            self.seen[b as usize / 64] &= !(1 << (b % 64));
        }
    }

    fn push(&mut self, f: Function) -> Option<u16> {
        // Riusa i posti liberati da una rimozione.
        let i = (0..self.len).find(|&i| self.fns[i].is_none()).unwrap_or(self.len);
        if i >= N {
            self.dropped += 1;
            return None;
        }
        self.fns[i] = Some(f);
        self.len = self.len.max(i + 1);
        Some(i as u16)
    }

    fn scan_bus(&mut self, c: &mut impl Config, bus: u8, parent: u16, depth: u8, first: u8, last: u8) {
        if self.seen(bus) || depth > MAX_DEPTH {
            return;
        }
        self.mark(bus);
        for dev in 0..32u8 {
            let Some(f0) = probe(c, Bdf::new(bus, dev, 0)) else { continue };
            let multi = c.read8(f0.bdf, reg::HEADER) & 0x80 != 0;
            for func in 0..if multi { 8 } else { 1 } {
                let f = if func == 0 { Some(f0) } else { probe(c, Bdf::new(bus, dev, func)) };
                let Some(mut f) = f else { continue };
                f.parent = parent;
                f.depth = depth;
                let Some(i) = self.push(f) else { continue };
                if f.is_bridge() {
                    if f.secondary == 0 || f.secondary <= bus {
                        self.unconfigured += 1;
                    } else if (first..=last).contains(&f.secondary) {
                        self.scan_bus(c, f.secondary, i, depth + 1, first, last);
                    }
                }
            }
        }
    }

    /// Toglie tutto, per una nuova `scan`.
    pub fn clear(&mut self) {
        self.fns.iter_mut().for_each(|f| *f = None);
        (self.len, self.seen, self.dropped, self.unconfigured) = (0, [0; 4], 0, 0);
    }

    /// Funzione raggiunta dal bus `bus` coi passi (dispositivo, funzione) di `steps`.
    pub fn follow(&self, bus: u8, steps: &[(u8, u8)]) -> Option<u16> {
        let (mut bus, mut at) = (bus, None);
        for &(dev, func) in steps {
            let i = self.find(Bdf::new(bus, dev, func))?;
            at = Some(i);
            bus = self.get(i)?.secondary;
        }
        at
    }

    /// La porta `i` dà verso l'esterno del computer: ciò che c'è dietro, anche se era lì all'avvio, non è fidato.
    ///
    /// - `facing`: le porte dichiarate dal firmware (`ExternalFacingPort`).
    /// - `nhi`: riconosce un controller Thunderbolt o USB4.
    ///
    /// Un controller su scheda separata sta lui stesso dietro la porta dichiarata: allora il confine sono le sue
    /// porte con slot. Vale solo se il computer non ne ha uno sul bus 0: lì un dispositivo non può fingersi.
    pub fn outside(&self, i: u16, facing: &[u16], nhi: impl Fn(&Function) -> bool) -> bool {
        let Some(f) = self.get(i).filter(|f| f.is_bridge()) else { return false };
        if facing.contains(&i) {
            let inside = self.as_slice().any(|g| g.bdf.bus == 0 && nhi(g));
            let own = (0..self.len as u16).any(|k| self.get(k).is_some_and(&nhi) && self.ancestors(k).any(|a| a.bdf == f.bdf));
            return inside || !own;
        }
        f.hotplug_port() && f.caps.thunderbolt
    }

    /// Antenati di `i`, dal padre verso la radice.
    pub fn ancestors(&self, i: u16) -> impl Iterator<Item = &Function> {
        let mut at = self.get(i).map_or(NONE, |f| f.parent);
        core::iter::from_fn(move || {
            let f = self.get(at)?;
            at = f.parent;
            Some(f)
        })
    }

    /// Porta hotplug più vicina sopra `i` (indice), se c'è.
    pub fn hotplug_port_of(&self, i: u16) -> Option<u16> {
        let mut at = self.get(i)?.parent;
        while let Some(f) = self.get(at) {
            if f.hotplug_port() {
                return Some(at);
            }
            at = f.parent;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::Fake;

    /// Bus 0: host bridge, root port 00:01.0 -> bus 1 (switch a monte 01:00.0 -> bus 2 con due porte
    /// a valle -> bus 3 e 4), dispositivo multifunzione 00:1f.{0,2,3}. Endpoint su bus 3.
    pub(crate) fn albero() -> Fake {
        let mut f = Fake::new();
        f.add(Bdf::new(0, 0, 0), 0x8086, 0x29C0, 0x06_00_00, 0);
        f.bridge(Bdf::new(0, 1, 0), 1, 4);
        f.bridge(Bdf::new(1, 0, 0), 2, 4);
        f.bridge(Bdf::new(2, 0, 0), 3, 3);
        f.bridge(Bdf::new(2, 1, 0), 4, 4);
        f.add(Bdf::new(3, 0, 0), 0x144D, 0xA808, 0x01_08_02, 0);
        f.add(Bdf::new(0, 0x1F, 0), 0x8086, 0x2918, 0x06_01_00, 0x80);
        f.add(Bdf::new(0, 0x1F, 2), 0x8086, 0x2922, 0x01_06_01, 0);
        f.add(Bdf::new(0, 0x1F, 3), 0x8086, 0x2930, 0x0C_05_00, 0);
        // Bridge senza bus secondario (firmware che non l'ha configurato).
        f.bridge(Bdf::new(0, 2, 0), 0, 0);
        f
    }

    #[test]
    fn scende_dietro_switch_e_multifunzione() {
        let mut c = albero();
        let mut t = Topology::<32>::new();
        t.scan(&mut c, 0, 255);
        assert_eq!(t.len(), 10);
        assert_eq!(t.unconfigured, 1);
        let nvme = t.find(Bdf::new(3, 0, 0)).unwrap();
        let f = t.get(nvme).unwrap();
        assert_eq!((f.class, f.sub, f.depth), (1, 8, 3));
        let up: Vec<_> = t.ancestors(nvme).map(|f| f.bdf).collect();
        assert_eq!(up, [Bdf::new(2, 0, 0), Bdf::new(1, 0, 0), Bdf::new(0, 1, 0)]);
        assert!(t.find(Bdf::new(0, 0x1F, 3)).is_some());
        assert!(t.find(Bdf::new(0, 0x1F, 1)).is_none());
    }

    #[test]
    fn bus_radice_in_piu_e_capacita() {
        let mut c = albero();
        c.add(Bdf::new(0x80, 0, 0), 0x1B36, 0x000B, 0x06_00_00, 0); // secondo bus radice
        let mut t = Topology::<32>::new();
        t.scan(&mut c, 0, 255);
        assert!(t.find(Bdf::new(0x80, 0, 0)).is_some());
        let mut small = Topology::<4>::new();
        small.scan(&mut c, 0, 255);
        assert_eq!((small.len(), small.dropped), (4, 7));
    }

    #[test]
    fn hotplug_aggiunge_e_toglie() {
        let mut c = albero();
        let mut t = Topology::<32>::new();
        t.scan(&mut c, 0, 255);
        let port = t.find(Bdf::new(2, 1, 0)).unwrap();
        assert_eq!(t.rescan_below(&mut c, port), 0);
        c.add(Bdf::new(4, 0, 0), 0x1234, 0x11E8, 0x00_FF_00, 0);
        assert_eq!(t.rescan_below(&mut c, port), 1);
        let mut gone = Vec::new();
        t.remove_below(port, |f| gone.push(f.bdf));
        assert_eq!(gone, [Bdf::new(4, 0, 0)]);
        assert!(t.find(Bdf::new(4, 0, 0)).is_none());
        // Di nuovo dentro: riusa il posto libero.
        assert_eq!(t.rescan_below(&mut c, port), 1);
        assert_eq!(t.len(), 11);
    }

    #[test]
    fn porte_rivolte_all_esterno() {
        // Porta PCIe con slot hotplug, e il segno dei ponti Thunderbolt.
        fn slot(f: &mut Fake, d: Bdf) {
            f.set16(d, reg::STATUS, reg::STATUS_CAPS);
            f.set16(d, reg::CAP_PTR, 0x40);
            f.set32(d, 0x40, 0x0162_0010);
            f.set32(d, 0x54, 1 << 6);
            f.set32(d, 0x100, 0x0001_000B);
            f.set32(d, 0x104, 0x1234);
        }
        let nhi = |f: &Function| (f.class, f.sub) == (0x08, 0x80);
        let scan = |c: &mut Fake| {
            let mut t = Topology::<32>::new();
            t.scan(c, 0, 255);
            t
        };
        // Integrato: controller sul bus 0. Il dock dietro 00:01.0 ha ponti Thunderbolt e un controller finto.
        let mut c = albero();
        slot(&mut c, Bdf::new(2, 1, 0));
        c.add(Bdf::new(4, 0, 0), 0x8086, 0x15D2, 0x08_80_00, 0);
        c.add(Bdf::new(0, 0xD, 2), 0x8086, 0x9A1B, 0x08_80_00, 0);
        c.add(Bdf::new(0, 0xD, 0), 0x8086, 0x9A13, 0x0C_03_30, 0x80);
        let t = scan(&mut c);
        let root = t.follow(0, &[(1, 0)]).unwrap();
        assert!(t.outside(root, &[root], nhi));
        assert!(!t.outside(root, &[], nhi), "non dichiarata, e senza il segno Thunderbolt");
        // Su scheda separata: la porta dichiarata porta al controller, il confine è la sua porta con slot.
        c.fns.remove(&Bdf::new(0, 0xD, 2));
        let t = scan(&mut c);
        let root = t.follow(0, &[(1, 0)]).unwrap();
        let (down, plain) = (t.follow(0, &[(1, 0), (0, 0), (1, 0)]).unwrap(), t.follow(0, &[(1, 0), (0, 0), (0, 0)]).unwrap());
        assert_eq!(t.get(down).unwrap().bdf, Bdf::new(2, 1, 0));
        assert_eq!([root, down, plain].map(|i| t.outside(i, &[root], nhi)), [false, true, false]);
        // Presa dichiarata senza alcun controller: vale quel che dice il firmware.
        c.fns.remove(&Bdf::new(4, 0, 0));
        let t = scan(&mut c);
        assert!(t.outside(t.follow(0, &[(1, 0)]).unwrap(), &[root], nhi));
        // Il segno vale solo se il ponte è di Intel.
        c.set16(Bdf::new(2, 1, 0), reg::VENDOR, 0x104C);
        let t = scan(&mut c);
        assert!(!t.outside(t.find(Bdf::new(2, 1, 0)).unwrap(), &[], nhi));
        assert_eq!(t.follow(0, &[(9, 0)]), None);
    }

    #[test]
    fn pulita_e_rifatta() {
        let mut c = albero();
        let mut t = Topology::<32>::new();
        t.scan(&mut c, 0, 255);
        t.clear();
        assert!(t.is_empty());
        t.scan(&mut c, 0, 255);
        assert_eq!((t.len(), t.unconfigured), (10, 1));
    }

    #[test]
    fn bus_ciclico_non_blocca() {
        let mut c = Fake::new();
        c.bridge(Bdf::new(0, 1, 0), 1, 1);
        c.bridge(Bdf::new(1, 0, 0), 1, 1); // punta a se stesso: scartato (sec <= bus)
        let mut t = Topology::<8>::new();
        t.scan(&mut c, 0, 255);
        assert_eq!((t.len(), t.unconfigured), (2, 1));
    }
}
