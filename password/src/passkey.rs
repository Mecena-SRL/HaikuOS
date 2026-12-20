//! Passkey (WebAuthn livello 3, ES256): la voce tiene chiave privata P-256, id della credenziale, sito
//! (rpId) e id dell'utente. `register` dà l'oggetto di attestazione «none» per la creazione, `sign`
//! la firma per l'accesso. Contatore sempre 0 e bit di copia (BE/BS) accesi: la passkey viaggia tra
//! i dispositivi come le altre voci, come fanno Apple, Google e 1Password.
use crate::check::same_site;
use crate::vault::{Field, Item, Kind};
use crate::Rand;
use alloc::string::String;
use alloc::vec::Vec;
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use sha2::{Digest, Sha256};

/// Identità dell'autenticatore (AAGUID), 16 byte.
pub const AAGUID: [u8; 16] = *b"HaikuOS-Password";

/// Nuova passkey per `rp_id` (il sito) e l'utente che il sito propone.
pub fn create(rp_id: &str, user: &str, handle: &[u8], now: u64, r: Rand) -> Item {
    let mut k = [0u8; 32];
    while SigningKey::from_slice(&k).is_err() {
        r(&mut k);
    }
    let mut id = [0u8; 16];
    r(&mut id);
    let f = |f, v: &[u8]| (f, v.to_vec());
    let it = Item {
        kind: Kind::Passkey,
        id,
        when: now,
        fields: alloc::vec![f(Field::Title, rp_id.as_bytes()), f(Field::Site, rp_id.as_bytes()), f(Field::User, user.as_bytes()), f(Field::Handle, handle), f(Field::Secret, &k), f(Field::CredId, &id)],
    };
    zeroize::Zeroize::zeroize(&mut k);
    it
}

/// Le passkey utilizzabili dalla pagina `host` (rpId uguale o dominio padre, regola di WebAuthn).
pub fn for_host<'a>(items: &'a [Item], host: &'a str) -> impl Iterator<Item = &'a Item> {
    items.iter().filter(move |i| i.kind == Kind::Passkey && i.get(Field::Site).and_then(|s| core::str::from_utf8(s).ok()).is_some_and(|s| same_site(s, host)))
}

fn key(i: &Item) -> Option<SigningKey> {
    SigningKey::from_slice(i.get(Field::Secret)?).ok()
}

/// Chiave pubblica COSE (EC2, P-256, ES256).
pub fn cose(i: &Item) -> Option<Vec<u8>> {
    let p = key(i)?.verifying_key().to_encoded_point(false);
    let mut v = alloc::vec![0xa5, 0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21, 0x58, 0x20];
    v.extend_from_slice(p.x()?);
    v.extend_from_slice(&[0x22, 0x58, 0x20]);
    v.extend_from_slice(p.y()?);
    Some(v)
}

/// authenticatorData: hash del sito, flag UP+UV+BE+BS (+AT alla creazione), contatore 0.
fn auth_data(i: &Item, attested: bool) -> Option<Vec<u8>> {
    let mut v = Sha256::digest(i.get(Field::Site)?).to_vec();
    v.push(0x1d | if attested { 0x40 } else { 0 });
    v.extend_from_slice(&[0; 4]);
    if attested {
        let id = i.get(Field::CredId)?;
        v.extend_from_slice(&AAGUID);
        v.extend_from_slice(&(id.len() as u16).to_be_bytes());
        v.extend_from_slice(id);
        v.extend(cose(i)?);
    }
    Some(v)
}

/// Oggetto di attestazione CBOR `{fmt: "none", attStmt: {}, authData}` per `navigator.credentials.create`.
pub fn register(i: &Item) -> Option<Vec<u8>> {
    let a = auth_data(i, true)?;
    let mut v = b"\xa3\x63fmt\x64none\x67attStmt\xa0\x68authData".to_vec();
    match a.len() {
        n if n < 24 => v.push(0x40 | n as u8),
        n if n < 256 => v.extend_from_slice(&[0x58, n as u8]),
        n => v.extend_from_slice(&[0x59, (n >> 8) as u8, n as u8]),
    }
    v.extend(a);
    Some(v)
}

/// Risposta a `navigator.credentials.get`.
pub struct Assertion {
    pub cred: Vec<u8>,
    pub auth: Vec<u8>,
    /// Firma ECDSA in DER su authData ‖ SHA-256(clientDataJSON).
    pub sig: Vec<u8>,
    pub handle: Vec<u8>,
}

pub fn sign(i: &Item, client_data: &[u8]) -> Option<Assertion> {
    let auth = auth_data(i, false)?;
    let mut m = auth.clone();
    m.extend_from_slice(&Sha256::digest(client_data));
    let s: Signature = key(i)?.sign(&m);
    Some(Assertion { cred: i.get(Field::CredId)?.to_vec(), auth, sig: s.to_der().as_bytes().to_vec(), handle: i.get(Field::Handle).unwrap_or_default().to_vec() })
}

/// clientDataJSON che il browser firma: tipo (`create`/`get`), sfida del sito, origine della pagina.
pub fn client_data(create: bool, challenge: &[u8], origin: &str) -> String {
    let t = if create { "create" } else { "get" };
    alloc::format!("{{\"type\":\"webauthn.{t}\",\"challenge\":\"{}\",\"origin\":\"{origin}\",\"crossOrigin\":false}}", b64url(challenge))
}

/// Base64url senza `=` (WebAuthn).
pub fn b64url(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut s = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..=c.len() {
            s.push(A[(n >> (18 - 6 * k) & 63) as usize] as char);
        }
    }
    s
}
