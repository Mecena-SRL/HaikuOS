//! `comdlg32`: le finestre di sistema che un programma può chiedere. Apri e Salva sono quelle della scrivania: il
//! programma vede solo quello che la persona sceglie. Stampare non si può.
use crate::*;
use core::sync::atomic::AtomicU32;

/// Perché l'ultima non ha dato niente (0: la persona ci ha ripensato).
static WHY: AtomicU32 = AtomicU32::new(0);

/// Un testo del programma, largo o stretto: le lettere, e dove comincia quello dopo.
unsafe fn text(p: usize, wide: bool) -> (Vec<u16>, usize) {
    if wide {
        let u = units(p as *const u16);
        (u.to_vec(), p + 2 * u.len() + 2)
    } else {
        let b = bytes(p as *const u8);
        (String::from_utf8_lossy(b).encode_utf16().collect(), p + b.len() + 1)
    }
}
/// Mette `s` e uno zero nel posto `p`, lungo `cap` pezzi; quanti pezzi ha messo.
unsafe fn put(s: &[u16], p: usize, cap: usize, wide: bool) -> usize {
    if wide { copy(s, p as *mut u16, cap) } else { copy(&narrow(s), p as *mut u8, cap) }
}

/// `OPENFILENAME`: chiede alla scrivania e aspetta, col programma fermo su `owner`.
unsafe fn choose(p: *mut u8, save: bool, wide: bool) -> i32 {
    let word = |o: usize| *(p.add(o) as *const usize);
    let num = |o: usize| *(p.add(o) as *const u32);
    WHY.store(0, Ordering::Relaxed);
    let flags = num(96);
    let t = st(|s| {
        let own = [word(8), s.active].into_iter().map(|h| paint::top(s, h)).chain(s.tops.iter().copied());
        let t = own.into_iter().find(|&h| s.wnds.get(h).is_some_and(|w| w.style & wnd::WS_VISIBLE != 0));
        t.filter(|_| s.file.is_none()).inspect(|_| s.file = Some(None))
    });
    let Some(t) = t else { WHY.store(0xFFFF, Ordering::Relaxed); return 0 };
    let mut v: Vec<u16> = alloc::format!("{} {} {}\n", save as u8, flags >> 9 & 1, num(44).saturating_sub(1)).encode_utf16().collect();
    // Titolo, cartella, nome, finale.
    for o in [88, 80, 48, 104] {
        let s = text(word(o), wide).0;
        if o == 104 && !s.is_empty() { v.push('.' as u16); }
        v.extend(s.into_iter().filter(|&c| c >= 32));
        v.push(10);
    }
    let mut f = word(24);
    while f != 0 {
        let (name, next) = text(f, wide);
        if name.is_empty() { break; }
        let (ends, next) = text(next, wide);
        v.extend(name.into_iter().filter(|&c| c >= 32).chain([9]).chain(ends).chain([10]));
        f = next;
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
    let Some((n, kind)) = st(|s| s.file.take().flatten()).filter(|r| r.0 > 0) else { return 0 };
    let mut b = alloc::vec![0u16; HaikuWindow(t as u32, 12, v.as_ptr() as usize, 0)];
    HaikuWindow(t as u32, 12, b.as_mut_ptr() as usize, b.len());
    b.pop();
    let mut all = b.split(|&c| c == 10);
    let first = all.next().unwrap_or(&[]);
    let cut = first.iter().rposition(|&c| c == b'\\' as u16).map_or(0, |i| i + 1);
    let (dir, name) = first.split_at(cut);
    let len = |s: &[u16]| if wide { s.len() } else { narrow(s).len() };
    let mut out = first.to_vec();
    let mut at = len(dir);
    if n > 1 {
        // La cartella, poi i nomi: divisi da zeri, o da spazi come nei programmi più vecchi.
        let gap = if flags & 0x80000 != 0 { 0 } else { 32 };
        out = dir[..cut - (cut > 3) as usize].to_vec();
        at = len(&out) + 1;
        for x in [name].into_iter().chain(all.map(|x| &x[cut.min(x.len())..])) {
            out.push(gap);
            out.extend(x);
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
    let dot = name.iter().rposition(|&c| c == b'.' as u16).filter(|_| n == 1);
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
    fn PrintDlgW(_p: *mut u8) -> i32 { 0 }
    fn PrintDlgA(_p: *mut u8) -> i32 { 0 }
    fn StartDocW(_d: usize, _p: *const u8) -> i32 { -1 }
    fn StartDocA(_d: usize, _p: *const u8) -> i32 { -1 }
    fn EndDoc(_d: usize) -> i32 { -1 }
    fn StartPage(_d: usize) -> i32 { -1 }
    fn EndPage(_d: usize) -> i32 { -1 }
    fn AbortDoc(_d: usize) -> i32 { -1 }
    fn WinHelpW(_h: Hwnd, _f: usize, _c: u32, _d: usize) -> i32 { 0 }
    fn WinHelpA(_h: Hwnd, _f: usize, _c: u32, _d: usize) -> i32 { 0 }
}
