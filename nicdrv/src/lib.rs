//! Driver delle schede di rete, sans-io: ogni driver parla con la scheda solo attraverso `Hw`
//! (registri, memoria DMA concessa, orologio). Lo stesso codice gira nel kernel (registri veri)
//! e sull'host (modelli finti nei test). Il kernel mette ogni scheda dentro la `cage::Cage`, che
//! lascia passare solo i registri e i valori del suo elenco, e dietro il canale `mk`.
//!
//! I driver sono scritti dai datasheet pubblici dei produttori; da Linux si prendono solo i fatti
//! (ID dei dispositivi, nomi dei registri) e la mappa di quale driver serve a quale scheda
//! (`catalog`). Inventario e strategia: docs/rete-driver-linux.md.
#![no_std]

pub mod cage;
pub mod catalog;
mod catalog_gen;
pub mod e1000e;
pub mod igb;
pub mod pcnet;
pub mod r8169;
pub mod rtl8139;

/// Larghezza di un accesso ai registri.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum W {
    B8,
    B16,
    B32,
}

impl W {
    pub fn bytes(self) -> u32 {
        match self {
            W::B8 => 1,
            W::B16 => 2,
            W::B32 => 4,
        }
    }
}

/// Quello che un driver vede della macchina: i registri della sua scheda, la sua zona DMA e
/// l'orologio. Nient'altro (niente puntatori, niente altre periferiche).
pub trait Hw {
    /// Legge un registro (offset dalla base della BAR, I/O o memoria).
    fn read(&mut self, w: W, off: u32) -> u32;
    fn write(&mut self, w: W, off: u32, v: u32);
    /// Indirizzo della zona DMA come lo vede la scheda (fisico o IOVA) e lunghezza in byte.
    fn dma_base(&self) -> u64;
    fn dma_len(&self) -> usize;
    /// Copia da e verso la zona DMA (`off` dall'inizio della zona). Fuori zona: niente.
    fn dma_read(&mut self, off: usize, out: &mut [u8]);
    fn dma_write(&mut self, off: usize, data: &[u8]);
    /// Microsecondi da un istante fisso.
    fn now_us(&mut self) -> u64;

    fn r8(&mut self, off: u32) -> u8 {
        self.read(W::B8, off) as u8
    }
    fn r16(&mut self, off: u32) -> u16 {
        self.read(W::B16, off) as u16
    }
    fn r32(&mut self, off: u32) -> u32 {
        self.read(W::B32, off)
    }
    fn w8(&mut self, off: u32, v: u8) {
        self.write(W::B8, off, v as u32)
    }
    fn w16(&mut self, off: u32, v: u16) {
        self.write(W::B16, off, v as u32)
    }
    fn w32(&mut self, off: u32, v: u32) {
        self.write(W::B32, off, v)
    }
    fn dma_r32(&mut self, off: usize) -> u32 {
        let mut b = [0; 4];
        self.dma_read(off, &mut b);
        u32::from_le_bytes(b)
    }
    fn dma_w32(&mut self, off: usize, v: u32) {
        self.dma_write(off, &v.to_le_bytes())
    }
    fn dma_w64(&mut self, off: usize, v: u64) {
        self.dma_write(off, &v.to_le_bytes())
    }
    /// Attende fino a `us` microsecondi che `ok` diventi vero.
    fn wait(&mut self, us: u64, mut ok: impl FnMut(&mut Self) -> bool) -> bool
    where
        Self: Sized,
    {
        let end = self.now_us() + us;
        loop {
            if ok(self) {
                return true;
            }
            if self.now_us() > end {
                return false;
            }
            core::hint::spin_loop();
        }
    }
}

/// Frame Ethernet più grande che i driver accettano (senza FCS).
pub const FRAME_MAX: usize = 1514;

/// Una scheda avviata: frame Ethernet in entrata e in uscita, senza attesa.
pub trait Nic {
    fn name(&self) -> &'static str;
    fn mac(&self) -> [u8; 6];
    /// Mette in coda un frame. Falso se la scheda è piena o il frame non è valido.
    fn send(&mut self, frame: &[u8]) -> bool;
    /// Prossimo frame ricevuto, se c'è. `out` lungo almeno `FRAME_MAX`.
    fn recv(&mut self, out: &mut [u8]) -> Option<usize>;
    /// Collegamento presente (cavo, portante).
    fn link(&mut self) -> bool;
}

/// Perché una scheda non è partita.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Il reset non si è completato in tempo.
    Reset,
    /// Zona DMA troppo piccola o fuori dalla portata della scheda (es. sopra 4 GB a 32 bit).
    Dma,
    /// La scheda non ha risposto all'inizializzazione.
    Init,
    /// Indirizzo MAC non leggibile o nullo.
    Mac,
}

/// Indirizzo MAC accettabile: non nullo, non broadcast, non multicast.
pub fn mac_ok(m: &[u8; 6]) -> bool {
    *m != [0; 6] && *m != [0xFF; 6] && m[0] & 1 == 0
}
