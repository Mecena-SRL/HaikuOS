use haiku_gpu::surface::{View, ViewMut};
use haiku_media::exr::{self, Compression, Effort, Scanlines};

#[test]
fn float_roundtrip_all_modes_including_partial_zip_block_and_stride() {
    let (w, h) = (11, 19);
    let stride: usize = 14;
    let mut image = vec![[42.0; 4]; stride * h as usize];
    for y in 0..h as usize {
        for x in 0..w as usize {
            image[y * stride + x] = [
                x as f32 * 0.01,
                -2.0 * y as f32,
                8.0,
                f32::from_bits(0x7fc0_0000 + (x * y) as u32),
            ];
        }
    }
    let src = View::new(&image, w, h, stride).unwrap();
    let raw = exr::encode_rgba32(&src, Compression::None, Effort::Fast);
    for mode in [Compression::None, Compression::Zips, Compression::Zip] {
        let f = exr::encode_rgba32(&src, mode, Effort::Fast);
        let b = exr::encode_rgba32(&src, mode, Effort::Balanced);
        let data = exr::encode_rgba32(&src, mode, Effort::SmallestOfThree);
        assert!(data.len() <= f.len().min(b.len()));
        if mode != Compression::None {
            assert!(data.len() < raw.len());
        }
        let decoded = Scanlines::parse(&data).unwrap();
        assert_eq!(decoded.compression(), mode);
        let mut out = vec![[42.0f32; 4]; image.len()];
        decoded
            .decode(&mut ViewMut::new(&mut out, w, h, stride).unwrap())
            .unwrap();
        assert!(out
            .iter()
            .zip(&image)
            .all(|(a, b)| a.map(f32::to_bits) == b.map(f32::to_bits)));
    }
}

#[test]
fn damaged_checksum_and_truncation_are_rejected() {
    let image = [[1.0; 4]; 32];
    let view = View::new(&image, 16, 2, 16).unwrap();
    let mut data = exr::encode_rgba32(&view, Compression::Zip, Effort::Balanced);
    assert!(data.len() + 200 < exr::encode_rgba32(&view, Compression::None, Effort::Fast).len());
    assert!(Scanlines::parse(&data[..data.len() - 1]).is_err());
    *data.last_mut().unwrap() ^= 1;
    let mut out = [[-1.0; 4]; 32];
    let reader = Scanlines::parse(&data).unwrap();
    assert_eq!(
        reader.decode(&mut ViewMut::new(&mut out, 16, 2, 16).unwrap()),
        Err(exr::Error::Malformed)
    );
    assert_eq!(out, [[-1.0; 4]; 32]);
}
