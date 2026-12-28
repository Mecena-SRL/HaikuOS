//! Le cartelle come le mostra Esplora file (`IShellFolder`), per i programmi che ne fanno un albero: in cima la cartella della persona
//! e il computer, che contiene il disco, e da lì in giù quelle vere. Un posto è un elenco di pezzi (`ITEMIDLIST`), fatti come in `apps/hcrt/src/shell.rs`.
use crate::files::{attr, expand, join, last, DIR};
use crate::shell::*;
use crate::*;

const I_FOLDER: Guid = guid(0x0002_14E6, 0, 0, 0xC000_0000_0000_0046);
const I_NAMES: Guid = guid(0x0002_14F2, 0, 0, 0xC000_0000_0000_0046);
const NO_FILE: i32 = 0x8007_0002u32 as i32;
const WRONG: i32 = 0x8007_0057u32 as i32;
const SIGN: u16 = 0x484B;
/// «Questo computer», col nome che ha su Windows.
const PC: &str = "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}";
fn pc(p: &[u16]) -> bool { p.starts_with(&[58, 58]) }

#[link(name = "shell32")]
extern "system" {
    fn SHGetFolderPathW(h: usize, id: u32, t: usize, f: u32, o: *mut u16) -> i32;
}
#[link(name = "ole32")]
extern "system" {
    fn CoTaskMemFree(p: *mut u8);
}

/// Vero se `id` è una faccia di quell'oggetto.
pub fn is(id: Guid, w: &What) -> bool { matches!((id, w), (I_FOLDER, What::Folder(_)) | (I_NAMES, What::Names(..))) }

/// Il nome del primo pezzo; vuoto alla fine.
unsafe fn first<'a>(p: *const u16) -> &'a [u16] {
    if p.is_null() || *p < 8 || *p.add(1) != SIGN { &[] } else { core::slice::from_raw_parts(p.add(2), *p as usize / 2 - 3) }
}
unsafe fn next(p: *const u16) -> *const u16 { p.add(*p as usize / 2) }
/// Quanti byte, con la fine.
unsafe fn size(p: *const u16) -> usize {
    let mut q = p;
    while !q.is_null() && *q != 0 { q = next(q); }
    q as usize - p as usize + if p.is_null() { 0 } else { 2 }
}
/// `a` e poi `b`.
unsafe fn glue(a: *const u16, b: *const u16) -> *mut u16 {
    let (n, m) = (size(a).saturating_sub(2) / 2, size(b) / 2);
    let p = CoTaskMemAlloc(2 * (n + m).max(1)) as *mut u16;
    if !p.is_null() {
        *p.add((n + m).max(1) - 1) = 0;
        core::ptr::copy_nonoverlapping(a, p, n);
        core::ptr::copy_nonoverlapping(b, p.add(n), m);
    }
    p
}
/// Un nome da solo; quello della cartella della persona è tutto il suo percorso.
unsafe fn item(t: &[u16]) -> *mut u16 {
    let v = [&[2 * t.len() as u16 + 6, SIGN], t, &[0, 0]].concat();
    glue(core::ptr::null(), v.as_ptr())
}
/// Il percorso di `p` visto dalla cartella `o`; vuoto è la cima.
unsafe fn full(o: This, mut p: *const u16) -> Vec<u16> {
    let mut v = if o.is_null() { Vec::new() } else { match &(*o).what { What::Folder(p) => p.clone(), _ => Vec::new() } };
    while !first(p).is_empty() {
        let t = first(p);
        v = if v.is_empty() || t.contains(&58) { t.to_vec() } else { join(&v, t) };
        p = next(p);
    }
    v
}
unsafe fn inside(p: &[u16]) -> Vec<(Vec<u16>, bool)> {
    if pc(p) { return alloc::vec![([67, 58, 92].to_vec(), true)]; }
    if !p.is_empty() { return expand(&join(p, &[42])); }
    let mut b = [0u16; 260];
    SHGetFolderPathW(0, 0x28, 0, 0, b.as_mut_ptr());
    [units(b.as_ptr()).to_vec(), PC.encode_utf16().collect()].into_iter().filter(|p| !p.is_empty()).map(|p| (p, true)).collect()
}
/// `SFGAO_…`: che cos'è, e se dentro ha altre cartelle quando `mask` lo chiede.
unsafe fn about(p: &[u16], mask: u32) -> u32 {
    let top = p.is_empty() || pc(p);
    let dir = top || attr(p).is_some_and(|a| a & DIR != 0);
    let more = dir && mask & 0x8000_0000 != 0 && inside(p).iter().any(|x| x.1);
    (if top { 0 } else { 0x4000_0000 }) | (if dir { 0x3080_0008 } else { 0x40_0000 }) | (if top || last(p).is_empty() { 0 } else { 0x177 }) | (more as u32) << 31
}
unsafe fn give(w: What, id: *const Guid, out: *mut This) -> i32 {
    let o = new(w);
    let r = query(o, id, out);
    release(o);
    r
}
/// Quale viene prima, pezzo per pezzo.
unsafe fn order(mut a: *const u16, mut b: *const u16) -> core::cmp::Ordering {
    loop {
        let (x, y) = (first(a), first(b));
        match lower(x).cmp(&lower(y)) { core::cmp::Ordering::Equal if !x.is_empty() => (a, b) = (next(a), next(b)), r => return r }
    }
}

pub unsafe extern "system" fn parse(o: This, _h: Hwnd, _b: usize, t: *const u16, eaten: *mut u32, out: *mut *mut u16, a: *mut u32) -> i32 {
    let p = ILCreateFromPathW(t) as *mut u16;
    *out = p;
    let v = full(o, p);
    if v.is_empty() || attr(&v).is_none() { CoTaskMemFree(p as _); *out = core::ptr::null_mut(); return NO_FILE; }
    if !eaten.is_null() { *eaten = units(t).len() as u32; }
    if !a.is_null() { *a &= about(&v, *a); }
    0
}
pub unsafe extern "system" fn children(o: This, _h: Hwnd, f: u32, out: *mut This) -> i32 {
    let p = full(o, core::ptr::null());
    let v = inside(&p).into_iter().filter(|x| f & if x.1 { 0x20 } else { 0x40 } != 0).map(|(q, _)| if p.is_empty() || pc(&p) { q } else { last(&q).to_vec() }).collect();
    *out = new(What::Names(v, 0));
    0
}
pub unsafe extern "system" fn bind(o: This, p: *const u16, _b: usize, id: *const Guid, out: *mut This) -> i32 {
    *out = core::ptr::null_mut();
    // Come Windows: una cartella non si apre da sé stessa, e chi ci prova conta sul no.
    if first(p).is_empty() { return WRONG; }
    let v = full(o, p);
    if about(&v, 0) & 0x2000_0000 == 0 { return NO_FILE; }
    give(What::Folder(v), id, out)
}
pub unsafe extern "system" fn sort(_o: This, _how: isize, a: *const u16, b: *const u16) -> i32 { order(a, b) as i32 & 0xFFFF }
pub unsafe extern "system" fn view(_o: This, _h: Hwnd, _id: usize, out: *mut usize) -> i32 { *out = 0; NO_INTERFACE }
pub unsafe extern "system" fn traits(o: This, n: u32, v: *const *const u16, a: *mut u32) -> i32 {
    let mask = *a;
    if n == 0 { *a &= about(&full(o, core::ptr::null()), mask); }
    for i in 0..n as usize { *a &= about(&full(o, *v.add(i)), mask); }
    0
}
pub unsafe extern "system" fn part(_o: This, _h: Hwnd, _n: u32, _v: usize, _id: usize, _r: usize, out: *mut usize) -> i32 { *out = 0; NO_INTERFACE }
/// `STRRET`: un testo che il programma libera.
pub unsafe extern "system" fn label(o: This, p: *const u16, how: u32, out: *mut usize) -> i32 {
    let v = full(o, p);
    let t = match last(&v) {
        _ if how & 0x8001 == 0x8000 => v,
        [] if v.is_empty() => "HaikuOS".encode_utf16().collect(),
        _ if pc(&v) => if dlg::italian() { "Questo computer" } else { "This PC" }.encode_utf16().collect(),
        [] if how & 0x8000 == 0 => [&if dlg::italian() { "Disco (" } else { "Disk (" }.encode_utf16().collect::<Vec<_>>()[..], &v[..2], &[41]].concat(),
        [] => v,
        t => t.to_vec(),
    };
    *out = 0;
    hand(&t, out.add(1) as _)
}

unsafe fn names<'a>(o: This) -> (&'a [Vec<u16>], &'a mut usize) {
    match &mut (*o).what { What::Names(v, at) => (v, at), _ => ExitProcess(3) }
}
pub unsafe extern "system" fn take(o: This, n: u32, out: *mut *mut u16, got: *mut u32) -> i32 {
    let (v, at) = names(o);
    let k = (v.len() - *at).min(n as usize);
    for i in 0..k { *out.add(i) = item(&v[*at + i]); }
    *at += k;
    if !got.is_null() { *got = k as u32; }
    (k < n as usize) as i32
}
pub unsafe extern "system" fn skip(o: This, n: u32) -> i32 { let (v, at) = names(o); let k = (v.len() - *at).min(n as usize); *at += k; (k < n as usize) as i32 }
pub unsafe extern "system" fn again(o: This) -> i32 { *names(o).1 = 0; 0 }
pub unsafe extern "system" fn twin(o: This, out: *mut This) -> i32 { let (v, at) = names(o); *out = new(What::Names(v.to_vec(), *at)); 0 }

w! {
    fn SHGetDesktopFolder(o: *mut This) -> i32 { *o = new(What::Folder(Vec::new())); 0 }
    fn SHBindToObject(f: This, p: *const u16, b: usize, id: *const Guid, out: *mut This) -> i32 { bind(f, p, b, id, out) }
    fn SHBindToParent(p: *const u16, id: *const Guid, out: *mut This, tail: *mut *const u16) -> i32 {
        let (q, up) = (ILFindLastID(p), glue(core::ptr::null(), p));
        *up.byte_add(q as usize - p as usize) = 0;
        if !tail.is_null() { *tail = q; }
        let r = if *up == 0 { give(What::Folder(Vec::new()), id, out) } else { bind(core::ptr::null_mut(), up, 0, id, out) };
        CoTaskMemFree(up as _);
        r
    }
    fn ILFindLastID(p: *const u16) -> *const u16 { let mut q = p; while !p.is_null() && *q != 0 && *next(q) != 0 { q = next(q); } q }
    fn ILRemoveLastID(p: *mut u16) -> i32 { let q = ILFindLastID(p) as *mut u16; if q.is_null() || *q == 0 { return 0; } *q = 0; 1 }
    fn ILGetNext(p: *const u16) -> *const u16 { if p.is_null() || *p == 0 { core::ptr::null() } else { next(p) } }
    fn ILGetSize(p: *const u16) -> u32 { size(p) as u32 }
    fn ILClone(p: *const u16) -> *mut u16 { if p.is_null() { core::ptr::null_mut() } else { glue(core::ptr::null(), p) } }
    fn ILCombine(a: *const u16, b: *const u16) -> *mut u16 { glue(a, b) }
    fn ILIsEqual(a: *const u16, b: *const u16) -> i32 { order(a, b).is_eq() as i32 }
    fn StrRetToStrW(r: *mut usize, _p: usize, out: *mut *mut u16) -> i32 { *out = core::ptr::null_mut(); if *r as u32 != 0 { return NOT_IMPL; } *out = *r.add(1) as _; 0 }
    fn StrRetToBufW(r: *mut usize, _p: usize, o: *mut u16, n: u32) -> i32 { if *r as u32 != 0 || n == 0 { return NOT_IMPL; } copy(units(*r.add(1) as _), o, n as usize); CoTaskMemFree(*r.add(1) as _); 0 }
}
