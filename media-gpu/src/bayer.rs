//! Reference bilinear demosaic of UNPACKED integer Bayer photosites.
//! Output stays camera-linear: no white balance, color correction, orientation,
//! highlight reconstruction, lens correction or container/RAW decoding here.
use haiku_gpu::surface::{SurfaceError, View, ViewMut};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pattern {
    Rggb,
    Bggr,
    Grbg,
    Gbrg,
}

#[derive(Clone, Copy, Debug)]
pub struct Levels {
    /// Per CFA phase in local top-left order, not RGB order.
    pub black: [u16; 4],
    pub white: [u16; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Dimensions,
    Levels,
    Layout(SurfaceError),
}

/// RGB channels in camera primaries with opaque alpha, no clipping. Pattern and
/// levels must be adjusted by caller if the input is cropped at an odd origin.
pub fn demosaic(
    src: &View<'_, u16>,
    pattern: Pattern,
    levels: Levels,
    dst: &mut ViewMut<'_, [f32; 4]>,
) -> Result<(), Error> {
    let (w, h) = src.dimensions();
    if w < 2 || h < 2 {
        return Err(Error::Dimensions);
    }
    if dst.dimensions() != (w, h) {
        return Err(Error::Layout(SurfaceError::Region));
    }
    if (0..4).any(|p| levels.white[p] <= levels.black[p]) {
        return Err(Error::Levels);
    }
    let channels = match pattern {
        Pattern::Rggb => [0, 1, 1, 2],
        Pattern::Bggr => [2, 1, 1, 0],
        Pattern::Grbg => [1, 0, 2, 1],
        Pattern::Gbrg => [1, 2, 0, 1],
    };
    let inv: [f32; 4] =
        core::array::from_fn(|p| 1.0 / f32::from(levels.white[p] - levels.black[p]));
    let phase = |x: u16, y: u16| usize::from((y & 1) * 2 + (x & 1));
    let sample = |row: &[u16], x: u16, p: usize| {
        (f32::from(row[usize::from(x)]) - f32::from(levels.black[p])) * inv[p]
    };
    for y in 0..h {
        let current = src.row(y).unwrap();
        for (x, dest) in dst.row_mut(y).unwrap().iter_mut().enumerate() {
            let x = x as u16;
            let p = phase(x, y);
            let own = channels[p];
            let mut sum = [0.0; 3];
            let mut n = [0u8; 3];
            for dy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                let row = src.row(dy).unwrap();
                for dx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let p = phase(dx, dy);
                    let c = channels[p];
                    if c != own {
                        sum[c] += sample(row, dx, p);
                        n[c] += 1;
                    }
                }
            }
            sum[own] = sample(current, x, p);
            n[own] = 1;
            *dest = [
                sum[0] / f32::from(n[0]),
                sum[1] / f32::from(n[1]),
                sum[2] / f32::from(n[2]),
                1.0,
            ];
        }
    }
    Ok(())
}
