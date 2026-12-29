//! Eccezioni del C++ e tipi a tempo di esecuzione come li compilano clang (e Rust) e Visual C++ per Windows. Il
//! gestore di ogni funzione (`cxx64.rs`, `cxx32.rs`) legge le sue tabelle: gli stati, cosa distruggere uscendo da ognuno, chi prende cosa.
//! A 64 bit gli indirizzi nelle tabelle partono dal modulo, a 32 sono interi: la base è zero.
use crate::seh::*;
use crate::*;
use core::mem::transmute;
use core::ptr::null_mut;

pub const CXX: u32 = 0xE06D_7363;
pub const MAGIC: usize = 0x1993_0520;
/// Quanto è lungo un puntatore.
const P: usize = size_of::<usize>();
/// Le funzioni di una classe: a 32 bit `this` sta in `ecx`.
#[cfg(target_arch = "x86_64")]
macro_rules! method { ($($a:ty),* $(=> $r:ty)?) => { unsafe extern "C" fn($($a),*) $(-> $r)? } }
#[cfg(target_arch = "x86")]
macro_rules! method { ($($a:ty),* $(=> $r:ty)?) => { unsafe extern "thiscall" fn($($a),*) $(-> $r)? } }

/// Un `catch` in corso: sta nello stack di `run_catch`. `frame` è il riquadro da cui si riprenderà.
pub struct Active {
    pub up: *mut Active,
    pub frame: usize,
    /// Lo stato fuori dal suo `try`.
    pub state: i32,
    pub rec: Record,
}
pub struct Catch {
    pub kind: u32,
    pub ty: usize,
    pub obj: u32,
    pub code: u32,
    /// Dove il blocco tiene il riquadro della funzione che lo contiene.
    pub link: u32,
    pub next: [usize; 2],
}
pub struct Try {
    pub low: i32,
    pub high: i32,
    pub last: i32,
    pub catches: Vec<Catch>,
}
pub struct Func {
    /// Per ogni stato: quello dopo, l'azione, e l'oggetto su cui farla (1: il suo posto, 2: il puntatore).
    pub states: Vec<(i32, u32, u32, u8)>,
    pub tries: Vec<Try>,
    pub state: i32,
    pub link: Option<u32>,
    pub any: bool,
    pub noexcept: bool,
}

/// Tabelle a parole intere, a `p`. A 32 bit hanno una voce in meno, e così ogni `catch`; lo stato sta sullo stack, non in una tabella.
pub unsafe fn read3(b: usize, p: usize, ip: u32) -> Func {
    let w = |i: usize| at::<u32>(p + 4 * i);
    let flags = if w(0) & 0x1FFF_FFFF >= 0x1993_0522 { w(8 + P / 8) } else { 0 };
    let ips = core::slice::from_raw_parts((b + w(6) as usize) as *const [u32; 2], w(5) as usize);
    let i = ips.partition_point(|e| e[0] <= ip);
    Func {
        states: (0..w(1) as usize).map(|i| { let e: [u32; 2] = at(b + w(2) as usize + 8 * i); (e[0] as i32, e[1], 0, 0) }).collect(),
        tries: (0..w(3) as usize).map(|i| {
            let t: [u32; 5] = at(b + w(4) as usize + 20 * i);
            let catches = (0..t[3] as usize).map(|i| { let c: [u32; 5] = at(b + t[4] as usize + (16 + P / 8 * 4) * i); Catch { kind: c[0], ty: if c[1] != 0 { b + c[1] as usize } else { 0 }, obj: c[2], code: c[3], link: if P == 8 { c[4] } else { 0 }, next: [0; 2] } });
            Try { low: t[0] as i32, high: t[1] as i32, last: t[2] as i32, catches: catches.collect() }
        }).collect(),
        state: if i > 0 { ips[i - 1][1] as i32 } else { -1 },
        link: None,
        any: flags & 1 == 0,
        noexcept: flags & 4 != 0,
    }
}

unsafe fn same(a: usize, b: usize) -> bool {
    a == b || bytes((a + 2 * P) as *const u8) == bytes((b + 2 * P) as *const u8)
}
/// Sposta il puntatore `p` alla classe di base descritta da `m` (posto; tabella delle basi virtuali; posto lì).
unsafe fn shift(p: usize, m: [i32; 3]) -> usize {
    let v = if m[1] >= 0 { let t = p.wrapping_add(m[1] as usize); m[1] as usize + at::<i32>(at::<usize>(t) + m[2] as usize) as usize } else { 0 };
    p.wrapping_add(m[0] as usize).wrapping_add(v)
}
/// Il modulo a cui si riferiscono gli indirizzi di chi ha lanciato.
fn module(r: &Record) -> usize { if P == 8 { r.info[3] } else { 0 } }
/// `c` prende l'eccezione `r`? Se sì le prepara la variabile nel riquadro `parent`.
pub unsafe fn takes(c: &Catch, r: &Record, parent: usize) -> bool {
    if c.ty == 0 || at::<u8>(c.ty + 2 * P) == 0 { return true; }
    if r.code != CXX || r.info[2] == 0 { return false; }
    let (obj, info, base) = (r.info[1], r.info[2], module(r));
    let list = rva(base, info + 12);
    for i in 0..at::<u32>(list) as usize {
        // Proprietà, tipo, spostamento (3), lunghezza, funzione che copia.
        let t: [i32; 7] = at(rva(base, list + 4 + 4 * i));
        let how: u32 = at(info);
        if !same(c.ty, base + t[1] as usize) || t[0] & 2 != 0 && c.kind & 8 == 0 || how & 1 & !c.kind != 0 || how & 2 & !c.kind != 0 { continue; }
        if c.obj != 0 {
            let to = parent + c.obj as usize;
            let m = [t[2], t[3], t[4]];
            if c.kind & 8 != 0 {
                *(to as *mut usize) = shift(obj, m);
            } else if t[0] & 1 != 0 {
                core::ptr::copy_nonoverlapping(obj as *const u8, to as *mut u8, t[5] as usize);
                if t[5] as usize == P && at::<usize>(to) != 0 { *(to as *mut usize) = shift(at(to), m); }
            } else if t[6] == 0 {
                core::ptr::copy_nonoverlapping(shift(obj, m) as *const u8, to as *mut u8, t[5] as usize);
            } else if t[0] & 4 != 0 {
                transmute::<usize, method!(usize, usize, i32)>(base + t[6] as usize)(to, shift(obj, m), 1);
            } else {
                transmute::<usize, method!(usize, usize)>(base + t[6] as usize)(to, shift(obj, m));
            }
        }
        return true;
    }
    false
}

/// Distrugge l'oggetto lanciato, se nessun altro `catch` lo sta guardando.
pub unsafe fn destroy(r: &Record, flying: usize) {
    let (obj, info) = (r.info[1], r.info[2]);
    let mut a = thread().catches;
    while !a.is_null() {
        if (*a).rec.info[1] == obj { return; }
        a = (*a).up;
    }
    if r.code == CXX && obj != 0 && obj != flying && info != 0 && at::<u32>(info + 4) != 0 {
        transmute::<usize, method!(usize)>(rva(module(r), info + 4))(obj);
    }
}
pub unsafe fn top(a: *mut Active) {
    let t = thread();
    t.catches = a;
    t.current = if a.is_null() { null_mut() } else { &raw mut (*a).rec };
}

static mut TERMINATE: usize = 0;
s! {
    fn _CxxThrowException(obj: usize, info: usize) -> ! {
        let mut base = 0;
        if info == 0 && thread().catches.is_null() { terminate(); }
        RtlPcToFileHeader(info, &mut base);
        thread().flying += 1;
        RaiseException(CXX, 1, if P == 8 { 4 } else { 3 }, [MAGIC, obj, info, base].as_ptr());
        start::abort()
    }
}
c! {
    fn terminate() -> ! {
        if TERMINATE != 0 { transmute::<usize, unsafe extern "C" fn()>(TERMINATE)(); }
        fmt::complain(format_args!("Il programma si è chiuso per un'eccezione che non aspettava.\n"));
        start::abort()
    }
    fn __std_terminate() -> ! { terminate() }
    fn set_terminate(f: usize) -> usize { core::mem::replace(&mut *&raw mut TERMINATE, f) }
    fn _get_terminate() -> usize { TERMINATE }
    fn _set_se_translator(_f: usize) -> usize { 0 }
    fn __current_exception() -> *mut *mut Record { &raw mut thread().current }
    fn __current_exception_context() -> *mut usize { static mut NONE: usize = 0; &raw mut NONE }
    fn __processing_throw() -> *mut i32 { &raw mut thread().flying }
    fn __uncaught_exceptions() -> i32 { thread().flying }
    fn __uncaught_exception() -> bool { thread().flying > 0 }
    fn __DestructExceptionObject(r: *const Record) { destroy(&*r, 0); }

    // Tipi: dal puntatore alla tabella delle funzioni di un oggetto si arriva alla sua classe.
    fn __RTtypeid(p: usize) -> usize { if p == 0 { complain(1) } let (b, l) = locator(p); b + l[3] as usize }
    fn __RTCastToVoid(p: usize) -> usize { if p == 0 { 0 } else { whole(p) } }
    fn __RTDynamicCast(p: usize, _delta: i32, from: usize, to: usize, reference: i32) -> usize {
        if p == 0 { return 0; }
        let (b, l) = locator(p);
        let (all, class) = (whole(p), b + l[4] as usize);
        let list = rva(b, class + 12);
        // Ogni base: tipo, quante ne contiene, spostamento, attributi. In fila, ognuna seguita dalle sue.
        let bases: Vec<[i32; 6]> = (0..at::<u32>(class + 8) as usize).map(|i| at(rva(b, list + 4 * i))).collect();
        let place = |e: &[i32; 6]| shift(all, [e[2], e[3], e[4]]);
        let seen = |e: &[i32; 6]| e[5] & 1 == 0;
        let is = |e: &[i32; 6], t: usize| same(b + e[0] as usize, t);
        // Prima la classe che contiene proprio questo pezzo, poi una qualunque dell'oggetto, se è una sola.
        let down = bases.iter().enumerate().filter(|(i, e)| is(e, to) && seen(e) && bases[*i..].iter().take(e[1] as usize + 1).any(|x| is(x, from) && place(x) == p)).map(|(_, e)| place(e)).next();
        let mut side: Vec<usize> = bases.iter().filter(|e| is(e, to) && seen(e)).map(place).collect();
        side.dedup();
        match down.or(if side.len() == 1 { Some(side[0]) } else { None }) {
            Some(q) => q,
            None if reference != 0 => complain(0),
            None => 0,
        }
    }
    fn __AdjustPointer(p: usize, d: *const [i32; 3]) -> usize { shift(p, *d) }
    fn __std_type_info_compare(a: usize, b: usize) -> i32 { string::strcmp((a + P + 1) as *const u8, (b + P + 1) as *const u8) }
    fn __std_type_info_hash(a: usize) -> usize { bytes((a + P + 1) as *const u8).iter().fold(0xCBF2_9CE4_8422_2325u64, |h, &c| (h ^ c as u64).wrapping_mul(0x100_0000_01B3)) as usize }
    /// Il nome leggibile: per ora senza sciogliere i modelli (`.?AVnome@spazio@@` → `class spazio::nome`).
    fn __std_type_info_name(a: *mut usize, _root: usize) -> *const u8 {
        if *a == 0 {
            let raw = bytes((a as usize + P + 1) as *const u8);
            let (kind, name) = match raw { [b'?', b'A', b'V', n @ ..] => ("class ", n), [b'?', b'A', b'U', n @ ..] => ("struct ", n), n => ("", n) };
            let mut parts: Vec<&[u8]> = name.split(|&c| c == b'@').filter(|p| !p.is_empty()).collect();
            if !kind.is_empty() && !raw.contains(&b'$') { parts.reverse(); } else { parts = alloc::vec![raw]; }
            *a = give(&[if parts.len() == 1 && parts[0] == raw { b"" } else { kind.as_bytes() }, &parts.join(&b"::"[..]), &[0]].concat()) as usize;
        }
        *a as *const u8
    }
}
/// Il descrittore dell'oggetto intero, e il modulo a cui si riferiscono i suoi indirizzi.
unsafe fn locator(p: usize) -> (usize, [u32; 6]) {
    let l: usize = at(at::<usize>(p) - P);
    let w: [u32; 6] = at(l);
    (if P == 8 { l - w[5] as usize } else { 0 }, w)
}
unsafe fn whole(p: usize) -> usize {
    let l = locator(p).1;
    p - l[1] as usize - if l[2] != 0 { at::<i32>(p - l[2] as usize) as usize } else { 0 }
}

/// `std::bad_cast` e `std::bad_typeid`, che il programma può prendere: le descrive una tabella fatta qui.
unsafe fn complain(which: usize) -> ! {
    #[repr(C)]
    struct Table { info: [u32; 4], list: [u32; 3], types: [[i32; 7]; 2], names: [[u8; 48]; 2] }
    static NAMES: [[&[u8]; 2]; 2] = [[b".?AVbad_cast@std@@", b"Bad dynamic_cast!"], [b".?AVbad_typeid@std@@", b"Attempted a typeid of nullptr pointer!"]];
    #[cfg(target_arch = "x86_64")]
    unsafe extern "C" fn gone(p: usize, _f: u32) -> usize { p }
    #[cfg(target_arch = "x86_64")]
    unsafe extern "C" fn what(p: *const usize) -> usize { *p.add(1) }
    #[cfg(target_arch = "x86")]
    unsafe extern "thiscall" fn gone(p: usize, _f: u32) -> usize { p }
    #[cfg(target_arch = "x86")]
    unsafe extern "thiscall" fn what(p: *const usize) -> usize { *p.add(1) }
    let text = give(&[NAMES[which][1], &[0]].concat());
    let table = give(&[gone as *const () as usize, what as *const () as usize]) as usize;
    let obj = give(&[table, text as usize, 0]) as usize;
    let t = stdlib::calloc(1, size_of::<Table>()) as *mut Table;
    let from = if P == 8 { t as usize } else { 0 };
    let off = |p: usize| (p - from) as u32;
    (*t).info[3] = off(&raw const (*t).list as usize);
    (*t).list[0] = 2;
    for (i, n) in [NAMES[which][0], b".?AVexception@std@@"].into_iter().enumerate() {
        (&mut (*t).names[i])[2 * P..2 * P + n.len()].copy_from_slice(n);
        (*t).types[i] = [0, off(&raw const (*t).names[i] as usize) as i32, 0, -1, 0, 3 * P as i32, 0];
        (*t).list[1 + i] = off(&raw const (*t).types[i] as usize);
    }
    thread().flying += 1;
    RaiseException(CXX, 1, if P == 8 { 4 } else { 3 }, [MAGIC, obj, t as usize, t as usize].as_ptr());
    start::abort()
}
