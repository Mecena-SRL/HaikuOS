//! Il suono arrivato alle cuffie finte di `test-usb-radio.sh`: una nota a 1 kHz, che deve essere intera.
//! Dice quanto dura e quanti campioni non somigliano a quelli di dieci giri prima (salti, vuoti, blocchi persi).
//!     cargo run --release --example cuffie -- suono.sbc

#[path = "../tests/cuffia/mod.rs"]
#[allow(dead_code)]
mod cuffia;

fn main() {
    let b = std::fs::read(std::env::args().nth(1).expect("cuffie suono.sbc")).unwrap();
    let (mut r, mut at, mut pcm, mut how) = (cuffia::Reader::new(), 0, Vec::new(), None);
    while at < b.len() {
        let Some((c, v, n)) = r.frame(&b[at..]) else { panic!("blocco rovinato al byte {at}") };
        pcm.extend(v.chunks(c.ch()).map(|f| f[0]));
        how = Some(c);
        at += n;
    }
    let c = how.expect("nessun suono");
    let loud = |v: &f64| v.abs() > 0.1;
    let (Some(a), Some(z)) = (pcm.iter().position(loud), pcm.iter().rposition(loud)) else { panic!("silenzio") };
    // Dieci giri; ai bordi i filtri hanno una coda.
    let n = c.rate as usize / 100;
    let bad = (a + n + 96..z - 96).filter(|&i| (pcm[i] - pcm[i - n]).abs() > 0.02).count();
    println!("{} Hz {:?} bitpool {}: nota di {} ms, campioni storti {bad}", c.rate, c.mode, c.bitpool, (z - a) * 1000 / c.rate as usize);
}
