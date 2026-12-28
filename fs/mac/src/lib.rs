//! I dischi del Mac (docs/filesystems.md): HFS+ dalla nota tecnica TN1150 ([`Hfs`], [`check`], [`repair`],
//! [`format`]) e APFS dalla "Apple File System Reference" ([`Apfs`], [`check_apfs`], [`format_apfs`]). Codice nostro.
#![cfg_attr(not(test), no_std)]

extern crate alloc;

mod apfs;
mod apfs_ops;
mod apfs_vol;
mod apfs_write;
mod btree;
mod check;
mod format;
mod hfs;
mod name;
mod write;

pub use apfs::Apfs;
pub use apfs_ops::check_apfs;
pub use apfs_write::format as format_apfs;
pub use check::{check, repair};
pub use format::format;
pub use hfs::Hfs;

fn be16(b: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([b[o], b[o + 1]])
}
fn be32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn be64(b: &[u8], o: usize) -> u64 {
    (be32(b, o) as u64) << 32 | be32(b, o + 4) as u64
}
fn put16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_be_bytes());
}
fn put32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_be_bytes());
}
fn put64(b: &mut [u8], o: usize, v: u64) {
    b[o..o + 8].copy_from_slice(&v.to_be_bytes());
}

/// Componenti di un percorso `/a/b`.
fn parts(path: &str) -> Result<alloc::vec::Vec<&str>, haiku_vol::Error> {
    let v: alloc::vec::Vec<&str> = path.split('/').filter(|c| !c.is_empty()).collect();
    if v.iter().any(|c| matches!(*c, "." | "..")) {
        return Err(haiku_vol::Error::Name);
    }
    Ok(v)
}
