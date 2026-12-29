//! Le funzioni di sistema che chiedono i programmi dell'epoca di Windows XP, e più di tutti i loro programmi di installazione.
use crate::k32::*;
use crate::*;
use alloc::{format, vec};
use core::ptr::{copy_nonoverlapping as copy, null, null_mut};

#[link(name = "kernel32")]
extern "system" {
    fn SetEvent(h: Handle) -> i32;
    fn ResetEvent(h: Handle) -> i32;
    #[allow(clashing_extern_declarations)]
    fn CreateEventW(s: usize, manual: i32, on: i32, n: *const u16) -> Handle;
    fn GetWindowsDirectoryW(o: *mut u16, n: u32) -> u32;
    fn ReleaseMutex(h: Handle) -> i32;
    fn ReleaseSemaphore(h: Handle, n: i32, o: *mut i32) -> i32;
    #[allow(clashing_extern_declarations)]
    fn CreateHardLinkW(a: *const u16, b: *const u16, s: usize) -> i32;
    #[allow(clashing_extern_declarations)]
    fn GetFinalPathNameByHandleW(h: Handle, o: *mut u16, n: u32, how: u32) -> u32;
    #[allow(clashing_extern_declarations)]
    fn GetVolumePathNameW(p: *const u16, o: *mut u16, n: u32) -> i32;
    #[allow(clashing_extern_declarations)]
    fn GetVolumeNameForVolumeMountPointW(p: *const u16, o: *mut u16, n: u32) -> i32;
    #[allow(clashing_extern_declarations)]
    fn QueryDosDeviceW(p: *const u16, o: *mut u16, n: u32) -> u32;
    fn GetTickCount() -> u32;
}

/// Il testo stretto, con lo zero, e quanto è lungo contando lo zero: 0 e l'errore 122 se non ci sta, la misura se `n` è zero.
unsafe fn narrow_to(b: &[u16], k: i32, o: *mut u8, n: i32) -> i32 {
    if k <= 0 { 0 } else { give_to_a(String::from_utf16_lossy(&b[..k as usize - 1]), o, n) }
}
/// Le stringhe una dopo l'altra, finite da una vuota.
unsafe fn strings(mut p: *const u16) -> Vec<String> {
    let mut v = Vec::new();
    while !p.is_null() && *p != 0 {
        v.push(String::from_utf16_lossy(units(p)));
        p = p.add(string::wcslen(p) + 1);
    }
    v
}
unsafe fn strings_a(mut p: *const u8) -> Vec<u16> {
    let mut v = Vec::new();
    while !p.is_null() && *p != 0 {
        v.extend(wide(bytes(p)));
        p = p.add(string::strlen(p) + 1);
    }
    v.push(0);
    v
}
/// Una parte intera di un file `.ini`: via quella di prima, dentro le righe nuove.
unsafe fn whole(s: *const u16, lines: Vec<String>, f: *const u16) -> i32 {
    WritePrivateProfileStringW(s, null(), null(), f);
    let mut ok = 1;
    for l in lines {
        let (k, v) = l.split_once('=').unwrap_or((&l, ""));
        ok &= WritePrivateProfileStringW(s, wide(k.as_bytes()).as_ptr(), wide(v.as_bytes()).as_ptr(), f);
    }
    ok
}
/// Un pezzo di memoria scritto in un file `.ini` in esadecimale, con la somma in fondo.
unsafe fn hex(p: *const u8, n: u32) -> String {
    let b = if p.is_null() { &[] } else { core::slice::from_raw_parts(p, n as usize) };
    let sum = b.iter().fold(0u8, |a, x| a.wrapping_add(*x));
    b.iter().chain([&sum]).map(|x| format!("{x:02X}")).collect()
}
unsafe fn unhex(s: &[u16], p: *mut u8, n: u32) -> i32 {
    let v: Vec<u8> = s.chunks_exact(2).filter_map(|c| u8::from_str_radix(&String::from_utf16_lossy(c), 16).ok()).collect();
    if v.len() != n as usize + 1 || v[..n as usize].iter().fold(0u8, |a, x| a.wrapping_add(*x)) != v[n as usize] { return err(24) as i32; }
    copy(v.as_ptr(), p, n as usize);
    1
}
/// Il calendario ha le stesse parole delle impostazioni della lingua, con altri numeri.
unsafe fn calendar(l: u32, k: u32) -> Option<String> {
    let t = match k & 0xFFFF {
        1 => return Some("1".into()),
        2 => return Some("Gregoriano".into()),
        4 => return Some("d.C.".into()),
        5 => 0x1F,
        6 => 0x20,
        d @ 7..=13 => 0x2A + d - 7,
        d @ 14..=20 => 0x31 + d - 14,
        m @ 21..=32 => 0x38 + m - 21,
        m @ 34..=45 => 0x44 + m - 34,
        47 => 0x1006,
        48 => return Some("2049".into()),
        _ => return None,
    };
    let mut b = [0; 128];
    let k = GetLocaleInfoW(l, t, b.as_mut_ptr(), 128);
    (k > 0).then(|| String::from_utf16_lossy(&b[..k as usize - 1]))
}
/// Chiama il programma con ognuna delle scritture della data (o dell'ora): la breve, la lunga, mese e anno.
macro_rules! formats {
    ($($w:ident $a:ident $t:ident ($($e:ident),*);)*) => { k! { $(
        fn $w(f: unsafe extern "system" fn(*const u16 $(, $e)*) -> i32, l: u32, k: u32) -> i32 { let mut b = [0; 128]; if GetLocaleInfoW(l, $t(k), b.as_mut_ptr(), 128) > 0 { f(b.as_ptr() $(, 1 as $e)*); } 1 }
        fn $a(f: unsafe extern "system" fn(*const u8 $(, $e)*) -> i32, l: u32, k: u32) -> i32 { let mut b = [0; 128]; if GetLocaleInfoA(l, $t(k), b.as_mut_ptr(), 128) > 0 { f(b.as_ptr() $(, 1 as $e)*); } 1 }
    )* } };
}
fn date(k: u32) -> u32 { if k & 2 != 0 { 0x20 } else if k & 8 != 0 { 0x1006 } else { 0x1F } }
fn time(k: u32) -> u32 { if k & 2 != 0 { 0x79 } else { 0x1003 } }
formats! { EnumDateFormatsW EnumDateFormatsA date (); EnumDateFormatsExW EnumDateFormatsExA date (u32); EnumTimeFormatsW EnumTimeFormatsA time (); }

/// La lingua di una scheda di versione, per esteso.
fn tongue(l: u32) -> &'static str {
    match l & 0x3FF {
        0 => "Indipendente dalla lingua",
        4 => "Cinese",
        7 => "Tedesco (Germania)",
        9 => if l >> 10 == 2 { "Inglese (Regno Unito)" } else { "Inglese (Stati Uniti)" },
        10 => "Spagnolo (Spagna)",
        12 => "Francese (Francia)",
        16 => "Italiano (Italia)",
        17 => "Giapponese",
        22 => "Portoghese",
        25 => "Russo",
        _ => "Lingua sconosciuta",
    }
}
/// La versione scritta in un file, se ce l'ha.
unsafe fn version(p: &str) -> Option<u64> {
    let w = wide(p.as_bytes());
    let mut z = 0;
    let n = ver::GetFileVersionInfoSizeW(w.as_ptr(), &mut z);
    if n == 0 { return None; }
    let mut b = vec![0u8; n as usize];
    let (mut at, mut k) = (null(), 0);
    if ver::GetFileVersionInfoW(w.as_ptr(), 0, n, b.as_mut_ptr()) == 0 || ver::VerQueryValueW(b.as_ptr(), [92, 0].as_ptr(), &mut at, &mut k) == 0 { return None; }
    Some((*(at.add(8) as *const u32) as u64) << 32 | *(at.add(12) as *const u32) as u64)
}
unsafe fn join(d: *const u16, f: &str) -> String {
    let d = opt(d).unwrap_or_default();
    if d.is_empty() { f.into() } else { format!("{}\\{f}", d.trim_end_matches('\\')) }
}
unsafe fn exists(p: &str) -> bool { GetFileAttributesW(wide(p.as_bytes()).as_ptr()) != u32::MAX }
unsafe fn put_w(s: &str, o: *mut u16, n: *mut u32) -> u32 {
    let v: Vec<u16> = s.encode_utf16().collect();
    let k = v.len() as u32 + 1;
    let fits = !n.is_null() && *n >= k && !o.is_null();
    if fits { copy(v.as_ptr(), o, v.len()); *o.add(v.len()) = 0; }
    if !n.is_null() { *n = k; }
    if fits { 0 } else { 4 }
}

/// Le vecchie scatole di `lz32.dll` (`setup.ex_`): si aprono spacchettate per intero.
struct Box32 { data: Vec<u8>, at: usize }
/// Le scatole aperte e i timer accesi, uno alla volta.
struct Tutti { lock: Lock, boxes: Vec<Option<Box32>>, alarms: Vec<(Handle, usize)> }
static mut TUTTI: Tutti = Tutti { lock: Lock::new(), boxes: Vec::new(), alarms: Vec::new() };
unsafe fn with<R>(f: impl FnOnce(&mut Tutti) -> R) -> R {
    let t = &mut *(&raw mut TUTTI);
    t.lock.take();
    let r = f(t);
    (*(&raw mut TUTTI)).lock.leave();
    r
}
const SCATOLA: usize = 0x4000_0000;
fn szdd(b: &[u8]) -> Option<Vec<u8>> {
    if b.get(..8)? != b"SZDD\x88\xF0\x27\x33" { return None; }
    let n = u32::from_le_bytes(b.get(10..14)?.try_into().ok()?) as usize;
    let (mut ring, mut to, mut i, mut o) = ([32u8; 4096], 4096 - 16, 14, Vec::new());
    while o.len() < n && i < b.len() {
        let how = b[i];
        i += 1;
        for bit in 0..8 {
            if how >> bit & 1 != 0 {
                let Some(&c) = b.get(i) else { return Some(o) };
                (ring[to], to, i) = (c, (to + 1) & 4095, i + 1);
                o.push(c);
            } else {
                let Some(&[lo, hi]) = b.get(i..i + 2) else { return Some(o) };
                i += 2;
                let from = lo as usize | (hi as usize & 0xF0) << 4;
                for k in 0..(hi as usize & 15) + 3 {
                    let c = ring[(from + k) & 4095];
                    (ring[to], to) = (c, (to + 1) & 4095);
                    o.push(c);
                }
            }
        }
    }
    o.truncate(n);
    Some(o)
}
unsafe fn read_all(h: Handle) -> Vec<u8> {
    let (mut b, mut d, mut k) = (Vec::new(), vec![0u8; 65536], 0);
    while ReadFile(h, d.as_mut_ptr(), 65536, &mut k, 0) != 0 && k > 0 { b.extend_from_slice(&d[..k as usize]); }
    b
}

/// `struct OFSTRUCT`.
#[repr(C)]
pub struct Of { size: u8, fixed: u8, err: u16, res: [u16; 2], path: [u8; 128] }
/// Chi aspetta un'ora aspetta un evento, e un timer lo accende.
unsafe extern "system" fn ring(h: Handle, _late: u8) { SetEvent(h); }

k! {
    // ---- Programmi e file ----
    fn WinExec(cmd: *const u8, show: u32) -> u32 {
        const BIG: bool = size_of::<usize>() == 8;
        let (mut si, mut pi) = ([0u32; 26], [0usize; 4]);
        si[0] = if BIG { 104 } else { 68 };
        si[if BIG { 15 } else { 11 }] = 1;
        si[if BIG { 16 } else { 12 }] = show & 0xFFFF;
        if spawn::CreateProcessA(null(), cmd, 0, 0, 0, 0, null(), null(), si.as_ptr().cast(), pi.as_mut_ptr().cast()) == 0 { return 2; }
        CloseHandle(pi[0] as Handle);
        CloseHandle(pi[1] as Handle);
        33
    }
    fn LoadModule(cmd: *const u8, _p: usize) -> u32 { WinExec(cmd, 1) }
    fn OpenFile(name: *const u8, o: *mut Of, how: u32) -> i32 {
        let o = &mut *o;
        if how & 0x8000 == 0 { o.path = [0; 128]; GetFullPathNameA(name, 128, o.path.as_mut_ptr(), null_mut()); }
        (o.size, o.fixed) = (136, 1);
        let p = o.path.as_ptr();
        if how & 0x100 != 0 { return 0; }
        if how & 0x200 != 0 { return DeleteFileA(p) - 1; }
        let h = CreateFileA(p, [0x8000_0000, 0x4000_0000, 0xC000_0000][(how as usize & 3) % 3], 7, 0, if how & 0x1000 != 0 { 2 } else { 3 }, 0, 0);
        o.err = if h == BAD { GetLastError() as u16 } else { 0 };
        if how & 0x4000 != 0 && h != BAD { CloseHandle(h); return 1; }
        h as i32
    }
    fn _hread(h: i32, b: *mut u8, n: i32) -> i32 { _lread(h, b, n as u32) as i32 }
    fn _hwrite(h: i32, b: *const u8, n: i32) -> i32 { _lwrite(h, b, n as u32) as i32 }
    fn SetHandleCount(n: u32) -> u32 { n }
    fn CreateDirectoryExW(_from: *const u16, p: *const u16, s: usize) -> i32 { CreateDirectoryW(p, s) }
    fn CreateDirectoryExA(_from: *const u8, p: *const u8, s: usize) -> i32 { CreateDirectoryW(w(p).p(), s) }
    fn CopyFileExA(a: *const u8, b: *const u8, f: usize, d: usize, c: usize, how: u32) -> i32 { CopyFileExW(w(a).p(), w(b).p(), f, d, c, how) }
    fn CreateHardLinkA(a: *const u8, b: *const u8, s: usize) -> i32 { CreateHardLinkW(w(a).p(), w(b).p(), s) }
    fn ReplaceFileA(a: *const u8, b: *const u8, keep: *const u8, f: u32, x: usize, y: usize) -> i32 { ReplaceFileW(w(a).p(), w(b).p(), w(keep).p(), f, x, y) }
    fn MoveFileWithProgressA(a: *const u8, b: *const u8, _f: usize, _d: usize, how: u32) -> i32 { MoveFileExW(w(a).p(), w(b).p(), how) }
    fn GetFinalPathNameByHandleA(h: Handle, o: *mut u8, n: u32, how: u32) -> u32 { via(o, n, |o, n| GetFinalPathNameByHandleW(h, o, n, how)) }
    fn GetSystemWindowsDirectoryA(o: *mut u8, n: u32) -> u32 { via(o, n, |o, n| GetWindowsDirectoryW(o, n)) }
    fn GetVolumePathNameA(p: *const u8, o: *mut u8, n: u32) -> i32 { let p = w(p); let mut b = [0; 300]; (GetVolumePathNameW(p.p(), b.as_mut_ptr(), 300) != 0 && give_to_a(String::from_utf16_lossy(units(b.as_ptr())), o, n as i32) > 0) as i32 }
    fn GetVolumeNameForVolumeMountPointA(p: *const u8, o: *mut u8, n: u32) -> i32 { let p = w(p); let mut b = [0; 64]; (GetVolumeNameForVolumeMountPointW(p.p(), b.as_mut_ptr(), 64) != 0 && give_to_a(String::from_utf16_lossy(units(b.as_ptr())), o, n as i32) > 0) as i32 }
    fn QueryDosDeviceA(p: *const u8, o: *mut u8, n: u32) -> u32 { let p = w(p); let mut b = [0; 1024]; let k = QueryDosDeviceW(p.p(), b.as_mut_ptr(), 1024).min(n); for i in 0..k as usize { *o.add(i) = b[i] as u8; } k }
    /// 0 è un programma a 32 bit con le finestre o da Terminale, 1 è DOS, 2 è Windows 3.1, 6 è a 64 bit.
    fn GetBinaryTypeW(p: *const u16, o: *mut u32) -> i32 {
        let h = CreateFileW(p, 0x8000_0000, 7, 0, 3, 0, 0);
        if h == BAD { return 0; }
        let (mut b, mut k) = ([0u8; 4096], 0);
        ReadFile(h, b.as_mut_ptr(), 4096, &mut k, 0);
        CloseHandle(h);
        if &b[..2] != b"MZ" { return err(193) as i32; }
        let at = u32::from_le_bytes([b[60], b[61], b[62], b[63]]) as usize;
        *o = match b.get(at..at + 6) { Some([b'P', b'E', 0, 0, 0x64, 0x86]) => 6, Some([b'P', b'E', ..]) => 0, Some([b'N', b'E', ..]) => 2, _ => 1 };
        1
    }
    fn GetBinaryTypeA(p: *const u8, o: *mut u32) -> i32 { GetBinaryTypeW(w(p).p(), o) }

    // ---- Scatole di una volta (`lz32.dll`) ----
    fn LZOpenFileW(p: *const u16, o: *mut Of, how: u16) -> i32 {
        let mut n = opt(p).unwrap_or_default();
        // Il file può stare col nome accorciato: `setup.exe` in `setup.ex_`.
        if how & 3 == 0 && !exists(&n) { let dot = n.rfind('.').filter(|d| n.len() - d > 3); if dot.is_some() { n.pop(); } n.push_str(if dot.is_some() || n.contains('.') { "_" } else { "._" }); }
        let h = OpenFile(narrow(&wide(n.as_bytes())).as_ptr(), o, how as u32);
        if h == -1 || how & 0x4F03 != 0 { return h; }
        LZInit(h)
    }
    fn LZOpenFileA(p: *const u8, o: *mut Of, how: u16) -> i32 { LZOpenFileW(w(p).p(), o, how) }
    fn LZInit(h: i32) -> i32 {
        let b = read_all(h as Handle);
        let Some(data) = szdd(&b) else { SetFilePointerEx(h as Handle, 0, null_mut(), 0); return h };
        CloseHandle(h as Handle);
        with(|t| {
            let i = t.boxes.iter().position(|x| x.is_none()).unwrap_or(t.boxes.len());
            if i == t.boxes.len() { t.boxes.push(None); }
            t.boxes[i] = Some(Box32 { data, at: 0 });
            (SCATOLA + i) as i32
        })
    }
    fn LZRead(h: i32, o: *mut u8, n: i32) -> i32 {
        with(|t| {
            let b = t.boxes.get_mut((h as usize).wrapping_sub(SCATOLA))?.as_mut()?;
            let k = (n.max(0) as usize).min(b.data.len() - b.at);
            copy(b.data.as_ptr().add(b.at), o, k);
            b.at += k;
            Some(k as i32)
        }).unwrap_or_else(|| _lread(h, o, n as u32) as i32)
    }
    fn LZSeek(h: i32, d: i32, how: i32) -> i32 {
        with(|t| {
            let b = t.boxes.get_mut((h as usize).wrapping_sub(SCATOLA))?.as_mut()?;
            let from = match how { 0 => 0, 1 => b.at, _ => b.data.len() } as i32;
            b.at = (from + d).clamp(0, b.data.len() as i32) as usize;
            Some(b.at as i32)
        }).unwrap_or_else(|| { let mut at = 0; SetFilePointerEx(h as Handle, d as i64, &mut at, how as u32); at as i32 })
    }
    fn LZClose(h: i32) { if with(|t| t.boxes.get_mut((h as usize).wrapping_sub(SCATOLA)).map(|b| *b = None)).is_none() { CloseHandle(h as Handle); } }
    fn LZCopy(a: i32, b: i32) -> i32 {
        let (mut d, mut n) = (vec![0u8; 65536], 0);
        loop {
            let k = LZRead(a, d.as_mut_ptr(), 65536);
            if k <= 0 { return n; }
            if _lwrite(b, d.as_ptr(), k as u32) != k as u32 { return -4; }
            n += k;
        }
    }
    fn CopyLZFile(a: i32, b: i32) -> i32 { LZCopy(a, b) }
    fn LZStart() -> i32 { 1 }
    fn LZDone() {}
    /// Il nome vero: l'ultima lettera, tolta da chi ha impacchettato, sta nella testata.
    fn GetExpandedNameW(p: *const u16, o: *mut u16) -> i32 {
        let h = CreateFileW(p, 0x8000_0000, 7, 0, 3, 0, 0);
        if h == BAD { return -1; }
        let (mut b, mut k) = ([0u8; 14], 0);
        ReadFile(h, b.as_mut_ptr(), 14, &mut k, 0);
        CloseHandle(h);
        lstrcpyW(o, p);
        let n = string::wcslen(o);
        if &b[..4] == b"SZDD" && n > 0 && *o.add(n - 1) == b'_' as u16 { *o.add(n - 1) = b[9] as u16; }
        1
    }
    fn GetExpandedNameA(p: *const u8, o: *mut u8) -> i32 { let mut b = [0; 300]; let r = GetExpandedNameW(w(p).p(), b.as_mut_ptr()); if r == 1 { let v = narrow(units(b.as_ptr())); copy(v.as_ptr(), o, v.len()); *o.add(v.len()) = 0; } r }

    // ---- Testi, date, numeri ----
    fn GetStringTypeA(_l: u32, k: u32, s: *const u8, n: i32, o: *mut u16) -> i32 { let t = wide(if n < 0 { bytes(s) } else { core::slice::from_raw_parts(s, n as usize) }); GetStringTypeExW(0, k, t.as_ptr(), t.len() as i32 - (n >= 0) as i32, o) }
    fn GetStringTypeExA(l: u32, k: u32, s: *const u8, n: i32, o: *mut u16) -> i32 { GetStringTypeA(l, k, s, n, o) }
    fn GetNumberFormatA(l: u32, f: u32, v: *const u8, fmt: *const u32, o: *mut u8, n: i32) -> i32 { let mut b = [0; 256]; let k = GetNumberFormatW(l, f, w(v).p(), fmt, b.as_mut_ptr(), 256); narrow_to(&b, k, o, n) }
    fn GetCurrencyFormatA(l: u32, f: u32, v: *const u8, fmt: usize, o: *mut u8, n: i32) -> i32 { let mut b = [0; 256]; let k = GetCurrencyFormatW(l, f, w(v).p(), fmt, b.as_mut_ptr(), 256); narrow_to(&b, k, o, n) }
    fn GetCalendarInfoW(l: u32, _c: u32, k: u32, o: *mut u16, n: i32, v: *mut u32) -> i32 {
        let Some(s) = calendar(l, k) else { return err(1004) as i32 };
        if k & 0x2000_0000 != 0 { *v = s.parse().unwrap_or(0); return 2; }
        give_to(s, o, n)
    }
    fn GetCalendarInfoA(l: u32, _c: u32, k: u32, o: *mut u8, n: i32, v: *mut u32) -> i32 {
        let Some(s) = calendar(l, k) else { return err(1004) as i32 };
        if k & 0x2000_0000 != 0 { *v = s.parse().unwrap_or(0); return 2; }
        give_to_a(s, o, n)
    }
    fn VerLanguageNameW(l: u32, o: *mut u16, n: u32) -> u32 { cut(&tongue(l).encode_utf16().collect::<Vec<_>>(), o, n as usize) }
    fn VerLanguageNameA(l: u32, o: *mut u8, n: u32) -> u32 { cut(tongue(l).as_bytes(), o, n as usize) }
    fn GetEnvironmentStrings() -> *mut u8 {
        let mut v = Vec::new();
        let mut p = GetEnvironmentStringsW();
        while *p != 0 { v.extend(narrow(units(p))); v.push(0); p = p.add(string::wcslen(p) + 1); }
        v.push(0);
        let o = LocalAlloc(0, v.len());
        copy(v.as_ptr(), o, v.len());
        o
    }
    fn FreeEnvironmentStringsA(p: *mut u8) -> i32 { LocalFree(p); 1 }
    fn GlobalCompact(_n: u32) -> usize { 0x1000_0000 }
    fn LocalCompact(_n: u32) -> usize { 0x1000_0000 }
    fn LocalShrink(_h: usize, _n: u32) -> usize { 0x1000_0000 }
    fn IsBadHugeReadPtr(p: usize, _n: usize) -> i32 { (p < 65536) as i32 }
    fn IsBadHugeWritePtr(p: usize, _n: usize) -> i32 { (p < 65536) as i32 }

    // ---- File `.ini` ----
    fn GetProfileSectionW(s: *const u16, o: *mut u16, n: u32) -> u32 { GetPrivateProfileSectionW(s, o, n, null()) }
    fn GetProfileSectionA(s: *const u8, o: *mut u8, n: u32) -> u32 { GetPrivateProfileSectionA(s, o, n, null()) }
    fn WritePrivateProfileSectionW(s: *const u16, t: *const u16, f: *const u16) -> i32 { whole(s, strings(t), f) }
    fn WritePrivateProfileSectionA(s: *const u8, t: *const u8, f: *const u8) -> i32 { whole(w(s).p(), strings(strings_a(t).as_ptr()), w(f).p()) }
    fn WriteProfileSectionW(s: *const u16, t: *const u16) -> i32 { whole(s, strings(t), null()) }
    fn WriteProfileSectionA(s: *const u8, t: *const u8) -> i32 { WritePrivateProfileSectionA(s, t, null()) }
    fn GetPrivateProfileStructW(s: *const u16, k: *const u16, p: *mut u8, n: u32, f: *const u16) -> i32 { let mut b = vec![0; n as usize * 2 + 4]; let r = GetPrivateProfileStringW(s, k, null(), b.as_mut_ptr(), n * 2 + 4, f); unhex(&b[..r as usize], p, n) }
    fn GetPrivateProfileStructA(s: *const u8, k: *const u8, p: *mut u8, n: u32, f: *const u8) -> i32 { GetPrivateProfileStructW(w(s).p(), w(k).p(), p, n, w(f).p()) }
    fn WritePrivateProfileStructW(s: *const u16, k: *const u16, p: *const u8, n: u32, f: *const u16) -> i32 { WritePrivateProfileStringW(s, k, if p.is_null() { null() } else { wide(hex(p, n).as_bytes()).leak().as_ptr() }, f) }
    fn WritePrivateProfileStructA(s: *const u8, k: *const u8, p: *const u8, n: u32, f: *const u8) -> i32 { WritePrivateProfileStructW(w(s).p(), w(k).p(), p, n, w(f).p()) }

    // ---- Chi aspetta ----
    fn PulseEvent(h: Handle) -> i32 { SetEvent(h); ResetEvent(h) }
    fn SignalObjectAndWait(a: Handle, b: Handle, ms: u32, how: i32) -> u32 {
        if SetEvent(a) == 0 && ReleaseMutex(a) == 0 && ReleaseSemaphore(a, 1, null_mut()) == 0 { return u32::MAX; }
        WaitForSingleObjectEx(b, ms, how)
    }
    fn CreateWaitableTimerExW(_s: usize, n: *const u16, how: u32, _a: u32) -> Handle { CreateEventW(0, how as i32 & 1, 0, n) }
    fn CreateWaitableTimerExA(_s: usize, n: *const u8, how: u32, _a: u32) -> Handle { CreateEventW(0, how as i32 & 1, 0, w(n).p()) }
    fn CreateWaitableTimerW(_s: usize, manual: i32, n: *const u16) -> Handle { CreateEventW(0, manual, 0, n) }
    fn CreateWaitableTimerA(_s: usize, manual: i32, n: *const u8) -> Handle { CreateEventW(0, manual, 0, w(n).p()) }
    /// L'ora in decimi di microsecondo: negativa conta da adesso.
    fn SetWaitableTimer(h: Handle, due: *const i64, each: i32, f: usize, _arg: usize, _r: i32) -> i32 {
        if f != 0 { return err(120) as i32; }
        CancelWaitableTimer(h);
        ResetEvent(h);
        let (d, mut now) = (due.read_unaligned(), 0u64);
        GetSystemTimeAsFileTime(&mut now);
        let ms = (if d < 0 { -d } else { d - now as i64 }).max(0) / 10_000;
        let mut t = null_mut();
        if CreateTimerQueueTimer(&mut t, 0, ring as usize, h as usize, ms.min(0x7FFF_FFFF) as u32, each as u32, 0) == 0 { return 0; }
        with(|a| a.alarms.push((h, t as usize)));
        1
    }
    fn SetWaitableTimerEx(h: Handle, due: *const i64, each: i32, f: usize, arg: usize, _why: usize, _late: u32) -> i32 { SetWaitableTimer(h, due, each, f, arg, 0) }
    fn CancelWaitableTimer(h: Handle) -> i32 {
        let old = with(|t| t.alarms.iter().position(|a| a.0 == h).map(|i| t.alarms.swap_remove(i).1));
        if let Some(t) = old { DeleteTimerQueueTimer(0, t as *mut _, BAD); }
        1
    }
    fn DeleteTimerQueue(_q: Handle) -> i32 { 1 }

    // ---- Installare un file con la sua versione (`version.dll`) ----
    fn VerFindFileW(how: u32, f: *const u16, _win: *const u16, app: *const u16, cur: *mut u16, cn: *mut u32, dst: *mut u16, dn: *mut u32) -> u32 {
        let f = opt(f).unwrap_or_default();
        let sys = "C:\\Windows\\System32";
        let app = opt(app).unwrap_or_default();
        let to = if how & 1 != 0 { sys } else { &app };
        let here = [to, sys, "C:\\Windows", &app].into_iter().find(|d| !d.is_empty() && exists(&format!("{}\\{f}", d.trim_end_matches('\\')))).unwrap_or("");
        let short = put_w(here, cur, cn) | put_w(to, dst, dn);
        short | (!here.is_empty() && !here.eq_ignore_ascii_case(to)) as u32
    }
    fn VerFindFileA(how: u32, f: *const u8, win: *const u8, app: *const u8, cur: *mut u8, cn: *mut u32, dst: *mut u8, dn: *mut u32) -> u32 {
        let (mut a, mut b, mut an, mut bn) = ([0u16; 300], [0u16; 300], 300, 300);
        let r = VerFindFileW(how, w(f).p(), w(win).p(), w(app).p(), a.as_mut_ptr(), &mut an, b.as_mut_ptr(), &mut bn);
        let out = |s: &[u16], o: *mut u8, n: *mut u32| { let v = narrow(units(s.as_ptr())); let k = v.len() as u32 + 1; let fits = !n.is_null() && *n >= k && !o.is_null(); if fits { copy(v.as_ptr(), o, v.len()); *o.add(v.len()) = 0; } if !n.is_null() { *n = k; } if fits { 0 } else { 4 } };
        r | out(&a, cur, cn) | out(&b, dst, dn)
    }
    /// Copia il file (anche impacchettato) se non ce n'è già uno più nuovo.
    fn VerInstallFileW(how: u32, f: *const u16, to: *const u16, from: *const u16, dir: *const u16, _cur: *const u16, _tmp: *mut u16, tn: *mut u32) -> u32 {
        let (src, dst) = (join(from, &opt(f).unwrap_or_default()), join(dir, &opt(to).unwrap_or_default()));
        if !tn.is_null() { *tn = 0; }
        if how & 1 == 0 && version(&dst).zip(version(&src)).is_some_and(|(a, b)| a > b) { return 0x2 | 0x4; }
        let mut o: Of = core::mem::zeroed();
        let a = LZOpenFileW(wide(src.as_bytes()).as_ptr(), &mut o, 0);
        if a < 0 { return 0x10000; }
        let b = CreateFileW(wide(dst.as_bytes()).as_ptr(), 0x4000_0000, 0, 0, 2, 0, 0);
        if b == BAD { LZClose(a); return 0x2000 | 0x400; }
        let r = LZCopy(a, b as i32);
        LZClose(a);
        CloseHandle(b);
        if r < 0 { 0x800 } else { 0 }
    }
    fn VerInstallFileA(how: u32, f: *const u8, to: *const u8, from: *const u8, dir: *const u8, cur: *const u8, _tmp: *mut u8, tn: *mut u32) -> u32 { VerInstallFileW(how, w(f).p(), w(to).p(), w(from).p(), w(dir).p(), w(cur).p(), null_mut(), tn) }

    // ---- Altro ----
    fn timeGetDevCaps(o: *mut u32, _n: u32) -> u32 { *o = 1; *o.add(1) = 1_000_000; 0 }
    fn timeGetSystemTime(o: *mut u32, _n: u32) -> u32 { *o = 1; *o.add(1) = GetTickCount(); 0 }
    fn CoBuildVersion() -> u32 { 23 << 16 | 639 }
    fn OleBuildVersion() -> u32 { 23 << 16 | 639 }
    fn CoLoadLibrary(p: *const u16, _auto: i32) -> usize { start::LoadLibraryW(p) }
    fn CoFileTimeNow(o: *mut u64) -> i32 { GetSystemTimeAsFileTime(o); 0 }
    fn IsEqualGUID(a: *const u128, b: *const u128) -> i32 { (a.read_unaligned() == b.read_unaligned()) as i32 }
    fn StringFromIID(g: *const u8, o: *mut *mut u16) -> i32 { shell::StringFromCLSID(g, o) }
    fn SfcIsFileProtected(_h: usize, _p: usize) -> i32 { 0 }
    fn SfcGetNextProtectedFile(_h: usize, _p: usize) -> i32 { err(18) as i32 }
    fn IsNetworkAlive(o: *mut u32) -> i32 { *o = 1; 1 }
    fn DoEnvironmentSubstW(p: *mut u16, n: u32) -> u32 { let s = Vec::from(units(p)); let s: Vec<u16> = s.into_iter().chain([0]).collect(); let k = ExpandEnvironmentStringsW(s.as_ptr(), p, n); if k == 0 || k > n { cut(&s[..s.len() - 1], p, n as usize); return n; } 1 << 16 | k }
    fn DoEnvironmentSubstA(p: *mut u8, n: u32) -> u32 { let mut s = Vec::from(bytes(p)); s.push(0); let k = ExpandEnvironmentStringsA(s.as_ptr(), p, n); if k == 0 || k > n { cut(&s[..s.len() - 1], p, n as usize); return n; } 1 << 16 | k }
    fn FindExecutableW(_f: usize, _d: usize, o: *mut u16) -> usize { *o = 0; 31 }
    fn FindExecutableA(_f: usize, _d: usize, o: *mut u8) -> usize { *o = 0; 31 }
    fn RealDriveType(d: i32, _x: i32) -> u32 { GetDriveTypeW([b'A' as u16 + d as u16, 58, 92, 0].as_ptr()) }
    fn DriveType(d: i32) -> u32 { RealDriveType(d, 0) }
    /// `HW_PROFILE_INFO`: un computer da scrivania, col nome del profilo di sempre.
    fn GetCurrentHwProfileW(o: *mut u16) -> i32 { *(o as *mut u32) = 0; copy(wide(b"{12340001-4980-1920-6788-123456789012}").as_ptr(), o.add(2), 39); copy(wide(b"Undocked Profile").as_ptr(), o.add(41), 17); 1 }
    fn GetCurrentHwProfileA(o: *mut u8) -> i32 { *(o as *mut u32) = 0; copy(c"{12340001-4980-1920-6788-123456789012}".as_ptr().cast(), o.add(4), 39); copy(c"Undocked Profile".as_ptr().cast(), o.add(43), 17); 1 }
    fn GetConsoleTitleW(o: *mut u16, n: u32) -> u32 { cut(&[], o, n as usize) }
    fn GetConsoleTitleA(o: *mut u8, n: u32) -> u32 { cut(&[], o, n as usize) }
}
