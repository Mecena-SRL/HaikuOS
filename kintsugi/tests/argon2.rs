//! Argon2id e BLAKE2b contro l'implementazione di riferimento (argon2-cffi / phc-winner-argon2
//! e hashlib) e contro il vettore ufficiale di RFC 9106 §5.3 (con segreto e dati associati).

use kintsugi::argon2::{argon2id, Blake2b, Params};

fn pat(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i % 251) as u8).collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02x}", x)).collect()
}

#[test]
fn reference_vectors() {
    let mut n = 0;
    for line in include_str!("argon2.in").lines() {
        let f: Vec<&str> = line.split(' ').collect();
        if f[0] == "b" {
            let (len, out): (usize, usize) = (f[1].parse().unwrap(), f[2].parse().unwrap());
            let mut o = vec![0u8; out];
            Blake2b::new(out).update(&pat(len)).finalize(&mut o);
            assert_eq!(hex(&o), f[3], "blake2b {len} {out}");
        } else {
            let v: Vec<u32> = f[1..7].iter().map(|x| x.parse().unwrap()).collect();
            let (t, m, p, hl, pl, sl) = (v[0], v[1], v[2], v[3] as usize, v[4] as usize, v[5] as usize);
            let salt: Vec<u8> = (0..sl).map(|i| ((i * 7 + 3) % 256) as u8).collect();
            let mut o = vec![0u8; hl];
            argon2id(&mut o, &pat(pl), &salt, &[], &[], Params { t, m, p });
            assert_eq!(hex(&o), f[7], "argon2id t={t} m={m} p={p}");
        }
        n += 1;
    }
    assert!(n >= 30);
}

#[test]
fn rfc9106_vector() {
    let mut o = [0u8; 32];
    argon2id(&mut o, &[1; 32], &[2; 16], &[3; 8], &[4; 12], Params { t: 3, m: 32, p: 4 });
    assert_eq!(hex(&o), "0d640df58d78766c08c037a34a8b53c9d01ef0452d75b65eb52520e96b01e659");
}
