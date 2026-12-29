//! Connessioni di rete delle app isolate (permesso `NET`): due per programma (posta: IMAP e SMTP). Il TLS resta qui, coi
//! certificati del sistema; l'app vede solo i byte in chiaro. Richieste `File` op 30-34 (docs/app-sandbox.md). Aprire, cifrare
//! Un flusso può essere UDP (telefonate, `udp`): un datagramma per volta, e la porta locale resta anche cambiando destinazione.
//! e scrivere possono durare: aspetta l'app, a cui si risponde quando è fatto (`giro`), mai la scrivania.
use alloc::boxed::Box;
use alloc::string::String;
use core::ptr::addr_of_mut;
use haiku_mk::userland::Space;
use haiku_router::fuse::Class;
use core::net::IpAddr;
use haiku_net::Handle as SocketHandle;
use web::http::{Connector, HttpError, Stream};

use crate::netio::KConnector;
use crate::nic;
use crate::tlsio::{config, Uso};

struct Flusso {
    host: String,
    s: Box<dyn Stream>,
    /// Solo UDP: scheda e porta locale.
    udp: Option<(usize, u16)>,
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
    *f = Some(Flusso { host: host.into(), s, udp: None, attesa: Some((nic::now_ms(), Attesa::Pronto)) });
    Some(())
}

pub fn cifra(prog: u8, k: usize) -> Option<()> {
    let f = posto(prog, k)?;
    let Flusso { host, s, udp: None, .. } = f.take()? else { return None };
    let s = Box::new(haiku_conn::tls::Tls::new(&host, s, config(Uso::Posta).ok()?).ok()?);
    *f = Some(Flusso { host, s, udp: None, attesa: Some((nic::now_ms(), Attesa::Pronto)) });
    Some(())
}

/// Apre il flusso `k` come UDP verso `host:porta`; se era già UDP la porta locale resta quella (RTP: la si dice
/// prima di sapere dove andrà la voce).
pub fn udp(prog: u8, k: usize, host: &str, porta: u16) -> Option<()> {
    static mut PROSSIMA: u16 = 40_000;
    let f = posto(prog, k)?;
    let prima = f.as_ref().and_then(|f| f.udp);
    *f = None;
    let n = nic::uplink_for(Class::Interactive)?;
    // Porte pari, come vuole l'RTP.
    let locale = prima.map_or_else(
        || {
            // SAFETY: solo il core 0 (ciclo della scrivania).
            unsafe {
                PROSSIMA = 40_000 + (PROSSIMA - 40_000 + 2 + (nic::now_ms() as u16 & 0xFE)) % 9_000;
                PROSSIMA
            }
        },
        |p| p.1,
    );
    let h = nic::with(n, |i| i.link.udp_bind_n(locale, 64))?.ok()?;
    let s = Box::new(Udp { n, h, host: host.into(), porta, ip: None });
    *f = Some(Flusso { host: host.into(), s, udp: Some((n, locale)), attesa: Some((nic::now_ms(), Attesa::Pronto)) });
    Some(())
}

/// Il nostro indirizzo sul flusso UDP `k`: quattro byte e la porta.
pub fn locale(prog: u8, k: usize) -> Option<[u8; 6]> {
    let (n, porta) = posto(prog, k)?.as_ref()?.udp?;
    let [a, b, c, d] = nic::with(n, |i| i.link.ip4())??;
    let [x, y] = porta.to_le_bytes();
    Some([a, b, c, d, x, y])
}

struct Udp {
    n: usize,
    h: SocketHandle,
    host: String,
    porta: u16,
    ip: Option<[u8; 4]>,
}

impl Stream for Udp {
    fn ready(&mut self) -> Result<bool, HttpError> {
        match crate::netio::find(&self.host, false) {
            None => Ok(false),
            Some(Some((IpAddr::V4(ip), _))) => {
                self.ip = Some(ip.octets());
                Ok(true)
            }
            Some(_) => Err(HttpError::UnexpectedEof),
        }
    }
    /// Più datagrammi in una volta, ognuno dopo la sua misura (u16): l'app fa un giro solo per tutti. Se la coda è
    /// piena si perdono, come in rete.
    fn send(&mut self, d: &[u8]) -> Result<usize, HttpError> {
        let ip = self.ip.ok_or(HttpError::UnexpectedEof)?;
        let mut resto = d;
        while let Some((n, r)) = resto.split_first_chunk::<2>() {
            let Some((uno, r)) = r.split_at_checked(u16::from_le_bytes(*n) as usize) else { break };
            let _ = nic::with(self.n, |i| i.link.udp_send(self.h, ip, self.porta, uno));
            resto = r;
        }
        Ok(d.len())
    }
    /// Quelli arrivati, nella stessa forma, da chiunque: la voce può arrivare da un indirizzo diverso da quello
    /// dichiarato. Si prende il prossimo solo se ci sta di sicuro.
    fn recv(&mut self, buf: &mut [u8]) -> Result<Option<usize>, HttpError> {
        let mut a = 0;
        while buf.len() - a >= 2 + 1536 {
            let Some((n, ..)) = nic::with(self.n, |i| i.link.udp_recv(self.h, &mut buf[a + 2..])).flatten() else { break };
            buf[a..a + 2].copy_from_slice(&(n as u16).to_le_bytes());
            a += 2 + n;
        }
        Ok((a > 0).then_some(a))
    }
}

impl Drop for Udp {
    fn drop(&mut self) {
        let h = self.h;
        nic::with(self.n, |i| i.link.udp_remove(h));
    }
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
