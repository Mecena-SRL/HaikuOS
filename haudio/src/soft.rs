//! Scheda di riferimento: suona in memoria al passo di un orologio dato, anche storto e a scatti.
//! Serve alle prove del motore e, senza scheda, a non fermare chi suona.

use alloc::{boxed::Box, sync::Arc, vec, vec::Vec};
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

use crate::fmt::Fmt;
use crate::hal::{Card, Config, Error, Kind, Port, RATES};

/// Uscita (porta 0) e ingresso (porta 1). Un cavo finto le può collegare.
pub struct Soft {
    /// Microsecondi, mossi da chi la usa.
    pub now: Arc<AtomicU64>,
    /// Errore dell'orologio e fotogrammi per scatto (1 = liscia).
    pub ppm: i64,
    pub burst: u64,
    ports: [Port; 2],
    open: [Option<Open>; 2],
}

struct Open {
    cfg: Config,
    ring: Vec<u8>,
    start: u64,
    pos: u64,
}

/// Fotogrammi suonati dalla porta 0, nel suo formato: l'orecchio delle prove.
pub type Ear = Box<dyn FnMut(&[u8]) + Send>;
/// Fotogrammi che entrano dalla porta 1: numero e dove scriverlo.
pub type Mouth = Box<dyn FnMut(u64, &mut [u8]) + Send>;

impl Soft {
    pub fn new(now: Arc<AtomicU64>, ppm: i64, burst: u64) -> Soft {
        let p = |input| Port { input, kind: Kind::Virtual, ch: u32::MAX, loose: false, rates: ((1u32 << RATES.len()) - 1) as u16, fmts: u8::MAX, plugged: true, fifo: 0 };
        Soft { now, ppm, burst, ports: [p(false), p(true)], open: [None, None] }
    }

    fn elapsed(&self, o: &Open) -> u64 {
        let us = self.now.load(Relaxed) - o.start;
        let n = us as u128 * o.cfg.rate as u128 * (1_000_000 + self.ppm) as u128 / 1_000_000_000_000;
        n as u64 / self.burst * self.burst
    }
}

impl Card for Soft {
    fn name(&self) -> &str {
        "scheda di prova"
    }
    fn ports(&self) -> &[Port] {
        &self.ports
    }
    fn open(&mut self, port: usize, cfg: Config) -> Result<(), Error> {
        self.open[port] = Some(Open { cfg, ring: vec![if cfg.fmt == Fmt::U8 { 0x80 } else { 0 }; (cfg.rate as usize / 20).max(8192) * cfg.frame()], start: self.now.load(Relaxed), pos: 0 });
        Ok(())
    }
    fn close(&mut self, port: usize) {
        self.open[port] = None;
    }
    fn ring(&mut self, port: usize) -> &mut [u8] {
        self.open[port].as_mut().map_or(&mut [], |o| &mut o.ring)
    }
    fn pos(&mut self, port: usize) -> Result<u64, Error> {
        let n = self.elapsed(self.open[port].as_ref().ok_or(Error::Unsupported)?);
        let o = self.open[port].as_mut().ok_or(Error::Unsupported)?;
        o.pos = n;
        Ok(n)
    }
}

/// La scheda di riferimento con l'orecchio e la bocca: `ear` sente ciò che esce, `mouth` dà ciò
/// che entra.
pub struct Wired {
    pub soft: Soft,
    pub ear: Ear,
    pub mouth: Mouth,
}

impl Card for Wired {
    fn name(&self) -> &str {
        self.soft.name()
    }
    fn ports(&self) -> &[Port] {
        self.soft.ports()
    }
    fn open(&mut self, port: usize, cfg: Config) -> Result<(), Error> {
        self.soft.open(port, cfg)
    }
    fn close(&mut self, port: usize) {
        self.soft.close(port)
    }
    fn ring(&mut self, port: usize) -> &mut [u8] {
        self.soft.ring(port)
    }
    fn pos(&mut self, port: usize) -> Result<u64, Error> {
        let old = self.soft.open[port].as_ref().ok_or(Error::Unsupported)?.pos;
        let new = self.soft.pos(port)?;
        let o = self.soft.open[port].as_mut().ok_or(Error::Unsupported)?;
        let (f, size) = (o.cfg.frame(), (o.ring.len() / o.cfg.frame()) as u64);
        for k in old..new {
            let b = &mut o.ring[(k % size) as usize * f..][..f];
            if port == 0 {
                (self.ear)(b);
                // Sentito: ciò che non viene riscritto in tempo si deve notare.
                b.fill(0);
            } else {
                (self.mouth)(k, b);
            }
        }
        Ok(new)
    }
}
