//! `IA_VOCE=cartella cargo test --release --test ascolto`: la cartella ha i tre file di `scarica.sh` e `prova.wav`
//! (16 bit, un canale). Senza la variabile non fa niente.
use haiku_ia::ascolto::{Ascolto, HZ};
use haiku_ia::Team;

struct Fili;
impl Team for Fili {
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
                    f(i);
                });
            }
        });
    }
}

#[test]
fn ascolta_la_frase_di_prova() {
    let Ok(dir) = std::env::var("IA_VOCE") else { return };
    let read = |n: &str| std::fs::read(format!("{dir}/{n}")).unwrap();
    let (enc, dec, voc) = (read("ascolto-codifica-base.onnx"), read("ascolto-scrivi-base.onnx"), read("ascolto-vocabolario-base.json"));
    let ascolto = Ascolto::new(&enc, &dec, core::str::from_utf8(&voc).unwrap()).expect("modelli");
    let wav = read("prova.wav");
    let rate = u32::from_le_bytes(wav[24..28].try_into().unwrap()) as usize;
    let s: Vec<f32> = wav[44..].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect();
    let s = haiku_ia::ascolto::a_16k(&s, rate);
    let t = std::time::Instant::now();
    let mut f = ascolto.finestra(&s, &Fili).expect("codifica");
    eprintln!("codifica {:?}", t.elapsed());
    let mut testo = String::new();
    while ascolto.passo(&mut f, &mut testo, &Fili).expect("passo") {}
    eprintln!("{:?}: {testo}", t.elapsed());
    for atteso in ["sistema", "appuntamento", "Marco"] {
        assert!(testo.contains(atteso), "manca «{atteso}»");
    }
}
