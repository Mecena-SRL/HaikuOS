//! Dati Unicode: le proprietà di `\p{…}`, le classi di combinazione, scomposizioni e composizioni. Stanno in
//! `uni.bin` (lo scrive `uni.mjs`) e si leggono sul posto, senza tabelle in memoria.
use crate::mem::Limit;
use alloc::string::String;
use alloc::vec::Vec;

static DATA: &[u8] = include_bytes!("uni.bin");

/// Una delle sei tabelle: proprietà, classi, scomposizioni canoniche, di compatibilità, composizioni, emoji.
fn part(n: usize) -> Rd {
    let len = |i: usize| (0..3).rev().fold(0, |v, b| v << 8 | DATA[i * 3 + b] as usize);
    let at = 18 + (0..n).map(len).sum::<usize>();
    Rd(&DATA[at..at + len(n)])
}

struct Rd(&'static [u8]);

impl Rd {
    fn num(&mut self) -> usize {
        let (mut n, mut sh) = (0, 0);
        while let Some((b, rest)) = self.0.split_first() {
            self.0 = rest;
            n |= (*b as usize & 127) << sh;
            sh += 7;
            if *b < 128 {
                break;
            }
        }
        n
    }
    fn take(&mut self) -> &'static [u8] {
        let n = self.num();
        let (a, b) = self.0.split_at(n.min(self.0.len()));
        self.0 = b;
        a
    }
    fn text(&mut self) -> &'static str {
        core::str::from_utf8(self.take()).unwrap_or("")
    }
}

/// Gli intervalli di una proprietà: `Lu`, `Script=Greek`, `Alphabetic`…
pub fn property(name: &str) -> Option<Vec<(u32, u32)>> {
    let e = match name.split_once('=') {
        Some(("General_Category" | "gc", n)) => edges(b'g', n),
        Some(("Script" | "sc", n)) => edges(b's', n),
        // le estensioni uguali alla scrittura non ci sono
        Some(("Script_Extensions" | "scx", n)) => edges(b'x', n).or_else(|| edges(b's', n)),
        Some(_) => None,
        None => edges(0, name),
    }?;
    Some(e.chunks_exact(2).map(|c| (c[0], c[1] - 1)).collect())
}

/// I confini degli intervalli: quelli scritti più quelli degli insiemi di partenza; due uguali si annullano.
fn edges(kind: u8, name: &str) -> Option<Vec<u32>> {
    let mut r = part(0);
    while let Some((k, rest)) = r.0.split_first() {
        r.0 = rest;
        let (names, from, mut d) = (r.text(), r.text(), Rd(r.take()));
        if (if kind == 0 { !matches!(k, b'g' | b'b') } else { *k != kind }) || !names.split(',').any(|x| x == name) {
            continue;
        }
        let (mut e, mut at) = (Vec::new(), 0);
        while !d.0.is_empty() {
            at += d.num() as u32;
            e.push(at);
        }
        for b in from.split(',').filter(|b| !b.is_empty()) {
            e.extend(edges(if *k == b'x' { b's' } else { 0 }, b)?);
        }
        e.sort_unstable();
        let mut out: Vec<u32> = Vec::with_capacity(e.len());
        for x in e {
            if out.last() == Some(&x) {
                out.pop();
            } else {
                out.push(x);
            }
        }
        return Some(out);
    }
    None
}

/// Le sequenze di emoji di `\p{RGI_Emoji}` e delle sue parti (solo con `v`).
pub fn sequences(name: &str) -> Option<Vec<Vec<u32>>> {
    let (mut r, mut at, mut out) = (part(5), 0, Vec::new());
    let n = r.num();
    let abc: Vec<u32> = (0..n).map(|_| { at += r.num() as u32; at }).collect();
    while !r.0.is_empty() {
        let (key, mut d) = (r.text(), Rd(r.take()));
        if key != name && name != "RGI_Emoji" {
            continue;
        }
        let (mut tails, mut at) = (Vec::new(), 0);
        while !d.0.is_empty() {
            // una coda nuova, o quella di prima
            let n = d.num();
            if n > 0 {
                (tails, at) = (alloc::vec![Vec::new()], 0);
            }
            for _ in 1..n {
                let c = abc[d.num()];
                // 0 = un tono di pelle qualsiasi, 1 = uno che non c'è ancora
                let add = |t: Vec<u32>| (if c > 1 { c..=c } else { 0x1f3fb..=0x1f3ff }).filter(|x| c != 1 || !t.contains(x)).map(|x| [&t[..], &[x]].concat()).collect::<Vec<_>>();
                tails = tails.into_iter().flat_map(add).collect();
            }
            at += d.num() as u32;
            for _ in 0..=d.num() {
                out.extend(tails.iter().map(|t| [&[at], &t[..]].concat()));
                at += 1;
            }
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Classe di combinazione (0 = un carattere che sta da solo).
pub fn combining(c: char) -> u8 {
    let (c, mut r, mut at) = (c as usize, part(1), 0);
    while !r.0.is_empty() {
        let a = at + r.num();
        at = a + r.num() + 1;
        let Some((k, rest)) = r.0.split_first() else { break };
        r.0 = rest;
        if c < at {
            return if c >= a { *k } else { 0 };
        }
    }
    0
}

/// Cerca una chiave in una tabella con i punti d'accesso; `f` legge una voce e dice se è quella buona.
fn find<X>(t: usize, key: u32, f: impl Fn(&mut Rd, bool) -> Option<X>) -> Option<X> {
    let mut r = part(t);
    let (idx, data) = {
        let n = r.num();
        r.0.split_at(n * 6)
    };
    let get = |i: usize| (0..3).rev().fold(0, |v, b| v << 8 | idx[i + b] as u32);
    let (mut a, mut b) = (0, idx.len() / 6);
    while a < b {
        let m = (a + b) / 2;
        if get(m * 6) < key {
            a = m + 1;
        } else {
            b = m;
        }
    }
    let i = a.saturating_sub(1) * 6;
    let (mut at, mut r) = (get(i), Rd(&data[get(i + 3) as usize..]));
    while at <= key {
        if let Some(x) = f(&mut r, at == key) {
            return Some(x);
        }
        if r.0.is_empty() {
            break;
        }
        at += r.num() as u32;
    }
    None
}
fn split(t: usize, c: char) -> Option<&'static str> {
    find(t, c as u32, |r, yes| Some(r.text()).filter(|_| yes))
}

const S: u32 = 0xac00;
const L: u32 = 0x1100;
const V: u32 = 0x1161;
const T: u32 = 0x11a7;

fn pair(a: char, b: char) -> Option<char> {
    let (x, y) = (a as u32, b as u32);
    // le sillabe coreane si calcolano
    let c = if (L..L + 19).contains(&x) && (V..V + 21).contains(&y) {
        S + ((x - L) * 21 + y - V) * 28
    } else if (S..S + 11172).contains(&x) && (x - S) % 28 == 0 && (T + 1..T + 28).contains(&y) {
        x + y - T
    } else {
        find(4, x, |r, yes| {
            let (b, c) = (r.num() as u32, r.num() as u32);
            Some(c).filter(|_| yes && b == y)
        })?
    };
    char::from_u32(c)
}

/// Forma normale: `compose` = NFC, senza = NFD; `compat` = NFKC e NFKD. `None` se non c'è posto.
pub fn normalize(s: &str, compose: bool, compat: bool, lim: Limit) -> Option<String> {
    // sotto questi caratteri niente cambia
    let plain = if compat { '\u{a0}' } else if compose { '\u{300}' } else { '\u{c0}' };
    if s.chars().all(|c| c < plain) {
        return Some(s.into());
    }
    let mut n = Norm { out: Vec::with_capacity(s.len()), run: Vec::new(), compose, lim };
    for c in s.chars() {
        let x = c as u32;
        if x < 0x80 {
            n.put(0, c)?;
        } else if (S..S + 11172).contains(&x) {
            let k = x - S;
            for p in [L + k / 588, V + k % 588 / 28, T + k % 28].into_iter().filter(|p| *p != T).filter_map(char::from_u32) {
                n.put(0, p)?;
            }
        } else {
            match (if compat { split(3, c) } else { None }).or_else(|| split(2, c)) {
                Some(d) => d.chars().try_for_each(|c| n.put(combining(c), c))?,
                None => n.put(combining(c), c)?,
            }
        }
    }
    n.flush()?;
    String::from_utf8(n.out).ok()
}
/// Un carattere con i suoi segni, ancora da comporre; quelli prima sono già in `out`.
struct Norm {
    out: Vec<u8>,
    run: Vec<(u8, char)>,
    compose: bool,
    lim: Limit,
}
impl Norm {
    fn put(&mut self, k: u8, c: char) -> Option<()> {
        if k == 0 && !self.run.is_empty() {
            self.settle();
            // due caratteri di fila, senza segni in mezzo, possono diventare uno
            if let (true, [(0, b)]) = (self.compose, &mut self.run[..]) {
                if let Some(x) = pair(*b, c) {
                    *b = x;
                    return Some(());
                }
            }
            self.write()?;
        }
        self.lim.push(&mut self.run, (k, c)).then_some(())
    }
    /// I segni vanno in ordine di classe, e quelli che si possono si uniscono al carattere.
    fn settle(&mut self) {
        let run = &mut self.run;
        let from = run.iter().position(|x| x.0 != 0).unwrap_or(run.len());
        run[from..].sort_by_key(|x| x.0);
        if self.compose && from > 0 {
            let (mut b, mut last) = (run[0].1, 0);
            run.retain(|&(k, c)| {
                if let Some(x) = (k > last).then(|| pair(b, c)).flatten() {
                    b = x;
                    return false;
                }
                last = k;
                true
            });
            run[0].1 = b;
        }
    }
    fn write(&mut self) -> Option<()> {
        for (_, c) in self.run.drain(..) {
            if !self.lim.fits(&self.out, 4) {
                return None;
            }
            self.out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        }
        Some(())
    }
    fn flush(&mut self) -> Option<()> {
        self.settle();
        self.write()
    }
}
