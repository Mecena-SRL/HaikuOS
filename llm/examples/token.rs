//! Confronto dei token con i file di prova di llama.cpp: `cargo run --example token ggml-vocab-x.gguf...`
//! (accanto servono `.inp`, i testi, e `.out`, i token giusti).
use haiku_llm::{gguf::File, tok::Tok};

fn main() {
    for path in std::env::args().skip(1) {
        let data = std::fs::read(&path).unwrap();
        let t0 = std::time::Instant::now();
        let mut f = File::open(&mut &data[..]).unwrap();
        let t = Tok::new(&mut f).unwrap();
        let ms = t0.elapsed().as_millis();
        let texts = std::fs::read_to_string(path.clone() + ".inp").unwrap();
        let outs = std::fs::read_to_string(path.clone() + ".out").unwrap();
        let (mut good, mut all) = (0, 0);
        for (text, want) in texts.split("\n__ggml_vocab_test__\n").zip(outs.lines()) {
            let want: Vec<u32> = want.split_whitespace().map(|n| n.parse().unwrap()).collect();
            let mut got = vec![];
            t.encode(text, true, &mut got);
            all += 1;
            let mut back = vec![];
            got.iter().for_each(|&i| t.decode(i, &mut back));
            let back = String::from_utf8_lossy(&back).into_owned();
            let back = if path.contains("spm") { back.strip_prefix(' ').unwrap_or(&back).to_string() } else { back };
            if got == want && back == text {
                good += 1;
            } else {
                println!("  {text:?}\n    {got:?}\n    {want:?}\n    {back:?}");
            }
        }
        println!("{}: {good} su {all}, {} parole, aperto in {ms} ms", path.rsplit('/').next().unwrap(), t.len());
    }
}
