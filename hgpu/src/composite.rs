//! Pass di compositing lineare SDR. Interpolazione e alpha sono deterministici
//! a 16 bit per canale. Non applica implicitamente curve gamma, PQ o HLG.

use crate::surface::{Rect, SurfaceError, View, ViewMut};

#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinearRgba16([u16; 4]);

#[inline]
fn unorm_mul(x: u16, y: u16) -> u16 {
    // Arrotondamento esatto di x*y / 65535 senza divisione.
    let p = u32::from(x) * u32::from(y) + 32_768;
    ((p + (p >> 16)) >> 16) as u16
}

impl LinearRgba16 {
    pub const TRANSPARENT: Self = Self([0; 4]);

    /// RGB deve già essere in luce lineare, non in sRGB codificato.
    pub fn from_straight(r: u16, g: u16, b: u16, a: u16) -> Self {
        Self([unorm_mul(r, a), unorm_mul(g, a), unorm_mul(b, a), a])
    }

    pub const fn from_premultiplied(r: u16, g: u16, b: u16, a: u16) -> Option<Self> {
        if r > a || g > a || b > a {
            None
        } else {
            Some(Self([r, g, b, a]))
        }
    }

    pub const fn premultiplied(self) -> [u16; 4] {
        self.0
    }

    #[inline]
    pub fn over(self, below: Self) -> Self {
        let a = self.0[3];
        if a == 0 {
            return below;
        }
        if a == u16::MAX {
            return self;
        }
        let rest = u16::MAX - a;
        Self(core::array::from_fn(|i| {
            self.0[i] + unorm_mul(below.0[i], rest)
        }))
    }

    #[inline]
    pub fn gain(self, gain_q16: u32) -> Self {
        if gain_q16 == 65_536 {
            return self;
        }
        let a = self.0[3];
        let f =
            |x: u16| ((u64::from(x) * u64::from(gain_q16) + 32_768) >> 16).min(u64::from(a)) as u16;
        Self([f(self.0[0]), f(self.0[1]), f(self.0[2]), a])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Nearest,
    Bilinear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    Replace,
    SourceOver,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blit {
    pub from: Rect,
    pub to: Rect,
    pub filter: Filter,
    pub blend: Blend,
    /// 65536 = unità, 131072 = +1 stop entro il range lineare SDR.
    pub gain_q16: u32,
}

#[derive(Clone, Copy)]
struct Axis {
    pos: u32,
    phase: u32,
    step: u32,
    remainder: u32,
    denom: u32,
    bound: u32,
}

impl Axis {
    fn new(src: u16, dst: u16) -> Self {
        let span = u32::from(src) << 16;
        let denom = u32::from(dst);
        Self {
            pos: (span / 2) / denom,
            phase: (span / 2) % denom,
            step: span / denom,
            remainder: span % denom,
            denom,
            bound: u32::from(src - 1) << 16,
        }
    }

    #[inline]
    fn coord(&self) -> u32 {
        self.pos.saturating_sub(32_768).min(self.bound)
    }

    #[inline]
    fn advance(&mut self) {
        self.phase += self.remainder;
        let carry = u32::from(self.phase >= self.denom);
        self.phase -= carry * self.denom;
        // L'ultima coordinata è già consumata; per un rapporto estremo
        // l'aggiornamento inutilizzato non deve fare overflow a 32 bit.
        self.pos = self.pos.saturating_add(self.step + carry);
    }
}

#[inline]
fn bilerp(
    p00: LinearRgba16,
    p10: LinearRgba16,
    p01: LinearRgba16,
    p11: LinearRgba16,
    sx: u32,
    sy: u32,
) -> LinearRgba16 {
    let (x, y) = (u64::from(sx & 0xffff), u64::from(sy & 0xffff));
    let (ox, oy) = (65_536 - x, 65_536 - y);
    let [a, b, c, d] = [ox * oy, x * oy, ox * y, x * y];
    LinearRgba16(core::array::from_fn(|i| {
        let n = u64::from(p00.0[i]) * a
            + u64::from(p10.0[i]) * b
            + u64::from(p01.0[i]) * c
            + u64::from(p11.0[i]) * d;
        ((n + (1 << 31)) >> 32) as u16
    }))
}

#[inline]
fn over_row(src: &[LinearRgba16], dst: &mut [LinearRgba16]) {
    #[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
    {
        sse2_over_row(src, dst);
    }
    #[cfg(not(all(target_arch = "x86_64", target_feature = "sse2")))]
    for (&s, d) in src.iter().zip(dst) {
        *d = s.over(*d);
    }
}

#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
fn sse2_over_row(src: &[LinearRgba16], dst: &mut [LinearRgba16]) {
    use core::arch::x86_64::*;
    let n = src.len().min(dst.len());
    let pairs = n / 2;
    // SAFETY: SSE2 abilitato dal target. LinearRgba16 è trasparente su [u16;4].
    // Ogni accesso non allineato riguarda due pixel interamente presenti in
    // slice disgiunte. L'eventuale ultimo pixel usa il percorso scalare.
    unsafe {
        let half = _mm_set1_epi32(32_768);
        let bias = _mm_set1_epi16(i16::MIN);
        let ones = _mm_set1_epi16(-1);
        let scale = |p: __m128i| {
            let t = _mm_add_epi32(p, half);
            _mm_srli_epi32::<16>(_mm_add_epi32(t, _mm_srli_epi32::<16>(t)))
        };
        for i in 0..pairs {
            let at = i * 2;
            let f = _mm_loadu_si128(src.as_ptr().add(at).cast());
            let bg = _mm_loadu_si128(dst.as_ptr().add(at).cast());
            let a = _mm_shufflelo_epi16::<255>(_mm_shufflehi_epi16::<255>(f));
            let inv = _mm_xor_si128(a, ones);
            let low = _mm_mullo_epi16(bg, inv);
            let high = _mm_mulhi_epu16(bg, inv);
            let x = _mm_sub_epi32(scale(_mm_unpacklo_epi16(low, high)), half);
            let y = _mm_sub_epi32(scale(_mm_unpackhi_epi16(low, high)), half);
            let back = _mm_xor_si128(_mm_packs_epi32(x, y), bias);
            _mm_storeu_si128(dst.as_mut_ptr().add(at).cast(), _mm_add_epi16(f, back));
        }
    }
    for i in pairs * 2..n {
        dst[i] = src[i].over(dst[i]);
    }
}

/// Valida entrambi i rettangoli prima di toccare la destinazione. Percorso
/// 1:1 con sostituzione + guadagno unitario: copia delle sole righe attive.
pub fn blit(
    src: &View<'_, LinearRgba16>,
    dst: &mut ViewMut<'_, LinearRgba16>,
    pass: Blit,
) -> Result<(), SurfaceError> {
    let (sw, sh) = src.dimensions();
    let (dw, dh) = dst.dimensions();
    let (a, b) = (pass.from, pass.to);
    a.check(sw, sh)?;
    b.check(dw, dh)?;
    let cut = usize::from(b.x)..usize::from(b.x) + usize::from(b.w);
    if (a.w, a.h) == (b.w, b.h) && pass.gain_q16 == 65_536 {
        let s = usize::from(a.x)..usize::from(a.x) + usize::from(a.w);
        for y in 0..b.h {
            let input = &src.row(a.y + y).unwrap()[s.clone()];
            let output = &mut dst.row_mut(b.y + y).unwrap()[cut.clone()];
            match pass.blend {
                Blend::Replace => output.copy_from_slice(input),
                Blend::SourceOver => over_row(input, output),
            }
        }
        return Ok(());
    }

    let x_axis = Axis::new(a.w, b.w);
    let mut y_axis = Axis::new(a.h, b.h);
    let xmax = usize::from(a.w - 1);
    let ymax = u32::from(a.h - 1);
    for dy in 0..b.h {
        let zy = y_axis.coord();
        let top = src.row(a.y + (zy >> 16) as u16).unwrap();
        let bottom = src.row(a.y + ((zy >> 16) + 1).min(ymax) as u16).unwrap();
        let near = src
            .row(a.y + ((zy + 32_768) >> 16).min(ymax) as u16)
            .unwrap();
        let mut ax = x_axis;
        for out in &mut dst.row_mut(b.y + dy).unwrap()[cut.clone()] {
            let zx = ax.coord();
            let x0 = (zx >> 16) as usize;
            let x1 = (x0 + 1).min(xmax);
            let xa = usize::from(a.x);
            let p = match pass.filter {
                Filter::Nearest => near[xa + (((zx + 32_768) >> 16) as usize).min(xmax)],
                Filter::Bilinear => bilerp(
                    top[xa + x0],
                    top[xa + x1],
                    bottom[xa + x0],
                    bottom[xa + x1],
                    zx,
                    zy,
                ),
            }
            .gain(pass.gain_q16);
            *out = match pass.blend {
                Blend::Replace => p,
                Blend::SourceOver => p.over(*out),
            };
            ax.advance();
        }
        y_axis.advance();
    }
    Ok(())
}
