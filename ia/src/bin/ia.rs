//! `ia MODELLO.gguf [domanda]`: risponde, o apre la chat. Variabili: `IA_CORE`, `IA_TEMP`.
use haiku_ia::{gguf::Gguf, Model, Session, Team, Tokenizer};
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

fn pick(scores: &[f32], temp: f32, seed: &mut u64) -> u32 {
    let mut order: Vec<(u32, f32)> = scores.iter().enumerate().map(|(i, &s)| (i as u32, s)).collect();
    order.sort_by(|a, b| b.1.total_cmp(&a.1));
    if temp <= 0.0 {
        return order[0].0;
    }
    order.truncate(40);
    let top = order[0].1;
    order.iter_mut().for_each(|o| o.1 = ((o.1 - top) / temp).exp());
    let sum: f32 = order.iter().map(|o| o.1).sum();
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    let mut at = (*seed >> 40) as f32 / (1u64 << 24) as f32 * sum;
    order.iter().find(|o| {
        at -= o.1;
        at <= 0.0
    }).unwrap_or(&order[0]).0
}

struct Chat<'a> {
    model: Model<'a>,
    tok: Tokenizer<'a>,
    session: Session,
    team: Threads,
    temp: f32,
    seed: u64,
}

impl Chat<'_> {
    fn ask(&mut self, question: &str) {
        let mut ids = Vec::new();
        let close = if self.session.len == 0 { "" } else { "<|im_end|>\n" };
        self.tok.encode(&format!("{close}<|im_start|>user\n"), true, &mut ids);
        self.tok.encode(question, false, &mut ids);
        self.tok.encode("<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n", true, &mut ids);
        let start = std::time::Instant::now();
        let mut scores = Vec::new();
        for part in ids.chunks(32) {
            scores = self.model.eval(&mut self.session, part, &self.team);
        }
        let read = start.elapsed().as_secs_f32();
        let start = std::time::Instant::now();
        let (mut bytes, mut shown, mut count) = (Vec::new(), 0, 0);
        // ponytail: tetto fisso; compattazione nel passo 2 del piano.
        while self.session.len < 8192 && count < 1024 {
            let t = pick(&scores, self.temp, &mut self.seed);
            if t == self.tok.eos {
                break;
            }
            self.tok.decode(t, &mut bytes);
            count += 1;
            let ready = match std::str::from_utf8(&bytes[shown..]) {
                Ok(s) => s.len(),
                Err(e) => e.valid_up_to() + e.error_len().unwrap_or(0),
            };
            print!("{}", String::from_utf8_lossy(&bytes[shown..shown + ready]));
            shown += ready;
            let _ = std::io::stdout().flush();
            scores = self.model.eval(&mut self.session, &[t], &self.team);
        }
        println!();
        eprintln!("[letti {} in {read:.1} s, scritti {count} a {:.1}/s]", ids.len(), count as f32 / start.elapsed().as_secs_f32());
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("uso: ia MODELLO.gguf [domanda]");
    let question = args.collect::<Vec<_>>().join(" ");
    let file = std::fs::read(&path).expect("modello illeggibile");
    let g = Gguf::parse(&file).expect("GGUF non valido");
    let var = |k: &str| std::env::var(k).ok().and_then(|v| v.parse().ok());
    let cores = var("IA_CORE").unwrap_or(std::thread::available_parallelism().map_or(1, |n| n.get()) as f32);
    let model = Model::new(&g).expect("modello non supportato (serve qwen35)");
    let session = model.session();
    let mut chat = Chat { tok: Tokenizer::new(&g).expect("tokenizer mancante"), model, session, team: Threads(cores as usize), temp: var("IA_TEMP").unwrap_or(0.7), seed: 0x9e37_79b9 };
    if !question.is_empty() {
        return chat.ask(&question);
    }
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        chat.ask(&line);
    }
}
