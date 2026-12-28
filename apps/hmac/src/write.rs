//! Scrivere: il testo che si cambia (`NSText`, `NSTextView`), e i campi di testo, che mentre ci si scrive ne prendono in prestito uno della
//! loro finestra e quando si finisce si tengono il risultato.
use crate::app::{self, ev};
use crate::cf::{chars, CFAbsoluteTimeGetCurrent as clock, Range};
use crate::coll::{field, listing};
use crate::found::{auto, words, Point, Rect, Size};
use crate::knobs::{act, inner, knob, redo, tint, NSTextField, NSTextFieldCell};
use crate::menu::{CARD, INK, LIGHT};
use crate::nib::Reader;
use crate::objc::*;
use crate::quartz::{ctx, rect};
use crate::runloop::{self, on_timer, Call};
use crate::text::{self, Line, NSMutableAttributedString};
use crate::view::{bounds, mark, perform, responds, view, win, NSView};
use crate::*;
use alloc::string::String;
use alloc::vec::Vec;

/// Una riga già in fila: da quale lettera a quale, dove sta, quanto è alta.
struct Row { from: usize, to: usize, at: Point, h: f64, line: Line }
/// Che cosa si può fare e come si mostra.
const EDIT: usize = 0; const PICK: usize = 1; const RICH: usize = 2; const FILL: usize = 3; const FIELD: usize = 4; const ONE: usize = 5; const TALL: usize = 6; const UNDO: usize = 7; const SECRET: usize = 8;
/// `pin` e `tip`: i due capi di quello che è scelto, il secondo si muove. `field` e `host`: il campo per cui si scrive, e la vista che lo mostra.
/// `past`: quello che si può annullare, dove, quante lettere ci sono adesso e che cosa c'era.
#[derive(Default)]
pub struct Page { store: Ref, pin: usize, tip: usize, goal: Option<f64>, rows: Vec<Row>, wide: f64, attrs: Ref, del: Ref, back: Ref, inset: Size, least: Size, on: [bool; 9], field: Ref, host: Ref, was: Ref, begun: bool, how: isize, past: Vec<(usize, usize, Ref)>, ahead: Vec<(usize, usize, Ref)>, layout: Ref, tank: Ref }
unsafe fn page<'a>(o: Ref) -> &'a mut Page { state::<Page>(o, 4) }
unsafe extern "C" fn gone_page(o: Ref) { if BEAT.0 == o { rest(); } let p = page(o); if p.store != 0 { text::own(p.store, 0); } for r in [p.layout, p.tank] { if r != 0 { coll::write(r, 1, 0); } } for (_, _, r) in p.past.drain(..).chain(p.ahead.drain(..)) { objc_release(r); } for r in [p.store, p.attrs, p.back, p.was, p.layout, p.tank] { objc_release(r); } lose::<Page>(o, 4) }

/// Lo spazio fra il testo e il bordo, a destra e a sinistra.
unsafe fn pad(o: Ref) -> f64 { page(o).inset.w + if page(o).on[FIELD] { 0.0 } else { 5.0 } }
unsafe fn store(o: Ref) -> Ref { let p = page(o); if p.store == 0 { p.store = notes::new(&NSTextStorage); text::own(p.store, o); } p.store }
unsafe fn len(o: Ref) -> usize { send!(store(o), "length") }
unsafe fn all(o: Ref) -> Vec<u16> { chars(send!(store(o), "string")) }
/// Gli attributi di chi scrive in `i`: quelli della lettera prima, o quelli decisi quando non ce n'è.
unsafe fn dress(o: Ref, i: usize) -> Ref { let n = len(o); if n > 0 { return send!(store(o), "attributesAtIndex:effectiveRange:", i.saturating_sub(1).min(n - 1), 0usize); } let p = page(o); if p.attrs == 0 { p.attrs = objc_retain(look(send!(&raw const text::NSFont as Ref, "userFontOfSize:", 0.0f64), tint(INK), 4)); } p.attrs }
unsafe fn look(f: Ref, c: Ref, side: usize) -> Ref { let s = auto(notes::new(&paint::NSMutableParagraphStyle)); send!(s, "setAlignment:", side => ()); send!(&raw const coll::NSDictionary as Ref, "dictionaryWithObjects:forKeys:", listing([f, c, s]), listing([words("NSFont"), words("NSColor"), words("NSParagraphStyle")])) }
unsafe fn side(o: Ref) -> usize { let s = text::get(dress(o, 0), text::NSParagraphStyleAttributeName); if s == 0 { 0 } else { send!(s, "alignment" => usize) } }
/// Pallini al posto delle lettere.
pub unsafe fn dots(s: Ref) -> Ref { let n = send!(s, "length"); if n == 0 { return s; } let d = send!(s, "attributesAtIndex:effectiveRange:", 0usize, 0usize); auto(send!(send!(&raw const text::NSAttributedString as Ref, "alloc"), "initWithString:attributes:", words(&"•".repeat(n)), d)) }
/// Le righe, rifatte solo se il testo o la larghezza sono cambiati.
unsafe fn rows<'a>(o: Ref) -> &'a [Row] {
    let (w, e) = (view(o).frame.size.w, pad(o));
    let own = (w - 2.0 * e).max(1.0);
    let room = if page(o).on[ONE] { 1e6 } else { own };
    if !page(o).rows.is_empty() && page(o).wide == w { return &page(o).rows; }
    let s = if page(o).on[SECRET] { dots(store(o)) } else { store(o) };
    let shift = match side(o) { 1 => 1.0, 2 => 0.5, _ => 0.0 };
    let (mut v, mut y) = (Vec::new(), page(o).inset.h);
    for l in text::wrap(s, room) { let ((from, to), h) = (l.span(), libm::ceil(l.asc + l.desc)); v.push(Row { from, to, at: Point { x: e + (own - l.w).max(0.0) * shift, y }, h, line: l }); y += h; }
    // Dopo l'ultimo a capo c'è una riga vuota.
    let n = len(o);
    if n == 0 || all(o).last() == Some(&10) { let f = text::of(text::get(dress(o, n), text::NSFontAttributeName)); v.push(Row { from: n, to: n, at: Point { x: e + own * shift, y }, h: libm::ceil(f.asc() + f.desc()), line: Line::default() }); }
    let p = page(o);
    (p.rows, p.wide) = (v, w);
    &p.rows
}
unsafe fn high(o: Ref) -> f64 { rows(o).last().map_or(0.0, |r| r.at.y + r.h) + page(o).inset.h }
unsafe fn row_of(o: Ref, i: usize) -> usize { rows(o).iter().rposition(|r| r.from <= i).unwrap_or(0) }
unsafe fn caret(o: Ref, i: usize) -> Rect { let r = &rows(o)[row_of(o, i)]; rect(r.at.x + r.line.x(i as isize), r.at.y, 1.5, r.h) }
/// La lettera più vicina a un punto della riga `n`.
unsafe fn near(o: Ref, n: usize, x: f64) -> usize { let v = rows(o); let r = &v[n]; let i = (r.line.near(x - r.at.x) as usize).clamp(r.from, r.to); if i == r.to && i > r.from && n + 1 < v.len() { i - 1 } else { i } }
unsafe fn spot(o: Ref, p: Point) -> usize { let v = rows(o); near(o, v.iter().position(|r| p.y < r.at.y + r.h).unwrap_or(v.len() - 1), p.x) }
unsafe fn chosen(o: Ref) -> (usize, usize) { let p = page(o); let n = len(o); (p.pin.min(p.tip).min(n), p.pin.max(p.tip).min(n)) }

/// Il testo è cambiato, da chi scrive o dal programma: righe da rifare, e la vista cresce con lui.
pub unsafe fn stirred(o: Ref) { let n = len(o); let p = page(o); p.rows.clear(); (p.pin, p.tip) = (p.pin.min(n), p.tip.min(n)); fitted(o); mark(o, bounds(o)); }
/// È alta quanto serve al testo, e almeno quanto la finestrella che la mostra.
pub unsafe fn fitted(o: Ref) {
    let p = page(o);
    if !p.on[TALL] || p.on[FIELD] { return; }
    let up = view(o).up;
    let least = if is_kind(up, &pages::NSClipView.class) { view(up).frame.size.h } else { p.least.h };
    let s = view(o).frame.size;
    let h = libm::ceil(high(o)).max(least);
    if h != s.h { send!(o, "setFrameSize:", Size { w: s.w, h } => ()); }
}
/// Fa vedere il punto dove si scrive.
unsafe fn reveal(o: Ref) {
    let r = caret(o, page(o).tip);
    if !page(o).on[FIELD] { send!(o, "scrollRectToVisible:", r.inset(-4.0, 0.0) => bool); return; }
    let b = bounds(o);
    let last = rows(o).iter().map(|r| r.line.w).fold(0.0, f64::max) + 2.0;
    let x = if r.at.x < b.at.x { r.at.x - b.size.w / 4.0 } else if r.right() > b.right() { r.right() - b.size.w } else { b.at.x };
    let y = if r.at.y < b.at.y { r.at.y } else if r.top() > b.top() { r.top() - b.size.h } else { b.at.y };
    let p = Point { x: x.min(last - b.size.w).max(0.0), y };
    if p != b.at { send!(o, "setBoundsOrigin:", p => ()); }
}
unsafe fn go(o: Ref, i: usize, more: bool) {
    let i = i.min(len(o));
    let p = page(o);
    if p.tip == i && (more || p.pin == i) { return; }
    p.tip = i;
    if !more { p.pin = i; }
    p.goal = None;
    shown(o);
}
unsafe fn shown(o: Ref) { BEAT.2 = true; reveal(o); mark(o, bounds(o)); if page(o).field == 0 { view::report(o, page(o).del, "NSTextViewDidChangeSelectionNotification"); } }
/// La persona cambia un pezzo: chi ascolta può dire di no; poi si può annullare.
unsafe fn edit(o: Ref, a: usize, z: usize, t: &[u16]) -> bool {
    if !page(o).on[EDIT] || a == z && t.is_empty() { return false; }
    // Un campo di una riga non va a capo.
    let t: Vec<u16> = if page(o).on[ONE] { t.iter().map(|c| if matches!(c, 10 | 13) { 32 } else { *c }).collect() } else { t.iter().map(|c| if *c == 13 { 10 } else { *c }).collect() };
    let s = words(&String::from_utf16_lossy(&t));
    let r = Range { at: a as isize, n: (z - a) as isize };
    if !send!(o, "shouldChangeTextInRange:replacementString:", r, s => bool) { return false; }
    let old = send!(send!(store(o), "attributedSubstringFromRange:", r), "retain");
    let p = page(o);
    for (_, _, r) in p.ahead.drain(..) { objc_release(r); }
    // Le lettere di una parola si annullano insieme.
    let typing = a == z && t.len() == 1 && t[0] > 32;
    match p.past.last_mut() { Some(l) if typing && l.0 + l.1 == a && l.1 > 0 => { l.1 += 1; objc_release(old); } _ => p.past.push((a, t.len(), old)) }
    put(o, a, z, s, t.len());
    true
}
unsafe fn put(o: Ref, a: usize, z: usize, s: Ref, n: usize) {
    let new = auto(send!(send!(&raw const text::NSAttributedString as Ref, "alloc"), "initWithString:attributes:", s, dress(o, if a == 0 && z > 0 { 1 } else { a })));
    send!(store(o), "replaceCharactersInRange:withAttributedString:", Range { at: a as isize, n: (z - a) as isize }, new => ());
    let p = page(o);
    (p.pin, p.tip, p.goal) = (a + n, a + n, None);
    send!(o, "didChangeText" => ());
    shown(o);
}
/// Annulla, o rifà: scambia il pezzo di adesso con quello di prima.
unsafe fn back(o: Ref, redo: bool) {
    let p = page(o);
    let Some((a, n, old)) = (if redo { &mut p.ahead } else { &mut p.past }).pop() else { return };
    let r = Range { at: a as isize, n: n as isize };
    let now = objc_retain(send!(store(o), "attributedSubstringFromRange:", r));
    let k = send!(old, "length");
    if redo { p.past.push((a, k, now)) } else { p.ahead.push((a, k, now)) }
    send!(store(o), "replaceCharactersInRange:withAttributedString:", r, old => ());
    objc_release(old);
    let p = page(o);
    (p.pin, p.tip) = (a + k, a + k);
    send!(o, "didChangeText" => ());
    shown(o);
}
fn letter(c: u16) -> bool { char::from_u32(c as u32).is_none_or(|c| c.is_alphanumeric() || c == '_') }
/// Il capo della parola prima di `i`, o dopo.
fn word(t: &[u16], i: usize, ahead: bool) -> usize { let mut i = i; if ahead { while i < t.len() && !letter(t[i]) { i += 1; } while i < t.len() && letter(t[i]) { i += 1; } } else { while i > 0 && !letter(t[i - 1]) { i -= 1; } while i > 0 && letter(t[i - 1]) { i -= 1; } } i }
/// Una lettera avanti o indietro: chi ne occupa due non si spezza.
fn beside(t: &[u16], i: usize, ahead: bool) -> usize { if ahead { let n = (i + 1).min(t.len()); if n < t.len() && t[n] & 0xFC00 == 0xDC00 { n + 1 } else { n } } else { let n = i.saturating_sub(1); if n > 0 && t[n] & 0xFC00 == 0xDC00 { n - 1 } else { n } } }
unsafe fn climb(o: Ref, by: isize, more: bool) {
    let i = page(o).tip;
    let (n, x) = (row_of(o, i) as isize + by, page(o).goal.unwrap_or(caret(o, i).at.x));
    let last = rows(o).len() as isize - 1;
    go(o, if n < 0 { 0 } else if n > last { len(o) } else { near(o, n as usize, x) }, more);
    page(o).goal = Some(x);
}
unsafe fn screenful(o: Ref) -> isize { let r = rows(o)[0].h; ((view::seen(o).size.h / r) as isize - 1).max(1) }

/// Il segno dove si scrive va e viene: di quale testo, chi lo sveglia, se adesso si vede.
static mut BEAT: (Ref, Ref, bool) = (0, 0, false);
unsafe fn rest() { let t = core::mem::take(&mut *&raw mut BEAT.1); if t != 0 { runloop::CFRunLoopTimerInvalidate(t); cf::CFRelease(t); } BEAT.0 = 0; }
extern "C" fn blink(_t: Ref, _i: usize) { unsafe { let o = BEAT.0; if o == 0 { return; } BEAT.2 = !BEAT.2; let p = page(o); if p.pin == p.tip { mark(o, caret(o, p.tip).inset(-1.0, 0.0)); } } }
unsafe fn beat(o: Ref) { rest(); let t = on_timer(clock() + 0.53, 0.53, Call::Fn(blink as usize, 0), 0); BEAT = (o, t, true); runloop::CFRunLoopAddTimer(runloop::CFRunLoopGetMain(), t, runloop::kCFRunLoopCommonModes as *const _ as Ref); }

// I campi di testo.
/// Il testo dove si scrivono i campi di una finestra: uno solo, o quello che dà il programma.
pub unsafe fn field_editor(w: Ref, create: bool, o: Ref) -> Ref {
    let d = win(w).del;
    if responds(d, sel!("windowWillReturnFieldEditor:toObject:")) { let t = send!(d, "windowWillReturnFieldEditor:toObject:", w, o); if t != 0 { return t; } }
    if win(w).writer == 0 && create { let t = notes::new(&NSTextView); let t = send!(t, "initWithFrame:", rect(0.0, 0.0, 0.0, 0.0)); send!(t, "setFieldEditor:", true => ()); win(w).writer = t; }
    win(w).writer
}
unsafe fn host_of(o: Ref) -> Ref { let h = knob(o).host; if h != 0 { h } else if is_kind(o, &NSView.class) { o } else { 0 } }
/// Il testo in cui si sta scrivendo il campo `o`, se è così.
pub unsafe fn editor(o: Ref) -> Ref { let v = host_of(o); if v == 0 { return 0; } let w = view(v).win(); if w == 0 { return 0; } let t = win(w).writer; if t != 0 && page(t).field == o { t } else { 0 } }
/// Il comando a cui vanno davvero i tasti.
pub unsafe fn owner_of(f: Ref) -> Ref { if is_kind(f, &NSText.class) && page(f).field != 0 { page(f).host } else { f } }
/// Apre un campo per scriverci, con tutto scelto o no.
pub unsafe fn open(o: Ref, whole: bool) { let k = knob(o); if (k.edits() || k.picks()) && k.enabled() { begin(o, o, inner(o), whole); } }
/// Comincia a scrivere nel campo o nella cella `o`, mostrata da `v` nel rettangolo `r`.
pub unsafe fn begin(v: Ref, o: Ref, r: Rect, whole: bool) -> bool {
    let w = view(v).win();
    if w == 0 { return false; }
    let mut t = editor(o);
    if t == 0 {
        t = field_editor(w, true, o);
        if page(t).field != 0 && !done(t, 0, false) { return false; }
        let was = send!(o, "attributedStringValue");
        let k = knob(o);
        let one = k.single();
        let p = page(t);
        (p.field, p.host, p.begun, p.how) = (o, v, false, 0);
        (p.on[EDIT], p.on[PICK], p.on[ONE], p.on[SECRET], p.on[FIELD]) = (k.edits(), true, one, secret(o), true);
        for (_, _, r) in p.past.drain(..).chain(p.ahead.drain(..)) { objc_release(r); }
        objc_storeStrong(&mut p.was, send!(o, "stringValue"));
        objc_storeStrong(&mut p.attrs, look(knobs::font(o), if k.lit { tint(INK) } else { send!(o, "textColor") }, k.side()));
        send!(store(t), "setAttributedString:", was => ());
        let n = len(t);
        if n > 0 { send!(store(t), "setAttributes:range:", page(t).attrs, Range { at: 0, n: n as isize } => ()); }
        page(t).rows.clear();
        view(t).frame.size.w = r.size.w;
        let h = if one { rows(t)[0].h } else { r.size.h };
        view(t).set_bounds(None);
        view(t).frame = if one { rect(r.at.x, r.at.y + libm::floor(((r.size.h - h) / 2.0).max(0.0)), r.size.w, h.min(r.size.h)) } else { r };
        send!(v, "addSubview:", t => ());
        mark(v, bounds(v));
        if win(w).first != t { win(w).first = t; beat(t); }
    }
    let n = len(t);
    let p = page(t);
    (p.pin, p.tip) = if whole { (0, n) } else { (n, n) };
    BEAT.2 = true;
    reveal(t);
    mark(t, bounds(t));
    true
}
unsafe fn secret(o: Ref) -> bool { is_kind(o, &NSSecureTextField.class) || is_kind(o, &NSSecureTextFieldCell.class) }
/// Avvisa di quello che succede in un campo, con il testo in cui si scrive.
unsafe fn news(o: Ref, v: Ref, t: Ref, name: &str, how: isize) {
    let i = send!(&raw const coll::NSDictionary as Ref, "dictionaryWithObjects:forKeys:", listing([t, found::number(how as i64)]), listing([words("NSFieldEditor"), words("NSTextMovement")]));
    view::report_with(v, knob(o).delegate(), name, i);
}
/// Si smette di scrivere: il campo si tiene il testo, o quello che aveva. Falso se chi ascolta non è contento.
unsafe fn done(t: Ref, how: isize, drop: bool) -> bool {
    let (o, v) = (page(t).field, page(t).host);
    if o == 0 { return true; }
    let d = knob(o).delegate();
    if !drop && responds(d, sel!("control:textShouldEndEditing:")) && !send!(d, "control:textShouldEndEditing:", v, t => bool) { return false; }
    let s = words(&String::from_utf16_lossy(&all(t)));
    objc_retain(t); objc_retain(o); objc_retain(v);
    let begun = core::mem::take(&mut page(t).begun);
    page(t).field = 0;
    if BEAT.0 == t { rest(); }
    let w = view(t).win();
    if w != 0 && win(w).first == t { win(w).first = w; }
    send!(t, "removeFromSuperview" => ());
    if drop { knobs::set_text(o, page(t).was); } else if begun { value(o, s); }
    redo(o);
    mark(v, bounds(v));
    if !drop && begun && o != v { table::edited(v, o); }
    if !drop { news(o, v, t, "NSControlTextDidEndEditingNotification", how); if begun { split::push(o); } if how != 16 && begun && knob(o).at_end() { act(o); } }
    objc_autorelease(o); objc_autorelease(v); objc_autorelease(t);
    true
}
/// Il testo scritto diventa il valore del campo, passando da chi lo sa leggere.
unsafe fn value(o: Ref, s: Ref) {
    let f = send!(o, "formatter");
    if f == 0 { return knobs::set_text(o, s); }
    let (mut v, mut why): (Ref, Ref) = (0, 0);
    if send!(f, "getObjectValue:forString:errorDescription:", &mut v as *mut Ref, s, &mut why as *mut Ref => bool) { send!(o, "setObjectValue:", v => ()); return; }
    let d = knob(o).delegate();
    let was = page_was(o);
    if responds(d, sel!("control:didFailToFormatString:errorDescription:")) && send!(d, "control:didFailToFormatString:errorDescription:", host_of(o), s, why => bool) { knobs::set_text(o, s); } else { knobs::set_text(o, was); }
}
unsafe fn page_was(o: Ref) -> Ref { let w = view(host_of(o)).win(); if w != 0 && win(w).writer != 0 { page(win(w).writer).was } else { 0 } }
/// `NSControl.abortEditing`: lascia perdere quello che si stava scrivendo.
pub unsafe fn close(o: Ref, drop: bool) -> bool { let t = editor(o); t != 0 && done(t, 0, drop) }
/// Un clic in un campo ci porta il segno dove si scrive.
pub unsafe fn click(o: Ref, e: Ref) -> bool { if editor(o) == 0 { open(o, false); } let t = editor(o); if t == 0 { return false; } send!(t, "mouseDown:", e => ()); true }
/// Invio, Tab o Esc in un campo.
unsafe fn leave(t: Ref, how: isize) {
    let (o, v) = (page(t).field, page(t).host);
    let w = view(t).win();
    page(t).how = how;
    match how {
        17 | 18 => { if o != v && table::next(v, how == 17) { return; } view::turn(w, how == 17); }
        23 => { let e = send!(app::NSApp, "currentEvent"); if o != v { done(t, how, true); send!(w, "makeFirstResponder:", v => bool); } else if !send!(w, "performKeyEquivalent:", e => bool) { view::cancel(w); } }
        _ => {
            objc_retain(o); objc_retain(w);
            if done(t, how, false) {
                if o != v { send!(w, "makeFirstResponder:", v => bool); }
                else {
                    let sent = act(o);
                    if !sent { let e = send!(app::NSApp, "currentEvent"); send!(w, "performKeyEquivalent:", e => bool); }
                    if win(w).seen && win(w).first == w && view(v).win() == w && !view::veiled(v) { open(o, true); }
                }
            }
            objc_release(w); objc_release(o);
        }
    }
}

class! { NSTextStorage: NSMutableAttributedString, 0; - "addLayoutManager:"(_o, _m: Ref) {} - "removeLayoutManager:"(_o, _m: Ref) {} - "layoutManagers"(_o) -> Ref { listing([]) } - "edited:range:changeInLength:"(o, _k: usize, _r: Range, _n: isize) { let v = text::owner(o); if v != 0 { stirred(v); } } - "processEditing"(_o) {} - "delegate"(_o) -> Ref { 0 } - "setDelegate:"(_o, _d: Ref) {} - "font"(o) -> Ref { if send!(o, "length") == 0 { 0 } else { text::get(send!(o, "attributesAtIndex:effectiveRange:", 0usize, 0usize), text::NSFontAttributeName) } } - "setFont:"(o, f: Ref) { send!(o, "addAttribute:value:range:", words("NSFont"), f, Range { at: 0, n: send!(o, "length" => isize) } => ()) } }
// Dove va il testo, e chi lo mette in fila: chiedono tutto alla vista. Campo 1: la vista.
class! { NSTextContainer: NSObject, 2; - "initWithContainerSize:"(o, _s: Size) -> Ref { o } - "initWithSize:"(o, _s: Size) -> Ref { o } - "textView"(o) -> Ref { field(o, 1) } - "layoutManager"(o) -> Ref { if field(o, 1) == 0 { 0 } else { send!(field(o, 1), "layoutManager") } } - "containerSize"(o) -> Size { let t = field(o, 1); if t == 0 { return Size { w: 0.0, h: 0.0 }; } Size { w: if page(t).on[ONE] { 1e7 } else { view(t).frame.size.w - 2.0 * page(t).inset.w }, h: 1e7 } } - "size"(o) -> Size { send!(o, "containerSize" => Size) } - "setContainerSize:"(o, s: Size) { let t = field(o, 1); if t != 0 { page(t).on[ONE] = s.w > 1e5 && page(t).on[ONE]; stirred(t); } } - "setSize:"(o, s: Size) { send!(o, "setContainerSize:", s => ()) } - "widthTracksTextView"(o) -> bool { let t = field(o, 1); t == 0 || !page(t).on[ONE] } - "setWidthTracksTextView:"(o, w: bool) { let t = field(o, 1); if t != 0 { page(t).on[ONE] = !w; stirred(t); } } - "heightTracksTextView"(_o) -> bool { false } - "setHeightTracksTextView:"(_o, _h: bool) {} - "lineFragmentPadding"(_o) -> f64 { 5.0 } - "setLineFragmentPadding:"(_o, _p: f64) {} - "setLineBreakMode:"(_o, _p: usize) {} - "setMaximumNumberOfLines:"(_o, _p: usize) {} }
class! { NSLayoutManager: NSObject, 2;
    - "textStorage"(o) -> Ref { if field(o, 1) == 0 { 0 } else { store(field(o, 1)) } } - "addTextContainer:"(_o, _c: Ref) {} - "textContainers"(o) -> Ref { if field(o, 1) == 0 { listing([]) } else { listing([send!(field(o, 1), "textContainer")]) } } - "firstTextView"(o) -> Ref { field(o, 1) } - "ensureLayoutForTextContainer:"(_o, _c: Ref) {} - "invalidateDisplayForCharacterRange:"(o, _r: Range) { let t = field(o, 1); if t != 0 { mark(t, bounds(t)) } } - "setAllowsNonContiguousLayout:"(_o, _a: bool) {} - "setBackgroundLayoutEnabled:"(_o, _a: bool) {} - "setUsesFontLeading:"(_o, _a: bool) {} - "setDelegate:"(_o, _a: Ref) {} - "numberOfGlyphs"(o) -> usize { if field(o, 1) == 0 { 0 } else { len(field(o, 1)) } } - "glyphRangeForTextContainer:"(o, _c: Ref) -> Range { Range { at: 0, n: send!(o, "numberOfGlyphs" => isize) } } - "glyphRangeForCharacterRange:actualCharacterRange:"(_o, r: Range, a: *mut Range) -> Range { if !a.is_null() { *a = r; } r } - "characterRangeForGlyphRange:actualGlyphRange:"(_o, r: Range, a: *mut Range) -> Range { if !a.is_null() { *a = r; } r }
    - "usedRectForTextContainer:"(o, _c: Ref) -> Rect { let t = field(o, 1); if t == 0 { return rect(0.0, 0.0, 0.0, 0.0); } let w = rows(t).iter().map(|r| r.line.w).fold(0.0, f64::max); rect(0.0, 0.0, w + 10.0, high(t) - 2.0 * page(t).inset.h) } - "boundingRectForGlyphRange:inTextContainer:"(o, r: Range, _c: Ref) -> Rect { let t = field(o, 1); if t == 0 { return rect(0.0, 0.0, 0.0, 0.0); } caret(t, r.at as usize).all(caret(t, (r.at + r.n) as usize)) } - "defaultLineHeightForFont:"(_o, f: Ref) -> f64 { let f = text::of(f); libm::ceil(f.asc() + f.desc()) }
}
// I movimenti: da soli, e scegliendo quello che c'è in mezzo.
macro_rules! moves { ($($a:literal $b:literal $o:ident $f:expr;)*) => { more! { NSText; $( - $a($o, _s: Ref) { let i: usize = $f; go($o, i, false) } - $b($o, _s: Ref) { let i: usize = $f; go($o, i, true) } )* } } }
moves! {
    "moveWordLeft:" "moveWordLeftAndModifySelection:" o word(&all(o), page(o).tip, false); "moveWordRight:" "moveWordRightAndModifySelection:" o word(&all(o), page(o).tip, true); "moveWordBackward:" "moveWordBackwardAndModifySelection:" o word(&all(o), page(o).tip, false); "moveWordForward:" "moveWordForwardAndModifySelection:" o word(&all(o), page(o).tip, true);
    "moveToBeginningOfLine:" "moveToBeginningOfLineAndModifySelection:" o rows(o)[row_of(o, page(o).tip)].from; "moveToEndOfLine:" "moveToEndOfLineAndModifySelection:" o near(o, row_of(o, page(o).tip), 1e9); "moveToLeftEndOfLine:" "moveToLeftEndOfLineAndModifySelection:" o rows(o)[row_of(o, page(o).tip)].from; "moveToRightEndOfLine:" "moveToRightEndOfLineAndModifySelection:" o near(o, row_of(o, page(o).tip), 1e9);
    "moveToBeginningOfDocument:" "moveToBeginningOfDocumentAndModifySelection:" _o 0; "moveToEndOfDocument:" "moveToEndOfDocumentAndModifySelection:" o len(o);
}
/// Cancella quello che è scelto, o da lì fino a `to`.
unsafe fn erase(o: Ref, to: impl Fn(&[u16], usize) -> usize) { let (a, z) = chosen(o); if a != z { edit(o, a, z, &[]); return; } let i = to(&all(o), a); edit(o, a.min(i), a.max(i), &[]); }
unsafe fn range(r: Range, o: Ref) -> (usize, usize) { let n = len(o); if r.at < 0 || r.at == isize::MAX { return chosen(o); } ((r.at as usize).min(n), ((r.at + r.n) as usize).min(n)) }
class! { NSText: NSView, 1 dies gone_page;
    - "initWithFrame:"(o, r: Rect) -> Ref { view(o).frame = r; let p = page(o); (p.on[EDIT], p.on[PICK], p.on[RICH], p.on[FILL], p.on[TALL], p.on[UNDO]) = (true, true, true, true, true, true); p.least = r.size; o }
    - "initWithCoder:"(o, c: Ref) -> Ref {
        let r = Reader(c);
        view::from(o, r);
        let p = page(o);
        (p.on[TALL], p.on[UNDO], p.on[EDIT], p.on[PICK], p.on[FILL], p.least) = (true, true, true, true, true, view(o).frame.size);
        if let Some((i, _)) = r.peek("NSSharedData") { r.inside(i, || { let f = r.int("NSFlags"); let p = page(o); (p.on[PICK], p.on[EDIT], p.on[RICH], p.on[FILL]) = (f & 1 != 0, f & 2 != 0, f & 4 != 0, f & 0x800 != 0); objc_storeStrong(&mut p.back, r.get("NSBackgroundColor")); }); }
        // Il testo sta tre scatole più in là.
        let s = r.peek("NSTextContainer").and_then(|(i, _)| r.inside(i, || r.peek("NSLayoutManager"))).map_or(0, |(i, _)| r.inside(i, || r.get("NSTextStorage")));
        if s != 0 { let d = if send!(s, "length") > 0 { send!(s, "attributesAtIndex:effectiveRange:", 0usize, 0usize) } else { 0 }; objc_storeStrong(&mut page(o).attrs, d); let p = page(o); p.store = objc_retain(s); text::own(s, o); }
        if r.has("NSDelegate") { page(o).del = r.get("NSDelegate"); }
        o
    }
    - "isFlipped"(_o) -> bool { true } - "acceptsFirstResponder"(o) -> bool { page(o).on[PICK] || page(o).on[EDIT] } - "becomeFirstResponder"(o) -> bool { beat(o); mark(o, bounds(o)); true } - "resignFirstResponder"(o) -> bool { let h = page(o).how; if page(o).field != 0 { return done(o, h, false); } if BEAT.0 == o { rest(); } mark(o, bounds(o)); if core::mem::take(&mut page(o).begun) { view::report(o, page(o).del, "NSTextDidEndEditingNotification"); } true } - "needsPanelToBecomeKey"(o) -> bool { page(o).on[EDIT] }
    - "becomeKeyWindow"(o) { mark(o, bounds(o)) } - "resignKeyWindow"(o) { mark(o, bounds(o)) }
    - "string"(o) -> Ref { words(&String::from_utf16_lossy(&all(o))) } - "setString:"(o, t: Ref) { let n = len(o); let t = if t == 0 { words("") } else { t }; let d = dress(o, 1); let s = auto(send!(send!(&raw const text::NSAttributedString as Ref, "alloc"), "initWithString:attributes:", t, d)); objc_storeStrong(&mut page(o).attrs, d); send!(store(o), "replaceCharactersInRange:withAttributedString:", Range { at: 0, n: n as isize }, s => ()); let n = len(o); let p = page(o); (p.pin, p.tip) = (n, n); for (_, _, r) in p.past.drain(..).chain(p.ahead.drain(..)) { objc_release(r); } }
    - "delegate"(o) -> Ref { page(o).del } - "setDelegate:"(o, d: Ref) { page(o).del = d } - "isEditable"(o) -> bool { page(o).on[EDIT] } - "setEditable:"(o, e: bool) { let p = page(o); p.on[EDIT] = e; p.on[PICK] |= e; } - "isSelectable"(o) -> bool { page(o).on[PICK] } - "setSelectable:"(o, e: bool) { let p = page(o); p.on[PICK] = e; p.on[EDIT] &= e; } - "isRichText"(o) -> bool { page(o).on[RICH] } - "setRichText:"(o, e: bool) { page(o).on[RICH] = e } - "drawsBackground"(o) -> bool { page(o).on[FILL] } - "setDrawsBackground:"(o, e: bool) { page(o).on[FILL] = e; mark(o, bounds(o)) } - "isFieldEditor"(o) -> bool { page(o).on[FIELD] } - "setFieldEditor:"(o, e: bool) { let p = page(o); p.on[FIELD] = e; if e { p.on[FILL] = false; } } - "backgroundColor"(o) -> Ref { page(o).back } - "setBackgroundColor:"(o, c: Ref) { objc_storeStrong(&mut page(o).back, c); mark(o, bounds(o)) } - "isVerticallyResizable"(o) -> bool { page(o).on[TALL] } - "setVerticallyResizable:"(o, e: bool) { page(o).on[TALL] = e } - "isHorizontallyResizable"(o) -> bool { page(o).on[ONE] } - "setHorizontallyResizable:"(_o, _e: bool) {} - "minSize"(o) -> Size { page(o).least } - "setMinSize:"(o, s: Size) { page(o).least = s } - "maxSize"(_o) -> Size { Size { w: 1e7, h: 1e7 } } - "setMaxSize:"(_o, _s: Size) {} - "sizeToFit"(o) { fitted(o) } - "importsGraphics"(_o) -> bool { false } - "setImportsGraphics:"(_o, _i: bool) {} - "usesFontPanel"(_o) -> bool { false } - "setUsesFontPanel:"(_o, _i: bool) {} - "isRulerVisible"(_o) -> bool { false }
    - "font"(o) -> Ref { text::get(dress(o, 1), text::NSFontAttributeName) } - "setFont:"(o, f: Ref) { change(o, "NSFont", f) } - "textColor"(o) -> Ref { text::get(dress(o, 1), text::NSForegroundColorAttributeName) } - "setTextColor:"(o, c: Ref) { change(o, "NSColor", if c == 0 { tint(INK) } else { c }) } - "alignment"(o) -> usize { side(o) } - "setAlignment:"(o, a: usize) { let s = auto(notes::new(&paint::NSMutableParagraphStyle)); send!(s, "setAlignment:", a => ()); change(o, "NSParagraphStyle", s) } - "setFont:range:"(o, f: Ref, r: Range) { send!(store(o), "addAttribute:value:range:", words("NSFont"), f, r => ()) } - "setTextColor:range:"(o, f: Ref, r: Range) { send!(store(o), "addAttribute:value:range:", words("NSColor"), f, r => ()) }
    - "selectedRange"(o) -> Range { let (a, z) = chosen(o); Range { at: a as isize, n: (z - a) as isize } } - "setSelectedRange:"(o, r: Range) { let n = len(o); let p = page(o); (p.pin, p.tip, p.goal) = ((r.at.max(0) as usize).min(n), ((r.at + r.n).max(0) as usize).min(n), None); shown(o) } - "scrollRangeToVisible:"(o, r: Range) { let i = (r.at.max(0) as usize).min(len(o)); send!(o, "scrollRectToVisible:", caret(o, i) => bool); } - "replaceCharactersInRange:withString:"(o, r: Range, t: Ref) { let (a, z) = range(r, o); let d = dress(o, a); let s = auto(send!(send!(&raw const text::NSAttributedString as Ref, "alloc"), "initWithString:attributes:", if t == 0 { words("") } else { t }, d)); send!(store(o), "replaceCharactersInRange:withAttributedString:", Range { at: a as isize, n: (z - a) as isize }, s => ()) }
    // Lo stile sta in un formato che non si scrive: qui passa il testo semplice.
    - "RTFFromRange:"(_o, _r: Range) -> Ref { 0 } - "checkSpelling:"(_o, _s: Ref) {} - "changeFont:"(_o, _s: Ref) {} - "underline:"(_o, _s: Ref) {} - "toggleRuler:"(_o, _s: Ref) {} - "alignLeft:"(o, _s: Ref) { send!(o, "setAlignment:", 0usize => ()) } - "alignCenter:"(o, _s: Ref) { send!(o, "setAlignment:", 2usize => ()) } - "alignRight:"(o, _s: Ref) { send!(o, "setAlignment:", 1usize => ()) }
    - "copy:"(o, _s: Ref) { let (a, z) = chosen(o); if a == z || page(o).on[SECRET] { return; } let b = send!(&raw const board::NSPasteboard as Ref, "generalPasteboard"); send!(b, "clearContents"); send!(b, "setString:forType:", words(&String::from_utf16_lossy(&all(o)[a..z])), words("public.utf8-plain-text") => bool); }
    - "cut:"(o, s: Ref) { if page(o).on[SECRET] { return; } send!(o, "copy:", s => ()); let (a, z) = chosen(o); edit(o, a, z, &[]); } - "paste:"(o, _s: Ref) { let t = send!(send!(&raw const board::NSPasteboard as Ref, "generalPasteboard"), "stringForType:", words("public.utf8-plain-text")); if t != 0 { let (a, z) = chosen(o); edit(o, a, z, &chars(t)); } } - "delete:"(o, _s: Ref) { let (a, z) = chosen(o); edit(o, a, z, &[]); } - "selectAll:"(o, _s: Ref) { let n = len(o); let p = page(o); (p.pin, p.tip) = (0, n); mark(o, bounds(o)); BEAT.2 = true; } - "undo:"(o, _s: Ref) { back(o, false) } - "redo:"(o, _s: Ref) { back(o, true) }
    - "validateMenuItem:"(o, i: Ref) -> bool { let (a, p) = (send!(i, "action" => Sel), page(o)); let some = p.pin != p.tip; if a == sel!("copy:") { some && !p.on[SECRET] } else if a == sel!("cut:") || a == sel!("delete:") { some && p.on[EDIT] } else if a == sel!("paste:") { p.on[EDIT] } else if a == sel!("undo:") { !p.past.is_empty() } else if a == sel!("redo:") { !p.ahead.is_empty() } else { true } }
    - "keyDown:"(o, e: Ref) { send!(o, "interpretKeyEvents:", listing([e]) => ()) }
    - "doCommandBySelector:"(o, s: Sel) {
        let (f, v) = (page(o).field, page(o).host);
        let d = if f != 0 { knob(f).delegate() } else { page(o).del };
        if f != 0 { if responds(d, sel!("control:textView:doCommandBySelector:")) && send!(d, "control:textView:doCommandBySelector:", v, o, s => bool) { return; } } else if responds(d, sel!("textView:doCommandBySelector:")) && send!(d, "textView:doCommandBySelector:", o, s => bool) { return; }
        if responds(o, s) { perform(o, s, 0); return; }
        let n = send!(o, "nextResponder");
        if n != 0 { send!(n, "doCommandBySelector:", s => ()) }
    }
    - "insertText:"(o, t: Ref) { let (a, z) = chosen(o); edit(o, a, z, &written(t)); } - "insertText:replacementRange:"(o, t: Ref, r: Range) { let (a, z) = range(r, o); edit(o, a, z, &written(t)); }
    - "insertNewline:"(o, _s: Ref) { if page(o).field != 0 { return leave(o, 16); } let (a, z) = chosen(o); edit(o, a, z, &[10]); } - "insertNewlineIgnoringFieldEditor:"(o, _s: Ref) { let (a, z) = chosen(o); edit(o, a, z, &[10]); } - "insertTab:"(o, _s: Ref) { if page(o).field != 0 { return leave(o, 17); } let (a, z) = chosen(o); edit(o, a, z, &[9]); } - "insertBacktab:"(o, _s: Ref) { if page(o).field != 0 { return leave(o, 18); } view::turn(view(o).win(), false) } - "cancelOperation:"(o, _s: Ref) { if page(o).field != 0 { return leave(o, 23); } let w = view(o).win(); let e = send!(app::NSApp, "currentEvent"); if w != 0 && !send!(w, "performKeyEquivalent:", e => bool) { view::cancel(w) } } - "noop:"(_o, _s: Ref) {}
    - "deleteBackward:"(o, _s: Ref) { erase(o, |t, i| beside(t, i, false)) } - "deleteForward:"(o, _s: Ref) { erase(o, |t, i| beside(t, i, true)) } - "deleteWordBackward:"(o, _s: Ref) { erase(o, |t, i| word(t, i, false)) } - "deleteWordForward:"(o, _s: Ref) { erase(o, |t, i| word(t, i, true)) } - "deleteToBeginningOfLine:"(o, _s: Ref) { let i = rows(o)[row_of(o, page(o).tip)].from; erase(o, |_, _| i) } - "deleteToEndOfLine:"(o, _s: Ref) { let i = near(o, row_of(o, page(o).tip), 1e9); erase(o, |_, _| i) }
    // Senza Maiusc una scelta si lascia dal suo capo.
    - "moveLeft:"(o, _s: Ref) { let (a, z) = chosen(o); go(o, if a != z { a } else { beside(&all(o), a, false) }, false) } - "moveRight:"(o, _s: Ref) { let (a, z) = chosen(o); go(o, if a != z { z } else { beside(&all(o), a, true) }, false) } - "moveLeftAndModifySelection:"(o, _s: Ref) { go(o, beside(&all(o), page(o).tip, false), true) } - "moveRightAndModifySelection:"(o, _s: Ref) { go(o, beside(&all(o), page(o).tip, true), true) } - "moveBackward:"(o, s: Ref) { send!(o, "moveLeft:", s => ()) } - "moveForward:"(o, s: Ref) { send!(o, "moveRight:", s => ()) }
    - "moveUp:"(o, _s: Ref) { climb(o, -1, false) } - "moveDown:"(o, _s: Ref) { climb(o, 1, false) } - "moveUpAndModifySelection:"(o, _s: Ref) { climb(o, -1, true) } - "moveDownAndModifySelection:"(o, _s: Ref) { climb(o, 1, true) } - "pageUp:"(o, _s: Ref) { climb(o, -screenful(o), false) } - "pageDown:"(o, _s: Ref) { climb(o, screenful(o), false) }
    - "mouseDown:"(o, e: Ref) {
        if !page(o).on[PICK] { let n = send!(o, "nextResponder"); if n != 0 { send!(n, "mouseDown:", e => ()) } return; }
        let here = |e: Ref| spot(o, send!(o, "convertPoint:fromView:", ev(e).at, 0usize => Point));
        let (i, clicks) = (here(e), ev(e).clicks);
        // Un clic una lettera, due una parola, tre la riga intera.
        let part = |i: usize| { let t = all(o); match clicks { 0 | 1 => (i, i), 2 => { let on = |k: usize| k < t.len() && letter(t[k]); if on(i) || i > 0 && on(i - 1) { let (mut a, mut z) = (i, i); while a > 0 && on(a - 1) { a -= 1; } while on(z) { z += 1; } (a, z) } else { (i, (i + 1).min(t.len())) } } _ => { let a = t[..i].iter().rposition(|c| *c == 10).map_or(0, |k| k + 1); (a, t[i..].iter().position(|c| *c == 10).map_or(t.len(), |k| i + k + 1)) } } };
        let (a, z) = part(i);
        if ev(e).mods & 0x20000 != 0 { go(o, i, true); } else { let p = page(o); (p.pin, p.tip, p.goal) = (a, z, None); shown(o); }
        let far = send!(&raw const found::NSDate as Ref, "distantFuture");
        loop {
            let e = send!(app::NSApp, "nextEventMatchingMask:untilDate:inMode:dequeue:", 0x44usize, far, words("NSEventTrackingRunLoopMode"), true);
            if e == 0 || ev(e).kind == 2 { return; }
            let (b, y) = part(here(e));
            let p = page(o);
            let new = if b < a { (z, b) } else { (a, y) };
            if clicks > 1 && (p.pin, p.tip) != new { (p.pin, p.tip) = new; shown(o); } else if clicks <= 1 { go(o, b, true); }
        }
    }
    - "drawRect:"(o, r: Rect) {
        let Some(k) = ctx(paint::here()) else { return };
        let p = page(o);
        if p.on[FILL] { k.color(if p.back != 0 && !paint::is_named(p.back) { paint::rgba(p.back) } else { CARD }); k.fill_rect(r); }
        let w = view(o).win();
        let mine = w != 0 && win(w).first == o;
        let (a, z) = chosen(o);
        let wide = view(o).frame.size.w.max(bounds(o).right());
        for l in rows(o).iter().filter(|l| l.at.y < r.top() && l.at.y + l.h > r.at.y) {
            if a < z && a.max(l.from) < z.min(l.to.max(l.from + 1)) {
                let from = l.at.x + if a > l.from { l.line.x(a as isize) } else { 0.0 };
                let to = if z > l.to || z == l.to && l.line.w == 0.0 { wide - pad(o) } else { l.at.x + l.line.x(z as isize) };
                k.color(if mine && view::KEY == w { [0.69, 0.79, 0.98, 1.0] } else { [0.85, 0.86, 0.88, 1.0] });
                k.fill_rect(rect(from, l.at.y, (to - from).max(1.0), l.h));
            }
            paint::print(&l.line, l.at);
        }
        if mine && a == z && BEAT.2 && page(o).on[EDIT] && view::KEY == w { k.color(LIGHT); k.fill_rect(caret(o, page(o).tip)); }
    }
}
unsafe fn written(t: Ref) -> Vec<u16> { chars(if is_kind(t, &text::NSAttributedString.class) { send!(t, "string") } else { t }) }
/// Cambia l'aspetto di tutto il testo, e di quello che verrà.
unsafe fn change(o: Ref, k: &str, v: Ref) { let d = auto(send!(dress(o, 1), "mutableCopy")); cf::CFDictionarySetValue(d, words(k), v); objc_storeStrong(&mut page(o).attrs, d); let n = len(o) as isize; if n > 0 { send!(store(o), "addAttribute:value:range:", words(k), v, Range { at: 0, n } => ()); } else { stirred(o); } }
class! { NSTextView: NSText, 0;
    + "fieldEditor"(c) -> Ref { let t = auto(send!(c, "new")); send!(t, "setFieldEditor:", true => ()); t } + "scrollableTextView"(c) -> Ref { let s = auto(send!(&raw const pages::NSScrollView as Ref, "new")); send!(s, "setHasVerticalScroller:", true => ()); let t = auto(send!(c, "new")); view(t).mask_all(); send!(s, "setDocumentView:", t => ()); s } + "registerForServices"(_c) {}
    - "initWithFrame:textContainer:"(o, r: Rect, _c: Ref) -> Ref { send!(o, "initWithFrame:", r) } - "textStorage"(o) -> Ref { store(o) } - "attributedString"(o) -> Ref { store(o) } - "layoutManager"(o) -> Ref { if page(o).layout == 0 { let m = notes::new(&NSLayoutManager); coll::write(m, 1, o); page(o).layout = m; } page(o).layout } - "textContainer"(o) -> Ref { if page(o).tank == 0 { let m = notes::new(&NSTextContainer); coll::write(m, 1, o); page(o).tank = m; } page(o).tank } - "textContainerInset"(o) -> Size { page(o).inset } - "setTextContainerInset:"(o, s: Size) { page(o).inset = s; stirred(o) } - "textContainerOrigin"(o) -> Point { let s = page(o).inset; Point { x: s.w, y: s.h } }
    - "typingAttributes"(o) -> Ref { dress(o, page(o).tip) } - "setTypingAttributes:"(o, d: Ref) { objc_storeStrong(&mut page(o).attrs, d) } - "selectedTextAttributes"(_o) -> Ref { auto(coll::empty_map()) } - "setSelectedTextAttributes:"(_o, _d: Ref) {} - "linkTextAttributes"(_o) -> Ref { auto(coll::empty_map()) } - "setLinkTextAttributes:"(_o, _d: Ref) {} - "defaultParagraphStyle"(_o) -> Ref { 0 } - "setDefaultParagraphStyle:"(_o, _d: Ref) {} - "insertionPointColor"(_o) -> Ref { tint(LIGHT) } - "setInsertionPointColor:"(_o, _c: Ref) {} - "selectedRanges"(o) -> Ref { listing([send!(&raw const found::NSValue as Ref, "valueWithRange:", send!(o, "selectedRange" => Range))]) } - "setSelectedRanges:"(o, l: Ref) { if let Some(v) = coll::things(l).first() { send!(o, "setSelectedRange:", send!(*v, "rangeValue" => Range) => ()) } } - "setSelectedRange:affinity:stillSelecting:"(o, r: Range, _a: usize, _s: bool) { send!(o, "setSelectedRange:", r => ()) } - "rangeForUserTextChange"(o) -> Range { send!(o, "selectedRange" => Range) }
    - "shouldChangeTextInRange:replacementString:"(o, r: Range, s: Ref) -> bool {
        let (f, d) = (page(o).field, page(o).del);
        if f != 0 {
            let (v, d) = (page(o).host, knob(f).delegate());
            if !page(o).begun { if responds(d, sel!("control:textShouldBeginEditing:")) && !send!(d, "control:textShouldBeginEditing:", v, o => bool) { return false; } page(o).begun = true; news(f, v, o, "NSControlTextDidBeginEditingNotification", 0); }
            // Chi sa leggere il campo può rifiutare quello che ne verrebbe fuori.
            let k = send!(f, "formatter");
            if k != 0 && responds(k, sel!("isPartialStringValid:newEditingString:errorDescription:")) { let (mut t, mut n): (Vec<u16>, Ref) = (all(o), 0); t.splice(r.at as usize..(r.at + r.n) as usize, chars(s)); if !send!(k, "isPartialStringValid:newEditingString:errorDescription:", words(&String::from_utf16_lossy(&t)), &mut n as *mut Ref, 0usize => bool) { return false; } }
            return true;
        }
        if !page(o).begun { if responds(d, sel!("textShouldBeginEditing:")) && !send!(d, "textShouldBeginEditing:", o => bool) { return false; } page(o).begun = true; view::report(o, d, "NSTextDidBeginEditingNotification"); }
        !responds(d, sel!("textView:shouldChangeTextInRange:replacementString:")) || send!(d, "textView:shouldChangeTextInRange:replacementString:", o, r, s => bool)
    }
    - "didChangeText"(o) { let (f, v) = (page(o).field, page(o).host); if f == 0 { return view::report(o, page(o).del, "NSTextDidChangeNotification"); } knobs::set_text(f, words(&String::from_utf16_lossy(&all(o)))); news(f, v, o, "NSControlTextDidChangeNotification", 0); if knob(f).each() { act(f); } }
    - "hasMarkedText"(_o) -> bool { false } - "markedRange"(_o) -> Range { Range { at: isize::MAX, n: 0 } } - "setMarkedText:selectedRange:replacementRange:"(_o, _t: Ref, _r: Range, _q: Range) {} - "unmarkText"(_o) {} - "validAttributesForMarkedText"(_o) -> Ref { listing([]) } - "characterIndexForPoint:"(o, p: Point) -> usize { let w = view(o).win(); let p = if w == 0 { p } else { send!(w, "convertPointFromScreen:", p => Point) }; spot(o, send!(o, "convertPoint:fromView:", p, 0usize => Point)) } - "characterIndexForInsertionAtPoint:"(o, p: Point) -> usize { spot(o, p) } - "firstRectForCharacterRange:actualRange:"(o, r: Range, _a: usize) -> Rect { let c = ask!(o, "convertRect:toView:", caret(o, r.at.max(0) as usize), 0usize => Rect); let w = view(o).win(); if w == 0 { c } else { ask!(w, "convertRectToScreen:", c => Rect) } }
    - "allowsUndo"(o) -> bool { page(o).on[UNDO] } - "setAllowsUndo:"(o, a: bool) { page(o).on[UNDO] = a } - "breakUndoCoalescing"(o) { if let Some(l) = page(o).past.last_mut() { if l.1 == 0 { return; } } } - "pasteAsPlainText:"(o, s: Ref) { send!(o, "paste:", s => ()) } - "pasteAsRichText:"(o, s: Ref) { send!(o, "paste:", s => ()) } - "complete:"(_o, _s: Ref) {} - "updateInsertionPointStateAndRestartTimer:"(_o, _r: bool) {} - "shouldDrawInsertionPoint"(o) -> bool { let p = page(o); p.pin == p.tip } - "updateRuler"(_o) {} - "updateFontPanel"(_o) {} - "invalidateTextContainerOrigin"(_o) {} - "setNeedsDisplayInRect:avoidAdditionalLayout:"(o, r: Rect, _a: bool) { mark(o, r) } - "setConstrainedFrameSize:"(o, s: Size) { send!(o, "setFrameSize:", s => ()) }
    - "setAutomaticQuoteSubstitutionEnabled:"(_o, _e: bool) {} - "setAutomaticDashSubstitutionEnabled:"(_o, _e: bool) {} - "setAutomaticTextReplacementEnabled:"(_o, _e: bool) {} - "setAutomaticSpellingCorrectionEnabled:"(_o, _e: bool) {} - "setAutomaticLinkDetectionEnabled:"(_o, _e: bool) {} - "setAutomaticDataDetectionEnabled:"(_o, _e: bool) {} - "setAutomaticTextCompletionEnabled:"(_o, _e: bool) {} - "setContinuousSpellCheckingEnabled:"(_o, _e: bool) {} - "isContinuousSpellCheckingEnabled"(_o) -> bool { false } - "setGrammarCheckingEnabled:"(_o, _e: bool) {} - "setSmartInsertDeleteEnabled:"(_o, _e: bool) {} - "setUsesFindBar:"(_o, _e: bool) {} - "setUsesFindPanel:"(_o, _e: bool) {} - "setIncrementalSearchingEnabled:"(_o, _e: bool) {} - "setUsesInspectorBar:"(_o, _e: bool) {} - "setUsesRuler:"(_o, _e: bool) {} - "setRulerVisible:"(_o, _e: bool) {} - "setAllowsImageEditing:"(_o, _e: bool) {} - "setDisplaysLinkToolTips:"(_o, _e: bool) {} - "setAcceptsGlyphInfo:"(_o, _e: bool) {} - "setAllowsDocumentBackgroundColorChange:"(_o, _e: bool) {} - "setEnabledTextCheckingTypes:"(_o, _e: u64) {} - "setLayoutOrientation:"(_o, _e: isize) {}
}

// I campi che somigliano a quello di testo.
class! { NSSecureTextField: NSTextField, 0; } class! { NSSecureTextFieldCell: NSTextFieldCell, 0; - "setEchosBullets:"(_o, _e: bool) {} - "echosBullets"(_o) -> bool { true } }
class! { NSSearchFieldCell: NSTextFieldCell, 0; } class! { NSSearchField: NSTextField, 0; - "sendsWholeSearchString"(o) -> bool { !knob(o).each() } - "setSendsWholeSearchString:"(o, w: bool) { knob(o).set_each(!w) } - "sendsSearchStringImmediately"(o) -> bool { knob(o).each() } - "setSendsSearchStringImmediately:"(o, w: bool) { knob(o).set_each(w) } - "recentSearches"(_o) -> Ref { listing([]) } - "setRecentSearches:"(_o, _l: Ref) {} - "setMaximumRecents:"(_o, _n: isize) {} - "setSearchMenuTemplate:"(_o, _m: Ref) {} - "searchMenuTemplate"(_o) -> Ref { 0 } - "setRecentsAutosaveName:"(_o, _n: Ref) {} - "searchButtonCell"(_o) -> Ref { 0 } - "setSearchButtonCell:"(_o, _c: Ref) {} - "cancelButtonCell"(_o) -> Ref { 0 } - "setCancelButtonCell:"(_o, _c: Ref) {} }
pub unsafe fn searches(o: Ref) -> bool { is_kind(o, &NSSearchField.class) || is_kind(o, &NSSearchFieldCell.class) }
pub unsafe fn hides(o: Ref) -> bool { secret(o) }
