//! Scene-linear RGBA32F. RGB may be negative or exceed 1; alpha is coverage.
use crate::{
    surface::{SurfaceError, View, ViewMut},
    Program,
};

#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Premul(pub [f32; 4]);

impl Premul {
    /// Caller supplies finite scene-linear RGB and alpha in [0, 1].
    /// Does not apply a transfer or convert gamut.
    pub fn from_straight([r, g, b, a]: [f32; 4]) -> Self {
        Self([r * a, g * a, b * a, a])
    }

    /// Both inputs must use the same scene-linear RGB primaries.
    #[inline]
    pub fn over(self, below: Self) -> Self {
        let t = 1.0 - self.0[3];
        Self(core::array::from_fn(|c| self.0[c] + below.0[c] * t))
    }
}

/// Same-size non-aliasing views; no intermediate allocation or padding writes.
pub fn source_over(
    fg: &View<'_, Premul>,
    bg: &View<'_, Premul>,
    out: &mut ViewMut<'_, Premul>,
) -> Result<(), SurfaceError> {
    let dims = fg.dimensions();
    if bg.dimensions() != dims || out.dimensions() != dims {
        return Err(SurfaceError::Region);
    }
    for y in 0..dims.1 {
        for ((fg, bg), out) in fg
            .row(y)
            .unwrap()
            .iter()
            .zip(bg.row(y).unwrap())
            .zip(out.row_mut(y).unwrap())
        {
            *out = fg.over(*bg);
        }
    }
    Ok(())
}

pub const BYTES_PER_PIXEL: u32 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dispatch(u32);

impl Dispatch {
    pub fn new(pixels: u32) -> Option<Self> {
        (pixels != 0 && pixels.checked_mul(BYTES_PER_PIXEL).is_some()).then_some(Self(pixels))
    }

    pub const fn params(self) -> [u32; 1] {
        [self.0]
    }

    pub const fn pixels(self) -> u32 {
        self.0
    }

    pub const fn buffer_bytes(self) -> u32 {
        self.0 * BYTES_PER_PIXEL
    }
}

/// Tight f32 RGBA bit-patterns in buffers 0 (foreground), 1 (background),
/// 2 (output). Bind three distinct buffers of at least Dispatch::buffer_bytes().
/// Normal finite inputs; backend-dependent contraction, subnormal handling and
/// exceptional FP values are not a cross-device bit-exact contract.
pub fn program() -> Program<48> {
    let mut p: Program<48> = Program::new();
    let gid = p.gid();
    let n = p.param(0);
    let valid = p.lt(gid, n);
    p.begin_if(valid);
    let shift = p.konst(4);
    let pixel = p.shl(gid, shift);
    let alpha = p.konst(12);
    let alpha_at = p.add(pixel, alpha);
    let a = p.load(0, alpha_at);
    let one = p.konst(1.0f32.to_bits());
    let sign = p.konst(1 << 31);
    let neg_a = p.xor(a, sign);
    let t = p.fadd(one, neg_a);
    for c in 0..4 {
        let offset = p.konst(c * 4);
        let at = p.add(pixel, offset);
        let fg = p.load(0, at);
        let bg = p.load(1, at);
        let b = p.fmul(bg, t);
        let v = p.fadd(fg, b);
        p.store(2, at, v);
    }
    p.end_if();
    p
}
