//! Eccezioni del C++ e tipi a tempo di esecuzione come li compilano clang (e Rust) e Visual C++ per Windows. Il
//! gestore di ogni funzione legge le sue tabelle: gli stati, cosa distruggere uscendo da ognuno, chi prende cosa.
//! Il blocco `catch` gira qui sotto, sopra lo stack di chi ha lanciato; quando finisce dice da dove si riprende.
use crate::seh::*;
use crate::*;
use core::mem::{transmute, zeroed};
use core::ptr::null_mut;

const CXX: u32 = 0xE06D_7363;
const MAGIC: usize = 0x1993_0520;

/// Un `catch` in corso: sta nello stack di `run_catch`. `frame` è il riquadro da cui si riprenderà.
pub struct Active {
    up: *mut Active,
    frame: usize,
    /// Lo stato fuori dal suo `try`.
    state: i32,
    rec: Record,
}
/// Quello che si è deciso cercando, e che si fa a stack chiuso.
struct Plan {
    rec: Record,
    frame: usize,
    parent: usize,
    code: usize,
    next: [usize; 2],
    low: i32,
    state: i32,
}
struct Catch {
    kind: u32,
    ty: usize,
    obj: u32,
    code: u32,
    /// Dove il blocco tiene il riquadro della funzione che lo contiene.
    link: u32,
    next: [usize; 2],
}
struct Try {
    low: i32,
    high: i32,
    last: i32,
    catches: Vec<Catch>,
}
struct Func {
    /// Per ogni stato: quello dopo, l'azione, e l'oggetto su cui farla (1: il suo posto, 2: il puntatore).
    states: Vec<(i32, u32, u32, u8)>,
    tries: Vec<Try>,
    state: i32,
    link: Option<u32>,
    any: bool,
    noexcept: bool,
}

/// Tabelle a parole intere.
unsafe fn read3(d: &Dispatcher) -> Func {
    let b = d.base;
    let p = b + *d.data as usize;
    let w = |i: usize| at::<u32>(p + 4 * i);
    let ip = (d.pc - b) as u32;
    let flags = if w(0) & 0x1FFF_FFFF >= 0x1993_0522 { w(9) } else { 0 };
    let ips = core::slice::from_raw_parts((b + w(6) as usize) as *const [u32; 2], w(5) as usize);
    let i = ips.partition_point(|e| e[0] <= ip);
    Func {
        states: (0..w(1) as usize).map(|i| { let e: [u32; 2] = at(b + w(2) as usize + 8 * i); (e[0] as i32, e[1], 0, 0) }).collect(),
        tries: (0..w(3) as usize).map(|i| {
            let t: [u32; 5] = at(b + w(4) as usize + 20 * i);
            let catches = (0..t[3] as usize).map(|i| { let c: [u32; 5] = at(b + t[4] as usize + 20 * i); Catch { kind: c[0], ty: if c[1] != 0 { b + c[1] as usize } else { 0 }, obj: c[2], code: c[3], link: c[4], next: [0; 2] } });
            Try { low: t[0] as i32, high: t[1] as i32, last: t[2] as i32, catches: catches.collect() }
        }).collect(),
        state: if i > 0 { ips[i - 1][1] as i32 } else { -1 },
        link: None,
        any: flags & 1 == 0,
        noexcept: flags & 4 != 0,
    }
}

/// Un cursore sulle tabelle compresse: numeri da 1 a 5 byte, la lunghezza nei primi bit.
struct Cur(usize);
impl Cur {
    unsafe fn byte(&mut self) -> u8 { self.0 += 1; at(self.0 - 1) }
    unsafe fn word(&mut self) -> u32 { self.0 += 4; at(self.0 - 4) }
    unsafe fn num(&mut self) -> u32 {
        let n = (at::<u8>(self.0) & 15).trailing_ones() as usize;
        if n == 4 { self.0 += 1; return self.word(); }
        let v = (0..=n).fold(0, |v, i| v | (at::<u8>(self.0 + i) as u32) << (8 * i));
        self.0 += n + 1;
        v >> (n + 1)
    }
}
/// Tabelle compresse, di Visual C++ dal 2019: ogni blocco `catch` ha le sue.
unsafe fn read4(d: &Dispatcher) -> Func {
    let (b, start) = (d.base, (*d.func)[0]);
    let mut p = Cur(b + *d.data as usize);
    let h = p.byte();
    if h & 4 != 0 { p.num(); }
    let mut part = |bit: u8| if h & bit != 0 { b + p.word() as usize } else { 0 };
    let (unwind, tries, mut ips) = (part(8), part(16), part(0xFF));
    let link = (h & 1 != 0).then(|| p.num());
    if h & 2 != 0 {
        // La funzione è in più pezzi: ognuno con la sua tabella.
        let mut c = Cur(ips);
        for _ in 0..c.num() {
            let (s, t) = (c.word(), c.word());
            if s == start { ips = b + t as usize; }
        }
    }
    let mut states: Vec<(i32, u32, u32, u8)> = Vec::new();
    if unwind != 0 {
        let mut c = Cur(unwind);
        let n = c.num();
        let mut places = Vec::new();
        for _ in 0..n {
            let here = c.0;
            let v = c.num();
            let next = places.iter().position(|&x| x == here.wrapping_sub((v >> 2) as usize)).map_or(-1, |i| i as i32);
            let action = if v & 3 != 0 { c.word() } else { 0 };
            let obj = if matches!(v & 3, 1 | 2) { c.num() } else { 0 };
            states.push((next, action, obj, if v & 3 == 3 { 0 } else { v as u8 & 3 }));
            places.push(here);
        }
    }
    let mut all = Vec::new();
    if tries != 0 {
        let mut c = Cur(tries);
        for _ in 0..c.num() {
            let (low, high, last) = (c.num() as i32, c.num() as i32, c.num() as i32);
            let mut e = Cur(b + c.word() as usize);
            let catches = (0..e.num()).map(|_| {
                let h = e.byte();
                let kind = if h & 1 != 0 { e.num() } else { 0 };
                let ty = if h & 2 != 0 { e.word() as usize } else { 0 };
                let obj = if h & 4 != 0 { e.num() } else { 0 };
                let code = e.word();
                let mut next = [0; 2];
                for n in next.iter_mut().take((h >> 4 & 3) as usize) {
                    *n = b + if h & 8 != 0 { e.word() } else { start + e.num() } as usize;
                }
                Catch { kind, ty: if ty != 0 { b + ty } else { 0 }, obj, code, link: 0, next }
            });
            all.push(Try { low, high, last, catches: catches.collect() });
        }
    }
    let (mut c, mut ip, mut state) = (Cur(ips), start, -1);
    for _ in 0..c.num() {
        ip += c.num();
        let s = c.num() as i32 - 1;
        if ip as usize > d.pc - b { break; }
        state = s;
    }
    Func { states, tries: all, state, link, any: h & 32 == 0, noexcept: h & 64 != 0 }
}

unsafe fn same(a: usize, b: usize) -> bool {
    a == b || bytes((a + 16) as *const u8) == bytes((b + 16) as *const u8)
}
/// Sposta il puntatore `p` alla classe di base descritta da `m` (posto; tabella delle basi virtuali; posto lì).
unsafe fn shift(p: usize, m: [i32; 3]) -> usize {
    let v = if m[1] >= 0 { let t = p.wrapping_add(m[1] as usize); m[1] as usize + at::<i32>(at::<usize>(t) + m[2] as usize) as usize } else { 0 };
    p.wrapping_add(m[0] as usize).wrapping_add(v)
}
/// `c` prende l'eccezione `r`? Se sì le prepara la variabile nel riquadro `parent`.
unsafe fn takes(c: &Catch, r: &Record, parent: usize) -> bool {
    if c.ty == 0 || at::<u8>(c.ty + 16) == 0 { return true; }
    if r.code != CXX || r.info[2] == 0 { return false; }
    let (obj, info, base) = (r.info[1], r.info[2], r.info[3]);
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
                if t[5] == 8 && at::<usize>(to) != 0 { *(to as *mut usize) = shift(at(to), m); }
            } else if t[6] == 0 {
                core::ptr::copy_nonoverlapping(shift(obj, m) as *const u8, to as *mut u8, t[5] as usize);
            } else {
                transmute::<usize, unsafe extern "C" fn(usize, usize, i32)>(base + t[6] as usize)(to, shift(obj, m), 1);
            }
        }
        return true;
    }
    false
}

/// Distrugge l'oggetto lanciato, se nessun altro `catch` lo sta guardando.
unsafe fn destroy(r: &Record, flying: usize) {
    let (obj, info) = (r.info[1], r.info[2]);
    let mut a = thread().catches;
    while !a.is_null() {
        if (*a).rec.info[1] == obj { return; }
        a = (*a).up;
    }
    if r.code == CXX && obj != 0 && obj != flying && info != 0 && at::<u32>(info + 4) != 0 {
        transmute::<usize, unsafe extern "C" fn(usize)>(rva(r.info[3], info + 4))(obj);
    }
}
unsafe fn top(a: *mut Active) {
    let t = thread();
    t.catches = a;
    t.current = if a.is_null() { null_mut() } else { &raw mut (*a).rec };
}

/// Il `catch`, a stack chiuso. Dà l'indirizzo da cui riprendere.
unsafe extern "C" fn run_catch(r: *mut Record) -> usize {
    let p = &*((*r).info[2] as *const Plan);
    let mut a = Active { up: null_mut(), frame: p.frame, state: p.state, rec: p.rec };
    // Un `longjmp` può averne lasciati di morti, più in basso di qui.
    let mut up = thread().catches;
    while !up.is_null() && (up as usize) < &raw const a as usize { up = (*up).up; }
    a.up = up;
    top(&mut a);
    thread().flying -= 1;
    let to = transmute::<usize, unsafe extern "C" fn(usize, usize) -> usize>(p.code)(p.code, p.parent);
    top(a.up);
    destroy(&a.rec, 0);
    if p.next[0] != 0 { p.next[to & 1] } else { to }
}

unsafe fn handler(r: *mut Record, frame: usize, d: &Dispatcher, f: Func) -> i32 {
    // Dentro un `catch` le variabili stanno nel riquadro della funzione che lo contiene, e gli stati fuori sono suoi.
    let begin = (*d.func)[0];
    let (mut parent, mut floor) = (frame, None);
    if let Some(l) = f.link { parent = at(frame + l as usize); }
    for t in &f.tries {
        if let Some(c) = t.catches.iter().find(|c| f.link.is_none() && c.link != 0 && c.code == begin) { (parent, floor) = (at(frame + c.link as usize), Some((t.high, t.last))); }
    }
    let mut state = f.state;
    let mut a = thread().catches;
    while !a.is_null() && (*a).frame != frame { a = (*a).up; }
    if !a.is_null() { state = (*a).state; }

    if (*r).flags & CLOSING != 0 {
        let mine = (*r).code == CALLBACK && (*r).info[1] == MAGIC;
        let plan = (*r).info[2] as *const Plan;
        // I `catch` che finiscono qui perché ne è uscita un'altra eccezione.
        while { let a = thread().catches; !a.is_null() && (*a).frame <= frame } {
            let a = thread().catches;
            top((*a).up);
            destroy(&(*a).rec, if mine { (*plan).rec.info[1] } else { 0 });
        }
        let goal = if mine && (*r).flags & TARGET != 0 { (*plan).low } else { -1 };
        while state > goal && floor.is_none_or(|(high, last)| state > high && state <= last) {
            let Some(&(next, action, obj, how)) = f.states.get(state as usize) else { break };
            if action != 0 {
                let place = parent + obj as usize;
                transmute::<usize, unsafe extern "C" fn(usize, usize)>(d.base + action as usize)(if how == 2 { at(place) } else { place }, parent);
            }
            state = next;
        }
        return 1;
    }

    // `throw;` rilancia quella che si sta guardando.
    let mut rec = *r;
    if rec.code == CXX && rec.info[2] == 0 && !thread().catches.is_null() { rec = (*thread().catches).rec; }
    if rec.code != CXX && !f.any { return 1; }
    for t in f.tries.iter().filter(|t| t.low <= state && state <= t.high && floor.is_none_or(|(high, _)| t.low > high)) {
        for c in &t.catches {
            if takes(c, &rec, parent) {
                let plan = Plan { rec, frame, parent, code: d.base + c.code as usize, next: c.next, low: t.low, state: f.states.get(t.low as usize).map_or(-1, |s| s.0) };
                let mut to: Record = zeroed();
                (to.code, to.flags, to.n) = (CALLBACK, 1, 3);
                (to.info[0], to.info[1], to.info[2]) = (run_catch as *const () as usize, MAGIC, &raw const plan as usize);
                RtlUnwindEx(frame, 0, &mut to, 0, &mut zeroed(), 0);
            }
        }
    }
    if f.noexcept { terminate(); }
    1
}

static mut TERMINATE: usize = 0;
c! {
    // La forma più vecchia ha le stesse tabelle, con meno voci (`read3` guarda il segno).
    fn __CxxFrameHandler(r: *mut Record, frame: usize, c: *mut Context, d: *mut Dispatcher) -> i32 { __CxxFrameHandler3(r, frame, c, d) }
    fn __CxxFrameHandler3(r: *mut Record, frame: usize, _c: *mut Context, d: *mut Dispatcher) -> i32 { handler(r, frame, &*d, read3(&*d)) }
    fn __CxxFrameHandler4(r: *mut Record, frame: usize, _c: *mut Context, d: *mut Dispatcher) -> i32 { handler(r, frame, &*d, read4(&*d)) }
    fn _CxxThrowException(obj: usize, info: usize) -> ! {
        let mut base = 0;
        if info == 0 && thread().catches.is_null() { terminate(); }
        RtlPcToFileHeader(info, &mut base);
        thread().flying += 1;
        RaiseException(CXX, 1, 4, [MAGIC, obj, info, base].as_ptr());
        start::abort()
    }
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
    fn __std_type_info_compare(a: usize, b: usize) -> i32 { string::strcmp((a + 9) as *const u8, (b + 9) as *const u8) }
    fn __std_type_info_hash(a: usize) -> usize { bytes((a + 9) as *const u8).iter().fold(0xCBF2_9CE4_8422_2325, |h, &c| (h ^ c as usize).wrapping_mul(0x100_0000_01B3)) }
    /// Il nome leggibile: per ora senza sciogliere i modelli (`.?AVnome@spazio@@` → `class spazio::nome`).
    fn __std_type_info_name(a: *mut usize, _root: usize) -> *const u8 {
        if *a == 0 {
            let raw = bytes((a as usize + 9) as *const u8);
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
    let l: usize = at(at::<usize>(p) - 8);
    let w: [u32; 6] = at(l);
    (l - w[5] as usize, w)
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
    unsafe extern "C" fn gone(p: usize, _f: u32) -> usize { p }
    unsafe extern "C" fn what(p: *const usize) -> usize { *p.add(1) }
    let text = give(&[NAMES[which][1], &[0]].concat());
    let table = give(&[gone as *const () as usize, what as *const () as usize]) as usize;
    let obj = give(&[table, text as usize, 0]) as usize;
    let t = stdlib::calloc(1, size_of::<Table>()) as *mut Table;
    let from = t as usize;
    let off = |p: usize| (p - from) as u32;
    (*t).info[3] = off(&raw const (*t).list as usize);
    (*t).list[0] = 2;
    for (i, n) in [NAMES[which][0], b".?AVexception@std@@"].into_iter().enumerate() {
        (&mut (*t).names[i])[16..16 + n.len()].copy_from_slice(n);
        (*t).types[i] = [0, off(&raw const (*t).names[i] as usize) as i32, 0, -1, 0, 24, 0];
        (*t).list[1 + i] = off(&raw const (*t).types[i] as usize);
    }
    thread().flying += 1;
    RaiseException(CXX, 1, 4, [MAGIC, obj, t as usize, t as usize].as_ptr());
    start::abort()
}
