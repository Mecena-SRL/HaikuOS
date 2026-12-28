//! `printf` in stile C per i messaggi del driver. La `va_list` x86-64 si legge a mano.

use alloc::vec::Vec;
use core::arch::global_asm;

/// `va_list` secondo l'ABI System V.
#[repr(C)]
pub struct VaList {
    gp: u32,
    fp: u32,
    overflow: *const u64,
    regs: *const u8,
}

impl VaList {
    /// # Safety
    /// La lista deve venire da un chiamante C e avere ancora un argomento intero.
    unsafe fn next(&mut self) -> u64 {
        if self.gp < 48 {
            let v = *(self.regs.add(self.gp as usize) as *const u64);
            self.gp += 8;
            v
        } else {
            let v = *self.overflow;
            self.overflow = self.overflow.add(1);
            v
        }
    }
}

/// Lunghezza di una stringa C.
///
/// # Safety
/// `s` deve finire con uno zero.
pub unsafe fn len(s: *const u8) -> usize {
    (0..).find(|&i| *s.add(i) == 0).unwrap_or(0)
}

/// # Safety
/// `f` è una stringa C e `va` porta gli argomenti che chiede.
pub unsafe fn format(mut f: *const u8, va: &mut VaList) -> Vec<u8> {
    let mut out = Vec::new();
    while *f != 0 {
        if *f != b'%' {
            out.push(*f);
            f = f.add(1);
            continue;
        }
        f = f.add(1);
        let (mut left, mut zero, mut width, mut prec, mut long) = (false, false, 0usize, None, false);
        while let b'-' | b'0' | b'+' | b' ' | b'#' = *f {
            left |= *f == b'-';
            zero |= *f == b'0';
            f = f.add(1);
        }
        let number = |f: &mut *const u8, va: &mut VaList| {
            if **f == b'*' {
                *f = f.add(1);
                return (va.next() as i32).max(0) as usize;
            }
            let mut n = 0;
            while (**f).is_ascii_digit() {
                n = (n * 10 + (**f - b'0') as usize).min(4096);
                *f = f.add(1);
            }
            n
        };
        width = width.max(number(&mut f, va)).min(4096);
        if *f == b'.' {
            f = f.add(1);
            prec = Some(number(&mut f, va));
        }
        while let b'l' | b'h' | b'z' = *f {
            long |= *f != b'h';
            f = f.add(1);
        }
        let conv = *f;
        if conv == 0 {
            break;
        }
        f = f.add(1);
        let mut text = Vec::new();
        match conv {
            b'd' | b'i' | b'u' | b'x' | b'X' | b'p' => {
                let mut v = va.next();
                let signed = matches!(conv, b'd' | b'i');
                if !long && conv != b'p' {
                    v = if signed { v as i32 as i64 as u64 } else { v as u32 as u64 };
                }
                let neg = signed && (v as i64) < 0;
                if neg {
                    v = v.wrapping_neg();
                }
                let base = if matches!(conv, b'x' | b'X' | b'p') { 16 } else { 10 };
                let digits: &[u8] = if conv == b'X' { b"0123456789ABCDEF" } else { b"0123456789abcdef" };
                loop {
                    text.push(digits[(v % base) as usize]);
                    v /= base;
                    if v == 0 {
                        break;
                    }
                }
                if neg {
                    text.push(b'-');
                }
                text.reverse();
            }
            b'c' => text.push(va.next() as u8),
            b's' => {
                let s = va.next() as *const u8;
                if !s.is_null() {
                    let n = (0..prec.unwrap_or(4096)).take_while(|&i| *s.add(i) != 0).count();
                    text.extend_from_slice(core::slice::from_raw_parts(s, n));
                }
            }
            c => text.push(c),
        }
        let pad = width.saturating_sub(text.len());
        let fill = if zero && !left { b'0' } else { b' ' };
        if !left {
            out.resize(out.len() + pad, fill);
        }
        out.extend_from_slice(&text);
        if left {
            out.resize(out.len() + pad, b' ');
        }
    }
    out
}

/// Scrive al più `n - 1` byte e lo zero finale; restituisce la lunghezza intera (come C).
pub unsafe fn put(dst: *mut u8, n: usize, text: &[u8]) -> i32 {
    if n > 0 {
        let k = text.len().min(n - 1);
        core::ptr::copy_nonoverlapping(text.as_ptr(), dst, k);
        *dst.add(k) = 0;
    }
    text.len() as i32
}

// Ingressi variadici: si salvano i registri degli argomenti e si passa la `va_list` dopo quelli fissi.
global_asm!(
    ".macro wl_variadic name, fixed, reg, target",
    ".global \\name",
    "\\name:",
    "sub rsp, 88",
    "mov [rsp+40], rsi",
    "mov [rsp+48], rdx",
    "mov [rsp+56], rcx",
    "mov [rsp+64], r8",
    "mov [rsp+72], r9",
    "mov dword ptr [rsp], \\fixed * 8",
    "mov dword ptr [rsp+4], 48",
    "lea rax, [rsp+96]",
    "mov [rsp+8], rax",
    "lea rax, [rsp+32]",
    "mov [rsp+16], rax",
    "mov \\reg, rsp",
    "call \\target",
    "add rsp, 88",
    "ret",
    ".endm",
    "wl_variadic wlhost_printf, 1, rsi, {p}",
    "wl_variadic wlhost_sprintf, 2, rdx, {s}",
    "wl_variadic wlhost_snprintf, 3, rcx, {n}",
    p = sym crate::osl::vprintf,
    s = sym crate::osl::vsprintf,
    n = sym crate::osl::vsnprintf,
);
