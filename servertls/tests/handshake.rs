use haiku_servertls::Identity;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, ClientConnection, RootCertStore, ServerConnection};
use std::sync::Arc;

#[derive(Debug)]
struct Now;
impl rustls::time_provider::TimeProvider for Now {
    fn current_time(&self) -> Option<rustls::pki_types::UnixTime> {
        Some(rustls::pki_types::UnixTime::now())
    }
}

fn pair(host: &str, name: &str) -> (ClientConnection, ServerConnection) {
    let id = Identity::new([7u8; 32], host, 1, "261201000000Z", "491201000000Z");
    let mut roots = RootCertStore::empty();
    roots.add(CertificateDer::from(id.cert().to_vec())).expect("cert valido");
    let provider = Arc::new(rustls_rustcrypto::provider());
    let cc = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let c = ClientConnection::new(Arc::new(cc), ServerName::try_from(name.to_string()).unwrap()).unwrap();
    let s = ServerConnection::new(id.config(Arc::new(Now)).unwrap()).unwrap();
    (c, s)
}

fn run(c: &mut ClientConnection, s: &mut ServerConnection) -> Result<(), rustls::Error> {
    for _ in 0..20 {
        let mut buf = Vec::new();
        c.write_tls(&mut buf).unwrap();
        if !buf.is_empty() {
            s.read_tls(&mut &buf[..]).unwrap();
            s.process_new_packets()?;
        }
        let mut buf = Vec::new();
        s.write_tls(&mut buf).unwrap();
        if !buf.is_empty() {
            c.read_tls(&mut &buf[..]).unwrap();
            c.process_new_packets()?;
        }
    }
    Ok(())
}

#[test]
fn handshake_and_data() {
    let (mut c, mut s) = pair("haiku-server.local", "haiku-server.local");
    run(&mut c, &mut s).expect("stretta di mano");
    assert!(!c.is_handshaking() && !s.is_handshaking());
    use std::io::{Read, Write};
    c.writer().write_all(b"PROPFIND / HTTP/1.1\r\n").unwrap();
    run(&mut c, &mut s).unwrap();
    let mut got = [0u8; 32];
    let n = s.reader().read(&mut got).unwrap();
    assert_eq!(&got[..n], b"PROPFIND / HTTP/1.1\r\n");
}

#[test]
fn wrong_name_is_rejected() {
    let (mut c, mut s) = pair("haiku-server.local", "altro.local");
    assert!(run(&mut c, &mut s).is_err());
}
