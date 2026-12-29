//! Lavagna libera nel formato aperto JSON Canvas 1.0 (jsoncanvas.org, lo stesso di Obsidian): schede di
//! testo, note (`file`), collegamenti web e gruppi su un piano infinito, frecce fra le schede.
//! Si legge quello che serve; i campi che non conosciamo (`fromSide`, `toEnd`, `background`…) tornano
//! com'erano quando si riscrive.
use alloc::{format, string::String, vec::Vec};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NodeKind {
    Text,
    File,
    Link,
    Group,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: String,
    pub kind: NodeKind,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// Testo Markdown, percorso del file, indirizzo o nome del gruppo.
    pub text: String,
    /// `"1"`..`"6"` (rosso, arancio, giallo, verde, ciano, viola) o `#rrggbb`; vuoto = nessuno.
    pub color: String,
    /// Campi che non usiamo, già in JSON (`,"subpath":"#x"`).
    pub extra: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub id: String,
    pub from: String,
    pub to: String,
    pub label: String,
    pub extra: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Canvas {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub extra: String,
}

/// Valore JSON quanto basta.
enum J {
    S(String),
    N(f64),
    A(Vec<J>),
    /// Chiave, valore e il suo testo com'è scritto nel file.
    O(Vec<Campo>),
    Other,
}

type Campo = (String, J, String);

/// I campi fuori da `noti`, di nuovo in JSON.
fn extra(o: &[Campo], noti: &[&str]) -> String {
    o.iter().filter(|x| !noti.contains(&x.0.as_str())).map(|x| format!(",{}:{}", q(&x.0), x.2)).collect()
}

struct P<'a> {
    b: &'a [u8],
    i: usize,
}

impl P<'_> {
    fn ws(&mut self) {
        while self.b.get(self.i).is_some_and(|c| c.is_ascii_whitespace()) {
            self.i += 1;
        }
    }
    fn val(&mut self, depth: u8) -> Option<J> {
        self.ws();
        let c = *self.b.get(self.i)?;
        if depth > 32 {
            return None;
        }
        match c {
            b'{' | b'[' => {
                self.i += 1;
                let mut o = Vec::new();
                let mut a = Vec::new();
                loop {
                    self.ws();
                    match self.b.get(self.i)? {
                        b'}' | b']' => {
                            self.i += 1;
                            return Some(if c == b'{' { J::O(o) } else { J::A(a) });
                        }
                        b',' => self.i += 1,
                        _ if c == b'{' => {
                            let J::S(k) = self.val(depth + 1)? else { return None };
                            self.ws();
                            (self.b.get(self.i)? == &b':').then_some(())?;
                            self.i += 1;
                            self.ws();
                            let st = self.i;
                            let v = self.val(depth + 1)?;
                            let grezzo = core::str::from_utf8(&self.b[st..self.i]).ok()?;
                            o.push((k, v, String::from(grezzo)));
                        }
                        _ => a.push(self.val(depth + 1)?),
                    }
                }
            }
            b'"' => {
                self.i += 1;
                let mut s = Vec::new();
                loop {
                    match *self.b.get(self.i)? {
                        b'"' => break,
                        b'\\' => {
                            self.i += 1;
                            let e = *self.b.get(self.i)?;
                            match e {
                                b'n' => s.push(b'\n'),
                                b't' => s.push(b'\t'),
                                b'r' => {}
                                b'u' => {
                                    let h = core::str::from_utf8(self.b.get(self.i + 1..self.i + 5)?).ok()?;
                                    let ch = char::from_u32(u32::from_str_radix(h, 16).ok()?).unwrap_or('\u{FFFD}');
                                    s.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
                                    self.i += 4;
                                }
                                _ => s.push(e),
                            }
                        }
                        c => s.push(c),
                    }
                    self.i += 1;
                }
                self.i += 1;
                Some(J::S(String::from_utf8(s).ok()?))
            }
            _ => {
                let st = self.i;
                while self.b.get(self.i).is_some_and(|c| !b",}] \n\r\t".contains(c)) {
                    self.i += 1;
                }
                let t = core::str::from_utf8(&self.b[st..self.i]).ok()?;
                (self.i > st).then_some(())?;
                Some(t.parse::<f64>().map_or(J::Other, J::N))
            }
        }
    }
}

fn get<'a>(o: &'a [Campo], k: &str) -> Option<&'a J> {
    o.iter().find(|x| x.0 == k).map(|x| &x.1)
}
fn s(o: &[Campo], k: &str) -> String {
    match get(o, k) {
        Some(J::S(s)) => s.clone(),
        _ => String::new(),
    }
}
fn n(o: &[Campo], k: &str) -> i32 {
    match get(o, k) {
        Some(J::N(v)) => *v as i32,
        _ => 0,
    }
}

/// Testo JSON di una stringa.
fn q(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 32 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

impl Canvas {
    /// Legge un file `.canvas`; quello che non si capisce resta fuori (mai un errore).
    pub fn parse(src: &str) -> Canvas {
        let mut c = Canvas::default();
        let Some(J::O(top)) = (P { b: src.as_bytes(), i: 0 }).val(0) else { return c };
        if let Some(J::A(ns)) = get(&top, "nodes") {
            for x in ns {
                let J::O(o) = x else { continue };
                let (kind, text) = match s(o, "type").as_str() {
                    "file" => (NodeKind::File, s(o, "file")),
                    "link" => (NodeKind::Link, s(o, "url")),
                    "group" => (NodeKind::Group, s(o, "label")),
                    _ => (NodeKind::Text, s(o, "text")),
                };
                let testo = ["text", "file", "url", "label"][kind as usize];
                let extra = extra(o, &["id", "type", testo, "x", "y", "width", "height", "color"]);
                c.nodes.push(Node { id: s(o, "id"), kind, x: n(o, "x"), y: n(o, "y"), w: n(o, "width").max(40), h: n(o, "height").max(30), text, color: s(o, "color"), extra });
            }
        }
        if let Some(J::A(es)) = get(&top, "edges") {
            for x in es {
                let J::O(o) = x else { continue };
                let extra = extra(o, &["id", "fromNode", "toNode", "label"]);
                c.edges.push(Edge { id: s(o, "id"), from: s(o, "fromNode"), to: s(o, "toNode"), label: s(o, "label"), extra });
            }
        }
        c.extra = extra(&top, &["nodes", "edges"]);
        c
    }

    /// Il file `.canvas`, a capo come lo scrive Obsidian (gruppi prima, così stanno sotto).
    pub fn write(&self) -> String {
        let mut o = String::from("{\n\t\"nodes\":[");
        let mut ns: Vec<&Node> = self.nodes.iter().collect();
        ns.sort_by_key(|n| n.kind != NodeKind::Group);
        for (i, n) in ns.iter().enumerate() {
            let (t, k) = match n.kind {
                NodeKind::Text => ("text", "text"),
                NodeKind::File => ("file", "file"),
                NodeKind::Link => ("link", "url"),
                NodeKind::Group => ("group", "label"),
            };
            o.push_str(&format!("{}\n\t\t{{\"id\":{},\"type\":\"{t}\",\"{k}\":{},\"x\":{},\"y\":{},\"width\":{},\"height\":{}", if i > 0 { "," } else { "" }, q(&n.id), q(&n.text), n.x, n.y, n.w, n.h));
            if !n.color.is_empty() {
                o.push_str(&format!(",\"color\":{}", q(&n.color)));
            }
            o.push_str(&n.extra);
            o.push('}');
        }
        o.push_str("\n\t],\n\t\"edges\":[");
        for (i, e) in self.edges.iter().enumerate() {
            o.push_str(&format!("{}\n\t\t{{\"id\":{},\"fromNode\":{},\"toNode\":{}", if i > 0 { "," } else { "" }, q(&e.id), q(&e.from), q(&e.to)));
            if !e.label.is_empty() {
                o.push_str(&format!(",\"label\":{}", q(&e.label)));
            }
            o.push_str(&e.extra);
            o.push('}');
        }
        o.push_str("\n\t]");
        o.push_str(&self.extra);
        o.push_str("\n}\n");
        o
    }

    /// Un id che non c'è ancora (16 cifre esadecimali come Obsidian).
    pub fn fresh_id(&self, seed: u64) -> String {
        let mut x = seed ^ 0x9E37_79B9_7F4A_7C15;
        loop {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let id = format!("{x:016x}");
            if !self.nodes.iter().any(|n| n.id == id) && !self.edges.iter().any(|e| e.id == id) {
                return id;
            }
        }
    }

    pub fn node(&self, id: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.id == id)
    }

    /// Toglie la scheda `i` con le sue frecce.
    pub fn remove(&mut self, i: usize) {
        let id = self.nodes.remove(i).id;
        self.edges.retain(|e| e.from != id && e.to != id);
    }

    /// Freccia da `a` a `b` (se non c'è già e non è su sé stessa).
    pub fn link(&mut self, a: &str, b: &str) -> bool {
        if a == b || self.edges.iter().any(|e| e.from == a && e.to == b) {
            return false;
        }
        let id = self.fresh_id(self.edges.len() as u64 * 7919 + a.len() as u64);
        self.edges.push(Edge { id, from: a.into(), to: b.into(), label: String::new(), extra: String::new() });
        true
    }
}
