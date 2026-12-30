//! Due endpoint bulk usati senza aspettare: un invio per volta e la lettura sempre armata. Gli eventi li
//! passa `usbhid::poll`. Lo usano le stampanti (`usbprint.rs`) e i telefoni (`usbadb.rs`).
use alloc::vec::Vec;

use crate::blkdev::{Dma, Mem};
use crate::xhci::{Dev, Event, Hc, Ring, IOC, ISP, RING, TRB_NORMAL};

/// Buffer in uscita: 64 KB allineati (ordine 4), un TRB non attraversa il confine.
const OUT_ORDER: usize = 4;
/// Letture armate insieme, un pacchetto l'una: una risposta lunga un numero intero di pacchetti non
/// resta in sospeso ad aspettarne uno corto. 1024 è il pacchetto più grande (SuperSpeed). Meno dei 64
/// eventi che il controller tiene da parte mentre qualcuno aspetta i suoi.
const READS: usize = 32;
const PACKET: usize = 1024;

/// Che cosa vuol dire un evento.
pub enum What {
    /// Non è di questi endpoint, o non dice niente.
    Other,
    /// L'invio è finito: quanti byte erano.
    Sent(usize),
    /// Sono arrivati dei byte.
    Got,
    /// Codice dell'errore. Bisogna riaprire.
    Failed(u32),
}

pub struct Flow {
    /// Indirizzo e pacchetto: ingresso, uscita.
    eps: [(u8, u16); 2],
    rings: [Ring; 2],
    /// Memoria degli anelli.
    mem: Dma,
    out: Dma,
    input: Dma,
    /// La prossima lettura che finisce.
    read: usize,
    flying: Option<usize>,
}

fn dci(ep: u8) -> u32 {
    2 * (ep & 0xF) as u32 + (ep >> 7) as u32
}

impl Flow {
    /// `pool`: la memoria DMA del controller (`Hc::pool`). `None`: pacchetti assurdi o memoria insufficiente.
    pub fn new(pool: &Mem, input: (u8, u16), out: (u8, u16)) -> Option<Flow> {
        if ![input.1, out.1].iter().all(|p| (8..=PACKET as u16).contains(p)) {
            return None;
        }
        let mem = pool.alloc(1)?;
        let rings = [0, 1].map(|k| Ring::new(mem.phys as usize + k * RING * 16));
        Some(Flow { eps: [input, out], rings, mem, out: pool.alloc(OUT_ORDER)?, input: pool.alloc(3)?, read: 0, flying: None })
    }

    /// Mette gli endpoint in funzione, da capo. La configurazione dev'essere già attiva; se erano aperti,
    /// prima `close`.
    pub fn open(&mut self, hc: &mut Hc, d: &mut Dev) -> bool {
        self.mem.bytes().fill(0);
        self.rings = [0, 1].map(|k| Ring::new(self.mem.phys as usize + k * RING * 16));
        (self.read, self.flying) = (0, None);
        let [(i, ip), (o, op)] = self.eps;
        let eps = [(i, 6, ip as u32, 0, self.rings[0].base() as u64), (o, 2, op as u32, 0, self.rings[1].base() as u64)];
        if !hc.endpoints(d, &eps, &[]) {
            return false;
        }
        for _ in 0..READS {
            self.arm(hc, d.slot);
        }
        true
    }

    /// Ferma e toglie gli endpoint: poi il controller non usa più gli anelli.
    pub fn close(&mut self, hc: &mut Hc, d: &mut Dev) {
        let _ = hc.endpoints(d, &[], &self.eps.map(|e| e.0));
    }

    fn arm(&mut self, hc: &Hc, slot: u8) {
        let k = self.read;
        self.rings[0].push(self.input.phys + (k * PACKET) as u64, self.eps[0].1 as u32, TRB_NORMAL << 10 | ISP | IOC);
        self.read = (k + 1) % READS;
        hc.ring_db(slot, dci(self.eps[0].0));
    }

    /// Byte che stanno in un invio, e pacchetto in uscita.
    pub fn room(&self) -> (usize, usize) {
        (self.out.len(), self.eps[1].1 as usize)
    }

    pub fn busy(&self) -> bool {
        self.flying.is_some()
    }

    /// Manda il primo pezzo di `b` (anche vuoto: un pacchetto di zero byte), se niente è in viaggio.
    pub fn send(&mut self, hc: &Hc, slot: u8, b: &[u8]) {
        if self.busy() {
            return;
        }
        let n = b.len().min(self.out.len());
        self.out.bytes()[..n].copy_from_slice(&b[..n]);
        self.flying = Some(n);
        self.rings[1].push(self.out.phys, n as u32, TRB_NORMAL << 10 | IOC);
        hc.ring_db(slot, dci(self.eps[1].0));
    }

    /// L'evento è di uno di questi endpoint.
    pub fn mine(&self, e: &Event) -> bool {
        self.eps.iter().any(|x| dci(x.0) == e.ep())
    }

    /// Un evento dello slot; i byte arrivati si aggiungono a `rx`.
    pub fn event(&mut self, hc: &Hc, slot: u8, e: &Event, rx: &mut Vec<u8>) -> What {
        // I trasferimenti fermati apposta (26, 27, 28) non dicono niente.
        if !self.mine(e) || matches!(e.code(), 26..=28) {
            return What::Other;
        }
        if !matches!(e.code(), 1 | 13) {
            return What::Failed(e.code());
        }
        if e.ep() == dci(self.eps[1].0) {
            return What::Sent(self.flying.take().unwrap_or(0));
        }
        // Le letture finiscono nell'ordine in cui sono armate: la più vecchia è la prossima da riarmare.
        let (at, n) = (self.read * PACKET, (self.eps[0].1 as usize).saturating_sub((e.status & 0xFF_FFFF) as usize));
        rx.extend_from_slice(&self.input.bytes()[at..at + n]);
        self.arm(hc, slot);
        What::Got
    }
}
