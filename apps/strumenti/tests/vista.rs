//! La vista della scrivania di Strumenti contro una `Pen` che registra quello che le si chiede.

use haiku_gui::layout::Rect;
use haiku_strumenti::*;

#[derive(Default)]
struct Reg {
    testi: Vec<(Rect, Al, Size, Col, String)>,
    rette: Vec<(Rect, i32, Col)>,
    cerchi: Vec<(i32, i32, i32, Col)>,
    tasti: Vec<(Rect, String, bool)>,
}

impl Pen for Reg {
    fn rect(&mut self, r: Rect, rad: i32, c: Col) {
        self.rette.push((r, rad, c));
    }
    fn text(&mut self, r: Rect, al: Al, size: Size, c: Col, s: &str) {
        self.testi.push((r, al, size, c, s.to_string()));
    }
    fn circle(&mut self, x: i32, y: i32, rad: i32, c: Col) {
        self.cerchi.push((x, y, rad, c));
    }
    fn button(&mut self, r: Rect, label: &str, main: bool) {
        self.tasti.push((r, label.to_string(), main));
    }
}

impl Reg {
    fn ha(&self, s: &str) -> bool {
        self.testi.iter().any(|t| t.4 == s) || self.tasti.iter().any(|t| t.1 == s)
    }
    fn testo(&self) -> Vec<&str> {
        self.testi.iter().map(|t| t.4.as_str()).collect()
    }
}

fn m(w: i32, h: i32) -> Misure {
    Misure::new(w, h, 13)
}

fn vedi(s: &Strumenti, w: i32, h: i32) -> Reg {
    let mut r = Reg::default();
    s.vista(&mut r, m(w, h));
    r
}

fn centro(r: Rect) -> (i32, i32) {
    (r.x + r.w / 2, r.y + r.h / 2)
}

#[test]
fn senza_strumenti_lo_dice_e_offre_i_dati_di_prova() {
    let mut s = Strumenti::new();
    assert_eq!(s.pagine().1, 0);
    let r = vedi(&s, 480, 214);
    assert!(r.ha("Nessuno strumento"), "{:?}", r.testo());
    for n in ["Posizione (GPS)", "Radio FM e AM", "Bussola e movimento", "Dati mobili (modem)"] {
        assert!(r.ha(n), "{n}: {:?}", r.testo());
    }
    assert_eq!(r.testi.iter().filter(|t| t.4 == "Non presente").count(), 4);
    // Non finge niente: né coordinate né segnale.
    assert!(!r.testo().iter().any(|t| t.contains('°') || t.contains("MHz")));
    assert!(!r.ha("Dati di prova") && !r.ha("Fine esempio"));
    let b = r.tasti.iter().find(|t| t.1 == "Mostra un esempio").expect("il pulsante");
    // Un tocco fuori dal pulsante non cambia niente.
    assert!(!s.tocco_vista(m(480, 214), 2, 2));
    assert!(!s.esempio);
    let (x, y) = centro(b.0);
    assert!(s.tocco_vista(m(480, 214), x, y));
    assert!(s.esempio);
    assert_eq!(s.pagine().1, 4);
    let r = vedi(&s, 480, 214);
    assert!(r.ha("Dati di prova") && r.ha("Fine esempio"), "{:?}", r.testo());
    assert!(!r.ha("Nessuno strumento"));
}

#[test]
fn la_fine_dell_esempio_torna_allo_stato_vuoto() {
    let mut s = Strumenti::new();
    s.esempio();
    let r = vedi(&s, 480, 214);
    let b = r.tasti.iter().find(|t| t.1 == "Fine esempio").expect("il pulsante");
    let (x, y) = centro(b.0);
    assert!(s.tocco_vista(m(480, 214), x, y));
    assert!(!s.esempio);
    assert_eq!((s.pagine().1, s.ultimo, s.mag, s.radio_presente), (0, None, None, false));
    assert!(vedi(&s, 480, 214).ha("Nessuno strumento"));
}

#[test]
fn si_vedono_solo_gli_strumenti_che_la_macchina_ha() {
    let mut s = Strumenti::new();
    s.radio_presente = true;
    let (p, n) = s.pagine();
    assert_eq!((n, p[0]), (1, Pagina::Radio));
    // Uno solo: il suo nome in titolo, niente linguette.
    let r = vedi(&s, 480, 214);
    assert!(r.tasti.is_empty(), "{:?}", r.tasti.iter().map(|t| &t.1).collect::<Vec<_>>());
    assert!(r.testi.iter().any(|t| t.4 == "Radio" && t.2 == Size::Title));
    assert!(!s.tocco_vista(m(480, 214), 40, 30));
    // Due: linguette, solo le loro.
    s.mag = Some([306, -257, -300]);
    let r = vedi(&s, 480, 214);
    assert_eq!(r.tasti.iter().map(|t| t.1.as_str()).collect::<Vec<_>>(), ["Radio", "Bussola"]);
    // Il GPS c'è anche senza fix: dice che aspetta.
    s.gps_presente = true;
    s.pagina = Pagina::Posizione;
    let r = vedi(&s, 480, 214);
    assert_eq!(r.tasti.len(), 3);
    assert!(r.ha("In attesa dei satelliti…"), "{:?}", r.testo());
    // Un fix lo fa comparire da solo, anche se nessuno ha detto che il GPS c'è.
    let mut t = Strumenti::new();
    t.posizione(Punto { lat_e7: 454_598_000, lon_e7: 91_855_000, ..Punto::default() });
    assert_eq!(t.pagine().0[0], Pagina::Posizione);
    // La rete dati compare con un APN scelto o con la connessione in corso.
    let mut u = Strumenti::new();
    assert_eq!(u.pagine().1, 0);
    u.rete.imposta_apn(b"internet");
    assert_eq!(u.pagine().0[0], Pagina::Rete);
    let mut v = Strumenti::new();
    v.rete.aggiorna(Fase::Connessione, None, None);
    assert_eq!(v.pagine().0[0], Pagina::Rete);
}

#[test]
fn la_pagina_che_non_c_e_non_si_vede_e_si_passa_alla_prima() {
    let mut s = Strumenti::new();
    s.mag = Some([306, -257, -300]);
    s.pagina = Pagina::Radio; // la radio non c'è
    let r = vedi(&s, 480, 214);
    assert!(r.testi.iter().any(|t| t.4 == "Bussola"), "{:?}", r.testo());
    assert!(r.ha("Rotta"));
}

#[test]
fn linguette_e_frecce_cambiano_strumento() {
    let mut s = Strumenti::new();
    s.esempio();
    // Largo: una linguetta per strumento, quella in uso in evidenza.
    let r = vedi(&s, 480, 214);
    assert_eq!(r.tasti.iter().filter(|t| t.2).count(), 1);
    for (i, n) in ["Posizione", "Radio", "Bussola", "Dati mobili"].into_iter().enumerate() {
        let b = r.tasti.iter().find(|t| t.1 == n).unwrap_or_else(|| panic!("{n}"));
        let (x, y) = centro(b.0);
        assert!(s.tocco_vista(m(480, 214), x, y));
        assert_eq!(s.pagina as usize, i, "{n}");
        assert!(vedi(&s, 480, 214).tasti.iter().any(|t| t.1 == n && t.2));
    }
    // Stretto (telefono): ‹ nome ›, con giro.
    s.pagina = Pagina::Posizione;
    let r = vedi(&s, 240, 290);
    assert_eq!(r.tasti.iter().map(|t| t.1.as_str()).collect::<Vec<_>>(), ["‹", "›", "Fine esempio"]);
    assert!(r.ha("Posizione"));
    let (x, y) = centro(r.tasti[1].0);
    assert!(s.tocco_vista(m(240, 290), x, y));
    assert_eq!(s.pagina, Pagina::Radio);
    let (x, y) = centro(r.tasti[0].0);
    assert!(s.tocco_vista(m(240, 290), x, y));
    assert!(s.tocco_vista(m(240, 290), x, y));
    assert_eq!(s.pagina, Pagina::Rete, "dalla prima si torna all'ultima");
    // Un tocco in un punto morto non cambia niente.
    assert!(!s.tocco_vista(m(240, 290), 120, 150));
}

#[test]
fn tastiera_vicina_e_vai() {
    let mut s = Strumenti::new();
    assert!(!s.vicina(1) && !s.vai(0));
    s.radio_presente = true;
    assert!(!s.vicina(1), "con uno solo non c'è dove andare");
    assert!(s.vai(0) && !s.vai(1));
    s.mag = Some([1, 0, 0]);
    s.rete.imposta_apn(b"internet");
    // Radio, Bussola, Rete: Indietro dalla prima arriva all'ultima.
    assert_eq!(s.pagine().1, 3);
    s.pagina = Pagina::Radio;
    assert!(s.vicina(-1));
    assert_eq!(s.pagina, Pagina::Rete);
    assert!(s.vicina(1));
    assert_eq!(s.pagina, Pagina::Radio);
    assert!(s.vai(1));
    assert_eq!(s.pagina, Pagina::Bussola);
}

#[test]
fn nomi_delle_pagine() {
    assert_eq!(
        [Pagina::Posizione, Pagina::Radio, Pagina::Bussola, Pagina::Rete].map(Pagina::nome),
        ["Posizione", "Radio", "Bussola", "Dati mobili"]
    );
}

#[test]
fn le_pagine_dell_esempio_dicono_le_cose_giuste() {
    let mut s = Strumenti::new();
    s.esempio();
    let r = vedi(&s, 640, 420);
    let c = r.testo();
    assert!(c.iter().any(|t| t.ends_with("° N")) && c.iter().any(|t| t.ends_with("° E")), "{c:?}");
    for t in ["Altitudine", "Velocità", "Satelliti", "122 m", "5 km/h", "9"] {
        assert!(c.contains(&t), "{t}: {c:?}");
    }
    // La traccia: 24 punti, l'ultimo in rosso e più grande.
    assert_eq!(r.cerchi.len(), 24);
    assert_eq!(r.cerchi.iter().filter(|c| c.3 == Col::Red).count(), 1);
    s.pagina = Pagina::Radio;
    let c = vedi(&s, 640, 420);
    let t = c.testo();
    for x in ["101.7 MHz", "FM", "PROVA FM", "Segnale", "Stazioni", "87.7 MHz", "95.6 MHz", "104.9 MHz"] {
        assert!(t.contains(&x), "{x}: {t:?}");
    }
    // La stazione sintonizzata è in colore d'accento.
    assert!(c.testi.iter().any(|t| t.4 == "101.7 MHz" && t.3 == Col::Accent), "{t:?}");
    s.pagina = Pagina::Bussola;
    let t = vedi(&s, 640, 420);
    let t = t.testo();
    for x in ["Rotta", "Inclinazione", "Giroscopio", "N"] {
        assert!(t.contains(&x), "{x}: {t:?}");
    }
    assert!(t.iter().any(|x| x.contains("° ") && x.ends_with(['N', 'E', 'S', 'O'])), "{t:?}");
    s.pagina = Pagina::Rete;
    let r = vedi(&s, 640, 420);
    let t = r.testo();
    for x in ["Stato", "Attiva", "APN", "internet", "Indirizzo IP", "10.64.12.7", "DNS", "10.64.0.1"] {
        assert!(t.contains(&x), "{x}: {t:?}");
    }
    assert!(r.testi.iter().any(|t| t.4 == "Attiva" && t.3 == Col::Green));
}

#[test]
fn rete_spenta_e_senza_indirizzi_mette_il_trattino() {
    let mut s = Strumenti::new();
    s.rete.imposta_apn(b"internet");
    let t = vedi(&s, 480, 214);
    assert!(t.ha("Spenta") && t.ha("—"), "{:?}", t.testo());
    assert!(!t.testi.iter().any(|t| t.3 == Col::Green));
    s.rete.aggiorna(Fase::Connessione, None, None);
    assert!(vedi(&s, 480, 214).ha("Connessione…"));
}

#[test]
fn senza_fix_non_si_disegnano_coordinate() {
    let mut s = Strumenti::new();
    s.gps_presente = true;
    let r = vedi(&s, 480, 214);
    assert!(r.ha("In attesa dei satelliti…"));
    assert!(r.cerchi.is_empty() && !r.testo().iter().any(|t| t.contains('°')));
}

#[test]
fn sud_e_ovest_e_senza_quota() {
    let mut s = Strumenti::new();
    s.posizione(Punto { lat_e7: -338_688_000, lon_e7: -1_512_093_000, quota_cm: None, velocita_cms: Some(1389), sats: None });
    let r = vedi(&s, 640, 420);
    let t = r.testo();
    assert!(t.contains(&"33.86880° S") && t.contains(&"151.20930° W"), "{t:?}");
    assert!(t.contains(&"50 km/h") && !t.contains(&"Altitudine") && !t.contains(&"Satelliti"), "{t:?}");
}

/// Tutto quello che la vista disegna sta dentro l'area che le è data, dalla più piccola
/// (la PSP, il telefono a tasti) alla più grande.
#[test]
fn niente_esce_dall_area() {
    let mut stati = vec![Strumenti::new()];
    for p in [Pagina::Posizione, Pagina::Radio, Pagina::Bussola, Pagina::Rete] {
        let mut t = Strumenti::new();
        t.esempio();
        t.pagina = p;
        stati.push(t);
    }
    // Un solo strumento (niente linguette) e il GPS senza fix.
    let mut u = Strumenti::new();
    u.radio_presente = true;
    stati.push(u);
    let mut g = Strumenti::new();
    g.gps_presente = true;
    stati.push(g);
    for (w, h) in [(480, 214), (480, 200), (440, 230), (240, 270), (240, 320), (320, 400), (360, 640), (460, 440), (760, 540), (1100, 700), (1280, 780)] {
        for fs in [11, 13, 15] {
            for (i, st) in stati.iter().enumerate() {
                let mut r = Reg::default();
                st.vista(&mut r, Misure::new(w, h, fs));
                let dentro = |q: Rect| q.x >= 0 && q.y >= 0 && q.x + q.w <= w && q.y + q.h <= h;
                for t in &r.testi {
                    assert!(dentro(t.0), "{w}x{h} fs {fs} stato {i}: testo {:?} {:?}", t.4, t.0);
                }
                for t in &r.tasti {
                    assert!(dentro(t.0), "{w}x{h} fs {fs} stato {i}: tasto {:?} {:?}", t.1, t.0);
                }
                for t in &r.rette {
                    assert!(dentro(t.0), "{w}x{h} fs {fs} stato {i}: rettangolo {:?}", t.0);
                }
                for &(x, y, q, _) in &r.cerchi {
                    assert!(x - q >= 0 && y - q >= 0 && x + q <= w && y + q <= h, "{w}x{h} fs {fs} stato {i}: cerchio {x},{y},{q}");
                }
            }
        }
    }
}

/// Un tocco al centro di ogni pulsante disegnato fa quello che dice, a tutte le misure.
#[test]
fn ogni_pulsante_disegnato_si_tocca() {
    for (w, h) in [(480, 214), (240, 290), (640, 420), (1100, 700)] {
        let mut s = Strumenti::new();
        let r = vedi(&s, w, h);
        let (x, y) = centro(r.tasti[0].0);
        assert!(s.tocco_vista(m(w, h), x, y), "{w}x{h}: Mostra un esempio");
        let r = vedi(&s, w, h);
        for b in &r.tasti {
            let mut t = Strumenti::new();
            t.esempio();
            let (x, y) = centro(b.0);
            assert!(t.tocco_vista(m(w, h), x, y), "{w}x{h}: {}", b.1);
        }
    }
}
