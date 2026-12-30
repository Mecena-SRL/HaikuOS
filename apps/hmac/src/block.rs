//! I blocchi del C e di Objective-C (`^{ … }`): una funzione con dentro quello che ha preso da dove è stata scritta. Nascono sullo stack;
//! chi li tiene ne fa una copia. La forma è quella pubblica di Clang («Block Implementation Specification»).
use crate::objc::*;
use crate::*;
use core::sync::atomic::{AtomicU32, Ordering::*};

#[repr(C)]
pub struct Block { class: *const Class, flags: AtomicU32, _r: i32, pub run: usize, more: *const usize }
/// Una variabile `__block`: sta in un posto solo, e chi la usa passa da `now`.
#[repr(C)]
struct Shared { class: usize, now: *mut Shared, flags: AtomicU32, size: u32, keep: usize, lose: usize }
/// Chi lo tiene (due alla volta), se è nella memoria comune, se sa copiarsi, se è fisso.
const MANY: u32 = 0xFFFE;
const OWN: u32 = 1 << 24;
const HELPS: u32 = 1 << 25;
const FIXED: u32 = 1 << 28;
const SIGNED: u32 = 1 << 30;

unsafe fn two(f: usize, a: usize, b: usize) { core::mem::transmute::<usize, unsafe extern "C" fn(usize, usize)>(arm::to(f))(a, b) }
/// I tipi di un blocco, se il compilatore li ha scritti.
pub unsafe fn types(b: *const Block) -> Option<*const u8> { let f = (*b).flags.load(Relaxed); (f & SIGNED != 0).then(|| *(*b).more.add(if f & HELPS != 0 { 4 } else { 2 }) as *const u8) }

c! {
    fn _Block_copy(b: *mut Block) -> *mut Block {
        if b.is_null() { return b; }
        let f = (*b).flags.load(Relaxed);
        if f & FIXED != 0 { return b; }
        if f & OWN != 0 { (*b).flags.fetch_add(2, Relaxed); return b; }
        let d = (*b).more;
        let n = malloc::malloc(*d.add(1)) as *mut Block;
        core::ptr::copy_nonoverlapping(b as *const u8, n as *mut u8, *d.add(1));
        (*n).flags = AtomicU32::new(f & !(MANY | 1) | OWN | 2);
        (*n).class = &raw const NSMallocBlock.class;
        if f & HELPS != 0 { two(*d.add(2), n as usize, b as usize); }
        n
    }
    fn _Block_release(b: *mut Block) {
        if b.is_null() || (*b).flags.load(Relaxed) & FIXED != 0 || (*b).flags.load(Relaxed) & OWN == 0 || (*b).flags.fetch_sub(2, AcqRel) & MANY != 2 { return; }
        if (*b).flags.load(Relaxed) & HELPS != 0 { two(*(*b).more.add(3), b as usize, 0); }
        malloc::free(b.cast())
    }
    fn _Block_object_assign(to: *mut usize, o: usize, how: i32) {
        *to = match how & !16 { 3 if how & 16 == 0 => objc_retain(o), 7 if how & 16 == 0 => _Block_copy(o as *mut Block) as usize, 8 => share(o as *mut Shared) as usize, _ => o };
    }
    fn _Block_object_dispose(o: usize, how: i32) { match how { 3 => objc_release(o), 7 => _Block_release(o as *mut Block), 8 | 24 => unshare(o as *mut Shared), _ => {} } }
    fn _Block_has_signature(b: *const Block) -> bool { types(b).is_some() }
    fn _Block_signature(b: *const Block) -> *const u8 { types(b).unwrap_or(core::ptr::null()) }
    fn objc_retainBlock(b: *mut Block) -> *mut Block { _Block_copy(b) }
}
unsafe fn share(s: *mut Shared) -> *mut Shared {
    let n = (*s).now;
    if (*n).flags.load(Relaxed) & OWN != 0 { (*n).flags.fetch_add(2, Relaxed); return n; }
    let c = malloc::malloc((*s).size as usize) as *mut Shared;
    core::ptr::copy_nonoverlapping(s as *const u8, c as *mut u8, (*s).size as usize);
    // Una per chi copia, una per lo stack che la usa ancora.
    let f = (*s).flags.load(Relaxed);
    ((*c).class, (*c).now, (*c).flags) = (0, c, AtomicU32::new(f & !MANY | OWN | 4));
    (*s).now = c;
    if f & HELPS != 0 { two((*s).keep, c as usize, s as usize); }
    c
}
unsafe fn unshare(s: *mut Shared) {
    let n = (*s).now;
    if (*n).flags.load(Relaxed) & OWN == 0 || (*n).flags.fetch_sub(2, AcqRel) & MANY != 2 { return; }
    if (*n).flags.load(Relaxed) & HELPS != 0 { two((*n).lose, n as usize, 0); }
    malloc::free(n.cast())
}

class! { NSBlock: NSObject;
    - "copy"(b) -> Ref { _Block_copy(b as *mut Block) as Ref }
    - "copyWithZone:"(b, _z: usize) -> Ref { _Block_copy(b as *mut Block) as Ref }
    - "retain"(b) -> Ref { _Block_copy(b as *mut Block) as Ref }
    - "release"(b) { _Block_release(b as *mut Block) }
    - "autorelease"(b) -> Ref { thread::me().pool.push(b); b }
    - "retainCount"(b) -> usize { ((*(b as *const Block)).flags.load(Relaxed) & MANY) as usize / 2 }
    - "invoke"(b) { two((*(b as *const Block)).run, b, 0) }
}
class! { NSStackBlock: NSBlock; }
class! { NSMallocBlock: NSBlock; }
class! { NSGlobalBlock: NSBlock; }
also! { "_NSConcreteStackBlock" &raw const NSStackBlock; "_NSConcreteMallocBlock" &raw const NSMallocBlock; "_NSConcreteGlobalBlock" &raw const NSGlobalBlock; }

pub use crate::notes::raise as fault;
/// Un blocco nostro: la funzione riceve il blocco, e dopo la testa ci trova le cose di `with`. Quelle che teneva le lascia lei.
pub unsafe fn own(run: usize, with: &[usize]) -> usize {
    static SHAPE: [usize; 2] = [0, 0];
    let b = malloc::malloc(size_of::<Block>() + with.len() * 8) as *mut Block;
    b.write(Block { class: &raw const NSMallocBlock.class, flags: AtomicU32::new(OWN | 2), _r: 0, run, more: SHAPE.as_ptr() });
    core::ptr::copy_nonoverlapping(with.as_ptr(), b.add(1).cast(), with.len());
    b as usize
}
