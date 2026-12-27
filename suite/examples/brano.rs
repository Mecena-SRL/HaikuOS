//! `brano [file.wav]`: suona «Vento di mare» su file e dice quanto pesa il motore. `brano tracce`: quanto
//! è forte ogni traccia da sola, sezione per sezione (dB, media e punta). Con `SUONI=cartella` suonano
//! gli strumenti registrati preparati da `suite/suoni/fai.py`; con `MODELLO=nome` un modello invece del brano,
//! con `CARATTERE=0..3` uno dei quattro caratteri.
use suite::diapason::{gen, render_with, vento, Bank};

fn main() {
    let modello = std::env::var("MODELLO").ok();
    let (mut s, mut bank) = (modello.map_or_else(vento::brano, |m| gen::template(&m)), Bank::new());
    if let Some(k) = std::env::var("CARATTERE").ok().and_then(|k| k.parse().ok()) {
        s.dai_carattere(k, 60);
    }
    if let Ok(dir) = std::env::var("SUONI") {
        let (t, mut read) = (std::time::Instant::now(), |p: &str| std::fs::read(format!("{dir}/{p}")).ok());
        bank.record(&s, None, &mut read);
        let n = bank.left();
        while bank.step(&mut read).is_some() {}
        // Più tasti e più tracce possono usare lo stesso campione: si conta una volta.
        let mut pcm: Vec<_> = s.tracks.iter().filter_map(|t| bank.zones(t)).flat_map(|z| z.iter().map(|z| (z.pcm.data.as_ptr(), z.pcm.data.len() * 2)).collect::<Vec<_>>()).collect();
        pcm.sort_unstable();
        pcm.dedup();
        let peso: usize = pcm.iter().map(|p| p.1).sum();
        println!("{n} campioni aperti in {} ms, {} MB in memoria", t.elapsed().as_millis(), peso >> 20);
    }
    if std::env::args().nth(1).as_deref() == Some("tracce") {
        std::thread::scope(|g| (0..s.tracks.len()).for_each(|t| drop(g.spawn({
            let (mut s, mut bank) = (s.clone(), bank.clone());
            move || {
                s.tracks[t].solo = true;
                let (p, db) = (render_with(&s, 44_100, &mut bank), |x: f64| 20.0 * x.max(1e-6).log10());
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
    let p = render_with(&s, 44_100, &mut bank);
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
