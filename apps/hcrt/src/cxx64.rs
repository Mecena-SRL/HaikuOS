//! Il gestore delle funzioni in C++ a 64 bit. Il blocco `catch` gira sopra lo stack di chi ha lanciato; quando finisce dice da dove si
//! riprende.
use crate::cxx::*;
use crate::seh::*;
use crate::*;
use core::mem::{transmute, zeroed};
use core::ptr::null_mut;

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

c! {
    // La forma più vecchia ha le stesse tabelle, con meno voci (`read3` guarda il segno).
    fn __CxxFrameHandler(r: *mut Record, frame: usize, c: *mut Context, d: *mut Dispatcher) -> i32 { __CxxFrameHandler3(r, frame, c, d) }
    fn __CxxFrameHandler3(r: *mut Record, frame: usize, _c: *mut Context, d: *mut Dispatcher) -> i32 { handler(r, frame, &*d, read3((*d).base, (*d).base + *(*d).data as usize, ((*d).pc - (*d).base) as u32)) }
    fn __CxxFrameHandler4(r: *mut Record, frame: usize, _c: *mut Context, d: *mut Dispatcher) -> i32 { handler(r, frame, &*d, read4(&*d)) }
}
