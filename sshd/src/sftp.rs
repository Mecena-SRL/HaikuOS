//! SFTP versione 3 (draft-ietf-secsh-filexfer-02), quella che parlano tutti i client.
//! Un file aperto in lettura si legge intero all'apertura; in scrittura si accumula e si
//! salva alla chiusura (il kernel tiene i file in memoria durante lo scambio).
use crate::backend::Backend;
use crate::wire::{R, W};
use alloc::string::String;
use alloc::vec::Vec;
use haiku_server::vfs::{Entry, FsError};

const OK: u32 = 0;
const EOF: u32 = 1;
const NO_SUCH_FILE: u32 = 2;
const DENIED: u32 = 3;
const FAILURE: u32 = 4;
const BAD_MESSAGE: u32 = 5;
const UNSUPPORTED: u32 = 8;

const P_WRITE: u32 = 2;
const P_APPEND: u32 = 4;
const P_CREAT: u32 = 8;
const P_TRUNC: u32 = 0x10;
const P_EXCL: u32 = 0x20;

/// Pacchetto SFTP più grande che accettiamo.
const MAX_PACKET: usize = 4 * 1024 * 1024;
/// Voci per risposta a READDIR.
const PER_READDIR: usize = 64;

enum Handle {
    File { path: String, data: Vec<u8>, write: bool, append: bool, dirty: bool },
    Dir { entries: Vec<Entry>, pos: usize },
}

#[derive(Default)]
pub struct Sftp {
    inbuf: Vec<u8>,
    handles: Vec<Option<Handle>>,
    started: bool,
}

fn code(e: FsError) -> u32 {
    match e {
        FsError::NotFound => NO_SUCH_FILE,
        FsError::Forbidden => DENIED,
        FsError::BadPath | FsError::Exists | FsError::Full | FsError::Failed => FAILURE,
    }
}

fn status(id: u32, c: u32, msg: &str) -> Vec<u8> {
    let mut w = W::default();
    w.u8(101).u32(id).u32(c).str(msg).str("");
    w.0
}

fn attrs(w: &mut W, e: &Entry) {
    // Dimensione e permessi: il resto (utente, date) non si dice.
    w.u32(0x1 | 0x4).u64(e.size).u32(if e.dir { 0o040755 } else { 0o100644 });
}

fn long_name(e: &Entry) -> String {
    let t = if e.dir { 'd' } else { '-' };
    alloc::format!("{t}rwxr-xr-x 1 haiku haiku {:>12} Jan  1 00:00 {}", e.size, e.name)
}

/// Percorso pulito: sempre assoluto, senza `.` né `..` risolti oltre la radice.
fn normalize(p: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for c in p.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            c => parts.push(c),
        }
    }
    let mut s = String::from("/");
    s.push_str(&parts.join("/"));
    s
}

impl Sftp {
    /// Byte del canale in ingresso → byte da rimandare sul canale.
    pub fn feed(&mut self, data: &[u8], be: &mut dyn Backend) -> Vec<u8> {
        self.inbuf.extend_from_slice(data);
        let mut out = Vec::new();
        loop {
            if self.inbuf.len() < 4 {
                break;
            }
            let len = u32::from_be_bytes(self.inbuf[..4].try_into().unwrap()) as usize;
            if len > MAX_PACKET || len == 0 {
                // Pacchetto impossibile: non si può più restare in sincronia.
                self.inbuf.clear();
                out.extend(frame(&status(0, BAD_MESSAGE, "pacchetto non valido")));
                break;
            }
            if self.inbuf.len() < 4 + len {
                break;
            }
            let pkt: Vec<u8> = self.inbuf[4..4 + len].to_vec();
            self.inbuf.drain(..4 + len);
            let resp = self.packet(&pkt, be);
            out.extend(frame(&resp));
        }
        out
    }

    fn packet(&mut self, pkt: &[u8], be: &mut dyn Backend) -> Vec<u8> {
        let mut r = R::new(pkt);
        let Some(ty) = r.u8() else { return status(0, BAD_MESSAGE, "") };
        if ty == 1 {
            self.started = true;
            let mut w = W::default();
            w.u8(2).u32(3);
            return w.0;
        }
        let Some(id) = r.u32() else { return status(0, BAD_MESSAGE, "") };
        if !self.started {
            return status(id, FAILURE, "manca INIT");
        }
        self.request(ty, id, r, be).unwrap_or_else(|| status(id, BAD_MESSAGE, "richiesta malformata"))
    }

    fn put(&mut self, h: Handle) -> Option<u32> {
        if let Some(i) = self.handles.iter().position(|x| x.is_none()) {
            self.handles[i] = Some(h);
            return Some(i as u32);
        }
        if self.handles.len() >= 64 {
            return None;
        }
        self.handles.push(Some(h));
        Some(self.handles.len() as u32 - 1)
    }

    fn handle_of(r: &mut R) -> Option<usize> {
        let b = r.bytes()?;
        Some(u32::from_be_bytes(b.try_into().ok()?) as usize)
    }

    fn request(&mut self, ty: u8, id: u32, mut r: R, be: &mut dyn Backend) -> Option<Vec<u8>> {
        let ok = |id| status(id, OK, "");
        Some(match ty {
            // OPEN
            3 => {
                let path = normalize(r.str()?);
                let fl = r.u32()?;
                let write = fl & (P_WRITE | P_APPEND) != 0;
                let existing = be.read(&path);
                if let Err(FsError::Forbidden) = existing {
                    return Some(status(id, DENIED, "permesso negato"));
                }
                let mut data = Vec::new();
                match (&existing, fl & P_CREAT != 0, fl & P_EXCL != 0) {
                    (Ok(_), true, true) => return Some(status(id, FAILURE, "esiste già")),
                    (Err(e), false, _) => return Some(status(id, code(*e), "")),
                    _ => {}
                }
                if let Ok(d) = existing {
                    if fl & P_TRUNC == 0 {
                        data = d;
                    }
                }
                if write {
                    // Crea o svuota subito: così un permesso negato si vede all'apertura.
                    if let Err(e) = be.write(&path, &data) {
                        return Some(status(id, code(e), ""));
                    }
                }
                let h = Handle::File { path, data, write, append: fl & P_APPEND != 0, dirty: false };
                match self.put(h) {
                    Some(n) => handle_reply(id, n),
                    None => status(id, FAILURE, "troppi file aperti"),
                }
            }
            // CLOSE
            4 => {
                let n = Self::handle_of(&mut r)?;
                match self.handles.get_mut(n).and_then(|h| h.take()) {
                    Some(Handle::File { path, data, dirty: true, .. }) => match be.write(&path, &data) {
                        Ok(()) => ok(id),
                        Err(e) => status(id, code(e), ""),
                    },
                    Some(_) => ok(id),
                    None => status(id, FAILURE, "handle non valido"),
                }
            }
            // READ
            5 => {
                let n = Self::handle_of(&mut r)?;
                let off = r.u64()? as usize;
                let len = (r.u32()? as usize).min(256 * 1024);
                match self.handles.get(n) {
                    Some(Some(Handle::File { data, .. })) => {
                        if off >= data.len() {
                            status(id, EOF, "")
                        } else {
                            let end = (off + len).min(data.len());
                            let mut w = W::default();
                            w.u8(103).u32(id).bytes(&data[off..end]);
                            w.0
                        }
                    }
                    _ => status(id, FAILURE, "handle non valido"),
                }
            }
            // WRITE
            6 => {
                let n = Self::handle_of(&mut r)?;
                let off = r.u64()? as usize;
                let bytes = r.bytes()?;
                match self.handles.get_mut(n) {
                    Some(Some(Handle::File { data, write: true, append, dirty, .. })) => {
                        let off = if *append { data.len() } else { off };
                        if off.checked_add(bytes.len()).is_none_or(|e| e > haiku_server::http::MAX_BODY * 4) {
                            return Some(status(id, FAILURE, "file troppo grande"));
                        }
                        if data.len() < off + bytes.len() {
                            data.resize(off + bytes.len(), 0);
                        }
                        data[off..off + bytes.len()].copy_from_slice(bytes);
                        *dirty = true;
                        ok(id)
                    }
                    Some(Some(Handle::File { .. })) => status(id, DENIED, "aperto in sola lettura"),
                    _ => status(id, FAILURE, "handle non valido"),
                }
            }
            // LSTAT, STAT
            7 | 17 => {
                let path = normalize(r.str()?);
                match be.stat(&path) {
                    Ok(e) => attrs_reply(id, &e),
                    Err(e) => status(id, code(e), ""),
                }
            }
            // FSTAT
            8 => {
                let n = Self::handle_of(&mut r)?;
                match self.handles.get(n) {
                    Some(Some(Handle::File { data, .. })) => attrs_reply(id, &Entry { name: String::new(), dir: false, size: data.len() as u64 }),
                    Some(Some(Handle::Dir { .. })) => attrs_reply(id, &Entry { name: String::new(), dir: true, size: 0 }),
                    _ => status(id, FAILURE, "handle non valido"),
                }
            }
            // SETSTAT, FSETSTAT: permessi e date non si cambiano, ma i client le mandano sempre.
            9 | 10 => ok(id),
            // OPENDIR
            11 => {
                let path = normalize(r.str()?);
                match be.list(&path) {
                    Ok(entries) => match self.put(Handle::Dir { entries, pos: 0 }) {
                        Some(n) => handle_reply(id, n),
                        None => status(id, FAILURE, "troppi file aperti"),
                    },
                    Err(e) => status(id, code(e), ""),
                }
            }
            // READDIR
            12 => {
                let n = Self::handle_of(&mut r)?;
                match self.handles.get_mut(n) {
                    Some(Some(Handle::Dir { entries, pos })) => {
                        if *pos >= entries.len() {
                            status(id, EOF, "")
                        } else {
                            let end = (*pos + PER_READDIR).min(entries.len());
                            let mut w = W::default();
                            w.u8(104).u32(id).u32((end - *pos) as u32);
                            for e in &entries[*pos..end] {
                                w.str(&e.name).str(&long_name(e));
                                attrs(&mut w, e);
                            }
                            *pos = end;
                            w.0
                        }
                    }
                    _ => status(id, FAILURE, "handle non valido"),
                }
            }
            // REMOVE, RMDIR
            13 | 15 => {
                let path = normalize(r.str()?);
                match be.remove(&path) {
                    Ok(()) => ok(id),
                    Err(e) => status(id, code(e), ""),
                }
            }
            // MKDIR
            14 => {
                let path = normalize(r.str()?);
                match be.mkdir(&path) {
                    Ok(()) => ok(id),
                    Err(e) => status(id, code(e), ""),
                }
            }
            // REALPATH
            16 => {
                let p = normalize(r.str()?);
                let mut w = W::default();
                w.u8(104).u32(id).u32(1).str(&p).str(&p);
                w.u32(0);
                w.0
            }
            // RENAME
            18 => {
                let (a, b) = (normalize(r.str()?), normalize(r.str()?));
                match be.rename(&a, &b) {
                    Ok(()) => ok(id),
                    Err(e) => status(id, code(e), ""),
                }
            }
            _ => status(id, UNSUPPORTED, "operazione non supportata"),
        })
    }
}

fn handle_reply(id: u32, n: u32) -> Vec<u8> {
    let mut w = W::default();
    w.u8(102).u32(id).bytes(&n.to_be_bytes());
    w.0
}

fn attrs_reply(id: u32, e: &Entry) -> Vec<u8> {
    let mut w = W::default();
    w.u8(105).u32(id);
    attrs(&mut w, e);
    w.0
}

fn frame(p: &[u8]) -> Vec<u8> {
    let mut o = Vec::with_capacity(p.len() + 4);
    o.extend_from_slice(&(p.len() as u32).to_be_bytes());
    o.extend_from_slice(p);
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::AuthErr;
    use alloc::collections::BTreeMap;

    #[derive(Default)]
    struct Mem(BTreeMap<String, Vec<u8>>);

    impl Backend for Mem {
        fn login(&mut self, _: &str, _: &str) -> Result<(), AuthErr> {
            Ok(())
        }
        fn stat(&mut self, p: &str) -> Result<Entry, FsError> {
            self.0.get(p).map(|d| Entry { name: p.into(), dir: false, size: d.len() as u64 }).ok_or(FsError::NotFound)
        }
        fn list(&mut self, _: &str) -> Result<Vec<Entry>, FsError> {
            Ok(self.0.iter().map(|(k, d)| Entry { name: k.trim_start_matches('/').into(), dir: false, size: d.len() as u64 }).collect())
        }
        fn read(&mut self, p: &str) -> Result<Vec<u8>, FsError> {
            self.0.get(p).cloned().ok_or(FsError::NotFound)
        }
        fn write(&mut self, p: &str, d: &[u8]) -> Result<(), FsError> {
            self.0.insert(p.into(), d.to_vec());
            Ok(())
        }
        fn mkdir(&mut self, _: &str) -> Result<(), FsError> {
            Ok(())
        }
        fn remove(&mut self, p: &str) -> Result<(), FsError> {
            self.0.remove(p).map(|_| ()).ok_or(FsError::NotFound)
        }
        fn rename(&mut self, a: &str, b: &str) -> Result<(), FsError> {
            let d = self.0.remove(a).ok_or(FsError::NotFound)?;
            self.0.insert(b.into(), d);
            Ok(())
        }
    }

    fn req(ty: u8, id: u32, f: impl FnOnce(&mut W)) -> Vec<u8> {
        let mut w = W::default();
        w.u8(ty).u32(id);
        f(&mut w);
        frame(&w.0)
    }

    fn reply(out: &[u8]) -> (u8, Vec<u8>) {
        let len = u32::from_be_bytes(out[..4].try_into().unwrap()) as usize;
        assert_eq!(out.len(), 4 + len, "una sola risposta");
        (out[4], out[5..].to_vec())
    }

    #[test]
    fn write_then_read_a_file() {
        let (mut s, mut be) = (Sftp::default(), Mem::default());
        let mut init = W::default();
        init.u8(1).u32(3);
        assert_eq!(reply(&s.feed(&frame(&init.0), &mut be)).0, 2);
        // OPEN in scrittura (CREAT|TRUNC|WRITE) di /a.txt
        let o = s.feed(&req(3, 1, |w| {
            w.str("/a.txt").u32(P_WRITE | P_CREAT | P_TRUNC).u32(0);
        }), &mut be);
        let (ty, body) = reply(&o);
        assert_eq!(ty, 102);
        let handle = body[8..].to_vec();
        let w = s.feed(&req(6, 2, |w| {
            w.bytes(&handle).u64(0).bytes(b"ciao");
        }), &mut be);
        assert_eq!(reply(&w).0, 101);
        // Prima della chiusura il file non è ancora salvato con il contenuto.
        assert_eq!(be.0["/a.txt"], b"");
        s.feed(&req(4, 3, |w| {
            w.bytes(&handle);
        }), &mut be);
        assert_eq!(be.0["/a.txt"], b"ciao");
        // Lettura: apre, legge, poi EOF.
        let (_, body) = reply(&s.feed(&req(3, 4, |w| {
            w.str("/a.txt").u32(1).u32(0);
        }), &mut be));
        let h = body[8..].to_vec();
        let (ty, body) = reply(&s.feed(&req(5, 5, |w| {
            w.bytes(&h).u64(0).u32(100);
        }), &mut be));
        assert_eq!((ty, &body[8..]), (103, &b"ciao"[..]));
        let (ty, _) = reply(&s.feed(&req(5, 6, |w| {
            w.bytes(&h).u64(4).u32(100);
        }), &mut be));
        assert_eq!(ty, 101, "EOF è uno stato");
    }

    #[test]
    fn rejects_garbage_and_normalizes_paths() {
        let (mut s, mut be) = (Sftp::default(), Mem::default());
        let out = s.feed(&[0, 0, 0, 0], &mut be);
        assert_eq!(reply(&out).0, 101);
        assert_eq!(normalize("/a/../../b/./c//d"), "/b/c/d");
        assert_eq!(normalize("."), "/");
        let mut s = Sftp::default();
        let mut init = W::default();
        init.u8(1).u32(3);
        s.feed(&frame(&init.0), &mut be);
        let (ty, _) = reply(&s.feed(&req(99, 1, |_| {}), &mut be));
        assert_eq!(ty, 101);
    }
}
