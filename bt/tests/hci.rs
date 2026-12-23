//! Controller simulato: risponde come da specifica (Core 5.x vol. 4 parte E).
use haiku_bt::*;

fn complete(op: u16, ret: &[u8]) -> Vec<u8> {
    let mut v = vec![0x0E, (3 + ret.len()) as u8, 1];
    v.extend_from_slice(&op.to_le_bytes());
    v.extend_from_slice(ret);
    v
}

#[test]
fn comando_reset() {
    let mut o = [0u8; 8];
    assert_eq!(command(&mut o, op::RESET, &[]), Some(3));
    assert_eq!(&o[..3], &[0x03, 0x0C, 0x00]);
    assert_eq!(inquiry(&mut o, 8), Some(8));
    assert_eq!(&o[..8], &[0x01, 0x04, 5, 0x33, 0x8B, 0x9E, 8, 0]);
}

#[test]
fn avvio_completo() {
    let (mut init, mut out) = (Init::default(), [0u8; CMD]);
    let n = init.start(&mut out).unwrap();
    let mut sent = vec![u16::from_le_bytes([out[0], out[1]])];
    let mut last = out[..n].to_vec();
    while !init.done() {
        let op = u16::from_le_bytes([last[0], last[1]]);
        let ev = match op {
            op::READ_LOCAL_VERSION => complete(op, &[0, 0x0C, 0x34, 0x12, 0x0C, 0x02, 0x00, 0x01, 0x00]),
            op::READ_BD_ADDR => complete(op, &[0, 1, 2, 3, 4, 5, 6]),
            // Controller solo LE: rifiuta il modo d'inquiry (comando sconosciuto).
            op::WRITE_INQUIRY_MODE => complete(op, &[0x01]),
            op::READ_BUFFER_SIZE => complete(op, &[0, 0xFD, 3, 60, 8, 0, 8, 0]),
            op::LE_READ_BUFFER_SIZE => complete(op, &[0, 251, 0, 6]),
            _ => complete(op, &[0]),
        };
        // Un evento estraneo nel mezzo non cambia nulla.
        assert_eq!(init.receive(&[0x13, 5, 1, 1, 0, 1, 0], &mut out), Ok(None));
        match init.receive(&ev, &mut out).unwrap() {
            Some(n) => {
                last = out[..n].to_vec();
                sent.push(u16::from_le_bytes([out[0], out[1]]));
            }
            None => assert!(init.done()),
        }
    }
    assert_eq!(sent, [op::RESET, op::READ_LOCAL_VERSION, op::READ_BD_ADDR, op::SET_EVENT_MASK, op::WRITE_INQUIRY_MODE, op::WRITE_SIMPLE_PAIRING, op::WRITE_SECURE_CONNECTIONS, op::WRITE_CLASS, op::LINK_POLICY, op::WRITE_LOCAL_NAME, op::LE_SET_EVENT_MASK, op::READ_BUFFER_SIZE, op::LE_READ_BUFFER_SIZE]);
    // Memoria per LE a parte: ognuno la sua.
    assert_eq!((init.le, init.acl, init.le_acl), (true, (1021, 8), Some((251, 6))));
    assert_eq!((init.version, init.manufacturer, init.addr), (0x0C, 2, [1, 2, 3, 4, 5, 6]));
}

#[test]
fn reset_rifiutato() {
    let (mut init, mut out) = (Init::default(), [0u8; CMD]);
    init.start(&mut out);
    assert_eq!(init.receive(&complete(op::RESET, &[0x0C]), &mut out), Err(InitError::Refused(op::RESET, 0x0C)));
}

#[test]
fn annunci_le_e_nomi() {
    // Due annunci: il primo con nome completo, il secondo senza dati.
    let mut ev = vec![0x3E, 0, 0x02, 2];
    ev.extend_from_slice(&[0x00, 0x01, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 9, 2, 0x01, 0x06, 5, 0x09, b'T', b'a', b'g', b'1', 0xC4]);
    ev.extend_from_slice(&[0x03, 0x00, 0xB1, 0xB2, 0xB3, 0xB4, 0xB5, 0xB6, 0, 0xB0]);
    ev[1] = (ev.len() - 2) as u8;
    let Some(Event::LeAdvertising(r)) = event(&ev) else { panic!() };
    let v: Vec<_> = le_reports(r).collect();
    assert_eq!(v.len(), 2);
    assert_eq!((v[0].addr[0], v[0].rssi, name(v[0].data)), (0xA1, -60, Some(&b"Tag1"[..])));
    assert_eq!((v[1].addr[5], v[1].rssi, v[1].data.len()), (0xB6, -80, 0));
    // Annuncio troncato: nessun risultato inventato.
    assert_eq!(le_reports(&r[..12]).count(), 0);
}

#[test]
fn inquiry_estesa() {
    let mut p = vec![1, 1, 2, 3, 4, 5, 6, 1, 0, 0x0C, 0x02, 0x5A, 0, 0, 0xC8];
    p.extend_from_slice(&[4, 0x08, b'P', b'C', b'1', 0]);
    let mut ev = vec![0x2F, p.len() as u8];
    ev.extend_from_slice(&p);
    let Some(Event::Extended(f)) = event(&ev) else { panic!() };
    assert_eq!((f.addr, f.le, f.rssi, name(f.data)), ([1, 2, 3, 4, 5, 6], false, -56, Some(&b"PC1"[..])));
    assert_eq!(event(&[0x0F, 4, 0, 1, 0x01, 0x04]), Some(Event::Status { op: op::INQUIRY, status: 0 }));
}
