use super::*;
use haiku_hid::{parse, Field};

/// Un dito: tip, confidence, 6 bit di riempimento, id, X (0..4095), Y (0..2047).
fn finger() -> Vec<u8> {
    vec![
        0x05, 0x0D, 0x09, 0x22, 0xA1, 0x02, // Digitizers, Finger, Logical collection
        0x09, 0x42, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x01, 0x81, 0x02, // tip
        0x09, 0x47, 0x81, 0x02, // confidence
        0x75, 0x06, 0x81, 0x03, // 6 bit costanti
        0x09, 0x51, 0x25, 0x7F, 0x75, 0x08, 0x81, 0x02, // contact id
        0x05, 0x01, 0x09, 0x30, 0x15, 0x00, 0x26, 0xFF, 0x0F, 0x75, 0x10, 0x81, 0x02, // X
        0x09, 0x31, 0x26, 0xFF, 0x07, 0x81, 0x02, // Y
        0xC0,
    ]
}

/// Touchscreen con 2 slot per report e conteggio dei contatti (report id 1).
fn screen() -> Vec<u8> {
    let mut d = vec![0x05, 0x0D, 0x09, 0x04, 0xA1, 0x01, 0x85, 0x01];
    d.extend(finger());
    d.extend(finger());
    d.extend([0x05, 0x0D, 0x09, 0x54, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x01, 0x81, 0x02, 0xC0]);
    d
}

fn layout(desc: &[u8]) -> Layout {
    let mut f = [Field::default(); 64];
    let n = parse(desc, &mut f).unwrap();
    Layout::from_fields(&f[..n]).unwrap()
}

/// Report: id, due slot da 6 byte (tip|conf, id, x, y), conteggio.
fn report(slots: [(bool, u8, u16, u16); 2], count: u8) -> Vec<u8> {
    let mut r = vec![1];
    for (tip, id, x, y) in slots {
        r.push(if tip { 3 } else { 2 });
        r.push(id);
        r.extend(x.to_le_bytes());
        r.extend(y.to_le_bytes());
    }
    r.push(count);
    r
}

const NONE: (bool, u8, u16, u16) = (false, 0, 0, 0);

#[test]
fn layout_dal_descrittore() {
    let l = layout(&screen());
    assert_eq!((l.report_id, l.slots(), l.has_count()), (1, 2, true));
    assert_eq!((l.x_range(), l.y_range()), ((0, 4095), (0, 2047)));
    assert_eq!((l.norm_x(0), l.norm_x(4095), l.norm_y(2047)), (0, 65535, 65535));
    assert!((l.norm_x(2048) as i32 - 32768).abs() <= 16);
    assert_eq!(l.norm_x(-5), 0); // fuori scala: tagliato
}

#[test]
fn decodifica_un_report() {
    let l = layout(&screen());
    let d = l.decode(&report([(true, 7, 2048, 1024), (true, 9, 100, 200)], 2)).unwrap();
    assert_eq!(d.count, Some(2));
    let c = d.contacts[0];
    assert_eq!((c.id, c.tip, c.confident, c.x, c.y), (7, true, true, 2048, 1024));
    assert_eq!((d.contacts[1].x, d.contacts[1].y), (100, 200));
    // Palmo: confidence a 0.
    let mut r = report([(true, 1, 1, 1), NONE], 1);
    r[1] = 0b01;
    assert!(!l.decode(&r).unwrap().contacts[0].confident);
}

#[test]
fn slot_non_validi_si_ignorano() {
    let l = layout(&screen());
    let mut a = Assembler::new();
    // Conteggio 1 con due slot: il secondo è riempimento.
    let f = a.push(&l, &report([(true, 3, 10, 20), (false, 0, 0, 0)], 1)).unwrap().unwrap();
    assert_eq!(f.n, 1);
    assert_eq!(f.contacts()[0].id, 3);
}

#[test]
fn modo_ibrido_tre_dita_in_due_report() {
    let l = layout(&screen());
    let mut a = Assembler::new();
    assert!(a.push(&l, &report([(true, 1, 10, 10), (true, 2, 20, 20)], 3)).unwrap().is_none());
    // Il secondo report ha conteggio 0 e porta il terzo dito nel primo slot.
    let f = a.push(&l, &report([(true, 3, 30, 30), NONE], 0)).unwrap().unwrap();
    assert_eq!(f.n, 3);
    assert_eq!(f.contacts().iter().map(|c| c.id).collect::<Vec<_>>(), [1, 2, 3]);
    // Conteggio 0 senza fotogramma in corso: fotogramma vuoto (tutte le dita alzate).
    assert_eq!(a.push(&l, &report([NONE, NONE], 0)).unwrap().unwrap().n, 0);
}

#[test]
fn eventi_giu_muovi_su() {
    let l = layout(&screen());
    let mut a = Assembler::new();
    let mut t = Tracker::new();
    let mut ev = [Event::Down { id: 0, x: 0, y: 0 }; MAX_EVENTS];
    let mut run = |r: Vec<u8>, t: &mut Tracker| {
        let f = a.push(&l, &r).unwrap().unwrap();
        let n = t.update(&f, &mut ev);
        ev[..n].to_vec()
    };
    assert_eq!(run(report([(true, 1, 10, 10), NONE], 1), &mut t), [Event::Down { id: 1, x: 10, y: 10 }]);
    assert_eq!(
        run(report([(true, 1, 15, 10), (true, 2, 50, 60)], 2), &mut t),
        [Event::Move { id: 1, x: 15, y: 10 }, Event::Down { id: 2, x: 50, y: 60 }]
    );
    // Stessa posizione: nessun evento.
    assert!(run(report([(true, 1, 15, 10), (true, 2, 50, 60)], 2), &mut t).is_empty());
    // Il dito 1 si alza (tip 0, ancora segnalato una volta).
    assert_eq!(run(report([(false, 1, 15, 10), (true, 2, 50, 60)], 2), &mut t), [Event::Up { id: 1, x: 15, y: 10 }]);
    // Il dito 2 sparisce dal fotogramma senza tip 0: fine lo stesso.
    assert_eq!(run(report([NONE, NONE], 0), &mut t), [Event::Up { id: 2, x: 50, y: 60 }]);
}

#[test]
fn x_y_nello_stesso_campo() {
    // "Usage X, Usage Y, Count 2": hid riporta un solo campo con count 2.
    let d = [
        0x05, 0x0D, 0x09, 0x04, 0xA1, 0x01, 0x09, 0x22, 0xA1, 0x02, // senza report id
        0x09, 0x42, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x01, 0x81, 0x02, // tip
        0x75, 0x07, 0x81, 0x03, // riempimento
        0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x16, 0x00, 0x80, 0x26, 0xFF, 0x7F, 0x75, 0x10, 0x95, 0x02, 0x81, 0x02, 0xC0, 0xC0,
    ];
    let l = layout(&d);
    assert_eq!((l.report_id, l.slots(), l.has_count()), (0, 1, false));
    // Coordinate con segno: -2 e 300.
    let mut r = vec![1u8];
    r.extend((-2i16).to_le_bytes());
    r.extend(300i16.to_le_bytes());
    let c = l.decode(&r).unwrap().contacts[0];
    assert!(c.tip);
    assert_eq!((c.x, c.y), (-2, 300));
    // Senza conteggio ogni report è un fotogramma di uno slot.
    assert_eq!(Assembler::new().push(&l, &r).unwrap().unwrap().n, 1);
}

#[test]
fn errori() {
    let l = layout(&screen());
    assert_eq!(l.decode(&[2, 0, 0]).err(), Some(Error::WrongReport));
    assert_eq!(l.decode(&[1, 3, 1, 0]).err(), Some(Error::Truncated));
    assert_eq!(l.decode(&[]).err(), Some(Error::WrongReport));
    // Una tastiera non ha contatti.
    let kbd = [0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x05, 0x07, 0x75, 0x08, 0x95, 0x01, 0x81, 0x00, 0xC0];
    let mut f = [Field::default(); 4];
    let n = parse(&kbd, &mut f).unwrap();
    assert_eq!(Layout::from_fields(&f[..n]).err(), Some(Error::NoTouch));
}

#[test]
fn tipo_e_modo() {
    assert_eq!(Kind::from_application_usage(0x05), Some(Kind::TouchPad));
    assert_eq!(Kind::from_application_usage(0x06), None);
    let (setup, data) = device_mode_set_report(5, 0, 3);
    assert_eq!(setup, [0x21, 0x09, 5, 3, 0, 0, 2, 0]);
    assert_eq!(data, [5, 3]);
}
