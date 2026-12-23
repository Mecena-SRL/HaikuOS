//! I comandi di AppKit: bottoni, caselle, scritte, menu a tendina (`NSControl`) e gli avvisi (`NSAlert`), disegnati coi colori di HaikuOS.
//! Sul Mac ognuno ha dentro una «cella» che fa il lavoro; qui la cella di un comando è lui stesso, e risponde alle domande di tutti e due.
use crate::app::NSApp;
use crate::cf::string;
use crate::coll::listing;
use crate::found::{auto, words, Point, Rect, Size};
use crate::menu::{copy, CARD, INK, LIGHT, LINE, NSMenu, PALE, PAPER};
use crate::notes::tell;
use crate::objc::*;
use crate::quartz::{ctx, image, rect, Path, SAME, Seg};
use crate::view::{bounds, mark, view, win, NSView, NSWindow};
use crate::*;
use alloc::vec::Vec;

/// `kind`: 0 si preme, 3 casella, 4 scelta fra più d'uno, 5 a tendina, 9 scritta. `on`: spento, bordo, sfondo, si scrive, si sceglie, una riga
/// sola, stato misto, manda sempre, trasparente.
#[derive(Default)]
struct Knob { text: Ref, rich: Ref, alt: Ref, hint: Ref, font: Ref, color: Ref, back: Ref, image: Ref, key: Ref, value: Ref, shape: Ref, menu: Ref, to: Ref, del: Ref, act: Sel, kind: usize, look: usize, align: usize, cut: usize, size: usize, place: usize, mods: usize, state: isize, pick: isize, pulls: bool, down: bool, on: [bool; 9] }
unsafe fn knob<'a>(o: Ref) -> &'a mut Knob { state::<Knob>(o, 4) }
unsafe extern "C" fn gone_knob(o: Ref) { let k = knob(o); for r in [k.text, k.rich, k.alt, k.hint, k.font, k.color, k.back, k.image, k.key, k.value, k.shape, k.menu] { objc_release(r); } lose::<Knob>(o, 4) }
unsafe fn redo(o: Ref) { mark(o, bounds(o)) }
unsafe fn font(o: Ref) -> Ref { let k = knob(o); if k.font == 0 { k.font = objc_retain(send!(&raw const text::NSFont as Ref, "systemFontOfSize:", 13.0f64)); } k.font }
unsafe fn tint(c: [f64; 4]) -> Ref { send!(&raw const paint::NSColor as Ref, "colorWithSRGBRed:green:blue:alpha:", c[0], c[1], c[2], c[3]) }
/// La scritta coi suoi caratteri, pronta da disegnare.
unsafe fn styled(o: Ref, t: Ref, c: Ref) -> Ref {
    let k = knob(o);
    if k.rich != 0 && t == k.text { return k.rich; }
    let st = auto(notes::new(&paint::NSMutableParagraphStyle));
    send!(st, "setAlignment:", k.align => ());
    let d = send!(&raw const coll::NSDictionary as Ref, "dictionaryWithObjects:forKeys:", listing([font(o), c, st]), listing([words("NSFont"), words("NSColor"), words("NSParagraphStyle")]));
    auto(send!(send!(&raw const text::NSAttributedString as Ref, "alloc"), "initWithString:attributes:", if t == 0 { words("") } else { t }, d))
}
unsafe fn measure(s: Ref, w: f64) -> Size { text::wrap(s, w).iter().fold(Size { w: 0.0, h: 0.0 }, |z, l| Size { w: z.w.max(libm::ceil(l.w)), h: z.h + libm::ceil(l.asc + l.desc) }) }
/// Disegna una scritta nel mezzo dell'altezza di `r`.
unsafe fn label(o: Ref, t: Ref, c: [f64; 4], r: Rect) { let s = styled(o, t, tint(c)); let h = measure(s, if knob(o).on[5] { 1e6 } else { r.size.w }).h; paint::paragraph(s, rect(r.at.x, r.at.y + libm::floor(((r.size.h - h) / 2.0).max(0.0)), r.size.w, h)); }
unsafe fn pill(r: Rect, round: f64, fill: [f64; 4], edge: Option<[f64; 4]>) {
    let Some(k) = ctx(paint::here()) else { return };
    let mut q = Path::default();
    q.round(SAME, r, round.min(r.size.w / 2.0), round.min(r.size.h / 2.0));
    k.color(fill); k.fill_path(&q);
    if let Some(e) = edge { k.color(e); k.stroke_path(&q, 1.0); }
}
unsafe fn strokes(v: &[(f64, f64)], c: [f64; 4], w: f64) { let Some(k) = ctx(paint::here()) else { return }; k.color(c); let q = Path(v.iter().enumerate().map(|(i, &(x, y))| if i == 0 { Seg::M(Point { x, y }) } else { Seg::L(Point { x, y }) }).collect()); k.stroke_path(&q, w) }
/// Il comando ha qualcosa da dire a chi lo ascolta.
unsafe fn act(o: Ref) -> bool { let k = knob(o); k.act != 0 && send!(o, "sendAction:to:", k.act, k.to => bool) }
/// Segue il puntatore finché il bottone è giù; vero se è tornato su dentro il comando.
unsafe fn track(o: Ref) -> bool {
    let far = send!(&raw const found::NSDate as Ref, "distantFuture");
    let mode = words("NSEventTrackingRunLoopMode");
    let mut inside = true;
    loop {
        if knob(o).down != inside { knob(o).down = inside; redo(o); }
        let e = send!(NSApp, "nextEventMatchingMask:untilDate:inMode:dequeue:", 0x44usize, far, mode, true);
        if e == 0 { return false; }
        inside = bounds(o).has(send!(o, "convertPoint:fromView:", app::ev(e).at, 0usize => Point));
        if app::ev(e).kind == 2 { break; }
    }
    knob(o).down = false;
    redo(o);
    inside
}
/// Premuto: cambia stato, spegne le altre scelte del suo gruppo e lo dice.
unsafe fn press(o: Ref) {
    let k = knob(o);
    if k.on[0] { return; }
    match k.kind {
        3 | 1 | 2 | 6 => k.state = if k.state != 0 { 0 } else { 1 },
        4 => { for s in view(view(o).up).kids.clone() { if s != o && is_kind(s, &NSButton.class) && knob(s).kind == 4 && knob(s).act == k.act { knob(s).state = 0; redo(s); } } k.state = 1; }
        _ => {}
    }
    redo(o);
    objc_retain(o); act(o); objc_release(o);
}

class! { NSControl: NSView, 1 dies gone_knob;
    + "cellClass"(_c) -> Ref { &raw const NSControl as Ref } + "setCellClass:"(_c, _k: Ref) {}
    - "isFlipped"(_o) -> bool { true } - "cell"(o) -> Ref { o } - "setCell:"(_o, _c: Ref) {} - "selectedCell"(o) -> Ref { o } - "controlView"(o) -> Ref { o } - "acceptsFirstMouse:"(_o, _e: Ref) -> bool { false }
    - "target"(o) -> Ref { knob(o).to } - "setTarget:"(o, t: Ref) { knob(o).to = t } - "action"(o) -> Sel { knob(o).act } - "setAction:"(o, s: Sel) { knob(o).act = s }
    - "sendAction:to:"(o, s: Sel, t: Ref) -> bool { send!(NSApp, "sendAction:to:from:", s, t, o => bool) } - "sendActionOn:"(_o, m: usize) -> usize { m } - "performClick:"(o, _s: Ref) { press(o) } - "isContinuous"(o) -> bool { knob(o).on[7] } - "setContinuous:"(o, c: bool) { knob(o).on[7] = c }
    - "isEnabled"(o) -> bool { !knob(o).on[0] } - "setEnabled:"(o, e: bool) { if knob(o).on[0] == e { knob(o).on[0] = !e; redo(o); } } - "isHighlighted"(o) -> bool { knob(o).down } - "setHighlighted:"(o, h: bool) { knob(o).down = h; redo(o) } - "highlight:"(o, h: bool) { knob(o).down = h; redo(o) }
    - "stringValue"(o) -> Ref { let k = knob(o); if k.text == 0 { words("") } else { k.text } } - "setStringValue:"(o, t: Ref) { let k = knob(o); copy(&mut k.text, t); objc_storeStrong(&mut k.rich, 0); redo(o) }
    - "attributedStringValue"(o) -> Ref { styled(o, knob(o).text, send!(o, "textColor")) } - "setAttributedStringValue:"(o, t: Ref) { let k = knob(o); copy(&mut k.text, if t == 0 { 0 } else { send!(t, "string") }); copy(&mut k.rich, t); redo(o) }
    - "objectValue"(o) -> Ref { let k = knob(o); if k.value != 0 { k.value } else { send!(o, "stringValue") } } - "setObjectValue:"(o, v: Ref) { let f = knob(o).shape; let t = if v == 0 { 0 } else if f != 0 { send!(f, "stringForObjectValue:", v) } else if is_kind(v, &found::NSString.class) { v } else { send!(v, "description") }; send!(o, "setStringValue:", t => ()); objc_storeStrong(&mut knob(o).value, v) }
    - "formatter"(o) -> Ref { knob(o).shape } - "setFormatter:"(o, f: Ref) { objc_storeStrong(&mut knob(o).shape, f) } - "representedObject"(o) -> Ref { knob(o).value } - "setRepresentedObject:"(o, v: Ref) { objc_storeStrong(&mut knob(o).value, v) }
    - "intValue"(o) -> i32 { send!(send!(o, "stringValue"), "intValue" => i32) } - "integerValue"(o) -> isize { send!(send!(o, "stringValue"), "integerValue" => isize) } - "doubleValue"(o) -> f64 { send!(send!(o, "stringValue"), "doubleValue" => f64) } - "floatValue"(o) -> f32 { send!(o, "doubleValue" => f64) as f32 }
    - "setIntValue:"(o, v: i32) { send!(o, "setStringValue:", words(&alloc::format!("{v}")) => ()) } - "setIntegerValue:"(o, v: isize) { send!(o, "setStringValue:", words(&alloc::format!("{v}")) => ()) } - "setDoubleValue:"(o, v: f64) { send!(o, "setStringValue:", words(&alloc::format!("{v}")) => ()) } - "setFloatValue:"(o, v: f32) { send!(o, "setStringValue:", words(&alloc::format!("{v}")) => ()) }
    - "takeStringValueFrom:"(o, s: Ref) { send!(o, "setStringValue:", send!(s, "stringValue") => ()) } - "takeIntValueFrom:"(o, s: Ref) { send!(o, "setIntValue:", send!(s, "intValue" => i32) => ()) } - "takeDoubleValueFrom:"(o, s: Ref) { send!(o, "setDoubleValue:", send!(s, "doubleValue" => f64) => ()) } - "takeObjectValueFrom:"(o, s: Ref) { send!(o, "setObjectValue:", send!(s, "objectValue") => ()) }
    - "font"(o) -> Ref { font(o) } - "setFont:"(o, f: Ref) { objc_storeStrong(&mut knob(o).font, f); redo(o) } - "alignment"(o) -> usize { knob(o).align } - "setAlignment:"(o, a: usize) { knob(o).align = a; redo(o) } - "lineBreakMode"(o) -> usize { knob(o).cut } - "setLineBreakMode:"(o, m: usize) { let k = knob(o); (k.cut, k.on[5]) = (m, m >= 2) }
    - "usesSingleLineMode"(o) -> bool { knob(o).on[5] } - "setUsesSingleLineMode:"(o, u: bool) { knob(o).on[5] = u } - "wraps"(o) -> bool { !knob(o).on[5] } - "setWraps:"(o, w: bool) { knob(o).on[5] = !w } - "setScrollable:"(_o, _s: bool) {} - "setTruncatesLastVisibleLine:"(_o, _s: bool) {} - "setSendsActionOnEndEditing:"(_o, _s: bool) {} - "setBaseWritingDirection:"(_o, _s: isize) {} - "baseWritingDirection"(_o) -> isize { 0 } - "setAllowsExpansionToolTips:"(_o, _s: bool) {}
    - "controlSize"(o) -> usize { knob(o).size } - "setControlSize:"(o, s: usize) { knob(o).size = s } - "cellSize"(o) -> Size { send!(o, "intrinsicContentSize" => Size) } - "cellSizeForBounds:"(o, _r: Rect) -> Size { send!(o, "intrinsicContentSize" => Size) } - "sizeThatFits:"(o, _s: Size) -> Size { send!(o, "intrinsicContentSize" => Size) } - "fittingSize"(o) -> Size { send!(o, "intrinsicContentSize" => Size) }
    - "sizeToFit"(o) { let s = send!(o, "intrinsicContentSize" => Size); send!(o, "setFrameSize:", s => ()) } - "invalidateIntrinsicContentSize"(_o) {} - "invalidateIntrinsicContentSizeForCell:"(_o, _c: Ref) {} - "updateCell:"(o, _c: Ref) { redo(o) } - "updateCellInside:"(o, _c: Ref) { redo(o) } - "validateEditing"(_o) {} - "abortEditing"(_o) -> bool { false } - "currentEditor"(_o) -> Ref { 0 } - "refusesFirstResponder"(_o) -> bool { true } - "setRefusesFirstResponder:"(_o, _r: bool) {}
    - "textColor"(o) -> Ref { let k = knob(o); if k.color != 0 { k.color } else { tint(if k.on[0] { PALE } else { INK }) } } - "setTextColor:"(o, c: Ref) { objc_storeStrong(&mut knob(o).color, c); redo(o) } - "backgroundColor"(o) -> Ref { let k = knob(o); if k.back != 0 { k.back } else { tint(CARD) } } - "setBackgroundColor:"(o, c: Ref) { objc_storeStrong(&mut knob(o).back, c); redo(o) } - "backgroundStyle"(_o) -> isize { 0 } - "setBackgroundStyle:"(_o, _s: isize) {}
    - "image"(o) -> Ref { knob(o).image } - "setImage:"(o, i: Ref) { objc_storeStrong(&mut knob(o).image, i); redo(o) } - "isBordered"(o) -> bool { knob(o).on[1] } - "setBordered:"(o, b: bool) { knob(o).on[1] = b; redo(o) } - "isBezeled"(o) -> bool { knob(o).on[1] } - "setBezeled:"(o, b: bool) { knob(o).on[1] = b; redo(o) } - "bezelStyle"(o) -> usize { knob(o).look } - "setBezelStyle:"(o, s: usize) { knob(o).look = s }
    - "state"(o) -> isize { knob(o).state } - "setState:"(o, s: isize) { if knob(o).state != s { knob(o).state = s; redo(o); } } - "setNextState"(o) { let s = (knob(o).state == 0) as isize; send!(o, "setState:", s => ()) } - "allowsMixedState"(o) -> bool { knob(o).on[6] } - "setAllowsMixedState:"(o, a: bool) { knob(o).on[6] = a }
}
unsafe fn made(c: Ref, title: Ref, kind: usize, to: Ref, act: Sel) -> Ref { let b = auto(send!(c, "new")); send!(b, "setButtonType:", kind => ()); send!(b, "setTitle:", title => ()); (knob(b).to, knob(b).act) = (to, act); send!(b, "sizeToFit" => ()); b }
class! { NSButton: NSControl, 0;
    + "buttonWithTitle:target:action:"(c, t: Ref, o: Ref, s: Sel) -> Ref { made(c, t, 7, o, s) } + "checkboxWithTitle:target:action:"(c, t: Ref, o: Ref, s: Sel) -> Ref { made(c, t, 3, o, s) } + "radioButtonWithTitle:target:action:"(c, t: Ref, o: Ref, s: Sel) -> Ref { made(c, t, 4, o, s) } + "buttonWithImage:target:action:"(c, i: Ref, o: Ref, s: Sel) -> Ref { let b = made(c, 0, 7, o, s); send!(b, "setImage:", i => ()); send!(b, "sizeToFit" => ()); b }
    - "initWithFrame:"(o, r: Rect) -> Ref { view(o).frame = r; let k = knob(o); (k.on[1], k.on[5], k.align) = (true, true, 2); copy(&mut k.text, words("Button")); o }
    - "title"(o) -> Ref { send!(o, "stringValue") } - "setTitle:"(o, t: Ref) { let k = knob(o); copy(&mut k.text, t); objc_storeStrong(&mut k.rich, 0); redo(o) } - "alternateTitle"(o) -> Ref { knob(o).alt } - "setAlternateTitle:"(o, t: Ref) { copy(&mut knob(o).alt, t) } - "attributedTitle"(o) -> Ref { send!(o, "attributedStringValue") } - "setAttributedTitle:"(o, t: Ref) { send!(o, "setAttributedStringValue:", t => ()) } - "alternateImage"(_o) -> Ref { 0 } - "setAlternateImage:"(_o, _i: Ref) {}
    - "setButtonType:"(o, k: usize) { let b = knob(o); b.kind = match k { 0 | 5 | 7 => 0, k => k }; if matches!(k, 3 | 4) { b.align = 0; b.on[1] = false; } redo(o) } - "imagePosition"(o) -> usize { knob(o).place } - "setImagePosition:"(o, p: usize) { knob(o).place = p; redo(o) } - "imageScaling"(_o) -> usize { 0 } - "setImageScaling:"(_o, _s: usize) {} - "imageHugsTitle"(_o) -> bool { true } - "setImageHugsTitle:"(_o, _s: bool) {}
    - "isTransparent"(o) -> bool { knob(o).on[8] } - "setTransparent:"(o, t: bool) { knob(o).on[8] = t; redo(o) } - "showsBorderOnlyWhileMouseInside"(_o) -> bool { false } - "setShowsBorderOnlyWhileMouseInside:"(_o, _s: bool) {} - "setHighlightsBy:"(_o, _s: usize) {} - "setShowsStateBy:"(_o, _s: usize) {} - "setSound:"(_o, _s: Ref) {} - "setHasDestructiveAction:"(_o, _s: bool) {} - "setBezelColor:"(_o, _s: Ref) {} - "setContentTintColor:"(_o, _s: Ref) {} - "setPeriodicDelay:interval:"(_o, _a: f32, _b: f32) {} - "setGradientType:"(_o, _g: usize) {}
    - "keyEquivalent"(o) -> Ref { let k = knob(o).key; if k == 0 { words("") } else { k } } - "setKeyEquivalent:"(o, k: Ref) { copy(&mut knob(o).key, k); redo(o) } - "keyEquivalentModifierMask"(o) -> usize { knob(o).mods } - "setKeyEquivalentModifierMask:"(o, m: usize) { knob(o).mods = m }
    - "performKeyEquivalent:"(o, e: Ref) -> bool { let (k, e) = (knob(o), app::ev(e)); if k.on[0] || k.key == 0 || view(o).hidden { return false; } let t = string(k.key); let hit = !t.is_empty() && alloc::string::String::from_utf16_lossy(&e.bare) == t && e.mods & 0x1C0000 == k.mods & 0x1C0000; if hit { press(o); } hit }
    - "mouseDown:"(o, _e: Ref) { if !knob(o).on[0] && track(o) { press(o); } }
    - "intrinsicContentSize"(o) -> Size {
        let k = knob(o);
        let t = if k.place == 1 { Size { w: 0.0, h: 0.0 } } else { measure(styled(o, k.text, tint(INK)), 1e6) };
        let i = if k.image == 0 { t } else { let i = send!(k.image, "size" => Size); Size { w: i.w + if t.w > 0.0 { t.w + 6.0 } else { 0.0 }, h: i.h.max(t.h) } };
        match k.kind { 3 | 4 => Size { w: i.w + 24.0, h: i.h.max(18.0) }, _ if !k.on[1] => i, _ => Size { w: (i.w + 28.0).max(64.0), h: i.h.max(16.0) + 12.0 } }
    }
    - "drawRect:"(o, _r: Rect) {
        let (k, b) = (knob(o), bounds(o));
        if k.on[8] { return; }
        let mid = b.size.h / 2.0;
        if matches!(k.kind, 3 | 4) {
            let (r, on) = (rect(2.0, libm::floor(mid) - 7.5, 15.0, 15.0), k.state != 0);
            pill(r, if k.kind == 3 { 4.0 } else { 7.5 }, if on { if k.on[0] { PALE } else { LIGHT } } else if k.down { LINE } else { CARD }, if on { None } else { Some(PALE) });
            if on { if k.kind == 4 { pill(r.inset(5.0, 5.0), 2.5, CARD, None) } else if k.state < 0 { strokes(&[(6.0, r.at.y + 7.5), (13.0, r.at.y + 7.5)], CARD, 1.8) } else { strokes(&[(5.5, r.at.y + 7.5), (8.5, r.at.y + 10.5), (13.5, r.at.y + 4.5)], CARD, 1.8) } }
            return label(o, k.text, if k.on[0] { PALE } else { INK }, rect(23.0, 0.0, b.size.w - 23.0, b.size.h));
        }
        let main = k.key != 0 && string(k.key) == "\r" && !k.on[0];
        let lit = k.kind != 0 && k.kind != 5 && k.state != 0;
        if k.on[1] {
            let h = b.size.h.min(28.0);
            let r = rect(0.5, libm::floor(mid - h / 2.0) + 0.5, b.size.w - 1.0, h - 1.0);
            pill(r, if k.kind == 5 { 7.0 } else { h / 2.0 }, if main { if k.down { [0.12, 0.27, 0.72, 1.0] } else { LIGHT } } else if k.down || lit { LINE } else { CARD }, if main { None } else { Some(LINE) });
        }
        let ink = if main { CARD } else if k.on[0] { PALE } else { INK };
        let mut r = b.inset(if k.on[1] { 10.0 } else { 0.0 }, 0.0);
        if k.kind == 5 { r = rect(12.0, 0.0, b.size.w - 36.0, b.size.h); let x = b.size.w - 16.0; strokes(&[(x - 4.0, mid - 2.0), (x, mid + 2.0), (x + 4.0, mid - 2.0)], ink, 1.5); }
        if k.image != 0 {
            let z = send!(k.image, "size" => Size);
            let alone = k.place == 1 || k.text == 0 || string(k.text).is_empty();
            let at = rect(if alone { (b.size.w - z.w) / 2.0 } else { r.at.x }, (b.size.h - z.h) / 2.0, z.w, z.h);
            if let (Some(c), Some(g)) = (ctx(paint::here()), image(paint::bits(k.image))) { let part = rect(0.0, 0.0, g.w as f64, g.h as f64); c.image(at, g, part, true); }
            if alone { return; }
            r = rect(r.at.x + z.w + 6.0, 0.0, r.size.w - z.w - 6.0, b.size.h);
        }
        if !r.null() && k.place != 1 { label(o, k.text, ink, r) }
    }
}
/// Quello che mostra una tendina: la voce scelta, o la prima se è un menu di azioni.
unsafe fn shown(o: Ref) { let k = knob(o); let i = send!(k.menu, "itemAtIndex:", if k.pulls { 0 } else { k.pick }); let t = if i == 0 { 0 } else { send!(i, "title") }; copy(&mut k.text, t); redo(o) }
unsafe fn choose(o: Ref, n: isize) { let k = knob(o); let old = send!(k.menu, "itemAtIndex:", k.pick); if old != 0 { send!(old, "setState:", 0isize => ()) } let i = send!(k.menu, "itemAtIndex:", n); k.pick = if i == 0 { -1 } else { n }; if i != 0 && !k.pulls { send!(i, "setState:", 1isize => ()) } shown(o) }
unsafe fn entry(o: Ref, t: Ref, at: isize) {
    let m = knob(o).menu;
    // Due voci con lo stesso nome non ci stanno: la nuova prende il posto della vecchia.
    let old = send!(m, "indexOfItemWithTitle:", t => isize);
    if old >= 0 && !string(t).is_empty() { send!(o, "removeItemAtIndex:", old => ()) }
    let n = send!(m, "numberOfItems" => isize);
    send!(m, "insertItemWithTitle:action:keyEquivalent:atIndex:", t, sel!("_popped:"), words(""), at.min(n));
    let i = send!(m, "itemAtIndex:", at.min(n));
    send!(i, "setTarget:", o => ());
    if knob(o).pick < 0 && !knob(o).pulls { choose(o, 0) } else { shown(o) }
}
class! { NSPopUpButton: NSButton, 0;
    - "initWithFrame:"(o, r: Rect) -> Ref { send!(o, "initWithFrame:pullsDown:", r, false) }
    - "initWithFrame:pullsDown:"(o, r: Rect, p: bool) -> Ref { view(o).frame = r; let k = knob(o); (k.kind, k.on[1], k.on[5], k.pick, k.pulls) = (5, true, true, -1, p); k.menu = send!(&raw const NSMenu as Ref, "new"); send!(k.menu, "setAutoenablesItems:", false => ()); o }
    - "menu"(o) -> Ref { knob(o).menu } - "setMenu:"(o, m: Ref) { objc_storeStrong(&mut knob(o).menu, m); for i in coll::things(send!(m, "itemArray")) { if send!(i, "action" => Sel) == 0 { send!(i, "setAction:", sel!("_popped:") => ()); send!(i, "setTarget:", o => ()); } } choose(o, 0) } - "pullsDown"(o) -> bool { knob(o).pulls } - "setPullsDown:"(o, p: bool) { knob(o).pulls = p; shown(o) } - "autoenablesItems"(o) -> bool { send!(knob(o).menu, "autoenablesItems" => bool) } - "setAutoenablesItems:"(o, a: bool) { send!(knob(o).menu, "setAutoenablesItems:", a => ()) } - "preferredEdge"(_o) -> usize { 1 } - "setPreferredEdge:"(_o, _e: usize) {} - "setArrowPosition:"(_o, _e: usize) {} - "setUsesItemFromMenu:"(_o, _e: bool) {} - "setAltersStateOfSelectedItem:"(_o, _e: bool) {}
    - "addItemWithTitle:"(o, t: Ref) { entry(o, t, isize::MAX) } - "addItemsWithTitles:"(o, l: Ref) { for t in coll::things(l) { entry(o, t, isize::MAX) } } - "insertItemWithTitle:atIndex:"(o, t: Ref, n: isize) { entry(o, t, n) } - "removeItemWithTitle:"(o, t: Ref) { let n = send!(o, "indexOfItemWithTitle:", t => isize); if n >= 0 { send!(o, "removeItemAtIndex:", n => ()) } } - "removeItemAtIndex:"(o, n: isize) { let p = knob(o).pick; send!(knob(o).menu, "removeItemAtIndex:", n => ()); choose(o, if p > n { p - 1 } else if p == n { 0 } else { p }) } - "removeAllItems"(o) { send!(knob(o).menu, "removeAllItems" => ()); knob(o).pick = -1; shown(o) }
    - "itemArray"(o) -> Ref { send!(knob(o).menu, "itemArray") } - "numberOfItems"(o) -> isize { send!(knob(o).menu, "numberOfItems" => isize) } - "itemAtIndex:"(o, n: isize) -> Ref { send!(knob(o).menu, "itemAtIndex:", n) } - "itemTitleAtIndex:"(o, n: isize) -> Ref { let i = send!(knob(o).menu, "itemAtIndex:", n); if i == 0 { words("") } else { send!(i, "title") } } - "itemTitles"(o) -> Ref { listing(coll::things(send!(o, "itemArray")).into_iter().map(|i| send!(i, "title")).collect::<Vec<_>>()) } - "lastItem"(o) -> Ref { let n = send!(o, "numberOfItems" => isize); send!(o, "itemAtIndex:", n - 1) }
    - "itemWithTitle:"(o, t: Ref) -> Ref { let n = send!(o, "indexOfItemWithTitle:", t => isize); send!(o, "itemAtIndex:", n) } - "indexOfItem:"(o, i: Ref) -> isize { send!(knob(o).menu, "indexOfItem:", i => isize) } - "indexOfItemWithTitle:"(o, t: Ref) -> isize { send!(knob(o).menu, "indexOfItemWithTitle:", t => isize) } - "indexOfItemWithTag:"(o, t: isize) -> isize { send!(knob(o).menu, "indexOfItemWithTag:", t => isize) } - "indexOfItemWithRepresentedObject:"(o, t: Ref) -> isize { send!(knob(o).menu, "indexOfItemWithRepresentedObject:", t => isize) }
    - "selectedItem"(o) -> Ref { send!(o, "itemAtIndex:", knob(o).pick) } - "indexOfSelectedItem"(o) -> isize { knob(o).pick } - "titleOfSelectedItem"(o) -> Ref { let i = send!(o, "selectedItem"); if i == 0 { 0 } else { send!(i, "title") } } - "selectedTag"(o) -> isize { let i = send!(o, "selectedItem"); if i == 0 { -1 } else { send!(i, "tag" => isize) } } - "synchronizeTitleAndSelectedItem"(o) { shown(o) }
    - "selectItem:"(o, i: Ref) { let n = if i == 0 { -1 } else { send!(o, "indexOfItem:", i => isize) }; choose(o, n) } - "selectItemAtIndex:"(o, n: isize) { choose(o, n) } - "selectItemWithTitle:"(o, t: Ref) { let n = send!(o, "indexOfItemWithTitle:", t => isize); choose(o, n) } - "selectItemWithTag:"(o, t: isize) -> bool { let n = send!(o, "indexOfItemWithTag:", t => isize); if n >= 0 { choose(o, n) } n >= 0 }
    - "setTitle:"(o, t: Ref) { if knob(o).pulls { let i = send!(o, "itemAtIndex:", 0isize); if i != 0 { send!(i, "setTitle:", t => ()) } shown(o) } else { entry(o, t, isize::MAX); send!(o, "selectItemWithTitle:", t => ()) } }
    - "_popped:"(o, i: Ref) { choose(o, send!(o, "indexOfItem:", i => isize)); act(o); }
    - "mouseDown:"(o, _e: Ref) { let k = knob(o); if k.on[0] { return; } tell("NSPopUpButtonWillPopUpNotification", o, 0); send!(k.menu, "setMinimumWidth:", bounds(o).size.w => ()); let i = if k.pulls { 0 } else { send!(o, "selectedItem") }; send!(k.menu, "popUpMenuPositioningItem:atLocation:inView:", i, Point { x: 0.0, y: if k.pulls { bounds(o).size.h } else { 0.0 } }, o => bool); } - "performClick:"(o, _s: Ref) { send!(o, "mouseDown:", 0usize => ()) }
    - "intrinsicContentSize"(o) -> Size { let v = coll::things(send!(o, "itemArray")); let w = v.into_iter().map(|i| measure(styled(o, send!(i, "title"), tint(INK)), 1e6).w).fold(40.0, f64::max); Size { w: w + 48.0, h: 28.0 } }
}
class! { NSTextField: NSControl, 0;
    + "labelWithString:"(c, t: Ref) -> Ref { let f = auto(send!(c, "new")); let k = knob(f); (k.on[1], k.on[2], k.on[3], k.on[5]) = (false, false, false, true); send!(f, "setStringValue:", t => ()); send!(f, "sizeToFit" => ()); f } + "wrappingLabelWithString:"(c, t: Ref) -> Ref { let f = send!(c, "labelWithString:", t); knob(f).on[5] = false; f } + "labelWithAttributedString:"(c, t: Ref) -> Ref { let f = send!(c, "labelWithString:", 0usize); send!(f, "setAttributedStringValue:", t => ()); send!(f, "sizeToFit" => ()); f } + "textFieldWithString:"(c, t: Ref) -> Ref { let f = auto(send!(c, "new")); send!(f, "setStringValue:", t => ()); f }
    - "initWithFrame:"(o, r: Rect) -> Ref { view(o).frame = r; let k = knob(o); k.kind = 9; (k.on[1], k.on[2], k.on[3], k.on[4]) = (true, true, true, true); o }
    - "isEditable"(o) -> bool { knob(o).on[3] } - "setEditable:"(o, e: bool) { knob(o).on[3] = e } - "isSelectable"(o) -> bool { knob(o).on[4] } - "setSelectable:"(o, e: bool) { knob(o).on[4] = e } - "drawsBackground"(o) -> bool { knob(o).on[2] } - "setDrawsBackground:"(o, e: bool) { knob(o).on[2] = e; redo(o) } - "placeholderString"(o) -> Ref { knob(o).hint } - "setPlaceholderString:"(o, t: Ref) { copy(&mut knob(o).hint, t); redo(o) } - "delegate"(o) -> Ref { knob(o).del } - "setDelegate:"(o, d: Ref) { knob(o).del = d }
    - "maximumNumberOfLines"(o) -> isize { knob(o).on[5] as isize } - "setMaximumNumberOfLines:"(o, n: isize) { knob(o).on[5] = n == 1 } - "preferredMaxLayoutWidth"(o) -> f64 { f64::from_bits(knob(o).mods as u64) } - "setPreferredMaxLayoutWidth:"(o, w: f64) { knob(o).mods = w.to_bits() as usize } - "selectText:"(_o, _s: Ref) {} - "setAllowsEditingTextAttributes:"(_o, _s: bool) {} - "setImportsGraphics:"(_o, _s: bool) {}
    - "intrinsicContentSize"(o) -> Size { let k = knob(o); let most = f64::from_bits(k.mods as u64); let s = measure(send!(o, "attributedStringValue"), if most > 0.0 && !k.on[5] { most } else { 1e6 }); let e = if k.on[1] { 6.0 } else { 0.0 }; Size { w: s.w + 4.0 + e, h: s.h.max(16.0) + e } }
    - "drawRect:"(o, _r: Rect) {
        let (k, b) = (knob(o), bounds(o));
        if k.on[1] { pill(b.inset(0.5, 0.5), 5.0, CARD, Some(PALE)) } else if k.on[2] && k.back != 0 { if let Some(c) = ctx(paint::here()) { c.color(paint::rgba(k.back)); c.fill_rect(b); } }
        let r = b.inset(if k.on[1] { 6.0 } else { 2.0 }, 0.0);
        if r.null() { return; }
        if (k.text == 0 || string(k.text).is_empty()) && k.hint != 0 { return label(o, k.hint, PALE, r); }
        let s = styled(o, k.text, send!(o, "textColor"));
        let h = measure(s, if k.on[5] { 1e6 } else { r.size.w }).h;
        paint::paragraph(s, rect(r.at.x, if k.on[1] { libm::floor(((b.size.h - h) / 2.0).max(0.0)) } else { 0.0 }, r.size.w, h.max(b.size.h)))
    }
}

// Un avviso: una finestra piccola con l'icona, due testi e i bottoni, da destra. Campi: 1 il titolo, 2 il testo, 3 l'icona, 4 i bottoni, 5 la
/// vista in più, 6 la finestra, 7 il delegato, 8 lo stile.
class! { NSAlert: NSObject, 8 dies gone_alert;
    + "alertWithError:"(c, e: Ref) -> Ref { let a = auto(send!(c, "new")); send!(a, "setMessageText:", send!(e, "localizedDescription") => ()); a }
    + "alertWithMessageText:defaultButton:alternateButton:otherButton:informativeTextWithFormat:"(c, t: Ref, x: Ref, y: Ref, z: Ref, f: Ref) -> Ref { let a = auto(send!(c, "new")); send!(a, "setMessageText:", t => ()); send!(a, "setInformativeText:", f => ()); for b in [if x == 0 { words("OK") } else { x }, y, z] { if b != 0 { send!(a, "addButtonWithTitle:", b); } } a }
    - "init"(o) -> Ref { coll::write(o, 4, send!(&raw const coll::NSMutableArray as Ref, "new")); o } - "messageText"(o) -> Ref { coll::field(o, 1) } - "setMessageText:"(o, t: Ref) { coll::keep(o, 1, t) } - "informativeText"(o) -> Ref { coll::field(o, 2) } - "setInformativeText:"(o, t: Ref) { coll::keep(o, 2, t) } - "icon"(o) -> Ref { coll::field(o, 3) } - "setIcon:"(o, i: Ref) { coll::keep(o, 3, i) } - "buttons"(o) -> Ref { coll::field(o, 4) } - "accessoryView"(o) -> Ref { coll::field(o, 5) } - "setAccessoryView:"(o, v: Ref) { coll::keep(o, 5, v) } - "window"(o) -> Ref { dress(o); coll::field(o, 6) }
    - "delegate"(o) -> Ref { coll::field(o, 7) } - "setDelegate:"(o, d: Ref) { coll::write(o, 7, d) } - "alertStyle"(o) -> usize { coll::field(o, 8) } - "setAlertStyle:"(o, s: usize) { coll::write(o, 8, s) } - "showsHelp"(_o) -> bool { false } - "setShowsHelp:"(_o, _s: bool) {} - "setHelpAnchor:"(_o, _s: Ref) {} - "showsSuppressionButton"(_o) -> bool { false } - "setShowsSuppressionButton:"(_o, _s: bool) {} - "suppressionButton"(_o) -> Ref { 0 }
    - "addButtonWithTitle:"(o, t: Ref) -> Ref {
        let l = coll::field(o, 4);
        let n = send!(l, "count" => isize);
        let b = made(&raw const NSButton as Ref, t, 7, o, sel!("_ended:"));
        view(b).tag = 1000 + n;
        let name = string(t);
        if n == 0 { send!(b, "setKeyEquivalent:", words("\r") => ()) } else if ["Cancel", "Annulla", "Annuler", "Abbrechen", "Cancelar"].contains(&&*name) { send!(b, "setKeyEquivalent:", words("\x1b") => ()) }
        send!(l, "addObject:", b => ());
        b
    }
    - "layout"(o) { dress(o) } - "_ended:"(o, b: Ref) { let (w, c) = (coll::field(o, 6), view(b).tag); let up = send!(w, "sheetParent"); if up != 0 { send!(up, "endSheet:returnCode:", w, c => ()) } else { send!(NSApp, "stopModalWithCode:", c => ()) } }
    - "runModal"(o) -> isize { dress(o); let w = coll::field(o, 6); send!(w, "center" => ()); let r = send!(NSApp, "runModalForWindow:", w => isize); send!(w, "orderOut:", 0usize => ()); r }
    - "beginSheetModalForWindow:completionHandler:"(o, w: Ref, b: usize) { dress(o); objc_autorelease(objc_retain(o)); send!(w, "beginSheet:completionHandler:", coll::field(o, 6), b => ()) }
}
unsafe extern "C" fn gone_alert(o: Ref) { for i in 1..=6 { objc_release(coll::field(o, i)); } }
/// Mette insieme la finestra dell'avviso.
unsafe fn dress(o: Ref) {
    if coll::field(o, 6) != 0 { return; }
    let l = coll::field(o, 4);
    if send!(l, "count" => isize) == 0 { send!(o, "addButtonWithTitle:", words("OK")); }
    let pic = { let i = coll::field(o, 3); if i != 0 { i } else { send!(NSApp, "applicationIconImage") } };
    let (wide, side) = (440.0, if pic == 0 { 24.0 } else { 84.0 });
    let field = |i: usize, f: Ref| { let t = coll::field(o, i); if t == 0 || string(t).is_empty() { return (0, 0.0); } let v = send!(&raw const NSTextField as Ref, "wrappingLabelWithString:", t); send!(v, "setFont:", f => ()); send!(v, "setPreferredMaxLayoutWidth:", wide - side - 24.0 => ()); let h = send!(v, "intrinsicContentSize" => Size).h; (v, h) };
    let f = &raw const text::NSFont as Ref;
    let (a, ah) = field(1, send!(f, "boldSystemFontOfSize:", 14.0f64));
    let (b, bh) = field(2, send!(f, "systemFontOfSize:", 13.0f64));
    let extra = coll::field(o, 5);
    let eh = if extra == 0 { 0.0 } else { view(extra).frame.size.h + 12.0 };
    let high = (24.0 + ah + 8.0 + bh + eh + 20.0 + 28.0 + 20.0).max(24.0 + 48.0 + 20.0 + 28.0 + 20.0);
    let w = send!(send!(&raw const NSWindow as Ref, "alloc"), "initWithContentRect:styleMask:backing:defer:", rect(0.0, 0.0, wide, high), 1usize, 2usize, true);
    send!(w, "setReleasedWhenClosed:", false => ());
    send!(w, "setBackgroundColor:", tint(PAPER) => ());
    send!(w, "setTitle:", send!(send!(&raw const notes::NSProcessInfo as Ref, "processInfo"), "processName") => ());
    let c = win(w).content;
    let mut y = high - 24.0;
    for (v, h) in [(a, ah), (b, bh)] { if v != 0 { y -= h; send!(v, "setFrame:", rect(side, y, wide - side - 24.0, h) => ()); send!(c, "addSubview:", v => ()); y -= 8.0; } }
    if extra != 0 { let s = view(extra).frame.size; y -= s.h; send!(extra, "setFrameOrigin:", Point { x: side, y } => ()); send!(c, "addSubview:", extra => ()); }
    let i = auto(notes::new(&NSButton));
    if pic != 0 { let p = send!(pic, "copy"); send!(p, "setSize:", Size { w: 48.0, h: 48.0 } => ()); let k = knob(i); (k.image, k.place) = (p, 1); send!(i, "setFrame:", rect(20.0, high - 24.0 - 48.0, 48.0, 48.0) => ()); send!(c, "addSubview:", i => ()); }
    let mut x = wide - 20.0;
    for b in coll::things(l) { let s = view(b).frame.size; let s = Size { w: s.w.max(84.0), h: 28.0 }; x -= s.w; send!(b, "setFrame:", rect(x, 20.0, s.w, s.h) => ()); send!(c, "addSubview:", b => ()); x -= 10.0; }
    coll::write(o, 6, w);
}
