//! Decoded planar surfaces, without quantization to 8 bits or implicit color
//! management. Bitstream/container I/O and GPU-owned surfaces are separate.
use crate::yuv10::{Colorimetry, Matrix, Range};
use haiku_gpu::surface::{SurfaceError, View, ViewMut};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sampling {
    Cs420,
    Cs422,
    Cs444,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    B8 = 8,
    B10 = 10,
    B12 = 12,
    B14 = 14,
    B16 = 16,
}

impl Depth {
    fn max(self) -> u16 {
        ((1u32 << self as u32) - 1) as u16
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameError {
    Layout(SurfaceError),
    SampleOutsideDepth,
}

impl From<SurfaceError> for FrameError {
    fn from(e: SurfaceError) -> Self {
        Self::Layout(e)
    }
}

/// Straight [R',G',B',A] with the input transfer still applied to RGB.
/// Alpha is full-range coverage and is never subjected to that transfer.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EncodedRgba(pub [f32; 4]);

/// Native-endian u16, valid code values in the LOW bits, independent strides.
/// Left-aligned P010/P210 use yuv10 instead. A, when present, is full-sized.
pub struct Yuva<'a> {
    planes: [View<'a, u16>; 3],
    alpha: Option<(View<'a, u16>, Depth)>,
    sampling: Sampling,
    depth: Depth,
    color: Colorimetry,
}

impl<'a> Yuva<'a> {
    pub fn new(
        planes: [View<'a, u16>; 3],
        alpha: Option<(View<'a, u16>, Depth)>,
        sampling: Sampling,
        depth: Depth,
        color: Colorimetry,
    ) -> Result<Self, FrameError> {
        let (w, h) = planes[0].dimensions();
        let uv = match sampling {
            Sampling::Cs420 => (w.div_ceil(2), h.div_ceil(2)),
            Sampling::Cs422 => (w.div_ceil(2), h),
            Sampling::Cs444 => (w, h),
        };
        if planes[1].dimensions() != uv
            || planes[2].dimensions() != uv
            || alpha
                .as_ref()
                .is_some_and(|(a, _)| a.dimensions() != (w, h))
        {
            return Err(SurfaceError::Region.into());
        }
        let validate = |p: &View<'_, u16>, depth: Depth| {
            let max = depth.max();
            max == u16::MAX
                || (0..p.dimensions().1)
                    .all(|y| p.row(y).unwrap().iter().all(|&sample| sample <= max))
        };
        if !planes.iter().all(|p| validate(p, depth))
            || alpha.as_ref().is_some_and(|(p, d)| !validate(p, *d))
        {
            return Err(FrameError::SampleOutsideDepth);
        }
        Ok(Self {
            planes,
            alpha,
            sampling,
            depth,
            color,
        })
    }

    /// Nearest chroma reconstruction for 4:2:0/4:2:2 previews; unsampled for 4:4:4.
    /// No gamut mapping, clamping, tone mapping or implicit EOTF.
    pub fn to_encoded(
        &self,
        out: &mut ViewMut<'_, EncodedRgba>,
    ) -> Result<Colorimetry, FrameError> {
        let (w, h) = self.planes[0].dimensions();
        if out.dimensions() != (w, h) {
            return Err(SurfaceError::Region.into());
        }
        let scale = (1u32 << (self.depth as u32 - 8)) as f32;
        let (y0, y_span, c_span) = match self.color.range {
            Range::Full => (
                0.0,
                f32::from(self.depth.max()),
                f32::from(self.depth.max()),
            ),
            Range::Limited => (16.0 * scale, 219.0 * scale, 224.0 * scale),
        };
        let (yi, ci) = (1.0 / y_span, 1.0 / c_span);
        let c0 = 128.0 * scale;
        let (kr, kb) = match self.color.matrix {
            Matrix::Bt601 => (0.299f32, 0.114f32),
            Matrix::Bt709 => (0.2126, 0.0722),
            Matrix::Bt2020Ncl => (0.2627, 0.0593),
        };
        let kg = 1.0 - kr - kb;
        let (r, b) = (2.0 * (1.0 - kr) * ci, 2.0 * (1.0 - kb) * ci);
        let (gr, gb) = (r * kr / kg, b * kb / kg);
        for row in 0..h {
            let cy = if self.sampling == Sampling::Cs420 {
                row / 2
            } else {
                row
            };
            let y = self.planes[0].row(row).unwrap();
            let cb = self.planes[1].row(cy).unwrap();
            let cr = self.planes[2].row(cy).unwrap();
            let a = self
                .alpha
                .as_ref()
                .map(|(p, d)| (p.row(row).unwrap(), 1.0 / f32::from(d.max())));
            for (x, dst) in out.row_mut(row).unwrap().iter_mut().enumerate() {
                let cx = if self.sampling == Sampling::Cs444 {
                    x
                } else {
                    x / 2
                };
                let yy = (f32::from(y[x]) - y0) * yi;
                let u = f32::from(cb[cx]) - c0;
                let v = f32::from(cr[cx]) - c0;
                *dst = EncodedRgba([
                    yy + r * v,
                    yy - gb * u - gr * v,
                    yy + b * u,
                    a.map_or(1.0, |(p, inv)| f32::from(p[x]) * inv),
                ]);
            }
        }
        Ok(self.color)
    }
}

/// Decoded planar RGB32F in FFmpeg GBR(A) order. Bit patterns are preserved
/// exactly, including signed zeros and NaNs; alpha convention/color metadata
/// stay with the caller (the format alone does not specify them).
pub fn pack_gbr_f32(
    gbr: [View<'_, f32>; 3],
    alpha: Option<View<'_, f32>>,
    out: &mut ViewMut<'_, [f32; 4]>,
) -> Result<(), SurfaceError> {
    let (w, h) = out.dimensions();
    if gbr.iter().any(|v| v.dimensions() != (w, h))
        || alpha.as_ref().is_some_and(|v| v.dimensions() != (w, h))
    {
        return Err(SurfaceError::Region);
    }
    for y in 0..h {
        let [g, b, r] = gbr.each_ref().map(|p| p.row(y).unwrap());
        let a = alpha.as_ref().map(|p| p.row(y).unwrap());
        for (x, dest) in out.row_mut(y).unwrap().iter_mut().enumerate() {
            *dest = [r[x], g[x], b[x], a.map_or(1.0, |p| p[x])];
        }
    }
    Ok(())
}
