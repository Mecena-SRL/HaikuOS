//! Audio della chiamata: musica a zero in chiamata, voce sul proprio canale, ripristino al riaggancio.
//! Confronti con un mixer di riferimento: stessi campioni, stesso risultato.

use haiku_alloc_sim::audio::Mixer;
use haiku_alloc_sim::call_audio::{CallAudio, CallAudioError, CallState};

const VOICE: usize = 0;
const MEDIA: usize = 1;
const MUSIC: [i16; 8] = [1000; 8];
const VOX: [i16; 8] = [500; 8];

fn mixer() -> Mixer {
    Mixer::new(2, 64).unwrap()
}

/// Riferimento: un solo canale con i campioni dati, al volume dato.
fn only(ch: usize, samples: &[i16], volume: u8) -> Vec<i16> {
    let mut m = mixer();
    m.set_volume(ch, volume).unwrap();
    m.push(ch, samples).unwrap();
    m.mix(samples.len())
}

#[test]
fn squillo_non_tocca_la_musica() {
    let (mut m, mut c) = (mixer(), CallAudio::new(VOICE, MEDIA));
    c.ring().unwrap();
    assert_eq!(c.state(), CallState::Ringing);
    m.push(MEDIA, &MUSIC).unwrap();
    assert_eq!(m.mix(8), only(MEDIA, &MUSIC, 255));
}

#[test]
fn risposta_muta_la_musica_e_lascia_passare_la_voce() {
    let (mut m, mut c) = (mixer(), CallAudio::new(VOICE, MEDIA));
    c.ring().unwrap();
    c.answer(&mut m).unwrap();
    assert_eq!(c.state(), CallState::InCall);
    m.push(MEDIA, &MUSIC).unwrap();
    c.voice(&mut m, &VOX).unwrap();
    assert_eq!(m.mix(8), only(VOICE, &VOX, 255));
}

#[test]
fn riaggancio_ripristina_il_volume_della_musica() {
    let (mut m, mut c) = (mixer(), CallAudio::new(VOICE, MEDIA));
    c.set_media_volume(&mut m, 100).unwrap();
    c.ring().unwrap();
    c.answer(&mut m).unwrap();
    // Cambiare il volume in chiamata non lo riporta su subito.
    c.set_media_volume(&mut m, 40).unwrap();
    c.hangup(&mut m).unwrap();
    assert_eq!(c.state(), CallState::Idle);
    m.push(MEDIA, &MUSIC).unwrap();
    assert_eq!(m.mix(8), only(MEDIA, &MUSIC, 40));
}

#[test]
fn transizioni_non_valide_e_voce_fuori_chiamata() {
    let (mut m, mut c) = (mixer(), CallAudio::new(VOICE, MEDIA));
    assert_eq!(c.answer(&mut m), Err(CallAudioError::Transition));
    assert_eq!(c.voice(&mut m, &VOX), Err(CallAudioError::Transition));
    assert_eq!(c.hangup(&mut m), Err(CallAudioError::Transition));
    c.ring().unwrap();
    assert_eq!(c.ring(), Err(CallAudioError::Transition));
    // Squillo rifiutato: torna a riposo senza passare per la chiamata.
    c.hangup(&mut m).unwrap();
    assert_eq!(c.state(), CallState::Idle);
}
