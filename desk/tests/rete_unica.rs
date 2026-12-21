//! Testi della rete unica in Impostazioni › Rete.
use haiku_desk::net::{descrivi, mbit, riepilogo, Via};

fn via(nome: &str, tipo: &'static str, sana: bool, flussi: u32) -> Via {
    Via { nome: nome.into(), tipo, sana, ritardo_ms: 3, velocita: 1_500_000 / 8, capacita: 100_000_000 / 8, flussi }
}

#[test]
fn righe_e_riepilogo() {
    assert_eq!(mbit(12_500_000 / 8), "12,5 Mbit/s");
    assert_eq!(mbit(300_000_000 / 8), "300 Mbit/s");
    let v = [via("igb", "cavo", true, 2), via("ar9271", "Wi-Fi", true, 1), via("usb-net", "USB", false, 0)];
    assert_eq!(descrivi(&v[0]), "igb · cavo · 3 ms · 1,5 di 100 Mbit/s · 2 conn.");
    assert_eq!(descrivi(&v[2]), "usb-net · USB · ferma");
    assert_eq!(riepilogo(&v).unwrap(), "2 schede insieme · 200 Mbit/s · 3 connessioni");
    assert_eq!(riepilogo(&v[..1]), None);
}
