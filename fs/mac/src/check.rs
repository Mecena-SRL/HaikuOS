//! Controllo e riparazione. La riparazione riscrive alberi, mappa e conteggi con lo stesso
//! passaggio unico della scrittura; se resta qualcosa di irreparabile non scrive nulla.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::vec;
use alloc::vec::Vec;
use core::cmp::Ordering;

use haiku_vol::{Disk, Error, Report, Why};

use crate::btree::{records, Rec, Runs, Tree, INDEX, LEAF};
use crate::hfs::{fork, units, Hfs, ALLOC, ATTRS, CATALOG, EXTENTS, INCONSISTENT, LOCKED, ROOT, STARTUP, UNMOUNTED};
use crate::write::{bit, key, mark};
use crate::{be16, be32, name, put32};

const COPY: &str = "La copia dell'intestazione è rovinata o vecchia: verrà rifatta.";

/// Controlla un volume HFS+. Non scrive.
pub fn check<D: Disk + ?Sized>(disk: &mut D) -> Result<Report, Error> {
    Ok(Hfs::load(Ref(disk))?.scan()?.0)
}

/// Ripara ciò che si può senza perdere dati. Torna ciò che ha trovato.
pub fn repair<D: Disk + ?Sized>(disk: &mut D) -> Result<Report, Error> {
    let mut s = Hfs::load(Ref(disk))?;
    if be32(&s.h, 4) & LOCKED != 0 {
        return Err(Error::ReadOnly(Why::UnknownFeature));
    }
    let (report, fix) = s.scan()?;
    if let (Some(f), false) = (fix, report.ok()) {
        if report.problems.iter().all(|p| p.fixable) {
            s.bitmap = f.map;
            let [e, c, a] = f.trees;
            s.commit(f.header, [(EXTENTS, 3, e), (CATALOG, 4, c), (ATTRS, 8, a)], &[], &[])?;
        }
    }
    Ok(report)
}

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

struct Fix {
    header: [u8; 512],
    /// La mappa giusta dei blocchi in uso oggi.
    map: Vec<u8>,
    /// Estensioni, catalogo, attributi: da riscrivere se `Some`.
    trees: [Option<Vec<Rec>>; 3],
}

/// Segna i blocchi di un file; falso se sono fuori dal volume o già di un altro.
fn claim(map: &mut [u8], total: u32, runs: &Runs) -> bool {
    for &(s, n) in runs {
        if s as u64 + n as u64 > total as u64 || (s..s + n).any(|b| bit(map, b)) {
            return false;
        }
        mark(map, &[(s, n)], true);
    }
    true
}

impl<D: Disk> Hfs<D> {
    /// Niente di guasto, a parte la copia dell'intestazione.
    pub(crate) fn sound(&mut self) -> Result<bool, Error> {
        Ok(self.scan()?.0.problems.iter().all(|p| p.what == COPY))
    }

    /// Percorre un albero: voci delle foglie, e se indice, mappa e conteggi dei nodi sono giusti.
    fn walk(&mut self, t: &Tree) -> Result<(Vec<Rec>, bool), Error> {
        let bs = self.bs;
        let mut good = true;
        let mut seen = BTreeSet::from([0u32]);
        let (mut recs, mut leaves) = (Vec::new(), Vec::new());
        if t.root != 0 {
            // (nodo, altezza attesa, chiave nell'indice sopra)
            let mut todo = vec![(t.root, t.depth, None::<Vec<u8>>)];
            while let Some((n, h, up)) = todo.pop() {
                if !seen.insert(n) || h == 0 || seen.len() > t.total as usize {
                    return Err(Error::Corrupt);
                }
                let b = t.node(&mut self.d, bs, n)?;
                if b[8] != if h == 1 { LEAF } else { INDEX } || b[9] as u16 != h {
                    return Err(Error::Corrupt);
                }
                let r = records(&b)?;
                let first = r.first().ok_or(Error::Corrupt)?.0;
                if up.is_some_and(|k| k.get(2..first.len()) != first.get(2..)) {
                    good = false;
                }
                if h == 1 {
                    leaves.push((n, be32(&b, 0), be32(&b, 4)));
                    recs.extend(r.iter().map(|(k, v)| (k.to_vec(), v.to_vec())));
                } else {
                    for (k, v) in r.into_iter().rev() {
                        todo.push((be32(v.get(..4).ok_or(Error::Corrupt)?, 0), h - 1, Some(k.to_vec())));
                    }
                }
            }
        }
        for (i, &(_, next, prev)) in leaves.iter().enumerate() {
            good &= next == leaves.get(i + 1).map_or(0, |l| l.0) && prev == if i == 0 { 0 } else { leaves[i - 1].0 };
        }
        good &= t.first == leaves.first().map_or(0, |l| l.0) && t.leaves as usize == recs.len();
        // Mappa dei nodi: quella in testa; gli alberi con mappe in più non si giudicano.
        if t.total as usize <= (t.node - 256) * 8 {
            let h = t.node(&mut self.d, bs, 0)?;
            good &= (0..t.total).all(|n| bit(&h[248..], n) == seen.contains(&n)) && t.free == t.total - seen.len() as u32;
        }
        Ok((recs, good))
    }

    fn scan(&mut self) -> Result<(Report, Option<Fix>), Error> {
        let mut r = Report::default();
        if self.from_copy {
            r.push("L'intestazione principale è rovinata: verrà rifatta dalla copia.", true);
        } else {
            let mut c = [0; 512];
            let at = self.copy_at();
            self.d.read(at, &mut c)?;
            if be16(&c, 0) != be16(&self.h, 0) || c[40..48] != self.h[40..48] || c[112..432] != self.h[112..432] {
                r.push(COPY, true);
            }
        }
        if self.journal_pending()? {
            r.push("Il registro ha modifiche non ancora applicate: va collegato a un Mac.", false);
            return Ok((r, None));
        }
        let attrs = be32(&self.h, 4);
        if attrs & UNMOUNTED == 0 || attrs & INCONSISTENT != 0 {
            r.push("Il volume non è stato smontato bene: verrà segnato pulito.", true);
        }
        match self.walk_all(&mut r) {
            Ok(f) => Ok((r, Some(f))),
            Err(Error::Corrupt) => {
                r.push("Il catalogo o i suoi indici sono illeggibili.", false);
                Ok((r, None))
            }
            Err(e) => Err(e),
        }
    }

    fn walk_all(&mut self, r: &mut Report) -> Result<Fix, Error> {
        let mut header = self.h;
        let total = self.total;
        let mut map = vec![0; fork(&self.h, ALLOC).size.min(1 << 30) as usize];
        if map.len() < (total as usize).div_ceil(8) {
            return Err(Error::Corrupt);
        }
        // Riservati: i primi 1536 byte e gli ultimi 1024.
        let bs = self.bs as u64;
        let head = 1536u64.div_ceil(bs) as u32;
        let tail = ((total as u64 * bs - 1024) / bs) as u32;
        mark(&mut map, &[(0, head.min(total))], true);
        mark(&mut map, &[(tail, total - tail)], true);

        let mut trees: [Option<Vec<Rec>>; 3] = [None, None, None];
        let mut all: [Vec<Rec>; 3] = Default::default();
        for (i, at) in [EXTENTS, CATALOG, ATTRS].into_iter().enumerate() {
            if at == ATTRS && fork(&self.h, at).size == 0 {
                continue;
            }
            let t = self.tree(at)?;
            let (recs, good) = self.walk(&t)?;
            if !good {
                r.push("Un indice del volume ha errori: verrà ricostruito.", true);
                trees[i] = Some(recs.clone());
            }
            all[i] = recs;
        }
        let [extents, catalog, attributes] = all;
        let mut crossed = false;
        for (id, at) in [(6, ALLOC), (3, EXTENTS), (4, CATALOG), (8, ATTRS), (7, STARTUP)] {
            let f = fork(&self.h, at);
            let runs = self.runs(id, 0, &f)?;
            crossed |= !claim(&mut map, total, &runs);
        }

        // Catalogo: ordine, voci e fili che si corrispondono, conteggi.
        for w in catalog.windows(2) {
            let (a, b) = (&w[0].0, &w[1].0);
            let o = be32(a, 2).cmp(&be32(b, 2)).then(name::cmp(&units(a, 6)?, &units(b, 6)?, self.sensitive).unwrap_or(Ordering::Less));
            if o != Ordering::Less {
                return Err(Error::Corrupt);
            }
        }
        let mut threads: BTreeMap<u32, &[u8]> = BTreeMap::new();
        for (k, v) in &catalog {
            if v.len() >= 10 && matches!(be16(v, 0), 3 | 4) {
                threads.insert(be32(k, 2), v);
            }
        }
        let mut ids = BTreeSet::new();
        let mut inside: BTreeMap<u32, (u32, u32)> = BTreeMap::new();
        let (mut files, mut dirs, mut top) = (0u32, 0u32, 15);
        let mut folders = Vec::new();
        for (i, (k, v)) in catalog.iter().enumerate() {
            let kind = v.get(..2).map_or(0, |x| be16(x, 0));
            if matches!(kind, 3 | 4) {
                continue;
            }
            if !matches!((kind, v.len()), (1, 88..) | (2, 248..)) {
                return Err(Error::Corrupt);
            }
            let (id, parent) = (be32(v, 8), be32(k, 2));
            top = top.max(id);
            if !ids.insert(id) {
                r.push(format!("Due voci hanno lo stesso identificativo {id}."), false);
            }
            let linked = threads.get(&id).is_some_and(|t| Ok(key(be32(t, 4), &units(t, 8).unwrap_or_default())) == Ok::<_, ()>(k.clone()) && be16(t, 0) == kind + 2);
            if !linked && (kind == 1 || be16(v, 2) & 2 != 0 || threads.contains_key(&id)) {
                r.push(format!("La voce {id} ha il riferimento interno sbagliato."), false);
            }
            if parent != 1 {
                let e = inside.entry(parent).or_default();
                e.0 += 1;
                e.1 += (kind == 1) as u32;
            }
            if kind == 1 {
                dirs += (id != ROOT) as u32;
                folders.push(i);
            } else {
                files += 1;
                for (at, fk) in [(88, 0u8), (168, 0xFF)] {
                    let f = fork(v, at);
                    match self.runs(id, fk, &f) {
                        Ok(runs) => crossed |= !claim(&mut map, total, &runs),
                        Err(Error::Corrupt) => r.push(format!("Il file {id} ha blocchi mancanti o fuori dal volume."), false),
                        Err(e) => return Err(e),
                    }
                }
            }
        }
        if threads.keys().any(|id| !ids.contains(id)) || inside.keys().any(|p| !folders.iter().any(|&i| be32(&catalog[i].1, 8) == *p)) {
            r.push("Ci sono voci senza il loro file o la loro cartella.", false);
        }
        // Blocchi di ciò che non sta nel catalogo: settori guasti e attributi grandi.
        for (k, v) in &extents {
            if k.len() >= 12 && be32(k, 4) == 5 && v.len() >= 64 {
                let runs = (0..8).map(|i| (be32(v, 8 * i), be32(v, 8 * i + 4))).filter(|x| x.1 != 0).collect();
                crossed |= !claim(&mut map, total, &runs);
            }
        }
        for (_, v) in &attributes {
            let at = match v.get(..4).map(|x| be32(x, 0)) {
                Some(0x20) if v.len() >= 88 => 24,
                Some(0x30) if v.len() >= 72 => 8,
                _ => continue,
            };
            let runs = (0..8).map(|i| (be32(v, at + 8 * i), be32(v, at + 8 * i + 4))).filter(|x| x.1 != 0).collect();
            crossed |= !claim(&mut map, total, &runs);
        }
        if crossed {
            r.push("Due file occupano gli stessi blocchi.", false);
        }

        let mut fixed = None::<Vec<Rec>>;
        let mut wrong = 0;
        for &i in &folders {
            let v = &catalog[i].1;
            let (items, subs) = inside.get(&be32(v, 8)).copied().unwrap_or_default();
            let counted = be16(v, 2) & 0x10 != 0;
            if be32(v, 4) != items || counted && be32(v, 84) != subs {
                wrong += 1;
                let f = fixed.get_or_insert_with(|| catalog.clone());
                put32(&mut f[i].1, 4, items);
                if counted {
                    put32(&mut f[i].1, 84, subs);
                }
            }
        }
        if wrong > 0 {
            r.push(format!("{wrong} cartelle contano male il loro contenuto."), true);
            trees[1] = fixed;
        }
        if be32(&header, 32) != files || be32(&header, 36) != dirs {
            r.push("Il conteggio di file e cartelle è sbagliato.", true);
            put32(&mut header, 32, files);
            put32(&mut header, 36, dirs);
        }
        // Con gli identificativi riusati (bit 12) il prossimo può stare sotto.
        if be32(&header, 4) & 1 << 12 == 0 && be32(&header, 64) <= top {
            r.push("Il prossimo identificativo è già usato.", true);
            put32(&mut header, 64, top.saturating_add(1));
        }

        self.load_bitmap()?;
        let (mut lost, mut unmarked) = (0u32, 0u32);
        for b in 0..total {
            match (bit(&self.bitmap, b), bit(&map, b)) {
                (true, false) => lost += 1,
                (false, true) => unmarked += 1,
                _ => {}
            }
        }
        if unmarked > 0 {
            r.push(format!("{unmarked} blocchi in uso risultano liberi."), true);
        }
        if lost > 0 {
            r.push(format!("{lost} blocchi sono occupati da niente."), true);
        }
        let free = (0..total).filter(|&b| !bit(&map, b)).count() as u32;
        if be32(&header, 48) != free && lost + unmarked == 0 {
            r.push("Lo spazio libero è contato male.", true);
        }
        Ok(Fix { header, map, trees })
    }
}
