//! `brano [file.wav]`: suona «Vento di mare» su file e dice quanto pesa il motore. `brano tracce`: quanto
//! è forte ogni traccia da sola, sezione per sezione (dB, media e punta).
use suite::diapason::{render_song, vento};

fn main() {
    let s = vento::brano();
    if std::env::args().nth(1).as_deref() == Some("tracce") {
        std::thread::scope(|g| (0..s.tracks.len()).for_each(|t| drop(g.spawn({
            let mut s = s.clone();
            move || {
                s.tracks[t].solo = true;
                let (p, db) = (render_song(&s), |x: f64| 20.0 * x.max(1e-6).log10());
                let q = |bar: u32| (s.ms(bar * s.bar()) as usize * p.rate as usize / 1000 * 2).min(p.data.len());
                let v: Vec<String> = s.markers.iter().map(|m| {
                    let x = &p.data[q(m.at)..q(m.at + m.len)];
                    let (som, max) = x.iter().fold((0.0, 0.0f64), |(s, m), &v| (s + (v as f64 / 32768.0).powi(2), m.max((v as f64 / 32768.0).abs())));
                    format!("{:4.0}/{:<4.0}", db((som / x.len() as f64).sqrt()), db(max))
                }).collect();
                println!("{:12} {}", s.tracks[t].name, v.join(" "));
            }
        }))));
        return;
    }
    let t = std::time::Instant::now();
    let p = render_song(&s);
    let (ms, dura) = (t.elapsed().as_millis(), p.data.len() as f64 / p.channels as f64 / p.rate as f64);
    println!("{} tracce, {dura:.0} s di musica in {ms} ms: {:.1} volte il tempo vero", s.tracks.len(), dura * 1000.0 / ms as f64);
    if let Some(f) = std::env::args().nth(1) {
        let mut b = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0".to_vec();
        let (ch, n) = (p.channels as u32, p.data.len() as u32 * 2);
        b[4..8].copy_from_slice(&(36 + n).to_le_bytes());
        b.extend((ch as u16).to_le_bytes());
        [p.rate, p.rate * ch * 2, ch * 2 | 16 << 16].iter().for_each(|x| b.extend(x.to_le_bytes()));
        b.extend(b"data");
        b.extend(n.to_le_bytes());
        p.data.iter().for_each(|x| b.extend(x.to_le_bytes()));
        std::fs::write(f, b).unwrap();
    }
}
