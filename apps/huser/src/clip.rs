//! Gli appunti. Ogni formato resta nel programma; il testo passa anche per la scrivania, e da lì a tutte le app.
use crate::*;

pub struct Clip {
    /// Formato e blocco di memoria, nell'ordine in cui sono arrivati.
    v: Vec<(u32, usize)>,
    owner: Hwnd,
    open: Hwnd,
    seq: u32,
    /// Il testo della scrivania com'era l'ultima volta che si è guardato.
    seen: Vec<u16>,
}

impl Clip {
    pub const fn new() -> Clip {
        Clip { v: Vec::new(), owner: 0, open: 0, seq: 1, seen: Vec::new() }
    }
}

#[link(name = "kernel32")]
extern "system" {
    fn GlobalAlloc(f: u32, n: usize) -> *mut u8;
    fn GlobalFree(p: *mut u8) -> *mut u8;
}
const TEXT: u32 = 1;
const OEM: u32 = 7;
const WIDE: u32 = 13;

/// Un blocco di memoria del programma con dentro `v`.
unsafe fn block<T: Copy>(v: &[T]) -> usize {
    let p = GlobalAlloc(0, core::mem::size_of_val(v)) as *mut T;
    if !p.is_null() { core::ptr::copy_nonoverlapping(v.as_ptr(), p, v.len()); }
    p as usize
}
fn clear(c: &mut Clip) {
    // SAFETY: i blocchi nella lista sono degli appunti, non più del programma.
    c.v.drain(..).for_each(|x| unsafe { if x.0 != 2 { GlobalFree(x.1 as *mut u8); } });
    c.seq += 1;
}

/// Un altro programma ha copiato del testo: prende il posto di quello che c'era.
unsafe fn pull() {
    let n = HaikuWindow(0, 7, 0, 0);
    let mut t = alloc::vec![0u16; n + 1];
    HaikuWindow(0, 7, t.as_mut_ptr() as usize, n);
    st(|s| if s.clip.seen[..] != t[..n] {
        clear(&mut s.clip);
        s.clip.seen = t[..n].to_vec();
        if n > 0 { s.clip.v.push((WIDE, block(&t))); }
    })
}
/// Il testo degli appunti.
pub unsafe fn text(_h: Hwnd) -> Option<Vec<u16>> {
    pull();
    let h = GetClipboardData(WIDE);
    (h != 0).then(|| units(h as *const u16).to_vec())
}
pub unsafe fn put(h: Hwnd, t: &[u16]) {
    let v: Vec<u16> = t.iter().copied().chain([0]).collect();
    OpenClipboard(h);
    EmptyClipboard();
    SetClipboardData(WIDE, block(&v));
    CloseClipboard();
}
fn find(f: u32) -> usize {
    st(|s| s.clip.v.iter().find(|x| x.0 == f).map_or(0, |x| x.1))
}

w! {
    fn OpenClipboard(h: Hwnd) -> i32 { pull(); st(|s| s.clip.open = h); 1 }
    fn CloseClipboard() -> i32 { st(|s| s.clip.open = 0); 1 }
    fn EmptyClipboard() -> i32 {
        let old = st(|s| core::mem::replace(&mut s.clip.owner, 0));
        if old != 0 && wnd::IsWindow(old) != 0 { msg::send(old, 0x307, 0, 0); }
        st(|s| { clear(&mut s.clip); s.clip.owner = s.clip.open; s.clip.seen.clear() });
        HaikuWindow(0, 6, 0, 0);
        1
    }
    fn SetClipboardData(f: u32, h: usize) -> usize {
        st(|s| { s.clip.v.retain(|x| x.0 != f); s.clip.v.push((f, h)); s.clip.seq += 1 });
        // Il testo va anche alla scrivania; un formato promesso (`h` 0) si chiede quando serve.
        let t = match f { WIDE if h != 0 => units(h as *const u16).to_vec(), TEXT | OEM if h != 0 && find(WIDE) == 0 => { let mut v = wide_ptr(h as *const u8); v.pop(); v } _ => return h };
        HaikuWindow(0, 6, t.as_ptr() as usize, t.len());
        // Come lo ridà la scrivania.
        let n = HaikuWindow(0, 7, 0, 0);
        let mut t = alloc::vec![0u16; n];
        HaikuWindow(0, 7, t.as_mut_ptr() as usize, n);
        st(|s| s.clip.seen = t);
        h
    }
    fn GetClipboardData(f: u32) -> usize {
        let ask = |f: u32| {
            let h = find(f);
            if h != 0 || !st(|s| s.clip.v.iter().any(|x| x.0 == f)) { return h; }
            // Promesso: adesso lo mette chi l'ha copiato (`WM_RENDERFORMAT`).
            let o = st(|s| s.clip.owner);
            if o != 0 { msg::send(o, 0x305, f as usize, 0); }
            find(f)
        };
        let h = ask(f);
        if h != 0 {
            return h;
        }
        // Il testo largo si fa da quello stretto, e il contrario.
        let made = match f {
            WIDE => { let h = [TEXT, OEM].into_iter().map(ask).find(|&h| h != 0).unwrap_or(0); if h != 0 { block(&wide_ptr(h as *const u8)) } else { 0 } }
            TEXT | OEM => { let h = ask(WIDE); if h != 0 { let mut v = narrow(units(h as *const u16)); v.push(0); block(&v) } else { 0 } }
            _ => 0,
        };
        if made != 0 { st(|s| s.clip.v.push((f, made))); }
        made
    }
    fn IsClipboardFormatAvailable(f: u32) -> i32 { pull(); st(|s| s.clip.v.iter().any(|x| x.0 == f || matches!((f, x.0), (TEXT | OEM | WIDE, TEXT | OEM | WIDE))) as i32) }
    fn CountClipboardFormats() -> i32 { st(|s| s.clip.v.len() as i32) }
    fn EnumClipboardFormats(f: u32) -> u32 { st(|s| { let v = &s.clip.v; let i = if f == 0 { 0 } else { v.iter().position(|x| x.0 == f).map_or(v.len(), |i| i + 1) }; v.get(i).map_or(0, |x| x.0) }) }
    fn GetPriorityClipboardFormat(p: *const u32, n: i32) -> i32 { (0..n.max(0) as usize).map(|i| *p.add(i)).find(|&f| IsClipboardFormatAvailable(f) != 0).map_or(if CountClipboardFormats() == 0 { 0 } else { -1 }, |f| f as i32) }
    fn RegisterClipboardFormatW(n: *const u16) -> u32 { msg::RegisterWindowMessageW(n) }
    fn RegisterClipboardFormatA(n: *const u8) -> u32 { msg::RegisterWindowMessageA(n) }
    fn GetClipboardFormatNameW(f: u32, to: *mut u16, n: i32) -> i32 { let t = st(|s| s.atoms.get((f as usize).wrapping_sub(0xC000)).cloned()).unwrap_or_default(); copy(&t, to, n.max(0) as usize) as i32 }
    fn GetClipboardFormatNameA(f: u32, to: *mut u8, n: i32) -> i32 { let t = st(|s| s.atoms.get((f as usize).wrapping_sub(0xC000)).cloned()).unwrap_or_default(); copy(&narrow(&t), to, n.max(0) as usize) as i32 }
    fn GetClipboardOwner() -> Hwnd { st(|s| s.clip.owner) }
    fn GetOpenClipboardWindow() -> Hwnd { st(|s| s.clip.open) }
    fn GetClipboardSequenceNumber() -> u32 { pull(); st(|s| s.clip.seq) }
    fn AddClipboardFormatListener(_h: Hwnd) -> i32 { 1 }
    fn RemoveClipboardFormatListener(_h: Hwnd) -> i32 { 1 }
    fn SetClipboardViewer(_h: Hwnd) -> Hwnd { 0 }
    fn ChangeClipboardChain(_h: Hwnd, _n: Hwnd) -> i32 { 0 }
}
