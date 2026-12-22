//! Colori e misure contro conti fatti in modo ovvio, e gli stessi bit su ogni macchina.
use hvideo::color::Yuv;
use hvideo::{Solo, Team};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
        self.0 >> 33
    }
    fn to(&mut self, n: usize) -> usize {
        self.next() as usize % n
    }
}

/// Piani compatti: rumore, o sfumature dolci.
fn planes(r: &mut Rng, w: usize, h: usize, soft: bool) -> [Vec<u8>; 3] {
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    [(w, h), (cw, ch), (cw, ch)].map(|(w, h)| {
        let (a, b, c) = (r.to(100), r.to(100), r.to(50));
        (0..w * h).map(|i| if soft { (c + a * (i % w) / w + b * (i / w) / h) as u8 } else { r.next() as u8 }).collect()
    })
}

fn yuv<'a>(p: &'a [Vec<u8>; 3], w: usize, h: usize, bt709: bool, full: bool) -> Yuv<'a> {
    Yuv { w, h, p: [&p[0], &p[1], &p[2]], s: [w, w.div_ceil(2)], bt709, full }
}

fn paint(y: &Yuv, size: (usize, usize), team: &dyn Team) -> Vec<u32> {
    let mut o = vec![0; size.0 * size.1];
    y.paint(size, [0, 0, size.0, size.1], &mut o, size.0, team);
    o
}

/// La formula di libwebp, un pixel per volta.
fn webp(p: &[Vec<u8>; 3], w: usize, h: usize, x: usize, y: usize) -> u32 {
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let (n, m) = (x / 2, y / 2);
    let fx = if x % 2 == 1 { (n + 1).min(cw - 1) } else { n.saturating_sub(1) };
    let fy = if y % 2 == 1 { (m + 1).min(ch - 1) } else { m.saturating_sub(1) };
    let c = |k: usize| {
        let g = |x: usize, y: usize| p[k][y * cw + x] as i32;
        (((g(n, m) + 3 * g(fx, m) + 3 * g(n, fy) + g(fx, fy) + 8) >> 3) + g(n, m)) >> 1
    };
    let (yy, u, v) = ((19077 * p[0][y * w + x] as i32) >> 8, c(1), c(2));
    let clip = |v: i32| (v >> 6).clamp(0, 255) as u32;
    0xFF00_0000 | clip(yy + ((26149 * v) >> 8) - 14234) << 16 | clip(yy - ((6419 * u) >> 8) - ((13320 * v) >> 8) + 8708) << 8 | clip(yy + ((33050 * u) >> 8) - 17685)
}

#[test]
fn a_grandezza_naturale_come_libwebp() {
    let mut r = Rng(1);
    for (w, h) in [(1, 1), (2, 1), (1, 2), (3, 3), (7, 5), (8, 8), (15, 4), (16, 16), (17, 9), (31, 31), (64, 33), (131, 70)] {
        let p = planes(&mut r, w, h, false);
        let all: Vec<u32> = (0..w * h).map(|i| webp(&p, w, h, i % w, i / w)).collect();
        let y = yuv(&p, w, h, false, false);
        assert!(paint(&y, (w, h), &Solo) == all, "{w}x{h}");
        // Un pezzo qualunque è identico allo stesso pezzo dell'intero.
        for _ in 0..40 {
            let (x0, y0) = (r.to(w), r.to(h));
            let (pw, ph) = (1 + r.to(w - x0), 1 + r.to(h - y0));
            let stride = pw + r.to(5);
            let mut o = vec![7; stride * ph];
            y.paint((w, h), [x0, y0, pw, ph], &mut o, stride, &Solo);
            for (i, v) in o.iter().enumerate() {
                let want = if i % stride < pw { all[(y0 + i / stride) * w + x0 + i % stride] } else { 7 };
                assert_eq!(*v, want, "{w}x{h} pezzo {x0},{y0} {pw}x{ph}");
            }
        }
    }
}

/// La stessa cosa con i numeri reali: peso di ogni campione, media, colore.
fn exact(p: &[Vec<u8>; 3], w: usize, h: usize, size: (usize, usize), bt709: bool, full: bool) -> Vec<[f64; 3]> {
    let axis = |have: usize, half: usize, size: usize| -> Vec<Vec<f64>> {
        let r = (half as f64 / 2.0 / size as f64).max(1.0);
        let (reach, top) = if r < 2.0 { (r, r) } else { ((r + 1.0) / 2.0, 1.0) };
        let one = |x: usize| {
            let c = (x as f64 + 0.5) * half as f64 / 2.0 / size as f64 - 0.5;
            let mut k = vec![0.0; have];
            for i in (c - reach) as i64 - 2..=(c + reach) as i64 + 2 {
                k[i.clamp(0, have as i64 - 1) as usize] += (reach - (i as f64 - c).abs()).clamp(0.0, top);
            }
            let s: f64 = k.iter().sum();
            k.into_iter().map(|v| v / s).collect()
        };
        (0..size).map(one).collect()
    };
    let mut o = vec![[0.0; 3]; size.0 * size.1];
    for k in 0..3 {
        let (pw, ph, hw, hh) = if k == 0 { (w, h, 2 * w, 2 * h) } else { (w.div_ceil(2), h.div_ceil(2), w, h) };
        let (ax, ay) = (axis(pw, hw, size.0), axis(ph, hh, size.1));
        for (i, o) in o.iter_mut().enumerate() {
            let (kx, ky) = (&ax[i % size.0], &ay[i / size.0]);
            o[k] = (0..pw * ph).map(|j| p[k][j] as f64 * kx[j % pw] * ky[j / pw]).sum();
        }
    }
    let (kr, kb) = if bt709 { (0.2126, 0.0722) } else { (0.299, 0.114) };
    let kg = 1.0 - kr - kb;
    let (sy, sc, y0) = if full { (1.0, 1.0, 0.0) } else { (219.0 / 255.0, 224.0 / 255.0, 16.0) };
    o.into_iter()
        .map(|[y, u, v]| {
            let (y, u, v) = ((y - y0) / sy, (u - 128.0) / sc, (v - 128.0) / sc);
            [y + 2.0 * (1.0 - kr) * v, y - 2.0 * (kb * (1.0 - kb) * u + kr * (1.0 - kr) * v) / kg, y + 2.0 * (1.0 - kb) * u].map(|c| c.clamp(0.0, 255.0))
        })
        .collect()
}

#[test]
fn ogni_misura_vicina_ai_numeri_reali() {
    let mut r = Rng(2);
    let mut worst = [0.0f64; 2];
    for i in 0..260 {
        let (w, h) = (1 + r.to(70), 1 + r.to(50));
        let size = if i % 4 == 0 { (1 + r.to(12), 1 + r.to(9)) } else { (1 + r.to(120), 1 + r.to(80)) };
        let (soft, bt709, full) = (i % 2 == 0, i % 3 == 0, i % 5 == 0);
        let p = planes(&mut r, w, h, soft);
        if size == (w, h) {
            continue;
        }
        let got = paint(&yuv(&p, w, h, bt709, full), size, &Solo);
        for (a, b) in got.iter().zip(exact(&p, w, h, size, bt709, full)) {
            for c in 0..3 {
                let d = ((a >> (16 - 8 * c) & 255) as f64 - b[c]).abs();
                worst[soft as usize] = worst[soft as usize].max(d);
            }
        }
    }
    println!("scarto massimo: rumore {:.2}, sfumature {:.2}", worst[0], worst[1]);
    assert!(worst[0] < 4.0 && worst[1] < 2.0, "{worst:?}");
}

#[test]
fn i_grigi_restano_grigi_e_i_bianchi_bianchi() {
    for (bt709, full) in [(false, false), (true, false), (false, true), (true, true)] {
        let p = [(0..=255).collect::<Vec<u8>>(), vec![128; 128], vec![128; 128]];
        let y = Yuv { w: 256, h: 1, p: [&p[0], &p[1], &p[2]], s: [256, 128], bt709, full };
        for (i, v) in paint(&y, (256, 1), &Solo).into_iter().enumerate() {
            let [b, g, r, a] = v.to_le_bytes();
            let want = if full { i as f64 } else { ((i as f64 - 16.0) * 255.0 / 219.0).clamp(0.0, 255.0) };
            // libwebp arrotonda sei grigi con un'unità di verde in meno.
            assert!(a == 255 && r == b && r.abs_diff(g) <= (!bt709 && !full) as u8 && (r as f64 - want).abs() <= 1.0, "{i}: {v:08x}");
        }
    }
}

/// Più processori per davvero, a pezzi disordinati.
struct Four;
impl Team for Four {
    fn cores(&self) -> usize {
        4
    }
    fn each(&self, n: usize, f: &(dyn Fn(usize) + Sync)) {
        let next = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    if i >= n {
                        break;
                    }
                    f(i)
                });
            }
        });
    }
}

#[test]
fn pezzi_e_processori_non_cambiano_niente() {
    let mut r = Rng(3);
    let (w, h) = (321, 181);
    let p = planes(&mut r, w, h, false);
    let y = yuv(&p, w, h, true, false);
    let mut sum = 0xCBF2_9CE4_8422_2325u64;
    for size in [(321, 181), (640, 360), (1000, 700), (200, 113), (160, 90), (97, 55), (20, 11), (1, 1), (700, 20)] {
        let all = paint(&y, size, &Solo);
        assert!(all == paint(&y, size, &Four), "{size:?}");
        for _ in 0..12 {
            let (x0, y0) = (r.to(size.0), r.to(size.1));
            let (pw, ph) = (1 + r.to(size.0 - x0), 1 + r.to(size.1 - y0));
            let mut o = vec![0; pw * ph];
            y.paint(size, [x0, y0, pw, ph], &mut o, pw, &Four);
            assert!((0..pw * ph).all(|i| o[i] == all[(y0 + i / pw) * size.0 + x0 + i % pw]), "{size:?} {x0},{y0} {pw}x{ph}");
        }
        all.iter().for_each(|v| sum = (sum ^ *v as u64).wrapping_mul(0x100_0000_01B3));
    }
    // Uguale su ogni processore: SSE2, NEON e il ciclo semplice.
    assert_eq!(sum, 0x77b7_59f7_decc_0c3c);
}

#[test]
fn misure_sbagliate_non_fanno_niente() {
    let p = [vec![1; 64], vec![1; 16], vec![1; 16]];
    let y = yuv(&p, 8, 8, false, false);
    let mut o = [5; 100];
    y.paint((10, 10), [1, 0, 10, 10], &mut o, 10, &Solo);
    y.paint((10, 10), [0, 0, 10, 10], &mut o[..99], 10, &Solo);
    y.paint((10, 10), [0, 0, 10, 10], &mut o, 9, &Solo);
    y.paint((10, 10), [0, 0, 0, 10], &mut o, 10, &Solo);
    Yuv { h: 9, ..y }.paint((10, 10), [0, 0, 10, 10], &mut o, 10, &Solo);
    Yuv { w: 0, ..y }.paint((10, 10), [0, 0, 10, 10], &mut o, 10, &Solo);
    assert!(o == [5; 100]);
    // Riduzioni e ingrandimenti estremi.
    let p = planes(&mut Rng(4), 3000, 2, false);
    assert_eq!(paint(&yuv(&p, 3000, 2, false, false), (1, 1), &Solo).len(), 1);
    paint(&yuv(&p, 1, 1, false, false), (3000, 3), &Solo);
}
