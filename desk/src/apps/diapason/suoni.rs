//! Gli strumenti registrati (docs/diapason.md §4): un file solo, scaricato una volta quando lo si chiede,
//! a tratti per non fermare la scrivania, e tenuto sul disco. L'impronta è scritta qui: un file diverso
//! non entra, e un file lungo quanto deve è già stato controllato.
use crate::apps::web::Net;
use alloc::{format, string::String, vec::Vec};
use core::{ptr::null_mut, sync::atomic::{AtomicPtr, Ordering}};
use sha2::{Digest, Sha256};
use web::{http::{Client, Request}, url::Url};

/// `HAIKU_SUONI` a compilazione lo sposta su un server di prova (x86/scripts/test-suoni.sh).
const DOVE: &str = match option_env!("HAIKU_SUONI") {
    Some(u) => u,
    None => "https://github.com/Mecena-SRL/HaikuOS/releases/download/suoni-1/strumenti.tar",
};
/// Come si chiama sul disco: una versione nuova non riprende il file di quella vecchia.
pub const NOME: &str = "strumenti-1.tar";
/// Lunghezza e impronta della release `suoni-1` (`strumenti.sha256`).
const FILE: (u64, &str) = (28170240, "5368d10c0164504a0c64eaa639448e55ea6cf763dc3c115422f68c22c4943142");
const TENTATIVI: u8 = 4;

/// Il file sul disco, dal kernel.
pub struct Disco {
    /// Quanto è lungo adesso; `None` se non c'è un disco dove tenerlo.
    pub lungo: fn() -> Option<u64>,
    pub leggi: fn(u64, usize) -> Option<Vec<u8>>,
    /// Aggiunge in fondo, se `at` è il fondo; da 0 ricomincia il file.
    pub scrivi: fn(u64, &[u8]) -> bool,
}

static DISCO: AtomicPtr<Disco> = AtomicPtr::new(null_mut());

pub fn set_disco(d: &'static Disco) {
    DISCO.store(d as *const Disco as *mut Disco, Ordering::Release);
}

fn disco() -> Option<&'static Disco> {
    // SAFETY: ci scrive solo `set_disco`, un riferimento statico.
    unsafe { DISCO.load(Ordering::Acquire).as_ref() }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Stato {
    /// Senza un disco dove tenerli: non si offrono.
    Senza,
    Manca,
    /// In arrivo: quanti millesimi ci sono.
    Arriva(i32),
    Pronti,
}

struct Scarica {
    rete: Client<Net>,
    url: Url,
    impronta: Sha256,
    at: u64,
    tratto: u64,
    andati_male: u8,
}

pub struct Suoni {
    file: (u64, &'static str),
    scarica: Option<Scarica>,
    /// Dove sta ogni file dentro l'archivio.
    indice: Vec<(String, u64, usize)>,
    pub guasto: bool,
}

impl Default for Suoni {
    fn default() -> Suoni {
        Suoni { file: FILE, scarica: None, indice: Vec::new(), guasto: false }
    }
}

impl Suoni {
    pub fn stato(&self) -> Stato {
        match (disco().and_then(|d| (d.lungo)()), &self.scarica) {
            (None, _) => Stato::Senza,
            (_, Some(s)) => Stato::Arriva((s.at * 1000 / self.file.0.max(1)) as i32),
            (Some(n), None) if n == self.file.0 => Stato::Pronti,
            _ => Stato::Manca,
        }
    }

    pub fn chiedi(&mut self) {
        if self.stato() == Stato::Manca {
            self.guasto = false;
            self.scarica = Url::parse(DOVE).ok().map(|url| Scarica { rete: Client::new(Net("Diapason")), url, impronta: Sha256::new(), at: 0, tratto: 1 << 17, andati_male: 0 });
        }
    }

    /// Un tratto di scaricamento, lungo quanto basta perché la scrivania (`dt` ms dall'ultimo passo) resti
    /// sciolta. Vero quando il file è arrivato tutto.
    pub fn passo(&mut self, dt: u32) -> bool {
        let (Some(d), Some(s)) = (disco(), &mut self.scarica) else { return false };
        // Un file rimasto a metà si riprende: prima lo si rilegge, per l'impronta.
        if s.at < (d.lungo)().unwrap_or(0).min(self.file.0) {
            match (d.leggi)(s.at, 1 << 20) {
                Some(b) if !b.is_empty() => {
                    s.impronta.update(&b);
                    s.at += b.len() as u64;
                }
                _ => (self.scarica, self.guasto) = (None, true),
            }
            return false;
        }
        s.tratto = (if dt > 160 { s.tratto / 2 } else if dt < 80 { s.tratto * 2 } else { s.tratto }).clamp(1 << 16, 1 << 21);
        let fine = (s.at + s.tratto).min(self.file.0);
        let mut r = Request::get(s.url.clone());
        r.headers.set("Range", &format!("bytes={}-{}", s.at, fine - 1));
        r.headers.set("Accept-Encoding", "identity");
        match s.rete.send(r) {
            Ok(r) if r.status == 206 && r.body.len() as u64 == fine - s.at => {
                s.impronta.update(&r.body);
                // L'ultimo tratto si scrive solo se tutto il file è quello giusto.
                let giusto = fine < self.file.0 || s.impronta.clone().finalize().iter().map(|b| format!("{b:02x}")).collect::<String>() == self.file.1;
                if !giusto || !(d.scrivi)(s.at, &r.body) {
                    (d.scrivi)(0, &[]);
                    (self.scarica, self.guasto) = (None, true);
                    return false;
                }
                (s.at, s.url, s.andati_male) = (fine, r.url, 0);
                if fine == self.file.0 {
                    self.scarica = None;
                    return true;
                }
            }
            _ => {
                // L'indirizzo vero scade: si ricomincia da quello della release, dal punto dove si era.
                s.andati_male += 1;
                match Url::parse(DOVE) {
                    Ok(u) if s.andati_male < TENTATIVI => s.url = u,
                    _ => (self.scarica, self.guasto) = (None, true),
                }
            }
        }
        false
    }

    /// Un file della raccolta, per nome.
    pub fn leggi(&mut self, nome: &str) -> Option<Vec<u8>> {
        let d = disco().filter(|d| (d.lungo)() == Some(self.file.0))?;
        if self.indice.is_empty() {
            self.indice = indice(d.leggi);
        }
        let v = self.indice.iter().find(|v| v.0 == nome)?;
        (d.leggi)(v.1, v.2)
    }
}

/// I file di un archivio tar: nome, dove comincia, quanto è lungo.
fn indice(leggi: fn(u64, usize) -> Option<Vec<u8>>) -> Vec<(String, u64, usize)> {
    let (mut v, mut at) = (Vec::new(), 0);
    while let Some(t) = leggi(at, 512).filter(|t| t.len() == 512 && t[0] != 0) {
        let nome = core::str::from_utf8(&t[..100]).unwrap_or("").trim_end_matches('\0').trim_start_matches("./");
        let n = t[124..135].iter().filter(|c| (b'0'..=b'7').contains(c)).fold(0, |n, c| n * 8 + (c - b'0') as usize);
        v.push((nome.into(), at + 512, n));
        at += 512 + n.next_multiple_of(512) as u64;
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use web::http::{HttpError, Stream};

    static FILE_SUL_DISCO: Mutex<Vec<u8>> = Mutex::new(Vec::new());
    static IN_RETE: Mutex<Vec<u8>> = Mutex::new(Vec::new());

    /// Un server che manda i tratti chiesti, e ogni tanto cade.
    struct Server(Vec<u8>, usize);
    impl Stream for Server {
        fn write_all(&mut self, d: &[u8]) -> Result<(), HttpError> {
            let t = std::str::from_utf8(d).unwrap();
            // Un'altra prova che passa di qui trova la rete giù.
            let Some(tratto) = t.split("bytes=").nth(1) else { return Err(HttpError::UnexpectedEof) };
            let (a, b) = tratto.split_once("\r\n").unwrap().0.split_once('-').unwrap();
            let (a, b): (usize, usize) = (a.parse().unwrap(), b.parse().unwrap());
            let f = IN_RETE.lock().unwrap();
            self.0 = format!("HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\n\r\n", b + 1 - a).into_bytes();
            self.0.extend(&f[a..=b]);
            self.1 = 0;
            Ok(())
        }
        fn read(&mut self, b: &mut [u8]) -> Result<usize, HttpError> {
            let n = b.len().min(self.0.len() - self.1);
            b[..n].copy_from_slice(&self.0[self.1..self.1 + n]);
            self.1 += n;
            Ok(n)
        }
    }

    #[test]
    fn si_scarica_a_tratti_si_riprende_e_si_controlla() {
        // Un archivio con due file.
        let mut tar = Vec::new();
        for (nome, dati) in [("./flauto.sfz", vec![7u8; 700]), ("./flauto/a.opus", (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect())] {
            let mut t = [0u8; 512];
            t[..nome.len()].copy_from_slice(nome.as_bytes());
            t[124..135].copy_from_slice(format!("{:011o}", dati.len()).as_bytes());
            tar.extend(t);
            tar.extend(&dati);
            tar.resize(tar.len().next_multiple_of(512), 0);
        }
        tar.resize(tar.len() + 1024, 0);
        *IN_RETE.lock().unwrap() = tar.clone();
        static D: Disco = Disco {
            lungo: || Some(FILE_SUL_DISCO.lock().unwrap().len() as u64),
            leggi: |at, n| FILE_SUL_DISCO.lock().unwrap().get(at as usize..).map(|b| b[..n.min(b.len())].to_vec()),
            scrivi: |at, b| {
                let mut f = FILE_SUL_DISCO.lock().unwrap();
                if at == 0 { f.clear() }
                let ok = f.len() as u64 == at;
                if ok { f.extend(b) }
                ok
            },
        };
        set_disco(&D);
        static CADE: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
        crate::apps::web::set_net(|_, _, _, _| if CADE.fetch_add(1, Ordering::Relaxed) == 0 { Err(HttpError::UnexpectedEof) } else { Ok(Box::new(Server(Vec::new(), 0))) });
        let sha: String = Sha256::digest(&tar).iter().map(|b| format!("{b:02x}")).collect();
        let nuovo = |sha: &str| Suoni { file: (tar.len() as u64, Box::leak(sha.to_string().into_boxed_str())), ..Suoni::default() };
        let mut s = nuovo(&sha);
        assert_eq!((s.stato(), s.leggi("flauto.sfz")), (Stato::Manca, None));
        s.chiedi();
        // Il primo tratto non arriva, il secondo sì; poi il programma si chiude a metà.
        assert!(!s.passo(200) && s.stato() == Stato::Arriva(0) && !s.passo(200) && matches!(s.stato(), Stato::Arriva(1..)));
        let mut s = nuovo(&sha);
        assert_eq!(s.stato(), Stato::Manca);
        s.chiedi();
        assert!((0..20).any(|_| s.passo(100)) && s.stato() == Stato::Pronti && !s.guasto);
        assert_eq!((s.leggi("flauto.sfz"), s.leggi("flauto/a.opus").map(|b| b.len()), s.leggi("no")), (Some(vec![7; 700]), Some(300_000), None));
        // Un file diverso da quello che ci si aspetta non resta sul disco.
        FILE_SUL_DISCO.lock().unwrap().clear();
        let mut s = nuovo("00");
        s.chiedi();
        (0..20).for_each(|_| assert!(!s.passo(100)));
        assert!(s.guasto && s.stato() == Stato::Manca && FILE_SUL_DISCO.lock().unwrap().is_empty());
        DISCO.store(null_mut(), Ordering::Release);
    }
}
