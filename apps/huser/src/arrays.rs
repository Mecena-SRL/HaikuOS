//! Gli elenchi di `comctl32`: di puntatori (`DPA`) e di cose tutte grandi uguali (`DSA`). Chi li usa ne legge da sé i primi
//! due campi, quante cose ci sono e dove.
use crate::*;
use alloc::boxed::Box;

#[repr(C)]
pub struct List<T> { n: i32, p: *mut T, v: Vec<T>, size: usize }
type Each = unsafe extern "system" fn(usize, usize) -> i32;
type Order = unsafe extern "system" fn(usize, usize, isize) -> i32;

impl<T> List<T> {
    fn new(size: usize) -> *mut List<T> { Box::into_raw(Box::new(List { n: 0, p: core::ptr::null_mut(), v: Vec::new(), size })) }
    fn with<R>(&mut self, f: impl FnOnce(&mut Vec<T>) -> R) -> R {
        let r = f(&mut self.v);
        (self.n, self.p) = ((self.v.len() / self.size.max(1)) as i32, self.v.as_mut_ptr());
        r
    }
}
impl List<u8> {
    unsafe fn at(&self, i: i32) -> *mut u8 { if (0..self.n).contains(&i) { self.p.add(i as usize * self.size) } else { core::ptr::null_mut() } }
}
unsafe fn free<T>(l: *mut List<T>) -> i32 { if !l.is_null() { drop(Box::from_raw(l)); } !l.is_null() as i32 }

w! {
    fn DPA_Create(_grow: i32) -> *mut List<usize> { List::new(1) }
    fn DPA_CreateEx(_grow: i32, _heap: usize) -> *mut List<usize> { List::new(1) }
    fn DPA_Destroy(l: *mut List<usize>) -> i32 { free(l) }
    fn DPA_DestroyCallback(l: *mut List<usize>, f: Each, x: usize) { DPA_EnumCallback(l, f, x); free(l); }
    fn DPA_EnumCallback(l: *mut List<usize>, f: Each, x: usize) { if let Some(l) = l.as_mut() { for i in 0..l.v.len() { if l.v.get(i).is_some_and(|&p| f(p, x) == 0) { break; } } } }
    fn DPA_Grow(_l: *mut List<usize>, _n: i32) -> i32 { 1 }
    fn DPA_GetSize(l: *const List<usize>) -> u64 { l.as_ref().map_or(0, |l| (l.v.len() * P) as u64) }
    fn DPA_Clone(l: *const List<usize>, to: *mut List<usize>) -> *mut List<usize> {
        let to = if to.is_null() { List::new(1) } else { to };
        (*to).with(|v| v.clone_from(&(*l).v));
        to
    }
    fn DPA_GetPtr(l: *const List<usize>, i: isize) -> usize { l.as_ref().and_then(|l| l.v.get(i as usize)).copied().unwrap_or(0) }
    fn DPA_GetPtrIndex(l: *const List<usize>, p: usize) -> i32 { l.as_ref().and_then(|l| l.v.iter().position(|&x| x == p)).map_or(-1, |i| i as i32) }
    fn DPA_InsertPtr(l: *mut List<usize>, i: i32, p: usize) -> i32 { if l.is_null() || i < 0 { return -1; } (*l).with(|v| { let i = (i as usize).min(v.len()); v.insert(i, p); i as i32 }) }
    fn DPA_SetPtr(l: *mut List<usize>, i: i32, p: usize) -> i32 { if l.is_null() || !(0..1 << 24).contains(&i) { return 0; } (*l).with(|v| { if v.len() <= i as usize { v.resize(i as usize + 1, 0); } v[i as usize] = p }); 1 }
    fn DPA_DeletePtr(l: *mut List<usize>, i: i32) -> usize { if l.is_null() || i < 0 || i >= (*l).n { return 0; } (*l).with(|v| v.remove(i as usize)) }
    fn DPA_DeleteAllPtrs(l: *mut List<usize>) -> i32 { if l.is_null() { return 0; } (*l).with(Vec::clear); 1 }
    fn DPA_Sort(l: *mut List<usize>, f: Order, x: isize) -> i32 { (*l).with(|v| v.sort_by(|&a, &b| f(a, b, x).cmp(&0))); 1 }
    /// `how`: 1 l'elenco è in ordine, 2 e 4 va bene anche il posto dove andrebbe.
    fn DPA_Search(l: *const List<usize>, p: usize, from: i32, f: Order, x: isize, how: u32) -> i32 {
        let v = &(*l).v;
        if how & 1 == 0 { return (from.max(0) as usize..v.len()).find(|&i| f(p, v[i], x) == 0).map_or(-1, |i| i as i32); }
        let i = v.partition_point(|&q| f(p, q, x) > 0);
        if how & 6 != 0 || i < v.len() && f(p, v[i], x) == 0 { i as i32 } else { -1 }
    }

    fn DSA_Create(size: i32, _grow: i32) -> *mut List<u8> { List::new(size.max(1) as usize) }
    fn DSA_Destroy(l: *mut List<u8>) -> i32 { free(l) }
    fn DSA_DestroyCallback(l: *mut List<u8>, f: Each, x: usize) { DSA_EnumCallback(l, f, x); free(l); }
    fn DSA_EnumCallback(l: *mut List<u8>, f: Each, x: usize) { if let Some(l) = l.as_mut() { let mut i = 0; while i < l.n && f(l.at(i) as usize, x) != 0 { i += 1; } } }
    fn DSA_GetSize(l: *const List<u8>) -> u64 { l.as_ref().map_or(0, |l| l.v.len() as u64) }
    fn DSA_Clone(l: *const List<u8>) -> *mut List<u8> { let to = List::new((*l).size); (*to).with(|v| v.clone_from(&(*l).v)); to }
    fn DSA_GetItemPtr(l: *const List<u8>, i: i32) -> *mut u8 { l.as_ref().map_or(core::ptr::null_mut(), |l| l.at(i)) }
    fn DSA_GetItem(l: *const List<u8>, i: i32, o: *mut u8) -> i32 { let p = DSA_GetItemPtr(l, i); if !p.is_null() { core::ptr::copy(p, o, (*l).size); } !p.is_null() as i32 }
    fn DSA_InsertItem(l: *mut List<u8>, i: i32, p: *const u8) -> i32 { if l.is_null() || i < 0 { return -1; } let (i, k) = (i.min((*l).n), (*l).size); let b = core::slice::from_raw_parts(p, k).to_vec(); (*l).with(|v| _ = v.splice(i as usize * k..i as usize * k, b)); i }
    fn DSA_SetItem(l: *mut List<u8>, i: i32, p: *const u8) -> i32 { if l.is_null() || i < 0 { return 0; } if i >= (*l).n { let n = (i as usize + 1) * (*l).size; (*l).with(|v| v.resize(n, 0)); } core::ptr::copy(p, (*l).at(i), (*l).size); 1 }
    fn DSA_DeleteItem(l: *mut List<u8>, i: i32) -> i32 { if l.is_null() || i < 0 || i >= (*l).n { return 0; } let (i, k) = (i as usize, (*l).size); (*l).with(|v| _ = v.drain(i * k..(i + 1) * k)); 1 }
    fn DSA_DeleteAllItems(l: *mut List<u8>) -> i32 { if l.is_null() { return 0; } (*l).with(Vec::clear); 1 }
    fn DSA_Sort(l: *mut List<u8>, f: Order, x: isize) -> i32 {
        let k = (*l).size;
        (*l).with(|v| {
            let mut all: Vec<Vec<u8>> = v.chunks_exact(k).map(<[u8]>::to_vec).collect();
            all.sort_by(|a, b| f(a.as_ptr() as usize, b.as_ptr() as usize, x).cmp(&0));
            *v = all.concat();
        });
        1
    }
}
