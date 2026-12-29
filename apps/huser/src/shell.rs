//! `shell32` e `ole32` dove serve la persona: scegliere una cartella, e Apri e Salva nella forma nuova (`IFileDialog`).
//! Il programma riceve oggetti COM: un puntatore a una tabella di funzioni, il conto di chi li tiene, e il resto.
use crate::comdlg::{ask, lines, text, Ask};
use crate::folder::{again, bind, children, label, parse, part, skip, sort, take, traits, twin, view};
use crate::*;

#[link(name = "ole32")]
extern "system" {
    pub fn CoTaskMemAlloc(n: usize) -> *mut u8;
    fn StringFromGUID2(g: *const Guid, o: *mut u16, n: i32) -> i32;
}
#[link(name = "advapi32")]
extern "system" {
    fn RegGetValueW(k: usize, sub: *const u16, name: *const u16, f: u32, kind: usize, o: *mut u16, n: *mut u32) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn GlobalFree(p: usize) -> usize;
    fn GetProcAddress(m: usize, n: *const u8) -> usize;
    fn LoadLibraryExW(p: *const u16, r: usize, f: u32) -> usize;
}
#[link(name = "shell32")]
extern "system" {
    pub fn ILCreateFromPathW(p: *const u16) -> *mut u8;
    pub fn ILFree(p: *mut u8);
    pub fn SHGetPathFromIDListW(p: *const u16, o: *mut u16) -> i32;
}

pub const NO_INTERFACE: i32 = 0x8000_4002u32 as i32;
pub const NOT_IMPL: i32 = 0x8000_4001u32 as i32;
const FAIL: i32 = 0x8000_4005u32 as i32;
const CANCEL: i32 = 0x8007_04C7u32 as i32;
const NO_CLASS: i32 = 0x8004_0154u32 as i32;
const I_FACTORY: Guid = guid(1, 0, 0, 0xC000_0000_0000_0046);

pub type Guid = u128;
/// Come si scrive un GUID, e come sta in memoria.
pub const fn guid(a: u32, b: u16, c: u16, d: u64) -> Guid {
    a as u128 | (b as u128) << 32 | (c as u128) << 48 | (d.swap_bytes() as u128) << 64
}
const OPEN: Guid = guid(0xDC1C_5A9C, 0xE88A, 0x4DDE, 0xA5A1_60F8_2A20_AEF7);
const SAVE: Guid = guid(0xC0B4_E2F3, 0xBA21, 0x4773, 0x8DBA_335E_C946_EB8B);
const UNKNOWN: Guid = guid(0, 0, 0, 0xC000_0000_0000_0046);
const HINTER: Guid = guid(0x00BB_2763, 0x6A77, 0x11D0, 0xA535_00C0_4FD7_D062);
/// `IFileOperation`: file da spostare e copiare.
const MOVER: Guid = guid(0x3AD0_5575, 0x8857, 0x4850, 0x9277_11B8_5BDB_8E09);
const I_MOVER: Guid = guid(0x947A_AB5F, 0x0A5C, 0x4C13, 0xB4D6_4BF7_836F_C9F8);
const I_HINTS: Guid = guid(0x00BB_2762, 0x6A77, 0x11D0, 0xA535_00C0_4FD7_D062);
const I_HINTS2: Guid = guid(0xEAC0_4BC0, 0x3791, 0x11D2, 0xBB95_0060_977B_464C);
const I_MODAL: Guid = guid(0xB4DB_1657, 0x70D7, 0x485E, 0x8E3E_6FCB_5A5C_1802);
const I_DIALOG: Guid = guid(0x42F8_5136, 0xDB7E, 0x439C, 0x85F1_E407_5D13_5FC8);
const I_OPEN: Guid = guid(0xD57C_7288, 0xD4AD, 0x4768, 0xBE02_9D96_9532_D960);
const I_SAVE: Guid = guid(0x84BC_CD23, 0x5FDE, 0x4CDB, 0xAEA4_AF64_B83D_78AB);
const I_ITEM: Guid = guid(0x4382_6D1E, 0xE718, 0x42EE, 0xBC55_A1E2_61C3_7BFE);
const I_ITEMS: Guid = guid(0xB63E_A76D, 0x1F85, 0x456F, 0xA19C_4815_9EFA_858B);

/// La finestra per scegliere, com'è adesso. `sink`: chi vuole sapere la scelta prima che si chiuda (`IFileDialogEvents`); `shut`: come la chiude lui.
#[derive(Default)]
pub struct Dialog { q: Ask, options: u32, got: Vec<Vec<u16>>, sink: usize, shut: Option<i32> }
/// `Hints` sono i suggerimenti sotto una casella (`IAutoComplete`): non ne dà. `Folder` e `Names` (i nomi dentro, e a quale si è arrivati) sono di `folder.rs`.
/// Da, a, e se è una copia.
pub type Job = (Vec<u16>, Vec<u16>, bool);
pub enum What { Dialog(Dialog), Item(Vec<u16>), Items(Vec<Vec<u16>>), Folder(Vec<u16>), Names(Vec<Vec<u16>>, usize), Hints, Jobs(Vec<Job>) }
#[repr(C)]
pub struct Obj { table: *const usize, refs: AtomicU32, pub what: What }
pub type This = *mut Obj;

pub unsafe fn new(what: What) -> This {
    let table = match &what {
        What::Dialog(d) if d.q.save => TO_SAVE.0.as_ptr(),
        What::Dialog(_) => TO_OPEN.0.as_ptr(),
        What::Item(_) => ITEM.0.as_ptr(),
        What::Items(_) => ITEMS.0.as_ptr(),
        What::Folder(_) => FOLDER.0.as_ptr(),
        What::Names(..) => NAMES.0.as_ptr(),
        What::Hints => HINTS.0.as_ptr(),
        What::Jobs(_) => JOBS.0.as_ptr(),
    };
    alloc::boxed::Box::into_raw(alloc::boxed::Box::new(Obj { table: table as _, refs: AtomicU32::new(1), what }))
}
pub unsafe extern "system" fn query(o: This, id: *const Guid, out: *mut This) -> i32 {
    let ok = match (id.read_unaligned(), &(*o).what) {
        (UNKNOWN, _) | (I_MODAL | I_DIALOG, What::Dialog(_)) | (I_ITEM, What::Item(_)) | (I_ITEMS, What::Items(_)) => true,
        (I_OPEN, What::Dialog(d)) => !d.q.save,
        (I_SAVE, What::Dialog(d)) => d.q.save,
        (I_HINTS | I_HINTS2, What::Hints) | (I_MOVER, What::Jobs(_)) => true,
        (id, w) => folder::is(id, w),
    };
    *out = if ok { o } else { core::ptr::null_mut() };
    if ok { add(o); 0 } else { NO_INTERFACE }
}
unsafe extern "system" fn add(o: This) -> u32 { (*o).refs.fetch_add(1, Ordering::Relaxed) + 1 }
pub unsafe extern "system" fn release(o: This) -> u32 {
    let n = (*o).refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if n == 0 { drop(alloc::boxed::Box::from_raw(o)); }
    n
}
/// Quello che non facciamo ma non cambia niente (0), e quello che non c'è.
const fn fine(n: usize) -> *const () { com::mute::<0>(n) }
const fn none(n: usize) -> *const () { com::mute::<{ com::NOT_DONE }>(n) }

unsafe fn dialog<'a>(o: This) -> &'a mut Dialog {
    match &mut (*o).what { What::Dialog(d) => d, _ => ExitProcess(3) }
}
unsafe fn path<'a>(o: This) -> &'a [u16] {
    if o.is_null() { return &[]; }
    match &(*o).what { What::Item(p) => p, _ => &[] }
}
/// Un testo in memoria che il programma libera.
pub unsafe fn hand(s: &[u16], out: *mut *mut u16) -> i32 {
    let p = CoTaskMemAlloc(2 * s.len() + 2) as *mut u16;
    *out = p;
    if p.is_null() { return FAIL; }
    copy(s, p, s.len() + 1);
    0
}
unsafe extern "system" fn show(o: This, owner: Hwnd) -> i32 {
    let d = dialog(o);
    let (many, dir) = (d.options & 0x200 != 0, d.options & 0x20 != 0);
    (d.q.many, d.q.folder) = (many, dir);
    loop {
        let d = dialog(o);
        match ask(owner, &d.q) {
            Ok(Some((v, kind))) => (d.got, d.q.kind) = (v, kind),
            Ok(None) => return CANCEL,
            Err(_) => return FAIL,
        }
        // `OnFileOk`: Qt i file li prende qui. Con 1 non gli vanno bene, e si sceglie ancora.
        let r = if d.sink != 0 { core::mem::transmute::<usize, unsafe extern "system" fn(usize, This) -> i32>(slot(d.sink, 3))(d.sink, o) } else { 0 };
        match dialog(o).shut.take() {
            Some(r) => return r,
            None if r != 1 => return 0,
            None => {}
        }
    }
}
/// La funzione numero `n` di un oggetto del programma.
unsafe fn slot(o: usize, n: usize) -> usize { *(*(o as *const *const usize)).add(n) }
unsafe extern "system" fn set_kinds(o: This, n: u32, v: *const [*const u16; 2]) -> i32 {
    dialog(o).q.kinds = (0..n as usize).map(|i| { let [a, b] = *v.add(i); (units(a).to_vec(), units(b).to_vec()) }).collect();
    0
}
unsafe extern "system" fn set_kind(o: This, n: u32) -> i32 { dialog(o).q.kind = n.saturating_sub(1); 0 }
unsafe extern "system" fn get_kind(o: This, n: *mut u32) -> i32 { *n = dialog(o).q.kind + 1; 0 }
unsafe extern "system" fn advise(o: This, who: usize, n: *mut u32) -> i32 {
    core::mem::transmute::<usize, unsafe extern "system" fn(usize) -> u32>(slot(who, 1))(who);
    leave(core::mem::replace(&mut dialog(o).sink, who));
    *n = 1;
    0
}
unsafe extern "system" fn unadvise(o: This, _n: u32) -> i32 { leave(core::mem::take(&mut dialog(o).sink)); 0 }
unsafe extern "system" fn shut(o: This, r: i32) -> i32 { dialog(o).shut = Some(r); 0 }
/// Un oggetto del programma che non serve più.
unsafe fn leave(o: usize) { if o != 0 { core::mem::transmute::<usize, unsafe extern "system" fn(usize) -> u32>(slot(o, 2))(o); } }
unsafe extern "system" fn set_options(o: This, f: u32) -> i32 { dialog(o).options = f; 0 }
unsafe extern "system" fn get_options(o: This, f: *mut u32) -> i32 { *f = dialog(o).options; 0 }
unsafe extern "system" fn first_dir(o: This, i: This) -> i32 { let d = dialog(o); if d.q.dir.is_empty() { d.q.dir = path(i).to_vec(); } 0 }
unsafe extern "system" fn set_dir(o: This, i: This) -> i32 { dialog(o).q.dir = path(i).to_vec(); 0 }
unsafe extern "system" fn get_dir(o: This, i: *mut This) -> i32 { *i = new(What::Item(dialog(o).q.dir.clone())); 0 }
unsafe extern "system" fn set_name(o: This, s: *const u16) -> i32 { dialog(o).q.name = units(s).to_vec(); 0 }
unsafe extern "system" fn get_name(o: This, s: *mut *mut u16) -> i32 {
    let d = dialog(o);
    let n = d.got.first().unwrap_or(&d.q.name);
    hand(&n[n.iter().rposition(|&c| c == 92).map_or(0, |i| i + 1)..], s)
}
unsafe extern "system" fn set_title(o: This, s: *const u16) -> i32 { dialog(o).q.title = units(s).to_vec(); 0 }
unsafe extern "system" fn set_ext(o: This, s: *const u16) -> i32 { dialog(o).q.ext = units(s).to_vec(); 0 }
unsafe extern "system" fn result(o: This, i: *mut This) -> i32 {
    let v = dialog(o).got.first();
    *i = v.map_or(core::ptr::null_mut(), |p| new(What::Item(p.clone())));
    if v.is_some() { 0 } else { FAIL }
}
unsafe extern "system" fn results(o: This, i: *mut This) -> i32 { *i = new(What::Items(dialog(o).got.clone())); 0 }

unsafe extern "system" fn parent(o: This, i: *mut This) -> i32 {
    let p = path(o);
    let n = p.iter().rposition(|&c| c == 92).unwrap_or(0);
    *i = if n > 2 { new(What::Item(p[..n].to_vec())) } else { core::ptr::null_mut() };
    if n > 2 { 0 } else { FAIL }
}
unsafe extern "system" fn display(o: This, how: u32, s: *mut *mut u16) -> i32 {
    let p = path(o);
    match how {
        // Il percorso intero, oppure solo il nome.
        0x8005_8000 | 0x8002_8000 | 0x8004_C000 => hand(p, s),
        0x8006_8000 => { *s = core::ptr::null_mut(); FAIL }
        _ => hand(&p[p.iter().rposition(|&c| c == 92).map_or(0, |i| i + 1)..], s),
    }
}
unsafe extern "system" fn attributes(o: This, mask: u32, a: *mut u32) -> i32 {
    let p: Vec<u16> = path(o).iter().copied().chain([0]).collect();
    let f = GetFileAttributesW(p.as_ptr());
    // Del disco; una cartella ha anche quel segno.
    *a = mask & (0x4000_0000 | if f != u32::MAX && f & 16 != 0 { 0x2000_0000 } else { 0 });
    (*a != mask) as i32
}
unsafe extern "system" fn compare(o: This, p: This, _how: u32, n: *mut i32) -> i32 { *n = (path(o) != path(p)) as i32; *n }
unsafe fn list<'a>(o: This) -> &'a [Vec<u16>] {
    match &(*o).what { What::Items(v) => v, _ => &[] }
}
unsafe extern "system" fn count(o: This, n: *mut u32) -> i32 { *n = list(o).len() as u32; 0 }
unsafe extern "system" fn item_at(o: This, i: u32, out: *mut This) -> i32 {
    let v = list(o).get(i as usize);
    *out = v.map_or(core::ptr::null_mut(), |p| new(What::Item(p.clone())));
    if v.is_some() { 0 } else { FAIL }
}

/// Un file che va nella cartella `d`, col nome nuovo se c'è: si fa tutto con `perform`.
unsafe fn job(o: This, i: This, d: &[u16], name: *const u16, copy: bool) -> i32 {
    let (p, What::Jobs(v)) = (path(i), &mut (*o).what) else { return FAIL };
    v.push((p.to_vec(), files::join(d, if name.is_null() { files::last(p) } else { units(name) }), copy));
    0
}
unsafe extern "system" fn rename(o: This, i: This, name: *const u16, _s: usize) -> i32 { let p = path(i); job(o, i, &p[..p.len() - files::last(p).len()], name, false) }
unsafe extern "system" fn shift(o: This, i: This, d: This, name: *const u16, _s: usize) -> i32 { job(o, i, path(d), name, false) }
unsafe extern "system" fn twice(o: This, i: This, d: This, name: *const u16, _s: usize) -> i32 { job(o, i, path(d), name, true) }
unsafe extern "system" fn perform(o: This) -> i32 {
    let What::Jobs(v) = &mut (*o).what else { return FAIL };
    core::mem::take(v).iter().map(|(a, b, copy)| files::carry(a, b, files::attr(a).is_some_and(|a| a & files::DIR != 0), *copy)).find(|&e| e != 0).map_or(0, |e| (0x8007_0000 | e) as i32)
}
unsafe extern "system" fn stopped(_o: This, b: *mut i32) -> i32 { *b = 0; 0 }

/// Le tabelle, nell'ordine che i programmi conoscono.
struct Table(&'static [*const ()]);
// SAFETY: solo indirizzi di funzioni.
unsafe impl Sync for Table {}
macro_rules! table { ($($n:ident: $($f:expr)*;)*) => { $(static $n: Table = Table(&[$($f as *const ()),*]);)* } }
table! {
    TO_OPEN: query add release show set_kinds set_kind get_kind advise unadvise set_options get_options first_dir set_dir get_dir result set_name get_name set_title fine(2) fine(2)
        result fine(3) set_ext shut fine(2) fine(1) fine(2) results results;
    TO_SAVE: query add release show set_kinds set_kind get_kind advise unadvise set_options get_options first_dir set_dir get_dir result set_name get_name set_title fine(2) fine(2)
        result fine(3) set_ext shut fine(2) fine(1) fine(2) save_as fine(2) fine(3) none(2) fine(5);
    ITEM: query add release none(5) parent display attributes compare;
    ITEMS: query add release none(5) none(4) none(4) none(4) count item_at none(2);
    FOLDER: query add release parse children bind bind sort view traits part label none(6);
    NAMES: query add release take skip again twin;
    HINTS: query add release fine(5) fine(2) fine(2) fine(2);
    JOBS: query add release fine(3) fine(2) fine(2) fine(2) fine(2) fine(2) fine(2) none(2) none(2) rename none(3) shift none(3) twice none(3) none(3) none(2) none(6) perform stopped;
}
unsafe extern "system" fn save_as(o: This, i: This) -> i32 {
    let (q, p) = (&mut dialog(o).q, path(i));
    let n = p.iter().rposition(|&c| c == 92).map_or(0, |i| i + 1);
    (q.dir, q.name) = (p[..n].to_vec(), p[n..].to_vec());
    0
}

/// `BROWSEINFO`: una cartella, come elenco di pezzi. In `name` il suo nome.
unsafe fn browse(p: *const usize, wide: bool) -> *mut u8 {
    let q = Ask { folder: true, title: lines(*p.add(3), wide), ..Ask::default() };
    let Ok(Some((v, _))) = ask(*p, &q) else { return core::ptr::null_mut() };
    let mut d = v[0].clone();
    let n = d.iter().rposition(|&c| c == 92).map_or(0, |i| i + 1);
    if *p.add(2) != 0 { comdlg::put(&d[n..], *p.add(2), 260, wide); }
    d.push(0);
    ILCreateFromPathW(d.as_ptr())
}

#[link(name = "kernel32")]
extern "system" {
    fn GetLastError() -> u32;
    fn CreateProcessW(app: *const u16, cmd: *const u16, p: usize, t: usize, i: i32, how: u32, env: usize, dir: *const u16, si: *const u32, o: *mut [usize; 4]) -> i32;
}

/// Un indirizzo del web lo apre il Browser, se la persona vuole; un programma che sta con questo si avvia (in `h` il suo
/// processo, se serve). Altri file non si aprono: il numero dell'errore, fino a 32.
unsafe fn open([file, args, dir]: [usize; 3], wide: bool, h: Option<&mut usize>) -> usize {
    let get = |p: usize| if p == 0 { Vec::new() } else { text(p, wide).0 };
    let (t, args, mut dir) = (get(file), get(args), get(dir));
    if HaikuWindow(0, 13, t.as_ptr() as usize, t.len()) != 0 { return 42; }
    let (mut cmd, mut o) = (alloc::vec![34], [0; 4]);
    cmd.extend(t);
    cmd.extend([34, 32]);
    cmd.extend(args);
    cmd.push(0);
    dir.push(0);
    if CreateProcessW(core::ptr::null(), cmd.as_ptr(), 0, 0, 0, 0, 0, if dir.len() > 1 { dir.as_ptr() } else { core::ptr::null() }, [0; 26].as_ptr(), &mut o) == 0 {
        return if GetLastError() == 2 { 2 } else { 5 };
    }
    CloseHandle(o[1]);
    match h { Some(h) => *h = o[0], None => { CloseHandle(o[0]); } }
    42
}
/// `SHELLEXECUTEINFO`: il processo lo vuole chi chiede `SEE_MASK_NOCLOSEPROCESS`.
unsafe fn open_ex(p: *mut usize, wide: bool) -> i32 {
    let keep = *(p as *const u32).add(1) & 0x40 != 0;
    // Il primo puntatore è `hwnd`: a 32 bit dopo due parole, qui dopo una.
    let p = p.add(off(0, 1));
    *p.add(13) = 0;
    // Il file, a parole o come elenco di pezzi (`lpIDList`).
    let (mut b, mut file, list) = ([0u16; 260], *p.add(3), *p.add(8));
    if file == 0 && wide && list != 0 && SHGetPathFromIDListW(list as _, b.as_mut_ptr()) != 0 { file = b.as_ptr() as usize; }
    let r = open([file, *p.add(4), *p.add(5)], wide, keep.then(|| &mut *p.add(13)));
    *p.add(7) = r;
    (r > 32) as i32
}

/// Chi fa gli oggetti `class`: una libreria che un programma di installazione ha scritto nel registro.
unsafe fn factory(class: Guid, id: *const Guid, out: *mut This) -> i32 {
    let mut name = [0u16; 39];
    StringFromGUID2(&class, name.as_mut_ptr(), 39);
    let key = alloc::format!("CLSID\\{}\\InprocServer32\0", String::from_utf16_lossy(&name[..38])).encode_utf16().collect::<Vec<_>>();
    let (mut file, mut n) = ([0u16; 260], 520);
    *out = core::ptr::null_mut();
    if RegGetValueW(0x8000_0000u32 as i32 as usize, key.as_ptr(), core::ptr::null(), 6, 0, file.as_mut_ptr(), &mut n) != 0 { return NO_CLASS; }
    let f = GetProcAddress(LoadLibraryExW(file.as_ptr(), 0, 8), c"DllGetClassObject".as_ptr().cast());
    if f == 0 { return NO_CLASS; }
    core::mem::transmute::<usize, unsafe extern "system" fn(*const Guid, *const Guid, *mut This) -> i32>(f)(&class, id, out)
}

w! {
    fn CoGetClassObject(class: *const Guid, _how: u32, _where: usize, id: *const Guid, out: *mut This) -> i32 { factory(class.read_unaligned(), id, out) }
    fn SHBrowseForFolderW(p: *const usize) -> *mut u8 { browse(p, true) }
    fn SHBrowseForFolderA(p: *const usize) -> *mut u8 { browse(p, false) }
    fn CoCreateInstance(class: *const Guid, outer: usize, _how: u32, id: *const Guid, out: *mut This) -> i32 {
        // Come nascono da Windows: file che ci sono, o conferma prima di sostituire.
        let class = class.read_unaligned();
        if class == link::CLASS {
            let o = link::new();
            let r = link::query(o, id, out as _);
            link::release(o);
            return r;
        }
        let dialog = |save| What::Dialog(Dialog { q: Ask { save, ..Ask::default() }, options: if save { 0x800A } else { 0x1808 }, ..Dialog::default() });
        let o = new(match class { OPEN => dialog(false), SAVE => dialog(true), HINTER => What::Hints, MOVER => What::Jobs(Vec::new()), _ => {
            let mut f = core::ptr::null_mut();
            let r = factory(class, &I_FACTORY, &mut f);
            if r < 0 { *out = f; return r; }
            let r = call!(f as *mut *const usize, 3, (outer => usize, id => *const Guid, out => *mut This) -> i32);
            call!(f as *mut *const usize, 2, () -> u32);
            return r;
        } });
        let r = query(o, id, out);
        release(o);
        r
    }
    fn SHCreateItemFromParsingName(p: *const u16, _ctx: usize, id: *const Guid, out: *mut This) -> i32 {
        let o = new(What::Item(units(p).to_vec()));
        let r = query(o, id, out);
        release(o);
        r
    }
    fn SHParseDisplayName(p: *const u16, _b: usize, o: *mut *mut u8, _in: u32, out: *mut u32) -> i32 { *o = ILCreateFromPathW(p); if !out.is_null() { *out = 0; } if (*o).is_null() { FAIL } else { 0 } }
    fn SHCreateShellItemArrayFromShellItem(i: This, id: *const Guid, out: *mut This) -> i32 {
        let o = new(What::Items(alloc::vec![path(i).to_vec()]));
        let r = query(o, id, out);
        release(o);
        r
    }
    fn SHCreateShellItem(_up: usize, _f: usize, p: *const u16, out: *mut This) -> i32 {
        let mut b = [0u16; 260];
        if SHGetPathFromIDListW(p, b.as_mut_ptr()) == 0 { *out = core::ptr::null_mut(); return FAIL; }
        *out = new(What::Item(units(b.as_ptr()).to_vec()));
        0
    }
    fn SHGetPropertyStoreFromParsingName(_p: usize, _b: usize, _f: u32, _i: usize, o: *mut usize) -> i32 { *o = 0; FAIL }
    fn PathIsNetworkPathW(p: *const u16) -> i32 { units(p).starts_with(&[92, 92]) as i32 }
    fn PathIsContentTypeW(_p: usize, _t: usize) -> i32 { 0 }
    /// Un percorso accorciato in mezzo finché sta in `w` punti.
    fn PathCompactPathW(d: usize, p: *mut u16, w: u32) -> i32 {
        let own = if d == 0 { dc::CreateCompatibleDC(0) } else { d };
        let all = units(p).to_vec();
        let fits = |t: &[u16]| { let mut z = (0, 0); text::GetTextExtentPoint32W(own, t.as_ptr(), t.len() as i32, &mut z); z.0 <= w as i32 };
        let cut = all.iter().rposition(|&c| c == 0x5C).unwrap_or(all.len());
        let mut t = all.clone();
        for n in (0..=cut).rev() { if fits(&t) { break; } t = all[..n].iter().copied().chain([0x2E; 3]).chain(all[cut..].iter().copied()).collect(); }
        copy(&t, p, all.len().max(t.len().min(259)) + 1);
        if d == 0 { dc::DeleteDC(own); }
        1
    }
    // Chi legge lo schermo ad alta voce (`oleacc`) lo fa la scrivania.
    fn CreateStdAccessibleObject(_h: Hwnd, _k: i32, _i: usize, o: *mut usize) -> i32 { *o = 0; FAIL }
    fn AccessibleObjectFromWindow(_h: Hwnd, _k: u32, _i: usize, o: *mut usize) -> i32 { *o = 0; FAIL }
    fn LresultFromObject(_i: usize, _w: usize, _o: usize) -> isize { 0 }
    // Programmi che si parlano con DDE: non ce ne sono.
    fn ReuseDDElParam(l: isize, _a: u32, _b: u32, _x: usize, _y: usize) -> isize { l }
    fn UnpackDDElParam(_m: u32, _l: isize, a: *mut usize, b: *mut usize) -> i32 { for p in [a, b] { if !p.is_null() { *p = 0; } } 0 }
    fn FreeDDElParam(_m: u32, _l: isize) -> i32 { 1 }
    /// `STGMEDIUM`: che cos'è, il posto, e chi lo lascia al suo posto.
    fn ReleaseStgMedium(m: *mut usize) {
        let (kind, p, who) = (*m as u32, *m.add(1), *m.add(2));
        match kind { _ if p == 0 => {} _ if who != 0 => leave(who), 1 => { GlobalFree(p); } 4 | 8 => leave(p), 16 => { dc::DeleteObject(p); } _ => {} }
        *m = 0;
    }
    /// L'area delle notifiche non c'è: il programma lo sa, e non ci nasconde le sue finestre.
    fn Shell_NotifyIconW(_what: u32, _p: usize) -> i32 { 0 }
    fn Shell_NotifyIconA(_what: u32, _p: usize) -> i32 { 0 }
    fn ExtractIconW(_i: usize, _p: usize, _n: u32) -> usize { 0 }
    fn ExtractIconA(_i: usize, _p: usize, _n: u32) -> usize { 0 }
    fn ExtractIconExW(_p: usize, _i: i32, _a: usize, _b: usize, _n: u32) -> u32 { 0 }
    fn ExtractIconExA(_p: usize, _i: i32, _a: usize, _b: usize, _n: u32) -> u32 { 0 }
    fn SHAppBarMessage(_m: u32, _d: usize) -> usize { 0 }
    fn SetCurrentProcessExplicitAppUserModelID(_p: usize) -> i32 { 0 }
    fn ShellExecuteW(_h: Hwnd, _v: usize, f: usize, a: usize, d: usize, _s: i32) -> usize { open([f, a, d], true, None) }
    fn ShellExecuteA(_h: Hwnd, _v: usize, f: usize, a: usize, d: usize, _s: i32) -> usize { open([f, a, d], false, None) }
    fn ShellExecuteExW(p: *mut usize) -> i32 { open_ex(p, true) }
    fn ShellExecuteExA(p: *mut usize) -> i32 { open_ex(p, false) }
    fn ShellAboutW(h: Hwnd, app: *const u16, more: *const u16, _i: usize) -> i32 { dlg::MessageBoxW(h, if more.is_null() { app } else { more }, app, 0); 1 }
}
