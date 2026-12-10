//! HTTPS end-to-end: client HTTP/1.1 di `web` sopra TLS 1.3 verificato (embedded-tls + webpki)
//! contro `openssl s_server` locale. Con la CA giusta la risposta arriva e `secure` è vero;
//! con una CA diversa il client riceve `HttpError::Certificate` e non legge nulla.

use embedded_io::Write as _;
use embedded_io_adapters::std::FromStd;
use embedded_tls::blocking::TlsConnection;
use embedded_tls::webpki::CertVerifier;
use embedded_tls::{Aes128GcmSha256, Certificate, TlsClock, TlsConfig, TlsContext, TlsError};
use rand::rngs::OsRng;
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command};
use std::time::Duration;
use web::http::{Client, Connector, HttpError, Stream};
use web::url::Url;

struct SysClock;
impl TlsClock for SysClock {
    fn now() -> Option<u64> {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs())
    }
}

type Conn = TlsConnection<'static, FromStd<TcpStream>, Aes128GcmSha256>;

struct TlsStream(Conn);

impl Stream for TlsStream {
    fn write_all(&mut self, d: &[u8]) -> Result<(), HttpError> {
        self.0.write_all(d).map_err(|e| HttpError::Transport(format!("{e:?}")))?;
        self.0.flush().map_err(|e| HttpError::Transport(format!("{e:?}")))
    }
    fn read(&mut self, b: &mut [u8]) -> Result<usize, HttpError> {
        match self.0.read(b) {
            Ok(n) => Ok(n),
            // s_server -www chiude il TCP senza close_notify: per HTTP/1.0 è la fine del corpo.
            Err(TlsError::ConnectionClosed) | Err(TlsError::Io(_)) => Ok(0),
            Err(e) => Err(HttpError::Transport(format!("{e:?}"))),
        }
    }
}

/// Connettore https con una sola CA fidata. I buffer TLS vivono quanto il processo di test.
struct Https {
    ca: &'static [u8],
}

impl Connector for Https {
    fn connect(&mut self, host: &str, port: u16, tls: bool) -> Result<Box<dyn Stream>, HttpError> {
        assert!(tls, "questo connettore serve solo https");
        let sock = TcpStream::connect(("127.0.0.1", port)).map_err(|e| HttpError::Transport(e.to_string()))?;
        sock.set_read_timeout(Some(Duration::from_secs(10))).ok();
        let host: &'static str = Box::leak(host.to_string().into_boxed_str());
        let config: &'static TlsConfig<'static, Aes128GcmSha256> =
            Box::leak(Box::new(TlsConfig::new().with_server_name(host).with_ca(Certificate::X509(self.ca))));
        let rd: &'static mut [u8] = Box::leak(vec![0u8; 16640].into_boxed_slice());
        let wr: &'static mut [u8] = Box::leak(vec![0u8; 16640].into_boxed_slice());
        let mut tls: Conn = TlsConnection::new(FromStd::new(sock), rd, wr);
        tls.open::<OsRng, CertVerifier<Aes128GcmSha256, SysClock, 4096>>(TlsContext::new(config, &mut OsRng))
            .map_err(|e| match e {
                TlsError::InvalidCertificate
                | TlsError::InvalidCertificateEntry
                | TlsError::InvalidSignature
                | TlsError::InvalidSignatureScheme => HttpError::Certificate(format!("{e:?}")),
                other => HttpError::Transport(format!("{other:?}")),
            })?;
        Ok(Box::new(TlsStream(tls)))
    }
}

fn sh(args: &[&str]) {
    let st = Command::new(args[0]).args(&args[1..]).status().expect("openssl");
    assert!(st.success(), "comando fallito: {args:?}");
}

fn ca(dir: &Path, name: &str) -> Vec<u8> {
    let d = dir.to_str().unwrap();
    let (key, pem, der) = (format!("{d}/{name}.key"), format!("{d}/{name}.pem"), format!("{d}/{name}.der"));
    sh(&["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes",
        "-days", "2", "-subj", &format!("/CN={name}"), "-keyout", &key, "-out", &pem]);
    sh(&["openssl", "x509", "-in", &pem, "-outform", "DER", "-out", &der]);
    std::fs::read(der).unwrap()
}

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn https_get_with_verified_certificate() {
    let dir = std::env::temp_dir().join(format!("tls-web-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let d = dir.to_str().unwrap().to_string();
    let good: &'static [u8] = Box::leak(ca(&dir, "web-ca").into_boxed_slice());
    let bad: &'static [u8] = Box::leak(ca(&dir, "other-ca").into_boxed_slice());
    std::fs::write(format!("{d}/san.ext"), "subjectAltName=DNS:localhost\nbasicConstraints=CA:FALSE\n").unwrap();
    sh(&["openssl", "req", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes",
        "-subj", "/CN=localhost", "-keyout", &format!("{d}/server.key"), "-out", &format!("{d}/server.csr")]);
    sh(&["openssl", "x509", "-req", "-in", &format!("{d}/server.csr"), "-CA", &format!("{d}/web-ca.pem"),
        "-CAkey", &format!("{d}/web-ca.key"), "-CAcreateserial", "-days", "2", "-extfile", &format!("{d}/san.ext"),
        "-out", &format!("{d}/server.pem")]);

    let port: u16 = 14435;
    let child = Command::new("openssl")
        .args(["s_server", "-accept", &port.to_string(), "-cert", &format!("{d}/server.pem"),
            "-key", &format!("{d}/server.key"), "-tls1_3", "-www", "-quiet"])
        .spawn()
        .unwrap();
    let _server = Server(child);
    let up = (0..50).any(|_| {
        let ok = TcpStream::connect(("127.0.0.1", port)).is_ok();
        if !ok {
            std::thread::sleep(Duration::from_millis(100));
        }
        ok
    });
    assert!(up, "openssl s_server non risponde");

    let url = Url::parse(&format!("https://localhost:{port}/")).unwrap();
    let mut client = Client::new(Https { ca: good });
    let r = client.get(&url).expect("https verificato deve riuscire");
    assert_eq!(r.status, 200);
    assert!(r.secure && !r.downgraded);
    assert!(String::from_utf8_lossy(&r.body).contains("s_server"), "corpo inatteso");

    let mut wrong = Client::new(Https { ca: bad });
    match wrong.get(&url) {
        Err(HttpError::Certificate(_)) => {}
        other => panic!("CA sbagliata: atteso errore di certificato, ottenuto {other:?}"),
    }
}
