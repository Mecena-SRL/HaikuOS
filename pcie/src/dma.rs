//! Politica del DMA. Un dispositivo esterno (dietro una porta hotplug: Thunderbolt, USB4, slot
//! dei server) non deve leggere la memoria del sistema.
//!
//! - Con IOMMU: parte senza accesso (nessuna pagina nel suo dominio); il monolite concede
//!   finestre (`Grants::grant`) e le riprende tutte alla rimozione (`revoke`).
//! - Senza IOMMU: fail closed. Bus master spento sul dispositivo e sulla porta (che così non
//!   inoltra verso la memoria), nessun driver.
//! - Interni presenti all'avvio: come prima (dominio di base in identità). Da restringere.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    Internal,
    External,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Dominio di base del sistema (identità).
    Base,
    /// Dominio proprio, solo le finestre concesse (all'inizio nessuna).
    Windows,
    /// Nessun DMA: bus master spento.
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decision {
    pub access: Access,
    /// Il bus master del dispositivo può essere acceso dal driver.
    pub bus_master: bool,
    /// La porta a monte inoltra le richieste del dispositivo verso la memoria.
    pub port_forwards: bool,
    /// Il driver può partire (piano dei microkernel).
    pub driver: bool,
}

/// Esterno se una porta hotplug sta sopra il dispositivo, o se il firmware dichiara la porta
/// rivolta all'esterno (ACPI `ExternalFacingPort`, `external_port`).
pub fn classify(behind_hotplug: bool, external_port: bool) -> Placement {
    if behind_hotplug || external_port { Placement::External } else { Placement::Internal }
}

pub fn decide(p: Placement, iommu: bool) -> Decision {
    match (p, iommu) {
        (Placement::Internal, _) => Decision { access: Access::Base, bus_master: true, port_forwards: true, driver: true },
        (Placement::External, true) => Decision { access: Access::Windows, bus_master: true, port_forwards: true, driver: true },
        (Placement::External, false) => Decision { access: Access::Off, bus_master: false, port_forwards: false, driver: false },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grant {
    /// Requester id del dispositivo.
    pub rid: u16,
    /// Indirizzo visto dal dispositivo.
    pub iova: u64,
    pub phys: u64,
    pub len: u64,
    pub write: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrantError {
    Full,
    /// Non allineato a 4 KB o lunghezza zero.
    Unaligned,
    /// Sovrappone una finestra già data allo stesso dispositivo.
    Overlap,
    /// Oltre la quota di pagine del dispositivo.
    Quota,
}

/// Registro delle finestre concesse, a capacità fissa. La quota è in pagine da 4 KB per dispositivo.
pub struct Grants<const N: usize> {
    g: [Option<Grant>; N],
    pub quota_pages: u64,
}

impl<const N: usize> Grants<N> {
    pub const fn new(quota_pages: u64) -> Self {
        Grants { g: [None; N], quota_pages }
    }

    pub fn pages(&self, rid: u16) -> u64 {
        self.of(rid).map(|g| g.len / 4096).sum()
    }

    pub fn of(&self, rid: u16) -> impl Iterator<Item = &Grant> {
        self.g.iter().flatten().filter(move |g| g.rid == rid)
    }

    pub fn grant(&mut self, w: Grant) -> Result<(), GrantError> {
        if w.len == 0 || (w.iova | w.phys | w.len) & 0xFFF != 0 {
            return Err(GrantError::Unaligned);
        }
        if self.of(w.rid).any(|g| w.iova < g.iova + g.len && g.iova < w.iova + w.len) {
            return Err(GrantError::Overlap);
        }
        if self.pages(w.rid) + w.len / 4096 > self.quota_pages {
            return Err(GrantError::Quota);
        }
        let slot = self.g.iter_mut().find(|s| s.is_none()).ok_or(GrantError::Full)?;
        *slot = Some(w);
        Ok(())
    }

    /// Toglie la finestra che inizia a `iova`.
    pub fn take(&mut self, rid: u16, iova: u64) -> Option<Grant> {
        let s = self.g.iter_mut().find(|s| s.is_some_and(|g| g.rid == rid && g.iova == iova))?;
        s.take()
    }

    /// Revoca tutto: chiama `undo` per ogni finestra (smappare, azzerare, liberare). Quante erano.
    pub fn revoke(&mut self, rid: u16, mut undo: impl FnMut(&Grant)) -> usize {
        let mut n = 0;
        for s in self.g.iter_mut() {
            if let Some(g) = s.filter(|g| g.rid == rid) {
                undo(&g);
                *s = None;
                n += 1;
            }
        }
        n
    }

    /// Traduzione come la farebbe l'IOMMU del dominio del dispositivo (per i test e i controlli).
    pub fn translate(&self, rid: u16, iova: u64, write: bool) -> Option<u64> {
        self.of(rid)
            .find(|g| (g.iova..g.iova + g.len).contains(&iova) && (g.write || !write))
            .map(|g| g.phys + (iova - g.iova))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decisioni() {
        assert_eq!(classify(true, false), Placement::External);
        assert_eq!(classify(false, true), Placement::External);
        assert_eq!(classify(false, false), Placement::Internal);
        let off = decide(Placement::External, false);
        assert_eq!((off.access, off.bus_master, off.port_forwards, off.driver), (Access::Off, false, false, false));
        let w = decide(Placement::External, true);
        assert_eq!((w.access, w.driver), (Access::Windows, true));
        assert_eq!(decide(Placement::Internal, false).access, Access::Base);
    }

    #[test]
    fn finestre_quota_e_revoca() {
        let mut g = Grants::<4>::new(4);
        let rid = 0x0100;
        assert_eq!(g.translate(rid, 0x10_0000, false), None, "all'inizio nulla");
        g.grant(Grant { rid, iova: 0x10_0000, phys: 0x7F0_0000, len: 0x2000, write: true }).unwrap();
        assert_eq!(g.translate(rid, 0x10_1008, true), Some(0x7F0_1008));
        assert_eq!(g.translate(rid, 0x10_2000, false), None);
        assert_eq!(g.translate(0x0200, 0x10_0000, false), None, "altro dispositivo");
        let bad = Grant { rid, iova: 0x10_1000, phys: 0, len: 0x1000, write: false };
        assert_eq!(g.grant(bad), Err(GrantError::Overlap));
        assert_eq!(g.grant(Grant { iova: 0x20_0000, len: 0x3000, ..bad }), Err(GrantError::Quota));
        assert_eq!(g.grant(Grant { iova: 0x20_0800, ..bad }), Err(GrantError::Unaligned));
        g.grant(Grant { iova: 0x20_0000, ..bad }).unwrap();
        assert_eq!(g.translate(rid, 0x20_0000, true), None, "sola lettura");
        assert_eq!(g.pages(rid), 3);
        let mut undone = Vec::new();
        assert_eq!(g.revoke(rid, |w| undone.push(w.iova)), 2);
        assert_eq!(undone, [0x10_0000, 0x20_0000]);
        assert_eq!((g.pages(rid), g.translate(rid, 0x10_0000, false)), (0, None));
    }
}
