use haiku_usb::trackpad::pad;

fn report(fingers: &[(i16, i16)], press: bool) -> Vec<u8> {
    let mut r = vec![0u8; 30];
    r[15] = press as u8;
    for &(x, y) in fingers {
        let mut f = [0u8; 28];
        f[2..4].copy_from_slice(&x.to_le_bytes());
        f[4..6].copy_from_slice(&y.to_le_bytes());
        f[16] = 100;
        r.extend(f);
    }
    r
}

#[test]
fn muove_scorre_e_tocca() {
    let mut p = pad(0x0259).unwrap();
    let mut got = Vec::new();
    let mut feed = |f: &[(i16, i16)], press, t| {
        got.clear();
        p.feed(&report(f, press), t, |m| got.push(m));
        got.clone()
    };
    // Un dito a destra e in alto: dx positivo, dy HID negativo.
    feed(&[(0, 0)], false, 0);
    assert_eq!(feed(&[(120, 240)], false, 10_000), [[0, 25, -50i8 as u8, 0]]);
    feed(&[], false, 500_000);
    // Due dita in su: rotella in giù, puntatore fermo.
    feed(&[(0, 0), (900, 0)], false, 1_000_000);
    assert_eq!(feed(&[(0, 500), (900, 500)], false, 1_010_000), [[0, 0, 0, -2i8 as u8]]);
    feed(&[], false, 1_500_000);
    // Tocco breve con due dita: clic destro e rilascio.
    feed(&[(0, 0), (900, 0)], false, 2_000_000);
    assert_eq!(feed(&[], false, 2_050_000), [[2, 0, 0, 0], [0, 0, 0, 0]]);
    // Due dita che si allargano: pizzico in avanti, niente scorrimento; che si stringono: indietro.
    feed(&[(0, 0), (900, 0)], false, 2_500_000);
    assert_eq!(feed(&[(-450, 0), (1350, 0)], false, 2_510_000), [[8, 0, 0, 2]]);
    assert_eq!(feed(&[(0, 0), (900, 0)], false, 2_520_000), [[8, 0, 0, -2i8 as u8]]);
    feed(&[], false, 2_900_000);
    // Premuto: clic sinistro.
    assert_eq!(feed(&[(0, 0)], true, 3_000_000), [[1, 0, 0, 0]]);
    feed(&[], false, 3_500_000);
    // Tre dita a sinistra: un solo gesto, verso il tavolo di destra.
    let tre = |x: i16| [(x, 0), (x + 900, 0), (x + 1800, 0)];
    feed(&tre(1000), false, 4_000_000);
    assert_eq!(feed(&tre(0), false, 4_010_000), [[64, 0, 0, 0]]);
    assert_eq!(feed(&tre(-1000), false, 4_020_000), [[0, 0, 0, 0]]);
    feed(&[], false, 4_500_000);
    // Di lato con due dita.
    feed(&[(0, 0), (900, 0)], false, 5_000_000);
    assert_eq!(feed(&[(-500, 0), (400, 0)], false, 5_010_000), [[128, 0, 0, -2i8 as u8]]);
    // Alzate di slancio continua da sé, rallentando, e un tocco lo ferma senza cliccare.
    assert_eq!(feed(&[], false, 5_020_000), [[0, 0, 0, 0]]);
    let mut dopo = Vec::new();
    p.tick(5_040_000, |m| dopo.push(m));
    assert!(matches!(dopo[..], [[128, 0, 0, z]] if (z as i8) < 0));
    let mut tocco = Vec::new();
    p.feed(&report(&[(0, 0)], false), 5_050_000, |m| tocco.push(m));
    p.feed(&report(&[], false), 5_060_000, |m| tocco.push(m));
    p.tick(5_200_000, |m| tocco.push(m));
    assert_eq!(tocco, [[0; 4], [0; 4]]);
    // Si preme con un dito e si trascina con l'altro: resta il sinistro e segue quello che si muove.
    let mut got = Vec::new();
    p.feed(&report(&[(0, 0)], true), 6_000_000, |m| got.push(m));
    p.feed(&report(&[(0, 0), (900, 0)], true), 6_010_000, |m| got.push(m));
    p.feed(&report(&[(0, 0), (1140, 0)], true), 6_020_000, |m| got.push(m));
    assert_eq!(got, [[1, 0, 0, 0], [1, 0, 0, 0], [1, 39, 0, 0]]);
}
