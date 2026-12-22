//! Primitive contro implementazioni di riferimento: vettori generati con il modulo Python
//! `blake3` (implementazione ufficiale) e libsodium (XChaCha20 via AEAD, contatore 1).

use kintsugi::{blake3, chacha, lz};

fn pat(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i % 251) as u8).collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02x}", x)).collect()
}

/// Le vie veloci si accendono e spengono per tutto il processo: le prove che lo fanno vanno una alla volta.
static FAST: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn reference_vectors() {
    let _l = FAST.lock().unwrap_or_else(|e| e.into_inner());
    for fast in [false, true] {
        kintsugi::simd::set_fast(fast);
        check_vectors();
    }
}

/// AVX2 e via di base danno gli stessi byte, a ogni taglia, allineamento e pezzatura.
#[test]
fn fast_paths_equal_the_portable_ones() {
    use kintsugi::{rs, simd};
    let _l = FAST.lock().unwrap_or_else(|e| e.into_inner());
    let mut x = 99u64;
    let mut rnd = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let d: Vec<u8> = (0..300_000).map(|_| rnd() as u8).collect();
    let mut sizes: Vec<usize> = (0..70).chain([511, 512, 513, 1023, 1024, 1025]).collect();
    for k in (1..=40).chain([64, 65, 127, 128, 129]) {
        sizes.extend([k * 1024 - 1, k * 1024, k * 1024 + 1]);
    }
    sizes.extend((0..60).map(|_| rnd() as usize % 200_000));
    for n in sizes {
        let at = rnd() as usize % 64;
        let d = &d[at..at + n];
        let (key, nonce): ([u8; 32], [u8; 12]) = (core::array::from_fn(|_| rnd() as u8), core::array::from_fn(|_| rnd() as u8));
        // Il contatore passa anche per il giro di boa a 32 bit.
        let ctr = if n % 3 == 0 { u32::MAX - rnd() as u32 % 20 } else { rnd() as u32 };
        let cuts: Vec<usize> = (0..4).map(|_| rnd() as usize % 40_000 + 1).collect();
        let cols: Vec<&[u8]> = (0..4).map(|i| &d[i * (n / 4)..(i + 1) * (n / 4)]).collect();
        let run = || {
            let mut h = blake3::Hasher::new_keyed(&key);
            let (mut rest, mut i) = (d, 0);
            while !rest.is_empty() {
                let (a, b) = rest.split_at(cuts[i % 4].min(rest.len()));
                h.update(a);
                (rest, i) = (b, i + 1);
            }
            let mut c = d.to_vec();
            chacha::chacha20_xor(&key, &nonce, ctr, &mut c);
            (blake3::hash(d), h.finalize(), c, rs::encode(&cols, 3))
        };
        simd::set_fast(false);
        let base = run();
        simd::set_fast(true);
        assert!(run() == base, "taglia {n}");
        // Due colonne di dati e una di parità perse: si ricostruiscono uguali.
        let mut v: Vec<Option<Vec<u8>>> = cols.iter().map(|c| Some(c.to_vec())).chain(base.3.iter().cloned().map(Some)).collect();
        (v[0], v[2], v[5]) = (None, None, None);
        assert!(rs::reconstruct(&mut v, 4, 3));
        assert!(v[0].as_deref() == Some(cols[0]) && v[2].as_deref() == Some(cols[2]) && v[5].as_ref() == Some(&base.3[1]), "taglia {n}");
    }
}

fn check_vectors() {
    let mut key = [b'x'; 32];
    key.copy_from_slice(b"whats the Elephant's name? 12345");
    let mut n_checked = 0;
    for line in include_str!("vectors.in").lines() {
        let f: Vec<&str> = line.split(' ').collect();
        let n: usize = f[1].parse().unwrap();
        let d = pat(n);
        let got = match f[0] {
            "h" => {
                assert_eq!(hex(&blake3::hash(&d)), f[2][..64], "in un colpo, {n}");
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
    // Pezzi a caso, ripetizioni a ogni distanza e tratti che non si comprimono, mescolati.
    let mut rnd = |n: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x as usize % n
    };
    for _ in 0..400 {
        let (n, mut d) = (rnd(40_000), Vec::new());
        while d.len() < n {
            let top = [4, 30, 3000][rnd(3)];
            let len = rnd(top) + 1;
            match rnd(3) {
                0 => (0..len).for_each(|_| d.push(rnd(256) as u8)),
                1 => d.resize(d.len() + len, rnd(4) as u8),
                _ => {
                    let far = [3, 40, 70_000][rnd(3)];
                    let off = rnd(d.len().min(far) + 1).max(1);
                    (0..len).for_each(|_| d.push(d.len().checked_sub(off).map_or(9, |i| d[i])));
                }
            }
        }
        let c = lz::compress(&d);
        assert!(lz::decompress(&c, d.len()).as_ref() == Some(&d));
        assert!(lz::decompress_after(b"testa", &c, d.len()).unwrap() == [b"testa", &d[..]].concat());
        // Un byte guastato: rifiuto o altro contenuto, mai un panico.
        let mut bad = c.clone();
        let at = rnd(bad.len());
        bad[at] ^= 1 << rnd(8);
        let _ = lz::decompress(&bad, d.len());
    }
    // Una copia non può pescare in ciò che sta davanti.
    assert!(lz::decompress_after(b"segreto", &[0, 0, 3, 0, 0], 4).is_none());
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
