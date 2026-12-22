//! `version.dll`: la scheda di un programma (versione, nome, autore), che sta fra le sue risorse. In fondo, le librerie
//! che un programma tiene di riserva e da noi non hanno niente da dare: stampanti, proprietà dei documenti.
use crate::k32::*;
use crate::start::LoadLibraryExW;
use crate::*;

/// La scheda di `file`, letta senza avviarlo.
unsafe fn card(file: *const u16, f: &mut dyn FnMut(*const u8, u32)) -> bool {
    let m = LoadLibraryExW(file, 0, 2);
    if m == 0 { return false; }
    let r = FindResourceExW(m, 16 as *const u16, 1 as *const u16, 0) as *const u32;
    if !r.is_null() { f(LoadResource(m, r) as *const u8, SizeofResource(m, r)); }
    FreeLibrary(m);
    !r.is_null()
}

/// Un pezzo: lungo in tutto, il valore (byte, o lettere se è testo), nome, e poi i pezzi dentro.
struct Piece { end: usize, len: usize, text: bool, name: (usize, usize), value: usize, kids: usize }
fn piece(b: &[u8], at: usize) -> Option<Piece> {
    let w = |o: usize| b.get(o..o + 2).map(|x| x[0] as usize | (x[1] as usize) << 8);
    let (all, len, text) = (w(at)?, w(at + 2)?, w(at + 4)? == 1);
    let end = at.checked_add(all).filter(|&e| all >= 6 && e <= b.len())?;
    let name = at + 6;
    let n = (0..).find(|i| w(name + 2 * i).is_none_or(|c| c == 0))?;
    let value = (name + 2 * n + 2).next_multiple_of(4);
    let kids = (value + if text { 2 * len } else { len }).next_multiple_of(4);
    Some(Piece { end, len, text, name: (name, n), value, kids })
}

k! {
    fn GetFileVersionInfoSizeW(file: *const u16, zero: *mut u32) -> u32 {
        if !zero.is_null() { *zero = 0; }
        let mut n = 0;
        card(file, &mut |_, k| n = k);
        n
    }
    fn GetFileVersionInfoW(file: *const u16, _z: u32, n: u32, o: *mut u8) -> i32 { card(file, &mut |p, k| core::ptr::copy_nonoverlapping(p, o, k.min(n) as usize)) as i32 }
    fn GetFileVersionInfoSizeExW(_f: u32, file: *const u16, zero: *mut u32) -> u32 { GetFileVersionInfoSizeW(file, zero) }
    fn GetFileVersionInfoExW(_f: u32, file: *const u16, z: u32, n: u32, o: *mut u8) -> i32 { GetFileVersionInfoW(file, z, n, o) }
    fn GetFileVersionInfoSizeA(file: *const u8, zero: *mut u32) -> u32 { GetFileVersionInfoSizeW(wide(bytes(file)).as_ptr(), zero) }
    fn GetFileVersionInfoA(file: *const u8, z: u32, n: u32, o: *mut u8) -> i32 { GetFileVersionInfoW(wide(bytes(file)).as_ptr(), z, n, o) }
    fn VerQueryValueW(p: *const u8, path: *const u16, o: *mut *const u8, n: *mut u32) -> i32 {
        let b = core::slice::from_raw_parts(p, *(p as *const u16) as usize);
        let low = |c: u16| if c < 128 { (c as u8).to_ascii_lowercase() as u16 } else { c };
        let mut at = 0;
        for part in units(path).split(|&c| c == 92).filter(|x| !x.is_empty()) {
            let Some(up) = piece(b, at) else { return err(1813) as i32 };
            at = up.kids;
            loop {
                let Some(k) = piece(b, at).filter(|k| k.end <= up.end) else { return err(1813) as i32 };
                if k.name.1 == part.len() && part.iter().enumerate().all(|(i, &c)| low(u16::from_le_bytes([b[k.name.0 + 2 * i], b[k.name.0 + 2 * i + 1]])) == low(c)) { break; }
                at = k.end.next_multiple_of(4);
            }
        }
        let Some(k) = piece(b, at).filter(|k| k.value + if k.text { 2 * k.len } else { k.len } <= b.len()) else { return err(1813) as i32 };
        *o = p.add(k.value);
        if !n.is_null() { *n = k.len as u32; }
        1
    }
    fn VerQueryValueA(p: *const u8, path: *const u8, o: *mut *const u8, n: *mut u32) -> i32 { VerQueryValueW(p, wide(bytes(path)).as_ptr(), o, n) }

    // ---- Stampanti: nessuna ----
    fn OpenPrinterW(_n: *const u16, h: *mut usize, _d: usize) -> i32 { *h = 0; err(1801) as i32 }
    fn ClosePrinter(_h: usize) -> i32 { 1 }
    fn GetJobW(_h: usize, _j: u32, _l: u32, _o: usize, _n: u32, need: *mut u32) -> i32 { *need = 0; err(1801) as i32 }
    fn DocumentPropertiesW(_w: usize, _h: usize, _n: usize, _o: usize, _i: usize, _f: u32) -> i32 { -1 }
    fn EnumPrintersW(_f: u32, _n: usize, _l: u32, _o: usize, _k: u32, need: *mut u32, n: *mut u32) -> i32 { (*need, *n) = (0, 0); 1 }
    fn GetDefaultPrinterW(_o: usize, _n: *mut u32) -> i32 { err(2) as i32 }
    fn OleUIBusyW(_p: usize) -> u32 { 116 }

    // ---- Proprietà dei documenti (`propsys`): nessuna ----
    fn PSGetPropertyKeyFromName(_n: usize, _o: usize) -> i32 { 0x8002_802Bu32 as i32 }
    fn PSGetPropertyDescription(_k: usize, _i: usize, o: *mut usize) -> i32 { *o = 0; 0x8002_802Bu32 as i32 }
    fn PSEnumeratePropertyDescriptions(_f: u32, _i: usize, o: *mut usize) -> i32 { *o = 0; 0x8000_4005u32 as i32 }
    fn PSFormatForDisplayAlloc(_k: usize, _v: usize, _f: u32, o: *mut usize) -> i32 { *o = 0; 0x8000_4005u32 as i32 }
    fn PropVariantCompareEx(_a: usize, _b: usize, _u: u32, _f: u32) -> i32 { 0 }
    fn InitPropVariantFromBuffer(_p: usize, _n: u32, _v: usize) -> i32 { 0x8007_000Eu32 as i32 }
    fn InternetGetLastResponseInfoW(e: *mut u32, _o: usize, n: *mut u32) -> i32 { (*e, *n) = (0, 0); 1 }
}
