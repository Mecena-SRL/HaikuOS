//! Il suono arrivato alle cuffie finte di `test-usb-radio.sh`, musica o voce: una nota a 1 kHz, che deve essere intera.
//! Dice quanto dura e quanti campioni non somigliano a quelli di dieci giri prima (salti, vuoti, blocchi persi).
//!     cargo run --release --example cuffie -- suono.sbc|suono.aac|suono.pcm [ms]
//! Coi ms si guarda solo la prima nota, lunga così: dietro può esserci già l'inizio di un'altra.
//! E la nota che esce dal loro microfono, a 800 Hz: `-- microfono CARTELLA` scrive `microfono.sbc` e `microfono.pcm`.

#[path = "../tests/cuffia/mod.rs"]
#[allow(dead_code)]
mod cuffia;

use haudio::sbc::{Conf, Sbc, VOICE_FRAMES};
use prisma::audio::aac::AacDecoder;

fn mic(to: &str) {
    let note = |i: usize, rate: f64| (i as f64 * 800.0 / rate * std::f64::consts::TAU).sin() * 0.5;
    let mut enc = Sbc::new(Conf::VOICE);
    let blocks: Vec<u8> = (0..110)
        .flat_map(|k| {
            let pcm: Vec<i32> = (0..VOICE_FRAMES).map(|i| (note(k * VOICE_FRAMES + i, 16e3) * 2f64.powi(31)) as i32).collect();
            let mut b = vec![0; Conf::VOICE.bytes()];
            enc.frame(&pcm, &mut b);
            b
        })
        // I primi hanno l'attacco del filtro: senza, si può ripetere all'infinito.
        .skip(10 * Conf::VOICE.bytes())
        .collect();
    std::fs::write(format!("{to}/microfono.sbc"), blocks).unwrap();
    std::fs::write(format!("{to}/microfono.pcm"), (0..8000).flat_map(|i| ((note(i, 8e3) * 32768.0) as i16).to_le_bytes()).collect::<Vec<u8>>()).unwrap();
}

/// Quanto dura la nota, e quanti campioni sono storti.
fn note(pcm: &[f64], rate: usize) -> String {
    let loud = |v: &f64| v.abs() > 0.1;
    let Some(a) = pcm.iter().position(loud) else { panic!("silenzio") };
    let most = std::env::args().nth(2).map_or(pcm.len(), |ms| a + (ms.parse::<usize>().unwrap() + 20) * rate / 1000);
    let pcm = &pcm[..most.min(pcm.len())];
    let z = pcm.iter().rposition(loud).unwrap();
    // Dieci giri; ai bordi i filtri hanno una coda.
    let n = rate / 100;
    let bad = (a + n + 96..z - 96).filter(|&i| (pcm[i] - pcm[i - n]).abs() > 0.02).count();
    format!("nota di {} ms, campioni storti {bad}", (z - a) * 1000 / rate)
}

fn main() {
    let arg = |i| std::env::args().nth(i).expect("cuffie suono.sbc");
    if arg(1) == "microfono" {
        return mic(&arg(2));
    }
    let b = std::fs::read(arg(1)).unwrap();
    if arg(1).ends_with(".pcm") {
        let pcm: Vec<f64> = b.chunks_exact(2).map(|x| i16::from_le_bytes([x[0], x[1]]) as f64 / 32768.0).collect();
        return println!("8000 Hz: {}", note(&pcm, 8000));
    }
    if arg(1).ends_with(".aac") {
        let (mut at, mut out, mut dec) = (0, Vec::new(), None);
        while at < b.len() {
            let n = u16::from_be_bytes([b[at], b[at + 1]]) as usize;
            let (asc, data) = cuffia::latm(&b[at + 2..][..n]).unwrap_or_else(|| panic!("messaggio rovinato al byte {at}"));
            dec.get_or_insert_with(|| AacDecoder::new(&asc).unwrap()).decode(&data, &mut out).expect("blocco rovinato");
            at += 2 + n;
        }
        let d = dec.expect("nessun suono");
        let pcm: Vec<f64> = out.iter().step_by(d.channels as usize).map(|v| *v as f64 / 2f64.powi(31)).collect();
        return println!("{} Hz AAC, {} kbit/s: {}", d.rate, b.len() * 8 / (pcm.len() * 1000 / d.rate as usize), note(&pcm, d.rate as usize));
    }
    let (mut r, mut at, mut pcm, mut how) = (cuffia::Reader::new(), 0, Vec::new(), None);
    while at < b.len() {
        let Some((c, v, n)) = r.frame(&b[at..]) else { panic!("blocco rovinato al byte {at}") };
        pcm.extend(v.chunks(c.ch()).map(|f| f[0]));
        how = Some(c);
        at += n;
    }
    let c = how.expect("nessun suono");
    println!("{} Hz {:?} bitpool {}: {}", c.rate, c.mode, c.bitpool, note(&pcm, c.rate as usize));
}
