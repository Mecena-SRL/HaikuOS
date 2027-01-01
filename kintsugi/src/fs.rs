//! Pool, dataset e file system POSIX sopra l'albero copy-on-write.
//!
//! Ogni dataset (file system, snapshot, clone) ha il proprio albero. Un albero "meta" del pool
//! elenca i dataset con la radice di ciascuno; il superblocco punta all'albero meta.
//! Liberazione dei blocchi senza contatori globali (idea di ZFS): un blocco nato dopo l'ultimo
//! snapshot del dataset appartiene solo a lui e si libera subito; uno più vecchio resta allo
//! snapshot e lo recupera la marcatura (GC) quando lo snapshot sparisce. I contatori servono
//! solo per i blocchi condivisi esplicitamente (reflink e deduplica, come ReFS).

use crate::acl::{self, Ace};
use crate::plan::{Plan, Planned};
use crate::fold::fold;
use crate::blake3;
use crate::btree::{self, NODE_SIZE, ptr_val, raw_val, val_ptr, Cfg, Key, Tree, VAL_RAW};
use crate::crypto::{self, Keys, Rng};
use crate::dev::{BlockDevice, BS};
use crate::enc::{R, W};
use crate::compact::Compact;
use crate::io::{Bitmap, Io, PROMOTE_HITS, Red, Stats, Tier, LABEL};
use crate::seal;
use crate::ptr::{BlockPtr, Dva, KIND_DATA, MAX_COPIES, MAX_DVAS, MAX_PARITY};
use crate::Error;
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

pub type DsId = u64;
pub type Ino = u64;
pub const ROOT_INO: Ino = 1;
/// Dimensione dei record dei file (unità di copy-on-write, compressione e deduplica).
pub const REC: usize = 65536;
/// File fino a questa taglia stanno dentro la foglia dell'albero (nessun blocco dati).
pub const INLINE_MAX: usize = 2048;
pub const NAME_MAX: usize = 255;
/// Lunghezza massima della destinazione di un collegamento.
pub const LINK_MAX: usize = 4096;
/// Oltre questa quantità di dati sporchi la transazione si chiude da sola.
pub const DIRTY_MAX: usize = 32 << 20;
/// Blocchi da confrontare al massimo per togliere uno snapshot (~16 MB di memoria): oltre, giro completo.
const OWN_MAX: usize = 60_000;
/// Oltre questa taglia un salvataggio chiude una transazione: i dati si scrivono una volta sola.
const LOG_ENTRY_MAX: usize = 128 << 10;

// Tipi di chiave negli alberi dei dataset.
pub const K_SUPER: u8 = 1;
pub const K_INODE: u8 = 10;
pub const K_DIRENT: u8 = 11;
pub const K_EXTENT: u8 = 12;
pub const K_XATTR: u8 = 13;
/// Cassaforte: `(ino, K_VAULT, 0)` = cassaforte di appartenenza, nonce del file e, per la
/// radice, la chiave avvolta. `(0, K_VAULT, 0)`: il dataset ha cassaforti.
pub const K_VAULT: u8 = 14;
/// Radice di cassaforte: tipo, inode, nonce; poi posti da sale, costo, chiave avvolta e tag.
const V_HEAD: usize = 1 + 8 + 16;
const V_SLOT: usize = 16 + 12 + 32 + 32;
/// Regole di accesso dell'inode (`acl`); ci sono solo se `Stat::acl`.
pub const K_ACL: u8 = 15;
/// Nel campo dei permessi sul disco: l'inode ha regole di accesso.
const MODE_ACL: u16 = 0x8000;
/// Sigillo del volume (`seal`), in `(0, K_SEAL, n)`: 0 la firma, poi l'elenco a pezzi.
pub const K_SEAL: u8 = 16;
const SEAL_PIECE: usize = 3000;
/// Limiti di cartelle e utenti (`Limit`), in `(0, K_LIMIT, id)`: vedi [`lim_dir`] e [`lim_user`].
pub const K_LIMIT: u8 = 17;
/// Cartelle con un limite una dentro l'altra, al massimo.
const LIMIT_DEPTH: usize = 16;
fn lim_dir(ino: Ino) -> u64 {
    ino << 1
}
fn lim_user(uid: u32) -> u64 {
    (uid as u64) << 1 | 1
}
pub const K_REFCNT: u8 = 20;
pub const K_DEDUP: u8 = 21;
// Tipi di chiave nell'albero meta.
const M_POOL: u8 = 1;
const M_DS: u8 = 2;
const M_REMAP: u8 = 3;
/// Rimodellamento di un blocco: (nascita | REMAP_OBJ, M_RESHAPE, DVA) -> puntatore completo.
const M_RESHAPE: u8 = 4;
/// Le voci di rilocazione stanno in un oggetto a parte: (nascita | REMAP_OBJ, M_REMAP, DVA).
const REMAP_OBJ: u64 = 1 << 63;
/// Record fino a questa taglia sono "caldi": sempre sul livello veloce (file piccoli).
pub const SMALL_HOT: usize = 32 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FileType {
    File = 1,
    Dir = 2,
    Symlink = 3,
}

impl FileType {
    pub(crate) fn from(b: u8) -> Result<Self, Error> {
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
    /// Ha regole di accesso (`Pool::acl`).
    pub acl: bool,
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
    /// Cartella con un limite che conta questo file (0: nessuna); per lei è sé stessa.
    pub zone: Ino,
}

/// Di chi è un limite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitOf {
    /// Una cartella, con tutto ciò che contiene.
    Dir(Ino),
    User(u32),
}

/// Limite di una cartella o di un utente, in byte di file come li vede chi li usa: compressione, copie
/// condivise e buchi non contano.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limit {
    pub of: LimitOf,
    pub max: u64,
    pub used: u64,
    /// La cartella con un limite che contiene questa (0: nessuna): conta anche i suoi file.
    pub up: Ino,
}

impl Limit {
    fn enc(&self) -> Vec<u8> {
        let mut w = W::new();
        w.u8(VAL_RAW).u64(self.max).u64(self.used).u64(self.up);
        w.0
    }
    fn dec(id: u64, v: &[u8]) -> Result<Limit, Error> {
        let mut r = R::new(v.get(1..).ok_or(Error::Corrupt)?);
        let of = if id & 1 == 0 { LimitOf::Dir(id >> 1) } else { LimitOf::User((id >> 1) as u32) };
        Ok(Limit { of, max: r.u64()?, used: r.u64()?, up: r.u64()? })
    }
}

impl Stat {
    fn enc(&self) -> Vec<u8> {
        let mut w = W::new();
        w.u8(VAL_RAW).u8(self.ftype as u8).u16(self.mode | if self.acl { MODE_ACL } else { 0 }).u32(self.uid).u32(self.gid).u32(self.nlink);
        w.u64(self.size).i64(self.mtime).i64(self.ctime).i64(self.crtime).u64(self.gen).u64(self.parent);
        if self.zone != 0 {
            w.u64(self.zone);
        }
        w.0
    }
    fn dec(ino: Ino, v: &[u8]) -> Result<Stat, Error> {
        let mut r = R::new(v.get(1..).ok_or(Error::Corrupt)?);
        let (ftype, mode) = (FileType::from(r.u8()?)?, r.u16()?);
        Ok(Stat {
            ino,
            ftype,
            mode: mode & !MODE_ACL,
            acl: mode & MODE_ACL != 0,
            uid: r.u32()?,
            gid: r.u32()?,
            nlink: r.u32()?,
            size: r.u64()?,
            mtime: r.i64()?,
            ctime: r.i64()?,
            crtime: r.i64()?,
            gen: r.u64()?,
            parent: r.u64()?,
            zone: r.u64().unwrap_or(0),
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
    /// Compressione dei record (Zstd) e dei nodi (LZ).
    pub compress: bool,
    /// Deduplica in linea dei record (per dataset, verificata byte per byte).
    pub dedup: bool,
    /// Copie dei dati (1-3). I metadati ne hanno una in più (fino a 3).
    pub copies: u8,
    /// Parità Reed-Solomon (0 = mirror con `copies`; 1 = come RAID5, 2 = RAID6, 3 = tre
    /// dischi guasti). Stripe sempre nuove: nessun write hole. Dischi di taglie diverse.
    pub parity: u8,
}

impl Props {
    /// Dischi che possono rompersi senza perdere dati.
    fn tolerates(&self) -> usize {
        if self.parity > 0 { self.parity as usize } else { self.copies as usize - 1 }
    }
}

impl Default for Props {
    fn default() -> Self {
        Props { compress: true, dedup: false, copies: 1, parity: 0 }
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
    kdf: crate::argon2::Params,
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
    /// Cambio di protezione in corso: (copie, parità) d'arrivo. `props` dice solo ciò che è già vero.
    target: Option<(u8, u8)>,
    /// Blocchi dei file e dell'albero di adesso, senza contare copie e parità né ciò che tengono solo
    /// gli snapshot. `None`: volume nato prima del conto (lo fa [`Pool::set_limits`]).
    used: Option<u64>,
    /// Limite e spazio garantito in byte, contati come `used`. 0: nessuno.
    pub quota: u64,
    pub reserve: u64,
    /// I nomi dei file non distinguono maiuscole e minuscole ([`crate::fold`]); restano scritti come li
    /// ha dati chi li crea.
    pub nocase: bool,
    /// Sigillato ([`Pool::seal_volume`]): si legge solo dopo [`Pool::check_seal`] e non si cambia più.
    pub sealed: bool,
    /// Snapshot: quando è stato fatto (secondi dal 1970) e fino a quando non si può cancellare. 0: niente.
    pub made: i64,
    pub hold: i64,
    /// Snapshot automatici del volume.
    pub plan: Option<Plan>,
    /// Txg dell'ultima volta che il volume ha ripreso blocchi da uno snapshot ([`Pool::rollback`],
    /// [`Pool::bring_back`]; 0: mai). Da lì in poi ogni snapshot viene da quello prima, e per cancellarne uno
    /// basta guardare quello dopo. `None`: volume di un kernel che non lo segnava.
    linear: Option<u64>,
}

/// Un file cancellato che uno snapshot ha ancora ([`Pool::deleted`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deleted {
    pub path: String,
    /// Lo snapshot più recente che lo ha.
    pub snap: DsId,
    pub ftype: FileType,
    pub mtime: i64,
    pub size: u64,
    /// Lo stesso file in un altro posto (spostato e poi cancellato) ha lo stesso valore.
    pub file: (Ino, u64),
}

/// Una ricerca fra i cancellati, uno snapshot alla volta ([`Pool::hunt`]).
pub struct Hunt {
    ds: DsId,
    dir: String,
    text: String,
    /// Gli snapshot da guardare; l'ultimo è il più recente.
    left: Vec<DsId>,
    /// Quello guardato per ultimo, o il volume.
    next: DsId,
    seen: BTreeSet<String>,
}

/// Un file com'era in uno snapshot ([`Pool::versions`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Version {
    pub snap: DsId,
    pub mtime: i64,
    pub size: u64,
}

/// Due nomi della cartella `dir` che senza maiuscole sarebbero lo stesso ([`Pool::set_nocase`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clash {
    pub dir: String,
    pub a: String,
    pub b: String,
}

/// Blocchi di pool per scrivere `n` blocchi con la protezione `p` su `disks` dischi.
fn raw_blocks(p: &Props, n: u64, disks: usize) -> u64 {
    let m = p.parity as usize;
    if m == 0 {
        return n * p.copies as u64;
    }
    if disks <= m {
        return n * (m as u64 + 1);
    }
    // Una stripe per record: le colonne si arrotondano al blocco.
    let stripe = |n: u64| {
        let k = ((disks - m).min(MAX_DVAS - m) as u64).min(n.max(1));
        (n + k - 1) / k * (k + m as u64)
    };
    let rec = (REC / BS) as u64;
    n / rec * stripe(rec) + stripe(n % rec)
}

fn blocks(bytes: u64) -> u64 {
    (bytes + BS as u64 - 1) / BS as u64
}

impl DsInfo {
    /// Byte occupati dal volume all'ultima transazione (copie, parità e snapshot esclusi), se si sanno.
    pub fn used(&self) -> Option<u64> {
        self.used.map(|b| b * BS as u64)
    }
    /// Blocchi di pool da non dare agli altri volumi: ciò che è garantito e non ancora usato, con un
    /// po' di più per l'albero (ha una copia in più) e i record piccoli.
    fn held(&self, disks: usize) -> u64 {
        let n = blocks(self.reserve).saturating_sub(self.used.unwrap_or(0));
        raw_blocks(&self.goal(), n + n / 16, disks)
    }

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
        w.u8(self.props.compress as u8).u8(self.props.dedup as u8).u8(self.props.copies).u8(self.props.parity);
        match &self.crypt {
            Some(c) => {
                w.u8(1).bytes(&c.kdf_salt).u32(c.kdf.t).u32(c.kdf.m).u32(c.kdf.p).bytes(&c.wrapped).bytes(&c.tag);
            }
            None => {
                w.u8(0);
            }
        }
        w.u64(self.dedup_gen);
        // In coda e solo se serve: chi non lo conosce lo ignora.
        let more = self.made != 0 || self.hold != 0 || self.plan.is_some() || self.linear.is_some();
        let tail = more || self.used.is_some() || self.quota > 0 || self.reserve > 0 || self.nocase || self.sealed;
        if self.target.is_some() || tail {
            let g = self.goal();
            w.u8(g.copies).u8(g.parity);
        }
        if tail {
            w.u8(self.target.is_some() as u8 | (self.used.is_some() as u8) << 1 | (self.nocase as u8) << 2 | (self.sealed as u8) << 3 | (more as u8) << 4);
            w.u64(self.used.unwrap_or(0)).u64(self.quota).u64(self.reserve);
        }
        if more {
            w.i64(self.made).i64(self.hold).u8(self.linear.is_some() as u8).u64(self.linear.unwrap_or(0));
            self.plan.unwrap_or_default().enc(&mut w);
        }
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
        let props = Props { compress: r.u8()? != 0, dedup: r.u8()? != 0, copies: r.u8()?.clamp(1, MAX_COPIES as u8), parity: r.u8()?.min(MAX_PARITY as u8) };
        let crypt = if r.u8()? == 1 {
            Some(CryptInfo { kdf_salt: r.arr()?, kdf: crate::argon2::Params { t: r.u32()?, m: r.u32()?, p: r.u32()? }, wrapped: r.arr()?, tag: r.arr()? })
        } else {
            None
        };
        let dedup_gen = r.u64()?;
        let mut target = if r.left() >= 2 { Some((r.u8()?.clamp(1, MAX_COPIES as u8), r.u8()?.min(MAX_PARITY as u8))) } else { None };
        let (mut used, mut quota, mut reserve, mut nocase, mut sealed) = (None, 0, 0, false, false);
        let (mut made, mut hold, mut linear, mut plan) = (0, 0, None, None);
        if r.left() >= 25 {
            let f = r.u8()?;
            if f & 1 == 0 {
                target = None;
            }
            // Nessun pool arriva a questi numeri; tenendoli sotto, i conti dello spazio non traboccano.
            let u = r.u64()?.min(1 << 44);
            used = (f & 2 != 0).then_some(u);
            nocase = f & 4 != 0;
            sealed = f & 8 != 0;
            (quota, reserve) = (r.u64()?.min(1 << 56), r.u64()?.min(1 << 56));
            if f & 16 != 0 {
                (made, hold) = (r.i64()?, r.i64()?);
                let (known, t) = (r.u8()? != 0, r.u64()?);
                linear = known.then_some(t);
                plan = Some(Plan::dec(&mut r)?).filter(|p| p.any());
            }
        }
        Ok(DsInfo { id, name, kind, root, origin, created_txg, prev_snap, guid, salt, props, crypt, dedup_gen, target, used, quota, reserve, nocase, sealed, made, hold, plan, linear })
    }
    /// Come si scrivono i blocchi nuovi: con la protezione d'arrivo, se sta cambiando.
    fn goal(&self) -> Props {
        let (copies, parity) = self.target.unwrap_or((self.props.copies, self.props.parity));
        Props { copies, parity, ..self.props }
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
    /// Costo di Argon2id per la passphrase. `None`: predefinito (19 MiB, 2 passate).
    pub kdf: Option<crate::argon2::Params>,
    /// Nomi che non distinguono maiuscole e minuscole ([`Pool::set_nocase`] lo cambia dopo).
    pub nocase: bool,
}

/// Dove sta un nome in una cartella e come lo si riconosce fra quelli nella stessa chiave.
struct Slot {
    key: Key,
    /// Come va scritto: com'è, o cifrato in una cassaforte.
    disk: String,
    keys: Option<Keys>,
    /// Forma ripiegata, se il volume non distingue le maiuscole.
    fold: Option<String>,
}

impl Slot {
    fn is(&self, disk: &str) -> Result<bool, Error> {
        Ok(match &self.fold {
            Some(f) => fold(&open_name(self.keys.as_ref(), disk.into())?) == *f,
            None => disk == self.disk,
        })
    }
}

/// Nome cifrato in una cassaforte, allungato a 32 byte ed esadecimale.
fn seal_name(k: Option<&Keys>, name: &str) -> String {
    let Some(k) = k else { return name.into() };
    let mut n = name.as_bytes().to_vec();
    n.resize((n.len() + 31) & !31, 0);
    hex(&vseal(k, NAME_CTX, &n))
}

fn open_name(k: Option<&Keys>, disk: String) -> Result<String, Error> {
    if k.is_none() {
        return Ok(disk);
    }
    let mut n = vopen(k, NAME_CTX, unhex(&disk)?)?;
    while n.last() == Some(&0) {
        n.pop();
    }
    String::from_utf8(n).map_err(|_| Error::Corrupt)
}

/// Forma sul disco di un record in attesa.
enum Shape {
    /// Il file non c'è più.
    Orphan,
    Hole,
    Inline(Vec<u8>),
    Block(Vec<u8>),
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
    /// Byte che il volume può crescere scrivendo ciò che è in attesa (per eccesso).
    grow: u64,
    /// Byte di nomi e attributi in attesa.
    names: u64,
    info_dirty: bool,
    v: Vaults,
    /// File scritto con la deduplica anche se il dataset non la usa (`Pool::share`).
    share: Option<Ino>,
    /// Volume sigillato: c'è solo dopo che il sigillo è stato controllato.
    seal: Option<seal::Index>,
    /// Blocchi di dati lasciati dall'albero dall'ultimo salvataggio (`Pool::save`).
    gone: Vec<BlockPtr>,
}

/// Cassaforti aperte (radice → chiave madre) e presenza di cassaforti (`None`: da leggere).
#[derive(Default)]
struct Vaults {
    open: BTreeMap<Ino, [u8; 32]>,
    any: Option<bool>,
    /// Il volume ha limiti di cartelle o utenti (`None`: da leggere).
    limits: Option<bool>,
}

impl Head {
    fn t(&mut self) -> Result<&mut Tree, Error> {
        self.tree.as_mut().ok_or(Error::Locked)
    }
    fn rw(&mut self) -> Result<&mut Tree, Error> {
        if self.info.kind == DsKind::Snapshot || self.info.sealed {
            return Err(Error::ReadOnly);
        }
        self.t()
    }
    /// Un volume sigillato non si legge prima di averne controllato il sigillo.
    fn trusted(&self) -> Result<(), Error> {
        if self.info.sealed && self.seal.is_none() { Err(Error::BadSeal) } else { Ok(()) }
    }
    /// Il volume ha `n` blocchi in più.
    fn charge(&mut self, n: u64) {
        if n > 0 {
            self.info.used = self.info.used.map(|u| u + n);
            self.info_dirty = true;
        }
    }
    fn name_hash(&self, name: &[u8]) -> u64 {
        let h = blake3::keyed(&self.name_key, name);
        u64::from_le_bytes(h[..8].try_into().unwrap())
    }
}

/// Blocchi spostati da una manutenzione del tiering.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TierReport {
    pub demoted: u64,
    pub promoted: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScrubReport {
    pub blocks: u64,
    pub repaired: u64,
    /// Copie o colonne che mancano e non si possono rifare ora (il loro disco non c'è).
    pub weak: u64,
    pub lost: u64,
    /// Blocchi passati alla nuova protezione del loro volume.
    pub converted: u64,
    /// Blocchi recuperati da un disco sostituito: non stavano da nessun'altra parte.
    pub salvaged: u64,
}

impl ScrubReport {
    /// Verifica e ripara un blocco. Falso se è perso.
    fn check(&mut self, io: &mut Io, p: &BlockPtr) -> bool {
        let (fixed, weak, lost) = io.scrub_block(p);
        self.blocks += 1;
        self.repaired += fixed;
        self.weak += weak;
        self.lost += lost as u64;
        !lost
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VerifyReport {
    /// Blocchi raggiungibili ma segnati liberi: errore grave.
    pub free_but_used: u64,
    /// Blocchi occupati ma irraggiungibili (spazio perso, non dati persi).
    pub leaked: u64,
    /// Primi blocchi persi (dispositivo, indirizzo), per la diagnosi.
    pub leaked_at: Vec<(u8, u64)>,
    pub reachable: u64,
    /// Errori logici (voci di cartella orfane, contatori di link sbagliati...).
    pub errors: Vec<String>,
}

pub struct Pool {
    pub(crate) io: Io,
    meta: Tree,
    heads: BTreeMap<DsId, Head>,
    infos: BTreeMap<DsId, DsInfo>,
    next_ds: u64,
    gc_gen: u64,
    pub(crate) rng: Rng,
    now: i64,
    /// Esecutore per il lavoro parallelo (predefinito: sequenziale).
    exec: Box<dyn crate::par::Executor>,
    /// I salvataggi vanno nel registro ([`Pool::set_log`]).
    logging: bool,
    /// Di chi sono i file nuovi ([`Pool::set_owner`]).
    owner: u32,
    queue_max: usize,
    /// Blocchi spostati dall'ultima compattazione, e quando se n'è fatta una perché non c'era posto.
    pub(crate) compacted: u64,
    squeezed: Option<u64>,
    tiered: TierReport,
    /// Può esserci spazio che ritrova solo `gc` ([`Pool::may_leak`]): si guarda prima di dire che è pieno.
    orphans: bool,
    /// Un disco è tornato dopo un'assenza: i blocchi della sua vecchia mappa li ritrova `gc`.
    returned: bool,
    /// Txg da cui il pool è stato montato (diversa dall'ultima se è servito riavvolgere).
    pub mounted_txg: u64,
    /// Dataset con la radice illeggibile al montaggio (dischi mancanti oltre la loro
    /// ridondanza): il resto del pool funziona, loro rispondono `Corrupt`.
    damaged: Vec<DsId>,
    /// Giro di verifica o ricostruzione in corso.
    pass: Option<Pass>,
    /// Voci del registro riapplicate al montaggio.
    pub replayed: usize,
    /// Al montaggio c'era un registro che non si è potuto riapplicare: mancano gli ultimi salvataggi.
    pub log_lost: bool,
    ahead: crate::cache::Ahead,
    /// Cifratura di tutto il pool (`cifra`).
    pub(crate) mantle: Option<crate::velo::Mantle>,
}

/// Un giro su tutti i blocchi del pool, a piccoli passi. Si visitano gli alberi e si mettono in coda i blocchi;
/// a coda piena ci si lavora, poi si riprende la visita. Così la memoria non dipende dalla taglia dei dischi: quelli nati dopo sono già scritti su tutti i loro dischi, quelli liberati si saltano (`Visit::dropped`).
struct Pass {
    /// Gli alberi ancora da visitare; vuoto quando la coda è completa.
    scan: Option<Scan>,
    /// Si mettono in coda i dati (altrimenti si controllano solo gli alberi).
    data: bool,
    queue: Vec<Item>,
    pos: usize,
    /// La coda è piena: prima si svuota, poi si continua la visita.
    full: bool,
    /// Con la mappa di un disco da rifare i blocchi non si possono separare ancora: se la coda si riempie, questa
    /// visita serve solo alla mappa, e i blocchi si guardano nella prossima.
    map_only: bool,
    /// I nodi degli alberi sono già controllati.
    noded: bool,
    /// Blocchi messi in coda nella visita in corso, in tutto e già fatti.
    found: u64,
    total: u64,
    done: u64,
    /// Spazio (blocchi del disco) dei blocchi già visitati, per stimare quanto manca.
    passed: u64,
    rep: ScrubReport,
    /// C'è un disco da rimettere in pari: si separano anche le copie nate sullo stesso disco.
    rebuild: bool,
    /// Disco che esce dal pool: i suoi blocchi passano sugli altri.
    drain: Option<usize>,
    /// Blocchi scelti da spostare, invece degli altri lavori.
    task: Option<Task>,
    /// Si controlla ogni blocco (altrimenti solo quelli da spostare).
    verify: bool,
    /// Visite degli alberi già finite.
    scans: u32,
    /// Prossimo disco di cui controllare la mappa dello spazio.
    map: usize,
    /// Blocchi spostati dall'ultima transazione chiusa.
    moved: u64,
}

enum Task {
    Compact(Compact),
    /// Dati freddi dal livello veloce a quello lento.
    Demote(Demote),
}

/// I dati meno letti e più vecchi che stanno solo sul livello veloce, fino a `need` blocchi.
struct Demote {
    /// Per letture, nascita e posto.
    cold: BTreeMap<(u32, u64, u64), BlockPtr>,
    sum: u64,
    need: u64,
    heat: BTreeMap<u64, u32>,
}

impl Demote {
    fn offer(&mut self, io: &Io, p: &BlockPtr, e: &BlockPtr) {
        let heat = self.heat.get(&p.id()).copied().unwrap_or(0);
        let fast = |d: &Dva| io.devs.get(d.dev as usize).is_some_and(|s| s.tier == Tier::Fast);
        if p.kind != KIND_DATA || heat >= PROMOTE_HITS || !e.dvas().iter().all(fast) {
            return;
        }
        let size = |p: &BlockPtr| p.dva_blocks() * p.copies as u64;
        self.sum += size(p);
        self.cold.insert((heat, p.birth, p.id()), *p);
        while let Some((_, last)) = self.cold.last_key_value() {
            if self.sum - size(last) < self.need && self.cold.len() <= QUEUE_MAX {
                break;
            }
            self.sum -= size(last);
            self.cold.pop_last();
        }
    }
}

/// Blocchi in coda in un giro: circa 3 MB, che valgono 1 GB di dati letti in fila.
const QUEUE_MAX: usize = 16_384;

impl Pass {
    fn push(&mut self, i: Item) {
        if !self.map_only {
            self.queue.push(i);
            self.found += 1;
            self.total += 1;
        }
    }
}

/// Un blocco in coda in un giro.
struct Item {
    p: BlockPtr,
    /// Da portare alla nuova protezione del suo volume.
    conv: bool,
    /// Da controllare (se la coda si controlla).
    check: bool,
}

/// Visita degli alberi a passi, mentre il pool si usa. Un nodo riscritto prima di essere visitato si
/// salta: chi lo sostituisce punta ancora ai suoi vecchi figli, e si ritrova ripartendo dalle radici
/// di adesso. Dei nodi già visti e ancora vivi non si riguarda niente, perché chi sta sotto un nodo
/// vivo non è cambiato: ogni ripartenza costa quanto è cambiato durante quella prima. L'ultima si
/// fa in un colpo solo.
struct Scan {
    /// Blocco, se è dell'albero meta, se è del volume che cambia protezione.
    stack: Vec<(BlockPtr, bool, bool)>,
    /// Nodi letti in questa ripartenza.
    nodes: usize,
    /// Qualche nodo è perso: sotto non si sa cosa c'è.
    hole: bool,
    rounds: u32,
    last: bool,
}

/// Nodi cambiati che si possono riguardare in un colpo solo.
const LAST_ROUND: usize = 64;

/// A che punto è il giro in corso.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
    /// Ricostruzione di un disco (altrimenti solo verifica).
    pub rebuild: bool,
    /// Disco che esce dal pool.
    pub leaving: Option<usize>,
    /// Volume che cambia protezione.
    pub protecting: Option<DsId>,
    /// Si controllano solo gli alberi ([`Pool::start_trees`]).
    pub trees: bool,
    /// Si mettono solo in ordine i blocchi ([`Pool::start_compact`], [`Pool::start_maintain`]): ogni altro lavoro
    /// può prendere il suo posto.
    pub tidy: bool,
}

/// Da dove viene il disco che ne sostituisce uno rotto.
enum NewDisk {
    Dev(Box<dyn BlockDevice>),
    Spare(usize),
}

/// Blocchi di pool sempre liberi, per chiudere le transazioni.
fn margin(total: u64) -> u64 {
    (total / 64).clamp(64, 16_384)
}

/// Fin qui (blocchi occupati, 64 GB) chi non trova posto aspetta che si compatti.
const SQUEEZE_MAX: u64 = 1 << 24;

/// Record di un file di `size` byte.
fn blocks_of(size: u64) -> u64 {
    size.div_ceil(REC as u64)
}

/// Oltre questa taglia un record vuole un posto suo; fino a qui sta dove sta un nodo, sigillo compreso.
const BIG: usize = NODE_SIZE - BS;

/// Byte di albero per un file o una cartella nuovi, circa.
const INODE_COST: u64 = 256;

fn ds_cfg(props: &Props, keys: Option<Keys>, ndevs: usize) -> Cfg {
    let _ = ndevs;
    Cfg { crypt: keys, red: Red { copies: (props.copies + 1).min(MAX_COPIES as u8), parity: props.parity, hot: true } }
}

fn data_red(props: &Props, lsize: usize) -> Red {
    Red { copies: props.copies, parity: props.parity, hot: lsize <= SMALL_HOT }
}

/// Ridondanza del blocco `p` in un volume con protezione `props`, su un pool di `disks` dischi.
fn red_for(props: &Props, p: &BlockPtr, disks: usize) -> Red {
    let mut red = if p.kind == KIND_DATA { data_red(props, p.lsize as usize) } else { ds_cfg(props, None, disks).red };
    // Meno dischi della copia in più dei metadati: bastano copie su dischi diversi.
    if red.parity == 0 {
        red.copies = red.copies.min(disks as u8).max(props.copies);
    }
    red
}

/// L'albero meta: tre copie (ditto se i dischi sono meno), sempre sul livello veloce.
const META_RED: Red = Red { copies: 3, parity: 0, hot: true };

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

/// Cassaforte: SIV come per i blocchi (`crypto.rs`), con la chiave del file e un contesto
/// (indice del record, o `NAME_CTX` per i nomi): un record spostato non si decifra.
const NAME_CTX: u64 = u64::MAX;

fn vseal(k: &Keys, ctx: u64, p: &[u8]) -> Vec<u8> {
    let siv = k.siv(&ctx.to_le_bytes(), p);
    let mut v = [&siv[..], p].concat();
    k.xor(&siv, &mut v[24..]);
    v
}

fn vopen(k: Option<&Keys>, ctx: u64, c: Vec<u8>) -> Result<Vec<u8>, Error> {
    let Some(k) = k else { return Ok(c) };
    let siv: [u8; 24] = c.get(..24).ok_or(Error::Corrupt)?.try_into().unwrap();
    let mut p = c[24..].to_vec();
    k.xor(&siv, &mut p);
    if k.siv(&ctx.to_le_bytes(), &p) != siv {
        return Err(Error::BadKey);
    }
    Ok(p)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| alloc::format!("{:02x}", x)).collect()
}

fn unhex(s: &str) -> Result<Vec<u8>, Error> {
    (0..s.len()).step_by(2).map(|i| s.get(i..i + 2).and_then(|x| u8::from_str_radix(x, 16).ok()).ok_or(Error::Corrupt)).collect()
}

fn u64_val(n: u64) -> Vec<u8> {
    let mut v = alloc::vec![VAL_RAW];
    v.extend_from_slice(&n.to_le_bytes());
    v
}

fn val_u64(v: &[u8]) -> Result<u64, Error> {
    R::new(v.get(1..).ok_or(Error::Corrupt)?).u64()
}

/// Contatore scritto prima che si registrasse la nascita: vale per qualunque blocco.
const ANY_BIRTH: u64 = u64::MAX;

/// Riferimenti a un indirizzo: (contatore, nascita) per ogni blocco condiviso nato lì. Più di uno
/// quando il primo è stato spostato e l'indirizzo riusato. Il formato vecchio ha solo il contatore.
fn refs_dec(v: &[u8]) -> Result<Vec<(u64, u64)>, Error> {
    let b = v.get(1..).ok_or(Error::Corrupt)?;
    if b.len() == 8 {
        return Ok(alloc::vec![(val_u64(v)?, ANY_BIRTH)]);
    }
    if b.is_empty() || b.len() % 16 != 0 {
        return Err(Error::Corrupt);
    }
    let mut r = R::new(b);
    (0..b.len() / 16).map(|_| Ok((r.u64()?, r.u64()?))).collect()
}

fn refs_enc(refs: &[(u64, u64)]) -> Vec<u8> {
    let mut w = W::new();
    w.u8(VAL_RAW);
    for (n, birth) in refs {
        w.u64(*n).u64(*birth);
    }
    w.0
}

/// A che cosa serve un disco che entra nel pool.
enum Use {
    Data,
    Spare,
    Scia,
}

fn ref_of(refs: &[(u64, u64)], birth: u64) -> Option<usize> {
    refs.iter().position(|r| r.1 == birth).or_else(|| refs.iter().position(|r| r.1 == ANY_BIRTH))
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
        Pool::format_with(devs, seed, None)
    }

    /// `mantle`: i dischi nascono già cifrati per intero, niente ci finisce mai in chiaro.
    pub(crate) fn format_with(devs: Vec<Box<dyn BlockDevice>>, seed: &[u8], mantle: Option<crate::velo::Mantle>) -> Result<Pool, Error> {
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
        let mut devs: Vec<_> = devs.into_iter().map(crate::velo::Veil::wrap).collect();
        for v in devs.iter_mut().filter_map(|d| d.velo()) {
            match &mantle {
                Some(m) => m.cover(v, &mut rng, true),
                None => v.clear(),
            }
            .map_err(|_| Error::Io)?;
        }
        let tiers: Vec<Tier> = devs.iter().map(|d| if d.rotational() { Tier::Slow } else { Tier::Fast }).collect();
        let mut io = Io::new(devs.into_iter().map(Some).collect(), &sizes, guid, 1);
        for (d, t) in tiers.into_iter().enumerate() {
            io.devs[d].tier = t;
        }
        let mut p = Pool {
            io,
            meta: Tree::empty(Cfg { crypt: None, red: META_RED }),
            heads: BTreeMap::new(),
            infos: BTreeMap::new(),
            next_ds: 1,
            gc_gen: 0,
            rng,
            now: 0,
            mounted_txg: 0,
            exec: Box::new(crate::par::Serial), logging: true, owner: 0, orphans: true, returned: false, mantle, queue_max: QUEUE_MAX, compacted: 0, squeezed: None, tiered: TierReport::default(),
            damaged: Vec::new(),
            pass: None,
            replayed: 0,
            log_lost: false,
            ahead: Default::default(),
        };
        p.create_fs("root", FsOpts::default())?;
        p.sync()?;
        Ok(p)
    }

    /// Monta un pool. I dispositivi mancanti si passano come `None` (montaggio degradato).
    /// Si sceglie il superblocco più recente con albero verificabile; se l'ultima transazione
    /// è danneggiata si torna alla precedente (fino a `RING` transazioni indietro).
    ///
    /// Se c'è un registro di salvataggi (`save`) si riapplica. Se non ci si riesce si torna alla transazione
    /// da cui parte, e `log_lost` lo dice.
    ///
    /// Con dischi cifrati (`velo`) non ancora aperti risponde `Locked`: vedi [`Pool::mount_locked`].
    pub fn mount(devs: Vec<Option<Box<dyn BlockDevice>>>, seed: &[u8]) -> Result<Pool, Error> {
        Self::mount_with(devs, seed, None)
    }

    /// Come [`Pool::mount`], con la password (o la chiave di recupero) dei dischi cifrati. `BadKey` se è sbagliata.
    pub fn mount_locked(devs: Vec<Option<Box<dyn BlockDevice>>>, seed: &[u8], secret: &[u8]) -> Result<Pool, Error> {
        Self::mount_with(devs, seed, Some(secret))
    }

    fn mount_with(devs: Vec<Option<Box<dyn BlockDevice>>>, seed: &[u8], secret: Option<&[u8]>) -> Result<Pool, Error> {
        let mut devs: Vec<_> = devs.into_iter().map(|d| d.map(crate::velo::Veil::wrap)).collect();
        let mantles = crate::velo::open(&mut devs, secret)?;
        let mut p = Self::mount_plain(devs, seed)?;
        p.dress(mantles);
        Ok(p)
    }

    fn mount_plain(devs: Vec<Option<Box<dyn BlockDevice>>>, seed: &[u8]) -> Result<Pool, Error> {
        let (mut p, log) = Self::mount_base(devs, seed)?;
        if log.is_empty() {
            return Ok(p);
        }
        let Err(e) = p.replay(&log) else {
            p.replayed = log.len();
            return Ok(p);
        };
        // Se è il disco che non scrive, il registro è ancora buono: lo riapplicherà il prossimo montaggio.
        if e == Error::Io || p.io.hurt {
            return Err(Error::Io);
        }
        let (mut p, _) = Self::mount_base(p.io.into_devs(), seed)?;
        p.log_lost = true;
        Ok(p)
    }

    /// Come `mount`, ma per guardare soltanto: sui dischi non si scrive niente, nemmeno per riapplicare il
    /// registro. Serve per un disco che potrebbe essere solo una parte del suo pool.
    pub fn peek(devs: Vec<Option<Box<dyn BlockDevice>>>, seed: &[u8]) -> Result<Pool, Error> {
        Self::mount(devs.into_iter().map(|d| d.map(|d| Box::new(crate::dev::Peek::new(d)) as Box<dyn BlockDevice>)).collect(), seed).map(|mut p| {
            // Riempirla sarebbe scrivere, e ciò che si scrive qui resta in memoria.
            p.io.scia = None;
            p
        })
    }

    fn mount_base(mut devs: Vec<Option<Box<dyn BlockDevice>>>, seed: &[u8]) -> Result<(Pool, Vec<Vec<u8>>), Error> {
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
        // Identità di ogni disco: indice e GUID dal suo superblocco più recente del pool. Dopo un
        // crash un disco può non avere il superblocco dell'ultima transazione (scritto dopo la
        // barriera dei dati): resta comunque un membro valido con i dati al loro posto.
        let ident: Vec<Option<(usize, [u8; 16])>> = (0..devs.len())
            .map(|i| {
                found.iter().filter(|f| f.0 == i && f.1.guid == guid).max_by_key(|f| f.1.txg).and_then(|f| f.1.devs.get(f.2).map(|d| (f.2, d.guid)))
            })
            .collect();
        let mut txgs: Vec<u64> = found.iter().filter(|f| f.1.guid == guid).map(|f| f.1.txg).collect();
        txgs.sort_unstable();
        txgs.dedup();
        let newest = *txgs.last().unwrap();
        // Prima ogni txg con tutti i dataset leggibili; poi l'ultima, anche con dataset danneggiati.
        // Se mancano dischi, un dataset illeggibile si spiega con quelli: meglio l'ultima txg coi
        // dataset danneggiati da parte che tornare indietro e perdere le scritture degli altri.
        let last = &found.iter().find(|f| f.1.guid == guid && f.1.txg == newest).unwrap().1;
        let missing = last.devs.iter().enumerate().any(|(me, d)| !d.removed && !d.spare && !ident.iter().any(|id| *id == Some((me, d.guid))));
        let mut tries: Vec<(u64, bool)> = txgs.iter().rev().map(|&t| (t, true)).collect();
        tries.insert(if missing { 1 } else { tries.len() }, (newest, false));
        for (txg, strict) in tries {
            let (_, sb, _) = found.iter().find(|f| f.1.guid == guid && f.1.txg == txg).unwrap();
            // Un disco ben più piccolo di quanto dica il superblocco: falso, e la mappa costerebbe memoria senza limite.
            let short = |i: usize, me: usize| sb.devs.get(me).is_some_and(|d| devs[i].as_ref().is_some_and(|v| d.blocks / 2 > v.blocks()));
            if ident.iter().enumerate().any(|(i, id)| id.is_some_and(|(me, _)| short(i, me))) {
                continue;
            }
            let mut slots: Vec<Option<Box<dyn BlockDevice>>> = (0..sb.devs.len()).map(|_| None).collect();
            let mut from: Vec<Option<usize>> = alloc::vec![None; sb.devs.len()];
            for (i, id) in ident.iter().enumerate() {
                if let Some((me, g)) = id {
                    if *me < slots.len() && slots[*me].is_none() && sb.devs[*me].guid == *g {
                        slots[*me] = devs[i].take();
                        from[*me] = Some(i);
                    }
                }
            }
            let sizes: Vec<(u64, [u8; 16])> = sb.devs.iter().map(|d| (d.blocks, d.guid)).collect();
            let mut io = Io::new(slots, &sizes, guid, txg + 1);
            let mut rebuild = Vec::new();
            for (d, sd) in sb.devs.iter().enumerate() {
                io.devs[d].tier = sd.tier;
                io.devs[d].removed = sd.removed;
                io.devs[d].spare = sd.spare;
                if sd.scia && !sd.removed {
                    io.devs[d].lend();
                }
                io.devs[d].rebuilding = sd.rebuilding;
                io.devs[d].partial = sd.partial;
                io.devs[d].leaving = sd.leaving;
                if sd.removed {
                    // Disco tolto dal pool: anche se è collegato non si usa più.
                    if let (Some(dv), Some(i)) = (io.devs[d].dev.take(), from[d]) {
                        devs[i] = Some(dv);
                    }
                    continue;
                }
                io.devs[d].top = sd.top;
                if io.devs[d].dev.is_some() && (sd.partial || io.load_spacemap(d, sd.top).is_err()) {
                    rebuild.push(d);
                }
            }
            // Un disco sostituito a ricostruzione non finita può ancora servire.
            let mut olds = Vec::new();
            for (i, id) in ident.iter().enumerate() {
                if let Some((me, g)) = id.filter(|(me, _)| sb.devs.get(*me).is_some_and(|d| d.rebuilding && !d.removed)) {
                    if let Some(d) = devs[i].take() {
                        io.recall(me, d, g);
                        olds.push((g, i));
                    }
                }
            }
            match Self::open(io, sb.meta, seed, &rebuild, strict) {
                Ok(mut p) => {
                    p.mounted_txg = txg;
                    // Chi era indietro va rimesso in pari; il segno resta nel superblocco finché non lo è.
                    for (d, i) in from.iter().enumerate() {
                        let seen = i.and_then(|i| found.iter().filter(|f| f.0 == i && f.1.guid == guid).map(|f| f.1.txg).max());
                        if seen.is_some_and(|t| t < newest) && p.io.devs[d].active() {
                            p.io.devs[d].rebuilding = true;
                        }
                    }
                    p.returned = p.behind();
                    if txg != newest {
                        p.io.forget_newer(txg);
                    }
                    let log = p.io.open_log(sb.log.clone(), txg);
                    p.io.open_scia(crate::scia::RAM, false);
                    return Ok((p, log));
                }
                Err((e, mut io)) => {
                    if e == Error::Io {
                        return Err(e);
                    }
                    for o in io.devs.iter_mut().flat_map(|s| s.old.drain(..)) {
                        if let Some((_, i)) = olds.iter().find(|x| x.0 == o.guid) {
                            devs[*i] = Some(o.dev);
                        }
                    }
                    // Restituisce i dispositivi per il tentativo successivo.
                    for (me, d) in io.into_devs().into_iter().enumerate() {
                        if let (Some(d), Some(Some(i))) = (d, from.get(me)) {
                            devs[*i] = Some(d);
                        }
                    }
                }
            }
        }
        Err(Error::Corrupt)
    }

    /// Per [`crate::rescue`]: monta ciò che resta di un pool. Dei superblocchi di tutte le transazioni vale l'ultimo
    /// per i dischi; degli altri servono gli alberi, per riempire i buchi. Rende le radici di ogni volume, dalla
    /// migliore: le transazioni passate, poi gli snapshot. Niente mappe dello spazio: qui non si scrive.
    pub(crate) fn wreck(mut devs: Vec<Option<Box<dyn BlockDevice>>>, seed: &[u8]) -> Result<(Pool, BTreeMap<DsId, Vec<BlockPtr>>), Error> {
        let mut found: Vec<(usize, crate::io::SuperBlock, usize)> = Vec::new();
        for (i, d) in devs.iter_mut().enumerate() {
            if let Some(d) = d {
                found.extend(Io::scan_sbs(d.as_mut()).into_iter().map(|(sb, me)| (i, sb, me)));
            }
        }
        found.sort_by_key(|f| core::cmp::Reverse(f.1.txg));
        let size = |i: usize| devs[i].as_ref().map_or(0, |d| d.blocks());
        found.retain(|f| f.1.devs.get(f.2).is_some_and(|d| d.blocks / 2 <= size(f.0)));
        let guid = found.first().ok_or(Error::NotFound)?.1.guid;
        found.retain(|f| f.1.guid == guid);
        let last = &found[0].1;
        let mut slots: Vec<Option<Box<dyn BlockDevice>>> = (0..last.devs.len()).map(|_| None).collect();
        let mut olds = Vec::new();
        for (i, d) in devs.iter_mut().enumerate() {
            let Some((_, sb, me)) = found.iter().find(|f| f.0 == i) else { continue };
            let Some(sd) = last.devs.get(*me).filter(|d| !d.removed) else { continue };
            if slots[*me].is_none() && sd.guid == sb.devs[*me].guid {
                slots[*me] = d.take();
            } else if sd.rebuilding {
                olds.extend(d.take().map(|d| (*me, d, sb.devs[*me].guid)));
            }
        }
        let sizes: Vec<(u64, [u8; 16])> = last.devs.iter().map(|d| (d.blocks, d.guid)).collect();
        let mut io = Io::new(slots, &sizes, guid, last.txg + 1);
        for (d, sd) in last.devs.iter().enumerate() {
            io.devs[d].tier = sd.tier;
            io.devs[d].removed = sd.removed;
        }
        for (me, d, g) in olds {
            io.recall(me, d, g);
        }
        let mut metas: Vec<BlockPtr> = Vec::new();
        for f in &found {
            if !metas.contains(&f.1.meta) {
                metas.push(f.1.meta);
            }
        }
        // Le tabelle di rilocazione prima di tutto: dicono dove sono finite le radici.
        let mut items: Vec<Vec<(Key, Vec<u8>)>> = Vec::new();
        for m in &metas {
            let mut v = Vec::new();
            btree::gather(&mut io, m, None, (Key::MIN, None), &mut v, &mut Vec::new());
            for (k, v) in &v {
                match k.kind {
                    M_RESHAPE => {
                        if let Ok(p) = dec_raw_ptr(v) {
                            io.reshape.entry((k.off, k.obj & !REMAP_OBJ)).or_insert(p);
                        }
                    }
                    M_REMAP => {
                        let mut r = R::new(v.get(1..).unwrap_or(&[]));
                        if let (Ok(dev), Ok(addr)) = (r.u8(), r.u64()) {
                            io.remap.entry((k.off, k.obj & !REMAP_OBJ)).or_insert(Dva { dev, addr });
                        }
                    }
                    _ => {}
                }
            }
            items.push(v);
        }
        let mut meta = Tree::open(metas[0], Cfg { crypt: None, red: META_RED });
        meta.mend(&mut io, &metas[1..])?;
        let mut infos: BTreeMap<DsId, DsInfo> = BTreeMap::new();
        for (_, v) in meta.range(&mut io, Key::MIN, Key::MAX)?.iter().filter(|(k, _)| k.kind == M_DS) {
            if let Ok(i) = DsInfo::dec(v) {
                infos.insert(i.id, i);
            }
        }
        let mut roots: BTreeMap<DsId, Vec<BlockPtr>> = BTreeMap::new();
        for i in items.iter().flatten().filter(|(k, _)| k.kind == M_DS).filter_map(|(_, v)| DsInfo::dec(v).ok()) {
            let r = roots.entry(i.id).or_default();
            if let Some(p) = i.root.filter(|p| !r.contains(p)) {
                r.push(p);
            }
        }
        // Gli snapshot, dal più recente, e per uno snapshot il volume e gli altri suoi snapshot.
        let mut snaps: Vec<&DsInfo> = infos.values().filter(|i| i.kind == DsKind::Snapshot).collect();
        snaps.sort_by_key(|i| core::cmp::Reverse(i.created_txg));
        for i in infos.values() {
            let of = if i.kind == DsKind::Snapshot { i.origin } else { i.id };
            let more: Vec<BlockPtr> = snaps.iter().filter(|s| s.origin == of).chain(infos.get(&of).iter()).filter_map(|s| s.root).collect();
            let r = roots.entry(i.id).or_default();
            for p in more {
                if !r.contains(&p) {
                    r.push(p);
                }
            }
        }
        for i in infos.values_mut() {
            i.sealed = false; // il sigillo di un volume a pezzi non torna: si legge com'è
            i.root = i.root.or_else(|| roots.get(&i.id).and_then(|r| r.first().copied()));
        }
        let next_ds = infos.keys().last().map_or(1, |k| k.saturating_add(1));
        let mut seedm = Vec::from(seed);
        seedm.extend_from_slice(&io.guid);
        let mounted_txg = last.txg;
        let p = Pool { io, meta, heads: BTreeMap::new(), infos, next_ds, gc_gen: 0, rng: Rng::new(&seedm), now: 0, mounted_txg, exec: Box::new(crate::par::Serial), logging: false, owner: 0, orphans: true, returned: false, mantle: None, queue_max: QUEUE_MAX, compacted: 0, squeezed: None, tiered: TierReport::default(), damaged: Vec::new(), pass: None, replayed: 0, log_lost: false, ahead: Default::default() };
        Ok((p, roots))
    }

    /// Per [`crate::rescue`]: rimette in piedi il volume `ds` (con la chiave già caricata, se è cifrato) e dà un
    /// nome a ciò che l'ha perso. Tutto in memoria.
    pub(crate) fn mend_volume(&mut self, ds: DsId, spare: &[BlockPtr]) -> Result<crate::rescue::Mended, Error> {
        self.head(ds)?;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let mut m = crate::rescue::Mended::default();
        let (holes, lost) = h.t()?.mend(io, spare)?;
        (m.holes, m.lost) = (holes, lost.len());
        h.info.kind = DsKind::Fs;
        // Ogni oggetto dell'albero, un pezzo alla volta.
        let (mut kinds, mut named) = (BTreeMap::new(), BTreeSet::new());
        let mut at = Key::new(ROOT_INO, 0, 0);
        while let Some(k) = h.t()?.next_key(io, &at)?.filter(|k| k.obj < Ino::MAX) {
            let ino = k.obj;
            at = Key::new(ino + 1, 0, 0);
            let names = h.t()?.range(io, Key::new(ino, K_DIRENT, 0), Key::new(ino, K_DIRENT + 1, 0))?;
            named.extend(names.iter().filter_map(|(_, v)| dirents_dec(v).ok()).flatten().map(|d| d.1));
            let st = h.t()?.get(io, &Key::new(ino, K_INODE, 0))?.and_then(|v| Stat::dec(ino, &v).ok());
            let ftype = match st {
                Some(st) => st.ftype,
                None => {
                    // L'inode è perso, ma i nomi o i dati no.
                    let end = h.t()?.range(io, Key::new(ino, K_EXTENT, 0), Key::new(ino, K_EXTENT + 1, 0))?.pop();
                    let (ftype, size) = match end {
                        _ if !names.is_empty() || ino == ROOT_INO => (FileType::Dir, 0),
                        Some((k, v)) => (FileType::File, k.off.saturating_mul(REC as u64).saturating_add(val_ptr(&v).map_or((v.len() as u64).saturating_sub(1), |p| p.lsize as u64))),
                        None => continue,
                    };
                    Self::plant(io, h, ino, ftype, size)?;
                    ftype
                }
            };
            kinds.insert(ino, ftype);
        }
        if !kinds.contains_key(&ROOT_INO) {
            Self::plant(io, h, ROOT_INO, FileType::Dir, 0)?;
            kinds.insert(ROOT_INO, FileType::Dir);
        }
        m.gone = named.iter().filter(|i| !kinds.contains_key(i)).count();
        let loose: Vec<(Ino, FileType)> = kinds.iter().filter(|(i, _)| **i != ROOT_INO && !named.contains(i)).map(|(i, t)| (*i, *t)).collect();
        m.found = loose.len();
        if loose.is_empty() {
            return Ok(m);
        }
        // Un numero libero, anche in un volume falso che usa l'ultimo.
        let dir = (ROOT_INO + 1..).find(|i| !kinds.contains_key(i) && !named.contains(i)).unwrap();
        Self::plant(io, h, dir, FileType::Dir, 0)?;
        let mut name = String::from(crate::rescue::FOUND);
        while Self::dir_lookup(io, h, ROOT_INO, &name)?.is_some() {
            name.push('+');
        }
        Self::dir_add(io, h, ROOT_INO, &name, dir, FileType::Dir)?;
        for (ino, t) in loose {
            let what = match t {
                FileType::Dir => "cartella",
                FileType::File => "file",
                FileType::Symlink => "collegamento",
            };
            Self::dir_add(io, h, dir, &alloc::format!("{what} {ino}"), ino, t)?;
        }
        m.dir = Some(name);
        Ok(m)
    }

    fn plant(io: &mut Io, h: &mut Head, ino: Ino, ftype: FileType, size: u64) -> Result<(), Error> {
        let st = Stat { ino, ftype, mode: 0o700, acl: false, uid: 0, gid: 0, nlink: 2, size, mtime: 0, ctime: 0, crtime: 0, gen: 0, parent: ROOT_INO, zone: 0 };
        h.t()?.insert(io, Key::new(ino, K_INODE, 0), st.enc()).map(drop)
    }

    fn open(mut io: Io, meta_root: BlockPtr, seed: &[u8], rebuild: &[usize], strict: bool) -> Result<Pool, (Error, Io)> {
        let mut meta = Tree::open(meta_root, Cfg { crypt: None, red: META_RED });
        let mut seedm = Vec::from(seed);
        seedm.extend_from_slice(&io.txg.to_le_bytes());
        seedm.extend_from_slice(&io.guid);
        let mut damaged = Vec::new();
        let res = (|| -> Result<(u64, u64, BTreeMap<DsId, DsInfo>), Error> {
            let pr = meta.get(&mut io, &Key::new(0, M_POOL, 0))?.ok_or(Error::Corrupt)?;
            let mut r = R::new(&pr[1..]);
            let next_ds = r.u64()?;
            let gc_gen = r.u64()?;
            // Prima la tabella di rilocazione: le radici dei dataset possono essere state spostate.
            for (k, v) in meta.range(&mut io, Key::new(REMAP_OBJ, 0, 0), Key::MAX)? {
                if k.kind == M_RESHAPE {
                    io.reshape.insert((k.off, k.obj & !REMAP_OBJ), dec_raw_ptr(&v)?);
                    continue;
                }
                if k.kind != M_REMAP {
                    continue;
                }
                let mut r = R::new(&v[1..]);
                let d = Dva { dev: r.u8()?, addr: r.u64()? };
                io.remap.insert((k.off, k.obj & !REMAP_OBJ), d);
            }
            let mut infos = BTreeMap::new();
            for (k, v) in meta.range(&mut io, Key::new(0, M_DS, 0), Key::new(u64::MAX, M_DS, u64::MAX))? {
                // L'intervallo attraversa tutti gli oggetti: si tengono solo i record dei dataset.
                if k.kind != M_DS {
                    continue;
                }
                let i = DsInfo::dec(&v)?;
                // Ogni radice deve essere leggibile: verifica di Merkle prima di accettare la txg.
                // Se nessuna txg va bene, l'ultima si accetta coi dataset illeggibili da parte.
                if let Some(rp) = i.root {
                    if let Err(e) = io.read_clear(&rp) {
                        if strict || e == Error::Io {
                            return Err(e);
                        }
                        damaged.push(i.id);
                    }
                }
                infos.insert(i.id, i);
            }
            Ok((next_ds, gc_gen, infos))
        })();
        let (next_ds, gc_gen, infos) = match res {
            Ok(x) => x,
            Err(e) => return Err((e, io)),
        };
        let mut p = Pool { io, meta, heads: BTreeMap::new(), infos, next_ds, gc_gen, rng: Rng::new(&seedm), now: 0, mounted_txg: 0, exec: Box::new(crate::par::Serial), logging: true, owner: 0, orphans: true, returned: false, mantle: None, queue_max: QUEUE_MAX, compacted: 0, squeezed: None, tiered: TierReport::default(), damaged, pass: None, replayed: 0, log_lost: false, ahead: Default::default() };
        // Un disco sostituito o tornato, senza mappa: la fa il giro che lo rimette in pari. Se però non
        // c'è altro dove scrivere serve subito.
        let (later, now): (Vec<usize>, Vec<usize>) = rebuild.iter().partition(|&&d| p.io.devs[d].top.0 == 0 && p.io.devs[d].active() && !p.io.devs[d].partial);
        let other = (0..p.io.ndevs()).any(|d| p.io.devs[d].usable() && !rebuild.contains(&d));
        let (later, now) = if p.damaged.is_empty() && other { (later, now) } else { (Vec::new(), rebuild.to_vec()) };
        for d in later {
            p.io.start_map(d);
            p.io.devs[d].rebuilding = true;
        }
        if !now.is_empty() {
            if let Err(e) = p.rebuild_spacemaps(&now) {
                return Err((e, p.io));
            }
        }
        Ok(p)
    }

    /// Ricostruisce le space map dei dispositivi indicati dalla raggiungibilità (fsck in linea).
    fn rebuild_spacemaps(&mut self, devs: &[usize]) -> Result<(), Error> {
        // Con dataset danneggiati la raggiungibilità è incompleta: la mappa ricostruita potrebbe
        // dare per liberi i loro blocchi, quindi su quei dischi non si scrive finché si resta così.
        let partial = !self.damaged.is_empty();
        let mut marks = self.mark_from(partial)?;
        // Se non manca nessun disco, ciò che non si legge non tornerà: la mappa va bene così.
        let wait = partial && !self.missing().is_empty();
        for &d in devs {
            self.io.devs[d].partial = wait;
        }
        for &d in devs {
            // La vecchia space map viene sostituita: i suoi blocchi tornano liberi.
            for a in self.io.spacemap_blocks(d) {
                marks[d].set(a, false);
            }
            self.io.mark_all_spacemap_dirty(d);
            self.io.rebuild_spacemap(d, &marks[d]);
        }
        Ok(())
    }

    /// Record nuovi con Zstd invece di LZ (spento di serie): chi ospita il pool lo accende solo se ogni copia
    /// del sistema che può avviarsi sa leggerli. Quelli già scritti si leggono sempre.
    pub fn set_zstd(&mut self, on: bool) {
        self.io.zstd = on;
    }

    /// Quante scritture raccogliere, in byte, prima di mandarle insieme ai dischi (4 MB di serie, 0: nessuna).
    pub fn set_pile(&mut self, bytes: usize) {
        self.io.pile_max = bytes;
    }

    /// Salvataggi nel registro (acceso di serie). Chi ospita il pool lo spegne se può avviarsi una copia del
    /// sistema che non lo conosce: monterebbe il pool senza gli ultimi salvataggi. Spento, `save` è `sync`.
    pub fn set_log(&mut self, on: bool) -> Result<(), Error> {
        self.logging = on;
        if on { Ok(()) } else { self.no_log() }
    }

    /// Lavoro parallelo (compressione, cifratura, impronte): per esempio `par::Threads::new(8)`.
    /// Dataset rimasti illeggibili al montaggio (vedi `mount`).
    pub fn damaged(&self) -> &[DsId] {
        &self.damaged
    }

    pub fn set_executor(&mut self, e: Box<dyn crate::par::Executor>) {
        self.exec = e;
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
        props.parity = props.parity.min(MAX_PARITY as u8);
        let id = self.new_ds_id();
        let guid = self.rng.bytes::<16>();
        let salt = self.rng.bytes::<16>();
        let mut info = DsInfo { id, name: name.into(), kind: DsKind::Fs, root: None, origin: 0, created_txg: self.io.txg, prev_snap: 0, guid, salt, props, crypt: None, dedup_gen: self.gc_gen, target: None, used: Some(0), quota: 0, reserve: 0, nocase: opts.nocase, sealed: false, made: 0, hold: 0, plan: None, linear: Some(0) };
        let mut keys = None;
        if let Some(pass) = opts.passphrase {
            let master = self.rng.bytes::<32>();
            let kdf_salt = self.rng.bytes::<16>();
            let kdf = opts.kdf.unwrap_or(crate::argon2::Params::DEFAULT).check()?;
            let wk = crypto::passphrase_key(pass, &kdf_salt, kdf);
            let (wrapped, tag) = crypto::wrap(&wk, &master);
            info.crypt = Some(CryptInfo { kdf_salt, kdf, wrapped, tag });
            info.salt = Self::seal_salt(&master, &salt);
            keys = Some((Keys::from_master(&master), salt));
        }
        let cfg = ds_cfg(&props, keys.as_ref().map(|k| k.0.clone()), self.io.ndevs());
        let mut head = Head { name_key: name_key(&salt), salt: Some(salt), info, tree: Some(Tree::empty(cfg)), keys: keys.map(|k| k.0), dirty: BTreeMap::new(), dirty_bytes: 0, grow: 0, names: 0, info_dirty: true, v: Vaults::default(), share: None, seal: None, gone: Vec::new() };
        let now = self.now;
        let txg = self.io.txg;
        let t = head.tree.as_mut().unwrap();
        t.insert(&mut self.io, Key::new(0, K_SUPER, 0), u64_val(ROOT_INO + 1))?;
        let root = Stat { ino: ROOT_INO, ftype: FileType::Dir, mode: 0o755, acl: false, uid: 0, gid: 0, nlink: 2, size: 0, mtime: now, ctime: now, crtime: now, gen: txg, parent: ROOT_INO, zone: 0 };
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
    /// Memoria per i record letti (`data`) e per i nodi degli alberi (`nodes`), in byte. Quelli modificati
    /// restano comunque fino alla transazione.
    pub fn set_cache(&mut self, data: usize, nodes: usize) {
        self.io.cache.set_max(data);
        self.io.nodes_max = nodes / (2 * btree::NODE_SIZE);
    }

    /// Letture servite dalla memoria e dal disco, e byte tenuti.
    pub fn cache_stats(&self) -> (u64, u64, usize) {
        (self.io.cache.hits, self.io.cache.misses, self.io.cache.bytes())
    }

    /// Nodi degli alberi in memoria (per le prove).
    pub fn nodes(&self) -> usize {
        self.io.nodes
    }

    fn trim_nodes(&mut self) {
        // Al secondo giro escono anche quelli usati una volta sola dopo il primo, al terzo tutti.
        for all in [false, false, true] {
            let left: usize = self.heads.values_mut().filter_map(|h| h.tree.as_mut()).chain([&mut self.meta]).map(|t| t.shrink(all)).sum();
            self.io.nodes = left;
            if left <= self.io.nodes_max / 4 * 3 {
                break;
            }
        }
    }

    fn head(&mut self, ds: DsId) -> Result<&mut Head, Error> {
        if self.io.nodes > self.io.nodes_max {
            self.trim_nodes();
        }
        if !self.heads.contains_key(&ds) {
            let info = self.infos.get(&ds).ok_or(Error::NotFound)?.clone();
            let enc = info.crypt.is_some();
            let tree = if enc { None } else { Some(Tree::open(info.root.ok_or(Error::Corrupt)?, ds_cfg(&info.goal(), None, self.io.ndevs()))) };
            let nk = name_key(&info.salt);
            let salt = if enc { None } else { Some(info.salt) };
            self.heads.insert(ds, Head { info, tree, keys: None, name_key: nk, salt, dirty: BTreeMap::new(), dirty_bytes: 0, grow: 0, names: 0, info_dirty: false, v: Vaults::default(), share: None, seal: None, gone: Vec::new() });
        }
        Ok(self.heads.get_mut(&ds).unwrap())
    }

    /// Carica la chiave di un dataset cifrato (e dei suoi snapshot e cloni, che la condividono).
    pub fn load_key(&mut self, ds: DsId, pass: &[u8]) -> Result<(), Error> {
        let info = self.infos.get(&ds).ok_or(Error::NotFound)?.clone();
        let c = info.crypt.clone().ok_or(Error::Invalid)?;
        let wk = crypto::passphrase_key(pass, &c.kdf_salt, c.kdf.check()?);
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
        h.tree = Some(Tree::open(h.info.root.ok_or(Error::Corrupt)?, ds_cfg(&h.info.goal(), Some(keys.clone()), ndevs)));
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

    /// Il dataset è cifrato e la sua chiave non è caricata.
    pub fn is_locked(&self, ds: DsId) -> bool {
        self.infos.get(&ds).is_some_and(|i| i.crypt.is_some()) && self.heads.get(&ds).is_none_or(|h| h.keys.is_none())
    }

    /// Dimentica la chiave (dopo aver scritto i dati in sospeso).
    pub fn unload_key(&mut self, ds: DsId) -> Result<(), Error> {
        self.sync()?;
        if self.infos.get(&ds).ok_or(Error::NotFound)?.crypt.is_none() {
            return Err(Error::Invalid);
        }
        self.heads.remove(&ds);
        self.io.cache.clear(); // ci sono i suoi dati in chiaro
        Ok(())
    }

    /// Cambia passphrase: si riavvolge solo la chiave, i dati non si riscrivono.
    pub fn change_key(&mut self, ds: DsId, old: &[u8], new: &[u8]) -> Result<(), Error> {
        let info = self.infos.get(&ds).ok_or(Error::NotFound)?.clone();
        let c = info.crypt.clone().ok_or(Error::Invalid)?;
        let master = crypto::unwrap(&crypto::passphrase_key(old, &c.kdf_salt, c.kdf.check()?), &c.wrapped, &c.tag)?;
        let kdf_salt = self.rng.bytes::<16>();
        let (wrapped, tag) = crypto::wrap(&crypto::passphrase_key(new, &kdf_salt, c.kdf), &master);
        let nc = CryptInfo { kdf_salt, kdf: c.kdf, wrapped, tag };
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
        self.flush_data()?;
        let ids: Vec<DsId> = self.heads.keys().copied().collect();
        self.flush_trees(&ids)?;
        let rec = {
            let mut w = W::new();
            w.u8(VAL_RAW).u64(self.next_ds).u64(self.gc_gen);
            w.0
        };
        if self.meta.get(&mut self.io, &Key::new(0, M_POOL, 0))?.as_deref() != Some(&rec[..]) {
            self.meta.insert(&mut self.io, Key::new(0, M_POOL, 0), rec)?;
        }
        for id in core::mem::take(&mut self.io.remap_dirty) {
            let k = Key::new(REMAP_OBJ | id.1, M_REMAP, id.0);
            match self.io.remap.get(&id).copied() {
                Some(d) => {
                    let mut w = W::new();
                    w.u8(VAL_RAW).u8(d.dev).u64(d.addr);
                    self.meta.insert(&mut self.io, k, w.0)?;
                }
                None => {
                    self.meta.remove(&mut self.io, &k)?;
                }
            }
        }
        for id in core::mem::take(&mut self.io.reshape_dirty) {
            let k = Key::new(REMAP_OBJ | id.1, M_RESHAPE, id.0);
            match self.io.reshape.get(&id) {
                Some(q) => {
                    let v = raw_ptr(q);
                    self.meta.insert(&mut self.io, k, v)?;
                }
                None => {
                    self.meta.remove(&mut self.io, &k)?;
                }
            }
        }
        for p in core::mem::take(&mut self.meta.drops) {
            self.io.free(&p);
        }
        // Un blocco spostato da `Io::rescue` si ritrova grazie a questo albero, che quindi non può contenerne: con
        // più dischi ogni nodo si scrive subito, e chi non riesce sceglie un altro disco.
        let pile = self.io.pile_max;
        if self.io.devs.iter().filter(|s| s.active()).count() > 1 {
            self.io.pile_max = 0;
        }
        let r = crate::btree::commit_all(&mut self.io, &mut [&mut self.meta], &mut [0], &*self.exec);
        self.io.pile_max = pile;
        r?;
        let root = self.meta.root_ptr().ok_or(Error::Corrupt)?;
        self.io.commit(&root)?;
        Ok(())
    }

    // ---------- salvataggi veloci (`log`) ----------

    /// Rende sicuro ciò che è stato fatto ai file fin qui, come `sync`, ma per poche modifiche scrive solo
    /// una voce nel registro. Per tutto il resto (volumi, snapshot, dischi, volumi cifrati, file grandi)
    /// chiude una transazione. Vero se è bastato il registro.
    pub fn save(&mut self) -> Result<bool, Error> {
        if !self.logging {
            return self.sync().map(|_| false);
        }
        // Il registro protegge quanto il volume meglio protetto.
        let want = self.infos.values().map(|i| i.goal()).map(|g| g.copies.max(g.parity + 1) as usize).max().unwrap_or(1);
        self.io.log_copies = want.min(self.io.targets()).clamp(1, crate::log::LOG_COPIES);
        if let Some(b) = self.log_entry()? {
            if b.is_empty() {
                return Ok(true);
            }
            if self.io.log_write(&b) {
                for h in self.heads.values_mut() {
                    if let Some(t) = h.tree.as_mut() {
                        t.touched = Some(BTreeSet::new());
                    }
                    h.gone.clear();
                }
                return Ok(true);
            }
        }
        self.sync()?;
        Ok(false)
    }

    /// C'è qualcosa solo nel registro: una transazione lo vuota, quando il sistema è fermo.
    pub fn logged(&self) -> bool {
        self.io.log.as_ref().is_some_and(|l| !l.is_empty())
    }

    /// Ciò che è cambiato dall'ultimo salvataggio; `None` se il registro non basta.
    fn log_entry(&mut self) -> Result<Option<Vec<u8>>, Error> {
        let ids: Vec<DsId> = self.heads.iter().filter(|(_, h)| h.tree.is_some()).map(|(i, _)| *i).collect();
        for &id in &ids {
            // Anche i dati abbandonati si decidono adesso: i contatori dei blocchi condivisi vanno nella voce.
            self.process_drops(id)?;
        }
        if self.meta.is_dirty() || !self.io.remap_dirty.is_empty() || !self.io.reshape_dirty.is_empty() || self.heads.values().any(|h| h.info_dirty) {
            return Ok(None);
        }
        let room = self.io.log_room().min(LOG_ENTRY_MAX);
        let Pool { io, heads, .. } = self;
        let mut w = W::new();
        for id in ids {
            let h = heads.get_mut(&id).unwrap();
            let Some(keys) = h.t()?.touched.clone() else { return Ok(None) };
            if keys.is_empty() && h.gone.is_empty() {
                continue;
            }
            // Al montaggio la chiave del volume non c'è: la voce non si potrebbe riapplicare.
            if h.keys.is_some() {
                return Ok(None);
            }
            w.u64(id).u32(h.gone.len() as u32);
            for p in &h.gone {
                p.encode(&mut w);
            }
            w.u32(keys.len() as u32);
            for k in keys {
                w.u64(k.obj).u8(k.kind).u64(k.off);
                match h.t()?.get(io, &k)? {
                    // Un blocco nato in questa transazione sul disco non risulta ancora occupato.
                    Some(v) if val_ptr(&v).is_some_and(|p| p.birth >= io.txg) => return Ok(None),
                    Some(v) => {
                        w.u8(1).blob(&v);
                    }
                    None => {
                        w.u8(0);
                    }
                }
                let wait = if k.kind == K_EXTENT { h.dirty.get(&(k.obj, k.off)).cloned() } else { None };
                let (t, b) = match wait {
                    None => (0, Vec::new()),
                    Some(b) if w.0.len() + b.len() > room => return Ok(None),
                    Some(b) => match Self::shape(io, h, k.obj, k.off, b)? {
                        Shape::Orphan => (0, Vec::new()),
                        Shape::Hole => (1, Vec::new()),
                        Shape::Inline(b) => (2, b),
                        Shape::Block(b) => (3, b),
                    },
                };
                w.u8(t).u32(b.len() as u32).bytes(&b);
                if w.0.len() > room {
                    return Ok(None);
                }
            }
        }
        Ok(Some(w.0))
    }

    /// Riapplica le voci del registro e chiude una transazione. Ogni voce riporta gli alberi com'erano
    /// quando si è salvata; i record in attesa si scrivono alla fine, solo nell'ultima versione.
    fn replay(&mut self, log: &[Vec<u8>]) -> Result<(), Error> {
        let mut wait: BTreeMap<(DsId, Key), Shape> = BTreeMap::new();
        for e in log {
            let mut r = R::new(e);
            while r.left() > 0 {
                let ds = r.u64()?;
                self.head(ds)?;
                let Pool { io, heads, .. } = self;
                let h = heads.get_mut(&ds).unwrap();
                h.rw()?;
                for _ in 0..r.u32()? {
                    let p = BlockPtr::decode(&mut r)?;
                    h.info.used = h.info.used.map(|u| u.saturating_sub(p.psize as u64));
                    if p.birth > h.info.prev_snap {
                        io.free(&p);
                    }
                }
                for _ in 0..r.u32()? {
                    let k = Key::new(r.u64()?, r.u8()?, r.u64()?);
                    let v = if r.u8()? == 1 { Some(r.blob()?.to_vec()) } else { None };
                    if v.as_ref().is_some_and(|v| v.is_empty() || (v[0] != VAL_RAW && val_ptr(v).is_none())) {
                        return Err(Error::Corrupt);
                    }
                    h.t()?.restore(io, k, v)?;
                    let (t, n) = (r.u8()?, r.u32()? as usize);
                    let b = r.take(n)?;
                    if n > REC + 64 {
                        return Err(Error::Corrupt);
                    }
                    let s = match t {
                        0 => None,
                        1 => Some(Shape::Hole),
                        2 => Some(Shape::Inline(b.to_vec())),
                        _ => Some(Shape::Block(b.to_vec())),
                    };
                    match s {
                        Some(s) => wait.insert((ds, k), s),
                        None => wait.remove(&(ds, k)),
                    };
                }
            }
        }
        for ((ds, k), s) in wait {
            let Pool { io, heads, .. } = self;
            let h = heads.get_mut(&ds).unwrap();
            if let Some(b) = Self::apply_shape(io, h, k, s)? {
                let mut pr = crate::io::prepare(io.txg, b, 0, KIND_DATA, 0, None, io.method(h.info.props.compress));
                self.place_record(ds, k.obj, k.off, &mut pr)?;
            }
        }
        for h in self.heads.values_mut() {
            h.v = Vaults::default();
        }
        self.sync()
    }

    /// Prima di cambiare i dischi: il registro si svuota e il suo posto si libera.
    fn no_log(&mut self) -> Result<(), Error> {
        if self.io.log.is_some() {
            self.sync()?;
            self.io.drop_log();
            self.io.log_copies = 0;
        }
        Ok(())
    }

    fn flush_head(&mut self, id: DsId) -> Result<(), Error> {
        self.flush_data()?;
        self.flush_trees(&[id])
    }

    /// Scrive i record in attesa di tutti i volumi, prima i più grandi e sempre prima degli alberi: chi ha
    /// bisogno di posti contigui sceglie per primo, e trova quelli contati da [`Pool::fits`]. Ciò che non
    /// si riesce a scrivere resta in attesa.
    fn flush_data(&mut self) -> Result<(), Error> {
        let mut jobs: Vec<(DsId, Ino, u64, Vec<u8>)> = Vec::new();
        let ids: Vec<DsId> = self.heads.iter().filter(|(_, h)| h.tree.is_some() && !h.dirty.is_empty()).map(|(i, _)| *i).collect();
        for &id in &ids {
            let h = self.heads.get_mut(&id).unwrap();
            let recs = core::mem::take(&mut h.dirty);
            h.dirty_bytes = 0;
            for ((ino, rec), buf) in recs {
                if let Some(b) = self.plan_record(id, ino, rec, buf)? {
                    jobs.push((id, ino, rec, b));
                }
            }
        }
        // Compressione, cifratura e impronta dei record: indipendenti, quindi in parallelo.
        let cfg: BTreeMap<DsId, (Option<Keys>, u8)> = ids.iter().map(|i| (*i, { let h = &self.heads[i]; (h.keys.clone(), self.io.method(h.info.props.compress)) })).collect();
        let txg = self.io.txg;
        let mut out: Vec<Option<crate::io::Prepared>> = (0..jobs.len()).map(|_| None).collect();
        {
            let tasks: Vec<crate::par::Job> = jobs
                .iter_mut()
                .zip(out.iter_mut())
                .map(|((id, _, _, b), o)| {
                    let (k, method) = &cfg[id];
                    let b = core::mem::take(b);
                    Box::new(move || *o = Some(crate::io::prepare(txg, b, 0, KIND_DATA, 0, k.as_ref(), *method))) as crate::par::Job
                })
                .collect();
            self.exec.run(tasks);
        }
        let mut all: Vec<_> = jobs.into_iter().zip(out).map(|(j, o)| (j, o.unwrap())).collect();
        all.sort_by_key(|(_, pr)| core::cmp::Reverse(pr.ptr.psize));
        let mut res = Ok(());
        for ((id, ino, rec, _), mut pr) in all {
            if res.is_ok() {
                res = self.place_record(id, ino, rec, &mut pr);
                if res.is_ok() {
                    continue;
                }
            }
            let Pool { io, heads, .. } = self;
            let h = heads.get_mut(&id).unwrap();
            let k = Self::fkeys(io, h, ino)?;
            // Il contenuto sta solo nel blocco preparato.
            let b = vopen(k.as_ref(), rec, crate::io::decode(&pr.ptr, pr.stored, cfg[&id].0.as_ref())?)?;
            h.dirty_bytes += b.len();
            h.dirty.insert((ino, rec), b);
        }
        res.and(self.io.settle())
    }

    /// Scrive gli alberi di questi volumi, tutti insieme, quando i loro record sono già al loro posto.
    fn flush_trees(&mut self, ids: &[DsId]) -> Result<(), Error> {
        for id in ids {
            if self.heads.get(id).ok_or(Error::NotFound)?.tree.is_some() {
                self.process_drops(*id)?;
            }
        }
        let Pool { io, heads, exec, .. } = self;
        let mut trees: Vec<(DsId, &mut Tree)> = heads.iter_mut().filter(|(id, _)| ids.contains(id)).filter_map(|(id, h)| Some((*id, h.tree.as_mut()?))).collect();
        let done: Vec<DsId> = trees.iter().map(|t| t.0).collect();
        let mut spent = alloc::vec![0; done.len()];
        let mut refs: Vec<&mut Tree> = trees.iter_mut().map(|t| &mut *t.1).collect();
        let r = crate::btree::commit_all(io, &mut refs, &mut spent, &**exec);
        // I nodi nati qui sono dei volumi, anche se ci si ferma a metà.
        for (id, n) in done.iter().zip(spent) {
            heads.get_mut(id).unwrap().charge(n);
        }
        r?;
        for id in done {
            let h = self.heads.get_mut(&id).unwrap();
            let root = h.tree.as_ref().and_then(|t| t.root_ptr());
            // Tutto il puntatore: una radice riscritta nella stessa transazione può cadere sullo stesso posto
            // di prima, e cambia solo l'impronta.
            if root != h.info.root {
                h.info.root = root;
                h.info_dirty = true;
            }
            (h.grow, h.names) = (0, 0);
            // Vale come punto di partenza solo se poi la transazione si chiude: se no l'albero del pool
            // resta da scrivere, e `save` se ne accorge.
            h.tree.as_mut().unwrap().touched = Some(BTreeSet::new());
            h.gone.clear();
            if h.info_dirty {
                h.info_dirty = false;
                let v = h.info.enc();
                self.infos.insert(id, h.info.clone());
                self.meta.insert(&mut self.io, Key::new(id, M_DS, 0), v)?;
            }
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
                        let mut refs = refs_dec(&v)?;
                        if let Some(i) = ref_of(&refs, p.birth) {
                            refs[i].0 -= 1;
                            if refs[i].0 < 2 {
                                refs.remove(i);
                            }
                            if refs.is_empty() {
                                t.remove(&mut self.io, &rk)?;
                            } else {
                                t.insert(&mut self.io, rk, refs_enc(&refs))?;
                            }
                            continue;
                        }
                    }
                    let dk = Key::new(0, K_DEDUP, u64::from_le_bytes(p.sum[..8].try_into().unwrap()));
                    if let Some(v) = t.get(&mut self.io, &dk)? {
                        if dec_raw_ptr(&v).map(|q| q.key() == p.key()).unwrap_or(true) {
                            t.remove(&mut self.io, &dk)?;
                        }
                    }
                }
                h.info.used = h.info.used.map(|u| u.saturating_sub(p.psize as u64));
                if p.kind == KIND_DATA {
                    h.gone.push(p);
                }
                if p.birth > prev {
                    self.io.free(&p);
                } else if h.info.linear != Some(0) {
                    self.orphans = true;
                }
                // Altrimenti il blocco appartiene anche a uno snapshot: lo recupera il GC.
            }
        }
    }

    /// Limite e spazio garantito di un volume, in byte dei suoi file (copie, parità e snapshot non
    /// contano). 0: nessuno. Un limite più basso di ciò che c'è già non toglie niente: si può solo
    /// cancellare. Lo spazio garantito non lo può prendere nessun altro volume.
    pub fn set_limits(&mut self, ds: DsId, quota: u64, reserve: u64) -> Result<(), Error> {
        if self.infos.get(&ds).ok_or(Error::NotFound)?.kind != DsKind::Fs || (quota > 0 && reserve > quota) {
            return Err(Error::Invalid);
        }
        self.sync()?;
        let mut i = self.infos[&ds].clone();
        if i.used.is_none() && (quota > 0 || reserve > 0) {
            i.used = Some(self.count_used(i.root)?);
        }
        let more = reserve > i.reserve;
        (i.quota, i.reserve) = (quota, reserve);
        if more && self.headroom(ds) < i.held(self.io.targets()) {
            return Err(Error::NoSpace);
        }
        self.meta.insert(&mut self.io, Key::new(ds, M_DS, 0), i.enc())?;
        if let Some(h) = self.heads.get_mut(&ds) {
            (h.info.used, h.info.quota, h.info.reserve) = (i.used, quota, reserve);
        }
        self.infos.insert(ds, i);
        self.sync()
    }

    /// Il volume smette (o ricomincia) di distinguere le maiuscole nei nomi, file di adesso compresi. Se in
    /// una cartella due nomi diventerebbero lo stesso dice quali e non cambia niente. Le cassaforti devono
    /// essere aperte (`Locked`): i loro nomi stanno sotto un'altra chiave. Gli snapshot restano com'erano.
    pub fn set_nocase(&mut self, ds: DsId, on: bool) -> Result<Option<Clash>, Error> {
        let i = self.infos.get(&ds).ok_or(Error::NotFound)?;
        if i.kind != DsKind::Fs {
            return Err(Error::Invalid);
        }
        if i.nocase == on {
            return Ok(None);
        }
        if i.sealed {
            return Err(Error::ReadOnly);
        }
        self.sync()?;
        // Primo giro: solo lettura. Gli scontri, e quanto c'è da riscrivere.
        let mut dirs = Vec::new();
        let mut bytes = 0u64;
        {
            self.head(ds)?;
            let Pool { io, heads, .. } = self;
            let h = heads.get_mut(&ds).unwrap();
            let mut todo = alloc::vec![(ROOT_INO, String::from("/"))];
            while let Some((dir, path)) = todo.pop() {
                let k = Self::fkeys(io, h, dir)?;
                let mut seen: BTreeMap<String, String> = BTreeMap::new();
                for (_, v) in h.t()?.range(io, Key::new(dir, K_DIRENT, 0), Key::new(dir, K_DIRENT + 1, 0))? {
                    bytes += v.len() as u64 + 32;
                    for (disk, ino, t) in dirents_dec(&v)? {
                        let name = open_name(k.as_ref(), disk)?;
                        if t == FileType::Dir {
                            todo.push((ino, alloc::format!("{}/{}", path.trim_end_matches('/'), name)));
                        }
                        if on {
                            if let Some(a) = seen.insert(fold(&name), name.clone()) {
                                return Ok(Some(Clash { dir: path, a, b: name }));
                            }
                        }
                    }
                }
                dirs.push(dir);
            }
        }
        self.admit(ds, &|_, _| Ok((0, bytes, 0)))?;
        let Pool { io, heads, infos, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        h.names += bytes;
        h.info.nocase = on;
        h.info_dirty = true;
        infos.get_mut(&ds).unwrap().nocase = on;
        for dir in dirs {
            let k = Self::fkeys(io, h, dir)?;
            let mut new: BTreeMap<Key, Vec<(String, Ino, FileType)>> = BTreeMap::new();
            for (old, v) in h.t()?.range(io, Key::new(dir, K_DIRENT, 0), Key::new(dir, K_DIRENT + 1, 0))? {
                for (disk, ino, t) in dirents_dec(&v)? {
                    let s = Self::slot(h, dir, k.clone(), &open_name(k.as_ref(), disk)?);
                    new.entry(s.key).or_default().push((s.disk, ino, t));
                }
                h.rw()?.remove(io, &old)?;
            }
            for (key, list) in new {
                h.rw()?.insert(io, key, dirents_enc(&list))?;
            }
        }
        self.sync()?;
        Ok(None)
    }

    /// Byte di file che si possono ancora scrivere nel volume, circa.
    pub fn available(&self, ds: DsId) -> Result<u64, Error> {
        let i = self.info(ds)?;
        let one = raw_blocks(&i.goal(), 1024, self.io.targets());
        let pool = self.headroom(ds).saturating_mul(1024) / one * BS as u64;
        Ok(match (i.quota, i.used()) {
            (0, _) | (_, None) => pool,
            (q, Some(u)) => pool.min(q.saturating_sub(u)),
        })
    }

    /// Blocchi raggiungibili da una radice, ognuno una volta.
    fn count_used(&mut self, root: Option<BlockPtr>) -> Result<u64, Error> {
        let (mut seen, mut n) = (BTreeSet::new(), 0);
        if let Some(r) = root {
            btree::walk(&mut self.io, &r, &mut |p: &BlockPtr| {
                let new = seen.insert(p.key());
                n += if new { p.psize as u64 } else { 0 };
                new
            })?;
        }
        Ok(n)
    }

    /// Blocchi che il volume `ds` può occupare: liberi, meno il margine per chiudere le transazioni,
    /// ciò che è garantito agli altri e ciò che aspetta di essere scritto.
    fn headroom(&self, ds: DsId) -> u64 {
        let disks = self.io.targets();
        let (free, total) = self.io.space();
        let held: u64 = self.infos.values().filter(|i| i.id != ds && i.reserve > 0).map(|i| i.held(disks)).sum();
        free.saturating_sub(margin(total) + held + self.waiting())
    }

    /// Blocchi che servono (per eccesso) per ciò che aspetta di essere scritto.
    fn waiting(&self) -> u64 {
        let disks = self.io.targets();
        let one = |h: &Head| raw_blocks(&h.info.goal(), blocks(h.dirty_bytes as u64) + h.dirty.len() as u64, disks) + blocks(h.names) * MAX_COPIES as u64;
        self.heads.values().filter(|h| h.dirty_bytes > 0 || h.names > 0).map(one).sum()
    }

    /// Blocchi che gli alberi hanno lasciato e che tornano liberi quando si scrivono (per eccesso: qualcuno
    /// può servire ancora a uno snapshot).
    fn left(&self) -> u64 {
        self.heads.values().filter_map(|h| h.tree.as_ref()).flat_map(|t| t.drops.iter()).map(|p| p.dva_blocks() * p.dvas().len() as u64).sum()
    }

    /// I liberi bastano anche come forma: `big` record grandi in più (e quelli in attesa) vogliono posti
    /// contigui, uno per colonna, e gli alberi ne vogliono di piccoli. `need`: blocchi in più.
    fn fits(&self, goal: &Props, big: u64, need: u64) -> bool {
        // Un record grande passa i `BIG` byte, quindi quelli in attesa non sono più di così.
        let wait = |h: &Head| (h.dirty_bytes / BIG).min(h.dirty.len()) as u64;
        let mut all: Vec<(Props, u64)> = self.heads.values().map(|h| (h.info.goal(), wait(h))).filter(|x| x.1 > 0).collect();
        all.push((*goal, big));
        // In una cassaforte il record ha anche il sigillo: un blocco in più.
        let rec = (REC / BS) as u64 + 1;
        let copies = |p: &Props| p.copies.max(p.parity + 1) as u64;
        // Posti che servono, come se fossero tutti copie intere: se ci sono non serve altro.
        let whole: u64 = all.iter().map(|(p, n)| n * copies(p)).sum();
        if whole > 0 && self.io.runs(rec, whole, |r| r.iter().sum::<u64>()) < whole {
            // Un volume con la parità può avere stripe più strette dei suoi record.
            let n: u64 = all.iter().map(|x| x.1).sum();
            let (m, c) = all.iter().filter(|x| x.1 > 0).fold((0, 0), |(m, c), (p, _)| (m.max(p.parity as u64), c.max(if p.parity == 0 { p.copies as u64 } else { 0 })));
            let disks = self.io.targets() as u64;
            let ok = m > 0 && c == 0 && (1..=disks.saturating_sub(m).min(MAX_DVAS as u64 - m)).rev().any(|k| {
                let col = (rec + k - 1) / k;
                self.io.runs(col, n, |r| r.iter().map(|r| (*r).min(n)).sum::<u64>()) >= n * (k + m)
            });
            if !ok {
                return false;
            }
        }
        let node = (NODE_SIZE / BS) as u64;
        // Un record grande porta via un posto da nodo in più di quelli che riempie.
        let nodes = (margin(self.io.space().1) / 2 + self.waiting() + need) / node + whole;
        self.io.runs(node, nodes, |r| r.iter().sum::<u64>()) >= nodes
    }

    /// Una modifica entra solo se ci starà quando si scrive: scoprirlo dopo vorrebbe dire perderla, e un
    /// pool pieno fino in fondo non riuscirebbe più nemmeno a cancellare. `cost` dà i byte di cui
    /// cresce il volume, quelli da scrivere e i record grandi; cambia dopo un `sync`.
    fn admit(&mut self, ds: DsId, cost: &dyn Fn(&mut Io, &mut Head) -> Result<(u64, u64, u64), Error>) -> Result<(), Error> {
        let (mut tries, mut squeezes) = (0, 0);
        loop {
            self.head(ds)?;
            let Pool { io, heads, .. } = self;
            let h = heads.get_mut(&ds).unwrap();
            h.rw()?;
            let (grow, raw, big) = cost(io, h)?;
            // Ciò che aspetta è contato per eccesso (non è ancora compresso): scritto, si sa quanto è.
            let over = grow > 0 && h.info.quota > 0 && h.info.used().unwrap_or(0) + h.grow + grow > h.info.quota;
            if over && (h.grow == 0 || tries > 0) {
                return Err(Error::Quota);
            }
            let goal = h.info.goal();
            let need = raw_blocks(&goal, blocks(raw), io.targets());
            let room = self.headroom(ds);
            if !over && room >= need && self.fits(&goal, big, need) {
                self.heads.get_mut(&ds).unwrap().grow += grow;
                return Ok(());
            }
            // Lo spazio appena lasciato torna libero dopo la quarantena.
            let coming = self.io.in_flight() + self.left() + self.waiting();
            if tries == 3 || (!over && coming == 0) || (!over && room + coming < need) {
                // Prima di dire che è pieno: può esserci spazio che nessuno tiene più.
                if core::mem::take(&mut self.orphans) && self.may_leak() {
                    self.gc()?;
                    tries = 0;
                    continue;
                }
                // I liberi bastano ma sono a pezzetti: se il giro è breve si compatta subito.
                let (free, total) = self.io.space();
                let txg = self.io.txg;
                if !over && room >= need && total - free < SQUEEZE_MAX && self.squeezed.is_none_or(|t| txg > t + 64) {
                    squeezes += 1;
                    if squeezes <= 8 && self.compact()? > 0 {
                        tries = 0;
                        continue;
                    }
                    self.squeezed = Some(self.io.txg);
                }
                return Err(Error::NoSpace);
            }
            self.sync()?;
            tries += 1;
        }
    }

    /// Come [`Pool::admit`] per nomi e attributi: `n` byte.
    fn admit_names(&mut self, ds: DsId, n: u64) -> Result<(), Error> {
        self.admit(ds, &|_, _| Ok((n, n, 0)))?;
        self.heads.get_mut(&ds).unwrap().names += n;
        Ok(())
    }

    /// Quanto cresce il volume e quanto si scrive mettendo `len` byte a `off`.
    fn write_cost(io: &mut Io, h: &mut Head, ino: Ino, off: u64, len: usize) -> Result<(u64, u64, u64), Error> {
        let (mut grow, mut raw, mut big) = (0, 0, 0);
        let end = off.checked_add(len as u64).ok_or(Error::TooBig)?;
        let up = |n: usize| blocks(n as u64) * BS as u64;
        for rec in off / REC as u64..blocks_of(end) {
            let need = (end - rec * REC as u64).min(REC as u64) as usize;
            if let Some(b) = h.dirty.get(&(ino, rec)) {
                let more = up(b.len().max(need)) - up(b.len());
                (grow, raw) = (grow + more, raw + more);
                big += (b.len() <= BIG && need > BIG) as u64;
                continue;
            }
            let v = h.t()?.get(io, &Key::new(ino, K_EXTENT, rec))?;
            let old = v.as_deref().and_then(val_ptr);
            let had = old.map_or(v.map_or(0, |v| v.len() - 1), |p| p.lsize as usize);
            let new = up(had.max(need));
            raw += new;
            big += (new > BIG as u64) as u64;
            // Il blocco di prima si libera, se non serve anche a un altro file.
            let back = match old {
                Some(p) if h.info.quota > 0 && h.t()?.get(io, &Key::new(0, K_REFCNT, p.id()))?.is_none() => p.psize as u64 * BS as u64,
                _ => 0,
            };
            grow += new.saturating_sub(back);
        }
        Ok((grow, raw, big))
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
        if Self::has_limits(io, h)? {
            let old = h.t()?.get(io, &Key::new(st.ino, K_INODE, 0))?.map(|v| Stat::dec(st.ino, &v)).transpose()?;
            Self::count(io, h, old.as_ref(), Some(st))?;
        }
        h.rw()?.insert(io, Key::new(st.ino, K_INODE, 0), st.enc())?;
        Ok(())
    }

    // ================= limiti di cartelle e utenti =================

    fn has_limits(io: &mut Io, h: &mut Head) -> Result<bool, Error> {
        if h.v.limits.is_none() {
            h.v.limits = Some(!h.t()?.range(io, Key::new(0, K_LIMIT, 0), Key::new(0, K_LIMIT + 1, 0))?.is_empty());
        }
        Ok(h.v.limits == Some(true))
    }

    fn limit_in(io: &mut Io, h: &mut Head, id: u64) -> Result<Option<Limit>, Error> {
        h.t()?.get(io, &Key::new(0, K_LIMIT, id))?.map(|v| Limit::dec(id, &v)).transpose()
    }

    /// Le cartelle con un limite che contano i file di `zone`, lei per prima.
    fn chain(io: &mut Io, h: &mut Head, mut zone: Ino) -> Result<Vec<Limit>, Error> {
        let mut out = Vec::new();
        // Spostandole, le cartelle annidate possono superare `LIMIT_DEPTH`; un anello c'è solo su un disco falso.
        while zone != 0 && out.len() < 256 {
            let Some(l) = Self::limit_in(io, h, lim_dir(zone))? else { break };
            out.push(l);
            zone = l.up;
        }
        Ok(out)
    }

    /// Mette in conto `d` byte alla cartella `zone` e a quelle che la contengono.
    fn count_zone(io: &mut Io, h: &mut Head, zone: Ino, d: i64) -> Result<(), Error> {
        if d == 0 {
            return Ok(());
        }
        for l in Self::chain(io, h, zone)? {
            Self::count_one(io, h, l, d)?;
        }
        Ok(())
    }

    fn count_one(io: &mut Io, h: &mut Head, mut l: Limit, d: i64) -> Result<(), Error> {
        l.used = l.used.saturating_add_signed(d);
        let id = match l.of {
            LimitOf::Dir(i) => lim_dir(i),
            LimitOf::User(u) => lim_user(u),
        };
        h.rw()?.insert(io, Key::new(0, K_LIMIT, id), l.enc())?;
        Ok(())
    }

    /// Un file passa da `old` a `new` (`None`: non c'è).
    fn count(io: &mut Io, h: &mut Head, old: Option<&Stat>, new: Option<&Stat>) -> Result<(), Error> {
        let of = |s: Option<&Stat>| s.map_or((0, None, 0), |s| (s.zone, Some(s.uid), s.size as i64));
        let ((z0, u0, n0), (z1, u1, n1)) = (of(old), of(new));
        if z0 == z1 {
            Self::count_zone(io, h, z0, n1 - n0)?;
        } else {
            Self::count_zone(io, h, z1, n1)?;
            Self::count_zone(io, h, z0, -n0)?;
        }
        let user = if u0 == u1 { [(u0, n1 - n0), (None, 0)] } else { [(u1, n1), (u0, -n0)] };
        for (u, d) in user {
            if let (Some(u), true) = (u, d != 0) {
                if let Some(l) = Self::limit_in(io, h, lim_user(u))? {
                    Self::count_one(io, h, l, d)?;
                }
            }
        }
        Ok(())
    }

    /// Il file può diventare di `size` byte? Chi è già oltre il limite può solo calare.
    fn may_grow(io: &mut Io, h: &mut Head, st: &Stat, size: u64) -> Result<(), Error> {
        if size > i64::MAX as u64 {
            return Err(Error::TooBig);
        }
        if size <= st.size || !Self::has_limits(io, h)? {
            return Ok(());
        }
        let mut all = Self::chain(io, h, st.zone)?;
        all.extend(Self::limit_in(io, h, lim_user(st.uid))?);
        let more = size - st.size;
        if all.iter().any(|l| l.used.saturating_add(more) > l.max) { Err(Error::Quota) } else { Ok(()) }
    }

    /// `may_grow` per un inode.
    fn grows(&mut self, ds: DsId, ino: Ino, size: u64) -> Result<(), Error> {
        self.head(ds)?;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        if !Self::has_limits(io, h)? {
            return Ok(());
        }
        let st = Self::stat_in(io, h, ino)?;
        Self::may_grow(io, h, &st, size)
    }

    /// Gli inode da `ino` in giù, ognuno una volta. Non entra nelle cartelle con un limite loro, che dà a
    /// parte, a meno che sia `all`. `Invalid` se un file ha un altro nome fuori di qui: non si saprebbe di
    /// chi è.
    fn below(io: &mut Io, h: &mut Head, ino: Ino, all: bool) -> Result<(Vec<Ino>, Vec<Ino>), Error> {
        let (mut out, mut own, mut linked, mut dirs) = (Vec::new(), Vec::new(), BTreeMap::new(), BTreeSet::new());
        let mut todo = alloc::vec![ino];
        while let Some(i) = todo.pop() {
            let st = Self::stat_in(io, h, i)?;
            if !all && i != ino && Self::limit_in(io, h, lim_dir(i))?.is_some() {
                own.push(i);
                continue;
            }
            if st.ftype != FileType::Dir && st.nlink > 1 {
                let left = linked.entry(i).or_insert(st.nlink);
                *left = left.saturating_sub(1);
                if *left + 1 != st.nlink {
                    continue;
                }
            }
            out.push(i);
            if st.ftype == FileType::Dir {
                if !dirs.insert(i) {
                    return Err(Error::Corrupt);
                }
                for (_, v) in h.t()?.range(io, Key::new(i, K_DIRENT, 0), Key::new(i, K_DIRENT + 1, 0))? {
                    todo.extend(dirents_dec(&v)?.into_iter().map(|(_, i, _)| i));
                }
            }
        }
        if !all && linked.values().any(|n| *n > 0) {
            return Err(Error::Invalid);
        }
        Ok((out, own))
    }

    /// Lo spazio per riscrivere `n` inode.
    fn admit_inodes(&mut self, ds: DsId, n: usize) -> Result<(), Error> {
        let bytes = n as u64 * INODE_COST;
        self.admit(ds, &|_, _| Ok((0, bytes, 0)))?;
        self.heads.get_mut(&ds).unwrap().names += bytes;
        Ok(())
    }

    /// `ino` e ciò che contiene passano sotto la cartella con un limite `to` (0: nessuna).
    fn move_zone(io: &mut Io, h: &mut Head, (all, own): &(Vec<Ino>, Vec<Ino>), to: Ino) -> Result<(), Error> {
        for i in all {
            let mut st = Self::stat_in(io, h, *i)?;
            if st.zone != to {
                st.zone = to;
                Self::put_stat(io, h, &st)?;
            }
        }
        for i in own {
            let l = Self::limit_in(io, h, lim_dir(*i))?.ok_or(Error::Corrupt)?;
            if l.up != to {
                Self::count_zone(io, h, to, l.used as i64)?;
                Self::count_zone(io, h, l.up, -(l.used as i64))?;
                Self::count_one(io, h, Limit { up: to, ..l }, 0)?;
            }
        }
        Ok(())
    }

    /// I limiti di cartelle e utenti del volume, con quanto occupano.
    pub fn limits(&mut self, ds: DsId) -> Result<Vec<Limit>, Error> {
        self.head(ds)?;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        h.t()?.range(io, Key::new(0, K_LIMIT, 0), Key::new(0, K_LIMIT + 1, 0))?.iter().map(|(k, v)| Limit::dec(k.off, v)).collect()
    }

    /// Limite della cartella `path`, in byte dei file che contiene a ogni livello; 0 lo toglie. Uno più
    /// basso di ciò che c'è già non toglie niente: si può solo cancellare. Una cartella con un limite può
    /// stare dentro un'altra: valgono tutti e due.
    pub fn set_dir_limit(&mut self, ds: DsId, path: &str, max: u64) -> Result<(), Error> {
        let ino = self.lookup(ds, path)?;
        if max > i64::MAX as u64 {
            return Err(Error::Invalid);
        }
        let list = {
            let Pool { io, heads, .. } = self;
            let h = heads.get_mut(&ds).unwrap();
            h.rw()?;
            let st = Self::stat_in(io, h, ino)?;
            // Per la radice c'è il limite del volume.
            if st.ftype != FileType::Dir || ino == ROOT_INO {
                return Err(Error::Invalid);
            }
            match Self::limit_in(io, h, lim_dir(ino))? {
                Some(l) if max > 0 => return Self::count_one(io, h, Limit { max, ..l }, 0),
                None if max == 0 => return Ok(()),
                None if Self::chain(io, h, st.zone)?.len() >= LIMIT_DEPTH => return Err(Error::TooBig),
                _ => {}
            }
            Self::below(io, h, ino, false)?
        };
        self.admit_inodes(ds, list.0.len() + list.1.len())?;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        if max > 0 {
            let up = Self::stat_in(io, h, ino)?.zone;
            h.v.limits = Some(true);
            Self::count_one(io, h, Limit { of: LimitOf::Dir(ino), max, used: 0, up }, 0)?;
            return Self::move_zone(io, h, &list, ino);
        }
        let up = Self::limit_in(io, h, lim_dir(ino))?.ok_or(Error::Corrupt)?.up;
        Self::move_zone(io, h, &list, up)?;
        h.rw()?.remove(io, &Key::new(0, K_LIMIT, lim_dir(ino)))?;
        h.v.limits = None;
        Ok(())
    }

    /// Limite dei file di un utente nel volume (`Pool::set_owner`); 0 lo toglie.
    pub fn set_user_limit(&mut self, ds: DsId, uid: u32, max: u64) -> Result<(), Error> {
        if max > i64::MAX as u64 {
            return Err(Error::Invalid);
        }
        self.admit_names(ds, 64)?;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        h.rw()?;
        let used = match Self::limit_in(io, h, lim_user(uid))? {
            Some(l) => l.used,
            None => {
                let mut n = 0u64;
                for i in Self::below(io, h, ROOT_INO, true)?.0 {
                    let st = Self::stat_in(io, h, i)?;
                    n = n.saturating_add(if st.uid == uid { st.size } else { 0 });
                }
                n
            }
        };
        if max == 0 {
            h.rw()?.remove(io, &Key::new(0, K_LIMIT, lim_user(uid)))?;
            h.v.limits = None;
            return Ok(());
        }
        h.v.limits = Some(true);
        Self::count_one(io, h, Limit { of: LimitOf::User(uid), max, used, up: 0 }, 0)
    }

    /// Di chi sono i file che nascono da ora in poi. 0: di chi è la cartella dove nascono.
    pub fn set_owner(&mut self, uid: u32) {
        self.owner = uid;
    }

    /// Dà a `uid` una cartella e ciò che contiene, tranne quello che è già di qualcuno. Se la cartella è già sua
    /// non guarda altro.
    pub fn give(&mut self, ds: DsId, path: &str, uid: u32) -> Result<(), Error> {
        let ino = self.lookup(ds, path)?;
        if self.stat(ds, ino)?.uid == uid {
            return Ok(());
        }
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let (all, zones) = Self::below(io, h, ino, true)?;
        // La cartella per ultima: se ci si ferma a metà, la volta dopo si riprende.
        for i in all.into_iter().chain(zones).filter(|i| *i != ino).chain([ino]) {
            let st = Self::stat_in(io, h, i)?;
            if st.uid == 0 || i == ino {
                Self::put_stat(io, h, &Stat { uid, ..st })?;
            }
        }
        Ok(())
    }

    /// Le zone e i conti che i file dicono davvero, per ogni inode e per ogni limite.
    fn true_limits(io: &mut Io, h: &mut Head) -> Result<(Vec<(Ino, Ino)>, BTreeMap<u64, Limit>), Error> {
        let mut lims: BTreeMap<u64, Limit> = BTreeMap::new();
        for (k, v) in h.t()?.range(io, Key::new(0, K_LIMIT, 0), Key::new(0, K_LIMIT + 1, 0))? {
            lims.insert(k.off, Limit { used: 0, up: 0, ..Limit::dec(k.off, &v)? });
        }
        let (mut zones, mut linked, mut dirs) = (Vec::new(), BTreeSet::new(), BTreeSet::new());
        let mut todo = alloc::vec![(ROOT_INO, 0)];
        while let Some((i, up)) = todo.pop() {
            let st = Self::stat_in(io, h, i)?;
            let mut zone = up;
            if st.ftype != FileType::Dir {
                if st.nlink > 1 && !linked.insert(i) {
                    continue;
                }
            } else if !dirs.insert(i) {
                return Err(Error::Corrupt);
            } else if let Some(l) = lims.get_mut(&lim_dir(i)) {
                (l.up, zone) = (up, i);
            }
            if st.zone != zone {
                zones.push((i, zone));
            }
            if let Some(l) = lims.get_mut(&lim_user(st.uid)) {
                l.used = l.used.saturating_add(st.size);
            }
            if let Some(l) = lims.get_mut(&lim_dir(zone)).filter(|_| zone != 0) {
                l.used = l.used.saturating_add(st.size);
            }
            if st.ftype == FileType::Dir {
                for (_, v) in h.t()?.range(io, Key::new(i, K_DIRENT, 0), Key::new(i, K_DIRENT + 1, 0))? {
                    todo.extend(dirents_dec(&v)?.into_iter().map(|(_, i, _)| (i, zone)));
                }
            }
        }
        // Ogni cartella ha contato i suoi: si sommano a quelle sopra.
        let own: Vec<Limit> = lims.values().filter(|l| matches!(l.of, LimitOf::Dir(_))).copied().collect();
        for l in own {
            let (mut up, mut n) = (l.up, 0);
            while up != 0 && n < 256 {
                let Some(o) = lims.get_mut(&lim_dir(up)) else { break };
                o.used = o.used.saturating_add(l.used);
                (up, n) = (o.up, n + 1);
            }
        }
        Ok((zones, lims))
    }

    /// Rifà i conti dei limiti dai file che ci sono. Serve dopo che un sistema più vecchio, che non li
    /// conosce, ha scritto nel volume. Dice se qualcosa era sbagliato.
    pub fn recount_limits(&mut self, ds: DsId) -> Result<bool, Error> {
        let (zones, lims) = {
            self.head(ds)?;
            let Pool { io, heads, .. } = self;
            let h = heads.get_mut(&ds).unwrap();
            if h.rw().is_err() || !Self::has_limits(io, h)? {
                return Ok(false);
            }
            Self::true_limits(io, h)?
        };
        self.admit_inodes(ds, zones.len() + lims.len())?;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        for (i, zone) in &zones {
            let mut st = Self::stat_in(io, h, *i)?;
            st.zone = *zone;
            h.rw()?.insert(io, Key::new(*i, K_INODE, 0), st.enc())?;
        }
        let mut wrong = !zones.is_empty();
        for (id, mut l) in lims {
            // La cartella non c'è più: con lei se ne va il limite.
            if let LimitOf::Dir(i) = l.of {
                if h.t()?.get(io, &Key::new(i, K_INODE, 0))?.is_none() {
                    h.rw()?.remove(io, &Key::new(0, K_LIMIT, id))?;
                    (h.v.limits, wrong) = (None, true);
                    continue;
                }
            }
            l.used = l.used.min(i64::MAX as u64);
            if Self::limit_in(io, h, id)? != Some(l) {
                wrong = true;
                Self::count_one(io, h, l, 0)?;
            }
        }
        Ok(wrong)
    }

    /// Record di cassaforte dell'inode (lettura evitata se il dataset non ne ha).
    fn vinfo(io: &mut Io, h: &mut Head, ino: Ino) -> Result<Option<Vec<u8>>, Error> {
        if h.v.any.is_none() {
            h.v.any = Some(h.t()?.get(io, &Key::new(0, K_VAULT, 0))?.is_some());
        }
        if h.v.any == Some(false) {
            return Ok(None);
        }
        h.t()?.get(io, &Key::new(ino, K_VAULT, 0))
    }

    /// Cassaforte di appartenenza (0: nessuna).
    fn vault_of(io: &mut Io, h: &mut Head, ino: Ino) -> Result<u64, Error> {
        Self::vinfo(io, h, ino)?.map_or(Ok(0), |v| R::new(&v[1..]).u64())
    }

    /// Chiavi del file (o dei nomi della cartella) in una cassaforte; `Locked` se è chiusa.
    fn fkeys(io: &mut Io, h: &mut Head, ino: Ino) -> Result<Option<Keys>, Error> {
        let Some(v) = Self::vinfo(io, h, ino)? else { return Ok(None) };
        let mut r = R::new(&v[1..]);
        let m = *h.v.open.get(&r.u64()?).ok_or(Error::Locked)?;
        Ok(Some(Keys::from_master(&blake3::keyed(&m, r.take(16)?))))
    }

    fn slot(h: &Head, dir: Ino, keys: Option<Keys>, name: &str) -> Slot {
        let disk = seal_name(keys.as_ref(), name);
        let fold = h.info.nocase.then(|| fold(name));
        // La chiave viene dalla forma ripiegata, cifrata anch'essa: non dice niente del nome.
        let hash = match &fold {
            Some(f) => h.name_hash(seal_name(keys.as_ref(), f).as_bytes()),
            None => h.name_hash(disk.as_bytes()),
        };
        Slot { key: Key::new(dir, K_DIRENT, hash), disk, keys, fold }
    }

    /// Un file entra in una cartella solo se è della stessa cassaforte (o ne è la radice): i
    /// contenuti non cambiano chiave con uno spostamento (come `EXDEV` di fscrypt: si copia).
    fn same_vault(io: &mut Io, h: &mut Head, ino: Ino, dir: Ino) -> Result<(), Error> {
        let v = Self::vault_of(io, h, ino)?;
        if v != ino && v != Self::vault_of(io, h, dir)? {
            return Err(Error::Invalid);
        }
        Ok(())
    }

    fn dir_lookup(io: &mut Io, h: &mut Head, dir: Ino, name: &str) -> Result<Option<(Ino, FileType)>, Error> {
        let k = Self::fkeys(io, h, dir)?;
        let s = Self::slot(h, dir, k, name);
        let Some(v) = h.t()?.get(io, &s.key)? else { return Ok(None) };
        for e in dirents_dec(&v)? {
            if s.is(&e.0)? {
                return Ok(Some((e.1, e.2)));
            }
        }
        Ok(None)
    }

    fn dir_add(io: &mut Io, h: &mut Head, dir: Ino, name: &str, ino: Ino, t: FileType) -> Result<(), Error> {
        let k = Self::fkeys(io, h, dir)?;
        let s = Self::slot(h, dir, k, name);
        let tree = h.rw()?;
        let mut list = match tree.get(io, &s.key)? {
            Some(v) => dirents_dec(&v)?,
            None => Vec::new(),
        };
        for e in &list {
            if s.is(&e.0)? {
                return Err(Error::Exists);
            }
        }
        list.push((s.disk, ino, t));
        tree.insert(io, s.key, dirents_enc(&list))?;
        Ok(())
    }

    fn dir_remove(io: &mut Io, h: &mut Head, dir: Ino, name: &str) -> Result<(), Error> {
        let k = Self::fkeys(io, h, dir)?;
        let s = Self::slot(h, dir, k, name);
        let tree = h.rw()?;
        let mut list = dirents_dec(&tree.get(io, &s.key)?.ok_or(Error::NotFound)?)?;
        let mut at = None;
        for (i, e) in list.iter().enumerate() {
            if s.is(&e.0)? {
                at = Some(i);
            }
        }
        list.remove(at.ok_or(Error::NotFound)?);
        if list.is_empty() {
            tree.remove(io, &s.key)?;
        } else {
            tree.insert(io, s.key, dirents_enc(&list))?;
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
        h.trusted()?;
        Self::resolve(io, h, &split_path(path))
    }

    pub fn stat(&mut self, ds: DsId, ino: Ino) -> Result<Stat, Error> {
        self.head(ds)?;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        h.trusted()?;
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
        let (dir, mut dst, acl) = {
            let Pool { io, heads, .. } = self;
            let h = heads.get_mut(&ds).unwrap();
            let dir = Self::resolve(io, h, &parts)?;
            let dst = Self::stat_in(io, h, dir)?;
            let acl = acl::inherit(&Self::acl_in(io, h, &dst)?);
            (dir, dst, acl)
        };
        self.admit_names(ds, INODE_COST + (name.len() + acl.len() * 10) as u64)?;
        let Pool { io, heads, rng, owner, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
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
        let st = Stat { ino, ftype: t, mode, acl: false, uid: if *owner > 0 { *owner } else { dst.uid }, gid: 0, nlink, size: 0, mtime: now, ctime: now, crtime: now, gen: txg, parent: dir, zone: dst.zone };
        Self::put_acl(io, h, st, &acl)?;
        // Dentro una cassaforte il figlio ne fa parte, con un nonce (quindi una chiave) suo.
        let vault = Self::vault_of(io, h, dir)?;
        if vault != 0 {
            let mut w = W::new();
            w.u8(VAL_RAW).u64(vault).bytes(&rng.bytes::<16>());
            h.rw()?.insert(io, Key::new(ino, K_VAULT, 0), w.0)?;
        }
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
        if target.len() > LINK_MAX {
            return Err(Error::TooBig);
        }
        let ino = self.make(ds, path, FileType::Symlink, 0o777)?;
        if let Err(e) = self.write(ds, ino, 0, target.as_bytes()) {
            self.unlink(ds, path)?;
            return Err(e);
        }
        Ok(ino)
    }

    pub fn readlink(&mut self, ds: DsId, path: &str) -> Result<String, Error> {
        let ino = self.lookup(ds, path)?;
        let st = self.stat(ds, ino)?;
        if st.ftype != FileType::Symlink || st.size > LINK_MAX as u64 {
            return Err(Error::Invalid);
        }
        String::from_utf8(self.read(ds, ino, 0, LINK_MAX)?).map_err(|_| Error::Corrupt)
    }

    /// Nuovo nome per un file esistente (hard link).
    pub fn link(&mut self, ds: DsId, existing: &str, new: &str) -> Result<(), Error> {
        let ino = self.lookup(ds, existing)?;
        let (parts, name) = parent_and_name(new)?;
        self.admit_names(ds, name.len() as u64)?;
        let Pool { io, heads, now, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let mut st = Self::stat_in(io, h, ino)?;
        if st.ftype == FileType::Dir {
            return Err(Error::IsDir);
        }
        let dir = Self::resolve(io, h, &parts)?;
        Self::same_vault(io, h, ino, dir)?;
        // Tutti i nomi di un file stanno sotto lo stesso limite: se no non si saprebbe chi lo conta.
        if Self::has_limits(io, h)? && Self::stat_in(io, h, dir)?.zone != st.zone {
            return Err(Error::Invalid);
        }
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
        let k = Self::fkeys(io, h, dir)?;
        let mut out = Vec::new();
        for (_, v) in h.t()?.range(io, Key::new(dir, K_DIRENT, 0), Key::new(dir, K_DIRENT + 1, 0))? {
            for (name, ino, ftype) in dirents_dec(&v)? {
                out.push(DirEntry { name: open_name(k.as_ref(), name)?, ino, ftype });
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    /// Elimina l'inode e tutto ciò che gli appartiene (record, attributi).
    fn destroy_inode(io: &mut Io, h: &mut Head, ino: Ino, acl: bool) -> Result<(), Error> {
        if Self::has_limits(io, h)? {
            let st = Self::stat_in(io, h, ino)?;
            Self::count(io, h, Some(&st), None)?;
            if h.rw()?.remove(io, &Key::new(0, K_LIMIT, lim_dir(ino)))?.is_some() {
                h.v.limits = None;
            }
        }
        let t = h.rw()?;
        if acl {
            t.remove(io, &Key::new(ino, K_ACL, 0))?;
        }
        for kind in [K_EXTENT, K_XATTR, K_VAULT, K_INODE] {
            for (k, _) in t.range(io, Key::new(ino, kind, 0), Key::new(ino, kind, u64::MAX))? {
                t.remove(io, &k)?;
            }
            t.remove(io, &Key::new(ino, kind, u64::MAX))?;
        }
        let keys: Vec<(Ino, u64)> = h.dirty.range((ino, 0)..=(ino, u64::MAX)).map(|(k, _)| *k).collect();
        for k in keys {
            if let Some(b) = h.dirty.remove(&k) {
                h.dirty_bytes -= b.len();
                h.t()?.touch(Key::new(ino, K_EXTENT, k.1));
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
            Self::destroy_inode(io, h, ino, st.acl)?;
            dst.nlink -= 1;
        } else {
            Self::dir_remove(io, h, dir, name)?;
            st.nlink -= 1;
            if st.nlink == 0 {
                Self::destroy_inode(io, h, ino, st.acl)?;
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

    /// Se spostando il file (o la cartella) cambia chi ne conta lo spazio: ciò che si sposta e la cartella con
    /// un limite dove va. Controlla che ci stia, e che ci sia lo spazio per riscrivere gli inode.
    #[allow(clippy::type_complexity)]
    fn other_zone(&mut self, ds: DsId, fp: &[&str], name: &str, tp: &[&str]) -> Result<Option<((Vec<Ino>, Vec<Ino>), Ino)>, Error> {
        let (list, zone) = {
            let Pool { io, heads, .. } = self;
            let h = heads.get_mut(&ds).unwrap();
            if !Self::has_limits(io, h)? {
                return Ok(None);
            }
            let (fdir, tdir) = (Self::resolve(io, h, fp)?, Self::resolve(io, h, tp)?);
            let (from, to) = (Self::stat_in(io, h, fdir)?.zone, Self::stat_in(io, h, tdir)?.zone);
            let Some((ino, _)) = Self::dir_lookup(io, h, fdir, name)? else { return Ok(None) };
            if from == to {
                return Ok(None);
            }
            let list = if Self::limit_in(io, h, lim_dir(ino))?.is_some() { (Vec::new(), alloc::vec![ino]) } else { Self::below(io, h, ino, false)? };
            let mut size = 0u64;
            for i in &list.0 {
                size = size.saturating_add(Self::stat_in(io, h, *i)?.size);
            }
            for i in &list.1 {
                size = size.saturating_add(Self::limit_in(io, h, lim_dir(*i))?.map_or(0, |l| l.used));
            }
            let had: Vec<LimitOf> = Self::chain(io, h, from)?.iter().map(|l| l.of).collect();
            if size > 0 && Self::chain(io, h, to)?.iter().any(|l| !had.contains(&l.of) && l.used.saturating_add(size) > l.max) {
                return Err(Error::Quota);
            }
            (list, to)
        };
        self.admit_inodes(ds, list.0.len() + list.1.len())?;
        Ok(Some((list, zone)))
    }

    /// Rinomina atomica (anche tra cartelle). Se la destinazione esiste viene sostituita
    /// (una cartella solo se vuota). Una cartella non può finire dentro sé stessa.
    pub fn rename(&mut self, ds: DsId, from: &str, to: &str) -> Result<(), Error> {
        let (fp, fname) = parent_and_name(from)?;
        let (tp, tname) = parent_and_name(to)?;
        self.head(ds)?;
        let moved = self.other_zone(ds, &fp, fname, &tp)?;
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
        // Stesso nome, forse con altre maiuscole: cambia solo come è scritto.
        let same = fdir == tdir && (fname == tname || (h.info.nocase && fold(fname) == fold(tname)));
        if same && !h.info.nocase {
            return Ok(());
        }
        Self::same_vault(io, h, ino, tdir)?;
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
        if let Some((dino, dt)) = if same { None } else { Self::dir_lookup(io, h, tdir, tname)? } {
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
        if let Some((list, zone)) = moved {
            Self::move_zone(io, h, &list, zone)?;
        }
        // In un'altra cartella valgono le regole di quella, anche per tutto ciò che c'è dentro.
        if fdir != tdir {
            let had = Self::acl_in(io, h, &st)?.iter().any(|a| a.inherited);
            let to = Self::stat_in(io, h, tdir)?;
            if had || Self::acl_in(io, h, &to)?.iter().any(|a| a.inherit) {
                self.spread_acl(ds, tdir, ino, None)?;
            }
        }
        Ok(())
    }

    // ================= regole di accesso =================

    fn acl_in(io: &mut Io, h: &mut Head, st: &Stat) -> Result<Vec<Ace>, Error> {
        if !st.acl {
            return Ok(Vec::new());
        }
        // Un inode che dice di avere regole ma non le ha non si apre: meglio che aprirlo a tutti.
        let v = h.t()?.get(io, &Key::new(st.ino, K_ACL, 0))?.ok_or(Error::Corrupt)?;
        acl::dec(v.get(1..).ok_or(Error::Corrupt)?)
    }

    /// Scrive l'inode con le sue regole.
    fn put_acl(io: &mut Io, h: &mut Head, mut st: Stat, list: &[Ace]) -> Result<(), Error> {
        let k = Key::new(st.ino, K_ACL, 0);
        if !list.is_empty() {
            let mut w = W::new();
            w.u8(VAL_RAW);
            acl::enc(list, &mut w);
            h.rw()?.insert(io, k, w.0)?;
        } else if st.acl {
            h.rw()?.remove(io, &k)?;
        }
        st.acl = !list.is_empty();
        Self::put_stat(io, h, &st)
    }

    /// Rifà le regole ereditate di `ino` (che sta in `dir`) e di tutto ciò che contiene; `own` sostituisce le sue.
    /// Si parte dall'alto: se ci si ferma a metà, la cartella è già protetta dalle regole nuove.
    fn spread_acl(&mut self, ds: DsId, dir: Ino, ino: Ino, mut own: Option<Vec<Ace>>) -> Result<(), Error> {
        let parent = {
            let Pool { io, heads, .. } = self;
            let h = heads.get_mut(&ds).unwrap();
            let st = Self::stat_in(io, h, dir)?;
            Self::acl_in(io, h, &st)?
        };
        let mut todo = alloc::vec![(ino, if ino == ROOT_INO { Vec::new() } else { acl::inherit(&parent) })];
        while let Some((ino, from)) = todo.pop() {
            self.admit_names(ds, INODE_COST + (from.len() + acl::OWN_MAX) as u64 * 10)?;
            let Pool { io, heads, now, .. } = self;
            let h = heads.get_mut(&ds).unwrap();
            let mut st = Self::stat_in(io, h, ino)?;
            let old = Self::acl_in(io, h, &st)?;
            let mut new = own.take().unwrap_or_else(|| old.iter().filter(|a| !a.inherited).copied().collect());
            new.extend(from);
            if new.len() > acl::TOTAL_MAX {
                return Err(Error::TooBig);
            }
            let dir = st.ftype == FileType::Dir;
            if new != old {
                st.ctime = *now;
                Self::put_acl(io, h, st, &new)?;
            }
            if dir {
                let down = acl::inherit(&new);
                for (_, v) in h.t()?.range(io, Key::new(ino, K_DIRENT, 0), Key::new(ino, K_DIRENT + 1, 0))? {
                    todo.extend(dirents_dec(&v)?.into_iter().map(|(_, i, _)| (i, down.clone())));
                }
            }
        }
        Ok(())
    }

    /// Regole di accesso di un file o cartella: prima le proprie, poi le ereditate.
    pub fn acl(&mut self, ds: DsId, path: &str) -> Result<Vec<Ace>, Error> {
        let ino = self.lookup(ds, path)?;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let st = Self::stat_in(io, h, ino)?;
        Self::acl_in(io, h, &st)
    }

    /// Sostituisce le regole proprie (vuoto = nessuna) e rifà le ereditate di tutto ciò che c'è dentro.
    /// Le voci `inherited` si ignorano: vengono sempre dalla cartella che contiene il file.
    pub fn set_acl(&mut self, ds: DsId, path: &str, list: &[Ace]) -> Result<(), Error> {
        let own: Vec<Ace> = list.iter().filter(|a| !a.inherited).copied().collect();
        if own.len() > acl::OWN_MAX {
            return Err(Error::TooBig);
        }
        let ino = self.lookup(ds, path)?;
        let dir = if ino == ROOT_INO { ino } else { self.lookup(ds, &parent_and_name(path)?.0.join("/"))? };
        self.heads.get_mut(&ds).unwrap().rw()?;
        self.spread_acl(ds, dir, ino, Some(own))
    }

    /// Cosa decidono le regole per chi chiede. `Denied` se non può nemmeno passare per una delle cartelle
    /// sopra. I bit rwx non si guardano: valgono per ciò che le regole non decidono.
    pub fn rights(&mut self, ds: DsId, path: &str, who: &acl::Subject) -> Result<acl::Rights, Error> {
        self.head(ds)?;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        h.trusted()?;
        let parts = split_path(path);
        let mut ino = ROOT_INO;
        for i in 0..=parts.len() {
            let st = Self::stat_in(io, h, ino)?;
            let r = acl::rights(&Self::acl_in(io, h, &st)?, who);
            let Some(name) = parts.get(i) else { return Ok(r) };
            if r.deny & acl::EXECUTE != 0 {
                return Err(Error::Denied);
            }
            ino = Self::dir_lookup(io, h, ino, name)?.ok_or(Error::NotFound)?.0;
        }
        Err(Error::NotFound)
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
        self.admit_names(ds, (name.len() + value.len()) as u64)?;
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
    fn load_record(io: &mut Io, h: &mut Head, ino: Ino, rec: u64, fk: Option<&Keys>) -> Result<Vec<u8>, Error> {
        if let Some(b) = h.dirty.get(&(ino, rec)) {
            return Ok(b.clone());
        }
        let keys = h.keys.clone();
        let b = match h.t()?.get(io, &Key::new(ino, K_EXTENT, rec))? {
            None => return Ok(Vec::new()),
            Some(v) => match val_ptr(&v) {
                Some(p) => match io.cache.get(&p) {
                    Some(b) => b.to_vec(),
                    None => io.read(&p, keys.as_ref())?,
                },
                None => v[1..].to_vec(),
            },
        };
        vopen(fk, rec, b)
    }

    /// Da qui in poi (uno per dataset, fino al prossimo) i blocchi di `ino` uguali ad altri scritti allo
    /// stesso modo si tengono una volta sola, senza il costo della deduplica su tutto il dataset.
    pub fn share(&mut self, ds: DsId, ino: Ino) -> Result<(), Error> {
        self.flush_head(ds)?;
        self.heads.get_mut(&ds).ok_or(Error::NotFound)?.share = Some(ino);
        Ok(())
    }

    pub fn write(&mut self, ds: DsId, ino: Ino, off: u64, data: &[u8]) -> Result<usize, Error> {
        if data.is_empty() {
            return Ok(0); // oltre la fine non allunga il file
        }
        self.grows(ds, ino, off.checked_add(data.len() as u64).ok_or(Error::TooBig)?)?;
        self.admit(ds, &|io, h| Self::write_cost(io, h, ino, off, data.len()))?;
        self.write_in(ds, ino, off, data)
    }

    /// `write` quando lo spazio è già controllato.
    fn write_in(&mut self, ds: DsId, ino: Ino, off: u64, data: &[u8]) -> Result<usize, Error> {
        {
            let Pool { io, heads, now, .. } = self;
            let h = heads.get_mut(&ds).unwrap();
            h.rw()?;
            let mut st = Self::stat_in(io, h, ino)?;
            if st.ftype == FileType::Dir {
                return Err(Error::IsDir);
            }
            let fk = Self::fkeys(io, h, ino)?;
            let mut pos = 0usize;
            while pos < data.len() {
                let abs = off + pos as u64;
                let rec = abs / REC as u64;
                let ro = (abs % REC as u64) as usize;
                let n = (REC - ro).min(data.len() - pos);
                let new = &data[pos..pos + n];
                // Un record riscritto per intero non ha bisogno di quello di prima.
                let buf = if n == REC {
                    new.to_vec()
                } else {
                    let mut buf = Self::load_record(io, h, ino, rec, fk.as_ref())?;
                    if buf.len() < ro {
                        buf.resize(ro, 0);
                    }
                    let over = n.min(buf.len() - ro);
                    buf[ro..ro + over].copy_from_slice(&new[..over]);
                    buf.extend_from_slice(&new[over..]);
                    buf
                };
                h.t()?.touch(Key::new(ino, K_EXTENT, rec));
                h.dirty_bytes += buf.len();
                if let Some(old) = h.dirty.insert((ino, rec), buf) {
                    h.dirty_bytes = h.dirty_bytes.saturating_sub(old.len());
                }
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
        let Pool { io, heads, ahead, exec, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        h.trusted()?;
        let st = Self::stat_in(io, h, ino)?;
        if st.ftype == FileType::Dir {
            return Err(Error::IsDir);
        }
        if off >= st.size || len == 0 {
            return Ok(Vec::new());
        }
        let end = st.size.min(off.saturating_add(len as u64));
        let first = off / REC as u64;
        let last = (end - 1) / REC as u64;
        // La taglia può essere enorme (un file quasi tutto vuoto) o falsa: se non ci sta in memoria è un errore,
        // non la fine del sistema.
        let mut out: Vec<u8> = Vec::new();
        out.try_reserve_exact((end - off) as usize).map_err(|_| Error::TooBig)?;
        let keys = h.keys.clone();
        let sums = h.seal.as_ref().map(|s| s.get(&ino).cloned().unwrap_or_default());
        let fk = Self::fkeys(io, h, ino)?;
        // Una lettura che non ci sta non passa dalla cache: butterebbe via tutto il resto.
        let keep = end - off <= io.cache.max() as u64 / 4;
        let more = if keep { ahead.next(ds, ino, off, end) as u64 } else { 0 };
        let upto = (last + more).min((st.size - 1) / REC as u64);
        let extents: BTreeMap<u64, Vec<u8>> = h.t()?.range(io, Key::new(ino, K_EXTENT, first), Key::new(ino, K_EXTENT, upto + 1))?.into_iter().map(|(k, v)| (k.off, v)).collect();
        let mut recs: Vec<Option<Arc<Vec<u8>>>> = Vec::new();
        // Da leggere: record e puntatore. Ciò che si chiede viene prima di ciò che si anticipa.
        let mut want: Vec<(u64, BlockPtr)> = Vec::new();
        for rec in first..=last {
            recs.push(match (h.dirty.get(&(ino, rec)), extents.get(&rec)) {
                (Some(b), _) => Some(Arc::new(b.clone())),
                (_, None) => Some(Arc::default()),
                (_, Some(v)) => match val_ptr(v) {
                    None => Some(Arc::new(vopen(fk.as_ref(), rec, v[1..].to_vec())?)),
                    Some(p) => {
                        let hit = if keep { io.cache.get(&p) } else { None };
                        if hit.is_some() {
                            io.touch_heat(&p);
                        } else {
                            want.push((rec, p));
                        }
                        match hit {
                            Some(b) if fk.is_some() => Some(Arc::new(vopen(fk.as_ref(), rec, b.to_vec())?)),
                            b => b,
                        }
                    }
                },
            });
        }
        if !want.is_empty() {
            for rec in last + 1..=upto {
                if let Some(p) = extents.get(&rec).and_then(|v| val_ptr(v)).filter(|p| !io.cache.has(p)) {
                    want.push((rec, p));
                }
            }
        }
        // I/O in sequenza; verifica, decifratura e decompressione in parallelo.
        let ptrs: Vec<BlockPtr> = want.iter().map(|w| w.1).collect();
        let mut raw = io.read_many(&ptrs);
        let mut got: Vec<Option<Vec<u8>>> = alloc::vec![None; want.len()];
        {
            let k = keys.as_ref();
            let tasks: Vec<crate::par::Job> = ptrs
                .iter()
                .zip(raw.iter_mut())
                .zip(got.iter_mut())
                .filter_map(|((p, r), o)| r.take().map(|b| (p, b, o)))
                .map(|(p, b, o)| {
                    Box::new(move || {
                        if crate::io::verify(p, &b) {
                            *o = crate::io::decode(p, b, k).ok();
                        }
                    }) as crate::par::Job
                })
                .collect();
            exec.run(tasks);
        }
        for ((rec, p), b) in want.into_iter().zip(got) {
            let b = match b {
                Some(b) => b,
                // Copia non valida o cifratura da verificare: lettura completa con riparazione. Ciò che si
                // anticipava si vedrà quando serve.
                None if rec <= last => io.read(&p, keys.as_ref())?,
                None => continue,
            };
            let b = Arc::new(b);
            if keep {
                io.cache.put(&p, &b);
            }
            if rec <= last {
                recs[(rec - first) as usize] = Some(if fk.is_some() { Arc::new(vopen(fk.as_ref(), rec, b.to_vec())?) } else { b });
            }
        }
        for (i, rec) in (first..=last).enumerate() {
            let buf = recs[i].take().ok_or(Error::Corrupt)?;
            if sums.as_ref().is_some_and(|s| s.get(rec as usize) != Some(&seal::record(&buf, st.size, rec))) {
                return Err(Error::BadSeal);
            }
            let a = (rec * REC as u64).max(off);
            // Di un file falso, lungo quasi 2^64, la fine dell'ultimo record trabocca.
            let b = (rec + 1).saturating_mul(REC as u64).min(end);
            let (a, b) = ((a - rec * REC as u64) as usize, (b - rec * REC as u64) as usize);
            let have = &buf[a.min(buf.len())..b.min(buf.len())];
            out.extend_from_slice(have);
            // Oltre la fine del record memorizzato ci sono zeri.
            out.resize(out.len() + (b - a) - have.len(), 0);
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
        Self::may_grow(io, h, &st, size)?;
        let fk = Self::fkeys(io, h, ino)?;
        if size < st.size {
            let keep = size.div_ceil(REC as u64);
            let t = h.rw()?;
            for (k, _) in t.range(io, Key::new(ino, K_EXTENT, keep), Key::new(ino, K_EXTENT, u64::MAX))? {
                t.remove(io, &k)?;
            }
            let gone: Vec<(Ino, u64)> = h.dirty.range((ino, keep)..=(ino, u64::MAX)).map(|(k, _)| *k).collect();
            for k in gone {
                let b = h.dirty.remove(&k).unwrap();
                h.dirty_bytes -= b.len();
                h.t()?.touch(Key::new(ino, K_EXTENT, k.1));
            }
            let tail = (size % REC as u64) as usize;
            if tail != 0 {
                let rec = size / REC as u64;
                let mut buf = Self::load_record(io, h, ino, rec, fk.as_ref())?;
                if buf.len() > tail {
                    if !h.dirty.contains_key(&(ino, rec)) {
                        h.dirty_bytes += tail;
                    } else {
                        h.dirty_bytes -= buf.len() - tail;
                    }
                    buf.truncate(tail);
                    h.t()?.touch(Key::new(ino, K_EXTENT, rec));
                    h.dirty.insert((ino, rec), buf);
                }
            }
        }
        st.size = size;
        st.mtime = *now;
        st.ctime = *now;
        Self::put_stat(io, h, &st)
    }

    /// Come si scrive un record in attesa: buco se è tutto zero, inline se il file è piccolo, altrimenti un
    /// blocco. Non cambia niente.
    fn shape(io: &mut Io, h: &mut Head, ino: Ino, rec: u64, mut buf: Vec<u8>) -> Result<Shape, Error> {
        let Ok(st) = Self::stat_in(io, h, ino) else { return Ok(Shape::Orphan) };
        let start = rec * REC as u64;
        if start >= st.size {
            return Ok(Shape::Hole);
        }
        let len = ((st.size - start) as usize).min(REC);
        buf.resize(len, 0);
        while buf.last() == Some(&0) {
            buf.pop();
        }
        if buf.is_empty() {
            // Record di soli zeri: buco, nessuno spazio (come lo "zero elimination" di ZFS).
            return Ok(Shape::Hole);
        }
        if let Some(fk) = Self::fkeys(io, h, ino)? {
            buf = vseal(&fk, rec, &buf);
        }
        Ok(if rec == 0 && st.size as usize <= INLINE_MAX { Shape::Inline(buf) } else { Shape::Block(buf) })
    }

    /// Prima fase della scrittura di un record: buchi e dati inline vanno subito nell'albero; ritorna il
    /// contenuto se serve un blocco (la trasformazione si fa poi in parallelo, e lì la deduplica).
    fn plan_record(&mut self, ds: DsId, ino: Ino, rec: u64, buf: Vec<u8>) -> Result<Option<Vec<u8>>, Error> {
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let s = Self::shape(io, h, ino, rec, buf)?;
        Self::apply_shape(io, h, Key::new(ino, K_EXTENT, rec), s)
    }

    fn apply_shape(io: &mut Io, h: &mut Head, k: Key, s: Shape) -> Result<Option<Vec<u8>>, Error> {
        match s {
            Shape::Orphan => {}
            Shape::Hole => {
                h.t()?.remove(io, &k)?;
            }
            Shape::Inline(b) => {
                h.t()?.insert(io, k, raw_val(&b))?;
            }
            Shape::Block(b) => return Ok(Some(b)),
        }
        Ok(None)
    }

    /// Ultima fase: deduplica, allocazione e inserimento nell'albero (sequenziale).
    fn place_record(&mut self, ds: DsId, ino: Ino, rec: u64, pr: &mut crate::io::Prepared) -> Result<(), Error> {
        let len = pr.ptr.lsize as usize;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let k = Key::new(ino, K_EXTENT, rec);
        let props = h.info.goal();
        if props.dedup || h.share == Some(ino) {
            let dk = Key::new(0, K_DEDUP, u64::from_le_bytes(pr.ptr.sum[..8].try_into().unwrap()));
            if let Some(v) = h.t()?.get(io, &dk)? {
                let q = dec_raw_ptr(&v)?;
                // Verifica byte per byte: niente fiducia cieca nell'impronta.
                if q.sum == pr.ptr.sum && q.lsize == pr.ptr.lsize && io.eff(&q).tolerance() >= data_red(&props, len).tolerance() {
                    if let Ok(stored) = io.read_stored(&q) {
                        if stored[..q.csize as usize] == pr.stored[..] {
                            let t = h.t()?;
                            let old = t.get(io, &k)?;
                            if old.as_deref().and_then(val_ptr).map(|o| o.key()) != Some(q.key()) {
                                Self::add_ref(io, t, &q)?;
                                t.insert(io, k, ptr_val(&q, &[]))?;
                            }
                            return Ok(());
                        }
                    }
                }
            }
            let p = io.place(pr, data_red(&props, len))?;
            h.charge(p.psize as u64);
            let t = h.t()?;
            t.insert(io, dk, raw_ptr(&p))?;
            t.insert(io, k, ptr_val(&p, &[]))?;
            return Ok(());
        }
        let p = io.place(pr, data_red(&props, len))?;
        h.charge(p.psize as u64);
        h.t()?.insert(io, k, ptr_val(&p, &[]))?;
        Ok(())
    }

    fn add_ref(io: &mut Io, t: &mut Tree, p: &BlockPtr) -> Result<(), Error> {
        let rk = Key::new(0, K_REFCNT, p.id());
        let mut refs = match t.get(io, &rk)? {
            Some(v) => refs_dec(&v)?,
            None => Vec::new(),
        };
        match ref_of(&refs, p.birth) {
            Some(i) => refs[i] = (refs[i].0 + 1, p.birth),
            None => refs.push((2, p.birth)),
        }
        t.insert(io, rk, refs_enc(&refs))?;
        Ok(())
    }

    /// Copia istantanea di un file (reflink): i blocchi sono condivisi, nessun dato copiato.
    /// Una scrittura successiva su una delle due copie alloca blocchi nuovi solo per sé.
    pub fn clone_file(&mut self, ds: DsId, src: &str, dst: &str) -> Result<Ino, Error> {
        let sino = self.lookup(ds, src)?;
        let ddir = self.lookup(ds, &parent_and_name(dst)?.0.join("/"))?;
        // La copia condivide i blocchi, quindi anche la chiave: solo nella stessa cassaforte.
        let sv = {
            let Pool { io, heads, .. } = self;
            let h = heads.get_mut(&ds).unwrap();
            let sv = Self::vinfo(io, h, sino)?;
            let v = sv.as_ref().map_or(Ok(0), |v| R::new(&v[1..]).u64())?;
            if v == sino || v != Self::vault_of(io, h, ddir)? {
                return Err(Error::Invalid);
            }
            sv
        };
        let size = self.stat(ds, sino)?.size;
        let new = match self.lookup(ds, dst) {
            Ok(i) => self.stat(ds, i)?,
            Err(Error::NotFound) => {
                let dir = self.stat(ds, ddir)?;
                Stat { size: 0, uid: if self.owner > 0 { self.owner } else { dir.uid }, ..dir }
            }
            Err(e) => return Err(e),
        };
        {
            let Pool { io, heads, .. } = self;
            Self::may_grow(io, heads.get_mut(&ds).unwrap(), &new, size)?;
        }
        self.flush_head(ds)?;
        let dino = match self.lookup(ds, dst) {
            Ok(i) => i,
            Err(Error::NotFound) => self.create(ds, dst)?,
            Err(e) => return Err(e),
        };
        self.truncate(ds, dino, 0)?;
        self.flush_head(ds)?;
        // I dati sono condivisi: si scrivono solo i puntatori.
        let n = blocks_of(self.stat(ds, sino)?.size);
        self.admit_names(ds, n * 128)?;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let sst = Self::stat_in(io, h, sino)?;
        if sst.ftype != FileType::File {
            return Err(Error::Invalid);
        }
        let t = h.rw()?;
        if let Some(v) = sv {
            t.insert(io, Key::new(dino, K_VAULT, 0), v)?;
        }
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

    /// Crea o sostituisce un file con `data`. Se non ci sta, il contenuto di prima resta.
    pub fn write_file(&mut self, ds: DsId, path: &str, data: &[u8]) -> Result<Ino, Error> {
        let (ino, new) = match self.lookup(ds, path) {
            Ok(i) => (i, false),
            Err(Error::NotFound) => (self.create(ds, path)?, true),
            Err(e) => return Err(e),
        };
        if let Err(e) = self.grows(ds, ino, data.len() as u64).and_then(|_| self.admit(ds, &|io, h| Self::write_cost(io, h, ino, 0, data.len()))) {
            if new {
                self.unlink(ds, path)?;
            }
            return Err(e);
        }
        self.truncate(ds, ino, 0)?;
        self.write_in(ds, ino, 0, data)?;
        Ok(ino)
    }

    pub fn read_file(&mut self, ds: DsId, path: &str) -> Result<Vec<u8>, Error> {
        let ino = self.lookup(ds, path)?;
        self.read(ds, ino, 0, usize::MAX)
    }

    // ================= cassaforti (cifratura di cartelle e file) =================

    /// Chiude con una passphrase propria (Argon2id) una cartella vuota o un file, dentro un
    /// volume cifrato o no. Ogni file ha la sua chiave (chiave madre + nonce); contenuti e
    /// nomi dei figli sono cifrati. Resta aperta fino a `lock`.
    pub fn seal(&mut self, ds: DsId, path: &str, pass: &[u8], kdf: Option<crate::argon2::Params>) -> Result<(), Error> {
        let ino = self.lookup(ds, path)?;
        let data = match self.stat(ds, ino)?.ftype {
            FileType::Dir if !self.readdir(ds, path)?.is_empty() => return Err(Error::NotEmpty),
            FileType::Dir => None,
            FileType::File => Some(self.read(ds, ino, 0, usize::MAX)?),
            FileType::Symlink => return Err(Error::Invalid),
        };
        let kdf = kdf.unwrap_or(crate::argon2::Params::DEFAULT).check()?;
        let (master, salt) = (self.rng.bytes::<32>(), self.rng.bytes::<16>());
        let (wrapped, tag) = crypto::wrap(&crypto::passphrase_key(pass, &salt, kdf), &master);
        let mut w = W::new();
        w.u8(VAL_RAW).u64(ino).bytes(&self.rng.bytes::<16>()).bytes(&salt).u32(kdf.t).u32(kdf.m).u32(kdf.p).bytes(&wrapped).bytes(&tag);
        if let Some(d) = &data {
            // Lo spazio si controlla prima di svuotare il file: da qui in poi, tutto nella stessa transazione.
            self.admit(ds, &|io, h| Self::write_cost(io, h, ino, 0, d.len()))?;
            self.truncate(ds, ino, 0)?;
        }
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let t = h.rw()?;
        t.insert(io, Key::new(ino, K_VAULT, 0), w.0)?;
        t.insert(io, Key::new(0, K_VAULT, 0), alloc::vec![VAL_RAW])?;
        h.v.any = Some(true);
        h.v.open.insert(ino, master);
        match data {
            Some(d) if !d.is_empty() => self.write_in(ds, ino, 0, &d).map(|_| ()),
            _ => Ok(()),
        }
    }

    /// Record della radice di una cassaforte: intestazione, poi un posto per passphrase.
    fn vroot(io: &mut Io, h: &mut Head, ino: Ino) -> Result<Vec<u8>, Error> {
        let v = Self::vinfo(io, h, ino)?.ok_or(Error::Invalid)?;
        if R::new(&v[1..]).u64()? != ino || v.len() < V_HEAD || (v.len() - V_HEAD) % V_SLOT != 0 {
            return Err(Error::Invalid);
        }
        Ok(v)
    }

    /// Apre una cassaforte con la passphrase di uno dei suoi posti (`BadKey` se nessuno la riconosce).
    pub fn unlock(&mut self, ds: DsId, path: &str, pass: &[u8]) -> Result<(), Error> {
        let ino = self.lookup(ds, path)?;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let v = Self::vroot(io, h, ino)?;
        for slot in v[V_HEAD..].chunks(V_SLOT) {
            let mut r = R::new(slot);
            let salt = r.arr()?;
            let kdf = crate::argon2::Params { t: r.u32()?, m: r.u32()?, p: r.u32()? }.check()?;
            if let Ok(m) = crypto::unwrap(&crypto::passphrase_key(pass, &salt, kdf), &r.arr()?, &r.arr()?) {
                h.v.open.insert(ino, m);
                return Ok(());
            }
        }
        Err(Error::BadKey)
    }

    /// Posti della cassaforte (passphrase che la aprono). `Invalid` se `path` non è una cassaforte.
    pub fn vault_slots(&mut self, ds: DsId, path: &str) -> Result<usize, Error> {
        let ino = self.lookup(ds, path)?;
        let Pool { io, heads, .. } = self;
        Ok((Self::vroot(io, heads.get_mut(&ds).unwrap(), ino)?.len() - V_HEAD) / V_SLOT)
    }

    /// Scrive il posto `slot` (0 password, 1 chiave di recupero...) di una cassaforte aperta con
    /// una nuova passphrase, con il costo del posto 0. Si riavvolge solo la chiave madre.
    pub fn rekey_vault(&mut self, ds: DsId, path: &str, slot: usize, pass: &[u8]) -> Result<(), Error> {
        let ino = self.lookup(ds, path)?;
        let salt = self.rng.bytes::<16>();
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let m = *h.v.open.get(&ino).ok_or(Error::Locked)?;
        let mut v = Self::vroot(io, h, ino)?;
        let at = V_HEAD + slot * V_SLOT;
        if at > v.len() {
            return Err(Error::Invalid);
        }
        let mut r = R::new(&v[V_HEAD + 16..]);
        let kdf = crate::argon2::Params { t: r.u32()?, m: r.u32()?, p: r.u32()? }.check()?;
        let (wrapped, tag) = crypto::wrap(&crypto::passphrase_key(pass, &salt, kdf), &m);
        let mut w = W::new();
        w.bytes(&salt).u32(kdf.t).u32(kdf.m).u32(kdf.p).bytes(&wrapped).bytes(&tag);
        v.splice(at..(at + V_SLOT).min(v.len()), w.0);
        h.rw()?.insert(io, Key::new(ino, K_VAULT, 0), v)?;
        Ok(())
    }

    /// Chiude una cassaforte, dopo aver scritto i dati in sospeso.
    pub fn lock(&mut self, ds: DsId, path: &str) -> Result<(), Error> {
        let ino = self.lookup(ds, path)?;
        self.sync()?;
        self.head(ds)?.v.open.remove(&ino);
        Ok(())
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
        let snap = DsInfo { id, name: full, kind: DsKind::Snapshot, origin: ds, created_txg: committed, guid: self.rng.bytes(), target: None, quota: 0, reserve: 0, made: self.now, plan: None, ..src };
        self.infos.insert(id, snap.clone());
        self.meta.insert(&mut self.io, Key::new(id, M_DS, 0), snap.enc())?;
        let h = self.head(ds)?;
        h.info.prev_snap = committed;
        h.info.linear = h.info.linear.or(Some(committed));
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
        let c = DsInfo { id, name: name.into(), kind: DsKind::Fs, origin: snap, created_txg: self.io.txg, prev_snap: s.created_txg, guid: self.rng.bytes(), dedup_gen: self.gc_gen, target: None, quota: 0, reserve: 0, made: 0, hold: 0, linear: Some(0), ..s };
        self.infos.insert(id, c.clone());
        self.meta.insert(&mut self.io, Key::new(id, M_DS, 0), c.enc())?;
        // La chiave caricata dello snapshot vale anche per il clone.
        if let Some(h) = self.heads.get(&snap) {
            if let Some(k) = h.keys.clone() {
                let nk = h.name_key;
                let salt = h.salt;
                let cfg = ds_cfg(&c.props, Some(k.clone()), self.io.ndevs());
                self.heads.insert(id, Head { info: c, tree: Some(Tree::open(s.root.unwrap(), cfg)), keys: Some(k), name_key: nk, salt, dirty: BTreeMap::new(), dirty_bytes: 0, grow: 0, names: 0, info_dirty: false, v: Vaults::default(), share: None, seal: None, gone: Vec::new() });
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
        (info.root, info.nocase, info.sealed) = (s.root, s.nocase, s.sealed);
        info.linear = Some(self.io.txg);
        info.used = match s.used {
            None if info.quota > 0 || info.reserve > 0 => Some(self.count_used(s.root)?),
            u => u,
        };
        let keys = self.heads.get(&ds).and_then(|h| h.keys.clone());
        let nk = self.heads.get(&ds).map(|h| h.name_key).unwrap_or(name_key(&info.salt));
        let salt = self.heads.get(&ds).and_then(|h| h.salt);
        let locked = info.crypt.is_some() && keys.is_none();
        let cfg = ds_cfg(&info.goal(), keys.clone(), self.io.ndevs());
        let tree = if locked { None } else { Some(Tree::open(info.root.unwrap(), cfg)) };
        self.heads.insert(ds, Head { info: info.clone(), tree, keys, name_key: nk, salt, dirty: BTreeMap::new(), dirty_bytes: 0, grow: 0, names: 0, info_dirty: true, v: Vaults::default(), share: None, seal: None, gone: Vec::new() });
        self.infos.insert(ds, info);
        self.sync()?;
        self.gc()?;
        Ok(())
    }

    /// I blocchi che solo lo snapshot `s` tiene in vita: nati dopo quello prima e assenti da quello dopo (o dal
    /// volume); da tutti quelli dopo, se nel frattempo il volume ha ripreso qualcosa da uno snapshot. Si leggono
    /// solo i nodi cambiati. `None` se non basta e serve il giro completo.
    fn only_in(&mut self, s: &DsInfo) -> Result<Option<Vec<BlockPtr>>, Error> {
        let Some(fs) = self.infos.get(&s.origin).cloned() else { return Ok(None) };
        if !self.damaged.is_empty() {
            return Ok(None);
        }
        let others = || self.infos.values().filter(|i| i.kind == DsKind::Snapshot && i.origin == s.origin && i.id != s.id);
        let base = self.infos.get(&fs.origin).map_or(0, |o| o.created_txg);
        let prev = others().map(|i| i.created_txg).filter(|&t| t <= s.created_txg).max().unwrap_or(0).max(base);
        let linear = fs.linear;
        if linear.is_none() {
            return Ok(None);
        }
        let mut after: Vec<(u64, BlockPtr)> = others().filter(|i| i.created_txg > s.created_txg).filter_map(|i| Some((i.created_txg, i.root?))).collect();
        after.sort_unstable_by_key(|x| x.0);
        after.extend(fs.root.map(|r| (u64::MAX, r)));
        if linear.is_some_and(|l| l == 0 || prev >= l) {
            // Ciò che manca a quello dopo manca anche ai seguenti.
            after.truncate(1);
        }
        let (Some(root), false) = (s.root, after.is_empty()) else { return Ok(None) };
        // Nel volume cifrato e chiuso la tabella della deduplica non si può ripulire.
        let locked = self.heads.get(&s.origin).map_or(fs.crypt.is_some(), |h| h.tree.is_none());
        if locked && fs.props.dedup {
            return Ok(None);
        }
        let mut mine: BTreeMap<(u64, u64), BlockPtr> = BTreeMap::new();
        let mut full = false;
        btree::walk(&mut self.io, &root, &mut |p| {
            full |= mine.len() >= OWN_MAX;
            !full && p.birth > prev && mine.insert(p.key(), *p).is_none()
        })?;
        if full {
            return Ok(None);
        }
        let mut seen = BTreeSet::new();
        for (_, next) in after {
            btree::walk(&mut self.io, &next, &mut |p| {
                full |= seen.len() >= OWN_MAX;
                if full || p.birth <= prev {
                    return false;
                }
                mine.remove(&p.key());
                seen.insert(p.key())
            })?;
        }
        if full {
            return Ok(None);
        }
        let mine: Vec<BlockPtr> = mine.into_values().collect();
        if fs.props.dedup {
            self.head(s.origin)?;
            let Pool { io, heads, .. } = self;
            let t = heads.get_mut(&s.origin).unwrap().t()?;
            for p in mine.iter().filter(|p| p.kind == KIND_DATA) {
                let k = Key::new(0, K_DEDUP, u64::from_le_bytes(p.sum[..8].try_into().unwrap()));
                if t.get(io, &k)?.is_some_and(|v| dec_raw_ptr(&v).map_or(true, |q| q.key() == p.key())) {
                    t.remove(io, &k)?;
                }
            }
        }
        Ok(Some(mine))
    }

    /// Lo snapshot non si può cancellare fino a `until` (secondi dal 1970), neanche da un amministratore: un
    /// programma che cifra o cancella i file non arriva alle copie. Si può solo allungare. Vale l'orologio
    /// del computer.
    pub fn hold(&mut self, snap: DsId, until: i64) -> Result<(), Error> {
        let i = self.infos.get_mut(&snap).ok_or(Error::NotFound)?;
        if i.kind != DsKind::Snapshot {
            return Err(Error::Invalid);
        }
        if until < i.hold {
            return Err(Error::Held);
        }
        i.hold = until;
        let v = i.enc();
        if let Some(h) = self.heads.get_mut(&snap) {
            h.info.hold = until;
        }
        self.meta.insert(&mut self.io, Key::new(snap, M_DS, 0), v)?;
        self.sync()
    }

    /// Usa lo snapshot `snap` di `ds` con la chiave e le cassaforti che in `ds` sono aperte, e poi li richiude.
    fn in_snapshot<T>(&mut self, ds: DsId, snap: DsId, f: impl FnOnce(&mut Pool) -> Result<T, Error>) -> Result<T, Error> {
        if !self.infos.get(&snap).is_some_and(|i| i.kind == DsKind::Snapshot && i.origin == ds) {
            return Err(Error::NotFound);
        }
        let live = self.head(ds)?;
        let (open, keys, nk, salt) = (live.v.open.clone(), live.keys.clone(), live.name_key, live.salt);
        let disks = self.io.ndevs();
        let h = self.head(snap)?;
        let had = core::mem::replace(&mut h.v.open, open);
        let shut = h.tree.is_none();
        if shut {
            h.tree = Some(Tree::open(h.info.root.ok_or(Error::Corrupt)?, ds_cfg(&h.info.goal(), Some(keys.clone().ok_or(Error::Locked)?), disks)));
            (h.keys, h.name_key, h.salt) = (keys, nk, salt);
        }
        let r = f(self);
        if shut {
            self.heads.remove(&snap);
        } else {
            self.head(snap)?.v.open = had;
        }
        r
    }

    /// Le versioni del file `path` rimaste negli snapshot di `ds`, dalla più recente: al massimo `max`, solo
    /// diverse fra loro e da com'è adesso.
    pub fn versions(&mut self, ds: DsId, path: &str, max: usize) -> Result<Vec<Version>, Error> {
        let of = |p: &mut Pool, d: DsId| -> Result<Option<Stat>, Error> {
            match p.lookup(d, path).and_then(|i| p.stat(d, i)) {
                Ok(s) => Ok(Some(s).filter(|s| s.ftype == FileType::File)),
                Err(Error::NotFound | Error::NotDir) => Ok(None),
                Err(e) => Err(e),
            }
        };
        let key = |s: &Stat| (s.ino, s.gen, s.mtime, s.size);
        let mut last = of(self, ds)?.as_ref().map(key);
        let mut snaps: Vec<(u64, DsId)> = self.infos.values().filter(|i| i.kind == DsKind::Snapshot && i.origin == ds).map(|i| (i.created_txg, i.id)).collect();
        snaps.sort_unstable();
        let mut out = Vec::new();
        for (_, snap) in snaps.into_iter().rev() {
            if out.len() >= max {
                break;
            }
            // Una copia che non si legge non nasconde le altre.
            let Ok(Some(s)) = self.in_snapshot(ds, snap, |p| of(p, snap)) else { continue };
            if last != Some(key(&s)) {
                last = Some(key(&s));
                out.push(Version { snap, mtime: s.mtime, size: s.size });
            }
        }
        Ok(out)
    }

    /// I file (e le cartelle) cancellati che gli snapshot di `ds` hanno ancora, dal più recente: al massimo
    /// `max`, quelli sotto `dir` con `text` nel nome, maiuscole o no. Con `text` vuoto di una cartella
    /// cancellata si dà solo lei, non ciò che conteneva. Si leggono solo le parti cambiate fra uno snapshot e
    /// l'altro. Ciò che sta in una cassaforte chiusa non c'è.
    pub fn deleted(&mut self, ds: DsId, dir: &str, text: &str, max: usize) -> Result<Vec<Deleted>, Error> {
        let mut h = self.hunt(ds, dir, text)?;
        let mut out = Vec::new();
        while let Some(l) = self.hunt_step(&mut h).filter(|_| out.len() < max) {
            out.extend(l);
        }
        out.truncate(max);
        Ok(out)
    }

    /// [`Pool::deleted`] uno snapshot alla volta, con [`Pool::hunt_step`].
    pub fn hunt(&mut self, ds: DsId, dir: &str, text: &str) -> Result<Hunt, Error> {
        self.info(ds)?;
        let dir = alloc::format!("/{}", split_path(dir).join("/"));
        let mut left: Vec<(u64, DsId)> = self.infos.values().filter(|i| i.kind == DsKind::Snapshot && i.origin == ds).map(|i| (i.created_txg, i.id)).collect();
        left.sort_unstable();
        Ok(Hunt { ds, dir, text: fold(text), left: left.into_iter().map(|x| x.1).collect(), next: ds, seen: BTreeSet::new() })
    }

    /// I cancellati che ha lo snapshot dopo, andando indietro nel tempo; `None` quando sono finiti. Fra un passo
    /// e l'altro il volume può cambiare, e gli snapshot andarsene.
    pub fn hunt_step(&mut self, h: &mut Hunt) -> Option<Vec<Deleted>> {
        let snap = h.left.pop()?;
        // Una copia che non si legge non nasconde le altre: la prossima si confronta con quella di prima.
        let Ok(mut l) = self.hunt_in(h, snap) else { return Some(Vec::new()) };
        l.sort_by(|a, b| a.path.cmp(&b.path));
        h.next = snap;
        Some(l)
    }

    fn hunt_in(&mut self, h: &mut Hunt, snap: DsId) -> Result<Vec<Deleted>, Error> {
        if !self.infos.contains_key(&h.next) {
            h.next = h.ds;
        }
        if h.next == h.ds {
            self.sync()?;
        }
        let next = self.info(h.next)?.root.ok_or(Error::Corrupt)?;
        let root = self.info(snap)?.root.ok_or(Error::Corrupt)?;
        self.in_snapshot(h.ds, snap, |p| p.gone_between(h.ds, snap, &root, &next, &h.dir, &h.text, &mut h.seen))
    }

    /// `deleted` per uno snapshot: i nomi che ha e che in `next`, quello dopo, non ci sono più.
    #[allow(clippy::too_many_arguments)]
    fn gone_between(&mut self, ds: DsId, snap: DsId, root: &BlockPtr, next: &BlockPtr, under: &str, text: &str, seen: &mut BTreeSet<String>) -> Result<Vec<Deleted>, Error> {
        let keys = self.head(snap)?.keys.clone();
        // Cambiato troppo per tenerlo in memoria: si dà ciò che si trova negli altri.
        let Some([mine, theirs]) = btree::differ(&mut self.io, root, next, OWN_MAX)? else { return Ok(Vec::new()) };
        let mut after: BTreeSet<(Ino, Ino)> = BTreeSet::new();
        for l in theirs {
            for (k, v) in btree::leaf_items(&mut self.io, &l, keys.as_ref())? {
                if k.kind == K_DIRENT {
                    after.extend(dirents_dec(&v)?.into_iter().map(|e| (k.obj, e.1)));
                }
            }
        }
        let mut gone: Vec<(Ino, String, Ino, FileType)> = Vec::new();
        for l in mine {
            for (k, v) in btree::leaf_items(&mut self.io, &l, keys.as_ref())? {
                if k.kind == K_DIRENT {
                    gone.extend(dirents_dec(&v)?.into_iter().filter(|e| !after.contains(&(k.obj, e.1))).map(|(n, i, t)| (k.obj, n, i, t)));
                }
            }
        }
        let mut out = Vec::new();
        let mut paths: BTreeMap<Ino, Option<String>> = BTreeMap::new();
        for (dir, disk, ino, ftype) in gone {
            let st = self.stat(snap, ino)?;
            // C'è ancora: ha solo cambiato nome o posto.
            if self.stat(ds, ino).is_ok_and(|n| n.gen == st.gen) {
                continue;
            }
            let name = {
                let Pool { io, heads, .. } = self;
                let h = heads.get_mut(&snap).unwrap();
                let Ok(name) = Self::fkeys(io, h, dir).and_then(|k| open_name(k.as_ref(), disk)) else { continue };
                name
            };
            if !fold(&name).contains(text) {
                continue;
            }
            let Some(at) = self.dir_path(snap, dir, &mut paths)? else { continue };
            // Dentro una cartella che non c'è più: si dà lei, a meno che si cerchi un nome.
            if text.is_empty() && self.lookup(ds, &at).is_err() {
                continue;
            }
            let inside = under == "/" || at == *under || at.strip_prefix(under).is_some_and(|r| r.starts_with('/'));
            let path = alloc::format!("{}/{}", at.trim_end_matches('/'), name);
            // Un altro file ha preso il suo nome (chi salva scrive un file nuovo): è una versione, non un cancellato.
            if inside && self.lookup(ds, &path).is_err() && seen.insert(path.clone()) {
                out.push(Deleted { path, snap, ftype, mtime: st.mtime, size: st.size, file: (ino, st.gen) });
            }
        }
        Ok(out)
    }

    /// Percorso di una cartella, risalendo; `None` se passa da una cassaforte chiusa. `known`: quelli già visti.
    fn dir_path(&mut self, ds: DsId, dir: Ino, known: &mut BTreeMap<Ino, Option<String>>) -> Result<Option<String>, Error> {
        self.head(ds)?;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        known.insert(ROOT_INO, Some("/".into()));
        let (mut up, mut cur) = (Vec::new(), dir);
        while !known.contains_key(&cur) {
            // Un anello c'è solo su un disco falso.
            if up.len() > 4096 {
                return Err(Error::Corrupt);
            }
            up.push(cur);
            cur = Self::stat_in(io, h, cur)?.parent;
        }
        let mut path = known[&cur].clone();
        for i in up.into_iter().rev() {
            let mut name = None;
            if path.is_some() {
                if let Ok(k) = Self::fkeys(io, h, cur) {
                    for (_, v) in h.t()?.range(io, Key::new(cur, K_DIRENT, 0), Key::new(cur, K_DIRENT + 1, 0))? {
                        if let Some(e) = dirents_dec(&v)?.into_iter().find(|e| e.1 == i) {
                            name = open_name(k.as_ref(), e.0).ok();
                            break;
                        }
                    }
                }
            }
            path = path.zip(name).map(|(p, n)| alloc::format!("{}/{}", p.trim_end_matches('/'), n));
            known.insert(i, path.clone());
            cur = i;
        }
        Ok(path)
    }

    /// Rimette in `ds` un file o una cartella cancellati, com'erano nello snapshot `snap`, con le cartelle che
    /// li contenevano. Se il nome è stato ripreso non tocca niente (`Exists`); una cassaforte cancellata non si
    /// rimette (`Invalid`). Dà quanti file ha rimesso.
    pub fn bring_back(&mut self, ds: DsId, snap: DsId, path: &str) -> Result<u32, Error> {
        match self.lookup(ds, path) {
            Err(Error::NotFound) => {}
            Ok(_) => return Err(Error::Exists),
            Err(e) => return Err(e),
        }
        self.mkdir_all(ds, &parent_and_name(path)?.0.join("/"))?;
        let r = self.in_snapshot(ds, snap, |p| {
            let taken = p.taken(ds, snap)?;
            let mut todo = alloc::vec![String::from(path)];
            let mut n = 0;
            while let Some(f) = todo.pop() {
                let i = p.lookup(snap, &f)?;
                let st = p.stat(snap, i)?;
                // Ciò che era in una cassaforte non torna in chiaro: la cassaforte cancellata non si rifà.
                let up = p.lookup(ds, &parent_and_name(&f)?.0.join("/"))?;
                let vault = |p: &mut Pool, d: DsId, i: Ino| {
                    let Pool { io, heads, .. } = p;
                    Self::vault_of(io, heads.get_mut(&d).unwrap(), i)
                };
                if vault(p, snap, i)? != vault(p, ds, up)? {
                    return Err(Error::Invalid);
                }
                match st.ftype {
                    FileType::Dir => {
                        p.mkdir(ds, &f)?;
                        todo.extend(p.readdir(snap, &f)?.into_iter().map(|e| alloc::format!("{}/{}", f.trim_end_matches('/'), e.name)));
                    }
                    FileType::Symlink => {
                        let to = p.readlink(snap, &f)?;
                        p.symlink(ds, &f, &to)?;
                    }
                    FileType::File => {
                        let new = p.create(ds, &f)?;
                        let mut at = if p.share_back(ds, snap, i, new, taken.as_ref())? { st.size } else { 0 };
                        while at < st.size {
                            let b = p.read(snap, i, at, 1 << 20)?;
                            if b.is_empty() {
                                return Err(Error::Corrupt);
                            }
                            p.write(ds, new, at, &b)?;
                            at += b.len() as u64;
                        }
                        n += 1;
                    }
                }
                // Con la data e i permessi di allora; le regole di accesso sono quelle della cartella dove torna.
                let j = p.lookup(ds, &f)?;
                let Pool { io, heads, .. } = p;
                let h = heads.get_mut(&ds).unwrap();
                let mut new = Self::stat_in(io, h, j)?;
                (new.mode, new.uid, new.gid) = (st.mode, st.uid, st.gid);
                if st.ftype != FileType::Dir {
                    new.mtime = st.mtime;
                }
                Self::put_stat(io, h, &new)?;
            }
            Ok(n)
        });
        if r.is_err() {
            self.remove_all(ds, path)?;
        }
        r
    }

    /// I blocchi dello snapshot `snap` che il volume ha in foglie nate dopo; `None` se è cambiato troppo.
    fn taken(&mut self, ds: DsId, snap: DsId) -> Result<Option<BTreeSet<(u64, u64)>>, Error> {
        self.sync()?;
        let s = self.info(snap)?;
        let (made, root) = (s.created_txg, s.root.ok_or(Error::Corrupt)?);
        let live = self.info(ds)?.root.ok_or(Error::Corrupt)?;
        let keys = self.head(snap)?.keys.clone();
        let Some([_, theirs]) = btree::differ(&mut self.io, &root, &live, OWN_MAX)? else { return Ok(None) };
        let mut out = BTreeSet::new();
        for l in theirs {
            for (k, v) in btree::leaf_items(&mut self.io, &l, keys.as_ref())? {
                if k.kind == K_EXTENT {
                    out.extend(val_ptr(&v).filter(|p| p.birth <= made).map(|p| p.key()));
                }
            }
        }
        Ok(Some(out))
    }

    /// Il contenuto del file `sino` dello snapshot in `dino`, nuovo e vuoto, senza copiare niente: i blocchi
    /// tornano anche del volume. Falso, e niente di fatto, se qualcuno potrebbe averlo già un altro file: il
    /// volume tiene il conto solo di quelli di più file (`K_REFCNT`).
    fn share_back(&mut self, ds: DsId, snap: DsId, sino: Ino, dino: Ino, taken: Option<&BTreeSet<(u64, u64)>>) -> Result<bool, Error> {
        /// Record per volta (256 MB).
        const STEP: u64 = 4096;
        let Some(taken) = taken else { return Ok(false) };
        let size = self.stat(snap, sino)?.size;
        let part = |p: &mut Pool, at: u64| -> Result<Vec<(Key, Vec<u8>)>, Error> {
            let Pool { io, heads, .. } = p;
            heads.get_mut(&snap).unwrap().t()?.range(io, Key::new(sino, K_EXTENT, at), Key::new(sino, K_EXTENT, at + STEP))
        };
        let steps = || (0..blocks_of(size)).step_by(STEP as usize);
        for at in steps() {
            for (_, v) in part(self, at)? {
                let Some(q) = val_ptr(&v) else { continue };
                let Pool { io, heads, .. } = self;
                if taken.contains(&q.key()) || heads.get_mut(&snap).unwrap().t()?.get(io, &Key::new(0, K_REFCNT, q.id()))?.is_some() {
                    return Ok(false);
                }
            }
        }
        self.grows(ds, dino, size)?;
        let vault = {
            let Pool { io, heads, .. } = self;
            Self::vinfo(io, heads.get_mut(&snap).unwrap(), sino)?
        };
        for at in steps() {
            let l = part(self, at)?;
            let data: u64 = l.iter().filter_map(|(_, v)| val_ptr(v)).map(|p| p.psize as u64 * BS as u64).sum();
            let names = l.len() as u64 * 128;
            self.admit(ds, &|_, _| Ok((data + names, names, 0)))?;
            let Pool { io, heads, .. } = self;
            let h = heads.get_mut(&ds).unwrap();
            h.names += names;
            h.info.linear = Some(io.txg);
            h.info_dirty = true;
            if let Some(v) = &vault {
                h.rw()?.insert(io, Key::new(dino, K_VAULT, 0), v.clone())?;
            }
            for (k, v) in l {
                h.charge(val_ptr(&v).map_or(0, |p| p.psize as u64));
                h.rw()?.insert(io, Key::new(dino, K_EXTENT, k.off), v)?;
            }
        }
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let mut st = Self::stat_in(io, h, dino)?;
        st.size = size;
        Self::put_stat(io, h, &st)?;
        Ok(true)
    }

    /// Toglie un file, o una cartella con tutto ciò che contiene.
    fn remove_all(&mut self, ds: DsId, path: &str) -> Result<(), Error> {
        let Ok(i) = self.lookup(ds, path) else { return Ok(()) };
        if self.stat(ds, i)?.ftype != FileType::Dir {
            return self.unlink(ds, path);
        }
        let mut dirs = alloc::vec![String::from(path)];
        let mut i = 0;
        while let Some(d) = dirs.get(i).cloned() {
            for e in self.readdir(ds, &d)? {
                let f = alloc::format!("{d}/{}", e.name);
                if e.ftype == FileType::Dir { dirs.push(f) } else { self.unlink(ds, &f)? }
            }
            i += 1;
        }
        dirs.iter().rev().try_for_each(|d| self.rmdir(ds, d))
    }

    /// Il contenuto di `path` com'era nello snapshot `snap` di `ds`.
    pub fn read_version(&mut self, ds: DsId, snap: DsId, path: &str) -> Result<Vec<u8>, Error> {
        self.in_snapshot(ds, snap, |p| p.read_file(snap, path))
    }

    /// Snapshot automatici del volume (`None`: nessuno). Quelli già fatti restano.
    pub fn set_plan(&mut self, ds: DsId, plan: Option<Plan>) -> Result<(), Error> {
        if self.infos.get(&ds).ok_or(Error::NotFound)?.kind != DsKind::Fs {
            return Err(Error::Invalid);
        }
        let plan = plan.filter(|p| p.any());
        self.infos.get_mut(&ds).unwrap().plan = plan;
        let h = self.head(ds)?;
        h.info.plan = plan;
        h.info_dirty = true;
        self.sync()
    }

    /// Un passo del programma degli snapshot: ne fa uno se è ora, o ne toglie uno che non serve più (o il più
    /// vecchio non bloccato, se il pool è quasi pieno). Ritorna che cosa ha fatto; `None`: niente da fare.
    pub fn plan_step(&mut self) -> Result<Option<Planned>, Error> {
        let now = self.now;
        if now <= 0 {
            return Ok(None); // senza orologio le date non dicono niente
        }
        let (free, total) = self.space();
        let fs: Vec<(DsId, Plan)> = self.infos.values().filter_map(|i| Some((i.id, i.plan.filter(|_| i.kind == DsKind::Fs)?))).collect();
        for (ds, plan) in fs {
            // Dal più recente. Chi ha dei cloni non si tocca.
            let mut autos: Vec<DsInfo> = self.infos.values().filter(|i| i.kind == DsKind::Snapshot && i.origin == ds && i.name.contains("@auto-")).cloned().collect();
            autos.sort_by_key(|i| core::cmp::Reverse(i.created_txg));
            let can = |i: &DsInfo| i.hold <= now && !self.infos.values().any(|c| c.origin == i.id);
            let made: Vec<i64> = autos.iter().map(|i| i.made).collect();
            let out = if free < total / 8 {
                autos.iter().rev().find(|i| can(i))
            } else {
                let keep = plan.keep(&made);
                autos.iter().zip(keep).rev().find(|(i, k)| !k && can(i)).map(|x| x.0)
            };
            if let Some(i) = out {
                let (id, name) = (i.id, i.name.clone());
                self.destroy(id)?;
                return Ok(Some(Planned::Dropped(name)));
            }
            if free < total / 8 || !plan.due(made.first().copied(), now) {
                continue;
            }
            // Niente di nuovo dall'ultimo: un altro uguale non serve.
            let h = self.heads.get(&ds);
            let still = h.map_or(true, |h| h.dirty.is_empty() && h.tree.as_ref().map_or(true, |t| !t.is_dirty()));
            if still && autos.first().is_some_and(|i| i.root == self.infos[&ds].root) {
                continue;
            }
            let id = self.snapshot(ds, &alloc::format!("auto-{now}"))?;
            if plan.hold_days > 0 {
                self.hold(id, now + plan.hold_days as i64 * 86_400)?;
            }
            return Ok(Some(Planned::Made(self.infos[&id].name.clone())));
        }
        Ok(None)
    }

    /// Elimina un file system (senza snapshot) o uno snapshot (senza cloni). Lo spazio torna
    /// libero con il GC.
    pub fn destroy(&mut self, ds: DsId) -> Result<(), Error> {
        let info = self.infos.get(&ds).ok_or(Error::NotFound)?.clone();
        if self.infos.values().any(|i| i.origin == ds && i.id != ds) {
            return Err(Error::Busy);
        }
        if info.kind == DsKind::Snapshot && info.hold > self.now {
            return Err(Error::Held);
        }
        self.sync()?;
        let own = if info.kind == DsKind::Snapshot { self.only_in(&info)? } else { None };
        self.heads.remove(&ds);
        self.infos.remove(&ds);
        self.damaged.retain(|d| *d != ds);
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
        match own {
            Some(own) => {
                for p in &own {
                    self.io.free(p);
                }
                self.sync()?;
            }
            None => {
                self.sync()?;
                self.gc()?;
            }
        }
        // Via l'ultimo dataset illeggibile: le mappe incomplete si possono finalmente rifare.
        let part: Vec<usize> = (0..self.io.ndevs()).filter(|&d| self.io.devs[d].alive() && self.io.devs[d].partial).collect();
        if self.damaged.is_empty() && !part.is_empty() {
            self.rebuild_spacemaps(&part)?;
            self.sync()?;
        }
        Ok(())
    }

    // ================= volumi sigillati =================

    /// Tutto ciò che c'è nel volume tranne i contenuti, le cartelle prima di ciò che contengono. Oltre
    /// `max` voci si ferma: un albero contraffatto può girare in tondo.
    fn seal_walk(io: &mut Io, h: &mut Head, max: usize) -> Result<Vec<(Ino, seal::Entry)>, Error> {
        if Self::vinfo(io, h, ROOT_INO)?.is_some() || h.v.any == Some(true) {
            return Err(Error::Invalid);
        }
        let mut out = Vec::new();
        let mut todo = alloc::vec![(ROOT_INO, String::from("/"), FileType::Dir)];
        while let Some((ino, path, t)) = todo.pop() {
            if out.len() >= max {
                return Err(Error::BadSeal);
            }
            let st = Self::stat_in(io, h, ino)?;
            if st.ftype != t {
                return Err(Error::Corrupt);
            }
            let mut w = W::new();
            acl::enc(&Self::acl_in(io, h, &st)?, &mut w);
            let mut x = Vec::new();
            for (_, v) in h.t()?.range(io, Key::new(ino, K_XATTR, 0), Key::new(ino, K_XATTR + 1, 0))? {
                x.extend(Self::xattrs_dec(Some(v))?);
            }
            x.sort();
            let extra = if st.acl || !x.is_empty() {
                blake3::hash(&[w.0, Self::xattrs_enc(&x)].concat())
            } else {
                [0; 32]
            };
            if t == FileType::Dir {
                let mut kids = Vec::new();
                for (k, v) in h.t()?.range(io, Key::new(ino, K_DIRENT, 0), Key::new(ino, K_DIRENT + 1, 0))? {
                    let l = dirents_dec(&v)?;
                    // Una voce sotto la chiave di un altro nome si vedrebbe nell'elenco ma non si aprirebbe.
                    if l.iter().any(|e| Self::slot(h, ino, None, &e.0).key != k) {
                        return Err(Error::BadSeal);
                    }
                    kids.extend(l);
                }
                kids.sort_by(|a, b| b.0.cmp(&a.0));
                todo.extend(kids.into_iter().map(|(n, i, t)| (i, alloc::format!("{}/{}", path.trim_end_matches('/'), n), t)));
            }
            let size = if t == FileType::Dir { 0 } else { st.size };
            out.push((ino, seal::Entry { path, ftype: t, mode: st.mode, uid: st.uid, gid: st.gid, size, extra }));
        }
        Ok(out)
    }

    /// Firma ed elenco scritti nel volume.
    fn seal_text(io: &mut Io, h: &mut Head) -> Result<(Vec<u8>, Vec<u8>), Error> {
        let mut it = h.t()?.range(io, Key::new(0, K_SEAL, 0), Key::new(0, K_SEAL + 1, 0))?.into_iter();
        let (k, sig) = it.next().ok_or(Error::BadSeal)?;
        if k.off != 0 {
            return Err(Error::BadSeal);
        }
        Ok((sig[1..].to_vec(), it.flat_map(|(_, v)| v[1..].to_vec()).collect()))
    }

    /// Le voci del volume devono essere quelle dell'elenco, una per una.
    fn seal_index(io: &mut Io, h: &mut Head, list: Vec<(seal::Entry, Vec<seal::Hash>)>) -> Result<seal::Index, Error> {
        let have = Self::seal_walk(io, h, list.len())?;
        if have.len() != list.len() || have.iter().zip(&list).any(|(a, b)| a.1 != b.0) {
            return Err(Error::BadSeal);
        }
        Ok(have.into_iter().zip(list).filter(|(e, _)| e.1.ftype != FileType::Dir).map(|(e, l)| (e.0, l.1)).collect())
    }

    fn seal_make(&mut self, ds: DsId) -> Result<(Vec<u8>, seal::Index), Error> {
        let i = self.infos.get(&ds).ok_or(Error::NotFound)?;
        if i.crypt.is_some() {
            return Err(Error::Invalid);
        }
        let nocase = i.nocase;
        self.sync()?;
        self.head(ds)?;
        let Pool { io, heads, .. } = self;
        let list = Self::seal_walk(io, heads.get_mut(&ds).unwrap(), usize::MAX)?;
        let mut out = Vec::new();
        let mut index = seal::Index::new();
        for (ino, e) in list {
            let mut recs = Vec::new();
            for r in 0..e.records() {
                recs.push(seal::record(&self.read(ds, ino, r * REC as u64, REC)?, e.size, r));
            }
            if e.ftype != FileType::Dir {
                index.insert(ino, recs.clone());
            }
            out.push((e, recs));
        }
        Ok((seal::enc(nocase, &out), index))
    }

    /// Impronta di tutto il volume (nomi, permessi, regole, contenuti): è ciò che si firma. Uguale su
    /// ogni computer, a parità di contenuto. Volumi cifrati e cartelle protette non si sigillano.
    pub fn seal_digest(&mut self, ds: DsId) -> Result<[u8; 32], Error> {
        Ok(blake3::hash(&self.seal_make(ds)?.0))
    }

    /// Sigilla il volume con la firma `sig` se `ok(impronta, firma)` la accetta; se no non cambia niente
    /// (`BadSeal`). Da qui si legge soltanto; per cambiarlo se ne fa un altro ([`Pool::replace_fs`]).
    pub fn seal_volume(&mut self, ds: DsId, sig: &[u8], ok: &dyn Fn(&[u8; 32], &[u8]) -> bool) -> Result<[u8; 32], Error> {
        let i = self.infos.get(&ds).ok_or(Error::NotFound)?;
        if i.kind != DsKind::Fs || i.sealed {
            return Err(Error::ReadOnly);
        }
        if sig.len() > seal::SIG_MAX {
            return Err(Error::TooBig);
        }
        let (text, index) = self.seal_make(ds)?;
        let sum = blake3::hash(&text);
        if !ok(&sum, sig) {
            return Err(Error::BadSeal);
        }
        self.admit_names(ds, (text.len() + sig.len() + 64 * (2 + text.len() / SEAL_PIECE)) as u64)?;
        let Pool { io, heads, infos, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        for (n, b) in core::iter::once(sig).chain(text.chunks(SEAL_PIECE)).enumerate() {
            h.rw()?.insert(io, Key::new(0, K_SEAL, n as u64), raw_val(b))?;
        }
        h.info.sealed = true;
        h.info_dirty = true;
        h.seal = Some(index);
        infos.get_mut(&ds).unwrap().sealed = true;
        self.sync()?;
        Ok(sum)
    }

    /// Apre un volume sigillato: `ok(impronta, firma)` decide se la firma è buona, poi nomi, permessi e
    /// taglie devono essere quelli firmati. I contenuti si controllano a ogni lettura. Finché non riesce il
    /// volume non si legge (`BadSeal`).
    pub fn check_seal(&mut self, ds: DsId, ok: &dyn Fn(&[u8; 32], &[u8]) -> bool) -> Result<[u8; 32], Error> {
        self.head(ds)?;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        if !h.info.sealed {
            return Err(Error::Invalid);
        }
        h.seal = None;
        let (sig, text) = Self::seal_text(io, h)?;
        let sum = blake3::hash(&text);
        if !ok(&sum, &sig) {
            return Err(Error::BadSeal);
        }
        let (nocase, list) = seal::dec(&text)?;
        if nocase != h.info.nocase {
            return Err(Error::BadSeal);
        }
        h.seal = Some(Self::seal_index(io, h, list)?);
        Ok(sum)
    }

    /// Il sigillo è stato controllato da quando il pool è montato.
    pub fn seal_checked(&self, ds: DsId) -> bool {
        self.heads.get(&ds).is_some_and(|h| h.info.sealed && h.seal.is_some())
    }

    /// Cambia nome a un file system senza snapshot.
    pub fn rename_fs(&mut self, ds: DsId, name: &str) -> Result<(), Error> {
        if name.is_empty() || name.contains('@') || name.len() > NAME_MAX {
            return Err(Error::BadName);
        }
        if self.find(name).is_some() {
            return Err(Error::Exists);
        }
        if self.infos.get(&ds).ok_or(Error::NotFound)?.kind != DsKind::Fs {
            return Err(Error::Invalid);
        }
        if !self.snapshots_of(ds).is_empty() {
            return Err(Error::Busy);
        }
        self.set_name(ds, name)?;
        self.sync()
    }

    fn set_name(&mut self, ds: DsId, name: &str) -> Result<(), Error> {
        let h = self.head(ds)?;
        h.info.name = name.into();
        h.info_dirty = true;
        self.infos.get_mut(&ds).unwrap().name = name.into();
        Ok(())
    }

    /// `new` prende il nome di `old`, che sparisce: tutto o niente, anche se manca la corrente. `old` non
    /// deve avere snapshot.
    pub fn replace_fs(&mut self, new: DsId, old: DsId) -> Result<(), Error> {
        let name = self.infos.get(&old).ok_or(Error::NotFound)?.name.clone();
        let fs = |i: &DsInfo| i.kind == DsKind::Fs;
        if new == old || !self.infos.get(&new).is_some_and(fs) || !fs(&self.infos[&old]) {
            return Err(Error::Invalid);
        }
        if self.infos.values().any(|i| i.origin == old || i.origin == new && i.kind == DsKind::Snapshot) {
            return Err(Error::Busy);
        }
        self.sync()?;
        self.set_name(new, &name)?;
        self.heads.remove(&old);
        self.infos.remove(&old);
        self.damaged.retain(|d| *d != old);
        self.meta.remove(&mut self.io, &Key::new(old, M_DS, 0))?;
        self.sync()?;
        self.gc()
    }

    // ================= GC, scrub, verifica =================

    /// Marca i blocchi raggiungibili da tutte le radici (una bitmap per dispositivo).
    /// I sottoalberi condivisi tra snapshot e cloni si visitano una volta sola.
    fn mark(&mut self) -> Result<Vec<Bitmap>, Error> {
        self.mark_from(false)
    }

    /// `partial`: le radici danneggiate si segnano fin dove si leggono (solo per ricostruire).
    fn mark_from(&mut self, partial: bool) -> Result<Vec<Bitmap>, Error> {
        let mut marks: Vec<Bitmap> = self.io.devs.iter().map(|d| Bitmap::new(if d.dev.is_some() { d.blocks } else { 0 })).collect();
        let mut roots = Vec::new();
        if let Some(p) = self.meta_root() {
            roots.push(p);
        }
        let damaged: Vec<BlockPtr> = self.infos.values().filter(|i| self.damaged.contains(&i.id)).filter_map(|i| i.root).collect();
        roots.extend(self.infos.values().filter_map(|i| i.root));
        for r in roots {
            let tolerate = partial && damaged.contains(&r);
            let remap = self.io.remap.clone();
            let reshape = self.io.reshape.clone();
            let mut f = |p: &BlockPtr| {
                let e = crate::io::effective(&remap, &reshape, p);
                let d0 = e.dvas[0];
                if marks.get(d0.dev as usize).map(|m| m.get(d0.addr)).unwrap_or(false) {
                    return false;
                }
                for l in e.dvas() {
                    if let Some(m) = marks.get_mut(l.dev as usize) {
                        m.set_range(l.addr, e.dva_blocks(), true);
                    }
                }
                true
            };
            match btree::walk(&mut self.io, &r, &mut f) {
                Err(_) if tolerate => {}
                r => r?,
            }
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

    /// Dopo che il volume ha ripreso blocchi da uno snapshot, ciò che lascia può restare occupato anche se non lo
    /// tiene più nessuno: lo ritrova `gc`.
    pub fn may_leak(&self) -> bool {
        self.returned || self.infos.values().any(|f| f.kind == DsKind::Fs && f.linear.map_or(f.prev_snap > 0, |l| l > 0))
    }

    /// Raccolta dello spazio: libera i blocchi che nessuna radice raggiunge più (dopo la
    /// distruzione di snapshot o un rollback) e pulisce le tabelle di deduplica e reflink.
    pub fn gc(&mut self) -> Result<(), Error> {
        self.sync()?;
        let marks = self.mark()?;
        for d in 0..self.io.ndevs() {
            if !self.io.devs[d].alive() {
                continue;
            }
            self.io.free_unmarked(d, &marks[d]);
        }
        // I blocchi appena raccolti non passano da `Io::free`: fuori anche dal giro in corso.
        if let Some(ps) = self.pass.as_mut() {
            let io = &self.io;
            let live = |p: &BlockPtr| {
                let l = io.eff(p).dvas[0];
                marks.get(l.dev as usize).is_some_and(|m| m.get(l.addr))
            };
            let rest = ps.queue.split_off(ps.pos);
            ps.queue.extend(rest.into_iter().filter(|i| live(&i.p)));
            if let Some(sc) = ps.scan.as_mut() {
                sc.stack.retain(|x| live(&x.0));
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
                    let marked = |l: Dva| marks.get(l.dev as usize).map(|m| m.get(l.addr)).unwrap_or(false);
                    let alive = if kind == K_DEDUP {
                        dec_raw_ptr(&v).map(|p| marked(io.eff(&p).dvas[0])).unwrap_or(false)
                    } else {
                        // Per ogni nascita, dove sta oggi il blocco; un contatore vecchio non la conosce:
                        // vivo se lo è l'indirizzo o una sua rilocazione.
                        let d = Dva::from_id(k.off);
                        let refs = refs_dec(&v)?;
                        if refs.iter().all(|r| r.1 != ANY_BIRTH) {
                            let live: Vec<(u64, u64)> = refs.iter().copied().filter(|r| marked(io.at(d, r.1))).collect();
                            if !live.is_empty() && live.len() < refs.len() {
                                t.insert(io, k, refs_enc(&live))?;
                            }
                            !live.is_empty()
                        } else {
                            marked(d) || io.remap.range((k.off, 0)..=(k.off, u64::MAX)).any(|(_, l)| marked(*l)) || io.reshape.range((k.off, 0)..=(k.off, u64::MAX)).any(|(_, q)| marked(q.dvas[0]))
                        }
                    };
                    if !alive {
                        t.remove(io, &k)?;
                    }
                }
            }
            if h.info.prev_snap == 0 {
                // Senza snapshot non resta niente da ricordare.
                h.info.linear = Some(0);
            }
            h.info.dedup_gen = gen;
            h.info_dirty = true;
        }
        self.returned = false;
        self.sync()
    }

    /// Legge e verifica ogni copia di ogni blocco raggiungibile; ripara le copie danneggiate
    /// da quelle sane. Funziona anche sui dataset cifrati senza chiave. Tutto in una volta: per
    /// farlo a passi vedi [`Pool::start_pass`].
    pub fn scrub(&mut self) -> Result<ScrubReport, Error> {
        self.begin(true)?;
        self.finish_pass()
    }

    /// Il giro in corso, fino in fondo.
    pub(crate) fn finish_pass(&mut self) -> Result<ScrubReport, Error> {
        loop {
            let ds = self.protecting();
            match self.pass_step(usize::MAX) {
                Ok(Some(r)) => return Ok(r),
                Ok(None) => {}
                // Il volume tiene la protezione di prima; il resto del giro si fa lo stesso.
                Err(_) if ds.is_some() && self.protecting().is_none() => self.begin(true)?,
                Err(e) => return Err(e),
            }
        }
    }

    /// Comincia un giro di verifica e riparazione (o ricomincia da capo quello in corso). Se un disco
    /// è da ricostruire ([`Pool::behind`]) lo rimette in pari; se uno sta uscendo
    /// ([`Pool::leaving`]) lo svuota, se un volume cambia protezione ([`Pool::protecting`]) lo converte,
    /// e se non c'è altro da fare guarda solo quei blocchi. Ritorna subito: alberi e dati si leggono con
    /// [`Pool::pass_step`] mentre il pool si usa.
    pub fn start_pass(&mut self) -> Result<(), Error> {
        self.begin(self.behind() || (self.leaving().is_none() && self.protecting().is_none()))
    }

    /// Come [`Pool::check_trees`], ma a passi con [`Pool::pass_step`].
    pub fn start_trees(&mut self) -> Result<(), Error> {
        self.begin_pass(false, true)
    }

    fn begin(&mut self, verify: bool) -> Result<(), Error> {
        self.begin_pass(true, verify)
    }

    fn begin_pass(&mut self, data: bool, verify: bool) -> Result<(), Error> {
        self.begin_with(data, verify, None)
    }

    pub(crate) fn begin_compact(&mut self, c: Compact) -> Result<(), Error> {
        self.compacted = 0;
        self.begin_with(true, false, Some(Task::Compact(c)))
    }

    /// Un altro lavoro sposta blocchi, o ne ha più bisogno.
    pub(crate) fn busy_moving(&self) -> bool {
        self.pass.is_some() || self.behind() || self.leaving().is_some() || self.protecting().is_some() || !self.damaged.is_empty() || !self.missing().is_empty()
    }

    fn begin_with(&mut self, data: bool, verify: bool, task: Option<Task>) -> Result<(), Error> {
        self.pass = None;
        self.io.visit = None;
        self.sync()?;
        let mut ps = Pass { task, scan: None, data, queue: Vec::new(), pos: 0, full: false, map_only: false, noded: false, found: 0, total: 0, done: 0, passed: 0, rep: ScrubReport::default(), rebuild: data && self.behind(), drain: self.leaving().filter(|_| data), verify, scans: 0, map: 0, moved: 0 };
        self.begin_scan(&mut ps)?;
        self.pass = Some(ps);
        Ok(())
    }

    /// Verifica e ripara i soli alberi (metadati), senza leggere i dati.
    pub fn check_trees(&mut self) -> Result<ScrubReport, Error> {
        self.start_trees()?;
        let mut ps = self.pass.take().ok_or(Error::Corrupt)?;
        while !self.scan_step(&mut ps, usize::MAX)? {}
        self.io.visit = None;
        Ok(ps.rep)
    }

    fn begin_scan(&mut self, ps: &mut Pass) -> Result<(), Error> {
        self.io.visit = Some(Default::default());
        for d in 0..self.io.ndevs() {
            if self.io.devs[d].mapping {
                self.io.start_map(d);
            }
        }
        ps.found = 0;
        ps.scan = Some(Scan { stack: self.scan_roots(ps.data)?, nodes: 0, hole: false, rounds: 1, last: false });
        Ok(())
    }

    /// Radici di adesso, al contrario: si parte dal fondo.
    fn scan_roots(&mut self, data: bool) -> Result<Vec<(BlockPtr, bool, bool)>, Error> {
        self.sync()?;
        let mut v: Vec<(BlockPtr, bool, bool)> = self.infos.values().filter_map(|i| i.root).map(|p| (p, false, false)).collect();
        // Il volume da convertire, con i suoi snapshot.
        if let Some(d) = self.protecting().filter(|_| data) {
            v.extend(self.family(d).into_iter().map(|p| (p, false, true)));
        }
        v.extend(self.meta_root().map(|p| (p, true, false)));
        Ok(v)
    }

    /// Visita al massimo `max` nodi. Vero quando ogni blocco raggiungibile adesso è stato visto.
    fn scan_step(&mut self, ps: &mut Pass, max: usize) -> Result<bool, Error> {
        let Some(mut sc) = ps.scan.take() else { return Ok(true) };
        let goal = self.protecting().map(|d| self.infos[&d].goal());
        let disks = self.io.targets();
        // Dalla seconda visita (disco che esce) i nodi sono già controllati.
        let first = ps.scans == 0;
        let mut left = max;
        loop {
            while let Some((p, meta, family)) = sc.stack.pop() {
                if self.io.visit.as_ref().is_some_and(|v| v.dropped.contains(&p.key())) {
                    continue;
                }
                let e = self.io.eff(&p);
                let v = self.io.visit.get_or_insert_default();
                // Visto da un altro volume, non basta a chi si converte.
                if v.seen(e.dvas[0], family) {
                    continue;
                }
                let new = !v.seen(e.dvas[0], false);
                v.see(e.dvas[0], family);
                self.io.map(&p);
                if first && new && !ps.map_only {
                    ps.passed += e.dva_blocks() * e.copies as u64;
                }
                let out = new && ps.drain.is_some_and(|d| e.dvas().iter().any(|v| v.dev as usize == d));
                let conv = first && family && goal.is_some_and(|g| !self.io.has_red(&p, red_for(&g, &p, disks)));
                let mut pick = false;
                if new && !meta {
                    match ps.task.as_mut() {
                        Some(Task::Compact(c)) => pick = c.hits(&e),
                        Some(Task::Demote(d)) => d.offer(&self.io, &p, &e),
                        None => {}
                    }
                }
                let out = out || pick;
                if p.kind != crate::ptr::KIND_NODE {
                    let check = ps.verify && first && new;
                    if ps.data && (check || out || conv) {
                        ps.push(Item { p, conv, check });
                        if ps.queue.len() >= self.queue_max && !sc.last {
                            if ps.rebuild && !ps.noded && self.io.devs.iter().any(|s| s.mapping) {
                                ps.map_only = true;
                                ps.queue = Vec::new();
                                (ps.found, ps.total) = (0, 0);
                            } else {
                                ps.full = true;
                                ps.scan = Some(sc);
                                return Ok(false);
                            }
                        }
                    }
                    continue;
                }
                if first && new && !ps.noded && ps.task.is_none() && !ps.rep.check(&mut self.io, &p) {
                    if family {
                        return Err(Error::Corrupt);
                    }
                    sc.hole = true;
                    continue;
                }
                match btree::children(&mut self.io, &p) {
                    Ok(c) => sc.stack.extend(c.into_iter().map(|c| (c, meta, family))),
                    // Perso, e già nel rapporto: conta solo per chi ne ha bisogno.
                    Err(_) if first && (!new || ps.noded) && !family => sc.hole = true,
                    Err(e) => return Err(e),
                }
                // I nodi dell'albero meta si riscrivono alla fine, gli altri si separano a passi.
                if (ps.rebuild && first && new || out || conv) && !meta {
                    ps.push(Item { p, conv, check: false });
                }
                sc.nodes += 1;
                left = left.saturating_sub(1);
                if left == 0 && !sc.last {
                    ps.scan = Some(sc);
                    return Ok(false);
                }
            }
            if sc.last {
                ps.scans += !ps.map_only as u32;
                // Con nodi persi la mappa darebbe per liberi i loro blocchi: su quel disco ancora non si
                // scrive, e si riprova al prossimo giro.
                if !sc.hole {
                    self.io.finish_maps();
                }
                if core::mem::take(&mut ps.map_only) {
                    ps.noded = true;
                    self.begin_scan(ps)?;
                    return Ok(false);
                }
                return Ok(true);
            }
            // Da capo, per ciò che è cambiato nel frattempo.
            sc.last = max == usize::MAX || sc.nodes <= LAST_ROUND || sc.rounds >= 16;
            sc.stack = self.scan_roots(ps.data)?;
            sc.rounds += 1;
            sc.nodes = 0;
        }
    }

    /// Il giro in corso, se c'è.
    pub fn progress(&self) -> Option<Progress> {
        let p = self.pass.as_ref()?;
        let mut total = p.total;
        if p.scan.is_some() && p.scans == 0 {
            // Quanti ne verranno: come finora, per lo spazio occupato ancora da visitare.
            let used: u64 = self.io.devs.iter().filter(|s| s.active()).map(|s| s.blocks - s.free).sum();
            total = total.max((total as u128 * used as u128 / p.passed.max(1) as u128) as u64);
        }
        Some(Progress { done: p.done, total, rebuild: p.rebuild, leaving: p.drain, protecting: self.protecting().filter(|_| p.data), trees: !p.data, tidy: p.task.is_some() })
    }

    /// Un passo del giro: al massimo `max` blocchi. Alla fine ritorna il rapporto; `None` se resta
    /// da fare o se non c'è nessun giro. Se un disco non può uscire o un volume non può cambiare
    /// protezione (spazio che manca, dati persi) ritorna l'errore e il giro si ferma: il disco resta
    /// nel pool, il volume tiene la protezione di prima. Tra un passo e l'altro il pool si usa
    /// normalmente.
    pub fn pass_step(&mut self, max: usize) -> Result<Option<ScrubReport>, Error> {
        let Some(mut ps) = self.pass.take() else { return Ok(None) };
        self.forget_dropped(&ps);
        if ps.scan.is_some() && !ps.full {
            match self.scan_step(&mut ps, max) {
                Ok(_) => {
                    if let (true, Some(Task::Demote(d))) = (ps.scan.is_none(), ps.task.as_mut()) {
                        core::mem::take(&mut d.cold).into_values().for_each(|p| ps.push(Item { p, conv: false, check: false }));
                    }
                    if ps.full || ps.scan.is_none() {
                        // In ordine di posto: un disco rigido li legge quasi in fila.
                        let io = &self.io;
                        ps.queue.sort_by_cached_key(|i| {
                            let d = io.eff(&i.p).dvas[0];
                            (d.dev, d.addr)
                        });
                    }
                    self.pass = Some(ps);
                }
                Err(e) => return self.give_up(&ps).and(Err(e)),
            }
            return Ok(None);
        }
        let goal = self.protecting().map(|d| self.infos[&d].goal());
        let end = ps.pos.saturating_add(max).min(ps.queue.len());
        while ps.pos < end {
            let Item { p, conv, check } = ps.queue[ps.pos];
            ps.pos += 1;
            ps.done += 1;
            if self.io.visit.as_ref().is_some_and(|v| v.dropped.contains(&p.key())) {
                continue;
            }
            match ps.task.as_mut() {
                Some(Task::Compact(c)) => {
                    ps.moved += c.vacate(&mut self.io, &p)?;
                    self.compacted = c.moved;
                }
                Some(Task::Demote(_)) => ps.moved += self.demote(&p)?,
                None => {}
            }
            let ok = !check || ps.rep.check(&mut self.io, &p);
            if let Some(d) = ps.drain {
                match self.patient(|s| s.evacuate(&p, d)) {
                    Ok(n) => ps.moved += n,
                    Err(e) => return self.stay(d).and(Err(e)),
                }
            }
            if let Some(g) = goal.filter(|_| conv) {
                match self.patient(|s| s.convert(&p, &g)) {
                    Ok(0) => {}
                    Ok(n) => {
                        ps.moved += n;
                        ps.rep.converted += 1;
                    }
                    Err(e) => return self.stop_protection().and(Err(e)),
                }
            }
            if ok && ps.rebuild {
                // Senza spazio (o se il disco muore ora) il blocco resta com'è: meno separato, non perso.
                ps.moved += self.spread(&p).unwrap_or(0);
            }
            if ps.moved >= 1024 {
                break;
            }
        }
        if ps.pos < ps.queue.len() {
            // Gli indirizzi lasciati tornano liberi solo dopo la quarantena.
            let full = ps.moved >= 1024;
            if full {
                ps.moved = 0;
            }
            self.pass = Some(ps);
            if full {
                self.sync()?;
            }
            return Ok(None);
        }
        (ps.queue, ps.pos) = (Vec::new(), 0);
        if core::mem::take(&mut ps.full) {
            self.pass = Some(ps);
            return Ok(None);
        }
        if ps.drain.is_some() && (ps.scans == 1 || ps.found > 0) {
            // Niente di raggiungibile deve restare sul disco che esce: si riguarda finché non è vero.
            if ps.scans > 4 {
                return self.give_up(&ps).and(Err(Error::Busy));
            }
            self.begin_scan(&mut ps)?;
            self.pass = Some(ps);
            return Ok(None);
        }
        // Le space map hanno una copia sola ma sono derivabili: se rotte si ricostruiscono.
        self.sync()?;
        while ps.data && ps.task.is_none() && ps.map < self.io.ndevs() {
            let d = ps.map;
            ps.map += 1;
            let top = self.io.devs[d].top;
            if self.io.devs[d].alive() && top.0 != 0 {
                if self.io.load_spacemap_check(d, top).is_err() {
                    self.rebuild_spacemaps(&[d])?;
                    ps.rep.repaired += 1;
                }
                if ps.drain.is_none() {
                    // Un disco per passo. Un disco che esce, invece, esce subito dopo la visita.
                    self.pass = Some(ps);
                    return Ok(None);
                }
            }
        }
        self.io.visit = None;
        if ps.rebuild {
            // I metadati del pool (tre copie) si riscrivono sui dischi di adesso.
            self.meta.rewrite_all(&mut self.io)?;
            for s in self.io.devs.iter_mut().filter(|s| s.alive()) {
                s.rebuilding = s.mapping;
                s.old.clear();
            }
            ps.rep.salvaged = core::mem::take(&mut self.io.stats.salvaged);
        }
        if let Some(d) = ps.drain {
            if let Err(e) = self.leave(d) {
                return self.stay(d).and(Err(e));
            }
        }
        if let Some(d) = self.protecting().filter(|_| ps.data) {
            // Solo ora il volume dichiara la nuova protezione: prima non sarebbe vera.
            let goal = self.infos[&d].goal();
            self.set_props(d, goal, None)?;
        }
        self.sync()?;
        Ok(Some(ps.rep))
    }

    /// Dei blocchi liberati durante la visita interessano solo quelli che qualcuno aspetta ancora.
    fn forget_dropped(&mut self, ps: &Pass) {
        let Some(v) = self.io.visit.as_mut().filter(|v| v.dropped.len() > 4 * QUEUE_MAX) else { return };
        let mut keep = BTreeSet::new();
        let waiting = ps.queue[ps.pos..].iter().map(|i| &i.p).chain(ps.scan.iter().flat_map(|s| s.stack.iter().map(|x| &x.0)));
        for p in waiting {
            if v.dropped.contains(&p.key()) {
                keep.insert(p.key());
            }
        }
        v.dropped = keep;
    }

    /// Blocchi in coda al massimo in un giro (solo per le prove).
    #[doc(hidden)]
    pub fn set_queue(&mut self, max: usize) {
        self.queue_max = max.max(1);
    }

    /// Il giro si ferma per un errore: chi lo aspettava resta com'era.
    fn give_up(&mut self, ps: &Pass) -> Result<(), Error> {
        self.io.visit = None;
        match ps.drain {
            Some(d) => self.stay(d),
            None if ps.data => self.stop_protection(),
            None => Ok(()),
        }
    }

    /// Verifica completa (fsck): allocazione coerente con la raggiungibilità e struttura
    /// logica dei dataset aperti (voci di cartella, inode, link).
    pub fn verify(&mut self) -> Result<VerifyReport, Error> {
        self.sync()?;
        let marks = self.mark()?;
        let mut rep = VerifyReport::default();
        let inflight = self.io.in_flight_frees();
        for d in 0..self.io.ndevs() {
            if !self.io.devs[d].alive() || self.io.devs[d].mapping {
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
                        if rep.leaked_at.len() < 16 {
                            rep.leaked_at.push((d as u8, a));
                        }
                    }
                }
            }
        }
        let ids: Vec<DsId> = self.infos.keys().copied().collect();
        for id in ids {
            if self.infos[&id].crypt.is_some() && self.heads.get(&id).map(|h| h.tree.is_none()).unwrap_or(true) {
                continue;
            }
            let i = self.infos[&id].clone();
            let n = self.count_used(i.root)?;
            if i.used.is_some_and(|u| u != n) {
                rep.errors.push(alloc::format!("{}: {} blocchi contati, {} veri", i.name, i.used.unwrap(), n));
            }
            self.head(id)?;
            let Pool { io, heads, .. } = self;
            let h = heads.get_mut(&id).unwrap();
            let name = h.info.name.clone();
            let all = h.t()?.range(io, Key::MIN, Key::MAX)?;
            let mut inodes: BTreeMap<Ino, Stat> = BTreeMap::new();
            let mut links: BTreeMap<Ino, u32> = BTreeMap::new();
            let mut subdirs: BTreeMap<Ino, u32> = BTreeMap::new();
            let acls: BTreeSet<Ino> = all.iter().filter(|(k, _)| k.kind == K_ACL).map(|(k, _)| k.obj).collect();
            for (k, v) in &all {
                if k.kind == K_INODE {
                    inodes.insert(k.obj, Stat::dec(k.obj, v)?);
                }
            }
            for (k, v) in &all {
                if k.kind == K_DIRENT {
                    let list = dirents_dec(v)?;
                    // Senza maiuscole la chiave viene dal nome in chiaro: in una cassaforte chiusa non si sa.
                    let vault = Self::vinfo(io, h, k.obj)?.is_some();
                    let known = !(vault && h.info.nocase);
                    for (i, (n, ino, t)) in list.iter().enumerate() {
                        let (ino, t) = (*ino, *t);
                        let s = Self::slot(h, k.obj, None, n);
                        if known && list[..i].iter().any(|e| s.is(&e.0) != Ok(false)) {
                            rep.errors.push(alloc::format!("{}: nome {} doppio", name, n));
                        }
                        if known && s.key != *k {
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
                if (k.kind == K_EXTENT || k.kind == K_XATTR || k.kind == K_ACL || (k.kind == K_VAULT && k.obj != 0)) && !inodes.contains_key(&k.obj) {
                    rep.errors.push(alloc::format!("{}: dati orfani dell'inode {}", name, k.obj));
                }
            }
            if h.info.sealed {
                let ok = Self::seal_text(io, h).and_then(|(_, b)| seal::dec(&b)).and_then(|(_, l)| Self::seal_index(io, h, l));
                if let Err(e) = ok {
                    rep.errors.push(alloc::format!("{}: contenuto diverso dal sigillo ({:?})", name, e));
                }
            }
            if Self::has_limits(io, h)? {
                let (zones, lims) = Self::true_limits(io, h).unwrap_or_else(|e| {
                    rep.errors.push(alloc::format!("{}: limiti non controllati ({:?})", name, e));
                    Default::default()
                });
                for (i, z) in zones {
                    rep.errors.push(alloc::format!("{}: inode {} contato nella cartella sbagliata, non in {}", name, i, z));
                }
                for (id, l) in lims {
                    let is = Self::limit_in(io, h, id)?;
                    if is != Some(l) {
                        rep.errors.push(alloc::format!("{}: limite {:?} invece di {:?}", name, is, l));
                    }
                }
            }
            for (ino, s) in &inodes {
                if s.acl != acls.contains(ino) {
                    rep.errors.push(alloc::format!("{}: regole di accesso dell'inode {} fuori posto", name, ino));
                }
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

    /// Sostituisce un disco (guasto o mancante) con uno nuovo, almeno grande uguale. I blocchi
    /// tornano sul disco nuovo dagli altri (resilver), si separano le copie nate sullo stesso
    /// disco mentre mancava e si usa tutta la taglia nuova. Ciò che stava solo sul disco vecchio
    /// si recupera da lì se si legge ancora (`salvaged` nel rapporto), se no è perso (`lost`). Un
    /// rifiuto lascia il pool com'era.
    pub fn replace_device(&mut self, idx: usize, dev: Box<dyn BlockDevice>) -> Result<ScrubReport, Error> {
        self.start_replace(idx, dev)?;
        self.finish_pass()
    }

    /// Come [`Pool::replace_device`], ma ritorna appena il disco nuovo è nel pool: i blocchi si
    /// ricostruiscono con [`Pool::pass_step`], e dopo un riavvio con [`Pool::start_pass`].
    pub fn start_replace(&mut self, idx: usize, dev: Box<dyn BlockDevice>) -> Result<(), Error> {
        self.install(idx, NewDisk::Dev(dev))
    }

    /// La scorta migliore per il disco `idx`: abbastanza grande, della stessa classe se c'è, la più
    /// piccola che basta.
    pub fn spare_for(&self, idx: usize) -> Option<usize> {
        let old = self.io.devs.get(idx).filter(|s| !s.removed && !s.spare && !s.leaving)?;
        let fit = self.io.devs.iter().enumerate().filter(|(_, s)| s.alive() && s.spare && !s.scia && s.blocks >= old.blocks);
        fit.min_by_key(|(_, s)| (s.tier != old.tier, s.blocks)).map(|(i, _)| i)
    }

    /// Mette la scorta migliore al posto del disco `idx`, che manca, e comincia la ricostruzione
    /// (come [`Pool::start_replace`]). Ritorna il posto che la scorta occupava, ora tolto dal pool.
    pub fn use_spare(&mut self, idx: usize) -> Result<usize, Error> {
        let s = self.spare_for(idx).ok_or(Error::NotFound)?;
        self.install(idx, NewDisk::Spare(s))?;
        Ok(s)
    }

    fn install(&mut self, idx: usize, new: NewDisk) -> Result<(), Error> {
        self.no_log()?;
        let slot = self.io.devs.get(idx).ok_or(Error::Invalid)?;
        if slot.removed || slot.spare {
            return Err(Error::Invalid);
        }
        let size = match &new {
            NewDisk::Dev(d) => d.blocks(),
            NewDisk::Spare(s) => self.io.devs[*s].blocks,
        };
        if size < slot.blocks {
            return Err(Error::NoSpace);
        }
        // La mappa del disco nuovo la fa il giro, a passi. Con volumi illeggibili, o senza altri dischi
        // su cui scrivere, serve subito: la raggiungibilità si calcola prima di toccare il pool, così
        // se non si può non cambia nulla.
        self.sync()?;
        let later = self.damaged.is_empty() && (0..self.io.ndevs()).any(|d| d != idx && self.io.devs[d].usable());
        if !later {
            self.mark_from(!self.damaged.is_empty())?;
        }
        if matches!(&new, NewDisk::Spare(s) if !self.io.devs[*s].alive()) {
            return Err(Error::Io); // morta proprio ora
        }
        // Da qui al prossimo commit il superblocco vecchio resta valido: dopo un crash la scorta è
        // ancora scorta e il disco rotto manca ancora.
        let dev = match new {
            NewDisk::Dev(d) => d,
            NewDisk::Spare(s) => {
                let s = &mut self.io.devs[s];
                (s.spare, s.removed) = (false, true);
                s.dev.take().ok_or(Error::Invalid)?
            }
        };
        let dev = self.don(dev)?;
        let guid = self.rng.bytes();
        // Il disco vecchio, se risponde ancora, resta da leggere finché la ricostruzione non finisce.
        self.io.retire(idx);
        let s = &mut self.io.devs[idx];
        s.tier = if dev.rotational() { Tier::Slow } else { Tier::Fast };
        s.dev = Some(dev);
        s.failed = false;
        s.guid = guid;
        s.rebuilding = true;
        s.leaving = false;
        self.io.mark_all_spacemap_dirty(idx);
        self.io.devs[idx].blocks = size;
        if later {
            self.io.rebuild_spacemap(idx, &Bitmap::new(0));
            self.io.start_map(idx);
        } else {
            self.rebuild_spacemaps(&[idx])?;
        }
        self.start_pass()
    }

    /// Cambia la protezione di un volume esistente (copie o parità), dati già scritti e snapshot
    /// compresi, senza chiavi e senza riscrivere gli alberi (tabella di rimodellamento). Se lo
    /// spazio non basta si ferma con `NoSpace`: i blocchi già convertiti restano validi, il
    /// volume tiene la protezione di prima e si può riprovare. Ritorna i blocchi convertiti.
    pub fn set_protection(&mut self, ds: DsId, copies: u8, parity: u8) -> Result<u64, Error> {
        self.start_protection(ds, copies, parity)?;
        loop {
            if let Some(r) = self.pass_step(usize::MAX)? {
                return Ok(r.converted);
            }
        }
    }

    /// Come [`Pool::set_protection`], ma ritorna subito: i blocchi si convertono con
    /// [`Pool::pass_step`], e dopo un riavvio con [`Pool::start_pass`]. I blocchi nuovi nascono già con
    /// la protezione d'arrivo; il volume la dichiara alla fine (subito, se è più bassa di quella che
    /// ha). Mentre cambia se ne può scegliere un'altra, anche quella di partenza.
    pub fn start_protection(&mut self, ds: DsId, copies: u8, parity: u8) -> Result<(), Error> {
        let i = self.infos.get(&ds).ok_or(Error::NotFound)?;
        if i.kind != DsKind::Fs {
            return Err(Error::Invalid);
        }
        let old = i.props;
        let goal = Props { copies: copies.clamp(1, MAX_COPIES as u8), parity: parity.min(MAX_PARITY as u8), ..old };
        if self.leaving().is_some() || self.protecting().is_some_and(|d| d != ds) {
            return Err(Error::Busy);
        }
        if self.io.targets() <= goal.tolerates() {
            return Err(Error::NoSpace);
        }
        self.sync()?;
        self.set_props(ds, if goal.tolerates() < old.tolerates() { goal } else { old }, Some((goal.copies, goal.parity)))?;
        self.start_pass()
    }

    /// Il volume che sta cambiando protezione.
    pub fn protecting(&self) -> Option<DsId> {
        self.infos.values().find(|i| i.target.is_some()).map(|i| i.id)
    }

    /// Protezione d'arrivo (copie, parità) di un volume che la sta cambiando.
    pub fn protection_goal(&self, ds: DsId) -> Option<(u8, u8)> {
        self.infos.get(&ds)?.target
    }

    /// Il cambio di protezione si ferma: resta quella dichiarata.
    fn stop_protection(&mut self) -> Result<(), Error> {
        self.pass = None;
        self.io.visit = None;
        self.sync()?;
        if let Some(d) = self.protecting() {
            self.set_props(d, self.infos[&d].props, None)?;
        }
        self.sync()
    }

    /// Scrive protezione dichiarata e d'arrivo di un volume. Vuole `infos` aggiornato (dopo un `sync`).
    fn set_props(&mut self, ds: DsId, props: Props, target: Option<(u8, u8)>) -> Result<(), Error> {
        let i = self.infos.get_mut(&ds).ok_or(Error::NotFound)?;
        (i.props, i.target) = (props, target);
        let (v, red) = (i.enc(), ds_cfg(&i.goal(), None, 0).red);
        if let Some(h) = self.heads.get_mut(&ds) {
            (h.info.props, h.info.target) = (props, target);
            if let Some(t) = h.tree.as_mut() {
                t.cfg.red = red;
            }
        }
        self.meta.insert(&mut self.io, Key::new(ds, M_DS, 0), v)?;
        Ok(())
    }

    /// Radici di un volume e dei suoi snapshot.
    fn family(&self, ds: DsId) -> Vec<BlockPtr> {
        core::iter::once(ds).chain(self.snapshots_of(ds)).filter_map(|d| self.infos.get(&d)?.root).collect()
    }

    /// Porta il blocco `p` alla protezione `goal`. Ritorna i blocchi fisici scritti (0: l'aveva già).
    fn convert(&mut self, p: &BlockPtr, goal: &Props) -> Result<u64, Error> {
        let red = red_for(goal, p, self.io.targets());
        if self.io.has_red(p, red) {
            return Ok(0);
        }
        self.room(p.psize as u64 * red.copies.max(red.parity + 1) as u64)?;
        self.io.reshape_to(p, red)?;
        Ok(p.psize as u64)
    }

    /// Spazio per altri `n` blocchi di pool, senza toccare quello garantito ai volumi.
    fn room(&self, n: u64) -> Result<(), Error> {
        if self.headroom(0) < n { Err(Error::NoSpace) } else { Ok(()) }
    }

    /// Riprova `f` se manca lo spazio: quello appena lasciato torna libero dopo la quarantena.
    fn patient(&mut self, f: impl Fn(&mut Pool) -> Result<u64, Error>) -> Result<u64, Error> {
        for _ in 0..3 {
            match f(self) {
                Err(Error::NoSpace) => self.sync()?,
                r => return r,
            }
        }
        f(self)
    }

    /// Separa le copie dello stesso blocco finite sullo stesso disco (scritte quando i dischi
    /// erano troppo pochi) se ora ce n'è un altro. Ritorna i blocchi spostati.
    pub fn respread(&mut self) -> Result<u64, Error> {
        self.sync()?;
        let mut moved = 0;
        self.each(&mut |s, p| {
            moved += s.spread(p)?;
            Ok(true)
        })?;
        // I metadati del pool (tre copie) si riscrivono sui dischi di adesso.
        self.meta.rewrite_all(&mut self.io)?;
        self.sync()?;
        Ok(moved)
    }

    /// `respread` per un blocco solo.
    fn spread(&mut self, p: &BlockPtr) -> Result<u64, Error> {
        let mut moved = 0;
        for i in 1..self.io.eff(p).copies as usize {
            let e = self.io.eff(p);
            if e.parity > 0 || !e.dvas[..i].iter().any(|d| d.dev == e.dvas[i].dev) {
                continue;
            }
            let Some(to) = self.io.pick_target(p, i, None, usize::MAX) else { continue };
            if e.dvas().iter().any(|d| d.dev as usize == to) {
                continue;
            }
            let cols = self.io.read_columns(p)?;
            self.io.move_dva(p, i, &cols[i], to)?;
            moved += e.dva_blocks();
        }
        Ok(moved)
    }

    /// Dischi del pool che mancano (guasti o scollegati, non tolti apposta, non di scorta).
    pub fn missing(&self) -> Vec<usize> {
        self.io.devs.iter().enumerate().filter(|(_, s)| !s.alive() && !s.removed && !s.spare).map(|(i, _)| i).collect()
    }

    /// Identità del disco al posto `idx`; `None` se il posto è vuoto o il disco è stato tolto.
    pub fn device_guid(&self, idx: usize) -> Option<[u8; 16]> {
        self.io.devs.get(idx).filter(|s| !s.removed).map(|s| s.guid)
    }

    /// Toglie una scorta, o la memoria veloce, anche se non risponde più.
    pub fn remove_spare(&mut self, idx: usize) -> Result<(), Error> {
        let s = self.io.devs.get_mut(idx).filter(|s| s.spare && !s.removed).ok_or(Error::Invalid)?;
        (s.spare, s.scia, s.removed, s.dev) = (false, false, true, None);
        self.sync()
    }

    /// GUID dei dischi sostituiti che si leggono ancora, finché la ricostruzione non finisce: chi li
    /// stacca o li cancella prima perde ciò che stava solo lì.
    pub fn retired(&self) -> Vec<[u8; 16]> {
        self.io.devs.iter().flat_map(|s| s.old.iter().map(|o| o.guid)).collect()
    }

    /// Il disco `idx` si sta ricostruendo.
    pub fn rebuilding(&self, idx: usize) -> bool {
        self.io.devs.get(idx).is_some_and(|s| s.alive() && s.rebuilding)
    }

    /// Dischi di scorta, con vero se rispondono.
    pub fn spares(&self) -> Vec<(usize, bool)> {
        self.io.devs.iter().enumerate().filter(|(_, s)| s.spare && !s.scia && !s.removed).map(|(i, s)| (i, s.alive())).collect()
    }

    /// A un disco presente mancano blocchi: tornato dopo un'assenza, oppure sostituito e non ancora
    /// ricostruito. Ci pensa [`Pool::start_pass`]; il segno sopravvive ai riavvii.
    pub fn behind(&self) -> bool {
        self.io.devs.iter().any(|s| s.alive() && s.rebuilding)
    }

    /// Aggiunge un disco al pool (qualsiasi taglia): lo spazio è subito disponibile.
    pub fn add_device(&mut self, dev: Box<dyn BlockDevice>) -> Result<usize, Error> {
        self.join(dev, Use::Data)
    }

    /// Aggiunge un disco di scorta: resta vuoto finché [`Pool::use_spare`] non lo mette al posto di
    /// uno rotto.
    pub fn add_spare(&mut self, dev: Box<dyn BlockDevice>) -> Result<usize, Error> {
        self.join(dev, Use::Spare)
    }

    /// Aggiunge un SSD come memoria veloce dei dischi lenti ([`crate::scia`]): tiene una copia in più di ciò che si
    /// legge spesso, e si può perdere o togliere ([`Pool::remove_spare`]) quando si vuole. Uno per pool.
    pub fn add_scia(&mut self, dev: Box<dyn BlockDevice>) -> Result<usize, Error> {
        if self.scia().is_some() {
            return Err(Error::Exists);
        }
        if dev.rotational() || !crate::scia::fits(dev.blocks()) || !self.io.devs.iter().any(|s| s.active() && s.tier == Tier::Slow) {
            return Err(Error::Invalid);
        }
        let i = self.join(dev, Use::Scia)?;
        self.io.open_scia(crate::scia::RAM, true);
        Ok(i)
    }

    /// Il posto della memoria veloce, con vero se risponde.
    pub fn scia(&self) -> Option<(usize, bool)> {
        self.io.devs.iter().position(|s| s.scia && !s.removed).map(|i| (i, self.io.devs[i].alive()))
    }

    /// Quanto è servita la memoria veloce dall'avvio.
    pub fn scie(&self) -> crate::scia::Scie {
        self.io.scia.as_ref().map(|s| s.stats).unwrap_or_default()
    }

    /// Memoria per l'indice della memoria veloce al massimo; 0 la spegne. Si riparte da ciò che c'è sul disco.
    pub fn set_scia(&mut self, ram: usize) {
        self.io.scia = None;
        if ram > 0 {
            self.io.open_scia(ram, false);
        }
    }

    fn join(&mut self, dev: Box<dyn BlockDevice>, to: Use) -> Result<usize, Error> {
        if self.io.devs.iter().filter(|d| !d.removed).count() >= crate::io::MAX_DEVS || dev.blocks() < 4 * LABEL + 64 {
            return Err(Error::Invalid);
        }
        let dev = self.don(dev)?;
        let g = self.rng.bytes();
        let tier = if dev.rotational() { Tier::Slow } else { Tier::Fast };
        let i = self.io.add_device(dev, g, tier);
        match to {
            Use::Data => {}
            Use::Spare => self.io.devs[i].spare = true,
            Use::Scia => self.io.devs[i].lend(),
        }
        self.sync()?;
        Ok(i)
    }

    /// Togli il disco (es. guasto): il pool continua in modo degradato se ci sono copie.
    pub fn detach_device(&mut self, idx: usize) -> Result<Box<dyn BlockDevice>, Error> {
        self.io.devs.get_mut(idx).and_then(|s| s.dev.take()).ok_or(Error::NotFound)
    }

    /// Classe di un disco (SSD veloce / HDD lento). Di solito si deduce da solo (rotazionale).
    pub fn set_tier(&mut self, idx: usize, tier: Tier) -> Result<(), Error> {
        let s = self.io.devs.get_mut(idx).ok_or(Error::NotFound)?;
        s.tier = tier;
        self.sync()
    }

    /// Quanto è consumato un SSD, in percentuale (lo dice lui). Con tre SSD o più il più consumato riceve più
    /// scritture degli altri, così non si rompono tutti insieme.
    pub fn set_wear(&mut self, idx: usize, percent: u8) {
        if let Some(s) = self.io.devs.get_mut(idx) {
            s.wear = percent;
        }
    }

    pub fn tier(&self, idx: usize) -> Option<Tier> {
        self.io.devs.get(idx).map(|s| s.tier)
    }

    /// (byte liberi, byte totali, rimosso) per ogni disco.
    pub fn devices(&self) -> Vec<(u64, u64, bool)> {
        self.io.devs.iter().map(|s| (s.free * BS as u64, s.blocks * BS as u64, s.removed)).collect()
    }

    /// TRIM automatico dei blocchi liberati (predefinito: acceso).
    pub fn set_autotrim(&mut self, on: bool) {
        self.io.autotrim = on;
    }

    /// TRIM di tutto lo spazio libero (come `fstrim`). Ritorna i blocchi segnalati.
    pub fn trim(&mut self) -> Result<u64, Error> {
        self.sync()?;
        Ok(self.io.trim_all())
    }

    /// Ogni puntatore raggiungibile dai dataset (non dall'albero meta), una volta sola.
    fn each(&mut self, f: &mut dyn FnMut(&mut Pool, &BlockPtr) -> Result<bool, Error>) -> Result<(), Error> {
        let mut seen = crate::mappa::Places::default();
        let mut stack: Vec<BlockPtr> = self.infos.values().filter_map(|i| i.root).collect();
        while let Some(p) = stack.pop() {
            let at = self.io.eff(&p).dvas[0];
            if seen.get(at.dev, at.addr) {
                continue;
            }
            if p.kind == crate::ptr::KIND_NODE {
                stack.extend(btree::children(&mut self.io, &p)?);
            }
            if !f(self, &p)? {
                break;
            }
            let at = self.io.eff(&p).dvas[0];
            seen.insert(at.dev, at.addr);
        }
        Ok(())
    }

    /// Sposta i DVA scelti da `pick` (che riceve il puntatore effettivo, con gli indirizzi fisici,
    /// e dice anche la classe di destinazione). I blocchi
    /// condivisi con snapshot immutabili si spostano senza riscrivere gli alberi: la tabella di
    /// rilocazione traduce il vecchio indirizzo nel nuovo.
    fn relocate(&mut self, pick: &dyn Fn(&Io, &BlockPtr, usize) -> Option<Option<Tier>>, exclude: usize, budget: u64) -> Result<u64, Error> {
        self.sync()?;
        let mut moved = 0u64;
        self.each(&mut |s, p| {
            let e = s.io.eff(p);
            let want: Vec<(usize, Option<Tier>)> = (0..e.copies as usize).filter_map(|i| pick(&s.io, &e, i).map(|t| (i, t))).collect();
            if want.is_empty() {
                return Ok(true);
            }
            let cols = s.io.read_columns(p)?;
            for (i, t) in want {
                let to = s.io.pick_target(p, i, t, exclude).or_else(|| if t.is_some() { None } else { s.io.pick_target(p, i, None, exclude) });
                let Some(to) = to else {
                    if t.is_some() {
                        continue; // classe piena: il tiering riproverà
                    }
                    // Nessun disco libero per la colonna (stripe larga quanto il pool): il
                    // blocco si riscrive più stretto, con la stessa tolleranza ai guasti.
                    s.io.reshape_block(p)?;
                    moved += s.io.eff(p).dva_blocks();
                    break;
                };
                s.io.move_dva(p, i, &cols[i], to)?;
                moved += e.dva_blocks();
            }
            Ok(moved < budget)
        })?;
        self.sync()?;
        Ok(moved)
    }

    /// Toglie un disco dal pool a caldo: ogni blocco viene spostato sugli altri dischi (anche le
    /// colonne delle stripe, mantenendo i dischi distinti). Ritorna il disco liberato.
    pub fn remove_device(&mut self, idx: usize) -> Result<Box<dyn BlockDevice>, Error> {
        if !self.io.devs.get(idx).ok_or(Error::NotFound)?.alive() {
            return Err(Error::Invalid);
        }
        self.start_remove(idx)?;
        self.finish_pass()?;
        self.take_removed(idx).ok_or(Error::Invalid)
    }

    /// Toglie dal pool un disco che manca, senza metterne uno nuovo: ciò che aveva si ricostruisce
    /// sui dischi rimasti, con la stessa protezione dove bastano. Se qualche dato era solo lì
    /// ritorna `Corrupt` e il disco resta segnato come mancante: può ancora tornare, oppure si
    /// cancellano prima i file toccati.
    pub fn remove_missing(&mut self, idx: usize) -> Result<(), Error> {
        if !self.missing().contains(&idx) {
            return Err(Error::Invalid);
        }
        self.start_remove(idx)?;
        self.finish_pass()?;
        self.take_removed(idx);
        Ok(())
    }

    /// Come [`Pool::remove_device`] o [`Pool::remove_missing`], ma ritorna subito: il disco si svuota
    /// con [`Pool::pass_step`], e dopo un riavvio con [`Pool::start_pass`]. Alla fine è tolto e lo si
    /// riprende con [`Pool::take_removed`].
    pub fn start_remove(&mut self, idx: usize) -> Result<(), Error> {
        let s = self.io.devs.get(idx).ok_or(Error::NotFound)?;
        if s.removed || s.spare {
            return Err(Error::Invalid);
        }
        if !s.alive() && !self.damaged.is_empty() {
            return Err(Error::Corrupt); // interi volumi non leggibili senza quel disco
        }
        let others = self.io.devs.iter().enumerate().filter(|(i, d)| *i != idx && d.active()).count();
        if others == 0 || self.leaving().is_some_and(|d| d != idx) || self.protecting().is_some() {
            return Err(Error::Busy);
        }
        self.io.devs[idx].leaving = true;
        let res = self.meta.rewrite_all(&mut self.io).and_then(|_| self.start_pass());
        if let Err(e) = res {
            return self.stay(idx).and(Err(e));
        }
        Ok(())
    }

    /// Il disco che sta uscendo dal pool.
    pub fn leaving(&self) -> Option<usize> {
        self.io.devs.iter().position(|s| s.leaving && !s.removed)
    }

    /// Ripensamento: il disco che stava uscendo resta. Le copie già spostate tornano separate con un
    /// giro ([`Pool::behind`]).
    pub fn cancel_remove(&mut self) -> Result<(), Error> {
        let d = self.leaving().ok_or(Error::Invalid)?;
        self.stay(d)
    }

    /// Il disco vero dietro un posto ormai tolto dal pool.
    pub fn take_removed(&mut self, idx: usize) -> Option<Box<dyn BlockDevice>> {
        self.io.devs.get_mut(idx).filter(|s| s.removed)?.dev.take()
    }

    /// Il disco `d` non esce più.
    fn stay(&mut self, d: usize) -> Result<(), Error> {
        self.pass = None;
        self.io.visit = None;
        let s = &mut self.io.devs[d];
        s.leaving = false;
        s.rebuilding |= s.alive();
        self.sync()
    }

    /// Sposta (o ricostruisce) altrove ciò che il blocco `p` ha sul disco `d`.
    fn evacuate(&mut self, p: &BlockPtr, d: usize) -> Result<u64, Error> {
        let e = self.io.eff(p);
        let on: Vec<usize> = (0..e.copies as usize).filter(|&i| e.dvas[i].dev as usize == d).collect();
        if on.is_empty() {
            return Ok(0);
        }
        self.room(e.dva_blocks() * on.len() as u64)?;
        let cols = self.io.read_columns(p)?;
        for &i in &on {
            let Some(to) = self.io.pick_target(p, i, None, d) else {
                // Nessun disco libero per la colonna (stripe larga quanto il pool): il blocco si
                // riscrive più stretto, con la stessa tolleranza ai guasti.
                self.io.reshape_block(p)?;
                return Ok(self.io.eff(p).dva_blocks());
            };
            self.io.move_dva(p, i, &cols[i], to)?;
        }
        Ok(e.dva_blocks() * on.len() as u64)
    }

    /// Il disco `idx` esce dal pool: l'ultima visita degli alberi non ci ha trovato niente.
    fn leave(&mut self, idx: usize) -> Result<(), Error> {
        self.meta.rewrite_all(&mut self.io)?;
        self.sync()?;
        // Esce solo se il superblocco che lo dice è scritto.
        let s = &mut self.io.devs[idx];
        (s.removed, s.leaving, s.rebuilding) = (true, false, false);
        s.old.clear();
        self.sync()
    }

    /// Cambia la parte usata di un disco (per esempio dopo aver ridimensionato la partizione).
    /// Riducendo, i blocchi oltre la nuova fine vengono spostati prima. A caldo.
    pub fn resize_device(&mut self, idx: usize, new_blocks: u64) -> Result<(), Error> {
        let s = self.io.devs.get(idx).ok_or(Error::NotFound)?;
        if !s.alive() || s.scia || new_blocks < 4 * LABEL + 64 {
            return Err(Error::Invalid);
        }
        if new_blocks > s.dev.as_ref().unwrap().blocks() {
            return Err(Error::NoSpace);
        }
        let old = s.blocks;
        self.sync()?;
        self.no_log()?;
        if new_blocks < old {
            let end = new_blocks - LABEL;
            self.io.devs[idx].limit = end;
            let res = (|| -> Result<(), Error> {
                self.meta.rewrite_all(&mut self.io)?;
                self.sync()?;
                let d = idx as u8;
                self.relocate(&|_, e, i| {
                    let l = e.dvas[i];
                    if l.dev == d && l.addr + e.dva_blocks() > end { Some(None) } else { None }
                }, usize::MAX, u64::MAX)?;
                Ok(())
            })();
            if let Err(e) = res {
                self.io.devs[idx].limit = old - LABEL;
                return Err(e);
            }
        }
        // Nuova space map della taglia giusta, ricavata dalla raggiungibilità. Prima si
        // controlla, poi si toccano le strutture: un rifiuto lascia il pool com'era.
        let old_sm = self.io.spacemap_blocks(idx);
        let mut marks = self.mark()?;
        for a in old_sm {
            marks[idx].set(a, false);
        }
        if new_blocks < old && (new_blocks - LABEL..old).any(|a| marks[idx].get(a)) {
            self.io.devs[idx].limit = old - LABEL;
            return Err(Error::Busy);
        }
        self.io.mark_all_spacemap_dirty(idx);
        self.io.rebuild_spacemap_sized(idx, &marks[idx], new_blocks);
        self.sync()
    }

    /// Manutenzione dei livelli (da chiamare in sottofondo, per esempio ogni minuto):
    /// - i dati letti spesso che stanno solo sul lento salgono sul veloce se c'è posto;
    /// - con il veloce sopra `FAST_LOW` comincia un giro ([`Pool::pass_step`]) che porta sul lento i dati freddi
    ///   (poco letti, più vecchi).
    ///
    /// `budget`: blocchi da spostare al massimo. Con un altro giro in corso non fa niente.
    pub fn start_maintain(&mut self, budget: u64) -> Result<TierReport, Error> {
        self.tiered = TierReport::default();
        if !self.io.has_tiers() || self.pass.is_some() {
            return Ok(self.tiered);
        }
        let hot = core::mem::take(&mut self.io.hot);
        let heat = core::mem::take(&mut self.io.heat);
        // Quanto spostare per scendere a FAST_LOW (lo spazio liberato resta in quarantena per
        // qualche transazione, quindi non si può guardare l'occupazione mentre si sposta).
        let (used, total) = self.io.devs.iter().filter(|s| s.active() && s.tier == Tier::Fast).fold((0, 0), |(u, t), s| (u + s.blocks - s.free, t + s.blocks));
        let need = used.saturating_sub(total * crate::io::FAST_LOW / 100).min(budget);
        if !hot.is_empty() {
            self.sync()?;
        }
        for p in hot.into_values() {
            if self.io.fast_used_pct() >= crate::io::FAST_HIGH || self.tiered.promoted >= budget {
                break;
            }
            // Solo copie intere, tutte sul lento.
            let e = self.io.eff(&p);
            if e.parity > 0 || e.dvas().iter().any(|d| self.io.devs.get(d.dev as usize).is_none_or(|s| s.tier == Tier::Fast)) {
                continue;
            }
            if let Some(to) = self.io.pick_target(&p, 0, Some(Tier::Fast), usize::MAX) {
                let cols = self.io.read_columns(&p)?;
                self.io.move_dva(&p, 0, &cols[0], to)?;
                self.tiered.promoted += e.dva_blocks();
            }
        }
        if need > 0 && !self.busy_moving() {
            self.begin_with(true, false, Some(Task::Demote(Demote { cold: BTreeMap::new(), sum: 0, need, heat })))?;
        } else if self.tiered.promoted > 0 {
            self.sync()?;
        }
        Ok(self.tiered)
    }

    /// Come [`Pool::start_maintain`], fino in fondo.
    pub fn maintain(&mut self, budget: u64) -> Result<TierReport, Error> {
        let free = self.pass.is_none();
        self.start_maintain(budget)?;
        if free && self.pass.is_some() {
            self.finish_pass()?;
        }
        Ok(self.tiered)
    }

    /// Che cosa ha spostato l'ultima manutenzione.
    pub fn tiered(&self) -> TierReport {
        self.tiered
    }

    /// Porta un blocco sul livello lento. Ritorna i blocchi spostati.
    fn demote(&mut self, p: &BlockPtr) -> Result<u64, Error> {
        let cols = self.io.read_columns(p)?;
        let mut n = 0;
        for i in 0..cols.len() {
            let Some(to) = self.io.pick_target(p, i, Some(Tier::Slow), usize::MAX) else { continue };
            // Mai due copie sullo stesso disco: la ridondanza non deve scendere.
            let e = self.io.eff(p);
            if e.dvas().iter().enumerate().any(|(j, d)| j != i && d.dev as usize == to) {
                continue;
            }
            self.io.move_dva(p, i, &cols[i], to)?;
            n += e.dva_blocks();
        }
        self.tiered.demoted += n;
        Ok(n)
    }

    #[doc(hidden)]
    pub fn debug_reshaped(&self) -> usize {
        self.io.reshape.len()
    }

    #[doc(hidden)]
    pub fn debug_remap(&self) -> Vec<(u64, Dva)> {
        self.io.remap.iter().map(|(k, v)| (k.0, *v)).collect()
    }

    /// Accesso interno per l'invio/ricezione.
    pub(crate) fn parts(&mut self, ds: DsId) -> Result<(&mut Io, &mut Tree, Option<Keys>), Error> {
        self.head(ds)?;
        let Pool { io, heads, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let k = h.keys.clone();
        (h.v.any, h.v.limits) = (None, None); // l'albero può cambiare da fuori (ricezione)
        Ok((io, h.t()?, k))
    }

    pub(crate) fn salt_of(&mut self, ds: DsId) -> Result<[u8; 16], Error> {
        self.head(ds)?.salt.ok_or(Error::Locked)
    }

    pub(crate) fn placed(&self) -> u64 {
        self.io.placed
    }

    /// Mette in conto al volume i blocchi scritti da quando `placed` valeva `before`.
    pub(crate) fn charge(&mut self, ds: DsId, before: u64) -> Result<(), Error> {
        let n = self.io.placed - before;
        self.head(ds)?.charge(n);
        Ok(())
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

    /// Il volume che riceve prende i nomi come li ha lo snapshot che arriva.
    pub(crate) fn received_nocase(&mut self, ds: DsId, on: bool) -> Result<(), Error> {
        let h = self.head(ds)?;
        h.info.nocase = on;
        h.info_dirty = true;
        self.infos.get_mut(&ds).unwrap().nocase = on;
        Ok(())
    }

    /// Un volume ricevuto è sigillato se lo era quello inviato: l'elenco e la firma viaggiano col resto.
    pub(crate) fn received_seal(&mut self, ds: DsId) -> Result<(), Error> {
        self.head(ds)?;
        let Pool { io, heads, infos, .. } = self;
        let h = heads.get_mut(&ds).unwrap();
        let on = h.t()?.get(io, &Key::new(0, K_SEAL, 0))?.is_some();
        h.info.sealed = on;
        h.info_dirty = true;
        h.seal = None;
        infos.get_mut(&ds).unwrap().sealed = on;
        Ok(())
    }

    pub(crate) fn set_guid(&mut self, ds: DsId, guid: [u8; 16]) -> Result<(), Error> {
        let h = self.head(ds)?;
        h.info.guid = guid;
        h.info_dirty = true;
        self.infos.get_mut(&ds).unwrap().guid = guid;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// I volumi scritti prima dei limiti si leggono, e chi non ha niente in coda resta com'era.
    #[test]
    fn dataset_records_keep_their_old_shape() {
        let mut p = Pool::format(alloc::vec![Box::new(crate::dev::MemDev::new(8 * 256))], b"s").unwrap();
        let id = p.create_fs("v", FsOpts::default()).unwrap();
        p.sync().unwrap();
        let old = DsInfo { used: None, linear: None, ..p.info(id).unwrap().clone() };
        let v = old.enc();
        let i = DsInfo::dec(&v).unwrap();
        assert_eq!((i.used, i.quota, i.reserve, i.target), (None, 0, 0, None));
        let half = DsInfo { target: Some((2, 0)), ..old.clone() };
        assert_eq!(half.enc().len(), v.len() + 2);
        assert_eq!(DsInfo::dec(&half.enc()).unwrap().target, Some((2, 0)));
        for target in [None, Some((1, 0)), Some((1, 2))] {
            let i = DsInfo::dec(&DsInfo { target, used: Some(7), quota: 9, reserve: 8, ..old.clone() }.enc()).unwrap();
            assert_eq!((i.used, i.quota, i.reserve, i.target), (Some(7), 9, 8, target));
            assert_eq!((i.made, i.hold, i.plan, i.linear), (0, 0, None, None));
            let plan = Some(Plan { hourly: 3, hold_days: 9, ..Plan::default() });
            let i = DsInfo::dec(&DsInfo { target, made: -5, hold: 77, plan, linear: Some(4), ..old.clone() }.enc()).unwrap();
            assert_eq!((i.target, i.made, i.hold, i.plan, i.linear), (target, -5, 77, plan, Some(4)));
        }
        // Un volume vecchio si conta quando riceve il primo limite.
        p.write_file(id, "/f", &alloc::vec![7; 300_000]).unwrap();
        p.sync().unwrap();
        let real = p.info(id).unwrap().used;
        p.infos.get_mut(&id).unwrap().used = None;
        p.heads.get_mut(&id).unwrap().info.used = None;
        p.set_limits(id, 1 << 20, 0).unwrap();
        assert_eq!(p.info(id).unwrap().used, real);
        assert!(p.verify().unwrap().errors.is_empty());
    }
}
