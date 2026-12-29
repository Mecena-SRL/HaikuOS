//! Quello che `shell32`, `ole32` e `oleaut32` fanno senza finestre: cartelle speciali, riga di comando, testi e memoria di
//! COM. Il resto (scegliere un file o una cartella) è in `apps/huser/src/shell.rs`.
use crate::ole::{Variant, EMPTY};
use crate::*;
use alloc::format;
use core::ptr::{copy_nonoverlapping as copy, null_mut};

#[link(name = "kernel32")]
extern "system" {
    fn GetEnvironmentVariableW(k: *const u16, o: *mut u16, n: u32) -> u32;
}

/// Il posto che il `TEB` tiene per COM: di ogni filo com'è entrato (`[5]`, lo leggono anche i programmi da soli) e quante
/// volte (`[8]`).
unsafe fn com(how: u32) -> i32 {
    if teb(OLE) == 0 {
        let p = HeapAlloc(GetProcessHeap(), 8, 64);
        if p.is_null() { return 0x8007_000Eu32 as i32; }
        set_teb(OLE, p as usize);
    }
    let c = &mut *(teb(OLE) as *mut [u32; 16]);
    let want = if how & 2 != 0 { 0x80 } else { 0x140 };
    if c[8] > 0 && c[5] != want { return 0x8001_0106u32 as i32; }
    (c[5], c[8]) = (want, c[8] + 1);
    (c[8] > 1) as i32
}

/// Le cartelle speciali: numero vecchio (`CSIDL`), inizio di quello nuovo (`KNOWNFOLDERID`), posto. Senza `C:` stanno nella
/// cartella dell'app.
const FOLDERS: [(u32, u32, &str); 38] = [
    (0x00, 0xB4BF_CC3A, "Desktop"), (0x10, 0, "Desktop"), (0x05, 0xFDD3_9AD0, "Documents"), (0xFF, 0x374D_E290, "Downloads"),
    (0x0D, 0x4BD8_D571, "Music"), (0x27, 0x33E2_8130, "Pictures"), (0x0E, 0x1898_9B1D, "Videos"), (0x06, 0x1777_F761, "Favorites"),
    (0x1A, 0x3EB6_85DB, "AppData\\Roaming"), (0x1C, 0xF1B3_2785, "AppData\\Local"), (0xFE, 0xA520_A1A4, "AppData\\LocalLow"),
    (0x08, 0xAE50_C081, "AppData\\Roaming\\Microsoft\\Windows\\Recent"), (0x15, 0xA632_93E8, "AppData\\Roaming\\Microsoft\\Windows\\Templates"),
    (0x0B, 0x625B_53C3, "AppData\\Roaming\\Microsoft\\Windows\\Start Menu"), (0x02, 0xA77F_5D77, "AppData\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs"),
    (0x07, 0xB97D_20BB, "AppData\\Roaming\\Microsoft\\Windows\\Start Menu\\Programs\\Startup"),
    (0x20, 0x352E_1E3C, "AppData\\Local\\Microsoft\\Windows\\INetCache"), (0x28, 0x5E6C_858F, ""),
    (0x23, 0x62AB_5D82, "C:\\ProgramData"), (0x2E, 0xED48_24AF, "C:\\Users\\Public\\Documents"), (0x19, 0xC4AA_340D, "C:\\Users\\Public\\Desktop"),
    (0xFD, 0xDFDF_76A2, "C:\\Users\\Public"), (0x24, 0xF38B_F404, "C:\\Windows"), (0x25, 0x1AC1_4E77, "C:\\Windows\\System32"),
    (0x29, 0xD652_31B0, "C:\\Windows\\System32"), (0x14, 0xFD22_8CB7, "C:\\Windows\\Fonts"), (0x26, 0x905E_63B6, "C:\\Program Files"),
    (0x26, 0x6D80_9377, "C:\\Program Files"), (0x2A, 0x7C5A_40EF, "C:\\Program Files (x86)"), (0x2B, 0xF7F1_ED05, "C:\\Program Files\\Common Files"),
    (0x2C, 0xDE97_4D24, "C:\\Program Files (x86)\\Common Files"), (0x09, 0x8983_036C, "AppData\\Roaming\\Microsoft\\Windows\\SendTo"),
    (0x16, 0xA411_5719, "C:\\ProgramData\\Microsoft\\Windows\\Start Menu"), (0x17, 0x0139_D44E, "C:\\ProgramData\\Microsoft\\Windows\\Start Menu\\Programs"),
    (0x18, 0x82A5_EA35, "C:\\ProgramData\\Microsoft\\Windows\\Start Menu\\Programs\\Startup"), (0x2D, 0xB942_37E7, "C:\\ProgramData\\Microsoft\\Windows\\Templates"),
    (0x35, 0x3214_FAB5, "C:\\Users\\Public\\Music"), (0x36, 0xB6EB_FB86, "C:\\Users\\Public\\Pictures"),
];
/// Il posto di una cartella speciale; quelle dell'app ci sono sempre.
unsafe fn folder(find: impl Fn(&(u32, u32, &str)) -> bool) -> Option<Vec<u16>> {
    let p = FOLDERS.iter().find(|f| find(f))?.2;
    if p.starts_with("C:") { let r = wide(p.as_bytes()); make(&r); return Some(r); }
    let mut b = [0u16; 512];
    let n = GetEnvironmentVariableW(wide(b"USERPROFILE").as_ptr(), b.as_mut_ptr(), 512) as usize;
    let home = String::from_utf16_lossy(&b[..n.min(511)]);
    let r = wide(if p.is_empty() { home } else { format!("{home}\\{p}") }.as_bytes());
    make(&r);
    Some(r)
}
/// Crea la cartella `p` e quelle sopra.
unsafe fn make(p: &[u16]) -> i32 {
    let mut ok = 0;
    for i in (3..p.len()).filter(|&i| p[i] == 0 || p[i] == b'\\' as u16) {
        let mut d = p[..i].to_vec();
        d.push(0);
        ok = CreateDirectoryW(d.as_ptr(), 0);
    }
    ok
}
/// Un programma di installazione si apre come amministratore (`desk/src/linux.rs` lo scrive come fa Windows): molti se no si rifiutano.
/// Quello che fa resta nella sua sandbox.
pub unsafe fn admin() -> bool { GetEnvironmentVariableW(wide(b"__COMPAT_LAYER").as_ptr(), null_mut(), 0) != 0 }
unsafe fn csidl(id: u32) -> Option<Vec<u16>> {
    folder(|f| f.0 == id & 0xFF)
}
/// Un testo in memoria che il programma libera.
pub unsafe fn hand<T: Copy>(v: &[T]) -> *mut T {
    let p = CoTaskMemAlloc(core::mem::size_of_val(v)) as *mut T;
    if !p.is_null() { copy(v.as_ptr(), p, v.len()); }
    p
}
/// In un posto di `MAX_PATH` lettere.
unsafe fn max_path(v: &[u16], o: *mut u16) {
    let n = v.len().min(260);
    copy(v.as_ptr(), o, n);
    *o.add(n - 1) = 0;
}
unsafe fn max_path_a(v: &[u16], o: *mut u8) {
    let b = narrow(v);
    let n = b.len().min(260);
    copy(b.as_ptr(), o, n);
    *o.add(n - 1) = 0;
}
const FAIL: i32 = 0x8000_4005u32 as i32;
const BAD: i32 = 0x8007_0057u32 as i32;

/// Un posto come elenco di pezzi (`ITEMIDLIST`): il computer, il disco, e poi le cartelle (`apps/huser/src/folder.rs`). Ogni pezzo:
/// quanti byte è lungo, un segno nostro, il nome.
const SIGN: u16 = 0x484B;
const PC: &str = "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}";
unsafe fn pidl_path(mut p: *const u16) -> Option<Vec<u16>> {
    let mut v = Vec::new();
    while !p.is_null() && *p != 0 {
        let n = *p as usize / 2;
        if n < 4 || *p.add(1) != SIGN { return None; }
        let t = core::slice::from_raw_parts(p.add(2), n - 3);
        if t.contains(&58) { v.clear(); } else if v.last().is_some_and(|&c| c != 92) { v.push(92); }
        v.extend(t);
        p = p.add(n);
    }
    // Nessun pezzo è la cima di tutto, la scrivania.
    if v.is_empty() { return if p.is_null() { None } else { csidl(0) }; }
    v.push(0);
    // Il computer non è una cartella.
    Some(v).filter(|v| v[0] != 58)
}

/// `BSTR`: la lunghezza in byte sta davanti.
unsafe fn bstr(p: *const u8, n: usize) -> *mut u16 {
    let b = CoTaskMemAlloc(n + 10);
    if b.is_null() { return null_mut(); }
    *(b.add(4) as *mut u32) = n as u32;
    if p.is_null() { core::ptr::write_bytes(b.add(8), 0, n); } else { copy(p, b.add(8), n); }
    *(b.add(8 + n) as *mut [u8; 2]) = [0; 2];
    b.add(8) as *mut u16
}

k! {
    fn SHGetFolderPathW(_h: usize, id: u32, _t: usize, _f: u32, o: *mut u16) -> i32 { match csidl(id) { Some(p) => { max_path(&p, o); 0 } None => { *o = 0; BAD } } }
    fn SHGetFolderPathA(_h: usize, id: u32, _t: usize, _f: u32, o: *mut u8) -> i32 { match csidl(id) { Some(p) => { max_path_a(&p, o); 0 } None => { *o = 0; BAD } } }
    fn SHGetSpecialFolderPathW(h: usize, o: *mut u16, id: u32, _make: i32) -> i32 { (SHGetFolderPathW(h, id, 0, 0, o) == 0) as i32 }
    fn SHGetSpecialFolderPathA(h: usize, o: *mut u8, id: u32, _make: i32) -> i32 { (SHGetFolderPathA(h, id, 0, 0, o) == 0) as i32 }
    fn SHGetKnownFolderPath(id: *const u32, _f: u32, _t: usize, o: *mut *mut u16) -> i32 {
        match folder(|f| f.1 != 0 && f.1 == *id) { Some(p) => { *o = hand(&p); 0 } None => { *o = null_mut(); 0x8007_0002u32 as i32 } }
    }
    fn SHGetSpecialFolderLocation(_h: usize, id: u32, o: *mut *mut u16) -> i32 { *o = if id & 0xFF == 0 { hand(&[0]) } else if id & 0xFF == 17 { let p: Vec<u16> = [2 * PC.len() as u16 + 6, SIGN].into_iter().chain(PC.encode_utf16()).chain([0, 0]).collect(); hand(&p) } else { csidl(id).map_or(null_mut(), |p| ILCreateFromPathW(p.as_ptr())) }; if (*o).is_null() { BAD } else { 0 } }
    fn SHGetFolderLocation(h: usize, id: u32, _t: usize, _f: u32, o: *mut *mut u16) -> i32 { SHGetSpecialFolderLocation(h, id, o) }
    fn SHCloneSpecialIDList(h: usize, id: u32, _make: i32) -> *mut u16 { let mut o = null_mut(); SHGetSpecialFolderLocation(h, id, &mut o); o }
    fn SHSimpleIDListFromPath(p: *const u16) -> *mut u16 { ILCreateFromPathW(p) }
    fn ILCreateFromPathA(p: *const u8) -> *mut u16 { ILCreateFromPathW(wide(bytes(p)).as_ptr()) }
    fn SHAlloc(n: usize) -> *mut u8 { CoTaskMemAlloc(n) }
    fn SHFree(p: *mut u8) { CoTaskMemFree(p); }
    fn ILCreateFromPathW(p: *const u16) -> *mut u16 {
        let (p, mut v) = (units(p), Vec::new());
        let pc: Vec<u16> = PC.encode_utf16().collect();
        // Il disco è «C:\», con la sua barra, e sta nel computer.
        let (disk, rest) = p.split_at(if p.get(1) == Some(&58) { p.len().min(3) } else { 0 });
        for t in [if disk.is_empty() { &[] } else { &pc[..] }, disk].into_iter().chain(rest.split(|c| matches!(c, 92 | 47))).filter(|t| !t.is_empty()) {
            v.extend([2 * t.len() as u16 + 6, SIGN]);
            v.extend(t);
            v.push(0);
        }
        v.push(0);
        hand(&v)
    }
    fn ILFree(p: *mut u8) { CoTaskMemFree(p); }
    fn SHGetPathFromIDListW(p: *const u16, o: *mut u16) -> i32 { match pidl_path(p) { Some(v) => { max_path(&v, o); 1 } None => { *o = 0; 0 } } }
    fn SHGetPathFromIDListA(p: *const u16, o: *mut u8) -> i32 { match pidl_path(p) { Some(v) => { max_path_a(&v, o); 1 } None => { *o = 0; 0 } } }
    fn SHCreateDirectoryExW(_h: usize, p: *const u16, _s: usize) -> i32 { let mut v = units(p).to_vec(); v.push(0); if make(&v) != 0 { 0 } else { GetLastError() as i32 } }
    fn SHCreateDirectory(h: usize, p: *const u16) -> i32 { SHCreateDirectoryExW(h, p, 0) }
    fn SHCreateDirectoryExA(h: usize, p: *const u8, _s: usize) -> i32 { SHCreateDirectoryExW(h, wide(bytes(p)).as_ptr(), 0) }
    fn CommandLineToArgvW(p: *const u16, n: *mut i32) -> *mut *mut u16 {
        let line = if *p == 0 { units(GetCommandLineW()) } else { units(p) };
        let v = start::split(line);
        // I puntatori, uno nullo, poi le parole: un pezzo solo.
        let size = 8 * (v.len() + 1) + v.iter().map(|a| 2 * a.len() + 2).sum::<usize>();
        let b = CoTaskMemAlloc(size) as *mut *mut u16;
        if b.is_null() { return b; }
        let mut at = b.add(v.len() + 1) as *mut u16;
        for (i, a) in v.iter().enumerate() {
            *b.add(i) = at;
            copy(a.as_ptr(), at, a.len());
            *at.add(a.len()) = 0;
            at = at.add(a.len() + 1);
        }
        *b.add(v.len()) = null_mut();
        *n = v.len() as i32;
        b
    }

    // Chi può fare cosa: nella sandbox c'è un utente solo e i permessi li dà HaikuOS. Le strutture sono quelle vere.
    fn InitializeSid(s: *mut u8, auth: *const u8, n: u8) -> i32 { *s = 1; *s.add(1) = n; copy(auth, s.add(2), 6); 1 }
    fn AllocateAndInitializeSid(auth: *const u8, n: u8, a: u32, b: u32, c: u32, d: u32, e: u32, f: u32, g: u32, h: u32, o: *mut *mut u8) -> i32 {
        let s = CoTaskMemAlloc(8 + 4 * 8);
        *o = s;
        if s.is_null() { return 0; }
        InitializeSid(s, auth, n.min(8));
        for (i, v) in [a, b, c, d, e, f, g, h].into_iter().enumerate() { *(s.add(8) as *mut u32).add(i) = v; }
        1
    }
    fn FreeSid(s: *mut u8) -> usize { CoTaskMemFree(s); 0 }
    fn IsValidSid(s: *const u8) -> i32 { (!s.is_null() && *s == 1 && *s.add(1) <= 15) as i32 }
    fn GetLengthSid(s: *const u8) -> u32 { 8 + 4 * *s.add(1) as u32 }
    fn GetSidLengthRequired(n: u8) -> u32 { 8 + 4 * n as u32 }
    fn GetSidSubAuthority(s: *mut u8, i: u32) -> *mut u32 { (s.add(8) as *mut u32).add(i as usize) }
    fn GetSidSubAuthorityCount(s: *mut u8) -> *mut u8 { s.add(1) }
    fn CopySid(n: u32, to: *mut u8, s: *const u8) -> i32 { let k = GetLengthSid(s); if k > n { SetLastError(122); return 0; } copy(s, to, k as usize); 1 }
    fn EqualSid(a: *const u8, b: *const u8) -> i32 { let n = GetLengthSid(a) as usize; (*a.add(1) == *b.add(1) && core::slice::from_raw_parts(a, n) == core::slice::from_raw_parts(b, n)) as i32 }
    fn CheckTokenMembership(_t: usize, s: *const u8, in_: *mut i32) -> i32 { *in_ = (admin() && GetLengthSid(s) == 16 && *(s.add(12) as *const u32) == 544) as i32; 1 }
    fn IsUserAnAdmin() -> i32 { admin() as i32 }
    /// `SECURITY_DESCRIPTOR`: versione, segni, poi proprietario, gruppo, controlli e permessi.
    fn InitializeSecurityDescriptor(d: *mut [usize; 5], v: u32) -> i32 { *d = [v as usize, 0, 0, 0, 0]; 1 }
    fn SetSecurityDescriptorOwner(d: *mut [usize; 5], s: usize, _def: i32) -> i32 { (*d)[1] = s; 1 }
    fn SetSecurityDescriptorGroup(d: *mut [usize; 5], s: usize, _def: i32) -> i32 { (*d)[2] = s; 1 }
    /// `TRUSTEE_W`: uno indicato col suo SID.
    fn BuildTrusteeWithSidW(t: *mut [usize; if SMALL { 5 } else { 4 }], sid: usize) { *t = [0; _]; *(t as *mut usize).add((*t).len() - 1) = sid; }
    // Di chi è un file e chi può usarlo lo sa solo il sistema.
    fn GetNamedSecurityInfoW(_a: usize, _b: usize, _c: usize, _d: usize, _e: usize, _f: usize, _g: usize, _h: usize) -> u32 { 50 }
    fn GetSecurityInfo(_a: usize, _b: usize, _c: usize, _d: usize, _e: usize, _f: usize, _g: usize, _h: usize) -> u32 { 50 }
    fn GetEffectiveRightsFromAclW(_a: usize, _b: usize, _c: usize) -> u32 { 50 }
    fn DuplicateToken(_t: usize, _l: i32, _o: usize) -> i32 { 0 }
    fn AccessCheck(_a: usize, _b: usize, _c: usize, _d: usize, _e: usize, _f: usize, _g: usize, _h: usize) -> i32 { 0 }
    fn MapGenericMask(m: *mut u32, g: *const [u32; 4]) { let g = *g; for i in 0..4 { if *m & 1 << (31 - i) != 0 { *m = *m & !(1 << (31 - i)) | g[i as usize]; } } }
    fn SetSecurityDescriptorDacl(d: *mut [usize; 5], on: i32, acl: usize, _def: i32) -> i32 { (*d)[0] |= if on != 0 { 4 << 16 } else { 0 }; (*d)[4] = acl; 1 }

    fn CoInitialize(_r: usize) -> i32 { com(2) }
    fn CoInitializeEx(_r: usize, how: u32) -> i32 { com(how) }
    fn RoInitialize(how: u32) -> i32 { com(if how == 0 { 2 } else { 0 }) }
    fn CoInitializeSecurity(_a: usize, _b: i32, _c: usize, _d: usize, _e: u32, _f: u32, _g: usize, _h: u32, _i: usize) -> i32 { 0 }
    fn CoUninitialize() { let c = teb(OLE) as *mut [u32; 16]; if !c.is_null() && (*c)[8] > 0 { (*c)[8] -= 1; if (*c)[8] == 0 { (*c)[5] = 0; } } }
    fn RoUninitialize() { CoUninitialize() }
    fn OleInitialize(_r: usize) -> i32 { com(2) }
    fn OleUninitialize() { CoUninitialize() }
    /// 1 fili liberi, 3 un filo solo, com'è chi disegna finestre.
    fn CoGetApartmentType(t: *mut i32, q: *mut i32) -> i32 {
        let c = teb(OLE) as *const [u32; 16];
        *q = 0;
        match if c.is_null() { 0 } else { (*c)[5] } { 0 => { *t = -1; 0x8004_01F0u32 as i32 } k => { *t = if k == 0x80 { 3 } else { 1 }; 0 } }
    }
    fn CoFreeUnusedLibraries() {}
    fn CoTaskMemAlloc(n: usize) -> *mut u8 { HeapAlloc(GetProcessHeap(), 0, n.max(1)) }
    fn CoTaskMemRealloc(p: *mut u8, n: usize) -> *mut u8 {
        if p.is_null() { return CoTaskMemAlloc(n); }
        if n == 0 { CoTaskMemFree(p); return null_mut(); }
        HeapReAlloc(GetProcessHeap(), 0, p, n)
    }
    fn CoTaskMemFree(p: *mut u8) { if !p.is_null() { HeapFree(GetProcessHeap(), 0, p); } }
    fn CoCreateGuid(g: *mut u8) -> i32 {
        ProcessPrng(g, 16);
        *g.add(7) = *g.add(7) & 0x0F | 0x40;
        *g.add(8) = *g.add(8) & 0x3F | 0x80;
        0
    }
    fn UuidCreate(g: *mut u8) -> i32 { CoCreateGuid(g) }
    fn UuidCreateSequential(g: *mut u8) -> i32 { CoCreateGuid(g) }
    fn StringFromGUID2(g: *const u8, o: *mut u16, n: i32) -> i32 {
        if g.is_null() { return 0; }
        let b = |i: usize| *g.add(i);
        let s = format!("{{{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}", (g as *const u32).read_unaligned(), b(4) as u16 | (b(5) as u16) << 8,
            b(6) as u16 | (b(7) as u16) << 8, b(8), b(9), b(10), b(11), b(12), b(13), b(14), b(15));
        if n < 39 { return 0; }
        copy(wide(s.as_bytes()).as_ptr(), o, 39);
        39
    }
    fn StringFromCLSID(g: *const u8, o: *mut *mut u16) -> i32 { *o = hand(&[0u16; 39]); if (*o).is_null() { return FAIL; } StringFromGUID2(g, *o, 39); 0 }
    fn CLSIDFromString(p: *const u16, g: *mut u8) -> i32 {
        let s = String::from_utf16_lossy(if p.is_null() { &[] } else { units(p) });
        let h: String = s.trim_matches(['{', '}']).split('-').collect();
        let Some(v) = Some(h).filter(|h| h.len() == 32 && s.len() == 38).and_then(|h| u128::from_str_radix(&h, 16).ok()) else { return 0x8004_01F3u32 as i32 };
        let mut b = v.to_be_bytes();
        b[..4].reverse();
        b[4..6].reverse();
        b[6..8].reverse();
        copy(b.as_ptr(), g, 16);
        0
    }
    fn IIDFromString(p: *const u16, g: *mut u8) -> i32 { CLSIDFromString(p, g) }

    fn SysAllocString(p: *const u16) -> *mut u16 { if p.is_null() { null_mut() } else { bstr(p as _, 2 * units(p).len()) } }
    fn SysAllocStringLen(p: *const u16, n: u32) -> *mut u16 { bstr(p as _, 2 * n as usize) }
    fn SysAllocStringByteLen(p: *const u8, n: u32) -> *mut u16 { bstr(p, n as usize) }
    fn SysReAllocString(b: *mut *mut u16, p: *const u16) -> i32 { let n = SysAllocString(p); SysFreeString(*b); *b = n; 1 }
    fn SysReAllocStringLen(b: *mut *mut u16, p: *const u16, n: u32) -> i32 { let new = SysAllocStringLen(p, n); SysFreeString(*b); *b = new; 1 }
    fn SysFreeString(b: *mut u16) { if !b.is_null() { CoTaskMemFree((b as *mut u8).sub(8)); } }
    fn SysStringByteLen(b: *const u16) -> u32 { if b.is_null() { 0 } else { *(b as *const u32).sub(1) } }
    fn SysStringLen(b: *const u16) -> u32 { SysStringByteLen(b) / 2 }
    fn VariantInit(v: *mut Variant) { *v = EMPTY; }
    /// Un testo si copia, un oggetto ha uno in più che lo tiene.
    fn VariantCopy(to: *mut Variant, v: *const Variant) -> i32 {
        let (mut n, p) = (*v, (*v)[1] as usize);
        match n[0] as u16 {
            8 if p != 0 => n[1] = SysAllocStringByteLen(p as _, SysStringByteLen(p as _)) as u64,
            9 | 13 if p != 0 => { core::mem::transmute::<usize, unsafe extern "system" fn(usize) -> u32>(*(*(p as *const *const usize)).add(1))(p); }
            _ => {}
        }
        VariantClear(to);
        *to = n;
        0
    }
    /// Testi e oggetti si lasciano, il resto è solo un numero.
    fn VariantClear(v: *mut Variant) -> i32 {
        let p = (*v)[1] as usize;
        match (*v)[0] as u16 {
            8 => SysFreeString(p as _),
            9 | 13 if p != 0 => { core::mem::transmute::<usize, unsafe extern "system" fn(usize) -> u32>(*(*(p as *const *const usize)).add(2))(p); }
            _ => {}
        }
        *v = EMPTY;
        0
    }
}
