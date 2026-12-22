use haiku_gpu::{
    cpu,
    rgba32::{self, Dispatch, Premul},
    surface::{SurfaceError, View, ViewMut},
    tgsi,
};

#[test]
fn float_over_preserves_highlights_negative_and_padding() {
    let fg = Premul::from_straight([8.0, -2.0, 0.125, 0.25]);
    let bg = Premul::from_straight([2.0, 1.0, 4.0, 0.5]);
    assert_eq!(fg.over(bg).0, [2.75, -0.125, 1.53125, 0.625]);
    assert_eq!(Premul::default().over(bg), bg);
    let mut dst = [Premul([42.0; 4]); 5];
    let a = [fg; 3];
    let b = [bg; 3];
    let a = View::new(&a, 1, 2, 2).unwrap();
    let b = View::new(&b, 1, 2, 2).unwrap();
    assert_eq!(
        rgba32::source_over(&a, &b, &mut ViewMut::new(&mut dst, 1, 1, 3).unwrap()),
        Err(SurfaceError::Region)
    );
    assert_eq!(dst, [Premul([42.0; 4]); 5]);
    rgba32::source_over(&a, &b, &mut ViewMut::new(&mut dst, 1, 2, 3).unwrap()).unwrap();
    assert_eq!(
        dst,
        [
            fg.over(bg),
            Premul([42.0; 4]),
            Premul([42.0; 4]),
            fg.over(bg),
            Premul([42.0; 4])
        ]
    );
}

#[test]
fn compute_ir_matches_reference_and_emits_gpu_float_ops() {
    let d = Dispatch::new(67).unwrap();
    assert_eq!(d.buffer_bytes(), 67 * 16);
    assert_eq!(Dispatch::new(0), None);
    assert_eq!(Dispatch::new(u32::MAX / 16 + 1), None);
    let mut f = Vec::new();
    let mut b = Vec::new();
    let mut expected = Vec::new();
    for i in 0..67 {
        let fg = Premul::from_straight([i as f32 * 0.5, -0.32, 0.25, i as f32 / 66.0]);
        let bg = Premul::from_straight([1.37, 5.0, 2.0, 0.75]);
        f.extend(fg.0.map(f32::to_bits));
        b.extend(bg.0.map(f32::to_bits));
        expected.extend(fg.over(bg).0.map(f32::to_bits));
    }
    let p = rgba32::program();
    let mut out = vec![0; expected.len()];
    cpu::run(&p, &d.params(), &mut [&mut f, &mut b, &mut out], d.pixels()).unwrap();
    assert_eq!(out, expected);
    let mut text = [0; 4096];
    let n = tgsi::emit(p.code().unwrap(), &mut text).unwrap();
    let shader = core::str::from_utf8(&text[..n]).unwrap();
    assert_eq!(
        shader
            .lines()
            .filter(|l| l.trim().starts_with("MUL "))
            .count(),
        4
    );
    assert_eq!(
        shader
            .lines()
            .filter(|l| l.trim().starts_with("ADD "))
            .count(),
        5
    );
}
