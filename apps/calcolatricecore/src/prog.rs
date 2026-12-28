//! Modo Programmatore (come KCalc e la Calcolatrice di Windows): interi a 64 bit in base 16, 10,
//! 8 o 2, con `+ − × ÷ mod`, `AND OR XOR NOT`, `<< >>` e parentesi.
use crate::expr::Fail;
use alloc::format;
use alloc::string::String;

type R = Result<i64, Fail>;

struct P<'a> {
    s: &'a str,
    base: u32,
}

/// Gli operatori a due operandi dal meno al più legato; più scritture per lo stesso.
const OPS: [&[&str]; 6] = [&["OR", "|"], &["XOR"], &["AND", "&"], &["<<", ">>", "<", ">"], &["+", "−", "-"], &["×", "÷", "mod", "*", "/"]];

impl P<'_> {
    fn eat(&mut self, w: &str) -> bool {
        self.s = self.s.trim_start();
        let r = self.s.strip_prefix(w);
        self.s = r.unwrap_or(self.s);
        r.is_some()
    }

    fn level(&mut self, n: usize) -> R {
        if n == OPS.len() {
            return self.unary();
        }
        let mut v = self.level(n + 1)?;
        while let Some(&op) = OPS[n].iter().find(|w| self.eat(w)) {
            let r = self.level(n + 1)?;
            v = match op {
                "OR" | "|" => v | r,
                "XOR" => v ^ r,
                "AND" | "&" => v & r,
                "<<" | "<" => v.checked_shl(r as u32).unwrap_or(0),
                ">>" | ">" => ((v as u64).checked_shr(r as u32).unwrap_or(0)) as i64,
                "+" => v.wrapping_add(r),
                "−" | "-" => v.wrapping_sub(r),
                "×" | "*" => v.wrapping_mul(r),
                _ if r == 0 => return Err(Fail::Div),
                "mod" => v.wrapping_rem(r),
                _ => v.wrapping_div(r),
            };
        }
        Ok(v)
    }

    fn unary(&mut self) -> R {
        if self.eat("NOT") || self.eat("~") {
            return Ok(!self.unary()?);
        }
        if self.eat("−") || self.eat("-") {
            return Ok(self.unary()?.wrapping_neg());
        }
        if self.eat("(") {
            let v = self.level(0)?;
            return if self.eat(")") { Ok(v) } else { Err(Fail::Syntax) };
        }
        let n = self.s.find(|c: char| !c.is_digit(self.base)).unwrap_or(self.s.len());
        let (d, rest) = self.s.split_at(n);
        self.s = rest;
        if d.is_empty() {
            return Err(Fail::Syntax);
        }
        u64::from_str_radix(d, self.base).map(|v| v as i64).map_err(|_| Fail::Big)
    }
}

pub fn eval(s: &str, base: u32) -> R {
    let mut p = P { s, base };
    let v = p.level(0)?;
    if p.s.trim().is_empty() {
        Ok(v)
    } else {
        Err(Fail::Syntax)
    }
}

/// Il numero nella base: in decimale col segno, nelle altre il complemento a due.
pub fn show(v: i64, base: u32) -> String {
    match base {
        16 => format!("{v:X}"),
        8 => format!("{v:o}"),
        2 => format!("{v:b}"),
        _ => format!("{v}").replace('-', "−"),
    }
}

/// `show` a gruppi (4 cifre in binario ed esadecimale, 3 in ottale e decimale) per leggerlo.
pub fn grouped(v: i64, base: u32) -> String {
    let t = show(v, base);
    let (sign, d) = t.split_at(t.len() - t.trim_start_matches('−').len());
    let (step, n) = (if base == 2 || base == 16 { 4 } else { 3 }, d.len());
    let mut s: String = sign.into();
    for (k, c) in d.chars().enumerate() {
        if k > 0 && (n - k).is_multiple_of(step) {
            s.push(if base == 10 { '.' } else { ' ' });
        }
        s.push(c);
    }
    s
}
