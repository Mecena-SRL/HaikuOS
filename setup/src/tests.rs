use crate::config::*;
use crate::password::Hash;
use crate::wizard::{run_with, Console};
use std::string::String;
use std::vec::Vec;

const SALT: [u8; 16] = [7; 16];
const FAST: u32 = 64;

#[test]
fn hostname_rules() {
    assert!(check_hostname(b"haiku-01").is_ok());
    assert_eq!(check_hostname(b""), Err(Error::Empty));
    assert_eq!(check_hostname(b"-bad"), Err(Error::BadEdge));
    assert_eq!(check_hostname(b"Haiku"), Err(Error::BadChar));
    assert_eq!(check_hostname(&[b'a'; 64]), Err(Error::TooLong));
}

#[test]
fn username_rules() {
    assert!(check_username(b"ivan").is_ok());
    assert!(check_username(b"_svc").is_ok());
    assert_eq!(check_username(b"root"), Err(Error::Reserved));
    assert_eq!(check_username(b"1ivan"), Err(Error::BadChar));
    assert_eq!(check_username(b"Ivan"), Err(Error::BadChar));
}

#[test]
fn timezone_rules() {
    assert!(check_timezone(b"Europe/Rome").is_ok());
    assert_eq!(check_timezone(b"../etc"), Err(Error::BadChar));
    assert_eq!(check_timezone(b"/Rome"), Err(Error::BadChar));
}

#[test]
fn password_rules() {
    assert!(check_password(b"correct horse 9", b"ivan").is_ok());
    assert_eq!(
        check_password(b"short", b"ivan"),
        Err(Error::PasswordTooShort)
    );
    assert_eq!(
        check_password(b"ivanivanivan", b"ivanivanivan"),
        Err(Error::PasswordIsUsername)
    );
}

#[test]
fn hash_verifies_and_hides_password() {
    let h = Hash::new(b"correct horse 9", &SALT, FAST);
    assert!(h.verify(b"correct horse 9"));
    assert!(!h.verify(b"correct horse 8"));
    let enc = h.encode();
    assert!(enc.as_str().starts_with("argon2id$64$"));
    assert!(!enc.as_str().contains("correct"));
}

#[test]
fn hash_decode_roundtrip_and_rejects() {
    let h = Hash::new(b"correct horse 9", &SALT, FAST);
    let enc = h.encode();
    assert!(Hash::decode(enc.as_str()) == Some(h));
    for bad in [
        "",
        "md5$1$00$00",
        "pbkdf2-sha256$0$00$00",
        "pbkdf2-sha256$10$zz$00",
    ] {
        assert!(Hash::decode(bad).is_none(), "{bad}");
    }
    assert!(
        Hash::decode(&std::format!("{}$00", enc.as_str())).is_none(),
        "campo in più"
    );
}

#[test]
fn same_password_different_salt_differs() {
    let a = Hash::new(b"correct horse 9", &[1; 16], FAST);
    let b = Hash::new(b"correct horse 9", &[2; 16], FAST);
    assert_ne!(a.digest, b.digest);
}

/// Console di test: risponde con le righe in coda e registra l'output.
struct Script {
    lines: Vec<&'static str>,
    out: String,
}

impl Console for Script {
    fn write(&mut self, s: &str) {
        self.out.push_str(s);
    }
    fn read_line(&mut self, buf: &mut [u8], _secret: bool) -> usize {
        let line = self.lines.remove(0).as_bytes();
        buf[..line.len()].copy_from_slice(line);
        line.len()
    }
}

#[test]
fn wizard_retries_until_valid_and_builds_setup() {
    let mut c = Script {
        lines: vec![
            "-bad",      // hostname non valido
            "haiku-box", // hostname ok
            "fr",        // lingua non valida
            "it",
            "Europe/Rome",
            "root", // riservato
            "ivan",
            "ivan",  // password uguale al nome
            "short", // troppo corta
            "correct horse 9",
            "altra password 9", // non coincide
            "correct horse 9",
            "correct horse 9",
        ],
        out: String::new(),
    };
    let s = run_with(&mut c, &SALT, FAST);
    assert_eq!(s.hostname.as_str(), "haiku-box");
    assert_eq!(s.language, Language::It);
    assert_eq!(s.timezone.as_str(), "Europe/Rome");
    assert_eq!(s.username.as_str(), "ivan");
    assert!(s.password_hash.verify(b"correct horse 9"));
    assert!(c.lines.is_empty());

    let mut out = Script {
        lines: vec![],
        out: String::new(),
    };
    s.render(&mut out);
    assert!(out.out.contains("admin=ivan\n"));
    assert!(out.out.contains("admin_password=argon2id$64$"));
    assert!(!out.out.contains("correct horse"));
}

#[test]
fn vecchio_pbkdf2_si_legge_e_va_rifatto() {
    use crate::password::Alg;
    let old = Hash::with(Alg::Pbkdf2(10), b"correct horse 9", &SALT);
    let back = Hash::decode(old.encode().as_str()).unwrap();
    assert!(back.verify(b"correct horse 9") && !back.verify(b"x"));
    assert!(back.outdated(FAST));
    let new = Hash::new(b"correct horse 9", &SALT, FAST);
    assert!(!new.outdated(FAST) && new.outdated(FAST * 2));
}
