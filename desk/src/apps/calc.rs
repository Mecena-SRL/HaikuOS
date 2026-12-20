//! Calcolatrice e valutatore di espressioni (usato anche da Spotlight).
//! Numeri in virgola fissa a 6 decimali (i64): niente virgola mobile nel kernel.
use crate::app::*;
use crate::fs::Fs;
use crate::geom::*;
use crate::input::{Key, Mods};
use crate::paint::Painter;
use crate::text::Weight;
use alloc::format;
use alloc::string::String;

const ONE: i64 = 1_000_000;

/// Valuta un'espressione con + - * / ( ) e decimali (virgola o punto). None se non è un calcolo.
pub fn eval(s: &str) -> Option<i64> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).map(|c| match c {
        ',' => '.',
        'x' | '×' => '*',
        ':' | '÷' => '/',
        c => c,
    }).collect();
    if s.is_empty() || !s.chars().any(|c| "+-*/".contains(c)) || !s.chars().all(|c| c.is_ascii_digit() || "+-*/().".contains(c)) {
        return None;
    }
    let b = s.as_bytes();
    let mut i = 0;
    let v = expr(b, &mut i)?;
    if i == b.len() {
        Some(v)
    } else {
        None
    }
}

fn expr(b: &[u8], i: &mut usize) -> Option<i64> {
    let mut v = term(b, i)?;
    while *i < b.len() && (b[*i] == b'+' || b[*i] == b'-') {
        let op = b[*i];
        *i += 1;
        let r = term(b, i)?;
        v = if op == b'+' { v.checked_add(r)? } else { v.checked_sub(r)? };
    }
    Some(v)
}

fn term(b: &[u8], i: &mut usize) -> Option<i64> {
    let mut v = atom(b, i)?;
    while *i < b.len() && (b[*i] == b'*' || b[*i] == b'/') {
        let op = b[*i];
        *i += 1;
        let r = atom(b, i)?;
        v = if op == b'*' {
            (v as i128 * r as i128 / ONE as i128) as i64
        } else {
            if r == 0 {
                return None;
            }
            (v as i128 * ONE as i128 / r as i128) as i64
        };
    }
    Some(v)
}

fn atom(b: &[u8], i: &mut usize) -> Option<i64> {
    if *i < b.len() && b[*i] == b'-' {
        *i += 1;
        return Some(-atom(b, i)?);
    }
    if *i < b.len() && b[*i] == b'(' {
        *i += 1;
        let v = expr(b, i)?;
        if *i < b.len() && b[*i] == b')' {
            *i += 1;
        }
        return Some(v);
    }
    let mut int: i64 = 0;
    let mut frac: i64 = 0;
    let mut scale = ONE;
    let mut any = false;
    let mut dot = false;
    while *i < b.len() && (b[*i].is_ascii_digit() || b[*i] == b'.') {
        if b[*i] == b'.' {
            dot = true;
        } else if dot {
            if scale > 1 {
                scale /= 10;
                frac += (b[*i] - b'0') as i64 * scale;
            }
        } else {
            int = int.checked_mul(10)?.checked_add((b[*i] - b'0') as i64)?;
        }
        any = true;
        *i += 1;
    }
    if !any {
        return None;
    }
    int.checked_mul(ONE)?.checked_add(frac)
}

/// Formatta con la virgola decimale italiana, senza zeri finali.
pub fn fmt_num(v: i64) -> String {
    let neg = v < 0;
    let a = v.unsigned_abs();
    let int = a / ONE as u64;
    let mut frac = a % ONE as u64;
    let mut s = String::new();
    if neg {
        s.push('-');
    }
    // Separatore delle migliaia.
    let digits = format!("{}", int);
    for (k, c) in digits.chars().enumerate() {
        if k > 0 && (digits.len() - k) % 3 == 0 {
            s.push('.');
        }
        s.push(c);
    }
    if frac > 0 {
        let mut fs = format!("{:06}", frac);
        while fs.ends_with('0') {
            fs.pop();
        }
        frac = 0;
        s.push(',');
        s.push_str(&fs);
    }
    let _ = frac;
    s
}

pub struct Calc {
    pub expr: String,
    pub result: Option<i64>,
    keys: alloc::vec::Vec<(Rect, &'static str)>,
}

const KEYS: [&str; 20] = ["C", "(", ")", "/", "7", "8", "9", "*", "4", "5", "6", "-", "1", "2", "3", "+", "0", ",", "⌫", "="];

impl Calc {
    pub fn new() -> Calc {
        Calc { expr: String::new(), result: None, keys: alloc::vec::Vec::new() }
    }
    fn press(&mut self, k: &str) {
        match k {
            "C" => {
                self.expr.clear();
                self.result = None;
            }
            "⌫" => {
                self.expr.pop();
            }
            "=" => {
                self.result = eval(&self.expr).or_else(|| eval(&format!("{}+0", self.expr)));
                if let Some(r) = self.result {
                    self.expr = fmt_num(r).replace('.', "");
                }
            }
            k => self.expr.push_str(k),
        }
    }
}

impl Default for Calc {
    fn default() -> Self {
        Self::new()
    }
}

impl App for Calc {
    fn kind(&self) -> AppKind {
        AppKind::Calculator
    }
    fn title(&self, _fs: &Fs) -> String {
        "Calcolatrice".into()
    }
    fn size(&self) -> (i32, i32) {
        (260, 380)
    }
    fn min_size(&self) -> (i32, i32) {
        (220, 300)
    }
    fn draw(&mut self, cx: &mut Ctx, p: &mut Painter, r: Rect, _focus: bool) {
        let th = cx.th;
        let top = r.y - th.title_h;
        // Carta e luce: carta, tasti come i controlli, operatori in luce, «=» pieno (non l'iPhone).
        p.fill(Rect::new(r.x, top, r.w, r.h + th.title_h), th.window);
        let disp = Rect::new(r.x + 12, r.y, r.w - 24, r.h / 4);
        let shown = if self.expr.is_empty() { "0".into() } else { self.expr.replace('*', "×").replace('/', "÷") };
        let size = (disp.h / 2).min(44);
        let w = p.text_w(size, &shown);
        p.text_fit(disp.r() - w.min(disp.w), disp.b() - size * 5 / 4, size, &shown, th.text, disp.w, Weight::Regular);
        let grid = Rect::new(r.x + 8, disp.b() + 8, r.w - 16, r.b() - disp.b() - 16);
        let (cw, ch) = (grid.w / 4, grid.h / 5);
        self.keys.clear();
        for (i, k) in KEYS.iter().enumerate() {
            let kr = Rect::new(grid.x + (i as i32 % 4) * cw, grid.y + (i as i32 / 4) * ch, cw, ch).inset(4);
            let (c, fg) = match (*k, i % 4 == 3, i < 3) {
                ("=", ..) => (th.accent, if th.dark { th.window } else { rgb(0xFFFFFF) }),
                (_, true, _) => (th.sel_soft, th.accent),
                (_, _, true) => (th.control_hi, th.text),
                _ => (th.control, th.text),
            };
            p.rrect(kr, 10, c);
            let label = match *k {
                "*" => "×",
                "/" => "÷",
                "-" => "−",
                k => k,
            };
            p.text_center(kr, th.fs_title, label, fg, Weight::Medium);
            self.keys.push((kr, k));
        }
    }
    fn down(&mut self, _cx: &mut Ctx, x: i32, y: i32, _c: u8, _m: Mods) {
        if let Some(&(_, k)) = self.keys.iter().find(|(r, _)| r.contains(x, y)) {
            self.press(k);
        }
    }
    fn key(&mut self, _cx: &mut Ctx, k: Key, m: Mods) -> bool {
        if m.cmd() {
            return false;
        }
        match k {
            Key::Char(c) if c.is_ascii_digit() || "+-*/(),.".contains(c) => self.expr.push(if c == '.' { ',' } else { c }),
            Key::Char('=') | Key::Enter => self.press("="),
            Key::Backspace => self.press("⌫"),
            Key::Esc | Key::Char('c') => self.press("C"),
            _ => return false,
        }
        true
    }
}
