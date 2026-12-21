use haiku_fusion::resize::{FrameSize, Options, Profile, Resize, ResizeError, Traffic};
use haiku_fusion::{Grant, Measure, PlanError};
use haiku_gpu::{cpu, resize as shader, tgsi};

fn resize(sw: u16, sh: u16, dw: u16, dh: u16) -> Resize {
    Resize { src: FrameSize::new(sw, sh).unwrap(), dst: FrameSize::new(dw, dh).unwrap() }
}

fn profile(id: usize, ps: u64, fixed_bytes: u64) -> Profile {
    Profile {
        id,
        measure: Measure {
            ps_per_unit: ps,
            launch_ns: 200,
            link_mb_s: 500,
            local_gb_s: 2,
            power_mw: 100,
        },
        copy_engine: false,
        traffic: Traffic { fixed_bytes, bytes_per_row: 0 },
        queued_ns: 0,
    }
}

#[test]
fn dati_locali_e_coda_cambiano_la_scelta() {
    let r = resize(3840, 2160, 1920, 1080);
    let cpu = profile(0, 250_000, 0);
    let mut gpu = profile(1, 25_000, 3840 * 2160 * 4);
    let grant = Grant::all(1000);
    let o = Options::default();
    let staged = r.plan(&[cpu, gpu], grant, o).unwrap();
    assert_eq!(staged.stripes()[0].device, 0);
    assert_eq!(staged.stripes().len(), 1);
    gpu.traffic.fixed_bytes = 0;
    let local = r.plan(&[cpu, gpu], grant, o).unwrap();
    assert_eq!(local.stripes()[0].device, 1);
    gpu.queued_ns = 100_000_000;
    assert_eq!(r.plan(&[cpu, gpu], grant, o).unwrap().stripes()[0].device, 0);
}

#[test]
fn quote_scadenza_e_profili_errati() {
    let r = resize(8, 8, 3, 5);
    let p = profile(0, 1_000_000, 0);
    assert_eq!(r.plan(&[p], Grant::NONE, Options::default()), Err(ResizeError::Plan(PlanError::NoDevice)));
    assert_eq!(r.plan(&[p, p], Grant::all(100), Options::default()), Err(ResizeError::Profile));
    assert_eq!(r.plan(&[Profile { id: 8, ..p }], Grant::all(100), Options::default()), Err(ResizeError::Profile));
    assert_eq!(r.plan(&[p], Grant::all(10), Options::default()), Err(ResizeError::Plan(PlanError::PowerBudget)));
    let o = Options { deadline_ns: Some(5_199), ..Options::default() };
    assert_eq!(r.plan(&[p], Grant::all(100), o), Err(ResizeError::Deadline { estimated_ns: 5_200 }));
}

#[test]
fn riferimento_cpu_rispetta_scalatura_e_fasce() {
    let r = resize(3, 2, 5, 3);
    let src = [0x11_22_33_01, 2, 3, 4, 5, 6];
    let mut out = [0u32; 15];
    r.cpu(&src, &mut out, 0, 3).unwrap();
    assert_eq!(out, [src[0], src[0], 2, 2, 3, src[0], src[0], 2, 2, 3, 4, 4, 5, 5, 6]);
    assert_eq!(r.cpu(&src, &mut out, 1, 1), Err(ResizeError::Rows));
    assert_eq!(r.cpu(&src, &mut out, 1, 2), Err(ResizeError::BufferSize));
    assert_eq!(FrameSize::new(u16::MAX, u16::MAX), Err(ResizeError::Dimensions));
}

#[test]
fn ogni_fascia_pianificata_rende_gli_stessi_pixel() {
    let r = resize(13, 9, 17, 7);
    let source: Vec<u32> = (0..r.src.pixels()).map(|x| (x as u32).wrapping_mul(0x9588_cf67)).collect();
    let mut reference = vec![0u32; r.dst.pixels()];
    r.cpu(&source, &mut reference, 0, 7).unwrap();
    let p = r.plan(&[profile(0, 50_000_000, 0), profile(1, 50_000_000, 0)], Grant::all(1000), Options::default()).unwrap();
    assert_eq!(p.stripes().len(), 2);
    assert_eq!(p.stripes()[0].from_row, 0);
    assert_eq!(p.stripes()[0].to_row, p.stripes()[1].from_row);
    assert_eq!(p.stripes()[1].to_row, 7);
    let mut actual = vec![0u32; r.dst.pixels()];
    let prog = shader::program();
    let mut tgsi_text = [0u8; 5000];
    let n = tgsi::emit(prog.code().unwrap(), &mut tgsi_text).unwrap();
    let code = core::str::from_utf8(&tgsi_text[..n]).unwrap();
    assert!(code.contains("UDIV") && code.contains("LOAD") && code.contains("STORE"));
    for s in p.stripes() {
        let w = usize::from(r.dst.width());
        let stripe = &mut actual[usize::from(s.from_row) * w..usize::from(s.to_row) * w];
        if s.device == 0 {
            r.cpu(&source, stripe, s.from_row, s.to_row).unwrap();
        } else {
            let d = shader::Dispatch::new(13, 9, 17, 7, s.from_row, s.to_row).unwrap();
            let mut input = source.clone();
            cpu::run(&prog, d.params(), &mut [&mut input, stripe], d.pixels()).unwrap();
            assert_eq!(input, source);
        }
    }
    assert_eq!(actual, reference);
}

#[test]
fn shader_verifica_i_buffer_e_ignora_i_fili_in_eccesso() {
    assert!(shader::Dispatch::new(1, 1, 1, 1, 0, 2).is_none());
    assert!(shader::Dispatch::new(1, 1, u16::MAX, u16::MAX, 0, 1).is_none());
    let d = shader::Dispatch::new(1, 1, 1, 1, 0, 1).unwrap();
    let mut input = [0x12_34_56_78];
    let mut output = [0, 0xff];
    cpu::run(&shader::program(), d.params(), &mut [&mut input, &mut output], d.pixels()).unwrap();
    assert_eq!(output, [0x12_34_56_78, 0xff]);
}
