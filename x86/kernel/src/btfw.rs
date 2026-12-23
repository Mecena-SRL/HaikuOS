//! I programmi dei controller Bluetooth (docs/firmware-sandbox.md): file del produttore, scaricati dalla scrivania
//! quando la persona dice di sì (`haiku_desk::bluetooth`) e tenuti in `/Library/Firmware`. Entrano solo quelli
//! dell'elenco (`haiku_bt::files`), con la loro impronta, guardata a ogni lettura.
use alloc::{format, vec::Vec};
use haiku_bt::files::{beside, find, File};

const DIR: &str = "/Library/Firmware/bluetooth";

/// Quelli già letti, buoni per sempre (servono di nuovo dopo ogni risveglio), e quelli che mancano.
static mut HAVE: Vec<(&'static str, &'static [u8])> = Vec::new();
static mut WANT: Vec<File> = Vec::new();

fn have() -> &'static mut Vec<(&'static str, &'static [u8])> {
    // SAFETY: solo dal ciclo principale, un chiamante alla volta.
    unsafe { &mut *core::ptr::addr_of_mut!(HAVE) }
}

/// Quelli che il controller ha chiesto e non ci sono.
pub fn want() -> &'static mut Vec<File> {
    // SAFETY: come `have`.
    unsafe { &mut *core::ptr::addr_of_mut!(WANT) }
}

fn path(f: &File) -> alloc::string::String {
    format!("{DIR}/{}", f.name.replace('/', "-"))
}

fn good(f: &File, b: &[u8]) -> bool {
    b.len() == f.len && haiku_updfetch::sha256_hex(b) == f.sha
}

fn load(f: &File) -> Option<&'static [u8]> {
    if let Some(h) = have().iter().find(|h| h.0 == f.name) {
        return Some(h.1);
    }
    let b = crate::kfs::read(&path(f)).filter(|b| good(f, b))?;
    have().push((f.name, b.leak()));
    have().last().map(|h| h.1)
}

/// Il file `name`, se c'è. Se manca lo si segna, con le sue regolazioni.
pub fn file(name: &str) -> Option<&'static [u8]> {
    let f = find(name)?;
    let b = load(&f);
    if b.is_none() && want().is_empty() {
        want().push(f);
        want().extend(beside(name).filter(|f| load(f).is_none()));
    }
    b
}

/// Un file arrivato dalla rete: si tiene solo se è quello.
pub fn give(name: &str, b: Vec<u8>) -> bool {
    let Some(f) = find(name).filter(|f| good(f, &b)) else { return false };
    let kept = crate::kfs::mkdir_all(DIR) && crate::kfs::write(&path(&f), &b);
    crate::console::puts(&format!("[ok] bluetooth: {} scaricato{}\n", f.name, if kept { "" } else { ", ma il disco non lo tiene" }));
    want().retain(|w| w.name != f.name);
    have().push((f.name, b.leak()));
    true
}
