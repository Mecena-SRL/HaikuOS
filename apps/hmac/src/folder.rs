//! File e cartelle (`NSFileManager`), pacchetti con le loro risorse (`NSBundle`, che è anche `CFBundle`), preferenze.
use crate::cf::{self, Body::*, *};
use crate::coll::*;
use crate::found::*;
use crate::objc::*;
use crate::*;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

fn z(p: &str) -> String { [p, "\0"].concat() }
/// Tutto un file; se non va, il numero dell'errore di Linux.
pub fn slurp(p: &str) -> Result<Vec<u8>, i32> {
    // SAFETY: il descrittore è nostro e `b` ha posto per quello che si legge.
    unsafe {
        let fd = raw!(2, z(p).as_ptr(), 0x80000, 0);
        if fd < 0 { return Err(-fd as i32); }
        let mut b: Vec<u8> = Vec::with_capacity(stat(p, true).map_or(0, |s| s.size as usize) + 1);
        let r = loop {
            if b.capacity() - b.len() < 1 { b.reserve(64 << 10); }
            let n = raw!(0, fd, b.as_mut_ptr().add(b.len()), b.capacity() - b.len());
            if n <= 0 { break n; }
            b.set_len(b.len() + n as usize);
        };
        raw!(3, fd);
        if r < 0 { Err(-r as i32) } else { Ok(b) }
    }
}
/// Scrive accanto e poi prende il posto del vecchio: o tutto o niente.
fn spill(p: &str, b: &[u8]) -> Result<(), i32> {
    // SAFETY: come sopra.
    unsafe {
        let link = real(p);
        let t = [&*link, ".nuovo"].concat();
        let mode = stat(&link, true).map_or(0o666, |s| s.mode & 0o777);
        let fd = raw!(2, z(&t).as_ptr(), 0x80241, mode);
        if fd < 0 { return Err(-fd as i32); }
        let (mut at, mut e) = (0, 0);
        while at < b.len() { let n = raw!(1, fd, b.as_ptr().add(at), b.len() - at); if n <= 0 { e = -n as i32; break; } at += n as usize; }
        raw!(3, fd);
        if e == 0 { e = -raw!(82, z(&t).as_ptr(), z(&link).as_ptr()) as i32; }
        if e != 0 { raw!(87, z(&t).as_ptr()); return Err(e); }
        Ok(())
    }
}
pub unsafe fn write(p: &str, b: &[u8], err: *mut Ref) -> bool { match spill(p, b) { Ok(()) => true, Err(n) => { failed(err, n, true, p); false } } }
/// Un errore di Cocoa: numero, e il file di cui parla.
pub unsafe fn oops(err: *mut Ref, code: i64, p: &str) { if !err.is_null() { *err = auto(trouble(code, p, 0)); } }
unsafe fn trouble(code: i64, p: &str, under: i32) -> Ref {
    let n = last(p);
    let why = match code {
        4 | 260 => alloc::format!("The file \u{201C}{n}\u{201D} couldn\u{2019}t be opened because there is no such file."), 257 => alloc::format!("The file \u{201C}{n}\u{201D} couldn\u{2019}t be opened because you don\u{2019}t have permission to view it."),
        513 => alloc::format!("You don\u{2019}t have permission to save the file \u{201C}{n}\u{201D}."), 516 => alloc::format!("An item with the name \u{201C}{n}\u{201D} already exists."), 640 => "There isn\u{2019}t enough space.".into(),
        3840 => "The data couldn\u{2019}t be read because it isn\u{2019}t in the correct format.".into(), _ if n.is_empty() => "The operation couldn\u{2019}t be completed.".into(), _ => alloc::format!("The file \u{201C}{n}\u{201D} couldn\u{2019}t be used."),
    };
    let i = empty_map();
    if let Some(m) = map(i) {
        let mut put = |k: &'static Fixed, v: Ref| { m.put(k as *const _ as Ref, v, 2); CFRelease(v); };
        put(NSLocalizedDescriptionKey, cf::new(&why));
        if !p.is_empty() { put(NSFilePathErrorKey, cf::new(p)); }
        if under != 0 { put(NSUnderlyingErrorKey, made(Error(NSPOSIXErrorDomain as *const _ as Ref, sys::mac_errno(under) as i64, 0))); }
    }
    made(Error(NSCocoaErrorDomain as *const _ as Ref, code, i))
}
pub unsafe fn failed(err: *mut Ref, n: i32, writing: bool, p: &str) {
    if err.is_null() { return; }
    *err = auto(trouble(match (n, writing) { (2 | 20, false) => 260, (2 | 20, true) => 4, (1 | 13, false) => 257, (1 | 13 | 30, true) => 513, (17, _) => 516, (28, _) => 640, (_, false) => 256, _ => 512 }, p, n));
}

pub struct Stat { pub mode: u32, pub size: i64, pub changed: f64, pub inode: u64, pub device: u64, pub owner: u32, pub group: u32, pub links: u64 }
pub fn stat(p: &str, follow: bool) -> Option<Stat> {
    let mut s = [0u64; 18];
    // SAFETY: `s` è grande quanto la risposta.
    if unsafe { raw!(262, -100isize, z(p).as_ptr(), s.as_mut_ptr(), if follow { 0 } else { 0x100 }) } < 0 { return None; }
    Some(Stat { device: s[0], inode: s[1], links: s[2], mode: s[3] as u32, owner: (s[3] >> 32) as u32, group: s[4] as u32, size: s[6] as i64, changed: s[11] as f64 + s[12] as f64 / 1e9 - SINCE_1970 })
}
pub fn is_folder(p: &str) -> bool { stat(p, true).is_some_and(|s| s.mode >> 12 == 4) }
/// Il percorso vero, senza collegamenti in mezzo; se non c'è, com'è.
pub fn real(p: &str) -> String {
    // SAFETY: `b` ha posto per la risposta.
    unsafe {
        let fd = raw!(2, z(p).as_ptr(), 0x280000, 0);
        if fd < 0 { let (a, n) = (above(p), last(p)); return if a.is_empty() || a == p { p.into() } else { join(&real(a), n) }; }
        let mut b = [0u8; 4096];
        let n = raw!(89, z(&alloc::format!("/proc/self/fd/{fd}")).as_ptr(), b.as_mut_ptr(), 4096);
        raw!(3, fd);
        if n <= 0 { p.into() } else { String::from_utf8_lossy(&b[..n as usize]).into() }
    }
}
pub fn home() -> String { unsafe { proc::var(c"HOME") }.filter(|h| h.len() > 1).unwrap_or("/".into()) }
/// I nomi in una cartella, in ordine.
pub fn names(p: &str) -> Result<Vec<String>, i32> {
    // SAFETY: le voci di `getdents64` stanno dentro ai byte letti.
    unsafe {
        let fd = raw!(2, z(p).as_ptr(), 0x90000, 0);
        if fd < 0 { return Err(-fd as i32); }
        let (mut v, mut b) = (Vec::new(), alloc::vec![0u8; 32 << 10]);
        loop {
            let n = raw!(217, fd, b.as_mut_ptr(), b.len());
            if n <= 0 { raw!(3, fd); v.sort(); return if n < 0 { Err(-n as i32) } else { Ok(v) }; }
            let mut i = 0;
            while i < n as usize { let k = u16::from_le_bytes([b[i + 16], b[i + 17]]) as usize; let t = text(b.as_ptr().add(i + 19)); if t != "." && t != ".." { v.push(t); } i += k; }
        }
    }
}
fn all(p: &str, under: &str, v: &mut Vec<String>) { for n in names(p).unwrap_or_default() { let (f, r) = (join(p, &n), join(under, &n)); let d = stat(&f, false).is_some_and(|s| s.mode >> 12 == 4); v.push(r.clone()); if d { all(&f, &r, v); } } }
unsafe fn no(n: isize) -> Result<(), i32> { if n < 0 { Err(-n as i32) } else { Ok(()) } }
unsafe fn make_folder(p: &str, whole: bool) -> Result<(), i32> {
    match no(raw!(83, z(p).as_ptr(), 0o777)) { Err(2) if whole && above(p) != p && !above(p).is_empty() => { make_folder(above(p), true)?; make_folder(p, true) } Err(17) if whole && is_folder(p) => Ok(()), r => r }
}
unsafe fn remove(p: &str) -> Result<(), i32> { if stat(p, false).ok_or(2)?.mode >> 12 == 4 { for n in names(p)? { remove(&join(p, &n))?; } return no(raw!(84, z(p).as_ptr())); } no(raw!(87, z(p).as_ptr())) }
unsafe fn copy(a: &str, b: &str) -> Result<(), i32> {
    let s = stat(a, false).ok_or(2)?;
    if stat(b, false).is_some() { return Err(17); }
    match s.mode >> 12 {
        4 => { make_folder(b, false)?; for n in names(a)? { copy(&join(a, &n), &join(b, &n))?; } }
        10 => { let mut t = [0u8; 4096]; let n = raw!(89, z(a).as_ptr(), t.as_mut_ptr(), 4095).max(0) as usize; return no(raw!(88, z(&String::from_utf8_lossy(&t[..n])).as_ptr(), z(b).as_ptr())); }
        _ => spill(b, &slurp(a)?)?,
    }
    no(raw!(90, z(b).as_ptr(), s.mode & 0o7777))
}
unsafe fn shift(a: &str, b: &str) -> Result<(), i32> { if stat(b, false).is_some() { return Err(17); } match no(raw!(82, z(a).as_ptr(), z(b).as_ptr())) { Err(18) => { copy(a, b)?; remove(a) } r => r } }
unsafe fn went(r: Result<(), i32>, err: *mut Ref, p: &str) -> bool { match r { Ok(()) => true, Err(n) => { failed(err, n, true, p); false } } }
unsafe fn may(p: Ref, how: usize) -> bool { p != 0 && raw!(21, z(&string(p)).as_ptr(), how) == 0 }
unsafe fn place(u: Ref) -> String { string(send!(u, "path")) }

names! {
    NSFileType "NSFileType"; NSFileTypeDirectory "NSFileTypeDirectory"; NSFileTypeRegular "NSFileTypeRegular"; NSFileTypeSymbolicLink "NSFileTypeSymbolicLink"; NSFileTypeUnknown "NSFileTypeUnknown"; NSFileSize "NSFileSize"; NSFileModificationDate "NSFileModificationDate"; NSFileCreationDate "NSFileCreationDate";
    NSFilePosixPermissions "NSFilePosixPermissions"; NSFileSystemFileNumber "NSFileSystemFileNumber"; NSFileSystemNumber "NSFileSystemNumber"; NSFileReferenceCount "NSFileReferenceCount"; NSFileOwnerAccountID "NSFileOwnerAccountID"; NSFileGroupOwnerAccountID "NSFileGroupOwnerAccountID"; NSFileSystemSize "NSFileSystemSize"; NSFileSystemFreeSize "NSFileSystemFreeSize";
}
unsafe fn facts(s: &Stat) -> Ref {
    let r = empty_map();
    if let Some(m) = map(r) {
        let mut put = |k: &'static Fixed, v: Ref| m.put(k as *const _ as Ref, v, 2);
        put(NSFileType, match s.mode >> 12 { 4 => NSFileTypeDirectory, 8 => NSFileTypeRegular, 10 => NSFileTypeSymbolicLink, _ => NSFileTypeUnknown } as *const _ as Ref);
        for (k, v) in [(NSFileSize, s.size), (NSFilePosixPermissions, s.mode as i64 & 0o7777), (NSFileSystemFileNumber, s.inode as i64), (NSFileSystemNumber, s.device as i64), (NSFileReferenceCount, s.links as i64), (NSFileOwnerAccountID, s.owner as i64), (NSFileGroupOwnerAccountID, s.group as i64)] { put(k, number(v)); }
        for k in [NSFileModificationDate, NSFileCreationDate] { put(k, auto(made(Date(s.changed)))); }
    }
    auto(r)
}
/// Le cartelle che il Mac dà ai programmi: `NSSearchPathDirectory`.
fn known(k: usize, where_: usize) -> Vec<String> {
    let n = match k { 1 | 4 => "Applications", 5 => "Library", 6 => "/Users", 8 => "Library/Documentation", 9 => "Documents", 12 => "Desktop", 13 => "Library/Caches", 14 => "Library/Application Support", 15 => "Downloads", 17 => "Movies", 18 => "Music", 19 => "Pictures", 21 => "Public", 22 => "Library/PreferencePanes", 102 => ".Trash", _ => return Vec::new() };
    if n.starts_with('/') { return alloc::vec![n.into()]; }
    let mut v = Vec::new();
    if where_ & 1 != 0 { v.push(join(&home(), n)); }
    if where_ & 2 != 0 && (n.starts_with("Library") || k == 1) { v.push(join("/", n)); }
    if where_ & 8 != 0 && (n.starts_with("Library") || k == 1) { v.push(join("/System", n)); }
    v
}
fn scratch() -> String { let t = unsafe { proc::var(c"TMPDIR") }.unwrap_or("/tmp".into()); if t.ends_with('/') { t } else { t + "/" } }

static mut MANAGER: Ref = 0;
/// L'oggetto unico di una classe.
pub unsafe fn only(p: *mut Ref, c: &'static Pair) -> Ref { if *p == 0 { *p = make(&c.class as *const _ as *mut _, 0); } *p }
class! { NSFileManager: NSObject;
    + "defaultManager"(_c) -> Ref { only(&raw mut MANAGER, &NSFileManager) }
    - "setDelegate:"(_o, _d: Ref) {}
    - "fileExistsAtPath:"(_o, p: Ref) -> bool { p != 0 && stat(&string(p), true).is_some() }
    - "fileExistsAtPath:isDirectory:"(_o, p: Ref, d: *mut bool) -> bool { let s = if p == 0 { None } else { stat(&string(p), true) }; if !d.is_null() { *d = s.as_ref().is_some_and(|s| s.mode >> 12 == 4); } s.is_some() }
    - "isReadableFileAtPath:"(_o, p: Ref) -> bool { may(p, 4) }
    - "isWritableFileAtPath:"(_o, p: Ref) -> bool { may(p, 2) }
    - "isExecutableFileAtPath:"(_o, p: Ref) -> bool { may(p, 1) }
    - "isDeletableFileAtPath:"(_o, p: Ref) -> bool { may(words(above(&string(p))), 2) }
    - "contentsAtPath:"(_o, p: Ref) -> Ref { slurp(&string(p)).map_or(0, |b| auto(made(Data(b)))) }
    - "contentsEqualAtPath:andPath:"(_o, a: Ref, b: Ref) -> bool { slurp(&string(a)).is_ok_and(|x| slurp(&string(b)).is_ok_and(|y| x == y)) }
    - "createFileAtPath:contents:attributes:"(_o, p: Ref, d: Ref, _a: Ref) -> bool { spill(&string(p), data(d)).is_ok() }
    - "contentsOfDirectoryAtPath:error:"(_o, p: Ref, err: *mut Ref) -> Ref { match names(&string(p)) { Ok(v) => auto(listed(v.iter().map(|n| cf::new(n)).collect())), Err(n) => { failed(err, n, false, &string(p)); 0 } } }
    - "directoryContentsAtPath:"(_o, p: Ref) -> Ref { names(&string(p)).map_or(0, |v| auto(listed(v.iter().map(|n| cf::new(n)).collect()))) }
    - "contentsOfDirectoryAtURL:includingPropertiesForKeys:options:error:"(_o, u: Ref, _k: Ref, how: usize, err: *mut Ref) -> Ref { let p = place(u); match names(&p) { Ok(v) => auto(listed(v.iter().filter(|n| how & 4 == 0 || !n.starts_with('.')).map(|n| { let f = join(&p, n); file_url(f.as_bytes(), is_folder(&f)) }).collect())), Err(n) => { failed(err, n, false, &p); 0 } } }
    - "subpathsAtPath:"(_o, p: Ref) -> Ref { let mut v = Vec::new(); all(&string(p), "", &mut v); auto(listed(v.iter().map(|n| cf::new(n)).collect())) }
    - "subpathsOfDirectoryAtPath:error:"(_o, p: Ref, _err: *mut Ref) -> Ref { let mut v = Vec::new(); all(&string(p), "", &mut v); auto(listed(v.iter().map(|n| cf::new(n)).collect())) }
    - "enumeratorAtPath:"(_o, p: Ref) -> Ref { let p = string(p); if !is_folder(&p) { return 0; } let mut v = Vec::new(); all(&p, "", &mut v); let e = walker(&NSDirectoryEnumerator, v.iter().map(|n| words(n)).collect()); keep(e, 3, words(&p)); e }
    - "enumeratorAtURL:includingPropertiesForKeys:options:errorHandler:"(_o, u: Ref, _k: Ref, how: usize, _b: Ref) -> Ref { let p = place(u); let mut v = Vec::new(); if how & 1 != 0 { v = names(&p).unwrap_or_default(); } else { all(&p, "", &mut v); } enumerator(v.iter().filter(|n| how & 4 == 0 || !n.split('/').any(|n| n.starts_with('.'))).map(|n| { let f = join(&p, n); auto(file_url(f.as_bytes(), is_folder(&f))) }).collect()) }
    - "createDirectoryAtPath:withIntermediateDirectories:attributes:error:"(_o, p: Ref, whole: bool, _a: Ref, err: *mut Ref) -> bool { let p = string(p); went(make_folder(&p, whole), err, &p) }
    - "createDirectoryAtPath:attributes:"(_o, p: Ref, _a: Ref) -> bool { make_folder(&string(p), false).is_ok() }
    - "createDirectoryAtURL:withIntermediateDirectories:attributes:error:"(_o, u: Ref, whole: bool, _a: Ref, err: *mut Ref) -> bool { let p = place(u); went(make_folder(&p, whole), err, &p) }
    - "createSymbolicLinkAtPath:withDestinationPath:error:"(_o, p: Ref, to: Ref, err: *mut Ref) -> bool { let p = string(p); went(no(raw!(88, z(&string(to)).as_ptr(), z(&p).as_ptr())), err, &p) }
    - "destinationOfSymbolicLinkAtPath:error:"(_o, p: Ref, err: *mut Ref) -> Ref { let mut b = [0u8; 4096]; let n = raw!(89, z(&string(p)).as_ptr(), b.as_mut_ptr(), 4096); if n < 0 { failed(err, -n as i32, false, &string(p)); return 0; } words(&String::from_utf8_lossy(&b[..n as usize])) }
    - "removeItemAtPath:error:"(_o, p: Ref, err: *mut Ref) -> bool { let p = string(p); went(remove(&p), err, &p) }
    - "removeItemAtURL:error:"(_o, u: Ref, err: *mut Ref) -> bool { let p = place(u); went(remove(&p), err, &p) }
    - "removeFileAtPath:handler:"(_o, p: Ref, _h: Ref) -> bool { remove(&string(p)).is_ok() }
    - "moveItemAtPath:toPath:error:"(_o, a: Ref, b: Ref, err: *mut Ref) -> bool { let b = string(b); went(shift(&string(a), &b), err, &b) }
    - "moveItemAtURL:toURL:error:"(_o, a: Ref, b: Ref, err: *mut Ref) -> bool { let b = place(b); went(shift(&place(a), &b), err, &b) }
    - "copyPath:toPath:handler:"(o, a: Ref, b: Ref, _h: Ref) -> bool { send!(o, "copyItemAtPath:toPath:error:", a, b, 0usize => bool) } - "movePath:toPath:handler:"(o, a: Ref, b: Ref, _h: Ref) -> bool { send!(o, "moveItemAtPath:toPath:error:", a, b, 0usize => bool) }
    - "copyItemAtPath:toPath:error:"(_o, a: Ref, b: Ref, err: *mut Ref) -> bool { let b = string(b); went(copy(&string(a), &b), err, &b) }
    - "copyItemAtURL:toURL:error:"(_o, a: Ref, b: Ref, err: *mut Ref) -> bool { let b = place(b); went(copy(&place(a), &b), err, &b) }
    - "replaceItemAtURL:withItemAtURL:backupItemName:options:resultingItemURL:error:"(_o, a: Ref, b: Ref, _n: Ref, _h: usize, out: *mut Ref, err: *mut Ref) -> bool { if !out.is_null() { *out = a; } let (a, b) = (place(a), place(b)); let _ = remove(&a); went(shift(&b, &a), err, &a) }
    - "trashItemAtURL:resultingItemURL:error:"(_o, u: Ref, out: *mut Ref, err: *mut Ref) -> bool {
        let (p, bin) = (place(u), join(&home(), ".Trash"));
        let _ = make_folder(&bin, true);
        let (n, e) = cut_ext(last(&p));
        let to = (1..).map(|i| join(&bin, &if i == 1 { last(&p).into() } else { alloc::format!("{n} {i}{}{e}", if e.is_empty() { "" } else { "." }) })).find(|t| stat(t, false).is_none()).unwrap_or_default();
        if !went(shift(&p, &to), err, &p) { return false; }
        if !out.is_null() { *out = auto(file_url(to.as_bytes(), is_folder(&to))); }
        true
    }
    - "attributesOfItemAtPath:error:"(_o, p: Ref, err: *mut Ref) -> Ref { match stat(&string(p), false) { Some(s) => facts(&s), None => { failed(err, 2, false, &string(p)); 0 } } }
    - "fileAttributesAtPath:traverseLink:"(_o, p: Ref, follow: bool) -> Ref { stat(&string(p), follow).map_or(0, |s| facts(&s)) }
    - "setAttributes:ofItemAtPath:error:"(_o, a: Ref, p: Ref, err: *mut Ref) -> bool { let p = string(p); let m = at(a, "NSFilePosixPermissions"); if m != 0 { return went(no(raw!(90, z(&p).as_ptr(), int(m))), err, &p); } true }
    - "attributesOfFileSystemForPath:error:"(_o, p: Ref, err: *mut Ref) -> Ref { let mut s = [0u64; 15]; let n = raw!(137, z(&string(p)).as_ptr(), s.as_mut_ptr()); if n < 0 { failed(err, -n as i32, false, &string(p)); return 0; } let r = empty_map(); if let Some(m) = map(r) { m.put(NSFileSystemSize as *const _ as Ref, number((s[1] * s[2]) as i64), 2); m.put(NSFileSystemFreeSize as *const _ as Ref, number((s[1] * s[4]) as i64), 2); } auto(r) }
    - "currentDirectoryPath"(_o) -> Ref { words(&here()) }
    - "changeCurrentDirectoryPath:"(_o, p: Ref) -> bool { raw!(80, z(&string(p)).as_ptr()) == 0 }
    - "displayNameAtPath:"(_o, p: Ref) -> Ref { let p = string(p); let n = last(&p); words(n.strip_suffix(".app").unwrap_or(n)) }
    - "componentsToDisplayForPath:"(_o, p: Ref) -> Ref { send!(p, "pathComponents") }
    - "fileSystemRepresentationWithPath:"(_o, p: Ref) -> *const u8 { send!(p, "UTF8String" => *const u8) }
    - "stringWithFileSystemRepresentation:length:"(_o, p: *const u8, n: usize) -> Ref { words(&String::from_utf8_lossy(core::slice::from_raw_parts(p, n))) }
    - "URLsForDirectory:inDomains:"(_o, k: usize, w: usize) -> Ref { auto(listed(known(k, w).iter().map(|p| file_url(p.as_bytes(), true)).collect())) }
    - "URLForDirectory:inDomain:appropriateForURL:create:error:"(_o, k: usize, w: usize, _u: Ref, new: bool, err: *mut Ref) -> Ref { let p = if k == 99 { scratch() } else { known(k, w).into_iter().next().unwrap_or_default() }; if new && !went(make_folder(&p, true), err, &p) { return 0; } auto(file_url(p.as_bytes(), true)) }
    - "homeDirectoryForCurrentUser"(_o) -> Ref { auto(file_url(home().as_bytes(), true)) }
    - "temporaryDirectory"(_o) -> Ref { auto(file_url(scratch().as_bytes(), true)) }
    - "mountedVolumeURLsIncludingResourceValuesForKeys:options:"(_o, _k: Ref, _h: usize) -> Ref { auto(listed(alloc::vec![file_url(b"/", true)])) }
    - "ubiquityIdentityToken"(_o) -> Ref { 0 }
}
class! { NSDirectoryEnumerator: NSEnumerator, 1 dies walk_die;
    - "fileAttributes"(o) -> Ref { let i = coll::field(o, 2); if i == 0 { return 0; } stat(&join(&string(coll::field(o, 3)), &string(list(coll::field(o, 1)).0[i - 1])), false).map_or(0, |s| facts(&s)) }
    - "directoryAttributes"(o) -> Ref { stat(&string(coll::field(o, 3)), false).map_or(0, |s| facts(&s)) }
    - "skipDescendents"(o) { let (v, i) = (list(coll::field(o, 1)).0, coll::field(o, 2)); if i == 0 { return; } let d = string(v[i - 1]) + "/"; let n = v[i..].iter().take_while(|&&x| string(x).starts_with(&*d)).count(); coll::write(o, 2, i + n); }
    - "skipDescendants"(o) { send!(o, "skipDescendents" => ()) }
}
unsafe extern "C" fn walk_die(o: Ref) { CFRelease(coll::field(o, 3)) }
c! {
    fn NSHomeDirectory() -> Ref { words(&home()) }
    fn NSHomeDirectoryForUser(_u: Ref) -> Ref { words(&home()) }
    fn NSTemporaryDirectory() -> Ref { words(&scratch()) }
    fn NSOpenStepRootDirectory() -> Ref { words("/") }
    fn NSUserName() -> Ref { words(&proc::var(c"USER").unwrap_or("utente".into())) }
    fn NSFullUserName() -> Ref { NSUserName() }
    fn NSSearchPathForDirectoriesInDomains(k: usize, w: usize, tilde: bool) -> Ref { let h = home(); auto(listed(known(k, w).iter().map(|p| match p.strip_prefix(&*h) { Some(r) if !tilde => cf::new(&["~", r].concat()), _ => cf::new(p) }).collect())) }
}

// I pacchetti.
struct Pack { path: String, exe: String, info: Ref, me: Ref, words: BTreeMap<String, Ref> }
static mut PACKS: Vec<(String, Ref)> = Vec::new();
/// Il posto di una cosa dentro al pacchetto: `Contents/Resources`, `Versions/A/Resources`, o la cartella stessa.
fn inner(p: &str, what: &str) -> String { ["Contents", "Versions/Current", ""].iter().map(|m| join(&join(p, m), what)).find(|f| stat(f, true).is_some()).unwrap_or_else(|| join(&join(p, "Contents"), what)) }
unsafe fn pack<'a>(o: Ref) -> &'a mut Pack { &mut *(coll::field(o, 1) as *mut Pack) }
unsafe fn open(p: &str, exe: Option<String>) -> Ref {
    let p = if p.len() > 1 { p.trim_end_matches('/') } else { p };
    let v = &mut *&raw mut PACKS;
    if let Some(e) = v.iter().find(|e| e.0 == p) { return e.1; }
    if !is_folder(p) { return 0; }
    let info = match ["Contents/Info.plist", "Resources/Info.plist", "Versions/Current/Resources/Info.plist", "Info.plist"].iter().map(|f| plist::read(&join(p, f))).find(|&r| matches!(body(r), Dict(_))) { Some(r) => r, None => empty_map() };
    let exe = exe.unwrap_or_else(|| { let n = match at(info, "CFBundleExecutable") { 0 => cut_ext(last(p)).0.into(), n => string(n) }; [join(p, "Contents/MacOS"), join(p, "Versions/Current"), p.into()].iter().map(|d| join(d, &n)).find(|f| stat(f, true).is_some_and(|s| s.mode >> 12 == 8)).unwrap_or_default() });
    let o = make(&raw const NSBundle.class as *mut _, 0);
    coll::write(o, 1, alloc::boxed::Box::into_raw(alloc::boxed::Box::new(Pack { path: p.into(), exe, info, me: o, words: BTreeMap::new() })) as usize);
    v.push((p.into(), o));
    o
}
pub fn own_exe() -> String { let mut b = [0u8; 4096]; let mut n = 4096; unsafe { dyld::_NSGetExecutablePath(b.as_mut_ptr(), &mut n); real(&text(b.as_ptr())) } }
pub unsafe fn main_pack() -> Ref { static mut MAIN: Ref = 0; if MAIN == 0 { let e = own_exe(); let d = above(&e); MAIN = open(d.strip_suffix("/Contents/MacOS").unwrap_or(d), Some(e.clone())); } MAIN }
/// Di chi è il codice a quell'indirizzo.
unsafe fn owner(a: usize) -> Ref {
    let f = dyld::home_of(a);
    if f.is_empty() { return main_pack(); }
    let f = real(&f);
    let mut d = above(&f);
    while d.len() > 1 { if [".framework", ".bundle", ".plugin", ".app"].iter().any(|e| d.ends_with(e)) { return if string(send!(main_pack(), "bundlePath")) == d { main_pack() } else { open(d, None) }; } d = above(d); }
    main_pack()
}
/// Le lingue da provare: quella della persona, poi quella del programma.
unsafe fn tongues(p: &Pack) -> Vec<String> {
    let l = lang();
    let two = l.split(['_', '-']).next().unwrap_or("en");
    let long = |t: &str| match t { "it" => "Italian", "en" => "English", "fr" => "French", "de" => "German", "es" => "Spanish", "ja" => "Japanese", "nl" => "Dutch", _ => "" };
    let dev = match at(p.info, "CFBundleDevelopmentRegion") { 0 => "en".into(), d => string(d) };
    [&*l, &l.replace('_', "-"), two, long(two), &dev, long(&dev), "Base", "en", "English"].iter().filter(|t| !t.is_empty()).map(|t| [t, ".lproj"].concat()).collect()
}
unsafe fn seek(p: &Pack, name: &str, ext: &str, sub: &str, only: &str) -> Option<String> {
    let ext = ext.trim_start_matches('.');
    let n = if ext.is_empty() { name.into() } else { [name, ".", ext].concat() };
    let r = join(&inner(&p.path, "Resources"), sub);
    let mut v = alloc::vec![join(&r, &n)];
    for t in if only.is_empty() { tongues(p) } else { alloc::vec![[only, ".lproj"].concat()] } { v.push(join(&join(&r, &t), &n)); }
    v.push(join(&join(&p.path, sub), &n));
    v.into_iter().find(|f| stat(f, true).is_some())
}
unsafe fn said(p: &mut Pack, k: Ref, v: Ref, table: Ref) -> Ref {
    let t = if table == 0 || string(table).is_empty() { "Localizable".into() } else { string(table) };
    if !p.words.contains_key(&t) { let f = seek(p, &t, "strings", "", "").map_or(0, |f| plist::read(&f)); p.words.insert(t.clone(), f); }
    match CFDictionaryGetValue(p.words[&t], k) { 0 if v == 0 || string(v).is_empty() => k, 0 => v, r => r }
}
unsafe fn or_nil(p: Option<String>) -> Ref { p.map_or(0, |p| words(&p)) }
unsafe fn or_url(p: Option<String>) -> Ref { p.map_or(0, |p| auto(file_url(p.as_bytes(), is_folder(&p)))) }
unsafe fn t(r: Ref) -> String { if r == 0 { String::new() } else { string(r) } }
unsafe fn many(p: &Pack, ext: &str, sub: &str) -> Vec<String> { let r = join(&inner(&p.path, "Resources"), sub); let mut v = Vec::new(); for d in core::iter::once(r.clone()).chain(tongues(p).into_iter().map(|t| join(&r, &t))) { for n in names(&d).unwrap_or_default() { if ext.is_empty() || cut_ext(&n).1 == ext.trim_start_matches('.') { v.push(join(&d, &n)); } } } v }
unsafe fn in_words(p: &mut Pack, k: Ref) -> Ref { let key = string(k); if ["CFBundleName", "CFBundleDisplayName", "NSHumanReadableCopyright"].contains(&&*key) { let l = said(p, k, 0, words("InfoPlist")); if l != k { return l; } } CFDictionaryGetValue(p.info, k) }
unsafe fn start(p: &Pack) -> usize { static mut OPEN: Vec<(String, usize)> = Vec::new(); let v = &mut *&raw mut OPEN; if let Some(e) = v.iter().find(|e| e.0 == p.path) { return e.1; } let h = if main_pack() == p.me { dyld::dlopen(core::ptr::null(), 5) } else { dyld::dlopen(z(&p.exe).as_ptr(), 5) } as usize; if h != 0 { v.push((p.path.clone(), h)); } h }
class! { NSBundle: NSObject, 1;
    + "mainBundle"(_c) -> Ref { main_pack() }
    + "bundleWithPath:"(_c, p: Ref) -> Ref { if p == 0 { 0 } else { open(&real(&string(p)), None) } }
    + "bundleWithURL:"(_c, u: Ref) -> Ref { open(&real(&place(u)), None) }
    + "bundleForClass:"(_c, k: Ref) -> Ref { owner(k) }
    + "bundleWithIdentifier:"(_c, i: Ref) -> Ref { let i = string(i); main_pack(); (*&raw const PACKS).iter().map(|e| e.1).find(|&o| t(at(pack(o).info, "CFBundleIdentifier")) == i).unwrap_or(0) }
    + "allBundles"(_c) -> Ref { main_pack(); listing((*&raw const PACKS).iter().map(|e| e.1).collect::<Vec<_>>()) }
    + "allFrameworks"(_c) -> Ref { listing([]) }
    - "initWithPath:"(o, p: Ref) -> Ref { instead(o, held(open(&real(&string(p)), None))) }
    - "initWithURL:"(o, u: Ref) -> Ref { instead(o, held(open(&real(&place(u)), None))) }
    - "bundlePath"(o) -> Ref { words(&pack(o).path) }
    - "bundleURL"(o) -> Ref { auto(file_url(pack(o).path.as_bytes(), true)) }
    - "resourcePath"(o) -> Ref { words(&inner(&pack(o).path, "Resources")) }
    - "resourceURL"(o) -> Ref { auto(file_url(inner(&pack(o).path, "Resources").as_bytes(), true)) }
    - "executableArchitectures"(_o) -> Ref { listing([number(if arm::on() { 0x0100_000C } else { 0x0100_0007 })]) } - "executablePath"(o) -> Ref { words(&pack(o).exe) }
    - "executableURL"(o) -> Ref { auto(file_url(pack(o).exe.as_bytes(), false)) }
    - "privateFrameworksPath"(o) -> Ref { words(&inner(&pack(o).path, "Frameworks")) }
    - "sharedSupportPath"(o) -> Ref { words(&inner(&pack(o).path, "SharedSupport")) }
    - "builtInPlugInsPath"(o) -> Ref { words(&inner(&pack(o).path, "PlugIns")) }
    - "builtInPlugInsURL"(o) -> Ref { auto(file_url(inner(&pack(o).path, "PlugIns").as_bytes(), true)) }
    - "bundleIdentifier"(o) -> Ref { at(pack(o).info, "CFBundleIdentifier") }
    - "infoDictionary"(o) -> Ref { pack(o).info }
    - "localizedInfoDictionary"(o) -> Ref { pack(o).info }
    - "objectForInfoDictionaryKey:"(o, k: Ref) -> Ref { in_words(pack(o), k) }
    - "pathForResource:ofType:"(o, n: Ref, e: Ref) -> Ref { or_nil(seek(pack(o), &t(n), &t(e), "", "")) }
    - "pathForResource:ofType:inDirectory:"(o, n: Ref, e: Ref, d: Ref) -> Ref { or_nil(seek(pack(o), &t(n), &t(e), &t(d), "")) }
    - "pathForResource:ofType:inDirectory:forLocalization:"(o, n: Ref, e: Ref, d: Ref, l: Ref) -> Ref { or_nil(seek(pack(o), &t(n), &t(e), &t(d), &t(l))) }
    - "URLForResource:withExtension:"(o, n: Ref, e: Ref) -> Ref { or_url(seek(pack(o), &t(n), &t(e), "", "")) }
    - "URLForResource:withExtension:subdirectory:"(o, n: Ref, e: Ref, d: Ref) -> Ref { or_url(seek(pack(o), &t(n), &t(e), &t(d), "")) }
    - "pathForImageResource:"(o, n: Ref) -> Ref { ["", "png", "icns", "tiff", "jpg", "pdf"].iter().find_map(|e| seek(pack(o), &t(n), e, "", "")).map_or(0, |p| words(&p)) }
    - "pathForSoundResource:"(o, n: Ref) -> Ref { ["", "aiff", "wav", "mp3"].iter().find_map(|e| seek(pack(o), &t(n), e, "", "")).map_or(0, |p| words(&p)) }
    - "pathForAuxiliaryExecutable:"(o, n: Ref) -> Ref { let f = join(above(&pack(o).exe), &t(n)); if stat(&f, true).is_some() { words(&f) } else { 0 } }
    - "pathsForResourcesOfType:inDirectory:"(o, e: Ref, d: Ref) -> Ref { auto(listed(many(pack(o), &t(e), &t(d)).iter().map(|p| cf::new(p)).collect())) }
    - "URLsForResourcesWithExtension:subdirectory:"(o, e: Ref, d: Ref) -> Ref { auto(listed(many(pack(o), &t(e), &t(d)).iter().map(|p| file_url(p.as_bytes(), false)).collect())) }
    - "localizedStringForKey:value:table:"(o, k: Ref, v: Ref, n: Ref) -> Ref { said(pack(o), k, v, n) }
    - "localizations"(o) -> Ref { auto(listed(many(pack(o), "lproj", "").iter().map(|p| cf::new(cut_ext(last(p)).0)).collect())) }
    - "preferredLocalizations"(o) -> Ref { let p = pack(o); let r = inner(&p.path, "Resources"); let v: Vec<Ref> = tongues(p).iter().filter(|t| *t != "Base.lproj" && is_folder(&join(&r, t))).take(1).map(|t| cf::new(cut_ext(t).0)).collect(); auto(listed(if v.is_empty() { alloc::vec![cf::new("en")] } else { v })) }
    - "developmentLocalization"(o) -> Ref { at(pack(o).info, "CFBundleDevelopmentRegion") }
    - "principalClass"(o) -> Ref { start(pack(o)); match at(pack(o).info, "NSPrincipalClass") { 0 => 0, n => named(string(n).as_bytes()) as Ref } }
    - "classNamed:"(o, n: Ref) -> Ref { start(pack(o)); named(string(n).as_bytes()) as Ref }
    - "load"(o) -> bool { start(pack(o)) != 0 }
    - "loadAndReturnError:"(o, err: *mut Ref) -> bool { if start(pack(o)) != 0 { return true; } oops(err, 3587, &pack(o).path); false }
    - "preflightAndReturnError:"(o, _err: *mut Ref) -> bool { stat(&pack(o).exe, true).is_some() }
    - "isLoaded"(o) -> bool { main_pack() == o }
    - "unload"(_o) -> bool { false }
    - "appStoreReceiptURL"(o) -> Ref { auto(file_url(join(&pack(o).path, "Contents/_MASReceipt/receipt").as_bytes(), false)) }
    - "retain"(o) -> Ref { o }
    - "release"(_o) {}
    - "autorelease"(o) -> Ref { o }
}
unsafe fn give_url(p: Option<String>) -> Ref { p.map_or(0, |p| file_url(p.as_bytes(), is_folder(&p))) }
names! { kCFBundleInfoDictionaryVersionKey "CFBundleInfoDictionaryVersion"; kCFBundleDevelopmentRegionKey "CFBundleDevelopmentRegion"; kCFBundleLocalizationsKey "CFBundleLocalizations"; }
c! {
    fn CFBundleGetMainBundle() -> Ref { main_pack() }
    fn CFBundleGetTypeID() -> usize { 36 }
    fn CFBundleCreate(_a: usize, u: Ref) -> Ref { open(&real(&String::from_utf8_lossy(&path(u))), None) }
    fn CFBundleGetBundleWithIdentifier(i: Ref) -> Ref { send!(&raw const NSBundle as Ref, "bundleWithIdentifier:", i) }
    fn CFBundleGetAllBundles() -> Ref { send!(&raw const NSBundle as Ref, "allBundles") }
    fn CFBundleCopyBundleURL(b: Ref) -> Ref { file_url(pack(b).path.as_bytes(), true) }
    fn CFBundleCopyExecutableURL(b: Ref) -> Ref { file_url(pack(b).exe.as_bytes(), false) }
    fn CFBundleCopyResourcesDirectoryURL(b: Ref) -> Ref { file_url(inner(&pack(b).path, "Resources").as_bytes(), true) }
    fn CFBundleCopyPrivateFrameworksURL(b: Ref) -> Ref { file_url(inner(&pack(b).path, "Frameworks").as_bytes(), true) }
    fn CFBundleCopySharedSupportURL(b: Ref) -> Ref { file_url(inner(&pack(b).path, "SharedSupport").as_bytes(), true) }
    fn CFBundleCopySupportFilesDirectoryURL(b: Ref) -> Ref { file_url(join(&pack(b).path, "Contents").as_bytes(), true) }
    fn CFBundleCopyBuiltInPlugInsURL(b: Ref) -> Ref { file_url(inner(&pack(b).path, "PlugIns").as_bytes(), true) }
    fn CFBundleCopyAuxiliaryExecutableURL(b: Ref, n: Ref) -> Ref { let f = join(above(&pack(b).exe), &string(n)); if stat(&f, true).is_some() { file_url(f.as_bytes(), false) } else { 0 } }
    fn CFBundleCopyResourceURL(b: Ref, n: Ref, e: Ref, d: Ref) -> Ref { give_url(seek(pack(b), &t(n), &t(e), &t(d), "")) }
    fn CFBundleCopyResourceURLForLocalization(b: Ref, n: Ref, e: Ref, d: Ref, l: Ref) -> Ref { give_url(seek(pack(b), &t(n), &t(e), &t(d), &t(l))) }
    fn CFBundleCopyResourceURLsOfType(b: Ref, e: Ref, d: Ref) -> Ref { listed(many(pack(b), &t(e), &t(d)).iter().map(|p| file_url(p.as_bytes(), false)).collect()) }
    fn CFBundleCopyLocalizedString(b: Ref, k: Ref, v: Ref, n: Ref) -> Ref { held(said(pack(b), k, v, n)) }
    fn CFBundleCopyBundleLocalizations(b: Ref) -> Ref { held(send!(b, "localizations")) }
    fn CFBundleCopyPreferredLocalizationsFromArray(l: Ref) -> Ref { let v = things(l); let want = lang(); let two: String = want.split('_').next().unwrap_or("en").into(); listed(v.iter().copied().find(|&x| string(x) == want).or_else(|| v.iter().copied().find(|&x| string(x).starts_with(&two))).or(v.first().copied()).map(|x| held(x)).into_iter().collect()) }
    fn CFBundleCopyLocalizationsForPreferences(l: Ref, _p: Ref) -> Ref { CFBundleCopyPreferredLocalizationsFromArray(l) }
    fn CFBundleGetIdentifier(b: Ref) -> Ref { at(pack(b).info, "CFBundleIdentifier") }
    fn CFBundleGetDevelopmentRegion(b: Ref) -> Ref { at(pack(b).info, "CFBundleDevelopmentRegion") }
    fn CFBundleGetInfoDictionary(b: Ref) -> Ref { pack(b).info }
    fn CFBundleGetLocalInfoDictionary(b: Ref) -> Ref { pack(b).info }
    fn CFBundleGetValueForInfoDictionaryKey(b: Ref, k: Ref) -> Ref { in_words(pack(b), k) }
    fn CFBundleGetVersionNumber(b: Ref) -> u32 { let v = t(at(pack(b).info, "CFBundleVersion")); let mut n = v.split('.').map(|p| p.parse::<u32>().unwrap_or(0)); let mut n = || n.next().unwrap_or(0); (n() / 10 * 16 + n() % 10) << 24 | n() << 20 | n() << 16 | 0x8000 }
    fn CFBundleGetPackageInfo(_b: Ref, a: *mut u32, c: *mut u32) { if !a.is_null() { *a = 0x4150_504C; } if !c.is_null() { *c = 0x3F3F_3F3F; } }
    fn CFBundleCopyInfoDictionaryForURL(u: Ref) -> Ref { let r = plist::read(&String::from_utf8_lossy(&path(u))); if r != 0 { return r; } let b = CFBundleCreate(0, u); if b == 0 { 0 } else { held(pack(b).info) } }
    fn CFBundleLoadExecutable(b: Ref) -> bool { start(pack(b)) != 0 }
    fn CFBundleIsExecutableLoaded(b: Ref) -> bool { start(pack(b)) != 0 }
    fn CFBundleUnloadExecutable(_b: Ref) {}
    fn CFBundleGetFunctionPointerForName(b: Ref, n: Ref) -> usize { let h = start(pack(b)); if h == 0 { return 0; } dyld::dlsym(h as isize, z(&string(n)).as_ptr()) as usize }
    fn CFBundleGetDataPointerForName(b: Ref, n: Ref) -> usize { CFBundleGetFunctionPointerForName(b, n) }
    fn CFCopyHomeDirectoryURL() -> Ref { file_url(home().as_bytes(), true) }
    fn CFURLResourceIsReachable(u: Ref, _e: *mut Ref) -> bool { stat(&String::from_utf8_lossy(&path(u)), true).is_some() }
}

// Le preferenze: un elenco per programma, in `~/Library/Preferences`.
static mut KEPT: BTreeMap<String, (Ref, bool)> = BTreeMap::new();
static mut BEHIND: Ref = 0;
static PREFS: thread::Lock = thread::Lock::new();
unsafe fn app_id(a: Ref) -> String {
    let k = t(a);
    match &*k { "kCFPreferencesAnyApplication" => ".GlobalPreferences".into(), "" | "kCFPreferencesCurrentApplication" => match at(pack(main_pack()).info, "CFBundleIdentifier") { 0 => last(&own_exe()).into(), i => string(i) }, _ => k }
}
fn prefs_file(id: &str) -> String { join(&home(), &["Library/Preferences/", id, ".plist"].concat()) }
unsafe fn prefs(id: &str) -> Ref {
    let v = &mut *&raw mut KEPT;
    if !v.contains_key(id) {
        let r = plist::read(&prefs_file(id));
        v.insert(id.into(), (if matches!(body(r), Dict(_)) { r } else { empty_map() }, false));
    }
    v[id].0
}
unsafe fn set_pref(id: &str, k: Ref, x: Ref) {
    let d = prefs(id);
    let old = CFDictionaryGetValue(d, k);
    if old == x || old != 0 && x != 0 && CFEqual(old, x) != 0 { return; }
    let k = CFStringCreateCopy(0, k);
    if x == 0 { CFDictionaryRemoveValue(d, k); } else { let x = plist::deep(x); CFDictionarySetValue(d, k, x); CFRelease(x); }
    CFRelease(k);
    if let Some(e) = (*&raw mut KEPT).get_mut(id) { e.1 = true; }
    static mut HOOKED: bool = false;
    if !HOOKED { HOOKED = true; stdlib::atexit(save as *const () as usize); }
}
/// Scrive su disco quello che è cambiato.
pub unsafe extern "C" fn save() {
    PREFS.take();
    for (id, e) in (*&raw mut KEPT).iter_mut().filter(|e| e.1.1) { let f = prefs_file(id); let _ = make_folder(above(&f), true); let _ = spill(&f, &plist::write(e.0)); e.1 = false; }
    PREFS.leave();
}
unsafe fn built_in(k: &str) -> Ref { match k { "AppleLanguages" => auto(CFLocaleCopyPreferredLanguages()), "AppleLocale" => words(&lang()), "NSInterfaceStyle" => words("macintosh"), _ => 0 } }
/// Da una lista di posti, il primo che la sa.
unsafe fn pref(id: &str, k: Ref) -> Ref {
    if k == 0 { return 0; }
    PREFS.take();
    let mut r = CFDictionaryGetValue(prefs(id), k);
    if r == 0 { r = CFDictionaryGetValue(prefs(".GlobalPreferences"), k); }
    PREFS.leave();
    if r == 0 && BEHIND != 0 { r = CFDictionaryGetValue(BEHIND, k); }
    if r == 0 { built_in(&string(k)) } else { r }
}
unsafe fn change(id: &str, k: Ref, x: Ref) { PREFS.take(); set_pref(id, k, x); PREFS.leave(); notes::tell("NSUserDefaultsDidChangeNotification", MINE, 0); }
unsafe fn yes(r: Ref) -> bool { if r == 0 { false } else { send!(r, "boolValue" => bool) } }
unsafe fn own(o: Ref) -> String { match coll::field(o, 1) { 0 => app_id(0), n => string(n) } }
static mut MINE: Ref = 0;
class! { NSUserDefaults: NSObject, 1;
    + "standardUserDefaults"(_c) -> Ref { only(&raw mut MINE, &NSUserDefaults) }
    + "resetStandardUserDefaults"(_c) {}
    - "initWithSuiteName:"(o, n: Ref) -> Ref { coll::keep(o, 1, n); o }
    - "registerDefaults:"(_o, d: Ref) { if BEHIND == 0 { BEHIND = empty_map(); } send!(BEHIND, "addEntriesFromDictionary:", d => ()) }
    - "objectForKey:"(o, k: Ref) -> Ref { objc_autorelease(held(pref(&own(o), k))) }
    - "valueForKey:"(o, k: Ref) -> Ref { objc_autorelease(held(pref(&own(o), k))) }
    - "stringForKey:"(o, k: Ref) -> Ref { let r = pref(&own(o), k); if is_kind(r, &NSString.class) { objc_autorelease(held(r)) } else if is_kind(r, &NSNumber.class) { words(&shown(r)) } else { 0 } }
    - "arrayForKey:"(o, k: Ref) -> Ref { let r = pref(&own(o), k); if is_kind(r, &NSArray.class) { objc_autorelease(held(r)) } else { 0 } }
    - "stringArrayForKey:"(o, k: Ref) -> Ref { let r = pref(&own(o), k); if is_kind(r, &NSArray.class) { objc_autorelease(held(r)) } else { 0 } }
    - "dictionaryForKey:"(o, k: Ref) -> Ref { let r = pref(&own(o), k); if is_kind(r, &NSDictionary.class) { objc_autorelease(held(r)) } else { 0 } }
    - "dataForKey:"(o, k: Ref) -> Ref { let r = pref(&own(o), k); if is_kind(r, &NSData.class) { objc_autorelease(held(r)) } else { 0 } }
    - "URLForKey:"(o, k: Ref) -> Ref { match pref(&own(o), k) { 0 => 0, r => send!(&raw const NSURL as Ref, "fileURLWithPath:", r) } }
    - "boolForKey:"(o, k: Ref) -> bool { yes(pref(&own(o), k)) }
    - "integerForKey:"(o, k: Ref) -> isize { match pref(&own(o), k) { 0 => 0, r => send!(r, "integerValue" => isize) } }
    - "floatForKey:"(o, k: Ref) -> f32 { match pref(&own(o), k) { 0 => 0.0, r => send!(r, "floatValue" => f32) } }
    - "doubleForKey:"(o, k: Ref) -> f64 { match pref(&own(o), k) { 0 => 0.0, r => send!(r, "doubleValue" => f64) } }
    - "setObject:forKey:"(o, v: Ref, k: Ref) { change(&own(o), k, v) }
    - "setValue:forKey:"(o, v: Ref, k: Ref) { change(&own(o), k, v) }
    - "setBool:forKey:"(o, v: bool, k: Ref) { change(&own(o), k, if v { kCFBooleanTrue as Ref } else { kCFBooleanFalse as Ref }) }
    - "setInteger:forKey:"(o, v: isize, k: Ref) { change(&own(o), k, number(v as i64)) }
    - "setFloat:forKey:"(o, v: f32, k: Ref) { change(&own(o), k, auto(made(Real(v as f64, 5)))) }
    - "setDouble:forKey:"(o, v: f64, k: Ref) { change(&own(o), k, auto(made(Real(v, 6)))) }
    - "setURL:forKey:"(o, u: Ref, k: Ref) { change(&own(o), k, send!(u, "path")) }
    - "removeObjectForKey:"(o, k: Ref) { change(&own(o), k, 0) }
    - "synchronize"(_o) -> bool { save(); true }
    - "dictionaryRepresentation"(o) -> Ref { let r = auto(empty_map()); if BEHIND != 0 { send!(r, "addEntriesFromDictionary:", BEHIND => ()); } send!(r, "addEntriesFromDictionary:", prefs(".GlobalPreferences") => ()); send!(r, "addEntriesFromDictionary:", prefs(&own(o)) => ()); r }
    - "persistentDomainForName:"(_o, n: Ref) -> Ref { let d = prefs(&match &*string(n) { "NSGlobalDomain" => ".GlobalPreferences".into(), n => String::from(n) }); objc_autorelease(send!(d, "copy")) }
    - "setPersistentDomain:forName:"(_o, d: Ref, n: Ref) { let n = string(n); let (gone, new) = (things(prefs(&n)), things(d)); for k in gone { set_pref(&n, held(k), 0); } for k in new { set_pref(&n, k, CFDictionaryGetValue(d, k)); } }
    - "removePersistentDomainForName:"(_o, n: Ref) { let n = string(n); for k in things(prefs(&n)) { set_pref(&n, held(k), 0); } }
    - "volatileDomainForName:"(_o, _n: Ref) -> Ref { auto(empty_map()) }
    - "setVolatileDomain:forName:"(_o, _d: Ref, _n: Ref) {}
    - "addSuiteNamed:"(_o, _n: Ref) {}
    - "removeSuiteNamed:"(_o, _n: Ref) {}
}
names! { NSGlobalDomain "NSGlobalDomain"; NSArgumentDomain "NSArgumentDomain"; NSRegistrationDomain "NSRegistrationDomain"; NSUserDefaultsDidChangeNotification "NSUserDefaultsDidChangeNotification"; }
c! {
    fn CFPreferencesCopyAppValue(k: Ref, a: Ref) -> Ref { held(pref(&app_id(a), k)) }
    fn CFPreferencesCopyValue(k: Ref, a: Ref, _u: Ref, _h: Ref) -> Ref { PREFS.take(); let r = held(CFDictionaryGetValue(prefs(&app_id(a)), k)); PREFS.leave(); if r == 0 && app_id(a) == ".GlobalPreferences" { held(built_in(&string(k))) } else { r } }
    fn CFPreferencesCopyMultiple(l: Ref, a: Ref, _u: Ref, _h: Ref) -> Ref { let d = prefs(&app_id(a)); if l == 0 { return send!(d, "mutableCopy"); } let r = empty_map(); for k in things(l) { let v = CFDictionaryGetValue(d, k); if v != 0 { CFDictionarySetValue(r, k, v); } } r }
    fn CFPreferencesCopyKeyList(a: Ref, _u: Ref, _h: Ref) -> Ref { let v = things(prefs(&app_id(a))); if v.is_empty() { 0 } else { listed(v.into_iter().map(|k| held(k)).collect()) } }
    fn CFPreferencesGetAppBooleanValue(k: Ref, a: Ref, ok: *mut u8) -> u8 { let r = pref(&app_id(a), k); if !ok.is_null() { *ok = (r != 0) as u8; } yes(r) as u8 }
    fn CFPreferencesGetAppIntegerValue(k: Ref, a: Ref, ok: *mut u8) -> isize { let r = pref(&app_id(a), k); if !ok.is_null() { *ok = (r != 0) as u8; } if r == 0 { 0 } else { send!(r, "integerValue" => isize) } }
    fn CFPreferencesSetAppValue(k: Ref, v: Ref, a: Ref) { PREFS.take(); set_pref(&app_id(a), k, v); PREFS.leave() }
    fn CFPreferencesSetValue(k: Ref, v: Ref, a: Ref, _u: Ref, _h: Ref) { CFPreferencesSetAppValue(k, v, a) }
    fn CFPreferencesSetMultiple(set: Ref, cut: Ref, a: Ref, _u: Ref, _h: Ref) { for k in things(set) { CFPreferencesSetAppValue(k, CFDictionaryGetValue(set, k), a); } for k in things(cut) { CFPreferencesSetAppValue(k, 0, a); } }
    fn CFPreferencesAppSynchronize(_a: Ref) -> u8 { save(); 1 }
    fn CFPreferencesSynchronize(_a: Ref, _u: Ref, _h: Ref) -> u8 { save(); 1 }
    fn CFPreferencesAppValueIsForced(_k: Ref, _a: Ref) -> bool { false }
}

// Che cosa si sa di un file, chiesto al suo indirizzo.
unsafe fn trait_of(p: &str, k: &str) -> Ref {
    let Some(s) = stat(p, true).or_else(|| stat(p, false)) else { return 0 };
    let yes = |b: bool| held(if b { kCFBooleanTrue } else { kCFBooleanFalse } as Ref);
    let room = |i: usize| { let mut s = [0u64; 15]; raw!(137, z(p).as_ptr(), s.as_mut_ptr()); made(Int((s[1] * s[i]) as i64, 4)) };
    let kind = s.mode >> 12;
    let n = last(p);
    match k.trim_start_matches("kCF").trim_start_matches("NS").trim_start_matches("URL").trim_end_matches("Key") {
        "IsDirectory" => yes(kind == 4), "IsRegularFile" => yes(kind == 8), "IsSymbolicLink" | "IsAliasFile" => yes(stat(p, false).is_some_and(|s| s.mode >> 12 == 10)), "IsHidden" => yes(n.starts_with('.')), "HasHiddenExtension" => yes(false),
        "IsPackage" => yes(kind == 4 && [".app", ".bundle", ".framework"].iter().any(|e| n.ends_with(e))), "IsVolume" => yes(p == "/"), "IsReadable" => yes(raw!(21, z(p).as_ptr(), 4) == 0), "IsWritable" => yes(raw!(21, z(p).as_ptr(), 2) == 0), "IsExecutable" => yes(raw!(21, z(p).as_ptr(), 1) == 0),
        "Name" => new(n), "LocalizedName" => new(n.strip_suffix(".app").unwrap_or(n)), "VolumeName" | "VolumeLocalizedName" => new("HaikuOS"), "FileSize" | "TotalFileSize" | "FileAllocatedSize" | "TotalFileAllocatedSize" => made(Int(s.size, 4)),
        "ContentModificationDate" | "CreationDate" | "ContentAccessDate" | "AttributeModificationDate" => made(Date(s.changed)), "VolumeURL" => file_url(b"/", true), "ParentDirectory" => file_url(above(p).as_bytes(), true),
        "VolumeTotalCapacity" => room(2), "VolumeAvailableCapacity" | "VolumeAvailableCapacityForImportantUsage" => room(4), "VolumeIsReadOnly" => yes(false), "VolumeIsLocal" => yes(true), _ => 0,
    }
}
unsafe fn traits_of(p: &str, keys: Ref) -> Ref { let r = empty_map(); for k in things(keys) { let v = trait_of(p, &string(k)); if v != 0 { CFDictionarySetValue(r, k, v); CFRelease(v); } } r }
unsafe fn spot(u: Ref) -> String { String::from_utf8_lossy(&path(u)).into_owned() }
more! { NSURL;
    - "getResourceValue:forKey:error:"(o, to: *mut Ref, k: Ref, err: *mut Ref) -> bool { let p = spot(o); if stat(&p, false).is_none() { failed(err, 2, false, &p); return false; } let v = trait_of(&p, &string(k)); if !to.is_null() { *to = auto(v); } true }
    - "resourceValuesForKeys:error:"(o, k: Ref, err: *mut Ref) -> Ref { let p = spot(o); if stat(&p, false).is_none() { failed(err, 2, false, &p); return 0; } traits_of(&p, k) }
    - "setResourceValue:forKey:error:"(_o, _v: Ref, _k: Ref, _e: *mut Ref) -> bool { true }
    - "checkResourceIsReachableAndReturnError:"(o, err: *mut Ref) -> bool { let p = spot(o); let y = stat(&p, true).is_some(); if !y { failed(err, 2, false, &p); } y }
}
c! {
    fn CFURLCopyResourcePropertyForKey(u: Ref, k: Ref, to: *mut Ref, err: *mut Ref) -> u8 { let p = spot(u); if stat(&p, false).is_none() { failed(err, 2, false, &p); return 0; } if !to.is_null() { *to = trait_of(&p, &string(k)); } 1 }
    fn CFURLCopyResourcePropertiesForKeys(u: Ref, k: Ref, _err: *mut Ref) -> Ref { held(traits_of(&spot(u), k)) }
    fn CFURLEnumeratorCreateForMountedVolumes(_a: usize, _o: usize, _k: Ref) -> Ref { held(crate::coll::enumerator([file_url(b"/", true)].into())) }
    fn CFURLEnumeratorGetNextURL(e: Ref, u: *mut Ref, _err: *mut Ref) -> isize { let n = send!(e, "nextObject"); if n == 0 { return 2; } *u = n; 1 }
    fn CFBundleGetPackageInfoInDirectory(_u: Ref, k: *mut u32, w: *mut u32) -> u8 { if !k.is_null() { (*k, *w) = (0x4150_504C, 0x3F3F_3F3F); } 0 }
    fn CFLocaleCopyDisplayNameForPropertyValue(_l: Ref, _k: Ref, v: Ref) -> Ref { held(v) }
}

/// Un file, o dei dati, letti un pezzo alla volta (`NSInputStream`, che è anche `CFReadStream`).
#[derive(Default)]
struct Flow { path: String, bytes: Option<Vec<u8>>, at: usize, state: isize }
unsafe fn flow<'a>(o: Ref) -> &'a mut Flow { state::<Flow>(o, 1) }
unsafe extern "C" fn gone_flow(o: Ref) { lose::<Flow>(o, 1) }
class! { NSInputStream: NSObject, 1 dies gone_flow;
    + "inputStreamWithFileAtPath:"(c, p: Ref) -> Ref { objc_autorelease(send!(objc_alloc(c), "initWithFileAtPath:", p)) } + "inputStreamWithData:"(c, d: Ref) -> Ref { objc_autorelease(send!(objc_alloc(c), "initWithData:", d)) } + "inputStreamWithURL:"(c, u: Ref) -> Ref { objc_autorelease(send!(objc_alloc(c), "initWithURL:", u)) }
    - "initWithFileAtPath:"(o, p: Ref) -> Ref { flow(o).path = string(p); o } - "initWithURL:"(o, u: Ref) -> Ref { flow(o).path = string(send!(u, "path")); o } - "initWithData:"(o, d: Ref) -> Ref { flow(o).bytes = Some(cf::data(d).to_vec()); o }
    - "open"(o) { let f = flow(o); if f.bytes.is_none() { f.bytes = slurp(&f.path).ok(); } f.state = if f.bytes.is_some() { 2 } else { 7 }; }
    - "close"(o) { flow(o).state = 6; }
    - "read:maxLength:"(o, to: *mut u8, n: usize) -> isize { let f = flow(o); let (2 | 5, Some(b)) = (f.state, &f.bytes) else { return -1 }; let k = n.min(b.len() - f.at); core::ptr::copy_nonoverlapping(b.as_ptr().add(f.at), to, k); f.at += k; if k == 0 && n > 0 { f.state = 5; } k as isize }
    - "hasBytesAvailable"(o) -> bool { flow(o).state == 2 } - "streamStatus"(o) -> isize { flow(o).state } - "streamError"(_o) -> Ref { 0 } - "setDelegate:"(_o, _d: Ref) {} - "delegate"(_o) -> Ref { 0 }
    - "scheduleInRunLoop:forMode:"(_o, _l: Ref, _m: Ref) {} - "removeFromRunLoop:forMode:"(_o, _l: Ref, _m: Ref) {} - "propertyForKey:"(_o, _k: Ref) -> Ref { 0 } - "setProperty:forKey:"(_o, _v: Ref, _k: Ref) -> bool { false }
}
c! {
    fn CFReadStreamCreateWithFile(_a: usize, u: Ref) -> Ref { send!(objc_alloc(&raw const NSInputStream as Ref), "initWithURL:", u) }
    fn CFReadStreamOpen(o: Ref) -> bool { if o == 0 { return false; } send!(o, "open" => ()); flow(o).state == 2 }
    fn CFReadStreamRead(o: Ref, to: *mut u8, n: isize) -> isize { if o == 0 { return -1; } send!(o, "read:maxLength:", to, n => isize) }
    fn CFReadStreamClose(o: Ref) { if o != 0 { send!(o, "close" => ()) } }
    fn CFReadStreamGetStatus(o: Ref) -> isize { if o == 0 { 7 } else { flow(o).state } }
    fn CFReadStreamHasBytesAvailable(o: Ref) -> bool { o != 0 && flow(o).state == 2 }
}
