//! Come si cifra nel kernel: rustls, con le connessioni di `haiku-conn` sopra i socket di `netio`. Crittografia RustCrypto (provider `rustls-rustcrypto`, ancora alfa: **da verificare**
//! prima dell'uso in produzione), radici Mozilla (`webpki-roots`), ora dall'RTC.
use alloc::format;
use alloc::sync::Arc;
use alloc::vec;
use core::time::Duration;

use rustls::pki_types::UnixTime;
use rustls::time_provider::TimeProvider;
use rustls::{ClientConfig, RootCertStore};
use web::http::HttpError;

use crate::rtc;

#[derive(Debug)]
struct RtcTime;

impl TimeProvider for RtcTime {
    fn current_time(&self) -> Option<UnixTime> {
        Some(UnixTime::since_unix_epoch(Duration::from_secs(rtc::unix())))
    }
}

/// Per chi si cifra: cambia solo la lingua che si propone al server (ALPN).
#[derive(Clone, Copy)]
pub enum Uso {
    /// HTTP/2 se il sito lo offre, altrimenti HTTP/1.1.
    Web,
    /// DNS su TLS (RFC 7858), mai h2 verso un resolver.
    Dot,
    /// Nessuna: un server di posta che non la conosce rifiuterebbe.
    Posta,
}

/// Configurazione unica: radici Mozilla (più la CA di prova con `tls-test`).
pub fn config(uso: Uso) -> Result<Arc<ClientConfig>, HttpError> {
    static mut CONFIG: [Option<Arc<ClientConfig>>; 3] = [const { None }; 3];
    // SAFETY: kernel a un solo core; la rete si usa solo dal ciclo principale.
    let slot = unsafe { &mut (*core::ptr::addr_of_mut!(CONFIG))[uso as usize] };
    if let Some(c) = slot {
        return Ok(c.clone());
    }
    #[allow(unused_mut)]
    let mut roots = RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    #[cfg(any(feature = "tls-test", feature = "posta-test"))]
    roots
        .add(rustls::pki_types::CertificateDer::from(&include_bytes!("../../build/tlstest/ca.der")[..]))
        .map_err(|e| HttpError::Certificate(format!("{e:?}")))?;
    let mut c = ClientConfig::builder_with_details(Arc::new(rustls_rustcrypto::provider()), Arc::new(RtcTime))
        .with_safe_default_protocol_versions()
        .map_err(|e| HttpError::Transport(format!("{e:?}")))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    c.alpn_protocols = match uso {
        Uso::Web => vec![b"h2".to_vec(), b"http/1.1".to_vec()],
        Uso::Dot => vec![b"dot".to_vec()],
        Uso::Posta => vec![],
    };
    let c = Arc::new(c);
    *slot = Some(c.clone());
    Ok(c)
}

/// Identità TLS del NAS: il seme resta nel pool (creato al primo uso), il certificato è
/// autofirmato e vale fino al 2049. I client devono fidarsi dell'impronta, come con SSH.
pub fn nas_identity() -> Option<haiku_servertls::Identity> {
    const FILE: &str = "/nas-tls.seed";
    let seed: [u8; 32] = match crate::kfs::read(FILE).and_then(|v| v.try_into().ok()) {
        Some(s) => s,
        None => {
            let s = crate::rng::bytes32();
            if !crate::kfs::write(FILE, &s) {
                return None;
            }
            s
        }
    };
    Some(haiku_servertls::Identity::new(seed, "haiku-server.local", 1, "261201000000Z", "491201000000Z"))
}

/// Configurazione rustls del server con l'ora dell'RTC.
pub fn nas_config(id: &haiku_servertls::Identity) -> Option<Arc<rustls::ServerConfig>> {
    id.config(Arc::new(RtcTime)).ok()
}
