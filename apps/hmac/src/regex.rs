//! Espressioni regolari POSIX (`regcomp`, `regexec`). La più lunga tra le corrispondenze che cominciano prima; ogni stato si
//! prova una volta sola per posizione, quindi il tempo cresce col testo e non esplode. I rimandi (`\1`) tolgono la garanzia.
use crate::*;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ptr::null_mut;

enum Node { Set(Set), Bol, Eol, Edge(u8), Back(usize), Group(usize, Box<Node>), Cat(Vec<Node>), Alt(Vec<Node>), Rep(Box<Node>, u32, u32, bool) }
#[derive(Clone)]
struct Set { not: bool, list: Vec<(u32, u32)> }
enum Op { Set(usize), Bol, Eol, Edge(u8), Back(usize), Save(usize), Split(usize, usize), Jump(usize), End }
pub struct Prog { ops: Vec<Op>, sets: Vec<Set>, groups: usize, fold: bool, lines: bool, backs: bool }
/// `regex_t`.
#[repr(C)]
pub struct Regex { magic: i32, groups: usize, end: *const u8, prog: *mut Prog }

struct Parser<'a> { s: &'a [u8], i: usize, ext: bool, plus: bool, groups: usize, backs: bool }
type Res<T> = Result<T, i32>;

fn lower(c: u32) -> u32 {
    char::from_u32(c).and_then(|c| c.to_lowercase().next()).map_or(c, |c| c as u32)
}
/// Un carattere UTF-8 e la sua lunghezza; un byte sbagliato vale per sé.
fn char_at(s: &[u8], i: usize) -> Option<(u32, usize)> {
    let c = *s.get(i)?;
    let n = match c { 0..=0xBF => 1, 0xC0..=0xDF => 2, 0xE0..=0xEF => 3, _ => 4 };
    Some(s.get(i..i + n).and_then(|b| core::str::from_utf8(b).ok()).and_then(|t| t.chars().next()).map_or((c as u32, 1), |c| (c as u32, n)))
}
fn class(name: &[u8]) -> Option<&'static [(u32, u32)]> {
    // Oltre l'ASCII contano come lettere le scritture, non i segni.
    Some(match name {
        b"alpha" => &[(65, 90), (97, 122), (0xC0, 0x2FFF), (0x3040, 0x10FFFF)], b"digit" => &[(48, 57)], b"alnum" => &[(48, 57), (65, 90), (97, 122), (0xC0, 0x2FFF), (0x3040, 0x10FFFF)],
        b"upper" => &[(65, 90), (0xC0, 0xDE)], b"lower" => &[(97, 122), (0xDF, 0xFF)], b"space" => &[(9, 13), (32, 32)], b"blank" => &[(9, 9), (32, 32)], b"punct" => &[(33, 47), (58, 64), (91, 96), (123, 126)],
        b"print" => &[(32, 126), (0xA0, 0x10FFFF)], b"graph" => &[(33, 126), (0xA1, 0x10FFFF)], b"cntrl" => &[(0, 31), (127, 127)], b"xdigit" => &[(48, 57), (65, 70), (97, 102)], b"word" => &[(48, 57), (65, 90), (95, 95), (97, 122), (0xC0, 0x2FFF)],
        _ => return None,
    })
}
fn word(c: Option<u32>) -> bool {
    c.is_some_and(|c| class(b"word").unwrap_or(&[]).iter().any(|r| r.0 <= c && c <= r.1))
}

impl Parser<'_> {
    fn at(&self, t: &[u8]) -> bool { self.s[self.i..].starts_with(t) }
    fn eat(&mut self, t: &[u8]) -> bool { let y = self.at(t); if y { self.i += t.len(); } y }
    fn open(&self) -> &'static [u8] { if self.ext { b"(" } else { b"\\(" } }
    fn close(&self) -> &'static [u8] { if self.ext { b")" } else { b"\\)" } }
    fn alt(&mut self, deep: usize) -> Res<Node> {
        if deep > 200 { return Err(12); }
        let mut v = alloc::vec![self.cat(deep)?];
        while self.eat(if self.ext { b"|" } else { b"\\|" }) { v.push(self.cat(deep)?); }
        Ok(if v.len() == 1 { v.remove(0) } else { Node::Alt(v) })
    }
    fn cat(&mut self, deep: usize) -> Res<Node> {
        let mut v = Vec::new();
        while self.i < self.s.len() && !self.at(if self.ext { b"|" } else { b"\\|" }) && !(self.at(self.close()) && (deep > 0 || !self.ext)) {
            let a = self.atom(deep, v.is_empty())?;
            v.push(self.repeat(a)?);
        }
        Ok(Node::Cat(v))
    }
    fn repeat(&mut self, mut a: Node) -> Res<Node> {
        loop {
            let (lo, hi) = if self.eat(b"*") { (0, u32::MAX) } else if self.eat(if self.ext { b"+" } else { b"\\+" }) { (1, u32::MAX) } else if self.eat(if self.ext { b"?" } else { b"\\?" }) { (0, 1) }
                else if self.at(if self.ext { b"{" } else { b"\\{" }) && (!self.ext || self.s.get(self.i + 1).is_some_and(u8::is_ascii_digit)) {
                    self.i += if self.ext { 1 } else { 2 };
                    let lo = self.number().ok_or(10)?;
                    let hi = if self.eat(b",") { self.number().unwrap_or(u32::MAX) } else { lo };
                    if !self.eat(if self.ext { b"}" } else { b"\\}" }) { return Err(9); }
                    if lo > 255 || hi < lo || hi != u32::MAX && hi > 255 { return Err(10); }
                    (lo, hi)
                } else { return Ok(a) };
            let lazy = self.plus && self.eat(b"?");
            a = Node::Rep(Box::new(a), lo, hi, !lazy);
        }
    }
    fn number(&mut self) -> Option<u32> {
        let n = self.s[self.i..].iter().take_while(|c| c.is_ascii_digit()).count();
        let v = core::str::from_utf8(&self.s[self.i..self.i + n]).ok()?.parse().ok()?;
        self.i += n;
        Some(v)
    }
    fn atom(&mut self, deep: usize, first: bool) -> Res<Node> {
        if self.eat(self.open()) {
            let k = if self.plus && self.eat(b"?:") { 0 } else { self.groups += 1; self.groups };
            let n = self.alt(deep + 1)?;
            if !self.eat(self.close()) { return Err(8); }
            return Ok(if k == 0 { n } else { Node::Group(k, Box::new(n)) });
        }
        if !self.ext && self.at(b"\\)") { return Err(8); }
        let (c, n) = char_at(self.s, self.i).ok_or(2)?;
        self.i += n;
        let one = |c: u32| Ok(Node::Set(Set { not: false, list: alloc::vec![(c, c)] }));
        match c as u8 as char {
            _ if c > 126 => one(c),
            '.' => Ok(Node::Set(Set { not: true, list: Vec::new() })),
            '[' if self.eat(b"[:<:]]") => Ok(Node::Edge(b'<')),
            '[' if self.eat(b"[:>:]]") => Ok(Node::Edge(b'>')),
            '[' => self.set(),
            '^' if self.ext || first => Ok(Node::Bol),
            '$' if self.ext || self.i == self.s.len() || self.at(b"\\)") || self.at(b"\\|") => Ok(Node::Eol),
            '*' if first && !self.ext => one(c),
            '*' | '+' | '?' if self.ext => Err(13),
            '\\' => {
                let (e, n) = char_at(self.s, self.i).ok_or(5)?;
                self.i += n;
                let of = |k: &[u8], not| Ok(Node::Set(Set { not, list: class(k).unwrap_or(&[]).to_vec() }));
                match e as u8 as char {
                    _ if e > 126 => one(e),
                    '1'..='9' => { let k = e as usize - 48; if k > self.groups { return Err(6); } self.backs = true; Ok(Node::Back(k)) }
                    'd' => of(b"digit", false), 'D' => of(b"digit", true), 's' => of(b"space", false), 'S' => of(b"space", true), 'w' => of(b"word", false), 'W' => of(b"word", true),
                    'b' | 'B' | '<' | '>' => Ok(Node::Edge(e as u8)),
                    'n' => one(10), 't' => one(9), 'r' => one(13), 'f' => one(12), 'e' => one(27), 'a' => one(7),
                    _ => one(e),
                }
            }
            _ => one(c),
        }
    }
    fn set(&mut self) -> Res<Node> {
        let not = self.eat(b"^");
        let (mut list, start) = (Vec::new(), self.i);
        loop {
            if self.i >= self.s.len() { return Err(7); }
            if self.i > start && self.eat(b"]") { break; }
            if self.eat(b"[:") {
                let n = self.s[self.i..].windows(2).position(|w| w == b":]").ok_or(7)?;
                list.extend_from_slice(class(&self.s[self.i..self.i + n]).ok_or(4)?);
                self.i += n + 2;
                continue;
            }
            let a = self.end()?;
            let b = if self.at(b"-") && self.s.get(self.i + 1).is_some_and(|c| *c != b']') { self.i += 1; self.end()? } else { a };
            if b < a { return Err(11); }
            list.push((a, b));
        }
        Ok(Node::Set(Set { not, list }))
    }
    /// Un estremo dentro le quadre: un carattere, o `[.x.]` e `[=x=]`.
    fn end(&mut self) -> Res<u32> {
        let odd = if self.at(b"[.") { Some(b".]") } else if self.at(b"[=") { Some(b"=]") } else { None };
        if odd.is_some() { self.i += 2; }
        let (mut c, n) = char_at(self.s, self.i).ok_or(7)?;
        self.i += n;
        if self.plus && c == 92 { let (e, n) = char_at(self.s, self.i).ok_or(5)?; self.i += n; c = match e { 110 => 10, 116 => 9, 114 => 13, e => e }; }
        if odd.is_some_and(|o| !self.eat(o)) { return Err(3); }
        Ok(c)
    }
}

impl Prog {
    fn emit(&mut self, n: &Node) -> Res<()> {
        if self.ops.len() > 1 << 16 { return Err(12); }
        match n {
            Node::Set(s) => { self.sets.push(s.clone()); self.ops.push(Op::Set(self.sets.len() - 1)); }
            Node::Bol => self.ops.push(Op::Bol),
            Node::Eol => self.ops.push(Op::Eol),
            Node::Edge(e) => self.ops.push(Op::Edge(*e)),
            Node::Back(k) => self.ops.push(Op::Back(*k)),
            Node::Group(k, n) => { self.ops.push(Op::Save(k * 2)); self.emit(n)?; self.ops.push(Op::Save(k * 2 + 1)); }
            Node::Cat(v) => for n in v { self.emit(n)?; },
            Node::Alt(v) => {
                let mut outs = Vec::new();
                for (i, n) in v.iter().enumerate() {
                    let at = self.ops.len();
                    if i + 1 < v.len() { self.ops.push(Op::End); }
                    self.emit(n)?;
                    if i + 1 < v.len() { outs.push(self.ops.len()); self.ops.push(Op::End); self.ops[at] = Op::Split(at + 1, self.ops.len()); }
                }
                for o in outs { self.ops[o] = Op::Jump(self.ops.len()); }
            }
            Node::Rep(n, lo, hi, greedy) => {
                let split = |a, b| if *greedy { Op::Split(a, b) } else { Op::Split(b, a) };
                for _ in 0..*lo { self.emit(n)?; }
                let at = self.ops.len();
                if *hi == u32::MAX {
                    self.ops.push(Op::End);
                    self.emit(n)?;
                    self.ops.push(Op::Jump(at));
                    self.ops[at] = split(at + 1, self.ops.len());
                } else {
                    let mut outs = Vec::new();
                    for _ in *lo..*hi { outs.push(self.ops.len()); self.ops.push(Op::End); self.emit(n)?; }
                    for o in outs { self.ops[o] = split(o + 1, self.ops.len()); }
                }
            }
        }
        Ok(())
    }
    fn hit(&self, k: usize, c: u32) -> bool {
        let s = &self.sets[k];
        if self.lines && c == 10 && s.not { return false; }
        let has = |c: u32| s.list.iter().any(|r| r.0 <= c && c <= r.1);
        (has(c) || self.fold && (has(lower(c)) || c < 128 && has((c as u8).to_ascii_uppercase() as u32) || c >= 128 && char::from_u32(c).and_then(|c| c.to_uppercase().next()).is_some_and(|c| has(c as u32)))) != s.not
    }
    /// Prova da `from`: le posizioni dei gruppi della corrispondenza più lunga.
    fn go(&self, s: &[u8], from: usize, seen: &mut [u64], ends: (bool, bool)) -> Option<Vec<usize>> {
        const NO: usize = usize::MAX;
        let mut best: Option<Vec<usize>> = None;
        let mut caps = alloc::vec![NO; self.groups * 2 + 2];
        // Cose da provare: (stato, posizione), oppure un gruppo da rimettere com'era.
        let mut todo: Vec<(usize, usize, bool)> = alloc::vec![(0, from, false)];
        let mut steps = 0u32;
        while let Some((pc, at, undo)) = todo.pop() {
            if undo { caps[pc] = at; continue; }
            let (mut pc, mut i) = (pc, at);
            loop {
                if self.backs { steps += 1; if steps > 20_000_000 { return best; } } else {
                    let k = i * self.ops.len() + pc;
                    if seen[k / 64] >> (k % 64) & 1 != 0 { break; }
                    seen[k / 64] |= 1 << (k % 64);
                }
                let prev = || if i == 0 { None } else { Some(s[i - 1] as u32) };
                let next = || s.get(i).map(|c| *c as u32);
                let ok = match &self.ops[pc] {
                    Op::Set(k) => match char_at(s, i) { Some((c, n)) if self.hit(*k, c) => { i += n; true } _ => false },
                    Op::Bol => i == 0 && ends.0 || self.lines && prev() == Some(10),
                    Op::Eol => i == s.len() && ends.1 || self.lines && next() == Some(10),
                    Op::Edge(e) => { let (a, b) = (word(prev()), word(next())); match e { b'<' => !a && b, b'>' => a && !b, b'b' => a != b, _ => a == b } }
                    Op::Back(k) => { let (a, b) = (caps[k * 2], caps[k * 2 + 1]); a != NO && b != NO && s[i..].get(..b - a).is_some_and(|x| if self.fold { x.eq_ignore_ascii_case(&s[a..b]) } else { *x == s[a..b] }) && { i += b - a; true } }
                    Op::Save(k) => { todo.push((*k, caps[*k], true)); caps[*k] = i; true }
                    Op::Split(a, b) => { todo.push((*b, i, false)); pc = *a; continue; }
                    Op::Jump(a) => { pc = *a; continue; }
                    Op::End => { if best.as_ref().is_none_or(|b| i > b[1]) { (caps[0], caps[1]) = (from, i); best = Some(caps.clone()); } false }
                };
                if !ok { break; }
                pc += 1;
            }
        }
        best
    }
}

c! {
    fn regcomp(r: *mut Regex, p: *const u8, f: i32) -> i32 {
        let s = if f & 32 != 0 { core::slice::from_raw_parts(p, (*r).end as usize - p as usize) } else { bytes(p) };
        let mut q = Parser { s, i: 0, ext: f & 1 != 0, plus: f & 0x100 != 0, groups: 0, backs: false };
        // `REG_NOSPEC`: il testo così com'è.
        let tree = if f & 16 != 0 { let mut v = Vec::new(); while let Some((c, n)) = char_at(s, q.i) { q.i += n; v.push(Node::Set(Set { not: false, list: alloc::vec![(c, c)] })); } Ok(Node::Cat(v)) } else { q.alt(0) };
        let tree = match tree { Ok(_) if q.i < s.len() => return 8, Ok(t) => t, Err(e) => return e };
        let mut g = Prog { ops: Vec::new(), sets: Vec::new(), groups: q.groups, fold: f & 2 != 0, lines: f & 8 != 0, backs: q.backs };
        if let Err(e) = g.emit(&tree) { return e; }
        g.ops.push(Op::End);
        ((*r).magic, (*r).groups, (*r).prog) = (0xF265 | f << 16 & 0x4_0000, if f & 4 != 0 { 0 } else { g.groups }, Box::into_raw(Box::new(g)));
        0
    }
    fn regexec(r: *const Regex, t: *const u8, n: usize, m: *mut [i64; 2], f: i32) -> i32 {
        let g = &*(*r).prog;
        let (a, b) = if f & 4 != 0 { ((*m)[0], (*m)[1] as usize) } else { (0, bytes(t).len()) };
        let s = core::slice::from_raw_parts(t.add(a as usize), b - a as usize);
        let mut seen = if g.backs { Vec::new() } else { alloc::vec![0u64; g.ops.len() * (s.len() + 1) / 64 + 1] };
        let mut i = 0;
        loop {
            if let Some(v) = g.go(s, i, &mut seen, (f & 1 == 0, f & 2 == 0)) {
                if (*r).magic & 0x4_0000 == 0 || f & 4 != 0 { for k in 0..n { *m.add(k) = match v.get(k * 2..k * 2 + 2) { Some(&[x, y]) if x != usize::MAX && y != usize::MAX => [x as i64 + a, y as i64 + a], _ => [-1, -1] }; } }
                return 0;
            }
            i += match char_at(s, i) { Some((_, n)) => n, None => return 1 };
        }
    }
    fn regfree(r: *mut Regex) { if !(*r).prog.is_null() { drop(Box::from_raw((*r).prog)); (*r).prog = null_mut(); } }
    fn regerror(e: i32, _r: usize, b: *mut u8, n: usize) -> usize {
        const M: [&str; 18] = ["success", "regexec() failed to match", "invalid regular expression", "invalid collating element", "invalid character class", "trailing backslash (\\)", "invalid backreference number", "brackets ([ ]) not balanced", "parentheses not balanced", "braces not balanced", "invalid repetition count(s)", "invalid character range", "out of memory", "repetition-operator operand invalid", "empty (sub)expression", "\"can't happen\" -- you found a bug", "invalid argument to regex routine", "illegal byte sequence"];
        let t = M.get(e as usize).unwrap_or(&"unknown error");
        if n > 0 { put(b, n, t.as_bytes()); }
        t.len() + 1
    }
}
