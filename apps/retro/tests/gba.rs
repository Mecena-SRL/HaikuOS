//! La nostra ROM di `gba/` deve partire e disegnare la scrivania. Le prove del processore e della memoria
//! (jsmolka/gba-tests, MIT) non stanno nel repo: si fanno girare con `examples/gira`.
#[test]
fn la_nostra_rom_parte() {
    let rom = std::fs::read("../../gba/haiku-gba.gba").unwrap();
    let mut c = retro::open("haiku-gba.gba", rom).unwrap();
    for _ in 0..120 { c.frame(0); }
    let (w, h, px) = c.video();
    assert_eq!((w, h), (240, 160));
    assert!(px.iter().any(|&p| p != px[0]), "schermo di un colore solo");
}
