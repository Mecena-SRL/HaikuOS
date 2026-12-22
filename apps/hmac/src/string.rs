//! `string.h` e `ctype.h`. Testo UTF-8.
use crate::thread::me;
use crate::*;
use core::arch::x86_64::*;
use core::ptr::{null, null_mut};

// Fino a 32 byte due letture che si accavallano, poi la copia del processore. Le letture sono tutte prima delle scritture, quindi
// le zone possono toccarsi; oltre, se la destinazione comincia dentro la sorgente, si va dal fondo.
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn memmove(d: *mut u8, s: *const u8, n: usize) -> *mut u8 {
    naked_asm!(
        "mov rax, rdi", "cmp rdx, 16", "jb 2f", "cmp rdx, 32", "ja 5f",
        "movups xmm0, [rsi]", "movups xmm1, [rsi+rdx-16]", "movups [rdi], xmm0", "movups [rdi+rdx-16], xmm1", "ret",
        "2:", "cmp edx, 8", "jb 3f", "mov rcx, [rsi]", "mov r8, [rsi+rdx-8]", "mov [rdi], rcx", "mov [rdi+rdx-8], r8", "ret",
        "3:", "cmp edx, 4", "jb 4f", "mov ecx, [rsi]", "mov r8d, [rsi+rdx-4]", "mov [rdi], ecx", "mov [rdi+rdx-4], r8d", "ret",
        "4:", "test edx, edx", "je 6f", "mov r10d, edx", "shr r10d, 1", "movzx ecx, byte ptr [rsi]", "movzx r9d, byte ptr [rsi+r10]", "movzx r8d, byte ptr [rsi+rdx-1]",
        "mov [rdi], cl", "mov [rdi+r10], r9b", "mov [rdi+rdx-1], r8b", "6:", "ret",
        "5:", "mov rcx, rdi", "sub rcx, rsi", "cmp rcx, rdx", "jb 8f",
        "cmp rdx, 512", "jae 9f",
        "movups xmm2, [rsi+rdx-32]", "movups xmm3, [rsi+rdx-16]", "lea r8, [rdi+rdx-32]",
        "10:", "movups xmm0, [rsi]", "movups xmm1, [rsi+16]", "movups [rdi], xmm0", "movups [rdi+16], xmm1", "add rsi, 32", "add rdi, 32", "cmp rdi, r8", "jb 10b",
        "movups [r8], xmm2", "movups [r8+16], xmm3", "ret",
        "9:", "mov rcx, rdx", "rep movsb", "ret",
        "8:", "test rcx, rcx", "je 6b", "movups xmm2, [rsi]", "movups xmm3, [rsi+16]",
        "11:", "movups xmm0, [rsi+rdx-16]", "movups xmm1, [rsi+rdx-32]", "movups [rdi+rdx-16], xmm0", "movups [rdi+rdx-32], xmm1", "sub rdx, 32", "cmp rdx, 32", "ja 11b",
        "movups [rdi], xmm2", "movups [rdi+16], xmm3", "ret")
}
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn memcpy(d: *mut u8, s: *const u8, n: usize) -> *mut u8 {
    naked_asm!("jmp {}", sym memmove)
}
#[no_mangle]
#[unsafe(naked)]
pub unsafe extern "C" fn memset(d: *mut u8, v: i32, n: usize) -> *mut u8 {
    naked_asm!("mov r8, rdi", "movzx eax, sil", "cmp rdx, 128", "jb 2f", "mov rcx, rdx", "rep stosb", "mov rax, r8", "ret",
        "2:", "cmp edx, 16", "jb 3f", "movd xmm0, eax", "punpcklbw xmm0, xmm0", "pshuflw xmm0, xmm0, 0", "punpcklqdq xmm0, xmm0", "lea rcx, [rdi+rdx-16]",
        "4:", "movups [rdi], xmm0", "add rdi, 16", "cmp rdi, rcx", "jb 4b", "movups [rcx], xmm0", "mov rax, r8", "ret",
        "3:", "test edx, edx", "je 5f", "6:", "mov [rdi+rdx-1], al", "dec edx", "jne 6b", "5:", "mov rax, r8", "ret")
}
#[no_mangle]
pub unsafe extern "C" fn memcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    let mut i = 0;
    while i + 16 <= n {
        let m = _mm_movemask_epi8(_mm_cmpeq_epi8(_mm_loadu_si128(a.add(i).cast()), _mm_loadu_si128(b.add(i).cast())));
        if m != 0xFFFF { i += (!m).trailing_zeros() as usize; return *a.add(i) as i32 - *b.add(i) as i32; }
        i += 16;
    }
    while i < n {
        let (x, y) = (*a.add(i), *b.add(i));
        if x != y { return x as i32 - y as i32; }
        i += 1;
    }
    0
}
#[no_mangle]
pub unsafe extern "C" fn bcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    memcmp(a, b, n)
}
/// Primo posto, da `s` in poi e prima di `n`, dove c'è `c` (o uno zero, se `end`). Legge a pezzi di 16 allineati: mai oltre la pagina.
unsafe fn seek(s: *const u8, c: u8, end: bool, n: usize) -> usize {
    let (want, zero) = (_mm_set1_epi8(c as i8), _mm_setzero_si128());
    let skew = s as usize & 15;
    let (mut p, mut at) = (s.sub(skew), 0isize - skew as isize);
    let mut keep = !0u32 << skew;
    while at < n as isize || at < 0 {
        let v = _mm_load_si128(p.cast());
        let mut m = _mm_movemask_epi8(_mm_cmpeq_epi8(v, want)) as u32;
        if end { m |= _mm_movemask_epi8(_mm_cmpeq_epi8(v, zero)) as u32; }
        m &= keep;
        if m != 0 { return ((at + m.trailing_zeros() as isize) as usize).min(n); }
        (p, at, keep) = (p.add(16), at + 16, !0);
        if at == isize::MAX & !15 { break; }
    }
    n
}
#[no_mangle]
pub unsafe extern "C" fn strlen(s: *const u8) -> usize {
    seek(s, 0, false, isize::MAX as usize)
}
also! { "memmove" memmove; "memcpy" memmove; "memset" memset; "memcmp" memcmp; "bcmp" memcmp; "strlen" strlen; }

fn low(c: u8) -> i32 {
    c.to_ascii_lowercase() as i32
}
const MESSAGES: [&str; 107] = ["Undefined error: 0", "Operation not permitted", "No such file or directory", "No such process", "Interrupted system call", "Input/output error", "Device not configured", "Argument list too long",
    "Exec format error", "Bad file descriptor", "No child processes", "Resource deadlock avoided", "Cannot allocate memory", "Permission denied", "Bad address", "Block device required", "Resource busy", "File exists", "Cross-device link",
    "Operation not supported by device", "Not a directory", "Is a directory", "Invalid argument", "Too many open files in system", "Too many open files", "Inappropriate ioctl for device", "Text file busy", "File too large",
    "No space left on device", "Illegal seek", "Read-only file system", "Too many links", "Broken pipe", "Numerical argument out of domain", "Result too large", "Resource temporarily unavailable", "Operation now in progress",
    "Operation already in progress", "Socket operation on non-socket", "Destination address required", "Message too long", "Protocol wrong type for socket", "Protocol not available", "Protocol not supported", "Socket type not supported",
    "Operation not supported", "Protocol family not supported", "Address family not supported by protocol family", "Address already in use", "Can't assign requested address", "Network is down", "Network is unreachable",
    "Network dropped connection on reset", "Software caused connection abort", "Connection reset by peer", "No buffer space available", "Socket is already connected", "Socket is not connected", "Can't send after socket shutdown",
    "Too many references: can't splice", "Operation timed out", "Connection refused", "Too many levels of symbolic links", "File name too long", "Host is down", "No route to host", "Directory not empty", "Too many processes", "Too many users",
    "Disc quota exceeded", "Stale NFS file handle", "", "", "", "", "", "", "No locks available", "Function not implemented", "Inappropriate file type or format", "Authentication error", "Need authenticator", "Device power is off", "Device error",
    "Value too large to be stored in data type", "Bad executable (or shared library)", "Bad CPU type in executable", "Shared library version mismatch", "Malformed Mach-o file", "Operation canceled", "Identifier removed", "No message of desired type",
    "Illegal byte sequence", "Attribute not found", "Bad message", "EMULTIHOP (Reserved)", "No message available on STREAM", "ENOLINK (Reserved)", "No STR resources", "Not a STREAM", "Protocol error", "STREAM ioctl timeout",
    "Operation not supported on socket", "Policy not found", "State not recoverable", "Previous owner died", "Interface output queue is full"];
pub fn message(e: i32) -> &'static str {
    MESSAGES.get(e as usize).copied().filter(|m| !m.is_empty()).unwrap_or("Unknown error")
}
const SIGNALS: [&str; 32] = ["Unknown signal", "Hangup", "Interrupt", "Quit", "Illegal instruction", "Trace/BPT trap", "Abort trap", "EMT trap", "Floating point exception", "Killed", "Bus error", "Segmentation fault", "Bad system call",
    "Broken pipe", "Alarm clock", "Terminated", "Urgent I/O condition", "Suspended (signal)", "Suspended", "Continued", "Child exited", "Stopped (tty input)", "Stopped (tty output)", "I/O possible", "Cputime limit exceeded",
    "Filesize limit exceeded", "Virtual timer expired", "Profiling timer expired", "Window size changes", "Information request", "User defined signal 1", "User defined signal 2"];

c! {
    fn bzero(d: *mut u8, n: usize) { memset(d, 0, n); }
    fn bcopy(s: *const u8, d: *mut u8, n: usize) { memmove(d, s, n); }
    fn memset_s(d: *mut u8, max: usize, v: i32, n: usize) -> i32 { memset(d, v, n.min(max)); 0 }
    fn memset_pattern4(d: *mut u8, p: *const u8, n: usize) { for i in 0..n { *d.add(i) = *p.add(i & 3); } }
    fn memset_pattern8(d: *mut u8, p: *const u8, n: usize) { for i in 0..n { *d.add(i) = *p.add(i & 7); } }
    fn memset_pattern16(d: *mut u8, p: *const u8, n: usize) {
        let v = _mm_loadu_si128(p.cast());
        for i in 0..n / 16 { _mm_storeu_si128(d.add(i * 16).cast(), v); }
        for i in n & !15..n { *d.add(i) = *p.add(i & 15); }
    }
    fn memccpy(d: *mut u8, s: *const u8, c: i32, n: usize) -> *mut u8 { let k = seek(s, c as u8, false, n); memmove(d, s, (k + 1).min(n)); if k < n { d.add(k + 1) } else { null_mut() } }
    fn memchr(s: *const u8, c: i32, n: usize) -> *const u8 { let k = seek(s, c as u8, false, n.min(isize::MAX as usize)); if k < n && n > 0 && k < isize::MAX as usize { s.add(k) } else { null() } }
    fn memrchr(s: *const u8, c: i32, n: usize) -> *const u8 { (0..n).rev().map(|i| s.add(i)).find(|&p| *p == c as u8).unwrap_or(null()) }
    fn memmem(h: *const u8, hn: usize, w: *const u8, n: usize) -> *const u8 {
        if n == 0 { return h; }
        let mut at = 0;
        while at + n <= hn {
            at += seek(h.add(at), *w, false, hn - n + 1 - at);
            if at + n > hn { break; }
            if memcmp(h.add(at), w, n) == 0 { return h.add(at); }
            at += 1;
        }
        null()
    }
    fn strnlen(s: *const u8, n: usize) -> usize { if n == 0 { 0 } else { seek(s, 0, false, n.min(isize::MAX as usize)) } }
    fn strcpy(d: *mut u8, s: *const u8) -> *mut u8 { memmove(d, s, strlen(s) + 1) }
    fn stpcpy(d: *mut u8, s: *const u8) -> *mut u8 { let n = strlen(s); memmove(d, s, n + 1); d.add(n) }
    fn strncpy(d: *mut u8, s: *const u8, n: usize) -> *mut u8 { stpncpy(d, s, n); d }
    fn stpncpy(d: *mut u8, s: *const u8, n: usize) -> *mut u8 { let k = strnlen(s, n); memmove(d, s, k); memset(d.add(k), 0, n - k); d.add(k) }
    fn strcat(d: *mut u8, s: *const u8) -> *mut u8 { strcpy(d.add(strlen(d)), s); d }
    fn strncat(d: *mut u8, s: *const u8, n: usize) -> *mut u8 { let (e, k) = (d.add(strlen(d)), strnlen(s, n)); memmove(e, s, k); *e.add(k) = 0; d }
    fn strlcpy(d: *mut u8, s: *const u8, n: usize) -> usize { let k = strlen(s); if n > 0 { let m = k.min(n - 1); memmove(d, s, m); *d.add(m) = 0; } k }
    fn strlcat(d: *mut u8, s: *const u8, n: usize) -> usize { let k = strnlen(d, n); k + if k < n { strlcpy(d.add(k), s, n - k) } else { strlen(s) } }
    fn strncmp(a: *const u8, b: *const u8, n: usize) -> i32 {
        for i in 0..n {
            let (x, y) = (*a.add(i), *b.add(i));
            if x != y || x == 0 { return x as i32 - y as i32; }
        }
        0
    }
    fn strcmp(a: *const u8, b: *const u8) -> i32 { strncmp(a, b, usize::MAX) }
    fn strncasecmp(a: *const u8, b: *const u8, n: usize) -> i32 {
        for i in 0..n {
            let (x, y) = (low(*a.add(i)), low(*b.add(i)));
            if x != y || x == 0 { return x - y; }
        }
        0
    }
    fn strcasecmp(a: *const u8, b: *const u8) -> i32 { strncasecmp(a, b, usize::MAX) }
    fn strcasecmp_l(a: *const u8, b: *const u8, _l: usize) -> i32 { strcasecmp(a, b) }
    fn strncasecmp_l(a: *const u8, b: *const u8, n: usize, _l: usize) -> i32 { strncasecmp(a, b, n) }
    fn strcoll(a: *const u8, b: *const u8) -> i32 { strcmp(a, b) }
    fn strcoll_l(a: *const u8, b: *const u8, _l: usize) -> i32 { strcmp(a, b) }
    fn strxfrm(d: *mut u8, s: *const u8, n: usize) -> usize { strlcpy(d, s, n) }
    fn strxfrm_l(d: *mut u8, s: *const u8, n: usize, _l: usize) -> usize { strlcpy(d, s, n) }
    fn strchr(s: *const u8, c: i32) -> *const u8 { let p = s.add(seek(s, c as u8, true, isize::MAX as usize)); if *p == c as u8 { p } else { null() } }
    fn strchrnul(s: *const u8, c: i32) -> *const u8 { s.add(seek(s, c as u8, true, isize::MAX as usize)) }
    fn strrchr(s: *const u8, c: i32) -> *const u8 { memrchr(s, c, strlen(s) + 1) }
    fn strstr(s: *const u8, w: *const u8) -> *const u8 { memmem(s, strlen(s), w, strlen(w)) }
    fn strnstr(s: *const u8, w: *const u8, n: usize) -> *const u8 { memmem(s, strnlen(s, n), w, strlen(w)) }
    fn strcasestr(s: *const u8, w: *const u8) -> *const u8 {
        let n = strlen(w);
        let mut s = s;
        loop {
            if strncasecmp(s, w, n) == 0 { return s; }
            if *s == 0 { return null(); }
            s = s.add(1);
        }
    }
    fn strspn(s: *const u8, set: *const u8) -> usize { let mut n = 0; while *s.add(n) != 0 && !strchr(set, *s.add(n) as i32).is_null() { n += 1; } n }
    fn strcspn(s: *const u8, set: *const u8) -> usize { let mut n = 0; while *s.add(n) != 0 && strchr(set, *s.add(n) as i32).is_null() { n += 1; } n }
    fn strpbrk(s: *const u8, set: *const u8) -> *const u8 { let p = s.add(strcspn(s, set)); if *p == 0 { null() } else { p } }
    fn strdup(s: *const u8) -> *mut u8 { give(core::slice::from_raw_parts(s, strlen(s) + 1)) }
    fn strndup(s: *const u8, n: usize) -> *mut u8 { let k = strnlen(s, n); let p = malloc::malloc(k + 1); memmove(p, s, k); *p.add(k) = 0; p }
    fn strtok_r(s: *mut u8, set: *const u8, at: *mut *mut u8) -> *mut u8 {
        let s = if s.is_null() { *at } else { s };
        if s.is_null() { return s; }
        let s = s.add(strspn(s, set));
        if *s == 0 { *at = null_mut(); return null_mut(); }
        let e = s.add(strcspn(s, set));
        *at = if *e == 0 { null_mut() } else { *e = 0; e.add(1) };
        s
    }
    fn strtok(s: *mut u8, set: *const u8) -> *mut u8 { strtok_r(s, set, &mut me().token) }
    fn strsep(at: *mut *mut u8, set: *const u8) -> *mut u8 {
        let s = *at;
        if s.is_null() { return s; }
        let e = s.add(strcspn(s, set));
        *at = if *e == 0 { null_mut() } else { *e = 0; e.add(1) };
        s
    }
    fn strerror_r(e: i32, b: *mut u8, n: usize) -> i32 {
        let m = message(e);
        if m == "Unknown error" { put(b, n, alloc::format!("{m}: {e}").as_bytes()); 22 } else { put(b, n, m.as_bytes()); if m.len() < n { 0 } else { 34 } }
    }
    fn strerror(e: i32) -> *const u8 { let t = &mut me().text; strerror_r(e, t.as_mut_ptr(), 256); t.as_ptr() }
    fn strsignal(s: i32) -> *const u8 { let t = &mut me().text; put(t.as_mut_ptr(), 256, alloc::format!("{}: {s}", SIGNALS[s as usize & 31]).as_bytes()); t.as_ptr() }
    fn ffs(v: i32) -> i32 { if v == 0 { 0 } else { v.trailing_zeros() as i32 + 1 } }
    fn ffsl(v: i64) -> i32 { if v == 0 { 0 } else { v.trailing_zeros() as i32 + 1 } }
    fn fls(v: i32) -> i32 { 32 - v.leading_zeros() as i32 }
    fn swab(s: *const u8, d: *mut u8, n: isize) { for i in 0..n.max(0) as usize / 2 { let (a, b) = (*s.add(2 * i), *s.add(2 * i + 1)); (*d.add(2 * i), *d.add(2 * i + 1)) = (b, a); } }

    // Le stesse con la misura della destinazione, che il compilatore sa: se non basta il programma si ferma.
    fn __memcpy_chk(d: *mut u8, s: *const u8, n: usize, max: usize) -> *mut u8 { fits(n, max); memmove(d, s, n) }
    fn __memset_chk(d: *mut u8, v: i32, n: usize, max: usize) -> *mut u8 { fits(n, max); memset(d, v, n) }
    fn __strcpy_chk(d: *mut u8, s: *const u8, max: usize) -> *mut u8 { fits(strlen(s) + 1, max); strcpy(d, s) }
    fn __stpcpy_chk(d: *mut u8, s: *const u8, max: usize) -> *mut u8 { fits(strlen(s) + 1, max); stpcpy(d, s) }
    fn __strncpy_chk(d: *mut u8, s: *const u8, n: usize, max: usize) -> *mut u8 { fits(n, max); strncpy(d, s, n) }
    fn __strcat_chk(d: *mut u8, s: *const u8, max: usize) -> *mut u8 { fits(strlen(d) + strlen(s) + 1, max); strcat(d, s) }
    fn __strncat_chk(d: *mut u8, s: *const u8, n: usize, max: usize) -> *mut u8 { fits(strlen(d) + strnlen(s, n) + 1, max); strncat(d, s, n) }
    fn __strlcpy_chk(d: *mut u8, s: *const u8, n: usize, max: usize) -> usize { fits(n, max); strlcpy(d, s, n) }
    fn __strlcat_chk(d: *mut u8, s: *const u8, n: usize, max: usize) -> usize { fits(n, max); strlcat(d, s, n) }
}
also! { "__bzero" bzero; "timingsafe_bcmp" memcmp; "consttime_memequal" memcmp; "__memmove_chk" __memcpy_chk; "index" strchr; "rindex" strrchr; "ffsll" ffsl; "platform_memmove" memmove; }

pub unsafe fn fits(n: usize, max: usize) {
    if n > max { say!("scrittura oltre la fine di una memoria: il programma si ferma\n"); sys::abort(); }
}
