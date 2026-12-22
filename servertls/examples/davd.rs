//! Prova sull'host: lo stesso percorso del kernel (TLS `Session` → `http::Parser` → `webdav::handle`)
//! su un socket vero, per provarlo con curl:  cargo run --example davd -- 8443
//! Stampa il certificato in /tmp/nas-cert.pem. Utente "anna", password "uno"; cartella /Foto.
use haiku_server::http::{self, Parser};
use haiku_server::vfs::{Entry, Op, Store};
use haiku_server::{webdav, Accounts, Shares};
use haiku_servertls::{Identity, Session};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;

#[derive(Debug)]
struct Now;
impl rustls::time_provider::TimeProvider for Now {
    fn current_time(&self) -> Option<rustls::pki_types::UnixTime> {
        Some(rustls::pki_types::UnixTime::now())
    }
}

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
    fn write(&mut self, p: &str, d: &[u8]) -> bool {
        self.0.insert(p.into(), Some(d.to_vec()));
        true
    }
    fn mkdir(&mut self, p: &str) -> bool {
        self.0.insert(p.trim_end_matches('/').into(), None);
        true
    }
    fn remove(&mut self, p: &str) -> bool {
        self.0.remove(p.trim_end_matches('/')).is_some()
    }
    fn rename(&mut self, a: &str, b: &str) -> bool {
        match self.0.remove(a) {
            Some(v) => {
                self.0.insert(b.into(), v);
                true
            }
            None => false,
        }
    }
    fn may(&mut self, _: &str, _: &Accounts, _: Option<u32>, _: Op) -> bool {
        true
    }
}

fn main() {
    let port = std::env::args().nth(1).unwrap_or("8443".into());
    let id = Identity::new([3u8; 32], "localhost", 1, "261201000000Z", "491201000000Z");
    let b64 = {
        const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut o = String::new();
        for c in id.cert().chunks(3) {
            let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
            for i in 0..4 {
                if i <= c.len() { o.push(T[(n >> (18 - 6 * i) & 63) as usize] as char) } else { o.push('=') }
            }
        }
        o
    };
    let mut pem = String::from("-----BEGIN CERTIFICATE-----\n");
    for l in b64.as_bytes().chunks(64) {
        pem.push_str(std::str::from_utf8(l).unwrap());
        pem.push('\n');
    }
    pem.push_str("-----END CERTIFICATE-----\n");
    std::fs::write("/tmp/nas-cert.pem", pem).unwrap();
    let cfg = id.config(Arc::new(Now)).unwrap();
    let mut acc = Accounts::new();
    let anna = acc.add_user("anna", "uno", &[1; 16], true).unwrap();
    let mut shares = Shares::default();
    shares.add(&acc, anna, "Foto", "/Foto", false).unwrap();
    let mut store = Mem::default();
    store.mkdir("/Foto");
    let l = TcpListener::bind(format!("127.0.0.1:{port}")).unwrap();
    eprintln!("in ascolto su {port}");
    for sock in l.incoming() {
        let mut sock = sock.unwrap();
        let mut s = Session::new(cfg.clone()).unwrap();
        let mut parser = Parser::new();
        let mut answered = false;
        let mut buf = [0u8; 700];
        while !s.done() {
            let n = match sock.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            s.feed(&buf[..n]);
            if !answered {
                parser.push(&s.take_plain());
                match parser.next() {
                    Ok(Some(req)) => {
                        let res = webdav::handle(&mut acc, &shares, &mut store, &req.request(), 1_000_000, true, None);
                        s.send(&http::serialize(&res, req.method == "HEAD"));
                        s.close();
                        answered = true;
                    }
                    Ok(None) => {}
                    Err(b) => {
                        s.send(&http::bad_response(&b));
                        s.close();
                        answered = true;
                    }
                }
            }
            let out = s.take_cipher();
            if !out.is_empty() && sock.write_all(&out).is_err() {
                break;
            }
        }
        let out = s.take_cipher();
        let _ = sock.write_all(&out);
    }
}
