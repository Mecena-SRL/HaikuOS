//! Un disco di casa finto con due copie automatiche, per `tests/cancellati.rs` e `examples/preview.rs`.
use haiku_desk::apps::server::Cancellato;
use haiku_desk::custodia::{Disco, Voce};
use std::collections::BTreeMap;

pub struct DiscoCopie {
    pub file: BTreeMap<String, Vec<u8>>,
    /// Le copie, dalla più recente.
    pub copie: Vec<Vec<Cancellato>>,
    ricerca: (u64, usize, String),
}

impl DiscoCopie {
    pub fn nuovo() -> DiscoCopie {
        let c = |nome: &str, cartella, quando, byte, copia, n| Cancellato { nome: nome.into(), cartella, quando, byte, copia, file: (n, 0) };
        DiscoCopie {
            file: BTreeMap::new(),
            copie: vec![
                vec![c(".Trash/Lettera a Marta.txt", false, 505_000, 2_300, 9, 1), c("Pictures/Compleanno di mamma.txt", false, 480_000, 812_000_000, 9, 2)],
                vec![c("Documents/Lettere/Lettera a Marta.txt", false, 505_000, 2_300, 8, 1), c("Downloads/Vecchi conti", true, 300_000, 0, 8, 3)],
            ],
            ricerca: (0, 0, String::new()),
        }
    }
}

impl Disco for DiscoCopie {
    fn casa(&self) -> String {
        "/Users/prova".into()
    }
    fn lista(&mut self, da: &str) -> Vec<Voce> {
        self.file.iter().filter(|f| f.0.starts_with(da)).map(|(r, d)| Voce { rel: r.clone(), cartella: d.is_empty(), size: d.len() as u64, mtime: 7 }).collect()
    }
    fn leggi(&mut self, rel: &str, n: usize) -> Option<Vec<u8>> {
        self.file.get(rel).map(|d| d[..n.min(d.len())].to_vec())
    }
    fn scrivi(&mut self, rel: &str, dati: &[u8]) -> bool {
        self.file.insert(rel.into(), dati.into());
        true
    }
    fn cartella(&mut self, _: &str) -> bool {
        true
    }
    fn sposta(&mut self, _: &str, _: &str) -> bool {
        true
    }
    fn togli(&mut self, rel: &str) -> bool {
        self.file.remove(rel);
        true
    }
    fn numero(&mut self, _: &str) -> u64 {
        0
    }
    fn cerca_cancellati(&mut self, testo: &str) -> Option<u64> {
        self.ricerca = (self.ricerca.0 + 1, 0, testo.to_lowercase());
        Some(self.ricerca.0)
    }
    fn cancellati(&mut self, ricerca: u64) -> Option<Vec<Cancellato>> {
        assert_eq!(ricerca, self.ricerca.0);
        self.ricerca.1 += 1;
        let l = self.copie.get(self.ricerca.1 - 1)?;
        Some(l.iter().filter(|c| c.nome.to_lowercase().contains(&self.ricerca.2) && !self.file.contains_key(&c.nome)).cloned().collect())
    }
    fn rimetti(&mut self, rel: &str, copia: u64) -> Result<u32, &'static str> {
        assert!(self.copie.iter().flatten().any(|c| c.nome == rel && c.copia == copia));
        self.file.insert(rel.into(), b"cara Marta".to_vec());
        Ok(1)
    }
}
