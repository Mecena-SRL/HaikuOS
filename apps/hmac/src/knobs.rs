//! I comandi di AppKit: bottoni, caselle, scritte, menu a tendina (`NSControl`) e gli avvisi (`NSAlert`), disegnati coi colori di HaikuOS.
//! Sul Mac ognuno ha dentro una «cella» che fa il lavoro; qui la cella di un comando è lui stesso, e risponde alle domande di tutti e due. Le
//! celle vere ci sono per le tabelle e per chi ne scrive di sue: hanno gli stessi campi di un comando e ne prendono in prestito i metodi.
use crate::app::NSApp;
use crate::cf::string;
use crate::coll::{field, keep, listing};
use crate::found::{auto, words, Point, Rect, Size};
use crate::nib::Reader;
use crate::menu::{copy, CARD, INK, LIGHT, LINE, NSMenu, PALE, PAPER};
use crate::notes::tell;
use crate::objc::*;
use crate::quartz::{ctx, image, rect, Path, SAME, Seg};
use crate::view::{bounds, mark, view, win, NSView, NSWindow};
use crate::*;
use alloc::vec::Vec;

/// `kind`: 0 si preme, 3 casella, 4 scelta fra più d'uno, 5 a tendina, 9 scritta. `on`: spento, bordo, sfondo, si scrive, si sceglie, una riga
/// sola, stato misto, manda sempre, trasparente, nel mezzo in altezza, manda quando si smette di scrivere, manda a ogni lettera. `host`: la vista di una cella; `cell`: la cella di un comando, se non è lui.
#[derive(Default)]
pub struct Knob { users: usize, pub host: Ref, pub cell: Ref, pub lit: bool, range: [f64; 3], text: Ref, rich: Ref, alt: Ref, hint: Ref, font: Ref, color: Ref, back: Ref, pub image: Ref, other: Ref, swaps: bool, key: Ref, value: Ref, shape: Ref, menu: Ref, to: Ref, del: Ref, act: Sel, kind: usize, pub look: usize, pub align: usize, cut: usize, size: usize, place: usize, mods: usize, state: isize, pick: isize, pulls: bool, down: bool, on: [bool; 12] }
impl Knob { pub fn range(&mut self) -> &mut [f64; 3] { &mut self.range } pub fn on_off(&self) -> bool { self.on[0] } pub fn enabled(&self) -> bool { !self.on[0] } pub fn edits(&self) -> bool { self.on[3] } pub fn picks(&self) -> bool { self.on[4] } pub fn single(&self) -> bool { self.on[5] } pub fn middle(&mut self) { self.on[9] = true; } pub fn at_end(&self) -> bool { self.on[10] } pub fn each(&self) -> bool { self.on[11] || self.on[7] } pub fn set_each(&mut self, e: bool) { self.on[11] = e; } pub fn side(&self) -> usize { self.align } pub fn delegate(&self) -> Ref { self.del } pub fn listen(&mut self, d: Ref) { self.del = d; } pub fn acts(&self) -> Sel { self.act } pub fn target(&self) -> Ref { self.to } pub fn marks(&self) -> isize { if self.kind == 9 { 0 } else { self.pick } } pub fn set_marks(&mut self, n: isize) { self.pick = n; } }
pub unsafe fn knob<'a>(o: Ref) -> &'a mut Knob { state::<Knob>(o, 4) }
unsafe extern "C" fn gone_knob(o: Ref) { let k = knob(o); if k.cell != 0 && k.cell != o { objc_release(core::mem::take(&mut k.cell)); } if k.users > 0 { k.users -= 1; if k.host == o { k.host = 0; } coll::write(o, 4, 0); return; } for r in [k.text, k.rich, k.alt, k.hint, k.font, k.color, k.back, k.image, k.other, k.key, k.value, k.shape, k.menu] { objc_release(r); } lose::<Knob>(o, 4) }
/// Va ridisegnato: una cella lo dice alla vista dove sta.
pub unsafe fn redo(o: Ref) { let v = holder(o); if v != 0 { mark(v, bounds(v)) } }
/// La tabella che sta riempiendo una casella per disegnarla: quello che cambia lì non chiede un altro disegno, se no non finisce mai.
pub static mut FILL: Ref = 0;
unsafe fn holder(o: Ref) -> Ref { let h = knob(o).host; let v = if h != 0 { h } else { o }; if v == FILL { 0 } else { v } }
/// È cambiato anche lo spazio che gli serve.
unsafe fn regrow(o: Ref) { redo(o); let v = holder(o); if v != 0 && view(v).free { fit::loosen(v); } }
pub unsafe fn font(o: Ref) -> Ref { let k = knob(o); if k.font == 0 { k.font = objc_retain(send!(&raw const text::NSFont as Ref, "systemFontOfSize:", 13.0f64)); } k.font }
pub unsafe fn tint(c: [f64; 4]) -> Ref { send!(&raw const paint::NSColor as Ref, "colorWithSRGBRed:green:blue:alpha:", c[0], c[1], c[2], c[3]) }
/// La scritta coi suoi caratteri, pronta da disegnare.
pub unsafe fn styled(o: Ref, t: Ref, c: Ref) -> Ref {
    let k = knob(o);
    if k.rich != 0 && t == k.text { return k.rich; }
    let st = auto(notes::new(&paint::NSMutableParagraphStyle));
    send!(st, "setAlignment:", k.align => ());
    let d = send!(&raw const coll::NSDictionary as Ref, "dictionaryWithObjects:forKeys:", listing([font(o), c, st]), listing([words("NSFont"), words("NSColor"), words("NSParagraphStyle")]));
    auto(send!(send!(&raw const text::NSAttributedString as Ref, "alloc"), "initWithString:attributes:", if t == 0 { words("") } else { t }, d))
}
pub unsafe fn measure(s: Ref, w: f64) -> Size { text::wrap(s, w).iter().fold(Size { w: 0.0, h: 0.0 }, |z, l| Size { w: z.w.max(libm::ceil(l.w)), h: z.h + libm::ceil(l.asc + l.desc) }) }
/// Disegna una scritta nel mezzo dell'altezza di `r`.
pub unsafe fn label(o: Ref, t: Ref, c: [f64; 4], r: Rect) { let s = styled(o, t, tint(c)); let h = measure(s, if knob(o).on[5] { 1e6 } else { r.size.w }).h; paint::paragraph(s, rect(r.at.x, r.at.y + libm::floor(((r.size.h - h) / 2.0).max(0.0)), r.size.w, h)); }
pub unsafe fn pill(r: Rect, round: f64, fill: [f64; 4], edge: Option<[f64; 4]>) {
    let Some(k) = ctx(paint::here()) else { return };
    let mut q = Path::default();
    q.round(SAME, r, round.min(r.size.w / 2.0), round.min(r.size.h / 2.0));
    k.color(fill); k.fill_path(&q);
    if let Some(e) = edge { k.color(e); k.stroke_path(&q, 1.0); }
}
pub unsafe fn strokes(v: &[(f64, f64)], c: [f64; 4], w: f64) { let Some(k) = ctx(paint::here()) else { return }; k.color(c); let q = Path(v.iter().enumerate().map(|(i, &(x, y))| if i == 0 { Seg::M(Point { x, y }) } else { Seg::L(Point { x, y }) }).collect()); k.stroke_path(&q, w) }
/// Il comando ha qualcosa da dire a chi lo ascolta.
pub unsafe fn act(o: Ref) -> bool { split::push(o); let k = knob(o); let v = if k.host != 0 { k.host } else { o }; k.act != 0 && send!(v, "sendAction:to:", k.act, k.to => bool) }
/// Segue il puntatore finché il bottone è giù; vero se è tornato su dentro il comando.
pub unsafe fn track(o: Ref) -> bool {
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

/// Il colore di una scritta: chi sta su una riga scelta diventa chiaro.
pub unsafe fn ink(o: Ref) -> Ref { let k = knob(o); if k.lit && (k.color == 0 || paint::is_named(k.color)) { tint(CARD) } else if k.color != 0 && !k.on[0] { k.color } else { tint(if k.on[0] { PALE } else { INK }) } }
/// Dove sta la scritta in un campo.
pub unsafe fn inner(o: Ref) -> Rect { let b = bounds(o); if write::searches(o) { rect(24.0, 0.0, b.size.w - 34.0, b.size.h) } else if old::drops(o) { rect(6.0, 0.0, b.size.w - 6.0 - old::ARROW, b.size.h) } else { b.inset(if knob(o).on[1] { 6.0 } else { 2.0 }, 0.0) } }
/// Il testo di un campo, senza passare da chi lo mostra in un altro modo.
pub unsafe fn set_text(o: Ref, t: Ref) { let k = knob(o); copy(&mut k.text, t); objc_storeStrong(&mut k.rich, 0); objc_storeStrong(&mut k.value, 0); redo(o) }
pub unsafe fn is_label(o: Ref) -> bool { is_kind(o, &NSTextField.class) && !knob(o).on[1] }
/// Quanto sotto la metà sta la linea su cui poggiano le lettere.
pub unsafe fn low(o: Ref) -> f64 { if !is_kind(o, &NSControl.class) { return 0.0; } let f = text::of(font(o)); (f.asc() - f.desc()) / 2.0 }
/// L'altezza di una scritta che va a capo, se è larga `w`.
pub unsafe fn tall(o: Ref, w: f64) -> Option<f64> { if !is_label(o) || knob(o).on[5] { return None; } Some(measure(send!(o, "attributedStringValue"), (w - 4.0).max(1.0)).h.max(line(o))) }
/// Una riga del suo carattere.
unsafe fn line(o: Ref) -> f64 { libm::ceil(send!(font(o), "pointSize" => f64) * 1.21) }
/// Un comando appena nato, com'è di solito uno della sua classe.
pub unsafe fn start(o: Ref) {
    let k = knob(o);
    let kind = |v: &'static Pair, c: &'static Pair| is_kind(o, &v.class) || is_kind(o, &c.class);
    if kind(&NSPopUpButton, &NSPopUpButtonCell) { (k.kind, k.on[1], k.on[5], k.pick) = (5, true, true, -1); k.menu = send!(&raw const NSMenu as Ref, "new"); send!(k.menu, "setAutoenablesItems:", false => ()); }
    else if kind(&NSButton, &NSButtonCell) { (k.on[1], k.on[5], k.align) = (true, true, 2); copy(&mut k.text, words("Button")); }
    else if is_kind(o, &NSTextField.class) { k.kind = 9; (k.on[1], k.on[2], k.on[3], k.on[4]) = (true, true, true, true); }
    else if kind(&NSTextField, &NSTextFieldCell) { k.kind = 9; k.on[5] = true; }
    if !is_kind(o, &NSControl.class) { return; }
    // Un comando con una cella scritta dal programma.
    let c = send!(runtime::object_getClass(o) as Ref, "cellClass");
    if c != 0 && !(*(c as *const Class)).ours() { let c = send!(c, "new"); adopt(o, c); objc_release(c); }
}
/// La cella `c` diventa quella del comando `o`: da adesso hanno gli stessi dati.
unsafe fn adopt(o: Ref, c: Ref) {
    if c == 0 || c == o || !is_kind(c, &NSCell.class) || knob(o).cell == c { return; }
    objc_retain(c);
    let (to, act) = (knob(o).to, knob(o).act);
    gone_knob(o);
    let k = knob(c);
    if k.users > 0 { k.users += 1; } else { k.users = 1; }
    (k.host, k.cell) = (o, c);
    if k.act == 0 { (k.to, k.act) = (to, act); }
    coll::write(o, 4, field(c, 4));
    redo(o);
}
/// Se il comando ha una cella sua la disegna lei.
pub unsafe fn custom(o: Ref) -> bool { let c = knob(o).cell; if c == 0 || c == o || !is_kind(o, &NSControl.class) { return false; } send!(c, "drawWithFrame:inView:", bounds(o), o => ()); true }

/// Quello che un comando dice di sé nei `.nib`: la sua cella si legge direttamente, se non è una scritta dal programma.
pub unsafe fn from(o: Ref, r: Reader) {
    let k = knob(o);
    if r.has("NSEnabled") { k.on[0] = !r.on("NSEnabled"); }
    for t in ["NSTag", "NSControlTag"] { if r.has(t) { view(o).tag = r.int(t) as isize; } }
    if let Some((i, c)) = r.peek("NSCell") {
        let c = if c == "NSClassSwapper" { r.inside(i, || r.text("NSClassName")).unwrap_or(c) } else { c };
        let c = runtime::objc_lookUpClass([&*c, "\0"].concat().as_ptr()) as *const Class;
        if !c.is_null() && !(*c).ours() { let off = k.on[0]; adopt(o, r.get("NSCell")); knob(o).on[0] = off; } else { r.is(i, o); r.inside(i, || absorb(o, r)); }
    }
    let k = knob(o);
    if r.has("NSControlAction") { k.act = nib::named_sel(&r.text("NSControlAction").unwrap_or_default()); k.to = r.get("NSControlTarget"); }
    if r.has("NSControlLineBreakMode") { let m = r.int("NSControlLineBreakMode") as usize; k.cut = m; k.on[5] |= m >= 2; }
    if r.has("NSDelegate") { k.del = r.get("NSDelegate"); }
}
/// I dati di una cella: due numeri fatti di bit, e il resto coi nomi.
pub unsafe fn absorb(o: Ref, r: Reader) {
    let k = knob(o);
    let (f, g) = (r.int("NSCellFlags") as u32, r.int("NSCellFlags2") as u32);
    let bit = |b: u32| f & b != 0;
    (k.on[1], k.on[3], k.on[4], k.on[5]) = (bit(0xC0_0000), bit(0x1000_0000), bit(0x20_0000), bit(0x10_0040));
    k.on[0] |= bit(0x2000_0000);
    k.state = bit(0x8000_0000) as isize;
    k.align = match g >> 26 & 7 { 4 => 0, a => a as usize };
    let c = r.get("NSContents");
    if is_kind(c, &paint::NSImage.class) { objc_storeStrong(&mut k.image, c); } else if is_kind(c, &text::NSAttributedString.class) { copy(&mut k.rich, c); copy(&mut k.text, send!(c, "string")); } else if c != 0 { copy(&mut k.text, if is_kind(c, &found::NSString.class) { c } else { send!(c, "description") }); }
    let s = r.get("NSSupport");
    if is_kind(s, &text::NSFont.class) { objc_storeStrong(&mut k.font, s); } else if is_kind(s, &paint::NSImage.class) && k.image == 0 { objc_storeStrong(&mut k.image, s); }
    objc_storeStrong(&mut k.shape, r.get("NSFormatter"));
    if r.has("NSTag") { view(o).tag = r.int("NSTag") as isize; }
    if r.has("NSAction") { k.act = nib::named_sel(&r.text("NSAction").unwrap_or_default()); k.to = r.get("NSTarget"); }
    if r.has("NSTextColor") { objc_storeStrong(&mut k.color, r.get("NSTextColor")); }
    k.on[10] = g & 0x40_0000 != 0;
    if r.has("NSBackgroundColor") { objc_storeStrong(&mut k.back, r.get("NSBackgroundColor")); }
    if k.kind == 9 { k.on[2] = r.on("NSDrawsBackground"); copy(&mut k.hint, r.get("NSPlaceholderString")); }
    if r.has("NSMaxValue") { k.range = [r.real("NSMinValue"), r.real("NSMaxValue"), r.real("NSValue")]; k.pick = r.int("NSNumberOfTickMarks") as isize; }
    if !r.has("NSButtonFlags") { return; }
    let b = r.int("NSButtonFlags") as u32;
    let bit = |n: u32| b & n != 0;
    // Una casella si riconosce dalla sua figura: oggi è quella normale, nei file vecchi l'altra.
    let mark: alloc::string::String = ["NSNormalImage", "NSAlternateImage"].into_iter().filter_map(|k| r.peek(k)).filter(|(_, c)| c == "NSButtonImageSource").filter_map(|(i, _)| r.inside(i, || r.text("NSImageName"))).collect();
    let kind = if r.has("NSAuxButtonType") { r.int("NSAuxButtonType") as usize } else if mark.contains("Switch") { 3 } else if mark.contains("Radio") { 4 } else { 7 };
    let menu = k.kind == 5;
    if !menu { k.kind = match kind { 0 | 5 | 7 => 0, k => k }; k.pick = [2, 3, 0, 1][r.int("NSButtonFlags2") as usize >> 6 & 3]; }
    (k.on[1], k.on[8], k.look) = (bit(0x80_0000) && !matches!(k.kind, 3 | 4), bit(0x8000), { let f = r.int("NSButtonFlags2") as usize; r.or("NSBezelStyle", (f & 7 | (f & 32) >> 2) as f64) as usize });
    // Dove sta l'immagine: sola, sopra, a sinistra, a destra, sotto.
    k.place = match (bit(0x40_0000), bit(0x8_0000)) { (true, true) => 6, (true, false) => 1, (false, true) => match (bit(0x20_0000), bit(0x10_0000)) { (true, true) => 2, (true, false) => 3, (false, true) => 4, _ => 5 }, _ => 0 };
    let i = r.get("NSNormalImage");
    if is_kind(i, &paint::NSImage.class) { objc_storeStrong(&mut k.image, i); }
    let i = r.get("NSAlternateImage");
    if is_kind(i, &paint::NSImage.class) { objc_storeStrong(&mut k.other, i); }
    k.swaps = kind == 2;
    copy(&mut k.alt, r.get("NSAlternateContents"));
    copy(&mut k.key, r.get("NSKeyEquivalent"));
    k.mods = (r.int("NSButtonFlags2") as usize >> 8 << 8) & 0x1E0000;
    if menu {
        let m = r.get("NSMenu");
        k.pulls = r.on("NSPullDown");
        if m != 0 { let n = if r.has("NSMenuItem") { send!(m, "indexOfItem:", r.get("NSMenuItem") => isize) } else { r.int("NSSelectedIndex") as isize }; send!(o, "setMenu:", m => ()); if !k.pulls { choose(o, n); } }
    }
}

class! { NSControl: NSView, 1 dies gone_knob;
    + "cellClass"(_c) -> Ref { 0 } + "setCellClass:"(_c, _k: Ref) {}
    - "initWithFrame:"(o, r: Rect) -> Ref { view(o).frame = r; start(o); o }
    - "initWithCoder:"(o, c: Ref) -> Ref { let r = Reader(c); view::from(o, r); start(o); from(o, r); o }
    - "drawRect:"(o, _r: Rect) { custom(o); }
    - "isFlipped"(_o) -> bool { true } - "cell"(o) -> Ref { let c = knob(o).cell; if c != 0 { c } else { o } } - "setCell:"(o, c: Ref) { adopt(o, c) } - "selectedCell"(o) -> Ref { send!(o, "cell") } - "controlView"(o) -> Ref { let h = knob(o).host; if h != 0 { h } else { o } } - "setControlView:"(o, v: Ref) { knob(o).host = v } - "acceptsFirstMouse:"(_o, _e: Ref) -> bool { false }
    - "target"(o) -> Ref { knob(o).to } - "setTarget:"(o, t: Ref) { knob(o).to = t } - "action"(o) -> Sel { knob(o).act } - "setAction:"(o, s: Sel) { knob(o).act = s }
    - "sendAction:to:"(o, s: Sel, t: Ref) -> bool { send!(NSApp, "sendAction:to:from:", s, t, o => bool) } - "sendActionOn:"(_o, m: usize) -> usize { m } - "performClick:"(o, _s: Ref) { press(o) } - "isContinuous"(o) -> bool { knob(o).on[7] } - "setContinuous:"(o, c: bool) { knob(o).on[7] = c }
    - "isEnabled"(o) -> bool { !knob(o).on[0] } - "setEnabled:"(o, e: bool) { if knob(o).on[0] == e { knob(o).on[0] = !e; redo(o); } } - "isHighlighted"(o) -> bool { knob(o).down } - "setHighlighted:"(o, h: bool) { knob(o).down = h; redo(o) } - "highlight:"(o, h: bool) { knob(o).down = h; redo(o) }
    - "stringValue"(o) -> Ref { let k = knob(o); if k.text == 0 { words("") } else { k.text } } - "setStringValue:"(o, t: Ref) { if t != 0 && is_kind(t, &text::NSAttributedString.class) { return send!(o, "setAttributedStringValue:", t => ()); } let k = knob(o); copy(&mut k.text, t); objc_storeStrong(&mut k.rich, 0); objc_storeStrong(&mut k.value, 0); regrow(o); let e = write::editor(o); if e != 0 && t != 0 { send!(e, "setString:", t => ()); } }
    - "attributedStringValue"(o) -> Ref { styled(o, knob(o).text, send!(o, "textColor")) } - "setAttributedStringValue:"(o, t: Ref) { let k = knob(o); copy(&mut k.text, if t == 0 { 0 } else { send!(t, "string") }); copy(&mut k.rich, t); regrow(o) }
    - "objectValue"(o) -> Ref { let k = knob(o); if k.value != 0 { k.value } else { send!(o, "stringValue") } } - "setObjectValue:"(o, v: Ref) { let f = knob(o).shape; let t = if v == 0 { 0 } else if f != 0 { send!(f, "stringForObjectValue:", v) } else if is_kind(v, &found::NSString.class) { v } else { send!(v, "description") }; send!(o, "setStringValue:", t => ()); objc_storeStrong(&mut knob(o).value, v) }
    - "formatter"(o) -> Ref { knob(o).shape } - "setFormatter:"(o, f: Ref) { objc_storeStrong(&mut knob(o).shape, f) } - "representedObject"(o) -> Ref { knob(o).value } - "setRepresentedObject:"(o, v: Ref) { objc_storeStrong(&mut knob(o).value, v) }
    - "intValue"(o) -> i32 { send!(send!(o, "stringValue"), "intValue" => i32) } - "integerValue"(o) -> isize { send!(send!(o, "stringValue"), "integerValue" => isize) } - "doubleValue"(o) -> f64 { send!(send!(o, "stringValue"), "doubleValue" => f64) } - "floatValue"(o) -> f32 { send!(o, "doubleValue" => f64) as f32 }
    - "setIntValue:"(o, v: i32) { send!(o, "setStringValue:", words(&alloc::format!("{v}")) => ()) } - "setIntegerValue:"(o, v: isize) { send!(o, "setStringValue:", words(&alloc::format!("{v}")) => ()) } - "setDoubleValue:"(o, v: f64) { send!(o, "setStringValue:", words(&alloc::format!("{v}")) => ()) } - "setFloatValue:"(o, v: f32) { send!(o, "setStringValue:", words(&alloc::format!("{v}")) => ()) }
    - "takeStringValueFrom:"(o, s: Ref) { send!(o, "setStringValue:", send!(s, "stringValue") => ()) } - "takeIntValueFrom:"(o, s: Ref) { send!(o, "setIntValue:", send!(s, "intValue" => i32) => ()) } - "takeDoubleValueFrom:"(o, s: Ref) { send!(o, "setDoubleValue:", send!(s, "doubleValue" => f64) => ()) } - "takeObjectValueFrom:"(o, s: Ref) { send!(o, "setObjectValue:", send!(s, "objectValue") => ()) }
    - "font"(o) -> Ref { font(o) } - "setFont:"(o, f: Ref) { objc_storeStrong(&mut knob(o).font, f); redo(o) } - "alignment"(o) -> usize { knob(o).align } - "setAlignment:"(o, a: usize) { knob(o).align = a; redo(o) } - "lineBreakMode"(o) -> usize { knob(o).cut } - "setLineBreakMode:"(o, m: usize) { let k = knob(o); (k.cut, k.on[5]) = (m, m >= 2) }
    - "usesSingleLineMode"(o) -> bool { knob(o).on[5] } - "setUsesSingleLineMode:"(o, u: bool) { knob(o).on[5] = u } - "wraps"(o) -> bool { !knob(o).on[5] } - "setWraps:"(o, w: bool) { knob(o).on[5] = !w } - "setScrollable:"(_o, _s: bool) {} - "setTruncatesLastVisibleLine:"(_o, _s: bool) {} - "setSendsActionOnEndEditing:"(o, s: bool) { knob(o).on[10] = s } - "sendsActionOnEndEditing"(o) -> bool { knob(o).on[10] } - "setBaseWritingDirection:"(_o, _s: isize) {} - "baseWritingDirection"(_o) -> isize { 0 } - "setAllowsExpansionToolTips:"(_o, _s: bool) {}
    - "controlSize"(o) -> usize { knob(o).size } - "setControlSize:"(o, s: usize) { knob(o).size = s } - "cellSize"(o) -> Size { send!(o, "intrinsicContentSize" => Size) } - "cellSizeForBounds:"(o, _r: Rect) -> Size { send!(o, "intrinsicContentSize" => Size) } - "sizeThatFits:"(o, _s: Size) -> Size { send!(o, "intrinsicContentSize" => Size) } - "fittingSize"(o) -> Size { send!(o, "intrinsicContentSize" => Size) }
    - "sizeToFit"(o) { let s = send!(o, "intrinsicContentSize" => Size); send!(o, "setFrameSize:", s => ()) } - "invalidateIntrinsicContentSizeForCell:"(o, _c: Ref) { send!(o, "invalidateIntrinsicContentSize" => ()) } - "updateCell:"(o, _c: Ref) { redo(o) } - "updateCellInside:"(o, _c: Ref) { redo(o) } - "validateEditing"(_o) {} - "abortEditing"(o) -> bool { write::close(o, true) } - "currentEditor"(o) -> Ref { write::editor(o) } - "refusesFirstResponder"(_o) -> bool { true } - "setRefusesFirstResponder:"(_o, _r: bool) {}
    - "textColor"(o) -> Ref { ink(o) } - "setTextColor:"(o, c: Ref) { objc_storeStrong(&mut knob(o).color, c); redo(o) } - "backgroundColor"(o) -> Ref { let k = knob(o); if k.back != 0 { k.back } else { tint(CARD) } } - "setBackgroundColor:"(o, c: Ref) { objc_storeStrong(&mut knob(o).back, c); redo(o) } - "backgroundStyle"(o) -> isize { knob(o).lit as isize } - "setBackgroundStyle:"(o, s: isize) { if knob(o).lit != (s == 1) { knob(o).lit = s == 1; redo(o); } } - "interiorBackgroundStyle"(o) -> isize { knob(o).lit as isize }
    - "image"(o) -> Ref { knob(o).image } - "setImage:"(o, i: Ref) { objc_storeStrong(&mut knob(o).image, i); regrow(o) } - "isBordered"(o) -> bool { knob(o).on[1] } - "setBordered:"(o, b: bool) { knob(o).on[1] = b; redo(o) } - "isBezeled"(o) -> bool { knob(o).on[1] } - "setBezeled:"(o, b: bool) { knob(o).on[1] = b; redo(o) } - "bezelStyle"(o) -> usize { knob(o).look } - "setBezelStyle:"(o, s: usize) { knob(o).look = s }
    - "state"(o) -> isize { knob(o).state } - "setState:"(o, s: isize) { if knob(o).state != s { knob(o).state = s; redo(o); } } - "setNextState"(o) { let s = (knob(o).state == 0) as isize; send!(o, "setState:", s => ()) } - "allowsMixedState"(o) -> bool { knob(o).on[6] } - "setAllowsMixedState:"(o, a: bool) { knob(o).on[6] = a }
}
unsafe fn made(c: Ref, title: Ref, kind: usize, to: Ref, act: Sel) -> Ref { let b = auto(send!(c, "new")); send!(b, "setButtonType:", kind => ()); send!(b, "setTitle:", title => ()); (knob(b).to, knob(b).act) = (to, act); send!(b, "sizeToFit" => ()); b }
class! { NSButton: NSControl, 0;
    + "buttonWithTitle:target:action:"(c, t: Ref, o: Ref, s: Sel) -> Ref { made(c, t, 7, o, s) } + "checkboxWithTitle:target:action:"(c, t: Ref, o: Ref, s: Sel) -> Ref { made(c, t, 3, o, s) } + "radioButtonWithTitle:target:action:"(c, t: Ref, o: Ref, s: Sel) -> Ref { made(c, t, 4, o, s) } + "buttonWithImage:target:action:"(c, i: Ref, o: Ref, s: Sel) -> Ref { let b = made(c, 0, 7, o, s); send!(b, "setImage:", i => ()); send!(b, "sizeToFit" => ()); b }
    - "intValue"(o) -> i32 { knob(o).state as i32 } - "integerValue"(o) -> isize { knob(o).state } - "doubleValue"(o) -> f64 { knob(o).state as f64 } - "setIntValue:"(o, v: i32) { send!(o, "setState:", v as isize => ()) } - "setIntegerValue:"(o, v: isize) { send!(o, "setState:", v => ()) } - "objectValue"(o) -> Ref { found::number(knob(o).state as i64) } - "setObjectValue:"(o, v: Ref) { send!(o, "setState:", found::int(v) as isize => ()) }
    - "title"(o) -> Ref { let t = knob(o).text; if t == 0 { words("") } else { t } } - "setTitle:"(o, t: Ref) { let k = knob(o); copy(&mut k.text, t); objc_storeStrong(&mut k.rich, 0); regrow(o) } - "alternateTitle"(o) -> Ref { knob(o).alt } - "setAlternateTitle:"(o, t: Ref) { copy(&mut knob(o).alt, t) } - "attributedTitle"(o) -> Ref { send!(o, "attributedStringValue") } - "setAttributedTitle:"(o, t: Ref) { send!(o, "setAttributedStringValue:", t => ()) } - "alternateImage"(o) -> Ref { knob(o).other } - "setAlternateImage:"(o, i: Ref) { objc_storeStrong(&mut knob(o).other, i); redo(o) }
    - "setButtonType:"(o, k: usize) { let b = knob(o); b.kind = match k { 0 | 5 | 7 => 0, k => k }; b.swaps = k == 2; if matches!(k, 3 | 4) { b.align = 0; b.on[1] = false; } redo(o) } - "imagePosition"(o) -> usize { knob(o).place } - "setImagePosition:"(o, p: usize) { knob(o).place = p; redo(o) } - "imageScaling"(o) -> isize { knob(o).pick } - "setImageScaling:"(o, s: isize) { knob(o).pick = s; redo(o) } - "imageHugsTitle"(_o) -> bool { true } - "setImageHugsTitle:"(_o, _s: bool) {}
    - "isTransparent"(o) -> bool { knob(o).on[8] } - "setTransparent:"(o, t: bool) { knob(o).on[8] = t; redo(o) } - "showsBorderOnlyWhileMouseInside"(_o) -> bool { false } - "setShowsBorderOnlyWhileMouseInside:"(_o, _s: bool) {} - "setHighlightsBy:"(_o, _s: usize) {} - "setShowsStateBy:"(o, s: usize) { knob(o).swaps = s & 1 != 0; redo(o) } - "showsStateBy"(o) -> usize { knob(o).swaps as usize } - "setSound:"(_o, _s: Ref) {} - "setHasDestructiveAction:"(_o, _s: bool) {} - "setBezelColor:"(_o, _s: Ref) {} - "setContentTintColor:"(_o, _s: Ref) {} - "setPeriodicDelay:interval:"(_o, _a: f32, _b: f32) {} - "setGradientType:"(_o, _g: usize) {}
    - "keyEquivalent"(o) -> Ref { let k = knob(o).key; if k == 0 { words("") } else { k } } - "setKeyEquivalent:"(o, k: Ref) { copy(&mut knob(o).key, k); redo(o) } - "keyEquivalentModifierMask"(o) -> usize { knob(o).mods } - "setKeyEquivalentModifierMask:"(o, m: usize) { knob(o).mods = m }
    - "performKeyEquivalent:"(o, e: Ref) -> bool { let (k, e) = (knob(o), app::ev(e)); if k.on[0] || k.key == 0 || view(o).hidden { return false; } let t = string(k.key); let hit = !t.is_empty() && alloc::string::String::from_utf16_lossy(&e.bare) == t && e.mods & 0x1C0000 == k.mods & 0x1C0000; if hit { press(o); } hit }
    - "mouseDown:"(o, _e: Ref) { if !knob(o).on[0] && track(o) { press(o); } }
    - "intrinsicContentSize"(o) -> Size {
        let k = knob(o);
        if helps(k) { return Size { w: 28.0, h: 28.0 }; }
        let t = if k.place == 1 { Size { w: 0.0, h: 0.0 } } else { measure(styled(o, k.text, tint(INK)), 1e6) };
        let i = if k.image == 0 { t } else { let i = send!(k.image, "size" => Size); Size { w: i.w + if t.w > 0.0 { t.w + 6.0 } else { 0.0 }, h: i.h.max(t.h) } };
        match k.kind { 3 | 4 => Size { w: i.w + 24.0, h: i.h.max(18.0) }, _ if !k.on[1] => i, _ if k.look == 15 => Size { w: i.w + 14.0, h: 17.0 }, _ => Size { w: (i.w + 28.0).max(64.0), h: i.h.max(16.0) + 12.0 } }
    }
    - "drawRect:"(o, _r: Rect) {
        if custom(o) { return; }
        let (k, b) = (knob(o), bounds(o));
        if k.on[8] { return; }
        let mid = b.size.h / 2.0;
        if matches!(k.kind, 3 | 4) {
            let (r, on) = (rect(2.0, libm::floor(mid) - 7.5, 15.0, 15.0), k.state != 0);
            pill(r, if k.kind == 3 { 4.0 } else { 7.5 }, if on { if k.on[0] { PALE } else { LIGHT } } else if k.down { LINE } else { CARD }, if on { None } else { Some(PALE) });
            if on { if k.kind == 4 { pill(r.inset(5.0, 5.0), 2.5, CARD, None) } else if k.state < 0 { strokes(&[(6.0, r.at.y + 7.5), (13.0, r.at.y + 7.5)], CARD, 1.8) } else { strokes(&[(5.5, r.at.y + 7.5), (8.5, r.at.y + 10.5), (13.5, r.at.y + 4.5)], CARD, 1.8) } }
            return label(o, k.text, if k.on[0] { PALE } else { INK }, rect(23.0, 0.0, b.size.w - 23.0, b.size.h));
        }
        // Il bollino in fondo a una riga: grigio e scritto in chiaro, al contrario sulla riga scelta.
        if k.look == 15 && k.on[1] {
            let (h, w) = (b.size.h.min(17.0), measure(styled(o, k.text, tint(INK)), 1e6).w);
            pill(rect(0.0, libm::floor(mid - h / 2.0), b.size.w, h), h / 2.0, if k.lit { CARD } else { PALE }, None);
            return label(o, k.text, if k.lit { INK } else { CARD }, rect(libm::floor((b.size.w - w) / 2.0), 0.0, w + 2.0, b.size.h));
        }
        let main = k.key != 0 && string(k.key) == "\r" && !k.on[0];
        let lit = k.kind != 0 && k.kind != 5 && k.state != 0;
        if k.on[1] {
            let h = b.size.h.min(28.0);
            let w = if helps(k) { h } else { b.size.w };
            let r = rect(libm::floor((b.size.w - w) / 2.0) + 0.5, libm::floor(mid - h / 2.0) + 0.5, w - 1.0, h - 1.0);
            pill(r, if k.kind == 5 { 7.0 } else { h / 2.0 }, if main { if k.down { [0.12, 0.27, 0.72, 1.0] } else { LIGHT } } else if k.down || lit { LINE } else { CARD }, if main { None } else { Some(LINE) });
        }
        let ink = if main { CARD } else if k.on[0] { PALE } else { INK };
        if helps(k) { let w = measure(styled(o, words("?"), tint(INK)), 1e6).w; return label(o, words("?"), ink, rect((b.size.w - w) / 2.0, 0.0, w + 2.0, b.size.h)); }
        let mut r = b.inset(if k.on[1] { 10.0 } else { 0.0 }, 0.0);
        if k.kind == 5 { r = rect(12.0, 0.0, b.size.w - 36.0, b.size.h); let x = b.size.w - 16.0; strokes(&[(x - 4.0, mid - 2.0), (x, mid + 2.0), (x + 4.0, mid - 2.0)], ink, 1.5); }
        // Acceso può avere un'altra immagine e un'altra scritta.
        let on = k.swaps && k.state != 0;
        let pic = if on && k.other != 0 { k.other } else { k.image };
        let said = if on && k.alt != 0 && !string(k.alt).is_empty() { k.alt } else { k.text };
        if pic != 0 {
            let alone = k.place == 1 || said == 0 || string(said).is_empty();
            let z = fitted(send!(pic, "size" => Size), b.size, k.pick);
            let at = rect(if alone { (b.size.w - z.w) / 2.0 } else { r.at.x }, (b.size.h - z.h) / 2.0, z.w, z.h);
            // La cella di un programma può voler disegnare l'immagine a modo suo.
            if is_kind(o, &NSCell.class) { send!(o, "drawImage:withFrame:inView:", pic, at, k.host => ()) } else { put(o, pic, at) }
            if alone { return; }
            r = rect(r.at.x + z.w + 6.0, 0.0, r.size.w - z.w - 6.0, b.size.h);
        }
        if !r.null() && k.place != 1 { label(o, said, ink, r) }
    }
}
/// La misura di un'immagine in un riquadro: 0 al più rimpicciolita, 1 stirata, 2 com'è, 3 grande quanto ci sta.
pub fn fitted(z: Size, b: Size, how: isize) -> Size { let f = (b.w / z.w.max(1e-3)).min(b.h / z.h.max(1e-3)); let f = match how { 1 => return b, 2 => 1.0, 3 => f, _ => f.min(1.0) }; Size { w: z.w * f, h: z.h * f } }
unsafe fn put(o: Ref, i: Ref, r: Rect) {
    // Un'immagine che è solo una sagoma prende il colore delle scritte.
    if send!(i, "isTemplate" => bool) {
        let (k, h) = (knob(o), knob(o).host);
        let mut v = if view::night(if h != 0 { h } else { o }) { CARD } else { INK };
        if k.on[0] { v[3] = 0.4; }
        if let (Some(c), Some(g)) = (ctx(paint::here()), image(paint::bits(i))) { let was = core::mem::replace(&mut g.stencil, true); c.save(); c.color(v); c.image(r, g, rect(0.0, 0.0, g.w as f64, g.h as f64), true); c.back(); g.stencil = was; }
        return;
    }
    send!(i, "drawInRect:fromRect:operation:fraction:respectFlipped:hints:", r, rect(0.0, 0.0, 0.0, 0.0), 2usize, if knob(o).on[0] { 0.4f64 } else { 1.0 }, true, 0usize => ()) }
/// Il tondo col punto interrogativo.
fn helps(k: &Knob) -> bool { k.look == 9 && k.on[1] && !matches!(k.kind, 3..=5) }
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
    - "initWithFrame:pullsDown:"(o, r: Rect, p: bool) -> Ref { view(o).frame = r; start(o); knob(o).pulls = p; o } - "_popUpItemAction:"(o, i: Ref) { send!(o, "_popped:", i => ()) }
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
    - "isEditable"(o) -> bool { knob(o).on[3] } - "setEditable:"(o, e: bool) { knob(o).on[3] = e } - "isSelectable"(o) -> bool { knob(o).on[4] } - "setSelectable:"(o, e: bool) { knob(o).on[4] = e } - "drawsBackground"(o) -> bool { knob(o).on[2] } - "setDrawsBackground:"(o, e: bool) { knob(o).on[2] = e; redo(o) } - "placeholderString"(o) -> Ref { knob(o).hint } - "setPlaceholderString:"(o, t: Ref) { copy(&mut knob(o).hint, t); redo(o) } - "delegate"(o) -> Ref { knob(o).del } - "setDelegate:"(o, d: Ref) { knob(o).del = d }
    - "maximumNumberOfLines"(o) -> isize { knob(o).on[5] as isize } - "setMaximumNumberOfLines:"(o, n: isize) { knob(o).on[5] = n == 1 } - "preferredMaxLayoutWidth"(o) -> f64 { f64::from_bits(knob(o).mods as u64) } - "setPreferredMaxLayoutWidth:"(o, w: f64) { knob(o).mods = w.to_bits() as usize } - "selectText:"(o, _s: Ref) { write::open(o, true) } - "acceptsFirstResponder"(o) -> bool { let k = knob(o); (k.on[3] || k.on[4]) && !k.on[0] } - "needsPanelToBecomeKey"(o) -> bool { knob(o).on[3] } - "becomeFirstResponder"(o) -> bool { write::open(o, true); true } - "mouseDown:"(o, e: Ref) { if !write::click(o, e) { let n = send!(o, "nextResponder"); if n != 0 { send!(n, "mouseDown:", e => ()) } } } - "setAllowsEditingTextAttributes:"(_o, _s: bool) {} - "setImportsGraphics:"(_o, _s: bool) {}
    - "intrinsicContentSize"(o) -> Size { let k = knob(o); let most = f64::from_bits(k.mods as u64); let s = measure(send!(o, "attributedStringValue"), if most > 0.0 && !k.on[5] { most } else { 1e6 }); let e = if k.on[1] { 6.0 } else { 0.0 }; Size { w: s.w + 4.0 + e, h: s.h.max(line(o)) + e } }
    - "drawRect:"(o, _r: Rect) {
        if custom(o) { return; }
        let (k, b) = (knob(o), bounds(o));
        let (busy, seek) = (write::editor(o) != 0, write::searches(o));
        if k.on[1] || seek { pill(b.inset(0.5, 0.5), if seek { 12.0 } else { 5.0 }, CARD, Some(if busy { LIGHT } else { PALE })) } else if k.on[2] && k.back != 0 { if let Some(c) = ctx(paint::here()) { c.color(paint::rgba(k.back)); c.fill_rect(b); } }
        if seek { let m = b.size.h / 2.0; if let Some(c) = ctx(paint::here()) { let mut q = Path::default(); q.round(SAME, rect(8.5, m - 5.5, 9.0, 9.0), 4.5, 4.5); c.color(PALE); c.stroke_path(&q, 1.5); } strokes(&[(16.5, m + 2.5), (19.5, m + 5.5)], PALE, 1.5); }
        if old::drops(o) { old::arrow(o) }
        let r = inner(o);
        // Chi scrive disegna lui il testo.
        if r.null() || busy { return; }
        if (k.text == 0 || string(k.text).is_empty()) && k.hint != 0 { return label(o, k.hint, PALE, r); }
        let s = styled(o, k.text, send!(o, "textColor"));
        let s = if write::hides(o) { write::dots(s) } else { s };
        let h = measure(s, if k.on[5] { 1e6 } else { r.size.w }).h;
        paint::paragraph(s, rect(r.at.x, if k.on[1] || k.on[9] { libm::floor(((b.size.h - h) / 2.0).max(0.0)) } else { 0.0 }, r.size.w, h.max(b.size.h)))
    }
}

// Un avviso: una finestra piccola con l'icona, due testi e i bottoni, da destra. Campi: 1 il titolo, 2 il testo, 3 l'icona, 4 i bottoni, 5 la
// vista in più, 6 la finestra, 7 il delegato, 8 lo stile.
class! { NSAlert: NSObject, 8 dies gone_alert;
    + "alertWithError:"(c, e: Ref) -> Ref { let a = auto(send!(c, "new")); send!(a, "setMessageText:", send!(e, "localizedDescription") => ()); a }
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
    - "beginSheetModalForWindow:completionHandler:"(o, w: Ref, b: usize) { let s = sheet_of(o); app::ending(s, b); app::later(s, app::End::Drop(objc_retain(o))); send!(w, "beginSheet:completionHandler:", s, 0usize => ()) }
    - "beginSheetModalForWindow:modalDelegate:didEndSelector:contextInfo:"(o, w: Ref, d: Ref, e: Sel, i: usize) { if e != 0 { app::later(sheet_of(o), app::End::Call(d, e, i)); } send!(o, "beginSheetModalForWindow:completionHandler:", w, 0usize => ()) }
}
unsafe extern "C" fn gone_alert(o: Ref) { for i in 1..=6 { objc_release(coll::field(o, i)); } }
pub unsafe fn sheet_of(o: Ref) -> Ref { dress(o); coll::field(o, 6) }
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

// Le celle: gli stessi campi di un comando (due di chi riceve i fatti, la vista, i dati), e i metodi del comando che fa lo stesso lavoro.
class! { NSCell: NSObject, 5 dies gone_cell;
    + "prefersTrackingUntilMouseUp"(_c) -> bool { false } + "defaultMenu"(_c) -> Ref { 0 } + "defaultFocusRingType"(_c) -> usize { 0 }
    - "init"(o) -> Ref { start(o); o } - "initTextCell:"(o, t: Ref) -> Ref { let o = send!(o, "init"); if o != 0 { copy(&mut knob(o).text, t); } o } - "initImageCell:"(o, i: Ref) -> Ref { let o = send!(o, "init"); if o != 0 { objc_storeStrong(&mut knob(o).image, i); } o } - "initWithCoder:"(o, c: Ref) -> Ref { start(o); absorb(o, Reader(c)); o } - "cell"(o) -> Ref { o }
    - "copyWithZone:"(o, _z: usize) -> Ref { let n = send!(runtime::object_getClass(o) as Ref, "alloc"); let (a, b) = (knob(n), knob(o)); *a = Knob { users: 0, host: b.host, cell: 0, lit: b.lit, range: b.range, text: objc_retain(b.text), rich: objc_retain(b.rich), alt: objc_retain(b.alt), hint: objc_retain(b.hint), font: objc_retain(b.font), color: objc_retain(b.color), back: objc_retain(b.back), image: objc_retain(b.image), other: objc_retain(b.other), swaps: b.swaps, key: objc_retain(b.key), value: objc_retain(b.value), shape: objc_retain(b.shape), menu: objc_retain(b.menu), to: b.to, del: b.del, act: b.act, kind: b.kind, look: b.look, align: b.align, cut: b.cut, size: b.size, place: b.place, mods: b.mods, state: b.state, pick: b.pick, pulls: b.pulls, down: false, on: b.on }; view(n).tag = view(o).tag; n }
    - "drawWithFrame:inView:"(o, r: Rect, v: Ref) { let s = sel!("drawInteriorWithFrame:inView:"); if runtime::class_getMethodImplementation(runtime::object_getClass(o) as _, s) != runtime::class_getMethodImplementation(&raw const NSCell.class as *mut Class as _, s) { if knob(o).on[1] { let k = knob(o); let (t, i) = (core::mem::take(&mut k.text), core::mem::take(&mut k.image)); within(o, r, v); let k = knob(o); (k.text, k.image) = (t, i); } send!(o, "drawInteriorWithFrame:inView:", r, v => ()) } else { within(o, r, v) } }
    - "drawInteriorWithFrame:inView:"(o, r: Rect, v: Ref) { let b = core::mem::take(&mut knob(o).on[1]); within(o, r, v); knob(o).on[1] = b; } - "drawingRectForBounds:"(o, r: Rect) -> Rect { if knob(o).on[1] { r.inset(3.0, 3.0) } else { r } } - "titleRectForBounds:"(_o, r: Rect) -> Rect { r } - "imageRectForBounds:"(_o, r: Rect) -> Rect { r } - "highlight:withFrame:inView:"(o, h: bool, r: Rect, v: Ref) { knob(o).down = h; send!(o, "drawWithFrame:inView:", r, v => ()) } - "highlightColorWithFrame:inView:"(_o, _r: Rect, _v: Ref) -> Ref { tint(LIGHT) } - "drawFocusRingMaskWithFrame:inView:"(_o, _r: Rect, _v: Ref) {} - "calcDrawInfo:"(_o, _r: Rect) {}
    - "trackMouse:inRect:ofView:untilMouseUp:"(o, _e: Ref, r: Rect, v: Ref, _u: bool) -> bool { knob(o).host = v; held(o, r, v) } - "startTrackingAt:inView:"(_o, _p: Point, _v: Ref) -> bool { true } - "continueTracking:at:inView:"(_o, _p: Point, _q: Point, _v: Ref) -> bool { true } - "stopTracking:at:inView:mouseIsUp:"(_o, _p: Point, _q: Point, _v: Ref, _u: bool) {} - "hitTestForEvent:inRect:ofView:"(_o, _e: Ref, _r: Rect, _v: Ref) -> usize { 1 } - "resetCursorRect:inView:"(_o, _r: Rect, _v: Ref) {} - "editWithFrame:inView:editor:delegate:event:"(_o, _r: Rect, _v: Ref, _t: Ref, _d: Ref, _e: Ref) {} - "selectWithFrame:inView:editor:delegate:start:length:"(_o, _r: Rect, _v: Ref, _t: Ref, _d: Ref, _s: isize, _l: isize) {} - "setUpFieldEditorAttributes:"(_o, t: Ref) -> Ref { t } - "endEditing:"(_o, _t: Ref) {} - "expansionFrameWithFrame:inView:"(_o, _r: Rect, _v: Ref) -> Rect { rect(0.0, 0.0, 0.0, 0.0) }
    - "type"(o) -> usize { if knob(o).image != 0 && knob(o).text == 0 { 2 } else { 1 } } - "setType:"(_o, _t: usize) {} - "hasValidObjectValue"(_o) -> bool { true } - "setCellAttribute:to:"(_o, _a: usize, _v: isize) {} - "cellAttribute:"(_o, _a: usize) -> isize { 0 } - "showsFirstResponder"(_o) -> bool { false } - "setShowsFirstResponder:"(_o, _s: bool) {} - "wantsNotificationForMarkedText"(_o) -> bool { false } - "setImportsGraphics:"(_o, _i: bool) {} - "setMenu:"(o, m: Ref) { keep(o, 2, m) } - "menu"(o) -> Ref { field(o, 2) } - "acceptsFirstResponder"(_o) -> bool { true }
}
class! { NSActionCell: NSCell, 0; } class! { NSButtonCell: NSActionCell, 0; - "drawImage:withFrame:inView:"(o, i: Ref, r: Rect, _v: Ref) { put(o, i, r) } } class! { NSTextFieldCell: NSActionCell, 0; } class! { NSMenuItemCell: NSButtonCell, 0; } class! { NSPopUpButtonCell: NSMenuItemCell, 0; }
unsafe extern "C" fn gone_cell(o: Ref) { objc_release(field(o, 2)); lose::<view::View>(o, 3); if field(o, 4) != 0 { gone_knob(o); } }
/// Chi presta i metodi a chi: ogni cella prende quelli del suo comando, la prima di tutte anche quelli di una vista.
pub static LOANS: &[(&Pair, &[&Pair])] = &[(&NSCell, &[&NSControl, &NSView, &view::NSResponder]), (&NSButtonCell, &[&NSButton]), (&NSTextFieldCell, &[&NSTextField]), (&old::NSComboBoxCell, &[&NSTextField]), (&write::NSSecureTextFieldCell, &[&NSTextField]), (&write::NSSearchFieldCell, &[&write::NSSearchField, &NSTextField]), (&NSPopUpButtonCell, &[&NSPopUpButton]), (&pages::NSImageCell, &[&pages::NSImageView]), (&pages::NSSegmentedCell, &[&pages::NSSegmentedControl]), (&pages::NSSliderCell, &[&pages::NSSlider])];
pub unsafe fn is_cell(c: Ref) -> bool { let mut c = c as *const Class; while !c.is_null() { if core::ptr::eq(c, &NSCell.class) { return true; } c = (*c).up; } false }
/// Disegna una cella in `r`, con le y in giù come i comandi.
pub unsafe fn within(o: Ref, r: Rect, v: Ref) {
    let c = paint::here();
    let Some(k) = ctx(c) else { return };
    let was = core::mem::replace(&mut knob(o).host, v);
    view(o).frame = rect(0.0, 0.0, r.size.w, r.size.h);
    k.save();
    k.turn(if paint::flipped() { quartz::moved(r.at.x, r.at.y) } else { quartz::Affine { a: 1.0, b: 0.0, c: 0.0, d: -1.0, x: r.at.x, y: r.top() } });
    paint::on(c, true, || send!(o, "drawRect:", bounds(o) => ()));
    if let Some(k) = ctx(c) { k.back(); }
    if was != 0 { knob(o).host = was; }
}
/// Il puntatore tiene giù una cella: vero se si alza lì dentro, e allora la cella ha fatto il suo lavoro.
pub unsafe fn held(o: Ref, r: Rect, v: Ref) -> bool {
    if knob(o).on[0] { return false; }
    let far = send!(&raw const found::NSDate as Ref, "distantFuture");
    loop {
        knob(o).down = true;
        mark(v, r);
        let e = send!(NSApp, "nextEventMatchingMask:untilDate:inMode:dequeue:", 0x44usize, far, words("NSEventTrackingRunLoopMode"), true);
        if e == 0 { return false; }
        if app::ev(e).kind != 2 { continue; }
        knob(o).down = false;
        mark(v, r);
        let hit = r.has(send!(v, "convertPoint:fromView:", app::ev(e).at, 0usize => Point));
        if hit { let k = knob(o); if k.kind == 3 { k.state = (k.state == 0) as isize; } else if k.kind == 4 { k.state = 1; } act(o); }
        return hit;
    }
}
