//! `ia MODELLO.gguf [domanda]`: risponde, o apre la chat. Variabili: `IA_CORE`, `IA_TEMP`, `IA_CONTESTO`.
use haiku_ia::{chat::Da, gguf::Gguf, Chat, Model, Team, Tokenizer};
use std::io::{BufRead, Write};

/// Processori presi a ogni lavoro. ponytail: fili nuovi ogni volta; una squadra fissa se il profilo lo chiede.
struct Threads(usize);
impl Team for Threads {
    fn cores(&self) -> usize {
        self.0
    }
    fn each(&self, n: usize, f: &(dyn Fn(usize) + Sync)) {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let work = || loop {
            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if i >= n {
                break;
            }
            f(i);
        };
        std::thread::scope(|s| {
            for _ in 1..self.0.min(n) {
                s.spawn(work);
            }
            work();
        });
    }
}

fn ask(chat: &mut Chat, question: &str, team: &Threads) {
    let (start, before) = (std::time::Instant::now(), chat.session.len);
    let reply = chat.chiedi(Da::Utente, question, team, &mut |s| {
        print!("{s}");
        let _ = std::io::stdout().flush();
    });
    println!();
    match reply {
        Ok(_) => eprintln!("[contesto {} → {} token, {:.1} s]", before, chat.session.len, start.elapsed().as_secs_f32()),
        Err(_) => eprintln!("messaggio troppo lungo per il contesto"),
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("uso: ia MODELLO.gguf [domanda]");
    let question = args.collect::<Vec<_>>().join(" ");
    let file = std::fs::read(&path).expect("modello illeggibile");
    let g = Gguf::parse(&file).expect("GGUF non valido");
    let var = |k: &str| std::env::var(k).ok().and_then(|v| v.parse().ok());
    let team = Threads(var("IA_CORE").map_or(std::thread::available_parallelism().map_or(1, |n| n.get()), |v: f32| v as usize));
    let model = Model::new(&g).expect("modello non supportato (serve qwen35)");
    let tok = Tokenizer::new(&g).expect("tokenizer mancante");
    let mut chat = Chat::new(&model, &tok, "Sei l'assistente di HaikuOS. Rispondi nella lingua di chi scrive. Se non sai una cosa, dillo.", &[]);
    chat.temp = var("IA_TEMP").unwrap_or(0.7);
    chat.limite = var("IA_CONTESTO").map_or(8192, |v| v as usize);
    if !question.is_empty() {
        return ask(&mut chat, &question, &team);
    }
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        ask(&mut chat, &line, &team);
    }
}
