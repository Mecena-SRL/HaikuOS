//! Scrive un device tree (FDT versione 17, devicetree.org).
use alloc::vec::Vec;

#[derive(Default)]
pub struct Fdt {
    s: Vec<u8>,
    names: Vec<u8>,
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
    /// Il blob finito.
    pub fn done(mut self) -> Vec<u8> {
        self.w(9);
        const HEAD: u32 = 40;
        const RSV: u32 = 16; // nessuna zona riservata: solo la voce vuota in fondo
        let (st, so) = (HEAD + RSV, HEAD + RSV + self.s.len() as u32);
        let (nn, ns) = (self.names.len() as u32, self.s.len() as u32);
        let head = [0xD00D_FEED, so + nn, st, so, HEAD, 17, 16, 0, nn, ns];
        let mut b: Vec<u8> = head.iter().flat_map(|x| x.to_be_bytes()).collect();
        b.extend_from_slice(&[0; RSV as usize]);
        b.extend_from_slice(&self.s);
        b.extend_from_slice(&self.names);
        b
    }
}
