//! B+albero copy-on-write con caricamento pigro. Un solo spazio di chiavi (oggetto, tipo,
//! offset) come Btrfs e bcachefs. I nodi modificati non sovrascrivono mai i vecchi: al commit
//! si scrivono dal basso verso l'alto e i vecchi finiscono in `drops`.
//!
//! Convenzione dei valori: primo byte `VAL_RAW` (byte opachi) o `VAL_PTR` (puntatore di blocco
//! seguito da byte extra). Nelle foglie i puntatori stanno nel prefisso in chiaro del blocco:
//! scrub, GC e invio grezzo seguono l'albero anche senza le chiavi del dataset (come ZFS).

use crate::crypto::Keys;
use crate::enc::{R, W};
use crate::io::{Io, Prepared, Red};
use crate::par::{Executor, Job, Serial};
use crate::ptr::{BlockPtr, KIND_DATA, KIND_NODE, PTR_MAX};
use crate::Error;
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;

pub const NODE_SIZE: usize = 16384;
/// Valore massimo: almeno quattro elementi per foglia.
pub const MAX_VAL: usize = 3600;
/// Con nodi da 16 KB ogni livello moltiplica almeno per 40: dodici bastano a qualunque disco.
const LEVEL_MAX: u8 = 12;
pub const VAL_RAW: u8 = 0;
pub const VAL_PTR: u8 = 1;
const KEY_SIZE: usize = 17;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default, Hash)]
pub struct Key {
    pub obj: u64,
    pub kind: u8,
    pub off: u64,
}

impl Key {
    pub const MIN: Key = Key { obj: 0, kind: 0, off: 0 };
    pub const MAX: Key = Key { obj: u64::MAX, kind: u8::MAX, off: u64::MAX };
    pub const fn new(obj: u64, kind: u8, off: u64) -> Key {
        Key { obj, kind, off }
    }
    fn enc(&self, w: &mut W) {
        w.u64(self.obj).u8(self.kind).u64(self.off);
    }
    fn dec(r: &mut R) -> Result<Key, Error> {
        Ok(Key { obj: r.u64()?, kind: r.u8()?, off: r.u64()? })
    }
}

/// Valore con puntatore incorporato.
pub fn ptr_val(p: &BlockPtr, extra: &[u8]) -> Vec<u8> {
    let mut w = W::new();
    w.u8(VAL_PTR);
    p.encode(&mut w);
    w.bytes(extra);
    w.0
}

pub fn raw_val(b: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(b.len() + 1);
    v.push(VAL_RAW);
    v.extend_from_slice(b);
    v
}

/// Puntatore contenuto in un valore, se c'è.
pub fn val_ptr(v: &[u8]) -> Option<BlockPtr> {
    if v.first() == Some(&VAL_PTR) {
        BlockPtr::decode(&mut R::new(&v[1..])).ok()
    } else {
        None
    }
}

/// Byte extra dopo il puntatore in un valore `VAL_PTR`.
fn val_extra(v: &[u8]) -> &[u8] {
    let mut r = R::new(&v[1..]);
    match BlockPtr::decode(&mut r) {
        Ok(_) => &v[1 + r.pos..],
        Err(_) => &[],
    }
}

pub enum Child {
    Disk(BlockPtr),
    Mem(Box<Node>),
}

pub struct Node {
    pub level: u8,
    pub keys: Vec<Key>,
    pub vals: Vec<Vec<u8>>,
    pub kids: Vec<Child>,
    dirty: bool,
    orig: Option<BlockPtr>,
    /// Usato dall'ultima volta che si è fatto posto (`Tree::shrink`).
    used: bool,
}

impl Node {
    fn leaf() -> Node {
        Node { level: 0, keys: Vec::new(), vals: Vec::new(), kids: Vec::new(), dirty: true, orig: None, used: true }
    }
    fn size(&self) -> usize {
        if self.level == 0 {
            5 + self.vals.iter().map(|v| KEY_SIZE + 5 + v.len()).sum::<usize>()
        } else {
            3 + self.kids.len() * (KEY_SIZE + PTR_MAX)
        }
    }
    fn len(&self) -> usize {
        self.keys.len()
    }
    fn touch(&mut self, drops: &mut Vec<BlockPtr>) {
        if !self.dirty {
            self.dirty = true;
            if let Some(o) = self.orig.take() {
                drops.push(o);
            }
        }
    }
    /// Figlio che copre `k`: l'ultimo con chiave minima <= k.
    fn route(&self, k: &Key) -> usize {
        match self.keys.binary_search(k) {
            Ok(i) => i,
            Err(0) => 0,
            Err(i) => i - 1,
        }
    }

    fn encode(&self) -> (Vec<u8>, usize) {
        let mut w = W::new();
        if self.level > 0 {
            w.u8(self.level).u16(self.keys.len() as u16);
            for (k, c) in self.keys.iter().zip(&self.kids) {
                k.enc(&mut w);
                match c {
                    Child::Disk(p) => p.encode(&mut w),
                    Child::Mem(n) => n.orig.expect("figlio non scritto").encode(&mut w),
                }
            }
            let n = w.0.len();
            return (w.0, n);
        }
        let ptrs: Vec<BlockPtr> = self.vals.iter().filter_map(|v| val_ptr(v)).collect();
        w.u8(0).u16(self.keys.len() as u16).u16(ptrs.len() as u16);
        for p in &ptrs {
            p.encode(&mut w);
        }
        let clear = w.0.len();
        let mut pi = 0u16;
        for (k, v) in self.keys.iter().zip(&self.vals) {
            k.enc(&mut w);
            if val_ptr(v).is_some() {
                w.u8(VAL_PTR).u16(pi).blob(val_extra(v));
                pi += 1;
            } else {
                w.u8(VAL_RAW).blob(&v[1..]);
            }
        }
        (w.0, clear)
    }

    /// Anche con l'impronta giusta il contenuto può essere falso: chi scorre l'albero conta su chiavi in
    /// ordine e su almeno un figlio nei nodi interni.
    fn decode(b: &[u8], orig: BlockPtr) -> Result<Node, Error> {
        let mut r = R::new(b);
        let level = r.u8()?;
        let n = r.u16()? as usize;
        if level > LEVEL_MAX || (level > 0 && n == 0) {
            return Err(Error::Corrupt);
        }
        let mut node = Node { level, keys: Vec::with_capacity(n), vals: Vec::new(), kids: Vec::new(), dirty: false, orig: Some(orig), used: true };
        if level > 0 {
            for _ in 0..n {
                node.keys.push(Key::dec(&mut r)?);
                let p = BlockPtr::decode(&mut r)?;
                if p.kind != KIND_NODE || p.level != level - 1 {
                    return Err(Error::Corrupt);
                }
                node.kids.push(Child::Disk(p));
            }
            return node.ordered();
        }
        let np = r.u16()? as usize;
        let mut ptrs = Vec::with_capacity(np);
        for _ in 0..np {
            ptrs.push(BlockPtr::decode(&mut r)?);
        }
        for _ in 0..n {
            node.keys.push(Key::dec(&mut r)?);
            let tag = r.u8()?;
            if tag == VAL_PTR {
                let i = r.u16()? as usize;
                let extra = r.blob()?;
                node.vals.push(ptr_val(ptrs.get(i).ok_or(Error::Corrupt)?, extra));
            } else {
                node.vals.push(raw_val(r.blob()?));
            }
        }
        node.ordered()
    }

    fn ordered(self) -> Result<Node, Error> {
        if self.keys.windows(2).any(|k| k[0] >= k[1]) {
            return Err(Error::Corrupt);
        }
        Ok(self)
    }
}

/// Parametri di scrittura dei nodi.
#[derive(Clone)]
pub struct Cfg {
    pub crypt: Option<Keys>,
    pub red: Red,
}

pub struct Tree {
    root: Child,
    pub drops: Vec<BlockPtr>,
    pub cfg: Cfg,
    /// Chiavi cambiate dall'ultimo salvataggio (`Pool::save`). `None`: troppe, o non si sa.
    pub touched: Option<BTreeSet<Key>>,
}

/// Oltre queste chiavi conviene chiudere una transazione.
const TOUCH_MAX: usize = 2048;

fn load<'a>(io: &mut Io, c: &'a mut Child, cfg: &Cfg) -> Result<&'a mut Node, Error> {
    if let Child::Disk(p) = c {
        let p = *p;
        let b = io.read(&p, cfg.crypt.as_ref())?;
        let n = Node::decode(&b, p)?;
        if n.level != p.level {
            return Err(Error::Corrupt);
        }
        *c = Child::Mem(Box::new(n));
        io.nodes += 1;
    }
    match c {
        Child::Mem(n) => {
            n.used = true;
            Ok(n)
        }
        Child::Disk(_) => unreachable!(),
    }
}

fn split(n: &mut Node) -> (Key, Node) {
    let m = if n.level == 0 {
        let half = n.size() / 2;
        let mut acc = 5;
        let mut m = 0;
        while m < n.len() - 1 && acc < half {
            acc += KEY_SIZE + 5 + n.vals[m].len();
            m += 1;
        }
        m.max(1)
    } else {
        n.len() / 2
    };
    let mut s = Node { level: n.level, keys: n.keys.split_off(m), vals: Vec::new(), kids: Vec::new(), dirty: true, orig: None, used: true };
    if n.level == 0 {
        s.vals = n.vals.split_off(m);
    } else {
        s.kids = n.kids.split_off(m);
    }
    (s.keys[0], s)
}

fn drop_val(old: &[u8], new: Option<&[u8]>, drops: &mut Vec<BlockPtr>) {
    if let Some(p) = val_ptr(old) {
        if new.and_then(val_ptr).map(|q| q.key()) != Some(p.key()) {
            drops.push(p);
        }
    }
}

fn insert_rec(io: &mut Io, n: &mut Node, k: Key, v: Vec<u8>, cfg: &Cfg, drops: &mut Vec<BlockPtr>) -> Result<(Option<Vec<u8>>, Option<(Key, Node)>), Error> {
    n.touch(drops);
    let old = if n.level == 0 {
        match n.keys.binary_search(&k) {
            Ok(i) => {
                drop_val(&n.vals[i], Some(&v), drops);
                Some(core::mem::replace(&mut n.vals[i], v))
            }
            Err(i) => {
                n.keys.insert(i, k);
                n.vals.insert(i, v);
                None
            }
        }
    } else {
        let i = n.route(&k);
        let child = load(io, &mut n.kids[i], cfg)?;
        let (old, sp) = insert_rec(io, child, k, v, cfg, drops)?;
        if let Some((sk, sn)) = sp {
            n.keys.insert(i + 1, sk);
            n.kids.insert(i + 1, Child::Mem(Box::new(sn)));
            io.nodes += 1;
        }
        old
    };
    let sp = if n.size() > NODE_SIZE && n.len() > 1 { Some(split(n)) } else { None };
    Ok((old, sp))
}

fn remove_rec(io: &mut Io, n: &mut Node, k: &Key, cfg: &Cfg, drops: &mut Vec<BlockPtr>) -> Result<Option<Vec<u8>>, Error> {
    if n.level == 0 {
        return Ok(match n.keys.binary_search(k) {
            Ok(i) => {
                n.touch(drops);
                n.keys.remove(i);
                let v = n.vals.remove(i);
                drop_val(&v, None, drops);
                Some(v)
            }
            Err(_) => None,
        });
    }
    let i = n.route(k);
    let r = {
        let child = load(io, &mut n.kids[i], cfg)?;
        remove_rec(io, child, k, cfg, drops)?
    };
    if r.is_none() {
        return Ok(None);
    }
    n.touch(drops);
    let (empty, small) = match &n.kids[i] {
        Child::Mem(c) => (c.len() == 0, c.size() < NODE_SIZE / 4),
        _ => (false, false),
    };
    if empty {
        let lower = n.keys[i];
        n.keys.remove(i);
        n.kids.remove(i);
        if i == 0 && !n.keys.is_empty() {
            n.keys[0] = lower;
        }
    } else if small && n.len() > 1 {
        // Fusione con il vicino se il risultato sta in un nodo.
        let (l, r) = if i + 1 < n.len() { (i, i + 1) } else { (i - 1, i) };
        load(io, &mut n.kids[l], cfg)?;
        load(io, &mut n.kids[r], cfg)?;
        let fits = match (&n.kids[l], &n.kids[r]) {
            (Child::Mem(a), Child::Mem(b)) => a.size() + b.size() <= NODE_SIZE,
            _ => false,
        };
        if fits {
            let rk = n.kids.remove(r);
            n.keys.remove(r);
            let Child::Mem(mut rn) = rk else { unreachable!() };
            rn.touch(drops);
            let Child::Mem(ln) = &mut n.kids[l] else { unreachable!() };
            ln.touch(drops);
            ln.keys.append(&mut rn.keys);
            ln.vals.append(&mut rn.vals);
            ln.kids.append(&mut rn.kids);
        }
    }
    Ok(r)
}

fn range_rec(io: &mut Io, n: &mut Node, lo: &Key, hi: &Key, cfg: &Cfg, out: &mut Vec<(Key, Vec<u8>)>) -> Result<(), Error> {
    if n.level == 0 {
        let s = match n.keys.binary_search(lo) {
            Ok(i) | Err(i) => i,
        };
        for i in s..n.len() {
            if n.keys[i] >= *hi {
                break;
            }
            out.push((n.keys[i], n.vals[i].clone()));
        }
        return Ok(());
    }
    let first = n.route(lo);
    for i in first..n.len() {
        if n.keys[i] >= *hi && i > first {
            break;
        }
        let c = load(io, &mut n.kids[i], cfg)?;
        range_rec(io, c, lo, hi, cfg, out)?;
    }
    Ok(())
}

fn next_rec(io: &mut Io, n: &mut Node, lo: &Key, cfg: &Cfg) -> Result<Option<Key>, Error> {
    if n.level == 0 {
        let (Ok(i) | Err(i)) = n.keys.binary_search(lo);
        return Ok(n.keys.get(i).copied());
    }
    for i in n.route(lo)..n.len() {
        let c = load(io, &mut n.kids[i], cfg)?;
        if let Some(k) = next_rec(io, c, lo, cfg)? {
            return Ok(Some(k));
        }
    }
    Ok(None)
}

/// I nodi modificati del livello `level`, in ordine di chiave.
fn dirty_at<'a>(n: &'a mut Node, level: u8, out: &mut Vec<&'a mut Node>) {
    if !n.dirty || n.level < level {
        return;
    }
    if n.level == level {
        out.push(n);
        return;
    }
    for k in n.kids.iter_mut() {
        if let Child::Mem(c) = k {
            dirty_at(c, level, out);
        }
    }
}

/// Scrive i nodi modificati di più alberi, un livello per volta dalle foglie: un nodo contiene i puntatori
/// dei figli, ma quelli dello stesso livello non dipendono fra loro. Compressione, cifratura e impronte
/// vanno in parallelo, i posti si assegnano in fila. `spent`: blocchi scritti per ogni albero, anche se
/// ci si ferma a metà.
pub fn commit_all(io: &mut Io, trees: &mut [&mut Tree], spent: &mut [u64], exec: &dyn Executor) -> Result<(), Error> {
    let top = trees.iter().filter_map(|t| if let Child::Mem(n) = &t.root { n.dirty.then_some(n.level) } else { None }).max();
    let Some(top) = top else { return Ok(()) };
    // Ogni nodo pronto tiene la sua copia finché non è scritto.
    let batch = exec.batch(NODE_SIZE).max(1);
    for level in 0..=top {
        let mut todo: Vec<(usize, &mut Node, &Cfg)> = Vec::new();
        for (i, t) in trees.iter_mut().enumerate() {
            let Tree { root, cfg, .. } = &mut **t;
            if let Child::Mem(n) = root {
                let mut v = Vec::new();
                dirty_at(n, level, &mut v);
                todo.extend(v.into_iter().map(|n| (i, n, &*cfg)));
            }
        }
        for part in todo.chunks_mut(batch) {
            let txg = io.txg;
            let mut ready: Vec<Option<Prepared>> = part.iter().map(|_| None).collect();
            let jobs: Vec<Job> = part
                .iter()
                .zip(ready.iter_mut())
                .map(|((_, n, cfg), o)| {
                    let n: &Node = n;
                    Box::new(move || {
                        let (b, clear) = n.encode();
                        *o = Some(crate::io::prepare(txg, b, clear, KIND_NODE, level, cfg.crypt.as_ref(), crate::ptr::COMP_LZ));
                    }) as Job
                })
                .collect();
            exec.run(jobs);
            for ((i, n, cfg), mut pr) in part.iter_mut().zip(ready) {
                let before = io.placed;
                let p = io.place(pr.as_mut().expect("lavoro finito"), cfg.red);
                spent[*i] += io.placed - before;
                n.orig = Some(p?);
                n.dirty = false;
            }
        }
    }
    io.settle()
}

impl Tree {
    pub fn empty(cfg: Cfg) -> Tree {
        Tree { root: Child::Mem(Box::new(Node::leaf())), drops: Vec::new(), cfg, touched: None }
    }
    pub fn open(root: BlockPtr, cfg: Cfg) -> Tree {
        Tree { root: Child::Disk(root), drops: Vec::new(), cfg, touched: Some(BTreeSet::new()) }
    }
    pub fn is_dirty(&self) -> bool {
        matches!(&self.root, Child::Mem(n) if n.dirty)
    }

    pub fn get(&mut self, io: &mut Io, k: &Key) -> Result<Option<Vec<u8>>, Error> {
        let mut n = load(io, &mut self.root, &self.cfg)?;
        loop {
            if n.level == 0 {
                return Ok(n.keys.binary_search(k).ok().map(|i| n.vals[i].clone()));
            }
            let i = n.route(k);
            n = load(io, &mut n.kids[i], &self.cfg)?;
        }
    }

    pub fn insert(&mut self, io: &mut Io, k: Key, v: Vec<u8>) -> Result<Option<Vec<u8>>, Error> {
        if v.len() > MAX_VAL {
            return Err(Error::TooBig);
        }
        self.touch(k);
        let root = load(io, &mut self.root, &self.cfg)?;
        let (old, sp) = insert_rec(io, root, k, v, &self.cfg, &mut self.drops)?;
        if let Some((sk, sn)) = sp {
            let old_root = core::mem::replace(&mut self.root, Child::Disk(BlockPtr::default()));
            let level = sn.level + 1;
            let nr = Node { level, keys: alloc::vec![Key::MIN, sk], vals: Vec::new(), kids: alloc::vec![old_root, Child::Mem(Box::new(sn))], dirty: true, orig: None, used: true };
            self.root = Child::Mem(Box::new(nr));
        }
        Ok(old)
    }

    /// La chiave `k` è cambiata, o sta per cambiare ciò che la aspetta.
    pub fn touch(&mut self, k: Key) {
        if let Some(t) = self.touched.as_mut() {
            t.insert(k);
            if t.len() > TOUCH_MAX {
                self.touched = None;
            }
        }
    }

    /// Mette o toglie una voce com'era quando si è salvata. I dati che lascia non contano: chi l'ha
    /// scritta ne ha già deciso il destino.
    pub fn restore(&mut self, io: &mut Io, k: Key, v: Option<Vec<u8>>) -> Result<(), Error> {
        let n = self.drops.len();
        match v {
            Some(v) => self.insert(io, k, v).map(|_| ())?,
            None => self.remove(io, &k).map(|_| ())?,
        }
        let rest = self.drops.split_off(n);
        self.drops.extend(rest.into_iter().filter(|p| p.kind == KIND_NODE));
        Ok(())
    }

    pub fn remove(&mut self, io: &mut Io, k: &Key) -> Result<Option<Vec<u8>>, Error> {
        let root = load(io, &mut self.root, &self.cfg)?;
        let r = remove_rec(io, root, k, &self.cfg, &mut self.drops)?;
        if r.is_some() {
            self.touch(*k);
        }
        // Radice interna con un solo figlio: l'albero si abbassa.
        loop {
            let Child::Mem(n) = &mut self.root else { break };
            if n.level == 0 || n.kids.len() > 1 {
                break;
            }
            if n.kids.is_empty() {
                self.root = Child::Mem(Box::new(Node::leaf()));
                break;
            }
            let k = n.kids.pop().unwrap();
            self.root = k;
            load(io, &mut self.root, &self.cfg)?;
        }
        Ok(r)
    }

    /// Elementi con lo <= chiave < hi, in ordine.
    pub fn range(&mut self, io: &mut Io, lo: Key, hi: Key) -> Result<Vec<(Key, Vec<u8>)>, Error> {
        let mut out = Vec::new();
        let root = load(io, &mut self.root, &self.cfg)?;
        range_rec(io, root, &lo, &hi, &self.cfg, &mut out)?;
        Ok(out)
    }

    /// Prima chiave da `lo` in poi.
    pub fn next_key(&mut self, io: &mut Io, lo: &Key) -> Result<Option<Key>, Error> {
        let root = load(io, &mut self.root, &self.cfg)?;
        next_rec(io, root, lo, &self.cfg)
    }

    /// Scrive i nodi modificati e ritorna il puntatore alla radice.
    pub fn commit(&mut self, io: &mut Io) -> Result<BlockPtr, Error> {
        commit_all(io, &mut [&mut *self], &mut [0], &Serial)?;
        Ok(self.root_ptr().expect("radice scritta"))
    }

    /// Dov'è la radice; `None` se l'albero ha modifiche da scrivere.
    pub fn root_ptr(&self) -> Option<BlockPtr> {
        match &self.root {
            Child::Disk(p) => Some(*p),
            Child::Mem(n) if n.dirty => None,
            Child::Mem(n) => n.orig,
        }
    }

    /// Segna sporchi tutti i nodi: al prossimo commit l'albero intero viene riscritto in posizioni
    /// nuove (serve per svuotare un disco dei metadati senza tabella di rilocazione).
    pub fn rewrite_all(&mut self, io: &mut Io) -> Result<(), Error> {
        fn rec(io: &mut Io, n: &mut Node, cfg: &Cfg, drops: &mut Vec<BlockPtr>) -> Result<(), Error> {
            n.touch(drops);
            for k in n.kids.iter_mut() {
                let c = load(io, k, cfg)?;
                rec(io, c, cfg, drops)?;
            }
            Ok(())
        }
        let root = load(io, &mut self.root, &self.cfg)?;
        rec(io, root, &self.cfg, &mut self.drops)
    }

    /// Lascia i nodi puliti non usati dall'ultima volta (`all`: tutti quelli puliti). Ritorna quanti ne restano.
    pub fn shrink(&mut self, all: bool) -> usize {
        fn rec(n: &mut Node, all: bool) -> usize {
            let mut left = 1;
            for c in &mut n.kids {
                if let Child::Mem(k) = c {
                    match k.orig {
                        Some(o) if !k.dirty && (all || !k.used) => *c = Child::Disk(o),
                        _ => {
                            k.used = false;
                            left += rec(k, all);
                        }
                    }
                }
            }
            left
        }
        match &mut self.root {
            Child::Mem(n) => rec(n, all),
            Child::Disk(_) => 0,
        }
    }

    /// Libera la cache: tutta la memoria dei nodi puliti torna al disco.
    pub fn evict(&mut self) {
        if let Child::Mem(n) = &self.root {
            if !n.dirty {
                if let Some(o) = n.orig {
                    self.root = Child::Disk(o);
                }
            }
        }
    }
}

/// Un tratto di chiavi: da, fino a (escluso; `None`: in fondo).
pub type Span = (Key, Option<Key>);

/// Toglie i rami che non si leggono e ne segna i tratti in `holes`. Rende (il figlio resta, il figlio è cambiato).
fn prune(io: &mut Io, c: &mut Child, cfg: &Cfg, span: Span, drops: &mut Vec<BlockPtr>, holes: &mut Vec<Span>) -> (bool, bool) {
    let Ok(n) = load(io, c, cfg) else {
        holes.push(span);
        return (false, true);
    };
    let mut changed = false;
    if n.level > 0 {
        let mut i = 0;
        let ends: Vec<Option<Key>> = n.keys.iter().skip(1).map(|k| Some(*k)).chain([span.1]).collect();
        let starts: Vec<Key> = [span.0].into_iter().chain(n.keys.iter().skip(1).copied()).collect();
        for s in starts.into_iter().zip(ends) {
            let (keep, new) = prune(io, &mut n.kids[i], cfg, s, drops, holes);
            changed |= new;
            if keep {
                i += 1;
            } else {
                n.keys.remove(i);
                n.kids.remove(i);
            }
        }
        if changed {
            n.touch(drops);
        }
        if n.kids.is_empty() {
            return (false, true);
        }
    }
    // Un ramo sano torna sul disco: in memoria resta solo ciò che si ricuce.
    if let (false, Some(o)) = (n.dirty, n.orig) {
        *c = Child::Disk(o);
    }
    (true, changed)
}

/// Gli elementi del tratto che si leggono ancora; ciò che non si legge va in `holes`.
pub fn gather(io: &mut Io, p: &BlockPtr, crypt: Option<&Keys>, span: Span, out: &mut Vec<(Key, Vec<u8>)>, holes: &mut Vec<Span>) {
    let node = io.read(p, crypt).and_then(|b| Node::decode(&b, *p));
    let Some(n) = node.ok().filter(|n| n.level == p.level) else {
        holes.push(span);
        return;
    };
    let past = |k: &Key| span.1.is_some_and(|h| *k >= h);
    if n.level == 0 {
        out.extend(n.keys.into_iter().zip(n.vals).filter(|(k, _)| *k >= span.0 && !past(k)));
        return;
    }
    for (i, c) in n.kids.iter().enumerate() {
        let (lo, hi) = (if i == 0 { span.0 } else { n.keys[i] }, n.keys.get(i + 1).copied());
        if past(&lo) || hi.is_some_and(|h| h <= span.0) {
            continue;
        }
        let Child::Disk(c) = c else { continue };
        let hi = if hi.is_some_and(|h| !past(&h)) { hi } else { span.1 };
        gather(io, c, crypt, (lo.max(span.0), hi), out, holes);
    }
}

impl Tree {
    /// Rimette in piedi un albero rovinato, solo in memoria: i rami illeggibili si tolgono e il loro tratto si
    /// riempie dalle altre versioni dello stesso albero (`spare`, dalla migliore). Rende quanti erano i tratti
    /// illeggibili e quelli rimasti vuoti.
    pub fn mend(&mut self, io: &mut Io, spare: &[BlockPtr]) -> Result<(usize, Vec<Span>), Error> {
        let mut holes = Vec::new();
        if !prune(io, &mut self.root, &self.cfg, (Key::MIN, None), &mut self.drops, &mut holes).0 {
            self.root = Child::Mem(Box::new(Node::leaf()));
        }
        let found = holes.len();
        for p in spare {
            for span in core::mem::take(&mut holes) {
                let mut items = Vec::new();
                gather(io, p, self.cfg.crypt.as_ref(), span, &mut items, &mut holes);
                for (k, v) in items {
                    self.insert(io, k, v)?;
                }
            }
        }
        Ok((found, holes))
    }
}

/// Visita l'albero su disco senza chiavi: `f` riceve ogni puntatore (nodi e dati) e decide se
/// scendere (falso = sottoalbero già visto, si salta: i sottoalberi condivisi si visitano una volta).
pub fn walk(io: &mut Io, root: &BlockPtr, f: &mut dyn FnMut(&BlockPtr) -> bool) -> Result<(), Error> {
    if !f(root) {
        return Ok(());
    }
    let b = io.read_clear(root)?;
    let mut r = R::new(&b);
    let level = r.u8()?;
    let n = r.u16()? as usize;
    if level != root.level {
        return Err(Error::Corrupt);
    }
    if level > 0 {
        let mut kids = Vec::with_capacity(n);
        for _ in 0..n {
            Key::dec(&mut r)?;
            kids.push(BlockPtr::decode(&mut r)?);
        }
        for k in &kids {
            walk(io, k, f)?;
        }
    } else {
        let np = r.u16()? as usize;
        for _ in 0..np {
            let p = BlockPtr::decode(&mut r)?;
            if p.kind != KIND_DATA {
                return Err(Error::Corrupt);
            }
            f(&p);
        }
    }
    Ok(())
}

/// Figli diretti di un nodo (internamente: nodi; foglia: blocchi dati). Senza chiavi.
pub fn children(io: &mut Io, p: &BlockPtr) -> Result<Vec<BlockPtr>, Error> {
    let mut v = Vec::new();
    let mut first = true;
    let root = *p;
    let mut f = |q: &BlockPtr| {
        if first {
            first = false;
            return true;
        }
        if *q != root {
            v.push(*q);
        }
        false
    };
    walk(io, p, &mut f)?;
    Ok(v)
}

/// Le foglie che stanno solo in uno dei due alberi: legge solo i nodi diversi, un livello alla volta.
/// `None` se sono più di `max` nodi.
pub fn differ(io: &mut Io, a: &BlockPtr, b: &BlockPtr, max: usize) -> Result<Option<[Vec<BlockPtr>; 2]>, Error> {
    let mut wait = [alloc::vec![*a], alloc::vec![*b]];
    let mut out = [Vec::new(), Vec::new()];
    let mut n = 0;
    while let Some(level) = wait.iter().flatten().map(|p| p.level).max() {
        // Tutti i nodi di questo livello ci sono: quelli in comune si riconoscono adesso.
        let mut now = [BTreeMap::new(), BTreeMap::new()];
        for (w, now) in wait.iter_mut().zip(&mut now) {
            w.retain(|p| p.level != level || now.insert(p.sum, *p).is_some());
        }
        for i in 0..2 {
            for p in now[i].values().filter(|p| !now[1 - i].contains_key(&p.sum)) {
                n += 1;
                if n > max {
                    return Ok(None);
                }
                if level == 0 {
                    out[i].push(*p);
                } else {
                    for k in children(io, p)? {
                        if k.level + 1 != level {
                            return Err(Error::Corrupt);
                        }
                        wait[i].push(k);
                    }
                }
            }
        }
    }
    Ok(Some(out))
}

/// Elementi di una foglia (servono le chiavi se il dataset è cifrato).
pub fn leaf_items(io: &mut Io, p: &BlockPtr, crypt: Option<&Keys>) -> Result<Vec<(Key, Vec<u8>)>, Error> {
    let b = io.read(p, crypt)?;
    let n = Node::decode(&b, *p)?;
    if n.level != 0 {
        return Err(Error::Corrupt);
    }
    Ok(n.keys.into_iter().zip(n.vals).collect())
}
