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
pub mod odd;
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
    /// Senza misure: poche richieste grandi in volo, che ogni disco NVMe o SATA regge. Chi si pianta torna a
    /// [`Tuning::BASE`].
    pub const USUAL: Tuning = Tuning { depth: 8, req_bytes: 128 * 1024 };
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

/// Un gruppo di tratti in un buffer solo, che così passa intero dal canale del driver: prima i dati, uno
/// dopo l'altro, poi una voce per tratto (primo settore e quanti, `u64` LE).
pub mod batch {
    use crate::{Error, Info};

    pub const ENTRY: usize = 16;

    pub fn entry(lba: u64, sectors: u64) -> [u8; ENTRY] {
        let mut e = [0; ENTRY];
        e[..8].copy_from_slice(&lba.to_le_bytes());
        e[8..].copy_from_slice(&sectors.to_le_bytes());
        e
    }

    /// Il tratto `i` di `n`; niente se il buffer è troppo corto.
    pub fn seg(buf: &[u8], n: usize, i: usize) -> Option<(u64, u64)> {
        let at = buf.len().checked_sub(n.checked_mul(ENTRY)?)? + i * ENTRY;
        let e = buf.get(at..at + ENTRY)?;
        Some((u64::from_le_bytes(e[..8].try_into().ok()?), u64::from_le_bytes(e[8..].try_into().ok()?)))
    }

    /// Controlla ogni tratto e dice quanti byte di dati ci sono in tutto.
    pub fn check(info: &Info, buf: &[u8], n: usize) -> Result<usize, Error> {
        let mut len = 0usize;
        for i in 0..n {
            let (lba, k) = seg(buf, n, i).ok_or(Error::OutOfRange)?;
            let bytes = usize::try_from(k).ok().and_then(|k| k.checked_mul(info.sector_size as usize)).ok_or(Error::OutOfRange)?;
            info.check(lba, bytes)?;
            len = len.checked_add(bytes).ok_or(Error::OutOfRange)?;
        }
        if len.checked_add(n * ENTRY) == Some(buf.len()) { Ok(len) } else { Err(Error::OutOfRange) }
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
    /// Più letture insieme: `buf` è un gruppo di `n` tratti (vedi [`batch`]). Dopo un errore non si sa
    /// quali siano riuscite.
    fn read_many(&mut self, n: usize, buf: &mut [u8]) -> Result<(), Error> {
        let (ss, mut at) = (self.info().sector_size as usize, 0);
        for i in 0..n {
            let (lba, k) = batch::seg(buf, n, i).ok_or(Error::OutOfRange)?;
            let end = at + k as usize * ss;
            self.read(lba, buf.get_mut(at..end).ok_or(Error::OutOfRange)?)?;
            at = end;
        }
        Ok(())
    }
    /// Come `read_many`, in scrittura. L'ordine non conta.
    fn write_many(&mut self, n: usize, buf: &[u8]) -> Result<(), Error> {
        let (ss, mut at) = (self.info().sector_size as usize, 0);
        for i in 0..n {
            let (lba, k) = batch::seg(buf, n, i).ok_or(Error::OutOfRange)?;
            let end = at + k as usize * ss;
            self.write(lba, buf.get(at..end).ok_or(Error::OutOfRange)?)?;
            at = end;
        }
        Ok(())
    }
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
    fn gruppo_controllato() {
        let mut b = [0u8; 3 * 512 + 2 * batch::ENTRY];
        b[1536..1552].copy_from_slice(&batch::entry(5, 1));
        b[1552..].copy_from_slice(&batch::entry(98, 2));
        assert_eq!(batch::check(&info(), &b, 2), Ok(1536));
        assert_eq!(batch::seg(&b, 2, 1), Some((98, 2)));
        assert!(batch::check(&info(), &b[1..], 2).is_err() && batch::check(&info(), &b, 1000).is_err());
        b[1552..].copy_from_slice(&batch::entry(99, 2));
        assert!(batch::check(&info(), &b, 2).is_err(), "oltre la fine del disco");
        b[1552..].copy_from_slice(&batch::entry(0, u64::MAX));
        assert!(batch::check(&info(), &b, 2).is_err());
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
