//! `ole32` e `oleaut32` senza finestre: un pezzo di memoria letto come un file (`IStream`), le file di valori
//! (`SAFEARRAY`), e i valori che cambiano genere (`VARIANT`).
use crate::k32::{FileTimeToSystemTime, GetDateFormatW, GetTimeFormatW, GlobalAlloc, GlobalFree, GlobalReAlloc, GlobalSize, SystemTimeToFileTime};
use crate::shell::*;
use crate::*;
use alloc::boxed::Box;
use core::ptr::copy_nonoverlapping as copy;

const NOT_IMPL: i32 = 0x8000_4001u32 as i32;
const NO_INTERFACE: i32 = 0x8000_4002u32 as i32;
const FAIL: i32 = 0x8000_4005u32 as i32;
const NO_MEMORY: i32 = 0x8007_000Eu32 as i32;
const WRONG: i32 = 0x8007_0057u32 as i32;
const BAD_TYPE: i32 = 0x8002_0005u32 as i32;
const BAD_INDEX: i32 = 0x8002_000Bu32 as i32;

// ---- Memoria come un file ----

/// Dove si è arrivati, e la memoria (`HGLOBAL`: da noi è il suo indirizzo), che è del programma se l'ha data lui.
#[repr(C)]
pub struct Stream { table: *const usize, refs: AtomicU32, mem: usize, len: usize, at: usize, own: bool }
type This = *mut Stream;
/// Le funzioni di `IStream`, nel suo ordine.
struct Table([*const (); 14]);
// SAFETY: solo indirizzi di funzioni, mai cambiati.
unsafe impl Sync for Table {}

unsafe extern "system" fn s_query(o: This, id: *const u128, out: *mut This) -> i32 {
    // `IUnknown`, `ISequentialStream`, `IStream`.
    let ok = matches!(id.read_unaligned(), 0x4600_0000_0000_00C0_0000_0000_0000_0000 | 0x3D77_1C00_AA00_1D1C_11CE_2A1C_0C73_3A30 | 0x4600_0000_0000_00C0_0000_0000_0000_000C);
    *out = if ok { s_more(o); o } else { null() };
    if ok { 0 } else { NO_INTERFACE }
}
fn null<T>() -> *mut T { core::ptr::null_mut() }
unsafe extern "system" fn s_more(o: This) -> u32 { (*o).refs.fetch_add(1, Ordering::Relaxed) + 1 }
unsafe extern "system" fn s_less(o: This) -> u32 {
    let n = (*o).refs.fetch_sub(1, Ordering::Relaxed) - 1;
    if n == 0 {
        if (*o).own { GlobalFree((*o).mem as _); }
        drop(Box::from_raw(o));
    }
    n
}
unsafe extern "system" fn s_read(o: This, to: *mut u8, n: u32, got: *mut u32) -> i32 {
    let o = &mut *o;
    let k = (n as usize).min(o.len.saturating_sub(o.at));
    copy((o.mem + o.at) as *const u8, to, k);
    o.at += k;
    if !got.is_null() { *got = k as u32; }
    if k < n as usize { 1 } else { 0 }
}
unsafe extern "system" fn s_write(o: This, from: *const u8, n: u32, got: *mut u32) -> i32 {
    let end = (*o).at + n as usize;
    if end > (*o).len && s_size(o, end as u64) != 0 { return 0x8003_0070u32 as i32; }
    copy(from, ((*o).mem + (*o).at) as *mut u8, n as usize);
    (*o).at = end;
    if !got.is_null() { *got = n; }
    0
}
unsafe extern "system" fn s_seek(o: This, d: i64, from: u32, at: *mut u64) -> i32 {
    let o = &mut *o;
    let base = match from { 0 => 0, 1 => o.at, 2 => o.len, _ => return 0x8003_0001u32 as i32 } as i64;
    let Some(p) = base.checked_add(d).filter(|&p| p >= 0) else { return 0x8003_0019u32 as i32 };
    o.at = p as usize;
    if !at.is_null() { *at = p as u64; }
    0
}
unsafe extern "system" fn s_size(o: This, n: u64) -> i32 {
    let o = &mut *o;
    if n as usize > GlobalSize(o.mem as _) {
        // Un po' di più, per chi scrive a pezzetti.
        let p = GlobalReAlloc(o.mem as _, (n as usize).max(o.len * 3 / 2), 0x42) as usize;
        if p == 0 { return NO_MEMORY; }
        o.mem = p;
    }
    o.len = n as usize;
    0
}
unsafe extern "system" fn s_copy(o: This, to: *mut *const usize, n: u64, read: *mut u64, wrote: *mut u64) -> i32 {
    let k = (n as usize).min((*o).len.saturating_sub((*o).at));
    let mut done = 0;
    let write: unsafe extern "system" fn(*mut *const usize, *const u8, u32, *mut u32) -> i32 = core::mem::transmute(*(*to).add(4));
    let r = write(to, ((*o).mem + (*o).at) as *const u8, k as u32, &mut done);
    (*o).at += k;
    if !read.is_null() { *read = k as u64; }
    if !wrote.is_null() { *wrote = done as u64; }
    r
}
unsafe extern "system" fn s_commit(_o: This, _f: u32) -> i32 { 0 }
unsafe extern "system" fn s_revert(_o: This) -> i32 { 0 }
unsafe extern "system" fn s_lock(_o: This, _a: u64, _n: u64, _k: u32) -> i32 { 0x8003_0001u32 as i32 }
/// `STATSTG`: senza nome, un file di tanti byte.
unsafe extern "system" fn s_stat(o: This, to: *mut usize, _f: u32) -> i32 {
    to.write_bytes(0, 64 / P + 2);
    (*to.add(1), *(to.add(2) as *mut u64)) = (2, (*o).len as u64);
    0
}
unsafe extern "system" fn s_clone(_o: This, out: *mut This) -> i32 { *out = null(); NOT_IMPL }
static STREAM: Table = Table([s_query as _, s_more as _, s_less as _, s_read as _, s_write as _, s_seek as _, s_size as _, s_copy as _, s_commit as _, s_revert as _, s_lock as _, s_lock as _, s_stat as _, s_clone as _]);
unsafe fn stream(mem: usize, len: usize, own: bool) -> This {
    Box::into_raw(Box::new(Stream { table: &raw const STREAM as _, refs: AtomicU32::new(1), mem, len, at: 0, own }))
}

/// `IMalloc`: la memoria di `CoTaskMemAlloc` come oggetto. Uno solo per tutti, che non finisce mai.
static MALLOC: Table = {
    unsafe extern "system" fn query(o: usize, id: *const u128, out: *mut usize) -> i32 {
        // `IUnknown`, `IMalloc`.
        let ok = matches!(id.read_unaligned(), 0x4600_0000_0000_00C0_0000_0000_0000_0000 | 0x4600_0000_0000_00C0_0000_0000_0000_0002);
        *out = if ok { o } else { 0 };
        if ok { 0 } else { NO_INTERFACE }
    }
    unsafe extern "system" fn one(_o: usize) -> u32 { 1 }
    unsafe extern "system" fn alloc(_o: usize, n: usize) -> *mut u8 { CoTaskMemAlloc(n) }
    unsafe extern "system" fn again(_o: usize, p: *mut u8, n: usize) -> *mut u8 { CoTaskMemRealloc(p, n) }
    unsafe extern "system" fn free(_o: usize, p: *mut u8) { CoTaskMemFree(p) }
    unsafe extern "system" fn size(_o: usize, p: *mut u8) -> usize { if p.is_null() { usize::MAX } else { GlobalSize(p) } }
    unsafe extern "system" fn mine(_o: usize, p: usize) -> i32 { if p == 0 { -1 } else { 1 } }
    unsafe extern "system" fn tidy(_o: usize) {}
    Table([query as _, one as _, one as _, alloc as _, again as _, free as _, size as _, mine as _, tidy as _, core::ptr::null(), core::ptr::null(), core::ptr::null(), core::ptr::null(), core::ptr::null()])
};
static THE_MALLOC: Table1 = Table1(&raw const MALLOC as _);
struct Table1(*const ());
// SAFETY: solo l'indirizzo di una tabella ferma.
unsafe impl Sync for Table1 {}

// ---- File di valori ----

/// `SAFEARRAY`; i limiti (quanti, dal numero) vanno dall'ultima misura alla prima. Il genere sta 4 byte prima.
#[repr(C)]
pub struct Array { dims: u16, flags: u16, each: u32, locks: u32, data: *mut u8, b: [(u32, i32); 1] }

fn wide_of(kind: u16) -> usize {
    match kind { 16 | 17 => 1, 2 | 11 | 18 => 2, 3 | 4 | 10 | 19 | 22 | 23 => 4, 8 | 9 | 13 => P, 12 => size_of::<Variant>(), _ => 8 }
}
unsafe fn bounds<'a>(a: *mut Array) -> &'a mut [(u32, i32)] {
    core::slice::from_raw_parts_mut((&raw mut (*a).b) as *mut (u32, i32), (*a).dims as usize)
}
unsafe fn count(a: *mut Array) -> usize {
    bounds(a).iter().map(|b| b.0 as usize).product()
}
unsafe fn kind(a: *mut Array) -> u16 { *(a as *const u32).sub(1) as u16 }
/// Dov'è un valore: i numeri del programma vanno dalla prima misura.
unsafe fn cell(a: *mut Array, at: *const i32) -> Option<*mut u8> {
    let b = bounds(a);
    let mut o = 0;
    for (i, b) in b.iter().enumerate() {
        let k = (*at.add((*a).dims as usize - 1 - i)).wrapping_sub(b.1) as u32;
        if k >= b.0 { return None; }
        o = o * b.0 as usize + k as usize;
    }
    Some((*a).data.add(o * (*a).each as usize))
}
/// Lascia i valori da `from` in poi: testi, oggetti e valori di ogni genere.
unsafe fn drop_from(a: *mut Array, from: usize) {
    let k = kind(a);
    for i in from..count(a) {
        let p = (*a).data.add(i * (*a).each as usize);
        match k {
            12 => { VariantClear(p as _); }
            8 | 9 | 13 => { let mut v = variant(k, *(p as *const usize) as u64); VariantClear(&mut v); *(p as *mut usize) = 0; }
            _ => {}
        }
    }
}
/// Copia un valore del genere `k`.
unsafe fn put(k: u16, from: *const u8, to: *mut u8) {
    match k {
        12 => { VariantCopy(to as _, from as _); }
        8 | 9 | 13 => { let v = variant(k, *(from as *const usize) as u64); let mut n = EMPTY; VariantCopy(&mut n, &v); *(to as *mut usize) = n[1] as usize; }
        _ => copy(from, to, wide_of(k)),
    }
}

// ---- Valori ----

/// `VARIANT`: il genere, il valore, e a 64 bit un posto in più.
pub type Variant = [u64; if SMALL { 2 } else { 3 }];
pub const EMPTY: Variant = [0; _];
pub fn variant(kind: u16, x: u64) -> Variant { let mut v = EMPTY; (v[0], v[1]) = (kind as u64, x); v }

enum Val { Int(i64), Real(f64), Text(Vec<u16>) }
unsafe fn value(v: *const Variant) -> Option<Val> {
    let (k, x) = ((*v)[0] as u16, (*v)[1]);
    Some(match k & 0xFFF {
        0 => Val::Int(0),
        _ if k & 0x4000 != 0 => return value(&deref(v)),
        2 | 11 => Val::Int(x as i16 as i64),
        3 | 10 | 22 => Val::Int(x as i32 as i64),
        16 => Val::Int(x as i8 as i64),
        17 => Val::Int(x as u8 as i64),
        18 => Val::Int(x as u16 as i64),
        19 | 23 => Val::Int(x as u32 as i64),
        20 | 21 => Val::Int(x as i64),
        4 => Val::Real(f32::from_bits(x as u32) as f64),
        5 | 7 => Val::Real(f64::from_bits(x)),
        6 => Val::Real(x as i64 as f64 / 10_000.0),
        8 => Val::Text(if x as usize == 0 { Vec::new() } else { core::slice::from_raw_parts(x as *const u16, SysStringLen(x as _) as usize).to_vec() }),
        _ => return None,
    })
}
/// Un valore che sta altrove (`VT_BYREF`), portato qui.
unsafe fn deref(v: *const Variant) -> Variant {
    let (k, p) = ((*v)[0] as u16, (*v)[1] as *const u8);
    if k & 0x4000 == 0 { return *v; }
    let k = k & !0x4000;
    if k == 12 { return *(p as *const Variant); }
    let mut n = variant(k, 0);
    copy(p, &raw mut n[1] as *mut u8, wide_of(k).min(8));
    n
}
/// Da giorni dopo il 30/12/1899 a pezzi da 100 ns dopo il 1601. Prima di allora la parte del giorno conta lo stesso in avanti.
fn ticks(d: f64) -> u64 {
    let day = d as i64;
    let part = (d - day as f64).abs();
    ((day + 109_205) as f64 * 864e9 + (part * 86400.0 * 1000.0 + 0.5) as i64 as f64 * 1e4) as i64 as u64
}

k! {
    fn CreateStreamOnHGlobal(h: usize, own: i32, out: *mut This) -> i32 {
        let (h, n) = if h == 0 { (GlobalAlloc(0x42, 0) as usize, 0) } else { (h, GlobalSize(h as _)) };
        *out = stream(h, n, own != 0);
        0
    }
    fn GetHGlobalFromStream(o: This, h: *mut usize) -> i32 { if (*o).table != &raw const STREAM as _ { return WRONG; } *h = (*o).mem; 0 }
    fn SHCreateMemStream(p: *const u8, n: u32) -> This {
        let h = GlobalAlloc(0x42, n as usize) as *mut u8;
        if h.is_null() { return null(); }
        copy(p, h, if p.is_null() { 0 } else { n as usize });
        stream(h as usize, if p.is_null() { 0 } else { n as usize }, true)
    }
    /// Un file letto tutto; scriverlo così ancora no.
    fn SHCreateStreamOnFileEx(p: *const u16, how: u32, _attr: u32, _new: i32, _t: usize, out: *mut This) -> i32 {
        *out = null();
        if how & 0x1003 != 0 { return NOT_IMPL; }
        let f = CreateFileW(p, 0x8000_0000, 3, 0, 3, 0, 0);
        if f == BAD { return 0x8007_0000u32 as i32 | GetLastError() as i32; }
        let mut n = 0;
        SetFilePointerEx(f, 0, &mut n, 2);
        SetFilePointerEx(f, 0, null(), 0);
        let o = SHCreateMemStream(core::ptr::null(), n as u32);
        if !o.is_null() {
            s_size(o, n as u64);
            let mut got = 0;
            ReadFile(f, (*o).mem as *mut u8, n as u32, &mut got, 0);
            *out = o;
        }
        CloseHandle(f);
        if o.is_null() { NO_MEMORY } else { 0 }
    }
    fn SHCreateStreamOnFileW(p: *const u16, how: u32, out: *mut This) -> i32 { SHCreateStreamOnFileEx(p, how, 0, 0, 0, out) }

    fn SafeArrayCreate(k: u16, dims: u32, b: *const (u32, i32)) -> *mut Array {
        if dims == 0 || dims > 60 { return null(); }
        let n = (0..dims as usize).try_fold(wide_of(k), |n, i| n.checked_mul((*b.add(i)).0 as usize)).filter(|&n| n < 1 << 31);
        let Some(n) = n else { return null() };
        let p = HeapAlloc(GetProcessHeap(), 8, 16 + 24 + 8 * dims as usize);
        let data = HeapAlloc(GetProcessHeap(), 8, n.max(1));
        if p.is_null() || data.is_null() { return null(); }
        let a = p.add(16) as *mut Array;
        *(a as *mut u32).sub(1) = k as u32;
        ((*a).dims, (*a).flags, (*a).each, (*a).data) = (dims as u16, 0x80 | match k { 8 => 0x100, 9 => 0x400, 13 => 0x200, 12 => 0x800, _ => 0 }, wide_of(k) as u32, data);
        bounds(a).iter_mut().rev().enumerate().for_each(|(i, o)| *o = *b.add(i));
        a
    }
    fn SafeArrayCreateVector(k: u16, from: i32, n: u32) -> *mut Array { SafeArrayCreate(k, 1, &(n, from)) }
    fn SafeArrayDestroy(a: *mut Array) -> i32 {
        if a.is_null() { return 0; }
        if (*a).locks > 0 { return 0x8002_000Du32 as i32; }
        drop_from(a, 0);
        CoTaskMemFree((*a).data);
        CoTaskMemFree((a as *mut u8).sub(16));
        0
    }
    fn SafeArrayGetDim(a: *mut Array) -> u32 { if a.is_null() { 0 } else { (*a).dims as u32 } }
    fn SafeArrayGetElemsize(a: *mut Array) -> u32 { if a.is_null() { 0 } else { (*a).each } }
    fn SafeArrayGetVartype(a: *mut Array, k: *mut u16) -> i32 { if a.is_null() { return WRONG; } *k = kind(a); 0 }
    fn SafeArrayGetLBound(a: *mut Array, d: u32, o: *mut i32) -> i32 { if a.is_null() || d == 0 || d > (*a).dims as u32 { return BAD_INDEX; } *o = bounds(a)[(*a).dims as usize - d as usize].1; 0 }
    fn SafeArrayGetUBound(a: *mut Array, d: u32, o: *mut i32) -> i32 { if a.is_null() || d == 0 || d > (*a).dims as u32 { return BAD_INDEX; } let b = bounds(a)[(*a).dims as usize - d as usize]; *o = b.1 + b.0 as i32 - 1; 0 }
    fn SafeArrayLock(a: *mut Array) -> i32 { if a.is_null() { return WRONG; } (*a).locks += 1; 0 }
    fn SafeArrayUnlock(a: *mut Array) -> i32 { if a.is_null() || (*a).locks == 0 { return 0x8000_FFFFu32 as i32; } (*a).locks -= 1; 0 }
    fn SafeArrayAccessData(a: *mut Array, o: *mut *mut u8) -> i32 { let r = SafeArrayLock(a); *o = if r == 0 { (*a).data } else { null() }; r }
    fn SafeArrayUnaccessData(a: *mut Array) -> i32 { SafeArrayUnlock(a) }
    fn SafeArrayPtrOfIndex(a: *mut Array, at: *const i32, o: *mut *mut u8) -> i32 { match cell(a, at) { Some(p) => { *o = p; 0 } None => BAD_INDEX } }
    fn SafeArrayGetElement(a: *mut Array, at: *const i32, o: *mut u8) -> i32 {
        let Some(p) = cell(a, at) else { return BAD_INDEX };
        if kind(a) == 12 { *(o as *mut Variant) = EMPTY; }
        put(kind(a), p, o);
        0
    }
    /// Testi e oggetti arrivano come sono, gli altri col loro indirizzo.
    fn SafeArrayPutElement(a: *mut Array, at: *const i32, v: *const u8) -> i32 {
        let Some(p) = cell(a, at) else { return BAD_INDEX };
        let k = kind(a);
        let own = v as usize;
        if matches!(k, 8 | 9 | 13) { let mut old = variant(k, *(p as *const usize) as u64); put(k, &own as *const usize as _, p); VariantClear(&mut old); } else { put(k, v, p); }
        0
    }
    /// Cambia quanti ce ne sono nell'ultima misura.
    fn SafeArrayRedim(a: *mut Array, b: *const (u32, i32)) -> i32 {
        if a.is_null() || (*a).locks > 0 { return 0x8002_000Du32 as i32; }
        let row = count(a) / (bounds(a)[0].0 as usize).max(1);
        let row = if row == 0 { bounds(a)[1..].iter().map(|b| b.0 as usize).product() } else { row };
        let (old, new) = (count(a), row * (*b).0 as usize);
        if new < old { drop_from(a, new); }
        let p = HeapReAlloc(GetProcessHeap(), 8, (*a).data, (new * (*a).each as usize).max(1));
        if p.is_null() { return NO_MEMORY; }
        if new > old { core::ptr::write_bytes(p.add(old * (*a).each as usize), 0, (new - old) * (*a).each as usize); }
        (*a).data = p;
        bounds(a)[0] = *b;
        0
    }
    fn SafeArrayCopy(a: *mut Array, o: *mut *mut Array) -> i32 {
        *o = null();
        if a.is_null() { return 0; }
        let b: Vec<(u32, i32)> = bounds(a).iter().rev().copied().collect();
        let n = SafeArrayCreate(kind(a), (*a).dims as u32, b.as_ptr());
        if n.is_null() { return NO_MEMORY; }
        for i in 0..count(a) { let at = i * (*a).each as usize; put(kind(a), (*a).data.add(at), (*n).data.add(at)); }
        *o = n;
        0
    }

    fn VariantCopyInd(to: *mut Variant, v: *const Variant) -> i32 { VariantCopy(to, &deref(v)) }
    fn VariantChangeType(to: *mut Variant, v: *const Variant, _f: u16, k: u16) -> i32 {
        if (*v)[0] as u16 == k { return if core::ptr::eq(to, v) { 0 } else { VariantCopy(to, v) }; }
        let Some(x) = value(v) else { return BAD_TYPE };
        let text = |t: &[u16]| String::from_utf16_lossy(t).trim().replace(',', ".");
        let n = match k {
            0 | 1 => 0,
            8 => {
                let t: Vec<u16> = match (x, (*v)[0] as u16 & 0xFFF) {
                    (Val::Int(n), 11) => if n != 0 { "True" } else { "False" }.encode_utf16().collect(),
                    (Val::Int(n), 21) => alloc::format!("{}", n as u64).encode_utf16().collect(),
                    (Val::Int(n), _) => alloc::format!("{n}").encode_utf16().collect(),
                    (Val::Real(d), 7) => { let mut b = null(); VarBstrFromDate(d, 0, 0, &mut b); return { VariantClear(to); *to = variant(8, b as u64); 0 } }
                    (Val::Real(d), _) => alloc::format!("{d}").encode_utf16().collect(),
                    (Val::Text(t), _) => t,
                };
                SysAllocStringLen(t.as_ptr(), t.len() as u32) as u64
            }
            4..=7 => {
                let d = match x { Val::Int(n) => n as f64, Val::Real(d) => d, Val::Text(t) => match text(&t).parse() { Ok(d) => d, Err(_) => return BAD_TYPE } };
                match k { 4 => (d as f32).to_bits() as u64, 6 => (d * 10_000.0) as i64 as u64, _ => d.to_bits() }
            }
            2 | 3 | 10 | 11 | 16..=23 => {
                let n = match x {
                    Val::Int(n) => n,
                    // Alla pari, come fa Windows.
                    Val::Real(d) => libm::rint(d) as i64,
                    Val::Text(t) => match text(&t).to_lowercase().as_str() { "true" if k == 11 => 1, "false" if k == 11 => 0, s => match s.parse::<f64>() { Ok(d) => libm::rint(d) as i64, Err(_) => return BAD_TYPE } },
                };
                let (lo, hi) = match k { 2 => (i16::MIN as i64, i16::MAX as i64), 3 | 10 | 22 => (i32::MIN as i64, i32::MAX as i64), 16 => (-128, 127), 17 => (0, 255), 18 => (0, 0xFFFF), 19 | 23 => (0, 0xFFFF_FFFF), _ => (i64::MIN, i64::MAX) };
                if k == 11 { if n != 0 { 0xFFFF } else { 0 } } else if n < lo || n > hi { return 0x8002_000Au32 as i32 } else { n as u64 & if hi > 0xFFFF_FFFF { !0 } else { 0xFFFF_FFFF } }
            }
            _ => return BAD_TYPE,
        };
        VariantClear(to);
        *to = variant(k, n);
        0
    }
    fn VariantChangeTypeEx(to: *mut Variant, v: *const Variant, _l: u32, f: u16, k: u16) -> i32 { VariantChangeType(to, v, f, k) }
    fn VariantTimeToSystemTime(d: f64, o: *mut [u16; 8]) -> i32 { let t = ticks(d); FileTimeToSystemTime(&t, o as _) }
    fn SystemTimeToVariantTime(t: *const [u16; 8], o: *mut f64) -> i32 {
        let mut f = 0u64;
        if SystemTimeToFileTime(t as _, &mut f) == 0 { return 0; }
        let d = f as f64 / 864e9 - 109_205.0;
        *o = if d < 0.0 { let day = libm::floor(d); day - (d - day) } else { d };
        1
    }
    fn VarBstrFromDate(d: f64, l: u32, f: u32, o: *mut *mut u16) -> i32 {
        let mut t = [0u16; 8];
        VariantTimeToSystemTime(d, &mut t);
        let mut v = Vec::new();
        for (on, date) in [(f & 1 == 0 && (d as i64 != 0 || f & 2 != 0), true), (f & 2 == 0 && (d != d as i64 as f64 || f & 1 != 0), false)] {
            let mut b = [0u16; 64];
            if on {
                if !v.is_empty() { v.push(32); }
                if date { GetDateFormatW(l, 0, &t as *const _ as _, core::ptr::null(), b.as_mut_ptr(), 64); } else { GetTimeFormatW(l, 0, &t as *const _ as _, core::ptr::null(), b.as_mut_ptr(), 64); }
                v.extend_from_slice(units(b.as_ptr()));
            }
        }
        *o = SysAllocStringLen(v.as_ptr(), v.len() as u32);
        0
    }
    fn VarUI4FromStr(p: *const u16, _l: u32, _f: u32, o: *mut u32) -> i32 { match String::from_utf16_lossy(units(p)).trim().parse() { Ok(n) => { *o = n; 0 } Err(_) => BAD_TYPE } }
    fn GetErrorInfo(_r: u32, o: *mut usize) -> i32 { *o = 0; 1 }
    fn SetErrorInfo(_r: u32, _o: usize) -> i32 { 0 }
    fn CreateErrorInfo(o: *mut usize) -> i32 { *o = 0; NO_MEMORY }
    // Le descrizioni degli oggetti per i linguaggi a script: non ci sono script.
    fn LoadTypeLib(_p: usize, o: *mut usize) -> i32 { *o = 0; 0x8002_9C4Au32 as i32 }
    fn LoadTypeLibEx(_p: usize, _k: u32, o: *mut usize) -> i32 { *o = 0; 0x8002_9C4Au32 as i32 }
    fn LoadRegTypeLib(_g: usize, _a: u16, _b: u16, _l: u32, o: *mut usize) -> i32 { *o = 0; 0x8002_801Du32 as i32 }
    fn RegisterTypeLib(_t: usize, _p: usize, _d: usize) -> i32 { FAIL }
    fn UnRegisterTypeLib(_g: usize, _a: u16, _b: u16, _l: u32, _k: u32) -> i32 { FAIL }

    // Oggetti di altri programmi: non ce ne sono.
    fn CLSIDFromProgID(_p: usize, g: *mut u128) -> i32 { g.write_unaligned(0); 0x8004_01F3u32 as i32 }
    fn CoGetObject(_p: usize, _b: usize, _i: usize, o: *mut usize) -> i32 { *o = 0; 0x8004_01E4u32 as i32 }
    fn CoRegisterClassObject(_g: usize, _o: usize, _c: u32, _f: u32, k: *mut u32) -> i32 { *k = 1; 0 }
    fn CoRevokeClassObject(_k: u32) -> i32 { 0 }
    fn CoRegisterMessageFilter(_f: usize, old: *mut usize) -> i32 { if !old.is_null() { *old = 0; } 0 }
    fn CoLockObjectExternal(_o: usize, _on: i32, _last: i32) -> i32 { 0 }
    fn CoCreateFreeThreadedMarshaler(_o: usize, m: *mut usize) -> i32 { *m = 0; FAIL }
    fn CoGetMalloc(_k: u32, o: *mut usize) -> i32 { *o = &raw const THE_MALLOC as usize; 0 }
    fn SHGetMalloc(o: *mut usize) -> i32 { CoGetMalloc(1, o) }
    fn OleRun(_o: usize) -> i32 { 0 }
    fn OleCreateMenuDescriptor(_m: usize, _w: usize) -> usize { 0 }
    fn OleDestroyMenuDescriptor(_d: usize) -> i32 { 0 }
    fn OleTranslateAccelerator(_f: usize, _i: usize, _m: usize) -> i32 { 1 }
    fn IsAccelerator(_a: usize, _n: i32, _m: usize, _c: usize) -> i32 { 0 }
    fn OleDuplicateData(h: usize, k: u16, f: u32) -> usize {
        // Immagini, tavolozze e disegni non sono memoria.
        if h == 0 || matches!(k, 2 | 3 | 9 | 14) { return 0; }
        let n = GlobalSize(h as _);
        let p = GlobalAlloc(if f == 0 { 2 } else { f }, n) as *mut u8;
        if !p.is_null() { copy(h as *const u8, p, n); }
        p as usize
    }
    /// Come `VariantClear`, coi testi larghi e stretti della memoria di COM.
    fn PropVariantClear(v: *mut Variant) -> i32 {
        if !v.is_null() { if matches!((*v)[0] as u16, 30 | 31 | 72) { CoTaskMemFree((*v)[1] as _); *v = EMPTY; } else { VariantClear(v); } }
        0
    }
}
