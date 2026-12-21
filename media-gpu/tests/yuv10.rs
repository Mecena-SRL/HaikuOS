use haiku_gpu::surface::{SurfaceError, View, ViewMut};
use haiku_media::yuv10::{
    Colorimetry, EncodedRgb16, EncodedRgbWide, Layout, Matrix, Range, Transfer, Yuv10,
};

fn word(n: u16) -> u16 {
    n << 6
}
fn docs(matrix: Matrix, range: Range) -> Colorimetry {
    Colorimetry {
        matrix,
        range,
        transfer: Transfer::Pq,
    }
}

#[test]
fn p210_a_10_bit_conserva_superneri_superbianchi_e_metadati() {
    let y = [
        word(0),
        word(64),
        word(438) | 63,
        word(439),
        word(940),
        word(1023),
    ];
    let uv = [[word(512), word(512)]; 3];
    let c = docs(Matrix::Bt709, Range::Limited);
    let frame = Yuv10::new(
        View::new(&y, 6, 1, 6).unwrap(),
        View::new(&uv, 3, 1, 3).unwrap(),
        Layout::P210,
        c,
    )
    .unwrap();
    let mut wide = [EncodedRgbWide::default(); 6];
    let mut clamped = [EncodedRgb16::default(); 6];
    assert_eq!(
        frame
            .convert_wide(&mut ViewMut::new(&mut wide, 6, 1, 6).unwrap())
            .unwrap(),
        c
    );
    frame
        .convert_clamped(&mut ViewMut::new(&mut clamped, 6, 1, 6).unwrap())
        .unwrap();
    assert!(wide[0].0[0] < 0 && wide[5].0[0] > 65535);
    assert_eq!(clamped[0].0, [0; 3]);
    assert_eq!(wide[1].0, [0; 3]);
    assert!(clamped[3].0[0] > clamped[2].0[0]);
    assert_eq!(clamped[4].0, [65_535; 3]);
    assert_eq!(clamped[5].0, [65_535; 3]);
}

#[test]
fn p010_dispari_stride_e_chroma_diverso_tra_420_e_422() {
    let y = [
        word(400),
        word(400),
        word(400),
        0,
        word(400),
        word(400),
        word(400),
        0,
        word(400),
        word(400),
        word(400),
    ];
    let neutral = [word(512), word(512)];
    let red = [word(512), word(600)];
    let uv = [neutral, neutral, [0; 2], red, red, [0; 2], neutral, neutral];
    let c = docs(Matrix::Bt709, Range::Limited);
    let mut v420 = [EncodedRgbWide([-999; 3]); 11];
    let mut v422 = v420;
    let luma = || View::new(&y, 3, 3, 4).unwrap();
    let f420 = Yuv10::new(luma(), View::new(&uv, 2, 2, 3).unwrap(), Layout::P010, c).unwrap();
    let f422 = Yuv10::new(luma(), View::new(&uv, 2, 3, 3).unwrap(), Layout::P210, c).unwrap();
    f420.convert_wide(&mut ViewMut::new(&mut v420, 3, 3, 4).unwrap())
        .unwrap();
    f422.convert_wide(&mut ViewMut::new(&mut v422, 3, 3, 4).unwrap())
        .unwrap();
    assert_eq!(v420[0], v420[4]);
    assert_ne!(v422[0], v422[4]);
    assert_eq!(v422[0], v422[8]);
    assert_ne!(v420[0], v420[8]);
    assert_eq!(v422[3].0, [-999; 3]);
    assert_eq!(v420[7].0, [-999; 3]);
}

#[test]
fn sei_profili_numerici_vs_riferimento_f64() {
    let mut state = 0xdb9491a9u32;
    let mut sample = || {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        (state >> 22) as u16
    };
    for (m, kr, kb) in [
        (Matrix::Bt601, 0.299, 0.114),
        (Matrix::Bt709, 0.2126, 0.0722),
        (Matrix::Bt2020Ncl, 0.2627, 0.0593),
    ] {
        for range in [Range::Full, Range::Limited] {
            let (base, ys, cs) = if range == Range::Full {
                (0.0, 1023.0, 1023.0)
            } else {
                (64.0, 876.0, 896.0)
            };
            for _ in 0..4096 {
                let (y, cb, cr) = (sample(), sample(), sample());
                let yy = (f64::from(y) - base) / ys;
                let b = (f64::from(cb) - 512.0) / cs;
                let r = (f64::from(cr) - 512.0) / cs;
                let red: f64 = yy + 2.0 * (1.0 - kr) * r;
                let blue: f64 = yy + 2.0 * (1.0 - kb) * b;
                let green: f64 = (yy - kr * red - kb * blue) / (1.0 - kr - kb);
                let reference = [red, green, blue].map(|v| (v * 65535.0).round() as i32);
                let a = [word(y)];
                let uv = [[word(cb), word(cr)]];
                let frame = Yuv10::new(
                    View::new(&a, 1, 1, 1).unwrap(),
                    View::new(&uv, 1, 1, 1).unwrap(),
                    Layout::P010,
                    docs(m, range),
                )
                .unwrap();
                let mut out = [EncodedRgbWide::default()];
                frame
                    .convert_wide(&mut ViewMut::new(&mut out, 1, 1, 1).unwrap())
                    .unwrap();
                for i in 0..3 {
                    assert!(
                        (out[0].0[i] - reference[i]).abs() <= 1,
                        "{:?} vs {reference:?}",
                        out[0].0
                    );
                }
            }
        }
    }
}

#[test]
fn piani_e_uscita_invalidi_non_scrivono() {
    let y = [0u16; 6];
    let uv = [[0u16; 2]; 2];
    let c = docs(Matrix::Bt709, Range::Full);
    let luma = || View::new(&y, 3, 2, 3).unwrap();
    let plane = || View::new(&uv, 2, 1, 2).unwrap();
    assert!(matches!(
        Yuv10::new(luma(), plane(), Layout::P210, c),
        Err(SurfaceError::Region)
    ));
    let good = Yuv10::new(luma(), plane(), Layout::P010, c).unwrap();
    let sentinel = EncodedRgbWide([-10; 3]);
    let mut out = [sentinel; 6];
    assert_eq!(
        good.convert_wide(&mut ViewMut::new(&mut out, 2, 3, 2).unwrap()),
        Err(SurfaceError::Region)
    );
    assert_eq!(out, [sentinel; 6]);
}
