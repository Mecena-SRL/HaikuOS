use haiku_gpu::composite::{blit, Blend, Blit, Filter, LinearRgba16 as P};
use haiku_gpu::surface::{Rect, SurfaceError, View, ViewMut};

fn pass(from: Rect, to: Rect, filter: Filter, blend: Blend) -> Blit {
    Blit {
        from,
        to,
        filter,
        blend,
        gain_q16: 65_536,
    }
}

#[test]
fn over_16_bit_confrontato_con_divisione_esatta() {
    let mut state = 0xc13e0421u32;
    let mut draw = || {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        (state >> 16) as u16
    };
    for _ in 0..100_000 {
        let fa = draw();
        let ba = draw();
        let f = P::from_straight(draw(), draw(), draw(), fa);
        let b = P::from_straight(draw(), draw(), draw(), ba);
        let (x, y) = (f.premultiplied(), b.premultiplied());
        let exact: [u16; 4] = core::array::from_fn(|i| {
            (u64::from(x[i]) + (u64::from(y[i]) * u64::from(u16::MAX - fa) + 32_767) / 65_535)
                as u16
        });
        assert_eq!(f.over(b).premultiplied(), exact);
    }
    assert!(P::from_premultiplied(5, 0, 0, 4).is_none());
    let red = P::from_straight(u16::MAX, 0, 0, u16::MAX);
    assert_eq!(P::TRANSPARENT.over(red), red);
    assert_eq!(red.over(P::TRANSPARENT), red);
}

#[test]
fn filtro_bilineare_premoltiplicato_non_crea_aloni() {
    let source = [
        P::from_straight(0, 65_535, 0, 0),
        P::from_straight(65_535, 0, 0, 65_535),
    ];
    let src = View::new(&source, 2, 1, 2).unwrap();
    let blue = P::from_straight(0, 0, 65_535, 65_535);
    let mut dest = [blue];
    let mut dst = ViewMut::new(&mut dest, 1, 1, 1).unwrap();
    blit(
        &src,
        &mut dst,
        pass(
            Rect::full(2, 1),
            Rect::full(1, 1),
            Filter::Bilinear,
            Blend::SourceOver,
        ),
    )
    .unwrap();
    assert_eq!(dest[0].premultiplied(), [32_768, 0, 32_767, 65_535]);
}

#[test]
fn filtri_e_guadagno_rispettano_il_centromappa_e_alpha() {
    let source = [
        P::from_straight(0, 0, 0, 65_535),
        P::from_straight(6000, 0, 0, 65_535),
        P::from_straight(18_000, 0, 0, 65_535),
        P::from_straight(36_000, 0, 0, 65_535),
    ];
    let src = View::new(&source, 2, 2, 2).unwrap();
    let mut dest = [P::TRANSPARENT; 9];
    let mut dst = ViewMut::new(&mut dest, 3, 3, 3).unwrap();
    let mut operation = pass(
        Rect::full(2, 2),
        Rect::full(3, 3),
        Filter::Bilinear,
        Blend::Replace,
    );
    operation.gain_q16 = 131_072;
    blit(&src, &mut dst, operation).unwrap();
    assert_eq!(dest[0].premultiplied(), [0, 0, 0, 65_535]);
    assert_eq!(dest[4].premultiplied(), [30_000, 0, 0, 65_535]);
    assert_eq!(dest[8].premultiplied(), [65_535, 0, 0, 65_535]);
    let p = P::from_premultiplied(60, 10, 0, 100).unwrap();
    assert_eq!(p.gain(131_072).premultiplied(), [100, 20, 0, 100]);
}

#[test]
fn copia_1a1_non_tocca_padding_e_rettangolo_errato_non_scrive() {
    let a = P::from_straight(0, 4000, 0, 65_535);
    let pad = P::from_straight(65_535, 0, 0, 65_535);
    let source = [pad, a, pad, pad, a, pad];
    let src = View::new(&source, 2, 2, 3).unwrap();
    let mut dest = [pad; 7];
    let reg = Rect {
        x: 1,
        y: 0,
        w: 1,
        h: 2,
    };
    {
        let mut dst = ViewMut::new(&mut dest, 2, 2, 4).unwrap();
        let invalid = Rect { x: u16::MAX, ..reg };
        assert_eq!(
            blit(
                &src,
                &mut dst,
                pass(reg, invalid, Filter::Nearest, Blend::Replace)
            ),
            Err(SurfaceError::Region),
        );
    }
    assert_eq!(dest, [pad; 7]);
    let mut dst = ViewMut::new(&mut dest, 2, 2, 4).unwrap();
    blit(
        &src,
        &mut dst,
        pass(reg, reg, Filter::Nearest, Blend::Replace),
    )
    .unwrap();
    assert_eq!(dest, [pad, a, pad, pad, pad, a, pad]);
    assert!(matches!(
        View::new(&source, 2, 2, 1),
        Err(SurfaceError::Stride)
    ));
    assert!(matches!(
        View::new(&source, 2, 3, usize::MAX),
        Err(SurfaceError::Buffer)
    ));
}

#[test]
fn over_per_righe_pari_allo_scalare_con_allineamento_e_coda_dispari() {
    let n = 257;
    let mut source = vec![P::TRANSPARENT; n + 4];
    let mut dest = source.clone();
    let mut state = 0x375983a3u32;
    let mut draw = || {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        (state >> 16) as u16
    };
    for (a, b) in source.iter_mut().zip(&mut dest) {
        *a = P::from_straight(draw(), draw(), draw(), draw());
        *b = P::from_straight(draw(), draw(), draw(), draw());
    }
    source[1] = P::TRANSPARENT;
    source[2] = P::from_straight(65535, 0, 65535, 65535);
    let mut expected = dest.clone();
    for (&f, b) in source[1..1 + n].iter().zip(&mut expected[2..2 + n]) {
        *b = f.over(*b);
    }
    let sv = View::new(&source[1..], n as u16, 1, n + 1).unwrap();
    let mut dv = ViewMut::new(&mut dest[2..], n as u16, 1, n + 1).unwrap();
    let rect = Rect::full(n as u16, 1);
    blit(
        &sv,
        &mut dv,
        pass(rect, rect, Filter::Bilinear, Blend::SourceOver),
    )
    .unwrap();
    assert_eq!(dest, expected);
}
