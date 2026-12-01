//! Coppia di code submission/completion in memoria condivisa con il controller (modello NVMe).
//!
//! - SQ: il driver scrive in coda (`tail`) e lo comunica con il doorbell; il controller dice
//!   fin dove ha letto (`head`, nel campo SQHD di ogni completamento). Piena se tail+1 == head.
//! - CQ: il controller scrive; il driver riconosce le voci nuove dal bit di fase, che si
//!   inverte a ogni giro. Il driver comunica la testa letta con il doorbell.
//!
//! AHCI con NCQ usa lo stesso schema con 32 slot fissi: lì "SQ" sono gli slot di comando e i
//! completamenti si leggono da PxSACT/PxCI (`tags::ahci_done`).

/// Coda di invio (submission queue).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sq {
    size: u16,
    head: u16,
    tail: u16,
}

impl Sq {
    /// `size` voci (almeno 2: una resta sempre vuota per distinguere piena da vuota).
    pub const fn new(size: u16) -> Sq {
        Sq { size: if size < 2 { 2 } else { size }, head: 0, tail: 0 }
    }

    pub fn size(&self) -> u16 {
        self.size
    }

    /// Valore da scrivere nel doorbell di coda.
    pub fn tail(&self) -> u16 {
        self.tail
    }

    pub fn len(&self) -> u16 {
        (self.tail + self.size - self.head) % self.size
    }

    pub fn is_empty(&self) -> bool {
        self.head == self.tail
    }

    pub fn is_full(&self) -> bool {
        (self.tail + 1) % self.size == self.head
    }

    /// Riserva la prossima voce: torna l'indice dove scrivere il comando.
    pub fn push(&mut self) -> Option<u16> {
        if self.is_full() {
            return None;
        }
        let i = self.tail;
        self.tail = (self.tail + 1) % self.size;
        Some(i)
    }

    /// Testa comunicata dal controller (SQHD). Valori fuori coda si ignorano.
    pub fn set_head(&mut self, head: u16) -> bool {
        if head >= self.size {
            return false;
        }
        self.head = head;
        true
    }
}

/// Coda di completamento (completion queue).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cq {
    size: u16,
    head: u16,
    phase: bool,
}

impl Cq {
    /// Il controller scrive il primo giro con fase 1 (la memoria parte azzerata).
    pub const fn new(size: u16) -> Cq {
        Cq { size: if size < 2 { 2 } else { size }, head: 0, phase: true }
    }

    pub fn size(&self) -> u16 {
        self.size
    }

    /// Indice della prossima voce da leggere; valore del doorbell di testa.
    pub fn head(&self) -> u16 {
        self.head
    }

    /// La voce in testa, con questo bit di fase, è nuova?
    pub fn is_new(&self, phase_bit: bool) -> bool {
        phase_bit == self.phase
    }

    /// Consuma la voce in testa; a fine giro la fase attesa si inverte.
    pub fn advance(&mut self) {
        self.head += 1;
        if self.head == self.size {
            self.head = 0;
            self.phase = !self.phase;
        }
    }
}

/// Offset del doorbell NVMe dalla base dei registri: coda `qid`, `cq` = testa della CQ,
/// altrimenti coda della SQ. `dstrd` dal registro CAP (passo = 4 << dstrd byte).
pub fn doorbell(dstrd: u8, qid: u16, cq: bool) -> usize {
    0x1000 + (2 * qid as usize + cq as usize) * (4usize << dstrd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sq_piena_e_vuota() {
        let mut q = Sq::new(4);
        assert!(q.is_empty());
        assert_eq!((q.push(), q.push(), q.push(), q.push()), (Some(0), Some(1), Some(2), None));
        assert!(q.is_full());
        assert_eq!(q.len(), 3);
        assert!(q.set_head(2));
        assert_eq!(q.push(), Some(3));
        assert_eq!(q.push(), Some(0)); // giro
        assert_eq!(q.tail(), 1);
        assert!(!q.set_head(9));
    }

    #[test]
    fn cq_fase_si_inverte() {
        let mut c = Cq::new(2);
        assert!(c.is_new(true) && !c.is_new(false));
        c.advance();
        assert_eq!(c.head(), 1);
        c.advance();
        assert_eq!(c.head(), 0);
        // Secondo giro: le voci vecchie hanno fase 1, le nuove 0.
        assert!(c.is_new(false) && !c.is_new(true));
    }

    #[test]
    fn doorbell_offset() {
        assert_eq!(doorbell(0, 0, false), 0x1000);
        assert_eq!(doorbell(0, 0, true), 0x1004);
        assert_eq!(doorbell(0, 1, false), 0x1008);
        assert_eq!(doorbell(0, 1, true), 0x100C);
        assert_eq!(doorbell(2, 1, true), 0x1000 + 3 * 16);
    }
}
