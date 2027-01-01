//! Il comando `seriale` del Terminale con porte finte.
use haiku_desk::seriali::{comando, set_ganci, Ganci, Porta};
use std::sync::Mutex;

static DETTO: Mutex<Vec<String>> = Mutex::new(Vec::new());
fn di(s: String) {
    DETTO.lock().unwrap().push(s);
}

#[test]
fn si_apre_si_scrive_si_legge() {
    assert_eq!(comando(&[]), Some(Err("nessuna porta seriale USB".into())));
    set_ganci(Ganci {
        elenco: || vec![Porta { nome: "usb1".into(), cosa: "Arduino".into(), aperta: None }, Porta { nome: "usb2".into(), cosa: "FTDI".into(), aperta: Some(9600) }],
        apri: |n, b| {
            di(format!("apri {n} {b}"));
            if n == "usb1" { Ok(()) } else { Err("questa porta non c'è") }
        },
        leggi: |_| Ok(b"ciao\r\n".to_vec()),
        scrivi: |n, b| {
            di(format!("scrivi {n} {b:?}"));
            Ok(())
        },
        chiudi: |n| di(format!("chiudi {n}")),
    });
    assert_eq!(comando(&[]).unwrap().unwrap(), "usb1  Arduino\nusb2  FTDI  (9600)\n".as_bytes());
    assert_eq!(comando(&["apri", "usb1"]), Some(Ok(vec![])));
    assert_eq!(comando(&["apri", "usb9", "9600"]), Some(Err("questa porta non c'è".into())));
    assert!(comando(&["apri", "usb1", "veloce"]).unwrap().is_err());
    assert_eq!(comando(&["scrivi", "usb1", "AT", "+GMR"]), Some(Ok(vec![])));
    assert_eq!(comando(&["leggi", "usb1"]), Some(Ok(b"ciao\r\n".to_vec())));
    assert_eq!(comando(&["chiudi", "usb1"]), Some(Ok(vec![])));
    // Argomenti sbagliati: l'uso.
    for a in [&["scrivi", "usb1"][..], &["leggi"], &["boh", "usb1"]] {
        assert_eq!(comando(a), None);
    }
    assert_eq!(*DETTO.lock().unwrap(), ["apri usb1 115200", "apri usb9 9600", &format!("scrivi usb1 {:?}", b"AT +GMR\r\n"), "chiudi usb1"]);
}
