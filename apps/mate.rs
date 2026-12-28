//! Le funzioni con la virgola che `core` non ha. Si include con `#[path = "../../mate.rs"] mod mate;`.
pub trait Mate {
    fn sqrt(self) -> f32;
    fn floor(self) -> f32;
    fn ceil(self) -> f32;
    fn sin(self) -> f32;
    fn cos(self) -> f32;
    fn round(self) -> f32;
}
impl Mate for f32 {
    fn sqrt(self) -> f32 {
        // SAFETY: SSE è di ogni x86-64.
        unsafe {
            use core::arch::x86_64::*;
            _mm_cvtss_f32(_mm_sqrt_ss(_mm_set_ss(self)))
        }
    }
    fn floor(self) -> f32 {
        let t = self as i32 as f32;
        t - (t > self) as i32 as f32
    }
    fn ceil(self) -> f32 {
        -Mate::floor(-self)
    }
    /// Parabola raddrizzata: errore sotto lo 0,1%, per disegnare basta.
    fn sin(self) -> f32 {
        use core::f32::consts::{PI, TAU};
        let x = self - TAU * Mate::floor((self + PI) / TAU);
        let y = 4.0 / PI * x - 4.0 / (PI * PI) * x * x.abs();
        0.225 * (y * y.abs() - y) + y
    }
    fn round(self) -> f32 {
        Mate::floor(self.abs() + 0.5).copysign(self)
    }
    fn cos(self) -> f32 {
        Mate::sin(self + core::f32::consts::FRAC_PI_2)
    }
}
