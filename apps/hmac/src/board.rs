//! Gli appunti (`NSPasteboard`, e `Pasteboard…` di Carbon). Quelli generali sono quelli della scrivania, per il testo; gli altri restano nel programma.
use crate::cf::{self, new as cfstr, string};
use crate::coll::{field, keep, listing, things};
use crate::found::{auto, words};
use crate::objc::*;
use crate::*;
use alloc::string::String;
use alloc::vec::Vec;

type Kinds = Vec<(String, Ref)>;
/// Ogni cosa è un numero e le sue forme; una forma promessa ha 0 finché non la si chiede. `keep`: a chi chiederla, una funzione o un oggetto.
#[derive(Default)] pub struct Board { name: String, count: isize, items: Vec<(usize, Kinds)>, keep: (usize, usize), owner: Ref, fresh: bool }
static mut ALL: Vec<(String, Ref)> = Vec::new();
const TEXT: &str = "public.utf8-plain-text";
const GENERAL: &str = "Apple CFPasteboard general";
cf::names! { NSPasteboardTypeString "public.utf8-plain-text"; NSPasteboardTypeFont "com.apple.cocoa.pasteboard.character-formatting"; NSPasteboardTypeRuler "com.apple.cocoa.pasteboard.paragraph-formatting"; NSPasteboardTypeMultipleTextSelection "com.apple.cocoa.pasteboard.multiple-text-selection"; NSPasteboardTypeSound "com.apple.cocoa.pasteboard.sound"; NSPasteboardTypeFindPanelSearchOptions "com.apple.cocoa.pasteboard.find-panel-search-options"; NSPasteboardTypePDF "com.adobe.pdf"; NSPasteboardTypeTIFF "public.tiff"; NSPasteboardTypePNG "public.png"; NSPasteboardTypeRTF "public.rtf"; NSPasteboardTypeRTFD "com.apple.flat-rtfd"; NSPasteboardTypeHTML "public.html"; NSPasteboardTypeTabularText "public.utf8-tab-separated-values-text"; NSPasteboardTypeColor "com.apple.cocoa.pasteboard.color"; NSPasteboardTypeURL "public.url"; NSPasteboardTypeFileURL "public.file-url"; NSPasteboardNameGeneral "Apple CFPasteboard general"; NSGeneralPboard "Apple CFPasteboard general"; NSPasteboardNameDrag "Apple CFPasteboard drag"; NSDragPboard "Apple CFPasteboard drag"; NSPasteboardNameFind "Apple CFPasteboard find"; NSFindPboard "Apple CFPasteboard find"; NSStringPboardType "NSStringPboardType"; NSFilenamesPboardType "NSFilenamesPboardType"; }
/// I nomi vecchi delle forme, coi nuovi.
fn kind(t: &str) -> &str { match t { "NSStringPboardType" | "public.text" | "public.plain-text" | "com.apple.traditional-mac-plain-text" => TEXT, "NSHTMLPboardType" | "Apple HTML pasteboard type" => "public.html", "NeXT TIFF v4.0 pasteboard type" | "NSTIFFPboardType" => "public.tiff", "NeXT Rich Text Format v1.0 pasteboard type" | "NSRTFPboardType" => "public.rtf", "Apple URL pasteboard type" | "NSURLPboardType" => "public.url", t => t } }
unsafe fn board<'a>(o: Ref) -> &'a mut Board { state::<Board>(o, 1) }
unsafe fn called(name: &str) -> Ref { if let Some(b) = (*&raw const ALL).iter().find(|b| b.0 == name) { return b.1; } let o = notes::new(&NSPasteboard); board(o).name = name.into(); (*&raw mut ALL).push((name.into(), o)); o }
fn free(v: Vec<(usize, Kinds)>) { for (_, k) in v { for (_, d) in k { unsafe { objc_release(d) } } } }
unsafe fn clear(o: Ref) { let b = board(o); free(core::mem::take(&mut b.items)); b.count += 1; (b.keep, b.owner, b.fresh) = ((0, 0), 0, true); }
unsafe fn set(o: Ref, i: usize, t: &str, d: Ref) { let b = board(o); if !b.items.iter().any(|k| k.0 == i) { b.items.push((i, Vec::new())); } let Some(k) = b.items.iter_mut().find(|k| k.0 == i) else { return }; objc_retain(d); match k.1.iter_mut().find(|k| k.0 == t) { Some(k) => { objc_release(k.1); k.1 = d; } None => k.1.push((t.into(), d)) } b.fresh = true; }
/// Quello che un altro programma ha messo negli appunti della scrivania.
unsafe fn import(o: Ref) {
    static mut SEEN: u32 = 0;
    let n = way::offered();
    if board(o).name != GENERAL || n == 0 || n == SEEN || !app::ready() { return; }
    SEEN = n;
    let Some(t) = way::paste() else { return };
    clear(o);
    let d = auto(cf::made(cf::Body::Data(t.into_bytes())));
    set(o, 1, TEXT, d);
    board(o).fresh = false;
}
unsafe fn get(o: Ref, i: usize, t: &str) -> Ref {
    let t = kind(t);
    let look = |o: Ref| board(o).items.iter().find(|k| i == 0 || k.0 == i).and_then(|k| k.1.iter().find(|k| kind(&k.0) == t).map(|f| (k.0, f.0.clone(), f.1)));
    let Some((n, name, d)) = look(o) else { return 0 };
    if d != 0 { return d; }
    let ((f, x), w) = (board(o).keep, board(o).owner);
    if f != 0 { core::mem::transmute::<usize, extern "C" fn(Ref, usize, Ref, usize) -> i32>(arm::to(f))(o, n, words(&name), x); } else if w != 0 { send!(w, "pasteboard:provideDataForType:", o, words(&name) => ()) }
    look(o).map_or(0, |l| l.2)
}
unsafe fn text_of(o: Ref) -> Option<String> { let d = get(o, 0, TEXT); if d != 0 { return Some(String::from_utf8_lossy(cf::data(d)).into_owned()); } let d = get(o, 0, "public.utf16-plain-text"); if d == 0 { return None; } let v: Vec<u16> = cf::data(d).chunks_exact(2).map(|c| u16::from_ne_bytes([c[0], c[1]])).collect(); Some(String::from_utf16_lossy(v.strip_prefix(&[0xFEFF]).unwrap_or(&v))) }
/// Il testo appena copiato va alla scrivania.
pub unsafe fn export() { let Some(o) = (*&raw const ALL).iter().find(|b| b.0 == GENERAL).map(|b| b.1) else { return }; if !core::mem::take(&mut board(o).fresh) { return; } if let Some(t) = text_of(o) { way::copy(&t); board(o).fresh = false; } }
unsafe fn as_data(v: Ref) -> Ref { if v == 0 { 0 } else if is_kind(v, &found::NSString.class) { auto(cf::made(cf::Body::Data(string(v).into_bytes()))) } else { v } }
unsafe fn kinds(o: Ref) -> Vec<Ref> { import(o); board(o).items.first().map_or(Vec::new(), |k| k.1.iter().map(|k| words(&k.0)).collect()) }
unsafe fn first(v: &[Ref], l: Ref) -> Ref { let v: Vec<String> = v.iter().map(|k| kind(&string(*k)).into()).collect(); things(l).into_iter().find(|&w| v.iter().any(|k| k == kind(&string(w)))).unwrap_or(0) }
class! { NSPasteboard: NSObject, 1;
    + "generalPasteboard"(_c) -> Ref { called(GENERAL) } + "pasteboardWithName:"(_c, n: Ref) -> Ref { called(&string(n)) } + "pasteboardWithUniqueName"(_c) -> Ref { static mut N: usize = 0; N += 1; called(&alloc::format!("appunti {N}")) } + "typesFilterableTo:"(_c, t: Ref) -> Ref { listing([t]) }
    - "name"(o) -> Ref { words(&board(o).name) } - "changeCount"(o) -> isize { import(o); board(o).count } - "clearContents"(o) -> isize { clear(o); board(o).count } - "prepareForNewContentsWithOptions:"(o, _k: usize) -> isize { clear(o); board(o).count } - "releaseGlobally"(_o) {} - "declareTypes:owner:"(o, l: Ref, w: Ref) -> isize { clear(o); send!(o, "addTypes:owner:", l, w => isize) } - "addTypes:owner:"(o, l: Ref, w: Ref) -> isize { for t in things(l) { set(o, 1, &string(t), 0) } board(o).owner = w; board(o).count }
    - "types"(o) -> Ref { listing(kinds(o)) } - "availableTypeFromArray:"(o, l: Ref) -> Ref { first(&kinds(o), l) } - "canReadItemWithDataConformingToTypes:"(o, l: Ref) -> bool { first(&kinds(o), l) != 0 } - "canReadObjectForClasses:options:"(o, l: Ref, k: Ref) -> bool { send!(send!(o, "readObjectsForClasses:options:", l, k), "count") > 0 }
    - "setString:forType:"(o, s: Ref, t: Ref) -> bool { set(o, 1, &string(t), as_data(s)); true } - "setData:forType:"(o, d: Ref, t: Ref) -> bool { set(o, 1, &string(t), d); true } - "setPropertyList:forType:"(o, p: Ref, t: Ref) -> bool { set(o, 1, &string(t), packed(p)); true } - "stringForType:"(o, t: Ref) -> Ref { import(o); let t = string(t); if kind(&t) == TEXT { return text_of(o).map_or(0, |t| words(&t)); } let d = get(o, 0, &t); if d == 0 { 0 } else { words(&String::from_utf8_lossy(cf::data(d))) } } - "dataForType:"(o, t: Ref) -> Ref { import(o); get(o, 0, &string(t)) } - "propertyListForType:"(o, t: Ref) -> Ref { import(o); unpacked(get(o, 0, &string(t))) }
    - "pasteboardItems"(o) -> Ref { import(o); let v: Vec<Ref> = board(o).items.iter().map(|k| { let i = auto(notes::new(&NSPasteboardItem)); for (t, d) in &k.1 { state::<Kinds>(i, 1).push((t.clone(), objc_retain(if *d == 0 { get(o, k.0, t) } else { *d }))); } i }).collect(); listing(v) }
    - "writeObjects:"(o, l: Ref) -> bool {
        let from = board(o).items.iter().map(|k| k.0).max().unwrap_or(0);
        for (n, x) in things(l).into_iter().enumerate() {
            let i = from + n + 1;
            if is_kind(x, &NSPasteboardItem.class) { for (t, d) in &*state::<Kinds>(x, 1) { set(o, i, t, *d) } }
            else if is_kind(x, &found::NSString.class) { set(o, i, TEXT, as_data(x)) }
            else if is_kind(x, &found::NSURL.class) { let s = send!(x, "absoluteString"); if send!(x, "isFileURL" => bool) { set(o, i, "public.file-url", as_data(s)) } set(o, i, "public.url", as_data(s)); set(o, i, TEXT, as_data(if send!(x, "isFileURL" => bool) { send!(x, "path") } else { s })) }
            else if view::responds(x, sel!("writableTypesForPasteboard:")) { for t in things(send!(x, "writableTypesForPasteboard:", o)) { let p = send!(x, "pasteboardPropertyListForType:", t); set(o, i, &string(t), if is_kind(p, &found::NSData.class) || is_kind(p, &found::NSString.class) { as_data(p) } else { packed(p) }) } }
        }
        true
    }
    - "readObjectsForClasses:options:"(o, l: Ref, _k: Ref) -> Ref {
        import(o);
        let ids: Vec<usize> = board(o).items.iter().map(|k| k.0).collect();
        let l = things(l);
        let has = |c: &'static Pair| l.iter().any(|&k| k == &raw const c.class as Ref);
        listing(ids.into_iter().filter_map(|i| {
            if has(&found::NSURL) { let mut d = get(o, i, "public.file-url"); if d == 0 { d = get(o, i, "public.url"); } if d != 0 { return Some(send!(&raw const found::NSURL as Ref, "URLWithString:", words(&String::from_utf8_lossy(cf::data(d))))).filter(|u| *u != 0); } }
            if has(&found::NSString) { let d = get(o, i, TEXT); if d != 0 { return Some(words(&String::from_utf8_lossy(cf::data(d)))); } }
            None
        }).collect::<Vec<_>>())
    }
}
unsafe fn packed(p: Ref) -> Ref { if p == 0 { 0 } else { send!(&raw const plist::NSPropertyListSerialization as Ref, "dataWithPropertyList:format:options:error:", p, 200usize, 0usize, 0usize) } }
unsafe fn unpacked(d: Ref) -> Ref { if d == 0 { 0 } else { send!(&raw const plist::NSPropertyListSerialization as Ref, "propertyListWithData:options:format:error:", d, 0usize, 0usize, 0usize) } }
unsafe extern "C" fn gone_item(o: Ref) { for (_, d) in core::mem::take(state::<Kinds>(o, 1)) { objc_release(d) } lose::<Kinds>(o, 1); objc_release(field(o, 2)) }
class! { NSPasteboardItem: NSObject, 2 dies gone_item; - "types"(o) -> Ref { let v: Vec<Ref> = state::<Kinds>(o, 1).iter().map(|k| words(&k.0)).collect(); listing(v) } - "availableTypeFromArray:"(o, l: Ref) -> Ref { let v: Vec<Ref> = state::<Kinds>(o, 1).iter().map(|k| words(&k.0)).collect(); first(&v, l) } - "setData:forType:"(o, d: Ref, t: Ref) -> bool { let t = string(t); let v = state::<Kinds>(o, 1); v.retain(|k| k.0 != t); v.push((t, objc_retain(d))); true } - "setString:forType:"(o, s: Ref, t: Ref) -> bool { send!(o, "setData:forType:", as_data(s), t => bool) } - "setPropertyList:forType:"(o, p: Ref, t: Ref) -> bool { send!(o, "setData:forType:", packed(p), t => bool) } - "setDataProvider:forTypes:"(o, p: Ref, l: Ref) -> bool { keep(o, 2, p); for t in things(l) { state::<Kinds>(o, 1).push((string(t), 0)); send!(p, "pasteboard:item:provideDataForType:", 0usize, o, t => ()) } true } - "dataForType:"(o, t: Ref) -> Ref { let t = string(t); state::<Kinds>(o, 1).iter().rfind(|k| kind(&k.0) == kind(&t)).map_or(0, |k| k.1) } - "stringForType:"(o, t: Ref) -> Ref { let d = send!(o, "dataForType:", t); if d == 0 { 0 } else { words(&String::from_utf8_lossy(cf::data(d))) } } - "propertyListForType:"(o, t: Ref) -> Ref { unpacked(send!(o, "dataForType:", t)) } }

const NONE_THERE: i32 = -25133;
c! {
    fn PasteboardCreate(n: Ref, p: *mut Ref) -> i32 { *p = objc_retain(called(&match n { 0 => GENERAL.into(), n => match &*string(n) { "com.apple.pasteboard.clipboard" => GENERAL.into(), "com.apple.pasteboard.find" => "Apple CFPasteboard find".into(), "com.apple.pasteboard.drag" => "Apple CFPasteboard drag".into(), t => String::from(t) } })); 0 }
    fn PasteboardSynchronize(o: Ref) -> u32 { static mut LAST: isize = 0; import(o); let b = board(o); let new = b.count != LAST; LAST = b.count; new as u32 | ((b.keep.0 != 0 || b.fresh) as u32) << 1 }
    fn PasteboardClear(o: Ref) -> i32 { let k = board(o).keep; clear(o); board(o).keep = k; 0 } fn PasteboardCopyName(o: Ref, p: *mut Ref) -> i32 { *p = cfstr(&board(o).name); 0 }
    fn PasteboardGetItemCount(o: Ref, n: *mut usize) -> i32 { import(o); *n = board(o).items.len(); 0 } fn PasteboardGetItemIdentifier(o: Ref, i: isize, p: *mut usize) -> i32 { match board(o).items.get(i as usize - 1) { Some(k) => { *p = k.0; 0 } None => NONE_THERE } }
    fn PasteboardCopyItemFlavors(o: Ref, i: usize, p: *mut Ref) -> i32 { match board(o).items.iter().find(|k| k.0 == i) { Some(k) => { let v: Vec<Ref> = k.1.iter().map(|k| words(&k.0)).collect(); *p = objc_retain(listing(v)); 0 } None => NONE_THERE } }
    fn PasteboardGetItemFlavorFlags(o: Ref, i: usize, t: Ref, p: *mut u32) -> i32 { let t = string(t); if board(o).items.iter().any(|k| k.0 == i && k.1.iter().any(|k| kind(&k.0) == kind(&t))) { *p = 0; 0 } else { NONE_THERE } }
    fn PasteboardCopyItemFlavorData(o: Ref, i: usize, t: Ref, p: *mut Ref) -> i32 { let d = get(o, i, &string(t)); *p = objc_retain(d); if d == 0 { NONE_THERE } else { 0 } }
    fn PasteboardPutItemFlavor(o: Ref, i: usize, t: Ref, d: Ref, _k: u32) -> i32 { set(o, i, &string(t), d); 0 } fn PasteboardSetPromiseKeeper(o: Ref, f: usize, x: usize) -> i32 { board(o).keep = (f, x); 0 }
    fn PasteboardResolvePromises(o: Ref) -> i32 { let v: Vec<(usize, String)> = board(o).items.iter().flat_map(|k| k.1.iter().filter(|f| f.1 == 0).map(|f| (k.0, f.0.clone()))).collect(); for (i, t) in v { get(o, i, &t); } export(); 0 } fn PasteboardSetPasteLocation(_o: Ref, _u: Ref) -> i32 { 0 } fn PasteboardCopyPasteLocation(_o: Ref, _p: *mut Ref) -> i32 { NONE_THERE }
}
