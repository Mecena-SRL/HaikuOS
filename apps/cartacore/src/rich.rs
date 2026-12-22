//! Stili di Documenti dentro il cuore di Testo: uno per paragrafo (`Fmt` di `haiku_office::rich`:
//! titolo, allineamento, interruzione) e un segno per lettera (grassetto, corsivo, sottolineato).
//! Formato nativo `.hdoc`: una riga per paragrafo, il primo carattere è lo stile (`0x40 + Fmt`),
//! i segni cambiano con i caratteri privati `U+E000 + segno` (i file vecchi non ne hanno).
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use haiku_testo::{Pos, Side};

pub const HEAD: u8 = 3;
pub const BOLD_P: u8 = 1 << 4;
pub const ITAL_P: u8 = 1 << 5;
pub const BREAK: u8 = 0xC0;
pub const PAGE: u8 = 0x40;
pub const SECT_NEXT: u8 = 0x80;
pub const SECT_CONT: u8 = 0xC0;
pub const RUN_B: u8 = 1;
pub const RUN_I: u8 = 2;
pub const RUN_U: u8 = 4;
const CODE: u32 = 0x40;
const MARK: u32 = 0xE000;

#[derive(Default)]
pub struct Rich {
    /// Stile di ogni paragrafo (grassetto e corsivo di riga diventano segni sulle lettere).
    pub tags: Vec<u8>,
    /// Segni di ogni lettera di ogni paragrafo.
    pub runs: Vec<Vec<u8>>,
    /// Segni per le lettere scritte in quel punto (Ctrl+B senza selezione).
    pub typing: Option<(u8, Pos)>,
}

/// Stili di un pezzo di testo: i paragrafi toccati e un segno per lettera (0 per gli a capo).
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Piece {
    pub tags: Vec<u8>,
    pub runs: Vec<u8>,
}

impl Rich {
    /// Segni per scrivere in `p`: quelli della lettera prima (della prima, a inizio paragrafo).
    pub fn at(&self, p: Pos) -> u8 {
        let l = &self.runs[p.row];
        l.get(p.col.wrapping_sub(1)).or(l.first()).copied().unwrap_or(0)
    }
}

impl Side for Rich {
    type Cut = Piece;

    fn cut(&self, a: Pos, b: Pos) -> Piece {
        let mut runs = Vec::new();
        for r in a.row..=b.row {
            let l = &self.runs[r];
            let (x, y) = (if r == a.row { a.col } else { 0 }, if r == b.row { b.col } else { l.len() });
            runs.extend_from_slice(&l[x.min(l.len())..y.min(l.len())]);
            if r < b.row {
                runs.push(0);
            }
        }
        Piece { tags: self.tags[a.row..=b.row].to_vec(), runs }
    }

    fn fresh(&self, a: Pos, b: Pos, s: &str) -> Piece {
        let k = match self.typing {
            Some((k, p)) if p == a => k,
            _ => self.at(a),
        };
        let runs = s.chars().map(|c| if c == '\n' { 0 } else { k }).collect();
        // Unendo a un paragrafo vuoto resta lo stile di quello dopo (come Writer).
        let t0 = if b.row > a.row && self.runs[a.row].is_empty() { self.tags[b.row] } else { self.tags[a.row] };
        let n = s.matches('\n').count();
        let tail = b.col >= self.runs[b.row].len();
        let mut tags = vec![t0];
        for i in 1..=n {
            // A capo in fondo a un titolo il paragrafo nuovo è testo normale (come Writer).
            let t = if i == n && tail && t0 & HEAD != 0 { t0 & !HEAD } else { t0 };
            tags.push(t & !BREAK);
        }
        Piece { tags, runs }
    }

    fn paste(&self, a: Pos, c: &Piece) -> Piece {
        let mut p = c.clone();
        if let Some(t) = p.tags.first_mut() {
            *t = self.tags[a.row];
        }
        p
    }

    fn put(&mut self, a: Pos, b: Pos, s: &str, c: &Piece) {
        let br = &mut self.runs[b.row];
        let tail = br.split_off(b.col.min(br.len()));
        self.runs[a.row].truncate(a.col);
        self.runs.drain(a.row + 1..=b.row);
        let mut row = a.row;
        for (ch, &k) in s.chars().zip(c.runs.iter().chain(core::iter::repeat(&0u8))) {
            if ch == '\n' {
                row += 1;
                self.runs.insert(row, Vec::new());
            } else {
                self.runs[row].push(k);
            }
        }
        self.runs[row].extend(tail);
        let last = c.tags.last().copied().unwrap_or(0);
        let tags: Vec<u8> = c.tags.iter().copied().chain(core::iter::repeat(last)).take(row - a.row + 1).collect();
        self.tags.splice(a.row..=b.row, tags);
    }

    fn join(c: &mut Piece, d: Piece) {
        c.runs.extend(d.runs);
        c.tags.extend(d.tags.into_iter().skip(1));
    }

    fn titolo(&self, r: usize) -> u8 {
        self.tags[r] & HEAD
    }
}

/// Testo nativo: stile del paragrafo e segni dentro le righe.
pub fn encode(lines: &[String], tags: &[u8], runs: &[Vec<u8>]) -> String {
    let mut s = String::new();
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            s.push('\n');
        }
        s.push(char::from_u32(CODE + tags.get(i).copied().unwrap_or(0) as u32).unwrap_or('@'));
        let mut k = 0;
        for (j, c) in l.chars().enumerate() {
            let r = runs.get(i).and_then(|r| r.get(j)).copied().unwrap_or(0) & 7;
            if r != k {
                s.push(char::from_u32(MARK + r as u32).unwrap_or(' '));
                k = r;
            }
            s.push(c);
        }
    }
    s
}

/// Righe, stili e segni dal testo nativo; grassetto e corsivo di riga (file vecchi) vanno sulle lettere.
pub fn decode(text: &str) -> (Vec<String>, Vec<u8>, Vec<Vec<u8>>) {
    let (mut lines, mut tags, mut runs) = (Vec::new(), Vec::new(), Vec::new());
    for piece in text.split('\n') {
        let mut cs = piece.strip_suffix('\r').unwrap_or(piece).chars();
        let t = cs.next().map_or(0, |c| (c as u32).saturating_sub(CODE).min(255) as u8);
        let para = (t >> 4) & 3; // BOLD_P → RUN_B, ITAL_P → RUN_I
        let (mut l, mut r, mut k) = (String::new(), Vec::new(), 0);
        for c in cs {
            match c as u32 {
                m @ MARK..=0xE007 => k = (m - MARK) as u8,
                _ => {
                    l.push(c);
                    r.push(k | para);
                }
            }
        }
        lines.push(l);
        tags.push(t & !(BOLD_P | ITAL_P));
        runs.push(r);
    }
    (lines, tags, runs)
}

/// Testo con gli a capo, stili e un segno per byte (per `haiku_office::rich`).
pub fn flat(lines: &[String], runs: &[Vec<u8>]) -> (String, Vec<u8>) {
    let (mut s, mut b) = (String::new(), Vec::new());
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            s.push('\n');
            b.push(0);
        }
        for (j, c) in l.chars().enumerate() {
            s.push(c);
            b.extend(core::iter::repeat_n(runs[i].get(j).copied().unwrap_or(0), c.len_utf8()));
        }
    }
    (s, b)
}

/// Righe e segni da testo e segni per byte.
pub fn unflat(text: &str, bytes: &[u8]) -> (Vec<String>, Vec<Vec<u8>>) {
    let (mut lines, mut runs, mut at) = (Vec::new(), Vec::new(), 0);
    for p in text.split('\n') {
        let l = p.strip_suffix('\r').unwrap_or(p);
        runs.push(l.char_indices().map(|(i, _)| bytes.get(at + i).copied().unwrap_or(0) & 7).collect());
        lines.push(String::from(l));
        at += p.len() + 1;
    }
    (lines, runs)
}
