//! Un WAV a 16 bit in AAC e ritorno, per sentire e misurare il codificatore:
//!     cargo run --release --example aac -- in.wav fuori.wav KBIT [BYTE PER BLOCCO]
use prisma::audio::aac::{enc::*, AacDecoder};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let f = std::fs::read(&a[1]).expect("wav");
    let at = f.windows(4).position(|w| w == b"data").expect("dati") + 8;
    let (ch, rate) = (u16::from_le_bytes([f[22], f[23]]), u32::from_le_bytes(f[24..28].try_into().unwrap()));
    let pcm: Vec<i32> = f[at..].chunks_exact(2).map(|b| (i16::from_le_bytes([b[0], b[1]]) as i32) << 16).collect();
    let mut e = AacEncoder::new(rate, ch, a[3].parse().unwrap()).unwrap();
    if let Some(n) = a.get(4) {
        e.at_most(n.parse().unwrap());
    }
    let (n, mut packets, mut most, mut steps, mut slow) = (ch as usize, Vec::new(), 0.0f64, 0, 0.0f64);
    let t0 = std::time::Instant::now();
    for b in pcm.chunks(1024 * n) {
        let t = std::time::Instant::now();
        e.push(b);
        let mut k = 1;
        loop {
            let s = std::time::Instant::now();
            let done = e.step();
            slow = slow.max(s.elapsed().as_secs_f64());
            if done {
                break;
            }
            k += 1;
        }
        steps = steps.max(k);
        most = most.max(t.elapsed().as_secs_f64());
        packets.push(e.data().to_vec());
    }
    let s = t0.elapsed().as_secs_f64();
    let mut d = AacDecoder::new(&e.track().codec_private).unwrap();
    let mut out = Vec::new();
    packets.iter().for_each(|p| d.decode(p, &mut out).unwrap());
    let bytes: usize = packets.iter().map(|p| p.len()).sum();
    println!(
        "{:.0} kbit/s, il più lungo {} byte; {:.0} µs a blocco (al più {:.0}), {steps} pezzi, il più lento {:.0} µs",
        bytes as f64 * 8.0 * rate as f64 / 1024e3 / packets.len() as f64,
        packets.iter().map(|p| p.len()).max().unwrap(),
        s * 1e6 / packets.len() as f64,
        most * 1e6,
        slow * 1e6
    );
    let mut w = f[..at].to_vec();
    let body: Vec<u8> = out[DELAY * n..].iter().flat_map(|v| ((v.saturating_add(1 << 15) >> 16) as i16).to_le_bytes()).collect();
    w[at - 4..].copy_from_slice(&(body.len() as u32).to_le_bytes());
    w.extend(body);
    std::fs::write(&a[2], w).unwrap();
}
