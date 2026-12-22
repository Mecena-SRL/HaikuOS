//! `shell32` sui file: l'icona e il tipo di ognuno (`SHGetFileInfo`), e copiare, spostare e cancellare anche cartelle intere
//! (`SHFileOperation`).
use crate::*;

#[link(name = "kernel32")]
extern "system" {
    fn FindFirstFileW(p: *const u16, d: *mut u16) -> usize;
    fn FindNextFileW(h: usize, d: *mut u16) -> i32;
    fn FindClose(h: usize) -> i32;
    fn CopyFileW(a: *const u16, b: *const u16, no: i32) -> i32;
    fn MoveFileExW(a: *const u16, b: *const u16, f: u32) -> i32;
    fn DeleteFileW(p: *const u16) -> i32;
    fn RemoveDirectoryW(p: *const u16) -> i32;
    fn CreateDirectoryW(p: *const u16, s: usize) -> i32;
    fn GetLastError() -> u32;
}
#[link(name = "shell32")]
extern "system" {
    fn SHGetPathFromIDListW(p: *const u16, o: *mut u16) -> i32;
}
const DIR: u32 = 16;

fn z(p: &[u16]) -> Vec<u16> { p.iter().copied().chain([0]).collect() }
unsafe fn attr(p: &[u16]) -> Option<u32> { Some(GetFileAttributesW(z(p).as_ptr())).filter(|&a| a != u32::MAX) }
fn last(p: &[u16]) -> &[u16] { &p[p.iter().rposition(|&c| c == 92 || c == 47).map_or(0, |i| i + 1)..] }

/// L'elenco delle icone, piccole (0) o grandi (1): sempre lo stesso.
unsafe fn list(big: bool) -> usize {
    let i = big as usize;
    let old = st(|s| s.kinds[i]);
    if old != 0 { return old; }
    let n = if big { 32 } else { 16 };
    let l = common::ImageList_Create(n, n, 0x21, 5, 0);
    res::KINDS.iter().for_each(|&k| { common::ImageList_ReplaceIcon(l, -1, k); });
    st(|s| s.kinds[i] = l);
    l
}
/// Che cos'è: il posto della sua icona e il suo nome.
fn kind(p: &[u16], a: u32) -> (usize, String) {
    let it = dlg::italian();
    let say = |i: &str, e: &str| String::from(if it { i } else { e });
    if p.len() <= 3 && p.get(1) == Some(&58) { return (4, say("Disco", "Disk")); }
    if a & DIR != 0 { return (1, say("Cartella", "File folder")); }
    let n = String::from_utf16_lossy(last(p));
    let e = n.rsplit_once('.').map_or(String::new(), |x| x.1.to_uppercase());
    match &*e {
        "EXE" | "COM" => (2, say("Applicazione", "Application")),
        "7Z" | "ZIP" | "RAR" | "TAR" | "GZ" | "BZ2" | "XZ" | "ZST" | "CAB" | "ISO" | "TGZ" | "LZMA" => (3, say("Archivio ", "Archive ") + &e),
        "" => (0, say("File", "File")),
        _ => (0, if it { String::from("File ") + &e } else { e + " File" }),
    }
}
/// `SHFILEINFO`: icona, numero, attributi, poi il nome e il tipo.
unsafe fn info(p: Vec<u16>, given: u32, o: *mut u8, f: u32, wide: bool) -> usize {
    let a = match attr(&p) { _ if f & 0x10 != 0 => given, Some(a) => a, None => return 0 };
    let (i, name) = kind(&p, a);
    let l = list(f & 1 == 0);
    if !o.is_null() {
        if f & 0x100 != 0 { *(o as *mut usize) = res::KINDS[i]; }
        if f & 0x4100 != 0 { *(o.add(8) as *mut u32) = i as u32; }
        // Un disco, una cartella, un file: che cosa se ne può fare.
        if f & 0x800 != 0 { *(o.add(12) as *mut u32) = 0x4000_0177 | if a & DIR != 0 { 0x2000_0000 } else { 0 }; }
        if f & 0x200 != 0 { comdlg::put(if last(&p).is_empty() { &p } else { last(&p) }, o as usize + 16, 260, wide); }
        if f & 0x400 != 0 { comdlg::put(&name.encode_utf16().collect::<Vec<_>>(), o as usize + if wide { 536 } else { 276 }, 80, wide); }
    }
    if f & 0x4000 != 0 { l } else { 1 }
}

/// I nomi di `p`, che può avere `*` e `?`: percorso e se è una cartella.
unsafe fn expand(p: &[u16]) -> Vec<(Vec<u16>, bool)> {
    let mut d = [0u16; 296];
    let h = FindFirstFileW(z(p).as_ptr(), d.as_mut_ptr());
    let (dir, mut v) = (&p[..p.len() - last(p).len()], Vec::new());
    if h == !0 { return v; }
    loop {
        let n = units(d.as_ptr().add(22));
        if n != [46] && n != [46, 46] { v.push(([dir, n].concat(), d[0] as u32 & DIR != 0)); }
        if FindNextFileW(h, d.as_mut_ptr()) == 0 { break; }
    }
    FindClose(h);
    v
}
fn join(d: &[u16], n: &[u16]) -> Vec<u16> { [d, if matches!(d.last(), Some(92 | 47)) { &[] } else { &[92] }, n].concat() }
/// Un errore di Windows, o 0.
unsafe fn done(ok: i32) -> u32 { if ok != 0 { 0 } else { GetLastError().max(1) } }
unsafe fn remove(p: &[u16], dir: bool) -> u32 {
    if !dir { return done(DeleteFileW(z(p).as_ptr())); }
    match expand(&join(p, &[42])).into_iter().map(|(q, d)| remove(&q, d)).find(|&e| e != 0) { Some(e) => e, None => done(RemoveDirectoryW(z(p).as_ptr())) }
}
unsafe fn duplicate(a: &[u16], b: &[u16], dir: bool) -> u32 {
    if !dir { return done(CopyFileW(z(a).as_ptr(), z(b).as_ptr(), 0)); }
    // Una cartella dentro sé stessa non finirebbe mai.
    if lower(&join(b, &[])).starts_with(&lower(&join(a, &[]))) { return 0x7D; }
    if attr(b).is_none() && CreateDirectoryW(z(b).as_ptr(), 0) == 0 { return GetLastError(); }
    expand(&join(a, &[42])).into_iter().map(|(q, d)| duplicate(&q, &join(b, last(&q)), d)).find(|&e| e != 0).unwrap_or(0)
}
/// Un elenco di percorsi, ognuno con lo zero in fondo; dopo l'ultimo un altro zero.
unsafe fn paths(mut p: usize, wide: bool) -> Vec<Vec<u16>> {
    let mut v = Vec::new();
    while p != 0 {
        let t = common::given(p, wide).unwrap_or_default();
        if t.is_empty() { break; }
        p += if wide { 2 * t.len() + 2 } else { bytes(p as *const u8).len() + 1 };
        v.push(t);
    }
    v
}
/// `SHFILEOPSTRUCT`: chi, che cosa (1 sposta, 2 copia, 3 cancella, 4 cambia nome), da, a, come, e se è stato interrotto.
unsafe fn operate(p: usize, wide: bool) -> i32 {
    let (what, how) = (*((p + 8) as *const u32), *((p + 32) as *const u16));
    let (from, to) = (paths(*((p + 16) as *const usize), wide), paths(*((p + 24) as *const usize), wide));
    let stop = (p + 36) as *mut i32;
    stop.write_unaligned(0);
    let list: Vec<(Vec<u16>, bool, usize)> = from.iter().enumerate().flat_map(|(i, f)| expand(f).into_iter().map(move |(q, d)| (q, d, i))).collect();
    if list.is_empty() { return 2; }
    if what == 3 && how & 0x10 == 0 {
        // Il Cestino di HaikuOS è per le app: da qui si cancella per sempre, e si dice.
        let it = dlg::italian();
        let t = match &list[..] {
            [(q, ..)] => { let n = String::from_utf16_lossy(last(q)); if it { alloc::format!("Eliminare «{n}» per sempre?") } else { alloc::format!("Delete \"{n}\" permanently?") } }
            v => if it { alloc::format!("Eliminare {} elementi per sempre?", v.len()) } else { alloc::format!("Delete {} items permanently?", v.len()) },
        };
        let title = crate::wide(if it { b"Elimina" } else { b"Delete" });
        if dlg::MessageBoxW(*(p as *const usize), crate::wide(t.as_bytes()).as_ptr(), title.as_ptr(), 0x134) != 6 { stop.write_unaligned(1); return 0; }
    }
    for (q, dir, i) in &list {
        let e = if what == 3 { remove(q, *dir) } else {
            // Dove: un nome per ognuno, oppure una cartella che li prende tutti.
            let Some(t) = to.get(if how & 1 != 0 { *i } else { 0 }) else { return 0x7C };
            let into = how & 1 == 0 && what != 4 && (list.len() > 1 || attr(t).is_some_and(|a| a & DIR != 0));
            if into && attr(t).is_none() { CreateDirectoryW(z(t).as_ptr(), 0); }
            let t = if into { join(t, last(q)) } else { t.clone() };
            match what {
                2 => duplicate(q, &t, *dir),
                _ => match done(MoveFileExW(z(q).as_ptr(), z(&t).as_ptr(), 3)) { 0 => 0, _ => match duplicate(q, &t, *dir) { 0 => remove(q, *dir), e => e } },
            }
        };
        if e != 0 { return e as i32; }
    }
    0
}

w! {
    fn SHGetFileInfoW(p: *const u16, a: u32, o: *mut u8, _n: u32, f: u32) -> usize {
        let mut b = [0u16; 260];
        if f & 8 != 0 { SHGetPathFromIDListW(p, b.as_mut_ptr()); return info(units(b.as_ptr()).to_vec(), a, o, f & !0x10, true); }
        info(units(p).to_vec(), a, o, f, true)
    }
    fn SHGetFileInfoA(p: *const u8, a: u32, o: *mut u8, n: u32, f: u32) -> usize {
        if f & 8 != 0 { let mut b = [0u16; 260]; SHGetPathFromIDListW(p as _, b.as_mut_ptr()); return info(units(b.as_ptr()).to_vec(), a, o, f & !0x10, false); }
        let _ = n;
        info(common::given(p as usize, false).unwrap_or_default(), a, o, f, false)
    }
    fn SHFileOperationW(p: usize) -> i32 { operate(p, true) }
    fn SHFileOperationA(p: usize) -> i32 { operate(p, false) }
    fn SHChangeNotify(_e: i32, _f: u32, _a: usize, _b: usize) {}
    fn SHAddToRecentDocs(_f: u32, _p: usize) {}
    /// Il mondo come lo vede Esplora file: da noi non c'è, e i programmi mostrano i loro dischi.
    fn SHGetDesktopFolder(o: *mut usize) -> i32 { *o = 0; 0x8000_4005u32 as i32 }
    fn SHGetMalloc(o: *mut usize) -> i32 { *o = 0; 0x8000_4005u32 as i32 }
}
