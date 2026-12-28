//! Gli appunti. Ogni formato resta nel programma; il testo passa anche per la scrivania, e da lì a tutte le app.
use crate::board::{Form, Medium};
use crate::com::Alien;
use crate::*;

pub struct Clip {
    /// Formato e blocco di memoria, nell'ordine in cui sono arrivati.
    v: Vec<(u32, usize)>,
    owner: Hwnd,
    open: Hwnd,
    seq: u32,
    /// Il testo della scrivania com'era l'ultima volta che si è guardato.
    seen: Vec<u16>,
    /// Chi darà i formati promessi, se li ha messi come oggetto.
    from: Option<Alien>,
    /// Le finestre da avvisare quando cambia, e quale cambio sanno già.
    who: Vec<Hwnd>,
    told: u32,
}

impl Clip {
    pub const fn new() -> Clip {
        Clip { v: Vec::new(), owner: 0, open: 0, seq: 1, seen: Vec::new(), from: None, who: Vec::new(), told: 1 }
    }
}

#[link(name = "kernel32")]
extern "system" {
    fn GlobalAlloc(f: u32, n: usize) -> *mut u8;
    pub fn GlobalFree(p: *mut u8) -> *mut u8;
}
#[link(name = "ole32")]
extern "system" { pub fn OleDuplicateData(h: usize, k: u16, f: u32) -> usize; }
const TEXT: u32 = 1;
const OEM: u32 = 7;
const WIDE: u32 = 13;

/// Un blocco di memoria del programma con dentro `v`.
pub unsafe fn block<T: Copy>(v: &[T]) -> usize {
    let p = GlobalAlloc(0, core::mem::size_of_val(v)) as *mut T;
    if !p.is_null() { core::ptr::copy_nonoverlapping(v.as_ptr(), p, v.len()); }
    p as usize
}
/// Quello che torna si lascia andare fuori dal blocco: è del programma.
#[must_use]
fn clear(c: &mut Clip) -> Option<Alien> {
    // SAFETY: i blocchi nella lista sono degli appunti, non più del programma.
    c.v.drain(..).for_each(|x| unsafe { if x.0 != 2 { GlobalFree(x.1 as *mut u8); } });
    c.seq += 1;
    c.from.take()
}
pub fn formats() -> Vec<u32> { st(|s| s.clip.v.iter().map(|x| x.0).collect()) }
pub fn given() -> Option<Alien> { st(|s| s.clip.from.clone()) }
pub fn keep() { drop(st(|s| s.clip.from.take())) }
/// `from` darà i formati `v` a chi li chiede.
pub fn promise(from: Alien, v: Vec<u32>) {
    let old = st(|s| { let c = &mut s.clip; c.v = v.into_iter().map(|f| (f, 0)).collect(); c.seq += 1; c.from.replace(from) });
    drop(old);
}
/// Avvisa chi l'ha chiesto, una volta per cambio.
unsafe fn tell() {
    let v = st(|s| { let c = &mut s.clip; if core::mem::replace(&mut c.told, c.seq) == c.seq { Vec::new() } else { c.who.clone() } });
    v.into_iter().for_each(|h| { msg::PostMessageW(h, 0x31D, 0, 0); });
}
/// Il programma torna davanti: forse nel frattempo un'altra app ha copiato qualcosa.
pub unsafe fn back() { pull(); tell(); }
/// Un formato promesso, adesso: lo mette chi l'ha copiato (`WM_RENDERFORMAT`), o lo dà il suo oggetto.
pub unsafe fn fetch(f: u32) -> usize {
    let h = find(f);
    if h != 0 || !formats().contains(&f) { return h; }
    if let Some(d) = given() {
        let mut m = Medium { how: 0, h: 0, owner: 0 };
        if call!(d.0, 3, (&Form::new(f) => *const Form, &mut m => *mut Medium) -> i32) == 0 && m.how == 1 {
            let h = if m.owner != 0 { OleDuplicateData(m.h, f as u16, 0) } else { m.h };
            if m.owner != 0 { shell::ReleaseStgMedium(&mut m as *mut _ as _); }
            place(f, h);
        }
    } else {
        let o = st(|s| s.clip.owner);
        if o != 0 { msg::send(o, 0x305, f as usize, 0); }
    }
    find(f)
}
/// Un formato pronto; il testo va anche alla scrivania.
unsafe fn place(f: u32, h: usize) {
    st(|s| match s.clip.v.iter_mut().find(|x| x.0 == f) { Some(x) if x.1 == 0 => x.1 = h, _ => { s.clip.v.retain(|x| x.0 != f); s.clip.v.push((f, h)); s.clip.seq += 1 } });
    let t = match f { WIDE if h != 0 => units(h as *const u16).to_vec(), TEXT | OEM if h != 0 && find(WIDE) == 0 => { let mut v = wide_ptr(h as *const u8); v.pop(); v } _ => return };
    HaikuWindow(0, 6, t.as_ptr() as usize, t.len());
    // Come lo ridà la scrivania.
    let n = HaikuWindow(0, 7, 0, 0);
    let mut t = alloc::vec![0u16; n];
    HaikuWindow(0, 7, t.as_mut_ptr() as usize, n);
    st(|s| s.clip.seen = t);
}

/// Un altro programma ha copiato del testo: prende il posto di quello che c'era.
pub unsafe fn pull() {
    let n = HaikuWindow(0, 7, 0, 0);
    let mut t = alloc::vec![0u16; n + 1];
    HaikuWindow(0, 7, t.as_mut_ptr() as usize, n);
    let old = st(|s| (s.clip.seen[..] != t[..n]).then(|| {
        let old = clear(&mut s.clip);
        s.clip.seen = t[..n].to_vec();
        if n > 0 { s.clip.v.push((WIDE, block(&t))); }
        old
    }));
    drop(old);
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
    fn CloseClipboard() -> i32 { st(|s| s.clip.open = 0); tell(); 1 }
    fn EmptyClipboard() -> i32 {
        let old = st(|s| core::mem::replace(&mut s.clip.owner, 0));
        if old != 0 && wnd::IsWindow(old) != 0 { msg::send(old, 0x307, 0, 0); }
        let old = st(|s| { let old = clear(&mut s.clip); s.clip.owner = s.clip.open; s.clip.seen.clear(); old });
        drop(old);
        HaikuWindow(0, 6, 0, 0);
        1
    }
    /// Un formato promesso (`h` 0) si chiede quando serve.
    fn SetClipboardData(f: u32, h: usize) -> usize { place(f, h); h }
    fn GetClipboardData(f: u32) -> usize {
        let h = fetch(f);
        if h != 0 {
            return h;
        }
        // Il testo largo si fa da quello stretto, e il contrario.
        let made = match f {
            WIDE => { let h = [TEXT, OEM].into_iter().map(|f| fetch(f)).find(|&h| h != 0).unwrap_or(0); if h != 0 { block(&wide_ptr(h as *const u8)) } else { 0 } }
            TEXT | OEM => { let h = fetch(WIDE); if h != 0 { let mut v = narrow(units(h as *const u16)); v.push(0); block(&v) } else { 0 } }
            _ => 0,
        };
        if made != 0 { st(|s| s.clip.v.push((f, made))); }
        made
    }
    fn IsClipboardFormatAvailable(f: u32) -> i32 { pull(); st(|s| s.clip.v.iter().any(|x| x.0 == f || matches!((f, x.0), (TEXT | OEM | WIDE, TEXT | OEM | WIDE))) as i32) }
    fn CountClipboardFormats() -> i32 { st(|s| s.clip.v.len() as i32) }
    fn EnumClipboardFormats(f: u32) -> u32 { st(|s| { let v = &s.clip.v; let i = if f == 0 { 0 } else { v.iter().position(|x| x.0 == f).map_or(v.len(), |i| i + 1) }; v.get(i).map_or(0, |x| x.0) }) }
    fn GetUpdatedClipboardFormats(o: *mut u32, n: u32, k: *mut u32) -> i32 {
        pull();
        let v: Vec<u32> = st(|s| s.clip.v.iter().map(|x| x.0).collect());
        *k = v.len() as u32;
        if v.len() <= n as usize { v.iter().enumerate().for_each(|(i, f)| *o.add(i) = *f); }
        (v.len() <= n as usize) as i32
    }
    fn GetPriorityClipboardFormat(p: *const u32, n: i32) -> i32 { (0..n.max(0) as usize).map(|i| *p.add(i)).find(|&f| IsClipboardFormatAvailable(f) != 0).map_or(if CountClipboardFormats() == 0 { 0 } else { -1 }, |f| f as i32) }
    fn RegisterClipboardFormatW(n: *const u16) -> u32 { msg::RegisterWindowMessageW(n) }
    fn RegisterClipboardFormatA(n: *const u8) -> u32 { msg::RegisterWindowMessageA(n) }
    fn GetClipboardFormatNameW(f: u32, to: *mut u16, n: i32) -> i32 { let t = st(|s| s.atoms.get((f as usize).wrapping_sub(0xC000)).cloned()).unwrap_or_default(); copy(&t, to, n.max(0) as usize) as i32 }
    fn GetClipboardFormatNameA(f: u32, to: *mut u8, n: i32) -> i32 { let t = st(|s| s.atoms.get((f as usize).wrapping_sub(0xC000)).cloned()).unwrap_or_default(); copy(&narrow(&t), to, n.max(0) as usize) as i32 }
    fn GetClipboardOwner() -> Hwnd { st(|s| s.clip.owner) }
    fn GetOpenClipboardWindow() -> Hwnd { st(|s| s.clip.open) }
    fn GetClipboardSequenceNumber() -> u32 { pull(); st(|s| s.clip.seq) }
    fn AddClipboardFormatListener(h: Hwnd) -> i32 { st(|s| s.clip.who.push(h)); 1 }
    fn RemoveClipboardFormatListener(h: Hwnd) -> i32 { st(|s| s.clip.who.retain(|&w| w != h)); 1 }
    fn SetClipboardViewer(_h: Hwnd) -> Hwnd { 0 }
    fn ChangeClipboardChain(_h: Hwnd, _n: Hwnd) -> i32 { 0 }
}
