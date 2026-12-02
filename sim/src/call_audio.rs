//! Audio della chiamata sul mixer: la voce ha un canale proprio e la musica si abbassa a zero
//! durante la chiamata. Stati: squillo, in chiamata, chiuso. Nessun hardware reale.
//! Usa `audio::Mixer`; il modem fornisce i campioni (vedi `radio.rs`). Regole: docs/telefono-radio-sim.md.

use crate::audio::{AudioError, Mixer};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallState {
    Idle,
    Ringing,
    InCall,
}

#[derive(Debug, PartialEq, Eq)]
pub enum CallAudioError {
    /// Operazione non valida nello stato attuale.
    Transition,
    Audio(AudioError),
}

impl From<AudioError> for CallAudioError {
    fn from(e: AudioError) -> Self {
        CallAudioError::Audio(e)
    }
}

pub struct CallAudio {
    voice: usize,
    media: usize,
    state: CallState,
    /// Volume della musica fuori chiamata. Ripristinato alla fine della chiamata.
    media_volume: u8,
}

impl CallAudio {
    /// `voice` e `media` sono indici di canale nel mixer.
    pub fn new(voice: usize, media: usize) -> Self {
        CallAudio { voice, media, state: CallState::Idle, media_volume: 255 }
    }

    pub fn state(&self) -> CallState {
        self.state
    }

    /// Imposta il volume della musica. Durante la chiamata resta zero fino alla fine.
    pub fn set_media_volume(&mut self, m: &mut Mixer, v: u8) -> Result<(), CallAudioError> {
        self.media_volume = v;
        if self.state != CallState::InCall {
            m.set_volume(self.media, v)?;
        }
        Ok(())
    }

    /// Squillo in arrivo. Non tocca la musica.
    pub fn ring(&mut self) -> Result<(), CallAudioError> {
        if self.state != CallState::Idle {
            return Err(CallAudioError::Transition);
        }
        self.state = CallState::Ringing;
        Ok(())
    }

    /// Risposta: la musica va a zero e il canale voce è pulito.
    pub fn answer(&mut self, m: &mut Mixer) -> Result<(), CallAudioError> {
        if self.state != CallState::Ringing {
            return Err(CallAudioError::Transition);
        }
        m.flush(self.voice)?;
        m.set_volume(self.media, 0)?;
        self.state = CallState::InCall;
        Ok(())
    }

    /// Campioni della voce, solo in chiamata.
    pub fn voice(&mut self, m: &mut Mixer, samples: &[i16]) -> Result<(), CallAudioError> {
        if self.state != CallState::InCall {
            return Err(CallAudioError::Transition);
        }
        m.push(self.voice, samples)?;
        Ok(())
    }

    /// Fine chiamata o squillo rifiutato: la voce si svuota, la musica torna al suo volume.
    pub fn hangup(&mut self, m: &mut Mixer) -> Result<(), CallAudioError> {
        if self.state == CallState::Idle {
            return Err(CallAudioError::Transition);
        }
        m.flush(self.voice)?;
        m.set_volume(self.media, self.media_volume)?;
        self.state = CallState::Idle;
        Ok(())
    }
}
