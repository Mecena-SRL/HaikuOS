//! Tag delle richieste in volo: al massimo `depth` (≤ 64), ognuno con un numero 0..depth.
//! Il tag è il CID di NVMe e lo slot di comando di AHCI. Un tag torna libero solo al suo
//! completamento: così due richieste non usano mai lo stesso slot.

use crate::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tags {
    depth: u8,
    busy: u64,
}

impl Tags {
    /// `depth` fuori da 1..=64 si limita a quell'intervallo.
    pub const fn new(depth: u8) -> Tags {
        let d = if depth == 0 { 1 } else if depth > 64 { 64 } else { depth };
        Tags { depth: d, busy: 0 }
    }

    pub fn depth(&self) -> u8 {
        self.depth
    }

    /// Maschera dei tag in volo.
    pub fn busy(&self) -> u64 {
        self.busy
    }

    pub fn in_flight(&self) -> u32 {
        self.busy.count_ones()
    }

    pub fn is_full(&self) -> bool {
        self.in_flight() >= self.depth as u32
    }

    pub fn is_idle(&self) -> bool {
        self.busy == 0
    }

    /// Prende il tag libero più basso.
    pub fn take(&mut self) -> Option<u8> {
        let all = if self.depth == 64 { u64::MAX } else { (1u64 << self.depth) - 1 };
        let free = all & !self.busy;
        if free == 0 {
            return None;
        }
        let t = free.trailing_zeros() as u8;
        self.busy |= 1 << t;
        Some(t)
    }

    /// Libera i tag di `mask`. Un tag non in volo è un errore del controller (o del driver).
    pub fn release(&mut self, mask: u64) -> Result<u32, Error> {
        if mask & !self.busy != 0 {
            return Err(Error::BadTag);
        }
        self.busy &= !mask;
        Ok(mask.count_ones())
    }
}

/// AHCI: i comandi finiti sono quelli emessi che non risultano più attivi né in PxCI né in
/// PxSACT (con NCQ il disco spegne il bit di PxSACT; senza NCQ l'HBA spegne PxCI).
pub fn ahci_done(issued: u32, ci: u32, sact: u32) -> u32 {
    issued & !(ci | sact)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prende_e_libera() {
        let mut t = Tags::new(3);
        assert_eq!((t.take(), t.take(), t.take(), t.take()), (Some(0), Some(1), Some(2), None));
        assert!(t.is_full());
        assert_eq!(t.release(0b010), Ok(1));
        assert_eq!(t.take(), Some(1));
        assert_eq!(t.release(0b111), Ok(3));
        assert!(t.is_idle());
    }

    #[test]
    fn tag_non_in_volo() {
        let mut t = Tags::new(4);
        t.take();
        assert_eq!(t.release(0b10), Err(Error::BadTag));
        assert_eq!(t.busy(), 1);
    }

    #[test]
    fn profondita_limitata() {
        assert_eq!(Tags::new(0).depth(), 1);
        assert_eq!(Tags::new(200).depth(), 64);
        let mut t = Tags::new(64);
        for i in 0..64 {
            assert_eq!(t.take(), Some(i));
        }
        assert_eq!(t.take(), None);
    }

    #[test]
    fn completamenti_ahci() {
        // Emessi 0..3; il 1 è ancora in PxSACT, il 2 ancora in PxCI.
        assert_eq!(ahci_done(0b1111, 0b0100, 0b0010), 0b1001);
        assert_eq!(ahci_done(0, 0xFFFF_FFFF, 0), 0);
    }
}
