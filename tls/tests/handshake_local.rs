//! Handshake TLS 1.3 reale contro `openssl s_server` locale.
//! Il certificato server è firmato da una CA di test: la connessione passa solo
//! se la verifica (catena + nome host) va a buon fine. Con una CA diversa deve fallire.

use embedded_io::{Read as _, Write as _};
use embedded_io_adapters::std::FromStd;
use embedded_tls::blocking::TlsConnection;
use embedded_tls::webpki::CertVerifier;
use embedded_tls::{Aes128GcmSha256, Certificate, TlsClock, TlsConfig, TlsContext};
use rand::rngs::OsRng;
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command};
use std::time::Duration;

struct SysClock;
impl TlsClock for SysClock {
    fn now() -> Option<u64> {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs())
    }
}

fn sh(args: &[&str]) {
    let st = Command::new(args[0]).args(&args[1..]).status().expect("openssl");
    assert!(st.success(), "comando fallito: {args:?}");
}

fn ca(dir: &Path, name: &str) -> Vec<u8> {
    let d = dir.to_str().unwrap();
    let key = format!("{d}/{name}.key");
    let pem = format!("{d}/{name}.pem");
    let der = format!("{d}/{name}.der");
    sh(&["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes",
        "-days", "2", "-subj", &format!("/CN={name}"), "-keyout", &key, "-out", &pem]);
    sh(&["openssl", "x509", "-in", &pem, "-outform", "DER", "-out", &der]);
    std::fs::read(der).unwrap()
}

fn connect_ok(ca_der: &[u8], port: u16) -> Result<String, String> {
    let sock = TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    sock.set_read_timeout(Some(Duration::from_secs(10))).ok();
    let config = TlsConfig::new().with_server_name("localhost").with_ca(Certificate::X509(ca_der));
    let mut rd = vec![0u8; 16384];
    let mut wr = vec![0u8; 16384];
    let mut tls: TlsConnection<FromStd<TcpStream>, Aes128GcmSha256> =
        TlsConnection::new(FromStd::new(sock), &mut rd, &mut wr);
    tls.open::<OsRng, CertVerifier<Aes128GcmSha256, SysClock, 4096>>(TlsContext::new(&config, &mut OsRng))
        .map_err(|e| format!("{e:?}"))?;
    tls.write_all(b"GET / HTTP/1.0\r\nHost: localhost\r\n\r\n").map_err(|e| format!("{e:?}"))?;
    tls.flush().map_err(|e| format!("{e:?}"))?;
    let mut out = Vec::new();
    let mut buf = [0u8; 1024];
    loop {
        match tls.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => out.extend_from_slice(&buf[..n]),
        }
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn verified_handshake_with_local_openssl() {
    let dir = std::env::temp_dir().join(format!("tls-hs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let d = dir.to_str().unwrap().to_string();

    let ca_der = ca(&dir, "test-ca");
    let other_der = ca(&dir, "other-ca");
    // Certificato server per localhost, firmato dalla CA di test.
    std::fs::write(format!("{d}/san.ext"), "subjectAltName=DNS:localhost\nbasicConstraints=CA:FALSE\n").unwrap();
    sh(&["openssl", "req", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes",
        "-subj", "/CN=localhost", "-keyout", &format!("{d}/server.key"), "-out", &format!("{d}/server.csr")]);
    sh(&["openssl", "x509", "-req", "-in", &format!("{d}/server.csr"), "-CA", &format!("{d}/test-ca.pem"),
        "-CAkey", &format!("{d}/test-ca.key"), "-CAcreateserial", "-days", "2", "-extfile", &format!("{d}/san.ext"),
        "-out", &format!("{d}/server.pem")]);

    let port: u16 = 14433;
    let child = Command::new("openssl")
        .args(["s_server", "-accept", &port.to_string(), "-cert", &format!("{d}/server.pem"),
            "-key", &format!("{d}/server.key"), "-tls1_3", "-www", "-quiet"])
        .spawn()
        .unwrap();
    let _server = Server(child);
    // Attendi che il server ascolti.
    let mut up = false;
    for _ in 0..50 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            up = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(up, "openssl s_server non risponde");

    let body = connect_ok(&ca_der, port).expect("handshake verificato deve riuscire");
    assert!(body.contains("200"), "risposta inattesa: {body:?}");

    let err = connect_ok(&other_der, port).expect_err("CA sbagliata: deve fallire");
    assert!(!err.is_empty());
}
