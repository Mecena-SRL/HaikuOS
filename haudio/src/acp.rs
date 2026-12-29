//! I microfoni digitali dei portatili AMD dal 2020 (Ryzen 4000 e seguenti): stanno attaccati al processore, non al codec, e li
//! raccoglie un dispositivo PCI a parte, l'Audio CoProcessor (ACP). Non vuole firmware: un filtro fa diventare campioni i bit dei
//! microfoni e un motore li scrive in RAM, 48 kHz stereo a 32 bit.
//!
//! Il blocco è acceso solo mentre qualcuno ascolta. Che i microfoni ci siano lo dice il firmware del computer; su quelli del 2022
//! spesso lo tace, e allora si ascolta un momento: un filo senza niente attaccato sta fermo, un microfono vero ha sempre un fruscio.
//!
//! Registri e ordine delle operazioni sono quelli di Linux `sound/soc/amd/acp` (GPL-2.0-only OR BSD-3-Clause, Copyright Advanced
//! Micro Devices, Inc.), usato secondo la BSD-3-Clause: il testo è in `haudio/LICENSE-linux`.

use alloc::boxed::Box;

use crate::fmt::Fmt;
use crate::hal::{rates, wait, Bus, Card, Config, Error, Kind, Lap, Mem, Port};

pub const VENDOR: u16 = 0x1022;
pub const PCI: u16 = 0x15E2;
/// Quanto serve dei registri: l'ultima cosa è la tabella delle pagine.
pub const SPAN: usize = TABLE + 8 * (RING / PAGE);

const RESET: usize = 0x1000;
const CONTROL: usize = 0x1004;
const DOZE: usize = 0x1014;
/// Traduzione degli indirizzi: misura delle pagine e tabella del primo gruppo, poi il via.
const ATU_SIZE: usize = 0xC00;
const ATU_BASE: usize = 0xC04;
const ATU_GO: usize = 0xC40;
const MIC_ON: usize = 0x2C04;
const DMA_ON: usize = 0x2C08;
const RING_AT: usize = 0x2C0C;
const RING_LEN: usize = 0x2C10;
const COUNT: usize = 0x2C1C;
const PERIOD: usize = 0x2C20;
const FLUSH: usize = 0x2C24;
const CHANNELS: usize = 0x2C28;
const DECIMATE: usize = 0x2C2C;
const MISC: usize = 0x2C5C;
const CLOCK: usize = 0x2C60;
/// La memoria del blocco vista da qui.
const TABLE: usize = 0x1_0000;

/// 42 ms, in quattro parti: una misura che usa anche Linux.
const RING: usize = 16 << 10;
const PAGE: usize = 4096;
/// Un microfono si sveglia in qualche decina di millesimi: poi quel che c'è nell'anello è suo.
const LISTEN_US: u64 = 150_000;

/// Che cosa dice il firmware del computer.
#[derive(Clone, Copy, Debug, Default)]
pub struct Said {
    /// Ha descritto i microfoni.
    pub mics: bool,
    /// Il metodo `_WOV`, se c'è.
    pub wov: Option<bool>,
}

pub struct Acp {
    bus: Box<dyn Bus>,
    rev: u8,
    port: [Port; 1],
    run: Option<(Mem, Lap, u32)>,
    /// Non si sa se i microfoni ci sono: si ascolta fino a quest'ora.
    doubt: Option<u64>,
}

impl Acp {
    /// `rev`: la revisione PCI. `None` se questo computer non ha microfoni qui, o il blocco non si accende.
    pub fn new(bus: Box<dyn Bus>, rev: u8, said: Said) -> Option<Acp> {
        let sure = match rev {
            1 => said.wov.unwrap_or(said.mics),
            0x60 | 0x62 | 0x6F | 0x63 | 0x70..=0x72 => said.mics && said.wov != Some(false),
            _ => return None,
        };
        if !sure && !matches!(rev, 0x60 | 0x62 | 0x6F) {
            return None;
        }
        let port = Port { input: true, kind: Kind::Mic, ch: 0b10, loose: false, rates: rates(&[48_000]), fmts: Fmt::S32.bit(), plugged: sure, fifo: 0 };
        let mut a = Acp { bus, rev, port: [port], run: None, doubt: None };
        // A che cosa servono i piedini del processore l'ha deciso il firmware.
        let on = a.on();
        let wired = match (rev, a.bus.read(0x1440, 4)) {
            (1, _) | (_, 4..=8) | (0x70.., 17..=20) => true,
            (_, 10..=14) => rev != 0x62,
            _ => false,
        };
        a.off();
        if !(on && wired) {
            return None;
        }
        a.wake();
        Some(a)
    }

    /// Il multiplatore degli orologi, dove c'è.
    fn mux(&self, v: u32) {
        match self.rev {
            1 => self.bus.write(0x1424, 4, v),
            0x60 | 0x62 | 0x6F => self.bus.write(0x102C, 4, v),
            _ => {}
        }
    }

    fn reset(&self) -> bool {
        let b = &*self.bus;
        b.write(RESET, 4, 1);
        let done = wait(b, 1000, |b| b.read(RESET, 4) & 0x1_0001 != 0);
        b.write(RESET, 4, 0);
        done && wait(b, 1000, |b| b.read(RESET, 4) == 0)
    }

    /// Il registro dell'alimentazione, col suo stato subito dopo: 0 acceso, 1 si sta accendendo.
    fn power(&self) -> usize {
        if self.rev == 1 { 0x141C } else { 0x1024 }
    }

    fn on(&self) -> bool {
        let (b, power) = (&*self.bus, self.power());
        let now = b.read(power + 4, 4);
        if now != 0 && now & 3 != 1 {
            b.write(power, 4, !0);
        }
        if !wait(b, 1000, |b| b.read(power + 4, 4) == 0) {
            return false;
        }
        b.write(CONTROL, 4, 1);
        if !self.reset() {
            return false;
        }
        if self.rev >= 0x70 {
            b.write(DOZE, 4, 0);
        }
        self.mux(3);
        true
    }

    /// Spegne; vero se il blocco ha risposto, e allora non scrive più in RAM.
    fn off(&self) -> bool {
        if !self.reset() {
            return false;
        }
        self.mux(0);
        let (r, v) = if self.rev >= 0x70 { (DOZE, 1) } else { (CONTROL, 0) };
        self.bus.write(r, 4, v);
        true
    }

    fn start(&mut self) -> Result<(), Error> {
        if !self.on() {
            return Err(Error::Lost);
        }
        let Some(m) = self.bus.dma(RING) else {
            self.off();
            return Err(Error::NoSpace);
        };
        let b = &*self.bus;
        let put = |r, v| b.write(r, 4, v);
        put(ATU_BASE, if self.rev == 1 { 0x0205_0000 } else { 0x0380_0000 } | 1 << 31);
        put(ATU_SIZE, 2); // pagine da 4 KB
        for i in 0..RING / PAGE {
            let at = m.bus + (i * PAGE) as u64;
            put(TABLE + 8 * i, at as u32);
            put(TABLE + 8 * i + 4, (at >> 32) as u32 | 1 << 31);
        }
        put(CHANNELS, 0); // due
        put(DECIMATE, 2); // 48 kHz
        put(CLOCK, 7);
        put(MISC, b.read(MISC, 4) | 0x18); // il guadagno più alto
        put(RING_AT, 0x0400_0000);
        put(RING_LEN, RING as u32);
        put(PERIOD, RING as u32 / 4);
        put(ATU_GO, 1);
        // Il conto dei byte va avanti da una volta all'altra, l'anello riparte da capo.
        self.run = Some((m, Lap::default(), b.read(COUNT, 4)));
        put(MIC_ON, 1);
        put(DMA_ON, 1);
        if !wait(b, 10_000, |b| b.read(DMA_ON, 4) & 2 != 0) {
            self.stop();
            return Err(Error::Lost);
        }
        Ok(())
    }

    fn stop(&mut self) {
        let Some((m, ..)) = self.run.take() else { return };
        let b = &*self.bus;
        // Dopo S3 è spento: non c'è niente da fermare.
        let mut quiet = b.read(self.power() + 4, 4) != 0;
        if !quiet {
            b.write(DMA_ON, 4, 0);
            quiet = wait(b, 10_000, |b| b.read(DMA_ON, 4) & 2 == 0);
            b.write(MIC_ON, 4, 0);
            b.write(FLUSH, 4, 1);
            quiet |= self.off();
        }
        // Se non risponde a niente quella memoria resta sua: potrebbe ancora scriverci.
        if quiet {
            self.bus.free(m);
        }
    }

    /// Nell'anello c'è un suono, che sale e scende, in almeno un canale.
    fn heard(&self) -> bool {
        let Some((m, ..)) = &self.run else { return false };
        (0..2).any(|ch| {
            let v = |i: usize| m.get(8 * i + 4 * ch) as i32 as i64;
            let turns = (2..RING / 8).filter(|&i| (v(i) - v(i - 1)) * (v(i - 1) - v(i - 2)) < 0).count();
            turns > 8
        })
    }
}

impl Card for Acp {
    fn name(&self) -> &str {
        "Microfoni AMD"
    }

    fn ports(&self) -> &[Port] {
        &self.port
    }

    fn open(&mut self, port: usize, _: Config) -> Result<(), Error> {
        if port != 0 || !self.port[0].plugged || self.run.is_some() {
            return Err(Error::Unsupported);
        }
        self.start()
    }

    fn close(&mut self, _: usize) {
        self.stop();
    }

    fn ring(&mut self, _: usize) -> &mut [u8] {
        self.run.as_mut().map_or(&mut [], |r| &mut r.0.bytes()[..RING])
    }

    fn pos(&mut self, _: usize) -> Result<u64, Error> {
        let (_, lap, from) = self.run.as_mut().ok_or(Error::Unsupported)?;
        let now = self.bus.read(COUNT, 4).wrapping_sub(*from);
        Ok(lap.go(now as usize % RING, RING) / 8)
    }

    fn raw_mic(&self, _: usize) -> bool {
        true
    }

    /// Chi non aveva sentito niente riprova: i microfoni potevano essere chiusi col loro tasto.
    fn wake(&mut self) {
        if !self.port[0].plugged {
            self.stop();
            self.doubt = self.start().is_ok().then(|| self.bus.now_us() + LISTEN_US);
        }
    }

    fn poll(&mut self) -> bool {
        if self.doubt.is_none_or(|t| self.bus.now_us() < t) {
            return false;
        }
        self.doubt = None;
        self.port[0].plugged = self.heard();
        self.stop();
        self.port[0].plugged
    }
}
