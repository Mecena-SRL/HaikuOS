//! VP8 e VP9 contro libvpx, bit per bit. Le clip stanno in `testdata/`: filmati finti di ffmpeg (`-f lavfi`) compressi da
//! libvpx; per ogni fotogramma mostrato il `.fnv` ha l'impronta FNV-1a a 64 bit dell'I420 decodificato da ffmpeg.
use hvideo::{Codec, Decoder, Solo, Team};

fn file(n: &str) -> Vec<u8> {
    std::fs::read(format!("{}/testdata/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// Fotogrammi di un file IVF: 32 byte di intestazione, poi 12 byte (dimensione LE, pts) per fotogramma.
fn ivf(d: &[u8]) -> Vec<&[u8]> {
    let (mut p, mut v) = (32, Vec::new());
    while p + 12 <= d.len() {
        let n = u32::from_le_bytes(d[p..p + 4].try_into().unwrap()) as usize;
        v.push(&d[p + 12..p + 12 + n]);
        p += 12 + n;
    }
    v
}

fn fnv(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325, |h, &x| (h ^ x as u64).wrapping_mul(0x100_0000_01b3))
}

/// VP8: bordi non multipli di 16, fotogrammi nascosti, 4 partizioni, moto bilineare e a pixel interi, segmenti, vettori che
/// escono dal fotogramma. VP9: lo stesso più tile, senza perdita e fotogrammi solo intra rifatti a mano.
const CLIP: [(Codec, &[&str]); 2] = [
    (Codec::Vp8, &["base", "dispari", "altref", "partizioni", "bilineare", "pixelpieno", "segmenti", "panoramica"]),
    (Codec::Vp9, &["chiave", "altref", "tile", "senzaperdita", "dispari", "realtime", "panoramica", "segmenti", "intrasolo"]),
];

fn clips() -> impl Iterator<Item = (Codec, String)> {
    CLIP.into_iter().flat_map(|(c, v)| v.iter().map(move |n| (c, format!("{}_{n}", if c == Codec::Vp8 { "vp8" } else { "vp9" }))))
}

#[test]
fn identico_a_ffmpeg() {
    let mut bad = Vec::new();
    for (c, n) in clips() {
        let d = file(&format!("{n}.ivf"));
        let want: Vec<u64> = String::from_utf8(file(&format!("{n}.fnv"))).unwrap().lines().map(|l| u64::from_str_radix(l, 16).unwrap()).collect();
        let mut dec = Decoder::new(c, 1920 * 1080);
        let got: Vec<u64> = ivf(&d).iter().filter_map(|f| dec.decode(f, &Solo).unwrap()).map(|f| fnv(&f.i420())).collect();
        let ok = got.iter().zip(&want).take_while(|(a, b)| a == b).count();
        println!("{n}: {ok} fotogrammi giusti su {} ({} usciti)", want.len(), got.len());
        if got != want {
            bad.push(n);
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

/// Tre processori.
struct Tre;
impl Team for Tre {
    fn cores(&self) -> usize {
        3
    }
    fn each(&self, n: usize, f: &(dyn Fn(usize) + Sync)) {
        let next = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..3 {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if i >= n {
                        break;
                    }
                    f(i);
                });
            }
        });
    }
}

/// Byte cambiati a caso, anche con più processori: al più un errore o un'immagine brutta, mai un crash (nel kernel
/// un indice sbagliato fermerebbe tutto). `GIRI=n` per provarne di più.
#[test]
fn dati_guasti() {
    let giri: u64 = std::env::var("GIRI").map_or(6, |s| s.parse().unwrap());
    let mut errori = 0;
    for (k, (c, n)) in clips().enumerate() {
        let d = file(&format!("{n}.ivf"));
        for g in 0..giri {
            let mut s = (g + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ k as u64;
            let mut rnd = |n: usize| {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                (s >> 20) as usize % n.max(1)
            };
            let mut dec = Decoder::new(c, 1 << 20);
            for f in ivf(&d) {
                let mut f = f.to_vec();
                for _ in 0..rnd(4) {
                    let at = if rnd(2) == 0 { rnd(f.len().min(24)) } else { rnd(f.len()) };
                    f[at] = if rnd(2) == 0 { f[at] ^ 1 << rnd(8) } else { rnd(256) as u8 };
                }
                if rnd(20) == 0 {
                    f.truncate(rnd(f.len()));
                }
                errori += dec.decode(&f, if g % 2 == 0 { &Solo } else { &Tre }).is_err() as u32;
            }
        }
    }
    assert!(errori > 0);
}
