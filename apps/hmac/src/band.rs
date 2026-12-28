//! La barra degli strumenti di una finestra (`NSToolbar`), fra il titolo e il contenuto, e i simboli che i programmi chiedono per nome: sono i
//! segni di HaikuOS (`desk/src/segni.rs`), non quelli di Apple.
use crate::app::NSApp;
use crate::cf::string;
use crate::coll::{listing, things};
use crate::found::{auto, words, Point, Rect, Size};
use crate::knobs::{measure, pill, strokes};
use crate::menu::{copy, INK, LINE, PALE, SOFT};
use crate::objc::*;
use crate::pages::written;
use crate::quartz::{ctx, rect, sheet, Path, Seg};
use crate::view::{bounds, mark, responds, view, win, NSView, NSWindow};
use crate::*;
use alloc::vec::Vec;

#[path = "../../../desk/src/segni.rs"]
#[allow(dead_code)]
mod segni;

/// Nome di Apple, senza `.fill`, `.circle` e simili, e il segno nostro.
static NAMES: &[(&str, &str)] = &[
    ("plus", "aggiungi"), ("add", "aggiungi"), ("minus", "togli"), ("remove", "togli"), ("xmark", "chiudi"), ("stopprogress", "chiudi"), ("trash", "cestino"), ("trashempty", "cestino"), ("trashfull", "cestino"), ("magnifyingglass", "cerca"),
    ("plus.magnifyingglass", "zoom-avanti"), ("minus.magnifyingglass", "zoom-indietro"), ("info", "info"), ("questionmark", "che-cose"), ("exclamationmark", "avviso"), ("caution", "avviso"), ("checkmark", "fatto"),
    ("menuonstate", "fatto"), ("arrow.clockwise", "aggiorna"), ("refresh", "aggiorna"), ("arrow.counterclockwise", "ruota-sinistra"), ("arrow.triangle.2.circlepath", "sincronizza"), ("arrow.uturn.backward", "annulla"), ("arrow.uturn.forward", "ripeti"),
    ("arrow.left", "freccia-sinistra"), ("arrow.right", "freccia-destra"), ("arrow.up", "freccia-su"), ("arrow.down", "freccia-giu"), ("chevron.left", "indietro"), ("chevron.backward", "indietro"), ("goleft", "indietro"),
    ("chevron.right", "avanti"), ("chevron.forward", "avanti"), ("goright", "avanti"), ("chevron.up", "su"), ("chevron.down", "giu"), ("folder", "cartella"), ("folder.badge.plus", "nuova-cartella"), ("doc", "file"), ("doc.text", "testo"),
    ("doc.on.doc", "copia"), ("doc.on.clipboard", "incolla"), ("doc.viewfinder", "posizione"), ("doc.badge.plus", "nuovo"), ("book", "apri"), ("eye", "mostra"), ("quicklook", "mostra"), ("eye.slash", "nascondi"), ("gear", "impostazioni"), ("gearshape", "impostazioni"), ("action", "impostazioni"),
    ("preferencesgeneral", "impostazioni"), ("advanced", "impostazioni"), ("slider.horizontal.3", "comandi"), ("square.and.arrow.up", "invia-a"), ("share", "invia-a"), ("square.and.arrow.down", "scarica"), ("square.and.pencil", "modifica"),
    ("pencil", "penna"), ("scissors", "taglia"), ("printer", "stampa"), ("play", "riproduci"), ("pause", "pausa"), ("stop", "ferma"), ("backward", "precedente"), ("forward", "successivo"), ("shuffle", "casuale"), ("repeat", "ripeti-brani"),
    ("speaker.wave.2", "volume"), ("speaker.wave.3", "volume"), ("speaker", "volume-basso"), ("speaker.slash", "muto"), ("mic", "microfono"), ("mic.slash", "microfono-spento"), ("camera", "fotocamera"), ("video", "videocamera"), ("photo", "immagini"),
    ("film", "filmati"), ("music.note", "musica"), ("person", "persona"), ("user", "persona"), ("person.2", "persone"), ("usergroup", "persone"), ("everyone", "persone"), ("person.badge.plus", "aggiungi-persona"), ("envelope", "posta"), ("paperplane", "invia"),
    ("phone", "chiama"), ("message", "messaggio"), ("bubble.left", "messaggio"), ("clock", "orologio"), ("alarm", "sveglia"), ("timer", "timer"), ("stopwatch", "cronometro"), ("calendar", "calendario"), ("sun.max", "sole"), ("moon", "luna"),
    ("battery.100", "batteria"), ("wifi", "wifi"), ("wifi.slash", "wifi-assente"), ("bell", "campana"), ("bell.slash", "silenzio"), ("lock", "blocca"), ("locklocked", "blocca"), ("lock.open", "sblocca"), ("lockunlocked", "sblocca"), ("key", "chiave"), ("power", "spegni"), ("shield", "scudo"),
    ("house", "casa"), ("home", "casa"), ("desktopcomputer", "schermo"), ("computer", "schermo"), ("display", "schermo"), ("keyboard", "tastiera"), ("terminal", "terminale"), ("chevron.left.forwardslash.chevron.right", "codice"), ("archivebox", "archivio"), ("shippingbox", "pacchetto"),
    ("externaldrive", "disco"), ("internaldrive", "disco"), ("network", "rete"), ("globe", "globo"), ("link", "collegamento"), ("followlinkfreestanding", "collegamento"), ("tag", "etichetta"), ("star", "preferito"), ("heart", "preferito"), ("bookmark", "cartellino"), ("bookmarks", "cartellino"),
    ("list.bullet", "vista-elenco"), ("listview", "vista-elenco"), ("square.grid.2x2", "vista-griglia"), ("iconview", "vista-griglia"), ("rectangle.split.3x1", "vista-colonne"), ("columnview", "vista-colonne"), ("sidebar.left", "pannello"), ("sidebar.leading", "pannello"), ("touchbarsidebar", "pannello"),
    ("sidebar.right", "ispettore"), ("sidebar.trailing", "ispettore"), ("line.3.horizontal", "menu"), ("line.3.horizontal.decrease", "filtra"), ("arrow.up.arrow.down", "ordina"), ("arrow.up.left.and.arrow.down.right", "schermo-intero"), ("arrow.up.backward.and.arrow.down.forward", "schermo-intero"), ("enterfullscreen", "schermo-intero"),
    ("arrow.down.right.and.arrow.up.left", "esci-schermo-intero"), ("exitfullscreen", "esci-schermo-intero"), ("crop", "ritaglia"), ("eyedropper", "contagocce"), ("paintpalette", "tinta"), ("colorpanel", "tinta"), ("paperclip", "allega"), ("arrowshape.turn.up.left", "rispondi"),
    ("arrowshape.turn.up.right", "inoltra"), ("textformat", "caratteri"), ("fontpanel", "caratteri"), ("tablecells", "griglia"), ("cpu", "server"), ("server.rack", "server"), ("square.on.square", "copia"),
];
/// Il segno di un nome: si tolgono le code finché si riconosce.
pub fn sign(name: &str) -> Option<&'static [i16]> {
    let find = |n: &str| NAMES.iter().find(|e| e.0 == n).and_then(|e| segni::cerca(e.1));
    if let Some(n) = name.strip_prefix("NSImageName").or_else(|| name.strip_prefix("NS")) { return find(n.trim_end_matches("Template").to_lowercase().as_str()); }
    let mut n = name;
    loop {
        if let Some(s) = find(n) { return Some(s); }
        match n.rsplit_once('.') { Some((a, b)) if matches!(b, "fill" | "circle" | "square" | "rectangle" | "triangle" | "app" | "horizontal" | "vertical" | "rtl") => n = a, _ => return None }
    }
}
/// Un segno in punti, `side` di lato (griglia di 512, y in giù).
pub unsafe fn stamp(d: &[i16], side: usize) -> Ref {
    let c = sheet(core::ptr::null_mut(), side, side);
    if let Some(k) = ctx(c) {
        let f = side as f64 / 512.0;
        k.color(INK);
        let mut i = 0;
        while i + 1 < d.len() {
            let (t, m) = (d[i], d[i + 1] as usize);
            let mut q = Path((0..m).map(|j| { let p = Point { x: d[i + 2 + 2 * j] as f64 * f, y: (512.0 - d[i + 3 + 2 * j] as f64) * f }; if j == 0 { Seg::M(p) } else { Seg::L(p) } }).collect());
            if t > 0 { q.0.push(Seg::Z); }
            if t == 2 { k.fill_path(&q) } else { quartz::CGContextSetLineCap(c, 1); quartz::CGContextSetLineJoin(c, 1); if let Some(k) = ctx(c) { k.stroke_path(&q, 38.0 * f) } }
            i += 2 + 2 * m;
        }
    }
    let g = quartz::CGBitmapContextCreateImage(c);
    objc_release(c);
    g
}

/// Uno strumento. `face`: la vista che lo mostra; `grow`: si allarga; `kind`: 1 spazio elastico, 2 spazio, 3 riga.
#[derive(Default)]
struct Tool { id: Ref, label: Ref, pal: Ref, tip: Ref, image: Ref, title: Ref, to: Ref, act: Sel, view: Ref, face: Ref, menu: Ref, min: Size, max: Size, tag: isize, off: bool, by_hand: bool, kind: u8, bar: Ref, flags: [bool; 2] }
impl Drop for Tool { fn drop(&mut self) { unsafe { if self.face != 0 && self.face != self.view { crate::coll::write(self.face, 4, 0); } for r in [self.id, self.label, self.pal, self.tip, self.image, self.title, self.view, self.face, self.menu] { objc_release(r); } } } }
unsafe fn tool<'a>(o: Ref) -> &'a mut Tool { state::<Tool>(o, 1) }
unsafe extern "C" fn gone_tool(o: Ref) { lose::<Tool>(o, 1) }
unsafe fn or_empty(r: Ref) -> Ref { if r == 0 { words("") } else { r } }
unsafe fn redo(o: Ref) { let t = tool(o); if t.face != 0 { mark(t.face, bounds(t.face)); } }
unsafe fn relay(o: Ref) { let b = tool(o).bar; if b != 0 { lay(b); } }
class! { NSToolbarItem: NSObject, 1 dies gone_tool;
    - "initWithItemIdentifier:"(o, i: Ref) -> Ref { let t = tool(o); copy(&mut t.id, i); let s = string(i); t.kind = if s.contains("FlexibleSpace") { 1 } else if s.contains("Separator") { 3 } else if s.starts_with("NSToolbarSpace") { 2 } else { 0 }; o }
    - "itemIdentifier"(o) -> Ref { tool(o).id } - "toolbar"(o) -> Ref { tool(o).bar } - "label"(o) -> Ref { or_empty(tool(o).label) } - "setLabel:"(o, t: Ref) { copy(&mut tool(o).label, t); relay(o) } - "paletteLabel"(o) -> Ref { or_empty(tool(o).pal) } - "setPaletteLabel:"(o, t: Ref) { copy(&mut tool(o).pal, t) }
    - "toolTip"(o) -> Ref { tool(o).tip } - "setToolTip:"(o, t: Ref) { copy(&mut tool(o).tip, t); let f = tool(o).face; if f != 0 { send!(f, "setToolTip:", t => ()); } } - "image"(o) -> Ref { tool(o).image } - "setImage:"(o, i: Ref) { objc_storeStrong(&mut tool(o).image, i); redo(o) } - "title"(o) -> Ref { or_empty(tool(o).title) } - "setTitle:"(o, t: Ref) { copy(&mut tool(o).title, t); relay(o) }
    - "target"(o) -> Ref { tool(o).to } - "setTarget:"(o, t: Ref) { tool(o).to = t } - "action"(o) -> Sel { tool(o).act } - "setAction:"(o, s: Sel) { tool(o).act = s } - "tag"(o) -> isize { tool(o).tag } - "setTag:"(o, t: isize) { tool(o).tag = t }
    - "isEnabled"(o) -> bool { !tool(o).off } - "setEnabled:"(o, e: bool) { let t = tool(o); if t.off == e { t.off = !e; if t.view != 0 { if responds(t.view, sel!("setEnabled:")) { send!(t.view, "setEnabled:", e => ()); } } redo(o); } }
    - "view"(o) -> Ref { tool(o).view } - "setView:"(o, v: Ref) { objc_storeStrong(&mut tool(o).view, v); relay(o) } - "minSize"(o) -> Size { tool(o).min } - "setMinSize:"(o, s: Size) { tool(o).min = s; relay(o) } - "maxSize"(o) -> Size { tool(o).max } - "setMaxSize:"(o, s: Size) { tool(o).max = s; relay(o) }
    - "menuFormRepresentation"(o) -> Ref { tool(o).menu } - "setMenuFormRepresentation:"(o, m: Ref) { objc_storeStrong(&mut tool(o).menu, m) } - "autovalidates"(o) -> bool { !tool(o).by_hand } - "setAutovalidates:"(o, a: bool) { tool(o).by_hand = !a } - "visibilityPriority"(_o) -> isize { 0 } - "setVisibilityPriority:"(_o, _p: isize) {}
    - "isBordered"(o) -> bool { tool(o).flags[0] } - "setBordered:"(o, b: bool) { tool(o).flags[0] = b } - "isNavigational"(o) -> bool { tool(o).flags[1] } - "setNavigational:"(o, b: bool) { tool(o).flags[1] = b } - "allowsDuplicatesInToolbar"(o) -> bool { tool(o).kind > 0 } - "isVisible"(o) -> bool { let f = tool(o).face; f != 0 && !view(f).hidden }
    - "validate"(o) {
        let t = tool(o);
        if t.view != 0 || t.kind > 0 { return; }
        let to = if t.act != 0 { send!(NSApp, "targetForAction:to:from:", t.act, t.to, o) } else { 0 };
        send!(o, "setEnabled:", to != 0 && (!responds(to, sel!("validateToolbarItem:")) || send!(to, "validateToolbarItem:", o => bool)) => ());
    }
}
// Uno strumento fatto di una sola immagine. Campi: 4 lo strumento, 5 premuto, 6 il puntatore è sopra.
class! { _NSToolFace: NSView, 3;
    - "acceptsFirstMouse:"(_o, _e: Ref) -> bool { true }
    - "mouseEntered:"(o, _e: Ref) { coll::write(o, 6, 1); mark(o, bounds(o)) } - "mouseExited:"(o, _e: Ref) { coll::write(o, 6, 0); mark(o, bounds(o)) }
    - "mouseDown:"(o, _e: Ref) { let i = coll::field(o, 4); if i == 0 || tool(i).off { return; } if press(o) { let t = tool(i); if t.act != 0 { send!(NSApp, "sendAction:to:from:", t.act, t.to, i => bool); } } }
    - "drawRect:"(o, _r: Rect) {
        let (i, b) = (coll::field(o, 4), bounds(o));
        if i == 0 { return more_sign(b); }
        let t = tool(i);
        if t.kind == 3 { return pill(rect(libm::floor(b.size.w / 2.0), 4.0, 1.0, b.size.h - 8.0), 0.0, LINE, None); }
        if !t.off && coll::field(o, 6) + coll::field(o, 5) > 0 { pill(b, 7.0, if coll::field(o, 5) > 0 { LINE } else { SOFT }, None); }
        let s = if t.image == 0 { Size { w: 0.0, h: 0.0 } } else { send!(t.image, "size" => Size) };
        if s.w > 0.0 { let f = (22.0 / s.h.max(s.w)).min(1.0); let (w, h) = (s.w * f, s.h * f); send!(t.image, "drawInRect:fromRect:operation:fraction:respectFlipped:hints:", rect(libm::floor((b.size.w - w) / 2.0), libm::floor((b.size.h - h) / 2.0), w, h), rect(0.0, 0.0, 0.0, 0.0), 2usize, if t.off { 0.35f64 } else { 1.0 }, true, 0usize => ()); }
        else { let w = written(or_empty(if t.title != 0 { t.title } else { t.label }), small(13.0), if t.off { PALE } else { INK }); let m = measure(w, 1e6); paint::paragraph(w, rect(libm::floor((b.size.w - m.w) / 2.0), libm::floor((b.size.h - m.h) / 2.0), m.w + 1.0, m.h)); }
    }
}
unsafe fn small(n: f64) -> Ref { send!(&raw const text::NSFont as Ref, "systemFontOfSize:", n) }
/// Le due punte di «c'è dell'altro».
unsafe fn more_sign(b: Rect) { let y = b.size.h / 2.0; for x in [b.size.w / 2.0 - 5.0, b.size.w / 2.0 + 1.0] { strokes(&[(x, y - 4.0), (x + 4.0, y), (x, y + 4.0)], INK, 1.5); } }
/// Tiene premuto finché il bottone del mouse è giù: vero se si è alzato lì sopra.
unsafe fn press(o: Ref) -> bool {
    let far = send!(&raw const found::NSDate as Ref, "distantFuture");
    let mut on = true;
    loop {
        coll::write(o, 5, on as usize);
        mark(o, bounds(o));
        let e = send!(NSApp, "nextEventMatchingMask:untilDate:inMode:dequeue:", 0x44usize, far, words("NSEventTrackingRunLoopMode"), true);
        if e == 0 { return false; }
        on = bounds(o).has(send!(o, "convertPoint:fromView:", app::ev(e).at, 0usize => Point));
        if app::ev(e).kind == 2 { coll::write(o, 5, 0); mark(o, bounds(o)); return on; }
    }
}

/// La barra. `mode`: 1 (o 0) disegni e nomi, 2 solo disegni, 3 solo nomi; `view`: la vista che la mostra; `more`: «c'è dell'altro», e che cosa.
#[derive(Default)]
struct Bar { id: Ref, del: Ref, items: Vec<Ref>, win: Ref, view: Ref, more: Ref, rest: Vec<Ref>, mode: usize, size: usize, hidden: bool, full: bool, custom: bool, saves: bool }
unsafe fn bar<'a>(o: Ref) -> &'a mut Bar { state::<Bar>(o, 1) }
unsafe extern "C" fn gone_bar(o: Ref) { let b = bar(o); for &i in &b.items { tool(i).bar = 0; objc_release(i); } if b.view != 0 { coll::write(b.view, 4, 0); } for r in [b.id, b.view, b.more] { objc_release(r); } lose::<Bar>(o, 1) }
/// Gli strumenti di partenza li decide chi ha fatto la barra.
unsafe fn fill(o: Ref) {
    let b = bar(o);
    if b.full || b.del == 0 { return; }
    b.full = true;
    if !responds(b.del, sel!("toolbarDefaultItemIdentifiers:")) { return; }
    for i in things(send!(b.del, "toolbarDefaultItemIdentifiers:", o)) { let n = bar(o).items.len(); insert(o, i, n); }
}
unsafe fn insert(o: Ref, id: Ref, at: usize) {
    let own = string(id);
    let i = if own.contains("Space") || own.contains("SeparatorItem") { auto(send!(send!(&raw const NSToolbarItem as Ref, "alloc"), "initWithItemIdentifier:", id)) } else if responds(bar(o).del, sel!("toolbar:itemForItemIdentifier:willBeInsertedIntoToolbar:")) { send!(bar(o).del, "toolbar:itemForItemIdentifier:willBeInsertedIntoToolbar:", o, id, true) } else { 0 };
    if i == 0 { return; }
    if responds(bar(o).del, sel!("toolbarWillAddItem:")) { send!(bar(o).del, "toolbarWillAddItem:", 0usize => ()); }
    tool(i).bar = o;
    let v = &mut bar(o).items;
    v.insert(at.min(v.len()), objc_retain(i));
}
class! { NSToolbar: NSObject, 1 dies gone_bar;
    - "init"(o) -> Ref { send!(o, "initWithIdentifier:", words("")) } - "initWithIdentifier:"(o, i: Ref) -> Ref { copy(&mut bar(o).id, i); o } - "identifier"(o) -> Ref { bar(o).id } - "delegate"(o) -> Ref { bar(o).del } - "setDelegate:"(o, d: Ref) { bar(o).del = d; if bar(o).win != 0 { fill(o); view::banded(bar(o).win); } }
    - "items"(o) -> Ref { fill(o); listing(bar(o).items.iter().copied()) } - "visibleItems"(o) -> Ref { listing(bar(o).items.iter().copied().filter(|&i| tool(i).face != 0 && !view(tool(i).face).hidden)) } - "insertItemWithItemIdentifier:atIndex:"(o, i: Ref, n: isize) { fill(o); insert(o, i, n.max(0) as usize); lay(o) } - "removeItemAtIndex:"(o, n: isize) { let i = bar(o).items.remove(n as usize); let f = tool(i).face; if f != 0 { send!(f, "removeFromSuperview" => ()); } tool(i).bar = 0; objc_release(i); lay(o) }
    - "isVisible"(o) -> bool { !bar(o).hidden } - "setVisible:"(o, v: bool) { bar(o).hidden = !v; if bar(o).win != 0 { view::banded(bar(o).win); } } - "displayMode"(o) -> usize { bar(o).mode } - "setDisplayMode:"(o, m: usize) { bar(o).mode = m; if bar(o).win != 0 { view::banded(bar(o).win); lay(o); } } - "sizeMode"(o) -> usize { bar(o).size } - "setSizeMode:"(o, m: usize) { bar(o).size = m }
    - "allowsUserCustomization"(o) -> bool { bar(o).custom } - "setAllowsUserCustomization:"(o, c: bool) { bar(o).custom = c } - "autosavesConfiguration"(o) -> bool { bar(o).saves } - "setAutosavesConfiguration:"(o, s: bool) { bar(o).saves = s } - "runCustomizationPalette:"(_o, _s: Ref) {} - "customizationPaletteIsRunning"(_o) -> bool { false } - "showsBaselineSeparator"(_o) -> bool { true } - "setShowsBaselineSeparator:"(_o, _s: bool) {}
    - "selectedItemIdentifier"(_o) -> Ref { 0 } - "setSelectedItemIdentifier:"(_o, _i: Ref) {} - "allowsExtensionItems"(_o) -> bool { false } - "setAllowsExtensionItems:"(_o, _a: bool) {} - "centeredItemIdentifier"(_o) -> Ref { 0 } - "setCenteredItemIdentifier:"(_o, _i: Ref) {} - "setCenteredItemIdentifiers:"(_o, _i: Ref) {}
    - "configurationDictionary"(_o) -> Ref { auto(coll::empty_map()) } - "setConfigurationFromDictionary:"(_o, _d: Ref) {}
    - "validateVisibleItems"(o) { for i in bar(o).items.clone() { let t = tool(i); if t.face != 0 && !view(t.face).hidden && !t.by_hand { send!(i, "validate" => ()); } } }
}
// La vista della barra. Campo 4: la barra.
class! { _NSToolbarView: NSView, 1;
    - "isFlipped"(_o) -> bool { true } - "mouseDownCanMoveWindow"(_o) -> bool { true }
    - "setFrameSize:"(o, s: Size) { let old = view(o).frame.size; view(o).frame.size = s; if old != s { let b = coll::field(o, 4); if b != 0 { lay(b); } } }
    - "drawRect:"(o, _r: Rect) {
        let (b, t) = (bounds(o), coll::field(o, 4));
        pill(rect(0.0, b.size.h - 1.0, b.size.w, 1.0), 0.0, LINE, None);
        if t == 0 || !named(t) { return; }
        for &i in &bar(t).items {
            let k = tool(i);
            if k.face == 0 || view(k.face).hidden || k.label == 0 { continue; }
            let (f, w) = (view(k.face).frame, written(k.label, small(11.0), if k.off { PALE } else { INK }));
            let m = measure(w, 1e6);
            paint::paragraph(w, rect(libm::floor(f.at.x + (f.size.w - m.w) / 2.0), b.size.h - m.h - 5.0, m.w + 1.0, m.h));
        }
    }
}
class! { _NSToolMore: _NSToolFace, 0;
    - "mouseDown:"(o, _e: Ref) {
        let t = coll::field(view(o).up, 4);
        if t == 0 || !press(o) { return; }
        let m = auto(notes::new(&menu::NSMenu));
        for &i in &bar(t).rest {
            let k = tool(i);
            let own = if k.menu != 0 { send!(k.menu, "copy") } else if k.act != 0 { let n = send!(send!(&raw const menu::NSMenuItem as Ref, "alloc"), "initWithTitle:action:keyEquivalent:", or_empty(k.label), k.act, words("")); send!(n, "setTarget:", k.to => ()); n } else { 0 };
            if own != 0 { send!(m, "addItem:", auto(own) => ()); }
        }
        send!(m, "popUpMenuPositioningItem:atLocation:inView:", 0usize, Point { x: 0.0, y: bounds(o).size.h }, o => bool);
    }
}
unsafe fn named(o: Ref) -> bool { bar(o).mode < 2 && bar(o).items.iter().any(|&i| tool(i).label != 0 && !string(tool(i).label).is_empty()) }
/// Quanto è alta la barra di questa finestra (zero: non c'è), e la vista che la mostra.
pub unsafe fn height(o: Ref) -> f64 { if o == 0 || bar(o).hidden { 0.0 } else if named(o) { 58.0 } else { 40.0 } }
pub unsafe fn show(o: Ref, w: Ref) -> Ref {
    if o == 0 { return 0; }
    bar(o).win = w;
    if w == 0 { return 0; }
    fill(o);
    if bar(o).view == 0 { let v = notes::new(&_NSToolbarView); coll::write(v, 4, o); bar(o).view = v; }
    bar(o).view
}
pub unsafe fn validate(o: Ref) { if o != 0 && !bar(o).hidden { send!(o, "validateVisibleItems" => ()); } }
/// Mette gli strumenti in fila: prima si allargano quelli che possono, poi gli spazi elastici; quelli che non ci stanno vanno nel menu in fondo.
unsafe fn lay(o: Ref) {
    static mut BUSY: bool = false;
    let v = bar(o).view;
    if v == 0 || BUSY { return; }
    BUSY = true;
    let all = bounds(v).size;
    let high = if named(o) { 38.0 } else { all.h - 1.0 };
    let mut w: Vec<(f64, f64, f64)> = Vec::new();
    for &i in &bar(o).items.clone() {
        let t = tool(i);
        if t.face == 0 || (t.view != 0 && t.face != t.view) {
            let f = if t.view != 0 { objc_retain(t.view) } else { let f = notes::new(&_NSToolFace); coll::write(f, 4, i); let a = send!(send!(&raw const view::NSTrackingArea as Ref, "alloc"), "initWithRect:options:owner:userInfo:", rect(0.0, 0.0, 0.0, 0.0), 0x281usize, f, 0usize); send!(f, "addTrackingArea:", a => ()); objc_release(a); f };
            let old = core::mem::replace(&mut t.face, f);
            if old != 0 { send!(old, "removeFromSuperview" => ()); objc_release(old); }
            if t.tip != 0 { send!(f, "setToolTip:", t.tip => ()); }
            send!(v, "addSubview:", f => ());
        }
        let s = if t.view != 0 { let f = view(t.view).frame.size; let n = send!(t.view, "intrinsicContentSize" => Size); let n = if is_kind(t.view, &write::NSSearchField.class) { Size { w: 180.0, h: n.h } } else { n }; let f = if n.w == 180.0 { Size { w: 0.0, h: f.h } } else { f }; let of = |min: f64, f: f64, n: f64| if min > 0.0 { min } else if f > 0.0 { f } else { n.max(20.0) }; (of(t.min.w, f.w, n.w), of(t.min.h, f.h, n.h)) } else { match t.kind { 1 => (0.0, 0.0), 2 => (16.0, 0.0), 3 => (9.0, 26.0), _ => (if t.image != 0 { 36.0 } else { measure(written(or_empty(if t.title != 0 { t.title } else { t.label }), small(13.0), INK), 1e6).w + 16.0 }, 28.0) } };
        let s = (if named(o) && t.label != 0 { s.0.max(measure(written(t.label, small(11.0), INK), 1e6).w) } else { s.0 }, s.1);
        w.push((s.0, s.1, if t.view != 0 { (t.max.w - s.0).max(0.0) } else { 0.0 }));
    }
    const EDGE: f64 = 10.0; const GAP: f64 = 8.0;
    // Quanti ce ne stanno.
    let total = |n: usize| w[..n].iter().map(|k| k.0 + GAP).sum::<f64>() - GAP + 2.0 * EDGE;
    let mut n = w.len();
    if n > 0 && total(n) > all.w { while n > 0 && total(n) + 30.0 > all.w { n -= 1; } }
    let mut free = (all.w - if n > 0 { total(n) } else { 0.0 } - if n < w.len() { 30.0 } else { 0.0 }).max(0.0);
    let items = bar(o).items.clone();
    let elastic = items[..n].iter().filter(|&&i| tool(i).kind == 1).count() as f64;
    for k in &mut w[..n] { let more = k.2.min(free); k.0 += more; free -= more; }
    let mut x = EDGE;
    for (j, &i) in items.iter().enumerate() {
        let (t, k) = (tool(i), w[j]);
        send!(t.face, "setHidden:", j >= n || matches!(t.kind, 1 | 2) => ());
        if j >= n { continue; }
        let wide = k.0 + if t.kind == 1 { free / elastic } else { 0.0 };
        if t.kind != 1 && t.kind != 2 { send!(t.face, "setFrame:", rect(libm::floor(x), libm::floor((high - k.1) / 2.0), libm::floor(wide), k.1) => ()); }
        x += wide + GAP;
    }
    bar(o).rest = items[n..].iter().copied().filter(|&i| tool(i).kind == 0).collect();
    if bar(o).more == 0 { let m = notes::new(&_NSToolMore); send!(v, "addSubview:", m => ()); bar(o).more = m; }
    let m = bar(o).more;
    send!(m, "setHidden:", bar(o).rest.is_empty() => ());
    send!(m, "setFrame:", rect(all.w - 32.0, libm::floor((high - 26.0) / 2.0), 24.0, 26.0) => ());
    mark(v, bounds(v));
    BUSY = false;
}
more! { NSWindow;
    - "toolbar"(o) -> Ref { win(o).tools }
    - "setToolbar:"(o, t: Ref) { let old = win(o).tools; if old == t { return; } if old != 0 { bar(old).win = 0; } objc_storeStrong(&mut win(o).tools, t); view::banded(o) }
    - "toggleToolbarShown:"(o, _s: Ref) { let t = win(o).tools; if t != 0 { send!(t, "setVisible:", bar(t).hidden => ()); } } - "runToolbarCustomizationPalette:"(_o, _s: Ref) {} - "toolbarStyle"(_o) -> isize { 0 } - "setToolbarStyle:"(_o, _s: isize) {}
}
