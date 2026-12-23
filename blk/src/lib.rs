//! Atomi dello storage a blocchi, comuni a IDE, SATA (AHCI) e NVMe.
//!
//! Il kernel fa solo I/O (registri, DMA, attese). Tutto ciò che si può decidere senza
//! toccare l'hardware sta qui e si prova sull'host:
//!
//! - [`tags`]: tag delle richieste in volo, a profondità fissa;
//! - [`ring`]: coppia di code submission/completion (modello NVMe, riusato da AHCI con NCQ);
//! - [`pump`]: motore che spezza un trasferimento in richieste e ne tiene N in volo;
//! - [`recover`]: cosa fare quando un disco tace o sbaglia (azzerare, riprovare, spegnere);
//! - [`dma`]: liste PRP (NVMe) e tabelle PRDT (AHCI);
//! - [`ata`], [`nvme`]: IDENTIFY decodificati, comandi e registri codificati;
//! - [`area`]: area di prova riservata e schema di dati per la verifica;
//! - [`tune`]: varianti delle manopole (profondità di coda, dimensione delle richieste);
//! - [`health`]: salute del disco (SMART NVMe e ATA) decodificata.
//!
//! Interfaccia comune: il trait [`Block`]. Regole: docs/storage-atoms.md.
#![no_std]

pub mod area;
pub mod ata;
pub mod dma;
pub mod health;
pub mod nvme;
pub mod pump;
pub mod recover;
pub mod ring;
pub mod tags;
pub mod tune;

/// Errori di un disco. Insieme chiuso, uguale per tutti i controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Il dispositivo non ha risposto entro il limite.
    Timeout,
    /// Il dispositivo ha segnalato un errore (codice specifico del controller).
    Device(u16),
    /// Settori fuori dal disco.
    OutOfRange,
    /// Buffer non allineato o lunghezza non multipla del settore.
    Misaligned,
    /// Coda piena: riprovare dopo un completamento.
    Full,
    /// Controller non pronto o guasto (stato fatale).
    Controller,
    /// Completamento con un tag non in volo.
    BadTag,
}

/// Famiglia del controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ide,
    Ahci,
    Nvme,
    /// Scheda SD in un lettore SDHCI.
    Sd,
    /// Memoria eMMC saldata.
    Emmc,
}

impl Kind {
    pub const fn name(self) -> &'static str {
        match self {
            Kind::Ide => "ide",
            Kind::Ahci => "ahci",
            Kind::Nvme => "nvme",
            Kind::Sd => "sd",
            Kind::Emmc => "emmc",
        }
    }
}

/// Testo ASCII a lunghezza fissa (modello, numero di serie), senza spazi finali.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Text<const N: usize> {
    b: [u8; N],
    len: u8,
}

impl<const N: usize> Text<N> {
    pub const fn empty() -> Self {
        Text { b: [0; N], len: 0 }
    }

    /// Da byte ASCII: caratteri non stampabili diventano '?', spazi e zeri finali tolti.
    pub fn from_ascii(src: &[u8]) -> Self {
        let mut t = Self::empty();
        let n = src.len().min(N);
        for (d, s) in t.b.iter_mut().zip(&src[..n]) {
            *d = if (0x20..0x7F).contains(s) { *s } else if *s == 0 { b' ' } else { b'?' };
        }
        let mut len = n;
        while len > 0 && t.b[len - 1] == b' ' {
            len -= 1;
        }
        let start = t.b[..len].iter().position(|c| *c != b' ').unwrap_or(len);
        t.b.copy_within(start..len, 0);
        t.len = (len - start) as u8;
        t
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.b[..self.len as usize]).unwrap_or("?")
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.b[..self.len as usize]
    }
}

/// Come si usa un disco: profondità di coda e dimensione delle richieste. Manopole del profilo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tuning {
    /// Richieste in volo al massimo (1 = una alla volta).
    pub depth: u8,
    /// Byte per richiesta (multiplo del settore).
    pub req_bytes: u32,
}

impl Tuning {
    /// Base sicura: una richiesta alla volta, 4 KB.
    pub const BASE: Tuning = Tuning { depth: 1, req_bytes: 4096 };
}

/// Ciò che un disco dichiara dopo l'identificazione.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    pub kind: Kind,
    /// Numero di settori logici.
    pub sectors: u64,
    /// Byte per settore logico (512 o 4096).
    pub sector_size: u32,
    /// Richieste in volo al massimo, limite del controller (1 se non accoda).
    pub max_depth: u8,
    /// Byte per richiesta al massimo, limite del controller.
    pub max_req: u32,
    pub model: Text<40>,
    pub serial: Text<20>,
    /// Disco a piatti rotanti: `Some(true)`, a stato solido: `Some(false)`, non dichiarato: `None`.
    pub rotational: Option<bool>,
    /// Il driver invia lo scarto di blocchi al disco (TRIM ATA, Deallocate NVMe).
    pub trim: bool,
    /// Dopo uno scarto il disco garantisce di rileggere zeri (ATA parola 69 bit 5, NVMe DLFEAT).
    pub trim_zeroes: bool,
}

impl Info {
    pub fn bytes(&self) -> u64 {
        self.sectors * self.sector_size as u64
    }

    /// Controlla un trasferimento di `len` byte da `lba`. Torna il numero di settori.
    pub fn check(&self, lba: u64, len: usize) -> Result<u64, Error> {
        let ss = self.sector_size as usize;
        if ss == 0 || !len.is_multiple_of(ss) {
            return Err(Error::Misaligned);
        }
        let n = (len / ss) as u64;
        match lba.checked_add(n) {
            Some(end) if end <= self.sectors => Ok(n),
            _ => Err(Error::OutOfRange),
        }
    }

    /// Limita una regolazione a ciò che il disco sa fare (sempre almeno 1 settore e 1 richiesta).
    pub fn clamp(&self, t: Tuning) -> Tuning {
        let ss = self.sector_size.max(1);
        let max = (self.max_req / ss).max(1) * ss;
        let req = (t.req_bytes / ss).max(1) * ss;
        Tuning { depth: t.depth.clamp(1, self.max_depth.max(1)), req_bytes: req.min(max) }
    }
}

/// Interfaccia comune a tutti i dischi. Le chiamate sono sincrone per chi le usa; dentro, il
/// driver tiene in volo fino a `tuning().depth` richieste da `tuning().req_bytes` byte.
pub trait Block {
    fn info(&self) -> &Info;
    fn tuning(&self) -> Tuning;
    /// Imposta la regolazione (già limitata con `Info::clamp`).
    fn set_tuning(&mut self, t: Tuning);
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<(), Error>;
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<(), Error>;
    /// Svuota la cache di scrittura del disco.
    fn flush(&mut self) -> Result<(), Error>;
    /// Segnala settori non più usati (TRIM). È un consiglio al disco: il default non invia nulla
    /// e va sempre bene. Il contenuto riletto dopo uno scarto è garantito solo con `trim_zeroes`.
    fn discard(&mut self, lba: u64, sectors: u64) -> Result<(), Error> {
        let _ = (lba, sectors);
        Ok(())
    }
    /// Salute del disco (SMART), letta con soli comandi di lettura. `Ok(None)`: il disco o il
    /// driver non la danno (default).
    fn health(&mut self) -> Result<Option<health::Health>, Error> {
        Ok(None)
    }
}

/// Impronta FNV-1a a 32 bit, continuata da `h` (per mescolare l'identità dei dischi nel profilo).
pub fn fnv1a(mut h: u32, bytes: &[u8]) -> u32 {
    for b in bytes {
        h ^= *b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

pub const FNV_SEED: u32 = 0x811C_9DC5;

#[cfg(test)]
mod tests {
    use super::*;

    fn info() -> Info {
        Info { kind: Kind::Nvme, sectors: 100, sector_size: 512, max_depth: 8, max_req: 65536, model: Text::empty(), serial: Text::empty(), rotational: None, trim: false, trim_zeroes: false }
    }

    #[test]
    fn testo_ascii() {
        let t: Text<8> = Text::from_ascii(b"  QEMU\x01 \0");
        assert_eq!(t.as_str(), "QEMU?");
        assert_eq!(Text::<4>::from_ascii(b"ABCDEFG").as_str(), "ABCD");
        assert_eq!(Text::<4>::from_ascii(b"    ").as_str(), "");
    }

    #[test]
    fn controllo_dei_limiti() {
        let i = info();
        assert_eq!(i.check(0, 1024), Ok(2));
        assert_eq!(i.check(99, 512), Ok(1));
        assert_eq!(i.check(99, 1024), Err(Error::OutOfRange));
        assert_eq!(i.check(u64::MAX, 512), Err(Error::OutOfRange));
        assert_eq!(i.check(0, 100), Err(Error::Misaligned));
    }

    #[test]
    fn regolazione_limitata() {
        let i = info();
        assert_eq!(i.clamp(Tuning { depth: 32, req_bytes: 1 << 20 }), Tuning { depth: 8, req_bytes: 65536 });
        assert_eq!(i.clamp(Tuning { depth: 0, req_bytes: 100 }), Tuning { depth: 1, req_bytes: 512 });
        assert_eq!(i.clamp(Tuning { depth: 4, req_bytes: 4000 }), Tuning { depth: 4, req_bytes: 3584 });
    }

    #[test]
    fn impronta_fnv() {
        assert_eq!(fnv1a(FNV_SEED, b""), 0x811C_9DC5);
        assert_eq!(fnv1a(FNV_SEED, b"a"), 0xE40C_292C);
    }
}
