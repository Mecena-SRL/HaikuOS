//! Esempio riproducibile: benchmark CPU 4K→1080p, senza includere le allocazioni.
//! Non misura virgl o GPU fisiche.
use haiku_fusion::resize::{FrameSize, Resize};
use std::hint::black_box;
use std::time::Instant;

fn main() {
    let src = FrameSize::new(3840, 2160).unwrap();
    let dst = FrameSize::new(1920, 1080).unwrap();
    let resize = Resize { src, dst };
    let input: Vec<_> = (0..src.pixels()).map(|i| (i as u32).wrapping_mul(0x9e37_79b9)).collect();
    let mut output = vec![0u32; dst.pixels()];
    resize.cpu(&input, &mut output, 0, dst.height()).unwrap();
    assert_eq!(output[0], input[0]);
    assert_eq!(output[dst.pixels() - 1], input[2158 * 3840 + 3838]);
    let mut micros = [0u128; 11];
    for t in &mut micros {
        let start = Instant::now();
        black_box(resize).cpu(black_box(&input), black_box(&mut output), 0, dst.height()).unwrap();
        *t = start.elapsed().as_micros();
        black_box(&output);
    }
    micros.sort_unstable();
    println!(
        "3840×2160 → 1920×1080 RGBA8, solo CPU: mediana {} µs, p90 {} µs ({} misure)",
        micros[micros.len() / 2], micros[9], micros.len()
    );
}
