//! Schermo di un terminale VT/xterm per i programmi Linux (`linux.rs`): riceve i byte che il programma
//! scrive e tiene la griglia dei caratteri. Le righe che escono dall'alto passano al Terminale.
use crate::geom::Color;
use crate::input::{Key, Mods};
use crate::theme::Theme;
use alloc::string::String;
use alloc::vec::Vec;

/// La seconda cella di un carattere largo: non si disegna e non si copia.
pub const SEGUE: char = '\0';

/// Ideogrammi ed emoji valgono due colonne, come li contano i programmi (`wcwidth`).
pub fn largo(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x115F | 0x231A..=0x231B | 0x23E9..=0x23EC | 0x23F0 | 0x23F3 | 0x25FD..=0x25FE | 0x2614..=0x2615 | 0x2648..=0x2653
        | 0x267F | 0x2693 | 0x26A1 | 0x26AA..=0x26AB | 0x26BD..=0x26BE | 0x26C4..=0x26C5 | 0x26CE | 0x26D4 | 0x26EA | 0x26F2..=0x26F3
        | 0x26F5 | 0x26FA | 0x26FD | 0x2705 | 0x270A..=0x270B | 0x2728 | 0x274C | 0x274E | 0x2753..=0x2755 | 0x2757 | 0x2795..=0x2797
        | 0x27B0 | 0x27BF | 0x2B1B..=0x2B1C | 0x2B50 | 0x2B55 | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE6F
        | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F004 | 0x1F0CF | 0x1F18E | 0x1F191..=0x1F19A | 0x1F200..=0x1F2FF | 0x1F300..=0x1F64F
        | 0x1F680..=0x1F6FF | 0x1F7E0..=0x1F7EB | 0x1F90C..=0x1F9FF | 0x1FA70..=0x1FAFF | 0x20000..=0x3FFFD)
}

/// Colore: 0 quello di base, 1..=256 la tavolozza xterm (+1), con `RGB` 24 bit.
const RGB: u32 = 1 << 24;
pub const BOLD: u8 = 1;
pub const DIM: u8 = 2;
pub const UNDER: u8 = 4;
pub const INVERSE: u8 = 8;
/// Sull'ultima cella di una riga andata a capo da sola: la riga sotto è la stessa.
pub const WRAP: u8 = 16;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Pen {
    pub fg: u32,
    pub bg: u32,
    pub how: u8,
}

/// Tratto di una riga con la stessa penna: fino a quale carattere.
pub type Run = (usize, Pen);

type Cell = (char, Pen);
const VUOTA: Cell = (' ', Pen { fg: 0, bg: 0, how: 0 });

/// Cosa sta arrivando: testo, o una sequenza ancora da finire.
#[derive(Clone, Copy, PartialEq)]
enum At {
    Text,
    Esc,
    Csi,
    /// OSC, DCS e simili: si ignorano fino alla fine.
    Osc,
    /// Scelta dei caratteri (`ESC ( 0`).
    Set(u8),
    /// `ESC #`: solo `8`, lo schermo di prova pieno di E.
    Hash,
}

pub struct Vt {
    pub cols: usize,
    pub rows: usize,
    grid: Vec<Vec<Cell>>,
    pub x: usize,
    pub y: usize,
    /// Ultima colonna scritta: il prossimo carattere va a capo.
    wrap: bool,
    pen: Pen,
    saved: (usize, usize, Pen),
    /// Prima e ultima riga che scorrono.
    area: (usize, usize),
    /// Griglia e cursore di prima, mentre il programma usa lo schermo a parte (`vim`, `less`).
    other: Option<(Vec<Vec<Cell>>, usize, usize)>,
    pub cursor: bool,
    /// Frecce «da programma» (`ESC O A`) e incolla fra parentesi.
    app_keys: bool,
    paste: bool,
    /// Il programma vuole il mouse (1000 clic, 1002 anche trascinando, 1003 sempre) e come scriverlo (1006).
    pub mouse: u16,
    sgr: bool,
    /// Senza a capo da solo (`?7l`) e scrittura che sposta il resto (`4h`).
    nowrap: bool,
    insert: bool,
    /// Righe contate dalla zona che scorre (`?6h`).
    origin: bool,
    /// Fermate di Tab, una per colonna.
    tabs: Vec<bool>,
    /// Caratteri a linee (G0, G1) e quale dei due è in uso.
    lines: [bool; 2],
    shift: bool,
    at: At,
    seq: Vec<u8>,
    utf: Vec<u8>,
    /// Righe che la persona deve vedere: cresce col testo, tutte se il programma disegna a schermo intero.
    pub used: usize,
    /// Titolo chiesto dal programma (OSC 0 e 2).
    pub title: String,
    /// Forma del cursore (`CSI n SP q`): 3 e 4 sottolineato, 5 e 6 barra, il resto blocco.
    pub shape: u8,
    /// Righe uscite dall'alto e risposte per il programma: chi mostra le prende.
    pub gone: Vec<(String, Vec<Run>)>,
    pub reply: Vec<u8>,
}

impl Vt {
    pub fn new(cols: usize, rows: usize) -> Vt {
        let (cols, rows) = (cols.max(2), rows.max(2));
        Vt { cols, rows, grid: alloc::vec![alloc::vec![VUOTA; cols]; rows], x: 0, y: 0, wrap: false, pen: Pen::default(), saved: Default::default(), area: (0, rows - 1), other: None, cursor: true, app_keys: false, paste: false, mouse: 0, sgr: false, nowrap: false, insert: false, origin: false, tabs: (0..cols).map(|x| x % 8 == 0).collect(), lines: [false; 2], shift: false, at: At::Text, seq: Vec::new(), utf: Vec::new(), used: 1, title: String::new(), shape: 0, gone: Vec::new(), reply: Vec::new() }
    }

    /// Schermo a parte: la storia sopra non c'entra.
    pub fn alone(&self) -> bool {
        self.other.is_some()
    }

    pub fn resize(&mut self, cols: usize, rows: usize) {
        let (cols, rows) = (cols.max(2), rows.max(2));
        if (cols, rows) == (self.cols, self.rows) {
            return;
        }
        // Meno righe: escono quelle in alto, se il cursore starebbe fuori.
        while self.y >= rows {
            let r = self.grid.remove(0);
            if self.other.is_none() {
                self.gone.push(row(&r));
            }
            self.y -= 1;
        }
        self.tabs.extend((self.tabs.len()..cols).map(|x| x % 8 == 0));
        self.tabs.truncate(cols);
        let fit = |g: &mut Vec<Vec<Cell>>| {
            g.resize(rows, Vec::new());
            g.iter_mut().for_each(|r| r.resize(cols, VUOTA));
        };
        fit(&mut self.grid);
        if let Some((g, _, y)) = &mut self.other {
            fit(g);
            *y = (*y).min(rows - 1);
        }
        (self.cols, self.rows, self.area, self.x, self.used) = (cols, rows, (0, rows - 1), self.x.min(cols - 1), self.used.min(rows).max(self.y + 1));
    }

    /// Le righe da mostrare, coi loro tratti di colore.
    pub fn row(&self, y: usize) -> (String, Vec<Run>) {
        self.grid.get(y).map_or_else(Default::default, |r| row(r))
    }

    /// Tutte le righe, alla fine del programma.
    pub fn end(mut self) -> Vec<(String, Vec<Run>)> {
        self.leave();
        let mut v = self.gone;
        v.extend(self.grid.iter().take(self.used).map(|r| row(r)));
        while v.last().is_some_and(|r| r.0.is_empty()) {
            v.pop();
        }
        v
    }

    pub fn feed(&mut self, b: &[u8]) {
        for &c in b {
            self.byte(c);
        }
    }

    fn byte(&mut self, c: u8) {
        match self.at {
            At::Osc => {
                // Finisce con BEL o con ESC \.
                match c {
                    7 | 27 => {
                        let s = core::mem::take(&mut self.seq);
                        if let [b'0' | b'2', b';', t @ ..] = &s[..] {
                            self.title = String::from_utf8_lossy(t).chars().filter(|c| !c.is_control()).collect();
                        }
                        self.at = if c == 7 { At::Text } else { At::Esc };
                    }
                    _ if self.seq.len() < 200 => self.seq.push(c),
                    _ => {}
                }
                return;
            }
            At::Set(g) => {
                self.lines[g as usize & 1] = c == b'0';
                self.at = At::Text;
                return;
            }
            At::Hash => {
                if c == b'8' {
                    self.grid.iter_mut().for_each(|r| r.fill(('E', Pen::default())));
                    (self.area, self.x, self.y, self.used) = ((0, self.rows - 1), 0, 0, self.rows);
                }
                self.at = At::Text;
                return;
            }
            _ => {}
        }
        match c {
            27 => (self.at, self.seq) = (At::Esc, Vec::new()),
            8 => (self.x, self.wrap) = (self.x.saturating_sub(1), false),
            9 => self.tab(1),
            10..=12 => self.down(),
            13 => (self.x, self.wrap) = (0, false),
            14 | 15 => self.shift = c == 14,
            0..=31 | 127 => {}
            _ if self.at == At::Esc => self.esc(c),
            _ if self.at == At::Csi => {
                if (0x40..=0x7E).contains(&c) {
                    self.at = At::Text;
                    let s = core::mem::take(&mut self.seq);
                    self.csi(c, &s);
                } else if self.seq.len() < 64 {
                    self.seq.push(c);
                }
            }
            c if c < 0x80 => self.put(c as char),
            _ => {
                if c & 0xC0 == 0xC0 {
                    self.utf.clear();
                }
                self.utf.push(c);
                match core::str::from_utf8(&self.utf) {
                    Ok(s) => {
                        let ch = s.chars().next().unwrap_or(' ');
                        self.utf.clear();
                        self.put(ch);
                    }
                    Err(e) if e.error_len().is_some() || self.utf.len() > 3 => {
                        self.utf.clear();
                        self.put('\u{FFFD}');
                    }
                    Err(_) => {}
                }
            }
        }
    }

    fn put(&mut self, c: char) {
        // Accenti da unire al carattere prima: qui si perdono.
        if ('\u{300}'..='\u{36F}').contains(&c) || matches!(c, '\u{200B}'..='\u{200F}' | '\u{FE00}'..='\u{FE0F}') {
            return;
        }
        if core::mem::take(&mut self.wrap) {
            self.fold();
        }
        let c = if self.lines[self.shift as usize] { linea(c) } else { c };
        let wide = largo(c);
        if wide && self.x + 1 == self.cols && !self.nowrap {
            self.fold();
        }
        for c in [Some(c), wide.then_some(SEGUE)].into_iter().flatten() {
            if self.insert {
                self.grid[self.y][self.x..].rotate_right(1);
            }
            self.grid[self.y][self.x] = (c, self.pen);
            if self.x + 1 < self.cols { self.x += 1 } else { self.wrap = !self.nowrap }
        }
        self.used = self.used.max(self.y + 1);
    }

    /// Avanti (o indietro) di `n` fermate.
    fn tab(&mut self, n: isize) {
        for _ in 0..n.unsigned_abs().min(self.cols) {
            let mut x = self.x;
            while if n > 0 { x + 1 < self.cols } else { x > 0 } {
                x = x.wrapping_add_signed(n.signum());
                if self.tabs[x] {
                    break;
                }
            }
            self.x = x;
        }
    }

    /// A capo da solo.
    fn fold(&mut self) {
        self.grid[self.y][self.cols - 1].1.how |= WRAP;
        (self.x, self.wrap) = (0, false);
        self.down();
    }

    fn blank(&self) -> Vec<Cell> {
        alloc::vec![self.void(); self.cols]
    }
    /// Cella cancellata: tiene lo sfondo della penna.
    fn void(&self) -> Cell {
        (' ', Pen { bg: self.pen.bg, ..Pen::default() })
    }

    fn down(&mut self) {
        self.wrap = false;
        if self.y == self.area.1 {
            self.up(1);
        } else if self.y + 1 < self.rows {
            self.y += 1;
        }
        self.used = self.used.max(self.y + 1);
    }

    /// Scorre in su la zona di `n` righe.
    fn up(&mut self, n: usize) {
        for _ in 0..n.min(self.rows) {
            let r = self.grid.remove(self.area.0);
            if self.area.0 == 0 && self.other.is_none() {
                self.gone.push(row(&r));
            }
            let b = self.blank();
            self.grid.insert(self.area.1, b);
        }
    }

    /// Dalla riga `y` alla fine della zona: `n` righe nuove, o tolte.
    fn shove(&mut self, y: usize, n: usize, add: bool) {
        if y < self.area.0 || y > self.area.1 {
            return;
        }
        for _ in 0..n.min(self.rows) {
            let (from, to) = if add { (self.area.1, y) } else { (y, self.area.1) };
            self.grid.remove(from);
            let b = self.blank();
            self.grid.insert(to, b);
        }
    }

    fn leave(&mut self) {
        if let Some((g, x, y)) = self.other.take() {
            (self.grid, self.x, self.y) = (g, x.min(self.cols - 1), y.min(self.rows - 1));
        }
    }

    fn esc(&mut self, c: u8) {
        self.at = At::Text;
        match c {
            b'[' => self.at = At::Csi,
            b']' | b'P' | b'X' | b'^' | b'_' => {
                self.at = At::Osc;
                // Solo di `]` si legge il contenuto.
                self.seq = if c == b']' { Vec::new() } else { alloc::vec![b'-'] };
            }
            b'(' | b')' => self.at = At::Set(c - b'('),
            b'7' => self.saved = (self.x, self.y, self.pen),
            b'8' => (self.x, self.y, self.pen, self.wrap) = (self.saved.0.min(self.cols - 1), self.saved.1.min(self.rows - 1), self.saved.2, false),
            b'#' => self.at = At::Hash,
            b'H' => self.tabs[self.x] = true,
            b'D' => self.down(),
            b'E' => {
                self.x = 0;
                self.down();
            }
            b'M' if self.y == self.area.0 => self.shove(self.y, 1, true),
            b'M' => self.y = self.y.saturating_sub(1),
            b'c' => {
                let mut v = Vt::new(self.cols, self.rows);
                (v.gone, v.reply) = (core::mem::take(&mut self.gone), core::mem::take(&mut self.reply));
                *self = v;
            }
            _ => {}
        }
    }

    fn csi(&mut self, c: u8, s: &[u8]) {
        let (mark, s) = match s.first() {
            Some(m @ b'<'..=b'?') => (*m, &s[1..]),
            _ => (0, s),
        };
        if let (b'q', [n @ .., b' ']) = (c, s) {
            self.shape = n.first().map_or(0, |n| n.wrapping_sub(b'0'));
            return;
        }
        // Le altre sequenze con un carattere in mezzo (`ESC [ ! p`) non servono.
        if s.iter().any(|b| (0x20..0x30).contains(b)) {
            return;
        }
        let a: Vec<usize> = s.split(|&b| b == b';' || b == b':').map(|n| n.iter().filter(|b| b.is_ascii_digit()).fold(0, |v: usize, b| (v * 10 + (b - b'0') as usize).min(99_999))).collect();
        let p = |i: usize| a.get(i).copied().unwrap_or(0);
        let n = p(0).max(1);
        let (w, h) = (self.cols, self.rows);
        if mark == b'?' {
            if c == b'h' || c == b'l' {
                a.iter().for_each(|&m| self.mode(m, c == b'h'));
            }
            return;
        }
        if mark != 0 {
            return;
        }
        if matches!(c, b'h' | b'l') && p(0) == 4 {
            self.insert = c == b'h';
        }
        // Tutto quello che sposta il cursore annulla l'a capo in sospeso.
        if !matches!(c, b'm' | b'n' | b'h' | b'l') {
            self.wrap = false;
        }
        match c {
            b'A' => self.y = self.y.saturating_sub(n).max(if self.y >= self.area.0 { self.area.0 } else { 0 }),
            b'B' | b'e' => self.y = (self.y + n).min(if self.y <= self.area.1 { self.area.1 } else { h - 1 }),
            b'C' | b'a' => self.x = (self.x + n).min(w - 1),
            b'D' => self.x = self.x.saturating_sub(n),
            b'E' => (self.x, self.y) = (0, (self.y + n).min(h - 1)),
            b'F' => (self.x, self.y) = (0, self.y.saturating_sub(n)),
            b'G' | b'`' => self.x = (n - 1).min(w - 1),
            b'd' => (self.y, self.used) = (self.line(n), h),
            b'H' | b'f' => (self.x, self.y, self.used) = ((p(1).max(1) - 1).min(w - 1), self.line(n), h),
            b'I' => self.tab(n.min(w) as isize),
            b'Z' => self.tab(-(n.min(w) as isize)),
            b'g' if p(0) == 0 => self.tabs[self.x] = false,
            b'g' if p(0) == 3 => self.tabs.fill(false),
            b'J' => {
                let v = self.void();
                let (x, y) = (self.x, self.y);
                match p(0) {
                    0 => {
                        self.grid[y][x..].fill(v);
                        self.grid[y + 1..].iter_mut().for_each(|r| r.fill(v));
                    }
                    1 => {
                        self.grid[y][..=x].fill(v);
                        self.grid[..y].iter_mut().for_each(|r| r.fill(v));
                    }
                    _ => {
                        self.grid.iter_mut().for_each(|r| r.fill(v));
                        self.used = h;
                    }
                }
            }
            b'K' => {
                let (v, x) = (self.void(), self.x);
                let r = &mut self.grid[self.y];
                match p(0) {
                    0 => r[x..].fill(v),
                    1 => r[..=x].fill(v),
                    _ => r.fill(v),
                }
            }
            b'X' => {
                let (v, x) = (self.void(), self.x);
                self.grid[self.y][x..(x + n).min(w)].fill(v);
            }
            b'@' | b'P' => {
                let (v, x) = (self.void(), self.x);
                let r = &mut self.grid[self.y][x..];
                let n = n.min(r.len());
                if c == b'@' {
                    r.rotate_right(n);
                    r[..n].fill(v);
                } else {
                    r.rotate_left(n);
                    let e = r.len() - n;
                    r[e..].fill(v);
                }
            }
            b'L' | b'M' => self.shove(self.y, n, c == b'L'),
            b'S' => self.up(n),
            b'T' => self.shove(self.area.0, n, true),
            b'b' => {
                let last = self.x.checked_sub(1).map(|x| self.grid[self.y][x].0);
                last.into_iter().for_each(|c| (0..n.min(w)).for_each(|_| self.put(c)));
            }
            b'm' => self.style(&a),
            b'r' => {
                let (t, b) = (n - 1, if p(1) == 0 { h } else { p(1).min(h) } - 1);
                if t < b {
                    (self.area, self.x, self.y) = ((t, b), 0, if self.origin { t } else { 0 });
                }
            }
            b's' => self.saved = (self.x, self.y, self.pen),
            b'u' => (self.x, self.y) = (self.saved.0.min(w - 1), self.saved.1.min(h - 1)),
            b'n' if p(0) == 6 => self.reply.extend(alloc::format!("\x1b[{};{}R", self.y + 1, self.x + 1).bytes()),
            b'n' if p(0) == 5 => self.reply.extend(b"\x1b[0n"),
            b'c' if p(0) == 0 => self.reply.extend(b"\x1b[?6c"),
            _ => {}
        }
    }

    /// La riga `n` (da 1) di un posizionamento.
    fn line(&self, n: usize) -> usize {
        if self.origin { (self.area.0 + n - 1).min(self.area.1) } else { (n - 1).min(self.rows - 1) }
    }

    fn mode(&mut self, m: usize, on: bool) {
        match m {
            1 => self.app_keys = on,
            // 80 o 132 colonne: la finestra non cambia, ma lo schermo si pulisce come in Konsole.
            3 => {
                self.grid.iter_mut().for_each(|r| r.fill(VUOTA));
                (self.area, self.x, self.y, self.wrap, self.used) = ((0, self.rows - 1), 0, 0, false, self.rows);
            }
            6 => {
                self.origin = on;
                (self.x, self.y, self.wrap) = (0, self.line(1), false);
            }
            7 => self.nowrap = !on,
            25 => self.cursor = on,
            1000 | 1002 | 1003 => self.mouse = if on { m as u16 } else { 0 },
            1006 => self.sgr = on,
            2004 => self.paste = on,
            47 | 1047 | 1049 if on && self.other.is_none() => {
                let g = core::mem::replace(&mut self.grid, alloc::vec![alloc::vec![VUOTA; self.cols]; self.rows]);
                (self.other, self.area) = (Some((g, self.x, self.y)), (0, self.rows - 1));
            }
            47 | 1047 | 1049 if !on => {
                self.leave();
                self.area = (0, self.rows - 1);
            }
            _ => {}
        }
    }

    fn style(&mut self, a: &[usize]) {
        let mut i = 0;
        let p = &mut self.pen;
        while let Some(&k) = a.get(i) {
            i += 1;
            let bit = |h: u8, b: u8, on: bool| if on { h | b } else { h & !b };
            match k {
                0 => *p = Pen::default(),
                1 => p.how |= BOLD,
                2 => p.how |= DIM,
                4 | 24 => p.how = bit(p.how, UNDER, k == 4),
                7 | 27 => p.how = bit(p.how, INVERSE, k == 7),
                22 => p.how &= !(BOLD | DIM),
                30..=37 => p.fg = k as u32 - 29,
                40..=47 => p.bg = k as u32 - 39,
                90..=97 => p.fg = k as u32 - 81,
                100..=107 => p.bg = k as u32 - 91,
                39 => p.fg = 0,
                49 => p.bg = 0,
                38 | 48 => {
                    let v = |j: usize| a.get(i + j).copied().unwrap_or(0).min(255) as u32;
                    let c = match v(0) {
                        5 => {
                            let c = v(1) + 1;
                            i += 2;
                            c
                        }
                        2 => {
                            let c = RGB | v(1) << 16 | v(2) << 8 | v(3);
                            i += 4;
                            c
                        }
                        _ => return,
                    };
                    *(if k == 38 { &mut p.fg } else { &mut p.bg }) = c;
                }
                _ => {}
            }
        }
    }

    /// Un tasto come lo aspetta il programma. `None`: è del sistema.
    pub fn key(&self, k: Key, m: Mods) -> Option<Vec<u8>> {
        if m.sup {
            return None;
        }
        // Modificatori come li scrive xterm: 1 + Maiusc 1, Alt 2, Ctrl 4.
        let md = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.ctrl as u8;
        let arrow = |c: char| match md {
            1 if self.app_keys => alloc::format!("\x1bO{c}"),
            1 => alloc::format!("\x1b[{c}"),
            _ => alloc::format!("\x1b[1;{md}{c}"),
        };
        let tilde = |n: u8| if md == 1 { alloc::format!("\x1b[{n}~") } else { alloc::format!("\x1b[{n};{md}~") };
        let s = match k {
            Key::Up => arrow('A'),
            Key::Down => arrow('B'),
            Key::Right => arrow('C'),
            Key::Left => arrow('D'),
            Key::Home => arrow('H'),
            Key::End => arrow('F'),
            Key::Delete => tilde(3),
            Key::PgUp => tilde(5),
            Key::PgDn => tilde(6),
            Key::F(n @ 1..=4) => alloc::format!("\x1bO{}", (b'O' + n) as char),
            Key::F(n @ 5..=12) => tilde([15, 17, 18, 19, 20, 21, 23, 24][n as usize - 5]),
            Key::Tab if m.shift => "\x1b[Z".into(),
            Key::Enter | Key::Tab | Key::Esc | Key::Backspace | Key::Char(_) => {
                let mut v = Vec::new();
                if m.alt {
                    v.push(27);
                }
                match k {
                    Key::Enter => v.push(13),
                    Key::Tab => v.push(9),
                    Key::Esc => v.push(27),
                    Key::Backspace => v.push(if m.ctrl { 23 } else { 127 }),
                    Key::Char(' ') if m.ctrl => v.push(0),
                    Key::Char(c) if m.ctrl => match c.to_ascii_lowercase() {
                        c @ ('a'..='z' | '[' | '\\' | ']' | '^' | '_') => v.push(c as u8 & 31),
                        _ => return None,
                    },
                    Key::Char(c) => v.extend(c.encode_utf8(&mut [0; 4]).bytes()),
                    _ => {}
                }
                return Some(v);
            }
            _ => return None,
        };
        Some(s.into_bytes())
    }

    /// Il mouse come lo aspetta il programma, se l'ha chiesto. `b`: 0 sinistro, 32 trascinato, 64 e 65
    /// rotella in su e in giù.
    pub fn click(&self, b: u8, col: usize, row: usize, press: bool) -> Option<Vec<u8>> {
        if self.mouse == 0 || (b == 32 && self.mouse < 1002) {
            return None;
        }
        let (x, y) = (col.min(self.cols - 1) + 1, row.min(self.rows - 1) + 1);
        Some(if self.sgr {
            alloc::format!("\x1b[<{b};{x};{y}{}", if press { 'M' } else { 'm' }).into_bytes()
        } else {
            let b = if press { b } else { 3 };
            alloc::vec![27, b'[', b'M', 32 + b, (32 + x.min(223)) as u8, (32 + y.min(223)) as u8]
        })
    }

    /// Testo incollato: gli a capo sono Invio; il programma sa che non è scritto a mano, se lo chiede.
    pub fn pasted(&self, t: &str) -> Vec<u8> {
        // Niente ESC negli appunti: chiuderebbe l'incolla e il resto diventerebbe un comando.
        let t: String = t.chars().filter(|&c| c != '\x1b').map(|c| if c == '\n' { '\r' } else { c }).collect();
        if self.paste { [b"\x1b[200~", t.as_bytes(), b"\x1b[201~"].concat() } else { t.into_bytes() }
    }
}

/// Testo e tratti di una riga, senza gli spazi in fondo che non si vedono.
fn row(r: &[Cell]) -> (String, Vec<Run>) {
    let n = r.iter().rposition(|c| *c != VUOTA).map_or(0, |i| i + 1);
    let mut v: Vec<Run> = Vec::new();
    for (i, c) in r[..n].iter().enumerate() {
        match v.last_mut() {
            Some(l) if l.1 == c.1 => l.0 = i + 1,
            _ => v.push((i + 1, c.1)),
        }
    }
    if v.iter().all(|x| x.1 == Pen::default()) {
        v.clear();
    }
    (r[..n].iter().map(|c| c.0).collect(), v)
}

/// Caratteri a linee del VT100.
fn linea(c: char) -> char {
    let t: [(char, char); 16] = [('j', '┘'), ('k', '┐'), ('l', '┌'), ('m', '└'), ('n', '┼'), ('q', '─'), ('t', '├'), ('u', '┤'), ('v', '┴'), ('w', '┬'), ('x', '│'), ('a', '▒'), ('`', '◆'), ('f', '°'), ('g', '±'), ('~', '·')];
    t.iter().find(|x| x.0 == c).map_or(c, |x| x.1)
}

/// Colori veri di una penna: testo e sfondo (se c'è). I sedici di base seguono il tema, così si leggono
/// sulla carta chiara e sull'inchiostro.
pub fn colors(p: Pen, th: &Theme) -> (Color, Option<Color>) {
    let rgb = crate::geom::rgb;
    let one = |c: u32| -> Option<Color> {
        Some(match c {
            0 => return None,
            c if c & RGB != 0 => rgb(c & 0xFF_FFFF),
            c @ 1..=16 => {
                let (day, night) = [(0x24292E, 0x5C6370), (0xB3261E, 0xFF7B72), (0x1F7A3A, 0x7EE787), (0x8A6100, 0xE3B341), (0x2B5FB0, 0x6CB6FF), (0x8A3FA0, 0xD2A8FF), (0x0B7285, 0x56D4DD), (0x6B7078, 0xD0D4DA)][(c as usize - 1) & 7];
                if c == 9 { th.text3 } else if c == 16 { th.text } else { rgb(if th.dark { night } else { day }) }
            }
            c @ 17..=232 => {
                let (n, l) = (c - 17, |v: u32| if v == 0 { 0 } else { 55 + v * 40 });
                rgb(l(n / 36) << 16 | l(n / 6 % 6) << 8 | l(n % 6))
            }
            c => rgb((8 + (c.min(256) - 233) * 10) * 0x01_0101),
        })
    };
    let (mut fg, mut bg) = (one(p.fg).unwrap_or(if p.how & DIM != 0 { th.text2 } else { th.text }), one(p.bg));
    if p.how & INVERSE != 0 {
        (fg, bg) = (bg.unwrap_or(th.window), Some(fg));
    }
    // Nero su verde (la barra di htop): coi colori del tema si perderebbe.
    use crate::geom::luma;
    if let Some(b) = bg.filter(|&b| luma(b).abs_diff(luma(fg)) < 120) {
        fg = if luma(b) > 139 { rgb(0x14181D) } else { rgb(0xFFFFFF) };
    }
    (fg, bg)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(v: &Vt) -> Vec<String> {
        (0..v.rows).map(|y| v.row(y).0).collect()
    }

    #[test]
    fn si_legge_su_ogni_sfondo() {
        for th in [12, 23].map(|h| Theme::new(&crate::config::Config::from_configurator(), h, 800)) {
            for (fg, bg, how) in (0..=256).flat_map(|f| (1..=256).map(move |b| (f, b))).flat_map(|(f, b)| [(f, b, 0), (f, b, INVERSE)]) {
                let (f, b) = colors(Pen { fg, bg, how }, &th);
                assert!(crate::geom::luma(f).abs_diff(crate::geom::luma(b.unwrap())) >= 100, "{fg} su {bg}");
            }
        }
    }

    #[test]
    fn testo_colori_e_scorrimento() {
        let mut v = Vt::new(6, 3);
        v.feed("uno\r\n\x1b[1;31mr\u{e8}\x1b[0m \x1b[38;5;208mx\x1b[m\r\nabcdefgh\r\n".as_bytes());
        // La riga lunga va a capo; quello che non ci sta esce dall'alto, coi suoi colori.
        assert_eq!(text(&v), ["abcdef", "gh", ""]);
        assert_eq!(v.gone[0], ("uno".into(), Vec::new()));
        assert_eq!((v.gone[1].0.as_str(), v.gone[1].1[0]), ("rè x", (2, Pen { fg: 2, bg: 0, how: BOLD })));
        assert_eq!(v.gone[1].1[2], (4, Pen { fg: 209, bg: 0, how: 0 }));
        let e = v.end();
        assert_eq!(e.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), ["uno", "rè x", "abcdef", "gh"]);
    }

    #[test]
    fn schermo_intero_e_ritorno() {
        let mut v = Vt::new(8, 4);
        v.feed(b"$ vim\r\n");
        assert_eq!(v.used, 2);
        v.feed(b"\x1b[?1049h\x1b[2J\x1b[4;1H-- INS\x1b[1;1Hciao\x1b[3G@\x1b[2;3r\x1b[2;1Ha\r\nb\r\nc\x1b[r\x1b[?1h");
        assert!(v.alone());
        assert_eq!(text(&v), ["ci@o", "b", "c", "-- INS"]);
        assert_eq!(v.key(Key::Up, Mods::NONE).unwrap(), b"\x1bOA");
        v.feed(b"\x1b[6n\x1b(0lqk\x1b(B\x1b[1;1H\x1b[2P\x1b[1@\x1b[K");
        assert_eq!(v.reply, b"\x1b[1;1R");
        v.feed(b"\x1b[?1049l");
        assert_eq!((text(&v)[0].as_str(), v.y, v.alone()), ("$ vim", 1, false));
        assert!(v.gone.is_empty());
    }

    #[test]
    fn mouse_inserimento_e_larghi() {
        let mut v = Vt::new(6, 3);
        assert_eq!(v.click(0, 0, 0, true), None);
        v.feed(b"\x1b[?1000h\x1b[?1006h");
        assert_eq!(v.click(0, 2, 1, true).unwrap(), b"\x1b[<0;3;2M");
        assert_eq!(v.click(32, 2, 1, true), None);
        v.feed(b"\x1b[?1002h\x1b[?1006l");
        assert_eq!(v.click(32, 0, 0, true).unwrap(), b"\x1b[M@!!");
        v.feed(b"ac\x1b[1;2H\x1b[4hb\x1b[4l\r\n\x1b[?7labcdefgh\x1b[?7h\r\n\xe4\xb8\xadx");
        assert_eq!(text(&v), ["abc", "abcdeh", "\u{4e2d}\0x"]);
    }

    #[test]
    fn fermate_zona_e_prova() {
        let mut v = Vt::new(20, 4);
        v.feed(b"\x1b[3g\x1b[5G\x1bH\r\ta\x1b[Zb\r\x1b[2;3r\x1b[?6h\x1b[1;1Hc\x1b[9;1Hd\x1b[?6l\x1b[r");
        assert_eq!(text(&v), ["    b", "c", "d", ""]);
        v.feed(b"\x1b#8");
        assert!(text(&v).iter().all(|r| r == &"E".repeat(20)));
    }

    #[test]
    fn titolo_cursore_e_righe_lunghe() {
        let mut v = Vt::new(4, 2);
        v.feed(b"\x1b]0;vim a.txt\x07\x1b[6 qabcdefghij\r\n");
        assert_eq!((v.title.as_str(), v.shape), ("vim a.txt", 6));
        assert!(v.gone.iter().all(|r| r.1.last().unwrap().1.how & WRAP != 0));
        v.feed(b"\x1b]2;x\x1b\\y");
        assert_eq!(v.title, "x");
    }

    #[test]
    fn byte_a_caso_non_lo_fermano() {
        let mut x = 7u32;
        let mut v = Vt::new(9, 5);
        for i in 0..200_000 {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let s = b"\x1b[?;0123456789HJKLMPSTABCDXrmhlb@dc()7 \xc3\xa8\r\n";
            v.feed(&[s[(x >> 16) as usize % s.len()]]);
            if i % 997 == 0 {
                v.resize(2 + (x >> 20) as usize % 20, 2 + (x >> 8) as usize % 9);
                v.gone.clear();
                v.reply.clear();
            }
        }
    }
}
