//! Da testo a token e ritorno, con il vocabolario del modello: BPE sui byte (Llama 3, Qwen, SmolLM) e
//! SentencePiece (Llama 2, Mistral). Il testo di chi scrive non può mai diventare un token di controllo:
//! quelli li mette solo `chat`.

use alloc::{collections::BinaryHeap, string::String, vec, vec::Vec};
use core::cmp::Reverse;

use crate::gguf::{File, Strs, Val};
use crate::Error;

/// Come si spezza il testo prima di cercare i pezzi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Split {
    Gpt2,
    /// Come GPT-2, ma ogni cifra da sola.
    Smol,
    /// Al massimo tante cifre insieme.
    Llama3(usize),
}

enum Way {
    /// Coppie da unire in ordine di importanza, e i loro posti in ordine alfabetico.
    Bpe { merges: Strs, sorted: Vec<u32>, split: Split },
    Spm { scores: Vec<f32>, bytes: [u32; 256], space: bool },
}

pub struct Tok {
    words: Strs,
    kinds: Vec<i32>,
    sorted: Vec<u32>,
    way: Way,
    /// Token d'inizio, se va messo.
    pub bos: Option<u32>,
    /// Token che chiudono la risposta.
    pub stop: Vec<u32>,
}

fn order(s: &Strs) -> Vec<u32> {
    let mut v: Vec<u32> = (0..s.len() as u32).collect();
    // A parità vince il primo.
    v.sort_unstable_by(|a, b| s.get(*a as usize).cmp(s.get(*b as usize)).then(a.cmp(b)));
    v
}

fn find(s: &Strs, sorted: &[u32], w: &[u8]) -> Option<u32> {
    let i = sorted.partition_point(|&i| s.get(i as usize) < w);
    sorted.get(i).copied().filter(|&i| s.get(i as usize) == w)
}

/// I byte come li scrive GPT-2: quelli stampabili come sono, gli altri dopo U+0100.
fn glyph(b: u8) -> char {
    let plain = |b: u32| matches!(b, 33..=126 | 161..=172 | 174..=255);
    let b = b as u32;
    let c = if plain(b) { b } else { 256 + (0..b).filter(|&x| !plain(x)).count() as u32 };
    char::from_u32(c).unwrap_or(' ')
}

fn unglyph(c: char) -> Option<u8> {
    (0..=255u8).find(|&b| glyph(b) == c)
}

impl Tok {
    pub fn new(f: &mut File) -> Result<Tok, Error> {
        let int = |f: &File, k: &str| f.int(&alloc::format!("tokenizer.ggml.{k}"));
        let model = f.str("tokenizer.ggml.model").map(String::from).ok_or(Error::Broken)?;
        let pre = f.str("tokenizer.ggml.pre").map(String::from);
        let Some(Val::Strs(words)) = f.meta.remove("tokenizer.ggml.tokens") else { return Err(Error::Broken) };
        let kinds = match f.meta.remove("tokenizer.ggml.token_type") {
            Some(Val::Ints(v)) if v.len() == words.len() => v,
            None => vec![1; words.len()],
            _ => return Err(Error::Broken),
        };
        let sorted = order(&words);
        let way = match model.as_str() {
            "gpt2" => {
                let split = match pre.as_deref() {
                    Some("llama3" | "llama-v3" | "llama-bpe") => Split::Llama3(3),
                    Some("qwen2" | "deepseek-r1-qwen") => Split::Llama3(1),
                    Some("smollm") => Split::Smol,
                    Some("gpt-2") => Split::Gpt2,
                    p => return Err(Error::Unsupported(alloc::format!("vocabolario {}", p.unwrap_or("senza nome")))),
                };
                let Some(Val::Strs(merges)) = f.meta.remove("tokenizer.ggml.merges") else { return Err(Error::Broken) };
                Way::Bpe { sorted: order(&merges), merges, split }
            }
            "llama" => {
                let scores = match f.meta.remove("tokenizer.ggml.scores") {
                    Some(Val::Floats(v)) if v.len() == words.len() => v,
                    _ => return Err(Error::Broken),
                };
                let unk = int(f, "unknown_token_id").unwrap_or(0) as u32;
                let bytes = core::array::from_fn(|b| find(&words, &sorted, alloc::format!("<0x{b:02X}>").as_bytes()).unwrap_or(unk));
                Way::Spm { scores, bytes, space: f.bool("tokenizer.ggml.add_space_prefix").unwrap_or(true) }
            }
            m => return Err(Error::Unsupported(alloc::format!("vocabolario {m}"))),
        };
        let id = |k: &str| int(f, k).and_then(|v| u32::try_from(v).ok()).filter(|&v| (v as usize) < words.len());
        let bos = id("bos_token_id").filter(|_| f.bool("tokenizer.ggml.add_bos_token").unwrap_or(model == "llama"));
        let mut stop: Vec<u32> = ["eos_token_id", "eot_token_id"].into_iter().filter_map(id).collect();
        for w in ["<|eot_id|>", "<|im_end|>", "<|end_of_text|>", "<|endoftext|>", "</s>"] {
            stop.extend(find(&words, &sorted, w.as_bytes()).filter(|&t| kinds[t as usize] != 1));
        }
        stop.sort_unstable();
        stop.dedup();
        Ok(Tok { words, kinds, sorted, way, bos, stop })
    }

    pub fn len(&self) -> usize {
        self.words.len()
    }
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// Il token di controllo che si scrive così.
    pub fn special(&self, w: &str) -> Option<u32> {
        find(&self.words, &self.sorted, w.as_bytes()).filter(|&t| self.kinds[t as usize] != 1)
    }

    /// Testo di qualcuno: aggiunge i suoi token. `start`: è l'inizio di un discorso (SentencePiece ci mette
    /// uno spazio davanti).
    pub fn encode(&self, text: &str, start: bool, out: &mut Vec<u32>) {
        match &self.way {
            Way::Bpe { merges, sorted, split } => {
                let mut left = text;
                while !left.is_empty() {
                    let (word, rest) = left.split_at(cut(left, *split));
                    self.bpe(word, merges, sorted, out);
                    left = rest;
                }
            }
            Way::Spm { scores, bytes, space } => {
                if text.is_empty() {
                    return;
                }
                let mut s = String::with_capacity(text.len() + 8);
                if *space && start {
                    s.push('▁');
                }
                s.extend(text.chars().map(|c| if c == ' ' { '▁' } else { c }));
                self.spm(&s, scores, bytes, out);
            }
        }
    }

    fn bpe(&self, word: &str, merges: &Strs, order: &[u32], out: &mut Vec<u32>) {
        let s: String = word.bytes().map(glyph).collect();
        if let Some(t) = find(&self.words, &self.sorted, s.as_bytes()) {
            return out.push(t);
        }
        // Un pair in ordine: il più importante, il primo a sinistra. Le parole sono corte, ma non sempre:
        // con la coda anche una riga di mille caratteri costa poco.
        let rank = |a: &str, b: &str| {
            let mut k = String::with_capacity(a.len() + b.len() + 1);
            k.push_str(a);
            k.push(' ');
            k.push_str(b);
            find(merges, order, k.as_bytes()).map(Reverse)
        };
        for part in join(&s, rank) {
            match find(&self.words, &self.sorted, part.as_bytes()) {
                Some(t) => out.push(t),
                None => out.extend(part.chars().filter_map(|c| find(&self.words, &self.sorted, c.encode_utf8(&mut [0; 4]).as_bytes()))),
            }
        }
    }

    fn spm(&self, s: &str, scores: &[f32], bytes: &[u32; 256], out: &mut Vec<u32>) {
        /// Un punteggio in ordine: i NaN in fondo.
        #[derive(PartialEq, PartialOrd, Clone, Copy)]
        struct Score(f32);
        impl Eq for Score {}
        impl Ord for Score {
            fn cmp(&self, o: &Self) -> core::cmp::Ordering {
                self.0.total_cmp(&o.0)
            }
        }
        let rank = |a: &str, b: &str| {
            let mut k = String::with_capacity(a.len() + b.len());
            k.push_str(a);
            k.push_str(b);
            find(&self.words, &self.sorted, k.as_bytes()).map(|t| Score(scores[t as usize]))
        };
        for part in join(s, rank) {
            match find(&self.words, &self.sorted, part.as_bytes()) {
                Some(t) => out.push(t),
                None => out.extend(part.bytes().map(|b| bytes[b as usize])),
            }
        }
    }

    /// I byte di un token; niente per quelli di controllo.
    pub fn decode(&self, t: u32, out: &mut Vec<u8>) {
        let i = t as usize;
        if i >= self.words.len() || self.kinds[i] == 3 {
            return;
        }
        let w = self.words.get(i);
        match &self.way {
            Way::Bpe { .. } if self.kinds[i] == 1 => out.extend(core::str::from_utf8(w).unwrap_or("").chars().filter_map(unglyph)),
            Way::Spm { bytes, .. } if self.kinds[i] == 6 => out.extend(bytes.iter().position(|&b| b == t).map(|b| b as u8)),
            Way::Spm { .. } => out.extend(core::str::from_utf8(w).unwrap_or("").replace('▁', " ").bytes()),
            _ => out.extend_from_slice(w),
        }
    }
}

/// Unisce lettere vicine finché c'è una coppia che si può unire: ogni volta la migliore, a parità la prima a
/// sinistra.
fn join<'a, K: Ord + Copy>(s: &'a str, rank: impl Fn(&str, &str) -> Option<K>) -> Vec<&'a str> {
    #[derive(Clone, Copy)]
    struct Part {
        from: usize,
        to: usize,
        prev: usize,
        next: usize,
    }
    const END: usize = usize::MAX;
    let mut parts: Vec<Part> = s.char_indices().enumerate().map(|(i, (at, c))| Part { from: at, to: at + c.len_utf8(), prev: i.wrapping_sub(1), next: i + 1 }).collect();
    if let Some(l) = parts.last_mut() {
        l.next = END;
    }
    let mut heap = BinaryHeap::new();
    let pair = |p: &[Part], a: usize, heap: &mut BinaryHeap<(K, Reverse<usize>, usize, usize)>| {
        if a == END || p[a].next == END {
            return;
        }
        let (l, r) = (p[a], p[p[a].next]);
        if let Some(k) = rank(&s[l.from..l.to], &s[r.from..r.to]) {
            heap.push((k, Reverse(a), l.next, r.to));
        }
    };
    (0..parts.len()).for_each(|i| pair(&parts, i, &mut heap));
    while let Some((_, Reverse(a), b, to)) = heap.pop() {
        // Una coppia vecchia: uno dei due nel frattempo si è unito ad altri.
        if parts[a].from == parts[a].to || parts[a].next != b || parts[b].to != to {
            continue;
        }
        (parts[a].to, parts[a].next) = (to, parts[b].next);
        parts[b].to = parts[b].from;
        if parts[a].next != END {
            let n = parts[a].next;
            parts[n].prev = a;
        }
        pair(&parts, parts[a].prev, &mut heap);
        pair(&parts, a, &mut heap);
    }
    parts.iter().filter(|p| p.from != p.to).map(|p| &s[p.from..p.to]).collect()
}

fn letter(c: char) -> bool {
    c.is_alphabetic()
}

/// Byte della prima parola di `s`, che non è vuoto.
fn cut(s: &str, split: Split) -> usize {
    let len = |f: &dyn Fn(char) -> bool, s: &str| s.char_indices().find(|(_, c)| !f(*c)).map_or(s.len(), |(i, _)| i);
    let number = |c: char| c.is_numeric() && !letter(c);
    let other = |c: char| !c.is_whitespace() && !letter(c) && !number(c);
    let first = s.chars().next().unwrap_or(' ');
    let any_case = matches!(split, Split::Llama3(_));
    // 's 't 're 've 'm 'll 'd
    if first == '\'' {
        for w in ["'s", "'t", "'re", "'ve", "'m", "'ll", "'d"] {
            if s.get(..w.len()).is_some_and(|p| p == w || any_case && p.eq_ignore_ascii_case(w)) {
                return w.len();
            }
        }
    }
    let after = &s[first.len_utf8()..];
    let lead = match split {
        Split::Llama3(_) => !letter(first) && !number(first) && first != '\r' && first != '\n',
        _ => first == ' ',
    };
    if letter(first) {
        return len(&letter, s);
    }
    if lead && after.starts_with(letter) {
        return first.len_utf8() + len(&letter, after);
    }
    match split {
        Split::Llama3(max) if number(first) => return s.char_indices().take_while(|(_, c)| number(*c)).take(max).last().map_or(1, |(i, c)| i + c.len_utf8()),
        Split::Smol if number(first) => return first.len_utf8(),
        Split::Gpt2 if number(first) => return len(&number, s),
        Split::Gpt2 if first == ' ' && after.starts_with(number) => return 1 + len(&number, after),
        _ => {}
    }
    let sp = (first == ' ' && after.starts_with(other)) as usize;
    if sp == 1 || other(first) {
        let n = sp + len(&other, &s[sp..]);
        let more = if matches!(split, Split::Llama3(_)) { len(&|c| c == '\r' || c == '\n', &s[n..]) } else { 0 };
        return n + more;
    }
    // Solo spazi, da qui.
    let n = len(&char::is_whitespace, s);
    if matches!(split, Split::Llama3(_)) {
        if let Some(i) = s[..n].rfind(['\r', '\n']) {
            return i + 1;
        }
    }
    // L'ultimo spazio va con la parola dopo.
    match s[..n].char_indices().last() {
        Some((i, _)) if n < s.len() && i > 0 => i,
        _ => n,
    }
}
