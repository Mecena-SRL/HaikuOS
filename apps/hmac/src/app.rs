//! Il programma con le finestre (`NSApplication`) e quello che gli arriva (`NSEvent`): puntatore e tasti da `way.rs`, messi in fila e dati alla
//! finestra giusta. Poi lo schermo, l'aspetto e chi scrive il testo (`NSTextInputContext`).
//! Sulla tastiera di un PC il Ctrl fa da Command, Alt da Option e il tasto Super da Control.
use crate::cf::{names, new as cfstr, string, CFAbsoluteTimeGetCurrent as clock};
use crate::coll::{field, keep, listing, things};
use crate::folder::only;
use crate::found::{auto, number, words, Point, Rect, Size};
use crate::objc::*;
use crate::quartz::{rect, thing};
use crate::runloop::{self, on_timer, Call};
use crate::view::{self, inner, perform, report, responds, track, win, NSResponder, KEY, MAIN};
use crate::way::Ev;
use crate::*;
use alloc::collections::VecDeque;
use alloc::vec::Vec;

/// I generi: 1-2 sinistro giù e su, 3-4 destro, 5 si muove, 6-7 trascina, 8-9 entra ed esce, 10-11 tasto giù e su, 12 maiuscole e simili, 15 del programma, 17 forma del puntatore, 22 rotella, 25-27 altri bottoni.
#[derive(Clone, Default)]
pub struct Event { pub kind: usize, pub at: Point, pub who: isize, pub mods: usize, time: f64, pub clicks: isize, button: isize, pub by: (f64, f64), press: f32, text: Vec<u16>, pub bare: Vec<u16>, code: u16, again: bool, sub: i16, data: [isize; 2], area: Ref }
impl Event { pub fn bare(&self) -> Option<u16> { self.bare.first().copied() } }
pub unsafe fn ev<'a>(o: Ref) -> &'a mut Event { state::<Event>(o, 1) }
data! { NSApp: Ref = 0; }
static LOCK: thread::Lock = thread::Lock::new();
static mut QUEUE: VecDeque<Ref> = VecDeque::new();
/// L'ultimo dato al programma; la finestra sotto il puntatore, dov'è il puntatore, i bottoni giù, i tasti come Maiusc.
static mut NOW: Ref = 0;
static mut OVER: Ref = 0;
static mut AT: Point = Point { x: 0.0, y: 0.0 };
static mut HELD: usize = 0;
static mut MODS: usize = 0;
/// Il clic di prima: quando, quale bottone, dove, quanti di fila.
static mut CLICK: (f64, isize, Point, isize) = (0.0, 0, Point { x: 0.0, y: 0.0 }, 0);
static mut ACTIVE: bool = false;
static mut HIDDEN: bool = false;
/// Lo schermo c'è.
static mut READY: bool = false;
pub unsafe fn ready() -> bool { READY }
pub unsafe fn mouse() -> Point { AT }
/// Quanto è passato dall'accensione, come `NSProcessInfo.systemUptime`.
unsafe fn uptime() -> f64 { let mut t = [0i64; 2]; raw!(228, 1, t.as_mut_ptr()); t[0] as f64 + t[1] as f64 / 1e9 }
unsafe fn born(e: Event) -> Ref { thing(&NSEvent, e) }
unsafe fn queue(e: Ref, first: bool) { LOCK.take(); let q = &mut *&raw mut QUEUE; if first { q.push_front(e) } else { q.push_back(e) } LOCK.leave(); runloop::hurry(); }
unsafe fn send(e: Event) { queue(born(Event { time: uptime(), mods: MODS, ..e }), false) }
/// Un fatto vuoto, per chi si sveglia solo quando ne arriva uno.
pub unsafe fn nudge() { send(Event { kind: 15, ..Event::default() }) }
/// Lo stesso fatto, ma per una zona (`NSTrackingArea`).
pub unsafe fn over(e: Ref, kind: usize, area: Ref) -> Ref { auto(born(Event { kind, area, ..if e == 0 { Event { at: AT, time: uptime(), mods: MODS, ..Event::default() } } else { ev(e).clone() } })) }

/// I tasti di Linux coi numeri del Mac, dal primo.
const KEYS: [u8; 128] = {
    let mut k = [255u8; 128];
    let l: [(usize, &[u8]); 14] = [(1, &[53, 18, 19, 20, 21, 23, 22, 26, 28, 25, 29, 27, 24, 51, 48, 12, 13, 14, 15, 17, 16, 32, 34, 31, 35, 33, 30, 36, 55, 0, 1, 2, 3, 5, 4, 38, 40, 37, 41, 39, 50, 56, 42, 6, 7, 8, 9, 11, 45, 46, 43, 47, 44, 60, 67, 58, 49, 57, 122, 120, 99, 118, 96, 97, 98, 100, 101, 109]), (71, &[89, 91, 92, 78, 86, 87, 88, 69, 83, 84, 85, 82, 65]), (86, &[10, 103, 111]), (96, &[76, 54, 75]), (100, &[61]), (102, &[115, 126, 116, 123, 124, 119, 125, 121, 114, 117]), (125, &[59, 62, 110]), (113, &[74, 73, 72]), (99, &[105]), (70, &[107]), (119, &[113]), (69, &[71]), (127, &[110]), (0, &[255])];
    let mut i = 0;
    while i < l.len() { let mut j = 0; while j < l[i].1.len() { k[l[i].0 + j] = l[i].1[j]; j += 1; } i += 1; }
    k
};
/// I bit di `modifierFlags` che tiene giù un tasto: quello di tutti e quello del suo lato.
fn holds(k: u32) -> usize { match k { 42 => 0x20002, 54 => 0x20004, 29 => 0x100008, 97 => 0x100010, 56 => 0x80020, 100 => 0x80040, 125 => 0x40001, 126 => 0x42000, _ => 0 } }
/// Il carattere di un tasto che non ne scrive: frecce, F1, Canc…
fn special(k: u32) -> Option<(u16, usize)> { Some(match k { 1 => (0x1B, 0), 14 => (0x7F, 0), 15 => (9, 0), 28 => (13, 0), 96 => (3, 0x200000), 57 => (32, 0), 103 => (0xF700, 0xA00000), 108 => (0xF701, 0xA00000), 105 => (0xF702, 0xA00000), 106 => (0xF703, 0xA00000), 59..=68 => (0xF704 + (k - 59) as u16, 0x800000), 87 | 88 => (0xF70E + (k - 87) as u16, 0x800000), 111 => (0xF728, 0x800000), 102 => (0xF729, 0x800000), 107 => (0xF72B, 0x800000), 104 => (0xF72C, 0x800000), 109 => (0xF72D, 0x800000), 110 => (0xF727, 0x800000), 71..=83 | 55 | 98 => (b"789-456+1230."[if k < 71 { 0 } else { (k as usize - 71).min(12) }] as u16, 0x200000), _ => return None }) }
/// AltGr è giù, al punto dei fatti a cui si è arrivati (quello che si legge ora dallo schermo può essere già più avanti).
static mut THIRD: bool = false;
/// Che cosa scrive un tasto coi modi di adesso: tutto, e senza contare Command, Option e Control.
unsafe fn typed(k: u32) -> (u16, u16, usize) {
    if let Some((c, m)) = special(k) { let c = match k { 55 => 42, 98 => 47, 15 if MODS & 0x20000 != 0 => 0x19, _ => c }; return (c, c, m); }
    let shift = MODS & 0x20000 != 0;
    let l = |s: bool| way::letter(k, s as usize | (THIRD as usize) << 1);
    let mut c = l(shift);
    if MODS & 0x10000 != 0 && c.is_alphabetic() { c = l(!shift); }
    let b = if c == '\0' { way::letter(k, shift as usize) } else { c };
    let full = if MODS & 0x40000 != 0 && b.is_ascii_alphabetic() { (b as u32 & 31) as u16 } else if MODS & 0x100000 != 0 { b.to_ascii_lowercase() as u16 } else { c as u32 as u16 };
    (full, b as u32 as u16, 0)
}
/// Il tasto che si ripete finché è giù.
static mut AGAIN: (u32, Ref) = (0, 0);
unsafe fn rest() { let (_, t) = core::mem::take(&mut *&raw mut AGAIN); if t != 0 { runloop::CFRunLoopTimerInvalidate(t); cf::CFRelease(t); } }
extern "C" fn repeat(_t: Ref, _i: usize) { unsafe { press(AGAIN.0, true, true) } }
unsafe fn press(k: u32, down: bool, again: bool) {
    let code = KEYS.get(k as usize).copied().unwrap_or(255) as u16;
    let m = holds(k);
    if m != 0 || k == 58 {
        if k == 58 { if down { MODS ^= 0x10000; } else { return; } } else if down { MODS |= m } else { MODS &= !(m & 0xFFFF); let side = [0x20000, 0x100000, 0x80000, 0x40000].into_iter().find(|b| m & b != 0).unwrap_or(0); let pair = match side { 0x20000 => 6, 0x100000 => 0x18, 0x80000 => 0x60, _ => 0x2001 }; if MODS & pair == 0 { MODS &= !side; } }
        return if KEY != 0 { send(Event { kind: 12, who: win(KEY).number, code, ..Event::default() }) };
    }
    if !again { rest(); let (r, wait) = way::repeat(); if down && r > 0 { let t = on_timer(clock() + wait as f64 / 1000.0, 1.0 / r as f64, Call::Fn(repeat as usize, 0), 0); AGAIN = (k, t); runloop::CFRunLoopAddTimer(runloop::CFRunLoopGetMain(), t, runloop::kCFRunLoopCommonModes as *const _ as Ref); } }
    let (c, b, m) = typed(k);
    let v = |c: u16| if c == 0 { Vec::new() } else { alloc::vec![c] };
    let e = Event { kind: if down { 10 } else { 11 }, who: if KEY != 0 { win(KEY).number } else { 0 }, code, again, text: v(c), bare: v(b), time: uptime(), mods: MODS | m, ..Event::default() };
    queue(born(e), false)
}
/// Quello che è arrivato dallo schermo diventa fatti del Mac.
pub unsafe fn fetch() { while let Some(e) = way::next() { if !menu::takes(&e) { take(e); } } calm(); }
unsafe fn take(e: Ev) {
    match e {
        Ev::Size(p, w, h, s) => { let o = view::by_pane(p); if o != 0 { view::sized(o, w, h, s); } }
        Ev::Close(p) => { let o = view::by_pane(p); if o != 0 && (modal() == 0 || modal() == o) { objc_retain(o); view::closing(o); if !win(o).seen { GONE = true; } objc_release(o); } }
        // Lo schermo ha chiuso un menu: chi l'ha aperto lo scopre come un clic fuori.
        Ev::Done(p) => { let o = view::by_pane(p); if o != 0 { outside(); if win(o).seen { view::hide(o); } } }
        Ev::Focus(p, on) => { FRONT = if on { view::by_pane(p) } else { 0 }; if !on { rest(); MODS &= 0x10000; LOST = true; } else if FRONT != 0 { if win(FRONT).small { win(FRONT).small = false; report(FRONT, win(FRONT).del, "NSWindowDidDeminiaturizeNotification"); } activate(true); if KEY == 0 || win(KEY).pane == 0 || view::own(KEY) { let o = FRONT; send!(o, "makeKeyWindow" => ()); } } }
        // Di solito i tasti sono già arrivati uno per uno: qui si rimedia a quelli che mancano.
        Ev::Mods(m) => { THIRD = m & 128 != 0; for (b, f, sides) in [(1, 0x20000, 6), (4, 0x100000, 0x18), (8, 0x80000, 0x60), (2, 0x10000, 0)] { if m & b == 0 { MODS &= !(f | sides); } else { MODS |= f; } } }
        Ev::Enter(p) => { OVER = view::by_pane(p); }
        Ev::Leave(p) => { let o = view::by_pane(p); if o != 0 && HELD == 0 { send(Event { kind: 9, who: win(o).number, at: here(o), ..Event::default() }); OVER = 0; } }
        Ev::Move(x, y) => {
            if OVER == 0 { return; }
            let r = inner(OVER);
            let new = Point { x: r.at.x + x, y: r.top() + win(OVER).bar - y };
            let by = (new.x - AT.x, AT.y - new.y);
            AT = new;
            if HELD == 0 && menu::strip_move(OVER, x, y) { track(OVER, None, 0); return; }
            let kind = if HELD & 1 != 0 { 6 } else if HELD & 2 != 0 { 7 } else if HELD != 0 { 27 } else { 5 };
            let (who, at) = (win(OVER).number, here(OVER));
            LOCK.take();
            // Gli spostamenti di seguito diventano uno.
            let last = (*&raw const QUEUE).back().map(|e| ev(*e)).filter(|e| e.kind == kind && e.who == who);
            let same = last.is_some();
            if let Some(l) = last { l.at = at; l.by.0 += by.0; l.by.1 += by.1; }
            LOCK.leave();
            if !same { send(Event { kind, who, at, by, button: HELD.trailing_zeros().min(31) as isize % 32, press: (HELD & 1) as f32, ..Event::default() }); }
        }
        Ev::Button(c, down) => {
            let b = match c { 0x110 => 0, 0x111 => 1, 0x112 => 2, c => (c as isize - 0x110).clamp(3, 31) };
            if OVER == 0 { return; }
            if down && HELD == 0 && menu::strip_press(OVER) { return; }
            if down { HELD |= 1 << b } else if HELD & 1 << b == 0 { return } else { HELD &= !(1 << b) }
            let now = uptime();
            if down { let near = (AT.x - CLICK.2.x).abs() < 5.0 && (AT.y - CLICK.2.y).abs() < 5.0; CLICK = (now, b, AT, if near && b == CLICK.1 && now - CLICK.0 < 0.5 { CLICK.3 + 1 } else { 1 }); }
            let kind = match b { 0 => 1, 1 => 3, _ => 25 } + !down as usize;
            send(Event { kind, who: win(OVER).number, at: here(OVER), button: b, clicks: CLICK.3, press: if down { 1.0 } else { 0.0 }, ..Event::default() });
        }
        Ev::Wheel(x, y) => if OVER != 0 { send(Event { kind: 22, who: win(OVER).number, at: here(OVER), by: (x / 10.0, y / 10.0), ..Event::default() }) },
        Ev::Key(k, down) => press(k, down, false),
        Ev::Menus => menu::publish(true),
        Ev::Chosen(n) => menu::chosen(n),
    }
}
/// Mentre c'è un menu aperto il puntatore si sposta e i bottoni si alzano lo stesso.
pub unsafe fn hover(p: usize) { OVER = view::by_pane(p); }
pub unsafe fn released(c: u32) { HELD &= !(1 << c.saturating_sub(0x110).min(31)); }
/// Il puntatore nelle misure di una finestra.
unsafe fn here(o: Ref) -> Point { let r = inner(o); Point { x: AT.x - r.at.x, y: AT.y - r.at.y } }
/// La finestra che ha la tastiera; se una l'ha appena persa; e se la persona ha appena chiuso una finestra.
static mut FRONT: Ref = 0;
static mut LOST: bool = false;
static mut GONE: bool = false;
/// Non arriva altro: se nessuna finestra ha la tastiera il programma non è più davanti, e se la persona ha chiuso l'ultima finestra ha finito.
unsafe fn calm() {
    if core::mem::take(&mut *&raw mut LOST) && ACTIVE && FRONT == 0 && !panel::busy() { outside(); activate(false); }
    if GONE && (*&raw const QUEUE).is_empty() { GONE = false; if !view::windows().into_iter().any(|w| win(w).seen) { send!(NSApp, "terminate:", 0usize => ()); } }
}
unsafe fn activate(on: bool) {
    if ACTIVE == on || NSApp == 0 { return; }
    let d = field(NSApp, 3);
    if on { report(NSApp, d, "NSApplicationWillBecomeActiveNotification"); ACTIVE = true; report(NSApp, d, "NSApplicationDidBecomeActiveNotification"); }
    else { report(NSApp, d, "NSApplicationWillResignActiveNotification"); ACTIVE = false; view::key(0); report(NSApp, d, "NSApplicationDidResignActiveNotification"); }
}

/// Chi vuole vedere i fatti prima (dentro il programma) o quelli degli altri: un gettone, quali, il blocco, se sono degli altri.
static mut EARS: Vec<(Ref, usize, usize, bool)> = Vec::new();
unsafe fn listen(m: usize, b: usize, far: bool) -> Ref { let t = notes::new(&NSObject); (*&raw mut EARS).push((t, m, block::_Block_copy(b as *mut _) as usize, far)); t }
unsafe fn tell(b: usize, e: Ref) -> Ref { core::mem::transmute::<usize, extern "C" fn(usize, Ref) -> Ref>(arm::to((*(b as *const block::Block)).run))(b, e) }
/// La persona ha fatto clic in un altro programma.
unsafe fn outside() { let e = auto(born(Event { kind: 1, at: Point { x: -1.0, y: -1.0 }, time: uptime(), clicks: 1, ..Event::default() })); for l in (*&raw const EARS).clone() { if l.3 && l.1 & 2 != 0 { tell(l.2, e); } } }
unsafe fn chars(v: &[u16]) -> Ref { auto(cf::made(cf::Body::Text(v.to_vec(), Vec::new()))) }
class! { NSEvent: NSObject, 1 dies quartz::gone::<Event>;
    + "mouseLocation"(_c) -> Point { AT } + "pressedMouseButtons"(_c) -> usize { HELD } + "modifierFlags"(_c) -> usize { MODS } + "doubleClickInterval"(_c) -> f64 { 0.5 } + "keyRepeatDelay"(_c) -> f64 { way::repeat().1 as f64 / 1000.0 } + "keyRepeatInterval"(_c) -> f64 { 1.0 / way::repeat().0.max(1) as f64 } + "isMouseCoalescingEnabled"(_c) -> bool { true } + "setMouseCoalescingEnabled:"(_c, _e: bool) {} + "isSwipeTrackingFromScrollEventsEnabled"(_c) -> bool { false } + "startPeriodicEventsAfterDelay:withPeriod:"(_c, _d: f64, _p: f64) {} + "stopPeriodicEvents"(_c) {}
    + "addLocalMonitorForEventsMatchingMask:handler:"(_c, m: usize, b: usize) -> Ref { listen(m, b, false) } + "addGlobalMonitorForEventsMatchingMask:handler:"(_c, m: usize, b: usize) -> Ref { listen(m, b, true) } + "removeMonitor:"(_c, t: Ref) { let v = &mut *&raw mut EARS; if let Some(i) = v.iter().position(|l| l.0 == t) { let l = v.remove(i); block::_Block_release(l.2 as *mut _); objc_autorelease(t); } }
    + "mouseEventWithType:location:modifierFlags:timestamp:windowNumber:context:eventNumber:clickCount:pressure:"(_c, kind: usize, at: Point, mods: usize, time: f64, who: isize, _x: Ref, _n: isize, clicks: isize, press: f32) -> Ref { auto(born(Event { kind, at, mods, time, who, clicks, press, button: match kind { 3 | 4 | 7 => 1, 25..=27 => 2, _ => 0 }, ..Event::default() })) }
    + "keyEventWithType:location:modifierFlags:timestamp:windowNumber:context:characters:charactersIgnoringModifiers:isARepeat:keyCode:"(_c, kind: usize, at: Point, mods: usize, time: f64, who: isize, _x: Ref, t: Ref, b: Ref, again: bool, code: u16) -> Ref { let v = |t: Ref| if t == 0 { Vec::new() } else { string(t).encode_utf16().collect() }; auto(born(Event { kind, at, mods, time, who, again, code, text: v(t), bare: v(b), ..Event::default() })) }
    + "otherEventWithType:location:modifierFlags:timestamp:windowNumber:context:subtype:data1:data2:"(_c, kind: usize, at: Point, mods: usize, time: f64, who: isize, _x: Ref, sub: i16, a: isize, b: isize) -> Ref { auto(born(Event { kind, at, mods, time, who, sub, data: [a, b], ..Event::default() })) }
    + "enterExitEventWithType:location:modifierFlags:timestamp:windowNumber:context:eventNumber:trackingNumber:userData:"(_c, kind: usize, at: Point, mods: usize, time: f64, who: isize, _x: Ref, _n: isize, area: Ref, _d: usize) -> Ref { auto(born(Event { kind, at, mods, time, who, area, ..Event::default() })) } + "eventWithCGEvent:"(_c, _e: Ref) -> Ref { 0 } + "eventWithEventRef:"(_c, _e: usize) -> Ref { 0 }
    - "type"(o) -> usize { ev(o).kind } - "window"(o) -> Ref { view::by_number(ev(o).who) } - "windowNumber"(o) -> isize { ev(o).who } - "timestamp"(o) -> f64 { ev(o).time } - "locationInWindow"(o) -> Point { ev(o).at } - "modifierFlags"(o) -> usize { ev(o).mods } - "clickCount"(o) -> isize { ev(o).clicks } - "buttonNumber"(o) -> isize { ev(o).button } - "eventNumber"(_o) -> isize { 0 } - "pressure"(o) -> f32 { ev(o).press } - "stage"(o) -> isize { ev(o).press as isize } - "associatedEventsMask"(_o) -> usize { usize::MAX }
    - "deltaX"(o) -> f64 { ev(o).by.0 } - "deltaY"(o) -> f64 { ev(o).by.1 } - "deltaZ"(_o) -> f64 { 0.0 } - "scrollingDeltaX"(o) -> f64 { ev(o).by.0 } - "scrollingDeltaY"(o) -> f64 { ev(o).by.1 } - "hasPreciseScrollingDeltas"(_o) -> bool { false } - "phase"(_o) -> usize { 0 } - "momentumPhase"(_o) -> usize { 0 } - "isDirectionInvertedFromDevice"(_o) -> bool { false } - "magnification"(_o) -> f64 { 0.0 } - "rotation"(_o) -> f32 { 0.0 } - "touchesMatchingPhase:inView:"(_o, _p: usize, _v: Ref) -> Ref { send!(&raw const coll::NSSet as Ref, "set") } - "allTouches"(_o) -> Ref { send!(&raw const coll::NSSet as Ref, "set") }
    - "characters"(o) -> Ref { chars(&ev(o).text) } - "charactersIgnoringModifiers"(o) -> Ref { chars(&ev(o).bare) } - "charactersByApplyingModifiers:"(o, _m: usize) -> Ref { chars(&ev(o).bare) } - "keyCode"(o) -> u16 { ev(o).code } - "isARepeat"(o) -> bool { ev(o).again } - "subtype"(o) -> i16 { ev(o).sub } - "data1"(o) -> isize { ev(o).data[0] } - "data2"(o) -> isize { ev(o).data[1] } - "context"(_o) -> Ref { 0 } - "trackingArea"(o) -> Ref { ev(o).area } - "trackingNumber"(o) -> isize { ev(o).area as isize } - "userData"(o) -> usize { let a = ev(o).area; if a == 0 { 0 } else { field(a, 9) } } - "CGEvent"(_o) -> Ref { 0 } - "eventRef"(_o) -> usize { 0 } - "copyWithZone:"(o, _z: usize) -> Ref { objc_retain(o) }
    - "deviceID"(_o) -> usize { 0 } - "pointingDeviceType"(_o) -> usize { 0 } - "tilt"(_o) -> Point { Point { x: 0.0, y: 0.0 } } - "tangentialPressure"(_o) -> f32 { 0.0 } - "absoluteX"(_o) -> isize { 0 } - "absoluteY"(_o) -> isize { 0 } - "absoluteZ"(_o) -> isize { 0 } - "buttonMask"(_o) -> usize { 0 }
}

/// Le finestre che fermano le altre finché non si chiudono, con la risposta quando c'è.
static mut MODAL: Vec<(Ref, Option<isize>)> = Vec::new();
pub unsafe fn modal() -> Ref { (*&raw const MODAL).last().map_or(0, |m| m.0) }
/// Un fatto passa se non c'è una finestra che ferma le altre, o se è suo.
unsafe fn allowed(e: Ref) -> bool { let (m, k) = (modal(), ev(e)); if m == 0 || !matches!(k.kind, 1..=7 | 10..=12 | 22 | 25..=27) { return true; } let mut w = view::by_number(k.who); while w != 0 && w != m { if send!(w, "worksWhenModal" => bool) || view::popped(w) { return true; } w = win(w).up; } w != 0 }
/// I fogli attaccati a una finestra: chi avvisare quando si chiudono.
static mut SHEETS: Vec<(Ref, End)> = Vec::new();
/// Come: un blocco, un metodo di qualcuno (`didEnd:returnCode:contextInfo:`), o niente, solo una cosa da lasciar andare.
pub enum End { Block(usize), Call(Ref, Sel, usize), Drop(Ref) }
pub unsafe fn ending(s: Ref, b: usize) { if b != 0 { later(s, End::Block(block::_Block_copy(b as *mut _) as usize)) } }
pub unsafe fn later(s: Ref, e: End) { (*&raw mut SHEETS).push((s, e)); }
pub unsafe fn ended(s: Ref, c: isize) {
    while let Some(i) = (*&raw const SHEETS).iter().position(|e| e.0 == s) {
        match (*&raw mut SHEETS).remove(i).1 {
            End::Block(b) => { core::mem::transmute::<usize, extern "C" fn(usize, isize)>(arm::to((*(b as *const block::Block)).run))(b, c); block::_Block_release(b as *mut _); }
            End::Call(to, sel, info) => old::reply(to, sel, s, c, info),
            End::Drop(o) => { objc_autorelease(o); }
        }
    }
}
unsafe fn pick(mask: usize, out: bool) -> Ref { LOCK.take(); let q = &mut *&raw mut QUEUE; let i = q.iter().position(|e| mask >> ev(*e).kind.min(63) & 1 != 0); let r = i.map_or(0, |i| if out { q.remove(i).unwrap_or(0) } else { objc_retain(q[i]) }); LOCK.leave(); r }
/// Prima di dormire: quello che è cambiato va sullo schermo.
unsafe fn idle() { view::commit(); board::export(); way::flush(); }
/// Il programma nasce, o si trova: serve anche a chi apre finestre senza `NSApplication`.
unsafe fn wake() { if READY { return; } READY = way::start(); if !READY { say!("hmac: questo programma ha le finestre, e qui non c'è uno schermo\n"); return; } runloop::IDLE = Some(idle); }
unsafe fn chain(s: Sel) -> Ref {
    let mut seen = 0;
    for w in [KEY, MAIN] {
        if w == 0 || w == seen { continue; }
        seen = w;
        let mut r = win(w).first;
        while r != 0 { if responds(r, s) { return r; } r = send!(r, "nextResponder"); }
        if responds(w, s) { return w; }
        if responds(win(w).del, s) { return win(w).del; }
    }
    if responds(NSApp, s) { return NSApp; }
    let d = field(NSApp, 3);
    if responds(d, s) { d } else { 0 }
}
// Campi: 3 il delegato, 4 se è partito, 5 se gira, 6 la barra dei menu, 7 l'icona, 8 il menu dei servizi, 9 quello delle finestre.
class! { NSApplication: NSResponder, 7;
    + "sharedApplication"(c) -> Ref { if NSApp == 0 { wake(); let a = send!(c, "new"); if NSApp == 0 { NSApp = a; } } NSApp }
    - "init"(o) -> Ref { if NSApp == 0 { wake(); NSApp = o; } o } - "delegate"(o) -> Ref { field(o, 3) } - "setDelegate:"(o, d: Ref) { coll::write(o, 3, d) } - "isRunning"(o) -> bool { field(o, 5) != 0 } - "isActive"(_o) -> bool { ACTIVE } - "isHidden"(_o) -> bool { HIDDEN } - "currentEvent"(_o) -> Ref { NOW } - "keyWindow"(_o) -> Ref { KEY } - "mainWindow"(_o) -> Ref { MAIN } - "modalWindow"(_o) -> Ref { modal() } - "windows"(_o) -> Ref { listing(view::windows()) } - "orderedWindows"(_o) -> Ref { listing(view::windows().into_iter().rev()) } - "windowWithWindowNumber:"(_o, n: isize) -> Ref { view::by_number(n) } - "makeWindowsPerform:inOrder:"(_o, s: Sel, _i: bool) -> Ref { for w in view::windows() { perform(w, s, 0); } 0 } - "enumerateWindowsWithOptions:usingBlock:"(_o, _k: usize, b: usize) { let mut stop = false; for w in view::windows().into_iter().rev() { if stop { break; } found::two(b, w, &mut stop); } }
    - "finishLaunching"(o) { if field(o, 4) != 0 { return; } coll::write(o, 4, 1); report(o, field(o, 3), "NSApplicationWillFinishLaunchingNotification"); activate(true); report(o, field(o, 3), "NSApplicationDidFinishLaunchingNotification"); }
    - "run"(o) { send!(o, "finishLaunching" => ()); coll::write(o, 5, 1); let far = send!(&raw const found::NSDate as Ref, "distantFuture"); while field(o, 5) == 1 { let p = objc_autoreleasePoolPush(); let e = send!(o, "nextEventMatchingMask:untilDate:inMode:dequeue:", usize::MAX, far, runloop::kCFRunLoopDefaultMode as *const _ as Ref, true); if e != 0 { send!(o, "sendEvent:", e => ()); } objc_autoreleasePoolPop(p); } coll::write(o, 5, 0) }
    - "stop:"(o, _s: Ref) { if let Some(m) = (*&raw mut MODAL).last_mut() { m.1 = Some(-1000); } else { coll::write(o, 5, 2); } runloop::hurry() }
    - "terminate:"(o, _s: Ref) { let d = field(o, 3); if responds(d, sel!("applicationShouldTerminate:")) && send!(d, "applicationShouldTerminate:", o) != 1 { return; } send!(o, "replyToApplicationShouldTerminate:", true => ()) } - "replyToApplicationShouldTerminate:"(o, y: bool) { if y { report(o, field(o, 3), "NSApplicationWillTerminateNotification"); board::export(); way::flush(); proc::exit(0) } }
    - "nextEventMatchingMask:untilDate:inMode:dequeue:"(_o, mask: usize, until: Ref, mode: Ref, out: bool) -> Ref {
        let end = if until == 0 { 0.0 } else { send!(until, "timeIntervalSinceReferenceDate" => f64) };
        let mode = string(mode);
        let mut last = false;
        loop {
            fetch();
            #[cfg(feature = "spia")] if file::access(c"/tmp/mac/viste".as_ptr().cast(), 0) == 0 { file::unlink(c"/tmp/mac/viste".as_ptr().cast()); menu::walk(); for w in things(send!(NSApp, "windows")) { { let k = view::win(w); say!("FINESTRA {} {:?} vista {} riquadro {} livello {}\n", name_of(w), k.frame, k.seen, k.pane != 0, k.level); } view::list(view::win(w).content, 1); } }
            let e = pick(mask, out);
            if e != 0 { if out { objc_storeStrong(&raw mut NOW, e); } return auto(e); }
            if last { return 0; }
            last = end <= clock();
            if last { idle(); }
            runloop::run(runloop::CFRunLoopGetMain(), &mode, end, true);
            last |= end <= clock();
        }
    }
    - "postEvent:atStart:"(_o, e: Ref, first: bool) { queue(objc_retain(e), first) } - "discardEventsMatchingMask:beforeEvent:"(_o, m: usize, _b: Ref) { loop { let e = pick(m, true); if e == 0 { break; } objc_release(e); } }
    - "sendEvent:"(o, e: Ref) {
        let mut e = e;
        for l in (*&raw const EARS).clone() { if !l.3 && e != 0 && l.1 >> ev(e).kind.min(63) & 1 != 0 { e = tell(l.2, e); } }
        if e == 0 || !allowed(e) { return; }
        let k = ev(e);
        let w = if matches!(k.kind, 10..=12) { KEY } else { view::by_number(k.who) };
        // Una scorciatoia: prima la finestra, poi i menu.
        if k.kind == 10 && (k.mods & 0x140000 != 0 || k.mods & 0x800000 != 0) { if w != 0 && send!(w, "performKeyEquivalent:", e => bool) { return; } let m = field(o, 6); if m != 0 && modal() == 0 && send!(m, "performKeyEquivalent:", e => bool) { return; } }
        if w != 0 { objc_retain(w); send!(w, "sendEvent:", e => ()); objc_release(w); }
    }
    - "sendAction:to:from:"(o, s: Sel, to: Ref, from: Ref) -> bool { let t = if to != 0 { to } else { chain(s) }; let _ = o; if !responds(t, s) { return false; } perform(t, s, from); true } - "targetForAction:"(_o, s: Sel) -> Ref { chain(s) } - "targetForAction:to:from:"(_o, s: Sel, to: Ref, _f: Ref) -> Ref { if to != 0 { if responds(to, s) { to } else { 0 } } else { chain(s) } } - "tryToPerform:with:"(o, s: Sel, a: Ref) -> bool { let t = if responds(o, s) { o } else { field(o, 3) }; if responds(t, s) { perform(t, s, a); true } else { false } }
    - "validateMenuItem:"(_o, _i: Ref) -> bool { true }     - "activateIgnoringOtherApps:"(_o, _i: bool) { activate(true) } - "activate"(_o) { activate(true) } - "deactivate"(_o) {} - "hide:"(o, _s: Ref) { if HIDDEN { return; } HIDDEN = true; report(o, field(o, 3), "NSApplicationWillHideNotification"); for w in view::windows() { if win(w).pane != 0 { way::small(win(w).pane); } } report(o, field(o, 3), "NSApplicationDidHideNotification") } - "unhide:"(o, _s: Ref) { if !HIDDEN { return; } HIDDEN = false; report(o, field(o, 3), "NSApplicationWillUnhideNotification"); report(o, field(o, 3), "NSApplicationDidUnhideNotification") } - "unhideWithoutActivation"(o) { send!(o, "unhide:", 0usize => ()) } - "hideOtherApplications:"(_o, _s: Ref) {} - "unhideAllApplications:"(_o, _s: Ref) {} - "arrangeInFront:"(_o, _s: Ref) {} - "miniaturizeAll:"(_o, _s: Ref) {} - "preventWindowOrdering"(_o) {} - "updateWindows"(_o) {} - "setWindowsNeedUpdate:"(_o, _n: bool) {}
    - "activationPolicy"(_o) -> isize { 0 } - "setActivationPolicy:"(_o, _p: isize) -> bool { true } - "presentationOptions"(_o) -> usize { 0 } - "setPresentationOptions:"(_o, _p: usize) {} - "currentSystemPresentationOptions"(_o) -> usize { 0 } - "occlusionState"(_o) -> usize { 2 } - "isFullKeyboardAccessEnabled"(_o) -> bool { true } - "userInterfaceLayoutDirection"(_o) -> isize { 0 } - "requestUserAttention:"(_o, _k: usize) -> isize { 1 } - "cancelUserAttentionRequest:"(_o, _r: isize) {} - "appearance"(_o) -> Ref { 0 } - "setAppearance:"(_o, _a: Ref) {} - "effectiveAppearance"(_o) -> Ref { look(false) } - "isAutomaticCustomizeTouchBarMenuItemEnabled"(_o) -> bool { false } - "setAutomaticCustomizeTouchBarMenuItemEnabled:"(_o, _e: bool) {} - "disableRelaunchOnLogin"(_o) {} - "enableRelaunchOnLogin"(_o) {} - "registerForRemoteNotifications"(_o) {} - "registerServicesMenuSendTypes:returnTypes:"(_o, _s: Ref, _r: Ref) {} - "setServicesProvider:"(_o, _p: Ref) {} - "orderFrontStandardAboutPanel:"(_o, _s: Ref) {} - "orderFrontStandardAboutPanelWithOptions:"(_o, _d: Ref) {} - "orderFrontCharacterPalette:"(_o, _s: Ref) {} - "reportException:"(_o, _e: Ref) {}
    - "mainMenu"(o) -> Ref { field(o, 6) } - "setMainMenu:"(o, m: Ref) { keep(o, 6, m); view::bars() } - "servicesMenu"(o) -> Ref { field(o, 8) } - "setServicesMenu:"(o, m: Ref) { keep(o, 8, m) } - "windowsMenu"(o) -> Ref { field(o, 9) } - "setWindowsMenu:"(o, m: Ref) { keep(o, 9, m) } - "helpMenu"(_o) -> Ref { 0 } - "setHelpMenu:"(_o, _m: Ref) {} - "setAppleMenu:"(_o, _m: Ref) {} - "addWindowsItem:title:filename:"(_o, _w: Ref, _t: Ref, _f: bool) {} - "changeWindowsItem:title:filename:"(_o, _w: Ref, _t: Ref, _f: bool) {} - "removeWindowsItem:"(_o, _w: Ref) {} - "applicationIconImage"(o) -> Ref { if field(o, 7) == 0 { keep(o, 7, send!(&raw const paint::NSImage as Ref, "imageNamed:", words("NSApplicationIcon"))); } field(o, 7) } - "setApplicationIconImage:"(o, i: Ref) { keep(o, 7, i) } - "dockTile"(_o) -> Ref { static mut T: Ref = 0; only(&raw mut T, &NSDockTile) }
    - "runModalForWindow:"(o, w: Ref) -> isize { let s = send!(o, "beginModalSessionForWindow:", w); let far = send!(&raw const found::NSDate as Ref, "distantFuture"); let r = loop { if let Some(&(m, Some(r))) = (*&raw const MODAL).last() { if m == w { break r; } } let p = objc_autoreleasePoolPush(); let e = send!(o, "nextEventMatchingMask:untilDate:inMode:dequeue:", usize::MAX, far, runloop::NSModalPanelRunLoopMode as *const _ as Ref, true); if e != 0 { send!(o, "sendEvent:", e => ()); } objc_autoreleasePoolPop(p); if !win(w).seen && !is_kind(w, &panel::NSSavePanel.class) { break -1001; } }; send!(o, "endModalSession:", s => ()); r }
    - "beginModalSessionForWindow:"(_o, w: Ref) -> usize { objc_retain(w); (*&raw mut MODAL).push((w, None)); if !win(w).seen { send!(w, "center" => ()); } send!(w, "makeKeyAndOrderFront:", 0usize => ()); w } - "endModalSession:"(_o, w: usize) { let v = &mut *&raw mut MODAL; if let Some(i) = v.iter().rposition(|m| m.0 == w) { v.remove(i); objc_autorelease(w); } } - "runModalSession:"(o, w: usize) -> isize { loop { if let Some(&(_, Some(r))) = (*&raw const MODAL).iter().rfind(|m| m.0 == w) { return r; } let e = send!(o, "nextEventMatchingMask:untilDate:inMode:dequeue:", usize::MAX, 0usize, runloop::NSModalPanelRunLoopMode as *const _ as Ref, true); if e == 0 { return -1002; } send!(o, "sendEvent:", e => ()); } }
    - "stopModal"(o) { send!(o, "stopModalWithCode:", -1000isize => ()) } - "abortModal"(o) { send!(o, "stopModalWithCode:", -1001isize => ()) } - "stopModalWithCode:"(_o, c: isize) { if let Some(m) = (*&raw mut MODAL).last_mut() { m.1 = Some(c); } runloop::hurry() }
    - "beginSheet:modalForWindow:modalDelegate:didEndSelector:contextInfo:"(_o, s: Ref, w: Ref, d: Ref, e: Sel, i: usize) { if e != 0 { later(s, End::Call(d, e, i)); } send!(w, "beginSheet:completionHandler:", s, 0usize => ()) } - "endSheet:"(o, s: Ref) { send!(o, "endSheet:returnCode:", s, 0isize => ()) } - "endSheet:returnCode:"(_o, s: Ref, c: isize) { let w = send!(s, "sheetParent"); if w != 0 { send!(w, "endSheet:returnCode:", s, c => ()) } }
}
class! { NSDockTile: NSObject, 2; - "badgeLabel"(_o) -> Ref { 0 } - "setBadgeLabel:"(_o, _t: Ref) {} - "contentView"(_o) -> Ref { 0 } - "setContentView:"(_o, _v: Ref) {} - "display"(_o) {} - "size"(_o) -> Size { Size { w: 128.0, h: 128.0 } } - "showsApplicationBadge"(_o) -> bool { false } - "setShowsApplicationBadge:"(_o, _s: bool) {} }

// Lo schermo: uno.
pub unsafe fn screen() -> Rect { let (w, h) = if READY { way::screen() } else { (1280, 800) }; rect(0.0, 0.0, w as f64, h as f64) }
pub unsafe fn the_screen() -> Ref { static mut S: Ref = 0; only(&raw mut S, &NSScreen) }
class! { NSScreen: NSObject, 1;
    + "screens"(_c) -> Ref { listing([the_screen()]) } + "mainScreen"(_c) -> Ref { the_screen() } + "deepestScreen"(_c) -> Ref { the_screen() } + "screensHaveSeparateSpaces"(_c) -> bool { false }
    - "frame"(_o) -> Rect { screen() } - "visibleFrame"(_o) -> Rect { let s = screen(); rect(0.0, 0.0, s.size.w, s.size.h - 24.0) } - "backingScaleFactor"(_o) -> f64 { 1.0 } - "userSpaceScaleFactor"(_o) -> f64 { 1.0 } - "depth"(_o) -> i32 { 520 } - "supportedWindowDepths"(_o) -> *const i32 { static D: [i32; 2] = [520, 0]; D.as_ptr() } - "colorSpace"(_o) -> Ref { send!(&raw const paint::NSColorSpace as Ref, "sRGBColorSpace") } - "localizedName"(_o) -> Ref { words("HaikuOS") } - "maximumFramesPerSecond"(_o) -> isize { 60 } - "safeAreaInsets"(_o) -> [f64; 4] { [0.0; 4] } - "canRepresentDisplayGamut:"(_o, g: isize) -> bool { g == 1 } - "maximumExtendedDynamicRangeColorComponentValue"(_o) -> f64 { 1.0 } - "maximumPotentialExtendedDynamicRangeColorComponentValue"(_o) -> f64 { 1.0 } - "convertRectToBacking:"(_o, r: Rect) -> Rect { r } - "convertRectFromBacking:"(_o, r: Rect) -> Rect { r } - "backingAlignedRect:options:"(_o, r: Rect, _p: usize) -> Rect { r.whole() }
    - "deviceDescription"(_o) -> Ref { let d = coll::empty_map(); let v = &raw const found::NSValue as Ref; for (k, x) in [("NSScreenNumber", number(1)), ("NSDeviceResolution", send!(v, "valueWithSize:", Size { w: 72.0, h: 72.0 })), ("NSDeviceSize", send!(v, "valueWithSize:", screen().size)), ("NSDeviceBitsPerSample", number(8)), ("NSDeviceColorSpaceName", words("NSCalibratedRGBColorSpace")), ("NSDeviceIsScreen", words("YES"))] { cf::CFDictionarySetValue(d, words(k), x); } auto(d) }
}
/// L'aspetto, chiaro o scuro. Campo 1: il nome.
pub unsafe fn look(dark: bool) -> Ref { static mut KNOWN: [Ref; 2] = [0; 2]; let p = &raw mut KNOWN[dark as usize]; if *p == 0 { let o = only(p, &NSAppearance); keep(o, 1, words(if dark { "NSAppearanceNameDarkAqua" } else { "NSAppearanceNameAqua" })); } *p }
pub unsafe fn dim(a: Ref) -> Option<bool> { (a != 0).then(|| a == look(true)) }
class! { NSAppearance: NSObject, 1; + "currentAppearance"(_c) -> Ref { look(false) } + "currentDrawingAppearance"(_c) -> Ref { look(false) } + "setCurrentAppearance:"(_c, _a: Ref) {} + "appearanceNamed:"(_c, n: Ref) -> Ref { look(n != 0 && string(n).contains("Dark")) } - "name"(o) -> Ref { field(o, 1) } - "allowsVibrancy"(_o) -> bool { false } - "bestMatchFromAppearancesWithNames:"(o, l: Ref) -> Ref { let v = things(l); let me = string(field(o, 1)); v.iter().copied().find(|&n| string(n) == me).or(v.first().copied()).unwrap_or(0) } - "performAsCurrentDrawingAppearance:"(_o, b: usize) { core::mem::transmute::<usize, extern "C" fn(usize)>(arm::to((*(b as *const block::Block)).run))(b) } }

// Scrivere testo: un tasto è una lettera, o un comando per chi scrive.
unsafe fn command(k: &Event) -> Option<&'static str> {
    let shift = k.mods & 0x20000 != 0;
    Some(match *k.bare.first()? {
        0xF700 => if shift { "moveUpAndModifySelection:\0" } else { "moveUp:\0" }, 0xF701 => if shift { "moveDownAndModifySelection:\0" } else { "moveDown:\0" },
        0xF702 => match (k.mods & 0x180000 != 0, shift) { (true, true) => "moveWordLeftAndModifySelection:\0", (true, _) => "moveWordLeft:\0", (_, true) => "moveLeftAndModifySelection:\0", _ => "moveLeft:\0" },
        0xF703 => match (k.mods & 0x180000 != 0, shift) { (true, true) => "moveWordRightAndModifySelection:\0", (true, _) => "moveWordRight:\0", (_, true) => "moveRightAndModifySelection:\0", _ => "moveRight:\0" },
        0xF729 => if shift { "moveToBeginningOfLineAndModifySelection:\0" } else { "moveToBeginningOfLine:\0" }, 0xF72B => if shift { "moveToEndOfLineAndModifySelection:\0" } else { "moveToEndOfLine:\0" },
        0xF72C => "pageUp:\0", 0xF72D => "pageDown:\0", 0xF728 => "deleteForward:\0", 0x7F | 8 => if k.mods & 0x180000 != 0 { "deleteWordBackward:\0" } else { "deleteBackward:\0" },
        13 | 3 => "insertNewline:\0", 9 => "insertTab:\0", 0x19 => "insertBacktab:\0", 0x1B => "cancelOperation:\0",
        _ => return None,
    })
}
pub unsafe fn interpret(o: Ref, e: Ref) {
    let k = ev(e);
    if let Some(c) = command(k) { send!(o, "doCommandBySelector:", sel(c.as_ptr()) => ()); return; }
    if k.mods & 0x140000 != 0 || k.text.first().is_none_or(|c| *c < 32 || (0xF700..0xF900).contains(c)) { send!(o, "doCommandBySelector:", sel!("noop:") => ()); return; }
    let t = chars(&k.text);
    if responds(o, sel!("insertText:replacementRange:")) { send!(o, "insertText:replacementRange:", t, isize::MAX, 0isize => ()) } else { send!(o, "insertText:", t => ()) }
}
static mut WRITER: Ref = 0;
pub unsafe fn input(o: Ref) -> Ref { let c = only(&raw mut WRITER, &NSTextInputContext); if o != 0 { coll::write(c, 1, o); } c }
class! { NSTextInputContext: NSObject, 1; + "currentInputContext"(_c) -> Ref { let f = if KEY == 0 { 0 } else { win(KEY).first }; if f != 0 && f != KEY { input(f) } else { 0 } } + "localizedNameForInputSource:"(_c, i: Ref) -> Ref { i } - "initWithClient:"(o, c: Ref) -> Ref { coll::write(o, 1, c); o } - "client"(o) -> Ref { field(o, 1) } - "activate"(_o) {} - "deactivate"(_o) {} - "handleEvent:"(o, e: Ref) -> bool { interpret(field(o, 1), e); true } - "discardMarkedText"(_o) {} - "invalidateCharacterCoordinates"(_o) {} - "keyboardInputSources"(o) -> Ref { listing([send!(o, "selectedKeyboardInputSource")]) } - "selectedKeyboardInputSource"(_o) -> Ref { words("com.apple.keylayout.US") } - "setSelectedKeyboardInputSource:"(_o, _s: Ref) {} - "acceptsGlyphInfo"(_o) -> bool { false } - "setAcceptsGlyphInfo:"(_o, _a: bool) {} - "allowedInputSourceLocales"(_o) -> Ref { 0 } - "setAllowedInputSourceLocales:"(_o, _l: Ref) {} }

names! { NSAppearanceNameAqua "NSAppearanceNameAqua"; NSAppearanceNameDarkAqua "NSAppearanceNameDarkAqua"; NSImageNameApplicationIcon "NSApplicationIcon"; NSImageNameCaution "NSCaution"; NSImageNameInfo "NSInfo"; NSImageNameFolder "NSFolder"; kTISPropertyUnicodeKeyLayoutData "TISPropertyUnicodeKeyLayoutData"; kTISPropertyInputSourceLanguages "TISPropertyInputSourceLanguages"; kTISPropertyInputSourceID "TISPropertyInputSourceID"; kTISPropertyLocalizedName "TISPropertyLocalizedName"; }
c! {
    fn NSApplicationMain(_n: i32, _v: *const *const u8) -> i32 { let c = folder::main_pack(); let k = send!(c, "objectForInfoDictionaryKey:", words("NSPrincipalClass")); let k = if k == 0 { 0 } else { notes::NSClassFromString(k) }; let a = send!(if k == 0 { &raw const NSApplication as Ref } else { k }, "sharedApplication"); let p = objc_autoreleasePoolPush(); nib::main_nib(); objc_autoreleasePoolPop(p); send!(a, "run" => ()); 0 }
    fn NSApplicationLoad() -> bool { send!(&raw const NSApplication as Ref, "sharedApplication") != 0 }
    fn NSBeep() {}

    // Il modo dei tasti e la tastiera, come li chiede Carbon: `UCKeyTranslate` dice che cosa scrive un tasto.
    fn GetCurrentKeyModifiers() -> u32 { [(0x100000, 0x100), (0x20000, 0x200), (0x10000, 0x400), (0x80000, 0x800), (0x40000, 0x1000)].iter().filter(|b| MODS & b.0 != 0).map(|b| b.1).sum() } fn GetCurrentEventKeyModifiers() -> u32 { GetCurrentKeyModifiers() } fn LMGetKbdType() -> u8 { 40 } fn KBGetLayoutType(_t: i16) -> u32 { u32::from_be_bytes(*b"ISO ") } fn IsSecureEventInputEnabled() -> bool { false } fn EnableSecureEventInput() -> i32 { 0 } fn DisableSecureEventInput() -> i32 { 0 }
    fn TISCopyCurrentKeyboardInputSource() -> Ref { cfstr("com.haikuos.tastiera") } fn TISCopyCurrentKeyboardLayoutInputSource() -> Ref { cfstr("com.haikuos.tastiera") } fn TISCopyCurrentASCIICapableKeyboardLayoutInputSource() -> Ref { cfstr("com.haikuos.tastiera") } fn TISCopyInputMethodKeyboardLayoutOverride() -> Ref { 0 } fn TISCreateInputSourceList(_d: Ref, _a: bool) -> Ref { objc_retain(listing([words("com.haikuos.tastiera")])) } fn TISSelectInputSource(_s: Ref) -> i32 { 0 }
    fn TISGetInputSourceProperty(_s: Ref, k: Ref) -> Ref { match &*string(k) { "TISPropertyUnicodeKeyLayoutData" => { static mut D: Ref = 0; if D == 0 { D = cf::made(cf::Body::Data(b"HaikuOS\0".to_vec())); } D } "TISPropertyInputSourceLanguages" => listing([words(&cf::lang())]), "TISPropertyInputSourceID" | "TISPropertyLocalizedName" => words("com.haikuos.tastiera"), _ => 0 } }
    fn UCKeyTranslate(_l: usize, code: u16, _a: u16, mods: u32, _t: u32, _o: u32, dead: *mut u32, max: usize, n: *mut usize, p: *mut u16) -> i32 {
        if !dead.is_null() { *dead = 0; }
        let k = KEYS.iter().position(|k| *k as u16 == code && code != 255).unwrap_or(0) as u32;
        let c = match special(k) { Some((c, _)) if c < 0xF700 => match k { 55 => 42, 98 => 47, _ => c }, Some(_) => 0, None => way::letter(k, (mods & 2 != 0) as usize | ((mods & 8 != 0) as usize) << 1) as u32 as u16 };
        let c = if mods & 4 != 0 { char::from_u32(c as u32).map_or(c, |c| c.to_uppercase().next().unwrap_or(c) as u32 as u16) } else { c };
        *n = (c != 0 && max > 0) as usize;
        if *n == 1 { *p = c; }
        0
    }
}
