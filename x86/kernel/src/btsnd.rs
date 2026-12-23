//! Cuffie e casse Bluetooth come scheda audio. Il motore scrive nell'anello dal suo giro (anche dentro
//! l'interrupt) e ciò che ha scritto passa in un tubo; il ciclo principale (`btusb.rs`) lo svuota, comprime e
//! manda. L'ora la dà il computer: la scheda non ne ha una sua.

use alloc::{boxed::Box, string::String, sync::Arc, vec, vec::Vec};
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

use haudio::hal::{rates, Card, Config, Error, Kind, Port};
use haudio::{fmt::Fmt, pipe::Pipe};

use crate::timer::now_us;

const RATE: u64 = 44_100;
/// Byte per fotogramma: due canali da 16 bit.
const FRAME: usize = 4;
/// Quanto il giro principale può tardare senza perdere suono: 740 ms.
const TUBE: usize = 1 << 17;

/// Ciò che la scheda e la radio si dicono.
pub struct Wire {
    pub pipe: Arc<Pipe>,
    /// Qualcuno vuole suonare.
    pub open: AtomicBool,
    /// Le cuffie sono collegate.
    pub here: AtomicBool,
}

struct Bt {
    name: String,
    port: [Port; 1],
    ring: Vec<u8>,
    since: u64,
    sent: u64,
    wire: Arc<Wire>,
}

/// Dà al motore le cuffie `name`.
pub fn plug(name: &str) -> Arc<Wire> {
    let wire = Arc::new(Wire { pipe: Pipe::new(TUBE), open: AtomicBool::new(false), here: AtomicBool::new(true) });
    let port = Port { input: false, kind: Kind::Bluetooth, ch: 0b10, loose: false, rates: rates(&[RATE as u32]), fmts: Fmt::S16.bit(), plugged: true, fifo: 0 };
    crate::snd::add(Box::new(Bt { name: name.into(), port: [port], ring: Vec::new(), since: 0, sent: 0, wire: wire.clone() }));
    wire
}

impl Card for Bt {
    fn name(&self) -> &str {
        &self.name
    }

    fn ports(&self) -> &[Port] {
        &self.port
    }

    fn open(&mut self, _: usize, _: Config) -> Result<(), Error> {
        self.ring = vec![0; RATE as usize / 5 * FRAME];
        (self.since, self.sent) = (now_us(), 0);
        self.wire.pipe.clear();
        self.wire.open.store(true, Relaxed);
        Ok(())
    }

    fn close(&mut self, _: usize) {
        self.wire.open.store(false, Relaxed);
        self.ring = Vec::new();
    }

    fn ring(&mut self, _: usize) -> &mut [u8] {
        &mut self.ring
    }

    fn pos(&mut self, _: usize) -> Result<u64, Error> {
        if self.alive() { Ok((now_us() - self.since) * RATE / 1_000_000) } else { Err(Error::Lost) }
    }

    fn commit(&mut self, _: usize, upto: u64) {
        let size = (self.ring.len() / FRAME) as u64;
        // Un salto in avanti: ciò che non c'è non si manda.
        self.sent = self.sent.max(upto.saturating_sub(size));
        while self.sent < upto {
            let i = (self.sent % size) as usize;
            let n = (upto - self.sent).min(size - i as u64) as usize;
            let fit = n.min(self.wire.pipe.room() / FRAME);
            self.wire.pipe.write(&self.ring[i * FRAME..(i + fit) * FRAME]);
            self.sent += n as u64;
        }
    }

    /// Le cuffie tengono da parte un po' di suono: di solito tanto così.
    fn behind_us(&self) -> u32 {
        150_000
    }

    fn alive(&self) -> bool {
        self.wire.here.load(Relaxed)
    }
}
