//! Release: manifest con build e SHA-256 dell'immagine, da allegare alla GitHub Release.
//! Formato letto dal sistema in `desk/src/updates.rs` (`parse_manifest`).
use crate::pkg;

pub fn manifest(build: u32, image: &[u8]) -> String {
    format!("build = {build}\nsha256 = {}\n", pkg::sha256_hex(image))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_has_build_and_digest() {
        let m = manifest(7, b"abc");
        assert!(m.starts_with("build = 7\nsha256 = ba7816bf"));
    }
}
