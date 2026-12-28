use haiku_desk::fs::{Fs, Kind};

/// Ritaglio a metà, un tratto e PNG: la copia sta in Immagini, l'originale resta.
#[test]
fn copia_ritagliata() {
    let mut fs = Fs::new();
    let id = fs.add(fs.desktop, "a.jpg", Kind::Image { scene: haiku_desk::art::Scene::Sunset, seed: 1, w: 400, h: 200, cap: 0 }, 1, 0);
    let mut d = vec![0, 2];
    for v in [0u16, 0, 0, 5000, 10_000, 2, 0, 5000, 5000, 5000] {
        d.extend_from_slice(&v.to_le_bytes());
    }
    let nome = haiku_desk::ritocca::copia(&mut fs, id, &d, 0).unwrap();
    assert_eq!(nome, "a (modificata).png");
    let f = fs.lookup(fs.pictures, &nome).unwrap();
    assert!(matches!(fs.node(f).kind, Kind::Image { w: 200, h: 200, .. }));
    assert!(fs.exists(id));
}
