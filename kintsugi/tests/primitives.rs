//! Primitive contro implementazioni di riferimento: vettori generati con il modulo Python
//! `blake3` (implementazione ufficiale) e libsodium (XChaCha20 via AEAD, contatore 1).

use kintsugi::{blake3, chacha, lz};

fn pat(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i % 251) as u8).collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02x}", x)).collect()
}

#[test]
fn reference_vectors() {
    let mut key = [b'x'; 32];
    key.copy_from_slice(b"whats the Elephant's name? 12345");
    let mut n_checked = 0;
    for line in include_str!("vectors.in").lines() {
        let f: Vec<&str> = line.split(' ').collect();
        let n: usize = f[1].parse().unwrap();
        let d = pat(n);
        let got = match f[0] {
            "h" => {
                let mut o = [0u8; 64];
                blake3::Hasher::new().update(&d).finalize_into(&mut o);
                hex(&o)
            }
            "k" => hex(&blake3::keyed(&key, &d)),
            "d" => hex(&blake3::Hasher::new_derive_key("kintsugi test context").update(&d).finalize()),
            "x" => {
                let k: [u8; 32] = core::array::from_fn(|i| i as u8);
                let nonce: [u8; 24] = core::array::from_fn(|i| 100 + i as u8);
                let sub = chacha::hchacha20(&k, nonce[..16].try_into().unwrap());
                let mut n12 = [0u8; 12];
                n12[4..].copy_from_slice(&nonce[16..]);
                let mut m = d.clone();
                chacha::chacha20_xor(&sub, &n12, 1, &mut m);
                hex(&m)
            }
            _ => unreachable!(),
        };
        assert_eq!(got, f[2], "vettore {} {}", f[0], n);
        n_checked += 1;
    }
    assert!(n_checked >= 50);
}

#[test]
fn blake3_incremental_equals_oneshot() {
    let d = pat(10_000);
    let mut h = blake3::Hasher::new();
    for c in d.chunks(77) {
        h.update(c);
    }
    assert_eq!(h.finalize(), blake3::hash(&d));
}

#[test]
fn lz_roundtrip_and_ratio() {
    let mut x = 12345u64;
    let mut inputs: Vec<Vec<u8>> = vec![vec![], b"a".to_vec(), vec![0; 65536], pat(65536)];
    let text = b"il file system kintsugi ripara la ceramica con l'oro. ".repeat(500);
    inputs.push(text.clone());
    inputs.push((0..40000).map(|_| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x as u8
    }).collect());
    for i in &inputs {
        let c = lz::compress(i);
        assert_eq!(lz::decompress(&c, i.len()).unwrap(), *i);
    }
    assert!(lz::compress(&text).len() < text.len() / 10);
    assert!(lz::compress(&vec![0; 65536]).len() < 300);
    // Flussi malformati: mai panico, solo rifiuto.
    for n in 0..200 {
        let junk: Vec<u8> = (0..n).map(|i| (i * 37 + n) as u8).collect();
        let _ = lz::decompress(&junk, 1000);
    }
}

#[test]
fn blake3_simd_and_scalar_paths_agree() {
    // Pezzi di taglie diverse: alcuni attivano la via SIMD a 4 chunk, altri no.
    let d = pat(300_000);
    for step in [1usize, 63, 1000, 1024, 4096, 4097, 5000, 9000, 70_000] {
        let mut h = blake3::Hasher::new();
        for c in d.chunks(step) {
            h.update(c);
        }
        assert_eq!(h.finalize(), blake3::hash(&d), "pezzi da {step}");
        let mut k = blake3::Hasher::new_keyed(&[9; 32]);
        for c in d.chunks(step) {
            k.update(c);
        }
        assert_eq!(k.finalize(), blake3::keyed(&[9; 32], &d));
    }
}
