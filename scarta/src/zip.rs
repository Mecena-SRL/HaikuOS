//! L'elenco di uno ZIP, dall'indice in fondo (anche ZIP64): serve ai pacchetti che sono uno ZIP (`msix.rs`) e all'officina.
use alloc::string::String;
use alloc::vec::Vec;

/// Un file dentro uno ZIP: dove comincia, quanto è lungo chiuso e aperto.
pub struct Chiuso {
    pub nome: String,
    da: usize,
    pieno: usize,
    pub size: usize,
    come: usize,
    pub link: bool,
}

impl Chiuso {
    /// Quello che c'è dentro; `b` è lo ZIP.
    pub fn apri(&self, b: &[u8]) -> Option<Vec<u8>> {
        let d = b.get(self.da..self.da.checked_add(self.pieno)?)?;
        match self.come {
            0 => Some(d.to_vec()),
            8 => web::inflate::inflate_raw(d, self.size).ok().map(|r| r.0),
            _ => None,
        }
    }
}

fn n(b: &[u8], o: usize, k: usize) -> Option<usize> {
    b.get(o..o.checked_add(k)?).map(|x| x.iter().rev().fold(0, |a, &c| a << 8 | c as usize))
}

/// L'elenco dei file, senza le cartelle.
pub fn indice(b: &[u8]) -> Option<Vec<Chiuso>> {
    let fine = (0..=b.len().checked_sub(22)?).rev().take(65558).find(|&i| b[i..].starts_with(b"PK\x05\x06"))?;
    let (mut quanti, mut p) = (n(b, fine + 10, 2)?, n(b, fine + 16, 4)?);
    // Quello che non sta in 32 bit è scritto più su, a 64.
    if let Some(su) = fine.checked_sub(20).filter(|&i| b[i..].starts_with(b"PK\x06\x07")) {
        let l = n(b, su + 8, 8)?;
        if !b.get(l..)?.starts_with(b"PK\x06\x06") { return None; }
        (quanti, p) = (n(b, l + 32, 8)?, n(b, l + 48, 8)?);
    }
    let mut v = Vec::new();
    for _ in 0..quanti {
        if !b.get(p..)?.starts_with(b"PK\x01\x02") {
            return None;
        }
        let (come, nl, el, modo) = (n(b, p + 10, 2)?, n(b, p + 28, 2)?, n(b, p + 30, 2)?, n(b, p + 38, 4)?);
        let mut m = [n(b, p + 24, 4)?, n(b, p + 20, 4)?, n(b, p + 42, 4)?];
        let nome = String::from_utf8_lossy(b.get(p + 46..p + 46 + nl)?).into_owned();
        let (mut e, dopo) = (p + 46 + nl, p + 46 + nl + el);
        while e + 4 <= dopo {
            let (id, k) = (n(b, e, 2)?, n(b, e + 2, 2)?);
            if id == 1 {
                let mut q = e + 4;
                for x in m.iter_mut().filter(|x| **x == u32::MAX as usize) { *x = n(b, q, 8)?; q += 8; }
            }
            e += 4 + k;
        }
        p = dopo + n(b, p + 32, 2)?;
        let [size, pieno, l] = m;
        if !nome.ends_with(['/', '\\']) {
            v.push(Chiuso { nome, da: l.checked_add(30)? + n(b, l + 26, 2)? + n(b, l + 28, 2)?, pieno, size, come, link: modo >> 28 == 0o12 });
        }
    }
    Some(v)
}
