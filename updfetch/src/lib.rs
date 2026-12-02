//! Scarica una build di aggiornamento e ne verifica il digest prima di darla allo slot.
//! Passi: GET del manifest (`build = N`, `sha256 = hex`), GET dell'immagine, SHA-256 uguale.
//! Il trasporto (TCP + TLS) arriva dal `Connector` del chiamante: qui niente I/O diretto.
#![no_std]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use sha2::{Digest, Sha256};
use web::http::{Client, Connector, HttpError};
use web::url::Url;

/// Dimensione massima accettata per l'immagine (limite del buffer di staging).
pub const IMAGE_MAX: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub build: u32,
    pub sha256: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum FetchError {
    Url,
    Http(HttpError),
    Status(u16),
    Manifest,
    TooLarge,
    Digest,
}

/// Manifest: righe `chiave = valore`; `#` commenta. Serve `build` e `sha256`.
pub fn parse_manifest(text: &str) -> Option<Manifest> {
    let (mut build, mut sha256) = (None, None);
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (k, v) = line.split_once('=')?;
        match k.trim() {
            "build" => build = v.trim().parse().ok(),
            "sha256" => sha256 = Some(v.trim().to_ascii_lowercase()),
            _ => {}
        }
    }
    Some(Manifest { build: build?, sha256: sha256? })
}

/// SHA-256 in esadecimale minuscolo.
pub fn sha256_hex(data: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let d = Sha256::digest(data);
    let mut s = String::with_capacity(64);
    for b in d.iter() {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 15) as usize] as char);
    }
    s
}

/// Scarica manifest e immagine da due URL https e verifica il digest.
/// Restituisce il manifest e l'immagine solo se il SHA-256 coincide.
pub fn fetch<C: Connector>(
    client: &mut Client<C>,
    manifest_url: &str,
    image_url: &str,
) -> Result<(Manifest, Vec<u8>), FetchError> {
    let m = get(client, manifest_url)?;
    let text = core::str::from_utf8(&m).map_err(|_| FetchError::Manifest)?;
    let man = parse_manifest(text).ok_or(FetchError::Manifest)?;
    let img = get(client, image_url)?;
    if img.len() > IMAGE_MAX {
        return Err(FetchError::TooLarge);
    }
    if sha256_hex(&img) != man.sha256 {
        return Err(FetchError::Digest);
    }
    Ok((man, img))
}

fn get<C: Connector>(client: &mut Client<C>, url: &str) -> Result<Vec<u8>, FetchError> {
    let u = Url::parse(url).map_err(|_| FetchError::Url)?;
    let r = client.get(&u).map_err(FetchError::Http)?;
    if r.status != 200 {
        return Err(FetchError::Status(r.status));
    }
    Ok(r.body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::boxed::Box;
    use alloc::string::ToString;
    use alloc::vec;
    use web::http::Stream;

    /// Connettore finto: risponde a ogni GET con il file del percorso richiesto.
    struct Files(Vec<(&'static str, u16, Vec<u8>)>);

    struct Pipe {
        files: Vec<(&'static str, u16, Vec<u8>)>,
        req: Vec<u8>,
        out: Vec<u8>,
        pos: usize,
    }

    impl Stream for Pipe {
        fn write_all(&mut self, data: &[u8]) -> Result<(), HttpError> {
            self.req.extend_from_slice(data);
            if self.req.ends_with(b"\r\n\r\n") {
                let line_end = self.req.iter().position(|&b| b == b'\r').unwrap();
                let line = core::str::from_utf8(&self.req[..line_end]).unwrap();
                let path = line.split(' ').nth(1).unwrap();
                let (st, body) = self
                    .files
                    .iter()
                    .find(|(p, _, _)| *p == path)
                    .map(|(_, s, b)| (*s, b.clone()))
                    .unwrap_or((404, Vec::new()));
                let mut h = alloc::format!("HTTP/1.1 {st} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len())
                    .into_bytes();
                h.extend_from_slice(&body);
                self.out = h;
            }
            Ok(())
        }
        fn read(&mut self, buf: &mut [u8]) -> Result<usize, HttpError> {
            let n = buf.len().min(self.out.len() - self.pos);
            buf[..n].copy_from_slice(&self.out[self.pos..self.pos + n]);
            self.pos += n;
            Ok(n)
        }
    }

    impl Connector for Files {
        fn connect(&mut self, _h: &str, _p: u16, _tls: bool) -> Result<Box<dyn Stream>, HttpError> {
            Ok(Box::new(Pipe { files: self.0.clone(), req: Vec::new(), out: Vec::new(), pos: 0 }))
        }
    }

    const URL_M: &str = "https://example.org/manifest.txt";
    const URL_I: &str = "https://example.org/haiku.img";

    fn manifest_for(img: &[u8]) -> Vec<u8> {
        alloc::format!("# release\nbuild = 7\nsha256 = {}\n", sha256_hex(img)).into_bytes()
    }

    #[test]
    fn sha256_abc() {
        // Vettore noto: SHA-256("abc").
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn manifest_valido_e_difettoso() {
        assert_eq!(parse_manifest("build = 7\nsha256 = AB\n"), Some(Manifest { build: 7, sha256: "ab".to_string() }));
        assert!(parse_manifest("build = 7\n").is_none());
        assert!(parse_manifest("build = x\nsha256 = ab\n").is_none());
    }

    #[test]
    fn scarica_e_verifica() {
        let img = vec![9u8; 5000];
        let files = Files(vec![
            ("/manifest.txt", 200, manifest_for(&img)),
            ("/haiku.img", 200, img.clone()),
        ]);
        let mut c = Client::new(files);
        let (m, got) = fetch(&mut c, URL_M, URL_I).unwrap();
        assert_eq!(m.build, 7);
        assert_eq!(got, img);
    }

    #[test]
    fn digest_sbagliato_rifiutato() {
        let img = vec![9u8; 100];
        let files = Files(vec![
            ("/manifest.txt", 200, manifest_for(&[1u8; 100])),
            ("/haiku.img", 200, img),
        ]);
        let mut c = Client::new(files);
        assert_eq!(fetch(&mut c, URL_M, URL_I), Err(FetchError::Digest));
    }

    #[test]
    fn stato_non_200_e_manifest_rotto() {
        let mut c = Client::new(Files(vec![("/manifest.txt", 404, Vec::new())]));
        assert_eq!(fetch(&mut c, URL_M, URL_I), Err(FetchError::Status(404)));
        let mut c = Client::new(Files(vec![("/manifest.txt", 200, b"build = 7\n".to_vec())]));
        assert_eq!(fetch(&mut c, URL_M, URL_I), Err(FetchError::Manifest));
    }
}
