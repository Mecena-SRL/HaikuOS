//! Due copie del sistema (slot A e B) e lo stato d'avvio in `grubenv` (docs/aggiornamenti.md).
//! Uno slot si riscrive sempre da zero; GRUB prova `haiku_try` una volta sola, il kernel
//! conferma con `confirm` dopo un avvio sano.
use crate::prelude::*;

use crate::fat32;
use crate::gpt::{Part, Table};
use crate::sector::{self, Dev};

/// Taglia di uno slot: 128 MiB.
pub const SLOT: u64 = 128 * 2048;
/// `grubenv` nella partizione EFI (1024 byte, riscritto sul posto).
pub const ENV: &str = "boot/grub/grubenv";
/// Formato più nuovo di Kintsugi che il sistema di uno slot legge: 1 = record Zstd (`mkiso.sh`).
pub const FORMAT: &str = "boot/formato.txt";
/// Numero di build dentro lo slot.
pub const BUILD: &str = "boot/build.txt";

/// Nome della partizione e del volume di uno slot (`b'a'` o `b'b'`).
pub fn label(s: u8) -> &'static str {
    if s == b'b' { "HAIKU-B" } else { "HAIKU-A" }
}

pub fn other(s: u8) -> u8 {
    if s == b'b' { b'a' } else { b'b' }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Env {
    /// Slot buono (`b'a'`/`b'b'`).
    pub slot: u8,
    /// Slot da provare una volta al prossimo avvio.
    pub try_: Option<u8>,
    /// Slot avviato ora (lo scrive GRUB).
    pub boot: Option<u8>,
    /// Ultimo slot provato (lo scrive GRUB col tentativo): se non è quello avviato, la prova è fallita.
    pub tried: Option<u8>,
    /// Protezione DMA: `1` o `2` avvii che non sono (ancora) arrivati alla scrivania, `n` spenta da GRUB.
    pub dma: Option<u8>,
}

impl Env {
    /// Blocco `grubenv` di 1024 byte, riempito di `#` come fa GRUB.
    pub fn block(&self) -> Vec<u8> {
        let c = |o: Option<u8>| o.map(|b| (b as char).to_string()).unwrap_or_default();
        let mut v = format!("# GRUB Environment Block\nhaiku_slot={}\nhaiku_try={}\nhaiku_boot={}\nhaiku_tried={}\nhaiku_dma={}\n", self.slot as char, c(self.try_), c(self.boot), c(self.tried), c(self.dma)).into_bytes();
        v.resize(1024, b'#');
        v
    }

    pub fn parse(b: &[u8]) -> Option<Env> {
        let t = core::str::from_utf8(b.get(..1024)?).ok()?;
        t.starts_with("# GRUB Environment Block\n").then_some(())?;
        let mut e = Env { slot: b'a', ..Env::default() };
        for l in t.lines() {
            let one = |v: &str| matches!(v, "a" | "b").then(|| v.as_bytes()[0]);
            match l.split_once('=') {
                Some(("haiku_slot", v)) => e.slot = one(v).unwrap_or(b'a'),
                Some(("haiku_try", v)) => e.try_ = one(v),
                Some(("haiku_boot", v)) => e.boot = one(v),
                Some(("haiku_tried", v)) => e.tried = one(v),
                Some(("haiku_dma", v)) => e.dma = matches!(v, "1" | "2" | "n").then(|| v.as_bytes()[0]),
                _ => {}
            }
        }
        Some(e)
    }
}

/// Partizioni EFI, A e B; `None` se il disco non ha lo schema a slot.
pub fn parts(d: &Dev) -> Option<[Part; 3]> {
    let (t, _) = Table::read(d).ok()?;
    let by = |n: &str| t.parts.iter().find(|p| p.name == n).cloned();
    Some([t.parts.iter().find(|p| p.kind == crate::gpt::Kind::Efi && p.name == "EFI")?.clone(), by(label(b'a'))?, by(label(b'b'))?])
}

pub fn read(d: &Dev) -> Option<Env> {
    Env::parse(&fat32::read_file(d, &parts(d)?[0], ENV)?)
}

/// Riscrive `grubenv` sul posto (due settori, poi flush).
pub fn write(d: &Dev, e: &Env) -> Result<(), ()> {
    let esp = &parts(d).ok_or(())?[0];
    let (lba, size) = fat32::find(d, esp, ENV).ok_or(())?;
    if size != 1024 {
        return Err(());
    }
    sector::write(d, lba, &e.block())?;
    sector::flush(d)
}

/// Build installata in uno slot (`None` se vuoto o rovinato).
pub fn build(d: &Dev, s: u8) -> Option<u32> {
    let p = &parts(d)?[if s == b'b' { 2 } else { 1 }];
    core::str::from_utf8(&fat32::read_file(d, p, BUILD)?).ok()?.trim().parse().ok()
}

/// Ogni slot con un sistema legge il formato `level`: solo allora lo si può scrivere, perché si può sempre
/// tornare all'altra copia.
pub fn all_read(d: &Dev, level: u32) -> bool {
    [b'a', b'b'].into_iter().all(|s| {
        build(d, s).is_none() || file(d, s, FORMAT).and_then(|b| core::str::from_utf8(&b).ok()?.trim().parse::<u32>().ok()).is_some_and(|f| f >= level)
    })
}

/// Un file dello slot `s`.
pub fn file(d: &Dev, s: u8, name: &str) -> Option<Vec<u8>> {
    fat32::read_file(d, &parts(d)?[if s == b'b' { 2 } else { 1 }], name)
}

/// Riscrive da zero lo slot `s` con i file dati (percorsi `boot/...`) e la build.
/// Non tocca `grubenv`: lo slot diventa avviabile solo con `arm`.
pub fn stage(d: &Dev, s: u8, files: &[(&str, &[u8])], build: u32, id: u32) -> Result<(), String> {
    let p = &parts(d).ok_or("disco senza slot A/B")?[if s == b'b' { 2 } else { 1 }];
    let b = format!("{build}\n");
    let mut all: Vec<(&str, &[u8])> = files.to_vec();
    all.push((BUILD, b.as_bytes()));
    fat32::format(d, p, label(s), id).map_err(|e| format!("formattazione: {e:?}"))?;
    fat32::write_files(d, p, &all).map_err(|e| format!("scrittura: {e:?}"))?;
    // Rilettura: ogni file deve tornare uguale.
    for (n, data) in &all {
        if !fat32::same(d, p, n, data) {
            return Err(format!("rilettura diversa: {n}"));
        }
    }
    Ok(())
}

/// Prossimo avvio: prova lo slot `s` una volta.
pub fn arm(d: &Dev, s: u8) -> Result<(), ()> {
    let mut e = read(d).ok_or(())?;
    e.try_ = Some(s);
    write(d, &e)
}

/// La scrivania c'è. `on`: la protezione DMA è accesa, quindi ha funzionato e il conto riparte. Vero se invece
/// l'ha spenta GRUB, dopo due avvii non riusciti.
pub fn started(d: &Dev, on: bool) -> bool {
    let Some(mut e) = read(d) else { return false };
    if on && e.dma.take().is_some() {
        let _ = write(d, &e);
    }
    !on && e.dma == Some(b'n')
}

/// Esito di `confirm`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Confirm {
    /// Niente da fare: si è avviato lo slot buono.
    Same,
    /// Lo slot provato è partito: ora è quello buono.
    Promoted,
    /// Lo slot provato (`u8`) non è partito: si è tornati a quello buono.
    RolledBack(u8),
}

/// Avvio sano: lo slot avviato diventa quello buono e si dice com'è andata l'ultima prova.
pub fn confirm(d: &Dev) -> Result<Confirm, ()> {
    let mut e = read(d).ok_or(())?;
    let boot = e.boot.unwrap_or(e.slot);
    let r = match e.tried {
        Some(t) if t != boot => Confirm::RolledBack(t),
        _ if boot != e.slot => Confirm::Promoted,
        _ => Confirm::Same,
    };
    if r != Confirm::Same || e.tried.is_some() {
        e.slot = boot;
        e.tried = None;
        write(d, &e)?;
    }
    Ok(r)
}
