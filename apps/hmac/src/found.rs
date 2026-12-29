//! Foundation: testi, numeri, dati, date e indirizzi di CoreFoundation (`cf.rs`) visti come oggetti di Objective-C. Ogni classe risponde ai
//! messaggi leggendo il `Body` che c'è dentro; quelle che un programma deriva dalle nostre rispondono coi loro metodi. Gli elenchi sono in
//! `coll.rs`, file e pacchetti in `folder.rs`, notifiche e il resto in `notes.rs`.
use crate::cf::{self, Body::*, *};
use crate::objc::*;
use crate::*;
pub use crate::coll::*;
pub use crate::objc::NSObject;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

pub unsafe fn auto(r: Ref) -> Ref { objc_autorelease(r) }
pub unsafe fn words(t: &str) -> Ref { auto(cf::new(t)) }
/// L'oggetto che `alloc` ha dato prende la sua cosa. Una classe del programma tiene la sua a modo suo.
pub unsafe fn fill(o: Ref, b: Body) -> Ref { if ours(o) { *body(o) = b; } o }
/// L'oggetto che `alloc` ha dato non è servito: al suo posto un altro, o niente.
pub unsafe fn instead(o: Ref, r: Ref) -> Ref { objc_release(o); r }
/// Le classi con dentro un `Body` nascono vuote; quelle che ne deriva il programma, coi loro campi.
pub unsafe fn born(c: Ref) -> Ref { if (*(c as *const Class)).ours() { blank(c) } else { make(c as *mut Class, 0) } }
pub unsafe fn letters(o: Ref, t: Option<Vec<u16>>) -> Ref { match t { Some(t) => fill(o, Text(t, Vec::new())), None => instead(o, 0) } }
unsafe fn raw(p: *const u8, n: usize) -> &'static [u8] { if n == 0 || p.is_null() { &[] } else { core::slice::from_raw_parts(p, n) } }
unsafe fn wide(p: *const u16, n: usize) -> Vec<u16> { (0..n).map(|i| p.add(i).read_unaligned()).collect() }
fn code(c: usize) -> u32 { unsafe { CFStringConvertNSStringEncodingToEncoding(c) } }
const ALL: Range = Range { at: 0, n: isize::MAX };
/// Fuori misura: chi chiama ha sbagliato.
pub unsafe fn within(what: &str, at: isize, n: usize) { if at < 0 || at as usize > n { block::fault("NSRangeException", &alloc::format!("{what}: Out of bounds; index {at}, length {n}")); } }
/// Metodi con argomenti variabili.
macro_rules! loose { ($n:ident; $($k:tt $s:literal $t:literal $f:path;)*) => { const _: () = { #[used] #[link_section = "metodi"] static E: Extra = Extra(&raw const $n, &[ $( Entry(more!(@$k), concat!($s, "\0"), $t, $f as *const u8) ),* ]); }; } }
pub(crate) use loose;

class! { NSNull: NSObject; + "null"(_c) -> Ref { kCFNull as Ref } - "description"(_o) -> Ref { words("<null>") } - "copyWithZone:"(o, _z: usize) -> Ref { o } }

// I testi.
class! { NSString: NSObject;
    + "allocWithZone:"(c, _z: usize) -> Ref { born(c) }
    + "string"(c) -> Ref { auto(fill(born(c), Text(Vec::new(), Vec::new()))) }
    + "stringWithString:"(_c, s: Ref) -> Ref { auto(CFStringCreateCopy(0, s)) }
    + "stringWithUTF8String:"(_c, p: *const u8) -> Ref { if p.is_null() { return 0; } auto(CFStringCreateWithCString(0, p, 0x0800_0100)) }
    + "stringWithCString:encoding:"(_c, p: *const u8, e: usize) -> Ref { auto(CFStringCreateWithCString(0, p, code(e))) }
    + "stringWithCString:"(_c, p: *const u8) -> Ref { auto(CFStringCreateWithCString(0, p, 0x0800_0100)) }
    + "stringWithCharacters:length:"(_c, p: *const u16, n: usize) -> Ref { auto(CFStringCreateWithCharacters(0, p, n as isize)) }
    + "stringWithContentsOfFile:encoding:error:"(c, f: Ref, e: usize, err: *mut Ref) -> Ref { auto(send!(born(c), "initWithContentsOfFile:encoding:error:", f, e, err)) }
    + "stringWithContentsOfURL:encoding:error:"(c, u: Ref, e: usize, err: *mut Ref) -> Ref { auto(send!(born(c), "initWithContentsOfFile:encoding:error:", send!(u, "path"), e, err)) }
    + "pathWithComponents:"(_c, l: Ref) -> Ref { let mut p = String::new(); for &x in list(l).0.iter() { p = join(&p, &string(x)); } words(&p) }
    + "defaultCStringEncoding"(_c) -> usize { 4 } + "stringWithCString:length:"(c, p: *const u8, n: usize) -> Ref { auto(send!(send!(c, "alloc"), "initWithBytes:length:encoding:", p, n, 4usize)) } + "availableStringEncodings"(_c) -> *const usize { static ALL: [usize; 7] = [4, 10, 1, 5, 12, 30, 0]; ALL.as_ptr() }
    + "localizedNameOfStringEncoding:"(_c, e: usize) -> Ref { words(match e { 1 => "ASCII", 4 => "Unicode (UTF-8)", 5 => "Western (ISO Latin 1)", 10 => "Unicode (UTF-16)", 12 => "Western (Windows Latin 1)", 30 => "Western (Mac OS Roman)", _ => "" }) }
    - "init"(o) -> Ref { fill(o, Text(Vec::new(), Vec::new())) }
    - "initWithCapacity:"(o, _n: usize) -> Ref { fill(o, Text(Vec::new(), Vec::new())) }
    - "initWithString:"(o, s: Ref) -> Ref { letters(o, Some(chars(s))) }
    - "initWithUTF8String:"(o, p: *const u8) -> Ref { letters(o, if p.is_null() { None } else { decode(bytes(p), 0x0800_0100) }) }
    - "initWithCString:encoding:"(o, p: *const u8, e: usize) -> Ref { letters(o, decode(bytes(p), code(e))) }
    - "initWithBytes:length:encoding:"(o, p: *const u8, n: usize, e: usize) -> Ref { letters(o, decode(raw(p, n), code(e))) }
    - "initWithBytesNoCopy:length:encoding:freeWhenDone:"(o, p: *mut u8, n: usize, e: usize, free: bool) -> Ref { let r = letters(o, decode(raw(p, n), code(e))); if free && r != 0 { malloc::free(p); } r }
    - "initWithData:encoding:"(o, d: Ref, e: usize) -> Ref { letters(o, decode(data(d), code(e))) }
    - "initWithCharacters:length:"(o, p: *const u16, n: usize) -> Ref { letters(o, Some(wide(p, n))) }
    - "initWithCharactersNoCopy:length:freeWhenDone:"(o, p: *mut u16, n: usize, free: bool) -> Ref { let r = letters(o, Some(wide(p, n))); if free { malloc::free(p.cast()); } r }
    - "initWithFormat:arguments:"(o, f: Ref, va: fmt::Va) -> Ref { init_format(o, f, va) }
    - "initWithFormat:locale:arguments:"(o, f: Ref, _l: Ref, va: fmt::Va) -> Ref { init_format(o, f, va) }
    - "initWithContentsOfFile:encoding:error:"(o, f: Ref, e: usize, err: *mut Ref) -> Ref {
        match folder::slurp(&string(f)) { Ok(b) => match decode(&b, code(e)) { Some(t) => letters(o, Some(t)), None => { folder::oops(err, 261, &string(f)); instead(o, 0) } }, Err(n) => { folder::failed(err, n, false, &string(f)); instead(o, 0) } }
    }
    - "initWithContentsOfURL:encoding:error:"(o, u: Ref, e: usize, err: *mut Ref) -> Ref { send!(o, "initWithContentsOfFile:encoding:error:", send!(u, "path"), e, err) }
    - "copyWithZone:"(o, _z: usize) -> Ref { CFStringCreateCopy(0, o) }
    - "mutableCopyWithZone:"(o, _z: usize) -> Ref { CFStringCreateMutableCopy(0, 0, o) }
    - "description"(o) -> Ref { o }
    - "self"(o) -> Ref { o }
    - "propertyList"(o) -> Ref { auto(plist::parse(string(o).as_bytes()).unwrap_or(0)) }

    - "length"(o) -> usize { CFStringGetLength(o) as usize }
    - "characterAtIndex:"(o, i: usize) -> u16 { let n = CFStringGetLength(o) as usize; if i >= n { within("-[NSString characterAtIndex:]", i as isize + 1, n); } CFStringGetCharacterAtIndex(o, i as isize) }
    - "getCharacters:range:"(o, p: *mut u16, r: Range) { let t = chars(o); within("-[NSString getCharacters:range:]", r.at + r.n, t.len()); CFStringGetCharacters(o, r, p) }
    - "getCharacters:"(o, p: *mut u16) { CFStringGetCharacters(o, ALL, p) }
    - "UTF8String"(o) -> *const u8 { data(auto(made(Data([string(o).as_bytes(), b"\0"].concat())))).as_ptr() }
    - "cString"(o) -> *const u8 { send!(o, "UTF8String" => *const u8) }
    - "fileSystemRepresentation"(o) -> *const u8 { send!(o, "UTF8String" => *const u8) }
    - "getFileSystemRepresentation:maxLength:"(o, p: *mut u8, n: usize) -> bool { CFStringGetFileSystemRepresentation(o, p, n as isize) != 0 }
    - "cStringUsingEncoding:"(o, e: usize) -> *const u8 { encode(&chars(o), code(e), 0).map_or(core::ptr::null(), |b| data(auto(made(Data([&b[..], b"\0\0"].concat())))).as_ptr()) }
    - "getCString:maxLength:encoding:"(o, p: *mut u8, n: usize, e: usize) -> bool { CFStringGetCString(o, p, n as isize, code(e)) != 0 }
    - "getBytes:maxLength:usedLength:encoding:options:range:remainingRange:"(o, p: *mut u8, n: usize, used: *mut usize, e: usize, how: usize, r: Range, left: *mut Range) -> bool {
        let mut u = 0;
        let k = CFStringGetBytes(o, r, code(e), if how & 1 != 0 { b'?' } else { 0 }, 0, p, n as isize, &mut u);
        if !used.is_null() { *used = u as usize; }
        if !left.is_null() { *left = Range { at: r.at + k, n: r.n - k }; }
        k > 0
    }
    - "dataUsingEncoding:"(o, e: usize) -> Ref { encode(&chars(o), code(e), 0).map_or(0, |b| auto(made(Data(b)))) }
    - "dataUsingEncoding:allowLossyConversion:"(o, e: usize, lossy: bool) -> Ref { encode(&chars(o), code(e), if lossy { b'?' } else { 0 }).map_or(0, |b| auto(made(Data(b)))) }
    - "canBeConvertedToEncoding:"(o, e: usize) -> bool { encode(&chars(o), code(e), 0).is_some() }
    - "lengthOfBytesUsingEncoding:"(o, e: usize) -> usize { encode(&chars(o), code(e), 0).map_or(0, |b| b.len()) }
    - "maximumLengthOfBytesUsingEncoding:"(o, e: usize) -> usize { CFStringGetMaximumSizeForEncoding(CFStringGetLength(o), code(e)) as usize }
    - "fastestEncoding"(_o) -> usize { 10 }
    - "smallestEncoding"(_o) -> usize { 4 }

    - "hash"(o) -> usize { CFHash(o) }
    - "isEqual:"(o, x: Ref) -> bool { CFEqual(o, x) != 0 }
    - "isEqualToString:"(o, x: Ref) -> bool { o == x || x != 0 && chars(o) == chars(x) }
    - "compare:"(o, x: Ref) -> isize { CFStringCompare(o, x, 0) as isize }
    - "compare:options:"(o, x: Ref, how: usize) -> isize { if how & 64 != 0 { return natural(o, x); } CFStringCompare(o, x, how) as isize }
    - "compare:options:range:"(o, x: Ref, how: usize, r: Range) -> isize { CFStringCompareWithOptions(o, x, r, how) as isize }
    - "compare:options:range:locale:"(o, x: Ref, how: usize, r: Range, _l: Ref) -> isize { CFStringCompareWithOptions(o, x, r, how) as isize }
    - "caseInsensitiveCompare:"(o, x: Ref) -> isize { CFStringCompare(o, x, 1) as isize }
    - "localizedCompare:"(o, x: Ref) -> isize { match CFStringCompare(o, x, 1) { 0 => CFStringCompare(o, x, 0) as isize, c => c as isize } }
    - "localizedCaseInsensitiveCompare:"(o, x: Ref) -> isize { CFStringCompare(o, x, 1) as isize }
    - "localizedStandardCompare:"(o, x: Ref) -> isize { natural(o, x) }
    - "hasPrefix:"(o, x: Ref) -> bool { CFStringHasPrefix(o, x) != 0 }
    - "hasSuffix:"(o, x: Ref) -> bool { CFStringHasSuffix(o, x) != 0 }
    - "containsString:"(o, x: Ref) -> bool { find(o, x, 0, ALL).n > 0 }
    - "localizedCaseInsensitiveContainsString:"(o, x: Ref) -> bool { find(o, x, 1, ALL).n > 0 }
    - "localizedStandardContainsString:"(o, x: Ref) -> bool { find(o, x, 1, ALL).n > 0 }
    - "rangeOfString:"(o, x: Ref) -> Range { find(o, x, 0, ALL) }
    - "rangeOfString:options:"(o, x: Ref, how: usize) -> Range { find(o, x, how, ALL) }
    - "rangeOfString:options:range:"(o, x: Ref, how: usize, r: Range) -> Range { find(o, x, how, r) }
    - "rangeOfString:options:range:locale:"(o, x: Ref, how: usize, r: Range, _l: Ref) -> Range { find(o, x, how, r) }
    - "rangeOfCharacterFromSet:"(o, s: Ref) -> Range { one_of(o, s, 0, ALL) }
    - "rangeOfCharacterFromSet:options:"(o, s: Ref, how: usize) -> Range { one_of(o, s, how, ALL) }
    - "rangeOfCharacterFromSet:options:range:"(o, s: Ref, how: usize, r: Range) -> Range { one_of(o, s, how, r) }
    - "rangeOfComposedCharacterSequenceAtIndex:"(o, i: usize) -> Range { cluster(&chars(o), i) }
    - "rangeOfComposedCharacterSequencesForRange:"(o, r: Range) -> Range { let t = chars(o); let a = cluster(&t, r.at as usize); let z = if r.n > 0 { cluster(&t, (r.at + r.n - 1) as usize) } else { a }; Range { at: a.at, n: if r.n > 0 { z.at + z.n - a.at } else { 0 } } }

    - "substringFromIndex:"(o, i: usize) -> Ref { let t = chars(o); within("-[NSString substringFromIndex:]", i as isize, t.len()); auto(made(Text(t[i..].to_vec(), Vec::new()))) }
    - "substringToIndex:"(o, i: usize) -> Ref { let t = chars(o); within("-[NSString substringToIndex:]", i as isize, t.len()); auto(made(Text(t[..i].to_vec(), Vec::new()))) }
    - "substringWithRange:"(o, r: Range) -> Ref { let t = chars(o); within("-[NSString substringWithRange:]", r.at.saturating_add(r.n), t.len()); auto(made(Text(part(&t, r).to_vec(), Vec::new()))) }
    - "stringByAppendingString:"(o, x: Ref) -> Ref { auto(made(Text([chars(o), chars(x)].concat(), Vec::new()))) }
    - "stringByReplacingOccurrencesOfString:withString:"(o, a: Ref, b: Ref) -> Ref { let r = CFStringCreateMutableCopy(0, 0, o); swap(r, a, b, 0, ALL); auto(r) }
    - "stringByReplacingOccurrencesOfString:withString:options:range:"(o, a: Ref, b: Ref, how: usize, g: Range) -> Ref { let r = CFStringCreateMutableCopy(0, 0, o); swap(r, a, b, how, g); auto(r) }
    - "stringByReplacingCharactersInRange:withString:"(o, g: Range, x: Ref) -> Ref { let r = CFStringCreateMutableCopy(0, 0, o); CFStringReplace(r, g, x); auto(r) }
    - "componentsSeparatedByString:"(o, x: Ref) -> Ref { if CFStringGetLength(x) == 0 { return auto(made(List(alloc::vec![CFStringCreateCopy(0, o)], usual()))); } auto(CFStringCreateArrayBySeparatingStrings(0, o, x)) }
    - "componentsSeparatedByCharactersInSet:"(o, s: Ref) -> Ref { auto(made(List(string(o).split(|c| has(s, c)).map(cf::new).collect(), usual()))) }
    - "stringByTrimmingCharactersInSet:"(o, s: Ref) -> Ref { words(string(o).trim_matches(|c| has(s, c))) }
    - "stringByPaddingToLength:withString:startingAtIndex:"(o, n: usize, x: Ref, at: usize) -> Ref { let (mut t, x) = (chars(o), chars(x)); t.truncate(n); if !x.is_empty() { t.extend(x.iter().cycle().skip(at).take(n - t.len())); } auto(made(Text(t, Vec::new()))) }
    - "lowercaseString"(o) -> Ref { words(&string(o).to_lowercase()) }
    - "uppercaseString"(o) -> Ref { words(&string(o).to_uppercase()) }
    - "localizedLowercaseString"(o) -> Ref { words(&string(o).to_lowercase()) }
    - "localizedUppercaseString"(o) -> Ref { words(&string(o).to_uppercase()) }
    - "lowercaseStringWithLocale:"(o, _l: Ref) -> Ref { words(&string(o).to_lowercase()) }
    - "uppercaseStringWithLocale:"(o, _l: Ref) -> Ref { words(&string(o).to_uppercase()) }
    - "capitalizedString"(o) -> Ref { let mut start = true; let t: String = string(o).chars().flat_map(|c| { let r: Vec<char> = if start { c.to_uppercase().collect() } else { c.to_lowercase().collect() }; start = !c.is_alphanumeric() && c != '\''; r }).collect(); words(&t) }
    - "precomposedStringWithCanonicalMapping"(o) -> Ref { auto(CFStringCreateCopy(0, o)) }
    - "decomposedStringWithCanonicalMapping"(o) -> Ref { auto(CFStringCreateCopy(0, o)) }
    - "precomposedStringWithCompatibilityMapping"(o) -> Ref { auto(CFStringCreateCopy(0, o)) }
    - "stringByFoldingWithOptions:locale:"(o, how: usize, _l: Ref) -> Ref { let t = string(o); words(&if how & 1 != 0 { t.to_lowercase() } else { t }) }
    - "lineRangeForRange:"(o, r: Range) -> Range { let t = chars(o); let (a, z) = (t[..r.at as usize].iter().rposition(|&c| c == 10).map_or(0, |i| i + 1), (r.at + r.n) as usize); let z = if z > a && t.get(z - 1) == Some(&10) && r.n > 0 { z } else { t[z..].iter().position(|&c| c == 10).map_or(t.len(), |i| z + i + 1) }; Range { at: a as isize, n: (z - a) as isize } }
    - "enumerateLinesUsingBlock:"(o, b: usize) { let mut stop = false; for l in string(o).lines() { let w = words(l); two(b, w, &mut stop); if stop { break; } } }
    - "enumerateSubstringsInRange:options:usingBlock:"(o, r: Range, how: usize, b: usize) {
        let t = chars(o);
        let (mut i, z, mut v) = (r.at as usize, (r.at + r.n) as usize, Vec::new());
        let letter = |c: u16| char::from_u32(c as u32).is_none_or(char::is_alphanumeric) || c == 39 || c == 0x2019;
        // Righe, paragrafi, lettere, parole, frasi: dove comincia ognuna, quanto è lunga, quanto con quello che la chiude.
        while i < z {
            let (mut e, stop): (usize, &dyn Fn(usize) -> bool) = match how & 255 { 2 => ((cluster(&t, i).at + cluster(&t, i).n) as usize, &|_| true), 3 => (i, &|k| !letter(t[k])), 4 => (i, &|k| k > 0 && b".!?\n".contains(&(t[k - 1] as u8)) && t[k - 1] < 128 && t[k] <= 32), _ => (i, &|k| t[k] == 10) };
            while e < z && !stop(e) { e += 1; }
            let mut n = e;
            while how & 255 != 2 && n < z && stop(n) || how & 255 == 4 && n < z && t[n] <= 32 { n += 1; if how & 255 < 2 { break; } }
            if e > i || how & 255 < 2 { v.push((Range { at: i as isize, n: (e - i) as isize }, n - i)); }
            i = n.max(i + 1);
        }
        if how & 0x100 != 0 { v.reverse(); }
        let mut stop = false;
        for (r, n) in v { let w = auto(made(Text(t[r.at as usize..(r.at + r.n) as usize].to_vec(), Vec::new()))); core::mem::transmute::<usize, extern "C" fn(usize, Ref, Range, Range, *mut bool)>(arm::to((*(b as *const block::Block)).run))(b, w, r, Range { at: r.at, n: n as isize }, &mut stop); if stop { break; } }
    }

    - "intValue"(o) -> i32 { whole_number(&string(o)).clamp(i32::MIN as i64, i32::MAX as i64) as i32 }
    - "integerValue"(o) -> isize { whole_number(&string(o)) as isize }
    - "longLongValue"(o) -> i64 { whole_number(&string(o)) }
    - "floatValue"(o) -> f32 { CFStringGetDoubleValue(o) as f32 }
    - "doubleValue"(o) -> f64 { CFStringGetDoubleValue(o) }
    - "boolValue"(o) -> bool { string(o).trim_start().trim_start_matches(['+', '-', '0']).starts_with(['Y', 'y', 'T', 't', '1', '2', '3', '4', '5', '6', '7', '8', '9']) }

    - "lastPathComponent"(o) -> Ref { let t = string(o); words(last(&t)) }
    - "pathExtension"(o) -> Ref { let t = string(o); words(cut_ext(last(&t)).1) }
    - "stringByDeletingLastPathComponent"(o) -> Ref { let t = string(o); words(above(&t)) }
    - "stringByDeletingPathExtension"(o) -> Ref { let t = string(o); let t = if t.len() > 1 { t.trim_end_matches('/') } else { &t }; let e = cut_ext(last(t)).1; words(if e.is_empty() { t } else { &t[..t.len() - e.len() - 1] }) }
    - "stringByAppendingPathComponent:"(o, x: Ref) -> Ref { words(&join(&string(o), &string(x))) }
    - "stringByAppendingPathExtension:"(o, x: Ref) -> Ref { words(&[string(o).trim_end_matches('/'), ".", &string(x)].concat()) }
    - "pathComponents"(o) -> Ref { let t = string(o); let v = t.starts_with('/').then_some("/").into_iter().chain(t.split('/').filter(|p| !p.is_empty())); auto(made(List(v.map(cf::new).collect(), usual()))) }
    - "isAbsolutePath"(o) -> bool { let t = string(o); t.starts_with(['/', '~']) }
    - "stringByExpandingTildeInPath"(o) -> Ref { let t = string(o); words(&match t.strip_prefix('~') { Some(r) if r.is_empty() || r.starts_with('/') => folder::home() + r, _ => t }) }
    - "stringByAbbreviatingWithTildeInPath"(o) -> Ref { let (t, h) = (string(o), folder::home()); words(&match t.strip_prefix(&*h) { Some(r) if r.is_empty() || r.starts_with('/') => ["~", r].concat(), _ => t }) }
    - "stringByStandardizingPath"(o) -> Ref { words(&tidy(&string(send!(o, "stringByExpandingTildeInPath")))) }
    - "stringByResolvingSymlinksInPath"(o) -> Ref { words(&folder::real(&string(o))) }
    - "stringByAddingPercentEncodingWithAllowedCharacters:"(o, s: Ref) -> Ref { let t: String = string(o).chars().map(|c| if c.is_ascii() && has(s, c) { c.to_string() } else { escape(c.encode_utf8(&mut [0; 4]).as_bytes(), b"") }).collect(); words(&t) }
    - "stringByAddingPercentEscapesUsingEncoding:"(o, _e: usize) -> Ref { words(&escape(string(o).as_bytes(), PATH)) }
    - "stringByRemovingPercentEncoding"(o) -> Ref { String::from_utf8(unescape(&string(o))).map_or(0, |t| words(&t)) }
    - "stringByReplacingPercentEscapesUsingEncoding:"(o, _e: usize) -> Ref { String::from_utf8(unescape(&string(o))).map_or(0, |t| words(&t)) }
    - "writeToFile:atomically:encoding:error:"(o, f: Ref, _a: bool, e: usize, err: *mut Ref) -> bool { let Some(b) = encode(&chars(o), code(e), 0) else { folder::oops(err, 517, &string(f)); return false }; folder::write(&string(f), &b, err) }
    - "writeToURL:atomically:encoding:error:"(o, u: Ref, a: bool, e: usize, err: *mut Ref) -> bool { send!(o, "writeToFile:atomically:encoding:error:", send!(u, "path"), a, e, err => bool) }
}
class! { NSMutableString: NSString;
    + "stringWithCapacity:"(c, _n: usize) -> Ref { auto(fill(born(c), Text(Vec::new(), Vec::new()))) }
    - "appendString:"(o, x: Ref) { CFStringAppend(o, x) }
    - "setString:"(o, x: Ref) { CFStringReplaceAll(o, x) }
    - "insertString:atIndex:"(o, x: Ref, i: usize) { within("-[NSMutableString insertString:atIndex:]", i as isize, CFStringGetLength(o) as usize); CFStringInsert(o, i as isize, x) }
    - "deleteCharactersInRange:"(o, r: Range) { within("-[NSMutableString deleteCharactersInRange:]", r.at.saturating_add(r.n), CFStringGetLength(o) as usize); CFStringDelete(o, r) }
    - "replaceCharactersInRange:withString:"(o, r: Range, x: Ref) { within("-[NSMutableString replaceCharactersInRange:withString:]", r.at.saturating_add(r.n), CFStringGetLength(o) as usize); CFStringReplace(o, r, x) }
    - "replaceOccurrencesOfString:withString:options:range:"(o, a: Ref, b: Ref, how: usize, r: Range) -> usize { swap(o, a, b, how, r) }
}
class! { NSConstantString: NSString;
    - "retain"(s) -> Ref { s }
    - "release"(_s) {}
    - "autorelease"(s) -> Ref { s }
    - "retainCount"(_s) -> usize { usize::MAX }
    - "copyWithZone:"(s, _z: usize) -> Ref { s }
}
unsafe fn format(f: Ref, va: fmt::Va) -> Vec<u16> { let mut o = Vec::new(); fmt::format(&mut o, string(f).as_bytes(), va); String::from_utf8_lossy(&o).encode_utf16().collect() }
unsafe extern "C" fn init_format(o: Ref, f: Ref, va: fmt::Va) -> Ref { letters(o, Some(format(f, va))) }
unsafe extern "C" fn v_with(c: Ref, _s: Sel, f: Ref, va: fmt::Va) -> Ref { auto(init_format(born(c), f, va)) }
unsafe extern "C" fn v_init(o: Ref, _s: Sel, f: Ref, va: fmt::Va) -> Ref { init_format(o, f, va) }
unsafe extern "C" fn v_init_in(o: Ref, _s: Sel, f: Ref, _l: Ref, va: fmt::Va) -> Ref { init_format(o, f, va) }
unsafe extern "C" fn v_more(o: Ref, _s: Sel, f: Ref, va: fmt::Va) -> Ref { auto(made(Text([chars(o), format(f, va)].concat(), Vec::new()))) }
unsafe extern "C" fn v_append(o: Ref, _s: Sel, f: Ref, va: fmt::Va) { let x = format(f, va); if let Text(t, _) = body(o) { t.extend(x); } }
variadic! { _hmac_with 3 v_with; _hmac_init 3 v_init; _hmac_init_in 4 v_init_in; _hmac_more 3 v_more; _hmac_append 3 v_append; }
loose! { NSString; + "stringWithFormat:" "Ref|Ref|Sel|Ref" _hmac_with; + "localizedStringWithFormat:" "Ref|Ref|Sel|Ref" _hmac_with; - "initWithFormat:" "Ref|Ref|Sel|Ref" _hmac_init; - "initWithFormat:locale:" "Ref|Ref|Sel|Ref|Ref" _hmac_init_in; - "stringByAppendingFormat:" "Ref|Ref|Sel|Ref" _hmac_more; }
loose! { NSMutableString; - "appendFormat:" "|Ref|Sel|Ref" _hmac_append; }

const NONE: Range = Range { at: isize::MAX, n: 0 };
unsafe fn find(o: Ref, x: Ref, how: usize, g: Range) -> Range { let mut r = NONE; if CFStringFindWithOptions(o, x, g, how, &mut r) == 0 { NONE } else { r } }
unsafe fn swap(r: Ref, a: Ref, b: Ref, how: usize, mut g: Range) -> usize {
    let (la, lb, mut n) = (CFStringGetLength(a), CFStringGetLength(b), 0);
    g.n = g.n.min(CFStringGetLength(r) - g.at);
    loop {
        let f = find(r, a, how & !4, g);
        if f.n == 0 { return n; }
        CFStringReplace(r, f, b);
        g = Range { at: f.at + lb, n: g.at + g.n - f.at - la };
        n += 1;
        if how & 8 != 0 { return n; }
    }
}
unsafe fn one_of(o: Ref, s: Ref, how: usize, g: Range) -> Range {
    let t = chars(o);
    let p = part(&t, g);
    let mut at = g.at;
    let hits = char::decode_utf16(p.iter().copied()).filter_map(|c| { let c = c.unwrap_or('\u{FFFD}'); let here = at; at += c.len_utf16() as isize; has(s, c).then_some(Range { at: here, n: c.len_utf16() as isize }) });
    (if how & 4 != 0 { hits.last() } else { let mut h = hits; h.next() }).unwrap_or(NONE)
}
/// Le lettere che si vedono come una sola: coppie UTF-16, accenti, congiunzioni e colori delle faccine.
pub fn cluster(t: &[u16], i: usize) -> Range {
    let joins = |c: u16| matches!(c, 0x300..=0x36F | 0x1AB0..=0x1AFF | 0x20D0..=0x20FF | 0xFE00..=0xFE0F | 0x200D | 0xDC00..=0xDFFF);
    if i >= t.len() { return Range { at: i as isize, n: 0 }; }
    let stuck = |k: usize| k < t.len() && (joins(t[k]) || k > 0 && t[k - 1] == 0x200D || t[k] == 0xD83C && t.get(k + 1).is_some_and(|c| (0xDFFB..=0xDFFF).contains(c)));
    let (mut a, mut z) = (i, i + 1);
    while a > 0 && stuck(a) { a -= 1; }
    while stuck(z) { z += 1; }
    Range { at: a as isize, n: (z - a) as isize }
}
/// Come li mette in fila il Finder: i numeri per quanto valgono, senza badare alle maiuscole.
unsafe fn natural(a: Ref, b: Ref) -> isize {
    let (x, y): (Vec<char>, Vec<char>) = (string(a).to_lowercase().chars().collect(), string(b).to_lowercase().chars().collect());
    let (mut i, mut k) = (0, 0);
    while i < x.len() && k < y.len() {
        if x[i].is_ascii_digit() && y[k].is_ascii_digit() {
            let take = |v: &[char], i: &mut usize| { while v.get(*i) == Some(&'0') { *i += 1; } let s = *i; while v.get(*i).is_some_and(char::is_ascii_digit) { *i += 1; } v[s..*i].to_vec() };
            let (m, n) = (take(&x, &mut i), take(&y, &mut k));
            match m.len().cmp(&n.len()).then(m.cmp(&n)) { core::cmp::Ordering::Equal => continue, o => return o as isize }
        }
        if x[i] != y[k] { return x[i].cmp(&y[k]) as isize; }
        (i, k) = (i + 1, k + 1);
    }
    (x.len() - i).cmp(&(y.len() - k)) as isize
}
fn whole_number(t: &str) -> i64 {
    let t = t.trim_start();
    let n = t.len() - t.trim_start_matches(['+', '-']).len();
    let d = t[n.min(1)..].bytes().take_while(u8::is_ascii_digit).fold(0i64, |v, c| v.saturating_mul(10).saturating_add((c - b'0') as i64));
    if t.starts_with('-') { -d } else { d }
}
/// L'ultimo nome di un percorso, senza barre in fondo.
pub fn last(t: &str) -> &str { let s = t.trim_end_matches('/'); if s.is_empty() { return if t.is_empty() { "" } else { "/" }; } s.rsplit('/').next().unwrap_or(s) }
pub fn above(t: &str) -> &str { let s = t.trim_end_matches('/'); match s.rfind('/') { Some(0) => "/", Some(i) => s[..i].trim_end_matches('/'), None if s.is_empty() && !t.is_empty() => "/", None => "" } }
pub fn cut_ext(n: &str) -> (&str, &str) { n.rsplit_once('.').filter(|e| !e.0.is_empty() && !e.1.contains(' ')).unwrap_or((n, "")) }
pub fn join(a: &str, b: &str) -> String { let b = b.trim_matches('/'); if a.is_empty() { return b.into(); } if b.is_empty() { return a.into(); } [a.trim_end_matches('/'), "/", b].concat() }
/// Senza `.`, `..` e barre doppie.
pub fn tidy(t: &str) -> String {
    let mut v: Vec<&str> = Vec::new();
    for p in t.split('/').filter(|p| !p.is_empty() && *p != ".") { if p == ".." && t.starts_with('/') { v.pop(); } else { v.push(p); } }
    [if t.starts_with('/') { "/" } else { "" }, &v.join("/")].concat()
}

// Gli insiemi di lettere.
#[derive(Clone)]
pub struct Chars { test: fn(char) -> bool, more: Vec<(u32, u32)>, not: bool }
impl Default for Chars { fn default() -> Chars { Chars { test: |_| false, more: Vec::new(), not: false } } }
unsafe extern "C" fn chars_die(o: Ref) { lose::<Chars>(o, 1) }
unsafe fn has(s: Ref, c: char) -> bool { if !is_kind(s, &NSCharacterSet.class) { return false; } let k = state::<Chars>(s, 1); (((k.test)(c)) || k.more.iter().any(|r| (r.0..=r.1).contains(&(c as u32)))) != k.not }
unsafe fn set(c: Chars) -> Ref { let o = make(&raw const NSMutableCharacterSet.class as *mut _, 0); *state(o, 1) = c; o }
fn of(test: fn(char) -> bool) -> Chars { Chars { test, ..Chars::default() } }
fn some(t: &str) -> Vec<(u32, u32)> { t.chars().map(|c| (c as u32, c as u32)).collect() }
const SUB: &str = "!$&'()*+,;=";
fn plain(c: char) -> bool { c.is_ascii_alphanumeric() || "-._~".contains(c) }
fn punct(c: char) -> bool { "!\"#%&'()*,-./:;?@[\\]_{}\u{A1}\u{A7}\u{AB}\u{B6}\u{B7}\u{BB}\u{BF}".contains(c) || matches!(c as u32, 0x2010..=0x2027 | 0x2030..=0x205E | 0x3001..=0x3003 | 0x3008..=0x3011) }
fn built(k: usize) -> Chars {
    match k {
        1 => of(char::is_control), 2 => of(|c| c == ' ' || c == '\t' || c.is_whitespace() && !matches!(c, '\n'..='\r' | '\u{85}' | '\u{2028}' | '\u{2029}')), 3 => of(char::is_whitespace), 4 => of(|c| c.is_numeric() && c.to_digit(10).is_some()),
        5 => of(char::is_alphabetic), 6 => of(char::is_lowercase), 7 => of(char::is_uppercase), 10 => of(char::is_alphanumeric), 11 => of(punct), 13 => of(char::is_uppercase), 14 => of(|c| "$+<=>^`|~\u{A2}\u{A3}\u{A4}\u{A5}\u{A9}\u{AC}\u{AE}\u{B0}\u{B1}\u{D7}\u{F7}\u{20AC}".contains(c) || matches!(c as u32, 0x2190..=0x2BFF)),
        15 => of(|c| matches!(c, '\n'..='\r' | '\u{85}' | '\u{2028}' | '\u{2029}')), _ => Chars::default(),
    }
}
class! { NSCharacterSet: NSObject, 1 dies chars_die;
    + "whitespaceCharacterSet"(_c) -> Ref { auto(set(built(2))) }
    + "whitespaceAndNewlineCharacterSet"(_c) -> Ref { auto(set(built(3))) }
    + "newlineCharacterSet"(_c) -> Ref { auto(set(built(15))) }
    + "decimalDigitCharacterSet"(_c) -> Ref { auto(set(built(4))) }
    + "letterCharacterSet"(_c) -> Ref { auto(set(built(5))) }
    + "lowercaseLetterCharacterSet"(_c) -> Ref { auto(set(built(6))) }
    + "uppercaseLetterCharacterSet"(_c) -> Ref { auto(set(built(7))) }
    + "alphanumericCharacterSet"(_c) -> Ref { auto(set(built(10))) }
    + "punctuationCharacterSet"(_c) -> Ref { auto(set(built(11))) }
    + "symbolCharacterSet"(_c) -> Ref { auto(set(built(14))) }
    + "controlCharacterSet"(_c) -> Ref { auto(set(built(1))) }
    + "illegalCharacterSet"(_c) -> Ref { auto(set(Chars::default())) }
    + "characterSet"(_c) -> Ref { auto(set(Chars::default())) }
    + "characterSetWithCharactersInString:"(_c, t: Ref) -> Ref { auto(set(Chars { more: some(&string(t)), ..Chars::default() })) }
    + "characterSetWithRange:"(_c, r: Range) -> Ref { auto(CFCharacterSetCreateWithCharactersInRange(0, r)) }
    + "URLQueryAllowedCharacterSet"(_c) -> Ref { auto(set(Chars { more: [some(SUB), some(":@/?")].concat(), ..of(plain) })) }
    + "URLFragmentAllowedCharacterSet"(_c) -> Ref { auto(set(Chars { more: [some(SUB), some(":@/?")].concat(), ..of(plain) })) }
    + "URLPathAllowedCharacterSet"(_c) -> Ref { auto(set(Chars { more: [some("!$&'()*+,="), some(":@/")].concat(), ..of(plain) })) }
    + "URLHostAllowedCharacterSet"(_c) -> Ref { auto(set(Chars { more: [some(SUB), some(":[]")].concat(), ..of(plain) })) }
    + "URLUserAllowedCharacterSet"(_c) -> Ref { auto(set(Chars { more: some(SUB), ..of(plain) })) }
    + "URLPasswordAllowedCharacterSet"(_c) -> Ref { auto(set(Chars { more: some(SUB), ..of(plain) })) }
    - "characterIsMember:"(o, c: u16) -> bool { char::from_u32(c as u32).is_some_and(|c| has(o, c)) }
    - "longCharacterIsMember:"(o, c: u32) -> bool { char::from_u32(c).is_some_and(|c| has(o, c)) }
    - "invertedSet"(o) -> Ref { auto(CFCharacterSetCreateInvertedSet(0, o)) }
    - "copyWithZone:"(o, _z: usize) -> Ref { set(state::<Chars>(o, 1).clone()) }
    - "mutableCopyWithZone:"(o, _z: usize) -> Ref { set(state::<Chars>(o, 1).clone()) }
}
class! { NSMutableCharacterSet: NSCharacterSet;
    - "addCharactersInString:"(o, t: Ref) { state::<Chars>(o, 1).more.extend(some(&string(t))) }
    - "addCharactersInRange:"(o, r: Range) { state::<Chars>(o, 1).more.push((r.at as u32, (r.at + r.n - 1) as u32)) }
    - "removeCharactersInString:"(o, t: Ref) { let t = string(t); let keep: Vec<(u32, u32)> = (0..0x3000).filter_map(char::from_u32).filter(|&c| has(o, c) && !t.contains(c)).map(|c| (c as u32, c as u32)).collect(); *state(o, 1) = Chars { more: keep, ..Chars::default() }; }
    - "formUnionWithCharacterSet:"(o, s: Ref) { let all: Vec<(u32, u32)> = (0..0x3000).filter_map(char::from_u32).filter(|&c| has(s, c)).map(|c| (c as u32, c as u32)).collect(); state::<Chars>(o, 1).more.extend(all) }
    - "invert"(o) { let s = state::<Chars>(o, 1); s.not = !s.not; }
}
c! {
    fn CFCharacterSetGetPredefined(k: isize) -> Ref { static mut ALL: [Ref; 16] = [0; 16]; let k = k as usize & 15; if ALL[k] == 0 { ALL[k] = set(built(k)); } ALL[k] }
    fn CFCharacterSetCreateWithCharactersInString(_a: usize, t: Ref) -> Ref { set(Chars { more: some(&string(t)), ..Chars::default() }) }
    fn CFCharacterSetCreateWithCharactersInRange(_a: usize, r: Range) -> Ref { set(Chars { more: alloc::vec![(r.at as u32, (r.at + r.n - 1) as u32)], ..Chars::default() }) }
    fn CFCharacterSetCreateMutable(_a: usize) -> Ref { set(Chars::default()) }
    fn CFCharacterSetCreateInvertedSet(_a: usize, s: Ref) -> Ref { let k = state::<Chars>(s, 1).clone(); set(Chars { not: !k.not, ..k }) }
    fn CFCharacterSetIsCharacterMember(s: Ref, c: u16) -> bool { char::from_u32(c as u32).is_some_and(|c| has(s, c)) }
    fn CFCharacterSetIsLongCharacterMember(s: Ref, c: u32) -> bool { char::from_u32(c).is_some_and(|c| has(s, c)) }
    fn CFCharacterSetAddCharactersInRange(s: Ref, r: Range) { state::<Chars>(s, 1).more.push((r.at as u32, (r.at + r.n - 1) as u32)) }
    fn CFStringTrim(r: Ref, x: Ref) { let (mut t, x) = (string(r), string(x)); while !x.is_empty() && t.starts_with(&*x) { t.drain(..x.len()); } while !x.is_empty() && t.ends_with(&*x) { t.truncate(t.len() - x.len()); } if let Text(o, _) = body(r) { *o = t.encode_utf16().collect(); } }
    fn CFStringFindAndReplace(r: Ref, a: Ref, b: Ref, g: Range, how: usize) -> isize { swap(r, a, b, how, g) as isize }
    fn CFStringGetRangeOfComposedCharactersAtIndex(r: Ref, i: isize) -> Range { cluster(&chars(r), i as usize) }
}

// I numeri, e un valore qualsiasi con la forma che dice il compilatore.
#[derive(Default)]
struct Thing { kind: Vec<u8>, bytes: Vec<u8> }
unsafe extern "C" fn value_die(o: Ref) { if !ours(o) { lose::<Thing>(o, 1) } }
#[repr(C)] #[derive(Clone, Copy, Default, PartialEq, Debug)] pub struct Point { pub x: f64, pub y: f64 }
#[repr(C)] #[derive(Clone, Copy, Default, PartialEq, Debug)] pub struct Size { pub w: f64, pub h: f64 }
#[repr(C)] #[derive(Clone, Copy, Default, PartialEq, Debug)] pub struct Rect { pub at: Point, pub size: Size }
/// Quanti byte occupa una cosa di quel tipo, e a che multiplo comincia.
pub fn measure(t: &[u8]) -> (usize, usize) {
    let t = &t[t.iter().take_while(|c| b"rnNoORVA".contains(c)).count()..];
    match t.first() {
        Some(b'c' | b'C' | b'B') => (1, 1), Some(b's' | b'S') => (2, 2), Some(b'i' | b'I' | b'f') => (4, 4), Some(b'D') => (16, 16), Some(b'v') | None => (0, 1),
        Some(b'{') => { let (mut n, mut a, mut i) = (0usize, 1, t.iter().position(|&c| c == b'=').map_or(t.len(), |i| i + 1)); while i < t.len() && t[i] != b'}' { let k = runtime::span(&t[i..]).max(1); let (s, l) = measure(&t[i..i + k]); n = n.next_multiple_of(l) + s; a = a.max(l); i += k; } (n.next_multiple_of(a), a) }
        Some(b'[') => { let d = t[1..].iter().take_while(|c| c.is_ascii_digit()).count(); let n: usize = core::str::from_utf8(&t[1..1 + d]).ok().and_then(|n| n.parse().ok()).unwrap_or(0); let (s, a) = measure(&t[1 + d..]); (s * n, a) }
        _ => (8, 8),
    }
}
unsafe fn boxed<T>(kind: &[u8], v: &T) -> Ref { let o = make(&raw const NSValue.class as *mut _, 0); *state(o, 1) = Thing { kind: [kind, b"\0"].concat(), bytes: raw((v as *const T).cast(), size_of::<T>()).to_vec() }; o }
unsafe fn unboxed<T: Copy + Default>(o: Ref) -> T { let s = state::<Thing>(o, 1); let mut v = T::default(); core::ptr::copy_nonoverlapping(s.bytes.as_ptr(), (&raw mut v).cast(), s.bytes.len().min(size_of::<T>())); v }
class! { NSValue: NSObject, 1 dies value_die;
    + "valueWithBytes:objCType:"(c, p: *const u8, t: *const u8) -> Ref { auto(send!(send!(c, "alloc"), "initWithBytes:objCType:", p, t)) }
    + "value:withObjCType:"(c, p: *const u8, t: *const u8) -> Ref { auto(send!(send!(c, "alloc"), "initWithBytes:objCType:", p, t)) }
    + "valueWithPointer:"(_c, p: usize) -> Ref { auto(boxed(b"^v", &p)) }
    + "valueWithNonretainedObject:"(_c, p: usize) -> Ref { auto(boxed(b"@", &p)) }
    + "valueWithRange:"(_c, r: Range) -> Ref { auto(boxed(b"{_NSRange=QQ}", &r)) }
    + "valueWithPoint:"(_c, r: Point) -> Ref { auto(boxed(b"{CGPoint=dd}", &r)) }
    + "valueWithSize:"(_c, r: Size) -> Ref { auto(boxed(b"{CGSize=dd}", &r)) }
    + "valueWithRect:"(_c, r: Rect) -> Ref { auto(boxed(b"{CGRect={CGPoint=dd}{CGSize=dd}}", &r)) }
    - "initWithBytes:objCType:"(o, p: *const u8, t: *const u8) -> Ref { *state(o, 1) = Thing { kind: [bytes(t), b"\0"].concat(), bytes: raw(p, measure(bytes(t)).0).to_vec() }; o }
    - "getValue:"(o, p: *mut u8) { let s = state::<Thing>(o, 1); core::ptr::copy_nonoverlapping(s.bytes.as_ptr(), p, s.bytes.len()); }
    - "getValue:size:"(o, p: *mut u8, n: usize) { let s = state::<Thing>(o, 1); core::ptr::copy_nonoverlapping(s.bytes.as_ptr(), p, s.bytes.len().min(n)); }
    - "objCType"(o) -> *const u8 { state::<Thing>(o, 1).kind.as_ptr() }
    - "pointerValue"(o) -> usize { unboxed(o) }
    - "nonretainedObjectValue"(o) -> usize { unboxed(o) }
    - "rangeValue"(o) -> Range { unboxed(o) }
    - "pointValue"(o) -> Point { unboxed(o) }
    - "sizeValue"(o) -> Size { unboxed(o) }
    - "rectValue"(o) -> Rect { unboxed(o) }
    - "isEqual:"(o, x: Ref) -> bool { o == x || is_kind(x, &NSValue.class) && !ours(x) && { let (a, b) = (state::<Thing>(o, 1), state::<Thing>(x, 1)); a.kind == b.kind && a.bytes == b.bytes } }
    - "isEqualToValue:"(o, x: Ref) -> bool { send!(o, "isEqual:", x => bool) }
    - "hash"(o) -> usize { state::<Thing>(o, 1).bytes.iter().fold(5381, |h: usize, &c| h.wrapping_mul(33) ^ c as usize) }
    - "copyWithZone:"(o, _z: usize) -> Ref { objc_retain(o) }
}
pub unsafe fn int(o: Ref) -> i64 { match body(o) { Int(i, _) => *i, Real(f, _) => *f as i64, Bool(b) => *b as i64, _ => 0 } }
pub unsafe fn real(o: Ref) -> f64 { match body(o) { Int(i, k) => cf::float(*i, *k), Real(f, _) => *f, Bool(b) => *b as i64 as f64, _ => 0.0 } }
pub unsafe fn number(i: i64) -> Ref { auto(made(Int(i, 4))) }
/// `numberWithInt:` e tutti gli altri: come nasce, come si legge.
macro_rules! numbers { ($($with:literal $init:literal $get:literal $t:ty, $b:expr, $r:expr;)*) => {
    class! { NSNumber: NSValue;
        + "allocWithZone:"(c, _z: usize) -> Ref { born(c) }
        + "numberWithBool:"(_c, v: bool) -> Ref { if v { kCFBooleanTrue as Ref } else { kCFBooleanFalse as Ref } }
        - "initWithBool:"(o, v: bool) -> Ref { instead(o, if v { kCFBooleanTrue as Ref } else { kCFBooleanFalse as Ref }) }
        - "boolValue"(o) -> bool { real(o) != 0.0 }
        $( + $with(_c, v: $t) -> Ref { auto(made(($b)(v))) } - $init(o, v: $t) -> Ref { fill(o, ($b)(v)) } - $get(o) -> $t { ($r)(o) as $t } )*
        - "objCType"(o) -> *const u8 { match body(o) { Bool(_) => c"c", Real(_, 5) => c"f", Real(..) => c"d", Int(_, 1) => c"c", Int(_, 2) => c"s", Int(_, 3) => c"i", _ => c"q" }.as_ptr().cast() }
        - "getValue:"(o, p: *mut u8) { CFNumberGetValue(o, CFNumberGetType(o), p); }
        - "pointerValue"(o) -> usize { int(o) as usize }
        - "stringValue"(o) -> Ref { words(&shown(o)) }
        - "description"(o) -> Ref { words(&shown(o)) }
        - "descriptionWithLocale:"(o, _l: Ref) -> Ref { words(&shown(o)) }
        - "compare:"(o, x: Ref) -> isize { real(o).partial_cmp(&real(x)).map_or(0, |c| c as isize) }
        - "isEqual:"(o, x: Ref) -> bool { o == x || x != 0 && matches!(body(x), Bool(_) | Int(..) | Real(..)) && real(o) == real(x) }
        - "isEqualToNumber:"(o, x: Ref) -> bool { o == x || real(o) == real(x) }
        - "hash"(o) -> usize { (int(o) as usize).wrapping_mul(2654435761) }
        - "copyWithZone:"(o, _z: usize) -> Ref { objc_retain(o) }
        - "decimalValue"(o) -> f64 { real(o) }
    }
} }
fn big(v: usize) -> cf::Body { Int(v as i64, if v > i64::MAX as usize { 17 } else { 4 }) }
numbers! {
    "numberWithChar:" "initWithChar:" "charValue" i8, |v| Int(v as i64, 1), |o| int(o); "numberWithUnsignedChar:" "initWithUnsignedChar:" "unsignedCharValue" u8, |v| Int(v as i64, 2), |o| int(o);
    "numberWithShort:" "initWithShort:" "shortValue" i16, |v| Int(v as i64, 2), |o| int(o); "numberWithUnsignedShort:" "initWithUnsignedShort:" "unsignedShortValue" u16, |v| Int(v as i64, 3), |o| int(o);
    "numberWithInt:" "initWithInt:" "intValue" i32, |v| Int(v as i64, 3), |o| int(o); "numberWithUnsignedInt:" "initWithUnsignedInt:" "unsignedIntValue" u32, |v| Int(v as i64, 4), |o| int(o);
    "numberWithLong:" "initWithLong:" "longValue" i64, |v| Int(v, 4), |o| int(o); "numberWithUnsignedLong:" "initWithUnsignedLong:" "unsignedLongValue" usize, big, |o| int(o);
    "numberWithLongLong:" "initWithLongLong:" "longLongValue" i64, |v| Int(v, 4), |o| int(o); "numberWithUnsignedLongLong:" "initWithUnsignedLongLong:" "unsignedLongLongValue" usize, big, |o| int(o);
    "numberWithInteger:" "initWithInteger:" "integerValue" isize, |v| Int(v as i64, 4), |o| int(o); "numberWithUnsignedInteger:" "initWithUnsignedInteger:" "unsignedIntegerValue" usize, big, |o| int(o);
    "numberWithFloat:" "initWithFloat:" "floatValue" f32, |v| Real(v as f64, 5), |o| real(o); "numberWithDouble:" "initWithDouble:" "doubleValue" f64, |v| Real(v, 6), |o| real(o);
}
class! { __NSCFBoolean: NSNumber; }

// I dati.
class! { NSData: NSObject;
    + "allocWithZone:"(c, _z: usize) -> Ref { born(c) }
    + "data"(c) -> Ref { auto(fill(born(c), Data(Vec::new()))) }
    + "dataWithBytes:length:"(c, p: *const u8, n: usize) -> Ref { auto(fill(born(c), Data(raw(p, n).to_vec()))) }
    + "dataWithBytesNoCopy:length:"(c, p: *mut u8, n: usize) -> Ref { let r = fill(born(c), Data(raw(p, n).to_vec())); malloc::free(p); auto(r) }
    + "dataWithBytesNoCopy:length:freeWhenDone:"(c, p: *mut u8, n: usize, free: bool) -> Ref { let r = fill(born(c), Data(raw(p, n).to_vec())); if free { malloc::free(p); } auto(r) }
    + "dataWithData:"(c, d: Ref) -> Ref { auto(fill(born(c), Data(data(d).clone()))) }
    + "dataWithContentsOfFile:"(c, f: Ref) -> Ref { auto(send!(born(c), "initWithContentsOfFile:options:error:", f, 0usize, 0usize)) }
    + "dataWithContentsOfFile:options:error:"(c, f: Ref, how: usize, err: *mut Ref) -> Ref { auto(send!(born(c), "initWithContentsOfFile:options:error:", f, how, err)) }
    + "dataWithContentsOfMappedFile:"(c, f: Ref) -> Ref { auto(send!(born(c), "initWithContentsOfFile:options:error:", f, 0usize, 0usize)) }
    + "dataWithContentsOfURL:"(c, u: Ref) -> Ref { auto(send!(born(c), "initWithContentsOfFile:options:error:", send!(u, "path"), 0usize, 0usize)) }
    + "dataWithContentsOfURL:options:error:"(c, u: Ref, how: usize, err: *mut Ref) -> Ref { auto(send!(born(c), "initWithContentsOfFile:options:error:", send!(u, "path"), how, err)) }
    - "init"(o) -> Ref { fill(o, Data(Vec::new())) }
    - "initWithBytes:length:"(o, p: *const u8, n: usize) -> Ref { fill(o, Data(raw(p, n).to_vec())) }
    - "initWithBytesNoCopy:length:"(o, p: *mut u8, n: usize) -> Ref { let r = fill(o, Data(raw(p, n).to_vec())); malloc::free(p); r }
    - "initWithBytesNoCopy:length:freeWhenDone:"(o, p: *mut u8, n: usize, free: bool) -> Ref { let r = fill(o, Data(raw(p, n).to_vec())); if free { malloc::free(p); } r }
    - "initWithBytesNoCopy:length:deallocator:"(o, p: *mut u8, n: usize, b: usize) -> Ref { let r = fill(o, Data(raw(p, n).to_vec())); if b != 0 { two(b, p as usize, n as *mut bool); } r }
    - "initWithData:"(o, d: Ref) -> Ref { fill(o, Data(data(d).clone())) }
    - "initWithContentsOfFile:"(o, f: Ref) -> Ref { send!(o, "initWithContentsOfFile:options:error:", f, 0usize, 0usize) }
    - "initWithContentsOfFile:options:error:"(o, f: Ref, _how: usize, err: *mut Ref) -> Ref { if f == 0 { return instead(o, 0); } match folder::slurp(&string(f)) { Ok(b) => fill(o, Data(b)), Err(n) => { folder::failed(err, n, false, &string(f)); instead(o, 0) } } }
    - "initWithContentsOfURL:"(o, u: Ref) -> Ref { send!(o, "initWithContentsOfFile:options:error:", send!(u, "path"), 0usize, 0usize) }
    - "initWithBase64EncodedString:options:"(o, t: Ref, _how: usize) -> Ref { from64(string(t).as_bytes()).map_or_else(|| instead(o, 0), |b| fill(o, Data(b))) }
    - "initWithBase64EncodedData:options:"(o, d: Ref, _how: usize) -> Ref { from64(data(d)).map_or_else(|| instead(o, 0), |b| fill(o, Data(b))) }
    - "base64EncodedStringWithOptions:"(o, _how: usize) -> Ref { words(&to64(data(o))) }
    - "base64EncodedDataWithOptions:"(o, _how: usize) -> Ref { auto(made(Data(to64(data(o)).into_bytes()))) }
    - "length"(o) -> usize { data(o).len() }
    - "bytes"(o) -> *const u8 { let d = data(o); if d.is_empty() { core::ptr::null() } else { d.as_ptr() } }
    - "getBytes:"(o, p: *mut u8) { let d = data(o); core::ptr::copy_nonoverlapping(d.as_ptr(), p, d.len()); }
    - "getBytes:length:"(o, p: *mut u8, n: usize) { let d = data(o); core::ptr::copy_nonoverlapping(d.as_ptr(), p, d.len().min(n)); }
    - "getBytes:range:"(o, p: *mut u8, r: Range) { within("-[NSData getBytes:range:]", r.at.saturating_add(r.n), data(o).len()); CFDataGetBytes(o, r, p) }
    - "subdataWithRange:"(o, r: Range) -> Ref { let d = data(o); within("-[NSData subdataWithRange:]", r.at.saturating_add(r.n), d.len()); auto(made(Data(d[r.at as usize..(r.at + r.n) as usize].to_vec()))) }
    - "rangeOfData:options:range:"(o, x: Ref, how: usize, r: Range) -> Range { let (d, x) = (&data(o)[r.at as usize..(r.at + r.n) as usize], data(x)); if x.is_empty() { return NONE; } let mut w = d.windows(x.len()); (if how & 2 != 0 { d.starts_with(x).then_some(0) } else if how & 1 != 0 { w.rposition(|w| w == x) } else { w.position(|w| w == x) }).map_or(NONE, |i| Range { at: r.at + i as isize, n: x.len() as isize }) }
    - "isEqualToData:"(o, x: Ref) -> bool { data(o) == data(x) }
    - "isEqual:"(o, x: Ref) -> bool { CFEqual(o, x) != 0 }
    - "hash"(o) -> usize { CFHash(o) }
    - "description"(o) -> Ref { words(&shown(o)) }
    - "copyWithZone:"(o, _z: usize) -> Ref { made(Data(data(o).clone())) }
    - "mutableCopyWithZone:"(o, _z: usize) -> Ref { made(Data(data(o).clone())) }
    - "writeToFile:atomically:"(o, f: Ref, _a: bool) -> bool { folder::write(&string(f), data(o), core::ptr::null_mut()) }
    - "writeToFile:options:error:"(o, f: Ref, _how: usize, err: *mut Ref) -> bool { folder::write(&string(f), data(o), err) }
    - "writeToURL:atomically:"(o, u: Ref, _a: bool) -> bool { folder::write(&string(send!(u, "path")), data(o), core::ptr::null_mut()) }
    - "writeToURL:options:error:"(o, u: Ref, _how: usize, err: *mut Ref) -> bool { folder::write(&string(send!(u, "path")), data(o), err) }
}
class! { NSMutableData: NSData;
    + "dataWithCapacity:"(c, _n: usize) -> Ref { auto(fill(born(c), Data(Vec::new()))) }
    + "dataWithLength:"(c, n: usize) -> Ref { auto(fill(born(c), Data(alloc::vec![0; n]))) }
    - "initWithCapacity:"(o, _n: usize) -> Ref { fill(o, Data(Vec::new())) }
    - "initWithLength:"(o, n: usize) -> Ref { fill(o, Data(alloc::vec![0; n])) }
    - "mutableBytes"(o) -> *mut u8 { data(o).as_mut_ptr() }
    - "appendBytes:length:"(o, p: *const u8, n: usize) { data(o).extend_from_slice(raw(p, n)) }
    - "appendData:"(o, x: Ref) { let x = data(x).clone(); data(o).extend(x) }
    - "setData:"(o, x: Ref) { let x = data(x).clone(); *data(o) = x; }
    - "setLength:"(o, n: usize) { data(o).resize(n, 0) }
    - "increaseLengthBy:"(o, n: usize) { let d = data(o); d.resize(d.len() + n, 0) }
    - "resetBytesInRange:"(o, r: Range) { let (d, z) = (data(o), (r.at + r.n) as usize); if d.len() < z { d.resize(z, 0); } d[r.at as usize..z].fill(0) }
    - "replaceBytesInRange:withBytes:"(o, r: Range, p: *const u8) { let (d, z) = (data(o), (r.at + r.n) as usize); if d.len() < z { d.resize(z, 0); } d[r.at as usize..z].copy_from_slice(raw(p, r.n as usize)) }
    - "replaceBytesInRange:withBytes:length:"(o, r: Range, p: *const u8, n: usize) { within("-[NSMutableData replaceBytesInRange:withBytes:length:]", r.at + r.n, data(o).len()); data(o).splice(r.at as usize..(r.at + r.n) as usize, raw(p, n).iter().copied()); }
}
const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
pub fn to64(b: &[u8]) -> String { b.chunks(3).flat_map(|c| { let v = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32; (0..4).map(move |i| if i > c.len() { '=' } else { ABC[(v >> (18 - 6 * i)) as usize & 63] as char }) }).collect() }
pub fn from64(b: &[u8]) -> Option<Vec<u8>> {
    let (mut o, mut v, mut n) = (Vec::new(), 0u32, 0);
    for c in b.iter().filter(|c| !c.is_ascii_whitespace() && **c != b'=') { v = v << 6 | ABC.iter().position(|a| a == c)? as u32; n += 6; if n >= 8 { n -= 8; o.push((v >> n) as u8); } }
    Some(o)
}

// Le date e i fusi.
unsafe fn when(o: Ref) -> f64 { match body(o) { Date(t) => *t, _ => 0.0 } }
const FAR: f64 = 63_113_904_000.0;
class! { NSDate: NSObject;
    + "allocWithZone:"(c, _z: usize) -> Ref { born(c) }
    + "date"(_c) -> Ref { auto(made(Date(CFAbsoluteTimeGetCurrent()))) }
    + "now"(_c) -> Ref { auto(made(Date(CFAbsoluteTimeGetCurrent()))) }
    + "dateWithTimeIntervalSinceNow:"(_c, s: f64) -> Ref { auto(made(Date(CFAbsoluteTimeGetCurrent() + s))) }
    + "dateWithTimeIntervalSinceReferenceDate:"(_c, s: f64) -> Ref { auto(made(Date(s))) }
    + "dateWithTimeIntervalSince1970:"(_c, s: f64) -> Ref { auto(made(Date(s - SINCE_1970))) }
    + "dateWithTimeInterval:sinceDate:"(_c, s: f64, d: Ref) -> Ref { auto(made(Date(when(d) + s))) }
    + "distantPast"(_c) -> Ref { auto(made(Date(-FAR))) }
    + "distantFuture"(_c) -> Ref { auto(made(Date(FAR))) }
    + "timeIntervalSinceReferenceDate"(_c) -> f64 { CFAbsoluteTimeGetCurrent() }
    - "init"(o) -> Ref { fill(o, Date(CFAbsoluteTimeGetCurrent())) }
    - "initWithTimeIntervalSinceNow:"(o, s: f64) -> Ref { fill(o, Date(CFAbsoluteTimeGetCurrent() + s)) }
    - "initWithTimeIntervalSinceReferenceDate:"(o, s: f64) -> Ref { fill(o, Date(s)) }
    - "initWithTimeIntervalSince1970:"(o, s: f64) -> Ref { fill(o, Date(s - SINCE_1970)) }
    - "initWithTimeInterval:sinceDate:"(o, s: f64, d: Ref) -> Ref { fill(o, Date(when(d) + s)) }
    - "timeIntervalSinceReferenceDate"(o) -> f64 { when(o) }
    - "timeIntervalSinceNow"(o) -> f64 { when(o) - CFAbsoluteTimeGetCurrent() }
    - "timeIntervalSince1970"(o) -> f64 { when(o) + SINCE_1970 }
    - "timeIntervalSinceDate:"(o, d: Ref) -> f64 { when(o) - when(d) }
    - "dateByAddingTimeInterval:"(o, s: f64) -> Ref { auto(made(Date(when(o) + s))) }
    - "addTimeInterval:"(o, s: f64) -> Ref { auto(made(Date(when(o) + s))) }
    - "compare:"(o, d: Ref) -> isize { when(o).partial_cmp(&when(d)).map_or(0, |c| c as isize) }
    - "earlierDate:"(o, d: Ref) -> Ref { if when(o) <= when(d) { o } else { d } }
    - "laterDate:"(o, d: Ref) -> Ref { if when(o) >= when(d) { o } else { d } }
    - "isEqualToDate:"(o, d: Ref) -> bool { when(o) == when(d) }
    - "isEqual:"(o, d: Ref) -> bool { CFEqual(o, d) != 0 }
    - "hash"(o) -> usize { CFHash(o) }
    - "copyWithZone:"(o, _z: usize) -> Ref { objc_retain(o) }
    - "description"(o) -> Ref { words(&time::written("%Y-%m-%d %H:%M:%S +0000", when(o) + SINCE_1970, None)) }
    - "descriptionWithLocale:"(o, _l: Ref) -> Ref { words(&time::written("%Y-%m-%d %H:%M:%S %z", when(o) + SINCE_1970, Some(""))) }
}
/// Il nome del fuso di un oggetto; vuoto: quello del computer.
pub unsafe fn zone_of(o: Ref) -> String { match body(o) { Zone(z) => z.clone(), _ => String::new() } }
unsafe fn offset(o: Ref, d: Ref) -> (i64, bool, String) { time::offset(&zone_of(o), if d == 0 { CFAbsoluteTimeGetCurrent() } else { when(d) } + SINCE_1970) }
class! { NSTimeZone: NSObject;
    + "allocWithZone:"(c, _z: usize) -> Ref { born(c) }
    + "systemTimeZone"(_c) -> Ref { auto(CFTimeZoneCopySystem()) }
    + "localTimeZone"(_c) -> Ref { auto(CFTimeZoneCopySystem()) }
    + "defaultTimeZone"(_c) -> Ref { auto(CFTimeZoneCopySystem()) }
    + "setDefaultTimeZone:"(_c, _z: Ref) {}
    + "resetSystemTimeZone"(_c) { time::tzset() }
    + "timeZoneWithName:"(_c, n: Ref) -> Ref { let n = string(n); if time::known(&n) { auto(made(Zone(n))) } else { 0 } }
    + "timeZoneWithAbbreviation:"(_c, n: Ref) -> Ref { let n = string(n); auto(made(Zone(match &*n { "UTC" | "GMT" => "GMT".into(), "CET" | "CEST" => "Europe/Paris".into(), "PST" | "PDT" => "America/Los_Angeles".into(), "EST" | "EDT" => "America/New_York".into(), _ => return 0 }))) }
    + "timeZoneForSecondsFromGMT:"(_c, s: isize) -> Ref { auto(made(Zone(if s == 0 { "GMT".into() } else { alloc::format!("GMT{}{:02}{:02}", if s < 0 { '-' } else { '+' }, s.abs() / 3600, s.abs() / 60 % 60) }))) }
    + "knownTimeZoneNames"(_c) -> Ref { auto(made(List(time::names().iter().map(|n| cf::new(n)).collect(), usual()))) }
    - "initWithName:"(o, n: Ref) -> Ref { let n = string(n); if time::known(&n) { fill(o, Zone(n)) } else { instead(o, 0) } }
    - "name"(o) -> Ref { words(&zone_of(o)) }
    - "abbreviation"(o) -> Ref { words(&offset(o, 0).2) }
    - "abbreviationForDate:"(o, d: Ref) -> Ref { words(&offset(o, d).2) }
    - "secondsFromGMT"(o) -> isize { offset(o, 0).0 as isize }
    - "secondsFromGMTForDate:"(o, d: Ref) -> isize { offset(o, d).0 as isize }
    - "isDaylightSavingTime"(o) -> bool { offset(o, 0).1 }
    - "isDaylightSavingTimeForDate:"(o, d: Ref) -> bool { offset(o, d).1 }
    - "daylightSavingTimeOffset"(o) -> f64 { if offset(o, 0).1 { 3600.0 } else { 0.0 } }
    - "daylightSavingTimeOffsetForDate:"(o, d: Ref) -> f64 { if offset(o, d).1 { 3600.0 } else { 0.0 } }
    - "nextDaylightSavingTimeTransitionAfterDate:"(o, d: Ref) -> Ref { time::change(&zone_of(o), when(d) + SINCE_1970).map_or(0, |t| auto(made(Date(t - SINCE_1970)))) }
    - "localizedName:locale:"(o, _s: isize, _l: Ref) -> Ref { words(&zone_of(o)) }
    - "isEqualToTimeZone:"(o, x: Ref) -> bool { zone_of(o) == zone_of(x) }
    - "isEqual:"(o, x: Ref) -> bool { CFEqual(o, x) != 0 }
    - "hash"(o) -> usize { CFHash(o) }
    - "copyWithZone:"(o, _z: usize) -> Ref { objc_retain(o) }
    - "description"(o) -> Ref { let z = offset(o, 0); words(&alloc::format!("{} ({}) offset {}", zone_of(o), z.2, z.0)) }
}
class! { NSLocale: NSObject;
    + "allocWithZone:"(c, _z: usize) -> Ref { born(c) }
    + "currentLocale"(_c) -> Ref { auto(CFLocaleCopyCurrent()) }
    + "autoupdatingCurrentLocale"(_c) -> Ref { auto(CFLocaleCopyCurrent()) }
    + "systemLocale"(_c) -> Ref { CFLocaleGetSystem() }
    + "localeWithLocaleIdentifier:"(_c, n: Ref) -> Ref { auto(CFLocaleCreate(0, n)) }
    + "preferredLanguages"(_c) -> Ref { auto(CFLocaleCopyPreferredLanguages()) }
    + "characterDirectionForLanguage:"(_c, n: Ref) -> usize { let t = string(n); 1 + ["ar", "he", "fa", "ur", "yi"].contains(&t.split(['-', '_']).next().unwrap_or("")) as usize }
    + "availableLocaleIdentifiers"(_c) -> Ref { auto(made(List(alloc::vec![cf::new(&lang())], usual()))) }
    - "initWithLocaleIdentifier:"(o, n: Ref) -> Ref { fill(o, Locale(string(n))) }
    - "localeIdentifier"(o) -> Ref { CFLocaleGetIdentifier(o) }
    - "objectForKey:"(o, k: Ref) -> Ref { CFLocaleGetValue(o, k) }
    - "languageCode"(o) -> Ref { CFLocaleGetValue(o, kCFLocaleLanguageCode as *const _ as Ref) }
    - "countryCode"(o) -> Ref { CFLocaleGetValue(o, kCFLocaleCountryCode as *const _ as Ref) }
    - "decimalSeparator"(o) -> Ref { CFLocaleGetValue(o, kCFLocaleDecimalSeparator as *const _ as Ref) }
    - "groupingSeparator"(o) -> Ref { CFLocaleGetValue(o, kCFLocaleGroupingSeparator as *const _ as Ref) }
    - "displayNameForKey:value:"(_o, _k: Ref, v: Ref) -> Ref { v }
    - "usesMetricSystem"(o) -> bool { !string(o).ends_with("US") }
    - "isEqual:"(o, x: Ref) -> bool { CFEqual(o, x) != 0 }
    - "hash"(o) -> usize { CFHash(o) }
    - "copyWithZone:"(o, _z: usize) -> Ref { objc_retain(o) }
}
class! { NSUUID: NSObject;
    + "allocWithZone:"(c, _z: usize) -> Ref { born(c) }
    + "UUID"(_c) -> Ref { auto(CFUUIDCreate(0)) }
    - "init"(o) -> Ref { instead(o, CFUUIDCreate(0)) }
    - "initWithUUIDBytes:"(o, p: *const [u8; 16]) -> Ref { fill(o, Uuid(*p)) }
    - "initWithUUIDString:"(o, t: Ref) -> Ref { let t = string(t).replace('-', ""); let mut u = [0; 16]; if t.len() != 32 || !t.is_ascii() { return instead(o, 0); } for (i, b) in u.iter_mut().enumerate() { match u8::from_str_radix(&t[i * 2..i * 2 + 2], 16) { Ok(v) => *b = v, _ => return instead(o, 0) } } fill(o, Uuid(u)) }
    - "getUUIDBytes:"(o, p: *mut [u8; 16]) { if let Uuid(u) = body(o) { *p = *u; } }
    - "UUIDString"(o) -> Ref { words(&shown(o)) }
    - "description"(o) -> Ref { words(&shown(o)) }
    - "isEqual:"(o, x: Ref) -> bool { CFEqual(o, x) != 0 }
    - "hash"(o) -> usize { CFHash(o) }
    - "copyWithZone:"(o, _z: usize) -> Ref { objc_retain(o) }
}

// Gli indirizzi.
unsafe fn url(o: Ref) -> String { whole(o) }
/// Lo stesso indirizzo con un altro percorso.
unsafe fn with_path(o: Ref, f: impl FnOnce(&str) -> String) -> Ref { let u = url(o); let (s, h, p, q, r) = pieces(&u); let mut n = String::new(); if let Some(s) = s { n += s; n.push(':'); } if let Some(h) = h { n += "//"; n += h; } n += &f(p); if let Some(q) = q { n.push('?'); n += q; } if let Some(r) = r { n.push('#'); n += r; } auto(made(Url(n, 0, 0))) }
unsafe fn piece(o: Ref, f: impl for<'a> FnOnce((Option<&'a str>, Option<&'a str>, &'a str, Option<&'a str>, Option<&'a str>)) -> Option<&'a str>) -> Ref { let u = url(o); f(pieces(&u)).map_or(0, |t| words(t)) }
class! { NSURL: NSObject;
    + "allocWithZone:"(c, _z: usize) -> Ref { born(c) }
    + "URLWithString:"(c, t: Ref) -> Ref { auto(send!(born(c), "initWithString:relativeToURL:", t, 0usize)) }
    + "URLWithString:relativeToURL:"(c, t: Ref, b: Ref) -> Ref { auto(send!(born(c), "initWithString:relativeToURL:", t, b)) }
    + "fileURLWithPath:"(_c, p: Ref) -> Ref { let t = string(p); auto(file_url(t.as_bytes(), t.ends_with('/') || folder::is_folder(&t))) }
    + "fileURLWithPath:isDirectory:"(_c, p: Ref, d: bool) -> Ref { auto(file_url(string(p).as_bytes(), d)) }
    + "fileURLWithPathComponents:"(_c, l: Ref) -> Ref { let p = send!(&raw const NSString as Ref, "pathWithComponents:", l); auto(file_url(string(p).as_bytes(), false)) }
    + "fileURLWithFileSystemRepresentation:isDirectory:relativeToURL:"(_c, p: *const u8, d: bool, _b: Ref) -> Ref { auto(file_url(bytes(p), d)) }
    - "initWithString:"(o, t: Ref) -> Ref { send!(o, "initWithString:relativeToURL:", t, 0usize) }
    - "initWithString:relativeToURL:"(o, t: Ref, b: Ref) -> Ref { let t = string(t); if t.contains([' ', '<', '>', '"']) { return instead(o, 0); } fill(o, Url(t, held(b), 0)) }
    - "initFileURLWithPath:"(o, p: Ref) -> Ref { let t = string(p); instead(o, file_url(t.as_bytes(), t.ends_with('/') || folder::is_folder(&t))) }
    - "initFileURLWithPath:isDirectory:"(o, p: Ref, d: bool) -> Ref { instead(o, file_url(string(p).as_bytes(), d)) }
    - "absoluteString"(o) -> Ref { words(&url(o)) }
    - "relativeString"(o) -> Ref { CFURLGetString(o) }
    - "relativePath"(o) -> Ref { send!(o, "path") }
    - "absoluteURL"(o) -> Ref { auto(CFURLCopyAbsoluteURL(o)) }
    - "baseURL"(o) -> Ref { CFURLGetBaseURL(o) }
    - "standardizedURL"(o) -> Ref { with_path(o, |p| [&*tidy(p), if p.len() > 1 && p.ends_with('/') { "/" } else { "" }].concat()) }
    - "path"(o) -> Ref { words(&String::from_utf8_lossy(&path(o))) }
    - "fileSystemRepresentation"(o) -> *const u8 { send!(send!(o, "path"), "UTF8String" => *const u8) }
    - "getFileSystemRepresentation:maxLength:"(o, p: *mut u8, n: usize) -> bool { CFURLGetFileSystemRepresentation(o, 1, p, n as isize) != 0 }
    - "scheme"(o) -> Ref { piece(o, |p| p.0) }
    - "resourceSpecifier"(o) -> Ref { let u = url(o); words(u.split_once(':').map_or(&u, |p| p.1)) }
    - "host"(o) -> Ref { auto(CFURLCopyHostName(o)) }
    - "port"(o) -> Ref { match CFURLGetPortNumber(o) { -1 => 0, n => number(n as i64) } }
    - "user"(o) -> Ref { piece(o, |p| p.1?.rsplit_once('@')?.0.split(':').next()) }
    - "password"(o) -> Ref { piece(o, |p| Some(p.1?.rsplit_once('@')?.0.split_once(':')?.1)) }
    - "query"(o) -> Ref { piece(o, |p| p.3) }
    - "fragment"(o) -> Ref { piece(o, |p| p.4) }
    - "isFileURL"(o) -> bool { url(o).starts_with("file:") }
    - "isFileReferenceURL"(_o) -> bool { false }
    - "filePathURL"(o) -> Ref { o }
    - "fileReferenceURL"(o) -> Ref { o }
    - "hasDirectoryPath"(o) -> bool { CFURLHasDirectoryPath(o) != 0 }
    - "lastPathComponent"(o) -> Ref { let p = String::from_utf8_lossy(&path(o)).into_owned(); words(last(&p)) }
    - "pathExtension"(o) -> Ref { send!(send!(o, "path"), "pathExtension") }
    - "pathComponents"(o) -> Ref { send!(send!(o, "path"), "pathComponents") }
    - "URLByAppendingPathComponent:"(o, x: Ref) -> Ref { let x = string(x); let r = with_path(o, |p| join(p, &escape(x.as_bytes(), PATH))); if x.ends_with('/') || url(o).starts_with("file:") && folder::is_folder(&String::from_utf8_lossy(&path(r))) { with_path(r, |p| [p, "/"].concat()) } else { r } }
    - "URLByAppendingPathComponent:isDirectory:"(o, x: Ref, d: bool) -> Ref { let x = string(x); with_path(o, |p| [&*join(p, &escape(x.as_bytes(), PATH)), if d { "/" } else { "" }].concat()) }
    - "URLByDeletingLastPathComponent"(o) -> Ref { with_path(o, |p| [above(p).trim_end_matches('/'), "/"].concat()) }
    - "URLByAppendingPathExtension:"(o, x: Ref) -> Ref { let x = string(x); with_path(o, |p| [p.trim_end_matches('/'), ".", &x, if p.ends_with('/') { "/" } else { "" }].concat()) }
    - "URLByDeletingPathExtension"(o) -> Ref { with_path(o, |p| { let t = p.trim_end_matches('/'); let e = cut_ext(last(t)).1; if e.is_empty() { p.into() } else { [&t[..t.len() - e.len() - 1], if p.ends_with('/') { "/" } else { "" }].concat() } }) }
    - "URLByStandardizingPath"(o) -> Ref { send!(o, "standardizedURL") }
    - "URLByResolvingSymlinksInPath"(o) -> Ref { let p = folder::real(&String::from_utf8_lossy(&path(o))); auto(file_url(p.as_bytes(), CFURLHasDirectoryPath(o) != 0)) }
    - "checkResourceIsReachableAndReturnError:"(o, err: *mut Ref) -> bool { let p = String::from_utf8_lossy(&path(o)).into_owned(); if folder::stat(&p, true).is_some() { return true; } folder::oops(err, 260, &p); false }
    - "startAccessingSecurityScopedResource"(_o) -> bool { true }
    - "stopAccessingSecurityScopedResource"(_o) {}
    - "description"(o) -> Ref { words(&url(o)) }
    - "isEqual:"(o, x: Ref) -> bool { CFEqual(o, x) != 0 }
    - "hash"(o) -> usize { CFHash(o) }
    - "copyWithZone:"(o, _z: usize) -> Ref { objc_retain(o) }
}

// Gli errori.
names! { NSLocalizedDescriptionKey "NSLocalizedDescription"; NSLocalizedFailureReasonErrorKey "NSLocalizedFailureReason"; NSLocalizedRecoverySuggestionErrorKey "NSLocalizedRecoverySuggestion"; NSUnderlyingErrorKey "NSUnderlyingError"; NSFilePathErrorKey "NSFilePath"; NSURLErrorKey "NSURL"; NSCocoaErrorDomain "NSCocoaErrorDomain"; NSPOSIXErrorDomain "NSPOSIXErrorDomain"; NSOSStatusErrorDomain "NSOSStatusErrorDomain"; NSMachErrorDomain "NSMachErrorDomain"; NSURLErrorDomain "NSURLErrorDomain"; NSUnderlyingErrorsKey "NSMultipleUnderlyingErrorsKey"; }
unsafe fn info(o: Ref, k: &'static Fixed) -> Ref { match body(o) { Error(_, _, i) if *i != 0 => CFDictionaryGetValue(*i, k as *const _ as Ref), _ => 0 } }
class! { NSError: NSObject;
    + "allocWithZone:"(c, _z: usize) -> Ref { born(c) }
    + "errorWithDomain:code:userInfo:"(c, d: Ref, n: isize, i: Ref) -> Ref { auto(send!(born(c), "initWithDomain:code:userInfo:", d, n, i)) }
    - "initWithDomain:code:userInfo:"(o, d: Ref, n: isize, i: Ref) -> Ref { fill(o, Error(send!(d, "copy"), n as i64, if i == 0 { 0 } else { send!(i, "copy") })) }
    - "domain"(o) -> Ref { CFErrorGetDomain(o) }
    - "code"(o) -> isize { CFErrorGetCode(o) }
    - "userInfo"(o) -> Ref { match body(o) { Error(_, _, i) if *i != 0 => *i, _ => auto(empty_map()) } }
    - "localizedDescription"(o) -> Ref {
        let t = info(o, NSLocalizedDescriptionKey);
        if t != 0 { return t; }
        let (d, n) = (string(CFErrorGetDomain(o)), CFErrorGetCode(o));
        words(&if d == "NSPOSIXErrorDomain" { alloc::format!("The operation couldn\u{2019}t be completed. {}", text(string::strerror(n as i32))) } else { alloc::format!("The operation couldn\u{2019}t be completed. ({d} error {n}.)") })
    }
    - "localizedFailureReason"(o) -> Ref { info(o, NSLocalizedFailureReasonErrorKey) }
    - "localizedRecoverySuggestion"(o) -> Ref { info(o, NSLocalizedRecoverySuggestionErrorKey) }
    - "localizedRecoveryOptions"(_o) -> Ref { 0 }
    - "description"(o) -> Ref { words(&alloc::format!("{} \"{}\"", shown(o), string(send!(o, "localizedDescription")))) }
    - "isEqual:"(o, x: Ref) -> bool { CFEqual(o, x) != 0 }
    - "copyWithZone:"(o, _z: usize) -> Ref { objc_retain(o) }
}
pub unsafe fn two(b: usize, a: Ref, c: *mut bool) { core::mem::transmute::<usize, extern "C" fn(usize, Ref, *mut bool)>(arm::to((*(b as *const block::Block)).run))(b, a, c) }
