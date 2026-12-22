//! Le versioni dei documenti che restano dopo lo spegnimento: un blocco solo nella casa della persona, compresso,
//! riscritto quando cambiano. Dentro ci sono solo i documenti sotto Documenti, gli stessi che restano sul disco.
use crate::fs::{Fs, Kind};
use alloc::{string::String, vec::Vec};

const SEGNO: &[u8; 8] = b"SIGILLI1";
/// Quanto testo e quanti byte al più, prima di comprimere: oltre, restano le più recenti.
const TETTO: usize = 4 << 20;

/// Dove scrivere il blocco (kernel: `kfs::seals_write`).
pub type Scrive = fn(&[u8]) -> bool;

impl Fs {
    /// Zero senza versioni: appena acceso non c'è niente da scrivere sopra a quelle sul disco.
    fn impronta(&self) -> u64 {
        let mut h = 0u64;
        for (f, at, _) in &self.seals {
            if let Some(n) = self.rel(self.docs, *f) {
                n.bytes().chain(at.to_le_bytes()).chain([1]).for_each(|b| h = (h ^ b as u64 ^ 0xCBF2_9CE4).wrapping_mul(0x100_0000_01B3));
            }
        }
        h
    }

    /// Le versioni da scrivere, se sono cambiate dall'ultima volta.
    pub fn sigilli_cambiati(&mut self) -> Option<Vec<u8>> {
        let h = self.impronta();
        if core::mem::replace(&mut self.seals_scritti, h) == h {
            return None;
        }
        let (mut pezzi, mut quanto) = (Vec::new(), 0);
        for (f, at, k) in self.seals.iter().rev() {
            let (t, b) = match k {
                Kind::Text(t) => (0, t.as_bytes()),
                Kind::Code(t) => (1, t.as_bytes()),
                Kind::Rich(t) => (2, t.as_bytes()),
                Kind::Office(b) => (3, b.as_slice()),
                _ => continue,
            };
            let Some(n) = self.rel(self.docs, *f) else { continue };
            quanto += b.len() + n.len() + 13;
            if quanto > TETTO {
                break;
            }
            pezzi.push((n, *at, t, b));
        }
        let mut v = Vec::with_capacity(quanto);
        for (n, at, t, b) in pezzi.iter().rev() {
            v.push(*t);
            for x in [*at, n.len() as u32, b.len() as u32] {
                v.extend(x.to_le_bytes());
            }
            v.extend(n.as_bytes());
            v.extend(*b);
        }
        let mut o = SEGNO.to_vec();
        o.extend(prisma::image::zlib::deflate(&v, 3, false));
        Some(o)
    }

    /// Rimette le versioni scritte da `sigilli_cambiati`: quelle dei documenti che ci sono ancora.
    pub fn rimetti_sigilli(&mut self, dati: &[u8]) {
        let v = dati.strip_prefix(SEGNO).and_then(|d| web::inflate::inflate_raw(d, TETTO).ok()).map_or(Vec::new(), |v| v.0);
        let mut v = v.as_slice();
        while let Some((testa, resto)) = v.split_at_checked(13) {
            let n = |i: usize| u32::from_le_bytes([testa[i], testa[i + 1], testa[i + 2], testa[i + 3]]);
            let Some((nome, resto)) = resto.split_at_checked(n(5) as usize) else { break };
            let Some((b, resto)) = resto.split_at_checked(n(9) as usize) else { break };
            v = resto;
            let testo = || String::from_utf8(b.to_vec()).ok();
            let k = match testa[0] {
                0 => testo().map(Kind::Text),
                1 => testo().map(Kind::Code),
                2 => testo().map(Kind::Rich),
                _ => Some(Kind::Office(b.to_vec())),
            };
            let f = core::str::from_utf8(nome).ok().and_then(|n| self.resolve(self.docs, n)).filter(|&f| !self.node(f).is_dir());
            if let (Some(f), Some(k)) = (f, k) {
                self.seals.push((f, n(1), k));
            }
        }
        self.seals_scritti = self.impronta();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::format;

    #[test]
    fn restano_dopo_lo_spegnimento() {
        let mut fs = Fs::new();
        let docs = fs.docs;
        let sotto = fs.mkdirs(docs, "Lavoro", 0);
        let a = fs.add(docs, "a.txt", Kind::Text("uno".into()), 3, 0);
        let b = fs.add(sotto, "b.hdoc", Kind::Rich("@due".into()), 4, 0);
        fs.seal(a, 10);
        fs.seal(b, 11);
        fs.metti(a, Kind::Text("uno e mezzo".into()), 12);
        fs.seal(a, 12);
        let blocco = fs.sigilli_cambiati().expect("cambiati");
        assert!(fs.sigilli_cambiati().is_none(), "una volta sola");
        // Acceso di nuovo: gli stessi documenti, senza versioni.
        let prima = core::mem::take(&mut fs.seals);
        fs.rimetti_sigilli(&blocco);
        assert_eq!(fs.seals, prima);
        assert!(fs.sigilli_cambiati().is_none(), "appena letti non si riscrivono");
        // Un documento che non c'è più non torna; un blocco rovinato non fa niente.
        fs.seals.clear();
        fs.remove(a);
        fs.rimetti_sigilli(&blocco);
        assert_eq!(fs.seals.iter().map(|s| s.0).collect::<Vec<_>>(), [b]);
        fs.rimetti_sigilli(&blocco[..blocco.len() / 2]);
        fs.rimetti_sigilli(b"SIGILLI1\xff\xff");
    }

    #[test]
    fn sedici_versioni_e_poi_si_diradano() {
        let mut fs = Fs::new();
        let f = fs.add(fs.docs, "a.txt", Kind::Text(String::new()), 0, 0);
        for i in 0..60u32 {
            fs.metti(f, Kind::Text(format!("{i}")), i * 10);
            fs.seal(f, i * 10);
        }
        let v: Vec<u32> = fs.seals_of(f).iter().rev().map(|s| s.1 / 10).collect();
        assert_eq!((v.len(), v[0]), (16, 0));
        assert_eq!(v[12..], [56, 57, 58, 59], "le ultime quattro restano tutte: {v:?}");
        assert!(v.windows(2).all(|w| w[1] - w[0] <= 16), "sparse nel tempo: {v:?}");
        // Guardare com'era non cambia niente.
        let gen = fs.gen;
        assert_eq!(fs.com_era(fs.seals_of(f)[15].0, |fs| fs.node(f).kind.clone()), Some(Kind::Text("0".into())));
        assert_eq!((fs.node(f).kind.clone(), fs.gen), (Kind::Text("59".into()), gen));
    }
}
