//! Controllo e riparazione. Si riparano solo cose derivate o certe: il registro da rigiocare, i
//! blocchi usati ma dati per liberi e i conteggi. Il resto si segnala e non si tocca.
use super::*;
use haiku_vol::Report;

/// Controlla senza scrivere.
pub fn check<D: Disk>(disk: &mut D) -> R<Report> {
    run(disk, false)
}

/// Controlla e applica le riparazioni segnate `fixable`.
pub fn repair<D: Disk>(disk: &mut D) -> R<Report> {
    run(disk, true)
}

fn run<D: Disk>(disk: &mut D, fix: bool) -> R<Report> {
    let mut rep = Report::default();
    let mut e = Ext::load(Ref(disk))?;
    let partial = e.incompat & !I_KNOWN != 0 || e.rocompat & !(RO_KNOWN | RO_ORPHANS) != 0;
    match e.replay() {
        Ok(Some(seq)) => {
            rep.push("Registro non chiuso: verrà rigiocato.", !partial);
            if fix && !partial {
                e.checkpoint(seq)?;
                e.reload()?;
            }
        }
        Ok(None) => {}
        Err(_) => {
            rep.push("Registro illeggibile: controllare con e2fsck.", false);
            return Ok(rep);
        }
    }
    if partial {
        rep.push("Funzioni non gestite: controllo non possibile.", false);
        return Ok(rep);
    }
    // In prova (`check`) ciò che viene dal registro resta in memoria e si controlla quello.
    if e.analyze(&mut rep, false).is_err() {
        rep.push("Struttura danneggiata: controllare con e2fsck.", false);
    } else if fix && !rep.ok() && rep.problems.iter().all(|p| p.fixable) {
        e.analyze(&mut Report::default(), true)?;
        if e.ro.is_none() {
            e.commit()?;
        } else {
            for (&n, b) in &e.dirty {
                e.disk.write(n * e.bs, b)?;
            }
            e.disk.flush()?;
        }
    }
    Ok(rep)
}

impl<D: Disk> Ext<D> {
    /// Ripercorre tutti gli inode in uso e confronta con bitmap, riferimenti e conteggi.
    fn analyze(&mut self, rep: &mut Report, fix: bool) -> R<()> {
        let sb = self.sb()?;
        if le16(&sb, 58) != 1 || le32(&sb, 232) != 0 || self.rocompat & RO_ORPHANS != 0 {
            rep.push("Volume segnato con errori o file orfani: controllare con e2fsck.", false);
        }
        self.meta = self.system_ranges()?;
        let mut used = vec![0u8; (self.blocks as usize).div_ceil(8)];
        for &(a, b) in &self.meta {
            (a..b).for_each(|x| set_bit(&mut used, x, true));
        }
        let total = self.groups * self.ipg;
        let mut refs = vec![0u32; total as usize + 1];
        let mut links: Vec<(u32, u16, bool)> = Vec::new();
        let mut live = vec![0u8; (total as usize).div_ceil(8)];
        let mut dirs = vec![0u64; self.groups as usize];
        let mut free_inodes = vec![0u64; self.groups as usize];
        let mut xattr: Vec<u64> = Vec::new();
        let orphan_file = if self.compat & 0x1000 != 0 { le32(&sb, 0x280) } else { 0 };
        for g in 0..self.groups {
            let d = self.desc(g)?;
            free_inodes[g as usize] = self.ipg;
            if le16(&d, 18) as u64 & INODE_UNINIT != 0 {
                continue;
            }
            let bm = self.inode_bitmap(&d)?;
            for i in (0..self.ipg).filter(|&i| bit(&bm, i)) {
                let ino = (g * self.ipg + i + 1) as u32;
                free_inodes[g as usize] -= 1;
                set_bit(&mut live, ino as u64 - 1, true);
                let v = self.inode(ino)?;
                let kind = Self::kind(&v);
                dirs[g as usize] += (kind == DIR) as u64;
                if ino == ROOT || ino >= le32(&sb, 84) && ino != orphan_file {
                    links.push((ino, le16(&v, 26), kind == DIR));
                }
                // 7 (descrittori riservati) e 8 (registro) sono già tra i metadati.
                if ino == 8 {
                    continue;
                }
                let acl = wide(&v, 104, 118, 4);
                if acl != 0 && acl < self.blocks && !xattr.contains(&acl) {
                    xattr.push(acl);
                    set_bit(&mut used, acl, true);
                }
                if self.has_map(&v) || ino == 7 {
                    let (runs, tree) = self.map(ino, &v)?;
                    let all = runs.iter().flat_map(|r| r.p..r.p + r.len).chain(tree);
                    for b in all {
                        if bit(&used, b) && ino != 7 {
                            rep.push(alloc::format!("Blocco {b} usato due volte (inode {ino})."), false);
                        }
                        set_bit(&mut used, b, true);
                    }
                }
                if kind == DIR {
                    for n in self.dir_blocks(ino)? {
                        let b = self.block(n)?;
                        // Con l'indice, radice e nodi hanno un altro checksum.
                        let index = le32(&v, 32) & F_INDEX != 0 && (le16(&b, 4) == 12 && le16(&b, 16) as usize == b.len() - 12 || le16(&b, 4) as usize == b.len());
                        if !index && !self.dir_sum_ok(ino, &b)? {
                            rep.push(alloc::format!("Checksum di cartella errato (inode {ino})."), false);
                        }
                        for (_, _, to, _) in Self::dirents(&b)? {
                            if to as u64 > total {
                                return Err(Error::Corrupt);
                            }
                            refs[to as usize] += 1;
                        }
                    }
                }
            }
        }
        for (ino, n, dir) in links {
            let have = refs[ino as usize];
            if have != n as u32 && !(dir && n == 1) || have == 0 {
                rep.push(alloc::format!("Inode {ino}: {n} riferimenti segnati, {have} trovati."), false);
            }
        }
        if (1..=total).any(|i| refs[i as usize] > 0 && !bit(&live, i - 1)) {
            rep.push("Una voce di cartella punta a un inode libero.", false);
        }
        let (mut sum_blocks, mut sum_inodes) = (0, 0);
        for g in 0..self.groups {
            let mut d = self.desc(g)?;
            let mut bm = self.block_bitmap(g, &d)?;
            let gs = self.first + g * self.bpg;
            let nb = self.bpg.min(self.blocks - gs);
            let mut free = 0;
            let mut missing = 0;
            for i in 0..nb {
                if bit(&used, gs + i) && !bit(&bm, i) {
                    missing += 1;
                    set_bit(&mut bm, i, true);
                }
                free += !bit(&bm, i) as u64;
            }
            if missing > 0 {
                rep.push(alloc::format!("Gruppo {g}: {missing} blocchi usati ma segnati liberi."), true);
            }
            let fi = free_inodes[g as usize];
            sum_blocks += free;
            sum_inodes += fi;
            let wrong = wide(&d, 12, 44, 2) != free + missing;
            let counts = wide(&d, 14, 46, 2) != fi || wide(&d, 16, 48, 2) != dirs[g as usize];
            if wrong || counts {
                rep.push(alloc::format!("Gruppo {g}: conteggi errati."), true);
            }
            if fix && (missing > 0 || wrong || counts) {
                set_wide(&mut d, 14, 46, 2, fi);
                set_wide(&mut d, 16, 48, 2, dirs[g as usize]);
                set_wide(&mut d, 12, 44, 2, free);
                if missing > 0 {
                    if self.csum() {
                        let c = crc32c(self.seed, &bm[..self.bpg as usize / 8]);
                        set_wide(&mut d, 24, 56, 2, c as u64);
                    }
                    let flags = le16(&d, 18) & !(BLOCK_UNINIT as u16);
                    put16(&mut d, 18, flags);
                    self.set(wide(&d, 0, 32, 4), bm);
                }
                self.put_desc(g, d)?;
            }
        }
        // I totali del superblocco sono indicativi (Linux li aggiorna di rado): si correggono
        // solo insieme al resto.
        if fix {
            let mut sb = self.sb()?;
            self.set_sb_free(&mut sb, sum_blocks);
            put32(&mut sb, 16, sum_inodes as u32);
            self.put_sb(sb)?;
        }
        Ok(())
    }
}
