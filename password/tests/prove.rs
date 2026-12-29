use haiku_password::{check, gen, totp::{scan, Algo, Totp}, vault::*};

fn rng() -> impl FnMut(&mut [u8]) {
    let mut x = 0x9E3779B97F4A7C15u64;
    move |b| b.iter_mut().for_each(|c| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *c = x as u8
    })
}

#[test]
fn generatore() {
    let mut r = rng();
    let s = gen::strong(&mut r);
    assert_eq!(s.len(), 20);
    assert_eq!(s.matches('-').count(), 2);
    assert!(s.bytes().any(|b| b.is_ascii_digit()) && s.bytes().any(|b| b.is_ascii_uppercase()));
    assert_eq!(check::strength(&s), 4);
    assert_eq!(gen::pin(&mut r, 8).len(), 8);
    assert_ne!(gen::strong(&mut r), s);
}

#[test]
fn codici() {
    let k = b"12345678901234567890".to_vec();
    let t = Totp { digits: 8, ..Totp::new(k.clone()) };
    assert_eq!(t.code(59).0, "94287082");
    assert_eq!(t.code(1111111109).0, "07081804");
    assert_eq!(t.code(20000000000).0, "65353130");
    let t = Totp { secret: b"12345678901234567890123456789012".to_vec(), algo: Algo::Sha256, ..t };
    assert_eq!(t.code(59).0, "46119246");
    let k64 = b"1234567890123456789012345678901234567890123456789012345678901234".to_vec();
    let t = Totp { secret: k64, algo: Algo::Sha512, ..t };
    assert_eq!(t.code(1111111109).0, "25091201");
    // HOTP, RFC 4226: contatore 0 e 1; anche 10 cifre e periodo di 60 s
    let mut h = Totp::parse("otpauth://hotp/Banca?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&counter=0").unwrap();
    assert_eq!(h.code(0), ("755224".into(), 0));
    assert_eq!(h.advance(), "287082");
    assert!(h.to_uri().ends_with("&counter=1"));
    let d = Totp::parse("otpauth://totp/X?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&digits=10&period=60").unwrap();
    let (c, left) = d.code(61);
    assert_eq!((c.len(), left), (10, 59));
    // etichetta con emittente, minuscole, «=» e spazi nel segreto
    let u = Totp::parse("otpauth://totp/Aruba%20PEC:ivan%40pec.it?secret=gezd gnbv gy3t qojq gezd gnbv gy3t qojq==&issuer=Aruba%20PEC").unwrap();
    assert_eq!((u.issuer.as_str(), u.label.as_str()), ("Aruba PEC", "ivan@pec.it"));
    assert_eq!(u.code(59), ("287082".into(), 1));
    assert_eq!(Totp::parse(&u.to_uri()).unwrap(), u);
    // Steam Guard: 5 caratteri dall'alfabeto di Steam
    let s = Totp::parse("otpauth://totp/Steam?secret=GEZDGNBVGY3TQOJQ&encoder=steam").unwrap();
    let c = s.code(59).0;
    assert!(c.len() == 5 && c.bytes().all(|b| b"23456789BCDFGHJKMNPQRTVWXY".contains(&b)));
    // Google Authenticator «Trasferisci account» e testo qualsiasi
    let g = scan("conti: otpauth-migration://offline?data=CikKFDEyMzQ1Njc4OTAxMjM0NTY3ODkwEgRJdmFuGgVBcnViYSABKAEwAhAB\n\"otpauth://totp/A?secret=GEZDGNBV\"");
    assert_eq!(g.len(), 2);
    assert_eq!((g[0].issuer.as_str(), g[0].code(59).0.as_str()), ("Aruba", "287082"));
    assert!(Totp::parse("otpauth://yandex/x?secret=AA").is_none());
}

fn login(id: u8, when: u64, pw: &str) -> Item {
    Item { kind: Kind::Login, id: [id; 16], when, fields: vec![(Field::Site, b"poste.it".to_vec()), (Field::Secret, pw.into())] }
}

#[test]
fn cassaforte() {
    let mut r = rng();
    let key = [7u8; 32];
    let mut v = vec![login(1, 10, "a"), login(2, 10, "b")];
    v[0].set(Field::Secret, b"nuova", 20);
    assert_eq!(v[0].get(Field::Old), Some(&b"a"[..]));
    let f = seal(&key, &v, &mut r);
    assert_eq!(open(&key, &f).unwrap(), v);
    assert_eq!(open(&[8; 32], &f), Err(Error::Open));
    let mut g = f.clone();
    g[40] ^= 1;
    assert_eq!(open(&key, &g), Err(Error::Open));
    // sincronizzazione: altro dispositivo toglie la 2 e aggiunge la 3; la mia 1 è più recente
    let mut altro = vec![login(1, 15, "vecchia"), login(3, 30, "c")];
    let mut l = vec![login(2, 10, "b")];
    remove(&mut l, &[2; 16], 40);
    altro.append(&mut l);
    merge(&mut v, altro);
    assert_eq!(v.len(), 3);
    assert_eq!(v[0].get(Field::Secret), Some(&b"nuova"[..]));
    assert_eq!(v[1].kind, Kind::Gone);
}

#[test]
fn controlli() {
    assert_eq!(check::strength("password"), 0);
    assert!(check::strength("aaaaaaaaaaaa") < 3);
    let v = vec![login(1, 0, "x1"), login(2, 0, "x2"), login(3, 0, "x1")];
    assert_eq!(check::reused(&v), vec![vec![0, 2]]);
    let (p, s) = check::leak_query("password");
    assert_eq!((p.as_str(), s.len()), ("5BAA6", 35));
    let reply = "0018A45C4D1DEF81644B54AB7F969B88D65:1\r\n1E4C9B93F3F0682250B6CF8331B7EE68FD8:3861493\n";
    assert_eq!(check::leak_count(&s, reply), 3861493);
    assert!(check::same_site("poste.it", "www.poste.it"));
    assert!(!check::same_site("poste.it", "poste.it.truffa.com"));
    assert!(!check::same_site("poste.it", "falsoposte.it"));
    assert!(check::lookalike("paypal.com", "paypa1.com"));
    assert!(check::lookalike("poste.it", "poste.com"));
    assert!(check::lookalike("amazon.it", "xn--amzon-wqa.it"));
    assert!(!check::lookalike("poste.it", "github.com"));
}

#[test]
fn importa_esporta() {
    use haiku_password::csv;
    let mut r = rng();
    let chrome = "name,url,username,password,note\nPoste,https://www.poste.it/accedi,ivan,\"a,b\"\"c\",\n";
    let bw = "folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\n,,note,Wi-Fi nonna,\"riga 1\nriga 2\",,,,,,\n,,login,GitHub,,,,https://github.com,ivan,x,otpauth://totp/G?secret=GEZDGNBV\n";
    let a = csv::import(chrome, 5, &mut r);
    assert_eq!(a[0].get(Field::Site), Some(&b"www.poste.it"[..]));
    assert_eq!(a[0].get(Field::Secret), Some(&b"a,b\"c"[..]));
    let b = csv::import(bw, 5, &mut r);
    assert_eq!((b[0].kind, b[0].get(Field::Notes)), (Kind::Note, Some(&b"riga 1\nriga 2"[..])));
    assert_eq!(b[1].get(Field::Totp).map(|t| t.len()), Some(32));
    let mut v = a.clone();
    assert_eq!(csv::add_new(&mut v, csv::import(chrome, 6, &mut r)), 0);
    assert_eq!(csv::add_new(&mut v, b), 2);
    let back = csv::import(&csv::export(&v), 7, &mut r);
    assert_eq!(back.len(), 3);
    assert_eq!(back[0].get(Field::Secret), Some(&b"a,b\"c"[..]));
    assert_eq!(back[2].get(Field::Site), Some(&b"github.com"[..]));
}

#[test]
fn passkey() {
    use haiku_password::passkey::*;
    use p256::ecdsa::signature::Verifier;
    use p256::ecdsa::{Signature, VerifyingKey};
    let mut n = 0u8;
    let mut r = |b: &mut [u8]| b.iter_mut().for_each(|x| { n = n.wrapping_add(17); *x = n });
    let it = create("github.com", "ivan", b"u-42", 1, &mut r);
    assert_eq!(it.get(haiku_password::vault::Field::Secret).unwrap().len(), 32);
    // Attestazione: authData = 32 hash + 1 flag + 4 contatore + 16 AAGUID + 2 + 16 id + 77 chiave = 148.
    let att = register(&it).unwrap();
    assert!(att.starts_with(b"\xa3\x63fmt\x64none") && att.ends_with(&cose(&it).unwrap()) && att.len() == 30 + 148);
    assert_eq!(att[34] & 0x40, 0x40, "AT acceso alla creazione");
    // Accesso: la firma si verifica con la chiave pubblica COSE.
    let cd = client_data(false, b"sfida-del-sito", "https://github.com");
    assert!(cd.contains("\"challenge\":\"c2ZpZGEtZGVsLXNpdG8\""));
    let a = sign(&it, cd.as_bytes()).unwrap();
    let k = cose(&it).unwrap();
    let mut pt = vec![4u8];
    pt.extend(&k[10..42]);
    pt.extend(&k[45..77]);
    let vk = VerifyingKey::from_sec1_bytes(&pt).unwrap();
    let mut m = a.auth.clone();
    use sha2::Digest;
    m.extend(sha2::Sha256::digest(cd.as_bytes()));
    vk.verify(&m, &Signature::from_der(&a.sig).unwrap()).unwrap();
    assert_eq!((a.auth.len(), a.auth[32], a.handle.as_slice()), (37, 0x1d, &b"u-42"[..]));
    // Solo sul sito giusto o i suoi sottodomini.
    let v = [it];
    assert_eq!(for_host(&v, "gist.github.com").count(), 1);
    assert_eq!(for_host(&v, "github.com.evil.io").count(), 0);
}

/// File fatto con `keepassxc-cli` (dati finti): KDBX 4, AES-256, Argon2d, gzip, un gruppo, una voce
/// nel cestino e una con la cronologia. Poi il nostro file, avanti e indietro.
#[test]
fn kdbx_di_keepassxc_e_nostro() {
    use haiku_password::kdbx::{self, Error};
    let mut n = 0u8;
    let mut r = |b: &mut [u8]| b.iter_mut().for_each(|x| (*x, n) = (n, n.wrapping_add(7)));
    let file = include_bytes!("dati/keepassxc.kdbx");
    assert_eq!(kdbx::open(file, "sbagliata", 1, &mut r), Err(Error::Open));
    let v = kdbx::open(file, "prova-finta", 1, &mut r).unwrap();
    let t = |i: &Item, f| String::from_utf8_lossy(i.get(f).unwrap_or_default()).into_owned();
    let all: Vec<_> = v.iter().map(|i| (t(i, Field::Title), t(i, Field::User), t(i, Field::Secret))).collect();
    let row = |a: &str, b: &str, c: &str| (a.into(), b.into(), c.into());
    assert_eq!(all, [row("Banca finta", "mario", "segr&<to>-finto"), row("Rete", "a", "cambiata-2")]);
    assert_eq!(t(&v[0], Field::Site), "www.esempio.it");
    assert!(t(&v[0], Field::Notes).contains("due"));
    // Un secondo file (pykeepass): Argon2d, ChaCha20 o AES.
    let v = kdbx::open(include_bytes!("dati/argon2d.kdbx"), "prova-finta", 1, &mut r).unwrap();
    assert_eq!(row("Finta", "u", "s3greta-finta"), (t(&v[0], Field::Title), t(&v[0], Field::User), t(&v[0], Field::Secret)));
    // Ogni tipo di voce torna com'era.
    let mk = |kind, fields: &[(Field, &[u8])]| Item { kind, id: [kind as u8; 16], when: 1, fields: fields.iter().map(|(f, v)| (*f, v.to_vec())).collect() };
    let items = [
        mk(Kind::Login, &[(Field::Title, b"A & <B>"), (Field::Site, b"a.it"), (Field::Secret, "perché".as_bytes()), (Field::Totp, b"otpauth://totp/A?secret=GEZDGNBVGY3TQOJQ")]),
        mk(Kind::Wifi, &[(Field::Title, b"Casa"), (Field::Secret, b"wifi-finta")]),
        mk(Kind::Passkey, &[(Field::Title, b"s.it"), (Field::Secret, &[0, 255, 3]), (Field::CredId, &[9; 16]), (Field::Handle, b"u")]),
        mk(Kind::Note, &[(Field::Title, b"N"), (Field::Notes, b"1\n2")]),
        mk(Kind::Card, &[(Field::Title, b"C"), (Field::Secret, b"0000")]),
    ];
    let out = kdbx::save(&items, "prova-finta", kintsugi::argon2::Params { t: 1, m: 64, p: 1 }, &mut r);
    assert!(!out.windows(10).any(|w| w == b"wifi-finta"));
    let back = kdbx::open(&out, "prova-finta", 1, &mut r).unwrap();
    assert_eq!(back.len(), items.len());
    for (a, b) in items.iter().zip(&back) {
        assert_eq!(a.kind, b.kind);
        for (f, v) in &a.fields {
            if *f == Field::Totp {
                assert!(b.get(*f).is_some());
            } else {
                assert_eq!(b.get(*f), Some(&v[..]), "{:?} {f:?}", a.kind);
            }
        }
    }
    let mut bad = out.clone();
    *bad.iter_mut().rev().nth(40).unwrap() ^= 1;
    assert_eq!(kdbx::open(&bad, "prova-finta", 1, &mut r), Err(Error::Open));
    for n in [0, 10, 80, out.len() - 1] {
        assert!(kdbx::open(&out[..n], "prova-finta", 1, &mut r).is_err());
    }
}
