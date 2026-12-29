//! CoreFoundation: testi, numeri, elenchi, dizionari, date e indirizzi che si passano fra programmi e librerie di Apple. Dalla
//! documentazione pubblica. Un oggetto è un puntatore; i testi scritti dentro al programma (`CFSTR`) li fa il compilatore, con una forma sua.
use crate::*;
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicUsize, Ordering::*};
use crate::objc::{is_kind, Class, Front};
use Body::*;

type Ref = usize;
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Range { pub at: isize, pub n: isize }
/// Come si tengono le cose di un elenco: `retain`, `release`, `equal`, `hash`. Zero: sono solo numeri.
#[derive(Clone, Copy, Default)]
pub struct Keep { retain: usize, release: usize, equal: usize, hash: usize }
pub struct Map { pub all: BTreeMap<(usize, usize), (Ref, Ref)>, next: usize, key: Keep, value: Keep }
pub enum Body {
    Null, Bool(bool), Int(i64, i32), Real(f64, i32), Text(Vec<u16>, Vec<u8>), Data(Vec<u8>), List(Vec<Ref>, Keep), Dict(Map), Set(Map), Date(f64), Url(String, Ref, Ref), Uuid([u8; 16]),
    Error(Ref, i64, Ref), Locale(String), Zone(String), Alloc([usize; 9]), Sec(sec::Thing), Run(Box<runloop::Item>),
}
/// Un oggetto di Objective-C (`objc.rs`) con dentro una delle cose qui sopra: chi lo tiene in mano punta alla classe.
#[repr(C)]
pub struct Obj { front: Front, class: *const Class, body: Body }
/// Un testo scritto nel programma: classe, forma, lettere, quante.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Fixed { pub class: *const usize, pub form: usize, pub at: *const u8, pub n: usize }
// SAFETY: fissi, mai scritti.
unsafe impl Sync for Fixed {}
pub const CLASS: *const usize = &raw const found::NSConstantString as *const usize;
export!("__CFConstantStringClassReference" => CLASS);

const fn front(refs: usize) -> Front { Front { refs: AtomicUsize::new(refs), info: AtomicUsize::new(objc::BODY) } }
pub fn made(body: Body) -> Ref {
    let class = match body { Null => &found::NSNull, Bool(_) => &found::__NSCFBoolean, Int(..) | Real(..) => &found::NSNumber, Text(..) => &found::NSMutableString, Data(_) => &found::NSMutableData, List(..) => &found::NSMutableArray, Dict(_) => &found::NSMutableDictionary,
        Set(_) => &found::NSMutableSet, Date(_) => &found::NSDate, Url(..) => &found::NSURL, Uuid(_) => &found::NSUUID, Error(..) => &found::NSError, Locale(_) => &found::NSLocale, Zone(_) => &found::NSTimeZone, Alloc(_) | Sec(_) => &objc::NSObject, Run(ref i) => runloop::class(i) };
    Box::into_raw(Box::new(Obj { front: front(1), class: &class.class, body })) as Ref + 16
}
/// Un oggetto della classe chiesta, ancora vuoto: lo riempie il suo `init`.
pub unsafe fn blank(class: Ref) -> Ref { Box::into_raw(Box::new(Obj { front: front(1), class: class as *const Class, body: Null })) as Ref + 16 }
pub unsafe fn fixed(r: Ref) -> bool { *(r as *const *const usize) == CLASS }
pub unsafe fn theirs(r: Ref) -> bool { !fixed(r) && (objc::bare(r) || !ours(r)) }
/// Ha dentro un `Body`?
pub unsafe fn ours(r: Ref) -> bool { objc::front(r).info.load(Relaxed) & objc::BODY != 0 }
pub unsafe fn body<'a>(r: Ref) -> &'a mut Body {
    static mut EMPTY: Body = Null;
    if r == 0 || fixed(r) || !ours(r) { return &mut *&raw mut EMPTY; }
    &mut (*((r - 16) as *mut Obj)).body
}
/// Un oggetto muore: lascia quello che teneva.
pub unsafe fn empty(r: Ref) {
    let b = body(r);
    match b {
        List(v, k) => for x in core::mem::take(v) { k.drop(x); },
        Dict(m) | Set(m) => m.clear(),
        Url(_, b, t) => { CFRelease(*b); CFRelease(*t); }
        Error(d, _, i) => { CFRelease(*d); CFRelease(*i); }
        Run(i) => runloop::empty(i),
        _ => {}
    }
    *b = Null;
}
/// Le lettere di un testo, in UTF-16.
pub unsafe fn chars(r: Ref) -> Vec<u16> {
    if r != 0 && fixed(r) {
        let f = &*(r as *const Fixed);
        return if f.form & 0x10 != 0 { core::slice::from_raw_parts(f.at as *const u16, f.n).to_vec() } else { core::slice::from_raw_parts(f.at, f.n).iter().map(|&c| c as u16).collect() };
    }
    match body(r) { Text(t, _) => t.clone(), Url(t, ..) | Locale(t) | Zone(t) => t.encode_utf16().collect(),
        // Una classe di testi scritta dal programma: le lettere le dà lei.
        _ if r != 0 && !ours(r) && is_kind(r, &found::NSString.class) => (0..send!(r, "length")).map(|i| send!(r, "characterAtIndex:", i => u16)).collect(), _ => Vec::new() }
}
pub unsafe fn string(r: Ref) -> String { String::from_utf16_lossy(&chars(r)) }
pub fn new(t: &str) -> Ref { made(Text(t.encode_utf16().collect(), Vec::new())) }
pub unsafe fn held(r: Ref) -> Ref { if r != 0 { CFRetain(r); } r }

/// Dove i testi hanno le lettere fuori dall'ASCII.
pub fn decode(b: &[u8], code: u32) -> Option<Vec<u16>> {
    let two = |f: fn([u8; 2]) -> u16| Some(b.chunks_exact(2).map(|c| f([c[0], c[1]])).collect::<Vec<_>>());
    match code {
        0x0800_0100 | 0x600 if code != 0x600 || b.is_ascii() => Some(core::str::from_utf8(b).ok()?.encode_utf16().collect()),
        0x100 => match b { [0xFE, 0xFF, r @ ..] => decode(r, 0x1000_0100), [0xFF, 0xFE, r @ ..] => decode(r, 0x1400_0100), _ => two(u16::from_le_bytes) },
        0x1400_0100 => two(u16::from_le_bytes),
        0x1000_0100 => two(u16::from_be_bytes),
        0x0C00_0100 | 0x1C00_0100 => { let mut o = Vec::new(); for c in b.chunks_exact(4) { o.extend_from_slice(char::from_u32(u32::from_le_bytes([c[0], c[1], c[2], c[3]]))?.encode_utf16(&mut [0; 2])); } Some(o) }
        0x201 | 0x500 | 0 if code == 0x201 || b.is_ascii() || code == 0x500 => Some(b.iter().map(|&c| c as u16).collect()),
        _ => None,
    }
}
/// `lost` al posto delle lettere che non ci stanno; zero: allora niente.
pub fn encode(t: &[u16], code: u32, lost: u8) -> Option<Vec<u8>> {
    let narrow = |top: u16| t.iter().map(|&c| if c <= top { Some(c as u8) } else { Some(lost).filter(|&l| l != 0) }).collect();
    match code {
        0x0800_0100 => Some(String::from_utf16_lossy(t).into_bytes()),
        0x100 | 0x1400_0100 => Some(t.iter().flat_map(|c| c.to_le_bytes()).collect()),
        0x1000_0100 => Some(t.iter().flat_map(|c| c.to_be_bytes()).collect()),
        0x0C00_0100 | 0x1C00_0100 => Some(String::from_utf16_lossy(t).chars().flat_map(|c| (c as u32).to_le_bytes()).collect()),
        0x201 | 0x500 => narrow(255),
        _ => narrow(127),
    }
}
/// Un pezzo di testo; fuori misura si accorcia.
pub fn part(t: &[u16], r: Range) -> &[u16] {
    let a = (r.at.max(0) as usize).min(t.len());
    &t[a..a + (r.n.max(0) as usize).min(t.len() - a)]
}

impl Keep {
    /// Dai puntatori del programma: `version, retain, release, copyDescription, equal, hash`.
    unsafe fn from(p: *const usize) -> Keep { if p.is_null() { Keep::default() } else { Keep { retain: *p.add(1), release: *p.add(2), equal: *p.add(4), hash: 0 } } }
    unsafe fn hashed(p: *const usize) -> Keep { if p.is_null() { Keep::default() } else { Keep { hash: *p.add(5), ..Keep::from(p) } } }
    unsafe fn take(&self, v: Ref) -> Ref { if self.retain == 0 { v } else { core::mem::transmute::<usize, extern "C" fn(usize, Ref) -> Ref>(arm::to(self.retain))(0, v) } }
    unsafe fn drop(&self, v: Ref) { if self.release != 0 { core::mem::transmute::<usize, extern "C" fn(usize, Ref)>(arm::to(self.release))(0, v) } }
    unsafe fn same(&self, a: Ref, b: Ref) -> bool { a == b || self.equal != 0 && core::mem::transmute::<usize, extern "C" fn(Ref, Ref) -> u8>(arm::to(self.equal))(a, b) != 0 }
    unsafe fn hash(&self, v: Ref) -> usize { if self.hash == 0 { v } else { core::mem::transmute::<usize, extern "C" fn(Ref) -> usize>(arm::to(self.hash))(v) } }
}
/// Quello che fanno `kCFTypeArrayCallBacks` e gli altri.
unsafe extern "C" fn keep(_a: usize, r: Ref) -> Ref { held(r) }
unsafe extern "C" fn copy(_a: usize, r: Ref) -> Ref { CFStringCreateCopy(0, r) }
unsafe extern "C" fn drop_it(_a: usize, r: Ref) { CFRelease(r) }
pub struct Calls(#[allow(dead_code)] [*const u8; 6]);
// SAFETY: fissi.
unsafe impl Sync for Calls {}
macro_rules! calls { ($($n:ident $k:ident;)*) => { $( pub static $n: Calls = Calls([core::ptr::null(), $k as *const u8, drop_it as *const u8, CFCopyDescription as *const u8, CFEqual as *const u8, CFHash as *const u8]); export!(stringify!($n) => &raw const $n); )* } }
calls! { kCFTypeArrayCallBacks keep; kCFTypeSetCallBacks keep; kCFTypeDictionaryKeyCallBacks keep; kCFTypeDictionaryValueCallBacks keep; kCFCopyStringDictionaryKeyCallBacks copy; kCFCopyStringSetCallBacks copy; }
pub fn usual() -> Keep { Keep { retain: keep as *const () as usize, release: drop_it as *const () as usize, equal: CFEqual as *const () as usize, hash: CFHash as *const () as usize } }

impl Map {
    pub unsafe fn new(key: Keep, value: Keep) -> Map { Map { all: BTreeMap::new(), next: 0, key, value } }
    unsafe fn at(&self, k: Ref) -> Option<(usize, usize)> { let h = self.key.hash(k); self.all.range((h, 0)..=(h, usize::MAX)).find(|e| self.key.same(e.1.0, k)).map(|e| *e.0) }
    pub unsafe fn get(&self, k: Ref) -> Option<Ref> { Some(self.all[&self.at(k)?].1) }
    /// `how`: 0 solo se manca, 1 solo se c'è, 2 comunque.
    pub unsafe fn put(&mut self, k: Ref, v: Ref, how: u8) {
        if let Some(at) = self.at(k) {
            if how == 0 { return; }
            let v = self.value.take(v);
            if let Some(e) = self.all.get_mut(&at) { let old = core::mem::replace(&mut e.1, v); self.value.drop(old); }
        } else if how != 1 {
            self.next += 1;
            let k = self.key.take(k);
            self.all.insert((self.key.hash(k), self.next), (k, self.value.take(v)));
        }
    }
    pub unsafe fn cut(&mut self, k: Ref) { if let Some(e) = self.at(k).and_then(|at| self.all.remove(&at)) { self.key.drop(e.0); self.value.drop(e.1); } }
    pub unsafe fn clear(&mut self) { for (_, e) in core::mem::take(&mut self.all) { self.key.drop(e.0); self.value.drop(e.1); } }
    pub unsafe fn double(&self) -> Map { let mut m = Map::new(self.key, self.value); for e in self.in_order() { m.put(e.0, e.1, 2); } m }
    /// Nell'ordine in cui sono entrate.
    pub fn in_order(&self) -> Vec<(Ref, Ref)> { let mut v: Vec<_> = self.all.iter().map(|(k, e)| (k.1, *e)).collect(); v.sort_unstable_by_key(|e| e.0); v.into_iter().map(|e| e.1).collect() }
}
pub unsafe fn list<'a>(r: Ref) -> (&'a mut Vec<Ref>, Keep) { static mut NONE: Vec<Ref> = Vec::new(); match body(r) { List(v, k) => (v, *k), _ => (&mut *&raw mut NONE, Keep::default()) } }
pub unsafe fn map<'a>(r: Ref) -> Option<&'a mut Map> { match body(r) { Dict(m) | Set(m) => Some(m), _ => None } }
pub unsafe fn data<'a>(r: Ref) -> &'a mut Vec<u8> { static mut NONE: Vec<u8> = Vec::new(); match body(r) { Data(d) => d, _ => &mut *&raw mut NONE } }

/// Un numero per genere: quelli che si chiedono coi nomi `CF…GetTypeID`.
pub unsafe fn kind(r: Ref) -> usize {
    if r != 0 && fixed(r) { return 7; }
    if !ours(r) { return if is_kind(r, &found::NSString.class) { 7 } else if is_kind(r, &found::NSArray.class) { 19 } else if is_kind(r, &found::NSDictionary.class) { 18 } else if is_kind(r, &folder::NSBundle.class) { 36 } else if is_kind(r, &found::NSCharacterSet.class) { 24 } else {
        use crate::{text::*, view::IOSurface};
        [(&NSFont, 280), (&NSFontDescriptor, 281), (&CTLine, 282), (&CTRun, 283), (&NSAttributedString, 62), (&IOSurface, 290)].into_iter().find(|k| is_kind(r, &k.0.class)).map_or_else(|| crate::quartz::kind(r), |k| k.1)
    }; }
    match body(r) { Null => 1, Bool(_) => 21, Int(..) | Real(..) => 22, Text(..) => 7, Data(_) => 20, List(..) => 19, Dict(_) => 18, Set(_) => 17, Date(_) => 42, Url(..) => 29, Uuid(_) => 34, Error(..) => 27, Locale(_) => 23, Zone(_) => 45, Alloc(_) => 2, Sec(t) => sec::kind(t), Run(i) => runloop::kind(i) }
}
/// Come lo mostra `%@`.
/// Il genere 17 è un numero senza segno troppo grande per averne uno.
pub fn float(i: i64, k: i32) -> f64 { if k == 17 { i as u64 as f64 } else { i as f64 } }
pub unsafe fn shown(r: Ref) -> String {
    if r == 0 { return "(null)".into(); }
    if fixed(r) { return string(r); }
    if theirs(r) || !(**(r as *const *const Class)).ours() { let d = send!(r, "description"); return if d == 0 { "(null)".into() } else { string(d) }; }
    let row = |v: &[(Ref, Option<Ref>)], a: &str, z: &str| { let mut o = String::from(a); for (k, x) in v { o += &alloc::format!("\n    {}", quoted(*k)); if let Some(x) = x { o += &alloc::format!(" = {}", quoted(*x)); } o.push(if x.is_some() { ';' } else { ',' }); } if v.last().is_some_and(|e| e.1.is_none()) { o.pop(); } o + "\n" + z };
    match body(r) {
        Null => "<null>".into(), Bool(b) => if *b { "1" } else { "0" }.into(), Int(i, 17) => (*i as u64).to_string(), Int(i, _) => i.to_string(), Real(f, _) => f.to_string(), Text(t, _) => String::from_utf16_lossy(t),
        Data(d) => alloc::format!("{{length = {}, bytes = 0x{}}}", d.len(), hex(&d[..d.len().min(24)])),
        List(v, _) => row(&v.iter().map(|&x| (x, None)).collect::<Vec<_>>(), "(", ")"), Set(m) => row(&m.in_order().iter().map(|e| (e.0, None)).collect::<Vec<_>>(), "{(", ")}"),
        Dict(m) => row(&m.in_order().iter().map(|e| (e.0, Some(e.1))).collect::<Vec<_>>(), "{", "}"),
        Date(t) => alloc::format!("{t}"), Url(u, ..) | Locale(u) | Zone(u) => u.clone(), Uuid(u) => dashed(u), Error(d, c, _) => alloc::format!("Error Domain={} Code={c}", string(*d)), Alloc(_) => "<CFAllocator>".into(), Sec(t) => sec::shown(t), Run(i) => alloc::format!("<CFRunLoop {}>", runloop::kind(i)),
    }
}
/// Dentro un elenco un testo con spazi o segni va fra virgolette.
pub unsafe fn quoted(r: Ref) -> String { let t = shown(r); if kind(r) == 7 && (t.is_empty() || !t.bytes().all(|c| c.is_ascii_alphanumeric() || b"_$/:.".contains(&c))) { alloc::format!("{t:?}") } else { t.replace('\n', "\n    ") } }
pub fn hex(b: &[u8]) -> String { b.iter().map(|c| alloc::format!("{c:02x}")).collect() }
pub fn dashed(u: &[u8; 16]) -> String { let h = hex(u).to_uppercase(); [&h[..8], "-", &h[8..12], "-", &h[12..16], "-", &h[16..20], "-", &h[20..]].concat() }
/// Dal 1970 al 2001, dove cominciano le date del Mac.
pub const SINCE_1970: f64 = 978_307_200.0;

/// Oggetti fissi del sistema, e i loro nomi.
macro_rules! fixed { ($($n:ident $v:ident $c:ident $b:expr;)*) => { $( static mut $v: Obj = Obj { front: front(objc::EVER), class: &raw const found::$c.class, body: $b }; pub static mut $n: *const Obj = unsafe { &raw const $v.class as *const Obj }; export!(stringify!($n) => &raw const $n); )* } }
fixed! {
    kCFBooleanTrue TRUE __NSCFBoolean Bool(true); kCFBooleanFalse FALSE __NSCFBoolean Bool(false); kCFNull NULL NSNull Null; kCFAllocatorSystemDefault SYSTEM NSObject Alloc([0; 9]); kCFAllocatorMalloc MALLOC NSObject Alloc([0; 9]); kCFAllocatorMallocZone ZONE NSObject Alloc([0; 9]);
    kCFAllocatorNull NOTHING NSObject Alloc([1; 9]); kCFAllocatorUseContext CONTEXT NSObject Alloc([0; 9]);
    kCFNumberPositiveInfinity INF NSNumber Real(f64::INFINITY, 6); kCFNumberNegativeInfinity MINUS_INF NSNumber Real(f64::NEG_INFINITY, 6); kCFNumberNaN NAN NSNumber Real(f64::NAN, 6);
}
/// L'elenco e il dizionario vuoti che i programmi scrivono come `@[]` e `@{}`: il nome è l'oggetto stesso. Li riempie `voids`, all'avvio.
static mut NO_LIST: Obj = Obj { front: front(objc::EVER), class: &raw const found::NSMutableArray.class, body: Null };
static mut NO_DICT: Obj = Obj { front: front(objc::EVER), class: &raw const found::NSMutableDictionary.class, body: Null };
export!("__NSArray0__struct" => unsafe { &raw const NO_LIST.class });
export!("__NSDictionary0__struct" => unsafe { &raw const NO_DICT.class });
pub unsafe fn voids() { NO_LIST.body = List(Vec::new(), usual()); NO_DICT.body = Dict(Map::new(usual(), usual())); }
data! { kCFAllocatorDefault: usize = 0; kCFCoreFoundationVersionNumber: f64 = 4000.0; kCFAbsoluteTimeIntervalSince1970: f64 = SINCE_1970; kCFAbsoluteTimeIntervalSince1904: f64 = 3_061_152_000.0; }
/// Nomi che i programmi usano come chiavi: conta che siano sempre gli stessi, e per alcuni che cosa dicono.
macro_rules! names { ($($n:ident $t:literal;)*) => { $( pub static $n: &$crate::cf::Fixed = &$crate::cf::Fixed { class: $crate::cf::CLASS, form: 0x7C8, at: concat!($t, "\0").as_ptr(), n: $t.len() }; export!(stringify!($n) => &raw const $n); )* } }
pub(crate) use names;
names! {
    kCFLocaleIdentifier "kCFLocaleIdentifierKey"; kCFLocaleLanguageCode "kCFLocaleLanguageCodeKey"; kCFLocaleCountryCode "kCFLocaleCountryCodeKey"; kCFLocaleScriptCode "kCFLocaleScriptCodeKey"; kCFLocaleDecimalSeparator "kCFLocaleDecimalSeparatorKey";
    kCFLocaleGroupingSeparator "kCFLocaleGroupingSeparatorKey"; kCFLocaleCurrencySymbol "kCFLocaleCurrencySymbolKey"; kCFLocaleCurrencyCode "currency"; kCFLocaleMeasurementSystem "kCFLocaleMeasurementSystemKey"; kCFLocaleUsesMetricSystem "kCFLocaleUsesMetricSystemKey";
    kCFPreferencesCurrentApplication "kCFPreferencesCurrentApplication"; kCFPreferencesAnyApplication "kCFPreferencesAnyApplication"; kCFPreferencesCurrentUser "kCFPreferencesCurrentUser"; kCFPreferencesAnyUser "kCFPreferencesAnyUser";
    kCFPreferencesCurrentHost "kCFPreferencesCurrentHost"; kCFPreferencesAnyHost "kCFPreferencesAnyHost"; kCFRunLoopDefaultMode "kCFRunLoopDefaultMode"; kCFRunLoopCommonModes "kCFRunLoopCommonModes";
    kCFErrorDomainPOSIX "NSPOSIXErrorDomain"; kCFErrorDomainOSStatus "NSOSStatusErrorDomain"; kCFErrorDomainMach "NSMachErrorDomain"; kCFErrorDomainCocoa "NSCocoaErrorDomain"; kCFErrorLocalizedDescriptionKey "NSLocalizedDescription";
    kCFBundleNameKey "CFBundleName"; kCFBundleVersionKey "CFBundleVersion"; kCFBundleIdentifierKey "CFBundleIdentifier"; kCFBundleExecutableKey "CFBundleExecutable";
}
pub fn lang() -> String {
    // SAFETY: legge le variabili del programma.
    let l = unsafe { ["LC_ALL\0", "LC_CTYPE\0", "LANG\0"].iter().map(|k| stdlib::getenv(k.as_ptr())).find(|p| !p.is_null() && **p != 0).map(|p| text(p)) }.unwrap_or_default();
    match l.split('.').next() { Some("C" | "POSIX" | "") | None => "en_US".into(), Some(l) => l.into() }
}
/// Il fuso orario, col nome della sua città.
fn zone() -> String {
    let mut b = [0u8; 256];
    // SAFETY: `b` ha posto per la risposta.
    let set = unsafe { raw!(89, c"/etc/localtime".as_ptr(), b.as_mut_ptr(), 255); proc::var(c"TZ") };
    let t = set.filter(|t| !t.is_empty()).unwrap_or_else(|| String::from_utf8_lossy(&b).trim_end_matches('\0').into());
    match t.split_once("zoneinfo/").map_or(&*t, |x| x.1).trim_start_matches(':') { "" => "GMT", t if t.starts_with('/') => "GMT", t => t }.into()
}
/// `%41` in un indirizzo è una `A`.
pub fn unescape(t: &str) -> Vec<u8> {
    let (b, mut o, mut i) = (t.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        match (b[i], t.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())) { (b'%', Some(c)) => { o.push(c); i += 3; } (c, _) => { o.push(c); i += 1; } }
    }
    o
}
pub fn escape(b: &[u8], also: &[u8]) -> String { b.iter().map(|&c| if c.is_ascii_alphanumeric() || also.contains(&c) { (c as char).to_string() } else { alloc::format!("%{c:02X}") }).collect() }
pub const PATH: &[u8] = b"-._~/!$&'()*+,;=:@";
/// Un indirizzo intero: quelli relativi si attaccano alla base.
pub unsafe fn whole(r: Ref) -> String { match body(r) { Url(t, b, _) if *b != 0 && !t.contains("://") => { let b = whole(*b); if t.starts_with('/') { [&b[..b.find("://").map_or(0, |i| b[i + 3..].find('/').map_or(b.len(), |k| i + 3 + k))], t].concat() } else { dots([&b[..b.rfind('/').map_or(0, |i| i + 1)], t].concat()) } } Url(t, ..) => t.clone(), _ => String::new() } }
/// `a/../b` è `b`: solo nel percorso.
fn dots(u: String) -> String {
    let a = u.find("://").map_or(0, |i| u[i + 3..].find('/').map_or(u.len(), |k| i + 3 + k));
    let z = a + u[a..].find(['?', '#']).unwrap_or(u.len() - a);
    let mut v: Vec<&str> = Vec::new();
    let n = u[a..z].split('/').count();
    for (i, p) in u[a..z].split('/').enumerate() { match p { ".." => { if v.len() > 1 { v.pop(); } if i + 1 == n { v.push(""); } } "." => if i + 1 == n { v.push(""); }, _ => v.push(p) } }
    [&u[..a], &*v.join("/"), &u[z..]].concat()
}
/// I pezzi di un indirizzo: schema, computer (con porta), percorso, domanda, frammento.
pub fn pieces(u: &str) -> (Option<&str>, Option<&str>, &str, Option<&str>, Option<&str>) {
    let (u, frag) = u.split_once('#').map_or((u, None), |(a, b)| (a, Some(b)));
    let (u, query) = u.split_once('?').map_or((u, None), |(a, b)| (a, Some(b)));
    let (scheme, r) = u.split_once(':').filter(|s| !s.0.contains('/')).map_or((None, u), |(a, b)| (Some(a), b));
    match r.strip_prefix("//") { Some(r) => { let k = r.find('/').unwrap_or(r.len()); (scheme, Some(&r[..k]), &r[k..], query, frag) } None => (scheme, None, r, query, frag) }
}
pub unsafe fn path(r: Ref) -> Vec<u8> { let u = whole(r); let mut p = unescape(pieces(&u).2); if p.len() > 1 && p.last() == Some(&b'/') { p.pop(); } p }
pub fn file_url(p: &[u8], folder: bool) -> Ref {
    let full = if p.first() == Some(&b'/') { p.to_vec() } else { [here().as_bytes(), b"/", p].concat() };
    made(Url(["file://", &escape(&full, PATH), if folder && full.last() != Some(&b'/') { "/" } else { "" }].concat(), 0, 0))
}
pub fn here() -> String { let mut b = [0u8; 1024]; unsafe { raw!(79, b.as_mut_ptr(), 1024); text(b.as_ptr()) } }
fn maybe(t: Option<&str>) -> Ref { t.map_or(0, new) }

c! {
    fn CFRetain(r: Ref) -> Ref { objc::objc_retain(r) }
    fn CFRelease(r: Ref) { objc::objc_release(r) }
    fn CFAutorelease(r: Ref) -> Ref { objc::objc_autorelease(r) }
    fn CFGetRetainCount(r: Ref) -> isize { send!(r, "retainCount" => isize) }
    fn CFGetTypeID(r: Ref) -> usize { kind(r) }
    fn CFGetAllocator(_r: Ref) -> usize { 0 }
    fn CFEqual(a: Ref, b: Ref) -> u8 {
        if a == b { return 1; }
        if a == 0 || b == 0 { return 0; }
        // Un oggetto del programma sa da sé a chi è uguale.
        if theirs(a) { return send!(a, "isEqual:", b => bool) as u8; }
        if theirs(b) { return send!(b, "isEqual:", a => bool) as u8; }
        if kind(a) != kind(b) { return 0; }
        if kind(a) == 7 { return (chars(a) == chars(b)) as u8; }
        let real = |x: &Body| match x { Int(i, k) => float(*i, *k), Real(f, _) => *f, _ => f64::NAN };
        (match (&*body(a), &*body(b)) {
            (Bool(x), Bool(y)) => x == y, (Int(x, k), Int(y, j)) => x == y && (*k == 17) == (*j == 17), (x @ (Int(..) | Real(..)), y) => real(x) == real(y), (Data(x), Data(y)) => x == y, (Date(x), Date(y)) => x == y, (Sec(x), Sec(y)) => sec::same(x, y), (Uuid(x), Uuid(y)) => x == y,
            (Url(..), Url(..)) => whole(a) == whole(b), (Locale(x), Locale(y)) | (Zone(x), Zone(y)) => x == y, (Error(d, c, _), Error(e, f, _)) => c == f && CFEqual(*d, *e) != 0,
            (List(x, k), List(y, _)) => x.len() == y.len() && x.iter().zip(y).all(|(&x, &y)| k.same(x, y)),
            (Dict(x), Dict(y)) | (Set(x), Set(y)) => x.all.len() == y.all.len() && x.all.values().all(|e| y.get(e.0).is_some_and(|v| x.value.same(e.1, v))),
            _ => false,
        }) as u8
    }
    fn CFHash(r: Ref) -> usize {
        let of = |b: &mut dyn Iterator<Item = u64>| b.fold(0xCBF2_9CE4_8422_2325, |h: u64, c| (h ^ c).wrapping_mul(0x100_0000_01B3)) as usize;
        if r == 0 { return 0; }
        if theirs(r) { return send!(r, "hash" => usize); }
        if kind(r) == 7 { return of(&mut chars(r).iter().map(|&c| c as u64)); }
        match body(r) { Int(i, k) => of(&mut [float(*i, *k).to_bits()].into_iter()), Real(f, _) | Date(f) => of(&mut [f.to_bits()].into_iter()), Data(d) => of(&mut d.iter().map(|&c| c as u64)), Uuid(u) => of(&mut u.iter().map(|&c| c as u64)), Url(..) => of(&mut whole(r).bytes().map(|c| c as u64)), Bool(b) => *b as usize, List(v, _) => v.len(), Dict(m) | Set(m) => m.all.len(), Null => 0, _ => r }
    }
    fn CFCopyDescription(r: Ref) -> Ref { new(&shown(r)) }
    fn CFCopyTypeIDDescription(k: usize) -> Ref { new(match k { 7 => "CFString", 17 => "CFSet", 18 => "CFDictionary", 19 => "CFArray", 20 => "CFData", 21 => "CFBoolean", 22 => "CFNumber", 29 => "CFURL", 42 => "CFDate", _ => "CFType" }) }
    fn CFShow(r: Ref) { say!("{}\n", shown(r)); }
    fn CFMakeCollectable(r: Ref) -> Ref { r }
    fn CFNullGetTypeID() -> usize { 1 } fn CFAllocatorGetTypeID() -> usize { 2 } fn CFStringGetTypeID() -> usize { 7 } fn CFSetGetTypeID() -> usize { 17 } fn CFDictionaryGetTypeID() -> usize { 18 } fn CFArrayGetTypeID() -> usize { 19 } fn CFDataGetTypeID() -> usize { 20 }
    fn CFBooleanGetTypeID() -> usize { 21 } fn CFNumberGetTypeID() -> usize { 22 } fn CFLocaleGetTypeID() -> usize { 23 } fn CFErrorGetTypeID() -> usize { 27 } fn CFURLGetTypeID() -> usize { 29 } fn CFUUIDGetTypeID() -> usize { 34 } fn CFDateGetTypeID() -> usize { 42 } fn CFTimeZoneGetTypeID() -> usize { 45 }

    // La memoria: chi ne porta una sua la usa solo per rendere i byte che ci passa.
    fn CFAllocatorCreate(_a: usize, c: *const [usize; 9]) -> Ref { made(Alloc(*c)) }
    fn CFAllocatorGetDefault() -> Ref { &raw const SYSTEM as Ref }
    fn CFAllocatorSetDefault(_a: usize) {}
    fn CFAllocatorAllocate(_a: usize, n: isize, _h: usize) -> *mut u8 { malloc::malloc(n.max(0) as usize) }
    fn CFAllocatorReallocate(_a: usize, p: *mut u8, n: isize, _h: usize) -> *mut u8 { malloc::realloc(p, n.max(0) as usize) }
    fn CFAllocatorDeallocate(a: usize, p: *mut u8) { match body(a) { Alloc([1, ..]) => {} Alloc(c) if c[7] != 0 => core::mem::transmute::<usize, extern "C" fn(*mut u8, usize)>(arm::to(c[7]))(p, c[1]), _ => malloc::free(p) } }

    fn CFBooleanGetValue(r: Ref) -> u8 { matches!(body(r), Bool(true)) as u8 }
    fn CFNumberCreate(_a: usize, k: i64, p: *const u8) -> Ref {
        let k = k as i32;
        made(match k { 1 | 7 => Int(*(p as *const i8) as i64, 1), 2 | 8 => Int((p as *const i16).read_unaligned() as i64, 2), 3 | 9 => Int((p as *const i32).read_unaligned() as i64, 3), 5 | 12 => Real((p as *const f32).read_unaligned() as f64, 5), 6 | 13 | 16 => Real((p as *const f64).read_unaligned(), 6), _ => Int((p as *const i64).read_unaligned(), 4) })
    }
    fn CFNumberGetValue(r: Ref, k: i64, p: *mut u8) -> u8 {
        let (i, f) = match body(r) { Int(i, k) => (*i, float(*i, *k)), Real(f, _) => (*f as i64, *f), Bool(b) => (*b as i64, *b as i64 as f64), _ => return 0 };
        let whole = matches!(body(r), Int(..) | Bool(_)) || i as f64 == f;
        // Dice di no se il numero, lì, non è più lo stesso.
        (match k { 1 | 7 => { *p = i as u8; whole && i as i8 as i64 == i } 2 | 8 => { (p as *mut i16).write_unaligned(i as i16); whole && i as i16 as i64 == i } 3 | 9 => { (p as *mut i32).write_unaligned(i as i32); whole && i as i32 as i64 == i } 5 | 12 => { (p as *mut f32).write_unaligned(f as f32); f as f32 as f64 == f } 6 | 13 | 16 => { (p as *mut f64).write_unaligned(f); true } _ => { (p as *mut i64).write_unaligned(i); whole } }) as u8
    }
    fn CFNumberGetType(r: Ref) -> i64 { match body(r) { Int(_, k) | Real(_, k) => *k as i64, _ => 1 } }
    fn CFNumberGetByteSize(r: Ref) -> isize { match body(r) { Int(_, k) | Real(_, k) => [1, 2, 4, 8, 4, 8, 16][(*k as usize).min(7) - 1], _ => 1 } }
    fn CFNumberIsFloatType(r: Ref) -> u8 { matches!(body(r), Real(..)) as u8 }
    fn CFNumberCompare(a: Ref, b: Ref, _c: usize) -> i64 { let v = |r| { let mut f = 0f64; CFNumberGetValue(r, 6, &raw mut f as *mut u8); f }; v(a).partial_cmp(&v(b)).map_or(0, |o| o as i64) }

    fn CFStringCreateWithBytes(_a: usize, p: *const u8, n: isize, code: u32, _ext: u8) -> Ref { decode(if n <= 0 { &[] } else { core::slice::from_raw_parts(p, n as usize) }, code).map_or(0, |t| made(Text(t, Vec::new()))) }
    fn CFStringCreateWithBytesNoCopy(a: usize, p: *const u8, n: isize, code: u32, ext: u8, free: usize) -> Ref { let r = CFStringCreateWithBytes(a, p, n, code, ext); if r != 0 { CFAllocatorDeallocate(free, p as *mut u8); } r }
    fn CFStringCreateWithCString(a: usize, p: *const u8, code: u32) -> Ref { CFStringCreateWithBytes(a, p, string::strlen(p) as isize, code, 0) }
    fn CFStringCreateWithCStringNoCopy(a: usize, p: *const u8, code: u32, free: usize) -> Ref { CFStringCreateWithBytesNoCopy(a, p, string::strlen(p) as isize, code, 0, free) }
    fn CFStringCreateWithPascalString(a: usize, p: *const u8, code: u32) -> Ref { CFStringCreateWithBytes(a, p.add(1), *p as isize, code, 0) }
    fn __CFStringMakeConstantString(p: *const u8) -> Ref { CFStringCreateWithCString(0, p, 0x0800_0100) }
    fn CFStringCreateWithFileSystemRepresentation(a: usize, p: *const u8) -> Ref { CFStringCreateWithCString(a, p, 0x0800_0100) }
    fn CFStringCreateWithCharacters(_a: usize, p: *const u16, n: isize) -> Ref { made(Text((0..n.max(0) as usize).map(|i| p.add(i).read_unaligned()).collect(), Vec::new())) }
    fn CFStringCreateWithCharactersNoCopy(a: usize, p: *const u16, n: isize, free: usize) -> Ref { let r = CFStringCreateWithCharacters(a, p, n); CFAllocatorDeallocate(free, p as *mut u8); r }
    fn CFStringCreateWithSubstring(_a: usize, r: Ref, g: Range) -> Ref { made(Text(part(&chars(r), g).to_vec(), Vec::new())) }
    fn CFStringCreateCopy(_a: usize, r: Ref) -> Ref { if fixed(r) { r } else { made(Text(chars(r), Vec::new())) } }
    fn CFStringCreateMutable(_a: usize, _n: isize) -> Ref { made(Text(Vec::new(), Vec::new())) }
    fn CFStringCreateMutableCopy(_a: usize, _n: isize, r: Ref) -> Ref { made(Text(chars(r), Vec::new())) }
    fn CFStringCreateWithFormatAndArguments(_a: usize, _o: Ref, f: Ref, va: fmt::Va) -> Ref { let mut o = Vec::new(); fmt::format(&mut o, string(f).as_bytes(), va); new(&String::from_utf8_lossy(&o)) }
    fn CFStringCreateFromExternalRepresentation(a: usize, d: Ref, code: u32) -> Ref { let d = data(d); CFStringCreateWithBytes(a, d.as_ptr(), d.len() as isize, code, 1) }
    fn CFStringCreateExternalRepresentation(_a: usize, r: Ref, code: u32, lost: u8) -> Ref { encode(&chars(r), code, lost).map_or(0, |b| made(Data(b))) }
    fn CFStringCreateByCombiningStrings(_a: usize, l: Ref, sep: Ref) -> Ref { let v: Vec<Vec<u16>> = list(l).0.iter().map(|&r| chars(r)).collect(); made(Text(v.join(&chars(sep)[..]), Vec::new())) }
    fn CFStringCreateArrayBySeparatingStrings(_a: usize, r: Ref, sep: Ref) -> Ref { made(List(string(r).split(&*string(sep)).map(new).collect(), usual())) }
    fn CFStringGetLength(r: Ref) -> isize { if fixed(r) { return (*(r as *const Fixed)).n as isize; } match body(r) { Text(t, _) => t.len() as isize, _ => chars(r).len() as isize } }
    fn CFStringGetCharacterAtIndex(r: Ref, i: isize) -> u16 {
        if fixed(r) { let f = &*(r as *const Fixed); return if i as usize >= f.n { 0 } else if f.form & 0x10 == 0 { *f.at.add(i as usize) as u16 } else { *(f.at as *const u16).add(i as usize) }; }
        match body(r) { Text(t, _) => t.get(i as usize).copied().unwrap_or(0), _ => chars(r).get(i as usize).copied().unwrap_or(0) }
    }
    fn CFStringGetCharacters(r: Ref, g: Range, o: *mut u16) { let t = chars(r); let p = part(&t, g); core::ptr::copy_nonoverlapping(p.as_ptr(), o, p.len()); }
    fn CFStringGetCharactersPtr(r: Ref) -> *const u16 { match body(r) { Text(t, _) if !t.is_empty() => t.as_ptr(), _ => core::ptr::null() } }
    fn CFStringGetCStringPtr(r: Ref, code: u32) -> *const u8 {
        if fixed(r) { let f = &*(r as *const Fixed); return if f.form & 0x10 == 0 { f.at } else { core::ptr::null() }; }
        let t = chars(r);
        let Text(_, c) = body(r) else { return core::ptr::null() };
        let Some(mut b) = encode(&t, code, 0) else { return core::ptr::null() };
        b.push(0);
        // Due thread possono chiederla insieme, e chi l'ha avuta prima la usa ancora: si rifà solo se è cambiata.
        static ONE: thread::Lock = thread::Lock::new();
        ONE.take();
        if *c != b { core::mem::swap(c, &mut b); }
        let p = c.as_ptr();
        ONE.leave();
        p
    }
    fn CFStringGetCString(r: Ref, o: *mut u8, n: isize, code: u32) -> u8 { match encode(&chars(r), code, 0) { Some(b) if (b.len() as isize) < n => { put(o, n as usize, &b); 1 } _ => 0 } }
    fn CFStringGetFileSystemRepresentation(r: Ref, o: *mut u8, n: isize) -> u8 { CFStringGetCString(r, o, n, 0x0800_0100) }
    fn CFStringGetBytes(r: Ref, g: Range, code: u32, lost: u8, _ext: u8, o: *mut u8, n: isize, used: *mut isize) -> isize {
        let (t, mut k, mut b) = (chars(r), 0, Vec::new());
        let t = part(&t, g);
        // Una lettera per volta, finché ci stanno.
        while k < t.len() {
            let w = if t[k] & 0xFC00 == 0xD800 && k + 1 < t.len() { 2 } else { 1 };
            let Some(e) = encode(&t[k..k + w], code, lost) else { break };
            if !o.is_null() && b.len() + e.len() > n.max(0) as usize { break; }
            b.extend(e);
            k += w;
        }
        if !o.is_null() { core::ptr::copy_nonoverlapping(b.as_ptr(), o, b.len()); }
        if !used.is_null() { *used = b.len() as isize; }
        k as isize
    }
    fn CFStringGetMaximumSizeForEncoding(n: isize, code: u32) -> isize { n * match code { 0x0800_0100 => 3, 0x100 | 0x1000_0100 | 0x1400_0100 => 2, 0x0C00_0100 | 0x1C00_0100 => 4, _ => 1 } }
    fn CFStringGetMaximumSizeOfFileSystemRepresentation(r: Ref) -> isize { CFStringGetLength(r) * 9 + 1 }
    fn CFStringGetSystemEncoding() -> u32 { 0 }
    fn CFStringGetFastestEncoding(_r: Ref) -> u32 { 0x100 }
    fn CFStringGetSmallestEncoding(r: Ref) -> u32 { if chars(r).iter().all(|&c| c < 128) { 0x600 } else { 0x0800_0100 } }
    fn CFStringIsEncodingAvailable(c: u32) -> u8 { matches!(c, 0 | 0x100 | 0x201 | 0x500 | 0x600 | 0x0800_0100 | 0x0C00_0100 | 0x1000_0100 | 0x1400_0100) as u8 }
    fn CFStringConvertEncodingToNSStringEncoding(c: u32) -> usize { match c { 0x600 => 1, 0x0800_0100 => 4, 0x201 => 5, 0x100 => 10, 0x500 => 12, 0 => 30, c => c as usize | 1 << 31 } }
    fn CFStringConvertNSStringEncodingToEncoding(c: usize) -> u32 { match c { 1 => 0x600, 4 => 0x0800_0100, 5 => 0x201, 10 => 0x100, 12 => 0x500, 30 => 0, c => c as u32 & !(1 << 31) } }
    fn CFStringCompare(a: Ref, b: Ref, how: usize) -> i64 { CFStringCompareWithOptions(a, b, Range { at: 0, n: isize::MAX }, how) }
    fn CFStringCompareWithOptions(a: Ref, b: Ref, g: Range, how: usize) -> i64 {
        let low = |t: &[u16]| if how & 1 != 0 { String::from_utf16_lossy(t).to_lowercase().encode_utf16().collect() } else { t.to_vec() };
        low(part(&chars(a), g)).cmp(&low(&chars(b))) as i64
    }
    fn CFStringHasPrefix(a: Ref, b: Ref) -> u8 { chars(a).starts_with(&chars(b)) as u8 }
    fn CFStringHasSuffix(a: Ref, b: Ref) -> u8 { chars(a).ends_with(&chars(b)) as u8 }
    fn CFStringFindWithOptions(a: Ref, b: Ref, g: Range, how: usize, o: *mut Range) -> u8 {
        let low = |t: Vec<u16>| -> Vec<u16> { if how & 1 != 0 { t.into_iter().map(|c| if c < 128 { (c as u8).to_ascii_lowercase() as u16 } else { c }).collect() } else { t } };
        let (a, b) = (low(chars(a)), low(chars(b)));
        let p = part(&a, g);
        if b.is_empty() || b.len() > p.len() { return 0; }
        let found = if how & 8 != 0 { p.starts_with(&b).then_some(0) } else if how & 4 != 0 { p.windows(b.len()).rposition(|w| w == b) } else { p.windows(b.len()).position(|w| w == b) };
        let Some(i) = found else { return 0 };
        if !o.is_null() { *o = Range { at: g.at + i as isize, n: b.len() as isize }; }
        1
    }
    fn CFStringFind(a: Ref, b: Ref, how: usize) -> Range { let mut r = Range { at: -1, n: 0 }; CFStringFindWithOptions(a, b, Range { at: 0, n: isize::MAX }, how, &mut r); r }
    fn CFStringAppend(r: Ref, x: Ref) { let x = chars(x); if let Text(t, _) = body(r) { t.extend(x); } }
    fn CFStringAppendCString(r: Ref, p: *const u8, code: u32) { if let (Text(t, _), Some(x)) = (body(r), decode(bytes(p), code)) { t.extend(x); } }
    fn CFStringAppendCharacters(r: Ref, p: *const u16, n: isize) { if let Text(t, _) = body(r) { t.extend_from_slice(core::slice::from_raw_parts(p, n.max(0) as usize)); } }
    fn CFStringAppendFormatAndArguments(r: Ref, o: Ref, f: Ref, va: fmt::Va) { let x = CFStringCreateWithFormatAndArguments(0, o, f, va); CFStringAppend(r, x); CFRelease(x); }
    fn CFStringReplace(r: Ref, g: Range, x: Ref) { let x = chars(x); if let Text(t, _) = body(r) { let a = (g.at.max(0) as usize).min(t.len()); let z = (a + g.n.max(0) as usize).min(t.len()); t.splice(a..z, x); } }
    fn CFStringReplaceAll(r: Ref, x: Ref) { let x = chars(x); if let Text(t, _) = body(r) { *t = x; } }
    fn CFStringInsert(r: Ref, i: isize, x: Ref) { CFStringReplace(r, Range { at: i, n: 0 }, x) }
    fn CFStringDelete(r: Ref, g: Range) { CFStringReplace(r, g, 0) }
    fn CFStringLowercase(r: Ref, _l: Ref) { let x = string(r).to_lowercase(); if let Text(t, _) = body(r) { *t = x.encode_utf16().collect(); } }
    fn CFStringUppercase(r: Ref, _l: Ref) { let x = string(r).to_uppercase(); if let Text(t, _) = body(r) { *t = x.encode_utf16().collect(); } }
    fn CFStringTrimWhitespace(r: Ref) { let x = string(r); if let Text(t, _) = body(r) { *t = x.trim().encode_utf16().collect(); } }
    // Le lettere accentate intere e a pezzi: per ora restano come sono.
    fn CFStringNormalize(_r: Ref, _f: isize) {}
    fn CFStringGetIntValue(r: Ref) -> i32 { stdlib::atoi([&string(r), "\0"].concat().as_ptr()) }
    fn CFStringGetDoubleValue(r: Ref) -> f64 { let t = string(r); let t = t.trim(); (1..=t.len()).rev().find_map(|k| t.get(..k)?.parse().ok()).unwrap_or(0.0) }

    fn CFDataCreate(_a: usize, p: *const u8, n: isize) -> Ref { made(Data(if n <= 0 { Vec::new() } else { core::slice::from_raw_parts(p, n as usize).to_vec() })) }
    fn CFDataCreateWithBytesNoCopy(a: usize, p: *const u8, n: isize, free: usize) -> Ref { let r = CFDataCreate(a, p, n); CFAllocatorDeallocate(free, p as *mut u8); r }
    fn CFDataCreateCopy(_a: usize, r: Ref) -> Ref { made(Data(data(r).clone())) }
    fn CFDataCreateMutable(_a: usize, _n: isize) -> Ref { made(Data(Vec::new())) }
    fn CFDataCreateMutableCopy(a: usize, _n: isize, r: Ref) -> Ref { CFDataCreateCopy(a, r) }
    fn CFDataGetLength(r: Ref) -> isize { data(r).len() as isize }
    fn CFDataGetBytePtr(r: Ref) -> *const u8 { data(r).as_ptr() }
    fn CFDataGetMutableBytePtr(r: Ref) -> *mut u8 { data(r).as_mut_ptr() }
    fn CFDataGetBytes(r: Ref, g: Range, o: *mut u8) { if let Some(b) = data(r).get(g.at as usize..(g.at + g.n) as usize) { core::ptr::copy_nonoverlapping(b.as_ptr(), o, b.len()); } }
    fn CFDataAppendBytes(r: Ref, p: *const u8, n: isize) { if n > 0 { data(r).extend_from_slice(core::slice::from_raw_parts(p, n as usize)); } }
    fn CFDataSetLength(r: Ref, n: isize) { data(r).resize(n.max(0) as usize, 0) }
    fn CFDataIncreaseLength(r: Ref, n: isize) { let d = data(r); d.resize(d.len() + n.max(0) as usize, 0) }

    fn CFArrayCreate(_a: usize, p: *const Ref, n: isize, k: *const usize) -> Ref { let k = Keep::from(k); made(List((0..n.max(0) as usize).map(|i| k.take(*p.add(i))).collect(), k)) }
    fn CFArrayCreateMutable(_a: usize, _n: isize, k: *const usize) -> Ref { made(List(Vec::new(), Keep::from(k))) }
    fn CFArrayCreateCopy(_a: usize, r: Ref) -> Ref { let (v, k) = list(r); made(List(v.iter().map(|&x| k.take(x)).collect(), k)) }
    fn CFArrayCreateMutableCopy(a: usize, _n: isize, r: Ref) -> Ref { CFArrayCreateCopy(a, r) }
    fn CFArrayGetCount(r: Ref) -> isize { list(r).0.len() as isize }
    fn CFArrayGetValueAtIndex(r: Ref, i: isize) -> Ref { list(r).0.get(i as usize).copied().unwrap_or(0) }
    fn CFArrayGetValues(r: Ref, g: Range, o: *mut Ref) { for (i, &x) in list(r).0.iter().skip(g.at as usize).take(g.n as usize).enumerate() { *o.add(i) = x; } }
    fn CFArrayGetFirstIndexOfValue(r: Ref, g: Range, x: Ref) -> isize { let (v, k) = list(r); v.iter().enumerate().skip(g.at as usize).take(g.n as usize).find(|e| k.same(*e.1, x)).map_or(-1, |e| e.0 as isize) }
    fn CFArrayContainsValue(r: Ref, g: Range, x: Ref) -> u8 { (CFArrayGetFirstIndexOfValue(r, g, x) >= 0) as u8 }
    fn CFArrayApplyFunction(r: Ref, g: Range, f: extern "C" fn(Ref, usize), c: usize) { let f = arm::fun(f); for &x in list(r).0.clone().iter().skip(g.at as usize).take(g.n as usize) { f(x, c); } }
    fn CFArrayAppendValue(r: Ref, x: Ref) { let (v, k) = list(r); v.push(k.take(x)) }
    fn CFArrayAppendArray(r: Ref, o: Ref, g: Range) { let (v, k) = list(r); v.extend(list(o).0.clone().iter().skip(g.at as usize).take(g.n as usize).map(|&x| k.take(x))) }
    fn CFArrayInsertValueAtIndex(r: Ref, i: isize, x: Ref) { let (v, k) = list(r); let i = (i as usize).min(v.len()); v.insert(i, k.take(x)) }
    fn CFArraySetValueAtIndex(r: Ref, i: isize, x: Ref) { let (v, k) = list(r); if i as usize >= v.len() { return v.push(k.take(x)); } let x = k.take(x); k.drop(core::mem::replace(&mut v[i as usize], x)) }
    fn CFArrayRemoveValueAtIndex(r: Ref, i: isize) { let (v, k) = list(r); if (i as usize) < v.len() { k.drop(v.remove(i as usize)) } }
    fn CFArrayRemoveAllValues(r: Ref) { let (v, k) = list(r); for x in core::mem::take(v) { k.drop(x); } }
    fn CFArraySortValues(r: Ref, _g: Range, f: extern "C" fn(Ref, Ref, usize) -> i64, c: usize) { let f = arm::fun(f); list(r).0.sort_by(|&a, &b| f(a, b, c).cmp(&0)) }

    fn CFDictionaryCreate(_a: usize, k: *const Ref, v: *const Ref, n: isize, kc: *const usize, vc: *const usize) -> Ref { let mut m = Map::new(Keep::hashed(kc), Keep::from(vc)); for i in 0..n.max(0) as usize { m.put(*k.add(i), *v.add(i), 2); } made(Dict(m)) }
    fn CFDictionaryCreateMutable(_a: usize, _n: isize, kc: *const usize, vc: *const usize) -> Ref { made(Dict(Map::new(Keep::hashed(kc), Keep::from(vc)))) }
    fn CFDictionaryCreateCopy(_a: usize, r: Ref) -> Ref { map(r).map_or(0, |m| made(Dict(m.double()))) }
    fn CFDictionaryCreateMutableCopy(a: usize, _n: isize, r: Ref) -> Ref { CFDictionaryCreateCopy(a, r) }
    fn CFDictionaryGetCount(r: Ref) -> isize { map(r).map_or(0, |m| m.all.len() as isize) }
    fn CFDictionaryGetValue(r: Ref, k: Ref) -> Ref { map(r).and_then(|m| m.get(k)).unwrap_or(0) }
    fn CFDictionaryGetValueIfPresent(r: Ref, k: Ref, o: *mut Ref) -> u8 { match map(r).and_then(|m| m.get(k)) { Some(v) => { if !o.is_null() { *o = v; } 1 } None => 0 } }
    fn CFDictionaryContainsKey(r: Ref, k: Ref) -> u8 { map(r).is_some_and(|m| m.at(k).is_some()) as u8 }
    fn CFDictionaryGetKeysAndValues(r: Ref, k: *mut Ref, v: *mut Ref) { for (i, e) in map(r).map_or(Vec::new(), |m| m.in_order()).into_iter().enumerate() { if !k.is_null() { *k.add(i) = e.0; } if !v.is_null() { *v.add(i) = e.1; } } }
    fn CFDictionaryApplyFunction(r: Ref, f: extern "C" fn(Ref, Ref, usize), c: usize) { let f = arm::fun(f); for e in map(r).map_or(Vec::new(), |m| m.in_order()) { f(e.0, e.1, c); } }
    fn CFDictionaryAddValue(r: Ref, k: Ref, v: Ref) { if let Some(m) = map(r) { m.put(k, v, 0) } }
    fn CFDictionarySetValue(r: Ref, k: Ref, v: Ref) { if let Some(m) = map(r) { m.put(k, v, 2) } }
    fn CFDictionaryReplaceValue(r: Ref, k: Ref, v: Ref) { if let Some(m) = map(r) { m.put(k, v, 1) } }
    fn CFDictionaryRemoveValue(r: Ref, k: Ref) { if let Some(m) = map(r) { m.cut(k) } }
    fn CFDictionaryRemoveAllValues(r: Ref) { if let Some(m) = map(r) { m.clear() } }
    fn CFSetCreate(_a: usize, v: *const Ref, n: isize, k: *const usize) -> Ref { let mut m = Map::new(Keep::hashed(k), Keep::default()); for i in 0..n.max(0) as usize { m.put(*v.add(i), 0, 0); } made(Set(m)) }
    fn CFSetCreateMutable(_a: usize, _n: isize, k: *const usize) -> Ref { made(Set(Map::new(Keep::hashed(k), Keep::default()))) }
    fn CFSetGetCount(r: Ref) -> isize { CFDictionaryGetCount(r) }
    fn CFSetContainsValue(r: Ref, k: Ref) -> u8 { CFDictionaryContainsKey(r, k) }
    fn CFSetGetValue(r: Ref, k: Ref) -> Ref { map(r).and_then(|m| Some(m.all[&m.at(k)?].0)).unwrap_or(0) }
    fn CFSetGetValues(r: Ref, o: *mut Ref) { CFDictionaryGetKeysAndValues(r, o, null_mut()) }
    fn CFSetApplyFunction(r: Ref, f: extern "C" fn(Ref, usize), c: usize) { let f = arm::fun(f); for e in map(r).map_or(Vec::new(), |m| m.in_order()) { f(e.0, c); } }
    fn CFSetAddValue(r: Ref, k: Ref) { CFDictionaryAddValue(r, k, 0) }
    fn CFSetSetValue(r: Ref, k: Ref) { CFDictionarySetValue(r, k, 0) }
    fn CFSetRemoveValue(r: Ref, k: Ref) { CFDictionaryRemoveValue(r, k) }
    fn CFSetRemoveAllValues(r: Ref) { CFDictionaryRemoveAllValues(r) }

    fn CFAbsoluteTimeGetCurrent() -> f64 { time::nanos(0) as f64 / 1e9 - SINCE_1970 }
    fn CFDateCreate(_a: usize, t: f64) -> Ref { made(Date(t)) }
    fn CFDateGetAbsoluteTime(r: Ref) -> f64 { match body(r) { Date(t) => *t, _ => 0.0 } }
    fn CFDateGetTimeIntervalSinceDate(a: Ref, b: Ref) -> f64 { CFDateGetAbsoluteTime(a) - CFDateGetAbsoluteTime(b) }
    fn CFDateCompare(a: Ref, b: Ref, _c: usize) -> i64 { CFDateGetAbsoluteTime(a).total_cmp(&CFDateGetAbsoluteTime(b)) as i64 }

    fn CFUUIDCreate(_a: usize) -> Ref { let mut u = [0u8; 16]; raw!(318, u.as_mut_ptr(), 16, 0); u[6] = u[6] & 15 | 0x40; u[8] = u[8] & 0x3F | 0x80; made(Uuid(u)) }
    fn CFUUIDGetConstantUUIDWithBytes(_a: usize, b0: u8, b1: u8, b2: u8, b3: u8, b4: u8, b5: u8, b6: u8, b7: u8, b8: u8, b9: u8, b10: u8, b11: u8, b12: u8, b13: u8, b14: u8, b15: u8) -> Ref { made(Uuid([b0, b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12, b13, b14, b15])) }
    fn CFUUIDCreateFromUUIDBytes(_a: usize, u: u128) -> Ref { made(Uuid(u.to_le_bytes())) }
    fn CFUUIDCreateString(_a: usize, r: Ref) -> Ref { new(&shown(r)) }
    fn CFUUIDGetUUIDBytes(r: Ref) -> u128 { match body(r) { Uuid(u) => u128::from_le_bytes(*u), _ => 0 } }

    fn CFErrorCreate(_a: usize, d: Ref, code: isize, info: Ref) -> Ref { made(Error(held(d), code as i64, held(info))) }
    fn CFErrorGetCode(r: Ref) -> isize { match body(r) { Error(_, c, _) => *c as isize, _ => 0 } }
    fn CFErrorGetDomain(r: Ref) -> Ref { match body(r) { Error(d, ..) => *d, _ => 0 } }
    fn CFErrorCopyUserInfo(r: Ref) -> Ref { match body(r) { Error(_, _, i) => held(*i), _ => 0 } }
    fn CFErrorCopyDescription(r: Ref) -> Ref {
        let Error(d, c, i) = body(r) else { return 0 };
        match CFDictionaryGetValue(*i, kCFErrorLocalizedDescriptionKey as *const Fixed as Ref) { 0 if string(*d) == "NSPOSIXErrorDomain" => new(string::message(*c as i32)), 0 => new(&alloc::format!("The operation couldn’t be completed. ({} error {c}.)", string(*d))), t => held(t) }
    }

    fn CFLocaleCopyCurrent() -> Ref { made(Locale(lang())) }
    fn CFLocaleGetSystem() -> Ref { static R: AtomicUsize = AtomicUsize::new(0); if R.load(Acquire) == 0 { R.store(made(Locale(String::new())), Release); } R.load(Acquire) }
    fn CFLocaleCreate(_a: usize, n: Ref) -> Ref { made(Locale(string(n))) }
    fn CFLocaleGetIdentifier(r: Ref) -> Ref { CFLocaleGetValue(r, kCFLocaleIdentifier as *const Fixed as Ref) }
    fn CFLocaleCopyPreferredLanguages() -> Ref { made(List([new(&lang().replace('_', "-"))].into(), usual())) }
    fn CFLocaleGetValue(r: Ref, k: Ref) -> Ref {
        let (l, k) = (string(r), string(k));
        let (own, money) = (format::tongue(&l), format::money(&l));
        let t = match k.as_str() {
            "kCFLocaleIdentifierKey" => &*l, "kCFLocaleLanguageCodeKey" => l.split('_').next().unwrap_or(""), "kCFLocaleCountryCodeKey" => match l.split_once('_') { Some(x) => x.1, None => return 0 },
            "kCFLocaleDecimalSeparatorKey" => own.point, "kCFLocaleGroupingSeparatorKey" => own.group,
            "kCFLocaleCurrencySymbolKey" => money.1, "currency" => money.0, "kCFLocaleQuotationBeginDelimiterKey" => own.quotes[0], "kCFLocaleQuotationEndDelimiterKey" => own.quotes[1], "kCFLocaleAlternateQuotationBeginDelimiterKey" => own.quotes[2], "kCFLocaleAlternateQuotationEndDelimiterKey" => own.quotes[3], "kCFLocaleMeasurementSystemKey" => if l.ends_with("US") { "U.S." } else { "Metric" },
            "kCFLocaleUsesMetricSystemKey" => return if l.ends_with("US") { &raw const FALSE as Ref } else { &raw const TRUE as Ref },
            _ => return 0,
        };
        // Chi lo riceve non lo libera: se ne tiene uno solo per testo.
        static LOCK: thread::Lock = thread::Lock::new();
        static mut SEEN: BTreeMap<String, Ref> = BTreeMap::new();
        LOCK.take();
        let o = *(*&raw mut SEEN).entry(t.into()).or_insert_with_key(|t| new(t));
        LOCK.leave();
        o
    }
    fn CFTimeZoneCopySystem() -> Ref { made(Zone(zone())) }
    fn CFTimeZoneCopyDefault() -> Ref { CFTimeZoneCopySystem() }
    fn CFTimeZoneGetName(r: Ref) -> Ref { CFStringCreateMutableCopy(0, 0, r) }

    // Le preferenze di un'app: qui comincia ogni volta da capo, coi suoi valori di partenza.
    fn CFURLCreateWithString(_a: usize, t: Ref, base: Ref) -> Ref { let t = string(t); if t.contains(' ') || t.is_empty() { 0 } else { made(Url(t, held(base), 0)) } }
    fn CFURLCreateWithBytes(a: usize, p: *const u8, n: isize, code: u32, base: Ref) -> Ref { let t = CFStringCreateWithBytes(a, p, n, code, 0); let u = CFURLCreateWithString(a, t, base); CFRelease(t); u }
    fn CFURLCreateWithFileSystemPath(_a: usize, t: Ref, _style: isize, folder: u8) -> Ref { file_url(string(t).as_bytes(), folder != 0) }
    fn CFURLCreateFromFileSystemRepresentation(_a: usize, p: *const u8, n: isize, folder: u8) -> Ref { file_url(core::slice::from_raw_parts(p, n.max(0) as usize), folder != 0) }
    fn CFURLGetFileSystemRepresentation(r: Ref, _all: u8, o: *mut u8, n: isize) -> u8 { let p = path(r); if p.len() as isize >= n { return 0; } put(o, n as usize, &p); 1 }
    fn CFURLCopyFileSystemPath(r: Ref, _style: isize) -> Ref { new(&String::from_utf8_lossy(&path(r))) }
    fn CFURLCopyAbsoluteURL(r: Ref) -> Ref { made(Url(whole(r), 0, 0)) }
    fn CFURLGetString(r: Ref) -> Ref { match body(r) { Url(u, _, t) => { if *t == 0 { *t = new(u); } *t } _ => 0 } }
    fn CFURLGetBaseURL(r: Ref) -> Ref { match body(r) { Url(_, b, _) => *b, _ => 0 } }
    fn CFURLCopyScheme(r: Ref) -> Ref { maybe(pieces(&whole(r)).0) }
    fn CFURLCopyNetLocation(r: Ref) -> Ref { maybe(pieces(&whole(r)).1) }
    fn CFURLCopyHostName(r: Ref) -> Ref { maybe(pieces(&whole(r)).1.map(|h| { let h = h.rsplit('@').next().unwrap_or(h); if h.starts_with('[') { h.split(']').next().unwrap_or(h).trim_start_matches('[') } else { h.split(':').next().unwrap_or(h) } }).filter(|h| !h.is_empty())) }
    fn CFURLGetPortNumber(r: Ref) -> i32 { pieces(&whole(r)).1.and_then(|h| h.rsplit_once(':')?.1.parse().ok()).unwrap_or(-1) }
    fn CFURLCopyPath(r: Ref) -> Ref { new(pieces(&whole(r)).2) }
    fn CFURLCopyQueryString(r: Ref, _x: Ref) -> Ref { maybe(pieces(&whole(r)).3) }
    fn CFURLCopyFragment(r: Ref, _x: Ref) -> Ref { maybe(pieces(&whole(r)).4) }
    fn CFURLCopyLastPathComponent(r: Ref) -> Ref { let p = path(r); new(&String::from_utf8_lossy(p.rsplit(|&c| c == b'/').next().unwrap_or(b""))) }
    fn CFURLCopyPathExtension(r: Ref) -> Ref { let p = String::from_utf8_lossy(&path(r)).into_owned(); maybe(p.rsplit('/').next().and_then(|n| n.rsplit_once('.')).map(|x| x.1)) }
    fn CFURLHasDirectoryPath(r: Ref) -> u8 { pieces(&whole(r)).2.ends_with('/') as u8 }
    fn CFURLCreateCopyAppendingPathComponent(_a: usize, r: Ref, t: Ref, folder: u8) -> Ref { let u = whole(r); made(Url([u.trim_end_matches('/'), "/", &escape(string(t).as_bytes(), PATH), if folder != 0 { "/" } else { "" }].concat(), 0, 0)) }
    fn CFURLCreateCopyDeletingLastPathComponent(_a: usize, r: Ref) -> Ref { let u = whole(r); let u = u.trim_end_matches('/'); made(Url(u[..u.rfind('/').map_or(0, |i| i + 1)].into(), 0, 0)) }
    fn CFURLCreateStringByAddingPercentEscapes(_a: usize, t: Ref, leave: Ref, also: Ref, _c: u32) -> Ref { let (leave, also) = (string(leave), string(also)); let ok: Vec<u8> = PATH.iter().chain(b"?#%").chain(leave.as_bytes()).copied().filter(|c| !also.as_bytes().contains(c)).filter(|&c| c != b'%' || leave.contains('%')).collect(); new(&escape(string(t).as_bytes(), &ok)) }
    fn CFURLCreateStringByReplacingPercentEscapes(_a: usize, t: Ref, _keep: Ref) -> Ref { new(&String::from_utf8_lossy(&unescape(&string(t)))) }
}
variadic! { CFStringCreateWithFormat 3 made_format; CFStringAppendFormat 3 append_format; }
unsafe extern "C" fn made_format(a: usize, o: Ref, f: Ref, va: fmt::Va) -> Ref { CFStringCreateWithFormatAndArguments(a, o, f, va) }
unsafe extern "C" fn append_format(r: Ref, o: Ref, f: Ref, va: fmt::Va) { CFStringAppendFormatAndArguments(r, o, f, va) }

// SystemConfiguration: nessun proxy.
c! {
    fn SCDynamicStoreCopyProxies(_s: Ref) -> Ref { made(Dict(Map::new(usual(), usual()))) }
    fn CFNetworkCopySystemProxySettings() -> Ref { SCDynamicStoreCopyProxies(0) }
    fn CFLocaleCopyAvailableLocaleIdentifiers() -> Ref { made(List([new(&lang())].into(), usual())) }
    fn SCDynamicStoreCopyProxiesWithOptions(_s: Ref, _o: Ref) -> Ref { SCDynamicStoreCopyProxies(0) }
    // Chi vuole sapere quando la rete cambia si registra, e non lo chiama nessuno.
    fn SCDynamicStoreCreate(_a: usize, _n: Ref, _f: usize, _c: usize) -> Ref { made(Dict(Map::new(usual(), usual()))) } fn SCDynamicStoreCopyValue(_s: Ref, _k: Ref) -> Ref { 0 } fn SCDynamicStoreSetNotificationKeys(_s: Ref, _k: Ref, _p: Ref) -> u8 { 1 } fn SCDynamicStoreSetDispatchQueue(_s: Ref, _q: Ref) -> u8 { 1 } fn SCDynamicStoreCreateRunLoopSource(_a: usize, _s: Ref, _o: isize) -> Ref { 0 }
    fn SCDynamicStoreKeyCreateNetworkInterfaceEntity(_a: usize, d: Ref, i: Ref, e: Ref) -> Ref { new(&[&string(d), "/Network/Interface/", &string(i), "/", &string(e)].concat()) }
}
names! {
    kSCPropNetProxiesExceptionsList "ExceptionsList"; kSCPropNetProxiesExcludeSimpleHostnames "ExcludeSimpleHostnames"; kSCPropNetProxiesFTPEnable "FTPEnable"; kSCPropNetProxiesFTPPort "FTPPort"; kSCPropNetProxiesFTPProxy "FTPProxy";
    kSCPropNetProxiesGopherEnable "GopherEnable"; kSCPropNetProxiesGopherPort "GopherPort"; kSCPropNetProxiesGopherProxy "GopherProxy"; kSCPropNetProxiesHTTPEnable "HTTPEnable"; kSCPropNetProxiesHTTPPort "HTTPPort"; kSCPropNetProxiesHTTPProxy "HTTPProxy";
    kSCPropNetProxiesHTTPSEnable "HTTPSEnable"; kSCPropNetProxiesHTTPSPort "HTTPSPort"; kSCPropNetProxiesHTTPSProxy "HTTPSProxy"; kSCPropNetProxiesSOCKSEnable "SOCKSEnable"; kSCPropNetProxiesSOCKSPort "SOCKSPort"; kSCPropNetProxiesSOCKSProxy "SOCKSProxy";
    kSCPropNetProxiesProxyAutoConfigEnable "ProxyAutoConfigEnable"; kSCPropNetProxiesProxyAutoConfigURLString "ProxyAutoConfigURLString";
}
