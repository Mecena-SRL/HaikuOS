//! Cuore della Calcolatrice come GNOME Calcolatrice, con la tastiera scientifica di KCalc: si
//! scrive l'espressione (con cursore, annulla e ripeti), sotto compare il risultato mentre la
//! scrivi, Invio la porta in cronologia; memoria, funzioni, gradi e radianti, conversioni
//! (`5 km in mi`), modo Programmatore (`prog.rs`), copia e incolla. Disegno a comandi come `haiku-testo`; no_std + alloc, usato da `apps/calc`
//! (isolata), dalla scrivania (`desk/src/apps/calc.rs`) e da Cerca (`calcola`).
#![no_std]
extern crate alloc;

mod draw;
mod expr;
mod num;
mod prog;
#[cfg(test)]
mod tests;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use expr::{bare, complete, evaluate, unit_name, Env, Fail};
pub use haiku_testo::{Metrics, K_ALT, K_CLICK, K_CTRL, K_DEL, K_DOWN, K_END, K_HOME, K_LEFT, K_MENU, K_PGDN, K_PGUP, K_RIGHT, K_SHIFT, K_SYS, K_UP, SYS_FONT, SYS_WHEEL};
pub use num::{fmt, Dec};
use haiku_testo::draw::K_INCOLLA;

/// Righe di cronologia che si tengono.
const KEEP: usize = 40;
/// Lunghezza massima dell'espressione, in caratteri.
const MAX: usize = 160;

/// Una riga della cronologia: l'espressione, il valore e l'unità (0 nessuna).
pub struct Hist {
    pub expr: String,
    pub val: Dec,
    pub unit: usize,
}

pub struct Calcolatrice {
    pub m: Metrics,
    /// L'espressione, un carattere per posto; il cursore sta fra due caratteri.
    pub ent: Vec<char>,
    pub caret: usize,
    /// Dopo «=» l'espressione è il risultato: un numero lo sostituisce, un'operazione lo continua.
    pub fresh: bool,
    /// L'espressione che ha dato il risultato che si vede.
    pub last: String,
    pub err: Option<Fail>,
    pub hist: Vec<Hist>,
    /// Righe di cronologia nascoste in basso (rotella) e quella richiamata con Su e Giù.
    pub back: usize,
    pub recall: Option<usize>,
    pub mem: Dec,
    pub ans: Dec,
    /// Vista: 0 base, 1 scientifica, 2 programmatore.
    pub view: u8,
    /// Base del programmatore: 16, 10, 8 o 2.
    pub base: u32,
    /// Quello che si sta incollando, un carattere per tasto.
    paste: String,
    pub rad: bool,
    /// Punto delle migliaia a schermo e decimali fissi (0 = quanti servono).
    pub group: bool,
    pub dec: u8,
    /// Seconda funzione dei tasti (sin → asin).
    pub inv: bool,
    undo: Vec<(Vec<char>, usize)>,
    redo: Vec<(Vec<char>, usize)>,
    /// Qualcosa da salvare (cronologia, memoria, scelte).
    pub dirty: bool,
}

impl Default for Calcolatrice {
    fn default() -> Self {
        Self::new()
    }
}

impl Calcolatrice {
    pub fn new() -> Calcolatrice {
        Calcolatrice {
            m: Metrics::default(),
            ent: Vec::new(),
            caret: 0,
            fresh: false,
            last: String::new(),
            err: None,
            hist: Vec::new(),
            back: 0,
            recall: None,
            mem: Dec::ZERO,
            ans: Dec::ZERO,
            view: 0,
            base: 10,
            paste: String::new(),
            rad: false,
            group: true,
            dec: 0,
            inv: false,
            undo: Vec::new(),
            redo: Vec::new(),
            dirty: false,
        }
    }

    pub fn env(&self) -> Env {
        Env { rad: self.rad, ans: self.ans }
    }

    pub fn text(&self) -> String {
        self.ent.iter().collect()
    }

    fn set(&mut self, s: &str) {
        self.ent = s.chars().collect();
        self.caret = self.ent.len();
    }

    /// Il numero come si legge, con le scelte della persona.
    pub fn show(&self, v: Dec, unit: usize) -> String {
        let s = fmt(v, self.group, self.dec);
        if unit > 0 {
            format!("{s} {}", unit_name(unit - 1))
        } else {
            s
        }
    }

    /// Il risultato di quello che c'è scritto, anche incompleto; nulla se è un numero e basta.
    pub fn preview(&self) -> Option<String> {
        let t = self.text();
        if self.view == 2 || self.fresh || bare(&t) {
            return None;
        }
        evaluate(&complete(&t), &self.env()).ok().map(|(v, u)| self.show(v, u))
    }

    /// Valore di quello che si vede, per la memoria.
    fn value(&self) -> Option<Dec> {
        if self.view == 2 {
            return self.int().map(Dec::int);
        }
        if self.fresh {
            return Some(self.ans);
        }
        evaluate(&complete(&self.text()), &self.env()).ok().map(|r| r.0)
    }

    /// Il valore nel modo Programmatore; vuoto è zero, un conto a metà vale quanto è chiuso.
    pub fn int(&self) -> Option<i64> {
        let t = self.text();
        if t.trim().is_empty() {
            return Some(0);
        }
        prog::eval(&t, self.base).ok().or_else(|| prog::eval(&complete(&t), self.base).ok())
    }

    /// Cambia base: il valore resta, scritto nella nuova.
    fn set_base(&mut self, base: u32) {
        if let Some(v) = self.int() {
            self.base = base;
            if !self.ent.is_empty() {
                self.set(&prog::show(v, base));
            }
        }
    }

    /// Ctrl+C: il risultato, scritto senza punti delle migliaia.
    pub fn copy(&self) -> String {
        if self.view == 2 {
            return self.int().map_or_else(|| self.text(), |v| prog::show(v, self.base));
        }
        match evaluate(&complete(&self.text()), &self.env()) {
            _ if self.fresh => self.text(),
            Ok((v, _)) => fmt(v, false, self.dec),
            Err(_) => self.text(),
        }
    }

    /// Ctrl+V: un testo di altri. «1.234,50 €» è 1234,5; spazi fra le cifre e a capo si tolgono.
    fn pasted(&mut self, s: &str) {
        let s = s.trim().replace(['€', '$', '\'', '\n', '\t', '\u{a0}'], "");
        // Il punto è delle migliaia se c'è anche la virgola, o se ce n'è più d'uno.
        let thousands = s.contains(',') || s.matches('.').count() > 1;
        let mut out = String::new();
        let mut it = s.trim().chars().peekable();
        while let Some(c) = it.next() {
            let digit = out.ends_with(|p: char| p.is_ascii_digit()) && it.peek().is_some_and(char::is_ascii_digit);
            if !((c == '.' && thousands || c == ' ') && digit) {
                out.push(c);
            }
        }
        self.put(&out);
    }

    fn snap(&mut self) {
        if self.undo.len() >= 100 {
            self.undo.remove(0);
        }
        self.undo.push((self.ent.clone(), self.caret));
        self.redo.clear();
    }

    fn restore(&mut self, a: bool) {
        let from = if a { &mut self.undo } else { &mut self.redo };
        if let Some((e, c)) = from.pop() {
            let now = (core::mem::replace(&mut self.ent, e), core::mem::replace(&mut self.caret, c));
            (if a { &mut self.redo } else { &mut self.undo }).push(now);
            (self.fresh, self.err, self.recall) = (false, None, None);
        }
    }

    /// Il carattere come lo scriverebbe una persona: `*` è ×, `.` è la virgola, `x` fra due
    /// numeri è ×. Niente se non è un carattere da calcolo.
    fn map_char(&self, c: char) -> Option<char> {
        if self.view == 2 {
            // Lettere (AND, A-F, mod), cifre e segni interi: niente virgole né funzioni.
            return match c {
                '*' => Some('×'),
                '/' => Some('÷'),
                '-' => Some('−'),
                'a'..='f' if self.base == 16 => Some(c.to_ascii_uppercase()),
                c if c.is_ascii_alphanumeric() || " +−×÷()&|~<>".contains(c) => Some(c),
                _ => None,
            };
        }
        let prev = self.caret.checked_sub(1).and_then(|i| self.ent.get(i)).copied();
        Some(match c {
            '*' => '×',
            '/' | ':' => '÷',
            '-' => '−',
            '.' => ',',
            'x' | 'X' if prev.is_some_and(|p| p.is_ascii_digit() || matches!(p, ')' | '%' | '!' | '²' | '³' | ',')) => '×',
            ' ' if prev.is_none() || prev == Some(' ') => return None,
            c if c.is_ascii_alphanumeric() || "+−×÷^%!(),²³π√° ".contains(c) => c,
            _ => return None,
        })
    }

    /// Scrive `c` (già `map_char`) nel punto del cursore. Dopo «=» un'operazione continua il
    /// risultato (che resta preciso come «Ans»), il resto ricomincia.
    fn insert(&mut self, c: char) {
        if self.fresh {
            if self.view != 2 {
                self.set(if "+−×÷^%!²³".contains(c) { "Ans" } else { "" });
            } else if c.is_ascii_hexdigit() {
                self.set("");
            }
            self.fresh = false;
        }
        (self.err, self.recall) = (None, None);
        if self.ent.len() < MAX {
            self.ent.insert(self.caret, c);
            self.caret += 1;
        }
    }

    /// Scrive un testo, un carattere alla volta; un solo passo per Annulla.
    fn put(&mut self, s: &str) {
        self.snap();
        for c in s.chars() {
            if let Some(c) = self.map_char(c) {
                self.insert(c);
            }
        }
    }

    /// Un numero da inserire (memoria, cronologia): sostituisce il risultato, non lo continua.
    fn put_value(&mut self, v: Dec) {
        if self.fresh {
            self.set("");
            self.fresh = false;
        }
        match v.floor().to_int() {
            Some(n) if self.view == 2 => self.put(&prog::show(n, self.base)),
            _ => self.put(&fmt(v, false, 0)),
        }
    }

    fn back_space(&mut self) {
        self.snap();
        (self.fresh, self.err, self.recall) = (false, None, None);
        if self.caret == 0 {
            return;
        }
        let mut from = self.caret - 1;
        // «sin(» si toglie tutto insieme.
        if self.ent[from] == '(' {
            while from > 0 && self.ent[from - 1].is_alphabetic() {
                from -= 1;
            }
        }
        self.ent.drain(from..self.caret);
        self.caret = from;
    }

    fn delete(&mut self) {
        self.snap();
        (self.fresh, self.err, self.recall) = (false, None, None);
        if self.caret < self.ent.len() {
            self.ent.remove(self.caret);
        }
    }

    fn clear(&mut self) {
        if !self.ent.is_empty() {
            self.snap();
        }
        self.set("");
        (self.fresh, self.err, self.recall) = (false, None, None);
    }

    /// «=»: calcola, porta in cronologia e lascia il risultato da continuare.
    fn equals(&mut self) {
        let t = self.text();
        if t.trim().is_empty() {
            return;
        }
        let t = complete(&t);
        if self.view == 2 {
            match prog::eval(&t, self.base) {
                Ok(v) => {
                    self.snap();
                    self.set(&prog::show(v, self.base));
                    (self.last, self.fresh, self.err) = (t, true, None);
                }
                Err(e) => self.err = Some(e),
            }
            return;
        }
        match evaluate(&t, &self.env()) {
            Ok((v, u)) => {
                self.snap();
                if self.hist.len() >= KEEP {
                    self.hist.remove(0);
                }
                self.hist.push(Hist { expr: t.clone(), val: v, unit: u });
                self.ans = v;
                let s = self.show(v, 0).replace('.', "");
                self.set(&s);
                (self.last, self.fresh, self.err, self.back, self.recall, self.dirty) = (t, true, None, 0, None, true);
            }
            Err(e) => self.err = Some(e),
        }
    }

    /// ±: cambia segno all'ultimo numero.
    fn negate(&mut self) {
        self.snap();
        if self.fresh {
            self.fresh = false;
        }
        let end = self.ent.len();
        let mut a = end;
        while a > 0 && (self.ent[a - 1].is_ascii_digit() || self.ent[a - 1] == ',' || self.view == 2 && self.ent[a - 1].is_ascii_hexdigit()) {
            a -= 1;
        }
        if a == end {
            // Niente numero in coda: un meno da scrivere.
            if end < MAX {
                self.ent.push('−');
            }
        } else if a > 0 && self.ent[a - 1] == '−' && (a == 1 || !(self.ent[a - 2].is_ascii_digit() || self.ent[a - 2] == ')')) {
            self.ent.remove(a - 1);
        } else {
            self.ent.insert(a, '−');
        }
        self.caret = self.ent.len();
        self.err = None;
    }

    /// Memoria: 0 azzera, 1 richiama, 2 aggiunge, 3 toglie.
    fn memory(&mut self, op: u8) {
        match op {
            0 => self.mem = Dec::ZERO,
            1 => self.put_value(self.mem),
            _ => {
                if let Some(v) = self.value() {
                    let m = if op == 2 { self.mem.add(v) } else { self.mem.sub(v) };
                    self.mem = m.unwrap_or(self.mem);
                }
            }
        }
        self.dirty |= op != 1;
    }

    /// Su e Giù: le espressioni di prima, dall'ultima.
    fn recall(&mut self, up: bool) {
        if self.hist.is_empty() {
            return;
        }
        let i = match (self.recall, up) {
            (None, true) => self.hist.len() - 1,
            (Some(i), true) => i.saturating_sub(1),
            (Some(i), false) if i + 1 < self.hist.len() => i + 1,
            _ => {
                self.set("");
                (self.recall, self.fresh) = (None, false);
                return;
            }
        };
        let e = self.hist[i].expr.clone();
        self.set(&e);
        (self.recall, self.fresh, self.err) = (Some(i), false, None);
    }

    fn set_view(&mut self, view: u8) {
        if self.view == view {
            return;
        }
        // Da e verso il Programmatore il conto non si legge allo stesso modo: resta il valore.
        if (self.view == 2) != (view == 2) {
            let v = self.value();
            self.view = view;
            self.base = 10;
            let empty = self.ent.is_empty();
            self.clear();
            if let Some(v) = v.filter(|_| !empty) {
                self.put_value(if view == 2 { v.floor() } else { v });
            }
        }
        self.view = view;
        self.dirty = true;
    }

    /// Voce «Converti»: al numero che si vede si aggiunge «km in mi».
    fn convert(&mut self, from: &str, to: &str) {
        let t = self.text();
        let t = t.split(" in ").next().unwrap_or("").trim_end_matches(|c: char| c.is_alphabetic() || c == '°').trim_end();
        let t = if t.is_empty() { "1" } else { t };
        let s = format!("{t} {from} in {to}");
        self.snap();
        self.set("");
        (self.fresh, self.err, self.recall) = (false, None, None);
        self.put(&s);
    }

    fn clear_hist(&mut self) {
        self.dirty |= !self.hist.is_empty();
        self.hist.clear();
        (self.back, self.recall) = (0, None);
    }

    /// Una persona che usa i tasti disegnati: che cosa fanno.
    fn act(&mut self, a: draw::Act) {
        use draw::Act::*;
        match a {
            Ins(s) => self.put(s),
            Fun(n) => self.put(&format!("{n}(")),
            Clear => self.clear(),
            Back => self.back_space(),
            Eval => self.equals(),
            Neg => self.negate(),
            Inv => self.inv = !self.inv,
            Angle => {
                self.rad = !self.rad;
                self.dirty = true;
            }
            Mem(o) => self.memory(o),
            Base(b) => self.set_base(b),
        }
    }

    fn click(&mut self, x: i32, y: i32) {
        self.err = None;
        let l = self.lay();
        if let Some(c) = l.keys.iter().find(|c| inside(c.r, x, y)) {
            let a = c.act;
            self.act(a);
        } else if inside(l.ent, x, y) {
            // Il cursore va fra i due caratteri più vicini al clic.
            let (start, _, x0) = self.window(&l);
            let (w, fs) = (self.m.adv64 * l.efs, self.m.fs.max(1));
            let k = ((x - x0).max(0) * 64 * fs + w / 2) / w.max(1);
            self.caret = (start + k as usize).min(self.ent.len());
            self.fresh = false;
        } else if y >= l.hist_y && y < l.hist_y + l.rows as i32 * l.row {
            if self.view == 2 {
                self.set_base(draw::BASES[(((y - l.hist_y) / l.row) as usize).min(3)].1);
                return;
            }
            // Una riga di cronologia (in basso la più recente): a sinistra torna l'espressione, a
            // destra il risultato.
            let end = self.hist.len().saturating_sub(self.back);
            let n = end.min(l.rows);
            let k = ((y - l.hist_y) / l.row) as usize;
            let Some(i) = (k + n).checked_sub(l.rows).map(|j| end - n + j) else { return };
            if x < l.card[0] + l.card[2] * 6 / 10 {
                let e = self.hist[i].expr.clone();
                self.snap();
                self.set(&e);
                (self.fresh, self.recall) = (false, None);
            } else {
                self.snap();
                self.put_value(self.hist[i].val);
            }
        }
    }

    fn press(&mut self, k: u32) -> bool {
        // Il testo incollato arriva un carattere per tasto, chiuso da uno zero.
        if k & K_INCOLLA == K_INCOLLA {
            match char::from_u32(k & !K_INCOLLA).filter(|&c| c != '\0') {
                Some(c) if self.paste.len() < MAX * 2 => self.paste.push(c),
                Some(_) => {}
                None => {
                    let s = core::mem::take(&mut self.paste);
                    self.pasted(&s);
                }
            }
            return true;
        }
        let (ctrl, shift) = (k & K_CTRL != 0, k & K_SHIFT != 0);
        let b = k & !(K_CTRL | K_ALT | K_SHIFT);
        let ch = char::from_u32(b).filter(|c| b < K_UP && !c.is_control());
        if ctrl {
            match ch.map(|c| c.to_ascii_lowercase()) {
                Some('z') if shift => self.restore(false),
                Some('z') => self.restore(true),
                Some('y') => self.restore(false),
                Some('l') => self.clear_hist(),
                Some('m') => self.memory(if shift { 3 } else { 2 }),
                Some('r') => self.memory(1),
                Some(c @ '1'..='3') => self.set_view(c as u8 - b'1'),
                _ => return false,
            }
            return true;
        }
        if k & K_ALT != 0 {
            return false;
        }
        match (b, ch) {
            (13, _) => self.equals(),
            (27, _) => self.clear(),
            (8, _) => self.back_space(),
            (K_DEL, _) => self.delete(),
            (K_LEFT, _) => (self.caret, self.fresh) = (self.caret.saturating_sub(1), false),
            (K_RIGHT, _) => (self.caret, self.fresh) = ((self.caret + 1).min(self.ent.len()), false),
            (K_HOME, _) => (self.caret, self.fresh) = (0, false),
            (K_END, _) => self.caret = self.ent.len(),
            (K_UP, _) => self.recall(true),
            (K_DOWN, _) => self.recall(false),
            (K_PGUP, _) => self.back = (self.back + 1).min(self.hist.len().saturating_sub(1)),
            (K_PGDN, _) => self.back = self.back.saturating_sub(1),
            (_, Some('=')) => self.equals(),
            (_, Some(c)) => {
                let Some(c) = self.map_char(c) else { return false };
                self.snap();
                self.insert(c);
            }
            _ => return false,
        }
        true
    }

    /// Messaggi dalla scrivania: misure, rotella, voci del ☰, clic, tasti. `Some(true)` se i dati
    /// sono cambiati (da salvare).
    pub fn key(&mut self, k: u32) -> Option<bool> {
        let used = if k & K_SYS != 0 {
            if k & SYS_WHEEL != 0 {
                let d = k as u8 as i8 as i32;
                self.back = (self.back as i32 + d).clamp(0, self.hist.len().saturating_sub(1) as i32) as usize;
            } else {
                self.m.misura(k);
            }
            true
        } else if k & K_MENU != 0 {
            self.menu(k as u16)
        } else if k & K_CLICK != 0 {
            self.click((k >> 12 & 0xFFF) as i32, (k & 0xFFF) as i32);
            true
        } else {
            self.press(k)
        };
        used.then(|| core::mem::take(&mut self.dirty))
    }

    /// Voci del ☰ e verbi (`declare`).
    pub fn menu(&mut self, id: u16) -> bool {
        match id {
            1 | 2 => self.set_view(id as u8 - 1),
            5 => self.set_view(2),
            50..=69 => match draw::CONVERT.get(id as usize - 50) {
                Some(&(a, b, _)) => self.convert(a, b),
                None => return false,
            },
            3 | 4 => {
                self.dirty |= self.rad != (id == 4);
                self.rad = id == 4;
            }
            10 | 11 => self.memory(id as u8 - 8),
            12 => self.memory(1),
            13 => self.memory(0),
            20 => self.clear_hist(),
            30 => {
                self.group = !self.group;
                self.dirty = true;
            }
            31..=34 => {
                self.dec = [0, 2, 4, 6][id as usize - 31];
                self.dirty = true;
            }
            40 => self.restore(true),
            41 => self.restore(false),
            _ => return false,
        }
        true
    }

    /// Riga in fondo: l'errore, o gli angoli e la memoria.
    pub fn status(&self) -> String {
        if let Some(e) = self.err {
            return e.text().into();
        }
        let mut s = String::new();
        if self.view == 1 {
            s += if self.rad { "Radianti" } else { "Gradi" };
        }
        if self.view == 2 {
            s += "64 bit";
        }
        if !self.mem.is_zero() {
            if !s.is_empty() {
                s += " · ";
            }
            s += &format!("Memoria {}", fmt(self.mem, self.group, 0));
        }
        if s.is_empty() {
            s = "Invio calcola · Su richiama".into();
        }
        s
    }

    /// Cronologia, memoria e scelte da salvare: righe `o`, `m`, `h` (valori in esadecimale, per
    /// non perdere nemmeno una cifra).
    pub fn save(&self) -> String {
        let mut s = format!("calcolatrice 1\no {} {} {} {}\n", self.view, self.rad as u8, self.group as u8, self.dec);
        if !self.mem.is_zero() {
            s += &format!("M {}\n", self.mem.code());
        }
        for h in &self.hist {
            s += &format!("H {} {} {}\n", h.val.code(), h.unit, h.expr);
        }
        s
    }

    pub fn load(&mut self, s: &str) {
        for l in s.lines() {
            let Some((k, r)) = l.split_once(' ') else { continue };
            match k {
                "o" => {
                    let v: Vec<u8> = r.split(' ').filter_map(|x| x.parse().ok()).collect();
                    if let [a, b, c, d] = v[..] {
                        (self.view, self.rad, self.group, self.dec) = (a.min(2), b != 0, c != 0, if d == 2 || d == 4 || d == 6 { d } else { 0 });
                    }
                }
                // Minuscole: i salvataggi di prima, coi bit del numero in esadecimale.
                "m" | "M" => self.mem = read(k == "M", r).unwrap_or_default(),
                "h" | "H" => {
                    let mut p = r.splitn(3, ' ');
                    let v = p.next().and_then(|x| read(k == "H", x));
                    let u = p.next().and_then(|x| x.parse::<usize>().ok());
                    if let (Some(v), Some(u), Some(e)) = (v, u, p.next()) {
                        if self.hist.len() < KEEP {
                            self.hist.push(Hist { expr: e.into(), val: v, unit: u.min(expr::UNITS.len()) });
                        }
                    }
                }
                _ => {}
            }
        }
        self.ans = self.hist.last().map_or(Dec::ZERO, |h| h.val);
    }
}

fn read(new: bool, s: &str) -> Option<Dec> {
    if new {
        Dec::parse(s)
    } else {
        u64::from_str_radix(s, 16).ok().and_then(|b| Dec::from_f64(f64::from_bits(b), 15).ok())
    }
}

fn inside(r: [i32; 4], x: i32, y: i32) -> bool {
    x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]
}

/// Per Cerca: il risultato di «2+3×4» o «5 km in mi» scritto così, se è proprio un calcolo.
pub fn calcola(q: &str) -> Option<String> {
    let (v, u) = expr::calcola(&q.replace('.', ","))?;
    Some(Calcolatrice::new().show(v, u))
}
