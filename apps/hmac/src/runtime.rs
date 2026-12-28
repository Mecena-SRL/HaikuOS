//! Le funzioni con cui un programma guarda e cambia classi, metodi, campi e protocolli (`objc/runtime.h`), e `NSObject`.
use crate::objc::*;
use crate::*;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::{null, null_mut};

type Ptr = *mut Class;
/// Un elenco che il programma libera con `free`, chiuso da uno zero.
unsafe fn array(v: &[usize], n: *mut u32) -> *mut usize { if !n.is_null() { *n = v.len() as u32; } if v.is_empty() { null_mut() } else { give(&[v, &[0]].concat()) } }

/// Un tipo in fondo a `t`: quanti caratteri occupa.
pub fn span(t: &[u8]) -> usize {
    let mut i = 0;
    while i < t.len() && b"rnNoORVA".contains(&t[i]) { i += 1; }
    let Some(&c) = t.get(i) else { return i };
    match c {
        b'^' => i + 1 + span(&t[i + 1..]),
        b'{' | b'(' | b'[' => { let (mut deep, mut k) = (0, i); while k < t.len() { match t[k] { b'{' | b'(' | b'[' => deep += 1, b'}' | b')' | b']' => { deep -= 1; if deep == 0 { return k + 1; } } b'"' => while k + 1 < t.len() && t[k + 1] != b'"' { k += 1; }, _ => {} } k += 1; } k }
        b'@' => { let mut k = i + 1; if t.get(k) == Some(&b'?') { k += 1; } if t.get(k) == Some(&b'"') { k += 2 + t[k + 1..].iter().take_while(|&&c| c != b'"').count(); } k }
        b'b' => i + 1 + t[i + 1..].iter().take_while(|c| c.is_ascii_digit()).count(),
        _ => i + 1,
    }
}
/// I tipi di un metodo: prima quello della risposta, poi gli argomenti. I numeri in mezzo non servono.
pub fn parts(t: &[u8]) -> Vec<&[u8]> {
    let (mut i, mut v) = (0, Vec::new());
    while i < t.len() { let n = span(&t[i..]).max(1); v.push(&t[i..i + n]); i += n; while i < t.len() && (t[i].is_ascii_digit() || t[i] == b'-' || t[i] == b'+') { i += 1; } }
    v
}
unsafe fn kind(m: *const Method, i: usize) -> Option<Vec<u8>> { Some([parts(bytes((*m).types)).get(i)?, &b"\0"[..]].concat()) }
unsafe fn fill(o: *mut u8, n: usize, t: Option<Vec<u8>>) { if n > 0 { *o = 0; put(o, n, t.as_deref().unwrap_or(b"\0").split_last().map_or(b"", |t| t.1)); } }
/// `T@"NSString",C,N,V_name` diviso.
unsafe fn facts(p: *const Prop) -> Vec<(u8, Vec<u8>)> {
    let t = bytes((*p).how);
    let (mut i, mut v) = (0, Vec::new());
    while i < t.len() { let mut k = i + 1; if t[i] == b'T' { k += span(&t[k..]); } while k < t.len() && t[k] != b',' { k += 1; } v.push((t[i], t[i + 1..k].to_vec())); i = k + 1; }
    v
}
/// I metodi di un protocollo: obbligatori o no, dell'oggetto o della classe. Selettore e tipi.
unsafe fn wants(p: *const Protocol, must: bool, inst: bool) -> Vec<(Sel, *const u8)> { entries((*p).lists[if must { 0 } else { 2 } + !inst as usize]).map(|m| { let m = m as *const [usize; 2]; (sel((*m)[0] as *const u8), (*m)[1] as *const u8) }).collect() }
unsafe fn above(p: *const Protocol) -> Vec<*const Protocol> { let l = (*p).above; if l.is_null() { Vec::new() } else { (0..*l).map(|i| *l.add(1 + i) as *const Protocol).collect() } }
unsafe fn follows(p: *const Protocol, q: *const Protocol) -> bool { !p.is_null() && !q.is_null() && (bytes((*p).name) == bytes((*q).name) || above(p).into_iter().any(|p| follows(p, q))) }
unsafe fn ivar(c: Ptr, n: &[u8]) -> *mut Ivar { line(c).find_map(|c| rw(c).ivars.iter().copied().find(|&i| bytes((*i).name) == n)).unwrap_or(null_mut()) }
unsafe fn field(o: Ref, i: *const Ivar) -> *mut Ref { (o + *(*i).at as usize) as *mut Ref }

c! {
    fn sel_registerName(n: *const u8) -> Sel { let k = bytes(n); known(k).unwrap_or_else(|| sel(give(&[k, b"\0"].concat()))) }
    fn sel_getName(s: Sel) -> *const u8 { if s == 0 { c"<null selector>".as_ptr().cast() } else { s as *const u8 } }
    fn sel_isEqual(a: Sel, b: Sel) -> bool { a == b }
    fn sel_isMapped(s: Sel) -> bool { s != 0 }

    fn objc_lookUpClass(n: *const u8) -> Ptr { if n.is_null() { null_mut() } else { named(bytes(n)) } }
    fn objc_getRequiredClass(n: *const u8) -> Ptr { let c = named(bytes(n)); if c.is_null() { say!("Objective-C: manca la classe {}\n", text(n)); sys::abort(); } c }
    fn objc_getMetaClass(n: *const u8) -> Ptr { let c = named(bytes(n)); if c.is_null() { c } else { (*c).isa } }
    fn objc_copyClassList(n: *mut u32) -> *mut usize { array(&everyone(), n) }
    fn objc_getClassList(o: *mut usize, n: i32) -> i32 { let v = everyone(); if !o.is_null() { core::ptr::copy_nonoverlapping(v.as_ptr(), o, v.len().min(n.max(0) as usize)); } v.len() as i32 }
    fn objc_getProtocol(n: *const u8) -> *const Protocol { protocol(bytes(n)) }
    fn objc_allocateClassPair(up: Ptr, n: *const u8, more: usize) -> Ptr { if named(bytes(n)).is_null() { pair(up, give(&[bytes(n), b"\0"].concat()), more) } else { null_mut() } }
    fn objc_registerClassPair(c: Ptr) { enter(c) }
    fn objc_disposeClassPair(c: Ptr) { leave(c) }

    fn object_getClass(o: Ref) -> Ref { if o == 0 { 0 } else { *(o as *const Ref) } }
    fn object_setClass(o: Ref, c: Ptr) -> Ref { if o == 0 { return 0; } rw(c); core::mem::replace(&mut *(o as *mut Ref), c as Ref) }
    fn object_isClass(o: Ref) -> bool { o != 0 && class_isMetaClass(*(o as *const Ptr)) }
    fn object_getClassName(o: Ref) -> *const u8 { class_getName(object_getClass(o) as Ptr) }
    fn object_getIndexedIvars(o: Ref) -> usize { o + (rw(*(o as *const Ptr)).size + 15 & !15) }
    fn object_getIvar(o: Ref, i: *const Ivar) -> Ref { if o == 0 || i.is_null() { 0 } else { *field(o, i) } }
    fn object_setIvar(o: Ref, i: *const Ivar, v: Ref) { if o != 0 && !i.is_null() { *field(o, i) = v; } }
    fn object_setIvarWithStrongDefault(o: Ref, i: *const Ivar, v: Ref) { if o != 0 && !i.is_null() { objc_storeStrong(field(o, i), v); } }
    fn object_getInstanceVariable(o: Ref, n: *const u8, p: *mut Ref) -> *mut Ivar { let i = ivar(object_getClass(o) as Ptr, bytes(n)); if !p.is_null() { *p = object_getIvar(o, i); } i }
    fn object_setInstanceVariable(o: Ref, n: *const u8, v: Ref) -> *mut Ivar { let i = ivar(object_getClass(o) as Ptr, bytes(n)); object_setIvar(o, i, v); i }
    fn object_copy(o: Ref, more: usize) -> Ref { if o == 0 { return 0; } let c = *(o as *const Ptr); let n = make(c, more); core::ptr::copy_nonoverlapping((o + 8) as *const u8, (n + 8) as *mut u8, rw(c).size - 8 + more); n }
    fn object_dispose(o: Ref) -> Ref { if o != 0 { ruin(o); free(o); } 0 }
    fn objc_destructInstance(o: Ref) -> Ref { if o != 0 { ruin(o); } o }

    fn class_getName(c: Ptr) -> *const u8 { if c.is_null() { c"nil".as_ptr().cast() } else { rw(c).name } }
    fn class_isMetaClass(c: Ptr) -> bool { !c.is_null() && is_meta(c) }
    fn class_getSuperclass(c: Ptr) -> Ptr { if c.is_null() { c } else { (*c).up } }
    fn class_setSuperclass(c: Ptr, up: Ptr) -> Ptr { rw(c); rw(up); (*(*c).isa).up = (*up).isa; let o = core::mem::replace(&mut (*c).up, up); forget(); o }
    fn class_getInstanceSize(c: Ptr) -> usize { if c.is_null() { 0 } else { rw(c).size + 7 & !7 } }
    fn class_getVersion(c: Ptr) -> i32 { if c.is_null() { 0 } else { rw(c).version } }
    fn class_setVersion(c: Ptr, v: i32) { if !c.is_null() { rw(c).version = v; } }
    fn class_getImageName(c: Ptr) -> *const u8 { let mut i: dyld::Info = core::mem::zeroed(); dyld::dladdr(c as usize, &mut i); i.file }
    fn class_createInstance(c: Ptr, more: usize) -> Ref { if c.is_null() { 0 } else { make(c, more) } }
    fn class_getInstanceVariable(c: Ptr, n: *const u8) -> *mut Ivar { ivar(c, bytes(n)) }
    fn class_getClassVariable(_c: Ptr, _n: *const u8) -> *mut Ivar { null_mut() }
    fn class_copyIvarList(c: Ptr, n: *mut u32) -> *mut usize { array(&if c.is_null() { Vec::new() } else { rw(c).ivars.iter().map(|&i| i as usize).collect() }, n) }
    fn class_getIvarLayout(_c: Ptr) -> *const u8 { null() }
    fn class_getWeakIvarLayout(_c: Ptr) -> *const u8 { null() }
    fn class_setIvarLayout(_c: Ptr, _l: *const u8) {}
    fn class_setWeakIvarLayout(_c: Ptr, _l: *const u8) {}
    /// Solo a una classe ancora in costruzione.
    fn class_addIvar(c: Ptr, n: *const u8, size: usize, al: u8, t: *const u8) -> bool {
        if c.is_null() || !ivar(c, bytes(n)).is_null() { return false; }
        let w = rw(c);
        let at = w.size + (1 << al) - 1 & !((1 << al) - 1);
        w.size = at + size;
        w.ivars.push(give(&[Ivar { at: give(&[at as i32, 0]), name: give(&[bytes(n), b"\0"].concat()), types: give(&[bytes(t), b"\0"].concat()), align: al as u32, size: size as u32 }]));
        true
    }
    fn class_addMethod(c: Ptr, s: Sel, f: usize, t: *const u8) -> bool { if c.is_null() || rw(c).own.contains_key(&s) { return false; } add(c, s, f, t); true }
    fn class_replaceMethod(c: Ptr, s: Sel, f: usize, t: *const u8) -> usize { if c.is_null() { return 0; } match rw(c).own.get(&s) { Some(&m) => method_setImplementation(m, f), None => { add(c, s, f, t); 0 } } }
    fn class_getInstanceMethod(c: Ptr, s: Sel) -> *mut Method { method(c, s) }
    fn class_getClassMethod(c: Ptr, s: Sel) -> *mut Method { if c.is_null() { null_mut() } else { method(if is_meta(c) { c } else { (*c).isa }, s) } }
    fn class_getMethodImplementation(c: Ptr, s: Sel) -> usize { if c.is_null() { return 0; } let m = method(c, s); if m.is_null() { forward as *const () as usize } else { (*m).imp } }
    fn class_getMethodImplementation_stret(c: Ptr, s: Sel) -> usize { let m = method(c, s); if m.is_null() { forward_stret as *const () as usize } else { (*m).imp } }
    fn class_respondsToSelector(c: Ptr, s: Sel) -> bool { !method(c, s).is_null() }
    fn class_copyMethodList(c: Ptr, n: *mut u32) -> *mut usize { array(&if c.is_null() { Vec::new() } else { rw(c).own.values().map(|&m| m as usize).collect() }, n) }
    fn class_conformsToProtocol(c: Ptr, p: *const Protocol) -> bool { !c.is_null() && !p.is_null() && rw(c).protocols.iter().any(|&q| follows(q, p)) }
    fn class_copyProtocolList(c: Ptr, n: *mut u32) -> *mut usize { array(&if c.is_null() { Vec::new() } else { rw(c).protocols.iter().map(|&p| p as usize).collect() }, n) }
    fn class_addProtocol(c: Ptr, p: *const Protocol) -> bool { if class_conformsToProtocol(c, p) { return false; } rw(c).protocols.push(p); true }
    fn class_addProperty(c: Ptr, n: *const u8, a: *const [*const u8; 2], k: u32) -> bool { if c.is_null() || !class_getProperty(c, n).is_null() { return false; } let how: Vec<alloc::string::String> = (0..k as usize).map(|i| { let q = &*a.add(i); [text(q[0]), text(q[1])].concat() }).collect(); rw(c).props.push(Prop { name: alloc::boxed::Box::leak([bytes(n), &[0]].concat().into_boxed_slice()).as_ptr(), how: alloc::boxed::Box::leak((how.join(",") + "\0").into_bytes().into_boxed_slice()).as_ptr() }); true }
    fn class_getProperty(c: Ptr, n: *const u8) -> *const Prop { let n = bytes(n); line(c).find_map(|c| rw(c).props.iter().find(|p| bytes(p.name) == n)).map_or(null(), |p| p) }
    fn class_copyPropertyList(c: Ptr, n: *mut u32) -> *mut usize { array(&if c.is_null() { Vec::new() } else { rw(c).props.iter().map(|p| p as *const Prop as usize).collect() }, n) }

    fn method_getName(m: *const Method) -> Sel { if m.is_null() { 0 } else { (*m).sel } }
    fn method_getImplementation(m: *const Method) -> usize { if m.is_null() { 0 } else { (*m).imp } }
    fn method_getTypeEncoding(m: *const Method) -> *const u8 { if m.is_null() { null() } else { (*m).types } }
    fn method_setImplementation(m: *mut Method, f: usize) -> usize { if m.is_null() { return 0; } let o = core::mem::replace(&mut (*m).imp, f); forget(); o }
    fn method_exchangeImplementations(a: *mut Method, b: *mut Method) { if !a.is_null() && !b.is_null() { core::mem::swap(&mut (*a).imp, &mut (*b).imp); forget(); } }
    fn method_getNumberOfArguments(m: *const Method) -> u32 { parts(bytes((*m).types)).len() as u32 - 1 }
    fn method_copyReturnType(m: *const Method) -> *mut u8 { kind(m, 0).map_or(null_mut(), |t| give(&t)) }
    fn method_copyArgumentType(m: *const Method, i: u32) -> *mut u8 { kind(m, i as usize + 1).map_or(null_mut(), |t| give(&t)) }
    fn method_getReturnType(m: *const Method, o: *mut u8, n: usize) { fill(o, n, kind(m, 0)) }
    fn method_getArgumentType(m: *const Method, i: u32, o: *mut u8, n: usize) { fill(o, n, kind(m, i as usize + 1)) }
    fn method_getDescription(m: *const Method) -> *const Method { m }

    fn ivar_getName(i: *const Ivar) -> *const u8 { if i.is_null() { null() } else { (*i).name } }
    fn ivar_getTypeEncoding(i: *const Ivar) -> *const u8 { if i.is_null() { null() } else { (*i).types } }
    fn ivar_getOffset(i: *const Ivar) -> isize { *(*i).at as isize }
    fn property_getName(p: *const Prop) -> *const u8 { (*p).name }
    fn property_getAttributes(p: *const Prop) -> *const u8 { if p.is_null() { null() } else { (*p).how } }
    fn property_copyAttributeValue(p: *const Prop, n: *const u8) -> *mut u8 { facts(p).into_iter().find(|f| f.0 == *n).map_or(null_mut(), |f| give(&[&f.1[..], b"\0"].concat())) }
    fn property_copyAttributeList(p: *const Prop, n: *mut u32) -> *mut usize { let v: Vec<usize> = facts(p).into_iter().flat_map(|f| [give(&[f.0, 0]) as usize, give(&[&f.1[..], b"\0"].concat()) as usize]).collect(); let r = array(&v, n); if !n.is_null() { *n /= 2; } r }

    fn protocol_getName(p: *const Protocol) -> *const u8 { (*p).name }
    fn protocol_isEqual(a: *const Protocol, b: *const Protocol) -> bool { a == b || !a.is_null() && !b.is_null() && bytes((*a).name) == bytes((*b).name) }
    fn protocol_conformsToProtocol(a: *const Protocol, b: *const Protocol) -> bool { follows(a, b) }
    fn protocol_copyProtocolList(p: *const Protocol, n: *mut u32) -> *mut usize { array(&above(p).into_iter().map(|p| p as usize).collect::<Vec<_>>(), n) }
    fn protocol_copyMethodDescriptionList(p: *const Protocol, must: bool, inst: bool, n: *mut u32) -> *mut usize { let v: Vec<usize> = wants(p, must, inst).into_iter().flat_map(|m| [m.0, m.1 as usize]).collect(); let r = array(&v, n); if !n.is_null() { *n /= 2; } r }
}
also! { "sel_getUid" sel_registerName; "objc_getClass" objc_lookUpClass; "class_getInstanceMethodImplementation" class_getMethodImplementation; }

/// `protocol_getMethodDescription` rende due parole nei registri.
#[repr(C)]
pub struct Two(usize, usize);
unsafe extern "C" fn description(p: *const Protocol, s: Sel, must: bool, inst: bool) -> Two {
    wants(p, must, inst).into_iter().find(|m| m.0 == s).map(|m| Two(m.0, m.1 as usize)).or_else(|| above(p).into_iter().map(|q| description(q, s, must, inst)).find(|d| d.0 != 0)).unwrap_or(Two(0, 0))
}
also! { "protocol_getMethodDescription" description; }

unsafe fn imp(o: Ref, s: Sel) -> usize { let c = object_getClass(o) as Ptr; class_getMethodImplementation(c, s) }
/// Il nome di una classe e, se serve, dov'è l'oggetto.
pub unsafe fn plain(o: Ref) -> String { alloc::format!("<{}: 0x{:x}>", name_of(o), o) }

class! { NSObject;
    + "load"(_c) {}
    + "initialize"(_c) {}
    + "alloc"(c) -> Ref { send!(c, "allocWithZone:", 0usize) }
    + "allocWithZone:"(c, _z: usize) -> Ref { make(c as Ptr, 0) }
    + "new"(c) -> Ref { let o = send!(c, "alloc"); send!(o, "init") }
    + "class"(c) -> Ref { c }
    + "superclass"(c) -> *mut Class { (*(c as Ptr)).up }
    + "retain"(c) -> Ref { c }
    + "release"(_c) {}
    + "autorelease"(c) -> Ref { c }
    + "retainCount"(_c) -> usize { usize::MAX }
    + "copyWithZone:"(c, _z: usize) -> Ref { c }
    + "mutableCopyWithZone:"(c, _z: usize) -> Ref { c }
    + "isSubclassOfClass:"(c, k: Ref) -> bool { line(c as Ptr).any(|c| c as Ref == k) }
    + "instancesRespondToSelector:"(c, s: Sel) -> bool { class_respondsToSelector(c as Ptr, s) }
    + "instanceMethodForSelector:"(c, s: Sel) -> usize { class_getMethodImplementation(c as Ptr, s) }
    + "conformsToProtocol:"(c, p: *const Protocol) -> bool { line(c as Ptr).any(|c| class_conformsToProtocol(c, p)) }
    + "resolveInstanceMethod:"(_c, _s: Sel) -> bool { false }
    + "resolveClassMethod:"(_c, _s: Sel) -> bool { false }
    + "description"(c) -> Ref { objc_autorelease(cf::new(&text(class_getName(c as Ptr)))) }
    + "setVersion:"(c, v: isize) { class_setVersion(c as Ptr, v as i32) }
    + "version"(c) -> isize { class_getVersion(c as Ptr) as isize }
    - "init"(o) -> Ref { o }
    - "dealloc"(o) { object_dispose(o); }
    - "finalize"(_o) {}
    - "retain"(o) -> Ref { hold(o); o }
    - "release"(o) { let_go(o) }
    - "autorelease"(o) -> Ref { thread::me().pool.push(o); o }
    - "retainCount"(o) -> usize { front(o).refs.load(core::sync::atomic::Ordering::Relaxed) }
    - "self"(o) -> Ref { o }
    - "class"(o) -> Ref { object_getClass(o) }
    - "superclass"(o) -> *mut Class { (**(o as *const Ptr)).up }
    - "zone"(_o) -> usize { 0 }
    - "isProxy"(_o) -> bool { false }
    - "isEqual:"(o, k: Ref) -> bool { o == k }
    - "hash"(o) -> usize { o }
    - "isKindOfClass:"(o, c: *const Class) -> bool { is_kind(o, c) }
    - "isMemberOfClass:"(o, c: Ref) -> bool { object_getClass(o) == c }
    - "respondsToSelector:"(o, s: Sel) -> bool { class_respondsToSelector(object_getClass(o) as Ptr, s) }
    - "conformsToProtocol:"(o, p: *const Protocol) -> bool { line(object_getClass(o) as Ptr).any(|c| class_conformsToProtocol(c, p)) }
    - "methodForSelector:"(o, s: Sel) -> usize { imp(o, s) }
    - "performSelector:"(o, s: Sel) -> Ref { core::mem::transmute::<*const (), unsafe extern "C" fn(Ref, Sel) -> Ref>(objc_msgSend as *const ())(o, s) }
    - "performSelector:withObject:"(o, s: Sel, a: Ref) -> Ref { core::mem::transmute::<*const (), unsafe extern "C" fn(Ref, Sel, Ref) -> Ref>(objc_msgSend as *const ())(o, s, a) }
    - "performSelector:withObject:withObject:"(o, s: Sel, a: Ref, b: Ref) -> Ref { core::mem::transmute::<*const (), unsafe extern "C" fn(Ref, Sel, Ref, Ref) -> Ref>(objc_msgSend as *const ())(o, s, a, b) }
    - "copy"(o) -> Ref { send!(o, "copyWithZone:", 0usize) }
    - "mutableCopy"(o) -> Ref { send!(o, "mutableCopyWithZone:", 0usize) }
    - "description"(o) -> Ref { objc_autorelease(cf::new(&plain(o))) }
    - "className"(o) -> Ref { found::words(&name_of(o)) } - "debugDescription"(o) -> Ref { send!(o, "description") }
    - "forwardingTargetForSelector:"(_o, _s: Sel) -> Ref { 0 }
    - "doesNotRecognizeSelector:"(o, s: Sel) {
        let k = is_meta(object_getClass(o) as Ptr);
        let w = alloc::format!("{}[{} {}]: unrecognized selector sent to {} 0x{:x}", if k { "+" } else { "-" }, if k { text(class_getName(o as Ptr)) } else { name_of(o) }, text(s as *const u8), if k { "class" } else { "instance" }, o);
        block::fault("NSInvalidArgumentException", &w)
    }
}
class! { Protocol: NSObject;
    - "name"(p) -> *const u8 { (*(p as *const Protocol)).name }
    - "retain"(p) -> Ref { p }
    - "release"(_p) {}
    - "autorelease"(p) -> Ref { p }
}
