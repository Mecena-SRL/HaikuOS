use haiku_caps::Caps;
use haiku_pkg::*;

const ROOT: [u8; 32] = [1; 32];
const DEV: [u8; 32] = [2; 32];
const M: &str = r#"
id = "org.haiku.ciao"   # commento
name = "Ciao"
version = "1.2.0"
arch = ["x86_64", "aarch64"]
entry = "bin/ciao"
caps = ["input", "net"]
quota = { threads = 1, ram_kb = 4096 }
"#;

fn chain() -> [u8; 64] {
    sign_dev_key(&ROOT, &public_key(&DEV))
}

fn good() -> Vec<u8> {
    pack(M, &[("bin/ciao", b"\x7fELF...", EXEC), ("dati/a.txt", b"ciao", 0)], &DEV, &chain()).unwrap()
}

#[test]
fn round_trip() {
    let b = good();
    let p = Package::parse(&b).unwrap();
    let m = p.verify(&public_key(&ROOT)).unwrap();
    assert_eq!((m.id, m.name, m.version, m.entry), ("org.haiku.ciao", "Ciao", [1, 2, 0], "bin/ciao"));
    assert!(m.has_arch("aarch64") && !m.has_arch("armv7"));
    assert_eq!(m.caps, Caps::INPUT.union(Caps::NET));
    assert_eq!((m.quota.threads, m.quota.ram_kb, m.quota.vram_kb), (1, 4096, 0));
    let f: Vec<_> = p.files().map(|f| (f.path, f.data, f.flags)).collect();
    assert_eq!(f, [("bin/ciao", &b"\x7fELF..."[..], EXEC), ("dati/a.txt", &b"ciao"[..], 0)]);
}

#[test]
fn magic_and_truncation() {
    let mut b = good();
    b[0] = b'X';
    assert_eq!(Package::parse(&b).err(), Some(Error::Magic));
    let b = good();
    assert_eq!(Package::parse(&b[..b.len() - 1]).err(), Some(Error::Truncated));
    assert_eq!(Package::parse(&b[..10]).err(), Some(Error::Truncated));
}

#[test]
fn unsafe_paths() {
    for p in ["/etc/passwd", "../x", "a//b", "a/./b", "a\\b", "", "a/"] {
        assert_eq!(pack(M, &[(p, b"x", 0)], &DEV, &chain()).err(), Some(Error::UnsafePath), "{p}");
    }
}

#[test]
fn tampering() {
    let root = public_key(&ROOT);
    // Un byte dei dati cambiato: la firma copre tutto, quindi fallisce la firma.
    let mut b = good();
    let i = b.len() - 160 - 1;
    b[i] ^= 1;
    assert_eq!(Package::parse(&b).unwrap().verify(&root).err(), Some(Error::Signature));
    // Firma valida ma radice diversa: catena rifiutata.
    let b = good();
    assert_eq!(Package::parse(&b).unwrap().verify(&public_key(&[9; 32])).err(), Some(Error::Chain));
    // Sviluppatore non firmato dalla radice.
    let b = pack(M, &[("a", b"x", 0)], &DEV, &[0; 64]).unwrap();
    assert_eq!(Package::parse(&b).unwrap().verify(&root).err(), Some(Error::Chain));
}

#[test]
fn digest_checked_even_if_signed() {
    // Lo sviluppatore firma un indice con digest sbagliato: rifiutato lo stesso.
    let mut b = good();
    // L'ultima occorrenza è nell'indice (la prima è nel manifest): salta percorso e dimensione.
    let off = b.windows(8).rposition(|w| w == b"bin/ciao").unwrap() + 8 + 8;
    b[off] ^= 1;
    let body = b.len() - 160;
    let kp = ed25519_compact::KeyPair::from_seed(ed25519_compact::Seed::new(DEV));
    let h: [u8; 32] = <sha2::Sha256 as sha2::Digest>::digest(&b[..body]).into();
    b[body..body + 64].copy_from_slice(&*kp.sk.sign(h, None));
    assert_eq!(Package::parse(&b).unwrap().verify(&public_key(&ROOT)).err(), Some(Error::Digest));
}

#[test]
fn manifest_errors() {
    let ok = "id = \"a.b\"\nname = \"X\"\nversion = \"1.0.0\"\narch = \"any\"\nentry = \"x\"\n";
    let m = Manifest::parse(ok).unwrap();
    assert!(m.has_arch("armv7") && m.caps == Caps::none() && m.icon.is_none());
    for bad in [
        "",
        &ok.replace("a.b", "nodot"),
        &ok.replace("a.b", "A.B"),
        &ok.replace("1.0.0", "1.0"),
        &ok.replace("any", "pdp11"),
        &format!("{ok}caps = [\"root\"]\n"),
        &format!("{ok}nuovo = \"x\"\n"),
        &format!("{ok}name = \"Y\"\n"),
        &format!("{ok}quota = {{ threads = 1, threads = 2 }}\n"),
        &format!("{ok}quota = {{ cpu = 1 }}\n"),
        &ok.replace("\"X\"", "\"a\\\"b\""),
    ] {
        assert_eq!(Manifest::parse(bad).err(), Some(Error::Manifest), "{bad}");
    }
    assert_eq!(Manifest::parse(&ok.replace("\"x\"", "\"../x\"")).err(), Some(Error::UnsafePath));
}

#[test]
fn origine_finestra_e_nome() {
    let m = |extra: &str| format!("id = \"a.b\"\nname = \"N\"\nversion = \"1.0.0\"\narch = \"any\"\nentry = \"x\"\n{extra}\n");
    let t = m("");
    let d = Manifest::parse(&t).unwrap();
    assert_eq!((d.origin, d.window), (Origin::Haiku, None));
    let t = m("origin = \"linux\"\nwindow = \"640x480\"\ncaps = [\"pictures\", \"music\"]");
    let d = Manifest::parse(&t).unwrap();
    assert_eq!((d.origin, d.window, d.caps), (Origin::Linux, Some((640, 480)), Caps::PICTURES.union(Caps::MUSIC)));
    for x in ["origin = \"amiga\"", "window = \"640\"", "window = \"10x10\"", "window = \"9999x480\"", "origin = \"linux\"\norigin = \"mac\""] {
        assert_eq!(Manifest::parse(&m(x)).err(), Some(Error::Manifest), "{x}");
    }
    // Il nome diventa un nome di file.
    for n in ["a/b", ".nascosta", " spazi ", "a\\b", "riga\u{7}"] {
        assert_eq!(Manifest::parse(&m("").replace("\"N\"", &format!("\"{n}\""))).err(), Some(Error::Manifest), "{n:?}");
    }
}
