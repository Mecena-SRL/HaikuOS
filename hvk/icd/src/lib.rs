//! Il Vulkan di HaikuOS: la libreria che il caricatore di Khronos apre quando un'app Linux chiede Vulkan (docs/grafica-3d.md §3).
//!
//! Le funzioni hanno il nome che hanno nella specifica e stanno nel modulo di ciò che toccano; la tabella che le elenca la scrive
//! `vk.py`. Le maniglie che l'app riceve sono indirizzi di oggetti nostri. Che siano ancora vivi, che i puntatori siano buoni e che due
//! fili non tocchino insieme la stessa cosa lo promette l'app: è la regola di Vulkan, e vale per ogni `unsafe` di questa libreria.
#![allow(non_snake_case, clippy::missing_safety_doc, clippy::too_many_arguments, clippy::not_unsafe_ptr_arg_deref, clippy::precedence)]
mod coda;
mod comandi;
mod copie;
mod davanti;
mod disegni;
mod immagini;
mod istanza;
mod lavoro;
mod legami;
mod memoria;
mod passate;
mod programmi;
mod schermo;
mod vk;

use std::ffi::{c_char, c_void, CStr};
use vk::*;

pub(crate) type Ali = *const VkAllocationCallbacks;

/// In cima agli oggetti che passano dal caricatore: lì ci mette una cosa sua.
pub(crate) const CARICATORE: usize = 0x01CD_C0DE;

/// Un oggetto nuovo, e la sua maniglia.
pub(crate) fn nuovo<T>(t: T) -> u64 {
    Box::into_raw(Box::new(t)) as u64
}
pub(crate) unsafe fn di<'a, T>(h: u64) -> &'a mut T {
    &mut *(h as *mut T)
}
pub(crate) unsafe fn butta<T>(h: u64) {
    if h != 0 {
        drop(Box::from_raw(h as *mut T));
    }
}
/// `n` cose di seguito.
pub(crate) unsafe fn fila<'a, T>(p: *const T, n: u32) -> &'a [T] {
    if p.is_null() || n == 0 { &[] } else { std::slice::from_raw_parts(p, n as usize) }
}

/// Le strutture attaccate a una richiesta, una dopo l'altra.
pub(crate) unsafe fn catena(p: *const c_void) -> impl Iterator<Item = *mut VkBaseOutStructure> {
    let mut p = p as *mut VkBaseOutStructure;
    std::iter::from_fn(move || {
        let q = p;
        (!q.is_null()).then(|| {
            p = (*q).pNext;
            q
        })
    })
}
/// Quella di un certo tipo.
pub(crate) unsafe fn attaccata<'a, T>(p: *const c_void, tipo: VkStructureType) -> Option<&'a mut T> {
    catena(p).find(|q| (**q).sType == tipo).map(|q| &mut *(q as *mut T))
}

/// Un elenco che l'app chiede in due volte: quanti sono, e poi quali.
pub(crate) unsafe fn elenca<T: Clone>(v: &[T], n: *mut u32, p: *mut T) -> VkResult {
    elenca_con(v.len(), n, p, |k, posto| *posto = v[k].clone())
}
pub(crate) unsafe fn elenca_con<T>(quanti: usize, n: *mut u32, p: *mut T, mut metti: impl FnMut(usize, &mut T)) -> VkResult {
    if p.is_null() {
        *n = quanti as u32;
        return VK_SUCCESS;
    }
    let k = quanti.min(*n as usize);
    (0..k).for_each(|i| metti(i, &mut *p.add(i)));
    *n = k as u32;
    if k < quanti { VK_INCOMPLETE } else { VK_SUCCESS }
}

/// Un nome in un campo a lunghezza fissa.
pub(crate) fn nome<const N: usize>(s: &str) -> [c_char; N] {
    let mut v = [0; N];
    v.iter_mut().zip(s.bytes().take(N - 1)).for_each(|(v, b)| *v = b as c_char);
    v
}

/// `HVK_DIRE` nell'ambiente: da 1 in su racconta ciò che non sa fare, con 2 le funzioni che l'app cerca e non ci sono, con 3 ogni disegno.
static QUANTO: std::sync::LazyLock<u32> = std::sync::LazyLock::new(|| std::env::var("HVK_DIRE").ok().and_then(|v| v.parse().ok()).unwrap_or(0));
pub(crate) fn racconta(quanto: u32, che: impl FnOnce() -> String) {
    if *QUANTO == quanto {
        eprintln!("hvk: {}", che());
    }
}
pub(crate) fn dire(che: impl FnOnce() -> String) {
    racconta((*QUANTO).max(1), che);
}

unsafe fn trova(cerco: *const c_char) -> Option<Funzione> {
    let n = CStr::from_ptr(cerco).to_str().ok()?;
    let cerca = |n: &str| COMANDI.binary_search_by_key(&n, |c| c.0).ok().map(|k| COMANDI[k].1);
    // Ciò che è nato come estensione e poi è diventato di tutti fa la stessa cosa con ogni nome.
    let corto = n.strip_suffix("KHR").or(n.strip_suffix("EXT")).unwrap_or(n);
    let f = cerca(n).or_else(|| cerca(corto)).or_else(|| ["KHR", "EXT"].iter().find_map(|s| cerca(&format!("{corto}{s}"))));
    if f.is_none() {
        racconta(2, || format!("manca {n}"));
    }
    f
}

#[no_mangle]
pub unsafe extern "system" fn vk_icdNegotiateLoaderICDInterfaceVersion(v: *mut u32) -> VkResult {
    *v = (*v).min(5);
    VK_SUCCESS
}
#[no_mangle]
pub unsafe extern "system" fn vk_icdGetInstanceProcAddr(_: VkInstance, n: *const c_char) -> Option<Funzione> {
    trova(n)
}
#[no_mangle]
pub unsafe extern "system" fn vk_icdGetPhysicalDeviceProcAddr(_: VkInstance, n: *const c_char) -> Option<Funzione> {
    CStr::from_ptr(n).to_bytes().starts_with(b"vkGetPhysicalDevice").then(|| trova(n)).flatten()
}
pub unsafe extern "system" fn vkGetInstanceProcAddr(_: VkInstance, n: *const c_char) -> PFN_vkVoidFunction {
    trova(n)
}
pub unsafe extern "system" fn vkGetDeviceProcAddr(_: VkDevice, n: *const c_char) -> PFN_vkVoidFunction {
    trova(n)
}
