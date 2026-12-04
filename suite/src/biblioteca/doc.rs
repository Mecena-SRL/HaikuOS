//! Modello a blocchi di un libro, comune a Markdown, EPUB e PDF: paragrafi, titoli, citazioni,
//! codice, elenchi, righe di tabella, immagini. Ogni carattere ha una posizione globale
//! (`Doc::at`): segnalibri, sottolineature e avanzamento la usano e non dipendono
//! dall'impaginazione della finestra.
use alloc::{collections::BTreeMap, string::String, vec::Vec};
use prisma::Image;

/// Stili di un tratto di testo (bit).
pub const BOLD: u8 = 1;
pub const ITALIC: u8 = 2;
pub const CODE: u8 = 4;
/// Il tratto apre una nuova cella (righe di tabella).
pub const CELL: u8 = 8;
/// Apice (richiami delle note).
pub const SUP: u8 = 16;

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub text: String,
    pub st: u8,
    /// Destinazione del collegamento (vuota se non lo è): `#ancora`, `file#ancora` o URL.
    pub link: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    P,
    /// Titolo di livello 1..=6.
    H(u8),
    Quote,
    /// Codice: `\n` va a capo.
    Code,
    /// Voce di elenco: profondità e numero (0 = puntato).
    Item(u8, u32),
    /// Riga di tabella (intestazione o no); le celle si aprono con `CELL`.
    Row(bool),
    /// Immagine `Doc::images[i]`; i tratti sono la didascalia.
    Image(u32),
    Rule,
    /// Inizio di una pagina del PDF.
    Page(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub kind: Kind,
    pub spans: Vec<Span>,
}

impl Block {
    pub fn text(&self) -> String {
        self.spans.iter().map(|s| s.text.as_str()).collect()
    }
    pub fn chars(&self) -> u32 {
        self.spans.iter().map(|s| s.text.chars().count() as u32).sum()
    }
}

/// Voce dell'indice: livello, titolo, blocco.
#[derive(Clone, Debug, PartialEq)]
pub struct Toc {
    pub level: u8,
    pub title: String,
    pub block: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Doc {
    pub title: String,
    pub author: String,
    pub blocks: Vec<Block>,
    pub toc: Vec<Toc>,
    pub images: Vec<Image>,
    /// Copertina (indice in `images`).
    pub cover: Option<u32>,
    /// Ancore dei collegamenti interni → blocco.
    pub anchors: BTreeMap<String, u32>,
    /// Note a piè di pagina del Markdown (`[^1]`): ancora → testo.
    pub notes: BTreeMap<String, String>,
    /// Posizione globale del primo carattere di ogni blocco (più la fine).
    starts: Vec<u32>,
}

/// Parole al minuto per le stime del tempo di lettura.
pub const WPM: u32 = 230;

impl Doc {
    /// Documento vuoto con titolo e autore (fumetti, scheletri).
    pub fn named(title: &str, author: &str) -> Doc {
        Doc { title: title.into(), author: author.into(), ..Default::default() }
    }
    /// Chiude il documento: posizioni, indice dai titoli se manca.
    pub fn finish(mut self) -> Doc {
        self.blocks.retain(|b| !(matches!(b.kind, Kind::P | Kind::Quote | Kind::Item(..)) && b.text().trim().is_empty()));
        let mut at = 0;
        self.starts = self.blocks.iter().map(|b| (at, at += b.chars() + 1).0).collect();
        self.starts.push(at);
        if self.toc.is_empty() {
            self.toc = self.blocks.iter().enumerate().filter_map(|(i, b)| match b.kind {
                Kind::H(l) if l <= 3 => Some(Toc { level: l, title: b.text(), block: i as u32 }),
                _ => None,
            }).collect();
        }
        if self.title.is_empty() {
            self.title = self.toc.first().map(|t| t.title.clone()).unwrap_or_default();
        }
        self
    }
    /// Posizione del primo carattere del blocco `b`.
    pub fn at(&self, b: usize) -> u32 {
        self.starts.get(b).or(self.starts.last()).copied().unwrap_or(0)
    }
    /// Caratteri in tutto.
    pub fn len(&self) -> u32 {
        self.starts.last().copied().unwrap_or(0)
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Blocco che contiene la posizione `pos`.
    pub fn block_at(&self, pos: u32) -> usize {
        self.starts.partition_point(|&s| s <= pos).saturating_sub(1).min(self.blocks.len().saturating_sub(1))
    }
    /// Capitolo (voce dell'indice) che contiene la posizione `pos`.
    pub fn chapter(&self, pos: u32) -> Option<usize> {
        let b = self.block_at(pos) as u32;
        self.toc.iter().rposition(|t| t.block <= b)
    }
    /// Testo semplice: un blocco per riga, così la posizione è l'indice del carattere.
    pub fn plain(&self) -> String {
        let mut s = String::new();
        for b in &self.blocks {
            s.extend(b.spans.iter().map(|x| x.text.as_str()));
            s.push('\n');
        }
        s
    }
    /// Parole tra due posizioni (stima del tempo).
    pub fn words(&self, from: u32, to: u32) -> u32 {
        let (a, b) = (self.block_at(from), self.block_at(to.max(1) - 1));
        let all: u32 = (a..=b.min(self.blocks.len().saturating_sub(1))).map(|i| self.blocks[i].spans.iter().map(|s| s.text.split_whitespace().count() as u32).sum::<u32>()).sum();
        all
    }
    /// Minuti per leggere da `from` a `to`.
    pub fn minutes(&self, from: u32, to: u32) -> u32 {
        if to <= from {
            return 0;
        }
        self.words(from, to).div_ceil(WPM)
    }
    /// Occorrenze di `q` (senza maiuscole/minuscole): posizione e contesto attorno.
    pub fn find(&self, q: &str, max: usize) -> Vec<(u32, String)> {
        let q: Vec<char> = q.chars().flat_map(char::to_lowercase).collect();
        let mut out = Vec::new();
        if q.is_empty() {
            return out;
        }
        for (i, b) in self.blocks.iter().enumerate() {
            let t: Vec<char> = b.text().chars().collect();
            let low: Vec<char> = t.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
            let mut k = 0;
            while k + q.len() <= low.len() {
                if low[k..k + q.len()] == q[..] {
                    let (a, e) = (k.saturating_sub(30), (k + q.len() + 50).min(t.len()));
                    let mut ctx: String = t[a..e].iter().map(|&c| if c == '\n' { ' ' } else { c }).collect();
                    if a > 0 {
                        ctx.insert(0, '…');
                    }
                    if e < t.len() {
                        ctx.push('…');
                    }
                    out.push((self.at(i) + k as u32, ctx));
                    if out.len() >= max {
                        return out;
                    }
                    k += q.len();
                } else {
                    k += 1;
                }
            }
        }
        out
    }
    /// Testo della nota a cui porta un richiamo (`link`, con l'etichetta `label`), per
    /// mostrarla in un riquadro invece di saltare. Markdown: le note `[^1]`. EPUB: un
    /// collegamento interno con etichetta corta (1, 2, *, †) verso un paragrafo breve.
    pub fn footnote(&self, link: &str, label: &str) -> Option<String> {
        if let Some(n) = self.notes.get(link) {
            return Some(n.clone());
        }
        let l = label.trim();
        if l.is_empty() || l.chars().count() > 3 || !l.chars().all(|c| c.is_ascii_digit() || "*†‡[]()".contains(c)) {
            return None;
        }
        let b = self.blocks.get(*self.anchors.get(link)? as usize)?;
        let t = b.text();
        (matches!(b.kind, Kind::P | Kind::Item(..) | Kind::Quote) && t.chars().count() < 800).then_some(t)
    }
    /// Testo tra due posizioni (citazioni delle sottolineature).
    pub fn slice(&self, from: u32, to: u32) -> String {
        let p = self.plain();
        p.chars().skip(from as usize).take(to.saturating_sub(from) as usize).map(|c| if c == '\n' { ' ' } else { c }).collect()
    }
}

/// Ancora di un titolo: minuscole, spazi in trattini, solo lettere e cifre (come GitHub).
pub fn slug(t: &str) -> String {
    t.trim().chars().flat_map(char::to_lowercase).filter_map(|c| match c {
        ' ' | '-' => Some('-'),
        c if c.is_alphanumeric() || c == '_' => Some(c),
        _ => None,
    }).collect()
}

/// Testo in linea Markdown: `**grassetto**`, `*corsivo*`, `` `codice` ``, `[testo](link)`.
pub fn inline(s: &str) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    let mut st = 0u8;
    let mut cur = String::new();
    let push = |out: &mut Vec<Span>, cur: &mut String, st: u8, link: &str| {
        if !cur.is_empty() {
            match out.last_mut() {
                Some(l) if l.st == st && l.link == link => l.text.push_str(cur),
                _ => out.push(Span { text: core::mem::take(cur), st, link: link.into() }),
            }
            cur.clear();
        }
    };
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < c.len() {
        let rest: String = c[i..].iter().take(2).collect();
        match c[i] {
            '\\' if i + 1 < c.len() => {
                cur.push(c[i + 1]);
                i += 2;
                continue;
            }
            '`' => {
                if let Some(e) = c[i + 1..].iter().position(|&x| x == '`') {
                    push(&mut out, &mut cur, st, "");
                    cur.extend(&c[i + 1..i + 1 + e]);
                    push(&mut out, &mut cur, st | CODE, "");
                    i += e + 2;
                    continue;
                }
            }
            '*' | '_' if rest == "**" || rest == "__" => {
                push(&mut out, &mut cur, st, "");
                st ^= BOLD;
                i += 2;
                continue;
            }
            '*' | '_' if c[i] == '*' || (i == 0 || !c[i - 1].is_alphanumeric()) || (st & ITALIC != 0) => {
                push(&mut out, &mut cur, st, "");
                st ^= ITALIC;
                i += 1;
                continue;
            }
            '[' if c.get(i + 1) == Some(&'^') => {
                if let Some(e) = c[i..].iter().position(|&x| x == ']').map(|e| e + i) {
                    push(&mut out, &mut cur, st, "");
                    let id: String = c[i + 2..e].iter().collect();
                    out.push(Span { link: alloc::format!("#fn-{id}"), text: id, st: st | SUP });
                    i = e + 1;
                    continue;
                }
            }
            '!' | '[' => {
                let o = i + (c[i] == '!') as usize;
                if c.get(o) == Some(&'[') {
                    if let Some(e) = c[o..].iter().position(|&x| x == ']').map(|e| e + o) {
                        if c.get(e + 1) == Some(&'(') {
                            if let Some(z) = c[e..].iter().position(|&x| x == ')').map(|z| z + e) {
                                push(&mut out, &mut cur, st, "");
                                let label: String = c[o + 1..e].iter().collect();
                                let href: String = c[e + 2..z].iter().collect();
                                for mut sp in inline(&label) {
                                    sp.st |= st;
                                    sp.link = if c[i] == '!' { String::new() } else { href.clone() };
                                    out.push(sp);
                                }
                                i = z + 1;
                                continue;
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        cur.push(c[i]);
        i += 1;
    }
    push(&mut out, &mut cur, st, "");
    out
}

fn block(kind: Kind, s: &str) -> Block {
    Block { kind, spans: inline(s) }
}

/// Riga di tabella Markdown: `| a | b |`.
fn row(l: &str, head: bool) -> Block {
    let cells = l.trim().trim_matches('|').split('|');
    let mut spans = Vec::new();
    for c in cells {
        let mut v = inline(c.trim());
        if v.is_empty() {
            v.push(Span { text: String::new(), st: 0, link: String::new() });
        }
        v[0].st |= CELL;
        spans.extend(v);
    }
    Block { kind: Kind::Row(head), spans }
}

/// Markdown → documento. `img` dà i byte di un'immagine dal suo percorso.
pub fn markdown(t: &str, img: &mut dyn FnMut(&str) -> Option<Vec<u8>>) -> Doc {
    let mut d = Doc::default();
    let mut para = String::new();
    let mut kind = Kind::P;
    let mut notes: Vec<(String, String)> = Vec::new();
    let lines: Vec<&str> = t.lines().collect();
    let flush = |d: &mut Doc, para: &mut String, kind: Kind| {
        if !para.trim().is_empty() {
            d.blocks.push(block(kind, para.trim_end()));
        }
        para.clear();
    };
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i];
        let tl = l.trim_start();
        let indent = (l.len() - tl.len()) as u8;
        i += 1;
        if tl.starts_with("```") || tl.starts_with("~~~") {
            flush(&mut d, &mut para, kind);
            let mut code = String::new();
            while i < lines.len() && !lines[i].trim_start().starts_with(&tl[..3]) {
                code.push_str(lines[i]);
                code.push('\n');
                i += 1;
            }
            i += 1;
            code.pop();
            d.blocks.push(Block { kind: Kind::Code, spans: alloc::vec![Span { text: code, st: CODE, link: String::new() }] });
            continue;
        }
        if tl.is_empty() {
            flush(&mut d, &mut para, kind);
            continue;
        }
        // definizione di una nota: `[^id]: testo`
        if let Some((id, text)) = tl.strip_prefix("[^").and_then(|r| r.split_once("]:")) {
            flush(&mut d, &mut para, kind);
            let mut t = String::from(text.trim());
            // le righe dopo, fino a una vuota, continuano la nota
            while i < lines.len() && !lines[i].trim().is_empty() && !lines[i].trim_start().starts_with("[^") {
                t.push(' ');
                t.push_str(lines[i].trim());
                i += 1;
            }
            notes.push((String::from(id), t));
            continue;
        }
        let hashes = tl.bytes().take_while(|&b| b == b'#').count();
        if (1..=6).contains(&hashes) && tl.as_bytes().get(hashes) == Some(&b' ') {
            flush(&mut d, &mut para, kind);
            let h = tl[hashes..].trim().trim_end_matches('#').trim();
            d.anchors.insert(alloc::format!("#{}", slug(h)), d.blocks.len() as u32);
            d.blocks.push(block(Kind::H(hashes as u8), h));
            continue;
        }
        if tl.len() >= 3 && (tl.bytes().all(|b| b == b'-' || b == b' ') || tl.bytes().all(|b| b == b'*' || b == b' ')) && tl.bytes().filter(|&b| b != b' ').count() >= 3 && para.is_empty() {
            d.blocks.push(Block { kind: Kind::Rule, spans: Vec::new() });
            continue;
        }
        if tl.starts_with('|') {
            flush(&mut d, &mut para, kind);
            let sep = |s: &str| s.trim().trim_matches('|').split('|').all(|c| !c.trim().is_empty() && c.trim().bytes().all(|b| matches!(b, b'-' | b':')));
            let head = lines.get(i).is_some_and(|n| sep(n));
            d.blocks.push(row(tl, head));
            if head {
                i += 1;
            }
            continue;
        }
        if let Some(q) = tl.strip_prefix('>') {
            if kind != Kind::Quote {
                flush(&mut d, &mut para, kind);
            }
            kind = Kind::Quote;
            if q.trim().is_empty() {
                flush(&mut d, &mut para, kind);
            } else {
                para.push_str(q.trim());
                para.push(' ');
            }
            continue;
        }
        let bullet = ["- ", "* ", "+ "].iter().any(|b| tl.starts_with(b));
        let num = tl.bytes().take_while(u8::is_ascii_digit).count();
        let ordered = num > 0 && tl[num..].starts_with(". ");
        if bullet || ordered {
            flush(&mut d, &mut para, kind);
            let n = if ordered { tl[..num].parse().unwrap_or(1) } else { 0 };
            kind = Kind::Item(indent / 2, n);
            para.push_str(&tl[if ordered { num + 2 } else { 2 }..]);
            para.push(' ');
            continue;
        }
        if tl.starts_with("![") && tl.ends_with(')') && para.is_empty() {
            if let Some((alt, src)) = tl[2..tl.len() - 1].split_once("](") {
                let src = src.split(' ').next().unwrap_or(src);
                if let Some(im) = img(src).and_then(|b| prisma::image::decode(&b).ok()) {
                    d.images.push(im);
                    d.blocks.push(block(Kind::Image(d.images.len() as u32 - 1), alt));
                    continue;
                }
            }
        }
        // riga semplice: continua il blocco aperto (anche voce o citazione), altrimenti paragrafo
        if para.is_empty() {
            kind = Kind::P;
        }
        // due spazi in fondo: a capo forzato
        para.push_str(tl.trim_end());
        para.push(if l.ends_with("  ") { '\n' } else { ' ' });
    }
    flush(&mut d, &mut para, kind);
    // le note anche in fondo, per chi le cerca lì
    if !notes.is_empty() {
        // i richiami diventano numeri, nell'ordine in cui compaiono
        let mut num: BTreeMap<String, usize> = BTreeMap::new();
        for sp in d.blocks.iter_mut().flat_map(|b| b.spans.iter_mut()).filter(|s| s.st & SUP != 0 && s.link.starts_with("#fn-")) {
            let n = num.len() + 1;
            sp.text = alloc::format!("{}", *num.entry(sp.link.clone()).or_insert(n));
        }
        d.blocks.push(Block { kind: Kind::Rule, spans: Vec::new() });
        for (id, t) in notes {
            let a = alloc::format!("#fn-{id}");
            d.anchors.insert(a.clone(), d.blocks.len() as u32);
            let label = num.get(&a).map_or(id, |n| alloc::format!("{n}"));
            let mut spans = alloc::vec![Span { text: alloc::format!("{label}. "), st: BOLD, link: String::new() }];
            spans.extend(inline(&t));
            d.notes.insert(a, t.replace(['*', '`'], ""));
            d.blocks.push(Block { kind: Kind::P, spans });
        }
    }
    d.finish()
}

/// Testo semplice: paragrafi separati da righe vuote.
pub fn plain_text(t: &str) -> Doc {
    let mut d = Doc::default();
    for p in t.split("\n\n").map(str::trim).filter(|p| !p.is_empty()) {
        d.blocks.push(Block { kind: Kind::P, spans: alloc::vec![Span { text: p.into(), st: 0, link: String::new() }] });
    }
    d.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_blocks() {
        let d = markdown("# Titolo\n\nUn **forte** e *lieve* `x` [qui](#fine).\nseguito\n\n- uno\n- due\n  ancora\n1. primo\n\n> citata\n\n```\na\nb\n```\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n---\n## Fine\n", &mut |_| None);
        let k: Vec<Kind> = d.blocks.iter().map(|b| b.kind).collect();
        assert_eq!(k, [Kind::H(1), Kind::P, Kind::Item(0, 0), Kind::Item(0, 0), Kind::Item(0, 1), Kind::Quote, Kind::Code, Kind::Row(true), Kind::Row(false), Kind::Rule, Kind::H(2)]);
        let p = &d.blocks[1].spans;
        assert_eq!((p[1].text.as_str(), p[1].st), ("forte", BOLD));
        assert_eq!((p[3].text.as_str(), p[3].st), ("lieve", ITALIC));
        assert_eq!((p[5].text.as_str(), p[5].st), ("x", CODE));
        assert_eq!((p[7].text.as_str(), p[7].link.as_str()), ("qui", "#fine"));
        assert_eq!(d.blocks[1].text(), "Un forte e lieve x qui. seguito");
        assert_eq!(d.blocks[3].text(), "due ancora");
        assert_eq!(d.blocks[6].text(), "a\nb");
        assert_eq!(d.blocks[7].spans.iter().filter(|s| s.st & CELL != 0).count(), 2);
        assert_eq!(d.anchors["#fine"], 10);
        assert_eq!((d.title.as_str(), d.toc.len()), ("Titolo", 2));
        // posizioni: ogni blocco è una riga del testo semplice
        let plain = d.plain();
        for i in 0..d.blocks.len() {
            assert_eq!(plain.chars().skip(d.at(i) as usize).take(d.blocks[i].chars().min(3) as usize).collect::<String>(), d.blocks[i].text().chars().take(3).collect::<String>());
            assert_eq!(d.block_at(d.at(i)), i);
        }
        assert_eq!(d.len() as usize, plain.chars().count());
        let f = d.find("LIEVE", 5);
        assert_eq!(f.len(), 1);
        assert_eq!(d.slice(f[0].0, f[0].0 + 5), "lieve");
        assert_eq!(d.chapter(d.len() - 1), Some(1));
        assert_eq!(slug("Cosa c'è: Prova 2"), "cosa-cè-prova-2");
    }

    #[test]
    fn footnotes() {
        let d = markdown("# T\n\nKomikku[^1] e Libri[^x].\n\n[^1]: Un lettore di **fumetti**.\n[^x]: Di\nApple.\n", &mut |_| None);
        let r = &d.blocks[1].spans[1];
        assert_eq!((r.text.as_str(), r.st, r.link.as_str()), ("1", SUP, "#fn-1"));
        assert_eq!(d.footnote("#fn-1", "1").as_deref(), Some("Un lettore di fumetti."));
        assert_eq!(d.footnote("#fn-x", "x").as_deref(), Some("Di Apple."));
        assert_eq!(d.blocks[1].spans[3].text, "2", "i richiami sono numerati");
        assert_eq!(d.blocks[d.anchors["#fn-x"] as usize].text(), "2. Di Apple.");
        // un collegamento qualsiasi non è una nota
        let d = markdown("# A\n\n[vai](#a) e [2](#a)\n", &mut |_| None);
        assert_eq!(d.footnote("#a", "vai"), None);
        assert_eq!(d.footnote("#a", "2"), None, "un titolo non è una nota");
    }

    #[test]
    fn hostile_markdown() {
        for t in ["", "#", "**", "[^", "[^1]:", "[^]", "[x](", "![](", "|", "```", "> ", "1.", "- ", "`", "\\", "* * *", "#######  x"] {
            let d = markdown(t, &mut |_| None);
            assert!(d.len() <= 20);
        }
    }
}
