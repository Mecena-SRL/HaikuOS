//! Contesto in linea: il testo diventa pezzi misurati una volta sola (`Run`), le righe si riempiono
//! dai pezzi, ogni riga allinea i suoi contenuti sulla linea di base (CSS 2.1 §10.8, CSS Text 3).

use super::flow::{bullet, collapses, inline_level, is_abs, mar, Cx, Deco, Frag, Kind, Layout, Out, Oof, Space, TextFrag};
use super::Rect;
use crate::math::{ceil, floor};
use crate::font::{invisible, joiner, Glyph};
use crate::css::cascade::{ComputedStyle, Display, LineHeight, ListStyle, Position, TextAlign, TextTransform, VAlign, WhiteSpace};
use crate::dom::{NodeData, NodeId, QuirksMode};
use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

/// Stile di un pezzo di testo, con le misure in px.
#[derive(Clone, Copy)]
pub(super) struct Ink<'a> {
    node: NodeId,
    s: &'a ComputedStyle,
    face: usize,
    asc: f32,
    desc: f32,
    /// Sopra e sotto la linea di base, interlinea compresa.
    above: f32,
    below: f32,
    deco: Deco,
}

#[derive(Clone, Copy, PartialEq)]
enum Tk {
    /// Pezzo indivisibile di `buf`.
    Word(u32, u32),
    /// Spazio; `true` se collassa a inizio e fine riga.
    Space(u32, u32, bool),
    Open(NodeId),
    Close,
    Atom(NodeId),
    /// A capo: `clear` di `<br>`, e il suo elemento.
    Br((bool, bool), NodeId),
    Float(NodeId),
    Abs(NodeId),
    /// Blocco dentro un elemento in linea.
    Block(NodeId),
    /// Segno dell'elenco (`list-style-position: inside`).
    Mark,
}

#[derive(Clone, Copy)]
struct Tok {
    k: Tk,
    w: f32,
    ink: u32,
    /// Dopo questo pezzo si può andare a capo.
    brk: bool,
}

/// Sequenza in linea pronta da spezzare in righe. `buf` comincia con i puntini di sospensione.
pub(super) struct Run<'a> {
    buf: String,
    toks: Vec<Tok>,
    inks: Vec<Ink<'a>>,
    /// L'ultimo pezzo è uno spazio che collassa (o l'inizio).
    space: bool,
    /// Ultimo segno del testo in corso: con il prossimo può stare più vicino o più lontano.
    last: Option<Glyph>,
    /// Non c'è posto per altri pezzi.
    full: bool,
}

/// Byte di una parola che si misurano in una volta, quando non ci sta in una riga.
const LONG: usize = 4096;
/// Quanti byte di `t` si misurano, o si disegnano, adesso.
pub fn part(t: &str) -> usize {
    edge(t, LONG)
}
/// Il primo confine fra due segni da `n` in poi.
fn edge(t: &str, n: usize) -> usize {
    if t.len() <= n { t.len() } else { (n..).find(|i| t.is_char_boundary(*i)).unwrap_or(t.len()) }
}
/// In testa a ogni testo ci sono i puntini delle righe accorciate e il trattino di chi va a capo.
const EXTRA: &str = "…-";
const DOTS: u32 = 3;

impl Run<'_> {
    /// `text-wrap: balance`: la larghezza più stretta che non aggiunge righe (fino a sei).
    fn balanced(&self, w: f32, indent: f32) -> f32 {
        if self.toks.iter().any(|t| matches!(t.k, Tk::Atom(_) | Tk::Float(_) | Tk::Block(_))) {
            return f32::MAX;
        }
        // Quante righe servono; `None` se una parola non entra.
        let lines = |w: f32| {
            let (mut n, mut used, mut content, mut cut, mut j) = (1, indent, false, None, 0);
            while let Some(t) = self.toks.get(j) {
                let space = matches!(t.k, Tk::Space(..));
                if matches!(t.k, Tk::Br(..)) {
                    (n, used, content, cut) = (n + 1, 0.0, false, None);
                } else if used + t.w > w + 0.02 && t.w > 0.0 && !space {
                    j = cut?;
                    (n, used, content, cut) = (n + 1, 0.0, false, None);
                    continue;
                } else if content || !matches!(t.k, Tk::Space(_, _, true)) {
                    used += t.w;
                    content |= matches!(t.k, Tk::Word(..));
                    cut = if t.brk { Some(j + 1) } else { cut };
                }
                j += 1;
            }
            Some(n)
        };
        let Some(n) = lines(w).filter(|n| (2..=6).contains(n)) else { return f32::MAX };
        let (mut lo, mut hi) = (0.0, w);
        while hi - lo > 0.5 {
            let mid = (lo + hi) / 2.0;
            if lines(mid) == Some(n) { hi = mid } else { lo = mid }
        }
        hi
    }
}

/// Pezzo messo su una riga.
struct Piece {
    t: usize,
    a: u32,
    b: u32,
    w: f32,
    f: Option<Rc<Frag>>,
    /// Puntini di sospensione, al posto di ciò che non entra.
    dots: bool,
}

/// Riga da emettere.
struct Line {
    x: f32,
    y: f32,
    w: f32,
    indent: f32,
    /// Finisce con un a capo o con il testo: non si giustifica.
    last: bool,
    content: bool,
    /// Tagliare con i puntini se non entra; o comunque (`line-clamp`).
    dots: bool,
    clamp: bool,
}

/// Elemento in linea aperto mentre si emette una riga.
struct Level {
    ink: u32,
    x: f32,
    y: f32,
    /// Altezza del suo carattere; niente in una riga vuota.
    h: f32,
    first: bool,
    out: Out,
}

/// Intero più vicino, per misure non negative.
fn round(v: f32) -> f32 {
    (v + 0.5) as i32 as f32
}

/// Ideogrammi ed emoji: fra l'uno e l'altro si va a capo senza spazi.
fn cjk(c: char) -> bool {
    matches!(c as u32, 0x2e80..=0x9fff | 0xac00..=0xd7af | 0xf900..=0xfaff | 0xff00..=0xff60 | 0x1f300..=0x1f3fa | 0x1f400..=0x1faff | 0x20000..=0x3ffff)
}

/// La parola finisce con un trattino morbido?
fn soft(r: &Run, p: Option<&Piece>) -> bool {
    p.is_some_and(|p| r.buf[p.a as usize..p.b as usize].ends_with('\u{ad}'))
}

/// Segni che tengono con sé quello che segue.
const OPEN: &str = "'([{«»‘’‚“”„‹›「『【〔〈《（［｛\u{a0}\u{202f}\u{2007}\u{2060}";
/// Segni che restano con quello che precede.
const SHUT: &str = "!),.:;?]}/'\"«»‘’“”‹›…–‐\u{a0}\u{202f}\u{2007}\u{2060}、。，．：；？！）］｝」』】〕〉》ー々ぁぃぅぇぉっゃゅょァィゥェォッャュョ";

/// Si può andare a capo fra `p` e `c`? Le stesse scelte di Chromium; `o` è il segno prima di `p`.
fn breaks(o: char, p: char, c: char) -> bool {
    if joiner(c) || p == '\u{200d}' || matches!(c, '\u{1f3fb}'..='\u{1f3ff}') || OPEN.contains(p) {
        return false;
    }
    if SHUT.contains(c) {
        return p == '-' && matches!(c, '"' | '\'');
    }
    match (p, c) {
        // Un meno davanti a un numero resta con lui.
        ('-', '0'..='9') => o.is_ascii_alphanumeric(),
        ('-', _) => c != '$',
        ('?', _) => true,
        ('–' | '—' | '…' | '‐', _) => !matches!(c, '-' | '|' | '—'),
        (_, '(' | '<' | '[' | '{') => cjk(p) || (p.is_ascii_punctuation() && !"$/<@^_`".contains(p)),
        ('"', _) => false,
        ('!' | '/' | '|' | '}', _) if !c.is_ascii() => true,
        (_, '—') => true,
        _ => (cjk(p) && !matches!(c, '-' | '|' | '%')) || (cjk(c) && !"$+\\".contains(p)),
    }
}

impl<'a> Layout<'a> {
    // --- Misura del testo --------------------------------------------------------------------------

    fn face(&mut self, s: &ComputedStyle) -> usize {
        self.faces.iter().position(|f| f.want.suits(s)).unwrap_or_else(|| {
            if self.faces.len() == crate::font::FACES {
                // troppi: vale il primo della stessa famiglia
                return self.faces.iter().position(|f| f.want.families == s.font_family).unwrap_or(0);
            }
            self.faces.push(self.i.face(s));
            self.faces.len() - 1
        })
    }

    /// Avanzamento di una lettera da sola, in em.
    fn advance(&self, face: usize, c: char) -> f32 {
        self.faces[face].width(c.encode_utf8(&mut [0; 4]), 1.0, (0.0, 0.0))
    }

    fn text_w(&self, face: usize, s: &ComputedStyle, text: &str) -> f32 {
        self.faces[face].width(text, s.font_size, (s.letter_spacing, s.word_spacing))
    }

    /// Larghezza di un testo su una riga con lo stile `s`.
    pub fn measure_in(&mut self, text: &str, s: &ComputedStyle) -> f32 {
        let f = self.face(s);
        self.text_w(f, s, text)
    }

    /// Ascendente e discendente in px, interi: così le righe cadono sui pixel, come negli altri
    /// browser.
    pub fn metrics(&mut self, s: &ComputedStyle) -> (f32, f32) {
        let f = self.face(s);
        (round(self.faces[f].line.0 * s.font_size), round(self.faces[f].line.1 * s.font_size))
    }

    /// Altezza di una riga: quella chiesta o, con `normal`, quella del carattere.
    pub fn line_h(&mut self, s: &ComputedStyle) -> f32 {
        if s.line_height != LineHeight::Normal {
            return s.line_height_px();
        }
        self.own_line_h(s)
    }

    /// Altezza di riga che il carattere vuole per sé.
    pub fn own_line_h(&mut self, s: &ComputedStyle) -> f32 {
        let (a, d) = self.metrics(s);
        let f = self.face(s);
        a + d + round(self.faces[f].line.2 * s.font_size)
    }

    /// Larghezza di un campo da `n` lettere, come negli altri browser: `n` volte quella media del
    /// carattere (e il resto della più larga, per i campi su una riga).
    pub fn field_w(&mut self, n: f32, s: &ComputedStyle, line: bool) -> f32 {
        let zero = self.measure_in("0", s);
        let f = self.face(s);
        let (avg, max) = self.faces[f].room;
        let (avg, max) = (avg * s.font_size, round(max * s.font_size));
        let avg = avg.max(round(avg));
        // Media assente, falsata da ideogrammi, o di caratteri che gli altri browser non ascoltano:
        // vale lo zero.
        let deaf = s.font_family.first().is_some_and(|f| ["courier", "geneva", "helvetica", "lucida grande", "monaco", "times"].iter().any(|k| f.eq_ignore_ascii_case(k)));
        ceil(if deaf || avg <= 0.0 || avg > zero * 1.7 {
            zero * n
        } else {
            n * avg + if line { (max - avg).max(0.0) } else { 0.0 }
        })
    }

    /// Dove comincia una riga di testo sola, centrata in un campo alto `h`.
    pub fn mid(&mut self, h: f32, s: &ComputedStyle) -> f32 {
        let (a, d) = self.metrics(s);
        let lh = self.field_h(s);
        (h - lh) / 2.0 + floor((lh - a - d) / 2.0)
    }

    /// Altezza di riga di un campo: se è stretta quanto il carattere, che resterebbe tagliato, vale quella normale.
    pub fn field_h(&mut self, s: &ComputedStyle) -> f32 {
        let lh = self.line_h(s);
        if lh > s.font_size { lh } else { self.own_line_h(s) }
    }

    /// Testo su una riga come frammento a sé (segni degli elenchi, controlli).
    pub fn text_frag(&mut self, n: NodeId, s: &'a ComputedStyle, text: String) -> Frag {
        let ink = self.ink(n, s, Deco::default());
        let w = self.text_w(ink.face, s, &text);
        let mut f = self.word_frag(&ink, text, w, 0.0);
        if let Kind::Text(t) = &mut f.kind {
            t.mark = true;
        }
        f
    }

    fn word_frag(&self, ink: &Ink<'a>, text: String, w: f32, space: f32) -> Frag {
        let h = ink.asc + ink.desc;
        let t = TextFrag { text, face: self.faces[ink.face].clone(), base: ink.asc, deco: ink.deco, space, mark: false };
        Frag { node: ink.node, kind: Kind::Text(Box::new(t)), w, h, pad: [0.0; 4], kids: Vec::new(), base: Some((ink.asc, ink.asc)), over: (w, h), clip: false, oof: Vec::new(), hdep: false }
    }

    fn ink(&mut self, node: NodeId, s: &'a ComputedStyle, up: Deco) -> Ink<'a> {
        let face = self.face(s);
        let (asc, desc) = self.metrics(s);
        // Lo spazio sopra è intero: la linea di base non cade a metà di un pixel.
        let lh = self.line_h(s);
        let above = asc + crate::math::floor((lh - asc - desc) / 2.0);
        let own = s.underline || s.line_through;
        let deco = Deco { under: up.under || s.underline, strike: up.strike || s.line_through, color: if own { Some(s.deco_color.unwrap_or(s.color)) } else { up.color } };
        Ink { node, s, face, asc, desc, above, below: lh - above, deco }
    }

    /// Decorazioni che arrivano a `n` dagli antenati nello stesso flusso.
    fn deco(&self, mut n: NodeId) -> Deco {
        let mut d = Deco::default();
        while let Some(s) = self.i.styles.get(n) {
            if s.underline || s.line_through {
                d.under |= s.underline;
                d.strike |= s.line_through;
                d.color.get_or_insert(s.deco_color.unwrap_or(s.color));
            }
            if s.float || is_abs(s) || matches!(s.display, Display::InlineBlock | Display::InlineFlex | Display::InlineTable) {
                break;
            }
            let Some(p) = self.i.doc.parent(n) else { break };
            n = p;
        }
        d
    }

    // --- Pezzi -------------------------------------------------------------------------------------

    fn run(&mut self, n: NodeId, s: &'a ComputedStyle, nodes: &[NodeId]) -> Rc<Run<'a>> {
        if let Some(r) = self.runs.get(&nodes[0]) {
            return r.clone();
        }
        let up = self.deco(n);
        let ink = self.ink(n, s, up);
        let mut r = Run { buf: String::from(EXTRA), toks: Vec::new(), inks: alloc::vec![ink], space: true, last: None, full: false };
        if s.display == Display::ListItem && s.list_inside && s.list_style != ListStyle::None && self.kids(n).iter().find(|&&k| !self.is_text(k) || !self.i.doc.text_content(k).trim().is_empty()).map_or(false, |k| nodes.contains(k)) {
            match self.mark(n, s) {
                Ok(_) => r.toks.push(Tok { k: Tk::Mark, w: s.font_size * 0.85, ink: 0, brk: false }),
                Err(t) => {
                    self.words(&mut r, &t, 0);
                    r.toks.push(Tok { k: Tk::Mark, w: s.font_size * 0.3, ink: 0, brk: false });
                }
            }
        }
        for &k in nodes {
            self.collect(&mut r, k, 0);
        }
        let r = Rc::new(r);
        self.runs.insert(nodes[0], r.clone());
        r
    }

    fn collect(&mut self, r: &mut Run<'a>, n: NodeId, up: u32) {
        let doc = self.i.doc;
        let grow = |v: usize, size: usize| v * 3 * size;
        if self.full(100) || !self.room(grow(r.toks.capacity(), size_of::<Tok>()) + grow(r.inks.capacity(), size_of::<Ink>())) {
            return;
        }
        let e = match &doc.node(n).data {
            NodeData::Text(t) => return self.words(r, t, up),
            NodeData::Element(e) => e,
            _ => return,
        };
        let s = self.style(n);
        let wrap = !matches!(r.inks[up as usize].s.white_space, WhiteSpace::Pre | WhiteSpace::Nowrap);
        let mut push = |k: Tk, w: f32, ink: u32, brk: bool| r.toks.push(Tok { k, w, ink, brk });
        if is_abs(s) {
            push(Tk::Abs(n), 0.0, up, false);
        } else if s.float {
            push(Tk::Float(n), 0.0, up, false);
        } else if e.name == "br" {
            push(Tk::Br(s.clear, n), 0.0, up, false);
            r.space = true;
        } else if e.name == "wbr" {
            let at = r.buf.len() as u32;
            push(Tk::Word(at, at), 0.0, up, true);
        } else if !inline_level(s) {
            push(Tk::Block(n), 0.0, up, false);
            r.space = true;
        } else if s.display != Display::Inline || self.natural(n, s).is_some() {
            // Si può andare a capo prima e dopo un box atomico.
            if wrap {
                if let Some(t) = r.toks.iter_mut().rev().find(|t| !matches!(t.k, Tk::Open(_))) {
                    t.brk = true;
                }
            }
            r.toks.push(Tok { k: Tk::Atom(n), w: 0.0, ink: up, brk: wrap });
            r.space = false;
        } else {
            let edge = |i: usize| mar(s.margin[i], 0.0) + s.padding[i].resolve(0.0) + s.border(i);
            let ink = self.ink(n, s, r.inks[up as usize].deco);
            r.inks.push(ink);
            let i = r.inks.len() as u32 - 1;
            r.toks.push(Tok { k: Tk::Open(n), w: edge(3), ink: i, brk: false });
            for &k in self.kids(n).iter() {
                self.collect(r, k, i);
            }
            r.toks.push(Tok { k: Tk::Close, w: edge(1), ink: i, brk: false });
        }
    }

    /// Spezza un testo in parole e spazi, con maiuscole, tabulazioni e punti di a capo.
    fn words(&mut self, r: &mut Run<'a>, text: &str, ink: u32) {
        let s = r.inks[ink as usize].s;
        let ws = s.white_space;
        let (coll, wrap) = (collapses(ws), !matches!(ws, WhiteSpace::Pre | WhiteSpace::Nowrap));
        let lines = matches!(ws, WhiteSpace::Pre | WhiteSpace::PreWrap | WhiteSpace::PreLine);
        if !self.room((r.buf.len() + text.len()) * 3) {
            return;
        }
        r.last = None;
        let (mut a, mut col, mut cap, mut prev) = (r.buf.len(), 0usize, true, (' ', ' '));
        for c in text.chars() {
            if r.full {
                return;
            }
            if c == '\n' && lines {
                self.word(r, &mut a, ink, false);
                self.tok(r, Tok { k: Tk::Br((false, false), NodeId::MAX), w: 0.0, ink, brk: false });
                (r.space, r.last, col, cap, prev) = (coll, None, 0, true, (' ', ' '));
                continue;
            }
            if matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}') {
                (cap, prev) = (true, (' ', ' '));
                if !coll && c == '\r' {
                    continue;
                }
                let n = if c == '\t' && !coll { 8 - col % 8 } else { 1 };
                col += n;
                if ws == WhiteSpace::Pre {
                    (0..n).for_each(|_| r.buf.push(' '));
                    continue;
                }
                self.word(r, &mut a, ink, false);
                if !coll || !r.space {
                    (0..n).for_each(|_| r.buf.push(' '));
                    let k = Tk::Space(a as u32, r.buf.len() as u32, coll);
                    self.text_tok(r, k, a, ink, wrap);
                    a = r.buf.len();
                }
                r.space = coll;
                continue;
            }
            if c == '\u{200b}' || c == '\u{ad}' {
                // Il trattino morbido resta in fondo alla parola: si vede solo se si va a capo lì.
                if wrap && c == '\u{ad}' && a < r.buf.len() {
                    r.buf.push(c);
                }
                self.word(r, &mut a, ink, wrap);
                continue;
            }
            if invisible(c) && !joiner(c) {
                continue;
            }
            if wrap && a < r.buf.len() && breaks(prev.0, prev.1, c) {
                self.word(r, &mut a, ink, true);
            }
            match s.text_transform {
                TextTransform::Uppercase => r.buf.extend(c.to_uppercase()),
                TextTransform::Lowercase => r.buf.extend(c.to_lowercase()),
                TextTransform::Capitalize if cap && c.is_alphanumeric() => r.buf.extend(c.to_uppercase()),
                _ => r.buf.push(c),
            }
            cap &= !c.is_alphanumeric();
            (prev, r.space) = ((prev.1, c), false);
            col += 1;
        }
        self.word(r, &mut a, ink, false);
    }

    /// Chiude la parola che comincia in `a`.
    fn word(&mut self, r: &mut Run<'a>, a: &mut usize, ink: u32, brk: bool) {
        let b = r.buf.len();
        if *a < b {
            self.text_tok(r, Tk::Word(*a as u32, b as u32), *a, ink, brk);
            *a = b;
        } else if brk {
            if let Some(t) = r.toks.last_mut() {
                t.brk = true;
            }
        }
    }

    /// Aggiunge il pezzo `k`, il testo di `buf` da `a` in poi.
    fn text_tok(&mut self, r: &mut Run<'a>, k: Tk, a: usize, ink: u32, brk: bool) {
        let Ink { s, face, .. } = r.inks[ink as usize];
        let (mut near, mut w, mut at) = (0.0, 0.0, a);
        while at < r.buf.len() {
            let t = &r.buf[at..];
            let t = &t[..part(t)];
            let k = self.faces[face].width_after(&mut r.last, t, s.font_size, (s.letter_spacing, s.word_spacing));
            if at == a {
                near = k.0;
            } else {
                w += k.0;
            }
            (w, at) = (w + k.1, at + t.len());
        }
        if let Some(t) = r.toks.last_mut().filter(|_| near != 0.0) {
            t.w += near;
        }
        self.tok(r, Tok { k, w, ink, brk });
    }

    fn tok(&mut self, r: &mut Run, t: Tok) {
        r.full |= !self.i.limit.push(&mut r.toks, t);
        self.short |= r.full;
    }

    /// Larghezza di quello che resta di una parola spezzata; oltre `most` non serve saperla.
    fn rest_w(&self, k: &Ink, mut t: &str, most: f32) -> f32 {
        // quasi sempre bastano le prime lettere
        let mut n = 64;
        while n < t.len().min(LONG) {
            let w = self.text_w(k.face, k.s, &t[..edge(t, n)]);
            if w > most {
                return w;
            }
            n *= 4;
        }
        let mut w = 0.0;
        while t.len() > LONG && w <= most {
            let at = part(t);
            w += self.text_w(k.face, k.s, &t[..at]);
            t = &t[at..];
        }
        if w > most { w } else { w + self.text_w(k.face, k.s, t) }
    }

    /// Larghezza minima (pezzo più lungo) e massima (senza a capo) di una sequenza.
    pub fn run_widths(&mut self, n: NodeId, s: &'a ComputedStyle, nodes: &[NodeId], first: bool) -> (f32, f32) {
        let r = self.run(n, s, nodes);
        let indent = if first { s.text_indent.resolve(0.0) } else { 0.0 };
        let (mut min, mut max) = (0.0f32, 0.0f32);
        // Riga e pezzo correnti; spazi in coda, che non contano se la riga finisce lì.
        let (mut line, mut piece, mut tail, mut side) = (indent, indent, 0.0f32, 0.0f32);
        for t in &r.toks {
            let st = r.inks[t.ink as usize].s;
            match t.k {
                Tk::Space(_, _, c) => {
                    line += t.w;
                    tail = if c { tail + t.w } else { 0.0 };
                    if t.brk {
                        min = min.max(piece);
                        piece = 0.0;
                    } else {
                        piece += t.w;
                    }
                    continue;
                }
                Tk::Br(..) => {
                    (min, max) = (min.max(piece), max.max(line - tail + side));
                    (line, piece, tail, side) = (0.0, 0.0, 0.0, 0.0);
                    continue;
                }
                Tk::Block(k) => {
                    let (a, b) = self.outer_widths(k);
                    (min, max) = (min.max(piece).max(a), max.max(line - tail + side).max(b));
                    (line, piece, tail, side) = (0.0, 0.0, 0.0, 0.0);
                    continue;
                }
                Tk::Float(k) => {
                    let (a, b) = self.outer_widths(k);
                    min = min.max(a);
                    side += b;
                    continue;
                }
                Tk::Abs(_) => continue,
                Tk::Atom(k) => {
                    let (a, b) = self.outer_widths(k);
                    line += b;
                    piece += a;
                }
                Tk::Word(a, b) if st.break_all || st.overflow_wrap == 2 => {
                    line += t.w;
                    let n = r.buf[a as usize..b as usize].chars().count().max(1) as f32;
                    min = min.max(t.w / n * 1.5);
                }
                _ => {
                    line += t.w;
                    piece += t.w;
                }
            }
            if t.w != 0.0 || matches!(t.k, Tk::Atom(_)) {
                tail = 0.0;
            }
            if t.brk {
                min = min.max(piece);
                piece = 0.0;
            }
        }
        let max = max.max(line - tail + side);
        (min.max(piece).min(max), max)
    }

    // --- Righe -------------------------------------------------------------------------------------

    /// Impagina una sequenza in linea in `sp` (da `sp.y` in giù); altezza, o `None` se non ci sono
    /// righe. `lines` conta le righe del blocco per `line-clamp`.
    #[allow(clippy::too_many_arguments)]
    pub fn inline(&mut self, n: NodeId, s: &'a ComputedStyle, nodes: &[NodeId], sp: &Space, first: bool, lines: &mut u32, out: &mut Out) -> Option<f32> {
        let r = self.run(n, s, nodes);
        let (x, w, lh) = (sp.x, sp.w, r.inks[0].above + r.inks[0].below);
        let toks = &r.toks;
        let (mut y, mut i, mut off) = (sp.y, 0usize, 0u32);
        let mut open: Vec<u32> = Vec::new();
        let (mut got, mut start) = (false, true);
        // Float già posizionati (indice del pezzo dopo l'ultimo) e margine dell'ultimo blocco.
        let mut done = 0usize;
        let mut below = 0.0f32;
        let fair = if s.balance { r.balanced(w, if first { s.text_indent.resolve(w) } else { 0.0 }) } else { f32::MAX };
        while i < toks.len() && !self.full(100) {
            if let Tk::Block(k) = toks[i].k {
                let ks = self.style(k);
                let (mt, mb) = (mar(ks.margin[0], w), mar(ks.margin[2], w));
                y += if mt >= 0.0 && below >= 0.0 { mt.max(below) } else { mt + below };
                let f = self.child(k, x, y, w, sp.h);
                let bx = x + self.block_x(s, ks, w, f.w);
                let (dx, dy) = self.nudge(ks, w, sp.h);
                out.line(f.base, y + dy);
                let h = f.h;
                out.put(bx + dx, y + dy, f);
                y += h;
                (below, got, start) = (mb, true, false);
                i += 1;
                continue;
            }
            let indent = if first && start { s.text_indent.resolve(w) } else { 0.0 };
            let (mut lx, mut lw) = self.line_space(x, w, y + below, lh);
            let mut line: Vec<Piece> = Vec::new();
            let mut abs: Vec<(usize, NodeId)> = Vec::new();
            let mut late: Vec<NodeId> = Vec::new();
            let (mut used, mut content, mut last, mut clear) = (indent, false, false, (false, false));
            // Ultimo punto di a capo: pezzi sulla riga, pezzo da cui riprendere, larghezza.
            let mut cut: Option<(usize, usize)> = None;
            let mut j = i;
            loop {
                let Some(&t) = toks.get(j) else {
                    last = true;
                    break;
                };
                match t.k {
                    Tk::Br(c, _) => {
                        line.push(Piece { t: j, a: 0, b: 0, w: 0.0, f: None, dots: false });
                        (j, off, last, content, clear) = (j + 1, 0, true, true, c);
                        closing(toks, &mut j, &mut line);
                        break;
                    }
                    Tk::Block(_) => {
                        last = true;
                        break;
                    }
                    Tk::Float(k) => {
                        if j >= done {
                            done = j + 1;
                            if late.is_empty() && (!content || used + self.float_width(k, w, sp.h) <= lw + 0.01) {
                                self.float(k, x, w, y + below, sp.h, out);
                                (lx, lw) = self.line_space(x, w, y + below, lh);
                            } else {
                                late.push(k);
                            }
                        }
                        j += 1;
                        continue;
                    }
                    Tk::Abs(k) => {
                        abs.push((line.len(), k));
                        j += 1;
                        continue;
                    }
                    Tk::Space(_, _, true) if !content => {
                        (j, off) = (j + 1, 0);
                        continue;
                    }
                    _ => {}
                }
                let ink = r.inks[t.ink as usize];
                let mut p = Piece { t: j, a: 0, b: 0, w: t.w, f: None, dots: false };
                match t.k {
                    Tk::Word(a, b) => {
                        (p.a, p.b) = (a + off, b);
                        if off > 0 {
                            p.w = self.rest_w(&ink, &r.buf[p.a as usize..b as usize], lw - used);
                        }
                    }
                    Tk::Space(a, b, _) => (p.a, p.b) = (a, b),
                    Tk::Atom(k) => {
                        let ks = self.style(k);
                        let f = self.layout(k, Cx::fit(w, sp.h));
                        p.w = f.w + mar(ks.margin[1], w) + mar(ks.margin[3], w);
                        p.f = Some(f);
                        if matches!(ks.height, crate::css::cascade::Size::Lp(l) if l.relative()) {
                            out.hdep = true;
                        }
                    }
                    _ => {}
                }
                if used + p.w > lw.min(fair) + 0.02 && p.w > 0.0 && !matches!(t.k, Tk::Space(..)) {
                    let word = matches!(t.k, Tk::Word(..)) && !matches!(ink.s.white_space, WhiteSpace::Pre | WhiteSpace::Nowrap);
                    if let Some((np, nt)) = cut.filter(|_| !(word && ink.s.break_all)) {
                        line.truncate(np);
                        abs.retain(|a| a.0 <= np);
                        (j, off) = (nt, 0);
                        closing(toks, &mut j, &mut line);
                        break;
                    }
                    if !content && lw < w {
                        // Troppo stretto accanto a un float: si scende.
                        if let Some(b) = self.line_below(x, w, y + below, lh).filter(|b| *b > y + below) {
                            y = b - below;
                            (lx, lw) = self.line_space(x, w, y + below, lh);
                            continue;
                        }
                    }
                    if word && (ink.s.overflow_wrap > 0 || ink.s.break_all) {
                        let (mut end, mut acc) = (p.a, 0.0);
                        for (k, c) in r.buf[p.a as usize..p.b as usize].char_indices() {
                            let cw = self.advance(ink.face, c) * ink.s.font_size + ink.s.letter_spacing;
                            if used + acc + cw > lw + 0.02 && (content || end > p.a) {
                                break;
                            }
                            acc += cw;
                            end = p.a + (k + c.len_utf8()) as u32;
                        }
                        if end < p.b {
                            if end > p.a {
                                off += end - p.a;
                                (p.b, p.w) = (end, acc);
                                line.push(p);
                                content = true;
                            }
                            break;
                        }
                    }
                }
                used += p.w;
                content |= !matches!(t.k, Tk::Open(_) | Tk::Close) && !(matches!(t.k, Tk::Word(a, b) if a == b)) || p.w != 0.0;
                if !self.i.limit.push(&mut line, p) {
                    (self.short, last) = (true, true);
                    break;
                }
                (j, off) = (j + 1, 0);
                if t.brk && (cut.is_none() || !soft(&r, line.last()) || used + self.text_w(ink.face, ink.s, "-") <= lw + 0.02) {
                    cut = Some((line.len(), j));
                }
            }
            if let Some(p) = line.last().filter(|_| !last && soft(&r, line.last())) {
                let (t, ink) = (p.t, r.inks[toks[p.t].ink as usize]);
                line.push(Piece { t, a: DOTS, b: DOTS + 1, w: self.text_w(ink.face, ink.s, "-"), f: None, dots: true });
            }
            if content {
                y += below;
                below = 0.0;
            }
            let more = |r: &Run, j: usize| r.toks[j.min(r.toks.len())..].iter().any(|t| matches!(t.k, Tk::Word(..) | Tk::Atom(_) | Tk::Block(_)));
            let clamp = content && s.line_clamp > 0 && *lines + 1 >= s.line_clamp;
            let l = Line { x: lx, y, w: lw, indent, last, content, dots: s.ellipsis && s.clips(), clamp: clamp && more(&r, j) };
            let h = self.emit(s, &r, line, &abs, l, sp, &mut open, out);
            if content {
                (got, start) = (true, false);
                *lines += 1;
            }
            y += h;
            for k in late {
                self.float(k, x, w, y, sp.h, out);
            }
            if clear != (false, false) {
                y = y.max(self.clear_here(clear));
            }
            i = j;
            if clamp {
                break;
            }
        }
        got.then_some(y + below - sp.y)
    }

    /// Impagina un blocco figlio a quota `y` del blocco corrente.
    fn child(&mut self, k: NodeId, x: f32, y: f32, w: f32, h: f32) -> Rc<Frag> {
        self.at(x, y, |l| l.layout(k, Cx::fill(w, h)))
    }

    /// Emette una riga; ne restituisce l'altezza (0 se non ha contenuto).
    #[allow(clippy::too_many_arguments)]
    fn emit(&mut self, s: &'a ComputedStyle, r: &Run<'a>, mut line: Vec<Piece>, abs: &[(usize, NodeId)], l: Line, sp: &Space, open: &mut Vec<u32>, out: &mut Out) -> f32 {
        let toks = &r.toks;
        // Gli spazi in fondo non occupano posto.
        for p in line.iter_mut().rev() {
            match toks[p.t].k {
                Tk::Space(_, _, c) if c || !l.last => (p.w, p.b) = (0.0, p.a),
                Tk::Open(_) | Tk::Close | Tk::Br(..) => {}
                _ => break,
            }
        }
        let mut used = l.indent + line.iter().map(|p| p.w).sum::<f32>();
        if l.clamp || (l.dots && used > l.w + 0.5) {
            self.cut_line(r, &mut line, l.w - l.indent);
            used = l.indent + line.iter().map(|p| p.w).sum::<f32>();
        }
        let free = (l.w - used).max(0.0);
        let spaces = line.iter().filter(|p| p.b > p.a && matches!(toks[p.t].k, Tk::Space(..))).count();
        let (dx, extra) = match s.text_align {
            TextAlign::Right => (free, 0.0),
            TextAlign::Center => (free / 2.0, 0.0),
            TextAlign::Justify if !l.last && spaces > 0 => (0.0, free / spaces as f32),
            _ => (0.0, 0.0),
        };
        // Primo giro: quanto sta sopra e sotto la linea di base.
        let quirk = self.i.doc.quirks != QuirksMode::NoQuirks;
        let words = line.iter().any(|p| matches!(toks[p.t].k, Tk::Word(..) | Tk::Space(..)));
        let strut = l.content && (!quirk || words);
        let bare = !line.iter().any(|p| matches!(toks[p.t].k, Tk::Atom(_)));
        let (mut up, mut down) = if strut { (r.inks[0].above, r.inks[0].below) } else { (0.0f32, 0.0f32) };
        let mut stack: Vec<(u32, f32)> = alloc::vec![(0, 0.0)];
        for &k in open.iter() {
            let (pi, ps) = *stack.last().unwrap();
            let ink = r.inks[k as usize];
            let sh = raise(&r.inks[pi as usize], ps, ink.s.vertical_align, ink.above, ink.below, ink.above + ink.below);
            if strut {
                (up, down) = (up.max(ink.above + sh), down.max(ink.below - sh));
            }
            stack.push((k, sh));
        }
        let opened: Vec<(u32, f32)> = stack.clone();
        let mut shift: Vec<f32> = Vec::with_capacity(line.len());
        let mut edges: Vec<(usize, bool, f32, f32)> = Vec::new();
        for (pi, p) in line.iter().enumerate() {
            let t = toks[p.t];
            let (ci, cs) = *stack.last().unwrap();
            let mut sh = cs;
            match t.k {
                Tk::Open(_) => {
                    let ink = r.inks[t.ink as usize];
                    sh = raise(&r.inks[ci as usize], cs, ink.s.vertical_align, ink.above, ink.below, ink.above + ink.below);
                    if strut {
                        (up, down) = (up.max(ink.above + sh), down.max(ink.below - sh));
                    }
                    stack.push((t.ink, sh));
                }
                Tk::Close if stack.len() > 1 => {
                    stack.pop();
                }
                Tk::Atom(k) if p.f.is_some() => {
                    let (a, b) = self.atom_metrics(k, p.f.as_ref().unwrap(), sp.w);
                    let ks = self.style(k);
                    let lh = self.line_h(ks);
                    match ks.vertical_align {
                        VAlign::Top | VAlign::Bottom => edges.push((pi, ks.vertical_align == VAlign::Top, a, b)),
                        va => {
                            sh = raise(&r.inks[ci as usize], cs, va, a, b, lh);
                            (up, down) = (up.max(a + sh), down.max(b - sh));
                        }
                    }
                }
                Tk::Word(..) | Tk::Br(..) if quirk && (bare || matches!(t.k, Tk::Word(..))) => {
                    let ink = r.inks[t.ink as usize];
                    (up, down) = (up.max(ink.above + sh), down.max(ink.below - sh));
                }
                _ => {}
            }
            shift.push(sh);
        }
        for &(_, top, a, b) in &edges {
            if a + b > up + down {
                if top { down = a + b - up } else { up = a + b - down }
            }
        }
        for (pi, top, a, b) in edges {
            shift[pi] = if top { up - a } else { b - down };
        }
        // Secondo giro: frammenti, con gli elementi in linea annidati.
        let bl = l.y + up;
        let mut cx = l.x + l.indent + dx;
        let mut lv: Vec<Level> = Vec::new();
        for &(k, sh) in &opened[1..] {
            lv.push(self.level(r, k, sh, cx, bl, sp.w, false, l.content));
        }
        // Dove comincerebbe un blocco: sotto la riga, se prima c'è qualcosa.
        let mut below = l.y;
        // Testo in attesa: stile, inizio, fine, ascissa, larghezza, spostamento.
        let mut txt: Option<(u32, u32, u32, f32, f32, f32)> = None;
        for (pi, p) in line.iter().enumerate() {
            for a in abs.iter().filter(|a| a.0 == pi) {
                self.flush(r, &mut txt, extra, bl, &mut lv, out);
                self.wait(a.1, cx, l.y, below, sp, &mut lv, out);
            }
            let t = toks[p.t];
            if !matches!(t.k, Tk::Open(_) | Tk::Close) {
                below = l.y + up + down;
            }
            let kind = if p.dots { Tk::Word(0, DOTS) } else { t.k };
            match kind {
                Tk::Word(..) | Tk::Space(..) => {
                    let w = p.w + if matches!(kind, Tk::Space(..)) && p.b > p.a { extra } else { 0.0 };
                    if p.b > p.a {
                        match &mut txt {
                            Some(t0) if t0.0 == t.ink && t0.2 == p.a && t0.5 == shift[pi] => (t0.2, t0.4) = (p.b, t0.4 + w),
                            _ => {
                                self.flush(r, &mut txt, extra, bl, &mut lv, out);
                                txt = Some((t.ink, p.a, p.b, cx, w, shift[pi]));
                            }
                        }
                    }
                    cx += w;
                }
                Tk::Br(_, n) if n != NodeId::MAX => {
                    self.flush(r, &mut txt, extra, bl, &mut lv, out);
                    let k = r.inks[t.ink as usize];
                    let f = Frag { node: n, kind: Kind::Inline(true, true), ..self.word_frag(&k, String::new(), 0.0, 0.0) };
                    put(&mut lv, out, cx, bl - shift[pi] - k.asc, Rc::new(f));
                }
                Tk::Open(_) => {
                    self.flush(r, &mut txt, extra, bl, &mut lv, out);
                    let ks = r.inks[t.ink as usize].s;
                    lv.push(self.level(r, t.ink, shift[pi], cx + mar(ks.margin[3], 0.0), bl, sp.w, true, l.content));
                    cx += p.w;
                }
                Tk::Close => {
                    self.flush(r, &mut txt, extra, bl, &mut lv, out);
                    cx += p.w;
                    if let Some(v) = lv.pop() {
                        let mr = mar(r.inks[v.ink as usize].s.margin[1], 0.0);
                        self.close(r, v, cx - mr, true, sp, &mut lv, out);
                    }
                }
                Tk::Atom(k) => {
                    self.flush(r, &mut txt, extra, bl, &mut lv, out);
                    if let Some(f) = &p.f {
                        let ks = self.style(k);
                        let (a, _) = self.atom_metrics(k, f, sp.w);
                        let (nx, ny) = self.nudge(ks, sp.w, sp.h);
                        put(&mut lv, out, cx + mar(ks.margin[3], sp.w) + nx, bl - shift[pi] - a + mar(ks.margin[0], sp.w) + ny, f.clone());
                    }
                    cx += p.w;
                }
                Tk::Mark => {
                    if let Ok(kind) = self.mark(r.inks[0].node, s) {
                        let b = s.font_size * if matches!(kind, super::BulletKind::Right | super::BulletKind::Down) { 0.5 } else { 0.35 };
                        put(&mut lv, out, cx, bl - 0.3 * s.font_size - b / 2.0, Rc::new(bullet(r.inks[0].node, kind, b, s.color)));
                    }
                    cx += p.w;
                }
                _ => {}
            }
        }
        self.flush(r, &mut txt, extra, bl, &mut lv, out);
        for a in abs.iter().filter(|a| a.0 >= line.len()) {
            self.wait(a.1, cx, l.y, below, sp, &mut lv, out);
        }
        *open = lv.iter().map(|v| v.ink).collect();
        while let Some(v) = lv.pop() {
            self.close(r, v, cx, false, sp, &mut lv, out);
        }
        if !l.content {
            return 0.0;
        }
        out.line(Some((bl, bl)), 0.0);
        up + down
    }

    /// Accorcia la riga a `w` mettendo i puntini.
    fn cut_line(&mut self, r: &Run<'a>, line: &mut Vec<Piece>, w: f32) {
        let mut acc = 0.0;
        let mut at = line.len();
        let mut ink = 0;
        for (i, p) in line.iter().enumerate() {
            let t = r.toks[p.t];
            let ew = self.text_w(r.inks[t.ink as usize].face, r.inks[t.ink as usize].s, "…");
            if matches!(t.k, Tk::Word(..) | Tk::Atom(_)) && acc + p.w + ew > w {
                (at, ink) = (i, t.ink);
                break;
            }
            acc += p.w;
        }
        let whole = at == line.len();
        if whole {
            // Tutto entra: i puntini vanno in coda all'ultima parola.
            let Some(i) = line.iter().rposition(|p| matches!(r.toks[p.t].k, Tk::Word(..))) else { return };
            (at, ink) = (i + 1, r.toks[line[i].t].ink);
        }
        let k = r.inks[ink as usize];
        let ew = self.text_w(k.face, k.s, "…");
        let t = if whole { line[at - 1].t } else { line[at].t };
        if !whole {
            if let Tk::Word(..) = r.toks[line[at].t].k {
                let p = &mut line[at];
                let (mut end, mut pw) = (p.a, 0.0);
                for (i, c) in r.buf[p.a as usize..p.b as usize].char_indices() {
                    let cw = self.advance(k.face, c) * k.s.font_size + k.s.letter_spacing;
                    if acc + pw + cw + ew > w {
                        break;
                    }
                    pw += cw;
                    end = p.a + (i + c.len_utf8()) as u32;
                }
                (p.b, p.w) = (end, pw);
                at += 1;
            }
        }
        let dots = Piece { t, a: 0, b: DOTS, w: ew, f: None, dots: true };
        // Dopo i puntini restano solo le chiusure degli elementi.
        let rest: Vec<Piece> = line.drain(at..).filter(|p| matches!(r.toks[p.t].k, Tk::Open(_) | Tk::Close)).collect();
        line.push(dots);
        line.extend(rest);
    }

    /// Sopra e sotto la linea di base di un box atomico, margini compresi.
    fn atom_metrics(&self, k: NodeId, f: &Frag, w: f32) -> (f32, f32) {
        let s = self.style(k);
        let (mt, mb) = (mar(s.margin[0], w), mar(s.margin[2], w));
        let b = match s.display {
            Display::InlineBlock if s.clips() && !matches!(self.name(k), "button" | "input" | "select" | "textarea") => None,
            Display::InlineBlock => f.base.map(|b| b.1),
            _ => f.base.map(|b| b.0),
        };
        match b {
            Some(b) => (mt + b, f.h - b + mb),
            None => (mt + f.h + mb, 0.0),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn level(&self, r: &Run<'a>, ink: u32, sh: f32, x: f32, bl: f32, w: f32, first: bool, full: bool) -> Level {
        let k = r.inks[ink as usize];
        let (a, h) = if full { (k.asc, k.asc + k.desc) } else { (0.0, 0.0) };
        Level { ink, x, y: bl - sh - a - k.s.padding[0].resolve(w) - k.s.border(0), h, first, out: Out::default() }
    }

    /// Chiude un elemento in linea: il suo pezzo su questa riga finisce a `right`.
    #[allow(clippy::too_many_arguments)]
    fn close(&mut self, r: &Run<'a>, v: Level, right: f32, last: bool, sp: &Space, lv: &mut Vec<Level>, out: &mut Out) {
        let k = r.inks[v.ink as usize];
        let s = k.s;
        let pad = [0, 1, 2, 3].map(|i| s.padding[i].resolve(sp.w));
        let top = pad[0] + s.border(0);
        let (w, h) = ((right - v.x).max(0.0), v.h + top + pad[2] + s.border(2));
        let mut o = v.out;
        if s.position != Position::Static {
            let oof = core::mem::take(&mut o.oof);
            let cb = Rect::new(s.border(3), s.border(0), w - s.border(1) - s.border(3), h - s.border(0) - s.border(2));
            self.absolutes(oof, cb, false, &mut o);
        }
        let f = Frag { node: k.node, kind: Kind::Inline(v.first, last), w, h, pad, kids: o.kids, base: Some((top + k.asc, top + k.asc)), over: o.over, clip: false, oof: o.oof, hdep: false };
        let (nx, ny) = self.nudge(s, sp.w, sp.h);
        put(lv, out, v.x + nx, v.y + ny, Rc::new(f));
    }

    fn flush(&mut self, r: &Run<'a>, txt: &mut Option<(u32, u32, u32, f32, f32, f32)>, extra: f32, bl: f32, lv: &mut Vec<Level>, out: &mut Out) {
        if let Some((ink, a, b, x, w, sh)) = txt.take() {
            if !self.room((b - a) as usize) {
                return;
            }
            let k = r.inks[ink as usize];
            let f = self.word_frag(&k, String::from(&r.buf[a as usize..b as usize]), w, extra);
            put(lv, out, x, bl - sh - k.asc, Rc::new(f));
        }
    }

    /// Box assoluto incontrato nella riga: ricorda dove sarebbe stato, in linea o come blocco (`below`).
    #[allow(clippy::too_many_arguments)]
    fn wait(&self, k: NodeId, cx: f32, y: f32, below: f32, sp: &Space, lv: &mut [Level], out: &mut Out) {
        let (x, y) = if self.style(k).was_inline { (cx, y) } else { (sp.x, below) };
        let (ox, oy, o) = match lv.last_mut() {
            Some(v) => (v.x, v.y, &mut v.out),
            None => (0.0, 0.0, out),
        };
        o.oof.push(Oof { node: k, x: x - ox, y: y - oy, ax: 0.0, ay: 0.0 });
    }
}

/// Chi si chiude subito dopo un a capo finisce sulla riga prima, con ciò che chiude.
fn closing(toks: &[Tok], j: &mut usize, line: &mut Vec<Piece>) {
    while let Some(t) = toks.get(*j).filter(|t| t.k == Tk::Close) {
        line.push(Piece { t: *j, a: 0, b: 0, w: t.w, f: None, dots: false });
        *j += 1;
    }
}

/// Mette un frammento nell'elemento in linea aperto, o nel blocco.
fn put(lv: &mut [Level], out: &mut Out, x: f32, y: f32, f: Rc<Frag>) {
    match lv.last_mut() {
        Some(v) => v.out.put(x - v.x, y - v.y, f),
        None => out.put(x, y, f),
    }
}

/// Quanto sale la linea di base di un box rispetto a quella della riga (`vertical-align`).
fn raise(p: &Ink, ps: f32, va: VAlign, above: f32, below: f32, lh: f32) -> f32 {
    let fs = p.s.font_size;
    ps + match va {
        VAlign::Baseline => 0.0,
        VAlign::Sub => -0.2 * fs,
        VAlign::Super => 0.34 * fs,
        VAlign::Middle => 0.25 * fs - (above - below) / 2.0,
        VAlign::TextTop => p.asc - above,
        VAlign::TextBottom => below - p.desc,
        VAlign::Top => p.above - above,
        VAlign::Bottom => below - p.below,
        VAlign::Len(l) => l.resolve(lh),
    }
}
