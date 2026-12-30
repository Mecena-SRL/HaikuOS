//! Le finestre e le viste di AppKit, coi loro strati (`CALayer`). Una finestra ha una tela sola: chi ha qualcosa da ridisegnare lo segna, e
//! prima di dormire (`commit`) si ridisegna quella parte e la si manda allo schermo (`way.rs`).
//! Le misure: quelle della finestra partono dall'angolo in basso a sinistra del contenuto; la striscia dei menu (`menu.rs`) sta sopra.
use crate::cf::{names, string};
use crate::coll::{field, keep, listing};
use crate::found::{auto, words, Point, Rect, Size};
use crate::notes::tell;
use crate::objc::*;
use crate::paint::on;
use crate::quartz::{self, ctx, image, rect, sheet, thing, Affine, NONE, SAME};
use crate::*;
use alloc::vec::Vec;

/// La barra del titolo che un programma del Mac si aspetta sopra al contenuto: la disegna la scrivania, qui è solo una misura.
const TITLE: f64 = 28.0;
pub unsafe fn responds(o: Ref, s: Sel) -> bool { o != 0 && send!(o, "respondsToSelector:", s => bool) }
pub unsafe fn perform(o: Ref, s: Sel, a: Ref) -> Ref { core::mem::transmute::<*const (), extern "C" fn(Ref, Sel, Ref) -> Ref>(objc_msgSend as *const ())(o, s, a) }

macro_rules! passes { ($($s:literal)*) => { more! { NSResponder; $( - $s(o, e: Ref) { let n = send!(o, "nextResponder"); if n != 0 { send!(n, $s, e => ()) } } )* } } }
class! { NSResponder: NSObject, 2 dies gone_res;
    - "nextResponder"(o) -> Ref { field(o, 1) } - "setNextResponder:"(o, n: Ref) { coll::write(o, 1, n) } - "acceptsFirstResponder"(_o) -> bool { false } - "becomeFirstResponder"(_o) -> bool { true } - "resignFirstResponder"(_o) -> bool { true } - "menu"(o) -> Ref { field(o, 2) } - "setMenu:"(o, m: Ref) { keep(o, 2, m) } - "undoManager"(o) -> Ref { let n = send!(o, "nextResponder"); if n != 0 { send!(n, "undoManager") } else { 0 } } - "initWithCoder:"(o, _c: Ref) -> Ref { send!(o, "init") } - "encodeWithCoder:"(_o, _c: Ref) {}
    - "tryToPerform:with:"(o, s: Sel, a: Ref) -> bool { if responds(o, s) { perform(o, s, a); return true; } let n = send!(o, "nextResponder"); n != 0 && send!(n, "tryToPerform:with:", s, a => bool) } - "doCommandBySelector:"(o, s: Sel) { if responds(o, s) { perform(o, s, 0); } else { let n = send!(o, "nextResponder"); if n != 0 { send!(n, "doCommandBySelector:", s => ()) } } } - "performKeyEquivalent:"(_o, _e: Ref) -> bool { false } - "noResponderFor:"(_o, _s: Sel) {} - "supplementalTargetForAction:sender:"(_o, _s: Sel, _a: Ref) -> Ref { 0 } - "validRequestorForSendType:returnType:"(_o, _s: Ref, _r: Ref) -> Ref { 0 } - "shouldBeTreatedAsInkEvent:"(_o, _e: Ref) -> bool { false } - "invalidateRestorableState"(_o) {} - "wantsScrollEventsForSwipeTrackingOnAxis:"(_o, _a: isize) -> bool { false } - "touchBar"(_o) -> Ref { 0 } - "setTouchBar:"(_o, _t: Ref) {}
    - "interpretKeyEvents:"(o, l: Ref) { for e in coll::things(l) { app::interpret(o, e) } } - "insertText:"(_o, _t: Ref) {} - "accessibilitySetOverrideValue:forAttribute:"(_o, _v: Ref, _k: Ref) -> bool { false } - "accessibilityFrame"(_o) -> Rect { rect(0.0, 0.0, 0.0, 0.0) } - "setAccessibilityLabel:"(_o, _t: Ref) {} - "presentError:"(_o, _e: Ref) -> bool { false }
}
unsafe extern "C" fn gone_res(o: Ref) { objc_release(field(o, 2)) }
passes! { "mouseDown:" "rightMouseDown:" "otherMouseDown:" "mouseUp:" "rightMouseUp:" "otherMouseUp:" "mouseDragged:" "rightMouseDragged:" "otherMouseDragged:" "mouseMoved:" "mouseEntered:" "mouseExited:" "cursorUpdate:" "scrollWheel:" "keyDown:" "keyUp:" "flagsChanged:" "tabletPoint:" "tabletProximity:" "magnifyWithEvent:" "rotateWithEvent:" "swipeWithEvent:" "smartMagnifyWithEvent:" "beginGestureWithEvent:" "endGestureWithEvent:" "touchesBeganWithEvent:" "touchesMovedWithEvent:" "touchesEndedWithEvent:" "touchesCancelledWithEvent:" "pressureChangeWithEvent:" "helpRequested:" }

// Le viste.
pub struct View { pub frame: Rect, bounds: Option<Rect>, pub up: Ref, pub kids: Vec<Ref>, win: Ref, pub hidden: bool, dirty: Rect, layer: Ref, wants: bool, mask: usize, resizes: bool, areas: Vec<Ref>, posts: (bool, bool), pub tag: isize, tip: Ref, alpha: f64, policy: isize, layout: bool, id: Ref, pub free: bool, pub ties: Vec<Ref>, pub hug: [f32; 2], pub stiff: [f32; 2], pub after: Ref, gl: Ref, dark: Option<bool> }
impl View { pub fn win(&self) -> Ref { self.win } pub fn set_bounds(&mut self, b: Option<Rect>) { self.bounds = b; } pub fn mask_all(&mut self) { self.mask = 18; } }
impl Default for View { fn default() -> View { let z = rect(0.0, 0.0, 0.0, 0.0); View { frame: z, bounds: None, up: 0, kids: Vec::new(), win: 0, hidden: false, dirty: NONE, layer: 0, wants: false, mask: 0, resizes: true, areas: Vec::new(), posts: (false, false), tag: -1, tip: 0, alpha: 1.0, policy: 2, layout: false, id: 0, free: false, ties: Vec::new(), hug: [250.0; 2], stiff: [750.0; 2], after: 0, gl: 0, dark: None } } }
pub unsafe fn view<'a>(o: Ref) -> &'a mut View { state::<View>(o, 3) }
/// Se una vista è scura: lo dice lei, o la prima di quelle che la contengono, o la finestra.
pub unsafe fn night(o: Ref) -> bool { let (mut v, w) = (o, view(o).win); while v != 0 { if let Some(d) = view(v).dark { return d; } v = view(v).up; } w != 0 && win(w).dark == Some(true) }
unsafe extern "C" fn gone_view(o: Ref) { fit::orphan(o); split::free(o, None); let v = view(o); for &k in &v.kids { view(k).up = 0; objc_release(k); } for &a in &v.areas { objc_release(a); } if v.layer != 0 && layer(v.layer).del == o { layer(v.layer).del = 0; } for r in [v.layer, v.tip, v.id, v.gl] { objc_release(r); } lose::<View>(o, 3); }
pub unsafe fn flip(o: Ref) -> bool { o != 0 && send!(o, "isFlipped" => bool) }
pub unsafe fn bounds(o: Ref) -> Rect { let v = view(o); v.bounds.unwrap_or(rect(0.0, 0.0, v.frame.size.w, v.frame.size.h)) }
/// Dalle misure di una vista a quelle di chi la contiene.
unsafe fn step(o: Ref) -> Affine {
    let (v, b) = (view(o), bounds(o));
    let f = v.frame;
    let (kx, ky) = (if b.size.w > 0.0 { f.size.w / b.size.w } else { 1.0 }, if b.size.h > 0.0 { f.size.h / b.size.h } else { 1.0 });
    let same = flip(o) == (v.up != 0 && flip(v.up));
    Affine { a: kx, b: 0.0, c: 0.0, d: if same { ky } else { -ky }, x: f.at.x - b.at.x * kx, y: if same { f.at.y - b.at.y * ky } else { f.top() + b.at.y * ky } }
}
/// E a quelle della finestra.
pub unsafe fn place(o: Ref) -> Affine { let (mut m, mut v) = (step(o), view(o).up); while v != 0 { m = m.then(step(v)); v = view(v).up; } m }
unsafe fn between(o: Ref, to: Ref) -> Affine { let m = place(o); if to == 0 { m } else { m.then(place(to).back()) } }
pub unsafe fn mark(o: Ref, r: Rect) { let v = view(o); if r.void() && !r.null() { return; } v.dirty = v.dirty.all(r.both(bounds(o))); if v.win != 0 { win(v.win).needs = true; } }
/// La parte che si vede davvero.
pub unsafe fn seen(o: Ref) -> Rect { let mut r = place(o).frame(bounds(o)); let mut v = view(o).up; while v != 0 { r = r.both(place(v).frame(bounds(v))); v = view(v).up; } let r = place(o).back().frame(r); if r.null() { rect(0.0, 0.0, 0.0, 0.0) } else { r } }
pub unsafe fn veiled(o: Ref) -> bool { let mut v = o; while v != 0 { if view(v).hidden { return true; } v = view(v).up; } false }
/// Entra in una finestra, o ne esce, con tutto quello che contiene.
unsafe fn join(o: Ref, w: Ref) {
    if view(o).win == w { return; }
    send!(o, "viewWillMoveToWindow:", w => ());
    let old = core::mem::replace(&mut view(o).win, w);
    if old != 0 { let k = win(old); if k.first == o { k.first = old; } k.held.iter_mut().filter(|h| **h == o).for_each(|h| *h = 0); let a = &view(o).areas; k.inside.retain(|i| !a.contains(i)); }
    for &k in kids(o).iter() { join(k, w); }
    if w != 0 { mark(o, bounds(o)); }
    send!(o, "viewDidMoveToWindow" => ());
}
/// Viste da tenere vive mentre l'app risponde: può togliere e buttare via le altre.
pub struct Held(Vec<Ref>);
impl Held { pub unsafe fn new(v: Vec<Ref>) -> Held { for &o in &v { objc_retain(o); } Held(v) } }
impl Drop for Held { fn drop(&mut self) { for &o in &self.0 { unsafe { objc_release(o); } } } }
impl core::ops::Deref for Held { type Target = [Ref]; fn deref(&self) -> &[Ref] { &self.0 } }
pub unsafe fn kids(o: Ref) -> Held { Held::new(view(o).kids.clone()) }
unsafe fn cut(o: Ref) {
    let up = view(o).up;
    if up == 0 { return; }
    send!(up, "willRemoveSubview:", o => ());
    let w = view(o).win;
    if w != 0 { let r = place(o).frame(bounds(o)); let k = win(w); k.dirty = k.dirty.all(r); k.needs = true; }
    send!(o, "viewWillMoveToSuperview:", 0usize => ());
    view(up).kids.retain(|k| *k != o);
    view(o).up = 0;
    coll::write(o, 1, 0);
    join(o, 0);
    send!(o, "viewDidMoveToSuperview" => ());
    objc_release(o);
}
unsafe fn put(up: Ref, o: Ref, i: usize) {
    if o == 0 { return; }
    objc_retain(o);
    send!(o, "removeFromSuperview" => ());
    send!(o, "viewWillMoveToSuperview:", up => ());
    let k = &mut view(up).kids;
    k.insert(i.min(k.len()), o);
    view(o).up = up;
    coll::write(o, 1, up);
    if view(up).wants && !view(o).wants { send!(o, "setWantsLayer:", true => ()); }
    join(o, view(up).win);
    send!(o, "viewDidMoveToSuperview" => ());
    send!(up, "didAddSubview:", o => ());
    mark(o, bounds(o));
}
class! { NSView: NSResponder, 1 dies gone_view;
    - "init"(o) -> Ref { send!(o, "initWithFrame:", rect(0.0, 0.0, 0.0, 0.0)) } - "initWithFrame:"(o, r: Rect) -> Ref { view(o).frame = r; o } - "isFlipped"(_o) -> bool { false } - "isOpaque"(_o) -> bool { false } - "isRotatedFromBase"(_o) -> bool { false } - "isRotatedOrScaledFromBase"(_o) -> bool { false } - "tag"(o) -> isize { view(o).tag } - "setTag:"(o, t: isize) { view(o).tag = t } - "viewWithTag:"(o, t: isize) -> Ref { if send!(o, "tag" => isize) == t { return o; } view(o).kids.iter().map(|&k| send!(k, "viewWithTag:", t)).find(|r| *r != 0).unwrap_or(0) } - "identifier"(o) -> Ref { view(o).id } - "setIdentifier:"(o, i: Ref) { objc_storeStrong(&mut view(o).id, i) }
    - "frame"(o) -> Rect { view(o).frame } - "bounds"(o) -> Rect { bounds(o) } - "setBounds:"(o, r: Rect) { view(o).bounds = Some(r); mark(o, r); if view(o).posts.1 { tell("NSViewBoundsDidChangeNotification", o, 0); } } - "setBoundsOrigin:"(o, p: Point) { let b = bounds(o); send!(o, "setBounds:", Rect { at: p, ..b } => ()) } - "setBoundsSize:"(o, s: Size) { let b = bounds(o); send!(o, "setBounds:", Rect { size: s, ..b } => ()) } - "translateOriginToPoint:"(o, p: Point) { let b = bounds(o); send!(o, "setBoundsOrigin:", Point { x: b.at.x - p.x, y: b.at.y - p.y } => ()) } - "frameRotation"(_o) -> f64 { 0.0 } - "boundsRotation"(_o) -> f64 { 0.0 } - "setFrameRotation:"(_o, _a: f64) {}
    - "setFrame:"(o, r: Rect) { let f = view(o).frame; if f.at != r.at { send!(o, "setFrameOrigin:", r.at => ()); } if f.size != r.size { send!(o, "setFrameSize:", r.size => ()); } }
    - "setFrameOrigin:"(o, p: Point) { trail(o); view(o).frame.at = p; trail(o); if view(o).posts.0 { tell("NSViewFrameDidChangeNotification", o, 0); } }
    - "setFrameSize:"(o, s: Size) { let old = view(o).frame.size; if old == s { return; } trail(o); let b = view(o).bounds; if let Some(b) = b { view(o).bounds = Some(rect(b.at.x, b.at.y, b.size.w + s.w - old.w, b.size.h + s.h - old.h)); } view(o).frame.size = s; let l = view(o).layer; if l != 0 { layer(l).bounds.size = s; } mark(o, bounds(o)); if view(o).resizes { send!(o, "resizeSubviewsWithOldSize:", old => ()); } view(o).layout = true; pages::grown(o); if view(o).posts.0 { tell("NSViewFrameDidChangeNotification", o, 0); } }
    - "resizeSubviewsWithOldSize:"(o, s: Size) { for &k in kids(o).iter() { send!(k, "resizeWithOldSuperviewSize:", s => ()) } }
    // Che cosa cresce: bit 1 la larghezza, 4 l'altezza, 0 e 2, 3 e 5 i bordi.
    - "resizeWithOldSuperviewSize:"(o, s: Size) { let v = view(o); let (f, n) = (v.frame, view(v.up).frame.size); let share = |m: usize, by: f64, a: f64, l: f64| { let c = (m & 7).count_ones() as f64; if c == 0.0 { (a, l) } else { (a + if m & 1 != 0 { by / c } else { 0.0 }, l + if m & 2 != 0 { by / c } else { 0.0 }) } }; let (x, w) = share(v.mask, n.w - s.w, f.at.x, f.size.w); let (y, h) = share(v.mask >> 3, n.h - s.h, f.at.y, f.size.h); let r = rect(x, y, w.max(0.0), h.max(0.0)); if r != f { send!(o, "setFrame:", r => ()) } }
    - "autoresizingMask"(o) -> usize { view(o).mask } - "setAutoresizingMask:"(o, m: usize) { view(o).mask = m } - "autoresizesSubviews"(o) -> bool { view(o).resizes } - "setAutoresizesSubviews:"(o, r: bool) { view(o).resizes = r } - "intrinsicContentSize"(_o) -> Size { Size { w: -1.0, h: -1.0 } }
    - "superview"(o) -> Ref { view(o).up } - "window"(o) -> Ref { view(o).win } - "subviews"(o) -> Ref { listing(view(o).kids.iter().copied()) } - "setSubviews:"(o, l: Ref) { let n = coll::things(l); for &k in kids(o).iter() { if !n.contains(&k) { send!(k, "removeFromSuperview" => ()) } } for k in n { if view(k).up != o { send!(o, "addSubview:", k => ()) } } } - "isDescendantOf:"(o, u: Ref) -> bool { let mut v = o; while v != 0 { if v == u { return true; } v = view(v).up; } false } - "ancestorSharedWithView:"(o, b: Ref) -> Ref { let mut v = o; while v != 0 { if send!(b, "isDescendantOf:", v => bool) { return v; } v = view(v).up; } 0 } - "opaqueAncestor"(o) -> Ref { o }
    - "addSubview:"(o, k: Ref) { put(o, k, usize::MAX) } - "addSubview:positioned:relativeTo:"(o, k: Ref, how: isize, by: Ref) { if k != 0 && view(k).up == o { let v = &mut view(o).kids; v.retain(|x| *x != k); let i = v.iter().position(|x| *x == by); let i = match (how, i) { (1, Some(i)) => i + 1, (1, None) => v.len(), (_, Some(i)) => i, _ => 0 }; v.insert(i, k); mark(k, bounds(k)); return; } let i = view(o).kids.iter().position(|x| *x == by); put(o, k, match (how, i) { (1, Some(i)) => i + 1, (1, None) => usize::MAX, (_, Some(i)) => i, _ => 0 }) } - "replaceSubview:with:"(o, a: Ref, b: Ref) { let i = view(o).kids.iter().position(|x| *x == a).unwrap_or(usize::MAX); send!(a, "removeFromSuperview" => ()); put(o, b, i) } - "removeFromSuperview"(o) { cut(o) } - "removeFromSuperviewWithoutNeedingDisplay"(o) { send!(o, "removeFromSuperview" => ()) } - "sortSubviewsUsingFunction:context:"(_o, _f: usize, _c: usize) {}
    - "viewWillMoveToWindow:"(_o, _w: Ref) {} - "viewDidMoveToWindow"(_o) {} - "viewWillMoveToSuperview:"(_o, _w: Ref) {} - "viewDidMoveToSuperview"(_o) {} - "didAddSubview:"(_o, _w: Ref) {} - "willRemoveSubview:"(_o, _w: Ref) {} - "viewDidHide"(_o) {} - "viewDidUnhide"(_o) {} - "viewWillStartLiveResize"(_o) {} - "viewDidEndLiveResize"(_o) {} - "inLiveResize"(_o) -> bool { false } - "viewDidChangeBackingProperties"(_o) {} - "viewDidChangeEffectiveAppearance"(_o) {} - "prepareForReuse"(_o) {}
    - "isHidden"(o) -> bool { view(o).hidden } - "isHiddenOrHasHiddenAncestor"(o) -> bool { veiled(o) } - "setHidden:"(o, h: bool) { if view(o).hidden == h { return; } if h { trail(o); } view(o).hidden = h; if !h { mark(o, bounds(o)); } if h { send!(o, "viewDidHide" => ()) } else { send!(o, "viewDidUnhide" => ()) } } - "alphaValue"(o) -> f64 { view(o).alpha } - "setAlphaValue:"(o, a: f64) { view(o).alpha = a; mark(o, bounds(o)) }
    - "setNeedsDisplay:"(o, n: bool) { if n { mark(o, bounds(o)) } else { view(o).dirty = NONE } } - "setNeedsDisplay"(o) { mark(o, bounds(o)) } - "setNeedsDisplayInRect:"(o, r: Rect) { mark(o, r) } - "needsDisplay"(o) -> bool { !view(o).dirty.null() } - "display"(o) { mark(o, bounds(o)); commit_one(view(o).win) } - "displayIfNeeded"(o) { commit_one(view(o).win) } - "displayRect:"(o, r: Rect) { mark(o, r); commit_one(view(o).win) } - "displayIfNeededIgnoringOpacity"(o) { commit_one(view(o).win) } - "displayRectIgnoringOpacity:"(o, r: Rect) { mark(o, r); commit_one(view(o).win) } - "displayRectIgnoringOpacity:inContext:"(o, r: Rect, g: Ref) { on(send!(g, "CGContext"), flip(o), || send!(o, "drawRect:", r => ())) } - "canDraw"(o) -> bool { view(o).win != 0 && !veiled(o) } - "drawRect:"(_o, _r: Rect) {} - "wantsDefaultClipping"(_o) -> bool { true } - "setCanDrawConcurrently:"(_o, _c: bool) {} - "bitmapImageRepForCachingDisplayInRect:"(_o, _r: Rect) -> Ref { 0 }
    - "getRectsBeingDrawn:count:"(o, p: *mut *const Rect, n: *mut isize) { static mut ONE: Rect = NONE; ONE = drawn(o); if !p.is_null() { *p = &raw const ONE; } if !n.is_null() { *n = 1; } } - "needsToDrawRect:"(o, r: Rect) -> bool { !drawn(o).both(r).void() } - "visibleRect"(o) -> Rect { seen(o) } - "centerScanRect:"(_o, r: Rect) -> Rect { r.whole() } - "backingAlignedRect:options:"(_o, r: Rect, _p: usize) -> Rect { r.whole() } - "adjustScroll:"(_o, r: Rect) -> Rect { r } - "scrollRect:by:"(o, _r: Rect, _b: Size) { mark(o, bounds(o)) } - "translateRectsNeedingDisplayInRect:by:"(_o, _r: Rect, _b: Size) {}
    - "lockFocus"(o) { focus(o); } - "lockFocusIfCanDraw"(o) -> bool { view(o).win != 0 && !veiled(o) && focus(o) } - "unlockFocus"(_o) { unfocus() } + "focusView"(_c) -> Ref { (*&raw const FOCUS).last().map_or(0, |f| f.0) } - "gState"(_o) -> isize { 0 }
    - "convertPoint:toView:"(o, p: Point, t: Ref) -> Point { between(o, t).of(p) } - "convertPoint:fromView:"(o, p: Point, t: Ref) -> Point { between(o, t).back().of(p) } - "convertRect:toView:"(o, r: Rect, t: Ref) -> Rect { between(o, t).frame(r) } - "convertRect:fromView:"(o, r: Rect, t: Ref) -> Rect { between(o, t).back().frame(r) } - "convertSize:toView:"(o, s: Size, t: Ref) -> Size { let m = between(o, t); Size { w: s.w * m.a.abs(), h: s.h * m.d.abs() } } - "convertSize:fromView:"(o, s: Size, t: Ref) -> Size { let m = between(o, t).back(); Size { w: s.w * m.a.abs(), h: s.h * m.d.abs() } }
    - "convertPointToBacking:"(_o, p: Point) -> Point { p } - "convertPointFromBacking:"(_o, p: Point) -> Point { p } - "convertSizeToBacking:"(_o, p: Size) -> Size { p } - "convertSizeFromBacking:"(_o, p: Size) -> Size { p } - "convertRectToBacking:"(_o, p: Rect) -> Rect { p } - "convertRectFromBacking:"(_o, p: Rect) -> Rect { p } - "convertRectToLayer:"(_o, p: Rect) -> Rect { p } - "convertPointToLayer:"(_o, p: Point) -> Point { p } - "convertSizeToBase:"(_o, p: Size) -> Size { p } - "convertPointToBase:"(o, p: Point) -> Point { place(o).of(p) } - "convertPointFromBase:"(o, p: Point) -> Point { place(o).back().of(p) }
    - "hitTest:"(o, p: Point) -> Ref { if view(o).hidden { return 0; } let q = step(o).back().of(p); if !bounds(o).has(q) { return 0; } for &k in kids(o).iter().rev() { let h = send!(k, "hitTest:", q); if h != 0 { return h; } } o } - "mouse:inRect:"(_o, p: Point, r: Rect) -> bool { r.has(p) } - "acceptsFirstMouse:"(_o, _e: Ref) -> bool { false } - "needsPanelToBecomeKey"(_o) -> bool { false } - "mouseDownCanMoveWindow"(_o) -> bool { false } - "shouldDelayWindowOrderingForEvent:"(_o, _e: Ref) -> bool { false } - "canBecomeKeyView"(o) -> bool { send!(o, "acceptsFirstResponder" => bool) } - "nextKeyView"(o) -> Ref { view(o).after } - "previousKeyView"(_o) -> Ref { 0 } - "setNextKeyView:"(o, v: Ref) { view(o).after = v } - "nextValidKeyView"(o) -> Ref { beside(o, true) } - "previousValidKeyView"(o) -> Ref { beside(o, false) } - "menuForEvent:"(o, _e: Ref) -> Ref { send!(o, "menu") } - "performKeyEquivalent:"(o, e: Ref) -> bool { view(o).kids.clone().into_iter().any(|k| send!(k, "performKeyEquivalent:", e => bool)) } - "performMnemonic:"(_o, _t: Ref) -> bool { false }
    - "rightMouseDown:"(o, e: Ref) { let m = send!(o, "menuForEvent:", e); if m != 0 { send!(&raw const menu::NSMenu as Ref, "popUpContextMenu:withEvent:forView:", m, e, o => ()) } else { let n = send!(o, "nextResponder"); if n != 0 { send!(n, "rightMouseDown:", e => ()) } } }
    - "addTrackingArea:"(o, a: Ref) { if a != 0 { view(o).areas.push(objc_retain(a)) } } - "removeTrackingArea:"(o, a: Ref) { if let Some(i) = view(o).areas.iter().position(|x| *x == a) { view(o).areas.remove(i); if view(o).win != 0 { win(view(o).win).inside.retain(|x| *x != a); } objc_release(a); } } - "trackingAreas"(o) -> Ref { listing(view(o).areas.iter().copied()) } - "updateTrackingAreas"(_o) {} - "addTrackingRect:owner:userData:assumeInside:"(o, r: Rect, w: Ref, d: usize, _i: bool) -> isize { let a = send!(send!(&raw const NSTrackingArea as Ref, "alloc"), "initWithRect:options:owner:userInfo:", r, 0x81usize, w, 0usize); coll::write(a, 9, d); view(o).areas.push(a); a as isize } - "removeTrackingRect:"(o, t: isize) { send!(o, "removeTrackingArea:", t as Ref => ()) } - "addCursorRect:cursor:"(o, r: Rect, c: Ref) { let a = send!(send!(&raw const NSTrackingArea as Ref, "alloc"), "initWithRect:options:owner:userInfo:", r, 0x84usize, c, 0usize); view(o).areas.push(a) } - "removeCursorRect:cursor:"(o, _r: Rect, _c: Ref) { send!(o, "discardCursorRects" => ()) } - "resetCursorRects"(_o) {} - "discardCursorRects"(o) { for a in view(o).areas.clone() { if is_kind(field(a, 6), &paint::NSCursor.class) { send!(o, "removeTrackingArea:", a => ()) } } }
    - "registerForDraggedTypes:"(_o, _t: Ref) {} - "unregisterDraggedTypes"(_o) {} - "registeredDraggedTypes"(_o) -> Ref { listing([]) } - "toolTip"(o) -> Ref { view(o).tip } - "setToolTip:"(o, t: Ref) { objc_storeStrong(&mut view(o).tip, t) } - "addToolTipRect:owner:userData:"(_o, _r: Rect, _w: Ref, _d: usize) -> isize { 1 } - "removeAllToolTips"(_o) {} - "removeToolTip:"(_o, _t: isize) {} - "setPostsFrameChangedNotifications:"(o, p: bool) { view(o).posts.0 = p } - "postsFrameChangedNotifications"(o) -> bool { view(o).posts.0 } - "setPostsBoundsChangedNotifications:"(o, p: bool) { view(o).posts.1 = p } - "focusRingType"(_o) -> usize { 0 } - "setFocusRingType:"(_o, _k: usize) {} - "setKeyboardFocusRingNeedsDisplayInRect:"(_o, _r: Rect) {} - "noteFocusRingMaskChanged"(_o) {}
    - "wantsLayer"(o) -> bool { view(o).wants } - "setWantsLayer:"(o, w: bool) { let had = view(o).wants; view(o).wants = w; if w && !had && view(o).layer == 0 { let l = send!(o, "makeBackingLayer"); send!(o, "setLayer:", l => ()); for &k in kids(o).iter() { send!(k, "setWantsLayer:", true => ()) } } else if !w && had { send!(o, "setLayer:", 0usize => ()) } } - "makeBackingLayer"(_o) -> Ref { auto(send!(&raw const CALayer as Ref, "new")) } - "layer"(o) -> Ref { view(o).layer } - "setLayer:"(o, l: Ref) { objc_storeStrong(&mut view(o).layer, l); if l != 0 { let k = layer(l); k.del = o; k.host = o; k.bounds = rect(0.0, 0.0, view(o).frame.size.w, view(o).frame.size.h); } mark(o, bounds(o)) } - "wantsUpdateLayer"(_o) -> bool { false } - "updateLayer"(_o) {} - "layerContentsRedrawPolicy"(o) -> isize { view(o).policy } - "setLayerContentsRedrawPolicy:"(o, p: isize) { view(o).policy = p } - "layerContentsPlacement"(_o) -> isize { 11 } - "setLayerContentsPlacement:"(_o, _p: isize) {} - "canDrawSubviewsIntoLayer"(_o) -> bool { false } - "setLayerUsesCoreImageFilters:"(_o, _u: bool) {} - "wantsBestResolutionOpenGLSurface"(_o) -> bool { false } - "setWantsBestResolutionOpenGLSurface:"(_o, _w: bool) {} - "actionForLayer:forKey:"(_o, _l: Ref, _k: Ref) -> Ref { 0 }
    - "initWithCoder:"(o, c: Ref) -> Ref { from(o, nib::Reader(c)); o } - "layout"(o) { view(o).layout = false } - "needsLayout"(o) -> bool { view(o).layout } - "setNeedsLayout:"(o, n: bool) { view(o).layout = n; if n && view(o).win != 0 { win(view(o).win).needs = true; } } - "layoutSubtreeIfNeeded"(o) { let w = view(o).win; if w != 0 && win(w).loose { fit::settle(w); } arrange(o) } - "setWantsRestingTouches:"(_o, _w: bool) {} - "setAcceptsTouchEvents:"(_o, _w: bool) {} - "acceptsTouchEvents"(_o) -> bool { false } - "allowedTouchTypes"(_o) -> usize { 0 } - "setAllowedTouchTypes:"(_o, _t: usize) {} - "addGestureRecognizer:"(_o, _g: Ref) {} - "gestureRecognizers"(_o) -> Ref { listing([]) } - "inputContext"(o) -> Ref { app::input(o) } - "effectiveAppearance"(o) -> Ref { app::look(night(o)) } - "appearance"(o) -> Ref { view(o).dark.map_or(0, |d| app::look(d)) } - "setAppearance:"(o, a: Ref) { view(o).dark = app::dim(a); mark(o, bounds(o)) } - "allowsVibrancy"(_o) -> bool { false } - "userInterfaceLayoutDirection"(_o) -> isize { 0 } - "safeAreaInsets"(_o) -> [f64; 4] { [0.0; 4] } - "isInFullScreenMode"(_o) -> bool { false } - "clipsToBounds"(_o) -> bool { true } - "setClipsToBounds:"(_o, _c: bool) {}
    - "beginDraggingSessionWithItems:event:source:"(_o, _i: Ref, _e: Ref, _s: Ref) -> Ref { 0 } - "dragImage:at:offset:event:pasteboard:source:slideBack:"(_o, _i: Ref, _p: Point, _s: Size, _e: Ref, _b: Ref, _w: Ref, _k: bool) {} - "dataWithPDFInsideRect:"(_o, _r: Rect) -> Ref { 0 } - "accessibilityIsIgnored"(_o) -> bool { true }
}
/// Il rettangolo di una vista in un `.nib`.
pub unsafe fn framed(r: nib::Reader) -> Rect { match r.nums("NSFrame") { Some([x, y, w, h]) => rect(x, y, w, h), None => { let [w, h] = r.nums("NSFrameSize").unwrap_or_default(); rect(0.0, 0.0, w, h) } } }
/// Quello che una vista dice di sé nei `.nib`, con quelle che contiene.
pub unsafe fn from(o: Ref, r: nib::Reader) {
    let f = r.int("NSvFlags") as u32;
    let v = view(o);
    (v.frame, v.mask, v.resizes, v.hidden) = (framed(r), (f & 63) as usize, f & 0x100 != 0, f & 0x8000_0000 != 0);
    for (k, s) in [("NSReuseIdentifierKey", 0), ("NSUserInterfaceItemIdentifier", 0), ("NSToolTip", 1)] { if r.has(k) { let t = r.get(k); if t != 0 { objc_storeStrong(if s == 0 { &mut view(o).id } else { &mut view(o).tip }, t); } } }
    for k in r.list("NSSubviews") { if is_kind(k, &NSView.class) && k != o { send!(o, "addSubview:", k => ()); } }
    // Una figura che coprirebbe per intero i comandi scritti prima di lei è il loro sfondo: va dietro (la barra di VLC).
    let v = view(o);
    if let Some(i) = v.kids.iter().position(|&k| is_kind(k, &pages::NSImageView.class) && !view(k).hidden) {
        let f = view(v.kids[i]).frame;
        if i > 0 && v.kids[..i].iter().all(|&k| { let b = view(k).frame; b.at.x >= f.at.x && b.at.y >= f.at.y && b.right() <= f.right() && b.top() <= f.top() }) { v.kids[..=i].rotate_right(1); }
    }
    if r.has("NSViewIsLayerTreeHost") && r.on("NSWantsLayer") { send!(o, "setWantsLayer:", true => ()); }
    fit::from(o, r);
}
/// La vista che prende i tasti dopo `o` (o prima), girando: quella detta dal programma, se no la prossima nell'ordine in cui si leggono.
pub unsafe fn beside(o: Ref, ahead: bool) -> Ref {
    let w = view(o).win;
    if w == 0 { return 0; }
    let ok = |v: Ref| !veiled(v) && view(v).win == w && send!(v, "canBecomeKeyView" => bool);
    if ahead { let mut n = view(o).after; for _ in 0..200 { if n == 0 || n == o { break; } if ok(n) { return n; } n = view(n).after; } }
    unsafe fn all(o: Ref, v: &mut Vec<Ref>) { if view(o).hidden { return; } v.push(o); for &k in &view(o).kids { all(k, v); } }
    let mut v = Vec::new();
    all(win(w).content, &mut v);
    v.retain(|&k| k == o || ok(k));
    let at = |o: Ref| { let r = place(o).frame(bounds(o)); (-(r.top() / 12.0) as i64, r.at.x as i64) };
    v.sort_by_key(|&k| at(k));
    let i = v.iter().position(|&k| k == o).unwrap_or(0);
    if v.is_empty() { 0 } else { v[(i + if ahead { 1 } else { v.len() - 1 }) % v.len()] }
}
/// Quello che lascia scoperto, o copre.
unsafe fn trail(o: Ref) { let v = view(o); if v.win != 0 && !v.hidden { let r = place(o).frame(bounds(o)); let w = win(v.win); w.dirty = w.dirty.all(r); w.needs = true; } }
unsafe fn arrange(o: Ref) { if view(o).layout { view(o).layout = false; send!(o, "layout" => ()); } for &k in kids(o).iter() { arrange(k); } }
/// La parte che si sta disegnando, per chi la chiede dentro `drawRect:`.
static mut DRAWN: (Ref, Rect) = (0, NONE);
unsafe fn drawn(o: Ref) -> Rect { if DRAWN.0 == o { DRAWN.1 } else { bounds(o) } }
/// Chi disegna fuori dal suo turno: la vista, e la tela che c'era prima.
static mut FOCUS: Vec<(Ref, Ref)> = Vec::new();
unsafe fn focus(o: Ref) -> bool {
    let c = canvas(view(o).win);
    let Some(k) = ctx(c) else { return false };
    k.save();
    k.turn(place(o));
    k.clip_rect(seen(o));
    let g = &raw const paint::NSGraphicsContext as Ref;
    (*&raw mut FOCUS).push((o, objc_retain(send!(g, "currentContext"))));
    send!(g, "setCurrentContext:", send!(g, "graphicsContextWithCGContext:flipped:", c, flip(o)) => ());
    true
}
unsafe fn unfocus() { let Some((o, was)) = (*&raw mut FOCUS).pop() else { return }; let w = view(o).win; send!(&raw const paint::NSGraphicsContext as Ref, "setCurrentContext:", was => ()); objc_release(was); if w == 0 { return; } if let Some(k) = ctx(win(w).canvas) { k.back(); } let r = place(o).frame(bounds(o)); let w = win(w); w.damage = w.damage.all(r); w.needs = true; }

// Una zona che vuole sapere del puntatore: rettangolo, che cosa vuole (bit 0 entrare e uscire, 1 muoversi, 2 la forma; 0x200 tutta la vista), chi avvisare, un dato.
class! { NSTrackingArea: NSObject, 9 dies gone_area; - "initWithRect:options:owner:userInfo:"(o, r: Rect, k: usize, w: Ref, i: Ref) -> Ref { *((o + 8) as *mut Rect) = r; coll::write(o, 5, k); coll::write(o, 6, w); keep(o, 7, i); o } - "rect"(o) -> Rect { *((o + 8) as *const Rect) } - "options"(o) -> usize { field(o, 5) } - "owner"(o) -> Ref { field(o, 6) } - "userInfo"(o) -> Ref { field(o, 7) } }
unsafe extern "C" fn gone_area(o: Ref) { objc_release(field(o, 7)) }
/// Il puntatore è in `p`: chi entra, chi esce, chi segue.
pub unsafe fn track(w: Ref, p: Option<Point>, e: Ref) {
    unsafe fn gather(o: Ref, p: Point, v: &mut Vec<(Ref, Ref)>) { if view(o).hidden { return; } let q = place(o).back().of(p); for &a in &view(o).areas { if if field(a, 5) & 0x200 != 0 { seen(o).has(q) } else { ask!(a, "rect" => Rect).has(q) } { v.push((a, o)); } } for &k in &view(o).kids { gather(k, p, v); } }
    let mut now = Vec::new();
    let c = win(w).content;
    if let (Some(p), true) = (p, c != 0) { gather(c, p, &mut now); let w = win(w); if w.belt != 0 && w.band > 0.0 { gather(w.belt, p, &mut now); } }
    let was = core::mem::replace(&mut win(w).inside, now.iter().map(|a| a.0).collect());
    for a in was.iter().filter(|a| !now.iter().any(|n| n.0 == **a)) { let (k, o) = (field(*a, 5), field(*a, 6)); if k & 1 != 0 && o != 0 { send!(o, "mouseExited:", app::over(e, 9, *a) => ()) } }
    for (a, _) in &now {
        let (k, o, new) = (field(*a, 5), field(*a, 6), !was.contains(a));
        if o == 0 { continue; }
        if new && k & 1 != 0 { send!(o, "mouseEntered:", app::over(e, 8, *a) => ()) }
        if new && k & 4 != 0 { if is_kind(o, &paint::NSCursor.class) { send!(o, "set" => ()) } else { send!(o, "cursorUpdate:", app::over(e, 17, *a) => ()) } }
        if k & 2 != 0 { send!(o, "mouseMoved:", e => ()) }
    }
}

// Gli strati.
pub struct Layer { bounds: Rect, at: Point, anchor: Point, contents: Ref, part: Rect, scale: f64, del: Ref, host: Ref, up: Ref, kids: Vec<Ref>, hidden: bool, alpha: f32, back: Ref, needs: bool, opaque: bool, radius: f64, edge: (f64, Ref), name: Ref, gravity: Ref, path: Ref, fill: Ref, line: (Ref, f64) }
impl Default for Layer { fn default() -> Layer { Layer { bounds: rect(0.0, 0.0, 0.0, 0.0), at: Point { x: 0.0, y: 0.0 }, anchor: Point { x: 0.5, y: 0.5 }, contents: 0, part: rect(0.0, 0.0, 1.0, 1.0), scale: 1.0, del: 0, host: 0, up: 0, kids: Vec::new(), hidden: false, alpha: 1.0, back: 0, needs: false, opaque: false, radius: 0.0, edge: (0.0, 0), name: 0, gravity: 0, path: 0, fill: 0, line: (0, 1.0) } } }
impl Drop for Layer { fn drop(&mut self) { unsafe { for &k in &self.kids { layer(k).up = 0; objc_release(k); } for r in [self.contents, self.back, self.edge.1, self.name, self.gravity, self.path, self.fill, self.line.0] { objc_release(r); } } } }
pub unsafe fn layer<'a>(o: Ref) -> &'a mut Layer { state::<Layer>(o, 1) }
unsafe extern "C" fn gone_layer(o: Ref) { hold(layer(o).contents, -1); lose::<Layer>(o, 1) }
unsafe fn owner(mut o: Ref) -> Ref { while layer(o).host == 0 && layer(o).up != 0 { o = layer(o).up; } layer(o).host }
/// Uno strato è cambiato: si ricompone la vista dove sta, senza chiederle di ridisegnarsi.
/// La superficie mostrata da un livello è occupata: chi disegna ne prende un'altra.
unsafe fn hold(c: Ref, n: i32) { if let Some(s) = surface(c) { s.used += n; } }
unsafe fn stir(o: Ref) { let v = owner(o); if v != 0 { trail(v); } }
unsafe fn slot(o: Ref) -> Rect { let l = layer(o); rect(l.at.x - l.bounds.size.w * l.anchor.x, l.at.y - l.bounds.size.h * l.anchor.y, l.bounds.size.w, l.bounds.size.h) }
names! { kCAGravityCenter "center"; kCAGravityResize "resize"; kCAGravityResizeAspect "resizeAspect"; kCAGravityResizeAspectFill "resizeAspectFill"; kCAGravityTopLeft "topLeft"; kCAGravityTopRight "topRight"; kCAGravityBottomLeft "bottomLeft"; kCAGravityBottomRight "bottomRight"; kCAGravityTop "top"; kCAGravityBottom "bottom"; kCAGravityLeft "left"; kCAGravityRight "right"; }
class! { CALayer: NSObject, 1 dies gone_layer;
    + "layer"(c) -> Ref { auto(send!(c, "new")) } + "defaultActionForKey:"(_c, _k: Ref) -> Ref { 0 } + "needsDisplayForKey:"(_c, _k: Ref) -> bool { false } - "init"(o) -> Ref { layer(o); o } - "initWithLayer:"(o, _l: Ref) -> Ref { o } - "presentationLayer"(o) -> Ref { o } - "modelLayer"(o) -> Ref { o }
    - "contents"(o) -> Ref { layer(o).contents } - "setContents:"(o, c: Ref) { hold(layer(o).contents, -1); hold(c, 1); objc_storeStrong(&mut layer(o).contents, c); stir(o) } - "contentsScale"(o) -> f64 { layer(o).scale } - "setContentsScale:"(o, s: f64) { layer(o).scale = s } - "contentsRect"(o) -> Rect { layer(o).part } - "setContentsRect:"(o, r: Rect) { layer(o).part = r; stir(o) } - "contentsGravity"(o) -> Ref { let g = layer(o).gravity; if g == 0 { kCAGravityResize as *const _ as Ref } else { g } } - "setContentsGravity:"(o, g: Ref) { objc_storeStrong(&mut layer(o).gravity, g) } - "contentsCenter"(_o) -> Rect { rect(0.0, 0.0, 1.0, 1.0) } - "setContentsCenter:"(_o, _r: Rect) {} - "setContentsChanged"(o) { stir(o) } - "contentsFormat"(_o) -> Ref { words("RGBA8") } - "setContentsFormat:"(_o, _f: Ref) {}
    - "bounds"(o) -> Rect { layer(o).bounds } - "setBounds:"(o, r: Rect) { layer(o).bounds = r; stir(o) } - "frame"(o) -> Rect { slot(o) } - "setFrame:"(o, r: Rect) { let l = layer(o); l.bounds.size = r.size; l.at = Point { x: r.at.x + r.size.w * l.anchor.x, y: r.at.y + r.size.h * l.anchor.y }; stir(o) } - "position"(o) -> Point { layer(o).at } - "setPosition:"(o, p: Point) { layer(o).at = p; stir(o) } - "anchorPoint"(o) -> Point { layer(o).anchor } - "setAnchorPoint:"(o, p: Point) { layer(o).anchor = p; stir(o) } - "zPosition"(_o) -> f64 { 0.0 } - "setZPosition:"(_o, _z: f64) {} - "setTransform:"(_o, _t: [f64; 16]) {} - "setSublayerTransform:"(_o, _t: [f64; 16]) {} - "setAffineTransform:"(_o, _t: Affine) {} - "affineTransform"(_o) -> Affine { SAME } - "isGeometryFlipped"(_o) -> bool { false } - "setGeometryFlipped:"(_o, _f: bool) {} - "contentsAreFlipped"(o) -> bool { flip(layer(o).host) } - "preferredFrameSize"(o) -> Size { layer(o).bounds.size }
    - "delegate"(o) -> Ref { layer(o).del } - "setDelegate:"(o, d: Ref) { layer(o).del = d } - "superlayer"(o) -> Ref { layer(o).up } - "sublayers"(o) -> Ref { let k = &layer(o).kids; if k.is_empty() { 0 } else { listing(k.iter().copied()) } } - "setSublayers:"(o, l: Ref) { for k in layer(o).kids.clone() { send!(k, "removeFromSuperlayer" => ()) } for k in coll::things(l) { send!(o, "addSublayer:", k => ()) } } - "addSublayer:"(o, k: Ref) { send!(o, "insertSublayer:atIndex:", k, u32::MAX => ()) } - "insertSublayer:atIndex:"(o, k: Ref, i: u32) { if k == 0 { return; } objc_retain(k); send!(k, "removeFromSuperlayer" => ()); let v = &mut layer(o).kids; v.insert((i as usize).min(v.len()), k); layer(k).up = o; stir(o) } - "insertSublayer:below:"(o, k: Ref, b: Ref) { let i = layer(o).kids.iter().position(|x| *x == b).unwrap_or(0); send!(o, "insertSublayer:atIndex:", k, i as u32 => ()) } - "insertSublayer:above:"(o, k: Ref, b: Ref) { let i = layer(o).kids.iter().position(|x| *x == b).map_or(usize::MAX, |i| i + 1); send!(o, "insertSublayer:atIndex:", k, i as u32 => ()) } - "removeFromSuperlayer"(o) { let u = layer(o).up; if u != 0 { stir(o); layer(u).kids.retain(|k| *k != o); layer(o).up = 0; objc_release(o); } } - "replaceSublayer:with:"(o, a: Ref, b: Ref) { send!(o, "insertSublayer:above:", b, a => ()); send!(a, "removeFromSuperlayer" => ()) }
    - "isHidden"(o) -> bool { layer(o).hidden } - "setHidden:"(o, h: bool) { layer(o).hidden = h; stir(o) } - "opacity"(o) -> f32 { layer(o).alpha } - "setOpacity:"(o, a: f32) { layer(o).alpha = a; stir(o) } - "isOpaque"(o) -> bool { layer(o).opaque } - "setOpaque:"(o, a: bool) { layer(o).opaque = a } - "backgroundColor"(o) -> Ref { layer(o).back } - "setBackgroundColor:"(o, c: Ref) { objc_storeStrong(&mut layer(o).back, c); stir(o) } - "cornerRadius"(o) -> f64 { layer(o).radius } - "setCornerRadius:"(o, r: f64) { layer(o).radius = r; stir(o) } - "borderWidth"(o) -> f64 { layer(o).edge.0 } - "setBorderWidth:"(o, w: f64) { layer(o).edge.0 = w; stir(o) } - "borderColor"(o) -> Ref { layer(o).edge.1 } - "setBorderColor:"(o, c: Ref) { objc_storeStrong(&mut layer(o).edge.1, c); stir(o) } - "name"(o) -> Ref { layer(o).name } - "setName:"(o, n: Ref) { objc_storeStrong(&mut layer(o).name, n) } - "masksToBounds"(_o) -> bool { true } - "setMasksToBounds:"(_o, _m: bool) {} - "mask"(_o) -> Ref { 0 } - "setMask:"(_o, _m: Ref) {} - "setShadowOpacity:"(_o, _a: f32) {} - "setShadowRadius:"(_o, _a: f64) {} - "setShadowOffset:"(_o, _a: Size) {} - "setShadowColor:"(_o, _a: Ref) {} - "setShadowPath:"(_o, _a: Ref) {} - "setMagnificationFilter:"(_o, _f: Ref) {} - "setMinificationFilter:"(_o, _f: Ref) {} - "setEdgeAntialiasingMask:"(_o, _m: u32) {} - "setAllowsEdgeAntialiasing:"(_o, _m: bool) {} - "setAutoresizingMask:"(_o, _m: u32) {} - "setNeedsDisplayOnBoundsChange:"(_o, _m: bool) {} - "setShouldRasterize:"(_o, _m: bool) {} - "setRasterizationScale:"(_o, _s: f64) {} - "setDrawsAsynchronously:"(_o, _d: bool) {} - "setMaskedCorners:"(_o, _c: usize) {} - "setFilters:"(_o, _f: Ref) {} - "setBackgroundFilters:"(_o, _f: Ref) {} - "setCompositingFilter:"(_o, _f: Ref) {}
    - "setNeedsDisplay"(o) { layer(o).needs = true; let v = owner(o); if v != 0 { if layer(o).host != 0 { mark(v, bounds(v)) } else { trail(v) } } } - "setNeedsDisplayInRect:"(o, _r: Rect) { send!(o, "setNeedsDisplay" => ()) } - "needsDisplay"(o) -> bool { layer(o).needs } - "displayIfNeeded"(o) { if layer(o).needs { send!(o, "display" => ()) } } - "display"(o) { layer(o).needs = false; let d = layer(o).del; if responds(d, sel!("displayLayer:")) { send!(d, "displayLayer:", o => ()); return; } let s = layer(o).bounds.size; if s.w < 1.0 || s.h < 1.0 { return; } let c = sheet(core::ptr::null_mut(), libm::ceil(s.w * layer(o).scale) as usize, libm::ceil(s.h * layer(o).scale) as usize); let k = layer(o).scale; quartz::CGContextScaleCTM(c, k, k); send!(o, "drawInContext:", c => ()); let g = quartz::CGBitmapContextCreateImage(c); send!(o, "setContents:", g => ()); objc_release(g); objc_release(c); } - "drawInContext:"(o, c: Ref) { let d = layer(o).del; if responds(d, sel!("drawLayer:inContext:")) { send!(d, "drawLayer:inContext:", o, c => ()) } } - "renderInContext:"(o, c: Ref) { let b = layer(o).bounds; paint_layer(o, c, SAME, b) }
    - "setNeedsLayout"(_o) {} - "layoutIfNeeded"(o) { send!(o, "layoutSublayers" => ()) } - "layoutSublayers"(o) { let d = layer(o).del; if responds(d, sel!("layoutSublayersOfLayer:")) { send!(d, "layoutSublayersOfLayer:", o => ()) } } - "hitTest:"(o, _p: Point) -> Ref { o } - "containsPoint:"(o, p: Point) -> bool { layer(o).bounds.has(p) } - "actionForKey:"(_o, _k: Ref) -> Ref { 0 } - "actions"(_o) -> Ref { 0 } - "setActions:"(_o, _a: Ref) {} - "addAnimation:forKey:"(_o, a: Ref, _k: Ref) { let d = send!(a, "delegate"); if responds(d, sel!("animationDidStop:finished:")) { send!(d, "animationDidStop:finished:", a, true => ()) } } - "removeAnimationForKey:"(_o, _k: Ref) {} - "removeAllAnimations"(_o) {} - "animationForKey:"(_o, _k: Ref) -> Ref { 0 } - "animationKeys"(_o) -> Ref { 0 } - "convertPoint:toLayer:"(_o, p: Point, _l: Ref) -> Point { p } - "convertPoint:fromLayer:"(_o, p: Point, _l: Ref) -> Point { p } - "addConstraint:"(_o, _c: Ref) {} - "setLayoutManager:"(_o, _l: Ref) {} - "setWantsExtendedDynamicRangeContent:"(_o, _w: bool) {}
}
class! { CAShapeLayer: CALayer, 0; - "path"(o) -> Ref { layer(o).path } - "setPath:"(o, p: Ref) { objc_storeStrong(&mut layer(o).path, p); stir(o) } - "fillColor"(o) -> Ref { layer(o).fill } - "setFillColor:"(o, c: Ref) { objc_storeStrong(&mut layer(o).fill, c); stir(o) } - "strokeColor"(o) -> Ref { layer(o).line.0 } - "setStrokeColor:"(o, c: Ref) { objc_storeStrong(&mut layer(o).line.0, c); stir(o) } - "lineWidth"(o) -> f64 { layer(o).line.1 } - "setLineWidth:"(o, w: f64) { layer(o).line.1 = w; stir(o) } - "setLineCap:"(_o, _c: Ref) {} - "setLineJoin:"(_o, _c: Ref) {} - "setLineDashPattern:"(_o, _c: Ref) {} - "setFillRule:"(_o, _c: Ref) {} - "setStrokeStart:"(_o, _s: f64) {} - "setStrokeEnd:"(_o, _s: f64) {} }
class! { CATransaction: NSObject, 0; + "begin"(_c) {} + "commit"(_c) {} + "flush"(_c) { commit() } + "setDisableActions:"(_c, _d: bool) {} + "disableActions"(_c) -> bool { true } + "setAnimationDuration:"(_c, _d: f64) {} + "animationDuration"(_c) -> f64 { 0.0 } + "setCompletionBlock:"(_c, b: usize) { if b != 0 { gcd::dispatch_async(gcd::main_queue(), b as _) } } + "setValue:forKey:"(_c, _v: Ref, _k: Ref) {} + "lock"(_c) {} + "unlock"(_c) {} + "setAnimationTimingFunction:"(_c, _f: Ref) {} }
/// Disegna uno strato e quelli che ha sopra; `m` porta dalle sue misure alla tela.
unsafe fn paint_layer(o: Ref, c: Ref, m: Affine, seen: Rect) {
    let l = layer(o);
    let Some(k) = ctx(c) else { return };
    if l.hidden || l.alpha <= 0.0 { return; }
    if l.needs && l.host == 0 { send!(o, "display" => ()); }
    let b = l.bounds;
    let all = m.frame(b);
    k.save();
    k.clip_rect(seen.both(all));
    if l.alpha < 1.0 { quartz::CGContextSetAlpha(c, l.alpha as f64); }
    let shape = |r: Rect| { let mut q = quartz::Path::default(); q.round(m, r, l.radius, l.radius); q };
    if l.back != 0 { k.color(quartz::shade(l.back)); k.fill_path(&shape(b)); }
    if l.contents != 0 {
        if let Some(s) = surface(l.contents) { k.lay(s.at as *const u32, s.w, s.h, s.step / 4, l.part, all, l.opaque || s.solid); }
        else if let Some(i) = image(l.contents) {
            let (w, h) = (i.w as f64, i.h as f64);
            let part = rect(l.part.at.x * w, l.part.at.y * h, l.part.size.w * w, l.part.size.h * h);
            let g = if l.gravity == 0 { alloc::string::String::new() } else { string(l.gravity) };
            let (iw, ih) = (part.size.w / l.scale, part.size.h / l.scale);
            let to = if g.is_empty() || g == "resize" { all } else if g.starts_with("resizeAspect") { let z = if g.ends_with("Fill") { (all.size.w / iw).max(all.size.h / ih) } else { (all.size.w / iw).min(all.size.h / ih) }; rect(all.at.x + (all.size.w - iw * z) / 2.0, all.at.y + (all.size.h - ih * z) / 2.0, iw * z, ih * z) } else { let g = g.to_lowercase(); rect(all.at.x + if g.contains("left") { 0.0 } else if g.contains("right") { all.size.w - iw } else { (all.size.w - iw) / 2.0 }, all.at.y + if g.contains("bottom") { 0.0 } else if g.contains("top") { all.size.h - ih } else { (all.size.h - ih) / 2.0 }, iw, ih) };
            k.image(to, i, part, false);
        } else if is_kind(l.contents, &paint::NSImage.class) { if let Some(i) = image(paint::bits(l.contents)) { let (w, h) = (i.w as f64, i.h as f64); k.image(all, i, rect(0.0, 0.0, w, h), false); } }
    }
    if let Some(q) = quartz::path(l.path) { let q = q.through(m); if l.fill != 0 { k.color(quartz::shade(l.fill)); k.fill_path(&q); } if l.line.0 != 0 { k.color(quartz::shade(l.line.0)); k.stroke_path(&q, l.line.1); } }
    if l.edge.0 > 0.0 { let w = l.edge.0; k.color(if l.edge.1 == 0 { [0.0, 0.0, 0.0, 1.0] } else { quartz::shade(l.edge.1) }); k.stroke_path(&shape(rect(b.at.x + w / 2.0, b.at.y + w / 2.0, b.size.w - w, b.size.h - w)), w); }
    for s in l.kids.clone() { let r = slot(s); let q = layer(s).bounds.at; paint_layer(s, c, quartz::moved(r.at.x - q.x, r.at.y - q.y).then(m), seen.both(all)); }
    if let Some(k) = ctx(c) { k.back(); }
}

/// `IOSurface`: memoria per immagini che più parti del sistema vedono senza copiarla.
pub struct Surface { pub at: *mut u8, n: usize, pub w: usize, pub h: usize, pub step: usize, bytes: usize, format: u32, solid: bool, props: Ref, seed: u32, used: i32 }
impl Drop for Surface { fn drop(&mut self) { unsafe { raw!(11, self.at, self.n); objc_release(self.props); } } }
class! { IOSurface: NSObject, 1 dies quartz::gone::<Surface>; - "width"(o) -> isize { surface(o).map_or(0, |s| s.w as isize) } - "height"(o) -> isize { surface(o).map_or(0, |s| s.h as isize) } - "baseAddress"(o) -> *mut u8 { IOSurfaceGetBaseAddress(o) } - "bytesPerRow"(o) -> isize { surface(o).map_or(0, |s| s.step as isize) } - "initWithProperties:"(o, d: Ref) -> Ref { objc_release(o); IOSurfaceCreate(d) } - "lockWithOptions:seed:"(o, k: u32, s: *mut u32) -> i32 { IOSurfaceLock(o, k, s) } - "unlockWithOptions:seed:"(o, k: u32, s: *mut u32) -> i32 { IOSurfaceUnlock(o, k, s) } }
pub unsafe fn surface<'a>(o: Ref) -> Option<&'a mut Surface> { quartz::inside(o, &IOSurface) }
names! { kIOSurfaceWidth "IOSurfaceWidth"; kIOSurfaceHeight "IOSurfaceHeight"; kIOSurfaceBytesPerRow "IOSurfaceBytesPerRow"; kIOSurfaceBytesPerElement "IOSurfaceBytesPerElement"; kIOSurfaceAllocSize "IOSurfaceAllocSize"; kIOSurfacePixelFormat "IOSurfacePixelFormat"; kIOSurfaceElementWidth "IOSurfaceElementWidth"; kIOSurfaceElementHeight "IOSurfaceElementHeight"; kIOSurfaceIsGlobal "IOSurfaceIsGlobal"; kIOSurfaceColorSpace "IOSurfaceColorSpace"; kIOSurfaceCacheMode "IOSurfaceCacheMode"; kIOSurfaceName "IOSurfaceName"; }
c! {
    fn IOSurfaceCreate(d: Ref) -> Ref {
        let g = |k| { let v = text::get(d, k); if v == 0 { 0 } else { found::int(v).max(0) as usize } };
        let (w, h, b) = (g(kIOSurfaceWidth), g(kIOSurfaceHeight), g(kIOSurfaceBytesPerElement).max(1));
        let step = g(kIOSurfaceBytesPerRow).max(IOSurfaceAlignProperty(0, w * b));
        let n = g(kIOSurfaceAllocSize).max(step * h).max(1).next_multiple_of(4096);
        let at = raw!(9, 0, n, 3, 0x22, -1isize, 0) as isize;
        if at < 0 { return 0; }
        let format = g(kIOSurfacePixelFormat) as u32;
        thing(&IOSurface, Surface { at: at as *mut u8, n, w, h, step, bytes: b, format, solid: false, props: coll::empty_map(), seed: 0, used: 0 })
    }
    fn IOSurfaceAlignProperty(_k: Ref, v: usize) -> usize { v.next_multiple_of(64) } fn IOSurfaceGetPropertyAlignment(_k: Ref) -> usize { 64 } fn IOSurfaceGetPropertyMaximum(_k: Ref) -> usize { 16384 }
    fn IOSurfaceGetBaseAddress(o: Ref) -> *mut u8 { surface(o).map_or(core::ptr::null_mut(), |s| s.at) } fn IOSurfaceGetBytesPerRow(o: Ref) -> usize { surface(o).map_or(0, |s| s.step) } fn IOSurfaceGetWidth(o: Ref) -> usize { surface(o).map_or(0, |s| s.w) } fn IOSurfaceGetHeight(o: Ref) -> usize { surface(o).map_or(0, |s| s.h) } fn IOSurfaceGetAllocSize(o: Ref) -> usize { surface(o).map_or(0, |s| s.n) } fn IOSurfaceGetBytesPerElement(o: Ref) -> usize { surface(o).map_or(0, |s| s.bytes) } fn IOSurfaceGetPixelFormat(o: Ref) -> u32 { surface(o).map_or(0, |s| s.format) } fn IOSurfaceGetPlaneCount(_o: Ref) -> usize { 0 } fn IOSurfaceGetID(o: Ref) -> u32 { (o >> 4) as u32 } fn IOSurfaceGetSeed(o: Ref) -> u32 { surface(o).map_or(0, |s| s.seed) } fn IOSurfaceGetTypeID() -> usize { 290 }
    fn IOSurfaceLock(o: Ref, _k: u32, s: *mut u32) -> i32 { if let Some(f) = surface(o) { f.seed += 1; if !s.is_null() { *s = f.seed; } } 0 } fn IOSurfaceUnlock(o: Ref, _k: u32, s: *mut u32) -> i32 { if let Some(f) = surface(o) { if !s.is_null() { *s = f.seed; } } 0 }
    fn IOSurfaceIsInUse(o: Ref) -> bool { surface(o).is_some_and(|s| s.used > 0) } fn IOSurfaceIncrementUseCount(o: Ref) { if let Some(s) = surface(o) { s.used += 1; } } fn IOSurfaceDecrementUseCount(o: Ref) { if let Some(s) = surface(o) { s.used -= 1; } } fn IOSurfaceGetUseCount(o: Ref) -> i32 { surface(o).map_or(0, |s| s.used) } fn IOSurfaceSetPurgeable(_o: Ref, _n: u32, old: *mut u32) -> i32 { if !old.is_null() { *old = 0; } 0 }
    fn IOSurfaceSetValue(o: Ref, k: Ref, v: Ref) { if let Some(s) = surface(o) { cf::CFDictionarySetValue(s.props, k, v); } } fn IOSurfaceCopyValue(o: Ref, k: Ref) -> Ref { surface(o).map_or(0, |s| objc_retain(cf::CFDictionaryGetValue(s.props, k))) } fn IOSurfaceRemoveValue(o: Ref, k: Ref) { if let Some(s) = surface(o) { cf::CFDictionaryRemoveValue(s.props, k); } }
}

// Le finestre.
pub struct Win { pub frame: Rect, pub style: usize, pub title: Ref, pub del: Ref, pub content: Ref, pub first: Ref, pub level: isize, pub seen: bool, pub pane: usize, popup: bool, min: Size, max: Size, alpha: f64, pub canvas: Ref, back: Ref, pub dirty: Rect, damage: Rect, pub needs: bool, pub number: isize, frees: bool, pub moves: bool, pub up: Ref, kids: Vec<Ref>, sheet: Ref, pub held: [Ref; 3], pub inside: Vec<Ref>, zoomed: bool, full: bool, pub small: bool, behavior: usize, edited: bool, file: Ref, pub bar: f64, pub band: f64, belt: Ref, stale: bool, flags: [bool; 6], clicks: bool, start: Ref, pub tools: Ref, id: Ref, pub loose: bool, pub drawn: bool, pub keeper: Ref, pub pages: Ref, pub writer: Ref, dark: Option<bool> }
impl Default for Win { fn default() -> Win { let z = rect(0.0, 0.0, 0.0, 0.0); Win { frame: z, style: 0, title: 0, del: 0, content: 0, first: 0, level: 0, seen: false, pane: 0, popup: false, min: Size { w: 0.0, h: 0.0 }, max: Size { w: 1e5, h: 1e5 }, alpha: 1.0, canvas: 0, back: 0, dirty: NONE, damage: NONE, needs: false, number: 0, frees: true, moves: false, up: 0, kids: Vec::new(), sheet: 0, held: [0; 3], inside: Vec::new(), zoomed: false, full: false, small: false, behavior: 0, edited: false, file: 0, bar: 0.0, band: 0.0, belt: 0, stale: false, flags: [false; 6], clicks: false, start: 0, tools: 0, id: 0, loose: true, drawn: false, keeper: 0, pages: 0, writer: 0, dark: None } } }
pub unsafe fn win<'a>(o: Ref) -> &'a mut Win { state::<Win>(o, 3) }
/// Tutte, dalla più indietro; quella coi tasti, quella principale.
pub static mut ALL: Vec<Ref> = Vec::new();
pub static mut KEY: Ref = 0;
pub static mut MAIN: Ref = 0;
pub unsafe fn windows() -> Vec<Ref> { (*&raw const ALL).clone() }
pub unsafe fn by_pane(p: usize) -> Ref { (*&raw const ALL).iter().copied().find(|&w| win(w).pane == p && p != 0).unwrap_or(0) }
unsafe extern "C" fn gone_win(o: Ref) { hide(o); (*&raw mut ALL).retain(|w| *w != o); let w = win(o); for k in w.kids.clone() { win(k).up = 0; } if w.up != 0 { win(w.up).kids.retain(|k| *k != o); } if w.content != 0 { view(w.content).win = 0; } if w.belt != 0 { join(w.belt, 0); } band::show(w.tools, 0); for r in [w.belt, w.title, w.content, w.canvas, w.back, w.file, w.tools, w.id, w.pages, w.writer] { objc_release(r); } lose::<Win>(o, 3); }
fn frame_of(style: usize, r: Rect) -> Rect { if style & 1 != 0 && style & 0x8000 == 0 { rect(r.at.x, r.at.y, r.size.w, r.size.h + TITLE) } else { r } }
fn content_of(style: usize, r: Rect) -> Rect { if style & 1 != 0 && style & 0x8000 == 0 { rect(r.at.x, r.at.y, r.size.w, (r.size.h - TITLE).max(0.0)) } else { r } }
/// Un avviso con lo stesso nome per tutti e per il delegato di chi lo dà: `NSWindowDidMoveNotification` è `windowDidMove:`.
pub unsafe fn report(o: Ref, d: Ref, name: &str) { report_with(o, d, name, 0) }
pub unsafe fn report_with(o: Ref, d: Ref, name: &str, info: Ref) {
    let t = name.trim_start_matches("NS").trim_end_matches("Notification");
    let n = notes::note(words(name), o, info);
    if let Some(s) = known([&t[..1].to_lowercase(), &t[1..], ":"].concat().as_bytes()) { if responds(d, s) { perform(d, s, n); } }
    notes::once(notes::center(), n);
}
unsafe fn news(o: Ref, name: &str) { report(o, win(o).del, name) }
/// Il contenuto di una finestra, nelle misure dello schermo.
pub unsafe fn inner(o: Ref) -> Rect { within(o, win(o).frame) }
/// Il contenuto dentro una cornice, e la cornice attorno a un contenuto: in mezzo può esserci la barra degli strumenti.
unsafe fn within(o: Ref, r: Rect) -> Rect { let mut c = content_of(win(o).style, r); c.size.h = (c.size.h - win(o).band).max(0.0); c }
unsafe fn around(o: Ref, r: Rect) -> Rect { let mut f = frame_of(win(o).style, r); f.size.h += win(o).band; f }
/// Quanto è alta la striscia dei menu, quando non stanno nella barra di sistema.
pub unsafe fn strip(o: Ref) -> f64 { win(o).bar - win(o).band }
/// La barra degli strumenti è comparsa, sparita o cambiata: il contenuto resta com'è, la finestra cresce o cala in basso.
pub unsafe fn banded(o: Ref) {
    let v = band::show(win(o).tools, o);
    let w = win(o);
    if w.belt != v { if w.belt != 0 { join(w.belt, 0); objc_release(w.belt); } w.belt = objc_retain(v); if v != 0 { join(v, o); } }
    let h = band::height(win(o).tools);
    let w = win(o);
    let more = h - w.band;
    if more == 0.0 { return; }
    let r = w.frame;
    (w.band, w.bar) = (h, w.bar + more);
    if v != 0 { view(v).hidden = h == 0.0; }
    let r = rect(r.at.x, r.at.y - more, r.size.w, r.size.h + more);
    // Una finestra che riempie lo schermo non cresce: si stringe il contenuto.
    if w.zoomed || w.full { let c = inner(o).size; let v = win(o).content; if v != 0 { send!(v, "setFrame:", rect(0.0, 0.0, c.w, c.h) => ()); } let w = win(o); (w.needs, w.loose, w.dirty) = (true, true, rect(0.0, 0.0, c.w, c.h + w.bar)); } else { resized(o, r); }
    girdle(o);
}
unsafe fn girdle(o: Ref) { let w = win(o); if w.belt != 0 { let c = inner(o).size; send!(w.belt, "setFrame:", rect(0.0, c.h, c.w, w.band) => ()); w.stale = true; } }
pub unsafe fn by_number(n: isize) -> Ref { if n <= 0 { return 0; } (*&raw const ALL).iter().copied().find(|&w| win(w).number == n).unwrap_or(0) }
/// Una finestra vera, con la sua barra; un menu o simile, attaccato a un'altra.
pub unsafe fn own(o: Ref) -> bool { !win(o).popup }
pub unsafe fn popped(o: Ref) -> bool { win(o).popup }
/// La tela della finestra, della misura giusta.
pub unsafe fn canvas(o: Ref) -> Ref {
    if o == 0 { return 0; }
    let w = win(o);
    let c = inner(o);
    let (cw, ch) = (libm::ceil(c.size.w).clamp(1.0, 16384.0) as usize, libm::ceil(c.size.h + w.bar).clamp(1.0, 16384.0) as usize);
    if ctx(w.canvas).is_none_or(|k| (k.w, k.h) != (cw, ch)) { objc_release(core::mem::replace(&mut w.canvas, sheet(core::ptr::null_mut(), cw, ch))); w.dirty = rect(0.0, 0.0, cw as f64, ch as f64); w.needs = true; }
    w.canvas
}
/// Ridisegna, nella parte segnata, una vista e quelle che contiene.
unsafe fn compose(o: Ref, c: Ref, r: Rect) {
    let v = view(o);
    if v.hidden || v.alpha <= 0.0 { return; }
    let (m, f) = (place(o), flip(o));
    let r = m.frame(bounds(o)).both(r);
    if r.void() { return; }
    let Some(k) = ctx(c) else { return };
    k.save();
    k.clip_rect(r);
    if v.alpha < 1.0 { quartz::CGContextSetAlpha(c, v.alpha); }
    let own = v.layer != 0 && (responds(o, sel!("displayLayer:")) || send!(o, "wantsUpdateLayer" => bool));
    // Uno strato ha le y in su anche se la vista le ha in giù.
    if v.layer != 0 { let b = bounds(o); let q = layer(v.layer).bounds.at; paint_layer(v.layer, c, quartz::moved(-q.x, -q.y).then(if f { Affine { a: 1.0, b: 0.0, c: 0.0, d: -1.0, x: b.at.x, y: b.top() }.then(m) } else { quartz::moved(b.at.x, b.at.y).then(m) }), r); }
    if !own {
        let Some(k) = ctx(c) else { return };
        k.save();
        k.turn(m);
        let d = m.back().frame(r);
        DRAWN = (o, d);
        on(c, f, || send!(o, "drawRect:", d => ()));
        DRAWN = (0, NONE);
        if let Some(k) = ctx(c) { k.back(); }
    }
    if let Some(s) = surface(view(o).gl) { if let Some(k) = ctx(c) { k.lay(s.at as *const u32, s.w, s.h, s.step / 4, rect(0.0, 0.0, 1.0, 1.0), m.frame(bounds(o)), true); } }
    for &k in kids(o).iter() { compose(k, c, r); }
    if let Some(k) = ctx(c) { k.back(); }
}
/// La vista mostra una tela che il programma ha riempito da sé (`gl.rs`): subito, senza chiederle di ridisegnarsi.
pub unsafe fn flash(o: Ref, s: Ref) {
    objc_storeStrong(&mut view(o).gl, s);
    if DRAWN.0 != 0 || view(o).win == 0 || veiled(o) { return; }
    let (c, r) = (canvas(view(o).win), place(o).frame(seen(o)));
    if let (Some(k), Some(s)) = (ctx(c), surface(s)) { k.save(); k.clip_rect(r); k.lay(s.at as *const u32, s.w, s.h, s.step / 4, rect(0.0, 0.0, 1.0, 1.0), place(o).frame(bounds(o)), true); k.back(); }
    for &k in kids(o).iter() { compose(k, c, r); }
    let w = win(view(o).win);
    w.damage = w.damage.all(r);
    w.needs = true;
}
/// Una `IOSurface` di quattro byte per punto.
pub unsafe fn sheet_of(w: usize, h: usize) -> Ref { let step = (w * 4).next_multiple_of(64); let n = (step * h).next_multiple_of(4096); let at = raw!(9, 0, n, 3, 0x22, -1isize, 0) as isize; if at < 0 { return 0; } thing(&IOSurface, Surface { at: at as *mut u8, n, w, h, step, bytes: 4, format: 0, solid: true, props: coll::empty_map(), seed: 0, used: 0 }) }
/// Le parti segnate di tutte le viste, e chi ha uno strato suo lo rifaccia.
unsafe fn gather(o: Ref, m: &mut Rect) {
    let v = view(o);
    if v.hidden { return; }
    let d = core::mem::replace(&mut v.dirty, NONE);
    if !d.void() { *m = m.all(place(o).frame(d)); if v.layer != 0 { layer(v.layer).needs = false; if responds(o, sel!("displayLayer:")) { send!(o, "displayLayer:", v.layer => ()) } else if send!(o, "wantsUpdateLayer" => bool) { send!(o, "updateLayer" => ()) } } }
    for &k in kids(o).iter() { gather(k, m); }
}
pub unsafe fn commit_one(o: Ref) {
    static mut BUSY: bool = false;
    if o == 0 || BUSY || !win(o).seen || win(o).pane == 0 || !win(o).needs { return; }
    BUSY = true;
    objc_retain(o);
    let (c, w) = (canvas(o), win(o));
    w.needs = false;
    if w.loose { fit::settle(o); if ctx(w.canvas).is_none() || w.canvas != canvas(o) { BUSY = false; w.needs = true; objc_release(o); return commit_one(o); } }
    if w.content != 0 { arrange(w.content); let mut m = NONE; gather(w.content, &mut m); if w.belt != 0 && w.band > 0.0 { gather(w.belt, &mut m); } let w = win(o); w.dirty = w.dirty.all(m); }
    let r = core::mem::replace(&mut win(o).dirty, NONE).whole();
    if let (Some(k), false) = (ctx(c), r.void()) {
        let size = (k.w as f64, k.h as f64);
        let r = r.both(rect(0.0, 0.0, size.0, size.1));
        let w = win(o);
        let back = if w.back != 0 { paint::rgba(w.back) } else { paint::rgba(send!(&raw const paint::NSColor as Ref, "windowBackgroundColor")) };
        k.save();
        k.color(back);
        quartz::CGContextSetBlendMode(c, 17);
        k.fill_rect(r);
        k.back();
        if w.content != 0 { compose(w.content, c, r); }
        let w = win(o);
        if w.belt != 0 && w.band > 0.0 { compose(w.belt, c, r); }
        let w = win(o);
        if strip(o) > 0.0 && r.top() > size.1 - strip(o) { menu::strip(o, c, size.0, size.1); }
        w.damage = w.damage.all(r);
    }
    let w = win(o);
    let d = core::mem::replace(&mut w.damage, NONE);
    if let (Some(k), false) = (ctx(c), d.void()) {
        let d = d.whole().both(rect(0.0, 0.0, k.w as f64, k.h as f64));
        if !d.void() { way::show(w.pane, k.w as i32, k.h as i32, core::slice::from_raw_parts(k.at as *const u32, k.w * k.h), [d.at.x as i32, (k.h as f64 - d.top()) as i32, d.size.w as i32, d.size.h as i32]); }
    }
    BUSY = false;
    objc_release(o);
}
/// Manda allo schermo tutto quello che è cambiato.
pub unsafe fn commit() { menu::publish(false); for w in windows() { if win(w).stale && win(w).seen { win(w).stale = false; band::validate(win(w).tools); } commit_one(w); } way::flush(); }
/// Quanto è alta la striscia dei menu di una finestra: l'hanno quelle principali, se il programma ha dei menu.
unsafe fn bar_of(o: Ref) -> f64 { let w = win(o); w.band + (if w.style & 1 != 0 && !is_kind(o, &NSPanel.class) && w.level == 0 && w.up == 0 && !way::bar() && menu::any() { menu::BAR } else { 0.0 }) }
pub unsafe fn bars() { if way::bar() { return; } for w in windows() { if win(w).seen { let b = bar_of(w); let k = win(w); if k.bar != b { k.bar = b; } k.needs = true; let c = inner(w); k.dirty = k.dirty.all(rect(0.0, c.size.h, c.size.w, b)); } } }
/// Un menu, un suggerimento, un elenco: senza bordi e sopra un'altra finestra, si attacca a lei.
unsafe fn anchor(o: Ref) -> Ref { let w = win(o); if w.style & 1 != 0 { return 0; } let ok = |p: Ref| p != 0 && p != o && win(p).seen && win(p).pane != 0; if ok(w.up) { return w.up; } let on = (*&raw const ALL).iter().rev().copied().find(|&p| ok(p) && win(p).popup && inner(p).inset(-8.0, -8.0).both(w.frame).size.w > 0.0 && w.level > 0); if let Some(p) = on { return p; } if ok(KEY) { KEY } else if ok(MAIN) { MAIN } else { (*&raw const ALL).iter().rev().copied().find(|&p| ok(p)).unwrap_or(0) } }
/// La prima vista di `v`, o lei stessa, che vuole i tasti.
unsafe fn eager(v: Ref) -> Ref {
    if v == 0 || view(v).hidden { return 0; }
    // Una scritta che si può solo copiare non prende i tasti da sé.
    let label = is_kind(v, &knobs::NSTextField.class) && !send!(v, "isEditable" => bool);
    if !label && send!(v, "acceptsFirstResponder" => bool) { return v; }
    view(v).kids.clone().into_iter().map(|k| eager(k)).find(|k| *k != 0).unwrap_or(0)
}
unsafe fn show(o: Ref) {
    if win(o).seen { return; }
    // Chi si apre dà i tasti alla vista decisa dal programma, se no alla prima che li vuole: non serve un clic.
    if win(o).first == 0 || win(o).first == o { let v = if win(o).start != 0 { win(o).start } else { eager(win(o).content) }; if v != 0 { send!(o, "makeFirstResponder:", v => bool); } }
    if win(o).loose { fit::settle(o); }
    // Del tutto trasparente: per il programma c'è, sullo schermo no.
    if !app::ready() || win(o).alpha <= 0.0 { win(o).seen = true; return; }
    win(o).bar = bar_of(o);
    let up = anchor(o);
    let w = win(o);
    let c = inner(o);
    let (cw, ch) = (libm::ceil(c.size.w).max(1.0) as i32, libm::ceil(c.size.h + w.bar).max(1.0) as i32);
    let t = if w.title == 0 { alloc::string::String::new() } else { string(w.title) };
    let above = (up != 0).then(|| { let p = win(up); let q = inner(up); (p.pane, (c.at.x - q.at.x) as i32, (q.top() + p.bar - c.top()) as i32) });
    w.popup = above.is_some();
    w.seen = true;
    w.pane = way::open(&t, cw, ch, above);
    if w.style & 8 == 0 && above.is_none() && w.style & 1 != 0 { way::limits(w.pane, (cw, ch), (cw, ch)); } else if above.is_none() { edges(o); }
    let w = win(o);
    if above.is_none() && w.up != 0 { way::above(w.pane, win(w.up).pane); }
    (w.needs, w.dirty) = (true, rect(0.0, 0.0, cw as f64, ch as f64));
    if w.zoomed { way::zoom(w.pane, true); }
    if w.full || whole(o) { win(o).full = true; way::full(win(o).pane, true); }
    news(o, "NSWindowDidChangeOcclusionStateNotification");
    news(o, "NSWindowDidExposeNotification");
}
unsafe fn edges(o: Ref) { let w = win(o); if w.pane == 0 || w.popup { return; } let f = |v: f64, by: f64| if v >= 1e4 { 0 } else { (v + by) as i32 }; way::limits(w.pane, (f(w.min.w, 0.0), f(w.min.h, w.bar)), (f(w.max.w, 0.0), f(w.max.h, w.bar))); }
pub unsafe fn hide(o: Ref) {
    let w = win(o);
    if !w.seen { return; }
    w.seen = false;
    // Prima quello che gli sta attaccato.
    for k in windows() { if win(k).popup && win(k).seen && win(k).pane > w.pane && k != o && !w.popup && KEY == o { hide(k); } }
    let p = core::mem::take(&mut win(o).pane);
    if p != 0 { way::close(p); }
    if KEY == o { key(0); if let Some(n) = windows().into_iter().rev().find(|&n| n != o && win(n).seen && send!(n, "canBecomeKeyWindow" => bool)) { key(n); } }
    if MAIN == o { main(if KEY != 0 && send!(KEY, "canBecomeMainWindow" => bool) { KEY } else { 0 }); }
    news(o, "NSWindowDidChangeOcclusionStateNotification");
}
/// Passa i tasti a `o`; zero: a nessuna.
pub unsafe fn key(o: Ref) { if KEY == o { return; } let old = core::mem::replace(&mut *&raw mut KEY, 0); if old != 0 { send!(old, "resignKeyWindow" => ()); } KEY = o; if o != 0 { send!(o, "becomeKeyWindow" => ()); } }
pub unsafe fn main(o: Ref) { if MAIN == o { return; } let old = core::mem::replace(&mut *&raw mut MAIN, 0); if old != 0 { send!(old, "resignMainWindow" => ()); } MAIN = o; if o != 0 { send!(o, "becomeMainWindow" => ()); } }
unsafe fn raise(o: Ref) { let a = &mut *&raw mut ALL; if let Some(i) = a.iter().position(|w| *w == o) { let w = a.remove(i); a.push(w); } }
/// Lo schermo dice la misura nuova del contenuto, striscia compresa.
pub unsafe fn sized(o: Ref, wide: i32, high: i32, states: u32) {
    let w = win(o);
    (w.zoomed, w.small) = (states & 2 != 0, false);
    let full = states & 4 != 0;
    let changed = full != w.full;
    w.full = full;
    if wide > 0 && high > 0 {
        // Sotto la misura più piccola che il programma dichiara non si scende: il resto lo taglia la scrivania.
        let n = around(o, rect(0.0, 0.0, (wide as f64).min(w.max.w).max(w.min.w), (high as f64 - w.bar).min(w.max.h).max(w.min.h).max(1.0))).size;
        let n = if responds(w.del, sel!("windowWillResize:toSize:")) { send!(w.del, "windowWillResize:toSize:", o, n => Size) } else { n };
        let f = win(o).frame;
        if f.size != n { send!(o, "setFrame:display:", rect(f.at.x, f.top() - n.h, n.w, n.h), true => ()); }
    }
    if changed { news(o, if full { "NSWindowDidEnterFullScreenNotification" } else { "NSWindowDidExitFullScreenNotification" }); }
}
/// Senza cornice e grande come lo schermo: è il modo dei lettori e dei giochi di prenderselo tutto.
unsafe fn whole(o: Ref) -> bool { let w = win(o); w.style & 1 == 0 && !w.popup && w.frame.size == app::screen().size }
unsafe fn resized(o: Ref, r: Rect) {
    let old = win(o).frame;
    if old == r { return; }
    win(o).frame = r;
    if old.size != r.size {
        let (w, c) = (win(o), within(o, r).size);
        if w.content != 0 { send!(w.content, "setFrame:", rect(0.0, 0.0, c.w, c.h) => ()); }
        girdle(o);
        (win(o).needs, win(o).loose) = (true, true);
        if win(o).pane != 0 { let w = win(o); w.dirty = rect(0.0, 0.0, c.w, c.h + w.bar); if w.style & 8 == 0 && !w.popup && w.style & 1 != 0 { let s = (libm::ceil(c.w) as i32, libm::ceil(c.h + w.bar) as i32); way::limits(w.pane, s, s); } }
        if win(o).pane != 0 && !win(o).full && whole(o) { win(o).full = true; way::full(win(o).pane, true); }
        news(o, "NSWindowDidResizeNotification");
    }
    if old.at != r.at { news(o, "NSWindowDidMoveNotification"); }
    // Un menu non si sposta da solo: si riapre dov'è adesso.
    if win(o).popup && win(o).pane != 0 { let p = core::mem::take(&mut win(o).pane); way::close(p); win(o).seen = false; show(o); }
}
class! { NSWindow: NSResponder, 1 dies gone_win;
    + "frameRectForContentRect:styleMask:"(_c, r: Rect, s: usize) -> Rect { frame_of(s, r) } + "contentRectForFrameRect:styleMask:"(_c, r: Rect, s: usize) -> Rect { content_of(s, r) } + "minFrameWidthWithTitle:styleMask:"(_c, _t: Ref, _s: usize) -> f64 { 100.0 } + "defaultDepthLimit"(_c) -> i32 { 520 } + "windowNumberAtPoint:belowWindowWithWindowNumber:"(_c, p: Point, _n: isize) -> isize { windows().into_iter().rev().find(|&w| win(w).seen && win(w).frame.has(p)).map_or(0, |w| win(w).number) } + "windowNumbersWithOptions:"(_c, _o: usize) -> Ref { listing(windows().into_iter().map(|w| found::number(win(w).number as i64))) } + "allowsAutomaticWindowTabbing"(_c) -> bool { false } + "setAllowsAutomaticWindowTabbing:"(_c, _a: bool) {} + "standardWindowButton:forStyleMask:"(_c, _b: usize, _s: usize) -> Ref { 0 } + "removeFrameUsingName:"(_c, _n: Ref) {} + "windowWithContentViewController:"(_c, _v: Ref) -> Ref { 0 }
    - "init"(o) -> Ref { send!(o, "initWithContentRect:styleMask:backing:defer:", rect(0.0, 0.0, 100.0, 100.0), 0usize, 2usize, false) } - "initWithContentRect:styleMask:backing:defer:screen:"(o, r: Rect, s: usize, b: usize, d: bool, _x: Ref) -> Ref { send!(o, "initWithContentRect:styleMask:backing:defer:", r, s, b, d) }
    - "initWithContentRect:styleMask:backing:defer:"(o, r: Rect, s: usize, _b: usize, _d: bool) -> Ref { static mut COUNT: isize = 0; COUNT += 1; let w = win(o); (w.number, w.style, w.frame, w.first) = (COUNT, s, frame_of(s, r), o); (*&raw mut ALL).push(o); let v = send!(send!(&raw const NSView as Ref, "alloc"), "initWithFrame:", rect(0.0, 0.0, r.size.w, r.size.h)); send!(o, "setContentView:", v => ()); objc_release(v); o }
    - "frame"(o) -> Rect { win(o).frame } - "setFrame:display:"(o, r: Rect, d: bool) { resized(o, r); if d && win(o).loose { fit::settle(o); } } - "setFrame:display:animate:"(o, r: Rect, d: bool, _a: bool) { send!(o, "setFrame:display:", r, d => ()) } - "setFrameOrigin:"(o, p: Point) { let f = win(o).frame; send!(o, "setFrame:display:", Rect { at: p, ..f }, false => ()) } - "setFrameTopLeftPoint:"(o, p: Point) { let f = win(o).frame; send!(o, "setFrameOrigin:", Point { x: p.x, y: p.y - f.size.h } => ()) } - "cascadeTopLeftFromPoint:"(o, p: Point) -> Point { if p.x != 0.0 || p.y != 0.0 { send!(o, "setFrameTopLeftPoint:", p => ()) } let f = win(o).frame; Point { x: f.at.x + 20.0, y: f.top() - 20.0 } } - "center"(o) { let (s, f) = (app::screen(), win(o).frame.size); send!(o, "setFrameOrigin:", Point { x: libm::floor((s.size.w - f.w) / 2.0), y: libm::floor((s.size.h - f.h) / 2.0) } => ()) } - "setContentSize:"(o, s: Size) { let f = win(o).frame; let n = around(o, rect(0.0, 0.0, s.w, s.h)).size; send!(o, "setFrame:display:", rect(f.at.x, f.top() - n.h, n.w, n.h), true => ()) } - "constrainFrameRect:toScreen:"(_o, r: Rect, _s: Ref) -> Rect { r } - "animationResizeTime:"(_o, _r: Rect) -> f64 { 0.0 } - "setFrameAutosaveName:"(_o, _n: Ref) -> bool { true } - "frameAutosaveName"(_o) -> Ref { words("") } - "saveFrameUsingName:"(_o, _n: Ref) {} - "setFrameUsingName:"(_o, _n: Ref) -> bool { false } - "setFrameUsingName:force:"(_o, _n: Ref, _f: bool) -> bool { false } - "stringWithSavedFrame"(o) -> Ref { notes::NSStringFromRect(win(o).frame) }
    - "frameRectForContentRect:"(o, r: Rect) -> Rect { around(o, r) } - "contentRectForFrameRect:"(o, r: Rect) -> Rect { within(o, r) } - "contentLayoutRect"(o) -> Rect { let s = inner(o).size; rect(0.0, 0.0, s.w, s.h) } - "contentLayoutGuide"(_o) -> Ref { 0 } - "contentView"(o) -> Ref { win(o).content }
    - "setContentView:"(o, v: Ref) { let old = win(o).content; if old == v { return; } objc_retain(v); if old != 0 { win(o).content = 0; join(old, 0); coll::write(old, 1, 0); objc_release(old); } win(o).content = v; if v != 0 { if view(v).up != 0 { send!(v, "removeFromSuperview" => ()); } let s = inner(o).size; coll::write(v, 1, o); send!(v, "setFrame:", rect(0.0, 0.0, s.w, s.h) => ()); join(v, o); mark(v, bounds(v)); win(o).loose = true; } }
    - "styleMask"(o) -> usize { win(o).style | (win(o).full as usize) << 14 } - "setStyleMask:"(o, s: usize) { let w = win(o); if w.style == s & !0x4000 { return; } let c = inner(o); w.style = s & !0x4000; let f = around(o, c); resized(o, f); let v = win(o).content; if v != 0 { let s = inner(o).size; send!(v, "setFrame:", rect(0.0, 0.0, s.w, s.h) => ()); } if win(o).seen && win(o).pane != 0 && !win(o).popup { edges(o); } }
    - "title"(o) -> Ref { let t = win(o).title; if t == 0 { words("") } else { t } } - "setTitle:"(o, t: Ref) { let t = send!(t, "copy"); objc_release(core::mem::replace(&mut win(o).title, t)); if win(o).pane != 0 { way::title(win(o).pane, &string(t)); } } - "setTitleWithRepresentedFilename:"(o, f: Ref) { send!(o, "setRepresentedFilename:", f => ()); send!(o, "setTitle:", send!(f, "lastPathComponent") => ()) } - "representedFilename"(o) -> Ref { let f = win(o).file; if f == 0 { words("") } else { f } } - "setRepresentedFilename:"(o, f: Ref) { objc_storeStrong(&mut win(o).file, f) } - "representedURL"(_o) -> Ref { 0 } - "setRepresentedURL:"(_o, _u: Ref) {} - "subtitle"(_o) -> Ref { words("") } - "setSubtitle:"(_o, _s: Ref) {} - "titleVisibility"(_o) -> isize { 0 } - "setTitleVisibility:"(_o, _v: isize) {} - "titlebarAppearsTransparent"(_o) -> bool { false } - "setTitlebarAppearsTransparent:"(_o, _t: bool) {} - "setTitlebarSeparatorStyle:"(_o, _s: isize) {} - "setToolbarStyle:"(_o, _s: isize) {} - "isDocumentEdited"(o) -> bool { win(o).edited } - "setDocumentEdited:"(o, e: bool) { win(o).edited = e } - "miniwindowTitle"(o) -> Ref { send!(o, "title") } - "setMiniwindowTitle:"(_o, _t: Ref) {} - "setMiniwindowImage:"(_o, _i: Ref) {} - "standardWindowButton:"(_o, _b: usize) -> Ref { 0 } - "identifier"(o) -> Ref { win(o).id } - "setIdentifier:"(o, i: Ref) { objc_storeStrong(&mut win(o).id, i) }
    - "delegate"(o) -> Ref { win(o).del } - "setDelegate:"(o, d: Ref) { win(o).del = d } - "windowController"(o) -> Ref { win(o).keeper } - "setWindowController:"(o, c: Ref) { win(o).keeper = c } - "contentViewController"(o) -> Ref { win(o).pages } - "setContentViewController:"(o, c: Ref) { objc_storeStrong(&mut win(o).pages, c); let v = send!(c, "view"); if v == 0 { return; } let s = view(v).frame.size; if s.w > 1.0 { send!(o, "setContentSize:", s => ()); } send!(o, "setContentView:", v => ()) } - "windowNumber"(o) -> isize { win(o).number } - "gState"(_o) -> isize { 0 } - "graphicsContext"(o) -> Ref { send!(&raw const paint::NSGraphicsContext as Ref, "graphicsContextWithCGContext:flipped:", canvas(o), false) } - "level"(o) -> isize { win(o).level } - "setLevel:"(o, l: isize) { win(o).level = l } - "alphaValue"(o) -> f64 { win(o).alpha } - "setAlphaValue:"(o, a: f64) { let w = win(o); w.alpha = a; if w.seen && a <= 0.0 { way::close(core::mem::take(&mut w.pane)); } else if w.seen && w.pane == 0 { w.seen = false; show(o); } } - "isOpaque"(o) -> bool { !win(o).flags[0] } - "setOpaque:"(o, p: bool) { win(o).flags[0] = !p } - "backgroundColor"(o) -> Ref { let b = win(o).back; if b == 0 { send!(&raw const paint::NSColor as Ref, "windowBackgroundColor") } else { b } } - "setBackgroundColor:"(o, c: Ref) { objc_storeStrong(&mut win(o).back, c); let w = win(o); (w.needs, w.dirty) = (true, rect(0.0, 0.0, w.frame.size.w, w.frame.size.h)) } - "hasShadow"(_o) -> bool { true } - "setHasShadow:"(_o, _s: bool) {} - "invalidateShadow"(_o) {} - "ignoresMouseEvents"(o) -> bool { win(o).flags[1] } - "setIgnoresMouseEvents:"(o, i: bool) { win(o).flags[1] = i } - "acceptsMouseMovedEvents"(o) -> bool { win(o).moves } - "setAcceptsMouseMovedEvents:"(o, a: bool) { win(o).moves = a } - "isMovable"(_o) -> bool { true } - "setMovable:"(_o, _m: bool) {} - "isMovableByWindowBackground"(o) -> bool { win(o).flags[2] } - "setMovableByWindowBackground:"(o, m: bool) { win(o).flags[2] = m } - "isReleasedWhenClosed"(o) -> bool { win(o).frees } - "setReleasedWhenClosed:"(o, f: bool) { win(o).frees = f } - "collectionBehavior"(o) -> usize { win(o).behavior } - "setCollectionBehavior:"(o, b: usize) { win(o).behavior = b } - "hidesOnDeactivate"(o) -> bool { win(o).flags[3] } - "setHidesOnDeactivate:"(o, h: bool) { win(o).flags[3] = h } - "canHide"(_o) -> bool { true } - "setCanHide:"(_o, _h: bool) {} - "sharingType"(_o) -> usize { 1 } - "setSharingType:"(_o, _s: usize) {} - "backingType"(_o) -> usize { 2 } - "setBackingType:"(_o, _b: usize) {} - "isOneShot"(_o) -> bool { false } - "setOneShot:"(_o, _s: bool) {} - "depthLimit"(_o) -> i32 { 520 } - "setDepthLimit:"(_o, _d: i32) {} - "setDynamicDepthLimit:"(_o, _d: bool) {} - "setPreferredBackingLocation:"(_o, _l: usize) {} - "setDisplaysWhenScreenProfileChanges:"(_o, _d: bool) {} - "colorSpace"(_o) -> Ref { send!(&raw const paint::NSColorSpace as Ref, "sRGBColorSpace") } - "setColorSpace:"(_o, _s: Ref) {} - "animationBehavior"(_o) -> isize { 0 } - "setAnimationBehavior:"(_o, _b: isize) {} - "setRestorable:"(_o, _r: bool) {} - "isRestorable"(_o) -> bool { false } - "setRestorationClass:"(_o, _c: Ref) {} - "disableSnapshotRestoration"(_o) {} - "enableSnapshotRestoration"(_o) {} - "setExcludedFromWindowsMenu:"(_o, _e: bool) {} - "isExcludedFromWindowsMenu"(_o) -> bool { false } - "tabbingMode"(_o) -> isize { 2 } - "setTabbingMode:"(_o, _m: isize) {} - "tabbedWindows"(_o) -> Ref { 0 } - "setTabbingIdentifier:"(_o, _i: Ref) {} - "setAutorecalculatesContentBorderThickness:forEdge:"(_o, _a: bool, _e: usize) {} - "setContentBorderThickness:forEdge:"(_o, _t: f64, _e: usize) {} - "contentBorderThicknessForEdge:"(_o, _e: usize) -> f64 { 0.0 } - "showsToolbarButton"(_o) -> bool { false } - "setShowsToolbarButton:"(_o, _s: bool) {} - "setAppearance:"(o, a: Ref) { win(o).dark = app::dim(a) } - "appearance"(o) -> Ref { win(o).dark.map_or(0, |d| app::look(d)) } - "effectiveAppearance"(o) -> Ref { app::look(win(o).dark == Some(true)) } - "occlusionState"(o) -> usize { if win(o).seen && !win(o).small { 2 } else { 0 } } - "isOnActiveSpace"(_o) -> bool { true } - "backingScaleFactor"(_o) -> f64 { 1.0 } - "userSpaceScaleFactor"(_o) -> f64 { 1.0 } - "screen"(_o) -> Ref { app::the_screen() } - "deepestScreen"(_o) -> Ref { app::the_screen() } - "deviceDescription"(_o) -> Ref { send!(app::the_screen(), "deviceDescription") } - "resizeFlags"(_o) -> usize { 0 } - "addTitlebarAccessoryViewController:"(_o, _c: Ref) {} - "titlebarAccessoryViewControllers"(_o) -> Ref { listing([]) }
    - "minSize"(o) -> Size { win(o).min } - "maxSize"(o) -> Size { win(o).max } - "contentMinSize"(o) -> Size { win(o).min } - "contentMaxSize"(o) -> Size { win(o).max } - "setMinSize:"(o, s: Size) { win(o).min = within(o, Rect { at: Point { x: 0.0, y: 0.0 }, size: s }).size; edges(o) } - "setMaxSize:"(o, s: Size) { win(o).max = within(o, Rect { at: Point { x: 0.0, y: 0.0 }, size: s }).size; edges(o) } - "setContentMinSize:"(o, s: Size) { win(o).min = s; edges(o) } - "setContentMaxSize:"(o, s: Size) { win(o).max = s; edges(o) } - "setResizeIncrements:"(_o, _s: Size) {} - "resizeIncrements"(_o) -> Size { Size { w: 1.0, h: 1.0 } } - "setContentResizeIncrements:"(_o, _s: Size) {} - "setAspectRatio:"(_o, _s: Size) {} - "setContentAspectRatio:"(_o, _s: Size) {} - "contentAspectRatio"(_o) -> Size { Size { w: 0.0, h: 0.0 } } - "setMinFullScreenContentSize:"(_o, _s: Size) {} - "setMaxFullScreenContentSize:"(_o, _s: Size) {}
    - "isVisible"(o) -> bool { win(o).seen } - "setIsVisible:"(o, v: bool) { if v { show(o) } else { hide(o) } } - "isKeyWindow"(o) -> bool { KEY == o } - "isMainWindow"(o) -> bool { MAIN == o } - "canBecomeKeyWindow"(o) -> bool { win(o).style & 9 != 0 } - "canBecomeMainWindow"(o) -> bool { win(o).seen && win(o).style & 9 != 0 } - "isMiniaturized"(o) -> bool { win(o).small } - "isZoomed"(o) -> bool { win(o).zoomed } - "isSheet"(o) -> bool { win(o).flags[4] } - "isFloatingPanel"(_o) -> bool { false } - "worksWhenModal"(_o) -> bool { false } - "isModalPanel"(_o) -> bool { false } - "isExcludedFromWindowsMenu"(_o) -> bool { false } - "hasTitleBar"(o) -> bool { win(o).style & 1 != 0 } - "hasCloseBox"(o) -> bool { win(o).style & 2 != 0 } - "isMiniaturizable"(o) -> bool { win(o).style & 4 != 0 } - "isResizable"(o) -> bool { win(o).style & 8 != 0 } - "isZoomable"(o) -> bool { win(o).style & 8 != 0 }
    - "orderFront:"(o, _s: Ref) { raise(o); show(o) } - "orderFrontRegardless"(o) { raise(o); show(o) } - "orderBack:"(o, _s: Ref) { show(o) } - "orderOut:"(o, _s: Ref) { hide(o) } - "orderWindow:relativeTo:"(o, k: isize, _n: isize) { if k == 0 { send!(o, "orderOut:", 0usize => ()) } else { send!(o, "orderFront:", 0usize => ()) } } - "makeKeyAndOrderFront:"(o, s: Ref) { send!(o, "orderFront:", s => ()); send!(o, "makeKeyWindow" => ()) } - "makeKeyWindow"(o) { if send!(o, "canBecomeKeyWindow" => bool) { key(o); if send!(o, "canBecomeMainWindow" => bool) { main(o) } } } - "makeMainWindow"(o) { if send!(o, "canBecomeMainWindow" => bool) { main(o) } }
    - "becomeKeyWindow"(o) { let f = win(o).first; if f != 0 && f != o && responds(f, sel!("becomeKeyWindow")) { send!(f, "becomeKeyWindow" => ()) } news(o, "NSWindowDidBecomeKeyNotification") } - "resignKeyWindow"(o) { let f = win(o).first; if f != 0 && f != o && responds(f, sel!("resignKeyWindow")) { send!(f, "resignKeyWindow" => ()) } news(o, "NSWindowDidResignKeyNotification") } - "becomeMainWindow"(o) { news(o, "NSWindowDidBecomeMainNotification") } - "resignMainWindow"(o) { news(o, "NSWindowDidResignMainNotification") }
    - "firstResponder"(o) -> Ref { win(o).first } - "initialFirstResponder"(o) -> Ref { win(o).start } - "setInitialFirstResponder:"(o, v: Ref) { win(o).start = v; } - "makeFirstResponder:"(o, r: Ref) -> bool { let r = if r == 0 { o } else { r }; let f = win(o).first; if f == r { return true; } if r != o && !send!(r, "acceptsFirstResponder" => bool) { return false; } if f != 0 && f != o && !send!(f, "resignFirstResponder" => bool) { return false; } win(o).first = o; if r != o && !send!(r, "becomeFirstResponder" => bool) { return false; } if win(o).first == o { win(o).first = r; } true } - "acceptsFirstResponder"(_o) -> bool { true } - "selectNextKeyView:"(o, _s: Ref) { turn(o, true) } - "selectPreviousKeyView:"(o, _s: Ref) { turn(o, false) } - "selectKeyViewFollowingView:"(o, v: Ref) { let n = beside(v, true); if n != 0 { send!(o, "makeFirstResponder:", n => bool); } } - "selectKeyViewPrecedingView:"(o, v: Ref) { let n = beside(v, false); if n != 0 { send!(o, "makeFirstResponder:", n => bool); } } - "recalculateKeyViewLoop"(_o) {} - "setAutorecalculatesKeyViewLoop:"(_o, _a: bool) {} - "fieldEditor:forObject:"(o, c: bool, w: Ref) -> Ref { write::field_editor(o, c, w) } - "endEditingFor:"(o, _w: Ref) { send!(o, "makeFirstResponder:", 0usize => bool); } - "setDefaultButtonCell:"(_o, _c: Ref) {} - "defaultButtonCell"(_o) -> Ref { 0 } - "enableKeyEquivalentForDefaultButtonCell"(_o) {} - "disableKeyEquivalentForDefaultButtonCell"(_o) {}
    - "close"(o) { objc_retain(o); news(o, "NSWindowWillCloseNotification"); hide(o); if win(o).frees && !is_kind(o, &NSPanel.class) { objc_autorelease(o); } objc_release(o) } - "performClose:"(o, _s: Ref) { closing(o) }
    // Le voci di menu che sono della finestra: solo quello che lei sa fare.
    - "validateMenuItem:"(o, i: Ref) -> bool { let (a, s) = (send!(i, "action"), win(o).style); if a == sel!("performClose:") { s & 2 != 0 } else if a == sel!("performMiniaturize:") { s & 4 != 0 } else if a == sel!("performZoom:") { s & 8 != 0 } else { true } }
    - "validateUserInterfaceItem:"(o, i: Ref) -> bool { send!(o, "validateMenuItem:", i => bool) }
    - "miniaturize:"(o, _s: Ref) { news(o, "NSWindowWillMiniaturizeNotification"); win(o).small = true; way::small(win(o).pane); news(o, "NSWindowDidMiniaturizeNotification") } - "performMiniaturize:"(o, s: Ref) { send!(o, "miniaturize:", s => ()) } - "deminiaturize:"(o, _s: Ref) { win(o).small = false; news(o, "NSWindowDidDeminiaturizeNotification") } - "zoom:"(o, _s: Ref) { let z = !win(o).zoomed; win(o).zoomed = z; if win(o).pane != 0 { way::zoom(win(o).pane, z) } } - "performZoom:"(o, s: Ref) { send!(o, "zoom:", s => ()) } - "toggleFullScreen:"(o, _s: Ref) { let f = !win(o).full; news(o, if f { "NSWindowWillEnterFullScreenNotification" } else { "NSWindowWillExitFullScreenNotification" }); if win(o).pane != 0 { way::full(win(o).pane, f) } else { win(o).full = f } } - "performWindowDragWithEvent:"(o, _e: Ref) { way::drag(win(o).pane) }
    - "sendEvent:"(o, e: Ref) { deliver(o, e) } - "nextEventMatchingMask:"(o, m: usize) -> Ref { send!(o, "nextEventMatchingMask:untilDate:inMode:dequeue:", m, send!(&raw const found::NSDate as Ref, "distantFuture"), runloop::NSEventTrackingRunLoopMode as *const _ as Ref, true) } - "nextEventMatchingMask:untilDate:inMode:dequeue:"(_o, m: usize, d: Ref, r: Ref, q: bool) -> Ref { send!(app::NSApp, "nextEventMatchingMask:untilDate:inMode:dequeue:", m, d, r, q) } - "postEvent:atStart:"(_o, e: Ref, f: bool) { send!(app::NSApp, "postEvent:atStart:", e, f => ()) } - "currentEvent"(_o) -> Ref { send!(app::NSApp, "currentEvent") } - "discardEventsMatchingMask:beforeEvent:"(_o, m: usize, e: Ref) { send!(app::NSApp, "discardEventsMatchingMask:beforeEvent:", m, e => ()) } - "keyDown:"(o, e: Ref) { let c = win(o).content; if c != 0 && send!(c, "performKeyEquivalent:", e => bool) { return; } match app::ev(e).bare.first() { Some(9) => turn(o, true), Some(0x19) => turn(o, false), Some(0x1B) => cancel(o), _ => {} } } - "performKeyEquivalent:"(o, e: Ref) -> bool { let c = win(o).content; c != 0 && send!(c, "performKeyEquivalent:", e => bool) }
    - "mouseLocationOutsideOfEventStream"(o) -> Point { let (m, c) = (app::mouse(), inner(o).at); Point { x: m.x - c.x, y: m.y - c.y } } - "convertRectToScreen:"(o, r: Rect) -> Rect { let f = win(o).frame.at; r.moved(f.x, f.y) } - "convertRectFromScreen:"(o, r: Rect) -> Rect { let f = win(o).frame.at; r.moved(-f.x, -f.y) } - "convertPointToScreen:"(o, p: Point) -> Point { let f = win(o).frame.at; Point { x: p.x + f.x, y: p.y + f.y } } - "convertPointFromScreen:"(o, p: Point) -> Point { let f = win(o).frame.at; Point { x: p.x - f.x, y: p.y - f.y } } - "convertBaseToScreen:"(o, p: Point) -> Point { send!(o, "convertPointToScreen:", p => Point) } - "convertScreenToBase:"(o, p: Point) -> Point { send!(o, "convertPointFromScreen:", p => Point) } - "convertRectToBacking:"(_o, r: Rect) -> Rect { r } - "convertRectFromBacking:"(_o, r: Rect) -> Rect { r } - "convertPointToBacking:"(_o, r: Point) -> Point { r } - "convertPointFromBacking:"(_o, r: Point) -> Point { r } - "backingAlignedRect:options:"(_o, r: Rect, _p: usize) -> Rect { r.whole() }
    - "display"(o) { let w = win(o); (w.needs, w.dirty) = (true, rect(0.0, 0.0, w.frame.size.w, w.frame.size.h)); commit_one(o) } - "displayIfNeeded"(o) { commit_one(o) } - "setViewsNeedDisplay:"(o, n: bool) { if n { win(o).needs = true } } - "viewsNeedDisplay"(o) -> bool { win(o).needs } - "flushWindow"(o) { commit_one(o) } - "flushWindowIfNeeded"(o) { commit_one(o) } - "disableFlushWindow"(_o) {} - "enableFlushWindow"(_o) {} - "isFlushWindowDisabled"(_o) -> bool { false } - "disableScreenUpdatesUntilFlush"(_o) {} - "setAutodisplay:"(_o, _a: bool) {} - "isAutodisplay"(_o) -> bool { true } - "useOptimizedDrawing:"(_o, _u: bool) {} - "update"(o) { news(o, "NSWindowDidUpdateNotification") } - "layoutIfNeeded"(o) { if win(o).loose { fit::settle(o); } if win(o).content != 0 { arrange(win(o).content) } } - "updateConstraintsIfNeeded"(_o) {} - "visualizeConstraints:"(_o, _c: Ref) {} - "invalidateCursorRectsForView:"(_o, v: Ref) { send!(v, "discardCursorRects" => ()); send!(v, "resetCursorRects" => ()) } - "resetCursorRects"(_o) {} - "enableCursorRects"(_o) {} - "disableCursorRects"(_o) {} - "discardCursorRects"(_o) {} - "areCursorRectsEnabled"(_o) -> bool { true } - "registerForDraggedTypes:"(_o, _t: Ref) {} - "unregisterDraggedTypes"(_o) {} - "print:"(_o, _s: Ref) {}
    - "addChildWindow:ordered:"(o, k: Ref, _w: isize) { let u = win(k).up; if u != 0 { win(u).kids.retain(|x| *x != k); } win(k).up = o; win(o).kids.push(k); if win(k).pane != 0 && win(o).pane != 0 { way::above(win(k).pane, win(o).pane) } } - "removeChildWindow:"(o, k: Ref) { win(o).kids.retain(|x| *x != k); win(k).up = 0 } - "childWindows"(o) -> Ref { listing(win(o).kids.iter().copied()) } - "parentWindow"(o) -> Ref { win(o).up } - "setParentWindow:"(o, p: Ref) { win(o).up = p } - "attachedSheet"(o) -> Ref { win(o).sheet } - "sheetParent"(o) -> Ref { if win(o).flags[4] { win(o).up } else { 0 } } - "sheets"(o) -> Ref { let s = win(o).sheet; if s == 0 { listing([]) } else { listing([s]) } }
    - "beginSheet:completionHandler:"(o, s: Ref, b: usize) { win(o).sheet = s; let k = win(s); (k.up, k.flags[4]) = (o, true); app::ending(s, b); send!(s, "makeKeyAndOrderFront:", 0usize => ()) } - "endSheet:"(o, s: Ref) { send!(o, "endSheet:returnCode:", s, 0isize => ()) } - "endSheet:returnCode:"(o, s: Ref, c: isize) { win(o).sheet = 0; let k = win(s); (k.up, k.flags[4]) = (0, false); hide(s); app::ended(s, c) }
}
class! { NSPanel: NSWindow, 0; - "isFloatingPanel"(o) -> bool { win(o).level > 0 } - "setFloatingPanel:"(o, f: bool) { win(o).level = if f { 3 } else { 0 } } - "becomesKeyOnlyIfNeeded"(o) -> bool { win(o).flags[5] } - "setBecomesKeyOnlyIfNeeded:"(o, b: bool) { win(o).flags[5] = b } - "worksWhenModal"(o) -> bool { win(o).clicks } - "setWorksWhenModal:"(o, w: bool) { win(o).clicks = w } - "canBecomeMainWindow"(_o) -> bool { false } }
/// I tasti passano al comando dopo, o prima.
pub unsafe fn turn(o: Ref, ahead: bool) { let f = win(o).first; let f = write::owner_of(f); let from = if is_kind(f, &NSView.class) { f } else { win(o).content }; let n = if from == 0 { 0 } else { beside(from, ahead) }; if n != 0 && n != f { send!(o, "makeFirstResponder:", n => bool); } }
/// Esc chiude un pannello, se si può chiudere.
pub unsafe fn cancel(o: Ref) { if responds(o, sel!("cancelOperation:")) { send!(o, "cancelOperation:", o => ()) } else if is_kind(o, &NSPanel.class) && win(o).style & 2 != 0 { closing(o) } }
/// Il bottone di chiusura: il delegato può dire di no.
pub unsafe fn closing(o: Ref) { let d = win(o).del; if responds(d, sel!("windowShouldClose:")) { if !send!(d, "windowShouldClose:", o => bool) { return; } } else if responds(o, sel!("windowShouldClose:")) && !send!(o, "windowShouldClose:", o => bool) { return; } send!(o, "close" => ()) }
/// Un evento della finestra va alla vista giusta.
unsafe fn deliver(o: Ref, e: Ref) {
    let k = app::ev(e);
    let w = win(o);
    let at = k.at;
    if matches!(k.kind, 1..=4 | 10 | 11) { w.stale = true; }
    let hit = |o: Ref| { let w = win(o); if w.band > 0.0 && w.belt != 0 && at.y >= inner(o).size.h { let h = send!(w.belt, "hitTest:", at); return if h == 0 { w.belt } else { h }; } let c = w.content; if c == 0 { 0 } else { let h = send!(c, "hitTest:", at); if h == 0 { c } else { h } } };
    // Chi riceve l'evento può chiudere la sua finestra mentre risponde: fino in fondo resta in piedi.
    let firm = |v: Ref| { objc_autorelease(objc_retain(v)); v };
    let first = || firm(if win(o).first == 0 { o } else { win(o).first });
    match k.kind {
        1 | 3 | 25 => {
            let i = match k.kind { 1 => 0, 3 => 1, _ => 2 };
            let v = firm(hit(o));
            if KEY != o && !(is_kind(o, &NSPanel.class) && w.flags[5] && !send!(v, "needsPanelToBecomeKey" => bool)) { send!(o, "makeKeyWindow" => ()); }
            if v == 0 { return; }
            win(o).held[i] = v;
            if i == 0 && win(o).first != v && send!(v, "acceptsFirstResponder" => bool) { send!(o, "makeFirstResponder:", v => bool); }
            match i { 0 => send!(v, "mouseDown:", e => ()), 1 => send!(v, "rightMouseDown:", e => ()), _ => send!(v, "otherMouseDown:", e => ()) }
        }
        2 | 4 | 26 => { let i = match k.kind { 2 => 0, 4 => 1, _ => 2 }; let v = firm(core::mem::take(&mut w.held[i])); if v != 0 { match i { 0 => send!(v, "mouseUp:", e => ()), 1 => send!(v, "rightMouseUp:", e => ()), _ => send!(v, "otherMouseUp:", e => ()) } } }
        6 | 7 | 27 => { let i = match k.kind { 6 => 0, 7 => 1, _ => 2 }; let v = firm(w.held[i]); if v != 0 { match i { 0 => send!(v, "mouseDragged:", e => ()), 1 => send!(v, "rightMouseDragged:", e => ()), _ => send!(v, "otherMouseDragged:", e => ()) } } }
        5 => { track(o, Some(at), e); if win(o).moves { let f = win(o).first; if f != 0 && f != o { send!(f, "mouseMoved:", e => ()) } } }
        9 => track(o, None, e),
        22 => { let v = firm(hit(o)); if v != 0 { send!(v, "scrollWheel:", e => ()) } }
        10 => send!(first(), "keyDown:", e => ()),
        11 => send!(first(), "keyUp:", e => ()),
        12 => send!(first(), "flagsChanged:", e => ()),
        _ => {}
    }
}
/// Le viste una dentro l'altra, per chi cerca un difetto.
#[cfg(feature = "spia")]
pub unsafe fn list(o: Ref, n: usize) { if o == 0 { return; } let v = view(o); let f = v.frame; say!("{:w$}{} {} {} {}x{}{}\n", "", name_of(o), f.at.x, f.at.y, f.size.w, f.size.h, if v.hidden { " nascosta" } else { "" }, w = n * 2); for k in v.kids.clone() { list(k, n + 1); } }
