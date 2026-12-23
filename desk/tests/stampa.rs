//! La stampa dalla tastiera ai byte che riceve la stampante, con una stampante finta al posto del kernel.
use haiku_desk::app::AppKind;
use haiku_desk::fs::Kind;
use haiku_desk::input::{Event, Key, Mods};
use haiku_desk::stampa::{set_ganci, Ganci, Punto, Richiesta, Stampante};
use haiku_desk::Desk;
use haiku_print::ipp::{Caps, RasterType};
use haiku_print::raster::{decode_page, pwg_header_parse, PWG_HEADER_LEN};
use std::sync::Mutex;

/// Quello che la stampante ha ricevuto, se il lavoro è finito, e quante volte è stato aperto.
static CARTA: Mutex<(Vec<u8>, bool, usize)> = Mutex::new((Vec::new(), false, 0));
/// Senza carta: la stampante non prende più niente finché non si lascia il lavoro.
static SENZA: Mutex<Option<bool>> = Mutex::new(None);
static UNA: Mutex<()> = Mutex::new(());

fn caps() -> Caps {
    // Una risposta IPP come quella di una stampante a colori: `Caps` si legge solo da lì.
    let mut b = [0u8; 512];
    let mut r = haiku_print::ipp::Request::new(&mut b, 0, 1).unwrap();
    r.group(4).unwrap();
    r.text(0x49, "document-format-supported", "image/pwg-raster").unwrap();
    r.text(0x44, "pwg-raster-document-type-supported", "srgb_8").unwrap();
    r.attr(0x22, "color-supported", &[1]).unwrap();
    let mut res = [0u8; 9];
    (res[2], res[3], res[6], res[7], res[8]) = (1, 44, 1, 44, 3); // 300 dpi
    r.attr(0x32, "pwg-raster-document-resolution-supported", &res).unwrap();
    let n = r.finish().unwrap();
    Caps::from_response(&haiku_print::ipp::Response::parse(&b[..n]).unwrap()).unwrap()
}

fn ganci() {
    set_ganci(Ganci {
        elenco: || vec![Stampante { id: 7, nome: "Prova".into(), caps: caps(), motivo: None }],
        apri: |id, r: &Richiesta| {
            assert!(id == 7 && r.opzioni.color);
            *CARTA.lock().unwrap() = (Vec::new(), false, 1);
            true
        },
        punto: |_| if SENZA.lock().unwrap().is_some() { Punto::Piena } else if CARTA.lock().unwrap().1 { Punto::Fatto } else { Punto::Pronta },
        scrivi: |_, b| {
            let mut c = CARTA.lock().unwrap();
            match b {
                Some(b) => c.0.extend_from_slice(b),
                None => c.1 = true,
            }
        },
        lascia: |_| *SENZA.lock().unwrap() = Some(true),
    });
    *CARTA.lock().unwrap() = (Vec::new(), false, 0);
}

fn tasto(d: &mut Desk, k: Key, ctrl: bool) {
    d.event(Event::Key(k, Mods { ctrl, ..Mods::NONE }));
}

/// Le pagine arrivate, decodificate.
fn pagine() -> Vec<Vec<u8>> {
    let c = CARTA.lock().unwrap();
    assert!(c.1, "lavoro finito");
    assert_eq!(&c.0[..4], b"RaS2");
    let (mut b, mut v) = (&c.0[4..], Vec::new());
    while !b.is_empty() {
        let p = pwg_header_parse(b).unwrap();
        assert_eq!((p.width, p.height, p.dpi, p.kind), (2480, 3507, 300, RasterType::Srgb8));
        let mut o = vec![0; p.bytes_per_line() as usize * p.height as usize];
        b = &b[PWG_HEADER_LEN..];
        b = &b[decode_page(&p, b, &mut o).unwrap()..];
        v.push(o);
    }
    v
}

fn attendi(d: &mut Desk) {
    for t in 0..2000 {
        d.tick(2000 + t * 16);
        if CARTA.lock().unwrap().1 && d.attivita().0.is_empty() {
            return;
        }
    }
    panic!("la stampa non finisce");
}

fn scuri(p: &[u8]) -> usize {
    p.chunks_exact(3).filter(|c| c.iter().all(|&x| x < 90)).count()
}

#[test]
fn un_documento_di_piu_pagine() {
    let _u = UNA.lock().unwrap_or_else(|e| e.into_inner());
    ganci();
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    let testo: String = (0..100).map(|k| format!("Riga numero {k} del documento\n")).collect();
    let f = d.fs.add(d.fs.docs, "Prova.txt", Kind::Text(testo), 0, 0);
    d.open(AppKind::Preview, Some(f));
    d.settle();
    tasto(&mut d, Key::Char('p'), true);
    assert_eq!(CARTA.lock().unwrap().2, 0, "prima di Invio non parte niente");
    tasto(&mut d, Key::Enter, false);
    attendi(&mut d);
    let v = pagine();
    assert_eq!(v.len(), 2);
    assert!(v.iter().all(|p| scuri(p) > 5000 && scuri(p) < 2480 * 3507 / 10), "{:?}", v.iter().map(|p| scuri(p)).collect::<Vec<_>>());
    // Il margine resta bianco.
    assert!(v[0][..2480 * 3 * 200].iter().all(|&b| b == 255));
    if let Some(dir) = std::env::var_os("STAMPA_PNG") {
        let mut o = b"P6 2480 3507 255\n".to_vec();
        o.extend_from_slice(&v[0]);
        std::fs::write(std::path::Path::new(&dir).join("doc.ppm"), o).unwrap();
    }
}

#[test]
fn una_foto_ed_esc() {
    let _u = UNA.lock().unwrap_or_else(|e| e.into_inner());
    ganci();
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    let f = d.fs.add(d.fs.pictures, "Foto.jpg", Kind::Image { scene: haiku_desk::art::Scene::Beach, seed: 3, w: 1600, h: 900, cap: 0 }, 0, 0);
    d.open(AppKind::Preview, Some(f));
    d.settle();
    tasto(&mut d, Key::Char('p'), true);
    tasto(&mut d, Key::Esc, false);
    tasto(&mut d, Key::Enter, false);
    d.tick(1500);
    assert_eq!(CARTA.lock().unwrap().2, 0, "Esc lascia perdere");
    tasto(&mut d, Key::Char('p'), true);
    tasto(&mut d, Key::Char('p'), true);
    attendi(&mut d);
    let v = pagine();
    assert_eq!(v.len(), 1);
    let bianchi = v[0].chunks_exact(3).filter(|c| **c == [255; 3]).count();
    assert!(bianchi < 2480 * 3507 / 2, "la foto riempie il foglio: {bianchi}");
    assert!(v[0][..2480 * 3 * 60].iter().all(|&b| b == 255), "margine");
}

#[test]
fn la_x_ferma_e_il_lavoro_si_chiude_intero() {
    let _u = UNA.lock().unwrap_or_else(|e| e.into_inner());
    ganci();
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    let f = d.fs.add(d.fs.docs, "Lungo.txt", Kind::Text("Una riga\n".repeat(600)), 0, 0);
    d.open(AppKind::Preview, Some(f));
    d.settle();
    tasto(&mut d, Key::Char('p'), true);
    tasto(&mut d, Key::Enter, false);
    d.tick(2000);
    d.tick(2300);
    let (l, r) = d.attivita();
    assert_eq!(l.len(), 1);
    d.click(r.cx(), r.cy());
    tasto(&mut d, Key::Down, false);
    tasto(&mut d, Key::Delete, false);
    attendi(&mut d);
    let v = pagine();
    assert_eq!(v.len(), 1, "le pagine dopo non partono");
    assert!(v[0][2480 * 3 * 3000..].iter().all(|&b| b == 255), "il resto è bianco");
}

#[test]
fn senza_carta_la_x_lascia_il_lavoro() {
    let _u = UNA.lock().unwrap_or_else(|e| e.into_inner());
    ganci();
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    let f = d.fs.add(d.fs.docs, "Lungo.txt", Kind::Text("Una riga\n".repeat(600)), 0, 0);
    d.open(AppKind::Preview, Some(f));
    d.settle();
    tasto(&mut d, Key::Char('p'), true);
    *SENZA.lock().unwrap() = Some(false);
    tasto(&mut d, Key::Enter, false);
    let t = d.now;
    d.tick(t + 300);
    d.tick(t + 7000);
    let (l, r) = d.attivita();
    assert_eq!(l[0].1, "aspetta la stampante");
    d.click(r.cx(), r.cy());
    tasto(&mut d, Key::Down, false);
    tasto(&mut d, Key::Delete, false);
    d.tick(t + 7300);
    d.tick(t + 7600);
    assert_eq!(SENZA.lock().unwrap().take(), Some(true));
    assert!(d.attivita().0.is_empty());
}

#[test]
fn dal_foglio_di_testo() {
    let _u = UNA.lock().unwrap_or_else(|e| e.into_inner());
    ganci();
    let mut d = Desk::new(1280, 800, 256);
    d.tick(1000);
    let f = d.fs.lookup(d.fs.docs, "Leggimi.txt").unwrap();
    d.open_file(f);
    d.settle();
    let testo = |d: &Desk| match &d.fs.node(f).kind { Kind::Text(t) => t.clone(), _ => panic!() };
    let prima = testo(&d);
    tasto(&mut d, Key::Char('p'), true);
    tasto(&mut d, Key::Enter, false);
    attendi(&mut d);
    assert_eq!(pagine().len(), 1);
    assert_eq!(testo(&d), prima, "Invio è della stampa, non del testo");
}
