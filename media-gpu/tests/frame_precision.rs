use haiku_gpu::surface::{SurfaceError, View, ViewMut};
use haiku_media::{
    bayer::{self, Levels, Pattern},
    frame::*,
    yuv10::*,
};

const COLOR: Colorimetry = Colorimetry {
    matrix: Matrix::Bt709,
    range: Range::Limited,
    transfer: Transfer::Pq,
};

#[test]
fn yuva_4444_preserves_full_chroma_headroom_and_independent_alpha() {
    let y = [0, 4095, 0xffff, 256, 3760];
    let u = [2048, 2048, 0xffff, 2048, 2048];
    let v = [2048, 2048, 0xffff, 2600, 1800];
    let a = [0, 32768, 0xffff, 65535, 32769];
    let p = |d| View::new(d, 2, 2, 3).unwrap();
    let input = Yuva::new(
        [p(&y), p(&u), p(&v)],
        Some((p(&a), Depth::B16)),
        Sampling::Cs444,
        Depth::B12,
        COLOR,
    )
    .unwrap();
    let pad = EncodedRgba([42.0; 4]);
    let mut out = [pad; 6];
    assert_eq!(
        input.to_encoded(&mut ViewMut::new(&mut out, 2, 2, 4).unwrap()),
        Ok(COLOR)
    );
    assert!(out[0].0[0] < 0.0 && out[1].0[0] > 1.0);
    assert_eq!(out[0].0[3], 0.0);
    assert_eq!(out[4].0[3], 1.0);
    assert!(out[5].0[3] > out[1].0[3]);
    assert!(out[4].0[0] > out[4].0[2]);
    assert!(out[5].0[0] < out[5].0[2]);
    assert_eq!(&out[2..4], &[pad; 2]);
}

#[test]
fn odd_422_and_420_validate_visible_samples_not_padding() {
    let y = [64; 9];
    let uv = [512; 6];
    let l = || View::new(&y, 3, 3, 3).unwrap();
    let p = |rows| View::new(&uv, 2, rows, 2).unwrap();
    for (sampling, rows) in [(Sampling::Cs420, 2), (Sampling::Cs422, 3)] {
        let frame = Yuva::new([l(), p(rows), p(rows)], None, sampling, Depth::B10, COLOR).unwrap();
        let mut out = [EncodedRgba::default(); 9];
        frame
            .to_encoded(&mut ViewMut::new(&mut out, 3, 3, 3).unwrap())
            .unwrap();
        assert_eq!(out, [EncodedRgba([0.0, 0.0, 0.0, 1.0]); 9]);
    }
    assert!(matches!(
        Yuva::new([l(), p(3), p(3)], None, Sampling::Cs420, Depth::B10, COLOR),
        Err(FrameError::Layout(SurfaceError::Region))
    ));
    assert!(matches!(
        Yuva::new([l(), p(3), p(3)], None, Sampling::Cs422, Depth::B8, COLOR),
        Err(FrameError::SampleOutsideDepth)
    ));
}

#[test]
fn float_plane_pack_is_bit_preserving() {
    let g = [-0.0f32, 0.12345677];
    let b = [f32::from_bits(0x7fc00100), -7.0];
    let r = [8.0, 0.12345679];
    let a = [0.0, 0.12312312];
    let p = |v| View::new(v, 2, 1, 2).unwrap();
    let mut dst = [[0.0; 4]; 2];
    pack_gbr_f32(
        [p(&g), p(&b), p(&r)],
        Some(p(&a)),
        &mut ViewMut::new(&mut dst, 2, 1, 2).unwrap(),
    )
    .unwrap();
    for x in 0..2 {
        assert_eq!(
            dst[x].map(f32::to_bits),
            [r[x], g[x], b[x], a[x]].map(f32::to_bits)
        );
    }
}

#[test]
fn all_bayer_patterns_and_edges_preserve_camera_linear_values() {
    for (pattern, phase_values) in [
        (Pattern::Rggb, [24, 6, 6, 3]),
        (Pattern::Bggr, [3, 6, 6, 24]),
        (Pattern::Grbg, [6, 24, 3, 6]),
        (Pattern::Gbrg, [6, 3, 24, 6]),
    ] {
        let black = [8, 10, 4, 14];
        let white = black.map(|v| v + 16);
        let mut cfa = [0; 9];
        for y in 0..3 {
            for x in 0..3 {
                let p = (y % 2) * 2 + x % 2;
                cfa[y * 3 + x] = black[p] + phase_values[p] - 4;
            }
        }
        let src = View::new(&cfa, 3, 3, 3).unwrap();
        let mut out = [[0.0; 4]; 9];
        bayer::demosaic(
            &src,
            pattern,
            Levels { black, white },
            &mut ViewMut::new(&mut out, 3, 3, 3).unwrap(),
        )
        .unwrap();
        assert_eq!(out, [[1.25, 0.125, -0.0625, 1.0]; 9]);
        let previous = out;
        assert_eq!(
            bayer::demosaic(
                &src,
                pattern,
                Levels {
                    black,
                    white: black
                },
                &mut ViewMut::new(&mut out, 3, 3, 3).unwrap()
            ),
            Err(bayer::Error::Levels)
        );
        assert_eq!(out, previous);
    }
}
