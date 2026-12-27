//! Audio AC'97 (specifica pubblica Intel 2.3, controller ICH): i PC dal 1999 al 2005 e le macchine
//! virtuali. Stereo a 16 bit, un'uscita e un ingresso. Un anello di 32 tratti che non finisce mai:
//! l'ultimo tratto valido è sempre quello prima di dove si trova la scheda.

use alloc::boxed::Box;

use crate::fmt::Fmt;
use crate::hal::{rates, wait, Bus, Card, Config, Error, Kind, Lap, Mem, Port};

/// Registri: il mixer da 0, il controller da `CTL` (due zone di porte diverse).
pub const CTL: usize = 0x100;
const GLOB_CNT: usize = CTL + 0x2C;
const GLOB_STA: usize = CTL + 0x30;
/// Blocchi dei due flussi: ingresso e uscita.
const BOX: [usize; 2] = [CTL + 0x10, CTL];
const CIV: usize = 4;
const LVI: usize = 5;
const SR: usize = 6;
const PICB: usize = 8;
const CR: usize = 0xB;

const RING: usize = 64 << 10;
const PART: usize = RING / 32;

pub struct Ac97 {
    bus: Box<dyn Bus>,
    ports: [Port; 2],
    runs: [Option<(Mem, Lap)>; 2],
    /// Il codec cambia frequenza; se no è fermo a 48 kHz.
    vra: bool,
}

impl Ac97 {
    pub fn new(bus: Box<dyn Bus>) -> Option<Ac97> {
        let port = |input, kind| Port { input, kind, ch: 0b10, loose: false, rates: rates(&[48_000]), fmts: Fmt::S16.bit(), plugged: true, fifo: 0 };
        let mut c = Ac97 { bus, ports: [port(false, Kind::Line), port(true, Kind::Line)], runs: [None, None], vra: false };
        if !c.start() {
            return None;
        }
        if c.vra {
            c.ports.iter_mut().for_each(|p| p.rates = rates(&[8_000, 11_025, 16_000, 22_050, 32_000, 44_100, 48_000]));
        }
        Some(c)
    }

    fn start(&mut self) -> bool {
        let b = &*self.bus;
        // Fuori dal reset, poi il codec deve dirsi pronto.
        b.write(GLOB_CNT, 4, 2);
        if !wait(b, 200_000, |b| b.read(GLOB_STA, 4) & 1 << 8 != 0) {
            return false;
        }
        b.write(0, 2, 0);
        // Volumi: generale e campioni a 0 dB; si registra dalla linea, a 0 dB.
        for (r, v) in [(0x02, 0), (0x18, 0x0808), (0x1A, 0x0404), (0x1C, 0)] {
            b.write(r, 2, v);
        }
        self.vra = b.read(0x28, 2) & 1 != 0;
        if self.vra {
            b.write(0x2A, 2, b.read(0x2A, 2) | 1);
        }
        true
    }
}

impl Card for Ac97 {
    fn name(&self) -> &str {
        "AC97"
    }

    fn ports(&self) -> &[Port] {
        &self.ports
    }

    fn open(&mut self, port: usize, c: Config) -> Result<(), Error> {
        let o = *BOX.get(port).ok_or(Error::Unsupported)?;
        let mut m = self.bus.dma(RING + 4096).ok_or(Error::NoSpace)?;
        for i in 0..32 {
            // Indirizzo, poi quanti campioni da 16 bit.
            m.put(RING + 8 * i, (m.bus as usize + i * PART) as u32);
            m.put(RING + 8 * i + 4, PART as u32 / 2);
        }
        let b = &*self.bus;
        b.write(o + CR, 1, 2);
        wait(b, 10_000, |b| b.read(o + CR, 1) & 2 == 0);
        if self.vra {
            b.write([0x2C, 0x32][port], 2, c.rate);
        }
        b.write(o, 4, m.bus as u32 + RING as u32);
        b.write(o + LVI, 1, 31);
        b.write(o + CR, 1, 1);
        self.runs[port] = Some((m, Lap::default()));
        Ok(())
    }

    fn close(&mut self, port: usize) {
        if let Some((m, _)) = self.runs[port].take() {
            let o = BOX[port];
            self.bus.write(o + CR, 1, 0);
            wait(&*self.bus, 10_000, |b| b.read(o + SR, 2) & 1 != 0);
            self.bus.free(m);
        }
    }

    fn ring(&mut self, port: usize) -> &mut [u8] {
        self.runs[port].as_mut().map_or(&mut [], |r| &mut r.0.bytes()[..RING])
    }

    fn pos(&mut self, port: usize) -> Result<u64, Error> {
        let (o, r) = (BOX[port], self.runs[port].as_mut().ok_or(Error::Unsupported)?);
        let b = &*self.bus;
        // Tratto in corso e campioni che gli mancano: due letture, valide se il tratto è lo stesso.
        for _ in 0..4 {
            let (i, left) = (b.read(o + CIV, 1), b.read(o + PICB, 2));
            if b.read(o + CIV, 1) == i {
                b.write(o + LVI, 1, (i + 31) % 32);
                return Ok(r.1.go(i as usize % 32 * PART + PART.saturating_sub(2 * left as usize), RING) / 4);
            }
        }
        Err(Error::Lost)
    }

    fn wake(&mut self) {
        self.start();
    }
}
