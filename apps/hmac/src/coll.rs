//! Elenchi, dizionari e insiemi come oggetti, chi li scorre, e il modo di leggere un oggetto per nome (`valueForKey:`).
use crate::cf::{self, Body::*, *};
use crate::found::*;
use crate::objc::*;
use crate::runtime::{class_getInstanceMethod, method_getTypeEncoding, object_getClass, sel_registerName};
use crate::*;
use alloc::string::String;
use alloc::vec::Vec;

pub fn empty_map() -> Ref { unsafe { made(Dict(Map::new(usual(), usual()))) } }
pub fn listed(v: Vec<Ref>) -> Ref { made(List(v, usual())) }
/// Un elenco nuovo che tiene le cose che non sono sue.
pub unsafe fn listing(v: impl IntoIterator<Item = Ref>) -> Ref { auto(listed(v.into_iter().map(|r| held(r)).collect())) }
unsafe fn nil(x: Ref, what: &str) { if x == 0 { block::fault("NSInvalidArgumentException", &alloc::format!("{what}: object cannot be nil")); } }
unsafe fn beyond(what: &str, i: usize, n: usize) { if i >= n { block::fault("NSRangeException", &alloc::format!("{what}: index {i} beyond bounds {}", if n == 0 { "for empty array".into() } else { alloc::format!("[0 .. {}]", n - 1) })); } }
/// Quello che c'è in un elenco, un dizionario (le chiavi) o un insieme.
pub unsafe fn things(o: Ref) -> Vec<Ref> {
    match body(o) { List(v, _) => return v.clone(), Dict(m) | Set(m) => return m.in_order().into_iter().map(|e| e.0).collect(), _ => {} }
    if is_kind(o, &NSEnumerator.class) { let mut v = Vec::new(); loop { let x = send!(o, "nextObject"); if x == 0 { return v; } v.push(x); } }
    if is_kind(o, &NSIndexSet.class) { return Vec::new(); }
    if o != 0 && send!(o, "respondsToSelector:", sel!("objectAtIndex:") => bool) { return (0..send!(o, "count")).map(|i| send!(o, "objectAtIndex:", i)).collect(); }
    if o != 0 && send!(o, "respondsToSelector:", sel!("allObjects") => bool) { return things(send!(o, "allObjects")); }
    Vec::new()
}
unsafe fn rest(first: Ref, va: fmt::Va) -> Vec<Ref> { let mut v = Vec::new(); let mut x = first; while x != 0 { v.push(held(x)); x = fmt::next(va) as Ref; } v }
unsafe fn given(p: *const Ref, n: usize) -> Vec<Ref> { (0..n).map(|i| { let x = *p.add(i); nil(x, "attempt to insert nil object"); held(x) }).collect() }
/// `for (x in elenco)`: si dà tutto in una volta.
#[repr(C)] pub struct Walk { state: usize, items: *const Ref, changes: *const usize, more: [usize; 5] }
/// Quale delle tre parole di un `Vec` dice quanti sono.
fn count_at() -> usize { let mut v: Vec<Ref> = Vec::with_capacity(9); v.push(0); let w: &[usize; 3] = unsafe { &*(&raw const v).cast() }; w.iter().position(|&n| n == 1).unwrap_or(2) }
unsafe fn walk(o: Ref, w: *mut Walk) -> usize {
    if (*w).state != 0 { return 0; }
    let (p, n) = if let List(v, _) = body(o) { (v.as_ptr(), v.len()) } else { let v = things(o); let n = v.len(); (list(auto(made(List(v, Keep::default())))).0.as_ptr(), n) };
    (*w).state = 1;
    (*w).items = p;
    // Se l'elenco cambia mentre si scorre, cambia quanti ne ha: è lì che il programma guarda.
    (*w).changes = if let List(v, _) = body(o) { (v as *const Vec<Ref>).cast::<usize>().add(count_at()) } else { &raw const (*w).more[0] };
    n
}
unsafe fn ask(b: usize, x: Ref, i: usize, stop: &mut bool) -> bool { core::mem::transmute::<usize, extern "C" fn(usize, Ref, usize, *mut bool) -> bool>(arm::to((*(b as *const block::Block)).run))(b, x, i, stop) }
unsafe fn versus(b: usize, x: Ref, y: Ref) -> core::cmp::Ordering { core::mem::transmute::<usize, extern "C" fn(usize, Ref, Ref) -> isize>(arm::to((*(b as *const block::Block)).run))(b, x, y).cmp(&0) }
unsafe fn in_line(v: &mut [Ref], by: Ref) {
    let d = things(by);
    v.sort_by(|&x, &y| { for &d in &d { match send!(d, "compareObject:toObject:", x, y => isize) { 0 => continue, c => return c.cmp(&0) } } core::cmp::Ordering::Equal });
}
unsafe fn by_sel(v: &mut [Ref], s: Sel) { v.sort_by(|&x, &y| core::mem::transmute::<*const (), extern "C" fn(Ref, Sel, Ref) -> isize>(objc_msgSend as *const ())(x, s, y).cmp(&0)) }
unsafe fn by_fn(v: &mut [Ref], f: usize, a: usize) { let f = core::mem::transmute::<usize, extern "C" fn(Ref, Ref, usize) -> isize>(arm::to(f)); v.sort_by(|&x, &y| f(x, y, a).cmp(&0)) }
unsafe fn sorted(o: Ref, f: impl FnOnce(&mut [Ref])) -> Ref { let mut v = things(o); f(&mut v); listing(v) }
unsafe fn place(o: Ref, x: Ref) -> usize { list(o).0.iter().position(|&y| y == x || CFEqual(y, x) != 0).unwrap_or(isize::MAX as usize) }
unsafe fn slice(o: Ref, r: Range) -> Vec<Ref> { let v = &list(o).0; within("-[NSArray subarrayWithRange:]", r.at.saturating_add(r.n), v.len()); v[r.at as usize..(r.at + r.n) as usize].to_vec() }
unsafe fn drop_all(o: Ref, f: impl Fn(Ref) -> bool) { let v = list(o).0; let (gone, stay): (Vec<_>, Vec<_>) = core::mem::take(v).into_iter().partition(|&x| f(x)); *v = stay; for x in gone { CFRelease(x); } }

class! { NSArray: NSObject;
    + "allocWithZone:"(c, _z: usize) -> Ref { born(c) }
    + "array"(c) -> Ref { auto(fill(born(c), List(Vec::new(), usual()))) }
    + "arrayWithObject:"(c, x: Ref) -> Ref { auto(fill(born(c), List(given(&x, 1), usual()))) }
    + "arrayWithObjects:count:"(c, p: *const Ref, n: usize) -> Ref { auto(fill(born(c), List(given(p, n), usual()))) }
    + "arrayWithArray:"(c, a: Ref) -> Ref { auto(send!(born(c), "initWithArray:", a)) }
    + "arrayWithContentsOfFile:"(_c, f: Ref) -> Ref { let r = plist::read(&string(f)); if matches!(body(r), List(..)) { auto(r) } else { 0 } }
    - "init"(o) -> Ref { fill(o, List(Vec::new(), usual())) }
    - "initWithCapacity:"(o, _n: usize) -> Ref { fill(o, List(Vec::new(), usual())) }
    - "initWithObjects:count:"(o, p: *const Ref, n: usize) -> Ref { fill(o, List(given(p, n), usual())) }
    - "initWithArray:"(o, a: Ref) -> Ref { fill(o, List(things(a).into_iter().map(|x| held(x)).collect(), usual())) }
    - "initWithArray:copyItems:"(o, a: Ref, copy: bool) -> Ref { fill(o, List(things(a).into_iter().map(|x| if copy { send!(x, "copy") } else { held(x) }).collect(), usual())) }
    - "count"(o) -> usize { list(o).0.len() }
    - "objectAtIndex:"(o, i: usize) -> Ref { let v = list(o).0; beyond("-[NSArray objectAtIndex:]", i, v.len()); v[i] }
    - "objectAtIndexedSubscript:"(o, i: usize) -> Ref { let v = list(o).0; beyond("-[NSArray objectAtIndexedSubscript:]", i, v.len()); v[i] }
    - "firstObject"(o) -> Ref { list(o).0.first().copied().unwrap_or(0) }
    - "lastObject"(o) -> Ref { list(o).0.last().copied().unwrap_or(0) }
    - "getObjects:"(o, p: *mut Ref) { CFArrayGetValues(o, Range { at: 0, n: isize::MAX }, p) }
    - "getObjects:range:"(o, p: *mut Ref, r: Range) { CFArrayGetValues(o, r, p) }
    - "objectsAtIndexes:"(o, s: Ref) -> Ref { let v = list(o).0.clone(); listing(indexes(s).filter_map(|i| v.get(i).copied())) }
    - "indexOfObject:"(o, x: Ref) -> usize { place(o, x) }
    - "indexOfObject:inRange:"(o, x: Ref, r: Range) -> usize { match place(o, x) { i if i as isize >= r.at && (i as isize) < r.at + r.n => i, _ => isize::MAX as usize } }
    - "indexOfObjectIdenticalTo:"(o, x: Ref) -> usize { list(o).0.iter().position(|&y| y == x).unwrap_or(isize::MAX as usize) }
    - "containsObject:"(o, x: Ref) -> bool { place(o, x) != isize::MAX as usize }
    - "subarrayWithRange:"(o, r: Range) -> Ref { listing(slice(o, r)) }
    - "arrayByAddingObject:"(o, x: Ref) -> Ref { nil(x, "-[NSArray arrayByAddingObject:]"); listing(things(o).into_iter().chain([x])) }
    - "arrayByAddingObjectsFromArray:"(o, a: Ref) -> Ref { listing(things(o).into_iter().chain(things(a))) }
    - "componentsJoinedByString:"(o, s: Ref) -> Ref { let v: Vec<String> = things(o).into_iter().map(|x| string(send!(x, "description"))).collect(); words(&v.join(&string(s))) }
    - "firstObjectCommonWithArray:"(o, a: Ref) -> Ref { things(o).into_iter().find(|&x| place(a, x) != isize::MAX as usize).unwrap_or(0) }
    - "isEqualToArray:"(o, a: Ref) -> bool { CFEqual(o, a) != 0 }
    - "isEqual:"(o, a: Ref) -> bool { CFEqual(o, a) != 0 }
    - "hash"(o) -> usize { list(o).0.len() }
    - "description"(o) -> Ref { words(&shown(o)) }
    - "descriptionWithLocale:"(o, _l: Ref) -> Ref { words(&shown(o)) }
    - "copyWithZone:"(o, _z: usize) -> Ref { listed(things(o).into_iter().map(|x| held(x)).collect()) }
    - "mutableCopyWithZone:"(o, _z: usize) -> Ref { listed(things(o).into_iter().map(|x| held(x)).collect()) }
    - "objectEnumerator"(o) -> Ref { enumerator(things(o)) }
    - "reverseObjectEnumerator"(o) -> Ref { let mut v = things(o); v.reverse(); enumerator(v) }
    - "countByEnumeratingWithState:objects:count:"(o, w: *mut Walk, _p: usize, _n: usize) -> usize { walk(o, w) }
    - "enumerateObjectsUsingBlock:"(o, b: usize) { let mut stop = false; for (i, x) in things(o).into_iter().enumerate() { ask(b, x, i, &mut stop); if stop { break; } } }
    - "enumerateObjectsWithOptions:usingBlock:"(o, how: usize, b: usize) { let mut stop = false; let mut v: Vec<_> = things(o).into_iter().enumerate().collect(); if how & 2 != 0 { v.reverse(); } for (i, x) in v { ask(b, x, i, &mut stop); if stop { break; } } }
    - "indexOfObjectPassingTest:"(o, b: usize) -> usize { let mut stop = false; things(o).into_iter().enumerate().find(|&(i, x)| ask(b, x, i, &mut stop)).map_or(isize::MAX as usize, |e| e.0) }
    - "indexOfObjectWithOptions:passingTest:"(o, how: usize, b: usize) -> usize { let mut stop = false; let mut v: Vec<_> = things(o).into_iter().enumerate().collect(); if how & 2 != 0 { v.reverse(); } v.into_iter().find(|&(i, x)| ask(b, x, i, &mut stop)).map_or(isize::MAX as usize, |e| e.0) }
    - "indexesOfObjectsPassingTest:"(o, b: usize) -> Ref { let mut stop = false; let s = NSIndexSet_new(); for (i, x) in things(o).into_iter().enumerate() { if ask(b, x, i, &mut stop) { join_in(state(s, 1), i, 1); } if stop { break; } } auto(s) }
    - "sortedArrayUsingSelector:"(o, s: Sel) -> Ref { sorted(o, |v| by_sel(v, s)) }
    - "sortedArrayUsingFunction:context:"(o, f: usize, a: usize) -> Ref { sorted(o, |v| by_fn(v, f, a)) }
    - "sortedArrayUsingComparator:"(o, b: usize) -> Ref { sorted(o, |v| v.sort_by(|&x, &y| versus(b, x, y))) }
    - "sortedArrayWithOptions:usingComparator:"(o, _how: usize, b: usize) -> Ref { sorted(o, |v| v.sort_by(|&x, &y| versus(b, x, y))) }
    - "sortedArrayUsingDescriptors:"(o, d: Ref) -> Ref { sorted(o, |v| in_line(v, d)) }
    - "filteredArrayUsingPredicate:"(o, p: Ref) -> Ref { listing(things(o).into_iter().filter(|&x| send!(p, "evaluateWithObject:", x => bool))) }
    - "makeObjectsPerformSelector:"(o, s: Sel) { for x in things(o) { send!(x, "performSelector:", s); } }
    - "makeObjectsPerformSelector:withObject:"(o, s: Sel, a: Ref) { for x in things(o) { send!(x, "performSelector:withObject:", s, a); } }
    - "valueForKey:"(o, k: Ref) -> Ref { if string(k).starts_with('@') { return whole_list(o, &string(k), 0); } listing(things(o).into_iter().map(|x| match send!(x, "valueForKey:", k) { 0 => kCFNull as Ref, v => v })) }
    - "setValue:forKey:"(o, v: Ref, k: Ref) { for x in things(o) { send!(x, "setValue:forKey:", v, k); } }
    - "writeToFile:atomically:"(o, f: Ref, _a: bool) -> bool { folder::write(&string(f), &plist::write(o), core::ptr::null_mut()) }
    - "writeToURL:atomically:"(o, u: Ref, _a: bool) -> bool { folder::write(&string(send!(u, "path")), &plist::write(o), core::ptr::null_mut()) }
    - "pathsMatchingExtensions:"(o, e: Ref) -> Ref { let e: Vec<String> = things(e).into_iter().map(|x| string(x)).collect(); listing(things(o).into_iter().filter(|&x| e.iter().any(|e| cut_ext(last(&string(x))).1 == e))) }
}
unsafe extern "C" fn v_list(c: Ref, _s: Sel, x: Ref, va: fmt::Va) -> Ref { auto(fill(born(c), List(rest(x, va), usual()))) }
unsafe extern "C" fn v_fill_list(o: Ref, _s: Sel, x: Ref, va: fmt::Va) -> Ref { fill(o, List(rest(x, va), usual())) }
unsafe extern "C" fn v_set(c: Ref, _s: Sel, x: Ref, va: fmt::Va) -> Ref { let r = rest(x, va); let s = auto(fill(born(c), Set(group(&r)))); r.into_iter().for_each(|x| CFRelease(x)); s }
unsafe extern "C" fn v_fill_set(o: Ref, _s: Sel, x: Ref, va: fmt::Va) -> Ref { let r = rest(x, va); fill(o, Set(group(&r))); r.into_iter().for_each(|x| CFRelease(x)); o }
unsafe extern "C" fn v_map(c: Ref, s: Sel, x: Ref, va: fmt::Va) -> Ref { auto(v_fill_map(born(c), s, x, va)) }
unsafe extern "C" fn v_fill_map(o: Ref, _s: Sel, first: Ref, va: fmt::Va) -> Ref { let mut m = Map::new(usual(), usual()); let mut x = first; while x != 0 { let k = fmt::next(va) as Ref; add(&mut m, k, x); x = fmt::next(va) as Ref; } fill(o, Dict(m)) }
variadic! { _hmac_list 3 v_list; _hmac_fill_list 3 v_fill_list; _hmac_set 3 v_set; _hmac_fill_set 3 v_fill_set; _hmac_map 3 v_map; _hmac_fill_map 3 v_fill_map; }
loose! { NSArray; + "arrayWithObjects:" "Ref|Ref|Sel|Ref" _hmac_list; - "initWithObjects:" "Ref|Ref|Sel|Ref" _hmac_fill_list; }
loose! { NSSet; + "setWithObjects:" "Ref|Ref|Sel|Ref" _hmac_set; - "initWithObjects:" "Ref|Ref|Sel|Ref" _hmac_fill_set; }
loose! { NSDictionary; + "dictionaryWithObjectsAndKeys:" "Ref|Ref|Sel|Ref" _hmac_map; - "initWithObjectsAndKeys:" "Ref|Ref|Sel|Ref" _hmac_fill_map; }

class! { NSMutableArray: NSArray;
    + "arrayWithCapacity:"(c, _n: usize) -> Ref { auto(fill(born(c), List(Vec::new(), usual()))) }
    - "addObject:"(o, x: Ref) { nil(x, "-[NSMutableArray addObject:]"); let x = held(x); list(o).0.push(x) }
    - "addObjectsFromArray:"(o, a: Ref) { let a: Vec<Ref> = things(a).into_iter().map(|x| held(x)).collect(); list(o).0.extend(a) }
    - "insertObject:atIndex:"(o, x: Ref, i: usize) { nil(x, "-[NSMutableArray insertObject:atIndex:]"); let v = list(o).0; beyond("-[NSMutableArray insertObject:atIndex:]", i, v.len() + 1); v.insert(i, held(x)) }
    - "insertObjects:atIndexes:"(o, a: Ref, s: Ref) { for (x, i) in things(a).into_iter().zip(indexes(s)) { let v = list(o).0; let i = i.min(v.len()); v.insert(i, held(x)); } }
    - "removeLastObject"(o) { if let Some(x) = list(o).0.pop() { CFRelease(x); } }
    - "removeObjectAtIndex:"(o, i: usize) { let v = list(o).0; beyond("-[NSMutableArray removeObjectAtIndex:]", i, v.len()); let x = v.remove(i); CFRelease(x) }
    - "removeObjectsAtIndexes:"(o, s: Ref) { let mut k: Vec<usize> = indexes(s).collect(); k.reverse(); for i in k { let v = list(o).0; if i < v.len() { let x = v.remove(i); CFRelease(x); } } }
    - "removeObject:"(o, x: Ref) { held(x); drop_all(o, |y| y == x || CFEqual(y, x) != 0); CFRelease(x) }
    - "removeObjectIdenticalTo:"(o, x: Ref) { drop_all(o, |y| y == x) }
    - "removeObjectsInArray:"(o, a: Ref) { for x in things(a) { drop_all(o, |y| y == x || CFEqual(y, x) != 0); } }
    - "removeObjectsInRange:"(o, r: Range) { slice(o, r); let gone: Vec<Ref> = list(o).0.drain(r.at as usize..(r.at + r.n) as usize).collect(); gone.into_iter().for_each(|x| CFRelease(x)) }
    - "removeAllObjects"(o) { drop_all(o, |_| true) }
    - "replaceObjectAtIndex:withObject:"(o, i: usize, x: Ref) { nil(x, "-[NSMutableArray replaceObjectAtIndex:withObject:]"); let v = list(o).0; beyond("-[NSMutableArray replaceObjectAtIndex:withObject:]", i, v.len()); let old = core::mem::replace(&mut v[i], held(x)); CFRelease(old) }
    - "setObject:atIndexedSubscript:"(o, x: Ref, i: usize) { nil(x, "-[NSMutableArray setObject:atIndexedSubscript:]"); let v = list(o).0; beyond("-[NSMutableArray setObject:atIndexedSubscript:]", i, v.len() + 1); if i == v.len() { v.push(held(x)); } else { let old = core::mem::replace(&mut v[i], held(x)); CFRelease(old) } }
    - "exchangeObjectAtIndex:withObjectAtIndex:"(o, i: usize, k: usize) { let v = list(o).0; beyond("-[NSMutableArray exchangeObjectAtIndex:withObjectAtIndex:]", i.max(k), v.len()); v.swap(i, k) }
    - "setArray:"(o, a: Ref) { let a: Vec<Ref> = things(a).into_iter().map(|x| held(x)).collect(); drop_all(o, |_| true); *list(o).0 = a; }
    - "sortUsingSelector:"(o, s: Sel) { by_sel(list(o).0, s) }
    - "sortUsingFunction:context:"(o, f: usize, a: usize) { by_fn(list(o).0, f, a) }
    - "sortUsingComparator:"(o, b: usize) { list(o).0.sort_by(|&x, &y| versus(b, x, y)) }
    - "sortUsingDescriptors:"(o, d: Ref) { in_line(list(o).0, d) }
    - "filterUsingPredicate:"(o, p: Ref) { drop_all(o, |x| !send!(p, "evaluateWithObject:", x => bool)) }
}

unsafe fn add(m: &mut Map, k: Ref, v: Ref) { nil(k, "-[NSMutableDictionary setObject:forKey:]: key"); nil(v, "-[NSMutableDictionary setObject:forKey:]"); let c = if is_kind(k, &NSString.class) { CFStringCreateCopy(0, k) } else { send!(k, "copy") }; m.put(c, v, 2); CFRelease(c); }
unsafe fn both(o: Ref) -> Vec<(Ref, Ref)> { match body(o) { Dict(m) => m.in_order(), _ if o != 0 && !ours(o) => things(send!(o, "keyEnumerator")).into_iter().map(|k| (k, send!(o, "objectForKey:", k))).collect(), _ => Vec::new() } }
unsafe fn double(o: Ref) -> Map { let mut m = Map::new(usual(), usual()); for (k, v) in both(o) { m.put(k, v, 2); } m }
unsafe fn paired(o: Ref, v: *const Ref, k: *const Ref, n: usize) -> Ref { let mut m = Map::new(usual(), usual()); for i in 0..n { add(&mut m, *k.add(i), *v.add(i)); } fill(o, Dict(m)) }
pub unsafe fn at(o: Ref, k: &str) -> Ref { let k = cf::new(k); let v = CFDictionaryGetValue(o, k); CFRelease(k); v }
class! { NSDictionary: NSObject;
    + "allocWithZone:"(c, _z: usize) -> Ref { born(c) }
    + "dictionary"(c) -> Ref { auto(fill(born(c), Dict(Map::new(usual(), usual())))) }
    + "dictionaryWithObject:forKey:"(c, v: Ref, k: Ref) -> Ref { auto(paired(born(c), &v, &k, 1)) }
    + "dictionaryWithObjects:forKeys:count:"(c, v: *const Ref, k: *const Ref, n: usize) -> Ref { auto(paired(born(c), v, k, n)) }
    + "dictionaryWithObjects:forKeys:"(c, v: Ref, k: Ref) -> Ref { let (v, k) = (things(v), things(k)); auto(paired(born(c), v.as_ptr(), k.as_ptr(), v.len().min(k.len()))) }
    + "dictionaryWithDictionary:"(c, d: Ref) -> Ref { auto(fill(born(c), Dict(double(d)))) }
    + "dictionaryWithContentsOfFile:"(_c, f: Ref) -> Ref { let r = plist::read(&string(f)); if matches!(body(r), Dict(_)) { auto(r) } else { 0 } }
    + "dictionaryWithContentsOfURL:"(_c, u: Ref) -> Ref { let r = plist::read(&string(send!(u, "path"))); if matches!(body(r), Dict(_)) { auto(r) } else { 0 } }
    - "init"(o) -> Ref { fill(o, Dict(Map::new(usual(), usual()))) }
    - "initWithCapacity:"(o, _n: usize) -> Ref { fill(o, Dict(Map::new(usual(), usual()))) }
    - "initWithObjects:forKeys:count:"(o, v: *const Ref, k: *const Ref, n: usize) -> Ref { paired(o, v, k, n) }
    - "initWithObjects:forKeys:"(o, v: Ref, k: Ref) -> Ref { let (v, k) = (things(v), things(k)); paired(o, v.as_ptr(), k.as_ptr(), v.len().min(k.len())) }
    - "initWithDictionary:"(o, d: Ref) -> Ref { fill(o, Dict(double(d))) }
    - "initWithDictionary:copyItems:"(o, d: Ref, _c: bool) -> Ref { fill(o, Dict(double(d))) }
    - "initWithContentsOfFile:"(o, f: Ref) -> Ref { let r = plist::read(&string(f)); if matches!(body(r), Dict(_)) { instead(o, r) } else { instead(o, 0) } }
    - "count"(o) -> usize { CFDictionaryGetCount(o) as usize }
    - "objectForKey:"(o, k: Ref) -> Ref { if k == 0 { 0 } else { CFDictionaryGetValue(o, k) } }
    - "objectForKeyedSubscript:"(o, k: Ref) -> Ref { if k == 0 { 0 } else { CFDictionaryGetValue(o, k) } }
    - "valueForKey:"(o, k: Ref) -> Ref { CFDictionaryGetValue(o, k) }
    - "objectsForKeys:notFoundMarker:"(o, k: Ref, m: Ref) -> Ref { listing(things(k).into_iter().map(|k| match CFDictionaryGetValue(o, k) { 0 => m, v => v })) }
    - "allKeys"(o) -> Ref { listing(both(o).into_iter().map(|e| e.0)) }
    - "allValues"(o) -> Ref { listing(both(o).into_iter().map(|e| e.1)) }
    - "allKeysForObject:"(o, x: Ref) -> Ref { listing(both(o).into_iter().filter(|e| CFEqual(e.1, x) != 0).map(|e| e.0)) }
    - "keyEnumerator"(o) -> Ref { enumerator(both(o).into_iter().map(|e| e.0).collect()) }
    - "objectEnumerator"(o) -> Ref { enumerator(both(o).into_iter().map(|e| e.1).collect()) }
    - "countByEnumeratingWithState:objects:count:"(o, w: *mut Walk, _p: usize, _n: usize) -> usize { walk(o, w) }
    - "enumerateKeysAndObjectsUsingBlock:"(o, b: usize) { let mut stop = false; for (k, v) in both(o) { ask(b, k, v, &mut stop); if stop { break; } } }
    - "enumerateKeysAndObjectsWithOptions:usingBlock:"(o, _how: usize, b: usize) { let mut stop = false; for (k, v) in both(o) { ask(b, k, v, &mut stop); if stop { break; } } }
    - "keysSortedByValueUsingSelector:"(o, s: Sel) -> Ref { let mut v = both(o); v.sort_by(|x, y| core::mem::transmute::<*const (), extern "C" fn(Ref, Sel, Ref) -> isize>(objc_msgSend as *const ())(x.1, s, y.1).cmp(&0)); listing(v.into_iter().map(|e| e.0)) }
    - "keysSortedByValueUsingComparator:"(o, b: usize) -> Ref { let mut v = both(o); v.sort_by(|x, y| versus(b, x.1, y.1)); listing(v.into_iter().map(|e| e.0)) }
    - "isEqualToDictionary:"(o, d: Ref) -> bool { CFEqual(o, d) != 0 }
    - "isEqual:"(o, d: Ref) -> bool { CFEqual(o, d) != 0 }
    - "hash"(o) -> usize { CFDictionaryGetCount(o) as usize }
    - "description"(o) -> Ref { words(&shown(o)) }
    - "descriptionWithLocale:"(o, _l: Ref) -> Ref { words(&shown(o)) }
    - "copyWithZone:"(o, _z: usize) -> Ref { made(Dict(double(o))) }
    - "mutableCopyWithZone:"(o, _z: usize) -> Ref { made(Dict(double(o))) }
    - "writeToFile:atomically:"(o, f: Ref, _a: bool) -> bool { folder::write(&string(f), &plist::write(o), core::ptr::null_mut()) }
    - "writeToURL:atomically:"(o, u: Ref, _a: bool) -> bool { folder::write(&string(send!(u, "path")), &plist::write(o), core::ptr::null_mut()) }
    - "fileSize"(o) -> u64 { int(at(o, "NSFileSize")) as u64 }
    - "fileType"(o) -> Ref { at(o, "NSFileType") }
    - "fileModificationDate"(o) -> Ref { at(o, "NSFileModificationDate") }
    - "filePosixPermissions"(o) -> usize { int(at(o, "NSFilePosixPermissions")) as usize }
}
class! { NSMutableDictionary: NSDictionary;
    + "dictionaryWithCapacity:"(c, _n: usize) -> Ref { auto(fill(born(c), Dict(Map::new(usual(), usual())))) }
    - "setObject:forKey:"(o, v: Ref, k: Ref) { if let Some(m) = map(o) { add(m, k, v); } }
    - "setObject:forKeyedSubscript:"(o, v: Ref, k: Ref) { if let Some(m) = map(o) { if v == 0 { m.cut(k); } else { add(m, k, v); } } }
    - "setValue:forKey:"(o, v: Ref, k: Ref) { if let Some(m) = map(o) { if v == 0 { m.cut(k); } else { add(m, k, v); } } }
    - "removeObjectForKey:"(o, k: Ref) { CFDictionaryRemoveValue(o, k) }
    - "removeObjectsForKeys:"(o, l: Ref) { for k in things(l) { CFDictionaryRemoveValue(o, k); } }
    - "removeAllObjects"(o) { CFDictionaryRemoveAllValues(o) }
    - "addEntriesFromDictionary:"(o, d: Ref) { for (k, v) in both(d) { if let Some(m) = map(o) { add(m, k, v); } } }
    - "setDictionary:"(o, d: Ref) { let m = double(d); CFDictionaryRemoveAllValues(o); if let Dict(x) = body(o) { *x = m; } }
}

unsafe fn group(v: &[Ref]) -> Map { let mut m = Map::new(usual(), Keep::default()); for &x in v { nil(x, "-[NSSet initWithObjects:]"); m.put(x, x, 0); } m }
unsafe fn inside(o: Ref, x: Ref) -> bool { x != 0 && map(o).is_some_and(|m| m.get(x).is_some()) }
class! { NSSet: NSObject;
    + "allocWithZone:"(c, _z: usize) -> Ref { born(c) }
    + "set"(c) -> Ref { auto(fill(born(c), Set(group(&[])))) }
    + "setWithObject:"(c, x: Ref) -> Ref { auto(fill(born(c), Set(group(&[x])))) }
    + "setWithObjects:count:"(c, p: *const Ref, n: usize) -> Ref { auto(fill(born(c), Set(group(core::slice::from_raw_parts(p, n))))) }
    + "setWithArray:"(c, a: Ref) -> Ref { auto(fill(born(c), Set(group(&things(a))))) }
    + "setWithSet:"(c, a: Ref) -> Ref { auto(fill(born(c), Set(group(&things(a))))) }
    - "init"(o) -> Ref { fill(o, Set(group(&[]))) }
    - "initWithCapacity:"(o, _n: usize) -> Ref { fill(o, Set(group(&[]))) }
    - "initWithObjects:count:"(o, p: *const Ref, n: usize) -> Ref { fill(o, Set(group(core::slice::from_raw_parts(p, n)))) }
    - "initWithArray:"(o, a: Ref) -> Ref { fill(o, Set(group(&things(a)))) }
    - "initWithSet:"(o, a: Ref) -> Ref { fill(o, Set(group(&things(a)))) }
    - "count"(o) -> usize { CFSetGetCount(o) as usize }
    - "member:"(o, x: Ref) -> Ref { CFSetGetValue(o, x) }
    - "containsObject:"(o, x: Ref) -> bool { inside(o, x) }
    - "allObjects"(o) -> Ref { listing(things(o)) }
    - "anyObject"(o) -> Ref { things(o).first().copied().unwrap_or(0) }
    - "objectEnumerator"(o) -> Ref { enumerator(things(o)) }
    - "countByEnumeratingWithState:objects:count:"(o, w: *mut Walk, _p: usize, _n: usize) -> usize { walk(o, w) }
    - "enumerateObjectsUsingBlock:"(o, b: usize) { let mut stop = false; for x in things(o) { two(b, x, &mut stop); if stop { break; } } }
    - "isSubsetOfSet:"(o, s: Ref) -> bool { things(o).into_iter().all(|x| inside(s, x)) }
    - "intersectsSet:"(o, s: Ref) -> bool { things(o).into_iter().any(|x| inside(s, x)) }
    - "setByAddingObject:"(o, x: Ref) -> Ref { let mut v = things(o); v.push(x); auto(made(Set(group(&v)))) }
    - "setByAddingObjectsFromSet:"(o, s: Ref) -> Ref { auto(made(Set(group(&[things(o), things(s)].concat())))) }
    - "setByAddingObjectsFromArray:"(o, s: Ref) -> Ref { auto(made(Set(group(&[things(o), things(s)].concat())))) }
    - "filteredSetUsingPredicate:"(o, p: Ref) -> Ref { let v: Vec<Ref> = things(o).into_iter().filter(|&x| send!(p, "evaluateWithObject:", x => bool)).collect(); auto(made(Set(group(&v)))) }
    - "sortedArrayUsingDescriptors:"(o, d: Ref) -> Ref { sorted(o, |v| in_line(v, d)) }
    - "isEqualToSet:"(o, s: Ref) -> bool { CFEqual(o, s) != 0 }
    - "isEqual:"(o, s: Ref) -> bool { CFEqual(o, s) != 0 }
    - "hash"(o) -> usize { CFSetGetCount(o) as usize }
    - "description"(o) -> Ref { words(&shown(o)) }
    - "copyWithZone:"(o, _z: usize) -> Ref { made(Set(group(&things(o)))) }
    - "mutableCopyWithZone:"(o, _z: usize) -> Ref { made(Set(group(&things(o)))) }
}
class! { NSMutableSet: NSSet;
    + "setWithCapacity:"(c, _n: usize) -> Ref { auto(fill(born(c), Set(group(&[])))) }
    - "addObject:"(o, x: Ref) { nil(x, "-[NSMutableSet addObject:]"); CFSetAddValue(o, x) }
    - "removeObject:"(o, x: Ref) { CFSetRemoveValue(o, x) }
    - "removeAllObjects"(o) { CFSetRemoveAllValues(o) }
    - "addObjectsFromArray:"(o, a: Ref) { for x in things(a) { CFSetAddValue(o, x); } }
    - "unionSet:"(o, s: Ref) { for x in things(s) { CFSetAddValue(o, x); } }
    - "minusSet:"(o, s: Ref) { for x in things(s) { CFSetRemoveValue(o, x); } }
    - "intersectSet:"(o, s: Ref) { for x in things(o) { if !inside(s, x) { CFSetRemoveValue(o, x); } } }
    - "setSet:"(o, s: Ref) { let v = things(s); v.iter().for_each(|&x| { held(x); }); CFSetRemoveAllValues(o); for x in v { CFSetAddValue(o, x); CFRelease(x); } }
}
// Una memoria di cose che si possono rifare: qui un dizionario che tiene le chiavi com'è.
class! { NSCache: NSObject, 1 dies cache_die;
    - "init"(o) -> Ref { *((o + 8) as *mut Ref) = empty_map(); o }
    - "objectForKey:"(o, k: Ref) -> Ref { CFDictionaryGetValue(field(o, 1), k) }
    - "setObject:forKey:"(o, v: Ref, k: Ref) { CFDictionarySetValue(field(o, 1), k, v) }
    - "setObject:forKey:cost:"(o, v: Ref, k: Ref, _n: usize) { CFDictionarySetValue(field(o, 1), k, v) }
    - "removeObjectForKey:"(o, k: Ref) { CFDictionaryRemoveValue(field(o, 1), k) }
    - "removeAllObjects"(o) { CFDictionaryRemoveAllValues(field(o, 1)) }
    - "setCountLimit:"(_o, _n: usize) {}
    - "setTotalCostLimit:"(_o, _n: usize) {}
    - "setName:"(_o, _n: Ref) {}
    - "setDelegate:"(_o, _n: Ref) {}
}
unsafe extern "C" fn cache_die(o: Ref) { CFRelease(field(o, 1)) }
/// Il campo `i`-esimo di un oggetto nostro.
pub unsafe fn field(o: Ref, i: usize) -> usize { *((o + i * 8) as *const usize) }
pub unsafe fn keep(o: Ref, i: usize, v: Ref) { objc_storeStrong((o + i * 8) as *mut Ref, v) }
pub unsafe fn write(o: Ref, i: usize, v: usize) { *((o + i * 8) as *mut usize) = v }

unsafe extern "C" fn walker_die(o: Ref) { CFRelease(field(o, 1)) }
// Chi scorre: l'elenco e il posto a cui è arrivato.
class! { NSEnumerator: NSObject, 2 dies walker_die;
    - "nextObject"(o) -> Ref { let i = field(o, 2); match list(field(o, 1)).0.get(i) { Some(&x) => { write(o, 2, i + 1); x } None => 0 } }
    - "allObjects"(o) -> Ref { let mut v = Vec::new(); loop { let x = send!(o, "nextObject"); if x == 0 { return listing(v); } v.push(x); } }
    - "countByEnumeratingWithState:objects:count:"(o, w: *mut Walk, _p: usize, _n: usize) -> usize { walk(o, w) }
}
pub unsafe fn enumerator(v: Vec<Ref>) -> Ref { walker(&NSEnumerator, v) }
pub unsafe fn walker(c: &'static Pair, v: Vec<Ref>) -> Ref { let o = make(&raw const c.class as *mut _, 0); write(o, 1, listed(v.into_iter().map(|x| held(x)).collect())); auto(o) }

// Insiemi di numeri: tratti in ordine, staccati fra loro.
type Runs = Vec<(usize, usize)>;
unsafe extern "C" fn runs_die(o: Ref) { lose::<Runs>(o, 1) }
unsafe fn runs<'a>(o: Ref) -> &'a mut Runs { state(o, 1) }
unsafe fn indexes(o: Ref) -> impl Iterator<Item = usize> { (if o == 0 { Vec::new() } else { runs(o).clone() }).into_iter().flat_map(|r| r.0..r.0 + r.1) }
fn join_in(v: &mut Runs, a: usize, n: usize) { if n == 0 { return; } let (mut a, mut z) = (a, a + n); v.retain(|r| { let touch = r.0 <= z && r.0 + r.1 >= a; if touch { a = a.min(r.0); z = z.max(r.0 + r.1); } !touch }); let i = v.partition_point(|r| r.0 < a); v.insert(i, (a, z - a)); }
fn take_out(v: &mut Runs, a: usize, n: usize) { let z = a + n; *v = v.iter().flat_map(|&(s, l)| { let e = s + l; [(s, a.clamp(s, e) - s), (z.clamp(s, e), e - z.clamp(s, e))] }).filter(|r| r.1 > 0).collect(); }
fn first(i: Option<usize>) -> usize { i.unwrap_or(isize::MAX as usize) }
#[allow(non_snake_case)]
pub unsafe fn NSIndexSet_new() -> Ref { make(&raw const NSMutableIndexSet.class as *mut _, 0) }
class! { NSIndexSet: NSObject, 1 dies runs_die;
    + "indexSet"(_c) -> Ref { auto(NSIndexSet_new()) }
    + "indexSetWithIndex:"(_c, i: usize) -> Ref { let o = NSIndexSet_new(); join_in(runs(o), i, 1); auto(o) }
    + "indexSetWithIndexesInRange:"(_c, r: Range) -> Ref { let o = NSIndexSet_new(); join_in(runs(o), r.at as usize, r.n as usize); auto(o) }
    - "initWithIndex:"(o, i: usize) -> Ref { join_in(runs(o), i, 1); o }
    - "initWithIndexesInRange:"(o, r: Range) -> Ref { join_in(runs(o), r.at as usize, r.n as usize); o }
    - "initWithIndexSet:"(o, s: Ref) -> Ref { *runs(o) = runs(s).clone(); o }
    - "count"(o) -> usize { runs(o).iter().map(|r| r.1).sum() }
    - "firstIndex"(o) -> usize { first(runs(o).first().map(|r| r.0)) }
    - "lastIndex"(o) -> usize { first(runs(o).last().map(|r| r.0 + r.1 - 1)) }
    - "containsIndex:"(o, i: usize) -> bool { runs(o).iter().any(|r| (r.0..r.0 + r.1).contains(&i)) }
    - "indexGreaterThanIndex:"(o, i: usize) -> usize { first(runs(o).iter().find(|r| r.0 + r.1 > i + 1).map(|r| r.0.max(i + 1))) }
    - "indexGreaterThanOrEqualToIndex:"(o, i: usize) -> usize { first(runs(o).iter().find(|r| r.0 + r.1 > i).map(|r| r.0.max(i))) }
    - "indexLessThanIndex:"(o, i: usize) -> usize { first(runs(o).iter().rev().find(|r| r.0 < i).map(|r| (r.0 + r.1 - 1).min(i - 1))) }
    - "getIndexes:maxCount:inIndexRange:"(o, p: *mut usize, n: usize, r: *mut Range) -> usize { let v: Vec<usize> = indexes(o).filter(|&i| r.is_null() || (i as isize) >= (*r).at && (i as isize) < (*r).at + (*r).n).take(n).collect(); core::ptr::copy_nonoverlapping(v.as_ptr(), p, v.len()); if let (Some(&l), false) = (v.last(), r.is_null()) { let z = (*r).at + (*r).n; *r = Range { at: l as isize + 1, n: z - l as isize - 1 }; } v.len() }
    - "enumerateIndexesUsingBlock:"(o, b: usize) { let mut stop = false; for i in indexes(o) { two(b, i, &mut stop); if stop { break; } } }
    - "isEqualToIndexSet:"(o, s: Ref) -> bool { runs(o) == runs(s) }
    - "isEqual:"(o, s: Ref) -> bool { is_kind(s, &NSIndexSet.class) && runs(o) == runs(s) }
    - "copyWithZone:"(o, _z: usize) -> Ref { let n = NSIndexSet_new(); *runs(n) = runs(o).clone(); n }
    - "mutableCopyWithZone:"(o, _z: usize) -> Ref { let n = NSIndexSet_new(); *runs(n) = runs(o).clone(); n }
}
class! { NSMutableIndexSet: NSIndexSet;
    - "addIndex:"(o, i: usize) { join_in(runs(o), i, 1) }
    - "addIndexesInRange:"(o, r: Range) { join_in(runs(o), r.at as usize, r.n as usize) }
    - "addIndexes:"(o, s: Ref) { for r in runs(s).clone() { join_in(runs(o), r.0, r.1); } }
    - "removeIndex:"(o, i: usize) { take_out(runs(o), i, 1) }
    - "removeIndexesInRange:"(o, r: Range) { take_out(runs(o), r.at as usize, r.n as usize) }
    - "removeIndexes:"(o, s: Ref) { for r in runs(s).clone() { take_out(runs(o), r.0, r.1); } }
    - "removeAllIndexes"(o) { runs(o).clear() }
}

// Come mettere in fila: il nome della cosa da guardare, se in su, e con che messaggio si confronta.
class! { NSSortDescriptor: NSObject, 3 dies walker_die;
    + "sortDescriptorWithKey:ascending:"(c, k: Ref, up: bool) -> Ref { auto(send!(send!(c, "alloc"), "initWithKey:ascending:selector:", k, up as usize, sel!("compare:"))) }
    + "sortDescriptorWithKey:ascending:selector:"(c, k: Ref, up: bool, s: Sel) -> Ref { auto(send!(send!(c, "alloc"), "initWithKey:ascending:selector:", k, up as usize, s)) }
    - "initWithKey:ascending:"(o, k: Ref, up: bool) -> Ref { send!(o, "initWithKey:ascending:selector:", k, up as usize, sel!("compare:")) }
    - "initWithKey:ascending:selector:"(o, k: Ref, up: bool, s: Sel) -> Ref { keep(o, 1, k); write(o, 2, up as usize); write(o, 3, s); o }
    - "key"(o) -> Ref { field(o, 1) }
    - "ascending"(o) -> bool { field(o, 2) != 0 }
    - "selector"(o) -> Sel { field(o, 3) }
    - "compareObject:toObject:"(o, a: Ref, b: Ref) -> isize {
        let v = |x| if field(o, 1) == 0 { x } else { send!(x, "valueForKeyPath:", field(o, 1)) };
        let (a, b) = (v(a), v(b));
        let c = if a == 0 || b == 0 { (a != 0) as isize - (b != 0) as isize } else { core::mem::transmute::<*const (), extern "C" fn(Ref, Sel, Ref) -> isize>(objc_msgSend as *const ())(a, field(o, 3), b) };
        if field(o, 2) != 0 { c } else { -c }
    }
    - "reversedSortDescriptor"(o) -> Ref { auto(send!(send!(&raw const NSSortDescriptor as Ref, "alloc"), "initWithKey:ascending:selector:", field(o, 1), (field(o, 2) == 0) as usize, field(o, 3))) }
    - "copyWithZone:"(o, _z: usize) -> Ref { objc_retain(o) }
}

// Un oggetto letto per nome.
/// Un valore com'è nella memoria del programma, diventato oggetto.
pub unsafe fn wrap(t: &[u8], p: *const u8) -> Ref {
    let t = &t[t.iter().take_while(|c| b"rnNoORV".contains(c)).count()..];
    let i = |v: i64| number(v);
    match t.first() {
        Some(b'@' | b'#') => *(p as *const Ref),
        Some(b'B') => if *p != 0 { kCFBooleanTrue as Ref } else { kCFBooleanFalse as Ref }, Some(b'c') => i(*(p as *const i8) as i64), Some(b'C') => i(*p as i64), Some(b's') => i(*(p as *const i16) as i64), Some(b'S') => i(*(p as *const u16) as i64),
        Some(b'i' | b'l') => i(*(p as *const i32) as i64), Some(b'I' | b'L') => i(*(p as *const u32) as i64), Some(b'q' | b'Q') => i(*(p as *const i64)), Some(b'f') => auto(made(Real(*(p as *const f32) as f64, 5))), Some(b'd') => auto(made(Real(*(p as *const f64), 6))),
        Some(b'v') | None => 0, _ => { let k = auto(made(Data([t, b"\0"].concat()))); send!(&raw const NSValue as Ref, "valueWithBytes:objCType:", p, data(k).as_ptr()) }
    }
}
/// Il contrario: un oggetto scritto dove il programma vuole quel tipo.
pub unsafe fn unwrap(t: &[u8], v: Ref, p: *mut u8) {
    let t = &t[t.iter().take_while(|c| b"rnNoORV".contains(c)).count()..];
    let n = || if v == 0 || ours(v) { int(v) } else { send!(v, "longLongValue" => i64) };
    let f = || if v == 0 || ours(v) && matches!(body(v), Int(..) | Real(..) | Bool(_)) { real(v) } else { send!(v, "doubleValue" => f64) };
    match t.first() {
        Some(b'@' | b'#') => *(p as *mut Ref) = v, Some(b'B' | b'c' | b'C') => *p = n() as u8, Some(b's' | b'S') => *(p as *mut i16) = n() as i16, Some(b'i' | b'I' | b'l' | b'L') => *(p as *mut i32) = n() as i32, Some(b'q' | b'Q') => *(p as *mut i64) = n(),
        Some(b'f') => *(p as *mut f32) = f() as f32, Some(b'd') => *(p as *mut f64) = f(), _ => if v != 0 { send!(v, "getValue:", p => ()) },
    }
}
unsafe fn cap(k: &str) -> String { let mut c = k.chars(); c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect()) }
unsafe fn known(o: Ref, n: &str) -> Option<(Sel, Vec<u8>)> { let s = sel_registerName([n, "\0"].concat().as_ptr()); let m = class_getInstanceMethod(object_getClass(o) as *mut Class, s); (!m.is_null()).then(|| (s, bytes(method_getTypeEncoding(m)).to_vec())) }
unsafe fn inner(o: Ref, k: &str) -> Option<(*mut u8, Vec<u8>)> { [["_", k].concat(), ["_is", &cap(k)].concat(), k.into(), ["is", &cap(k)].concat()].iter().find_map(|n| line(object_getClass(o) as *mut Class).find_map(|c| rw(c).ivars.iter().find(|&&i| bytes((*i).name) == n.as_bytes()).map(|&i| ((o + *(*i).at as usize) as *mut u8, bytes((*i).types).to_vec())))) }
/// `@count`, `@sum.prezzo` e gli altri.
unsafe fn whole_list(o: Ref, op: &str, path: Ref) -> Ref {
    let v: Vec<Ref> = things(o).into_iter().map(|x| if path == 0 { x } else { send!(x, "valueForKeyPath:", path) }).collect();
    let n = |v: &[Ref]| v.iter().map(|&x| real(x)).sum::<f64>();
    match op {
        "@count" => number(v.len() as i64), "@sum" => auto(made(Real(n(&v), 6))), "@avg" => auto(made(Real(if v.is_empty() { 0.0 } else { n(&v) / v.len() as f64 }, 6))),
        "@max" | "@min" => { let mut v = v; by_sel(&mut v, sel!("compare:")); (if op == "@max" { v.last() } else { v.first() }).copied().unwrap_or(0) }
        "@distinctUnionOfObjects" => listing(things(auto(made(Set(group(&v)))))), "@unionOfObjects" => listing(v), _ => 0,
    }
}
more! { NSObject;
    + "accessInstanceVariablesDirectly"(_c) -> bool { true }
    - "valueForKey:"(o, k: Ref) -> Ref {
        let k = string(k);
        if let Some((s, t)) = [["get", &cap(&k)].concat(), k.clone(), ["is", &cap(&k)].concat(), ["_", &k].concat()].iter().find_map(|n| known(o, n)) {
            let mut out = [0u64; 8];
            let t = runtime::parts(&t)[0].to_vec();
            notes::invoke(o, s, &[&t[..], b"@:"].concat(), &[], out.as_mut_ptr().cast());
            return wrap(&t, out.as_ptr().cast());
        }
        if let Some((p, t)) = inner(o, &k) { return wrap(&t, p); }
        send!(o, "valueForUndefinedKey:", words(&k))
    }
    - "setValue:forKey:"(o, v: Ref, k: Ref) {
        let k = string(k);
        if let Some((s, t)) = [["set", &cap(&k), ":"].concat(), ["_set", &cap(&k), ":"].concat()].iter().find_map(|n| known(o, n)) {
            let t = runtime::parts(&t)[3].to_vec();
            let mut a = [0u64; 8];
            if v == 0 && t[0] != b'@' { return send!(o, "setNilValueForKey:", words(&k) => ()); }
            unwrap(&t, v, a.as_mut_ptr().cast());
            return notes::invoke(o, s, &[b"v@:", &t[..]].concat(), &[a.as_ptr().cast()], core::ptr::null_mut());
        }
        if let Some((p, t)) = inner(o, &k) { return if t[0] == b'@' { objc_storeStrong(p as *mut Ref, v) } else { unwrap(&t, v, p) }; }
        send!(o, "setValue:forUndefinedKey:", v, words(&k) => ())
    }
    - "valueForKeyPath:"(o, p: Ref) -> Ref {
        let t = string(p);
        match t.split_once('.') { None => send!(o, "valueForKey:", p), Some((a, b)) if a.starts_with('@') => whole_list(o, a, words(b)), Some((a, b)) => { let x = send!(o, "valueForKey:", words(a)); send!(x, "valueForKeyPath:", words(b)) } }
    }
    - "setValue:forKeyPath:"(o, v: Ref, p: Ref) { let t = string(p); match t.split_once('.') { None => send!(o, "setValue:forKey:", v, p), Some((a, b)) => { let x = send!(o, "valueForKey:", words(a)); send!(x, "setValue:forKeyPath:", v, words(b)) } }; }
    - "valueForUndefinedKey:"(o, k: Ref) -> Ref { block::fault("NSUnknownKeyException", &alloc::format!("[{} valueForUndefinedKey:]: this class is not key value coding-compliant for the key {}.", string(send!(o, "description")), string(k))) }
    - "setValue:forUndefinedKey:"(o, _v: Ref, k: Ref) { block::fault("NSUnknownKeyException", &alloc::format!("[{} setValue:forUndefinedKey:]: this class is not key value coding-compliant for the key {}.", string(send!(o, "description")), string(k))) }
    - "setNilValueForKey:"(o, k: Ref) { block::fault("NSInvalidArgumentException", &alloc::format!("[{} setNilValueForKey]: could not set nil as the value for the key {}.", string(send!(o, "description")), string(k))) }
    - "dictionaryWithValuesForKeys:"(o, l: Ref) -> Ref { let mut m = Map::new(usual(), usual()); for k in things(l) { let v = send!(o, "valueForKey:", k); add(&mut m, k, if v == 0 { kCFNull as Ref } else { v }); } auto(made(Dict(m))) }
    - "setValuesForKeysWithDictionary:"(o, d: Ref) { for (k, v) in both(d) { send!(o, "setValue:forKey:", if v == kCFNull as Ref { 0 } else { v }, k); } }
}
