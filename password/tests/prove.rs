use haiku_password::{check, gen, totp::*, vault::*};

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
fn totp_rfc6238() {
    let k = b"12345678901234567890".to_vec();
    let t = Totp { secret: k, digits: 8, period: 30, algo: Algo::Sha1 };
    assert_eq!(t.code(59).0, 94287082);
    assert_eq!(t.code(1111111109).0, 7081804);
    assert_eq!(t.code(20000000000).0, 65353130);
    let t = Totp { secret: b"12345678901234567890123456789012".to_vec(), algo: Algo::Sha256, ..t };
    assert_eq!(t.code(59).0, 46119246);
    let k64 = b"1234567890123456789012345678901234567890123456789012345678901234".to_vec();
    let t = Totp { secret: k64, algo: Algo::Sha512, ..t };
    assert_eq!(t.code(1111111109).0, 25091201);
    let u = Totp::parse("otpauth://totp/Ivan?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=X").unwrap();
    assert_eq!(u.secret, b"12345678901234567890");
    assert_eq!(u.code(59), (287082, 1));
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
