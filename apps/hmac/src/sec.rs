//! Security: certificati, a chi si dà fiducia, connessioni sicure (SecureTransport). Dalla documentazione pubblica. La crittografia non è
//! nostra: è `rustls`, con le autorità di Mozilla (`webpki-root-certs`) e quelle di `/etc/ssl/cert.pem`, se il programma ne ha uno.
//! Il portachiavi c'è ed è vuoto.
use crate::cf::{self, held, list, made, new, string, Body};
use crate::*;
use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::UnbufferedClientConnection;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, TrustAnchor, UnixTime};
use rustls::unbuffered::{ConnectionState, EncodeError, EncryptError, UnbufferedStatus};
use rustls::{CertificateError, DigitallySignedStruct, SignatureScheme};

type Ref = usize;
pub enum Thing { Cert(Vec<u8>), Policy(Option<String>), Trust(Trust), Ssl(Box<Ssl>) }
pub struct Trust { certs: Vec<Vec<u8>>, host: Option<String>, more: Vec<Vec<u8>>, only: bool, when: Option<f64>, chain: Vec<Ref>, code: Option<i32> }
impl Drop for Trust { fn drop(&mut self) { for &c in &self.chain { unsafe { cf::CFRelease(c); } } } }

/// Cosa non va, coi numeri di Apple: per chi controlla a mano (`SecTrust`) e per chi si collega (`SSLHandshake`).
const EXPIRED: i32 = -67818;
const HOST: i32 = -67602;
const UNKNOWN: i32 = -67843;
const NOT_YET: i32 = -67819;
const BAD: i32 = -26275;
fn on_wire(e: i32) -> i32 { match e { EXPIRED => -9814, NOT_YET => -9815, HOST => -9843, UNKNOWN => -9812, _ => -9807 } }
fn words(e: i32) -> &'static str {
    match e {
        0 => "No error.", -4 => "Function or operation not implemented.", -50 => "One or more parameters passed to a function were not valid.", -25300 => "The specified item could not be found in the keychain.",
        EXPIRED | -9814 => "The certificate has expired.", NOT_YET | -9815 => "The certificate is not valid yet.", HOST | -9843 => "The host name does not match the certificate.", UNKNOWN | -9812 => "The certificate is not trusted.",
        BAD => "Unable to decode the provided data.", -9803 => "The operation would block.", -9805 => "The connection was closed.", -9806 => "The connection was closed because of an error.", _ => "The operation could not be completed.",
    }
}

fn provider() -> &'static Arc<CryptoProvider> {
    static mut ONE: Option<Arc<CryptoProvider>> = None;
    static LOCK: thread::Lock = thread::Lock::new();
    LOCK.take();
    // SAFETY: si scrive una volta, col lucchetto.
    let p = unsafe { (*&raw mut ONE).get_or_insert_with(|| Arc::new(rustls_rustcrypto::provider())) };
    LOCK.leave();
    p
}
fn now() -> UnixTime { let mut t = [0u64; 2]; unsafe { raw!(228, 0, t.as_mut_ptr()); } UnixTime::since_unix_epoch(core::time::Duration::from_secs(t[0])) }

/// Le autorità che il programma si porta: `/etc/ssl/cert.pem`, dove le tiene anche il Mac.
fn own() -> Vec<Vec<u8>> {
    let mut b = Vec::new();
    unsafe {
        let fd = raw!(2, c"/etc/ssl/cert.pem".as_ptr(), 0x80000, 0);
        if fd < 0 { return b; }
        let mut t = Vec::new();
        let mut c = [0u8; 4096];
        loop { let n = raw!(0, fd, c.as_mut_ptr(), 4096); if n <= 0 || t.len() > 4 << 20 { break; } t.extend_from_slice(&c[..n as usize]); }
        raw!(3, fd);
        for p in String::from_utf8_lossy(&t).split("-----BEGIN CERTIFICATE-----").skip(1) { b.extend(p.split("-----END").next().map(base64)); }
    }
    b
}
fn base64(t: &str) -> Vec<u8> {
    let (mut o, mut a, mut n) = (Vec::new(), 0u32, 0);
    for c in t.bytes() {
        let v = match c { b'A'..=b'Z' => c - b'A', b'a'..=b'z' => c - b'a' + 26, b'0'..=b'9' => c - b'0' + 52, b'+' => 62, b'/' => 63, _ => continue };
        (a, n) = (a << 6 | v as u32, n + 6);
        if n >= 8 { n -= 8; o.push((a >> n) as u8); }
    }
    o
}

/// Il giudizio su `certs` (prima quello del computer con cui si parla): la catena fino all'autorità, o che cosa non va.
fn judge(certs: &[Vec<u8>], host: Option<&str>, more: &[Vec<u8>], only: bool, when: UnixTime) -> Result<Vec<Vec<u8>>, i32> {
    let der: Vec<CertificateDer> = certs.iter().map(|c| CertificateDer::from(&c[..])).collect();
    let ee = webpki::EndEntityCert::try_from(der.first().ok_or(BAD)?).map_err(|_| BAD)?;
    let own = if only { Vec::new() } else { own() };
    let roots = more.iter().chain(&own).map(|c| CertificateDer::from(&c[..])).chain(webpki_root_certs::TLS_SERVER_ROOT_CERTS.iter().filter(|_| !only).cloned());
    let mut known: Vec<(TrustAnchor, Vec<u8>)> = Vec::new();
    for r in roots { if let Ok(a) = webpki::anchor_from_trusted_cert(&r) { known.push((a.to_owned(), r.to_vec())); } }
    let anchors: Vec<TrustAnchor> = known.iter().map(|k| k.0.clone()).collect();
    // Chi l'ha scelto proprio lui come autorità si fida anche se si è firmato da solo.
    let chain = if more.contains(&certs[0]) { Vec::from([certs[0].clone()]) } else {
        let p = ee.verify_for_usage(provider().signature_verification_algorithms.all, &anchors, &der[1..], when, webpki::KeyUsage::server_auth(), None, None).map_err(|e| match e {
            webpki::Error::CertExpired { .. } => EXPIRED, webpki::Error::CertNotValidYet { .. } => NOT_YET, webpki::Error::BadDer => BAD, _ => UNKNOWN,
        })?;
        let mut v = Vec::from([certs[0].clone()]);
        v.extend(p.intermediate_certificates().map(|c| c.der().to_vec()));
        v.extend(known.iter().find(|k| k.0 == *p.anchor()).map(|k| k.1.clone()));
        v
    };
    if let Some(h) = host { ServerName::try_from(h).ok().and_then(|n| ee.verify_is_valid_for_subject_name(&n).ok()).ok_or(HOST)?; }
    Ok(chain)
}

/// Un pezzo di DER: di che genere, cosa contiene, cosa viene dopo.
fn der(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&t, r) = b.split_first()?;
    let (&l, r) = r.split_first()?;
    let (n, r) = if l < 128 { (l as usize, r) } else { let k = (l & 127) as usize; if k > 4 { return None; } (r.get(..k)?.iter().fold(0, |a, &c| a << 8 | c as usize), &r[k..]) };
    Some((t, r.get(..n)?, &r[n..]))
}
/// Di chi è: il nome (`CN`), o l'organizzazione.
fn owner(cert: &[u8]) -> Option<String> {
    let mut b = der(der(cert)?.1)?.1;
    if b.first() == Some(&0xA0) { b = der(b)?.2; }
    for _ in 0..4 { b = der(b)?.2; }
    let (mut b, mut best) = (der(b)?.1, None);
    while let Some((_, set, rest)) = der(b) {
        let (_, oid, v) = der(der(set)?.1)?;
        if let [0x55, 4, k @ (3 | 10)] = oid { if *k == 3 || best.is_none() { best = der(v).map(|v| String::from_utf8_lossy(v.1).into_owned()); } }
        b = rest;
    }
    best
}

fn cert(b: &[u8]) -> Ref { made(Body::Sec(Thing::Cert(b.to_vec()))) }
pub fn shown(t: &Thing) -> String { match t { Thing::Cert(c) => alloc::format!("<cert s: {}>", owner(c).unwrap_or_default()), Thing::Policy(_) => "<SecPolicy>".into(), Thing::Trust(_) => "<SecTrust>".into(), Thing::Ssl(_) => "<SSLContext>".into() } }
pub fn kind(t: &Thing) -> usize { match t { Thing::Cert(_) => 100, Thing::Policy(_) => 101, Thing::Trust(_) => 102, Thing::Ssl(_) => 103 } }
pub fn same(a: &Thing, b: &Thing) -> bool { matches!((a, b), (Thing::Cert(a), Thing::Cert(b)) if a == b) }
unsafe fn thing<'a>(r: Ref) -> Option<&'a mut Thing> { match cf::body(r) { Body::Sec(t) => Some(t), _ => None } }
unsafe fn trust<'a>(r: Ref) -> Option<&'a mut Trust> { match thing(r)? { Thing::Trust(t) => Some(t), _ => None } }
unsafe fn ssl<'a>(r: Ref) -> Option<&'a mut Ssl> { match thing(r)? { Thing::Ssl(s) => Some(s), _ => None } }
/// Una cosa sola o un elenco.
unsafe fn each(r: Ref) -> Vec<Ref> { if cf::CFGetTypeID(r) == 19 { list(r).0.clone() } else if r == 0 { Vec::new() } else { Vec::from([r]) } }
unsafe fn certs(r: Ref) -> Vec<Vec<u8>> { each(r).into_iter().filter_map(|c| match thing(c)? { Thing::Cert(b) => Some(b.clone()), _ => None }).collect() }
fn all(v: impl Iterator<Item = Ref>) -> Ref { let a = made(Body::List(Vec::new(), cf::usual())); unsafe { list(a).0.extend(v); } a }
fn roots() -> Ref { all(own().iter().map(|c| cert(c)).chain(webpki_root_certs::TLS_SERVER_ROOT_CERTS.iter().map(|c| cert(c)))) }

impl Trust {
    fn new(certs: Vec<Vec<u8>>, host: Option<String>) -> Trust { Trust { certs, host, more: Vec::new(), only: false, when: None, chain: Vec::new(), code: None } }
    /// Zero se va bene.
    fn code(&mut self) -> i32 {
        if let Some(c) = self.code { return c; }
        let when = self.when.map_or_else(now, |t| UnixTime::since_unix_epoch(core::time::Duration::from_secs((t + cf::SINCE_1970).max(0.0) as u64)));
        let r = judge(&self.certs, self.host.as_deref(), &self.more, self.only, when);
        let c = r.as_ref().map_or_else(|e| *e, |_| 0);
        for c in core::mem::replace(&mut self.chain, r.as_ref().unwrap_or(&self.certs).iter().map(|c| cert(c)).collect()) { unsafe { cf::CFRelease(c); } }
        self.code = Some(c);
        c
    }
}

c! {
    fn SecCertificateCreateWithData(_a: usize, d: Ref) -> Ref { let b = cf::data(d); if webpki::EndEntityCert::try_from(&CertificateDer::from(&b[..])).is_ok() || owner(b).is_some() { cert(b) } else { 0 } }
    fn SecCertificateCopyData(c: Ref) -> Ref { match thing(c) { Some(Thing::Cert(b)) => made(Body::Data(b.clone())), _ => 0 } }
    fn SecCertificateCopySubjectSummary(c: Ref) -> Ref { match thing(c) { Some(Thing::Cert(b)) => owner(b).map_or(0, |t| new(&t)), _ => 0 } }
    fn SecCertificateCopyCommonName(c: Ref, o: *mut Ref) -> i32 { *o = SecCertificateCopySubjectSummary(c); 0 }
    fn SecCertificateGetTypeID() -> usize { 100 } fn SecPolicyGetTypeID() -> usize { 101 } fn SecTrustGetTypeID() -> usize { 102 } fn SSLContextGetTypeID() -> usize { 103 } fn SecIdentityGetTypeID() -> usize { 104 } fn SecKeyGetTypeID() -> usize { 105 }
    // Il programma che guarda la propria firma: qui nessun permesso speciale.
    fn SecCodeCopySelf(_f: u32, o: *mut Ref) -> i32 { *o = coll::empty_map(); 0 }
    fn SecCodeCopySigningInformation(_c: Ref, _f: u32, o: *mut Ref) -> i32 { *o = coll::empty_map(); 0 }
    fn SecPolicyCreateSSL(_server: bool, host: Ref) -> Ref { made(Body::Sec(Thing::Policy(if host == 0 { None } else { Some(string(host)) }))) }
    fn SecPolicyCreateBasicX509() -> Ref { SecPolicyCreateSSL(true, 0) }
    fn SecPolicyCreateRevocation(_f: usize) -> Ref { SecPolicyCreateSSL(true, 0) }

    fn SecTrustCreateWithCertificates(c: Ref, p: Ref, o: *mut Ref) -> i32 {
        let v = certs(c);
        if v.is_empty() || o.is_null() { return -50; }
        *o = made(Body::Sec(Thing::Trust(Trust::new(v, None))));
        SecTrustSetPolicies(*o, p)
    }
    fn SecTrustSetPolicies(t: Ref, p: Ref) -> i32 { let Some(t) = trust(t) else { return -50 }; t.host = each(p).into_iter().find_map(|p| match thing(p)? { Thing::Policy(h) => h.clone(), _ => None }); t.code = None; 0 }
    fn SecTrustSetAnchorCertificates(t: Ref, c: Ref) -> i32 { let Some(t) = trust(t) else { return -50 }; (t.more, t.only, t.code) = (certs(c), c != 0, None); 0 }
    fn SecTrustSetAnchorCertificatesOnly(t: Ref, only: bool) -> i32 { let Some(t) = trust(t) else { return -50 }; (t.only, t.code) = (only, None); 0 }
    fn SecTrustSetVerifyDate(t: Ref, d: Ref) -> i32 { let Some(t) = trust(t) else { return -50 }; (t.when, t.code) = (match cf::body(d) { Body::Date(d) => Some(*d), _ => None }, None); 0 }
    fn SecTrustSetNetworkFetchAllowed(_t: Ref, _on: bool) -> i32 { 0 }
    fn SecTrustSetOptions(_t: Ref, _o: u32) -> i32 { 0 }
    fn SecTrustSetOCSPResponse(_t: Ref, _d: Ref) -> i32 { 0 }
    fn SecTrustEvaluateWithError(t: Ref, e: *mut Ref) -> bool {
        let c = trust(t).map_or(-50, |t| t.code());
        if !e.is_null() { *e = 0; if c != 0 { let i = cf::CFDictionaryCreateMutable(0, 0, &raw const cf::kCFTypeDictionaryKeyCallBacks as *const usize, &raw const cf::kCFTypeDictionaryValueCallBacks as *const usize); let w = new(words(c)); cf::CFDictionarySetValue(i, cf::kCFErrorLocalizedDescriptionKey as *const cf::Fixed as Ref, w); cf::CFRelease(w); *e = cf::CFErrorCreate(0, cf::kCFErrorDomainOSStatus as *const cf::Fixed as Ref, c as isize, i); cf::CFRelease(i); } }
        c == 0
    }
    /// 4: va bene; 5: non va, ma il programma può decidere lo stesso.
    fn SecTrustEvaluate(t: Ref, o: *mut u32) -> i32 { let Some(t) = trust(t) else { return -50 }; let c = t.code(); if !o.is_null() { *o = if c == 0 { 4 } else { 5 }; } 0 }
    fn SecTrustGetTrustResult(t: Ref, o: *mut u32) -> i32 { SecTrustEvaluate(t, o) }
    fn SecTrustGetCertificateCount(t: Ref) -> isize { trust(t).map_or(0, |t| { t.code(); t.chain.len() as isize }) }
    fn SecTrustGetCertificateAtIndex(t: Ref, i: isize) -> Ref { trust(t).and_then(|t| { t.code(); t.chain.get(i as usize).copied() }).unwrap_or(0) }
    fn SecTrustCopyCertificateChain(t: Ref) -> Ref { trust(t).map_or(0, |t| { t.code(); all(t.chain.iter().map(|&c| held(c))) }) }
    fn SecTrustCopyAnchorCertificates(o: *mut Ref) -> i32 { *o = roots(); 0 }
    /// Le autorità di sistema (2); quelle aggiunte dalla persona o da chi amministra non ci sono.
    fn SecTrustSettingsCopyCertificates(whose: u32, o: *mut Ref) -> i32 { *o = 0; if whose != 2 { return -25263; } *o = roots(); 0 }
    fn SecTrustSettingsCopyTrustSettings(_c: Ref, whose: u32, o: *mut Ref) -> i32 { *o = 0; if whose != 2 { return -25300; } *o = all([].into_iter()); 0 }
    fn SecCopyErrorMessageString(e: i32, _r: usize) -> Ref { new(words(e)) }

    // Il portachiavi: niente da trovare, e niente si salva.
    fn SecItemCopyMatching(_q: Ref, o: *mut Ref) -> i32 { if !o.is_null() { *o = 0; } -25300 }
    fn SecItemAdd(_q: Ref, o: *mut Ref) -> i32 { if !o.is_null() { *o = 0; } -25291 }
    fn SecItemUpdate(_q: Ref, _a: Ref) -> i32 { -25300 }
    fn SecItemDelete(_q: Ref) -> i32 { -25300 }
    fn SecKeychainCopyDefault(o: *mut Ref) -> i32 { *o = 0; -25307 }
    fn SecKeychainFindGenericPassword(_k: Ref, _a: u32, _b: usize, _c: u32, _d: usize, _n: *mut u32, _p: *mut usize, _i: *mut Ref) -> i32 { -25300 }
    fn SecKeychainAddGenericPassword(_k: Ref, _a: u32, _b: usize, _c: u32, _d: usize, _n: u32, _p: usize, _i: *mut Ref) -> i32 { -25291 }
    fn SecKeychainItemFreeContent(_a: usize, _d: usize) -> i32 { 0 }
    fn SecPKCS12Import(_d: Ref, _o: Ref, o: *mut Ref) -> i32 { *o = 0; -4 }
    fn SecIdentityCopyCertificate(_i: Ref, o: *mut Ref) -> i32 { *o = 0; -50 }
}
cf::names! {
    kSecClass "class"; kSecClassGenericPassword "genp"; kSecClassInternetPassword "inet"; kSecClassCertificate "cert"; kSecClassKey "keys"; kSecClassIdentity "idnt"; kSecAttrAccount "acct"; kSecAttrService "svce"; kSecAttrServer "srvr";
    kSecAttrLabel "labl"; kSecAttrDescription "desc"; kSecAttrComment "icmt"; kSecAttrGeneric "gena"; kSecAttrProtocol "ptcl"; kSecAttrPath "path"; kSecAttrPort "port"; kSecAttrAccessGroup "agrp"; kSecAttrAccessible "pdmn";
    kSecAttrAccessibleWhenUnlocked "ak"; kSecAttrAccessibleAfterFirstUnlock "ck"; kSecAttrAccessibleWhenUnlockedThisDeviceOnly "aku"; kSecAttrSynchronizable "sync"; kSecAttrSynchronizableAny "syna"; kSecAttrCreationDate "cdat"; kSecAttrModificationDate "mdat";
    kSecValueData "v_Data"; kSecValueRef "v_Ref"; kSecValuePersistentRef "v_PersistentRef"; kSecReturnData "r_Data"; kSecReturnRef "r_Ref"; kSecReturnAttributes "r_Attributes"; kSecReturnPersistentRef "r_PersistentRef";
    kSecMatchLimit "m_Limit"; kSecMatchLimitOne "m_LimitOne"; kSecMatchLimitAll "m_LimitAll"; kSecMatchPolicy "m_Policy"; kSecMatchTrustedOnly "m_TrustedOnly"; kSecMatchSubjectContains "m_SubjectContains"; kSecUseKeychain "u_Keychain"; kSecUseDataProtectionKeychain "nleg";
    kSecImportExportPassphrase "passphrase"; kSecImportItemIdentity "identity"; kSecImportItemCertChain "chain"; kSecImportItemTrust "trust"; kSecImportItemLabel "label"; kSecImportItemKeyID "keyid"; kSecImportExportKeychain "keychain";
    kSecPolicyAppleSSL "1.2.840.113635.100.1.3"; kSecPolicyAppleX509Basic "1.2.840.113635.100.1.2"; kSecPolicyOid "SecPolicyOid"; kSecPolicyName "SecPolicyName"; kSecPolicyClient "SecPolicyClient";
}
data! { kSecRandomDefault: usize = 0; }

/// Chi giudica durante la stretta di mano: tiene i certificati, e se il programma ha detto che ci pensa lui lascia passare.
struct Check { host: Option<String>, his: bool, seen: UnsafeCell<(Vec<Vec<u8>>, i32)> }
// SAFETY: un contesto lo usa un thread alla volta, come vuole Apple.
unsafe impl Sync for Check {}
unsafe impl Send for Check {}
impl core::fmt::Debug for Check { fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result { f.write_str("Check") } }
impl ServerCertVerifier for Check {
    fn verify_server_cert(&self, ee: &CertificateDer<'_>, more: &[CertificateDer<'_>], _n: &ServerName<'_>, _o: &[u8], now: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        let v: Vec<Vec<u8>> = [ee].into_iter().chain(more).map(|c| c.to_vec()).collect();
        let c = if self.his { 0 } else { judge(&v, self.host.as_deref(), &[], false, now).map_or_else(|e| e, |_| 0) };
        // SAFETY: vedi sopra.
        unsafe { *self.seen.get() = (v, c); }
        if c == 0 { Ok(ServerCertVerified::assertion()) } else { Err(rustls::Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure)) }
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> { rustls::crypto::verify_tls12_signature(m, c, d, &provider().signature_verification_algorithms) }
    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> { rustls::crypto::verify_tls13_signature(m, c, d, &provider().signature_verification_algorithms) }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> { provider().signature_verification_algorithms.supported_schemes() }
}
#[derive(Debug)]
struct Clock;
impl rustls::time_provider::TimeProvider for Clock { fn current_time(&self) -> Option<UnixTime> { Some(now()) } }

/// Una connessione. I byte li portano due funzioni del programma: `-9803` vuol dire «adesso no, riprova».
type Io = extern "C" fn(usize, *mut u8, *mut usize) -> i32;
pub struct Ssl {
    conn: Option<UnbufferedClientConnection>, io: Option<(Io, Io)>, who: usize, host: Option<String>, his: bool, told: bool, min: i32, max: i32, alpn: Vec<Vec<u8>>, server: bool,
    check: Option<Arc<Check>>, inc: Vec<u8>, out: Vec<u8>, plain: Vec<u8>, at: usize,
    /// 0 ferma, 1 stretta di mano, 2 aperta, 3 chiusa, 4 rotta.
    state: u32,
}
const BLOCK: i32 = -9803;
impl Ssl {
    fn start(&mut self) -> Result<(), i32> {
        let v: &[&rustls::SupportedProtocolVersion] = match (self.min > 8, (1..10).contains(&self.max)) { (true, true) => return Err(-9836), (true, _) => &[&rustls::version::TLS13], (_, true) => &[&rustls::version::TLS12], _ => &[&rustls::version::TLS13, &rustls::version::TLS12] };
        let check = Arc::new(Check { host: self.host.clone(), his: self.his, seen: UnsafeCell::new((Vec::new(), 0)) });
        let mut c = rustls::ClientConfig::builder_with_details(provider().clone(), Arc::new(Clock)).with_protocol_versions(v).map_err(|_| -9836)?.dangerous().with_custom_certificate_verifier(check.clone()).with_no_client_auth();
        c.alpn_protocols = self.alpn.clone();
        c.enable_sni = self.host.is_some();
        let name = ServerName::try_from(self.host.clone().unwrap_or("localhost".into())).map_err(|_| -50)?;
        self.conn = Some(UnbufferedClientConnection::new(Arc::new(c), name).map_err(|_| -9810)?);
        self.check = Some(check);
        Ok(())
    }
    /// Spedisce quello che è pronto.
    fn flush(&mut self) -> i32 {
        let Some((_, w)) = self.io else { return -50 };
        while !self.out.is_empty() {
            let mut n = self.out.len();
            let e = w(self.who, self.out.as_mut_ptr(), &mut n);
            self.out.drain(..n.min(self.out.len()));
            if e != 0 { return e; }
        }
        0
    }
    /// Chiede i byte che mancano alla fine del prossimo pezzo, e non uno di più: gli altri non sono nostri.
    fn pull(&mut self) -> i32 {
        let Some((r, _)) = self.io else { return -50 };
        let mut p = 0;
        let need = loop {
            let Some(h) = self.inc.get(p..p + 5) else { break p + 5 - self.inc.len() };
            let k = p + 5 + ((h[3] as usize) << 8 | h[4] as usize);
            if k > self.inc.len() { break k - self.inc.len(); }
            p = k;
        };
        let (had, mut n) = (self.inc.len(), need);
        self.inc.resize(had + need, 0);
        let e = r(self.who, self.inc[had..].as_mut_ptr(), &mut n);
        self.inc.truncate(had + n.min(need));
        if e == 0 && n < need { BLOCK } else { e }
    }
    /// Fa andare avanti la connessione coi byte che ci sono, e cifra `say`. Vero: si può scrivere e leggere.
    fn turn(&mut self, mut say: &[u8], bye: bool) -> Result<bool, i32> {
        let (mut bye, mut bad) = (bye, None);
        loop {
            let Ssl { conn: Some(conn), inc, out, plain, check, .. } = self else { return Err(-50) };
            let UnbufferedStatus { mut discard, state } = conn.process_tls_records(&mut inc[..]);
            let mut room = |f: &mut dyn FnMut(&mut [u8]) -> Result<usize, usize>| { let (at, mut n) = (out.len(), 1024); loop { out.resize(at + n, 0); match f(&mut out[at..]) { Ok(k) => { out.truncate(at + k); break; } Err(k) => n = k } } };
            let mut done = None;
            match state {
                // La prima volta resta da dire all'altro perché si chiude.
                Err(_) if bad.is_none() => { let c = check.as_ref().map_or(0, |c| unsafe { (*c.seen.get()).1 }); bad = Some(if c != 0 { on_wire(c) } else { -9810 }); }
                Err(_) => done = Some(Err(-9810)),
                Ok(ConnectionState::ReadTraffic(mut r)) => while let Some(x) = r.next_record() { match x { Ok(x) => { discard += x.discard; plain.extend_from_slice(x.payload); } Err(_) => { done = Some(Err(-9810)); break; } } },
                Ok(ConnectionState::EncodeTlsData(mut e)) => room(&mut |b| match e.encode(b) { Ok(n) => Ok(n), Err(EncodeError::InsufficientSize(s)) => Err(s.required_size), Err(_) => Ok(0) }),
                Ok(ConnectionState::TransmitTlsData(t)) => t.done(),
                Ok(ConnectionState::WriteTraffic(mut w)) => {
                    if !say.is_empty() {
                        let (now, later) = say.split_at(say.len().min(16384));
                        room(&mut |b| match w.encrypt(now, b) { Ok(n) => Ok(n), Err(EncryptError::InsufficientSize(s)) => Err(s.required_size), Err(_) => Ok(0) });
                        say = later;
                    } else if bye {
                        room(&mut |b| match w.queue_close_notify(b) { Ok(n) => Ok(n), Err(EncryptError::InsufficientSize(s)) => Err(s.required_size), Err(_) => Ok(0) });
                        bye = false;
                    } else { done = Some(Ok(true)); }
                }
                Ok(ConnectionState::PeerClosed | ConnectionState::Closed) => done = Some(Err(-9805)),
                Ok(_) => done = Some(Ok(false)),
            }
            inc.drain(..discard);
            if let Some(d) = done { return bad.map_or(d, Err); }
        }
    }
    fn broken(&mut self, e: i32) -> i32 { self.state = if matches!(e, -9805 | -9816) { 3 } else { 4 }; let _ = self.flush(); e }
}
/// I cifrari che `rustls` sa usare, coi numeri di TLS.
fn suites() -> Vec<u32> { provider().cipher_suites.iter().map(|s| u16::from(s.suite()) as u32).collect() }

c! {
    fn SSLCreateContext(_a: usize, side: i32, _kind: i32) -> Ref {
        made(Body::Sec(Thing::Ssl(Box::new(Ssl { conn: None, io: None, who: 0, host: None, his: false, told: false, min: 0, max: 0, alpn: Vec::new(), server: side == 0, check: None, inc: Vec::new(), out: Vec::new(), plain: Vec::new(), at: 0, state: 0 }))))
    }
    fn SSLNewContext(server: bool, o: *mut Ref) -> i32 { *o = SSLCreateContext(0, !server as i32, 0); 0 }
    fn SSLDisposeContext(s: Ref) -> i32 { cf::CFRelease(s); 0 }
    fn SSLSetIOFuncs(s: Ref, r: usize, w: usize) -> i32 { let Some(s) = ssl(s) else { return -50 }; if r == 0 || w == 0 { return -50; } s.io = Some((core::mem::transmute::<usize, Io>(arm::to(r)), core::mem::transmute::<usize, Io>(arm::to(w)))); 0 }
    fn SSLSetConnection(s: Ref, c: usize) -> i32 { ssl(s).map_or(-50, |s| { s.who = c; 0 }) }
    fn SSLGetConnection(s: Ref, o: *mut usize) -> i32 { ssl(s).map_or(-50, |s| { *o = s.who; 0 }) }
    fn SSLSetPeerDomainName(s: Ref, p: *const u8, n: usize) -> i32 { let Some(s) = ssl(s) else { return -50 }; let t = String::from_utf8_lossy(core::slice::from_raw_parts(p, if p.is_null() { 0 } else { n })).trim_end_matches(['\0', '.']).to_string(); s.host = Some(t).filter(|t| !t.is_empty()); 0 }
    /// 0: il certificato lo controlla il programma.
    fn SSLSetSessionOption(s: Ref, o: i32, on: bool) -> i32 { let Some(s) = ssl(s) else { return -50 }; if o == 0 { s.his = on; } 0 }
    fn SSLSetProtocolVersionMin(s: Ref, v: i32) -> i32 { ssl(s).map_or(-50, |s| { s.min = v; 0 }) }
    fn SSLSetProtocolVersionMax(s: Ref, v: i32) -> i32 { ssl(s).map_or(-50, |s| { if v < 8 { return -9830; } s.max = v; 0 }) }
    fn SSLSetProtocolVersionEnabled(_s: Ref, _v: i32, _on: bool) -> i32 { 0 }
    fn SSLSetEnabledCiphers(_s: Ref, _c: usize, _n: usize) -> i32 { 0 }
    fn SSLSetDiffieHellmanParams(_s: Ref, _p: usize, _n: usize) -> i32 { 0 }
    fn SSLSetPeerID(_s: Ref, _p: usize, _n: usize) -> i32 { 0 }
    fn SSLSetClientSideAuthenticate(_s: Ref, _h: i32) -> i32 { 0 }
    /// Presentarsi con un certificato proprio non si può ancora.
    fn SSLSetCertificate(_s: Ref, c: Ref) -> i32 { if each(c).is_empty() { 0 } else { -4 } }
    fn SSLGetNumberSupportedCiphers(_s: Ref, n: *mut usize) -> i32 { *n = suites().len(); 0 }
    fn SSLGetSupportedCiphers(_s: Ref, o: *mut u32, n: *mut usize) -> i32 { let v = suites(); if *n < v.len() { return -9809; } core::ptr::copy_nonoverlapping(v.as_ptr(), o, v.len()); *n = v.len(); 0 }
    fn SSLSetALPNProtocols(s: Ref, l: Ref) -> i32 { let Some(s) = ssl(s) else { return -50 }; s.alpn = each(l).into_iter().map(|t| string(t).into_bytes()).collect(); 0 }
    fn SSLCopyALPNProtocols(s: Ref, o: *mut Ref) -> i32 { let p = ssl(s).and_then(|s| s.conn.as_ref()?.alpn_protocol()); *o = p.map_or(0, |p| all([new(&String::from_utf8_lossy(p))].into_iter())); if p.is_some() { 0 } else { -50 } }
    fn SSLGetSessionState(s: Ref, o: *mut u32) -> i32 { ssl(s).map_or(-50, |s| { *o = s.state; 0 }) }
    fn SSLGetNegotiatedCipher(s: Ref, o: *mut u32) -> i32 { *o = ssl(s).and_then(|s| Some(u16::from(s.conn.as_ref()?.negotiated_cipher_suite()?.suite()) as u32)).unwrap_or(0); 0 }
    /// SecureTransport si ferma a TLS 1.2: chi non ha nominato 1.3 non conosce il suo numero, e gli si dice 1.2.
    fn SSLGetNegotiatedProtocolVersion(s: Ref, o: *mut i32) -> i32 { *o = match ssl(s).and_then(|s| s.conn.as_ref()?.protocol_version()) { Some(rustls::ProtocolVersion::TLSv1_3) if ssl(s).is_some_and(|s| s.max.max(s.min) > 8) => 10, Some(_) => 8, None => 0 }; 0 }
    fn SSLCopyPeerTrust(s: Ref, o: *mut Ref) -> i32 {
        *o = 0;
        let Some(s) = ssl(s) else { return -50 };
        let v = s.check.as_ref().map_or(Vec::new(), |c| (*c.seen.get()).0.clone());
        if !v.is_empty() { *o = made(Body::Sec(Thing::Trust(Trust::new(v, s.host.clone())))); }
        0
    }
    fn SSLHandshake(r: Ref) -> i32 {
        let Some(s) = ssl(r) else { return -50 };
        if s.server { return -4; }
        match s.state { 0 => { if let Err(e) = s.start() { return e; } s.state = 1; } 2 => return 0, 3 | 4 => return -9806, _ => {} }
        loop {
            let e = s.flush();
            if e != 0 { return if e == BLOCK { e } else { s.broken(e) }; }
            let ready = match s.turn(&[], false) { Ok(b) => b, Err(e) => return s.broken(e) };
            if !s.out.is_empty() { continue; }
            if ready {
                // Il programma vuole guardare il certificato prima di dire qualunque cosa: richiama lui.
                if s.his && !s.told { s.told = true; return -9841; }
                s.state = 2;
                return 0;
            }
            let e = s.pull();
            if e != 0 { return if e == BLOCK { e } else { s.broken(e) }; }
        }
    }
    fn SSLRead(r: Ref, b: *mut u8, n: usize, got: *mut usize) -> i32 {
        *got = 0;
        let Some(s) = ssl(r) else { return -50 };
        if s.state < 2 { return -9806; }
        loop {
            if s.at < s.plain.len() {
                let k = n.min(s.plain.len() - s.at);
                core::ptr::copy_nonoverlapping(s.plain.as_ptr().add(s.at), b, k);
                (s.at, *got) = (s.at + k, k);
                if s.at == s.plain.len() { s.plain.clear(); s.at = 0; }
                return 0;
            }
            if n == 0 { return 0; }
            match s.state { 3 => return -9805, 4 => return -9806, _ => {} }
            let e = match s.turn(&[], false) { Err(e) => e, Ok(_) if !s.plain.is_empty() => 0, Ok(_) => s.pull() };
            if e == BLOCK { let _ = s.flush(); return e; }
            if e != 0 { s.broken(e); if s.plain.is_empty() { return e; } }
        }
    }
    /// Se torna `-9803` i byte sono presi e aspettano di partire: si richiama con niente da scrivere.
    fn SSLWrite(r: Ref, b: *const u8, n: usize, did: *mut usize) -> i32 {
        *did = 0;
        let Some(s) = ssl(r) else { return -50 };
        if s.state != 2 { return if s.state == 3 { -9805 } else { -9806 }; }
        let e = s.flush();
        if e != 0 { return if e == BLOCK { e } else { s.broken(e) }; }
        if n == 0 { return 0; }
        if let Err(e) = s.turn(core::slice::from_raw_parts(b, n), false) { return s.broken(e); }
        match s.flush() { 0 => { *did = n; 0 } BLOCK => BLOCK, e => s.broken(e) }
    }
    fn SSLClose(r: Ref) -> i32 { let Some(s) = ssl(r) else { return -50 }; if s.state == 2 { let _ = s.turn(&[], true); s.state = 3; } let _ = s.flush(); 0 }
    fn SSLGetBufferedReadSize(s: Ref, o: *mut usize) -> i32 { ssl(s).map_or(-50, |s| { *o = s.plain.len() - s.at; 0 }) }
}

/// Le sole cose che `getrandom` chiede alla libc: la chiamata di sistema dei numeri a caso e il suo errore, senza parole.
#[no_mangle]
instead!(syscall, 8 + 1, syscall);
unsafe extern "C" fn syscall(n: usize, a: usize, b: usize, c: usize) -> isize { let r = raw!(n, a, b, c); if r < 0 { ERR = -r as i32; -1 } else { r as isize } }
static mut ERR: i32 = 0;
#[no_mangle]
extern "C" fn __errno_location() -> *mut i32 { &raw mut ERR }
#[no_mangle]
extern "C" fn __xpg_strerror_r(_e: i32, _b: *mut u8, _n: usize) -> i32 { 22 }
