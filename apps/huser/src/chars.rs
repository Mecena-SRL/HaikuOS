//! Le funzioni di `user32` sul testo: `wsprintf`, maiuscole, un carattere avanti e indietro.
use crate::*;

#[link(name = "msvcrt")]
extern "C" {
    fn _vsnprintf(o: *mut u8, n: usize, f: *const u8, v: usize) -> i32;
    fn _vsnwprintf(o: *mut u16, n: usize, f: *const u16, v: usize) -> i32;
}
/// Gli argomenti in più, messi in fila sullo stack.
macro_rules! more {
    ($($n:ident $to:path;)*) => {
        $(#[no_mangle] #[unsafe(naked)] pub unsafe extern "C" fn $n() {
            #[cfg(target_arch = "x86_64")]
            core::arch::naked_asm!("mov [rsp+24], r8", "mov [rsp+32], r9", "lea r8, [rsp+24]", "jmp {}", sym $to);
            #[cfg(target_arch = "x86")]
            core::arch::naked_asm!("lea eax, [esp+12]", "push eax", "push [esp+12]", "push [esp+12]", "call {}", "ret", sym $to);
        })*
    };
}
more! { wsprintfA wvsprintfA; wsprintfW wvsprintfW; }

fn up(c: u16) -> u16 {
    char::from_u32(c as u32).and_then(|c| Some(c.to_uppercase()).filter(|u| u.len() == 1)?.next()).map_or(c, |c| c as u32 as u16)
}
fn low(c: u16) -> u16 {
    char::from_u32(c as u32).and_then(|c| Some(c.to_lowercase()).filter(|u| u.len() == 1)?.next()).map_or(c, |c| c as u32 as u16)
}
unsafe fn each(p: *mut u16, n: usize, f: fn(u16) -> u16) {
    (0..n).for_each(|i| *p.add(i) = f(*p.add(i)));
}
/// Un carattere solo (indirizzo piccolo), o un testo intero.
unsafe fn turn(p: usize, f: fn(u16) -> u16) -> usize {
    if p >> 16 == 0 { return f(p as u16) as usize; }
    each(p as *mut u16, units(p as *const u16).len(), f);
    p
}
/// Testo stretto: cambia solo le lettere che restano lunghe uguali.
unsafe fn turn_a(p: *mut u8, n: usize, f: fn(u16) -> u16) {
    let s = core::slice::from_raw_parts_mut(p, n);
    let v: Vec<u8> = String::from_utf8_lossy(s).chars().map(|c| if (c as u32) < 0x1_0000 { char::from_u32(f(c as u32 as u16) as u32).filter(|d| d.len_utf8() == c.len_utf8()).unwrap_or(c) } else { c }).collect::<String>().into_bytes();
    if v.len() == n { s.copy_from_slice(&v); }
}
fn is(c: u16, f: fn(char) -> bool) -> i32 {
    char::from_u32(c as u32).is_some_and(f) as i32
}

w! {
    fn wvsprintfA(o: *mut u8, f: *const u8, v: usize) -> i32 { let n = _vsnprintf(o, 1024, f, v); if n < 0 { *o.add(1023) = 0; 1023 } else { n } }
    fn wvsprintfW(o: *mut u16, f: *const u16, v: usize) -> i32 { let n = _vsnwprintf(o, 1024, f, v); if n < 0 { *o.add(1023) = 0; 1023 } else { n } }
    fn CharUpperW(p: usize) -> usize { turn(p, up) }
    fn CharLowerW(p: usize) -> usize { turn(p, low) }
    fn CharUpperA(p: usize) -> usize { if p >> 16 == 0 { return (p as u8).to_ascii_uppercase() as usize; } turn_a(p as *mut u8, bytes(p as *const u8).len(), up); p }
    fn CharLowerA(p: usize) -> usize { if p >> 16 == 0 { return (p as u8).to_ascii_lowercase() as usize; } turn_a(p as *mut u8, bytes(p as *const u8).len(), low); p }
    fn CharUpperBuffW(p: *mut u16, n: u32) -> u32 { each(p, n as usize, up); n }
    fn CharLowerBuffW(p: *mut u16, n: u32) -> u32 { each(p, n as usize, low); n }
    fn CharUpperBuffA(p: *mut u8, n: u32) -> u32 { turn_a(p, n as usize, up); n }
    fn CharLowerBuffA(p: *mut u8, n: u32) -> u32 { turn_a(p, n as usize, low); n }
    fn CharNextW(p: *const u16) -> *const u16 { if *p == 0 { p } else { p.add(1) } }
    fn CharPrevW(s: *const u16, p: *const u16) -> *const u16 { if p <= s { s } else { p.sub(1) } }
    fn CharNextA(p: *const u8) -> *const u8 { let mut p = p; if *p != 0 { p = p.add(1); while *p & 0xC0 == 0x80 { p = p.add(1); } } p }
    fn CharPrevA(s: *const u8, p: *const u8) -> *const u8 { let mut p = p; while p > s { p = p.sub(1); if *p & 0xC0 != 0x80 { break; } } p }
    fn CharNextExA(_c: u16, p: *const u8, _f: u32) -> *const u8 { CharNextA(p) }
    fn CharPrevExA(_c: u16, s: *const u8, p: *const u8, _f: u32) -> *const u8 { CharPrevA(s, p) }
    fn IsCharAlphaW(c: u16) -> i32 { is(c, char::is_alphabetic) }
    fn IsCharAlphaNumericW(c: u16) -> i32 { is(c, char::is_alphanumeric) }
    fn IsCharUpperW(c: u16) -> i32 { is(c, char::is_uppercase) }
    fn IsCharLowerW(c: u16) -> i32 { is(c, char::is_lowercase) }
    fn IsCharAlphaA(c: u8) -> i32 { c.is_ascii_alphabetic() as i32 }
    fn IsCharAlphaNumericA(c: u8) -> i32 { c.is_ascii_alphanumeric() as i32 }
    fn IsCharUpperA(c: u8) -> i32 { c.is_ascii_uppercase() as i32 }
    fn IsCharLowerA(c: u8) -> i32 { c.is_ascii_lowercase() as i32 }
    fn CharToOemA(s: *const u8, o: *mut u8) -> i32 { core::ptr::copy(s, o, bytes(s).len() + 1); 1 }
    fn OemToCharA(s: *const u8, o: *mut u8) -> i32 { CharToOemA(s, o) }
    fn CharToOemBuffA(s: *const u8, o: *mut u8, n: u32) -> i32 { core::ptr::copy(s, o, n as usize); 1 }
    fn CharToOemBuffW(s: *const u16, o: *mut u8, n: u32) -> i32 { let b = narrow(core::slice::from_raw_parts(s, n as usize)); copy(&b, o, n as usize); 1 }
    fn OemToCharBuffW(s: *const u8, o: *mut u16, n: u32) -> i32 { (0..n as usize).for_each(|i| *o.add(i) = *s.add(i) as u16); 1 }
    fn OemToCharBuffA(s: *const u8, o: *mut u8, n: u32) -> i32 { CharToOemBuffA(s, o, n) }
    fn CharToOemW(s: *const u16, o: *mut u8) -> i32 { let b = narrow(units(s)); copy(&b, o, b.len() + 1); 1 }
    fn OemToCharW(s: *const u8, o: *mut u16) -> i32 { let b = wide(bytes(s)); copy(&b, o, b.len() + 1); 1 }
}
