//! `printf` e `scanf`, strette e larghe.
use crate::stdio::{emit, getc, ungetc, File};
use crate::stdlib::{float, int};
use crate::*;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// `va_list`: quanti registri interi e con la virgola si sono già presi, il resto sullo stack, e i registri salvati.
#[repr(C)]
pub struct List { gp: u32, fp: u32, over: *const u8, regs: *const u8 }
pub type Va = *mut List;
impl List {
    /// Gli argomenti stanno tutti in fila a partire da `p`.
    pub fn stack(p: *const u8) -> List { List { gp: 48, fp: 176, over: p, regs: core::ptr::null() } }
}
pub unsafe fn next(v: Va) -> u64 {
    let v = &mut *v;
    if v.gp < 48 { v.gp += 8; return (v.regs.add(v.gp as usize - 8) as *const u64).read(); }
    v.over = v.over.add(8);
    (v.over.sub(8) as *const u64).read()
}
pub unsafe fn real_arg(v: Va, long: bool) -> f64 {
    let l = &mut *v;
    if long && !arm::on() {
        let p = (l.over as usize + 15 & !15) as *const u8;
        l.over = p.add(16);
        return math::short(p);
    }
    if l.fp < 176 { l.fp += 16; return (l.regs.add(l.fp as usize - 16) as *const f64).read(); }
    l.over = l.over.add(8);
    (l.over.sub(8) as *const f64).read()
}

/// Un numero con la virgola come lo vuole `%e %f %g %a`, senza segno (come in `apps/hcrt`).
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
    let exp = |m: String, e: i32| format!("{m}{}e{}{:02}", if alt && !m.contains('.') { "." } else { "" }, if e < 0 { '-' } else { '+' }, e.abs());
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

/// Un intero in fondo a `b`, senza passare dalla memoria.
fn digits(b: &mut [u8; 66], mut v: u64, base: u64, up: bool) -> usize {
    let mut i = 66;
    while v != 0 {
        i -= 1;
        let d = (v % base) as u8;
        b[i] = if d < 10 { b'0' + d } else if up { b'A' - 10 + d } else { b'a' - 10 + d };
        v /= base;
    }
    if i == 66 { i = 65; b[65] = b'0'; }
    i
}

/// Scrive in `out` il testo di `f` con gli argomenti `va`.
pub unsafe fn format(out: &mut Vec<u8>, f: &[u8], va: Va) {
    // Argomenti per posto (`%2$s`): si ricomincia dal primo e si contano come interi.
    let from = va.read();
    let (mut i, at) = (0, |i: usize| f.get(i).copied().unwrap_or(0));
    while i < f.len() {
        if f[i] != b'%' {
            let n = f[i..].iter().position(|&c| c == b'%').unwrap_or(f.len() - i);
            out.extend_from_slice(&f[i..i + n]);
            i += n;
            continue;
        }
        i += 1;
        let k = f[i..].iter().take_while(|c| c.is_ascii_digit()).count();
        if k > 0 && at(i + k) == b'$' {
            va.write(from.read_copy());
            for _ in 1..int(&f[i..i + k], 10, true).0.min(64) { next(va); }
            i += k + 1;
        }
        let (mut left, mut plus, mut space, mut alt, mut zero) = (false, false, false, false, false);
        loop {
            match at(i) { b'-' => left = true, b'+' => plus = true, b' ' => space = true, b'#' => alt = true, b'0' => zero = true, b'\'' => {}, _ => break }
            i += 1;
        }
        let number = |i: &mut usize| {
            if at(*i) == b'*' { *i += 1; return next(va) as i32; }
            let mut n = 0i32;
            while at(*i).is_ascii_digit() { n = n.saturating_mul(10).saturating_add((at(*i) - b'0') as i32); *i += 1; }
            n
        };
        let mut width = number(&mut i);
        if width < 0 { (left, width) = (true, width.saturating_neg()); }
        let mut prec = None;
        if at(i) == b'.' { i += 1; prec = usize::try_from(number(&mut i)).ok(); }
        let (mut size, mut wide, mut long) = (4, false, false);
        loop {
            match at(i) { b'h' => size = if size == 2 { 1 } else { 2 }, b'l' => (size, wide) = (8, true), b'j' | b'z' | b't' | b'q' => size = 8, b'L' => long = true, _ => break }
            i += 1;
        }
        let kind = at(i);
        i += 1;
        let (mut sign, mut pre, mut room) = ("", "", [0u8; 66]);
        let signed = |neg: bool| if neg { "-" } else if plus { "+" } else if space { " " } else { "" };
        let hold: Vec<u8>;
        let body: &[u8] = match kind {
            b'd' | b'i' | b'u' | b'x' | b'X' | b'o' | b'p' | b'D' | b'U' | b'O' => {
                if kind.is_ascii_uppercase() && kind != b'X' || kind == b'p' { size = 8; }
                let (raw, bits) = (next(va), 64 - 8 * size as u32);
                let v = if matches!(kind | 32, b'd' | b'i') { let v = ((raw << bits) as i64) >> bits; sign = signed(v < 0); v.unsigned_abs() } else { raw << bits >> bits };
                if kind == b'p' || alt && v != 0 { pre = match kind { b'x' | b'p' => "0x", b'X' => "0X", _ => "" }; }
                let mut a = digits(&mut room, v, match kind { b'x' | b'X' | b'p' => 16, b'o' | b'O' => 8, _ => 10 }, kind == b'X');
                if alt && kind | 32 == b'o' && v != 0 { a -= 1; room[a] = b'0'; }
                match prec {
                    Some(0) if v == 0 => { zero = false; &[] }
                    Some(p) => {
                        zero = false;
                        let mut b = alloc::vec![b'0'; p.min(1 << 20).saturating_sub(66 - a)];
                        b.extend_from_slice(&room[a..]);
                        hold = b;
                        &hold
                    }
                    None => &room[a..],
                }
            }
            b'e' | b'E' | b'f' | b'F' | b'g' | b'G' | b'a' | b'A' => {
                let v = real_arg(va, long);
                sign = signed(v.is_sign_negative() && !v.is_nan());
                zero &= v.is_finite();
                let mut s = real(v.abs(), kind | 32, prec, alt);
                if kind < b'a' { s.make_ascii_uppercase(); }
                if v.is_finite() && kind | 32 == b'a' { pre = if kind == b'a' { "0x" } else { "0X" }; s.drain(..2); }
                hold = s.into();
                &hold
            }
            b'c' | b'C' => {
                let v = next(va) as u32;
                let (b, n) = if wide || kind == b'C' { wide::encode(v).unwrap_or(([b'?', 0, 0, 0], 1)) } else { ([v as u8, 0, 0, 0], 1) };
                room[..4].copy_from_slice(&b);
                &room[..n]
            }
            b's' | b'S' => {
                let (p, max) = (next(va) as usize, prec.unwrap_or(usize::MAX));
                if p == 0 {
                    &b"(null)"[..max.min(6)]
                } else if wide || kind == b'S' {
                    // La precisione conta i byte, e una lettera non si taglia.
                    let p = p as *const u32;
                    let mut b = wide::narrow(p, if max == usize::MAX { wide::wlen(p) } else { (0..max).take_while(|&i| *p.add(i) != 0).count() });
                    if b.len() > max { let mut k = max; while b[k] & 0xC0 == 0x80 { k -= 1; } b.truncate(k); }
                    hold = b;
                    &hold
                } else {
                    let p = p as *const u8;
                    core::slice::from_raw_parts(p, string::strnlen(p, max))
                }
            }
            // Un oggetto di CoreFoundation.
            b'@' => { hold = cf::shown(next(va) as usize).into(); &hold }
            b'm' => string::message(thread::me().errno).as_bytes(),
            b'n' => { let p = next(va) as *mut u8; core::ptr::copy_nonoverlapping((out.len() as u64).to_le_bytes().as_ptr(), p, size); continue }
            0 => break,
            c => { out.push(c); continue }
        };
        let pad = (width as usize).saturating_sub(body.len() + sign.len() + pre.len());
        if !left && !zero { out.resize(out.len() + pad, b' '); }
        out.extend_from_slice(sign.as_bytes());
        out.extend_from_slice(pre.as_bytes());
        if !left && zero { out.resize(out.len() + pad, b'0'); }
        out.extend_from_slice(body);
        if left { out.resize(out.len() + pad, b' '); }
    }
}
impl List {
    fn read_copy(&self) -> List {
        List { ..*self }
    }
}

unsafe fn made(f: *const u8, va: Va) -> Vec<u8> {
    let mut o = Vec::with_capacity(128);
    format(&mut o, bytes(f), va);
    o
}
unsafe fn made_w(f: *const u32, va: Va) -> Vec<u8> {
    let mut o = Vec::new();
    format(&mut o, &wide::narrow(f, wide::wlen(f)), va);
    o
}

/// Le conversioni di un formato, una dopo l'altra: misura e lettera, coi numeri interi tutti uguali.
fn kinds(f: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    let mut it = f.iter().copied();
    while it.any(|c| c == b'%') {
        for c in it.by_ref() { match c { b'%' => break, b'0'..=b'9' | b'.' | b'-' | b'+' | b' ' | b'#' | b'\'' => {} b'*' | b'h' | b'l' | b'q' | b'L' | b'j' | b'z' | b't' => v.push(c), b'd' | b'i' | b'o' | b'u' | b'x' | b'X' | b'c' => { v.push(b'd'); break; } b'e'..=b'g' | b'E'..=b'G' | b'a' | b'A' => { v.push(b'f'); break; } _ => { v.push(c); break; } } }
    }
    v
}

c! {
    fn fmtcheck(f: *const u8, sure: *const u8) -> *const u8 { if !f.is_null() && kinds(bytes(f)) == kinds(bytes(sure)) { f } else { sure } }
    fn vfprintf(f: *mut File, t: *const u8, va: Va) -> i32 { emit(f, &made(t, va)) }
    fn vprintf(t: *const u8, va: Va) -> i32 { vfprintf(stdio::__stdoutp, t, va) }
    fn vsnprintf(b: *mut u8, n: usize, t: *const u8, va: Va) -> i32 { let o = made(t, va); put(b, n, &o); o.len() as i32 }
    fn vsprintf(b: *mut u8, t: *const u8, va: Va) -> i32 { vsnprintf(b, usize::MAX, t, va) }
    fn __vsnprintf_chk(b: *mut u8, n: usize, _f: i32, max: usize, t: *const u8, va: Va) -> i32 { string::fits(n, max); vsnprintf(b, n, t, va) }
    fn __vsprintf_chk(b: *mut u8, _f: i32, max: usize, t: *const u8, va: Va) -> i32 { let o = made(t, va); string::fits(o.len() + 1, max); put(b, max, &o); o.len() as i32 }
    fn vasprintf(b: *mut *mut u8, t: *const u8, va: Va) -> i32 { let mut o = made(t, va); o.push(0); *b = give(&o); o.len() as i32 - 1 }
    fn vdprintf(fd: i32, t: *const u8, va: Va) -> i32 { let o = made(t, va); file::write(fd, o.as_ptr(), o.len()) as i32 }
    fn vfwprintf(f: *mut File, t: *const u32, va: Va) -> i32 { emit(f, &made_w(t, va)) }
    fn vwprintf(t: *const u32, va: Va) -> i32 { vfwprintf(stdio::__stdoutp, t, va) }
    fn vswprintf(b: *mut u32, n: usize, t: *const u32, va: Va) -> i32 { let o = wide::wide(&made_w(t, va)); if o.len() > n { return -1; } core::ptr::copy_nonoverlapping(o.as_ptr(), b, o.len()); o.len() as i32 - 1 }
    // Con la lingua: non cambia niente.
    fn vfprintf_l(f: *mut File, _l: usize, t: *const u8, va: Va) -> i32 { vfprintf(f, t, va) }
    fn vsnprintf_l(b: *mut u8, n: usize, _l: usize, t: *const u8, va: Va) -> i32 { vsnprintf(b, n, t, va) }
    fn vasprintf_l(b: *mut *mut u8, _l: usize, t: *const u8, va: Va) -> i32 { vasprintf(b, t, va) }
    fn vsscanf_l(b: *const u8, _l: usize, t: *const u8, va: Va) -> i32 { vsscanf(b, t, va) }
    fn setlogmask(_m: i32) -> i32 { 255 }
    fn openlog(_n: *const u8, _o: i32, _f: i32) {}
    fn closelog() {}
    fn vsyslog(_p: i32, _t: *const u8, _va: Va) {}
}
variadic! {
    printf 1 vprintf; fprintf 2 vfprintf; sprintf 2 vsprintf; snprintf 3 vsnprintf; asprintf 2 vasprintf; dprintf 2 vdprintf; __sprintf_chk 4 __vsprintf_chk; __snprintf_chk 5 __vsnprintf_chk;
    wprintf 1 vwprintf; fwprintf 2 vfwprintf; swprintf 3 vswprintf; fprintf_l 3 vfprintf_l; snprintf_l 4 vsnprintf_l; asprintf_l 3 vasprintf_l; sscanf_l 3 vsscanf_l;
    scanf 1 vscanf; sscanf 2 vsscanf; fscanf 2 vfscanf; syslog 2 vsyslog;
}

/// Da dove legge `scanf`: un testo o un file.
enum In<'a> { Text(&'a [u8]), File(*mut File) }
impl In<'_> {
    unsafe fn peek(&self) -> i32 {
        match self { In::Text(t) => t.first().map_or(-1, |&c| c as i32), In::File(f) => ungetc(getc(*f), *f) }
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

unsafe fn scan(mut s: In, f: &[u8], va: Va) -> i32 {
    let (mut i, mut done, mut read) = (0, 0, 0usize);
    let at = |i: usize| f.get(i).copied().unwrap_or(0);
    while i < f.len() {
        let c = f[i];
        i += 1;
        if blank(c) { read += s.take(usize::MAX, blank).len(); continue; }
        if c != b'%' || at(i) == b'%' {
            i += (c == b'%') as usize;
            if s.peek() != c as i32 { return if s.peek() < 0 && done == 0 { -1 } else { done }; }
            s.skip();
            read += 1;
            continue;
        }
        let quiet = at(i) == b'*';
        i += quiet as usize;
        let mut max = 0usize;
        while at(i).is_ascii_digit() { max = max * 10 + (at(i) - b'0') as usize; i += 1; }
        let (mut size, mut make, mut long) = (4, false, false);
        loop {
            match at(i) { b'h' => size = if size == 2 { 1 } else { 2 }, b'l' | b'j' | b'z' | b't' | b'q' => size = 8, b'L' => long = true, b'm' => make = true, _ => break }
            i += 1;
        }
        let kind = at(i);
        i += 1;
        if !matches!(kind, b'c' | b'[' | b'n') { read += s.take(usize::MAX, blank).len(); }
        if kind != b'n' && s.peek() < 0 { return if done == 0 { -1 } else { done }; }
        let lim = if max == 0 { usize::MAX } else { max };
        let got = match kind {
            b'n' => { if !quiet { *(next(va) as *mut i32) = read as i32; } continue }
            b'd' | b'i' | b'u' | b'x' | b'X' | b'o' | b'p' => {
                let base = match kind { b'i' => 0, b'x' | b'X' | b'p' => 16, b'o' => 8, _ => 10 };
                let (mut last, mut hex) = (0, base == 16);
                let t = s.take(lim.min(80), |c| {
                    let x = last == b'0' && c | 32 == b'x' && base != 10;
                    hex |= x;
                    let ok = c.is_ascii_digit() || x || (last == 0 && matches!(c, b'-' | b'+')) || (hex && c.is_ascii_hexdigit());
                    last = c;
                    ok
                });
                let (v, n) = int(&t, base, false);
                if n == 0 { break; }
                if !quiet { core::ptr::copy_nonoverlapping(v.to_le_bytes().as_ptr(), next(va) as *mut u8, if kind == b'p' { 8 } else { size }); }
                t
            }
            b'e' | b'E' | b'f' | b'F' | b'g' | b'G' | b'a' | b'A' => {
                let t = s.take(lim.min(400), |c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'+'));
                let (v, n) = float(&t);
                if n == 0 { break; }
                if !quiet {
                    let p = next(va);
                    if long { asm!("fld qword ptr [{}]", "fstp tbyte ptr [{}]", in(reg) &v, in(reg) p, options(nostack)); } else if size == 8 { *(p as *mut f64) = v } else { *(p as *mut f32) = v as f32 }
                }
                t
            }
            b's' | b'c' | b'[' => {
                let t = match kind {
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
                    let end = (kind != b'c') as usize;
                    let mut p = next(va) as *mut u8;
                    if make { let q = malloc::malloc(t.len() + 1); *(p as *mut *mut u8) = q; p = q; }
                    core::ptr::copy_nonoverlapping(t.as_ptr(), p, t.len());
                    if end == 1 { *p.add(t.len()) = 0; }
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
    fn vsscanf(b: *const u8, t: *const u8, va: Va) -> i32 { scan(In::Text(bytes(b)), bytes(t), va) }
    fn vfscanf(f: *mut File, t: *const u8, va: Va) -> i32 { scan(In::File(f), bytes(t), va) }
    fn vscanf(t: *const u8, va: Va) -> i32 { vfscanf(stdio::__stdinp, t, va) }
}
