//! Invio e ricezione di snapshot (replica, backup). L'invio incrementale confronta i due alberi
//! con le impronte di Merkle: i sottoalberi identici si saltano senza leggerli, quindi il costo
//! è proporzionale a ciò che è cambiato, non alla taglia del file system.
//! Il flusso è autenticato in coda con BLAKE3: un flusso troncato o alterato è rifiutato.

use crate::blake3;
use crate::btree::{self, raw_val, val_ptr, Key};
use crate::enc::{R, W};
use crate::fs::{DsId, DsKind, Pool, Props, K_DEDUP, K_REFCNT};
use crate::ptr::{BlockPtr, KIND_DATA, KIND_NODE};
use crate::Error;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec::Vec;

const MAGIC: &[u8; 8] = b"KTSUSEND";
/// Lo stesso, da un volume che non distingue le maiuscole: chi non lo sa fare lo rifiuta.
const MAGIC_NOCASE: &[u8; 8] = b"KTSUSENI";
const OP_PUT_RAW: u8 = 1;
const OP_PUT_DATA: u8 = 2;
const OP_DEL: u8 = 3;

fn local(k: &Key) -> bool {
    k.obj == 0 && (k.kind == K_REFCNT || k.kind == K_DEDUP)
}

/// Nodi di un albero (impronte) e foglie non presenti in `prune`.
fn scan(pool: &mut Pool, ds: DsId, root: &BlockPtr, prune: &BTreeSet<[u8; 32]>) -> Result<(BTreeSet<[u8; 32]>, Vec<BlockPtr>), Error> {
    let (io, _, _) = pool.parts(ds)?;
    let mut all = BTreeSet::new();
    let mut leaves = Vec::new();
    let mut f = |p: &BlockPtr| {
        if p.kind != KIND_NODE {
            return false;
        }
        all.insert(p.sum);
        if prune.contains(&p.sum) {
            return false;
        }
        if p.level == 0 {
            leaves.push(*p);
        }
        true
    };
    btree::walk(io, root, &mut f)?;
    Ok((all, leaves))
}

fn items(pool: &mut Pool, ds: DsId, leaves: &[BlockPtr]) -> Result<BTreeMap<Key, Vec<u8>>, Error> {
    let (io, _, keys) = pool.parts(ds)?;
    let mut m = BTreeMap::new();
    for l in leaves {
        for (k, v) in btree::leaf_items(io, l, keys.as_ref())? {
            m.insert(k, v);
        }
    }
    Ok(m)
}

fn same(a: &[u8], b: &[u8]) -> bool {
    match (val_ptr(a), val_ptr(b)) {
        (Some(x), Some(y)) => x.sum == y.sum && x.lsize == y.lsize,
        _ => a == b,
    }
}

/// Flusso da `from` (snapshot precedente, o niente per un invio completo) a `to` (snapshot).
pub fn send(pool: &mut Pool, from: Option<DsId>, to: DsId) -> Result<Vec<u8>, Error> {
    let ti = pool.info(to)?.clone();
    if ti.kind != DsKind::Snapshot {
        return Err(Error::Invalid);
    }
    let troot = ti.root.ok_or(Error::Corrupt)?;
    let (from_items, to_items, from_guid) = match from {
        Some(f) => {
            let fi = pool.info(f)?.clone();
            if fi.kind != DsKind::Snapshot || fi.origin != ti.origin || fi.created_txg >= ti.created_txg {
                return Err(Error::Invalid);
            }
            let froot = fi.root.ok_or(Error::Corrupt)?;
            let (fset, _) = scan(pool, f, &froot, &BTreeSet::new())?;
            let (tset, tleaves) = scan(pool, to, &troot, &fset)?;
            let (_, fleaves) = scan(pool, f, &froot, &tset)?;
            (items(pool, f, &fleaves)?, items(pool, to, &tleaves)?, fi.guid)
        }
        None => {
            let (_, tleaves) = scan(pool, to, &troot, &BTreeSet::new())?;
            (BTreeMap::new(), items(pool, to, &tleaves)?, [0u8; 16])
        }
    };
    let salt = pool.salt_of(to)?;
    let snap = ti.name.rsplit('@').next().unwrap_or("").as_bytes().to_vec();
    let mut w = W::new();
    w.bytes(if ti.nocase { MAGIC_NOCASE } else { MAGIC }).bytes(&from_guid).bytes(&ti.guid).bytes(&salt).blob(&snap);
    w.u8(ti.props.compress as u8).u8(ti.props.dedup as u8).u8(ti.props.copies).u8(ti.props.parity);
    let mut ops = W::new();
    let mut count = 0u64;
    for (k, v) in &to_items {
        if local(k) || from_items.get(k).map(|o| same(o, v)).unwrap_or(false) {
            continue;
        }
        ops.u64(k.obj).u8(k.kind).u64(k.off);
        match val_ptr(v) {
            Some(p) => {
                let (io, _, keys) = pool.parts(to)?;
                let data = io.read(&p, keys.as_ref())?;
                ops.u8(OP_PUT_DATA).u32(data.len() as u32).bytes(&data);
            }
            None => {
                ops.u8(OP_PUT_RAW).u32(v.len() as u32 - 1).bytes(&v[1..]);
            }
        }
        count += 1;
    }
    for k in from_items.keys() {
        if !local(k) && !to_items.contains_key(k) {
            ops.u64(k.obj).u8(k.kind).u64(k.off).u8(OP_DEL);
            count += 1;
        }
    }
    w.u64(count).bytes(&ops.0);
    let h = blake3::hash(&w.0);
    w.bytes(&h);
    Ok(w.0)
}

/// Applica un flusso. Invio completo: crea il file system `fs_name`. Incrementale: il file
/// system deve avere lo snapshot di partenza (viene riportato lì prima di applicare).
/// Ritorna lo snapshot ricevuto.
pub fn receive(pool: &mut Pool, fs_name: &str, stream: &[u8]) -> Result<DsId, Error> {
    if stream.len() < 32 + 8 || blake3::hash(&stream[..stream.len() - 32]) != stream[stream.len() - 32..] {
        return Err(Error::Corrupt);
    }
    let mut r = R::new(&stream[..stream.len() - 32]);
    let magic = r.take(8)?;
    let nocase = magic == MAGIC_NOCASE;
    if magic != MAGIC && !nocase {
        return Err(Error::Invalid);
    }
    let from_guid: [u8; 16] = r.arr()?;
    let to_guid: [u8; 16] = r.arr()?;
    let salt: [u8; 16] = r.arr()?;
    let snap = String::from_utf8(r.blob()?.to_vec()).map_err(|_| Error::Corrupt)?;
    let props = Props { compress: r.u8()? != 0, dedup: r.u8()? != 0, copies: r.u8()?, parity: r.u8()? };
    let fs = if from_guid == [0; 16] {
        pool.new_received(fs_name, salt, to_guid, props)?
    } else {
        let fs = pool.find(fs_name).ok_or(Error::NotFound)?;
        let base = pool.snapshots_of(fs).into_iter().find(|s| pool.info(*s).map(|i| i.guid == from_guid).unwrap_or(false)).ok_or(Error::NotFound)?;
        pool.rollback(fs, base)?;
        fs
    };
    pool.received_nocase(fs, nocase)?;
    let count = r.u64()?;
    let before = pool.placed();
    for _ in 0..count {
        let k = Key::new(r.u64()?, r.u8()?, r.u64()?);
        let op = r.u8()?;
        let (io, tree, keys) = pool.parts(fs)?;
        match op {
            OP_PUT_RAW => {
                let n = r.u32()? as usize;
                tree.insert(io, k, raw_val(r.take(n)?))?;
            }
            OP_PUT_DATA => {
                let n = r.u32()? as usize;
                let data = r.take(n)?;
                let red = crate::io::Red { copies: props.copies, parity: props.parity, hot: data.len() <= crate::fs::SMALL_HOT };
                let p = io.write(data.to_vec(), 0, KIND_DATA, 0, red, keys.as_ref(), props.compress)?;
                tree.insert(io, k, btree::ptr_val(&p, &[]))?;
            }
            OP_DEL => {
                tree.remove(io, &k)?;
            }
            _ => return Err(Error::Corrupt),
        }
    }
    pool.charge(fs, before)?;
    if r.left() != 0 {
        return Err(Error::Corrupt);
    }
    pool.received_seal(fs)?;
    let s = pool.snapshot(fs, &snap)?;
    pool.set_guid(s, to_guid)?;
    pool.sync()?;
    Ok(s)
}
