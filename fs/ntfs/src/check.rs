//! Controllo (non scrive mai) e riparazione di ciò che lascia una scrittura interrotta.

use crate::write::{file_name, resident, set_attrs};
use crate::*;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use haiku_vol::Report;

/// Il disco preso in prestito.
pub(crate) struct Borrow<'a>(pub &'a mut dyn Disk);

impl Disk for Borrow<'_> {
    fn len(&self) -> u64 {
        self.0.len()
    }
    fn read(&mut self, off: u64, buf: &mut [u8]) -> Res<()> {
        self.0.read(off, buf)
    }
    fn write(&mut self, off: u64, data: &[u8]) -> Res<()> {
        self.0.write(off, data)
    }
    fn flush(&mut self) -> Res<()> {
        self.0.flush()
    }
}

#[derive(Default)]
struct Scan {
    rep: Report,
    /// Voci da togliere: (cartella, riferimento, nome).
    entries: Vec<(u64, u64, Vec<u16>)>,
    scrap: Vec<u64>,
    lost: Vec<u64>,
    links: Vec<(u64, u16)>,
    map: Vec<(u64, bool)>,
    mft: Vec<(u64, bool)>,
}

struct File {
    seq: u16,
    links: u16,
    dir: bool,
    attrs: Vec<Vec<u8>>,
}

fn names(f: &File) -> impl Iterator<Item = &[u8]> {
    f.attrs.iter().filter(|a| ty(a) == NAME).map(|a| value(a))
}

const SEGNO: &str = "Volume segnato da controllare: se il nostro controllo è pulito si toglie il segno, e Windows non rifarà il suo";

impl<D: Disk> Ntfs<D> {
    fn scan(&mut self) -> Res<Scan> {
        let mut s = Scan::default();
        let why = self.why()?;
        if matches!(why, Some(Why::Hibernated | Why::UnknownFeature)) || !self.log_clean()? {
            s.rep.push(
                "Windows non è stato spento del tutto, o il volume è di una versione sconosciuta: aprilo da Windows",
                false,
            );
            return Ok(s);
        }
        if why == Some(Why::Dirty) {
            s.rep.push(SEGNO, true);
        }
        let mut boot = [0u8; 512];
        let mut copy = [0u8; 512];
        self.disk.read(0, &mut boot)?;
        self.disk.read(self.sectors * 512, &mut copy)?;
        if boot != copy {
            s.rep.push("Copia del settore di avvio diversa", false);
        }
        if !self.mirror_ok()? {
            s.rep.push("Copia dei primi record ($MFTMirr) diversa: si ricopia", true);
        }

        if self.redo.is_some() {
            s.rep.push("Una scrittura si è fermata a metà di un record: si completa", true);
        }

        // Record in uso.
        let bits = self.load(0, BITMAP, "")?;
        let marked = |n: u64| bits.get(n as usize / 8).is_some_and(|b| b >> (n % 8) & 1 != 0);
        let mut files = BTreeMap::new();
        for n in 0..self.records {
            let mut r = self.raw(n)?;
            let ok = &r[..4] == b"FILE" && unprotect(&mut r);
            let used = ok && g16(&r, 22) & 1 != 0;
            // Un record preso ma mai scritto (senza «FILE») è solo spazio perso.
            if !ok && marked(n) && &r[..4] == b"FILE" {
                s.rep.push(format!("Record {n} illeggibile"), false);
                continue;
            }
            if n >= FIRST_USER && marked(n) != used {
                s.mft.push((n, used));
            }
            if used && g64(&r, 32) == 0 {
                match self.file(n) {
                    Ok(at) => {
                        let f = File { seq: g16(&r, 16), links: g16(&r, 18), dir: g16(&r, 22) & 2 != 0, attrs: at };
                        files.insert(n, f);
                    }
                    Err(_) => s.rep.push(format!("Record {n}: attributi illeggibili"), false),
                }
            }
        }

        // Cartelle: ogni voce deve corrispondere a un nome del suo file.
        let mut seen: BTreeMap<u64, u16> = BTreeMap::new();
        let dirs: Vec<u64> = files.iter().filter(|(_, f)| f.dir).map(|(&n, _)| n).collect();
        for d in dirs {
            let Ok(ents) = self.index(d) else {
                s.rep.push(format!("Indice della cartella {d} rovinato"), false);
                continue;
            };
            let order: Vec<_> = ents.iter().map(|e| (self.upper(&e.name()), e.name())).collect();
            if !order.windows(2).all(|w| w[0] < w[1]) {
                s.rep.push(format!("Indice della cartella {d} fuori ordine"), false);
            }
            let dref = d | (files[&d].seq as u64) << 48;
            for e in ents {
                let n = e.r & NUM;
                let good = files.get(&n).is_some_and(|f| {
                    f.seq == (e.r >> 48) as u16
                        && names(f).any(|v| {
                            g64(v, 0) == dref && v.get(64..).is_some_and(|x| x[0] == e.key[64] && x[2..] == e.key[66..])
                        })
                });
                if good {
                    *seen.entry(n).or_default() += 1;
                } else {
                    s.rep.push(
                        format!(
                            "Voce «{}» che non corrisponde a un file: si toglie",
                            String::from_utf16_lossy(&e.name())
                        ),
                        true,
                    );
                    s.entries.push((d, e.r, e.name()));
                }
            }
        }

        // Collegamenti e file senza voce.
        for (&n, f) in files.iter().filter(|(&n, _)| n >= FIRST_USER) {
            let count = names(f).count() as u16;
            match seen.get(&n) {
                None if f.links == 0 => {
                    s.rep.push(format!("Avanzo di una scrittura interrotta (record {n}): si libera"), true);
                    s.scrap.push(n);
                }
                None => {
                    s.rep.push(format!("File senza cartella (record {n}): si ricollega"), true);
                    s.lost.push(n);
                }
                Some(&k) if k != count => s.rep.push(format!("Record {n}: nomi nelle cartelle mancanti"), false),
                Some(_) if f.links != count => {
                    s.rep.push(format!("Record {n}: conteggio dei collegamenti errato"), true);
                    s.links.push((n, count));
                }
                Some(_) => {}
            }
        }

        // Cluster usati davvero.
        let mut real = vec![0u8; self.map.len()];
        let scrap: BTreeSet<u64> = s.scrap.iter().copied().collect();
        for (_, f) in files.iter().filter(|(n, _)| !scrap.contains(n)) {
            for a in f.attrs.iter().filter(|a| a[8] != 0) {
                for (lcn, len) in runs(a)? {
                    if lcn == SPARSE {
                        continue;
                    }
                    if lcn.checked_add(len).is_none_or(|e| e > self.clusters) {
                        s.rep.push("Un file punta oltre il volume", false);
                        continue;
                    }
                    for c in lcn..lcn + len {
                        if real[c as usize / 8] >> (c % 8) & 1 != 0 {
                            s.rep.push(format!("Cluster {c} usato due volte"), false);
                            return Ok(s);
                        }
                        real[c as usize / 8] |= 1 << (c % 8);
                    }
                }
            }
        }
        let (mut lost, mut missing) = (0, 0);
        for c in 0..self.clusters {
            let want = real[c as usize / 8] >> (c % 8) & 1 != 0;
            if want != self.used(c) {
                s.map.push((c, want));
                if want {
                    missing += 1
                } else {
                    lost += 1
                }
            }
        }
        if missing > 0 {
            s.rep.push(format!("{missing} cluster in uso segnati liberi: si segnano"), true);
        }
        if lost > 0 {
            s.rep.push(format!("{lost} cluster occupati da nessuno: si liberano"), true);
        }
        if !s.mft.is_empty() {
            s.rep.push("Elenco dei record liberi non aggiornato: si riscrive", true);
        }
        Ok(s)
    }

    fn apply(&mut self, s: Scan) -> Res<()> {
        self.begin()?;
        self.finish_redo()?;
        // Prima si segna ciò che è in uso, per ultimo si libera.
        for &(c, on) in s.map.iter().filter(|x| x.1) {
            self.mark(&vec![(c, 1)], on)?;
        }
        for &(n, on) in &s.mft {
            self.mft_bit(n, on)?;
        }
        for (d, r, name) in &s.entries {
            self.dir_update(*d, &|e| e.r == *r && e.name() == *name, Vec::new())?;
        }
        for &(n, c) in &s.links {
            self.set_links(n, c)?;
        }
        for &n in &s.lost {
            self.relink(n)?;
        }
        for &n in &s.scrap {
            self.drop_record(n)?;
        }
        for &(c, on) in s.map.iter().filter(|x| !x.1) {
            self.mark(&vec![(c, 1)], on)?;
        }
        // $MFTMirr uguale a $MFT.
        let mut copy = vec![0; self.mirrored as usize * self.rs];
        let m = self.mft.clone();
        self.read_runs(&m, 0, &mut copy)?;
        self.disk.write(self.mirror * self.cs, &copy)?;
        self.sync()
    }

    /// Dopo una modifica rifiutata a metà: via gli avanzi, come fa `repair`.
    pub(crate) fn undo(&mut self) -> Res<()> {
        // La bitmap in memoria resta quella vera: è la stessa appena scritta.
        let s = self.scan()?;
        if s.rep.problems.iter().any(|p| !p.fixable) {
            return Err(Error::Corrupt);
        }
        self.apply(s)?;
        self.set_dirty(false)
    }

    /// Rimette in una cartella un file che nessuna elenca (nella radice se la sua non c'è più).
    fn relink(&mut self, n: u64) -> Res<()> {
        let mut r = self.rec(n)?;
        let mut at: Vec<Vec<u8>> = attrs(&r)?.iter().map(|a| a.to_vec()).collect();
        let key = stream(&at, NAME, "")?.and_then(|x| x.res).ok_or(Error::Unsupported("file senza nome"))?;
        let k = Ent { r: n | (g16(&r, 16) as u64) << 48, key };
        let old = g64(&k.key, 0) & NUM;
        let home = self.rec(old).is_ok_and(|p| g16(&p, 22) & 3 == 3 && g16(&p, 16) == (g64(&k.key, 0) >> 48) as u16);
        let d = if home { old } else { ROOT };
        let mut name = k.name();
        if d != old || self.lookup(d, &name)?.is_some() {
            name.truncate(230);
            name.extend(utf16(&format!("~recuperato{n}")));
        }
        let dref = d | (g16(&self.rec(d)?, 16) as u64) << 48;
        let mut key = file_name(dref, self.now, g64(&k.key, 40), g64(&k.key, 48), g32(&k.key, 56), &name);
        key[8..40].copy_from_slice(&k.key[8..40]);
        at.retain(|a| ty(a) != NAME);
        at.push(resident(NAME, "", &key));
        set_attrs(&mut r, at)?;
        put(&mut r, 18, &1u16.to_le_bytes());
        self.commit(n, &r)?;
        self.dir_update(d, &|_| false, vec![Ent { r: k.r, key }])
    }
}

/// Controlla il volume senza scrivere.
pub fn check(disk: &mut dyn Disk) -> Result<Report, Error> {
    Ok(Ntfs::mount(Borrow(disk))?.scan()?.rep)
}

/// Ripara e torna ciò che ha trovato. Se c'è qualcosa che non sa sistemare non tocca niente.
pub fn repair(disk: &mut dyn Disk) -> Result<Report, Error> {
    let mut v = Ntfs::mount(Borrow(disk))?;
    let s = v.scan()?;
    let rep = s.rep.clone();
    if rep.ok() || rep.problems.iter().any(|p| !p.fixable) {
        return Ok(rep);
    }
    v.apply(s)?;
    // Il segno «sporco» va via solo se il secondo controllo non trova altro.
    let mut v = Ntfs::mount(v.disk)?;
    if v.scan()?.rep.problems.iter().all(|p| p.what == SEGNO) {
        v.set_dirty(false)?;
    }
    Ok(rep)
}
