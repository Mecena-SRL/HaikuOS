//! `printf` e `scanf`, in tutte le forme di Windows. Il testo largo passa da UTF-8.
use crate::io::{fwrite, getc, ungetc, File};
use crate::stdlib::{float, int};
use crate::*;
use alloc::format;
use core::fmt::Write;

/// Argomenti in fila, 8 byte l'uno.
type Va = *const usize;
/// Quanto è lungo un puntatore, e il prossimo argomento: a 32 bit quelli da 8 byte prendono due posti.
const P: usize = size_of::<usize>();
unsafe fn pull(va: &mut Va, size: usize) -> u64 {
    let v = if size > P { va.cast::<u64>().read_unaligned() } else { **va as u64 };
    *va = va.add(size.div_ceil(P));
    v
}

/// Un numero con la virgola come lo vuole `%e %f %g %a`, senza segno.
fn real(v: f64, kind: u8, prec: Option<usize>, alt: bool) -> String {
    if !v.is_finite() {
        return if v.is_nan() { "nan" } else { "inf" }.into();
    }
    let p = prec.unwrap_or(6).min(4000);
    let sci = |p: usize| {
        let s = format!("{v:.p$e}");
        let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
        (String::from(m), e.parse::<i32>().unwrap_or(0))
    };
    let exp = |m: String, e: i32| format!("{m}{}e{}{:02}", if alt && p == 0 { "." } else { "" }, if e < 0 { '-' } else { '+' }, e.abs());
    match kind {
        b'f' => format!("{v:.p$}{}", if alt && p == 0 { "." } else { "" }),
        b'e' => { let (m, e) = sci(p); exp(m, e) }
        b'a' => {
            let (b, mut e) = (v.to_bits(), (v.to_bits() >> 52) as i32 - 1023);
            let (mut m, mut one) = (b & ((1 << 52) - 1), 1);
            if e == -1023 { (one, e) = (0, if m == 0 { 0 } else { -1022 }); }
            let n = prec.unwrap_or(13).min(13);
            if n < 13 {
                let cut = 52 - 4 * n as u32;
                m = (m + (1 << (cut - 1))) >> cut;
                if m >> (4 * n) != 0 { (one, m) = (one + 1, 0); }
            }
            let mut d = if n == 0 { String::new() } else { format!("{m:0n$x}") };
            if prec.is_none() { d.truncate(d.trim_end_matches('0').len()); }
            format!("0x{one}{}{d}p{e:+}", if d.is_empty() && !alt { "" } else { "." })
        }
        _ => {
            let p = p.max(1);
            let (mut m, e) = sci(p - 1);
            let small = (-4..p as i32).contains(&e);
            if small { m = format!("{v:.*}", (p as i32 - 1 - e) as usize); }
            if !alt && m.contains('.') { m.truncate(m.trim_end_matches('0').trim_end_matches('.').len()); }
            if small { m } else { exp(m, e) }
        }
    }
}

/// Scrive in `out` il testo di `f` con gli argomenti `va`. `large`: la funzione è una di quelle larghe.
pub unsafe fn format(out: &mut Vec<u8>, f: &[u8], mut va: Va, large: bool) {
    let mut next = |size| pull(&mut va, size);
    let (mut i, at) = (0, |i: usize| f.get(i).copied().unwrap_or(0));
    while i < f.len() {
        if f[i] != b'%' {
            out.push(f[i]);
            i += 1;
            continue;
        }
        i += 1;
        let (mut left, mut plus, mut space, mut alt, mut zero) = (false, false, false, false, false);
        loop {
            match at(i) { b'-' => left = true, b'+' => plus = true, b' ' => space = true, b'#' => alt = true, b'0' => zero = true, _ => break }
            i += 1;
        }
        let mut number = |i: &mut usize| {
            if at(*i) == b'*' { *i += 1; return next(4) as i32; }
            let mut n = 0i32;
            while at(*i).is_ascii_digit() { n = n.saturating_mul(10).saturating_add((at(*i) - b'0') as i32); *i += 1; }
            n
        };
        let mut width = number(&mut i);
        if width < 0 { (left, width) = (true, width.saturating_neg()); }
        let mut prec = None;
        if at(i) == b'.' { i += 1; prec = usize::try_from(number(&mut i)).ok(); }
        // Quanti byte è largo l'intero, e se il testo è dichiarato largo o stretto.
        let (mut size, mut w) = (4, None);
        loop {
            match at(i) {
                b'h' => (size, w) = (if size == 2 { 1 } else { 2 }, Some(false)),
                b'l' => (size, w) = (if w == Some(true) { 8 } else { 4 }, Some(true)),
                b'w' => w = Some(true),
                b'j' | b'q' => size = 8,
                b'z' | b't' => size = P,
                b'L' => {}
                b'I' if f[i..].starts_with(b"I64") => { size = 8; i += 2; }
                b'I' if f[i..].starts_with(b"I32") => { size = 4; i += 2; }
                b'I' => size = P,
                _ => break,
            }
            i += 1;
        }
        let kind = at(i);
        i += 1;
        let (mut sign, mut pre) = ("", "");
        let signed = |neg: bool| if neg { "-" } else if plus { "+" } else if space { " " } else { "" };
        let body: Vec<u8> = match kind {
            b'd' | b'i' | b'u' | b'x' | b'X' | b'o' | b'p' => {
                let raw = next(if kind == b'p' { P } else { size });
                let bits = 64 - 8 * size as u32;
                let v = match kind {
                    b'd' | b'i' => { let v = ((raw << bits) as i64) >> bits; sign = signed(v < 0); v.unsigned_abs() }
                    b'p' => { prec = Some(2 * P); raw }
                    _ => raw << bits >> bits,
                };
                if alt && v != 0 { pre = match kind { b'x' => "0x", b'X' => "0X", _ => "" }; }
                let mut s = match kind { b'x' => format!("{v:x}"), b'X' | b'p' => format!("{v:X}"), b'o' => format!("{v:o}"), _ => format!("{v}") };
                if alt && kind == b'o' && v != 0 { s.insert(0, '0'); }
                if let Some(p) = prec {
                    zero = false;
                    if p == 0 && v == 0 { s.clear(); }
                    if s.len() < p { s.insert_str(0, &"0".repeat((p - s.len()).min(1 << 20))); }
                }
                s.into()
            }
            b'e' | b'E' | b'f' | b'F' | b'g' | b'G' | b'a' | b'A' => {
                let v = f64::from_bits(next(8));
                sign = signed(v.is_sign_negative());
                zero &= v.is_finite();
                let mut s = real(v.abs(), kind | 32, prec, alt);
                if kind < b'a' { s.make_ascii_uppercase(); }
                // Gli zeri di riempimento vanno dopo `0x`.
                if v.is_finite() && kind | 32 == b'a' { pre = if kind == b'a' { "0x" } else { "0X" }; s.drain(..2); }
                s.into()
            }
            b'c' | b'C' => {
                let v = next(4);
                if w.unwrap_or(large != (kind == b'C')) { narrow(&[v as u16]) } else { [v as u8].into() }
            }
            b's' | b'S' => {
                let (p, max) = (next(P) as usize, prec.unwrap_or(usize::MAX));
                if p == 0 {
                    b"(null)"[..max.min(6)].into()
                } else if w.unwrap_or(large != (kind == b'S')) {
                    let p = p as *const u16;
                    narrow(core::slice::from_raw_parts(p, string::wcsnlen(p, max)))
                } else {
                    let p = p as *const u8;
                    core::slice::from_raw_parts(p, string::strnlen(p, max)).into()
                }
            }
            b'n' => { next(P); continue }
            0 => break,
            c => { out.push(c); continue }
        };
        let len = if large { testo(&body).encode_utf16().count() } else { body.len() };
        let pad = (width as usize).saturating_sub(len + sign.len() + pre.len());
        if !left && !zero { out.extend(core::iter::repeat_n(b' ', pad)); }
        out.extend_from_slice(sign.as_bytes());
        out.extend_from_slice(pre.as_bytes());
        if !left && zero { out.extend(core::iter::repeat_n(b'0', pad)); }
        out.extend_from_slice(&body);
        if left { out.extend(core::iter::repeat_n(b' ', pad)); }
    }
}

unsafe fn text(f: *const u8, va: Va) -> Vec<u8> {
    let mut o = Vec::new();
    format(&mut o, bytes(f), va, false);
    o
}
unsafe fn text_w(f: *const u16, va: Va) -> Vec<u8> {
    let mut o = Vec::new();
    format(&mut o, &narrow(units(f)), va, true);
    o
}
/// Mette `t` in `b` (`n` posti). Bit di `opt` come in UCRT: 1 senza zero se non ci sta, 2 dà la lunghezza intera.
unsafe fn put<T: Copy + Default>(opt: u64, b: *mut T, n: usize, t: &[T]) -> i32 {
    let len = t.len() as i32;
    if b.is_null() || n == 0 {
        return if b.is_null() || opt & 2 != 0 { len } else { -1 };
    }
    let k = t.len().min(n);
    core::ptr::copy_nonoverlapping(t.as_ptr(), b, k);
    if k < n {
        *b.add(k) = T::default();
    } else if opt & 1 == 0 {
        *b.add(n - 1) = T::default();
    }
    if opt & 2 != 0 || t.len() < n || (opt & 1 != 0 && t.len() == n) { len } else { -1 }
}
unsafe fn emit(f: *mut File, t: &[u8]) -> i32 {
    if fwrite(t.as_ptr(), 1, t.len(), f) == t.len() { t.len() as i32 } else { -1 }
}
fn utf16(t: &[u8]) -> Vec<u16> {
    testo(t).encode_utf16().collect()
}

c! {
    fn __stdio_common_vfprintf(_o: u64, f: *mut File, t: *const u8, _l: usize, va: Va) -> i32 { emit(f, &text(t, va)) }
    fn __stdio_common_vfwprintf(_o: u64, f: *mut File, t: *const u16, _l: usize, va: Va) -> i32 { emit(f, &text_w(t, va)) }
    fn __stdio_common_vfprintf_s(_o: u64, f: *mut File, t: *const u8, _l: usize, va: Va) -> i32 { emit(f, &text(t, va)) }
    fn __stdio_common_vfwprintf_s(_o: u64, f: *mut File, t: *const u16, _l: usize, va: Va) -> i32 { emit(f, &text_w(t, va)) }
    fn __stdio_common_vsprintf(o: u64, b: *mut u8, n: usize, t: *const u8, _l: usize, va: Va) -> i32 { put(o, b, n, &text(t, va)) }
    fn __stdio_common_vswprintf(o: u64, b: *mut u16, n: usize, t: *const u16, _l: usize, va: Va) -> i32 { put(o, b, n, &utf16(&text_w(t, va))) }
    fn __stdio_common_vsprintf_s(_o: u64, b: *mut u8, n: usize, t: *const u8, _l: usize, va: Va) -> i32 { put(0, b, n, &text(t, va)) }
    fn __stdio_common_vswprintf_s(_o: u64, b: *mut u16, n: usize, t: *const u16, _l: usize, va: Va) -> i32 { put(0, b, n, &utf16(&text_w(t, va))) }
    fn __stdio_common_vsnprintf_s(_o: u64, b: *mut u8, n: usize, max: usize, t: *const u8, _l: usize, va: Va) -> i32 { put(0, b, n.min(max.saturating_add(1)), &text(t, va)) }
    fn __stdio_common_vsnwprintf_s(_o: u64, b: *mut u16, n: usize, max: usize, t: *const u16, _l: usize, va: Va) -> i32 { put(0, b, n.min(max.saturating_add(1)), &utf16(&text_w(t, va))) }
    fn vfprintf(f: *mut File, t: *const u8, va: Va) -> i32 { emit(f, &text(t, va)) }
    fn vfwprintf(f: *mut File, t: *const u16, va: Va) -> i32 { emit(f, &text_w(t, va)) }
    fn vprintf(t: *const u8, va: Va) -> i32 { emit(io::out(), &text(t, va)) }
    fn vwprintf(t: *const u16, va: Va) -> i32 { emit(io::out(), &text_w(t, va)) }
    fn vsprintf(b: *mut u8, t: *const u8, va: Va) -> i32 { put(2, b, usize::MAX, &text(t, va)) }
    fn vsnprintf(b: *mut u8, n: usize, t: *const u8, va: Va) -> i32 { put(2, b, n, &text(t, va)) }
    fn _vsnprintf(b: *mut u8, n: usize, t: *const u8, va: Va) -> i32 { put(1, b, n, &text(t, va)) }
    fn _vsnwprintf(b: *mut u16, n: usize, t: *const u16, va: Va) -> i32 { put(1, b, n, &utf16(&text_w(t, va))) }
    fn _vsnprintf_s(b: *mut u8, n: usize, max: usize, t: *const u8, va: Va) -> i32 {
        let v = text(t, va);
        let k = v.len().min(max).min(n.saturating_sub(1));
        put(0, b, n, &v[..k]);
        if k < v.len() { -1 } else { k as i32 }
    }
    fn _vsnwprintf_s(b: *mut u16, n: usize, max: usize, t: *const u16, va: Va) -> i32 {
        let v = utf16(&text_w(t, va));
        let k = v.len().min(max).min(n.saturating_sub(1));
        put(0, b, n, &v[..k]);
        if k < v.len() { -1 } else { k as i32 }
    }
    fn vswprintf_s(b: *mut u16, n: usize, t: *const u16, va: Va) -> i32 { put(0, b, n, &utf16(&text_w(t, va))) }
    // Quelle vecchie non dicono quanto posto c'è; dal 2005 sì: se il secondo argomento non può essere un testo è la misura.
    fn vswprintf(b: *mut u16, n: usize, t: *const u16, va: Va) -> i32 { if n < 0x1_0000 { vswprintf_s(b, n, t, va) } else { put(2, b, usize::MAX, &utf16(&text_w(n as _, t.cast()))) } }
    fn printed(b: *mut u16, t: *const u16, va: Va) -> i32 { if (t as usize) < 0x1_0000 { vswprintf_s(b, t as usize, *va as _, va.add(1)) } else { vswprintf(b, t as usize, va.cast(), va) } }
    fn vsprintf_s(b: *mut u8, n: usize, t: *const u8, va: Va) -> i32 { put(0, b, n, &text(t, va)) }
    fn _vscprintf(t: *const u8, va: Va) -> i32 { text(t, va).len() as i32 }
    fn _vscwprintf(t: *const u16, va: Va) -> i32 { utf16(&text_w(t, va)).len() as i32 }
}
variadic! {
    printf 1 vprintf;
    wprintf 1 vwprintf;
    _scprintf 1 _vscprintf;
    fprintf 2 vfprintf;
    fwprintf 2 vfwprintf;
    sprintf 2 vsprintf;
    snprintf 3 vsnprintf;
    _snprintf 3 _vsnprintf;
    _snwprintf 3 _vsnwprintf;
    _snwprintf_s 4 _vsnwprintf_s;
    _snprintf_s 4 _vsnprintf_s;
    swprintf 2 printed;
    _swprintf 2 printed;
    swprintf_s 3 vswprintf_s;
    fprintf_s 2 vfprintf;
    fwprintf_s 2 vfwprintf;
    printf_s 1 vprintf;
    wprintf_s 1 vwprintf;
    sprintf_s 3 vsprintf_s;
    scanf 1 vscanf;
    sscanf 2 vsscanf;
    sscanf_s 2 vsscanf_s;
    swscanf 2 vswscanf;
    fscanf 2 vfscanf;
}

/// Da dove legge `scanf`: un testo o un file.
enum In<'a> {
    Text(&'a [u8]),
    File(*mut File),
}
impl In<'_> {
    unsafe fn peek(&self) -> i32 {
        match self {
            In::Text(t) => t.first().map_or(-1, |&c| c as i32),
            In::File(f) => ungetc(getc(*f), *f),
        }
    }
    unsafe fn skip(&mut self) {
        match self { In::Text(t) => *t = &t[1..], In::File(f) => _ = getc(*f) }
    }
    /// Prende byte finché vanno bene, al massimo `max`.
    unsafe fn take(&mut self, max: usize, mut ok: impl FnMut(u8) -> bool) -> Vec<u8> {
        let mut v = Vec::new();
        while v.len() < max {
            match self.peek() { c if c >= 0 && ok(c as u8) => v.push(c as u8), _ => break }
            self.skip();
        }
        v
    }
}
fn blank(c: u8) -> bool {
    matches!(c, 9..=13 | 32)
}

/// `safe`: le versioni `_s`, dove dopo ogni testo c'è quanto è grande.
unsafe fn scan(mut s: In, f: &[u8], mut va: Va, large: bool, safe: bool) -> i32 {
    let (mut i, mut done, mut read) = (0, 0, 0usize);
    let at = |i: usize| f.get(i).copied().unwrap_or(0);
    while i < f.len() {
        let c = f[i];
        i += 1;
        if blank(c) {
            read += s.take(usize::MAX, blank).len();
            continue;
        }
        if c != b'%' || at(i) == b'%' {
            i += (c == b'%') as usize;
            if s.peek() != c as i32 { break; }
            s.skip();
            read += 1;
            continue;
        }
        let quiet = at(i) == b'*';
        i += quiet as usize;
        let mut max = 0usize;
        while at(i).is_ascii_digit() { max = max * 10 + (at(i) - b'0') as usize; i += 1; }
        let (mut size, mut w) = (4, None);
        loop {
            match at(i) {
                b'h' => (size, w) = (if size == 2 { 1 } else { 2 }, Some(false)),
                b'l' | b'L' => (size, w) = (if w == Some(true) { 8 } else { 4 }, Some(true)),
                b'j' => size = 8,
                b'z' | b't' => size = P,
                b'I' if f[i..].starts_with(b"I64") => { size = 8; i += 2; }
                b'I' if f[i..].starts_with(b"I32") => i += 2,
                _ => break,
            }
            i += 1;
        }
        let kind = at(i);
        i += 1;
        if !matches!(kind, b'c' | b'[' | b'n') { read += s.take(usize::MAX, blank).len(); }
        if kind != b'n' && s.peek() < 0 { return if done == 0 { -1 } else { done }; }
        let mut to = || pull(&mut va, P) as usize as *mut u8;
        let lim = if max == 0 { usize::MAX } else { max };
        let got = match kind {
            b'n' => { if !quiet { *(to() as *mut i32) = read as i32; } continue }
            b'd' | b'i' | b'u' | b'x' | b'X' | b'o' | b'p' => {
                let base = match kind { b'i' => 0, b'x' | b'X' | b'p' => 16, b'o' => 8, _ => 10 };
                let mut last = 0;
                let t = s.take(lim.min(80), |c| {
                    let ok = c.is_ascii_digit() || (last == 0 && matches!(c, b'-' | b'+')) || (last == b'0' && c | 32 == b'x') || (base != 10 && c.is_ascii_hexdigit());
                    last = c;
                    ok
                });
                let (v, n) = int(&t, base, false);
                if n == 0 { break; }
                if !quiet { core::ptr::copy_nonoverlapping(v.to_le_bytes().as_ptr(), to(), if kind == b'p' { P } else { size }); }
                t
            }
            b'e' | b'E' | b'f' | b'F' | b'g' | b'G' | b'a' | b'A' => {
                let t = s.take(lim.min(400), |c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'+'));
                let (v, n) = float(&t);
                if n == 0 { break; }
                if !quiet { if w == Some(true) { *(to() as *mut f64) = v } else { *(to() as *mut f32) = v as f32 } }
                t
            }
            b's' | b'S' | b'c' | b'C' | b'[' => {
                let t = match kind | 32 {
                    b's' => s.take(lim, |c| !blank(c)),
                    b'c' => s.take(max.max(1), |_| true),
                    _ => {
                        let no = at(i) == b'^';
                        i += no as usize;
                        let a = i;
                        i += 1;
                        while i < f.len() && f[i] != b']' { i += 1; }
                        let set = f.get(a..i).unwrap_or(&[]);
                        i += 1;
                        let has = |c: u8| (0..set.len()).any(|k| set[k] == c || (k + 2 < set.len() && set[k + 1] == b'-' && (set[k]..=set[k + 2]).contains(&c)));
                        s.take(lim, |c| has(c) != no)
                    }
                };
                if t.is_empty() { break; }
                if !quiet {
                    let end = (kind | 32 != b'c') as usize;
                    if w.unwrap_or(large != kind.is_ascii_uppercase() && kind != b'[' || large && kind == b'[') {
                        let u = wide(&t);
                        core::ptr::copy_nonoverlapping(u.as_ptr(), to() as *mut u16, u.len() - 1 + end);
                    } else {
                        let p = to();
                        core::ptr::copy_nonoverlapping(t.as_ptr(), p, t.len());
                        if end == 1 { *p.add(t.len()) = 0; }
                    }
                    if safe { to(); }
                }
                t
            }
            _ => break,
        };
        read += got.len();
        done += !quiet as i32;
    }
    done
}

c! {
    fn __stdio_common_vsscanf(_o: u64, b: *const u8, n: usize, t: *const u8, _l: usize, va: Va) -> i32 { scan(In::Text(core::slice::from_raw_parts(b, string::strnlen(b, n))), bytes(t), va, false, false) }
    fn __stdio_common_vswscanf(_o: u64, b: *const u16, n: usize, t: *const u16, _l: usize, va: Va) -> i32 { scan(In::Text(&narrow(core::slice::from_raw_parts(b, string::wcsnlen(b, n)))), &narrow(units(t)), va, true, false) }
    fn __stdio_common_vfscanf(_o: u64, f: *mut File, t: *const u8, _l: usize, va: Va) -> i32 { scan(In::File(f), bytes(t), va, false, false) }
    fn vsscanf(b: *const u8, t: *const u8, va: Va) -> i32 { scan(In::Text(bytes(b)), bytes(t), va, false, false) }
    fn vsscanf_s(b: *const u8, t: *const u8, va: Va) -> i32 { scan(In::Text(bytes(b)), bytes(t), va, false, true) }
    fn vswscanf(b: *const u16, t: *const u16, va: Va) -> i32 { scan(In::Text(&narrow(units(b))), &narrow(units(t)), va, true, false) }
    fn vfscanf(f: *mut File, t: *const u8, va: Va) -> i32 { scan(In::File(f), bytes(t), va, false, false) }
    fn vscanf(t: *const u8, va: Va) -> i32 { scan(In::File(io::iob(0)), bytes(t), va, false, false) }
}

/// Riga su stderr, per gli errori della libreria stessa.
pub unsafe fn complain(a: core::fmt::Arguments) {
    let mut s = String::new();
    let _ = s.write_fmt(a);
    emit(io::iob(2), s.as_bytes());
}
