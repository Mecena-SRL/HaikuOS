use super::*;

fn s(text: &str) -> Vec<u8> {
    let u: Vec<u16> = text.encode_utf16().collect();
    let mut v = vec![(u.len() + 1) as u8];
    for c in u {
        v.extend(c.to_le_bytes());
    }
    v.extend([0, 0]);
    v
}
fn arr16(a: &[u16]) -> Vec<u8> {
    let mut v = (a.len() as u32).to_le_bytes().to_vec();
    for x in a {
        v.extend(x.to_le_bytes());
    }
    v
}
fn container(kind: u16, code: u16, tx: u32, payload: &[u8]) -> Vec<u8> {
    let mut v = ((12 + payload.len()) as u32).to_le_bytes().to_vec();
    v.extend(kind.to_le_bytes());
    v.extend(code.to_le_bytes());
    v.extend(tx.to_le_bytes());
    v.extend(payload);
    v
}

/// DeviceInfo di un telefono MTP.
fn device_info() -> Vec<u8> {
    let mut d = vec![100, 0]; // versione 1.00
    d.extend(6u32.to_le_bytes());
    d.extend(100u16.to_le_bytes());
    d.extend(s("microsoft.com: 1.0; android.com: 1.0;"));
    d.extend(0u16.to_le_bytes());
    d.extend(arr16(&[0x1001, 0x1002, 0x1003, 0x1004, 0x1007, 0x1008, 0x1009, 0x9803]));
    d.extend(arr16(&[0x4002]));
    d.extend(arr16(&[]));
    d.extend(arr16(&[]));
    d.extend(arr16(&[0x3801, 0x3001]));
    d.extend(s("Esempio"));
    d.extend(s("Telefono 1"));
    d.extend(s("1.0"));
    d.extend(s("ABC123"));
    d
}

#[test]
fn sessione_e_device_info() {
    let mut ses = Session::new(1);
    let mut buf = [0u8; 32];
    let n = ses.open(&mut buf).unwrap();
    assert_eq!(&buf[..n], &[16, 0, 0, 0, 1, 0, 0x02, 0x10, 0, 0, 0, 0, 1, 0, 0, 0]);
    ses.response(&container(3, RC_OK, 0, &[])).unwrap();

    ses.request(&mut buf, OP_GET_DEVICE_INFO, &[]).unwrap();
    let data = container(2, OP_GET_DEVICE_INFO, 1, &device_info());
    let info = DeviceInfo::parse(ses.data(&data).unwrap()).unwrap();
    assert!(info.is_mtp());
    assert!(info.supports(OP_GET_OBJECT_HANDLES) && !info.supports(OP_GET_THUMB));
    let mut tmp = [0u8; 32];
    assert_eq!(info.model.to_utf8(&mut tmp), "Telefono 1");
    assert!(info.serial.eq_ascii("ABC123"));
    assert_eq!(info.image_formats.iter().collect::<Vec<_>>(), [0x3801, 0x3001]);
    // Risposta con transazione sbagliata: rifiutata.
    assert_eq!(ses.response(&container(3, RC_OK, 7, &[])), Err(Error::Transaction));
    ses.response(&container(3, RC_OK, 1, &[])).unwrap();
}

#[test]
fn elenco_oggetti() {
    let mut ses = Session::new(1);
    let mut buf = [0u8; 32];
    ses.open(&mut buf).unwrap();
    ses.response(&container(3, RC_OK, 0, &[])).unwrap();
    let n = list_objects(&mut ses, &mut buf, ALL, ALL).unwrap();
    assert_eq!(n, 24);
    let mut handles = 3u32.to_le_bytes().to_vec();
    for h in [10u32, 11, 12] {
        handles.extend(h.to_le_bytes());
    }
    let d = container(2, OP_GET_OBJECT_HANDLES, 1, &handles);
    let a = Reader::new(ses.data(&d).unwrap()).array(4).unwrap();
    assert_eq!(a.iter().collect::<Vec<_>>(), [10, 11, 12]);
    assert_eq!(ses.response(&container(3, RC_DEVICE_BUSY, 1, &[])), Err(Error::Response(RC_DEVICE_BUSY)));
}

#[test]
fn object_info() {
    let mut d = Vec::new();
    d.extend(0x0001_0001u32.to_le_bytes());
    d.extend(FMT_EXIF_JPEG.to_le_bytes());
    d.extend(0u16.to_le_bytes());
    d.extend(123_456u32.to_le_bytes());
    d.extend(0u16.to_le_bytes());
    for v in [0u32, 0, 0, 4000, 3000, 24, 5] {
        d.extend(v.to_le_bytes());
    }
    d.extend(0u16.to_le_bytes());
    d.extend(0u32.to_le_bytes());
    d.extend(0u32.to_le_bytes());
    d.extend(s("IMG_0001.JPG"));
    d.extend(s("20261201T101500"));
    d.extend(s(""));
    d.push(0); // keywords vuote
    let o = ObjectInfo::parse(&d).unwrap();
    assert_eq!((o.size, o.image_width, o.image_height, o.parent), (123_456, 4000, 3000, 5));
    assert!(o.filename.eq_ascii("IMG_0001.JPG") && !o.is_folder());
    assert!(ObjectInfo::parse(&d[..20]).is_err());
}

#[test]
fn container_non_valido() {
    assert!(Container::parse(&[0; 11]).is_err());
    assert!(Container::parse(&container(9, 0, 0, &[])).is_err());
    let mut buf = [0u8; 8];
    assert_eq!(command(&mut buf, 1, 0, &[]), Err(Error::Full));
}
