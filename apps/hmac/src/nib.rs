//! Le finestre disegnate da chi ha scritto il programma: i file `.nib` (`NIBArchive`) e gli archivi a chiavi dei `plist` (`NSKeyedUnarchiver`)
//! diventano lo stesso elenco di pezzi, e chi li legge (`NSCoder`) è uno solo. Il formato è quello descritto da chi lo ha studiato in pubblico.
use crate::app::NSApp;
use crate::cf::{self, data, made, string, Body::*, Range};
use crate::coll::{field, keep, listing, things};
use crate::folder::NSBundle;
use crate::found::{auto, int, number, real, words, Point, Rect, Size};
use crate::objc::*;
use crate::view::{perform, responds, win, NSResponder};
use crate::*;
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

/// Un valore: `At` è un altro pezzo dell'archivio, `Leaf` una cosa già fatta (nei `plist` anche i rimandi arrivano come numeri).
enum Val { Int(i64), Real(f64), Bytes(Vec<u8>), Nil, At(usize), Leaf(Ref) }
#[derive(Default)]
struct Node { class: String, keys: Vec<(u32, Val)>, leaf: Ref }
/// L'archivio e a che punto è la lettura: `made` quello che c'è già, `at` il pezzo che si sta leggendo, `tables` da dove vengono le parole tradotte.
#[derive(Default)]
pub struct Tape { nodes: Vec<Node>, names: BTreeMap<String, u32>, made: Vec<Option<Ref>>, at: Vec<usize>, pub pack: Ref, table: String, woken: Vec<Ref>, swaps: Vec<(String, Ref)>, del: Ref, error: bool }
impl Drop for Tape { fn drop(&mut self) { unsafe { for r in self.made.drain(..).flatten() { objc_release(r); } for n in self.nodes.drain(..) { objc_release(n.leaf); for (_, v) in n.keys { if let Val::Leaf(r) = v { objc_release(r); } } } } } }

/// I numeri corti dell'archivio: sette bit per volta, dal basso; il bit alto dice che è l'ultimo.
fn short(b: &[u8], at: &mut usize) -> Option<usize> { let (mut v, mut s) = (0, 0); loop { let c = *b.get(*at)?; *at += 1; v |= ((c & 127) as usize) << s; if c & 128 != 0 { return Some(v); } s += 7; if s > 56 { return None; } } }
fn nib(b: &[u8]) -> Option<Tape> {
    let head = |i: usize| b.get(10 + i * 4..14 + i * 4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]) as usize);
    if !b.starts_with(b"NIBArchive") { return None; }
    let take = |p: &mut usize, n: usize| { let r = b.get(*p..p.checked_add(n)?)?; *p += n; Some(r) };
    let mut t = Tape::default();
    let mut p = head(9)?;
    let mut classes = Vec::new();
    for _ in 0..head(8)? { let n = short(b, &mut p)?; let more = short(b, &mut p)?; take(&mut p, more.checked_mul(4)?)?; classes.push(String::from_utf8_lossy(take(&mut p, n)?).trim_end_matches('\0').into()); }
    p = head(5)?;
    for i in 0..head(4)? { let n = short(b, &mut p)?; t.names.insert(String::from_utf8_lossy(take(&mut p, n)?).into_owned(), i as u32); }
    p = head(7)?;
    let mut vals = Vec::new();
    for _ in 0..head(6)? {
        let k = short(b, &mut p)? as u32;
        let kind = take(&mut p, 1)?[0];
        let num = |p: &mut usize, n: usize| take(p, n).map(|c| c.iter().rev().fold(0u64, |v, &c| v << 8 | c as u64));
        vals.push(Some((k, match kind { 0 => Val::Int(num(&mut p, 1)? as i8 as i64), 1 => Val::Int(num(&mut p, 2)? as i16 as i64), 2 => Val::Int(num(&mut p, 4)? as i32 as i64), 3 => Val::Int(num(&mut p, 8)? as i64), 4 => Val::Int(0), 5 => Val::Int(1), 6 => Val::Real(f32::from_bits(num(&mut p, 4)? as u32) as f64), 7 => Val::Real(f64::from_bits(num(&mut p, 8)?)), 8 => { let n = short(b, &mut p)?; Val::Bytes(take(&mut p, n)?.to_vec()) } 9 => Val::Nil, 10 => Val::At(num(&mut p, 4)? as usize), _ => return None })));
    }
    p = head(3)?;
    for _ in 0..head(2)? { let (c, from, n) = (short(b, &mut p)?, short(b, &mut p)?, short(b, &mut p)?); let c: &String = classes.get(c)?; t.nodes.push(Node { class: c.clone(), keys: vals.get_mut(from..from.checked_add(n)?)?.iter_mut().filter_map(|v| v.take()).collect(), leaf: 0 }); }
    t.made = t.nodes.iter().map(|_| None).collect();
    Some(t)
}
/// Un archivio a chiavi: `$objects` sono i pezzi, `$top` diventa l'ultimo.
unsafe fn keyed(b: &[u8]) -> Option<Tape> {
    let r = plist::parse(b)?;
    let t = keyed_from(r);
    cf::CFRelease(r);
    t
}
unsafe fn keyed_from(r: Ref) -> Option<Tape> {
    let (all, top) = (coll::at(r, "$objects"), coll::at(r, "$top"));
    if !matches!(cf::body(all), List(..)) || !matches!(cf::body(top), Dict(_)) { return None; }
    let mut t = Tape::default();
    let v = things(all);
    for &o in v.iter().chain([&top]) {
        let mut n = Node::default();
        let class = if let Dict(_) = cf::body(o) { link(coll::at(o, "$class")).and_then(|i| v.get(i)) } else { None };
        if class.is_some() || o == top { n.class = class.map_or(String::new(), |&c| string(coll::at(c, "$classname"))); for k in things(o) { let i = t.names.len() as u32; let i = *t.names.entry(string(k)).or_insert(i); n.keys.push((i, Val::Leaf(cf::held(cf::CFDictionaryGetValue(o, k))))); } } else { n.leaf = cf::held(o); }
        t.nodes.push(n);
    }
    t.made = t.nodes.iter().map(|_| None).collect();
    t.at.push(t.nodes.len() - 1);
    Some(t)
}
/// Un rimando dentro un `plist`: un numero, o un dizionario con quel numero se è scritto in XML.
unsafe fn link(r: Ref) -> Option<usize> { match cf::body(r) { Int(i, _) => Some(*i as usize), Dict(_) => { let u = coll::at(r, "CF$UID"); if let Int(i, _) = cf::body(u) { Some(*i as usize) } else { None } } _ => None } }

/// Le classi dei comandi che una vista tiene dentro: la vista le legge da sé (`knobs.rs`).
pub unsafe fn tape<'a>(c: Ref) -> &'a mut Tape { state::<Tape>(c, 1) }
unsafe extern "C" fn gone_tape(c: Ref) { lose::<Tape>(c, 1) }
/// Chi legge, col pezzo di adesso: così ogni vista prende il suo.
#[derive(Clone, Copy)]
pub struct Reader(pub Ref);
impl Reader {
    unsafe fn t<'a>(self) -> &'a mut Tape { tape(self.0) }
    unsafe fn val<'a>(self, k: &str) -> Option<&'a Val> { let t = self.t(); let i = *t.names.get(k)?; t.nodes.get(*t.at.last()?)?.keys.iter().find(|e| e.0 == i).map(|e| &e.1) }
    unsafe fn step(self, v: &Val) -> Option<usize> { match v { Val::At(i) => Some(*i), Val::Leaf(r) => link(*r), _ => None } }
    pub unsafe fn has(self, k: &str) -> bool { self.val(k).is_some() }
    pub unsafe fn int(self, k: &str) -> i64 { match self.val(k) { Some(Val::Int(i)) => *i, Some(Val::Real(f)) => *f as i64, Some(Val::Leaf(r)) => int(*r), _ => 0 } }
    pub unsafe fn real(self, k: &str) -> f64 { match self.val(k) { Some(Val::Int(i)) => *i as f64, Some(Val::Real(f)) => *f, Some(Val::Leaf(r)) => real(*r), _ => 0.0 } }
    pub unsafe fn on(self, k: &str) -> bool { self.int(k) != 0 }
    pub unsafe fn or(self, k: &str, d: f64) -> f64 { if self.has(k) { self.real(k) } else { d } }
    /// L'oggetto con quel nome, tenuto dall'archivio.
    pub unsafe fn get(self, k: &str) -> Ref { match self.val(k) { Some(Val::Bytes(b)) => auto(made(Data(b.clone()))), Some(Val::Int(i)) => number(*i), Some(Val::Real(f)) => auto(made(Real(*f, 6))), Some(v) => match self.step(v) { Some(i) => self.make(i), None => if let Val::Leaf(r) = v { *r } else { 0 } }, None => 0 } }
    pub unsafe fn text(self, k: &str) -> Option<String> { let r = self.get(k); (r != 0).then(|| string(r)) }
    /// I numeri dentro un testo come `{{1, 2}, {3, 4}}`.
    pub unsafe fn nums<const N: usize>(self, k: &str) -> Option<[f64; N]> { let v = match self.val(k)? { Val::Bytes(b) => numbers(&String::from_utf8_lossy(b)), _ => numbers(&self.text(k)?) }; let mut o = [0.0; N]; if v.len() < N { return None; } o.copy_from_slice(&v[..N]); Some(o) }
    pub unsafe fn list(self, k: &str) -> Vec<Ref> { things(self.get(k)) }
    /// Il pezzo a cui porta un nome, e di che classe è, senza farlo.
    pub unsafe fn peek(self, k: &str) -> Option<(usize, String)> { let i = self.step(self.val(k)?)?; let n = self.t().nodes.get(i)?; Some((i, n.class.clone())) }
    /// I pezzi di un elenco, senza farli: nei due modi in cui è scritto.
    unsafe fn steps(self, k: &str) -> Vec<usize> {
        let Some((i, _)) = self.peek(k) else { return Vec::new() };
        self.inside(i, || { if let Some(Val::Leaf(l)) = self.val("NS.objects") { return things(*l).into_iter().map(|x| link(x).unwrap_or(0)).collect(); } let t = self.t(); let k = *t.names.get("UINibEncoderEmptyKey").unwrap_or(&u32::MAX); t.nodes[i].keys.iter().filter(|e| e.0 == k).map(|e| self.step(&e.1).unwrap_or(usize::MAX)).collect() })
    }
    /// Legge dentro un altro pezzo.
    pub unsafe fn inside<T>(self, i: usize, f: impl FnOnce() -> T) -> T { self.t().at.push(i); let r = f(); self.t().at.pop(); r }
    /// Da adesso quel pezzo è `o`.
    pub unsafe fn is(self, i: usize, o: Ref) { let old = self.t().made[i].replace(objc_retain(o)); if let Some(o) = old { objc_release(o); } }
    pub unsafe fn known(self, i: usize) -> Option<Ref> { self.t().made.get(i).copied().flatten() }
    /// Le parole di un pezzo, tradotte se c'è la traduzione.
    unsafe fn said(self, t: String) -> Ref {
        let (k, p) = (self.text("NSKey"), self.t().pack);
        if let (Some(k), true) = (k, p != 0 && !self.t().table.is_empty()) { let k = words(&k); let r = send!(p, "localizedStringForKey:value:table:", k, words("\u{1}"), words(&self.t().table)); if string(r) != "\u{1}" { return r; } }
        words(&t)
    }
    unsafe fn bytes<'a>(self, k: &str) -> &'a [u8] { match self.val(k) { Some(Val::Bytes(b)) => b, Some(Val::Leaf(r)) => data(*r), _ => &[] } }
    /// Gli oggetti di un elenco, qualunque sia il modo in cui è scritto; `keys`: le chiavi di un dizionario.
    unsafe fn items(self, keys: bool) -> Vec<Ref> {
        if self.has("NS.objects") { let l = self.val(if keys { "NS.keys" } else { "NS.objects" }); return match l { Some(Val::Leaf(l)) => things(*l).into_iter().map(|x| link(x).map_or(0, |i| self.make(i))).collect(), _ => Vec::new() }; }
        let t = self.t();
        let (Some(&k), Some(&at)) = (t.names.get("UINibEncoderEmptyKey"), t.at.last()) else { return Vec::new() };
        let v: Vec<usize> = t.nodes[at].keys.iter().enumerate().filter(|e| e.1.0 == k).map(|e| e.0).collect();
        v.into_iter().map(|i| match &tape(self.0).nodes[at].keys[i].1 { Val::At(i) => self.make(*i), Val::Int(i) => number(*i), Val::Real(f) => auto(made(Real(*f, 6))), Val::Bytes(b) => auto(made(Data(b.clone()))), _ => 0 }).collect()
    }
    /// Fa il pezzo `i`, o dà quello già fatto.
    pub unsafe fn make(self, i: usize) -> Ref {
        let t = self.t();
        match t.made.get(i) { None => return 0, Some(Some(o)) => return *o, _ => {} }
        if t.at.len() > 400 { return 0; }
        let n = &t.nodes[i];
        if n.class.is_empty() { let r = n.leaf; return if matches!(cf::body(r), Text(..)) && string(r) == "$null" { 0 } else { r }; }
        let c = n.class.clone();
        let o = self.inside(i, || self.read(i, &c));
        let t = self.t();
        if t.made[i] != Some(o) { let old = t.made[i].replace(objc_retain(o)); if let Some(o) = old { objc_release(o); } }
        o
    }
    /// Una cosa sola di una certa classe, col suo `initWithCoder:`.
    unsafe fn born(self, i: usize, class: Ref) -> Ref {
        let o = send!(class, "alloc");
        if o == 0 { return 0; }
        // Chi la contiene può volerla mentre la si legge.
        self.t().made[i] = Some(objc_retain(o));
        let n = if responds(o, sel!("initWithCoder:")) { send!(o, "initWithCoder:", self.0) } else { send!(o, "init") };
        let n = if n != 0 { send!(n, "awakeAfterUsingCoder:", self.0) } else { 0 };
        if n != o { objc_release(self.t().made[i].replace(objc_retain(n)).unwrap_or(0)); }
        if n != 0 { self.t().woken.push(n); }
        auto(n)
    }
    unsafe fn class(self, n: &str) -> Ref { if let Some(s) = self.t().swaps.iter().find(|s| s.0 == n) { return s.1; } named(n.as_bytes()) as Ref }
    unsafe fn read(self, i: usize, c: &str) -> Ref {
        let list = |k: &'static Pair| auto(send!(send!(k as *const Pair as Ref, "alloc"), "initWithArray:", listing(self.items(false).into_iter().filter(|x| *x != 0))));
        match c {
            "NSString" | "NSMutableString" | "NSLocalizableString" => { let t = if self.has("NS.bytes") { String::from_utf8_lossy(self.bytes("NS.bytes")).into_owned() } else { self.text("NS.string").unwrap_or_default() }; let s = self.said(t); if c == "NSMutableString" { auto(send!(s, "mutableCopy")) } else { s } }
            "NSArray" => list(&coll::NSArray), "NSMutableArray" => list(&coll::NSMutableArray), "NSSet" => list(&coll::NSSet), "NSMutableSet" => list(&coll::NSMutableSet), "NSOrderedSet" | "NSMutableOrderedSet" => { let l = list(&coll::NSArray); send!(self.class(c), "orderedSetWithArray:", l) }
            "NSDictionary" | "NSMutableDictionary" => {
                let v = self.items(false);
                let (k, v) = if self.has("NS.objects") { (self.items(true), v) } else { (v.iter().step_by(2).copied().collect(), v.iter().skip(1).step_by(2).copied().collect::<Vec<_>>()) };
                let d = auto(coll::empty_map());
                for (k, v) in k.into_iter().zip(v) { if k != 0 && v != 0 { cf::CFDictionarySetValue(d, k, v); } }
                d
            }
            "NSNumber" | "NSDecimalNumber" => if self.has("NS.boolval") { if self.on("NS.boolval") { cf::kCFBooleanTrue as Ref } else { cf::kCFBooleanFalse as Ref } } else if self.has("NS.dblval") { auto(made(Real(self.real("NS.dblval"), 6))) } else { number(self.int("NS.intval")) },
            "NSDecimalNumberPlaceholder" => { let m = self.bytes("NS.mantissa").iter().rev().skip(8).fold(0u64, |v, &c| v << 8 | c as u64) as f64; let v = m * libm::pow(10.0, self.real("NS.exponent")); auto(made(Real(if self.on("NS.negative") { -v } else { v }, 6))) }
            "NSData" | "NSMutableData" => auto(made(Data(self.bytes(if self.has("NS.bytes") { "NS.bytes" } else { "NS.data" }).to_vec()))),
            "NSDate" => auto(made(Date(self.real("NS.time")))), "NSNull" => cf::kCFNull as Ref,
            "NSURL" => { let b = self.get("NS.base"); send!(&raw const found::NSURL as Ref, "URLWithString:relativeToURL:", self.get("NS.relative"), b) }
            "NSUUID" => { let b = self.bytes("NS.uuidbytes"); let mut u = [0; 16]; if b.len() == 16 { u.copy_from_slice(b); } auto(made(Uuid(u))) }
            "NSValue" => { let c = &raw const found::NSValue as Ref; let v = |k: &str| self.nums::<4>(k).unwrap_or_default(); match self.int("NS.special") {
                1 => { let [x, y] = self.nums("NS.pointval").unwrap_or_default(); send!(c, "valueWithPoint:", Point { x, y }) } 2 => { let [w, h] = self.nums("NS.sizeval").unwrap_or_default(); send!(c, "valueWithSize:", Size { w, h }) }
                3 => { let [x, y, w, h] = v("NS.rectval"); send!(c, "valueWithRect:", quartz::rect(x, y, w, h)) } 4 => send!(c, "valueWithRange:", Range { at: self.int("NS.rangeval.location") as isize, n: self.int("NS.rangeval.length") as isize }), _ => 0 } }
            "NSIndexSet" | "NSMutableIndexSet" => { let s = auto(coll::NSIndexSet_new()); if self.has("NSLocation") { send!(s, "addIndexesInRange:", Range { at: self.int("NSLocation") as isize, n: self.int("NSLength").max(1) as isize } => ()) } s }
            "NSColor" => self.color(), "NSFont" => self.font(), "NSAttributedString" | "NSMutableAttributedString" | "NSTextStorage" => self.rich(c),
            "NSCustomResource" => { let n = self.get("NSResourceName"); if self.text("NSClassName").as_deref() == Some("NSImage") && n != 0 { let c = &raw const paint::NSImage as Ref; if self.text("NSCatalogName").as_deref() == Some("system") { send!(c, "imageWithSystemSymbolName:accessibilityDescription:", n, 0usize) } else { send!(c, "imageNamed:", n) } } else { 0 } }
            "NSCustomObject" => { let n = self.text("NSClassName").unwrap_or_default(); match &*n { "NSApplication" => send!(&raw const app::NSApplication as Ref, "sharedApplication"), "FirstResponder" | "" => 0, _ => { let k = self.class(&n); if k == 0 { say!("hmac: {n}: non c'è questa classe\n"); return 0; } let o = auto(send!(k, "new")); if o != 0 { self.t().woken.push(o); } o } } }
            "NSCustomView" => { let n = self.text("NSClassName").unwrap_or_default(); let k = match self.class(&n) { 0 => &raw const view::NSView as Ref, k => k }; let o = auto(send!(send!(k, "alloc"), "initWithFrame:", view::framed(self))); if o != 0 { self.is(i, o); view::from(o, self); self.t().woken.push(o); } o }
            // Una classe del programma al posto di quella che ha disegnato l'editor.
            "NSClassSwapper" => { let k = self.text("NSClassName").map_or(0, |n| self.class(&n)); let k = if k == 0 { self.text("NSOriginalClassName").map_or(0, |n| self.class(&n)) } else { k }; self.born(i, k) }
            "NSWindowTemplate" => self.window(i),
            "NSIBObjectData" | "IBClassReference" => 0,
            _ => { let k = self.class(c); if k == 0 { return 0; } if knobs::is_cell(k) { if let Some((v, _)) = self.peek("NSControlView") { if self.known(v).is_none() { self.make(v); if let Some(o) = self.known(i) { return o; } } } } self.born(i, k) }
        }
    }
    /// Un testo coi suoi pezzi: di ognuno quanto è lungo e quali attributi ha, a gruppi di sette bit.
    unsafe fn rich(self, c: &str) -> Ref {
        let t = self.get("NSString");
        let k = match c { "NSTextStorage" => &raw const write::NSTextStorage as Ref, "NSMutableAttributedString" => &raw const text::NSMutableAttributedString as Ref, _ => &raw const text::NSAttributedString as Ref };
        let d = self.get("NSAttributes");
        let o = auto(send!(send!(k, "alloc"), "initWithString:attributes:", if t == 0 { words("") } else { t }, if is_kind(d, &coll::NSDictionary.class) { d } else { 0 }));
        if !is_kind(d, &coll::NSArray.class) { return o; }
        let m = send!(send!(&raw const text::NSMutableAttributedString as Ref, "alloc"), "initWithAttributedString:", o);
        let (v, b) = (things(d), self.bytes("NSAttributeInfo"));
        let mut i = 0;
        let mut num = || { let (mut n, mut s) = (0usize, 0); while let Some(&c) = b.get(i) { i += 1; n |= ((c & 127) as usize) << s; s += 7; if c & 128 == 0 { break; } } n };
        let (mut at, all) = (0, send!(m, "length"));
        while at < all { let (n, k) = (num().max(1), num()); if let Some(&d) = v.get(k) { send!(m, "setAttributes:range:", d, Range { at: at as isize, n: n.min(all - at) as isize } => ()); } at += n; }
        auto(send!(send!(k, "alloc"), "initWithAttributedString:", auto(m)))
    }
    unsafe fn color(self) -> Ref {
        let c = &raw const paint::NSColor as Ref;
        let v = |k: &str| numbers(&String::from_utf8_lossy(self.bytes(k)));
        let g = |v: &[f64], i: usize| v.get(i).copied().unwrap_or(if i == 0 { 0.0 } else { 1.0 });
        match self.int("NSColorSpace") {
            1 | 2 => { let v = v("NSRGB"); send!(c, "colorWithSRGBRed:green:blue:alpha:", g(&v, 0), v.get(1).copied().unwrap_or(0.0), v.get(2).copied().unwrap_or(0.0), g(&v, 3)) }
            3 | 4 => { let v = v("NSWhite"); send!(c, "colorWithCalibratedWhite:alpha:", g(&v, 0), g(&v, 1)) }
            5 => { let v = v("NSCMYK"); let k = |i: usize| (1.0 - v.get(i).copied().unwrap_or(0.0)) * (1.0 - v.get(3).copied().unwrap_or(0.0)); send!(c, "colorWithSRGBRed:green:blue:alpha:", k(0), k(1), k(2), g(&v, 4)) }
            _ => { let n = self.text("NSColorName").unwrap_or_default(); let s = sel([&*n, "\0"].concat().as_bytes().to_vec().leak().as_ptr()); if n.ends_with("Color") && responds(c, s) { perform(c, s, 0) } else { self.get("NSColor") } }
        }
    }
    unsafe fn font(self) -> Ref {
        let c = &raw const text::NSFont as Ref;
        let (n, s) = (self.text("NSName").unwrap_or_default(), self.real("NSSize"));
        if n.starts_with('.') || n.is_empty() { return if n.contains("Bold") || n.contains("Emph") || n.contains("Heavy") { send!(c, "boldSystemFontOfSize:", s) } else { send!(c, "systemFontOfSize:", s) }; }
        match send!(c, "fontWithName:size:", words(&n), s) { 0 if n.contains("Bold") => send!(c, "boldSystemFontOfSize:", s), 0 => send!(c, "systemFontOfSize:", s), f => f }
    }
    unsafe fn window(self, i: usize) -> Ref {
        let k = match self.text("NSWindowClass").map_or(0, |n| self.class(&n)) { 0 => &raw const view::NSWindow as Ref, k => k };
        let ([x, y, w, h], flags) = (self.nums("NSWindowRect").unwrap_or([0.0, 0.0, 100.0, 100.0]), self.int("NSWTFlags"));
        let o = auto(send!(send!(k, "alloc"), "initWithContentRect:styleMask:backing:defer:", quartz::rect(x, y, w, h), self.int("NSWindowStyleMask") as usize, 2usize, true));
        if o == 0 { return 0; }
        self.is(i, o);
        send!(o, "setReleasedWhenClosed:", flags & 0x4000_0000 == 0 => ());
        if flags & 0x8000_0000 != 0 { send!(o, "setHidesOnDeactivate:", true => ()); }
        let t = self.get("NSWindowTitle");
        send!(o, "setTitle:", if t == 0 { words("") } else { t } => ());
        if let Some([w, h]) = self.nums("NSWindowContentMinSize") { if w + h > 0.0 { send!(o, "setContentMinSize:", Size { w, h } => ()); } } else if let Some([w, h]) = self.nums("NSMinSize") { send!(o, "setMinSize:", Size { w, h } => ()); }
        if let Some([w, h]) = self.nums("NSWindowContentMaxSize") { if w > 0.0 { send!(o, "setContentMaxSize:", Size { w, h } => ()); } }
        if self.has("NSUserInterfaceItemIdentifier") { let n = self.get("NSUserInterfaceItemIdentifier"); if n != 0 { send!(o, "setIdentifier:", n => ()); } }
        let v = self.get("NSWindowView");
        if v != 0 { send!(o, "setContentView:", v => ()); }
        let b = self.get("NSToolbar");
        if b != 0 { send!(o, "setToolbar:", b => ()); }
        let n = self.get("NSFrameAutosaveName");
        if n != 0 { send!(o, "setFrameAutosaveName:", n => bool); }
        win(o).drawn = true;
        self.t().woken.push(o);
        o
    }
    /// Mette in piedi un `.nib`: fa tutti i pezzi, li collega e li sveglia. Dà le cose che non stanno dentro altre.
    unsafe fn build(self, owner: Ref) -> Option<Vec<Ref>> {
        if self.t().at.is_empty() { self.t().at.push(0); }
        let (root, _) = self.peek("IB.objectdata").or_else(|| self.peek("IB.objectdata.0"))?;
        self.inside(root, || {
            let me = self.peek("NSRoot")?.0;
            self.t().made[me] = Some(objc_retain(owner));
            let shown = self.list("NSVisibleWindows");
            let all: Vec<Ref> = self.steps("NSObjectsKeys").into_iter().map(|i| self.make(i)).collect();
            let ups: Vec<Ref> = self.steps("NSObjectsValues").into_iter().map(|i| self.make(i)).collect();
            let ties = self.steps("NSConnections");
            // I valori scritti dall'editor prima dei collegamenti, che possono già farli usare.
            for &l in &ties { self.inside(l, || if tape(self.0).nodes[l].class.ends_with("RuntimeAttributesConnector") { let o = self.get("NSObject"); for (v, k) in self.list("NSValues").into_iter().zip(self.list("NSKeyPaths")) { if o != 0 { send!(o, "setValue:forKeyPath:", if v == cf::kCFNull as Ref { 0 } else { v }, k => ()); } } }); }
            for &l in &ties { self.inside(l, || self.tie(&tape(self.0).nodes[l].class)); }
            let mut woken: Vec<Ref> = core::mem::take(&mut self.t().woken);
            if owner != 0 && owner != NSApp { woken.push(owner); }
            for &o in &woken { objc_retain(o); }
            for &o in &woken { if responds(o, sel!("awakeFromNib")) { send!(o, "awakeFromNib" => ()); } }
            for &o in &woken { objc_autorelease(o); }
            for w in shown { if is_kind(w, &view::NSWindow.class) { send!(w, "makeKeyAndOrderFront:", 0usize => ()); } }
            Some(all.into_iter().zip(ups).filter(|&(o, up)| o != 0 && o != owner && (up == owner || up == 0)).map(|e| e.0).collect())
        })
    }
    unsafe fn tie(self, class: &str) {
        let (from, to) = (self.get("NSSource"), self.get("NSDestination"));
        let label = self.text("NSLabel").unwrap_or_default();
        if class.ends_with("OutletConnector") && !class.contains("Collection") { if from != 0 && !label.is_empty() { outlet(from, &label, to); } }
        else if class.ends_with("ControlConnector") || class.ends_with("ActionConnector") { if from != 0 && responds(from, sel!("setAction:")) { send!(from, "setTarget:", to => ()); send!(from, "setAction:", named_sel(&label) => ()); } }
        else if class.ends_with("BindingConnector") { let (n, p) = (self.get("NSBinding"), self.get("NSKeyPath")); if from != 0 && n != 0 { send!(from, "bind:toObject:withKeyPath:options:", n, to, p, self.get("NSOptions") => ()); } }
        else if class.ends_with("HelpConnector") && to != 0 && responds(to, sel!("setToolTip:")) { send!(to, "setToolTip:", self.get("NSMarker") => ()); }
    }
}
pub unsafe fn named_sel(t: &str) -> Sel { if t.is_empty() { 0 } else { runtime::sel_registerName([t, "\0"].concat().as_ptr()) } }
unsafe fn named(n: &[u8]) -> usize { runtime::objc_lookUpClass([n, b"\0"].concat().as_ptr()) as usize }
fn numbers(t: &str) -> Vec<f64> { t.split(|c: char| !(c.is_ascii_digit() || ".-+eE".contains(c))).filter_map(|p| p.parse().ok()).collect() }
/// Un filo dall'oggetto alla sua cosa: col metodo se c'è, se no nel campo con quel nome.
unsafe fn outlet(o: Ref, k: &str, v: Ref) {
    let c = runtime::object_getClass(o) as *mut Class;
    let mut l = k.chars();
    let set = named_sel(&[&["set".into(), l.next().map_or(String::new(), |f| f.to_uppercase().collect())].concat(), l.as_str(), ":"].concat());
    if send!(o, "respondsToSelector:", set => bool) { perform(o, set, v); return; }
    for n in [k.into(), ["_", k].concat()] { let i = runtime::class_getInstanceVariable(c, [&*n, "\0"].concat().as_ptr()); if !i.is_null() { objc_storeStrong((o + *(*i).at as usize) as *mut Ref, v); return; } }
    say!("hmac: {} non ha «{k}»\n", name_of(o));
}
/// Legge un `.nib` del programma e lo mette in piedi.
pub unsafe fn load(b: &[u8], owner: Ref, pack: Ref, table: &str, tops: *mut Ref) -> bool {
    let Some(mut t) = nib(b).or_else(|| keyed(b)) else { say!("hmac: {table}.nib non si legge\n"); return false };
    (t.pack, t.table) = (pack, table.into());
    let c = notes::new(&NSKeyedUnarchiver);
    coll::write(c, 1, Box::into_raw(Box::new(t)) as usize);
    let r = Reader(c).build(owner);
    let ok = r.is_some();
    // Chi carica un `.nib` tiene le cose in cima: nessuno le lascia andare da solo.
    if let Some(v) = r { for &o in &v { objc_retain(o); } if !tops.is_null() { *tops = listing(v); } }
    objc_release(c);
    ok
}
/// Il file `nome.nib` di un pacchetto: un file solo, o una cartella con dentro quello a chiavi.
unsafe fn find(pack: Ref, n: &str) -> Option<Vec<u8>> { let n = n.trim_end_matches(".nib"); let p = send!(pack, "pathForResource:ofType:", words(n), words("nib")); if p == 0 { return None; } let p = string(p); folder::slurp(&p).or_else(|_| folder::slurp(&[&p, "/keyedobjects.nib"].concat())).ok() }
unsafe fn from_pack(pack: Ref, n: Ref, owner: Ref, tops: *mut Ref) -> bool { let t = string(n); match find(pack, &t) { Some(b) => load(&b, owner, pack, found::last(t.trim_end_matches(".nib")), tops), None => { say!("hmac: non c'è {t}.nib\n"); false } } }
/// Il primo `.nib` del programma, quello coi menu.
pub unsafe fn main_nib() { let p = folder::main_pack(); let n = send!(p, "objectForInfoDictionaryKey:", words("NSMainNibFile")); if n != 0 && !string(n).is_empty() { from_pack(p, n, NSApp, core::ptr::null_mut()); } }

more! { NSObject; - "awakeFromNib"(_o) {} - "prepareForInterfaceBuilder"(_o) {} - "awakeAfterUsingCoder:"(o, _c: Ref) -> Ref { o } - "classForCoder"(o) -> Ref { runtime::object_getClass(o) as Ref } - "classForKeyedArchiver"(o) -> Ref { runtime::object_getClass(o) as Ref } - "replacementObjectForCoder:"(o, _c: Ref) -> Ref { o } - "replacementObjectForKeyedArchiver:"(o, _c: Ref) -> Ref { o } + "classFallbacksForKeyedArchiver"(_c) -> Ref { listing([]) } }
more! { NSBundle;
    + "loadNibNamed:owner:"(_c, n: Ref, o: Ref) -> bool { let mut p = folder::main_pack(); if o != 0 { let q = send!(&raw const NSBundle as Ref, "bundleForClass:", runtime::object_getClass(o) as Ref); if q != 0 && find(q, &string(n)).is_some() { p = q; } } from_pack(p, n, o, core::ptr::null_mut()) } + "loadNibFile:externalNameTable:withZone:"(_c, f: Ref, d: Ref, _z: usize) -> bool { let t = string(f); match folder::slurp(&t) { Ok(b) => load(&b, coll::at(d, "NSOwner"), folder::main_pack(), found::cut_ext(found::last(&t)).0, core::ptr::null_mut()), Err(_) => false } }
    - "loadNibNamed:owner:topLevelObjects:"(o, n: Ref, w: Ref, t: *mut Ref) -> bool { from_pack(o, n, w, t) } - "loadNibFile:externalNameTable:withZone:"(_o, f: Ref, d: Ref, z: usize) -> bool { send!(&raw const NSBundle as Ref, "loadNibFile:externalNameTable:withZone:", f, d, z => bool) }
}
// Un `.nib` da usare più volte. Campi: 1 i byte, 2 il pacchetto, 3 il nome.
class! { NSNib: NSObject, 3 dies gone_nib;
    - "initWithNibNamed:bundle:"(o, n: Ref, p: Ref) -> Ref { let p = if p == 0 { folder::main_pack() } else { p }; let Some(b) = find(p, &string(n)) else { objc_release(o); return 0 }; coll::write(o, 1, made(Data(b))); coll::write(o, 2, p); keep(o, 3, n); o } - "initWithNibData:bundle:"(o, d: Ref, p: Ref) -> Ref { keep(o, 1, d); coll::write(o, 2, p); o } - "initWithContentsOfURL:"(o, u: Ref) -> Ref { keep(o, 1, send!(&raw const found::NSData as Ref, "dataWithContentsOfURL:", u)); o }
    - "initWithCoder:"(o, c: Ref) -> Ref { keep(o, 1, Reader(c).get("NSNibFileData")); coll::write(o, 2, tape(c).pack); keep(o, 3, words(&tape(c).table)); o } - "copyWithZone:"(o, _z: usize) -> Ref { objc_retain(o) }
    - "instantiateWithOwner:topLevelObjects:"(o, w: Ref, t: *mut Ref) -> bool { load(data(field(o, 1)), w, field(o, 2), &if field(o, 3) == 0 { String::new() } else { string(field(o, 3)) }, t) } - "instantiateNibWithOwner:topLevelObjects:"(o, w: Ref, t: *mut Ref) -> bool { send!(o, "instantiateWithOwner:topLevelObjects:", w, t => bool) }
}
unsafe extern "C" fn gone_nib(o: Ref) { for i in [1, 3] { objc_release(field(o, i)); } }

// Chi legge e chi scrive gli archivi. Campo 1: l'archivio da leggere; 2: quello da scrivere.
class! { NSCoder: NSObject, 2;
    - "allowsKeyedCoding"(_o) -> bool { true } - "requiresSecureCoding"(_o) -> bool { false } - "allowedClasses"(_o) -> Ref { 0 } - "systemVersion"(_o) -> u32 { 2000 } - "versionForClassName:"(_o, _n: Ref) -> isize { 0 } - "decodingFailurePolicy"(_o) -> isize { 0 } - "error"(_o) -> Ref { 0 } - "failWithError:"(_o, _e: Ref) {}
}
class! { NSKeyedUnarchiver: NSCoder, 0 dies gone_tape;
    + "unarchiveObjectWithData:"(_c, d: Ref) -> Ref { root(d, core::ptr::null_mut()) } + "unarchiveObjectWithFile:"(_c, f: Ref) -> Ref { match folder::slurp(&string(f)) { Ok(b) => root(auto(made(Data(b))), core::ptr::null_mut()), Err(_) => 0 } } + "unarchivedObjectOfClass:fromData:error:"(_c, k: Ref, d: Ref, e: *mut Ref) -> Ref { let r = root(d, e); if r != 0 && send!(r, "isKindOfClass:", k => bool) { r } else { 0 } } + "unarchivedObjectOfClasses:fromData:error:"(_c, _k: Ref, d: Ref, e: *mut Ref) -> Ref { root(d, e) } + "unarchiveTopLevelObjectWithData:error:"(_c, d: Ref, e: *mut Ref) -> Ref { root(d, e) } + "unarchivedArrayOfObjectsOfClass:fromData:error:"(_c, _k: Ref, d: Ref, e: *mut Ref) -> Ref { root(d, e) } + "unarchivedDictionaryWithKeysOfClass:objectsOfClass:fromData:error:"(_c, _k: Ref, _v: Ref, d: Ref, e: *mut Ref) -> Ref { root(d, e) } + "setClass:forClassName:"(_c, _k: Ref, _n: Ref) {}
    - "initForReadingWithData:"(o, d: Ref) -> Ref { match keyed(data(d)) { Some(t) => { coll::write(o, 1, Box::into_raw(Box::new(t)) as usize); o } None => { objc_release(o); 0 } } } - "initForReadingFromData:error:"(o, d: Ref, e: *mut Ref) -> Ref { let r = send!(o, "initForReadingWithData:", d); if r == 0 { bad(e); } r } - "finishDecoding"(_o) {} - "delegate"(o) -> Ref { tape(o).del } - "setDelegate:"(o, d: Ref) { tape(o).del = d } - "setClass:forClassName:"(o, k: Ref, n: Ref) { tape(o).swaps.push((string(n), k)) } - "classForClassName:"(o, n: Ref) -> Ref { let n = string(n); tape(o).swaps.iter().find(|s| s.0 == n).map_or(0, |s| s.1) } - "setRequiresSecureCoding:"(_o, _r: bool) {} - "setDecodingFailurePolicy:"(_o, _p: isize) {}
    - "containsValueForKey:"(o, k: Ref) -> bool { Reader(o).has(&string(k)) } - "decodeObjectForKey:"(o, k: Ref) -> Ref { Reader(o).get(&string(k)) } - "decodeObjectOfClass:forKey:"(o, c: Ref, k: Ref) -> Ref { let r = Reader(o).get(&string(k)); if r != 0 && send!(r, "isKindOfClass:", c => bool) { r } else { 0 } } - "decodeObjectOfClasses:forKey:"(o, _c: Ref, k: Ref) -> Ref { Reader(o).get(&string(k)) } - "decodeTopLevelObjectForKey:error:"(o, k: Ref, _e: *mut Ref) -> Ref { Reader(o).get(&string(k)) } - "decodePropertyListForKey:"(o, k: Ref) -> Ref { Reader(o).get(&string(k)) } - "decodeArrayOfObjectsOfClass:forKey:"(o, _c: Ref, k: Ref) -> Ref { Reader(o).get(&string(k)) }
    - "decodeBoolForKey:"(o, k: Ref) -> bool { Reader(o).on(&string(k)) } - "decodeIntForKey:"(o, k: Ref) -> i32 { Reader(o).int(&string(k)) as i32 } - "decodeInt32ForKey:"(o, k: Ref) -> i32 { Reader(o).int(&string(k)) as i32 } - "decodeInt64ForKey:"(o, k: Ref) -> i64 { Reader(o).int(&string(k)) } - "decodeIntegerForKey:"(o, k: Ref) -> isize { Reader(o).int(&string(k)) as isize } - "decodeDoubleForKey:"(o, k: Ref) -> f64 { Reader(o).real(&string(k)) } - "decodeFloatForKey:"(o, k: Ref) -> f32 { Reader(o).real(&string(k)) as f32 }
    - "decodeBytesForKey:returnedLength:"(o, k: Ref, n: *mut usize) -> *const u8 { let b = Reader(o).bytes(&string(k)); if !n.is_null() { *n = b.len(); } if b.is_empty() { core::ptr::null() } else { b.as_ptr() } } - "decodePointForKey:"(o, k: Ref) -> Point { let [x, y] = Reader(o).nums(&string(k)).unwrap_or_default(); Point { x, y } } - "decodeSizeForKey:"(o, k: Ref) -> Size { let [w, h] = Reader(o).nums(&string(k)).unwrap_or_default(); Size { w, h } } - "decodeRectForKey:"(o, k: Ref) -> Rect { let [x, y, w, h] = Reader(o).nums(&string(k)).unwrap_or_default(); quartz::rect(x, y, w, h) }
}
unsafe fn bad(e: *mut Ref) { if !e.is_null() { *e = send!(&raw const found::NSError as Ref, "errorWithDomain:code:userInfo:", words("NSCocoaErrorDomain"), 4864isize, 0usize); } }
unsafe fn root(d: Ref, e: *mut Ref) -> Ref {
    if d == 0 { return 0; }
    let c = send!(send!(&raw const NSKeyedUnarchiver as Ref, "alloc"), "initForReadingWithData:", d);
    if c == 0 { bad(e); return 0; }
    let r = auto(objc_retain(Reader(c).get("root")));
    objc_release(c);
    r
}

/// Quello che si scrive: gli oggetti già visti, i loro pezzi, e in quale si sta scrivendo.
#[derive(Default)]
struct Pen { seen: Vec<Ref>, nodes: Vec<Ref>, at: Vec<Ref>, out: Ref }
unsafe fn pen<'a>(o: Ref) -> &'a mut Pen { let p = state::<Pen>(o, 2); if p.at.is_empty() { p.at.push(cf::made(Dict(cf::Map::new(cf::usual(), cf::usual())))); p.nodes.push(cf::new("$null")); p.seen.push(0); } p }
unsafe extern "C" fn gone_pen(o: Ref) { let p = pen(o); for r in p.nodes.drain(..).chain(p.at.drain(..1)).chain(p.seen.drain(..)) { objc_release(r); } objc_release(p.out); lose::<Pen>(o, 2) }
unsafe fn put(d: Ref, k: &str, v: Ref) { cf::CFDictionarySetValue(d, words(k), v) }
unsafe fn uid(i: usize) -> Ref { let d = auto(coll::empty_map()); put(d, "CF$UID", number(i as i64)); d }
/// Il posto di un oggetto nell'archivio; se è nuovo si scrive adesso.
unsafe fn store(o: Ref, x: Ref) -> Ref {
    if x == 0 { return uid(0); }
    let p = pen(o);
    if let Some(i) = p.seen.iter().position(|s| *s == x) { return uid(i); }
    let i = p.nodes.len();
    p.seen.push(objc_retain(x));
    p.nodes.push(0);
    if matches!(cf::body(x), Text(..) | Bool(_) | Int(..) | Real(..) | Data(_)) { p.nodes[i] = objc_retain(x); return uid(i); }
    let d = coll::empty_map();
    p.nodes[i] = d;
    let list = |v: Vec<Ref>| listing(v.into_iter().map(|x| store(o, x)).collect::<Vec<_>>());
    let name = match cf::body(x) {
        List(v, _) => { put(d, "NS.objects", list(v.clone())); "NSArray".into() } Set(_) => { put(d, "NS.objects", list(things(x))); "NSSet".into() }
        Dict(m) => { let v = m.in_order(); put(d, "NS.keys", list(v.iter().map(|e| e.0).collect())); put(d, "NS.objects", list(v.iter().map(|e| e.1).collect())); "NSDictionary".into() }
        Date(t) => { put(d, "NS.time", auto(made(Real(*t, 6)))); "NSDate".into() } Url(..) => { put(d, "NS.base", uid(0)); put(d, "NS.relative", store(o, send!(x, "relativeString"))); "NSURL".into() } Uuid(b) => { put(d, "NS.uuidbytes", auto(made(Data(b.to_vec())))); "NSUUID".into() } Null => "NSNull".into(),
        _ if is_kind(x, &paint::NSColor.class) => { let c = paint::rgba(x); put(d, "NSColorSpace", number(1)); put(d, "NSRGB", auto(made(Data(alloc::format!("{} {} {} {}", c[0], c[1], c[2], c[3]).into_bytes())))); "NSColor".into() }
        _ if is_kind(x, &text::NSFont.class) => { put(d, "NSName", store(o, send!(x, "fontName"))); put(d, "NSSize", auto(made(Real(send!(x, "pointSize" => f64), 6)))); "NSFont".into() }
        _ => { if !responds(x, sel!("encodeWithCoder:")) { block::fault("NSInvalidArgumentException", &alloc::format!("-[{} encodeWithCoder:]: unrecognized selector", name_of(x))); } pen(o).at.push(d); send!(x, "encodeWithCoder:", o => ()); pen(o).at.pop(); name_of(x) }
    };
    let p = pen(o);
    let c = match p.nodes.iter().position(|&n| n != 0 && matches!(cf::body(n), Dict(_)) && { let c = coll::at(n, "$classname"); c != 0 && string(c) == name }) { Some(i) => i, None => { let c = coll::empty_map(); put(c, "$classname", words(&name)); put(c, "$classes", listing([words(&name), words("NSObject")])); p.nodes.push(c); p.seen.push(0); p.nodes.len() - 1 } };
    put(d, "$class", uid(c));
    uid(i)
}
unsafe fn encode(o: Ref, k: Ref, v: Ref) { let d = *pen(o).at.last().unwrap_or(&0); cf::CFDictionarySetValue(d, k, v) }
unsafe fn finish(o: Ref) -> Ref {
    let p = pen(o);
    if p.out == 0 { let d = auto(coll::empty_map()); put(d, "$archiver", words("NSKeyedArchiver")); put(d, "$version", number(100000)); put(d, "$top", p.at[0]); put(d, "$objects", listing(p.nodes.iter().copied())); p.out = made(Data(plist::write(d))); }
    p.out
}
unsafe fn archived(x: Ref) -> Ref { let c = auto(send!(&raw const NSKeyedArchiver as Ref, "new")); encode(c, words("root"), store(c, x)); finish(c) }
class! { NSKeyedArchiver: NSCoder, 0 dies gone_pen;
    + "archivedDataWithRootObject:"(_c, x: Ref) -> Ref { archived(x) } + "archivedDataWithRootObject:requiringSecureCoding:error:"(_c, x: Ref, _s: bool, _e: *mut Ref) -> Ref { archived(x) } + "archiveRootObject:toFile:"(_c, x: Ref, f: Ref) -> bool { send!(archived(x), "writeToFile:atomically:", f, true => bool) }
    - "initRequiringSecureCoding:"(o, _s: bool) -> Ref { o } - "initForWritingWithMutableData:"(o, d: Ref) -> Ref { pen(o).out = 0; keep_out(o, d); o } - "setOutputFormat:"(_o, _f: usize) {} - "outputFormat"(_o) -> usize { 100 } - "setRequiresSecureCoding:"(_o, _r: bool) {} - "finishEncoding"(o) { let to = keep_out(o, 0); let d = finish(o); if to != 0 { send!(to, "setData:", d => ()); objc_release(to); } } - "encodedData"(o) -> Ref { finish(o) } - "setDelegate:"(_o, _d: Ref) {}
    - "encodeObject:forKey:"(o, x: Ref, k: Ref) { encode(o, k, store(o, x)) } - "encodeConditionalObject:forKey:"(o, x: Ref, k: Ref) { encode(o, k, store(o, if pen(o).seen.contains(&x) { x } else { 0 })) } - "encodeRootObject:"(o, x: Ref) { encode(o, words("root"), store(o, x)) } - "encodeBool:forKey:"(o, v: bool, k: Ref) { encode(o, k, if v { cf::kCFBooleanTrue as Ref } else { cf::kCFBooleanFalse as Ref }) } - "encodeInt:forKey:"(o, v: i32, k: Ref) { encode(o, k, number(v as i64)) } - "encodeInt32:forKey:"(o, v: i32, k: Ref) { encode(o, k, number(v as i64)) } - "encodeInt64:forKey:"(o, v: i64, k: Ref) { encode(o, k, number(v)) } - "encodeInteger:forKey:"(o, v: isize, k: Ref) { encode(o, k, number(v as i64)) } - "encodeDouble:forKey:"(o, v: f64, k: Ref) { encode(o, k, auto(made(Real(v, 6)))) } - "encodeFloat:forKey:"(o, v: f32, k: Ref) { encode(o, k, auto(made(Real(v as f64, 6)))) }
    - "encodeBytes:length:forKey:"(o, p: *const u8, n: usize, k: Ref) { encode(o, k, auto(made(Data(core::slice::from_raw_parts(p, n).to_vec())))) } - "encodePoint:forKey:"(o, p: Point, k: Ref) { encode(o, k, store(o, words(&alloc::format!("{{{}, {}}}", p.x, p.y)))) } - "encodeSize:forKey:"(o, p: Size, k: Ref) { encode(o, k, store(o, words(&alloc::format!("{{{}, {}}}", p.w, p.h)))) } - "encodeRect:forKey:"(o, r: Rect, k: Ref) { encode(o, k, store(o, notes::NSStringFromRect(r))) }
}
/// Dove vanno i byte di chi scrive in un `NSMutableData` suo: si tiene nel campo di lettura, che chi scrive non usa.
unsafe fn keep_out(o: Ref, d: Ref) -> Ref { let old = field(o, 1); coll::write(o, 1, objc_retain(d)); old }

// Chi tiene una finestra e il suo `.nib`. Campi (dopo i due di chi riceve i fatti): 3 la finestra, 4 il nome del `.nib`, 5 di chi è, 6 se è già letto, 7 il documento.
class! { NSWindowController: NSResponder, 5 dies gone_keeper;
    - "initWithWindow:"(o, w: Ref) -> Ref { send!(o, "setWindow:", w => ()); coll::write(o, 6, (w != 0) as usize); o } - "init"(o) -> Ref { send!(o, "initWithWindow:", 0usize) } - "initWithWindowNibName:"(o, n: Ref) -> Ref { send!(o, "initWithWindowNibName:owner:", n, o) } - "initWithWindowNibPath:owner:"(o, n: Ref, w: Ref) -> Ref { send!(o, "initWithWindowNibName:owner:", n, w) }
    - "initWithWindowNibName:owner:"(o, n: Ref, w: Ref) -> Ref { let o = send!(o, "initWithWindow:", 0usize); if o != 0 { keep(o, 4, n); coll::write(o, 5, w); coll::write(o, 6, 0); } o } - "initWithCoder:"(o, _c: Ref) -> Ref { o }
    - "windowNibName"(o) -> Ref { field(o, 4) } - "windowNibPath"(o) -> Ref { let n = send!(o, "windowNibName"); if n == 0 { 0 } else { send!(folder::main_pack(), "pathForResource:ofType:", n, words("nib")) } } - "owner"(o) -> Ref { field(o, 5) } - "isWindowLoaded"(o) -> bool { field(o, 6) != 0 || field(o, 3) != 0 } - "windowWillLoad"(_o) {} - "windowDidLoad"(_o) {} - "document"(o) -> Ref { field(o, 7) } - "setDocument:"(o, d: Ref) { coll::write(o, 7, d) } - "setDocumentEdited:"(o, e: bool) { send!(field(o, 3), "setDocumentEdited:", e => ()) } - "shouldCloseDocument"(_o) -> bool { false } - "setShouldCloseDocument:"(_o, _s: bool) {} - "shouldCascadeWindows"(_o) -> bool { true } - "setShouldCascadeWindows:"(_o, _s: bool) {} - "windowFrameAutosaveName"(_o) -> Ref { words("") } - "setWindowFrameAutosaveName:"(_o, _n: Ref) {} - "synchronizeWindowTitleWithDocumentName"(_o) {} - "windowTitleForDocumentDisplayName:"(_o, n: Ref) -> Ref { n } - "contentViewController"(_o) -> Ref { 0 }
    - "window"(o) -> Ref { if field(o, 3) == 0 && !send!(o, "isWindowLoaded" => bool) { send!(o, "windowWillLoad" => ()); send!(o, "loadWindow" => ()); coll::write(o, 6, 1); send!(o, "windowDidLoad" => ()); } field(o, 3) } - "loadWindow"(o) { coll::write(o, 6, 1); let n = send!(o, "windowNibName"); if n == 0 { return; } let w = if field(o, 5) == 0 { o } else { field(o, 5) }; send!(&raw const NSBundle as Ref, "loadNibNamed:owner:", n, w => bool); }
    - "setWindow:"(o, w: Ref) { let old = field(o, 3); if old != 0 && send!(old, "windowController") == o { send!(old, "setWindowController:", 0usize => ()) } keep(o, 3, w); if w != 0 { send!(w, "setWindowController:", o => ()); } } - "showWindow:"(o, s: Ref) { let w = send!(o, "window"); if w != 0 { send!(w, "makeKeyAndOrderFront:", s => ()) } } - "close"(o) { if field(o, 3) != 0 { send!(field(o, 3), "close" => ()) } } - "dismissController:"(o, _s: Ref) { send!(o, "close" => ()) }
}
unsafe extern "C" fn gone_keeper(o: Ref) { let w = field(o, 3); if w != 0 && win(w).keeper == o { win(w).keeper = 0; } for i in [3, 4] { objc_release(field(o, i)); } }
// Chi tiene una vista e il suo `.nib`. Campi: 3 la vista, 4 il nome, 5 il pacchetto, 6 il titolo, 7 quello che mostra, 8 gli altri dentro.
class! { NSViewController: NSResponder, 6 dies gone_host;
    - "init"(o) -> Ref { send!(o, "initWithNibName:bundle:", 0usize, 0usize) } - "initWithNibName:bundle:"(o, n: Ref, p: Ref) -> Ref { keep(o, 4, n); coll::write(o, 5, p); o } - "initWithCoder:"(o, _c: Ref) -> Ref { o } - "nibName"(o) -> Ref { field(o, 4) } - "nibBundle"(o) -> Ref { field(o, 5) } - "isViewLoaded"(o) -> bool { field(o, 3) != 0 } - "title"(o) -> Ref { field(o, 6) } - "setTitle:"(o, t: Ref) { keep(o, 6, t) } - "representedObject"(o) -> Ref { field(o, 7) } - "setRepresentedObject:"(o, t: Ref) { keep(o, 7, t) } - "viewDidLoad"(_o) {} - "viewWillAppear"(_o) {} - "viewDidAppear"(_o) {} - "viewWillDisappear"(_o) {} - "viewDidDisappear"(_o) {} - "viewWillLayout"(_o) {} - "viewDidLayout"(_o) {} - "updateViewConstraints"(_o) {} - "commitEditing"(_o) -> bool { true } - "discardEditing"(_o) {} - "preferredContentSize"(_o) -> Size { Size { w: 0.0, h: 0.0 } } - "setPreferredContentSize:"(_o, _s: Size) {}
    - "view"(o) -> Ref { if field(o, 3) == 0 { send!(o, "loadView" => ()); if field(o, 3) != 0 { send!(o, "viewDidLoad" => ()); } } field(o, 3) } - "viewIfLoaded"(o) -> Ref { field(o, 3) } - "setView:"(o, v: Ref) { keep(o, 3, v) } - "loadView"(o) { let n = send!(o, "nibName"); let n = if n == 0 { words(&name_of(o)) } else { n }; let p = if field(o, 5) == 0 { folder::main_pack() } else { field(o, 5) }; if find(p, &string(n)).is_some() { from_pack(p, n, o, core::ptr::null_mut()); } else { keep(o, 3, auto(send!(&raw const view::NSView as Ref, "new"))); } }
    - "childViewControllers"(o) -> Ref { if field(o, 8) == 0 { listing([]) } else { field(o, 8) } } - "addChildViewController:"(o, c: Ref) { if field(o, 8) == 0 { coll::write(o, 8, send!(&raw const coll::NSMutableArray as Ref, "new")); } send!(field(o, 8), "addObject:", c => ()) } - "removeFromParentViewController"(_o) {}
}
unsafe extern "C" fn gone_host(o: Ref) { for i in [3, 4, 6, 7, 8] { objc_release(field(o, i)); } }
