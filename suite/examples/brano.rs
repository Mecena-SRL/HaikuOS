//! `brano [file.wav]`: suona «Vento di mare» su file e dice quanto pesa il motore. `brano tracce`: quanto
//! è forte ogni traccia da sola, sezione per sezione (dB, media e punta). Con `SUONI=cartella` suonano
//! gli strumenti registrati preparati da `suite/suoni/fai.py`.
use suite::diapason::{render_with, vento, Bank, Sampler};

fn main() {
    let (mut s, mut bank) = (vento::brano(), Bank::new());
    if let Ok(dir) = std::env::var("SUONI") {
        for t in &mut s.tracks {
            let (name, path) = (t.name.clone(), format!("{dir}/{}.sfz", t.name.to_lowercase()));
            if std::fs::exists(&path).unwrap() {
                t.sampler = Some(name.clone());
                s.samplers.push(Sampler { name, path, preset: 0, root: 0, looped: false });
            }
        }
        // La voce registrata non c'è: la melodia va al flauto, un'ottava sopra.
        let v = s.tracks.iter().position(|t| t.name == "Voce").unwrap();
        (0..s.tracks[v].regions.len()).for_each(|r| s.transpose(v, r, 12));
        s.tracks[v].sampler = Some("Flauto".into());
        s.samplers.push(Sampler { name: "Flauto".into(), path: format!("{dir}/flauto.sfz"), preset: 0, root: 0, looped: false });
        let t = std::time::Instant::now();
        bank.prepare(&s, &mut |p| std::fs::read(p).ok());
        println!("{} strumenti registrati letti in {} ms, mancano {:?}", s.samplers.len(), t.elapsed().as_millis(), bank.missing);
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
