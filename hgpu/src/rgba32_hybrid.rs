//! CPU/GPU routing for a scene-linear FP32 source-over pass. Host-owned views:
//! transfer latency belongs in the model. Only trusted, serialized backends.
use crate::{
    rgba32::{self, Dispatch, Premul},
    surface::{SurfaceError, View, ViewMut},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceError {
    Unsupported,
    Unavailable,
    DeviceLost,
}

/// At most one in-flight job. On success begin takes ownership of its own
/// staging copies, not caller memory. It must return without waiting for the
/// result; the caller can run disjoint CPU work before calling finish once.
/// A failed begin owns any device cleanup. A failed finish consumes the job.
/// finish must not touch caller output until a successful device completion.
pub trait Backend {
    fn max_pixels(&self) -> u32;
    fn begin(&mut self, fg: &[Premul], bg: &[Premul]) -> Result<(), DeviceError>;
    fn finish(&mut self, out: &mut [Premul]) -> Result<(), DeviceError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    CpuOnly,
    GpuOnly,
    /// Per-GPU model for this operation and host-owned buffers. Both numbers
    /// must include any staging and fences, not just device shader execution.
    Auto {
        cpu_ps_per_pixel: u32,
        gpu_setup_ps: u64,
        gpu_ps_per_pixel: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Layout(SurfaceError),
    Device(DeviceError),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub gpu_pixels: u64,
    pub cpu_pixels: u64,
    pub concurrent_cpu_pixels: u64,
    pub fallback_pixels: u64,
    pub gpu_batches: u64,
    pub device_error: Option<DeviceError>,
}

fn cpu(fg: &[Premul], bg: &[Premul], out: &mut [Premul]) {
    for ((&fg, &bg), out) in fg.iter().zip(bg).zip(out) {
        *out = fg.over(bg);
    }
}

// One wave: model GPU time as setup + n*gpu, CPU remainder as (wave-n)*cpu.
// Compare estimated critical path against CPU-only. Require nonzero measured
// CPU rate and check both neighboring integer candidates around the intersection.
fn gpu_share(wave: usize, cap: usize, policy: Policy) -> usize {
    let nmax = cap.min(wave);
    match policy {
        Policy::CpuOnly => 0,
        Policy::GpuOnly => nmax,
        Policy::Auto {
            cpu_ps_per_pixel: cpu,
            gpu_setup_ps: setup,
            gpu_ps_per_pixel: gpu,
        } => {
            let cpu = u64::from(cpu);
            let gpu = u64::from(gpu);
            let baseline = wave as u64 * cpu;
            if cpu == 0 || gpu == 0 || nmax == 0 || setup >= baseline {
                return 0;
            }
            let n = (baseline - setup) / (cpu + gpu);
            let lo = (n.min(nmax as u64) as usize).max(1);
            let hi = (lo + 1).min(nmax);
            let cost = |n: usize| {
                setup
                    .saturating_add(n as u64 * gpu)
                    .max((wave - n) as u64 * cpu)
            };
            let best = if cost(lo) <= cost(hi) { lo } else { hi };
            if cost(best) < baseline {
                best
            } else {
                0
            }
        }
    }
}

struct Work<'a> {
    backend: Option<&'a mut dyn Backend>,
    cap: usize,
    policy: Policy,
    report: Report,
}

impl Work<'_> {
    fn run(
        &mut self,
        mut fg: &[Premul],
        mut bg: &[Premul],
        mut out: &mut [Premul],
    ) -> Result<(), Error> {
        while !out.is_empty() {
            if self.cap == 0 || self.policy == Policy::CpuOnly {
                cpu(fg, bg, out);
                self.report.cpu_pixels += out.len() as u64;
                break;
            }
            let mult = if self.policy == Policy::GpuOnly { 1 } else { 2 };
            let wave = out.len().min(self.cap * mult);
            let on_gpu = gpu_share(wave, self.cap, self.policy);
            if on_gpu == 0 {
                // Smaller or equal waves cannot amortize a setup larger than
                // this wave; if integer rounding is decisive only this wave is CPU.
                cpu(&fg[..wave], &bg[..wave], &mut out[..wave]);
                self.report.cpu_pixels += wave as u64;
            } else {
                let b = self.backend.as_deref_mut().unwrap();
                let (gpu_out, cpu_out) = out[..wave].split_at_mut(on_gpu);
                let mut computed = 0;
                let result = b.begin(&fg[..on_gpu], &bg[..on_gpu]).and_then(|()| {
                    cpu(&fg[on_gpu..wave], &bg[on_gpu..wave], cpu_out);
                    computed = wave - on_gpu;
                    self.report.concurrent_cpu_pixels += computed as u64;
                    b.finish(gpu_out)
                });
                match result {
                    Ok(()) => {
                        self.report.gpu_pixels += on_gpu as u64;
                        self.report.cpu_pixels += computed as u64;
                        self.report.gpu_batches += 1;
                    }
                    Err(e) if self.policy == Policy::GpuOnly => return Err(Error::Device(e)),
                    Err(e) => {
                        cpu(&fg[..on_gpu], &bg[..on_gpu], gpu_out);
                        if computed == 0 {
                            cpu(&fg[on_gpu..wave], &bg[on_gpu..wave], cpu_out);
                        }
                        self.report.cpu_pixels += wave as u64;
                        self.report.fallback_pixels += on_gpu as u64;
                        self.report.device_error = Some(e);
                        self.cap = 0;
                    }
                }
            }
            fg = &fg[wave..];
            bg = &bg[wave..];
            out = &mut out[wave..];
        }
        Ok(())
    }
}

/// Same-dimension, non-aliasing views. No hidden precision change or heap
/// allocation. Dense surfaces batch across rows, padded ones keep padding.
/// GPU policies require normal finite RGB values and normalized finite alpha;
/// use CpuOnly if strict CPU FP behavior is required. With GpuOnly, discard
/// the entire output on failure (earlier batches may have completed).
pub fn source_over(
    fg: &View<'_, Premul>,
    bg: &View<'_, Premul>,
    out: &mut ViewMut<'_, Premul>,
    policy: Policy,
    backend: Option<&mut dyn Backend>,
) -> Result<Report, Error> {
    let dims = fg.dimensions();
    if bg.dimensions() != dims || out.dimensions() != dims {
        return Err(Error::Layout(SurfaceError::Region));
    }
    let cap = backend
        .as_ref()
        .map_or(0, |b| b.max_pixels())
        .min(u32::MAX / rgba32::BYTES_PER_PIXEL);
    if cap == 0 && policy == Policy::GpuOnly {
        return Err(Error::Device(DeviceError::Unavailable));
    }
    let mut w = Work {
        backend,
        cap: cap as usize,
        policy,
        report: Report::default(),
    };
    if let (Some(a), Some(b), Some(out)) = (fg.dense(), bg.dense(), out.dense_mut()) {
        w.run(a, b, out)?;
    } else {
        for y in 0..dims.1 {
            w.run(
                fg.row(y).unwrap(),
                bg.row(y).unwrap(),
                out.row_mut(y).unwrap(),
            )?;
        }
    }
    Ok(w.report)
}

/// Validation shared by platform backends before owning input for a batch.
pub fn batch(fg: &[Premul], bg: &[Premul], max: u32) -> Result<Dispatch, DeviceError> {
    if fg.len() != bg.len() {
        return Err(DeviceError::Unsupported);
    }
    let n = u32::try_from(fg.len()).map_err(|_| DeviceError::Unsupported)?;
    Dispatch::new(n)
        .filter(|_| n <= max)
        .ok_or(DeviceError::Unsupported)
}
