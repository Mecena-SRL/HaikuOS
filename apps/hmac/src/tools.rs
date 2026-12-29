//! Attrezzi di Foundation e AppKit che servono a leggere e ricordare: testi a pezzi (`NSScanner`), XML (`NSXMLParser`), elenchi di colori
//! (`NSColorList`), documenti recenti (`NSDocumentController`), animazioni (`NSAnimationContext`: qui si arriva subito alla fine).
use crate::cf::{chars, names, string};
use crate::coll::{empty_map, field, keep, listing, things, write};
use crate::folder::only;
use crate::found::{auto, words, Rect};
use crate::objc::*;
use crate::view::{responds, NSView, NSWindow};
use crate::*;
use alloc::string::String;
use alloc::vec::Vec;

// Campi: 1 il testo, 2 dove si è arrivati, 3 che cosa si salta, 4 se conta il maiuscolo.
unsafe extern "C" fn gone13(o: Ref) { objc_release(field(o, 1)); objc_release(field(o, 3)) }
unsafe fn is_in(set: Ref, c: u16) -> bool { set != 0 && send!(set, "characterIsMember:", c => bool) }
/// Il testo e il punto da cui leggere, dopo quello che si salta.
unsafe fn ready_at(o: Ref) -> (Vec<u16>, usize) { let v = chars(field(o, 1)); let mut i = field(o, 2).min(v.len()); while i < v.len() && is_in(field(o, 3), v[i]) { i += 1; } (v, i) }
unsafe fn give(o: Ref, v: &[u16], from: usize, to: usize, out: *mut Ref) -> bool { if to == from { return false; } write(o, 2, to); if !out.is_null() { *out = auto(cf::made(cf::Body::Text(v[from..to].to_vec(), Vec::new()))); } true }
/// Un numero intero: segno, cifre nella base.
unsafe fn whole(o: Ref, base: u32) -> Option<i128> {
    let (v, mut i) = ready_at(o);
    let minus = base == 10 && v.get(i) == Some(&45);
    if minus || (base == 10 && v.get(i) == Some(&43)) { i += 1; }
    if base == 16 && v.get(i) == Some(&48) && matches!(v.get(i + 1), Some(120 | 88)) { i += 2; }
    let (from, mut n) = (i, 0i128);
    while let Some(d) = v.get(i).and_then(|&c| char::from_u32(c as u32)?.to_digit(base)) { n = (n * base as i128 + d as i128).min(1 << 100); i += 1; }
    if i == from { return None; }
    write(o, 2, i);
    Some(if minus { -n } else { n })
}
unsafe fn real(o: Ref) -> Option<f64> {
    let (v, i) = ready_at(o);
    let t: String = v[i..].iter().take(64).map_while(|&c| char::from_u32(c as u32).filter(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E'))).collect();
    let n = (1..=t.len()).rev().find(|&n| t[..n].parse::<f64>().is_ok())?;
    write(o, 2, i + n);
    t[..n].parse().ok()
}
fn low(c: u16) -> u16 { if (65..91).contains(&c) { c + 32 } else { c } }
class! { NSScanner: NSObject, 4 dies gone13;
    + "scannerWithString:"(c, t: Ref) -> Ref { auto(send!(send!(c, "alloc"), "initWithString:", t)) } + "localizedScannerWithString:"(c, t: Ref) -> Ref { send!(c, "scannerWithString:", t) }
    - "initWithString:"(o, t: Ref) -> Ref { write(o, 1, send!(t, "copy")); keep(o, 3, send!(&raw const found::NSCharacterSet as Ref, "whitespaceAndNewlineCharacterSet")); o } - "string"(o) -> Ref { field(o, 1) } - "scanLocation"(o) -> usize { field(o, 2) } - "setScanLocation:"(o, n: usize) { write(o, 2, n) }
    - "charactersToBeSkipped"(o) -> Ref { field(o, 3) } - "setCharactersToBeSkipped:"(o, s: Ref) { keep(o, 3, s) } - "caseSensitive"(o) -> bool { field(o, 4) != 0 } - "setCaseSensitive:"(o, s: bool) { write(o, 4, s as usize) } - "setLocale:"(_o, _l: Ref) {} - "isAtEnd"(o) -> bool { let (v, i) = ready_at(o); i >= v.len() }
    - "scanInt:"(o, p: *mut i32) -> bool { whole(o, 10).map(|n| if !p.is_null() { *p = n.clamp(i32::MIN as i128, i32::MAX as i128) as i32; }).is_some() } - "scanInteger:"(o, p: *mut i64) -> bool { whole(o, 10).map(|n| if !p.is_null() { *p = n.clamp(i64::MIN as i128, i64::MAX as i128) as i64; }).is_some() } - "scanLongLong:"(o, p: *mut i64) -> bool { send!(o, "scanInteger:", p => bool) }
    - "scanUnsignedLongLong:"(o, p: *mut u64) -> bool { whole(o, 10).map(|n| if !p.is_null() { *p = n.clamp(0, u64::MAX as i128) as u64; }).is_some() } - "scanHexInt:"(o, p: *mut u32) -> bool { whole(o, 16).map(|n| if !p.is_null() { *p = n.min(u32::MAX as i128) as u32; }).is_some() } - "scanHexLongLong:"(o, p: *mut u64) -> bool { whole(o, 16).map(|n| if !p.is_null() { *p = n.min(u64::MAX as i128) as u64; }).is_some() }
    - "scanDouble:"(o, p: *mut f64) -> bool { real(o).map(|n| if !p.is_null() { *p = n; }).is_some() } - "scanFloat:"(o, p: *mut f32) -> bool { real(o).map(|n| if !p.is_null() { *p = n as f32; }).is_some() }
    - "scanString:intoString:"(o, t: Ref, out: *mut Ref) -> bool { let ((v, i), w) = (ready_at(o), chars(t)); let exact = field(o, 4) != 0; if w.is_empty() || i + w.len() > v.len() || !v[i..i + w.len()].iter().zip(&w).all(|(a, b)| a == b || (!exact && low(*a) == low(*b))) { return false; } give(o, &v, i, i + w.len(), out) }
    - "scanUpToString:intoString:"(o, t: Ref, out: *mut Ref) -> bool { let ((v, i), w) = (ready_at(o), chars(t)); let exact = field(o, 4) != 0; let n = (i..v.len()).find(|&k| k + w.len() <= v.len() && v[k..k + w.len()].iter().zip(&w).all(|(a, b)| a == b || (!exact && low(*a) == low(*b)))).unwrap_or(v.len()); give(o, &v, i, n, out) }
    - "scanCharactersFromSet:intoString:"(o, s: Ref, out: *mut Ref) -> bool { let (v, i) = ready_at(o); let mut n = i; while n < v.len() && is_in(s, v[n]) { n += 1; } give(o, &v, i, n, out) } - "scanUpToCharactersFromSet:intoString:"(o, s: Ref, out: *mut Ref) -> bool { let (v, i) = ready_at(o); let mut n = i; while n < v.len() && !is_in(s, v[n]) { n += 1; } give(o, &v, i, n, out) }
}

/// Chi legge un XML: il testo, chi ascolta, dove si è, l'errore, se deve smettere, se separa i nomi dagli spazi dei nomi.
#[derive(Default)]
struct Reading { data: Vec<u8>, del: Ref, at: usize, bad: Ref, stop: bool, spaces: bool }
unsafe fn reading<'a>(o: Ref) -> &'a mut Reading { state::<Reading>(o, 1) }
unsafe extern "C" fn gone_reading(o: Ref) { objc_release(reading(o).bad); lose::<Reading>(o, 1) }
/// UTF-16 e Latin-1 diventano UTF-8.
fn utf8(b: &[u8]) -> Vec<u8> {
    if b.len() > 1 && (b[..2] == [0xFF, 0xFE] || b[..2] == [0xFE, 0xFF]) { let big = b[0] == 0xFE; return char::decode_utf16(b[2..].chunks_exact(2).map(|c| if big { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) })).map(|c| c.unwrap_or('\u{FFFD}')).collect::<String>().into_bytes(); }
    let b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b);
    if core::str::from_utf8(b).is_ok() { b.to_vec() } else { b.iter().map(|&c| c as char).collect::<String>().into_bytes() }
}
unsafe fn halt(o: Ref, code: i64) -> bool {
    let r = reading(o);
    if r.bad == 0 { r.bad = send!(send!(&raw const found::NSError as Ref, "alloc"), "initWithDomain:code:userInfo:", words("NSXMLParserErrorDomain"), code, 0usize); }
    if responds(r.del, sel!("parser:parseErrorOccurred:")) { send!(r.del, "parser:parseErrorOccurred:", o, r.bad => ()); }
    false
}
unsafe fn told(o: Ref, t: &str) { let d = reading(o).del; if !t.is_empty() && responds(d, sel!("parser:foundCharacters:")) { send!(d, "parser:foundCharacters:", o, words(t) => ()); } }
unsafe fn read_all(o: Ref) -> bool {
    let data = core::mem::take(&mut reading(o).data);
    let Ok(s) = core::str::from_utf8(&data) else { return halt(o, 4) };
    let d = reading(o).del;
    if responds(d, sel!("parserDidStartDocument:")) { send!(d, "parserDidStartDocument:", o => ()); }
    let (mut open, mut i): (Vec<&str>, usize) = (Vec::new(), 0);
    let (mut seen, mut was) = (false, 0);
    while i < s.len() {
        reading(o).at += s[was..i].bytes().filter(|c| *c == b'\n').count();
        was = i;
        if reading(o).stop { return halt(o, 512); }
        let r = &s[i..];
        let until = |a: usize, e: &str| r[a..].find(e).map(|n| (&r[a..a + n], a + n + e.len()));
        if !r.starts_with('<') {
            let n = r.find('<').unwrap_or(r.len());
            if !open.is_empty() { told(o, &plist::plain(&r[..n])); } else if !r[..n].trim().is_empty() { return halt(o, 5); }
            i += n;
        } else if r.starts_with("<?") {
            let Some((t, n)) = until(2, "?>") else { return halt(o, 5) };
            let (name, more) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
            if name != "xml" && responds(d, sel!("parser:foundProcessingInstructionWithTarget:data:")) { send!(d, "parser:foundProcessingInstructionWithTarget:data:", o, words(name), words(more) => ()); }
            i += n;
        } else if r.starts_with("<!--") {
            let Some((t, n)) = until(4, "-->") else { return halt(o, 5) };
            if responds(d, sel!("parser:foundComment:")) { send!(d, "parser:foundComment:", o, words(t) => ()); }
            i += n;
        } else if r.starts_with("<![CDATA[") {
            let Some((t, n)) = until(9, "]]>") else { return halt(o, 5) };
            if responds(d, sel!("parser:foundCDATA:")) { send!(d, "parser:foundCDATA:", o, auto(cf::made(cf::Body::Data(t.as_bytes().to_vec()))) => ()); } else { told(o, t); }
            i += n;
        } else if r.starts_with("<!") {
            // La dichiarazione del tipo, con le sue parti fra parentesi quadre.
            let (mut deep, mut n) = (0, None);
            for (k, c) in r.char_indices() { match c { '[' => deep += 1, ']' => deep -= 1, '>' if deep == 0 => { n = Some(k + 1); break; } _ => {} } }
            let Some(n) = n else { return halt(o, 5) };
            i += n;
        } else if r.starts_with("</") {
            let Some((t, n)) = until(2, ">") else { return halt(o, 5) };
            let t = t.trim_end();
            if open.pop() != Some(t) { return halt(o, 76); }
            end(o, t);
            i += n;
        } else {
            // Un segno di maggiore può stare dentro le virgolette.
            let (mut q, mut n) = (None, None);
            for (k, c) in r.char_indices() { match (q, c) { (None, '"' | '\'') => q = Some(c), (Some(a), b) if a == b => q = None, (None, '>') => { n = Some(k); break; } _ => {} } }
            let Some(n) = n else { return halt(o, 5) };
            let (t, alone) = match r[1..n].strip_suffix('/') { Some(t) => (t, true), None => (&r[1..n], false) };
            let name = t.split(char::is_whitespace).next().unwrap_or("");
            if name.is_empty() || (open.is_empty() && seen) { return halt(o, 5); }
            seen = true;
            let (m, mut a) = (auto(empty_map()), t[name.len()..].trim_start());
            while let Some((k, v)) = a.split_once('=') {
                let v = v.trim_start();
                let Some(e) = v.chars().next().filter(|c| matches!(c, '"' | '\'')).and_then(|c| v[1..].find(c)) else { return halt(o, 39) };
                send!(m, "setObject:forKey:", words(&plist::plain(&v[1..1 + e])), words(k.trim()) => ());
                a = v[e + 2..].trim_start();
            }
            if !a.is_empty() { return halt(o, 41); }
            if responds(d, sel!("parser:didStartElement:namespaceURI:qualifiedName:attributes:")) { send!(d, "parser:didStartElement:namespaceURI:qualifiedName:attributes:", o, words(short(o, name)), 0usize, words(name), m => ()); }
            if alone { end(o, name); } else { open.push(name); }
            i += n + 1;
        }
    }
    if !open.is_empty() || !seen { return halt(o, if seen { 77 } else { 4 }); }
    if responds(d, sel!("parserDidEndDocument:")) { send!(d, "parserDidEndDocument:", o => ()); }
    !reading(o).stop
}
unsafe fn short(o: Ref, n: &str) -> &str { if reading(o).spaces { n.rsplit(':').next().unwrap_or(n) } else { n } }
unsafe fn end(o: Ref, n: &str) { let d = reading(o).del; if responds(d, sel!("parser:didEndElement:namespaceURI:qualifiedName:")) { send!(d, "parser:didEndElement:namespaceURI:qualifiedName:", o, words(short(o, n)), 0usize, words(n) => ()); } }
class! { NSXMLParser: NSObject, 1 dies gone_reading;
    - "initWithData:"(o, d: Ref) -> Ref { reading(o).data = utf8(cf::data(d)); o } - "initWithContentsOfURL:"(o, u: Ref) -> Ref { let p = if u == 0 { 0 } else { send!(u, "path") }; match if p == 0 { Err(2) } else { folder::slurp(&string(p)).map_err(|_| 2) } { Ok(b) => { reading(o).data = utf8(&b); o } Err::<_, i32>(_) => { objc_release(o); 0 } } }
    - "delegate"(o) -> Ref { reading(o).del } - "setDelegate:"(o, d: Ref) { reading(o).del = d } - "parse"(o) -> bool { read_all(o) } - "abortParsing"(o) { reading(o).stop = true } - "parserError"(o) -> Ref { reading(o).bad } - "lineNumber"(o) -> isize { reading(o).at as isize + 1 } - "columnNumber"(_o) -> isize { 1 }
    - "shouldProcessNamespaces"(o) -> bool { reading(o).spaces } - "setShouldProcessNamespaces:"(o, s: bool) { reading(o).spaces = s } - "setShouldReportNamespacePrefixes:"(_o, _s: bool) {} - "setShouldResolveExternalEntities:"(_o, _s: bool) {} - "setExternalEntityResolvingPolicy:"(_o, _s: usize) {}
}

// Campi: 1 il nome, 2 i nomi dei colori, 3 i colori.
unsafe extern "C" fn gone123(o: Ref) { for i in 1..4 { objc_release(field(o, i)); } }
unsafe fn place_of(o: Ref, k: Ref) -> Option<usize> { things(field(o, 2)).into_iter().position(|x| send!(x, "isEqualToString:", k => bool)) }
class! { NSColorList: NSObject, 3 dies gone123;
    + "availableColorLists"(_c) -> Ref { listing([]) } + "colorListNamed:"(_c, _n: Ref) -> Ref { 0 }
    - "initWithName:"(o, n: Ref) -> Ref { write(o, 1, send!(n, "copy")); for i in 2..4 { write(o, i, send!(&raw const coll::NSMutableArray as Ref, "new")); } o }
    - "initWithName:fromFile:"(o, n: Ref, f: Ref) -> Ref {
        send!(o, "initWithName:", n);
        let Some(b) = (f != 0).then(|| folder::slurp(&string(f)).ok()).flatten() else { return o };
        let r = send!(send!(&raw const nib::NSKeyedUnarchiver as Ref, "alloc"), "initForReadingWithData:", auto(cf::made(cf::Body::Data(b))));
        if r == 0 { objc_release(o); return 0; }
        for (i, k) in [(2, "NSKeys"), (3, "NSColors")] { let l = send!(r, "decodeObjectForKey:", words(k)); if l != 0 { send!(field(o, i), "setArray:", l => ()); } }
        objc_release(r);
        o
    }
    - "name"(o) -> Ref { field(o, 1) } - "allKeys"(o) -> Ref { auto(send!(field(o, 2), "copy")) } - "isEditable"(_o) -> bool { true } - "colorWithKey:"(o, k: Ref) -> Ref { place_of(o, k).map_or(0, |i| things(field(o, 3)).get(i).copied().unwrap_or(0)) }
    - "setColor:forKey:"(o, c: Ref, k: Ref) { match place_of(o, k) { Some(i) => send!(field(o, 3), "replaceObjectAtIndex:withObject:", i, c => ()), None => { send!(field(o, 2), "addObject:", k => ()); send!(field(o, 3), "addObject:", c => ()) } } } - "insertColor:key:atIndex:"(o, c: Ref, k: Ref, i: usize) { send!(field(o, 2), "insertObject:atIndex:", k, i => ()); send!(field(o, 3), "insertObject:atIndex:", c, i => ()) }
    - "removeColorWithKey:"(o, k: Ref) { if let Some(i) = place_of(o, k) { for f in 2..4 { send!(field(o, f), "removeObjectAtIndex:", i => ()); } } } - "writeToFile:"(_o, _f: Ref) -> bool { false } - "writeToURL:error:"(_o, _u: Ref, _e: *mut Ref) -> bool { false } - "removeFile"(_o) {}
}

const RECENT: &str = "NSRecentDocuments";
unsafe fn prefs() -> Ref { send!(&raw const folder::NSUserDefaults as Ref, "standardUserDefaults") }
unsafe fn recent() -> Vec<Ref> { let l = send!(prefs(), "arrayForKey:", words(RECENT)); if l == 0 { Vec::new() } else { things(l) } }
class! { NSDocumentController: NSObject, 1;
    + "sharedDocumentController"(_c) -> Ref { static mut D: Ref = 0; only(&raw mut D, &NSDocumentController) }
    - "recentDocumentURLs"(_o) -> Ref { listing(recent().into_iter().filter(|p| file::canon(&string(*p)).is_some()).map(|p| send!(&raw const found::NSURL as Ref, "fileURLWithPath:", p))) } - "maximumRecentDocumentCount"(_o) -> usize { 10 }
    - "noteNewRecentDocumentURL:"(_o, u: Ref) { let p = if u == 0 { 0 } else { send!(u, "path") }; if p != 0 { let old = recent().into_iter().filter(|x| !send!(*x, "isEqualToString:", p => bool)); let l = listing(core::iter::once(p).chain(old).take(10)); send!(prefs(), "setObject:forKey:", l, words(RECENT) => ()); } } - "clearRecentDocuments:"(_o, _s: Ref) { send!(prefs(), "removeObjectForKey:", words(RECENT) => ()) }
    - "documents"(_o) -> Ref { listing([]) } - "currentDocument"(_o) -> Ref { 0 } - "documentForWindow:"(_o, _w: Ref) -> Ref { 0 } - "documentForURL:"(_o, _u: Ref) -> Ref { 0 } - "hasEditedDocuments"(_o) -> bool { false }
}

// Campi: 1 quanto dura, 2 che cosa fare alla fine.
class! { NSAnimationContext: NSObject, 2;
    + "currentContext"(_c) -> Ref { static mut C: Ref = 0; only(&raw mut C, &NSAnimationContext) } + "beginGrouping"(_c) {} + "endGrouping"(c) { let o = send!(c, "currentContext"); let b = core::mem::take(&mut *((o + 16) as *mut usize)); if b != 0 { done(b) } }
    + "runAnimationGroup:completionHandler:"(c, b: usize, end: usize) { let o = send!(c, "currentContext"); core::mem::transmute::<usize, extern "C" fn(usize, Ref)>(arm::to((*(b as *const block::Block)).run))(b, o); if end != 0 { done(block::_Block_copy(end as *mut _) as usize) } } + "runAnimationGroup:"(c, b: usize) { send!(c, "runAnimationGroup:completionHandler:", b, 0usize => ()) }
    - "duration"(o) -> f64 { f64::from_bits(field(o, 1) as u64) } - "setDuration:"(o, d: f64) { write(o, 1, d.to_bits() as usize) } - "completionHandler"(o) -> usize { field(o, 2) } - "setCompletionHandler:"(o, b: usize) { let old = field(o, 2); write(o, 2, if b == 0 { 0 } else { block::_Block_copy(b as *mut _) as usize }); if old != 0 { block::_Block_release(old as *mut _); } } - "allowsImplicitAnimation"(_o) -> bool { false } - "setAllowsImplicitAnimation:"(_o, _a: bool) {} - "timingFunction"(_o) -> Ref { 0 } - "setTimingFunction:"(_o, _f: Ref) {}
}
/// Quello che va fatto a animazione finita parte appena il programma torna ad aspettare.
unsafe fn done(b: usize) { gcd::dispatch_async(gcd::main_queue(), b); block::_Block_release(b as *mut _); }
more! { NSView; - "animator"(o) -> Ref { o } - "animations"(_o) -> Ref { listing([]) } - "setAnimations:"(_o, _d: Ref) {} - "animationForKey:"(_o, _k: Ref) -> Ref { 0 } }
more! { NSWindow; - "animator"(o) -> Ref { o } }

// Le animazioni a sé, per finestre e viste: anche queste arrivano subito alla fine, ma il programma lo viene a sapere al giro dopo, come sul Mac.
// Campi: 1 chi la segue, 2 quelle che partono dopo, 3 va adesso, 4 quanto dura, 5 se chi la avvia aspetta, 6 che cosa cambia.
unsafe extern "C" fn gone_show(o: Ref) { objc_release(field(o, 2)); objc_release(field(o, 6)) }
names! { NSViewAnimationTargetKey "NSViewAnimationTargetKey"; NSViewAnimationStartFrameKey "NSViewAnimationStartFrameKey"; NSViewAnimationEndFrameKey "NSViewAnimationEndFrameKey"; NSViewAnimationEffectKey "NSViewAnimationEffectKey"; NSViewAnimationFadeInEffect "NSViewAnimationFadeInEffect"; NSViewAnimationFadeOutEffect "NSViewAnimationFadeOutEffect"; }
class! { NSAnimation: NSObject, 6 dies gone_show;
    - "initWithDuration:animationCurve:"(o, d: f64, _c: usize) -> Ref { send!(o, "setDuration:", d => ()); o }
    - "duration"(o) -> f64 { f64::from_bits(field(o, 4) as u64) } - "setDuration:"(o, d: f64) { write(o, 4, d.to_bits() as usize) }
    - "animationBlockingMode"(o) -> usize { field(o, 5) } - "setAnimationBlockingMode:"(o, m: usize) { write(o, 5, m) }
    - "frameRate"(_o) -> f32 { 30.0 } - "setFrameRate:"(_o, _r: f32) {} - "setAnimationCurve:"(_o, _c: usize) {} - "setProgressMarks:"(_o, _m: Ref) {} - "addProgressMark:"(_o, _p: f32) {}
    - "delegate"(o) -> Ref { field(o, 1) } - "setDelegate:"(o, d: Ref) { write(o, 1, d) } - "isAnimating"(o) -> bool { field(o, 3) != 0 }
    - "currentProgress"(o) -> f32 { (field(o, 3) == 0) as u8 as f32 } - "currentValue"(o) -> f32 { send!(o, "currentProgress" => f32) } - "setCurrentProgress:"(_o, _p: f32) {}
    - "startWhenAnimation:reachesProgress:"(o, a: Ref, _p: f32) { if a == 0 { return; } if field(a, 2) == 0 { write(a, 2, send!(&raw const crate::coll::NSMutableArray as Ref, "new")); } send!(field(a, 2), "addObject:", o => ()) }
    - "stopWhenAnimation:reachesProgress:"(_o, _a: Ref, _p: f32) {} - "clearStartAnimation"(_o) {} - "clearStopAnimation"(_o) {}
    - "startAnimation"(o) {
        let d = field(o, 1);
        if field(o, 3) != 0 || responds(d, sel!("animationShouldStart:")) && !send!(d, "animationShouldStart:", o => bool) { return; }
        write(o, 3, 1);
        if field(o, 5) == 0 { send!(o, "_ends" => ()) } else { send!(o, "performSelector:withObject:afterDelay:", sel!("_ends"), 0usize, 0.0f64 => ()) }
    }
    - "stopAnimation"(o) { let d = field(o, 1); if field(o, 3) != 0 { write(o, 3, 0); if responds(d, sel!("animationDidStop:")) { send!(d, "animationDidStop:", o => ()) } } }
    - "_ends"(o) {
        if field(o, 3) == 0 { return; }
        objc_retain(o);
        send!(o, "setCurrentProgress:", 1.0f32 => ());
        write(o, 3, 0);
        let (d, next) = (field(o, 1), field(o, 2));
        write(o, 2, 0);
        if responds(d, sel!("animationDidEnd:")) { send!(d, "animationDidEnd:", o => ()); }
        if next != 0 { for a in things(next) { send!(a, "startAnimation" => ()); } objc_release(next); }
        objc_release(o);
    }
}
class! { NSViewAnimation: NSAnimation, 0;
    - "initWithViewAnimations:"(o, v: Ref) -> Ref { write(o, 6, send!(v, "copy")); send!(o, "setDuration:", 0.5f64 => ()); o }
    - "viewAnimations"(o) -> Ref { field(o, 6) } - "setViewAnimations:"(o, v: Ref) { let v = send!(v, "copy"); objc_release(field(o, 6)); write(o, 6, v) }
    - "setCurrentProgress:"(o, _p: f32) {
        for k in if field(o, 6) == 0 { Vec::new() } else { things(field(o, 6)) } {
            let get = |n: &str| send!(k, "objectForKey:", words(n));
            let (t, r, fade) = (get("NSViewAnimationTargetKey"), get("NSViewAnimationEndFrameKey"), get("NSViewAnimationEffectKey"));
            let window = is_kind(t, &NSWindow.class);
            if r != 0 { let r = ask!(r, "rectValue" => Rect); if window { send!(t, "setFrame:display:", r, true => ()) } else { send!(t, "setFrame:", r => ()) } }
            if fade == 0 { continue; }
            let show = string(fade).ends_with("InEffect");
            if !window { send!(t, "setHidden:", !show => ()); } else if show { send!(t, "setAlphaValue:", 1.0f64 => ()); send!(t, "orderFront:", 0usize => ()); } else { send!(t, "orderOut:", 0usize => ()); }
        }
    }
}
