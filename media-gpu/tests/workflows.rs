use haiku_fusion::resize::{FrameSize, Options, Profile, Resize, Stripe, Traffic};
use haiku_fusion::{Grant, Measure};
use haiku_gpu::{cpu, resize as shader};
use haiku_media::{audio, image, resize_image, transcode_audio, transcode_image, video, video_frame,
    Device, DeviceError, Error, Image, Pcm, ResizeBackend};

fn profile(id: usize, ns: u64) -> Profile {
    Profile {
        id,
        measure: Measure { ps_per_unit: ns * 1000, launch_ns: 150, link_mb_s: 0,
            local_gb_s: 1, power_mw: 100 },
        copy_engine: false, traffic: Traffic { fixed_bytes: 0, bytes_per_row: 0 }, queued_ns: 0,
    }
}

fn src() -> Image {
    Image { w: 13, h: 9, px: (0..117u32).map(|i| i.wrapping_mul(0x879a_54cf)).collect() }
}

#[derive(Default)]
struct ReferenceShader {
    pending: Vec<u32>,
    queued: bool,
    failed_submit: bool,
    failed_finish: bool,
    completed: u32,
}

impl ResizeBackend for ReferenceShader {
    fn submit(&mut self, r: Resize, source: &[u32], s: Stripe) -> Result<u64, DeviceError> {
        if self.failed_submit { return Err(DeviceError::DeviceLost); }
        assert!(!self.queued);
        self.queued = true;
        let d = shader::Dispatch::new(r.src.width(), r.src.height(), r.dst.width(), r.dst.height(), s.from_row, s.to_row).unwrap();
        let mut input = source.to_vec();
        self.pending = vec![0; d.pixels() as usize];
        cpu::run(&shader::program(), d.params(), &mut [&mut input, &mut self.pending], d.pixels())
            .map_err(|_| DeviceError::InvalidResponse)?;
        Ok(42)
    }

    fn finish(&mut self, token: u64, output: &mut [u32]) -> Result<(), DeviceError> {
        assert!(self.queued);
        self.queued = false;
        assert_eq!(token, 42);
        self.completed += 1;
        if self.failed_finish {
            output.fill(0xdead_beef); // un ripiego deve riscrivere anche i dati parziali
            return Err(DeviceError::InvalidResponse);
        }
        output.copy_from_slice(&self.pending);
        Ok(())
    }
}

#[test]
fn png_decode_multi_device_resize_qoi_encode_preserva_argb() {
    let source = src();
    let png = image::encode(&source, image::Format::Png, 60).unwrap();
    let dest = FrameSize::new(17, 7).unwrap();
    let options = Options::default();
    let grant = Grant::all(1000);
    let native = resize_image(&source, dest, profile(0, 100_000), &mut [], grant, options).unwrap().0;
    let mut shim = ReferenceShader::default();
    let (qoi, report) = transcode_image(&png, dest, image::Format::Qoi, 100, profile(0, 100_000),
        &mut [Device { profile: profile(1, 100_000), backend: &mut shim }], grant, options).unwrap();
    assert_eq!(image::decode(&qoi).unwrap(), native);
    assert!(report.cpu_rows > 0 && report.gpu_rows > 0);
    assert_eq!(report.completed_devices, 0b11);
    assert_eq!(report.cpu_rows + report.gpu_rows, 7);
    assert_eq!(shim.completed, 1);
}

#[test]
fn guasto_gpu_cpu_riscrive_la_fascia_e_non_pubblica_pixel_parziali() {
    let source = src();
    let dest = FrameSize::new(17, 7).unwrap();
    let o = Options::default();
    let g = Grant::all(1000);
    let mut shim = ReferenceShader { failed_finish: true, ..Default::default() };
    let (actual, report) = resize_image(&source, dest, profile(0, 100_000),
        &mut [Device { profile: profile(1, 100_000), backend: &mut shim }], g, o).unwrap();
    assert_eq!(actual, resize_image(&source, dest, profile(0, 100_000), &mut [], g, o).unwrap().0);
    assert!(report.fallback_rows > 0);
    assert_eq!(report.cpu_rows, 7);
    assert_eq!(report.gpu_rows, 0);
}

#[test]
fn se_cpu_non_autorizzata_si_svuotano_i_ticket_senza_ripiego() {
    let source = src();
    let dest = FrameSize::new(17, 7).unwrap();
    let mut first = ReferenceShader::default();
    let mut lost = ReferenceShader { failed_submit: true, ..Default::default() };
    let result = resize_image(&source, dest, profile(0, 100_000), &mut [
        Device { profile: profile(1, 100_000), backend: &mut first },
        Device { profile: profile(2, 100_000), backend: &mut lost },
    ], Grant { devices: 0b110, power_cap_mw: 1000 }, Options::default());
    assert_eq!(result, Err(Error::Device { id: 2, cause: DeviceError::DeviceLost }));
    assert_eq!(first.completed, 1);
    assert!(!first.queued);
}

#[test]
fn mjpeg_avi_prisma_al_buffer_anteprima() {
    let input = include_bytes!("../../prisma/tests/data/ct_mjpeg_pcm.avi");
    let mut movie = video::Movie::open(input).unwrap();
    let (preview, report) = video_frame(&mut movie, 0, FrameSize::new(17, 11).unwrap(),
        profile(0, 30_000), &mut [], Grant::all(1000), Options::default()).unwrap();
    assert_eq!((preview.w, preview.h, preview.px.len()), (17, 11, 187));
    assert_ne!(preview.px[0], preview.px[100]);
    assert_eq!(report.cpu_rows, 11);
    assert_eq!(report.gpu_rows, 0);
}

#[test]
fn audio_wav_flac_e_rifiuto_encoder_assente() {
    let pcm = Pcm { rate: 48000, channels: 2, data: vec![0, -32768, 32767, 1, -104, 0, 9, -9] };
    let wav = audio::encode(&pcm, audio::Format::Wav).unwrap();
    let flac = transcode_audio(&wav, audio::Format::Flac).unwrap();
    let back = audio::decode(&flac).unwrap();
    assert_eq!(back, pcm);
    assert_eq!(transcode_audio(&wav, audio::Format::Mp3), Err(Error::Codec(prisma::Error::Unsupported)));
}

#[test]
fn due_backend_lavorano_su_fasce_distinte_senza_cpu() {
    let source = src();
    let dest = FrameSize::new(17, 7).unwrap();
    let mut a = ReferenceShader::default();
    let mut b = ReferenceShader::default();
    let (actual, report) = resize_image(&source, dest, profile(0, 100_000), &mut [
        Device { profile: profile(1, 100_000), backend: &mut a },
        Device { profile: profile(2, 100_000), backend: &mut b },
    ], Grant { devices: 0b110, power_cap_mw: 1000 }, Options::default()).unwrap();
    let (reference, _) = resize_image(&source, dest, profile(0, 100_000), &mut [],
        Grant::all(1000), Options::default()).unwrap();
    assert_eq!(actual, reference);
    assert_eq!(report.completed_devices, 0b110);
    assert_eq!((report.cpu_rows, report.gpu_rows), (0, 7));
    assert_eq!((a.completed, b.completed), (1, 1));
}

#[test]
fn mjpeg_resize_hkv_encode_e_rilettura_video() {
    let mut movie = video::Movie::open(include_bytes!("../../prisma/tests/data/ct_mjpeg_pcm.avi")).unwrap();
    let hkv = haiku_media::export_hkv(&mut movie, &[0, 80], FrameSize::new(32, 24).unwrap(),
        (25, 1), 80, profile(0, 100_000), &mut [], Grant::all(1000), Options::default()).unwrap();
    let raw = video::hkv::demux(&hkv).unwrap();
    assert_eq!((raw.w, raw.h, raw.fps, raw.packets.len()), (32, 24, (25, 1), 2));
    let mut decoder = video::HkvDecoder::new();
    for packet in raw.packets {
        let back = decoder.decode(packet).unwrap();
        assert_eq!((back.w, back.h, back.y.len()), (32, 24, 768));
    }
}

#[test]
fn h264_a_colori_pieni_riconosciuto_senza_immagini() {
    let file = include_bytes!("../../prisma/tests/data/ct_h264_aac.mp4");
    let parsed = haiku_media::container::demux(file).unwrap();
    assert!(parsed.tracks.iter().any(|t| t.codec == haiku_media::container::Codec::H264));
    // Profilo 4:4:4: il decoder di sistema legge solo il 4:2:0, e non mostra un'immagine sbagliata.
    assert!(video::Movie::open(file).unwrap().frame(0).is_none());
}
