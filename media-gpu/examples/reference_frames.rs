//! Test harness for the exact decoded fixture layouts in scripts/test-reference.sh.
//! FFmpeg is an external reference executable, not linked to the SDK.
use std::io::{self, Read};

use haiku_gpu::{
    rgba32::Premul,
    surface::{View, ViewMut},
};
use haiku_media::{
    frame::{self, Depth, EncodedRgba, Sampling, Yuva},
    yuv10::{Colorimetry, Matrix, Range, Transfer},
};

fn main() {
    const W: u16 = 32;
    const H: u16 = 32;
    const N: usize = W as usize * H as usize;
    let mode = std::env::args().nth(1).expect("fixture mode");
    if mode == "write-exr" {
        use haiku_media::exr::{encode_rgba32, Compression, Effort};
        let path = std::env::args().nth(2).expect("fixture path");
        let fixture = [[8.125, -0.5, 0.125, 0.3125]; N];
        let src = View::new(&fixture, W, H, W.into()).unwrap();
        let data = encode_rgba32(&src, Compression::Zip, Effort::SmallestOfThree);
        assert!(data.len() < N * 16);
        std::fs::write(path, data).unwrap();
        return;
    }
    if mode == "exr-file" {
        let path = std::env::args().nth(2).expect("fixture path");
        let file = std::fs::read(path).unwrap();
        let image = haiku_media::exr::Scanlines::parse(&file).unwrap();
        assert_eq!(image.dimensions(), (W, H));
        let mut out = [[0.0; 4]; N];
        image
            .decode(&mut ViewMut::new(&mut out, W, H, W.into()).unwrap())
            .unwrap();
        assert_eq!(out, [[8.125, -0.5, 0.125, 0.3125]; N]);
        for len in [0, 7, file.len() / 2, file.len() - 1] {
            assert!(haiku_media::exr::Scanlines::parse(&file[..len]).is_err());
        }
        println!("OK native OpenEXR: {N} pixels");
        return;
    }
    let mut bytes = vec![];
    io::stdin()
        .take((N * 16 + 1) as u64)
        .read_to_end(&mut bytes)
        .unwrap();
    if mode == "exr" {
        assert_eq!(bytes.len(), N * 16);
        let floats: Vec<_> = bytes
            .chunks_exact(4)
            .map(|w| f32::from_le_bytes(w.try_into().unwrap()))
            .collect();
        let p = |i| View::new(&floats[i * N..(i + 1) * N], W, H, W.into()).unwrap();
        let mut out = [[0.0; 4]; N];
        frame::pack_gbr_f32(
            [p(0), p(1), p(2)],
            Some(p(3)),
            &mut ViewMut::new(&mut out, W, H, W.into()).unwrap(),
        )
        .unwrap();
        for px in out {
            assert_eq!(px, [8.125, -0.5, 0.125, 0.3125]);
            // OpenEXR fixture contains associated linear RGB, not straight RGB.
            assert_eq!(
                Premul(px).over(Premul([1.0; 4])).0,
                [8.8125, 0.1875, 0.8125, 1.0]
            );
        }
    } else {
        let (sampling, depth, width, height, alpha, words) = match mode.as_str() {
            "422" => (Sampling::Cs422, Depth::B10, W / 2, H, false, true),
            "4444" => (Sampling::Cs444, Depth::B12, W, H, true, true),
            "420" => (Sampling::Cs420, Depth::B8, W / 2, H / 2, false, false),
            _ => panic!("unknown fixture mode"),
        };
        let cn = usize::from(width) * usize::from(height);
        let len = N + 2 * cn + if alpha { N } else { 0 };
        assert_eq!(bytes.len(), len * if words { 2 } else { 1 });
        let data: Vec<u16> = if words {
            bytes
                .chunks_exact(2)
                .map(|w| u16::from_le_bytes(w.try_into().unwrap()))
                .collect()
        } else {
            bytes.into_iter().map(u16::from).collect()
        };
        let y = View::new(&data[..N], W, H, W.into()).unwrap();
        let c = |at| View::new(&data[at..at + cn], width, height, width.into()).unwrap();
        let a = alpha.then(|| {
            (
                View::new(&data[N + 2 * cn..], W, H, W.into()).unwrap(),
                depth,
            )
        });
        let color = Colorimetry {
            matrix: Matrix::Bt709,
            range: Range::Limited,
            transfer: Transfer::Bt709,
        };
        let f = Yuva::new([y, c(N), c(N + cn)], a, sampling, depth, color).unwrap();
        let mut out = [EncodedRgba::default(); N];
        assert_eq!(
            f.to_encoded(&mut ViewMut::new(&mut out, W, H, W.into()).unwrap())
                .unwrap(),
            color
        );
        for (i, EncodedRgba([r, g, b, a])) in out.into_iter().enumerate() {
            assert!((r - 0.5).abs() < 0.015 && (g - 0.5).abs() < 0.015 && (b - 0.5).abs() < 0.015);
            let want_a = if !alpha || i % usize::from(W) >= 16 {
                1.0
            } else {
                0.0
            };
            assert!((a - want_a).abs() < 0.004);
        }
    }
    println!("OK {mode}: {N} pixels");
}
