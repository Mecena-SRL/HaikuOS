use haiku_gpu::{
    rgba32::{self, Premul},
    rgba32_hybrid::{source_over, Backend, DeviceError, Error, Policy},
    surface::{SurfaceError, View, ViewMut},
};

struct SoftwareDevice {
    cap: u32,
    starts: usize,
    finishes: usize,
    pending: Option<Vec<Premul>>,
    fail_start: bool,
    break_finish: usize,
}

impl SoftwareDevice {
    fn new(cap: u32) -> Self {
        Self {
            cap,
            starts: 0,
            finishes: 0,
            pending: None,
            fail_start: false,
            break_finish: 0,
        }
    }
}

impl Backend for SoftwareDevice {
    fn max_pixels(&self) -> u32 {
        self.cap
    }

    fn begin(&mut self, fg: &[Premul], bg: &[Premul]) -> Result<(), DeviceError> {
        assert!(self.pending.is_none());
        assert_eq!(fg.len(), bg.len());
        assert!(fg.len() <= self.cap as usize);
        self.starts += 1;
        if self.fail_start {
            return Err(DeviceError::DeviceLost);
        }
        self.pending = Some(fg.iter().zip(bg).map(|(&a, &b)| a.over(b)).collect());
        Ok(())
    }

    fn finish(&mut self, out: &mut [Premul]) -> Result<(), DeviceError> {
        self.finishes += 1;
        let result = self.pending.take().unwrap();
        if self.finishes == self.break_finish {
            return Err(DeviceError::DeviceLost);
        }
        out.copy_from_slice(&result);
        Ok(())
    }
}

fn model() -> Policy {
    Policy::Auto {
        cpu_ps_per_pixel: 1000,
        gpu_setup_ps: 2000,
        gpu_ps_per_pixel: 500,
    }
}

#[test]
fn splits_dense_across_rows_and_reuses_the_device() {
    let a: Vec<_> = (0..114)
        .map(|i| Premul::from_straight([i as f32 * 0.25, -1.0, 0.5, 0.25]))
        .collect();
    let b = [Premul([1.0, 0.0, 3.0, 1.0]); 114];
    let a = View::new(&a, 6, 19, 6).unwrap();
    let b = View::new(&b, 6, 19, 6).unwrap();
    let mut actual = [Premul::default(); 114];
    let mut expected = actual;
    let mut dev = SoftwareDevice::new(32);
    let r = source_over(
        &a,
        &b,
        &mut ViewMut::new(&mut actual, 6, 19, 6).unwrap(),
        model(),
        Some(&mut dev),
    )
    .unwrap();
    rgba32::source_over(&a, &b, &mut ViewMut::new(&mut expected, 6, 19, 6).unwrap()).unwrap();
    assert_eq!(actual, expected);
    assert_eq!(r.gpu_pixels + r.cpu_pixels, 114);
    assert!(r.concurrent_cpu_pixels > 0);
    assert_eq!(r.gpu_batches, 2);
    assert_eq!(dev.starts, dev.finishes);
    assert!(dev.pending.is_none());
}

#[test]
fn padding_validation_and_small_frame_skip_device() {
    let input = [Premul([3.0, 0.0, 0.0, 1.0]); 9];
    let shim = Premul([42.0; 4]);
    let a = View::new(&input, 2, 3, 3).unwrap();
    let mut dst = [shim; 9];
    let mut dev = SoftwareDevice::new(4);
    let r = source_over(
        &a,
        &a,
        &mut ViewMut::new(&mut dst, 2, 3, 3).unwrap(),
        model(),
        Some(&mut dev),
    )
    .unwrap();
    assert_eq!(r.cpu_pixels, 6);
    assert_eq!(dev.starts, 0);
    assert_eq!(dst[2], shim);
    assert_eq!(dst[5], shim);
    assert_eq!(dst[8], shim);
    assert_eq!(
        source_over(
            &a,
            &a,
            &mut ViewMut::new(&mut dst, 3, 3, 3).unwrap(),
            Policy::GpuOnly,
            Some(&mut dev)
        ),
        Err(Error::Layout(SurfaceError::Region))
    );
    let before = dst;
    assert_eq!(
        source_over(
            &a,
            &a,
            &mut ViewMut::new(&mut dst, 2, 3, 3).unwrap(),
            Policy::GpuOnly,
            None
        ),
        Err(Error::Device(DeviceError::Unavailable))
    );
    assert_eq!(dst, before);
}

#[test]
fn failures_retry_on_cpu_without_submitting_more_jobs() {
    let fg = [Premul([2.0, -0.5, 0.25, 0.5]); 119];
    let bg = [Premul([3.0, 1.0, 1.5, 1.0]); 119];
    let a = View::new(&fg, 17, 7, 17).unwrap();
    let b = View::new(&bg, 17, 7, 17).unwrap();
    for fail_start in [true, false] {
        let mut dev = SoftwareDevice::new(20);
        dev.fail_start = fail_start;
        dev.break_finish = 2;
        let mut dst = [Premul::default(); 119];
        let r = source_over(
            &a,
            &b,
            &mut ViewMut::new(&mut dst, 17, 7, 17).unwrap(),
            model(),
            Some(&mut dev),
        )
        .unwrap();
        assert_eq!(r.device_error, Some(DeviceError::DeviceLost));
        assert_eq!(r.fallback_pixels, 20);
        assert_eq!(r.cpu_pixels + r.gpu_pixels, 119);
        assert_eq!(dev.starts, if fail_start { 1 } else { 2 });
        assert!(dev.pending.is_none());
        assert_eq!(dst, [fg[0].over(bg[0]); 119]);
    }
}
