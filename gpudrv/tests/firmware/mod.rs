//! I firmware che vanno nel sistema: gli archivi di `firmware/`, aperti come fa il kernel, che di ognuno
//! aspetta misura e impronta (`fwbox.rs`).

#[allow(dead_code)]
#[path = "../../../scarta/src/lzma.rs"]
mod lzma;

use std::collections::BTreeMap;

use blake2::{Blake2s256, Digest};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/..");

/// I file degli archivi `names` della cartella `dir`.
pub fn open(dir: &str, names: &[&str]) -> BTreeMap<String, &'static [u8]> {
    let list = include_str!("../../../x86/kernel/src/fwbox.rs");
    let mut all = BTreeMap::new();
    for name in names {
        let b = std::fs::read(format!("{ROOT}/firmware/{dir}/{name}.tar.lzma")).unwrap();
        let line = format!("\"{name}.tar.lzma\", {}, \"{:x}\"", b.len(), Blake2s256::digest(&b));
        assert!(list.contains(&line), "{line}");
        let tar: &[u8] = lzma::apri(&[&b[..5], &b[13..]].concat(), 16 << 20).unwrap().leak();
        let text = |at: usize| std::str::from_utf8(tar[at..].split(|c| *c == 0).next().unwrap()).unwrap();
        let mut at = 0;
        while !text(at).is_empty() {
            let len = usize::from_str_radix(text(at + 124), 8).unwrap();
            all.insert(text(at).to_string(), &tar[at + 512..][..len]);
            at += 512 + len.next_multiple_of(512);
        }
    }
    all
}
