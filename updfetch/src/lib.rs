//! Scarica una build di aggiornamento e ne verifica firma e digest prima di darla allo slot.
//! Passi: GET del manifest (`build`, `sha256`, `sig`), firma Ed25519 con la chiave fissata,
//! build più nuova di quella in uso, GET dell'immagine, SHA-256 uguale.
//! Il trasporto (TCP + TLS) arriva dal `Connector` del chiamante: qui niente I/O diretto.
#![no_std]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use ed25519_compact::{PublicKey, Signature};
use sha2::{Digest, Sha256};
use web::http::{Client, Connector, HttpError};
use web::url::Url;

/// Dimensione massima accettata per l'immagine, che sta tutta in memoria (l'heap del kernel è di 160 MB). Chi pubblica si
/// regola su quello che accettano i sistemi già installati, che può essere meno (`mkrelease.sh`).
pub const IMAGE_MAX: usize = 96 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub build: u32,
    pub sha256: String,
    /// Firma Ed25519 di `signed_message(build, sha256)`, 64 byte.
    pub sig: [u8; 64],
}

/// Chiave pubblica di PROVA: il seme `[7; 32]` è pubblico. Solo per i test e la feature
/// `net-test` del kernel, mai per una build di rilascio.
pub const TEST_SEED: [u8; 32] = [7; 32];

/// Chiave pubblica di prova, derivata da `TEST_SEED`.
pub fn test_key() -> [u8; 32] {
    *ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new(TEST_SEED)).pk
}

/// Chiave di rilascio fissata a compilazione (`HAIKU_RELEASE_PUBKEY`, 64 cifre esadecimali).
/// Senza variabile: `None`, e il sistema non accetta nessun aggiornamento.
pub fn release_key() -> Option<[u8; 32]> {
    let mut k = [0u8; 32];
    // La chiave di prova non vale mai come chiave di rilascio.
    unhex(option_env!("HAIKU_RELEASE_PUBKEY")?, &mut k).then_some(k).filter(|k| *k != test_key())
}

/// Messaggio firmato: lega numero di build e digest (niente scambi né build vecchie riusate).
pub fn signed_message(build: u32, sha256: &str) -> String {
    alloc::format!("haiku-update v1\nbuild = {build}\nsha256 = {sha256}\n")
}

/// Messaggio firmato per il volume sigillato del sistema (`haiku_disks::system`): build e impronta BLAKE3.
pub fn system_message(build: u32, digest: &[u8; 32]) -> String {
    let mut s = alloc::format!("haiku-system v1\nbuild = {build}\nblake3 = ");
    digest.iter().for_each(|b| s.push_str(&alloc::format!("{b:02x}")));
    s.push('\n');
    s
}

/// Build del volume sigillato, se la firma `sig` (build in 4 byte, poi Ed25519) vale per `key`.
pub fn verify_system(digest: &[u8; 32], sig: &[u8], key: &[u8; 32]) -> Option<u32> {
    let (b, s) = sig.split_first_chunk::<4>()?;
    let build = u32::from_le_bytes(*b);
    let s = Signature::new(s.try_into().ok()?);
    PublicKey::new(*key).verify(system_message(build, digest).as_bytes(), &s).is_ok().then_some(build)
}

fn unhex(s: &str, out: &mut [u8]) -> bool {
    let b = s.trim().as_bytes();
    if b.len() != out.len() * 2 {
        return false;
    }
    let nib = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    for (i, o) in out.iter_mut().enumerate() {
        match (nib(b[2 * i]), nib(b[2 * i + 1])) {
            (Some(h), Some(l)) => *o = h << 4 | l,
            _ => return false,
        }
    }
    true
}

#[derive(Debug, PartialEq, Eq)]
pub enum FetchError {
    Url,
    Http(HttpError),
    Status(u16),
    Manifest,
    TooLarge,
    Digest,
    /// Firma assente o non valida per la chiave fissata.
    Signature,
    /// Build non più nuova di quella in uso.
    Rollback,
}

/// Manifest: righe `chiave = valore`; `#` commenta. Servono `build`, `sha256` e `sig`.
pub fn parse_manifest(text: &str) -> Option<Manifest> {
    let (mut build, mut sha256, mut sig) = (None, None, None);
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (k, v) = line.split_once('=')?;
        match k.trim() {
            "build" => build = v.trim().parse().ok(),
            "sha256" => sha256 = Some(v.trim().to_ascii_lowercase()),
            "sig" => {
                let mut b = [0u8; 64];
                sig = unhex(v, &mut b).then_some(b);
            }
            _ => {}
        }
    }
    Some(Manifest { build: build?, sha256: sha256?, sig: sig? })
}

/// Vero se la firma del manifest è valida per `key`.
pub fn verify(man: &Manifest, key: &[u8; 32]) -> bool {
    let msg = signed_message(man.build, &man.sha256);
    PublicKey::new(*key).verify(msg.as_bytes(), &Signature::new(man.sig)).is_ok()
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

/// Scarica manifest e immagine da due URL https. Restituisce l'immagine solo se il manifest
/// è firmato da `key`, la build supera `current` e il SHA-256 coincide. La firma si controlla
/// prima di scaricare l'immagine: un manifest falso non costa banda.
pub fn fetch<C: Connector>(
    client: &mut Client<C>,
    manifest_url: &str,
    image_url: &str,
    key: &[u8; 32],
    current: u32,
) -> Result<(Manifest, Vec<u8>), FetchError> {
    let man = manifest(client, manifest_url, key)?;
    if man.build <= current {
        return Err(FetchError::Rollback);
    }
    client.whole = Some(IMAGE_MAX);
    let img = get(client, image_url);
    client.whole = None;
    let img = img?;
    if img.len() > IMAGE_MAX {
        return Err(FetchError::TooLarge);
    }
    if sha256_hex(&img) != man.sha256 {
        return Err(FetchError::Digest);
    }
    Ok((man, img))
}

/// Solo il manifest, con la firma già verificata (per «Cerca aggiornamenti»).
pub fn manifest<C: Connector>(client: &mut Client<C>, url: &str, key: &[u8; 32]) -> Result<Manifest, FetchError> {
    signed_manifest(&get(client, url)?, key)
}

/// Legge un manifest già arrivato: vale solo con la firma di `key`.
pub fn signed_manifest(m: &[u8], key: &[u8; 32]) -> Result<Manifest, FetchError> {
    let man = parse_manifest(core::str::from_utf8(m).map_err(|_| FetchError::Manifest)?).ok_or(FetchError::Manifest)?;
    if !verify(&man, key) {
        return Err(FetchError::Signature);
    }
    Ok(man)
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

    fn pubkey() -> [u8; 32] {
        test_key()
    }

    fn signed(build: u32, sha: &str, seed: [u8; 32]) -> Vec<u8> {
        let kp = ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new(seed));
        let sig = kp.sk.sign(signed_message(build, sha).as_bytes(), None);
        let hex: String = sig.iter().map(|b| alloc::format!("{b:02x}")).collect();
        alloc::format!("# release\nbuild = {build}\nsha256 = {sha}\nsig = {hex}\n").into_bytes()
    }

    fn manifest_for(img: &[u8]) -> Vec<u8> {
        signed(7, &sha256_hex(img), TEST_SEED)
    }

    fn run(man: Vec<u8>, img: Vec<u8>, current: u32) -> Result<(Manifest, Vec<u8>), FetchError> {
        let files = Files(vec![("/manifest.txt", 200, man), ("/haiku.img", 200, img)]);
        fetch(&mut Client::new(files), URL_M, URL_I, &pubkey(), current)
    }

    #[test]
    fn sha256_abc() {
        // Vettore noto: SHA-256("abc").
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn manifest_valido_e_difettoso() {
        let s = "0".repeat(128);
        let m = parse_manifest(&alloc::format!("build = 7\nsha256 = AB\nsig = {s}\n")).unwrap();
        assert_eq!((m.build, m.sha256.as_str(), m.sig), (7, "ab", [0; 64]));
        assert!(parse_manifest("build = 7\nsha256 = ab\n").is_none(), "manca la firma");
        assert!(parse_manifest("build = 7\nsha256 = ab\nsig = 12\n").is_none(), "firma corta");
        assert!(parse_manifest("build = x\nsha256 = ab\n").is_none());
    }

    #[test]
    fn scarica_e_verifica() {
        let img = vec![9u8; 5000];
        let (m, got) = run(manifest_for(&img), img.clone(), 6).unwrap();
        assert_eq!(m.build, 7);
        assert_eq!(got, img);
    }

    /// Un aggiornamento passa il quarto della memoria libera che può avere una pagina; se non ci sta, errore.
    #[test]
    fn grande_piu_di_un_quarto_della_memoria() {
        use core::sync::atomic::AtomicUsize;
        use web::mem::{Free, RESERVE};
        static LIBERA: AtomicUsize = AtomicUsize::new(RESERVE + (3 << 20));
        let prova = |n: usize| {
            let img = vec![5u8; n];
            let files = Files(vec![("/manifest.txt", 200, manifest_for(&img)), ("/haiku.img", 200, img)]);
            let mut c = Client::new(files);
            c.free = Free(&LIBERA);
            let r = fetch(&mut c, URL_M, URL_I, &pubkey(), 0).map(|(_, i)| (i.len(), i.capacity()));
            assert!(c.whole.is_none());
            r
        };
        // Preso in una volta: niente raddoppi.
        assert_eq!(prova(2 << 20), Ok((2 << 20, 2 << 20)));
        assert_eq!(prova(4 << 20), Err(FetchError::Http(HttpError::BodyTooLarge)));
    }

    #[test]
    fn digest_sbagliato_rifiutato() {
        assert_eq!(run(manifest_for(&[1u8; 100]), vec![9u8; 100], 0), Err(FetchError::Digest));
    }

    #[test]
    fn firma_di_altra_chiave_rifiutata() {
        let img = vec![9u8; 100];
        assert_eq!(run(signed(7, &sha256_hex(&img), [8; 32]), img, 0), Err(FetchError::Signature));
    }

    #[test]
    fn manifest_alterato_rifiutato() {
        // Firma valida per la build 7, numero cambiato in 9: la firma non torna più.
        let img = vec![9u8; 100];
        let m = String::from_utf8(manifest_for(&img)).unwrap().replace("build = 7", "build = 9");
        assert_eq!(run(m.into_bytes(), img, 0), Err(FetchError::Signature));
    }

    #[test]
    fn build_vecchia_rifiutata() {
        let img = vec![9u8; 100];
        assert_eq!(run(manifest_for(&img), img.clone(), 7), Err(FetchError::Rollback));
        assert_eq!(run(manifest_for(&img), img, 9), Err(FetchError::Rollback));
    }

    #[test]
    fn chiave_di_rilascio_assente_senza_variabile() {
        if option_env!("HAIKU_RELEASE_PUBKEY").is_none() {
            assert_eq!(release_key(), None);
        }
    }

    #[test]
    fn stato_non_200_e_manifest_rotto() {
        assert_eq!(run(Vec::new(), Vec::new(), 0).err(), Some(FetchError::Manifest));
        let files = Files(vec![("/manifest.txt", 404, Vec::new())]);
        assert_eq!(fetch(&mut Client::new(files), URL_M, URL_I, &pubkey(), 0), Err(FetchError::Status(404)));
    }

    #[test]
    fn volume_sigillato() {
        let sum = [0xAB; 32];
        let kp = ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new(TEST_SEED));
        let mut sig = 9u32.to_le_bytes().to_vec();
        sig.extend_from_slice(&kp.sk.sign(system_message(9, &sum), None)[..]);
        assert_eq!(verify_system(&sum, &sig, &test_key()), Some(9));
        assert_eq!(verify_system(&[0xAC; 32], &sig, &test_key()), None);
        assert_eq!(verify_system(&sum, &sig, &[1; 32]), None);
        assert_eq!(verify_system(&sum, &sig[..67], &test_key()), None);
        // La build è firmata: non si può spacciare per più nuova.
        sig[0] = 10;
        assert_eq!(verify_system(&sum, &sig, &test_key()), None);
    }
}
