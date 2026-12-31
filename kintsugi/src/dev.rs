//! Dispositivi a blocchi. `MemDev` è un disco in RAM con iniezione di guasti e simulazione di
//! crash: le scritture non ancora confermate da `flush` possono andare perse, applicate in
//! ordine qualsiasi o strappate a metà, come su un SSD reale con cache volatile.

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;

/// Dimensione del blocco fisico (unità di allocazione).
pub const BS: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DevError;

pub trait BlockDevice {
    /// Numero di blocchi da `BS` byte.
    fn blocks(&self) -> u64;
    /// Legge `buf.len() / BS` blocchi da `lba`.
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), DevError>;
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), DevError>;
    /// Più letture insieme, ognuna dal suo blocco: chi ha una coda le tiene in volo tutte. Dice quali sono
    /// riuscite.
    fn read_many(&mut self, r: &mut [(u64, Vec<u8>)]) -> Vec<bool> {
        r.iter_mut().map(|(lba, b)| self.read(*lba, b).is_ok()).collect()
    }
    /// Come `read_many`, in scrittura. I tratti non si sovrappongono e l'ordine non conta.
    fn write_many(&mut self, w: &[(u64, &[u8])]) -> Vec<bool> {
        w.iter().map(|(lba, b)| self.write(*lba, b).is_ok()).collect()
    }
    /// Barriera: tutto ciò che è stato scritto prima è persistente.
    fn flush(&mut self) -> Result<(), DevError>;
    /// TRIM/UNMAP: i blocchi non servono più (SSD e schede SD li recuperano). Facoltativo.
    fn discard(&mut self, _lba: u64, _n: u64) -> Result<(), DevError> {
        Ok(())
    }
    /// Disco rotante (HDD): va nel livello lento del tiering.
    fn rotational(&self) -> bool {
        false
    }
    /// Lo strato cifrato, se questo dispositivo lo è (`velo`).
    fn velo(&mut self) -> Option<&mut crate::velo::Veil> {
        None
    }
}

/// Un disco che si guarda soltanto: ciò che si scrive resta in memoria.
pub struct Peek {
    dev: Box<dyn BlockDevice>,
    over: BTreeMap<u64, Box<[u8]>>,
}

impl Peek {
    pub fn new(dev: Box<dyn BlockDevice>) -> Peek {
        Peek { dev, over: BTreeMap::new() }
    }
}

impl BlockDevice for Peek {
    fn blocks(&self) -> u64 {
        self.dev.blocks()
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), DevError> {
        self.dev.read(lba, buf)?;
        for (l, b) in self.over.range(lba..lba + (buf.len() / BS) as u64) {
            buf[(l - lba) as usize * BS..][..BS].copy_from_slice(b);
        }
        Ok(())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), DevError> {
        for (i, b) in buf.chunks(BS).enumerate() {
            self.over.insert(lba + i as u64, b.into());
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<(), DevError> {
        Ok(())
    }
    fn rotational(&self) -> bool {
        self.dev.rotational()
    }
}

/// Disco in RAM con cache di scrittura volatile simulata.
#[derive(Clone)]
pub struct MemDev {
    /// Contenuto persistente (sopravvive al crash).
    durable: Vec<u8>,
    /// Scritture in cache, non ancora persistenti: (lba, dati).
    pending: Vec<(u64, Vec<u8>)>,
    /// Dispositivo guasto: ogni I/O fallisce.
    pub failed: bool,
    pub writes: u64,
    pub flushes: u64,
    /// Blocchi ricevuti in TRIM.
    pub discarded: u64,
    /// Ritardo simulato per blocco letto (per i test del tiering: disco "lento").
    pub slow: bool,
    pub blocks_read: u64,
    pub blocks_written: u64,
    /// Comandi di lettura.
    pub reads: u64,
    /// Scritture e barriere ancora servite prima del guasto (`None`: nessun guasto previsto).
    pub fail_after: Option<u64>,
}

impl MemDev {
    /// Conta una scrittura o barriera e, al momento stabilito, guasta il disco.
    fn wear(&mut self) {
        match self.fail_after {
            Some(0) => self.failed = true,
            Some(n) => self.fail_after = Some(n - 1),
            None => {}
        }
    }

    pub fn new(blocks: u64) -> Self {
        MemDev { durable: alloc::vec![0; blocks as usize * BS], pending: Vec::new(), failed: false, writes: 0, flushes: 0, discarded: 0, slow: false, blocks_read: 0, blocks_written: 0, reads: 0, fail_after: None }
    }

    fn view(&self, lba: u64, buf: &mut [u8]) {
        let off = lba as usize * BS;
        buf.copy_from_slice(&self.durable[off..off + buf.len()]);
        // Le scritture in cache sono visibili alle letture (come su un disco reale).
        for (l, d) in &self.pending {
            let (a0, a1) = (*l as usize * BS, *l as usize * BS + d.len());
            let (b0, b1) = (off, off + buf.len());
            let (s, e) = (a0.max(b0), a1.min(b1));
            if s < e {
                buf[s - b0..e - b0].copy_from_slice(&d[s - a0..e - a0]);
            }
        }
    }

    /// Corrompe un byte di un blocco persistente (bit rot).
    pub fn corrupt(&mut self, lba: u64, byte: usize) {
        self.flush_all();
        self.durable[lba as usize * BS + byte] ^= 0x5A;
    }

    /// Scrive dati arbitrari in un blocco (scrittura fantasma / mal indirizzata).
    pub fn scribble(&mut self, lba: u64, data: &[u8]) {
        self.flush_all();
        let o = lba as usize * BS;
        self.durable[o..o + data.len()].copy_from_slice(data);
    }

    fn flush_all(&mut self) {
        let p = core::mem::take(&mut self.pending);
        for (l, d) in p {
            let o = l as usize * BS;
            self.durable[o..o + d.len()].copy_from_slice(&d);
        }
    }

    pub fn pending_writes(&self) -> usize {
        self.pending.len()
    }

    /// Immagine del disco dopo una caduta di corrente. Con `seed`, ogni scrittura in cache
    /// è persa, applicata intera o strappata (solo i primi settori), in ordine casuale.
    pub fn crash_image(&self, seed: u64) -> MemDev {
        let mut img = MemDev { durable: self.durable.clone(), pending: Vec::new(), failed: false, writes: 0, flushes: 0, discarded: 0, slow: self.slow, blocks_read: 0, blocks_written: 0, reads: 0, fail_after: None };
        let mut x = seed | 1;
        let mut rnd = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        let mut order: Vec<usize> = (0..self.pending.len()).collect();
        for i in (1..order.len()).rev() {
            let j = (rnd() % (i as u64 + 1)) as usize;
            order.swap(i, j);
        }
        for i in order {
            let (l, d) = &self.pending[i];
            let o = *l as usize * BS;
            match rnd() % 3 {
                0 => {}
                1 => img.durable[o..o + d.len()].copy_from_slice(d),
                _ => {
                    // Scrittura strappata: solo un prefisso in settori da 512 byte.
                    let cut = ((rnd() as usize % (d.len() / 512)) * 512).max(512).min(d.len());
                    img.durable[o..o + cut].copy_from_slice(&d[..cut]);
                }
            }
        }
        img
    }
}

impl BlockDevice for MemDev {
    fn blocks(&self) -> u64 {
        (self.durable.len() / BS) as u64
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), DevError> {
        if self.failed || (lba as usize * BS + buf.len()) > self.durable.len() {
            return Err(DevError);
        }
        self.view(lba, buf);
        self.blocks_read += (buf.len() / BS) as u64;
        self.reads += 1;
        Ok(())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), DevError> {
        self.wear();
        if self.failed || (lba as usize * BS + buf.len()) > self.durable.len() {
            return Err(DevError);
        }
        self.writes += 1;
        self.blocks_written += (buf.len() / BS) as u64;
        self.pending.push((lba, buf.to_vec()));
        Ok(())
    }
    fn flush(&mut self) -> Result<(), DevError> {
        self.wear();
        if self.failed {
            return Err(DevError);
        }
        self.flushes += 1;
        self.flush_all();
        Ok(())
    }
    fn rotational(&self) -> bool {
        self.slow
    }
    fn discard(&mut self, lba: u64, n: u64) -> Result<(), DevError> {
        if self.failed {
            return Err(DevError);
        }
        // Come su molti SSD: dopo il TRIM il blocco si legge a zero.
        self.flush_all();
        let o = lba as usize * BS;
        let e = (o + n as usize * BS).min(self.durable.len());
        self.durable[o..e].fill(0);
        self.discarded += n;
        Ok(())
    }
}

/// Dispositivo condiviso: permette ai test di tenere un riferimento al disco mentre il pool
/// lo usa (per corromperlo o simulare un crash).
#[derive(Clone)]
pub struct Shared(pub alloc::rc::Rc<core::cell::RefCell<MemDev>>);

impl Shared {
    pub fn new(blocks: u64) -> Self {
        Shared(alloc::rc::Rc::new(core::cell::RefCell::new(MemDev::new(blocks))))
    }
    pub fn from(d: MemDev) -> Self {
        Shared(alloc::rc::Rc::new(core::cell::RefCell::new(d)))
    }
}

impl BlockDevice for Shared {
    fn blocks(&self) -> u64 {
        self.0.borrow().blocks()
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), DevError> {
        self.0.borrow_mut().read(lba, buf)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), DevError> {
        self.0.borrow_mut().write(lba, buf)
    }
    fn flush(&mut self) -> Result<(), DevError> {
        self.0.borrow_mut().flush()
    }
    fn discard(&mut self, lba: u64, n: u64) -> Result<(), DevError> {
        self.0.borrow_mut().discard(lba, n)
    }
    fn rotational(&self) -> bool {
        self.0.borrow().slow
    }
}
