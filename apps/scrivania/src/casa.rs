//! La casa su disco (`haiku_desk::custodia`): il disco lo tiene il kernel (chiamata 0x13E, risposte con la 0x157).
use super::call;
use alloc::{boxed::Box, string::String, vec, vec::Vec};
use haiku_desk::apps::server::Cancellato;
use haiku_desk::custodia::{da_byte, Disco, Voce, PERCHE};

/// Il numero tornato, o `None`.
fn chiedi(cosa: u64, uno: &str, p2: *const u8, l2: u64) -> Option<u64> {
    let a = [cosa, uno.as_ptr() as u64, uno.len() as u64, p2 as u64, l2];
    Some(call(0x13E, a.as_ptr() as u64, 0)).filter(|&r| r != u64::MAX)
}

/// Come `chiedi`, per le risposte fatte di byte.
fn byte(cosa: u64, uno: &str, l2: u64) -> Option<Vec<u8>> {
    let n = chiedi(cosa, uno, core::ptr::null(), l2)?;
    let mut t = vec![0u8; n as usize];
    (call(0x157, t.as_mut_ptr() as u64, n) == 0).then_some(t)
}

fn intero(h: u64) -> Result<Vec<u8>, &'static str> {
    byte(8, "", h).ok_or("Il disco non risponde")
}

fn elenco(mut t: &[u8]) -> Vec<Voce> {
    let mut v = Vec::new();
    while let Some((testa, resto)) = t.split_first_chunk::<15>() {
        let n = u16::from_le_bytes([testa[13], testa[14]]) as usize;
        let Some((rel, resto)) = resto.split_at_checked(n) else { break };
        let size = u64::from_le_bytes(core::array::from_fn(|i| testa[i]));
        let mtime = u32::from_le_bytes(core::array::from_fn(|i| testa[8 + i]));
        v.push(Voce { rel: String::from_utf8_lossy(rel).into_owned(), cartella: testa[12] != 0, size, mtime });
        t = resto;
    }
    v
}

struct Casa;

impl Disco for Casa {
    fn casa(&self) -> String {
        String::from_utf8(byte(0, "", 0).unwrap_or_default()).unwrap_or_default()
    }
    fn lista(&mut self, da: &str) -> Vec<Voce> {
        elenco(&byte(1, da, 0).unwrap_or_default())
    }
    fn leggi(&mut self, rel: &str, n: usize) -> Option<Vec<u8>> {
        byte(2, rel, n as u64)
    }
    fn scrivi(&mut self, rel: &str, dati: &[u8]) -> bool {
        chiedi(3, rel, dati.as_ptr(), dati.len() as u64).is_some()
    }
    fn cartella(&mut self, rel: &str) -> bool {
        chiedi(4, rel, core::ptr::null(), 0).is_some()
    }
    fn sposta(&mut self, da: &str, a: &str) -> bool {
        chiedi(5, da, a.as_ptr(), a.len() as u64).is_some()
    }
    fn togli(&mut self, rel: &str) -> bool {
        chiedi(6, rel, core::ptr::null(), 0).is_some()
    }
    fn numero(&mut self, rel: &str) -> u64 {
        chiedi(7, rel, core::ptr::null(), 0).unwrap_or(0)
    }
    fn cerca_cancellati(&mut self, testo: &str) -> Option<u64> {
        chiedi(9, testo, core::ptr::null(), 0)
    }
    fn cancellati(&mut self, ricerca: u64) -> Option<Vec<Cancellato>> {
        Some(da_byte(&byte(10, "", ricerca)?))
    }
    fn rimetti(&mut self, rel: &str, copia: u64) -> Result<u32, &'static str> {
        match chiedi(11, rel, core::ptr::null(), copia) {
            Some(n) if n >> 32 == 0 => Ok(n as u32),
            n => Err(PERCHE.get(n.unwrap_or(0) as u32 as usize).copied().unwrap_or(PERCHE[0])),
        }
    }
    fn memoria(&self) -> usize {
        // L'arena è di 64 MB e la scrivania ne usa una parte.
        32 << 20
    }
}

/// Mette in casa ciò che sta sul disco; poi la scrivania scrive da sé quello che cambia.
pub fn carica(fs: &mut haiku_desk::fs::Fs) {
    fs.fetch = Some(intero);
    haiku_desk::custodia::carica(fs, Box::new(Casa));
}
