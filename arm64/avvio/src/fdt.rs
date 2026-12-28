//! Scrive un device tree (FDT versione 17, devicetree.org).
use alloc::vec::Vec;

#[derive(Default)]
pub struct Fdt {
    s: Vec<u8>,
    names: Vec<u8>,
    /// Zone riservate e processore d'avvio di un blob esteso.
    reserved: Vec<u8>,
    boot: u32,
}

fn be(b: &[u8], at: usize) -> Option<usize> {
    b.get(at..at + 4).map(|v| u32::from_be_bytes([v[0], v[1], v[2], v[3]]) as usize)
}

/// Il device tree `b` con in fondo alla radice i nodi scritti da `f`. `None` se `b` è rotto.
pub fn extend(b: &[u8], f: impl FnOnce(&mut Fdt)) -> Option<Vec<u8>> {
    let part = |at: usize, len: usize| b.get(be(b, at)?..)?.get(..be(b, len)?);
    let (s, names) = (part(8, 36)?, part(12, 32)?);
    // La radice si chiude con «fine nodo», «fine».
    let s = s.strip_suffix(&[0, 0, 0, 2, 0, 0, 0, 9])?;
    let rsv = b.get(be(b, 16)?..)?;
    let n = rsv.chunks_exact(16).position(|e| e.iter().all(|x| *x == 0))?;
    let mut t = Fdt { s: s.to_vec(), names: names.to_vec(), reserved: rsv[..n * 16].to_vec(), boot: be(b, 28)? as u32 };
    f(&mut t);
    t.w(2);
    Some(t.done())
}

/// Lo schermo lasciato acceso dal firmware, a 32 bit per punto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    pub base: u64,
    pub w: u32,
    pub h: u32,
    /// Byte da una riga alla prossima.
    pub stride: u32,
    /// Rosso nel byte più basso, invece del blu.
    pub rgb: bool,
}

impl Fdt {
    fn w(&mut self, v: u32) {
        self.s.extend_from_slice(&v.to_be_bytes());
    }
    fn pad(&mut self) {
        while self.s.len() % 4 != 0 {
            self.s.push(0);
        }
    }
    pub fn node(&mut self, name: &str, f: impl FnOnce(&mut Fdt)) {
        self.w(1);
        self.s.extend_from_slice(name.as_bytes());
        self.s.push(0);
        self.pad();
        f(self);
        self.w(2);
    }
    pub fn bytes(&mut self, name: &str, v: &[u8]) {
        // Il nome si riusa se c'è già.
        let key: Vec<u8> = name.bytes().chain([0]).collect();
        let off = match self.names.windows(key.len()).position(|w| w == key) {
            Some(o) => o,
            None => {
                self.names.extend_from_slice(&key);
                self.names.len() - key.len()
            }
        };
        self.w(3);
        self.w(v.len() as u32);
        self.w(off as u32);
        self.s.extend_from_slice(v);
        self.pad();
    }
    /// Testo, con lo zero in fondo.
    pub fn text(&mut self, name: &str, v: &str) {
        let v: Vec<u8> = v.bytes().chain([0]).collect();
        self.bytes(name, &v);
    }
    pub fn cells(&mut self, name: &str, v: &[u32]) {
        let v: Vec<u8> = v.iter().flat_map(|x| x.to_be_bytes()).collect();
        self.bytes(name, &v);
    }
    /// Numeri a 64 bit: due celle l'uno.
    pub fn wide(&mut self, name: &str, v: &[u64]) {
        let v: Vec<u8> = v.iter().flat_map(|x| x.to_be_bytes()).collect();
        self.bytes(name, &v);
    }
    /// Lo schermo, in un bus suo: così non contano le celle della radice.
    pub fn screen(&mut self, s: &Screen) {
        self.node("haikuos-avvio", |f| {
            f.cells("#address-cells", &[2]);
            f.cells("#size-cells", &[2]);
            f.bytes("ranges", &[]);
            f.node(&alloc::format!("framebuffer@{:x}", s.base), |f| {
                f.text("compatible", "simple-framebuffer");
                f.wide("reg", &[s.base, s.stride as u64 * s.h as u64]);
                f.cells("width", &[s.w]);
                f.cells("height", &[s.h]);
                f.cells("stride", &[s.stride]);
                f.text("format", if s.rgb { "x8b8g8r8" } else { "x8r8g8b8" });
            });
        });
    }
    /// Il blob finito.
    pub fn done(mut self) -> Vec<u8> {
        self.w(9);
        const HEAD: u32 = 40;
        let rsv = self.reserved.len() as u32 + 16; // in fondo una voce vuota
        let (st, so) = (HEAD + rsv, HEAD + rsv + self.s.len() as u32);
        let (nn, ns) = (self.names.len() as u32, self.s.len() as u32);
        let head = [0xD00D_FEED, so + nn, st, so, HEAD, 17, 16, self.boot, nn, ns];
        let mut b: Vec<u8> = head.iter().flat_map(|x| x.to_be_bytes()).collect();
        b.extend_from_slice(&self.reserved);
        b.extend_from_slice(&[0; 16]);
        b.extend_from_slice(&self.s);
        b.extend_from_slice(&self.names);
        b
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use haiku_mk::fdt::{board, Screen as Seen};

    #[test]
    fn schermo_aggiunto() {
        let mut f = Fdt { reserved: [[1u8; 16], [2; 16]].concat(), boot: 7, ..Fdt::default() };
        f.node("", |f| {
            // Celle della radice diverse da quelle dello schermo.
            f.cells("#address-cells", &[1]);
            f.cells("#size-cells", &[1]);
            f.node("memory", |f| {
                f.text("device_type", "memory");
                f.cells("reg", &[0x4000_0000, 0x1000_0000]);
            });
        });
        let old = f.done();
        let s = Screen { base: 0x10_8000_0000, w: 1280, h: 800, stride: 5120, rgb: true };
        let new = extend(&old, |f| f.screen(&s)).unwrap();
        let b = board(&new).unwrap();
        assert_eq!(b.screen, Some(Seen { base: s.base, w: 1280, h: 800, stride: 5120, rgb: true }));
        assert_eq!(b.ram, board(&old).unwrap().ram);
        assert_eq!((&new[40..72], be(&new, 28)), (&old[40..72], Some(7)));
        // Blob tagliati o guasti: mai un panico.
        for i in 0..old.len() {
            extend(&old[..i], |_| {});
            let mut bad = old.clone();
            bad[i] ^= 0xFF;
            extend(&bad, |_| {});
        }
    }
}
