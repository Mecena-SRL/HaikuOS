//! Uno `Store` in memoria: il disco delle prove, anche della scrivania.
use crate::files::{Item, Stat, Store, What};
use alloc::{collections::BTreeMap, string::String, vec::Vec};
use core::cell::RefCell;

#[derive(Default)]
pub struct Finto {
    voci: RefCell<BTreeMap<String, (What, u64, bool, String)>>,
    dati: RefCell<Vec<Vec<u8>>>,
    /// Byte liberi, per file.
    max: usize,
}
impl Finto {
    pub fn new(max: usize) -> Finto {
        Finto { max, ..Finto::default() }
    }
    fn su(&self, p: &str) {
        for (i, _) in p.match_indices('/') {
            self.voci.borrow_mut().entry(p[..i].into()).or_insert((What::Dir, 0, true, String::new()));
        }
    }
}
impl Store for Finto {
    fn all(&self) -> Vec<Item> {
        self.voci.borrow().iter().map(|(p, v)| Item { path: p.clone(), n: v.1, stat: Stat { what: v.0, size: self.dati.borrow().get(v.1 as usize).map_or(0, |d| d.len() as u64), mtime: 7, exec: v.2 }, to: v.3.clone() }).collect()
    }
    fn read(&self, n: u64, off: u64, len: usize) -> Vec<u8> {
        self.dati.borrow()[n as usize].iter().skip(off as usize).take(len).copied().collect()
    }
    fn write(&self, n: u64, off: u64, b: &[u8]) -> bool {
        let e = off as usize + b.len();
        if e > self.max {
            return false;
        }
        let v = &mut self.dati.borrow_mut()[n as usize];
        v.resize(v.len().max(e), 0);
        v[off as usize..e].copy_from_slice(b);
        true
    }
    fn resize(&self, n: u64, len: u64) -> bool {
        self.dati.borrow_mut()[n as usize].resize(len as usize, 0);
        true
    }
    fn make(&self, path: &str, what: What, to: &str) -> Option<u64> {
        self.su(path);
        let n = self.dati.borrow().len() as u64;
        if self.voci.borrow().contains_key(path) {
            return None;
        }
        self.dati.borrow_mut().push(Vec::new());
        self.voci.borrow_mut().insert(path.into(), (what, n, false, to.into()));
        Some(n)
    }
    fn rename(&self, from: &str, to: &str) -> bool {
        self.su(to);
        let mut v = self.voci.borrow_mut();
        let giu: Vec<String> = v.keys().filter(|k| k.strip_prefix(from).is_some_and(|r| r.is_empty() || r.starts_with('/'))).cloned().collect();
        for k in &giu {
            let x = v.remove(k).unwrap();
            v.insert(alloc::format!("{to}{}", &k[from.len()..]), x);
        }
        !giu.is_empty()
    }
    fn remove(&self, path: &str) -> bool {
        let mut v = self.voci.borrow_mut();
        assert!(!v.keys().any(|k| k.starts_with(&alloc::format!("{path}/"))), "{path} non è vuota");
        v.remove(path).is_some()
    }
    fn set_exec(&self, path: &str, on: bool) {
        self.voci.borrow_mut().get_mut(path).unwrap().2 = on;
    }
    fn room(&self) -> (u64, u64) {
        (self.max as u64, 2 * self.max as u64)
    }
    fn sync(&self) {}
}
