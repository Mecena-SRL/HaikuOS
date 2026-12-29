//! Le funzioni di sistema più vecchie e comode (`kernel32`), fatte dentro il programma con quelle che dà il layer:
//! le versioni a testo stretto (`…A`), testo, memoria, risorse, date, file `.ini`. Escono come `k_Nome`.
use crate::time::{join, split, unix};
use crate::*;
use alloc::{boxed::Box, format, vec};
use core::ptr::{copy_nonoverlapping as copy, null, null_mut};

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(p: *const u16) -> usize;
    fn GetModuleHandleExW(f: u32, p: *const u16, o: *mut usize) -> i32;
    fn SetDllDirectoryW(p: *const u16) -> i32;
    fn CreateFileMappingW(h: Handle, s: usize, p: u32, hi: u32, lo: u32, n: *const u16) -> Handle;
    fn CreateMutexW(s: usize, mine: i32, n: *const u16) -> Handle;
    fn CreateSemaphoreW(s: usize, n: i32, max: i32, name: *const u16) -> Handle;
    #[allow(clashing_extern_declarations)]
    fn CreateEventW(s: usize, manual: i32, on: i32, n: *const u16) -> Handle;
    fn SetEvent(h: Handle) -> i32;
    fn WaitForMultipleObjects(n: u32, v: *const Handle, all: i32, ms: u32) -> u32;
    fn GetModuleFileNameW(m: usize, o: *mut u16, n: u32) -> u32;
    fn GetEnvironmentVariableW(k: *const u16, o: *mut u16, n: u32) -> u32;
    fn GetTempPathW(n: u32, o: *mut u16) -> u32;
    fn GetWindowsDirectoryW(o: *mut u16, n: u32) -> u32;
    fn GetVersionExW(v: *mut u32) -> i32;
    fn GetFileAttributesExW(p: *const u16, l: i32, o: *mut u8) -> i32;
    fn SetFileAttributesW(p: *const u16, a: u32) -> i32;
    fn GetComputerNameExW(k: i32, o: *mut u16, n: *mut u32) -> i32;
    fn GetStringTypeW(k: u32, s: *const u16, n: i32, o: *mut u16) -> i32;
    fn CompareStringW(l: u32, f: u32, a: *const u16, n: i32, b: *const u16, m: i32) -> i32;
    fn LCMapStringW(l: u32, f: u32, a: *const u16, n: i32, o: *mut u16, m: i32) -> i32;
    fn GlobalMemoryStatusEx(o: *mut u8) -> i32;
    fn GetCPInfo(cp: u32, o: *mut u8) -> i32;
    fn EnterCriticalSection(c: usize);
    fn LeaveCriticalSection(c: usize);
    fn AcquireSRWLockExclusive(c: usize);
    fn ReleaseSRWLockExclusive(c: usize);
    fn AcquireSRWLockShared(c: usize);
    fn ReleaseSRWLockShared(c: usize);
    fn InitOnceBeginInitialize(o: usize, f: u32, wait: *mut i32, ctx: *mut usize) -> i32;
    fn InitOnceComplete(o: usize, f: u32, ctx: usize) -> i32;
}

#[link(name = "ntdll", kind = "raw-dylib")]
extern "system" {
    /// Evento, mutex o semaforo (0), memoria (1) con questo nome.
    fn HaikuOpen(kind: u32, n: *const u16) -> Handle;
    fn HaikuEye(p: *const u16, sub: i32, f: u32) -> Handle;
    // In realtà sono di `kernelbase`.
    fn SystemFunction036(o: *mut u8, n: u32) -> u8;
    fn WaitOnAddress(a: *const AtomicU32, v: *const u32, n: usize, ms: u32) -> i32;
    fn WakeByAddressSingle(a: *const AtomicU32);
    fn WakeByAddressAll(a: *const AtomicU32);
    fn HaikuApc(o: *mut usize) -> i32;
    fn HaikuSleep(ms: u32, alert: i32) -> u32;
    fn HaikuWaitOne(h: Handle, ms: u32, alert: i32) -> u32;
    fn HaikuWaitMany(n: u32, v: *const Handle, all: i32, ms: u32, alert: i32) -> u32;
    fn HaikuMessage(id: u32, o: *mut u16, n: u32) -> u32;
}

/// Chi aspetta al posto del programma: «basta» e la cosa attesa, «ho finito», chi chiamare. `refs`: il thread e chi l'ha chiesto; l'ultimo
/// chiude tutto e avvisa `done`.
pub struct Attesa { v: [Handle; 2], fine: Handle, to: usize, arg: usize, ms: u32, how: u32, orologio: bool, tid: u32, done: Handle, refs: AtomicU32 }
unsafe fn aspetta(o: *mut *mut Attesa, h: Handle, to: usize, arg: usize, ms: u32, how: u32, orologio: bool) -> i32 {
    let cosa = if orologio { CreateEventW(0, 0, 0, null()) } else { h };
    *o = Box::into_raw(Box::new(Attesa { v: [CreateEventW(0, 1, 0, null()), cosa], fine: CreateEventW(0, 1, 0, null()), to, arg, ms, how, orologio, tid: 0, done: 0, refs: AtomicU32::new(2) }));
    CloseHandle(CreateThread(0, 1 << 16, if orologio { batti } else { attendi } as *const () as usize, *o as usize, 0, null_mut()))
}
unsafe fn lascia(a: *mut Attesa) {
    if (*a).refs.fetch_sub(1, Ordering::SeqCst) == 1 {
        let a = Box::from_raw(a);
        CloseHandle(a.v[0]);
        CloseHandle(a.fine);
        if a.orologio { CloseHandle(a.v[1]); }
        if a.done != 0 { SetEvent(a.done); }
    }
}
/// Le sue chiamate sono finite? Chi lo chiede da una di quelle non aspetta sé stesso.
unsafe fn finita(a: *mut Attesa) { if (*a).tid != GetCurrentThreadId() { WaitForSingleObject((*a).fine, u32::MAX); } }
unsafe extern "system" fn attendi(a: *mut Attesa) -> u32 {
    (*a).tid = GetCurrentThreadId();
    let to: extern "system" fn(usize, u8) = core::mem::transmute((*a).to);
    loop {
        let r = WaitForMultipleObjects(2, (*a).v.as_ptr(), 0, (*a).ms);
        if r != 1 && r != 258 { break; }
        to((*a).arg, (r == 258) as u8);
        if (*a).how & 8 != 0 { break; }
    }
    SetEvent((*a).fine);
    lascia(a);
    0
}

/// Un orologio: `v[1]` dice che i tempi sono cambiati, `ms` è la prossima volta, `how` ogni quanto.
unsafe extern "system" fn batti(a: *mut Attesa) -> u32 {
    (*a).tid = GetCurrentThreadId();
    let to: extern "system" fn(usize, u8) = core::mem::transmute((*a).to);
    let mut ms = (*a).ms;
    loop {
        match WaitForMultipleObjects(2, (*a).v.as_ptr(), 0, ms) {
            1 => ms = (*a).ms,
            258 => { to((*a).arg, 1); ms = if (*a).how == 0 { u32::MAX } else { (*a).how }; }
            _ => break,
        }
    }
    SetEvent((*a).fine);
    lascia(a);
    0
}
/// Chiamate che un altro thread ha messo in coda a questo, dopo un'attesa che le lascia passare.
unsafe fn in_coda(r: u32) -> u32 {
    let mut c = [0usize; 2];
    while r == 0xC0 && HaikuApc(c.as_mut_ptr()) != 0 { core::mem::transmute::<usize, extern "system" fn(usize)>(c[0])(c[1]); }
    r
}

static mut BORN: Option<u64> = None;

/// Testo stretto del programma come largo, con lo zero; nullo resta nullo.
pub struct Wide(Vec<u16>);
pub unsafe fn w(p: *const u8) -> Wide {
    Wide(if p.is_null() { Vec::new() } else { wide(bytes(p)) })
}
impl Wide {
    pub fn p(&self) -> *const u16 {
        if self.0.is_empty() { null() } else { self.0.as_ptr() }
    }
}
pub unsafe fn err(e: u32) -> u32 {
    SetLastError(e);
    0
}
/// Mette `s` in `o` con lo zero: dà quanto è lungo, o quanto posto serve se non ci sta.
pub unsafe fn put<T: Copy + Default>(s: &[T], o: *mut T, n: u32) -> u32 {
    if s.len() as u32 >= n || o.is_null() {
        err(122);
        return s.len() as u32 + 1;
    }
    copy(s.as_ptr(), o, s.len());
    *o.add(s.len()) = T::default();
    s.len() as u32
}
/// Una funzione che scrive testo largo in `(posto, misura)`, con la risposta stretta.
pub unsafe fn via(o: *mut u8, n: u32, f: impl Fn(*mut u16, u32) -> u32) -> u32 {
    let mut b = vec![0; 1024];
    let mut k = f(b.as_mut_ptr(), 1024);
    if k > 1024 {
        b.resize(k as usize, 0);
        k = f(b.as_mut_ptr(), k);
    }
    if k == 0 { 0 } else { put(&narrow(&b[..k as usize]), o, n) }
}
/// Copia in un posto di `n`, tagliando se serve; sempre con lo zero.
pub unsafe fn cut<T: Copy + Default>(s: &[T], o: *mut T, n: usize) -> u32 {
    if n == 0 || o.is_null() {
        return 0;
    }
    let k = s.len().min(n - 1);
    copy(s.as_ptr(), o, k);
    *o.add(k) = T::default();
    k as u32
}
/// Un testo del programma: `n` negativo, fino allo zero compreso.
unsafe fn given<'a, T>(p: *const T, n: i32, len: usize) -> &'a [T] {
    core::slice::from_raw_parts(p, if n < 0 { len + 1 } else { n as usize })
}

// ---- Testo ----
k! {
    fn lstrlenA(p: *const u8) -> i32 { if p.is_null() { 0 } else { string::strlen(p) as i32 } }
    fn lstrcpyA(o: *mut u8, p: *const u8) -> *mut u8 { copy(p, o, string::strlen(p) + 1); o }
    fn lstrcpyW(o: *mut u16, p: *const u16) -> *mut u16 { copy(p, o, string::wcslen(p) + 1); o }
    fn lstrcpynA(o: *mut u8, p: *const u8, n: i32) -> *mut u8 { cut(if p.is_null() { &[] } else { bytes(p) }, o, n.max(0) as usize); o }
    fn lstrcpynW(o: *mut u16, p: *const u16, n: i32) -> *mut u16 { cut(if p.is_null() { &[] } else { units(p) }, o, n.max(0) as usize); o }
    fn lstrcatA(o: *mut u8, p: *const u8) -> *mut u8 { lstrcpyA(o.add(string::strlen(o)), p); o }
    fn lstrcatW(o: *mut u16, p: *const u16) -> *mut u16 { lstrcpyW(o.add(string::wcslen(o)), p); o }
    fn lstrcmpW(a: *const u16, b: *const u16) -> i32 { CompareStringW(0x400, 0, a, -1, b, -1) - 2 }
    fn lstrcmpiW(a: *const u16, b: *const u16) -> i32 { CompareStringW(0x400, 1, a, -1, b, -1) - 2 }
    fn lstrcmpA(a: *const u8, b: *const u8) -> i32 { lstrcmpW(w(a).p(), w(b).p()) }
    fn lstrcmpiA(a: *const u8, b: *const u8) -> i32 { lstrcmpiW(w(a).p(), w(b).p()) }
    fn CompareStringA(l: u32, f: u32, a: *const u8, n: i32, b: *const u8, m: i32) -> i32 {
        let cut = |p, n: i32| wide(if n < 0 { bytes(p) } else { core::slice::from_raw_parts(p, n as usize) });
        CompareStringW(l, f, cut(a, n).as_ptr(), -1, cut(b, m).as_ptr(), -1)
    }
    fn CompareStringEx(_l: usize, f: u32, a: *const u16, n: i32, b: *const u16, m: i32, _v: usize, _r: usize, _p: usize) -> i32 { CompareStringW(0x400, f, a, n, b, m) }
    fn LCMapStringA(l: u32, f: u32, a: *const u8, n: i32, o: *mut u8, m: i32) -> i32 {
        let s = testo(given(a, n, string::strlen(a))).encode_utf16().collect::<Vec<u16>>();
        let mut b = vec![0; s.len() * 3 + 8];
        let k = LCMapStringW(l, f, s.as_ptr(), s.len() as i32, b.as_mut_ptr(), b.len() as i32);
        let r = narrow(&b[..k.max(0) as usize]);
        if m == 0 { return r.len() as i32; }
        if r.len() > m as usize { return err(122) as i32; }
        copy(r.as_ptr(), o, r.len());
        r.len() as i32
    }
    fn MulDiv(a: i32, b: i32, c: i32) -> i32 {
        if c == 0 { return -1; }
        let (p, c) = (a as i64 * b as i64, c as i64);
        i32::try_from((p.abs() + c.abs() / 2) / c.abs() * if (p < 0) != (c < 0) { -1 } else { 1 }).unwrap_or(-1)
    }
    fn FormatMessageA(f: u32, src: *const u8, id: u32, lang: u32, o: *mut u8, n: u32, args: *const usize) -> u32 {
        // I valori `%1` sono testo stretto.
        let s = if f & 0x400 != 0 { compose(&testo(bytes(src)), args, f, |p| String::from_utf8_lossy(bytes(p as *const u8)).into_owned()) } else { match system(id) { Some(s) => s, None => return err(317) } };
        let _ = lang;
        if f & 0x100 != 0 {
            let p = GlobalAlloc(0x40, (s.len() + 1).max(n as usize)) as *mut u8;
            *(o as *mut *mut u8) = p;
            return cut(s.as_bytes(), p, s.len() + 1);
        }
        if s.len() as u32 >= n { return err(122); }
        put(s.as_bytes(), o, n)
    }
    fn FormatMessageW(f: u32, src: *const u16, id: u32, _lang: u32, o: *mut u16, n: u32, args: *const usize) -> u32 {
        let s = if f & 0x400 != 0 { compose(&String::from_utf16_lossy(units(src)), args, f, |p| String::from_utf16_lossy(units(p as *const u16))) } else { match system(id) { Some(s) => s, None => return err(317) } };
        let s: Vec<u16> = s.encode_utf16().collect();
        if f & 0x100 != 0 {
            let p = GlobalAlloc(0x40, 2 * (s.len() + 1).max(n as usize)) as *mut u16;
            *(o as *mut *mut u16) = p;
            return cut(&s, p, s.len() + 1);
        }
        if s.len() as u32 >= n { return err(122); }
        put(&s, o, n)
    }
}
/// Il messaggio di un errore di sistema, con l'a capo.
unsafe fn system(id: u32) -> Option<String> {
    let mut b = [0u16; 512];
    let n = HaikuMessage(id, b.as_mut_ptr(), 512);
    (n > 0).then(|| String::from_utf16_lossy(&b[..n as usize]))
}
/// `%1` … `%99`, con `!formato!`: i numeri interi, il resto testo.
unsafe fn compose(s: &str, args: *const usize, f: u32, text: impl Fn(usize) -> String) -> String {
    let (mut o, mut it) = (String::new(), s.chars().peekable());
    // `va_list` (il puntatore a un puntatore) o, col bit 0x2000, la fila dei valori.
    let args = if args.is_null() || f & 0x200 != 0 { null() } else if f & 0x2000 != 0 { args } else { *(args as *const *const usize) };
    while let Some(c) = it.next() {
        if c != '%' { o.push(c); continue; }
        match it.next() {
            Some('n') => o.push_str("\r\n"),
            Some('0') | None => break,
            Some(c) if c.is_ascii_digit() && !args.is_null() => {
                let mut n = c as usize - 48;
                if let Some(d) = it.peek().and_then(|c| c.to_digit(10)) { n = n * 10 + d as usize; it.next(); }
                let mut how = String::new();
                if it.peek() == Some(&'!') { it.next(); how = it.by_ref().take_while(|c| *c != '!').collect(); }
                let v = *args.add(n - 1);
                let long = (args.add(n - 1) as *const u64).read_unaligned();
                o.push_str(&match how.chars().last() {
                    None | Some('s' | 'S') => text(v),
                    Some('d' | 'i') => if how.contains("64") { format!("{}", long as i64) } else { format!("{}", v as i32) },
                    Some('u') => if how.contains("64") { format!("{long}") } else { format!("{}", v as u32) },
                    Some('c' | 'C') => char::from_u32(v as u32).unwrap_or('?').into(),
                    _ => if how.contains("64") { format!("{long:x}") } else if how.ends_with('p') { format!("{v:x}") } else if how.contains("08") { format!("{:08x}", v as u32) } else { format!("{:x}", v as u32) },
                });
            }
            Some(c) => o.push(c),
        }
    }
    o
}

// ---- File e cartelle, col testo stretto ----
/// `WIN32_FIND_DATAW` → `…A`.
unsafe fn found(d: &[u8; 592], o: *mut u8) {
    copy(d.as_ptr(), o, 44);
    cut(&narrow(units(d.as_ptr().add(44) as *const u16)), o.add(44), 260);
    *o.add(304) = 0;
}
#[repr(align(8))]
struct Find([u8; 592]);
k! {
    fn CreateFileA(p: *const u8, a: u32, s: u32, sa: usize, h: u32, f: u32, t: usize) -> Handle { CreateFileW(w(p).p(), a, s, sa, h, f, t) }
    fn DeleteFileA(p: *const u8) -> i32 { DeleteFileW(w(p).p()) }
    fn CreateDirectoryA(p: *const u8, s: usize) -> i32 { CreateDirectoryW(w(p).p(), s) }
    fn RemoveDirectoryA(p: *const u8) -> i32 { RemoveDirectoryW(w(p).p()) }
    fn GetFileAttributesA(p: *const u8) -> u32 { GetFileAttributesW(w(p).p()) }
    fn GetFileAttributesExA(p: *const u8, l: i32, o: *mut u8) -> i32 { GetFileAttributesExW(w(p).p(), l, o) }
    fn SetFileAttributesA(p: *const u8, a: u32) -> i32 { SetFileAttributesW(w(p).p(), a) }
    fn SetCurrentDirectoryA(p: *const u8) -> i32 { SetCurrentDirectoryW(w(p).p()) }
    fn MoveFileA(a: *const u8, b: *const u8) -> i32 { MoveFileExW(w(a).p(), w(b).p(), 2) }
    fn MoveFileExA(a: *const u8, b: *const u8, f: u32) -> i32 { MoveFileExW(w(a).p(), w(b).p(), f) }
    fn FindFirstFileExA(p: *const u8, _k: u32, o: *mut u8, _s: u32, _f: usize, _x: u32) -> Handle { FindFirstFileA(p, o) }
    fn FindFirstFileA(p: *const u8, o: *mut u8) -> Handle { let mut d = Find([0; 592]); let h = FindFirstFileW(w(p).p(), d.0.as_mut_ptr()); if h != BAD { found(&d.0, o); } h }
    fn FindNextFileA(h: Handle, o: *mut u8) -> i32 { let mut d = Find([0; 592]); let r = FindNextFileW(h, d.0.as_mut_ptr()); if r != 0 { found(&d.0, o); } r }
    fn GetCurrentDirectoryA(n: u32, o: *mut u8) -> u32 { via(o, n, |b, n| GetCurrentDirectoryW(n, b)) }
    fn GetTempPathA(n: u32, o: *mut u8) -> u32 { via(o, n, |b, n| GetTempPathW(n, b)) }
    fn GetWindowsDirectoryA(o: *mut u8, n: u32) -> u32 { via(o, n, |b, n| GetWindowsDirectoryW(b, n)) }
    fn GetSystemWindowsDirectoryW(o: *mut u16, n: u32) -> u32 { GetWindowsDirectoryW(o, n) }
    fn GetSystemWow64DirectoryW(o: *mut u16, n: u32) -> u32 { let v = wide(b"C:\\Windows\\SysWOW64"); if n < 20 { return 20; } copy(v.as_ptr(), o, 20); 19 }
    fn GetSystemWow64DirectoryA(o: *mut u8, n: u32) -> u32 { via(o, n, |b, n| GetSystemWow64DirectoryW(b, n)) }
    // Un programma a 32 bit vede già il vero `System32`: non c'è niente da spegnere.
    fn Wow64DisableWow64FsRedirection(o: *mut usize) -> i32 { *o = 0; 1 }
    fn Wow64RevertWow64FsRedirection(_o: usize) -> i32 { 1 }
    fn Wow64EnableWow64FsRedirection(_on: u8) -> u8 { 1 }
    fn GetModuleFileNameA(m: usize, o: *mut u8, n: u32) -> u32 { via(o, n, |b, n| GetModuleFileNameW(m, b, n)) }
    fn GetFullPathNameA(p: *const u8, n: u32, o: *mut u8, name: *mut *mut u8) -> u32 {
        let p = w(p);
        let k = via(o, n, |b, n| GetFullPathNameW(p.p(), n, b, null_mut()));
        if !name.is_null() && k < n { *name = bytes(o).iter().rposition(|c| *c == b'\\').map(|i| o.add(i + 1)).filter(|p| **p != 0).unwrap_or(null_mut()); }
        k
    }
    fn GetShortPathNameW(p: *const u16, o: *mut u16, n: u32) -> u32 { if GetFileAttributesW(p) == u32::MAX { 0 } else { put(units(p), o, n) } }
    fn GetShortPathNameA(p: *const u8, o: *mut u8, n: u32) -> u32 { if GetFileAttributesA(p) == u32::MAX { 0 } else { put(bytes(p), o, n) } }
    fn GetLongPathNameA(p: *const u8, o: *mut u8, n: u32) -> u32 { GetShortPathNameA(p, o, n) }
    fn GetTempFileNameW(dir: *const u16, pre: *const u16, n: u32, o: *mut u16) -> u32 {
        let (d, pre) = (String::from_utf16_lossy(units(dir)), String::from_utf16_lossy(if pre.is_null() { &[] } else { units(pre) }));
        let mut k = if n != 0 { n & 0xFFFF } else { GetTickCount64() as u32 & 0xFFFF | 1 };
        loop {
            let p = wide(format!("{}\\{}{k:X}.tmp", d.trim_end_matches('\\'), pre.chars().take(3).collect::<String>()).as_bytes());
            if n == 0 {
                let h = CreateFileW(p.as_ptr(), 0x4000_0000, 0, 0, 1, 0, 0);
                if h == BAD && GetLastError() == 80 { k = (k + 1) & 0xFFFF | 1; continue; }
                if h == BAD { return 0; }
                CloseHandle(h);
            }
            copy(p.as_ptr(), o, p.len());
            return k;
        }
    }
    fn GetTempFileNameA(dir: *const u8, pre: *const u8, n: u32, o: *mut u8) -> u32 { let mut b = [0; 600]; let k = GetTempFileNameW(w(dir).p(), w(pre).p(), n, b.as_mut_ptr()); if k != 0 { cut(&narrow(units(b.as_ptr())), o, 260); } k }
    fn CopyFileW(a: *const u16, b: *const u16, once: i32) -> i32 {
        let i = CreateFileW(a, 0x8000_0000, 7, 0, 3, 0, 0);
        if i == BAD { return 0; }
        let o = CreateFileW(b, 0x4000_0000, 0, 0, if once != 0 { 1 } else { 2 }, 0, 0);
        let (mut d, mut n, mut ok) = (vec![0; 1 << 16], 0, o != BAD);
        while ok && ReadFile(i, d.as_mut_ptr(), 1 << 16, &mut n, 0) != 0 && n > 0 { ok = WriteFile(o, d.as_ptr(), n, &mut n, 0) != 0; }
        CloseHandle(i);
        if o != BAD { CloseHandle(o); }
        ok as i32
    }
    /// `b` prende il posto di `a`, che se serve resta come `keep`.
    fn ReplaceFileW(a: *const u16, b: *const u16, keep: *const u16, _f: u32, _x: usize, _y: usize) -> i32 {
        if GetFileAttributesW(a) == !0 || GetFileAttributesW(b) == !0 { return err(2) as i32; }
        if !keep.is_null() && MoveFileExW(a, keep, 3) == 0 { return 0; }
        MoveFileExW(b, a, 3)
    }
    fn CopyFileA(a: *const u8, b: *const u8, once: i32) -> i32 { CopyFileW(w(a).p(), w(b).p(), once) }
    /// `CREATEFILE2_EXTENDED_PARAMETERS`: misura, attributi, segni, sicurezza.
    fn CreateFile2(p: *const u16, a: u32, share: u32, how: u32, x: *const u32) -> Handle { CreateFileW(p, a, share, 0, how, if x.is_null() { 0x80 } else { *x.add(1) | *x.add(2) }, 0) }
    fn CopyFile2(a: *const u16, b: *const u16, x: *const u32) -> i32 { if CopyFileW(a, b, if x.is_null() { 0 } else { *x.add(1) as i32 & 1 }) != 0 { 0 } else { (0x8007_0000 | GetLastError()) as i32 } }
    fn CopyFileExW(a: *const u16, b: *const u16, _f: usize, _d: usize, _c: usize, fl: u32) -> i32 { CopyFileW(a, b, fl as i32 & 1) }
    fn SearchPathW(dir: *const u16, name: *const u16, ext: *const u16, n: u32, o: *mut u16, part: *mut *mut u16) -> u32 {
        let mut f = units(name).to_vec();
        if !ext.is_null() && !f.iter().rev().take_while(|c| !matches!(**c, 47 | 92)).any(|c| *c == 46) { f.extend_from_slice(units(ext)); }
        // Un percorso intero non si cerca.
        if f.get(1) == Some(&58) || matches!(f.first(), Some(47 | 92)) {
            f.push(0);
            return if GetFileAttributesW(f.as_ptr()) != u32::MAX { GetFullPathNameW(f.as_ptr(), n, o, part) } else { err(2) };
        }
        let var = |k: &[u8]| { let (k, mut b) = (wide(k), vec![0; 32768]); let n = GetEnvironmentVariableW(k.as_ptr(), b.as_mut_ptr(), 32768); b.truncate(n as usize); b };
        let mut exe = vec![0; 1024];
        let n0 = GetModuleFileNameW(0, exe.as_mut_ptr(), 1024) as usize;
        exe.truncate(exe[..n0].iter().rposition(|c| *c == 92).unwrap_or(0));
        let path = var(b"PATH");
        let list: Vec<Vec<u16>> = if !dir.is_null() { units(dir).split(|c| *c == 59).map(<[u16]>::to_vec).collect() } else { [exe, vec![46]].into_iter().chain(path.split(|c| *c == 59).map(<[u16]>::to_vec)).collect() };
        for d in list {
            let p: Vec<u16> = d.into_iter().chain([92]).chain(f.iter().copied()).chain([0]).collect();
            if GetFileAttributesW(p.as_ptr()) != u32::MAX { return GetFullPathNameW(p.as_ptr(), n, o, part); }
        }
        err(2)
    }
    fn SearchPathA(dir: *const u8, name: *const u8, ext: *const u8, n: u32, o: *mut u8, _part: usize) -> u32 { let (d, f, e) = (w(dir), w(name), w(ext)); via(o, n, |b, n| SearchPathW(d.p(), f.p(), e.p(), n, b, null_mut())) }
    fn GetFileSizeEx(h: Handle, o: *mut i64) -> i32 { let mut b = [0u32; 13]; let r = GetFileInformationByHandle(h, b.as_mut_ptr() as *mut u8); if r != 0 { *o = (b[8] as i64) << 32 | b[9] as i64; } r }
    fn GetFileSize(h: Handle, hi: *mut u32) -> u32 { let mut n = 0; if GetFileSizeEx(h, &mut n) == 0 { return u32::MAX; } if !hi.is_null() { *hi = (n >> 32) as u32; } SetLastError(0); n as u32 }
    fn SetEndOfFile(h: Handle) -> i32 { let mut at = 0; if SetFilePointerEx(h, 0, &mut at, 1) == 0 { return 0; } SetFileInformationByHandle(h, 6, &raw const at as *const u8, 8) }
    fn GetFileTime(h: Handle, c: *mut u64, a: *mut u64, m: *mut u64) -> i32 {
        let mut b = [0u32; 13];
        let r = GetFileInformationByHandle(h, b.as_mut_ptr() as *mut u8);
        for (o, i) in [(c, 1), (a, 3), (m, 5)] { if r != 0 && !o.is_null() { o.write_unaligned(b[i] as u64 | (b[i + 1] as u64) << 32); } }
        r
    }
    fn GetCompressedFileSizeW(p: *const u16, hi: *mut u32) -> u32 { let mut b = [0u32; 9]; if GetFileAttributesExW(p, 0, b.as_mut_ptr() as *mut u8) == 0 { return u32::MAX; } if !hi.is_null() { *hi = b[7]; } SetLastError(0); b[8] }
    fn GetCompressedFileSizeA(p: *const u8, hi: *mut u32) -> u32 { GetCompressedFileSizeW(w(p).p(), hi) }
    fn MoveFileWithProgressW(a: *const u16, b: *const u16, _f: usize, _d: usize, how: u32) -> i32 { MoveFileExW(a, b, how) }
    fn SetFileApisToOEM() {}
    fn SetFileApisToANSI() {}
    fn AreFileApisANSI() -> i32 { 1 }
    // Un file ha un contenuto solo e un nome solo.
    fn FindFirstStreamW(_p: usize, _l: i32, _d: usize, _f: u32) -> Handle { err(38); BAD }
    fn FindNextStreamW(_h: Handle, _d: usize) -> i32 { err(38) as i32 }
    fn CreateHardLinkW(_a: usize, _b: usize, _s: usize) -> i32 { err(1) as i32 }
    fn CreateSymbolicLinkW(_a: usize, _b: usize, _f: u32) -> u8 { err(1314) as u8 }
    fn FindFirstChangeNotificationW(p: *const u16, sub: i32, f: u32) -> Handle { HaikuEye(p, sub, f) }
    fn FindFirstChangeNotificationA(p: *const u8, sub: i32, f: u32) -> Handle { HaikuEye(w(p).p(), sub, f) }
    // L'evento si spegne da solo quando chi aspettava lo vede.
    fn FindNextChangeNotification(_h: Handle) -> i32 { 1 }
    fn FindCloseChangeNotification(h: Handle) -> i32 { CloseHandle(h) }
    fn ReadDirectoryChangesW(_h: Handle, _b: usize, _n: u32, _sub: i32, _f: u32, _k: usize, _o: usize, _c: usize) -> i32 { err(50) as i32 }
    fn DeviceIoControl(_h: Handle, _c: u32, _a: usize, _n: u32, _b: usize, _m: u32, _k: usize, _o: usize) -> i32 { err(1) as i32 }
    fn LockFile(_h: Handle, _a: u32, _b: u32, _c: u32, _d: u32) -> i32 { 1 }
    fn UnlockFile(_h: Handle, _a: u32, _b: u32, _c: u32, _d: u32) -> i32 { 1 }
    fn LockFileEx(_h: Handle, _f: u32, _r: u32, _a: u32, _b: u32, _o: usize) -> i32 { 1 }
    fn UnlockFileEx(_h: Handle, _r: u32, _a: u32, _b: u32, _o: usize) -> i32 { 1 }
    fn _lopen(p: *const u8, how: i32) -> i32 { CreateFileA(p, [0x8000_0000, 0x4000_0000, 0xC000_0000][(how as usize & 3) % 3], 7, 0, 3, 0, 0) as i32 }
    fn _lcreat(p: *const u8, _a: i32) -> i32 { CreateFileA(p, 0xC000_0000, 7, 0, 2, 0, 0) as i32 }
    fn _lread(h: i32, b: *mut u8, n: u32) -> u32 { let mut k = 0; if ReadFile(h as Handle, b, n, &mut k, 0) != 0 { k } else { u32::MAX } }
    fn _lwrite(h: i32, b: *const u8, n: u32) -> u32 { let mut k = 0; if WriteFile(h as Handle, b, n, &mut k, 0) != 0 { k } else { u32::MAX } }
    fn _llseek(h: i32, d: i32, how: i32) -> i32 { let mut k = 0; if SetFilePointerEx(h as Handle, d as i64, &mut k, how as u32) != 0 { k as i32 } else { -1 } }
    fn _lclose(h: i32) -> i32 { if CloseHandle(h as Handle) != 0 { 0 } else { -1 } }
    fn GetDriveTypeW(p: *const u16) -> u32 { if p.is_null() || matches!(units(p), [67 | 99, 58] | [67 | 99, 58, 92]) { 3 } else { 1 } }
    fn GetDriveTypeA(p: *const u8) -> u32 { GetDriveTypeW(w(p).p()) }
    fn GetLogicalDrives() -> u32 { 4 }
    fn GetLogicalDriveStringsW(n: u32, o: *mut u16) -> u32 { if n < 5 { return 5; } copy([67, 58, 92, 0, 0].as_ptr(), o, 5); 4 }
    fn GetLogicalDriveStringsA(n: u32, o: *mut u8) -> u32 { if n < 5 { return 5; } copy(b"C:\\\0\0".as_ptr(), o, 5); 4 }
    fn GetDiskFreeSpaceExW(_p: usize, a: *mut u64, b: *mut u64, c: *mut u64) -> i32 { for (o, v) in [(a, 1 << 30), (b, 2 << 30), (c, 1 << 30)] { if !o.is_null() { *o = v; } } 1 }
    fn GetDiskFreeSpaceExA(p: usize, a: *mut u64, b: *mut u64, c: *mut u64) -> i32 { GetDiskFreeSpaceExW(p, a, b, c) }
    fn GetDiskFreeSpaceW(_p: usize, a: *mut u32, b: *mut u32, c: *mut u32, d: *mut u32) -> i32 { for (o, v) in [(a, 8), (b, 512), (c, 1 << 18), (d, 1 << 19)] { if !o.is_null() { *o = v; } } 1 }
    fn GetDiskFreeSpaceA(p: usize, a: *mut u32, b: *mut u32, c: *mut u32, d: *mut u32) -> i32 { GetDiskFreeSpaceW(p, a, b, c, d) }
    fn GetVolumeInformationW(_p: usize, v: *mut u16, vn: u32, serial: *mut u32, max: *mut u32, fl: *mut u32, f: *mut u16, n: u32) -> i32 {
        for (o, x) in [(serial, 0x4841_494B), (max, 255), (fl, 7)] { if !o.is_null() { *o = x; } }
        cut(&"HaikuOS".encode_utf16().collect::<Vec<_>>(), v, vn as usize);
        cut(&"NTFS".encode_utf16().collect::<Vec<_>>(), f, n as usize);
        1
    }
    fn GetVolumeInformationA(p: usize, v: *mut u8, vn: u32, serial: *mut u32, max: *mut u32, fl: *mut u32, f: *mut u8, n: u32) -> i32 { cut(b"HaikuOS", v, vn as usize); cut(b"NTFS", f, n as usize); GetVolumeInformationW(p, null_mut(), 0, serial, max, fl, null_mut(), 0) }
}

// ---- Memoria: una maniglia è già l'indirizzo ----
k! {
    fn GlobalAlloc(f: u32, n: usize) -> *mut u8 { HeapAlloc(GetProcessHeap(), if f & 0x40 != 0 { 8 } else { 0 }, n.max(1)) }
    fn GlobalReAlloc(p: *mut u8, n: usize, f: u32) -> *mut u8 { if f & 0x80 != 0 { p } else { HeapReAlloc(GetProcessHeap(), if f & 0x40 != 0 { 8 } else { 0 }, p, n.max(1)) } }
    fn GlobalFree(p: *mut u8) -> *mut u8 { if !p.is_null() { HeapFree(GetProcessHeap(), 0, p); } null_mut() }
    fn GlobalLock(p: *mut u8) -> *mut u8 { p }
    fn GlobalUnlock(_p: *mut u8) -> i32 { err(0) as i32 }
    fn GlobalSize(p: *mut u8) -> usize { if p.is_null() { 0 } else { HeapSize(GetProcessHeap(), 0, p) } }
    fn GlobalHandle(p: *mut u8) -> *mut u8 { p }
    fn GlobalFlags(_p: *mut u8) -> u32 { 0 }
    fn LocalAlloc(f: u32, n: usize) -> *mut u8 { GlobalAlloc(f, n) }
    fn LocalReAlloc(p: *mut u8, n: usize, f: u32) -> *mut u8 { GlobalReAlloc(p, n, f) }
    fn LocalFree(p: *mut u8) -> *mut u8 { GlobalFree(p) }
    fn LocalLock(p: *mut u8) -> *mut u8 { p }
    fn LocalUnlock(_p: *mut u8) -> i32 { err(0) as i32 }
    fn LocalSize(p: *mut u8) -> usize { GlobalSize(p) }
    fn LocalHandle(p: *mut u8) -> *mut u8 { p }
    fn LocalFlags(_p: *mut u8) -> u32 { 0 }
    fn HeapCreate(_f: u32, _a: usize, _b: usize) -> usize { GetProcessHeap() }
    fn HeapDestroy(_h: usize) -> i32 { 1 }
    fn HeapValidate(_h: usize, _f: u32, _p: usize) -> i32 { 1 }
    fn HeapCompact(_h: usize, _f: u32) -> usize { 1 << 20 }
    fn HeapLock(_h: usize) -> i32 { 1 }
    fn HeapUnlock(_h: usize) -> i32 { 1 }
    fn HeapSetInformation(_h: usize, _c: i32, _p: usize, _n: usize) -> i32 { 1 }
    fn HeapQueryInformation(_h: usize, _c: i32, p: *mut u32, _n: usize, k: *mut usize) -> i32 { if !p.is_null() { *p = 2; } if !k.is_null() { *k = 4; } 1 }
    /// Chi è a 32 bit non si aspetta di sentire più di 2 GB.
    fn GlobalMemoryStatus(o: *mut u32) {
        let mut b = [64u64, 0, 0, 0, 0, 0, 0, 0];
        GlobalMemoryStatusEx(b.as_mut_ptr() as *mut u8);
        (*o, *o.add(1)) = (8 + 6 * P as u32, (b[0] >> 32) as u32);
        for i in 0..6 { *(o.add(2) as *mut usize).add(i) = b[i + 1].min(isize::MAX as u64) as usize; }
    }
    /// In KB, tutta quella che c'è.
    fn GetPhysicallyInstalledSystemMemory(o: *mut u64) -> i32 { let mut b = [64u64, 0, 0, 0, 0, 0, 0, 0]; GlobalMemoryStatusEx(b.as_mut_ptr() as *mut u8); *o = b[1] >> 10; 1 }
    /// Come `GetCPInfo`, più il carattere di ripiego, il numero (sempre UTF-8) e il nome.
    fn GetCPInfoExW(cp: u32, _f: u32, o: *mut u8) -> i32 {
        core::ptr::write_bytes(o, 0, 544);
        if GetCPInfo(cp, o) == 0 { return 0; }
        (o.add(18) as *mut [u16; 2]).write_unaligned([0xFFFD, 65001]);
        for (i, c) in "UTF-8".bytes().enumerate() { *o.add(24 + i * 2) = c; }
        1
    }
    fn IsBadReadPtr(p: usize, n: usize) -> i32 { (n != 0 && p < 0x1_0000) as i32 }
    fn IsBadWritePtr(p: usize, n: usize) -> i32 { (n != 0 && p < 0x1_0000) as i32 }
    fn IsBadCodePtr(p: usize) -> i32 { (p < 0x1_0000) as i32 }
    fn IsBadStringPtrA(p: usize, n: usize) -> i32 { (n != 0 && p < 0x1_0000) as i32 }
    fn IsBadStringPtrW(p: usize, n: usize) -> i32 { (n != 0 && p < 0x1_0000) as i32 }
}

// ---- Risorse dentro il programma ----
/// Un nome: un numero (indirizzo piccolo, o «#12»), o testo maiuscolo.
#[derive(PartialEq, Clone)]
enum Name {
    Id(u32),
    Text(Vec<u16>),
}
unsafe fn name(p: *const u16) -> Name {
    if (p as usize) < 0x1_0000 {
        return Name::Id(p as usize as u32);
    }
    let u = String::from_utf16_lossy(units(p));
    match u.strip_prefix('#').and_then(|n| n.parse().ok()) {
        Some(n) => Name::Id(n),
        None => Name::Text(u.to_uppercase().encode_utf16().collect()),
    }
}
/// La cartella delle risorse di un modulo, e quella a `at` coi suoi nomi: (nome, dove, è una cartella).
unsafe fn root(m: usize) -> Option<(usize, usize)> {
    let m = if m == 0 { GetModuleHandleW(null()) } else { m & !3 };
    let opt = m + *((m + 60) as *const u32) as usize + 24;
    let rva = *((opt + if *(opt as *const u16) == 0x10B { 112 } else { 128 }) as *const u32) as usize;
    (rva != 0).then_some((m, m + rva))
}
unsafe fn dir(top: usize, at: usize) -> Vec<(Name, usize, bool)> {
    let d = (top + at) as *const u16;
    let n = *d.add(6) as usize + *d.add(7) as usize;
    (0..n).map(|i| {
        let e = (top + at + 16 + 8 * i) as *const u32;
        let (k, v) = (*e, *e.add(1));
        let k = if k >> 31 != 0 { let s = (top + (k & 0x7FFF_FFFF) as usize) as *const u16; Name::Text(core::slice::from_raw_parts(s.add(1), *s as usize).to_vec()) } else { Name::Id(k) };
        (k, (v & 0x7FFF_FFFF) as usize, v >> 31 != 0)
    }).collect()
}
fn same(a: &Name, b: &Name) -> bool {
    a == b || matches!((a, b), (Name::Text(a), Name::Text(b)) if String::from_utf16_lossy(a).to_uppercase() == String::from_utf16_lossy(b))
}
unsafe fn child(top: usize, at: usize, n: &Name) -> Option<usize> {
    dir(top, at).into_iter().find(|e| same(&e.0, n)).map(|e| e.1)
}
/// Chiama `f` con ogni nome della cartella `at`; falso se il programma vuole smettere.
unsafe fn each(top: usize, at: usize, narrow_: bool, f: impl Fn(usize) -> i32) -> i32 {
    for (n, ..) in dir(top, at) {
        let r = match n {
            Name::Id(i) => f(i as usize),
            Name::Text(t) if narrow_ => f(wide_to_c(&t).as_ptr() as usize),
            Name::Text(mut t) => { t.push(0); f(t.as_ptr() as usize) }
        };
        if r == 0 { return 0; }
    }
    1
}
fn wide_to_c(t: &[u16]) -> Vec<u8> {
    let mut b = narrow(t);
    b.push(0);
    b
}
/// Come `w`, ma un numero al posto del nome resta un numero.
unsafe fn id(p: *const u8, keep: &mut Wide) -> *const u16 {
    if (p as usize) < 0x1_0000 { return p as *const u16; }
    *keep = w(p);
    keep.p()
}
type Each = unsafe extern "system" fn(usize, usize, usize, usize) -> i32;
type EachType = unsafe extern "system" fn(usize, usize, usize) -> i32;
type EachLang = unsafe extern "system" fn(usize, usize, usize, u16, usize) -> i32;
k! {
    fn FindResourceExW(m: usize, t: *const u16, n: *const u16, lang: u16) -> usize {
        let Some((_, top)) = root(m) else { return err(1812) as usize };
        let Some(a) = child(top, 0, &name(t)) else { return err(1813) as usize };
        let Some(b) = child(top, a, &name(n)) else { return err(1814) as usize };
        // La lingua chiesta, poi quella della persona, poi inglese, poi la prima che c'è.
        let l = dir(top, b);
        let of = |v: u32, m: u32| l.iter().find(|e| matches!(e.0, Name::Id(i) if i & m == v & m)).map(|e| top + e.1);
        let me = GetUserDefaultLangID() as u32;
        of(lang as u32, 0xFFFF).filter(|_| lang != 0).or_else(|| of(me, 0xFFFF)).or_else(|| of(me, 0x3FF)).or_else(|| of(0, 0xFFFF)).or_else(|| of(9, 0x3FF)).or_else(|| l.first().map(|e| top + e.1)).unwrap_or(0)
    }
    fn FindResourceW(m: usize, n: *const u16, t: *const u16) -> usize { FindResourceExW(m, t, n, 0) }
    fn FindResourceA(m: usize, n: *const u8, t: *const u8) -> usize { let (mut a, mut b) = (Wide(Vec::new()), Wide(Vec::new())); FindResourceExW(m, id(t, &mut a), id(n, &mut b), 0) }
    fn FindResourceExA(m: usize, t: *const u8, n: *const u8, l: u16) -> usize { let (mut a, mut b) = (Wide(Vec::new()), Wide(Vec::new())); FindResourceExW(m, id(t, &mut a), id(n, &mut b), l) }
    fn LoadResource(m: usize, r: *const u32) -> usize { if r.is_null() { return 0; } root(m).map_or(0, |x| x.0 + *r as usize) }
    fn LockResource(p: usize) -> usize { p }
    fn FreeResource(_p: usize) -> i32 { 0 }
    fn SizeofResource(_m: usize, r: *const u32) -> u32 { if r.is_null() { 0 } else { *r.add(1) } }
    fn EnumResourceNamesW(m: usize, t: *const u16, f: Each, x: usize) -> i32 { let Some((h, top)) = root(m) else { return err(1812) as i32 }; match child(top, 0, &name(t)) { Some(a) => each(top, a, false, |n| f(h, t as usize, n, x)), None => err(1813) as i32 } }
    fn EnumResourceNamesA(m: usize, t: *const u8, f: Each, x: usize) -> i32 { let mut k = Wide(Vec::new()); let Some((h, top)) = root(m) else { return err(1812) as i32 }; match child(top, 0, &name(id(t, &mut k))) { Some(a) => each(top, a, true, |n| f(h, t as usize, n, x)), None => err(1813) as i32 } }
    fn EnumResourceTypesW(m: usize, f: EachType, x: usize) -> i32 { root(m).map_or(0, |(h, top)| each(top, 0, false, |t| f(h, t, x))) }
    fn EnumResourceTypesA(m: usize, f: EachType, x: usize) -> i32 { root(m).map_or(0, |(h, top)| each(top, 0, true, |t| f(h, t, x))) }
    fn EnumResourceLanguagesW(m: usize, t: *const u16, n: *const u16, f: EachLang, x: usize) -> i32 {
        let Some((h, top)) = root(m) else { return err(1812) as i32 };
        let Some(b) = child(top, 0, &name(t)).and_then(|a| child(top, a, &name(n))) else { return err(1814) as i32 };
        dir(top, b).iter().all(|e| !matches!(e.0, Name::Id(l) if f(h, t as usize, n as usize, l as u16, x) == 0)) as i32
    }
}

// ---- Date e ore: l'ora locale è quella universale (vedi `time.rs`) ----
/// `SYSTEMTIME`: anno, mese, giorno della settimana, giorno, ore, minuti, secondi, millesimi.
type St = [u16; 8];
fn st(t: u64) -> St {
    let [s, mi, h, d, m, y, wd, ..] = split(unix(t));
    [(1900 + y) as u16, m as u16 + 1, wd as u16, d as u16, h as u16, mi as u16, s as u16, (t / 10_000 % 1000) as u16]
}
fn ft(s: &St) -> Option<u64> {
    let ok = (1601..=30827).contains(&s[0]) && (1..=12).contains(&s[1]) && (1..=31).contains(&s[3]) && s[4] < 24 && s[5] < 60 && s[6] < 60 && s[7] < 1000;
    ok.then(|| (join(&[s[6] as i32, s[5] as i32, s[4] as i32, s[3] as i32, s[1] as i32 - 1, s[0] as i32 - 1900, 0, 0, 0]) + 11_644_473_600) as u64 * 10_000_000 + s[7] as u64 * 10_000)
}
unsafe fn now() -> u64 {
    let mut t = 0;
    GetSystemTimeAsFileTime(&mut t);
    t
}
k! {
    fn GetSystemTime(o: *mut St) { *o = st(now()); }
    fn GetLocalTime(o: *mut St) { *o = st(now()); }
    fn SetLocalTime(_o: *const St) -> i32 { err(1314) as i32 }
    fn SetSystemTime(_o: *const St) -> i32 { err(1314) as i32 }
    fn FileTimeToSystemTime(t: *const u64, o: *mut St) -> i32 { *o = st(t.read_unaligned()); 1 }
    fn SystemTimeToFileTime(s: *const St, o: *mut u64) -> i32 { match ft(&*s) { Some(t) => { o.write_unaligned(t); 1 } None => err(87) as i32 } }
    fn FileTimeToLocalFileTime(t: *const u64, o: *mut u64) -> i32 { o.write_unaligned(t.read_unaligned()); 1 }
    fn LocalFileTimeToFileTime(t: *const u64, o: *mut u64) -> i32 { o.write_unaligned(t.read_unaligned()); 1 }
    fn SystemTimeToTzSpecificLocalTime(_z: usize, i: *const St, o: *mut St) -> i32 { *o = *i; 1 }
    fn TzSpecificLocalTimeToSystemTime(_z: usize, i: *const St, o: *mut St) -> i32 { *o = *i; 1 }
    fn CompareFileTime(a: *const u64, b: *const u64) -> i32 { a.read_unaligned().cmp(&b.read_unaligned()) as i32 }
    fn FileTimeToDosDateTime(t: *const u64, d: *mut u16, h: *mut u16) -> i32 { let s = st(t.read_unaligned()); if s[0] < 1980 { return err(87) as i32; } *d = (s[0] - 1980) << 9 | s[1] << 5 | s[3]; *h = s[4] << 11 | s[5] << 5 | s[6] / 2; 1 }
    fn DosDateTimeToFileTime(d: u16, h: u16, o: *mut u64) -> i32 { SystemTimeToFileTime(&[1980 + (d >> 9), d >> 5 & 15, 0, d & 31, h >> 11, h >> 5 & 63, (h & 31) * 2, 0], o) }
    fn GetDateFormatW(l: u32, f: u32, s: *const St, p: *const u16, o: *mut u16, n: i32) -> i32 { let r = date(l, f, s, if p.is_null() { None } else { Some(String::from_utf16_lossy(units(p))) }, false); give_to(r, o, n) }
    fn GetTimeFormatW(l: u32, f: u32, s: *const St, p: *const u16, o: *mut u16, n: i32) -> i32 { let r = date(l, f, s, if p.is_null() { None } else { Some(String::from_utf16_lossy(units(p))) }, true); give_to(r, o, n) }
    fn GetDateFormatA(l: u32, f: u32, s: *const St, p: *const u8, o: *mut u8, n: i32) -> i32 { let r = date(l, f, s, if p.is_null() { None } else { Some(String::from_utf8_lossy(bytes(p)).into()) }, false); give_to_a(r, o, n) }
    fn GetTimeFormatA(l: u32, f: u32, s: *const St, p: *const u8, o: *mut u8, n: i32) -> i32 { let r = date(l, f, s, if p.is_null() { None } else { Some(String::from_utf8_lossy(bytes(p)).into()) }, true); give_to_a(r, o, n) }
    fn GetDateFormatEx(_l: usize, f: u32, s: *const St, p: *const u16, o: *mut u16, n: i32, _c: usize) -> i32 { GetDateFormatW(0x400, f, s, p, o, n) }
    fn GetTimeFormatEx(_l: usize, f: u32, s: *const St, p: *const u16, o: *mut u16, n: i32) -> i32 { GetTimeFormatW(0x400, f, s, p, o, n) }
}
/// Risposta di chi conta anche lo zero; con `n` 0 dice solo quanto posto serve.
pub unsafe fn give_to(s: String, o: *mut u16, n: i32) -> i32 {
    let s: Vec<u16> = s.encode_utf16().collect();
    if n == 0 { s.len() as i32 + 1 } else if s.len() as i32 >= n { err(122) as i32 } else { put(&s, o, n as u32) as i32 + 1 }
}
pub unsafe fn give_to_a(s: String, o: *mut u8, n: i32) -> i32 {
    if n == 0 { s.len() as i32 + 1 } else if s.len() as i32 >= n { err(122) as i32 } else { put(s.as_bytes(), o, n as u32) as i32 + 1 }
}
/// Una data o un'ora scritta secondo `p` («dd/MM/yyyy»), o come vuole la lingua.
unsafe fn date(l: u32, f: u32, s: *const St, p: Option<String>, hour: bool) -> String {
    let s = if s.is_null() { st(now()) } else { *s };
    let it = italian(l);
    let p = p.unwrap_or_else(|| if hour { info(it, 0x1003).replace(":ss", if f & 2 != 0 { "" } else { ":ss" }) } else { info(it, if f & 2 != 0 { 0x20 } else { 0x1F }) });
    let wd = ft(&s).map_or(0, |t| st(t)[2] as u32);
    let (mut o, c) = (String::new(), p.chars().collect::<Vec<_>>());
    let mut i = 0;
    while i < c.len() {
        if c[i] == '\'' {
            i += 1;
            while i < c.len() && c[i] != '\'' { o.push(c[i]); i += 1; }
            i += 1;
            continue;
        }
        let n = c[i..].iter().take_while(|x| **x == c[i]).count();
        let two = |v: u16| if n > 1 { format!("{v:02}") } else { format!("{v}") };
        o.push_str(&match (c[i], hour) {
            ('d', false) if n >= 3 => info(it, (if n > 3 { 0x2A } else { 0x31 }) + (wd + 6) % 7),
            ('d', false) => two(s[3]),
            ('M', false) if n >= 3 => info(it, (if n > 3 { 0x38 } else { 0x44 }) + s[1] as u32 - 1),
            ('M', false) => two(s[1]),
            ('y', false) => if n > 2 { format!("{:04}", s[0]) } else { format!("{:02}", s[0] % 100) },
            ('g', false) => String::new(),
            ('h', true) => two((s[4] + 11) % 12 + 1),
            ('H', true) => two(s[4]),
            ('m', true) => two(s[5]),
            ('s', true) => two(s[6]),
            ('t', true) => { let a = if s[4] < 12 { "AM" } else { "PM" }; if n > 1 { a.into() } else { a[..1].into() } }
            (x, _) => core::iter::repeat_n(x, n).collect(),
        });
        i += n;
    }
    o
}

// ---- Lingua: italiano o inglese, come dice `LANG` ----
pub unsafe fn italian(l: u32) -> bool {
    if !matches!(l & 0x3FF, 0) { return l & 0x3FF == 0x10; }
    let (k, mut b) = (wide(b"LANG"), [0u16; 32]);
    GetEnvironmentVariableW(k.as_ptr(), b.as_mut_ptr(), 32) > 0 && b[..2] == [105, 116]
}
fn info(it: bool, k: u32) -> String {
    const G: [&str; 7] = ["lunedì", "martedì", "mercoledì", "giovedì", "venerdì", "sabato", "domenica"];
    const M: [&str; 12] = ["gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre"];
    let day = |i: u32| if it { G[i as usize] } else { time::DAYS[(i as usize + 1) % 7] };
    let month = |i: u32| if it { M[i as usize] } else { time::MONTHS[i as usize] };
    let short = |s: &str| s.chars().take(3).collect::<String>();
    let pick = |a: &str, b: &str| String::from(if it { a } else { b });
    match k & 0xFFFF {
        0x2A..=0x30 => day(k - 0x2A).into(),
        0x31..=0x37 => short(day(k - 0x31)),
        0x38..=0x43 => month(k - 0x38).into(),
        0x44..=0x4F => short(month(k - 0x44)),
        1 => pick("0410", "0409"),
        2 => pick("Italiano (Italia)", "English (United States)"),
        3 => pick("ITA", "ENU"),
        4 => pick("italiano", "English"),
        5 => pick("39", "1"),
        6 => pick("Italia", "United States"),
        7 => pick("ITA", "USA"),
        8 => pick("Italia", "United States"),
        0xB | 0x1004 | 0x1011 => "65001".into(),
        0xC => pick(";", ","),
        0xD => pick("0", "1"),
        0xE | 0x16 => pick(",", "."),
        0xF | 0x17 => pick(".", ","),
        0x10 | 0x18 => "3;0".into(),
        0x11 | 0x19 | 0x1A => "2".into(),
        0x12 | 0x24 | 0x26 | 0x27 => "1".into(),
        0x13 => "0123456789".into(),
        0x14 => pick("€", "$"),
        0x15 => pick("EUR", "USD"),
        0x1B => pick("2", "0"),
        0x1D => "/".into(),
        0x1E => ":".into(),
        0x1F => pick("dd/MM/yyyy", "M/d/yyyy"),
        0x20 => pick("dddd d MMMM yyyy", "dddd, MMMM d, yyyy"),
        0x21 | 0x22 => pick("1", "0"),
        0x23 => pick("1", "0"),
        0x28 | 0x29 if it => String::new(),
        0x28 => "AM".into(),
        0x29 => "PM".into(),
        0x51 => "-".into(),
        0x59 => pick("it", "en"),
        0x5A => pick("IT", "US"),
        0x5C => pick("it-IT", "en-US"),
        0x1001 => pick("Italian", "English"),
        0x1002 => pick("Italy", "United States"),
        0x1003 => pick("HH:mm:ss", "h:mm:ss tt"),
        0x1009 => "1".into(),
        0x100C => pick("0", "6"),
        0x100D => pick("2", "0"),
        _ => String::new(),
    }
}
k! {
    fn GetLocaleInfoW(l: u32, k: u32, o: *mut u16, n: i32) -> i32 {
        let s = info(italian(l), k & 0xFFFF);
        if k & 0x2000_0000 != 0 {
            if n >= 2 { (o as *mut u32).write_unaligned(if k & 0xFFFF == 1 { u32::from_str_radix(&s, 16) } else { s.parse() }.unwrap_or(0)); }
            return 2;
        }
        give_to(s, o, n)
    }
    fn GetLocaleInfoA(l: u32, k: u32, o: *mut u8, n: i32) -> i32 { if k & 0x2000_0000 != 0 { return GetLocaleInfoW(l, k, o as *mut u16, 2) * 2; } give_to_a(info(italian(l), k & 0xFFFF), o, n) }
    fn GetLocaleInfoEx(l: *const u16, k: u32, o: *mut u16, n: i32) -> i32 { GetLocaleInfoW(LocaleNameToLCID(l, 0), k, o, n) }
    fn LocaleNameToLCID(l: *const u16, _f: u32) -> u32 { if l.is_null() || *l == 0 { return GetUserDefaultLCID(); } if units(l).starts_with(&[105, 116]) { 0x410 } else { 0x409 } }
    fn LCIDToLocaleName(l: u32, o: *mut u16, n: i32, _f: u32) -> i32 { give_to(info(italian(l), 0x5C), o, n) }
    fn GetUserDefaultLocaleName(o: *mut u16, n: i32) -> i32 { give_to(info(italian(0), 0x5C), o, n) }
    fn GetSystemDefaultLocaleName(o: *mut u16, n: i32) -> i32 { give_to(info(italian(0), 0x5C), o, n) }
    fn EnumSystemLocalesW(f: unsafe extern "system" fn(*const u16) -> i32, _k: u32) -> i32 { for l in [&b"00000410"[..], b"00000409"] { if f(wide(l).as_ptr()) == 0 { break; } } 1 }
    fn EnumSystemLocalesA(f: unsafe extern "system" fn(*const u8) -> i32, _k: u32) -> i32 { for l in [c"00000410", c"00000409"] { if f(l.as_ptr().cast()) == 0 { break; } } 1 }
    /// Con i punti delle migliaia; quante cifre dopo la virgola lo dice il programma, o due.
    fn GetCurrencyFormatW(l: u32, f: u32, v: *const u16, _fmt: usize, o: *mut u16, n: i32) -> i32 {
        let k = GetNumberFormatW(l, f, v, null(), core::ptr::null_mut(), 0) + 2;
        if n == 0 { return k; }
        if n < k { return err(122) as i32; }
        GetNumberFormatW(l, f, v, null(), o, n);
        copy([32, 0x20AC, 0].as_ptr(), o.add(k as usize - 3), 3);
        k
    }
    fn GetNumberFormatW(l: u32, _f: u32, v: *const u16, fmt: *const u32, o: *mut u16, n: i32) -> i32 {
        let s = String::from_utf16_lossy(units(v));
        let (minus, s) = s.strip_prefix('-').map_or(("", &*s), |s| ("-", s));
        let (whole, part) = s.split_once('.').unwrap_or((s, ""));
        let digits = if fmt.is_null() { 2 } else { *fmt as usize };
        let (dot, comma) = if italian(l) { ('.', ',') } else { (',', '.') };
        let mut t = String::from(minus);
        for (i, c) in whole.chars().enumerate() { if i > 0 && (whole.len() - i) % 3 == 0 { t.push(dot); } t.push(c); }
        if digits > 0 { t.push(comma); t.extend(part.chars().chain(core::iter::repeat('0')).take(digits)); }
        give_to(t, o, n)
    }
    fn GetStringTypeExW(_l: u32, k: u32, s: *const u16, n: i32, o: *mut u16) -> i32 { GetStringTypeW(k, s, n, o) }
    // Quale versione di una libreria di sistema (i «manifest»): ce n'è una sola.
    fn GetSystemTimeAdjustment(a: *mut u32, b: *mut u32, off: *mut i32) -> i32 { (*a, *b, *off) = (156_250, 156_250, 1); 1 }
    fn DebugBreak() { core::arch::asm!("int3") }
    fn FatalAppExitA(_a: u32, _m: usize) { ExitProcess(3) }
    fn FatalAppExitW(_a: u32, _m: usize) { ExitProcess(3) }
    fn GetModuleFileNameExW(_p: Handle, m: usize, o: *mut u16, n: u32) -> u32 { GetModuleFileNameW(m, o, n) }
    fn K32GetModuleFileNameExW(_p: Handle, m: usize, o: *mut u16, n: u32) -> u32 { GetModuleFileNameW(m, o, n) }
    fn CreateActCtxW(_p: usize) -> usize { 1 }
    fn ActivateActCtx(_h: usize, k: *mut usize) -> i32 { *k = 1; 1 }
    fn DeactivateActCtx(_f: u32, _k: usize) -> i32 { 1 }
    fn FindActCtxSectionStringW(_f: u32, _g: usize, _k: u32, _s: usize, _o: usize) -> i32 { err(14007) as i32 }
    /// Solo la prima domanda, «qual è il contesto?»: uno, sempre lo stesso (le librerie nuove dei controlli ci sono sempre).
    fn QueryActCtxW(_f: u32, _h: usize, _i: usize, k: u32, o: *mut usize, n: usize, _w: usize) -> i32 { if k == 1 && n >= 16 { (*o, *o.add(1)) = (1, 0); 1 } else { err(14000) as i32 } }
    fn GetUserDefaultLCID() -> u32 { if italian(0) { 0x410 } else { 0x409 } }
    fn GetSystemDefaultLCID() -> u32 { GetUserDefaultLCID() }
    fn GetThreadLocale() -> u32 { GetUserDefaultLCID() }
    fn SetThreadLocale(_l: u32) -> i32 { 1 }
    fn GetUserDefaultLangID() -> u16 { GetUserDefaultLCID() as u16 }
    fn GetSystemDefaultLangID() -> u16 { GetUserDefaultLCID() as u16 }
    fn GetUserDefaultUILanguage() -> u16 { GetUserDefaultLCID() as u16 }
    fn GetSystemDefaultUILanguage() -> u16 { GetUserDefaultLCID() as u16 }
    fn GetThreadUILanguage() -> u16 { GetUserDefaultLCID() as u16 }
    fn SetThreadUILanguage(l: u16) -> u16 { l }
    fn ConvertDefaultLocale(l: u32) -> u32 { if l & 0x3FF == 0 { GetUserDefaultLCID() } else { l } }
    fn IsValidLocale(_l: u32, _f: u32) -> i32 { 1 }
    fn IsValidLocaleName(_l: usize) -> i32 { 1 }
    /// Le lingue da chiedere ai siti.
    fn GetAcceptLanguagesW(o: *mut u16, n: *mut u32) -> i32 {
        let v = wide(if italian(0) { b"it-IT,it;q=0.9,en;q=0.8" } else { b"en-US,en;q=0.9" });
        if (*n as usize) < v.len() { return 0x8007_007Au32 as i32; }
        copy(v.as_ptr(), o, v.len());
        *n = v.len() as u32 - 1;
        0
    }
    fn GetUserPreferredUILanguages(f: u32, k: *mut u32, o: *mut u16, n: *mut u32) -> i32 {
        let s: Vec<u16> = if f & 4 != 0 { info(italian(0), 1) } else { info(italian(0), 0x5C) }.encode_utf16().chain([0, 0]).collect();
        *k = 1;
        let room = core::mem::replace(&mut *n, s.len() as u32);
        if o.is_null() { return 1; }
        if room < s.len() as u32 { return err(122) as i32; }
        copy(s.as_ptr(), o, s.len());
        1
    }
}

/// Un lavoro da fare in disparte, quante volte si vuole (`TP_WORK`): `left` quelle che mancano, `refs` chi lo tiene.
pub struct Work { f: unsafe extern "system" fn(*mut Work, usize, *mut Work), x: usize, left: AtomicU32, refs: AtomicU32 }
unsafe extern "system" fn work(w: *mut Work) -> u32 {
    ((*w).f)(w, (*w).x, w);
    if (*w).left.fetch_sub(1, Ordering::SeqCst) == 1 { WakeByAddressAll(&(*w).left); }
    CloseThreadpoolWork(w);
    0
}

type Tocca = unsafe extern "system" fn(*mut Ora, usize, *mut Ora, u32);
/// Chi si chiama quando scatta un orologio o finisce un'attesa.
/// `prima`: l'attesa che c'era prima di questa, se qualcuno volesse sapere che ha finito.
pub struct Ora { f: Tocca, x: usize, a: *mut Attesa, prima: *mut Attesa }
unsafe fn basta(o: *mut Ora) {
    let a = core::mem::replace(&mut (*o).a, null_mut());
    if a.is_null() { return; }
    SetEvent((*a).v[0]);
    let p = core::mem::replace(&mut (*o).prima, a);
    if !p.is_null() { lascia(p); }
}
/// Le pagine da un byte per carattere: Windows occidentale, Latin-1, ASCII.
fn latina(cp: u32) -> bool { matches!(cp, 1252 | 28591 | 20127) }
unsafe fn chiudi(o: *mut Ora) {
    basta(o);
    let p = core::mem::replace(&mut (*o).prima, null_mut());
    if !p.is_null() { lascia(p); }
}
unsafe fn aspetta_tutte(o: *mut Ora, via: i32) {
    if via != 0 { basta(o); }
    if !(*o).prima.is_null() { finita((*o).prima); }
}
unsafe extern "system" fn tocca(o: *mut Ora, late: u8) { ((*o).f)(o, (*o).x, o, if late != 0 { 258 } else { 0 }) }
/// Fra quanti millisecondi: un'ora (positiva), o un tempo da adesso (negativo), in decimi di milionesimo di secondo. Nullo: mai.
unsafe fn fra(when: *const i64) -> u32 {
    if when.is_null() { return !0; }
    let mut now = 0i64;
    GetSystemTimeAsFileTime(&mut now as *mut i64 as _);
    (if *when > 0 { *when - now } else { when.read().saturating_neg() }.max(0) / 10_000).min(u32::MAX as i64 - 1) as u32
}

// ---- Il sistema e il programma ----
k! {
    // Le pagine di codici: quella del sistema è UTF-8 (`testo`), più la 1252 dei programmi vecchi. Un byte che non va diventa `U+FFFD`, o con `f & 8` fa dire di no a chi ha chiesto proprio UTF-8.
    fn MultiByteToWideChar(cp: u32, f: u32, p: *const u8, n: i32, o: *mut u16, room: i32) -> i32 {
        if p.is_null() || n == 0 { return err(87) as i32; }
        let (room, mut k) = (room.max(0) as usize, 0);
        let mut put = |c: u16| { if k < room { *o.add(k) = c; } k += 1; };
        let b = core::slice::from_raw_parts(p, if n < 0 { string::strlen(p) + 1 } else { n as usize });
        if latina(cp) {
            b.iter().for_each(|&c| put(latin(c) as u16));
        } else if cp < 4 && core::str::from_utf8(b).is_err() {
            testo(b).encode_utf16().for_each(&mut put);
        } else {
            for c in b.utf8_chunks() {
                c.valid().encode_utf16().for_each(&mut put);
                if !c.invalid().is_empty() {
                    if f & 8 != 0 && cp == 65001 { return err(1113) as i32; }
                    put(0xFFFD);
                }
            }
        }
        if room != 0 && k > room { return err(122) as i32; }
        k as i32
    }
    fn WideCharToMultiByte(cp: u32, _f: u32, p: *const u16, n: i32, o: *mut u8, room: i32, other: *const u8, manca: *mut i32) -> i32 {
        if p.is_null() || n == 0 { return err(87) as i32; }
        let (room, mut k, mut b, mut lost) = (room.max(0) as usize, 0, [0; 4], false);
        let mut put = |x: u8| { if k < room { *o.add(k) = x; } k += 1; };
        for c in char::decode_utf16(core::slice::from_raw_parts(p, if n < 0 { string::wcslen(p) + 1 } else { n as usize }).iter().copied()) {
            let c = c.unwrap_or('\u{FFFD}');
            if latina(cp) {
                put((0..=255).find(|&x| latin(x) == c).unwrap_or_else(|| { lost = true; if other.is_null() { b'?' } else { *other } }));
            } else {
                c.encode_utf8(&mut b).bytes().for_each(&mut put);
            }
        }
        if !manca.is_null() { *manca = lost as i32; }
        if room != 0 && k > room { return err(122) as i32; }
        k as i32
    }
    fn GetStartupInfoA(o: *mut u8) { core::ptr::write_bytes(o, 0, spawn::INFO); *o = spawn::INFO as u8; }
    fn GetEnvironmentVariableA(k: *const u8, o: *mut u8, n: u32) -> u32 { let k = w(k); via(o, n, |b, n| GetEnvironmentVariableW(k.p(), b, n)) }
    fn SetEnvironmentVariableA(k: *const u8, v: *const u8) -> i32 { SetEnvironmentVariableW(w(k).p(), w(v).p()) }
    fn ExpandEnvironmentStringsW(p: *const u16, o: *mut u16, n: u32) -> u32 { let r = expand(units(p)); if r.len() as u32 + 1 <= n { put(&r, o, n); } r.len() as u32 + 1 }
    fn ExpandEnvironmentStringsA(p: *const u8, o: *mut u8, n: u32) -> u32 { let r = narrow(&expand(&wide(bytes(p))[..string::strlen(p).min(wide(bytes(p)).len() - 1)])); if r.len() as u32 + 1 <= n { put(&r, o, n); } r.len() as u32 + 1 }
    // Privilegi, utenti e permessi sui file di Windows: nella sandbox non ce ne sono, e i programmi ne fanno a meno.
    fn OpenThreadToken(_t: Handle, _a: u32, _s: i32, o: *mut usize) -> i32 { *o = 0; err(1008) as i32 }
    // Nessun certificato: di chi fidarsi lo sa il sistema.
    fn CertOpenStore(_a: usize, _b: usize, _c: usize, _d: usize, _e: usize) -> usize { err(2) as usize }
    fn CertOpenSystemStoreW(_a: usize, _b: usize) -> usize { err(2) as usize }
    fn CertCloseStore(_a: usize, _b: usize) -> i32 { 1 }
    fn CertEnumCertificatesInStore(_a: usize, _b: usize) -> usize { 0 }
    fn CertFindCertificateInStore(_a: usize, _b: usize, _c: usize, _d: usize, _e: usize, _f: usize) -> usize { 0 }
    fn CertCreateCertificateContext(_a: usize, _b: usize, _c: usize) -> usize { err(2) as usize }
    fn CertDuplicateCertificateContext(c: usize) -> usize { c }
    fn CertFreeCertificateContext(_a: usize) -> i32 { 1 }
    fn CertFreeCertificateChain(_a: usize) {}
    fn CertGetCertificateChain(_a: usize, _b: usize, _c: usize, _d: usize, _e: usize, _f: usize, _g: usize, _h: usize) -> i32 { 0 }
    fn CertGetCertificateContextProperty(_a: usize, _b: usize, _c: usize, _d: usize) -> i32 { 0 }
    fn CertAddCertificateContextToStore(_a: usize, _b: usize, _c: usize, _d: usize) -> i32 { 0 }
    fn NetShareEnum(_a: usize, _b: usize, _c: usize, _d: usize, _e: usize, _f: usize, _g: usize) -> u32 { 50 }
    fn NetApiBufferFree(p: usize) -> u32 { stdlib::free(p as *mut u8); 0 }
    /// `WKSTA_INFO_100` e `_101`: che Windows è, e come si chiama il computer.
    fn NetWkstaGetInfo(_s: usize, k: u32, o: *mut *mut usize) -> u32 {
        if !matches!(k, 100 | 101) { return 124; }
        let p = stdlib::calloc(1, 6 * P + 64) as *mut usize;
        let name = wide(b"HAIKU").into_iter().chain(wide(b"WORKGROUP")).chain([0]).collect::<Vec<_>>();
        let t = p.add(6) as *mut u16;
        copy(name.as_ptr(), t, name.len());
        *(p as *mut u32) = 500;
        (*p.add(1), *p.add(2)) = (t as usize, t.add(6) as usize);
        *(p.add(3) as *mut [u32; 2]) = [10, 0];
        *p.add(if P == 8 { 4 } else { 5 }) = t.add(16) as usize;
        *o = p;
        0
    }
    /// Del calendario gregoriano si chiedono l'era e da che anno conta.
    fn EnumCalendarInfoW(f: unsafe extern "system" fn(*const u16) -> i32, _l: u32, _c: u32, k: u32) -> i32 { match k { 3 => _ = f(wide(b"0").as_ptr()), 4 => _ = f(wide(b"d.C.").as_ptr()), _ => {} } 1 }
    fn EnumCalendarInfoA(f: unsafe extern "system" fn(*const u8) -> i32, _l: u32, _c: u32, k: u32) -> i32 { match k { 3 => _ = f(c"0".as_ptr().cast()), 4 => _ = f(c"d.C.".as_ptr().cast()), _ => {} } 1 }
    /// Un thread aspetta e poi chiama (`how & 8`: una volta sola).
    fn RegisterWaitForSingleObject(o: *mut *mut Attesa, h: Handle, to: usize, arg: usize, ms: u32, how: u32) -> i32 { aspetta(o, h, to, arg, ms, how, false) }
    fn UnregisterWaitEx(a: *mut Attesa, done: Handle) -> i32 {
        if done != usize::MAX { (*a).done = done; }
        SetEvent((*a).v[0]);
        if done == usize::MAX { finita(a); }
        lascia(a);
        1
    }
    fn UnregisterWait(a: *mut Attesa) -> i32 { UnregisterWaitEx(a, 0) }
    fn CreateTimerQueueTimer(o: *mut *mut Attesa, _q: Handle, to: usize, arg: usize, ms: u32, each: u32, _how: u32) -> i32 { aspetta(o, 0, to, arg, ms, each, true) }
    fn ChangeTimerQueueTimer(_q: Handle, a: *mut Attesa, ms: u32, each: u32) -> i32 { ((*a).ms, (*a).how) = (ms, each); SetEvent((*a).v[1]) }
    fn DeleteTimerQueueTimer(_q: Handle, a: *mut Attesa, done: Handle) -> i32 { UnregisterWaitEx(a, done) }
    fn SleepEx(ms: u32, alert: i32) -> u32 { in_coda(HaikuSleep(ms, alert)) }
    fn WaitForSingleObjectEx(h: Handle, ms: u32, alert: i32) -> u32 { in_coda(HaikuWaitOne(h, ms, alert)) }
    fn WaitForMultipleObjectsEx(n: u32, v: *const Handle, all: i32, ms: u32, alert: i32) -> u32 { in_coda(HaikuWaitMany(n, v, all, ms, alert)) }
    fn GetProcessWorkingSetSize(_h: Handle, a: *mut usize, b: *mut usize) -> i32 { (*a, *b) = (200 << 10, 1 << 30); 1 }
    fn SetThreadErrorMode(_m: u32, old: *mut u32) -> i32 { if !old.is_null() { *old = 0; } 1 }
    fn GetThreadErrorMode() -> u32 { 0 }
    fn IsValidLanguageGroup(_g: u32, _f: u32) -> i32 { 1 }
    fn GetUserGeoID(_c: i32) -> i32 { 118 }
    /// Il paese: 4 e 5 le sue sigle, 8 il nome.
    fn GetGeoInfoW(_g: i32, k: i32, o: *mut u16, n: i32, _l: u16) -> i32 {
        let t = match k { 4 => "IT", 5 => "ITA", 8 => "Italia", _ => return err(87) as i32 };
        let v: Vec<u16> = t.encode_utf16().chain([0]).collect();
        if n > 0 { copy(v.as_ptr(), o, v.len().min(n as usize)); }
        v.len() as i32
    }
    fn GetNumaHighestNodeNumber(n: *mut u32) -> i32 { *n = 0; 1 }
    fn GetNumaNodeProcessorMaskEx(_n: u16, m: *mut [u64; 2]) -> i32 { *m = [1, 0]; 1 }
    fn SetThreadGroupAffinity(_t: usize, _m: usize, _o: usize) -> i32 { 1 }
    fn VirtualLock(_p: usize, _n: usize) -> i32 { 1 }
    fn VirtualUnlock(_p: usize, _n: usize) -> i32 { 1 }
    fn CheckRemoteDebuggerPresent(_p: usize, o: *mut i32) -> i32 { *o = 0; 1 }
    fn WTSGetActiveConsoleSessionId() -> u32 { 1 }
    fn WTSQuerySessionInformationW(_a: usize, _b: usize, _c: usize, _d: usize, _e: usize) -> i32 { 0 }
    fn WTSFreeMemory(_p: usize) {}
    fn GetVolumePathNamesForVolumeNameW(_a: usize, _b: usize, _c: usize, _d: usize) -> i32 { err(2) as i32 }
    fn RegisterEventSourceW(_s: usize, _n: usize) -> usize { 1 }
    fn DeregisterEventSource(_h: usize) -> i32 { 1 }
    fn ReportEventW(_a: usize, _b: usize, _c: usize, _d: usize, _e: usize, _f: usize, _g: usize, _h: usize, _i: usize) -> i32 { 1 }
    fn AdjustTokenPrivileges(_t: usize, _off: i32, _n: usize, _k: u32, _p: usize, _r: usize) -> i32 { err(6) as i32 }
    fn LookupPrivilegeValueW(_s: usize, _n: usize, _o: usize) -> i32 { err(1313) as i32 }
    fn LookupPrivilegeValueA(_s: usize, _n: usize, _o: usize) -> i32 { err(1313) as i32 }
    fn LookupAccountNameW(_s: usize, _n: usize, _i: usize, _k: usize, _d: usize, _m: usize, _u: usize) -> i32 { err(1332) as i32 }
    fn LookupAccountSidW(_s: usize, _i: usize, _n: usize, _k: usize, _d: usize, _m: usize, _u: usize) -> i32 { err(1332) as i32 }
    fn GetFileSecurityW(_p: usize, _w: u32, _d: usize, _n: u32, k: *mut u32) -> i32 { *k = 0; err(50) as i32 }
    fn SetFileSecurityW(_p: usize, _w: u32, _d: usize) -> i32 { err(50) as i32 }
    fn LsaOpenPolicy(_s: usize, _a: usize, _w: u32, h: *mut usize) -> u32 { *h = 0; 0xC000_0022 }
    fn LsaAddAccountRights(_h: usize, _s: usize, _r: usize, _n: u32) -> u32 { 0xC000_0022 }
    fn LsaClose(_h: usize) -> u32 { 0 }
    fn LsaNtStatusToWinError(_s: u32) -> u32 { 5 }
    fn GetLargePageMinimum() -> usize { 0 }
    fn Process32FirstW(_s: Handle, _e: usize) -> i32 { err(18) as i32 }
    fn Process32NextW(_s: Handle, _e: usize) -> i32 { err(18) as i32 }
    fn GetVersion() -> u32 { 10 | 19045 << 16 }
    fn GetProcessIdOfThread(_t: Handle) -> u32 { GetCurrentProcessId() }
    /// Di `winmm`, ma la vogliono anche programmi senza finestre né suoni.
    fn timeGetTime() -> u32 { GetTickCount64() as u32 }
    fn GetSystemTimes(idle: *mut u64, k: *mut u64, u: *mut u64) -> i32 { let t = GetTickCount64() * 10_000; for (p, v) in [(idle, t), (k, t), (u, 0)] { if !p.is_null() { *p = v; } } 1 }
    fn GetSystemPreferredUILanguages(f: u32, k: *mut u32, o: *mut u16, n: *mut u32) -> i32 { GetUserPreferredUILanguages(f, k, o, n) }
    fn CreateMemoryResourceNotification(_k: i32) -> Handle { CreateEventW(0, 1, 0, null()) }
    fn QueryMemoryResourceNotification(_h: Handle, o: *mut i32) -> i32 { *o = 0; 1 }
    fn GetDllDirectoryW(n: u32, o: *mut u16) -> u32 { if n > 0 { *o = 0; } 0 }
    /// Un computer da scrivania.
    fn RtlGetDeviceFamilyInfoEnum(ver: *mut u64, family: *mut u32, form: *mut u32) {
        if !ver.is_null() { *ver = 10 << 48 | 19045 << 16; }
        if !family.is_null() { *family = 3; }
        if !form.is_null() { *form = 3; }
    }
    fn GetVersionExA(o: *mut u32) -> i32 { let mut b = [0u32; 71]; b[0] = 284; GetVersionExW(b.as_mut_ptr()); copy(b.as_ptr().add(1), o.add(1), 4); *(o.add(5) as *mut u8) = 0; if *o > 148 { *o.add(37) = 0; *o.add(38) = 1 << 24; } 1 }
    fn VerSetConditionMask(m: u64, t: u32, c: u8) -> u64 { (0..8).filter(|i| t >> i & 1 != 0).fold(m | 1 << 63, |m, i| m | (c as u64 & 7) << (3 * i)) }
    fn VerifyVersionInfoW(v: *const u32, t: u32, m: u64) -> i32 {
        // Principale, minore, numero di compilazione, aggiornamento: contano in quest'ordine.
        let sp = match *v { 156 => 148, n if n > 156 => 276, _ => 0 };
        let sp = if sp > 0 { *(v as *const u8).add(sp).cast::<u16>() as u32 } else { 0 };
        for (bit, mine, want) in [(1, 10, *v.add(1)), (0, 0, *v.add(2)), (2, 19045, *v.add(3)), (5, 0, sp)] {
            if t >> bit & 1 == 0 { continue; }
            let c = m >> (3 * bit) & 7;
            let ok = match c { 1 => mine == want, 2 => mine > want, 3 => mine >= want, 4 => mine < want, 5 => mine <= want, _ => true };
            if mine != want && bit != 5 && ok { return 1; }
            if !ok { return err(1150) as i32; }
        }
        1
    }
    fn VerifyVersionInfoA(v: *const u32, t: u32, m: u64) -> i32 { VerifyVersionInfoW(v, t, m) }
    fn IsWow64Process(_h: Handle, o: *mut i32) -> i32 { *o = SMALL as i32; 1 }
    fn IsWow64Process2(_h: Handle, a: *mut u16, b: *mut u16) -> i32 { *a = if SMALL { 0x14C } else { 0 }; if !b.is_null() { *b = 0x8664; } 1 }
    fn GetProductInfo(_a: u32, _b: u32, _c: u32, _d: u32, o: *mut u32) -> i32 { *o = 0x30; 1 }
    fn GetComputerNameW(o: *mut u16, n: *mut u32) -> i32 { GetComputerNameExW(0, o, n) }
    fn GetComputerNameA(o: *mut u8, n: *mut u32) -> i32 { let (mut b, mut k) = ([0; 256], 256); GetComputerNameExW(0, b.as_mut_ptr(), &mut k); let r = narrow(&b[..k as usize]); let ok = (r.len() as u32) < *n; *n = if ok { put(&r, o, *n) } else { r.len() as u32 + 1 }; ok as i32 }
    fn GetComputerNameExA(_k: i32, o: *mut u8, n: *mut u32) -> i32 { GetComputerNameA(o, n) }
    fn GetUserNameW(o: *mut u16, n: *mut u32) -> i32 { let r: Vec<u16> = "utente".encode_utf16().collect(); let ok = (r.len() as u32) < *n; if ok { put(&r, o, *n); } *n = r.len() as u32 + 1; ok as i32 }
    fn GetUserNameA(o: *mut u8, n: *mut u32) -> i32 { let ok = 6 < *n; if ok { put(b"utente", o, *n); } *n = 7; ok as i32 }
    fn GetUserNameExW(_f: u32, _o: *mut u16, n: *mut u32) -> u8 { *n = 0; err(1332) as u8 }
    fn GetUserNameExA(_f: u32, _o: *mut u8, n: *mut u32) -> u8 { *n = 0; err(1332) as u8 }
    // Numeri a caso per chi li chiede alla vecchia maniera; chiavi e certificati di Windows non ce ne sono.
    fn CryptAcquireContextW(o: *mut usize, _c: *const u16, _p: *const u16, _t: u32, _f: u32) -> i32 { *o = 1; 1 }
    fn CryptAcquireContextA(o: *mut usize, _c: *const u8, _p: *const u8, _t: u32, _f: u32) -> i32 { *o = 1; 1 }
    fn CryptGenRandom(_h: usize, n: u32, o: *mut u8) -> i32 { SystemFunction036(o, n) as i32 }
    fn CryptReleaseContext(_h: usize, _f: u32) -> i32 { 1 }
    // Entrare in rete con l'utente di un dominio (SSPI): qui un dominio non c'è, e i programmi provano in un altro modo.
    fn AcquireCredentialsHandleW(_a: usize, _b: usize, _c: usize, _d: usize, _e: usize, _f: usize, _g: usize, _h: usize, _i: usize) -> u32 { 0x8009_030E }
    fn AcquireCredentialsHandleA(_a: usize, _b: usize, _c: usize, _d: usize, _e: usize, _f: usize, _g: usize, _h: usize, _i: usize) -> u32 { 0x8009_030E }
    fn InitializeSecurityContextW(_a: usize, _b: usize, _c: usize, _d: usize, _e: usize, _f: usize, _g: usize, _h: usize, _i: usize, _j: usize, _k: usize, _l: usize) -> u32 { 0x8009_0302 }
    fn InitializeSecurityContextA(_a: usize, _b: usize, _c: usize, _d: usize, _e: usize, _f: usize, _g: usize, _h: usize, _i: usize, _j: usize, _k: usize, _l: usize) -> u32 { 0x8009_0302 }
    fn QueryContextAttributesW(_a: usize, _b: usize, _c: usize) -> u32 { 0x8009_0301 }
    fn QueryContextAttributesA(_a: usize, _b: usize, _c: usize) -> u32 { 0x8009_0301 }
    fn MakeSignature(_a: usize, _b: usize, _c: usize, _d: usize) -> u32 { 0x8009_0301 }
    fn VerifySignature(_a: usize, _b: usize, _c: usize, _d: usize) -> u32 { 0x8009_0301 }
    fn DeleteSecurityContext(_a: usize) -> u32 { 0 }
    fn FreeCredentialsHandle(_a: usize) -> u32 { 0 }
    fn FreeContextBuffer(_a: usize) -> u32 { 0 }
    fn GetSystemPowerStatus(o: *mut u8) -> i32 { copy([1, 128, 255, 0, 255, 255, 255, 255, 255, 255, 255, 255].as_ptr(), o, 12); 1 }
    fn GetPriorityClass(_h: Handle) -> u32 { 0x20 }
    fn SetPriorityClass(_h: Handle, _c: u32) -> i32 { 1 }
    fn SetProcessWorkingSetSize(_h: Handle, _a: usize, _b: usize) -> i32 { 1 }
    fn SetProcessShutdownParameters(_a: u32, _b: u32) -> i32 { 1 }
    fn SetThreadExecutionState(_f: u32) -> u32 { 0x8000_0000 }
    fn SetThreadAffinityMask(_h: Handle, _m: usize) -> usize { 1 }
    fn SetThreadIdealProcessor(_h: Handle, _n: u32) -> u32 { 0 }
    fn SetProcessDEPPolicy(_f: u32) -> i32 { 1 }
    fn SetSearchPathMode(_f: u32) -> i32 { 1 }
    fn SetDllDirectoryA(p: *const u8) -> i32 { SetDllDirectoryW(w(p).p()) }
    fn GetModuleHandleExA(f: u32, p: *const u8, o: *mut usize) -> i32 { if f & 4 != 0 { GetModuleHandleExW(f, p as _, o) } else { GetModuleHandleExW(f, w(p).p(), o) } }
    fn RemoveDllDirectory(_c: usize) -> i32 { 1 }
    fn SetDefaultDllDirectories(_f: u32) -> i32 { 1 }
    fn DisableThreadLibraryCalls(_m: usize) -> i32 { 1 }
    fn RegisterApplicationRestart(_p: usize, _f: u32) -> i32 { 0 }
    // Porte seriali: ancora no, e i programmi lo sanno chiedere.
    fn GetCommState(_h: Handle, _d: usize) -> i32 { err(6) as i32 }
    fn SetCommState(_h: Handle, _d: usize) -> i32 { err(6) as i32 }
    fn SetCommTimeouts(_h: Handle, _d: usize) -> i32 { err(6) as i32 }
    fn SetCommBreak(_h: Handle) -> i32 { err(6) as i32 }
    fn ClearCommBreak(_h: Handle) -> i32 { err(6) as i32 }
    fn OpenFileMappingW(_a: u32, _i: i32, n: *const u16) -> Handle { HaikuOpen(1, n) }
    fn OpenFileMappingA(_a: u32, _i: i32, n: *const u8) -> Handle { HaikuOpen(1, w(n).p()) }
    fn OpenEventW(_a: u32, _i: i32, n: *const u16) -> Handle { HaikuOpen(0, n) }
    fn OpenEventA(_a: u32, _i: i32, n: *const u8) -> Handle { HaikuOpen(0, w(n).p()) }
    fn OpenMutexW(_a: u32, _i: i32, n: *const u16) -> Handle { HaikuOpen(0, n) }
    fn OpenMutexA(_a: u32, _i: i32, n: *const u8) -> Handle { HaikuOpen(0, w(n).p()) }
    fn OpenSemaphoreW(_a: u32, _i: i32, n: *const u16) -> Handle { HaikuOpen(0, n) }
    fn OpenSemaphoreA(_a: u32, _i: i32, n: *const u8) -> Handle { HaikuOpen(0, w(n).p()) }
    fn CreateEventA(s: usize, manual: i32, on: i32, n: *const u8) -> Handle { CreateEventW(s, manual, on, w(n).p()) }
    fn CreateEventExW(s: usize, n: *const u16, f: u32, _a: u32) -> Handle { CreateEventW(s, (f & 1) as i32, (f >> 1 & 1) as i32, n) }
    fn CreateEventExA(s: usize, n: *const u8, f: u32, _a: u32) -> Handle { CreateEventW(s, (f & 1) as i32, (f >> 1 & 1) as i32, w(n).p()) }
    fn CreateMutexA(s: usize, mine: i32, n: *const u8) -> Handle { CreateMutexW(s, mine, w(n).p()) }
    fn CreateMutexExW(s: usize, n: *const u16, f: u32, _a: u32) -> Handle { CreateMutexW(s, (f & 1) as i32, n) }
    fn CreateMutexExA(s: usize, n: *const u8, f: u32, _a: u32) -> Handle { CreateMutexW(s, (f & 1) as i32, w(n).p()) }
    fn CreateSemaphoreA(s: usize, n: i32, max: i32, name: *const u8) -> Handle { CreateSemaphoreW(s, n, max, w(name).p()) }
    fn CreateSemaphoreExW(s: usize, n: i32, max: i32, name: *const u16, _f: u32, _a: u32) -> Handle { CreateSemaphoreW(s, n, max, name) }
    fn CreateSemaphoreExA(s: usize, n: i32, max: i32, name: *const u8, _f: u32, _a: u32) -> Handle { CreateSemaphoreW(s, n, max, w(name).p()) }
    fn CreateFileMappingA(h: Handle, s: usize, p: u32, hi: u32, lo: u32, n: *const u8) -> Handle { CreateFileMappingW(h, s, p, hi, lo, w(n).p()) }
    /// Nato, morto, tempo nel sistema e nel programma (da noi tutto il tempo passato), in decimi di microsecondo.
    fn GetProcessTimes(_h: Handle, born: *mut u64, end: *mut u64, k: *mut u64, u: *mut u64) -> i32 {
        let mut now = 0;
        GetSystemTimeAsFileTime(&mut now);
        let first = *(*&raw mut BORN).get_or_insert(now);
        (*born, *end, *k, *u) = (first, 0, 0, now - first.min(now));
        1
    }
    fn GetThreadTimes(h: Handle, born: *mut u64, end: *mut u64, k: *mut u64, u: *mut u64) -> i32 { GetProcessTimes(h, born, end, k, u) }
    fn Beep(_f: u32, _ms: u32) -> i32 { 1 }
    fn AllocConsole() -> i32 { 0 }
    fn FreeConsole() -> i32 { 1 }
    fn AttachConsole(_p: u32) -> i32 { err(6) as i32 }
    fn GetConsoleWindow() -> usize { 0 }
    fn InitializeConditionVariable(c: *mut usize) { *c = 0; }
    fn SleepConditionVariableCS(c: *const AtomicU32, s: usize, ms: u32) -> i32 { let v = (*c).load(Ordering::SeqCst); LeaveCriticalSection(s); let r = WaitOnAddress(c, &v, 4, ms); let e = GetLastError(); EnterCriticalSection(s); if r == 0 { SetLastError(e); } r }
    fn SleepConditionVariableSRW(c: *const AtomicU32, s: usize, ms: u32, f: u32) -> i32 {
        let v = (*c).load(Ordering::SeqCst);
        if f & 1 != 0 { ReleaseSRWLockShared(s) } else { ReleaseSRWLockExclusive(s) }
        let r = WaitOnAddress(c, &v, 4, ms);
        let e = GetLastError();
        if f & 1 != 0 { AcquireSRWLockShared(s) } else { AcquireSRWLockExclusive(s) }
        if r == 0 { SetLastError(e); }
        r
    }
    fn WakeConditionVariable(c: *const AtomicU32) { (*c).fetch_add(1, Ordering::SeqCst); WakeByAddressSingle(c) }
    fn WakeAllConditionVariable(c: *const AtomicU32) { (*c).fetch_add(1, Ordering::SeqCst); WakeByAddressAll(c) }
    fn InitOnceExecuteOnce(o: usize, f: unsafe extern "system" fn(usize, usize, *mut usize) -> i32, x: usize, ctx: *mut usize) -> i32 {
        let (mut wait, mut c) = (0, 0);
        if InitOnceBeginInitialize(o, 0, &mut wait, &mut c) == 0 { return 0; }
        if wait != 0 {
            let ok = f(o, x, &mut c);
            InitOnceComplete(o, if ok != 0 { 0 } else { 4 }, c);
            if ok == 0 { return 0; }
        }
        if !ctx.is_null() { *ctx = c; }
        1
    }
    fn CreateThreadpoolWork(f: unsafe extern "system" fn(*mut Work, usize, *mut Work), x: usize, _env: usize) -> *mut Work { Box::into_raw(Box::new(Work { f, x, left: AtomicU32::new(0), refs: AtomicU32::new(1) })) }
    fn SubmitThreadpoolWork(w: *mut Work) {
        (*w).left.fetch_add(1, Ordering::SeqCst);
        (*w).refs.fetch_add(1, Ordering::SeqCst);
        if QueueUserWorkItem(work as usize, w as usize, 0) == 0 { work(w); }
    }
    fn WaitForThreadpoolWorkCallbacks(w: *mut Work, _drop: i32) { loop { match (*w).left.load(Ordering::SeqCst) { 0 => return, n => WaitOnAddress(&(*w).left, &n, 4, !0) }; } }
    fn CloseThreadpoolWork(w: *mut Work) { if (*w).refs.fetch_sub(1, Ordering::SeqCst) == 1 { drop(Box::from_raw(w)); } }
    fn TrySubmitThreadpoolCallback(f: unsafe extern "system" fn(*mut Work, usize, *mut Work), x: usize, env: usize) -> i32 { let w = CreateThreadpoolWork(f, x, env); SubmitThreadpoolWork(w); CloseThreadpoolWork(w); 1 }
    // `TP_TIMER` e `TP_WAIT`: gli stessi orologi e le stesse attese di sopra, che chiamano a modo loro.
    fn CreateThreadpoolTimer(f: Tocca, x: usize, _env: usize) -> *mut Ora {
        let o = Box::into_raw(Box::new(Ora { f, x, a: null_mut(), prima: null_mut() }));
        CreateTimerQueueTimer(&mut (*o).a, 0, tocca as *const () as usize, o as usize, !0, 0, 0);
        o
    }
    fn SetThreadpoolTimer(o: *mut Ora, when: *const i64, each: u32, _w: u32) { ChangeTimerQueueTimer(0, (*o).a, fra(when), each); }
    fn CloseThreadpoolTimer(o: *mut Ora) { chiudi(o); }
    fn WaitForThreadpoolTimerCallbacks(_o: *mut Ora, _drop: i32) {}
    fn CreateThreadpoolWait(f: Tocca, x: usize, _env: usize) -> *mut Ora { Box::into_raw(Box::new(Ora { f, x, a: null_mut(), prima: null_mut() })) }
    fn SetThreadpoolWait(o: *mut Ora, h: Handle, when: *const i64) {
        basta(o);
        if h != 0 { RegisterWaitForSingleObject(&mut (*o).a, h, tocca as *const () as usize, o as usize, fra(when), 8); }
    }
    fn CloseThreadpoolWait(o: *mut Ora) { chiudi(o); }
    fn WaitForThreadpoolWaitCallbacks(o: *mut Ora, via: i32) { aspetta_tutte(o, via); }
    fn QueueUserWorkItem(f: usize, x: usize, _fl: u32) -> i32 { let h = CreateThread(0, 0, f, x, 0, null_mut()); (h != 0 && CloseHandle(h) != 0) as i32 }
    // Liste legate dei thread: la testa è un puntatore e un contatore, sotto una serratura sola.
    fn InterlockedPushEntrySList(h: *mut [usize; 2], e: *mut usize) -> usize { LISTS.take(); let old = (*h)[0]; *e = old; *h = [e as usize, (*h)[1] + 1]; LISTS.leave(); old }
    fn InterlockedPopEntrySList(h: *mut [usize; 2]) -> usize { LISTS.take(); let e = (*h)[0]; if e != 0 { *h = [*(e as *const usize), (*h)[1] - 1]; } LISTS.leave(); e }
    fn InterlockedFlushSList(h: *mut [usize; 2]) -> usize { LISTS.take(); let e = (*h)[0]; *h = [0; 2]; LISTS.leave(); e }
    fn QueryDepthSList(h: *const [usize; 2]) -> u16 { (*h)[1] as u16 }
}
static mut LISTS: Lock = Lock::new();
unsafe fn expand(s: &[u16]) -> Vec<u16> {
    let (mut o, mut i) = (Vec::new(), 0);
    while i < s.len() {
        let end = if s[i] == 37 { s[i + 1..].iter().position(|c| *c == 37) } else { None };
        if let Some(n) = end {
            let k: Vec<u16> = s[i + 1..i + 1 + n].iter().copied().chain([0]).collect();
            let mut b = vec![0; 32768];
            let r = GetEnvironmentVariableW(k.as_ptr(), b.as_mut_ptr(), 32768) as usize;
            if r > 0 {
                o.extend_from_slice(&b[..r]);
                i += n + 2;
                continue;
            }
        }
        o.push(s[i]);
        i += 1;
    }
    o
}

// ---- Parole numerate (atomi) ----
static mut ATOMS: Vec<Vec<u16>> = Vec::new();
unsafe fn atom(p: *const u16, add: bool) -> u16 {
    if (p as usize) < 0x1_0000 { return p as usize as u16; }
    let n = String::from_utf16_lossy(units(p)).to_lowercase();
    LISTS.take();
    let i = ATOMS.iter().position(|a| String::from_utf16_lossy(a).to_lowercase() == n).or_else(|| (add && ATOMS.len() < 0x3000).then(|| { ATOMS.push(units(p).to_vec()); ATOMS.len() - 1 }));
    LISTS.leave();
    i.map_or_else(|| err(2) as u16, |i| 0xC000 + i as u16)
}
unsafe fn atom_name(a: u16) -> Vec<u16> {
    if a < 0xC000 { format!("#{a}").encode_utf16().collect() } else { ATOMS.get(a as usize - 0xC000).cloned().unwrap_or_default() }
}
k! {
    fn GlobalAddAtomW(p: *const u16) -> u16 { atom(p, true) }
    fn GlobalAddAtomA(p: *const u8) -> u16 { let mut k = Wide(Vec::new()); atom(id(p, &mut k), true) }
    fn GlobalFindAtomW(p: *const u16) -> u16 { atom(p, false) }
    fn GlobalFindAtomA(p: *const u8) -> u16 { let mut k = Wide(Vec::new()); atom(id(p, &mut k), false) }
    fn GlobalDeleteAtom(_a: u16) -> u16 { 0 }
    fn GlobalGetAtomNameW(a: u16, o: *mut u16, n: i32) -> u32 { cut(&atom_name(a), o, n.max(0) as usize) }
    fn GlobalGetAtomNameA(a: u16, o: *mut u8, n: i32) -> u32 { cut(&narrow(&atom_name(a)), o, n.max(0) as usize) }
    fn AddAtomW(p: *const u16) -> u16 { atom(p, true) }
    fn AddAtomA(p: *const u8) -> u16 { GlobalAddAtomA(p) }
    fn FindAtomW(p: *const u16) -> u16 { atom(p, false) }
    fn FindAtomA(p: *const u8) -> u16 { GlobalFindAtomA(p) }
    fn DeleteAtom(_a: u16) -> u16 { 0 }
    fn GetAtomNameW(a: u16, o: *mut u16, n: i32) -> u32 { GlobalGetAtomNameW(a, o, n) }
    fn GetAtomNameA(a: u16, o: *mut u8, n: i32) -> u32 { GlobalGetAtomNameA(a, o, n) }
}

// ---- File `.ini` ----
/// Il file intero, come testo; senza percorso sta nella cartella di Windows.
unsafe fn ini(p: *const u16) -> (Vec<u16>, String) {
    let n = if p.is_null() { "win.ini".into() } else { String::from_utf16_lossy(units(p)) };
    let path = wide(if n.contains(['\\', '/']) { n } else { format!("C:\\Windows\\{n}") }.as_bytes());
    let h = CreateFileW(path.as_ptr(), 0x8000_0000, 7, 0, 3, 0, 0);
    let (mut b, mut d, mut k) = (Vec::new(), [0; 4096], 0);
    while h != BAD && ReadFile(h, d.as_mut_ptr(), 4096, &mut k, 0) != 0 && k > 0 { b.extend_from_slice(&d[..k as usize]); }
    if h != BAD { CloseHandle(h); }
    let t = if b.starts_with(&[0xFF, 0xFE]) { String::from_utf16_lossy(&b[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()) } else { testo(b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&b)) };
    (path, t)
}
/// Il nome fra parentesi quadre, se la riga apre una parte.
fn part(l: &str) -> Option<&str> {
    l.trim().strip_prefix('[')?.split(']').next()
}
fn pair(l: &str) -> Option<(&str, &str)> {
    let l = l.trim();
    if l.starts_with(';') { None } else { l.split_once('=').map(|(k, v)| (k.trim_end(), v.trim_start())) }
}
fn eq(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.trim().to_lowercase()
}
fn lines<'a>(t: &'a str, s: &'a str) -> impl Iterator<Item = &'a str> {
    t.lines().skip_while(move |l| !part(l).is_some_and(|p| eq(p, s))).skip(1).take_while(|l| part(l).is_none())
}
pub unsafe fn opt(p: *const u16) -> Option<String> {
    (!p.is_null()).then(|| String::from_utf16_lossy(units(p)))
}
/// Quello che chiede `GetPrivateProfileString`: il valore, o i nomi divisi da zeri (vero).
unsafe fn ask(s: Option<String>, k: Option<String>, def: Option<String>, file: *const u16) -> (String, bool) {
    let (_, t) = ini(file);
    let list = |v: Vec<&str>| (v.into_iter().flat_map(|x| [x, "\0"]).collect::<String>(), true);
    let Some(s) = s else { return list(t.lines().filter_map(part).collect()) };
    let Some(k) = k else { return list(lines(&t, &s).filter_map(|l| Some(pair(l)?.0)).collect()) };
    let v = lines(&t, &s).filter_map(pair).find(|p| eq(p.0, &k)).map(|p| p.1);
    let v = v.map(|v| match v.as_bytes() { [a @ (b'"' | b'\''), .., b] if a == b => &v[1..v.len() - 1], _ => v });
    (v.map(String::from).or(def.map(|d| d.trim_end().into())).unwrap_or_default(), false)
}
unsafe fn answer<T: Copy + Default>(r: Vec<T>, many: bool, o: *mut T, n: u32) -> u32 {
    let k = cut(&r, o, n as usize);
    if many && n >= 2 {
        // Una lista finisce con due zeri; se è tagliata lo dice con n - 2.
        let k = k.min(n - 2);
        *o.add(k as usize) = T::default();
        *o.add(k as usize + 1) = T::default();
        return k;
    }
    k
}
unsafe fn profile(s: Option<String>, k: Option<String>, v: Option<String>, file: *const u16) -> i32 {
    let Some(s) = s else { return 1 };
    let (path, t) = ini(file);
    let mut out: Vec<String> = Vec::new();
    let (mut here, mut done) = (false, v.is_none());
    let line = |v: &str| format!("{}={v}", k.as_deref().unwrap_or("").trim());
    for l in t.lines() {
        if let Some(p) = part(l) {
            if here && !done {
                // In fondo alla parte, prima delle righe vuote.
                let at = out.iter().rposition(|l| !l.trim().is_empty()).map_or(0, |i| i + 1);
                out.insert(at, line(v.as_deref().unwrap_or("")));
                done = true;
            }
            here = eq(p, &s);
        }
        if here && k.is_none() { continue; }
        if here && part(l).is_none() && k.as_deref().is_some_and(|k| pair(l).is_some_and(|p| eq(p.0, k))) {
            if let (Some(v), false) = (&v, done) { out.push(line(v)); }
            done = true;
            continue;
        }
        out.push(l.into());
    }
    if !done && k.is_some() {
        if !here { out.push(format!("[{}]", s.trim())); }
        out.push(line(v.as_deref().unwrap_or("")));
    }
    let b = out.iter().flat_map(|l| [l, "\r\n"]).collect::<String>();
    let h = CreateFileW(path.as_ptr(), 0x4000_0000, 0, 0, 2, 0, 0);
    if h == BAD { return 0; }
    let mut n = 0;
    let r = WriteFile(h, b.as_ptr(), b.len() as u32, &mut n, 0);
    CloseHandle(h);
    r
}
k! {
    fn GetPrivateProfileStringW(s: *const u16, k: *const u16, d: *const u16, o: *mut u16, n: u32, f: *const u16) -> u32 { let (r, many) = ask(opt(s), opt(k), opt(d), f); answer(r.encode_utf16().collect(), many, o, n) }
    fn GetPrivateProfileStringA(s: *const u8, k: *const u8, d: *const u8, o: *mut u8, n: u32, f: *const u8) -> u32 { let (r, many) = ask(opt(w(s).p()), opt(w(k).p()), opt(w(d).p()), w(f).p()); answer(r.into_bytes(), many, o, n) }
    fn GetPrivateProfileIntW(s: *const u16, k: *const u16, d: i32, f: *const u16) -> u32 {
        let (r, _) = ask(opt(s), Some(opt(k).unwrap_or_default()), None, f);
        let r = r.trim();
        if r.is_empty() { return d as u32; }
        if let Some(h) = r.strip_prefix("0x") { return u32::from_str_radix(h, 16).unwrap_or(0); }
        let n = r.char_indices().take_while(|(i, c)| c.is_ascii_digit() || *i == 0 && *c == '-').count();
        r[..n].parse::<i64>().unwrap_or(0) as u32
    }
    fn GetPrivateProfileIntA(s: *const u8, k: *const u8, d: i32, f: *const u8) -> u32 { GetPrivateProfileIntW(w(s).p(), w(k).p(), d, w(f).p()) }
    fn GetPrivateProfileSectionNamesW(o: *mut u16, n: u32, f: *const u16) -> u32 { GetPrivateProfileStringW(null(), null(), null(), o, n, f) }
    fn GetPrivateProfileSectionNamesA(o: *mut u8, n: u32, f: *const u8) -> u32 { GetPrivateProfileStringA(null(), null(), null(), o, n, f) }
    fn GetPrivateProfileSectionW(s: *const u16, o: *mut u16, n: u32, f: *const u16) -> u32 { let (_, t) = ini(f); let s = opt(s).unwrap_or_default(); answer(lines(&t, &s).filter(|l| pair(l).is_some()).flat_map(|l| [l.trim(), "\0"]).collect::<String>().encode_utf16().collect(), true, o, n) }
    fn GetPrivateProfileSectionA(s: *const u8, o: *mut u8, n: u32, f: *const u8) -> u32 { let (_, t) = ini(w(f).p()); let s = String::from_utf8_lossy(bytes(s)); answer(lines(&t, &s).filter(|l| pair(l).is_some()).flat_map(|l| [l.trim(), "\0"]).collect::<String>().into_bytes(), true, o, n) }
    fn WritePrivateProfileStringW(s: *const u16, k: *const u16, v: *const u16, f: *const u16) -> i32 { profile(opt(s), opt(k), opt(v), f) }
    fn WritePrivateProfileStringA(s: *const u8, k: *const u8, v: *const u8, f: *const u8) -> i32 { profile(opt(w(s).p()), opt(w(k).p()), opt(w(v).p()), w(f).p()) }
    fn GetProfileStringW(s: *const u16, k: *const u16, d: *const u16, o: *mut u16, n: u32) -> u32 { GetPrivateProfileStringW(s, k, d, o, n, null()) }
    fn GetProfileStringA(s: *const u8, k: *const u8, d: *const u8, o: *mut u8, n: u32) -> u32 { GetPrivateProfileStringA(s, k, d, o, n, null()) }
    fn GetProfileIntW(s: *const u16, k: *const u16, d: i32) -> u32 { GetPrivateProfileIntW(s, k, d, null()) }
    fn GetProfileIntA(s: *const u8, k: *const u8, d: i32) -> u32 { GetPrivateProfileIntA(s, k, d, null()) }
    fn WriteProfileStringW(s: *const u16, k: *const u16, v: *const u16) -> i32 { WritePrivateProfileStringW(s, k, v, null()) }
    fn WriteProfileStringA(s: *const u8, k: *const u8, v: *const u8) -> i32 { WritePrivateProfileStringA(s, k, v, null()) }
}
