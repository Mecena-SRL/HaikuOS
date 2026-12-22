//! Tempo di decodifica di un file IVF: `misura FILE [PROCESSORI] [GIRI]`; con `YUV=file` scrive i fotogrammi in I420,
//! con `MISURA=800x450` li dipinge anche, in quella misura, con `SSE2=1` fa finta che la CPU non abbia AVX2.
use hvideo::{Codec, Decoder, Team};
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

struct Threads(usize);
impl Team for Threads {
    fn cores(&self) -> usize {
        self.0
    }
    fn each(&self, n: usize, f: &(dyn Fn(usize) + Sync)) {
        let i = AtomicUsize::new(0);
        let go = || loop {
            let k = i.fetch_add(1, Relaxed);
            if k >= n {
                break;
            }
            f(k)
        };
        std::thread::scope(|s| {
            (1..self.0.min(n)).for_each(|_| {
                s.spawn(go);
            });
            go()
        });
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let d = std::fs::read(&a[1]).unwrap();
    let num = |i: usize, v: usize| a.get(i).map_or(v, |s| s.parse().unwrap());
    let (team, turns) = (Threads(num(2, 1)), num(3, 3));
    let mut out = std::env::var("YUV").ok().map(|f| std::io::BufWriter::new(std::fs::File::create(f).unwrap()));
    if std::env::var("SSE2").is_ok() {
        hvideo::no_avx2();
    }
    let size = std::env::var("MISURA").ok().and_then(|s| s.split_once('x').map(|(w, h)| (w.parse().unwrap(), h.parse().unwrap())));
    let mut px = vec![0u32; size.map_or(0, |(w, h): (usize, usize)| w * h)];
    let mut best = (f64::MAX, f64::MAX);
    let mut n = 0;
    for _ in 0..turns {
        let (mut dec, mut p) = (Decoder::new(if &d[8..12] == b"VP80" { Codec::Vp8 } else { Codec::Vp9 }, 1 << 24), 32);
        let (t, mut paint) = (std::time::Instant::now(), 0.0);
        n = 0;
        while p + 12 <= d.len() {
            let l = u32::from_le_bytes(d[p..p + 4].try_into().unwrap()) as usize;
            match dec.decode(&d[p + 12..p + 12 + l], &team) {
                Ok(Some(f)) => {
                    n += 1;
                    if let Some(o) = &mut out {
                        o.write_all(&f.i420()).unwrap();
                    }
                    if let Some(s) = size {
                        let t = std::time::Instant::now();
                        f.yuv().paint(s, [0, 0, s.0, s.1], &mut px, s.0, &team);
                        paint += t.elapsed().as_secs_f64();
                    }
                }
                Ok(None) => {}
                Err(e) => println!("pacchetto dopo {n}: {e:?}"),
            }
            p += 12 + l;
        }
        let per = |t: f64| t * 1e3 / n as f64;
        best = (best.0.min(per(t.elapsed().as_secs_f64() - paint)), best.1.min(per(paint)));
        out = None;
    }
    println!("{}: {n} fotogrammi, {:.2} ms l'uno, {:.2} per dipingerlo", a[1], best.0, best.1);
}
