//! Connessioni di rete delle app isolate (permesso `NET`): due per programma (posta: IMAP e SMTP). Il TLS resta qui, coi
//! certificati del sistema; l'app vede solo i byte in chiaro. Richieste `File` op 30-34 (docs/app-sandbox.md). Aprire, cifrare
//! e scrivere possono durare: aspetta l'app, a cui si risponde quando è fatto (`giro`), mai la scrivania.
use alloc::boxed::Box;
use alloc::string::String;
use core::ptr::addr_of_mut;
use haiku_mk::userland::Space;
use haiku_router::fuse::Class;
use web::http::{Connector, HttpError, Stream};

use crate::netio::KConnector;
use crate::nic;
use crate::tlsio::{config, Uso};

struct Flusso {
    host: String,
    s: Box<dyn Stream>,
    /// L'app aspetta: da quando, e che cosa.
    attesa: Option<(i64, Attesa)>,
}

enum Attesa {
    Pronto,
    /// Partono i byte che stanno nella memoria dell'app: dove, quanti, quanti già andati.
    Manda(u64, usize, usize),
}

const PER_APP: usize = 2;
/// Oltre questo silenzio (ms) l'app sa che non va.
const LUNGO: i64 = 15_000;
static mut F: [[Option<Flusso>; PER_APP]; crate::user::ISO_TOT] = [const { [const { None }; PER_APP] }; crate::user::ISO_TOT];

fn posto(prog: u8, k: usize) -> Option<&'static mut Option<Flusso>> {
    // SAFETY: solo il core 0 (ciclo della scrivania).
    unsafe { (*addr_of_mut!(F)).get_mut(prog as usize)?.get_mut(k) }
}

/// L'app si chiude: le sue connessioni con lei.
pub fn chiudi_tutti(prog: u8) {
    (0..PER_APP).for_each(|k| chiude(prog, k));
}

pub fn chiude(prog: u8, k: usize) {
    if let Some(f) = posto(prog, k) {
        *f = None;
    }
}

/// Comincia ad aprire il flusso `k` verso `host:porta`; `cifrato`: TLS subito, se no dopo `cifra`.
pub fn apri(prog: u8, k: usize, chi: &str, host: &str, porta: u16, cifrato: bool) -> Option<()> {
    let f = posto(prog, k)?;
    *f = None;
    let s = KConnector::new(Class::Normal, chi).posta().connect(host, porta, cifrato).ok()?;
    *f = Some(Flusso { host: host.into(), s, attesa: Some((nic::now_ms(), Attesa::Pronto)) });
    Some(())
}

pub fn cifra(prog: u8, k: usize) -> Option<()> {
    let f = posto(prog, k)?;
    let Flusso { host, s, .. } = f.take()?;
    let s = Box::new(haiku_conn::tls::Tls::new(&host, s, config(Uso::Posta).ok()?).ok()?);
    *f = Some(Flusso { host, s, attesa: Some((nic::now_ms(), Attesa::Pronto)) });
    Some(())
}

/// Manda `n` byte dalla memoria dell'app.
pub fn scrivi(prog: u8, k: usize, va: u64, n: usize) -> Option<()> {
    posto(prog, k)?.as_mut()?.attesa = Some((nic::now_ms(), Attesa::Manda(va, n, 0)));
    Some(())
}

/// Un giro: vero o falso quando quello che l'app aspettava è fatto o è andato male. `mem` è la sua memoria.
pub fn giro(prog: u8, mem: &mut Space) -> Option<bool> {
    for k in 0..PER_APP {
        let Some(Some(Flusso { s, attesa: Some((da, a)), .. })) = posto(prog, k) else { continue };
        let ora = nic::now_ms();
        let fatto = match a {
            Attesa::Pronto => s.ready(),
            Attesa::Manda(va, n, at) => loop {
                if *at == *n {
                    break Ok(true);
                }
                let Some(m) = mem.bytes(*va, *n, false) else { break Err(HttpError::UnexpectedEof) };
                match s.send(&m[*at..]) {
                    Ok(0) => break Ok(false),
                    Ok(i) => (*at, *da) = (*at + i, ora),
                    Err(e) => break Err(e),
                }
            },
        };
        match fatto {
            Ok(false) if ora - *da < LUNGO => {}
            Ok(true) => {
                posto(prog, k)?.as_mut()?.attesa = None;
                return Some(true);
            }
            _ => {
                chiude(prog, k);
                return Some(false);
            }
        }
    }
    None
}

/// Quel che è arrivato (anche niente). `None` = chiuso o guasto.
pub fn leggi(prog: u8, k: usize, b: &mut [u8]) -> Option<usize> {
    posto(prog, k)?.as_mut()?.s.recv(b).ok()?.map_or(Some(0), |n| (n > 0).then_some(n))
}
