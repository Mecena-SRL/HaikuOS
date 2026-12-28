//! Capability PCI Express: tipo di porta, collegamento (velocità fino a Gen 6, larghezza) e slot.
//! Scostamenti dalla capability (PCIe Base Spec, §7.5.3).
use crate::{Bdf, Config};

pub const CAPS: u16 = 0x02;
pub const DEV_CAP: u16 = 0x04;
pub const DEV_CTL: u16 = 0x08;
pub const LINK_CAP: u16 = 0x0C;
pub const LINK_CTL: u16 = 0x10;
pub const LINK_STA: u16 = 0x12;
pub const SLOT_CAP: u16 = 0x14;
pub const SLOT_CTL: u16 = 0x18;
pub const SLOT_STA: u16 = 0x1A;
pub const LINK_CAP2: u16 = 0x2C;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Port {
    Endpoint,
    LegacyEndpoint,
    RootPort,
    Upstream,
    Downstream,
    PcieToPci,
    PciToPcie,
    RcIntegrated,
    RcEventCollector,
    Unknown(u8),
}

impl Port {
    pub fn from_caps(caps: u16) -> Self {
        match (caps >> 4) & 0xF {
            0 => Port::Endpoint,
            1 => Port::LegacyEndpoint,
            4 => Port::RootPort,
            5 => Port::Upstream,
            6 => Port::Downstream,
            7 => Port::PcieToPci,
            8 => Port::PciToPcie,
            9 => Port::RcIntegrated,
            10 => Port::RcEventCollector,
            n => Port::Unknown(n as u8),
        }
    }
    /// Porte a valle: possono avere uno slot (root port e porte a valle degli switch).
    pub fn downstream(self) -> bool {
        matches!(self, Port::RootPort | Port::Downstream)
    }
    pub fn name(self) -> &'static str {
        match self {
            Port::Endpoint => "endpoint",
            Port::LegacyEndpoint => "endpoint legacy",
            Port::RootPort => "root port",
            Port::Upstream => "switch (monte)",
            Port::Downstream => "switch (valle)",
            Port::PcieToPci => "ponte PCIe-PCI",
            Port::PciToPcie => "ponte PCI-PCIe",
            Port::RcIntegrated => "integrato",
            Port::RcEventCollector => "raccoglitore eventi",
            Port::Unknown(_) => "sconosciuto",
        }
    }
}

/// Generazione del collegamento. Gen 7 (128 GT/s) è nella specifica 7.0: **da verificare** su hardware.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Gen {
    G1 = 1,
    G2,
    G3,
    G4,
    G5,
    G6,
    G7,
}

const GENS: [Gen; 7] = [Gen::G1, Gen::G2, Gen::G3, Gen::G4, Gen::G5, Gen::G6, Gen::G7];

impl Gen {
    /// Velocità per corsia in decimi di GT/s (2.5 GT/s = 25).
    pub fn gt_tenths(self) -> u32 {
        [25, 50, 80, 160, 320, 640, 1280][self as usize - 1]
    }
    /// Codifica: 8b/10b (Gen 1-2), 128b/130b (Gen 3-5), FLIT con PAM4 (Gen 6+).
    pub fn encoding(self) -> &'static str {
        match self {
            Gen::G1 | Gen::G2 => "8b/10b",
            Gen::G3 | Gen::G4 | Gen::G5 => "128b/130b",
            _ => "FLIT PAM4",
        }
    }
    /// Banda grezza dopo la codifica, in MB/s per corsia e per direzione. In modo FLIT si conta
    /// 242/256 (dati + CRC su 256 byte): valore **da verificare**, il payload utile è minore.
    pub fn mbps_per_lane(self) -> u32 {
        let bits = self.gt_tenths() as u64 * 100_000_000; // bit/s
        let (n, d) = match self {
            Gen::G1 | Gen::G2 => (8, 10),
            Gen::G3 | Gen::G4 | Gen::G5 => (128, 130),
            _ => (242, 256),
        };
        (bits * n / d / 8 / 1_000_000) as u32
    }
}

/// Codice di velocità (Link Status/Capabilities bit 3:0). Il codice N indica il bit N-1 del vettore
/// delle velocità supportate (Link Capabilities 2, bit 7:1); senza vettore (porte vecchie) N = Gen N.
pub fn speed(code: u8, cap2: u32) -> Option<Gen> {
    if code == 0 {
        return None;
    }
    let vector = (cap2 >> 1) & 0x7F;
    if vector == 0 {
        return GENS.get(code as usize - 1).copied();
    }
    // Bit (code - 1) del vettore: è il code-esimo bit acceso, contato dal basso.
    let mut seen = 0;
    for (i, g) in GENS.iter().enumerate() {
        if vector & (1 << i) != 0 {
            seen += 1;
            if seen == code {
                return Some(*g);
            }
        }
    }
    None
}

/// Larghezza (numero di corsie) dai bit 9:4. Valori validi: 1, 2, 4, 8, 12, 16, 32.
pub fn width(reg: u32) -> u8 {
    ((reg >> 4) & 0x3F) as u8
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    pub max_gen: Option<Gen>,
    pub max_width: u8,
    pub gen: Option<Gen>,
    pub width: u8,
    /// Data Link Layer Link Active (stato reale del collegamento), se la porta lo riporta.
    pub active: Option<bool>,
    pub training: bool,
}

impl Link {
    pub fn decode(cap: u32, sta: u16, cap2: u32) -> Self {
        Link {
            max_gen: speed(cap as u8 & 0xF, cap2),
            max_width: width(cap),
            gen: speed(sta as u8 & 0xF, cap2),
            width: width(sta as u32),
            active: (cap & 1 << 20 != 0).then_some(sta & 1 << 13 != 0),
            training: sta & 1 << 11 != 0,
        }
    }
    /// Banda attuale in MB/s per direzione (0 se il collegamento è giù).
    pub fn mbps(&self) -> u32 {
        self.gen.map_or(0, |g| g.mbps_per_lane() * self.width as u32)
    }
    /// Il collegamento va sotto le sue possibilità (velocità o corsie ridotte).
    pub fn degraded(&self) -> bool {
        self.gen < self.max_gen || self.width < self.max_width
    }
}

/// Slot Capabilities.
pub mod slot {
    pub const ATTN_BUTTON: u32 = 1 << 0;
    pub const POWER_CTL: u32 = 1 << 1;
    pub const MRL_SENSOR: u32 = 1 << 2;
    pub const ATTN_IND: u32 = 1 << 3;
    pub const POWER_IND: u32 = 1 << 4;
    pub const SURPRISE: u32 = 1 << 5;
    pub const HOTPLUG: u32 = 1 << 6;
    pub const NO_CMD_COMPLETE: u32 = 1 << 18;
    pub fn number(cap: u32) -> u16 {
        (cap >> 19) as u16
    }
    // Slot Control.
    pub const C_ATTN_EN: u16 = 1 << 0;
    pub const C_PRESENCE_EN: u16 = 1 << 3;
    pub const C_CMD_EN: u16 = 1 << 4;
    pub const C_HP_INT_EN: u16 = 1 << 5;
    pub const C_ATTN_IND: u16 = 3 << 6;
    pub const C_POWER_IND: u16 = 3 << 8;
    pub const C_POWER_OFF: u16 = 1 << 10;
    pub const C_DLL_EN: u16 = 1 << 12;
    /// Indicatori: 01 acceso, 10 lampeggia, 11 spento.
    pub const IND_ON: u16 = 1;
    pub const IND_BLINK: u16 = 2;
    pub const IND_OFF: u16 = 3;
    // Slot Status: i bit 0..4 e 8 si cancellano scrivendo 1.
    pub const S_ATTN: u16 = 1 << 0;
    pub const S_POWER_FAULT: u16 = 1 << 1;
    pub const S_MRL_CHANGED: u16 = 1 << 2;
    pub const S_PRESENCE_CHANGED: u16 = 1 << 3;
    pub const S_CMD_DONE: u16 = 1 << 4;
    pub const S_MRL_OPEN: u16 = 1 << 5;
    pub const S_PRESENT: u16 = 1 << 6;
    pub const S_DLL_CHANGED: u16 = 1 << 8;
    pub const S_EVENTS: u16 = S_ATTN | S_POWER_FAULT | S_MRL_CHANGED | S_PRESENCE_CHANGED | S_CMD_DONE | S_DLL_CHANGED;
}

/// Lettura della capability PCIe di una funzione.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Express {
    pub at: u16,
    pub port: Port,
    pub version: u8,
    pub slot_implemented: bool,
    /// Numero del vettore MSI/MSI-X usato per gli eventi della porta (hotplug compreso).
    pub irq_msg: u8,
    pub link: Link,
    pub slot_cap: u32,
}

impl Express {
    pub fn read(c: &mut impl Config, d: Bdf, at: u16) -> Self {
        let caps = c.read16(d, at + CAPS);
        let version = caps as u8 & 0xF;
        let port = Port::from_caps(caps);
        let slot_implemented = caps & 1 << 8 != 0 && port.downstream();
        // I registri "2" esistono dalla versione 2 della capability.
        let cap2 = if version >= 2 { c.read32(d, at + LINK_CAP2) } else { 0 };
        let link = Link::decode(c.read32(d, at + LINK_CAP), c.read16(d, at + LINK_STA), cap2);
        let slot_cap = if slot_implemented { c.read32(d, at + SLOT_CAP) } else { 0 };
        Express { at, port, version, slot_implemented, irq_msg: ((caps >> 9) & 0x1F) as u8, link, slot_cap }
    }
    /// Porta con slot capace di hotplug: tutto ciò che sta sotto può arrivare da fuori.
    pub fn hotplug(&self) -> bool {
        self.slot_implemented && self.slot_cap & slot::HOTPLUG != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn velocita_fino_a_gen6() {
        // Porta Gen 6 x16 con vettore completo (bit 1..6).
        let cap2 = 0b0111_1110;
        for (code, g) in [(1, Gen::G1), (3, Gen::G3), (5, Gen::G5), (6, Gen::G6)] {
            assert_eq!(speed(code, cap2), Some(g));
        }
        // Senza vettore: codice = generazione.
        assert_eq!(speed(4, 0), Some(Gen::G4));
        assert_eq!(speed(0, cap2), None);
        // Vettore con buchi (solo 2.5 e 8 GT/s): il codice 2 è il secondo bit acceso = Gen 3.
        assert_eq!(speed(2, 0b1010), Some(Gen::G3));
        assert_eq!(speed(3, 0b1010), None);
        assert_eq!(Gen::G6.gt_tenths(), 640);
        assert_eq!(Gen::G6.encoding(), "FLIT PAM4");
    }

    #[test]
    fn banda_per_corsia() {
        assert_eq!(Gen::G1.mbps_per_lane(), 250);
        assert_eq!(Gen::G2.mbps_per_lane(), 500);
        assert_eq!(Gen::G3.mbps_per_lane(), 984);
        assert_eq!(Gen::G4.mbps_per_lane(), 1969);
        assert_eq!(Gen::G5.mbps_per_lane(), 3938);
        assert_eq!(Gen::G6.mbps_per_lane(), 7562);
    }

    #[test]
    fn collegamento_ridotto() {
        // Capacità Gen 4 x16 con DLL attivo riportabile; stato Gen 3 x4, attivo.
        let cap = 4 | 16 << 4 | 1 << 20;
        let sta = 3 | 4 << 4 | 1 << 13;
        let l = Link::decode(cap, sta, 0b11110);
        assert_eq!((l.max_gen, l.max_width, l.gen, l.width, l.active), (Some(Gen::G4), 16, Some(Gen::G3), 4, Some(true)));
        assert!(l.degraded());
        assert_eq!(l.mbps(), 984 * 4);
    }

    #[test]
    fn porta_con_slot() {
        use crate::fake::Fake;
        let mut f = Fake::new();
        let d = Bdf::new(0, 1, 0);
        f.bridge(d, 1, 1);
        f.set16(d, 0x40 + CAPS, 2 | 4 << 4 | 1 << 8 | 3 << 9);
        f.set32(d, 0x40 + SLOT_CAP, slot::HOTPLUG | slot::ATTN_BUTTON | slot::POWER_CTL | 7 << 19);
        let e = Express::read(&mut f, d, 0x40);
        assert_eq!((e.port, e.slot_implemented, e.irq_msg), (Port::RootPort, true, 3));
        assert!(e.hotplug());
        assert_eq!(slot::number(e.slot_cap), 7);
    }
}
