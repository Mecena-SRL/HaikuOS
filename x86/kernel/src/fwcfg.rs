//! I file che QEMU porge da fuori (`-fw_cfg name=opt/prova/…,file=…`): i programmi di prova cambiano senza ricompilare.
use crate::io::{inb, outw};
use alloc::string::String;
use alloc::vec::Vec;

/// Nome (senza `opt/prova/` e `pre`) e contenuto di quelli che cominciano così.
pub fn file(pre: &str) -> Vec<(String, Vec<u8>)> {
    let apri = |k: u16| unsafe { outw(0x510, k) };
    let leggi = |n: usize| (0..n).map(|_| unsafe { inb(0x511) }).collect::<Vec<u8>>();
    apri(0);
    if leggi(4) != b"QEMU" {
        return Vec::new();
    }
    // L'indice: quanti sono, poi 64 byte per uno (lunghezza, numero, nome).
    apri(0x19);
    let n = leggi(4).iter().fold(0, |n, &b| n << 8 | b as usize);
    let v: Vec<_> = leggi(64 * n.min(256)).chunks_exact(64).filter_map(|v| {
        let nome = core::str::from_utf8(v[8..].split(|&c| c == 0).next()?).ok()?.strip_prefix("opt/prova/")?.strip_prefix(pre)?;
        Some((String::from(nome), u16::from_be_bytes([v[4], v[5]]), u32::from_be_bytes([v[0], v[1], v[2], v[3]]) as usize))
    }).collect();
    v.into_iter().map(|(nome, k, n)| { apri(k); (nome, leggi(n)) }).collect()
}
