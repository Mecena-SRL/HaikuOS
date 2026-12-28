//! Modelli linguistici: ciò che l'app Assistente vede del motore (docs/modelli-linguistici.md). Il lavoro lo
//! fa il kernel (rete, disco, memoria, processori e schede); senza kernel non c'è nessun motore.
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicPtr, Ordering};

/// Un modello che si può scaricare.
pub struct Voce {
    pub nome: &'static str,
    pub file: &'static str,
    pub url: &'static str,
    /// Grandezza e impronta del file: ciò che arriva dev'essere proprio questo.
    pub byte: u64,
    pub sha256: [u8; 32],
    pub nota: &'static str,
    pub licenza: &'static str,
}

const fn impronta(t: &str) -> [u8; 32] {
    const fn cifra(c: u8) -> u8 {
        match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            _ => panic!("impronta scritta male"),
        }
    }
    let (t, mut o, mut i) = (t.as_bytes(), [0; 32], 0);
    assert!(t.len() == 64);
    while i < 32 {
        o[i] = cifra(t[2 * i]) << 4 | cifra(t[2 * i + 1]);
        i += 1;
    }
    o
}

/// Dal più piccolo al più bravo. Solo modelli provati col nostro motore, a una versione precisa del file.
pub const CATALOGO: &[Voce] = &[
    Voce {
        nome: "Qwen3 0.6B",
        file: "Qwen3-0.6B-Q8_0.gguf",
        url: "https://huggingface.co/Qwen/Qwen3-0.6B-GGUF/resolve/23749fefcc72300e3a2ad315e1317431b06b590a/Qwen3-0.6B-Q8_0.gguf",
        byte: 639_446_688,
        sha256: impronta("9465e63a22add5354d9bb4b99e90117043c7124007664907259bd16d043bb031"),
        nota: "Piccolo e svelto: risposte semplici, sbaglia spesso",
        licenza: "Apache 2.0",
    },
    Voce {
        nome: "Qwen3 1.7B",
        file: "Qwen3-1.7B-Q8_0.gguf",
        url: "https://huggingface.co/Qwen/Qwen3-1.7B-GGUF/resolve/90862c4b9d2787eaed51d12237eafdfe7c5f6077/Qwen3-1.7B-Q8_0.gguf",
        byte: 1_834_426_016,
        sha256: impronta("061b54daade076b5d3362dac252678d17da8c68f07560be70818cace6590cb1a"),
        nota: "Una via di mezzo: buono per domande e testi brevi",
        licenza: "Apache 2.0",
    },
    Voce {
        nome: "Qwen3 4B",
        file: "Qwen3-4B-Q4_K_M.gguf",
        url: "https://huggingface.co/Qwen/Qwen3-4B-GGUF/resolve/bc640142c66e1fdd12af0bd68f40445458f3869b/Qwen3-4B-Q4_K_M.gguf",
        byte: 2_497_280_256,
        sha256: impronta("7485fe6f11af29433bc51cab58009521f205840f5b4ae3a32fa7f92e8534fdf5"),
        nota: "Il più bravo dei tre, ma più lento",
        licenza: "Apache 2.0",
    },
];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct File {
    pub nome: String,
    pub byte: u64,
    /// Scaricato tutto.
    pub intero: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stato {
    pub file: Vec<File>,
    /// File, byte avuti e byte in tutto (0: non si sa ancora).
    pub scarica: Option<(String, u64, u64)>,
    pub carica: Option<(String, u64, u64)>,
    /// Il modello pronto a parlare.
    pub aperto: Option<String>,
    pub parla: bool,
    /// Parole della domanda ancora da leggere, scritte finora, e decimi di parola al secondo.
    pub legge: usize,
    pub scritte: usize,
    pub ritmo: u32,
    /// Lavora anche una scheda grafica.
    pub scheda: bool,
    pub errore: Option<String>,
    /// Byte liberi sul disco.
    pub liberi: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Battuta {
    pub mia: bool,
    pub testo: String,
}

pub enum Fai<'a> {
    /// Indirizzo e nome del file; grandezza e impronta, se si conoscono.
    Scarica(&'a str, &'a str, Option<(u64, [u8; 32])>),
    /// Ferma lo scarico: ciò che c'è resta, e riprende da lì.
    Ferma,
    Togli(&'a str),
    Apri(&'a str),
    Chiudi,
    Chiedi(&'a str),
    /// Basta così, a metà risposta.
    Basta,
    /// Un discorso nuovo.
    Nuovo,
}

pub trait Motore: Sync {
    /// Cambia a ogni novità: chi guarda si ridisegna solo allora.
    fn giro(&self) -> u32;
    fn stato(&self) -> Stato;
    fn battute(&self) -> &[Battuta];
    fn fai(&self, f: Fai);
}

static MOTORE: AtomicPtr<&'static dyn Motore> = AtomicPtr::new(core::ptr::null_mut());

/// Dal kernel, all'avvio.
pub fn set_motore(m: &'static &'static dyn Motore) {
    MOTORE.store(m as *const _ as *mut _, Ordering::Release);
}

pub fn motore() -> Option<&'static dyn Motore> {
    // SAFETY: ci scrive solo `set_motore`, un riferimento `'static`.
    unsafe { MOTORE.load(Ordering::Acquire).as_ref() }.copied()
}

/// Nome del file da un indirizzo scritto a mano: solo `https`, solo `.gguf`, solo lettere innocue.
pub fn da_indirizzo(u: &str) -> Option<String> {
    let u = u.trim();
    let resto = u.strip_prefix("https://")?;
    let (sito, via) = resto.split_once('/')?;
    let via = via.split(['?', '#']).next()?;
    let nome = via.rsplit('/').next()?;
    let ok = !sito.is_empty() && nome.len() <= 100 && nome.to_ascii_lowercase().ends_with(".gguf") && !nome.starts_with('.');
    (ok && nome.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))).then(|| nome.into())
}

/// `1536 MB`, `2,5 GB`.
pub fn grande(b: u64) -> String {
    let m = (b + 500_000) / 1_000_000;
    let d = (b + 50_000_000) / 100_000_000;
    if m < 1000 { alloc::format!("{m} MB") } else { alloc::format!("{},{} GB", d / 10, d % 10) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indirizzi() {
        assert_eq!(da_indirizzo(" https://sito.it/a/b/Modello-1.Q4_K_M.gguf?download=true ").as_deref(), Some("Modello-1.Q4_K_M.gguf"));
        for no in ["http://sito.it/a.gguf", "https://sito.it/a.bin", "https://a.gguf", "https://sito.it/..%2fa.gguf", "https:///a.gguf", "https://sito.it/.gguf"] {
            assert_eq!(da_indirizzo(no), None, "{no}");
        }
        assert_eq!((grande(491_400_032), grande(2_497_000_000)), ("491 MB".into(), "2,5 GB".into()));
    }
}
