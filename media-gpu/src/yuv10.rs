//! Input P010/P210 già decodificato; conserva i 10 bit fino alla matrice Y'CbCr.
//! Non è un decoder. L'uscita R'G'B' rimane codificata con il transfer originale.

use haiku_gpu::surface::{SurfaceError, View, ViewMut};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    P010,
    P210,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Matrix {
    Bt601,
    Bt709,
    Bt2020Ncl,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Range {
    Limited,
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transfer {
    Unknown,
    Bt709,
    Srgb,
    Pq,
    Hlg,
    Linear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colorimetry {
    pub matrix: Matrix,
    pub range: Range,
    /// Metadato conservato; qui non si applica alcuna EOTF né tone mapping.
    pub transfer: Transfer,
}

/// Unità codificate R'G'B': 0 e 65535 sono il range nominale.
/// Il segno conserva superneri, superbianchi e componenti fuori gamut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EncodedRgbWide(pub [i32; 3]);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EncodedRgb16(pub [u16; 3]);

impl EncodedRgbWide {
    pub fn clamped(self) -> EncodedRgb16 {
        EncodedRgb16(self.0.map(|v| v.clamp(0, 65_535) as u16))
    }
}

pub struct Yuv10<'a> {
    luma: View<'a, u16>,
    uv: View<'a, [u16; 2]>,
    layout: Layout,
    color: Colorimetry,
}

impl<'a> Yuv10<'a> {
    /// Campioni negli alti 10 bit di parole native u16, UV nell'ordine Cb, Cr.
    /// Il chiamante converte eventuali byte little-endian e mantiene le stride
    /// dei piani (in parole per Y e in coppie per UV).
    pub fn new(
        luma: View<'a, u16>,
        uv: View<'a, [u16; 2]>,
        layout: Layout,
        color: Colorimetry,
    ) -> Result<Self, SurfaceError> {
        let (w, h) = luma.dimensions();
        let uv_h = if layout == Layout::P010 {
            h.div_ceil(2)
        } else {
            h
        };
        if uv.dimensions() != (w.div_ceil(2), uv_h) {
            return Err(SurfaceError::Region);
        }
        Ok(Self {
            luma,
            uv,
            layout,
            color,
        })
    }

    pub const fn colorimetry(&self) -> Colorimetry {
        self.color
    }

    pub fn convert_wide(
        &self,
        out: &mut ViewMut<'_, EncodedRgbWide>,
    ) -> Result<Colorimetry, SurfaceError> {
        self.convert(out, |p| p)
    }

    pub fn convert_clamped(
        &self,
        out: &mut ViewMut<'_, EncodedRgb16>,
    ) -> Result<Colorimetry, SurfaceError> {
        self.convert(out, EncodedRgbWide::clamped)
    }

    fn convert<T>(
        &self,
        out: &mut ViewMut<'_, T>,
        map: impl Fn(EncodedRgbWide) -> T,
    ) -> Result<Colorimetry, SurfaceError> {
        let dims = self.luma.dimensions();
        if out.dimensions() != dims {
            return Err(SurfaceError::Region);
        }
        let c = Coeff::new(self.color);
        for y in 0..dims.1 {
            let cy = if self.layout == Layout::P010 {
                y / 2
            } else {
                y
            };
            let uv = self.uv.row(cy).unwrap();
            let luma = self.luma.row(y).unwrap();
            let dest = out.row_mut(y).unwrap();
            for ((l, d), &[cb, cr]) in luma.chunks(2).zip(dest.chunks_mut(2)).zip(uv) {
                let b = i64::from(cb >> 6) - 512;
                let r = i64::from(cr >> 6) - 512;
                // Un solo calcolo cromatico per coppia di pixel.
                let offsets = [c.rcr * r, c.gcb * b + c.gcr * r, c.bcb * b];
                for (&y, dst) in l.iter().zip(d) {
                    let yy = (i64::from(y >> 6) - c.y_base) * c.y_scale;
                    *dst = map(EncodedRgbWide(
                        offsets.map(|v| ((yy + v + 32_768) >> 16) as i32),
                    ));
                }
            }
        }
        Ok(self.color)
    }
}

struct Coeff {
    y_base: i64,
    y_scale: i64,
    rcr: i64,
    gcb: i64,
    gcr: i64,
    bcb: i64,
}

impl Coeff {
    fn new(info: Colorimetry) -> Self {
        let (kr, kb) = match info.matrix {
            Matrix::Bt601 => (2990, 1140),
            Matrix::Bt709 => (2126, 722),
            Matrix::Bt2020Ncl => (2627, 593),
        };
        let kg = 10_000 - kr - kb;
        let (y_base, y_span, c_span) = match info.range {
            Range::Limited => (64, 876, 896),
            Range::Full => (0, 1023, 1023),
        };
        let scale = 65_535i64 * (1 << 16);
        let round = |n: i64, d: i64| (n + d / 2) / d;
        Self {
            y_base,
            y_scale: round(scale, y_span),
            rcr: round(2 * (10_000 - kr) * scale, 10_000 * c_span),
            gcb: -round(2 * kb * (10_000 - kb) * scale, 10_000 * kg * c_span),
            gcr: -round(2 * kr * (10_000 - kr) * scale, 10_000 * kg * c_span),
            bcb: round(2 * (10_000 - kb) * scale, 10_000 * c_span),
        }
    }
}
