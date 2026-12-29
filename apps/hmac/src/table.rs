//! Le tabelle (`NSTableView`): righe che dà il programma, disegnate con una cella per colonna o con una vista per ogni casella. Di viste ce n'è
//! una fila solo per le righe che si vedono; quelle che escono si riusano.
use crate::app::{self, ev};
use crate::cf::{string, Range};
use crate::coll::{field, keep, listing, things};
use crate::found::{auto, words, Point, Rect, Size};
use crate::knobs::{act, knob, pill, strokes, tint, NSCell, NSControl, NSTextFieldCell};
use crate::menu::{CARD, INK, LIGHT, LINE};
use crate::nib::Reader;
use crate::objc::*;
use crate::quartz::{ctx, rect};
use crate::view::{bounds, mark, report, responds, view, win, NSView};
use crate::*;
use alloc::boxed::Box;
use alloc::vec::Vec;
#[path = "table/outline.rs"]
pub mod outline;

/// `tops`: dove comincia ogni riga, se non sono alte uguali. `live`: le righe che si vedono, coi loro pezzi; `spare`: pezzi da riusare.
/// `on`: righe a colori alterni, più d'una scelta, anche nessuna, colonne da spostare, da allargare; `pen`: la casella dove si scrive.
#[derive(Default)]
struct Grid { cols: Vec<Ref>, head: Ref, corner: Ref, gap: Size, row: f64, rows: usize, tops: Vec<f64>, data: Ref, del: Ref, picked: Vec<usize>, from: usize, twice: Sel, hit: (isize, isize), on: [bool; 5], sorts: Ref, nibs: Ref, live: Vec<(usize, Ref, Vec<Ref>)>, spare: Vec<Ref>, color: Ref, lines: usize, look: isize, fill: usize, pen: (isize, isize), busy: bool, asked: bool, tree: Option<Box<outline::Tree>> }
unsafe fn grid<'a>(o: Ref) -> &'a mut Grid { state::<Grid>(o, 5) }
unsafe extern "C" fn gone_grid(o: Ref) { let g = grid(o); for &c in &g.cols { coll::write(c, 4, 0); objc_release(c); } if g.head != 0 { coll::write(g.head, 4, 0); } for r in g.spare.drain(..).chain([g.head, g.corner, g.sorts, g.nibs, g.color]) { objc_release(r); } lose::<Grid>(o, 5) }

// Una colonna. Campi: 1 il nome, 2 la cella del titolo, 3 quella delle righe, 4 la tabella, 5-7 larghezza e limiti, 8 nascosta, non si scrive, come si allarga, 9 come ordina.
class! { NSTableColumn: NSObject, 10 dies gone_col;
    - "init"(o) -> Ref { send!(o, "initWithIdentifier:", words("")) } - "initWithIdentifier:"(o, n: Ref) -> Ref { keep(o, 1, n); sized(o, 100.0, 10.0, 1e5); coll::write(o, 8, 3 << 2); o }
    - "initWithCoder:"(o, c: Ref) -> Ref { let r = Reader(c); keep(o, 1, r.get("NSIdentifier")); keep(o, 2, r.get("NSHeaderCell")); keep(o, 3, r.get("NSDataCell")); sized(o, r.or("NSWidth", 100.0), r.or("NSMinWidth", 10.0), r.or("NSMaxWidth", 1e5)); keep(o, 9, r.get("NSSortDescriptorPrototype")); coll::write(o, 8, r.on("NSHidden") as usize | (!r.on("NSIsEditable") as usize) << 1 | (r.int("NSResizingMask") as usize & 3) << 2); o }
    - "identifier"(o) -> Ref { field(o, 1) } - "setIdentifier:"(o, n: Ref) { keep(o, 1, n) } - "tableView"(o) -> Ref { field(o, 4) } - "setTableView:"(o, t: Ref) { coll::write(o, 4, t) } - "width"(o) -> f64 { wide(o) } - "setWidth:"(o, w: f64) { if wide(o) != w { sized(o, w.clamp(real(o, 6), real(o, 7).max(real(o, 6))), real(o, 6), real(o, 7)); changed(o); } } - "minWidth"(o) -> f64 { real(o, 6) } - "setMinWidth:"(o, w: f64) { sized(o, wide(o).max(w), w, real(o, 7)); changed(o) } - "maxWidth"(o) -> f64 { real(o, 7) } - "setMaxWidth:"(o, w: f64) { sized(o, wide(o).min(w), real(o, 6), w); changed(o) }
    - "headerCell"(o) -> Ref { if field(o, 2) == 0 { let c = auto(send!(&raw const NSTableHeaderCell as Ref, "new")); keep(o, 2, c); } field(o, 2) } - "setHeaderCell:"(o, c: Ref) { keep(o, 2, c) } - "title"(o) -> Ref { send!(send!(o, "headerCell"), "stringValue") } - "setTitle:"(o, t: Ref) { send!(send!(o, "headerCell"), "setStringValue:", t => ()); let t = field(o, 4); if t != 0 && grid(t).head != 0 { mark(grid(t).head, bounds(grid(t).head)); } } - "dataCell"(o) -> Ref { if field(o, 3) == 0 { let c = auto(send!(&raw const NSTextFieldCell as Ref, "new")); keep(o, 3, c); } field(o, 3) } - "setDataCell:"(o, c: Ref) { keep(o, 3, c) } - "dataCellForRow:"(o, _r: isize) -> Ref { send!(o, "dataCell") } - "headerToolTip"(_o) -> Ref { 0 } - "setHeaderToolTip:"(_o, _t: Ref) {}
    - "isHidden"(o) -> bool { hidden(o) } - "setHidden:"(o, h: bool) { let b = field(o, 8); coll::write(o, 8, b & !1 | h as usize); changed(o) } - "isEditable"(o) -> bool { field(o, 8) & 2 == 0 } - "setEditable:"(o, e: bool) { let b = field(o, 8); coll::write(o, 8, b & !2 | (!e as usize) << 1) } - "resizingMask"(o) -> usize { field(o, 8) >> 2 & 3 } - "setResizingMask:"(o, m: usize) { let b = field(o, 8); coll::write(o, 8, b & 3 | (m & 3) << 2) } - "setResizable:"(o, r: bool) { send!(o, "setResizingMask:", if r { 3usize } else { 0 } => ()) } - "isResizable"(o) -> bool { field(o, 8) >> 2 != 0 } - "sortDescriptorPrototype"(o) -> Ref { field(o, 9) } - "setSortDescriptorPrototype:"(o, s: Ref) { keep(o, 9, s) } - "sizeToFit"(o) { let w = send!(send!(o, "headerCell"), "cellSize" => Size).w; send!(o, "setWidth:", w.max(real(o, 6)) => ()) }
}
unsafe extern "C" fn gone_col(o: Ref) { for i in [1, 2, 3, 9] { objc_release(field(o, i)); } }
unsafe fn real(o: Ref, i: usize) -> f64 { f64::from_bits(field(o, i) as u64) }
unsafe fn wide(o: Ref) -> f64 { real(o, 5) }
unsafe fn sized(o: Ref, w: f64, a: f64, z: f64) { for (i, v) in [(5, w), (6, a), (7, z)] { coll::write(o, i, v.to_bits() as usize); } }
unsafe fn hidden(c: Ref) -> bool { field(c, 8) & 1 != 0 }
unsafe fn changed(c: Ref) { let t = field(c, 4); if t != 0 { tile(t); renew(t); } }

/// Le misure: dove comincia una riga, che riga c'è a una certa altezza, dove sta una colonna.
unsafe fn top(o: Ref, i: usize) -> f64 { let g = grid(o); if g.tops.is_empty() { i as f64 * (g.row + g.gap.h) } else { g.tops[i.min(g.tops.len() - 1)] } }
unsafe fn row_at(o: Ref, y: f64) -> isize { let g = grid(o); if y < 0.0 { return -1; } let i = if g.tops.is_empty() { (y / (g.row + g.gap.h)) as usize } else { g.tops.partition_point(|t| *t <= y) - 1 }; if i < g.rows { i as isize } else { -1 } }
unsafe fn span(o: Ref, n: usize) -> (f64, f64) { let g = grid(o); let mut x = 0.0; for (i, &c) in g.cols.iter().enumerate() { let w = if hidden(c) { 0.0 } else { wide(c) + g.gap.w }; if i == n { return (x, w); } x += w; } (x, 0.0) }
unsafe fn col_at(o: Ref, x: f64) -> isize { (0..grid(o).cols.len()).find(|&i| { let (a, w) = span(o, i); x >= a && x < a + w }).map_or(-1, |i| i as isize) }
unsafe fn box_of(o: Ref, c: usize, r: usize) -> Rect { let ((x, w), g) = (span(o, c), grid(o)); let y = top(o, r); rect(x + libm::floor(g.gap.w / 2.0), y + libm::floor(g.gap.h / 2.0), (w - g.gap.w).max(0.0), top(o, r + 1) - y - g.gap.h) }
/// Dove si disegna una casella: negli alberi è spostata a destra, e un programma può dire la sua.
unsafe fn place(o: Ref, c: usize, r: usize) -> Rect { if grid(o).tree.is_some() { ask!(o, "frameOfCellAtColumn:row:", c, r => Rect) } else { box_of(o, c, r) } }
unsafe fn line_of(o: Ref, r: usize) -> Rect { let y = top(o, r); rect(0.0, y, view(o).frame.size.w, top(o, r + 1) - y) }
/// La parte che si vede, dentro la finestrella.
unsafe fn window(o: Ref) -> Rect { let up = view(o).up; if is_kind(up, &pages::NSClipView.class) { bounds(up).both(bounds(o)) } else { bounds(o) } }
/// Ogni casella è una vista del programma?
unsafe fn by_view(o: Ref) -> bool { responds(grid(o).del, sel!("tableView:viewForTableColumn:row:")) }
/// Le righe si contano la prima volta che servono, poi a ogni `reloadData`.
unsafe fn count(o: Ref) { let g = grid(o); if g.asked { return; } g.asked = true; let n = if responds(g.data, sel!("numberOfRowsInTableView:")) { send!(g.data, "numberOfRowsInTableView:", o => isize).max(0) as usize } else { 0 }; let g = grid(o); g.rows = n; g.tops.clear(); if responds(g.del, sel!("tableView:heightOfRow:")) { let (d, gap) = (g.del, g.gap.h); let mut v = alloc::vec![0.0]; for i in 0..n { let h = send!(d, "tableView:heightOfRow:", o, i => f64); v.push(v[i] + h + gap); } grid(o).tops = v; } }
/// La tabella è larga quanto le colonne e alta quanto le righe, e almeno quanto si vede.
unsafe fn tile(o: Ref) {
    if grid(o).busy { return; }
    grid(o).busy = true;
    count(o);
    let up = view(o).up;
    let room = if is_kind(up, &pages::NSClipView.class) { view(up).frame.size } else { view(o).frame.size };
    let clip = is_kind(up, &pages::NSClipView.class);
    let g = grid(o);
    let n = g.cols.len();
    // Quello che avanza va all'ultima colonna, alla prima o un po' a tutte, come dice il programma.
    if g.fill != 0 && clip && n > 0 {
        let total = span(o, n).0;
        let who: Vec<Ref> = match g.fill { 1..=3 => g.cols.iter().copied().filter(|&c| !hidden(c) && field(c, 8) & 4 != 0).collect(), 5 => g.cols.iter().copied().filter(|&c| !hidden(c)).take(1).collect(), _ => g.cols.iter().rev().copied().filter(|&c| !hidden(c)).take(1).collect() };
        let by = (room.w - total) / who.len().max(1) as f64;
        for c in who { let w = (wide(c) + by).clamp(real(c, 6), real(c, 7).max(real(c, 6))); sized(c, libm::floor(w), real(c, 6), real(c, 7)); }
    }
    let s = Size { w: if clip { span(o, n).0.max(room.w) } else { room.w }, h: if clip { top(o, grid(o).rows).max(room.h) } else { room.h } };
    if view(o).frame.size != s { send!(o, "setFrameSize:", s => ()); }
    let h = grid(o).head;
    if h != 0 { let k = view(h).frame.size.h; send!(h, "setFrameSize:", Size { w: s.w, h: k } => ()); mark(h, bounds(h)); }
    grid(o).busy = false;
    fill(o);
    mark(o, bounds(o));
}
/// La finestrella è cambiata: misure e righe da rivedere.
pub unsafe fn framed(o: Ref) { if !is_kind(o, &NSTableView.class) { return; } let c = view(o).up; let s = view(c).frame.size; let me = view(o).frame.size; let w = span(o, grid(o).cols.len()).0; if me.w != w.max(s.w) || grid(o).fill != 0 && w != s.w || me.h < s.h || me.h > top(o, grid(o).rows).max(s.h) { tile(o); } else { fill(o); } }
/// Mette le viste delle righe che si vedono e toglie quelle che non si vedono più.
unsafe fn fill(o: Ref) {
    if grid(o).busy { return; }
    let g = grid(o);
    if !by_view(o) || g.rows == 0 { if !g.live.is_empty() { drop_rows(o, |_| true); } return; }
    let r = window(o);
    if r.void() { return; }
    g.busy = true;
    let a = row_at(o, r.at.y).max(0) as usize;
    let z = match row_at(o, r.top() - 0.5) { -1 => grid(o).rows, n => n as usize + 1 };
    drop_rows(o, |i| i < a || i >= z);
    for i in a..z { if !grid(o).live.iter().any(|l| l.0 == i) { raise(o, i); } }
    let g = grid(o);
    g.busy = false;
    for r in g.spare.drain(..) { objc_autorelease(r); }
}
unsafe fn drop_rows(o: Ref, out: impl Fn(usize) -> bool) { let g = grid(o); let (gone, stay): (Vec<_>, Vec<_>) = core::mem::take(&mut g.live).into_iter().partition(|l| out(l.0)); g.live = stay; let d = g.del; for (i, v, kids) in gone { for k in kids { if k != 0 { grid(o).spare.push(objc_retain(k)); send!(k, "removeFromSuperview" => ()); } } if responds(d, sel!("tableView:didRemoveRowView:forRow:")) { send!(d, "tableView:didRemoveRowView:forRow:", o, v, i => ()); } send!(v, "removeFromSuperview" => ()); } }
unsafe fn raise(o: Ref, i: usize) {
    let d = grid(o).del;
    let mut v = if responds(d, sel!("tableView:rowViewForRow:")) { send!(d, "tableView:rowViewForRow:", o, i) } else { 0 };
    if v == 0 { v = auto(send!(&raw const NSTableRowView as Ref, "new")); }
    send!(v, "setFrame:", line_of(o, i) => ());
    let mut kids = Vec::new();
    // Un titolo è una vista sola, larga quanto la riga.
    let title = outline::group(o, i);
    for c in 0..grid(o).cols.len() {
        let col = if title { 0 } else { grid(o).cols[c] };
        if title && c > 0 || !title && hidden(col) { kids.push(0); continue; }
        let k = send!(d, "tableView:viewForTableColumn:row:", o, col, i);
        if k != 0 {
            let src = grid(o).data;
            if responds(src, sel!("tableView:objectValueForTableColumn:row:")) && responds(k, sel!("setObjectValue:")) { let x = send!(src, "tableView:objectValueForTableColumn:row:", o, col, i); send!(k, "setObjectValue:", x => ()); }
            let b = if title && grid(o).cols.len() > 1 { line_of(o, i) } else { place(o, c, i) };
            send!(k, "setFrame:", b.moved(0.0, -top(o, i)) => ());
            send!(v, "addSubview:", k => ());
        }
        kids.push(k);
    }
    grid(o).live.push((i, v, kids));
    send!(o, "addSubview:", v => ());
    fit::loosen(v);
    shade(o);
    if responds(d, sel!("tableView:didAddRowView:forRow:")) { send!(d, "tableView:didAddRowView:forRow:", o, v, i => ()); }
}
/// Le righe si contano di nuovo.
unsafe fn reload(o: Ref) { let p = grid(o).pen; if p.0 >= 0 { grid(o).pen = (-1, -1); } drop_rows(o, |_| true); let g = grid(o); g.asked = false; count(o); let g = grid(o); let n = g.rows; let old = g.picked.len(); g.picked.retain(|i| *i < n); let fell = g.picked.len() != old; tile(o); if fell { chose(o); } }
/// Tutto da capo, con le stesse righe.
unsafe fn renew(o: Ref) { drop_rows(o, |_| true); fill(o); mark(o, bounds(o)); }
/// La tabella ha i tasti: le righe scelte sono del colore pieno.
unsafe fn keen(o: Ref) -> bool { let w = view(o).win(); w != 0 && view::KEY == w && { let f = write::owner_of(win(w).first); f == o || is_kind(f, &NSView.class) && send!(f, "isDescendantOf:", o => bool) } }
/// Dice alle viste delle righe se sono scelte.
unsafe fn shade(o: Ref) { let k = keen(o); for (i, v, kids) in grid(o).live.clone() { let on = grid(o).picked.contains(&i); send!(v, "setSelected:", on => ()); send!(v, "setEmphasized:", k => ()); for c in kids { if c != 0 { tone(c, (on && k) as isize); } } } }
unsafe fn tone(v: Ref, s: isize) { if responds(v, sel!("setBackgroundStyle:")) { send!(v, "setBackgroundStyle:", s => ()); } else { for &k in view::kids(v).iter() { tone(k, s); } } }

/// Le righe scelte diventano queste; chi ascolta lo sa.
unsafe fn pick(o: Ref, mut v: Vec<usize>) { count(o); let g = grid(o); v.retain(|i| *i < g.rows); v.sort(); v.dedup(); if g.picked == v { return; } for &i in g.picked.iter().chain(&v) { mark(o, line_of(o, i)); } grid(o).picked = v; shade(o); chose(o); }
/// Dice a chi ascolta che le righe scelte sono cambiate.
unsafe fn chose(o: Ref) { match &grid(o).tree { Some(t) => report(o, t.del, "NSOutlineViewSelectionDidChangeNotification"), _ => report(o, grid(o).del, "NSTableViewSelectionDidChangeNotification") } }
/// La persona sceglie: chi ascolta può dire di no.
unsafe fn ask_pick(o: Ref, v: Vec<usize>) {
    let g = grid(o);
    let d = g.del;
    if v == g.picked || v.is_empty() && !g.on[2] { return; }
    if responds(d, sel!("selectionShouldChangeInTableView:")) && !send!(d, "selectionShouldChangeInTableView:", o => bool) { return; }
    let v = if responds(d, sel!("tableView:selectionIndexesForProposedSelection:")) { all(send!(d, "tableView:selectionIndexesForProposedSelection:", o, set_of(&v))) } else if responds(d, sel!("tableView:shouldSelectRow:")) { let old = grid(o).picked.clone(); let n = v.len(); let k: Vec<usize> = v.into_iter().filter(|&i| old.contains(&i) || send!(d, "tableView:shouldSelectRow:", o, i => bool)).collect(); if k.is_empty() && n > 0 { return; } k } else { v };
    pick(o, v)
}
unsafe fn set_of(v: &[usize]) -> Ref { let s = auto(coll::NSIndexSet_new()); for &i in v { send!(s, "addIndex:", i => ()); } s }
unsafe fn all(s: Ref) -> Vec<usize> { let mut v = Vec::new(); if s == 0 { return v; } let mut i = send!(s, "firstIndex"); while i < isize::MAX as usize { v.push(i); i = send!(s, "indexGreaterThanIndex:", i); } v }
/// Un passo con le frecce.
unsafe fn walk(o: Ref, to: isize, more: bool) { count(o); let n = grid(o).rows as isize; if n == 0 { return; } let i = to.clamp(0, n - 1) as usize; let g = grid(o); let v = if more && g.on[1] { let a = g.from; (a.min(i)..=a.max(i)).collect() } else { g.from = i; alloc::vec![i] }; ask_pick(o, v); send!(o, "scrollRowToVisible:", i => ()); }
unsafe fn last(o: Ref) -> isize { let g = grid(o); match (g.picked.first(), g.picked.last()) { (Some(&a), Some(&z)) => if a < g.from { a as isize } else { z as isize }, _ => -1 } }

/// La cella di una casella, col suo valore, pronta da disegnare.
unsafe fn cell(o: Ref, c: usize, r: usize) -> Ref { let old = core::mem::replace(&mut *&raw mut knobs::FILL, o); let k = filled(o, c, r); knobs::FILL = old; k }
unsafe fn filled(o: Ref, c: usize, r: usize) -> Ref {
    let (g, col) = (grid(o), grid(o).cols[c]);
    let mut k = if responds(g.del, sel!("tableView:dataCellForTableColumn:row:")) { send!(g.del, "tableView:dataCellForTableColumn:row:", o, col, r) } else { 0 };
    if k == 0 { k = send!(col, "dataCellForRow:", r); }
    if k == 0 { return 0; }
    let d = grid(o).data;
    if responds(d, sel!("tableView:objectValueForTableColumn:row:")) { let v = send!(d, "tableView:objectValueForTableColumn:row:", o, col, r); if is_kind(v, &text::NSAttributedString.class) { send!(k, "setAttributedStringValue:", v => ()) } else { send!(k, "setObjectValue:", v => ()) } }
    if is_kind(k, &NSCell.class) { knob(k).host = o; knob(k).middle(); }
    let on = grid(o).picked.contains(&r);
    send!(k, "setBackgroundStyle:", (on && keen(o)) as isize => ());
    let d = grid(o).del;
    if responds(d, sel!("tableView:willDisplayCell:forTableColumn:row:")) { send!(d, "tableView:willDisplayCell:forTableColumn:row:", o, k, col, r => ()); }
    k
}
/// Il valore di una casella, cambiato da chi usa il programma.
unsafe fn give(o: Ref, k: Ref, c: isize, r: isize) { let d = grid(o).data; if c >= 0 && r >= 0 && responds(d, sel!("tableView:setObjectValue:forTableColumn:row:")) { let col = grid(o).cols[c as usize]; send!(d, "tableView:setObjectValue:forTableColumn:row:", o, send!(k, "objectValue"), col, r => ()); } mark(o, bounds(o)); }
/// Si è finito di scrivere nella casella aperta.
pub unsafe fn edited(o: Ref, k: Ref) { if !is_kind(o, &NSTableView.class) { return; } let (c, r) = core::mem::replace(&mut grid(o).pen, (-1, -1)); give(o, k, c, r) }
/// Tab in una casella: per ora si esce dalla tabella.
pub unsafe fn next(_o: Ref, _ahead: bool) -> bool { false }
unsafe fn edit(o: Ref, c: isize, r: isize, whole: bool) -> bool {
    if c < 0 || r < 0 || r as usize >= grid(o).rows || c as usize >= grid(o).cols.len() { return false; }
    if by_view(o) { let v = send!(o, "viewAtColumn:row:makeIfNecessary:", c, r, false); let t = if v == 0 { 0 } else if responds(v, sel!("textField")) { send!(v, "textField") } else { v }; return is_kind(t, &knobs::NSTextField.class) && knob(t).edits() && send!(view(o).win(), "makeFirstResponder:", t => bool); }
    let col = grid(o).cols[c as usize];
    let d = grid(o).del;
    if field(col, 8) & 2 != 0 || responds(d, sel!("tableView:shouldEditTableColumn:row:")) && !send!(d, "tableView:shouldEditTableColumn:row:", o, col, r => bool) { return false; }
    let k = cell(o, c as usize, r as usize);
    if !is_kind(k, &NSTextFieldCell.class) || !knob(k).edits() { return false; }
    grid(o).pen = (c, r);
    write::begin(o, k, place(o, c as usize, r as usize).inset(2.0, 0.0), whole)
}
/// L'ordine delle righe: un clic sul titolo mette per primo il suo modo, o lo gira.
unsafe fn sort_by(o: Ref, c: Ref) { let p = field(c, 9); if p == 0 { return; } let old = things(grid(o).sorts); let same = |s: Ref| { let (a, b) = (send!(s, "key"), send!(p, "key")); a != 0 && b != 0 && string(a) == string(b) }; let first = match old.first() { Some(&s) if same(s) => send!(s, "reversedSortDescriptor"), _ => p }; send!(o, "setSortDescriptors:", listing([first].into_iter().chain(old.into_iter().filter(|&s| !same(s)))) => ()) }

unsafe fn framed_new(o: Ref, r: Rect) -> Ref { view(o).frame = r; let g = grid(o); (g.row, g.gap, g.on, g.fill, g.hit, g.pen) = (17.0, Size { w: 3.0, h: 2.0 }, [false, false, true, true, true], 4, (-1, -1), (-1, -1)); let h = auto(notes::new(&NSTableHeaderView)); send!(o, "setHeaderView:", h => ()); o }
unsafe fn from(o: Ref, r: Reader) -> Ref {
    view::from(o, r);
    let f = r.int("NSTvFlags") as u32;
    let g = grid(o);
    (g.row, g.gap, g.fill, g.lines, g.hit, g.pen) = (r.or("NSRowHeight", 17.0), Size { w: r.or("NSIntercellSpacingWidth", 3.0), h: r.or("NSIntercellSpacingHeight", 2.0) }, r.int("NSColumnAutoresizingStyle") as usize, r.int("NSGridStyleMask") as usize, (-1, -1), (-1, -1));
    g.look = r.int("NSTableViewSelectionHighlightStyle") as isize;
    g.on = [f & 0x80_0000 != 0, f & 0x800_0000 != 0, f & 0x1000_0000 != 0, f & 0x8000_0000 != 0, f & 0x4000_0000 != 0];
    for c in r.list("NSTableColumns") { coll::write(c, 4, o); grid(o).cols.push(objc_retain(c)); }
    let (h, n, k) = (r.get("NSHeaderView"), r.get("NSTableViewArchivedReusableViewsKey"), r.get("NSBackgroundColor"));
    if h != 0 { send!(o, "setHeaderView:", h => ()); }
    let g = grid(o);
    objc_storeStrong(&mut g.nibs, n); objc_storeStrong(&mut g.color, k);
    if r.has("NSDataSource") { g.data = r.get("NSDataSource"); }
    if r.has("NSDelegate") { let d = r.get("NSDelegate"); grid(o).del = d; }
    knobs::from(o, r);
    o
}
macro_rules! quiet { ($c:ident; $($s:literal $t:ty,)*) => { more! { $c; $( - $s(_o, _v: $t) {} )* } } }
quiet! { NSTableView; "setAutosaveName:" Ref, "setAutosaveTableColumns:" bool, "setAllowsTypeSelect:" bool, "setDraggingDestinationFeedbackStyle:" isize, "setVerticalMotionCanBeginDrag:" bool, "setRowSizeStyle:" isize, "setFloatsGroupRows:" bool, "setUsesAutomaticRowHeights:" bool, "setStyle:" isize, "setAllowsColumnSelection:" bool, "setUsesStaticContents:" bool, "setGroupRowStyle:" isize, "setIndicatorImage:inTableColumn:" Ref, "setHighlightedTableColumn:" Ref, "setRowActionsVisible:" bool, "setGridColor:" Ref, "setCornerView:" Ref, }
class! { NSTableView: NSControl, 1 dies gone_grid;
    - "initWithFrame:"(o, r: Rect) -> Ref { framed_new(o, r) }
    - "initWithCoder:"(o, c: Ref) -> Ref { from(o, Reader(c)) }
    - "isFlipped"(_o) -> bool { true } - "acceptsFirstResponder"(o) -> bool { !knob(o).on_off() } - "refusesFirstResponder"(_o) -> bool { false } - "becomeFirstResponder"(o) -> bool { let g = grid(o); if g.picked.is_empty() && !g.on[2] && g.rows > 0 { pick(o, alloc::vec![0]); } mark(o, bounds(o)); let l = grid(o).live.clone(); for (_, v, _) in l { send!(v, "setEmphasized:", true => ()); } true } - "resignFirstResponder"(o) -> bool { mark(o, bounds(o)); for (i, v, k) in grid(o).live.clone() { send!(v, "setEmphasized:", false => ()); if grid(o).picked.contains(&i) { for c in k { if c != 0 { tone(c, 0); } } } } true } - "becomeKeyWindow"(o) { shade(o); mark(o, bounds(o)) } - "resignKeyWindow"(o) { shade(o); mark(o, bounds(o)) } - "intrinsicContentSize"(_o) -> Size { Size { w: -1.0, h: -1.0 } } - "sizeToFit"(o) { tile(o) } - "tile"(o) { tile(o) } - "viewDidMoveToWindow"(o) { if view(o).win() != 0 { tile(o) } }
    - "dataSource"(o) -> Ref { grid(o).data } - "setDataSource:"(o, d: Ref) { if grid(o).data == d { return; } grid(o).data = d; send!(o, "reloadData" => ()) } - "delegate"(o) -> Ref { grid(o).del } - "setDelegate:"(o, d: Ref) { if grid(o).del == d { return; } grid(o).del = d; send!(o, "reloadData" => ()) }
    - "reloadData"(o) { reload(o) }
    - "noteNumberOfRowsChanged"(o) { send!(o, "reloadData" => ()) } - "reloadDataForRowIndexes:columnIndexes:"(o, r: Ref, _c: Ref) { let v = all(r); drop_rows(o, |i| v.contains(&i)); fill(o); for i in v { mark(o, line_of(o, i)); } } - "noteHeightOfRowsWithIndexesChanged:"(o, _r: Ref) { send!(o, "reloadData" => ()) } - "beginUpdates"(_o) {} - "endUpdates"(_o) {} - "insertRowsAtIndexes:withAnimation:"(o, r: Ref, _k: usize) { let v = all(r); for p in &mut grid(o).picked { for &i in &v { if i <= *p { *p += 1; } } } send!(o, "reloadData" => ()) } - "removeRowsAtIndexes:withAnimation:"(o, r: Ref, _k: usize) { let v = all(r); let g = grid(o); let n = g.picked.len(); g.picked.retain(|p| !v.contains(p)); let fell = g.picked.len() != n; for p in &mut g.picked { *p -= v.iter().filter(|i| **i < *p).count(); } send!(o, "reloadData" => ()); if fell { report(o, grid(o).del, "NSTableViewSelectionDidChangeNotification"); } } - "moveRowAtIndex:toIndex:"(o, _a: isize, _b: isize) { send!(o, "reloadData" => ()) }
    - "numberOfRows"(o) -> isize { count(o); grid(o).rows as isize } - "numberOfColumns"(o) -> isize { grid(o).cols.len() as isize } - "tableColumns"(o) -> Ref { listing(grid(o).cols.iter().copied()) } - "addTableColumn:"(o, c: Ref) { coll::write(c, 4, o); grid(o).cols.push(objc_retain(c)); tile(o); renew(o) } - "removeTableColumn:"(o, c: Ref) { let g = grid(o); if let Some(i) = g.cols.iter().position(|x| *x == c) { g.cols.remove(i); coll::write(c, 4, 0); tile(o); renew(o); objc_autorelease(c); } } - "moveColumn:toColumn:"(o, a: usize, b: usize) { let g = grid(o); if a < g.cols.len() && b < g.cols.len() && a != b { let c = g.cols.remove(a); g.cols.insert(b, c); tile(o); renew(o); report(o, grid(o).del, "NSTableViewColumnDidMoveNotification"); } }
    - "tableColumnWithIdentifier:"(o, n: Ref) -> Ref { grid(o).cols.iter().copied().find(|&c| { let k = field(c, 1); k == n || k != 0 && n != 0 && send!(k, "isEqual:", n => bool) }).unwrap_or(0) } - "columnWithIdentifier:"(o, n: Ref) -> isize { let c = send!(o, "tableColumnWithIdentifier:", n); grid(o).cols.iter().position(|x| *x == c).map_or(-1, |i| i as isize) }
    - "headerView"(o) -> Ref { grid(o).head } - "setHeaderView:"(o, h: Ref) { let old = grid(o).head; if old != 0 { coll::write(old, 4, 0); } objc_storeStrong(&mut grid(o).head, h); if h != 0 { coll::write(h, 4, o); if view(h).frame.size.h < 1.0 { view(h).frame.size.h = 24.0; } } let s = send!(o, "enclosingScrollView"); if s != 0 { send!(s, "tile" => ()); } } - "cornerView"(o) -> Ref { grid(o).corner }
    - "rowHeight"(o) -> f64 { grid(o).row } - "setRowHeight:"(o, h: f64) { grid(o).row = h; tile(o); renew(o) } - "effectiveRowSizeStyle"(_o) -> isize { 2 } - "rowSizeStyle"(_o) -> isize { 0 } - "intercellSpacing"(o) -> Size { grid(o).gap } - "setIntercellSpacing:"(o, s: Size) { grid(o).gap = s; tile(o); renew(o) } - "backgroundColor"(o) -> Ref { let c = grid(o).color; if c == 0 { tint(CARD) } else { c } } - "setBackgroundColor:"(o, c: Ref) { objc_storeStrong(&mut grid(o).color, c); mark(o, bounds(o)) } - "usesAlternatingRowBackgroundColors"(o) -> bool { grid(o).on[0] } - "setUsesAlternatingRowBackgroundColors:"(o, u: bool) { grid(o).on[0] = u; mark(o, bounds(o)) } - "gridStyleMask"(o) -> usize { grid(o).lines } - "setGridStyleMask:"(o, m: usize) { grid(o).lines = m; mark(o, bounds(o)) } - "selectionHighlightStyle"(o) -> isize { grid(o).look } - "setSelectionHighlightStyle:"(o, s: isize) { grid(o).look = s; mark(o, bounds(o)) } - "columnAutoresizingStyle"(o) -> usize { grid(o).fill } - "setColumnAutoresizingStyle:"(o, s: usize) { grid(o).fill = s }
    - "allowsMultipleSelection"(o) -> bool { grid(o).on[1] } - "setAllowsMultipleSelection:"(o, a: bool) { grid(o).on[1] = a } - "allowsEmptySelection"(o) -> bool { grid(o).on[2] } - "setAllowsEmptySelection:"(o, a: bool) { grid(o).on[2] = a } - "allowsColumnReordering"(o) -> bool { grid(o).on[3] } - "setAllowsColumnReordering:"(o, a: bool) { grid(o).on[3] = a } - "allowsColumnResizing"(o) -> bool { grid(o).on[4] } - "setAllowsColumnResizing:"(o, a: bool) { grid(o).on[4] = a } - "allowsColumnSelection"(_o) -> bool { false } - "doubleAction"(o) -> Sel { grid(o).twice } - "setDoubleAction:"(o, s: Sel) { grid(o).twice = s } - "clickedRow"(o) -> isize { grid(o).hit.1 } - "clickedColumn"(o) -> isize { grid(o).hit.0 } - "editedRow"(o) -> isize { grid(o).pen.1 } - "editedColumn"(o) -> isize { grid(o).pen.0 }
    - "sortDescriptors"(o) -> Ref { let s = grid(o).sorts; if s == 0 { listing([]) } else { s } } - "setSortDescriptors:"(o, l: Ref) { let old = objc_retain(send!(o, "sortDescriptors")); let new = auto(send!(l, "copy")); if !send!(old, "isEqual:", new => bool) { objc_storeStrong(&mut grid(o).sorts, new); let h = grid(o).head; if h != 0 { mark(h, bounds(h)); } let d = grid(o).data; if responds(d, sel!("tableView:sortDescriptorsDidChange:")) { send!(d, "tableView:sortDescriptorsDidChange:", o, old => ()); } } objc_release(old) }
    - "selectedRow"(o) -> isize { let g = grid(o); if g.picked.contains(&g.from) { g.from as isize } else { g.picked.last().map_or(-1, |i| *i as isize) } } - "selectedRowIndexes"(o) -> Ref { set_of(&grid(o).picked) } - "numberOfSelectedRows"(o) -> isize { grid(o).picked.len() as isize } - "isRowSelected:"(o, i: usize) -> bool { grid(o).picked.contains(&i) } - "selectedColumn"(_o) -> isize { -1 } - "selectedColumnIndexes"(_o) -> Ref { set_of(&[]) } - "numberOfSelectedColumns"(_o) -> isize { 0 } - "isColumnSelected:"(_o, _c: isize) -> bool { false } - "selectRowIndexes:byExtendingSelection:"(o, s: Ref, more: bool) { let mut v = all(s); if let Some(&l) = v.last() { grid(o).from = l; } if more { v.extend(&grid(o).picked); } pick(o, v) } - "selectRow:byExtendingSelection:"(o, i: usize, more: bool) { let mut v = alloc::vec![i]; grid(o).from = i; if more { v.extend(&grid(o).picked); } pick(o, v) } - "deselectRow:"(o, i: usize) { let v = grid(o).picked.iter().copied().filter(|k| *k != i).collect(); pick(o, v) } - "deselectAll:"(o, _s: Ref) { if grid(o).on[2] { pick(o, Vec::new()) } } - "selectAll:"(o, _s: Ref) { if grid(o).on[1] { count(o); let n = grid(o).rows; ask_pick(o, (0..n).collect()) } }
    - "rowAtPoint:"(o, p: Point) -> isize { count(o); if bounds(o).has(p) { row_at(o, p.y) } else { -1 } } - "columnAtPoint:"(o, p: Point) -> isize { col_at(o, p.x) } - "rectOfRow:"(o, i: usize) -> Rect { line_of(o, i) } - "rectOfColumn:"(o, c: usize) -> Rect { let (x, w) = span(o, c); rect(x, 0.0, w, view(o).frame.size.h) } - "frameOfCellAtColumn:row:"(o, c: usize, r: usize) -> Rect { box_of(o, c, r) } - "rowsInRect:"(o, r: Rect) -> Range { count(o); let r = r.both(bounds(o)); let n = grid(o).rows as isize; if r.void() || n == 0 { return Range { at: 0, n: 0 }; } let a = row_at(o, r.at.y); if a < 0 { return Range { at: 0, n: 0 }; } let z = match row_at(o, r.top() - 0.01) { -1 => n - 1, z => z }; Range { at: a, n: z - a + 1 } } - "columnIndexesInRect:"(o, r: Rect) -> Ref { let v: Vec<usize> = (0..grid(o).cols.len()).filter(|&i| { let (x, w) = span(o, i); w > 0.0 && x < r.right() && x + w > r.at.x }).collect(); set_of(&v) } - "scrollRowToVisible:"(o, i: usize) { send!(o, "scrollRectToVisible:", Rect { size: Size { w: 1.0, h: line_of(o, i).size.h }, at: Point { x: window(o).at.x, y: top(o, i) } } => bool); } - "scrollColumnToVisible:"(o, c: usize) { let (x, w) = span(o, c); send!(o, "scrollRectToVisible:", rect(x, window(o).at.y, w, 1.0) => bool); }
    - "sizeLastColumnToFit"(o) { let g = grid(o); let was = core::mem::replace(&mut g.fill, 4); tile(o); grid(o).fill = was; renew(o) }
    - "makeViewWithIdentifier:owner:"(o, n: Ref, w: Ref) -> Ref {
        if n == 0 { return 0; }
        let g = grid(o);
        if let Some(i) = g.spare.iter().position(|&v| { let k = send!(v, "identifier"); k != 0 && send!(k, "isEqual:", n => bool) }) { let v = auto(g.spare.remove(i)); send!(v, "prepareForReuse" => ()); return v; }
        let b = if g.nibs == 0 { 0 } else { cf::CFDictionaryGetValue(g.nibs, n) };
        if b == 0 { return 0; }
        let mut tops = 0;
        if !send!(b, "instantiateWithOwner:topLevelObjects:", w, &mut tops as *mut Ref => bool) { return 0; }
        let v = things(tops).into_iter().find(|&v| is_kind(v, &NSView.class)).unwrap_or(0);
        if v != 0 { send!(v, "setIdentifier:", n => ()); }
        v
    }
    - "registerNib:forIdentifier:"(o, b: Ref, n: Ref) { let g = grid(o); let d = if g.nibs == 0 { auto(coll::empty_map()) } else { auto(send!(g.nibs, "mutableCopy")) }; if b == 0 { cf::CFDictionaryRemoveValue(d, n); } else { cf::CFDictionarySetValue(d, n, b); } objc_storeStrong(&mut grid(o).nibs, d) } - "registeredNibsByIdentifier"(o) -> Ref { grid(o).nibs }
    - "viewAtColumn:row:makeIfNecessary:"(o, c: isize, r: isize, make: bool) -> Ref { let look = |o: Ref| grid(o).live.iter().find(|l| l.0 as isize == r).and_then(|l| l.2.get(c as usize).copied()).unwrap_or(0); let v = look(o); if v == 0 && make && r >= 0 && (r as usize) < grid(o).rows && by_view(o) && !grid(o).live.iter().any(|l| l.0 as isize == r) { raise(o, r as usize); return look(o); } v } - "rowViewAtRow:makeIfNecessary:"(o, r: isize, _m: bool) -> Ref { grid(o).live.iter().find(|l| l.0 as isize == r).map_or(0, |l| l.1) } - "rowForView:"(o, v: Ref) -> isize { grid(o).live.iter().find(|l| v != 0 && send!(v, "isDescendantOf:", l.1 => bool)).map_or(-1, |l| l.0 as isize) } - "columnForView:"(o, v: Ref) -> isize { grid(o).live.iter().flat_map(|l| l.2.iter().enumerate()).find(|(_, k)| **k != 0 && v != 0 && send!(v, "isDescendantOf:", **k => bool)).map_or(-1, |(i, _)| i as isize) } - "enumerateAvailableRowViewsUsingBlock:"(o, b: usize) { for (i, v, _) in grid(o).live.clone() { core::mem::transmute::<usize, extern "C" fn(usize, Ref, usize)>(arm::to((*(b as *const block::Block)).run))(b, v, i) } }
    - "preparedCellAtColumn:row:"(o, c: usize, r: usize) -> Ref { cell(o, c, r) } - "editColumn:row:withEvent:select:"(o, c: isize, r: isize, _e: Ref, s: bool) { edit(o, c, r, s); } - "currentEditor"(o) -> Ref { let w = view(o).win(); if w == 0 { return 0; } let f = win(w).first; if write::owner_of(f) == o && f != o { f } else { 0 } } - "isInUserInteraction"(_o) -> bool { false }
    - "menuForEvent:"(o, e: Ref) -> Ref { let p = send!(o, "convertPoint:fromView:", ev(e).at, 0usize => Point); grid(o).hit = (col_at(o, p.x), row_at(o, p.y)); send!(o, "menu") }
    - "keyDown:"(o, e: Ref) {
        let (k, more) = (ev(e), ev(e).mods & 0x20000 != 0);
        let page = (window(o).size.h / (grid(o).row + grid(o).gap.h)) as isize - 1;
        let at = last(o);
        match k.bare.first() {
            Some(0xF700) => if k.mods & 0x100000 != 0 { walk(o, 0, more) } else { walk(o, if at < 0 { isize::MAX } else { at - 1 }, more) },
            Some(0xF701) => if k.mods & 0x100000 != 0 { walk(o, isize::MAX, more) } else { walk(o, at + 1, more) },
            Some(c @ (0xF702 | 0xF703)) if outline::key(o, *c == 0xF703) => {}
            Some(0xF729) => walk(o, 0, more), Some(0xF72B) => walk(o, isize::MAX, more), Some(0xF72C) => walk(o, at - page.max(1), more), Some(0xF72D) => walk(o, at + page.max(1), more),
            // Invio apre quello che si apre con due clic.
            Some(13 | 3) if grid(o).twice != 0 && at >= 0 => { grid(o).hit = (0, at); let (s, t) = (grid(o).twice, knob(o).target()); send!(o, "sendAction:to:", s, t => bool); }
            Some(&c) if c > 32 && c < 0xF700 && k.mods & 0x140000 == 0 && jump(o, c, at) => {}
            _ => { let n = send!(o, "nextResponder"); if n != 0 { send!(n, "keyDown:", e => ()) } }
        }
    }
    - "mouseDown:"(o, e: Ref) {
        if knob(o).on_off() { return; }
        count(o);
        let (k, p) = (ev(e).clone(), send!(o, "convertPoint:fromView:", ev(e).at, 0usize => Point));
        let (c, r) = (col_at(o, p.x), row_at(o, p.y));
        grid(o).hit = (c, r);
        let w = view(o).win();
        if w != 0 && win(w).first != o { send!(w, "makeFirstResponder:", o => bool); }
        if r < 0 { if k.mods & 0x120000 == 0 { ask_pick(o, Vec::new()); } act(o); return; }
        let i = r as usize;
        if outline::press(o, i, p, k.mods & 0x80000 != 0) { return; }
        // Un comando dentro una casella: lo si preme, e il programma sa il valore nuovo.
        if c >= 0 && !by_view(o) {
            let (b, d) = (cell(o, c as usize, i), grid(o).del);
            if (is_kind(b, &knobs::NSButtonCell.class) || is_kind(b, &pages::NSSliderCell.class) || is_kind(b, &pages::NSSegmentedCell.class)) && (!responds(d, sel!("tableView:shouldTrackCell:forTableColumn:row:")) || send!(d, "tableView:shouldTrackCell:forTableColumn:row:", o, b, grid(o).cols[c as usize], r => bool)) {
                let b = auto(send!(b, "copy"));
                if send!(b, "trackMouse:inRect:ofView:untilMouseUp:", e, place(o, c as usize, i), o, true => bool) { give(o, b, c, r); }
                return;
            }
        }
        let g = grid(o);
        let was = g.picked.contains(&i);
        let v = if k.mods & 0x20000 != 0 && g.on[1] && !g.picked.is_empty() { let a = g.from; (a.min(i)..=a.max(i)).collect() } else if k.mods & 0x100000 != 0 && (g.on[1] || was) { g.from = i; let mut v = g.picked.clone(); if was { v.retain(|x| *x != i); } else { v.push(i); v.sort(); } v } else { g.from = i; alloc::vec![i] };
        ask_pick(o, v);
        // Finché il bottone è giù la scelta segue il puntatore.
        let far = send!(&raw const found::NSDate as Ref, "distantFuture");
        let mut now = i;
        loop {
            let e = send!(app::NSApp, "nextEventMatchingMask:untilDate:inMode:dequeue:", 0x44usize, far, words("NSEventTrackingRunLoopMode"), true);
            if e == 0 || ev(e).kind == 2 { break; }
            let y = send!(o, "convertPoint:fromView:", ev(e).at, 0usize => Point).y;
            let n = row_at(o, y.clamp(0.0, (top(o, grid(o).rows) - 1.0).max(0.0)));
            if n < 0 || n as usize == now { continue; }
            now = n as usize;
            walk(o, n, k.mods & 0x100000 == 0 && grid(o).on[1]);
        }
        if k.clicks == 2 { let s = grid(o).twice; if s != 0 { send!(o, "sendAction:to:", s, knob(o).target() => bool); } else { edit(o, c, r, true); } } else { act(o); }
    }
    - "drawRect:"(o, r: Rect) {
        count(o);
        let Some(k) = ctx(paint::here()) else { return };
        let g = grid(o);
        if g.color == 0 || paint::is_named(g.color) || paint::rgba(g.color)[3] > 0.0 { k.color(if g.color == 0 || paint::is_named(g.color) { CARD } else { paint::rgba(g.color) }); k.fill_rect(r); }
        let step = (g.row + g.gap.h).max(1.0);
        if g.on[0] { let mut i = (r.at.y / step) as usize; loop { let y = if i <= g.rows { top(o, i) } else { top(o, g.rows) + (i - g.rows) as f64 * step }; if y > r.top() { break; } if i & 1 == 1 { k.color([0.957, 0.957, 0.965, 1.0]); k.fill_rect(rect(0.0, y, view(o).frame.size.w, step)); } i += 1; } }
        if g.lines & 1 != 0 { k.color(LINE); for c in 0..g.cols.len() { let (x, w) = span(o, c); if w > 0.0 { k.fill_rect(rect(x + w - 1.0, r.at.y, 1.0, r.size.h)); } } }
        if g.lines & 2 != 0 { k.color(LINE); let a = row_at(o, r.at.y.max(0.0)); if a >= 0 { for i in a as usize..g.rows { let y = top(o, i + 1) - 1.0; if y > r.top() { break; } k.fill_rect(rect(r.at.x, y, r.size.w, 1.0)); } } }
        if by_view(o) || g.rows == 0 { return; }
        let a = row_at(o, r.at.y.max(0.0));
        if a < 0 { return; }
        let full = keen(o);
        for i in a as usize..grid(o).rows {
            let l = line_of(o, i);
            if l.at.y >= r.top() { break; }
            if grid(o).picked.contains(&i) && grid(o).look != -1 { chosen(l, full); }
            send!(o, "drawRow:clipRect:", i, r => ());
        }
    }
    - "drawRow:clipRect:"(o, i: usize, r: Rect) {
        for c in 0..grid(o).cols.len() {
            let b = place(o, c, i);
            if b.size.w <= 0.0 || b.at.x > r.right() || b.right() < r.at.x || grid(o).pen == (c as isize, i as isize) { continue; }
            let k = cell(o, c, i);
            if k == 0 { continue; }
            if let Some(x) = ctx(paint::here()) { x.save(); x.clip_rect(b); }
            send!(k, "drawWithFrame:inView:", b, o => ());
            if let Some(x) = ctx(paint::here()) { x.back(); }
        }
        outline::mark_of(o, i, 0.0);
    }
}
unsafe fn chosen(l: Rect, full: bool) { pill(l.inset(3.0, 0.5), 6.0, if full { LIGHT } else { [0.87, 0.88, 0.9, 1.0] }, None) }
/// La prossima riga che comincia con quella lettera.
unsafe fn jump(o: Ref, c: u16, at: isize) -> bool {
    let n = grid(o).rows as isize;
    let low = |c: char| c.to_lowercase().next().unwrap_or(c);
    let Some(want) = char::from_u32(c as u32).map(low) else { return false };
    let d = grid(o).data;
    if n == 0 || by_view(o) || !responds(d, sel!("tableView:objectValueForTableColumn:row:")) { return false; }
    for k in 1..=n.min(5000) {
        let i = (at + k).rem_euclid(n);
        for c in 0..grid(o).cols.len() { let v = send!(d, "tableView:objectValueForTableColumn:row:", o, grid(o).cols[c], i); if is_kind(v, &found::NSString.class) { if string(v).chars().next().map(low) == Some(want) { walk(o, i, false); return true; } break; } }
    }
    false
}

// Una riga fatta di viste. Campi: 4 scelta, 5 del colore pieno, 6 il colore dello sfondo.
class! { NSTableRowView: NSView, 4 dies gone_line;
    - "isFlipped"(_o) -> bool { true } - "isSelected"(o) -> bool { field(o, 4) != 0 } - "setSelected:"(o, s: bool) { if field(o, 4) != s as usize { coll::write(o, 4, s as usize); mark(o, bounds(o)); } } - "isEmphasized"(o) -> bool { field(o, 5) != 0 } - "setEmphasized:"(o, s: bool) { if field(o, 5) != s as usize { coll::write(o, 5, s as usize); mark(o, bounds(o)); } } - "backgroundColor"(o) -> Ref { field(o, 6) } - "setBackgroundColor:"(o, c: Ref) { keep(o, 6, c); mark(o, bounds(o)) } - "isGroupRowStyle"(_o) -> bool { false } - "setGroupRowStyle:"(_o, _g: bool) {} - "setFloating:"(_o, _g: bool) {} - "setSelectionHighlightStyle:"(_o, _g: isize) {} - "selectionHighlightStyle"(_o) -> isize { 0 } - "interiorBackgroundStyle"(o) -> isize { (field(o, 4) != 0 && field(o, 5) != 0) as isize } - "isNextRowSelected"(_o) -> bool { false } - "isPreviousRowSelected"(_o) -> bool { false } - "viewAtColumn:"(o, c: usize) -> Ref { view(o).kids.get(c).copied().unwrap_or(0) } - "numberOfColumns"(o) -> usize { view(o).kids.len() }
    - "drawRect:"(o, r: Rect) { send!(o, "drawBackgroundInRect:", r => ()); if field(o, 4) != 0 { send!(o, "drawSelectionInRect:", r => ()); } let t = view(o).up; if is_kind(t, &outline::NSOutlineView.class) { if let Some(i) = grid(t).live.iter().find(|l| l.1 == o).map(|l| l.0) { outline::mark_of(t, i, top(t, i)); } } } - "drawBackgroundInRect:"(o, r: Rect) { let c = field(o, 6); if c != 0 { if let Some(k) = ctx(paint::here()) { k.color(paint::rgba(c)); k.fill_rect(r); } } } - "drawSelectionInRect:"(o, _r: Rect) { chosen(bounds(o), field(o, 5) != 0) } - "drawSeparatorInRect:"(_o, _r: Rect) {}
}
unsafe extern "C" fn gone_line(o: Ref) { objc_release(field(o, 6)) }
// Una casella fatta di viste. Campi: 4 la scritta, 5 l'immagine, 6 il valore, 7 se sta su una riga scelta.
class! { NSTableCellView: NSView, 4 dies gone_box;
    - "textField"(o) -> Ref { field(o, 4) } - "setTextField:"(o, t: Ref) { keep(o, 4, t) } - "imageView"(o) -> Ref { field(o, 5) } - "setImageView:"(o, t: Ref) { keep(o, 5, t) } - "objectValue"(o) -> Ref { field(o, 6) } - "setObjectValue:"(o, v: Ref) { keep(o, 6, v) } - "backgroundStyle"(o) -> isize { field(o, 7) as isize } - "setBackgroundStyle:"(o, s: isize) { coll::write(o, 7, s as usize); for k in view(o).kids.clone() { tone(k, s); } } - "rowSizeStyle"(_o) -> isize { 0 } - "setRowSizeStyle:"(_o, _s: isize) {} - "draggingImageComponents"(_o) -> Ref { listing([]) }
}
unsafe extern "C" fn gone_box(o: Ref) { for i in 4..=6 { objc_release(field(o, i)); } }
class! { _NSCornerView: NSView, 0; }
class! { NSTableHeaderCell: NSTextFieldCell, 0; - "drawSortIndicatorWithFrame:inView:ascending:priority:"(_o, _r: Rect, _v: Ref, _a: bool, _p: isize) {} - "sortIndicatorRectForBounds:"(_o, r: Rect) -> Rect { rect(r.right() - 14.0, r.at.y, 14.0, r.size.h) } }
// I titoli delle colonne: un clic ordina, il bordo destro si trascina. Campo 4: la tabella.
class! { NSTableHeaderView: NSView, 1;
    - "initWithCoder:"(o, c: Ref) -> Ref { view::from(o, Reader(c)); o } - "isFlipped"(_o) -> bool { true } - "tableView"(o) -> Ref { field(o, 4) } - "setTableView:"(o, t: Ref) { coll::write(o, 4, t) } - "headerRectOfColumn:"(o, c: usize) -> Rect { let t = field(o, 4); if t == 0 { return rect(0.0, 0.0, 0.0, 0.0); } let (x, w) = span(t, c); rect(x, 0.0, w, view(o).frame.size.h) } - "columnAtPoint:"(o, p: Point) -> isize { let t = field(o, 4); if t == 0 { -1 } else { col_at(t, p.x) } } - "draggedColumn"(_o) -> isize { -1 } - "resizedColumn"(_o) -> isize { -1 }
    - "drawRect:"(o, _r: Rect) {
        let (t, b) = (field(o, 4), bounds(o));
        let Some(k) = ctx(paint::here()) else { return };
        k.color([0.975, 0.97, 0.96, 1.0]); k.fill_rect(b);
        k.color(LINE); k.fill_rect(rect(b.at.x, b.size.h - 1.0, b.size.w, 1.0));
        if t == 0 { return; }
        let first = things(grid(t).sorts).first().copied().unwrap_or(0);
        for c in 0..grid(t).cols.len() {
            let ((x, w), col) = (span(t, c), grid(t).cols[c]);
            if w <= 0.0 { continue; }
            if let Some(k) = ctx(paint::here()) { k.color(LINE); k.fill_rect(rect(x + w - 1.0, 5.0, 1.0, b.size.h - 10.0)); }
            let p = field(col, 9);
            let on = first != 0 && p != 0 && string(send!(first, "key")) == string(send!(p, "key"));
            let title = send!(send!(col, "headerCell"), "stringValue");
            let s = pages::written(title, send!(&raw const text::NSFont as Ref, "systemFontOfSize:weight:", 11.0f64, if on { 0.4f64 } else { 0.0 }), INK);
            let h = knobs::measure(s, 1e6).h;
            if let Some(k) = ctx(paint::here()) { k.save(); k.clip_rect(rect(x, 0.0, (w - if on { 18.0 } else { 4.0 }).max(0.0), b.size.h)); }
            paint::paragraph(s, rect(x + 6.0, libm::floor((b.size.h - h) / 2.0), 1e4, h));
            if let Some(k) = ctx(paint::here()) { k.back(); }
            if on { let (m, d) = (b.size.h / 2.0, if send!(first, "ascending" => bool) { 2.0 } else { -2.0 }); strokes(&[(x + w - 15.0, m + d), (x + w - 11.0, m - d), (x + w - 7.0, m + d)], INK, 1.4); }
        }
    }
    - "mouseDown:"(o, e: Ref) {
        let t = field(o, 4);
        if t == 0 { return; }
        let here = |e: Ref| send!(o, "convertPoint:fromView:", ev(e).at, 0usize => Point);
        let (x, far) = (here(e).x, send!(&raw const found::NSDate as Ref, "distantFuture"));
        let edge = (0..grid(t).cols.len()).find(|&c| { let (a, w) = span(t, c); w > 0.0 && (a + w - x).abs() < 4.0 }).filter(|&c| grid(t).on[4] && field(grid(t).cols[c], 8) & 8 != 0);
        let wait = |far: Ref| { let e = send!(app::NSApp, "nextEventMatchingMask:untilDate:inMode:dequeue:", 0x44usize, far, words("NSEventTrackingRunLoopMode"), true); if e == 0 || ev(e).kind == 2 { None } else { Some(e) } };
        if let Some(c) = edge {
            let (col, w) = (grid(t).cols[c], wide(grid(t).cols[c]));
            let was = core::mem::replace(&mut grid(t).fill, 0);
            while let Some(e) = wait(far) { send!(col, "setWidth:", w + here(e).x - x => ()); }
            grid(t).fill = was;
            report(t, grid(t).del, "NSTableViewColumnDidResizeNotification");
            return;
        }
        while wait(far).is_some() {}
        let c = col_at(t, x);
        if c < 0 { return; }
        let (col, d) = (grid(t).cols[c as usize], grid(t).del);
        sort_by(t, col);
        if responds(d, sel!("tableView:didClickTableColumn:")) { send!(d, "tableView:didClickTableColumn:", t, col => ()); }
    }
}
