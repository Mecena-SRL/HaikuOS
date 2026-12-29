//! Cuore Markdown di HaikuOS (docs/appunti.md). Il testo resta Markdown puro: qui si legge in
//! blocchi piatti, ognuno con la sua posizione nel sorgente (`Block::at`), così la «scrittura viva»
//! disegna tutto formattato tranne il blocco sotto il cursore. CommonMark per il giusto, più GFM
//! (tabelle, task, barrato, collegamenti nudi) e le aggiunte delle app di appunti: `[[nota]]`,
//! `![[nota]]`, `#etichetta`, `==evidenziato==`, `$formula$`, riquadri `> [!nota]`, proprietà in testata.
#![no_std]
extern crate alloc;

pub mod html;
mod inline;
pub mod props;
pub mod canvas;
pub mod import;
pub mod vault;

use alloc::{string::String, vec::Vec};
use core::ops::Range;
pub use inline::inline;
pub use props::Val;

/// Stili di un tratto (bit).
pub const BOLD: u16 = 1;
pub const ITALIC: u16 = 2;
pub const STRIKE: u16 = 4;
pub const CODE: u16 = 8;
pub const MARK: u16 = 16;
pub const MATH: u16 = 32;
/// `[testo](url)` o collegamento nudo: `link` è l'indirizzo.
pub const LINK: u16 = 64;
/// `[[nota|alias]]`: `link` è la nota (con `#titolo` se c'è).
pub const WIKI: u16 = 128;
/// `#etichetta`: `link` è l'etichetta senza `#`.
pub const TAG: u16 = 256;
/// `![alt](src)`: `link` è la sorgente, il testo la didascalia.
pub const IMAGE: u16 = 512;
/// `![[nota]]`: nota o file incorporato.
pub const EMBED: u16 = 1024;
/// Apre una nuova cella (righe di tabella).
pub const CELL: u16 = 2048;

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub text: String,
    pub st: u16,
    pub link: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    P,
    /// Titolo 1..=6.
    H(u8),
    /// Voce: profondità, numero (0 = puntata), task (0 no, 1 da fare, 2 fatto).
    Item(u8, u32, u8),
    /// Codice con la lingua; un solo tratto, `\n` va a capo.
    Code(String),
    /// Formula a blocco `$$`.
    Math,
    /// Riga di tabella: intestazione, allineamenti (2 bit per colonna: 0 -, 1 sinistra, 2 centro, 3 destra).
    Row(bool, u32),
    Rule,
    /// Riquadro `> [!tipo] titolo`: i tratti sono il titolo, il corpo segue con `quote` > 0.
    Callout(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub kind: Kind,
    /// Profondità di citazione (`>`).
    pub quote: u8,
    pub spans: Vec<Span>,
    /// Byte del sorgente coperti dal blocco (righe intere).
    pub at: Range<usize>,
}

impl Block {
    pub fn text(&self) -> String {
        self.spans.iter().map(|s| s.text.as_str()).collect()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Note {
    pub props: Vec<(String, Val)>,
    pub blocks: Vec<Block>,
}

/// Riga con la sua posizione.
struct Line<'a> {
    s: &'a str,
    at: Range<usize>,
}

fn lines(src: &str) -> Vec<Line<'_>> {
    let mut v = Vec::new();
    let mut at = 0;
    for l in src.split_inclusive('\n') {
        let s = l.trim_end_matches(['\n', '\r']);
        v.push(Line { s, at: at..at + l.len() });
        at += l.len();
    }
    v
}

fn indent(s: &str) -> (usize, &str) {
    let mut n = 0;
    for (i, c) in s.char_indices() {
        match c {
            ' ' => n += 1,
            '\t' => n += 4,
            _ => return (n, &s[i..]),
        }
    }
    (n, "")
}

fn rule(s: &str) -> bool {
    let t: String = s.chars().filter(|c| *c != ' ').collect();
    let f = t.chars().next().unwrap_or(' ');
    t.len() >= 3 && "-*_".contains(f) && t.chars().all(|x| x == f)
}

/// `- `, `* `, `+ `, `1. `, `1) ` → (numero, resto).
fn bullet(s: &str) -> Option<(u32, &str)> {
    if let Some(r) = s.strip_prefix(['-', '*', '+']) {
        return (r.is_empty() || r.starts_with(' ')).then(|| (0, r.trim_start()));
    }
    let d = s.bytes().take_while(u8::is_ascii_digit).count();
    let r = s.get(d..)?.strip_prefix(['.', ')'])?;
    (d > 0 && d < 10 && (r.is_empty() || r.starts_with(' '))).then(|| (s[..d].parse().unwrap_or(1).max(1), r.trim_start()))
}

fn cells(s: &str) -> Vec<&str> {
    let t = s.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = t.strip_suffix('|').unwrap_or(t);
    t.split('|').map(str::trim).collect()
}

fn aligns(s: &str) -> Option<u32> {
    if !s.contains('-') || !s.contains(['|', ':']) && !s.trim().starts_with('-') {
        return None;
    }
    let mut a = 0;
    for (i, c) in cells(s).iter().enumerate().take(16) {
        if c.is_empty() || !c.bytes().all(|b| b"-: ".contains(&b)) || !c.contains('-') {
            return None;
        }
        let v = match (c.starts_with(':'), c.ends_with(':')) {
            (true, true) => 2,
            (false, true) => 3,
            (true, false) => 1,
            _ => 0,
        };
        a |= v << (2 * i);
    }
    Some(a)
}

fn row(s: &str) -> Vec<Span> {
    let mut v = Vec::new();
    for c in cells(s) {
        let mut sp = inline(c);
        if sp.is_empty() {
            sp.push(Span { text: String::new(), st: 0, link: String::new() });
        }
        sp[0].st |= CELL;
        v.extend(sp);
    }
    v
}

/// Legge una nota: proprietà in testata (`---` … `---`) e blocchi.
pub fn parse(src: &str) -> Note {
    let ls = lines(src);
    let (props, skip) = props::front(&ls.iter().map(|l| l.s).collect::<Vec<_>>());
    let mut out: Vec<Block> = Vec::new();
    // Paragrafo o voce aperta: indice del blocco e testo grezzo.
    let mut open: Option<(usize, String)> = None;
    let close = |out: &mut Vec<Block>, open: &mut Option<(usize, String)>| {
        if let Some((i, t)) = open.take() {
            out[i].spans = inline(&t);
        }
    };
    let mut i = skip;
    while i < ls.len() {
        let l = &ls[i];
        i += 1;
        // Citazioni: si tolgono i `>` e si conta la profondità.
        let (mut s, mut q) = (l.s, 0u8);
        loop {
            let t = s.trim_start();
            match t.strip_prefix('>') {
                Some(r) if indent(s).0 < 4 => {
                    q += 1;
                    s = r.strip_prefix(' ').unwrap_or(r);
                }
                _ => break,
            }
        }
        let (ind, t) = indent(s);
        let push = |out: &mut Vec<Block>, kind: Kind, spans: Vec<Span>, at: Range<usize>| out.push(Block { kind, quote: q, spans, at });
        if t.is_empty() {
            close(&mut out, &mut open);
            continue;
        }
        // Continuazione di un paragrafo o di una voce.
        if let Some((b, txt)) = open.as_mut() {
            let same = out[*b].quote == q;
            let setext = same && out[*b].kind == Kind::P && ind < 4 && (t.bytes().all(|c| c == b'=') || t.bytes().all(|c| c == b'-'));
            if setext {
                out[*b].kind = Kind::H(if t.starts_with('=') { 1 } else { 2 });
                out[*b].at.end = l.at.end;
                close(&mut out, &mut open);
                continue;
            }
            let item_more = matches!(out[*b].kind, Kind::Item(..)) && ind >= 2 && bullet(t).is_none();
            let head = t.starts_with('#') && t.trim_start_matches('#').starts_with(' ');
            let starts = head || t.starts_with(['`', '~', '$']) || bullet(t).is_some() || rule(t);
            if same && (item_more || !starts && !matches!(out[*b].kind, Kind::Item(..))) {
                if txt.ends_with("  ") || txt.ends_with('\\') {
                    let n = txt.trim_end_matches([' ', '\\']).len();
                    txt.truncate(n);
                    txt.push('\n');
                } else {
                    txt.push(' ');
                }
                txt.push_str(t);
                out[*b].at.end = l.at.end;
                continue;
            }
            close(&mut out, &mut open);
        }
        // Commento di Obsidian su più righe: non si legge (col cursore dentro si vede com'è scritto).
        if t.starts_with("%%") && !t[2..].contains("%%") {
            close(&mut out, &mut open);
            while i < ls.len() {
                i += 1;
                if ls[i - 1].s.contains("%%") {
                    break;
                }
            }
            continue;
        }
        // Codice recintato.
        let fence = t.bytes().take_while(|&c| c == b'`' || c == b'~').count();
        if fence >= 3 && (t.starts_with("```") || t.starts_with("~~~")) {
            let (mark, lang) = (&t[..fence], t[fence..].trim());
            let mut body = String::new();
            let mut end = l.at.end;
            while i < ls.len() {
                let x = ls[i].s;
                end = ls[i].at.end;
                i += 1;
                let x = if q > 0 { x.trim_start().trim_start_matches('>').strip_prefix(' ').unwrap_or("") } else { x };
                if x.trim_start().starts_with(mark) {
                    break;
                }
                body.push_str(x.strip_prefix(&" ".repeat(ind)).unwrap_or(x));
                body.push('\n');
            }
            body.pop();
            let lang = String::from(lang.split_whitespace().next().unwrap_or(""));
            push(&mut out, Kind::Code(lang), alloc::vec![Span { text: body, st: CODE, link: String::new() }], l.at.start..end);
            continue;
        }
        // Formula a blocco.
        if let Some(r) = t.strip_prefix("$$") {
            let mut body = String::from(r.trim_end_matches("$$").trim());
            let mut end = l.at.end;
            if !(r.trim_end().ends_with("$$") && r.trim().len() > 2) {
                while i < ls.len() {
                    let x = ls[i].s.trim();
                    end = ls[i].at.end;
                    i += 1;
                    if let Some(x) = x.strip_suffix("$$") {
                        if !x.is_empty() {
                            body.push('\n');
                            body.push_str(x);
                        }
                        break;
                    }
                    if !body.is_empty() {
                        body.push('\n');
                    }
                    body.push_str(x);
                }
            }
            push(&mut out, Kind::Math, alloc::vec![Span { text: body, st: MATH, link: String::new() }], l.at.start..end);
            continue;
        }
        if ind < 4 {
            let h = t.bytes().take_while(|&c| c == b'#').count();
            if (1..=6).contains(&h) && (t.len() == h || t.as_bytes()[h] == b' ') {
                let body = t[h..].trim().trim_end_matches('#').trim_end();
                push(&mut out, Kind::H(h as u8), inline(body), l.at.clone());
                continue;
            }
            if rule(t) {
                push(&mut out, Kind::Rule, Vec::new(), l.at.clone());
                continue;
            }
            if q > 0 {
                if let Some(r) = t.strip_prefix("[!") {
                    if let Some(e) = r.find(']') {
                        let kind = String::from(r[..e].trim_end_matches(['+', '-']).to_lowercase().as_str());
                        push(&mut out, Kind::Callout(kind), inline(r[e + 1..].trim()), l.at.clone());
                        continue;
                    }
                }
            }
            // Tabella: riga con `|` seguita dalla riga degli allineamenti.
            if t.contains('|') {
                if let Some(a) = ls.get(i).and_then(|n| aligns(n.s.trim_start_matches(['>', ' ']))) {
                    push(&mut out, Kind::Row(true, a), row(t), l.at.start..ls[i].at.end);
                    i += 1;
                    while i < ls.len() && ls[i].s.contains('|') {
                        let x = ls[i].s.trim_start();
                        let x = if q > 0 { x.trim_start_matches('>').trim_start() } else { x };
                        push(&mut out, Kind::Row(false, a), row(x), ls[i].at.clone());
                        i += 1;
                    }
                    continue;
                }
            }
        }
        if let Some((n, r)) = bullet(t) {
            let (task, r) = match r.get(..3) {
                Some("[ ]") => (1, &r[3..]),
                Some("[x]" | "[X]") => (2, &r[3..]),
                _ => (0, r),
            };
            push(&mut out, Kind::Item((ind / 2).min(9) as u8, n, task), Vec::new(), l.at.clone());
            open = Some((out.len() - 1, String::from(r.trim_start())));
            continue;
        }
        push(&mut out, Kind::P, Vec::new(), l.at.clone());
        open = Some((out.len() - 1, String::from(t)));
    }
    close(&mut out, &mut open);
    Note { props, blocks: out }
}

impl Note {
    /// Proprietà per nome (senza badare a maiuscole).
    pub fn get(&self, k: &str) -> Option<&Val> {
        self.props.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v)
    }
    /// Titolo: proprietà `title`, poi il primo titolo, poi vuoto.
    pub fn title(&self) -> String {
        if let Some(Val::Text(t)) = self.get("title") {
            return t.clone();
        }
        self.blocks.iter().find(|b| matches!(b.kind, Kind::H(_))).map(Block::text).unwrap_or_default()
    }
    fn spans(&self) -> impl Iterator<Item = &Span> {
        self.blocks.iter().flat_map(|b| b.spans.iter())
    }
    /// Note collegate (`[[x]]`, `![[x]]`, `[t](x.md)`), senza `#titolo`, senza doppioni.
    pub fn links(&self) -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        for s in self.spans() {
            let t = if s.st & (WIKI | EMBED) != 0 {
                &s.link[..]
            } else if s.st & LINK != 0 && !s.link.contains("://") && s.link.ends_with(".md") {
                s.link.trim_end_matches(".md")
            } else {
                continue;
            };
            let t = t.split('#').next().unwrap_or("").trim();
            if !t.is_empty() && !v.iter().any(|x| x.eq_ignore_ascii_case(t)) {
                v.push(String::from(t));
            }
        }
        v
    }
    /// Etichette: dalla proprietà `tags` e dal testo, in minuscolo, senza doppioni.
    pub fn tags(&self) -> Vec<String> {
        let mut v: Vec<String> = match self.get("tags") {
            Some(Val::List(l)) => l.iter().map(|t| t.trim_start_matches('#').to_lowercase()).collect(),
            Some(Val::Text(t)) => t.split([',', ' ']).filter(|x| !x.is_empty()).map(|t| t.trim_start_matches('#').to_lowercase()).collect(),
            _ => Vec::new(),
        };
        for s in self.spans().filter(|s| s.st & TAG != 0) {
            let t = s.link.to_lowercase();
            if !v.contains(&t) {
                v.push(t);
            }
        }
        v
    }
    /// Task: (blocco, fatto).
    pub fn tasks(&self) -> Vec<(usize, bool)> {
        self.blocks.iter().enumerate().filter_map(|(i, b)| match b.kind {
            Kind::Item(_, _, t) if t > 0 => Some((i, t == 2)),
            _ => None,
        }).collect()
    }
    /// Blocco che contiene il byte `pos` (per la scrittura viva).
    pub fn block_at(&self, pos: usize) -> Option<usize> {
        self.blocks.iter().position(|b| b.at.contains(&pos))
    }
}

/// Spunta o toglie la spunta del task nel blocco `b`: torna il sorgente nuovo (una sola lettera cambia).
pub fn toggle(src: &str, note: &Note, b: usize) -> Option<String> {
    let blk = note.blocks.get(b)?;
    if !matches!(blk.kind, Kind::Item(_, _, t) if t > 0) {
        return None;
    }
    let line = &src[blk.at.clone()];
    let p = line.find("[ ]").or_else(|| line.find("[x]")).or_else(|| line.find("[X]"))? + blk.at.start + 1;
    let mut s = String::from(src);
    s.replace_range(p..p + 1, if &src[p..p + 1] == " " { "x" } else { " " });
    Some(s)
}
