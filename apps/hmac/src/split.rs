//! Due o più viste con una riga in mezzo che si trascina (`NSSplitView`), e i legami scritti nell'editor fra un comando e un valore
//! (`bind:toObject:withKeyPath:options:`): quando cambia uno cambia l'altro.
use crate::app::{self, NSApp};
use crate::cf::string;
use crate::coll::{self, field, listing};
use crate::found::{auto, int, number, words, Point, Rect, Size};
use crate::knobs::{self, tint};
use crate::menu::LINE;
use crate::nib::Reader;
use crate::objc::*;
use crate::quartz::{ctx, rect};
use crate::view::{bounds, mark, responds, view, NSView};
use crate::*;
use alloc::string::String;
use alloc::vec::Vec;

/// `side`: affiancate; se no una sopra l'altra. `thin`: la riga è un punto solo.
#[derive(Default)]
struct Split { side: bool, thin: bool, del: Ref, name: Ref }
unsafe fn split<'a>(o: Ref) -> &'a mut Split { state::<Split>(o, 4) }
unsafe extern "C" fn gone_split(o: Ref) { objc_release(split(o).name); lose::<Split>(o, 4) }
unsafe fn thick(o: Ref) -> f64 { send!(o, "dividerThickness" => f64) }
/// Lungo quale verso si dividono: posto e misura di un rettangolo in quel verso.
unsafe fn along(o: Ref, r: Rect) -> (f64, f64) { if split(o).side { (r.at.x, r.size.w) } else { (r.at.y, r.size.h) } }
unsafe fn band(o: Ref, at: f64, n: f64) -> Rect { let b = bounds(o).size; if split(o).side { rect(at, 0.0, n, b.h) } else { rect(0.0, at, b.w, n) } }
unsafe fn shown(o: Ref) -> Vec<Ref> { view(o).kids.iter().copied().filter(|k| !view(*k).hidden).collect() }
/// Le parti si dividono lo spazio come prima; se il delegato ne vuole ferma una, cambiano le altre.
unsafe fn share(o: Ref) {
    let (v, d, b) = (shown(o), thick(o), along(o, bounds(o)).1);
    if v.is_empty() { return; }
    let room = (b - d * (v.len() - 1) as f64).max(0.0);
    let was: Vec<f64> = v.iter().map(|&k| along(o, view(k).frame).1).collect();
    let del = split(o).del;
    let mut free: Vec<bool> = v.iter().map(|&k| !responds(del, sel!("splitView:shouldAdjustSizeOfSubview:")) || send!(del, "splitView:shouldAdjustSizeOfSubview:", o, k => bool)).collect();
    let still: f64 = was.iter().zip(&free).filter(|e| !*e.1).map(|e| e.0).sum();
    if !free.contains(&true) || still > room { free.fill(true); }
    let still: f64 = was.iter().zip(&free).filter(|e| !*e.1).map(|e| e.0).sum();
    let (moving, n) = (was.iter().zip(&free).filter(|e| *e.1).map(|e| e.0).sum::<f64>(), free.iter().filter(|f| **f).count() as f64);
    let (mut at, last) = (0.0, v.len() - 1);
    for (i, &k) in v.iter().enumerate() {
        let w = if i == last { b - at } else if !free[i] { was[i] } else { libm::round((room - still) * if moving > 0.0 { was[i] / moving } else { 1.0 / n }) };
        send!(k, "setFrame:", band(o, at, w.max(0.0)) => ());
        at += w + d;
    }
    mark(o, bounds(o));
}
/// Sposta la riga numero `i`: cambiano le due parti ai suoi lati.
unsafe fn slide(o: Ref, i: usize, to: f64) {
    let (v, del) = (shown(o), split(o).del);
    let (Some(&a), Some(&b)) = (v.get(i), v.get(i + 1)) else { return };
    let ((from, _), (bat, bn), d) = (along(o, view(a).frame), along(o, view(b).frame), thick(o));
    let (mut least, mut most) = (from, bat + bn - d);
    if responds(del, sel!("splitView:constrainMinCoordinate:ofSubviewAt:")) { least = send!(del, "splitView:constrainMinCoordinate:ofSubviewAt:", o, least, i => f64); }
    if responds(del, sel!("splitView:constrainMaxCoordinate:ofSubviewAt:")) { most = send!(del, "splitView:constrainMaxCoordinate:ofSubviewAt:", o, most, i => f64); }
    let mut to = libm::round(to.min(most).max(least));
    if responds(del, sel!("splitView:constrainSplitPosition:ofSubviewAt:")) { to = send!(del, "splitView:constrainSplitPosition:ofSubviewAt:", o, to, i => f64); }
    view::report(o, del, "NSSplitViewWillResizeSubviewsNotification");
    send!(a, "setFrame:", band(o, from, (to - from).max(0.0)) => ());
    send!(b, "setFrame:", band(o, to + d, (bat + bn - to - d).max(0.0)) => ());
    mark(o, bounds(o));
    view::report(o, del, "NSSplitViewDidResizeSubviewsNotification");
}
class! { NSSplitView: NSView, 1 dies gone_split;
    - "initWithCoder:"(o, c: Ref) -> Ref { let r = Reader(c); let s = split(o); (s.side, s.thin) = (r.on("NSIsVertical"), r.int("NSDividerStyle") == 2); view::from(o, r); split(o).del = r.get("NSDelegate"); menu::copy(&mut split(o).name, r.get("NSAutosaveName")); o }
    - "isFlipped"(_o) -> bool { true } - "isVertical"(o) -> bool { split(o).side } - "setVertical:"(o, v: bool) { split(o).side = v; share(o) } - "delegate"(o) -> Ref { split(o).del } - "setDelegate:"(o, d: Ref) { split(o).del = d }
    - "dividerStyle"(o) -> isize { if split(o).thin { 2 } else { 1 } } - "setDividerStyle:"(o, s: isize) { split(o).thin = s == 2; share(o) } - "dividerThickness"(o) -> f64 { if split(o).thin { 1.0 } else { 9.0 } } - "dividerColor"(_o) -> Ref { tint(LINE) } - "isPaneSplitter"(_o) -> bool { true } - "setIsPaneSplitter:"(_o, _p: bool) {}
    - "autosaveName"(o) -> Ref { split(o).name } - "setAutosaveName:"(o, n: Ref) { menu::copy(&mut split(o).name, n) } - "arrangedSubviews"(o) -> Ref { send!(o, "subviews") } - "addArrangedSubview:"(o, v: Ref) { send!(o, "addSubview:", v => ()); share(o) } - "insertArrangedSubview:atIndex:"(o, v: Ref, _i: isize) { send!(o, "addSubview:", v => ()); share(o) } - "removeArrangedSubview:"(_o, v: Ref) { send!(v, "removeFromSuperview" => ()) } - "arrangesAllSubviews"(_o) -> bool { true } - "setArrangesAllSubviews:"(_o, _a: bool) {}
    - "adjustSubviews"(o) { share(o) } - "setPosition:ofDividerAtIndex:"(o, p: f64, i: isize) { slide(o, i as usize, p) } - "minPossiblePositionOfDividerAtIndex:"(o, i: isize) -> f64 { shown(o).get(i as usize).map_or(0.0, |&k| along(o, view(k).frame).0) } - "maxPossiblePositionOfDividerAtIndex:"(o, i: isize) -> f64 { shown(o).get(i as usize + 1).map_or(0.0, |&k| { let (a, n) = along(o, view(k).frame); a + n }) }
    - "isSubviewCollapsed:"(o, k: Ref) -> bool { view(k).hidden || along(o, view(k).frame).1 <= 0.0 } - "holdingPriorityForSubviewAtIndex:"(_o, _i: isize) -> f32 { 250.0 } - "setHoldingPriority:forSubviewAtIndex:"(_o, _p: f32, _i: isize) {}
    - "resizeSubviewsWithOldSize:"(o, s: Size) { let d = split(o).del; view::report(o, d, "NSSplitViewWillResizeSubviewsNotification"); if responds(d, sel!("splitView:resizeSubviewsWithOldSize:")) { send!(d, "splitView:resizeSubviewsWithOldSize:", o, s => ()) } else { share(o) } view::report(o, d, "NSSplitViewDidResizeSubviewsNotification") }
    - "drawDividerInRect:"(o, r: Rect) { if let Some(c) = ctx(paint::here()) { c.color(paint::rgba(send!(o, "dividerColor"))); c.fill_rect(if r.size.w > 3.0 && split(o).side { r.inset(libm::floor(r.size.w / 2.0), 0.0) } else if r.size.h > 3.0 && !split(o).side { r.inset(0.0, libm::floor(r.size.h / 2.0)) } else { r }); } }
    - "drawRect:"(o, _r: Rect) { let (v, d) = (shown(o), thick(o)); for k in v.iter().take(v.len().saturating_sub(1)) { let (a, n) = along(o, view(*k).frame); send!(o, "drawDividerInRect:", band(o, a + n, d) => ()); } }
    - "hitTest:"(o, p: Point) -> Ref {
        let v = view(o);
        let q = if v.up != 0 { send!(o, "convertPoint:fromView:", p, v.up => Point) } else { p };
        if v.hidden || !bounds(o).has(q) { return 0; }
        // Vicino alla riga è della riga, anche se è un punto solo.
        if line_at(o, q).is_some() { return o; }
        for &k in v.kids.iter().rev() { let r = send!(k, "hitTest:", q); if r != 0 { return r; } }
        o
    }
    - "mouseDown:"(o, e: Ref) {
        let at = |e: Ref| send!(o, "convertPoint:fromView:", app::ev(e).at, 0usize => Point);
        let p = at(e);
        let Some(i) = line_at(o, p) else { let n = send!(o, "nextResponder"); if n != 0 { send!(n, "mouseDown:", e => ()); } return };
        let pos = |p: Point| if split(o).side { p.x } else { p.y };
        let start = { let (a, n) = along(o, view(shown(o)[i]).frame); a + n };
        let far = send!(&raw const found::NSDate as Ref, "distantFuture");
        loop {
            let e = send!(NSApp, "nextEventMatchingMask:untilDate:inMode:dequeue:", 0x44usize, far, words("NSEventTrackingRunLoopMode"), true);
            if e == 0 || app::ev(e).kind == 2 { return; }
            slide(o, i, start + pos(at(e)) - pos(p));
        }
    }
}
unsafe fn line_at(o: Ref, p: Point) -> Option<usize> { let (v, d, at) = (shown(o), thick(o), if split(o).side { p.x } else { p.y }); let near = if d < 5.0 { 2.0 } else { 0.0 }; (0..v.len().saturating_sub(1)).find(|&i| { let (a, n) = along(o, view(v[i]).frame); at >= a + n - near && at < a + n + d + near }) }

/// Un legame: la cosa `what` di `o` è il valore `path` di `to`. `not`: al contrario; `ear`: chi sente quando cambia.
struct Tie { o: Ref, what: String, to: Ref, path: Ref, opts: Ref, ear: Ref, not: bool }
static mut TIES: Vec<Tie> = Vec::new();
/// Il comando prende il valore.
unsafe fn pull(t: &Tie) {
    let mut v = send!(t.to, "valueForKeyPath:", t.path);
    if v == cf::kCFNull as Ref { v = 0; }
    if v == 0 && t.opts != 0 { v = coll::at(t.opts, "NSNullPlaceholder"); }
    let on = (v != 0 && int(v) != 0) != t.not;
    let o = t.o;
    match &*t.what {
        "value" if is_kind(o, &knobs::NSButton.class) => send!(o, "setState:", on as isize => ()),
        "value" if responds(o, sel!("setObjectValue:")) => send!(o, "setObjectValue:", v => ()),
        "enabled" | "enabled2" => send!(o, "setEnabled:", on => ()), "hidden" | "hidden2" => send!(o, "setHidden:", on => ()), "editable" => send!(o, "setEditable:", on => ()),
        "title" => send!(o, "setTitle:", if v == 0 { words("") } else { v } => ()),
        "selectedIndex" if responds(o, sel!("selectItemAtIndex:")) => send!(o, "selectItemAtIndex:", if v == 0 { -1 } else { int(v) as isize } => ()),
        "selectedTag" if responds(o, sel!("selectItemWithTag:")) => { send!(o, "selectItemWithTag:", int(v) as isize => bool); }
        "selectedTag" if responds(o, sel!("selectCellWithTag:")) => { send!(o, "selectCellWithTag:", int(v) as isize => bool); }
        "selectedValue" if responds(o, sel!("selectItemWithTitle:")) => send!(o, "selectItemWithTitle:", v => ()),
        w => send!(o, "setValue:forKey:", v, words(w) => ()),
    }
}
/// Chi usa il programma ha cambiato il comando: il valore lo segue.
pub unsafe fn push(o: Ref) {
    for i in 0..(*&raw const TIES).len() {
        let Some(t) = (&*&raw const TIES).get(i) else { break };
        if t.o != o { continue; }
        let v = match &*t.what {
            "value" if is_kind(o, &knobs::NSButton.class) => number(((send!(o, "state" => isize) != 0) != t.not) as i64), "value" => send!(o, "objectValue"),
            "selectedIndex" => number(send!(o, "indexOfSelectedItem" => isize) as i64), "selectedTag" => number(send!(o, "selectedTag" => isize) as i64), "selectedValue" => send!(o, "titleOfSelectedItem"), _ => continue,
        };
        send!(t.to, "setValue:forKeyPath:", v, t.path => ());
    }
}
/// Chi se ne va scioglie i suoi legami.
pub unsafe fn free(o: Ref, what: Option<&str>) { while let Some(i) = (*&raw const TIES).iter().position(|t| t.o == o && what.is_none_or(|w| w == t.what)) { let t = (*&raw mut TIES).remove(i); send!(t.to, "removeObserver:forKeyPath:", t.ear, t.path => ()); for r in [t.path, t.opts, t.ear] { objc_release(r); } } }
class! { _HmacEar: NSObject; - "observeValueForKeyPath:ofObject:change:context:"(o, _p: Ref, _a: Ref, _d: Ref, _w: usize) { if let Some(t) = (*&raw const TIES).iter().find(|t| t.ear == o) { pull(t) } } }
more! { NSObject;
    - "bind:toObject:withKeyPath:options:"(o, n: Ref, to: Ref, p: Ref, d: Ref) {
        if to == 0 || p == 0 { return; }
        free(o, Some(&string(n)));
        let ear = notes::new(&_HmacEar);
        let not = d != 0 && { let t = coll::at(d, "NSValueTransformerName"); t != 0 && string(t).starts_with("NSNegate") };
        (*&raw mut TIES).push(Tie { o, what: string(n), to, path: send!(p, "copy"), opts: objc_retain(d), ear, not });
        send!(to, "addObserver:forKeyPath:options:context:", ear, p, 0usize, 0usize => ());
        if let Some(t) = (*&raw const TIES).last() { pull(t) }
    }
    - "unbind:"(o, n: Ref) { free(o, Some(&string(n))) } - "infoForBinding:"(o, n: Ref) -> Ref { let n = string(n); match (*&raw const TIES).iter().find(|t| t.o == o && t.what == n) { Some(t) => send!(&raw const coll::NSDictionary as Ref, "dictionaryWithObjects:forKeys:", listing([t.to, t.path]), listing([words("NSObservedObject"), words("NSObservedKeyPath")])), None => 0 } } - "exposedBindings"(_o) -> Ref { listing([]) } + "exposeBinding:"(_c, _n: Ref) {}
}

// Le preferenze come valori a cui legarsi: `values.nome`. Campo 1: chi le dà col loro nome.
class! { NSController: NSObject; - "commitEditing"(_o) -> bool { true } - "discardEditing"(_o) {} - "isEditing"(_o) -> bool { false } } class! { NSUserDefaultsController: NSController, 1;
    + "sharedUserDefaultsController"(_c) -> Ref { mine() } - "initWithDefaults:initialValues:"(o, _d: Ref, i: Ref) -> Ref { if i != 0 { send!(prefs(), "registerDefaults:", i => ()); } o } - "initWithCoder:"(_o, _c: Ref) -> Ref { objc_retain(mine()) }
    - "defaults"(_o) -> Ref { prefs() } - "values"(o) -> Ref { if field(o, 1) == 0 { coll::write(o, 1, notes::new(&_HmacPrefs)); } field(o, 1) } - "setInitialValues:"(_o, i: Ref) { if i != 0 { send!(prefs(), "registerDefaults:", i => ()); } } - "initialValues"(_o) -> Ref { 0 } - "appliesImmediately"(_o) -> bool { true } - "setAppliesImmediately:"(_o, _a: bool) {} - "hasUnappliedChanges"(_o) -> bool { false } - "save:"(_o, _s: Ref) {} - "revert:"(_o, _s: Ref) {} - "revertToInitialValues:"(_o, _s: Ref) {}
}
unsafe fn mine() -> Ref { static mut ONE: Ref = 0; folder::only(&raw mut ONE, &NSUserDefaultsController) }
unsafe fn prefs() -> Ref { send!(&raw const folder::NSUserDefaults as Ref, "standardUserDefaults") }
class! { _HmacPrefs: NSObject;
    - "valueForKey:"(_o, k: Ref) -> Ref { send!(prefs(), "objectForKey:", k) }
    - "setValue:forKey:"(_o, v: Ref, k: Ref) { let c = mine(); send!(c, "willChangeValueForKey:", words("values") => ()); if v == 0 { send!(prefs(), "removeObjectForKey:", k => ()) } else { send!(prefs(), "setObject:forKey:", v, k => ()) } send!(c, "didChangeValueForKey:", words("values") => ()) }
}
