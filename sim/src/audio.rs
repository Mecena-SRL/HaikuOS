//! Microkernel audio nel simulatore: mixer a canali con buffer fissi.
//! Campioni i16, mix con saturazione, conteggio degli underrun. Nessun hardware reale.
//!
//! `mix_into` scrive in un buffer del chiamante: nessuna allocazione nel percorso audio.
//! Underrun: conta solo un canale che stava suonando (aveva dati) e resta senza campioni; un
//! canale inattivo e vuoto è silenzio, non un errore.
//! Regole: docs/resource-microkernels.md.

use crate::resource::{Arch, Error as QError, Kind, Manifest, Microkernel, Queue, Status};

/// Manifest generico: mixer a campioni, su tutte le architetture.
pub const AUDIO_MANIFEST: Manifest = Manifest {
    name: "audio-mixer-generic",
    kind: Kind::Audio,
    archs: &[Arch::Gba, Arch::Arm64, Arch::X86_64],
    required: false,
    bytes: 4 * 1024,
    queue_depth: 4,
    deps: &[],
};

pub const MAX_CHANNELS: usize = 4;

#[derive(Debug, PartialEq, Eq)]
pub struct Channel {
    /// Volume 0..=255. 255 = pieno.
    pub volume: u8,
    samples: Queue<i16, CHANNEL_MAX>,
    /// Il canale ha consegnato campioni nell'ultimo mix (sta suonando).
    playing: bool,
    underruns: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum AudioError {
    NoChannel,
    NoSlot,
    /// Buffer del canale pieno: il blocco intero viene rifiutato.
    Full,
    /// Mixer fermo: niente nuovi campioni.
    Stopped,
}

/// Campioni massimi per canale (capacità fissa della coda).
pub const CHANNEL_MAX: usize = 256;

pub struct Mixer {
    channels: Vec<Channel>,
    underruns: u32,
    /// Volume generale 0..=255, applicato dopo quello del canale.
    master: u8,
    running: bool,
}

impl Mixer {
    /// `depth`: campioni per canale. Nessuna allocazione dopo `new`.
    pub fn new(channels: usize, depth: usize) -> Result<Self, AudioError> {
        if channels == 0 || channels > MAX_CHANNELS || depth > CHANNEL_MAX {
            return Err(AudioError::NoSlot);
        }
        let channels = (0..channels)
            .map(|_| Channel { volume: 255, samples: Queue::new(depth), playing: false, underruns: 0 })
            .collect();
        Ok(Self { channels, underruns: 0, master: 255, running: true })
    }

    pub fn set_master(&mut self, volume: u8) {
        self.master = volume;
    }

    /// Ferma il mixer: nuovi campioni rifiutati; quelli in coda si possono ancora suonare.
    pub fn halt(&mut self) {
        self.running = false;
    }

    /// Underrun di un solo canale.
    pub fn channel_underruns(&self, ch: usize) -> Result<u32, AudioError> {
        Ok(self.channels.get(ch).ok_or(AudioError::NoChannel)?.underruns)
    }

    /// Svuota un canale (es. stop del brano) senza contarlo come underrun.
    pub fn flush(&mut self, ch: usize) -> Result<(), AudioError> {
        let c = self.channels.get_mut(ch).ok_or(AudioError::NoChannel)?;
        while c.samples.pop().is_some() {}
        c.playing = false;
        Ok(())
    }

    /// Accoda campioni: o entrano tutti, o nessuno.
    pub fn push(&mut self, ch: usize, samples: &[i16]) -> Result<(), AudioError> {
        if !self.running {
            return Err(AudioError::Stopped);
        }
        let c = self.channels.get_mut(ch).ok_or(AudioError::NoChannel)?;
        if samples.len() > c.samples.free() {
            return Err(AudioError::Full);
        }
        for &x in samples {
            c.samples.push(x).map_err(|_: QError| AudioError::Full)?;
        }
        Ok(())
    }

    /// Campioni liberi nel buffer del canale.
    pub fn free(&self, ch: usize) -> Result<usize, AudioError> {
        Ok(self.channels.get(ch).ok_or(AudioError::NoChannel)?.samples.free())
    }

    pub fn set_volume(&mut self, ch: usize, volume: u8) -> Result<(), AudioError> {
        self.channels.get_mut(ch).ok_or(AudioError::NoChannel)?.volume = volume;
        Ok(())
    }

    /// Mixa `frames` campioni in un vettore nuovo (comodo sull'host). Il kernel usa `mix_into`.
    pub fn mix(&mut self, frames: usize) -> Vec<i16> {
        let mut out = vec![0i16; frames];
        self.mix_into(&mut out);
        out
    }

    /// Mixa `out.len()` campioni nel buffer dato, sovrascrivendolo. Nessuna allocazione.
    pub fn mix_into(&mut self, out: &mut [i16]) {
        out.fill(0);
        let master = self.master as i32;
        for c in self.channels.iter_mut() {
            let had = !c.samples.is_empty();
            if (had || c.playing) && c.samples.len() < out.len() {
                c.underruns += 1;
                self.underruns += 1;
            }
            c.playing = had;
            for o in out.iter_mut() {
                let Some(s) = c.samples.pop() else { break };
                let scaled = (s as i32 * c.volume as i32 / 255) * master / 255;
                *o = (*o as i32 + scaled).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
            }
        }
    }

    pub fn underruns(&self) -> u32 {
        self.underruns
    }
}

impl Microkernel for Mixer {
    fn manifest(&self) -> Manifest {
        AUDIO_MANIFEST
    }
    fn status(&self) -> Status {
        if self.running { Status::Ready } else { Status::Stopped }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canale_inattivo_non_conta_underrun() {
        let mut m = Mixer::new(2, 16).unwrap();
        m.push(0, &[1; 4]).unwrap();
        assert_eq!(m.mix(4), vec![1; 4]);
        assert_eq!(m.underruns(), 0); // il canale 1 non ha mai suonato
        // il canale 0 stava suonando e ora è vuoto: questo è un underrun vero
        m.mix(4);
        assert_eq!(m.channel_underruns(0), Ok(1));
        assert_eq!(m.channel_underruns(1), Ok(0));
        // dopo un mix vuoto il canale non suona più: niente underrun ripetuti
        m.mix(4);
        assert_eq!(m.underruns(), 1);
    }

    #[test]
    fn flush_ferma_senza_underrun() {
        let mut m = Mixer::new(1, 16).unwrap();
        m.push(0, &[3; 8]).unwrap();
        m.mix(4);
        m.flush(0).unwrap();
        m.mix(4);
        assert_eq!(m.underruns(), 0);
    }

    #[test]
    fn mix_into_sovrascrive_e_applica_il_master() {
        let mut m = Mixer::new(1, 16).unwrap();
        m.set_master(127);
        m.push(0, &[200, 200]).unwrap();
        let mut buf = [999i16; 2];
        m.mix_into(&mut buf);
        assert_eq!(buf, [99, 99]); // 200 * 127 / 255
    }

    #[test]
    fn fermo_rifiuta_nuovi_campioni() {
        let mut m = Mixer::new(1, 4).unwrap();
        m.halt();
        assert_eq!(m.push(0, &[1]), Err(AudioError::Stopped));
        assert_eq!(m.status(), Status::Stopped);
    }
}
