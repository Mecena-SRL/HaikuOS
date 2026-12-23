//! Da sola: `set_registra` vale per tutto il programma, e le altre prove guardano la stessa barra.
use haiku_desk::Desk;

#[test]
fn il_microfono_acceso_si_vede() {
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    d.settle();
    let mut ambra = |on: bool| {
        haiku_desk::suono::set_registra(on);
        assert!(d.tick(d.now + 16) || !on, "si ridisegna subito");
        let mut b = vec![0u32; 1280 * 800];
        d.frame(&mut b, 1280);
        b[..1280 * d.th.bar_h as usize].iter().filter(|c| **c >> 16 & 0xFF > 0xC0 && **c & 0xFF < 0x60).count()
    };
    let spento = ambra(false);
    assert!(ambra(true) > spento + 100, "la capsula ambra col microfono");
}
