//! Registro dei codec di sistema: l'unico posto che dice quali codec HaikuOS sa decodificare
//! e con quale decoder. Le app non scelgono mai un decoder da sole: aprono un filmato
//! (`video::Movie`) o il suo suono (`audio::Stream::open`) e prisma sceglie qui.
//! Un decoder nuovo si aggiunge a `DECODERS` e tutte le app (Proiettore, Musica, Moviola,
//! Kairos…) lo usano subito, senza toccare il loro codice.
use crate::container::{Codec, Track};
use crate::video::Frame;
use crate::{audio, Result};
use alloc::{boxed::Box, vec::Vec};

/// Decoder di una traccia video: un pacchetto in ordine di decodifica, un fotogramma in uscita.
/// L'ordine di visualizzazione lo rimette `video::Movie` dai tempi dei pacchetti.
pub trait VideoDecoder {
    /// Decodifica un pacchetto; `None` se non produce un'immagine da mostrare.
    fn decode(&mut self, p: &[u8]) -> Result<Option<Frame>>;
    /// Decodifica solo per aggiornare i riferimenti (nessuna immagine richiesta).
    fn skip(&mut self, p: &[u8]) {
        let _ = self.decode(p);
    }
    /// Dopo un salto: si riparte da un fotogramma chiave.
    fn reset(&mut self) {}
}

/// Decoder di una traccia audio: un pacchetto in entrata, campioni interlacciati a 32 bit (Q31).
pub trait AudioDecoder {
    fn rate(&self) -> u32;
    fn channels(&self) -> u16;
    /// Fotogrammi (campioni per canale) che un pacchetto contiene.
    fn samples(&self, p: &[u8]) -> usize;
    /// Fotogrammi d'avvio in testa alla traccia, che non si ascoltano; 0 se li dicono i tempi dei pacchetti.
    fn delay(&self) -> usize {
        0
    }
    /// Dopo un salto: quanti fotogrammi prima del punto si riparte, e quanti pacchetti in più, che non danno suono.
    fn warm(&self) -> (usize, usize) {
        (0, 0)
    }
    /// Accoda i campioni di un pacchetto.
    fn decode(&mut self, p: &[u8], out: &mut Vec<i32>) -> Result<()>;
    /// Dopo un salto: si riparte senza la coda del pacchetto precedente.
    fn reset(&mut self) {}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Video,
    Audio,
}

/// Come si ottiene il decoder di un codec.
#[derive(Clone, Copy)]
pub enum Make {
    /// Già dentro `video::Decoder` / `audio::decode`.
    Builtin,
    Video(fn(&Track) -> Result<Box<dyn VideoDecoder>>),
    Audio(fn(&Track) -> Result<Box<dyn AudioDecoder>>),
}

/// Un codec decodificabile.
pub struct Entry {
    pub codec: Codec,
    pub name: &'static str,
    pub kind: Kind,
    /// Cosa è coperto e cosa no, in una riga per l'utente.
    pub scope: &'static str,
    pub make: Make,
}

type Sound = Result<Box<dyn AudioDecoder>>;

fn aac(t: &Track) -> Sound {
    Ok(Box::new(audio::aac::AacDecoder::new(&t.codec_private)?))
}

fn alac(t: &Track) -> Sound {
    Ok(Box::new(audio::alac::AlacDecoder::new(&t.codec_private)?))
}

fn ac3(t: &Track) -> Sound {
    Ok(Box::new(audio::ac3::Ac3Decoder::new(&t.codec_private)?))
}

fn opus(t: &Track) -> Sound {
    Ok(Box::new(audio::opus::OpusDecoder::of(t)?))
}

fn vorbis(t: &Track) -> Sound {
    Ok(Box::new(audio::vorbis::VorbisPackets::new(&t.codec_private, t.free)?))
}

/// I decoder di sistema.
pub static DECODERS: &[Entry] = &[
    Entry { codec: Codec::H264, name: "H.264", kind: Kind::Video, scope: "Baseline/Main/High 8 bit 4:2:0 progressivo (CAVLC, CABAC, B-frame), su più processori", make: Make::Video(crate::video::h264::make) },
    Entry { codec: Codec::H265, name: "H.265", kind: Kind::Video, scope: "Main 8 bit 4:2:0 (CABAC, I/P/B, tile, WPP, SAO, deblocking)", make: Make::Video(crate::video::h265::make) },
    Entry { codec: Codec::Prores, name: "ProRes", kind: Kind::Video, scope: "422 e 4444, anche interlacciato; esce a 8 bit 4:2:0, senza alfa", make: Make::Video(crate::video::prores::make) },
    Entry { codec: Codec::Vp9, name: "VP9", kind: Kind::Video, scope: "profilo 0 (8 bit 4:2:0), su più processori", make: Make::Builtin },
    Entry { codec: Codec::Av1, name: "AV1", kind: Kind::Video, scope: "profili 0, 1 e 2 (8, 10 e 12 bit), con grana di pellicola e superrisoluzione", make: Make::Video(crate::video::av1::make) },
    Entry { codec: Codec::Vp8, name: "VP8", kind: Kind::Video, scope: "completo", make: Make::Builtin },
    Entry { codec: Codec::Hkv, name: "HKV", kind: Kind::Video, scope: "il formato di HaikuOS", make: Make::Builtin },
    Entry { codec: Codec::Mjpeg, name: "Motion-JPEG", kind: Kind::Video, scope: "completo", make: Make::Builtin },
    Entry { codec: Codec::Png, name: "PNG", kind: Kind::Video, scope: "una immagine per pacchetto", make: Make::Builtin },
    Entry { codec: Codec::Raw, name: "Non compresso", kind: Kind::Video, scope: "I420", make: Make::Builtin },
    Entry { codec: Codec::Mp3, name: "MP3", kind: Kind::Audio, scope: "MPEG-1/2/2.5 strati I-III", make: Make::Builtin },
    Entry { codec: Codec::Mp2, name: "MP2", kind: Kind::Audio, scope: "completo", make: Make::Builtin },
    Entry { codec: Codec::Vorbis, name: "Vorbis", kind: Kind::Audio, scope: "completo", make: Make::Audio(vorbis) },
    Entry { codec: Codec::Flac, name: "FLAC", kind: Kind::Audio, scope: "completo", make: Make::Builtin },
    Entry { codec: Codec::Pcm, name: "PCM", kind: Kind::Audio, scope: "8-32 bit", make: Make::Builtin },
    Entry { codec: Codec::PcmBe, name: "PCM", kind: Kind::Audio, scope: "8-32 bit", make: Make::Builtin },
    Entry { codec: Codec::PcmF32, name: "PCM float", kind: Kind::Audio, scope: "32 bit", make: Make::Builtin },
    Entry { codec: Codec::Opus, name: "Opus", kind: Kind::Audio, scope: "CELT, SILK e ibrido, mono/stereo, 48 kHz con raccordo tra modalità e occultamento (niente multicanale)", make: Make::Audio(opus) },
    Entry { codec: Codec::Aac, name: "AAC", kind: Kind::Audio, scope: "LC fino a 7.1; senza SBR/PS (si sente il nucleo)", make: Make::Audio(aac) },
    Entry { codec: Codec::Ac3, name: "Dolby Digital", kind: Kind::Audio, scope: "completo, fino a 5.1", make: Make::Audio(ac3) },
    Entry { codec: Codec::Eac3, name: "Dolby Digital Plus", kind: Kind::Audio, scope: "fino a 7.1; di Atmos la base, senza gli oggetti", make: Make::Audio(ac3) },
    Entry { codec: Codec::Alac, name: "Apple Lossless", kind: Kind::Audio, scope: "completo, 16-32 bit fino a 7.1", make: Make::Audio(alac) },
];

/// Il decoder di un codec, se c'è.
pub fn find(c: Codec) -> Option<&'static Entry> {
    DECODERS.iter().find(|e| e.codec == c)
}

/// HaikuOS sa decodificare questo codec.
pub fn can_decode(c: Codec) -> bool {
    find(c).is_some()
}

/// Nome corrente di un codec, anche di quelli che non si decodificano.
pub fn name(c: Codec) -> &'static str {
    if let Some(e) = find(c) {
        return e.name;
    }
    match c {
        Codec::H264 => "H.264",
        Codec::H265 => "H.265",
        Codec::Mpeg4 => "MPEG-4",
        Codec::Mpeg2 => "MPEG-2",
        Codec::Theora => "Theora",
        _ => "sconosciuto",
    }
}

/// Decoder audio di una traccia con un decoder a pacchetti.
pub fn audio_decoder(t: &Track) -> Result<Box<dyn AudioDecoder>> {
    match find(t.codec).map(|e| e.make) {
        Some(Make::Audio(f)) => f(t),
        _ => Err(crate::Error::Unsupported),
    }
}

/// Decoder video di una traccia con un decoder a pacchetti.
pub fn video_decoder(t: &Track) -> Result<Box<dyn VideoDecoder>> {
    match find(t.codec).map(|e| e.make) {
        Some(Make::Video(f)) => f(t),
        _ => Err(crate::Error::Unsupported),
    }
}
