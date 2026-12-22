//! Le code del BCE, il canale di messaggi del chip T2: qui, e non nel kernel, perché le usino anche le
//! prove. Una coda sta in RAM; chi scrive avvisa l'altro con un registro («campanello»), uno per coda.
//! Protocollo dal driver FreeBSD apple_bce (BSD-2-Clause, Abdelkader Boudih, 2026); codice nostro.

use alloc::collections::VecDeque;
use core::sync::atomic::{fence, Ordering};

// SAFETY di tutto il file: gli indirizzi li dà chi crea le code, e restano validi finché il T2 è acceso.
fn rd64(a: u64) -> u64 {
    unsafe { core::ptr::read_volatile(a as *const u64) }
}
fn wr64(a: u64, v: u64) {
    unsafe { core::ptr::write_volatile(a as *mut u64, v) }
}

/// I campanelli: 32 bit per coda.
#[derive(Clone, Copy)]
pub struct Bell(pub usize);

impl Bell {
    fn ring(self, qid: u16, v: u16) {
        fence(Ordering::SeqCst);
        unsafe { core::ptr::write_volatile((self.0 + 4 * qid as usize) as *mut u32, v as u32) }
    }
}

/// Voce di una coda di invio a 32 byte: lunghezza e indirizzo (niente lista di segmenti).
pub fn qe(len: u64, addr: u64) -> [u8; 32] {
    let mut e = [0u8; 32];
    e[..8].copy_from_slice(&len.to_le_bytes());
    e[8..16].copy_from_slice(&addr.to_le_bytes());
    e
}

/// Coda di completamento: voci da 24 byte, bit 15 dei flag = nuova.
pub struct Cq {
    pub qid: u16,
    pub base: u64,
    n: u16,
    head: u16,
}

pub struct Cqe {
    pub qid: u16,
    pub index: u16,
    pub status: u16,
    pub size: u64,
}

impl Cq {
    pub const EL: usize = 24;

    pub fn new(qid: u16, base: u64, n: u16) -> Cq {
        Cq { qid, base, n, head: 0 }
    }

    pub fn next(&mut self, b: Bell) -> Option<Cqe> {
        let at = self.base + self.head as u64 * Self::EL as u64;
        let w = rd64(at + 16);
        if w >> 48 & 0x8000 == 0 {
            return None;
        }
        let e = Cqe { qid: w as u16, index: (w >> 16) as u16, status: (w >> 32) as u16, size: rd64(at + 8) };
        wr64(at + 16, w & 0xFFFF_FFFF_FFFF);
        self.head = (self.head + 1) % self.n;
        b.ring(self.qid, self.head);
        Some(e)
    }
}

/// Coda di invio: `el` byte per voce. Non conta i posti liberi: lo fa chi la usa.
pub struct Sq {
    pub qid: u16,
    pub base: u64,
    pub tail: u16,
    n: u16,
    el: usize,
}

impl Sq {
    pub fn new(qid: u16, base: u64, n: u16, el: usize) -> Sq {
        Sq { qid, base, tail: 0, n, el }
    }

    /// Scrive la voce in coda e avvisa.
    pub fn push(&mut self, b: Bell, e: &[u8]) {
        let at = self.base + self.tail as u64 * self.el as u64;
        for (i, w) in e.chunks(8).enumerate() {
            let mut x = [0u8; 8];
            x[..w.len()].copy_from_slice(w);
            wr64(at + 8 * i as u64, u64::from_le_bytes(x));
        }
        self.tail = (self.tail + 1) % self.n;
        b.ring(self.qid, self.tail);
    }
}

/// Messaggi fino a 4 KB nei due versi, su due code con i completamenti in comune.
pub struct Mail {
    bell: Bell,
    cq: Cq,
    out: Sq,
    inn: Sq,
    /// La memoria dei messaggi, un posto per voce.
    said: u64,
    heard: u64,
    /// In partenza, e arrivati ma non ancora letti: posto e lunghezza.
    flying: u16,
    came: VecDeque<(u16, usize)>,
}

impl Mail {
    /// In volo al massimo per verso, voci di ogni coda (una resta sempre vuota), voci dei completamenti e
    /// byte di ognuna delle due memorie.
    const FLIGHT: u16 = 20;
    pub const SLOTS: u16 = Self::FLIGHT + 1;
    pub const DONE: u16 = 128;
    const LETTER: u64 = 4096;
    pub const BYTES: usize = Self::SLOTS as usize * Self::LETTER as usize;

    pub fn new(bell: Bell, cq: Cq, out: Sq, inn: Sq, said: u64, heard: u64) -> Mail {
        let mut m = Mail { bell, cq, out, inn, said, heard, flying: 0, came: VecDeque::with_capacity(Self::SLOTS as usize) };
        (0..Self::FLIGHT).for_each(|_| m.post());
        m
    }

    /// Un posto vuoto in più per ciò che il T2 vuole dire.
    fn post(&mut self) {
        let at = self.heard + self.inn.tail as u64 * Self::LETTER;
        self.inn.push(self.bell, &qe(Self::LETTER, at));
    }

    /// Falso: troppi messaggi in volo.
    pub fn send(&mut self, m: &[u8]) -> bool {
        if self.flying == Self::FLIGHT || m.len() > Self::LETTER as usize {
            return false;
        }
        let at = self.said + self.out.tail as u64 * Self::LETTER;
        unsafe { core::ptr::copy_nonoverlapping(m.as_ptr(), at as *mut u8, m.len()) };
        self.out.push(self.bell, &qe(m.len() as u64, at));
        self.flying += 1;
        true
    }

    /// Il prossimo messaggio, tagliato a `m`: quanti byte. Niente finché non c'è posto per rispondere.
    pub fn recv(&mut self, m: &mut [u8]) -> Option<usize> {
        while let Some(c) = self.cq.next(self.bell) {
            if c.qid == self.out.qid {
                self.flying = self.flying.saturating_sub(1);
            } else if self.came.len() < Self::FLIGHT as usize {
                // Uno stato diverso da zero è un messaggio andato male: il posto si riusa e basta.
                self.came.push_back((c.index % Self::SLOTS, if c.status == 0 { c.size as usize } else { 0 }));
            }
        }
        if self.flying == Self::FLIGHT {
            return None;
        }
        let (slot, n) = self.came.pop_front()?;
        let n = n.min(m.len());
        unsafe { core::ptr::copy_nonoverlapping((self.heard + slot as u64 * Self::LETTER) as *const u8, m.as_mut_ptr(), n) };
        self.post();
        Some(n)
    }
}
