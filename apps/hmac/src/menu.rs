//! I menu (`NSMenu`): la striscia in cima alla finestra principale, perché qui non c'è una barra per tutti, e quelli che si aprono. Si disegnano
//! qui, coi colori di HaikuOS; finché uno è aperto prende lui il puntatore e i tasti, come sul Mac.
use crate::app::{ev, modal, NSApp};
use crate::cf::{string, CFAbsoluteTimeGetCurrent as clock};
use crate::coll::{field, listing, things};
use crate::found::{auto, words, Point, Size};
use crate::notes::tell;
use crate::objc::*;
use crate::quartz::{self, ctx, image, rect, sheet, Path, Seg::*};
use crate::view::{responds, win};
use crate::way::Ev;
use crate::*;
use alloc::string::String;
use alloc::vec::Vec;

/// Quant'è alta la striscia, una riga, una riga di divisione, il bordo di un menu.
pub const BAR: f64 = 28.0;
const ROW: f64 = 26.0;
const GAP: f64 = 9.0;
const EDGE: f64 = 6.0;
const fn hex(c: u32) -> [f64; 4] { [(c >> 16 & 255) as f64 / 255.0, (c >> 8 & 255) as f64 / 255.0, (c & 255) as f64 / 255.0, 1.0] }
pub const PAPER: [f64; 4] = hex(0xFFFCF7);
pub const CARD: [f64; 4] = hex(0xFFFFFF);
pub const LINE: [f64; 4] = hex(0xE0DFDD);
pub const INK: [f64; 4] = hex(0x0D1B2E);
pub const PALE: [f64; 4] = hex(0xA6A9AD);
pub const LIGHT: [f64; 4] = hex(0x2B59E8);
pub const SOFT: [f64; 4] = hex(0xF2ECE4);
#[derive(Default)] pub struct Menu { title: Ref, items: Vec<Ref>, del: Ref, up: Ref, hand: bool, least: f64 }
#[derive(Default)] pub struct Item { title: Ref, act: Sel, to: Ref, key: Ref, mods: usize, tag: isize, off: bool, hidden: bool, state: isize, sub: Ref, menu: Ref, line: bool, image: Ref, tip: Ref, rep: Ref, indent: isize, view: Ref, alt: bool, rich: Ref, id: Ref }
impl Drop for Menu { fn drop(&mut self) { unsafe { for &i in &self.items { item(i).menu = 0; objc_release(i); } objc_release(self.title); } } }
impl Drop for Item { fn drop(&mut self) { unsafe { if self.sub != 0 { menu(self.sub).up = 0; } for r in [self.title, self.key, self.sub, self.image, self.tip, self.rep, self.view, self.rich, self.id] { objc_release(r); } } } }
unsafe fn menu<'a>(o: Ref) -> &'a mut Menu { state::<Menu>(o, 1) }
unsafe fn item<'a>(o: Ref) -> &'a mut Item { state::<Item>(o, 1) }
unsafe extern "C" fn gone_menu(o: Ref) { lose::<Menu>(o, 1) }
unsafe extern "C" fn gone_item(o: Ref) { lose::<Item>(o, 1) }
pub unsafe fn copy(p: &mut Ref, t: Ref) { let n = if t == 0 { 0 } else { send!(t, "copy") }; objc_release(core::mem::replace(p, n)); }
/// La striscia va rifatta se è cambiato un menu che si vede lì.
unsafe fn changed(m: Ref) { STALE = true; if m != 0 && m == main_menu() { view::bars(); } }
unsafe fn main_menu() -> Ref { if NSApp == 0 { 0 } else { field(NSApp, 6) } }
unsafe fn insert(m: Ref, i: Ref, at: isize) { if i == 0 { return; } let v = &mut menu(m).items; v.insert((at.max(0) as usize).min(v.len()), objc_retain(i)); item(i).menu = m; if item(i).sub != 0 { menu(item(i).sub).up = m; } tell("NSMenuDidAddItemNotification", m, 0); changed(m) }
unsafe fn make_item(t: Ref, s: Sel, k: Ref) -> Ref { auto(send!(send!(&raw const NSMenuItem as Ref, "alloc"), "initWithTitle:action:keyEquivalent:", t, s, k)) }
unsafe fn find(m: Ref, f: impl Fn(&Item) -> bool) -> isize { menu(m).items.iter().position(|&i| f(item(i))).map_or(-1, |i| i as isize) }
class! { NSMenu: NSObject, 1 dies gone_menu;
    - "init"(o) -> Ref { send!(o, "initWithTitle:", words("")) } - "initWithTitle:"(o, t: Ref) -> Ref { copy(&mut menu(o).title, t); o } - "title"(o) -> Ref { menu(o).title } - "setTitle:"(o, t: Ref) { copy(&mut menu(o).title, t); changed(menu(o).up) } - "delegate"(o) -> Ref { menu(o).del } - "setDelegate:"(o, d: Ref) { menu(o).del = d } - "supermenu"(o) -> Ref { menu(o).up } - "setSupermenu:"(o, u: Ref) { menu(o).up = u } - "autoenablesItems"(o) -> bool { !menu(o).hand } - "setAutoenablesItems:"(o, a: bool) { menu(o).hand = !a } - "minimumWidth"(o) -> f64 { menu(o).least } - "setMinimumWidth:"(o, w: f64) { menu(o).least = w } - "size"(o) -> Size { let p = lay(o); Size { w: p.w, h: p.h } } - "font"(_o) -> Ref { 0 } - "setFont:"(_o, _f: Ref) {} - "showsStateColumn"(_o) -> bool { true } - "setShowsStateColumn:"(_o, _s: bool) {} - "allowsContextMenuPlugIns"(_o) -> bool { false } - "setAllowsContextMenuPlugIns:"(_o, _a: bool) {} - "menuBarHeight"(_o) -> f64 { BAR } - "propertiesToUpdate"(_o) -> usize { usize::MAX } - "userInterfaceLayoutDirection"(_o) -> isize { 0 } - "isTornOff"(_o) -> bool { false } - "identifier"(_o) -> Ref { 0 } - "setIdentifier:"(_o, _i: Ref) {}
    + "menuBarVisible"(_c) -> bool { true } + "setMenuBarVisible:"(_c, _v: bool) {}
    - "addItem:"(o, i: Ref) { insert(o, i, isize::MAX) } - "addItemWithTitle:action:keyEquivalent:"(o, t: Ref, s: Sel, k: Ref) -> Ref { let i = make_item(t, s, k); send!(o, "addItem:", i => ()); i } - "insertItem:atIndex:"(o, i: Ref, at: isize) { insert(o, i, at) } - "insertItemWithTitle:action:keyEquivalent:atIndex:"(o, t: Ref, s: Sel, k: Ref, at: isize) -> Ref { let i = make_item(t, s, k); send!(o, "insertItem:atIndex:", i, at => ()); i } - "removeItem:"(o, i: Ref) { let v = &mut menu(o).items; if let Some(n) = v.iter().position(|x| *x == i) { v.remove(n); item(i).menu = 0; if item(i).sub != 0 { menu(item(i).sub).up = 0; } objc_release(i); changed(o); } } - "removeItemAtIndex:"(o, n: isize) { if let Some(&i) = menu(o).items.get(n as usize) { send!(o, "removeItem:", i => ()) } } - "removeAllItems"(o) { for i in menu(o).items.clone() { send!(o, "removeItem:", i => ()) } } - "itemChanged:"(o, _i: Ref) { changed(o) }
    - "itemArray"(o) -> Ref { listing(menu(o).items.iter().copied()) } - "setItemArray:"(o, l: Ref) { send!(o, "removeAllItems" => ()); for i in things(l) { insert(o, i, isize::MAX) } } - "numberOfItems"(o) -> isize { menu(o).items.len() as isize } - "itemAtIndex:"(o, n: isize) -> Ref { menu(o).items.get(n as usize).copied().unwrap_or(0) } - "indexOfItem:"(o, i: Ref) -> isize { menu(o).items.iter().position(|x| *x == i).map_or(-1, |i| i as isize) } - "indexOfItemWithTag:"(o, t: isize) -> isize { find(o, |i| i.tag == t) } - "indexOfItemWithTitle:"(o, t: Ref) -> isize { let t = string(t); find(o, |i| i.title != 0 && string(i.title) == t) } - "indexOfItemWithSubmenu:"(o, s: Ref) -> isize { find(o, |i| i.sub == s) } - "indexOfItemWithRepresentedObject:"(o, r: Ref) -> isize { find(o, |i| i.rep == r || r != 0 && i.rep != 0 && send!(r, "isEqual:", i.rep => bool)) } - "indexOfItemWithTarget:andAction:"(o, t: Ref, s: Sel) -> isize { find(o, |i| i.to == t && (s == 0 || i.act == s)) } - "itemWithTag:"(o, t: isize) -> Ref { send!(o, "itemAtIndex:", send!(o, "indexOfItemWithTag:", t => isize)) } - "itemWithTitle:"(o, t: Ref) -> Ref { send!(o, "itemAtIndex:", send!(o, "indexOfItemWithTitle:", t => isize)) } - "setSubmenu:forItem:"(_o, s: Ref, i: Ref) { send!(i, "setSubmenu:", s => ()) } - "highlightedItem"(o) -> Ref { (*&raw const OPEN).iter().find(|p| p.menu == o).and_then(|p| p.rows.get(p.hot as usize)).map_or(0, |r| r.0) }
    - "update"(o) { refresh(o) } - "performKeyEquivalent:"(o, e: Ref) -> bool { shortcut(o, e) } - "performActionForItemAtIndex:"(o, n: isize) { if let Some(&i) = menu(o).items.get(n as usize) { fire(i) } } - "cancelTracking"(_o) { shut(0) } - "cancelTrackingWithoutAnimation"(_o) { shut(0) } - "copyWithZone:"(o, _z: usize) -> Ref { let n = send!(send!(&raw const NSMenu as Ref, "alloc"), "initWithTitle:", menu(o).title); for &i in &menu(o).items { let c = send!(i, "copy"); insert(n, c, isize::MAX); objc_release(c); } menu(n).hand = menu(o).hand; n }
    - "popUpMenuPositioningItem:atLocation:inView:"(o, i: Ref, p: Point, v: Ref) -> bool { let (w, at) = if v != 0 { (send!(v, "window"), send!(v, "convertPoint:toView:", p, 0usize => Point)) } else { let w = if view::KEY != 0 { view::KEY } else { view::MAIN }; if w == 0 { return false; } let r = view::inner(w); (w, Point { x: p.x - r.at.x, y: p.y - r.at.y }) }; let up = if i == 0 { 0.0 } else { lay(o).rows.iter().find(|r| r.0 == i).map_or(0.0, |r| r.1) }; pop(o, w, Point { x: at.x, y: at.y + up }) }
    + "popUpContextMenu:withEvent:forView:"(_c, m: Ref, e: Ref, v: Ref) { let w = if v != 0 { send!(v, "window") } else { view::by_number(ev(e).who) }; pop(m, w, ev(e).at); } + "popUpContextMenu:withEvent:forView:withFont:"(c, m: Ref, e: Ref, v: Ref, _f: Ref) { send!(c, "popUpContextMenu:withEvent:forView:", m, e, v => ()) }
}
// Dai file delle finestre: i menu che il programma mette nella barra si riconoscono dal nome.
more! { NSMenu; - "_setMenuName:"(_o, _n: Ref) {} - "initWithCoder:"(o, c: Ref) -> Ref {
    let r = nib::Reader(c);
    copy(&mut menu(o).title, r.get("NSTitle"));
    menu(o).hand = r.on("NSNoAutoenable");
    for i in r.list("NSMenuItems") { insert(o, i, isize::MAX) }
    match r.text("NSName").as_deref() { Some("_NSMainMenu") => send!(NSApp, "setMainMenu:", o => ()), Some("_NSWindowsMenu") => send!(NSApp, "setWindowsMenu:", o => ()), Some("_NSServicesMenu") => send!(NSApp, "setServicesMenu:", o => ()), _ => {} }
    o
} }
more! { NSMenuItem; - "initWithCoder:"(o, c: Ref) -> Ref {
    let (r, i) = (nib::Reader(c), item(o));
    (i.tag, i.state, i.indent, i.to) = (r.int("NSTag") as isize, r.int("NSState") as isize, r.int("NSIndent") as isize, r.get("NSTarget"));
    (i.off, i.hidden, i.line, i.alt, i.mods) = (r.on("NSIsDisabled"), r.on("NSIsHidden"), r.on("NSIsSeparator"), r.on("NSIsAlternate"), r.int("NSKeyEquivModMask") as usize);
    for (p, k) in [(&mut i.title, "NSTitle"), (&mut i.key, "NSKeyEquiv"), (&mut i.tip, "NSToolTip")] { let t = r.get(k); copy(p, if t == 0 { words("") } else { t }); }
    objc_storeStrong(&mut i.image, r.get("NSImage"));
    objc_storeStrong(&mut i.rep, r.get("NSRepObject"));
    let m = r.get("NSSubmenu");
    if m != 0 { send!(o, "setSubmenu:", m => ()); } else { i.act = nib::named_sel(&r.text("NSAction").unwrap_or_default()); }
    o
} }
/// Un tratto che si può accendere: la striscia se ne accorge solo dai titoli.
unsafe fn touched(o: Ref) { changed(item(o).menu) }
class! { NSMenuItem: NSObject, 1 dies gone_item;
    + "separatorItem"(c) -> Ref { let i = auto(send!(c, "new")); (item(i).line, item(i).off) = (true, true); i } + "usesUserKeyEquivalents"(_c) -> bool { false } + "setUsesUserKeyEquivalents:"(_c, _u: bool) {}
    - "init"(o) -> Ref { send!(o, "initWithTitle:action:keyEquivalent:", words(""), 0usize, words("")) } - "initWithTitle:action:keyEquivalent:"(o, t: Ref, s: Sel, k: Ref) -> Ref { let i = item(o); copy(&mut i.title, t); copy(&mut i.key, k); i.act = s; i.mods = 0x100000; o }
    - "title"(o) -> Ref { item(o).title } - "setTitle:"(o, t: Ref) { copy(&mut item(o).title, t); touched(o) } - "attributedTitle"(o) -> Ref { item(o).rich } - "setAttributedTitle:"(o, t: Ref) { copy(&mut item(o).rich, t); if t != 0 { copy(&mut item(o).title, send!(t, "string")) } } - "action"(o) -> Sel { item(o).act } - "setAction:"(o, s: Sel) { item(o).act = s } - "target"(o) -> Ref { item(o).to } - "setTarget:"(o, t: Ref) { item(o).to = t } - "tag"(o) -> isize { item(o).tag } - "setTag:"(o, t: isize) { item(o).tag = t } - "keyEquivalent"(o) -> Ref { let k = item(o).key; if k == 0 { words("") } else { k } } - "setKeyEquivalent:"(o, k: Ref) { copy(&mut item(o).key, k) } - "userKeyEquivalent"(_o) -> Ref { words("") } - "keyEquivalentModifierMask"(o) -> usize { item(o).mods } - "setKeyEquivalentModifierMask:"(o, m: usize) { item(o).mods = m }
    - "isEnabled"(o) -> bool { !item(o).off } - "setEnabled:"(o, e: bool) { if item(o).off == e { item(o).off = !e; touched(o) } } - "isHidden"(o) -> bool { item(o).hidden } - "isHiddenOrHasHiddenAncestor"(o) -> bool { item(o).hidden } - "setHidden:"(o, h: bool) { if item(o).hidden != h { item(o).hidden = h; touched(o) } } - "state"(o) -> isize { item(o).state } - "setState:"(o, s: isize) { item(o).state = s } - "isSeparatorItem"(o) -> bool { item(o).line } - "menu"(o) -> Ref { item(o).menu } - "setMenu:"(o, m: Ref) { item(o).menu = m } - "submenu"(o) -> Ref { item(o).sub } - "hasSubmenu"(o) -> bool { item(o).sub != 0 } - "setSubmenu:"(o, s: Ref) { let i = item(o); if i.sub == s { return; } if i.sub != 0 { menu(i.sub).up = 0; } objc_storeStrong(&mut i.sub, s); if s != 0 { menu(s).up = i.menu; } touched(o) } - "parentItem"(o) -> Ref { let m = item(o).menu; if m == 0 || menu(m).up == 0 { return 0; } menu(menu(m).up).items.iter().copied().find(|&i| item(i).sub == m).unwrap_or(0) }
    - "image"(o) -> Ref { item(o).image } - "setImage:"(o, i: Ref) { objc_storeStrong(&mut item(o).image, i) } - "setOnStateImage:"(_o, _i: Ref) {} - "setOffStateImage:"(_o, _i: Ref) {} - "setMixedStateImage:"(_o, _i: Ref) {} - "toolTip"(o) -> Ref { item(o).tip } - "setToolTip:"(o, t: Ref) { copy(&mut item(o).tip, t) } - "representedObject"(o) -> Ref { item(o).rep } - "setRepresentedObject:"(o, r: Ref) { objc_storeStrong(&mut item(o).rep, r) } - "indentationLevel"(o) -> isize { item(o).indent } - "setIndentationLevel:"(o, n: isize) { item(o).indent = n } - "view"(o) -> Ref { item(o).view } - "setView:"(o, v: Ref) { objc_storeStrong(&mut item(o).view, v) } - "isAlternate"(o) -> bool { item(o).alt } - "setAlternate:"(o, a: bool) { item(o).alt = a } - "isHighlighted"(o) -> bool { (*&raw const OPEN).iter().any(|p| p.rows.get(p.hot as usize).is_some_and(|r| r.0 == o)) } - "identifier"(o) -> Ref { item(o).id } - "setIdentifier:"(o, i: Ref) { copy(&mut item(o).id, i) } - "setAllowsKeyEquivalentWhenHidden:"(_o, _a: bool) {} - "setAllowsAutomaticKeyEquivalentLocalization:"(_o, _a: bool) {} - "setAllowsAutomaticKeyEquivalentMirroring:"(_o, _a: bool) {} - "setMnemonicLocation:"(_o, _n: usize) {} - "setTitleWithMnemonic:"(o, t: Ref) { let t = string(t).replacen('&', "", 1); send!(o, "setTitle:", words(&t) => ()) }
    - "copyWithZone:"(o, _z: usize) -> Ref { let i = item(o); let n = send!(send!(runtime::object_getClass(o), "alloc"), "initWithTitle:action:keyEquivalent:", i.title, i.act, i.key); let k = item(n); (k.to, k.mods, k.tag, k.off, k.hidden, k.state, k.line, k.indent, k.alt) = (i.to, i.mods, i.tag, i.off, i.hidden, i.state, i.line, i.indent, i.alt); (k.image, k.rep) = (objc_retain(i.image), objc_retain(i.rep)); if i.sub != 0 { let s = send!(i.sub, "copy"); send!(n, "setSubmenu:", s => ()); objc_release(s); } n }
}
/// Una voce fatta di comandi (un cursore) nella barra di sistema non ci sta: porta la loro prima scritta, e li apre in una finestrella.
unsafe fn made(i: Ref) -> bool { let k = item(i); k.view != 0 && k.act == 0 && k.sub == 0 }
/// La scritta più in alto a sinistra: di solito dice a che cosa serve.
unsafe fn first(v: Ref, at: Point) -> Option<(f64, f64, String)> {
    view::view(v).kids.iter().filter_map(|&k| {
        let r = view::view(k).frame;
        let at = Point { x: at.x + r.at.x, y: at.y + r.at.y };
        if !knobs::is_label(k) { return first(k, at); }
        Some((at.y + r.size.h, at.x, string(send!(k, "stringValue")))).filter(|t| !t.2.is_empty())
    }).reduce(|a, b| if (b.0, -b.1) > (a.0, -a.1) { b } else { a })
}
unsafe fn unfold(i: Ref) {
    static mut BOX: Ref = 0;
    let (v, t) = (item(i).view, title(i));
    let size = view::view(v).frame.size;
    if BOX == 0 { BOX = send!(send!(&raw const view::NSPanel as Ref, "alloc"), "initWithContentRect:styleMask:backing:defer:", rect(0.0, 0.0, size.w, size.h), 19usize, 2usize, false); send!(BOX, "setReleasedWhenClosed:", false => ()); }
    let inner = send!(BOX, "contentView");
    for k in view::view(inner).kids.clone() { send!(k, "removeFromSuperview" => ()); }
    send!(BOX, "setTitle:", words(&t) => ()); send!(BOX, "setContentSize:", size => ());
    send!(v, "setFrameOrigin:", Point { x: 0.0, y: 0.0 } => ()); send!(inner, "addSubview:", v => ());
    send!(BOX, "center" => ()); send!(BOX, "makeKeyAndOrderFront:", 0usize => ());
}
/// Sceglie una voce.
unsafe fn fire(i: Ref) { let k = item(i); if made(i) { return unfold(i); } if k.act == 0 || k.off { return; } let m = k.menu; tell("NSMenuWillSendActionNotification", m, 0); send!(NSApp, "sendAction:to:from:", k.act, k.to, i => bool); tell("NSMenuDidSendActionNotification", m, 0); }
/// Quali voci si possono scegliere adesso.
unsafe fn refresh(m: Ref) {
    if menu(m).hand { return; }
    for i in menu(m).items.clone() {
        let k = item(i);
        if k.line || k.sub != 0 || k.act == 0 { if k.act == 0 && k.sub == 0 { k.off = !made(i); } continue; }
        let t = send!(NSApp, "targetForAction:to:from:", k.act, k.to, i);
        let on = t != 0 && if responds(t, sel!("validateMenuItem:")) { send!(t, "validateMenuItem:", i => bool) } else if responds(t, sel!("validateUserInterfaceItem:")) { send!(t, "validateUserInterfaceItem:", i => bool) } else { true };
        item(i).off = !on;
    }
}
/// Sta per aprirsi: chi lo riempie al momento lo fa adesso.
unsafe fn ready(m: Ref) {
    let d = menu(m).del;
    if responds(d, sel!("menuNeedsUpdate:")) { send!(d, "menuNeedsUpdate:", m => ()) }
    if responds(d, sel!("numberOfItemsInMenu:")) {
        let n = send!(d, "numberOfItemsInMenu:", m => isize);
        while (menu(m).items.len() as isize) < n { let i = auto(send!(&raw const NSMenuItem as Ref, "new")); insert(m, i, isize::MAX); }
        while (menu(m).items.len() as isize) > n.max(0) { send!(m, "removeItemAtIndex:", n.max(0) => ()) }
        for i in 0..n { let k = menu(m).items[i as usize]; if !send!(d, "menu:updateItem:atIndex:shouldCancel:", m, k, i, false => bool) { break; } }
    }
    refresh(m);
}
/// Il tasto di una voce è quello premuto.
unsafe fn same(i: &Item, e: &app::Event) -> bool {
    if i.key == 0 { return false; }
    let k = string(i.key);
    let (Some(k), Some(b)) = (k.chars().next(), e.bare().and_then(|c| char::from_u32(c as u32))) else { return false };
    let low = |c: char| c.to_lowercase().next().unwrap_or(c);
    let want = i.mods & 0x1E0000 | if k.is_uppercase() { 0x20000 } else { 0 };
    let k = if k == '\u{8}' { '\u{7f}' } else { k };
    low(k) == low(b) && (want ^ e.mods) & if k.is_alphabetic() || k as u32 >= 0xF700 { 0x1E0000 } else { 0x1C0000 } == 0
}
unsafe fn shortcut(m: Ref, e: Ref) -> bool {
    let d = menu(m).del;
    let mine = |m: Ref| menu(m).items.iter().copied().find(|&i| same(item(i), ev(e)));
    if responds(d, sel!("menuHasKeyEquivalent:forEvent:target:action:")) {
        let (mut t, mut s): (Ref, Sel) = (0, 0);
        if send!(d, "menuHasKeyEquivalent:forEvent:target:action:", m, e, &mut t as *mut Ref, &mut s as *mut Sel => bool) { if s != 0 { send!(NSApp, "sendAction:to:from:", s, t, mine(m).unwrap_or(m) => bool); } return true; }
    } else if menu(m).up != 0 && responds(d, sel!("menuNeedsUpdate:")) { send!(d, "menuNeedsUpdate:", m => ()) }
    if let Some(i) = mine(m).filter(|&i| item(i).sub == 0) { refresh(m); if !item(i).off { fire(i); return true; } }
    menu(m).items.clone().into_iter().any(|i| item(i).sub != 0 && shortcut(item(i).sub, e))
}

// Quelli aperti, uno dentro l'altro.
struct Pop { menu: Ref, pane: usize, w: f64, h: f64, rows: Vec<(Ref, f64, f64)>, hot: isize, canvas: Ref, left: f64, keys: f64 }
static mut OPEN: Vec<Pop> = Vec::new();
/// La voce scelta; quando si è aperto; sotto quale (`OPEN`, o `usize::MAX`) è il puntatore; la finestra e la voce della striscia da cui viene.
static mut PICK: Ref = 0;
static mut SINCE: f64 = 0.0;
static mut UNDER: usize = usize::MAX;
static mut FROM: (Ref, usize) = (0, usize::MAX);
static mut HOVER: (Ref, usize) = (0, usize::MAX);
unsafe fn font(bold: bool) -> Ref { static mut F: [Ref; 2] = [0; 2]; let p = &raw mut F[bold as usize]; if *p == 0 { let c = &raw const text::NSFont as Ref; *p = objc_retain(if bold { send!(c, "boldSystemFontOfSize:", 13.0f64) } else { send!(c, "systemFontOfSize:", 13.0f64) }); } *p }
unsafe fn title(i: Ref) -> String { if made(i) { if let Some(t) = first(item(i).view, Point { x: 0.0, y: 0.0 }) { return t.2; } } let t = item(i).title; if t == 0 { String::new() } else { string(t) } }
/// Come si scrive la scorciatoia: coi tasti del PC.
unsafe fn combo(i: &Item) -> String {
    if i.key == 0 { return String::new(); }
    let k = string(i.key);
    let Some(c) = k.chars().next() else { return k };
    let it = cf::lang().starts_with("it");
    let say = |a: &str, b: &str| String::from(if it { a } else { b });
    let name: String = match c as u32 { 0xF700 => "↑".into(), 0xF701 => "↓".into(), 0xF702 => "←".into(), 0xF703 => "→".into(), n @ 0xF704..=0xF726 => alloc::format!("F{}", n - 0xF703), 0xF728 => say("Canc", "Delete"), 0xF729 => say("Inizio", "Home"), 0xF72B => say("Fine", "End"), 0xF72C => say("Pag↑", "PgUp"), 0xF72D => say("Pag↓", "PgDn"), 8 | 0x7F => "Backspace".into(), 13 | 3 => say("Invio", "Enter"), 9 => "Tab".into(), 0x1B => "Esc".into(), 32 => say("Spazio", "Space"), _ => c.to_uppercase().collect() };
    [if i.mods & 0x100000 != 0 { "Ctrl+" } else { "" }, if i.mods & 0x40000 != 0 { "Super+" } else { "" }, if i.mods & 0x80000 != 0 { "Alt+" } else { "" }, &if i.mods & 0x20000 != 0 || c.is_uppercase() { say("Maiusc+", "Shift+") } else { String::new() }, &name].concat()
}
unsafe fn lay(m: Ref) -> Pop {
    let v: Vec<Ref> = menu(m).items.iter().copied().filter(|&i| !item(i).hidden && !item(i).alt).collect();
    let (f, mut y, mut t, mut k) = (font(false), EDGE, 0.0f64, 0.0f64);
    let left = if v.iter().any(|&i| item(i).image != 0) { 46.0 } else { 28.0 };
    let rows = v.into_iter().map(|i| { let n = item(i); let h = if n.line { GAP } else { ROW }; let r = (i, y, h); y += h; if !n.line { t = t.max(text::wide(&title(i), f) + n.indent as f64 * 12.0); k = k.max(text::wide(&combo(n), f)); } r }).collect();
    let w = (left + t + if k > 0.0 { k + 32.0 } else { 0.0 } + 28.0).max(menu(m).least).max(120.0);
    Pop { menu: m, pane: 0, w: libm::ceil(w), h: y + EDGE, rows, hot: -1, canvas: 0, left, keys: k }
}
unsafe fn draw(p: &mut Pop) {
    if p.canvas == 0 { p.canvas = sheet(core::ptr::null_mut(), p.w as usize, p.h as usize); }
    let c = p.canvas;
    let Some(k) = ctx(c) else { return };
    let line = |k: &mut quartz::Canvas, v: &[(f64, f64)], w: f64| { let mut q = Path::default(); for (i, &(x, y)) in v.iter().enumerate() { let a = Point { x, y }; q.0.push(if i == 0 { M(a) } else { L(a) }); } k.stroke_path(&q, w) };
    k.color(CARD); k.fill_rect(rect(0.0, 0.0, p.w, p.h));
    k.color(LINE); { let mut q = Path::default(); q.rect(rect(0.5, 0.5, p.w - 1.0, p.h - 1.0)); k.stroke_path(&q, 1.0); }
    for (n, &(i, y, h)) in p.rows.iter().enumerate() {
        let (it, y) = (item(i), p.h - y - h);
        let Some(k) = ctx(c) else { return };
        if it.line { k.color(LINE); k.fill_rect(rect(12.0, libm::floor(y + h / 2.0), p.w - 24.0, 1.0)); continue; }
        let hot = n as isize == p.hot && !it.off;
        if hot { let mut q = Path::default(); q.round(quartz::SAME, rect(5.0, y + 1.0, p.w - 10.0, h - 2.0), 6.0, 6.0); k.color(LIGHT); k.fill_path(&q); }
        k.color(if hot { CARD } else if it.off { PALE } else { INK });
        let mid = y + h / 2.0;
        if it.state != 0 { if it.state > 0 { line(k, &[(12.0, mid), (15.5, mid - 3.5), (21.0, mid + 4.0)], 1.7) } else { line(k, &[(12.0, mid), (20.0, mid)], 1.7) } }
        if it.sub != 0 { let x = p.w - 16.0; line(k, &[(x - 2.0, mid + 4.0), (x + 2.0, mid), (x - 2.0, mid - 4.0)], 1.5) }
        if it.image != 0 { let b = paint::bits(it.image); if let Some(g) = image(b) { let (w, hh) = (g.w as f64, g.h as f64); let z = (16.0 / w.max(hh)).min(1.0); k.image(rect(26.0 + (16.0 - w * z) / 2.0, mid - hh * z / 2.0, w * z, hh * z), g, rect(0.0, 0.0, w, hh), false); } }
        text::write(c, &title(i), font(false), p.left + it.indent as f64 * 12.0, mid - 4.5);
        let s = combo(it);
        if !s.is_empty() { if !hot { if let Some(k) = ctx(c) { k.color(PALE); } } text::write(c, &s, font(false), p.w - 28.0 - p.keys, mid - 4.5); }
    }
    if p.pane != 0 { if let Some(k) = ctx(c) { way::show(p.pane, k.w as i32, k.h as i32, core::slice::from_raw_parts(k.at as *const u32, k.w * k.h), [0, 0, k.w as i32, k.h as i32]); } }
}
unsafe fn open(m: Ref, up: usize, x: f64, y: f64) {
    ready(m);
    let mut p = lay(m);
    if p.rows.is_empty() { return; }
    objc_retain(m);
    let d = menu(m).del;
    if responds(d, sel!("menuWillOpen:")) { send!(d, "menuWillOpen:", m => ()) }
    p.pane = way::open("", p.w as i32, p.h as i32, Some((up, x as i32, y as i32)));
    draw(&mut p);
    (*&raw mut OPEN).push(p);
}
/// Chiude quelli dal numero `n` in poi.
unsafe fn shut(n: usize) {
    while (*&raw const OPEN).len() > n {
        let Some(p) = (*&raw mut OPEN).pop() else { break };
        way::close(p.pane);
        objc_release(p.canvas);
        let d = menu(p.menu).del;
        if responds(d, sel!("menuDidClose:")) { send!(d, "menuDidClose:", p.menu => ()) }
        objc_autorelease(p.menu);
    }
    if UNDER != usize::MAX && UNDER >= n { UNDER = usize::MAX; }
    if n == 0 { runloop::hurry(); }
}
/// La riga accesa del menu `n`; una con dentro altre voci le apre.
unsafe fn light(n: usize, hot: isize, enter: bool) {
    let Some(p) = (&mut *&raw mut OPEN).get_mut(n) else { return };
    let sub = p.rows.get(hot as usize).map_or(0, |r| if item(r.0).off { 0 } else { item(r.0).sub });
    if p.hot != hot { p.hot = hot; draw(p); let (m, i, d) = (p.menu, p.rows.get(hot as usize).map_or(0, |r| r.0), menu(p.menu).del); if responds(d, sel!("menu:willHighlightItem:")) { send!(d, "menu:willHighlightItem:", m, i => ()) } if (&*&raw const OPEN).get(n + 1).is_some_and(|c| c.menu != sub) { shut(n + 1); } }
    if sub != 0 && enter && (*&raw const OPEN).len() == n + 1 { let p = &(&*&raw const OPEN)[n]; let r = p.rows[hot as usize]; open(sub, p.pane, p.w - 4.0, r.1 - EDGE); }
}
unsafe fn row(n: usize, y: f64) -> isize { (&*&raw const OPEN).get(n).and_then(|p| p.rows.iter().position(|r| y >= r.1 && y < r.1 + r.2 && !item(r.0).line)).map_or(-1, |i| i as isize) }
unsafe fn choose(n: usize) { let Some(p) = (&*&raw const OPEN).get(n) else { return }; let Some(&(i, ..)) = p.rows.get(p.hot as usize) else { return }; if item(i).off || item(i).line { return; } if item(i).sub != 0 { light(n, p.hot, true); return; } PICK = objc_retain(i); shut(0); }
/// Finché un menu è aperto, quello che arriva dallo schermo è per lui.
pub unsafe fn takes(e: &Ev) -> bool {
    static mut PLACE: Point = Point { x: 0.0, y: 0.0 };
    let n = (*&raw const OPEN).len();
    if n == 0 { return false; }
    let find = |p: usize| (*&raw const OPEN).iter().position(|o| o.pane == p).unwrap_or(usize::MAX);
    let bar = || FROM.0 != 0 && UNDER == usize::MAX && PLACE.y < view::strip(FROM.0);
    match *e {
        Ev::Enter(p) => { UNDER = find(p); app::hover(p); way::cursor(1); }
        Ev::Leave(p) => { let i = find(p); if i != usize::MAX && n == i + 1 { light(i, -1, false); } UNDER = usize::MAX; }
        Ev::Move(x, y) => {
            PLACE = Point { x, y };
            if UNDER != usize::MAX { light(UNDER, row(UNDER, y), true); }
            else if bar() { let i = box_at(FROM.0, x); if i != FROM.1 && i != usize::MAX { shut(0); FROM.1 = i; drop_down(); } }
        }
        Ev::Button(b, down) => {
            if !down { app::released(b); }
            if UNDER != usize::MAX { if down || clock() - SINCE > 0.35 { light(UNDER, row(UNDER, PLACE.y), true); choose(UNDER); } }
            else if down { shut(0); FROM.1 = usize::MAX; }
        }
        Ev::Key(k, true) => {
            let top = n - 1;
            let step = |by: isize| { let p = &(&*&raw const OPEN)[top]; let c = p.rows.len() as isize; let mut i = p.hot; for _ in 0..c { i = if i < 0 { if by > 0 { 0 } else { c - 1 } } else { (i + by).rem_euclid(c) }; if !item(p.rows[i as usize].0).line { break; } } light(top, i, false) };
            let side = |by: isize| if FROM.0 != 0 { let c = boxes(FROM.0).len() as isize; if c > 0 { shut(0); FROM.1 = (FROM.1 as isize + by).rem_euclid(c) as usize; drop_down(); } };
            match k {
                103 => step(-1), 108 => step(1), 28 | 96 | 57 => choose(top), 1 => { shut(top); if top == 0 { FROM.1 = usize::MAX; } }
                105 => if top > 0 { shut(top) } else { side(-1) },
                106 => { let p = &(&*&raw const OPEN)[top]; if p.rows.get(p.hot as usize).is_some_and(|r| item(r.0).sub != 0 && !item(r.0).off) { light(top, p.hot, true); light(top + 1, 0, false); } else { side(1) } }
                _ => {}
            }
        }
        Ev::Key(..) | Ev::Wheel(..) => {}
        Ev::Done(p) => { let i = find(p); if i == usize::MAX { return false; } shut(i); if i == 0 { FROM.1 = usize::MAX; } }
        Ev::Focus(_, false) => { shut(0); FROM.1 = usize::MAX; return false; }
        _ => return false,
    }
    true
}
/// Aspetta che la persona scelga, poi fa quello che ha scelto. Vero se ha scelto.
unsafe fn follow(m: Ref) -> bool {
    tell("NSMenuDidBeginTrackingNotification", m, 0);
    while !(*&raw const OPEN).is_empty() {
        app::fetch();
        if (*&raw const OPEN).is_empty() { break; }
        runloop::run(runloop::CFRunLoopGetMain(), "NSEventTrackingRunLoopMode", f64::MAX, true);
    }
    UNDER = usize::MAX;
    tell("NSMenuDidEndTrackingNotification", m, 0);
    let i = core::mem::take(&mut *&raw mut PICK);
    if i != 0 { fire(i); objc_autorelease(i); }
    i != 0
}
unsafe fn pop(m: Ref, w: Ref, at: Point) -> bool {
    if m == 0 || w == 0 || win(w).pane == 0 || !(*&raw const OPEN).is_empty() { return false; }
    let r = view::inner(w);
    FROM = (0, usize::MAX);
    open(m, win(w).pane, at.x, r.size.h + win(w).bar - at.y);
    // Da quando si vede: se disegnarlo è lento, il clic che lo ha aperto non deve anche scegliere.
    SINCE = clock();
    follow(m)
}

// La barra dei menu della scrivania: le diciamo le voci, lei ci dice quale sceglie la persona.
static mut STALE: bool = false;
/// Quello che le abbiamo detto, e le voci nello stesso ordine.
static mut TOLD: (String, Vec<Ref>) = (String::new(), Vec::new());
/// Le voci di `m` e dei menu che contiene; `fresh`: la persona sta per guardarle, chi le riempie al momento lo fa adesso.
unsafe fn list(m: Ref, deep: usize, fresh: bool, t: &mut String, v: &mut Vec<Ref>) {
    if fresh {
        ready(m);
        for s in [sel!("menuWillOpen:"), sel!("menuDidClose:")] { let d = menu(m).del; if responds(d, s) { view::perform(d, s, m); } }
    }
    let (mut gap, mut any) = (0, false);
    for i in menu(m).items.clone() {
        let k = item(i);
        // Nascondere le altre app e i «Servizi», che non ci sono, qui non vogliono dire niente.
        if k.hidden || k.alt || k.sub != 0 && menu(k.sub).items.is_empty() || k.act != 0 && [sel!("hideOtherApplications:"), sel!("unhideAllApplications:")].contains(&k.act) { continue; }
        if k.line { gap = if any { i } else { 0 }; continue; }
        if gap != 0 { *t += &alloc::format!("{deep}D\n"); v.push(objc_retain(gap)); gap = 0; }
        let name = title(i);
        let name = if (deep == 0 || name.is_empty()) && k.sub != 0 { let s = menu(k.sub).title; if s == 0 || string(s).is_empty() { name } else { string(s) } } else { name };
        // Il primo menu è quello del programma.
        let how = (k.off && k.sub == 0 || modal() != 0) as u8 | (k.state != 0) as u8 * 2 | (k.sub != 0) as u8 * 8 | (deep == 0 && !any) as u8 * 32;
        *t += &alloc::format!("{deep}{}{}\t{}\n", (b'@' + how) as char, name.replace(['\t', '\n'], " "), combo(k));
        v.push(objc_retain(i));
        any = true;
        if k.sub != 0 && deep < 8 { list(k.sub, deep + 1, fresh, t, v); }
    }
}
#[cfg(feature = "spia")] pub unsafe fn walk() { let mut t = String::new(); list(main_menu(), 0, true, &mut t, &mut Vec::new()); say!("{t}"); }
pub unsafe fn publish(fresh: bool) {
    if !way::bar() || !fresh && !STALE { return; }
    let m = main_menu();
    let (mut t, mut v) = (String::new(), Vec::new());
    if m != 0 { list(m, 0, fresh, &mut t, &mut v); }
    STALE = false;
    let same = (*&raw const TOLD).0 == t;
    if !same { way::menus(&t); }
    for i in core::mem::replace(&mut *&raw mut TOLD, (t, v)).1 { objc_autorelease(i); }
}
/// La persona ha scelto la voce `n`, da uno.
pub unsafe fn chosen(n: usize) { if modal() != 0 { return; } let Some(&i) = n.checked_sub(1).and_then(|n| (&*&raw const TOLD).1.get(n)) else { return }; let m = item(i).menu; if m != 0 { refresh(m); } fire(i); STALE = true; }

// La striscia, dove la scrivania non mostra i menu (Linux).
pub unsafe fn any() -> bool { let m = main_menu(); m != 0 && menu(m).items.iter().any(|&i| item(i).sub != 0) }
unsafe fn boxes(_w: Ref) -> Vec<(f64, f64, Ref, String)> {
    let m = main_menu();
    if m == 0 { return Vec::new(); }
    let mut x = 6.0;
    menu(m).items.iter().copied().filter(|&i| !item(i).hidden && item(i).sub != 0).enumerate().map(|(n, i)| {
        // La prima è quella del programma: porta il suo nome.
        let t = if n == 0 { let b = send!(folder::main_pack(), "objectForInfoDictionaryKey:", words("CFBundleName")); string(if b != 0 { b } else { send!(send!(&raw const notes::NSProcessInfo as Ref, "processInfo"), "processName") }) } else { let s = menu(item(i).sub).title; let t = if s == 0 { String::new() } else { string(s) }; if t.is_empty() { title(i) } else { t } };
        let w = text::wide(&t, font(n == 0)) + 18.0;
        let r = (x, x + w, i, t);
        x += w;
        r
    }).collect()
}
unsafe fn box_at(w: Ref, x: f64) -> usize { boxes(w).iter().position(|b| x >= b.0 && x < b.1).unwrap_or(usize::MAX) }
pub unsafe fn strip(o: Ref, c: Ref, w: f64, h: f64) {
    let Some(k) = ctx(c) else { return };
    k.color(PAPER); k.fill_rect(rect(0.0, h - BAR, w, BAR));
    k.color(LINE); k.fill_rect(rect(0.0, h - BAR, w, 1.0));
    let lit = if FROM.0 == o && FROM.1 != usize::MAX { FROM.1 } else if HOVER.0 == o { HOVER.1 } else { usize::MAX };
    for (n, (a, b, i, t)) in boxes(o).into_iter().enumerate() {
        let Some(k) = ctx(c) else { return };
        if n == lit { let mut q = Path::default(); q.round(quartz::SAME, rect(a, h - BAR + 4.0, b - a, BAR - 7.0), 6.0, 6.0); k.color(SOFT); k.fill_path(&q); }
        k.color(if item(i).off { PALE } else { INK });
        text::write(c, &t, font(n == 0), a + 9.0, h - BAR / 2.0 - 4.5);
    }
}
unsafe fn again(w: Ref) { if w == 0 || !view::windows().contains(&w) { return; } let k = win(w); let r = view::inner(w); k.dirty = k.dirty.all(rect(0.0, r.size.h + k.band, r.size.w, view::strip(w))); k.needs = true; }
/// Il puntatore si muove: vero se è sulla striscia, che non è del programma.
pub unsafe fn strip_move(w: Ref, x: f64, y: f64) -> bool {
    let on = y < view::strip(w);
    let now = if on { way::cursor(1); (w, box_at(w, x)) } else { (0, usize::MAX) };
    if now != HOVER { let old = core::mem::replace(&mut *&raw mut HOVER, now); again(old.0); again(now.0); }
    on
}
unsafe fn drop_down() { let b = boxes(FROM.0); if let Some(b) = b.get(FROM.1) { open(item(b.2).sub, win(FROM.0).pane, b.0, view::strip(FROM.0) - 1.0); } again(FROM.0); }
pub unsafe fn strip_press(w: Ref) -> bool {
    if HOVER.0 != w || w == 0 { return false; }
    if HOVER.1 == usize::MAX || modal() != 0 && modal() != w { return true; }
    if view::KEY != w { send!(w, "makeKeyWindow" => ()); }
    FROM = HOVER;
    drop_down();
    SINCE = clock();
    follow(main_menu());
    FROM = (0, usize::MAX);
    again(w);
    true
}
