//! Crittografia dell'abbinamento LE (Core spec 5.x, vol. 3 parte H, 2.2): Secure Connections (P-256 e
//! AES-CMAC) e il vecchio modo. Qui i valori sono scritti dal byte più alto, come nella specifica; in aria
//! vanno al contrario (`rev`).
use aes::cipher::{generic_array::GenericArray, BlockEncrypt, KeyInit};
use aes::Aes128;
use cmac::{Cmac, Mac};
use p256::elliptic_curve::sec1::{FromEncodedPoint, ToEncodedPoint};
use p256::elliptic_curve::PrimeField;
use p256::{AffinePoint, EncodedPoint, ProjectivePoint, Scalar};

pub fn rev<const N: usize>(mut a: [u8; N]) -> [u8; N] {
    a.reverse();
    a
}

/// AES-128 su un blocco.
fn e(k: &[u8; 16], b: [u8; 16]) -> [u8; 16] {
    let mut b = GenericArray::from(b);
    Aes128::new(k.into()).encrypt_block(&mut b);
    b.into()
}

fn mac(k: &[u8; 16], parts: &[&[u8]]) -> [u8; 16] {
    let mut m = <Cmac<Aes128> as Mac>::new(k.into());
    parts.iter().for_each(|p| m.update(p));
    m.finalize().into_bytes().into()
}

/// Impegno su un numero casuale: `u` e `v` le chiavi pubbliche (x), `z` 0 o un bit del codice (0x80, 0x81).
pub fn f4(u: &[u8; 32], v: &[u8; 32], x: &[u8; 16], z: u8) -> [u8; 16] {
    mac(x, &[u, v, &[z]])
}

/// Dal segreto comune: chiave di controllo e chiave del collegamento (LTK). `a1`, `a2`: tipo e indirizzo.
pub fn f5(w: &[u8; 32], n1: &[u8; 16], n2: &[u8; 16], a1: &[u8; 7], a2: &[u8; 7]) -> ([u8; 16], [u8; 16]) {
    const SALT: [u8; 16] = [0x6C, 0x88, 0x83, 0x91, 0xAA, 0xF5, 0xA5, 0x38, 0x60, 0x37, 0x0B, 0xDB, 0x5A, 0x60, 0x83, 0xBE];
    let t = mac(&SALT, &[w]);
    let k = |i: u8| mac(&t, &[&[i], b"btle", n1, n2, a1, a2, &[1, 0]]);
    (k(0), k(1))
}

/// Controllo finale: `io` = richieste, dati fuori banda, capacità.
pub fn f6(w: &[u8; 16], n1: &[u8; 16], n2: &[u8; 16], r: &[u8; 16], io: &[u8; 3], a1: &[u8; 7], a2: &[u8; 7]) -> [u8; 16] {
    mac(w, &[n1, n2, r, io, a1, a2])
}

/// Il numero di sei cifre da confrontare sui due schermi.
pub fn g2(u: &[u8; 32], v: &[u8; 32], x: &[u8; 16], y: &[u8; 16]) -> u32 {
    let m = mac(x, &[u, v, y]);
    u32::from_be_bytes([m[12], m[13], m[14], m[15]]) % 1_000_000
}

/// Un indirizzo che cambia è di chi ha la chiave `irk`: i suoi tre byte bassi dai tre alti.
pub fn ah(irk: &[u8; 16], prand: [u8; 3]) -> [u8; 3] {
    let mut b = [0; 16];
    b[13..].copy_from_slice(&prand);
    let r = e(irk, b);
    [r[13], r[14], r[15]]
}

/// Modo vecchio, conferma: `preq` e `pres` richiesta e risposta; `i` e `r` tipo e indirizzo dei due.
pub fn c1(k: &[u8; 16], x: &[u8; 16], preq: &[u8; 7], pres: &[u8; 7], i: &[u8; 7], r: &[u8; 7]) -> [u8; 16] {
    let (mut p1, mut p2) = ([0; 16], [0; 16]);
    p1[..7].copy_from_slice(pres);
    p1[7..14].copy_from_slice(preq);
    (p1[14], p1[15]) = (r[0], i[0]);
    p2[4..10].copy_from_slice(&i[1..]);
    p2[10..].copy_from_slice(&r[1..]);
    let xor = |a: [u8; 16], b: &[u8; 16]| core::array::from_fn(|k| a[k] ^ b[k]);
    e(k, xor(e(k, xor(*x, &p1)), &p2))
}

/// Modo vecchio, chiave del primo collegamento: `r1` di chi risponde, `r2` di chi comincia.
pub fn s1(k: &[u8; 16], r1: &[u8; 16], r2: &[u8; 16]) -> [u8; 16] {
    let mut b = [0; 16];
    b[..8].copy_from_slice(&r1[8..]);
    b[8..].copy_from_slice(&r2[8..]);
    e(k, b)
}

/// Chiavi P-256 di un abbinamento solo.
pub struct Pair {
    secret: Scalar,
    /// Chiave pubblica: x e y.
    pub x: [u8; 32],
    pub y: [u8; 32],
}

impl Pair {
    /// `None` se `secret` non è uno scalare buono (quasi mai): se ne prova un altro.
    pub fn new(secret: [u8; 32]) -> Option<Pair> {
        let secret = Option::<Scalar>::from(Scalar::from_repr(secret.into())).filter(|s| *s != Scalar::ZERO)?;
        let p = (ProjectivePoint::GENERATOR * secret).to_affine().to_encoded_point(false);
        Some(Pair { secret, x: (*p.x()?).into(), y: (*p.y()?).into() })
    }

    /// Il segreto comune. `None` se la chiave dell'altro non sta sulla curva, o è la nostra rimandata indietro.
    pub fn shared(&self, x: &[u8; 32], y: &[u8; 32]) -> Option<[u8; 32]> {
        let p = EncodedPoint::from_affine_coordinates(x.into(), y.into(), false);
        let p = Option::<AffinePoint>::from(AffinePoint::from_encoded_point(&p)).filter(|_| *x != self.x)?;
        Some((*(ProjectivePoint::from(p) * self.secret).to_affine().to_encoded_point(false).x()?).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h<const N: usize>(s: &str) -> [u8; N] {
        let s: String = s.split_whitespace().collect();
        core::array::from_fn(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
    }

    /// Valori d'esempio della specifica (vol. 3 parte H, 2.2 e appendice D).
    #[test]
    fn valori_della_specifica() {
        let u = h("20b003d2f297be2c5e2c83a7e9f9a5b9eff49111acf4fddbcc0301480e359de6");
        let v = h("55188b3d32f6bb9a900afcfbeed4e72a59cb9ac2f19d7cfb6b4fdd49f47fc5fd");
        let (n1, n2) = (h("d5cb8454d177733effffb2ec712baeab"), h("a6e8e7cc25a75f6e216583f7ff3dc4cf"));
        let w = h("ec0234a357c8ad05341010a60a397d9b99796b13b4f866f1868d34f373bfa698");
        let (a1, a2) = (h("0056123737bfce"), h("00a713702dcfc1"));
        assert_eq!(f4(&u, &v, &n1, 0), h("f2c916f107a9bd1cf1eda1bea974872d"));
        let (k, ltk) = f5(&w, &n1, &n2, &a1, &a2);
        assert_eq!((k, ltk), (h("2965f176a1084a02fd3f6a20ce636e20"), h("6986791169d7cd23980522b594750a38")));
        assert_eq!(f6(&k, &n1, &n2, &h("12a3343bb453bb5408da42d20c2d0fc8"), &h("010102"), &a1, &a2), h("e3c473989cd0e8c5d26c0b09da958f61"));
        assert_eq!(g2(&u, &v, &n1, &n2), 0x2f9ed5ba % 1_000_000);
        assert_eq!(ah(&w[..16].try_into().unwrap(), h("708194")), h::<3>("0dfbaa"));
        let c = c1(&[0; 16], &h("5783D52156AD6F0E6388274EC6702EE0"), &h("07071000000101"), &h("05000800000302"), &h("01A1A2A3A4A5A6"), &h("00B1B2B3B4B5B6"));
        assert_eq!(c, h("1e1e3fef878988ead2a74dc5bef13b86"));
        assert_eq!(s1(&[0; 16], &h("000F0E0D0C0B0A091122334455667788"), &h("010203040506070899AABBCCDDEEFF00")), h("9a1fe1f0e8b0f49b5b4216ae796da062"));
    }

    #[test]
    fn segreto_comune() {
        let (a, b) = (Pair::new([7; 32]).unwrap(), Pair::new([9; 32]).unwrap());
        assert!(a.shared(&b.x, &b.y).is_some() && a.shared(&b.x, &b.y) == b.shared(&a.x, &a.y));
        // La nostra chiave rimandata indietro, e un punto fuori dalla curva.
        assert!(a.shared(&a.x, &a.y).is_none() && a.shared(&b.x, &b.x).is_none());
        assert!(Pair::new([0; 32]).is_none() && Pair::new([0xFF; 32]).is_none());
    }
}
