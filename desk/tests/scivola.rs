//! Ingrandire e affiancare non saltano: il foglio passa per le misure di mezzo.
use haiku_desk::app::AppKind;
use haiku_desk::Desk;

#[test]
fn il_foglio_scivola_quando_cambia_misura() {
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    d.event(haiku_desk::input::Event::Key(haiku_desk::input::Key::Enter, haiku_desk::input::Mods::NONE));
    let id = d.open(AppKind::Files, None);
    d.settle();
    let foto = |d: &mut Desk, ms: u32| {
        d.tick(d.now + ms);
        let mut b = vec![0u32; 1280 * 800];
        d.invalidate();
        d.frame(&mut b, 1280);
        b
    };
    let prima = foto(&mut d, 0);
    for cambia in [(|d: &mut Desk, id| d.zoom(id)) as fn(&mut Desk, u32), |d, id| d.tile(id, 0)] {
        cambia(&mut d, id);
        let (mezzo, fine) = (foto(&mut d, 80), foto(&mut d, 400));
        assert!(mezzo != fine && mezzo != prima, "a metà strada non è né di partenza né arrivato");
        foto(&mut d, 400); // la riga degli strumenti può ancora salire nel titolo
        assert!(foto(&mut d, 400) == foto(&mut d, 100), "arrivato, sta fermo");
    }
}
