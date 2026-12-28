//! `fts`: percorrere un albero di cartelle, una voce per volta. Le cartelle passano due volte, prima e dopo quello che contengono.
use crate::file::{closedir, lstat, opendir, readdir, stat, Stat};
use crate::*;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ptr::{null, null_mut};

/// Una voce, com'è scritta nei programmi del Mac; in fondo quello che serve a noi.
#[repr(C)]
pub struct Item { cycle: *mut Item, up: *mut Item, next: *mut Item, number: i64, pointer: usize, near: *const u8, path: *const u8, errno: i32, sym: i32, path_len: u16, name_len: u16, ino: u64, dev: i32, nlink: u16, level: i16, kind: u16, flags: u16, order: u16, stat: *mut Stat, name: [u8; 256], full: Vec<u8>, info: Stat }
type By = unsafe extern "C" fn(*const *mut Item, *const *mut Item) -> i32;
/// `kids`: quello che c'è nella cartella di adesso, se il programma l'ha già chiesto.
pub struct Walk { how: i32, by: Option<By>, root: *mut Item, now: *mut Item, kids: Option<*mut Item>, dev: i32, begun: bool }
/// Che cos'è una voce.
const DIR: u16 = 1; const LOOP: u16 = 2; const OTHER: u16 = 3; const SHUT: u16 = 4; const DOT: u16 = 5; const AFTER: u16 = 6; const FILE: u16 = 8; const LOST: u16 = 10; const UNSEEN: u16 = 11; const LINK: u16 = 12; const BROKEN: u16 = 13;
/// Che cosa il programma vuole farne: rileggerla, seguire il collegamento, niente, saltarla.
const AGAIN: u16 = 1; const FOLLOW: u16 = 2; const NOTHING: u16 = 3; const SKIP: u16 = 4;

unsafe fn item(up: *mut Item, path: Vec<u8>, name: &[u8]) -> *mut Item {
    let n = name.len().min(255);
    let mut i = Box::new(Item { cycle: null_mut(), up, next: null_mut(), number: 0, pointer: 0, near: null(), path: null(), errno: 0, sym: -1, path_len: path.len() as u16, name_len: n as u16, ino: 0, dev: 0, nlink: 0, level: if up.is_null() { 0 } else { (*up).level + 1 }, kind: UNSEEN, flags: 0, order: NOTHING, stat: null_mut(), name: [0; 256], full: [&path[..], b"\0"].concat(), info: core::mem::zeroed() });
    i.name[..n].copy_from_slice(&name[..n]);
    (i.path, i.near, i.stat) = (i.full.as_ptr(), i.full.as_ptr(), &raw mut i.info);
    Box::into_raw(i)
}
unsafe fn drop_row(mut i: *mut Item) { while !i.is_null() { let n = (*i).next; drop(Box::from_raw(i)); i = n; } }
/// Guarda che cos'è una voce.
unsafe fn look(w: &Walk, i: *mut Item, follow: bool) {
    let i = &mut *i;
    i.errno = 0;
    let deep = follow || w.how & 2 != 0;
    let bad = (if deep { stat(i.path, i.stat) } else { lstat(i.path, i.stat) }) < 0;
    if bad && !(deep && lstat(i.path, i.stat) == 0) { i.errno = thread::me().errno; i.kind = LOST; return; }
    (i.ino, i.dev, i.nlink) = (i.info.ino, i.info.dev, i.info.nlink);
    i.kind = match i.info.mode & 0o170000 { 0o40000 => DIR, 0o100000 => FILE, 0o120000 => if deep { BROKEN } else { LINK }, _ => OTHER };
    if i.kind != DIR { return; }
    if matches!(i.name[..i.name_len as usize], [b'.'] | [b'.', b'.']) && i.level > 0 { i.kind = DOT; return; }
    let mut u = i.up;
    while !u.is_null() { if (*u).ino == i.ino && (*u).dev == i.dev { (i.kind, i.cycle) = (LOOP, u); return; } u = (*u).up; }
}
unsafe fn chain(w: &Walk, mut v: Vec<*mut Item>) -> *mut Item {
    if let Some(f) = w.by { v.sort_by(|a, b| f(a, b).cmp(&0)); }
    for k in 1..v.len() { (*v[k - 1]).next = v[k]; }
    v.first().copied().unwrap_or(null_mut())
}
/// Quello che c'è in una cartella; `names`: bastano i nomi.
unsafe fn inside(w: &Walk, up: *mut Item, names: bool) -> *mut Item {
    let d = opendir((*up).path);
    if d.is_null() { (*up).errno = thread::me().errno; return null_mut(); }
    let (mut v, full) = (Vec::new(), { let f = &(*up).full; &f[..f.len() - 1] });
    loop {
        let e = readdir(d);
        if e.is_null() { break; }
        let (name, kind) = (&*e).seen();
        if w.how & 0x20 == 0 && matches!(name, b"." | b"..") { continue; }
        let i = item(up, [full, if full.ends_with(b"/") { b"" } else { b"/" }, name].concat(), name);
        // Senza `stat` si sa lo stesso se è una cartella.
        if names || (w.how & 8 != 0 && kind != 4 && kind != 0) { (*i).kind = UNSEEN; } else { look(w, i, false); }
        v.push(i);
    }
    closedir(d);
    chain(w, v)
}
c! {
    fn fts_open(p: *const *const u8, how: i32, by: Option<By>) -> *mut Walk {
        let mut w = Box::new(Walk { how, by, root: null_mut(), now: null_mut(), kids: None, dev: 0, begun: false });
        let (mut v, mut k) = (Vec::new(), 0);
        while !(*p.add(k)).is_null() {
            let full = bytes(*p.add(k));
            let short = full.strip_suffix(b"/").unwrap_or(full);
            let i = item(null_mut(), full.to_vec(), short.rsplit(|&c| c == b'/').next().filter(|n| !n.is_empty()).unwrap_or(full));
            look(&w, i, how & 1 != 0);
            v.push(i);
            k += 1;
        }
        w.root = chain(&w, v);
        Box::into_raw(w)
    }
    fn fts_read(w: *mut Walk) -> *mut Item {
        let w = &mut *w;
        thread::me().errno = 0;
        let i = w.now;
        let mut next = if i.is_null() {
            if core::mem::replace(&mut w.begun, true) { return null_mut(); }
            core::mem::replace(&mut w.root, null_mut())
        } else {
            match core::mem::replace(&mut (*i).order, NOTHING) {
                AGAIN => { look(w, i, false); return i; }
                FOLLOW if matches!((*i).kind, LINK | BROKEN) => { look(w, i, true); return i; }
                order if (*i).kind == DIR => {
                    let stay = order == SKIP || (w.how & 0x40 != 0 && (*i).dev != w.dev);
                    if stay { if let Some(k) = w.kids.take() { drop_row(k); } (*i).kind = AFTER; return i; }
                    let k = match w.kids.take() { Some(k) => k, None => inside(w, i, false) };
                    if k.is_null() { (*i).kind = if (*i).errno != 0 { SHUT } else { AFTER }; return i; }
                    k
                }
                _ => null_mut(),
            }
        };
        let mut was = i;
        loop {
            if next.is_null() {
                if was.is_null() { return null_mut(); }
                let up = (*was).up;
                next = (*was).next;
                drop(Box::from_raw(was));
                if next.is_null() { w.now = up; if !up.is_null() { (*up).kind = AFTER; } return up; }
            }
            if (*next).kind == UNSEEN && w.how & 8 == 0 { look(w, next, false); }
            w.now = next;
            match core::mem::replace(&mut (*next).order, NOTHING) { SKIP => { was = next; next = null_mut(); continue; } FOLLOW => look(w, next, true), _ => {} }
            if (*next).level == 0 { w.dev = (*next).dev; }
            return next;
        }
    }
    fn fts_children(w: *mut Walk, how: i32) -> *mut Item {
        let w = &mut *w;
        thread::me().errno = 0;
        if w.now.is_null() { return if w.begun { null_mut() } else { w.root }; }
        if (*w.now).kind != DIR { return null_mut(); }
        if let Some(k) = w.kids.take() { drop_row(k); }
        let k = inside(w, w.now, how & 0x100 != 0);
        if k.is_null() && (*w.now).errno != 0 { thread::me().errno = (*w.now).errno; }
        w.kids = Some(k);
        k
    }
    fn fts_set(_w: *mut Walk, i: *mut Item, order: i32) -> i32 { (*i).order = if order == 0 { NOTHING } else { order as u16 }; 0 }
    fn fts_close(w: *mut Walk) -> i32 {
        let w = Box::from_raw(w);
        if let Some(k) = w.kids { drop_row(k); }
        drop_row(w.root);
        let mut i = w.now;
        while !i.is_null() { let up = (*i).up; drop_row(i); i = up; }
        0
    }
}
