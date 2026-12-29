//! Gli appunti come oggetto (`IDataObject`): quello che il programma ci mette si chiede quando serve, e quello che c'è
//! si dà nella stessa forma.
use crate::clip::{fetch, formats, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, CloseClipboard, EmptyClipboard};
use crate::com::{add, ask, release, Alien, Com, Ref, Table, NOT_DONE};
use crate::*;
use core::ptr::null_mut;

/// Quella forma non c'è; quel modo di darla nemmeno; nessuno avvisa se cambia.
const NO_FORM: u32 = 0x8004_0064;
const NO_WAY: u32 = 0x8004_0069;
const NO_NEWS: u32 = 0x8004_0003;

/// `FORMATETC`: il formato, e in che modo si vuole (1: un blocco di memoria).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Form { pub kind: u16, dev: usize, aspect: u32, index: i32, pub how: u32 }
impl Form { pub fn new(kind: u32) -> Form { Form { kind: kind as u16, dev: 0, aspect: 1, index: -1, how: 1 } } }
/// `STGMEDIUM`.
#[repr(C)]
pub struct Medium { pub how: u32, pub h: usize, pub owner: usize }

/// Un formato e quello che contiene, da portare a chi lo riceve (`drag.rs`).
struct Held(u32, Vec<u16>);
pub fn holding(kind: u32, v: Vec<u16>) -> Ref<impl Sized> { Ref::new(&HOLDS_T, &[(0x10e, 0x46)], Held(kind, v)) }

/// I formati che ci sono, e a quale si è arrivati.
struct Forms { v: Vec<u32>, at: AtomicU32 }

static BOARD_T: Table<12> = table!(ask::<()> add::<()> release::<()> get none(3) has canon none(4) forms none_long com::mute::<NO_NEWS>(2) com::mute::<NO_NEWS>(2));
static BOARD: Com<()> = Com::fixed(&BOARD_T, &[(0x10e, 0x46)], ());
static FORMS_T: Table<7> = table!(ask::<Forms> add::<Forms> release::<Forms> next skip again twin);

static HOLDS_T: Table<12> = table!(ask::<Held> add::<Held> release::<Held> held_get none(3) held_has canon none(4) held_forms none_long com::mute::<NO_NEWS>(2) com::mute::<NO_NEWS>(2));
const fn none(n: usize) -> *const () { com::mute::<NOT_DONE>(n) }

fn list(v: Vec<u32>, at: u32) -> Ref<Forms> { Ref::new(&FORMS_T, &[(0x103, 0x46)], Forms { v, at: AtomicU32::new(at) }) }

com! {
    fn get(_t: usize, f: *const Form, m: *mut Medium) -> u32 {
        let k = (*f).kind as u32;
        if (*f).how & 1 == 0 { return NO_WAY; }
        let h = GetClipboardData(k);
        if h == 0 { return NO_FORM; }
        m.write(Medium { how: 1, h: clip::OleDuplicateData(h, k as u16, 0), owner: 0 });
        0
    }
    fn has(_t: usize, f: *const Form) -> u32 { if (*f).how & 1 == 0 { NO_WAY } else if IsClipboardFormatAvailable((*f).kind as u32) != 0 { 0 } else { NO_FORM } }
    /// Tutte uguali su ogni schermo.
    fn canon(_t: usize, f: *const Form, o: *mut Form) -> u32 { *o = Form { dev: 0, ..*f }; 0x0004_0130 }
    fn forms(_t: usize, way: u32, o: *mut *mut Com<Forms>) -> u32 {
        *o = null_mut();
        if way != 1 { return NOT_DONE; }
        list(formats(), 0).give(o)
    }
    fn none_long(_t: usize, _f: usize, _k: u32, _s: usize, n: *mut u32) -> u32 { if !n.is_null() { *n = 0; } NO_NEWS }

    fn held_get(t: &Com<Held>, f: *const Form, m: *mut Medium) -> u32 {
        let r = held_has(t, f);
        if r == 0 { m.write(Medium { how: 1, h: clip::block(&t.it.1), owner: 0 }); }
        r
    }
    fn held_has(t: &Com<Held>, f: *const Form) -> u32 { if (*f).how & 1 == 0 { NO_WAY } else if (*f).kind as u32 == t.it.0 { 0 } else { NO_FORM } }
    fn held_forms(t: &Com<Held>, way: u32, o: *mut *mut Com<Forms>) -> u32 {
        *o = null_mut();
        if way == 1 { list([t.it.0].into(), 0).give(o) } else { NOT_DONE }
    }

    fn next(t: &Com<Forms>, n: u32, o: *mut Form, got: *mut u32) -> u32 {
        let l = &t.it;
        let at = (l.at.load(Ordering::Relaxed) as usize).min(l.v.len());
        let k = (n as usize).min(l.v.len() - at);
        for i in 0..k { o.add(i).write(Form::new(l.v[at + i])); }
        l.at.store((at + k) as u32, Ordering::Relaxed);
        if !got.is_null() { *got = k as u32; }
        (k < n as usize) as u32
    }
    fn skip(t: &Com<Forms>, n: u32) -> u32 { let at = t.it.at.fetch_add(n, Ordering::Relaxed) + n; (at as usize > t.it.v.len()) as u32 }
    fn again(t: &Com<Forms>) -> u32 { t.it.at.store(0, Ordering::Relaxed); 0 }
    fn twin(t: &Com<Forms>, o: *mut *mut Com<Forms>) -> u32 { list(t.it.v.clone(), t.it.at.load(Ordering::Relaxed)).give(o) }

    /// Un momento dopo, quando il programma ha finito di copiare: il testo va alla scrivania, per le altre app.
    fn share(_h: Hwnd, _m: u32, id: usize, _now: u32) { msg::KillTimer(0, id); fetch(13); }
}

w! {
    fn OleSetClipboard(o: *mut *const usize) -> u32 {
        // Quello che c'è già, rimesso.
        if core::ptr::eq(o, &raw const BOARD as _) { return 0; }
        OpenClipboard(0);
        EmptyClipboard();
        if !o.is_null() {
            let (d, mut e, mut v) = (Alien::hold(o), null_mut::<*const usize>(), Vec::new());
            if call!(o, 8, (1 => u32, &mut e => *mut *mut *const usize) -> i32) >= 0 && !e.is_null() {
                let e = Alien(e);
                let mut f = Form::new(0);
                while call!(e.0, 3, (1 => u32, &mut f => *mut Form, null_mut() => *mut u32) -> i32) == 0 {
                    if f.how & 1 != 0 && !v.contains(&(f.kind as u32)) { v.push(f.kind as u32); }
                }
            }
            clip::promise(d, v);
            msg::SetTimer(0, 0, 50, share as usize);
        }
        CloseClipboard();
        0
    }
    fn OleGetClipboard(o: *mut *mut *const usize) -> u32 {
        clip::pull();
        match clip::given() {
            Some(d) => { *o = d.0; core::mem::forget(d) }
            None => *o = &raw const BOARD as _,
        }
        0
    }
    fn OleIsCurrentClipboard(o: *mut *const usize) -> u32 { !clip::given().is_some_and(|d| d.0 == o) as u32 }
    /// Il programma si chiude: quello che aveva promesso lo lascia.
    fn OleFlushClipboard() -> u32 { formats().into_iter().for_each(|f| { fetch(f); }); clip::keep(); 0 }
}
