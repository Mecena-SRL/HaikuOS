//! Le viste che ne contengono altre: quella che scorre (`NSScrollView`), il riquadro (`NSBox`), le schede (`NSTabView`); e i comandi piccoli che
//! mostrano qualcosa: immagine, barra di avanzamento, scelte in fila, cursori.
use crate::cf::string;
use crate::coll::{field, keep, listing, things};
use crate::found::{auto, words, Point, Rect, Size};
use crate::knobs::{act, custom, knob, measure, pill, redo, strokes, styled, tint, NSCell, NSControl};
use crate::menu::{copy, CARD, INK, LIGHT, LINE, PALE, PAPER};
use crate::nib::Reader;
use crate::objc::*;
use crate::quartz::{ctx, rect};
use crate::view::{bounds, flip, mark, responds, view, NSView};
use crate::*;
use alloc::vec::Vec;

/// Quanto spazio c'è fra una vista e quella che le sta dentro e la riempie: sinistra, sopra, destra, sotto.
pub unsafe fn margins(up: Ref, o: Ref) -> Option<[f64; 4]> {
    if up == 0 { return None; }
    if is_kind(up, &NSBox.class) && boxed(up).inner == o { let b = boxed(up); return Some(if b.kind > 2 || b.wide == 0.0 { [b.wide; 4] } else { [3.0, if b.place == 0 { 5.0 } else { 18.0 }, 3.0, 4.0] }); }
    if is_kind(up, &NSTabView.class) && tabs(up).shown == o { return Some(if tabs(up).bare { [0.0; 4] } else { [10.0, 33.0, 10.0, 7.0] }); }
    None
}
unsafe fn doc_of(o: Ref) -> Ref { if is_kind(o, &NSClipView.class) { field(o, 4) } else { 0 } }

// La finestrella su una vista più grande: l'origine delle sue misure è il punto a cui si è arrivati. Campi: 4 la vista, 5 il colore, 6 se lo disegna.
class! { NSClipView: NSView, 3 dies gone_clip;
    - "initWithCoder:"(o, c: Ref) -> Ref { let r = Reader(c); view::from(o, r); coll::write(o, 4, r.get("NSDocView")); keep(o, 5, r.get("NSBGColor")); coll::write(o, 6, (r.int("NScvFlags") & 4 != 0) as usize); let b = r.nums::<4>("NSBounds"); if let Some([x, y, ..]) = b { send!(o, "setBoundsOrigin:", Point { x, y } => ()); } o }
    - "isFlipped"(o) -> bool { let d = field(o, 4); d != 0 && flip(d) } - "documentView"(o) -> Ref { field(o, 4) } - "setDocumentView:"(o, d: Ref) { let old = field(o, 4); if old == d { return; } coll::write(o, 4, 0); if old != 0 { send!(old, "removeFromSuperview" => ()); } if d != 0 { send!(o, "addSubview:", d => ()); coll::write(o, 4, d); } send!(o, "scrollToPoint:", start(o) => ()); let s = view(o).up; if is_kind(s, &NSScrollView.class) { send!(s, "tile" => ()); } } - "willRemoveSubview:"(o, k: Ref) { if field(o, 4) == k { coll::write(o, 4, 0); } }
    - "documentRect"(o) -> Rect { let d = field(o, 4); if d == 0 { bounds(o) } else { view(d).frame.all(rect(0.0, 0.0, view(o).frame.size.w, view(o).frame.size.h)) } } - "documentVisibleRect"(o) -> Rect { bounds(o) } - "backgroundColor"(o) -> Ref { field(o, 5) } - "setBackgroundColor:"(o, c: Ref) { keep(o, 5, c); mark(o, bounds(o)) } - "drawsBackground"(o) -> bool { field(o, 6) != 0 } - "setDrawsBackground:"(o, d: bool) { coll::write(o, 6, d as usize); mark(o, bounds(o)) } - "copiesOnScroll"(_o) -> bool { false } - "setCopiesOnScroll:"(_o, _c: bool) {} - "documentCursor"(_o) -> Ref { 0 } - "setDocumentCursor:"(_o, _c: Ref) {} - "autoscroll:"(_o, _e: Ref) -> bool { false } - "setAutomaticallyAdjustsContentInsets:"(_o, _a: bool) {} - "contentInsets"(_o) -> [f64; 4] { [0.0; 4] } - "setContentInsets:"(_o, _i: [f64; 4]) {}
    - "constrainScrollPoint:"(o, p: Point) -> Point { kept(o, p) } - "constrainBoundsRect:"(o, r: Rect) -> Rect { Rect { at: kept(o, r.at), ..r } } - "scrollToPoint:"(o, p: Point) { let p = kept(o, p); if bounds(o).at == p { return; } send!(o, "setBoundsOrigin:", p => ()); reflect(o) }
    - "drawRect:"(o, r: Rect) { if field(o, 6) == 0 { return; } let c = field(o, 5); if let Some(k) = ctx(paint::here()) { k.color(if c != 0 && !paint::is_named(c) { paint::rgba(c) } else { CARD }); k.fill_rect(r); } }
    - "resizeSubviewsWithOldSize:"(o, s: Size) { for &k in view::kids(o).iter() { send!(k, "resizeWithOldSuperviewSize:", s => ()) } let p = bounds(o).at; send!(o, "scrollToPoint:", p => ()); reflect(o) }
}
unsafe extern "C" fn gone_clip(o: Ref) { objc_release(field(o, 5)) }
/// Da dove si comincia a leggere: in alto.
unsafe fn start(o: Ref) -> Point { let d = field(o, 4); if d == 0 || flip(d) { Point { x: 0.0, y: 0.0 } } else { Point { x: 0.0, y: (view(d).frame.size.h - view(o).frame.size.h).max(0.0) } } }
/// Non si scorre oltre i bordi.
unsafe fn kept(o: Ref, p: Point) -> Point { let d = field(o, 4); if d == 0 { return p; } let (f, s) = (view(d).frame, view(o).frame.size); let y = if flip(d) || f.size.h >= s.h { p.y.clamp(f.at.y, f.at.y + (f.size.h - s.h).max(0.0)) } else { f.at.y + f.size.h - s.h }; Point { x: libm::round(p.x.clamp(f.at.x, f.at.x + (f.size.w - s.w).max(0.0))), y: libm::round(y) } }
/// La parte che si vede è cambiata, o la vista è cresciuta: chi contiene la finestrella aggiusta le barre.
pub unsafe fn reflect(clip: Ref) { let d = field(clip, 4); if d != 0 { table::framed(d); } let s = view(clip).up; if is_kind(s, &NSScrollView.class) { send!(s, "reflectScrolledClipView:", clip => ()); } }
/// La vista dentro una finestrella ha cambiato misura.
pub unsafe fn grown(o: Ref) { gl::grown(o); if is_kind(o, &write::NSText.class) { write::fitted(o); } let c = view(o).up; if is_kind(c, &NSClipView.class) && field(c, 4) == o { let p = bounds(c).at; send!(c, "scrollToPoint:", p => ()); reflect(c); } }

/// Quanto è larga una barra di scorrimento.
const SLIM: f64 = 12.0;
// Campo 5 (dopo quelli di un comando): quanto se ne vede e a che punto si è, da 0 a 1.
class! { NSScroller: NSControl, 3;
    - "initWithCoder:"(o, c: Ref) -> Ref { view::from(o, Reader(c)); o } + "scrollerWidth"(_c) -> f64 { SLIM } + "scrollerWidthForControlSize:scrollerStyle:"(_c, _s: usize, _y: isize) -> f64 { SLIM } + "preferredScrollerStyle"(_c) -> isize { 1 } - "scrollerStyle"(_o) -> isize { 1 } - "setScrollerStyle:"(_o, _s: isize) {} - "setKnobStyle:"(_o, _s: isize) {} - "knobStyle"(_o) -> isize { 0 } - "usableParts"(_o) -> usize { 2 } - "setArrowsPosition:"(_o, _p: usize) {}
    - "knobProportion"(o) -> f64 { part(o)[0] } - "setKnobProportion:"(o, p: f64) { part(o)[0] = p; mark(o, bounds(o)) } - "doubleValue"(o) -> f64 { part(o)[1] } - "floatValue"(o) -> f32 { part(o)[1] as f32 } - "setDoubleValue:"(o, v: f64) { part(o)[1] = v.clamp(0.0, 1.0); mark(o, bounds(o)) } - "hitPart"(_o) -> usize { 2 } - "acceptsFirstResponder"(_o) -> bool { false }
    - "drawRect:"(o, _r: Rect) { let p = part(o)[0]; if p < 0.999 && p > 0.0 { let r = thumb(o); pill(r, 4.0, [0.4, 0.43, 0.48, if part(o)[2] > 0.0 { 0.75 } else { 0.45 }], None); } }
    - "mouseDown:"(o, e: Ref) {
        let tall = view(o).frame.size.h >= view(o).frame.size.w;
        let along = |p: Point| if tall { p.y } else { p.x };
        let (r, b) = (thumb(o), bounds(o));
        let (len, room) = if tall { (r.size.h, b.size.h) } else { (r.size.w, b.size.w) };
        let at = along(send!(o, "convertPoint:fromView:", app::ev(e).at, 0usize => Point));
        let from = along(r.at);
        // Fuori dal cursore ci si va subito.
        let grip = if at >= from && at <= from + len { at - from } else { len / 2.0 };
        part(o)[2] = 1.0;
        let mut p = at;
        loop {
            part(o)[1] = ((p - grip) / (room - len).max(1.0)).clamp(0.0, 1.0);
            mark(o, b);
            let s = view(o).up;
            if is_kind(s, &NSScrollView.class) { moved(s, o); } else { act(o); }
            let far = send!(&raw const found::NSDate as Ref, "distantFuture");
            let e = send!(app::NSApp, "nextEventMatchingMask:untilDate:inMode:dequeue:", 0x44usize, far, words("NSEventTrackingRunLoopMode"), true);
            if e == 0 || app::ev(e).kind == 2 { break; }
            p = along(send!(o, "convertPoint:fromView:", app::ev(e).at, 0usize => Point));
        }
        part(o)[2] = 0.0;
        mark(o, b);
    }
}
unsafe fn part<'a>(o: Ref) -> &'a mut [f64; 3] { &mut *((o + 40) as *mut [f64; 3]) }
unsafe fn thumb(o: Ref) -> Rect { let (b, p) = (bounds(o).inset(2.0, 2.0), part(o)); if b.size.h >= b.size.w { let h = (b.size.h * p[0]).max(24.0).min(b.size.h); rect(b.at.x, b.at.y + (b.size.h - h) * p[1], b.size.w, h) } else { let w = (b.size.w * p[0]).max(24.0).min(b.size.w); rect(b.at.x + (b.size.w - w) * p[1], b.at.y, w, b.size.h) } }

/// `edge`: bordo; `on`: barra in verticale, in orizzontale; `head`: la finestrella dei titoli di una tabella.
#[derive(Default)]
struct Roll { clip: Ref, bars: [Ref; 2], on: [bool; 2], edge: usize, head: Ref, step: f64 }
unsafe fn roll<'a>(o: Ref) -> &'a mut Roll { state::<Roll>(o, 4) }
unsafe extern "C" fn gone_roll(o: Ref) { lose::<Roll>(o, 4) }
unsafe fn plain(c: &'static Pair) -> Ref { auto(send!(c as *const Pair as Ref, "new")) }
unsafe fn clip_of(o: Ref) -> Ref { if roll(o).clip == 0 { let c = plain(&NSClipView); coll::write(c, 6, 1); send!(o, "addSubview:", c => ()); roll(o).clip = c; } roll(o).clip }
unsafe fn moved(s: Ref, bar: Ref) { let c = clip_of(s); let (all, seen) = (ask!(c, "documentRect" => Rect), bounds(c)); let v = part(bar)[1]; let p = if bar == roll(s).bars[0] { let v = if flip(c) { v } else { 1.0 - v }; Point { x: seen.at.x, y: all.at.y + (all.size.h - seen.size.h) * v } } else { Point { x: all.at.x + (all.size.w - seen.size.w) * v, y: seen.at.y } }; send!(c, "scrollToPoint:", p => ()); }
class! { NSScrollView: NSView, 1 dies gone_roll;
    + "frameSizeForContentSize:horizontalScrollerClass:verticalScrollerClass:borderType:controlSize:scrollerStyle:"(_c, s: Size, _h: Ref, _v: Ref, b: usize, _k: usize, _y: isize) -> Size { let e = if b == 0 { 0.0 } else { 2.0 }; Size { w: s.w + e, h: s.h + e } } + "contentSizeForFrameSize:horizontalScrollerClass:verticalScrollerClass:borderType:controlSize:scrollerStyle:"(_c, s: Size, _h: Ref, _v: Ref, b: usize, _k: usize, _y: isize) -> Size { let e = if b == 0 { 0.0 } else { 2.0 }; Size { w: s.w - e, h: s.h - e } }
    - "initWithFrame:"(o, r: Rect) -> Ref { view(o).frame = r; clip_of(o); send!(o, "tile" => ()); o }
    - "initWithCoder:"(o, c: Ref) -> Ref { let r = Reader(c); view::from(o, r); let f = r.int("NSsFlags"); let k = roll(o); k.clip = r.get("NSContentView"); (k.edge, k.on, k.head) = ((f & 3) as usize, [f & 16 != 0, f & 32 != 0], r.get("NSHeaderClipView")); for (i, n) in ["NSVScroller", "NSHScroller"].iter().enumerate() { let b = r.get(n); if b != 0 { if view(b).up != o { send!(o, "addSubview:", b => ()); } roll(o).bars[i] = b; } } clip_of(o); send!(o, "tile" => ()); let c = roll(o).clip; send!(c, "scrollToPoint:", start(c) => ()); o }
    - "isFlipped"(_o) -> bool { true } - "contentView"(o) -> Ref { clip_of(o) } - "setContentView:"(o, c: Ref) { let old = roll(o).clip; if old == c { return; } if old != 0 { send!(old, "removeFromSuperview" => ()); } roll(o).clip = c; if c != 0 { send!(o, "addSubview:", c => ()); } send!(o, "tile" => ()) } - "documentView"(o) -> Ref { field(clip_of(o), 4) } - "setDocumentView:"(o, d: Ref) { send!(clip_of(o), "setDocumentView:", d => ()); send!(o, "tile" => ()) } - "contentSize"(o) -> Size { view(clip_of(o)).frame.size } - "documentVisibleRect"(o) -> Rect { bounds(clip_of(o)) }
    - "borderType"(o) -> usize { roll(o).edge } - "setBorderType:"(o, b: usize) { roll(o).edge = b; send!(o, "tile" => ()) } - "hasVerticalScroller"(o) -> bool { roll(o).on[0] } - "setHasVerticalScroller:"(o, h: bool) { roll(o).on[0] = h; send!(o, "tile" => ()) } - "hasHorizontalScroller"(o) -> bool { roll(o).on[1] } - "setHasHorizontalScroller:"(o, h: bool) { roll(o).on[1] = h; send!(o, "tile" => ()) } - "verticalScroller"(o) -> Ref { bar(o, 0) } - "horizontalScroller"(o) -> Ref { bar(o, 1) } - "setVerticalScroller:"(_o, _s: Ref) {} - "setHorizontalScroller:"(_o, _s: Ref) {} - "backgroundColor"(o) -> Ref { field(clip_of(o), 5) } - "setBackgroundColor:"(o, c: Ref) { send!(clip_of(o), "setBackgroundColor:", c => ()) } - "drawsBackground"(o) -> bool { field(clip_of(o), 6) != 0 } - "setDrawsBackground:"(o, d: bool) { send!(clip_of(o), "setDrawsBackground:", d => ()) }
    - "autohidesScrollers"(_o) -> bool { true } - "setAutohidesScrollers:"(_o, _a: bool) {} - "scrollerStyle"(_o) -> isize { 1 } - "setScrollerStyle:"(_o, _s: isize) {} - "setScrollerKnobStyle:"(_o, _s: isize) {} - "lineScroll"(o) -> f64 { roll(o).step.max(10.0) } - "setLineScroll:"(o, s: f64) { roll(o).step = s } - "verticalLineScroll"(o) -> f64 { roll(o).step.max(10.0) } - "setVerticalLineScroll:"(o, s: f64) { roll(o).step = s } - "setHorizontalLineScroll:"(_o, _s: f64) {} - "setPageScroll:"(_o, _s: f64) {} - "setVerticalPageScroll:"(_o, _s: f64) {} - "setHorizontalPageScroll:"(_o, _s: f64) {} - "setScrollsDynamically:"(_o, _s: bool) {} - "setVerticalScrollElasticity:"(_o, _s: isize) {} - "setHorizontalScrollElasticity:"(_o, _s: isize) {} - "setUsesPredominantAxisScrolling:"(_o, _u: bool) {} - "setAutomaticallyAdjustsContentInsets:"(_o, _a: bool) {} - "contentInsets"(_o) -> [f64; 4] { [0.0; 4] } - "setContentInsets:"(_o, _i: [f64; 4]) {} - "setScrollerInsets:"(_o, _i: [f64; 4]) {} - "magnification"(_o) -> f64 { 1.0 } - "setAllowsMagnification:"(_o, _a: bool) {} - "setHasVerticalRuler:"(_o, _h: bool) {} - "setHasHorizontalRuler:"(_o, _h: bool) {} - "setRulersVisible:"(_o, _h: bool) {} - "rulersVisible"(_o) -> bool { false } - "setFindBarPosition:"(_o, _p: isize) {} - "flashScrollers"(_o) {}
    - "resizeSubviewsWithOldSize:"(o, _s: Size) { send!(o, "tile" => ()) } - "willRemoveSubview:"(o, k: Ref) { let r = roll(o); if r.clip == k { r.clip = 0; } if r.head == k { r.head = 0; } for b in &mut r.bars { if *b == k { *b = 0; } } }
    - "tile"(o) {
        let c = clip_of(o);
        let e = if roll(o).edge == 0 { 0.0 } else { 1.0 };
        let mut r = bounds(o).inset(e, e);
        if r.null() { return; }
        // I titoli di una tabella stanno sopra e scorrono solo di lato.
        let d = field(c, 4);
        let h = if d != 0 && responds(d, sel!("headerView")) { send!(d, "headerView") } else { 0 };
        if h != 0 {
            if roll(o).head == 0 { let n = plain(&NSClipView); send!(o, "addSubview:", n => ()); roll(o).head = n; }
            let (n, t) = (roll(o).head, view(h).frame.size.h);
            if field(n, 4) != h { send!(n, "setDocumentView:", h => ()); }
            send!(n, "setFrame:", rect(r.at.x, r.at.y, r.size.w, t) => ());
            r = rect(r.at.x, r.at.y + t, r.size.w, (r.size.h - t).max(0.0));
        } else if roll(o).head != 0 { let n = roll(o).head; send!(n, "removeFromSuperview" => ()); }
        send!(c, "setFrame:", r => ());
        for (i, f) in [rect(r.right() - SLIM, r.at.y, SLIM, r.size.h), rect(r.at.x, r.top() - SLIM, r.size.w, SLIM)].into_iter().enumerate() { let on = roll(o).on[i]; if on { let b = bar(o, i); send!(b, "setFrame:", f => ()); } else { let b = roll(o).bars[i]; if b != 0 { send!(b, "setHidden:", true => ()); } } }
        send!(o, "reflectScrolledClipView:", c => ());
    }
    - "reflectScrolledClipView:"(o, c: Ref) {
        let k = roll(o);
        if k.clip != c { return; }
        let (all, seen) = (ask!(c, "documentRect" => Rect), bounds(c));
        for i in 0..2 {
            let b = roll(o).bars[i];
            if b == 0 || !roll(o).on[i] { continue; }
            let (from, len, total) = if i == 0 { let f = if flip(c) { seen.at.y - all.at.y } else { all.top() - seen.top() }; (f, seen.size.h, all.size.h) } else { (seen.at.x - all.at.x, seen.size.w, all.size.w) };
            let more = total > len + 0.5;
            send!(b, "setHidden:", !more => ());
            if more { let new = [len / total, from / (total - len)]; if part(b)[..2] != new { part(b)[..2].copy_from_slice(&new); mark(b, bounds(b)); } }
        }
        let n = roll(o).head;
        if n != 0 { let p = Point { x: seen.at.x, y: 0.0 }; if bounds(n).at != p { send!(n, "setBoundsOrigin:", p => ()); } }
        found_moves(o);
    }
    - "scrollWheel:"(o, e: Ref) { let c = clip_of(o); let (b, by) = (bounds(c), app::ev(e).by); let k = roll(o).step.max(18.0); let old = b.at; let y = by.1 * k; send!(c, "scrollToPoint:", Point { x: old.x - by.0 * k, y: if flip(c) { old.y - y } else { old.y + y } } => ()); if bounds(c).at == old { let n = send!(o, "nextResponder"); if n != 0 { send!(n, "scrollWheel:", e => ()) } } }
    - "drawRect:"(o, _r: Rect) { if roll(o).edge != 0 { pill(bounds(o).inset(0.5, 0.5), 3.0, CARD, Some(LINE)); } }
}
/// Chi segue lo scorrere lo sa dagli avvisi della finestrella; le viste sotto il puntatore sono cambiate.
unsafe fn found_moves(o: Ref) { let w = view(o).win(); if w != 0 { view::win(w).needs = true; } }
unsafe fn bar(o: Ref, i: usize) -> Ref { if roll(o).bars[i] == 0 { let b = plain(&NSScroller); send!(o, "addSubview:", b => ()); roll(o).bars[i] = b; } roll(o).bars[i] }
more! { NSView;
    - "enclosingScrollView"(o) -> Ref { let mut v = view(o).up; while v != 0 && !is_kind(v, &NSScrollView.class) { v = view(v).up; } v }
    - "scrollRectToVisible:"(o, r: Rect) -> bool { let mut c = o; while c != 0 && !is_kind(c, &NSClipView.class) { c = view(c).up; } if c == 0 { return false; } let d = doc_of(c); if d == 0 { return false; } let r = send_rect(o, r, c); let b = bounds(c); let near = |a: f64, n: f64, from: f64, len: f64| if a < from { a } else if a + n > from + len { if n > len { a } else { a + n - len } } else { from }; let p = Point { x: near(r.at.x, r.size.w, b.at.x, b.size.w), y: near(r.at.y, r.size.h, b.at.y, b.size.h) }; if p == b.at { return false; } send!(c, "scrollToPoint:", p => ()); true }
    - "scrollPoint:"(o, p: Point) { let c = view(o).up; if is_kind(c, &NSClipView.class) { send!(c, "scrollToPoint:", send!(o, "convertPoint:toView:", p, c => Point) => ()); } }
}
unsafe fn send_rect(o: Ref, r: Rect, to: Ref) -> Rect { ask!(o, "convertRect:toView:", r, to => Rect) }

/// `kind` 0 riquadro, 2 linea, 3 riquadro semplice, 4 come vuole il programma; `place` 0 senza titolo; `wide` 0 senza bordo.
#[derive(Default)]
struct Boxed { inner: Ref, title: Ref, kind: usize, place: usize, fill: Ref, edge: Ref, wide: f64, round: f64, clear: bool, font: Ref }
unsafe fn boxed<'a>(o: Ref) -> &'a mut Boxed { state::<Boxed>(o, 4) }
unsafe extern "C" fn gone_box(o: Ref) { let b = boxed(o); for r in [b.title, b.fill, b.edge, b.font] { objc_release(r); } lose::<Boxed>(o, 4) }
class! { NSBox: NSView, 1 dies gone_box;
    - "initWithFrame:"(o, r: Rect) -> Ref { view(o).frame = r; (boxed(o).place, boxed(o).wide) = (2, 1.0); let v = plain(&NSView); view(v).mask_all(); send!(o, "setContentView:", v => ()); copy(&mut boxed(o).title, words("Title")); o }
    - "initWithCoder:"(o, c: Ref) -> Ref { let r = Reader(c); view::from(o, r); let b = boxed(o); (b.kind, b.place, b.clear, b.inner) = (r.int("NSBoxType") as usize, r.int("NSTitlePosition") as usize, r.on("NSTransparent"), r.get("NSContentView")); if let Some((i, _)) = r.peek("NSTitleCell") { r.inside(i, || { copy(&mut boxed(o).title, r.get("NSContents")); objc_storeStrong(&mut boxed(o).font, r.get("NSSupport")); }); } let b = boxed(o); objc_storeStrong(&mut b.fill, r.get("NSFillColor2")); objc_storeStrong(&mut b.edge, r.get("NSBorderColor2")); (b.wide, b.round) = (r.or("NSBorderWidth2", 1.0), r.real("NSCornerRadius2")); if r.has("NSBorderType") && r.int("NSBorderType") == 0 { b.wide = 0.0; } o }
    - "contentView"(o) -> Ref { boxed(o).inner } - "setContentView:"(o, v: Ref) { let old = boxed(o).inner; if old == v { return; } if old != 0 { send!(old, "removeFromSuperview" => ()); } boxed(o).inner = v; if v != 0 { send!(o, "addSubview:", v => ()); seat(o, v); } } - "willRemoveSubview:"(o, k: Ref) { if boxed(o).inner == k { boxed(o).inner = 0; } } - "title"(o) -> Ref { let t = boxed(o).title; if t == 0 { words("") } else { t } } - "setTitle:"(o, t: Ref) { copy(&mut boxed(o).title, t); mark(o, bounds(o)) } - "titleFont"(o) -> Ref { small(boxed(o).font) } - "setTitleFont:"(o, f: Ref) { objc_storeStrong(&mut boxed(o).font, f) } - "titlePosition"(o) -> usize { boxed(o).place } - "setTitlePosition:"(o, p: usize) { boxed(o).place = p; let v = boxed(o).inner; if v != 0 { seat(o, v); } mark(o, bounds(o)) } - "boxType"(o) -> usize { boxed(o).kind } - "setBoxType:"(o, k: usize) { boxed(o).kind = k; mark(o, bounds(o)) } - "borderType"(o) -> usize { (boxed(o).wide > 0.0) as usize } - "setBorderType:"(o, t: usize) { boxed(o).wide = (t > 0) as usize as f64 }
    - "fillColor"(o) -> Ref { boxed(o).fill } - "setFillColor:"(o, c: Ref) { objc_storeStrong(&mut boxed(o).fill, c); mark(o, bounds(o)) } - "borderColor"(o) -> Ref { boxed(o).edge } - "setBorderColor:"(o, c: Ref) { objc_storeStrong(&mut boxed(o).edge, c); mark(o, bounds(o)) } - "borderWidth"(o) -> f64 { boxed(o).wide } - "setBorderWidth:"(o, w: f64) { boxed(o).wide = w } - "cornerRadius"(o) -> f64 { boxed(o).round } - "setCornerRadius:"(o, w: f64) { boxed(o).round = w } - "isTransparent"(o) -> bool { boxed(o).clear } - "setTransparent:"(o, t: bool) { boxed(o).clear = t } - "contentViewMargins"(_o) -> Size { Size { w: 0.0, h: 0.0 } } - "setContentViewMargins:"(_o, _s: Size) {} - "sizeToFit"(_o) {} - "titleCell"(o) -> Ref { o } - "setFrameFromContentFrame:"(o, r: Rect) { send!(o, "setFrame:", r => ()) }
    - "intrinsicContentSize"(o) -> Size { if boxed(o).kind != 2 { return Size { w: -1.0, h: -1.0 }; } let s = view(o).frame.size; if s.w >= s.h { Size { w: -1.0, h: 1.0 } } else { Size { w: 1.0, h: -1.0 } } }
    - "drawRect:"(o, _r: Rect) {
        let (b, r) = (boxed(o), bounds(o));
        if b.clear { return; }
        let color = |c: Ref, d: [f64; 4]| if c == 0 || paint::is_named(c) { d } else { paint::rgba(c) };
        match b.kind {
            2 => { let l = if r.size.w >= r.size.h { rect(0.0, libm::floor(r.size.h / 2.0), r.size.w, 1.0) } else { rect(libm::floor(r.size.w / 2.0), 0.0, 1.0, r.size.h) }; pill(l, 0.0, LINE, None) }
            4 => { let e = b.wide / 2.0; pill(r.inset(e, e), b.round, color(b.fill, [0.0; 4]), (b.wide > 0.0).then(|| color(b.edge, LINE))) }
            3 => if b.wide > 0.0 { pill(r.inset(0.5, 0.5), 0.0, [0.0; 4], Some(LINE)) }
            _ if b.wide == 0.0 => {}
            _ => {
                // Le y vanno in su: il titolo sta in cima.
                let top = if b.place == 0 { 2.0 } else { 17.0 };
                pill(rect(3.5, 4.5, r.size.w - 7.0, r.size.h - top - 5.0), 6.0, [1.0, 1.0, 1.0, 0.55], Some(LINE));
                if b.place != 0 && b.title != 0 { let s = written(b.title, small(b.font), INK); paint::paragraph(s, rect(10.0, r.size.h - 15.0, r.size.w - 20.0, 15.0)); }
            }
        }
    }
}
unsafe fn small(f: Ref) -> Ref { if f != 0 { f } else { send!(&raw const text::NSFont as Ref, "systemFontOfSize:", 11.0f64) } }
/// Una scritta con quei caratteri e quel colore.
pub unsafe fn written(t: Ref, f: Ref, c: [f64; 4]) -> Ref { let d = send!(&raw const coll::NSDictionary as Ref, "dictionaryWithObjects:forKeys:", listing([f, tint(c)]), listing([words("NSFont"), words("NSColor")])); auto(send!(send!(&raw const text::NSAttributedString as Ref, "alloc"), "initWithString:attributes:", t, d)) }
/// Mette al suo posto la vista che riempie un'altra.
unsafe fn seat(up: Ref, o: Ref) { let Some([l, t, r, b]) = margins(up, o) else { return }; let s = view(up).frame.size; send!(o, "setFrame:", rect(l, if flip(up) { t } else { b }, (s.w - l - r).max(0.0), (s.h - t - b).max(0.0)) => ()); }

/// `bare`: senza linguette, le cambia il programma.
#[derive(Default)]
struct Tabs { items: Vec<Ref>, now: usize, shown: Ref, bare: bool, del: Ref }
unsafe fn tabs<'a>(o: Ref) -> &'a mut Tabs { state::<Tabs>(o, 4) }
unsafe extern "C" fn gone_tabs(o: Ref) { for i in tabs(o).items.drain(..) { objc_release(i); } lose::<Tabs>(o, 4) }
unsafe fn turn(o: Ref, n: usize) {
    let t = tabs(o);
    let Some(&i) = t.items.get(n) else { return };
    let (d, v) = (t.del, send!(i, "view"));
    if v == t.shown && v != 0 { t.now = n; return; }
    if responds(d, sel!("tabView:shouldSelectTabViewItem:")) && !send!(d, "tabView:shouldSelectTabViewItem:", o, i => bool) { return; }
    if responds(d, sel!("tabView:willSelectTabViewItem:")) { send!(d, "tabView:willSelectTabViewItem:", o, i => ()); }
    let t = tabs(o);
    let old = core::mem::replace(&mut t.shown, v);
    t.now = n;
    if old != 0 { send!(old, "removeFromSuperview" => ()); }
    if v != 0 { send!(o, "addSubview:", v => ()); seat(o, v); }
    fit::loosen(o);
    mark(o, bounds(o));
    if responds(d, sel!("tabView:didSelectTabViewItem:")) { send!(d, "tabView:didSelectTabViewItem:", o, i => ()); }
}
unsafe fn flaps(o: Ref) -> Vec<Rect> { let w: Vec<f64> = tabs(o).items.iter().map(|&i| { let t = send!(i, "label"); measure(written(t, small(0), INK), 1e6).w + 24.0 }).collect(); let mut x = libm::floor((bounds(o).size.w - w.iter().sum::<f64>()) / 2.0); let top = if flip(o) { 6.0 } else { bounds(o).size.h - 28.0 }; w.into_iter().map(|w| { let r = rect(x, top, w, 22.0); x += w; r }).collect() }
unsafe fn tab_at(o: Ref, i: Ref) -> usize { tabs(o).items.iter().position(|x| *x == i).unwrap_or(isize::MAX as usize) }
class! { NSTabView: NSView, 1 dies gone_tabs;
    - "initWithCoder:"(o, c: Ref) -> Ref { let r = Reader(c); view::from(o, r); let f = r.int("NSTvFlags"); let t = tabs(o); t.bare = matches!(f & 7, 4..=6) || r.int("NSTabViewType") >= 4; t.del = r.get("NSDelegate"); let sel = r.get("NSSelectedTabViewItem"); for i in r.list("NSTabViewItems") { coll::write(i, 5, o); tabs(o).items.push(objc_retain(i)); } let now = tabs(o).items.iter().position(|&i| i == sel).unwrap_or(0); let k = view(o).kids.first().copied().unwrap_or(0); let t = tabs(o); (t.now, t.shown) = (now, k); if k == 0 { turn(o, now); } o }
    - "tabViewItems"(o) -> Ref { listing(tabs(o).items.iter().copied()) } - "numberOfTabViewItems"(o) -> isize { tabs(o).items.len() as isize } - "tabViewItemAtIndex:"(o, i: usize) -> Ref { tabs(o).items.get(i).copied().unwrap_or(0) } - "indexOfTabViewItem:"(o, i: Ref) -> usize { tab_at(o, i) } - "indexOfTabViewItemWithIdentifier:"(o, n: Ref) -> usize { tabs(o).items.iter().position(|&i| { let k = send!(i, "identifier"); k != 0 && send!(k, "isEqual:", n => bool) }).unwrap_or(isize::MAX as usize) } - "selectedTabViewItem"(o) -> Ref { let t = tabs(o); t.items.get(t.now).copied().unwrap_or(0) }
    - "addTabViewItem:"(o, i: Ref) { coll::write(i, 5, o); tabs(o).items.push(objc_retain(i)); if tabs(o).items.len() == 1 { turn(o, 0); } mark(o, bounds(o)) } - "insertTabViewItem:atIndex:"(o, i: Ref, n: usize) { coll::write(i, 5, o); let t = tabs(o); t.items.insert(n.min(t.items.len()), objc_retain(i)); if t.items.len() == 1 { turn(o, 0); } else if n <= t.now { t.now += 1; } mark(o, bounds(o)) } - "removeTabViewItem:"(o, i: Ref) { let n = tab_at(o, i); let t = tabs(o); if n >= t.items.len() { return; } t.items.remove(n); if n < t.now { t.now -= 1; } else if n == t.now { let k = n.min(t.items.len().saturating_sub(1)); turn(o, k); } objc_release(i); mark(o, bounds(o)) }
    - "selectTabViewItem:"(o, i: Ref) { turn(o, tab_at(o, i)) } - "selectTabViewItemAtIndex:"(o, i: usize) { turn(o, i) } - "selectTabViewItemWithIdentifier:"(o, n: Ref) { turn(o, send!(o, "indexOfTabViewItemWithIdentifier:", n)) } - "selectFirstTabViewItem:"(o, _s: Ref) { turn(o, 0) } - "selectLastTabViewItem:"(o, _s: Ref) { turn(o, tabs(o).items.len().saturating_sub(1)) } - "selectNextTabViewItem:"(o, _s: Ref) { turn(o, tabs(o).now + 1) } - "selectPreviousTabViewItem:"(o, _s: Ref) { if tabs(o).now > 0 { turn(o, tabs(o).now - 1) } } - "takeSelectedTabViewItemFromSender:"(o, s: Ref) { turn(o, send!(s, "indexOfSelectedItem")) }
    - "delegate"(o) -> Ref { tabs(o).del } - "setDelegate:"(o, d: Ref) { tabs(o).del = d } - "tabViewType"(o) -> usize { if tabs(o).bare { 6 } else { 0 } } - "setTabViewType:"(o, t: usize) { tabs(o).bare = t >= 4; let v = tabs(o).shown; if v != 0 { seat(o, v); } } - "contentRect"(o) -> Rect { let s = view(o).frame.size; if tabs(o).bare { rect(0.0, 0.0, s.w, s.h) } else { rect(10.0, 7.0, s.w - 20.0, s.h - 40.0) } } - "font"(_o) -> Ref { small(0) } - "setFont:"(_o, _f: Ref) {} - "setControlSize:"(_o, _s: usize) {} - "setAllowsTruncatedLabels:"(_o, _s: bool) {} - "setDrawsBackground:"(_o, _s: bool) {} - "setTabPosition:"(_o, _s: usize) {} - "setTabViewBorderType:"(_o, _s: usize) {} - "minimumSize"(_o) -> Size { Size { w: 60.0, h: 60.0 } }
    - "mouseDown:"(o, e: Ref) { let p = send!(o, "convertPoint:fromView:", app::ev(e).at, 0usize => Point); if !tabs(o).bare { if let Some(i) = flaps(o).iter().position(|r| r.has(p)) { turn(o, i); } } }
    - "drawRect:"(o, _r: Rect) {
        if tabs(o).bare { return; }
        let b = bounds(o);
        pill(if flip(o) { rect(7.5, 17.5, b.size.w - 15.0, b.size.h - 28.0) } else { rect(7.5, 10.5, b.size.w - 15.0, b.size.h - 28.0) }, 6.0, [1.0, 1.0, 1.0, 0.55], Some(LINE));
        let f = flaps(o);
        let (Some(a), Some(z)) = (f.first(), f.last()) else { return };
        pill(a.all(*z).inset(-1.5, -1.5), 12.5, PAPER, Some(LINE));
        for (i, r) in f.iter().enumerate() { let on = i == tabs(o).now; if on { pill(*r, 11.0, LIGHT, None); } let s = written(send!(tabs(o).items[i], "label"), small(0), if on { CARD } else { INK }); let m = measure(s, 1e6); paint::paragraph(s, rect(r.at.x + (r.size.w - m.w) / 2.0, r.at.y + libm::floor((r.size.h - m.h) / 2.0), m.w + 1.0, m.h)); }
    }
}
// Una scheda. Campi: 1 il nome per il programma, 2 l'etichetta, 3 la vista, 4 chi prende i tasti, 5 di chi è, 6 l'aiuto.
class! { NSTabViewItem: NSObject, 6 dies gone_tab;
    + "tabViewItemWithViewController:"(c, v: Ref) -> Ref { let o = auto(send!(c, "new")); keep(o, 3, send!(v, "view")); keep(o, 2, send!(v, "title")); o } - "initWithIdentifier:"(o, n: Ref) -> Ref { keep(o, 1, n); o } - "initWithCoder:"(o, c: Ref) -> Ref { let r = Reader(c); keep(o, 1, r.get("NSIdentifier")); keep(o, 2, r.get("NSLabel")); keep(o, 3, r.get("NSView")); o } - "identifier"(o) -> Ref { field(o, 1) } - "setIdentifier:"(o, n: Ref) { keep(o, 1, n) } - "label"(o) -> Ref { if field(o, 2) == 0 { words("") } else { field(o, 2) } } - "setLabel:"(o, l: Ref) { keep(o, 2, l); if field(o, 5) != 0 { mark(field(o, 5), bounds(field(o, 5))); } } - "view"(o) -> Ref { if field(o, 3) == 0 { let v = plain(&NSView); view(v).mask_all(); keep(o, 3, v); } field(o, 3) }
    - "setView:"(o, v: Ref) { keep(o, 3, v); let t = field(o, 5); if t != 0 && tab_at(t, o) == tabs(t).now { let n = tabs(t).now; turn(t, n); } } - "initialFirstResponder"(o) -> Ref { field(o, 4) } - "setInitialFirstResponder:"(o, v: Ref) { coll::write(o, 4, v) } - "tabView"(o) -> Ref { field(o, 5) } - "tabState"(o) -> usize { let t = field(o, 5); (t == 0 || tab_at(t, o) != tabs(t).now) as usize } - "toolTip"(o) -> Ref { field(o, 6) } - "setToolTip:"(o, t: Ref) { keep(o, 6, t) } - "setColor:"(_o, _c: Ref) {} - "setImage:"(_o, _c: Ref) {}
}
unsafe extern "C" fn gone_tab(o: Ref) { for i in [1, 2, 3, 6] { objc_release(field(o, i)); } }

// Un'immagine: `look` come si adatta (0 rimpicciolita se serve, 1 stirata, 2 com'è, 3 grande quanto ci sta).
class! { NSImageView: NSControl, 0;
    + "imageViewWithImage:"(c, i: Ref) -> Ref { let o = auto(send!(c, "new")); send!(o, "setImage:", i => ()); o }
    - "initWithCoder:"(o, c: Ref) -> Ref { let r = Reader(c); view::from(o, r); knobs::from(o, r); if let Some((i, _)) = r.peek("NSCell") { r.inside(i, || (knob(o).look, knob(o).align) = (r.int("NSScale") as usize, r.int("NSAlign") as usize)); } o }
    - "imageScaling"(o) -> usize { knob(o).look } - "setImageScaling:"(o, s: usize) { knob(o).look = s; redo(o) } - "imageAlignment"(o) -> usize { knob(o).align } - "setImageAlignment:"(o, a: usize) { knob(o).align = a; redo(o) } - "imageFrameStyle"(_o) -> usize { 0 } - "setImageFrameStyle:"(_o, _s: usize) {} - "setAnimates:"(_o, _a: bool) {} - "animates"(_o) -> bool { false } - "setAllowsCutCopyPaste:"(_o, _a: bool) {} - "setContentTintColor:"(_o, _c: Ref) {} - "setSymbolConfiguration:"(_o, _c: Ref) {} - "objectValue"(o) -> Ref { knob(o).image } - "setObjectValue:"(o, v: Ref) { send!(o, "setImage:", if is_kind(v, &paint::NSImage.class) { v } else { 0 } => ()) } - "mouseDown:"(o, e: Ref) { let n = send!(o, "nextResponder"); if n != 0 { send!(n, "mouseDown:", e => ()) } }
    - "intrinsicContentSize"(o) -> Size { let i = knob(o).image; if i == 0 { Size { w: -1.0, h: -1.0 } } else { send!(i, "size" => Size) } }
    - "drawRect:"(o, _r: Rect) {
        if custom(o) { return; }
        let (k, b) = (knob(o), bounds(o));
        if k.image == 0 { return; }
        let z = send!(k.image, "size" => Size);
        if z.w <= 0.0 || z.h <= 0.0 { return; }
        let Size { w, h } = knobs::fitted(z, b.size, k.look as isize);
        // Dove si appoggia: 1 in alto, poi in senso antiorario a coppie; 4 a sinistra, 8 a destra, 5 in basso.
        let x = match k.align { 2 | 4 | 6 => 0.0, 3 | 7 | 8 => b.size.w - w, _ => (b.size.w - w) / 2.0 };
        let y = match k.align { 1..=3 => 0.0, 5..=7 => b.size.h - h, _ => (b.size.h - h) / 2.0 };
        send!(k.image, "drawInRect:fromRect:operation:fraction:respectFlipped:hints:", rect(libm::floor(x), libm::floor(y), w, h), rect(0.0, 0.0, 0.0, 0.0), 2usize, if k.on_off() { 0.4f64 } else { 1.0 }, true, 0usize => ());
    }
}
class! { NSImageCell: NSCell, 0; }

/// Quanto è fatto, fra `least` e `most`; `idle`: non si sa; `round`: gira.
struct Gauge { least: f64, most: f64, now: f64, idle: bool, round: bool, runs: bool, hides: bool, timer: Ref, turn: f64 }
impl Default for Gauge { fn default() -> Gauge { Gauge { least: 0.0, most: 100.0, now: 0.0, idle: true, round: false, runs: false, hides: false, timer: 0, turn: 0.0 } } }
unsafe fn gauge<'a>(o: Ref) -> &'a mut Gauge { state::<Gauge>(o, 4) }
unsafe extern "C" fn gone_gauge(o: Ref) { lose::<Gauge>(o, 4) }
class! { NSProgressIndicator: NSView, 1 dies gone_gauge;
    - "initWithCoder:"(o, c: Ref) -> Ref { let r = Reader(c); view::from(o, r); let f = r.int("NSpiFlags"); let g = gauge(o); (g.idle, g.round, g.hides) = (f & 2 != 0, f & 0x1000 != 0, f & 0x2000 != 0); (g.least, g.most) = (r.real("NSMinValue"), r.or("NSMaxValue", 100.0)); g.now = g.least; o }
    - "doubleValue"(o) -> f64 { gauge(o).now } - "setDoubleValue:"(o, v: f64) { gauge(o).now = v; mark(o, bounds(o)) } - "incrementBy:"(o, v: f64) { gauge(o).now += v; mark(o, bounds(o)) } - "minValue"(o) -> f64 { gauge(o).least } - "setMinValue:"(o, v: f64) { gauge(o).least = v } - "maxValue"(o) -> f64 { gauge(o).most } - "setMaxValue:"(o, v: f64) { gauge(o).most = v; mark(o, bounds(o)) } - "isIndeterminate"(o) -> bool { gauge(o).idle } - "setIndeterminate:"(o, i: bool) { gauge(o).idle = i; mark(o, bounds(o)) } - "style"(o) -> usize { gauge(o).round as usize } - "setStyle:"(o, s: usize) { gauge(o).round = s == 1; mark(o, bounds(o)) } - "isDisplayedWhenStopped"(o) -> bool { !gauge(o).hides } - "setDisplayedWhenStopped:"(o, d: bool) { gauge(o).hides = !d; mark(o, bounds(o)) } - "setUsesThreadedAnimation:"(_o, _u: bool) {} - "usesThreadedAnimation"(_o) -> bool { true } - "setBezeled:"(_o, _u: bool) {} - "setControlSize:"(_o, _u: usize) {} - "controlSize"(_o) -> usize { 0 } - "setControlTint:"(_o, _u: usize) {} - "sizeToFit"(_o) {} - "setObservedProgress:"(_o, _p: Ref) {}
    - "startAnimation:"(o, _s: Ref) { let g = gauge(o); if g.runs { return; } g.runs = true; let w = auto(notes::new(&_Turner)); coll::write(w, 1, o); g.timer = objc_retain(send!(&raw const notes::NSTimer as Ref, "timerWithTimeInterval:target:selector:userInfo:repeats:", 0.06f64, w, sel!("turn:"), 0usize, true)); runloop::CFRunLoopAddTimer(runloop::CFRunLoopGetMain(), g.timer, runloop::kCFRunLoopCommonModes as *const _ as Ref); mark(o, bounds(o)) }
    - "stopAnimation:"(o, _s: Ref) { stop(o); mark(o, bounds(o)) } - "animate:"(o, _s: Ref) { gauge(o).turn += 1.0; mark(o, bounds(o)) } - "viewWillMoveToWindow:"(o, w: Ref) { if w == 0 { stop(o); } }
    - "intrinsicContentSize"(o) -> Size { if gauge(o).round { Size { w: 24.0, h: 24.0 } } else { Size { w: -1.0, h: 12.0 } } }
    - "drawRect:"(o, _r: Rect) {
        let (g, b) = (gauge(o), bounds(o));
        if g.hides && !g.runs { return; }
        if g.round { let (c, r) = (Point { x: b.size.w / 2.0, y: b.size.h / 2.0 }, b.size.w.min(b.size.h) / 2.0 - 2.0); for i in 0..10 { let a = i as f64 * core::f64::consts::PI / 5.0; let k = ((i as f64 + g.turn) % 10.0) / 10.0; let (x, y) = (libm::sin(a), libm::cos(a)); strokes(&[(c.x + x * r * 0.5, c.y + y * r * 0.5), (c.x + x * r, c.y + y * r)], [0.05, 0.1, 0.18, 0.15 + 0.6 * k], 2.0); } return; }
        let r = rect(0.5, libm::floor(b.size.h / 2.0) - 3.5, b.size.w - 1.0, 7.0);
        pill(r, 3.5, LINE, None);
        if g.idle { if g.runs { let w = r.size.w * 0.3; let x = (g.turn * 9.0) % (r.size.w + w) - w; pill(rect(x, r.at.y, w, 7.0).both(r), 3.5, LIGHT, None); } } else { let k = ((g.now - g.least) / (g.most - g.least).max(1e-9)).clamp(0.0, 1.0); if k > 0.0 { pill(rect(r.at.x, r.at.y, (r.size.w * k).max(7.0), 7.0), 3.5, LIGHT, None); } }
    }
}
unsafe fn stop(o: Ref) { let g = gauge(o); g.runs = false; let t = core::mem::take(&mut g.timer); if t != 0 { send!(t, "invalidate" => ()); objc_release(t); } }
// Chi fa girare la ruota senza tenere viva la vista.
class! { _Turner: NSObject, 1; - "turn:"(o, _t: Ref) { let v = field(o, 1); if v != 0 { send!(v, "animate:", 0usize => ()); } } }

/// Una delle scelte in fila.
struct Slice { label: Ref, image: Ref, wide: f64, on: bool, off: bool, tag: isize, tip: Ref, menu: Ref }
impl Default for Slice { fn default() -> Slice { Slice { label: 0, image: 0, wide: 0.0, on: false, off: false, tag: 0, tip: 0, menu: 0 } } }
impl Drop for Slice { fn drop(&mut self) { unsafe { for r in [self.label, self.image, self.tip, self.menu] { objc_release(r); } } } }
/// `mode` 0 una sola, 1 quante se ne vuole, 2 solo mentre si preme.
#[derive(Default)]
struct Row { all: Vec<Slice>, mode: usize, last: isize }
/// Le tiene la cella, se il programma ne ha messa una sua.
unsafe fn row<'a>(o: Ref) -> &'a mut Row { let c = knob(o).cell; state::<Row>(if c != 0 && is_kind(c, &NSSegmentedCell.class) { c } else { o }, 5) }
unsafe extern "C" fn gone_row(o: Ref) { lose::<Row>(o, 5) }
unsafe fn slice<'a>(o: Ref, i: isize) -> &'a mut Slice { static mut NONE: Option<Slice> = None; let r = row(o); match r.all.get_mut(i as usize) { Some(s) => s, None => (*&raw mut NONE).insert(Slice::default()) } }
/// Quanto sono larghe: quelle senza misura si dividono lo spazio che resta.
unsafe fn cuts(o: Ref, w: f64) -> Vec<f64> { let own: Vec<f64> = row(o).all.iter().map(|s| if s.wide > 0.0 { s.wide } else { let t = if s.label == 0 || string(s.label).is_empty() { 0.0 } else { measure(styled(o, s.label, tint(INK)), 1e6).w }; let i = if s.image == 0 { 0.0 } else { send!(s.image, "size" => Size).w }; t + i + if t > 0.0 && i > 0.0 { 6.0 } else { 0.0 } + 16.0 }).collect(); let sum: f64 = own.iter().sum(); let more = if w > 0.0 { (w - 2.0 - sum) / own.len().max(1) as f64 } else { 0.0 }; own.iter().map(|x| (x + more).max(8.0)).collect() }
unsafe fn pick(o: Ref, i: isize) { let r = row(o); r.last = i; match r.mode { 1 => slice(o, i).on ^= true, _ => for (k, s) in row(o).all.iter_mut().enumerate() { s.on = k as isize == i; } } redo(o) }
class! { NSSegmentedControl: NSControl, 1 dies gone_row;
    + "segmentedControlWithLabels:trackingMode:target:action:"(c, l: Ref, m: usize, t: Ref, s: Sel) -> Ref { let o = auto(send!(c, "new")); for l in things(l) { row(o).all.push(Slice { label: objc_retain(l), ..Slice::default() }); } row(o).mode = m; send!(o, "setTarget:", t => ()); send!(o, "setAction:", s => ()); send!(o, "sizeToFit" => ()); o } + "segmentedControlWithImages:trackingMode:target:action:"(c, l: Ref, m: usize, t: Ref, s: Sel) -> Ref { let o = auto(send!(c, "new")); for l in things(l) { row(o).all.push(Slice { image: objc_retain(l), ..Slice::default() }); } row(o).mode = m; send!(o, "setTarget:", t => ()); send!(o, "setAction:", s => ()); send!(o, "sizeToFit" => ()); o }
    - "initWithCoder:"(o, c: Ref) -> Ref { let r = Reader(c); view::from(o, r); knobs::from(o, r); if let Some((i, _)) = r.peek("NSCell") { if row(o).all.is_empty() { r.inside(i, || slices(o, r)); } } o }
    - "segmentCount"(o) -> isize { row(o).all.len() as isize } - "setSegmentCount:"(o, n: isize) { row(o).all.resize_with(n.max(0) as usize, Slice::default); redo(o) } - "trackingMode"(o) -> usize { row(o).mode } - "setTrackingMode:"(o, m: usize) { row(o).mode = m } - "selectedSegment"(o) -> isize { let r = row(o); if r.mode == 2 { return r.last; } if r.mode == 1 && r.all.get(r.last as usize).is_some_and(|s| s.on) { return r.last; } r.all.iter().position(|s| s.on).map_or(-1, |i| i as isize) } - "indexOfSelectedItem"(o) -> isize { send!(o, "selectedSegment" => isize) } - "setSelectedSegment:"(o, i: isize) { let r = row(o); r.last = i; for (k, s) in r.all.iter_mut().enumerate() { if r.mode != 1 || i < 0 { s.on = false; } if k as isize == i { s.on = true; } } redo(o) } - "selectSegmentWithTag:"(o, t: isize) -> bool { let i = row(o).all.iter().position(|s| s.tag == t); if let Some(i) = i { send!(o, "setSelectedSegment:", i as isize => ()); } i.is_some() } - "selectedTag"(o) -> isize { let i = send!(o, "selectedSegment" => isize); slice(o, i).tag }
    - "setLabel:forSegment:"(o, t: Ref, i: isize) { copy(&mut slice(o, i).label, t); redo(o) } - "labelForSegment:"(o, i: isize) -> Ref { slice(o, i).label } - "setImage:forSegment:"(o, t: Ref, i: isize) { objc_storeStrong(&mut slice(o, i).image, t); redo(o) } - "imageForSegment:"(o, i: isize) -> Ref { slice(o, i).image } - "setWidth:forSegment:"(o, w: f64, i: isize) { slice(o, i).wide = w; redo(o) } - "widthForSegment:"(o, i: isize) -> f64 { slice(o, i).wide } - "setSelected:forSegment:"(o, s: bool, i: isize) { if s && row(o).mode != 1 { for k in &mut row(o).all { k.on = false; } } slice(o, i).on = s; redo(o) } - "isSelectedForSegment:"(o, i: isize) -> bool { slice(o, i).on } - "setEnabled:forSegment:"(o, e: bool, i: isize) { slice(o, i).off = !e; redo(o) } - "isEnabledForSegment:"(o, i: isize) -> bool { !slice(o, i).off } - "setTag:forSegment:"(o, t: isize, i: isize) { slice(o, i).tag = t } - "tagForSegment:"(o, i: isize) -> isize { slice(o, i).tag } - "setToolTip:forSegment:"(o, t: Ref, i: isize) { copy(&mut slice(o, i).tip, t) } - "toolTipForSegment:"(o, i: isize) -> Ref { slice(o, i).tip } - "setMenu:forSegment:"(o, m: Ref, i: isize) { objc_storeStrong(&mut slice(o, i).menu, m) } - "menuForSegment:"(o, i: isize) -> Ref { slice(o, i).menu } - "setImageScaling:forSegment:"(_o, _s: usize, _i: isize) {} - "segmentStyle"(_o) -> isize { 0 } - "setSegmentStyle:"(_o, _s: isize) {} - "setSegmentDistribution:"(_o, _s: isize) {} - "setSpringLoaded:"(_o, _s: bool) {}
    - "intrinsicContentSize"(o) -> Size { Size { w: cuts(o, 0.0).iter().sum::<f64>() + 2.0, h: 26.0 } }
    - "mouseDown:"(o, e: Ref) {
        if knob(o).on_off() { return; }
        let p = send!(o, "convertPoint:fromView:", app::ev(e).at, 0usize => Point);
        let mut x = 1.0;
        let Some(i) = cuts(o, bounds(o).size.w).iter().position(|w| { x += w; p.x < x }) else { return };
        let i = i as isize;
        if slice(o, i).off { return; }
        let m = slice(o, i).menu;
        if m != 0 { send!(m, "popUpMenuPositioningItem:atLocation:inView:", 0usize, Point { x: x - cuts(o, bounds(o).size.w)[i as usize], y: bounds(o).size.h }, o => bool); return; }
        pick(o, i);
        view::commit();
        act(o);
        if row(o).mode == 2 { slice(o, i).on = false; redo(o); }
    }
    - "drawRect:"(o, _r: Rect) {
        if custom(o) { return; }
        let b = bounds(o);
        let h = b.size.h.min(26.0);
        let y = libm::floor((b.size.h - h) / 2.0);
        pill(rect(0.5, y + 0.5, b.size.w - 1.0, h - 1.0), h / 2.0, CARD, Some(LINE));
        let mut x = 1.0;
        let cut = cuts(o, b.size.w);
        for (i, w) in cut.iter().enumerate() {
            let s = &row(o).all[i];
            let off = s.off || knob(o).on_off();
            if s.on { pill(rect(x + 1.0, y + 2.0, w - 2.0, h - 4.0), h / 2.0 - 2.0, if off { PALE } else { LIGHT }, None); } else if i > 0 && !row(o).all[i - 1].on { pill(rect(x, y + 6.0, 1.0, h - 12.0), 0.0, LINE, None); }
            let ink = if s.on { CARD } else if off { PALE } else { INK };
            let t = if s.label == 0 || string(s.label).is_empty() { 0 } else { written(s.label, knobs::font(o), ink) };
            let (m, z) = (if t == 0 { Size { w: 0.0, h: 0.0 } } else { measure(t, 1e6) }, if s.image == 0 { Size { w: 0.0, h: 0.0 } } else { send!(s.image, "size" => Size) });
            let k = if z.h > h - 6.0 { (h - 6.0) / z.h } else { 1.0 };
            let (iw, ih) = (z.w * k, z.h * k);
            let mut at = x + ((w - m.w - iw - if t != 0 && iw > 0.0 { 6.0 } else { 0.0 }) / 2.0).max(3.0);
            if iw > 0.0 { send!(s.image, "drawInRect:fromRect:operation:fraction:respectFlipped:hints:", rect(at, y + (h - ih) / 2.0, iw, ih), rect(0.0, 0.0, 0.0, 0.0), 2usize, if off { 0.4f64 } else { 1.0 }, true, 0usize => ()); at += iw + 6.0; }
            if t != 0 { paint::paragraph(t, rect(at, y + libm::floor((h - m.h) / 2.0), m.w + 1.0, m.h)); }
            x += w;
        }
    }
}
unsafe fn slices(o: Ref, r: Reader) {
    for i in r.list("NSSegmentImages") { if is_kind(i, &NSSegmentItem.class) { let s = core::mem::take(state::<Slice>(i, 1)); row(o).all.push(s); } }
    let k = row(o);
    (k.mode, k.last) = (r.int("NSTrackingMode") as usize, -1);
    if r.has("NSSelectedSegment") { let n = r.int("NSSelectedSegment") as isize; k.last = n; if let Some(s) = k.all.get_mut(n as usize) { s.on = true; } }
}
class! { NSSegmentedCell: NSCell, 1 dies gone_row; - "initWithCoder:"(o, c: Ref) -> Ref { knobs::absorb(o, Reader(c)); slices(o, Reader(c)); o } }
class! { NSSegmentItem: NSObject, 1 dies gone_slice; - "initWithCoder:"(o, c: Ref) -> Ref { let r = Reader(c); let k = |n: &str| objc_retain(r.get(&["NSSegmentItem", n].concat())); *state::<Slice>(o, 1) = Slice { label: k("Label"), image: k("Image"), wide: r.real("NSSegmentItemWidth"), on: r.on("NSSegmentItemSelected"), off: r.on("NSSegmentItemDisabled"), tag: r.int("NSSegmentItemTag") as isize, tip: k("Tooltip"), menu: k("Menu") }; o } }
unsafe extern "C" fn gone_slice(o: Ref) { lose::<Slice>(o, 1) }

// Un cursore fra due numeri: `range` è il meno, il più, adesso.
class! { NSSlider: NSControl, 0;
    + "sliderWithTarget:action:"(c, t: Ref, s: Sel) -> Ref { let o = auto(send!(c, "new")); send!(o, "setTarget:", t => ()); send!(o, "setAction:", s => ()); o } + "sliderWithValue:minValue:maxValue:target:action:"(c, v: f64, a: f64, b: f64, t: Ref, s: Sel) -> Ref { let o = send!(c, "sliderWithTarget:action:", t, s); *knob(o).range() = [a, b, v]; o }
    - "initWithFrame:"(o, r: Rect) -> Ref { view(o).frame = r; *knob(o).range() = [0.0, 1.0, 0.0]; o } - "minValue"(o) -> f64 { knob(o).range()[0] } - "setMinValue:"(o, v: f64) { knob(o).range()[0] = v; redo(o) } - "maxValue"(o) -> f64 { knob(o).range()[1] } - "setMaxValue:"(o, v: f64) { knob(o).range()[1] = v; redo(o) } - "doubleValue"(o) -> f64 { knob(o).range()[2] } - "floatValue"(o) -> f32 { knob(o).range()[2] as f32 } - "intValue"(o) -> i32 { knob(o).range()[2] as i32 } - "integerValue"(o) -> isize { knob(o).range()[2] as isize } - "objectValue"(o) -> Ref { auto(cf::made(cf::Body::Real(knob(o).range()[2], 6))) } - "stringValue"(o) -> Ref { words(&alloc::format!("{}", knob(o).range()[2])) }
    - "setDoubleValue:"(o, v: f64) { let r = knob(o).range(); r[2] = v.max(r[0]).min(r[1].max(r[0])); redo(o) } - "setFloatValue:"(o, v: f32) { send!(o, "setDoubleValue:", v as f64 => ()) } - "setIntValue:"(o, v: i32) { send!(o, "setDoubleValue:", v as f64 => ()) } - "setIntegerValue:"(o, v: isize) { send!(o, "setDoubleValue:", v as f64 => ()) } - "setObjectValue:"(o, v: Ref) { send!(o, "setDoubleValue:", found::real(v) => ()) } - "setStringValue:"(o, v: Ref) { send!(o, "setDoubleValue:", send!(v, "doubleValue" => f64) => ()) } - "isVertical"(o) -> isize { let s = view(o).frame.size; (s.h > s.w) as isize } - "setVertical:"(_o, _v: bool) {} - "altIncrementValue"(_o) -> f64 { 0.0 } - "setAltIncrementValue:"(_o, _v: f64) {} - "numberOfTickMarks"(o) -> isize { knob(o).marks() } - "setNumberOfTickMarks:"(o, n: isize) { knob(o).set_marks(n) } - "allowsTickMarkValuesOnly"(o) -> bool { knob(o).marks() > 1 } - "setAllowsTickMarkValuesOnly:"(_o, _v: bool) {} - "setTickMarkPosition:"(_o, _v: usize) {} - "setSliderType:"(_o, _v: usize) {} - "sliderType"(_o) -> usize { 0 } - "setTrackFillColor:"(_o, _c: Ref) {} - "knobThickness"(_o) -> f64 { 16.0 }
    - "intrinsicContentSize"(o) -> Size { if send!(o, "isVertical" => isize) != 0 { Size { w: 20.0, h: -1.0 } } else { Size { w: -1.0, h: 20.0 } } }
    - "mouseDown:"(o, e: Ref) { if knob(o).on_off() { return; } let c = knob(o).cell; if c != 0 && c != o { send!(c, "trackMouse:inRect:ofView:untilMouseUp:", e, bounds(o), o, true => bool); } else { drag(o, e, bounds(o), o); } }
    - "drawRect:"(o, _r: Rect) { if custom(o) { return; } let b = bounds(o); road(o, b, bar_box(o, b)); ticks(o, b); pommel(knob_box(o, b)); }
}
/// Un cursore dentro `b`: se è in piedi, quanto corre il pomello, il mezzo, e a che punto è.
unsafe fn rail(o: Ref, b: Rect) -> (bool, f64, f64, f64) {
    let r = *knob(o).range();
    let (tall, k) = (b.size.h > b.size.w, ((r[2] - r[0]) / (r[1] - r[0]).max(1e-9)).clamp(0.0, 1.0));
    let (x, y) = (b.at.x + libm::floor(b.size.w / 2.0), b.at.y + libm::floor(b.size.h / 2.0));
    if tall { (true, b.size.h - 16.0, x, k) } else { (false, b.size.w - 16.0, y, k) }
}
unsafe fn knob_box(o: Ref, b: Rect) -> Rect { let (tall, len, mid, k) = rail(o, b); if tall { rect(mid - 7.5, b.at.y + 0.5 + len * (1.0 - k), 15.0, 15.0) } else { rect(b.at.x + 0.5 + len * k, mid - 7.5, 15.0, 15.0) } }
unsafe fn bar_box(o: Ref, b: Rect) -> Rect { let (tall, _, mid, _) = rail(o, b); if tall { rect(mid - 2.0, b.at.y + 2.0, 4.0, b.size.h - 4.0) } else { rect(b.at.x + 2.0, mid - 2.0, b.size.w - 4.0, 4.0) } }
/// La strada, piena fino al pomello.
unsafe fn road(o: Ref, b: Rect, r: Rect) {
    let (tall, len, _, k) = rail(o, b);
    pill(r, 2.0, LINE, None);
    let to = if tall { let y = b.at.y + 8.0 + len * (1.0 - k); rect(r.at.x, y, r.size.w, r.top() - y) } else { rect(r.at.x, r.at.y, b.at.x + 8.0 + len * k - r.at.x, r.size.h) };
    if k > 0.0 { pill(to, 2.0, if knob(o).on_off() { PALE } else { LIGHT }, None); }
}
unsafe fn ticks(o: Ref, b: Rect) { let ((tall, len, mid, _), n) = (rail(o, b), knob(o).marks()); for i in 0..n { let d = 8.0 + len * i as f64 / (n - 1).max(1) as f64; pill(if tall { rect(mid + 5.0, b.at.y + d, 4.0, 1.0) } else { rect(b.at.x + d, mid + 5.0, 1.0, 4.0) }, 0.0, PALE, None); } }
unsafe fn pommel(r: Rect) { pill(r, r.size.h.min(r.size.w) / 2.0, CARD, Some(PALE)) }
/// Il valore sotto il puntatore.
unsafe fn slide(o: Ref, b: Rect, p: Point) {
    let (tall, len, ..) = rail(o, b);
    let k = if tall { 1.0 - (p.y - b.at.y - 8.0) / len } else { (p.x - b.at.x - 8.0) / len }.clamp(0.0, 1.0);
    let n = knob(o).marks();
    let k = if n > 1 && send!(o, "allowsTickMarkValuesOnly" => bool) { libm::round(k * (n - 1) as f64) / (n - 1) as f64 } else { k };
    let r = knob(o).range();
    r[2] = r[0] + (r[1] - r[0]) * k;
}
/// Segue il puntatore finché il bottone è giù. Una cella del programma può metterci del suo.
unsafe fn drag(o: Ref, e: Ref, b: Rect, v: Ref) {
    let cell = knobs::is_cell(*(o as *const Ref));
    let (mut e, mut last) = (e, None);
    while e != 0 {
        let p = send!(v, "convertPoint:fromView:", app::ev(e).at, 0usize => Point);
        let (was, up) = (knob(o).range()[2], app::ev(e).kind == 2);
        match last { _ if !cell => slide(o, b, p), None => { send!(o, "startTrackingAt:inView:", p, v => bool); } Some(l) => { send!(o, "continueTracking:at:inView:", l, p, v => bool); } }
        last = Some(p);
        if knob(o).range()[2] != was { redo(o); if send!(o, "isContinuous" => bool) && !up { act(o); } }
        if up { if cell { send!(o, "stopTracking:at:inView:mouseIsUp:", p, p, v, true => ()); } act(o); return; }
        e = send!(app::NSApp, "nextEventMatchingMask:untilDate:inMode:dequeue:", 0x44usize, send!(&raw const found::NSDate as Ref, "distantFuture"), words("NSEventTrackingRunLoopMode"), true);
    }
}
/// Il posto di una cella: quello dell'ultimo disegno, o tutto il comando.
unsafe fn whole(o: Ref) -> Rect { let r = view(o).frame; if r.void() && knob(o).host != 0 { bounds(knob(o).host) } else { r } }
class! { NSSliderCell: NSCell, 0;
    - "drawInteriorWithFrame:inView:"(o, r: Rect, v: Ref) { knob(o).host = v; view(o).frame = r; let b = ask!(o, "barRectFlipped:", true => Rect); send!(o, "drawBarInside:flipped:", b, true => ()); send!(o, "drawTickMarks" => ()); send!(o, "drawKnob" => ()) }
    - "trackRect"(o) -> Rect { whole(o) } - "barRectFlipped:"(o, _f: bool) -> Rect { bar_box(o, whole(o)) } - "knobRectFlipped:"(o, _f: bool) -> Rect { knob_box(o, whole(o)) } - "knobThickness"(_o) -> f64 { 15.0 } - "setKnobThickness:"(_o, _w: f64) {}
    - "drawBarInside:flipped:"(o, r: Rect, _f: bool) { road(o, whole(o), r) } - "drawTickMarks"(o) { ticks(o, whole(o)) } - "drawKnob"(o) { let k = ask!(o, "knobRectFlipped:", true => Rect); send!(o, "drawKnob:", k => ()) } - "drawKnob:"(_o, r: Rect) { pommel(r) }
    - "startTrackingAt:inView:"(o, p: Point, _v: Ref) -> bool { slide(o, whole(o), p); true } - "continueTracking:at:inView:"(o, _l: Point, p: Point, _v: Ref) -> bool { slide(o, whole(o), p); true } - "stopTracking:at:inView:mouseIsUp:"(_o, _l: Point, _p: Point, _v: Ref, _u: bool) {}
    - "trackMouse:inRect:ofView:untilMouseUp:"(o, e: Ref, r: Rect, v: Ref, _u: bool) -> bool { knob(o).host = v; view(o).frame = r; drag(o, e, r, v); true }
}
// Su e giù di un passo.
class! { NSStepper: NSControl, 2;
    - "initWithFrame:"(o, r: Rect) -> Ref { view(o).frame = r; *knob(o).range() = [0.0, 59.0, 0.0]; coll::write(o, 5, 1.0f64.to_bits() as usize); o } - "initWithCoder:"(o, c: Ref) -> Ref { let r = Reader(c); view::from(o, r); knobs::from(o, r); if let Some((i, _)) = r.peek("NSCell") { r.inside(i, || { coll::write(o, 5, r.or("NSIncrement", 1.0).to_bits() as usize); coll::write(o, 6, r.on("NSValueWraps") as usize); }); } o }
    - "minValue"(o) -> f64 { knob(o).range()[0] } - "setMinValue:"(o, v: f64) { knob(o).range()[0] = v } - "maxValue"(o) -> f64 { knob(o).range()[1] } - "setMaxValue:"(o, v: f64) { knob(o).range()[1] = v } - "increment"(o) -> f64 { f64::from_bits(field(o, 5) as u64) } - "setIncrement:"(o, v: f64) { coll::write(o, 5, v.to_bits() as usize) } - "valueWraps"(o) -> bool { field(o, 6) != 0 } - "setValueWraps:"(o, w: bool) { coll::write(o, 6, w as usize) } - "setAutorepeat:"(_o, _a: bool) {} - "doubleValue"(o) -> f64 { knob(o).range()[2] } - "floatValue"(o) -> f32 { knob(o).range()[2] as f32 } - "intValue"(o) -> i32 { knob(o).range()[2] as i32 } - "integerValue"(o) -> isize { knob(o).range()[2] as isize } - "setDoubleValue:"(o, v: f64) { knob(o).range()[2] = v } - "setFloatValue:"(o, v: f32) { knob(o).range()[2] = v as f64 } - "setIntValue:"(o, v: i32) { knob(o).range()[2] = v as f64 } - "setIntegerValue:"(o, v: isize) { knob(o).range()[2] = v as f64 } - "stringValue"(o) -> Ref { words(&alloc::format!("{}", knob(o).range()[2])) } - "objectValue"(o) -> Ref { auto(cf::made(cf::Body::Real(knob(o).range()[2], 6))) } - "setObjectValue:"(o, v: Ref) { knob(o).range()[2] = found::real(v) }
    - "intrinsicContentSize"(_o) -> Size { Size { w: 19.0, h: 28.0 } } - "mouseDown:"(o, e: Ref) { if knob(o).on_off() { return; } let up = send!(o, "convertPoint:fromView:", app::ev(e).at, 0usize => Point).y < bounds(o).size.h / 2.0; let (s, r) = (f64::from_bits(field(o, 5) as u64), knob(o).range()); let v = r[2] + if up { s } else { -s }; r[2] = if v > r[1] { if field(o, 6) != 0 { r[0] } else { r[1] } } else if v < r[0] { if field(o, 6) != 0 { r[1] } else { r[0] } } else { v }; act(o); }
    - "drawRect:"(o, _r: Rect) { let b = bounds(o); let c = if knob(o).on_off() { PALE } else { INK }; let (w, m) = (b.size.w.min(19.0), libm::floor(b.size.h / 2.0)); pill(rect(0.5, m - 11.5, w - 1.0, 23.0), 6.0, CARD, Some(LINE)); let x = w / 2.0; strokes(&[(x - 3.5, m - 3.5), (x, m - 7.0), (x + 3.5, m - 3.5)], c, 1.4); strokes(&[(x - 3.5, m + 3.5), (x, m + 7.0), (x + 3.5, m + 3.5)], c, 1.4); }
}

/// Il fondo «di vetro» dei pannelli: qui è una tinta quasi piena, scura o chiara come la chiede il programma. Campi: 4 materiale, 5 ritaglio.
unsafe extern "C" fn gone_glass(o: Ref) { objc_release(field(o, 5)) }
class! { NSVisualEffectView: NSView, 2 dies gone_glass;
    - "initWithCoder:"(o, c: Ref) -> Ref { let r = Reader(c); view::from(o, r); coll::write(o, 4, r.int("NSVisualEffectViewMaterial") as usize); o }
    - "material"(o) -> usize { field(o, 4) } - "setMaterial:"(o, m: usize) { coll::write(o, 4, m); mark(o, bounds(o)) }
    - "maskImage"(o) -> Ref { field(o, 5) } - "setMaskImage:"(o, i: Ref) { keep(o, 5, i); mark(o, bounds(o)) }
    - "blendingMode"(_o) -> usize { 0 } - "setBlendingMode:"(_o, _m: usize) {} - "state"(_o) -> usize { 1 } - "setState:"(_o, _s: usize) {} - "isEmphasized"(_o) -> bool { false } - "setEmphasized:"(_o, _y: bool) {}
    - "drawRect:"(o, _r: Rect) {
        let dark = matches!(field(o, 4), 2 | 9 | 13) || view::night(o);
        pill(bounds(o), if field(o, 5) != 0 { 8.0 } else { 0.0 }, if dark { [0.13, 0.13, 0.14, 0.92] } else { [0.96, 0.96, 0.95, 0.96] }, None)
    }
}
