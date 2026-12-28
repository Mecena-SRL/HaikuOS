//! Gli elenchi ad albero (`NSOutlineView`): una tabella le cui righe sono le cose aperte, una sotto l'altra. La tabella parla con un
//! interprete, che cambia «riga» in «cosa» e passa la domanda al programma.
use super::*;
use alloc::collections::BTreeSet;

/// Una riga: la cosa, chi la contiene, quanto è dentro, se si può aprire, se è aperta.
#[derive(Clone, Copy)]
struct Leaf { item: Ref, up: Ref, deep: usize, can: bool, open: bool }
/// `open`: le cose aperte; `data` e `del`: chi risponde nel programma; `col`: la colonna coi triangoli; `step`: quanto rientra un livello.
#[derive(Default)]
pub struct Tree { leaves: Vec<Leaf>, open: BTreeSet<Ref>, read: bool, data: Ref, pub del: Ref, col: Ref, step: f64, relay: Ref }
unsafe fn tree<'a>(o: Ref) -> &'a mut Tree { grid(o).tree.as_mut().expect("un albero") }
unsafe fn leaf(o: Ref, i: usize) -> Option<Leaf> { load(o); tree(o).leaves.get(i).copied() }
unsafe fn item(o: Ref, i: usize) -> Ref { leaf(o, i).map_or(0, |l| l.item) }
unsafe fn row_of(o: Ref, x: Ref) -> Option<usize> { load(o); tree(o).leaves.iter().position(|l| l.item == x) }

/// Le cose dentro `up`, e quelle dentro le aperte.
unsafe fn grow(o: Ref, up: Ref, deep: usize, out: &mut Vec<Leaf>) {
    let d = tree(o).data;
    if d == 0 || deep > 200 { return; }
    for i in 0..send!(d, "outlineView:numberOfChildrenOfItem:", o, up => isize) {
        let item = send!(d, "outlineView:child:ofItem:", o, i, up);
        let can = send!(d, "outlineView:isItemExpandable:", o, item => bool);
        let open = can && tree(o).open.contains(&item);
        out.push(Leaf { item, up, deep, can, open });
        if open { grow(o, item, deep + 1, out); }
    }
}
unsafe fn load(o: Ref) {
    if tree(o).read { return; }
    tree(o).read = true;
    let mut v = Vec::new();
    grow(o, 0, 0, &mut v);
    let t = tree(o);
    t.open = v.iter().filter(|l| l.open).map(|l| l.item).collect();
    t.leaves = v;
}
/// Cambia le righe; quelle scelte restano scelte dovunque siano finite. Se `up` si è chiusa sopra una scelta, si sceglie lei.
unsafe fn change(o: Ref, up: Ref, how: impl FnOnce(&mut Tree)) {
    let (had, old) = (grid(o).picked.clone(), &tree(o).leaves);
    let kept: Vec<Ref> = had.iter().filter_map(|&i| old.get(i)).map(|l| l.item).collect();
    how(tree(o));
    load(o);
    let mut now: Vec<usize> = tree(o).leaves.iter().enumerate().filter(|(_, l)| kept.contains(&l.item)).map(|(i, _)| i).collect();
    let lost = now.len() < had.len();
    if lost && now.is_empty() && up != 0 { now.extend(row_of(o, up)); }
    let g = grid(o);
    if let Some(&i) = now.first() { g.from = i; }
    g.picked = now;
    reload(o);
    if lost { chose(o); }
}
unsafe fn afresh(o: Ref) { change(o, 0, |t| t.read = false) }
unsafe fn news(o: Ref, what: &str, x: Ref) { let d = auto(coll::empty_map()); cf::CFDictionarySetValue(d, words("NSObject"), x); crate::view::report_with(o, tree(o).del, &["NSOutlineViewItem", what, "Notification"].concat(), d); }
unsafe fn may(o: Ref, s: Sel, x: Ref) -> bool { let d = tree(o).del; !responds(d, s) || core::mem::transmute::<*const (), unsafe extern "C" fn(Ref, Sel, Ref, Ref) -> bool>(objc_msgSend as *const ())(d, s, o, x) }
unsafe fn inside(o: Ref, x: Ref) -> Vec<Ref> { load(o); tree(o).leaves.iter().filter(|l| l.up == x).map(|l| l.item).collect() }
/// Apre una cosa (0: tutte quelle in cima) e, se si vuole, tutto quello che ha dentro.
unsafe fn expand(o: Ref, x: Ref, all: bool) {
    if let Some(i) = row_of(o, x) {
        let l = tree(o).leaves[i];
        if l.can && !l.open && may(o, sel!("outlineView:shouldExpandItem:"), x) {
            news(o, "WillExpand", x);
            tree(o).open.insert(x);
            let mut v = Vec::new();
            grow(o, x, l.deep + 1, &mut v);
            change(o, 0, |t| { t.leaves[i].open = true; t.leaves.splice(i + 1..i + 1, v); });
            news(o, "DidExpand", x);
        }
    }
    if all { for k in inside(o, x) { expand(o, k, true); } }
}
unsafe fn collapse(o: Ref, x: Ref, all: bool) {
    if all { for k in inside(o, x) { collapse(o, k, true); } }
    let Some(i) = row_of(o, x) else { return };
    let l = tree(o).leaves[i];
    if !l.open || !may(o, sel!("outlineView:shouldCollapseItem:"), x) { return; }
    news(o, "WillCollapse", x);
    change(o, x, |t| { t.open.remove(&x); t.leaves[i].open = false; let n = t.leaves[i + 1..].iter().take_while(|k| k.deep > l.deep).count(); t.leaves.drain(i + 1..i + 1 + n); });
    news(o, "DidCollapse", x);
}
unsafe fn flip(o: Ref, i: usize, all: bool) { if let Some(l) = leaf(o, i) { if l.open { collapse(o, l.item, all) } else { expand(o, l.item, all) } } }

/// È un titolo, largo quanto la tabella?
pub unsafe fn group(o: Ref, i: usize) -> bool { let Some(t) = &grid(o).tree else { return false }; let d = t.del; responds(d, sel!("outlineView:isGroupItem:")) && send!(d, "outlineView:isGroupItem:", o, item(o, i) => bool) }
/// Un clic sul triangolo di una riga; con Alt vale per tutto quello che c'è dentro.
pub unsafe fn press(o: Ref, i: usize, p: Point, all: bool) -> bool {
    if grid(o).tree.is_none() { return false; }
    let r = ask!(o, "frameOfOutlineCellAtRow:", i => Rect);
    let hit = !r.void() && r.has(p);
    if hit { flip(o, i, all); }
    hit
}
/// Freccia a destra apre, a sinistra chiude o va a chi contiene.
pub unsafe fn key(o: Ref, right: bool) -> bool {
    if grid(o).tree.is_none() { return false; }
    let i = last(o);
    let Some(l) = leaf(o, i as usize) else { return true };
    if l.can && l.open != right { flip(o, i as usize, false) } else if right && l.open { walk(o, i + 1, false) } else if !right { if let Some(u) = row_of(o, l.up) { walk(o, u as isize, false) } }
    true
}
/// Il triangolo di una riga; `by`: dove comincia chi disegna.
pub unsafe fn mark_of(o: Ref, i: usize, by: f64) {
    if grid(o).tree.is_none() { return; }
    let Some(l) = leaf(o, i).filter(|l| l.can) else { return };
    let r = ask!(o, "frameOfOutlineCellAtRow:", i => Rect);
    if r.void() { return; }
    let (x, y) = (r.at.x + r.size.w / 2.0, r.at.y + r.size.h / 2.0 - by);
    let c = if grid(o).picked.contains(&i) && keen(o) { [1.0; 4] } else { [INK[0], INK[1], INK[2], 0.6] };
    if l.open { strokes(&[(x - 4.0, y - 2.0), (x, y + 2.0), (x + 4.0, y - 2.0)], c, 1.5) } else { strokes(&[(x - 2.0, y - 4.0), (x + 2.0, y), (x - 2.0, y + 4.0)], c, 1.5) }
}
unsafe fn shift(o: Ref, c: usize) -> bool { let t = tree(o).col; grid(o).cols.get(c).is_some_and(|&k| k == t || t == 0 && c == 0) }
unsafe fn plant(o: Ref) { let relay = notes::new(&_NSOutlineRelay); coll::write(relay, 1, o); grid(o).tree = Some(Box::new(Tree { step: 16.0, relay, ..Tree::default() })); wire(o); }
unsafe fn wire(o: Ref) { let r = tree(o).relay; (grid(o).data, grid(o).del) = (r, r); }

class! { NSOutlineView: NSTableView, 0 dies gone;
    - "initWithFrame:"(o, r: Rect) -> Ref { plant(o); framed_new(o, r) }
    - "initWithCoder:"(o, c: Ref) -> Ref {
        plant(o);
        let r = Reader(c);
        from(o, r);
        let (g, t) = (grid(o), tree(o));
        // Chi era scritto nell'archivio come aiutante è del programma.
        if g.data != t.relay { t.data = g.data; }
        if g.del != t.relay { t.del = g.del; }
        t.step = r.or("NSOutlineViewIndentationPerLevelKey", 16.0);
        t.col = r.get("NSOutlineViewOutlineTableColumnKey");
        wire(o);
        o
    }
    - "dataSource"(o) -> Ref { tree(o).data } - "setDataSource:"(o, d: Ref) { if tree(o).data != d { tree(o).data = d; tree(o).open.clear(); send!(o, "reloadData" => ()) } }
    - "delegate"(o) -> Ref { tree(o).del } - "setDelegate:"(o, d: Ref) { if tree(o).del != d { tree(o).del = d; reload(o) } }
    - "reloadData"(o) { afresh(o) } - "reloadItem:"(o, x: Ref) { match row_of(o, x) { Some(i) if x != 0 => { drop_rows(o, |k| k == i); fill(o); mark(o, line_of(o, i)) } _ => afresh(o) } } - "reloadItem:reloadChildren:"(o, _x: Ref, _all: bool) { afresh(o) }
    - "insertItemsAtIndexes:inParent:withAnimation:"(o, _i: Ref, _p: Ref, _a: usize) { afresh(o) } - "removeItemsAtIndexes:inParent:withAnimation:"(o, _i: Ref, _p: Ref, _a: usize) { afresh(o) } - "moveItemAtIndex:inParent:toIndex:inParent:"(o, _i: isize, _p: Ref, _j: isize, _q: Ref) { afresh(o) }
    - "expandItem:"(o, x: Ref) { expand(o, x, false) } - "expandItem:expandChildren:"(o, x: Ref, all: bool) { expand(o, x, all) } - "collapseItem:"(o, x: Ref) { collapse(o, x, false) } - "collapseItem:collapseChildren:"(o, x: Ref, all: bool) { collapse(o, x, all) }
    - "isExpandable:"(o, x: Ref) -> bool { row_of(o, x).is_some_and(|i| tree(o).leaves[i].can) } - "isItemExpanded:"(o, x: Ref) -> bool { load(o); tree(o).open.contains(&x) }
    - "itemAtRow:"(o, i: isize) -> Ref { item(o, i as usize) } - "rowForItem:"(o, x: Ref) -> isize { row_of(o, x).map_or(-1, |i| i as isize) } - "levelForRow:"(o, i: isize) -> isize { leaf(o, i as usize).map_or(-1, |l| l.deep as isize) } - "levelForItem:"(o, x: Ref) -> isize { row_of(o, x).map_or(-1, |i| tree(o).leaves[i].deep as isize) }
    - "parentForItem:"(o, x: Ref) -> Ref { row_of(o, x).map_or(0, |i| tree(o).leaves[i].up) } - "childIndexForItem:"(o, x: Ref) -> isize { let u = send!(o, "parentForItem:", x); inside(o, u).iter().position(|k| *k == x).map_or(-1, |i| i as isize) }
    - "numberOfChildrenOfItem:"(o, x: Ref) -> isize { inside(o, x).len() as isize } - "child:ofItem:"(o, i: isize, x: Ref) -> Ref { inside(o, x).get(i as usize).copied().unwrap_or(0) }
    - "outlineTableColumn"(o) -> Ref { let t = tree(o).col; if t != 0 { t } else { grid(o).cols.first().copied().unwrap_or(0) } } - "setOutlineTableColumn:"(o, c: Ref) { tree(o).col = c; renew(o) }
    - "indentationPerLevel"(o) -> f64 { tree(o).step } - "setIndentationPerLevel:"(o, s: f64) { tree(o).step = s; renew(o) }
    - "frameOfOutlineCellAtRow:"(o, i: usize) -> Rect {
        let Some(l) = leaf(o, i).filter(|l| l.can) else { return rect(0.0, 0.0, 0.0, 0.0) };
        let c = (0..grid(o).cols.len()).find(|&c| shift(o, c)).unwrap_or(0);
        let b = line_of(o, i);
        rect(span(o, c).0 + 2.0 + l.deep as f64 * tree(o).step, b.at.y, 14.0, b.size.h)
    }
    - "frameOfCellAtColumn:row:"(o, c: usize, r: usize) -> Rect { let b = box_of(o, c, r); if !shift(o, c) { return b; } let by = (16.0 + leaf(o, r).map_or(0, |l| l.deep) as f64 * tree(o).step).min(b.size.w); rect(b.at.x + by, b.at.y, b.size.w - by, b.size.h) }
    - "indentationMarkerFollowsCell"(_o) -> bool { true } - "autoresizesOutlineColumn"(_o) -> bool { false } - "autosaveExpandedItems"(_o) -> bool { false } - "stronglyReferencesItems"(_o) -> bool { false }
}
more! { NSOutlineView; - "setDropItem:dropChildIndex:"(_o, _x: Ref, _i: isize) {} - "setIndentationMarkerFollowsCell:"(_o, _b: bool) {} - "setAutoresizesOutlineColumn:"(_o, _b: bool) {} - "setAutosaveExpandedItems:"(_o, _b: bool) {} - "setStronglyReferencesItems:"(_o, _b: bool) {} }
unsafe extern "C" fn gone(o: Ref) { objc_release(tree(o).relay) }

/// Come si chiama negli alberi una domanda delle tabelle; le ultime tre vanno a chi ha i dati.
const WAYS: [(&str, &str); 18] = [
    ("tableView:heightOfRow:", "outlineView:heightOfRowByItem:"), ("tableView:viewForTableColumn:row:", "outlineView:viewForTableColumn:item:"), ("tableView:rowViewForRow:", "outlineView:rowViewForItem:"),
    ("tableView:didAddRowView:forRow:", "outlineView:didAddRowView:forRow:"), ("tableView:didRemoveRowView:forRow:", "outlineView:didRemoveRowView:forRow:"), ("tableView:dataCellForTableColumn:row:", "outlineView:dataCellForTableColumn:item:"),
    ("tableView:willDisplayCell:forTableColumn:row:", "outlineView:willDisplayCell:forTableColumn:item:"), ("tableView:shouldSelectRow:", "outlineView:shouldSelectItem:"), ("selectionShouldChangeInTableView:", "selectionShouldChangeInOutlineView:"),
    ("tableView:selectionIndexesForProposedSelection:", "outlineView:selectionIndexesForProposedSelection:"), ("tableView:shouldEditTableColumn:row:", "outlineView:shouldEditTableColumn:item:"), ("tableView:shouldTrackCell:forTableColumn:row:", "outlineView:shouldTrackCell:forTableColumn:item:"),
    ("tableView:didClickTableColumn:", "outlineView:didClickTableColumn:"), ("tableViewColumnDidResize:", "outlineViewColumnDidResize:"), ("tableViewColumnDidMove:", "outlineViewColumnDidMove:"),
    ("tableView:objectValueForTableColumn:row:", "outlineView:objectValueForTableColumn:byItem:"), ("tableView:setObjectValue:forTableColumn:row:", "outlineView:setObjectValue:forTableColumn:byItem:"), ("tableView:sortDescriptorsDidChange:", "outlineView:sortDescriptorsDidChange:"),
];
unsafe fn del(o: Ref) -> Ref { tree(field(o, 1)).del }
unsafe fn data(o: Ref) -> Ref { tree(field(o, 1)).data }
// L'interprete. Campo 1: l'albero.
class! { _NSOutlineRelay: NSObject, 1;
    - "respondsToSelector:"(o, s: Sel) -> bool {
        let n = text(crate::runtime::sel_getName(s));
        if n == "numberOfRowsInTableView:" { return true; }
        let Some(i) = WAYS.iter().position(|w| w.0 == n) else { return false };
        crate::objc::known(WAYS[i].1.as_bytes()).is_some_and(|s| responds(if i < 15 { del(o) } else { data(o) }, s))
    }
    - "numberOfRowsInTableView:"(o, _t: Ref) -> isize { load(field(o, 1)); tree(field(o, 1)).leaves.len() as isize }
    - "tableView:heightOfRow:"(o, t: Ref, r: usize) -> f64 { send!(del(o), "outlineView:heightOfRowByItem:", t, item(t, r) => f64) }
    - "tableView:viewForTableColumn:row:"(o, t: Ref, c: Ref, r: usize) -> Ref { send!(del(o), "outlineView:viewForTableColumn:item:", t, c, item(t, r)) }
    - "tableView:rowViewForRow:"(o, t: Ref, r: usize) -> Ref { send!(del(o), "outlineView:rowViewForItem:", t, item(t, r)) }
    - "tableView:didAddRowView:forRow:"(o, t: Ref, v: Ref, r: usize) { send!(del(o), "outlineView:didAddRowView:forRow:", t, v, r => ()) }
    - "tableView:didRemoveRowView:forRow:"(o, t: Ref, v: Ref, r: usize) { send!(del(o), "outlineView:didRemoveRowView:forRow:", t, v, r => ()) }
    - "tableView:dataCellForTableColumn:row:"(o, t: Ref, c: Ref, r: usize) -> Ref { send!(del(o), "outlineView:dataCellForTableColumn:item:", t, c, item(t, r)) }
    - "tableView:willDisplayCell:forTableColumn:row:"(o, t: Ref, k: Ref, c: Ref, r: usize) { send!(del(o), "outlineView:willDisplayCell:forTableColumn:item:", t, k, c, item(t, r) => ()) }
    - "tableView:shouldSelectRow:"(o, t: Ref, r: usize) -> bool { send!(del(o), "outlineView:shouldSelectItem:", t, item(t, r) => bool) }
    - "selectionShouldChangeInTableView:"(o, t: Ref) -> bool { send!(del(o), "selectionShouldChangeInOutlineView:", t => bool) }
    - "tableView:selectionIndexesForProposedSelection:"(o, t: Ref, s: Ref) -> Ref { send!(del(o), "outlineView:selectionIndexesForProposedSelection:", t, s) }
    - "tableView:shouldEditTableColumn:row:"(o, t: Ref, c: Ref, r: usize) -> bool { send!(del(o), "outlineView:shouldEditTableColumn:item:", t, c, item(t, r) => bool) }
    - "tableView:shouldTrackCell:forTableColumn:row:"(o, t: Ref, k: Ref, c: Ref, r: usize) -> bool { send!(del(o), "outlineView:shouldTrackCell:forTableColumn:item:", t, k, c, item(t, r) => bool) }
    - "tableView:didClickTableColumn:"(o, t: Ref, c: Ref) { send!(del(o), "outlineView:didClickTableColumn:", t, c => ()) }
    - "tableViewColumnDidResize:"(o, n: Ref) { send!(del(o), "outlineViewColumnDidResize:", n => ()) } - "tableViewColumnDidMove:"(o, n: Ref) { send!(del(o), "outlineViewColumnDidMove:", n => ()) }
    - "tableView:objectValueForTableColumn:row:"(o, t: Ref, c: Ref, r: usize) -> Ref { send!(data(o), "outlineView:objectValueForTableColumn:byItem:", t, c, item(t, r)) }
    - "tableView:setObjectValue:forTableColumn:row:"(o, t: Ref, v: Ref, c: Ref, r: usize) { send!(data(o), "outlineView:setObjectValue:forTableColumn:byItem:", t, v, c, item(t, r) => ()) }
    - "tableView:sortDescriptorsDidChange:"(o, t: Ref, s: Ref) { send!(data(o), "outlineView:sortDescriptorsDidChange:", t, s => ()) }
}
