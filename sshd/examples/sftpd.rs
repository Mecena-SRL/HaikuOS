//! Prova sull'host: SSH/SFTP su un socket vero, per provarlo con un client:
//!   cargo run --example sftpd -- 2222      (utente anna, password uno; cartella /Foto)
use haiku_server::vfs::{Entry, FsError, Op, Store};
use haiku_server::{Accounts, Shares};
use haiku_sshd::backend::GateBackend;
use haiku_sshd::Session;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;

#[derive(Default)]
struct Mem(BTreeMap<String, Option<Vec<u8>>>);

impl Store for Mem {
    fn stat(&mut self, p: &str) -> Option<Entry> {
        let p = p.trim_end_matches('/');
        let name = p.rsplit('/').next().unwrap_or("").to_string();
        if p.is_empty() {
            return Some(Entry { name, dir: true, size: 0 });
        }
        self.0.get(p).map(|v| Entry { name, dir: v.is_none(), size: v.as_ref().map_or(0, |d| d.len() as u64) })
    }
    fn list(&mut self, p: &str) -> Option<Vec<Entry>> {
        let p = p.trim_end_matches('/');
        let pre = format!("{p}/");
        Some(self.0.iter().filter(|(k, _)| k.starts_with(&pre) && !k[pre.len()..].contains('/')).map(|(k, v)| Entry { name: k[pre.len()..].into(), dir: v.is_none(), size: v.as_ref().map_or(0, |d| d.len() as u64) }).collect())
    }
    fn read(&mut self, p: &str) -> Option<Vec<u8>> {
        self.0.get(p).cloned().flatten()
    }
    fn write(&mut self, p: &str, d: &[u8], _: Option<u32>) -> Result<(), FsError> {
        self.0.insert(p.into(), Some(d.to_vec()));
        Ok(())
    }
    fn mkdir(&mut self, p: &str, _: Option<u32>) -> Result<(), FsError> {
        self.0.insert(p.trim_end_matches('/').into(), None);
        Ok(())
    }
    fn remove(&mut self, p: &str) -> bool {
        self.0.remove(p.trim_end_matches('/')).is_some()
    }
    fn rename(&mut self, a: &str, b: &str) -> Result<(), FsError> {
        let v = self.0.remove(a).ok_or(FsError::Failed)?;
        self.0.insert(b.into(), v);
        Ok(())
    }
    fn may(&mut self, _: &str, _: &Accounts, _: Option<u32>, _: Op) -> bool {
        true
    }
}

fn main() {
    let port = std::env::args().nth(1).unwrap_or("2222".into());
    let mut acc = Accounts::new();
    let anna = acc.add_user("anna", "uno", &[1; 16], true).unwrap();
    let mut shares = Shares::default();
    shares.add(&acc, anna, "Foto", "/Foto", false).unwrap();
    let mut store = Mem::default();
    store.mkdir("/Foto", None).unwrap();
    let l = TcpListener::bind(format!("127.0.0.1:{port}")).unwrap();
    eprintln!("in ascolto su {port}");
    let mut n = 0u8;
    for sock in l.incoming() {
        let mut sock = sock.unwrap();
        n = n.wrapping_add(1);
        let mut s = Session::new([9u8; 32], [n; 32]);
        let mut be = GateBackend { acc: &mut acc, shares: &shares, store: &mut store, now: 1_000_000, who: None, reg: None };
        let mut buf = [0u8; 900];
        let _ = sock.write_all(&s.take_out());
        while !s.done() {
            let k = match sock.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(k) => k,
            };
            s.feed(&buf[..k], &mut be);
            if sock.write_all(&s.take_out()).is_err() {
                break;
            }
        }
        let _ = sock.write_all(&s.take_out());
    }
}
