use super::*;

/// Firmatore finto: la "firma" è il token ripetuto, la chiave è un testo fisso.
struct Fake;
impl Signer for Fake {
    fn sign_token(&self, t: &[u8; TOKEN_LEN], out: &mut [u8; SIGNATURE_LEN]) -> bool {
        out.iter_mut().enumerate().for_each(|(i, b)| *b = t[i % TOKEN_LEN]);
        true
    }
    fn public_key(&self, out: &mut [u8]) -> usize {
        out[..5].copy_from_slice(b"KEY\0\0");
        5
    }
}

/// Separa un messaggio scritto da `message`.
fn split(buf: &[u8]) -> (Header, &[u8]) {
    let h = Header::decode(buf).unwrap();
    (h, &buf[HEADER_LEN..HEADER_LEN + h.data_len as usize])
}

/// Il "telefono": costruisce un messaggio e lo fa vedere all'host.
fn from_device<'a>(host: &mut Host, s: &dyn Signer, cmd: u32, a0: u32, a1: u32, data: &'a [u8], out: &mut [u8]) -> Result<(usize, Event<'a>), Error> {
    let mut m = vec![0u8; HEADER_LEN + data.len()];
    message(&mut m, cmd, a0, a1, data).unwrap();
    let (h, p) = split(&m);
    let r = host.handle(&h, data, s, out)?;
    let _ = p;
    Ok((r.send, r.event))
}

fn online() -> Host {
    let mut h = Host::new(MAX_DATA_NEW);
    let mut out = [0u8; 256];
    h.connect(&mut out).unwrap();
    let (_, ev) = from_device(&mut h, &NoKey, CNXN, VERSION_NO_CHECKSUM, 4096, b"device::ro.product.name=prova;\0", &mut out).unwrap();
    assert!(matches!(ev, Event::Connected { .. }));
    h
}

#[test]
fn intestazione_e_checksum() {
    let mut b = [0u8; 64];
    let n = message(&mut b, WRTE, 1, 2, b"abc").unwrap();
    assert_eq!(n, 27);
    assert_eq!(&b[..4], b"WRTE");
    assert_eq!(&b[20..24], &(!WRTE).to_le_bytes());
    let (h, p) = split(&b);
    assert_eq!((h.arg0, h.arg1, h.data_len, h.data_checksum), (1, 2, 3, 97 + 98 + 99));
    assert!(h.verify(p, VERSION_CHECKSUM).is_ok());
    assert_eq!(h.verify(b"abd", VERSION_CHECKSUM), Err(Error::Checksum));
    assert!(h.verify(b"abd", VERSION_NO_CHECKSUM).is_ok()); // da v2 il checksum non conta
    assert_eq!(h.verify(b"ab", VERSION_NO_CHECKSUM), Err(Error::Malformed));
    b[20] ^= 1;
    assert_eq!(Header::decode(&b).err(), Some(Error::Malformed));
    assert_eq!(message(&mut b[..10], OKAY, 0, 0, &[]), Err(Error::Full));
}

#[test]
fn connessione_senza_autenticazione() {
    let mut host = Host::new(MAX_DATA_NEW);
    let mut out = [0u8; 256];
    let n = host.connect(&mut out).unwrap();
    let (h, p) = split(&out[..n]);
    assert_eq!((h.command, h.arg0, h.arg1), (CNXN, VERSION_NO_CHECKSUM, MAX_DATA_NEW));
    assert!(p.starts_with(b"host::"));
    assert_eq!(host.state(), State::Connecting);
    let (_, ev) = from_device(&mut host, &NoKey, CNXN, VERSION_NO_CHECKSUM, 1 << 20, b"device::\0", &mut out).unwrap();
    assert_eq!(ev, Event::Connected { version: VERSION_NO_CHECKSUM, max_data: MAX_DATA_NEW, banner: b"device::\0" });
    assert_eq!(host.state(), State::Online);
}

#[test]
fn autenticazione_firma_poi_chiave() {
    let mut host = Host::new(MAX_DATA_NEW);
    let mut out = [0u8; 1024];
    host.connect(&mut out).unwrap();
    let token = [7u8; TOKEN_LEN];
    // 1° TOKEN: si risponde con la firma.
    let (n, ev) = from_device(&mut host, &Fake, AUTH, AUTH_TOKEN, 0, &token, &mut out).unwrap();
    assert_eq!(ev, Event::None);
    let (h, p) = split(&out[..n]);
    assert_eq!((h.command, h.arg0, p.len()), (AUTH, AUTH_SIGNATURE, SIGNATURE_LEN));
    assert!(p.iter().all(|&b| b == 7));
    assert_eq!(host.state(), State::Authenticating);
    // 2° TOKEN: il telefono non conosce la chiave: si manda la chiave pubblica.
    let (n, ev) = from_device(&mut host, &Fake, AUTH, AUTH_TOKEN, 0, &token, &mut out).unwrap();
    assert_eq!(ev, Event::NeedsUserApproval);
    let (h, p) = split(&out[..n]);
    assert_eq!((h.arg0, p), (AUTH_RSAPUBLICKEY, &b"KEY\0\0"[..]));
    // 3° TOKEN: l'utente non ha ancora accettato, niente da mandare.
    let (n, ev) = from_device(&mut host, &Fake, AUTH, AUTH_TOKEN, 0, &token, &mut out).unwrap();
    assert_eq!((n, ev), (0, Event::NeedsUserApproval));
    // Dopo l'approvazione arriva il CNXN.
    let (_, ev) = from_device(&mut host, &Fake, CNXN, VERSION_NO_CHECKSUM, 4096, b"device::\0", &mut out).unwrap();
    assert!(matches!(ev, Event::Connected { max_data: 4096, .. }));
}

#[test]
fn senza_chiave_errore() {
    let mut host = Host::new(MAX_DATA_NEW);
    let mut out = [0u8; 512];
    host.connect(&mut out).unwrap();
    let token = [1u8; TOKEN_LEN];
    assert_eq!(from_device(&mut host, &NoKey, AUTH, AUTH_TOKEN, 0, &token, &mut out).err(), Some(Error::Auth));
    // Token di lunghezza sbagliata.
    let mut host = Host::new(MAX_DATA_NEW);
    host.connect(&mut out).unwrap();
    assert_eq!(from_device(&mut host, &Fake, AUTH, AUTH_TOKEN, 0, &[1, 2, 3], &mut out).err(), Some(Error::Malformed));
}

#[test]
fn shell_dal_telefono() {
    let mut host = online();
    let mut out = [0u8; 512];
    let (local, n) = host.open("shell:echo ciao", &mut out).unwrap();
    let (h, p) = split(&out[..n]);
    assert_eq!((h.command, h.arg0, h.arg1), (OPEN, local, 0));
    assert_eq!(p, b"shell:echo ciao\0");
    // Prima di OKAY non si scrive.
    assert_eq!(host.write(local, b"x", &mut out), Err(Error::State));
    // Il telefono accetta con id remoto 77.
    let (_, ev) = from_device(&mut host, &NoKey, OKAY, 77, local, &[], &mut out).unwrap();
    assert_eq!(ev, Event::Opened { local });
    // Arrivano dati: l'host risponde OKAY.
    let (n, ev) = from_device(&mut host, &NoKey, WRTE, 77, local, b"ciao\n", &mut out).unwrap();
    assert_eq!(ev, Event::Data { local, data: b"ciao\n" });
    let (h, _) = split(&out[..n]);
    assert_eq!((h.command, h.arg0, h.arg1), (OKAY, local, 77));
    // Scrittura: un solo WRTE alla volta.
    let n = host.write(local, b"ls\n", &mut out).unwrap();
    let (h, p) = split(&out[..n]);
    assert_eq!((h.command, h.arg0, h.arg1, p), (WRTE, local, 77, &b"ls\n"[..]));
    assert_eq!(host.write(local, b"x", &mut out), Err(Error::State));
    let (_, ev) = from_device(&mut host, &NoKey, OKAY, 77, local, &[], &mut out).unwrap();
    assert_eq!(ev, Event::WriteDone { local });
    // Troppi dati per un messaggio.
    let big = vec![0u8; host.device_max_data() as usize + 1];
    assert_eq!(host.write(local, &big, &mut vec![0u8; 8192]), Err(Error::Full));
    // Il telefono chiude: l'host conferma.
    let (n, ev) = from_device(&mut host, &NoKey, CLSE, 77, local, &[], &mut out).unwrap();
    assert_eq!(ev, Event::Closed { local });
    assert_eq!(split(&out[..n]).0.command, CLSE);
    assert_eq!(host.write(local, b"x", &mut out), Err(Error::Stream));
}

#[test]
fn apertura_rifiutata_e_chiusura_nostra() {
    let mut host = online();
    let mut out = [0u8; 256];
    let (a, _) = host.open("nope:", &mut out).unwrap();
    // CLSE con arg0 = 0: servizio rifiutato, nessuna risposta.
    let (n, ev) = from_device(&mut host, &NoKey, CLSE, 0, a, &[], &mut out).unwrap();
    assert_eq!((n, ev), (0, Event::Closed { local: a }));
    let (b, _) = host.open("shell:", &mut out).unwrap();
    from_device(&mut host, &NoKey, OKAY, 5, b, &[], &mut out).unwrap();
    let n = host.close(b, &mut out).unwrap();
    let (h, _) = split(&out[..n]);
    assert_eq!((h.command, h.arg0, h.arg1), (CLSE, b, 5));
    // Esaurimento dei flussi.
    for _ in 0..MAX_STREAMS {
        host.open("shell:", &mut out).unwrap();
    }
    assert_eq!(host.open("shell:", &mut out).err(), Some(Error::Stream));
}

#[test]
fn non_connesso() {
    let mut host = Host::new(MAX_DATA_NEW);
    let mut out = [0u8; 64];
    assert_eq!(host.open("shell:", &mut out).err(), Some(Error::State));
    let h = Header { command: OKAY, arg0: 1, arg1: 1, data_len: 0, data_checksum: 0 };
    assert_eq!(host.handle(&h, &[], &NoKey, &mut out).err(), Some(Error::State));
}
