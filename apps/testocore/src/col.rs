//! Colonne a schermo: il carattere è a spaziatura fissa, ma il Tab arriva al prossimo multiplo di 4 e
//! ideogrammi ed emoji occupano due celle.
use alloc::string::String;

pub const TAB: usize = 4;

pub fn larga(c: char, v: usize) -> usize {
    match c {
        '\t' => TAB - v % TAB,
        '\u{1100}'..='\u{115F}' | '\u{2E80}'..='\u{A4CF}' | '\u{AC00}'..='\u{D7A3}' | '\u{F900}'..='\u{FAFF}' | '\u{FE30}'..='\u{FE4F}' | '\u{FF00}'..='\u{FF60}' | '\u{FFE0}'..='\u{FFE6}' | '\u{1F300}'..='\u{1F64F}' | '\u{1F900}'..='\u{1F9FF}' | '\u{20000}'..='\u{3FFFD}' => 2,
        _ => 1,
    }
}

/// La colonna a schermo dove comincia il carattere `col` di `s`.
pub fn vcol(s: &str, col: usize) -> usize {
    s.chars().take(col).fold(0, |v, c| v + larga(c, v))
}

/// Il carattere di `s` che comincia più vicino alla colonna a schermo `x`.
pub fn col_at(s: &str, x: usize) -> usize {
    let (mut v, mut n) = (0, 0);
    for c in s.chars() {
        let w = larga(c, v);
        if v + w / 2 >= x {
            return n;
        }
        v += w;
        n += 1;
    }
    n
}

/// I pezzi di `s[a..b]` da disegnare ognuno al suo posto: il Tab si salta, un carattere largo va da solo.
pub fn pezzi(s: &str, a: usize, b: usize, mut f: impl FnMut(usize, &str)) {
    let (mut col, mut da, mut t) = (0, a, String::new());
    for c in s.chars().take(b) {
        if col >= a {
            if c == '\t' || larga(c, 0) == 2 {
                if !t.is_empty() {
                    f(da, &t);
                    t.clear();
                }
                if c != '\t' {
                    f(col, c.encode_utf8(&mut [0; 4]));
                }
                da = col + 1;
            } else {
                t.push(c);
            }
        }
        col += 1;
    }
    if !t.is_empty() {
        f(da, &t);
    }
}
