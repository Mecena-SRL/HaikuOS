//! Le cose che i programmi per Mac di una volta usano ancora: griglie di celle (`NSMatrix`), caselle con l'elenco (`NSComboBox`), avvisi in
//! una riga (`NSRunAlertPanel`), foglietti che rispondono con un metodo e non con un blocco, `Gestalt`.
use crate::app::{self, NSApp};
use crate::cf::string;
use crate::coll::{self, field, listing, things};
use crate::found::{auto, words, Point, Rect, Size};
use crate::knobs::{self, NSAlert, act, held, knob, redo, strokes, within, NSButtonCell, NSControl, NSTextField, NSTextFieldCell};
use crate::menu::{INK, PALE};
use crate::nib::Reader;
use crate::objc::*;
use crate::quartz::rect;
use crate::view::{bounds, view};
use crate::*;
use alloc::vec::Vec;

/// La griglia: le celle riga per riga, quanto è grande una cella e quanto stanno lontane, quale è scelta. `kind`: 0 una sola accesa, 1 e 2 si
/// illuminano, 3 ognuna per sé.
#[derive(Default)]
struct Mesh { cells: Vec<Ref>, rows: isize, cols: isize, size: Size, gap: Size, row: isize, col: isize, kind: usize, empty: bool, proto: Ref, class: Ref, twice: Sel }
unsafe fn mesh<'a>(o: Ref) -> &'a mut Mesh { state::<Mesh>(o, 5) }
unsafe extern "C" fn gone_mesh(o: Ref) { let m = mesh(o); for c in m.cells.drain(..) { knob(c).host = 0; objc_release(c); } objc_release(m.proto); lose::<Mesh>(o, 5) }
unsafe fn cell(o: Ref, r: isize, c: isize) -> Ref { let m = mesh(o); if r < 0 || c < 0 || r >= m.rows || c >= m.cols { 0 } else { m.cells[(r * m.cols + c) as usize] } }
unsafe fn place(o: Ref, r: isize, c: isize) -> Rect { let m = mesh(o); rect(c as f64 * (m.size.w + m.gap.w), r as f64 * (m.size.h + m.gap.h), m.size.w, m.size.h) }
unsafe fn spot(o: Ref, p: Point) -> Option<(isize, isize)> { let m = mesh(o); (0..m.rows * m.cols).map(|i| (i / m.cols, i % m.cols)).find(|&(r, c)| place(o, r, c).has(p)) }
unsafe fn seat(o: Ref, x: Ref) -> Option<(isize, isize)> { let m = mesh(o); m.cells.iter().position(|c| *c == x).map(|i| (i as isize / m.cols, i as isize % m.cols)) }
unsafe fn choose(o: Ref, r: isize, c: isize) {
    let x = cell(o, r, c);
    let m = mesh(o);
    if m.kind == 0 { for &k in &m.cells { send!(k, "setState:", (k == x) as isize => ()); } }
    (m.row, m.col) = if x == 0 { (-1, -1) } else { (r, c) };
    redo(o);
}
/// Le celle diventano `r` per `c`: quelle che ci sono restano, le nuove nascono come il modello.
unsafe fn grow(o: Ref, r: isize, c: isize) {
    let (m, r, c) = (mesh(o), r.max(0), c.max(0));
    let mut new = Vec::new();
    for i in 0..r * c {
        let old = cell(o, i / c, i % c);
        new.push(if old != 0 { objc_retain(old) } else { let n = if m.proto != 0 { send!(m.proto, "copy") } else { send!(if m.class != 0 { m.class } else { &raw const NSButtonCell as Ref }, "new") }; knob(n).host = o; n });
    }
    for x in core::mem::replace(&mut m.cells, new) { objc_release(x); }
    (m.rows, m.cols) = (r, c);
    redo(o);
}
class! { NSMatrix: NSControl, 1 dies gone_mesh;
    - "initWithFrame:"(o, r: Rect) -> Ref { view(o).frame = r; mesh(o).size = Size { w: 100.0, h: 17.0 }; o }
    - "initWithFrame:mode:cellClass:numberOfRows:numberOfColumns:"(o, r: Rect, k: usize, c: Ref, y: isize, x: isize) -> Ref { let o = send!(o, "initWithFrame:", r); (mesh(o).kind, mesh(o).class) = (k, c); grow(o, y, x); if k == 0 { choose(o, 0, 0) } o }
    - "initWithFrame:mode:prototype:numberOfRows:numberOfColumns:"(o, r: Rect, k: usize, c: Ref, y: isize, x: isize) -> Ref { let o = send!(o, "initWithFrame:", r); (mesh(o).kind, mesh(o).proto) = (k, objc_retain(c)); grow(o, y, x); if k == 0 { choose(o, 0, 0) } o }
    - "initWithCoder:"(o, c: Ref) -> Ref {
        let r = Reader(c);
        view::from(o, r);
        knobs::from(o, r);
        let (m, f) = (mesh(o), r.int("NSMatrixFlags") as u32);
        m.kind = if f & 0x4000_0000 != 0 { 0 } else if f & 0x8000_0000 != 0 { 1 } else if f & 0x2000_0000 != 0 { 2 } else { 3 };
        m.empty = f & 0x1000_0000 != 0;
        (m.rows, m.cols) = (r.int("NSNumRows") as isize, r.int("NSNumCols") as isize);
        let pair = |k: &str| { let [w, h] = r.nums(k).unwrap_or_default(); Size { w, h } };
        (m.size, m.gap) = (pair("NSCellSize"), pair("NSIntercellSpacing"));
        m.proto = objc_retain(r.get("NSProtoCell"));
        m.cells = r.list("NSCells").into_iter().map(|c| objc_retain(c)).collect();
        m.cells.truncate((m.rows * m.cols).max(0) as usize);
        if m.cells.len() as isize != m.rows * m.cols { let (y, x) = (m.rows, m.cols); (m.rows, m.cols) = (if x > 0 { m.cells.len() as isize / x } else { 0 }, x); grow(o, y, x); }
        for &c in &mesh(o).cells { knob(c).host = o; }
        let (y, x) = if r.has("NSSelectedRow") { (r.int("NSSelectedRow") as isize, r.int("NSSelectedCol") as isize) } else { (-1, -1) };
        if m.kind == 0 && y >= 0 { choose(o, y, x) } else { (m.row, m.col) = (y, x); }
        o
    }
    - "cells"(o) -> Ref { listing(mesh(o).cells.iter().copied()) } - "numberOfRows"(o) -> isize { mesh(o).rows } - "numberOfColumns"(o) -> isize { mesh(o).cols } - "getNumberOfRows:columns:"(o, r: *mut isize, c: *mut isize) { if !r.is_null() { *r = mesh(o).rows; } if !c.is_null() { *c = mesh(o).cols; } }
    - "cell"(o) -> Ref { send!(o, "selectedCell") } - "cellAtRow:column:"(o, r: isize, c: isize) -> Ref { cell(o, r, c) } - "cellWithTag:"(o, t: isize) -> Ref { mesh(o).cells.iter().copied().find(|c| send!(*c, "tag" => isize) == t).unwrap_or(0) } - "putCell:atRow:column:"(o, x: Ref, r: isize, c: isize) { if cell(o, r, c) != 0 { let m = mesh(o); objc_storeStrong(&mut m.cells[(r * m.cols + c) as usize], x); knob(x).host = o; redo(o); } }
    - "selectedCell"(o) -> Ref { cell(o, mesh(o).row, mesh(o).col) } - "selectedCells"(o) -> Ref { let m = mesh(o); if m.kind == 3 || m.kind == 0 { let c = send!(o, "selectedCell"); listing((c != 0).then_some(c)) } else { listing(m.cells.iter().copied().filter(|c| send!(*c, "state" => isize) != 0)) } } - "selectedRow"(o) -> isize { mesh(o).row } - "selectedColumn"(o) -> isize { mesh(o).col }
    - "selectedTag"(o) -> isize { let c = send!(o, "selectedCell"); if c == 0 { -1 } else { send!(c, "tag" => isize) } } - "keyCell"(o) -> Ref { send!(o, "selectedCell") } - "setKeyCell:"(_o, _c: Ref) {}
    - "selectCellAtRow:column:"(o, r: isize, c: isize) { choose(o, r, c) } - "selectCell:"(o, x: Ref) { if let Some((r, c)) = seat(o, x) { choose(o, r, c) } } - "selectCellWithTag:"(o, t: isize) -> bool { let x = send!(o, "cellWithTag:", t); match seat(o, x) { Some((r, c)) if x != 0 => { choose(o, r, c); true } _ => false } } - "deselectAllCells"(o) { choose(o, -1, -1) } - "deselectSelectedCell"(o) { choose(o, -1, -1) } - "selectAll:"(_o, _s: Ref) {}
    - "setState:atRow:column:"(o, s: isize, r: isize, c: isize) { let x = cell(o, r, c); if x == 0 { return; } if mesh(o).kind == 0 { if s != 0 { choose(o, r, c) } } else { send!(x, "setState:", s => ()); redo(o) } }
    - "getRow:column:ofCell:"(o, r: *mut isize, c: *mut isize, x: Ref) -> bool { let s = seat(o, x); if let Some(s) = s { (*r, *c) = s; } s.is_some() } - "getRow:column:forPoint:"(o, r: *mut isize, c: *mut isize, p: Point) -> bool { let s = spot(o, p); if let Some(s) = s { (*r, *c) = s; } s.is_some() }
    - "cellSize"(o) -> Size { mesh(o).size } - "setCellSize:"(o, s: Size) { mesh(o).size = s; redo(o) } - "intercellSpacing"(o) -> Size { mesh(o).gap } - "setIntercellSpacing:"(o, s: Size) { mesh(o).gap = s; redo(o) } - "cellFrameAtRow:column:"(o, r: isize, c: isize) -> Rect { place(o, r, c) } - "mode"(o) -> usize { mesh(o).kind } - "setMode:"(o, k: usize) { mesh(o).kind = k } - "allowsEmptySelection"(o) -> bool { mesh(o).empty } - "setAllowsEmptySelection:"(o, e: bool) { mesh(o).empty = e }
    - "prototype"(o) -> Ref { mesh(o).proto } - "setPrototype:"(o, p: Ref) { objc_storeStrong(&mut mesh(o).proto, p) } - "cellClass"(o) -> Ref { mesh(o).class } - "setCellClass:"(o, c: Ref) { mesh(o).class = c } - "makeCellAtRow:column:"(o, r: isize, c: isize) -> Ref { cell(o, r, c) } - "renewRows:columns:"(o, r: isize, c: isize) { grow(o, r, c) } - "addRow"(o) { let m = mesh(o); grow(o, m.rows + 1, m.cols.max(1)) } - "addColumn"(o) { let m = mesh(o); grow(o, m.rows.max(1), m.cols + 1) }
    - "removeRow:"(o, r: isize) { let m = mesh(o); if r < 0 || r >= m.rows { return; } for x in m.cells.drain((r * m.cols) as usize..((r + 1) * m.cols) as usize) { objc_release(x); } m.rows -= 1; if m.row >= m.rows { m.row = m.rows - 1; } redo(o) }
    - "setEnabled:"(o, e: bool) { for &c in &mesh(o).cells { send!(c, "setEnabled:", e => ()); } redo(o) } - "isEnabled"(o) -> bool { mesh(o).cells.iter().any(|c| send!(*c, "isEnabled" => bool)) } - "sizeToCells"(o) { let s = send!(o, "intrinsicContentSize" => Size); send!(o, "setFrameSize:", s => ()) } - "sizeToFit"(o) { send!(o, "sizeToCells" => ()) } - "intrinsicContentSize"(o) -> Size { let (m, r) = (mesh(o), place(o, mesh(o).rows - 1, mesh(o).cols - 1)); if m.cells.is_empty() { Size { w: 0.0, h: 0.0 } } else { Size { w: r.right(), h: r.top() } } }
    - "stringValue"(o) -> Ref { let c = send!(o, "selectedCell"); if c == 0 { words("") } else { send!(c, "stringValue") } } - "drawCellAtRow:column:"(o, _r: isize, _c: isize) { redo(o) } - "updateCell:"(o, _c: Ref) { redo(o) } - "updateCellInside:"(o, _c: Ref) { redo(o) } - "setDoubleAction:"(o, s: Sel) { mesh(o).twice = s } - "doubleAction"(o) -> Sel { mesh(o).twice } - "setAutosizesCells:"(_o, _a: bool) {} - "setDrawsBackground:"(_o, _a: bool) {} - "setDrawsCellBackground:"(_o, _a: bool) {} - "setSelectionByRect:"(_o, _a: bool) {} - "setTabKeyTraversesCells:"(_o, _a: bool) {} - "setToolTip:forCell:"(_o, _t: Ref, _c: Ref) {} - "delegate"(o) -> Ref { knob(o).delegate() } - "setDelegate:"(o, d: Ref) { knob(o).listen(d) }
    - "drawRect:"(o, r: Rect) { let m = mesh(o); for i in 0..m.rows * m.cols { let p = place(o, i / m.cols, i % m.cols); if !p.both(r).void() { within(m.cells[i as usize], p, o); } } }
    - "mouseDown:"(o, e: Ref) {
        let Some((r, c)) = spot(o, send!(o, "convertPoint:fromView:", app::ev(e).at, 0usize => Point)) else { return };
        let x = cell(o, r, c);
        if !held(x, place(o, r, c), o) { return; }
        choose(o, r, c);
        if knob(x).acts() == 0 { act(o); }
    }
}

// La casella col suo elenco. Campi: 5 le voci, 6 chi le dà se non sono sue, 7 quale è scelta, più uno.
class! { NSComboBoxCell: NSTextFieldCell, 0; } class! { NSComboBox: NSTextField, 3 dies gone_combo;
    - "initWithCoder:"(o, c: Ref) -> Ref { let r = Reader(c); view::from(o, r); knobs::start(o); knobs::from(o, r); if let Some((i, _)) = r.peek("NSCell") { r.inside(i, || { for v in r.list("NSPopUpListData") { send!(o, "addItemWithObjectValue:", v => ()); } if r.on("NSUsesDataSource") { coll::write(o, 6, r.get("NSDataSource")); } }); } o }
    - "objectValues"(o) -> Ref { list(o) } - "numberOfItems"(o) -> isize { let d = field(o, 6); if d != 0 { send!(d, "numberOfItemsInComboBox:", o => isize) } else { things(list(o)).len() as isize } } - "itemObjectValueAtIndex:"(o, i: isize) -> Ref { let d = field(o, 6); if d != 0 { send!(d, "comboBox:objectValueForItemAtIndex:", o, i) } else { things(list(o)).get(i as usize).copied().unwrap_or(0) } }
    - "addItemWithObjectValue:"(o, v: Ref) { send!(list(o), "addObject:", v => ()) } - "addItemsWithObjectValues:"(o, v: Ref) { send!(list(o), "addObjectsFromArray:", v => ()) } - "insertItemWithObjectValue:atIndex:"(o, v: Ref, i: usize) { send!(list(o), "insertObject:atIndex:", v, i => ()) } - "removeItemAtIndex:"(o, i: usize) { send!(list(o), "removeObjectAtIndex:", i => ()) } - "removeItemWithObjectValue:"(o, v: Ref) { send!(list(o), "removeObject:", v => ()) } - "removeAllItems"(o) { send!(list(o), "removeAllObjects" => ()); coll::write(o, 7, 0) }
    - "indexOfItemWithObjectValue:"(o, v: Ref) -> isize { let i = send!(list(o), "indexOfObject:", v => isize); if i < 0 || i == isize::MAX { isize::MAX } else { i } } - "indexOfSelectedItem"(o) -> isize { field(o, 7) as isize - 1 } - "objectValueOfSelectedItem"(o) -> Ref { let i = field(o, 7) as isize - 1; if i < 0 { 0 } else { send!(o, "itemObjectValueAtIndex:", i) } }
    - "selectItemAtIndex:"(o, i: isize) { let v = send!(o, "itemObjectValueAtIndex:", i); if v != 0 { coll::write(o, 7, i as usize + 1); send!(o, "setObjectValue:", v => ()); } } - "selectItemWithObjectValue:"(o, v: Ref) { let i = send!(o, "indexOfItemWithObjectValue:", v => isize); if i != isize::MAX { send!(o, "selectItemAtIndex:", i => ()) } } - "deselectItemAtIndex:"(o, _i: isize) { coll::write(o, 7, 0) } - "scrollItemAtIndexToVisible:"(_o, _i: isize) {} - "scrollItemAtIndexToTop:"(_o, _i: isize) {}
    - "usesDataSource"(o) -> bool { field(o, 6) != 0 } - "setUsesDataSource:"(_o, _u: bool) {} - "dataSource"(o) -> Ref { field(o, 6) } - "setDataSource:"(o, d: Ref) { coll::write(o, 6, d) } - "reloadData"(_o) {} - "noteNumberOfItemsChanged"(_o) {} - "completes"(_o) -> bool { false } - "setCompletes:"(_o, _c: bool) {} - "numberOfVisibleItems"(_o) -> isize { 10 } - "setNumberOfVisibleItems:"(_o, _n: isize) {} - "hasVerticalScroller"(_o) -> bool { true } - "setHasVerticalScroller:"(_o, _h: bool) {} - "itemHeight"(_o) -> f64 { 19.0 } - "setItemHeight:"(_o, _h: f64) {} - "isButtonBordered"(_o) -> bool { false } - "setButtonBordered:"(_o, _b: bool) {}
    - "_popped:"(o, i: Ref) { send!(o, "selectItemAtIndex:", send!(i, "tag" => isize) => ()); view::report(o, knob(o).delegate(), "NSComboBoxSelectionDidChangeNotification"); act(o); }
    - "mouseDown:"(o, e: Ref) {
        let (b, p) = (bounds(o), send!(o, "convertPoint:fromView:", app::ev(e).at, 0usize => Point));
        if p.x < b.size.w - ARROW { write::click(o, e); return; }
        if !knob(o).enabled() { return; }
        view::report(o, knob(o).delegate(), "NSComboBoxWillPopUpNotification");
        let m = auto(send!(&raw const menu::NSMenu as Ref, "new"));
        for i in 0..send!(o, "numberOfItems" => isize) {
            let v = send!(o, "itemObjectValueAtIndex:", i);
            let n = send!(m, "addItemWithTitle:action:keyEquivalent:", if v == 0 { words("") } else if is_kind(v, &found::NSString.class) { v } else { send!(v, "description") }, sel!("_popped:"), words(""));
            send!(n, "setTarget:", o => ());
            send!(n, "setTag:", i => ());
        }
        send!(m, "setMinimumWidth:", b.size.w => ());
        send!(m, "popUpMenuPositioningItem:atLocation:inView:", 0usize, Point { x: 0.0, y: b.size.h }, o => bool);
        view::report(o, knob(o).delegate(), "NSComboBoxWillDismissNotification");
    }
}
/// Quanto spazio prende la freccia in fondo alla casella.
pub const ARROW: f64 = 22.0;
unsafe fn list(o: Ref) -> Ref { if field(o, 5) == 0 { coll::write(o, 5, send!(&raw const coll::NSMutableArray as Ref, "new")); } field(o, 5) }
unsafe extern "C" fn gone_combo(o: Ref) { objc_release(field(o, 5)) }
pub unsafe fn drops(o: Ref) -> bool { is_kind(o, &NSComboBox.class) }
pub unsafe fn arrow(o: Ref) { let b = bounds(o); let (x, y) = (b.size.w - ARROW / 2.0, libm::floor(b.size.h / 2.0)); strokes(&[(x - 4.0, y - 2.0), (x, y + 2.0), (x + 4.0, y - 2.0)], if knob(o).enabled() { INK } else { PALE }, 1.5) }

/// Un avviso coi bottoni di una volta: il primo dà 1, il secondo 0, il terzo -1.
pub unsafe fn panel(t: Ref, m: Ref, b: [Ref; 3]) -> Ref {
    let a = auto(send!(&raw const knobs::NSAlert as Ref, "new"));
    if t != 0 { send!(a, "setMessageText:", t => ()); }
    if m != 0 { send!(a, "setInformativeText:", m => ()); }
    for (b, n) in b.into_iter().zip([1isize, 0, -1]) { if b != 0 || n == 1 { let b = send!(a, "addButtonWithTitle:", if b == 0 { words("OK") } else { b }); view(b).tag = n; } }
    a
}
unsafe fn said(f: Ref, va: fmt::Va) -> Ref { if f == 0 { 0 } else { auto(send!(send!(&raw const found::NSString as Ref, "alloc"), "initWithFormat:arguments:", f, va)) } }
unsafe extern "C" fn v_run(t: Ref, m: Ref, a: Ref, b: Ref, c: Ref, va: fmt::Va) -> i32 { send!(panel(t, said(m, va), [a, b, c]), "runModal" => isize) as i32 }
/// Qui i registri sono finiti: il terzo bottone e il testo da comporre si leggono con gli altri.
unsafe extern "C" fn v_alert(_c: Ref, _s: Sel, t: Ref, a: Ref, b: Ref, va: fmt::Va) -> Ref { let (c, m) = (fmt::next(va) as Ref, fmt::next(va) as Ref); panel(t, said(m, va), [a, b, c]) }
found::loose! { NSAlert; + "alertWithMessageText:defaultButton:alternateButton:otherButton:informativeTextWithFormat:" "Ref|Ref|Sel|Ref|Ref|Ref|Ref" _hmac_alert; }
variadic! { _hmac_alert 5 v_alert; NSRunAlertPanel 5 v_run; NSRunInformationalAlertPanel 5 v_run; NSRunCriticalAlertPanel 5 v_run; }
c! {
    // Gli argomenti dopo il testo arrivano sullo stack: se ne prendono sei, di più non ne usa nessuno.
    fn NSBeginAlertSheet(t: Ref, a: Ref, b: Ref, c: Ref, w: Ref, d: Ref, end: Sel, gone: Sel, info: usize, m: Ref, v0: usize, v1: usize, v2: usize, v3: usize, v4: usize, v5: usize) {
        let v = [v0, v1, v2, v3, v4, v5];
        let p = panel(t, said(m, &mut fmt::List::stack(v.as_ptr().cast())), [a, b, c]);
        if w == 0 { let r = send!(p, "runModal" => isize); reply(d, end, 0, r, info); reply(d, gone, 0, r, info); return; }
        let s = knobs::sheet_of(p);
        app::later(s, app::End::Call(d, end, info));
        app::later(s, app::End::Call(d, gone, info));
        send!(p, "beginSheetModalForWindow:completionHandler:", w, 0usize => ());
    }
    /// Che Mac è: per chi lo chiede così si resta alla versione 10.16, come fa Apple.
    fn Gestalt(k: u32, o: *mut i32) -> i16 {
        *o = match &k.to_be_bytes() { b"sysv" => 0x10F0, b"sys1" => 10, b"sys2" => 16, b"sys3" => 0, b"sysa" => 10, b"proc" => 5, b"qtim" => 0x0760_0000, _ => return -5551 };
        0
    }
    /// Il nome di una codifica come sta scritto nelle pagine web.
    fn CFStringConvertIANACharSetNameToEncoding(n: Ref) -> u32 {
        match &*string(n).to_ascii_lowercase() { "utf-8" | "utf8" => 0x0800_0100, "us-ascii" | "ascii" => 0x600, "iso-8859-1" | "latin1" => 0x201, "windows-1252" => 0x500, "macintosh" => 0, "utf-16" => 0x100, "utf-16be" => 0x1000_0100, "utf-16le" => 0x1400_0100, "utf-32" => 0x0C00_0100, "shift_jis" | "x-sjis" | "cp932" => 0x420, "euc-jp" => 0x920, "gb2312" | "gbk" => 0x631, "big5" => 0xA03, "euc-kr" => 0x940, "windows-1251" => 0x502, "koi8-r" => 0xA02, _ => u32::MAX }
    }
}
also! { "NSBeginInformationalAlertSheet" NSBeginAlertSheet; "NSBeginCriticalAlertSheet" NSBeginAlertSheet; }
/// `didEnd:returnCode:contextInfo:` a chi l'aveva chiesto.
pub unsafe fn reply(to: Ref, s: Sel, who: Ref, c: isize, info: usize) { if to != 0 && s != 0 { core::mem::transmute::<*const (), extern "C" fn(Ref, Sel, Ref, isize, usize)>(objc_msgSend as *const ())(to, s, who, c, info); } }
data! { NSAppKitVersionNumber: f64 = 2685.0; NSFoundationVersionNumber: f64 = 4000.0; }
