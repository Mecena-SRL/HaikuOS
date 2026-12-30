use haiku_touch::apple::{Switch, Trackpad};

/// Un rapporto dei formati dei MacBook: x e y (in su) delle dita, e il pulsante. 5 = quello dei Mac col T2.
fn report(kind: u8, fingers: &[(i16, i16)], press: bool) -> Vec<u8> {
    let (button, first, size, delta) = match kind {
        2 => (15, 30, 28, 0),
        3 => (23, 38, 28, 0),
        4 => (31, 46, 30, 2),
        _ => (1, 46, 30, 2),
    };
    let mut r = vec![0u8; first];
    r[button] = press as u8;
    if kind == 5 {
        (r[0], r[30]) = (2, fingers.len() as u8);
    }
    for &(x, y) in fingers {
        let mut f = vec![0u8; size];
        f[delta + 2..delta + 4].copy_from_slice(&x.to_le_bytes());
        f[delta + 4..delta + 6].copy_from_slice(&y.to_le_bytes());
        f[delta + 16] = 100;
        r.extend(f);
    }
    r
}

#[test]
fn stessi_gesti_su_ogni_modello() {
    // Pro Retina 2012, Air 2013, Pro 2015, Pro 16" col T2.
    let models = [(0x0262, 2, Switch::Old), (0x0291, 3, Switch::None), (0x0273, 4, Switch::New), (0x0340, 5, Switch::New)];
    for (product, kind, switch) in models {
        let mut p = Trackpad::new(product).unwrap();
        assert_eq!(p.switch, switch);
        let mut feed = |f: &[(i16, i16)], press, t: u64| {
            let mut s = (0u8, 0i32, 0i32, 0i32);
            p.feed(&report(kind, f, press), t, &mut |m| {
                s = (m[0], s.1 + m[1] as i8 as i32, s.2 + m[2] as i8 as i32, s.3 + m[3] as i8 as i32)
            });
            s
        };
        // Un dito verso destra e in su.
        let mut m = (0, 0, 0, 0);
        for k in 0..21 {
            m = feed(&[(k * 50, k * 50)], false, k as u64 * 10_000);
        }
        assert!(m.0 == 0 && m.1 >= 3 && m.2 <= -3 && m.3 == 0, "{product:x} {m:?}");
        feed(&[], false, 300_000);
        // Due dita in su, che nel rapporto si scambiano di posto: il puntatore sta fermo, la rotella gira.
        let mut sum = (0, 0, 0);
        for k in 0..20i16 {
            let (a, b) = ((0, k * 100), (1800, k * 100));
            let m = feed(&if k & 1 == 0 { [a, b] } else { [b, a] }, false, 1_000_000 + k as u64 * 10_000);
            sum = (sum.0 + m.1, sum.1 + m.2, sum.2 + m.3);
        }
        assert!(sum.0 == 0 && sum.1 == 0 && sum.2.abs() >= 3, "{product:x} {sum:?}");
        feed(&[], false, 1_500_000);
        // Schiacciato con un dito: sinistro; con due: destro.
        feed(&[(0, 3000)], false, 3_000_000);
        assert_eq!(feed(&[(0, 3000)], true, 3_010_000).0, 1);
        feed(&[], false, 3_020_000);
        feed(&[(0, 3000), (1800, 3000)], false, 4_000_000);
        assert_eq!(feed(&[(0, 3000), (1800, 3000)], true, 4_010_000).0, 2);
        feed(&[], false, 4_020_000);
        // Tocco breve con due dita: destro, che poi si lascia da solo.
        feed(&[(0, 3000), (1800, 3000)], false, 5_000_000);
        assert_eq!(feed(&[], false, 5_050_000).0, 2);
        let mut got = Vec::new();
        assert!(!p.tick(5_500_000, &mut |m| got.push(m)));
        assert_eq!(got, [[0; 4]]);
    }
}

#[test]
fn magic_trackpad() {
    let mut p = Trackpad::new(0x0265).unwrap();
    // x e y (in su) come le manda lui: 13 bit l'uno, col segno.
    let r = |x: i32, y: i32, press: u8| {
        let v = (x as u32 & 0x1FFF) | (y as u32 & 0x1FFF) << 13 | 0x80 << 24;
        let mut r = vec![2, press, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        r.extend(v.to_le_bytes());
        r.extend([10, 10, 20, 30, 7]);
        r
    };
    let mut got = Vec::new();
    for k in 0..20 {
        p.feed(&r(-3000 + k * 30, 500 + k * 30, 0), k as u64 * 10_000, &mut |m| got.push(m));
    }
    let l = *got.last().unwrap();
    assert!(got.iter().all(|m| m[0] == 0 && m[1] as i8 >= 0 && m[2] as i8 <= 0) && l[1] >= 1 && l[2] as i8 <= -1, "{got:?}");
    got.clear();
    p.feed(&r(0, 0, 1), 300_000, &mut |m| got.push(m));
    assert_eq!(got.last().unwrap()[0], 1);
}

#[test]
fn modo_perso_e_rapporti_rovinati() {
    let mut p = Trackpad::new(0x0262).unwrap();
    let mut no = |m| panic!("{m:?}");
    // Un rapporto da mouse: va richiesto il modo, non più di una volta al secondo. Due byte sono la risposta al modo.
    p.feed(&[0, 5, 5, 0, 0, 0, 0, 0], 2_000_000, &mut no);
    assert!(p.tick(2_000_000, &mut no) && !p.tick(2_000_000, &mut no));
    p.feed(&[0; 8], 2_500_000, &mut no);
    p.feed(&[0; 2], 9_500_000, &mut no);
    assert!(!p.tick(9_600_000, &mut no));
    assert!(Trackpad::new(0x0221).is_none());
    // I più nuovi intanto fanno da mouse.
    let (mut p, mut got) = (Trackpad::new(0x027A).unwrap(), Vec::new());
    p.feed(&[2, 1, 5, 0xFB, 0, 0, 0, 0], 2_000_000, &mut |m| got.push(m));
    assert!(p.tick(2_000_000, &mut |_| {}));
    assert_eq!(got, [[1, 5, 0xFB, 0]]);
    let mut x = 7u32;
    for product in [0x0262, 0x0291, 0x0273, 0x0340, 0x0324] {
        let mut p = Trackpad::new(product).unwrap();
        for t in 0..20_000u64 {
            let n = 46 + 30 * (t % 17) as usize + (t % 3) as usize;
            let mut r: Vec<u8> = (0..n)
                .map(|_| {
                    x = x.wrapping_mul(1664525).wrapping_add(1013904223);
                    (x >> 16) as u8
                })
                .collect();
            r[0] = 2;
            p.feed(&r, t * 8_000, &mut |_| {});
            p.tick(t * 8_000, &mut |_| {});
        }
    }
}
