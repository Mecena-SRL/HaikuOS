//! APFS: il contenitore intero in memoria, controllando ogni cosa che si legge. Serve a
//! [`crate::check_apfs`] e, se non manca niente, alla scrittura. Non scrive mai.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec;
use alloc::vec::Vec;

use haiku_vol::{Disk, Error, Report};

use crate::apfs::{le16, le32, le64, sealed};
use crate::name;

pub const BS: u64 = 4096;
pub const B: usize = 4096;
/// Bit di un pezzo (chunk) dello spazio.
pub const PER_CHUNK: u64 = B as u64 * 8;
/// Fin qui si scrive e si controlla: 1 TiB.
pub const MAX_BLOCKS: u64 = 1 << 28;

/// Si scrive solo dove è provato: volumi fatti da noi o da `mkapfs` che nessun altro (macOS)
/// ha mai modificato. Delle immagini di macOS non ne abbiamo: restano in sola lettura.
pub fn proven(vsb: &[u8]) -> bool {
    matches!(vsb.get(272..279), Some(b"HaikuOS" | b"mkapfs ")) && vsb.get(320..704).is_some_and(|m| m.iter().all(|&c| c == 0))
}

/// Chiave dell'albero dei file, già nell'ordine del disco: oggetto, tipo, numero, nome.
pub type Key = (u64, u8, u64, Vec<u8>);
/// (chiave grezza, dato)
pub type Recs = BTreeMap<Key, (Vec<u8>, Vec<u8>)>;

pub fn key(raw: &[u8], hashed: bool) -> Result<Key, Error> {
    let x = le64(raw, 0)?;
    let (id, kind) = (x & ((1 << 60) - 1), (x >> 60) as u8);
    let tail = |at: usize| raw.get(at..).map(<[u8]>::to_vec).ok_or(Error::Corrupt);
    let (sub, rest) = match kind {
        9 if hashed => (le32(raw, 8)? as u64, tail(12)?),
        9 => (0, tail(10)?),
        4 => (0, tail(10)?),
        5 | 8 => (le64(raw, 8)?, Vec::new()),
        _ => (0, Vec::new()),
    };
    Ok((id, kind, sub, rest))
}

pub fn bit(m: &[u8], i: u64) -> bool {
    m[(i / 8) as usize] >> (i % 8) & 1 != 0
}
pub fn set(m: &mut [u8], i: u64, on: bool) {
    let b = &mut m[(i / 8) as usize];
    *b = *b & !(1 << (i % 8)) | (on as u8) << (i % 8);
}

/// Oggetto effimero del salvataggio: si ricopia tale e quale in quello nuovo.
pub struct Eph {
    pub kind: u32,
    pub sub: u32,
    pub fs: u64,
    pub oid: u64,
    pub data: Vec<u8>,
}

pub struct Vol {
    pub nx: Vec<u8>,
    pub xid: u64,
    pub blocks: u64,
    pub eph: Vec<Eph>,
    pub vsb: Vec<u8>,
    pub recs: Recs,
    /// Estensioni fisiche: blocco → (lunghezza e genere, padrone, riferimenti).
    pub ext: BTreeMap<u64, (u64, u64, u32)>,
    pub vomap_flags: u32,
    /// Blocchi delle strutture che il prossimo salvataggio rifà.
    pub meta: Vec<u64>,
    /// Spazio: un bit per blocco del dispositivo.
    pub map: Vec<u8>,
    /// Per ogni pezzo: (xid, blocco della mappa; 0 = tutto libero).
    pub chunks: Vec<(u64, u64)>,
    pub cibs: Vec<u64>,
    pub ip_map: Vec<u8>,
    /// Perché non si può scrivere (vuoto = si può).
    pub limits: Option<&'static str>,
}

struct Load<'a, D: Disk> {
    d: &'a mut D,
    blocks: u64,
    seen: Vec<u8>,
    r: &'a mut Report,
}

impl<D: Disk> Load<'_, D> {
    fn say(&mut self, what: &str) {
        if self.r.problems.len() < 32 && !self.r.problems.iter().any(|p| p.what == what) {
            self.r.push(what, false);
        }
    }
    fn block(&mut self, at: u64) -> Result<Vec<u8>, Error> {
        if at >= self.blocks {
            return Err(Error::Corrupt);
        }
        let mut b = vec![0; B];
        self.d.read(at * BS, &mut b)?;
        Ok(b)
    }
    fn object(&mut self, at: u64) -> Result<Vec<u8>, Error> {
        let b = self.block(at)?;
        if !sealed(&b) {
            return Err(Error::Corrupt);
        }
        Ok(b)
    }
    /// Segna `n` blocchi usati da `at`.
    fn mark(&mut self, at: u64, n: u64) -> Result<(), Error> {
        if at.checked_add(n).is_none_or(|e| e > self.blocks) {
            return Err(Error::Corrupt);
        }
        for i in at..at + n {
            if bit(&self.seen, i) {
                self.say("Un blocco è usato due volte");
            }
            set(&mut self.seen, i, true);
        }
        Ok(())
    }
}

pub type Pairs = Vec<(Vec<u8>, Vec<u8>)>;

/// Tutte le voci di un albero. `get(None)` dà la cima, `get(Some(id))` un figlio.
/// Controlla livelli, chiavi d'indice e i conti scritti in cima.
pub fn walk(get: &mut dyn FnMut(Option<u64>) -> Result<Vec<u8>, Error>, order: &dyn Fn(&[u8], &[u8]) -> Result<bool, Error>) -> Result<Pairs, Error> {
    let root = get(None)?;
    let (mut out, mut nodes) = (Vec::new(), 0u64);
    node(&root, le16(&root, 34)?, get, order, &mut out, &mut nodes)?;
    let info = root.len() - 40;
    if le16(&root, 32)? & 1 == 0 || le64(&root, info + 24)? != out.len() as u64 || le64(&root, info + 32)? != nodes {
        return Err(Error::Corrupt);
    }
    Ok(out)
}

fn node(n: &[u8], level: usize, get: &mut dyn FnMut(Option<u64>) -> Result<Vec<u8>, Error>, order: &dyn Fn(&[u8], &[u8]) -> Result<bool, Error>, out: &mut Pairs, nodes: &mut u64) -> Result<(), Error> {
    *nodes += 1;
    let flags = le16(n, 32)?;
    if level > 12 || le16(n, 34)? != level || (level == 0) != (flags & 2 != 0) || *nodes > 1 << 20 {
        return Err(Error::Corrupt);
    }
    let table = 56 + le16(n, 40)?;
    let keys = table + le16(n, 42)?;
    let end = n.len() - if flags & 1 != 0 { 40 } else { 0 };
    let count = le32(n, 36)? as usize;
    if count > n.len() / 4 {
        return Err(Error::Corrupt);
    }
    for i in 0..count {
        let (k, kl, v, vl) = if flags & 4 != 0 {
            let e = table + 4 * i;
            // Misure fisse: stanno scritte in cima (qui 16 e 16 o 8).
            (le16(n, e)?, 16, le16(n, e + 2)?, if level > 0 { 8 } else { 0 })
        } else {
            let e = table + 8 * i;
            (le16(n, e)?, le16(n, e + 2)?, le16(n, e + 4)?, le16(n, e + 6)?)
        };
        let k = n.get(keys + k..keys + k + kl).ok_or(Error::Corrupt)?;
        let val: &[u8] = if v == 0xFFFF {
            &[]
        } else {
            let at = end.checked_sub(v).ok_or(Error::Corrupt)?;
            // Foglia a misure fisse: fino in fondo al posto suo, la misura la sa il chiamante.
            let vl = if vl == 0 { v.min(16) } else { vl };
            n.get(at..(at + vl).min(end)).ok_or(Error::Corrupt)?
        };
        if level == 0 {
            if out.last().is_some_and(|(p, _)| !order(p, k).unwrap_or(false)) {
                return Err(Error::Corrupt);
            }
            out.push((k.to_vec(), val.to_vec()));
            continue;
        }
        // La chiave d'indice sta dopo tutto ciò che precede e non dopo il figlio.
        if out.last().is_some_and(|(p, _)| !order(p, k).unwrap_or(false)) {
            return Err(Error::Corrupt);
        }
        let before = out.len();
        let child = get(Some(le64(val, 0)?))?;
        node(&child, level - 1, get, order, out, nodes)?;
        if out.get(before).is_none_or(|(first, _)| order(first, k).unwrap_or(true)) {
            return Err(Error::Corrupt);
        }
    }
    Ok(())
}

pub fn omap_order(a: &[u8], b: &[u8]) -> Result<bool, Error> {
    Ok((le64(a, 0)?, le64(a, 8)?) < (le64(b, 0)?, le64(b, 8)?))
}

/// Una mappa degli oggetti: oid → blocco. `meta` raccoglie i suoi blocchi.
fn omap<D: Disk>(l: &mut Load<D>, at: u64, xid: u64, meta: &mut Vec<u64>) -> Result<(u32, BTreeMap<u64, u64>), Error> {
    let o = l.object(at)?;
    if le32(&o, 24)? & 0xFFFF != 0x0B {
        return Err(Error::Corrupt);
    }
    if le32(&o, 36)? != 0 || le32(&o, 32)? & !1 != 0 {
        return Err(Error::Unsupported("istantanee o cifratura in corso"));
    }
    l.mark(at, 1)?;
    meta.push(at);
    let root = le64(&o, 48)?;
    let pairs = walk(
        &mut |c| {
            let at = c.unwrap_or(root);
            l.mark(at, 1)?;
            meta.push(at);
            l.object(at)
        },
        &omap_order,
    )?;
    let mut m = BTreeMap::new();
    for (k, v) in pairs {
        let (oid, x) = (le64(&k, 0)?, le64(&k, 8)?);
        if x > xid || le32(&v, 0)? != 0 || le32(&v, 4)? as u64 != BS || m.insert(oid, le64(&v, 8)?).is_some() {
            return Err(Error::Unsupported("voce della mappa degli oggetti non semplice"));
        }
    }
    Ok((le32(&o, 32)?, m))
}

/// Legge e controlla tutto. `Err` = non si riesce a controllare; i guasti vanno in `r`.
pub fn load<D: Disk>(d: &mut D, r: &mut Report) -> Result<Vol, Error> {
    let mut first = vec![0; B];
    d.read(0, &mut first).map_err(|_| Error::Format)?;
    if &first[32..36] != b"NXSB" {
        return Err(Error::Format);
    }
    if le32(&first, 36)? as u64 != BS {
        return Err(Error::Unsupported("blocchi non da 4096 byte"));
    }
    let size = d.len() / BS;
    let mut l = Load { d, blocks: size, seen: Vec::new(), r };

    // Il salvataggio intero più nuovo.
    let (dn, dbase) = (le32(&first, 104)? as u64, le64(&first, 112)?);
    let (pn, pbase) = (le32(&first, 108)? as u64, le64(&first, 120)?);
    if dn >= 1 << 16 || pn >= 1 << 16 || dn < 2 || pn < 1 {
        return Err(Error::Unsupported("salvataggi non contigui"));
    }
    let mut supers = Vec::new();
    for i in 0..dn {
        let b = l.block(dbase.checked_add(i).ok_or(Error::Corrupt)?)?;
        if &b[32..36] == b"NXSB" && sealed(&b) {
            supers.push((le64(&b, 16)?, b));
        }
    }
    supers.sort_by(|a, b| b.0.cmp(&a.0));
    let mut found = None;
    let mut skipped = false;
    'all: for (xid, nx) in supers {
        let (index, len) = (le32(&nx, 136)? as u64, le32(&nx, 140)? as u64);
        if len < 2 || len > dn || index >= dn {
            skipped = true;
            continue;
        }
        let mut eph = Vec::new();
        let mut total = 0;
        for i in 0..len - 1 {
            let m = l.block(dbase + (index + i) % dn)?;
            if !sealed(&m) || le32(&m, 24)? != 0x4000_000C || le64(&m, 16)? != xid || (le32(&m, 32)? & 1 != 0) != (i == len - 2) {
                {
                skipped = true;
                continue 'all;
            }
            }
            for e in 0..(le32(&m, 36)? as usize).min(101) {
                let at = 40 + 40 * e;
                let (bytes, paddr) = (le32(&m, at + 8)? as u64, le64(&m, at + 32)?);
                let n = bytes / BS;
                total += n;
                if bytes % BS != 0 || n == 0 || total > pn || paddr < pbase || paddr - pbase >= pn {
                    {
                skipped = true;
                continue 'all;
            }
                }
                let mut data = Vec::new();
                for j in 0..n {
                    data.extend(l.block(pbase + (paddr - pbase + j) % pn)?);
                }
                if !sealed(&data) || le64(&data, 8)? != le64(&m, at + 24)? || le64(&data, 16)? != xid || le32(&data, 24)? != le32(&m, at)? || le32(&data, 28)? != le32(&m, at + 4)? {
                    {
                skipped = true;
                continue 'all;
            }
                }
                if le64(&m, at + 16)? != 0 {
                    skipped = true;
                    continue 'all;
                }
                eph.push(Eph { kind: le32(&m, at)?, sub: le32(&m, at + 4)?, fs: le64(&m, at + 16)?, oid: le64(&m, at + 24)?, data });
            }
        }
        if skipped {
            l.say("L'ultimo salvataggio è incompleto");
        }
        found = Some((xid, nx, eph));
        break;
    }
    let (xid, nx, eph) = found.ok_or(Error::Corrupt)?;

    let blocks = le64(&nx, 40)?;
    if blocks > size || blocks > MAX_BLOCKS || blocks < 64 {
        return Err(Error::Unsupported("contenitore troppo grande o più lungo del disco"));
    }
    if le64(&nx, 48)? & !3 != 0 || le64(&nx, 56)? != 0 || le64(&nx, 64)? != 2 {
        return Err(Error::Unsupported("contenitore Fusion o con funzioni sconosciute"));
    }
    // Campi che porterebbero blocchi che non si sanno contare.
    for at in [1240, 1248, 1256, 1272, 1296, 1304] {
        if le64(&nx, at)? != 0 {
            return Err(Error::Unsupported("avvio EFI, chiavi o spostamenti in corso"));
        }
    }
    l.blocks = blocks;
    l.seen = vec![0; blocks.div_ceil(8) as usize];
    l.mark(0, 1)?;
    l.mark(dbase, dn)?;
    l.mark(pbase, pn)?;

    let mut limits = None;
    let find = |oid: u64| eph.iter().find(|e| e.oid == oid).map(|e| &e.data).ok_or(Error::Corrupt);
    let reaper = find(le64(&nx, 168)?)?;
    if le32(reaper, 24)? & 0xFFFF != 0x11 || reaper.len() != B || le64(reaper, 40)? != 0 || le64(reaper, 48)? != 0 || le64(reaper, 56)? != 0 || le32(reaper, 64)? != 1
        || reaper[68..108].iter().chain(&reaper[112..]).any(|&c| c != 0) || le32(reaper, 108)? != B as u32 - 112
    {
        limits = Some("cancellazioni rimaste a metà");
    }
    let sm = find(le64(&nx, 152)?)?;
    if le32(sm, 24)? & 0xFFFF != 5 || le32(sm, 32)? as u64 != BS || le32(sm, 36)? as u64 != PER_CHUNK || le64(sm, 48)? != blocks {
        return Err(Error::Corrupt);
    }
    let (chunk_n, cib_n) = (blocks.div_ceil(PER_CHUNK), le32(sm, 64)? as u64);
    let per_cib = le32(sm, 40)? as u64;
    if le64(sm, 96)? != 0 || le32(sm, 68)? != 0 || per_cib != 126 || le64(sm, 56)? != chunk_n || cib_n != chunk_n.div_ceil(per_cib) || le32(sm, 160)? != 1 {
        return Err(Error::Unsupported("gestore dello spazio di un tipo non trattato"));
    }

    // Riserva interna e le sue mappe.
    let (ip_n, bm_n) = (le64(sm, 152)?, le32(sm, 164)? as u64);
    let (bm_base, ip_base) = (le64(sm, 168)?, le64(sm, 176)?);
    if ip_n == 0 || ip_n > PER_CHUNK || !(2..=64).contains(&bm_n) {
        return Err(Error::Corrupt);
    }
    l.mark(bm_base, bm_n)?;
    l.mark(ip_base, ip_n)?;
    let cur = le16(sm, le32(sm, 328)? as usize)? as u64;
    if cur >= bm_n {
        return Err(Error::Corrupt);
    }
    let ip_map = l.block(bm_base + cur)?;
    if le32(sm, 324)? as usize + 8 > sm.len() {
        return Err(Error::Corrupt);
    }

    // Nessuna mappa dell'anello segna oltre la riserva.
    for i in 0..bm_n {
        let b = l.block(bm_base + i)?;
        if (ip_n..PER_CHUNK).any(|i| bit(&b, i)) {
            l.say("La mappa della riserva interna non torna");
        }
    }

    // Le code dei blocchi da liberare.
    let mut ip_want = BTreeSet::new();
    for q in 0..3 {
        let at = 200 + 40 * q;
        let (count, tree) = (le64(sm, at)?, le64(sm, at + 8)?);
        if tree == 0 {
            continue;
        }
        let pairs = walk(&mut |c| find(c.unwrap_or(tree)).cloned(), &|a, b| Ok((le64(a, 0)?, le64(a, 8)?) < (le64(b, 0)?, le64(b, 8)?)))?;
        let mut sum = 0u64;
        for (k, v) in pairs {
            let (at, n) = (le64(&k, 8)?, if v.is_empty() { 1 } else { le64(&v, 0)? });
            if n == 0 || n > blocks {
                return Err(Error::Corrupt);
            }
            sum += n;
            if q == 0 {
                if at < ip_base || at.saturating_add(n) > ip_base + ip_n {
                    return Err(Error::Corrupt);
                }
                ip_want.extend(at - ip_base..at + n - ip_base);
            } else {
                l.mark(at, n)?;
            }
        }
        if sum != count {
            l.say("Il conto dei blocchi in attesa non torna");
        }
    }

    // Spazio: indirizzi dei blocchi di informazioni, mappe dei pezzi.
    let off = le32(sm, 80)? as usize;
    let mut map = vec![0; (chunk_n * BS) as usize];
    let (mut chunks, mut cibs, mut free) = (Vec::new(), Vec::new(), 0u64);
    let ip_use = |want: &mut BTreeSet<u64>, at: u64| {
        if at < ip_base || at >= ip_base + ip_n || !want.insert(at - ip_base) {
            return Err(Error::Corrupt);
        }
        Ok(())
    };
    for i in 0..cib_n {
        let at = le64(sm, off + 8 * i as usize)?;
        ip_use(&mut ip_want, at)?;
        cibs.push(at);
        let c = l.object(at)?;
        let n = le32(&c, 36)? as u64;
        if le32(&c, 24)? != 0x4000_0007 || le32(&c, 32)? as u64 != i || n != (chunk_n - i * per_cib).min(per_cib) {
            return Err(Error::Corrupt);
        }
        for j in 0..n as usize {
            let e = 40 + 32 * j;
            let index = chunks.len() as u64;
            let len = (blocks - index * PER_CHUNK).min(PER_CHUNK);
            let bm = le64(&c, e + 24)?;
            if le64(&c, e + 8)? != index * PER_CHUNK || le32(&c, e + 16)? as u64 != len {
                return Err(Error::Corrupt);
            }
            if bm != 0 {
                ip_use(&mut ip_want, bm)?;
                let b = l.block(bm)?;
                map[(index * BS) as usize..][..B].copy_from_slice(&b);
            }
            let used = (index * PER_CHUNK..index * PER_CHUNK + len).filter(|&i| bit(&map, i)).count() as u64;
            if (index * PER_CHUNK + len..(index + 1) * PER_CHUNK).any(|i| bit(&map, i)) {
                l.say("La mappa dello spazio segna blocchi oltre la fine");
            }
            if le32(&c, e + 20)? as u64 != len - used {
                l.say("Il conto dei blocchi liberi di un pezzo non torna");
            }
            free += len - used;
            chunks.push((le64(&c, e)?, bm));
        }
    }
    if le64(sm, 72)? != free {
        l.say("Il conto dello spazio libero non torna");
    }
    if (0..PER_CHUNK).any(|i| bit(&ip_map, i) != ip_want.contains(&i)) {
        l.say("La mappa della riserva interna non torna");
    }

    // I volumi.
    let mut meta = Vec::new();
    let (_, container) = omap(&mut l, le64(&nx, 160)?, xid, &mut meta)?;
    let mut out = None;
    let mut volumes = 0;
    for i in 0..100 {
        let oid = le64(&nx, 184 + 8 * i)?;
        if oid == 0 {
            continue;
        }
        volumes += 1;
        let at = *container.get(&oid).ok_or(Error::Corrupt)?;
        out = Some(volume(&mut l, at, oid, xid, &mut meta)?);
    }
    if volumes != container.len() {
        l.say("La mappa degli oggetti ha volumi in più");
    }
    if volumes != 1 {
        limits = Some("più volumi (o nessuno) nel contenitore");
    }
    let v = out.ok_or(Error::Unsupported("contenitore senza volumi"))?;
    let (mut lost, mut unmarked) = (false, false);
    for i in 0..blocks {
        let (s, m) = (bit(&l.seen, i), bit(&map, i));
        lost |= m && !s;
        unmarked |= s && !m;
    }
    if unmarked {
        l.say("Blocchi in uso risultano liberi: scrivendo si perderebbero dati");
    }
    if lost {
        l.say("Spazio occupato che non appartiene a niente");
    }
    // Il prossimo salvataggio non deve pestare l'ultimo.
    let held: u64 = eph.iter().map(|e| e.data.len() as u64 / BS).sum();
    if held * 2 > pn || le32(&nx, 148)? as u64 + held > pn || le32(&nx, 140)? as u64 + 2 > dn || eph.len() > 101 {
        limits = Some("area dei salvataggi troppo piccola");
    }
    Ok(Vol { nx, xid, blocks, eph, vsb: v.vsb, recs: v.recs, ext: v.ext, vomap_flags: v.vomap_flags, meta, map, chunks, cibs, ip_map, limits: limits.or(v.limits) })
}

struct Volume {
    vsb: Vec<u8>,
    recs: Recs,
    ext: BTreeMap<u64, (u64, u64, u32)>,
    vomap_flags: u32,
    limits: Option<&'static str>,
}

fn volume<D: Disk>(l: &mut Load<D>, at: u64, oid: u64, xid: u64, meta: &mut Vec<u64>) -> Result<Volume, Error> {
    let v = l.object(at)?;
    if &v[32..36] != b"APSB" || le64(&v, 8)? != oid {
        return Err(Error::Corrupt);
    }
    l.mark(at, 1)?;
    meta.push(at);
    let incompat = le64(&v, 56)?;
    if incompat & !9 != 0 || le64(&v, 48)? != 0 || le64(&v, 264)? & 1 == 0 {
        return Err(Error::Unsupported("volume cifrato, sigillato o sconosciuto"));
    }
    // Istantanee, ritorni indietro, rimozioni a metà, gruppi di volumi.
    if le64(&v, 216)? != 0 || le64(&v, 160)? != 0 || le64(&v, 168)? != 0 || le64(&v, 968)? != 0 || le64(&v, 976)? != 0 || le64(&v, 1000)? != 0 {
        return Err(Error::Unsupported("volume con istantanee o operazioni in corso"));
    }
    if le32(&v, 116)? != 2 || le32(&v, 120)? != 0x4000_0002 || le32(&v, 124)? != 0x4000_0002 {
        return Err(Error::Unsupported("tipi di albero sconosciuti"));
    }
    let hashed = incompat != 0;
    let before = meta.len();
    let (vomap_flags, map) = omap(l, le64(&v, 128)?, xid, meta)?;
    let root = le64(&v, 136)?;
    let mut used = BTreeSet::new();
    let pairs = walk(
        &mut |c| {
            let id = c.unwrap_or(root);
            let at = *map.get(&id).ok_or(Error::Corrupt)?;
            l.mark(at, 1)?;
            meta.push(at);
            used.insert(id);
            let n = l.object(at)?;
            if le64(&n, 8)? != id {
                return Err(Error::Corrupt);
            }
            Ok(n)
        },
        &|a, b| Ok(key(a, hashed)? < key(b, hashed)?),
    )?;
    if used.len() != map.len() {
        l.say("La mappa del volume ha oggetti in più");
    }
    let mut recs = Recs::new();
    for (k, val) in pairs {
        recs.insert(key(&k, hashed)?, (k, val));
    }
    let eroot = le64(&v, 144)?;
    let pairs = walk(
        &mut |c| {
            let at = c.unwrap_or(eroot);
            l.mark(at, 1)?;
            meta.push(at);
            l.object(at)
        },
        &|a, b| Ok(key(a, false)? < key(b, false)?),
    )?;
    let mut ext = BTreeMap::new();
    let mut data = 0u64;
    let mut end = 0;
    for (k, val) in pairs {
        let (at, kind, ..) = key(&k, false)?;
        let (len, owner, refs) = (le64(&val, 0)?, le64(&val, 8)?, le32(&val, 16)?);
        let n = len & ((1 << 60) - 1);
        if kind != 2 || len >> 60 != 1 || n == 0 || n > l.blocks || at < end || (refs as i32) < 1 {
            return Err(Error::Corrupt);
        }
        end = at + n;
        l.mark(at, n)?;
        data += n;
        ext.insert(at, (len, owner, refs));
    }
    let snap = le64(&v, 152)?;
    l.mark(snap, 1)?;
    let s = l.object(snap)?;
    if le64(&s, 4096 - 16)? != 0 {
        return Err(Error::Unsupported("volume con istantanee"));
    }
    let count = (meta.len() - before) as u64 + 1 + data;
    if le64(&v, 88)? != count {
        l.say("Il conto dei blocchi del volume non torna");
    }
    let limits = files(l, &v, &recs, &ext, incompat)?;
    let limits = limits.or((!proven(&v)).then_some("volume scritto da altri"));
    Ok(Volume { vsb: v, recs, ext, vomap_flags, limits })
}

/// Ciò che il volume dice dei suoi file deve stare in piedi.
fn files<D: Disk>(l: &mut Load<D>, v: &[u8], recs: &Recs, ext: &BTreeMap<u64, (u64, u64, u32)>, incompat: u64) -> Result<Option<&'static str>, Error> {
    let mut limits = (le64(v, 40)? & !7 != 0 || le16(v, 964)? == 1).then_some("volume di sistema o con funzioni non trattate");
    // id → (genere, figli o nomi scritti, spazio dichiarato)
    let mut inodes = BTreeMap::new();
    let mut names = BTreeMap::<u64, u64>::new();
    let mut inside = BTreeMap::<u64, u64>::new();
    let mut alloced = BTreeMap::<u64, u64>::new();
    let mut lens = BTreeMap::<u64, u64>::new();
    let mut refs = BTreeMap::<u64, u32>::new();
    let mut max = 0;
    for ((id, kind, _, rest), (k, val)) in recs {
        max = max.max(*id);
        // Misure esatte di chiavi e dati.
        let shaped = match kind {
            3 => fields_fit(val, 92),
            4 => k.len() == 10 + le16(k, 8)? && val.len() >= 4,
            6 => k.len() == 8 && val.len() == 4,
            8 => k.len() == 16 && val.len() == 24,
            9 => {
                let at = if incompat != 0 { 12 } else { 10 };
                let n = if incompat != 0 { le32(k, 8)? as usize & 0x3FF } else { le16(k, 8)? };
                k.len() == at + n && n > 1 && k[at..].iter().position(|&c| c == 0) == Some(n - 1) && (val.len() == 18 || fields_fit(val, 18))
            }
            _ => true,
        };
        if !shaped {
            return Err(Error::Corrupt);
        }
        match kind {
            3 => {
                let mode = le16(val, 80)?;
                let private = le64(val, 8)?;
                max = max.max(private);
                for (t, _, d) in xfields(val, 92)? {
                    if t == 8 {
                        alloced.insert(private, le64(&d, 8)?);
                    }
                }
                inodes.insert(*id, (le64(val, 0)?, mode & 0xF000, le32(val, 56)?));
            }
            9 => {
                let n = rest.split(|&c| c == 0).next().unwrap_or_default();
                if incompat != 0 {
                    let w = core::str::from_utf8(n).ok().and_then(|s| name::apfs_fold(s, incompat & 1 != 0));
                    if w.is_some_and(|w| name::apfs_hash(&w, n.len() + 1) != le32(k, 8).unwrap_or(0)) {
                        l.say("Il nome di un file ha l'impronta sbagliata");
                    }
                }
                *names.entry(le64(val, 0)?).or_default() += 1;
                *inside.entry(*id).or_default() += 1;
                if le16(val, 16)? & 15 != 4 && le16(val, 16)? & 15 != 8 && le16(val, 16)? & 15 != 10 {
                    limits = Some("file di un genere non trattato");
                }
            }
            8 => {
                let (len, at) = (le64(val, 0)? & ((1 << 56) - 1), le64(val, 8)?);
                if len % BS != 0 || len == 0 {
                    return Err(Error::Corrupt);
                }
                let total = lens.entry(*id).or_default();
                if le64(k, 8)? != *total {
                    limits = Some("file con buchi");
                }
                *total = total.checked_add(len).ok_or(Error::Corrupt)?;
                if at != 0 {
                    // Ogni blocco del file sta in un'estensione fisica.
                    let (mut a, end) = (at, at.checked_add(len / BS).ok_or(Error::Corrupt)?);
                    while a < end {
                        let Some((&p, &(n, ..))) = ext.range(..=a).next_back().filter(|(&p, &(n, ..))| a < p + (n & ((1 << 60) - 1))) else {
                            l.say("Un file punta a blocchi non registrati");
                            break;
                        };
                        *refs.entry(p).or_default() += 1;
                        a = p + (n & ((1 << 60) - 1));
                    }
                }
            }
            4 | 5 | 6 | 12 => {
                if *kind == 6 && le32(val, 0)? != 1 {
                    limits = Some("dati condivisi tra file");
                }
                if *kind == 4 && le16(val, 0)? & 1 != 0 {
                    limits = Some("attributi estesi grandi");
                }
            }
            _ => limits = Some("voci di un tipo che non si sa aggiornare (cifratura o statistiche)"),
        }
    }
    if ext.iter().any(|(p, e)| refs.get(p) != Some(&e.2)) {
        l.say("Il conto dei riferimenti di un'estensione non torna");
    }
    let (mut n_files, mut n_dirs, mut n_links, mut n_other) = (0u64, 0u64, 0u64, 0u64);
    for (&id, &(parent, mode, count)) in &inodes {
        let is_dir = mode == 0x4000;
        if parent != 1 && inodes.get(&parent).is_none_or(|p| p.1 != 0x4000) {
            l.say("Un file sta in una cartella che non c'è");
        }
        let want = if is_dir { inside.get(&id) } else { names.get(&id) };
        if count as u64 != want.copied().unwrap_or(0) || names.get(&id).is_none() {
            l.say("Il conto dei nomi o del contenuto di una cartella non torna");
        }
        if id >= 16 {
            match mode {
                0x4000 => n_dirs += 1,
                0x8000 => n_files += 1,
                0xA000 => n_links += 1,
                _ => n_other += 1,
            }
        }
    }
    if names.keys().chain(inside.keys().filter(|&&i| i != 1)).any(|i| !inodes.contains_key(i)) {
        l.say("Un nome indica un file che non c'è");
    }
    if inodes.get(&2).is_none() {
        l.say("Manca la cartella radice");
    }
    if lens != alloced {
        l.say("Lo spazio dichiarato di un file non torna");
    }
    if [n_files, n_dirs, n_links, n_other] != [le64(v, 184)?, le64(v, 192)?, le64(v, 200)?, le64(v, 208)?] {
        l.say("Il conto di file e cartelle non torna");
    }
    if max >= le64(v, 176)? || le64(v, 176)? >= 1 << 60 {
        l.say("Il prossimo numero di file è già usato");
    }
    Ok(limits)
}

/// I campi in più riempiono il dato esattamente e dicono quanto occupano.
fn fields_fit(v: &[u8], at: usize) -> bool {
    let Ok(f) = xfields(v, at) else { return false };
    let used: usize = f.iter().map(|f| f.2.len().next_multiple_of(8)).sum();
    v.len() >= at && (v.len() == at || le16(v, at + 2) == Ok(used) && v.len() == at + 4 + 4 * f.len() + used)
}

/// Campi in più di un inode: (tipo, segni, dato). `at`: dove cominciano.
pub fn xfields(v: &[u8], at: usize) -> Result<Vec<(u8, u8, Vec<u8>)>, Error> {
    if v.len() <= at {
        return Ok(Vec::new());
    }
    let n = le16(v, at)?;
    if n > 16 {
        return Err(Error::Corrupt);
    }
    let mut data = at + 4 + 4 * n;
    let mut out = Vec::new();
    for i in 0..n {
        let h = at + 4 + 4 * i;
        let len = le16(v, h + 2)?;
        out.push((v[h], v[h + 1], v.get(data..data + len).ok_or(Error::Corrupt)?.to_vec()));
        data += len.next_multiple_of(8);
    }
    Ok(out)
}
