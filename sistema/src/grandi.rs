//! I file troppo grandi per il pacco (modelli dell'IA): stanno sulla chiavetta (`/sistema/`, ISO9660) o
//! sul volume dati, si leggono a pezzi da 4 MB e ogni pezzo si verifica. Il kernel ne conosce, dalla
//! lista, lunghezza e radice: SHA-256 delle impronte dei pezzi, che stanno accanto al file in `NOME.SHA`.
use sha2::{Digest, Sha256};

pub const PEZZO: usize = 4 << 20;

#[derive(Clone, Copy, Debug)]
pub struct Voce<'a> {
    pub nome: &'a str,
    pub len: u64,
    pub radice: [u8; 32],
}

impl Voce<'_> {
    pub fn pezzi(&self) -> usize {
        self.len.div_ceil(PEZZO as u64) as usize
    }
    /// `sha` è davvero il file delle impronte di questa voce.
    pub fn impronte_ok(&self, sha: &[u8]) -> bool {
        sha.len() == self.pezzi() * 32 && Sha256::digest(sha)[..] == self.radice
    }
    /// `dati` è il pezzo `n`, intero.
    pub fn pezzo_ok(&self, sha: &[u8], n: usize, dati: &[u8]) -> bool {
        sha.get(n * 32..n * 32 + 32).is_some_and(|h| dati.len() == self.lungo(n) && Sha256::digest(dati)[..] == *h)
    }
    /// Byte del pezzo `n`.
    pub fn lungo(&self, n: usize) -> usize {
        self.len.saturating_sub(n as u64 * PEZZO as u64).min(PEZZO as u64) as usize
    }
}

/// Le righe `nome byte radice-in-esadecimale`; `#` e righe storte si saltano.
pub fn voci(lista: &str) -> impl Iterator<Item = Voce<'_>> {
    lista.lines().filter_map(|r| {
        let mut p = r.split_ascii_whitespace();
        let (nome, len, h) = (p.next()?, p.next()?.parse().ok()?, p.next()?.as_bytes());
        let mut radice = [0; 32];
        if nome.starts_with('#') || h.len() != 64 {
            return None;
        }
        for (b, c) in radice.iter_mut().zip(h.chunks(2)) {
            *b = u8::from_str_radix(core::str::from_utf8(c).ok()?, 16).ok()?;
        }
        Some(Voce { nome, len, radice })
    })
}

/// Cerca `cartella/nome` in un volume ISO9660 (nomi Rock Ridge, o semplici senza maiuscole). `leggi`
/// riempie il buffer dal byte dato. Dà posizione in byte e lunghezza.
pub fn iso(leggi: &mut dyn FnMut(u64, &mut [u8]) -> bool, cartella: &str, nome: &str) -> Option<(u64, u64)> {
    let mut s = [0u8; 2048];
    if !leggi(16 * 2048, &mut s) || &s[..6] != b"\x01CD001" {
        return None;
    }
    let dove = |r: &[u8]| Some((u32::from_le_bytes(r.get(2..6)?.try_into().ok()?) as u64 * 2048, u32::from_le_bytes(r.get(10..14)?.try_into().ok()?) as u64));
    let mut ora = dove(&s[156..190])?;
    for cerca in [cartella, nome] {
        ora = voce_iso(leggi, ora, cerca)?;
    }
    Some(ora)
}

fn voce_iso(leggi: &mut dyn FnMut(u64, &mut [u8]) -> bool, (da, len): (u64, u64), cerca: &str) -> Option<(u64, u64)> {
    let mut s = [0u8; 2048];
    // Una cartella nostra non passa i 64 settori: un volume rovinato non fa girare a lungo.
    for settore in 0..len.div_ceil(2048).min(64) {
        if !leggi(da + settore * 2048, &mut s) {
            return None;
        }
        let mut i = 0;
        while i + 34 <= s.len() && s[i] >= 34 && i + s[i] as usize <= s.len() {
            let r = &s[i..i + s[i] as usize];
            i += r.len();
            let n = r[32] as usize;
            let Some(semplice) = r.get(33..33 + n) else { continue };
            // Dopo il nome (allineato a pari) le voci SUSP: `NM` porta il nome vero.
            let mut k = 33 + n + (n + 1) % 2;
            let mut vero = None;
            while k + 4 <= r.len() && r[k + 2] >= 4 && k + r[k + 2] as usize <= r.len() {
                if &r[k..k + 2] == b"NM" && r[k + 2] > 5 {
                    vero = Some(&r[k + 5..k + r[k + 2] as usize]);
                }
                k += r[k + 2] as usize;
            }
            let semplice = semplice.split(|&c| c == b';').next().unwrap_or(semplice);
            let semplice = semplice.strip_suffix(b".").unwrap_or(semplice);
            if vero.unwrap_or(semplice).eq_ignore_ascii_case(cerca.as_bytes()) {
                return Some((u32::from_le_bytes(r[2..6].try_into().ok()?) as u64 * 2048, u32::from_le_bytes(r[10..14].try_into().ok()?) as u64));
            }
        }
    }
    None
}

#[cfg(test)]
mod prove {
    use super::*;

    #[test]
    fn lista_e_impronte() {
        let dati: std::vec::Vec<u8> = (0..PEZZO + 5).map(|i| i as u8).collect();
        let sha: std::vec::Vec<u8> = dati.chunks(PEZZO).flat_map(Sha256::digest).collect();
        let esa: std::string::String = Sha256::digest(&sha).iter().map(|b| std::format!("{b:02x}")).collect();
        let riga = std::format!("# no\nm.bin {} {esa}\n", dati.len());
        let v = voci(&riga).next().unwrap();
        assert!(v.impronte_ok(&sha) && v.pezzo_ok(&sha, 1, &dati[PEZZO..]) && v.pezzo_ok(&sha, 0, &dati[..PEZZO]));
        assert!(!v.pezzo_ok(&sha, 1, &dati[1..6]) && !v.pezzo_ok(&sha, 2, &[]) && !v.impronte_ok(&sha[32..]));
    }

    /// Volume vero di xorriso, se c'è.
    #[test]
    fn volume() {
        let d = std::env::temp_dir().join("haiku-iso-prova");
        std::fs::create_dir_all(d.join("r/sistema")).unwrap();
        std::fs::write(d.join("r/sistema/un-modello_1.gguf"), b"ciao").unwrap();
        let iso_f = d.join("p.iso");
        let ok = std::process::Command::new("xorriso").args(["-as", "mkisofs", "-R", "-o"]).arg(&iso_f).arg(d.join("r")).output().is_ok_and(|o| o.status.success());
        if !ok {
            return;
        }
        let b = std::fs::read(&iso_f).unwrap();
        let mut leggi = |da: u64, out: &mut [u8]| b.get(da as usize..da as usize + out.len()).map(|p| out.copy_from_slice(p)).is_some();
        let (da, n) = iso(&mut leggi, "sistema", "un-modello_1.gguf").expect("trovato");
        assert_eq!(&b[da as usize..(da + n) as usize], b"ciao");
        assert!(iso(&mut leggi, "sistema", "altro").is_none());
    }
}
