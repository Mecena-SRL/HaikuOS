//! `comdlg32`: le finestre di sistema che un programma può chiedere. Apri e Salva sono quelle della scrivania: il
//! programma vede solo quello che la persona sceglie. La stampa è in `print.rs`.
use crate::*;
use core::sync::atomic::AtomicU32;

/// Perché l'ultima non ha dato niente (0: la persona ci ha ripensato).
static WHY: AtomicU32 = AtomicU32::new(0);

/// Un testo del programma, largo o stretto: le lettere, e dove comincia quello dopo.
pub unsafe fn text(p: usize, wide: bool) -> (Vec<u16>, usize) {
    if wide {
        let u = units(p as *const u16);
        (u.to_vec(), p + 2 * u.len() + 2)
    } else {
        let b = bytes(p as *const u8);
        (String::from_utf8_lossy(b).encode_utf16().collect(), p + b.len() + 1)
    }
}
/// Mette `s` e uno zero nel posto `p`, lungo `cap` pezzi; quanti pezzi ha messo.
pub unsafe fn put(s: &[u16], p: usize, cap: usize, wide: bool) -> usize {
    if wide { copy(s, p as *mut u16, cap) } else { copy(&narrow(s), p as *mut u8, cap) }
}

/// Quello che si chiede alla persona. `kinds`: nome e modelli («*.txt;*.md») di ogni tipo; `kind` quello davanti.
#[derive(Default)]
pub struct Ask {
    pub save: bool,
    pub many: bool,
    pub folder: bool,
    /// Un file, o una cartella.
    pub any: bool,
    pub title: Vec<u16>,
    pub dir: Vec<u16>,
    pub name: Vec<u16>,
    pub ext: Vec<u16>,
    pub kinds: Vec<(Vec<u16>, Vec<u16>)>,
    pub kind: u32,
}
pub unsafe fn lines(p: usize, wide: bool) -> Vec<u16> {
    text(p, wide).0
}
/// Chiede alla scrivania e aspetta, col programma fermo su `owner`: i percorsi scelti e il tipo, niente se la persona ci ha
/// ripensato. Un errore se ne ha già chiesto un altro.
pub unsafe fn ask(owner: Hwnd, q: &Ask) -> Result<Option<(Vec<Vec<u16>>, u32)>, ()> {
    let (t, wake) = st(|s| {
        let own = [owner, s.active].into_iter().map(|h| paint::top(s, h)).chain(s.tops.iter().copied());
        let t = own.into_iter().find(|&h| s.wnds.get(h).is_some_and(|w| w.style & wnd::WS_VISIBLE != 0));
        (t.or(Some(0)).filter(|_| s.file.is_none()).inspect(|_| (s.file, s.asker) = (Some(None), GetCurrentThreadId())), msg::mine(s).wake)
    });
    let mut t = t.ok_or(())?;
    // Chrome chiede da un processo senza finestre: la domanda è di una che non si vede, e compare su `owner`.
    let lone = t == 0;
    if lone {
        t = wnd::CreateWindowExW(0, [83u16, 116, 97, 116, 105, 99, 0].as_ptr(), core::ptr::null(), 0x8000_0000, 0, 0, 0, 0, 0, 0, 0, 0);
        HaikuWindow(t as u32, 0, wake, owner as u32 as usize | 2 << 32);
    }
    let mut v: Vec<u16> = alloc::format!("{} {} {} {}\n", q.save as u8, q.many as u8, q.kind, q.folder as u8 | (q.any as u8) << 1).encode_utf16().collect();
    let dot = if q.ext.is_empty() { &[][..] } else { &[46] };
    let line = |v: &mut Vec<u16>, s: &[u16]| v.extend(s.iter().filter(|&&c| c >= 32));
    for s in [&q.title[..], &q.dir, &q.name, &[dot, &q.ext].concat()] {
        line(&mut v, s);
        v.push(10);
    }
    for (name, ends) in &q.kinds {
        line(&mut v, name);
        v.push(9);
        line(&mut v, ends);
        v.push(10);
    }
    let stop = wnd::EnableWindow(t, 0) == 0;
    HaikuWindow(t as u32, 11, v.as_ptr() as usize, v.len());
    let mut g = msg::Msg::default();
    while st(|s| s.file == Some(None) && s.wnds.get(t).is_some()) {
        if msg::get(&mut g, 0, 0, 0) == 0 {
            msg::PostQuitMessage(g.w as i32);
            break;
        }
        msg::dispatch(&g, true);
    }
    if stop { wnd::EnableWindow(t, 1); }
    if lone {
        HaikuWindow(t as u32, 1, 0, 0);
        wnd::DestroyWindow(t);
    }
    let Some((_, kind)) = st(|s| s.file.take().flatten()).filter(|r| r.0 > 0) else { return Ok(None) };
    let mut b = alloc::vec![0u16; HaikuWindow(t as u32, 12, v.as_ptr() as usize, 0)];
    HaikuWindow(t as u32, 12, b.as_mut_ptr() as usize, b.len());
    b.pop();
    Ok(Some((b.split(|&c| c == 10).map(<[u16]>::to_vec).collect(), kind)))
}

/// `OPENFILENAME`.
unsafe fn choose(p: *mut u8, save: bool, wide: bool) -> i32 {
    let word = |o: usize| *(p.add(o) as *const usize);
    let num = |o: usize| *(p.add(o) as *const u32);
    WHY.store(0, Ordering::Relaxed);
    let flags = num(96);
    let t = |o: usize| lines(word(o), wide);
    let mut q = Ask { save, many: flags & 0x200 != 0, title: t(88), dir: t(80), name: t(48), ext: t(104), kind: num(44).saturating_sub(1), ..Ask::default() };
    // Un nome proposto che può non esserci (`OFN_NOVALIDATE`, `OFN_NOTESTFILECREATE`): così i programmi si fanno dare un file o
    // una cartella.
    q.any = !save && flags & 0x1000 == 0 && flags & 0x10100 != 0 && !q.name.is_empty();
    let mut f = word(24);
    while f != 0 {
        let (name, next) = text(f, wide);
        if name.is_empty() { break; }
        let (ends, next) = text(next, wide);
        q.kinds.push((name, ends));
        f = next;
    }
    let Ok(r) = ask(word(8), &q) else { WHY.store(0xFFFF, Ordering::Relaxed); return 0 };
    let Some((mut all, kind)) = r else { return 0 };
    // Di una cartella si aspettano anche il nome proposto, che poi tolgono.
    let dir: Vec<u16> = all[0].iter().copied().chain([0]).collect();
    if q.any && GetFileAttributesW(dir.as_ptr()) & 0x8000_0010 == 0x10 {
        all[0].push(92);
        all[0].extend(&q.name);
    }
    let first = &all[0][..];
    let cut = first.iter().rposition(|&c| c == b'\\' as u16).map_or(0, |i| i + 1);
    let (dir, name) = first.split_at(cut);
    let len = |s: &[u16]| if wide { s.len() } else { narrow(s).len() };
    let mut out = first.to_vec();
    let mut at = len(dir);
    if all.len() > 1 {
        // La cartella, poi i nomi: divisi da zeri, o da spazi come nei programmi più vecchi.
        let gap = if flags & 0x80000 != 0 { 0 } else { 32 };
        out = dir[..cut - (cut > 3) as usize].to_vec();
        at = len(&out) + 1;
        for x in &all {
            out.push(gap);
            out.extend(&x[cut.min(x.len())..]);
        }
        out.push(0);
    }
    let (file, cap) = (word(48), num(56) as usize);
    if file == 0 || len(&out) >= cap {
        if file != 0 && cap > 1 { *(file as *mut u16) = len(&out) as u16 + 1; }
        WHY.store(0x3003, Ordering::Relaxed);
        return 0;
    }
    put(&out, file, cap, wide);
    if word(64) != 0 { put(name, word(64), num(72) as usize, wide); }
    let dot = name.iter().rposition(|&c| c == b'.' as u16).filter(|_| all.len() == 1);
    *(p.add(44) as *mut u32) = kind + 1;
    *(p.add(96) as *mut u32) = flags & !1;
    *(p.add(100) as *mut [u16; 2]) = [at as u16, dot.map_or(0, |d| (at + len(&name[..d + 1])) as u16)];
    // La cartella scelta diventa quella corrente, se il programma non dice di no.
    if flags & 8 == 0 {
        let d: Vec<u16> = dir.iter().copied().chain([0]).collect();
        SetCurrentDirectoryW(d.as_ptr());
    }
    1
}

w! {
    fn GetOpenFileNameW(p: *mut u8) -> i32 { choose(p, false, true) }
    fn GetOpenFileNameA(p: *mut u8) -> i32 { choose(p, false, false) }
    fn GetSaveFileNameW(p: *mut u8) -> i32 { choose(p, true, true) }
    fn GetSaveFileNameA(p: *mut u8) -> i32 { choose(p, true, false) }
    fn CommDlgExtendedError() -> u32 { WHY.load(Ordering::Relaxed) }
    fn WinHelpW(_h: Hwnd, _f: usize, _c: u32, _d: usize) -> i32 { 0 }
    fn WinHelpA(_h: Hwnd, _f: usize, _c: u32, _d: usize) -> i32 { 0 }
}
