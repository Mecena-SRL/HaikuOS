//! Schermate degli strumenti contro una tela che registra testi e riempimenti.

use haiku_gui::layout::Rect;
use haiku_gui::palette::Tok;
use haiku_gui::render::Canvas;
use haiku_strumenti::*;

#[derive(Default)]
struct Tela {
    testi: Vec<String>,
    riempimenti: Vec<(Rect, Tok)>,
}

impl Canvas for Tela {
    fn fill(&mut self, r: Rect, t: Tok) {
        self.riempimenti.push((r, t));
    }
    fn text(&mut self, _x: i32, _y: i32, s: &str, _t: Tok) {
        self.testi.push(s.to_string());
    }
}

fn tela(s: &Strumenti) -> Tela {
    let mut t = Tela::default();
    s.disegna(&mut t, 480, 800);
    t
}

#[test]
fn posizione_con_coordinate_quota_e_traccia() {
    let mut s = Strumenti::new();
    assert!(tela(&s).testi.iter().any(|t| t.contains("satelliti")));
    s.posizione(Punto { lat_e7: 454_598_000, lon_e7: 91_855_000, quota_cm: Some(12_210), velocita_cms: Some(1389), sats: Some(9) });
    s.posizione(Punto { lat_e7: 454_599_000, lon_e7: 91_856_000, ..Punto::default() });
    let t = tela(&s);
    assert!(t.testi.contains(&"45.45990 N  9.18560 E".to_string()), "{:?}", t.testi);
    s.posizione(Punto { lat_e7: -338_688_000, lon_e7: -151_209_300, quota_cm: Some(5820), velocita_cms: Some(1389), sats: Some(9) });
    let t = tela(&s);
    assert!(t.testi.contains(&"33.86880 S  15.12093 W".to_string()), "{:?}", t.testi);
    assert!(t.testi.contains(&"Quota 58 m  Velocita 50 km/h  Satelliti 9".to_string()), "{:?}", t.testi);
    // Tre punti della traccia, l'ultimo più grande (12 px) in accento.
    assert_eq!(t.riempimenti.iter().filter(|(r, k)| *k == Tok::T2 && r.w == 12).count(), 1);
    assert_eq!(t.riempimenti.iter().filter(|(r, k)| *k == Tok::T0 && r.w == 4).count(), 2);
}

#[test]
fn radio_comandi_e_lista_stazioni() {
    let mut s = Strumenti::new();
    s.pagina = Pagina::Radio;
    assert!(tela(&s).testi.iter().any(|t| t.contains("non collegato")));
    assert_eq!(s.tocco(100, 300, 480, 800), None);
    s.radio_presente = true;
    s.freq = 10110;
    s.rssi = 55;
    s.nome = *b"RADIO  1";
    s.nome_ok = true;
    s.stazioni(&[Canale { freq: 8890, rssi: 40 }, Canale { freq: 10110, rssi: 55 }]);
    let t = tela(&s);
    for atteso in ["FM  101.1 MHz", "RADIO  1", "88.9 MHz   segnale 40", "101.1 MHz   segnale 55"] {
        assert!(t.testi.iter().any(|x| x == atteso), "{atteso}: {:?}", t.testi);
    }
    // Riga dei comandi a y 136..184: quattro tasti da 120 px.
    assert_eq!(s.tocco(10, 150, 480, 800), Some(Azione::Cerca { su: false }));
    assert_eq!(s.tocco(130, 150, 480, 800), Some(Azione::Cerca { su: true }));
    assert_eq!(s.tocco(250, 150, 480, 800), Some(Azione::Scansione));
    // Lista: prima stazione a y 192.
    assert_eq!(s.tocco(50, 200, 480, 800), Some(Azione::Sintonizza(8890)));
    assert_eq!(s.tocco(50, 225, 480, 800), Some(Azione::Sintonizza(10110)));
    assert_eq!(s.tocco(50, 260, 480, 800), None);
    assert_eq!(s.tocco(400, 150, 480, 800), Some(Azione::Banda(Banda::Om)));
    s.freq = 657;
    assert!(tela(&s).testi.iter().any(|x| x == "Onde medie  657 kHz"));
    // Barra in basso: cambio pagina.
    assert_eq!(s.tocco(300, 780, 480, 800), Some(Azione::Pagina(Pagina::Bussola)));
}

#[test]
fn bussola_e_trigonometria_intera() {
    for (y, x, g) in [(0, 1, 0), (1, 1, 45), (1, 0, 90), (1, -1, 135), (0, -1, 180), (-1, -1, -135), (-1, 0, -90), (577, 1000, 30), (1000, 577, 60)] {
        assert_eq!(atan2_d(y, x), g, "atan2({y}, {x})");
    }
    assert_eq!(sen_cos(0), (0, 1000));
    assert_eq!(sen_cos(90), (1000, 0));
    assert_eq!(sen_cos(210), (-500, -866));
    // Campo verso +x (nord del sensore): rotta 0. Verso -y: est (90).
    assert_eq!(rotta([300, 0, -400]), 0);
    assert_eq!(rotta([0, -300, -400]), 90);
    assert_eq!(rotta([-300, 0, -400]), 180);
    let mut s = Strumenti::new();
    s.pagina = Pagina::Bussola;
    assert!(tela(&s).testi.iter().any(|t| t.contains("non collegato")));
    s.mag = Some([0, -300, -400]);
    assert!(tela(&s).testi.iter().any(|t| t == "90 gradi E"), "{:?}", tela(&s).testi);
}

#[test]
fn rete_apn_e_pagina() {
    let mut s = Strumenti::new();
    assert!(!s.rete.imposta_apn(b"web;ATH"));
    assert!(s.rete.imposta_apn(b"ibox.tim.it"));
    s.rete.fase = haiku_strumenti::Fase::Attiva;
    s.rete.ip = Some([10, 0, 0, 2]);
    assert_eq!(s.tocco(450, 780, 480, 800), Some(Azione::Pagina(Pagina::Rete)));
    assert_eq!(s.rete.apn(), "ibox.tim.it");
}

#[test]
fn rete_segue_il_ppp() {
    use haiku_net::ppp::{Phase, Ppp};
    let ppp = Ppp::new();
    let fase = if ppp.phase() == Phase::Open { Fase::Attiva } else { Fase::Spenta };
    let mut s = Strumenti::new();
    s.rete.aggiorna(fase, ppp.local_ip(), ppp.dns());
    assert_eq!((s.rete.fase, s.rete.ip, s.rete.dns), (Fase::Spenta, None, None));
}
