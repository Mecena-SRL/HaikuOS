//! La rete vista dal kernel: connessioni (chiamate 0x138-0x13C) e stato di schede e VPN (0x13D).
use super::call;
use alloc::{boxed::Box, format, string::String, vec::Vec};
use haiku_desk::{net, vpn};
use web::http::{HttpError, Stream};

struct Remoto(u64, bool);

fn guasto() -> HttpError {
    HttpError::Transport("rete non disponibile".into())
}

impl Stream for Remoto {
    fn write_all(&mut self, data: &[u8]) -> Result<(), HttpError> {
        (call(0x139, self.0 | (data.len() as u64) << 32, data.as_ptr() as u64) == 0).then_some(()).ok_or_else(guasto)
    }
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, HttpError> {
        let n = call(0x13A, self.0 | (buf.len() as u64) << 32, buf.as_mut_ptr() as u64);
        (n != u64::MAX).then_some(n as usize).ok_or_else(guasto)
    }
    fn alpn(&self) -> Option<&[u8]> {
        self.1.then_some(b"h2")
    }
}

impl Drop for Remoto {
    fn drop(&mut self) {
        call(0x13B, self.0, 0);
    }
}

pub fn apri(chi: &str, host: &str, porta: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError> {
    let t = format!("{chi}\t{host}\t{porta}\t{}", tls as u8);
    let h = call(0x138, t.as_ptr() as u64, t.len() as u64);
    if h == u64::MAX {
        return Err(guasto());
    }
    Ok(Box::new(Remoto(h, call(0x13C, h, 0) == 1)))
}

fn stato() -> (Vec<net::Scheda>, Vec<net::Via>, Vec<String>, vpn::Stato) {
    let mut buf = alloc::vec![0u8; 4096];
    let n = call(0x13D, buf.as_mut_ptr() as u64, buf.len() as u64) as usize;
    net::da_testo(buf.get(..n).and_then(|b| core::str::from_utf8(b).ok()).unwrap_or(""))
}

/// Impostazioni › Rete e VPN.
pub fn collega() {
    net::set_stato(|| stato().0);
    net::set_fusione(|| stato().1, || stato().2);
    vpn::set_stato(|| stato().3);
}
