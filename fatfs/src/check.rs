//! Controllo e riparazione. `scan` percorre l'albero e prepara le correzioni in memoria: `check`
//! le butta, `repair` le scrive, ma solo se non resta nulla di irreparabile (altrimenti cluster
//! di cartelle illeggibili sembrerebbero persi).

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use haiku_vol::{Disk, Error, Report, Why};

use crate::rw::{Dir, Vol, EOC};
use crate::{le16, le32, Entry};

/// Correzioni alle cartelle: (byte sul disco, contenuto).
pub(crate) type Patches = Vec<(u64, Vec<u8>)>;

struct Ref<'a, D: Disk + ?Sized>(&'a mut D);

impl<D: Disk + ?Sized> Disk for Ref<'_, D> {
    fn len(&self) -> u64 {
        self.0.len()
    }
    fn read(&mut self, off: u64, buf: &mut [u8]) -> Result<(), Error> {
        self.0.read(off, buf)
    }
    fn write(&mut self, off: u64, data: &[u8]) -> Result<(), Error> {
        self.0.write(off, data)
    }
    fn flush(&mut self) -> Result<(), Error> {
        self.0.flush()
    }
}

/// Controlla un volume FAT16, FAT32 o exFAT. Non scrive.
pub fn check<D: Disk + ?Sized>(disk: &mut D) -> Result<Report, Error> {
    Ok(Vol::load(Ref(disk))?.scan()?.0)
}

/// Ripara ciò che si può senza perdere dati. Torna ciò che ha trovato; se qualcosa non è
/// riparabile non scrive nulla.
pub fn repair<D: Disk + ?Sized>(disk: &mut D) -> Result<Report, Error> {
    let mut s = Vol::load(Ref(disk))?;
    let (report, patches) = s.scan()?;
    if report.ok() || report.problems.iter().any(|p| !p.fixable) {
        return Ok(report);
    }
    if let Some(w) = s.ro {
        return Err(Error::ReadOnly(w));
    }
    s.set_dirty(true)?;
    for (at, bytes) in patches {
        s.disk.write(at, &bytes)?;
    }
    s.disk.flush()?;
    s.finish()?;
    Ok(report)
}

/// Cancella i posti `a..b` di una cartella.
fn erase(patches: &mut Patches, d: &Dir, exfat: bool, a: usize, b: usize) {
    for i in a..b {
        let x = if exfat { d.raw[i * 32] & 0x7F } else { 0xE5 };
        patches.push((d.off(i), vec![x]));
    }
}

impl<D: Disk> Vol<D> {
    pub(crate) fn scan(&mut self) -> Result<(Report, Patches), Error> {
        let (mut r, mut patches) = (Report::default(), Patches::new());
        let exfat = self.exfat();
        let end = self.v.clusters + 2;
        let cl = self.v.cluster;

        let (o, bit) = self.flag();
        let bits = self.clean_bits();
        if self.boot[o] & bit != 0 || bits != 0 && self.value(1) & bits != bits {
            r.push("Il volume non è stato smontato bene: verrà segnato pulito.", true);
        }
        let free = self.free_count();
        if let Some((_, b)) = self.fsinfo()? {
            if le32(&b, 488) != EOC && le32(&b, 488) != free {
                r.push("Il conto dello spazio libero è sbagliato: verrà rifatto.", true);
            }
        }
        if self.copies() == 2 {
            let w = if bits == 0xC000 { 2 } else { 4 };
            let (mut a, mut b) = ([0u8; 512], [0u8; 512]);
            let len = end as u64 * w;
            for at in (0..len).step_by(512) {
                let n = (len - at).min(512) as usize;
                self.disk.read(self.v.fat + at, &mut a[..n])?;
                self.disk.read(self.v.fat + self.fat_bytes() + at, &mut b[..n])?;
                if a[..n] != b[..n] {
                    r.push("Le due copie della FAT sono diverse: la seconda verrà rifatta dalla prima.", true);
                    self.dirty_fat.extend(0..len.div_ceil(512) as usize);
                    break;
                }
            }
        }

        let mut seen = vec![false; end as usize];
        let take = |seen: &mut [bool], chain: &[u32]| chain.iter().all(|&c| !core::mem::replace(&mut seen[c as usize], true));
        for (first, len) in self.system.clone() {
            let chain = self.chain(first, false, len)?;
            take(&mut seen, &chain);
        }
        // Voci già viste per primo cluster: (lunghezza, cartella).
        let mut firsts: BTreeMap<u32, (u64, bool)> = BTreeMap::new();
        let root = self.v.root();
        match self.chain(root.first, false, 0) {
            Ok(chain) => {
                take(&mut seen, &chain);
            }
            Err(_) => r.push("La catena della cartella principale è rotta.", false),
        }
        // (cartella, cluster della madre, percorso).
        let mut todo: Vec<(Entry, u32, String)> = vec![(root.clone(), 0, String::new())];
        while let Some((dir, parent, path)) = todo.pop() {
            let Ok(d) = self.dir(&dir) else {
                r.push(format!("La cartella {path}/ non si legge."), false);
                continue;
            };
            let slots = d.raw.len() / 32;
            let used = d.raw.chunks_exact(32).position(|e| e[0] == 0).unwrap_or(slots);
            let mut covered = vec![false; slots];
            if !exfat && !path.is_empty() {
                for (k, (dots, want)) in [(&b".          "[..], dir.first), (&b"..         "[..], parent)].into_iter().enumerate() {
                    let e = &d.raw[k * 32..k * 32 + 32];
                    let got = (le16(e, 20) as u32) << 16 | le16(e, 26) as u32;
                    if &e[..11] != dots {
                        r.push(format!("La cartella {path}/ non ha le voci \".\" e \"..\"."), false);
                    } else if got != want {
                        r.push(format!("La cartella {path}/ punta alla madre sbagliata: verrà corretta."), true);
                        patches.push((d.off(k) + 20, ((want >> 16) as u16).to_le_bytes().to_vec()));
                        patches.push((d.off(k) + 26, (want as u16).to_le_bytes().to_vec()));
                    }
                }
            }
            let mut empty = BTreeSet::new();
            for e in self.entries(&d) {
                let (a, b) = (e.slot.0, e.slot.0 + e.slot.1);
                covered[a..b].fill(true);
                let name = format!("{path}/{}", e.name);
                if exfat && d.raw[a * 32..b * 32].chunks_exact(32).any(|x| x[0] == 0xE1) {
                    r.push(format!("{name} ha dati di un altro produttore."), false);
                    self.ro = Some(Why::UnknownFeature);
                }
                // Due nomi per la stessa cosa: uno spostamento interrotto.
                // (Un nome 8.3 non ASCII si legge con dei '_': non fa testo.)
                let oem = !exfat && e.slot.1 == 1 && !d.raw[a * 32..a * 32 + 11].is_ascii();
                let twice = if e.first == 0 {
                    e.size == 0 && !e.is_dir && !oem && !empty.insert(self.fold(&e.name))
                } else {
                    firsts.get(&e.first) == Some(&(e.size, e.is_dir))
                };
                if twice {
                    r.push(format!("{name} è un doppione rimasto da uno spostamento: si toglie il nome in più."), true);
                    erase(&mut patches, &d, exfat, a, b);
                    continue;
                }
                if e.first == 0 {
                    if e.size != 0 || e.is_dir {
                        r.push(format!("{name} non ha i suoi dati."), false);
                    }
                    continue;
                }
                firsts.insert(e.first, (e.size, e.is_dir));
                let Ok(chain) = self.chain(e.first, e.contiguous, e.size) else {
                    r.push(format!("La catena di {name} è rotta."), false);
                    continue;
                };
                let need = e.size.div_ceil(cl) as usize;
                let sized = exfat || !e.is_dir;
                if sized && (chain.len() < need || need == 0) {
                    r.push(format!("{name} è più lungo dei suoi cluster."), false);
                    continue;
                }
                let keep = if sized { need } else { chain.len() };
                if keep < chain.len() {
                    r.push(format!("{name} ha cluster oltre la fine: verranno liberati."), true);
                    self.set(chain[keep - 1], EOC);
                }
                if !take(&mut seen, &chain[..keep]) {
                    r.push(format!("{name} ha cluster in comune con un altro."), false);
                    continue;
                }
                for &c in &chain[..keep] {
                    if !self.used(c) {
                        r.push(format!("{name} usa cluster segnati liberi: verranno segnati occupati."), true);
                        self.mark(c, true);
                    }
                }
                if e.is_dir {
                    todo.push((e, if path.is_empty() { 0 } else { dir.first }, name));
                }
            }
            // Voci che non fanno parte di nulla di leggibile.
            for i in 0..used {
                let (t, attr) = (d.raw[i * 32], d.raw[i * 32 + 11]);
                if covered[i] {
                    continue;
                }
                let orphan = if exfat {
                    let known = matches!(t, 0x81..=0x83 | 0xA0);
                    if t & 0x80 != 0 && t & 0x40 == 0 && !known {
                        r.push(format!("In {path}/ c'è una voce rovinata o sconosciuta."), false);
                        self.ro = Some(Why::UnknownFeature);
                    }
                    t & 0xC0 == 0xC0
                } else {
                    t != 0xE5 && attr == 0x0F
                };
                if orphan {
                    r.push(format!("In {path}/ c'è un nome lasciato a metà: verrà tolto."), true);
                    erase(&mut patches, &d, exfat, i, i + 1);
                }
            }
        }

        if r.problems.iter().all(|p| p.fixable) {
            let lost: Vec<u32> = (2..end).filter(|&c| !seen[c as usize] && self.used(c) && self.value(c) != self.bad()).collect();
            if !lost.is_empty() {
                r.push(format!("{} cluster occupati da nessuno: verranno liberati.", lost.len()), true);
                for c in lost {
                    self.set(c, 0);
                    self.mark(c, false);
                }
            }
        }
        Ok((r, patches))
    }
}
