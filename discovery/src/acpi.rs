//! Tabelle ACPI per PCIe e IOMMU, lette da byte già copiati o mappati dal kernel:
//! - MCFG: dove sta la finestra ECAM (spazio di configurazione esteso) per ogni segmento;
//! - DMAR: unità Intel VT-d, zone riservate del firmware (RMRR), porte ATS, flag di opt-in;
//! - IVRS: unità AMD-Vi e i dispositivi che coprono.
//! Ogni tabella si verifica: firma, lunghezza, checksum. Le strutture rotte fermano la lettura.
use crate::checksum_ok;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Truncated,
    Signature,
    Checksum,
}

fn u16at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
fn u32at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}
fn u64at(b: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(o..o + 8)?.try_into().ok()?))
}

/// Verifica l'intestazione (36 byte) e restituisce la tabella tagliata alla sua lunghezza.
pub fn table<'a>(b: &'a [u8], sig: &[u8; 4]) -> Result<&'a [u8], Error> {
    if b.get(0..4).ok_or(Error::Truncated)? != sig {
        return Err(Error::Signature);
    }
    let len = u32at(b, 4).ok_or(Error::Truncated)? as usize;
    let t = b.get(..len).filter(|_| len >= 36).ok_or(Error::Truncated)?;
    if !checksum_ok(t) {
        return Err(Error::Checksum);
    }
    Ok(t)
}

/// Lunghezza dichiarata dall'intestazione (per sapere quanti byte leggere).
pub fn length(header: &[u8]) -> Option<usize> {
    u32at(header, 4).map(|n| n as usize)
}

// ---------------------------------------------------------------- MCFG

/// Una finestra ECAM: bus `[start_bus, end_bus]` del segmento, a partire da `base`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ecam {
    pub base: u64,
    pub segment: u16,
    pub start_bus: u8,
    pub end_bus: u8,
}

impl Ecam {
    /// Indirizzo della funzione `bus:dev.func`, registro `reg`; `None` fuori dai bus coperti.
    pub fn addr(&self, bus: u8, dev: u8, func: u8, reg: u16) -> Option<u64> {
        (self.start_bus..=self.end_bus).contains(&bus).then(|| {
            self.base + (((bus - self.start_bus) as u64) << 20 | (dev as u64 & 31) << 15 | (func as u64 & 7) << 12 | (reg as u64 & 0xFFF))
        })
    }
    /// Byte della finestra (1 MB per bus).
    pub fn len(&self) -> u64 {
        ((self.end_bus as u64).saturating_sub(self.start_bus as u64) + 1) << 20
    }
    pub fn is_empty(&self) -> bool {
        self.end_bus < self.start_bus
    }
}

/// Finestre della MCFG (dopo 36 byte di intestazione e 8 riservati, voci da 16 byte).
pub fn mcfg(t: &[u8]) -> impl Iterator<Item = Ecam> + '_ {
    let n = t.len().saturating_sub(44) / 16;
    (0..n).filter_map(move |i| {
        let o = 44 + i * 16;
        Some(Ecam { base: u64at(t, o)?, segment: u16at(t, o + 8)?, start_bus: t[o + 10], end_bus: t[o + 11] })
    })
}

// ---------------------------------------------------------------- DMAR

/// Flag della DMAR: rimappatura degli interrupt, x2APIC opt-out, DMA protetto dal firmware fino
/// al sistema operativo (il firmware chiede di mantenere attiva la protezione: Thunderbolt).
pub const DMAR_INTR_REMAP: u8 = 1;
pub const DMAR_X2APIC_OPT_OUT: u8 = 2;
pub const DMAR_DMA_CTRL_OPT_IN: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dmar {
    /// Larghezza degli indirizzi DMA dell'host, in bit.
    pub width: u8,
    pub flags: u8,
}

/// Ambito di dispositivo: tipo (1 endpoint, 2 bridge e tutto sotto, 3 IOAPIC, 4 HPET, 5 ACPI) e
/// percorso dal bus di partenza (fino a 4 passi dev.func).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scope {
    pub kind: u8,
    pub id: u8,
    pub bus: u8,
    pub path: [(u8, u8); 4],
    pub hops: u8,
}

/// Strutture di rimappatura.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remap<'a> {
    /// Unità VT-d: registri a `base`. `all` = copre tutti i dispositivi del segmento non elencati altrove.
    Drhd { base: u64, segment: u16, all: bool, scopes: &'a [u8] },
    /// Memoria che il firmware usa con il DMA (USB legacy, grafica): va mappata ai dispositivi elencati.
    Rmrr { segment: u16, base: u64, limit: u64, scopes: &'a [u8] },
    /// Porte root con ATS.
    Atsr { segment: u16, all: bool, scopes: &'a [u8] },
    /// Dispositivi che usano ATS e la cui traduzione va controllata (SATC).
    Satc { segment: u16, scopes: &'a [u8] },
    Other(u16),
}

pub fn dmar(t: &[u8]) -> Option<(Dmar, impl Iterator<Item = Remap<'_>>)> {
    let h = Dmar { width: *t.get(36)? + 1, flags: *t.get(37)? };
    Some((h, structs(t, 48, 4).map(|(ty, s)| match ty {
        0 => Remap::Drhd { base: u64at(s, 8).unwrap_or(0), segment: u16at(s, 6).unwrap_or(0), all: s[4] & 1 != 0, scopes: s.get(16..).unwrap_or(&[]) },
        1 => Remap::Rmrr {
            segment: u16at(s, 6).unwrap_or(0),
            base: u64at(s, 8).unwrap_or(0),
            limit: u64at(s, 16).unwrap_or(0),
            scopes: s.get(24..).unwrap_or(&[]),
        },
        2 => Remap::Atsr { segment: u16at(s, 6).unwrap_or(0), all: s[4] & 1 != 0, scopes: s.get(8..).unwrap_or(&[]) },
        5 => Remap::Satc { segment: u16at(s, 6).unwrap_or(0), scopes: s.get(8..).unwrap_or(&[]) },
        n => Remap::Other(n as u16),
    })))
}

/// Strutture con intestazione tipo/lunghezza a partire da `start`. `wide` = 4 (tipo u16, lunghezza
/// u16: DMAR) o 2 (tipo u8, flag u8, lunghezza u16 a +2: IVRS). Lunghezza minima 4.
fn structs(t: &[u8], start: usize, wide: u8) -> impl Iterator<Item = (u16, &[u8])> {
    let mut o = start;
    core::iter::from_fn(move || {
        let ty = if wide == 4 { u16at(t, o)? } else { *t.get(o)? as u16 };
        let len = u16at(t, o + 2)? as usize;
        let s = t.get(o..o + len).filter(|_| len >= 8)?;
        o += len;
        Some((ty, s))
    })
}

/// Ambiti di dispositivo di una struttura DMAR.
pub fn scopes(b: &[u8]) -> impl Iterator<Item = Scope> + '_ {
    let mut o = 0;
    core::iter::from_fn(move || {
        let len = *b.get(o + 1)? as usize;
        let s = b.get(o..o + len).filter(|_| len >= 6)?;
        o += len;
        let mut sc = Scope { kind: s[0], id: s[4], bus: s[5], path: [(0, 0); 4], hops: 0 };
        for (i, p) in s[6..].chunks_exact(2).take(4).enumerate() {
            sc.path[i] = (p[0], p[1]);
            sc.hops = i as u8 + 1;
        }
        Some(sc)
    })
}

/// Registri delle unità VT-d del segmento 0.
pub fn units(t: &[u8]) -> impl Iterator<Item = u64> + '_ {
    dmar(t).into_iter().flat_map(|d| d.1).filter_map(|r| match r {
        Remap::Drhd { base, segment: 0, .. } => Some(base),
        _ => None,
    })
}

/// Registri dell'unità VT-d che copre tutto ciò che sta sotto il bridge `dev.func` del bus 0
/// (segmento 0): quella che lo elenca come bridge, altrimenti quella "tutti". `None` = nessuna, o
/// caso ambiguo (due unità, o un'altra unità che elenca qualcosa più in basso): chi chiama blocca.
pub fn unit_below(t: &[u8], dev: u8, func: u8) -> Option<u64> {
    let (mut named, mut all) = (None, None);
    for r in dmar(t)?.1 {
        let Remap::Drhd { base, segment: 0, all: a, scopes: sc } = r else { continue };
        if a && all.replace(base).is_some() {
            return None;
        }
        for s in scopes(sc).filter(|s| matches!(s.kind, 1 | 2) && s.bus == 0 && s.path[0] == (dev, func)) {
            if s.hops != 1 || s.kind != 2 || named.replace(base).is_some() {
                return None;
            }
        }
    }
    named.or(all)
}

/// Registri dell'unità VT-d di un dispositivo (o ponte) `dev.func` del bus 0, segmento 0: quella che lo
/// elenca, altrimenti quella "tutti".
pub fn unit_of(t: &[u8], dev: u8, func: u8) -> Option<u64> {
    let mut all_base = None;
    for r in dmar(t)?.1 {
        let Remap::Drhd { base, segment: 0, all, scopes: sc } = r else { continue };
        if scopes(sc).any(|s| matches!(s.kind, 1 | 2) && s.bus == 0 && s.hops == 1 && s.path[0] == (dev, func)) {
            return Some(base);
        }
        all_base = all_base.or(all.then_some(base));
    }
    all_base
}

// ---------------------------------------------------------------- IVRS

/// IVinfo: bit 1 = il firmware chiede di mantenere la protezione DMA (come il flag di opt-in DMAR).
pub const IVINFO_DMA_REMAP: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ivhd<'a> {
    /// 0x10, 0x11 o 0x40 (le ultime due con EFR).
    pub kind: u8,
    pub flags: u8,
    /// Device id dell'IOMMU stessa (bus:dev.fn).
    pub device: u16,
    pub cap_offset: u16,
    pub base: u64,
    pub segment: u16,
    pub info: u16,
    pub efr: Option<u64>,
    /// Voci di dispositivo (formato in `ivhd_entries`).
    pub entries: &'a [u8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ivrs<'a> {
    Hardware(Ivhd<'a>),
    /// IVMD (0x20..0x22): memoria da lasciare al firmware, come RMRR.
    Memory { kind: u8, device: u16, start: u64, len: u64 },
    Other(u8),
}

/// Info (IVinfo a +36) e blocchi della IVRS (da +48).
pub fn ivrs(t: &[u8]) -> Option<(u32, impl Iterator<Item = Ivrs<'_>>)> {
    let info = u32at(t, 36)?;
    Some((info, structs(t, 48, 2).map(|(ty, s)| {
        let ty = ty as u8;
        match ty {
            0x10 | 0x11 | 0x40 => {
                let head = if ty == 0x10 { 24 } else { 40 };
                Ivrs::Hardware(Ivhd {
                    kind: ty,
                    flags: s[1],
                    device: u16at(s, 4).unwrap_or(0),
                    cap_offset: u16at(s, 6).unwrap_or(0),
                    base: u64at(s, 8).unwrap_or(0),
                    segment: u16at(s, 16).unwrap_or(0),
                    info: u16at(s, 18).unwrap_or(0),
                    efr: if ty == 0x10 { None } else { u64at(s, 24) },
                    entries: s.get(head..).unwrap_or(&[]),
                })
            }
            0x20..=0x22 => Ivrs::Memory { kind: ty, device: u16at(s, 4).unwrap_or(0), start: u64at(s, 16).unwrap_or(0), len: u64at(s, 24).unwrap_or(0) },
            n => Ivrs::Other(n),
        }
    })))
}

/// Voce di dispositivo di un IVHD: tipo, device id, impostazioni DTE. Tipi: 1 tutti, 2 uno,
/// 3 inizio intervallo, 4 fine, 0x42/0x43 alias, 0x46/0x47 estesi, 0x48 speciale (IOAPIC, HPET).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DevEntry {
    pub kind: u8,
    pub device: u16,
    pub dte: u8,
}

pub fn ivhd_entries(b: &[u8]) -> impl Iterator<Item = DevEntry> + '_ {
    let mut o = 0;
    core::iter::from_fn(move || {
        let kind = *b.get(o)?;
        let len = match kind {
            0..=63 => 4,
            64..=127 => 8,
            // 0xF0: ACPI HID, lunghezza variabile (UID a +19, lunghezza UID a +21).
            0xF0 => 22 + *b.get(o + 21)? as usize,
            _ => return None,
        };
        let e = b.get(o..o + len)?;
        o += len;
        Some(DevEntry { kind, device: u16at(e, 1).unwrap_or(0), dte: e[3] })
    })
}

/// Registri delle unità AMD-Vi del segmento 0, una volta sola ciascuna: la stessa unità può avere
/// più blocchi (0x10, 0x11, 0x40), dal più vecchio al più completo.
pub fn amd_units(t: &[u8]) -> impl Iterator<Item = Ivhd<'_>> {
    let all = move || {
        ivrs(t).into_iter().flat_map(|i| i.1).filter_map(|b| match b {
            Ivrs::Hardware(h) if h.segment == 0 => Some(h),
            _ => None,
        })
    };
    all().enumerate().filter(move |(i, h)| !all().enumerate().any(|(j, o)| o.base == h.base && (o.kind, *i) > (h.kind, j))).map(|(_, h)| h)
}

/// Il blocco elenca `rid`? `Some(true)`: sì, ma le sue richieste portano il nome di un altro (alias).
fn listed(h: &Ivhd, rid: u16) -> Option<bool> {
    let (mut got, mut from) = (None, None);
    for e in ivhd_entries(h.entries) {
        let hit = match e.kind {
            1 => true,
            2 | 0x42 | 0x46 => e.device == rid,
            3 | 0x43 | 0x47 => {
                from = Some((e.device, e.kind == 0x43));
                continue;
            }
            4 => {
                let Some((a, alias)) = from.take() else { continue };
                if (a..=e.device).contains(&rid) {
                    got = Some(alias || got == Some(true));
                }
                continue;
            }
            _ => false,
        };
        if hit {
            got = Some(e.kind == 0x42 || got == Some(true));
        }
    }
    got
}

/// Registri dell'unità AMD-Vi del dispositivo `rid` (segmento 0). `None`: nessuna, più d'una, o il
/// dispositivo si presenta con il nome di un altro.
pub fn amd_unit_of(t: &[u8], rid: u16) -> Option<u64> {
    let mut it = amd_units(t).filter_map(|h| listed(&h, rid).map(|alias| (h.base, alias)));
    it.next().filter(|x| !x.1 && it.next().is_none()).map(|x| x.0)
}

/// Come `amd_unit_of` per la porta `rid` e per tutto ciò che sta sotto, bus `[first, last]`: chi sta
/// sotto una porta passa dalla stessa unità, e nessun'altra deve dire che è suo.
pub fn amd_unit_below(t: &[u8], rid: u16, first: u8, last: u8) -> Option<u64> {
    let base = amd_unit_of(t, rid)?;
    let other = |r: u16| amd_units(t).any(|h| h.base != base && listed(&h, r).is_some());
    (!(first..=last).any(|b| (0..=0xFF).any(|f| other((b as u16) << 8 | f)))).then_some(base)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tabella con intestazione valida (checksum calcolato) e corpo `body`.
    fn mk(sig: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut t = vec![0u8; 36];
        t[0..4].copy_from_slice(sig);
        t.extend_from_slice(body);
        let n = t.len() as u32;
        t[4..8].copy_from_slice(&n.to_le_bytes());
        let s = t.iter().fold(0u8, |a, x| a.wrapping_add(*x));
        t[9] = 0u8.wrapping_sub(s);
        t
    }

    #[test]
    fn mcfg_di_q35() {
        let mut body = vec![0u8; 8];
        body.extend_from_slice(&0xB000_0000u64.to_le_bytes());
        body.extend_from_slice(&[0, 0, 0, 0xFF, 0, 0, 0, 0]);
        let t = mk(b"MCFG", &body);
        let t = table(&t, b"MCFG").unwrap();
        let e: Vec<_> = mcfg(t).collect();
        assert_eq!(e, [Ecam { base: 0xB000_0000, segment: 0, start_bus: 0, end_bus: 255 }]);
        assert_eq!(e[0].len(), 256 << 20);
        assert_eq!(e[0].addr(1, 0, 0, 0x100), Some(0xB010_0100));
        let part = Ecam { start_bus: 0x10, end_bus: 0x1F, ..e[0] };
        assert_eq!(part.addr(0x10, 0, 0, 0), Some(0xB000_0000));
        assert_eq!(part.addr(0x20, 0, 0, 0), None);
    }

    #[test]
    fn intestazione_verificata() {
        let mut t = mk(b"MCFG", &[0; 8]);
        assert_eq!(table(&t, b"DMAR"), Err(Error::Signature));
        assert_eq!(table(&t[..20], b"MCFG"), Err(Error::Truncated));
        t[40] = 1;
        assert_eq!(table(&t, b"MCFG"), Err(Error::Checksum));
    }

    /// DMAR come quella di QEMU con intel-iommu: una DRHD "tutti" a 0xFED90000, più una RMRR con
    /// un ambito endpoint 00:14.0 e una SATC.
    fn dmar_qemu() -> Vec<u8> {
        let mut b = vec![38, DMAR_INTR_REMAP | DMAR_DMA_CTRL_OPT_IN];
        b.resize(12, 0);
        // DRHD: tipo 0, lunghezza 16, flag 1, segmento 0, base.
        b.extend_from_slice(&[0, 0, 16, 0, 1, 0, 0, 0]);
        b.extend_from_slice(&0xFED9_0000u64.to_le_bytes());
        // RMRR: tipo 1, lunghezza 24 + 8 (ambito), segmento 0, base, limite, ambito 00:14.0.
        b.extend_from_slice(&[1, 0, 32, 0, 0, 0, 0, 0]);
        b.extend_from_slice(&0x7F00_0000u64.to_le_bytes());
        b.extend_from_slice(&0x7F0F_FFFFu64.to_le_bytes());
        b.extend_from_slice(&[1, 8, 0, 0, 0, 0, 0x14, 0]);
        // SATC: tipo 5, lunghezza 8 + 10 (ambito con due passi).
        b.extend_from_slice(&[5, 0, 18, 0, 0, 0, 0, 0]);
        b.extend_from_slice(&[2, 10, 0, 0, 0, 0, 0x1C, 0, 0, 0]);
        mk(b"DMAR", &b)
    }

    #[test]
    fn dmar_strutture_e_ambiti() {
        let t = dmar_qemu();
        let t = table(&t, b"DMAR").unwrap();
        let (h, it) = dmar(t).unwrap();
        assert_eq!(h, Dmar { width: 39, flags: 5 });
        let v: Vec<_> = it.collect();
        assert_eq!(v.len(), 3);
        assert!(matches!(v[0], Remap::Drhd { base: 0xFED9_0000, all: true, .. }));
        let Remap::Rmrr { base, limit, scopes: s, .. } = v[1] else { panic!() };
        assert_eq!((base, limit), (0x7F00_0000, 0x7F0F_FFFF));
        let sc: Vec<_> = scopes(s).collect();
        assert_eq!((sc[0].kind, sc[0].bus, sc[0].hops, sc[0].path[0]), (1, 0, 1, (0x14, 0)));
        let Remap::Satc { scopes: s, .. } = v[2] else { panic!() };
        let sc: Vec<_> = scopes(s).collect();
        assert_eq!((sc[0].kind, sc[0].hops, sc[0].path[1]), (2, 2, (0, 0)));
    }

    /// Unità con ambiti `(tipo, dev, func)` sul bus 0.
    fn drhd(b: &mut Vec<u8>, base: u64, all: bool, sc: &[(u8, u8, u8)]) {
        b.extend_from_slice(&[0, 0, 16 + 8 * sc.len() as u8, 0, all as u8, 0, 0, 0]);
        b.extend_from_slice(&base.to_le_bytes());
        for s in sc {
            b.extend_from_slice(&[s.0, 8, 0, 0, 0, 0, s.1, s.2]);
        }
    }

    #[test]
    fn unita_della_porta() {
        let table = |f: &dyn Fn(&mut Vec<u8>)| {
            let mut b = vec![38, 0];
            b.resize(12, 0);
            f(&mut b);
            mk(b"DMAR", &b)
        };
        // Forma vera di QEMU 8.2: una unità, flag "tutti" spento, ogni dispositivo elencato.
        let q = table(&|b| drhd(b, 0xFED9_0000, false, &[(3, 0, 0), (1, 0, 0), (2, 3, 0), (1, 0x1F, 0)]));
        assert_eq!(unit_below(&q, 3, 0), Some(0xFED9_0000));
        assert_eq!(unit_below(&q, 4, 0), None, "porta non elencata");
        // Portatile: prima unità solo per la grafica, seconda per tutto il resto.
        let p = table(&|b| {
            drhd(b, 0xFED9_0000, false, &[(1, 2, 0)]);
            drhd(b, 0xFED9_1000, true, &[(3, 0x1E, 7)]);
        });
        assert_eq!(unit_below(&p, 7, 0), Some(0xFED9_1000));
        assert_eq!(units(&p).collect::<Vec<_>>(), [0xFED9_0000, 0xFED9_1000]);
        // La porta Thunderbolt con un'unità propria vince su "tutti".
        let t = table(&|b| {
            drhd(b, 0xFED8_4000, false, &[(2, 7, 0)]);
            drhd(b, 0xFED9_1000, true, &[]);
        });
        assert_eq!((unit_below(&t, 7, 0), unit_below(&t, 7, 1)), (Some(0xFED8_4000), Some(0xFED9_1000)));
        let two = table(&|b| {
            drhd(b, 1, true, &[]);
            drhd(b, 2, true, &[]);
        });
        assert_eq!(unit_below(&two, 7, 0), None);
    }

    #[test]
    fn dmar_rotta_si_ferma() {
        let mut t = dmar_qemu();
        t[48 + 2] = 3; // lunghezza 3 della prima struttura: illeggibile
        let (_, it) = dmar(&t).unwrap();
        assert_eq!(it.count(), 0);
    }

    #[test]
    fn ivrs_amd() {
        let mut b = Vec::new();
        b.extend_from_slice(&(IVINFO_DMA_REMAP | 0x30 << 8).to_le_bytes());
        b.resize(12, 0);
        // IVHD 0x11: lunghezza 40 + 4 + 4 + 4, device 00:00.2, cap 0x40, base, segmento 0.
        let mut h = vec![0x11, 0xB0, 52, 0, 0x02, 0x00, 0x40, 0];
        h.extend_from_slice(&0xFEB8_0000u64.to_le_bytes());
        h.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
        h.extend_from_slice(&0x1234u64.to_le_bytes());
        h.resize(40, 0);
        h.extend_from_slice(&[3, 0x08, 0x00, 0]); // inizio intervallo 00:01.0
        h.extend_from_slice(&[4, 0xFF, 0x00, 0]); // fine 00:1f.7
        h.extend_from_slice(&[1, 0, 0, 0]); // tutti
        b.extend_from_slice(&h);
        // IVMD 0x21: lunghezza 32, device 00:14.0, inizio, lunghezza.
        let mut m = vec![0x21, 0, 32, 0, 0xA0, 0, 0, 0];
        m.resize(16, 0);
        m.extend_from_slice(&0x9_0000u64.to_le_bytes());
        m.extend_from_slice(&0x1000u64.to_le_bytes());
        b.extend_from_slice(&m);
        let t = mk(b"IVRS", &b);
        let t = table(&t, b"IVRS").unwrap();
        let (info, it) = ivrs(t).unwrap();
        assert_eq!(info & IVINFO_DMA_REMAP, IVINFO_DMA_REMAP);
        let v: Vec<_> = it.collect();
        let Ivrs::Hardware(hw) = v[0] else { panic!() };
        assert_eq!((hw.kind, hw.device, hw.cap_offset, hw.base, hw.efr), (0x11, 2, 0x40, 0xFEB8_0000, Some(0x1234)));
        let e: Vec<_> = ivhd_entries(hw.entries).map(|e| (e.kind, e.device)).collect();
        assert_eq!(e, [(3, 0x0008), (4, 0x00FF), (1, 0)]);
        assert_eq!(v[1], Ivrs::Memory { kind: 0x21, device: 0xA0, start: 0x9_0000, len: 0x1000 });
    }

    /// IVRS con blocchi `(tipo, base, voci)`.
    fn ivrs_of(blocks: &[(u8, u64, &[[u8; 4]])]) -> Vec<u8> {
        let mut b = vec![0; 12];
        for (kind, base, e) in blocks {
            let head = if *kind == 0x10 { 24 } else { 40 };
            let mut h = vec![*kind, 0, (head + 4 * e.len()) as u8, 0, 2, 0, 0x40, 0];
            h.extend_from_slice(&base.to_le_bytes());
            h.resize(head, 0);
            e.iter().for_each(|x| h.extend_from_slice(x));
            b.extend_from_slice(&h);
        }
        mk(b"IVRS", &b)
    }

    #[test]
    fn unita_amd() {
        // Un PC: la stessa unità in due blocchi, tutto da 00:00.3 a ff:1f.6.
        let pc: &[[u8; 4]] = &[[3, 3, 0, 0], [4, 0xFE, 0xFF, 0]];
        let t = ivrs_of(&[(0x10, 0xFD00_0000, pc), (0x11, 0xFD00_0000, pc)]);
        assert_eq!(amd_units(&t).map(|h| (h.kind, h.base)).collect::<Vec<_>>(), [(0x11, 0xFD00_0000)]);
        assert_eq!((amd_unit_of(&t, 0x18), amd_unit_of(&t, 0)), (Some(0xFD00_0000), None));
        assert_eq!(amd_unit_below(&t, 0x18, 1, 40), Some(0xFD00_0000));
        // QEMU: ogni dispositivo per nome; la porta 00:03.0, il suo bus non elencato.
        let t = ivrs_of(&[(0x10, 0xFED8_0000, &[[2, 0x10, 0, 0], [2, 0x18, 0, 0]])]);
        assert_eq!(amd_unit_below(&t, 0x18, 1, 4), Some(0xFED8_0000));
        assert_eq!(amd_unit_below(&t, 0x20, 1, 4), None, "porta non elencata");
        // Server: due unità, ognuna i suoi bus. Se dicono la stessa cosa non si sceglie.
        let t = ivrs_of(&[(0x11, 1, &[[3, 0, 0, 0], [4, 0xFF, 0x3F, 0]]), (0x11, 2, &[[3, 0, 0x40, 0], [4, 0xFF, 0x7F, 0]])]);
        assert_eq!((amd_unit_of(&t, 0x18), amd_unit_of(&t, 0x4018)), (Some(1), Some(2)));
        assert_eq!((amd_unit_below(&t, 0x18, 1, 8), amd_unit_below(&t, 0x18, 1, 0x41)), (Some(1), None));
        let t = ivrs_of(&[(0x11, 1, &[[1, 0, 0, 0]]), (0x11, 2, &[[1, 0, 0, 0]])]);
        assert_eq!(amd_unit_of(&t, 0x18), None);
        // Alias: 05:00.0 si presenta come il suo ponte.
        let t = ivrs_of(&[(0x11, 1, &[[1, 0, 0, 0], [0x42, 0, 5, 0], [0, 0x28, 0, 0]])]);
        assert_eq!((amd_unit_of(&t, 0x500), amd_unit_of(&t, 0x501)), (None, Some(1)));
    }
}
