//! Connessioni di rete delle app isolate (permesso `NET`): due per programma (posta: IMAP e SMTP). Il TLS resta
//! qui, coi certificati del sistema; l'app vede solo i byte in chiaro. Richieste `File` op 30-34
//! (docs/app-sandbox.md). Aprire aspetta (DNS, TCP, handshake); leggere e scrivere no.
use alloc::boxed::Box;
use alloc::string::String;
use core::ptr::addr_of_mut;
use haiku_net::Handle;
use web::http::Stream;

use crate::tlsio::TlsStream;
use crate::{netio, nic};

enum Flusso {
    Niente,
    /// In chiaro, in attesa di STARTTLS: scheda, socket, nome del server.
    Chiaro(usize, Handle, String),
    Tls(Box<TlsStream>),
}

const PER_APP: usize = 2;
static mut F: [[Flusso; PER_APP]; crate::user::ISO_TOT] = [const { [const { Flusso::Niente }; PER_APP] }; crate::user::ISO_TOT];

fn posto(prog: u8, k: usize) -> Option<&'static mut Flusso> {
    // SAFETY: solo il core 0 (ciclo della scrivania).
    unsafe { (*addr_of_mut!(F)).get_mut(prog as usize)?.get_mut(k) }
}

fn chiudi(f: &mut Flusso) {
    if let Flusso::Chiaro(n, h, _) = core::mem::replace(f, Flusso::Niente) {
        nic::with(n, |i| i.link.tcp_remove(h));
        nic::flow_close(n);
    }
}

/// L'app si chiude: le sue connessioni con lei.
pub fn chiudi_tutti(prog: u8) {
    (0..PER_APP).filter_map(|k| posto(prog, k)).for_each(chiudi);
}

/// Apre il flusso `k` verso `host:porta`; `cifrato`: TLS subito, se no dopo `cifra`.
pub fn apri(prog: u8, k: usize, chi: &str, host: &str, porta: u16, cifrato: bool) -> Option<()> {
    let f = posto(prog, k)?;
    chiudi(f);
    let (n, h) = netio::desk_socket(chi, host, porta).ok()?;
    *f = Flusso::Chiaro(n, h, host.into());
    if cifrato {
        cifra(prog, k)?;
    }
    Some(())
}

pub fn cifra(prog: u8, k: usize) -> Option<()> {
    let f = posto(prog, k)?;
    let Flusso::Chiaro(n, h, host) = f else { return None };
    let (n, h, host) = (*n, *h, core::mem::take(host));
    // Se l'handshake fallisce il socket lo chiude `TlsStream`.
    *f = Flusso::Niente;
    *f = Flusso::Tls(Box::new(TlsStream::open_mail(&host, n, h).ok()?));
    Some(())
}

pub fn scrivi(prog: u8, k: usize, d: &[u8]) -> Option<()> {
    match posto(prog, k)? {
        Flusso::Tls(t) => t.write_all(d).ok(),
        Flusso::Chiaro(n, h, _) => {
            let (n, h) = (*n, *h);
            nic::with(n, |i| haiku_net::block::write_all(&mut i.link, h, d, &|| nic::now_ms(), 10_000))?.ok()
        }
        Flusso::Niente => None,
    }
}

/// Quel che è arrivato (anche niente). `None` = chiuso o guasto.
pub fn leggi(prog: u8, k: usize, b: &mut [u8]) -> Option<usize> {
    match posto(prog, k)? {
        Flusso::Tls(t) => t.poll_read(b).ok(),
        Flusso::Chiaro(n, h, _) => {
            let h = *h;
            nic::with(*n, |i| {
                i.link.poll(nic::now_ms());
                let s = i.link.tcp(h);
                if s.can_recv() { s.recv_slice(b).ok() } else { s.may_recv().then_some(0) }
            })?
        }
        Flusso::Niente => None,
    }
}

pub fn chiude(prog: u8, k: usize) {
    if let Some(f) = posto(prog, k) {
        chiudi(f);
    }
}
