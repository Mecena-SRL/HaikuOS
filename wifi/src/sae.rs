//! WPA3-Personal: SAE (IEEE 802.11-2020 §12.4), gruppo 19 (curva P-256), lato client e AP.
//! Due modi per ricavare il punto della password (PWE):
//! - hash-to-element (H2E, §12.4.4.2.3): `pt` una volta per rete, poi `pwe_h2e` per ogni AP; a tempo
//!   costante per costruzione, obbligatorio a 6 GHz, preferito.
//! - hunting-and-pecking (§12.4.4.2.2): `pwe_hnp`, per le reti vecchie; giri fissi (40) contro
//!   gli attacchi a tempo (Dragonblood). L'uniformità dei tempi di P-256 RustCrypto è **da verificare**.
//!
//! Il risultato è la PMK per il 4-way handshake (AKM 8, vedi `wpa`).
use hmac::{Hmac, Mac};
use p256::elliptic_curve::bigint::{Encoding, U256};
use p256::elliptic_curve::generic_array::GenericArray;
use p256::elliptic_curve::hash2curve::{FromOkm, MapToCurve};
use p256::elliptic_curve::ops::Reduce;
use p256::elliptic_curve::point::{AffineCoordinates, DecompressPoint};
use p256::elliptic_curve::sec1::{FromEncodedPoint, ToEncodedPoint};
use p256::elliptic_curve::subtle::{Choice, ConditionallySelectable, ConstantTimeEq};
use p256::elliptic_curve::{Field, PrimeField};
use p256::{AffinePoint, EncodedPoint, FieldElement, ProjectivePoint, Scalar};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

pub const GROUP: u16 = 19;
/// Gruppo (2) + scalare (32) + elemento (64).
pub const COMMIT_LEN: usize = 98;
/// Contatore (2) + conferma (32).
pub const CONFIRM_LEN: usize = 34;
/// Stato nel frame di autenticazione quando si usa H2E.
pub const STATUS_H2E: u16 = 126;
pub const STATUS_ANTI_CLOGGING: u16 = 76;
pub const STATUS_GROUP_UNSUPPORTED: u16 = 77;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaeError {
    Malformed,
    /// Gruppo diverso da 19.
    Group,
    /// Scalare o elemento non validi, o copia del nostro (riflessione).
    Invalid,
    /// Conferma sbagliata: password diversa o messaggio alterato.
    Confirm,
    State,
}

fn hmac256(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut m = <HmacSha256 as Mac>::new_from_slice(key).expect("HMAC accetta ogni chiave");
    for p in parts {
        m.update(p);
    }
    m.finalize().into_bytes().into()
}

/// KDF-Hash-Length di 802.11 (§12.7.1.6.2) con SHA-256: `out.len()` byte.
pub fn kdf_sha256(key: &[u8], label: &[u8], ctx: &[u8], out: &mut [u8]) {
    let bits = (out.len() as u16 * 8).to_le_bytes();
    for (i, chunk) in out.chunks_mut(32).enumerate() {
        let h = hmac256(key, &[&(i as u16 + 1).to_le_bytes(), label, ctx, &bits]);
        chunk.copy_from_slice(&h[..chunk.len()]);
    }
}

/// MAX(a, b) || MIN(a, b).
fn max_min(a: [u8; 6], b: [u8; 6]) -> [u8; 12] {
    let (hi, lo) = if a > b { (a, b) } else { (b, a) };
    let mut k = [0u8; 12];
    k[..6].copy_from_slice(&hi);
    k[6..].copy_from_slice(&lo);
    k
}

/// Elemento della password per H2E: dipende solo da rete, password e identificativo.
#[derive(Clone, Copy, Debug)]
pub struct Pt(ProjectivePoint);

pub fn pt(ssid: &[u8], password: &[u8], id: Option<&[u8]>) -> Pt {
    let seed = hmac256(ssid, &[password, id.unwrap_or(&[])]);
    let u = |info: &[u8]| {
        // HKDF-Expand per 48 byte: T1 || T2[..16].
        let t1 = hmac256(&seed, &[info, &[1]]);
        let t2 = hmac256(&seed, &[&t1, info, &[2]]);
        let mut okm = GenericArray::default();
        okm[..32].copy_from_slice(&t1);
        okm[32..].copy_from_slice(&t2[..16]);
        FieldElement::from_okm(&okm).map_to_curve()
    };
    Pt(u(b"SAE Hash to Element u1 P1") + u(b"SAE Hash to Element u2 P2"))
}

/// PWE da PT e dagli indirizzi dei due lati.
pub fn pwe_h2e(pt: &Pt, a: [u8; 6], b: [u8; 6]) -> AffinePoint {
    let h = U256::from_be_bytes(hmac256(&[0; 32], &[&max_min(a, b)]));
    // val = h mod (q - 1) + 1; h < 2^256 < 2(q - 1), quindi basta una sottrazione.
    let q1 = U256::from_be_hex("ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632550");
    let (d, borrow) = h.sbb(&q1, p256::elliptic_curve::bigint::Limb::ZERO);
    let v = U256::conditional_select(&d, &h, Choice::from((borrow.0 & 1) as u8)).wrapping_add(&U256::ONE);
    let val = Option::<Scalar>::from(Scalar::from_repr(v.to_be_bytes().into())).expect("v < q");
    (pt.0 * val).to_affine()
}

/// PWE con hunting-and-pecking (reti senza H2E).
pub fn pwe_hnp(password: &[u8], a: [u8; 6], b: [u8; 6]) -> Option<AffinePoint> {
    let key = max_min(a, b);
    let p = U256::from_be_hex("ffffffff00000001000000000000000000000000ffffffffffffffffffffffff").to_be_bytes();
    let mut found = Choice::from(0);
    let mut x = [0u8; 32];
    let mut odd = Choice::from(0);
    // Sempre 40 giri, qualunque sia quello buono.
    for counter in 1..=40u8 {
        let seed = hmac256(&key, &[password, &[counter]]);
        let mut value = [0u8; 32];
        kdf_sha256(&seed, b"SAE Hunting and Pecking", &p, &mut value);
        // `decompress` riesce solo se value < p e value^3 + a*value + b è un quadrato.
        let ok = AffinePoint::decompress(&value.into(), Choice::from(0)).is_some() & !found;
        for (d, s) in x.iter_mut().zip(value) {
            d.conditional_assign(&s, ok);
        }
        odd.conditional_assign(&Choice::from(seed[31] & 1), ok);
        found |= ok;
    }
    Option::from(AffinePoint::decompress(&x.into(), odd)).filter(|_| bool::from(found))
}

fn point_bytes(p: &AffinePoint) -> [u8; 64] {
    let e = p.to_encoded_point(false);
    let mut out = [0u8; 64];
    out.copy_from_slice(&e.as_bytes()[1..]);
    out
}

fn point_from(b: &[u8]) -> Option<AffinePoint> {
    let e = EncodedPoint::from_untagged_bytes(GenericArray::from_slice(b));
    Option::from(AffinePoint::from_encoded_point(&e))
}

/// Uno scalare in (1, q) da 32 byte casuali (riduzione mod q; lo scarto è trascurabile).
fn scalar_in_range(b: [u8; 32]) -> Option<Scalar> {
    let s = <Scalar as Reduce<U256>>::reduce_bytes(&b.into());
    (!bool::from(s.is_zero()) && s != Scalar::ONE).then_some(s)
}

/// Uno scambio SAE (client o AP: il protocollo è simmetrico).
pub struct Sae {
    pwe: AffinePoint,
    rand: Scalar,
    scalar: Scalar,
    element: AffinePoint,
    own: [u8; 6],
    peer: [u8; 6],
    h2e: bool,
    peer_commit: Option<(Scalar, AffinePoint)>,
    kck: [u8; 32],
    pmk: [u8; 32],
    pmkid: [u8; 16],
    send_confirm: u16,
}

impl Sae {
    /// `rand` e `mask`: 32 byte casuali ciascuno dal generatore del sistema.
    pub fn new(pwe: AffinePoint, own: [u8; 6], peer: [u8; 6], h2e: bool, rand: [u8; 32], mask: [u8; 32]) -> Option<Sae> {
        let rand = scalar_in_range(rand)?;
        let mask = scalar_in_range(mask)?;
        let scalar = rand + mask;
        if scalar == Scalar::ZERO || scalar == Scalar::ONE {
            return None;
        }
        let element = (-(ProjectivePoint::from(pwe) * mask)).to_affine();
        Some(Sae { pwe, rand, scalar, element, own, peer, h2e, peer_commit: None, kck: [0; 32], pmk: [0; 32], pmkid: [0; 16], send_confirm: 0 })
    }

    /// Corpo del commit: gruppo, scalare, elemento (più l'eventuale gettone anti-intasamento
    /// che l'AP ha chiesto, subito dopo il gruppo).
    pub fn commit(&self, token: &[u8], out: &mut [u8]) -> Result<usize, SaeError> {
        let n = COMMIT_LEN + token.len();
        let o = out.get_mut(..n).ok_or(SaeError::Malformed)?;
        o[..2].copy_from_slice(&GROUP.to_le_bytes());
        o[2..2 + token.len()].copy_from_slice(token);
        let r = &mut o[2 + token.len()..];
        r[..32].copy_from_slice(&self.scalar.to_bytes());
        r[32..].copy_from_slice(&point_bytes(&self.element));
        Ok(n)
    }

    /// Commit del peer: controlla scalare ed elemento e ricava KCK, PMK, PMKID.
    /// Accetta elementi in coda (identificativo, gruppi rifiutati) e usa i gruppi rifiutati con H2E.
    pub fn process_commit(&mut self, m: &[u8]) -> Result<(), SaeError> {
        if m.len() < COMMIT_LEN {
            return Err(SaeError::Malformed);
        }
        if u16::from_le_bytes([m[0], m[1]]) != GROUP {
            return Err(SaeError::Group);
        }
        let s: [u8; 32] = m[2..34].try_into().unwrap();
        let ps = Option::<Scalar>::from(Scalar::from_repr(s.into())).ok_or(SaeError::Invalid)?;
        if ps == Scalar::ZERO || ps == Scalar::ONE {
            return Err(SaeError::Invalid);
        }
        // Punto sulla curva e non all'infinito (`from_encoded_point` lo verifica).
        let pe = point_from(&m[34..98]).ok_or(SaeError::Invalid)?;
        if ps == self.scalar && bool::from(pe.ct_eq(&self.element)) {
            return Err(SaeError::Invalid);
        }
        let k = ((ProjectivePoint::from(self.pwe) * ps + pe) * self.rand).to_affine();
        if bool::from(k.is_identity()) {
            return Err(SaeError::Invalid);
        }
        let mut salt = [0u8; 64];
        let mut sl = 32;
        if self.h2e {
            if let Some(r) = rejected_groups(&m[COMMIT_LEN..]) {
                if r.len() > salt.len() {
                    return Err(SaeError::Malformed);
                }
                salt[..r.len()].copy_from_slice(r);
                sl = r.len();
            }
        }
        let keyseed = hmac256(&salt[..sl], &[&k.x()]);
        let ctx = (self.scalar + ps).to_bytes();
        let mut keys = [0u8; 64];
        kdf_sha256(&keyseed, b"SAE KCK and PMK", &ctx, &mut keys);
        self.kck.copy_from_slice(&keys[..32]);
        self.pmk.copy_from_slice(&keys[32..]);
        self.pmkid.copy_from_slice(&ctx[..16]);
        self.peer_commit = Some((ps, pe));
        Ok(())
    }

    fn cn(&self, sc: u16, s1: &Scalar, e1: &AffinePoint, s2: &Scalar, e2: &AffinePoint) -> [u8; 32] {
        hmac256(&self.kck, &[&sc.to_le_bytes(), &s1.to_bytes(), &point_bytes(e1), &s2.to_bytes(), &point_bytes(e2)])
    }

    /// Corpo della conferma (contatore + verifica). Ogni chiamata incrementa il contatore.
    pub fn confirm(&mut self) -> Result<[u8; CONFIRM_LEN], SaeError> {
        let (ps, pe) = self.peer_commit.ok_or(SaeError::State)?;
        self.send_confirm = self.send_confirm.wrapping_add(1);
        let mut out = [0u8; CONFIRM_LEN];
        out[..2].copy_from_slice(&self.send_confirm.to_le_bytes());
        out[2..].copy_from_slice(&self.cn(self.send_confirm, &self.scalar, &self.element, &ps, &pe));
        Ok(out)
    }

    /// Verifica la conferma del peer; se è giusta la PMK è pronta.
    pub fn check_confirm(&self, m: &[u8]) -> Result<[u8; 32], SaeError> {
        let (ps, pe) = self.peer_commit.ok_or(SaeError::State)?;
        if m.len() < CONFIRM_LEN {
            return Err(SaeError::Malformed);
        }
        let sc = u16::from_le_bytes([m[0], m[1]]);
        let want = self.cn(sc, &ps, &pe, &self.scalar, &self.element);
        if !bool::from(want[..].ct_eq(&m[2..34])) {
            return Err(SaeError::Confirm);
        }
        Ok(self.pmk)
    }

    pub fn kck(&self) -> &[u8; 32] {
        &self.kck
    }
    /// PMK senza conferma del peer: solo per i vettori di prova.
    #[doc(hidden)]
    pub fn pmk_unchecked(&self) -> [u8; 32] {
        self.pmk
    }
    pub fn pmkid(&self) -> [u8; 16] {
        self.pmkid
    }
    pub fn own(&self) -> [u8; 6] {
        self.own
    }
    pub fn peer(&self) -> [u8; 6] {
        self.peer
    }
}

/// Elemento "gruppi rifiutati" (estensione 92) tra quelli in coda al commit.
fn rejected_groups(mut d: &[u8]) -> Option<&[u8]> {
    while d.len() >= 3 {
        let l = d[1] as usize;
        let v = d.get(2..2 + l)?;
        if d[0] == 255 && l >= 1 && v[0] == 92 {
            return Some(&v[1..]);
        }
        d = &d[2 + l..];
    }
    None
}

/// Frame di autenticazione SAE (corpo dopo l'intestazione MAC): algoritmo 3, sequenza, stato.
pub fn auth_body(seq: u16, status: u16, payload: &[u8], out: &mut [u8]) -> Option<usize> {
    let n = 6 + payload.len();
    let o = out.get_mut(..n)?;
    o[..2].copy_from_slice(&3u16.to_le_bytes());
    o[2..4].copy_from_slice(&seq.to_le_bytes());
    o[4..6].copy_from_slice(&status.to_le_bytes());
    o[6..].copy_from_slice(payload);
    Some(n)
}

/// Legge un frame di autenticazione SAE: (sequenza, stato, contenuto).
pub fn parse_auth(b: &[u8]) -> Option<(u16, u16, &[u8])> {
    if b.len() < 6 || u16::from_le_bytes([b[0], b[1]]) != 3 {
        return None;
    }
    Some((u16::from_le_bytes([b[2], b[3]]), u16::from_le_bytes([b[4], b[5]]), &b[6..]))
}

/// Elemento "identificativo della password" (estensione 33) da accodare al commit H2E.
pub fn password_id_element(id: &[u8], out: &mut [u8]) -> Option<usize> {
    if id.len() > 254 {
        return None;
    }
    let o = out.get_mut(..3 + id.len())?;
    o[0] = 255;
    o[1] = 1 + id.len() as u8;
    o[2] = 33;
    o[3..].copy_from_slice(id);
    Some(o.len())
}

#[cfg(test)]
mod tests {
    #[test]
    fn kdf_lunghezza() {
        let mut a = [0u8; 64];
        super::kdf_sha256(b"k", b"l", b"c", &mut a);
        let mut b = [0u8; 32];
        super::kdf_sha256(b"k", b"l", b"c", &mut b);
        // La lunghezza entra nel calcolo: i primi 32 byte differiscono.
        assert_ne!(a[..32], b);
    }
}
