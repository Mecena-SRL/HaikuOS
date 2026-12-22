//! Release: manifest con build, SHA-256 dell'immagine e firma Ed25519, da allegare alla
//! GitHub Release. Formato letto da `updfetch` (`parse_manifest`, `signed_message`).
//! Il seme della chiave di rilascio vive solo sulla macchina che firma: mai nel repo.
use crate::pkg;
use ed25519_compact::{KeyPair, Seed};

/// Manifest firmato. `seed` = 32 byte della chiave segreta.
pub fn manifest(build: u32, image: &[u8], seed: &[u8; 32]) -> String {
    let sha = pkg::sha256_hex(image);
    let kp = KeyPair::from_seed(Seed::new(*seed));
    // Stesso testo di `updfetch::signed_message`.
    let msg = format!("haiku-update v1\nbuild = {build}\nsha256 = {sha}\n");
    format!("build = {build}\nsha256 = {sha}\nsig = {}\n", hex(&kp.sk.sign(msg, None)[..]))
}

/// Firma del volume sigillato del sistema (`updfetch::verify_system`): build in 4 byte, poi Ed25519.
pub fn seal(build: u32, digest: &[u8; 32], seed: &[u8; 32]) -> Vec<u8> {
    let kp = KeyPair::from_seed(Seed::new(*seed));
    // Stesso testo di `updfetch::system_message`.
    let msg = format!("haiku-system v1\nbuild = {build}\nblake3 = {}\n", hex(digest));
    [&build.to_le_bytes()[..], &kp.sk.sign(msg, None)[..]].concat()
}

/// Chiave pubblica (esadecimale) del seme: va in `HAIKU_RELEASE_PUBKEY` alla build del sistema.
pub fn public_key(seed: &[u8; 32]) -> String {
    hex(&KeyPair::from_seed(Seed::new(*seed)).pk[..])
}

/// Seme da 64 cifre esadecimali.
pub fn parse_seed(s: &str) -> Result<[u8; 32], String> {
    let s = s.trim();
    let mut out = [0u8; 32];
    if s.len() != 64 {
        return Err("seme: servono 64 cifre esadecimali".into());
    }
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).map_err(|_| "seme: cifra non valida")?;
    }
    // Il seme di prova è pubblico: solo con HAIKU_TEST_SIGN=1 (prove di rete in QEMU).
    if out == [7; 32] && std::env::var_os("HAIKU_TEST_SIGN").is_none() {
        return Err("seme: è quello di prova (HAIKU_TEST_SIGN=1 solo per le prove)".into());
    }
    Ok(out)
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_firmato_verificabile() {
        let seed = [7u8; 32];
        let m = manifest(7, b"abc", &seed);
        assert!(m.starts_with("build = 7\nsha256 = ba7816bf"));
        let sig = m.lines().find_map(|l| l.strip_prefix("sig = ")).unwrap();
        assert_eq!(sig.len(), 128);
        let kp = KeyPair::from_seed(Seed::new(seed));
        let msg = format!("haiku-update v1\nbuild = 7\nsha256 = {}\n", pkg::sha256_hex(b"abc"));
        let mut s = [0u8; 64];
        for i in 0..64 {
            s[i] = u8::from_str_radix(&sig[2 * i..2 * i + 2], 16).unwrap();
        }
        assert!(kp.pk.verify(msg, &ed25519_compact::Signature::new(s)).is_ok());
        assert_eq!(public_key(&seed), hex(&kp.pk[..]));
    }

    #[test]
    fn sigillo_firmato() {
        let s = seal(9, &[0xAB; 32], &[7; 32]);
        assert_eq!((s.len(), &s[..4]), (68, &[9, 0, 0, 0][..]));
        let msg = format!("haiku-system v1\nbuild = 9\nblake3 = {}\n", "ab".repeat(32));
        let kp = KeyPair::from_seed(Seed::new([7; 32]));
        assert!(kp.pk.verify(msg, &ed25519_compact::Signature::from_slice(&s[4..]).unwrap()).is_ok());
    }

    #[test]
    fn seme_valido_e_no() {
        assert_eq!(parse_seed(&"08".repeat(32)).unwrap(), [8u8; 32]);
        assert!(parse_seed(&"07".repeat(32)).is_err());
        assert!(parse_seed("07").is_err());
        assert!(parse_seed(&"zz".repeat(32)).is_err());
    }
}
