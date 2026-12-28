//! Tokenizer BPE a byte (tipo GPT-2) con le regole di taglio di Qwen3.5.
use crate::gguf::{Gguf, Value};
use alloc::{collections::BTreeMap, string::String, vec::Vec};

pub struct Tokenizer<'a> {
    words: Vec<&'a str>,
    ids: BTreeMap<&'a str, u32>,
    rank: BTreeMap<(&'a str, &'a str), u32>,
    /// Segnaposto come `<|im_end|>`: nel testo valgono un token solo.
    special: Vec<(&'a str, u32)>,
    pub eos: u32,
}

/// La tavola byte → carattere di GPT-2.
fn glyph(b: u8) -> char {
    let plain = |b: u8| matches!(b, b'!'..=b'~' | 0xa1..=0xac | 0xae..=0xff);
    if plain(b) {
        return b as char;
    }
    let n = (0..b).filter(|&c| !plain(c)).count() as u32;
    char::from_u32(256 + n).unwrap_or('?')
}
fn byte(c: char) -> u8 {
    (0..=255).find(|&b| glyph(b) == c).unwrap_or(b'?')
}

#[derive(PartialEq)]
enum Class {
    Space,
    Letter,
    Number,
    Other,
}
fn class(c: char) -> Class {
    if c.is_whitespace() {
        Class::Space
    } else if c.is_numeric() {
        Class::Number
    } else if c.is_alphabetic() || matches!(c as u32, 0x300..=0x36f | 0x1ab0..=0x1aff | 0x1dc0..=0x1dff | 0x20d0..=0x20ff | 0xfe20..=0xfe2f) {
        Class::Letter
    } else {
        Class::Other
    }
}

/// Lunghezza (in caratteri) del prossimo pezzo, nello stesso ordine dell'espressione di Qwen.
fn piece(s: &[char]) -> usize {
    use Class::*;
    let run = |from: usize, ok: &dyn Fn(char) -> bool| from + s[from..].iter().take_while(|&&c| ok(c)).count();
    let at = |i: usize| s.get(i).map(|&c| class(c));
    let newline = |c: char| c == '\r' || c == '\n';
    if s[0] == '\'' {
        let next = |i: usize| s.get(i).map(|c| c.to_ascii_lowercase());
        match (next(1), next(2)) {
            (Some('r'), Some('e')) | (Some('v'), Some('e')) | (Some('l'), Some('l')) => return 3,
            (Some('s' | 't' | 'm' | 'd'), _) => return 2,
            _ => {}
        }
    }
    let letters = |i: usize| run(i, &|c| class(c) == Letter);
    if at(0) == Some(Letter) {
        return letters(0);
    }
    if !newline(s[0]) && at(0) != Some(Number) && at(1) == Some(Letter) {
        return letters(1);
    }
    if at(0) == Some(Number) {
        return 1;
    }
    let other = usize::from(s[0] == ' ');
    if at(other) == Some(Other) {
        return run(run(other, &|c| class(c) == Other), &newline);
    }
    let end = run(0, &|c| c.is_whitespace());
    if let Some(last) = s[..end].iter().rposition(|&c| newline(c)) {
        return last + 1;
    }
    if end < s.len() && end > 1 {
        end - 1
    } else {
        end
    }
}

impl<'a> Tokenizer<'a> {
    pub fn new(g: &Gguf<'a>) -> Option<Self> {
        let text = |v: &Value<'a>| match v {
            Value::Str(s) => Some(*s),
            _ => None,
        };
        let words: Vec<&str> = g.array("tokenizer.ggml.tokens")?.iter().map(text).collect::<Option<_>>()?;
        let ids = words.iter().enumerate().map(|(i, w)| (*w, i as u32)).collect();
        let merges = g.array("tokenizer.ggml.merges")?.iter().enumerate();
        let rank = merges.filter_map(|(i, v)| Some((text(v)?.split_once(' ')?, i as u32))).collect();
        let kinds = g.array("tokenizer.ggml.token_type")?;
        let mut special: Vec<(&str, u32)> = kinds.iter().enumerate().filter(|(_, k)| matches!(k, Value::Int(3 | 4))).map(|(i, _)| (words[i], i as u32)).filter(|(w, _)| w.starts_with('<')).collect();
        special.sort_by_key(|s| core::cmp::Reverse(s.0.len()));
        Some(Tokenizer { words, ids, rank, special, eos: g.int("tokenizer.ggml.eos_token_id")? as u32 })
    }

    pub fn len(&self) -> usize {
        self.words.len()
    }
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }
    pub fn id(&self, word: &str) -> Option<u32> {
        self.ids.get(word).copied()
    }

    /// `special`: i segnaposto valgono come tali. Solo per il testo scritto dal sistema, mai per quello di file,
    /// pagine o persone: altrimenti un documento potrebbe fingersi un'istruzione.
    pub fn encode(&self, mut text: &str, special: bool, out: &mut Vec<u32>) {
        while !text.is_empty() {
            let found = special
                .then(|| text.match_indices('<').find_map(|(i, _)| Some((i, *self.special.iter().find(|s| text[i..].starts_with(s.0))?))))
                .flatten();
            let (plain, rest, id) = match found {
                Some((i, (w, id))) => (&text[..i], &text[i + w.len()..], Some(id)),
                None => (text, "", None),
            };
            let chars: Vec<char> = plain.chars().collect();
            let mut i = 0;
            while i < chars.len() {
                let n = piece(&chars[i..]);
                self.word(&chars[i..i + n], out);
                i += n;
            }
            out.extend(id);
            text = rest;
        }
    }

    fn word(&self, chars: &[char], out: &mut Vec<u32>) {
        let mapped: String = chars.iter().collect::<String>().bytes().map(glyph).collect();
        let mut cuts: Vec<usize> = mapped.char_indices().map(|(i, _)| i).chain([mapped.len()]).collect();
        while cuts.len() > 2 {
            let best = (0..cuts.len() - 2)
                .filter_map(|i| Some((*self.rank.get(&(&mapped[cuts[i]..cuts[i + 1]], &mapped[cuts[i + 1]..cuts[i + 2]]))?, i)))
                .min();
            let Some((_, i)) = best else { break };
            cuts.remove(i + 1);
        }
        out.extend(cuts.windows(2).filter_map(|w| self.id(&mapped[w[0]..w[1]])));
    }

    /// Aggiunge a `out` i byte del token (un carattere può stare a cavallo di due token).
    pub fn decode(&self, id: u32, out: &mut Vec<u8>) {
        let Some(&w) = self.words.get(id as usize) else { return };
        if self.special.iter().any(|s| s.1 == id) {
            out.extend_from_slice(w.as_bytes());
        } else {
            out.extend(w.chars().map(byte));
        }
    }
}
