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

/// Tratti del cuore Markdown (`haiku_md`) → tratti del libro; `[^id]` diventa un richiamo in apice.
fn spans(v: &[haiku_md::Span]) -> Vec<Span> {
    use haiku_md as m;
    let mut out: Vec<Span> = Vec::new();
    for s in v {
        let mut st = 0u8;
        for (a, b) in [(m::BOLD, BOLD), (m::ITALIC, ITALIC), (m::CODE | m::MATH, CODE), (m::CELL, CELL)] {
            if s.st & a != 0 {
                st |= b;
            }
        }
        let link = if s.st & (m::LINK | m::WIKI) != 0 { s.link.clone() } else { String::new() };
        // Richiami delle note: il cuore li lascia come testo.
        let mut rest = s.text.as_str();
        while let Some(a) = rest.find("[^") {
            let Some(e) = rest[a..].find(']').map(|e| e + a) else { break };
            if a > 0 {
                out.push(Span { text: rest[..a].into(), st, link: link.clone() });
                st &= !CELL;
            }
            let id = &rest[a + 2..e];
            out.push(Span { text: id.into(), st: st | SUP, link: alloc::format!("#fn-{id}") });
            st &= !CELL;
            rest = &rest[e + 1..];
        }
        if !rest.is_empty() || st & CELL != 0 {
            match out.last_mut() {
                Some(l) if l.st == st && l.link == link && st & CELL == 0 => l.text.push_str(rest),
                _ => out.push(Span { text: rest.into(), st, link }),
            }
        }
    }
    out
}

/// Markdown → documento (col cuore `haiku_md`, lo stesso di Appunti). `img` dà i byte di un'immagine dal suo percorso.
pub fn markdown(t: &str, img: &mut dyn FnMut(&str) -> Option<Vec<u8>>) -> Doc {
    let mut d = Doc::default();
    // Definizioni delle note `[^id]: testo` (con le righe che seguono, fino a una vuota): via dal testo.
    let mut notes: Vec<(String, String)> = Vec::new();
    let mut body = String::new();
    let mut lines = t.lines().peekable();
    while let Some(l) = lines.next() {
        if let Some((id, text)) = l.trim_start().strip_prefix("[^").and_then(|r| r.split_once("]:")) {
            let mut n = String::from(text.trim());
            while let Some(x) = lines.peek().filter(|x| !x.trim().is_empty() && !x.trim_start().starts_with("[^")) {
                n.push(' ');
                n.push_str(x.trim());
                lines.next();
            }
            notes.push((id.into(), n));
        } else {
            body.push_str(l);
            body.push('\n');
        }
    }
    for b in haiku_md::parse(&body).blocks {
        let kind = match b.kind {
            haiku_md::Kind::H(l) => {
                d.anchors.insert(alloc::format!("#{}", slug(&b.text())), d.blocks.len() as u32);
                Kind::H(l)
            }
            _ if b.quote > 0 => Kind::Quote,
            haiku_md::Kind::Item(dep, n, _) => Kind::Item(dep, n),
            haiku_md::Kind::Code(_) | haiku_md::Kind::Math => Kind::Code,
            haiku_md::Kind::Row(h, _) => Kind::Row(h),
            haiku_md::Kind::Rule => Kind::Rule,
            haiku_md::Kind::Callout(_) => Kind::Quote,
            haiku_md::Kind::P => {
                // Paragrafo fatto solo di un'immagine: l'immagine.
                if let [s] = &b.spans[..] {
                    if s.st & haiku_md::IMAGE != 0 {
                        if let Some(im) = img(s.link.split(' ').next().unwrap_or("")).and_then(|x| prisma::image::decode(&x).ok()) {
                            d.images.push(im);
                            d.blocks.push(Block { kind: Kind::Image(d.images.len() as u32 - 1), spans: alloc::vec![Span { text: s.text.clone(), st: 0, link: String::new() }] });
                            continue;
                        }
                    }
                }
                Kind::P
            }
        };
        let mut sp = spans(&b.spans);
        if kind == Kind::Code {
            sp = alloc::vec![Span { text: b.text(), st: CODE, link: String::new() }];
        }
        d.blocks.push(Block { kind, spans: sp });
    }
    // Le note anche in fondo, per chi le cerca lì; i richiami diventano numeri nell'ordine in cui compaiono.
    if !notes.is_empty() {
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
            let mut sp = alloc::vec![Span { text: alloc::format!("{label}. "), st: BOLD, link: String::new() }];
            sp.extend(spans(&haiku_md::inline(&t)));
            d.notes.insert(a, haiku_md::inline(&t).iter().map(|s| s.text.as_str()).collect());
            d.blocks.push(Block { kind: Kind::P, spans: sp });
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
