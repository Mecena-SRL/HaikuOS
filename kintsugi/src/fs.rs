//! Pool, dataset e file system POSIX sopra l'albero copy-on-write.
//!
//! Ogni dataset (file system, snapshot, clone) ha il proprio albero. Un albero "meta" del pool
//! elenca i dataset con la radice di ciascuno; il superblocco punta all'albero meta.
//! Liberazione dei blocchi senza contatori globali (idea di ZFS): un blocco nato dopo l'ultimo
//! snapshot del dataset appartiene solo a lui e si libera subito; uno più vecchio resta allo
//! snapshot e lo recupera la marcatura (GC) quando lo snapshot sparisce. I contatori servono
//! solo per i blocchi condivisi esplicitamente (reflink e deduplica, come ReFS).

use crate::blake3;
use crate::btree::{self, ptr_val, raw_val, val_ptr, Cfg, Key, Tree, VAL_RAW};
use crate::crypto::{self, Keys, Rng};
use crate::dev::{BlockDevice, BS};
use crate::enc::{R, W};
use crate::io::{Bitmap, Io, Stats, LABEL};
use crate::ptr::{BlockPtr, KIND_DATA, MAX_COPIES};
use crate::Error;
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec::Vec;

pub type DsId = u64;
pub type Ino = u64;
pub const ROOT_INO: Ino = 1;
/// Dimensione dei record dei file (unità di copy-on-write, compressione e deduplica).
pub const REC: usize = 65536;
/// File fino a questa taglia stanno dentro la foglia dell'albero (nessun blocco dati).
pub const INLINE_MAX: usize = 2048;
pub const NAME_MAX: usize = 255;
/// Oltre questa quantità di dati sporchi la transazione si chiude da sola.
pub const DIRTY_MAX: usize = 32 << 20;

// Tipi di chiave negli alberi dei dataset.
pub const K_SUPER: u8 = 1;
pub const K_INODE: u8 = 10;
pub const K_DIRENT: u8 = 11;
pub const K_EXTENT: u8 = 12;
pub const K_XATTR: u8 = 13;
pub const K_REFCNT: u8 = 20;
pub const K_DEDUP: u8 = 21;
// Tipi di chiave nell'albero meta.
const M_POOL: u8 = 1;
const M_DS: u8 = 2;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FileType {
    File = 1,
    Dir = 2,
    Symlink = 3,
}

impl FileType {
    fn from(b: u8) -> Result<Self, Error> {
        match b {
            1 => Ok(FileType::File),
            2 => Ok(FileType::Dir),
            3 => Ok(FileType::Symlink),
            _ => Err(Error::Corrupt),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stat {
    pub ino: Ino,
    pub ftype: FileType,
    pub mode: u16,
    pub uid: u32,
    pub gid: u32,
    pub nlink: u32,
    pub size: u64,
    pub mtime: i64,
    pub ctime: i64,
    pub crtime: i64,
    /// Transazione di creazione.
    pub gen: u64,
    /// Cartella genitore (per le cartelle: `..` e controllo dei cicli nel rename).
    pub parent: Ino,
}

impl Stat {
    fn enc(&self) -> Vec<u8> {
        let mut w = W::new();
        w.u8(VAL_RAW).u8(self.ftype as u8).u16(self.mode).u32(self.uid).u32(self.gid).u32(self.nlink);
        w.u64(self.size).i64(self.mtime).i64(self.ctime).i64(self.crtime).u64(self.gen).u64(self.parent);
        w.0
    }
    fn dec(ino: Ino, v: &[u8]) -> Result<Stat, Error> {
        let mut r = R::new(v.get(1..).ok_or(Error::Corrupt)?);
        Ok(Stat {
            ino,
            ftype: FileType::from(r.u8()?)?,
            mode: r.u16()?,
            uid: r.u32()?,
            gid: r.u32()?,
            nlink: r.u32()?,
            size: r.u64()?,
            mtime: r.i64()?,
            ctime: r.i64()?,
            crtime: r.i64()?,
            gen: r.u64()?,
            parent: r.u64()?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntry {
    pub name: String,
    pub ino: Ino,
    pub ftype: FileType,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Props {
    /// Compressione LZ dei record e dei nodi.
    pub compress: bool,
    /// Deduplica in linea dei record (per dataset, verificata byte per byte).
    pub dedup: bool,
    /// Copie dei dati (1-3). I metadati ne hanno una in più (fino a 3).
    pub copies: u8,
}

impl Default for Props {
    fn default() -> Self {
        Props { compress: true, dedup: false, copies: 1 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DsKind {
    Fs,
    Snapshot,
}

#[derive(Clone, Debug)]
struct CryptInfo {
    kdf_salt: [u8; 16],
    cost: u8,
    wrapped: [u8; 32],
    tag: [u8; 32],
}

#[derive(Clone, Debug)]
pub struct DsInfo {
    pub id: DsId,
    pub name: String,
    pub kind: DsKind,
    pub root: Option<BlockPtr>,
    /// Snapshot: file system di provenienza. Clone: snapshot di origine. Altrimenti 0.
    pub origin: DsId,
    pub created_txg: u64,
    /// Txg dell'ultimo snapshot che condivide blocchi con questo dataset.
    pub prev_snap: u64,
    /// Identità stabile (uguale tra mittente e ricevente dopo send/receive).
    pub guid: [u8; 16],
    salt: [u8; 16],
    pub props: Props,
    crypt: Option<CryptInfo>,
    dedup_gen: u64,
}

impl DsInfo {
    fn enc(&self) -> Vec<u8> {
        let mut w = W::new();
        w.u8(VAL_RAW).u64(self.id).blob(self.name.as_bytes()).u8(self.kind as u8);
        match &self.root {
            Some(p) => {
                w.u8(1);
                p.encode(&mut w);
            }
            None => {
                w.u8(0);
            }
        }
        w.u64(self.origin).u64(self.created_txg).u64(self.prev_snap).bytes(&self.guid).bytes(&self.salt);
        w.u8(self.props.compress as u8).u8(self.props.dedup as u8).u8(self.props.copies);
        match &self.crypt {
            Some(c) => {
                w.u8(1).bytes(&c.kdf_salt).u8(c.cost).bytes(&c.wrapped).bytes(&c.tag);
            }
            None => {
                w.u8(0);
            }
        }
        w.u64(self.dedup_gen);
        w.0
    }
    fn dec(v: &[u8]) -> Result<DsInfo, Error> {
        let mut r = R::new(v.get(1..).ok_or(Error::Corrupt)?);
        let id = r.u64()?;
        let name = String::from_utf8(r.blob()?.to_vec()).map_err(|_| Error::Corrupt)?;
        let kind = if r.u8()? == DsKind::Snapshot as u8 { DsKind::Snapshot } else { DsKind::Fs };
        let root = if r.u8()? == 1 { Some(BlockPtr::decode(&mut r)?) } else { None };
        let origin = r.u64()?;
        let created_txg = r.u64()?;
        let prev_snap = r.u64()?;
        let guid = r.arr()?;
        let salt = r.arr()?;
        let props = Props { compress: r.u8()? != 0, dedup: r.u8()? != 0, copies: r.u8()? };
        let crypt = if r.u8()? == 1 {
            Some(CryptInfo { kdf_salt: r.arr()?, cost: r.u8()?, wrapped: r.arr()?, tag: r.arr()? })
        } else {
            None
        };
        let dedup_gen = r.u64()?;
        Ok(DsInfo { id, name, kind, root, origin, created_txg, prev_snap, guid, salt, props, crypt, dedup_gen })
    }
    pub fn encrypted(&self) -> bool {
        self.crypt.is_some()
    }
}

/// Opzioni di creazione di un file system.
#[derive(Clone, Default)]
pub struct FsOpts<'a> {
    pub props: Props,
    /// Passphrase: dataset cifrato (nomi, attributi, contenuti; i puntatori restano visibili
    /// per scrub e GC senza chiave).
    pub passphrase: Option<&'a [u8]>,
    /// Costo della derivazione dalla passphrase (log2 dei passi). 0 = predefinito (16).
    pub kdf_cost: u8,
}

struct Head {
    info: DsInfo,
    /// `None` finché la chiave non è caricata.
    tree: Option<Tree>,
    keys: Option<Keys>,
    name_key: [u8; 32],
    /// Sale vero dei nomi (noto solo con la chiave, se il dataset è cifrato).
    salt: Option<[u8; 16]>,
    dirty: BTreeMap<(Ino, u64), Vec<u8>>,
    dirty_bytes: usize,
    info_dirty: bool,
}

impl Head {
    fn t(&mut self) -> Result<&mut Tree, Error> {
        self.tree.as_mut().ok_or(Error::Locked)
    }
    fn rw(&mut self) -> Result<&mut Tree, Error> {
        if self.info.kind == DsKind::Snapshot {
            return Err(Error::ReadOnly);
        }
        self.t()
    }
    fn name_hash(&self, name: &[u8]) -> u64 {
        let h = blake3::keyed(&self.name_key, name);
        u64::from_le_bytes(h[..8].try_into().unwrap())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScrubReport {
    pub blocks: u64,
    pub repaired: u64,
    pub lost: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VerifyReport {
    /// Blocchi raggiungibili ma segnati liberi: errore grave.
    pub free_but_used: u64,
    /// Blocchi occupati ma irraggiungibili (spazio perso, non dati persi).
    pub leaked: u64,
    pub reachable: u64,
    /// Errori logici (voci di cartella orfane, contatori di link sbagliati...).
    pub errors: Vec<String>,
}

pub struct Pool {
    io: Io,
    meta: Tree,
    heads: BTreeMap<DsId, Head>,
    infos: BTreeMap<DsId, DsInfo>,
    next_ds: u64,
    gc_gen: u64,
    rng: Rng,
    now: i64,
    meta_copies: u8,
    /// Txg da cui il pool è stato montato (diversa dall'ultima se è servito riavvolgere).
    pub mounted_txg: u64,
}

fn ds_cfg(props: &Props, keys: Option<Keys>, ndevs: usize) -> Cfg {
    let _ = ndevs;
    Cfg { crypt: keys, copies: (props.copies + 1).min(MAX_COPIES as u8) }
}

fn name_key(salt: &[u8; 16]) -> [u8; 32] {
    blake3::derive_key("kintsugi 2026 directory names", salt)
}

fn check_name(name: &str) -> Result<(), Error> {
    if name.is_empty() || name.len() > NAME_MAX || name == "." || name == ".." || name.contains('/') || name.contains('\0') {
        return Err(Error::BadName);
    }
    Ok(())
}

fn split_path(path: &str) -> Vec<&str> {
    path.split('/').filter(|s| !s.is_empty() && *s != ".").collect()
}

fn parent_and_name(path: &str) -> Result<(Vec<&str>, &str), Error> {
    let mut parts = split_path(path);
    let name = parts.pop().ok_or(Error::BadName)?;
    check_name(name)?;
    Ok((parts, name))
}

fn dirents_dec(v: &[u8]) -> Result<Vec<(String, Ino, FileType)>, Error> {
    let mut r = R::new(v.get(1..).ok_or(Error::Corrupt)?);
    let mut out = Vec::new();
    while r.left() > 0 {
        let name = String::from_utf8(r.blob()?.to_vec()).map_err(|_| Error::Corrupt)?;
        let ino = r.u64()?;
        let t = FileType::from(r.u8()?)?;
        out.push((name, ino, t));
    }
    Ok(out)
}

fn dirents_enc(list: &[(String, Ino, FileType)]) -> Vec<u8> {
    let mut w = W::new();
    w.u8(VAL_RAW);
    for (n, i, t) in list {
        w.blob(n.as_bytes()).u64(*i).u8(*t as u8);
    }
    w.0
}

fn u64_val(n: u64) -> Vec<u8> {
    let mut v = alloc::vec![VAL_RAW];
    v.extend_from_slice(&n.to_le_bytes());
    v
}

fn val_u64(v: &[u8]) -> Result<u64, Error> {
    R::new(v.get(1..).ok_or(Error::Corrupt)?).u64()
}

fn raw_ptr(p: &BlockPtr) -> Vec<u8> {
    let mut w = W::new();
    w.u8(VAL_RAW);
    p.encode(&mut w);
    w.0
}

fn dec_raw_ptr(v: &[u8]) -> Result<BlockPtr, Error> {
    BlockPtr::decode(&mut R::new(v.get(1..).ok_or(Error::Corrupt)?))
}

impl Pool {
    // ================= creazione e montaggio =================

    /// Crea un pool nuovo sui dispositivi dati. `seed`: entropia della piattaforma.
    pub fn format(devs: Vec<Box<dyn BlockDevice>>, seed: &[u8]) -> Result<Pool, Error> {
        if devs.is_empty() || devs.len() > crate::io::MAX_DEVS {
            return Err(Error::Invalid);
        }
        let mut rng = Rng::new(seed);
        let guid = rng.bytes::<16>();
        let mut sizes = Vec::new();
        for d in &devs {
            if d.blocks() < 4 * LABEL + 64 {
                return Err(Error::NoSpace);
            }
            sizes.push((d.blocks(), rng.bytes::<16>()));
        }
        let io = Io::new(devs.into_iter().map(Some).collect(), &sizes, guid, 1);
        let meta_copies = 2;
        let mut p = Pool {
            io,
            meta: Tree::empty(Cfg { crypt: None, copies: meta_copies }),
            heads: BTreeMap::new(),
            infos: BTreeMap::new(),
            next_ds: 1,
            gc_gen: 0,
            rng,
            now: 0,
            meta_copies,
            mounted_txg: 0,
        };
        p.create_fs("root", FsOpts::default())?;
        p.sync()?;
        Ok(p)
    }

    /// Monta un pool. I dispositivi mancanti si passano come `None` (montaggio degradato).
    /// Si sceglie il superblocco più recente con albero verificabile; se l'ultima transazione
    /// è danneggiata si torna alla precedente (fino a `RING` transazioni indietro).
    pub fn mount(mut devs: Vec<Option<Box<dyn BlockDevice>>>, seed: &[u8]) -> Result<Pool, Error> {
        // Superblocchi per dispositivo, con l'indice che il dispositivo ha nel pool.
        let mut found: Vec<(usize, crate::io::SuperBlock, usize)> = Vec::new();
        for (i, d) in devs.iter_mut().enumerate() {
            if let Some(d) = d {
                for (sb, me) in Io::scan_sbs(d.as_mut()) {
                    found.push((i, sb, me));
                }
            }
        }
        let best = found.iter().max_by_key(|f| f.1.txg).ok_or(Error::NotFound)?;
        let guid = best.1.guid;
        let mut txgs: Vec<u64> = found.iter().filter(|f| f.1.guid == guid).map(|f| f.1.txg).collect();
        txgs.sort_unstable();
        txgs.dedup();
        let newest = *txgs.last().unwrap();
        for &txg in txgs.iter().rev() {
            let (_, sb, _) = found.iter().find(|f| f.1.guid == guid && f.1.txg == txg).unwrap();
            // Posizione di ogni dispositivo passato nel pool.
            let mut slots: Vec<Option<Box<dyn BlockDevice>>> = (0..sb.devs.len()).map(|_| None).collect();
            let mut taken = BTreeSet::new();
            for (i, _, me) in found.iter().filter(|f| f.1.guid == guid && f.1.txg == txg) {
                if *me < slots.len() && taken.insert(*me) {
                    slots[*me] = devs[*i].take();
                }
            }
            let sizes: Vec<(u64, [u8; 16])> = sb.devs.iter().map(|d| (d.0, d.1)).collect();
            let tops: Vec<(u64, [u8; 32])> = sb.devs.iter().map(|d| (d.2, d.3)).collect();
            let mut io = Io::new(slots, &sizes, guid, txg + 1);
            let mut rebuild = Vec::new();
            for (d, top) in tops.iter().enumerate() {
                if io.devs[d].dev.is_some() && io.load_spacemap(d, *top).is_err() {
                    rebuild.push(d);
                }
            }
            match Self::open(io, sb.meta, seed, &rebuild) {
                Ok(mut p) => {
                    p.mounted_txg = txg;
                    if txg != newest {
                        p.io.forget_newer(txg);
                    }
                    return Ok(p);
                }
                Err((e, io)) => {
                    if e == Error::Io {
                        return Err(e);
                    }
                    // Restituisce i dispositivi per il tentativo successivo.
                    let back: Vec<Option<Box<dyn BlockDevice>>> = io.into_devs();
                    let mut bi = back.into_iter();
                    let mut order: Vec<(usize, usize)> = found.iter().filter(|f| f.1.guid == guid && f.1.txg == txg).map(|f| (f.2, f.0)).collect();
                    order.sort();
                    order.dedup_by_key(|x| x.0);
                    let mut back_by_slot: Vec<Option<Box<dyn BlockDevice>>> = (&mut bi).collect();
                    for (me, i) in order {
                        if me < back_by_slot.len() {
                            if let Some(d) = back_by_slot[me].take() {
                                devs[i] = Some(d);
                            }
                        }
                    }
                }
            }
        }
        Err(Error::Corrupt)
    }

    fn open(mut io: Io, meta_root: BlockPtr, seed: &[u8], rebuild: &[usize]) -> Result<Pool, (Error, Io)> {
        let mut meta = Tree::open(meta_root, Cfg { crypt: None, copies: 2 });
        let mut seedm = Vec::from(seed);
        seedm.extend_from_slice(&io.txg.to_le_bytes());
        seedm.extend_from_slice(&io.guid);
        let res = (|| -> Result<(u64, u64, BTreeMap<DsId, DsInfo>), Error> {
            let pr = meta.get(&mut io, &Key::new(0, M_POOL, 0))?.ok_or(Error::Corrupt)?;
            let mut r = R::new(&pr[1..]);
            let next_ds = r.u64()?;
            let gc_gen = r.u64()?;
            let mut infos = BTreeMap::new();
            for (_, v) in meta.range(&mut io, Key::new(0, M_DS, 0), Key::new(u64::MAX, M_DS, u64::MAX))? {
                let i = DsInfo::dec(&v)?;
                // Ogni radice deve essere leggibile: verifica di Merkle prima di accettare la txg.
                if let Some(rp) = i.root {
                    io.read_clear(&rp)?;
                }
                infos.insert(i.id, i);
            }
            Ok((next_ds, gc_gen, infos))
        })();
        let (next_ds, gc_gen, infos) = match res {
            Ok(x) => x,
            Err(e) => return Err((e, io)),
        };
        let mut p = Pool { io, meta, heads: BTreeMap::new(), infos, next_ds, gc_gen, rng: Rng::new(&seedm), now: 0, meta_copies: 2, mounted_txg: 0 };
        if !rebuild.is_empty() {
            if let Err(e) = p.rebuild_spacemaps(rebuild) {
                return Err((e, p.io));
            }
        }
        Ok(p)
    }

    /// Ricostruisce le space map dei dispositivi indicati dalla raggiungibilità (fsck in linea).
    fn rebuild_spacemaps(&mut self, devs: &[usize]) -> Result<(), Error> {
        let marks = self.mark()?;
        for &d in devs {
            self.io.rebuild_spacemap(d, &marks[d]);
        }
        Ok(())
    }

    pub fn set_time(&mut self, now: i64) {
        self.now = now;
    }

    pub fn txg(&self) -> u64 {
        self.io.txg
    }

    pub fn stats(&self) -> Stats {
        self.io.stats
    }

    /// (byte liberi, byte totali) sui dispositivi presenti.
    pub fn space(&self) -> (u64, u64) {
        let (f, t) = self.io.space();
        (f * BS as u64, t * BS as u64)
    }

    // ================= dataset =================

    pub fn datasets(&self) -> Vec<DsInfo> {
        self.infos.values().cloned().collect()
    }

    pub fn find(&self, name: &str) -> Option<DsId> {
        self.infos.values().find(|i| i.name == name).map(|i| i.id)
    }

    pub fn info(&self, ds: DsId) -> Result<&DsInfo, Error> {
        self.infos.get(&ds).ok_or(Error::NotFound)
    }

    fn new_ds_id(&mut self) -> DsId {
        let id = self.next_ds;
        self.next_ds += 1;
        id
    }

    pub fn create_fs(&mut self, name: &str, opts: FsOpts) -> Result<DsId, Error> {
        if name.is_empty() || name.contains('@') || name.len() > NAME_MAX {
            return Err(Error::BadName);
        }
        if self.find(name).is_some() {
            return Err(Error::Exists);
        }
        let mut props = opts.props;
        props.copies = props.copies.clamp(1, MAX_COPIES as u8);
        let id = self.new_ds_id();
        let guid = self.rng.bytes::<16>();
        let salt = self.rng.bytes::<16>();
        let mut info = DsInfo { id, name: name.into(), kind: DsKind::Fs, root: None, origin: 0, created_txg: self.io.txg, prev_snap: 0, guid, salt, props, crypt: None, dedup_gen: self.gc_gen };
        let mut keys = None;
        if let Some(pass) = opts.passphrase {
            let master = self.rng.bytes::<32>();
            let kdf_salt = self.rng.bytes::<16>();
            let cost = if opts.kdf_cost == 0 { 16 } else { opts.kdf_cost };
            let wk = crypto::passphrase_key(pass, &kdf_salt, cost);
            let (wrapped, tag) = crypto::wrap(&wk, &master);
            info.crypt = Some(CryptInfo { kdf_salt, cost, wrapped, tag });
            info.salt = Self::seal_salt(&master, &salt);
            keys = Some((Keys::from_master(&master), salt));
        }
        let cfg = ds_cfg(&props, keys.as_ref().map(|k| k.0.clone()), self.io.ndevs());
        let mut head = Head { name_key: name_key(&salt), salt: Some(salt), info, tree: Some(Tree::empty(cfg)), keys: keys.map(|k| k.0), dirty: BTreeMap::new(), dirty_bytes: 0, info_dirty: true };
        let now = self.now;
        let txg = self.io.txg;
        let t = head.tree.as_mut().unwrap();
        t.insert(&mut self.io, Key::new(0, K_SUPER, 0), u64_val(ROOT_INO + 1))?;
        let root = Stat { ino: ROOT_INO, ftype: FileType::Dir, mode: 0o755, uid: 0, gid: 0, nlink: 2, size: 0, mtime: now, ctime: now, crtime: now, gen: txg, parent: ROOT_INO };
        t.insert(&mut self.io, Key::new(ROOT_INO, K_INODE, 0), root.enc())?;
        self.infos.insert(id, head.info.clone());
        self.heads.insert(id, head);
        Ok(id)
    }

    fn seal_salt(master: &[u8; 32], salt: &[u8; 16]) -> [u8; 16] {
        let pad = blake3::derive_key("kintsugi 2026 name salt seal", master);
        let mut s = *salt;
        for i in 0..16 {
            s[i] ^= pad[i];
        }
        s
    }

    /// Apre (se serve) il dataset in memoria.
    fn head(&mut self, ds: DsId) -> Result<&mut Head, Error> {
        if !self.heads.contains_key(&ds) {
            let info = self.infos.get(&ds).ok_or(Error::NotFound)?.clone();
            let enc = info.crypt.is_some();
            let tree = if enc { None } else { Some(Tree::open(info.root.ok_or(Error::Corrupt)?, ds_cfg(&info.props, None, self.io.ndevs()))) };
            let nk = name_key(&info.salt);
            let salt = if enc { None } else { Some(info.salt) };
            self.heads.insert(ds, Head { info, tree, keys: None, name_key: nk, salt, dirty: BTreeMap::new(), dirty_bytes: 0, info_dirty: false });
        }
        Ok(self.heads.get_mut(&ds).unwrap())
    }

    /// Carica la chiave di un dataset cifrato (e dei suoi snapshot e cloni, che la condividono).
    pub fn load_key(&mut self, ds: DsId, pass: &[u8]) -> Result<(), Error> {
        let info = self.infos.get(&ds).ok_or(Error::NotFound)?.clone();
        let c = info.crypt.clone().ok_or(Error::Invalid)?;
        let wk = crypto::passphrase_key(pass, &c.kdf_salt, c.cost);
        let master = crypto::unwrap(&wk, &c.wrapped, &c.tag)?;
        let gen = self.gc_gen;
        let ndevs = self.io.ndevs();
        self.head(ds)?;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        if h.tree.is_some() {
            return Ok(());
        }
        let keys = Keys::from_master(&master);
        let salt = Self::seal_salt(&master, &h.info.salt);
        h.name_key = name_key(&salt);
        h.salt = Some(salt);
        h.tree = Some(Tree::open(h.info.root.ok_or(Error::Corrupt)?, ds_cfg(&h.info.props, Some(keys.clone()), ndevs)));
        h.keys = Some(keys);
        // Tabella di deduplica scritta prima dell'ultimo GC: forse punta a blocchi riusati.
        if h.info.dedup_gen != gen && h.info.kind == DsKind::Fs {
            let t = h.tree.as_mut().unwrap();
            for (k, _) in t.range(io, Key::new(0, K_DEDUP, 0), Key::new(0, K_DEDUP, u64::MAX))? {
                t.remove(io, &k)?;
            }
            h.info.dedup_gen = gen;
            h.info_dirty = true;
        }
        Ok(())
    }

    /// Dimentica la chiave (dopo aver scritto i dati in sospeso).
    pub fn unload_key(&mut self, ds: DsId) -> Result<(), Error> {
        self.sync()?;
        if self.infos.get(&ds).ok_or(Error::NotFound)?.crypt.is_none() {
            return Err(Error::Invalid);
        }
        self.heads.remove(&ds);
        Ok(())
    }

    /// Cambia passphrase: si riavvolge solo la chiave, i dati non si riscrivono.
    pub fn change_key(&mut self, ds: DsId, old: &[u8], new: &[u8]) -> Result<(), Error> {
        let info = self.infos.get(&ds).ok_or(Error::NotFound)?.clone();
        let c = info.crypt.clone().ok_or(Error::Invalid)?;
        let master = crypto::unwrap(&crypto::passphrase_key(old, &c.kdf_salt, c.cost), &c.wrapped, &c.tag)?;
        let kdf_salt = self.rng.bytes::<16>();
        let (wrapped, tag) = crypto::wrap(&crypto::passphrase_key(new, &kdf_salt, c.cost), &master);
        let nc = CryptInfo { kdf_salt, cost: c.cost, wrapped, tag };
        // Snapshot e cloni condividono la chiave: si aggiornano tutti quelli che la usano.
        let family: Vec<DsId> = self.infos.values().filter(|i| i.crypt.as_ref().map(|x| x.wrapped == c.wrapped && x.tag == c.tag).unwrap_or(false)).map(|i| i.id).collect();
        for id in family {
            self.infos.get_mut(&id).unwrap().crypt = Some(nc.clone());
            if let Some(h) = self.heads.get_mut(&id) {
                h.info.crypt = Some(nc.clone());
                h.info_dirty = true;
            } else {
                let i = self.infos[&id].clone();
                self.meta.insert(&mut self.io, Key::new(id, M_DS, 0), i.enc())?;
            }
        }
        Ok(())
    }

    // ================= transazioni =================

    /// Chiude la transazione: tutto ciò che è stato fatto finora diventa persistente in modo
    /// atomico (o tutto o niente) con un solo superblocco.
    pub fn sync(&mut self) -> Result<(), Error> {
        let ids: Vec<DsId> = self.heads.keys().copied().collect();
        for id in ids {
            self.flush_head(id)?;
        }
        let rec = {
            let mut w = W::new();
            w.u8(VAL_RAW).u64(self.next_ds).u64(self.gc_gen);
            w.0
        };
        if self.meta.get(&mut self.io, &Key::new(0, M_POOL, 0))?.as_deref() != Some(&rec[..]) {
            self.meta.insert(&mut self.io, Key::new(0, M_POOL, 0), rec)?;
        }
        for p in core::mem::take(&mut self.meta.drops) {
            self.io.free(&p);
        }
        let root = self.meta.commit(&mut self.io)?;
        self.io.commit(&root)?;
        Ok(())
    }

    fn flush_head(&mut self, id: DsId) -> Result<(), Error> {
        let h = self.heads.get_mut(&id).unwrap();
        if h.tree.is_none() {
            return Ok(());
        }
        let recs = core::mem::take(&mut h.dirty);
        h.dirty_bytes = 0;
        for ((ino, rec), buf) in recs {
            self.flush_record(id, ino, rec, buf)?;
        }
        self.process_drops(id)?;
        let h = self.heads.get_mut(&id).unwrap();
        let t = h.tree.as_mut().unwrap();
        if t.is_dirty() || h.info.root.is_none() {
            let root = t.commit(&mut self.io)?;
            h.info.root = Some(root);
            h.info_dirty = true;
        }
        if h.info_dirty {
            h.info_dirty = false;
            let v = h.info.enc();
            self.infos.insert(id, h.info.clone());
            self.meta.insert(&mut self.io, Key::new(id, M_DS, 0), v)?;
        }
        Ok(())
    }

    /// Decide il destino dei blocchi abbandonati dall'albero di un dataset.
    fn process_drops(&mut self, id: DsId) -> Result<(), Error> {
        loop {
            let h = self.heads.get_mut(&id).unwrap();
            let prev = h.info.prev_snap;
            let t = h.tree.as_mut().unwrap();
            let drops = core::mem::take(&mut t.drops);
            if drops.is_empty() {
                return Ok(());
            }
            for p in drops {
                if p.kind == KIND_DATA {
                    let rk = Key::new(0, K_REFCNT, p.id());
                    if let Some(v) = t.get(&mut self.io, &rk)? {
                        let n = val_u64(&v)?;
                        if n > 2 {
                            t.insert(&mut self.io, rk, u64_val(n - 1))?;
                        } else {
                            t.remove(&mut self.io, &rk)?;
                        }
                        continue;
                    }
                    let dk = Key::new(0, K_DEDUP, u64::from_le_bytes(p.sum[..8].try_into().unwrap()));
                    if let Some(v) = t.get(&mut self.io, &dk)? {
                        if dec_raw_ptr(&v).map(|q| q.id() == p.id()).unwrap_or(true) {
                            t.remove(&mut self.io, &dk)?;
                        }
                    }
                }
                if p.birth > prev {
                    self.io.free(&p);
                }
                // Altrimenti il blocco appartiene anche a uno snapshot: lo recupera il GC.
            }
        }
    }

    fn maybe_sync(&mut self) -> Result<(), Error> {
        let total: usize = self.heads.values().map(|h| h.dirty_bytes).sum();
        if total > DIRTY_MAX {
            self.sync()?;
        }
        Ok(())
    }

    // ================= file e cartelle =================

    fn stat_in(io: &mut Io, h: &mut Head, ino: Ino) -> Result<Stat, Error> {
        let v = h.t()?.get(io, &Key::new(ino, K_INODE, 0))?.ok_or(Error::NotFound)?;
        Stat::dec(ino, &v)
    }

    fn put_stat(io: &mut Io, h: &mut Head, st: &Stat) -> Result<(), Error> {
        h.rw()?.insert(io, Key::new(st.ino, K_INODE, 0), st.enc())?;
        Ok(())
    }

    fn dir_lookup(io: &mut Io, h: &mut Head, dir: Ino, name: &str) -> Result<Option<(Ino, FileType)>, Error> {
        let hk = h.name_hash(name.as_bytes());
        let Some(v) = h.t()?.get(io, &Key::new(dir, K_DIRENT, hk))? else { return Ok(None) };
        Ok(dirents_dec(&v)?.into_iter().find(|e| e.0 == name).map(|e| (e.1, e.2)))
    }

    fn dir_add(io: &mut Io, h: &mut Head, dir: Ino, name: &str, ino: Ino, t: FileType) -> Result<(), Error> {
        let k = Key::new(dir, K_DIRENT, h.name_hash(name.as_bytes()));
        let tree = h.rw()?;
        let mut list = match tree.get(io, &k)? {
            Some(v) => dirents_dec(&v)?,
            None => Vec::new(),
        };
        if list.iter().any(|e| e.0 == name) {
            return Err(Error::Exists);
        }
        list.push((name.into(), ino, t));
        tree.insert(io, k, dirents_enc(&list))?;
        Ok(())
    }

    fn dir_remove(io: &mut Io, h: &mut Head, dir: Ino, name: &str) -> Result<(), Error> {
        let k = Key::new(dir, K_DIRENT, h.name_hash(name.as_bytes()));
        let tree = h.rw()?;
        let mut list = dirents_dec(&tree.get(io, &k)?.ok_or(Error::NotFound)?)?;
        let n = list.len();
        list.retain(|e| e.0 != name);
        if list.len() == n {
            return Err(Error::NotFound);
        }
        if list.is_empty() {
            tree.remove(io, &k)?;
        } else {
            tree.insert(io, k, dirents_enc(&list))?;
        }
        Ok(())
    }

    fn resolve(io: &mut Io, h: &mut Head, parts: &[&str]) -> Result<Ino, Error> {
        let mut cur = ROOT_INO;
        for p in parts {
            match Self::dir_lookup(io, h, cur, p)? {
                Some((ino, FileType::Dir)) => cur = ino,
                Some((ino, _)) if p == parts.last().unwrap() => cur = ino,
                Some(_) => return Err(Error::NotDir),
                None => return Err(Error::NotFound),
            }
        }
        Ok(cur)
    }

    /// Numero di inode del percorso (`/` è la radice).
    pub fn lookup(&mut self, ds: DsId, path: &str) -> Result<Ino, Error> {
        self.head(ds)?;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        Self::resolve(io, h, &split_path(path))
    }

    pub fn stat(&mut self, ds: DsId, ino: Ino) -> Result<Stat, Error> {
        self.head(ds)?;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let mut st = Self::stat_in(io, h, ino)?;
        // La taglia può essere cresciuta con scritture ancora in memoria: è già nell'inode.
        st.ino = ino;
        Ok(st)
    }

    fn make(&mut self, ds: DsId, path: &str, t: FileType, mode: u16) -> Result<Ino, Error> {
        let (parts, name) = parent_and_name(path)?;
        let now = self.now;
        let txg = self.io.txg;
        self.head(ds)?;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        h.rw()?;
        let dir = Self::resolve(io, h, &parts)?;
        let mut dst = Self::stat_in(io, h, dir)?;
        if dst.ftype != FileType::Dir {
            return Err(Error::NotDir);
        }
        if Self::dir_lookup(io, h, dir, name)?.is_some() {
            return Err(Error::Exists);
        }
        let sk = Key::new(0, K_SUPER, 0);
        let ino = val_u64(&h.t()?.get(io, &sk)?.ok_or(Error::Corrupt)?)?;
        h.rw()?.insert(io, sk, u64_val(ino + 1))?;
        let nlink = if t == FileType::Dir { 2 } else { 1 };
        let st = Stat { ino, ftype: t, mode, uid: 0, gid: 0, nlink, size: 0, mtime: now, ctime: now, crtime: now, gen: txg, parent: dir };
        Self::put_stat(io, h, &st)?;
        Self::dir_add(io, h, dir, name, ino, t)?;
        if t == FileType::Dir {
            dst.nlink += 1;
        }
        dst.mtime = now;
        dst.ctime = now;
        Self::put_stat(io, h, &dst)?;
        Ok(ino)
    }

    pub fn mkdir(&mut self, ds: DsId, path: &str) -> Result<Ino, Error> {
        self.make(ds, path, FileType::Dir, 0o755)
    }

    /// Crea le cartelle mancanti lungo il percorso.
    pub fn mkdir_all(&mut self, ds: DsId, path: &str) -> Result<Ino, Error> {
        let parts = split_path(path);
        let mut cur = String::new();
        let mut ino = ROOT_INO;
        for p in parts {
            cur.push('/');
            cur.push_str(p);
            ino = match self.lookup(ds, &cur) {
                Ok(i) => i,
                Err(Error::NotFound) => self.mkdir(ds, &cur)?,
                Err(e) => return Err(e),
            };
        }
        Ok(ino)
    }

    pub fn create(&mut self, ds: DsId, path: &str) -> Result<Ino, Error> {
        self.make(ds, path, FileType::File, 0o644)
    }

    pub fn symlink(&mut self, ds: DsId, path: &str, target: &str) -> Result<Ino, Error> {
        let ino = self.make(ds, path, FileType::Symlink, 0o777)?;
        self.write(ds, ino, 0, target.as_bytes())?;
        Ok(ino)
    }

    pub fn readlink(&mut self, ds: DsId, path: &str) -> Result<String, Error> {
        let ino = self.lookup(ds, path)?;
        if self.stat(ds, ino)?.ftype != FileType::Symlink {
            return Err(Error::Invalid);
        }
        String::from_utf8(self.read(ds, ino, 0, usize::MAX)?).map_err(|_| Error::Corrupt)
    }

    /// Nuovo nome per un file esistente (hard link).
    pub fn link(&mut self, ds: DsId, existing: &str, new: &str) -> Result<(), Error> {
        let ino = self.lookup(ds, existing)?;
        let (parts, name) = parent_and_name(new)?;
        let Pool { io, heads, now, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let mut st = Self::stat_in(io, h, ino)?;
        if st.ftype == FileType::Dir {
            return Err(Error::IsDir);
        }
        let dir = Self::resolve(io, h, &parts)?;
        Self::dir_add(io, h, dir, name, ino, st.ftype)?;
        st.nlink += 1;
        st.ctime = *now;
        Self::put_stat(io, h, &st)
    }

    pub fn readdir(&mut self, ds: DsId, path: &str) -> Result<Vec<DirEntry>, Error> {
        let dir = self.lookup(ds, path)?;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        if Self::stat_in(io, h, dir)?.ftype != FileType::Dir {
            return Err(Error::NotDir);
        }
        let mut out = Vec::new();
        for (_, v) in h.t()?.range(io, Key::new(dir, K_DIRENT, 0), Key::new(dir, K_DIRENT + 1, 0))? {
            for (name, ino, ftype) in dirents_dec(&v)? {
                out.push(DirEntry { name, ino, ftype });
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    /// Elimina l'inode e tutto ciò che gli appartiene (record, attributi).
    fn destroy_inode(io: &mut Io, h: &mut Head, ino: Ino) -> Result<(), Error> {
        let t = h.rw()?;
        for kind in [K_EXTENT, K_XATTR, K_INODE] {
            for (k, _) in t.range(io, Key::new(ino, kind, 0), Key::new(ino, kind, u64::MAX))? {
                t.remove(io, &k)?;
            }
            t.remove(io, &Key::new(ino, kind, u64::MAX))?;
        }
        let keys: Vec<(Ino, u64)> = h.dirty.range((ino, 0)..=(ino, u64::MAX)).map(|(k, _)| *k).collect();
        for k in keys {
            if let Some(b) = h.dirty.remove(&k) {
                h.dirty_bytes -= b.len();
            }
        }
        Ok(())
    }

    fn unlink_at(io: &mut Io, h: &mut Head, dir: Ino, name: &str, now: i64, allow_dir: bool) -> Result<(), Error> {
        let (ino, t) = Self::dir_lookup(io, h, dir, name)?.ok_or(Error::NotFound)?;
        let mut st = Self::stat_in(io, h, ino)?;
        let mut dst = Self::stat_in(io, h, dir)?;
        if t == FileType::Dir {
            if !allow_dir {
                return Err(Error::IsDir);
            }
            if !h.t()?.range(io, Key::new(ino, K_DIRENT, 0), Key::new(ino, K_DIRENT + 1, 0))?.is_empty() {
                return Err(Error::NotEmpty);
            }
            Self::dir_remove(io, h, dir, name)?;
            Self::destroy_inode(io, h, ino)?;
            dst.nlink -= 1;
        } else {
            Self::dir_remove(io, h, dir, name)?;
            st.nlink -= 1;
            if st.nlink == 0 {
                Self::destroy_inode(io, h, ino)?;
            } else {
                st.ctime = now;
                Self::put_stat(io, h, &st)?;
            }
        }
        dst.mtime = now;
        dst.ctime = now;
        Self::put_stat(io, h, &dst)
    }

    pub fn unlink(&mut self, ds: DsId, path: &str) -> Result<(), Error> {
        let (parts, name) = parent_and_name(path)?;
        self.head(ds)?;
        let Pool { io, heads, now, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let dir = Self::resolve(io, h, &parts)?;
        Self::unlink_at(io, h, dir, name, *now, false)
    }

    pub fn rmdir(&mut self, ds: DsId, path: &str) -> Result<(), Error> {
        let (parts, name) = parent_and_name(path)?;
        self.head(ds)?;
        let Pool { io, heads, now, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let dir = Self::resolve(io, h, &parts)?;
        if Self::dir_lookup(io, h, dir, name)?.map(|x| x.1) != Some(FileType::Dir) {
            return Err(Error::NotDir);
        }
        Self::unlink_at(io, h, dir, name, *now, true)
    }

    /// Rinomina atomica (anche tra cartelle). Se la destinazione esiste viene sostituita
    /// (una cartella solo se vuota). Una cartella non può finire dentro sé stessa.
    pub fn rename(&mut self, ds: DsId, from: &str, to: &str) -> Result<(), Error> {
        let (fp, fname) = parent_and_name(from)?;
        let (tp, tname) = parent_and_name(to)?;
        self.head(ds)?;
        let Pool { io, heads, now, .. } = self;
        let now = *now;
        let h = heads.get_mut(&ds).unwrap();
        h.rw()?;
        let fdir = Self::resolve(io, h, &fp)?;
        let tdir = Self::resolve(io, h, &tp)?;
        if Self::stat_in(io, h, tdir)?.ftype != FileType::Dir {
            return Err(Error::NotDir);
        }
        let (ino, t) = Self::dir_lookup(io, h, fdir, fname)?.ok_or(Error::NotFound)?;
        if fdir == tdir && fname == tname {
            return Ok(());
        }
        if t == FileType::Dir {
            // Risale da tdir alla radice: se incontra ino, è un ciclo.
            let mut cur = tdir;
            loop {
                if cur == ino {
                    return Err(Error::Loop);
                }
                if cur == ROOT_INO {
                    break;
                }
                cur = Self::stat_in(io, h, cur)?.parent;
            }
        }
        if let Some((dino, dt)) = Self::dir_lookup(io, h, tdir, tname)? {
            if dino == ino {
                return Ok(());
            }
            match (t == FileType::Dir, dt == FileType::Dir) {
                (true, false) => return Err(Error::NotDir),
                (false, true) => return Err(Error::IsDir),
                _ => {}
            }
            Self::unlink_at(io, h, tdir, tname, now, true)?;
        }
        Self::dir_remove(io, h, fdir, fname)?;
        Self::dir_add(io, h, tdir, tname, ino, t)?;
        let mut st = Self::stat_in(io, h, ino)?;
        st.ctime = now;
        if t == FileType::Dir && fdir != tdir {
            st.parent = tdir;
            let mut a = Self::stat_in(io, h, fdir)?;
            a.nlink -= 1;
            Self::put_stat(io, h, &a)?;
            let mut b = Self::stat_in(io, h, tdir)?;
            b.nlink += 1;
            Self::put_stat(io, h, &b)?;
        }
        Self::put_stat(io, h, &st)?;
        for d in [fdir, tdir] {
            let mut s = Self::stat_in(io, h, d)?;
            s.mtime = now;
            s.ctime = now;
            Self::put_stat(io, h, &s)?;
        }
        Ok(())
    }

    pub fn chmod(&mut self, ds: DsId, path: &str, mode: u16, uid: u32, gid: u32) -> Result<(), Error> {
        let ino = self.lookup(ds, path)?;
        let Pool { io, heads, now, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let mut st = Self::stat_in(io, h, ino)?;
        st.mode = mode & 0o7777;
        st.uid = uid;
        st.gid = gid;
        st.ctime = *now;
        Self::put_stat(io, h, &st)
    }

    // ================= attributi estesi =================

    pub fn set_xattr(&mut self, ds: DsId, path: &str, name: &str, value: &[u8]) -> Result<(), Error> {
        if name.is_empty() || name.len() > NAME_MAX || value.len() > 2048 {
            return Err(Error::TooBig);
        }
        let ino = self.lookup(ds, path)?;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let k = Key::new(ino, K_XATTR, h.name_hash(name.as_bytes()));
        let t = h.rw()?;
        let mut list = Self::xattrs_dec(t.get(io, &k)?)?;
        list.retain(|(n, _)| n != name);
        list.push((name.into(), value.to_vec()));
        t.insert(io, k, Self::xattrs_enc(&list))?;
        Ok(())
    }

    pub fn get_xattr(&mut self, ds: DsId, path: &str, name: &str) -> Result<Vec<u8>, Error> {
        let ino = self.lookup(ds, path)?;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let k = Key::new(ino, K_XATTR, h.name_hash(name.as_bytes()));
        let list = Self::xattrs_dec(h.t()?.get(io, &k)?)?;
        list.into_iter().find(|(n, _)| n == name).map(|x| x.1).ok_or(Error::NotFound)
    }

    pub fn list_xattr(&mut self, ds: DsId, path: &str) -> Result<Vec<String>, Error> {
        let ino = self.lookup(ds, path)?;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let mut out = Vec::new();
        for (_, v) in h.t()?.range(io, Key::new(ino, K_XATTR, 0), Key::new(ino, K_XATTR + 1, 0))? {
            out.extend(Self::xattrs_dec(Some(v))?.into_iter().map(|x| x.0));
        }
        out.sort();
        Ok(out)
    }

    pub fn remove_xattr(&mut self, ds: DsId, path: &str, name: &str) -> Result<(), Error> {
        let ino = self.lookup(ds, path)?;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let k = Key::new(ino, K_XATTR, h.name_hash(name.as_bytes()));
        let t = h.rw()?;
        let mut list = Self::xattrs_dec(t.get(io, &k)?)?;
        let n = list.len();
        list.retain(|(x, _)| x != name);
        if list.len() == n {
            return Err(Error::NotFound);
        }
        if list.is_empty() {
            t.remove(io, &k)?;
        } else {
            t.insert(io, k, Self::xattrs_enc(&list))?;
        }
        Ok(())
    }

    fn xattrs_dec(v: Option<Vec<u8>>) -> Result<Vec<(String, Vec<u8>)>, Error> {
        let Some(v) = v else { return Ok(Vec::new()) };
        let mut r = R::new(&v[1..]);
        let mut out = Vec::new();
        while r.left() > 0 {
            let n = String::from_utf8(r.blob()?.to_vec()).map_err(|_| Error::Corrupt)?;
            out.push((n, r.blob()?.to_vec()));
        }
        Ok(out)
    }

    fn xattrs_enc(l: &[(String, Vec<u8>)]) -> Vec<u8> {
        let mut w = W::new();
        w.u8(VAL_RAW);
        for (n, v) in l {
            w.blob(n.as_bytes()).blob(v);
        }
        w.0
    }

    // ================= contenuto dei file =================

    /// Contenuto di un record come è oggi (buffer sporco, inline, blocco o buco).
    fn load_record(io: &mut Io, h: &mut Head, ino: Ino, rec: u64) -> Result<Vec<u8>, Error> {
        if let Some(b) = h.dirty.get(&(ino, rec)) {
            return Ok(b.clone());
        }
        let keys = h.keys.clone();
        match h.t()?.get(io, &Key::new(ino, K_EXTENT, rec))? {
            None => Ok(Vec::new()),
            Some(v) => match val_ptr(&v) {
                Some(p) => io.read(&p, keys.as_ref()),
                None => Ok(v[1..].to_vec()),
            },
        }
    }

    pub fn write(&mut self, ds: DsId, ino: Ino, off: u64, data: &[u8]) -> Result<usize, Error> {
        self.head(ds)?;
        {
            let Pool { io, heads, now, .. } = self;
            let h = heads.get_mut(&ds).unwrap();
            h.rw()?;
            let mut st = Self::stat_in(io, h, ino)?;
            if st.ftype == FileType::Dir {
                return Err(Error::IsDir);
            }
            let mut pos = 0usize;
            while pos < data.len() {
                let abs = off + pos as u64;
                let rec = abs / REC as u64;
                let ro = (abs % REC as u64) as usize;
                let n = (REC - ro).min(data.len() - pos);
                let mut buf = Self::load_record(io, h, ino, rec)?;
                let before = buf.len();
                if buf.len() < ro + n {
                    buf.resize(ro + n, 0);
                }
                buf[ro..ro + n].copy_from_slice(&data[pos..pos + n]);
                h.dirty_bytes += buf.len().saturating_sub(before);
                if !h.dirty.contains_key(&(ino, rec)) {
                    h.dirty_bytes += before;
                }
                h.dirty.insert((ino, rec), buf);
                pos += n;
            }
            let end = off + data.len() as u64;
            if end > st.size {
                st.size = end;
            }
            st.mtime = *now;
            st.ctime = *now;
            Self::put_stat(io, h, &st)?;
        }
        self.maybe_sync()?;
        Ok(data.len())
    }

    pub fn read(&mut self, ds: DsId, ino: Ino, off: u64, len: usize) -> Result<Vec<u8>, Error> {
        self.head(ds)?;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let st = Self::stat_in(io, h, ino)?;
        if st.ftype == FileType::Dir {
            return Err(Error::IsDir);
        }
        if off >= st.size {
            return Ok(Vec::new());
        }
        let end = st.size.min(off.saturating_add(len as u64));
        let mut out = Vec::with_capacity((end - off) as usize);
        let mut abs = off;
        while abs < end {
            let rec = abs / REC as u64;
            let ro = (abs % REC as u64) as usize;
            let n = ((REC - ro) as u64).min(end - abs) as usize;
            let buf = Self::load_record(io, h, ino, rec)?;
            for i in ro..ro + n {
                out.push(*buf.get(i).unwrap_or(&0));
            }
            abs += n as u64;
        }
        Ok(out)
    }

    pub fn truncate(&mut self, ds: DsId, ino: Ino, size: u64) -> Result<(), Error> {
        self.head(ds)?;
        let Pool { io, heads, now, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let mut st = Self::stat_in(io, h, ino)?;
        if st.ftype == FileType::Dir {
            return Err(Error::IsDir);
        }
        if size < st.size {
            let keep = (size + REC as u64 - 1) / REC as u64;
            let t = h.rw()?;
            for (k, _) in t.range(io, Key::new(ino, K_EXTENT, keep), Key::new(ino, K_EXTENT, u64::MAX))? {
                t.remove(io, &k)?;
            }
            let gone: Vec<(Ino, u64)> = h.dirty.range((ino, keep)..=(ino, u64::MAX)).map(|(k, _)| *k).collect();
            for k in gone {
                let b = h.dirty.remove(&k).unwrap();
                h.dirty_bytes -= b.len();
            }
            let tail = (size % REC as u64) as usize;
            if tail != 0 {
                let rec = size / REC as u64;
                let mut buf = Self::load_record(io, h, ino, rec)?;
                if buf.len() > tail {
                    if !h.dirty.contains_key(&(ino, rec)) {
                        h.dirty_bytes += tail;
                    } else {
                        h.dirty_bytes -= buf.len() - tail;
                    }
                    buf.truncate(tail);
                    h.dirty.insert((ino, rec), buf);
                }
            }
        }
        st.size = size;
        st.mtime = *now;
        st.ctime = *now;
        Self::put_stat(io, h, &st)
    }

    /// Scrive un record sporco nell'albero: buco se tutto zero, inline se piccolo, altrimenti
    /// blocco (riusando un blocco identico se la deduplica è attiva).
    fn flush_record(&mut self, ds: DsId, ino: Ino, rec: u64, mut buf: Vec<u8>) -> Result<(), Error> {
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let k = Key::new(ino, K_EXTENT, rec);
        let Ok(st) = Self::stat_in(io, h, ino) else { return Ok(()) };
        let start = rec * REC as u64;
        if start >= st.size {
            h.t()?.remove(io, &k)?;
            return Ok(());
        }
        let len = ((st.size - start) as usize).min(REC);
        buf.resize(len, 0);
        while buf.last() == Some(&0) {
            buf.pop();
        }
        if buf.is_empty() {
            // Record di soli zeri: buco, nessuno spazio (come lo "zero elimination" di ZFS).
            h.t()?.remove(io, &k)?;
            return Ok(());
        }
        if rec == 0 && st.size as usize <= INLINE_MAX {
            h.t()?.insert(io, k, raw_val(&buf))?;
            return Ok(());
        }
        let props = h.info.props;
        let keys = h.keys.clone();
        let pr = io.prepare(&buf, 0, KIND_DATA, 0, keys.as_ref(), props.compress);
        if props.dedup {
            let dk = Key::new(0, K_DEDUP, u64::from_le_bytes(pr.ptr.sum[..8].try_into().unwrap()));
            if let Some(v) = h.t()?.get(io, &dk)? {
                let q = dec_raw_ptr(&v)?;
                // Verifica byte per byte: niente fiducia cieca nell'impronta.
                if q.sum == pr.ptr.sum && q.lsize == pr.ptr.lsize && q.copies >= props.copies {
                    if let Ok(stored) = io.read_stored(&q) {
                        if stored[..q.csize as usize] == pr.stored[..] {
                            let t = h.t()?;
                            let old = t.get(io, &k)?;
                            if old.as_deref().and_then(val_ptr).map(|o| o.id()) != Some(q.id()) {
                                Self::add_ref(io, t, &q)?;
                                t.insert(io, k, ptr_val(&q, &[]))?;
                            }
                            return Ok(());
                        }
                    }
                }
            }
            let p = io.place(pr, props.copies)?;
            let t = h.t()?;
            t.insert(io, dk, raw_ptr(&p))?;
            t.insert(io, k, ptr_val(&p, &[]))?;
            return Ok(());
        }
        let p = io.place(pr, props.copies)?;
        h.t()?.insert(io, k, ptr_val(&p, &[]))?;
        Ok(())
    }

    fn add_ref(io: &mut Io, t: &mut Tree, p: &BlockPtr) -> Result<(), Error> {
        let rk = Key::new(0, K_REFCNT, p.id());
        let n = match t.get(io, &rk)? {
            Some(v) => val_u64(&v)?,
            None => 1,
        };
        t.insert(io, rk, u64_val(n + 1))?;
        Ok(())
    }

    /// Copia istantanea di un file (reflink): i blocchi sono condivisi, nessun dato copiato.
    /// Una scrittura successiva su una delle due copie alloca blocchi nuovi solo per sé.
    pub fn clone_file(&mut self, ds: DsId, src: &str, dst: &str) -> Result<Ino, Error> {
        let sino = self.lookup(ds, src)?;
        self.flush_head(ds)?;
        let dino = match self.lookup(ds, dst) {
            Ok(i) => i,
            Err(Error::NotFound) => self.create(ds, dst)?,
            Err(e) => return Err(e),
        };
        self.truncate(ds, dino, 0)?;
        self.flush_head(ds)?;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let sst = Self::stat_in(io, h, sino)?;
        if sst.ftype != FileType::File {
            return Err(Error::Invalid);
        }
        let t = h.rw()?;
        for (k, v) in t.range(io, Key::new(sino, K_EXTENT, 0), Key::new(sino, K_EXTENT, u64::MAX))? {
            if let Some(p) = val_ptr(&v) {
                Self::add_ref(io, t, &p)?;
            }
            t.insert(io, Key::new(dino, K_EXTENT, k.off), v)?;
        }
        let mut dstt = Self::stat_in(io, h, dino)?;
        dstt.size = sst.size;
        Self::put_stat(io, h, &dstt)?;
        Ok(dino)
    }

    // ---------- comodità per percorso ----------

    /// Crea o sostituisce un file con `data`.
    pub fn write_file(&mut self, ds: DsId, path: &str, data: &[u8]) -> Result<Ino, Error> {
        let ino = match self.lookup(ds, path) {
            Ok(i) => {
                self.truncate(ds, i, 0)?;
                i
            }
            Err(Error::NotFound) => self.create(ds, path)?,
            Err(e) => return Err(e),
        };
        self.write(ds, ino, 0, data)?;
        Ok(ino)
    }

    pub fn read_file(&mut self, ds: DsId, path: &str) -> Result<Vec<u8>, Error> {
        let ino = self.lookup(ds, path)?;
        self.read(ds, ino, 0, usize::MAX)
    }

    // ================= snapshot, cloni, rollback =================

    /// Snapshot istantaneo e di sola lettura: costa un record nell'albero meta, nessun dato.
    pub fn snapshot(&mut self, ds: DsId, name: &str) -> Result<DsId, Error> {
        let info = self.infos.get(&ds).ok_or(Error::NotFound)?.clone();
        if info.kind != DsKind::Fs {
            return Err(Error::Invalid);
        }
        check_name(name)?;
        let full = alloc::format!("{}@{}", info.name, name);
        if self.find(&full).is_some() {
            return Err(Error::Exists);
        }
        self.sync()?;
        let committed = self.io.txg - 1;
        let src = self.infos[&ds].clone();
        let id = self.new_ds_id();
        let snap = DsInfo { id, name: full, kind: DsKind::Snapshot, origin: ds, created_txg: committed, guid: self.rng.bytes(), ..src };
        self.infos.insert(id, snap.clone());
        self.meta.insert(&mut self.io, Key::new(id, M_DS, 0), snap.enc())?;
        let h = self.head(ds)?;
        h.info.prev_snap = committed;
        h.info_dirty = true;
        self.sync()?;
        Ok(id)
    }

    /// File system scrivibile che parte da uno snapshot e ne condivide i blocchi.
    pub fn clone_snapshot(&mut self, snap: DsId, name: &str) -> Result<DsId, Error> {
        let s = self.infos.get(&snap).ok_or(Error::NotFound)?.clone();
        if s.kind != DsKind::Snapshot {
            return Err(Error::Invalid);
        }
        if name.contains('@') || name.is_empty() {
            return Err(Error::BadName);
        }
        if self.find(name).is_some() {
            return Err(Error::Exists);
        }
        let id = self.new_ds_id();
        let c = DsInfo { id, name: name.into(), kind: DsKind::Fs, origin: snap, created_txg: self.io.txg, prev_snap: s.created_txg, guid: self.rng.bytes(), dedup_gen: self.gc_gen, ..s };
        self.infos.insert(id, c.clone());
        self.meta.insert(&mut self.io, Key::new(id, M_DS, 0), c.enc())?;
        // La chiave caricata dello snapshot vale anche per il clone.
        if let Some(h) = self.heads.get(&snap) {
            if let Some(k) = h.keys.clone() {
                let nk = h.name_key;
                let salt = h.salt;
                let cfg = ds_cfg(&c.props, Some(k.clone()), self.io.ndevs());
                self.heads.insert(id, Head { info: c, tree: Some(Tree::open(s.root.unwrap(), cfg)), keys: Some(k), name_key: nk, salt, dirty: BTreeMap::new(), dirty_bytes: 0, info_dirty: false });
            }
        }
        self.sync()?;
        Ok(id)
    }

    pub fn snapshots_of(&self, ds: DsId) -> Vec<DsId> {
        self.infos.values().filter(|i| i.kind == DsKind::Snapshot && i.origin == ds).map(|i| i.id).collect()
    }

    /// Riporta il file system allo stato dello snapshot. Gli snapshot successivi restano.
    pub fn rollback(&mut self, ds: DsId, snap: DsId) -> Result<(), Error> {
        let s = self.infos.get(&snap).ok_or(Error::NotFound)?.clone();
        if s.kind != DsKind::Snapshot || s.origin != ds {
            return Err(Error::Invalid);
        }
        self.sync()?;
        let mut info = self.infos[&ds].clone();
        info.root = s.root;
        let keys = self.heads.get(&ds).and_then(|h| h.keys.clone());
        let nk = self.heads.get(&ds).map(|h| h.name_key).unwrap_or(name_key(&info.salt));
        let salt = self.heads.get(&ds).and_then(|h| h.salt);
        let locked = info.crypt.is_some() && keys.is_none();
        let cfg = ds_cfg(&info.props, keys.clone(), self.io.ndevs());
        let tree = if locked { None } else { Some(Tree::open(info.root.unwrap(), cfg)) };
        self.heads.insert(ds, Head { info: info.clone(), tree, keys, name_key: nk, salt, dirty: BTreeMap::new(), dirty_bytes: 0, info_dirty: true });
        self.infos.insert(ds, info);
        self.sync()?;
        self.gc()?;
        Ok(())
    }

    /// Elimina un file system (senza snapshot) o uno snapshot (senza cloni). Lo spazio torna
    /// libero con il GC.
    pub fn destroy(&mut self, ds: DsId) -> Result<(), Error> {
        let info = self.infos.get(&ds).ok_or(Error::NotFound)?.clone();
        if self.infos.values().any(|i| i.origin == ds && i.id != ds) {
            return Err(Error::Busy);
        }
        self.sync()?;
        self.heads.remove(&ds);
        self.infos.remove(&ds);
        self.meta.remove(&mut self.io, &Key::new(ds, M_DS, 0))?;
        if info.kind == DsKind::Snapshot {
            // Il file system torna a possedere i blocchi nati dopo lo snapshot precedente.
            let fs = info.origin;
            let prev = self.infos.values().filter(|i| i.kind == DsKind::Snapshot && i.origin == fs).map(|i| i.created_txg).max().unwrap_or(0);
            let clone_base = self.infos.get(&fs).and_then(|f| self.infos.get(&f.origin)).map(|o| o.created_txg).unwrap_or(0);
            if self.infos.contains_key(&fs) {
                let h = self.head(fs)?;
                h.info.prev_snap = prev.max(clone_base);
                h.info_dirty = true;
            }
        }
        self.sync()?;
        self.gc()
    }

    // ================= GC, scrub, verifica =================

    /// Marca i blocchi raggiungibili da tutte le radici (una bitmap per dispositivo).
    /// I sottoalberi condivisi tra snapshot e cloni si visitano una volta sola.
    fn mark(&mut self) -> Result<Vec<Bitmap>, Error> {
        let mut marks: Vec<Bitmap> = self.io.devs.iter().map(|d| Bitmap::new(d.blocks)).collect();
        let mut roots = Vec::new();
        if let Some(p) = self.meta_root() {
            roots.push(p);
        }
        roots.extend(self.infos.values().filter_map(|i| i.root));
        for r in roots {
            let mut f = |p: &BlockPtr| {
                let d0 = p.dvas[0];
                if (d0.dev as usize) < marks.len() && d0.addr < marks[d0.dev as usize].0.len() as u64 * 64 && marks[d0.dev as usize].get(d0.addr) {
                    return false;
                }
                for d in p.dvas() {
                    if let Some(m) = marks.get_mut(d.dev as usize) {
                        for i in d.addr..d.addr + p.psize as u64 {
                            if i < m.0.len() as u64 * 64 {
                                m.set(i, true);
                            }
                        }
                    }
                }
                true
            };
            btree::walk(&mut self.io, &r, &mut f)?;
        }
        for (d, m) in marks.iter_mut().enumerate() {
            for a in self.io.spacemap_blocks(d) {
                m.set(a, true);
            }
        }
        Ok(marks)
    }

    fn meta_root(&mut self) -> Option<BlockPtr> {
        self.meta.commit(&mut self.io).ok()
    }

    /// Raccolta dello spazio: libera i blocchi che nessuna radice raggiunge più (dopo la
    /// distruzione di snapshot o un rollback) e pulisce le tabelle di deduplica e reflink.
    pub fn gc(&mut self) -> Result<(), Error> {
        self.sync()?;
        let marks = self.mark()?;
        let mut freed = 0u64;
        for d in 0..self.io.ndevs() {
            if self.io.devs[d].dev.is_none() {
                continue;
            }
            for a in self.io.used_blocks(d) {
                if !marks[d].get(a) {
                    self.io.free_raw(d as u8, a, 1, 0);
                    freed += 1;
                }
            }
        }
        self.gc_gen += 1;
        let gen = self.gc_gen;
        let ids: Vec<DsId> = self.heads.keys().copied().collect();
        for id in ids {
            let Pool { io, heads, .. } = self;
            let h = heads.get_mut(&id).unwrap();
            if h.info.kind != DsKind::Fs || h.tree.is_none() {
                continue;
            }
            let t = h.tree.as_mut().unwrap();
            for kind in [K_DEDUP, K_REFCNT] {
                for (k, v) in t.range(io, Key::new(0, kind, 0), Key::new(0, kind, u64::MAX))? {
                    let alive = if kind == K_DEDUP {
                        dec_raw_ptr(&v).map(|p| marks.get(p.dvas[0].dev as usize).map(|m| m.get(p.dvas[0].addr)).unwrap_or(false)).unwrap_or(false)
                    } else {
                        let dev = (k.off >> 56) as usize;
                        let a = k.off & ((1 << 56) - 1);
                        marks.get(dev).map(|m| a < m.0.len() as u64 * 64 && m.get(a)).unwrap_or(false)
                    };
                    if !alive {
                        t.remove(io, &k)?;
                    }
                }
            }
            h.info.dedup_gen = gen;
            h.info_dirty = true;
        }
        let _ = freed;
        self.sync()
    }

    /// Legge e verifica ogni copia di ogni blocco raggiungibile; ripara le copie danneggiate
    /// da quelle sane. Funziona anche sui dataset cifrati senza chiave.
    pub fn scrub(&mut self) -> Result<ScrubReport, Error> {
        self.sync()?;
        let mut rep = ScrubReport::default();
        let mut seen: BTreeSet<u64> = BTreeSet::new();
        let mut roots = Vec::new();
        if let Some(p) = self.meta_root() {
            roots.push(p);
        }
        roots.extend(self.infos.values().filter_map(|i| i.root));
        for r in roots {
            // Prima si verifica e ripara il blocco, poi si scende: così si segue la copia sana.
            let mut stack = alloc::vec![r];
            while let Some(p) = stack.pop() {
                if !seen.insert(p.id()) {
                    continue;
                }
                rep.blocks += 1;
                let (fixed, lost) = self.io.scrub_block(&p);
                rep.repaired += fixed;
                if lost {
                    rep.lost += 1;
                    continue;
                }
                if p.kind == crate::ptr::KIND_NODE {
                    stack.extend(btree::children(&mut self.io, &p)?);
                }
            }
        }
        // Le space map hanno una copia sola ma sono derivabili: se rotte si ricostruiscono.
        let mut broken = Vec::new();
        for d in 0..self.io.ndevs() {
            if self.io.devs[d].dev.is_none() {
                continue;
            }
            let top = self.io.devs[d].top;
            if top.0 != 0 && self.io.load_spacemap_check(d, top).is_err() {
                broken.push(d);
            }
        }
        if !broken.is_empty() {
            self.rebuild_spacemaps(&broken)?;
            rep.repaired += broken.len() as u64;
        }
        self.sync()?;
        Ok(rep)
    }

    /// Verifica completa (fsck): allocazione coerente con la raggiungibilità e struttura
    /// logica dei dataset aperti (voci di cartella, inode, link).
    pub fn verify(&mut self) -> Result<VerifyReport, Error> {
        self.sync()?;
        let marks = self.mark()?;
        let mut rep = VerifyReport::default();
        let inflight = self.io.in_flight_frees();
        for d in 0..self.io.ndevs() {
            if self.io.devs[d].dev.is_none() {
                continue;
            }
            let s = &self.io.devs[d];
            for a in LABEL..s.blocks - LABEL {
                let m = marks[d].get(a);
                let u = s.is_used(a);
                if m {
                    rep.reachable += 1;
                }
                if m && !u {
                    rep.free_but_used += 1;
                }
                if u && !m {
                    let quarantined = inflight.get(&(d as u8)).map(|l| l.iter().any(|(x, n)| a >= *x && a < x + n)).unwrap_or(false);
                    if !quarantined {
                        rep.leaked += 1;
                    }
                }
            }
        }
        let ids: Vec<DsId> = self.infos.keys().copied().collect();
        for id in ids {
            if self.infos[&id].crypt.is_some() && self.heads.get(&id).map(|h| h.tree.is_none()).unwrap_or(true) {
                continue;
            }
            self.head(id)?;
            let Pool { io, heads, .. } = self;
            let h = heads.get_mut(&id).unwrap();
            let name = h.info.name.clone();
            let all = h.t()?.range(io, Key::MIN, Key::MAX)?;
            let mut inodes: BTreeMap<Ino, Stat> = BTreeMap::new();
            let mut links: BTreeMap<Ino, u32> = BTreeMap::new();
            let mut subdirs: BTreeMap<Ino, u32> = BTreeMap::new();
            for (k, v) in &all {
                if k.kind == K_INODE {
                    inodes.insert(k.obj, Stat::dec(k.obj, v)?);
                }
            }
            for (k, v) in &all {
                if k.kind == K_DIRENT {
                    for (n, ino, t) in dirents_dec(v)? {
                        if h.name_hash(n.as_bytes()) != k.off {
                            rep.errors.push(alloc::format!("{}: nome {} nel secchio sbagliato", name, n));
                        }
                        match inodes.get(&ino) {
                            None => rep.errors.push(alloc::format!("{}: voce {} senza inode {}", name, n, ino)),
                            Some(s) if s.ftype != t => rep.errors.push(alloc::format!("{}: tipo di {} diverso", name, n)),
                            _ => {}
                        }
                        *links.entry(ino).or_default() += 1;
                        if t == FileType::Dir {
                            *subdirs.entry(k.obj).or_default() += 1;
                        }
                    }
                }
                if (k.kind == K_EXTENT || k.kind == K_XATTR) && !inodes.contains_key(&k.obj) {
                    rep.errors.push(alloc::format!("{}: dati orfani dell'inode {}", name, k.obj));
                }
            }
            for (ino, s) in &inodes {
                let want = if s.ftype == FileType::Dir { 2 + subdirs.get(ino).copied().unwrap_or(0) } else { links.get(ino).copied().unwrap_or(0) };
                if s.nlink != want {
                    rep.errors.push(alloc::format!("{}: inode {} nlink {} invece di {}", name, ino, s.nlink, want));
                }
                if *ino != ROOT_INO && !links.contains_key(ino) {
                    rep.errors.push(alloc::format!("{}: inode {} irraggiungibile", name, ino));
                }
            }
        }
        Ok(rep)
    }

    // ================= dispositivi =================

    /// Sostituisce un disco (guasto o mancante) con uno nuovo, almeno grande uguale. Lo scrub
    /// successivo ricostruisce le copie sul disco nuovo (resilver) dagli altri.
    pub fn replace_device(&mut self, idx: usize, dev: Box<dyn BlockDevice>) -> Result<ScrubReport, Error> {
        let slot = self.io.devs.get(idx).ok_or(Error::Invalid)?;
        if dev.blocks() < slot.blocks {
            return Err(Error::NoSpace);
        }
        self.io.devs[idx].dev = Some(dev);
        self.io.devs[idx].guid = self.rng.bytes();
        self.io.mark_all_spacemap_dirty(idx);
        self.rebuild_spacemaps(&[idx])?;
        self.scrub()
    }

    /// Aggiunge un disco al pool (qualsiasi taglia): lo spazio è subito disponibile.
    pub fn add_device(&mut self, dev: Box<dyn BlockDevice>) -> Result<usize, Error> {
        if self.io.ndevs() >= crate::io::MAX_DEVS || dev.blocks() < 4 * LABEL + 64 {
            return Err(Error::Invalid);
        }
        let g = self.rng.bytes();
        let i = self.io.add_device(dev, g);
        self.sync()?;
        Ok(i)
    }

    /// Togli il disco (es. guasto): il pool continua in modo degradato se ci sono copie.
    pub fn detach_device(&mut self, idx: usize) -> Result<Box<dyn BlockDevice>, Error> {
        self.io.devs.get_mut(idx).and_then(|s| s.dev.take()).ok_or(Error::NotFound)
    }

    /// Accesso interno per l'invio/ricezione.
    pub(crate) fn parts(&mut self, ds: DsId) -> Result<(&mut Io, &mut Tree, Option<Keys>), Error> {
        self.head(ds)?;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let k = h.keys.clone();
        Ok((io, h.t()?, k))
    }

    pub(crate) fn salt_of(&mut self, ds: DsId) -> Result<[u8; 16], Error> {
        self.head(ds)?.salt.ok_or(Error::Locked)
    }

    pub(crate) fn new_received(&mut self, name: &str, salt: [u8; 16], guid: [u8; 16], props: Props) -> Result<DsId, Error> {
        let id = self.create_fs(name, FsOpts { props, ..Default::default() })?;
        let h = self.heads.get_mut(&id).unwrap();
        h.info.salt = salt;
        h.info.guid = guid;
        h.salt = Some(salt);
        h.name_key = name_key(&salt);
        Ok(id)
    }

    pub(crate) fn set_guid(&mut self, ds: DsId, guid: [u8; 16]) -> Result<(), Error> {
        let h = self.head(ds)?;
        h.info.guid = guid;
        h.info_dirty = true;
        self.infos.get_mut(&ds).unwrap().guid = guid;
        Ok(())
    }
}
