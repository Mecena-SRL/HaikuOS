//! Brotli (RFC 7932): vettori prodotti dal modulo Python `brotli` (encoder di riferimento).

use web::brotli::decompress;

const LIMIT: usize = 1 << 20;

/// Dati misti testo/binario, identici al generatore Python usato per `mixed.br` (q11, lgwin 24).
fn mixed() -> Vec<u8> {
    let mut s: u32 = 0x2545_F491;
    let mut rnd = || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s
    };
    let block: Vec<u8> = (0..1024).map(|_| rnd() as u8).collect();
    let words = ["alfa", "beta", "gamma", "delta", "epsilon", "zeta"];
    let mut out = Vec::new();
    let mut i = 0usize;
    while out.len() < 200_000 {
        match i % 16 {
            0 => {
                let mut b = block.clone();
                b[i % 1024] ^= 0x55;
                out.extend_from_slice(&b);
            }
            1..=11 => {
                out.extend_from_slice(format!("riga {}: {} {}\n", i % 40, words[i % 6], words[(i / 7) % 6]).as_bytes())
            }
            _ => out.extend((0..64).map(|j| (j * (i % 7)) as u8)),
        }
        i += 1;
    }
    out.truncate(200_000);
    out
}

#[test]
fn empty_stream() {
    assert_eq!(decompress(include_bytes!("../testdata/brotli/empty.br"), LIMIT).unwrap(), b"");
}

#[test]
fn small_text_at_every_quality() {
    let txt = include_bytes!("../testdata/brotli/small.txt");
    for br in [
        &include_bytes!("../testdata/brotli/small_q0.br")[..],
        include_bytes!("../testdata/brotli/small_q5.br"),
        include_bytes!("../testdata/brotli/small_q11.br"),
    ] {
        assert_eq!(decompress(br, LIMIT).unwrap(), txt);
    }
}

#[test]
fn english_text_uses_the_static_dictionary() {
    let br = include_bytes!("../testdata/brotli/english.br");
    let txt = include_bytes!("../testdata/brotli/english.txt");
    // 711 byte in 264: senza dizionario il testo non scenderebbe così.
    assert!(br.len() * 2 < txt.len());
    assert_eq!(decompress(br, LIMIT).unwrap(), txt);
}

#[test]
fn mixed_200k_large_window() {
    let br = include_bytes!("../testdata/brotli/mixed.br");
    let want = mixed();
    let t = std::time::Instant::now();
    let got = decompress(br, LIMIT).unwrap();
    let dt = t.elapsed();
    assert!(got == want, "uscita diversa ({} byte contro {})", got.len(), want.len());
    std::eprintln!("brotli: 200 KB in {dt:?}");
    assert!(decompress(br, 199_999).is_err(), "limite ignorato");
}

#[test]
fn truncated_or_corrupt_streams_fail() {
    let br = include_bytes!("../testdata/brotli/mixed.br");
    for n in [0, 1, 10, br.len() / 2, br.len() - 1] {
        assert!(decompress(&br[..n], LIMIT).is_err(), "troncato a {n}");
    }
    let small = include_bytes!("../testdata/brotli/small_q11.br");
    // Ogni byte alterato: errore o uscita qualsiasi, mai un panico.
    for i in 0..small.len() {
        for x in [0x01, 0x21, 0xff] {
            let mut c = small.to_vec();
            c[i] ^= x;
            let _ = decompress(&c, LIMIT);
        }
    }
    assert!(decompress(b"x", LIMIT).is_err());
}
