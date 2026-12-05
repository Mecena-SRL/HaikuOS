//! Confine applicativo dell'SDK media HaikuOS. Il kernel non dipende da questa
//! crate. Prisma possiede codec e contenitori; qui si pianificano operazioni
//! sui contenuti decodificati. Rappresentazione Prisma 0xAARRGGBB preservata
//! senza repack perché il resize nearest copia parole di 32 bit opache.
#![no_std]
extern crate alloc;

pub mod yuv10;
pub mod frame;
pub mod bayer;
pub mod exr;

use alloc::{vec, vec::Vec};

use haiku_fusion::resize::{FrameSize, Options, Profile, Resize, ResizeError, Stripe};
use haiku_fusion::{Grant, MAX_DEV};

pub use prisma::{audio, container, image, probe, video, Image, Pcm};
pub use haiku_gpu::{rgba32, rgba32_hybrid};

pub const CPU: usize = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceError {
    Unsupported,
    DeviceLost,
    InvalidResponse,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Codec(prisma::Error),
    NoFrame,
    Resize(ResizeError),
    Device { id: usize, cause: DeviceError },
}

impl From<prisma::Error> for Error {
    fn from(e: prisma::Error) -> Self { Self::Codec(e) }
}

impl From<ResizeError> for Error {
    fn from(e: ResizeError) -> Self { Self::Resize(e) }
}

/// Il backend accoda la fascia con input copiato/importato presso di sé;
/// `submit` non trattiene riferimenti Rust a `source`. Il ticket è consumato
/// da `finish` esattamente una volta. `finish` verifica il completamento prima
/// di copiare pixel nel buffer di destinazione. Dopo un errore il dispositivo
/// non deve riusare i suoi buffer ancora raggiungibili dal DMA.
pub trait ResizeBackend {
    fn submit(&mut self, resize: Resize, source: &[u32], rows: Stripe) -> Result<u64, DeviceError>;
    fn finish(&mut self, ticket: u64, output: &mut [u32]) -> Result<(), DeviceError>;
}

pub struct Device<'a> {
    /// Profilo fidato del servizio/driver, non proveniente dal file media.
    pub profile: Profile,
    pub backend: &'a mut dyn ResizeBackend,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub cpu_rows: u16,
    pub gpu_rows: u16,
    pub fallback_rows: u16,
    pub completed_devices: u8,
}

#[derive(Clone, Copy)]
struct Pending {
    stripe: Stripe,
    backend_index: usize,
    ticket: u64,
}

fn size(img: &Image) -> Result<FrameSize, Error> {
    let bad = |_| ResizeError::Dimensions;
    let s = FrameSize::new(u16::try_from(img.w).map_err(bad)?, u16::try_from(img.h).map_err(bad)?)?;
    if img.px.len() != s.pixels() { return Err(ResizeError::BufferSize.into()); }
    Ok(s)
}

fn stripe_slice(out: &mut [u32], width: u16, stripe: Stripe) -> &mut [u32] {
    let w = usize::from(width);
    &mut out[usize::from(stripe.from_row) * w..usize::from(stripe.to_row) * w]
}

/// Esegue un'immagine già decodificata. Accoda tutte le GPU prima di elaborare
/// le fasce CPU, poi ritira i ticket. Il piano descrive parallelismo possibile:
/// ciascun backend deve effettivamente accodare lavoro asincrono.
pub fn resize_image(
    source: &Image,
    destination: FrameSize,
    cpu: Profile,
    devices: &mut [Device<'_>],
    grant: Grant,
    options: Options,
) -> Result<(Image, Report), Error> {
    if cpu.id != CPU || devices.len() >= MAX_DEV || devices.iter().any(|d| d.profile.id == CPU) {
        return Err(ResizeError::Profile.into());
    }
    let resize = Resize { src: size(source)?, dst: destination };
    let mut profiles = [cpu; MAX_DEV];
    for (i, d) in devices.iter().enumerate() { profiles[i + 1] = d.profile; }
    let plan = resize.plan(&profiles[..devices.len() + 1], grant, options)?;
    let mut out = vec![0u32; destination.pixels()];
    let mut report = Report::default();
    let mut pending = [None; MAX_DEV];
    let mut retry = [None; MAX_DEV];
    let mut failure = None;
    // Un ripiego non deve oltrepassare un permesso né cambiare un budget.
    // Con scadenza/energia fissate si segnala il guasto invece di cambiare piano.
    let can_fallback = grant.devices & 1 != 0
        && cpu.measure.power_mw <= grant.power_cap_mw
        && options.deadline_ns.is_none()
        && options.energy_cap_uj == 0;
    for (i, &stripe) in plan.stripes().iter().enumerate() {
        if stripe.device == CPU { continue; }
        let idx = devices.iter().position(|d| d.profile.id == stripe.device).unwrap();
        match devices[idx].backend.submit(resize, &source.px, stripe) {
            Ok(ticket) => pending[i] = Some(Pending { stripe, backend_index: idx, ticket }),
            Err(_) if can_fallback => { retry[i] = Some(stripe); }
            Err(cause) => { failure.get_or_insert(Error::Device { id: stripe.device, cause }); }
        }
    }

    for &stripe in plan.stripes().iter().filter(|s| s.device == CPU) {
        if failure.is_none() {
            if let Err(e) = resize.cpu(&source.px, stripe_slice(&mut out, destination.width(), stripe), stripe.from_row, stripe.to_row) {
                failure.get_or_insert(e.into());
            } else {
                report.cpu_rows += stripe.to_row - stripe.from_row;
                report.completed_devices |= 1;
            }
        }
    }

    // Anche in errore si consumano tutti i ticket accettati.
    for (i, slot) in pending.into_iter().enumerate() {
        let Some(p) = slot else { continue };
        let stripe = p.stripe;
        match devices[p.backend_index].backend.finish(p.ticket, stripe_slice(&mut out, destination.width(), stripe)) {
            Ok(()) => {
                report.gpu_rows += stripe.to_row - stripe.from_row;
                report.completed_devices |= 1 << stripe.device;
            }
            Err(_) if can_fallback => retry[i] = Some(stripe),
            Err(cause) => { failure.get_or_insert(Error::Device { id: stripe.device, cause }); }
        }
    }
    if let Some(e) = failure { return Err(e); }

    for stripe in retry.into_iter().flatten() {
        resize.cpu(&source.px, stripe_slice(&mut out, destination.width(), stripe), stripe.from_row, stripe.to_row)?;
        report.cpu_rows += stripe.to_row - stripe.from_row;
        report.fallback_rows += stripe.to_row - stripe.from_row;
        report.completed_devices |= 1;
    }
    Ok((Image { w: u32::from(destination.width()), h: u32::from(destination.height()), px: out }, report))
}

/// Primo fotogramma delle immagini animate; per l'animazione completa usare
/// `image::decode_frames`. Lavoro CPU per codec, backend selezionati per il resize.
pub fn transcode_image(
    input: &[u8], destination: FrameSize, output: image::Format, quality: u8,
    cpu: Profile, devices: &mut [Device<'_>], grant: Grant, options: Options,
) -> Result<(Vec<u8>, Report), Error> {
    let (image, report) = resize_image(&image::decode(input)?, destination, cpu, devices, grant, options)?;
    Ok((image::encode(&image, output, quality.min(100))?, report))
}

/// Estrae e ridimensiona un fotogramma attraverso il lettore Prisma condiviso.
pub fn video_frame(
    movie: &mut video::Movie, timestamp_ms: u64, destination: FrameSize,
    cpu: Profile, devices: &mut [Device<'_>], grant: Grant, options: Options,
) -> Result<(Image, Report), Error> {
    resize_image(movie.frame(timestamp_ms).ok_or(Error::NoFrame)?, destination, cpu, devices, grant, options)
}

/// Audio resta un percorso CPU e non attraversa la GPU per fingere accelerazione.
pub fn transcode_audio(input: &[u8], output: audio::Format) -> Result<Vec<u8>, Error> {
    Ok(audio::encode(&audio::decode(input)?, output)?)
}

/// Export video-only nel formato nativo HKV1 di Prisma. Il chiamante
/// sceglie i timestamp nella sorgente; l'uscita è a frame rate costante.
/// Non scrive H.264, audio o un MP4 che sembri interoperabile.
pub fn export_hkv(
    movie: &mut video::Movie, timestamps_ms: &[u64], destination: FrameSize,
    fps: (u32, u32), quality: u8, cpu: Profile, devices: &mut [Device<'_>],
    grant: Grant, options: Options,
) -> Result<Vec<u8>, Error> {
    if timestamps_ms.is_empty() || u32::try_from(timestamps_ms.len()).is_err() || fps.0 == 0 || fps.1 == 0 {
        return Err(prisma::Error::Format.into());
    }
    let mut enc = video::HkvEncoder::new(quality);
    let mut packets = Vec::new();
    for &ts in timestamps_ms {
        let (rgb, _) = video_frame(movie, ts, destination, cpu, devices, grant, options)?;
        let yuv = video::Frame::from_image(&rgb, video::Colors { matrix: video::Matrix::Bt709, full: false });
        let packet = enc.encode(&yuv)?;
        if u32::try_from(packet.len()).is_err() { return Err(prisma::Error::Unsupported.into()); }
        packets.push(packet);
    }
    Ok(video::hkv::mux(destination.width(), destination.height(), fps, &packets))
}
