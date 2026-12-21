use haiku_mk::bus::{Bus, BusError, MSG_BYTES};

// Endpoint: 0 = monolite, 1 = driver GPU, 2 = driver rete.
fn bus() -> Bus<4, 2> {
    let mut b = Bus::<4, 2>::new(2);
    b.allow(1, 0).unwrap();
    b.allow(0, 1).unwrap();
    b
}

#[test]
fn consegna_solo_su_regola() {
    let mut b = bus();
    b.send(1, 0, b"ciao").unwrap();
    let m = b.recv(0).unwrap();
    assert_eq!((m.from, m.to), (1, 0));
    assert_eq!(m.payload(), b"ciao");
}

#[test]
fn senza_regola_non_passa() {
    let mut b = bus();
    assert_eq!(b.send(2, 0, b"x"), Err(BusError::NotAllowed));
    assert_eq!(b.pending(0), 0);
}

#[test]
fn id_fuori_bus() {
    let mut b = bus();
    assert_eq!(b.send(9, 0, b"x"), Err(BusError::UnknownEndpoint));
    assert_eq!(b.allow(0, 4), Err(BusError::UnknownEndpoint));
    assert_eq!(b.stop(7), Err(BusError::UnknownEndpoint));
    assert!(b.recv(7).is_none());
}

#[test]
fn messaggio_troppo_grande() {
    let mut b = bus();
    assert_eq!(b.send(1, 0, &[0u8; MSG_BYTES + 1]), Err(BusError::TooLarge));
    b.send(1, 0, &[7u8; MSG_BYTES]).unwrap();
    assert_eq!(b.recv(0).unwrap().payload().len(), MSG_BYTES);
}

#[test]
fn coda_piena_e_ordine_fifo() {
    let mut b = bus();
    b.send(1, 0, b"a").unwrap();
    b.send(1, 0, b"b").unwrap();
    assert_eq!(b.send(1, 0, b"c"), Err(BusError::Full));
    assert_eq!(b.recv(0).unwrap().payload(), b"a");
    b.send(1, 0, b"c").unwrap();
    assert_eq!(b.recv(0).unwrap().payload(), b"b");
    assert_eq!(b.recv(0).unwrap().payload(), b"c");
    assert!(b.recv(0).is_none());
}

#[test]
fn driver_fermato_riceve_stopped_ma_svuota_la_coda() {
    let mut b = bus();
    b.send(1, 0, b"residuo").unwrap();
    b.stop(0).unwrap();
    assert_eq!(b.send(1, 0, b"x"), Err(BusError::Stopped));
    assert_eq!(b.recv(0).unwrap().payload(), b"residuo");
}

#[test]
fn fermo_di_un_driver_non_tocca_gli_altri() {
    let mut b = Bus::<4, 2>::new(2);
    b.allow(1, 0).unwrap();
    b.allow(2, 0).unwrap();
    b.stop(1).unwrap();
    assert_eq!(b.send(1, 0, b"x"), Err(BusError::Stopped));
    b.send(2, 0, b"rete").unwrap();
    assert_eq!(b.recv(0).unwrap().from, 2);
}
