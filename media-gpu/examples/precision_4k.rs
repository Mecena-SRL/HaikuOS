//! Misura dell'host per i pass CPU, non un benchmark di GPU o playback.
use haiku_gpu::composite::{blit, Blend, Blit, Filter, LinearRgba16 as P};
use haiku_gpu::surface::{Rect, View, ViewMut};
use haiku_media::yuv10::{Colorimetry, EncodedRgbWide, Layout, Matrix, Range, Transfer, Yuv10};
use std::hint::black_box;
use std::time::Instant;

fn median(name: &str, mut work: impl FnMut() -> u128) {
    black_box(work());
    let mut xs = [0; 9];
    for x in &mut xs {
        *x = work();
    }
    xs.sort_unstable();
    println!(
        "{name}: mediana {} µs, p90 campionario {} µs (9 misure)",
        xs[4], xs[8]
    );
}

fn main() {
    let (w, h) = (3840, 2160);
    let count = usize::from(w) * usize::from(h);
    let bg = P::from_straight(7000, 9000, 20_000, u16::MAX);
    let source: Vec<_> = (0..count)
        .map(|i| {
            let shade = (i as u16).wrapping_mul(23419);
            P::from_straight(shade, 9000, 40_000, (shade / 2) + 99)
        })
        .collect();
    let mut output = vec![bg; count];
    let rect = Rect::full(w, h);
    let src = View::new(&source, w, h, w.into()).unwrap();
    let p = Blit {
        from: rect,
        to: rect,
        filter: Filter::Bilinear,
        blend: Blend::SourceOver,
        gain_q16: 65_536,
    };
    println!(
        "3840×2160, CPU; SSE2 abilitato nel binario: {}",
        cfg!(all(target_arch = "x86_64", target_feature = "sse2"))
    );
    median("RGBA16 source-over scalare", || {
        output.fill(bg);
        let t = Instant::now();
        for (&s, d) in black_box(&source)
            .iter()
            .zip(black_box(&mut output).iter_mut())
        {
            *d = s.over(*d);
        }
        black_box(&output);
        t.elapsed().as_micros()
    });
    median("RGBA16 source-over blit", || {
        output.fill(bg);
        let t = Instant::now();
        blit(
            black_box(&src),
            &mut ViewMut::new(black_box(&mut output), w, h, w.into()).unwrap(),
            p,
        )
        .unwrap();
        black_box(&output);
        t.elapsed().as_micros()
    });
    assert_eq!(output[count / 2], source[count / 2].over(bg));
    drop(source);
    drop(output);
    let input: Vec<_> = (0..count).map(|i| ((i % 1024) as u16) << 6).collect();
    let uv = vec![[510u16 << 6, 513u16 << 6]; count / 2];
    let yuv = Yuv10::new(
        View::new(&input, w, h, w.into()).unwrap(),
        View::new(&uv, w / 2, h, (w / 2).into()).unwrap(),
        Layout::P210,
        Colorimetry {
            matrix: Matrix::Bt709,
            range: Range::Limited,
            transfer: Transfer::Bt709,
        },
    )
    .unwrap();
    let mut rgb = vec![EncodedRgbWide::default(); count];
    median("P210 → RGB wide (BT.709, limited)", || {
        let t = Instant::now();
        yuv.convert_wide(&mut ViewMut::new(black_box(&mut rgb), w, h, w.into()).unwrap())
            .unwrap();
        black_box(&rgb);
        t.elapsed().as_micros()
    });
    assert_ne!(rgb[100], rgb[101]);
}
