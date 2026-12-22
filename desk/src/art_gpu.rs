//! Sfondo dinamico (`art::wallpaper`) scritto nella lingua GPU di HaikuOS (`haiku_gpu::typed`, docs/gpu-api.md).
//! Un filo per pixel. Deve dare gli stessi pixel della versione CPU: lo prova il test qui sotto.

use crate::art::wall_setup;
use haiku_gpu::typed::{Shader, V};

type U<'a> = V<'a, u32>;

/// Parametri del lancio per `w`×`h` all'ora `hour16` (in sedicesimi d'ora), nell'ordine di `program`.
pub fn params(w: i32, h: i32, hour16: i32) -> [u32; 11] {
    let s = wall_setup(w, h, hour16);
    let near = if s.day { 0xFF2B3A55 } else { 0xFF080A14 };
    [w as u32, h as u32, s.top, s.horizon, s.hill, s.day as u32, s.sx as u32, s.sy as u32, s.sr as u32, s.sun_col, near]
}

/// `geom::mix`: (a·(255−t) + b·t) / 255 per canale, alfa compresa.
fn mix<'a>(a: U<'a>, b: U<'a>, t: U<'a>) -> U<'a> {
    let ch = |s: u32| ((a >> s & 255) * (255 - t) + (b >> s & 255) * t) / 255 << s;
    ch(24) | ch(16) | ch(8) | ch(0)
}

/// `art::lerpc`: alfa piena, `t` limitato a 0..=255.
fn lerpc<'a>(a: U<'a>, b: U<'a>, t: V<'a, i32>) -> U<'a> {
    mix(a | 0xFF00_0000, b | 0xFF00_0000, t.clamp(0, 255).u())
}

/// `art::hash`: intero → 0..1024.
fn hash<'a>(i: U<'a>, seed: U<'a>) -> U<'a> {
    let x = i * 0x9E37_79B1 ^ seed * 0x85EB_CA77;
    let x = (x ^ x >> 15) * 0x2C1B_3C6D;
    let x = (x ^ x >> 12) * 0x297A_2D39;
    (x ^ x >> 15) & 1023
}

/// `art::noise1`: rumore a valori, `x` in 1/1024, uscita 0..1024.
fn noise1<'a>(x: U<'a>, seed: U<'a>) -> U<'a> {
    let (i, f) = (x >> 10, x & 1023);
    let s = f * f / 1024 * (3072 - f * 2) / 1024;
    let (a, b) = (hash(i, seed), hash(i + 1, seed));
    a + (((b - a) * s).i() / 1024).u()
}

/// `art::fbm1`: tre ottave.
fn fbm1<'a>(x: U<'a>, seed: U<'a>) -> U<'a> {
    let n = |o: u32| noise1(x << o, seed ^ o) * (4 >> o);
    (n(0) + n(1) + n(2)) / 7
}

/// Il filo `gid` fa il pixel `gid` (riga per riga) del buffer 0.
pub fn program() -> Shader {
    Shader::write(64, |g| {
        let [w, h, top, horizon, hill, day, sx, sy, sr, sun, near] = g.params();
        let (at, sr) = (g.gid(), sr.i());
        let (x, y) = (at % w, at / w);
        g.when(y.lt(h), || {
            let (u, v) = (x * 1024 / w, y * 1024 / h);
            let c = g.var(lerpc(top, horizon, (v * 255 / 700).i()));
            // Bagliore del sole o della luna.
            let (dx, dy) = (x - sx, y - sy);
            let d = (dx * dx + dy * dy).isqrt().i();
            let out = d.ge(sr);
            let glow = g.either(out, || (sr * 9 - d).max(0) * 90 / (sr * 9), || 255 - (d - sr + 2).max(0) * 120);
            c.set(lerpc(c.get(), sun, glow));
            // Stelle di notte.
            let star = hash(x * 7919 ^ y * 104_729, g.k(77)).gt(1019);
            g.when(day.eq(0) & out & star & v.lt(600), || c.set(lerpc(c.get(), g.k(0xFFFFFF), g.k(180))));
            // Colline: dalla più lontana alla più vicina.
            g.each(4, |k| {
                let amp = 150 - k * 18;
                let hill_y = k * 110 + 560 - amp + fbm1(u * (k * 900 + 1400) / 1024 + k * 5000, k + 11) * amp * 2 / 1024;
                let under = (v - hill_y).i();
                g.when(under.ge(0), || {
                    let near = mix(hill | 0xFF00_0000, near, k * 70);
                    let shade = (under * 255 / 260).min(110).u() / 2;
                    let fog = 190 - (k * 55).i(); // le lontane si confondono col cielo
                    c.set(lerpc(mix(near, g.k(0xFF00_0000), shade), horizon, fog));
                });
            });
            g.buf(0).put(at, c.get());
        });
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use haiku_gpu::{cpu, tgsi};

    #[test]
    fn uguale_alla_cpu() {
        let p = program();
        let code = p.code().unwrap();
        for (w, h, hour16) in [(64, 40, 12 * 16), (97, 61, 2 * 16), (80, 50, 6 * 16 + 3), (120, 30, 19 * 16 + 9), (50, 90, 23 * 16)] {
            let want = crate::art::wallpaper(w, h, hour16);
            let mut out = vec![0u32; (w * h) as usize];
            cpu::run_code(code, &params(w, h, hour16), &mut [&mut out], (w * h) as u32).unwrap();
            for (i, (a, b)) in out.iter().zip(want.px.iter()).enumerate() {
                assert_eq!(a, b, "{w}x{h} ora {hour16}: pixel {i}");
            }
        }
        let mut text = vec![0u8; 128 * 1024];
        let n = tgsi::emit(code, &mut text).unwrap();
        eprintln!("sfondo: {} operazioni, {} registri, {} byte di TGSI", code.ops().len(), code.regs(), n);
    }
}
